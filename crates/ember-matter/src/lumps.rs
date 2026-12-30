//! What is cut free falls in one piece (ADR-153): a clod of frozen ground of
//! any size, with the stones in it, what lies on it and what stands on it.
//!
//! **Looked for only after a cut.** Where something solid went away its
//! neighbours are asked what holds them. The search goes down first, so ground
//! that lies on ground answers within a few pixels, and it looks at no more
//! than [`A_STEP`] pixels in one step: the search of a huge lump goes on in the
//! next ones, and the lump hangs until it is done.
//!
//! **Soft earth hangs from it.** Thawed soil that was not loosened is searched
//! too: where it rests on the ground it holds the lump, and where it rests on
//! nothing it comes along. Without frozen soil in it, it is no lump: it slumps
//! (`ground.rs`).
//!
//! **What holds:** anything under it that is not air or water, wood and built
//! stone that are held themselves, and the end of the part that is stepped. A
//! link one pixel thin holds only a little.
//!
//! **Falling** is a move of whole columns by one pixel at a time. What falls is
//! known by its columns, so a wall it passes does not catch it. Air goes
//! over it, water rises beside it, snow is pressed; anything else stops
//! it. Where it lands on a few points of soft earth it beds in a little.

use crate::bodies::Pool;
use crate::events::Happening;
use crate::footing::pack;
use crate::ground::{BURIED, LOOSE, thawed};
use crate::mats::*;
use crate::world::{BLOCK, Cell, World};

/// The most pixels looked at in one step.
const A_STEP: u32 = 1 << 14;
/// The largest lump, in pixels, that one link of a single pixel holds.
const A_LINK_HOLDS: usize = 60;
/// Gravity, in pixels a step and step: 9.8 m/s2.
const PULL: f32 = 0.065;
/// The fastest it falls, in pixels a step, through air and through water.
const FASTEST: f32 = 2.0;
const SINKS: f32 = 0.5;
/// Snow is pressed up to this, kg/m3.
const PRESSED: u16 = 500;
/// What a row of snow under all of it takes of the speed of a lump one pixel
/// high.
const SNOW_TAKES: f32 = 3.0;
/// A fall this long is told when it ends, in pixels.
const A_THUD: u32 = 4;
/// Two that wait for each other this many steps are one.
const STUCK: u8 = 60;
/// How far a lump beds in where it lands, in pixels, and on how few of its
/// columns: one in so many.
const BEDS: u8 = 6;
const A_PEAK: usize = 2;
/// The most places at the edge that are remembered.
const EDGES: usize = 64;

/// A part of a lump: a run of pixels in one column.
#[derive(Clone, Copy)]
struct Column {
    x: u16,
    y0: u16,
    y1: u16,
}

/// What falls, or lies on a body and falls when that goes.
struct Lump {
    /// By x, and in one x the lowest first: it finds its place empty.
    columns: Vec<Column>,
    /// The lowest pixel.
    low: u16,
    /// It lies on a body, and nothing changed since.
    rests: bool,
    size: u32,
    speed: f32,
    /// The part of a pixel it has gone further.
    off: f32,
    fell: u32,
    wet: bool,
    stuck: u8,
    bedded: u8,
}

/// A search for what holds a lump.
#[derive(Default)]
struct Search {
    kind: Kind,
    seed: u32,
    /// To be looked at, and all that was found.
    open: Vec<u32>,
    found: Vec<u32>,
    /// Links one pixel thin, not followed: the pixel, and the way to it.
    links: Vec<(u32, i8)>,
    /// Pixels with a body that may move under them.
    on: Vec<u32>,
    /// Built things are part of it, and one stands on it.
    built: bool,
    stands: bool,
    /// Frozen soil is part of it; soft earth is.
    frozen: bool,
    soft: bool,
}

#[derive(Default)]
pub(crate) struct Lumps {
    /// Where something that may have held a lump went away.
    cuts: Vec<u32>,
    search: Option<Search>,
    lumps: Vec<Lump>,
    /// What the search saw, a bit for each pixel.
    seen: Vec<u64>,
    /// What this step's searches found to be held, as bits and as a list.
    firm: Vec<u64>,
    held: Vec<u32>,
    /// The pixels of `lumps`; empty until there is one.
    of_lumps: Vec<u64>,
    /// Lumps that the end of the box holds: asked again when it moves. In the
    /// world's pixels.
    at_edge: Vec<[i32; 2]>,
}

