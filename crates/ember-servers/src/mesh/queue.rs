//! Sprites gathered into as few draw calls as the picture allows (v0.5
//! Q10, ADR-126).
//!
//! A renderer draws the order it is given and starts a new draw call
//! whenever the texture changes, so sprites of two textures taking
//! turns (a tree, then a rock, then a tree…) cost a draw call each. The
//! queue keeps a frame's sprites until something else is drawn, and
//! puts each one into the latest batch of its kind that it can join
//! without changing the picture: a sprite may move before the sprites
//! drawn between that batch and it only if it overlaps none of them.
//! Two sprites that do not overlap cover no pixel in common, so the
//! order between them shows nowhere.
//!
//! The overlap test is exact for the quads (separating axes), with a
//! small margin for the rounding between these corners and the GPU's;
//! quads are found through a grid over the surface.

/// What a batch draws with: its texture, and the turn and scale of the
/// model matrix its sprites share (`None`: drawn as they are). Sprites
/// join only a batch of their own kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kind {
    pub texture: u64,
    pub turn: Option<[f32; 4]>,
}

/// A sprite's corners where it lands, in surface units.
pub type Quad = [(f32, f32); 4];

/// How close two quads may come and still count as apart, in surface
/// units: more than the corners here and the GPU's differ by.
pub const MARGIN: f32 = 0.05;

/// A grid cell's side, in surface units.
const CELL: f32 = 32.0;

/// How many batches back a sprite looks for one of its kind.
const WINDOW: usize = 64;

/// One draw call to be: its kind and the sprites in it, by index.
#[derive(Debug, Default)]
pub struct Batch {
    pub kind: Option<Kind>,
    pub sprites: Vec<u32>,
}

/// The queue: sprites in the order they came, their batches, and the
/// grid that finds what a quad may overlap.
pub struct Queue<T> {
    /// Each sprite: what the caller draws it with, its quad, its batch.
    items: Vec<(T, Quad, u32)>,
    batches: Vec<Batch>,
    /// Batches emptied by `clear`, kept for their memory.
    spare: Vec<Batch>,
    cells: Vec<Vec<u32>>,
    columns: usize,
    rows: usize,
    /// How many items are in the grid: it is filled only when a sprite
    /// looks past the newest batch, so a frame of one texture pays
    /// nothing for it.
    indexed: usize,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            batches: Vec::new(),
            spare: Vec::new(),
            cells: Vec::new(),
            columns: 1,
            rows: 1,
            indexed: 0,
        }
    }
}

impl<T> Queue<T> {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Queue a sprite of `kind` landing on `quad`, on a surface of
    /// `width` × `height` units.
    pub fn push(&mut self, kind: Kind, quad: Quad, item: T, width: f32, height: f32) {
        if self.items.is_empty() {
            self.reset_grid(width, height);
        }
        let index = self.items.len() as u32;
        // The latest batch of this kind, a few batches back at most.
        let newest = self.batches.len();
        let found = (newest.saturating_sub(WINDOW)..newest)
            .rev()
            .find(|&b| self.batches[b].kind == Some(kind));
        // It may join that batch only if it overlaps nothing drawn after:
        // nothing to check when it is the newest.
        if found.is_some_and(|b| b + 1 < newest) {
            self.index();
        }
        let (c0, r0, c1, r1) = self.cells_of(&quad);
        let joins = found.filter(|&b| {
            if b + 1 == newest {
                return true;
            }
            let mut clear = true;
            'cells: for r in r0..=r1 {
                for c in c0..=c1 {
                    for &other in &self.cells[r * self.columns + c] {
                        let (_, q, batch) = &self.items[other as usize];
                        if *batch as usize > b && overlap(&quad, q) {
                            clear = false;
                            break 'cells;
                        }
                    }
                }
            }
            clear
        });
        let batch = match joins {
            Some(b) => b,
            None => {
                let mut fresh = self.spare.pop().unwrap_or_default();
                fresh.kind = Some(kind);
                self.batches.push(fresh);
                self.batches.len() - 1
            }
        };
        self.batches[batch].sprites.push(index);
        self.items.push((item, quad, batch as u32));
    }

    /// Put the items not in the grid yet into it.
    fn index(&mut self) {
        for i in self.indexed..self.items.len() {
            let (c0, r0, c1, r1) = self.cells_of(&self.items[i].1);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    self.cells[r * self.columns + c].push(i as u32);
                }
            }
        }
        self.indexed = self.items.len();
    }

    /// The batches in drawing order, each with its sprites in theirs.
    pub fn batches(&self) -> impl Iterator<Item = (Kind, impl Iterator<Item = &T>)> {
        self.batches.iter().filter_map(|b| {
            let kind = b.kind?;
            Some((kind, b.sprites.iter().map(|&i| &self.items[i as usize].0)))
        })
    }

    /// How many batches (draw calls, at most) the queue holds.
    #[cfg(test)]
    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    /// Empty the queue, keeping its memory.
    pub fn clear(&mut self) {
        self.items.clear();
        for mut b in self.batches.drain(..) {
            b.sprites.clear();
            b.kind = None;
            self.spare.push(b);
        }
        if self.indexed > 0 {
            for cell in &mut self.cells {
                cell.clear();
            }
        }
        self.indexed = 0;
    }

    fn reset_grid(&mut self, width: f32, height: f32) {
        let count = |v: f32| {
            if v.is_finite() && v > 0.0 {
                ((v / CELL).ceil() as usize).clamp(1, 512)
            } else {
                1
            }
        };
        self.columns = count(width);
        self.rows = count(height);
        let n = self.columns * self.rows;
        if self.cells.len() < n {
            self.cells.resize_with(n, Vec::new);
        }
    }

    /// The cells a quad's box covers: first and last column and row,
    /// what lies outside the surface in the cells at its edge.
    fn cells_of(&self, quad: &Quad) -> (usize, usize, usize, usize) {
        let (x0, y0, x1, y1) = bounds(quad);
        let cell = |v: f32, n: usize| ((v / CELL).floor().max(0.0) as usize).min(n - 1);
        if quad.iter().any(|(x, y)| !(x.is_finite() && y.is_finite())) {
            return (0, 0, self.columns - 1, self.rows - 1);
        }
        let (c0, c1) = (
            cell(x0 - MARGIN, self.columns),
            cell(x1 + MARGIN, self.columns),
        );
        let (r0, r1) = (cell(y0 - MARGIN, self.rows), cell(y1 + MARGIN, self.rows));
        (c0, r0, c1, r1)
    }
}

