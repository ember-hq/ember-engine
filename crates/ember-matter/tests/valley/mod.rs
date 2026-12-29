//! An endless valley, made from its place alone: soil with stones, settled
//! snow under a little fresh, ponds, and slopes 200 pixels high.
#![allow(dead_code)]

use ember_matter::{mats::*, *};

/// A slow wave between -100 and 100, whole numbers only.
fn wave(x: i32, length: i32) -> i32 {
    let half = length / 2;
    let d = (x.rem_euclid(length) - half).abs() * 200 / half - 100;
    d * (200 - d.abs()) / 100
}

/// Ponds: how deep, and the level of the water.
pub fn pond(x: i32) -> Option<(i32, i32)> {
    let mid = x.div_euclid(900) * 900 + 800;
    let d = (x - mid).abs();
    (d < 50).then(|| (13 - 13 * d * d / 2500, hill(mid) + 4))
}

fn hill(x: i32) -> i32 {
    300 + wave(x, 4000) + wave(x + 40, 330) * 6 / 100 + wave(x, 67) / 100
}

/// The first row of soil.
pub fn ground(x: i32) -> i32 {
    match pond(x) {
        Some((deep, level)) => level + deep,
        None => {
            // Its banks come down to the water.
            let mid = x.div_euclid(900) * 900 + 800;
            let far = (x - mid).abs() - 50;
            let level = hill(mid) + 1;
            if far < 60 {
                (level * (60 - far) + hill(x) * far) / 60
            } else {
                hill(x)
            }
        }
    }
}

/// What is at a place when the world begins.
pub fn at(x: i32, y: i32) -> Option<(u8, u16)> {
    let top = ground(x);
    if y >= top {
        let n = (x.div_euclid(3) as u32).wrapping_mul(374_761_393)
            ^ (y.div_euclid(2) as u32).wrapping_mul(668_265_263);
        return Some((if n >> 9 & 127 == 0 { STONE } else { SOIL }, 0));
    }
    if let Some((_, level)) = pond(x) {
        return (y >= level).then_some((WATER, 1000));
    }
    let deep = 13 + wave(x + 20, 150) * 3 / 100;
    match top - y {
        d if d <= deep - 3 => Some((SNOW, 250)),
        d if d <= deep => Some((SNOW, 100)),
        _ => None,
    }
}

/// Fills what the world asks for. The blocks asked for.
pub fn fill(g: &mut World) -> usize {
    let mut blocks = 0;
    for part in g.wanted() {
        let [x0, y0, w, h] = part;
        let [cx, cy] = g.corner();
        g.begin_fill(part);
        for x in x0..x0 + w {
            for y in y0..y0 + h {
                if let Some((mat, mass)) = at(x, y) {
                    let cell = g.cell_of(Stuff {
                        mat,
                        mass,
                        degrees: None,
                        life: 0,
                    });
                    g.put((x - cx) as usize, (y - cy) as usize, cell);
                }
            }
        }
        g.end_fill(part);
        blocks += (h as usize) / BLOCK;
    }
    blocks
}

pub fn new(w: usize, h: usize, x: i32) -> World {
    let mut g = World::window(w, h, 7, -8.0, (0, 0));
    tune(&mut g);
    look_at(&mut g, x);
    fill(&mut g);
    g
}

pub fn tune(g: &mut World) {
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g.set_fire_speed(3.0);
}

/// Keeps world column `x` and the ground there in the middle.
pub fn look_at(g: &mut World, x: i32) -> bool {
    let [cx, cy] = g.corner();
    let (dx, dy) = g.off_centre((x - cx) as f32, (ground(x) - 20 - cy) as f32);
    g.move_by(dx, dy);
    (dx, dy) != (0, 0)
}

/// One step at world column `x`.
pub fn step(g: &mut World, x: i32) {
    g.step();
    if look_at(g, x) {
        fill(g);
    }
}

/// The cell at a place in the world.
pub fn cell(g: &World, x: i32, y: i32) -> Cell {
    let [cx, cy] = g.corner();
    g.cells[(y - cy) as usize * g.w + (x - cx) as usize]
}

/// The first row of what lies in world column `x`.
pub fn top(g: &World, x: i32) -> i32 {
    let [cx, cy] = g.corner();
    g.surface(x - cx).unwrap() as i32 + cy
}

/// All the water there is, and what left and came.
pub fn all_water(g: &World) -> i64 {
    (g.water() + g.water_away() + g.steam_out) as i64 - g.snow_in as i64
}

/// The same valley as a script fills it: earth in layers over warm ground,
/// each column put from its real top down.
pub fn new_earth(w: usize, h: usize, x: i32) -> World {
    let mut g = World::window(w, h, 7, -8.0, (0, 0));
    tune(&mut g);
    g.set_ground(Some(4.0), 12.0);
    look_at(&mut g, x);
    fill_earth(&mut g);
    g
}

pub fn fill_earth(g: &mut World) {
    for part in g.wanted() {
        g.begin_fill(part);
        lay_earth(g, part[0], part[2]);
        g.end_fill(part);
    }
}

/// Puts the ground of so many columns, and gives it its layers.
pub fn lay_earth(g: &mut World, x0: i32, wide: i32) {
    let [cx, cy] = g.corner();
    let mut put = |x: i32, y: i32, h: i32, name: &str| {
        g.fill_rect(x - cx, y - cy, 1, h, stuff(name).unwrap());
    };
    for x in x0..x0 + wide {
        let top = ground(x);
        put(x, top, 2000, "soil");
        if let Some((deep, level)) = pond(x) {
            put(x, level, deep, "water");
        } else {
            put(x, top - 13, 3, "fresh snow");
            put(x, top - 10, 10, "snow");
        }
    }
    g.layer_soil(x0 - cx, wide);
}

/// One step of the layered valley at world column `x`.
pub fn step_earth(g: &mut World, x: i32) {
    g.step();
    if look_at(g, x) {
        fill_earth(g);
    }
}
