//! Step times of the benchmark scenes on Ember's physics (ADR-118):
//!
//! ```text
//! cargo run --release -p ember-physics --example step_times
//! ```
//!
//! Prints mean / p95 / max milliseconds per step for the felling scene,
//! the 300-log and 1000-log piles, and the pile at rest. Compare with the
//! v0.5 benchmark (box2d-rust 1.4: 1000 logs 0.78 / 2.20 / 2.48 ms;
//! Box2D C: 0.32 / 1.10 / 1.42 ms on an M2 Pro).

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::OnceLock;
use std::time::Instant;

fn now_ms() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn line(name: &str, samples: &[f64]) {
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    if s.is_empty() {
        return;
    }
    let mean = s.iter().sum::<f64>() / s.len() as f64;
    let p95 = s[((s.len() - 1) as f64 * 0.95).round() as usize];
    let max = s[s.len() - 1];
    println!("{name:<28} {mean:>8.3} {p95:>8.3} {max:>8.3}");
}

fn main() {
    println!(
        "{:<28} {:>8} {:>8} {:>8}",
        "scene (ms per step)", "mean", "p95", "max"
    );
    let fell = common::felling(&common::Fell::default(), now_ms);
    line("felling (1 trunk)", &fell.step_ms);
    let small = common::pile(300, 1200, true, now_ms);
    line("300-log pile, busy", &small.busy_ms);
    line("300-log pile, at rest", &small.rest_ms);
    let big = common::pile(1000, 1200, true, now_ms);
    let all: Vec<f64> = big.busy_ms.iter().chain(&big.rest_ms).copied().collect();
    line("1000-log pile, busy", &big.busy_ms);
    line("1000-log pile, all", &all);
    println!(
        "1000-log pile: {} escaped, {} awake at the end, hash {:016x}",
        big.escaped, big.awake_at_end, big.hash
    );
}
