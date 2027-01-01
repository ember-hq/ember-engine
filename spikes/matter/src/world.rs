//! The world: cells of 8 bytes in 64x64 blocks.
//!
//! One pixel is 1/24 m and a tick is 1/60 s of play, 4 s of the game's clock
//! (240 times faster than outside).
//!
//! Heat. A cell made of water keeps specific enthalpy `h`, counted in degrees
//! of ice (2.05 kJ/kg): below 0 it is ice at `h` degrees; from 0 to `MELT` it
//! is melting, at 0 degrees; above, it is water. So melting and freezing take
//! and give the real latent heat with nothing else to store. Every other
//! material keeps its temperature in `h`.
//!
//! Only `+ - * /`, comparisons and conversions are used on floats: they give
//! the same bits natively and in wasm.

use crate::mats::*;

pub const BLOCK: usize = 64;
/// 334 kJ/kg over 2.05 kJ/kgK.
pub const MELT: f32 = 163.0;
/// Water's heat over ice's: 4.18 / 2.05.
const WARM: f32 = 2.039;
/// Water at 100 degrees.
const BOIL: f32 = MELT + 100.0 * WARM;
/// 2257 kJ/kg over 2.05.
const VAPOUR: f32 = 1101.0;
/// kJ/m3 through one face per W/mK, degree and tick: 4 s / (1/24 m)2 / 1000.
const FLUX: f32 = 2.304;
const BINS: usize = 32;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(C)]
pub struct Cell {
    pub mat: u8,
    /// Life left of fire and smoke; how white a refrozen cell is.
    pub life: u8,
    /// Water in it, kg/m3 (1000 is full). Embers: fuel left.
    pub mass: u16,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x0: u16,
    pub y0: u16,
    pub x1: u16,
    pub y1: u16,
}
impl Rect {
    pub const EMPTY: Rect = Rect { x0: u16::MAX, y0: u16::MAX, x1: 0, y1: 0 };
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.x1 < self.x0
    }
    #[inline(always)]
    fn add(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
        self.x0 = self.x0.min(x0 as u16);
        self.y0 = self.y0.min(y0 as u16);
        self.x1 = self.x1.max(x1 as u16);
        self.y1 = self.y1.max(y1 as u16);
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub moved: u32,
    /// Cells looked at by the movement pass and by the heat pass.
    pub visited: u32,
    pub heated: u32,
    pub blocks_moving: u32,
    pub blocks_heating: u32,
}

pub struct World {
    pub w: usize,
    pub h: usize,
    pub bw: usize,
    pub bh: usize,
    pub cells: Vec<Cell>,
    /// Degrees, of the cells the last heat step read.
    temp: Vec<f32>,
    now: Vec<Rect>,
    next: Vec<Rect>,
    pub paint: Vec<Rect>,
    gas: Vec<Rect>,
    hot: Vec<bool>,
    hot_next: Vec<bool>,
    tops: Vec<u16>,
    k: [[f32; BINS]; COUNT],
    inv: [[f32; BINS]; COUNT],
    heat_every: u32,
    pub ambient: f32,
    /// W/m2 on the top pixel of each column: sun, or a clear night (negative).
    pub sky: f32,
    /// Flakes a tick, and how many ticks in 256 the wind pushes one aside.
    pub flakes: u32,
    pub wind: i32,
    pub tick: u32,
    rng: u32,
    /// Water that left as steam, and that came as flakes, kg/m3 cells.
    pub steam_out: u64,
    pub snow_in: u64,
    pub stats: Stats,
}