/// What is under a pixel of a lump.
enum Under {
    Nothing,
    Body,
    Firm,
    /// Snow or loose soil, and under that this pixel of the same kind of
    /// lump: it holds if that is held.
    Clod(usize),
}

fn has(bits: &[u64], p: usize) -> bool {
    bits.get(p >> 6).is_some_and(|b| b >> (p & 63) & 1 != 0)
}
fn set(bits: &mut [u64], p: usize) {
    bits[p >> 6] |= 1 << (p & 63);
}
fn clear(bits: &mut [u64], p: usize) {
    bits[p >> 6] &= !(1 << (p & 63));
}

/// Frozen ground and the stones in it.
fn clod(c: &Cell) -> bool {
    match c.mat {
        SOIL => c.life & LOOSE == 0 && !thawed(c),
        STONE => c.mass == BURIED,
        _ => false,
    }
}
/// Thawed soil that nothing loosened: it sticks to itself, and hangs from
/// what is frozen over it.
fn soft(c: &Cell) -> bool {
    c.mat == SOIL && c.life & LOOSE == 0 && thawed(c)
}
/// What a script built, burning or not.
fn built(c: &Cell) -> bool {
    matches!(c.mat, WOOD | CHAR | EMBER) && !c.laid() || c.mat == STONE && c.mass != BURIED
}
fn crust(c: &Cell) -> bool {
    matches!(c.mat, ICE | PACKED)
}
/// What lies on a lump and comes along.
fn loose(c: &Cell) -> bool {
    matches!(c.mat, SNOW | PACKED | ASH) || c.mat == SOIL && !clod(c)
}
/// What keeps its shape: when it goes, a lump may be free.
pub(crate) fn stiff(c: &Cell) -> bool {
    clod(c) || built(c) || crust(c) || c.laid()
}

/// What a lump is of.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Kind {
    /// Frozen ground and what it carries.
    #[default]
    Ground,
    /// Ice and trodden snow by themselves.
    Crust,
    /// Wood that was laid down (`laid.rs`): what is beside it does not hold
    /// it, only what is under it.
    Wood,
}

/// Whether a pixel is joined to a lump of this kind.
fn part(kind: Kind, c: &Cell) -> bool {
    match kind {
        Kind::Crust => crust(c),
        Kind::Wood => c.laid(),
        Kind::Ground => clod(c) || soft(c) || c.mat == ICE || built(c),
    }
}

impl Lump {
    fn has(&self, p: usize, w: usize) -> bool {
        let (x, y) = ((p % w) as u16, (p / w) as u16);
        let from = self.columns.partition_point(|c| c.x < x);
        let here = self.columns[from..].iter().take_while(|c| c.x == x);
        here.into_iter().any(|c| (c.y0..=c.y1).contains(&y))
    }
}

impl Lumps {
    pub(crate) fn are_still(&self) -> bool {
        self.cuts.is_empty() && self.search.is_none() && self.lumps.iter().all(|l| l.rests)
    }
}

impl World {
    /// Something stiff at `p` is gone, or nothing is under it.
    #[inline(always)]
    pub(crate) fn cut(&mut self, p: usize) {
        self.lumps.cuts.push(p as u32);
    }

    /// Whether the pixel is of a lump that falls or lies on a body.
    pub(crate) fn of_lump(&self, p: usize) -> bool {
        has(&self.lumps.of_lumps, p)
    }

    /// Whether a falling grain or flake is at `p`: it holds nothing.
    fn in_the_air(&self, p: usize) -> bool {
        self.grain(p) && open(self.mat(p + self.w))
    }

    /// Before the matter moves: looks for what was cut free, and lets it fall.
    pub(crate) fn step_lumps(&mut self) {
        if self.lumps.are_still() {
            return;
        }
        let mut l = std::mem::take(&mut self.lumps);
        self.wake_lumps(&mut l);
        self.look_for_lumps(&mut l);
        self.drop_lumps(&mut l);
        // What was cut meanwhile.
        l.cuts.append(&mut self.lumps.cuts);
        self.lumps = l;
    }

