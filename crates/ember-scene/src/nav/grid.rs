//! A map of square cells, and the cheapest way through them (ADR-165).
//!
//! Lengths and costs are whole numbers and equal ways go by the cell's
//! number, so every machine finds the same way. Places are in cells: `1.5`
//! is the middle of the second one.

use super::{Blocker, SKIN, around};
use crate::library::nav::Diagonals;
use ember_core::Aabb;
use glam::{DVec2, Vec2};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The most cells a map may have.
pub(crate) const MAX_CELLS: usize = 1 << 20;
/// The cost of plain ground, as kept.
pub(crate) const PLAIN: u32 = 256;
/// A step to a side and a slanted one.
const STRAIGHT: u64 = 1024;
const SLANTED: u64 = 1448;

/// A shape is near enough to block the cell.
const BLOCKED: u8 = 1;
/// The cell is worked out again, and was blocked before.
const STALE: u8 = 2;
const WAS: u8 = 4;

/// The neighbours, the straight ones first.
const AROUND: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];

/// No cell: a map has fewer.
const NO_STEP: u32 = u32::MAX;

/// What a search knows of a cell.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    /// The search that saw it.
    search: u32,
    /// Which way it was entered, in [`AROUND`]; `8` for the start.
    way: u8,
    cost: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Grid {
    /// Where the first cell begins, in the world, and a cell's side.
    origin: DVec2,
    cell: f64,
    columns: usize,
    rows: usize,
    diagonals: Diagonals,
    state: Vec<u8>,
    /// By cell: [`PLAIN`] is 1, and 0 blocks.
    cost: Vec<u32>,
    /// Which cells hang together: a number for each part, 0 for closed
    /// cells. Made again when asked, if `changed`.
    parts: Vec<u32>,
    changed: bool,
    /// The least cost of an open cell, and whether all have the same.
    cheapest: u32,
    even: bool,
    seen: Vec<Seen>,
    search: u32,
    heap: BinaryHeap<Reverse<(u64, u64, u32)>>,
    /// Cells looked at since this was last taken.
    work: usize,
    /// The ends of a search that stopped on the way, and is in `seen` and
    /// `heap`.
    halfway: Option<(usize, usize)>,
}

/// What a search that may stop on the way came to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Way {
    Found(Vec<Vec2>),
    Nowhere,
    /// It looked at as many cells as it may: asked the same again, it goes
    /// on.
    NotYet,
}

impl Grid {
    /// A map without shapes.
    pub fn new(origin: Vec2, cell: f32, [columns, rows]: [usize; 2], diagonals: Diagonals) -> Self {
        let cells = columns * rows;
        Self {
            origin: origin.as_dvec2(),
            cell: f64::from(cell),
            columns,
            rows,
            diagonals,
            state: vec![0; cells],
            cost: vec![PLAIN; cells],
            parts: Vec::new(),
            changed: true,
            cheapest: PLAIN,
            even: true,
            seen: Vec::new(),
            search: 0,
            heap: BinaryHeap::new(),
            work: 0,
            halfway: None,
        }
    }

    /// Whether the last search stopped on the way, and the map is as it was.
    pub fn is_halfway(&self) -> bool {
        self.halfway.is_some() && !self.changed
    }

    /// How many cells were looked at since it was last asked.
    pub fn take_work(&mut self) -> usize {
        std::mem::take(&mut self.work)
    }

    fn inside(&self, x: i64, y: i64) -> Option<usize> {
        let in_it = |v: i64, n: usize| usize::try_from(v).ok().filter(|v| *v < n);
        Some(in_it(y, self.rows)? * self.columns + in_it(x, self.columns)?)
    }

    fn is_open(&self, i: usize) -> bool {
        self.state[i] & BLOCKED == 0 && self.cost[i] > 0
    }

    fn open_at(&self, x: i64, y: i64) -> Option<usize> {
        self.inside(x, y).filter(|i| self.is_open(*i))
    }

    fn open_under(&self, p: DVec2) -> Option<usize> {
        self.open_at(p.x.floor() as i64, p.y.floor() as i64)
    }

    fn to_cells(&self, p: Vec2) -> Option<DVec2> {
        let p = (p.as_dvec2() - self.origin) / self.cell;
        p.is_finite().then_some(p)
    }

    fn to_world(&self, p: DVec2) -> Vec2 {
        (self.origin + p * self.cell).as_vec2()
    }

    fn middle(&self, i: usize) -> DVec2 {
        DVec2::new((i % self.columns) as f64, (i / self.columns) as f64) + 0.5
    }

    /// The cells whose middle is in `b` (the world): columns, rows.
    fn middles_in(&self, b: Aabb) -> [std::ops::Range<usize>; 2] {
        let span = |low: f32, high: f32, from: f64, n: usize| {
            // `as` keeps what is out of range at the ends, and NaN at 0.
            let at = |v: f32| ((f64::from(v) - from) / self.cell - 0.5).ceil();
            let to = at(high).min(n as f64) as usize;
            (at(low) as usize).min(to)..to
        };
        [
            span(b.min.x, b.max.x, self.origin.x, self.columns),
            span(b.min.y, b.max.y, self.origin.y, self.rows),
        ]
    }

