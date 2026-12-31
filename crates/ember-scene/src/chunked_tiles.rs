//! `ChunkedTileMap`: an endless tile map made in square chunks as the
//! camera moves (v0.5 T1, ADR-120).
//!
//! Chunks touching the camera's view, plus `load_radius` chunks around
//! it, are made; chunks farther than `unload_radius` are dropped. A new
//! chunk is filled by a [`ChunkGenerator`] set from Rust (a procedural
//! node, ADR-120's interface) or, without one, by scripts listening to
//! its `chunk_needed` signal. What a game changes afterwards is kept as
//! *edits*: per chunk, only the cells that differ from what the
//! generator made. A dropped chunk is made again with its edits, and
//! only edits are saved (ADR-092's spirit: only what differs).
//!
//! Cells have whole-number coordinates that go on forever both ways
//! (`i64`). The map's own space starts at its *origin cell*, normally
//! `(0, 0)`; far from it, the map can move the origin and the world
//! with it, so positions stay small and precise (`rebase_distance`).

use crate::library::NormalSlot;
use crate::tile_grid::{self, Grid};
use crate::tiles::EMPTY;
use crate::{
    Autotile, DrawContext, Node, NodeContext, NodeId, NodeName, NodeTree, PropertyHint, Tile,
    TileSet,
};
use ember_assets::{Handle, Texture};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Object, Variant, VariantValue};
use ember_servers::{Light, Outlines, TextureFilter};
use glam::{Affine2, Vec2};
use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A chunk's key: its column and row among chunks.
pub type ChunkKey = (i32, i32);

/// The most chunks wanted along one axis around a view: a view zoomed
/// far out stops there instead of making thousands.
pub const MAX_CHUNKS_ACROSS: i32 = 24;

/// A rectangle of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl CellRect {
    pub fn contains(&self, x: i64, y: i64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// What a generator is asked to make: the chunk, its cells and the
/// map's seed (ADR-120, the interface procedural nodes target).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkRequest {
    /// The chunk's column and row among chunks.
    pub chunk: ChunkKey,
    /// Its cells: `chunk × chunk_size`, `chunk_size` square.
    pub rect: CellRect,
    /// The map's `seed`.
    pub seed: i64,
}

/// The cells of one chunk being made, written by map cell coordinates.
/// Every cell starts empty.
pub struct ChunkBuffer<'a> {
    rect: CellRect,
    cells: &'a mut [char],
}

impl<'a> ChunkBuffer<'a> {
    /// A buffer over `cells` (row by row, `rect.w × rect.h`).
    pub fn new(rect: CellRect, cells: &'a mut [char]) -> Self {
        debug_assert_eq!(cells.len() as i64, rect.w * rect.h);
        Self { rect, cells }
    }

    /// The cells it holds.
    pub fn rect(&self) -> CellRect {
        self.rect
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        self.rect
            .contains(x, y)
            .then(|| ((y - self.rect.y) * self.rect.w + (x - self.rect.x)) as usize)
    }

    /// The symbol at map cell `(x, y)`; `None` when empty or outside.
    pub fn get(&self, x: i64, y: i64) -> Option<char> {
        self.index(x, y)
            .map(|i| self.cells[i])
            .filter(|c| *c != EMPTY)
    }

    /// Put `symbol` at map cell `(x, y)` (`None` empties it). `false`
    /// outside the chunk or for a control character.
    pub fn set(&mut self, x: i64, y: i64, symbol: Option<char>) -> bool {
        let s = symbol.unwrap_or(EMPTY);
        match self.index(x, y) {
            Some(i) if !s.is_control() => {
                self.cells[i] = s;
                true
            }
            _ => false,
        }
    }

    /// Put `symbol` in the part of the `w × h` rectangle from `(x, y)`
    /// that is in the chunk.
    pub fn fill_rect(&mut self, x: i64, y: i64, w: i64, h: i64, symbol: Option<char>) {
        let r = self.rect;
        for cy in y.max(r.y)..(y + h).min(r.y + r.h) {
            for cx in x.max(r.x)..(x + w).min(r.x + r.w) {
                self.set(cx, cy, symbol);
            }
        }
    }
}

/// Fills new chunks (ADR-120). Set one with
/// [`ChunkedTileMap::set_generator`]; it is called on the main thread,
/// for one chunk at a time, within the map's time budget per frame. It
/// must give the same cells for the same request: a dropped chunk is
/// made again, and only edits are saved.
pub trait ChunkGenerator: Send + Sync {
    fn generate(&self, request: &ChunkRequest, out: &mut ChunkBuffer<'_>);
}

impl<F: Fn(&ChunkRequest, &mut ChunkBuffer<'_>) + Send + Sync> ChunkGenerator for F {
    fn generate(&self, request: &ChunkRequest, out: &mut ChunkBuffer<'_>) {
        self(request, out)
    }
}

/// Emitted (at the end of the pass) for a new chunk when the map has no
/// generator: fill `request.rect` with `set_cell` / `fill_rect` now.
/// Scripts hear it as `chunk_needed(chunk_x, chunk_y, x, y, w, h, seed)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkNeeded {
    pub node: NodeId,
    pub request: ChunkRequest,
}

/// Emitted when a chunk was dropped: free what was placed on it.
/// Scripts hear it as `chunk_dropped(chunk_x, chunk_y)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkDropped {
    pub node: NodeId,
    pub chunk: ChunkKey,
}

/// Emitted when the map moved its origin and the world with it:
/// everything beside the map moved by `moved` (parent-space pixels).
/// Scripts hear it as `origin_shifted(moved)`, to fix positions they
/// keep in their own fields.
#[derive(Debug, Clone, PartialEq)]
pub struct OriginShifted {
    pub node: NodeId,
    pub moved: Vec2,
    /// The new origin cell.
    pub origin: (i64, i64),
}

/// How the last frames went, for tests and the profiler's eye.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChunkStats {
    /// Chunks held now.
    pub loaded: usize,
    /// Chunks made (or asked for) in the last update.
    pub made_last: usize,
    /// Milliseconds the generator took in the last update (natively;
    /// `0` without a clock).
    pub generate_ms_last: f64,
    /// The most milliseconds it took in one update so far.
    pub generate_ms_max: f64,
    /// Chunks made since the map started.
    pub made_total: usize,
    /// Chunks dropped since the map started.
    pub dropped_total: usize,
}

#[derive(Debug, Clone)]
struct Chunk {
    cells: Vec<char>,
    /// What the generator made (autotile picks included), to tell edits.
    generated: Vec<char>,
    /// Asked for with `chunk_needed`, not finished yet: writes are the
    /// generator's, not edits.
    generating: bool,
}

/// How a cell write counts.
#[derive(Clone, Copy, PartialEq)]
enum Write {
    /// A game edit: kept when it differs from what was generated.
    Edit,
    /// Part of making the chunk (autotile picks after it was made).
    Made,
}

#[derive(Debug, Clone)]
enum Pending {
    Needed(ChunkRequest),
    Dropped(ChunkKey),
}

