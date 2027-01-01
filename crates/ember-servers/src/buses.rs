//! A mix's effects and ducking (ADR-157), as buses: one for each group,
//! each into its parent or the output.
//!
//! [`Mix::graph`] is what both backends build from. The desktop's mixer
//! runs it as [`Buses`]; a page builds the browser's own nodes from it.

use crate::mixer::RAMP_SECONDS;
use crate::sound::{EFFECTS, Mix, SoundEffect};

/// The most frames mixed in one go.
pub(crate) const BLOCK: usize = 512;

/// One group's bus.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Bus {
    /// The bus it goes into; `None`: the output.
    pub parent: Option<usize>,
    pub effects: Vec<SoundEffect>,
}

/// One ducking rule, by bus.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Duck {
    pub lower: usize,
    pub under: usize,
    pub to: f32,
    pub attack: f32,
    pub release: f32,
}

/// The buses of a mix. Empty when it has no effect and no ducking: the
/// volumes say it all then.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Graph {
    pub buses: Vec<Bus>,
    pub ducks: Vec<Duck>,
}

impl Graph {
    /// Whether `bus` is `of`, or inside it.
    pub fn inside(&self, bus: usize, of: usize) -> bool {
        std::iter::successors(Some(bus), |&b| self.buses.get(b)?.parent).any(|b| b == of)
    }
}

impl Mix {
    /// The buses this mix needs.
    pub fn graph(&self) -> Graph {
        let plain = self.ducking().is_empty() && self.groups().iter().all(|g| g.effects.is_empty());
        if plain {
            Graph::default()
        } else {
            self.full_graph()
        }
    }

    /// A bus for every group, whether or not the mix needs them: what
    /// measuring each group takes.
    pub fn full_graph(&self) -> Graph {
        let groups = self.groups();
        let at = |name: &str| groups.iter().position(|g| g.name == name);
        Graph {
            buses: groups
                .iter()
                .map(|g| Bus {
                    parent: g.parent.as_deref().and_then(at),
                    effects: g.effects.clone(),
                })
                .collect(),
            ducks: self
                .ducking()
                .iter()
                .filter_map(|d| {
                    Some(Duck {
                        lower: at(&d.lower)?,
                        under: at(&d.under)?,
                        to: d.to,
                        attack: d.attack,
                        release: d.release,
                    })
                })
                .collect(),
        }
    }

    /// The bus of a sound of `group`: that group's, else `effects`'.
    pub fn bus_of(&self, group: &str) -> usize {
        let at = |name: &str| self.groups().iter().position(|g| g.name == name);
        at(group).or_else(|| at(EFFECTS)).unwrap_or(0)
    }
}

/// What a sample below this is: nothing. A tail would else go on for
/// ever in numbers too small to hear and slow to work with.
fn settled(x: f32) -> f32 {
    if x.abs() < 1e-15 { 0.0 } else { x }
}

enum Fx {
    Echo {
        line: Vec<[f32; 2]>,
        at: usize,
        feedback: f32,
        mix: f32,
    },
    /// A second-order filter, as the browser's `BiquadFilterNode`.
    Filter {
        b: [f32; 3],
        a: [f32; 2],
        z: [[f32; 2]; 2],
    },
}

impl Fx {
    fn new(effect: SoundEffect, rate: u32) -> Self {
        let filter = |hertz: f32, high: bool| {
            let turn = std::f32::consts::TAU * hertz.min(rate as f32 * 0.49) / rate as f32;
            let (sin, cos) = turn.sin_cos();
            let alpha = sin / std::f32::consts::SQRT_2;
            let a0 = 1.0 + alpha;
            let (edge, middle) = if high {
                ((1.0 + cos) / 2.0, -(1.0 + cos))
            } else {
                ((1.0 - cos) / 2.0, 1.0 - cos)
            };
            Fx::Filter {
                b: [edge / a0, middle / a0, edge / a0],
                a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
                z: [[0.0; 2]; 2],
            }
        };
        match effect {
            SoundEffect::Echo {
                seconds,
                feedback,
                mix,
            } => Fx::Echo {
                line: vec![[0.0; 2]; ((seconds * rate as f32).round() as usize).max(1)],
                at: 0,
                feedback,
                mix,
            },
            SoundEffect::LowPass { hertz } => filter(hertz, false),
            SoundEffect::HighPass { hertz } => filter(hertz, true),
        }
    }

    fn run(&mut self, frames: &mut [[f32; 2]]) {
        match self {
            Fx::Echo {
                line,
                at,
                feedback,
                mix,
            } => {
                for frame in frames {
                    let back = line[*at];
                    for side in 0..2 {
                        line[*at][side] = settled(frame[side] + back[side] * *feedback);
                        frame[side] += back[side] * *mix;
                    }
                    *at = (*at + 1) % line.len();
                }
            }
            Fx::Filter { b, a, z } => {
                for frame in frames {
                    for side in 0..2 {
                        let x = frame[side];
                        let y = b[0] * x + z[0][side];
                        z[0][side] = settled(b[1] * x - a[0] * y + z[1][side]);
                        z[1][side] = settled(b[2] * x - a[1] * y);
                        frame[side] = y;
                    }
                }
            }
        }
    }
}

