//! Grains: a great many small round bodies, all of one size (ADR-154).
//!
//! [`crate::ember::PhysicsWorld`] is made for thousands of bodies of any
//! form. This is for a hundred thousand of one: sand, corn, beads. A grain
//! has a place, a speed and a mass; it falls, piles up at a slope, runs
//! through a gap, and pushes the bodies it meets, which push back. It does
//! not turn, and nothing is kept per contact.
//!
//! **How.** Each step is cut in sub-steps. In one, gravity pulls, the heap
//! as a whole answers with pressure and friction (`bulk.rs`), every grain
//! moves on by its speed, grains are sorted into cells one grain wide,
//! overlaps are pushed apart, solids push the grains out, and what a grain
//! moved in all becomes its speed (position-based dynamics). An overlap
//! that was there when the sub-step began is undone without making speed: a
//! heap throws nothing.
//!
//! **Threads.** The cells lie in upright stripes, a stripe's grains side by
//! side in memory. Each stripe is solved by itself, then every other seam
//! between two of them, then the seams left. The stripes do not depend on
//! how many threads there are, so the same calls give the same grains on
//! every machine. A page has one thread.

mod bulk;

use crate::math_functions::compute_cos_sin;
use bulk::Bulk;

/// Cells a stripe is wide.
const STRIPE: usize = 16;
/// The most cells there are: a wider area gets no grains.
const MOST_CELLS: usize = 4_000_000;
/// A grain that lies still is not moved out of an overlap of less than this
/// part of its width: a heap would slowly run flat.
const LEFT_ALONE: f32 = 0.15;
/// What a grain that touches another keeps of its speed in one sub-step.
const TOUCHING_KEEPS: f32 = 0.995;
/// The furthest a grain goes in one sub-step, in its own widths.
const FURTHEST: f32 = 3.0;

type V = [f32; 2];

/// What all the grains of one [`Grains`] have in common. Metres,
/// kilograms, seconds; y goes down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainSettings {
    pub radius: f32,
    /// Kilograms per square metre.
    pub density: f32,
    /// 0 runs like water, 0.6 piles up like sand.
    pub friction: f32,
    /// The share of its speed a grain loses in a second.
    pub drag: f32,
    /// More keep fast grains and thin solids apart, and take as much longer.
    pub sub_steps: u32,
    /// Where grains live. One that leaves is gone.
    pub min: V,
    pub max: V,
}

impl Default for GrainSettings {
    fn default() -> Self {
        Self {
            radius: 0.05,
            density: 1.0,
            friction: 0.5,
            drag: 0.05,
            sub_steps: 1,
            min: [-20.0, -20.0],
            max: [20.0, 20.0],
        }
    }
}

/// Something grains do not go through, as it is at the step's end. Its form
/// is that of its [`Solid`]s.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Body {
    /// What it turns about.
    pub centre: V,
    pub velocity: V,
    /// Radians per second.
    pub spin: f32,
    /// One by its mass, and by its inertia: 0 for what does not give way,
    /// being fixed or held by something else. It is told of the push all
    /// the same.
    pub per_mass: f32,
    pub per_inertia: f32,
}

/// A convex piece of a [`Body`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Solid {
    /// Which of the bodies it is of.
    pub body: usize,
    /// One point is a circle, two a stick, more a convex polygon (either
    /// way round).
    pub points: Vec<V>,
    /// The points grown by this.
    pub radius: f32,
    pub friction: f32,
}

/// What the grains did to a [`Body`] in one step: a push, and a twist
/// about its centre.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reaction {
    pub impulse: V,
    pub twist: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    at: V,
    /// Where it was when the sub-step began, less the overlaps it had.
    old: V,
    /// Where it really was.
    from: V,
    speed: V,
    touched: bool,
    /// The caller's own number (a colour).
    tag: u32,
}

/// See the module.
#[derive(Debug, Clone, Default)]
pub struct Grains {
    pub settings: GrainSettings,
    grains: Vec<Grain>,
    sorted: Vec<Grain>,
    cell_of: Vec<u32>,
    /// Where each cell's grains begin, and one more.
    starts: Vec<u32>,
    /// Which way the last pass went along a row: they take turns, or piles
    /// would creep to one side.
    leftward: bool,
    bulk: Bulk,
}

