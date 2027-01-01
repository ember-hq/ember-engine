//! Performance numbers (v0.5 Q9, ADR-124): `ember-editor perf`.
//!
//! ```text
//! ember-editor perf [--only a,b] [--runs N] [--frames N] [--out folder]
//!                   [--compare] [--baseline file] [--tolerance PCT]
//!                   [--save-baseline] [--machine name] [--list]
//! ember-editor perf --game <folder> [--scene s] [--input file] [--warmup N]
//!                   [--slow N]
//! ```
//!
//! Plays a fixed set of scenes ([`SUITE`]: stress scenes in `perf/`,
//! the kit games, the editor on a big game) for a fixed number of
//! frames, each in its own process with no window and the real
//! renderer, as `ember-editor play` does: one physics step a frame, the
//! same input and random seed on every run. Each frame is timed twice:
//! its *work* (the engine's frame on the CPU: scripts, physics, nodes,
//! draw calls) and the whole *frame*, which waits for the GPU to finish
//! drawing. The process's peak memory comes with them.
//!
//! The results go to `target/perf/results.json` and a Markdown table,
//! `target/perf/perf.md`. `--compare` reads the baseline of this kind of
//! machine (`perf/baselines/<os>-<arch>.json`) and fails, exit code 1,
//! when a case got slower or bigger than the tolerance allows.
//! `--save-baseline` writes the run as that baseline.
//!
//! Since Q11 (ADR-131) a case also says how many allocations a frame
//! makes ([`crate::alloc_count`]) and where the CPU's time goes (the
//! profiler of ADR-099, on for [`PROFILE_FRAMES`] frames played after
//! the timed ones). *Ramps* grow their tree in steps and time each step;
//! the `calls` and `micro` cases give the cost of single calls
//! ([`micro`]). `--game` times any game folder the same way.
//!
//! A run is the same every time, so its runs compare frame by frame:
//! a busy computer only ever adds time, so a frame's own time is that of
//! its fastest run ([`LateFrames`]). `--slow N` plays once more with
//! the profiler on and says where the N slowest frames' time went
//! ([`SlowFrame`]).

pub mod micro;

use crate::backend::{Backend, Which};
use crate::pictures::{Shoot, Timed};
use ember_core::math::Rect;
use ember_core::{ClassDB, FrameStepper, Image, MainLoop};
use ember_input::{Input, InputSink};
use ember_scene::SceneLoop;
use ember_servers::{MockAudio, RenderingServer};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// The version of `results.json` and the baselines.
pub const FORMAT: u32 = 1;

/// Frames timed per case when `--frames` does not say.
pub const DEFAULT_FRAMES: u32 = 300;

/// Runs per case when `--runs` does not say: each number is the median.
pub const DEFAULT_RUNS: u32 = 3;

/// How much slower (per cent) a case may get before `--compare` fails.
pub const DEFAULT_TOLERANCE: u32 = 25;

/// Under this many milliseconds a change in frame time is noise.
pub const SLACK_MS: f64 = 0.25;

/// Under this many megabytes a change in peak memory is noise.
pub const SLACK_MB: f64 = 16.0;

/// Under this many allocations a frame a change is noise.
pub const SLACK_ALLOCS: f64 = 50.0;

/// Under this many nanoseconds a change in a small cost is noise.
pub const SLACK_NS: f64 = 5.0;

/// Frames played with the profiler on after the timed ones, for
/// [`Parts`]. They are not timed.
pub const PROFILE_FRAMES: u32 = 60;

/// A frame at 60 frames a second, in milliseconds.
pub const FRAME_60: f64 = 1000.0 / 60.0;

/// The slowest frames looked into for a `--game` when `--slow` does not
/// say (the suite looks into none).
pub const DEFAULT_SLOW: u32 = 10;

/// Frames left out at the start of a ramp's step: the tree settling
/// after it grew.
pub const SETTLE: usize = 15;

/// The fewest frames a ramp's step needs to be timed (after [`SETTLE`]).
pub const STEP_MIN: usize = 10;

/// The editor case's window, as the editor opens.
const EDITOR_W: f32 = 1440.0;
const EDITOR_H: f32 = 900.0;

/// What a case plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A game folder (from the repository's root), its main scene, and
    /// what the player's hands do (an input script, ADR-100).
    Game {
        dir: &'static str,
        hands: Option<&'static str>,
    },
    /// A ramp (ADR-131): a scene of a game folder whose script grows the
    /// tree in steps. It plays `frames` frames (not `--frames`) and each
    /// step, the frames where the tree's size holds, is timed.
    Ramp {
        dir: &'static str,
        scene: &'static str,
        frames: u32,
    },
    /// The editor opening a game of this many Sprites (written first).
    Editor { nodes: usize },
    /// Small costs timed in loops, no window ([`micro`]).
    Micro,
}

/// One benchmark scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Case {
    pub name: &'static str,
    /// What it stresses, for the table.
    pub what: &'static str,
    pub kind: Kind,
    /// Frames played before the timing starts: textures loaded,
    /// scripts compiled, particles grown.
    pub warmup: u32,
}

/// The fixed set. Change it only with a new baseline (ADR-124).
pub const SUITE: &[Case] = &[
    Case {
        name: "sprites",
        what: "4000 sprites, two textures, under a turning parent",
        kind: Kind::Game {
            dir: "perf/sprites",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "lights",
        what: "600 normal-mapped sprites, 12 moving lights (4 with shadows), 24 occluders",
        kind: Kind::Game {
            dir: "perf/lights",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "particles",
        what: "32 emitters, about 12,000 particles alive",
        kind: Kind::Game {
            dir: "perf/particles",
            hands: None,
        },
        warmup: 150,
    },
    Case {
        name: "tilemap",
        what: "a 512×256 TileMap with collision, the camera panning",
        kind: Kind::Game {
            dir: "perf/tilemap",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "luau",
        what: "1500 scripted nodes moving each frame, one script doing table work",
        kind: Kind::Game {
            dir: "perf/luau",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "ramp-sprites",
        what: "ramp: 1000 to 50,000 sprites of one texture under a moving parent",
        kind: Kind::Ramp {
            dir: "perf/ramp",
            scene: "scenes/sprites.escene",
            frames: 540,
        },
        warmup: 0,
    },
    Case {
        name: "ramp-movers",
        what: "ramp: 1000 to 50,000 sprites, each moved by one Luau script (the bunny test)",
        kind: Kind::Ramp {
            dir: "perf/ramp",
            scene: "scenes/movers.escene",
            frames: 540,
        },
        warmup: 0,
    },
    Case {
        name: "ramp-nodes",
        what: "ramp: 1000 to 100,000 plain nodes under one moving parent",
        kind: Kind::Ramp {
            dir: "perf/ramp",
            scene: "scenes/nodes.escene",
            frames: 360,
        },
        warmup: 0,
    },
    Case {
        name: "ramp-deep",
        what: "ramp: 1000 to 100,000 plain nodes in chains twenty deep",
        kind: Kind::Ramp {
            dir: "perf/ramp",
            scene: "scenes/deep.escene",
            frames: 360,
        },
        warmup: 0,
    },
    Case {
        name: "calls",
        what: "2000 nodes with empty callbacks (4000 calls a frame); single calls between Luau and the engine",
        kind: Kind::Game {
            dir: "perf/calls",
            hands: None,
        },
        warmup: 40,
    },
    Case {
        name: "micro",
        what: "small costs in Rust: a signal's emit, a node made and removed",
        kind: Kind::Micro,
        warmup: 0,
    },
    Case {
        name: "editor",
        what: "the editor on a game of 2000 sprites, the pointer over the view",
        kind: Kind::Editor { nodes: 2000 },
        warmup: 20,
    },
    Case {
        name: "demo",
        what: "kit: the player's demo, walking right",
        kind: Kind::Game {
            dir: "crates/ember-player/demo",
            hands: Some("5 hold right 400\n"),
        },
        warmup: 30,
    },
    Case {
        name: "platformer",
        what: "kit: the platformer template, running and jumping",
        kind: Kind::Game {
            dir: "crates/ember-editor/templates/platformer",
            hands: Some("10 hold right 400\n40 tap jump\n140 tap jump\n240 tap jump\n"),
        },
        warmup: 30,
    },
    Case {
        name: "litcheck",
        what: "kit: a light and a normal map",
        kind: Kind::Game {
            dir: "crates/ember-player/litcheck",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "passcheck",
        what: "kit: the four screen passes and palette_swap",
        kind: Kind::Game {
            dir: "crates/ember-player/passcheck",
            hands: None,
        },
        warmup: 30,
    },
    Case {
        name: "parallaxcheck",
        what: "kit: parallax layers, the camera driving",
        kind: Kind::Game {
            dir: "crates/ember-player/parallaxcheck",
            hands: None,
        },
        warmup: 30,
    },
];

/// A case by name.
pub fn case(name: &str) -> Option<&'static Case> {
    SUITE.iter().find(|c| c.name == name)
}

// ─── Numbers ───

/// Mean, 95th percentile and worst of some times, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub mean: f64,
    pub p95: f64,
    pub max: f64,
}

impl Stats {
    /// Of `values` (zeros for none). p95 is the nearest rank: 95 of 100
    /// values are at most it.
    pub fn of(values: &[f64]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let rank = ((sorted.len() as f64) * 0.95).ceil() as usize;
        Self {
            mean: sorted.iter().sum::<f64>() / sorted.len() as f64,
            p95: sorted[rank.clamp(1, sorted.len()) - 1],
            max: sorted[sorted.len() - 1],
        }
    }
}

/// The share of `frames` longer than [`FRAME_60`], in per cent: the ones
/// a 60 Hz screen would show late. `None` for no frames.
fn over_60(frames: &[f64]) -> Option<f64> {
    if frames.is_empty() {
        return None;
    }
    let over = frames.iter().filter(|&&ms| ms > FRAME_60).count();
    Some(over as f64 * 100.0 / frames.len() as f64)
}

/// One case's numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseResult {
    pub name: String,
    /// Frames timed (after the warm-up).
    pub frames: u32,
    /// Milliseconds to open the scene (the editor: the game) before the
    /// first frame.
    pub load_ms: f64,
    /// The whole frame, the GPU done.
    pub frame: Stats,
    /// The engine's frame on the CPU.
    pub work: Stats,
    /// How many frames in a hundred took longer than a 60 Hz screen
    /// waits (`over_60`). Shown, never a failure: a case near 16.7 ms
    /// goes from none to all on noise. Not in older reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_60: Option<f64>,
    /// Those late frames told apart: late in every run, or in some only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<LateFrames>,
    /// The slowest frames, slowest first (`--slow`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slow: Vec<SlowFrame>,
    /// One run's timed frames in order, in milliseconds: what its
    /// process hands the suite for the two above. Not in a report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<f64>,
    /// The process's peak resident memory, in megabytes (`None` where
    /// the system does not say).
    pub peak_mb: Option<f64>,
    /// Nodes in the tree at the end.
    pub nodes: usize,
    /// The renderer's guess of the GPU draw calls in the last frame
    /// (Q10, ADR-126); not in older reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw_calls: Option<u64>,
    /// What a frame's work asks the allocator for, on average (Q11,
    /// ADR-131); `None` when the program does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocs: Option<Allocs>,
    /// Where the CPU's time goes, from the profiler's frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
    /// A ramp's steps, smallest first. `frame`, `work`, `frames`, `nodes`
    /// and `allocs` above are then the last step's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// A ramp: how many nodes fit in a frame at 60 frames a second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_60: Option<Fit>,
    /// Named numbers: the small costs of `micro`, and what a game's
    /// scripts printed as `perf: <name> <value> <unit>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<Number>,
}

/// How many frames took longer than [`FRAME_60`], over the runs of one
/// case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateFrames {
    /// Late in every run: the game's own.
    pub steady: u32,
    /// The other late frames, all runs added up: the computer was busy.
    pub stray: u32,
    /// The runs compared. With one, every late frame counts as steady.
    pub runs: u32,
}

/// One of a game's slowest frames, and where its time went.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlowFrame {
    /// Its number from the start of the game, the warm-up counted: the
    /// `[n]` of `ember-editor play`, and the frame an input script names.
    pub frame: u32,
    /// Milliseconds, the GPU done, in its fastest run.
    pub ms: f64,
    /// What its work asked the allocator for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocs: Option<Allocs>,
    /// Where the CPU's time went, from one more run with the profiler
    /// on. `None` when that run did not finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
}