    /// A cut at a lump on a body: it may fall now. One that is itself cut, or
    /// thaws, is no lump any more, and what is left of it is looked at anew.
    fn wake_lumps(&self, l: &mut Lumps) {
        if l.lumps.is_empty() {
            return;
        }
        let (w, mut wakes) = (self.w, false);
        let mut broken = Vec::new();
        for &p in &l.cuts {
            let p = p as usize;
            wakes |= [p, p - 1, p + 1, p - w, p + w]
                .iter()
                .any(|&q| has(&l.of_lumps, q));
            if has(&l.of_lumps, p) && !stiff(&self.cells[p]) {
                broken.push(p);
            }
        }
        for p in broken {
            // What thaws as it falls is soft earth that comes along.
            let falls = soft(&self.cells[p]);
            let at = (l.lumps.iter()).position(|l| (l.rests || !falls) && l.has(p, w));
            if let Some(at) = at {
                let lump = l.lumps.remove(at);
                self.not_of_lumps(&lump, &mut l.of_lumps);
                let ends = lump
                    .columns
                    .iter()
                    .map(|c| c.y1 as usize * w + c.x as usize);
                l.cuts.extend(ends.map(|p| p as u32));
            }
        }
        if wakes {
            l.lumps.iter_mut().for_each(|l| l.rests = false);
        }
    }

    fn not_of_lumps(&self, lump: &Lump, of_lumps: &mut [u64]) {
        for c in &lump.columns {
            for y in c.y0..=c.y1 {
                clear(of_lumps, y as usize * self.w + c.x as usize);
            }
        }
    }

    // ---- the search -----------------------------------------------------------

