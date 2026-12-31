use crate::yards;

use ember_matter::{mats::*, *};
use yards::*;

fn cell(mat: u8, mass: u16, h: f32) -> Cell {
    Cell {
        mat,
        life: 0,
        mass,
        h,
    }
}

#[test]
fn a_cell_is_eight_bytes() {
    assert_eq!(size_of::<Cell>(), 8);
}

#[test]
fn the_same_seed_gives_the_same_world() {
    for (scene, name) in SCENES {
        let run = || {
            let mut g = build(scene, 320, 180);
            for _ in 0..400 {
                g.step();
            }
            g.hash()
        };
        assert_eq!(run(), run(), "{name}");
    }
}

/// Water is only ever moved: what is there, plus what left as steam, is what
/// was there plus what fell as snow. To the last unit.
#[test]
fn water_is_conserved() {
    for (scene, name) in SCENES {
        for heat in [1, 4] {
            let mut g = build(scene, 256, 144);
            g.set_heat_every(heat);
            g.set_water_speed(4.0);
            g.set_fire_speed(3.0);
            let start = g.water();
            for t in 0..1200 {
                g.step();
                if t % 200 == 0 {
                    assert_eq!(
                        g.water() + g.steam_out,
                        start + g.snow_in,
                        "{name}, tick {t}"
                    );
                }
            }
            assert_eq!(g.water() + g.steam_out, start + g.snow_in, "{name}");
        }
    }
}

#[test]
fn snow_at_rest_sleeps() {
    let mut g = World::new(192, 128, 7, -8.0);
    for x in 60..130 {
        for y in 20..50 {
            g.put(x, y, cell(SNOW, 250, -8.0));
        }
    }
    for _ in 0..1500 {
        g.step();
    }
    assert!(g.still(), "nothing moves");
    assert!(g.asleep(), "and nothing warms or cools");
    assert_eq!(g.count(SNOW), 70 * 30);
    let before = g.hash();
    g.step();
    assert_eq!((g.stats.visited, g.stats.heated), (0, 0));
    assert_eq!(g.hash(), before);
}

#[test]
fn snow_wakes_when_its_support_goes() {
    let mut g = World::new(128, 128, 7, -8.0);
    for x in 40..80 {
        g.put(x, 60, cell(WOOD, 0, -8.0));
        g.put(x, 59, cell(SNOW, 200, -8.0));
    }
    for _ in 0..800 {
        g.step();
    }
    assert!(g.still());
    for x in 40..80 {
        g.put(x, 60, cell(AIR, 0, -8.0));
    }
    for _ in 0..200 {
        g.step();
    }
    assert!(
        (40..80).all(|x| g.cells[59 * 128 + x].mat == AIR),
        "it fell"
    );
}

#[test]
fn a_puddle_freezes_and_melts_back() {
    let mut g = World::new(128, 64, 7, -20.0);
    for x in 1..127 {
        g.put(x, 62, cell(WATER, 1000, MELT + 4.0));
    }
    let mass = g.water();
    let mut frozen_at = 0;
    for t in 0..80_000 {
        g.step();
        if g.count(WATER) == 0 {
            frozen_at = t;
            break;
        }
    }
    assert!(frozen_at > 0, "it froze");
    assert_eq!(g.water(), mass);
    g.set_ambient(20.0);
    let mut melted_at = 0;
    for t in 0..80_000 {
        g.step();
        if g.count(ICE) == 0 {
            melted_at = t;
            break;
        }
    }
    println!("froze in {frozen_at} ticks, melted in {melted_at}");
    assert!(melted_at > 0, "it melted");
    assert_eq!(g.water(), mass);
}

/// Ice at 0 degrees next to warm air stays at 0 until its latent heat is in.
#[test]
fn melting_takes_the_latent_heat() {
    let mut g = World::new(64, 64, 7, 10.0);
    g.put(30, 62, cell(ICE, 917, -0.01));
    let mut ticks = 0;
    while g.count(ICE) == 1 {
        g.step();
        ticks += 1;
        assert!(ticks < 100_000);
    }
    let mut g = World::new(64, 64, 7, 10.0);
    g.put(30, 62, cell(ICE, 917, -0.01));
    let mut warm = 0;
    while g.cells[62 * 64 + 30].h < 1.0 {
        g.step();
        warm += 1;
    }
    println!("first degree's worth of heat {warm} ticks, melting {ticks}");
    assert!(ticks > warm * 50);
}

#[test]
fn pressed_snow_is_denser_and_keeps_its_water() {
    let mut g = build(Scene::Settled, 320, 180);
    let start = g.water();
    for x in 100..120 {
        let y = (1..179).find(|&y| !open(g.cells[y * 320 + x].mat)).unwrap();
        g.press(x, y);
    }
    assert!(g.count(PACKED) > 0);
    assert_eq!(g.water(), start);
}

#[test]
fn how_often_heat_runs_changes_little() {
    // The snow left part of the way through a thaw, at each rate.
    let left = |n| {
        let mut g = build(Scene::Thaw, 320, 180);
        g.set_heat_every(n);
        [150, 150, 300, 600].map(|ticks| {
            for _ in 0..ticks {
                g.step();
            }
            g.count(SNOW) as f64
        })
    };
    let every = left(1);
    println!("heat each tick: {every:?} snow pixels left after 150, 300, 600, 1200 ticks");
    for n in [2, 4, 8] {
        let l = left(n);
        println!("heat one tick in {n}: {l:?}");
        for (a, b) in l.iter().zip(every) {
            assert!((a / b - 1.0).abs() < 0.05, "one in {n}");
        }
    }
}

/// The blocks are not to be seen in the result: a flat layer melts evenly.
#[test]
fn blocks_leave_no_seams() {
    for n in [1, 4] {
        let mut g = World::new(256, 128, 7, 15.0);
        g.set_heat_every(n);
        for x in 1..255 {
            for y in 100..127 {
                g.put(x, y, cell(SOIL, 0, -5.0));
            }
            g.put(x, 99, cell(ICE, 917, -5.0));
        }
        for _ in 0..4000 {
            g.step();
        }
        let row = |x: usize| g.cells[99 * 256 + x].h;
        for x in 2..254 {
            assert!(
                (row(x) - row(128)).abs() < 1.0,
                "one in {n}, column {x}: {} against {}",
                row(x),
                row(128)
            );
        }
    }
}
