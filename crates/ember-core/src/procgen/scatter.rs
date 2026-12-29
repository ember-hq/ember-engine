//! Scatter: places things with a minimum spacing (blue noise), by rules,
//! the same chunk by chunk as all at once (v0.5 G1, ADR-121).
//!
//! ## How it stays the same across chunks
//!
//! Candidates come from a fixed grid of cells over the whole, endless
//! world: cell `c`'s candidates are drawn from `hash(stream, c, try)`, so
//! they do not depend on which part of the world is asked for. A rule
//! then gives each candidate a kind and a radius, or drops it. A kept
//! candidate is one that **no other candidate of higher priority** stands
//! closer to than the larger of their two radii (a Matérn type II
//! hard-core process). That decision only looks at candidates within the
//! largest radius, so a chunk asks for its own range plus that margin and
//! decides each of its points exactly as its neighbour would: no seams.
//!
//! The price is density: no two points are closer than their radius, but
//! the typical gap is about 1.5 to 2 times it, a little looser than a
//! packed Poisson-disc set. More tries per cell fill it closer.

use super::noise::Noise;
use super::seed::{Stream, mix, mix2, mix3, unit};
use super::terrain::{Ground, ground_at};
use std::collections::HashMap;

/// A place a scatter kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    /// Which kind it is, an index into the rules' kinds.
    pub kind: usize,
    /// Its spacing radius: no other point is closer than this (or the
    /// other's radius, whichever is larger).
    pub radius: f64,
    /// Its age, drawn from its kind's age range (0 when the kind has none).
    pub age: f64,
    /// A number in `[0, 1)` of its own, for the game: a flip, a lean, a
    /// colour.
    pub roll: f64,
    /// A stable id from the world seed and its place in the grid: the
    /// same point always has the same id, to save what happened to it.
    pub id: u64,
}

/// A candidate before the rules: where it is and its random numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub x: f64,
    pub y: f64,
    /// For choosing a kind, in `[0, 1)`.
    pub pick: f64,
    /// For the game ([`Point::roll`]), in `[0, 1)`.
    pub roll: f64,
    /// For the age, in `[0, 1)`.
    pub age: f64,
    pub id: u64,
    priority: u64,
}

/// What a rule says about a candidate it keeps: its kind and radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Proposal {
    pub kind: usize,
    pub radius: f64,
    pub age: f64,
}

#[derive(Debug, Clone, Copy)]
struct Live {
    c: Candidate,
    p: Proposal,
}

impl Live {
    /// Whether `other` outranks `self` (higher priority, the id breaking
    /// ties, so two candidates never both win).
    fn outranked_by(&self, other: &Live) -> bool {
        (other.c.priority, other.c.id) > (self.c.priority, self.c.id)
    }
}

fn candidate(stream: Stream, h: u64, x: f64, y: f64) -> Candidate {
    Candidate {
        x,
        y,
        pick: unit(mix(h, 2)),
        roll: unit(mix(h, 3)),
        age: unit(mix(h, 4)),
        id: mix(h ^ stream.key(), 5),
        priority: mix(h, 1),
    }
}

/// How many cells of size `cell` there are from `lo` to `hi`.
fn cells(lo: f64, hi: f64, cell: f64) -> f64 {
    (hi / cell).floor() - (lo / cell).floor() + 1.0
}

