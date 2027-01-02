//! What holds a body up: the ground under feet, and the prints they leave.
//!
//! Soil, stone, wood, char, embers, ice and snow that lies hold. Air, gases,
//! flames, water, ash and falling snow do not. A foot sinks into loose snow
//! as deep as its print will be, so pressing the snow under a body never
//! moves the body ([`World::print_depth`]).

use crate::mats::*;
use crate::world::{Cell, Rect, World};
use std::ops::Range;

/// The highest step between two columns that is still one surface, in pixels:
/// 12 cm. Anything higher is a wall.
pub const STEP: i32 = 3;
/// The surface a body feels is the mean of this many columns each side, so
/// steps of a pixel are a gentle slope.
const SMOOTH: usize = 3;
/// A step of one pixel is taken over this many columns each side, up to half
/// way to the next step: the stairs that pixels make of a gentle slope are a
/// straight line. Higher steps are not.
const TREAD: usize = 8;
/// How high a wall is taken to go on beside a piece.
const WALL: f32 = 64.0;
/// A hole lower than this is filled: no body fits in.
const HOLE: i32 = 3;
/// How far a piece goes on under its box while matter does, so the shortest
/// way out of it is up.
const UNDER: i32 = 16;
/// And how far over its box, inside the matter: no body beside a wall stands
/// on the top of a piece.
const OVER: i32 = 16;
/// A bit for each material that holds.
const HOLDS: u64 = {
    let (mut bits, mut m) = (0, 0);
    while m < 64 {
        bits |= (holds(m) as u64) << m;
        m += 1;
    }
    bits
};
/// Pieces are one while their tops are this near to one straight line.
const STRAIGHT: f32 = 0.03;
/// The most pixels a foot sinks into fresh snow.
const DEEPEST: usize = 3;
/// Snow lighter than this is fresh, kg/m3.
pub(crate) const FRESH: u16 = 175;
/// Snow is pressed up to this, kg/m3.
const PRESSED: u16 = 700;

/// How far beside a box, and over and under it, its ground depends on.
const BESIDE: usize = 2 + SMOOTH + TREAD;
const REACH: usize = STEP as usize * (SMOOTH + 3) + HOLE as usize + 2 * DEEPEST;

/// A piece of ground: a box whose top slopes from `top[0]` on its left to
/// `top[1]` on its right, in pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Footing {
    pub x0: f32,
    pub x1: f32,
    pub top: [f32; 2],
    pub bottom: f32,
    /// The ground goes on past the left, the right side.
    pub joined: [bool; 2],
    /// Where it goes on: the height of the ground one pixel past that side.
    pub past: [f32; 2],
    /// Where the ground past each side ends: lower down, this one's side is
    /// the wall of a cave.
    pub under: [f32; 2],
}

impl Footing {
    /// Whether what changed in `part` may change the ground in the box of
    /// `side` pixels at `x`, `y`.
    pub fn feels(part: &Rect, x: usize, y: usize, side: usize) -> bool {
        let (x0, y0) = (part.x0 as usize, part.y0 as usize);
        let (x1, y1) = (part.x1 as usize, part.y1 as usize);
        x1 + BESIDE >= x && x0 < x + side + BESIDE && y1 + REACH >= y && y0 < y + side + REACH
    }
}

/// Matter from `top` down to `bottom` (not in it) in one column.
#[derive(Clone, Copy)]
struct Run {
    x: u32,
    top: i32,
    bottom: i32,
    /// `top` is a surface; else matter goes on above what was read.
    surface: bool,
    /// Its top is loose, and a body may go into it.
    loose: bool,
    /// The run whose surface goes on to the left, the right.
    beside: [Option<u32>; 2],
    /// What it comes to on both sides, after how many columns.
    step: [(usize, Next); 2],
    /// Its surface through the steps, and that smoothed.
    line: f32,
    mean: f32,
}

/// What a surface comes to on one side.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    /// Nothing for [`TREAD`] columns.
    Flat,
    /// A step of one pixel.
    Step(i32),
    /// A wall, an edge or something loose: that is no gentle slope.
    End,
}