    // --- What blocks ---

    /// Works out again the cells within `radius` of the boxes of `dirty`,
    /// from all the `blockers`. Whether any changed.
    pub fn block(&mut self, blockers: &[Blocker], dirty: &[Aabb], radius: f32) -> bool {
        let reach = f64::from(radius) - SKIN;
        // A cell more, whatever the last bits of a far place are.
        let wide = radius + self.cell as f32;
        let Some(all) = dirty.iter().copied().reduce(around) else {
            return false;
        };
        for b in dirty {
            let [columns, rows] = self.middles_in(super::grown(*b, wide));
            for y in rows {
                for s in &mut self.state[y * self.columns..][columns.clone()] {
                    if *s & STALE == 0 {
                        *s = STALE | if *s & BLOCKED != 0 { WAS } else { 0 };
                    }
                }
            }
        }
        for b in blockers {
            let bounds = super::grown(b.bounds(), wide);
            if !bounds.overlaps(&super::grown(all, wide)) {
                continue;
            }
            let [columns, rows] = self.middles_in(bounds);
            let (low, high) = (b.bounds().min.as_dvec2(), b.bounds().max.as_dvec2());
            // Most are upright boxes.
            let upright = b.radius == 0.0 && {
                let [p, q, r, s] = b.corners;
                p.y == q.y && q.x == r.x && r.y == s.y && s.x == p.x
            };
            for y in rows {
                for x in columns.clone() {
                    let i = y * self.columns + x;
                    if self.state[i] & (STALE | BLOCKED) != STALE {
                        continue;
                    }
                    let p = self.origin + self.middle(i) * self.cell;
                    let far = if upright {
                        let out = (low - p).max(p - high);
                        if out.max_element() <= 0.0 {
                            out.max_element()
                        } else {
                            out.max(DVec2::ZERO).length()
                        }
                    } else {
                        b.distance(p)
                    };
                    if far < reach {
                        self.state[i] |= BLOCKED;
                    }
                }
            }
        }
        let mut changed = false;
        let [columns, rows] = self.middles_in(super::grown(all, wide));
        for y in rows {
            for s in &mut self.state[y * self.columns..][columns.clone()] {
                changed |= *s & STALE != 0 && (*s & WAS != 0) != (*s & BLOCKED != 0);
                *s &= BLOCKED;
            }
        }
        self.changed |= changed;
        changed
    }

    // --- For a tool ---

    /// How many columns and rows there are.
    pub fn cells_wide(&self) -> [usize; 2] {
        [self.columns, self.rows]
    }

    /// Whether the cell at this column and row costs too much to walk.
    pub fn costs_too_much(&self, x: usize, y: usize) -> bool {
        self.cost[y * self.columns + x] == 0
    }

    /// The open cells within `seen` as boxes in the world, those beside and
    /// below each other in one. Boxes smaller than `least` are left out or
    /// drawn together, by the cell in their corner.
    pub fn free_places(&self, seen: Aabb, least: f32, take: &mut dyn FnMut([Vec2; 4])) {
        let [columns, rows] = self.middles_in(super::grown(seen, self.cell as f32));
        let by = ((f64::from(least) / self.cell).ceil() as usize).max(1);
        // From one place on, so that they stay as the view moves.
        let (left, top) = (columns.start / by * by, rows.start / by * by);
        // The runs of the row above: from, to, and where they began.
        let mut above: Vec<[usize; 3]> = Vec::new();
        let mut done = |[a, b, from]: [usize; 3], to: usize| {
            let world = |x: usize, y: usize| {
                let cell = DVec2::new(x.min(self.columns) as f64, y.min(self.rows) as f64);
                self.to_world(cell)
            };
            take([world(a, from), world(b, from), world(b, to), world(a, to)]);
        };
        for y in (top..rows.end).step_by(by) {
            let mut runs: Vec<[usize; 3]> = Vec::new();
            for x in (left..columns.end).step_by(by) {
                if !self.is_open(y * self.columns + x) {
                    continue;
                }
                match runs.last_mut().filter(|r| r[1] == x) {
                    Some(run) => run[1] = x + by,
                    None => runs.push([x, x + by, y]),
                }
            }
            for old in above {
                match runs.iter_mut().find(|r| r[..2] == old[..2]) {
                    Some(run) => run[2] = old[2],
                    None => done(old, y),
                }
            }
            above = runs;
        }
        for run in above {
            done(run, rows.end.next_multiple_of(by));
        }
    }

    // --- What it costs ---

    /// Gives the cells whose middle is in `area` a cost. Whether any changed.
    pub fn set_cost(&mut self, area: Aabb, cost: u32) -> bool {
        let [columns, rows] = self.middles_in(area);
        let mut changed = false;
        for y in rows {
            for c in &mut self.cost[y * self.columns..][columns.clone()] {
                changed |= *c != cost;
                *c = cost;
            }
        }
        self.changed |= changed;
        changed
    }

