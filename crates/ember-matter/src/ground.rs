//! The ground: soil that freezes with the water in it, slumps when it is
//! thawed and undercut, heaps when it is poured, and lies in layers.
//!
//! What soil is besides its water and heat is kept in its `life` byte: the
//! frost on it, whether it is a loose grain, whether a spade cut it, whether
//! it is thawed, and which layer it came from.

use crate::events::Happening;
use crate::mats::*;
use crate::window::Began;
use crate::world::{Cell, MUD, World};

/// Frost on a pixel of soil, in units of [`FROST_UNIT`] kg/m3.
const FROST: u8 = 0b111;
pub(crate) const FROST_UNIT: u16 = 8;
/// Thawed, as last seen: what the picture shows.
pub(crate) const WARM: u8 = 1 << 3;
/// A grain by itself: it falls, and slides to its slope.
pub(crate) const LOOSE: u8 = 1 << 4;
/// Firm, but what held it was taken away: loose as soon as it can move.
pub(crate) const CUT: u8 = 1 << 5;
const LAYER: u32 = 6;
/// What the weather alone never changes in firm ground: its layer, and
/// whether it was cut or is loose.
pub(crate) const KEPT: u8 = LOOSE | CUT | 0b11 << LAYER;

/// The layers of the ground, from the bits of a cell: what soil looks like.
pub const LAYERS: [&str; 4] = ["earth", "turf", "clay", "gravel"];
/// Water in soil that is neither wet nor dry, kg/m3.
pub(crate) const DAMP: u16 = 120;
/// Water sinks from soil that holds so much more than the soil under it.
pub(crate) const SEEPS: u16 = 60;
/// From this much water on, soil freezes and thaws as fast as water does
/// (`water_speed`), kg/m3. A multiple of 32: numbers are kept by such steps.
pub(crate) const HOLDS_WATER: u16 = 64;

/// The bits of soil of the layer `n` of [`LAYERS`].
pub(crate) const fn layer_bits(n: u8) -> u8 {
    n << LAYER
}
/// Which of [`LAYERS`] a cell of soil is.
pub(crate) fn layer(life: u8) -> usize {
    (life >> LAYER) as usize
}
/// The frost on a cell of soil, kg/m3.
pub(crate) fn soil_frost(life: u8) -> u16 {
    (life & FROST) as u16 * FROST_UNIT
}

/// The heat that freezes or thaws the water in soil, in degrees of that
/// soil: 334 kJ/kg over what it holds (`mats.rs`).
#[inline(always)]
pub(crate) fn latent(mass: u16) -> f32 {
    let m = mass as f32;
    334.0 * m / (2000.0 + 4.18 * m)
}
/// Soil's degrees. It keeps its heat as water does: below 0 it is frozen at
/// `h` degrees, then it thaws at 0 until `latent` is in, then it warms.
#[inline(always)]
pub(crate) fn soil_degrees(h: f32, mass: u16) -> f32 {
    if h <= 0.0 {
        return h;
    }
    let above = h - latent(mass);
    if above > 0.0 { above } else { 0.0 }
}
/// Soil's `h` at so many degrees.
pub(crate) fn soil_heat(degrees: f32, mass: u16) -> f32 {
    if degrees < 0.0 {
        degrees
    } else {
        degrees + latent(mass)
    }
}
/// Whether soil is thawed: more than half of its water is.
#[inline(always)]
pub(crate) fn thawed(c: &Cell) -> bool {
    c.h >= 0.0 && (c.mass == 0 || c.h * 2.0 >= latent(c.mass))
}

fn earth(m: u8) -> bool {
    m == SOIL || m == STONE
}

/// How soil slides: over `run` pixels it stands `rise` high, and a pixel
/// that is too high goes `chance` ticks in 256.
struct Slide {
    run: isize,
    rise: usize,
    chance: u32,
}
/// 3 in 4: 37 degrees.
const LOOSE_SOIL: Slide = Slide {
    run: 4,
    rise: 3,
    chance: 60,
};
/// 2 in 5: 22 degrees, and slowly.
const WET_MUD: Slide = Slide {
    run: 5,
    rise: 2,
    chance: 12,
};
/// A stone of the ground has this for its water: it falls when the soil under
/// it goes. Stone a script puts stays where it is.
pub(crate) const BURIED: u16 = 1;
/// The most pixels of a lump that falls: what is larger holds.
const LUMP: usize = 40;
/// How far from what holds it a roof of firm soil stays up, in pixels.
const HOLDS: isize = 3;