/// How the cells lie.
#[derive(Debug, Clone, Copy)]
struct Grid {
    min: V,
    per_metre: f32,
    cols: usize,
    rows: usize,
    stripes: usize,
}

impl Grid {
    fn of(s: &GrainSettings) -> Option<Self> {
        let wide = s.radius * 2.0;
        let (w, h) = (s.max[0] - s.min[0], s.max[1] - s.min[1]);
        let right = |x: f32| x.is_finite() && x > 0.0;
        if !right(wide) || !right(w) || !right(h) {
            return None;
        }
        let (cols, rows) = ((w / wide).ceil(), (h / wide).ceil());
        if cols * rows > MOST_CELLS as f32 {
            return None;
        }
        let stripes = (cols as usize).max(1).div_ceil(STRIPE);
        Some(Self {
            min: s.min,
            per_metre: 1.0 / wide,
            cols: stripes * STRIPE,
            rows: (rows as usize).max(1),
            stripes,
        })
    }

    fn cells(&self) -> usize {
        self.cols * self.rows
    }

    fn col(&self, x: f32) -> usize {
        // A float that is no index is brought to an edge by `as`.
        (((x - self.min[0]) * self.per_metre) as usize).min(self.cols - 1)
    }

    fn row(&self, y: f32) -> usize {
        (((y - self.min[1]) * self.per_metre) as usize).min(self.rows - 1)
    }

    /// A stripe's cells follow each other, row by row.
    fn cell(&self, col: usize, row: usize) -> usize {
        (col / STRIPE) * STRIPE * self.rows + row * STRIPE + col % STRIPE
    }
}

impl Grains {
    pub fn new(settings: GrainSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    pub fn len(&self) -> usize {
        self.grains.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grains.is_empty()
    }

    pub fn clear(&mut self) {
        self.grains.clear();
    }

    /// Put one grain in. The order of grains changes with every step.
    pub fn add(&mut self, at: V, speed: V, tag: u32) {
        self.grains.push(Grain {
            at,
            old: at,
            from: at,
            speed,
            touched: false,
            tag,
        });
    }

    /// Every grain's place, speed and tag.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (V, V, u32)> + '_ {
        self.grains.iter().map(|g| (g.at, g.speed, g.tag))
    }

    /// Change the speed of each grain, given its place.
    pub fn push(&mut self, mut f: impl FnMut(V, &mut V)) {
        for g in &mut self.grains {
            f(g.at, &mut g.speed);
        }
    }

    /// Keep the grains `f` says, given place and tag.
    pub fn retain(&mut self, mut f: impl FnMut(V, u32) -> bool) {
        self.grains.retain(|g| f(g.at, g.tag));
    }

    /// Move everything on by `dt` seconds among `solids`, the pieces of
    /// `bodies`. What the grains did to each body is in `reactions`, in the
    /// same order; its speed is not changed.
    pub fn step(
        &mut self,
        dt: f32,
        gravity: V,
        bodies: &[Body],
        solids: &[Solid],
        reactions: &mut Vec<Reaction>,
    ) {
        reactions.clear();
        reactions.resize(bodies.len(), Reaction::default());
        let Some(grid) = Grid::of(&self.settings) else {
            self.grains.clear();
            return;
        };
        if self.grains.is_empty() || dt.is_nan() || dt <= 0.0 {
            return;
        }
        // Later ones that leave are dropped when they are sorted.
        let s = self.settings;
        self.grains.retain(|g| within(g.at, s.min, s.max));
        let steps = s.sub_steps.clamp(1, 16);
        let h = dt / steps as f32;
        // They answer to the grains from one sub-step to the next, or a
        // light one would be kicked by a heavy heap.
        let mut now: Vec<Pushed> = (bodies.iter())
            .map(|b| Pushed {
                body: *b,
                sum: Reaction::default(),
            })
            .collect();
        for n in 1..=steps {
            let left = dt - h * n as f32;
            for (now, b) in now.iter_mut().zip(bodies) {
                now.body.centre = [
                    b.centre[0] - b.velocity[0] * left,
                    b.centre[1] - b.velocity[1] * left,
                ];
            }
            let solids: Vec<Placed> = (solids.iter())
                .filter_map(|s| Some(Placed::of(s, bodies.get(s.body)?, left)))
                .collect();
            self.sub_step(h, gravity, &grid, &mut now, &solids);
        }
        for (r, now) in reactions.iter_mut().zip(&now) {
            *r = now.sum;
        }
    }

