//! What holds a body up: the ground under feet, and the prints they leave.
//!
//! Soil, stone, wood, char, embers, ice and snow that lies hold. Air, gases,
//! flames, water, ash and falling snow do not. A foot sinks into loose snow
//! as deep as its print will be, so pressing the snow under a body never
//! moves the body ([`World::print_depth`]).

use crate::mats::*;
use crate::world::{Cell, Rect, World};

/// The highest step between two columns that is still one surface, in pixels:
/// 12 cm. Anything higher is a wall.
pub const STEP: i32 = 3;
/// The surface a body feels is the mean of this many columns each side, so
/// steps of a pixel are a gentle slope.
const SMOOTH: usize = 3;
/// A hole lower than this is filled: no body fits in.
const HOLE: i32 = 3;
/// How far a piece goes on under its box while matter does, so the shortest
/// way out of it is up.
const UNDER: i32 = 16;
/// The most pixels a foot sinks into fresh snow.
const DEEPEST: usize = 3;
/// Snow lighter than this is fresh, kg/m3.
pub(crate) const FRESH: u16 = 175;
/// Snow is pressed up to this, kg/m3.
const PRESSED: u16 = 700;

/// How far beside a box, and over and under it, its ground depends on.
const BESIDE: usize = SMOOTH + 1;
const REACH: usize = STEP as usize * (SMOOTH + 1) + HOLE as usize + 2 * DEEPEST;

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
    top: i32,
    bottom: i32,
    /// `top` is a surface; else matter goes on above what was read.
    surface: bool,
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

    /// What of column `x` holds between rows `y0` and `y1`, top to bottom.
    fn runs(&self, x: usize, y0: i32, y1: i32, out: &mut Vec<Run>) {
        out.clear();
        let at = |y: i32| self.mat(y as usize * self.w + x);
        let solid = |y: i32| holds(at(y)) && !self.soft(y as usize * self.w + x);
        let (y0, y1) = (y0.max(0), y1.min(self.h as i32));
        let mut y = y0;
        while y < y1 {
            if !solid(y) {
                y += 1;
                continue;
            }
            let top = y;
            while y < y1 && solid(y) {
                y += 1;
            }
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
            match out.last_mut() {
                Some(up) if top - up.bottom < HOLE => up.bottom = bottom,
                _ => out.push(Run {
                    top,
                    bottom,
                    surface: top > y0 || y0 == 0,
                }),
            }
        }
        for r in out.iter_mut().filter(|r| r.surface) {
            let sinks = self.print_depth(x, r.top as usize) as i32;
            r.top = (r.top + sinks).min(r.bottom);
        }
    }

    /// The ground in the box of `side` pixels at `x`, `y`: a slope through
    /// the columns where steps are at most [`STEP`], a box
    /// where they are higher.
    pub fn footings(&self, x: usize, y: usize, side: usize, out: &mut Vec<Footing>) {
        out.clear();
        let (x_end, y0, y1) = (
            (x + side).min(self.w),
            y as i32,
            (y + side).min(self.h) as i32,
        );
        if x >= x_end || y0 >= y1 {
            return;
        }
        // One column more each side to join to, and what the mean reaches.
        let first = x.saturating_sub(BESIDE);
        let last = (x_end + BESIDE).min(self.w);
        let reach = REACH as i32;
        let columns: Vec<Vec<Run>> = (first..last)
            .map(|x| {
                let mut runs = Vec::new();
                self.runs(x, y0 - reach, y1 + UNDER.max(reach), &mut runs);
                runs
            })
            .collect();
        // The surface that goes on at `top` in the column `way` of `c`.
        let next = |c: usize, top: i32, way: isize| -> Option<(usize, i32)> {
            let c = c.checked_add_signed(way)?;
            columns
                .get(c)?
                .iter()
                .filter(|r| r.surface && (r.top - top).abs() <= STEP)
                .min_by_key(|r| (r.top - top).abs())
                .map(|r| (c, r.top))
        };
        let mean = |c: usize, top: i32| -> f32 {
            // As many columns each side, or an end would lean.
            let (mut sum, mut n) = (top, 1);
            let (mut left, mut right) = ((c, top), (c, top));
            for _ in 0..SMOOTH {
                let (Some(l), Some(r)) = (next(left.0, left.1, -1), next(right.0, right.1, 1))
                else {
                    break;
                };
                (left, right) = (l, r);
                sum += l.1 + r.1;
                n += 2;
            }
            sum as f32 / n as f32
        };
        // Whether matter stands right beside, at `top` in column `c`.
        let wall = |c: Option<usize>, top: i32| {
            c.and_then(|c| columns.get(c))
                .is_some_and(|runs| runs.iter().any(|r| r.top <= top && r.bottom > top))
        };
        let mut add = |piece: Footing| {
            if piece.bottom - piece.top[0].min(piece.top[1]) < 0.01 {
                return;
            }
            // One with an earlier piece on the same straight line.
            let slope = |p: &Footing| (p.top[1] - p.top[0]) / (p.x1 - p.x0);
            for old in out.iter_mut().rev().take(8) {
                if old.x1 == piece.x0
                    && old.bottom == piece.bottom
                    && (old.top[1] - piece.top[0]).abs() < 1e-4
                    && (slope(old) - slope(&piece)).abs() < 1e-4
                {
                    old.x1 = piece.x1;
                    old.top[1] = piece.top[1];
                    old.joined[1] = piece.joined[1];
                    return;
                }
            }
            out.push(piece);
        };
        for (c, runs) in columns
            .iter()
            .enumerate()
            .take(x_end - first)
            .skip(x - first)
        {
            let left = (first + c) as f32;
            for run in runs {
                if run.bottom <= y0 || run.top >= y1 {
                    continue;
                }
                let bottom = run.bottom.min(y1 + UNDER) as f32;
                if !run.surface || run.top < y0 {
                    // Matter whose surface is in a box above.
                    add(Footing {
                        x0: left,
                        x1: left + 1.0,
                        top: [y0 as f32; 2],
                        bottom,
                        joined: [wall(c.checked_sub(1), y0), wall(Some(c + 1), y0)],
                    });
                    continue;
                }
                let own = mean(c, run.top);
                // The line crosses a column's edge half way to the next one.
                let [l, r] = [-1, 1].map(|way| {
                    let side = next(c, run.top, way);
                    let edge = side.map_or(own, |(c, top)| (own + mean(c, top)) / 2.0);
                    let past = c.checked_add_signed(way);
                    (edge, side.is_some() || wall(past, run.top))
                });
                add(Footing {
                    x0: left,
                    x1: left + 1.0,
                    top: [l.0, r.0],
                    bottom,
                    joined: [l.1, r.1],
                });
            }
        }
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