/// Points along a line, `x0 <= x < x1`: candidates every `cell` world
/// units (`tries` of them per cell), each given to `rule` (with `y` 0)
/// for a kind and a radius, then thinned so no two are closer than their
/// radius. A radius above `max_radius` counts as `max_radius`.
///
/// Sorted by `x`. Two ranges that meet give, together, exactly the points
/// of the range they make. A range that has no end gives none.
pub fn scatter_line(
    stream: Stream,
    x0: f64,
    x1: f64,
    cell: f64,
    tries: u32,
    max_radius: f64,
    mut rule: impl FnMut(&Candidate) -> Option<Proposal>,
) -> Vec<Point> {
    if x1 <= x0 || cell <= 0.0 || tries == 0 {
        return Vec::new();
    }
    let r = max_radius.max(0.0);
    let (lo, hi) = (x0 - r, x1 + r);
    if super::too_many(cells(lo, hi, cell) * f64::from(tries)) {
        return Vec::new();
    }
    let (c0, c1) = ((lo / cell).floor() as i64, (hi / cell).floor() as i64);
    let mut live: Vec<Live> = Vec::new();
    for c in c0..=c1 {
        for t in 0..i64::from(tries) {
            let h = mix2(stream.key(), c, t);
            let x = (c as f64 + unit(h)) * cell;
            if x < lo || x >= hi {
                continue;
            }
            let cand = candidate(stream, h, x, 0.0);
            if let Some(mut p) = rule(&cand) {
                p.radius = p.radius.clamp(0.0, r);
                live.push(Live { c: cand, p });
            }
        }
    }
    live.sort_by(|a, b| a.c.x.total_cmp(&b.c.x).then(a.c.id.cmp(&b.c.id)));
    let mut out = Vec::new();
    for (i, me) in live.iter().enumerate() {
        if me.c.x < x0 || me.c.x >= x1 {
            continue;
        }
        let beaten =
            |q: &Live| me.outranked_by(q) && (q.c.x - me.c.x).abs() < me.p.radius.max(q.p.radius);
        let left = live[..i]
            .iter()
            .rev()
            .take_while(|q| me.c.x - q.c.x < r)
            .any(&beaten);
        let right = live[i + 1..]
            .iter()
            .take_while(|q| q.c.x - me.c.x < r)
            .any(&beaten);
        if !left && !right {
            out.push(point(me));
        }
    }
    out
}

fn point(l: &Live) -> Point {
    Point {
        x: l.c.x,
        y: l.c.y,
        kind: l.p.kind,
        radius: l.p.radius,
        age: l.p.age,
        roll: l.c.roll,
        id: l.c.id,
    }
}

/// Points in an area, `x0 <= x < x1` and `y0 <= y < y1`: the 2D form of
/// [`scatter_line`], with square cells. Sorted by `y`, then `x`.
#[allow(clippy::too_many_arguments)]
pub fn scatter_area(
    stream: Stream,
    (x0, y0): (f64, f64),
    (x1, y1): (f64, f64),
    cell: f64,
    tries: u32,
    max_radius: f64,
    mut rule: impl FnMut(&Candidate) -> Option<Proposal>,
) -> Vec<Point> {
    if x1 <= x0 || y1 <= y0 || cell <= 0.0 || tries == 0 {
        return Vec::new();
    }
    let r = max_radius.max(0.0);
    let (lx, hx, ly, hy) = (x0 - r, x1 + r, y0 - r, y1 + r);
    if super::too_many(cells(lx, hx, cell) * cells(ly, hy, cell) * f64::from(tries)) {
        return Vec::new();
    }
    let (cx0, cx1) = ((lx / cell).floor() as i64, (hx / cell).floor() as i64);
    let (cy0, cy1) = ((ly / cell).floor() as i64, (hy / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<Live>> = HashMap::new();
    let mut inside: Vec<((i64, i64), usize)> = Vec::new();
    for cy in cy0..=cy1 {
        for cx in cx0..=cx1 {
            for t in 0..i64::from(tries) {
                let h = mix3(stream.key(), cx, cy, t);
                let x = (cx as f64 + unit(mix(h, 6))) * cell;
                let y = (cy as f64 + unit(mix(h, 7))) * cell;
                if x < lx || x >= hx || y < ly || y >= hy {
                    continue;
                }
                let cand = candidate(stream, h, x, y);
                if let Some(mut p) = rule(&cand) {
                    p.radius = p.radius.clamp(0.0, r);
                    let list = grid.entry((cx, cy)).or_default();
                    if x >= x0 && x < x1 && y >= y0 && y < y1 {
                        inside.push(((cx, cy), list.len()));
                    }
                    list.push(Live { c: cand, p });
                }
            }
        }
    }
    let reach = (r / cell).ceil() as i64;
    let mut out = Vec::new();
    for (at, i) in inside {
        let me = grid[&at][i];
        let mut beaten = false;
        'search: for dy in -reach..=reach {
            for dx in -reach..=reach {
                let Some(list) = grid.get(&(at.0.wrapping_add(dx), at.1.wrapping_add(dy))) else {
                    continue;
                };
                for q in list {
                    if !me.outranked_by(q) {
                        continue;
                    }
                    let d = me.p.radius.max(q.p.radius);
                    let (ex, ey) = (q.c.x - me.c.x, q.c.y - me.c.y);
                    if ex * ex + ey * ey < d * d {
                        beaten = true;
                        break 'search;
                    }
                }
            }
        }
        if !beaten {
            out.push(point(&me));
        }
    }
    out.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then(a.x.total_cmp(&b.x))
            .then(a.id.cmp(&b.id))
    });
    out
}