impl World {
    /// The ground is `degrees` warm far below, and where a scene puts it in
    /// a frost, the frost is `frost` pixels deep. `None`: the ground is as
    /// the air when it is put, and no heat comes from below.
    pub fn set_ground(&mut self, degrees: Option<f32>, frost: f32) {
        if self.deep != degrees {
            self.deep = degrees;
            self.wake_heat();
        }
        self.frost_depth = frost.clamp(0.0, 4096.0);
    }

    /// The temperature of undisturbed ground `depth` pixels under its top.
    pub fn ground_degrees(&self, depth: usize) -> f32 {
        let Began { air, deep, frost } = self.began();
        let Some(deep) = deep else {
            return air;
        };
        let d = depth as f32;
        if air < 0.0 && deep > 0.0 {
            // From the air's to 0 at the frost's end, and on as steeply.
            if frost < 1.0 {
                return deep;
            }
            return (air - air * d / frost).min(deep);
        }
        air + (deep - air) * (d / frost.max(1.0)).min(1.0)
    }

    /// Gives the earth in rows `y0` to `y1` (not in it) of column `x` the
    /// temperature of its depth. Before the first step all the earth it is
    /// part of gets it anew: a script may put the deepest first.
    pub(crate) fn temper(&mut self, x: usize, y0: usize, y1: usize) {
        if self.began().deep.is_none() {
            return;
        }
        if let Some((from, end, first)) = self.laid_with(x, y0) {
            let sky = self.corner()[1];
            for y in from..end {
                self.temper_cell(x, y, (y as i32 + sky).saturating_sub(first).max(0) as usize);
            }
            return;
        }
        let w = self.w;
        let mut top = y0;
        while top > 1 && earth(self.mat((top - 1) * w + x)) {
            top -= 1;
        }
        let (from, end) = if self.tick == 0 {
            (top, self.h - 1)
        } else {
            (y0, y1)
        };
        // Counted from the first soil: a wall of stone is as the air.
        let mut depth = 0usize;
        for y in top..end {
            let c = self.cells[y * w + x];
            if !earth(c.mat) {
                break;
            }
            if y >= from {
                self.temper_cell(x, y, depth);
            }
            depth += usize::from(depth > 0 || c.mat == SOIL);
        }
    }

    /// Gives a pixel of earth the temperature it has so deep.
    fn temper_cell(&mut self, x: usize, y: usize, depth: usize) {
        let c = self.cells[y * self.w + x];
        // Mud has a warmth of its own.
        if !earth(c.mat) || c.mass > MUD {
            return;
        }
        // Its end is not a straight line.
        let [wx, wy] = self.place(x, y);
        let uneven = bump(wx, 23, 11) as usize / 80 + (hash(wx, wy, 13) & 3 == 0) as usize;
        let t = self.ground_degrees((depth + 2).saturating_sub(uneven));
        let h = if c.mat == SOIL {
            soil_heat(t, c.mass)
        } else {
            t
        };
        self.put(x, y, Cell { h, ..c });
    }

    /// Changes the water in the soil at `p`; it stays as warm, and as much
    /// of it frozen.
    pub(crate) fn wet(&mut self, p: usize, mass: u16) {
        let c = &mut self.cells[p];
        let (old, new) = (latent(c.mass), latent(mass));
        if c.h >= old {
            c.h += new - old;
        } else if c.h > 0.0 {
            c.h *= new / old;
        }
        c.mass = mass;
    }

    /// Soil that thawed or froze since it was last looked at: it is drawn
    /// again, and what a spade undercut in the frost gives way.
    pub(crate) fn soil_turns(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        let c = self.cells[p];
        if thawed(&c) == (c.life & WARM != 0) {
            return;
        }
        self.cells[p].life ^= WARM;
        self.repaint(x, y);
        if c.life & (LOOSE | CUT) != 0 || open(self.mat(p + self.w)) {
            self.mark(x, y);
        }
    }

    /// The soil left round a hole was cut: thawed, it slides to its slope.
    pub(crate) fn cut_rim(&mut self, x: f32, y: f32, r: f32) {
        self.disc(x, y, r + 1.5, |g, px, py| {
            let p = py * g.w + px;
            let c = g.cells[p];
            let soil = c.mat == SOIL && c.life & LOOSE == 0 && g.write(px, py);
            if soil {
                g.cells[p].life |= CUT;
                g.mark(px, py);
            }
            soil
        });
    }

