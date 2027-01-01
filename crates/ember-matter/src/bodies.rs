//! Bodies that hold matter back (ADR-153): snow lies on them, they push it
//! aside, and water goes up round them.
//!
//! A body is drawn into the cells it covers as [`BODY`], a material that is
//! nothing by itself: no rule has to ask twice, and a world without bodies
//! costs what it did. Beside the cells, `cover` counts the bodies on each
//! pixel. A body at rest is drawn once.
//!
//! What a body moves into goes elsewhere, never away: snow under it packs,
//! the rest is thrown to its sides, water goes to the hollow it leaves or to
//! the surface beside it. What finds no room stays where it is, in the body.
//!
//! A pixel that is moved keeps all it is: the layer, the frost and the
//! looseness of soil, how far a drop fell. Loose soil goes aside as heavy
//! snow does; firm soil never does, and a lump of it that lies on a body is
//! lifted in one piece. Nothing here cuts the ground or tells an event.

use crate::footing::pack;
use crate::ground::{LOOSE, thawed};
use crate::mats::*;
use crate::world::{Cell, MELT, World};
use std::collections::BTreeMap;

/// Snow under a body packs up to this, kg/m3; what is over goes aside.
const TAMPED: u16 = 500;
/// How deep in packed snow the sole of a body that slides may be, in pixels.
const GRAZED: usize = 2;
/// Snow heavier than this never gives way to a body on its way.
const HARD: u16 = 650;
/// Snow that is pushed along breaks and heaps up: that takes this much of
/// what it takes to crush it.
const ASIDE_TAKES: f32 = 0.25;
/// Loose soil gives way as snow of this weight does, kg/m3, and weighs this
/// much without its water.
const AS_SNOW: u16 = 350;
const SOIL_WEIGHS: u16 = 1400;
/// The deepest soil on ice or on a body that is looked through, in pixels.
const THROUGH: usize = 8;
/// What wood weighs, kg/m3.
const WOOD_WEIGHS: f32 = 600.0;
/// Slower than this along, a body stands still, m/s.
const CREEPS: f32 = 0.002;
/// The furthest a pixel goes to a body's side; else it goes over it.
const ASIDE: usize = 48;
/// Over how many columns beside a body the water it pushes spreads, and over
/// how many the height of the water is read.
const SPREAD: usize = 64;
const READ: i32 = 12;
/// The highest it looks for a free pixel in one column.
const CLIMB: usize = 64;

/// What is thrown rolls off a column this much higher than the next, at most
/// this many columns far.
const SPIKE: usize = 3;
const ROLLS: usize = 12;

const SWEPT: u8 = 1;
const COVERED: u8 = 2;
/// How far beside what a body sweeps the snow holds nothing up either.
const BESIDE: usize = 2;
/// Not swept: something hard is in the way.
const STOPPED: u8 = 3;
/// Right beside the body.
const FLANK: u8 = 4;

/// The pixels a body covers and those it is about to sweep, in a box.
#[derive(Clone, Default, Debug)]
pub struct Cells {
    x: usize,
    y: usize,
    w: usize,
    px: Vec<u8>,
    /// Of each row, from where to where anything is set.
    rows: Vec<(u32, u32)>,
    /// The box that was asked for, as `bounds`: what of it is outside the
    /// world is missing.
    whole: [i32; 4],
}

/// The part of a box that is in a world of `w` x `h` pixels, without its
/// outermost ones: empty when its sides cross.
fn within([x0, y0, x1, y1]: [i32; 4], w: usize, h: usize) -> [i32; 4] {
    [
        x0.max(1),
        y0.max(1),
        x1.min(w as i32 - 1),
        y1.min(h as i32 - 1),
    ]
}

impl Cells {
    fn mark(&mut self, y: i32, x0: i32, x1: i32, what: u8) {
        let cy = y - self.y as i32;
        let (a, b) = (x0 - self.x as i32, x1 - self.x as i32);
        let (a, b) = (a.max(0), b.min(self.w as i32));
        if cy < 0 || cy >= self.rows.len() as i32 || a >= b {
            return;
        }
        let (cy, a, b) = (cy as usize, a as usize, b as usize);
        for px in &mut self.px[cy * self.w + a..cy * self.w + b] {
            *px = what.max(*px);
        }
        let row = &mut self.rows[cy];
        *row = (row.0.min(a as u32), row.1.max(b as u32));
    }

    /// The body is on row `y` from `x0` to `x1` (not in it). Outside the
    /// box: nothing.
    pub fn cover(&mut self, y: i32, x0: i32, x1: i32) {
        self.mark(y, x0, x1, COVERED);
    }

    /// The body goes through this part of a row in the next step.
    pub fn sweep(&mut self, y: i32, x0: i32, x1: i32) {
        self.mark(y, x0, x1, SWEPT);
    }

    /// Whether the body covers this pixel.
    pub fn has(&self, x: i32, y: i32) -> bool {
        let (cx, cy) = (x - self.x as i32, y - self.y as i32);
        cx >= 0
            && cy >= 0
            && cx < self.w as i32
            && cy < self.rows.len() as i32
            && self.px[cy as usize * self.w + cx as usize] == COVERED
    }

    /// The box they are in: left, top, right, bottom (not in it).
    pub fn bounds(&self) -> [i32; 4] {
        [
            self.x as i32,
            self.y as i32,
            (self.x + self.w) as i32,
            (self.y + self.rows.len()) as i32,
        ]
    }

    /// Whether they are a part of the body only, or nothing of it: the rest
    /// is outside the world.
    pub fn is_cut(&self) -> bool {
        self.rows.is_empty() || self.whole != self.bounds()
    }

    /// None of a body whose box is outside the world.
    pub fn outside(whole: [i32; 4]) -> Cells {
        Cells {
            whole,
            ..Cells::default()
        }
    }

