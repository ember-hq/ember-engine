//! The heat of a block that slept: up and down each column, between the
//! weather it missed and the warm earth below, in a few long steps.
//!
//! Each step is worked out for all of a column at once (implicitly), so it is
//! stable however long it is. Soil at 0 degrees stays there until its water is
//! frozen or thawed, as in the short steps; what a step has left over then
//! goes on to the next pixel, so frost may pass several in one step.

use crate::ground::{WARM, latent, thawed};
use crate::mats::*;
use crate::window::Clock;
use crate::world::{BINS, BLOCK, Cell, FLUX, World};

/// What passes between a surface and the air for each degree and step: the
/// air beside it is cooled or warmed by it, which is why it is less than what
/// a pixel of air lets through.
const AIR: f32 = 0.42 * FLUX;
/// kJ/m3 a step for a W/m2 on a pixel.
const SHINE: f32 = 0.096;
/// The length of a long step, in steps, and the most of them.
const LONG: u64 = 1200;
const MOST: u64 = 18;

type Row = [f32; BLOCK];
const ZERO: Row = [0.0; BLOCK];

/// A row of a block's columns.
#[derive(Clone, Copy)]
struct Layer {
    /// What passes to the row above and to the air at its sides, for each
    /// degree and step; 0 for what is open.
    up: Row,
    side: Row,
    /// Degrees for each kJ/m3.
    inv: Row,
    /// The sky's part, kJ/m3 a step.
    sky: Row,
    /// Its temperature is the air's: 1, or 0.
    open: Row,
    /// Its degrees, and its `h` when that is another number (thawed soil).
    t: Row,
    h: Row,
    /// The heat its water holds back at 0 degrees; below 0: it stays as warm
    /// as it is.
    latent: Row,
    /// Snow is no warmer than this.
    most: Row,
    /// The solver's.
    c: Row,
    d: Row,
}

const EMPTY: Layer = Layer {
    up: ZERO,
    side: ZERO,
    inv: ZERO,
    sky: ZERO,
    open: ZERO,
    t: ZERO,
    h: ZERO,
    latent: ZERO,
    most: [f32::MAX; BLOCK],
    c: ZERO,
    d: ZERO,
};

impl World {
    /// Heat in the rows `y0..y1` of a block's columns while it slept.
    pub(crate) fn conducted(
        &mut self,
        x0: usize,
        (y0, y1): (usize, usize),
        tops: &[usize; BLOCK],
        missed: &Clock,
    ) {
        // Nothing but air above this: from a row over it to one under the
        // block.
        let first = tops.iter().fold(y1, |y, top| y.min(*top)).max(y0.max(1));
        if first >= y1 {
            return;
        }
        let from = first - 1;
        let mut rows = vec![EMPTY; y1 + 1 - from];
        for (n, row) in rows.iter_mut().enumerate() {
            self.layer(row, x0, from + n, tops, missed);
        }
        // The rows at both ends belong to others: as warm as they are.
        let last = rows.len() - 1;
        for n in [0, last] {
            rows[n].latent = [-1.0; BLOCK];
        }

        let steps = missed.tick.div_ceil(LONG).clamp(1, MOST);
        let long = missed.tick as f32 / steps as f32;
        // The last of them at the air's temperature now, the rest at the mean
        // of what is left.
        let sum = (missed.warm as f32 - missed.cold as f32) / 16.0;
        let rest = (sum - self.ambient * long) / (missed.tick as f32 - long).max(1.0);
        for n in 1..=steps {
            let air = if steps == 1 {
                sum / missed.tick as f32
            } else if n == steps {
                self.ambient
            } else {
                rest
            };
            long_step(&mut rows, long, air);
        }

        for (n, row) in rows.iter().enumerate().take(last).skip(1) {
            let cells = &mut self.cells[(from + n) * self.w + x0..][..BLOCK];
            for (x, c) in cells.iter_mut().enumerate() {
                if open(c.mat) || row.latent[x] < 0.0 {
                    continue;
                }
                c.h = row.h[x];
                if c.mat == SOIL {
                    c.life = (c.life & !WARM) | (WARM * thawed(c) as u8);
                }
            }
        }
    }

