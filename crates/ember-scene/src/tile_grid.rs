//! What `TileMap` and `ChunkedTileMap` share (v0.5 T1, ADR-120): cell
//! edits that keep autotiles right around them, and the shadow faces of
//! colliding cells. Both work on whole-number cell coordinates (`i64`),
//! so an endless map can reach left of and above cell `(0, 0)`.

use crate::tiles::{Autotile, EMPTY};
use ember_core::math::Rect;
use ember_servers::Outlines;
use glam::{Affine2, Vec2};
use std::ops::Range;

/// A grid of symbols, read and written by cell.
pub(crate) trait Grid {
    /// The symbol at `(x, y)`; `None` when empty or not there.
    fn get(&self, x: i64, y: i64) -> Option<char>;
    /// Write `symbol` (`EMPTY` empties it). `true` if the cell changed.
    fn put(&mut self, x: i64, y: i64, symbol: char) -> bool;
}

/// The neighbour mask of `(x, y)` under `rule` (ADR-079): up 1, right
/// 2, down 4, left 8, and for a blob rule up-right 16, down-right 32,
/// down-left 64, up-left 128, for each neighbour that is terrain.
pub(crate) fn mask(grid: &impl Grid, rule: &Autotile, x: i64, y: i64) -> u8 {
    let is = |x: i64, y: i64| grid.get(x, y).is_some_and(|s| rule.contains(s));
    let sides = (is(x, y - 1) as u8)
        | (is(x + 1, y) as u8) << 1
        | (is(x, y + 1) as u8) << 2
        | (is(x - 1, y) as u8) << 3;
    if !rule.is_blob() {
        return sides;
    }
    sides
        | (is(x + 1, y - 1) as u8) << 4
        | (is(x + 1, y + 1) as u8) << 5
        | (is(x - 1, y + 1) as u8) << 6
        | (is(x - 1, y - 1) as u8) << 7
}

/// Re-pick the terrain cell `(x, y)`, if it is one. `true` if it changed.
pub(crate) fn repick(grid: &mut impl Grid, rule: &Autotile, x: i64, y: i64) -> bool {
    let Some(s) = grid.get(x, y) else {
        return false;
    };
    if !rule.contains(s) {
        return false;
    }
    let pick = rule.pick_at(mask(grid, rule, x, y), x, y);
    pick != s && grid.put(x, y, pick)
}

/// Write `symbol` at `(x, y)`, then let it and its neighbours that are
/// terrain (four, or eight for a blob rule) take the tile their
/// neighbours call for (with a `rule`).
/// Returns every cell that changed.
pub(crate) fn place(
    grid: &mut impl Grid,
    rule: Option<&Autotile>,
    x: i64,
    y: i64,
    symbol: char,
) -> Vec<(i64, i64)> {
    let mut changed = Vec::new();
    if grid.put(x, y, symbol) {
        changed.push((x, y));
    }
    if let Some(rule) = rule {
        for (cx, cy) in rule.around(x, y) {
            if repick(grid, rule, cx, cy) && !changed.contains(&(cx, cy)) {
                changed.push((cx, cy));
            }
        }
    }
    changed
}

/// Write `symbol` over the `w × h` cells from `(x, y)`, then re-pick the
/// terrain in and around the rectangle (with a `rule`). Returns how many
/// cells changed.
pub(crate) fn fill(
    grid: &mut impl Grid,
    rule: Option<&Autotile>,
    (x, y): (i64, i64),
    (w, h): (i64, i64),
    symbol: char,
) -> usize {
    if w <= 0 || h <= 0 {
        return 0;
    }
    let mut n = 0;
    for cy in y..y + h {
        for cx in x..x + w {
            n += grid.put(cx, cy, symbol) as usize;
        }
    }
    if let Some(rule) = rule {
        for cy in y - 1..=y + h {
            for cx in x - 1..=x + w {
                n += repick(grid, rule, cx, cy) as usize;
            }
        }
    }
    n
}

/// A symbol a game passes in: one character is a tile's symbol, a
/// longer text a tile's name in `set`; empty (or `" "`) is no tile.
/// `None` when it names nothing.
pub fn symbol_of(set: Option<&crate::TileSet>, tile: &str) -> Option<char> {
    let mut chars = tile.chars();
    match (chars.next(), chars.next()) {
        (None, _) => Some(EMPTY),
        (Some(c), None) if !c.is_control() => Some(c),
        (Some(_), None) => None,
        _ => set?.tiles.iter().find(|t| t.name == tile).map(|t| t.symbol),
    }
}