/// A tile map without edges, made in chunks around the camera. See the
/// module docs and ADR-120.
///
/// Saved properties: `position`, `rotation`, `scale`, `cell_size`,
/// `tile_set`, `normal_map`, `modulate`, `collision_layer`,
/// `casts_shadow`, `chunk_size`, `chunk_rows`, `load_radius`,
/// `unload_radius`, `chunks_per_frame`, `generate_budget_ms`, `seed`,
/// `rebase_distance`, `edits`, plus `visible` and `z`.
#[derive(Clone)]
pub struct ChunkedTileMap {
    name: String,
    pub transform: Transform2D,
    pub cell_size: Vec2,
    pub z: f32,
    pub visible: bool,
    /// Multiplies every tile's colour.
    pub modulate: Color,
    /// The layers its colliding tiles sit on; `0` gives it no collision.
    pub collision_layer: u32,
    /// Whether its colliding tiles stop the light of a `Light2D` with
    /// `shadows`.
    pub casts_shadow: bool,
    /// Asset path of the tile set.
    pub tile_set_path: String,
    /// A normal map of the tile set's picture (ADR-111).
    pub normal_map: String,
    /// Cells per side of a chunk (at least 4).
    chunk_size: u32,
    /// `0`: endless up and down. Otherwise only chunk rows `0..chunk_rows`
    /// are made: the map is `chunk_rows × chunk_size` cells tall, from
    /// row 0 down, and endless sideways.
    pub chunk_rows: u32,
    /// Chunks made around the view, beyond those it touches.
    pub load_radius: u32,
    /// Chunks farther than this from the view are dropped (at least
    /// `load_radius`; the gap keeps a chunk at the edge from being made
    /// and dropped again and again).
    pub unload_radius: u32,
    /// The most chunks made per frame outside the view (the view's own
    /// are always made at once).
    pub chunks_per_frame: u32,
    /// The most milliseconds the generator may take per frame for
    /// chunks outside the view.
    pub generate_budget_ms: f32,
    /// Given to the generator with each chunk: the same seed, the same
    /// world.
    pub seed: i64,
    /// When the view's centre is farther than this from the map's
    /// parent origin (pixels), the origin moves by whole chunks and the
    /// map's siblings with it (ADR-120). `0` never moves it.
    pub rebase_distance: f32,
    tile_set: Option<Arc<TileSet>>,
    texture_handle: Option<Handle<Texture>>,
    normal: NormalSlot,
    generator: Option<Arc<dyn ChunkGenerator>>,
    chunks: HashMap<ChunkKey, Chunk>,
    /// Per chunk, by cell index in the chunk: what differs from the
    /// generator. Kept for dropped chunks too.
    edits: BTreeMap<ChunkKey, BTreeMap<u32, char>>,
    origin: (i64, i64),
    revision: u64,
    layout: u64,
    row_revs: HashMap<i64, u64>,
    pending: Vec<Pending>,
    stats: ChunkStats,
}

impl std::fmt::Debug for ChunkedTileMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkedTileMap")
            .field("name", &self.name)
            .field("chunk_size", &self.chunk_size)
            .field("loaded", &self.chunks.len())
            .field("edited", &self.edits.len())
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl Default for ChunkedTileMap {
    fn default() -> Self {
        Self {
            name: "ChunkedTileMap".into(),
            transform: Transform2D::IDENTITY,
            cell_size: Vec2::splat(16.0),
            z: 0.0,
            visible: true,
            modulate: Color::WHITE,
            collision_layer: 0,
            casts_shadow: true,
            tile_set_path: String::new(),
            normal_map: String::new(),
            chunk_size: 32,
            chunk_rows: 0,
            load_radius: 1,
            unload_radius: 2,
            chunks_per_frame: 2,
            generate_budget_ms: 2.0,
            seed: 0,
            rebase_distance: 16384.0,
            tile_set: None,
            texture_handle: None,
            normal: NormalSlot::default(),
            generator: None,
            chunks: HashMap::new(),
            edits: BTreeMap::new(),
            origin: (0, 0),
            revision: 0,
            layout: 0,
            row_revs: HashMap::new(),
            pending: Vec::new(),
            stats: ChunkStats::default(),
        }
    }
}