    /// One pixel of soil: its water sinks, and it falls or slides if it is
    /// loose, or if what held it is gone.
    pub(crate) fn soil(&mut self, x: usize, y: usize, p: usize, dn: usize, below: u8) {
        let c = self.cells[p];
        if !thawed(&c) {
            if c.life & LOOSE == 0 {
                if open(below) {
                    self.lump(x, y, p);
                }
                return;
            }
            if open(below) {
                // A grain that froze as it fell.
                self.swap(p, dn);
                self.mark(x, y);
                self.mark(x, y + 1);
            } else {
                // One with the frozen ground, until it thaws.
                self.cells[p].life = c.life & !LOOSE | CUT;
            }
            return;
        }
        if c.mass > 0 {
            self.seep(x, y, p, dn, below);
        }
        let mud = self.cells[p].mass > MUD;
        let loose = c.life & LOOSE != 0;
        if open(below) {
            // Firm soil holds a moment, longer near what holds it.
            let chance = match self.reach(x, y + 1) {
                _ if loose => 256,
                Some(0) if !mud && c.life & CUT == 0 => return,
                _ if mud => 24,
                Some(_) => 3,
                None if c.life & CUT != 0 => 10,
                None => 3,
            };
            if self.dice(chance) {
                self.slide(x, y, x, y + 1);
            }
            self.mark(x, y);
            return;
        }
        if loose && below == WATER {
            // It sinks.
            if self.dice(100) {
                if open(self.mat(p - self.w)) {
                    self.note(Happening::Splashed, x, y);
                }
                self.slide(x, y, x, y + 1);
            }
            self.mark(x, y);
            return;
        }
        if !(loose || mud || c.life & CUT != 0) {
            return;
        }
        let how = if mud { WET_MUD } else { LOOSE_SOIL };
        let d: isize = if self.rand() & 1024 == 0 { 1 } else { -1 };
        for d in [d, -d] {
            let side = (x as isize + d) as usize;
            if !open(self.mat(y * self.w + side)) {
                continue;
            }
            // Down beside it, or aside on a slope too long and steep.
            let far = x as isize + d * how.run;
            let to = if open(self.mat((y + 1) * self.w + side)) {
                y + 1
            } else if far >= 1
                && far <= self.w as isize - 2
                && y + how.rise <= self.h - 2
                && (y..=y + how.rise).all(|y| open(self.mat(y * self.w + far as usize)))
            {
                y
            } else {
                continue;
            };
            if self.dice(how.chance) {
                self.slide(x, y, side, to);
            }
            self.mark(x, y);
            return;
        }
    }

    /// The lump of frozen soil and stones of the ground that `p` is part of,
    /// when no part of it hangs on something firm. `rides`: a body that may
    /// move is not firm. A body never holds it from its side.
    pub(crate) fn piece(&self, p: usize, rides: bool) -> Option<([usize; LUMP], usize)> {
        let w = self.w;
        let part = |c: &Cell| c.mat == STONE && c.mass == BURIED || c.mat == SOIL && !thawed(c);
        if !part(&self.cells[p]) {
            return None;
        }
        let mut lump = [p; LUMP];
        let (mut n, mut i) = (1, 0);
        while i < n {
            let q = lump[i];
            i += 1;
            if q < w {
                // The first row of a window: what is above holds it.
                return None;
            }
            for (at, under) in [
                (q + w, true),
                (q - 1, false),
                (q + 1, false),
                (q - w, false),
            ] {
                let c = &self.cells[at];
                if part(c) {
                    if !lump[..n].contains(&at) {
                        if n == LUMP {
                            return None;
                        }
                        lump[n] = at;
                        n += 1;
                    }
                } else if !open(c.mat) && c.mat != WATER {
                    let soft = matches!(c.mat, SNOW | SOIL | BODY);
                    let carries = under && !(rides && self.carried(at));
                    if carries || !soft {
                        return None;
                    }
                }
            }
        }
        Some((lump, n))
    }

    /// A lump with nothing under `p`: it falls in one piece.
    pub(crate) fn lump(&mut self, x: usize, y: usize, p: usize) {
        let w = self.w;
        let Some((mut lump, n)) = self.piece(p, false) else {
            return;
        };
        self.mark(x, y);
        if !self.dice(60) {
            return;
        }
        // The lowest first, so each finds its place empty.
        lump[..n].sort_unstable();
        for &q in lump[..n].iter().rev() {
            self.swap(q, q + w);
            self.note(Happening::Slumped, q % w, q / w);
            self.mark(q % w, q / w);
            self.mark(q % w, q / w + 1);
        }
    }