/// Finds which surfaces go on from column to column, and smooths them. The
/// runs of column `c` are those from `starts[c]` to `starts[c + 1]`. The mean
/// is only taken in the columns of `own` and two beside them.
fn smooth(runs: &mut [Run], starts: &[usize], own: Range<usize>) {
    let columns = starts.len() - 1;
    for c in 0..columns {
        for i in starts[c]..starts[c + 1] {
            let (top, surface) = (runs[i].top, runs[i].surface);
            for (way, to) in [c.checked_sub(1), Some(c + 1)].into_iter().enumerate() {
                let Some(to) = to.filter(|to| surface && *to < columns) else {
                    continue;
                };
                runs[i].beside[way] = (starts[to]..starts[to + 1])
                    .filter(|j| runs[*j].surface && (runs[*j].top - top).abs() <= STEP)
                    .min_by_key(|j| (runs[*j].top - top).abs())
                    .map(|j| j as u32);
            }
        }
    }
    // What each run comes to, from what the one beside it does.
    let come = |runs: &[Run], i: usize, way: usize| -> (usize, Next) {
        let Some(to) = runs[i].beside[way].map(|j| &runs[j as usize]) else {
            return (0, Next::End);
        };
        match to.top - runs[i].top {
            0 if !to.loose => match to.step[way] {
                (n, _) if n + 1 >= TREAD => (TREAD, Next::Flat),
                (n, what) => (n + 1, what),
            },
            up if up.abs() == 1 && !to.loose => (0, Next::Step(up)),
            _ => (0, Next::End),
        }
    };
    for i in 0..runs.len() {
        runs[i].step[0] = come(runs, i, 0);
    }
    for i in (0..runs.len()).rev() {
        runs[i].step[1] = come(runs, i, 1);
    }
    // Half a step at the step, and a straight line to the next one.
    for run in runs.iter_mut().filter(|r| r.surface && !r.loose) {
        let [(l, a), (r, b)] = run.step;
        if a == Next::End || b == Next::End || a == b && a == Next::Flat {
            continue;
        }
        let far = |n: usize, what: Next| match what {
            Next::Flat => TREAD as f32,
            _ => n as f32 + 0.5,
        };
        let tread = (far(l, a) + far(r, b)).min(TREAD as f32);
        for (n, what) in run.step {
            if let Next::Step(up) = what {
                run.line += up as f32 / 2.0 * (1.0 - far(n, what) / tread).max(0.0);
            }
        }
    }
    for i in starts[own.start.saturating_sub(2)]..starts[(own.end + 2).min(columns)] {
        // As many columns each side, or an end would lean.
        let (mut sum, mut n) = (runs[i].line, 1);
        let (mut left, mut right) = (i, i);
        for _ in 0..SMOOTH {
            let (Some(l), Some(r)) = (runs[left].beside[0], runs[right].beside[1]) else {
                break;
            };
            (left, right) = (l as usize, r as usize);
            sum += runs[left].line + runs[right].line;
            n += 2;
        }
        runs[i].mean = sum / n as f32;
    }
}

/// Where a line met matter: how far along it (0 to 1), and the side.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    pub t: f32,
    pub normal: [f32; 2],
}

/// Two pixels of snow pressed into one.
pub(crate) fn pack(a: Cell, b: Cell) -> Cell {
    let mass = a.mass + b.mass;
    Cell {
        mat: PACKED,
        life: 0,
        mass,
        h: (a.h * a.mass as f32 + b.h * b.mass as f32) / mass.max(1) as f32,
    }
}

impl World {
    /// How far a foot sinks into the snow whose top pixel is `x`, `y`, and
    /// how deep its print is: up to 3 pixels in fresh snow, 1 in settled
    /// snow and in what fell on a print, 0 in snow pressed hard.
    pub fn print_depth(&self, x: usize, y: usize) -> usize {
        let at = |y: usize| -> (u8, u16) {
            if y >= self.h {
                return (STONE, 0);
            }
            let c = &self.cells[y * self.w + x];
            (c.mat, c.mass)
        };
        let mut n = 0;
        while n < DEEPEST {
            let ((a, wa), (b, wb)) = (at(y + 2 * n), at(y + 2 * n + 1));
            let fits = a == SNOW
                && (b == SNOW || b == PACKED && n == 0)
                && wa.saturating_add(wb) <= PRESSED;
            let fresh = b == SNOW && wa < FRESH && wb < FRESH;
            if !fits || n > 0 && !fresh {
                break;
            }
            n += 1;
            if !fresh {
                break;
            }
        }
        n
    }

