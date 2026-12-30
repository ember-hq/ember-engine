//! What a block that slept has missed (ADR-153, round M2): column by column,
//! from the weather's sums while it was away, not step by step. Roughly what
//! the steps would have done, and the same each time.
//!
//! In this order: gases go and embers burn down, the snow that fell lies on
//! top, the warm and sunny hours melt from the top, the cold hours freeze from
//! the top (slower through ice, much slower through snow), fresh snow settles,
//! and heat goes up and down the ground (`frost.rs`). Where it is warm or
//! sunny now, the cold hours came first.

use crate::mats::*;
use crate::window::Clock;
use crate::world::{
    BLOCK, Cell, FLUX, LOSS, MELT, SETTLED, SLUSH, SOAKED_SNOW, World, snow_or_ice,
};

/// The most flakes that lie on one column of a block that comes back.
pub(crate) const MOST_SNOW: u32 = 64;
/// Shorter than this nothing has changed, in steps.
const SHORT: u64 = 60;
/// kJ/m3 a step for a W/m2 on a pixel.
const SHINE: f32 = 0.096;
/// What passes from the air into a pixel for each degree and step.
const AIR_K: f32 = 0.6;

impl World {
    /// The blocks `by0..by1` of column `bx` slept since `was`.
    pub(crate) fn catch_up(&mut self, bx: usize, by0: usize, by1: usize, was: &Clock) {
        let missed = self.clock.since(was);
        if missed.tick < SHORT {
            return;
        }
        let rows = (by0 * BLOCK, by1 * BLOCK);
        let x0 = bx * BLOCK;
        // Row by row wherever it can be: down a column every pixel is a miss
        // of the processor's cache.
        self.burn_down(x0, rows, missed.tick);
        let mut tops = self.under_sky(x0);
        for (x, top) in (x0..).zip(&mut tops) {
            if (rows.0..rows.1).contains(top) {
                *top = self.snowed(x, *top, missed.snow);
            }
        }
        self.melt_and_freeze(x0, rows, &mut tops, &missed);
        // While it snows, flakes cover the pixel that was sinking.
        let quiet = if missed.snow > 0 { 0.3 } else { 1.0 };
        for (x, &top) in (x0..).zip(&tops) {
            self.settled(x, top, rows, missed.tick as f32 * quiet);
        }
        self.conducted(x0, rows, &tops, &missed);
    }

    fn nothing(&self) -> Cell {
        Cell {
            mat: AIR,
            life: 0,
            mass: 0,
            h: self.ambient,
        }
    }

    /// A number for a pixel of the world, the same each time.
    fn chance(&self, x: usize, y: usize) -> u32 {
        let [cx, cy] = self.corner();
        let mut n = (x as i32 + cx) as u32 ^ ((y as i32 + cy) as u32).wrapping_mul(0x9e37_79b1);
        n = (n ^ n >> 15).wrapping_mul(0x85eb_ca77);
        n = (n ^ n >> 13).wrapping_mul(0xc2b2_ae3d);
        n ^ n >> 16
    }

    fn burn_down(&mut self, x0: usize, (y0, y1): (usize, usize), steps: u64) {
        for (y, x) in (y0..y1).flat_map(|y| (x0..x0 + BLOCK).map(move |x| (y, x))) {
            let p = y * self.w + x;
            let c = self.cells[p];
            match c.mat {
                AIR => self.cells[p].h = self.ambient,
                SMOKE | STEAM | FIRE => {
                    if c.mat == STEAM {
                        self.steam_out += c.mass as u64;
                    }
                    self.cells[p] = self.nothing();
                }
                // Wood about to catch did.
                EMBER | WOOD if c.mat == EMBER || c.amount() == 0 && c.h > 210.0 => {
                    let fuel = if c.mat == EMBER {
                        c.amount()
                    } else {
                        self.fuel_in(&c)
                    };
                    // Between an ember with air and one without.
                    let burnt = steps as f32 * self.fire_speed * (20.0 / 256.0);
                    self.cells[p] = if burnt < fuel as f32 {
                        Cell {
                            mat: EMBER,
                            life: 0,
                            mass: c.holding(fuel - burnt as u16),
                            h: 560.0,
                        }
                    } else if self.chance(x, y) & 3 == 0 {
                        Cell {
                            mat: ASH,
                            life: c.life,
                            ..self.nothing()
                        }
                    } else {
                        self.nothing()
                    };
                }
                _ => {}
            }
        }
    }