/// An allowed span of a measure, both ends included. The default allows
/// everything.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub min: f64,
    pub max: f64,
}

impl Default for Span {
    fn default() -> Self {
        Self::ANY
    }
}

impl Span {
    pub const ANY: Self = Self {
        min: f64::NEG_INFINITY,
        max: f64::INFINITY,
    };

    pub const fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }

    pub fn contains(&self, v: f64) -> bool {
        v >= self.min && v <= self.max
    }
}

/// One kind of thing a [`Scatter`] places (birch, pine, a rock), and
/// where it may stand.
#[derive(Debug, Clone, PartialEq)]
pub struct KindRule {
    pub name: String,
    /// The space it keeps around itself, in world units.
    pub radius: f64,
    /// How often it is chosen among the kinds allowed at a spot.
    pub weight: f64,
    /// The ground's `y` there (world units, down is positive).
    pub height: Span,
    /// How steep the ground is there: rise per world unit, 0 flat, 1 is
    /// 45°. Either way up.
    pub slope: Span,
    /// How much higher the spot is than the ground around it (world units):
    /// above 0 a crest or ridge, below 0 a hollow or a sheltered dip.
    pub relief: Span,
    /// How far below the ground (area scatters): 0 on it, 40 forty units
    /// down. Line scatters stand on the ground, at 0.
    pub depth: Span,
    /// A noise the spot's value must fall in (dry ground, a clearing),
    /// and its allowed span.
    pub mask: Option<(Noise, Span)>,
    /// The ages it is drawn with.
    pub age: Span,
    /// How ages spread: 1 evenly, 2 or more mostly young (a natural
    /// forest), below 1 mostly old.
    pub age_bias: f64,
}

impl Default for KindRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            radius: 32.0,
            weight: 1.0,
            height: Span::ANY,
            slope: Span::ANY,
            relief: Span::ANY,
            depth: Span::ANY,
            mask: None,
            age: Span::new(0.0, 0.0),
            age_bias: 1.0,
        }
    }
}

impl KindRule {
    pub fn new(name: &str, radius: f64) -> Self {
        Self {
            name: name.into(),
            radius,
            ..Self::default()
        }
    }

    /// The age for a draw `u` in `[0, 1)`: `u / (u + (1 - u) bias)` across
    /// the age span (a curve without `powf`, so it is the same
    /// everywhere).
    pub fn age_for(&self, u: f64) -> f64 {
        let (lo, hi) = (self.age.min, self.age.max);
        if hi <= lo || !lo.is_finite() || !hi.is_finite() {
            return if lo.is_finite() { lo } else { 0.0 };
        }
        let b = self.age_bias.max(1e-6);
        let t = u / (u + (1.0 - u) * b);
        lo + (hi - lo) * t
    }
}