    /// Takes over the costs of `old`, where the two lie on each other.
    pub fn costs_from(&mut self, old: &Grid) {
        for i in 0..self.cost.len() {
            let p = (self.origin + self.middle(i) * self.cell - old.origin) / old.cell;
            if let Some(j) = old.inside(p.x.floor() as i64, p.y.floor() as i64) {
                self.cost[i] = old.cost[j];
            }
        }
        self.changed = true;
    }

    // --- Ways ---

    /// The step from the open cell `i` in direction `way`, if it may be
    /// taken.
    fn step(&self, i: usize, way: usize) -> Option<usize> {
        let (dx, dy) = (i64::from(AROUND[way].0), i64::from(AROUND[way].1));
        let (x, y) = ((i % self.columns) as i64, (i / self.columns) as i64);
        let to = self.open_at(x + dx, y + dy)?;
        let free = way < 4
            || self.diagonals == Diagonals::Always
            || (self.open_at(x + dx, y).is_some() && self.open_at(x, y + dy).is_some());
        free.then_some(to)
    }

    /// Every [`step`](Self::step) from `i`, or [`NO_STEP`]: each neighbour
    /// is looked at once.
    fn steps(&self, i: usize) -> [u32; 8] {
        let columns = self.columns;
        let (x, y) = (i % columns, i / columns);
        let (right, down) = (x + 1 < columns, y + 1 < self.rows);
        let to = |there: bool, j: usize| {
            if there && self.is_open(j) {
                j as u32
            } else {
                NO_STEP
            }
        };
        let up = i.wrapping_sub(columns);
        let mut out = [NO_STEP; 8];
        out[0] = to(right, i + 1);
        out[1] = to(down, i + columns);
        out[2] = to(x > 0, i.wrapping_sub(1));
        out[3] = to(y > 0, up);
        if self.diagonals == Diagonals::Never {
            return out;
        }
        let always = self.diagonals == Diagonals::Always;
        let free = |a: usize, b: usize| always || (out[a] != NO_STEP && out[b] != NO_STEP);
        let slanted = [
            to(right && down && free(0, 1), i + columns + 1),
            to(x > 0 && down && free(2, 1), (i + columns).wrapping_sub(1)),
            to(x > 0 && y > 0 && free(2, 3), up.wrapping_sub(1)),
            to(right && y > 0 && free(0, 3), up.wrapping_add(1)),
        ];
        out[4..].copy_from_slice(&slanted);
        out
    }

    fn ways(&self) -> std::ops::Range<usize> {
        0..if self.diagonals == Diagonals::Never {
            4
        } else {
            8
        }
    }

    /// Finds the parts and the least cost again, if something changed.
    fn catch_up(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        self.halfway = None;
        // One here costs a tenth of one in a search.
        self.work += self.state.len() / 10;
        let (mut least, mut most) = (u32::MAX, 0);
        let mut parts = std::mem::take(&mut self.parts);
        parts.clear();
        parts.resize(self.state.len(), 0);
        // Each part's other number, a lower one, or its own.
        let mut same = vec![0u32];
        fn lowest(same: &mut [u32], mut of: u32) -> u32 {
            while same[of as usize] != of {
                same[of as usize] = same[same[of as usize] as usize];
                of = same[of as usize];
            }
            of
        }
        // Slanted steps with both sides free join nothing new.
        let slanted = self.diagonals == Diagonals::Always;
        let columns = self.columns;
        for i in 0..parts.len() {
            if !self.is_open(i) {
                continue;
            }
            least = least.min(self.cost[i]);
            most = most.max(self.cost[i]);
            // The ones before it that it hangs together with.
            let (x, y) = (i % columns, i / columns);
            let before = [
                (x > 0).then(|| i - 1),
                (y > 0).then(|| i - columns),
                (slanted && x > 0 && y > 0).then(|| i - columns - 1),
                (slanted && x + 1 < columns && y > 0).then(|| i - columns + 1),
            ];
            let mut part = 0;
            for other in before.into_iter().flatten().map(|j| parts[j]) {
                if other == 0 || other == part {
                    continue;
                }
                let other = lowest(&mut same, other);
                if part != 0 {
                    let (low, high) = (part.min(other), part.max(other));
                    same[high as usize] = low;
                    part = low;
                } else {
                    part = other;
                }
            }
            if part == 0 {
                part = same.len() as u32;
                same.push(part);
            }
            parts[i] = part;
        }
        // A lower number comes first, so it is settled already.
        for i in 1..same.len() {
            same[i] = same[same[i] as usize];
        }
        for part in &mut parts {
            *part = same[*part as usize];
        }
        self.parts = parts;
        self.cheapest = least;
        self.even = least >= most;
    }