    /// Presses a print into the snow whose top pixel is `x`, `y`: two pixels
    /// become one of packed snow, [`print_depth`](Self::print_depth) times.
    /// No water is lost. How deep it is.
    pub fn print(&mut self, x: usize, y: usize) -> usize {
        let n = self.print_depth(x, y);
        let air = Cell {
            mat: AIR,
            life: 0,
            mass: 0,
            h: self.ambient,
        };
        let mut packed = [air; DEEPEST];
        for (i, cell) in packed.iter_mut().enumerate().take(n) {
            let p = (y + 2 * i) * self.w + x;
            *cell = pack(self.cells[p], self.cells[p + self.w]);
        }
        for (i, cell) in packed.into_iter().enumerate().take(n) {
            self.put(x, y + i, air);
            self.put(x, y + n + i, cell);
        }
        n
    }

    /// The top pixel of the matter a foot at `y` (in pixels) stands on or in,
    /// in column `x`: looked for from a little under the foot up.
    fn under_foot(&self, x: i32, y: f32) -> Option<usize> {
        if x < 1 || x > self.w as i32 - 2 {
            return None;
        }
        let solid = |y: i32| {
            y >= 0 && y < self.h as i32 && { holds(self.mat(y as usize * self.w + x as usize)) }
        };
        let y = y as i32;
        let mut top = (y - 1..=y + STEP).find(|&y| solid(y))?;
        // Up to a print and a step above.
        let highest = top - 2 * DEEPEST as i32;
        while top > highest && solid(top - 1) {
            top -= 1;
        }
        (top > 0 && !solid(top - 1)).then_some(top as usize)
    }

    /// Feet from `x0` to `x1` stand with their soles at `y`: the snow under
    /// them is pressed where they touch it. The pixels pressed.
    pub fn tread(&mut self, x0: f32, x1: f32, y: f32) -> u32 {
        self.stand(x0, x1, y, true)
    }

    /// As [`World::tread`]. What still falls does not `pack` loose soil: it
    /// would be hard before the body is there.
    pub fn stand(&mut self, x0: f32, x1: f32, y: f32, pack: bool) -> u32 {
        let mut n = 0;
        for x in x0.max(0.0) as i32..=x1.min(self.w as f32) as i32 {
            // Only columns whose middle is under the foot.
            let mid = x as f32 + 0.5;
            if mid < x0 || mid > x1 {
                continue;
            }
            if let Some(top) = self.under_foot(x, y) {
                if pack {
                    self.firm(x as usize, top);
                }
                let holds = top + self.print_depth(x as usize, top);
                // A round sole on a slope stands a little over its middle.
                if y >= holds as f32 - 2.0 {
                    n += self.print(x as usize, top) as u32;
                }
            }
        }
        n
    }

    /// What of the 64 columns or fewer from `x0` to `x1` holds in row `y`.
    #[inline(always)]
    fn holding(&self, x0: usize, x1: usize, y: usize) -> u64 {
        let row = y * self.w;
        let mut bits = 0;
        for (i, c) in self.cells[row + x0..row + x1].iter().enumerate() {
            bits |= (HOLDS >> (c.mat & 63) & 1) << i;
        }
        if bits != 0 && self.gives() {
            for i in 0..x1 - x0 {
                bits &= !((self.soft(row + x0 + i) as u64) << i);
            }
        }
        bits
    }

    /// What holds round the rows from `y0` to `y1`, from `top` to `low` (at
    /// most 128 rows): of each column a bit for each row, the top one first.
    /// Read row by row, as they lie in memory, and no further than it counts.
    fn standing(&self, x: [usize; 2], y: [usize; 2], top: usize, low: usize) -> [u128; 64] {
        let mut rows = [0; 128];
        for y in y[0]..y[1] {
            rows[y - top] = self.holding(x[0], x[1], y);
        }
        // Nothing goes on over a gap higher than a step.
        let mut empty = 0;
        for y in (top..y[0]).rev() {
            let row = self.holding(x[0], x[1], y);
            rows[y - top] = row;
            empty = if row == 0 { empty + 1 } else { 0 };
            if empty > STEP {
                break;
            }
        }
        // Under solid matter as deep as a piece goes, nothing counts.
        let full = u64::MAX >> (64 - (x[1] - x[0]));
        let mut solid = true;
        for i in y[1]..low {
            if solid && i == y[1] + UNDER as usize {
                rows[i - top..low - top].fill(full);
                break;
            }
            let row = self.holding(x[0], x[1], i);
            rows[i - top] = row;
            solid &= row == full;
        }
        let mut out = [0; 64];
        let mut above = 0;
        for (i, row) in rows[..low - top].iter().enumerate() {
            // From here down it is the other way round.
            let mut turns = row ^ above;
            while turns != 0 {
                out[turns.trailing_zeros() as usize] ^= u128::MAX << i;
                turns &= turns - 1;
            }
            above = *row;
        }
        out
    }