    fn look_for_lumps(&mut self, l: &mut Lumps) {
        if l.cuts.is_empty() && l.search.is_none() {
            return;
        }
        l.seen.resize(self.cells.len().div_ceil(64), 0);
        l.firm.resize(l.seen.len(), 0);
        let mut left = A_STEP;
        let mut search = l.search.take();
        let fresh = search.is_none();
        let mut n = 0;
        'cuts: loop {
            if let Some(mut s) = search.take() {
                match self.what_holds(l, &mut s, &mut left) {
                    None => {
                        l.search = Some(s);
                        break;
                    }
                    Some(true) => {
                        for p in s.found.drain(..).chain(s.open.drain(..)) {
                            clear(&mut l.seen, p as usize);
                            set(&mut l.firm, p as usize);
                            l.held.push(p);
                        }
                    }
                    Some(false) => self.let_go(l, s, fresh),
                }
            }
            while let Some(&cut) = l.cuts.get(n) {
                if left == 0 {
                    break 'cuts;
                }
                n += 1;
                let (p, w) = (cut as usize, self.w);
                // The one under it last: it is the first to fall.
                for q in [p, p - 1, p + 1, p - w, p + w] {
                    let c = &self.cells[q];
                    if !(clod(c) || crust(c) || soft(c) || c.laid())
                        || has(&l.firm, q)
                        || has(&l.of_lumps, q)
                        || !self.is_live(q)
                        || self.lies_on_ground(q, &mut left)
                    {
                        continue;
                    }
                    set(&mut l.seen, q);
                    search = Some(Search {
                        kind: match () {
                            _ if crust(c) => Kind::Crust,
                            _ if c.laid() => Kind::Wood,
                            _ => Kind::Ground,
                        },
                        seed: q as u32,
                        open: vec![q as u32],
                        ..Search::default()
                    });
                    // Its other neighbours are asked after it.
                    n -= 1;
                    continue 'cuts;
                }
            }
            break;
        }
        l.cuts.drain(..n);
        self.stats.searched = A_STEP - left;
        // The next step's cuts may free what was held in this one.
        for p in l.held.drain(..) {
            clear(&mut l.firm, p as usize);
        }
    }

    /// Within the pixels that are stepped.
    fn is_live(&self, p: usize) -> bool {
        let (x, y, r) = ((p % self.w) as u16, (p / self.w) as u16, &self.live);
        x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1
    }

    /// The quick answer for nearly all there is: straight under it is ground,
    /// all the way down.
    fn lies_on_ground(&self, p: usize, left: &mut u32) -> bool {
        let mut q = p;
        while (stiff(&self.cells[q]) || loose(&self.cells[q]) && !self.in_the_air(q))
            && !self.of_lump(q)
            && self.is_live(q)
        {
            q += self.w;
        }
        let last = &self.cells[q - self.w];
        // To read on is cheaper than to search.
        *left = left.saturating_sub(((q - p) / self.w / 8) as u32).max(1);
        !self.is_live(q)
            || !matches!(self.mat(q), WATER | BODY)
                && !self.of_lump(q)
                && loose(last)
                && !soft(last)
    }

    /// Whether the pixel stays on water that is under it.
    fn floats(&self, p: usize) -> bool {
        let c = &self.cells[p];
        c.mat == ICE || c.mat == WOOD && c.laid()
    }

    fn under(&self, l: &Lumps, p: usize, kind: Kind) -> Under {
        let q = p + self.w;
        let c = &self.cells[q];
        match c.mat {
            _ if has(&l.of_lumps, q) => Under::Nothing,
            m if open(m) => Under::Nothing,
            // Ice floats, and wood till it burns.
            WATER if !self.floats(p) => Under::Nothing,
            BODY if c.life == 0 => Under::Body,
            _ if self.in_the_air(q) => Under::Nothing,
            _ if loose(c) => {
                let mut q = q;
                let falls = |c: &Cell| loose(c) && (kind != Kind::Ground || !soft(c));
                while falls(&self.cells[q]) && self.is_live(q) {
                    q += self.w;
                }
                if self.is_live(q) && part(kind, &self.cells[q]) {
                    Under::Clod(q)
                } else {
                    Under::Firm
                }
            }
            _ => Under::Firm,
        }
    }

    /// Goes on with a search: whether the lump is held; `None`: not known yet.
    fn what_holds(&self, l: &mut Lumps, s: &mut Search, left: &mut u32) -> Option<bool> {
        let w = self.w;
        let kind = s.kind;
        while let Some(p) = s.open.pop() {
            s.found.push(p);
            let p = p as usize;
            let c = self.cells[p];
            if built(&c) {
                s.built = true;
                s.stands |= clod(&self.cells[p + w]) || soft(&self.cells[p + w]);
            }
            s.frozen |= c.mat == SOIL && clod(&c);
            s.soft |= soft(&c);
            let thin = |q: usize| {
                let part = |q: usize| part(kind, &self.cells[q]);
                !part(q - w) && !part(q + w) && !built(&self.cells[q])
            };
            // Below last: it is looked at first.
            for (q, way) in [(p - 1, -1), (p + 1, 1), (p - w, 0), (p + w, 0)] {
                let d = &self.cells[q];
                if !self.is_live(q) {
                    if !(open(d.mat) || matches!(d.mat, WATER | SNOW | BODY)) {
                        self.at_the_edge(l, s.seed);
                        return Some(true);
                    }
                    continue;
                }
                if has(&l.of_lumps, q) {
                    continue;
                }
                // Soft earth hangs from a clod, or lies on it: beside a clod or
                // over it, it does not hold it.
                let apart = q != p + w && clod(&c) && soft(d) || way != 0 && soft(&c) && clod(d);
                if part(kind, d) {
                    if apart {
                        continue;
                    }
                    if has(&l.firm, q) {
                        return Some(true);
                    }
                    if !has(&l.seen, q) {
                        if way != 0 && kind == Kind::Ground && thin(q) && !thin(p) {
                            s.links.push((q as u32, way as i8));
                        } else {
                            set(&mut l.seen, q);
                            s.open.push(q as u32);
                        }
                    }
                } else if q == p + w {
                    match self.under(l, p, kind) {
                        Under::Nothing => {}
                        Under::Clod(q) if has(&l.firm, q) => return Some(true),
                        Under::Clod(q) if has(&l.of_lumps, q) => {}
                        Under::Clod(q) => {
                            if !has(&l.seen, q) {
                                set(&mut l.seen, q);
                                s.open.push(q as u32);
                            }
                        }
                        Under::Body if kind != Kind::Crust => s.on.push(p as u32),
                        _ => return Some(true),
                    }
                } else if kind == Kind::Crust
                    && !(open(d.mat) || matches!(d.mat, WATER | SNOW | ASH))
                {
                    // A crust sticks to all it touches.
                    return Some(true);
                }
            }
            *left -= 1;
            if *left == 0 {
                return None;
            }
        }
        if s.built && !s.stands {
            // It hangs on what was built, and that never falls by itself.
            return Some(true);
        }
        if s.soft && !s.frozen {
            return Some(true);
        }
        // Soft earth that lies on a body is as on the ground, but for a body
        // that is stuck in it.
        let on = |&p: &u32| {
            let p = p as usize;
            soft(&self.cells[p]) && !has(&l.seen, self.under_body(p))
        };
        if s.on.iter().any(on) {
            return Some(true);
        }
        let mut links = 0;
        for (q, way) in std::mem::take(&mut s.links) {
            links += self.follow(l, s, q as usize, way as isize) as usize;
        }
        Some(links * A_LINK_HOLDS >= s.found.len())
    }

    /// The first pixel under the body under `p`.
    fn under_body(&self, p: usize) -> usize {
        let mut q = p + self.w;
        while self.mat(q) == BODY && q + self.w < self.cells.len() {
            q += self.w;
        }
        q
    }

    /// Whether the thin link that begins at `q` leads to something else. A
    /// spur that ends in the air is a part of the lump.
    fn follow(&self, l: &mut Lumps, s: &mut Search, q: usize, way: isize) -> bool {
        let mut end = q;
        loop {
            let c = &self.cells[end];
            if has(&l.seen, end) || has(&l.of_lumps, end) || !part(s.kind, c) {
                break;
            }
            let thick =
                part(s.kind, &self.cells[end - self.w]) || part(s.kind, &self.cells[end + self.w]);
            if thick
                || has(&l.firm, end)
                || !self.is_live(end)
                || !matches!(self.under(l, end, s.kind), Under::Nothing)
            {
                return true;
            }
            end = end.wrapping_add_signed(way);
        }
        let mut p = q;
        while p != end {
            set(&mut l.seen, p);
            s.found.push(p as u32);
            p = p.wrapping_add_signed(way);
        }
        false
    }

    fn at_the_edge(&self, l: &mut Lumps, seed: u32) {
        let at = self.place(seed as usize % self.w, seed as usize / self.w);
        if self.is_window() && !l.at_edge.contains(&at) {
            if l.at_edge.len() == EDGES {
                l.at_edge.remove(0);
            }
            l.at_edge.push(at);
        }
    }

    /// Nothing holds what the search found: it falls from now on.
    fn let_go(&mut self, l: &mut Lumps, s: Search, fresh: bool) {
        let w = self.w;
        if !fresh {
            // It took some steps: what is gone since is not of it.
            for &p in &s.found {
                if !part(s.kind, &self.cells[p as usize]) {
                    clear(&mut l.seen, p as usize);
                }
            }
        }
        // Not what lies on a body that is stuck in the lump, a root say: it
        // would hold the lump, and the lump it.
        for &p in &s.on {
            if has(&l.seen, self.under_body(p as usize)) {
                let mut p = p as usize;
                while has(&l.seen, p) {
                    clear(&mut l.seen, p);
                    p -= w;
                }
            }
        }
        l.of_lumps.resize(l.seen.len(), 0);
        let mut columns = Vec::new();
        let mut size = 0;
        for &p in &s.found {
            let p = p as usize;
            if !has(&l.seen, p) || has(&l.seen, p - w) {
                continue;
            }
            let mut end = p;
            while has(&l.seen, end + w) {
                end += w;
            }
            let (x, y0, y1) = (p % w, p / w, end / w);
            columns.push(Column {
                x: x as u16,
                y0: y0 as u16,
                y1: y1 as u16,
            });
            size += (y1 - y0 + 1) as u32;
        }
        columns.sort_unstable_by_key(|c| (c.x, u16::MAX - c.y1));
        for c in &columns {
            for y in c.y0..=c.y1 {
                let p = y as usize * w + c.x as usize;
                clear(&mut l.seen, p);
                set(&mut l.of_lumps, p);
            }
        }
        if size > 0 {
            let lump = Lump {
                low: columns.iter().map(|c| c.y1).max().unwrap_or(0),
                columns,
                rests: false,
                size,
                speed: 0.0,
                off: 0.0,
                fell: 0,
                wet: false,
                stuck: 0,
                bedded: 0,
            };
            if s.on.is_empty() {
                self.tell(&lump);
            }
            l.lumps.push(lump);
        }
    }

    fn tell(&mut self, lump: &Lump) {
        for c in &lump.columns {
            let n = (c.y1 - c.y0 + 1) as u32;
            let y = (c.y0 as usize + c.y1 as usize) / 2;
            self.note_many(Happening::Slumped, c.x as usize, y, n);
        }
    }

    // ---- the fall ---------------------------------------------------------------

    fn drop_lumps(&mut self, l: &mut Lumps) {
        if l.lumps.is_empty() {
            return;
        }
        // The lowest first: what is above it finds room.
        l.lumps.sort_by_key(|l| u16::MAX - l.low);
        let Lumps {
            lumps, of_lumps, ..
        } = l;
        let mut edges = Vec::new();
        lumps.retain_mut(|lump| {
            if lump.rests {
                return true;
            }
            let fastest = if lump.wet { SINKS } else { FASTEST };
            lump.speed = (lump.speed + PULL).min(fastest);
            lump.off += lump.speed;
            while lump.off >= 1.0 {
                lump.off -= 1.0;
                match self.stops(lump, of_lumps) {
                    Stop::No => self.sink(lump, of_lumps),
                    Stop::Waits if lump.stuck < STUCK => {
                        (lump.speed, lump.off) = (0.0, 0.0);
                        lump.stuck += 1;
                        return true;
                    }
                    Stop::OnBody => {
                        // It is on it for as long as that is there.
                        if lump.fell >= A_THUD {
                            self.tell(lump);
                        }
                        (lump.speed, lump.off, lump.fell) = (0.0, 0.0, 0);
                        lump.rests = true;
                        return true;
                    }
                    Stop::Lies if lump.fell > 0 && self.beds_in(lump, of_lumps) => {
                        self.sink(lump, of_lumps);
                    }
                    stop => {
                        if lump.fell >= A_THUD {
                            self.tell(lump);
                        }
                        self.not_of_lumps(lump, of_lumps);
                        if let (Stop::Edge, Some(c)) = (stop, lump.columns.first()) {
                            edges.push(c.y1 as u32 * self.w as u32 + c.x as u32);
                        }
                        return false;
                    }
                }
            }
            true
        });
        for p in edges {
            self.at_the_edge(l, p);
        }
        if l.lumps.is_empty() {
            l.of_lumps = Vec::new();
        }
    }

    /// What stops a lump from going down one pixel.
    fn stops(&self, lump: &Lump, of_lumps: &[u64]) -> Stop {
        let mut stop = Stop::No;
        for (i, c) in lump.columns.iter().enumerate() {
            let q = (c.y1 as usize + 1) * self.w + c.x as usize;
            if c.y1 >= self.live.y1 {
                return Stop::Edge;
            }
            let d = &self.cells[q];
            let on = match d.mat {
                _ if has(of_lumps, q) => Stop::Waits,
                m if open(m) => Stop::No,
                WATER if !self.floats(q - self.w) => Stop::No,
                SNOW | PACKED if self.makes_way(q) => Stop::No,
                _ if self.in_the_air(q) => Stop::No,
                BODY if d.life == 0 && !soft(&self.cells[q - self.w]) => Stop::OnBody,
                // What lies in a hollow of the lump comes along.
                _ if loose(d) && i > 0 && lump.columns[i - 1].x == c.x => {
                    let mut q = q;
                    while loose(&self.cells[q]) && !has(of_lumps, q) {
                        q += self.w;
                    }
                    if q / self.w == lump.columns[i - 1].y0 as usize {
                        Stop::No
                    } else {
                        return Stop::Lies;
                    }
                }
                _ => return Stop::Lies,
            };
            stop = match (stop, on) {
                (Stop::OnBody, _) | (_, Stop::OnBody) => Stop::OnBody,
                (Stop::Waits, _) | (_, Stop::Waits) => Stop::Waits,
                _ => Stop::No,
            };
        }
        stop
    }

    /// It came down on a few points of soft earth, its own or the ground's:
    /// they give way by a pixel, into the gaps beside them under the lump.
    /// `false`: it lies, and nothing changed.
    fn beds_in(&mut self, lump: &mut Lump, of_lumps: &mut [u64]) -> bool {
        let w = self.w;
        if lump.bedded == BEDS {
            return false;
        }
        // What stops it, by column: that pixel, or the one of the lump over it.
        let mut gives = Vec::new();
        for (i, c) in lump.columns.iter().enumerate() {
            let q = (c.y1 as usize + 1) * w + c.x as usize;
            let d = &self.cells[q];
            if open(d.mat) || d.mat == WATER || self.makes_way(q) || self.in_the_air(q) {
                continue;
            }
            if d.mat == SOIL && !clod(d) && !has(of_lumps, q) {
                gives.push((i, q));
            } else if soft(&self.cells[q - w]) && c.y1 > c.y0 {
                gives.push((i, q - w));
            } else {
                return false;
            }
        }
        if gives.len() * A_PEAK > lump.columns.len() {
            return false;
        }
        // The nearest gap for each.
        let mut to: Vec<usize> = Vec::new();
        for &(i, p) in &gives {
            let (at, x) = (lump.columns[i].x as isize, p % w);
            let gap = |d: isize| {
                let n = lump.columns.partition_point(|c| (c.x as isize) < at + d);
                let c = lump.columns.get(n).filter(|c| c.x as isize == at + d)?;
                // Under the pixel that comes down on it.
                let mut q = (c.y1 as usize + 2) * w + c.x as usize;
                while self.is_live(q) && open(self.mat(q + w)) && !to.contains(&(q + w)) {
                    q += w;
                }
                (self.is_live(q) && open(self.mat(q)) && !to.contains(&q)).then_some(q)
            };
            let wide = lump.columns.len().min(x.max(w - x)) as isize;
            let Some(q) = (1..=wide).find_map(|d| gap(d).or_else(|| gap(-d))) else {
                return false;
            };
            to.push(q);
        }
        for (&(i, p), q) in gives.iter().zip(to) {
            if has(of_lumps, p) {
                clear(of_lumps, p);
                lump.columns[i].y1 -= 1;
                lump.size -= 1;
            }
            self.cells[p].life |= LOOSE;
            self.swap(p, q);
            self.touched(p % w, p / w);
            self.touched(q % w, q / w);
        }
        lump.low = lump.columns.iter().map(|c| c.y1).max().unwrap_or(0);
        lump.bedded += 1;
        lump.speed *= 0.5;
        true
    }

    /// Whether the snow at `q` can be pressed into the snow under it.
    fn makes_way(&self, q: usize) -> bool {
        let (a, b) = (&self.cells[q], &self.cells[q + self.w]);
        a.mat == SNOW && matches!(b.mat, SNOW | PACKED) && a.mass + b.mass <= PRESSED
    }

    /// One pixel down, with all that lies on it.
    fn sink(&mut self, lump: &mut Lump, of_lumps: &mut [u64]) {
        let w = self.w;
        let mut pressed = 0;
        let was_wet = std::mem::take(&mut lump.wet);
        let high = lump.columns.iter().map(|c| c.y0).min().unwrap_or(0);
        let ends = [0, lump.columns.len() - 1].map(|i| lump.columns[i].x as i32);
        let mut pool = Pool::beside([ends[0], high as i32, ends[1] + 1, lump.low as i32 + 1], w);
        for i in 0..lump.columns.len() {
            let c = lump.columns[i];
            let (x, bottom) = (c.x as usize, c.y1 as usize + 1);
            let q = bottom * w + x;
            let top = self.load(x, c.y0 as usize, of_lumps);
            let mut closes = false;
            if self.makes_way(q) && !self.in_the_air(q) {
                self.cells[q + w] = pack(self.cells[q], self.cells[q + w]);
                self.cells[q] = self.air();
                self.mark(x, bottom + 1);
                pressed += 1;
            } else if self.mat(q) == WATER {
                lump.wet = true;
                self.cells[q].life = 0;
                if !was_wet && lump.speed > SINKS {
                    self.note(Happening::Splashed, x, bottom);
                }
                if self.mat((top - 1) * w + x) != WATER {
                    // It rises beside it, and closes over it.
                    self.spill(q, &mut pool);
                    closes = true;
                }
            }
            // What was under it is over it now.
            let under = self.cells[q];
            for y in (top..bottom).rev() {
                self.cells[(y + 1) * w + x] = self.cells[y * w + x];
            }
            self.cells[top * w + x] = under;
            if closes && self.room(top * w + x) {
                self.draw_in(top * w + x, &mut pool);
            }
            clear(of_lumps, c.y0 as usize * w + x);
            set(of_lumps, q);
            self.mark_column(x, top, bottom);
            self.stats.moved += (bottom - top) as u32;
            let c = &mut lump.columns[i];
            (c.y0, c.y1) = (c.y0 + 1, c.y1 + 1);
        }
        lump.fell += 1;
        lump.low += 1;
        lump.stuck = 0;
        lump.speed -= SNOW_TAKES * pressed as f32 / lump.size as f32;
        if lump.speed <= 0.0 {
            // The snow holds it from here on.
            (lump.speed, lump.off) = (0.0, 0.0);
        }
    }

    /// The highest pixel of what lies on the lump over `x`, `y`: it comes
    /// along.
    fn load(&self, x: usize, y: usize, of_lumps: &[u64]) -> usize {
        let mut top = y;
        while top > self.live.y0 as usize {
            let p = (top - 1) * self.w + x;
            let c = &self.cells[p];
            let lies = match c.mat {
                _ if loose(c) => true,
                // A twig by itself.
                WOOD => {
                    let stiff = |q: usize| stiff(&self.cells[q]);
                    !stiff(p - 1) && !stiff(p + 1) && !stiff(p - self.w)
                }
                _ => false,
            };
            if !lies || has(of_lumps, p) {
                break;
            }
            top -= 1;
        }
        top
    }

    /// All of a column changed, and what is beside it may move.
    fn mark_column(&mut self, x: usize, y0: usize, y1: usize) {
        self.mark(x, y0);
        self.mark(x, y1);
        let mut y = y0;
        while y < y1 {
            let end = (y / BLOCK * BLOCK + BLOCK - 1).min(y1);
            for x in [x - 1, x, x + 1] {
                let i = y / BLOCK * self.bw + x / BLOCK;
                self.next[i].add(x, y, x, end);
                self.hot[i] = true;
            }
            y = end + 1;
        }
    }

    /// Lifts the lump that `p` is of off a body that rises into it, by one
    /// pixel. `false`: it is of none.
    pub(crate) fn raise_lump(&mut self, p: usize) -> bool {
        if !self.of_lump(p) {
            return false;
        }
        let mut l = std::mem::take(&mut self.lumps);
        let w = self.w;
        if let Some(lump) = l.lumps.iter_mut().find(|l| l.has(p, w)) {
            // The highest first.
            let tops: Vec<usize> = (lump.columns.iter())
                .map(|c| self.load(c.x as usize, c.y0 as usize, &l.of_lumps))
                .collect();
            let free = (lump.columns.iter().zip(&tops)).all(|(c, &top)| {
                let q = (top - 1) * w + c.x as usize;
                top > self.live.y0 as usize && (self.room(q) || lump.has(q, w))
            });
            if free {
                for (c, &top) in lump.columns.iter_mut().zip(&tops).rev() {
                    let (x, bottom) = (c.x as usize, c.y1 as usize);
                    let over = self.cells[(top - 1) * w + x];
                    for y in top..=bottom {
                        self.cells[(y - 1) * w + x] = self.cells[y * w + x];
                    }
                    self.cells[bottom * w + x] = over;
                    clear(&mut l.of_lumps, bottom * w + x);
                    set(&mut l.of_lumps, (c.y0 as usize - 1) * w + x);
                    self.mark_column(x, top - 1, bottom);
                    (c.y0, c.y1) = (c.y0 - 1, c.y1 - 1);
                }
                lump.low -= 1;
                lump.rests = false;
            }
        }
        l.cuts.append(&mut self.lumps.cuts);
        self.lumps = l;
        true
    }

    // ---- when the box moves -------------------------------------------------------

    /// The box moved on by so many pixels. A lump that is not all in the part
    /// that is stepped is held, until the box moves again.
    pub(crate) fn move_lumps(&mut self, by: [i32; 2]) {
        let mut l = std::mem::take(&mut self.lumps);
        let (w, h) = (self.w as i32, self.h as i32);
        let go = |p: u32| {
            let (x, y) = (p as i32 % w - by[0], p as i32 / w - by[1]);
            (x > 0 && y > 0 && x < w - 1 && y < h - 1).then_some((y * w + x) as u32)
        };
        // A search begins again.
        l.cuts.extend(l.search.take().map(|s| s.seed));
        l.seen.fill(0);
        l.firm.fill(0);
        l.cuts = l.cuts.iter().filter_map(|&p| go(p)).collect();
        let r = self.live;
        let mut edges = Vec::new();
        l.lumps.retain_mut(|lump| {
            let fits = lump.columns.iter().all(|c| {
                let (x, y0, y1) = (c.x as i32 - by[0], c.y0 as i32 - by[1], c.y1 as i32 - by[1]);
                x >= r.x0 as i32 && x <= r.x1 as i32 && y0 >= r.y0 as i32 && y1 <= r.y1 as i32
            });
            if fits {
                lump.low = (lump.low as i32 - by[1]) as u16;
            }
            for c in &mut lump.columns {
                let to = |v: u16, by: i32| (v as i32 - by) as u16;
                if fits {
                    (c.x, c.y0, c.y1) = (to(c.x, by[0]), to(c.y0, by[1]), to(c.y1, by[1]));
                } else {
                    let p = c.y1 as u32 * w as u32 + c.x as u32;
                    edges.extend(go(p));
                }
            }
            fits
        });
        l.of_lumps.fill(0);
        for c in l.lumps.iter().flat_map(|l| &l.columns) {
            for y in c.y0..=c.y1 {
                set(&mut l.of_lumps, y as usize * w as usize + c.x as usize);
            }
        }
        // What the old end of the box held is asked again.
        let corner = self.corner();
        for [x, y] in std::mem::take(&mut l.at_edge) {
            let (x, y) = (x - corner[0], y - corner[1]);
            if x > 0 && y > 0 && x < w - 1 && y < h - 1 {
                l.cuts.push((y * w + x) as u32);
            } else {
                l.at_edge.push([x + corner[0], y + corner[1]]);
            }
        }
        l.cuts.append(&mut edges);
        self.lumps = l;
    }
}

enum Stop {
    No,
    /// Another lump is under it.
    Waits,
    OnBody,
    Lies,
    Edge,
}
