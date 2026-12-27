//! Small costs, timed in loops (v0.5 Q11, ADR-131): the `micro` case of
//! `ember-editor perf`.
//!
//! What one call costs where a frame's time does not show it: a typed
//! signal's `emit` with 0, 1, 10 and 100 handlers, a node made, attached
//! and removed. No window: the signals run in a tree stepped once with
//! the mock servers. The calls between Luau and the engine are timed by
//! the `calls` case, from Luau (`perf/calls`).
//!
//! Each number is nanoseconds a call: the loop is sized to last about
//! two milliseconds, run [`ROUNDS`] times, and the median round is kept.

use super::Number;
use ember_core::math::Rect;
use ember_core::{FrameStepper, MainLoop, Object};
use ember_scene::{Node, Node2D, NodeContext, NodeName, NodeTree, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use std::any::Any;
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Rounds of each loop; the median is kept.
pub const ROUNDS: usize = 21;

/// How long one round should last.
const ROUND: Duration = Duration::from_millis(2);

/// Nanoseconds one call of `f` takes: the median of [`ROUNDS`] rounds.
pub fn time_ns(mut f: impl FnMut()) -> f64 {
    // Size the loop: four times longer until a round lasts long enough.
    let mut calls: u64 = 16;
    loop {
        let start = Instant::now();
        for _ in 0..calls {
            f();
        }
        if start.elapsed() >= ROUND || calls >= 1 << 26 {
            break;
        }
        calls *= 4;
    }
    let mut rounds: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..calls {
                f();
            }
            start.elapsed().as_secs_f64() * 1e9 / calls as f64
        })
        .collect();
    rounds.sort_by(f64::total_cmp);
    rounds[rounds.len() / 2]
}

/// The signal the bench emits.
struct Tick(u64);

/// A node whose first `process` times the signals.
struct Bench {
    name: String,
    done: bool,
    out: Arc<Mutex<Vec<Number>>>,
}

impl Object for Bench {
    fn class_name() -> &'static str {
        "PerfBench"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl NodeName for Bench {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Node for Bench {
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        if self.done {
            return;
        }
        self.done = true;
        let me = ctx.current_id();
        let mut numbers = Vec::new();
        for handlers in [0u64, 1, 10, 100] {
            let heard = Arc::new(AtomicU64::new(0));
            let connections: Vec<_> = (0..handlers)
                .map(|_| {
                    let heard = heard.clone();
                    ctx.connect_scoped::<Tick>(me, move |_, tick| {
                        heard.fetch_add(black_box(tick.0), Ordering::Relaxed);
                    })
                })
                .collect();
            // Every handler must hear every emit, or the number is of
            // something else.
            heard.store(0, Ordering::Relaxed);
            ctx.emit(Tick(1));
            let all_heard = heard.load(Ordering::Relaxed) == handlers;
            let ns = time_ns(|| ctx.emit(Tick(1)));
            drop(connections);
            let plural = if handlers == 1 { "" } else { "s" };
            numbers.push(Number {
                name: if all_heard {
                    format!("signal: emit to {handlers} handler{plural}")
                } else {
                    format!("signal: emit to {handlers} handler{plural} (NOT ALL HEARD)")
                },
                value: ns,
                unit: "ns".into(),
            });
        }
        if let Ok(mut out) = self.out.lock() {
            out.extend(numbers);
        }
    }
}

/// A signal's `emit`, through a tree stepped once.
fn signals() -> Vec<Number> {
    let out = Arc::new(Mutex::new(Vec::new()));
    let mut tree = NodeTree::new();
    let root = tree.insert(Bench {
        name: "Bench".into(),
        done: false,
        out: out.clone(),
    });
    tree.set_root(root);
    let mut game = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 320.0, 180.0),
    );
    if game.init() {
        FrameStepper::new().frame(&mut game, 1.0 / 60.0);
    }
    let measured = out.lock().map(|o| o.clone());
    measured.unwrap_or_default()
}

/// A node made, put under a parent and removed again, on a bare tree:
/// the tree's own bookkeeping, without `ready` or a script.
fn nodes() -> Vec<Number> {
    let mut tree = NodeTree::new();
    let root = tree.insert(Node2D::new());
    tree.set_root(root);
    let ns = time_ns(|| {
        let id = tree.insert(Node2D::new());
        let _ = tree.attach(id, root);
        black_box(tree.remove(id));
    });
    vec![Number {
        name: "tree: make a Node2D, attach it, remove it".into(),
        value: ns,
        unit: "ns".into(),
    }]
}

/// Every small cost.
pub fn run() -> Vec<Number> {
    let mut numbers = signals();
    numbers.extend(nodes());
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_is_timed() {
        let mut calls = 0u64;
        let ns = time_ns(|| calls += 1);
        assert!((0.0..1e6).contains(&ns), "{ns}");
        assert!(calls > ROUNDS as u64);
    }

    #[test]
    fn every_small_cost_is_measured_and_every_handler_hears() {
        let numbers = run();
        let names: Vec<&str> = numbers.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "signal: emit to 0 handlers",
                "signal: emit to 1 handler",
                "signal: emit to 10 handlers",
                "signal: emit to 100 handlers",
                "tree: make a Node2D, attach it, remove it",
            ]
        );
        assert!(numbers.iter().all(|n| n.value > 0.0 && n.unit == "ns"));
    }
}
