//! A world larger than its box: the box is a window that moves over it by
//! whole blocks (ADR-153, round M2).
//!
//! - **Moving** slides the cells in memory, so no rule has to know of it. The
//!   picture does not slide: each block keeps its place in it, as on a ring.
//! - **The edge sleeps.** The blocks on the left, right and lower edges are
//!   real matter that is not stepped. What runs, slides or drifts into them
//!   comes to rest there, out of sight, instead of meeting a wall.
//! - **Away.** Blocks that leave are kept, and packed a few steps later. A
//!   block that was never seen is asked for ([`World::wanted`]).
//! - **Back.** A block that slept catches up by the clock (`age.rs`).

use crate::ground;
use crate::mats::*;
use crate::pack::{CELLS, from_text, pack, put_number, take_number, to_text, unpack};
use crate::world::{BLOCK, Cell, Rect, SOAKED, World};
use std::collections::BTreeMap;

/// So much snow and the sleeping blocks at the sides get theirs: 2 flakes a
/// column.
const SNOWED: u64 = 2 << 16;

/// The first number of a saved clock: which numbers follow.
const FORMAT: i64 = 2;

/// A block's place in the world, in blocks.
type Place = (i32, i32);

/// The world's weather so far, each a sum over its steps: what a block that
/// slept has missed is the difference.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Clock {
    pub tick: u64,
    /// Degrees of air above and below 0, in 16ths.
    pub warm: u64,
    pub cold: u64,
    /// The part of `cold` while no sun was strong enough to melt snow.
    pub frost: u64,
    /// Sun strong enough to melt snow, and what clear nights take, in W/m2.
    pub sun: u64,
    pub night: u64,
    /// Flakes on each column, in 65536ths.
    pub snow: u64,
}

impl Clock {
    fn parts(&self) -> [u64; 7] {
        [
            self.tick, self.warm, self.cold, self.frost, self.sun, self.night, self.snow,
        ]
    }
    fn of(p: [u64; 7]) -> Clock {
        let [tick, warm, cold, frost, sun, night, snow] = p;
        Clock {
            tick,
            warm,
            cold,
            frost,
            sun,
            night,
            snow,
        }
    }
    /// What happened from `was` to now.
    pub fn since(&self, was: &Clock) -> Clock {
        let (a, b) = (self.parts(), was.parts());
        Clock::of(std::array::from_fn(|i| a[i].saturating_sub(b[i])))
    }
}

/// The weather the world began with: ground seen for the first time is made
/// for it, whenever that is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Began {
    pub air: f32,
    /// How warm the ground is far below, and how deep the frost.
    pub deep: Option<f32>,
    pub frost: f32,
}

/// Earth a script laid in a column of the part it fills, in the world's rows
/// and also above and below the part: how deep a pixel lies does not depend
/// on which part is filled first, nor on where the box is.
#[derive(Clone, Copy)]
struct Run {
    from: i32,
    to: i32,
    /// Soil, stone or water.
    mat: u8,
}

/// What a block was like when it was filled.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Print {
    /// Where its soil, stone, wood and the like are, and what lies where:
    /// the layer of soil, and whether it is cut or loose. Not its frost, nor
    /// whether it is thawed: the weather does that.
    solids: u32,
    water: u32,
    /// Of that, what is not in the soil.
    free: u32,
}

impl Print {
    fn of<'a>(cells: impl Iterator<Item = &'a Cell>) -> Print {
        let mut p = Print::default();
        for (i, c) in cells.enumerate() {
            // What is never saved is as air here too.
            if (SOIL..=ASH).contains(&c.mat) && saved_code(c.mat) != 0 {
                let kind = match c.mat {
                    SOIL => c.life & ground::KEPT,
                    // A stone of the ground, or one a script put.
                    STONE => c.mass as u8,
                    _ => 0,
                };
                let mut n = (kind as u32) << 16 | (i as u32) << 4 | c.mat as u32;
                n = (n ^ n >> 7).wrapping_mul(0x9e37_79b1);
                n = (n ^ n >> 15).wrapping_mul(0x85eb_ca77);
                p.solids = p.solids.wrapping_add(n ^ n >> 13);
            }
            let water = water_in(c);
            p.water += water;
            p.free += if c.mat == SOIL { 0 } else { water };
        }
        p
    }
}