    /// Adds what of column `x` holds from row `y0` to `y1`, top to bottom:
    /// the bits of `hold`.
    fn runs(&self, x: usize, y0: i32, y1: i32, hold: u128, out: &mut Vec<Run>) {
        let first = out.len();
        let at = |y: i32| self.mat(y as usize * self.w + x);
        let from = |y: i32| if y < y1 { hold >> (y - y0) } else { 0 };
        let mut y = y0;
        while from(y) != 0 {
            y += from(y).trailing_zeros() as i32;
            let top = y;
            y = (y + from(y).trailing_ones() as i32).min(y1);
            let mut bottom = y;
            // Snow and loose soil with nothing under them are falling.
            if y < y1 && open(at(y)) {
                while bottom > top && self.grain((bottom - 1) as usize * self.w + x) {
                    bottom -= 1;
                }
            }
            // What lies on a body that moves is its load, not ground: it
            // would hold the body down. So does what lies over snow that a
            // body goes through.
            let p = y as usize * self.w + x;
            if y < y1 && (self.carried(p) || self.soft(p)) {
                while bottom > top && self.rides((bottom - 1) as usize * self.w + x) {
                    bottom -= 1;
                }
            }
            if bottom == top {
                continue;
            }
            match out[first..].last_mut() {
                Some(up) if top - up.bottom < HOLE => up.bottom = bottom,
                _ => out.push(Run {
                    x: x as u32,
                    top,
                    bottom,
                    surface: top > y0 || y0 == 0,
                    loose: false,
                    beside: [None; 2],
                    step: [(0, Next::End); 2],
                    line: top as f32,
                    mean: top as f32,
                }),
            }
        }
        for r in out[first..].iter_mut().filter(|r| r.surface) {
            let sinks = self.print_depth(x, r.top as usize) as i32;
            r.loose = self.gives() && self.grain(r.top as usize * self.w + x);
            r.top = (r.top + sinks).min(r.bottom);
            (r.line, r.mean) = (r.top as f32, r.top as f32);
        }
    }

    /// The ground in the box of `side` pixels at `x`, `y`: a slope through
    /// the columns where steps are at most [`STEP`], a box
    /// where they are higher. At most 32 pixels a side.
    pub fn footings(&self, x: usize, y: usize, side: usize, out: &mut Vec<Footing>) {
        self.new_footings(x, y, side, None, out);
    }