impl ChunkedTileMap {
    /// A map of `cell_size` cells in `chunk_size`-cell chunks.
    pub fn new(cell_size: Vec2, chunk_size: u32) -> Self {
        Self {
            cell_size,
            chunk_size: chunk_size.max(4),
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_tile_set(mut self, set: Arc<TileSet>) -> Self {
        self.set_tile_set(set);
        self
    }

    /// Builder: fill new chunks with `generator`.
    pub fn with_generator(mut self, generator: impl ChunkGenerator + 'static) -> Self {
        self.generator = Some(Arc::new(generator));
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    pub fn set_tile_set(&mut self, set: Arc<TileSet>) {
        self.tile_set = Some(set);
        self.changed_layout();
    }

    pub fn tile_set(&self) -> Option<&TileSet> {
        self.tile_set.as_deref()
    }

    /// Fill new chunks with `generator` (a procedural node sets its own
    /// here). Chunks already made stay as they are; call
    /// [`Self::regenerate`] to make them again.
    pub fn set_generator(&mut self, generator: Arc<dyn ChunkGenerator>) {
        self.generator = Some(generator);
    }

    /// Fill new chunks with `chunk_needed` instead.
    pub fn clear_generator(&mut self) {
        self.generator = None;
    }

    pub fn has_generator(&self) -> bool {
        self.generator.is_some()
    }

    pub fn chunk_size(&self) -> u32 {
        self.chunk_size
    }

    /// Change the chunk size (at least 4). Edits are kept, filed under
    /// the new chunks; chunks are made again.
    pub fn set_chunk_size(&mut self, size: u32) {
        let size = size.max(4);
        if size == self.chunk_size {
            return;
        }
        let cells: Vec<((i64, i64), char)> = self.edit_cells();
        self.chunk_size = size;
        self.edits.clear();
        for ((x, y), s) in cells {
            let (key, i) = self.locate(x, y);
            self.edits.entry(key).or_default().insert(i, s);
        }
        self.regenerate();
    }

    /// Drop every chunk: they are made again, with their edits, around
    /// the next view.
    pub fn regenerate(&mut self) {
        let keys: Vec<ChunkKey> = self.chunks.keys().copied().collect();
        for key in keys {
            self.chunks.remove(&key);
            self.pending.push(Pending::Dropped(key));
        }
        self.row_revs.clear();
        self.changed_layout();
    }

    /// The origin cell: the cell at the map's own `(0, 0)`.
    pub fn origin(&self) -> (i64, i64) {
        self.origin
    }

    /// How the streaming went.
    pub fn stats(&self) -> ChunkStats {
        ChunkStats {
            loaded: self.chunks.len(),
            ..self.stats
        }
    }

    /// The chunks held now, sorted.
    pub fn loaded_chunks(&self) -> Vec<ChunkKey> {
        let mut keys: Vec<ChunkKey> = self.chunks.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    pub fn is_chunk_loaded(&self, key: ChunkKey) -> bool {
        self.chunks.contains_key(&key)
    }

    /// Whether `key` was asked for with `chunk_needed` and is not
    /// finished yet.
    pub fn is_chunk_generating(&self, key: ChunkKey) -> bool {
        self.chunks.get(&key).is_some_and(|c| c.generating)
    }

    /// The chunks with edits, sorted.
    pub fn edited_chunks(&self) -> Vec<ChunkKey> {
        self.edits.keys().copied().collect()
    }

    /// The chunk holding cell `(x, y)`.
    pub fn chunk_of(&self, x: i64, y: i64) -> ChunkKey {
        self.locate(x, y).0
    }

    /// The cells of chunk `key`.
    pub fn chunk_rect(&self, key: ChunkKey) -> CellRect {
        let n = i64::from(self.chunk_size);
        CellRect {
            x: i64::from(key.0) * n,
            y: i64::from(key.1) * n,
            w: n,
            h: n,
        }
    }

    /// The request a generator gets for `key`.
    pub fn request(&self, key: ChunkKey) -> ChunkRequest {
        ChunkRequest {
            chunk: key,
            rect: self.chunk_rect(key),
            seed: self.seed,
        }
    }

    fn locate(&self, x: i64, y: i64) -> (ChunkKey, u32) {
        let n = i64::from(self.chunk_size);
        let key = (clamp_i32(x.div_euclid(n)), clamp_i32(y.div_euclid(n)));
        let i = y.rem_euclid(n) * n + x.rem_euclid(n);
        (key, i as u32)
    }

    fn cell_of(&self, key: ChunkKey, i: u32) -> (i64, i64) {
        let n = i64::from(self.chunk_size);
        (
            i64::from(key.0) * n + i64::from(i) % n,
            i64::from(key.1) * n + i64::from(i) / n,
        )
    }

    // --- Cells ---

    /// The symbol at `(x, y)`: from its chunk when held, else from the
    /// edits (a dropped chunk's cells are not known until it is made
    /// again). `None` when empty or unknown.
    pub fn get_cell(&self, x: i64, y: i64) -> Option<char> {
        let (key, i) = self.locate(x, y);
        let s = match self.chunks.get(&key) {
            Some(c) => c.cells[i as usize],
            None => *self.edits.get(&key)?.get(&i)?,
        };
        (s != EMPTY).then_some(s)
    }

    /// Put `symbol` at `(x, y)` as a game edit (`None` empties it), with
    /// autotile terrain around it fixed. On a chunk not held it is kept
    /// as an edit, used when the chunk is made. While its chunk is being
    /// made (`chunk_needed`), it is part of what was made instead, and
    /// autotiles are picked when the chunk is finished. Returns every
    /// cell that changed.
    pub fn place(&mut self, x: i64, y: i64, symbol: Option<char>) -> Vec<(i64, i64)> {
        let symbol = symbol.unwrap_or(EMPTY);
        if symbol.is_control() {
            return Vec::new();
        }
        let (key, _) = self.locate(x, y);
        if self.chunks.get(&key).is_some_and(|c| c.generating) {
            return if self.write(x, y, symbol, Write::Made) {
                vec![(x, y)]
            } else {
                Vec::new()
            };
        }
        let rule = self.autotile();
        tile_grid::place(self, rule.as_ref(), x, y, symbol)
    }

    /// Empty `(x, y)`, as [`Self::place`] with `None`.
    pub fn erase_cell(&mut self, x: i64, y: i64) -> Vec<(i64, i64)> {
        self.place(x, y, None)
    }

    /// Put `symbol` in every cell of the `w × h` rectangle from `(x, y)`,
    /// as [`Self::place`] does for one. Returns how many cells changed.
    pub fn fill_rect(&mut self, x: i64, y: i64, w: i64, h: i64, symbol: Option<char>) -> usize {
        let symbol = symbol.unwrap_or(EMPTY);
        if symbol.is_control() || w <= 0 || h <= 0 {
            return 0;
        }
        // Writing into chunks being made: no autotile until they finish.
        let making = {
            let (a, _) = self.locate(x, y);
            let (b, _) = self.locate(x + w - 1, y + h - 1);
            (a.0..=b.0).all(|cx| {
                (a.1..=b.1).all(|cy| self.chunks.get(&(cx, cy)).is_some_and(|c| c.generating))
            })
        };
        if making {
            let mut n = 0;
            for cy in y..y + h {
                for cx in x..x + w {
                    n += self.write(cx, cy, symbol, Write::Made) as usize;
                }
            }
            return n;
        }
        let rule = self.autotile();
        tile_grid::fill(self, rule.as_ref(), (x, y), (w, h), symbol)
    }

    /// The known used cells of the `w × h` rectangle from `(x, y)`, row
    /// by row: `(x, y, symbol)`. At most a million cells are looked at.
    pub fn cells_in_rect(&self, x: i64, y: i64, w: i64, h: i64) -> Vec<(i64, i64, char)> {
        let mut out = Vec::new();
        if w <= 0 || h <= 0 || w.saturating_mul(h) > 1_000_000 {
            return out;
        }
        for cy in y..y + h {
            for cx in x..x + w {
                if let Some(s) = self.get_cell(cx, cy) {
                    out.push((cx, cy, s));
                }
            }
        }
        out
    }

    /// The tile drawn at `(x, y)`.
    pub fn tile_at(&self, x: i64, y: i64) -> Option<&Tile> {
        self.tile_set()?.tile(self.get_cell(x, y)?)
    }

    fn autotile(&self) -> Option<Autotile> {
        self.tile_set().and_then(|s| s.autotile.clone())
    }

    /// Write one cell. `true` if it changed.
    fn write(&mut self, x: i64, y: i64, symbol: char, how: Write) -> bool {
        let (key, i) = self.locate(x, y);
        let Some(chunk) = self.chunks.get_mut(&key) else {
            if how == Write::Made {
                return false;
            }
            let edits = self.edits.entry(key).or_default();
            let was = edits.insert(i, symbol);
            return was != Some(symbol);
        };
        let at = i as usize;
        if chunk.cells[at] == symbol {
            return false;
        }
        chunk.cells[at] = symbol;
        if !chunk.generating {
            let edited = self.edits.get(&key).is_some_and(|e| e.contains_key(&i));
            if how == Write::Made && !edited {
                chunk.generated[at] = symbol;
            } else if chunk.generated[at] == symbol {
                if let Some(e) = self.edits.get_mut(&key) {
                    e.remove(&i);
                    if e.is_empty() {
                        self.edits.remove(&key);
                    }
                }
            } else {
                self.edits.entry(key).or_default().insert(i, symbol);
            }
        }
        self.bump_row(y);
        true
    }

    fn bump_row(&mut self, y: i64) {
        self.revision += 1;
        self.row_revs.insert(y, self.revision);
    }

    fn bump_band(&mut self, chunk_row: i32) {
        self.revision += 1;
        let n = i64::from(self.chunk_size);
        for y in i64::from(chunk_row) * n..(i64::from(chunk_row) + 1) * n {
            self.row_revs.insert(y, self.revision);
        }
    }

    fn changed_layout(&mut self) {
        self.revision += 1;
        self.layout = self.revision;
    }

    // --- Edits (saved) ---

    /// Every edited cell, by map cell.
    fn edit_cells(&self) -> Vec<((i64, i64), char)> {
        self.edits
            .iter()
            .flat_map(|(key, cells)| cells.iter().map(|(i, s)| (self.cell_of(*key, *i), *s)))
            .collect()
    }

    /// The edits as saved (`edits`): per chunk `"x,y"`, a list of runs
    /// `"col,row,count=symbol"` along a row of the chunk (`count` left
    /// out when 1, nothing after `=` for an emptied cell).
    pub fn edits_variant(&self) -> Variant {
        let n = self.chunk_size;
        let mut map = BTreeMap::new();
        for (key, cells) in &self.edits {
            let mut runs: Vec<Variant> = Vec::new();
            let mut iter = cells.iter().peekable();
            while let Some((&i, &s)) = iter.next() {
                let mut count = 1;
                while let Some(&(&j, &t)) = iter.peek() {
                    if j == i + count && t == s && (i % n) + count < n {
                        count += 1;
                        iter.next();
                    } else {
                        break;
                    }
                }
                let sym = if s == EMPTY {
                    String::new()
                } else {
                    s.to_string()
                };
                let (col, row) = (i % n, i / n);
                runs.push(Variant::String(if count == 1 {
                    format!("{col},{row}={sym}")
                } else {
                    format!("{col},{row},{count}={sym}")
                }));
            }
            map.insert(format!("{},{}", key.0, key.1), Variant::Array(runs));
        }
        Variant::Map(map)
    }

    /// Take edits as saved (see [`Self::edits_variant`]). Chunks held
    /// are made again with them. `false` if it is not that shape.
    pub fn set_edits_variant(&mut self, value: &Variant) -> bool {
        let Variant::Map(map) = value else {
            return false;
        };
        let n = self.chunk_size;
        let mut edits: BTreeMap<ChunkKey, BTreeMap<u32, char>> = BTreeMap::new();
        for (key, runs) in map {
            let Some(key) = parse_pair(key).and_then(|(x, y)| Some((to_i32(x)?, to_i32(y)?)))
            else {
                return false;
            };
            let Variant::Array(runs) = runs else {
                return false;
            };
            for run in runs {
                let Variant::String(run) = run else {
                    return false;
                };
                let Some((place, sym)) = run.split_once('=') else {
                    return false;
                };
                let s = match (sym.chars().next(), sym.chars().count()) {
                    (None, _) => EMPTY,
                    (Some(c), 1) if !c.is_control() => c,
                    _ => return false,
                };
                let parts: Vec<&str> = place.split(',').collect();
                let num = |t: &str| t.trim().parse::<u32>().ok();
                let (col, row, count) = match parts.as_slice() {
                    [c, r] => (num(c), num(r), Some(1)),
                    [c, r, k] => (num(c), num(r), num(k)),
                    _ => return false,
                };
                let (Some(col), Some(row), Some(count)) = (col, row, count) else {
                    return false;
                };
                if row >= n || col.saturating_add(count) > n {
                    return false;
                }
                let cells = edits.entry(key).or_default();
                for k in 0..count {
                    cells.insert(row * n + col + k, s);
                }
            }
        }
        self.edits = edits;
        self.regenerate();
        true
    }

    // --- Streaming ---

    /// The chunks covering `view` (the map's own space, pixels) and
    /// `radius` more around it, clipped to `chunk_rows`.
    fn chunks_around(&self, view: Rect, radius: u32) -> Option<(ChunkKey, ChunkKey)> {
        let cs = self.cell_size;
        if cs.x <= 0.0 || cs.y <= 0.0 || !view.x.is_finite() || !view.y.is_finite() {
            return None;
        }
        let n = i64::from(self.chunk_size);
        let chunk = |p: f32, size: f32, origin: i64| -> i64 {
            ((p / size).floor() as f64).clamp(-1e15, 1e15) as i64 + origin
        };
        let r = i64::from(radius);
        let x0 = chunk(view.x, cs.x, self.origin.0).div_euclid(n) - r;
        let x1 = chunk(view.x + view.w, cs.x, self.origin.0).div_euclid(n) + r;
        let mut y0 = chunk(view.y, cs.y, self.origin.1).div_euclid(n) - r;
        let mut y1 = chunk(view.y + view.h, cs.y, self.origin.1).div_euclid(n) + r;
        if self.chunk_rows > 0 {
            y0 = y0.max(0);
            y1 = y1.min(i64::from(self.chunk_rows) - 1);
            if y0 > y1 {
                return None;
            }
        }
        // A view zoomed far out: only the middle.
        let cap = |a: i64, b: i64| {
            let max = i64::from(MAX_CHUNKS_ACROSS);
            if b - a < max {
                (a, b)
            } else {
                let mid = (a + b) / 2;
                (mid - max / 2, mid - max / 2 + max - 1)
            }
        };
        let (x0, x1) = cap(x0, x1);
        let (y0, y1) = cap(y0, y1);
        Some((
            (clamp_i32(x0), clamp_i32(y0)),
            (clamp_i32(x1), clamp_i32(y1)),
        ))
    }

    /// Make and drop chunks for `view`, a rectangle in the map's own
    /// space (pixels): what `process` does each frame with the camera's
    /// view. Chunks the view touches are made now; the margin ones
    /// within `chunks_per_frame` and `generate_budget_ms`, nearest
    /// first. Without a generator, chunks are asked for with
    /// `chunk_needed` (sent by `process`). Returns how many were made or
    /// asked for.
    pub fn update_view(&mut self, view: Rect) -> usize {
        self.stream(view, true)
    }

    /// [`Self::update_view`] for a tool's view of the scene (the
    /// editor), which runs no scripts: without a generator, new chunks
    /// are empty, with their edits; nothing is asked for or announced.
    pub fn preview_view(&mut self, view: Rect) -> usize {
        let made = self.stream(view, false);
        self.pending.clear();
        made
    }

    fn stream(&mut self, view: Rect, ask: bool) -> usize {
        let load = self.chunks_around(view, self.load_radius);
        let keep = self.chunks_around(view, self.unload_radius.max(self.load_radius));
        // Both are cut to the same width in a wide view, around middles of
        // their own: what is to be made now is kept too.
        let within = |k, range: Option<_>| range.is_some_and(|(a, b)| in_range(k, a, b));
        let dropped: Vec<ChunkKey> = self
            .chunks
            .keys()
            .filter(|k| !within(**k, keep) && !within(**k, load))
            .copied()
            .collect();
        for key in dropped {
            self.drop_chunk(key);
        }
        let Some((a, b)) = load else {
            self.stats.made_last = 0;
            self.stats.generate_ms_last = 0.0;
            return 0;
        };
        let seen = self.chunks_around(view, 0);
        let n = self.chunk_size as f32;
        let center = Vec2::new(
            ((view.x + view.w / 2.0) / self.cell_size.x + self.origin.0 as f32) / n,
            ((view.y + view.h / 2.0) / self.cell_size.y + self.origin.1 as f32) / n,
        );
        let mut missing: Vec<(bool, f32, ChunkKey)> = Vec::new();
        for cy in a.1..=b.1 {
            for cx in a.0..=b.0 {
                if self.chunks.contains_key(&(cx, cy)) {
                    continue;
                }
                let urgent = seen.is_some_and(|(p, q)| in_range((cx, cy), p, q));
                let d = Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5).distance_squared(center);
                missing.push((!urgent, d, (cx, cy)));
            }
        }
        missing.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.total_cmp(&q.1)));
        let start = ember_core::perf::now();
        let mut made = 0;
        let mut margin = 0u32;
        let mut ms = 0.0;
        for (later, _, key) in missing {
            if later {
                let over_time = margin > 0 && ms > f64::from(self.generate_budget_ms);
                if margin >= self.chunks_per_frame.max(1) || over_time {
                    break;
                }
                margin += 1;
            }
            self.make_chunk(key, ask);
            made += 1;
            if let (Some(t0), Some(t1)) = (start, ember_core::perf::now()) {
                ms = (t1 - t0) * 1000.0;
            }
        }
        self.stats.made_last = made;
        self.stats.made_total += made;
        self.stats.generate_ms_last = ms;
        self.stats.generate_ms_max = self.stats.generate_ms_max.max(ms);
        made
    }

    /// Make chunk `key` now: with the generator, finished at once;
    /// without, empty and asked for.
    fn make_chunk(&mut self, key: ChunkKey, ask: bool) {
        let request = self.request(key);
        let size = (request.rect.w * request.rect.h) as usize;
        let mut cells = vec![EMPTY; size];
        let generating = match &self.generator {
            Some(generator) => {
                generator.generate(&request, &mut ChunkBuffer::new(request.rect, &mut cells));
                false
            }
            None if ask => {
                self.pending.push(Pending::Needed(request));
                true
            }
            None => false,
        };
        self.chunks.insert(
            key,
            Chunk {
                generated: Vec::new(),
                cells,
                generating: true,
            },
        );
        self.bump_band(key.1);
        if !generating {
            self.finish(key);
        }
    }

    /// Finish chunk `key` if it was asked for and its handlers ran.
    pub fn finish_chunk(&mut self, key: ChunkKey) {
        if self.chunks.get(&key).is_some_and(|c| c.generating) {
            self.finish(key);
        }
    }

    /// Finish chunks asked for with `chunk_needed` (their handlers ran).
    pub fn finish_generating(&mut self) {
        let mut keys: Vec<ChunkKey> = self
            .chunks
            .iter()
            .filter(|(_, c)| c.generating)
            .map(|(k, _)| *k)
            .collect();
        keys.sort_unstable();
        for key in keys {
            self.finish(key);
        }
    }

    /// What was made is final: keep a copy to tell edits by, lay the
    /// edits over it, then pick autotiles in it and on its border.
    fn finish(&mut self, key: ChunkKey) {
        let Some(chunk) = self.chunks.get_mut(&key) else {
            return;
        };
        chunk.generating = false;
        chunk.generated = chunk.cells.clone();
        if let Some(edits) = self.edits.get(&key) {
            for (&i, &s) in edits {
                chunk.cells[i as usize] = s;
            }
        }
        if let Some(rule) = self.autotile() {
            let r = self.chunk_rect(key);
            let mut made = Made(self);
            for y in r.y - 1..=r.y + r.h {
                for x in r.x - 1..=r.x + r.w {
                    tile_grid::repick(&mut made, &rule, x, y);
                }
            }
        }
        // Edits that came out as what was made are not edits.
        if let (Some(chunk), Some(edits)) = (self.chunks.get(&key), self.edits.get_mut(&key)) {
            edits.retain(|i, s| chunk.generated[*i as usize] != *s);
            if edits.is_empty() {
                self.edits.remove(&key);
            }
        }
        self.bump_band(key.1);
    }

    fn drop_chunk(&mut self, key: ChunkKey) {
        if self.chunks.remove(&key).is_none() {
            return;
        }
        self.stats.dropped_total += 1;
        self.pending.push(Pending::Dropped(key));
        if self.chunks.keys().any(|k| k.1 == key.1) {
            self.bump_band(key.1);
        } else {
            // No chunk left in the band: its rows go.
            let n = i64::from(self.chunk_size);
            for y in i64::from(key.1) * n..(i64::from(key.1) + 1) * n {
                self.row_revs.remove(&y);
            }
            self.revision += 1;
        }
    }

    // --- Cell <-> world ---

    /// The map's own-space position of cell `(x, y)`'s top-left corner.
    pub fn cell_to_local(&self, x: i64, y: i64) -> Vec2 {
        Vec2::new(
            (x - self.origin.0) as f32 * self.cell_size.x,
            (y - self.origin.1) as f32 * self.cell_size.y,
        )
    }

    /// The parent-space position of cell `(x, y)`'s top-left corner.
    pub fn cell_to_world(&self, x: i64, y: i64) -> Vec2 {
        self.transform.apply(self.cell_to_local(x, y))
    }

    /// The parent-space position of cell `(x, y)`'s centre.
    pub fn cell_center(&self, x: i64, y: i64) -> Vec2 {
        self.transform
            .apply(self.cell_to_local(x, y) + self.cell_size / 2.0)
    }

    /// The cell under `local`, a point in the map's own space (`None`
    /// with a non-positive `cell_size`).
    pub fn local_to_cell(&self, local: Vec2) -> Option<(i64, i64)> {
        if self.cell_size.x <= 0.0 || self.cell_size.y <= 0.0 || !local.is_finite() {
            return None;
        }
        let p = (local / self.cell_size).floor();
        Some((
            (p.x as f64).clamp(-1e15, 1e15) as i64 + self.origin.0,
            (p.y as f64).clamp(-1e15, 1e15) as i64 + self.origin.1,
        ))
    }

    /// The cell under the parent-space point `world`. A point on a
    /// shared edge belongs to the cell right of / below it.
    pub fn world_to_cell(&self, world: Vec2) -> Option<(i64, i64)> {
        let local = self.transform.to_affine().inverse().transform_point2(world);
        self.local_to_cell(local)
    }

    // --- Moving the origin (ADR-120) ---

    /// Move the origin by `cells` and everything beside the map (its
    /// siblings) the other way, so nothing moves on screen: positions
    /// near the camera become small again. Every node hears
    /// `Node::origin_shifted`, the world view moves with it, and
    /// `origin_shifted` is emitted. `me` is the map's id in `tree`.
    /// Returns how far the siblings moved (parent-space pixels).
    pub fn shift_origin(&mut self, tree: &mut NodeTree, me: NodeId, cells: (i64, i64)) -> Vec2 {
        if cells == (0, 0) {
            return Vec2::ZERO;
        }
        let local = Vec2::new(
            cells.0 as f32 * self.cell_size.x,
            cells.1 as f32 * self.cell_size.y,
        );
        let moved = -(self.transform.to_affine().matrix2 * local);
        self.origin = (self.origin.0 + cells.0, self.origin.1 + cells.1);
        self.changed_layout();
        let parent = tree.parent(me);
        let world = parent
            .map_or(Affine2::IDENTITY, |p| tree.global_transform(p))
            .matrix2
            * moved;
        if let Some(parent) = parent {
            for sibling in tree.children(parent).to_vec() {
                if sibling == me {
                    continue;
                }
                if let Some(t) = tree.get_mut(sibling).and_then(|n| n.transform_mut()) {
                    t.position += moved;
                }
            }
        }
        let all: Vec<NodeId> = tree
            .root()
            .map(|r| std::iter::once(r).chain(tree.descendants(r)).collect())
            .unwrap_or_default();
        for id in all {
            if let Some(node) = tree.get_mut(id) {
                node.origin_shifted(world);
            }
        }
        if let Some(mut view) = tree.view() {
            view.center += world;
            tree.set_view(Some(view));
        }
        moved
    }

    /// The whole chunks to move the origin by for a view centred on
    /// `center` (parent space), or `None` while it is near enough.
    fn rebase_for(&self, center: Vec2) -> Option<(i64, i64)> {
        let d = self.rebase_distance;
        if d <= 0.0 || !center.is_finite() {
            return None;
        }
        let (far_x, far_y) = (center.x.abs() > d, center.y.abs() > d);
        if !far_x && !far_y {
            return None;
        }
        let local = self
            .transform
            .to_affine()
            .inverse()
            .transform_point2(center);
        let n = f64::from(self.chunk_size);
        let whole = |far: bool, v: f32, size: f32| {
            if far && size > 0.0 {
                ((f64::from(v) / f64::from(size) / n).round() * n) as i64
            } else {
                0
            }
        };
        let cells = (
            whole(far_x, local.x, self.cell_size.x),
            whole(far_y, local.y, self.cell_size.y),
        );
        (cells != (0, 0)).then_some(cells)
    }

    /// The atlas was reloaded: take the new texture (as `TileMap` does).
    pub fn follow_texture_reload(&mut self, render: &mut dyn ember_servers::RenderingServer) {
        if let (Some(handle), Some(set)) = (&self.texture_handle, &self.tile_set)
            && let Some(old) = set.texture_id
            && let Some((id, _)) = crate::library::reloaded_texture(render, handle, old, set.filter)
        {
            Arc::make_mut(self.tile_set.as_mut().expect("checked above")).texture_id = Some(id);
        }
        if let Some(filter) = self.tile_set.as_ref().map(|s| s.filter) {
            self.normal.keep_sharp(render, filter);
        }
    }

    /// The local-space rectangle the loaded chunks cover.
    fn loaded_bounds(&self) -> Option<Rect> {
        let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for key in self.chunks.keys() {
            let r = self.chunk_rect(*key);
            let a = self.cell_to_local(r.x, r.y);
            let b = self.cell_to_local(r.x + r.w, r.y + r.h);
            lo = lo.min(a);
            hi = hi.max(b);
        }
        lo.is_finite()
            .then(|| Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y))
    }
}