    /// What holds a roof over the open pixel `x`, `y`: `Some(0)` when it is a
    /// hole no wider than [`HOLDS`], `Some` with the way to one side that is
    /// near, `None` when both are far.
    fn reach(&self, x: usize, y: usize) -> Option<isize> {
        let solid = |d: isize| {
            let x = x as isize + d;
            x < 1 || x > self.w as isize - 2 || !open(self.mat(y * self.w + x as usize))
        };
        let left = (1..=HOLDS).find(|&d| solid(-d));
        let right = (1..=HOLDS).find(|&d| solid(d));
        match (left, right) {
            (Some(l), Some(r)) if l + r <= HOLDS + 1 => Some(0),
            (Some(l), _) => Some(-l),
            (None, Some(r)) => Some(r),
            (None, None) => None,
        }
    }

    /// Moves a pixel of soil, loose from now on, and what it held is cut.
    fn slide(&mut self, x: usize, y: usize, to_x: usize, to_y: usize) {
        let w = self.w;
        let p = y * w + x;
        let life = self.cells[p].life;
        self.cells[p].life = life & !CUT | LOOSE;
        if life & LOOSE == 0 {
            self.note(Happening::Slumped, x, y);
        }
        self.swap(p, to_y * w + to_x);
        for q in [p - 1, p + 1, p - w - 1, p - w, p - w + 1] {
            let c = &mut self.cells[q];
            if c.mat == SOIL && c.life & LOOSE == 0 {
                c.life |= CUT;
            }
        }
        self.mark(x, y);
        self.mark(to_x, to_y);
        // The slopes above it may now be too long and steep.
        for (dx, dy) in [(4, 2), (5, 1)] {
            self.mark(x.saturating_sub(dx), y.saturating_sub(dy));
            self.mark((x + dx).min(w - 1), y.saturating_sub(dy));
        }
    }

    /// Boots and runners pack loose soil: it is firm again. Not what lies on
    /// a body, or gives way to one.
    pub(crate) fn firm(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        if self.cells[p].mat != SOIL || self.soft(p) || self.on_body(p) {
            return;
        }
        for y in y..(y + 2).min(self.h - 1) {
            let c = &mut self.cells[y * self.w + x];
            if c.mat == SOIL && thawed(c) {
                c.life &= !(LOOSE | CUT);
            }
        }
    }

    /// Gives the firm soil of columns `x` to `x + wide` its layers by depth:
    /// a dark mat of roots, earth, lighter clay, then gravel, with stones
    /// from the clay down. The pixels it looked at.
    pub fn layer_soil(&mut self, x: i32, wide: i32) -> u32 {
        // Parts of a window's ground join: theirs is the world's own.
        let salt = match self.salt() {
            Some(salt) => salt,
            None => self.rand(),
        };
        let mut n = 0;
        let [x0, y0, x1, y1] = self.may_change();
        for x in x.max(x0)..x.saturating_add(wide).min(x1) {
            let x = x as usize;
            let rows = y0 as usize..y1 as usize;
            let top = self.first_laid(x).unwrap_or_else(|| {
                let top = rows.clone().find(|&y| self.mat(y * self.w + x) == SOIL);
                top.map(|y| self.place(x, y)[1])
            });
            let Some(top) = top else {
                continue;
            };
            let wx = self.place(x, 0)[0];
            let ends = [
                3 + bump(wx, 7, salt) / 90,
                15 + bump(wx, 31, salt ^ 1) / 28 + bump(wx, 5, salt ^ 2) / 90,
                38 + bump(wx, 43, salt ^ 3) / 20 + bump(wx, 6, salt ^ 4) / 70,
            ];
            for y in rows {
                let c = self.cells[y * self.w + x];
                if c.mat != SOIL {
                    continue;
                }
                n += 1;
                let wy = self.place(x, y)[1];
                let depth = (wy - top).max(0) as u32;
                let kind = [1, 0, 2, 3][ends.iter().filter(|&&e| depth >= e).count()];
                let stone = kind >= 2 && a_stone(wx, wy, salt, if kind == 3 { 90 } else { 36 });
                let cell = if stone {
                    Cell {
                        mat: STONE,
                        life: 0,
                        mass: BURIED,
                        h: soil_degrees(c.h, c.mass),
                    }
                } else {
                    Cell {
                        life: c.life & !layer_bits(3) | layer_bits(kind),
                        ..c
                    }
                };
                self.put(x, y, cell);
            }
        }
        n
    }
}