    /// The cheapest way between two cells of one part, both included;
    /// `None` when it stopped after `most` cells. Called again with the same
    /// two, on the same map, it goes on.
    fn cells(&mut self, from: usize, to: usize, most: usize) -> Option<Vec<usize>> {
        let goes_on = self.halfway.take() == Some((from, to));
        if self.seen.is_empty() || self.search == u32::MAX {
            self.seen = vec![Seen::default(); self.state.len()];
            self.search = 0;
        }
        self.search += u32::from(!goes_on);
        let search = self.search;
        let columns = self.columns;
        let (tx, ty) = (to % columns, to / columns);
        // A step costs its length times both cells' cost: twice the mean.
        let least = u64::from(self.cheapest) * 2;
        let never = self.diagonals == Diagonals::Never;
        // The least that is left: the way over open plain ground.
        let left = |i: usize| {
            let (dx, dy) = ((i % columns).abs_diff(tx), (i / columns).abs_diff(ty));
            let slanted = if never { 0 } else { dx.min(dy) as u64 };
            let straight = (dx + dy) as u64 - 2 * slanted;
            (slanted * SLANTED + straight * STRAIGHT) * least
        };
        let mut heap = std::mem::take(&mut self.heap);
        if !goes_on {
            heap.clear();
            self.seen[from] = Seen {
                search,
                way: 8,
                cost: 0,
            };
            // The nearest to the end first among equals, then by number.
            heap.push(Reverse((left(from), left(from), from as u32)));
        }
        let mut looked = 0;
        loop {
            if looked >= most {
                self.heap = heap;
                self.halfway = Some((from, to));
                return None;
            }
            let Some(Reverse((whole, rest, i))) = heap.pop() else {
                break;
            };
            looked += 1;
            self.work += 1;
            let i = i as usize;
            if i == to {
                break;
            }
            let cost = self.seen[i].cost;
            if cost + rest != whole {
                // It was reached for less since.
                continue;
            }
            let here = u64::from(self.cost[i]);
            for (way, next) in self.steps(i).into_iter().enumerate() {
                if next == NO_STEP {
                    continue;
                }
                let next = next as usize;
                let long = if way < 4 { STRAIGHT } else { SLANTED };
                let cost = cost + long * (here + u64::from(self.cost[next]));
                let seen = &mut self.seen[next];
                if seen.search == search && seen.cost <= cost {
                    continue;
                }
                *seen = Seen {
                    search,
                    way: way as u8,
                    cost,
                };
                let rest = left(next);
                heap.push(Reverse((cost + rest, rest, next as u32)));
            }
        }
        self.heap = heap;
        let mut out = vec![to];
        let mut at = to;
        while at != from {
            let (dx, dy) = AROUND[self.seen[at].way as usize];
            at = (at as i64 - i64::from(dy) * columns as i64 - i64::from(dx)) as usize;
            out.push(at);
        }
        out.reverse();
        Some(out)
    }

    /// What the straight line costs, its length in cells times their cost;
    /// `None` where it crosses a closed cell, or slips between two.
    fn line(&self, a: DVec2, b: DVec2) -> Option<f64> {
        let d = b - a;
        let long = d.length();
        let (mut x, mut y) = (a.x.floor() as i64, a.y.floor() as i64);
        // How far along the next side is, and from side to side.
        let next = |at: f64, d: f64| {
            let low = at.floor();
            if d > 0.0 {
                (low + 1.0 - at) / d
            } else if d < 0.0 {
                (low - at) / d
            } else {
                f64::INFINITY
            }
        };
        let (mut tx, mut ty) = (next(a.x, d.x), next(a.y, d.y));
        let (wide, high) = ((1.0 / d.x).abs(), (1.0 / d.y).abs());
        let (sx, sy) = (
            if d.x < 0.0 { -1 } else { 1 },
            if d.y < 0.0 { -1 } else { 1 },
        );
        let mut done = 0.0;
        let mut sum = 0.0;
        let mut at = self.open_at(x, y)?;
        loop {
            let t = tx.min(ty).min(1.0);
            sum += (t - done) * long * f64::from(self.cost[at]);
            done = t;
            if t >= 1.0 - 1e-9 {
                return Some(sum);
            }
            if (tx - ty).abs() < 1e-9 {
                // Through the corner.
                let sides = [self.open_at(x + sx, y), self.open_at(x, y + sy)];
                if self.diagonals != Diagonals::Always && sides.contains(&None) {
                    return None;
                }
                x += sx;
                y += sy;
                tx += wide;
                ty += high;
            } else if tx < ty {
                x += sx;
                tx += wide;
            } else {
                y += sy;
                ty += high;
            }
            at = self.open_at(x, y)?;
        }
    }