/// Writes that are part of making a chunk.
struct Made<'a>(&'a mut ChunkedTileMap);

impl Grid for Made<'_> {
    fn get(&self, x: i64, y: i64) -> Option<char> {
        let (key, _) = self.0.locate(x, y);
        self.0.chunks.get(&key)?;
        self.0.get_cell(x, y)
    }

    fn put(&mut self, x: i64, y: i64, symbol: char) -> bool {
        self.0.write(x, y, symbol, Write::Made)
    }
}

impl Grid for ChunkedTileMap {
    fn get(&self, x: i64, y: i64) -> Option<char> {
        self.get_cell(x, y)
    }

    fn put(&mut self, x: i64, y: i64, symbol: char) -> bool {
        self.write(x, y, symbol, Write::Edit)
    }
}

fn in_range(k: ChunkKey, a: ChunkKey, b: ChunkKey) -> bool {
    k.0 >= a.0 && k.0 <= b.0 && k.1 >= a.1 && k.1 <= b.1
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn to_i32(v: i64) -> Option<i32> {
    i32::try_from(v).ok()
}

fn parse_pair(s: &str) -> Option<(i64, i64)> {
    let (a, b) = s.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

impl crate::tile_collision::TileCollider for ChunkedTileMap {
    fn collision_layer(&self) -> u32 {
        self.collision_layer
    }

    fn collision_cell_size(&self) -> Vec2 {
        self.cell_size
    }

    fn collision_revision(&self) -> u64 {
        self.revision
    }

    fn collision_layout(&self) -> u64 {
        self.layout
    }

    fn collision_rows(&self, f: &mut dyn FnMut(i64, u64)) {
        for (row, rev) in &self.row_revs {
            f(*row, *rev);
        }
    }

    /// One row across every chunk held in its band, runs merged over
    /// chunk borders so a body slides on without catching.
    fn collision_row_runs(&self, row: i64, out: &mut Vec<Rect>) {
        self.row_runs_of(row, false, out);
    }

    fn collision_row_one_way(&self, row: i64, out: &mut Vec<Rect>) {
        self.row_runs_of(row, true, out);
    }
}

impl ChunkedTileMap {
    /// The runs of `row`'s colliding tiles that are `one_way` or not,
    /// joined over chunk borders.
    fn row_runs_of(&self, row: i64, one_way: bool, out: &mut Vec<Rect>) {
        let Some(set) = self.tile_set() else { return };
        // The symbols that count, found once for the row: a lookup walks
        // the set, and most sets have no one-way tile at all. The first
        // tile of a symbol is the one drawn, so the one that counts.
        let mut tiles: Vec<(char, bool)> = set
            .tiles
            .iter()
            .map(|t| (t.symbol, t.collides && t.one_way == one_way))
            .collect();
        tiles.sort_by_key(|t| t.0);
        tiles.dedup_by_key(|t| t.0);
        tiles.retain(|t| t.1 && t.0 != EMPTY);
        if tiles.is_empty() {
            return;
        }
        let counts = |c: char| tiles.binary_search_by_key(&c, |t| t.0).is_ok();
        let n = i64::from(self.chunk_size);
        let band = clamp_i32(row.div_euclid(n));
        let start = (row.rem_euclid(n) * n) as usize;
        let mut held: Vec<(i32, &[char])> = self
            .chunks
            .iter()
            .filter(|(k, _)| k.1 == band)
            .map(|(k, c)| (k.0, &c.cells[start..start + n as usize]))
            .collect();
        held.sort_unstable_by_key(|(cx, _)| *cx);
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for (cx, cells) in held {
            let x0 = i64::from(cx) * n;
            let collides = |x: i64| counts(cells[(x - x0) as usize]);
            for (from, to) in tile_grid::runs_in_row(x0, x0 + n, collides) {
                match runs.last_mut() {
                    Some(last) if last.1 == from => last.1 = to,
                    _ => runs.push((from, to)),
                }
            }
        }
        for (from, to) in runs {
            let p = self.cell_to_local(from, row);
            out.push(Rect::new(
                p.x,
                p.y,
                (to - from) as f32 * self.cell_size.x,
                self.cell_size.y,
            ));
        }
    }
}

impl Object for ChunkedTileMap {
    fn class_name() -> &'static str {
        "ChunkedTileMap"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

const PROPERTIES: &[&str] = &[
    "position",
    "rotation",
    "scale",
    "cell_size",
    "tile_set",
    "normal_map",
    "modulate",
    "collision_layer",
    "casts_shadow",
    "chunk_size",
    "chunk_rows",
    "load_radius",
    "unload_radius",
    "chunks_per_frame",
    "generate_budget_ms",
    "seed",
    "rebase_distance",
    "edits",
    "visible",
    "z",
];

impl NodeName for ChunkedTileMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }

    fn property_list(&self) -> &'static [&'static str] {
        PROPERTIES
    }

    fn get_property(&self, key: &str) -> Option<Variant> {
        Some(match key {
            "position" => Variant::Vec2(self.transform.position),
            "rotation" => self.transform.rotation.to_variant(),
            "scale" => Variant::Vec2(self.transform.scale),
            "cell_size" => Variant::Vec2(self.cell_size),
            "tile_set" => Variant::String(self.tile_set_path.clone()),
            "normal_map" => Variant::String(self.normal_map.clone()),
            "modulate" => Variant::Color(self.modulate),
            "collision_layer" => self.collision_layer.to_variant(),
            "casts_shadow" => Variant::Bool(self.casts_shadow),
            "chunk_size" => self.chunk_size.to_variant(),
            "chunk_rows" => self.chunk_rows.to_variant(),
            "load_radius" => self.load_radius.to_variant(),
            "unload_radius" => self.unload_radius.to_variant(),
            "chunks_per_frame" => self.chunks_per_frame.to_variant(),
            "generate_budget_ms" => self.generate_budget_ms.to_variant(),
            "seed" => Variant::Int(self.seed),
            "rebase_distance" => self.rebase_distance.to_variant(),
            "edits" => self.edits_variant(),
            "visible" => Variant::Bool(self.visible),
            "z" => Variant::Float(f64::from(self.z)),
            _ => return None,
        })
    }

    fn set_property(&mut self, key: &str, value: &Variant) -> bool {
        fn int<T: VariantValue>(v: &Variant, slot: &mut T) -> bool {
            match T::from_variant(v) {
                Some(x) => {
                    *slot = x;
                    true
                }
                None => false,
            }
        }
        match (key, value) {
            ("position", Variant::Vec2(v)) => self.transform.position = *v,
            ("rotation", v) if v.as_f64().is_some() => {
                self.transform.rotation = v.as_f64().unwrap_or_default() as f32
            }
            ("scale", Variant::Vec2(v)) => self.transform.scale = *v,
            ("cell_size", Variant::Vec2(v)) => {
                self.cell_size = *v;
                self.changed_layout();
            }
            ("tile_set", Variant::String(s)) => self.tile_set_path = s.clone(),
            ("normal_map", Variant::String(s)) => self.normal_map = s.clone(),
            ("modulate", Variant::Color(c)) => self.modulate = *c,
            ("collision_layer", v) => return int(v, &mut self.collision_layer),
            ("casts_shadow", Variant::Bool(b)) => self.casts_shadow = *b,
            ("chunk_size", v) => match u32::from_variant(v) {
                Some(n) => self.set_chunk_size(n),
                None => return false,
            },
            ("chunk_rows", v) => return int(v, &mut self.chunk_rows),
            ("load_radius", v) => return int(v, &mut self.load_radius),
            ("unload_radius", v) => return int(v, &mut self.unload_radius),
            ("chunks_per_frame", v) => return int(v, &mut self.chunks_per_frame),
            ("generate_budget_ms", v) => return int(v, &mut self.generate_budget_ms),
            ("seed", v) => match i64::from_variant(v) {
                Some(seed) => {
                    if seed != self.seed {
                        self.seed = seed;
                        self.regenerate();
                    }
                }
                None => return false,
            },
            ("rebase_distance", v) => return int(v, &mut self.rebase_distance),
            ("edits", v) => return self.set_edits_variant(v),
            ("visible", Variant::Bool(b)) => self.visible = *b,
            ("z", Variant::Float(f)) => self.z = *f as f32,
            ("z", Variant::Int(i)) => self.z = *i as f32,
            _ => return false,
        }
        true
    }

    fn property_hint(&self, _key: &str) -> PropertyHint {
        PropertyHint::None
    }

    fn property_doc(&self, key: &str) -> &'static str {
        match key {
            "position" => "Where the map's origin cell is, in pixels from its parent's origin.",
            "cell_size" => "The width and height of one cell, in pixels.",
            "tile_set" => {
                "The tile set file (.etileset): its symbols and the picture they come from."
            }
            "normal_map" => {
                "A normal map of the tile set's picture, with the same cells. A Light2D \
                 shades the tiles with it. Empty: lit flat."
            }
            "modulate" => "Tints every tile: white keeps their colours, and its alpha fades them.",
            "collision_layer" => {
                "The layers its solid tiles are on, as bits (1, 2, 4…). 0: bodies pass through."
            }
            "chunk_size" => "How many cells wide and tall one chunk is. 32 suits most games.",
            "chunk_rows" => {
                "0: the map goes on forever up and down. Otherwise only that many rows of \
                 chunks are made, from the top row down: endless sideways only."
            }
            "load_radius" => "How many chunks around the camera's view are made ahead of time.",
            "unload_radius" => {
                "Chunks farther than this many from the view are dropped (their edits are kept)."
            }
            "chunks_per_frame" => {
                "The most chunks made in one frame ahead of the view, so no frame stutters."
            }
            "generate_budget_ms" => {
                "The most milliseconds per frame spent making chunks ahead of the view."
            }
            "seed" => "Given to the generator: the same seed makes the same world.",
            "rebase_distance" => {
                "When the camera is this many pixels from the origin, the world moves back \
                 to it, so far-away places stay precise. 0: never."
            }
            "edits" => {
                "The cells changed since the generator made them, by chunk. Saved; only \
                 chunks with changes are written."
            }
            _ => crate::common_property_doc(key),
        }
    }

    fn transform(&self) -> Option<&Transform2D> {
        Some(&self.transform)
    }

    fn transform_mut(&mut self) -> Option<&mut Transform2D> {
        Some(&mut self.transform)
    }
}

