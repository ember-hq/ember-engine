//! The five yards the numbers are taken from.

use ember_matter::mats::*;
use ember_matter::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    Settled,
    Fire,
    Blizzard,
    Thaw,
    Stirred,
}
pub const SCENES: [(Scene, &str); 5] = [
    (Scene::Settled, "settled yard"),
    (Scene::Fire, "yard with a fire"),
    (Scene::Blizzard, "blizzard"),
    (Scene::Thaw, "thaw"),
    (Scene::Stirred, "everything stirred"),
];

/// A slow wave between -1 and 1, whole numbers only.
fn wave(x: usize, length: usize) -> i32 {
    let half = (length / 2) as i32;
    let t = (x % length) as i32;
    let d = (t - half).abs() * 200 / half - 100; // 100..-100..100
    d * (200 - d.abs()) / 100
}

pub fn ground(x: usize, w: usize, h: usize) -> usize {
    let base = (h * 8 / 10) as i32 + wave(x, 180) * 3 / 100 + wave(x + 40, 67) / 100;
    base as usize + pond(x, w)
}
fn pond(x: usize, w: usize) -> usize {
    let (mid, half) = ((w / 5) as i32, (w / 11) as i32);
    let d = (x as i32 - mid).abs();
    if d >= half {
        0
    } else {
        (13 - 13 * d * d / (half * half)) as usize
    }
}

pub fn build(scene: Scene, w: usize, h: usize) -> World {
    let cold = -8.0;
    let mut g = World::new(w, h, 0x9e37_79b9, cold);
    let cell = |mat, mass, h| Cell {
        mat,
        life: 0,
        mass,
        h,
    };
    for x in 1..w - 1 {
        let top = ground(x, w, h);
        for y in top..h - 1 {
            let stone = ((x / 3) as u32).wrapping_mul(374_761_393)
                ^ ((y / 2) as u32).wrapping_mul(668_265_263);
            let stone = (stone >> 9) & 127 == 0;
            g.put(x, y, cell(if stone { STONE } else { SOIL }, 0, cold));
        }
        let level = h * 8 / 10 + 3;
        if pond(x, w) > 0 {
            for y in level..top {
                g.put(
                    x,
                    y,
                    if y < level + 2 {
                        cell(ICE, 917, -4.0)
                    } else {
                        cell(WATER, 1000, MELT + 2.0)
                    },
                );
            }
        }
        let top = top.min(if pond(x, w) > 0 { level } else { top });
        let deep = (13 + wave(x + 20, 150) * 5 / 100 + wave(x, 41) * 2 / 100) as usize;
        // Settled snow under a few pixels of fresh.
        for j in 1..=deep {
            g.put(
                x,
                top - j,
                cell(SNOW, if j + 4 > deep { 100 } else { 250 }, cold),
            );
        }
    }
    let log = |g: &mut World, x: usize, y: usize, len: usize, thick: usize, wet: u16| {
        for j in 0..thick {
            for i in 0..len {
                g.put(x + i, y + j, cell(WOOD, wet, cold));
            }
        }
    };
    // Lean-tos with snow on them, one each 300 px, and wet logs.
    for n in 0..(w / 300).max(1) {
        let x = w * 2 / 5 + n * 300;
        if x + 130 >= w {
            break;
        }
        let y = h * 8 / 10 - 56;
        for i in 0..80 {
            for j in 0..3 {
                g.put(x + i, y + i / 5 + j, cell(WOOD, 300, cold));
            }
            for j in 1..8 {
                g.put(x + i, y + i / 5 - j, cell(SNOW, 150, cold));
            }
        }
        for y in y + 3..ground(x + 6, w, h) {
            for i in 0..4 {
                g.put(x + 6 + i, y, cell(WOOD, 300, cold));
            }
        }
        if scene == Scene::Fire {
            let (fx, r) = (x + 62, 22);
            for i in fx - r..fx + r {
                for y in h * 8 / 10 - 40..ground(i, w, h) {
                    if y > h * 8 / 10 - 20 {
                        g.put(i, y, cell(AIR, 0, cold));
                    }
                }
            }
            let y = ground(fx, w, h);
            // Crossed logs with gaps, already burning well.
            log(&mut g, fx - 14, y - 4, 28, 4, 0);
            for i in [fx - 12, fx - 4, fx + 5] {
                log(&mut g, i, y - 9, 5, 5, 0);
            }
            log(&mut g, fx - 12, y - 13, 24, 4, 40);
            log(&mut g, fx - 7, y - 21, 4, 8, 200);
            log(&mut g, fx + 3, y - 21, 4, 8, 0);
            for i in fx - 14..fx + 14 {
                for y in y - 13..y - 2 {
                    if g.cells[y * w + i].mat == WOOD && (i + y) % 3 != 0 {
                        g.put(i, y, cell(EMBER, 1000, 650.0));
                    }
                }
            }
        }
        log(&mut g, x + 104, ground(x + 110, w, h) - 24, 24, 7, 400);
    }
    match scene {
        Scene::Blizzard => {
            g.flakes = (w / 80) as u32;
            g.wind = 120;
        }
        Scene::Thaw => {
            // Well into it: the snow is half melted already.
            for c in &mut g.cells {
                if c.mat == SNOW {
                    c.h = MELT * 0.5;
                }
            }
            g.set_ambient(8.0);
            g.sky = 600.0;
        }
        Scene::Stirred => {
            // Half the sky filled with a mix, as in the first rough test.
            let mut s = 12345u32;
            for y in 1..h * 8 / 10 - 20 {
                for x in 1..w - 1 {
                    s ^= s << 13;
                    s ^= s >> 17;
                    s ^= s << 5;
                    match s % 100 {
                        0..30 => g.put(x, y, cell(SNOW, 200, -2.0)),
                        30..45 => g.put(x, y, cell(WATER, 1000, MELT + 4.0)),
                        45..50 => g.put(
                            x,
                            y,
                            Cell {
                                mat: SMOKE,
                                life: 250,
                                mass: 0,
                                h: 20.0,
                            },
                        ),
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }
    g.wake_all();
    g
}