    /// The first row that is not open in each column of a block; the box's
    /// height where there is no sky over it, or nothing under it.
    fn under_sky(&self, x0: usize) -> [usize; BLOCK] {
        let mut tops = [0; BLOCK];
        let mut left = BLOCK;
        for y in 0..self.h {
            let row = &self.cells[y * self.w + x0..][..BLOCK];
            for (top, c) in tops.iter_mut().zip(row) {
                if *top == 0 && !open(c.mat) {
                    *top = if y == 0 { self.h } else { y };
                    left -= 1;
                }
            }
            if left == 0 {
                break;
            }
        }
        tops.map(|y| if y == 0 { self.h } else { y })
    }

    /// Lays the snow that fell on the column's `top`: its new top.
    fn snowed(&mut self, x: usize, top: usize, snow: u64) -> usize {
        // Flakes do not fall one on each column: a pixel more or less.
        let flakes = (snow + (self.chance(x, top) & 0xffff) as u64) >> 16;
        let flakes = (flakes.min(MOST_SNOW as u64) as usize).min(top - 1);
        for y in top - flakes..top {
            self.cells[y * self.w + x] = Cell {
                mat: SNOW,
                life: 0,
                mass: 100,
                h: self.ambient.min(-0.5),
            };
            self.snow_in += 100;
            self.touched(x, y);
        }
        top - flakes
    }

    /// kJ/m3 a degree of a pixel of snow, ice or water, at the game's speed.
    fn kj(&self, c: &Cell) -> f32 {
        c.mass.max(16) as f32 * 2.05 / self.water_speed
    }

    fn melt_and_freeze(
        &mut self,
        x0: usize,
        (y0, y1): (usize, usize),
        tops: &mut [usize; BLOCK],
        missed: &Clock,
    ) {
        let thaws = self.sun_melts();
        // Where the surface sank to had its share.
        let mut next = [0; BLOCK];
        // From the first flake that fell on it on, above the blocks too.
        let from = tops.iter().fold(y0, |y, top| y.min(*top)).max(1);
        for (top, x) in (from..y1).flat_map(|y| (x0..x0 + BLOCK).map(move |x| (y, x))) {
            let p = top * self.w + x;
            let sky = top == tops[x - x0];
            if top < y0 && !sky || top < next[x - x0] {
                continue;
            }
            if self.cells[p].mat < SNOW || !open(self.mat(p - self.w)) {
                continue;
            }
            let of = |sum: u64| if sky { sum as f32 } else { 0.0 };
            // Under a roof the sun holds nothing against the cold.
            let frost = if sky { missed.frost } else { missed.cold };
            let warm = missed.warm as f32 / 16.0 * FLUX;
            let sun = of(missed.sun) * SHINE;
            let lost = (missed.cold - frost) as f32 / 16.0 * LOSS;
            let cold = frost as f32 / 16.0 * FLUX * AIR_K + of(missed.night) * SHINE * 0.9;
            // The steps cool the water under it and beside it too.
            let cold = cold * 0.65;
            if thaws {
                self.frozen(x, top, y1, cold);
            }
            let left = self.melted(x, top, y1, [warm, sun, lost]);
            next[x - x0] = left + 1;
            if sky {
                tops[x - x0] = left;
            }
            if !thaws {
                self.frozen(x, left, y1, cold);
            }
        }
    }

    /// Heat from warm air and from the sun, less what the surface gave the air
    /// while the sun shone in a frost, into what melts, one pixel after the
    /// other. The column's new top.
    fn melted(&mut self, x: usize, top: usize, end: usize, heat: [f32; 3]) -> usize {
        let [warm, sun, lost] = heat;
        let mut first = top;
        // The share of each spent.
        let mut left = 1.0f32;
        for y in top..end {
            let p = y * self.w + x;
            let c = self.cells[p];
            if c.mat < SNOW {
                break;
            }
            if c.mat == WATER {
                continue;
            }
            let sun = sun * MATS[c.mat as usize].sun - lost;
            let give = warm * self.passes(&c).min(AIR_K) + sun;
            if give <= 0.0 {
                break;
            }
            let need = (MELT - c.h) * self.kj(&c);
            if give * left >= need {
                left -= need / give;
                self.cells[p] = Cell {
                    mat: WATER,
                    life: 0,
                    h: MELT + 1.0,
                    ..c
                };
                self.soaks(x, y, end);
                if first == y && self.cells[p].mat == AIR {
                    first += 1;
                }
                continue;
            }
            let h = c.h + give * left / self.kj(&c);
            self.cells[p].h = h.min(MELT - 0.5);
            if c.mat != ICE && h > MELT * SLUSH {
                self.cells[p].life = 1;
            }
            break;
        }
        first
    }