impl Node for ChunkedTileMap {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn casts_shadow(&self) -> bool {
        self.casts_shadow && self.collision_layer != 0 && self.tile_set.is_some()
    }

    /// The faces of its colliding cells in the light's reach, across
    /// chunk borders (as `TileMap`'s, ADR-101). Cells of chunks not held
    /// are open.
    fn occluders(&self, space: Affine2, light: &Light, out: &mut Outlines) {
        let Some(set) = self.tile_set() else { return };
        let det = space.matrix2.determinant();
        if !det.is_finite() || det.abs() < 1e-9 {
            return;
        }
        let Some((cols, rows)) = tile_grid::cell_span(space, light.bounds(), self.cell_size) else {
            return;
        };
        let lamp = space
            .inverse()
            .transform_point2(light.center)
            .div_euclid(self.cell_size);
        let (ox, oy) = self.origin;
        let solid = |col: i64, row: i64| {
            if (col as f32, row as f32) == (lamp.x, lamp.y) {
                return false;
            }
            let (key, _) = self.locate(col + ox, row + oy);
            self.chunks.contains_key(&key)
                && self
                    .get_cell(col + ox, row + oy)
                    .and_then(|c| set.tile(c))
                    .is_some_and(Tile::casts)
        };
        tile_grid::push_faces(space, self.cell_size, cols, rows, solid, out);
    }