    fn layer(&self, row: &mut Layer, x0: usize, y: usize, tops: &[usize; BLOCK], missed: &Clock) {
        let w = self.w;
        let bin = |c: &Cell| (c.mass >> 5) as usize & (BINS - 1);
        let k = |c: &Cell| self.k[c.mat as usize][bin(c)] / self.heat_every as f32;
        let passes = |a: &Cell, b: &Cell| match (open(a.mat), open(b.mat)) {
            (true, true) => 0.0,
            (false, false) => k(a).min(k(b)),
            (true, false) => k(b).min(AIR),
            (false, true) => k(a).min(AIR),
        };
        let steps = missed.tick as f32;
        for (x, top) in tops.iter().enumerate() {
            let p = y * w + x0 + x;
            let c = &self.cells[p];
            row.up[x] = if y > 0 {
                passes(c, &self.cells[p - w])
            } else {
                0.0
            };
            if open(c.mat) {
                row.open[x] = 1.0;
                continue;
            }
            let beside = [x0 + x > 0, x0 + x + 1 < w];
            for (there, q) in beside.into_iter().zip([p.wrapping_sub(1), p + 1]) {
                if there && open(self.cells[q].mat) {
                    row.side[x] += passes(c, &self.cells[q]);
                }
            }
            row.inv[x] = self.inv[c.mat as usize][bin(c)];
            if y == *top {
                // The sun on snow and ice went into melting them. Soil gives a
                // part of it back as it warms.
                let sun = if c.mat >= SNOW {
                    0.0
                } else {
                    missed.sun as f32 * 0.8 * MATS[c.mat as usize].sun
                };
                row.sky[x] = (sun - missed.night as f32 * 0.9) * SHINE / steps;
            }
            row.t[x] = World::degrees(c);
            row.h[x] = c.h;
            if c.mat >= SNOW {
                row.most[x] = -0.1;
            }
            row.latent[x] = match c.mat {
                SOIL => latent(c.mass),
                // What melts or glows has its own rules.
                WATER | EMBER => -1.0,
                SNOW.. if c.h >= 0.0 => -1.0,
                _ => 0.0,
            };
        }
    }
}

/// One step of `long` steps, at so many degrees of air.
fn long_step(rows: &mut [Layer], long: f32, air: f32) {
    let last = rows.len() - 1;
    // Down: each row in terms of the next one.
    let mut before = EMPTY;
    for n in 0..=last {
        let under = if n < last { rows[n + 1].up } else { ZERO };
        let r = &mut rows[n];
        for x in 0..BLOCK {
            // Held where it is: what is at its melting point, or not ours.
            let held = r.latent[x] < 0.0 || r.h[x] >= 0.0 && r.h[x] <= r.latent[x];
            let free = if held && r.latent[x] != 0.0 {
                0.0
            } else {
                long * r.inv[x]
            };
            let (a, b) = (free * r.up[x], free * under[x]);
            let s = free * r.side[x];
            let own = if r.open[x] > 0.0 { air } else { r.t[x] };
            let over = 1.0 / (1.0 + a + b + s - a * before.c[x]);
            r.c[x] = b * over;
            r.d[x] = (own + s * air + free * r.sky[x] + a * before.d[x]) * over;
        }
        before = *r;
    }
    // Up: the temperatures at the end of the step, in `d`.
    for n in (0..last).rev() {
        let next = rows[n + 1].d;
        let r = &mut rows[n];
        for (x, next) in next.iter().enumerate() {
            r.d[x] += r.c[x] * next;
        }
    }
    // What came into each, and what one had left over once its water was
    // frozen or thawed: on to the next, the way the heat goes.
    let mut down = ZERO;
    let mut above = rows[0].d;
    for n in 1..last {
        let (next, under) = (rows[n + 1].d, rows[n + 1].up);
        let r = &mut rows[n];
        let t = r.d;
        for x in 0..BLOCK {
            r.c[x] = 0.0;
            if r.latent[x] < 0.0 || r.open[x] > 0.0 {
                down[x] = 0.0;
                continue;
            }
            let from_above = r.up[x] * (above[x] - t[x]) + r.side[x] * (air - t[x]) + r.sky[x];
            let from_below = under[x] * (next[x] - t[x]);
            let gain = long * r.inv[x];
            let was = r.h[x];
            let h = was + gain * (from_above + from_below) + down[x];
            down[x] = 0.0;
            let turning = was >= 0.0 && was <= r.latent[x] && r.latent[x] > 0.0;
            let left = if !turning {
                0.0
            } else if h < 0.0 {
                h + 0.02
            } else if h > r.latent[x] {
                h - r.latent[x] - 0.02
            } else {
                0.0
            };
            r.h[x] = (h - left).min(r.most[x]);
            // The larger part shows which way.
            if from_above * left >= from_below * left {
                down[x] = left;
            } else {
                r.c[x] = left;
            }
        }
        above = t;
    }
    let mut up = ZERO;
    for n in (1..last).rev() {
        let r = &mut rows[n];
        for x in 0..BLOCK {
            let mut left = up[x] + r.c[x];
            if r.c[x] == 0.0 && r.open[x] == 0.0 && r.latent[x] >= 0.0 && left != 0.0 {
                let h = r.h[x] + left;
                left = if r.latent[x] == 0.0 {
                    0.0
                } else if h < 0.0 && left < 0.0 {
                    h + 0.02
                } else if h > r.latent[x] && left > 0.0 {
                    h - r.latent[x] - 0.02
                } else {
                    0.0
                };
                r.h[x] = h - left;
            }
            up[x] = if r.open[x] > 0.0 || r.latent[x] < 0.0 {
                0.0
            } else {
                left
            };
            if r.latent[x] < 0.0 {
                // It stays as warm as it is: its `h` may be no temperature.
                continue;
            }
            r.t[x] = if r.latent[x] > 0.0 {
                let h = r.h[x];
                if h <= 0.0 {
                    h
                } else {
                    (h - r.latent[x]).max(0.0)
                }
            } else {
                r.h[x]
            };
        }
    }
}