/// Whether two convex quads come closer than [`MARGIN`]: no edge of
/// either separates them (a NaN corner counts as overlapping).
pub fn overlap(a: &Quad, b: &Quad) -> bool {
    let bad = |q: &Quad| q.iter().any(|(x, y)| !(x.is_finite() && y.is_finite()));
    if bad(a) || bad(b) {
        return true;
    }
    // Boxes apart first: most quads a grid cell gives are.
    let (ab, bb) = (bounds(a), bounds(b));
    if ab.2 + MARGIN < bb.0 || bb.2 + MARGIN < ab.0 || ab.3 + MARGIN < bb.1 || bb.3 + MARGIN < ab.1
    {
        return false;
    }
    !(separated_by_edges(a, b) || separated_by_edges(b, a))
}

/// A quad's box: least x and y, greatest x and y.
fn bounds(q: &Quad) -> (f32, f32, f32, f32) {
    q.iter().fold(
        (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
        |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    )
}

/// Whether one of `a`'s edge directions separates the two.
fn separated_by_edges(a: &Quad, b: &Quad) -> bool {
    for i in 0..4 {
        let (x0, y0) = a[i];
        let (x1, y1) = a[(i + 1) % 4];
        // The edge's normal, not made unit length: the margin is.
        let (nx, ny) = (y0 - y1, x1 - x0);
        let len = (nx * nx + ny * ny).sqrt();
        if len.is_nan() || len <= 0.0 {
            continue; // a corner repeated: no edge here
        }
        let margin = MARGIN * len;
        let span = |q: &Quad| {
            q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &(x, y)| {
                let d = x * nx + y * ny;
                (lo.min(d), hi.max(d))
            })
        };
        let ((a0, a1), (b0, b1)) = (span(a), span(b));
        if a1 + margin < b0 || b1 + margin < a0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, y: f32, side: f32) -> Quad {
        [(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
    }

    fn turned(cx: f32, cy: f32, half: f32, angle: f32) -> Quad {
        let (s, c) = angle.sin_cos();
        let corner = |dx: f32, dy: f32| (cx + dx * c - dy * s, cy + dx * s + dy * c);
        [
            corner(-half, -half),
            corner(half, -half),
            corner(half, half),
            corner(-half, half),
        ]
    }

    const A: Kind = Kind {
        texture: 1,
        turn: None,
    };
    const B: Kind = Kind {
        texture: 2,
        turn: None,
    };

    fn order(q: &Queue<&'static str>) -> Vec<Vec<&'static str>> {
        q.batches().map(|(_, s)| s.copied().collect()).collect()
    }

    #[test]
    fn quads_apart_do_not_overlap_and_touching_ones_do() {
        assert!(!overlap(&square(0.0, 0.0, 10.0), &square(11.0, 0.0, 10.0)));
        assert!(overlap(&square(0.0, 0.0, 10.0), &square(10.0, 0.0, 10.0)));
        assert!(overlap(&square(0.0, 0.0, 10.0), &square(5.0, 5.0, 10.0)));
        assert!(
            overlap(&square(0.0, 0.0, 10.0), &square(2.0, 2.0, 2.0)),
            "inside"
        );
        // Their boxes overlap, the turned squares do not.
        let a = turned(0.0, 0.0, 5.0, 0.785);
        let b = turned(11.0, 0.0, 3.0, 0.3);
        assert!(!overlap(&a, &b));
        assert!(overlap(&a, &turned(8.0, 0.0, 3.0, 0.0)));
        let nan = [(f32::NAN, 0.0); 4];
        assert!(overlap(&nan, &square(0.0, 0.0, 1.0)));
    }

    #[test]
    fn sprites_apart_gather_by_texture() {
        let mut q = Queue::default();
        // a b a b in a row, none touching: two batches.
        for (i, (kind, name)) in [(A, "a1"), (B, "b1"), (A, "a2"), (B, "b2")]
            .into_iter()
            .enumerate()
        {
            q.push(kind, square(i as f32 * 20.0, 0.0, 10.0), name, 960.0, 540.0);
        }
        assert_eq!(order(&q), vec![vec!["a1", "a2"], vec!["b1", "b2"]]);
        assert_eq!(q.batch_count(), 2);
    }

    #[test]
    fn a_sprite_over_one_drawn_before_it_keeps_its_place() {
        let mut q = Queue::default();
        q.push(A, square(0.0, 0.0, 10.0), "a1", 960.0, 540.0);
        q.push(B, square(100.0, 0.0, 10.0), "b1", 960.0, 540.0);
        // Over b1: it may not move before it.
        q.push(A, square(105.0, 0.0, 10.0), "a2", 960.0, 540.0);
        assert_eq!(order(&q), vec![vec!["a1"], vec!["b1"], vec!["a2"]]);
        // Over nothing drawn after a2's batch: it joins a2.
        q.push(A, square(300.0, 0.0, 10.0), "a3", 960.0, 540.0);
        assert_eq!(order(&q), vec![vec!["a1"], vec!["b1"], vec!["a2", "a3"]]);
    }

    #[test]
    fn kinds_differ_by_their_turn_too() {
        let mut q = Queue::default();
        let turned_a = Kind {
            texture: 1,
            turn: Some([0.0, 1.0, -1.0, 0.0]),
        };
        q.push(A, square(0.0, 0.0, 10.0), "a", 960.0, 540.0);
        q.push(turned_a, square(20.0, 0.0, 10.0), "t", 960.0, 540.0);
        assert_eq!(q.batch_count(), 2);
    }

    #[test]
    fn far_off_the_surface_still_checks_its_neighbours() {
        let mut q = Queue::default();
        q.push(A, square(-500.0, -500.0, 10.0), "a1", 100.0, 100.0);
        q.push(B, square(-495.0, -495.0, 10.0), "b1", 100.0, 100.0);
        q.push(A, square(-490.0, -490.0, 10.0), "a2", 100.0, 100.0);
        assert_eq!(q.batch_count(), 3, "a2 is over b1");
    }

    #[test]
    fn clearing_keeps_nothing_but_memory() {
        let mut q = Queue::default();
        q.push(A, square(0.0, 0.0, 10.0), "a", 960.0, 540.0);
        q.clear();
        assert!(q.is_empty());
        assert_eq!(q.batch_count(), 0);
        q.push(B, square(0.0, 0.0, 10.0), "b", 960.0, 540.0);
        assert_eq!(order(&q), vec![vec!["b"]]);
    }

    #[test]
    fn a_batch_further_back_than_the_window_is_not_joined() {
        let mut q = Queue::default();
        q.push(A, square(0.0, 0.0, 1.0), "a", 2000.0, 100.0);
        for i in 0..WINDOW {
            let kind = Kind {
                texture: 10 + i as u64,
                turn: None,
            };
            q.push(
                kind,
                square(10.0 + i as f32 * 3.0, 0.0, 1.0),
                "x",
                2000.0,
                100.0,
            );
        }
        q.push(A, square(1500.0, 0.0, 1.0), "a", 2000.0, 100.0);
        assert_eq!(q.batch_count(), WINDOW + 2);
    }

    /// The `perf/sprites` case: a grid under a turned parent, textures
    /// taking turns every ten sprites. Its flames overlap the stones
    /// beside them, so most runs keep their own batch; smaller flames
    /// overlap nothing and the grid is two batches.
    fn grid(flame_half: f32) -> usize {
        let mut q: Queue<u32> = Queue::default();
        let (s, c) = 0.3f32.sin_cos();
        for i in 0..4000u32 {
            let stone = (i / 10) % 2 == 0;
            let half = if stone { 9.6 } else { flame_half };
            let (fx, fy) = (
                (i % 80) as f32 * 14.0 - 553.0,
                (i / 80) as f32 * 14.0 - 343.0,
            );
            let corner = |dx: f32, dy: f32| {
                let (x, y) = (fx + dx, fy + dy);
                (480.0 + x * c - y * s, 270.0 + x * s + y * c)
            };
            let quad = [
                corner(-half, -half),
                corner(half, -half),
                corner(half, half),
                corner(-half, half),
            ];
            let kind = Kind {
                texture: if stone { 1 } else { 2 },
                turn: Some([c, s, -s, c]),
            };
            q.push(kind, quad, i, 960.0, 540.0);
        }
        q.batch_count()
    }

    #[test]
    fn a_turned_grid_gathers_what_does_not_overlap() {
        assert_eq!(grid(3.2), 2);
        let overlapping = grid(8.0);
        assert!(overlapping > 200 && overlapping < 400, "{overlapping}");
    }
}