    fn sub_step(
        &mut self,
        h: f32,
        gravity: V,
        grid: &Grid,
        bodies: &mut [Pushed],
        solids: &[Placed],
    ) {
        let s = self.settings;
        let wide = s.radius * 2.0;
        let keep = (1.0 - s.drag * h).clamp(0.0, 1.0);
        let most = FURTHEST * wide;
        let mass = s.density * std::f32::consts::PI * s.radius * s.radius;
        // 1. Gravity, and what the heap makes of it.
        let share = self.grains.len().div_ceil(threads() * 2).max(4096);
        each(self.grains.chunks_mut(share), |grains| {
            for g in grains {
                g.speed[0] = (g.speed[0] + gravity[0] * h) * keep;
                g.speed[1] = (g.speed[1] + gravity[1] * h) * keep;
            }
        });
        let cells = (grid.cols, grid.rows);
        let weight = mass * length(gravity) * h;
        (self.bulk).correct(&mut self.grains, &s, cells, solids, bodies, mass, weight, h);
        // 2. On by its speed, and which cell that is.
        self.cell_of.resize(self.grains.len(), 0);
        let jobs = self
            .grains
            .chunks_mut(share)
            .zip(self.cell_of.chunks_mut(share));
        each(jobs, |(grains, cells)| {
            for (g, cell) in grains.iter_mut().zip(cells) {
                let d = capped([g.speed[0] * h, g.speed[1] * h], most);
                g.old = g.at;
                g.from = g.at;
                g.touched = false;
                g.at = [g.at[0] + d[0], g.at[1] + d[1]];
                *cell = if within(g.at, s.min, s.max) {
                    grid.cell(grid.col(g.at[0]), grid.row(g.at[1])) as u32
                } else {
                    GONE
                };
            }
        });
        self.sort(grid);
        // 3. Apart: each stripe, then the seams between them.
        self.leftward = !self.leftward;
        let (starts, leftward) = (&self.starts, self.leftward);
        let friction = s.friction;
        let jobs = by_stripes(&mut self.grains, starts, grid, 0, 1);
        each(jobs, |job| {
            solve(job, starts, grid, wide, friction, leftward)
        });
        for first in [0, 1] {
            let jobs = by_stripes(&mut self.grains, starts, grid, first, 2);
            each(jobs, |job| seam(job, starts, grid, wide, friction));
        }
        // 4. Out of the solids, each stripe by itself, and speeds.
        let out = SolidPass {
            bodies,
            bulk: &self.bulk,
            starts,
            grid,
            settings: &s,
            mass,
            h,
        };
        // One slower than this lies still. Less than what gravity adds in a
        // sub-step: nothing hangs in the air.
        let pull = length(gravity) * h;
        let stays = friction.sqrt().min(0.9) * pull;
        let sums = std::sync::Mutex::new(Vec::new());
        let jobs = by_stripes(&mut self.grains, starts, grid, 0, 1);
        each(jobs, |mut job| {
            let mut done = Vec::new();
            for solid in solids {
                let sum = out.push_out(solid, &mut job);
                if sum != Reaction::default() {
                    done.push((solid.body, sum));
                }
            }
            if !done.is_empty() {
                sums.lock().unwrap().push((job.first, done));
            }
            for g in job.grains.iter_mut() {
                let k = if g.touched { TOUCHING_KEEPS } else { 1.0 } / h;
                g.speed = [(g.at[0] - g.old[0]) * k, (g.at[1] - g.old[1]) * k];
                if g.touched && length(g.speed) < stays {
                    let made_room = [g.old[0] - g.from[0], g.old[1] - g.from[1]];
                    let lies = length(made_room) < wide * LEFT_ALONE;
                    (g.at, g.speed) = (if lies { g.from } else { g.old }, [0.0; 2]);
                }
            }
        });
        // Summed in the stripes' order: floats add up differently in another.
        let mut sums = sums.into_inner().unwrap();
        sums.sort_unstable_by_key(|d| d.0);
        for (i, r) in sums.into_iter().flat_map(|d| d.1) {
            let b = &mut bodies[i];
            b.push(r.impulse, b.body.centre);
            b.twist(r.twist);
        }
    }

