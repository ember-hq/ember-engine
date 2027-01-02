//! An outline minus the shapes in it, cut into pieces, and the shortest way
//! through them (ADR-165).
//!
//! The place is cut along the height of every corner and crossing. Between
//! two cuts no side crosses another, so what is free lies between a left
//! and a right side; pieces with the same two sides above each other are
//! one. Each piece is convex and pieces meet at level doors only. That
//! takes any outline, one that crosses itself too, and any overlap.
//!
//! The way is found as in "Compromise-free Pathfinding on a Navigation
//! Mesh" (Cui, Harabor, Grastien, 2017): from each place where the way may
//! bend, what can be seen through a door is followed as a whole. So the way
//! found is the shortest there is.
//!
//! Places are from the node's own, in pixels.

use super::{Blocker, SKIN};
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

/// The most shapes inside one outline, and the most work to cut them.
pub(crate) const MAX_SHAPES: usize = 4096;
const MAX_WORK: usize = 20_000_000;
/// The furthest a corner may be from the node.
pub(crate) const MAX_FAR: f64 = 1e6;
/// Corners lie on a net this fine: two sides meant to be one are.
const NET: f64 = 1024.0;
/// Cuts nearer than this are one, and so are sides.
const SAME: f64 = 1e-7;
const THIN: f64 = 1e-6;
/// No way leads through a narrower door.
const DOOR: f64 = 1e-3;
/// A place this near to a piece is in it: `f32` cannot say it better.
const NEAR: f64 = 0.02;

/// The corners of an eight-sided and a sixteen-sided shape round a circle
/// of 1: no sine is asked for, so every machine has the same.
const ROUND_8: [(f64, f64); 2] = [(1.0, 0.414_213_562_373), (0.414_213_562_373, 1.0)];
const ROUND_16: [(f64, f64); 4] = [
    (1.0, 0.198_912_367_380),
    (0.847_759_065_023, 0.566_454_497_351),
    (0.566_454_497_351, 0.847_759_065_023),
    (0.198_912_367_380, 1.0),
];

fn net(p: DVec2) -> DVec2 {
    (p * NET).round() / NET
}

/// The corners of `b` grown by `radius`, in order round it. Empty for one
/// without an inside.
fn grown(b: &Blocker, origin: DVec2, radius: f64) -> Vec<DVec2> {
    let wide = f64::from(b.radius) + radius;
    let round: &[(f64, f64)] = match (wide > 0.0, b.radius > 0.0) {
        (false, _) => &[(0.0, 0.0)],
        (true, false) => &ROUND_8,
        (true, true) => &ROUND_16,
    };
    let mut all = Vec::with_capacity(64);
    for c in b.corners {
        for (x, y) in round {
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                all.push(net(
                    c.as_dvec2() - origin + DVec2::new(x * sx, y * sy) * wide
                ));
            }
        }
    }
    // The hull: one way along the bottom, back along the top.
    all.sort_unstable_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
    all.dedup();
    let mut hull: Vec<DVec2> = Vec::new();
    for back in [false, true] {
        let start = hull.len();
        let mut add = |p: DVec2| {
            while hull.len() >= start + 2 {
                let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if (b - a).perp_dot(p - b) > 0.0 {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        };
        if back {
            all.iter().rev().for_each(|p| add(*p));
        } else {
            all.iter().for_each(|p| add(*p));
        }
        // The other way begins with it.
        hull.pop();
    }
    if hull.len() < 3 { Vec::new() } else { hull }
}

/// A side that is not level, from its top down.
#[derive(Debug, Clone, Copy)]
struct Side {
    top: DVec2,
    bottom: DVec2,
    /// What it does to the number of shapes from left to right; 0 for the
    /// outline's.
    into: i32,
}

impl Side {
    fn at(&self, y: f64) -> f64 {
        if y <= self.top.y {
            self.top.x
        } else if y >= self.bottom.y {
            self.bottom.x
        } else {
            let d = self.bottom - self.top;
            self.top.x + (y - self.top.y) * (d.x / d.y)
        }
    }
}

/// Adds the sides of a closed line.
fn sides(corners: &[DVec2], shape: bool, out: &mut Vec<Side>) {
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        if a.y != b.y {
            let down = a.y < b.y;
            let (top, bottom) = if down { (*a, b) } else { (b, *a) };
            let into = match (shape, down) {
                (false, _) => 0,
                (true, true) => -1,
                (true, false) => 1,
            };
            out.push(Side { top, bottom, into });
        }
    }
}

