//! Why there is no way (ADR-165): over cells, which nodes close it, and how
//! wide the widest gap is. For a tool that asks once: it looks at every cell
//! and every shape.

use super::{Blocker, SKIN};
use crate::NodeId;
use glam::{DVec2, Vec2};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Who closes a cell, by its number among the nodes; or one of these.
const OPEN: u32 = u32::MAX;
/// More than one node, or no node at all.
const MANY: u32 = u32::MAX - 1;
/// The most nodes that are named.
const MOST: usize = 8;

/// What to look at.
pub(crate) struct Cells {
    pub origin: DVec2,
    pub cell: f64,
    pub columns: usize,
    pub rows: usize,
    /// By cell: closed by something that is no node.
    pub outside: Vec<bool>,
}

pub(crate) struct Found {
    pub blockers: Vec<(NodeId, Vec2)>,
    pub alone: bool,
    pub gap: Option<(Vec2, f32)>,
}

impl Cells {
    fn middle(&self, i: usize) -> DVec2 {
        let at = DVec2::new((i % self.columns) as f64, (i / self.columns) as f64);
        self.origin + (at + 0.5) * self.cell
    }

    fn beside(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y) = (i % self.columns, i / self.columns);
        let (right, down) = (x + 1 < self.columns, y + 1 < self.rows);
        let columns = self.columns;
        [
            right.then_some(i + 1),
            down.then_some(i + columns),
            (x > 0).then(|| i - 1),
            (y > 0).then(|| i - columns),
        ]
        .into_iter()
        .flatten()
    }

    /// The cells near `b`: columns, rows.
    fn near(&self, b: &Blocker, radius: f64) -> [std::ops::Range<usize>; 2] {
        let bounds = b.bounds();
        let span = |low: f32, high: f32, from: f64, n: usize| {
            let at = |v: f64| (v - from) / self.cell;
            let low = at(f64::from(low) - radius).max(0.0) as usize;
            let high = at(f64::from(high) + radius).ceil().max(0.0) as usize;
            low.min(n)..high.min(n)
        };
        let (min, max) = (bounds.min, bounds.max);
        [
            span(min.x, max.x, self.origin.x, self.columns),
            span(min.y, max.y, self.origin.y, self.rows),
        ]
    }

    /// The open cell nearest to `p`.
    fn open_near(&self, p: Vec2, owner: &[u32]) -> Option<usize> {
        let p = p.as_dvec2();
        let open = (0..owner.len()).filter(|i| owner[*i] == OPEN);
        let far = |i: usize| self.middle(i).distance_squared(p);
        open.min_by(|a, b| far(*a).total_cmp(&far(*b)))
    }

    /// The cheapest way between two cells; `None` for a cell costs too much.
    fn way(&self, from: usize, to: usize, cost: impl Fn(usize) -> Option<u64>) -> Vec<usize> {
        let mut best = vec![(u64::MAX, usize::MAX); self.outside.len()];
        let mut heap = BinaryHeap::from([Reverse((0, from))]);
        best[from].0 = 0;
        while let Some(Reverse((far, i))) = heap.pop() {
            if i == to {
                break;
            }
            if far > best[i].0 {
                continue;
            }
            for j in self.beside(i) {
                let Some(cost) = cost(j) else { continue };
                if far + cost < best[j].0 {
                    best[j] = (far + cost, i);
                    heap.push(Reverse((far + cost, j)));
                }
            }
        }
        let back = std::iter::successors(Some(to), |i| {
            Some(best[*i].1).filter(|before| *before != usize::MAX)
        });
        let mut way: Vec<usize> = back.collect();
        way.reverse();
        way
    }

    /// Which of `nodes` close the way between two places for what keeps
    /// `radius` away from them.
    pub fn why(
        &self,
        nodes: &[NodeId],
        blockers: &[(u32, Blocker)],
        radius: f32,
        (from, to): (Vec2, Vec2),
    ) -> Found {
        let radius = f64::from(radius);
        let count = self.outside.len();
        let mut owner: Vec<u32> = (self.outside.iter())
            .map(|closed| if *closed { MANY } else { OPEN })
            .collect();
        // How far the nearest thing is, where that is less than `radius`.
        let mut room = vec![radius; count];
        for (node, b) in blockers {
            let [columns, rows] = self.near(b, radius);
            for i in rows.flat_map(|y| columns.clone().map(move |x| y * self.columns + x)) {
                let far = b.distance(self.middle(i));
                if far < radius - SKIN {
                    room[i] = room[i].min(far);
                    if owner[i] != *node {
                        owner[i] = if owner[i] == OPEN { *node } else { MANY };
                    }
                }
            }
        }
        let mut found = Found {
            blockers: Vec::new(),
            alone: false,
            gap: None,
        };
        let ends = (self.open_near(from, &owner)).zip(self.open_near(to, &owner));
        let Some((start, goal)) = ends else {
            return found;
        };

        // Without which one node would the two hang together?
        let mut same: Vec<u32> = (0..count as u32).collect();
        for i in (0..count).filter(|i| owner[*i] == OPEN) {
            for j in self.beside(i).filter(|j| owner[*j] == OPEN) {
                join(&mut same, i, j);
            }
        }
        // The part an open cell is in, by its first cell.
        let part: Vec<usize> = (0..count).map(|i| root(&mut same, i)).collect();
        if part[start] == part[goal] {
            return found;
        }
        let mut cells: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for (i, owner) in owner.iter().enumerate() {
            if let Some(cells) = cells.get_mut(*owner as usize) {
                cells.push(i);
            }
        }
        let mut alone: Vec<(usize, u32)> = Vec::new();
        for (i, part) in part.iter().enumerate() {
            same[i] = *part as u32;
        }
        let mut joined = Vec::new();
        for (k, mine) in cells.iter().enumerate() {
            for &i in mine {
                for j in self.beside(i) {
                    if owner[j] == OPEN || owner[j] == k as u32 {
                        join(&mut same, i, part[j]);
                        joined.extend([i, part[j]]);
                    }
                }
            }
            if root(&mut same, part[start]) == root(&mut same, part[goal]) {
                alone.push((mine.len(), k as u32));
            }
            for i in joined.drain(..) {
                same[i] = i as u32;
            }
        }
        // The smallest first: a door, not the wall it is in.
        alone.sort_unstable();
        found.alone = !alone.is_empty();
        for (_, k) in alone.into_iter().take(MOST) {
            let way = self.way(start, goal, |i| match owner[i] {
                OPEN => Some(1),
                o if o == k => Some(1000),
                _ => None,
            });
            let inside: Vec<usize> = way.into_iter().filter(|i| owner[*i] == k).collect();
            if let Some(i) = inside.get(inside.len() / 2) {
                let at = self.middle(*i).as_vec2();
                found.blockers.push((nodes[k as usize], at));
            }
        }
        if !found.alone {
            // All those on the way that goes through the least of them.
            let way = self.way(start, goal, |i| {
                (!self.outside[i]).then(|| if owner[i] == OPEN { 1 } else { 1000 })
            });
            for i in way.into_iter().filter(|i| owner[*i] != OPEN) {
                let p = self.middle(i);
                for (node, b) in blockers {
                    let id = nodes[*node as usize];
                    let known = found.blockers.iter().any(|(n, _)| *n == id);
                    if !known && found.blockers.len() < MOST && b.distance(p) < radius - SKIN {
                        found.blockers.push((id, p.as_vec2()));
                    }
                }
            }
        }
        found.gap = self.widest(start, goal, &room);
        found
    }

    /// The narrowest place of the widest way, and how near to it things are.
    fn widest(&self, start: usize, goal: usize, room: &[f64]) -> Option<(Vec2, f32)> {
        // Whole numbers order them: thousandths of a pixel.
        let wide = |i: usize| (room[i] * 1000.0) as i64;
        let mut best = vec![(i64::MIN, start); room.len()];
        let mut heap = BinaryHeap::from([(wide(start), Reverse(start))]);
        best[start] = (wide(start), start);
        while let Some((least, Reverse(i))) = heap.pop() {
            if i == goal {
                let at = self.middle(best[i].1).as_vec2();
                return (least > 0).then_some((at, least as f32 / 1000.0));
            }
            if least < best[i].0 {
                continue;
            }
            for j in self.beside(i).filter(|j| !self.outside[*j]) {
                let (least, at) = if wide(j) < least {
                    (wide(j), j)
                } else {
                    (least, best[i].1)
                };
                if least > best[j].0 {
                    best[j] = (least, at);
                    heap.push((least, Reverse(j)));
                }
            }
        }
        None
    }
}

/// The first of those that hang together with `i`.
fn root(same: &mut [u32], mut i: usize) -> usize {
    while same[i] as usize != i {
        same[i] = same[same[i] as usize];
        i = same[i] as usize;
    }
    i
}

fn join(same: &mut [u32], i: usize, j: usize) {
    let (a, b) = (root(same, i), root(same, j));
    same[a.max(b)] = a.min(b) as u32;
}