/// The columns and rows whose cells may reach into `area`, where `to`
/// maps the map's own space to `area`'s and cell `(0, 0)` sits at the
/// origin; a cell of margin on each side. `None` when `to` or
/// `cell_size` cannot be inverted.
pub(crate) fn cell_span(
    to: Affine2,
    area: Rect,
    cell_size: Vec2,
) -> Option<(Range<i64>, Range<i64>)> {
    if to.matrix2.determinant().abs() < 1e-9 || cell_size.x <= 0.0 || cell_size.y <= 0.0 {
        return None;
    }
    let back = to.inverse();
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for (x, y) in [(0.0, 0.0), (area.w, 0.0), (0.0, area.h), (area.w, area.h)] {
        let p = back.transform_point2(Vec2::new(area.x + x, area.y + y)) / cell_size;
        lo = lo.min(p);
        hi = hi.max(p);
    }
    if !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    // Clamped so a huge area cannot overflow.
    let span = |lo: f32, hi: f32| {
        let lo = (lo.floor() as f64 - 1.0).clamp(-1e15, 1e15) as i64;
        let hi = (hi.ceil() as f64 + 1.0).clamp(-1e15, 1e15) as i64;
        lo..hi.max(lo)
    };
    Some((span(lo.x, hi.x), span(lo.y, hi.y)))
}

/// The shadow faces of solid cells (ADR-101, ADR-105) over `cols` ×
/// `rows`: each edge between a cell that is `solid` and one that is not,
/// merged along a row or a column. `space` maps the map's own space
/// (cell `(c, r)` at `(c, r) × cell_size`) to the light's.
pub(crate) fn push_faces(
    space: Affine2,
    cell_size: Vec2,
    cols: Range<i64>,
    rows: Range<i64>,
    solid: impl Fn(i64, i64) -> bool,
    out: &mut Outlines,
) {
    if cols.is_empty() || rows.is_empty() {
        return;
    }
    let det = space.matrix2.determinant();
    // Solid on the right of a to b, as `Outlines::push_edge` wants; a
    // mirrored map turns it the other way.
    let mut edge = |a: Vec2, b: Vec2| {
        let (a, b) = (
            space.transform_point2(a * cell_size),
            space.transform_point2(b * cell_size),
        );
        if det > 0.0 {
            out.push_edge(a, b)
        } else {
            out.push_edge(b, a)
        }
    };
    let (c0, c1) = (cols.start, cols.end);
    let (r0, r1) = (rows.start, rows.end);
    // Horizontal faces, on the line between row `r - 1` and row `r`.
    face_runs(
        r0..=r1,
        c0..c1,
        |r, c| (solid(c, r - 1), solid(c, r)),
        |r, from, to, above| {
            let (a, b) = (
                Vec2::new(from as f32, r as f32),
                Vec2::new(to as f32, r as f32),
            );
            // Solid above: the face looks down, and runs back.
            if above { edge(b, a) } else { edge(a, b) }
        },
    );
    // Vertical faces, on the line between column `c - 1` and `c`.
    face_runs(
        c0..=c1,
        r0..r1,
        |c, r| (solid(c - 1, r), solid(c, r)),
        |c, from, to, left| {
            let (a, b) = (
                Vec2::new(c as f32, from as f32),
                Vec2::new(c as f32, to as f32),
            );
            // Solid on the left: the face looks right, and runs down.
            if left { edge(a, b) } else { edge(b, a) }
        },
    );
}

/// The faces on each of `lines`, merged into runs along it: where one
/// side of the line is solid and the other is not (`sides(line, i)`),
/// and the same side all along. `emit(line, from, to, first)` gets each
/// run, `first` when the solid side is the line's lower-numbered one.
fn face_runs(
    lines: std::ops::RangeInclusive<i64>,
    along: Range<i64>,
    sides: impl Fn(i64, i64) -> (bool, bool),
    mut emit: impl FnMut(i64, i64, i64, bool),
) {
    for line in lines {
        let mut run: Option<(i64, bool)> = None;
        for i in along.start..=along.end {
            let side = match (i < along.end).then(|| sides(line, i)) {
                Some((true, false)) => Some(true),
                Some((false, true)) => Some(false),
                _ => None,
            };
            if let Some((from, first)) = run
                && side != Some(first)
            {
                emit(line, from, i, first);
                run = None;
            }
            if run.is_none() {
                run = side.map(|first| (i, first));
            }
        }
    }
}

/// The horizontal runs of `row` among the cells `from..to` for which
/// `collides` holds, in cells: `(start, end)` pairs.
pub(crate) fn runs_in_row(from: i64, to: i64, collides: impl Fn(i64) -> bool) -> Vec<(i64, i64)> {
    let mut runs = Vec::new();
    let mut x = from;
    while x < to {
        if !collides(x) {
            x += 1;
            continue;
        }
        let start = x;
        while x < to && collides(x) {
            x += 1;
        }
        runs.push((start, x));
    }
    runs
}
