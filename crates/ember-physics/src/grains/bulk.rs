//! What a heap does as a whole: its pressure and the friction that allows
//! (after Narain, Golas and Lin, "Free-flowing granular materials with
//! two-way solid coupling", 2010).
//!
//! One pass over the contacts tells a grain of its neighbours only, and a
//! heap is hundreds deep. So the grains' speeds are first gathered on a
//! coarse grid, on the sides of its cells. A cell that is full may not take
//! more in: its pressure, which only pushes, sees to that. A heap does not
//! shear either, until that takes more than `friction` times the pressure.
//! Both are found together, a cell at a time, over and over, beginning with
//! what they were a moment ago. The bodies in the way are part of it: they
//! are pushed as they push. Each grain then takes the change of speed
//! where it is.

use super::{Grain, GrainSettings, Placed, Pushed, V, each, threads};

/// Grains a cell is wide.
pub const WIDE: usize = 4;
/// The part of a square one grain wide that a grain takes up in a heap.
const TAKES: f32 = 0.89;
/// A cell this full holds what is on it.
const HOLDS: f32 = 0.86;
/// In one this full they lie on each other.
const LIES: f32 = 0.5;
/// How much of what is too much in a cell goes in one sub-step.
const LETS_GO: f32 = 0.08;
/// How often the cells are gone over in a sub-step.
const SWEEPS: usize = 8;
/// Each correction goes a little further than it seems to need.
const FURTHER: f32 = 1.5;
/// How much a grain in a heap takes on of the speed around it.
const ALIKE: f32 = 0.08;
/// The same where nothing lies on it.
const ALIKE_ON_TOP: f32 = 0.2;
/// No solid.
const NONE: u16 = u16::MAX;

impl Pushed {
    /// Its speed along an axis (0 is x) at `p`.
    fn along(&self, axis: usize, p: V) -> f32 {
        if axis == 0 {
            self.body.velocity[0] - self.body.spin * (p[1] - self.body.centre[1])
        } else {
            self.body.velocity[1] + self.body.spin * (p[0] - self.body.centre[0])
        }
    }

    /// What turns it for a push along the axis at `p`.
    fn arm(&self, axis: usize, p: V) -> f32 {
        if axis == 0 {
            -(p[1] - self.body.centre[1])
        } else {
            p[0] - self.body.centre[0]
        }
    }
}

/// A side of a cell, for the speed across it.
#[derive(Debug, Clone, Copy)]
struct Side {
    speed: f32,
    /// One by what the grains nearest to it weigh; 0 for none.
    per_mass: f32,
    /// How much of it no solid covers, and whose solid does.
    open: f32,
    solid: u16,
}

/// The sides of the cells that lie across one axis.
#[derive(Debug, Clone, Default)]
struct Sides {
    all: Vec<Side>,
    /// Their speed before anything was done about it.
    was: Vec<f32>,
}

impl Sides {
    fn clear(&mut self, n: usize) {
        self.all.clear();
        self.all.resize(
            n,
            Side {
                speed: 0.0,
                per_mass: 0.0,
                open: 1.0,
                solid: NONE,
            },
        );
    }

    /// From the sum of the grains and of their speeds.
    fn weigh(&mut self, mass: f32) {
        self.was.clear();
        self.was.extend(self.all.iter_mut().map(|s| {
            if s.per_mass > 0.0 {
                s.speed /= s.per_mass;
                s.per_mass = 1.0 / (s.per_mass * mass);
            }
            s.speed
        }));
    }
}

#[derive(Debug, Clone, Default)]
pub struct Bulk {
    cols: usize,
    rows: usize,
    /// Across x: `cols + 1` in a row. Across y: `rows + 1` rows.
    sides: [Sides; 2],
    /// Grains in a cell, and how much of the cell is open.
    count: Vec<u32>,
    open: Vec<f32>,
    /// The cells with grains, from the top row down.
    cells: Vec<Cell>,
    /// Kept from one sub-step to the next: pressure in a cell, and the two
    /// parts of friction, in a cell and at its upper left corner.
    pressure: Vec<f32>,
    pulled: Vec<f32>,
    sheared: Vec<f32>,
    /// What presses the grains of a cell together besides that: half their
    /// own weight. Those on top of a heap have nothing else, and would run
    /// off it like water.
    own: Vec<f32>,
}

/// A cell with grains in it.
#[derive(Debug, Clone, Copy)]
struct Cell {
    row: u32,
    col: u32,
    /// The least that has to flow out of it.
    out: f32,
    /// One by how much a pressure of 1 makes flow out; 0 for none.
    ease: f32,
    /// The same for friction in it, and at its upper left corner.
    pull: f32,
    shear: f32,
    solid: bool,
}