/// A free piece: between two heights, a left and a right side.
#[derive(Debug, Clone, Copy)]
struct Piece {
    top: f64,
    bottom: f64,
    /// Left and right, at the top and at the bottom.
    above: [f64; 2],
    below: [f64; 2],
}

impl Piece {
    /// The place in it nearest to `p`.
    fn nearest(&self, p: DVec2) -> DVec2 {
        let [a, b] = self.above;
        let [d, c] = self.below;
        let corners = [
            DVec2::new(a, self.top),
            DVec2::new(b, self.top),
            DVec2::new(c, self.bottom),
            DVec2::new(d, self.bottom),
        ];
        let mut best = corners[0];
        let mut inside = true;
        for (i, a) in corners.iter().enumerate() {
            let e = corners[(i + 1) % 4] - *a;
            let long = e.length_squared();
            // A side without a length says nothing, whatever its last bits.
            inside &= long < SAME * SAME || e.perp_dot(p - *a) >= 0.0;
            let t = if long > 0.0 {
                ((p - *a).dot(e) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = *a + e * t;
            if at.distance_squared(p) < best.distance_squared(p) {
                best = at;
            }
        }
        if inside { p } else { best }
    }
}

/// Where two pieces meet.
#[derive(Debug, Clone, Copy)]
struct Door {
    y: f64,
    from: f64,
    to: f64,
    /// The pieces above and below.
    above: u32,
    below: u32,
    /// The numbers of its two ends: the same place has the same.
    ends: [u32; 2],
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Mesh {
    origin: DVec2,
    pieces: Vec<Piece>,
    doors: Vec<Door>,
    /// The doors of each piece.
    doors_of: Vec<Vec<u32>>,
    /// Which pieces hang together.
    parts: Vec<u32>,
    /// How many ends doors have.
    ends: usize,
}

/// Part of a door, as seen from the last bend of a way.
#[derive(Debug, Clone, Copy)]
struct Seen {
    bend: DVec2,
    /// The number of the bend; `u32::MAX` for the start.
    end: u32,
    /// How long the way to the bend is.
    long: f64,
    /// Which one this was seen after.
    before: u32,
    door: u32,
    down: bool,
    from: f64,
    to: f64,
}

const START: u32 = u32::MAX;

impl Mesh {
    /// The `outline` minus the `blockers` grown by `radius`. What to do
    /// about it when that is too much work.
    pub fn new(
        origin: DVec2,
        outline: &[DVec2],
        blockers: &[Blocker],
        radius: f32,
    ) -> Result<Self, String> {
        if blockers.len() > MAX_SHAPES {
            return Err(format!(
                "{} shapes in the outline, and a mesh takes {MAX_SHAPES}: use the Grid mode",
                blockers.len()
            ));
        }
        let outline: Vec<DVec2> = outline.iter().map(|p| net(*p)).collect();
        let mut all = Vec::new();
        sides(&outline, false, &mut all);
        let Some((top, bottom)) = all
            .iter()
            .map(|s| (s.top.y, s.bottom.y))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        else {
            return Err("the outline has no inside".into());
        };
        let radius = (f64::from(radius) - SKIN).max(0.0);
        for b in blockers {
            sides(&grown(b, origin, radius), true, &mut all);
        }
        all.sort_by(|a, b| {
            let key = |s: &Side| [s.top.y, s.top.x, s.bottom.y, s.bottom.x];
            (key(a).iter().zip(key(b)))
                .map(|(a, b)| a.total_cmp(&b))
                .find(|o| o.is_ne())
                .unwrap_or(a.into.cmp(&b.into))
        });
        let mut mesh = Self {
            origin,
            ..Self::default()
        };
        let cuts = cuts(&all, top, bottom).ok_or(TOO_MUCH)?;
        mesh.cut(&all, &cuts)?;
        mesh.join();
        Ok(mesh)
    }

    /// Makes the pieces and the doors between them, cut by cut.
    fn cut(&mut self, all: &[Side], cuts: &[f64]) -> Result<(), String> {
        /// What is free between two cuts.
        #[derive(Clone, Copy)]
        struct Free {
            left: u32,
            right: u32,
            piece: u32,
        }
        let mut next = 0;
        let mut here: Vec<(f64, u32)> = Vec::new();
        let mut above: Vec<Free> = Vec::new();
        let mut work = 0;
        for cut in cuts.windows(2) {
            let (top, bottom) = (cut[0], cut[1]);
            let mid = top.midpoint(bottom);
            while next < all.len() && all[next].top.y < mid {
                here.push((0.0, next as u32));
                next += 1;
            }
            here.retain(|(_, i)| all[*i as usize].bottom.y > mid);
            work += here.len();
            if work > MAX_WORK {
                return Err(TOO_MUCH.into());
            }
            for (x, i) in &mut here {
                *x = all[*i as usize].at(mid);
            }
            here.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            // From left to right: in the outline, and in no shape.
            let (mut inside, mut shapes) = (false, 0);
            let mut left: Option<(f64, u32)> = None;
            let mut spans: Vec<[(f64, u32); 2]> = Vec::new();
            for &(x, i) in &here {
                match all[i as usize].into {
                    0 => inside = !inside,
                    into => shapes += into,
                }
                let free = inside && shapes == 0;
                match left {
                    None if free => {
                        // Nothing between it and the last one: they are one.
                        let goes_on = spans.last().is_some_and(|s| x - s[1].0 < THIN);
                        left = match spans.pop_if(|_| goes_on) {
                            Some([from, _]) => Some(from),
                            None => Some((x, i)),
                        };
                    }
                    Some(from) if !free => {
                        if x - from.0 > THIN {
                            spans.push([from, (x, i)]);
                        }
                        left = None;
                    }
                    _ => {}
                }
            }
            let mut now: Vec<Free> = Vec::with_capacity(spans.len());
            let mut old = 0;
            for [(_, left), (_, right)] in spans {
                let (l, r) = (&all[left as usize], &all[right as usize]);
                // Both lists go from left to right.
                let same = above[old..]
                    .iter()
                    .position(|f| (f.left, f.right) == (left, right));
                let piece = if let Some(at) = same {
                    old += at + 1;
                    above[old - 1].piece
                } else {
                    self.pieces.push(Piece {
                        top,
                        bottom,
                        above: [l.at(top), r.at(top)],
                        below: [0.0; 2],
                    });
                    self.pieces.len() as u32 - 1
                };
                let p = &mut self.pieces[piece as usize];
                p.bottom = bottom;
                p.below = [l.at(bottom), r.at(bottom)];
                now.push(Free { left, right, piece });
            }
            // The doors: where one that ends lies on one that begins.
            let (mut i, mut j) = (0, 0);
            while i < above.len() && j < now.len() {
                let (a, b) = (above[i].piece, now[j].piece);
                let up = self.pieces[a as usize].below;
                let down = self.pieces[b as usize].above;
                if a == b {
                    i += 1;
                    j += 1;
                    continue;
                }
                let goes_on = |piece: u32| self.pieces[piece as usize].bottom == bottom;
                let begins = self.pieces[b as usize].top == top;
                if goes_on(a) {
                    i += 1;
                    continue;
                }
                if !begins {
                    j += 1;
                    continue;
                }
                let (from, to) = (up[0].max(down[0]), up[1].min(down[1]));
                if to - from > DOOR {
                    self.doors.push(Door {
                        y: top,
                        from,
                        to,
                        above: a,
                        below: b,
                        ends: [0; 2],
                    });
                }
                if up[1] < down[1] {
                    i += 1;
                } else {
                    j += 1;
                }
            }
            above = now;
        }
        Ok(())
    }

    /// Numbers the ends of the doors and the parts.
    fn join(&mut self) {
        let key = |y: f64, x: f64| (y.to_bits(), x.to_bits());
        let mut ends: Vec<(u64, u64)> = (self.doors.iter())
            .flat_map(|d| [key(d.y, d.from), key(d.y, d.to)])
            .collect();
        ends.sort_unstable();
        ends.dedup();
        self.ends = ends.len();
        self.doors_of = vec![Vec::new(); self.pieces.len()];
        for (i, d) in self.doors.iter_mut().enumerate() {
            let number = |x: f64| ends.binary_search(&key(d.y, x)).unwrap_or(0) as u32;
            d.ends = [number(d.from), number(d.to)];
            self.doors_of[d.above as usize].push(i as u32);
            self.doors_of[d.below as usize].push(i as u32);
        }
        self.parts = vec![0; self.pieces.len()];
        let mut next = 0;
        for first in 0..self.pieces.len() {
            if self.parts[first] != 0 {
                continue;
            }
            next += 1;
            self.parts[first] = next;
            let mut left = vec![first];
            while let Some(i) = left.pop() {
                for d in &self.doors_of[i] {
                    let d = &self.doors[*d as usize];
                    for to in [d.above as usize, d.below as usize] {
                        if self.parts[to] == 0 {
                            self.parts[to] = next;
                            left.push(to);
                        }
                    }
                }
            }
        }
    }

    /// The piece nearest to `p`, of one `part` or of any (0), the place in
    /// it and how far that is. The first among equals.
    fn nearest_piece(&self, p: DVec2, part: u32) -> Option<(usize, DVec2, f64)> {
        let mut best: Option<(usize, DVec2, f64)> = None;
        for (i, piece) in self.pieces.iter().enumerate() {
            let far = best.map_or(f64::INFINITY, |(.., far)| far);
            // Not even its height is near.
            if (piece.top - p.y).max(p.y - piece.bottom) >= far
                || (part != 0 && self.parts[i] != part)
            {
                continue;
            }
            let at = piece.nearest(p);
            let d = at.distance(p);
            if d < far {
                best = Some((i, at, d));
                if d == 0.0 {
                    break;
                }
            }
        }
        best
    }

    /// The shortest way through the doors between two places in two pieces
    /// of one part: its bends, without the ends.
    fn bends(&self, from: DVec2, first: usize, to: DVec2, last: usize) -> Option<Vec<DVec2>> {
        if first == last {
            return Some(Vec::new());
        }
        let mut search = Search {
            mesh: self,
            to,
            all: Vec::new(),
            open: BinaryHeap::new(),
            shortest: vec![f64::INFINITY; self.ends],
            known: HashSet::new(),
        };
        for &d in &self.doors_of[first] {
            let door = &self.doors[d as usize];
            search.add(Seen {
                bend: from,
                end: START,
                long: 0.0,
                before: START,
                door: d,
                down: door.above as usize == first,
                from: door.from,
                to: door.to,
            });
        }
        while let Some(Reverse((_, i))) = search.open.pop() {
            let seen = search.all[i as usize];
            if seen.end != START && seen.long > search.shortest[seen.end as usize] + THIN {
                continue;
            }
            let door = &self.doors[seen.door as usize];
            let piece = if seen.down { door.below } else { door.above } as usize;
            if piece != last {
                search.go_on(i, piece);
                continue;
            }
            // There, by one more bend if the door is not in line.
            let mut out = Vec::new();
            let x = crossing(seen.bend, to, door.y, seen.from, seen.to);
            let through = DVec2::new(x, door.y);
            let off = (through - seen.bend).perp_dot(to - through).abs();
            if off > THIN * (1.0 + seen.bend.distance(to)) {
                out.push(through);
            }
            let mut at = i;
            while at != START {
                let s = &search.all[at as usize];
                if s.end != START && out.last() != Some(&s.bend) {
                    out.push(s.bend);
                }
                at = s.before;
            }
            out.reverse();
            return Some(out);
        }
        None
    }

    fn to_mesh(&self, p: glam::Vec2) -> Option<DVec2> {
        p.is_finite().then(|| p.as_dvec2() - self.origin)
    }

    /// As [`Grid::path`](super::grid::Grid::path).
    pub fn path(
        &self,
        from: glam::Vec2,
        to: glam::Vec2,
        slack: f32,
        near: bool,
    ) -> Option<Vec<glam::Vec2>> {
        let (first, start, far) = self.nearest_piece(self.to_mesh(from)?, 0)?;
        if !near && far > f64::from(slack).max(NEAR) {
            return None;
        }
        let goal = self.to_mesh(to)?;
        let part = self.parts[first];
        let (last, end, off) = self.nearest_piece(goal, part)?;
        if !near && off > NEAR {
            return None;
        }
        let bends = self.bends(start, first, end, last)?;
        let world = |p: DVec2| (p + self.origin).as_vec2();
        let mut out = vec![from];
        if far > NEAR {
            out.push(world(start));
        }
        out.extend(bends.into_iter().map(world));
        out.push(if off > NEAR { world(end) } else { to });
        Some(out)
    }

    /// Whether the straight line between two places is free.
    pub fn sees(&self, from: glam::Vec2, to: glam::Vec2) -> bool {
        let Some((a, b)) = self.to_mesh(from).zip(self.to_mesh(to)) else {
            return false;
        };
        let within = |i: usize, p: DVec2| self.pieces[i].nearest(p).distance(p) <= NEAR;
        let d = b - a;
        if d.y.abs() <= NEAR {
            // Pieces meet above each other only.
            return (0..self.pieces.len()).any(|i| {
                let piece = &self.pieces[i];
                piece.top - NEAR <= a.y
                    && piece.bottom + NEAR >= a.y
                    && within(i, a)
                    && within(i, b)
            });
        }
        let Some((mut at, _, far)) = self.nearest_piece(a, 0) else {
            return false;
        };
        if far > NEAR {
            return false;
        }
        // Each piece once at most: it goes one way, up or down.
        loop {
            if within(at, b) {
                return true;
            }
            let on = self.doors_of[at].iter().find_map(|k| {
                let door = &self.doors[*k as usize];
                let (here, there) = if d.y > 0.0 {
                    (door.above, door.below)
                } else {
                    (door.below, door.above)
                };
                let x = a.x + d.x * ((door.y - a.y) / d.y).clamp(0.0, 1.0);
                let through = (door.from - NEAR..=door.to + NEAR).contains(&x);
                (here as usize == at && through).then_some(there as usize)
            });
            match on {
                Some(next) => at = next,
                None => return false,
            }
        }
    }

    /// As [`Grid::slide`](super::grid::Grid::slide).
    pub fn slide(&self, from: glam::Vec2, to: glam::Vec2) -> glam::Vec2 {
        let Some((p, q)) = self.to_mesh(from).zip(self.to_mesh(to)) else {
            return from;
        };
        let Some((first, ..)) = self.nearest_piece(p, 0).filter(|f| f.2 <= NEAR) else {
            return from;
        };
        let (mid, far) = ((p + q) / 2.0, p.distance(q) / 2.0 + NEAR);
        let mut pieces = vec![first];
        let mut best = (f64::INFINITY, p);
        let mut next = 0;
        while let Some(&i) = pieces.get(next) {
            next += 1;
            let at = self.pieces[i].nearest(q);
            if at == q {
                return to;
            }
            if at.distance_squared(q) < best.0 {
                best = (at.distance_squared(q), at);
            }
            for k in &self.doors_of[i] {
                let door = &self.doors[*k as usize];
                let near = DVec2::new(mid.x.clamp(door.from, door.to), door.y);
                let other = if door.above as usize == i {
                    door.below
                } else {
                    door.above
                } as usize;
                if near.distance(mid) <= far && !pieces.contains(&other) {
                    pieces.push(other);
                }
            }
        }
        (best.1 + self.origin).as_vec2()
    }

    /// The pieces within `seen`, in the world.
    pub fn free_places(&self, seen: ember_core::Aabb, take: &mut dyn FnMut([glam::Vec2; 4])) {
        for p in &self.pieces {
            let corners = [
                (p.above[0], p.top),
                (p.above[1], p.top),
                (p.below[1], p.bottom),
                (p.below[0], p.bottom),
            ]
            .map(|(x, y)| (DVec2::new(x, y) + self.origin).as_vec2());
            if super::round(corners).overlaps(&seen) {
                take(corners);
            }
        }
    }

    /// What a search costs, in cells of a grid.
    pub fn work(&self) -> usize {
        self.pieces.len() * 2
    }

    pub fn can_walk(&self, p: glam::Vec2) -> bool {
        self.to_mesh(p)
            .and_then(|p| self.nearest_piece(p, 0))
            .is_some_and(|(.., far)| far <= NEAR)
    }

    pub fn nearest(&self, p: glam::Vec2) -> Option<glam::Vec2> {
        let (_, at, far) = self.nearest_piece(self.to_mesh(p)?, 0)?;
        Some(if far <= NEAR {
            p
        } else {
            (at + self.origin).as_vec2()
        })
    }

    /// How many pieces there are.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.pieces.len()
    }
}

const TOO_MUCH: &str = "too many shapes lie on each other for a mesh: use the Grid mode";

/// The heights to cut at, from `top` to `bottom`: every corner and every
/// crossing. `None` when that is too much work. `all` goes from the top.
fn cuts(all: &[Side], top: f64, bottom: f64) -> Option<Vec<f64>> {
    let mut out: Vec<f64> = all.iter().flat_map(|s| [s.top.y, s.bottom.y]).collect();
    let mut work = 0;
    for (i, a) in all.iter().enumerate() {
        let d = a.bottom - a.top;
        let (left, right) = (a.top.x.min(a.bottom.x), a.top.x.max(a.bottom.x));
        for b in &all[i + 1..] {
            if b.top.y >= a.bottom.y {
                break;
            }
            work += 1;
            if b.top.x.max(b.bottom.x) < left || b.top.x.min(b.bottom.x) > right {
                continue;
            }
            let e = b.bottom - b.top;
            let turn = d.perp_dot(e);
            if turn == 0.0 {
                continue;
            }
            let t = (b.top - a.top).perp_dot(e) / turn;
            let u = (b.top - a.top).perp_dot(d) / turn;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                out.push(a.top.y + d.y * t);
            }
        }
        if work > MAX_WORK || out.len() > MAX_WORK / 16 {
            return None;
        }
    }
    out.retain(|y| (top..=bottom).contains(y));
    out.sort_unstable_by(f64::total_cmp);
    out.dedup_by(|b, a| *b - *a < SAME);
    Some(out)
}

/// Where the shortest way from `a` to `b` goes through the part of a door
/// from `from` to `to`.
fn crossing(a: DVec2, b: DVec2, y: f64, from: f64, to: f64) -> f64 {
    let x = if a.y == y {
        a.x
    } else if b.y == y {
        b.x
    } else {
        a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y))
    };
    x.clamp(from, to)
}

