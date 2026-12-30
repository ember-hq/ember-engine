//! Wood that somebody laid down: firewood, a stick, a strip of bark. It has
//! its own colours till it burns, and it falls as what holds it burns away
//! (`lumps.rs`). Wood that a script *put* is built: it stays where it is.
//!
//! A pixel of wood, char or ember keeps its water or its fuel in the low ten
//! bits of `mass`. The high six are its tone, from 1 on: its place in
//! [`World`]'s list of tones, 0 for built wood. So laid wood takes no more
//! room, moves like any cell, and is saved like one.

use crate::mats::*;
use crate::world::{Cell, World};

const AMOUNT: u16 = 0x3ff;
const TONE: u32 = 10;
/// The most tones there are.
const TONES: usize = 63;
/// The fuel in a pixel of the heaviest wood.
pub(crate) const FUEL: u16 = 1000;
/// The water laid wood takes in, kg/m3, and how much of it at a time.
const SOAKED_WOOD: u16 = 450;
const A_SIP: u16 = 8;
/// An ember with less fuel than this holds nothing together.
const CRUMBLES: u16 = 400;

#[inline(always)]
fn wooden(m: u8) -> bool {
    matches!(m, WOOD | CHAR | EMBER)
}

/// Laid wood with less fuel than this is tinder: bark, shavings. It takes a
/// spark, catches sooner and flames up.
const TINDER: u16 = 300;
/// An ember with fewer embers and flames within two pixels goes out, on wood
/// that is no tinder.
const COMPANY: usize = 4;

/// What a breath drives from an ember into each pixel of wood beside it, in a
/// step, kJ/m3.
const A_GUST: f32 = 600.0;
/// How often in 256 steps snow puts out an ember on it.
const A_CHILL: u32 = 6;

/// A pixel of wood to lay down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Log {
    pub colour: [u8; 3],
    /// Water in it, 0 to 1. Felled today: 0.4.
    pub water: f32,
    /// How long it burns, 0 to 1 of the heaviest wood. Under 0.3 it is
    /// tinder: only that takes a spark.
    pub fuel: f32,
}

/// A breath on the embers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Breath {
    at: [f32; 2],
    r: f32,
    hard: f32,
    until: u32,
}

impl Cell {
    /// Water in wood, fuel in char and embers, kg/m3.
    #[inline(always)]
    pub(crate) fn amount(&self) -> u16 {
        self.mass & AMOUNT
    }
    #[inline(always)]
    pub(crate) fn tone(&self) -> usize {
        (self.mass >> TONE) as usize
    }
    /// The same wood with another amount.
    #[inline(always)]
    pub(crate) fn holding(&self, amount: u16) -> u16 {
        self.mass & !AMOUNT | amount.min(AMOUNT)
    }
    /// Whether it is wood that was laid, burning or not.
    #[inline(always)]
    pub(crate) fn laid(&self) -> bool {
        wooden(self.mat) && self.mass > AMOUNT
    }
}

impl World {
    /// Lays one pixel of wood, where it is open, snow or water. What is laid
    /// with others beside it is one piece. `false`: something is there.
    pub fn lay_wood(&mut self, x: i32, y: i32, log: Log) -> bool {
        if !self.inside(x, y) {
            return false;
        }
        let (px, py) = (x as usize, y as usize);
        let p = py * self.w + px;
        if !(open(self.mat(p)) || matches!(self.mat(p), SNOW | WATER | ASH)) {
            return false;
        }
        let water = (log.water.clamp(0.0, 1.0) * AMOUNT as f32) as u16;
        let cell = Cell {
            mat: WOOD,
            life: 0,
            mass: (self.tone_of(log) as u16) << TONE | water,
            h: self.ambient,
        };
        self.write_cell(px, py, cell)
    }

    /// How far these pixels can go down before something holds them; `None`
    /// where they are now something is in the way. Snow holds, water does.
    pub fn room_under(&self, pixels: impl Iterator<Item = [i32; 2]>) -> Option<i32> {
        let mut least = None;
        for [x, y] in pixels {
            if !self.inside(x, y) {
                return None;
            }
            let free =
                |y: i32| self.inside(x, y) && open(self.mat(y as usize * self.w + x as usize));
            if !free(y) {
                return None;
            }
            let most = least.unwrap_or(i32::MAX);
            least = Some((1..=most).find(|n| !free(y + n)).map_or(most, |n| n - 1));
        }
        least
    }

    /// The tone nearest to these colours, a new one while there is room.
    fn tone_of(&mut self, log: Log) -> usize {
        let [r, g, b] = log.colour.map(u32::from);
        let fuel = (log.fuel.clamp(0.05, 1.0) * 255.0) as u32;
        let want = r | g << 8 | b << 16 | fuel << 24;
        let far = |&t: &u32| {
            let of = |s: u32| (t >> s & 255) as i32 - (want >> s & 255) as i32;
            (0..4).map(|i| of(i * 8).pow(2)).sum::<i32>()
        };
        let near = (self.tones.iter().map(far).enumerate()).min_by_key(|&(_, d)| d);
        match near {
            // A step nobody sees.
            Some((i, d)) if d <= 48 || self.tones.len() == TONES => i + 1,
            _ => {
                self.tones.push(want);
                self.tones.len()
            }
        }
    }

    /// The colour of a pixel of wood; `None`: as all wood that was put.
    #[inline(always)]
    pub(crate) fn wood_colour(&self, c: &Cell) -> Option<u32> {
        let tone = self.tones.get(c.tone().wrapping_sub(1))?;
        Some(tone | 0xff00_0000)
    }