    /// Pulls the way from `from` through the middles of `cells` to `to`
    /// tight: no line crosses a closed cell, nor costs more than the cells
    /// it leaves out.
    fn pull(&self, from: DVec2, cells: &[usize], to: DVec2) -> Vec<DVec2> {
        if cells.len() == 1 {
            return vec![from, to];
        }
        let mut all = vec![from];
        all.extend(cells.iter().map(|i| self.middle(*i)));
        all.push(to);
        // What it costs up to each.
        let mut costs = vec![0.0];
        let at = |k: usize| f64::from(self.cost[cells[k.clamp(1, cells.len()) - 1]]);
        for k in 1..all.len() {
            let mean = (at(k - 1) + at(k)) / 2.0;
            costs.push(costs[k - 1] + all[k].distance(all[k - 1]) * mean);
        }
        let last = all.len() - 1;
        // Where it turns.
        let turns: Vec<usize> = (1..=last)
            .filter(|&k| k == last || all[k + 1] - all[k] != all[k] - all[k - 1])
            .collect();
        if self.diagonals == Diagonals::Never {
            // It keeps to rows and columns.
            let mut out = vec![from];
            out.extend(turns.iter().map(|k| all[*k]));
            out.dedup();
            return out;
        }
        let fits = |a: usize, b: usize| {
            self.line(all[a], all[b]).is_some_and(|cost| {
                let was = costs[b] - costs[a];
                self.even || cost <= was * (1.0 + 1e-9)
            })
        };
        let mut out = vec![0];
        let (mut here, mut turn) = (0, 0);
        while here < last {
            let mut best = here + 1;
            // The furthest turn in sight; a bump may hide the next one and
            // not those after it.
            let mut miss = None;
            for &k in turns[turn..].iter().filter(|k| **k > here) {
                if fits(here, k) {
                    best = k;
                    miss = None;
                } else if miss.is_none() {
                    miss = Some(k);
                } else {
                    break;
                }
            }
            // And as far towards the one after as can be seen.
            if let Some(mut hidden) = miss {
                while hidden > best + 1 {
                    let mid = best.midpoint(hidden);
                    if fits(here, mid) {
                        best = mid;
                    } else {
                        hidden = mid;
                    }
                }
            }
            out.push(best);
            here = best;
            while turn < turns.len() && turns[turn] <= here {
                turn += 1;
            }
        }
        // The last look back: a corner both its neighbours see past goes.
        let mut k = 1;
        while k + 1 < out.len() {
            if fits(out[k - 1], out[k + 1]) {
                out.remove(k);
                k = k.saturating_sub(1).max(1);
            } else {
                k += 1;
            }
        }
        out.into_iter().map(|k| all[k]).collect()
    }

    /// The place in an open cell nearest to `p`, of one `part` or of any
    /// (0), and how far it is. The lowest cell among equals.
    fn nearest_open(&self, p: DVec2, part: u32) -> Option<(DVec2, f64)> {
        let size = DVec2::new(self.columns as f64, self.rows as f64);
        // From the cell nearest to `p`, ring by ring: nothing in a ring is
        // nearer than the ring is to the edge of the map before `p`.
        let edge = p.clamp(DVec2::ZERO, size);
        let out = edge.distance_squared(p);
        let first = edge.floor().min(size - 1.0);
        let (cx, cy) = (first.x as i64, first.y as i64);
        let mut best: Option<(f64, usize, DVec2)> = None;
        let rings = self.columns.max(self.rows) as i64;
        for ring in 0..=rings {
            let near = (ring - 1).max(0) as f64;
            if best.is_some_and(|(far, ..)| near * near + out > far) {
                break;
            }
            for y in (cy - ring).max(0)..=(cy + ring).min(self.rows as i64 - 1) {
                let whole = (y - cy).abs() == ring;
                let step = if whole { 1 } else { 2 * ring };
                let mut x = cx - ring;
                if whole {
                    x = x.max(0);
                }
                while x <= (cx + ring).min(self.columns as i64 - 1) {
                    if let Some(i) = self.open_at(x, y)
                        && (part == 0 || self.parts[i] == part)
                    {
                        // A hair inside, so that it is this cell's.
                        let low = DVec2::new(x as f64, y as f64) + 1.0 / 64.0;
                        let at = p.clamp(low, low + 31.0 / 32.0);
                        let at = if p.floor() == low.floor() { p } else { at };
                        let far = at.distance_squared(p);
                        if best.is_none_or(|(b, j, _)| far < b || (far == b && i < j)) {
                            best = Some((far, i, at));
                        }
                    }
                    x += step.max(1);
                }
            }
        }
        best.map(|(far, _, at)| (at, far.sqrt()))
    }

    /// The way in the world from `from` to `to`, both ends included. From a
    /// closed cell it begins at the nearest open place, when that is within
    /// `slack` pixels. To a closed cell, or one it cannot get to, there is
    /// none, or with `near` the way to the nearest place.
    pub fn path(&mut self, from: Vec2, to: Vec2, slack: f32, near: bool) -> Option<Vec<Vec2>> {
        match self.way(from, to, slack, near, true, usize::MAX) {
            Way::Found(way) => Some(way),
            _ => None,
        }
    }

    /// As [`path`](Self::path), or not pulled `tight`: it then keeps to the
    /// middles of the cells, where the whole body has room. It looks at
    /// `most` cells, then the rest is for another time.
    pub fn way(
        &mut self,
        from: Vec2,
        to: Vec2,
        slack: f32,
        near: bool,
        tight: bool,
        most: usize,
    ) -> Way {
        self.try_way(from, to, slack, near, tight, most)
            .unwrap_or(Way::Nowhere)
    }