/// Bits from a place in the world, the same on every machine.
#[inline(always)]
pub(crate) fn hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ salt;
    h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
    h ^ h >> 13
}

/// A smooth line of bumps, 0 to 255, one each `long` pixels.
fn bump(x: i32, long: i32, salt: u32) -> u32 {
    let (n, t) = (x.div_euclid(long), x.rem_euclid(long) as u32);
    let at = |n: i32| hash(n, 0, salt) & 255;
    (at(n) * (long as u32 - t) + at(n + 1) * t) / long as u32
}

/// Whether a stone lies at `x`, `y`: `share` in 256 of the places for one, 11
/// x 8 pixels each, have a flat one of 2 to 9 pixels.
fn a_stone(x: i32, y: i32, salt: u32, share: u32) -> bool {
    let row = y.div_euclid(8);
    let x = x + row * 5;
    let bits = hash(x.div_euclid(11), row, salt);
    if bits & 255 >= share {
        return false;
    }
    let half = 1 + (bits >> 8 & 3) as i32;
    let thick = 1 + (bits >> 10 & 1) as i32 + half / 4;
    let (cx, cy) = (5 + (bits >> 12 & 1) as i32, 3 + (bits >> 13 & 1) as i32);
    let (dx, dy) = (x.rem_euclid(11) - cx, y.rem_euclid(8) - cy);
    // An ellipse: whole numbers only.
    dx * dx * thick * thick + dy * dy * half * half <= half * half * thick * thick
}

const fn rgb(v: u32) -> u32 {
    0xff00_0000 | (v & 0xff) << 16 | (v & 0xff00) | (v >> 16)
}
/// By layer: its lit top, its body, the darker spots, what is strewn in it.
const SOILS: [[u32; 4]; 4] = [
    [rgb(0x5d4231), rgb(0x44322a), rgb(0x3a2a25), rgb(0x4f3c33)],
    [rgb(0x5a3f2b), rgb(0x2e211d), rgb(0x241918), rgb(0x553e2f)],
    [rgb(0x82593f), rgb(0x5e4435), rgb(0x533b2f), rgb(0x6d5040)],
    [rgb(0x6a5f5d), rgb(0x3d3231), rgb(0x332a2b), rgb(0x5c5b67)],
];
const RIME: u32 = rgb(0xc3d3e4);
const DAMPER: u32 = rgb(0x140e12);

/// The colour of a pixel of soil, by its place in the world.
pub(crate) fn soil_colour(c: &Cell, x: i32, y: i32, lit: bool) -> u32 {
    let kind = layer(c.life);
    let s = &SOILS[kind];
    let bits = hash(x, y, 0);
    let strewn = match kind {
        // Roots: short upright threads.
        1 => hash(x, (y + x.rem_euclid(3)).div_euclid(4), 3) & 7 == 0,
        // Pebbles one to three pixels wide, one in half of the places.
        3 => {
            let row = y.div_euclid(4);
            let x = x + row * 3;
            let one = hash(x.div_euclid(5), row, 5);
            let (left, top) = ((one >> 1 & 1) as i32, (one >> 2 & 1) as i32);
            let (wide, high) = (1 + ((one >> 3) % 3) as i32, 1 + (one >> 5 & 1) as i32);
            let (dx, dy) = (x.rem_euclid(5) - left, y.rem_euclid(4) - top);
            one & 1 == 0 && (0..wide).contains(&dx) && (0..high).contains(&dy) && (dx, dy) != (2, 1)
        }
        _ => bits & 31 == 0,
    };
    let v = if lit {
        s[0]
    } else if strewn {
        s[3]
    } else if hash(x.div_euclid(4), y.div_euclid(2), 9) & 3 == 0 || bits >> 8 & 7 == 0 {
        s[2]
    } else {
        s[1]
    };
    // Water darkens it.
    let v = match c.mass.saturating_sub(DAMP) as u32 {
        0 => v,
        wet => crate::paint::mix(v, DAMPER, (wet / 2).min(130)),
    };
    // Frozen it is pale, with crystals; frost lies on its skin.
    let frost = soil_frost(c.life) as u32;
    let rime = match (c.life & WARM == 0, lit) {
        (true, true) => 120 + frost,
        (true, false) if bits >> 16 & 15 == 0 => 130,
        (true, false) => 54,
        (false, true) if frost > 0 => 96 + frost,
        _ => 0,
    };
    crate::paint::mix(v, RIME, rime)
}
