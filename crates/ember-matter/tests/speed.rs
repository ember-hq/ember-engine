//! How long a step takes, by scene: run by hand,
//! `cargo test -p ember-matter --release --test speed -- --ignored --nocapture`.

mod yards;

use std::time::Instant;
use yards::*;

#[test]
#[ignore = "a measure, not a check"]
fn how_long_a_step_takes() {
    for (scene, name) in SCENES {
        let mut g = build(scene, 780, 360);
        g.set_heat_every(4);
        g.set_water_speed(4.0);
        g.set_fire_speed(3.0);
        let (mut pixels, mut rects) = (vec![0; 780 * 360], Vec::new());
        g.redraw();
        for _ in 0..120 {
            g.step();
        }
        let mut times: Vec<f64> = (0..600)
            .map(|_| {
                let t = Instant::now();
                g.step();
                g.draw(&mut pixels, &mut rects);
                ember_matter::merge(&mut rects);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / 600.0;
        println!(
            "{name:22} mean {mean:.2} ms, slowest in 100 {:.2} ms",
            times[594]
        );
    }
}