    /// A counting sort by cell, without those that are gone.
    fn sort(&mut self, grid: &Grid) {
        self.starts.clear();
        self.starts.resize(grid.cells() + 1, 0);
        for c in &self.cell_of {
            if *c != GONE {
                self.starts[*c as usize + 1] += 1;
            }
        }
        let mut sum = 0;
        for s in &mut self.starts {
            sum += *s;
            *s = sum;
        }
        self.sorted.resize(sum as usize, Grain::default());
        // Filled from the back, each cell's end coming down to its start.
        for (g, c) in self.grains.iter().zip(&self.cell_of).rev() {
            if *c == GONE {
                continue;
            }
            let end = &mut self.starts[*c as usize + 1];
            *end -= 1;
            self.sorted[*end as usize] = *g;
        }
        // `starts[c + 1]` is now where cell c begins.
        self.starts.copy_within(1.., 0);
        *self.starts.last_mut().unwrap() = sum;
        std::mem::swap(&mut self.grains, &mut self.sorted);
    }
}

/// The grains of stripes `from..to`.
fn span(starts: &[u32], grid: &Grid, from: usize, to: usize) -> (usize, usize) {
    let cells = STRIPE * grid.rows;
    (
        starts[from * cells] as usize,
        starts[(to * cells).min(grid.cells())] as usize,
    )
}

/// A body while the grains push it.
struct Pushed {
    body: Body,
    sum: Reaction,
}

impl Pushed {
    fn push(&mut self, j: V, at: V) {
        let b = &mut self.body;
        b.velocity[0] += j[0] * b.per_mass;
        b.velocity[1] += j[1] * b.per_mass;
        self.sum.impulse[0] += j[0];
        self.sum.impulse[1] += j[1];
        let twist = (at[0] - b.centre[0]) * j[1] - (at[1] - b.centre[1]) * j[0];
        self.twist(twist);
    }

    fn twist(&mut self, twist: f32) {
        self.body.spin += twist * self.body.per_inertia;
        self.sum.twist += twist;
    }
}

/// What it takes to push a stripe's grains out of the solids.
struct SolidPass<'a> {
    bodies: &'a [Pushed],
    bulk: &'a Bulk,
    starts: &'a [u32],
    grid: &'a Grid,
    settings: &'a GrainSettings,
    mass: f32,
    h: f32,
}

impl SolidPass<'_> {
    fn push_out(&self, solid: &Placed, job: &mut Stripes) -> Reaction {
        let mut sum = Reaction::default();
        let (s, grid, h) = (self.settings, self.grid, self.h);
        let Some((a, b)) = solid.cols(job.first, grid, s) else {
            return sum;
        };
        let body = &self.bodies[solid.body].body;
        let r = s.radius * 3.0;
        let friction = (solid.friction * s.friction).max(0.0).sqrt();
        // How far a sub-step's pressure of 1 moves a grain.
        let pressed = s.radius * 2.0 * h / self.mass.max(f32::MIN_POSITIVE);
        for row in grid.row(solid.min[1] - r)..=grid.row(solid.max[1] + r) {
            let from = self.starts[grid.cell(a, row)] as usize - job.base;
            let to = self.starts[grid.cell(b, row) + 1] as usize - job.base;
            for g in &mut job.grains[from..to] {
                let Some((n, deep)) = solid.way_out(g.at, s.radius) else {
                    continue;
                };
                let arm = [g.at[0] - body.centre[0], g.at[1] - body.centre[1]];
                let surface = [
                    (body.velocity[0] - body.spin * arm[1]) * h,
                    (body.velocity[1] + body.spin * arm[0]) * h,
                ];
                let slid = [
                    g.at[0] - g.old[0] - surface[0],
                    g.at[1] - g.old[1] - surface[1],
                ];
                let t = [-n[1], n[0]];
                let along = slid[0] * t[0] + slid[1] * t[1];
                // What it was in the solid already makes no speed: it
                // leaves no faster than the surface.
                let into = slid[0] * n[0] + slid[1] * n[1];
                let stops = (-into).clamp(0.0, deep);
                let p = [g.at[0] - s.min[0], g.at[1] - s.min[1]];
                let held = self.bulk.pressure_at(p, grid.per_metre) * pressed;
                let grip = friction * (stops + held);
                let hold = along.clamp(-grip, grip);
                let m = [n[0] * stops - t[0] * hold, n[1] * stops - t[1] * hold];
                let rest = deep - stops;
                g.old = [g.old[0] + n[0] * rest, g.old[1] + n[1] * rest];
                g.at = [g.at[0] + n[0] * rest + m[0], g.at[1] + n[1] * rest + m[1]];
                g.touched = true;
                let j = [-m[0] * self.mass / h, -m[1] * self.mass / h];
                sum.impulse[0] += j[0];
                sum.impulse[1] += j[1];
                sum.twist += arm[0] * j[1] - arm[1] * j[0];
            }
        }
        sum
    }
}