/// How the two kinds of scatter place their points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScatterMode {
    /// Along `x`, standing on the ground: trees, bushes, rocks on the
    /// surface.
    #[default]
    Line,
    /// Anywhere in an area: stones in the soil, ore, clouds.
    Area,
}

impl ScatterMode {
    pub const NAMES: &'static [&'static str] = &["Line", "Area"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Area => "Area",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Line" => Some(Self::Line),
            "Area" => Some(Self::Area),
            _ => None,
        }
    }
}

impl crate::VariantValue for ScatterMode {
    fn to_variant(&self) -> crate::Variant {
        crate::Variant::String(self.name().into())
    }
    fn from_variant(v: &crate::Variant) -> Option<Self> {
        Self::from_name(v.as_str()?)
    }
}

/// What a [`Scatter`]'s rules say at one spot: see [`Scatter::allowed_at`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Allowed {
    /// A keep-out covers the spot: nothing stands there.
    pub kept_out: bool,
    /// The ground's `y` under the spot.
    pub ground: f64,
    /// Bit `i` is set when kind `i` may stand there (the first 32 kinds).
    pub kinds: u32,
}

/// Rules for placing several kinds of things: each candidate spot keeps
/// the kinds whose rules allow it, picks one by weight, and keeps its
/// spacing. Pure: the same rules, seed and range give the same points.
#[derive(Debug, Clone, PartialEq)]
pub struct Scatter {
    pub stream: Stream,
    pub mode: ScatterMode,
    pub kinds: Vec<KindRule>,
    /// Candidates per cell: more fill the space closer (1 to 16).
    pub tries: u32,
    /// The cell size of the candidate grid; 0 uses the smallest radius.
    pub cell: f64,
    /// Places nothing may stand: `(x0, y0, x1, y1)` boxes (a line scatter
    /// only reads their `x`).
    pub keep_out: Vec<(f64, f64, f64, f64)>,
    /// How far each side the relief compares with, in world units.
    pub relief_reach: f64,
    /// How far each side the steepness is measured, in world units.
    pub slope_step: f64,
}

impl Scatter {
    pub fn new(stream: Stream, kinds: Vec<KindRule>) -> Self {
        Self {
            stream,
            mode: ScatterMode::Line,
            kinds,
            tries: 4,
            cell: 0.0,
            keep_out: Vec::new(),
            relief_reach: 96.0,
            slope_step: 4.0,
        }
    }

    /// The largest radius among the kinds.
    pub fn max_radius(&self) -> f64 {
        self.kinds.iter().map(|k| k.radius).fold(0.0, f64::max)
    }

    /// The candidate grid's cell size.
    pub fn cell_size(&self) -> f64 {
        if self.cell > 0.0 {
            return self.cell;
        }
        let min = self
            .kinds
            .iter()
            .filter(|k| k.radius > 0.0 && k.weight > 0.0)
            .map(|k| k.radius)
            .fold(f64::INFINITY, f64::min);
        if min.is_finite() { min } else { 32.0 }
    }

    fn kept_out(&self, x: f64, y: f64) -> bool {
        self.keep_out
            .iter()
            .any(|&(x0, y0, x1, y1)| match self.mode {
                ScatterMode::Line => x >= x0 && x < x1,
                ScatterMode::Area => x >= x0 && x < x1 && y >= y0 && y < y1,
            })
    }

    /// Whether a kind's rule reads the ground's slope or relief.
    fn reads_shape(&self) -> bool {
        self.kinds
            .iter()
            .any(|k| k.slope != Span::ANY || k.relief != Span::ANY)
    }