    fn try_way(
        &mut self,
        from: Vec2,
        to: Vec2,
        slack: f32,
        near: bool,
        tight: bool,
        most: usize,
    ) -> Option<Way> {
        let (start, goal) = (self.to_cells(from)?, self.to_cells(to)?);
        self.catch_up();
        let (begin, first) = match self.open_under(start) {
            Some(i) => (start, i),
            None => {
                let (at, far) = self.nearest_open(start, 0)?;
                if !near && far * self.cell > f64::from(slack) {
                    return None;
                }
                (at, self.open_under(at)?)
            }
        };
        let part = self.parts[first];
        let there = self.open_under(goal).filter(|i| self.parts[*i] == part);
        let (end, last) = match there {
            Some(i) => (goal, i),
            None if near => {
                let (at, _) = self.nearest_open(goal, part)?;
                (at, self.open_under(at)?)
            }
            None => return None,
        };
        let Some(cells) = self.cells(first, last, most) else {
            return Some(Way::NotYet);
        };
        let way = if tight {
            self.pull(begin, &cells, end)
        } else {
            let middles = cells.iter().map(|i| self.middle(*i));
            std::iter::once(begin).chain(middles).chain([end]).collect()
        };
        let mut out: Vec<Vec2> = way.iter().map(|p| self.to_world(*p)).collect();
        // The ends as they were given.
        if begin == start {
            out[0] = from;
        } else {
            out.insert(0, from);
        }
        if there.is_some()
            && let Some(last) = out.last_mut()
        {
            *last = to;
        }
        Some(Way::Found(out))
    }

    /// Whether the straight line between two places is free, and with
    /// `even`, also that no other way could be cheaper.
    pub fn sees(&mut self, from: Vec2, to: Vec2, even: bool) -> bool {
        self.catch_up();
        let ends = self.to_cells(from).zip(self.to_cells(to));
        (self.even || !even) && ends.is_some_and(|(a, b)| self.line(a, b).is_some())
    }

    /// Where a step from the open place `from` towards `to` ends: there, or
    /// where it gets along the closed cells.
    pub fn slide(&self, from: Vec2, to: Vec2) -> Vec2 {
        let Some((p, q)) = self.to_cells(from).zip(self.to_cells(to)) else {
            return from;
        };
        if self.line(p, q).is_some() {
            return to;
        }
        let Some(first) = self.open_under(p) else {
            return from;
        };
        // The cells it could get to on the way.
        let (mid, far) = ((p + q) / 2.0, p.distance(q) / 2.0 + 1e-6);
        let mut cells = vec![first];
        let mut best = (f64::INFINITY, p);
        let mut next = 0;
        while let Some(&i) = cells.get(next) {
            next += 1;
            // A hair inside, so that it is this cell's, but no step back.
            let middle = self.middle(i);
            let hair = |v: f64, m: f64, from: f64| {
                let (low, high) = (m - 31.0 / 64.0, m + 31.0 / 64.0);
                let inside = (from - m).abs() < 0.5;
                let (least, most) = if inside { (from, from) } else { (low, high) };
                v.clamp(low.min(least), high.max(most))
            };
            let at = DVec2::new(hair(q.x, middle.x, p.x), hair(q.y, middle.y, p.y));
            if at.distance_squared(q) < best.0 {
                best = (at.distance_squared(q), at);
            }
            for to in self.ways().filter_map(|way| self.step(i, way)) {
                let low = self.middle(to) - 0.5;
                let near = mid.clamp(low, low + 1.0).distance(mid) <= far;
                if near && cells.len() < 256 && !cells.contains(&to) {
                    cells.push(to);
                }
            }
        }
        self.to_world(best.1)
    }

    pub fn can_walk(&self, p: Vec2) -> bool {
        self.to_cells(p).and_then(|p| self.open_under(p)).is_some()
    }