    /// As [`footings`](Self::footings), unless they are the same as when it
    /// gave the print `was`: then `None`, and `out` is empty.
    pub fn new_footings(
        &self,
        x: usize,
        y: usize,
        side: usize,
        was: Option<u64>,
        out: &mut Vec<Footing>,
    ) -> Option<u64> {
        out.clear();
        let (x_end, y0, y1) = (
            (x + side).min(self.w),
            y as i32,
            (y + side).min(self.h) as i32,
        );
        if x >= x_end || y0 >= y1 {
            return was.is_none().then_some(0);
        }
        assert!(side <= 32);
        // Two columns more each side to join to, what the mean reaches, and
        // the steps beside that.
        let first = x.saturating_sub(BESIDE);
        let last = (x_end + BESIDE).min(self.w);
        let reach = REACH as i32;
        let mut runs: Vec<Run> = Vec::with_capacity(2 * (last - first));
        // Where the runs of each column begin.
        let mut starts = vec![0; last - first + 1];
        let top = (y0 - reach).max(0);
        let low = (y1 + UNDER.max(reach)).min(self.h as i32);
        let rows = [y, y1 as usize];
        let hold = self.standing([first, last], rows, top as usize, low as usize);
        for x in first..last {
            self.runs(x, top, low, hold[x - first], &mut runs);
            starts[x - first + 1] = runs.len();
        }
        // All that follows comes from these.
        let print = runs.iter().fold(runs.len() as u64, |print, r| {
            let ends = (r.top as u64) << 32 | r.bottom as u32 as u64;
            let marks = (r.x as u64) << 2 | (r.surface as u64) << 1 | r.loose as u64;
            let print = (print ^ ends).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            (print.rotate_left(29) ^ marks).wrapping_mul(0xd6e8_feb8_6659_fd93)
        });
        if was == Some(print) {
            return None;
        }
        smooth(&mut runs, &starts, x - first..x_end - first);
        // What matter stands right beside, at `top` in column `c`.
        let wall = |c: Option<usize>, top: i32| {
            c.filter(|c| *c < last - first).and_then(|c| {
                (runs[starts[c]..starts[c + 1]].iter()).find(|r| r.top <= top && r.bottom > top)
            })
        };
        // Where `run` stands out under what is beside it. A roof is not cut
        // to the pixel.
        let under = |run: &Run, beside: Option<&Run>| {
            let ends = beside.map_or(run.bottom, |b| b.bottom);
            let ends = if run.bottom - ends > STEP {
                ends
            } else {
                run.bottom
            };
            ends.min(y1 + UNDER) as f32
        };
        let mut fits: Vec<[f32; 2]> = Vec::new();
        let mut add = |piece: Footing| {
            if piece.bottom - piece.top[0].min(piece.top[1]) < 0.01 {
                return;
            }
            // One with an earlier piece on the same straight line.
            let from = out.len().saturating_sub(8);
            for (old, fits) in out[from..].iter_mut().zip(&mut fits[from..]).rev() {
                if old.x1 != piece.x0
                    || old.bottom != piece.bottom
                    || (old.top[1] - piece.top[0]).abs() > 1e-4
                {
                    continue;
                }
                // Which slopes pass near all the tops between its ends.
                let slope = |x: f32, y: f32| (y - old.top[0]) / (x - old.x0);
                let near = [
                    fits[0].max(slope(old.x1, old.top[1] - STRAIGHT)),
                    fits[1].min(slope(old.x1, old.top[1] + STRAIGHT)),
                ];
                let to = slope(piece.x1, piece.top[1]);
                // What is flat stays flat.
                let flat = |f: &Footing| f.top[0] == f.top[1];
                if to < near[0] || to > near[1] || flat(old) != flat(&piece) {
                    continue;
                }
                *fits = near;
                old.x1 = piece.x1;
                old.top[1] = piece.top[1];
                old.joined[1] = piece.joined[1];
                old.past[1] = piece.past[1];
                old.under[1] = piece.under[1];
                return;
            }
            fits.push([f32::MIN, f32::MAX]);
            out.push(piece);
        };
        for c in x - first..x_end - first {
            let left = (first + c) as f32;
            for run in &runs[starts[c]..starts[c + 1]] {
                if run.bottom <= y0 || run.top >= y1 {
                    continue;
                }
                let bottom = run.bottom.min(y1 + UNDER) as f32;
                if !run.surface {
                    // Matter whose surface is far above.
                    let top = y0 - OVER;
                    let beside = [wall(c.checked_sub(1), top), wall(Some(c + 1), top)];
                    add(Footing {
                        x0: left,
                        x1: left + 1.0,
                        top: [(y0 - OVER) as f32; 2],
                        bottom,
                        joined: beside.map(|b| b.is_some()),
                        past: [(y0 - OVER) as f32; 2],
                        under: beside.map(|b| under(run, b)),
                    });
                    continue;
                }
                let own = run.mean;
                // The line crosses a column's edge half way to the next one.
                // What is over the box is a piece of the box above: this one
                // stays a step under the surface.
                let over = |y: f32| {
                    let inside = (y + STEP as f32).min(y0 as f32);
                    y.max(inside.max((y0 - OVER) as f32))
                };
                let [l, r] = [0, 1].map(|way| {
                    let Some(beside) = run.beside[way].map(|i| &runs[i as usize]) else {
                        // Open, or a wall.
                        let c = [c.checked_sub(1), Some(c + 1)][way];
                        let high = wall(c, run.top.max(y0 - OVER));
                        let past = own - if high.is_some() { WALL } else { 0.0 };
                        return (over(own), high.is_some(), past, under(run, high));
                    };
                    let past = beside.beside[way].map_or(beside, |i| &runs[i as usize]);
                    (
                        over((own + beside.mean) / 2.0),
                        true,
                        over((beside.mean + past.mean) / 2.0),
                        under(run, Some(beside)),
                    )
                });
                add(Footing {
                    x0: left,
                    x1: left + 1.0,
                    top: [l.0, r.0],
                    bottom,
                    joined: [l.1, r.1],
                    past: [l.2, r.2],
                    under: [l.3, r.3],
                });
            }
        }
        Some(print)
    }