/// Each frame's fastest time over runs of the same frames. The work is
/// the same each time and another program can only slow it down; a
/// median still blamed the game on a Mac busy enough to hit a frame in
/// two runs of three. Empty when the runs did not play the same number
/// of frames.
fn fastest_times(runs: &[CaseResult]) -> Vec<f64> {
    let Some(n) = runs.first().map(|r| r.times.len()) else {
        return Vec::new();
    };
    if runs.iter().any(|r| r.times.len() != n) {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            runs.iter()
                .map(|r| r.times[i])
                .fold(f64::INFINITY, f64::min)
        })
        .collect()
}

impl LateFrames {
    fn of(runs: &[CaseResult]) -> Option<Self> {
        let fastest = fastest_times(runs);
        if fastest.is_empty() {
            return None;
        }
        let late = |v: &[f64]| v.iter().filter(|t| **t > FRAME_60).count();
        let stray = runs
            .iter()
            .flat_map(|r| r.times.iter().zip(&fastest))
            .filter(|(t, m)| **t > FRAME_60 && **m <= FRAME_60)
            .count();
        Some(Self {
            steady: late(&fastest) as u32,
            stray: stray as u32,
            runs: runs.len() as u32,
        })
    }
}

/// The `n` slowest frames over the runs, slowest first, `warmup` frames
/// having been played before the first one timed.
fn slowest(runs: &[CaseResult], warmup: u32, n: usize) -> Vec<SlowFrame> {
    let mut frames: Vec<SlowFrame> = (warmup + 1..)
        .zip(fastest_times(runs))
        .map(|(frame, ms)| SlowFrame {
            frame,
            ms,
            ..SlowFrame::default()
        })
        .collect();
    frames.sort_by(|a, b| b.ms.total_cmp(&a.ms).then(a.frame.cmp(&b.frame)));
    frames.truncate(n);
    frames
}

/// A frame's allocations, on average.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Allocs {
    /// How many.
    pub count: f64,
    /// The kilobytes they asked for.
    pub kb: f64,
}

impl Allocs {
    fn of(frames: &[(u64, u64)]) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        let n = frames.len() as f64;
        Some(Self {
            count: frames.iter().map(|f| f.0 as f64).sum::<f64>() / n,
            kb: frames.iter().map(|f| f.1 as f64).sum::<f64>() / n / 1024.0,
        })
    }
}

/// One script file's share of a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptShare {
    pub path: String,
    /// Milliseconds a frame, on average.
    pub ms: f64,
    /// Calls a frame, on average.
    pub calls: f64,
}

/// Where the CPU's time goes in a frame, in milliseconds, on average
/// (the profiler's parts, ADR-099).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    pub scripts: f64,
    pub physics: f64,
    pub process: f64,
    pub ui: f64,
    pub draw: f64,
    /// The slowest scripts, at most five.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slowest: Vec<ScriptShare>,
}

impl Parts {
    fn of(frames: &[ember_scene::FrameProfile]) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        let n = frames.len() as f64;
        let mean =
            |f: &dyn Fn(&ember_scene::FrameProfile) -> f64| frames.iter().map(f).sum::<f64>() / n;
        let mut by_script: std::collections::BTreeMap<&str, (f64, f64)> = Default::default();
        for s in frames.iter().flat_map(|f| &f.scripts) {
            let e = by_script.entry(s.path.as_str()).or_default();
            e.0 += s.ms;
            e.1 += f64::from(s.calls);
        }
        let mut slowest: Vec<ScriptShare> = by_script
            .into_iter()
            .map(|(path, (ms, calls))| ScriptShare {
                path: path.to_string(),
                ms: ms / n,
                calls: calls / n,
            })
            .collect();
        slowest.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        slowest.truncate(5);
        Some(Self {
            scripts: mean(&|f| f.scripts_ms),
            physics: mean(&|f| f.physics_ms),
            process: mean(&|f| f.process_ms),
            ui: mean(&|f| f.ui_ms),
            draw: mean(&|f| f.draw_ms),
            slowest,
        })
    }
}

/// One step of a ramp: the frames where the tree held `nodes` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub nodes: usize,
    /// Frames timed (after [`SETTLE`]).
    pub frames: u32,
    pub frame: Stats,
    pub work: Stats,
    /// As [`CaseResult::over_60`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_60: Option<f64>,
    /// What the program held at the step's last frame, in megabytes
    /// ([`crate::alloc_count::live`]): two steps apart say what a node
    /// holds (Q13). `None` when the program does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap_mb: Option<f64>,
}

/// How a [`Fit`]'s count is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    /// Between two steps, on the line between them.
    About,
    /// The last step still fits: at least this many.
    AtLeast,
    /// The first step does not fit: fewer than this many.
    Under,
}

/// How many nodes a ramp holds with its mean frame within [`FRAME_60`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fit {
    pub nodes: usize,
    pub bound: Bound,
}

impl Fit {
    /// From a ramp's steps, smallest first.
    pub fn of(steps: &[Step]) -> Option<Self> {
        let (first, last) = (steps.first()?, steps.last()?);
        if first.frame.mean > FRAME_60 {
            return Some(Self {
                nodes: first.nodes,
                bound: Bound::Under,
            });
        }
        for pair in steps.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b.frame.mean > FRAME_60 {
                let along = (FRAME_60 - a.frame.mean) / (b.frame.mean - a.frame.mean);
                let nodes = a.nodes as f64 + along * (b.nodes - a.nodes) as f64;
                return Some(Self {
                    // To the hundred: the line between two steps is no
                    // finer than that.
                    nodes: (nodes / 100.0).floor() as usize * 100,
                    bound: Bound::About,
                });
            }
        }
        Some(Self {
            nodes: last.nodes,
            bound: Bound::AtLeast,
        })
    }

    /// `about 23400`, `more than 50002 (the last step)`.
    pub fn text(&self) -> String {
        match self.bound {
            Bound::About => format!("about {}", self.nodes),
            Bound::AtLeast => format!("more than {} (the last step)", self.nodes),
            Bound::Under => format!("fewer than {} (the first step)", self.nodes),
        }
    }
}

/// A named number: a small cost, or what a game's script printed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Number {
    pub name: String,
    pub value: f64,
    /// `ns`, `ms`…, as given.
    pub unit: String,
}

impl Number {
    /// From what a script printed after `perf: `: a name, a number and
    /// a unit (`chop one log 0.42 ms`). `None` for any other text.
    pub fn parse(note: &str) -> Option<Self> {
        let mut words = note.trim().rsplitn(3, ' ');
        let unit = words.next()?;
        let value = words.next()?.parse::<f64>().ok()?;
        let name = words.next()?.trim();
        (!name.is_empty() && value.is_finite()).then(|| Self {
            name: name.to_string(),
            value,
            unit: unit.to_string(),
        })
    }
}

/// What one more node holds, in bytes: the memory held at a ramp's last
/// step less its first's, over the nodes between them.
fn held_a_node(steps: &[Step]) -> Option<f64> {
    let (first, last) = (steps.first()?, steps.last()?);
    let more = last.nodes.checked_sub(first.nodes).filter(|&n| n > 0)?;
    Some((last.heap_mb? - first.heap_mb?) * 1024.0 * 1024.0 / more as f64)
}

/// The steps of a ramp: each run of frames where the tree's size held,
/// long enough to time, without its first [`SETTLE`] frames. With each
/// step, where its timed frames are in the run.
fn steps_of(timed: &Timed) -> Vec<(Step, std::ops::Range<usize>)> {
    let mut steps = Vec::new();
    let sizes = &timed.nodes_at;
    let mut start = 0;
    while start < sizes.len() {
        let mut end = start + 1;
        while end < sizes.len() && sizes[end] == sizes[start] {
            end += 1;
        }
        if end - start >= SETTLE + STEP_MIN {
            let range = start + SETTLE..end;
            let kept = &timed.frames[range.clone()];
            let work: Vec<f64> = kept.iter().map(|t| t.0).collect();
            let frame: Vec<f64> = kept.iter().map(|t| t.1).collect();
            steps.push((
                Step {
                    nodes: sizes[start],
                    frames: kept.len() as u32,
                    frame: Stats::of(&frame),
                    work: Stats::of(&work),
                    over_60: over_60(&frame),
                    heap_mb: timed
                        .heap_at
                        .get(end - 1)
                        .map(|&b| b as f64 / (1024.0 * 1024.0)),
                },
                range,
            ));
        }
        start = end;
    }
    steps
}

impl CaseResult {
    /// From a timed run: the frames after `warmup`.
    pub fn from_timed(name: &str, timed: &Timed, warmup: u32, peak_mb: Option<f64>) -> Self {
        let from = warmup as usize;
        let kept = timed.frames.get(from..).unwrap_or_default();
        let work: Vec<f64> = kept.iter().map(|t| t.0).collect();
        let frame: Vec<f64> = kept.iter().map(|t| t.1).collect();
        Self {
            name: name.to_string(),
            frames: kept.len() as u32,
            load_ms: timed.load_ms,
            frame: Stats::of(&frame),
            work: Stats::of(&work),
            over_60: over_60(&frame),
            late: None,
            // The frames looked into in this run, for the suite.
            slow: timed
                .looked
                .iter()
                .map(|(at, profile)| SlowFrame {
                    frame: *at,
                    ms: timed.frames.get(*at as usize - 1).map_or(0.0, |t| t.1),
                    allocs: (timed.allocs)
                        .get(*at as usize - 1)
                        .and_then(|a| Allocs::of(&[*a])),
                    parts: Parts::of(std::slice::from_ref(profile)),
                })
                .collect(),
            times: Vec::new(),
            peak_mb,
            nodes: timed.nodes,
            draw_calls: (timed.render.draws > 0).then(|| timed.render.draw_calls_guess()),
            allocs: Allocs::of(timed.allocs.get(from..).unwrap_or_default()),
            parts: Parts::of(&timed.profiles),
            steps: Vec::new(),
            at_60: None,
            numbers: {
                // A name printed again keeps its place and takes the
                // new value.
                let mut numbers: Vec<Number> = Vec::new();
                for n in timed.notes.iter().filter_map(|n| Number::parse(n)) {
                    match numbers.iter_mut().find(|x| x.name == n.name) {
                        Some(old) => *old = n,
                        None => numbers.push(n),
                    }
                }
                numbers
            },
        }
    }

    /// From a ramp's run: its steps, and the last step's numbers as the
    /// case's own. `None` when no step was long enough to time.
    pub fn from_ramp(name: &str, timed: &Timed, peak_mb: Option<f64>) -> Option<Self> {
        let steps = steps_of(timed);
        let (last, range) = steps.last()?.clone();
        let mut result = Self::from_timed(name, timed, 0, peak_mb);
        result.frames = last.frames;
        result.frame = last.frame;
        result.work = last.work;
        result.over_60 = last.over_60;
        result.nodes = last.nodes;
        result.allocs = Allocs::of(timed.allocs.get(range).unwrap_or_default());
        result.steps = steps.into_iter().map(|(s, _)| s).collect();
        result.at_60 = Fit::of(&result.steps);
        Some(result)
    }

    /// A case of numbers only (`micro`).
    pub fn of_numbers(name: &str, numbers: Vec<Number>, peak_mb: Option<f64>) -> Self {
        Self {
            name: name.to_string(),
            frames: 0,
            load_ms: 0.0,
            frame: Stats::default(),
            work: Stats::default(),
            over_60: None,
            late: None,
            slow: Vec::new(),
            times: Vec::new(),
            peak_mb,
            nodes: 0,
            draw_calls: None,
            allocs: None,
            parts: None,
            steps: Vec::new(),
            at_60: None,
            numbers,
        }
    }