    /// The same cells in a world of `w` x `h` pixels that moved on by `by`,
    /// and whether there is more of the body to see there.
    fn moved(&self, by: [i32; 2], w: usize, h: usize) -> (Cells, bool) {
        let go = |[x0, y0, x1, y1]: [i32; 4]| [x0 - by[0], y0 - by[1], x1 - by[0], y1 - by[1]];
        let (was, whole) = (self.bounds(), go(self.whole));
        let part = within(go(was), w, h);
        let sees = within(whole, w, h);
        let empty = |[x0, y0, x1, y1]: [i32; 4]| x0 >= x1 || y0 >= y1;
        if self.rows.is_empty() || empty(part) {
            return (Cells::outside(whole), !empty(sees));
        }
        let [left, top, right, end] = part;
        // What is gone on the left and above.
        let (dx, dy) = (
            (left + by[0] - was[0]) as usize,
            (top + by[1] - was[1]) as usize,
        );
        let (w, h) = ((right - left) as usize, (end - top) as usize);
        let mut px = Vec::with_capacity(w * h);
        for row in self.px.chunks_exact(self.w).skip(dy).take(h) {
            px.extend_from_slice(&row[dx..dx + w]);
        }
        let column = |i: u32| (i as usize).saturating_sub(dx).min(w) as u32;
        let rows = (self.rows[dy..dy + h].iter())
            .map(|&(a, b)| (column(a), column(b)))
            .map(|(a, b)| if a < b { (a, b) } else { (u32::MAX, 0) })
            .collect();
        let cells = Cells {
            x: left as usize,
            y: top as usize,
            w,
            px,
            rows,
            whole,
        };
        (cells, sees != part)
    }

    /// Forgets what was only swept.
    fn only_covered(&mut self) {
        for (j, row) in self.rows.iter_mut().enumerate() {
            let (a, b) = *row;
            *row = (u32::MAX, 0);
            for i in a..b.max(a) {
                let what = &mut self.px[j * self.w + i as usize];
                if *what == COVERED {
                    *row = (row.0.min(i), i + 1);
                } else {
                    *what = 0;
                }
            }
        }
    }

    /// Every pixel set: column, row, what.
    fn each(&self) -> impl Iterator<Item = (usize, usize, u8)> + '_ {
        self.rows.iter().enumerate().flat_map(move |(j, &(a, b))| {
            (a..b.max(a)).filter_map(move |i| {
                let what = self.px[j * self.w + i as usize];
                (what != 0).then_some((self.x + i as usize, self.y + j, what))
            })
        })
    }

    /// Of each column, the lowest pixel covered: column, row.
    pub fn soles(&self) -> Vec<(i32, i32)> {
        let mut low = vec![-1i32; self.w];
        for (x, y, what) in self.each() {
            if what == COVERED {
                low[x - self.x] = y as i32;
            }
        }
        (low.into_iter().enumerate())
            .filter(|(_, y)| *y >= 0)
            .map(|(i, y)| ((self.x + i) as i32, y))
            .collect()
    }
}

/// How a body moves, in pixels a second.
#[derive(Clone, Copy, Default, Debug)]
pub struct Motion {
    pub speed: [f32; 2],
    /// Radians a second, clockwise on screen, about `centre` (in pixels).
    pub spin: f32,
    pub centre: [f32; 2],
    /// Where it goes on its way, if nothing stops it: this may be past what
    /// `speed` it has left.
    pub goes: [f32; 2],
    /// How hard it presses sideways on what stops it, N for a metre of depth.
    pub press: f32,
    /// kg; 0: nothing stops it, a script moves it.
    pub mass: f32,
    /// Pixels in a metre.
    pub metre: f32,
    /// It stands still for good: what lies on it is ground.
    pub firm: bool,
}

impl Motion {
    /// How thick the body is from the front to the back, in metres, at most
    /// one: a light one is thin wood, and meets that much less snow.
    fn thick(&self, cells: &Cells) -> f32 {
        let n = cells.px.iter().filter(|w| **w == COVERED).count();
        if self.mass <= 0.0 || n == 0 {
            return 1.0;
        }
        (self.mass * self.metre * self.metre / (n as f32 * WOOD_WEIGHS)).min(1.0)
    }

    /// The speed of the body at a pixel, in metres a second.
    fn at(&self, x: usize, y: usize) -> [f32; 2] {
        let (rx, ry) = (
            x as f32 + 0.5 - self.centre[0],
            y as f32 + 0.5 - self.centre[1],
        );
        let metre = self.metre.max(0.001);
        [
            (self.speed[0] - self.spin * ry) / metre,
            (self.speed[1] + self.spin * rx) / metre,
        ]
    }
}

/// The snow a body pushed in one step.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pushed {
    /// kg/m3, summed over its pixels.
    pub mass: f32,
    /// What it takes to crush it, kPa summed over its pixels.
    pub crush: f32,
    /// The part of its mass that a body going along pressed down: it lifts
    /// the body.
    pub under: f32,
    /// Its middle, in pixels.
    pub at: [f32; 2],
}

struct Body {
    at: Cells,
    firm: bool,
    /// The snow on its way that gives way to it.
    soft: Vec<u32>,
    /// Pixels it covers that hold matter too: soil round a root.
    mixed: Vec<u32>,
    /// The world moved, and there may be more of it to see now.
    again: bool,
}

#[derive(Default)]
pub(crate) struct Held {
    /// How many bodies are on each pixel; empty until there is one.
    cover: Vec<u8>,
    /// How many bodies go through the snow on each pixel: it is no ground.
    soft: Vec<u8>,
    bodies: BTreeMap<u64, Body>,
    /// Pixels written by a script while a body was on them.
    strays: Vec<u32>,
    /// What is pushed now is pushed by something that moves: a change to
    /// save. What makes way for a body at rest does so again after a load.
    pushes: bool,
}

impl Held {
    /// A script wrote to this pixel.
    #[inline(always)]
    pub(crate) fn wrote(&mut self, p: usize) {
        if !self.cover.is_empty() && self.cover[p] > 0 {
            self.strays.push(p as u32);
        }
    }
}

/// The speed from which on a body goes through snow of this weight, m/s, and
/// what one pixel of it takes to crush, kPa: 3 for fresh snow, 20 for settled.
fn strength(mass: u16) -> (f32, f32) {
    let r = mass as f32 / 250.0;
    (0.4 + 0.8 * r * r, 20.0 * r * r)
}

/// The water beside a body, to its left and right.
/// What the body pushes aside goes where it stands lowest, and what the body
/// leaves is filled from where it stands highest: the pond stays level.
pub(crate) struct Pool {
    /// Left, top, right, bottom (not in it) of the body.
    round: [i32; 4],
    /// Up to how many columns to each side.
    spread: usize,
    /// Of each column: its highest pixel of water, and how low that stands,
    /// in thousandths of a pixel from the top. Empty until it is asked for.
    tops: Option<Vec<(usize, i32)>>,
}

impl Pool {
    fn round(cells: &Cells) -> Pool {
        Pool::beside(cells.bounds(), SPREAD)
    }
    pub(crate) fn beside(round: [i32; 4], spread: usize) -> Pool {
        Pool {
            round,
            spread,
            tops: None,
        }
    }
}