struct Search<'a> {
    mesh: &'a Mesh,
    to: DVec2,
    all: Vec<Seen>,
    /// By the least the whole way can be, then in the order they came.
    open: BinaryHeap<Reverse<(u64, u32)>>,
    /// The shortest way to each end of a door so far.
    shortest: Vec<f64>,
    /// What was seen already, by the end, the door and its part: of two
    /// ways as long as each other one is enough.
    known: HashSet<(u32, u32, bool, u64, u64)>,
}

impl Search<'_> {
    fn add(&mut self, seen: Seen) {
        if seen.to - seen.from < SAME {
            return;
        }
        if seen.end != START {
            let best = &mut self.shortest[seen.end as usize];
            if seen.long > *best + THIN {
                return;
            }
            *best = best.min(seen.long);
            let (from, to) = (seen.from.to_bits(), seen.to.to_bits());
            if !(self.known).insert((seen.end, seen.door, seen.down, from, to)) {
                return;
            }
        }
        // The way on is at least the one over open ground. Where the end is
        // on the side it comes from, as if it were on the other.
        let y = self.mesh.doors[seen.door as usize].y;
        let mut to = self.to;
        if (to.y - y) * (seen.bend.y - y) > 0.0 {
            to.y = 2.0 * y - to.y;
        }
        let through = DVec2::new(crossing(seen.bend, to, y, seen.from, seen.to), y);
        let least = seen.long + seen.bend.distance(through) + through.distance(to);
        // No length is negative: their bits are in their order.
        self.open
            .push(Reverse((least.to_bits(), self.all.len() as u32)));
        self.all.push(seen);
    }

    /// From what `all[i]` sees into `piece`, on to its other doors.
    fn go_on(&mut self, i: u32, piece: usize) {
        let mesh = self.mesh;
        let seen = self.all[i as usize];
        let came = &mesh.doors[seen.door as usize];
        let y = came.y;
        // Where the way may bend: at an end of the door, not where the
        // sight of it ends.
        let bend = |left: bool| {
            let (x, end, at) = if left {
                (came.from, came.ends[0], seen.from)
            } else {
                (came.to, came.ends[1], seen.to)
            };
            let bend = DVec2::new(x, y);
            (at == x).then(|| Seen {
                bend,
                end,
                long: seen.long + seen.bend.distance(bend),
                before: i,
                ..seen
            })
        };
        let (left, right) = (bend(true), bend(false));
        for &d in &mesh.doors_of[piece] {
            if d == seen.door {
                continue;
            }
            let door = &mesh.doors[d as usize];
            let next = |s: Seen, from: f64, to: f64| Seen {
                door: d,
                down: door.above as usize == piece,
                from,
                to,
                ..s
            };
            if door.y == y {
                // Beside the one it came by.
                let side = if door.to <= seen.from { left } else { right };
                if let Some(s) = side {
                    self.add(next(s, door.from, door.to));
                }
                continue;
            }
            if seen.bend.y == y {
                // Along the door: all of the piece is in sight from it.
                let s = if seen.bend.x < seen.from {
                    left
                } else if seen.bend.x > seen.to {
                    right
                } else {
                    Some(Seen { before: i, ..seen })
                };
                if let Some(s) = s {
                    self.add(next(s, door.from, door.to));
                }
                continue;
            }
            let far = (door.y - seen.bend.y) / (y - seen.bend.y);
            // Along a wall it sees the end of the door, whatever the last
            // bits say: the way may have to bend there.
            let sight = |x: f64, end: f64| {
                let x = seen.bend.x + (x - seen.bend.x) * far;
                if (x - end).abs() < THIN { end } else { x }
            };
            let low = sight(seen.from, door.from);
            let high = sight(seen.to, door.to);
            let (from, to) = (door.from.max(low), door.to.min(high));
            self.add(next(Seen { before: i, ..seen }, from, to));
            if let Some(s) = left.filter(|_| door.from < low) {
                self.add(next(s, door.from, door.to.min(low)));
            }
            if let Some(s) = right.filter(|_| door.to > high) {
                self.add(next(s, door.from.max(high), door.to));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::rng::Rng;
    use ember_servers::physics::Shape;
    use glam::Vec2;

    fn square(side: f64) -> Vec<DVec2> {
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(x, y)| DVec2::new(x, y) * side)
            .to_vec()
    }

    /// How deep `p` is in the closed convex line `hull` (any way round).
    fn deep(hull: &[DVec2], p: DVec2) -> f64 {
        let sides = (0..hull.len()).map(|i| {
            let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
            (b - a).normalize().perp_dot(p - a)
        });
        sides.fold(f64::INFINITY, f64::min)
    }

    /// Whether the line goes more than a hair into `hull`.
    fn goes_in(hull: &[DVec2], a: DVec2, b: DVec2) -> bool {
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for i in 0..hull.len() {
            let (p, q) = (hull[i], hull[(i + 1) % hull.len()]);
            let n = (q - p).normalize();
            let (at, end) = (n.perp_dot(a - p) - 1e-3, n.perp_dot(b - p) - 1e-3);
            if at < 0.0 && end < 0.0 {
                return false;
            }
            if at < 0.0 {
                from = from.max(at / (at - end));
            } else if end < 0.0 {
                to = to.min(at / (at - end));
            }
        }
        from < to
    }

    fn some(rng: &mut Rng) -> Blocker {
        let mut at = |a: f32, b: f32| Vec2::new(rng.next_f32_range(a, b), rng.next_f32_range(a, b));
        let (center, half_size) = (at(0.0, 300.0), at(3.0, 40.0));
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
        Blocker::of(&shape, center)
    }

    fn length(way: &[DVec2]) -> f64 {
        way.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// On hundreds of maps the way is as short as the shortest over all
    /// corners in sight of each other, and there is one when that has one.
    #[test]
    fn the_way_is_the_shortest_there_is() {
        let mut rng = Rng::new(5);
        let (mut found, mut none, mut bent) = (0, 0, 0);
        for round in 0..400 {
            let blockers: Vec<Blocker> = (0..1 + round % 36).map(|_| some(&mut rng)).collect();
            let radius = [0.0, 6.0][round % 2];
            let mesh = Mesh::new(DVec2::ZERO, &square(300.0), &blockers, radius).unwrap();
            let wide = (f64::from(radius) - SKIN).max(0.0);
            let hulls: Vec<Vec<DVec2>> = blockers
                .iter()
                .map(|b| grown(b, DVec2::ZERO, wide))
                .collect();
            let inside = |p: DVec2| p.min_element() >= 0.0 && p.max_element() <= 300.0;
            let free = |p: DVec2, by: f64| inside(p) && hulls.iter().all(|h| deep(h, p) <= by);
            let sees = |a: DVec2, b: DVec2| !hulls.iter().any(|h| goes_in(h, a, b));
            // Crossings of two shapes only bend a way inwards: never the
            // shortest.
            let corners: Vec<DVec2> = (hulls.iter().flatten().copied())
                .filter(|p| free(*p, 1e-3))
                .collect();
            for _ in 0..4 {
                let mut at = || {
                    DVec2::new(
                        rng.next_f32_range(0.0, 300.0).into(),
                        rng.next_f32_range(0.0, 300.0).into(),
                    )
                };
                let (a, b) = (at(), at());
                // Not so near to a side that the two may see it differently.
                let clear = |p: DVec2| free(p, -0.05) || !free(p, 0.05);
                if !clear(a) || !clear(b) {
                    continue;
                }
                assert_eq!(
                    mesh.can_walk(a.as_vec2()),
                    free(a, 0.0),
                    "round {round}: {a}"
                );
                if !free(a, 0.0) || !free(b, 0.0) {
                    continue;
                }
                let mut nodes = vec![a, b];
                nodes.extend(&corners);
                let mut far = vec![f64::INFINITY; nodes.len()];
                let mut done = vec![false; nodes.len()];
                far[0] = 0.0;
                while let Some(i) = (0..nodes.len())
                    .filter(|i| !done[*i] && far[*i].is_finite())
                    .min_by(|i, j| far[*i].total_cmp(&far[*j]))
                {
                    done[i] = true;
                    for j in 0..nodes.len() {
                        let d = far[i] + nodes[i].distance(nodes[j]);
                        if d < far[j] && sees(nodes[i], nodes[j]) {
                            far[j] = d;
                        }
                    }
                }
                let way = mesh.path(a.as_vec2(), b.as_vec2(), 0.0, false);
                assert_eq!(way.is_some(), far[1].is_finite(), "round {round}: {a} {b}");
                let Some(way) = way else {
                    none += 1;
                    continue;
                };
                found += 1;
                bent += usize::from(way.len() > 2);
                let way: Vec<DVec2> = way.iter().map(|p| p.as_dvec2()).collect();
                for w in way.windows(2) {
                    assert!(sees(w[0], w[1]), "round {round}: {w:?}");
                    assert!(inside(w[0]) && inside(w[1]));
                }
                let long = length(&way);
                assert!(
                    (long - far[1]).abs() < 0.02,
                    "round {round}: {long} and not {} from {a} to {b}: {way:?}",
                    far[1]
                );
            }
        }
        assert!(
            found > 400 && none > 20 && bent > 200,
            "{found} {none} {bent}"
        );
    }

    /// The pieces cover what is free, once, and nothing else; the outline
    /// may cross itself.
    #[test]
    fn the_pieces_are_what_is_free() {
        let mut rng = Rng::new(9);
        for round in 0..200 {
            let outline: Vec<DVec2> = (0..3 + round % 8)
                .map(|_| {
                    DVec2::new(
                        rng.next_f32_range(0.0, 300.0).into(),
                        rng.next_f32_range(0.0, 300.0).into(),
                    )
                })
                .collect();
            let blockers: Vec<Blocker> = (0..round % 9).map(|_| some(&mut rng)).collect();
            let mesh = Mesh::new(DVec2::ZERO, &outline, &blockers, 4.0).unwrap();
            let hulls: Vec<Vec<DVec2>> = blockers
                .iter()
                .map(|b| grown(b, DVec2::ZERO, 4.0 - SKIN))
                .collect();
            for _ in 0..300 {
                let p = DVec2::new(
                    rng.next_f32_range(-10.0, 310.0).into(),
                    rng.next_f32_range(-10.0, 310.0).into(),
                );
                // Which side of the outline, by counting what is left of it.
                let (mut inside, mut near) = (false, false);
                for (i, a) in outline.iter().enumerate() {
                    let b = outline[(i + 1) % outline.len()];
                    if (a.y > p.y) != (b.y > p.y) {
                        let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                        inside ^= x < p.x;
                    }
                    let e = b - *a;
                    let t = ((p - *a).dot(e) / e.length_squared()).clamp(0.0, 1.0);
                    near |= (*a + e * t).distance(p) < 0.05;
                }
                near |= hulls.iter().any(|h| deep(h, p).abs() < 0.05);
                if near {
                    continue;
                }
                let free = inside && hulls.iter().all(|h| deep(h, p) < 0.0);
                let holds = mesh.pieces.iter().filter(|q| q.nearest(p) == p).count();
                assert_eq!(holds, usize::from(free), "round {round} {p}");
            }
        }
    }

    /// Ways of the same length round many shapes the same do not multiply.
    #[test]
    fn a_field_of_equal_shapes_is_no_trap() {
        let shape = Shape::Aabb {
            half_size: Vec2::splat(10.0),
        };
        let blockers: Vec<Blocker> = (0..400)
            .map(|i| {
                let at = Vec2::new((i % 20) as f32, (i / 20) as f32) * 40.0 + 30.0;
                Blocker::of(&shape, at)
            })
            .collect();
        let mesh = Mesh::new(DVec2::ZERO, &square(820.0), &blockers, 4.0).unwrap();
        assert!(mesh.len() < 2000, "{}", mesh.len());
        let way = mesh.path(Vec2::splat(5.0), Vec2::splat(815.0), 0.0, false);
        let way: Vec<DVec2> = way.unwrap().iter().map(|p| p.as_dvec2()).collect();
        assert!(length(&way) < 1250.0, "{}", length(&way));
    }
}