    /// The median of each number over several runs of one case.
    pub fn median(runs: &[CaseResult]) -> Option<Self> {
        let first = runs.first()?;
        let med = |f: &dyn Fn(&CaseResult) -> f64| {
            let mut v: Vec<f64> = runs.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let stats = |f: &dyn Fn(&CaseResult) -> Stats| Stats {
            mean: med(&|r| f(r).mean),
            p95: med(&|r| f(r).p95),
            max: med(&|r| f(r).max),
        };
        Some(Self {
            name: first.name.clone(),
            frames: first.frames,
            load_ms: med(&|r| r.load_ms),
            frame: stats(&|r| r.frame),
            work: stats(&|r| r.work),
            over_60: first
                .over_60
                .map(|_| med(&|r| r.over_60.unwrap_or_default())),
            late: LateFrames::of(runs),
            slow: Vec::new(),
            times: Vec::new(),
            peak_mb: first
                .peak_mb
                .map(|_| med(&|r| r.peak_mb.unwrap_or_default())),
            nodes: first.nodes,
            draw_calls: first.draw_calls,
            allocs: first.allocs.map(|_| Allocs {
                count: med(&|r| r.allocs.unwrap_or_default().count),
                kb: med(&|r| r.allocs.unwrap_or_default().kb),
            }),
            // The parts of the run whose parts sum to the median.
            parts: {
                let sum = |r: &CaseResult| {
                    r.parts
                        .as_ref()
                        .map_or(0.0, |p| p.scripts + p.physics + p.process + p.ui + p.draw)
                };
                let mut by_sum: Vec<&CaseResult> = runs.iter().collect();
                by_sum.sort_by(|a, b| sum(a).total_cmp(&sum(b)));
                by_sum[by_sum.len() / 2].parts.clone()
            },
            steps: {
                let same = runs.iter().all(|r| {
                    r.steps.len() == first.steps.len()
                        && r.steps
                            .iter()
                            .zip(&first.steps)
                            .all(|(a, b)| a.nodes == b.nodes)
                });
                if same {
                    (0..first.steps.len())
                        .map(|i| Step {
                            nodes: first.steps[i].nodes,
                            frames: first.steps[i].frames,
                            frame: stats(&|r| r.steps[i].frame),
                            work: stats(&|r| r.steps[i].work),
                            over_60: first.steps[i]
                                .over_60
                                .map(|_| med(&|r| r.steps[i].over_60.unwrap_or_default())),
                            heap_mb: first.steps[i]
                                .heap_mb
                                .map(|_| med(&|r| r.steps[i].heap_mb.unwrap_or_default())),
                        })
                        .collect()
                } else {
                    first.steps.clone()
                }
            },
            at_60: None,
            numbers: first
                .numbers
                .iter()
                .map(|n| Number {
                    name: n.name.clone(),
                    value: med(&|r| {
                        r.numbers
                            .iter()
                            .find(|x| x.name == n.name)
                            .map_or(n.value, |x| x.value)
                    }),
                    unit: n.unit.clone(),
                })
                .collect(),
        })
        .map(|mut merged| {
            merged.at_60 = Fit::of(&merged.steps);
            merged
        })
    }
}

/// The machine a run was made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// The baseline's name: `<os>-<arch>` unless `--machine` says.
    pub class: String,
    pub os: String,
    pub arch: String,
    pub cpu: String,
    pub cores: usize,
}

impl Machine {
    pub fn here(class: Option<&str>) -> Self {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        Self {
            class: class.map_or_else(|| format!("{os}-{arch}"), str::to_string),
            os: os.into(),
            arch: arch.into(),
            cpu: cpu_name(),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
        }
    }
}

/// A case that did not finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub name: String,
    pub why: String,
}

/// A whole run: `results.json`, and a baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub format: u32,
    pub machine: Machine,
    /// The engine's version.
    pub engine: String,
    /// The commit measured, when git says.
    pub commit: Option<String>,
    /// `YYYY-MM-DD`, UTC.
    pub date: String,
    /// `release` or `debug`: only release numbers mean anything.
    pub profile: String,
    pub runs: u32,
    /// What drew (ADR-135). A file from before it says nothing: that
    /// was macroquad, the only one until 0.5.0.
    #[serde(default = "first_backend")]
    pub backend: String,
    pub cases: Vec<CaseResult>,
    #[serde(default)]
    pub failed: Vec<Failure>,
}

fn first_backend() -> String {
    "macroquad".into()
}

impl Report {
    pub fn case(&self, name: &str) -> Option<&CaseResult> {
        self.cases.iter().find(|c| c.name == name)
    }
}

/// How one number moved against the baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub case: String,
    /// `mean frame`, `p95 frame`, `peak memory`, `allocations a frame`,
    /// or a number's name.
    pub what: String,
    /// `ms`, `MB`, nothing for a count, or the number's own.
    pub unit: String,
    pub base: f64,
    pub now: f64,
    /// Past the tolerance: a regression.
    pub worse: bool,
}

impl Change {
    /// The change in per cent (positive: slower or bigger).
    pub fn percent(&self) -> f64 {
        if self.base <= 0.0 {
            0.0
        } else {
            (self.now / self.base - 1.0) * 100.0
        }
    }
}

/// What [`compare`] calls a frame's allocation count.
pub const ALLOCATIONS: &str = "allocations a frame";

/// Every compared number of the cases in both runs. A number is worse
/// when it grew by more than `tolerance` per cent *and* more than the
/// slack (so a 0.1 ms case does not fail on noise). The p95 frame is
/// allowed twice the tolerance: it rests on the slowest 15 frames of
/// 300, and moves about twice as much as the mean from run to run.
/// Since Q11 the allocations a frame and each named number are compared
/// too, with the tolerance and their own slack.
pub fn compare(base: &Report, now: &Report, tolerance: u32) -> Vec<Change> {
    let t = f64::from(tolerance) / 100.0;
    let mut changes = Vec::new();
    for c in &now.cases {
        let Some(b) = base.case(&c.name) else {
            continue;
        };
        let mut push = |what: &str, unit: &str, base: f64, now: f64, t: f64, slack: f64| {
            changes.push(Change {
                case: c.name.clone(),
                what: what.to_string(),
                unit: unit.to_string(),
                base,
                now,
                worse: now > base * (1.0 + t) && now > base + slack,
            });
        };
        // A case of numbers only has no frames to compare.
        if c.frames > 0 && b.frames > 0 {
            push("mean frame", "ms", b.frame.mean, c.frame.mean, t, SLACK_MS);
            push(
                "p95 frame",
                "ms",
                b.frame.p95,
                c.frame.p95,
                2.0 * t,
                SLACK_MS,
            );
        }
        if let (Some(bm), Some(cm)) = (b.peak_mb, c.peak_mb) {
            push("peak memory", "MB", bm, cm, t, SLACK_MB);
        }
        if let (Some(ba), Some(ca)) = (b.allocs, c.allocs) {
            push(ALLOCATIONS, "", ba.count, ca.count, t, SLACK_ALLOCS);
        }
        for n in &c.numbers {
            let Some(bn) = b
                .numbers
                .iter()
                .find(|x| x.name == n.name && x.unit == n.unit)
            else {
                continue;
            };
            let slack = if n.unit == "ns" { SLACK_NS } else { 0.0 };
            push(&n.name, &n.unit, bn.value, n.value, t, slack);
        }
    }
    changes
}

/// Why a baseline should not be compared with this run, if it should
/// not: another format, a debug build on either side.
pub fn incomparable(base: &Report, now: &Report) -> Option<String> {
    if base.format != now.format {
        return Some(format!(
            "the baseline is format {}, this run {}: save a new baseline",
            base.format, now.format
        ));
    }
    if base.profile != now.profile {
        return Some(format!(
            "the baseline is a {} build, this run {}: compare release with release",
            base.profile, now.profile
        ));
    }
    None
}

fn ms(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2} ms")
    } else {
        format!("{v:.1} ms")
    }
}

/// A count for a table: `412`, `12.5k`.
fn count(v: f64) -> String {
    if v >= 10_000.0 {
        format!("{:.1}k", v / 1000.0)
    } else {
        format!("{v:.0}")
    }
}

/// A share of frames for a table: `0%`, `0.3%`, `100%`.
fn share(v: Option<f64>) -> String {
    match v {
        None => "–".into(),
        Some(v) if v == v.round() => format!("{v:.0}%"),
        Some(v) => format!("{v:.1}%"),
    }
}

/// `+12%`, with `**slower**` (or `**bigger**`) past the tolerance.
fn change_text(x: &Change) -> String {
    let word = if x.what == "peak memory" || x.what == ALLOCATIONS {
        "bigger"
    } else {
        "slower"
    };
    format!(
        "{:+.0}%{}",
        x.percent(),
        if x.worse {
            format!(" **{word}**")
        } else {
            String::new()
        }
    )
}

/// The run as Markdown tables; with the baseline's changes when
/// compared.
pub fn markdown(report: &Report, compared: Option<(&Report, &[Change], u32)>) -> String {
    let mut s = String::new();
    let failed_numbers = compared.is_some_and(|(_, c, _)| c.iter().any(|c| c.worse));
    // Words, not emoji: the editor's font has none (tests/it/font.rs).
    let mark = if !report.failed.is_empty() || failed_numbers {
        ": FAILED"
    } else if compared.is_some() {
        ": ok"
    } else {
        ""
    };
    let _ = writeln!(s, "## Performance{mark}\n");
    let m = &report.machine;
    let _ = writeln!(
        s,
        "Ember {} ({}), {} build, {} — {} ({}, {} cores), class `{}`. Each case: {} frames \
         timed after a warm-up, median of {} run{}, no window on screen, drawn by the \
         `{}` backend.\n",
        report.engine,
        report.commit.as_deref().unwrap_or("no commit"),
        report.profile,
        report.date,
        m.cpu,
        m.os,
        m.cores,
        m.class,
        report
            .cases
            .iter()
            .find(|c| c.steps.is_empty() && c.frames > 0)
            .map_or(0, |c| c.frames),
        report.runs,
        if report.runs == 1 { "" } else { "s" },
        report.backend,
    );
    let with_base = compared.is_some();
    let of_case = |name: &str, whats: &[&str]| -> Option<String> {
        let (_, changes, _) = compared?;
        let mine: Vec<String> = changes
            .iter()
            .filter(|x| x.case == name && whats.contains(&x.what.as_str()))
            .map(change_text)
            .collect();
        Some(if mine.is_empty() {
            "new".into()
        } else {
            mine.join(" / ")
        })
    };
    s.push_str(
        "| Case | Mean frame | p95 frame | Max frame | Over 16.7 ms | Mean work | Open | Peak memory | Nodes | Draw calls | Allocations a frame |",
    );
    if with_base {
        s.push_str(" vs baseline (mean / p95 / memory / allocations) |");
    }
    s.push_str("\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    if with_base {
        s.push_str("---|");
    }
    s.push('\n');
    for c in report.cases.iter().filter(|c| c.frames > 0) {
        // The baseline's share beside it where the two differ.
        let before = compared
            .and_then(|(base, ..)| base.case(&c.name))
            .and_then(|b| b.over_60);
        let over = match before {
            Some(_) if share(before) != share(c.over_60) => {
                format!("{} (was {})", share(c.over_60), share(before))
            }
            _ => share(c.over_60),
        };
        let _ = write!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            c.name,
            ms(c.frame.mean),
            ms(c.frame.p95),
            ms(c.frame.max),
            over,
            ms(c.work.mean),
            ms(c.load_ms),
            c.peak_mb
                .map_or_else(|| "–".into(), |v| format!("{v:.0} MB")),
            c.nodes,
            c.draw_calls.map_or_else(|| "–".into(), |d| format!("~{d}")),
            c.allocs.map_or_else(
                || "–".into(),
                |a| format!("{} ({:.0} kB)", count(a.count), a.kb)
            ),
        );
        if let Some(text) = of_case(
            &c.name,
            &["mean frame", "p95 frame", "peak memory", ALLOCATIONS],
        ) {
            let _ = write!(s, " {text} |");
        }
        s.push('\n');
    }
    for f in &report.failed {
        let _ = writeln!(s, "| {} | **failed**: {} |||||||||", f.name, cell(&f.why));
    }
    s.push('\n');
    s.push_str(
        "*Frame*: one frame with the GPU done; *over 16.7 ms*: \
         the share of frames a 60 Hz screen would show late; *work*: the engine's frame on the \
         CPU (scripts, physics, nodes, draw calls). *Open*: building the scene (the editor: \
         opening the game). Peak memory is the process's. *Allocations a frame*: what the \
         frame's work asks the allocator for, the Luau VM's included, and the bytes asked. A \
         ramp's row is its last step.\n",
    );

    let ramps: Vec<&CaseResult> = report
        .cases
        .iter()
        .filter(|c| !c.steps.is_empty())
        .collect();
    if !ramps.is_empty() {
        s.push_str("\n### Ramps: how many fit in a frame\n\n");
        s.push_str(
            "Each ramp grows its tree in steps; a step's frames are timed once the tree has \
             settled. *At 60 FPS*: the node count whose mean frame is 16.7 ms, on the line \
             between the two steps round it. *Held*: the bytes the program has asked the \
             allocator for and not given back, at the step's last frame.\n\n",
        );
        for c in ramps {
            let _ = writeln!(
                s,
                "**{}**: at 60 FPS, {} nodes.\n",
                c.name,
                c.at_60.map_or_else(|| "?".into(), |f| f.text())
            );
            s.push_str(
                "| Nodes | Mean frame | p95 frame | Over 16.7 ms | Mean work | Held |\n\
                 |---:|---:|---:|---:|---:|---:|\n",
            );
            for step in &c.steps {
                let _ = writeln!(
                    s,
                    "| {} | {} | {} | {} | {} | {} |",
                    step.nodes,
                    ms(step.frame.mean),
                    ms(step.frame.p95),
                    share(step.over_60),
                    ms(step.work.mean),
                    step.heap_mb
                        .map_or_else(|| "–".into(), |m| format!("{m:.1} MB"))
                );
            }
            if let Some(bytes) = held_a_node(&c.steps) {
                let _ = writeln!(s, "\nA node holds about {bytes:.0} bytes.");
            }
            s.push('\n');
        }
    }

    let parted: Vec<&CaseResult> = report.cases.iter().filter(|c| c.parts.is_some()).collect();
    if !parted.is_empty() {
        s.push_str("\n### Where the CPU's time goes\n\n");
        let _ = writeln!(
            s,
            "The profiler's parts (ADR-099), a frame's mean over {PROFILE_FRAMES} frames played \
             after the timed ones. A ramp's are its last step's.\n"
        );
        s.push_str(
            "| Case | Scripts | Physics | Process | UI | Draw | Slowest script |\n\
             |---|---:|---:|---:|---:|---:|---|\n",
        );
        for c in parted {
            let Some(p) = &c.parts else { continue };
            let slowest = p.slowest.first().map_or_else(String::new, |x| {
                format!(
                    "`{}` {} ({} calls)",
                    cell(&x.path),
                    ms(x.ms),
                    count(x.calls)
                )
            });
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} |",
                c.name,
                ms(p.scripts),
                ms(p.physics),
                ms(p.process),
                ms(p.ui),
                ms(p.draw),
                slowest
            );
        }
    }

    slow_frames(&mut s, report);

    let numbered: Vec<&CaseResult> = report
        .cases
        .iter()
        .filter(|c| !c.numbers.is_empty())
        .collect();
    if !numbered.is_empty() {
        s.push_str("\n### Small costs\n\n");
        s.push_str(
            "One call each, timed in a loop (the best of several rounds in Luau, the median \
             in Rust).\n\n",
        );
        s.push_str("| Case | What | Each |");
        if with_base {
            s.push_str(" vs baseline |");
        }
        s.push_str("\n|---|---|---:|");
        if with_base {
            s.push_str("---|");
        }
        s.push('\n');
        for c in numbered {
            for n in &c.numbers {
                let _ = write!(
                    s,
                    "| {} | {} | {:.1} {} |",
                    c.name,
                    cell(&n.name),
                    n.value,
                    cell(&n.unit)
                );
                if let Some(text) = of_case(&c.name, &[n.name.as_str()]) {
                    let _ = write!(s, " {text} |");
                }
                s.push('\n');
            }
        }
    }

    if let Some((base, changes, tolerance)) = compared {
        let _ = writeln!(
            s,
            "\nCompared with the `{}` baseline ({}, {}): a mean frame, the peak memory, the \
             allocations a frame or a small cost fails past +{tolerance}%, a p95 frame past \
             +{}% (and {SLACK_MS} ms, {SLACK_MB} MB, {SLACK_ALLOCS} allocations, {SLACK_NS} ns).",
            base.machine.class,
            base.commit.as_deref().unwrap_or("no commit"),
            base.date,
            2 * tolerance
        );
        if base.machine.cpu != report.machine.cpu {
            let _ = writeln!(
                s,
                "\n**Note:** the baseline was made on another CPU ({}): the numbers may not compare.",
                base.machine.cpu
            );
        }
        let worse: Vec<&Change> = changes.iter().filter(|c| c.worse).collect();
        if !worse.is_empty() {
            s.push_str("\n### Slower than the baseline\n\n");
            for c in worse {
                let unit = if c.unit.is_empty() {
                    String::new()
                } else {
                    format!(" {}", c.unit)
                };
                let _ = writeln!(
                    s,
                    "- **{}** {}: {:.2}{unit} → {:.2}{unit} ({:+.0}%)",
                    c.case,
                    c.what,
                    c.base,
                    c.now,
                    c.percent()
                );
            }
        }
        let missing: Vec<&str> = base
            .cases
            .iter()
            .filter(|b| report.case(&b.name).is_none())
            .map(|b| b.name.as_str())
            .collect();
        if !missing.is_empty() {
            let _ = writeln!(s, "\nIn the baseline, not run: {}.", missing.join(", "));
        }
    }
    s
}