fn snow(m: u8) -> bool {
    matches!(m, SNOW | PACKED)
}
fn loose_soil(c: &Cell) -> bool {
    c.mat == SOIL && c.life & LOOSE != 0
}
/// Whether a body can push it aside.
fn goes_aside(c: &Cell) -> bool {
    snow(c.mat) || c.mat == ASH || loose_soil(c)
}
/// Whether it is ground that a body may go through.
fn may_yield(c: &Cell) -> bool {
    snow(c.mat) || loose_soil(c) && thawed(c)
}
/// What it weighs, kg/m3.
fn weighs(c: &Cell) -> f32 {
    let dry = if c.mat == SOIL { SOIL_WEIGHS } else { 0 };
    (dry + c.mass) as f32
}

fn size(v: f32) -> f32 {
    if v < 0.0 { -v } else { v }
}

impl World {
    /// A box for [`cover`](Self::cover), cut to the world: from `x0`, `y0`
    /// to `x1`, `y1` (not in it). `None`: it is all outside.
    pub fn cells(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<Cells> {
        let whole = [x0, y0, x1, y1];
        let [x0, y0, x1, y1] = within(whole, self.w, self.h);
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        Some(Cells {
            x: x0 as usize,
            y: y0 as usize,
            w,
            px: vec![0; w * h],
            rows: vec![(u32::MAX, 0); h],
            whole,
        })
    }

    /// The bodies go with the matter when a window moves on by so many
    /// pixels. What of them is outside it now is nowhere, until
    /// [`cover`](Self::cover) draws it again.
    pub(crate) fn move_bodies(&mut self, by: [i32; 2]) {
        if self.held.bodies.is_empty() {
            return;
        }
        let (w, h) = (self.w, self.h);
        let go = |pixels: &mut Vec<u32>| {
            pixels.retain_mut(|p| {
                let x = (*p as usize % w) as i32 - by[0];
                let y = (*p as usize / w) as i32 - by[1];
                *p = y.wrapping_mul(w as i32).wrapping_add(x) as u32;
                x > 0 && y > 0 && x < w as i32 - 1 && y < h as i32 - 1
            });
        };
        let held = &mut self.held;
        held.cover.fill(0);
        held.soft.fill(0);
        go(&mut held.strays);
        for body in held.bodies.values_mut() {
            let more;
            (body.at, more) = body.at.moved(by, w, h);
            body.again |= more;
            go(&mut body.soft);
            go(&mut body.mixed);
            for (x, y, _) in body.at.each() {
                let n = &mut held.cover[y * w + x];
                *n = n.saturating_add(1);
            }
            for &p in &body.soft {
                let n = &mut held.soft[p as usize];
                *n = n.saturating_add(1);
            }
        }
        // No body is drawn on the outermost pixels.
        let sides = (0..h).flat_map(|y| [y * w, y * w + w - 1]);
        for p in (0..w).chain((h - 1) * w..h * w).chain(sides) {
            if self.cells[p].mat == BODY {
                self.cells[p] = self.air();
            }
        }
    }

    /// Whether the body `key` has to be drawn again because the window moved:
    /// some of it that was outside is in it now.
    pub fn again(&self, key: u64) -> bool {
        self.held.bodies.get(&key).is_some_and(|b| b.again)
    }

    /// What is pushed at `p` changes.
    #[inline(always)]
    fn pushed(&mut self, p: usize) {
        if self.held.pushes {
            self.write(p % self.w, p / self.w);
        }
    }

    /// Whether a body goes through the snow at `p`: it does not hold it.
    #[inline(always)]
    pub(crate) fn soft(&self, p: usize) -> bool {
        self.held.soft.get(p).is_some_and(|n| *n > 0)
    }

    /// Whether there are bodies that loose matter gives way to.
    pub(crate) fn gives(&self) -> bool {
        !self.held.bodies.is_empty()
    }

    /// What gives way to a body is this now, and was that.
    fn soften(&mut self, old: &[u32], new: &[u32]) {
        if old == new {
            return;
        }
        for &p in old {
            self.held.soft[p as usize] -= 1;
        }
        for &p in new {
            let n = &mut self.held.soft[p as usize];
            *n = n.saturating_add(1);
        }
        for &p in old.iter().chain(new) {
            self.feel(p as usize % self.w, p as usize / self.w);
        }
    }

    #[inline(always)]
    fn covered(&self, p: usize) -> bool {
        self.held.cover.get(p).is_some_and(|n| *n > 0)
    }

    /// Whether this pixel is of a body that may move.
    #[inline(always)]
    pub(crate) fn carried(&self, p: usize) -> bool {
        self.cells[p].mat == BODY && self.cells[p].life == 0
    }

    /// Whether the soil at `p` lies on a body, a little way down.
    pub(crate) fn on_body(&self, p: usize) -> bool {
        !self.held.cover.is_empty()
            && (1..=THROUGH)
                .map(|n| self.cells.get(p + n * self.w).map_or(STONE, |c| c.mat))
                .find(|&m| m != SOIL)
                == Some(BODY)
    }

    /// Whether the pixel at `p`, over a body or over what gives way to one,
    /// is a load and no ceiling: it goes where the body goes.
    pub(crate) fn rides(&self, p: usize) -> bool {
        snow(self.mat(p))
            || self.mat(p) == ICE
            || self.grain(p)
            || self.of_lump(p)
            || self.piece(p).is_some()
    }

    /// Lifts the lump at `p` off a body that rises into it, by one pixel.
    fn raise(&mut self, p: usize) {
        if self.raise_lump(p) {
            return;
        }
        let Some((mut lump, n)) = self.piece(p) else {
            return;
        };
        let (lump, w) = (&mut lump[..n], self.w);
        lump.sort_unstable();
        let free =
            |q: usize| q >= 2 * w && (self.room(q - w) || lump.binary_search(&(q - w)).is_ok());
        if !lump.iter().all(|&q| free(q)) {
            return;
        }
        // The highest first, so each finds its place empty.
        for &q in lump.iter() {
            self.lay(q, q - w);
        }
    }

    pub(crate) fn air(&self) -> Cell {
        Cell {
            mat: AIR,
            life: 0,
            mass: 0,
            h: self.ambient,
        }
    }

    /// The bodies that hold matter back.
    pub fn bodies(&self) -> usize {
        self.held.bodies.len()
    }

    /// The body `key` is on `cells` now, and moves on by `motion`: what it
    /// was on is free, and what is where it is, or on its way and too weak
    /// to stop it, goes aside. No water is lost.
    pub fn cover(&mut self, key: u64, mut cells: Cells, motion: &Motion) -> Pushed {
        let thick = motion.thick(&cells);
        if motion.mass > 0.0 {
            self.slides(&mut cells, motion);
        }
        self.stop_at_walls(&mut cells, motion, thick);
        if self.held.cover.is_empty() {
            self.held.cover = vec![0; self.w * self.h];
            self.held.soft = vec![0; self.w * self.h];
        }
        self.held.pushes = motion.speed != [0.0; 2] || motion.spin != 0.0;
        if motion.mass > 0.0 {
            self.free_flanks(&mut cells);
        }
        let soft = self.gives_way(&cells);
        cells.only_covered();
        let old = self.held.bodies.remove(&key).map(|b| {
            self.soften(&b.soft, &soft);
            b.at
        });
        if old.is_none() {
            self.soften(&[], &soft);
        }
        for (x, y, _) in cells.each() {
            let n = &mut self.held.cover[y * self.w + x];
            *n = n.saturating_add(1);
        }
        let mut left = Vec::new();
        if let Some(old) = &old {
            self.leave(old, false, &mut left);
        }
        // Pixels under the water's surface that it left: the water it
        // pushes goes there first.
        let level = self.level(&cells);
        let mut hollows: Vec<usize> = Vec::new();
        if let Some([a, b]) = level {
            let top = (a + b) / 2.0;
            hollows.extend(left.iter().filter(|&&p| (p / self.w) as f32 >= top));
        }
        let mut pushed = Pushed::default();
        let mut mixed = Vec::new();
        let mut pool = Pool::round(&cells);
        let up = motion.speed[1] < 0.0;
        let high = cells.rows.len();
        for n in 0..high {
            // What is ahead goes first: from below when it falls.
            let j = if up { n } else { high - 1 - n };
            let (a, b) = cells.rows[j];
            for i in a..b.max(a) {
                if cells.px[j * cells.w + i as usize] == 0 {
                    continue;
                }
                let (x, y) = (cells.x + i as usize, cells.y + j);
                let p = y * self.w + x;
                let c = self.cells[p];
                match c.mat {
                    BODY => continue,
                    WATER => {
                        let mut to = hollows.pop();
                        while to.is_some_and(|q| !self.room(q)) {
                            to = hollows.pop();
                        }
                        match to {
                            Some(q) => self.lay(p, q),
                            None => self.spill(p, &mut pool),
                        }
                    }
                    _ if goes_aside(&c) => {
                        let v = motion.at(x, y);
                        let (_, crush) = strength(self.weakest(p));
                        let across = size(v[0]) > size(v[1]);
                        let was = across.then_some(self.stats.moved);
                        if self.shove(p, v, across) {
                            // Pressing moves no pixel.
                            let kg = weighs(&c);
                            if was == Some(self.stats.moved) {
                                pushed.under += kg;
                            }
                            pushed.mass += kg;
                            pushed.crush += if across { crush * ASIDE_TAKES } else { crush };
                            pushed.at[0] += kg * (x as f32 + 0.5);
                            pushed.at[1] += kg * (y as f32 + 0.5);
                        }
                    }
                    SOIL | STONE => self.raise(p),
                    _ => {}
                }
                if !self.enter(p, motion.firm) {
                    mixed.push(p as u32);
                }
            }
        }
        if pushed.mass > 0.0 {
            pushed.at = [pushed.at[0] / pushed.mass, pushed.at[1] / pushed.mass];
            pushed.mass *= thick;
            pushed.under *= thick;
            pushed.crush *= thick;
        }
        // Water runs into what is still hollow.
        for q in hollows {
            if self.cells[q].mat == AIR {
                self.draw_in(q, &mut pool);
            }
        }
        self.held.bodies.insert(
            key,
            Body {
                at: cells,
                soft,
                mixed,
                firm: motion.firm,
                again: false,
            },
        );
        self.held.pushes = false;
        pushed
    }

    /// The ground a body feels goes through the middle of the steps between
    /// pixels, so its sole is a little in the higher ones. A body that slides
    /// along does not dig: packed snow no deeper than [`GRAZED`] under its
    /// sole stays, unless it is pressed fast enough to give way.
    fn slides(&self, cells: &mut Cells, motion: &Motion) {
        let soles = cells.soles();
        let n = soles.len();
        if n < 4 {
            return;
        }
        // How the sole leans, without its ends.
        let (a, b) = (soles[n / 4], soles[n - 1 - n / 4]);
        let lean = (b.1 - a.1) as f32 / (b.0 - a.0).max(1) as f32;
        let mut low = vec![usize::MAX; cells.w];
        for (x, y, _) in cells.each() {
            low[x - cells.x] = y;
        }
        for (i, y) in low.into_iter().enumerate().filter(|l| l.1 != usize::MAX) {
            let x = cells.x + i;
            let at = |y: usize| self.mat(y * self.w + x);
            // From the lowest pixel it is in up to the surface.
            let deep = (0..=GRAZED.min(y)).take_while(|n| snow(at(y - n))).count();
            if deep == 0 || deep > GRAZED || deep > y || !matches!(at(y - deep), BODY | AIR) {
                continue;
            }
            let (v, mass) = (motion.at(x, y), self.weakest(y * self.w + x));
            if mass < TAMPED || size(v[1] - lean * v[0]) >= strength(mass).0 {
                continue;
            }
            for y in y + 1 - deep..=y {
                let Some(row) = y.checked_sub(cells.y) else {
                    continue;
                };
                let px = &mut cells.px[row * cells.w + i];
                match *px {
                    COVERED => *px = 0,
                    SWEPT => *px = STOPPED,
                    _ => {}
                }
            }
        }
    }

    /// Snow right beside a body does not press on it: else the two sides of
    /// its own print would throw it to and fro.
    fn free_flanks(&self, cells: &mut Cells) {
        let w = cells.w;
        for j in 0..cells.rows.len() {
            let (a, b) = cells.rows[j];
            for i in a as usize..b.max(a) as usize {
                if cells.px[j * w + i] != COVERED {
                    continue;
                }
                for (way, side) in [(-1, i.checked_sub(1)), (1, Some(i + 1))] {
                    let open = side.filter(|s| *s < w && cells.px[j * w + s] != COVERED);
                    if open.is_none() {
                        continue;
                    }
                    for n in 1..=BESIDE as isize {
                        let Some(i) = i.checked_add_signed(way * n).filter(|i| *i < w) else {
                            break;
                        };
                        // Not what carries it from below.
                        let under =
                            (1..=BESIDE).any(|n| j >= n && cells.px[(j - n) * w + i] == COVERED);
                        let p = (cells.y + j) * self.w + cells.x + i;
                        if cells.px[j * w + i] == COVERED || under || self.weakest(p) > HARD {
                            break;
                        }
                        cells.px[j * w + i] = FLANK;
                        cells.rows[j].0 = cells.rows[j].0.min(i as u32);
                        cells.rows[j].1 = cells.rows[j].1.max(i as u32 + 1);
                    }
                }
            }
        }
    }

    /// The snow a body sweeps, and a little to both sides: its edge would
    /// catch on the snow beside it.
    fn gives_way(&self, cells: &Cells) -> Vec<u32> {
        let mut soft = Vec::new();
        for (j, &(a, b)) in cells.rows.iter().enumerate() {
            let row = &cells.px[j * cells.w..(j + 1) * cells.w];
            if a >= b || !row.iter().any(|w| matches!(*w, SWEPT | FLANK)) {
                continue;
            }
            // Not under a sole that something carries.
            let beside = if row.contains(&STOPPED) { 0 } else { BESIDE };
            let from = (cells.x + a as usize).saturating_sub(beside).max(1);
            let to = (cells.x + b as usize + beside).min(self.w - 1);
            let y = cells.y + j;
            for p in y * self.w + from..y * self.w + to {
                let i = (p - y * self.w).saturating_sub(cells.x);
                let near = i.saturating_sub(beside).min(row.len())..(i + beside + 1).min(row.len());
                let gives = match row.get(i) {
                    Some(&(COVERED | STOPPED)) => false,
                    Some(&(SWEPT | FLANK)) => true,
                    _ => near.start < near.end && row[near].contains(&SWEPT),
                };
                if gives && may_yield(&self.cells[p]) {
                    soft.push(p as u32);
                }
            }
        }
        soft
    }

    /// What stops the body on its way also shelters what is behind it: those
    /// pixels are not swept.
    fn stop_at_walls(&self, cells: &mut Cells, motion: &Motion, thick: f32) {
        let (w, h) = (cells.w as isize, cells.rows.len() as isize);
        let [vx, vy] = motion.goes;
        // The rows of snow in front of it, by what they take to crush.
        let mut holds = 0.0;
        // Going along, all that is higher than its sole is in front of it.
        let along = vx.abs() > vy.abs();
        let sole = (cells.each().filter(|c| c.2 == COVERED))
            .last()
            .map_or(0, |c| c.1 as isize - cells.y as isize);
        // One pixel back to where it comes from.
        let (back_x, back_y) = (if vx < 0.0 { 1 } else { -1 }, if vy < 0.0 { 1 } else { -1 });
        for j in 0..h {
            let cy = if vy < 0.0 { h - 1 - j } else { j };
            let (a, b) = cells.rows[cy as usize];
            // An empty row starts at `u32::MAX`: -1 where an isize has 32
            // bits (the web), and the row would seem to hold a pixel.
            if a >= b {
                continue;
            }
            let (a, b) = (a as isize, b as isize);
            for i in 0..b - a {
                let cx = if vx < 0.0 { b - 1 - i } else { a + i };
                let at = cy * w + cx;
                if cells.px[at as usize] != SWEPT {
                    continue;
                }
                let (x, y) = (cells.x + cx as usize, cells.y + cy as usize);
                let p = y * self.w + x;
                let m = self.mat(p);
                if open(m) || matches!(m, WATER | ASH | BODY) {
                    continue;
                }
                let is = |x: isize, y: isize| {
                    if (0..w).contains(&x) && (0..h).contains(&y) {
                        cells.px[(y * w + x) as usize]
                    } else {
                        0
                    }
                };
                // Which side of the body comes here: the nearer one.
                let mut across = along;
                for n in 1..CLIMB as isize / 2 {
                    if is(cx, cy + back_y * n) == COVERED {
                        across = across && is(cx + back_x * n, cy) == COVERED;
                        break;
                    }
                    if is(cx + back_x * n, cy) == COVERED {
                        across = true;
                        break;
                    }
                }
                let snow = may_yield(&self.cells[p]);
                let v = motion.at(x, y);
                let mass = self.weakest(p);
                let (yields, crush) = strength(mass);
                // Fast enough, it clears all that is higher than its sole;
                // what is lower carries it.
                across |= along && size(v[0]) >= yields / 2.0;
                across &= !along || cy <= sole;
                let before = if across {
                    is(cx + back_x, cy)
                } else {
                    is(cx, cy + back_y)
                };
                // Beside it, snow slows what moves and does not prop it up.
                let slow = size(v[!across as usize]) < if across { CREEPS } else { yields };
                if snow && across && slow && mass <= HARD && before == COVERED {
                    holds += thick * crush * ASIDE_TAKES * 1000.0 / motion.metre.max(0.001);
                }
                let gives = mass <= HARD && (!slow || across && holds < motion.press);
                if !(snow && gives) || before == STOPPED {
                    cells.px[at as usize] = STOPPED;
                }
            }
        }
    }

    /// Snow pressed hard is as strong as the snow it lies on: the lightest
    /// under `p`, kg/m3. Loose soil is as some snow, the rest is hard.
    fn weakest(&self, p: usize) -> u16 {
        let c = &self.cells[p];
        if loose_soil(c) {
            return AS_SNOW;
        }
        if holds(c.mat) && !snow(c.mat) {
            return u16::MAX;
        }
        let mut least = c.mass;
        if self.mat(p) == ASH || least < TAMPED / 2 + 50 {
            return least;
        }
        for n in 1..CLIMB / 2 {
            let q = p + n * self.w;
            if q >= self.cells.len() {
                break;
            }
            match self.mat(q) {
                SNOW | PACKED => least = least.min(self.cells[q].mass),
                BODY => {}
                _ => break,
            }
        }
        least
    }

    /// The body `key` holds nothing back any more.
    pub fn uncover(&mut self, key: u64) {
        if let Some(body) = self.held.bodies.remove(&key) {
            self.soften(&body.soft, &[]);
            self.leave(&body.at, true, &mut Vec::new());
        }
        if self.held.bodies.is_empty() {
            self.held.cover = Vec::new();
            self.held.soft = Vec::new();
            self.held.strays.clear();
        }
    }

    /// The pixels the body `key` is on.
    pub fn covers(&self, key: u64) -> Option<&Cells> {
        self.held.bodies.get(&key).map(|b| &b.at)
    }

    /// Once a step: where matter left a pixel that a body is on, the body is
    /// there; water that thawed in one goes out.
    pub fn keep_out(&mut self) {
        if self.held.bodies.is_empty() {
            return;
        }
        let mut strays = std::mem::take(&mut self.held.strays);
        let mut bodies = std::mem::take(&mut self.held.bodies);
        let w = self.w;
        strays.retain(|&p| {
            let (x, y) = (p as usize % w, p as usize / w);
            let on = (bodies.values()).find(|b| b.at.has(x as i32, y as i32));
            on.is_some_and(|b| self.stays_in(p as usize, true, b.firm, &mut Pool::round(&b.at)))
        });
        for body in bodies.values_mut() {
            if body.mixed.is_empty() {
                continue;
            }
            let (firm, mut pool) = (body.firm, Pool::round(&body.at));
            (body.mixed).retain(|&p| self.stays_in(p as usize, false, firm, &mut pool));
        }
        self.held.bodies = bodies;
        // What was pushed while it looked is not a script's.
        self.held.strays = strays;
    }

    /// Whether `p` still holds matter that a body is on.
    fn stays_in(&mut self, p: usize, thrown: bool, firm: bool, pool: &mut Pool) -> bool {
        if !self.covered(p) {
            return false;
        }
        match self.mat(p) {
            BODY => return false,
            WATER => self.spill(p, pool),
            _ if thrown && goes_aside(&self.cells[p]) => {
                self.shove(p, [0.0; 2], false);
            }
            _ => {}
        }
        !self.enter(p, firm)
    }

    /// The body is at `p`, if it is open. Steam it meets is gone.
    fn enter(&mut self, p: usize, firm: bool) -> bool {
        let c = self.cells[p];
        if !open(c.mat) {
            return c.mat == BODY;
        }
        if c.mat == STEAM {
            self.steam_out += c.mass as u64;
        }
        self.cells[p] = Cell {
            mat: BODY,
            life: firm as u8,
            ..self.air()
        };
        self.relight(p + self.w);
        true
    }

    /// The matter at `p` has another edge to the light.
    fn relight(&mut self, p: usize) {
        if self.mat(p) > FIRE && self.mat(p) != BODY {
            let (x, y) = (p % self.w, p / self.w);
            let block = (y / crate::BLOCK) * self.bw + x / crate::BLOCK;
            self.paint[block].add(x, y, x, y);
        }
    }

    /// A body goes from `cells`; `left`: the pixels that are open now.
    fn leave(&mut self, cells: &Cells, all: bool, left: &mut Vec<usize>) {
        for (x, y, _) in cells.each() {
            let p = y * self.w + x;
            self.held.cover[p] -= 1;
            if self.held.cover[p] == 0 && self.mat(p) == BODY {
                self.free(p);
                if !all {
                    left.push(p);
                }
            }
        }
    }

    /// A body left `p`: what lay on it falls.
    fn free(&mut self, p: usize) {
        self.cells[p] = self.air();
        let (x, y, w) = (p % self.w, p / self.w, self.w);
        let near = [p - w - 1, p - w, p - w + 1, p - 1, p + 1, p + w];
        let mut loose = false;
        for q in near {
            let m = self.mat(q);
            loose |= m >= ASH || (SMOKE..=STONE).contains(&m);
        }
        if loose {
            self.mark(x, y);
            let slides = |q: &usize| matches!(self.mat(*q), SNOW | ASH) || self.grain(*q);
            if near[..5].iter().any(slides) {
                self.wake_slope(x, y);
            }
        }
        self.relight(p + w);
    }

    /// Moves the matter at `p` to the open pixel `q`.
    fn lay(&mut self, p: usize, q: usize) {
        let gas = self.cells[q];
        if gas.mat == STEAM {
            self.steam_out += gas.mass as u64;
        }
        self.cells[q] = self.cells[p];
        self.cells[p] = self.air();
        self.pushed(p);
        self.pushed(q);
        self.touched(p % self.w, p / self.w);
        self.touched(q % self.w, q / self.w);
        self.stats.moved += 1;
    }

    #[inline(always)]
    pub(crate) fn room(&self, p: usize) -> bool {
        open(self.mat(p)) && !self.covered(p)
    }

    /// Snow, ash or loose soil at `p` makes way for a body that goes at `v` (m/s).
    fn shove(&mut self, p: usize, v: [f32; 2], across: bool) -> bool {
        // The way out is up when it is nearer the top of the body.
        let rises = !across && self.nearer_top(p);
        if snow(self.mat(p)) && !rises && (!across || self.dice(128)) && self.tamp(p) {
            return true;
        }
        if rises && self.lift(p) {
            return true;
        }
        self.throw(p, v, across) || self.lift(p) || self.anywhere(p)
    }

    fn nearer_top(&self, p: usize) -> bool {
        for n in 1..CLIMB * 4 {
            if p < n * self.w || !self.covered(p - n * self.w) {
                return true;
            }
            if !self.covered(p + n * self.w) {
                return false;
            }
        }
        false
    }

    /// Presses the snow at `p` into the snow under the body.
    fn tamp(&mut self, p: usize) -> bool {
        let c = self.cells[p];
        for n in 1..=CLIMB {
            let q = p + n * self.w;
            if q >= (self.h - 1) * self.w {
                return false;
            }
            if self.covered(q) {
                continue;
            }
            let under = self.cells[q];
            match under.mat {
                SNOW | PACKED if c.mass + under.mass <= TAMPED => {
                    self.cells[q] = pack(c, under);
                    self.cells[p] = self.air();
                    self.pushed(p);
                    self.pushed(q);
                    self.touched(p % self.w, p / self.w);
                    self.touched(q % self.w, q / self.w);
                    return true;
                }
                SNOW | PACKED => {}
                m if open(m) => {
                    self.lay(p, q);
                    return true;
                }
                _ => return false,
            }
        }
        false
    }

    /// Straight up, over what lies there and over the body.
    fn lift(&mut self, p: usize) -> bool {
        self.climb(p, 0)
    }

    /// Lays the matter at `p` on the first room from `p` on up in a column
    /// beside or over it, `from` pixels away, and a little higher.
    fn climb(&mut self, p: usize, higher: usize) -> bool {
        self.climb_from(p, p, higher)
    }

    fn climb_from(&mut self, p: usize, start: usize, higher: usize) -> bool {
        let mut q = start;
        for _ in 0..CLIMB {
            if q < 2 * self.w {
                return false;
            }
            if self.room(q) {
                for _ in 0..higher {
                    if q < 3 * self.w || !self.room(q - self.w) {
                        break;
                    }
                    q -= self.w;
                }
                // What is thrown is loose again.
                if self.mat(p) == PACKED {
                    self.cells[p].mat = SNOW;
                }
                self.lay(p, q);
                return true;
            }
            q -= self.w;
        }
        false
    }

    /// How far the body at `p` goes on to one side; `None`: too far.
    fn edge(&self, p: usize, way: isize) -> Option<usize> {
        let x = (p % self.w) as isize;
        for n in 1..=ASIDE {
            let to = x + way * n as isize;
            if to < 1 || to > self.w as isize - 2 {
                return None;
            }
            if !self.covered(p.wrapping_add_signed(way * n as isize)) {
                return Some(n);
            }
        }
        None
    }

    /// To the side of the body: the one it goes to, or the nearer one; the
    /// faster it goes, the further and higher.
    fn throw(&mut self, p: usize, v: [f32; 2], across: bool) -> bool {
        let fast = size(v[0]).max(size(v[1]));
        let first = if across {
            if v[0] < 0.0 { -1 } else { 1 }
        } else {
            match (self.edge(p, -1), self.edge(p, 1)) {
                (Some(a), Some(b)) if a == b => [-1, 1][(self.rand() >> 9) as usize & 1],
                (Some(a), Some(b)) => {
                    if a < b {
                        -1
                    } else {
                        1
                    }
                }
                (None, _) => 1,
                _ => -1,
            }
        };
        let (far, high) = ((fast * 1.5).min(10.0) as u32, (fast * 3.0).min(20.0) as u32);
        for way in [first, -first] {
            let Some(n) = self.edge(p, way) else {
                continue;
            };
            let more = ((self.rand() >> 9) % (far + 1)) as usize;
            let higher = ((self.rand() >> 9) % (high + 1)) as usize;
            for n in [n + more, n, n + 1, n + 2] {
                let x = (p % self.w) as isize + way * n as isize;
                if x < 1 || x > self.w as isize - 2 {
                    continue;
                }
                let start = self.rolls(p.wrapping_add_signed(way * n as isize), way);
                if self.climb_from(p, start, higher) {
                    return true;
                }
            }
        }
        false
    }

    /// How many pixels over `p` the first room is.
    fn room_over(&self, p: usize) -> usize {
        let over = (0..CLIMB).take_while(|n| p >= (n + 2) * self.w);
        over.take_while(|n| !self.room(p - n * self.w)).count()
    }

    /// Where what is thrown on the column of `p` comes to: it rolls off a
    /// column much higher than the next, else they make a thin spike.
    fn rolls(&self, p: usize, way: isize) -> usize {
        let (mut p, mut high) = (p, self.room_over(p));
        for _ in 0..ROLLS {
            let next = p.wrapping_add_signed(way);
            if high <= SPIKE || !(1..self.w - 1).contains(&(next % self.w)) {
                break;
            }
            let lower = self.room_over(next);
            if lower + SPIKE > high {
                break;
            }
            (p, high) = (next, lower);
        }
        p
    }

    /// The nearest room there is.
    fn anywhere(&mut self, p: usize) -> bool {
        let (x, y) = ((p % self.w) as i32, (p / self.w) as i32);
        let (w, h) = (self.w as i32, self.h as i32);
        for r in 1..w.max(h) {
            for d in -r..=r {
                for (qx, qy) in [
                    (x + d, y - r),
                    (x - r, y + d),
                    (x + r, y + d),
                    (x + d, y + r),
                ] {
                    if qx < 1 || qy < 1 || qx > w - 2 || qy > h - 2 {
                        continue;
                    }
                    let q = (qy * w + qx) as usize;
                    if self.room(q) {
                        self.lay(p, q);
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The top of the water that stands in the column of `p`, from `p` up.
    /// Ice on it is water too: it floats.
    fn water_top(&self, p: usize) -> Option<usize> {
        if self.mat(p) != WATER || self.covered(p) {
            return None;
        }
        let mut q = p;
        while q > 2 * self.w
            && matches!(self.mat(q - self.w), WATER | ICE)
            && !self.covered(q - self.w)
        {
            q -= self.w;
        }
        Some(q)
    }

    /// The top of the water in a column beside a body, looked for from a
    /// little under the body up.
    fn top_beside(&self, x: i32, round: [i32; 4]) -> Option<usize> {
        let [_, y0, _, y1] = round;
        (y0..(y1 + 2).min(self.h as i32 - 1))
            .rev()
            .find_map(|y| self.water_top(y as usize * self.w + x as usize))
    }

    /// How low the water at `top` stands, in thousandths of a pixel.
    fn stands(&self, top: usize) -> i32 {
        let c = self.cells[top];
        let gap = if c.mat == WATER {
            1000 - c.mass as i32
        } else {
            0
        };
        (top / self.w) as i32 * 1000 + gap
    }

    fn tops(&self, round: [i32; 4], spread: usize) -> Vec<(usize, i32)> {
        let mut tops = Vec::new();
        for way in [-1, 1] {
            let mut wet = false;
            for i in 0..spread as i32 {
                let x = if way < 0 {
                    round[0] - 1 - i
                } else {
                    round[2] + i
                };
                if x < self.live.x0.max(1) as i32 || x > self.live.x1.min(self.w as u16 - 2) as i32
                {
                    break;
                }
                match self.top_beside(x, round) {
                    Some(top) => {
                        wet = true;
                        tops.push((top, self.stands(top)));
                    }
                    // The bank.
                    None if wet => break,
                    None => {}
                }
            }
        }
        tops
    }

    /// The water at `p` goes to the surface beside the body.
    pub(crate) fn spill(&mut self, p: usize, pool: &mut Pool) {
        let mut tops = (pool.tops.take()).unwrap_or_else(|| self.tops(pool.round, pool.spread));
        for _ in 0..SPREAD {
            let lowest =
                (tops.iter().enumerate()).max_by(|a, b| a.1.1.cmp(&b.1.1).then(b.0.cmp(&a.0)));
            let Some((i, &(top, _))) = lowest else {
                break;
            };
            if self.mat(top) == WATER && self.cells[top].mass < 1000 {
                let n = (1000 - self.cells[top].mass).min(self.cells[p].mass);
                self.pour(p, top, n);
                self.pushed(p);
                self.pushed(top);
                self.touched(p % self.w, p / self.w);
                self.touched(top % self.w, top / self.w);
                tops[i].1 = self.stands(top);
            } else if self.room(top - self.w) {
                self.lay(p, top - self.w);
                tops[i] = (top - self.w, self.stands(top - self.w));
            } else {
                // Something lies on it.
                tops.swap_remove(i);
            }
            if self.mat(p) != WATER {
                break;
            }
        }
        pool.tops = Some(tops);
        if self.mat(p) == WATER && !self.lift(p) {
            self.anywhere(p);
        }
    }

    /// Water from the surface beside comes to the hollow at `q`.
    pub(crate) fn draw_in(&mut self, q: usize, pool: &mut Pool) {
        let mut tops = (pool.tops.take()).unwrap_or_else(|| self.tops(pool.round, pool.spread));
        loop {
            let highest = (tops.iter().enumerate()).min_by_key(|t| (t.1.1, t.0));
            let Some((i, &(top, _))) = highest.filter(|t| t.1.0 / self.w < q / self.w) else {
                break;
            };
            if self.mat(top) != WATER || self.mat(top + self.w) != WATER {
                tops.swap_remove(i);
                continue;
            }
            self.lay(top, q);
            tops[i] = (top + self.w, self.stands(top + self.w));
            break;
        }
        pool.tops = Some(tops);
    }

    /// Where the water stands left and right of the body, in pixels from the
    /// top; `None`: no water touches its sides.
    pub fn level(&self, cells: &Cells) -> Option<[f32; 2]> {
        let [x0, y0, x1, y1] = cells.bounds();
        let side = |way: i32| {
            let (mut sum, mut n) = (0.0, 0);
            for i in 0..READ {
                let x = if way < 0 { x0 - 1 - i } else { x1 + i };
                if x < 1 || x > self.w as i32 - 2 {
                    break;
                }
                let found = self.top_beside(x, [x0, y0, x1, y1]);
                if let Some(top) = found {
                    let c = self.cells[top];
                    let full = if c.mat == WATER {
                        c.mass as f32 / 1000.0
                    } else {
                        1.0
                    };
                    sum += (top / self.w) as f32 + 1.0 - full;
                    n += 1;
                }
            }
            (n > 0).then_some(sum / n as f32)
        };
        match (side(-1), side(1)) {
            (None, None) => None,
            (a, b) => Some([a.or(b)?, b.or(a)?]),
        }
    }

    // ---- ice ------------------------------------------------------------

    /// How thick the ice over water is under a sole at `x`, `y`: 0, no ice,
    /// `None`, firm ground.
    fn ice_under(&self, x: i32, y: i32) -> Option<i32> {
        if x < 1 || x > self.w as i32 - 2 {
            return Some(0);
        }
        let at = |y: i32| self.mat(y as usize * self.w + x as usize);
        let end = self.h as i32 - 1;
        let mut y = y.max(1);
        // Under the sole, and through the snow and the soil on the ice.
        let (mut gap, mut soil) = (0, 0);
        while y < end && at(y) != ICE {
            let m = at(y);
            if open(m) || m == BODY {
                gap += 1;
            } else if m == SOIL && soil < THROUGH {
                soil += 1;
            } else if m != SNOW && m != PACKED {
                return if m == WATER { Some(0) } else { None };
            }
            if gap > 2 {
                return Some(0);
            }
            y += 1;
        }
        let top = y;
        while y < end && at(y) == ICE {
            y += 1;
        }
        (y < end && (at(y) == WATER || open(at(y)))).then_some(y - top)
    }

    /// The ice that carries a body with these soles (column, row under it):
    /// its thickness in pixels, over how many columns, and the share of the
    /// weight on it. `None`: it stands on no ice.
    pub fn ice_load(&self, soles: &[(i32, i32)]) -> Option<(f32, u32, f32)> {
        let (mut thick, mut ice, mut firm) = (0, 0, 0);
        for &(x, y) in soles {
            match self.ice_under(x, y) {
                None => firm += 1,
                Some(0) => {}
                Some(n) => {
                    thick += n;
                    ice += 1;
                }
            }
        }
        (ice > 0).then(|| {
            let share = ice as f32 / (ice + firm) as f32;
            (thick as f32 / ice as f32, ice, share)
        })
    }

    /// Breaks the ice under these soles and a little round them: a quarter
    /// lies as shards beside the hole, the rest is ice-cold water that
    /// freezes again sooner than a pond does. The pixels broken.
    pub fn break_ice(&mut self, soles: &[(i32, i32)]) -> u32 {
        const ROUND: i32 = 2;
        let mut deep: BTreeMap<i32, i32> = BTreeMap::new();
        for &(x, y) in soles {
            if self.ice_under(x, y).is_some_and(|n| n > 0) {
                for x in x - ROUND..=x + ROUND {
                    let row = deep.entry(x).or_insert(y);
                    *row = (*row).min(y);
                }
            }
        }
        let mut broken = Vec::new();
        for (&x, &y) in &deep {
            if self.ice_under(x, y).is_none_or(|n| n == 0) {
                continue;
            }
            let mut p = y.max(1) as usize * self.w + x as usize;
            while self.mat(p) != ICE {
                p += self.w;
            }
            while self.mat(p) == ICE {
                broken.push(p);
                p += self.w;
            }
        }
        let (Some(&x0), Some(&x1)) = (deep.keys().next(), deep.keys().next_back()) else {
            return 0;
        };
        self.held.pushes = true;
        for &p in &broken {
            self.pushed(p);
            let x = (p % self.w) as i32;
            if self.dice(64) {
                let more = ((self.rand() >> 9) % 5) as i32;
                let to = if x - x0 < x1 - x {
                    x0 - 1 - more
                } else {
                    x1 + 1 + more
                };
                if to > 0 && to < self.w as i32 - 1 {
                    let start = p.wrapping_add_signed((to - x) as isize);
                    if !matches!(self.mat(start), WATER) && self.climb_from(p, start, 0) {
                        // Water takes its place from below.
                        continue;
                    }
                }
            }
            let c = &mut self.cells[p];
            c.mat = WATER;
            c.life = 0;
            c.h = MELT * 0.15;
            self.touched(p % self.w, p / self.w);
        }
        self.held.pushes = false;
        broken.len() as u32
    }
}