struct State {
    frames: Vec<[f32; 2]>,
    /// What ducking leaves of each frame.
    left: Vec<f32>,
    fx: Vec<Fx>,
}

/// A [`Graph`] with what it takes to run it: all its memory is taken
/// here, none while it mixes.
#[derive(Default)]
pub struct Buses {
    rate: u32,
    graph: Graph,
    states: Vec<State>,
    /// The buses, each before the one it goes into.
    order: Vec<usize>,
    /// How far each ducking rule has come, 0 to 1.
    ducked: Vec<f32>,
    /// Up to which frame of this block something sounds under each rule.
    until: Vec<usize>,
    /// The loudest sample each bus put out since they were last taken.
    peaks: Vec<f32>,
}

impl Buses {
    pub fn new(graph: Graph, rate: u32) -> Self {
        let rate = rate.max(1);
        let states = graph
            .buses
            .iter()
            .map(|bus| State {
                frames: vec![[0.0; 2]; BLOCK],
                left: vec![1.0; BLOCK],
                fx: bus.effects.iter().map(|&e| Fx::new(e, rate)).collect(),
            })
            .collect();
        let depth = |b: usize| {
            std::iter::successors(Some(b), |&b| graph.buses[b].parent)
                .take(graph.buses.len())
                .count()
        };
        let mut order: Vec<usize> = (0..graph.buses.len()).collect();
        order.sort_by_key(|&b| std::cmp::Reverse(depth(b)));
        Self {
            rate,
            states,
            order,
            ducked: vec![0.0; graph.ducks.len()],
            until: vec![0; graph.ducks.len()],
            peaks: vec![0.0; graph.buses.len()],
            graph,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// The same at another rate. It takes memory.
    pub(crate) fn set_rate(&mut self, rate: u32) {
        if rate != self.rate {
            let ducked = std::mem::take(&mut self.ducked);
            *self = Self::new(std::mem::take(&mut self.graph), rate);
            self.ducked = ducked;
        }
    }

    /// The loudest sample of each bus since this was last asked.
    pub(crate) fn take_peaks(&mut self) -> Vec<f32> {
        let peaks = self.peaks.clone();
        self.peaks.fill(0.0);
        peaks
    }

    /// Ready for a block of `frames`.
    pub(crate) fn clear(&mut self, frames: usize) {
        for state in &mut self.states {
            state.frames[..frames].fill([0.0; 2]);
            state.left[..frames].fill(1.0);
        }
        self.until.fill(0);
    }

    /// Where a voice of `bus` draws; `None` for a bus that is not there.
    pub(crate) fn frames(&mut self, bus: usize) -> Option<&mut [[f32; 2]]> {
        self.states.get_mut(bus).map(|s| &mut s.frames[..])
    }

    /// A voice of `bus` was heard for this block's first `frames`.
    pub(crate) fn sounded(&mut self, bus: usize, frames: usize) {
        for (rule, until) in self.graph.ducks.iter().zip(&mut self.until) {
            if self.graph.inside(bus, rule.under) {
                *until = (*until).max(frames);
            }
        }
    }

    /// Duck, run the effects and add the block into `out`.
    pub(crate) fn mix_into(&mut self, out: &mut [[f32; 2]]) {
        let n = out.len();
        for (i, rule) in self.graph.ducks.iter().enumerate() {
            let step = |seconds: f32| 1.0 / (self.rate as f32 * seconds.max(RAMP_SECONDS));
            let (down, up) = (step(rule.attack), step(rule.release));
            let mut come = self.ducked[i];
            for (frame, left) in self.states[rule.lower].left[..n].iter_mut().enumerate() {
                let to = if frame < self.until[i] { down } else { -up };
                come = (come + to).clamp(0.0, 1.0);
                *left *= 1.0 - (1.0 - rule.to) * come;
            }
            self.ducked[i] = come;
        }
        for &b in &self.order {
            let mut frames = std::mem::take(&mut self.states[b].frames);
            let left = std::mem::take(&mut self.states[b].left);
            let state = &mut self.states[b];
            for fx in &mut state.fx {
                fx.run(&mut frames[..n]);
            }
            let into = match self.graph.buses[b].parent {
                Some(parent) => &mut self.states[parent].frames[..n],
                None => &mut *out,
            };
            let mut peak = self.peaks[b];
            for ((into, frame), left) in into.iter_mut().zip(&frames[..n]).zip(&left) {
                let (l, r) = (frame[0] * left, frame[1] * left);
                into[0] += l;
                into[1] += r;
                peak = peak.max(l.abs()).max(r.abs());
            }
            self.peaks[b] = peak;
            self.states[b].frames = frames;
            self.states[b].left = left;
        }
    }
}
