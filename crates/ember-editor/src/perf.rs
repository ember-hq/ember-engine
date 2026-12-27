//! Performance numbers (v0.5 Q9, ADR-124): `ember-editor perf`.
//!
//! ```text
//! ember-editor perf [--only a,b] [--runs N] [--frames N] [--out folder]
//!                   [--compare] [--baseline file] [--tolerance PCT]
//!                   [--save-baseline] [--machine name] [--list]
//! ```
//!
//! Plays a fixed set of scenes ([`SUITE`]: stress scenes in `perf/`,
//! the kit games, the editor on a big game) for a fixed number of
//! frames, each in its own process with the window hidden and the real
//! renderer, as `ember-editor play` does: one physics step a frame, the
//! same input and random seed on every run. Each frame is timed twice:
//! its *work* (the engine's frame on the CPU: scripts, physics, nodes,
//! draw calls) and the whole *frame*, which waits for the GPU to finish
//! drawing (`glFinish`). The process's peak memory comes with them.
//!
//! The results go to `target/perf/results.json` and a Markdown table,
//! `target/perf/perf.md`. `--compare` reads the baseline of this kind of
//! machine (`perf/baselines/<os>-<arch>.json`) and fails, exit code 1,
//! when a case got slower or bigger than the tolerance allows.
//! `--save-baseline` writes the run as that baseline.

use crate::pictures::{Shoot, Timed};
use ember_core::math::Rect;
use ember_core::{ClassDB, FrameStepper, Image, MainLoop};
use ember_input::{Input, InputSink};
use ember_render_macroquad::MacroquadRenderer;
use ember_scene::SceneLoop;
use ember_servers::MockAudio;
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
    /// The editor opening a game of this many Sprites (written first).
    Editor { nodes: usize },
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
    /// The process's peak resident memory, in megabytes (`None` where
    /// the system does not say).
    pub peak_mb: Option<f64>,
    /// Nodes in the tree at the end.
    pub nodes: usize,
    /// The renderer's guess of the GPU draw calls in the last frame
    /// (Q10, ADR-126); not in older reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw_calls: Option<u64>,
}