/// The part of the report on single slow frames (`--slow`).
fn slow_frames(s: &mut String, report: &Report) {
    let slow: Vec<&CaseResult> = report.cases.iter().filter(|c| !c.slow.is_empty()).collect();
    if slow.is_empty() {
        return;
    }
    s.push_str("\n### Slowest frames\n\n");
    s.push_str(
        "Every run plays the same frames, and a busy computer can only add time, so a frame's \
         time here is its fastest run's (one run alone cannot tell the two apart). Where the \
         time went is from one more run with the profiler on. *Usual* is the mean frame.\n",
    );
    for c in slow {
        let _ = write!(s, "\n**{}**", c.name);
        if let Some(l) = c.late {
            let _ = write!(s, ": {} of {} frames over 16.7 ms", l.steady, c.frames);
            if l.runs > 1 {
                let _ = write!(
                    s,
                    " in every run, {} more in some runs only (a busy computer)",
                    l.stray
                );
            }
        }
        s.push_str(
            ".\n\n| Frame | Time | Scripts | Physics | Process | UI | Draw | Allocations | Slowest scripts |\n\
             |---:|---:|---:|---:|---:|---:|---:|---:|---|\n",
        );
        let mut row = |at: &str, time: f64, allocs: Option<Allocs>, parts: Option<&Parts>| {
            let part = |f: &dyn Fn(&Parts) -> f64| parts.map_or_else(|| "–".into(), |p| ms(f(p)));
            let scripts: Vec<String> = parts
                .iter()
                .flat_map(|p| p.slowest.iter().take(2))
                .map(|x| {
                    format!(
                        "`{}` {} ({} calls)",
                        cell(&x.path),
                        ms(x.ms),
                        count(x.calls)
                    )
                })
                .collect();
            let _ = writeln!(
                s,
                "| {at} | {} | {} | {} | {} | {} | {} | {} | {} |",
                ms(time),
                part(&|p| p.scripts),
                part(&|p| p.physics),
                part(&|p| p.process),
                part(&|p| p.ui),
                part(&|p| p.draw),
                allocs.map_or_else(|| "–".into(), |a| count(a.count)),
                scripts.join(", ")
            );
        };
        row("usual", c.frame.mean, c.allocs, c.parts.as_ref());
        for f in &c.slow {
            row(&f.frame.to_string(), f.ms, f.allocs, f.parts.as_ref());
        }
    }
}

/// `text` with the home folder written `~`.
fn homeless(text: &str) -> String {
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(home) => text.replace(&*home.to_string_lossy(), "~"),
        None => text.to_string(),
    }
}

/// A table cell: one line, no `|`, no home folder.
fn cell(text: &str) -> String {
    let t = homeless(&text.replace('|', "\\|").replace('\n', " "));
    t.chars().take(200).collect()
}

// ─── The command ───

/// What `ember-editor perf` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfArgs {
    /// `--case`: run this one case in this process (what the suite
    /// spawns) and write its result to `json`.
    pub case: Option<String>,
    pub json: Option<String>,
    /// `--only`: these cases (default: all).
    pub only: Vec<String>,
    pub runs: u32,
    pub frames: u32,
    /// Where results go (`target/perf`).
    pub out: String,
    /// The repository's root, where the cases' folders are (`.`).
    pub root: String,
    pub compare: bool,
    /// `--baseline`: the baseline file, instead of
    /// `perf/baselines/<class>.json`.
    pub baseline: Option<String>,
    pub tolerance: u32,
    pub save_baseline: bool,
    pub machine: Option<String>,
    pub list: bool,
    /// `--game`: time this game folder instead of the suite.
    pub game: Option<String>,
    /// `--scene`: that game's scene (default: its main scene).
    pub scene: Option<String>,
    /// `--input`: that game's input script (ADR-100).
    pub input: Option<String>,
    /// `--warmup`: frames of that game played before the timing.
    pub warmup: u32,
    /// `--slow`: how many of a game's slowest frames to look into, with
    /// one more run (default: [`DEFAULT_SLOW`] with `--game`, else none).
    pub slow: Option<u32>,
    /// `--times`: with `--json`, write each frame's time too (what the
    /// suite asks of the processes it starts).
    pub times: bool,
    /// `--look`: with `--json`, play with the profiler on and write
    /// where these frames' time went (the suite's one more run).
    pub look: Vec<u32>,
    /// `--backend`, or the `EMBER_BACKEND` variable: what draws.
    pub backend: Which,
}

/// Frames a `--game` plays before the timing when `--warmup` does not
/// say.
pub const DEFAULT_WARMUP: u32 = 30;

pub const USAGE: &str =
    "usage: ember-editor perf [--only a,b] [--runs N] [--frames N] [--out folder]
                         [--compare] [--baseline file] [--tolerance PCT]
                         [--save-baseline] [--machine name] [--list] [--slow N]
       ember-editor perf --game <folder> [--scene s] [--input file] [--warmup N]
                         [--runs N] [--frames N] [--out folder] [--slow N]
                         [--json file]";

pub const HELP: &str = "Play the benchmark scenes (perf/, the kit games, the editor on a big game)
for a fixed number of frames, each in its own process, with no window, and
write their frame times and memory (ADR-124). Build with --release: debug
numbers mean nothing.

  --only a,b         these cases only (--list shows them)
  --runs N           runs per case, each number the median (default 3)
  --frames N         frames timed per case, after its warm-up (default 300)
  --out <folder>     results.json and perf.md (default: target/perf)
  --root <folder>    the repository's root (default: .)
  --compare          compare with the baseline; exit 1 when a case's mean
                     frame or peak memory grew past the tolerance, or its p95
                     frame past twice the tolerance
  --baseline <file>  the baseline (default:
                     perf/baselines/<machine>-<backend>.json)
  --tolerance PCT    how much slower is allowed, in per cent (default 25)
  --save-baseline    write this run as the baseline
  --machine <name>   the baseline's name (default: <os>-<arch>, like
                     macos-aarch64)
  --backend <b>      what draws: wgpu (default), or headless (nothing drawn,
                     the CPU's work only); else the EMBER_BACKEND
                     variable. Each has its own baseline
  --list             list the cases and stop
  --slow N           play each game once more with the profiler on and say
                     where the time of its N slowest frames went: those slow
                     in every run, not in some (default: 10 with --game, 0,
                     no such run, for the suite; not for ramps)

A game of your own, timed the same way (ADR-131):

  --game <folder>    time this game folder instead of the suite
  --scene <scene>    its scene to play (default: its main scene)
  --input <file>     what the player's hands do (an input script)
  --warmup N         frames played before the timing (default 30)
  --json <file>      one run in this process, its numbers written here
                     (with --game, or with --case: what the suite starts)
  --times            with --json: write each frame's time as well
  --look 90,91       with --json: play with the profiler on, and write where
                     the time of these frames went

A game's scripts can add numbers of their own: a line printed as
`perf: <name> <value> <unit>` is kept with the case.";

impl PerfArgs {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut p = Self {
            case: None,
            json: None,
            only: Vec::new(),
            runs: DEFAULT_RUNS,
            frames: DEFAULT_FRAMES,
            out: "target/perf".into(),
            root: ".".into(),
            compare: false,
            baseline: None,
            tolerance: DEFAULT_TOLERANCE,
            save_baseline: false,
            machine: None,
            list: false,
            game: None,
            scene: None,
            input: None,
            warmup: DEFAULT_WARMUP,
            slow: None,
            times: false,
            look: Vec::new(),
            backend: Which::from_env()?,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((f, v)) => (f, Some(v.to_string())),
                None => (arg.as_str(), None),
            };
            let mut value = || {
                inline
                    .clone()
                    .or_else(|| args.next().cloned())
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            let number = |v: String, min: u32, max: u32| {
                v.parse::<u32>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| format!("{flag} {v}: a whole number from {min} to {max}"))
            };
            match flag {
                "--case" => p.case = Some(value()?),
                "--json" => p.json = Some(value()?),
                "--only" => {
                    p.only = value()?
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "--runs" => p.runs = number(value()?, 1, 20)?,
                "--frames" => p.frames = number(value()?, 10, 10_000)?,
                "--out" => p.out = value()?,
                "--root" => p.root = value()?,
                "--compare" => p.compare = true,
                "--baseline" => p.baseline = Some(value()?),
                "--tolerance" => p.tolerance = number(value()?, 1, 1000)?,
                "--save-baseline" => p.save_baseline = true,
                "--machine" => p.machine = Some(value()?),
                "--list" => p.list = true,
                "--game" => p.game = Some(value()?),
                "--scene" => p.scene = Some(value()?),
                "--input" => p.input = Some(value()?),
                "--warmup" => p.warmup = number(value()?, 0, 10_000)?,
                "--slow" => p.slow = Some(number(value()?, 0, 100)?),
                "--times" => p.times = true,
                "--look" => {
                    p.look = value()?
                        .split(',')
                        .map(|s| number(s.trim().to_string(), 1, 20_000))
                        .collect::<Result<_, _>>()?;
                }
                "--backend" => p.backend = Which::parse(&value()?)?,
                other => return Err(format!("perf: unknown option {other}")),
            }
        }
        for name in p.only.iter().chain(&p.case) {
            if case(name).is_none() {
                let names: Vec<&str> = SUITE.iter().map(|c| c.name).collect();
                return Err(format!(
                    "perf: no case {name} (the cases: {})",
                    names.join(", ")
                ));
            }
        }
        if p.case.is_some() && p.json.is_none() {
            return Err("perf: --case and --json go together".into());
        }
        if p.json.is_some() && p.case.is_none() && p.game.is_none() {
            return Err("perf: --json goes with --case or --game".into());
        }
        if p.json.is_none() && (p.times || !p.look.is_empty()) {
            return Err("perf: --times and --look go with --json".into());
        }
        if p.game.is_some() {
            if p.case.is_some() || !p.only.is_empty() {
                return Err("perf: --game times one game, not the suite's cases".into());
            }
            if (p.compare || p.save_baseline) && p.baseline.is_none() {
                return Err(
                    "perf: with --game, say where the baseline is (--baseline <file>)".into(),
                );
            }
        } else if p.scene.is_some() || p.input.is_some() {
            return Err("perf: --scene and --input go with --game".into());
        }
        Ok(p)
    }

    /// How many slow frames this run looks into.
    pub fn slow_frames(&self) -> u32 {
        self.slow.unwrap_or(match self.game {
            Some(_) => DEFAULT_SLOW,
            None => 0,
        })
    }

    /// The baseline file of this run.
    pub fn baseline_path(&self, machine: &Machine) -> PathBuf {
        self.baseline.as_ref().map_or_else(
            || {
                // A backend's numbers compare with its own only.
                let name = format!("{}-{}.json", machine.class, self.backend.name());
                Path::new(&self.root).join("perf/baselines").join(name)
            },
            PathBuf::from,
        )
    }
}