/// The cell of a grain that left the area.
const GONE: u32 = u32::MAX;

fn within(p: V, min: V, max: V) -> bool {
    p[0] >= min[0] && p[0] < max[0] && p[1] >= min[1] && p[1] < max[1]
}

/// Not `hypot`: its last bit is another on each system.
#[inline(always)]
fn length(v: V) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// `d`, no longer than `most`.
#[inline(always)]
fn capped(d: V, most: f32) -> V {
    let far = d[0] * d[0] + d[1] * d[1];
    if far <= most * most {
        return d;
    }
    let k = most / far.sqrt();
    [d[0] * k, d[1] * k]
}

/// Some stripes side by side, and where their grains begin.
struct Stripes<'a> {
    first: usize,
    base: usize,
    grains: &'a mut [Grain],
}

/// The grains cut in runs of `count` whole stripes, from stripe `first` on.
fn by_stripes<'a>(
    grains: &'a mut [Grain],
    starts: &[u32],
    grid: &Grid,
    first: usize,
    count: usize,
) -> std::vec::IntoIter<Stripes<'a>> {
    let mut jobs = Vec::with_capacity(grid.stripes / count + 1);
    let mut base = 0;
    let mut rest = grains;
    for first in (first..grid.stripes).step_by(count) {
        if first + count > grid.stripes {
            break;
        }
        let (from, to) = span(starts, grid, first, first + count);
        let (mine, more) = rest.split_at_mut(from - base).1.split_at_mut(to - from);
        (base, rest) = (to, more);
        if !mine.is_empty() {
            jobs.push(Stripes {
                first,
                base: from,
                grains: mine,
            });
        }
    }
    jobs.into_iter()
}

/// Push the grains of one stripe apart, from the lowest row up.
fn solve(job: Stripes, starts: &[u32], grid: &Grid, wide: f32, friction: f32, leftward: bool) {
    let g = job.grains;
    let top = grid.cell(job.first * STRIPE, 0);
    // Where cell `col` of `row` begins; one past the row's last is its end.
    let at = |row: usize, col: usize| starts[top + row * STRIPE + col] as usize - job.base;
    for row in (0..grid.rows).rev() {
        if at(row, 0) == at(row, STRIPE) {
            continue;
        }
        for n in 0..STRIPE {
            let col = if leftward { STRIPE - 1 - n } else { n };
            let (from, to) = (at(row, col), at(row, col + 1));
            if from == to {
                continue;
            }
            let (left, right) = (col.saturating_sub(1), (col + 2).min(STRIPE));
            let before = at(row, left);
            let below = if row + 1 < grid.rows {
                at(row + 1, left)..at(row + 1, right)
            } else {
                0..0
            };
            for i in from..to {
                for j in below.clone().chain(before..i) {
                    apart(g, i, j, wide, friction);
                }
            }
        }
    }
}