impl CaseResult {
    /// From a timed run: the frames after `warmup`.
    pub fn from_timed(name: &str, timed: &Timed, warmup: u32, peak_mb: Option<f64>) -> Self {
        let kept = timed.frames.get(warmup as usize..).unwrap_or_default();
        let work: Vec<f64> = kept.iter().map(|t| t.0).collect();
        let frame: Vec<f64> = kept.iter().map(|t| t.1).collect();
        Self {
            name: name.to_string(),
            frames: kept.len() as u32,
            load_ms: timed.load_ms,
            frame: Stats::of(&frame),
            work: Stats::of(&work),
            peak_mb,
            nodes: timed.nodes,
            draw_calls: (timed.render.draws > 0).then(|| timed.render.draw_calls_guess()),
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
            peak_mb: first
                .peak_mb
                .map(|_| med(&|r| r.peak_mb.unwrap_or_default())),
            nodes: first.nodes,
            draw_calls: first.draw_calls,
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
    pub cases: Vec<CaseResult>,
    #[serde(default)]
    pub failed: Vec<Failure>,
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
    /// `mean frame`, `p95 frame` or `peak memory`.
    pub what: &'static str,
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

/// Every compared number of the cases in both runs. A number is worse
/// when it grew by more than `tolerance` per cent *and* more than the
/// slack (so a 0.1 ms case does not fail on noise). The p95 frame is
/// allowed twice the tolerance: it rests on the slowest 15 frames of
/// 300, and moves about twice as much as the mean from run to run.
pub fn compare(base: &Report, now: &Report, tolerance: u32) -> Vec<Change> {
    let t = f64::from(tolerance) / 100.0;
    let mut changes = Vec::new();
    for c in &now.cases {
        let Some(b) = base.case(&c.name) else {
            continue;
        };
        let mut push = |what, base: f64, now: f64, t: f64, slack: f64| {
            changes.push(Change {
                case: c.name.clone(),
                what,
                base,
                now,
                worse: now > base * (1.0 + t) && now > base + slack,
            });
        };
        push("mean frame", b.frame.mean, c.frame.mean, t, SLACK_MS);
        push("p95 frame", b.frame.p95, c.frame.p95, 2.0 * t, SLACK_MS);
        if let (Some(bm), Some(cm)) = (b.peak_mb, c.peak_mb) {
            push("peak memory", bm, cm, t, SLACK_MB);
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

/// The run as a Markdown table; with the baseline's changes when
/// compared.
pub fn markdown(report: &Report, compared: Option<(&Report, &[Change], u32)>) -> String {
    let mut s = String::new();
    let failed_numbers = compared.is_some_and(|(_, c, _)| c.iter().any(|c| c.worse));
    // Words, not emoji: the editor's font has none (tests/font.rs).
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
         timed after a warm-up, median of {} run{}, window hidden, real renderer.\n",
        report.engine,
        report.commit.as_deref().unwrap_or("no commit"),
        report.profile,
        report.date,
        m.cpu,
        m.os,
        m.cores,
        m.class,
        report.cases.first().map_or(0, |c| c.frames),
        report.runs,
        if report.runs == 1 { "" } else { "s" },
    );
    let with_base = compared.is_some();
    s.push_str(
        "| Case | Mean frame | p95 frame | Max frame | Mean work | Open | Peak memory | Nodes | Draw calls |",
    );
    if with_base {
        s.push_str(" vs baseline (mean / p95 / memory) |");
    }
    s.push_str("\n|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    if with_base {
        s.push_str("---|");
    }
    s.push('\n');
    for c in &report.cases {
        let _ = write!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            c.name,
            ms(c.frame.mean),
            ms(c.frame.p95),
            ms(c.frame.max),
            ms(c.work.mean),
            ms(c.load_ms),
            c.peak_mb
                .map_or_else(|| "–".into(), |v| format!("{v:.0} MB")),
            c.nodes,
            c.draw_calls.map_or_else(|| "–".into(), |d| format!("~{d}")),
        );
        if let Some((_, changes, _)) = compared {
            let mine: Vec<&Change> = changes.iter().filter(|x| x.case == c.name).collect();
            if mine.is_empty() {
                s.push_str(" new |");
            } else {
                let parts: Vec<String> = mine
                    .iter()
                    .map(|x| {
                        format!(
                            "{:+.0}%{}",
                            x.percent(),
                            if x.worse { " **slower**" } else { "" }
                        )
                    })
                    .collect();
                let _ = write!(s, " {} |", parts.join(" / "));
            }
        }
        s.push('\n');
    }
    for f in &report.failed {
        let _ = writeln!(s, "| {} | **failed**: {} |||||||", f.name, cell(&f.why));
    }
    s.push('\n');
    s.push_str(
        "*Frame*: one frame with the GPU done (`glFinish`); *work*: the engine's frame on the \
         CPU (scripts, physics, nodes, draw calls). *Open*: building the scene (the editor: \
         opening the game). Peak memory is the process's.\n",
    );
    if let Some((base, changes, tolerance)) = compared {
        let _ = writeln!(
            s,
            "\nCompared with the `{}` baseline ({}, {}): a mean frame or the peak memory \
             fails past +{tolerance}%, a p95 frame past +{}% (and {SLACK_MS} ms, {SLACK_MB} MB).",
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
                let unit = if c.what == "peak memory" { "MB" } else { "ms" };
                let _ = writeln!(
                    s,
                    "- **{}** {}: {:.2} {unit} → {:.2} {unit} ({:+.0}%)",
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

/// A table cell: one line, no `|`, no home folder.
fn cell(text: &str) -> String {
    let mut t = text.replace('|', "\\|").replace('\n', " ");
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        t = t.replace(&*home.to_string_lossy(), "~");
    }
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
}

pub const USAGE: &str =
    "usage: ember-editor perf [--only a,b] [--runs N] [--frames N] [--out folder]
                         [--compare] [--baseline file] [--tolerance PCT]
                         [--save-baseline] [--machine name] [--list]";

pub const HELP: &str = "Play the benchmark scenes (perf/, the kit games, the editor on a big game)
for a fixed number of frames, each in its own process, window hidden, and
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
  --baseline <file>  the baseline (default: perf/baselines/<machine>.json)
  --tolerance PCT    how much slower is allowed, in per cent (default 25)
  --save-baseline    write this run as the baseline
  --machine <name>   the baseline's name (default: <os>-<arch>, like
                     macos-aarch64)
  --list             list the cases and stop";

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
        if p.case.is_some() != p.json.is_some() {
            return Err("perf: --case and --json go together".into());
        }
        Ok(p)
    }

    /// The baseline file of this run.
    pub fn baseline_path(&self, machine: &Machine) -> PathBuf {
        self.baseline.as_ref().map_or_else(
            || {
                Path::new(&self.root)
                    .join("perf/baselines")
                    .join(format!("{}.json", machine.class))
            },
            PathBuf::from,
        )
    }
}

/// `ember-editor perf`: returns the exit code.
pub fn run(args: PerfArgs, classes: ClassDB) -> i32 {
    if args.list {
        for c in SUITE {
            println!("{:14} {}", c.name, c.what);
        }
        return 0;
    }
    match (&args.case, &args.json) {
        (Some(name), Some(json)) => run_one(&args, name, Path::new(json), classes),
        _ => run_suite(&args),
    }
}

/// One case, in this process: its result as JSON in `json`.
fn run_one(args: &PerfArgs, name: &str, json: &Path, classes: ClassDB) -> i32 {
    let Some(case) = case(name) else {
        eprintln!("ember-editor: perf: no case {name}");
        return 2;
    };
    let total = case.warmup + args.frames;
    let root = Path::new(&args.root);
    let timed = match case.kind {
        Kind::Game { dir, hands } => {
            let input = match hands {
                Some(text) => {
                    let file = Path::new(&args.out).join(format!("{name}.input"));
                    if let Err(e) = write_file(&file, text) {
                        eprintln!("ember-editor: {e}");
                        return 1;
                    }
                    Some(file.display().to_string())
                }
                None => None,
            };
            let shoot = Shoot {
                render: false,
                project: root.join(dir).display().to_string(),
                scene: None,
                frames: Some(total),
                snaps: Vec::new(),
                input,
                out: None,
                size: None,
                seed: 1,
            };
            let (code, timed) = crate::pictures::run_timed(shoot, classes);
            if code != 0 {
                eprintln!("ember-editor: perf: {name}: the game reported an error (see above)");
                return code;
            }
            timed
        }
        Kind::Editor { nodes } => {
            let dir = Path::new(&args.out).join("editor-game");
            let _ = std::fs::remove_dir_all(&dir);
            if let Err(e) = many_sprites_game(&dir, nodes) {
                eprintln!("ember-editor: perf: {e}");
                return 1;
            }
            match time_editor(&dir, total, classes) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("ember-editor: perf: {name}: {e}");
                    return 1;
                }
            }
        }
    };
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
    let result = CaseResult::from_timed(name, &timed, case.warmup, peak_rss_mb());
    let text = serde_json::to_string_pretty(&result).unwrap_or_default();
    match write_file(json, &text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ember-editor: {e}");
            1
        }
    }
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
    let cases: Vec<&Case> = SUITE
        .iter()
        .filter(|c| args.only.is_empty() || args.only.iter().any(|o| o == c.name))
        .collect();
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
    for case in cases {
        let mut runs = Vec::new();
        let mut why = None;
        for run in 1..=args.runs {
            let json = runs_dir.join(format!("{}-{run}.json", case.name));
            let output = std::process::Command::new(&exe)
                .arg("perf")
                .args(["--case", case.name])
                .arg("--json")
                .arg(&json)
                .args(["--frames", &args.frames.to_string()])
                .arg("--out")
                .arg(out)
                .arg("--root")
                .arg(&args.root)
                .output();
            let parsed = match output {
                Err(e) => Err(format!("could not start: {e}")),
                Ok(o) if !o.status.success() => Err(last_lines(&o.stdout, &o.stderr)),
                Ok(_) => std::fs::read_to_string(&json)
                    .map_err(|e| e.to_string())
                    .and_then(|t| {
                        serde_json::from_str::<CaseResult>(&t).map_err(|e| e.to_string())
                    }),
            };
            match parsed {
                Ok(r) => runs.push(r),
                Err(e) => {
                    why = Some(e);
                    break;
                }
            }
        }
        match (why, CaseResult::median(&runs)) {
            (None, Some(r)) => {
                println!(
                    "  {:14} {:>9} mean {:>9} p95  work {:>9}  {}{}",
                    r.name,
                    ms(r.frame.mean),
                    ms(r.frame.p95),
                    ms(r.work.mean),
                    r.peak_mb.map_or_else(String::new, |m| format!("{m:.0} MB")),
                    r.draw_calls
                        .map_or_else(String::new, |d| format!("  ~{d} draw calls"))
                );
                results.push(r);
            }
            (why, _) => {
                let why = why.unwrap_or_else(|| "no run finished".into());
                println!("  {:14} FAILED: {why}", case.name);
                failed.push(Failure {
                    name: case.name.into(),
                    why,
                });
            }
        }
    }
    let report = Report {
        format: FORMAT,
        machine,
        engine: env!("CARGO_PKG_VERSION").into(),
        commit: git_commit(Path::new(&args.root)),
        date: date_utc(crate::clock::now_secs()),
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
        .into(),
        runs: args.runs,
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

type Editor = SceneLoop<MacroquadRenderer, MockAudio>;

/// Open the game in `dir` in the editor (window hidden, real renderer)
/// and play `frames` frames, the pointer moving over the view.
fn time_editor(dir: &Path, frames: u32, classes: ClassDB) -> Result<Timed, String> {
    struct State {
        editor: Option<Editor>,
        stepper: FrameStepper,
        timed: Timed,
        error: Option<String>,
    }
    let classes = Arc::new(crate::cli::with_library(classes));
    let state = Rc::new(RefCell::new(State {
        editor: None,
        stepper: FrameStepper::new(),
        timed: Timed::default(),
        error: None,
    }));
    let inner = state.clone();
    let dir = dir.to_path_buf();
    ember_render_macroquad::run_hidden("Ember", move || {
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
                MacroquadRenderer::offscreen(EDITOR_W as u32, EDITOR_H as u32),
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
        let start = Instant::now();
        let going = s.stepper.frame(editor, 1.0 / 60.0);
        let work = start.elapsed().as_secs_f64() * 1000.0;
        editor.rendering_mut().wait_for_gpu();
        s.timed
            .frames
            .push((work, start.elapsed().as_secs_f64() * 1000.0));
        s.timed.nodes = editor.tree.len();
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
            peak_mb: Some(mb),
            nodes: 10,
            draw_calls: None,
        }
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
    fn the_warm_up_is_left_out() {
        let timed = Timed {
            load_ms: 4.0,
            frames: vec![(50.0, 60.0), (1.0, 2.0), (1.0, 2.0), (3.0, 4.0)],
            nodes: 7,
            render: Default::default(),
        };
        let r = CaseResult::from_timed("x", &timed, 1, Some(100.0));
        assert_eq!(r.draw_calls, None, "no draws counted, no guess");
        assert_eq!(r.frames, 3);
        assert_eq!(r.frame.max, 4.0);
        assert!((r.work.mean - 5.0 / 3.0).abs() < 1e-9);
        assert_eq!((r.load_ms, r.nodes, r.peak_mb), (4.0, 7, Some(100.0)));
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
            .map(|c| (c.case.as_str(), c.what))
            .collect();
        assert_eq!(worse, [("big", "mean frame")]);
        // p95 past twice the tolerance, memory past it.
        let now2 = report(vec![result("big", 10.0, 18.1, 260.0)]);
        let worse2: Vec<&str> = compare(&base, &now2, 25)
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
        assert!(parse("--fast").unwrap_err().contains("unknown option"));
        let m = Machine::here(Some("my-mac"));
        assert_eq!(
            parse("").unwrap().baseline_path(&m),
            Path::new(".").join("perf/baselines/my-mac.json")
        );
    }

    #[test]
    fn every_game_case_has_its_folder() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut names = std::collections::BTreeSet::new();
        for c in SUITE {
            assert!(names.insert(c.name), "two cases named {}", c.name);
            if let Kind::Game { dir, hands } = c.kind {
                assert!(
                    root.join(dir).join("game.eproject").is_file(),
                    "{}: no game in {dir}",
                    c.name
                );
                if let Some(h) = hands {
                    crate::pictures::InputScript::parse(h).unwrap();
                }
            }
        }
    }
}