/// What one process plays: a case of the suite, or `--game`.
struct Job {
    name: String,
    kind: JobKind,
    warmup: u32,
}

enum JobKind {
    Game {
        dir: PathBuf,
        scene: Option<String>,
        /// An input script's text, written to a file first.
        hands: Option<String>,
        /// An input script's file.
        input: Option<String>,
        /// A ramp: the frames it plays.
        ramp: Option<u32>,
    },
    Editor {
        nodes: usize,
    },
    Micro,
}

impl PerfArgs {
    /// What `--case` or `--game` asks this process to play.
    fn job(&self) -> Result<Job, String> {
        if let Some(game) = &self.game {
            return Ok(Job {
                name: game_name(Path::new(game)),
                kind: JobKind::Game {
                    dir: PathBuf::from(game),
                    scene: self.scene.clone(),
                    hands: None,
                    input: self.input.clone(),
                    ramp: None,
                },
                warmup: self.warmup,
            });
        }
        let name = self.case.as_deref().unwrap_or_default();
        let case = case(name).ok_or_else(|| format!("perf: no case {name}"))?;
        let root = Path::new(&self.root);
        let kind = match case.kind {
            Kind::Game { dir, hands } => JobKind::Game {
                dir: root.join(dir),
                scene: None,
                hands: hands.map(str::to_string),
                input: None,
                ramp: None,
            },
            Kind::Ramp { dir, scene, frames } => JobKind::Game {
                dir: root.join(dir),
                scene: Some(scene.to_string()),
                hands: None,
                input: None,
                ramp: Some(frames),
            },
            Kind::Editor { nodes } => JobKind::Editor { nodes },
            Kind::Micro => JobKind::Micro,
        };
        Ok(Job {
            name: case.name.to_string(),
            kind,
            warmup: case.warmup,
        })
    }
}

/// A game folder's name, for its row: the folder's own.
fn game_name(dir: &Path) -> String {
    dir.canonicalize()
        .ok()
        .as_deref()
        .unwrap_or(dir)
        .file_name()
        .map_or_else(|| "game".into(), |n| n.to_string_lossy().into_owned())
}

/// `ember-editor perf`: returns the exit code.
pub fn run(args: PerfArgs, classes: ClassDB) -> i32 {
    if args.list {
        for c in SUITE {
            println!("{:14} {}", c.name, c.what);
        }
        return 0;
    }
    match &args.json {
        Some(json) => run_one(&args, Path::new(json), classes),
        None => run_suite(&args),
    }
}

/// One case (or `--game`), in this process: its result as JSON in
/// `json`.
fn run_one(args: &PerfArgs, json: &Path, classes: ClassDB) -> i32 {
    let job = match args.job() {
        Ok(job) => job,
        Err(e) => {
            eprintln!("ember-editor: {e}");
            return 2;
        }
    };
    let name = job.name.as_str();
    let result = match job.kind {
        JobKind::Micro => CaseResult::of_numbers(name, micro::run(), peak_rss_mb()),
        JobKind::Game {
            dir,
            scene,
            hands,
            input,
            ramp,
        } => {
            let input = match hands {
                Some(text) => {
                    let file = Path::new(&args.out).join(format!("{name}.input"));
                    if let Err(e) = write_file(&file, &text) {
                        eprintln!("ember-editor: {e}");
                        return 1;
                    }
                    Some(file.display().to_string())
                }
                None => input,
            };
            let total = ramp.unwrap_or(job.warmup + args.frames);
            let shoot = Shoot {
                render: false,
                project: dir.display().to_string(),
                scene,
                frames: Some(total),
                snaps: Vec::new(),
                input,
                out: None,
                size: None,
                seed: 1,
                window: false,
                sound: None,
                backend: args.backend,
            };
            let (code, timed) =
                crate::pictures::run_timed(shoot, classes, PROFILE_FRAMES, &args.look);
            if code != 0 {
                eprintln!("ember-editor: perf: {name}: the game reported an error (see above)");
                return code;
            }
            if (timed.frames.len() as u32) < total {
                eprintln!(
                    "ember-editor: perf: {name}: the game ended after {} of {total} frames",
                    timed.frames.len()
                );
                return 1;
            }
            if timed.render.draws > 0 {
                println!("{name}: render, last frame: {}", timed.render.line());
            }
            if ramp.is_some() {
                match CaseResult::from_ramp(name, &timed, peak_rss_mb()) {
                    Some(r) => r,
                    None => {
                        eprintln!(
                            "ember-editor: perf: {name}: the tree's size never held for \
                             {} frames: no step to time",
                            SETTLE + STEP_MIN
                        );
                        return 1;
                    }
                }
            } else {
                let mut r = CaseResult::from_timed(name, &timed, job.warmup, peak_rss_mb());
                if args.times {
                    // To the microsecond: thousands of them are written.
                    r.times = (timed.frames.iter().skip(job.warmup as usize))
                        .map(|t| (t.1 * 1000.0).round() / 1000.0)
                        .collect();
                }
                r
            }
        }
        JobKind::Editor { nodes } => {
            let dir = Path::new(&args.out).join("editor-game");
            let _ = std::fs::remove_dir_all(&dir);
            if let Err(e) = many_sprites_game(&dir, nodes) {
                eprintln!("ember-editor: perf: {e}");
                return 1;
            }
            let total = job.warmup + args.frames;
            let timed = crate::with_backend!(args.backend, B => {
                time_editor::<B>(&dir, total, classes)
            });
            match timed {
                Ok(t) if (t.frames.len() as u32) < total => {
                    eprintln!(
                        "ember-editor: perf: {name}: the editor closed after {} of {total} frames",
                        t.frames.len()
                    );
                    return 1;
                }
                Ok(t) => {
                    if t.render.draws > 0 {
                        println!("{name}: render, last frame: {}", t.render.line());
                    }
                    CaseResult::from_timed(name, &t, job.warmup, peak_rss_mb())
                }
                Err(e) => {
                    eprintln!("ember-editor: perf: {name}: {e}");
                    return 1;
                }
            }
        }
    };
    let text = serde_json::to_string_pretty(&result).unwrap_or_default();
    match write_file(json, &text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ember-editor: {e}");
            1
        }
    }
}

// ─── A game measured for the bridge ───

/// What the bridge's `measure` op asks for (the MCP tool
/// `measure_game`, ADR-131).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasureAsk {
    /// The program that plays it: this one (`std::env::current_exe`).
    pub exe: PathBuf,
    /// The game's folder.
    pub game: PathBuf,
    /// Its scene, from the folder; `None`: the main scene.
    pub scene: Option<String>,
    /// An input script's file (ADR-100): what the player's hands do.
    pub input: Option<PathBuf>,
    pub frames: u32,
    pub warmup: u32,
}

/// The most frames `measure_game` plays, and the longest it waits: under
/// the bridge's own time for an answer.
pub const MEASURE_MAX_FRAMES: u32 = 1200;
pub const MEASURE_TIME: std::time::Duration = std::time::Duration::from_secs(50);

/// Play `ask.game` in a process of its own, with no window, as
/// `ember-editor perf --game` does (one run), and give its
/// [`CaseResult`] as JSON, with `output`: the game's errors and
/// warnings. Blocks until the run is over: call it off the UI's thread.
pub fn measure_game(ask: &MeasureAsk) -> Result<serde_json::Value, String> {
    static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("ember-measure-{}-{run}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let result = measure_in(ask, &tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

fn measure_in(ask: &MeasureAsk, tmp: &Path) -> Result<serde_json::Value, String> {
    let io = |e: std::io::Error| format!("{}: {e}", tmp.display());
    let json = tmp.join("result.json");
    let log = tmp.join("output.txt");
    let mut command = std::process::Command::new(&ask.exe);
    command
        .arg("perf")
        .arg("--game")
        .arg(&ask.game)
        .arg("--json")
        .arg(&json)
        .arg("--out")
        .arg(tmp)
        .args(["--frames", &ask.frames.to_string()])
        .args(["--warmup", &ask.warmup.to_string()]);
    if let Some(scene) = &ask.scene {
        command.args(["--scene", scene]);
    }
    if let Some(file) = &ask.input {
        command.arg("--input").arg(file);
    }
    // To a file, not a pipe: nobody reads while the game plays.
    let out = std::fs::File::create(&log).map_err(io)?;
    let err = out.try_clone().map_err(io)?;
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("{}: could not start: {e}", ask.exe.display()))?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() > MEASURE_TIME => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "the game did not play {} frames in {} s: ask for fewer frames",
                    ask.frames + ask.warmup,
                    MEASURE_TIME.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(format!("waiting for the game: {e}")),
        }
    };
    let printed = std::fs::read_to_string(&log).unwrap_or_default();
    // What went wrong: the game's errors and warnings (`[12] error: …`)
    // and the program's own complaints, not what the scripts printed.
    let output: Vec<String> = printed
        .lines()
        .filter(|l| {
            let text = l
                .strip_prefix('[')
                .and_then(|rest| rest.split_once("] "))
                .map(|(_, text)| text);
            match text {
                Some(text) => text.starts_with("error:") || text.starts_with("warning:"),
                None => l.starts_with("ember-editor:"),
            }
        })
        .map(homeless)
        .collect();
    let output = &output[output.len().saturating_sub(40)..];
    if !status.success() {
        return Err(format!(
            "the game could not be measured:\n{}",
            output.join("\n")
        ));
    }
    let text = std::fs::read_to_string(&json).map_err(|e| format!("no result: {e}"))?;
    let mut result: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    result["output"] = serde_json::json!(output);
    result["times"] = serde_json::json!(
        "milliseconds a frame. frame: with the GPU done; work: the engine on the CPU; parts: \
         the profiler's, over 60 more frames; allocs: what a frame's work asks the allocator \
         for; numbers: what the game's scripts printed as `perf: <name> <value> <unit>`"
    );
    Ok(result)
}