    fn local_bounds(&self) -> Option<Rect> {
        Some(self.loaded_bounds().unwrap_or_else(|| {
            let n = self.chunk_size as f32;
            Rect::new(0.0, 0.0, self.cell_size.x * n, self.cell_size.y * n)
        }))
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        let filter = self
            .tile_set
            .as_ref()
            .map_or(TextureFilter::Linear, |s| s.filter);
        self.normal.sync(ctx, &self.name, &self.normal_map, filter);
        let Some(set) = &self.tile_set else { return };
        if set.texture_id.is_some() || set.texture.is_empty() {
            return;
        }
        let path = set.texture.clone();
        if let Some(handle) = crate::library::load_texture(ctx, &self.name, &path, set.filter) {
            let id = handle.get().id;
            Arc::make_mut(self.tile_set.as_mut().expect("checked above")).texture_id = Some(id);
            self.texture_handle = Some(handle);
        }
    }

    /// Finish chunks the scripts filled, move the origin when the view
    /// is far, then make and drop chunks around the view.
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.follow_texture_reload(ctx.render());
        let filter = self
            .tile_set
            .as_ref()
            .map_or(TextureFilter::Linear, |s| s.filter);
        self.normal.sync(ctx, &self.name, &self.normal_map, filter);
        let me = ctx.current_id();
        self.finish_generating();
        let parent = ctx.tree().parent_transform(me);
        let view = world_view(ctx);
        let center = Vec2::new(view.x + view.w / 2.0, view.y + view.h / 2.0);
        let det = parent.matrix2.determinant();
        if det.is_finite() && det.abs() > 1e-9 {
            let in_parent = parent.inverse().transform_point2(center);
            if let Some(cells) = self.rebase_for(in_parent) {
                let moved = self.shift_origin(ctx.tree(), me, cells);
                let origin = self.origin;
                ctx.emit_deferred(OriginShifted {
                    node: me,
                    moved,
                    origin,
                });
            }
        }
        // The view again: shifting moved it.
        let view = world_view(ctx);
        let global = parent * self.transform.to_affine();
        if global.matrix2.determinant().abs() > 1e-9 {
            let local = bounds_of(global.inverse(), view);
            self.update_view(local);
        }
        for event in std::mem::take(&mut self.pending) {
            match event {
                Pending::Needed(request) => {
                    ctx.emit_deferred(ChunkNeeded { node: me, request });
                    // Finished right after its handlers ran: what a game
                    // changes from then on is an edit.
                    ctx.tree().queue_emit(Box::new(move |ctx| {
                        if let Some(map) = ctx.tree().get_as_mut::<ChunkedTileMap>(me) {
                            map.finish_chunk(request.chunk);
                        }
                    }));
                }
                Pending::Dropped(chunk) => ctx.emit_deferred(ChunkDropped { node: me, chunk }),
            }
        }
    }

    /// The cells of the chunks held that can show, chunk by chunk.
    fn draw(&self, ctx: &mut DrawContext) {
        let Some(set) = self.tile_set() else { return };
        let render = ctx.render();
        let to_screen = render.camera().to_affine() * render.transform();
        let span = render
            .visible_area()
            .and_then(|area| tile_grid::cell_span(to_screen, area, self.cell_size));
        let (ox, oy) = self.origin;
        let mut keys: Vec<&ChunkKey> = self.chunks.keys().collect();
        keys.sort_unstable();
        for key in keys {
            let chunk = &self.chunks[key];
            let r = self.chunk_rect(*key);
            let (mut x0, mut x1, mut y0, mut y1) = (r.x, r.x + r.w, r.y, r.y + r.h);
            if let Some((cols, rows)) = &span {
                x0 = x0.max(cols.start + ox);
                x1 = x1.min(cols.end + ox);
                y0 = y0.max(rows.start + oy);
                y1 = y1.min(rows.end + oy);
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y - r.y) * r.w + (x - r.x)) as usize;
                    let symbol = chunk.cells[i];
                    if symbol == EMPTY {
                        continue;
                    }
                    let Some(tile) = set.tile(symbol) else {
                        continue;
                    };
                    let p = self.cell_to_local(x, y);
                    let dst = Rect::new(p.x, p.y, self.cell_size.x, self.cell_size.y);
                    let color = crate::library::tint(tile.color, self.modulate);
                    match (set.texture_id, tile.atlas) {
                        (Some(tex), Some((c, r))) => {
                            let src = set.region(c, r);
                            ctx.render().draw_sprite(tex, dst, Some(src), color);
                            self.normal.draw(ctx, dst, src);
                        }
                        _ => ctx.render().draw_rect(dst, color),
                    }
                }
            }
        }
    }
}