    /// What the ground and the spot are at `(x, y)`: the ground under
    /// `x`, the spot's `y` and its depth below the ground.
    fn spot(&self, x: f64, y: f64, surface: Option<&dyn Fn(f64) -> f64>) -> (Ground, f64, f64) {
        let ground = match surface {
            // Slope and relief cost four more samples: only when a rule
            // reads them.
            Some(s) if self.reads_shape() => ground_at(s, x, self.slope_step, self.relief_reach),
            Some(s) => Ground {
                y: s(x),
                slope: 0.0,
                relief: 0.0,
            },
            None => Ground {
                y: 0.0,
                slope: 0.0,
                relief: 0.0,
            },
        };
        let y = match self.mode {
            ScatterMode::Line => ground.y,
            ScatterMode::Area => y,
        };
        let depth = match self.mode {
            ScatterMode::Line => 0.0,
            ScatterMode::Area => y - ground.y,
        };
        (ground, y, depth)
    }

    /// Whether `k`'s rule allows a spot at `(x, y)` on `ground`, `depth`
    /// below it (its weight not counted).
    fn rule_allows(&self, k: &KindRule, ground: &Ground, x: f64, y: f64, depth: f64) -> bool {
        k.height.contains(ground.y)
            && k.slope.contains(ground.slope)
            && k.relief.contains(ground.relief)
            && k.depth.contains(depth)
            && k.mask.as_ref().is_none_or(|(noise, span)| {
                span.contains(match self.mode {
                    ScatterMode::Line => noise.sample1(x),
                    ScatterMode::Area => noise.sample2(x, y),
                })
            })
    }

    /// The kind and radius at a candidate, or `None`.
    fn propose(&self, c: &Candidate, surface: Option<&dyn Fn(f64) -> f64>) -> Option<Proposal> {
        let (ground, y, depth) = self.spot(c.x, c.y, surface);
        if self.kept_out(c.x, y) {
            return None;
        }
        // Small rule lists: a fixed array avoids an allocation per try.
        let mut weights = [0.0_f64; 32];
        let n = self.kinds.len().min(weights.len());
        for (i, k) in self.kinds.iter().take(n).enumerate() {
            if k.weight > 0.0 && self.rule_allows(k, &ground, c.x, y, depth) {
                weights[i] = k.weight;
            }
        }
        let kind = super::seed::pick_weighted(&weights[..n], c.pick)?;
        let rule = &self.kinds[kind];
        Some(Proposal {
            kind,
            radius: rule.radius,
            age: rule.age_for(c.age),
        })
    }

    /// What the rules say at `x` (a line scatter: on the ground there) or
    /// at `(x, y)` (an area scatter), before spacing: whether a keep-out
    /// covers it and which kinds may stand there. What the editor's rule
    /// overlay tints (v0.5 G2).
    pub fn allowed_at(&self, x: f64, y: f64, surface: Option<&dyn Fn(f64) -> f64>) -> Allowed {
        let (ground, y, depth) = self.spot(x, y, surface);
        let mut kinds = 0_u32;
        for (i, k) in self.kinds.iter().take(32).enumerate() {
            if k.weight > 0.0 && self.rule_allows(k, &ground, x, y, depth) {
                kinds |= 1 << i;
            }
        }
        Allowed {
            kept_out: self.kept_out(x, y),
            ground: ground.y,
            kinds,
        }
    }