/// The suite: each case `runs` times, each run its own process.
fn run_suite(args: &PerfArgs) -> i32 {
    if cfg!(debug_assertions) {
        eprintln!(
            "ember-editor: perf: this is a debug build; its numbers mean nothing \
             (make perf builds with --release)"
        );
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ember-editor: perf: where am I? {e}");
            return 1;
        }
    };
    let out = Path::new(&args.out);
    let runs_dir = out.join("runs");
    let _ = std::fs::remove_dir_all(&runs_dir);
    // Each entry: its name, its warm-up, and what tells a child process
    // to play it.
    let cases: Vec<(String, u32, Vec<String>)> = match &args.game {
        Some(game) => {
            let mut child = vec!["--game".to_string(), game.clone()];
            for (flag, value) in [("--scene", &args.scene), ("--input", &args.input)] {
                if let Some(v) = value {
                    child.extend([flag.to_string(), v.clone()]);
                }
            }
            child.extend(["--warmup".to_string(), args.warmup.to_string()]);
            vec![(game_name(Path::new(game)), args.warmup, child)]
        }
        None => SUITE
            .iter()
            .filter(|c| args.only.is_empty() || args.only.iter().any(|o| o == c.name))
            .map(|c| {
                (
                    c.name.to_string(),
                    c.warmup,
                    vec!["--case".to_string(), c.name.to_string()],
                )
            })
            .collect(),
    };
    let machine = Machine::here(args.machine.as_deref());
    println!(
        "perf: {} case{} × {} run{}, {} frames each, on {} ({})",
        cases.len(),
        if cases.len() == 1 { "" } else { "s" },
        args.runs,
        if args.runs == 1 { "" } else { "s" },
        args.frames,
        machine.cpu,
        machine.class
    );
    let mut results = Vec::new();
    let mut failed = Vec::new();
    for (case_name, warmup, child) in &cases {
        // Play the case once in a process of its own.
        let play = |tag: &str, more: &[String]| -> Result<CaseResult, String> {
            let json = runs_dir.join(format!("{case_name}-{tag}.json"));
            let o = std::process::Command::new(&exe)
                .arg("perf")
                .args(child)
                .args(["--backend", args.backend.name()])
                .arg("--json")
                .arg(&json)
                .args(["--frames", &args.frames.to_string()])
                .arg("--out")
                .arg(out)
                .arg("--root")
                .arg(&args.root)
                .args(more)
                .output()
                .map_err(|e| format!("could not start: {e}"))?;
            if !o.status.success() {
                return Err(last_lines(&o.stdout, &o.stderr));
            }
            let text = std::fs::read_to_string(&json).map_err(|e| e.to_string())?;
            serde_json::from_str::<CaseResult>(&text).map_err(|e| e.to_string())
        };
        let mut runs = Vec::new();
        let mut why = None;
        for run in 1..=args.runs {
            match play(&run.to_string(), &["--times".to_string()]) {
                Ok(r) => runs.push(r),
                Err(e) => {
                    why = Some(e);
                    break;
                }
            }
        }
        let mut slow = slowest(&runs, *warmup, args.slow_frames() as usize);
        if why.is_none() && !slow.is_empty() {
            let look: Vec<String> = slow.iter().map(|f| f.frame.to_string()).collect();
            match play("slow", &["--look".to_string(), look.join(",")]) {
                Ok(r) => {
                    for f in &mut slow {
                        if let Some(seen) = r.slow.iter().find(|x| x.frame == f.frame) {
                            f.allocs = seen.allocs;
                            f.parts = seen.parts.clone();
                        }
                    }
                }
                // The times stand without it.
                Err(e) => eprintln!("ember-editor: perf: {case_name}: its slow frames: {e}"),
            }
        }
        match (why, CaseResult::median(&runs)) {
            (None, Some(mut r)) => {
                r.slow = slow;
                if r.frames == 0 {
                    println!("  {:14} {} small costs", r.name, r.numbers.len());
                } else {
                    println!(
                        "  {:14} {:>9} mean {:>9} p95  work {:>9}  {}{}{}",
                        r.name,
                        ms(r.frame.mean),
                        ms(r.frame.p95),
                        ms(r.work.mean),
                        r.peak_mb.map_or_else(String::new, |m| format!("{m:.0} MB")),
                        r.draw_calls
                            .map_or_else(String::new, |d| format!("  ~{d} draw calls")),
                        r.at_60
                            .map_or_else(String::new, |f| format!("  at 60 FPS: {}", f.text()))
                    );
                }
                results.push(r);
            }
            (why, _) => {
                let why = why.unwrap_or_else(|| "no run finished".into());
                println!("  {case_name:14} FAILED: {why}");
                failed.push(Failure {
                    name: case_name.clone(),
                    why,
                });
            }
        }
    }
    let report = Report {
        format: FORMAT,
        machine,
        engine: env!("CARGO_PKG_VERSION").into(),
        // A game's own commit, when it is a game that is timed.
        commit: git_commit(Path::new(args.game.as_deref().unwrap_or(&args.root))),
        date: date_utc(crate::clock::now_secs()),
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
        .into(),
        runs: args.runs,
        backend: args.backend.name().into(),
        cases: results,
        failed,
    };
    let mut code = i32::from(!report.failed.is_empty());
    let baseline_path = args.baseline_path(&report.machine);
    let mut compared = None;
    if args.compare {
        match std::fs::read_to_string(&baseline_path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Report>(&t).map_err(|e| e.to_string()))
        {
            Err(e) => {
                eprintln!(
                    "ember-editor: perf: no baseline to compare with ({}: {e}); \
                     make one with --save-baseline",
                    baseline_path.display()
                );
                code = 1;
            }
            Ok(base) => {
                if let Some(why) = incomparable(&base, &report) {
                    eprintln!("ember-editor: perf: {why}");
                    code = 1;
                } else {
                    let changes = compare(&base, &report, args.tolerance);
                    if changes.iter().any(|c| c.worse) {
                        code = 1;
                    }
                    compared = Some((base, changes));
                }
            }
        }
    }
    let md = markdown(
        &report,
        compared
            .as_ref()
            .map(|(b, c)| (b, c.as_slice(), args.tolerance)),
    );
    let json = serde_json::to_string_pretty(&report).unwrap_or_default() + "\n";
    for (file, text) in [
        (out.join("results.json"), &json),
        (out.join("perf.md"), &md),
    ] {
        if let Err(e) = write_file(&file, text) {
            eprintln!("ember-editor: {e}");
            code = 1;
        }
    }
    if args.save_baseline {
        if report.failed.is_empty() {
            match write_file(&baseline_path, &json) {
                Ok(()) => println!("baseline saved: {}", baseline_path.display()),
                Err(e) => {
                    eprintln!("ember-editor: {e}");
                    code = 1;
                }
            }
        } else {
            eprintln!("ember-editor: perf: a case failed, so no baseline was saved");
        }
    }
    println!("\n{md}");
    println!(
        "written: {}, {}",
        out.join("results.json").display(),
        out.join("perf.md").display()
    );
    code
}

/// The last lines a failed case printed.
fn last_lines(stdout: &[u8], stderr: &[u8]) -> String {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(4)..].join(" / ")
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The commit checked out in `root`, short, with `-dirty` when files
/// changed.
fn git_commit(root: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let id = git(&["rev-parse", "--short", "HEAD"]).filter(|s| !s.is_empty())?;
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    Some(if dirty { format!("{id}-dirty") } else { id })
}

/// `secs` since the epoch as `YYYY-MM-DD` (UTC).
pub fn date_utc(secs: i64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The CPU's name, as the system says it.
fn cpu_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
    {
        let name = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(info) = std::fs::read_to_string("/proc/cpuinfo")
        && let Some(line) = info.lines().find(|l| l.starts_with("model name"))
        && let Some((_, name)) = line.split_once(':')
    {
        return name.trim().to_string();
    }
    if let Ok(name) = std::env::var("PROCESSOR_IDENTIFIER") {
        return name;
    }
    "unknown CPU".into()
}

/// The process's peak resident memory so far, in megabytes.
#[cfg(unix)]
pub fn peak_rss_mb() -> Option<f64> {
    // SAFETY: `getrusage` only writes into `usage`, which we own; a
    // zeroed `rusage` is a valid value of the struct.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
            return None;
        }
        usage
    };
    let raw = usage.ru_maxrss as f64;
    // Bytes on macOS, kilobytes on Linux and the BSDs.
    let bytes = if cfg!(target_os = "macos") {
        raw
    } else {
        raw * 1024.0
    };
    Some(bytes / (1024.0 * 1024.0))
}

#[cfg(not(unix))]
pub fn peak_rss_mb() -> Option<f64> {
    None
}

// ─── The editor case ───

type Editor<B> = SceneLoop<<B as Backend>::Renderer, MockAudio>;

/// Open the game in `dir` in the editor (no window to see, drawn by
/// the backend `B`) and play `frames` frames, the pointer moving over
/// the view.
fn time_editor<B: Backend>(dir: &Path, frames: u32, classes: ClassDB) -> Result<Timed, String> {
    struct State<B: Backend> {
        editor: Option<Editor<B>>,
        stepper: FrameStepper,
        timed: Timed,
        error: Option<String>,
    }
    let classes = Arc::new(crate::cli::with_library(classes));
    B::ready()?;
    let state = Rc::new(RefCell::new(State::<B> {
        editor: None,
        stepper: FrameStepper::new(),
        timed: Timed::default(),
        error: None,
    }));
    let inner = state.clone();
    let dir = dir.to_path_buf();
    B::run_hidden("Ember", move || {
        let mut s = inner.borrow_mut();
        let s = &mut *s;
        if s.editor.is_none() {
            let start = Instant::now();
            let opened = match crate::project::open_project(&dir, classes.clone()) {
                Ok(o) => o,
                Err(e) => {
                    s.error = Some(format!("{}: {e}", dir.display()));
                    return false;
                }
            };
            let mut editor = SceneLoop::new(
                crate::app::build_app_tree(opened.app),
                B::offscreen(EDITOR_W as u32, EDITOR_H as u32),
                MockAudio::new(),
                Rect::new(0.0, 0.0, EDITOR_W, EDITOR_H),
            );
            if !editor.init() {
                s.error = Some("the editor did not start".into());
                return false;
            }
            editor.resize(EDITOR_W, EDITOR_H);
            s.timed.load_ms = start.elapsed().as_secs_f64() * 1000.0;
            s.editor = Some(editor);
            return true;
        }
        let i = s.timed.frames.len();
        let Some(editor) = s.editor.as_mut() else {
            return false;
        };
        // Over the scene view, as `perf_budget` moves it.
        editor.set_input(Input {
            mouse_pos: Vec2::new(500.0 + (i % 50) as f32 * 8.0, 300.0 + (i % 7) as f32 * 20.0),
            ..Input::default()
        });
        let allocs = crate::alloc_count::counts();
        let start = Instant::now();
        let going = s.stepper.frame(editor, 1.0 / 60.0);
        let work = start.elapsed().as_secs_f64() * 1000.0;
        if let Some(((n0, b0), (n1, b1))) = allocs.zip(crate::alloc_count::counts()) {
            s.timed.allocs.push((n1 - n0, b1 - b0));
        }
        editor.rendering_mut().wait_for_gpu();
        s.timed
            .frames
            .push((work, start.elapsed().as_secs_f64() * 1000.0));
        s.timed.nodes = editor.tree.len();
        s.timed.nodes_at.push(s.timed.nodes);
        s.timed.render = editor.rendering().frame_stats();
        going && s.timed.frames.len() < frames as usize
    });
    let mut s = state.borrow_mut();
    s.editor = None;
    match s.error.take() {
        Some(e) => Err(e),
        None => Ok(std::mem::take(&mut s.timed)),
    }
}