/// The world rectangle the camera shows this frame.
fn world_view(ctx: &NodeContext) -> Rect {
    let vp = ctx.viewport();
    let corners = [
        Vec2::new(vp.x, vp.y),
        Vec2::new(vp.x + vp.w, vp.y),
        Vec2::new(vp.x, vp.y + vp.h),
        Vec2::new(vp.x + vp.w, vp.y + vp.h),
    ];
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for c in corners {
        let p = ctx.to_world(c);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y)
}

/// The bounding rectangle of `rect` mapped through `to`.
fn bounds_of(to: Affine2, rect: Rect) -> Rect {
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for (x, y) in [(0.0, 0.0), (rect.w, 0.0), (0.0, rect.h), (rect.w, rect.h)] {
        let p = to.transform_point2(Vec2::new(rect.x + x, rect.y + y));
        lo = lo.min(p);
        hi = hi.max(p);
    }
    Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile_collision::TileCollider as _;
    use crate::tiles::Tile;
    use ember_core::Color;

    /// What `row_runs_of` must say, read one cell at a time.
    fn cell_by_cell(map: &ChunkedTileMap, row: i64, one_way: bool) -> Vec<Rect> {
        let set = map.tile_set().unwrap();
        let mut cells: Vec<i64> = Vec::new();
        for (cx, cy) in map.loaded_chunks() {
            let r = map.chunk_rect((cx, cy));
            if (r.y..r.y + r.h).contains(&row) {
                cells.extend((r.x..r.x + r.w).filter(|x| {
                    map.get_cell(*x, row)
                        .and_then(|c| set.tile(c))
                        .is_some_and(|t| t.collides && t.one_way == one_way)
                }));
            }
        }
        cells.sort_unstable();
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for x in cells {
            match runs.last_mut() {
                Some(last) if last.1 == x => last.1 = x + 1,
                _ => runs.push((x, x + 1)),
            }
        }
        runs.into_iter()
            .map(|(from, to)| {
                let p = map.cell_to_local(from, row);
                let size = map.cell_size;
                Rect::new(p.x, p.y, (to - from) as f32 * size.x, size.y)
            })
            .collect()
    }

    #[test]
    fn a_row_s_runs_are_what_its_cells_say() {
        let tile = |symbol: char, collides, one_way| Tile {
            collides,
            one_way,
            ..Tile::solid(symbol, "", Color::WHITE)
        };
        let mut set = TileSet::new();
        for t in [
            tile('#', true, false),
            tile('=', true, true),
            tile('~', false, false),
            // Listed twice: the first one is the tile.
            tile('d', false, false),
            tile('d', true, false),
            tile('w', true, true),
            tile('w', true, false),
        ] {
            set = set.with_tile(t);
        }
        // '?' is no tile of the set. More '#' than the rest, for runs
        // that cross a chunk's border.
        let symbols = [
            Some('#'),
            Some('#'),
            Some('#'),
            Some('#'),
            Some('='),
            Some('='),
            Some('~'),
            Some('d'),
            Some('w'),
            Some('?'),
            None,
        ];
        let mut map = ChunkedTileMap::new(Vec2::new(16.0, 8.0), 8)
            .with_tile_set(Arc::new(set))
            .with_generator(move |req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
                let r = req.rect;
                for y in r.y..r.y + r.h {
                    for x in r.x..r.x + r.w {
                        // Any fixed mix of the two numbers will do.
                        let mut h =
                            (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)) as u64;
                        h ^= h >> 13;
                        h = h.wrapping_mul(0x9E37_79B9_7F4A_7C15);
                        out.fill_rect(x, y, 1, 1, symbols[(h >> 40) as usize % symbols.len()]);
                    }
                }
            });
        map.load_radius = 1;
        map.unload_radius = 1;
        map.chunks_per_frame = 64;
        map.generate_budget_ms = f32::INFINITY;
        // Both sides of cell 0, then away, so chunks go and come.
        let (mut solid, mut one_way, mut joined) = (0, 0, 0);
        for view in [
            Rect::new(-200.0, -90.0, 300.0, 200.0),
            Rect::new(700.0, 40.0, 300.0, 200.0),
        ] {
            map.update_view(view);
            // A game's edits count as well.
            let cx = (view.x / 16.0) as i64;
            map.place(cx, 3, Some('#'));
            map.place(cx + 1, 3, Some('='));
            map.place(cx + 2, 3, None);
            let mut rows = Vec::new();
            map.collision_rows(&mut |row, _| rows.push(row));
            assert!(rows.len() >= 24, "{} rows", rows.len());
            // And two rows of no chunk.
            rows.extend([-5000, 5000]);
            for row in rows {
                for way in [false, true] {
                    let mut runs = Vec::new();
                    map.row_runs_of(row, way, &mut runs);
                    assert_eq!(runs, cell_by_cell(&map, row, way), "row {row}, {way}");
                    *(if way { &mut one_way } else { &mut solid }) += runs.len();
                    joined += runs
                        .iter()
                        .filter(|r| {
                            let from = (r.x / 16.0).round() as i64;
                            let to = from + (r.w / 16.0).round() as i64;
                            from.div_euclid(8) != (to - 1).div_euclid(8)
                        })
                        .count();
                }
            }
        }
        assert!(
            solid > 100 && one_way > 50 && joined > 10,
            "too little to compare: {solid} solid runs, {one_way} one-way, {joined} over a border"
        );
    }

    #[test]
    fn a_map_with_nothing_solid_has_no_runs() {
        let mut map = ChunkedTileMap::new(Vec2::splat(16.0), 8).with_generator(
            |req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
                let r = req.rect;
                out.fill_rect(r.x, r.y, r.w, r.h, Some('~'));
            },
        );
        let mut runs = Vec::new();
        map.update_view(Rect::new(0.0, 0.0, 100.0, 100.0));
        map.row_runs_of(0, false, &mut runs);
        assert!(runs.is_empty(), "no tile set");
        let grass = Tile {
            collides: false,
            ..Tile::solid('~', "", Color::WHITE)
        };
        let mut map = map.with_tile_set(Arc::new(TileSet::new().with_tile(grass)));
        map.update_view(Rect::new(0.0, 0.0, 100.0, 100.0));
        map.row_runs_of(0, false, &mut runs);
        map.row_runs_of(0, true, &mut runs);
        assert!(runs.is_empty(), "{runs:?}");
    }
}
