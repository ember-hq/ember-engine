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

use crate::bodies::Held;
use crate::events::{A_FALL, Happening, Notes};
use crate::footing::pack;
use crate::glow::Spot;
use crate::ground::{self, thawed};
use crate::laid::Breath;
use crate::lumps::{Lumps, stiff};
use crate::mats::*;
use crate::window::{Clock, Window};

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
pub(crate) const FLUX: f32 = 2.304;
/// What a surface gives the air, 10 W/m2 for each degree: kJ/m3 a step.
pub(crate) const LOSS: f32 = 0.96;
pub(crate) const BINS: usize = 32;
/// The most water a pixel of soil drinks, and from where on it is mud.
pub(crate) const SOAKED: u16 = 400;
pub(crate) const MUD: u16 = 250;
/// Snow settles until it holds this much, kg/m3.
pub(crate) const SETTLED: u16 = 250;
/// The share melted from where on snow is slush.
pub(crate) const SLUSH: f32 = 0.15;
/// The water in char that was doused, kg/m3: its `life`.
const WET_CHAR: u8 = 200;
/// Snow this heavy takes no more water, kg/m3.
pub(crate) const SOAKED_SNOW: u16 = 700;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(C)]
pub struct Cell {
    pub mat: u8,
    /// Life left of fire and smoke; water in char; frost on wood and stone, kg/m3; what soil
    /// is besides (`ground.rs`).
    pub life: u8,
    /// Water in it, kg/m3 (1000 is full). Embers and char: fuel left. Wood,
    /// embers and char have their tone in the high bits (`laid.rs`).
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
    pub const EMPTY: Rect = Rect {
        x0: u16::MAX,
        y0: u16::MAX,
        x1: 0,
        y1: 0,
    };
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.x1 < self.x0
    }
    #[inline(always)]
    pub(crate) fn add(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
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
    /// Pixels looked at to learn what holds a lump.
    pub searched: u32,
}

pub struct World {
    pub w: usize,
    pub h: usize,
    pub bw: usize,
    pub bh: usize,
    pub cells: Vec<Cell>,
    /// Degrees, of the cells the last heat step read.
    temp: Vec<f32>,
    pub(crate) now: Vec<Rect>,
    pub(crate) next: Vec<Rect>,
    pub(crate) paint: Vec<Rect>,
    /// What changed since `changed` was last asked, by block.
    pub(crate) felt: Vec<Rect>,
    gas: Vec<Rect>,
    pub(crate) hot: Vec<bool>,
    hot_next: Vec<bool>,
    pub(crate) tops: Vec<u16>,
    /// What glows, by block (`glow.rs`).
    pub(crate) embers: Vec<Spot>,
    pub(crate) flames: Vec<Spot>,
    /// What happened, when somebody listens (`events.rs`).
    pub(crate) notes: Notes,
    pub(crate) k: [[f32; BINS]; COUNT],
    pub(crate) inv: [[f32; BINS]; COUNT],
    pub(crate) heat_every: u32,
    pub ambient: f32,
    /// How warm the ground is far below, and how deep the frost is where a
    /// scene puts ground (`ground.rs`).
    pub(crate) deep: Option<f32>,
    pub(crate) frost_depth: f32,
    /// W/m2 of sun on the top pixel of each column, before what it throws
    /// back; negative: what a clear night takes from it.
    pub sky: f32,
    /// How many times faster than nature water freezes and melts.
    pub(crate) water_speed: f32,
    /// How many times faster than nature wood dries, catches and burns. At 1
    /// a pixel of ember with air lasts 107 s.
    pub(crate) fire_speed: f32,
    /// Column the settling pass looks at next.
    settle_at: usize,
    /// Flakes a tick, and how many ticks in 256 the wind pushes one aside.
    pub flakes: u32,
    pub wind: i32,
    pub tick: u32,
    pub(crate) rng: u32,
    /// Water that left as steam, and that came as flakes, kg/m3 cells.
    pub steam_out: u64,
    pub snow_in: u64,
    pub stats: Stats,
    /// The bodies that hold matter back.
    pub(crate) held: Held,
    /// What was cut free (`lumps.rs`).
    pub(crate) lumps: Lumps,
    /// The colours of laid wood, and how long each burns (`laid.rs`).
    pub(crate) tones: Vec<u32>,
    pub(crate) breath: Option<Breath>,
    /// The pixels that are stepped, all but the frame; with a window, all but
    /// its sleeping blocks.
    pub(crate) live: Rect,
    /// What makes the box a window on a larger world (`window.rs`).
    pub(crate) window: Option<Box<Window>>,
    pub(crate) clock: Clock,
}

/// The part of `LOSS` that the heat steps take from a pixel that conducts `k`,
/// with what the air beside it holds back.
fn gets_through(k: f32) -> f32 {
    1.0 / (1.0 / (k * FLUX) + 0.31)
}

/// Slush or water that froze: a crust, or ice.
pub(crate) fn snow_or_ice(c: Cell) -> Cell {
    let mat = match c.mat {
        SNOW | PACKED if c.life == 0 => c.mat,
        SNOW if c.mass < 400 => PACKED,
        _ => ICE,
    };
    Cell { mat, life: 0, ..c }
}