/// Write a game folder whose main scene holds `n` Sprites (in 20
/// groups, some nested, some hidden, some off screen) over four
/// textures, and `n / 2` more files in ten folders (the Project tab
/// lists them all). The editor's perf case and `perf_budget` open it.
pub fn many_sprites_game(dir: &Path, n: usize) -> Result<(), String> {
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir.join("scenes")).map_err(io)?;
    std::fs::create_dir_all(dir.join("art")).map_err(io)?;
    std::fs::write(
        dir.join("game.eproject"),
        "(\n    format: 1,\n    name: \"Many Nodes\",\n    slug: \"many-nodes\",\n    \
         version: \"0.0.1\",\n    window: (width: 540, height: 960),\n    \
         main_scene: \"scenes/main.escene\",\n)\n",
    )
    .map_err(io)?;
    for i in 0..n / 2 {
        let folder = dir.join(format!("data/set{}", i % 10));
        std::fs::create_dir_all(&folder).map_err(io)?;
        std::fs::write(folder.join(format!("d{i}.ron")), "()\n").map_err(io)?;
    }
    let colours = [[200, 80, 60], [60, 160, 90], [70, 90, 200], [220, 200, 60]];
    for (i, c) in colours.iter().enumerate() {
        let px: Vec<u8> = (0..64 * 64).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
        let image = Image::from_rgba8(64, 64, px).ok_or("a texture could not be made")?;
        crate::pictures::save_png(&image, &dir.join(format!("art/t{i}.png")))?;
    }
    let mut s = String::from("(\n    format: 1,\n    uid: \"uid://many_nodes\",\n    nodes: [\n");
    s.push_str(
        "        (\n            name: \"Main\",\n            class: \"Node2D\",\n        ),\n",
    );
    let groups = 20;
    for g in 0..groups {
        let _ = write!(
            s,
            "        (\n            name: \"Group{g}\",\n            class: \"Node2D\",\n            \
             parent: \".\",\n            properties: {{\n                \"z\": Float({g}.0),\n            }},\n        ),\n"
        );
    }
    for i in 0..n {
        let g = i % groups;
        // Some sprites sit under another sprite of their group: nesting.
        let parent = if i % 40 == 29 {
            format!("Group{g}/S{}", i - groups)
        } else {
            format!("Group{g}")
        };
        let x = (i * 37 % 1400) as f32 - 300.0;
        let y = (i * 53 % 2000) as f32 - 400.0;
        let hidden = if i % 25 == 0 {
            "                \"visible\": Bool(false),\n"
        } else {
            ""
        };
        let _ = write!(
            s,
            "        (\n            name: \"S{i}\",\n            class: \"Sprite\",\n            \
             parent: \"{parent}\",\n            properties: {{\n                \
             \"texture\": String(\"art/t{}.png\"),\n                \
             \"position\": Vec2({x:.1}, {y:.1}),\n{hidden}            }},\n        ),\n",
            i % 4
        );
    }
    s.push_str("    ],\n)\n");
    std::fs::write(dir.join("scenes/main.escene"), s).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(name: &str, mean: f64, p95: f64, mb: f64) -> CaseResult {
        CaseResult {
            name: name.into(),
            frames: 300,
            load_ms: 10.0,
            frame: Stats {
                mean,
                p95,
                max: p95 * 2.0,
            },
            work: Stats {
                mean: mean / 2.0,
                p95: p95 / 2.0,
                max: p95,
            },
            over_60: Some(0.0),
            late: None,
            slow: Vec::new(),
            times: Vec::new(),
            peak_mb: Some(mb),
            nodes: 10,
            draw_calls: None,
            allocs: None,
            parts: None,
            steps: Vec::new(),
            at_60: None,
            numbers: Vec::new(),
        }
    }

    fn step(nodes: usize, mean: f64) -> Step {
        Step {
            nodes,
            frames: 60,
            frame: Stats {
                mean,
                p95: mean,
                max: mean,
            },
            work: Stats::default(),
            over_60: Some(0.0),
            heap_mb: Some(10.0 + nodes as f64 * 512.0 / (1024.0 * 1024.0)),
        }
    }

    #[test]
    fn what_a_node_holds_is_read_between_the_first_and_last_step() {
        let steps = [step(1000, 1.0), step(5000, 2.0), step(50_000, 9.0)];
        let bytes = held_a_node(&steps).unwrap();
        assert!((bytes - 512.0).abs() < 0.01, "{bytes}");
        // One step, or a program that does not count: nothing to say.
        assert_eq!(held_a_node(&steps[..1]), None);
        let mut blind = steps;
        blind[2].heap_mb = None;
        assert_eq!(held_a_node(&blind), None);
    }

    fn report(cases: Vec<CaseResult>) -> Report {
        Report {
            format: FORMAT,
            machine: Machine {
                class: "test-arch".into(),
                os: "test".into(),
                arch: "arch".into(),
                cpu: "A CPU".into(),
                cores: 8,
            },
            engine: "0.0.0".into(),
            commit: Some("abc1234".into()),
            date: "2026-12-27".into(),
            profile: "release".into(),
            runs: 3,
            backend: "wgpu".into(),
            cases,
            failed: Vec::new(),
        }
    }

    #[test]
    fn stats_are_mean_nearest_rank_p95_and_max() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = Stats::of(&v);
        assert_eq!(s.mean, 50.5);
        assert_eq!(s.p95, 95.0);
        assert_eq!(s.max, 100.0);
        assert_eq!(Stats::of(&[]), Stats::default());
        let one = Stats::of(&[3.0]);
        assert_eq!((one.mean, one.p95, one.max), (3.0, 3.0, 3.0));
        // Order does not matter.
        let s = Stats::of(&[5.0, 1.0, 9.0, 3.0]);
        assert_eq!((s.p95, s.max), (9.0, 9.0));
    }

    #[test]
    fn frames_over_a_60_hz_screen_s_wait_are_counted() {
        assert_eq!(over_60(&[]), None);
        // Just within 16.7 ms is within it.
        assert_eq!(over_60(&[1.0, FRAME_60, 17.0, 40.0]), Some(50.0));
        // The warm-up's long frame does not count.
        let timed = Timed {
            frames: vec![(1.0, 90.0), (1.0, 2.0), (1.0, 20.0), (1.0, 2.0), (1.0, 2.0)],
            ..Timed::default()
        };
        let r = CaseResult::from_timed("x", &timed, 1, None);
        assert_eq!(r.over_60, Some(25.0));
        // Runs merge by their median.
        let run = |over| CaseResult {
            over_60: Some(over),
            ..result("a", 1.0, 1.0, 1.0)
        };
        let merged = CaseResult::median(&[run(4.0), run(0.0), run(1.0)]).unwrap();
        assert_eq!(merged.over_60, Some(1.0));
        // Shown beside the baseline's, never a failure.
        let (base, now) = (report(vec![run(0.0)]), report(vec![run(12.5)]));
        let changes = compare(&base, &now, 25);
        assert!(changes.iter().all(|c| !c.worse));
        let md = markdown(&now, Some((&base, &changes, 25)));
        assert!(md.contains("| 12.5% (was 0%) |"), "{md}");
        // A baseline from before has none, and still reads.
        let old = serde_json::to_string(&base)
            .unwrap()
            .replace("\"over_60\":0.0,", "");
        let old: Report = serde_json::from_str(&old).unwrap();
        assert_eq!(old.cases[0].over_60, None);
        assert!(markdown(&now, Some((&old, &[], 25))).contains("| 12.5% |"));
    }

    #[test]
    fn the_warm_up_is_left_out() {
        let timed = Timed {
            load_ms: 4.0,
            frames: vec![(50.0, 60.0), (1.0, 2.0), (1.0, 2.0), (3.0, 4.0)],
            nodes: 7,
            allocs: vec![(900, 4096), (10, 1024), (20, 2048), (30, 3072)],
            notes: vec![
                "chop one log 9.5 ms".into(),
                "not a number".into(),
                "chop one log 0.5 ms".into(),
            ],
            ..Timed::default()
        };
        let r = CaseResult::from_timed("x", &timed, 1, Some(100.0));
        assert_eq!(r.draw_calls, None, "no draws counted, no guess");
        assert_eq!(r.frames, 3);
        assert_eq!(r.frame.max, 4.0);
        assert!((r.work.mean - 5.0 / 3.0).abs() < 1e-9);
        assert_eq!((r.load_ms, r.nodes, r.peak_mb), (4.0, 7, Some(100.0)));
        // The warm-up's allocations are left out too.
        assert_eq!(
            r.allocs,
            Some(Allocs {
                count: 20.0,
                kb: 2.0
            })
        );
        assert_eq!(r.parts, None, "no profiler frames, no parts");
        assert_eq!(
            r.numbers,
            [Number {
                name: "chop one log".into(),
                value: 0.5,
                unit: "ms".into()
            }]
        );
        // A warm-up longer than the run keeps nothing.
        assert_eq!(CaseResult::from_timed("x", &timed, 9, None).frames, 0);
    }

    #[test]
    fn runs_are_merged_by_their_median() {
        let runs = [
            result("a", 2.0, 3.0, 100.0),
            result("a", 9.0, 9.0, 300.0),
            result("a", 3.0, 4.0, 200.0),
        ];
        let m = CaseResult::median(&runs).unwrap();
        assert_eq!(
            (m.frame.mean, m.frame.p95, m.peak_mb),
            (3.0, 4.0, Some(200.0))
        );
        assert!(CaseResult::median(&[]).is_none());
    }

    #[test]
    fn a_frame_is_slow_when_every_run_says_so() {
        let run = |times: &[f64]| CaseResult {
            frames: times.len() as u32,
            times: times.to_vec(),
            ..result("a", 5.0, 6.0, 100.0)
        };
        // Frame 12 is late each time; 11 in two runs, 14 in one.
        let runs = [
            run(&[90.0, 20.0, 5.0, 4.0]),
            run(&[80.0, 19.0, 6.0, 4.0]),
            run(&[5.0, 21.0, 7.0, 30.0]),
        ];
        let late = |steady, stray, runs| {
            Some(LateFrames {
                steady,
                stray,
                runs,
            })
        };
        let m = CaseResult::median(&runs).unwrap();
        assert_eq!(m.late, late(1, 3, 3));
        assert!(m.times.is_empty(), "a report holds no frame times");
        let slow = slowest(&runs, 10, 2);
        assert_eq!(
            slow.iter().map(|f| (f.frame, f.ms)).collect::<Vec<_>>(),
            [(12, 19.0), (11, 5.0)]
        );
        // One run alone: all its late frames count.
        assert_eq!(CaseResult::median(&runs[..1]).unwrap().late, late(2, 0, 1));
        // Runs of another length, or that kept no times: nothing to say.
        let uneven = [run(&[1.0]), run(&[1.0, 2.0])];
        assert!(slowest(&uneven, 0, 5).is_empty());
        assert_eq!(CaseResult::median(&uneven).unwrap().late, None);
        assert_eq!(
            CaseResult::median(&[result("a", 1.0, 1.0, 1.0)])
                .unwrap()
                .late,
            None
        );
    }

    #[test]
    fn the_report_says_where_a_slow_frame_s_time_went() {
        let profile = ember_scene::FrameProfile {
            scripts_ms: 9.6,
            physics_ms: 5.7,
            scripts: vec![ember_scene::ScriptTime {
                path: "scripts/game.luau".into(),
                ms: 7.6,
                calls: 6,
            }],
            ..Default::default()
        };
        let timed = Timed {
            frames: vec![(1.0, 2.0), (18.0, 20.0)],
            allocs: vec![(10, 1024), (24_000, 2048)],
            look: vec![2],
            looked: vec![(2, profile)],
            ..Timed::default()
        };
        let case = CaseResult {
            late: Some(LateFrames {
                steady: 1,
                stray: 4,
                runs: 3,
            }),
            ..CaseResult::from_timed("woods", &timed, 1, None)
        };
        let f = &case.slow[0];
        assert_eq!((f.frame, f.ms), (2, 20.0));
        assert_eq!(f.allocs.map(|a| a.count), Some(24_000.0));
        let text = markdown(&report(vec![case]), None);
        for part in [
            "### Slowest frames",
            "**woods**: 1 of 1 frames over 16.7 ms in every run, 4 more in some runs only",
            "| usual |",
            "| 2 | 20.0 ms | 9.60 ms | 5.70 ms |",
            "`scripts/game.luau` 7.60 ms (6 calls)",
        ] {
            assert!(text.contains(part), "no {part:?} in:\n{text}");
        }
        let without = markdown(&report(vec![result("a", 1.0, 1.0, 1.0)]), None);
        assert!(!without.contains("Slowest frames"));
    }

    #[test]
    fn a_case_fails_only_past_the_tolerance_and_the_slack() {
        let base = report(vec![
            result("big", 10.0, 12.0, 200.0),
            result("tiny", 0.1, 0.2, 100.0),
            result("gone", 1.0, 1.0, 100.0),
        ]);
        let now = report(vec![
            // Mean 26% slower: past 25%. p95 45% slower: within twice
            // that. Memory 20% bigger: within it.
            result("big", 12.6, 17.4, 240.0),
            // Three times slower, but by 0.2 ms: noise.
            result("tiny", 0.3, 0.4, 100.0),
            result("new", 5.0, 5.0, 100.0),
        ]);
        let changes = compare(&base, &now, 25);
        let worse: Vec<(&str, &str)> = changes
            .iter()
            .filter(|c| c.worse)
            .map(|c| (c.case.as_str(), c.what.as_str()))
            .collect();
        assert_eq!(worse, [("big", "mean frame")]);
        // p95 past twice the tolerance, memory past it.
        let now2 = report(vec![result("big", 10.0, 18.1, 260.0)]);
        let worse2: Vec<String> = compare(&base, &now2, 25)
            .into_iter()
            .filter(|c| c.worse)
            .map(|c| c.what)
            .collect();
        assert_eq!(worse2, ["p95 frame", "peak memory"]);
        // `new` has no baseline, `gone` was not run: neither compares.
        assert!(changes.iter().all(|c| c.case != "new" && c.case != "gone"));
        let md = markdown(&now, Some((&base, &changes, 25)));
        assert!(md.contains("## Performance: FAILED"), "{md}");
        assert!(md.contains("| new |"), "{md}");
        assert!(md.contains("In the baseline, not run: gone."), "{md}");
        assert!(
            md.contains("**big** mean frame: 10.00 ms → 12.60 ms (+26%)"),
            "{md}"
        );
        // Faster is never worse.
        let fast = report(vec![result("big", 1.0, 1.0, 10.0)]);
        assert!(compare(&base, &fast, 25).iter().all(|c| !c.worse));
        assert!(
            markdown(&fast, Some((&base, &compare(&base, &fast, 25), 25)))
                .contains("## Performance: ok")
        );
    }

    #[test]
    fn debug_and_release_do_not_compare() {
        let base = report(vec![]);
        let mut now = report(vec![]);
        assert_eq!(incomparable(&base, &now), None);
        now.profile = "debug".into();
        assert!(incomparable(&base, &now).unwrap().contains("debug"));
        now.profile = "release".into();
        now.format = FORMAT + 1;
        assert!(incomparable(&base, &now).unwrap().contains("format"));
    }

    #[test]
    fn a_report_reads_back_from_its_json() {
        let r = report(vec![result("a", 1.0, 2.0, 3.0)]);
        let text = serde_json::to_string_pretty(&r).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), r);
        // A baseline written before `failed` existed still reads.
        let old = text.replace(",\n  \"failed\": []", "");
        assert!(!old.contains("failed"));
        assert_eq!(serde_json::from_str::<Report>(&old).unwrap(), r);
    }

    #[test]
    fn dates_are_utc_days() {
        assert_eq!(date_utc(0), "1970-01-01");
        assert_eq!(date_utc(951_782_400), "2000-02-29");
        assert_eq!(date_utc(1_798_329_600), "2026-12-27");
    }

    #[test]
    fn arguments_are_checked() {
        let parse =
            |s: &str| PerfArgs::parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
        let p = parse("--only sprites,editor --runs 1 --frames=60 --compare").unwrap();
        assert_eq!(p.only, ["sprites", "editor"]);
        assert_eq!((p.runs, p.frames, p.compare), (1, 60, true));
        assert_eq!(p.tolerance, DEFAULT_TOLERANCE);
        assert!(
            parse("--only nothing")
                .unwrap_err()
                .contains("no case nothing")
        );
        assert!(parse("--runs 0").is_err());
        assert!(parse("--case sprites").unwrap_err().contains("together"));
        assert!(
            parse("--json x.json")
                .unwrap_err()
                .contains("--case or --game")
        );
        let g = parse("--game games/mine --scene scenes/a.escene --warmup 5 --frames 60").unwrap();
        assert_eq!(g.game.as_deref(), Some("games/mine"));
        assert_eq!((g.scene.as_deref(), g.warmup), (Some("scenes/a.escene"), 5));
        assert_eq!(parse("--game x").unwrap().warmup, DEFAULT_WARMUP);
        assert!(parse("--game x --only sprites").is_err());
        assert!(
            parse("--game x --compare")
                .unwrap_err()
                .contains("--baseline")
        );
        assert!(parse("--game x --compare --baseline b.json").is_ok());
        assert!(parse("--scene s").unwrap_err().contains("--game"));
        // Slow frames: a game's by default, the suite's when asked for.
        assert_eq!(parse("--game x").unwrap().slow_frames(), DEFAULT_SLOW);
        assert_eq!(parse("--game x --slow 0").unwrap().slow_frames(), 0);
        assert_eq!(parse("--only sprites").unwrap().slow_frames(), 0);
        assert_eq!(parse("--slow 3").unwrap().slow_frames(), 3);
        let l = parse("--game x --json r.json --times --look 90,91").unwrap();
        assert_eq!((l.times, l.look), (true, vec![90, 91]));
        assert!(parse("--game x --look 90").unwrap_err().contains("--json"));
        assert!(parse("--game x --json r.json --look 0").is_err());
        assert!(parse("--fast").unwrap_err().contains("unknown option"));
        let m = Machine::here(Some("my-mac"));
        assert_eq!(
            parse("--backend wgpu").unwrap().baseline_path(&m),
            Path::new(".").join("perf/baselines/my-mac-wgpu.json")
        );
        // Another backend's numbers compare with its own (ADR-135).
        assert_eq!(
            parse("--backend headless").unwrap().baseline_path(&m),
            Path::new(".").join("perf/baselines/my-mac-headless.json")
        );
        assert!(parse("--backend gl").unwrap_err().contains("not a backend"));
    }

    #[test]
    fn every_game_case_has_its_folder() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut names = std::collections::BTreeSet::new();
        for c in SUITE {
            assert!(names.insert(c.name), "two cases named {}", c.name);
            match c.kind {
                Kind::Game { dir, hands } => {
                    assert!(
                        root.join(dir).join("game.eproject").is_file(),
                        "{}: no game in {dir}",
                        c.name
                    );
                    if let Some(h) = hands {
                        crate::pictures::InputScript::parse(h).unwrap();
                    }
                }
                Kind::Ramp { dir, scene, frames } => {
                    assert!(
                        root.join(dir).join(scene).is_file(),
                        "{}: no scene {scene} in {dir}",
                        c.name
                    );
                    assert!(frames as usize > SETTLE + STEP_MIN);
                }
                Kind::Editor { .. } | Kind::Micro => {}
            }
        }
    }

    #[test]
    fn a_ramp_is_cut_into_its_steps() {
        // 30 frames at 100 nodes, 3 growing, 40 at 500, 5 at 900 (too
        // short to time).
        let sizes: Vec<usize> = std::iter::repeat_n(100, 30)
            .chain([200, 300, 400])
            .chain(std::iter::repeat_n(500, 40))
            .chain(std::iter::repeat_n(900, 5))
            .collect();
        let frames: Vec<(f64, f64)> = sizes
            .iter()
            .enumerate()
            // The first frames of a step are slow: the tree settling.
            .map(|(i, &n)| {
                let settling = i == 0 || sizes[i - 1] != n;
                let ms = n as f64 / 100.0 + if settling { 50.0 } else { 0.0 };
                (ms / 2.0, ms)
            })
            .collect();
        let timed = Timed {
            allocs: sizes.iter().map(|&n| (n as u64, 1024)).collect(),
            nodes_at: sizes,
            frames,
            nodes: 900,
            ..Timed::default()
        };
        let r = CaseResult::from_ramp("ramp", &timed, None).unwrap();
        let steps: Vec<(usize, u32, f64, f64)> = r
            .steps
            .iter()
            .map(|s| (s.nodes, s.frames, s.frame.mean, s.frame.max))
            .collect();
        assert_eq!(
            steps,
            [
                (100, 30 - SETTLE as u32, 1.0, 1.0),
                (500, 40 - SETTLE as u32, 5.0, 5.0)
            ]
        );
        // The case's own numbers are the last step's.
        assert_eq!((r.nodes, r.frames, r.frame.mean), (500, 25, 5.0));
        assert_eq!(r.work.mean, 2.5);
        assert_eq!(
            r.allocs,
            Some(Allocs {
                count: 500.0,
                kb: 1.0
            })
        );
        assert_eq!(
            r.at_60,
            Some(Fit {
                nodes: 500,
                bound: Bound::AtLeast
            })
        );
        // No step long enough: no result.
        let short = Timed {
            nodes_at: vec![1, 2, 3],
            frames: vec![(1.0, 1.0); 3],
            ..Timed::default()
        };
        assert!(CaseResult::from_ramp("ramp", &short, None).is_none());
    }

    #[test]
    fn what_fits_in_a_frame_is_read_between_two_steps() {
        // 10 ms at 1000 and 20 ms at 2000: 16.67 ms is two thirds along.
        let fit = Fit::of(&[step(500, 5.0), step(1000, 10.0), step(2000, 20.0)]).unwrap();
        assert_eq!((fit.nodes, fit.bound), (1600, Bound::About));
        assert_eq!(fit.text(), "about 1600");
        let all = Fit::of(&[step(500, 5.0), step(1000, 10.0)]).unwrap();
        assert_eq!((all.nodes, all.bound), (1000, Bound::AtLeast));
        let none = Fit::of(&[step(500, 30.0), step(1000, 60.0)]).unwrap();
        assert_eq!((none.nodes, none.bound), (500, Bound::Under));
        assert_eq!(Fit::of(&[]), None);
    }

    #[test]
    fn a_script_s_numbers_are_read() {
        let n = Number::parse("Luau to engine: write node.position 93.5 ns").unwrap();
        assert_eq!(
            (n.name.as_str(), n.value, n.unit.as_str()),
            ("Luau to engine: write node.position", 93.5, "ns")
        );
        for not in ["", "93.5 ns", "name ns", "name NaN ns", "started the game"] {
            assert_eq!(Number::parse(not), None, "{not}");
        }
    }

    #[test]
    fn allocations_and_small_costs_are_compared_too() {
        let with = |allocs: f64, ns: f64| {
            let mut r = result("a", 1.0, 1.0, 100.0);
            r.allocs = Some(Allocs {
                count: allocs,
                kb: 1.0,
            });
            r.numbers = vec![Number {
                name: "one call".into(),
                value: ns,
                unit: "ns".into(),
            }];
            report(vec![r])
        };
        let base = with(1000.0, 100.0);
        let worse = |now: &Report| -> Vec<String> {
            compare(&base, now, 25)
                .into_iter()
                .filter(|c| c.worse)
                .map(|c| c.what)
                .collect()
        };
        assert!(worse(&with(1200.0, 120.0)).is_empty(), "within 25%");
        assert_eq!(worse(&with(1300.0, 100.0)), [ALLOCATIONS]);
        assert_eq!(worse(&with(1000.0, 130.0)), ["one call"]);
        // Past 25%, but by less than the slack: noise.
        let small = with(10.0, 4.0);
        let now = with(40.0, 8.0);
        assert!(
            compare(&small, &now, 25).iter().all(|c| !c.worse),
            "30 allocations and 4 ns more"
        );
        let changes = compare(&base, &with(1300.0, 130.0), 25);
        let md = markdown(&with(1300.0, 130.0), Some((&base, &changes, 25)));
        assert!(md.contains("+30% **bigger**"), "{md}");
        assert!(
            md.contains("| a | one call | 130.0 ns | +30% **slower** |"),
            "{md}"
        );
        assert!(
            md.contains("**a** one call: 100.00 ns → 130.00 ns (+30%)"),
            "{md}"
        );
        assert!(
            md.contains("**a** allocations a frame: 1000.00 → 1300.00 (+30%)"),
            "{md}"
        );
        // A case of numbers only has no row of frames, and no frames to
        // compare.
        let micro = report(vec![CaseResult::of_numbers(
            "micro",
            vec![Number {
                name: "emit".into(),
                value: 50.0,
                unit: "ns".into(),
            }],
            None,
        )]);
        let md = markdown(&micro, None);
        assert!(!md.contains("| micro | 0.00 ms"), "{md}");
        assert!(md.contains("| micro | emit | 50.0 ns |"), "{md}");
        assert!(compare(&micro, &micro, 25).iter().all(|c| c.what == "emit"));
    }

    #[test]
    fn runs_of_a_ramp_merge_step_by_step() {
        let ramp = |a: f64, b: f64| {
            let mut r = result("ramp", b, b, 100.0);
            r.steps = vec![step(1000, a), step(2000, b)];
            r.at_60 = Fit::of(&r.steps);
            r
        };
        let m = CaseResult::median(&[ramp(10.0, 30.0), ramp(8.0, 18.0), ramp(9.0, 20.0)]).unwrap();
        let means: Vec<f64> = m.steps.iter().map(|s| s.frame.mean).collect();
        assert_eq!(means, [9.0, 20.0]);
        // 9 ms at 1000, 20 ms at 2000: 16.67 ms at about 1697.
        assert_eq!(
            m.at_60.map(|f| (f.nodes, f.bound)),
            Some((1600, Bound::About))
        );
    }
}
