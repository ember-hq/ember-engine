//! Where matter glows: embers and flames, counted by block as the passes
//! meet them, so a world without fire pays nothing.

use crate::mats::{EMBER, open};
use crate::world::{BLOCK, World};

/// What glows in one block.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spot {
    /// An ember with air counts 3, a buried one 1, a flame 1.
    weight: u32,
    x: u32,
    y: u32,
    /// The box round the embers; empty when `x1` is 0.
    x0: u16,
    y0: u16,
    x1: u16,
    y1: u16,
}

impl Spot {
    pub fn any(&self) -> bool {
        self.weight > 0
    }
    fn add(&mut self, x: usize, y: usize, weight: u32) {
        self.weight += weight;
        self.x += x as u32 * weight;
        self.y += y as u32 * weight;
    }
    fn frame(&mut self, x: usize, y: usize) {
        let (x, y) = (x as u16, y as u16);
        if self.x1 == 0 {
            (self.x0, self.y0) = (x, y);
        }
        (self.x0, self.y0) = (self.x0.min(x), self.y0.min(y));
        (self.x1, self.y1) = (self.x1.max(x), self.y1.max(y));
    }
    fn join(&mut self, other: &Spot) {
        self.weight += other.weight;
        self.x += other.x;
        self.y += other.y;
        if other.x1 > 0 {
            self.frame(other.x0 as usize, other.y0 as usize);
            self.frame(other.x1 as usize, other.y1 as usize);
        }
    }
    /// The same after the box moved by whole pixels; it is in the box still.
    pub fn moved(&self, dx: i32, dy: i32) -> Spot {
        let sum = |sum: u32, by: i32| (sum as i64 - by as i64 * self.weight as i64) as u32;
        let side = |at: u16, by: i32| (at as i32 - by) as u16;
        let mut out = Spot {
            x: sum(self.x, dx),
            y: sum(self.y, dy),
            ..*self
        };
        if self.weight > 0 && self.x1 > 0 {
            (out.x0, out.x1) = (side(self.x0, dx), side(self.x1, dx));
            (out.y0, out.y1) = (side(self.y0, dy), side(self.y1, dy));
        }
        out
    }
    fn middle(&self) -> [f32; 2] {
        let w = self.weight.max(1) as f32;
        [self.x as f32 / w + 0.5, self.y as f32 / w + 0.5]
    }
}

/// A fire, a lone brand: something that gives light.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glow {
    /// Its middle, in pixels of the box.
    pub at: [f32; 2],
    /// How many pixels glow, an ember with air counted as 3.
    pub weight: u32,
    /// Half the longer side of its embers, in pixels.
    pub half: f32,
}

/// Glowing blocks whose middles are nearer than this are one fire, in pixels.
const ONE_FIRE: f32 = 56.0;

impl World {
    /// Forgets the embers of a block: its turn in the heat pass starts.
    #[inline(always)]
    pub(crate) fn embers_again(&mut self, block: usize) {
        self.embers[block].weight = 0;
    }

    /// Counts the embers of a block that came in, or slept.
    pub(crate) fn embers_in(&mut self, bx: usize, by: usize) {
        self.embers_again(by * self.bw + bx);
        for y in (by * BLOCK).max(1)..(by * BLOCK + BLOCK).min(self.h - 1) {
            for x in (bx * BLOCK).max(1)..(bx * BLOCK + BLOCK).min(self.w - 1) {
                let p = y * self.w + x;
                if self.mat(p) == EMBER {
                    let air = self.aired(p);
                    self.ember_seen(x, y, air);
                }
            }
        }
    }

    pub(crate) fn ember_seen(&mut self, x: usize, y: usize, air: bool) {
        let spot = &mut self.embers[y / BLOCK * self.bw + x / BLOCK];
        if spot.weight == 0 {
            *spot = Spot::default();
        }
        spot.add(x, y, if air { 3 } else { 1 });
        spot.frame(x, y);
    }

    /// The fires, the brightest first, at most `most`.
    pub fn glows(&self, most: usize, out: &mut Vec<Glow>) {
        out.clear();
        let mut fires: Vec<Spot> = Vec::new();
        for (embers, flames) in self.embers.iter().zip(&self.flames) {
            if embers.weight + flames.weight == 0 {
                continue;
            }
            let mut spot = if embers.weight > 0 {
                *embers
            } else {
                Spot::default()
            };
            spot.join(flames);
            fires.push(spot);
        }
        if fires.is_empty() {
            return;
        }
        // The brightest takes in what is near it, then the next one.
        fires.sort_by_key(|f| std::cmp::Reverse(f.weight));
        let mut one: Vec<Spot> = Vec::new();
        for f in &fires {
            let [x, y] = f.middle();
            let near = one.iter_mut().find(|o| {
                let [ox, oy] = o.middle();
                (ox - x) * (ox - x) + (oy - y) * (oy - y) < ONE_FIRE * ONE_FIRE
            });
            match near {
                Some(o) => o.join(f),
                None => one.push(*f),
            }
        }
        one.sort_by_key(|f| std::cmp::Reverse(f.weight));
        out.extend(one.iter().take(most).map(|f| {
            let embers = f.x1 > 0;
            Glow {
                at: f.middle(),
                weight: f.weight,
                half: if embers {
                    ((f.x1 - f.x0).max(f.y1 - f.y0) as f32 + 1.0) / 2.0
                } else {
                    2.0
                },
            }
        }));
    }

    /// Counts the flame at `x`, `y`.
    #[inline(always)]
    pub(crate) fn flame_seen(&mut self, block: usize, x: usize, y: usize) {
        self.flames[block].add(x, y, 1);
    }

    /// Whether air touches the pixel `p` from above or beside.
    #[inline(always)]
    pub(crate) fn aired(&self, p: usize) -> bool {
        open(self.mat(p - self.w)) || open(self.mat(p - 1)) || open(self.mat(p + 1))
    }
}