    /// The water of a melted pixel goes into the snow under it, as in
    /// `World::flow`: each pixel drinks until it is slush, and what comes to
    /// the bottom soaks it from there up.
    fn soaks(&mut self, x: usize, y: usize, end: usize) {
        let w = self.w;
        let p = y * w + x;
        let mut low = y + 1;
        while low < end && self.cells[p].mat == WATER {
            let (a, b) = (self.cells[p], self.cells[low * w + x]);
            if !matches!(b.mat, SNOW | PACKED) {
                break;
            }
            let short = MELT * SLUSH - b.h;
            if short > 0.0 {
                let n = short * b.mass as f32 / (a.h - MELT * SLUSH) + 1.0;
                let n = (n as u16).min(SOAKED_SNOW.saturating_sub(b.mass));
                self.pour(p, low * w + x, n.min(a.mass));
            }
            low += 1;
        }
        for q in (y + 1..low).rev().map(|y| y * w + x) {
            let c = self.cells[p];
            if c.mat != WATER {
                break;
            }
            let n = SOAKED_SNOW.saturating_sub(self.cells[q].mass);
            self.pour(p, q, n.min(c.mass));
        }
        if self.cells[p].mat == AIR {
            self.touched(x, y);
        }
    }

    /// W/mK of a pixel.
    fn passes(&self, c: &Cell) -> f32 {
        if MATS[c.mat as usize].k == 0.0 {
            snow_k(c.mass as f32)
        } else {
            MATS[c.mat as usize].k
        }
    }

    /// Cold from above into what freezes, through what is frozen already.
    fn frozen(&mut self, x: usize, top: usize, end: usize, cold: f32) {
        let mut left = cold;
        let mut through = 1.0f32;
        for y in top..end {
            let p = y * self.w + x;
            let c = self.cells[p];
            if c.mat < SNOW || left <= 0.0 {
                return;
            }
            if c.h > 0.0 {
                let need = c.h * self.kj(&c) * through;
                if left < need {
                    // Water still: just above freezing at the least.
                    let h = c.h - left / (self.kj(&c) * through);
                    self.cells[p].h = h.max(0.5);
                    return;
                }
                left -= need;
                self.cells[p] = snow_or_ice(Cell { h: -0.5, ..c });
            }
            through += AIR_K / self.passes(&self.cells[p]);
        }
    }

    /// Fresh snow sinks, as `World::settle` does a pixel at a time.
    fn settled(&mut self, x: usize, top: usize, (y0, y1): (usize, usize), steps: f32) {
        let at = |y: usize| y * self.w + x;
        let resting = |y: usize| !open(self.mat(at(y))) && !open(self.mat(at(y + 1)));
        let Some(mut top) = (top..self.h - 1).find(|&y| resting(y)) else {
            return;
        };
        if top >= y1 {
            return;
        }
        let end = (top..y1).find(|&y| self.mat(at(y)) != SNOW).unwrap_or(y1);
        if end <= y0.max(top) {
            return;
        }
        let mut light = (top..end)
            .filter(|&y| self.cells[at(y)].mass < SETTLED)
            .count() as f32;
        let mut turns = steps / 60.0;
        let mut low = end;
        while low > top + 1 && turns > 0.0 {
            let (p, q) = (top * self.w + x, (low - 1) * self.w + x);
            let (a, b) = (self.cells[p], self.cells[q]);
            if b.mass >= SETTLED {
                low -= 1;
                continue;
            }
            // `settle` moves 80/256 for each light pixel, a turn.
            let speed = light * (80.0 / 256.0);
            let n = a.mass.min(SETTLED - b.mass);
            let n = n.min((turns * speed) as u16);
            if n == 0 {
                break;
            }
            turns -= n as f32 / speed;
            self.cells[q].h = (a.h * n as f32 + b.h * b.mass as f32) / (n + b.mass) as f32;
            self.cells[q].mass += n;
            self.cells[p].mass -= n;
            if self.cells[q].mass >= SETTLED {
                light -= 1.0;
            }
            if self.cells[p].mass == 0 {
                self.cells[p] = self.nothing();
                self.touched(x, top);
                top += 1;
                if a.mass < SETTLED {
                    light -= 1.0;
                }
            }
        }
    }
}