impl World {
    pub fn new(w: usize, h: usize, seed: u32, ambient: f32) -> World {
        let (bw, bh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
        let mut world = World {
            w,
            h,
            bw,
            bh,
            cells: vec![
                Cell {
                    mat: AIR,
                    life: 0,
                    mass: 0,
                    h: ambient
                };
                w * h
            ],
            temp: vec![ambient; w * h],
            now: vec![Rect::EMPTY; bw * bh],
            next: vec![Rect::EMPTY; bw * bh],
            paint: vec![Rect::EMPTY; bw * bh],
            felt: vec![Rect::EMPTY; bw * bh],
            gas: vec![Rect::EMPTY; bw * bh],
            hot: vec![false; bw * bh],
            hot_next: vec![false; bw * bh],
            tops: vec![0; w],
            embers: vec![Spot::default(); bw * bh],
            flames: vec![Spot::default(); bw * bh],
            notes: Notes::default(),
            k: [[0.0; BINS]; COUNT],
            inv: [[0.0; BINS]; COUNT],
            heat_every: 1,
            ambient,
            deep: None,
            frost_depth: 0.0,
            sky: 0.0,
            water_speed: 1.0,
            fire_speed: 1.0,
            settle_at: 1,
            flakes: 0,
            wind: 0,
            tick: 0,
            rng: seed | 1,
            steam_out: 0,
            snow_in: 0,
            stats: Stats::default(),
            live: Rect {
                x0: 1,
                y0: 1,
                x1: w as u16 - 2,
                y1: h as u16 - 2,
            },
            window: None,
            clock: Clock::default(),
            held: Held::default(),
            lumps: Lumps::default(),
            tones: Vec::new(),
            breath: None,
        };
        world.set_heat_every(1);
        world.frame();
        world
    }

    /// A frame of stone, so no pass has to check the edges.
    pub(crate) fn frame(&mut self) {
        let (w, h) = (self.w, self.h);
        for x in 0..w {
            self.cells[(h - 1) * w + x].mat = STONE;
        }
        for y in 0..h {
            self.cells[y * w].mat = STONE;
            self.cells[y * w + w - 1].mat = STONE;
        }
    }

    /// Work out heat for each block one tick in `n`, the blocks taking turns.
    pub fn set_heat_every(&mut self, n: u32) {
        self.heat_every = n.max(1);
        self.tune();
    }

    /// How many times faster than nature water melts and freezes.
    pub fn set_water_speed(&mut self, speed: f32) {
        self.water_speed = speed.clamp(0.1, 16.0);
        self.tune();
    }

    /// How many times faster than nature wood dries, catches and burns.
    pub fn set_fire_speed(&mut self, speed: f32) {
        self.fire_speed = speed.clamp(0.1, 16.0);
        self.tune();
    }

    fn tune(&mut self) {
        let n = self.heat_every;
        for (m, mat) in MATS.iter().enumerate() {
            for b in 0..BINS {
                let mass = (b as f32 + 0.5) * 32.0;
                let k = if mat.h2o && mat.k == 0.0 {
                    snow_k(mass)
                } else {
                    mat.k
                };
                let water = if mat.h2o { 2.05 } else { 4.18 };
                let burnt = m == EMBER as usize || m == CHAR as usize;
                let mut inv = 1.0 / (mat.heat_capacity + if burnt { 0.0 } else { mass * water });
                if mat.h2o || m == SOIL as usize && b as u16 >= ground::HOLDS_WATER >> 5 {
                    inv *= self.water_speed;
                } else if m == WOOD as usize || m == CHAR as usize {
                    inv *= self.fire_speed;
                }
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
    pub(crate) fn rand(&mut self) -> u32 {
        let mut s = self.rng;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.rng = s;
        s
    }
    /// True `n` times in 65536.
    #[inline(always)]
    fn rarely(&mut self, n: u32) -> bool {
        (self.rand() >> 7) & 0xffff < n
    }
    /// True `n` times in 256.
    #[inline(always)]
    pub(crate) fn dice(&mut self, n: u32) -> bool {
        (self.rand() >> 11) & 255 < n
    }

    #[inline(always)]
    pub(crate) fn mat(&self, p: usize) -> u8 {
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
    pub(crate) fn repaint(&mut self, x: usize, y: usize) {
        let i = (y / BLOCK) * self.bw + x / BLOCK;
        self.paint[i].add(x, y, x, y);
        self.felt[i].add(x, y, x, y);
    }

    /// Only what it holds changed.
    pub(crate) fn feel(&mut self, x: usize, y: usize) {
        self.felt[(y / BLOCK) * self.bw + x / BLOCK].add(x, y, x, y);
    }

    pub fn put(&mut self, x: usize, y: usize, cell: Cell) {
        self.write_cell(x, y, cell);
    }

    /// [`put`](Self::put); `false` where nothing can be written.
    pub(crate) fn write_cell(&mut self, x: usize, y: usize, mut cell: Cell) -> bool {
        if !self.inside(x as i32, y as i32) || !self.write(x, y) {
            return false;
        }
        if cell.mat == SOIL {
            cell.life &= !ground::WARM;
            cell.life |= ground::WARM * thawed(&cell) as u8;
        }
        let p = y * self.w + x;
        if cell.mat != SOIL && stiff(&self.cells[p]) && !stiff(&cell) {
            self.cut(p);
        }
        self.cells[p] = cell;
        self.held.wrote(p);
        self.touched(x, y);
        true
    }

    /// Something changed between two steps: the step looks at it, and it is
    /// drawn even if nothing moves.
    pub(crate) fn touched(&mut self, x: usize, y: usize) {
        self.mark(x, y);
        // The pixel under it may have lost or gained its lit edge.
        self.repaint(x, y);
        self.repaint(x, (y + 1).min(self.h - 1));
    }

    /// A boot, a sled runner: loose snow under it becomes packed snow. Two
    /// pixels make one, so the surface drops.
    pub fn press(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        if self.mat(p) == SNOW && self.mat(p + self.w) == SNOW {
            let (a, b) = (self.cells[p], self.cells[p + self.w]);
            if a.mass + b.mass <= 700 && self.write(x, y) && self.write(x, y + 1) {
                self.cells[p + self.w] = pack(a, b);
                self.cells[p] = Cell {
                    mat: AIR,
                    life: 0,
                    mass: 0,
                    h: self.ambient,
                };
                self.touched(x, y);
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
                self.felt[i] = self.next[i];
                self.hot[i] = true;
            }
        }
        for x in 0..self.w {
            self.tops[x] = 1;
        }
    }

    /// The parts that changed since this was last asked, at most one for each
    /// block. Matter at rest gives none.
    pub fn changed(&mut self, out: &mut Vec<Rect>) {
        out.clear();
        for r in self.felt.iter_mut().filter(|r| !r.is_empty()) {
            out.push(std::mem::replace(r, Rect::EMPTY));
        }
    }

    /// Draws all of it the next time, for a picture that starts empty.
    pub fn redraw(&mut self) {
        for (i, r) in self.paint.iter_mut().enumerate() {
            let (x, y) = (i % self.bw * BLOCK, i / self.bw * BLOCK);
            r.add(
                x,
                y,
                (x + BLOCK - 1).min(self.w - 1),
                (y + BLOCK - 1).min(self.h - 1),
            );
        }
    }

    pub fn set_ambient(&mut self, t: f32) {
        self.ambient = t;
        self.wake_heat();
    }

    pub(crate) fn wake_heat(&mut self) {
        self.hot.fill(true);
    }

    pub fn step(&mut self) {
        self.stats = Stats::default();
        self.window_step();
        self.step_move();
        self.step_heat();
        // What moved, and what heat changed.
        for (i, n) in self.next.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
            let (x0, y0, x1, y1) = (n.x0 as usize, n.y0 as usize, n.x1 as usize, n.y1 as usize);
            self.paint[i].add(x0, y0, x1, y1);
            self.felt[i].add(x0, y0, x1, y1);
        }
        self.tick = self.tick.wrapping_add(1);
    }

    // ---- movement -------------------------------------------------------

    pub fn step_move(&mut self) {
        std::mem::swap(&mut self.now, &mut self.next);
        self.next.fill(Rect::EMPTY);
        self.gas.fill(Rect::EMPTY);
        self.rest_at_edges();
        self.step_lumps();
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
                            if (WOOD..=EMBER).contains(&m) {
                                self.wood_falls(x, y);
                            } else if m >= ASH || (SMOKE..=STONE).contains(&m) {
                                x += self.fall(x, y, m, 1, i) as usize;
                            }
                            x += 1;
                        }
                    } else {
                        let mut x = x1 as isize;
                        while x >= x0 as isize {
                            let m = self.mat(y * self.w + x as usize);
                            if (WOOD..=EMBER).contains(&m) {
                                self.wood_falls(x as usize, y);
                            } else if m >= ASH || (SMOKE..=STONE).contains(&m) {
                                x -= self.fall(x as usize, y, m, -1, i) as isize;
                            }
                            x -= 1;
                        }
                    }
                }
            }
        }
        self.rise();
        self.settle();
        self.snowfall();
    }

    #[inline(always)]
    pub(crate) fn swap(&mut self, p: usize, q: usize) {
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
            SOIL => {
                self.soil(x, y, p, dn, below);
                false
            }
            STONE => {
                if (open(below) || below == WATER) && self.cells[p].mass == ground::BURIED {
                    self.cut(p);
                }
                false
            }
            SNOW | ASH => {
                if open(below) {
                    // A flake that is free drifts with the wind.
                    if self.wind != 0 && self.dice(self.wind.unsigned_abs()) {
                        let mut s = (p as isize + self.wind.signum() as isize) as usize;
                        // Out on one side, in on the other.
                        let (left, right) = (self.live.x0 as usize, self.live.x1 as usize);
                        if x == right && self.wind > 0 {
                            s = y * w + left;
                        } else if x == left && self.wind < 0 {
                            s = y * w + right;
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
                            self.wake_slope(x, y);
                        }
                        self.mark(x, y);
                        return false;
                    }
                }
                self.slip(x, y, m, d);
                false
            }
            WATER => self.flow(x, y, p, dn, below, way),
            ICE => {
                if self.mat(p - w) == WATER && self.afloat(p) {
                    // Ice is lighter than water.
                    if self.dice(80) {
                        self.swap(p, p - w);
                        self.mark(x, y - 1);
                    }
                    self.mark(x, y);
                    return false;
                }
                // A loose piece falls; one that touches anything holds.
                if open(below)
                    && open(self.mat(p - 1))
                    && open(self.mat(p + 1))
                    && open(self.mat(p - w))
                {
                    self.swap(p, dn);
                    self.mark(x, y);
                    self.mark(x, y + 1);
                } else if open(below) {
                    self.cut(p);
                }
                false
            }
            PACKED => {
                if open(below) {
                    self.cut(p);
                }
                false
            }
            _ => false,
        }
    }

    /// Puts all or part of the water at `p` into the water at `q`.
    #[inline(always)]
    pub(crate) fn pour(&mut self, p: usize, q: usize, n: u16) {
        let (a, b) = (self.cells[p], self.cells[q]);
        let mass = b.mass + n;
        self.cells[q].h = (a.h * n as f32 + b.h * b.mass as f32) / mass as f32;
        self.cells[q].mass = mass;
        self.cells[p].mass -= n;
        if self.cells[p].mass == 0 {
            self.cells[p] = Cell {
                mat: AIR,
                life: 0,
                mass: 0,
                h: self.ambient,
            };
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
            // Its `life` is how far it fell.
            self.cells[p].life = c.life.saturating_add(1);
            self.swap(p, dn);
            self.mark(x, y);
            self.mark(x, y + 1);
            return false;
        }
        if c.life > 0 {
            self.cells[p].life = 0;
            if c.life >= A_FALL && below != SNOW && below != PACKED {
                self.note(Happening::Splashed, x, y);
            }
        }
        if below == WATER && self.cells[dn].mass < 1000 {
            let n = c.mass.min(1000 - self.cells[dn].mass);
            self.pour(p, dn, n);
            self.stats.moved += 1;
            self.mark(x, y);
            self.mark(x, y + 1);
            return false;
        }
        if (below == SNOW || below == PACKED)
            && self.cells[dn].h < MELT * SLUSH
            && self.cells[dn].mass < SOAKED_SNOW
        {
            // Snow drinks: cold snow freezes what it takes and warms, until
            // it is slush and lets the rest through.
            if self.dice(64) {
                let n = c.mass.min(SOAKED_SNOW - self.cells[dn].mass).min(30);
                self.pour(p, dn, n);
                self.touched(x, y);
                self.touched(x, y + 1);
            }
            self.mark(x, y);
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
        if below == SOIL && thawed(&self.cells[dn]) && self.cells[dn].mass < SOAKED {
            // Thawed soil drinks.
            if self.dice(40) {
                let n = c.mass.min(SOAKED - self.cells[dn].mass).min(20);
                self.wet(dn, self.cells[dn].mass + n);
                self.cells[p].mass -= n;
                if self.cells[p].mass == 0 {
                    self.cells[p] = Cell {
                        mat: AIR,
                        life: 0,
                        mass: 0,
                        h: self.ambient,
                    };
                }
                self.mark(x, y + 1);
            }
            self.mark(x, y);
        }
        let c = self.cells[p];
        if c.mat != WATER {
            return false;
        }
        // At the bottom, the snow beside and above soaks it up like a sponge.
        for q in [p - 1, p + 1, p - w] {
            let snow = self.cells[q];
            if (snow.mat == SNOW || snow.mat == PACKED) && snow.mass < SOAKED_SNOW {
                if self.dice(64) {
                    self.pour(p, q, c.mass.min(SOAKED_SNOW - snow.mass).min(60));
                    self.touched(x, y);
                    self.touched(q % w, q / w);
                }
                self.mark(x, y);
                return false;
            }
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

    /// Powder on a slope too long and steep: it steps aside, then slides on.
    /// Snow stands at 4 in 5 (38 degrees), ash at 5 in 6 (40 degrees).
    #[inline(always)]
    fn slip(&mut self, x: usize, y: usize, m: u8, d: isize) {
        let (run, rise) = if m == SNOW { (5, 4) } else { (6, 5) };
        if y + rise > self.h - 2 {
            return;
        }
        for d in [d, -d] {
            let far = x as isize + d * run;
            if far < 1 || far > self.w as isize - 2 {
                continue;
            }
            let side = (x as isize + d) as usize;
            if open(self.mat(y * self.w + side))
                && (y..=y + rise).all(|y| open(self.mat(y * self.w + far as usize)))
            {
                // On a flat roof it lies up to the edge.
                let under = (y + 1) * self.w;
                if self.mat(under + x) == BODY && self.mat(under + side) == BODY {
                    continue;
                }
                if self.dice(90) {
                    self.swap(y * self.w + x, y * self.w + side);
                    self.mark(side, y);
                    self.wake_slope(x, y);
                }
                self.mark(x, y);
                return;
            }
        }
    }

    /// Powder left `x`, `y`: the slope above it may now be too steep.
    #[inline(always)]
    pub(crate) fn wake_slope(&mut self, x: usize, y: usize) {
        self.mark(x.saturating_sub(6), y.saturating_sub(6));
        self.mark((x + 6).min(self.w - 1), y.saturating_sub(6));
    }

    /// Whether the ice at `p` holds on to nothing but water.
    fn afloat(&self, p: usize) -> bool {
        let loose = |q: usize| open(self.mat(q)) || self.mat(q) == WATER;
        loose(p - 1) && loose(p + 1) && loose(p + self.w)
    }

    /// Water sinks from wet soil to drier soil.
    pub(crate) fn seep(&mut self, x: usize, y: usize, p: usize, dn: usize, below: u8) {
        let (here, under) = (self.cells[p].mass, self.cells[dn].mass);
        if below == SOIL && here > under + ground::SEEPS && thawed(&self.cells[dn]) {
            if self.dice(8) {
                let n = (here - under) / 4;
                self.wet(p, here - n);
                self.wet(dn, under + n);
                self.mark(x, y + 1);
                self.repaint(x, y);
            }
            self.mark(x, y);
        }
    }

    /// Steam that meets something below zero leaves frost on it.
    fn frost(&mut self, steam: usize, on: usize) {
        let (x, y) = (on % self.w, on / self.w);
        let c = self.cells[on];
        if !matches!(c.mat, SOIL | STONE | WOOD)
            || c.h > -1.0
            || x == 0
            || y == 0
            || x == self.w - 1
            || y == self.h - 1
        {
            return;
        }
        let held = self.cells[steam].mass;
        let n = if c.mat == SOIL {
            let most = 7 * ground::FROST_UNIT - ground::soil_frost(c.life);
            let n = held.min(most) / ground::FROST_UNIT;
            self.cells[on].life += n as u8;
            n * ground::FROST_UNIT
        } else {
            let n = held.min(255 - c.life as u16);
            self.cells[on].life += n as u8;
            n
        };
        self.cells[steam].mass -= n;
        self.repaint(x, y);
    }

    /// Frost above zero is water again: in the wood or the soil, or a drop
    /// on the stone.
    fn thaw_frost(&mut self, x: usize, y: usize, c: Cell) {
        if c.life == 0 || c.h < 0.5 {
            return;
        }
        let p = y * self.w + x;
        if c.mat == SOIL {
            let frost = ground::soil_frost(c.life);
            if frost > 0 {
                self.cells[p].mass += frost;
                self.cells[p].life -= (frost / ground::FROST_UNIT) as u8;
                self.mark(x, y);
            }
            return;
        }
        if c.mat == STONE {
            if !self.emit(
                x,
                y,
                Cell {
                    mat: WATER,
                    life: 0,
                    mass: c.life as u16,
                    h: MELT + 1.0,
                },
            ) {
                return;
            }
        } else {
            self.soak(p, c.life);
            self.mark(x, y);
            return;
        }
        self.cells[p].life = 0;
        self.mark(x, y);
    }

    /// Whether there is water beside it, more than a drop.
    #[inline(always)]
    fn wets(&self, p: usize) -> bool {
        let w = self.w;
        [p - w, p - 1, p + 1, p + w]
            .iter()
            .any(|&q| self.mat(q) == WATER && self.cells[q].mass >= 100)
    }

    /// Water on an ember: it goes out as char, and the water takes its heat.
    fn douse(&mut self, x: usize, y: usize) {
        let p = y * self.w + x;
        for (qx, qy) in [(x, y - 1), (x - 1, y), (x + 1, y), (x, y + 1)] {
            if self.mat(qy * self.w + qx) == WATER {
                // 400 kJ/m3K from 650 degrees down to 95.
                self.warm(qx, qy, 222_000.0 / self.water_speed);
                self.mark(qx, qy);
                break;
            }
        }
        self.cells[p] = Cell {
            mat: CHAR,
            life: WET_CHAR,
            mass: self.cells[p].mass,
            h: 95.0,
        };
        self.mark(x, y);
        self.note(Happening::Hissed, x, y);
    }

    /// Fresh snow sinks: its lowest light pixel fills up from the top one.
    /// Each column gets its turn once a second.
    fn settle(&mut self) {
        let (left, end_row) = (self.live.x0 as usize, self.live.y1 as usize);
        let wide = self.live.x1 as usize + 1 - left;
        for _ in 0..wide.div_ceil(60) {
            self.settle_at = if self.settle_at >= wide {
                1
            } else {
                self.settle_at + 1
            };
            let x = left - 1 + self.settle_at;
            let at = |y: usize| y * self.w + x;
            // The first thing that rests on something.
            let Some(top) =
                (1..end_row).find(|&y| !open(self.mat(at(y))) && !open(self.mat(at(y + 1))))
            else {
                continue;
            };
            let light = |y: usize| self.cells[at(y)].mass < SETTLED;
            let end = (top..end_row + 1)
                .find(|&y| self.mat(at(y)) != SNOW)
                .unwrap_or(end_row + 1);
            let count = (top..end).filter(|&y| light(y)).count() as u32;
            let Some(low) = (top + 1..end).rev().find(|&y| light(y)) else {
                continue;
            };
            let (p, q) = (at(top), at(low));
            // In 256ths of a kg/m3: about 60% of its height in a day (360 s).
            let want = count * 80;
            let n = (want >> 8) + self.dice(want & 255) as u32;
            let n = (n as u16)
                .min(self.cells[p].mass)
                .min(SETTLED - self.cells[q].mass);
            if n == 0 {
                continue;
            }
            let (a, b) = (self.cells[p], self.cells[q]);
            self.cells[q].h = (a.h * n as f32 + b.h * b.mass as f32) / (n + b.mass) as f32;
            self.cells[q].mass += n;
            self.cells[p].mass -= n;
            self.repaint(x, low);
            if self.cells[p].mass == 0 {
                self.cells[p] = Cell {
                    mat: AIR,
                    life: 0,
                    mass: 0,
                    h: self.ambient,
                };
                self.mark(x, top);
            }
        }
    }

    /// Fire, smoke and steam, from the top down.
    fn rise(&mut self) {
        for i in 0..self.gas.len() {
            let r = self.gas[i];
            self.flames[i] = Spot::default();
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
                        self.cells[p] = Cell {
                            mat: if smokes { SMOKE } else { AIR },
                            life: 220,
                            mass: 0,
                            h: c.h,
                        };
                        if !smokes {
                            self.cells[p].life = 0;
                        }
                        continue;
                    }
                    self.cells[p].life = c.life - fade;
                    if c.mat == FIRE {
                        self.flame_seen(i, x, y);
                    }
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
                    } else if c.mat == STEAM {
                        self.frost(p, q);
                    }
                }
            }
        }
    }

    fn snowfall(&mut self) {
        for _ in 0..self.flakes {
            let (left, right) = (self.live.x0 as usize, self.live.x1 as usize);
            let x = left + self.rand() as usize % (right + 1 - left);
            if self.mat(self.w + x) == AIR {
                self.cells[self.w + x] = Cell {
                    mat: SNOW,
                    life: 0,
                    mass: 100,
                    h: self.ambient.min(-0.5),
                };
                self.touched(x, 1);
                self.snow_in += 100;
            }
        }
    }

    // ---- heat -----------------------------------------------------------

    #[inline(always)]
    pub(crate) fn degrees(c: &Cell) -> f32 {
        if c.mat >= SNOW {
            if c.h < 0.0 {
                c.h
            } else if c.h > MELT {
                (c.h - MELT) * (1.0 / WARM)
            } else {
                0.0
            }
        } else if c.mat == SOIL {
            ground::soil_degrees(c.h, c.mass)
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
                if near && self.steps(bx, by) {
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
        let list: Vec<_> = list
            .into_iter()
            .map(|(bx, by, i)| (i, bounds(bx, by)))
            .collect();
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
                self.temp
                    .copy_within((y1 - 1) * w + x0..(y1 - 1) * w + x1, y1 * w + x0);
                // But the deep ground is under it.
                if let Some(deep) = self.deep {
                    for p in (y1 - 1) * w + x0..(y1 - 1) * w + x1 {
                        if matches!(self.cells[p].mat, SOIL | STONE) {
                            self.temp[p + w] = deep;
                        }
                    }
                }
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
            let most = if self.deep.is_some() {
                self.heat_block::<true>(x0, y0, x1, y1)
            } else {
                self.heat_block::<false>(x0, y0, x1, y1)
            };
            self.hot_next[i] = most > 0.0004 * n as f32;
        }
        for &(i, _) in &list {
            self.hot[i] = self.hot_next[i];
        }
        // Change of state, sparks and steam touch neighbours: after the flux.
        for &(i, (x0, y0, x1, y1)) in &list {
            self.embers_again(i);
            for y in y0..y1 {
                for x in x0..x1 {
                    let c = self.cells[y * self.w + x];
                    if c.mat >= SOIL && c.mat != ASH {
                        self.change(x, y, c);
                    }
                }
            }
        }
    }

    /// Heat through the four sides of every cell. The most any changed.
    /// `DRIFT`: over warm earth the ground is never quite done, and its slow
    /// drift alone keeps nothing awake: it counts for a quarter.
    fn heat_block<const DRIFT: bool>(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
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
        let load =
            |out: &mut [f32; BLOCK + 2], cells: &[Cell], k: &[[f32; BINS]; COUNT], y: usize| {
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
                let a = if DRIFT && c.mat == SOIL { a * 0.25 } else { a };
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
        let (left, right) = (self.live.x0 as usize, self.live.x1 as usize);
        for x in (left + slice as usize..right + 1).step_by(self.heat_every as usize) {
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
            // A window may begin under the ground: there is no sky in it.
            let buried = y == 1 && self.window.is_some();
            if y < self.h - 1 && !buried {
                let mat = self.mat(y * self.w + x);
                let share = if kj < 0.0 {
                    0.9
                } else {
                    MATS[mat as usize].sun
                };
                // What it takes in it gives back to the air, 10 W/m2 for each
                // degree between them: a weak sun melts nothing in a frost,
                // and a clear night cools a roof a few degrees, not for ever.
                let far = self.ambient + self.sky * share * 0.1;
                let now = Self::degrees(&self.cells[y * self.w + x]);
                if if kj < 0.0 { now > far } else { now < far } {
                    let mut kj = kj * share;
                    // The heat steps take that from what conducts; loose snow
                    // lets little of it through, so its surface gives the
                    // rest here. Else a sun that can just melt it would melt
                    // as much as all of the sun can.
                    if kj > 0.0 && matches!(mat, SNOW | PACKED) && now > self.ambient {
                        let mass = self.cells[y * self.w + x].mass as f32;
                        let rest = LOSS - gets_through(snow_k(mass));
                        let lost = rest.max(0.0) * self.heat_every as f32;
                        kj = (kj - lost * (now - self.ambient)).max(0.0);
                    }
                    self.warm(x, y, kj);
                }
            }
        }
    }

    /// Gives a cell `kj` kJ/m3 of heat.
    #[inline(always)]
    pub(crate) fn warm(&mut self, x: usize, y: usize, kj: f32) {
        let c = &mut self.cells[y * self.w + x];
        let own = MATS[c.mat as usize].heat_capacity;
        c.h += if c.mat >= SNOW {
            kj * self.water_speed / ((c.mass.max(16)) as f32 * 2.05)
        } else if c.mat == CHAR || c.mat == EMBER {
            kj * self.fire_speed / own
        } else if c.mat == WOOD {
            kj * self.fire_speed / (own + c.amount() as f32 * 4.18)
        } else if c.mat == SOIL && c.mass >= ground::HOLDS_WATER {
            kj * self.water_speed / (own + c.mass as f32 * 4.18)
        } else {
            kj / (own + c.mass as f32 * 4.18)
        };
        let melting = matches!(c.mat, SNOW | PACKED) && c.h > 0.0;
        self.hot[(y / BLOCK) * self.bw + x / BLOCK] = true;
        if melting {
            self.repaint(x, y);
        }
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
            (64, 0),
            (62, 17),
            (55, 32),
            (45, 45),
            (32, 55),
            (17, 62),
            (0, 64),
            (-17, 62),
            (-32, 55),
            (-45, 45),
            (-55, 32),
            (-62, 17),
            (-64, 0),
            (-62, -17),
            (-55, -32),
            (-45, -45),
            (-32, -55),
            (-17, -62),
            (0, -64),
            (17, -62),
            (32, -55),
            (45, -45),
            (55, -32),
            (62, -17),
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
                    self.cells[p] = Cell {
                        mat: WATER,
                        life: 0,
                        ..c
                    };
                    self.note(Happening::Melted, x, y);
                    self.mark(x, y);
                    if c.mat != SNOW {
                        self.cut(p);
                    }
                } else if c.h > 0.0 {
                    // Slush remembers: when it freezes again it is a crust,
                    // and a trodden track is ice.
                    if c.mat != ICE && c.h > MELT * SLUSH {
                        self.cells[p].life = 1;
                    }
                    self.repaint(x, y);
                } else if c.life == 1 && c.mat != ICE {
                    self.cells[p] = snow_or_ice(c);
                    self.mark(x, y);
                } else if c.h > -2.0 && c.mat != ICE {
                    // Just frozen again: no longer wet to look at.
                    self.repaint(x, y);
                }
            }
            WATER => {
                if c.h <= 0.0 {
                    self.cells[p].mat = ICE;
                    self.cells[p].life = 0;
                    self.note(Happening::Froze, x, y);
                    self.mark(x, y);
                } else if c.h > BOIL + 4.0 {
                    let gone = ((c.mass as f32 * (c.h - BOIL) / VAPOUR) as u16).clamp(1, c.mass);
                    let steam = Cell {
                        mat: STEAM,
                        life: 200,
                        mass: gone,
                        h: 100.0,
                    };
                    if gone >= 8 && self.emit(x, y, steam) {
                        self.cells[p].mass -= gone;
                        self.cells[p].h = BOIL;
                        if self.cells[p].mass == 0 {
                            self.cells[p] = Cell {
                                mat: AIR,
                                life: 0,
                                mass: 0,
                                h: 100.0,
                            };
                        }
                        self.mark(x, y);
                    }
                }
            }
            SOIL => {
                self.thaw_frost(x, y, c);
                self.soil_turns(x, y);
            }
            STONE => self.thaw_frost(x, y, c),
            CHAR => {
                // Wet through, it dries before it lights again.
                if self.wets(p) {
                    self.cells[p].life = WET_CHAR;
                } else if c.life > 0 {
                    if c.h > 100.0 {
                        let gone = (c.h - 100.0) * MATS[CHAR as usize].heat_capacity / 2257.0;
                        self.cells[p].life -= (gone as u8).clamp(1, c.life);
                        self.cells[p].h = 100.0;
                    }
                } else if c.h > 230.0 {
                    self.cells[p] = Cell {
                        mat: EMBER,
                        life: 0,
                        mass: c.mass,
                        h: 650.0,
                    };
                    self.mark(x, y);
                    self.note(Happening::Caught, x, y);
                }
            }
            WOOD => {
                self.thaw_frost(x, y, c);
                self.drinks(p);
                let c = self.cells[p];
                let water = c.amount();
                if water > 0 && c.h > 104.0 {
                    // The heat goes into steam before the wood gets hotter.
                    let spare = (c.h - 100.0) * (850.0 + water as f32 * 4.18);
                    let gone = ((spare / 2257.0) as u16).clamp(1, water);
                    if gone >= 4 || gone == water {
                        let steam = Cell {
                            mat: STEAM,
                            life: 160,
                            mass: gone,
                            h: 100.0,
                        };
                        if self.emit(x, y, steam) {
                            self.cells[p].mass -= gone;
                            self.cells[p].h = 100.0;
                            self.mark(x, y);
                        }
                    }
                } else if water == 0 && c.h > 210.0 {
                    if self.dice(3 * n) {
                        self.emit(
                            x,
                            y,
                            Cell {
                                mat: SMOKE,
                                life: 220,
                                mass: 0,
                                h: 120.0,
                            },
                        );
                    }
                    if c.h > if self.tinder(&c) { 220.0 } else { 290.0 } {
                        self.cells[p] = Cell {
                            mat: EMBER,
                            life: 0,
                            mass: c.holding(self.fuel_in(&c)),
                            h: 650.0,
                        };
                        self.mark(x, y);
                        self.note(Happening::Caught, x, y);
                        self.burnt_through(x, y);
                    }
                }
            }
            EMBER => {
                if self.wets(p) && self.dice((40 * n).min(256)) || self.dies_of_cold(p) {
                    self.douse(x, y);
                    return;
                }
                let air = self.aired(p);
                self.ember_seen(x, y, air);
                let blown = self.blown(x, y);
                if blown == 0.0 && self.dies_alone(p) {
                    self.cells[p].mat = CHAR;
                    self.cells[p].h = 150.0;
                    self.mark(x, y);
                    return;
                }
                if blown > 0.0 {
                    self.fan(x, y, blown);
                }
                self.cells[p].h = if air { 700.0 + 300.0 * blown } else { 560.0 };
                self.repaint(x, y);
                // Buried embers burn four times slower.
                let burn = if air { 40.0 + 80.0 * blown } else { 10.0 };
                if self.rarely((burn * 256.0 * n as f32 * self.fire_speed) as u32) {
                    let left = c.amount().saturating_sub(1);
                    self.cells[p].mass = c.holding(left);
                    if left == 0 {
                        let ash = self.dice(64);
                        self.cells[p] = Cell {
                            mat: if ash { ASH } else { AIR },
                            life: 0,
                            mass: 0,
                            h: 80.0,
                        };
                        self.cut(p);
                        self.mark(x, y);
                        self.mark(x, y - 1);
                        return;
                    }
                }
                if air {
                    // Tinder has little in it, and gives it all as flame.
                    let gives = if self.tinder(&c) { 1000 } else { c.amount() };
                    let flames = gives as f32 / 14.0 * (1.0 + 2.0 * blown);
                    if self.dice((flames as u32 * n).min(200)) {
                        let life = 120 + (self.rand() & 127) as u8;
                        self.emit(
                            x,
                            y,
                            Cell {
                                mat: FIRE,
                                life,
                                mass: 0,
                                h: 800.0,
                            },
                        );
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

    /// Water in the box, kg/m3 cells: snow, ice, water, steam and wet wood.
    pub fn water(&self) -> u64 {
        let held = |c: &Cell| crate::window::water_in(c) as u64;
        self.cells.iter().map(held).sum()
    }
    pub fn count(&self, mat: u8) -> usize {
        self.cells.iter().filter(|c| c.mat == mat).count()
    }
    pub fn asleep(&self) -> bool {
        self.still() && !self.hot.iter().any(|&h| h)
    }
    pub fn still(&self) -> bool {
        self.next.iter().all(|r| r.is_empty()) && self.lumps.are_still()
    }
    /// FNV-1a over every cell, heat bits included.
    pub fn hash(&self) -> u32 {
        let mut a = 0x811c_9dc5u32;
        for c in &self.cells {
            for v in [
                c.mat as u32 | (c.life as u32) << 8 | (c.mass as u32) << 16,
                c.h.to_bits(),
            ] {
                a = (a ^ v).wrapping_mul(0x0100_0193);
            }
        }
        a
    }

    /// For a bench: swaps `n` random pairs above the ground.
    pub fn stir(&mut self, n: usize) {
        let rows = self.h * 8 / 10 - 2;
        for _ in 0..n {
            let a = (1 + self.rand() as usize % rows) * self.w
                + 1
                + self.rand() as usize % (self.w - 2);
            let b = (1 + self.rand() as usize % rows) * self.w
                + 1
                + self.rand() as usize % (self.w - 2);
            self.cells.swap(a, b);
        }
        self.wake_all();
    }
}