impl Bulk {
    /// The pressure in the cell at `p`, from the grid's corner: impulse a
    /// sub-step on each unit of length.
    pub fn pressure_at(&self, p: V, per_metre: f32) -> f32 {
        let per = per_metre / WIDE as f32;
        let (c, r) = ((p[0] * per) as usize, (p[1] * per) as usize);
        if c < self.cols && r < self.rows {
            let i = r * self.cols + c;
            self.pressure[i] + self.own[i]
        } else {
            0.0
        }
    }

    /// Correct the grains' speeds for a sub-step of `h` that begins where
    /// they are now, and those of the bodies in their way. `weight`: what a
    /// grain weighs, times `h`.
    #[allow(clippy::too_many_arguments)]
    pub fn correct(
        &mut self,
        grains: &mut [Grain],
        s: &GrainSettings,
        cells: (usize, usize),
        solids: &[Placed],
        bodies: &mut [Pushed],
        mass: f32,
        weight: f32,
        h: f32,
    ) {
        let (cols, rows) = (cells.0.div_ceil(WIDE), cells.1.div_ceil(WIDE));
        let n = cols * rows;
        if (self.cols, self.rows) != (cols, rows) {
            (self.cols, self.rows) = (cols, rows);
            for v in [&mut self.pressure, &mut self.pulled] {
                v.clear();
                v.resize(n, 0.0);
            }
            self.sheared.clear();
            self.sheared.resize((cols + 1) * (rows + 1), 0.0);
        }
        let side = s.radius * 2.0 * WIDE as f32;
        self.count(grains, s.min, side);
        self.cover(solids, s.min, side);
        self.gather(grains, s.min, side, mass);
        // Places are from the grid's corner here.
        let shift = |bodies: &mut [Pushed], by: V| {
            for b in bodies {
                b.body.centre = [b.body.centre[0] + by[0], b.body.centre[1] + by[1]];
            }
        };
        shift(bodies, [-s.min[0], -s.min[1]]);
        self.list(side, s.radius, weight, h, bodies);
        self.begin(side, bodies);
        let friction = s.friction;
        for sweep in 0..SWEEPS {
            // Down first: what a cell holds is in the ones above it.
            if sweep % 2 == 0 {
                for i in 0..self.cells.len() {
                    self.solve(self.cells[i], side, friction, bodies);
                }
            } else {
                for i in (0..self.cells.len()).rev() {
                    self.solve(self.cells[i], side, friction, bodies);
                }
            }
        }
        shift(bodies, s.min);
        let share = grains.len().div_ceil(threads() * 2).max(4096);
        let this = &*self;
        each(grains.chunks_mut(share), |grains| {
            for g in grains {
                this.give(g, s.min, 1.0 / side);
            }
        });
    }

    /// How many grains each cell has.
    fn count(&mut self, grains: &[Grain], min: V, side: f32) {
        let (cols, rows, per) = (self.cols, self.rows, 1.0 / side);
        self.count.clear();
        self.count.resize(cols * rows, 0);
        for g in grains {
            let c = (((g.at[0] - min[0]) * per) as usize).min(cols - 1);
            let r = (((g.at[1] - min[1]) * per) as usize).min(rows - 1);
            self.count[r * cols + c] += 1;
        }
        let [x, y] = &mut self.sides;
        x.clear((cols + 1) * rows);
        y.clear(cols * (rows + 1));
    }

    /// Each grain adds to the side of its cell nearest to it across x, and
    /// across y: to the other one if a solid covers that.
    fn gather(&mut self, grains: &[Grain], min: V, side: f32, mass: f32) {
        let (cols, rows, per) = (self.cols, self.rows, 1.0 / side);
        let [x, y] = &mut self.sides;
        let jobs = [(0, x, 1, cols + 1), (1, y, cols, cols)];
        each(jobs.into_iter(), |job| {
            let (axis, sides, step, wide) = job;
            for g in grains {
                let p = [(g.at[0] - min[0]) * per, (g.at[1] - min[1]) * per];
                let c = (p[0] as usize).min(cols - 1);
                let r = (p[1] as usize).min(rows - 1);
                let first = r * wide + c;
                let far = p[axis] - [c, r][axis] as f32;
                let (mut i, other) = if far < 0.5 {
                    (first, first + step)
                } else {
                    (first + step, first)
                };
                if sides.all[i].open == 0.0 {
                    i = other;
                }
                sides.all[i].per_mass += 1.0;
                sides.all[i].speed += g.speed[axis];
            }
            sides.weigh(mass);
        });
    }