impl World {
    pub fn new(w: usize, h: usize, seed: u32, ambient: f32) -> World {
        let (bw, bh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
        let mut world = World {
            w,
            h,
            bw,
            bh,
            cells: vec![Cell { mat: AIR, life: 0, mass: 0, h: ambient }; w * h],
            temp: vec![ambient; w * h],
            now: vec![Rect::EMPTY; bw * bh],
            next: vec![Rect::EMPTY; bw * bh],
            paint: vec![Rect::EMPTY; bw * bh],
            gas: vec![Rect::EMPTY; bw * bh],
            hot: vec![false; bw * bh],
            hot_next: vec![false; bw * bh],
            tops: vec![0; w],
            k: [[0.0; BINS]; COUNT],
            inv: [[0.0; BINS]; COUNT],
            heat_every: 1,
            ambient,
            sky: 0.0,
            flakes: 0,
            wind: 0,
            tick: 0,
            rng: seed | 1,
            steam_out: 0,
            snow_in: 0,
            stats: Stats::default(),
        };
        world.set_heat_every(1);
        // A frame of stone, so no pass has to check the edges.
        for x in 0..w {
            world.cells[(h - 1) * w + x].mat = STONE;
        }
        for y in 0..h {
            world.cells[y * w].mat = STONE;
            world.cells[y * w + w - 1].mat = STONE;
        }
        world
    }

    /// Work out heat for each block one tick in `n`, the blocks taking turns.
    pub fn set_heat_every(&mut self, n: u32) {
        self.heat_every = n;
        for (m, mat) in MATS.iter().enumerate() {
            for b in 0..BINS {
                let mass = (b as f32 + 0.5) * 32.0;
                let k = if mat.h2o && mat.k == 0.0 { snow_k(mass) } else { mat.k };
                let water = if mat.h2o { 2.05 } else { 4.18 };
                let mut inv = 1.0 / (mat.heat_capacity + if m == EMBER as usize { 0.0 } else { mass * water });
                // The step is stable while a cell trades under a quarter of
                // the difference with each side.
                let most = 0.22 / (FLUX * n as f32 * k);
                if inv > most {
                    inv = most;
                }
                self.k[m][b] = k * FLUX * n as f32;
                self.inv[m][b] = inv;
            }
        }
    }

    #[inline(always)]
    fn rand(&mut self) -> u32 {
        let mut s = self.rng;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.rng = s;
        s
    }
    /// True `n` times in 256.
    #[inline(always)]
    fn dice(&mut self, n: u32) -> bool {
        (self.rand() >> 11) & 255 < n
    }

    #[inline(always)]
    fn mat(&self, p: usize) -> u8 {
        self.cells[p].mat
    }

    /// Something changed at x, y: look at it and round it next tick.
    #[inline(always)]
    pub fn mark(&mut self, x: usize, y: usize) {
        let (x0, y0) = (x.saturating_sub(1), y.saturating_sub(1));
        let (x1, y1) = ((x + 1).min(self.w - 1), (y + 1).min(self.h - 1));
        let (a, b, c, d) = (x0 / BLOCK, x1 / BLOCK, y0 / BLOCK, y1 / BLOCK);
        for by in c..=d {
            for bx in a..=b {
                let i = by * self.bw + bx;
                self.next[i].add(
                    x0.max(bx * BLOCK),
                    y0.max(by * BLOCK),
                    x1.min(bx * BLOCK + BLOCK - 1),
                    y1.min(by * BLOCK + BLOCK - 1),
                );
            }
        }
        self.hot[(y / BLOCK) * self.bw + x / BLOCK] = true;
    }

    /// Only its look changed.
    #[inline(always)]
    fn repaint(&mut self, x: usize, y: usize) {
        self.paint[(y / BLOCK) * self.bw + x / BLOCK].add(x, y, x, y);
    }

    pub fn put(&mut self, x: usize, y: usize, cell: Cell) {
        if x == 0 || y == 0 || x >= self.w - 1 || y >= self.h - 1 {
            return;
        }
        self.cells[y * self.w + x] = cell;
        self.mark(x, y);
    }

    /// A boot, a sled runner: loose snow under it becomes packed snow. Two
    /// pixels make one, so the surface drops.
    pub fn press(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        if self.mat(p) == SNOW && self.mat(p + self.w) == SNOW {
            let (a, b) = (self.cells[p], self.cells[p + self.w]);
            let mass = a.mass + b.mass;
            if mass <= 700 {
                let h = (a.h * a.mass as f32 + b.h * b.mass as f32) / mass as f32;
                self.cells[p + self.w] = Cell { mat: PACKED, life: 0, mass, h };
                self.cells[p] = Cell { mat: AIR, life: 0, mass: 0, h: self.ambient };
                self.mark(x, y);
                self.mark(x, y + 1);
            }
        }
    }

    pub fn wake_all(&mut self) {
        for by in 0..self.bh {
            for bx in 0..self.bw {
                let i = by * self.bw + bx;
                self.next[i].add(
                    bx * BLOCK,
                    by * BLOCK,
                    (bx * BLOCK + BLOCK - 1).min(self.w - 1),
                    (by * BLOCK + BLOCK - 1).min(self.h - 1),
                );
                self.paint[i] = self.next[i];
                self.hot[i] = true;
            }
        }
        for x in 0..self.w {
            self.tops[x] = 1;
        }
    }

    pub fn set_ambient(&mut self, t: f32) {
        self.ambient = t;
        self.hot.fill(true);
    }

    pub fn step(&mut self) {
        self.stats = Stats::default();
        self.step_move();
        self.step_heat();
        self.tick = self.tick.wrapping_add(1);
    }

    // ---- movement -------------------------------------------------------

    pub fn step_move(&mut self) {
        std::mem::swap(&mut self.now, &mut self.next);
        self.next.fill(Rect::EMPTY);
        self.gas.fill(Rect::EMPTY);
        for r in &self.now {
            if !r.is_empty() {
                self.stats.blocks_moving += 1;
                self.stats.visited += (r.x1 - r.x0 + 1) as u32 * (r.y1 - r.y0 + 1) as u32;
            }
        }
        // What falls: rows from the bottom up, left or right first in turn.
        for by in (0..self.bh).rev() {
            let blocks = by * self.bw..(by + 1) * self.bw;
            if self.now[blocks.clone()].iter().all(|r| r.is_empty()) {
                continue;
            }
            let top = (by * BLOCK).max(1);
            let bottom = (by * BLOCK + BLOCK - 1).min(self.h - 2);
            for y in (top..=bottom).rev() {
                let right = (y as u32 + self.tick) & 1 == 0;
                for n in 0..self.bw {
                    let i = blocks.start + if right { n } else { self.bw - 1 - n };
                    let r = self.now[i];
                    if (y as u16) < r.y0 || (y as u16) > r.y1 {
                        continue;
                    }
                    let (x0, x1) = ((r.x0 as usize).max(1), (r.x1 as usize).min(self.w - 2));
                    if right {
                        let mut x = x0;
                        while x <= x1 {
                            let m = self.mat(y * self.w + x);
                            if m >= ASH || m >= SMOKE && m <= FIRE {
                                x += self.fall(x, y, m, 1, i) as usize;
                            }
                            x += 1;
                        }
                    } else {
                        let mut x = x1 as isize;
                        while x >= x0 as isize {
                            let m = self.mat(y * self.w + x as usize);
                            if m >= ASH || m >= SMOKE && m <= FIRE {
                                x -= self.fall(x as usize, y, m, -1, i) as isize;
                            }
                            x -= 1;
                        }
                    }
                }
            }
        }
        self.rise();
        self.snowfall();
        for (p, n) in self.paint.iter_mut().zip(&self.next) {
            if !n.is_empty() {
                p.add(n.x0 as usize, n.y0 as usize, n.x1 as usize, n.y1 as usize);
            }
        }
    }

    #[inline(always)]
    fn swap(&mut self, p: usize, q: usize) {
        self.cells.swap(p, q);
        self.stats.moved += 1;
    }

    /// Moves one falling cell. True when it went one pixel sideways the way
    /// the row is read: the caller steps over it.
    #[inline(always)]
    fn fall(&mut self, x: usize, y: usize, m: u8, way: isize, block: usize) -> bool {
        let w = self.w;
        let p = y * w + x;
        if m <= FIRE {
            self.gas[block].add(x, y, x, y);
            return false;
        }
        let dn = p + w;
        let below = self.mat(dn);
        match m {
            SNOW | ASH => {
                if open(below) {
                    // A flake that is free drifts with the wind.
                    if self.wind != 0 && self.dice(self.wind.unsigned_abs()) {
                        let mut s = (p as isize + self.wind.signum() as isize) as usize;
                        // Out on one side, in on the other.
                        if x == w - 2 && self.wind > 0 {
                            s = y * w + 1;
                        } else if x == 1 && self.wind < 0 {
                            s = y * w + w - 2;
                        }
                        if open(self.mat(s)) {
                            self.swap(p, s);
                            self.mark(x, y);
                            self.mark(s - y * w, y);
                            return s.abs_diff(p) == 1 && self.wind.signum() as isize == way;
                        }
                    }
                    self.swap(p, dn);
                    self.mark(x, y);
                    self.mark(x, y + 1);
                    return false;
                }
                // Wet snow sticks (over 8% of it melted).
                if m == SNOW && self.cells[p].h > MELT * 0.08 {
                    return false;
                }
                let d: isize = if self.rand() & 1024 == 0 { 1 } else { -1 };
                for d in [d, -d] {
                    let (s, sd) = ((p as isize + d) as usize, (dn as isize + d) as usize);
                    if open(self.mat(s)) && open(self.mat(sd)) {
                        if self.dice(90) {
                            self.swap(p, sd);
                            self.mark((x as isize + d) as usize, y + 1);
                        }
                        self.mark(x, y);
                        return false;
                    }
                }
                false
            }
            WATER => self.flow(x, y, p, dn, below, way),
            ICE => {
                // A loose piece falls; one that touches anything holds.
                if open(below) && open(self.mat(p - 1)) && open(self.mat(p + 1)) && open(self.mat(p - w)) {
                    self.swap(p, dn);
                    self.mark(x, y);
                    self.mark(x, y + 1);
                }
                false
            }
            _ => false,
        }
    }

    /// Puts all or part of the water at `p` into the water at `q`.
    #[inline(always)]
    fn pour(&mut self, p: usize, q: usize, n: u16) {
        let (a, b) = (self.cells[p], self.cells[q]);
        let mass = b.mass + n;
        self.cells[q].h = (a.h * n as f32 + b.h * b.mass as f32) / mass as f32;
        self.cells[q].mass = mass;
        self.cells[p].mass -= n;
        if self.cells[p].mass == 0 {
            self.cells[p] = Cell { mat: AIR, life: 0, mass: 0, h: self.ambient };
        }
    }

    #[inline(always)]
    fn flow(&mut self, x: usize, y: usize, p: usize, dn: usize, below: u8, way: isize) -> bool {
        let w = self.w;
        let c = self.cells[p];
        if open(below) {
            // A small drop hangs under ice or wood for a while: icicles.
            let up = self.mat(p - w);
            if c.mass < 500 && (up == ICE || up == WOOD) && !self.dice(3) {
                self.mark(x, y);
                return false;
            }
            self.swap(p, dn);
            self.mark(x, y);
            self.mark(x, y + 1);
            return false;
        }
        if below == WATER && self.cells[dn].mass < 1000 {
            let n = c.mass.min(1000 - self.cells[dn].mass);
            self.pour(p, dn, n);
            self.stats.moved += 1;
            self.mark(x, y);
            self.mark(x, y + 1);
            return false;
        }
        if below == SNOW && self.cells[dn].h > -2.0 {
            // Meltwater sinks through snow that is about to melt.
            if self.dice(64) {
                self.swap(p, dn);
                self.mark(x, y + 1);
            }
            self.mark(x, y);
            return false;
        }
        let d: isize = if self.rand() & 1024 == 0 { 1 } else { -1 };
        for d in [d, -d] {
            let s = (p as isize + d) as usize;
            let sx = (x as isize + d) as usize;
            let side = self.mat(s);
            if open(side) {
                if open(self.mat(s + w)) {
                    self.swap(p, s + w);
                    self.mark(x, y);
                    self.mark(sx, y + 1);
                    return false;
                }
                // Surface tension: a thin film stays where it is.
                if c.mass > 120 {
                    let half = c.mass / 2;
                    self.cells[s] = Cell { mass: half, ..c };
                    self.cells[p].mass -= half;
                    self.stats.moved += 1;
                    self.mark(x, y);
                    self.mark(sx, y);
                    return d == way;
                }
            } else if side == WATER {
                let other = self.cells[s].mass;
                if c.mass > other + 24 {
                    self.pour(p, s, (c.mass - other) / 2);
                    self.stats.moved += 1;
                    self.mark(x, y);
                    self.mark(sx, y);
                    return d == way;
                }
            }
        }
        false
    }

    /// Fire, smoke and steam, from the top down.
    fn rise(&mut self) {
        for i in 0..self.gas.len() {
            let r = self.gas[i];
            if r.is_empty() {
                continue;
            }
            for y in r.y0 as usize..=r.y1 as usize {
                for x in r.x0 as usize..=r.x1 as usize {
                    let p = y * self.w + x;
                    let c = self.cells[p];
                    if c.mat == AIR || c.mat > FIRE {
                        continue;
                    }
                    self.mark(x, y);
                    let fade = match c.mat {
                        FIRE => 6,
                        SMOKE => self.rand() as u8 & 1,
                        _ => self.rand() as u8 & 3,
                    };
                    if y <= 1 || c.life <= fade {
                        if c.mat == STEAM {
                            self.steam_out += c.mass as u64;
                        }
                        let smokes = c.mat == FIRE && y > 1 && self.dice(40);
                        self.cells[p] = Cell { mat: if smokes { SMOKE } else { AIR }, life: 220, mass: 0, h: c.h };
                        if !smokes {
                            self.cells[p].life = 0;
                        }
                        continue;
                    }
                    self.cells[p].life = c.life - fade;
                    let s = (self.rand() >> 9) & 255;
                    let up = p - self.w;
                    let q = match s {
                        0..150 => up,
                        150..185 => up - 1,
                        185..220 => up + 1,
                        220..238 => (p as i32 + self.wind.signum()) as usize,
                        _ => continue,
                    };
                    if self.mat(q) == AIR {
                        self.swap(p, q);
                        self.mark(q % self.w, q / self.w);
                    }
                }
            }
        }
    }

    fn snowfall(&mut self) {
        for _ in 0..self.flakes {
            let x = 1 + self.rand() as usize % (self.w - 2);
            if self.mat(self.w + x) == AIR {
                self.put(x, 1, Cell { mat: SNOW, life: 0, mass: 100, h: self.ambient.min(-0.5) });
                self.snow_in += 100;
            }
        }
    }

    // ---- heat -----------------------------------------------------------

    #[inline(always)]
    fn degrees(c: &Cell) -> f32 {
        if c.mat >= SNOW {
            if c.h < 0.0 {
                c.h
            } else if c.h > MELT {
                (c.h - MELT) * (1.0 / WARM)
            } else {
                0.0
            }
        } else {
            c.h
        }
    }

    pub fn step_heat(&mut self) {
        let n = self.heat_every;
        let slice = self.tick % n;
        self.sky_heat(slice);
        // This turn's blocks: warm ones and their neighbours.
        let mut list = Vec::with_capacity(self.bw * self.bh);
        for by in 0..self.bh {
            for bx in 0..self.bw {
                let i = by * self.bw + bx;
                if (bx + by * 3) as u32 % n != slice {
                    continue;
                }
                let near = self.hot[i]
                    || bx > 0 && self.hot[i - 1]
                    || bx + 1 < self.bw && self.hot[i + 1]
                    || by > 0 && self.hot[i - self.bw]
                    || by + 1 < self.bh && self.hot[i + self.bw];
                if near {
                    list.push((bx, by, i));
                }
            }
        }
        let bounds = |bx: usize, by: usize| {
            (
                (bx * BLOCK).max(1),
                (by * BLOCK).max(1),
                (bx * BLOCK + BLOCK).min(self.w - 1),
                (by * BLOCK + BLOCK).min(self.h - 1),
            )
        };
        let list: Vec<_> = list.into_iter().map(|(bx, by, i)| (i, bounds(bx, by))).collect();
        for &(_, (x0, y0, x1, y1)) in &list {
            for y in y0 - 1..=y1 {
                let row = y * self.w;
                let cells = &self.cells[row + x0 - 1..=row + x1];
                for (t, c) in self.temp[row + x0 - 1..=row + x1].iter_mut().zip(cells) {
                    *t = Self::degrees(c);
                }
            }
        }
        // After every block is read: the next block reads the corner again.
        for &(_, (x0, y0, x1, y1)) in &list {
            // No heat crosses the world's edges: the frame is as warm as what
            // it touches. (Held at one temperature, it froze puddles for good.)
            let w = self.w;
            if y0 == 1 {
                self.temp.copy_within(w + x0..w + x1, x0);
            }
            if y1 == self.h - 1 {
                self.temp.copy_within((y1 - 1) * w + x0..(y1 - 1) * w + x1, y1 * w + x0);
            }
            for y in y0..y1 {
                if x0 == 1 {
                    self.temp[y * w] = self.temp[y * w + 1];
                }
                if x1 == w - 1 {
                    self.temp[y * w + w - 1] = self.temp[y * w + w - 2];
                }
            }
        }
        for &(i, (x0, y0, x1, y1)) in &list {
            self.stats.blocks_heating += 1;
            self.stats.heated += ((x1 - x0) * (y1 - y0)) as u32;
            let most = self.heat_block(x0, y0, x1, y1);
            self.hot_next[i] = most > 0.0004 * n as f32;
        }
        for &(i, _) in &list {
            self.hot[i] = self.hot_next[i];
        }
        // Change of state, sparks and steam touch neighbours: after the flux.
        for &(_, (x0, y0, x1, y1)) in &list {
            for y in y0..y1 {
                for x in x0..x1 {
                    let c = self.cells[y * self.w + x];
                    if c.mat >= WOOD && c.mat != ASH {
                        self.change(x, y, c);
                    }
                }
            }
        }
    }

    /// Heat through the four sides of every cell. The most any changed.
    fn heat_block(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
        let w = self.w;
        // Air is at its own temperature again a pixel or two from a surface:
        // that is what makes it 7 to 14 W/m2K. Flames and smoke keep theirs.
        let relax = (0.15 * self.heat_every as f32).min(0.5);
        let gas_relax = 0.01 * self.heat_every as f32;
        let ambient = self.ambient;
        let mut most = 0.0f32;
        let len = x1 - x0;
        // Conductivity of the row above, this row and the row below.
        let mut above = [0.0f32; BLOCK + 2];
        let mut here = [0.0f32; BLOCK + 2];
        let mut below = [0.0f32; BLOCK + 2];
        let load = |out: &mut [f32; BLOCK + 2], cells: &[Cell], k: &[[f32; BINS]; COUNT], y: usize| {
            for (o, c) in out[..len + 2].iter_mut().zip(&cells[y * w + x0 - 1..]) {
                *o = k[c.mat as usize][(c.mass >> 5) as usize & (BINS - 1)];
            }
        };
        load(&mut above, &self.cells, &self.k, y0 - 1);
        load(&mut here, &self.cells, &self.k, y0);
        let mut flux = [0.0f32; BLOCK];
        #[inline(always)]
        fn lesser(a: f32, b: f32) -> f32 {
            if a < b { a } else { b }
        }
        for y in y0..y1 {
            load(&mut below, &self.cells, &self.k, y + 1);
            let t = &self.temp[y * w + x0 - 1..y * w + x1 + 1];
            let tu = &self.temp[(y - 1) * w + x0..(y - 1) * w + x1];
            let td = &self.temp[(y + 1) * w + x0..(y + 1) * w + x1];
            for i in 0..len {
                let (k, c) = (here[i + 1], t[i + 1]);
                flux[i] = lesser(k, here[i]) * (t[i] - c)
                    + lesser(k, here[i + 2]) * (t[i + 2] - c)
                    + lesser(k, above[i + 1]) * (tu[i] - c)
                    + lesser(k, below[i + 1]) * (td[i] - c);
            }
            let row = &mut self.cells[y * w + x0..y * w + x1];
            for (c, f) in row.iter_mut().zip(&flux) {
                let mut dh = f * self.inv[c.mat as usize][(c.mass >> 5) as usize & (BINS - 1)];
                if c.mat <= FIRE {
                    dh += (ambient - c.h) * if c.mat == AIR { relax } else { gas_relax };
                }
                c.h += dh;
                let a = if dh < 0.0 { -dh } else { dh };
                if a > most {
                    most = a;
                }
            }
            std::mem::swap(&mut above, &mut here);
            std::mem::swap(&mut here, &mut below);
        }
        most
    }

    /// Sun or a clear night sky on the top pixel of each column.
    fn sky_heat(&mut self, slice: u32) {
        if self.sky == 0.0 {
            return;
        }
        // 4 s over a pixel, for the ticks since this column's last turn.
        let kj = self.sky * 0.096 * self.heat_every as f32;
        for x in (1 + slice as usize..self.w - 1).step_by(self.heat_every as usize) {
            // Go on from where the top was: it moves a pixel or two.
            let mut y = self.tops[x].max(1) as usize;
            if !open(self.mat(y * self.w + x)) {
                while y > 1 && !open(self.mat((y - 1) * self.w + x)) {
                    y -= 1;
                }
            } else {
                while y < self.h - 1 && open(self.mat(y * self.w + x)) {
                    y += 1;
                }
            }
            self.tops[x] = y as u16;
            if y < self.h - 1 {
                self.warm(x, y, kj);
            }
        }
    }

    /// Gives a cell `kj` kJ/m3 of heat.
    #[inline(always)]
    fn warm(&mut self, x: usize, y: usize, kj: f32) {
        let c = &mut self.cells[y * self.w + x];
        let own = MATS[c.mat as usize].heat_capacity;
        c.h += kj / if c.mat >= SNOW { (c.mass.max(16)) as f32 * 2.05 } else { own + c.mass as f32 * 4.18 };
        self.hot[(y / BLOCK) * self.bw + x / BLOCK] = true;
    }

    /// Puts a new gas in the air next to `p`.
    fn emit(&mut self, x: usize, y: usize, c: Cell) -> bool {
        let p = y * self.w + x;
        for q in [p - self.w, p - 1, p + 1, p - self.w - 1, p - self.w + 1] {
            if self.mat(q) == AIR {
                self.cells[q] = c;
                self.mark(q % self.w, q / self.w);
                return true;
            }
        }
        false
    }

    /// A ray of heat from a glowing cell: it lands on the first thing it meets.
    fn ray(&mut self, x: usize, y: usize) {
        const DIRS: [(i32, i32); 24] = [
            (64, 0), (62, 17), (55, 32), (45, 45), (32, 55), (17, 62), (0, 64), (-17, 62),
            (-32, 55), (-45, 45), (-55, 32), (-62, 17), (-64, 0), (-62, -17), (-55, -32), (-45, -45),
            (-32, -55), (-17, -62), (0, -64), (17, -62), (32, -55), (45, -45), (55, -32), (62, -17),
        ];
        let turn = self.rand();
        let (dx, dy) = DIRS[(turn >> 8) as usize % 24];
        let jitter = ((turn >> 16) & 15) as i32 - 8;
        let (mut fx, mut fy) = ((x as i32) * 64 + 32, (y as i32) * 64 + 32);
        for _ in 0..90 {
            fx += dx + jitter / 2;
            fy += dy - jitter / 2;
            let (px, py) = ((fx >> 6) as usize, (fy >> 6) as usize);
            if fx < 64 || fy < 64 || px >= self.w - 1 || py >= self.h - 1 {
                return;
            }
            let m = self.mat(py * self.w + px);
            if !open(m) {
                if m != EMBER {
                    self.warm(px, py, 4400.0);
                }
                return;
            }
        }
    }

    /// Melting, freezing, boiling, drying, catching fire, burning out.
    fn change(&mut self, x: usize, y: usize, c: Cell) {
        let p = y * self.w + x;
        let n = self.heat_every;
        match c.mat {
            SNOW | PACKED | ICE => {
                if c.h >= MELT {
                    self.cells[p].mat = WATER;
                    self.mark(x, y);
                } else if c.h > 0.0 {
                    self.repaint(x, y);
                }
            }
            WATER => {
                if c.h <= 0.0 {
                    self.cells[p].mat = ICE;
                    self.mark(x, y);
                } else if c.h > BOIL + 4.0 {
                    let gone = ((c.mass as f32 * (c.h - BOIL) / VAPOUR) as u16).clamp(1, c.mass);
                    let steam = Cell { mat: STEAM, life: 200, mass: gone, h: 100.0 };
                    if gone >= 8 && self.emit(x, y, steam) {
                        self.cells[p].mass -= gone;
                        self.cells[p].h = BOIL;
                        if self.cells[p].mass == 0 {
                            self.cells[p] = Cell { mat: AIR, life: 0, mass: 0, h: 100.0 };
                        }
                        self.mark(x, y);
                    }
                }
            }
            WOOD => {
                if c.mass > 0 && c.h > 104.0 {
                    // The heat goes into steam before the wood gets hotter.
                    let spare = (c.h - 100.0) * (850.0 + c.mass as f32 * 4.18);
                    let gone = ((spare / 2257.0) as u16).clamp(1, c.mass);
                    if gone >= 4 || gone == c.mass {
                        let steam = Cell { mat: STEAM, life: 160, mass: gone, h: 100.0 };
                        if self.emit(x, y, steam) {
                            self.cells[p].mass -= gone;
                            self.cells[p].h = 100.0;
                            self.mark(x, y);
                        }
                    }
                } else if c.mass == 0 && c.h > 210.0 {
                    if self.dice(3 * n) {
                        self.emit(x, y, Cell { mat: SMOKE, life: 220, mass: 0, h: 120.0 });
                    }
                    if c.h > 290.0 {
                        self.cells[p] = Cell { mat: EMBER, life: 0, mass: 1000, h: 650.0 };
                        self.mark(x, y);
                    }
                }
            }
            EMBER => {
                let w = self.w;
                let air = open(self.mat(p - w)) || open(self.mat(p - 1)) || open(self.mat(p + 1));
                self.cells[p].h = if air { 700.0 } else { 560.0 };
                self.repaint(x, y);
                let burn = if air { 40 } else { 10 };
                if self.dice((burn * n).min(256)) {
                    let left = c.mass.saturating_sub(1);
                    self.cells[p].mass = left;
                    if left == 0 {
                        let ash = self.dice(64);
                        self.cells[p] = Cell { mat: if ash { ASH } else { AIR }, life: 0, mass: 0, h: 80.0 };
                        self.mark(x, y);
                        self.mark(x, y - 1);
                        return;
                    }
                }
                if air {
                    if self.dice((c.mass as u32 / 14 * n).min(200)) {
                        let life = 120 + (self.rand() & 127) as u8;
                        self.emit(x, y, Cell { mat: FIRE, life, mass: 0, h: 800.0 });
                    }
                    if self.dice(16 * n) {
                        self.ray(x, y);
                    }
                }
            }
            _ => {}
        }
    }

    // ---- counting -------------------------------------------------------

    /// Water in the world, kg/m3 cells: snow, ice, water, steam and wet wood.
    pub fn water(&self) -> u64 {
        self.cells.iter().filter(|c| c.mat >= SNOW || c.mat == STEAM || c.mat == WOOD).map(|c| c.mass as u64).sum()
    }
    pub fn count(&self, mat: u8) -> usize {
        self.cells.iter().filter(|c| c.mat == mat).count()
    }
    pub fn asleep(&self) -> bool {
        self.next.iter().all(|r| r.is_empty()) && !self.hot.iter().any(|&h| h)
    }
    pub fn still(&self) -> bool {
        self.next.iter().all(|r| r.is_empty())
    }
    /// FNV-1a over every cell, heat bits included.
    pub fn hash(&self) -> u32 {
        let mut a = 0x811c_9dc5u32;
        for c in &self.cells {
            for v in [c.mat as u32 | (c.life as u32) << 8 | (c.mass as u32) << 16, c.h.to_bits()] {
                a = (a ^ v).wrapping_mul(0x0100_0193);
            }
        }
        a
    }

    /// Bench only: swaps `n` random pairs above the ground.
    pub fn stir(&mut self, n: usize) {
        let rows = self.h * 8 / 10 - 2;
        for _ in 0..n {
            let a = (1 + self.rand() as usize % rows) * self.w + 1 + self.rand() as usize % (self.w - 2);
            let b = (1 + self.rand() as usize % rows) * self.w + 1 + self.rand() as usize % (self.w - 2);
            self.cells.swap(a, b);
        }
        self.wake_all();
    }
}