/// Water in a cell, kg/m3.
#[inline(always)]
pub(crate) fn water_in(c: &Cell) -> u32 {
    match c.mat {
        STEAM | SNOW.. => c.mass as u32,
        SOIL => c.mass as u32 + ground::soil_frost(c.life) as u32,
        // Its mass says whose stone it is (`ground.rs`).
        STONE => c.life as u32,
        WOOD => c.amount() as u32 + c.life as u32,
        _ => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Filled {
    /// Never seen: to be asked for, asked for, being filled.
    Wanted,
    Asked,
    Filling,
    Yes,
}

/// A block of the window.
#[derive(Clone, Copy)]
struct Held {
    filled: Filled,
    /// Since when it sleeps; `None`: it is stepped.
    slept: Option<Clock>,
    /// A game or a body changed it.
    edited: bool,
    print: Print,
}

const NEW: Held = Held {
    filled: Filled::Wanted,
    // As if it had been there from the first step on.
    slept: Some(Clock {
        tick: 0,
        warm: 0,
        cold: 0,
        frost: 0,
        sun: 0,
        night: 0,
        snow: 0,
    }),
    edited: false,
    print: Print {
        solids: 0,
        water: 0,
        free: 0,
    },
};

enum Cells {
    Whole(Box<[Cell; CELLS]>),
    Packed(Vec<u8>),
}

/// A block outside the window.
struct Kept {
    slept: Clock,
    edited: bool,
    print: Print,
    water: u32,
    cells: Cells,
}

/// The part of a [`World`] that makes it a window.
#[derive(Default)]
pub(crate) struct Window {
    /// The window's first block in the world.
    at: Place,
    held: Vec<Held>,
    kept: BTreeMap<Place, Kept>,
    /// Kept whole: to be packed, one a step.
    to_pack: std::collections::VecDeque<Place>,
    /// The part being filled, in the world's pixels, and what is laid in
    /// each of its columns.
    filling: Option<([i32; 4], Vec<Vec<Run>>)>,
    /// What the world's own ground is strewn by.
    salt: u32,
    /// Known from the first step on.
    began: Option<Began>,
}

/// What was changed in a world, to save and to give back.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Edits {
    /// The clock and the window's place; without it there is nothing.
    pub clock: String,
    /// By block, `"x,y"`.
    pub blocks: BTreeMap<String, String>,
}

/// What [`Edits`] say.
struct Read {
    clock: Clock,
    tick: u32,
    rng: u32,
    steam: u64,
    snow: u64,
    at: Place,
    began: Began,
    /// Where, since when it slept, whether it did, and its cells packed.
    blocks: Vec<(Place, Clock, bool, Vec<u8>)>,
    tones: Vec<u32>,
}

impl Edits {
    /// Whether a world can be made from them.
    pub fn is_sound(&self) -> bool {
        if self.clock.is_empty() {
            self.blocks.is_empty()
        } else {
            self.read().is_some()
        }
    }

    fn read(&self) -> Option<Read> {
        let words: Vec<i64> = self
            .clock
            .split_whitespace()
            .map(|w| w.parse().ok())
            .collect::<Option<_>>()?;
        // After them, one for each tone of its laid wood.
        let (first, tones) = words.split_at_checked(17)?;
        let [
            FORMAT,
            clock @ ..,
            tick,
            rng,
            steam,
            snow,
            x,
            y,
            air,
            deep,
            frost,
        ] = first
        else {
            return None;
        };
        // An `f32` as its bits.
        let number = |n: i64| {
            let n = f32::from_bits(u32::try_from(n).ok()?);
            n.is_finite().then_some(n)
        };
        let clock: [i64; 7] = clock.try_into().ok()?;
        let clock = Clock::of(clock.map(|n| n.max(0) as u64));
        let block = |(place, text): (&String, &String)| {
            let (bx, by) = place.split_once(',')?;
            let bytes = from_text(text)?;
            let mut rest = bytes.as_slice();
            // How long it slept, and the weather it missed.
            let asleep = take_number(&mut rest)?;
            let mut missed = [0; 7];
            if asleep > 0 {
                missed[0] = asleep - 1;
                for n in &mut missed[1..] {
                    *n = take_number(&mut rest)?;
                }
            }
            Some((
                (bx.trim().parse().ok()?, by.trim().parse().ok()?),
                clock.since(&Clock::of(missed)),
                asleep > 0,
                rest.to_vec(),
            ))
        };
        Some(Read {
            clock,
            tick: u32::try_from(*tick).ok()?,
            rng: u32::try_from(*rng).ok()?,
            steam: u64::try_from(*steam).ok()?,
            snow: u64::try_from(*snow).ok()?,
            at: (i32::try_from(*x).ok()?, i32::try_from(*y).ok()?),
            began: Began {
                air: number(*air)?,
                deep: if *deep < 0 {
                    None
                } else {
                    Some(number(*deep)?)
                },
                frost: number(*frost)?,
            },
            blocks: self.blocks.iter().map(block).collect::<Option<_>>()?,
            tones: (tones.iter())
                .map(|&t| u32::try_from(t).ok())
                .collect::<Option<_>>()?,
        })
    }
}

/// The block in the pixels `r`, whole blocks of a window.
fn shifted(r: Rect, dx: i32, dy: i32) -> Rect {
    if r.is_empty() {
        return r;
    }
    let side = BLOCK as i32;
    let by = |v: u16, d: i32| (v as i32 - d * side) as u16;
    Rect {
        x0: by(r.x0, dx),
        y0: by(r.y0, dy),
        x1: by(r.x1, dx),
        y1: by(r.y1, dy),
    }
}

/// Water this thin stays where it lies on full water in the edge.
const THIN: u16 = 250;

impl World {
    /// A world without edges, seen through a window of `w` x `h` pixels
    /// (whole blocks: at least 3 wide and 2 high) whose first block is `at`.
    /// All of it has to be filled first: see [`wanted`](Self::wanted).
    pub fn window(w: usize, h: usize, seed: u32, ambient: f32, at: (i32, i32)) -> World {
        let blocks = |n: usize, least: usize| n.div_ceil(BLOCK).max(least) * BLOCK;
        let mut world = World::new(blocks(w, 3), blocks(h, 2), seed, ambient);
        for c in &mut world.cells {
            c.mat = AIR;
        }
        world.live = Rect {
            x0: BLOCK as u16,
            y0: 1,
            x1: (world.w - BLOCK - 1) as u16,
            y1: (world.h - BLOCK - 1) as u16,
        };
        world.window = Some(Box::new(Window {
            at,
            held: vec![NEW; world.bw * world.bh],
            salt: ground::hash(seed as i32, 0, 0x5eed),
            ..Window::default()
        }));
        world
    }

    /// Where the box's first pixel is in the world; 0, 0 without a window.
    pub fn corner(&self) -> [i32; 2] {
        self.window
            .as_ref()
            .map_or([0; 2], |w| [w.at.0 * BLOCK as i32, w.at.1 * BLOCK as i32])
    }

    /// Whether the box is a window on a larger world.
    pub fn is_window(&self) -> bool {
        self.window.is_some()
    }

    /// The pixel column and row of the picture that show the window's first
    /// ones: a block keeps its place in the picture when the window moves.
    pub fn seam(&self) -> [usize; 2] {
        let [x, y] = self.corner();
        [
            x.rem_euclid(self.w as i32) as usize,
            y.rem_euclid(self.h as i32) as usize,
        ]
    }

    /// `r`, within one block, in the picture's pixels.
    pub(crate) fn on_picture(&self, r: Rect) -> Rect {
        if self.window.is_none() {
            return r;
        }
        let [sx, sy] = self.seam();
        let to = |v: u16, by: usize, all: usize| ((v as usize + by) % all) as u16;
        Rect {
            x0: to(r.x0, sx, self.w),
            y0: to(r.y0, sy, self.h),
            x1: to(r.x1, sx, self.w),
            y1: to(r.y1, sy, self.h),
        }
    }

    /// Whether the block is stepped.
    #[inline(always)]
    pub(crate) fn steps(&self, bx: usize, by: usize) -> bool {
        self.window.is_none() || bx > 0 && bx + 1 < self.bw && by + 1 < self.bh
    }

    /// A game or a body writes into the block at `x`, `y`: `false` if it may
    /// not.
    pub(crate) fn write(&mut self, x: usize, y: usize) -> bool {
        let i = y / BLOCK * self.bw + x / BLOCK;
        let Some(window) = &mut self.window else {
            return true;
        };
        let held = &mut window.held[i];
        match held.filled {
            Filled::Filling => true,
            // Filling the ground of one block changes no other.
            _ if window.filling.is_some() => false,
            Filled::Yes => {
                held.edited = true;
                true
            }
            // It is not there yet.
            _ => false,
        }
    }

    // ---- the world's own ground ---------------------------------------------

    /// A pixel's place in the world.
    #[inline(always)]
    pub(crate) fn place(&self, x: usize, y: usize) -> [i32; 2] {
        let [cx, cy] = self.corner();
        [x as i32 + cx, y as i32 + cy]
    }

    /// What ground is made for: the weather now, or while a part is filled
    /// that of the world's first step.
    pub(crate) fn began(&self) -> Began {
        let window = self.window.as_ref();
        let first = window.filter(|w| w.filling.is_some()).and_then(|w| w.began);
        first.unwrap_or(Began {
            air: self.ambient,
            deep: self.deep,
            frost: self.frost_depth,
        })
    }

    pub(crate) fn salt(&self) -> Option<u32> {
        self.window.as_ref().map(|w| w.salt)
    }

    /// The part being filled in the box's pixels, or all that can change:
    /// `[x0, y0, x1, y1]`, the last ones not in it.
    pub(crate) fn may_change(&self) -> [i32; 4] {
        let (rim, w, h) = (self.rim(), self.w as i32, self.h as i32);
        let all = [rim, rim, w - rim, h - rim];
        let Some(([x, y, wide, high], _)) = self.window.as_ref().and_then(|w| w.filling.as_ref())
        else {
            return all;
        };
        let [cx, cy] = self.corner();
        let (x, y) = (x - cx, y - cy);
        [
            x.clamp(0, w),
            y.clamp(0, h),
            (x + wide).clamp(0, w),
            (y + high).clamp(0, h),
        ]
    }

    /// Remembers that `mat` was put in the box `[x, y, w, h]`, in the box's
    /// pixels, while a part is filled.
    pub(crate) fn note_laid(&mut self, [x, y, w, h]: [i32; 4], mat: u8) {
        let [cx, cy] = self.corner();
        let Some((part, columns)) = self.window.as_mut().and_then(|w| w.filling.as_mut()) else {
            return;
        };
        let (from, to) = (y.saturating_add(cy), y.saturating_add(h).saturating_add(cy));
        if from >= to {
            return;
        }
        let first = x.saturating_add(cx).saturating_sub(part[0]);
        for x in first.max(0)..first.saturating_add(w).min(part[2]) {
            let runs = &mut columns[x as usize];
            // What was there is gone.
            let mut left = Vec::with_capacity(runs.len() + 2);
            for r in runs.iter() {
                if r.from < from {
                    left.push(Run {
                        to: r.to.min(from),
                        ..*r
                    });
                }
                if r.to > to {
                    left.push(Run {
                        from: r.from.max(to),
                        ..*r
                    });
                }
            }
            if matches!(mat, SOIL | STONE | WATER) {
                left.push(Run { from, to, mat });
            }
            left.sort_unstable_by_key(|r| r.from);
            *runs = left;
        }
    }

    fn laid(&self, x: usize) -> Option<&[Run]> {
        let (part, columns) = self.window.as_ref()?.filling.as_ref()?;
        let x = self.place(x, 0)[0] - part[0];
        Some(columns.get(usize::try_from(x).ok()?)?)
    }

    /// The first soil laid in column `x` of the part being filled, in the
    /// world's rows. `None` when none is filled.
    pub(crate) fn first_laid(&self, x: usize) -> Option<Option<i32>> {
        Some(self.laid(x)?.iter().find(|r| r.mat == SOIL).map(|r| r.from))
    }

    /// The earth laid in one piece with row `y` of column `x`: the box's rows
    /// of it that are in the part being filled, and the world's row of its
    /// first soil.
    pub(crate) fn laid_with(&self, x: usize, y: usize) -> Option<(usize, usize, i32)> {
        let runs = self.laid(x)?;
        let [_, cy] = self.corner();
        let row = y as i32 + cy;
        let earth = |r: &Run| r.mat != WATER;
        let mut i = runs.iter().position(|r| r.to > row && earth(r))?;
        while i > 0 && runs[i - 1].to == runs[i].from && earth(&runs[i - 1]) {
            i -= 1;
        }
        let mut last = i;
        while last + 1 < runs.len()
            && runs[last].to == runs[last + 1].from
            && earth(&runs[last + 1])
        {
            last += 1;
        }
        let piece = &runs[i..=last];
        // A wall of stone is as the air.
        let first = piece
            .iter()
            .find(|r| r.mat == SOIL)
            .map_or(i32::MAX, |r| r.from);
        let [_, y0, _, y1] = self.may_change();
        let row = |y: i32| y.saturating_sub(cy).clamp(y0, y1) as usize;
        Some((row(piece[0].from), row(piece[piece.len() - 1].to), first))
    }

    // ---- moving -----------------------------------------------------------

    /// The move, in blocks, that brings the middle of the stepped part back
    /// to `x`, `y` (in pixels of the box). 0, 0 while it is not far off.
    pub fn off_centre(&self, x: f32, y: f32) -> (i32, i32) {
        if self.window.is_none() || !(x.is_finite() && y.is_finite()) {
            return (0, 0);
        }
        let side = BLOCK as f32;
        // Upwards the box ends in the sky: less room, a tighter hold.
        let blocks = |at: f32, from: usize, to: usize, slack: f32| {
            let off = at - (from + to) as f32 / 2.0;
            if off > -slack && off < slack {
                return 0;
            }
            let half = if off < 0.0 { -0.5 } else { 0.5 };
            (off / side + half).clamp(-1.0e6, 1.0e6) as i32
        };
        (
            blocks(x, BLOCK, self.w - BLOCK, side),
            blocks(y, 0, self.h - BLOCK, side * 0.625),
        )
    }

    /// Moves the window by whole blocks. What it leaves is kept, what it
    /// comes to is as it was left, or wanted.
    pub fn move_by(&mut self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        let Some(mut window) = self.window.take() else {
            return;
        };
        let (bw, bh) = (self.bw as i32, self.bh as i32);
        let now = self.clock;
        let stays = |bx: i32, by: i32| (0..bw).contains(&(bx - dx)) && (0..bh).contains(&(by - dy));
        for by in 0..bh {
            for bx in 0..bw {
                let held = window.held[(by * bw + bx) as usize];
                if stays(bx, by) || held.filled != Filled::Yes {
                    continue;
                }
                let place = (window.at.0 + bx, window.at.1 + by);
                let cells = self.block(bx as usize, by as usize);
                window.kept.insert(
                    place,
                    Kept {
                        slept: held.slept.unwrap_or(now),
                        edited: held.edited,
                        print: held.print,
                        water: cells.iter().map(water_in).sum(),
                        cells: Cells::Whole(cells),
                    },
                );
                window.to_pack.push_back(place);
            }
        }
        window.at.0 += dx;
        window.at.1 += dy;
        self.slide_cells(dx as isize * BLOCK as isize, dy as isize * BLOCK as isize);

        let slid = |n: usize| {
            let (bx, by) = (n as i32 % bw + dx, n as i32 / bw + dy);
            ((0..bw).contains(&bx) && (0..bh).contains(&by)).then_some((by * bw + bx) as usize)
        };
        let count = window.held.len();
        window.held = (0..count)
            .map(|n| slid(n).map_or(NEW, |o| window.held[o]))
            .collect();
        for rects in [&mut self.next, &mut self.paint, &mut self.felt] {
            *rects = (0..count)
                .map(|n| slid(n).map_or(Rect::EMPTY, |o| shifted(rects[o], dx, dy)))
                .collect();
        }
        self.hot = (0..count)
            .map(|n| slid(n).is_some_and(|o| self.hot[o]))
            .collect();
        let by = [dx * BLOCK as i32, dy * BLOCK as i32];
        for spots in [&mut self.embers, &mut self.flames] {
            *spots = (0..count)
                .map(|n| slid(n).map_or(Default::default(), |o| spots[o].moved(by[0], by[1])))
                .collect();
        }
        self.notes.moved(by, count, |o| {
            let (bx, by) = (o as i32 % bw, o as i32 / bw);
            stays(bx, by).then(|| ((by - dy) * bw + bx - dx) as usize)
        });

        for (n, held) in window.held.iter_mut().enumerate() {
            let (bx, by) = (n % self.bw, n / self.bw);
            if slid(n).is_none() {
                let place = (window.at.0 + bx as i32, window.at.1 + by as i32);
                let cells = window.kept.remove(&place).map(|kept| {
                    *held = Held {
                        filled: Filled::Yes,
                        slept: Some(kept.slept),
                        edited: kept.edited,
                        print: kept.print,
                    };
                    match kept.cells {
                        Cells::Whole(cells) => cells,
                        Cells::Packed(bytes) => unpack(&bytes, self.ambient),
                    }
                });
                self.set_block(bx, by, cells.as_deref());
            } else if !(bx > 0 && bx + 1 < self.bw && by + 1 < self.bh) && held.slept.is_none() {
                held.slept = Some(now);
            }
        }
        self.window = Some(window);
        self.move_bodies(by);
        self.move_lumps(by);
        let tops = std::mem::take(&mut self.tops);
        self.tops = (0..self.w as i32)
            .map(|x| {
                // Only a place to look from: the top of what is there.
                let old = tops.get((x + dx * BLOCK as i32) as usize);
                let top = |t: &u16| (*t as i32 - dy * BLOCK as i32).clamp(1, self.h as i32 - 1);
                old.map_or(1, top) as u16
            })
            .collect();
        // The row that was the first has a row above it now: its lit edge.
        if dy < 0 && -dy < bh {
            for bx in 0..self.bw {
                let i = -dy as usize * self.bw + bx;
                self.paint[i].add(
                    bx * BLOCK,
                    -dy as usize * BLOCK,
                    bx * BLOCK + BLOCK - 1,
                    -dy as usize * BLOCK,
                );
            }
        }
    }

    /// Slides every cell by whole pixels. What comes in is not set.
    fn slide_cells(&mut self, dx: isize, dy: isize) {
        if dx.unsigned_abs() >= self.w || dy.unsigned_abs() >= self.h {
            return;
        }
        if dy == 0 {
            // By way of a row of its own: moved onto itself by so little, the
            // copy waits for its own writes, up to ten times as long.
            let by = dx.unsigned_abs();
            let mut row = vec![Cell::default(); self.w - by];
            let (from, to) = if dx > 0 { (by, 0) } else { (0, by) };
            for cells in self.cells.chunks_exact_mut(self.w) {
                row.copy_from_slice(&cells[from..][..self.w - by]);
                cells[to..][..self.w - by].copy_from_slice(&row);
            }
            return;
        }
        let by = dy * self.w as isize + dx;
        let n = self.cells.len();
        if by > 0 {
            self.cells.copy_within(by as usize.., 0);
        } else {
            self.cells
                .copy_within(..n - by.unsigned_abs(), by.unsigned_abs());
        }
    }

    /// A block's cells. A body's are air: it draws itself again.
    fn block(&self, bx: usize, by: usize) -> Box<[Cell; CELLS]> {
        let mut out = Box::new([Cell::default(); CELLS]);
        for (y, row) in out.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            let y = by * BLOCK + y;
            if y < self.h {
                let (from, n) = (bx * BLOCK, BLOCK.min(self.w - bx * BLOCK));
                row[..n].copy_from_slice(&self.cells[y * self.w + from..][..n]);
            }
        }
        for c in out.iter_mut().filter(|c| c.mat == BODY) {
            *c = Cell {
                mat: AIR,
                life: 0,
                mass: 0,
                h: self.ambient,
            };
        }
        out
    }

    /// Puts a block's cells in, or air.
    fn set_block(&mut self, bx: usize, by: usize, cells: Option<&[Cell; CELLS]>) {
        let air = Cell {
            mat: AIR,
            life: 0,
            mass: 0,
            h: self.ambient,
        };
        let n = BLOCK.min(self.w - bx * BLOCK);
        for y in 0..BLOCK.min(self.h - by * BLOCK) {
            let at = (by * BLOCK + y) * self.w + bx * BLOCK;
            let row = &mut self.cells[at..at + n];
            match cells {
                Some(cells) => row.copy_from_slice(&cells[y * BLOCK..][..n]),
                None => row.fill(air),
            }
        }
        if cells.is_some_and(|c| c.iter().any(|c| c.mat == EMBER)) {
            self.embers_in(bx, by);
        }
        self.show_block(bx, by);
    }

    /// All of the block is drawn and felt again.
    fn show_block(&mut self, bx: usize, by: usize) {
        let i = by * self.bw + bx;
        let (x, y) = (bx * BLOCK, by * BLOCK);
        let (x1, y1) = ((x + BLOCK).min(self.w) - 1, (y + BLOCK).min(self.h) - 1);
        self.paint[i].add(x, y, x1, y1);
        self.felt[i].add(x, y, x1, y1);
        // The row under it may have lost or gained its lit edge.
        if y1 + 1 < self.h {
            self.paint[i + self.bw].add(x, y1 + 1, x1, y1 + 1);
        }
    }

    // ---- filling ------------------------------------------------------------

    /// Whether some of the box is still to be filled in. What lies beside it
    /// would fall into it: do not step until then.
    pub fn waits(&self) -> bool {
        let window = self.window.as_ref();
        window.is_some_and(|w| w.held.iter().any(|h| h.filled != Filled::Yes))
    }

    /// The parts of the box never seen before, each once: whole blocks, one
    /// above the other, `[x, y, w, h]` in the world's pixels. Fill each
    /// between [`begin_fill`](Self::begin_fill) and
    /// [`end_fill`](Self::end_fill), as it was when the world began: it then
    /// catches up with the clock.
    pub fn wanted(&mut self) -> Vec<[i32; 4]> {
        let mut out: Vec<[i32; 4]> = Vec::new();
        let (bw, bh, corner, side) = (self.bw, self.bh, self.corner(), BLOCK as i32);
        let Some(window) = &mut self.window else {
            return out;
        };
        for bx in 0..bw {
            for by in 0..bh {
                let held = &mut window.held[by * bw + bx];
                if held.filled != Filled::Wanted {
                    continue;
                }
                held.filled = Filled::Asked;
                let (x, y) = (corner[0] + bx as i32 * side, corner[1] + by as i32 * side);
                match out.last_mut() {
                    Some(up) if up[0] == x && up[1] + up[3] == y => up[3] += side,
                    _ => out.push([x, y, side, side]),
                }
            }
        }
        out
    }

    /// The blocks of `part` still in the window that wait to be filled.
    fn waiting(&self, part: [i32; 4], filled: Filled) -> Vec<usize> {
        let side = BLOCK as i32;
        let Some(window) = &self.window else {
            return Vec::new();
        };
        (0..window.held.len())
            .filter(|i| {
                let x = (window.at.0 + (i % self.bw) as i32) * side;
                let y = (window.at.1 + (i / self.bw) as i32) * side;
                window.held[*i].filled == filled
                    && (part[0]..part[0] + part[2]).contains(&x)
                    && (part[1]..part[1] + part[3]).contains(&y)
            })
            .collect()
    }

    /// From now on what is put lands in `part` only, and is no edit.
    pub fn begin_fill(&mut self, part: [i32; 4]) {
        let blocks = self.waiting(part, Filled::Asked);
        if let Some(window) = &mut self.window {
            let columns = vec![Vec::new(); part[2].clamp(0, 1 << 16) as usize];
            window.filling = Some((part, columns));
            for i in blocks {
                window.held[i].filled = Filled::Filling;
            }
        }
    }

    /// `part` is as it was when the world began.
    pub fn end_fill(&mut self, part: [i32; 4]) {
        self.beds(part);
        for i in self.waiting(part, Filled::Filling) {
            let (bx, by) = (i % self.bw, i / self.bw);
            let print = Print::of(self.block(bx, by).iter());
            if !self.steps(bx, by) {
                // It lies as it was filled until the box steps it.
                self.next[i] = Rect::EMPTY;
            }
            if let Some(window) = &mut self.window {
                window.held[i].filled = Filled::Yes;
                window.held[i].print = print;
            }
        }
        if let Some(window) = &mut self.window {
            window.filling = None;
        }
    }

    /// Ground under water that is not ice to its bottom never froze, and drank
    /// what it holds long ago: as wet as `seep` leaves it at rest, so a pond
    /// keeps its water.
    fn beds(&mut self, [px, _, wide, _]: [i32; 4]) {
        let Began { deep, frost, .. } = self.began();
        let Some(deep) = deep.filter(|deep| *deep > 0.0) else {
            return;
        };
        let [cx, cy] = self.corner();
        let [x0, y0, x1, y1] = self.may_change();
        for x in (px - cx).max(x0)..(px - cx + wide).min(x1) {
            let x = x as usize;
            let bed = self.laid(x).and_then(|runs| {
                let under = |r: &&[Run]| r[0].mat == WATER && r[0].to == r[1].from;
                let pair = runs.windows(2).find(under)?;
                (pair[1].mat == SOIL).then_some(pair[1].from - cy)
            });
            let Some(bed) = bed else {
                continue;
            };
            for y in bed.max(y0)..y1 {
                let depth = (y - bed) as f32;
                let now = self.ground_degrees(depth as usize);
                // Water is put at a degree at the least.
                let least = deep.min(1.0);
                let t = least + (deep - least) * (depth / frost.max(1.0)).min(1.0);
                let c = self.cells[y as usize * self.w + x];
                let stone = c.mat == STONE && c.mass == ground::BURIED;
                let wet = (SOAKED as i32 - ground::SEEPS as i32 * (y - bed)).max(0) as u16;
                if now >= deep && wet <= ground::DAMP || c.mat != SOIL && !stone {
                    break;
                }
                let cell = if stone {
                    Cell { h: t, ..c }
                } else {
                    let mass = c.mass.max(wet);
                    Cell {
                        mass,
                        h: ground::soil_heat(t, mass),
                        ..c
                    }
                };
                self.put(x, y as usize, cell);
            }
        }
    }

    // ---- before each step ---------------------------------------------------

    /// Whether snow in the open melts: it throws back all but a quarter of the
    /// sun, and gives the air 10 W/m2 for each degree it is warmer.
    pub(crate) fn sun_melts(&self) -> bool {
        self.ambient + self.sky.max(0.0) * 0.025 > 0.0
    }

    /// Counts the weather, wakes what came into the stepped part, and packs
    /// one block that left.
    pub(crate) fn window_step(&mut self) {
        let now = self.began();
        if let Some(window) = &mut self.window {
            window.began.get_or_insert(now);
        }
        let sun = self.sky.max(0.0);
        let degrees = self.ambient * 16.0;
        let melts = self.sun_melts();
        let c = &mut self.clock;
        c.tick += 1;
        c.warm += degrees.max(0.0) as u64;
        c.cold += (-degrees).max(0.0) as u64;
        if melts {
            c.sun += sun as u64;
        } else {
            c.frost += (-degrees).max(0.0) as u64;
        }
        c.night += (-self.sky).max(0.0) as u64;
        let wide = (self.live.x1 - self.live.x0 + 1) as u64;
        c.snow += self.flakes as u64 * 65536 / wide;
        if self.window.is_some() {
            self.wake_new();
            self.pack_one();
        }
    }

    /// Blocks that slept and are stepped now catch up and wake. The sleeping
    /// ones beside them catch up when it snowed, or the snow before the edge
    /// would slide down onto bare ground.
    fn wake_new(&mut self) {
        let Some(mut window) = self.window.take() else {
            return;
        };
        let last = self.bw - 1;
        for bx in 0..=last {
            let edge = bx == 0 || bx == last;
            let mut by = 0;
            while by < self.bh - 1 {
                let due = |held: &Held| match held.slept {
                    Some(slept) if held.filled == Filled::Yes => {
                        !edge || self.clock.snow - slept.snow >= SNOWED
                    }
                    _ => false,
                };
                let slept = window.held[by * self.bw + bx].slept;
                // The blocks under it that slept as long, together.
                let first = by;
                while by < self.bh - 1 {
                    let held = &mut window.held[by * self.bw + bx];
                    if held.slept != slept || !due(held) {
                        break;
                    }
                    held.slept = edge.then_some(self.clock);
                    by += 1;
                }
                let Some(slept) = slept.filter(|_| by > first) else {
                    by += 1;
                    continue;
                };
                self.catch_up(bx, first, by, &slept);
                for by in first..by {
                    let i = by * self.bw + bx;
                    if self.embers[i].any() {
                        self.embers_in(bx, by);
                    }
                    self.show_block(bx, by);
                    if !edge {
                        self.next[i] = self.felt[i];
                        self.hot[i] = true;
                    }
                }
            }
        }
        self.window = Some(window);
    }

    fn pack_one(&mut self) {
        let Some(window) = &mut self.window else {
            return;
        };
        while let Some(place) = window.to_pack.pop_front() {
            // It may have come back meanwhile.
            if let Some(kept) = window.kept.get_mut(&place)
                && let Cells::Whole(cells) = &kept.cells
            {
                kept.cells = Cells::Packed(pack(cells));
                return;
            }
        }
    }

    /// What came into the sleeping blocks beside the stepped ones comes to
    /// rest there: snow, ash and loose soil fall straight down, water runs on
    /// outwards, smoke and steam are gone. `now` is what changed there.
    pub(crate) fn rest_at_edges(&mut self) {
        if self.window.is_none() {
            return;
        }
        for i in 0..self.now.len() {
            let (bx, by) = (i % self.bw, i / self.bw);
            if self.steps(bx, by) {
                continue;
            }
            self.hot[i] = false;
            let r = std::mem::replace(&mut self.now[i], Rect::EMPTY);
            if r.is_empty() {
                continue;
            }
            let out = match bx {
                0 => -1,
                _ if bx + 1 == self.bw => 1,
                _ => 0,
            };
            for y in (r.y0 as usize..=r.y1 as usize).rev() {
                for x in r.x0 as usize..=r.x1 as usize {
                    self.rest(x, y, out);
                }
            }
        }
    }

    fn rest(&mut self, x: usize, y: usize, out: isize) {
        let w = self.w;
        let p = y * w + x;
        let c = self.cells[p];
        match c.mat {
            SMOKE | STEAM | FIRE => {
                if c.mat == STEAM {
                    self.steam_out += c.mass as u64;
                }
                self.cells[p] = Cell {
                    mat: AIR,
                    life: 0,
                    mass: 0,
                    h: self.ambient,
                };
                self.repaint(x, y);
            }
            SOIL if c.life & ground::LOOSE != 0 => {
                // It sinks in water, which rises over it a pixel.
                let (mut at, mut py) = (p, y);
                while py + 1 < self.h && (open(self.mat(at + w)) || self.mat(at + w) == WATER) {
                    self.cells.swap(at, at + w);
                    self.repaint(x, py);
                    (at, py) = (at + w, py + 1);
                }
                if at != p {
                    self.repaint(x, py);
                    self.repaint(x, (py + 1).min(self.h - 1));
                }
            }
            SNOW | ASH | WATER => {
                // Its fall ends here, and makes no splash later.
                if c.mat == WATER {
                    self.cells[p].life = 0;
                }
                let full = |c: Cell| c.mat == WATER && c.mass >= 1000;
                if c.mat == WATER && c.mass <= THIN && y + 1 < self.h && full(self.cells[p + w]) {
                    // A film on a pond: it would pile up at the block's end.
                    return;
                }
                let (mut at, mut px, mut py) = (p, x, y);
                // At most across the block and down the box.
                for _ in 0..BLOCK + self.h {
                    if py + 1 >= self.h {
                        break;
                    }
                    let under = self.cells[at + w];
                    if open(under.mat) {
                        at += w;
                        py += 1;
                        continue;
                    }
                    if c.mat != WATER {
                        break;
                    }
                    if under.mat == WATER && under.mass < 1000 {
                        let n = self.cells[p].mass.min(1000 - under.mass);
                        self.pour(p, at + w, n);
                        self.repaint(x, y);
                        self.repaint(px, py + 1);
                        if self.mat(p) != WATER {
                            return;
                        }
                    }
                    let side = px as isize + out;
                    if out == 0 || side < 0 || side >= w as isize {
                        break;
                    }
                    let next = at.wrapping_add_signed(out);
                    if !open(self.mat(next)) {
                        break;
                    }
                    (at, px) = (next, side as usize);
                }
                if at != p {
                    self.cells.swap(p, at);
                    self.repaint(x, y);
                    self.repaint(px, py);
                }
            }
            _ => {}
        }
    }

    // ---- counting and saving --------------------------------------------------

    /// Water in the blocks outside the box, kg/m3 cells. With
    /// [`water`](Self::water) it is all there is.
    pub fn water_away(&self) -> u64 {
        self.window
            .iter()
            .flat_map(|w| w.kept.values())
            .map(|k| k.water as u64)
            .sum()
    }

    /// How many blocks are kept outside the box, and how many bytes they
    /// take.
    pub fn away(&self) -> (usize, usize) {
        let Some(window) = &self.window else {
            return (0, 0);
        };
        let bytes = |k: &Kept| match &k.cells {
            Cells::Whole(_) => CELLS * size_of::<Cell>(),
            Cells::Packed(b) => b.len(),
        };
        (window.kept.len(), window.kept.values().map(bytes).sum())
    }

    /// Whether a block has to be saved: a game or a body changed it, its
    /// solid matter is not where it was filled in, or its water is not what
    /// was filled in and the snow since.
    fn differs(&self, edited: bool, print: Print, now: Print, slept: &Clock) -> bool {
        // A block catches up the snow of at most this many flakes a column.
        let fell = (slept.snow >> 16).min(crate::age::MOST_SNOW as u64) as u32;
        let give = print.free / 10 + 100 * BLOCK as u32;
        edited
            || print.solids != now.solids
            || now.water + give < print.water
            || now.water > print.water + fell * 100 * BLOCK as u32 + give
    }

    /// What differs from what was filled in, packed as text. A box without a
    /// window was filled in by the game itself: all its matter is saved.
    pub fn edits(&self) -> Edits {
        let mut out = Edits::default();
        let mut save = |place: Place, slept: Option<&Clock>, cells: &[u8]| {
            let mut bytes = Vec::with_capacity(cells.len() + 8);
            // How long it has slept, and what weather it has missed.
            match slept.filter(|s| s.tick < self.clock.tick) {
                None => put_number(&mut bytes, 0),
                Some(slept) => {
                    let missed = self.clock.since(slept).parts();
                    put_number(&mut bytes, missed[0] + 1);
                    for n in &missed[1..] {
                        put_number(&mut bytes, *n);
                    }
                }
            }
            bytes.extend_from_slice(cells);
            out.blocks
                .insert(format!("{},{}", place.0, place.1), to_text(&bytes));
        };
        for i in 0..self.bw * self.bh {
            let (bx, by) = (i % self.bw, i / self.bw);
            let place = (bx as i32, by as i32);
            let Some(window) = &self.window else {
                if self.has_matter(bx, by) {
                    save(place, None, &pack(&self.block(bx, by)));
                }
                continue;
            };
            let held = &window.held[i];
            if held.filled != Filled::Yes {
                continue;
            }
            let cells = self.block(bx, by);
            let slept = held.slept.unwrap_or(self.clock);
            if self.differs(held.edited, held.print, Print::of(cells.iter()), &slept) {
                let place = (window.at.0 + place.0, window.at.1 + place.1);
                save(place, held.slept.as_ref(), &pack(&cells));
            }
        }
        for (place, kept) in self.window.iter().flat_map(|w| &w.kept) {
            let (bytes, now);
            let packed = match &kept.cells {
                Cells::Whole(cells) => {
                    now = Print::of(cells.iter());
                    bytes = pack(cells);
                    &bytes
                }
                Cells::Packed(packed) => {
                    now = if kept.edited {
                        Print::default()
                    } else {
                        Print::of(unpack(packed, self.ambient).iter())
                    };
                    packed
                }
            };
            if self.differs(kept.edited, kept.print, now, &kept.slept) {
                save(*place, Some(&kept.slept), packed);
            }
        }
        if self.clock.tick > 0 || !out.blocks.is_empty() {
            let at = self.window.as_ref().map_or((0, 0), |w| w.at);
            let mut words = vec![FORMAT.to_string()];
            words.extend(self.clock.parts().map(|n| n.to_string()));
            words.extend([self.tick, self.rng].map(|n| n.to_string()));
            words.extend([self.steam_out, self.snow_in].map(|n| n.to_string()));
            words.extend([at.0, at.1].map(|n| n.to_string()));
            let window = self.window.as_ref();
            let began = window.and_then(|w| w.began).unwrap_or(self.began());
            let bits = |n: f32| n.to_bits().to_string();
            words.extend([
                bits(began.air),
                began.deep.map_or("-1".into(), bits),
                bits(began.frost),
            ]);
            words.extend(self.tones.iter().map(|n| n.to_string()));
            out.clock = words.join(" ");
        }
        out
    }

    /// Whether the block of a box with walls holds anything but its frame.
    fn has_matter(&self, bx: usize, by: usize) -> bool {
        let end = |b: usize, all: usize| (b * BLOCK + BLOCK).min(all - 1);
        (by * BLOCK..end(by, self.h)).any(|y| {
            y > 0 && (bx * BLOCK..end(bx, self.w)).any(|x| x > 0 && self.mat(y * self.w + x) != AIR)
        })
    }

    /// Takes back what [`edits`](Self::edits) gave, into a world just made:
    /// blocks that were not saved are wanted again. `false` if it is not of
    /// that shape; the world is then as it was made.
    pub fn set_edits(&mut self, edits: &Edits) -> bool {
        if edits.clock.is_empty() {
            return edits.blocks.is_empty();
        }
        let Some(read) = edits.read() else {
            return false;
        };
        let Read {
            clock,
            tick,
            rng,
            steam,
            snow,
            at: (x, y),
            began,
            blocks,
            tones,
        } = read;
        self.tones = tones;
        (self.clock, self.tick, self.rng) = (clock, tick, rng | 1);
        (self.steam_out, self.snow_in) = (steam, snow);
        let Some(window) = &mut self.window else {
            for ((bx, by), .., bytes) in blocks {
                if (0..self.bw as i32).contains(&bx) && (0..self.bh as i32).contains(&by) {
                    let cells = unpack(&bytes, self.ambient);
                    self.set_block(bx as usize, by as usize, Some(&cells));
                }
            }
            self.frame();
            self.wake_all();
            return true;
        };
        **window = Window {
            at: (x, y),
            held: vec![NEW; self.bw * self.bh],
            salt: window.salt,
            began: (clock.tick > 0).then_some(began),
            ..Window::default()
        };
        for (place, slept, asleep, bytes) in blocks {
            let i = (place.0.wrapping_sub(x), place.1.wrapping_sub(y));
            let cells = unpack(&bytes, self.ambient);
            if (0..self.bw as i32).contains(&i.0) && (0..self.bh as i32).contains(&i.1) {
                self.set_block(i.0 as usize, i.1 as usize, Some(&cells));
                let n = i.1 as usize * self.bw + i.0 as usize;
                if let Some(window) = &mut self.window {
                    window.held[n] = Held {
                        filled: Filled::Yes,
                        slept: Some(if asleep { slept } else { clock }),
                        edited: true,
                        print: Print::default(),
                    };
                }
            } else if let Some(window) = &mut self.window {
                window.kept.insert(
                    place,
                    Kept {
                        slept,
                        edited: true,
                        print: Print::default(),
                        water: cells.iter().map(water_in).sum(),
                        cells: Cells::Packed(bytes),
                    },
                );
            }
        }
        true
    }
}