    /// What the solids cover of the cells with grains and their sides.
    fn cover(&mut self, solids: &[Placed], min: V, side: f32) {
        let (cols, rows) = (self.cols, self.rows);
        self.open.clear();
        self.open.resize(cols * rows, 1.0);
        for solid in solids {
            let at =
                |v: f32, k: usize, most: usize| (((v - min[k]) / side).max(0.0) as usize).min(most);
            let (left, right) = (at(solid.min[0], 0, cols - 1), at(solid.max[0], 0, cols - 1));
            let bottom = at(solid.max[1], 1, rows - 1);
            for row in at(solid.min[1], 1, rows - 1)..=bottom {
                for col in left..=right {
                    let c = row * cols + col;
                    if self.count[c] == 0 {
                        continue;
                    }
                    let inside = |x: f32, y: f32| {
                        solid.holds([
                            min[0] + (col as f32 + x) * side,
                            min[1] + (row as f32 + y) * side,
                        ])
                    };
                    for (x, y) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        if inside(x, y) {
                            self.open[c] = (self.open[c] - 0.25).max(0.0);
                        }
                    }
                    let mut hide = |axis: usize, k: usize, a: V, b: V| {
                        let side = &mut self.sides[axis].all[k];
                        let hidden = u8::from(inside(a[0], a[1])) + u8::from(inside(b[0], b[1]));
                        if hidden > 0 {
                            side.open = (side.open - 0.5 * f32::from(hidden)).max(0.0);
                            side.solid = solid.body as u16;
                        }
                    };
                    let x = row * (cols + 1) + col;
                    hide(0, x, [0.0, 0.25], [0.0, 0.75]);
                    hide(1, c, [0.25, 0.0], [0.75, 0.0]);
                    // The others are the next cell's to look at, if it is.
                    if col == right || self.count[c + 1] == 0 {
                        hide(0, x + 1, [1.0, 0.25], [1.0, 0.75]);
                    }
                    if row == bottom || self.count[c + cols] == 0 {
                        hide(1, c + cols, [0.25, 1.0], [0.75, 1.0]);
                    }
                }
            }
        }
    }

    /// A cell's four sides: axis, number, and which way is out.
    #[inline(always)]
    fn around(&self, row: usize, col: usize) -> [(usize, usize, f32); 4] {
        let x = row * (self.cols + 1) + col;
        let y = row * self.cols + col;
        [
            (0, x, -1.0),
            (0, x + 1, 1.0),
            (1, y, -1.0),
            (1, y + self.cols, 1.0),
        ]
    }

    /// The middle of the `k`th of [`around`](Self::around)'s sides.
    fn middle(row: usize, col: usize, k: usize, side: f32) -> V {
        let (x, y) = [(0.0, 0.5), (1.0, 0.5), (0.5, 0.0), (0.5, 1.0)][k];
        [(col as f32 + x) * side, (row as f32 + y) * side]
    }

    /// Set out the cells with grains.
    fn list(&mut self, side: f32, radius: f32, weight: f32, h: f32, bodies: &[Pushed]) {
        self.cells.clear();
        self.own.clear();
        self.own.resize(self.cols * self.rows, 0.0);
        let takes = TAKES * 4.0 * radius * radius;
        for row in 0..self.rows {
            for col in 0..self.cols {
                let c = row * self.cols + col;
                if self.count[c] == 0 {
                    self.pressure[c] = 0.0;
                    self.pulled[c] = 0.0;
                    continue;
                }
                let has = self.count[c] as f32 * takes;
                // A cell a solid nearly fills has room for some all the same.
                let room = side * side * self.open[c].max(0.1);
                if has > room * LIES {
                    self.own[c] = self.count[c] as f32 * weight * 0.5 / side;
                }
                let out = if has < room * HOLDS {
                    has - room * HOLDS
                } else {
                    (has - room).max(0.0).min(room * 0.5) * LETS_GO
                };
                let (mut ease, mut pull, mut solid, mut air) = (0.0, 0.0, false, false);
                for (k, (axis, i, _)) in self.around(row, col).into_iter().enumerate() {
                    let s = self.sides[axis].all[i];
                    let open = s.open;
                    air |= open > 0.0 && s.per_mass == 0.0;
                    ease += (open * side).powi(2) * s.per_mass;
                    pull += s.per_mass;
                    if s.solid != NONE {
                        solid = true;
                        let m = &bodies[s.solid as usize];
                        let arm = m.arm(axis, Self::middle(row, col, k, side));
                        ease += ((1.0 - open) * side).powi(2)
                            * (m.body.per_mass + arm * arm * m.body.per_inertia);
                    }
                }
                // Next to air there is nothing to press against, unless it
                // is so full that they have to get out.
                let ease = if (air && has < room) || ease == 0.0 {
                    0.0
                } else {
                    1.0 / ease
                };
                if ease == 0.0 {
                    self.pressure[c] = 0.0;
                    self.pulled[c] = 0.0;
                }
                let mut shear = 0.0;
                if row > 0 && col > 0 {
                    for (axis, i, _) in self.corner(row, col) {
                        shear += self.sides[axis].all[i].per_mass;
                    }
                }
                let one_by = |v: f32| if v > 0.0 { 1.0 / v } else { 0.0 };
                self.cells.push(Cell {
                    row: row as u32,
                    col: col as u32,
                    out: out / h,
                    ease: ease * FURTHER,
                    pull: one_by(pull),
                    shear: one_by(shear),
                    solid,
                });
            }
        }
    }

    /// Push the sides of a cell, and what covers them, out by `by`.
    #[inline(always)]
    fn press(&mut self, cell: Cell, by: f32, side: f32, bodies: &mut [Pushed]) {
        let (row, col) = (cell.row as usize, cell.col as usize);
        for (k, (axis, i, out)) in self.around(row, col).into_iter().enumerate() {
            let s = &mut self.sides[axis].all[i];
            let push = out * by * side;
            s.speed += push * s.open * s.per_mass;
            if cell.solid && s.solid != NONE {
                let mut j = [0.0; 2];
                j[axis] = push * (1.0 - s.open);
                bodies[s.solid as usize].push(j, Self::middle(row, col, k, side));
            }
        }
    }

    /// Pull a cell's sides across x apart and those across y together.
    #[inline(always)]
    fn pull(&mut self, row: usize, col: usize, by: f32) {
        for (axis, i, out) in self.around(row, col) {
            let s = &mut self.sides[axis].all[i];
            let way = if axis == 0 { out } else { -out };
            s.speed += way * by * s.per_mass;
        }
    }

    /// The four sides that meet at a cell's upper left corner, and which
    /// way each goes when the grains there shear.
    #[inline(always)]
    fn corner(&self, row: usize, col: usize) -> [(usize, usize, f32); 4] {
        let x = row * (self.cols + 1) + col;
        let y = row * self.cols + col;
        [
            (0, x - (self.cols + 1), -1.0),
            (0, x, 1.0),
            (1, y - 1, -1.0),
            (1, y, 1.0),
        ]
    }

    #[inline(always)]
    fn shear(&mut self, row: usize, col: usize, by: f32) {
        for (axis, i, way) in self.corner(row, col) {
            let s = &mut self.sides[axis].all[i];
            s.speed += way * by * s.per_mass;
        }
    }

    /// Begin with what held a moment ago.
    fn begin(&mut self, side: f32, bodies: &mut [Pushed]) {
        for i in 0..self.cells.len() {
            let cell = self.cells[i];
            let (row, col) = (cell.row as usize, cell.col as usize);
            let c = row * self.cols + col;
            if self.pressure[c] > 0.0 {
                self.press(cell, self.pressure[c], side, bodies);
            }
            if self.pulled[c] != 0.0 {
                self.pull(row, col, self.pulled[c]);
            }
            let k = row * (self.cols + 1) + col;
            if row > 0 && col > 0 && self.sheared[k] != 0.0 {
                self.shear(row, col, self.sheared[k]);
            }
        }
    }

    /// One cell's pressure, then its friction, so that they do their part.
    #[inline(always)]
    fn solve(&mut self, cell: Cell, side: f32, friction: f32, bodies: &mut [Pushed]) {
        let (row, col) = (cell.row as usize, cell.col as usize);
        let c = row * self.cols + col;
        let k = c + row;
        if cell.solid {
            self.press_out(cell, side, bodies);
        }
        let [across, down] = &mut self.sides;
        let [left, right] = &mut across.all[k..k + 2] else {
            return;
        };
        let (upper, lower) = down.all.split_at_mut(c + self.cols);
        let (top, bottom) = (&mut upper[c], &mut lower[0]);
        // The four speeds and what a push of 1 does to them.
        let (mut l, mut r, mut t, mut b) = (left.speed, right.speed, top.speed, bottom.speed);
        let (ml, mr) = (left.per_mass, right.per_mass);
        let (mt, mb) = (top.per_mass, bottom.per_mass);
        if !cell.solid && cell.ease > 0.0 {
            let was = self.pressure[c];
            let out = (r - l) + (b - t);
            let now = (was + (cell.out - out * side) * cell.ease).max(0.0);
            self.pressure[c] = now;
            let by = (now - was) * side;
            l -= by * ml;
            r += by * mr;
            t -= by * mt;
            b += by * mb;
        }
        // Stretched one way and squeezed the other.
        let most = friction * (self.pressure[c] + self.own[c]) * side;
        let was = self.pulled[c];
        let apart = (r - l) - (b - t);
        let now = (was - apart * cell.pull).clamp(-most, most);
        self.pulled[c] = now;
        let by = now - was;
        left.speed = l - by * ml;
        right.speed = r + by * mr;
        top.speed = t + by * mt;
        bottom.speed = b - by * mb;
        // Sheared at the corner it shares with three others.
        if cell.shear == 0.0 {
            return;
        }
        let up = c - self.cols;
        let presses = |c: usize| self.pressure[c] + self.own[c];
        let around = presses(c) + presses(c - 1) + presses(up) + presses(up - 1);
        let most = friction * around * 0.25 * side;
        let (upper, lower) = across.all.split_at_mut(k);
        let (above, below) = (&mut upper[k - self.cols - 1], &mut lower[0]);
        let [before, after] = &mut down.all[c - 1..c + 1] else {
            return;
        };
        let was = self.sheared[k];
        let along = (below.speed - above.speed) + (after.speed - before.speed);
        let now = (was - along * cell.shear).clamp(-most, most);
        self.sheared[k] = now;
        let by = now - was;
        above.speed -= by * above.per_mass;
        below.speed += by * below.per_mass;
        before.speed -= by * before.per_mass;
        after.speed += by * after.per_mass;
    }

    /// The pressure in a cell with a solid at its sides.
    fn press_out(&mut self, cell: Cell, side: f32, bodies: &mut [Pushed]) {
        if cell.ease == 0.0 {
            return;
        }
        let (row, col) = (cell.row as usize, cell.col as usize);
        let c = row * self.cols + col;
        let mut out = 0.0;
        for (k, (axis, i, way)) in self.around(row, col).into_iter().enumerate() {
            let s = self.sides[axis].all[i];
            out += way * s.open * s.speed;
            if s.solid != NONE {
                let p = Self::middle(row, col, k, side);
                out += way * (1.0 - s.open) * bodies[s.solid as usize].along(axis, p);
            }
        }
        let was = self.pressure[c];
        let now = (was + (cell.out - out * side) * cell.ease).max(0.0);
        if now != was {
            self.pressure[c] = now;
            self.press(cell, now - was, side, bodies);
        }
    }

    /// Give a grain the change of speed where it is.
    #[inline(always)]
    fn give(&self, g: &mut Grain, min: V, per: f32) {
        let p = [(g.at[0] - min[0]) * per, (g.at[1] - min[1]) * per];
        let c = (p[1] as usize).min(self.rows - 1) * self.cols + (p[0] as usize).min(self.cols - 1);
        let alike = if self.pressure[c] > 0.0 {
            ALIKE
        } else if self.own[c] > 0.0 {
            ALIKE_ON_TOP
        } else {
            0.0
        };
        let wide = [self.cols + 1, self.cols];
        let high = [self.rows, self.rows + 1];
        for axis in 0..2 {
            let s = &self.sides[axis];
            // From the sides' middles.
            let mut q = p;
            q[1 - axis] -= 0.5;
            let q = [q[0].max(0.0), q[1].max(0.0)];
            let (x, y) = (
                (q[0] as usize).min(wide[axis] - 1),
                (q[1] as usize).min(high[axis] - 1),
            );
            let (fx, fy) = (q[0] - x as f32, q[1] - y as f32);
            let (x1, y1) = ((x + 1).min(wide[axis] - 1), (y + 1).min(high[axis] - 1));
            let (mut sum, mut speed, mut all) = (0.0, 0.0, 0.0);
            for (x, y, k) in [
                (x, y, (1.0 - fx) * (1.0 - fy)),
                (x1, y, fx * (1.0 - fy)),
                (x, y1, (1.0 - fx) * fy),
                (x1, y1, fx * fy),
            ] {
                let i = y * wide[axis] + x;
                let side = s.all[i];
                if side.per_mass > 0.0 && side.open > 0.0 {
                    sum += k * (side.speed - s.was[i]);
                    speed += k * side.speed;
                    all += k;
                }
            }
            if all > 1e-6 {
                let v = g.speed[axis] + sum / all;
                g.speed[axis] = v + (speed / all - v) * alike;
            }
        }
    }
}
