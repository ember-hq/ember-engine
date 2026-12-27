//! How long carving takes (v0.5 C1, ADR-119): three scenes, each cut
//! after cut, timing the cut, the split test (connected pieces) and the
//! convex pieces for physics.
//!
//! `cargo run --release -p ember-core --example carve_bench`
//!
//! The same scenes run on the web through `bench_report` with a clock
//! the page gives (ADR-119 says how the numbers were taken).

use ember_core::carve::{Connectivity, Mask, PieceSettings};
use glam::Vec2;

/// One cut of a scene.
type Cut = Box<dyn Fn(&mut Mask)>;

#[derive(Default)]
struct Times {
    carve: Vec<f64>,
    split: Vec<f64>,
    pieces: Vec<f64>,
    counts: Vec<usize>,
}

fn stat(v: &[f64]) -> String {
    let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
    let max = v.iter().copied().fold(0.0, f64::max);
    format!("{:.4} / {:.4}", mean * 1000.0, max * 1000.0)
}

/// Time `cuts` on `mask`, rebuilding the split test and the pieces after
/// each, with `now` in seconds.
fn run(mask: &mut Mask, cuts: &[&dyn Fn(&mut Mask)], now: &dyn Fn() -> f64) -> Times {
    let s = PieceSettings::default();
    let mut t = Times::default();
    for cut in cuts {
        let t0 = now();
        cut(mask);
        let t1 = now();
        let parts = mask.components(Connectivity::Four);
        let t2 = now();
        let p = mask.pieces(&s);
        let t3 = now();
        t.carve.push(t1 - t0);
        t.split.push(t2 - t1);
        t.pieces.push(t3 - t2);
        t.counts.push(p.pieces.len());
        std::hint::black_box(parts);
    }
    t
}

/// The report: one line per scene.
pub fn bench_report(now: &dyn Fn() -> f64) -> String {
    let mut out = String::from(
        "scene | cuts | cut ms mean / max | split test ms mean / max | pieces ms mean / max | pieces at the end\n---|---|---|---|---|---\n",
    );
    let mut line = |name: &str, t: Times| {
        out += &format!(
            "{name} | {} | {} | {} | {} | {}\n",
            t.carve.len(),
            stat(&t.carve),
            stat(&t.split),
            stat(&t.pieces),
            t.counts.last().copied().unwrap_or(0)
        );
    };

    // A. The physics bench's trunk, 40 × 200 px: a notch from the right
    // in 5 chops, then a back cut from the left in 10, through.
    let mut cuts: Vec<Cut> = Vec::new();
    for d in [3.0, 6.0, 9.0, 12.0, 13.0] {
        cuts.push(Box::new(move |m: &mut Mask| {
            m.carve_wedge(
                Vec2::new(40.0 - d, 30.0),
                Vec2::new(1.0, -1.0),
                Vec2::new(1.0, 0.0),
            );
        }));
    }
    for k in 1..=10 {
        cuts.push(Box::new(move |m: &mut Mask| {
            m.carve_line(
                Vec2::new(-1.0, 34.0),
                Vec2::new(3.0 * k as f32 - 1.0, 34.0),
                2.0,
            );
        }));
    }
    let refs: Vec<&dyn Fn(&mut Mask)> = cuts.iter().map(|c| c.as_ref()).collect();
    line(
        "A. trunk 40×200, notch + back cut",
        run(&mut Mask::full(40, 200), &refs, now),
    );

    // B. The felling close-up: a 30 cm pine at 8× (58 px wide), 400 px
    // of trunk. 40 axe strokes open a notch on the right, alternating
    // high and low; 30 more cut the back notch from the left.
    let mut cuts: Vec<Cut> = Vec::new();
    for k in 0..40 {
        let high = k % 2 == 0;
        let dir = if high {
            Vec2::new(-1.0, 0.7)
        } else {
            Vec2::new(-1.0, -0.2)
        };
        let y = if high { 290.0 } else { 312.0 };
        cuts.push(Box::new(move |m: &mut Mask| {
            m.bite(Vec2::new(70.0, y), dir, 5.0, 7.0);
        }));
    }
    for k in 0..30 {
        let high = k % 2 == 0;
        let dir = if high {
            Vec2::new(1.0, 0.7)
        } else {
            Vec2::new(1.0, -0.2)
        };
        let y = if high { 280.0 } else { 300.0 };
        cuts.push(Box::new(move |m: &mut Mask| {
            m.bite(Vec2::new(-12.0, y), dir, 5.0, 7.0);
        }));
    }
    let refs: Vec<&dyn Fn(&mut Mask)> = cuts.iter().map(|c| c.as_ref()).collect();
    line(
        "B. close-up pine 58×400, 70 axe strokes",
        run(&mut Mask::full(58, 400), &refs, now),
    );

    // C. Digging: 512 × 256 px of ground, 60 round holes along a tunnel.
    let mut cuts: Vec<Cut> = Vec::new();
    for k in 0..60 {
        let c = Vec2::new(20.0 + k as f32 * 8.0, 60.0 + (k as f32 * 0.4).sin() * 40.0);
        cuts.push(Box::new(move |m: &mut Mask| {
            m.carve_circle(c, 10.0);
        }));
    }
    let refs: Vec<&dyn Fn(&mut Mask)> = cuts.iter().map(|c| c.as_ref()).collect();
    line(
        "C. ground 512×256, 60 holes",
        run(&mut Mask::full(512, 256), &refs, now),
    );
    out
}

#[allow(dead_code)]
fn main() {
    let start = std::time::Instant::now();
    let now = move || start.elapsed().as_secs_f64();
    // Warm up, then measure.
    bench_report(&now);
    print!("{}", bench_report(&now));
}