    /// The fuel a pixel of wood has when it catches.
    pub(crate) fn fuel_in(&self, c: &Cell) -> u16 {
        match self.tones.get(c.tone().wrapping_sub(1)) {
            Some(t) => ((t >> 24) * FUEL as u32 / 255) as u16,
            None => FUEL,
        }
    }

    #[inline(always)]
    pub(crate) fn tinder(&self, c: &Cell) -> bool {
        c.laid() && self.fuel_in(c) < TINDER
    }

    /// Snow and ice draw the heat out of an ember that lies on them: whether
    /// it goes out now.
    pub(crate) fn dies_of_cold(&mut self, p: usize) -> bool {
        let w = self.w;
        let cold = |q: usize| matches!(self.mat(q), SNOW | PACKED | ICE);
        self.cells[p].laid()
            && [p + w, p - 1, p + 1].into_iter().any(cold)
            && self.dice(A_CHILL * self.heat_every)
    }

    /// Laid wood that glows all by itself loses more heat than it makes:
    /// whether this ember goes out now.
    pub(crate) fn dies_alone(&mut self, p: usize) -> bool {
        let c = self.cells[p];
        if !c.laid() || self.tinder(&c) || !self.dice(2 * self.heat_every) {
            return false;
        }
        let w = self.w;
        let mut n = 0;
        for y in [p.wrapping_sub(2 * w), p - w, p, p + w, p + 2 * w] {
            let row = self.cells.get(y.wrapping_sub(2)..y + 3).unwrap_or(&[]);
            n += row.iter().filter(|c| matches!(c.mat, EMBER | FIRE)).count();
        }
        // (it is one of them)
        n <= COMPANY
    }

    /// Before a step: whether what holds it is gone. An ember that is nearly
    /// burnt out falls by itself, into the bed of coals.
    pub(crate) fn wood_falls(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        let c = self.cells[p];
        if !c.laid() || !open(self.mat(p + self.w)) {
            return;
        }
        if c.mat != WOOD && c.amount() < CRUMBLES && !self.of_lump(p) {
            self.swap(p, p + self.w);
            self.mark(x, y);
            self.mark(x, y + 1);
        }
        self.cut(p);
    }

    /// Somebody blows here, for the next few steps: embers in the disc glow
    /// hotter, burn faster and flame up. `hard`: 0 to 1.
    pub fn blow(&mut self, x: f32, y: f32, r: f32, hard: f32) {
        let hard = hard.clamp(0.0, 1.0);
        self.breath = Some(Breath {
            at: [x, y],
            r: r.clamp(0.0, 64.0),
            hard,
            until: self.tick.wrapping_add(self.heat_every + 1),
        });
        self.disc(x, y, r.min(64.0), |g, px, py| {
            let ember = g.mat(py * g.w + px) == EMBER;
            if ember {
                g.mark(px, py);
            }
            ember
        });
    }

    /// How hard somebody blows on a pixel now.
    #[inline(always)]
    pub(crate) fn blown(&self, x: usize, y: usize) -> f32 {
        let Some(b) = self.breath else {
            return 0.0;
        };
        let (dx, dy) = (x as f32 + 0.5 - b.at[0], y as f32 + 0.5 - b.at[1]);
        let on = (b.until.wrapping_sub(self.tick) as i32) >= 0 && dx * dx + dy * dy <= b.r * b.r;
        if on { b.hard } else { 0.0 }
    }

    /// The breath drives an ember's heat into the wood beside it.
    pub(crate) fn fan(&mut self, x: usize, y: usize, hard: f32) {
        for (qx, qy) in [(x, y - 1), (x - 1, y), (x + 1, y), (x, y + 1)] {
            if self.mat(qy * self.w + qx) == WOOD {
                self.warm(qx, qy, A_GUST * hard * self.heat_every as f32);
            }
        }
    }

    /// A spark lands: the first dry tinder in the disc that has air begins to
    /// glow, or char. The pixels that caught (0 or 1).
    pub fn spark(&mut self, x: f32, y: f32, r: f32) -> u32 {
        let mut lit = 0;
        self.disc(x, y, r, |g, px, py| {
            let p = py * g.w + px;
            let c = g.cells[p];
            let dry = if c.mat == CHAR {
                c.life
            } else {
                c.amount() as u8
            } == 0;
            let takes = dry && (c.mat == CHAR || c.mat == WOOD && g.tinder(&c));
            if lit > 0 || !takes || !g.aired(p) {
                return false;
            }
            let fuel = if c.mat == CHAR {
                c.amount()
            } else {
                g.fuel_in(&c)
            };
            lit = 1;
            let cell = Cell {
                mat: EMBER,
                life: 0,
                mass: c.holding(fuel),
                h: 650.0,
            };
            g.write_cell(px, py, cell)
        });
        lit
    }

    /// Laid wood drinks the water that touches it: it dries again before it
    /// burns. Only from a cell that has some to give.
    pub(crate) fn drinks(&mut self, p: usize) {
        let c = self.cells[p];
        if !c.laid() || c.amount() >= SOAKED_WOOD || c.h > 100.0 {
            return;
        }
        let w = self.w;
        for q in [p + w, p - 1, p + 1, p - w] {
            let d = self.cells[q];
            if d.mat == WATER && d.mass > A_SIP {
                self.cells[q].mass -= A_SIP;
                self.cells[p].mass += A_SIP;
                self.mark(p % w, p / w);
                self.mark(q % w, q / w);
                return;
            }
        }
    }

    /// The frost on a pixel of wood melts into it, as much as it can hold.
    pub(crate) fn soak(&mut self, p: usize, frost: u8) {
        let c = &mut self.cells[p];
        let n = (frost as u16).min(FUEL.saturating_sub(c.amount()));
        c.mass += n;
        c.life -= n as u8;
    }
}
