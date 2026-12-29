//! How long a step takes, by scene: run by hand,
//! `cargo test -p ember-matter --release --test speed -- --ignored --nocapture`.

mod valley;
mod yards;

use ember_matter::{World, merge};
use std::time::Instant;
use yards::*;

#[test]
#[ignore = "a measure, not a check"]
fn how_long_a_step_takes() {
    measure(false);
}

/// The same over warm earth in layers, as a `Matter2D` has it.
#[test]
#[ignore = "a measure, not a check"]
fn how_long_a_step_takes_on_warm_earth() {
    measure(true);
}

fn measure(earth: bool) {
    for (scene, name) in SCENES {
        let mut g = build(scene, 780, 360);
        if earth {
            g.set_ground(Some(4.0), 12.0);
            for x in 1..779 {
                let top = ground(x, 780, 360) as i32;
                g.fill_rect(
                    x as i32,
                    top,
                    1,
                    359 - top,
                    ember_matter::stuff("soil").unwrap(),
                );
            }
            g.layer_soil(0, 780);
        }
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
            "{name:22} mean {mean:.3} ms, slowest in 100 {:.3} ms",
            times[594]
        );
    }
}

fn ms(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1000.0
}

/// What a window's moves cost, one column of blocks at a time, there and back
/// over 6000 pixels: the move, the picture's new part, and the step after,
/// where blocks catch up and wake.
#[test]
#[ignore = "a measure, not a check"]
fn how_long_a_move_takes() {
    let print = |name: &str, mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{name:34} mean {mean:.2} ms, middle {:.2}, most {:.2}",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    };
    for (w, h) in [(1024, 512), (1024, 640)] {
        let mut g = valley::new_earth(w, h, 700);
        let (mut pixels, mut rects) = (vec![0; w * h], Vec::new());
        g.redraw();
        let mut times: [Vec<f64>; 6] = Default::default();
        for leg in 0..2 {
            for n in 1..90 {
                let x = 700 + 64 * if leg == 0 { n } else { 90 - n };
                for _ in 0..30 {
                    g.step();
                    g.draw(&mut pixels, &mut rects);
                }
                let [cx, cy] = g.corner();
                let (_, dy) = g.off_centre(500.0, (valley::ground(x) - 20 - cy) as f32);
                let dx = if leg == 0 { 1 } else { -1 };
                let _ = cx;
                let i = (dy != 0) as usize;
                times[i].push(ms(|| g.move_by(dx, dy)));
                times[5].push(ms(|| valley::fill_earth(&mut g)));
                times[2].push(ms(|| {
                    g.draw(&mut pixels, &mut rects);
                    merge(&mut rects);
                }));
                times[3 + leg].push(ms(|| g.step()));
            }
        }
        println!("{w} x {h}");
        let [a, b, c, d, e, f] = times;
        print("a move sideways", a);
        print("a move sideways and up or down", b);
        print("filling the new ground", f);
        print("the picture after it", c);
        print("the step after it, new ground", d);
        print("the step after it, coming back", e);
    }
}

/// How large saves are, as text.
#[test]
#[ignore = "a measure, not a check"]
fn how_large_a_save_is() {
    let size = |g: &World| {
        let saved = g.edits();
        let text = saved.clock.len()
            + saved
                .blocks
                .iter()
                .map(|(k, v)| k.len() + v.len() + 6)
                .sum::<usize>();
        format!("{text} bytes, {} blocks", saved.blocks.len())
    };
    let day = |g: &mut World| {
        for t in 0..21_600u32 {
            // A night, a snowfall in the morning, a mild noon.
            let night = t < 8_000;
            g.set_ambient(if night { -14.0 } else { -4.0 });
            g.sky = if night { -60.0 } else { 150.0 };
            g.flakes = ((8_000..12_000).contains(&t) && t % 4 == 0) as u32 * 2;
            g.step();
        }
        g.flakes = 0;
    };
    // A foot of 8 pixels each 14, on what lies there.
    let print = |g: &mut World, x: i32| {
        let cx = g.corner()[0];
        g.press_down(x - cx, 8);
    };
    let mut g = valley::new_earth(1024, 512, 1300);
    day(&mut g);
    println!("an untouched yard after a day: {}", size(&g));
    let [cx, cy] = g.corner();
    let y = valley::ground(1300);
    g.dig_circle((1300 - cx) as f32, (y - cy) as f32, 12.0, true);
    for n in 0..14 {
        print(&mut g, 1320 + n * 14);
    }
    for _ in 0..600 {
        g.step();
    }
    println!("with a hole and 200 px of tracks: {}", size(&g));
    let mut g = valley::new_earth(1024, 512, 1300);
    // 45 pixels a second for 10 minutes.
    for t in 0..36_000 {
        let x = 1300 + t * 3 / 4;
        valley::step_earth(&mut g, x);
        if t % 19 == 0 {
            print(&mut g, x);
        }
    }
    println!("after 10 minutes over new ground: {}", size(&g));
    let (blocks, bytes) = g.away();
    println!("in memory: {blocks} blocks, {bytes} bytes");
    println!("to make the save: {:.1} ms", ms(|| drop(g.edits())));
    let saved = g.edits();
    let mut new = World::window(1024, 512, 7, -8.0, (0, 0));
    println!(
        "to take it back: {:.1} ms",
        ms(|| assert!(new.set_edits(&saved)))
    );
}