    pub fn nearest(&self, p: Vec2) -> Option<Vec2> {
        if self.can_walk(p) {
            return Some(p);
        }
        let (at, _) = self.nearest_open(self.to_cells(p)?, 0)?;
        let found = self.to_world(at);
        if self.can_walk(found) {
            return Some(found);
        }
        // Too far out for a hair: the middle of the cell.
        Some(self.to_world(at.floor() + 0.5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::rng::Rng;
    use ember_servers::physics::Shape;

    const MODES: [Diagonals; 3] = [Diagonals::Never, Diagonals::Always, Diagonals::WhenFree];

    /// A map of cells 1 wide, some closed and some with a cost of 0.5 to 3.
    fn random(rng: &mut Rng, diagonals: Diagonals, costs: bool) -> Grid {
        let (w, h) = (
            3 + rng.next_u32() as usize % 14,
            3 + rng.next_u32() as usize % 14,
        );
        let mut g = Grid::new(Vec2::ZERO, 1.0, [w, h], diagonals);
        let share = rng.next_f32() * 0.5;
        for i in 0..w * h {
            if rng.next_f32() < share {
                g.state[i] = BLOCKED;
            }
            if costs && rng.next_f32() < 0.5 {
                g.cost[i] = [0, 128, 512, 768][rng.next_u32() as usize % 4];
            }
        }
        g
    }

    /// What the cheapest way to each cell costs, by trying until nothing
    /// gets cheaper.
    fn brute(g: &Grid, from: usize) -> Vec<Option<u64>> {
        let mut best = vec![None; g.state.len()];
        best[from] = Some(0u64);
        let open = |x: i64, y: i64| {
            let i = y * g.columns as i64 + x;
            let on = x >= 0 && y >= 0 && x < g.columns as i64 && y < g.rows as i64;
            on && g.state[i as usize] == 0 && g.cost[i as usize] > 0
        };
        loop {
            let mut better = false;
            for i in 0..best.len() {
                let Some(so_far) = best[i] else { continue };
                let (x, y) = ((i % g.columns) as i64, (i / g.columns) as i64);
                for (dx, dy) in (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y))) {
                    let slanted = dx != 0 && dy != 0;
                    let may = match g.diagonals {
                        Diagonals::Never => !slanted,
                        Diagonals::Always => true,
                        Diagonals::WhenFree => !slanted || (open(x + dx, y) && open(x, y + dy)),
                    };
                    if (dx, dy) == (0, 0) || !may || !open(x + dx, y + dy) {
                        continue;
                    }
                    let j = ((y + dy) * g.columns as i64 + x + dx) as usize;
                    let long = if slanted { 1448 } else { 1024 };
                    let cost = so_far + long * u64::from(g.cost[i] + g.cost[j]);
                    if best[j].is_none_or(|b| cost < b) {
                        best[j] = Some(cost);
                        better = true;
                    }
                }
            }
            if !better {
                return best;
            }
        }
    }

    /// Whether the line goes through the inside of the cell `i`.
    fn crosses(g: &Grid, a: DVec2, b: DVec2, i: usize) -> bool {
        let low = g.middle(i) - 0.5 + 1e-6;
        let high = low + 1.0 - 2e-6;
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for k in 0..2 {
            let d = b[k] - a[k];
            if d == 0.0 {
                if a[k] <= low[k] || a[k] >= high[k] {
                    return false;
                }
                continue;
            }
            let (p, q) = ((low[k] - a[k]) / d, (high[k] - a[k]) / d);
            from = from.max(p.min(q));
            to = to.min(p.max(q));
        }
        from < to
    }

    /// On hundreds of maps, with every kind of diagonal: there is a way
    /// when a search by hand finds one, as cheap, and no line of it crosses a
    /// closed cell.
    #[test]
    fn it_finds_what_a_search_by_hand_finds() {
        let mut rng = Rng::new(7);
        let (mut found, mut none, mut shorter) = (0, 0, 0);
        for round in 0..900 {
            let mut g = random(&mut rng, MODES[round % 3], round % 2 == 1);
            g.catch_up();
            let cells = g.state.len() as u32;
            for _ in 0..6 {
                let (from, to) = (
                    (rng.next_u32() % cells) as usize,
                    (rng.next_u32() % cells) as usize,
                );
                if !g.is_open(from) {
                    assert!(!g.can_walk(g.middle(from).as_vec2()));
                    continue;
                }
                for (way, to) in g.steps(from).into_iter().enumerate() {
                    let one = g.step(from, way).filter(|_| g.ways().contains(&way));
                    assert_eq!(one.map_or(NO_STEP, |i| i as u32), to);
                }
                let best = brute(&g, from);
                // Not in the middle of the cells.
                let mut off = |i: usize| {
                    (g.middle(i) + DVec2::new(rng.next_f32().into(), rng.next_f32().into()) * 0.9
                        - 0.45)
                        .as_vec2()
                };
                let (a, b) = (off(from), off(to));
                let way = g.path(a, b, 0.0, false);
                assert_eq!(way.is_some(), best[to].is_some(), "round {round}");
                let Some(way) = way else {
                    none += 1;
                    continue;
                };
                found += 1;
                assert_eq!((way[0], way[way.len() - 1]), (a, b));
                // At once, or bit by bit.
                let most = [usize::MAX, 1, 7, 50][from % 4];
                let cells = loop {
                    if let Some(cells) = g.cells(from, to, most) {
                        break cells;
                    }
                };
                let cost: u64 = (cells.windows(2))
                    .map(|w| {
                        let d = g.middle(w[0]).distance(g.middle(w[1]));
                        let long = if d > 1.1 { 1448 } else { 1024 };
                        long * u64::from(g.cost[w[0]] + g.cost[w[1]])
                    })
                    .sum();
                assert_eq!(Some(cost), best[to], "round {round}");
                // The pulled line, and the one from middle to middle.
                let mut line = 0.0;
                for w in way.windows(2) {
                    let (p, q) = (w[0].as_dvec2(), w[1].as_dvec2());
                    for i in (0..g.state.len()).filter(|i| !g.is_open(*i)) {
                        assert!(!crosses(&g, p, q, i), "round {round}: {p} to {q} in {i}");
                    }
                    line += g.line(p, q).expect("open all along");
                }
                let whole = cost as f64 / 2048.0;
                let ends = (g.middle(from) - a.as_dvec2()).length() * f64::from(g.cost[from])
                    + (g.middle(to) - b.as_dvec2()).length() * f64::from(g.cost[to]);
                assert!(
                    line <= (whole + ends) * 1.001,
                    "round {round}: {line} {whole}"
                );
                shorter += usize::from(line < whole * 0.99);
                if g.diagonals == Diagonals::Never {
                    for w in way[1..way.len() - 1].windows(2) {
                        assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{way:?}");
                    }
                }
            }
        }
        assert!(
            found > 1000 && none > 300 && shorter > 300,
            "{found} {none} {shorter}"
        );
    }

    #[test]
    fn the_nearest_place_is_the_nearest_of_all() {
        let mut rng = Rng::new(3);
        for round in 0..400 {
            let mut g = random(&mut rng, Diagonals::WhenFree, false);
            g.catch_up();
            for _ in 0..8 {
                let p = DVec2::new(
                    f64::from(rng.next_f32_range(-20.0, 40.0)),
                    f64::from(rng.next_f32_range(-20.0, 40.0)),
                );
                for part in [0, 1] {
                    let far = (0..g.state.len())
                        .filter(|i| g.is_open(*i) && (part == 0 || g.parts[*i] == part))
                        .map(|i| {
                            let low = g.middle(i) - 0.5;
                            let inside = p.floor() == low;
                            let near = p.clamp(low + 1.0 / 64.0, low + 63.0 / 64.0);
                            if inside { 0.0 } else { near.distance(p) }
                        })
                        .reduce(f64::min);
                    let got = g.nearest_open(p, part);
                    assert_eq!(got.map(|g| g.1), far, "round {round} {p} {part}");
                    if let Some((at, _)) = got {
                        assert!(g.open_under(at).is_some());
                    }
                }
            }
        }
    }

    /// In an open field the way is one line, whatever its slant.
    #[test]
    fn an_open_field_is_crossed_in_one_line() {
        for diagonals in [Diagonals::Always, Diagonals::WhenFree] {
            let mut g = Grid::new(Vec2::new(-50.0, 7.0), 4.0, [100, 80], diagonals);
            let (a, b) = (Vec2::new(-49.0, 8.0), Vec2::new(311.0, 199.0));
            assert_eq!(g.path(a, b, 0.0, false), Some(vec![a, b]));
            assert_eq!(g.path(b, a, 0.0, false), Some(vec![b, a]));
            assert_eq!(g.path(a, a, 0.0, false), Some(vec![a, a]));
        }
    }

    /// Working out only what changed gives what starting over gives, for
    /// boxes, circles and slopes that come, go and move.
    #[test]
    fn a_part_worked_out_again_is_as_all_of_it() {
        let mut rng = Rng::new(11);
        let some = |rng: &mut Rng| {
            let at = Vec2::new(
                rng.next_f32_range(-40.0, 360.0),
                rng.next_f32_range(-40.0, 360.0),
            );
            let half_size = Vec2::new(rng.next_f32_range(0.0, 40.0), rng.next_f32_range(0.0, 40.0));
            let shape = match rng.next_u32() % 3 {
                0 => Shape::Aabb { half_size },
                1 => Shape::Circle {
                    radius: half_size.x,
                },
                _ => Shape::Ramp {
                    half_size,
                    drop: [half_size.y, 0.0],
                    joined: [false; 2],
                },
            };
            Blocker::of(&shape, at)
        };
        for radius in [0.0, 5.0, 14.0] {
            let new = || Grid::new(Vec2::ZERO, 10.0, [32, 32], Diagonals::WhenFree);
            let mut g = new();
            let mut now: Vec<Blocker> = (0..20).map(|_| some(&mut rng)).collect();
            super::super::settle(&mut now);
            let all: Vec<Aabb> = now.iter().map(Blocker::bounds).collect();
            g.block(&now, &all, radius);
            for _ in 0..60 {
                let old = now.clone();
                for _ in 0..rng.next_u32() % 3 {
                    now.swap_remove(rng.next_u32() as usize % now.len());
                }
                while now.len() < 20 {
                    now.push(some(&mut rng));
                }
                super::super::settle(&mut now);
                let before = g.state.clone();
                let dirty = super::super::changed(&old, &now);
                let changed = g.block(&now, &dirty, radius);
                assert_eq!(changed, before != g.state);
                // By hand, cell by cell.
                for i in 0..g.state.len() {
                    let p = g.middle(i) * 10.0;
                    let reach = f64::from(radius) - SKIN;
                    let closed = now.iter().any(|b| b.distance(p) < reach);
                    assert_eq!(g.state[i], u8::from(closed), "{p}");
                }
            }
        }
    }
}