/// Push those on each side of the seam between two stripes apart.
fn seam(job: Stripes, starts: &[u32], grid: &Grid, wide: f32, friction: f32) {
    let g = job.grains;
    let b = (job.first + 1) * STRIPE;
    let range = |col: usize, row: usize| {
        let c = grid.cell(col, row);
        (starts[c] as usize - job.base)..(starts[c + 1] as usize - job.base)
    };
    let mut meet = |a: std::ops::Range<usize>, b: std::ops::Range<usize>| {
        for i in a {
            for j in b.clone() {
                apart(g, i, j, wide, friction);
            }
        }
    };
    for row in (0..grid.rows).rev() {
        meet(range(b - 1, row), range(b, row));
        if row + 1 < grid.rows {
            meet(range(b - 1, row), range(b, row + 1));
            meet(range(b, row), range(b - 1, row + 1));
        }
    }
}

#[inline(always)]
fn apart(g: &mut [Grain], i: usize, j: usize, wide: f32, friction: f32) {
    let (a, b) = (g[i], g[j]);
    let d = [a.at[0] - b.at[0], a.at[1] - b.at[1]];
    let far = d[0] * d[0] + d[1] * d[1];
    if far >= wide * wide {
        return;
    }
    // Two at one spot part sideways.
    let (n, deep) = if far > 1e-12 {
        let len = far.sqrt();
        ([d[0] / len, d[1] / len], wide - len)
    } else {
        ([1.0, 0.0], wide)
    };
    // The overlap they began with is undone, and makes neither speed nor
    // pressure.
    let was = [a.old[0] - b.old[0], a.old[1] - b.old[1]];
    let was = was[0] * was[0] + was[1] * was[1];
    let had = if was < wide * wide {
        (wide - was.sqrt()).min(deep)
    } else {
        0.0
    };
    let went_a = [a.at[0] - a.old[0], a.at[1] - a.old[1]];
    let went_b = [b.at[0] - b.old[0], b.at[1] - b.old[1]];
    let t = [-n[1], n[0]];
    let along = (went_a[0] - went_b[0]) * t[0] + (went_a[1] - went_b[1]) * t[1];
    let grip = friction * (deep - had);
    let hold = along.clamp(-grip, grip);
    let m = [
        (n[0] * deep - t[0] * hold) * 0.5,
        (n[1] * deep - t[1] * hold) * 0.5,
    ];
    let p = [n[0] * had * 0.5, n[1] * had * 0.5];
    g[i] = Grain {
        at: [a.at[0] + m[0], a.at[1] + m[1]],
        old: [a.old[0] + p[0], a.old[1] + p[1]],
        touched: true,
        ..a
    };
    g[j] = Grain {
        at: [b.at[0] - m[0], b.at[1] - m[1]],
        old: [b.old[0] - p[0], b.old[1] - p[1]],
        touched: true,
        ..b
    };
}

/// A solid where it is in a sub-step.
struct Placed {
    body: usize,
    points: Vec<V>,
    /// Outward, one for each side from a point to the next.
    normals: Vec<V>,
    reach: f32,
    friction: f32,
    min: V,
    max: V,
}

impl Placed {
    /// `left`: how long before the step's end.
    fn of(s: &Solid, b: &Body, left: f32) -> Self {
        let turn = compute_cos_sin(-b.spin * left);
        let (sin, cos) = (turn.sine, turn.cosine);
        let centre = [
            b.centre[0] - b.velocity[0] * left,
            b.centre[1] - b.velocity[1] * left,
        ];
        let mut points: Vec<V> = (s.points.iter())
            .map(|p| {
                let d = [p[0] - b.centre[0], p[1] - b.centre[1]];
                [
                    centre[0] + d[0] * cos - d[1] * sin,
                    centre[1] + d[0] * sin + d[1] * cos,
                ]
            })
            .collect();
        let n = points.len();
        let area: f32 = (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        if area < 0.0 {
            points.reverse();
        }
        let normals = (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                let d = [b[1] - a[1], a[0] - b[0]];
                let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
                [d[0] / len, d[1] / len]
            })
            .collect();
        let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in &points {
            for k in 0..2 {
                min[k] = min[k].min(p[k] - s.radius);
                max[k] = max[k].max(p[k] + s.radius);
            }
        }
        Self {
            body: s.body,
            points,
            normals,
            reach: s.radius,
            friction: s.friction,
            min,
            max,
        }
    }