    /// The points in `x0 <= x < x1` (a line scatter; `y` is the ground's)
    /// or in the box `(x0, y0)`–`(x1, y1)` (an area scatter). `surface`
    /// is the ground's `y` at an `x`; without it the ground is flat at 0.
    pub fn points(
        &self,
        (x0, y0): (f64, f64),
        (x1, y1): (f64, f64),
        surface: Option<&dyn Fn(f64) -> f64>,
    ) -> Vec<Point> {
        let cell = self.cell_size();
        let tries = self.tries.clamp(1, 16);
        let r = self.max_radius();
        match self.mode {
            ScatterMode::Line => {
                let mut pts = scatter_line(self.stream, x0, x1, cell, tries, r, |c| {
                    self.propose(c, surface)
                });
                if let Some(s) = surface {
                    for p in &mut pts {
                        p.y = s(p.x);
                    }
                }
                pts
            }
            ScatterMode::Area => {
                scatter_area(self.stream, (x0, y0), (x1, y1), cell, tries, r, |c| {
                    self.propose(c, surface)
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen::{NoiseKind, NoiseParams, WorldSeed};

    fn any(r: f64) -> impl FnMut(&Candidate) -> Option<Proposal> {
        move |_| {
            Some(Proposal {
                kind: 0,
                radius: r,
                age: 0.0,
            })
        }
    }

    #[test]
    fn line_points_keep_their_spacing() {
        let s = WorldSeed(5).stream("t");
        let pts = scatter_line(s, -1000.0, 1000.0, 20.0, 4, 20.0, any(20.0));
        assert!(pts.len() > 30, "{}", pts.len());
        for w in pts.windows(2) {
            assert!(w[1].x - w[0].x >= 20.0, "{:?}", w);
        }
        // Typical gap well under 2.5 radii.
        let gap = 2000.0 / pts.len() as f64;
        assert!(gap < 50.0, "{gap}");
    }

    #[test]
    fn a_range_that_has_no_end_has_no_points() {
        let s = WorldSeed(5).stream("t");
        let ends = [
            (f64::NEG_INFINITY, f64::INFINITY),
            (0.0, f64::INFINITY),
            (0.0, 1e300),
        ];
        for (a, b) in ends {
            let line = scatter_line(s, a, b, 20.0, 4, 20.0, |_| None);
            assert!(line.is_empty());
            let wide = scatter_area(s, (a, 0.0), (b, 9.0), 20.0, 4, 20.0, |_| None);
            let tall = scatter_area(s, (0.0, a), (9.0, b), 20.0, 4, 20.0, |_| None);
            assert!(wide.is_empty() && tall.is_empty());
        }
        let endless = scatter_line(s, 0.0, 9.0, 20.0, 4, f64::INFINITY, |_| None);
        assert!(endless.is_empty());
    }

    #[test]
    fn chunks_join_without_seams() {
        let s = WorldSeed(11).stream("t");
        let mut rule = |c: &Candidate| {
            Some(Proposal {
                kind: usize::from(c.pick > 0.5),
                radius: if c.pick > 0.5 { 30.0 } else { 12.0 },
                age: 0.0,
            })
        };
        let whole = scatter_line(s, -640.0, 1280.0, 12.0, 3, 30.0, &mut rule);
        let mut parts = Vec::new();
        let mut x = -640.0;
        while x < 1280.0 {
            parts.extend(scatter_line(s, x, x + 160.0, 12.0, 3, 30.0, &mut rule));
            x += 160.0;
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn area_chunks_join_without_seams() {
        let s = WorldSeed(3).stream("rocks");
        let whole = scatter_area(s, (0.0, 0.0), (256.0, 256.0), 8.0, 2, 16.0, any(16.0));
        assert!(whole.len() > 40);
        let mut parts = Vec::new();
        for cy in 0..4 {
            for cx in 0..4 {
                let (x, y) = (f64::from(cx) * 64.0, f64::from(cy) * 64.0);
                parts.extend(scatter_area(
                    s,
                    (x, y),
                    (x + 64.0, y + 64.0),
                    8.0,
                    2,
                    16.0,
                    any(16.0),
                ));
            }
        }
        let key = |p: &Point| (p.y.to_bits(), p.x.to_bits());
        let mut a = whole.clone();
        a.sort_by_key(key);
        parts.sort_by_key(key);
        assert_eq!(a, parts);
        for (i, p) in whole.iter().enumerate() {
            for q in &whole[i + 1..] {
                let d = ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt();
                assert!(d >= 16.0, "{d}");
            }
        }
    }

    #[test]
    fn rules_choose_kinds_by_ground() {
        // A ridge at x = 0, a hollow at x = ±200 (y down).
        let surface = |x: f64| -100.0 * (1.0 - (x / 200.0) * (x / 200.0)).abs();
        let pine = KindRule {
            relief: Span::new(1.0, f64::INFINITY),
            ..KindRule::new("pine", 16.0)
        };
        let oak = KindRule {
            relief: Span::new(f64::NEG_INFINITY, -1.0),
            ..KindRule::new("oak", 16.0)
        };
        let mut sc = Scatter::new(WorldSeed(1).stream("trees"), vec![pine, oak]);
        sc.relief_reach = 40.0;
        let pts = sc.points((-150.0, 0.0), (150.0, 0.0), Some(&surface));
        assert!(!pts.is_empty());
        for p in &pts {
            let g = ground_at(&surface, p.x, 4.0, 40.0);
            assert_eq!(p.y, g.y);
            if p.kind == 0 {
                assert!(g.relief >= 1.0);
            } else {
                assert!(g.relief <= -1.0);
            }
        }
    }

    #[test]
    fn masks_keep_out_and_ages() {
        let mask = Noise::new(
            WorldSeed(2).stream("dry"),
            NoiseParams::new(NoiseKind::Gradient, 100.0),
        );
        let birch = KindRule {
            mask: Some((mask, Span::new(0.0, 1.0))),
            age: Span::new(0.0, 100.0),
            age_bias: 3.0,
            ..KindRule::new("birch", 10.0)
        };
        let mut sc = Scatter::new(WorldSeed(2).stream("trees"), vec![birch]);
        sc.keep_out.push((100.0, 0.0, 200.0, 0.0));
        let pts = sc.points((-2000.0, 0.0), (2000.0, 0.0), None);
        assert!(pts.len() > 20);
        let mut young = 0;
        for p in &pts {
            assert!(mask.sample1(p.x) >= 0.0);
            assert!(!(100.0..200.0).contains(&p.x));
            assert!((0.0..=100.0).contains(&p.age));
            young += usize::from(p.age < 50.0);
        }
        assert!(young * 3 > pts.len() * 2, "{young} of {}", pts.len());
    }

    #[test]
    fn allowed_at_agrees_with_the_points() {
        let surface = |x: f64| -100.0 * (1.0 - (x / 200.0) * (x / 200.0)).abs();
        let pine = KindRule {
            relief: Span::new(1.0, f64::INFINITY),
            ..KindRule::new("pine", 16.0)
        };
        let oak = KindRule {
            relief: Span::new(f64::NEG_INFINITY, -1.0),
            ..KindRule::new("oak", 16.0)
        };
        let off = KindRule {
            weight: 0.0,
            ..KindRule::new("off", 16.0)
        };
        let mut sc = Scatter::new(WorldSeed(1).stream("trees"), vec![pine, oak, off]);
        sc.relief_reach = 40.0;
        sc.keep_out.push((50.0, 0.0, 80.0, 0.0));
        let s: &dyn Fn(f64) -> f64 = &surface;
        for p in sc.points((-150.0, 0.0), (150.0, 0.0), Some(s)) {
            let a = sc.allowed_at(p.x, 0.0, Some(s));
            assert!(!a.kept_out);
            assert_eq!(a.ground, p.y);
            assert_ne!(a.kinds & (1 << p.kind), 0, "{p:?} {a:?}");
        }
        let a = sc.allowed_at(60.0, 0.0, Some(s));
        assert!(a.kept_out);
        // A kind of weight 0 is never allowed.
        for i in -150..150 {
            assert_eq!(sc.allowed_at(f64::from(i), 0.0, Some(s)).kinds & 4, 0);
        }
    }

    #[test]
    fn age_curve() {
        let k = KindRule {
            age: Span::new(10.0, 20.0),
            ..KindRule::default()
        };
        assert_eq!(k.age_for(0.0), 10.0);
        assert_eq!(k.age_for(0.5), 15.0);
        let none = KindRule::default();
        assert_eq!(none.age_for(0.7), 0.0);
    }
}