    /// Whether the pixel falls when nothing is under it: snow, loose soil.
    pub(crate) fn grain(&self, p: usize) -> bool {
        let c = &self.cells[p];
        c.mat == SNOW || c.mat == SOIL && c.life & crate::ground::LOOSE != 0
    }

    /// Whether the pixel holds, and is not snow or soil in the air.
    fn lies(&self, x: usize, y: usize) -> bool {
        let m = self.mat(y * self.w + x);
        if !holds(m) {
            return false;
        }
        !self.grain(y * self.w + x)
            || (y..self.h)
                .map(|y| y * self.w + x)
                .find(|&p| !self.grain(p))
                .is_none_or(|p| !open(self.mat(p)))
    }

    /// Whether the pixel holds, as [`cast`](Self::cast) meets it; outside the
    /// world none does.
    pub fn holds_at(&self, x: i32, y: i32) -> bool {
        let in_it = |v: i32, n: usize| usize::try_from(v).ok().filter(|v| *v < n);
        in_it(x, self.w)
            .zip(in_it(y, self.h))
            .is_some_and(|(x, y)| self.lies(x, y))
    }

    /// The first pixel that holds on the line between two points, in pixels.
    /// A line that starts in matter meets it at once.
    pub fn cast(&self, from: [f32; 2], to: [f32; 2]) -> Option<Hit> {
        let d = [to[0] - from[0], to[1] - from[1]];
        let size = [self.w as f32, self.h as f32];
        if !(d[0].is_finite() && d[1].is_finite() && from[0].is_finite() && from[1].is_finite()) {
            return None;
        }
        // Where the line goes into the world and out of it.
        let (mut t, mut end, mut normal) = (0.0f32, 1.0f32, [0.0f32; 2]);
        for i in 0..2 {
            if d[i] == 0.0 {
                if from[i] < 0.0 || from[i] >= size[i] {
                    return None;
                }
                continue;
            }
            let (a, b) = (-from[i] / d[i], (size[i] - from[i]) / d[i]);
            if a.min(b) > t {
                t = a.min(b);
                normal = [0.0; 2];
                normal[i] = -d[i].signum();
            }
            end = end.min(a.max(b));
        }
        if t > end {
            return None;
        }
        let mut cell = [0i32; 2];
        for i in 0..2 {
            cell[i] = ((from[i] + d[i] * t) as i32).clamp(0, size[i] as i32 - 1);
        }
        if normal == [0.0; 2] {
            // It starts inside: against its own way, as other shapes answer.
            let long = (d[0] * d[0] + d[1] * d[1]).sqrt();
            normal = if long > 0.0 {
                [-d[0] / long, -d[1] / long]
            } else {
                [0.0, -1.0]
            };
        }
        loop {
            if self.lies(cell[0] as usize, cell[1] as usize) {
                return Some(Hit { t, normal });
            }
            // The next edge the line crosses.
            let edge = |i: usize| {
                if d[i] == 0.0 {
                    f32::INFINITY
                } else {
                    ((cell[i] + (d[i] > 0.0) as i32) as f32 - from[i]) / d[i]
                }
            };
            let (tx, ty) = (edge(0), edge(1));
            let i = (ty < tx) as usize;
            t = tx.min(ty).max(t);
            if t > end || t > 1.0 {
                return None;
            }
            cell[i] += if d[i] > 0.0 { 1 } else { -1 };
            if cell[i] < 0 || cell[i] >= size[i] as i32 {
                return None;
            }
            normal = [0.0; 2];
            normal[i] = -d[i].signum();
        }
    }
}