    /// Those of a stripe's columns it may touch grains in.
    fn cols(&self, stripe: usize, grid: &Grid, s: &GrainSettings) -> Option<(usize, usize)> {
        // Solving moved grains out of the cell they were sorted into.
        let r = s.radius * 3.0;
        let (left, right) = (stripe * STRIPE, stripe * STRIPE + STRIPE - 1);
        let (a, b) = (grid.col(self.min[0] - r), grid.col(self.max[0] + r));
        let (a, b) = (a.max(left), b.min(right));
        (a <= b && !self.points.is_empty()).then_some((a, b))
    }

    /// Whether `p` is in it.
    fn holds(&self, p: V) -> bool {
        if self.points.len() < 3 {
            return self.way_out(p, 0.0).is_some();
        }
        (self.points.iter().zip(&self.normals))
            .all(|(a, m)| (p[0] - a[0]) * m[0] + (p[1] - a[1]) * m[1] < self.reach)
    }

    /// The way out for something of `r` round `p`, and how far.
    fn way_out(&self, p: V, r: f32) -> Option<(V, f32)> {
        let reach = self.reach + r;
        let n = self.points.len();
        let from = |q: V| -> Option<(V, f32)> {
            let d = [p[0] - q[0], p[1] - q[1]];
            let far = d[0] * d[0] + d[1] * d[1];
            if far >= reach * reach {
                return None;
            }
            let len = far.sqrt();
            Some(if len > 1e-9 {
                ([d[0] / len, d[1] / len], reach - len)
            } else {
                ([0.0, -1.0], reach)
            })
        };
        let near = |i: usize| -> V {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let e = [b[0] - a[0], b[1] - a[1]];
            let len = (e[0] * e[0] + e[1] * e[1]).max(1e-12);
            let t = ((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1]) / len;
            let t = t.clamp(0.0, 1.0);
            [a[0] + e[0] * t, a[1] + e[1] * t]
        };
        match n {
            0 => None,
            1 => from(self.points[0]),
            2 => from(near(0)),
            _ => {
                let (mut side, mut most) = (0, f32::NEG_INFINITY);
                for i in 0..n {
                    let (a, m) = (self.points[i], self.normals[i]);
                    let out = (p[0] - a[0]) * m[0] + (p[1] - a[1]) * m[1];
                    if out >= reach {
                        return None;
                    }
                    if out > most {
                        (side, most) = (i, out);
                    }
                }
                if most > 0.0 {
                    from(near(side))
                } else {
                    Some((self.normals[side], reach - most))
                }
            }
        }
    }
}

/// How many threads share the work.
fn threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        if cfg!(target_arch = "wasm32") {
            1
        } else {
            std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
        }
    })
}

/// Do every job, on all threads. No job may need another's outcome.
fn each<T: Send>(jobs: impl Iterator<Item = T> + Send, f: impl Fn(T) + Sync) {
    let n = threads().min(jobs.size_hint().1.unwrap_or(usize::MAX));
    if n <= 1 {
        jobs.for_each(f);
        return;
    }
    let jobs = std::sync::Mutex::new(jobs);
    let work = || {
        loop {
            let job = jobs.lock().unwrap().next();
            match job {
                Some(job) => f(job),
                None => break,
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..n {
            s.spawn(work);
        }
        work();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: V = [0.0, 10.0];

    fn wall(points: &[V]) -> Solid {
        Solid {
            points: points.to_vec(),
            friction: 0.6,
            ..Solid::default()
        }
    }

    /// A trough 8 m wide with sides 5 m high, all of body 0.
    fn trough() -> Vec<Solid> {
        vec![
            wall(&[[-4.5, 0.0], [4.5, 0.0], [4.5, 0.5], [-4.5, 0.5]]),
            wall(&[[-4.5, -5.0], [-4.0, -5.0], [-4.0, 0.5], [-4.5, 0.5]]),
            wall(&[[4.0, -5.0], [4.5, -5.0], [4.5, 0.5], [4.0, 0.5]]),
        ]
    }

    fn heap(friction: f32) -> Grains {
        let mut g = Grains::new(GrainSettings {
            radius: 0.02,
            friction,
            min: [-5.0, -5.0],
            max: [5.0, 1.0],
            ..GrainSettings::default()
        });
        for i in 0..2000 {
            let (x, y) = ((i % 40) as f32, (i / 40) as f32);
            let off = (i * 7919 % 101) as f32 * 0.0002;
            g.add(
                [x * 0.041 - 0.8 + off, -0.05 - y * 0.041],
                [0.0, 0.0],
                i as u32,
            );
        }
        g
    }

    fn settle(g: &mut Grains, bodies: &[Body], solids: &[Solid], steps: usize) -> Vec<Reaction> {
        let mut out = Vec::new();
        for _ in 0..steps {
            g.step(1.0 / 60.0, DOWN, bodies, solids, &mut out);
        }
        out
    }

    /// The highest grain above the ground.
    fn height(g: &Grains) -> f32 {
        -(g.iter().map(|g| g.0[1]).fold(0.0, f32::min))
    }

    fn weight(g: &Grains) -> f32 {
        let s = g.settings;
        g.len() as f32 * s.density * std::f32::consts::PI * s.radius * s.radius * DOWN[1]
    }

    /// How far from the middle they lie, on average.
    fn spread(g: &Grains) -> f32 {
        g.iter().map(|g| g.0[0].abs()).sum::<f32>() / g.len() as f32
    }

    #[test]
    fn none_goes_through_and_a_heap_keeps_its_slope() {
        let still = [Body::default()];
        let mut sand = heap(0.6);
        settle(&mut sand, &still, &trough(), 600);
        assert_eq!(sand.len(), 2000);
        for (at, _, _) in sand.iter() {
            assert!(at[1] < 0.01 && at[0].abs() < 4.01, "{at:?} is in a wall");
        }
        let mut water = heap(0.0);
        settle(&mut water, &still, &trough(), 600);
        assert!(height(&sand) > height(&water) * 1.5);
        // Laid flat from wall to wall it is 2 m.
        assert!(spread(&water) > 1.6, "water keeps to {} m", spread(&water));
        assert!(spread(&sand) < 1.7, "sand runs to {} m", spread(&sand));
    }

    #[test]
    fn a_heap_comes_to_rest() {
        let mut sand = heap(0.6);
        settle(&mut sand, &[Body::default()], &trough(), 600);
        let mean = sand.iter().map(|g| g.1[0].hypot(g.1[1])).sum::<f32>() / 2000.0;
        assert!(mean < 0.08, "grains still move at {mean} m/s");
    }

    #[test]
    fn the_same_calls_give_the_same_grains() {
        let run = || {
            let mut g = heap(0.5);
            let push = settle(&mut g, &[Body::default()], &trough(), 120);
            let all: Vec<_> = (g.iter())
                .map(|(at, v, tag)| (at.map(f32::to_bits), v.map(f32::to_bits), tag))
                .collect();
            (all, push)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn a_pile_weighs_on_what_holds_it() {
        let mut sand = heap(0.6);
        let ground = Body::default();
        settle(&mut sand, &[ground], &trough(), 300);
        let mut sum = 0.0;
        for _ in 0..60 {
            sum += settle(&mut sand, &[ground], &trough(), 1)[0].impulse[1];
        }
        let due = weight(&sand);
        assert!((0.7..1.3).contains(&(sum / due)), "{sum} N for {due}");
    }

    #[test]
    fn a_turning_blade_carries_them_round() {
        let mut g = heap(0.5);
        let blade = Solid {
            body: 1,
            points: vec![[-1.0, -0.3], [1.0, -0.3]],
            radius: 0.05,
            friction: 0.6,
        };
        let turning = Body {
            centre: [0.0, -0.3],
            spin: 3.0,
            ..Body::default()
        };
        let mut solids = trough();
        solids.push(blade);
        settle(&mut g, &[Body::default(), turning], &solids, 1);
        let most = (g.iter()).map(|g| g.1[0].hypot(g.1[1])).fold(0.0, f32::max);
        assert!((1.0..6.0).contains(&most), "struck to {most} m/s");
    }

    #[test]
    fn what_leaves_the_area_is_gone() {
        let mut g = heap(0.5);
        settle(&mut g, &[], &[], 300);
        assert!(g.is_empty());
        g.add([f32::NAN, 0.0], [0.0, 0.0], 0);
        settle(&mut g, &[], &[], 1);
        assert!(g.is_empty());
    }
}
