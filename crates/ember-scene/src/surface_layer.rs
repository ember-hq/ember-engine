//! `SurfaceLayer2D`: a thin layer of loose stuff (snow by default; sand,
//! mud, a film of water) lying on the top solid surface of a sibling
//! `TileMap` or `ChunkedTileMap` (v0.5 W2, ADR-127).
//!
//! The map stays made of tiles; the layer keeps, per narrow *column*
//! (`column_width` pixels, 2 by default), a depth in pixels. Depths are
//! whole *ticks* of an eighth of a pixel, so every change is exact and
//! the same on every machine. A column holds *loose* ticks and *packed*
//! ticks: digging takes from the top, snowfall adds loose, a footprint
//! packs loose into fewer packed ticks (it compresses without removing).
//!
//! The layer is made in chunks that match the map's: chunk column `cx`
//! of the layer is held while the map holds any chunk in column `cx`.
//! Each new chunk's depths come from a base (seeded noise, a Rust
//! [`SurfaceGenerator`], or a Luau `surface_needed` handler) and the
//! game's changes are kept as sparse *edits*: per column, the difference
//! from the base. Only edits are saved.
//!
//! The layer rests on the map: each tile column remembers the row it
//! rests on. When that cell is dug away the column's snow falls to the
//! next solid cell below; a cell put right on top of it lifts it; a roof
//! with air under it leaves it where it is. With `repose` on, a column
//! never stands more than `repose` pixels above its neighbours after a
//! change: the extra loose snow slides down to them.
//!
//! Bodies stand on it through the same row-by-row collision as tile maps
//! (`tile_collision.rs`): one "row" per chunk, thin boxes from the
//! surface down to the tile it rests on.

use crate::tile_collision::{RowPiece, TileCollider};
use crate::{
    ChunkedTileMap, DrawContext, Node, NodeContext, NodeId, NodeName, NodeTree, PropertyHint,
    TileMap,
};
use ember_core::math::{Rect, Transform2D};
use ember_core::procgen::{Noise, NoiseKind, NoiseParams, WorldSeed};
use ember_core::{Color, Object, Variant, VariantValue};
use ember_servers::ColorVertex;
use glam::{Affine2, Vec2};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Ticks per pixel: depths are whole eighths of a pixel.
pub const TICKS_PER_PIXEL: f32 = 8.0;
/// The deepest a layer may be, in pixels.
pub const MAX_DEPTH_LIMIT: f32 = 4096.0;
/// How many columns around a change `repose` looks at, each side.
const REPOSE_REACH: i64 = 24;
/// The most passes `repose` makes over them.
const REPOSE_PASSES: usize = 48;
/// The most columns the collision slope looks at, each side.
const SLOPE_REACH: i64 = 64;
/// The wind across, in pixels a second, at which
/// [`SurfaceLayer2D::fall_drifted`] sorts the snow fully.
pub const DRIFT_FULL_WIND: f32 = 60.0;
/// How far each side [`SurfaceLayer2D::fall_drifted`] looks to judge the
/// surface's slope, in pixels.
pub const DRIFT_REACH: f32 = 8.0;
/// Chunk columns of a plain `TileMap`, which has no chunks of its own.
pub const TILE_MAP_CHUNK: u32 = 32;

/// What a [`SurfaceGenerator`] is asked to make: the base depth of one
/// chunk's columns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceRequest {
    /// The chunk column (the map's chunk column `cx`).
    pub chunk: i32,
    /// The first column's index: column `c` covers absolute map pixels
    /// `c × column_width .. (c + 1) × column_width`.
    pub first_column: i64,
    /// How many columns.
    pub columns: usize,
    /// One column's width, in pixels.
    pub column_width: f32,
    /// The layer's seed (the scene's `WorldSeed` plus the map's seed).
    pub seed: WorldSeed,
}

impl SurfaceRequest {
    /// The middle of column `i` of the request, in absolute map pixels
    /// (an origin rebase never changes it).
    pub fn column_x(&self, i: usize) -> f64 {
        (self.first_column as f64 + i as f64 + 0.5) * f64::from(self.column_width)
    }
}

/// Makes the base depth of new chunks (pixels, one per column). It must
/// give the same depths for the same request: a dropped chunk is made
/// again, and only edits are saved.
pub trait SurfaceGenerator: Send + Sync {
    fn generate(&self, request: &SurfaceRequest, out: &mut [f32]);
}

impl<F: Fn(&SurfaceRequest, &mut [f32]) + Send + Sync> SurfaceGenerator for F {
    fn generate(&self, request: &SurfaceRequest, out: &mut [f32]) {
        self(request, out)
    }
}

/// Emitted (at the end of the pass) for a new chunk when the layer's
/// `source` is Script: set its depths now with `set_depth`. Scripts hear
/// it as `surface_needed(chunk, first_column, columns, seed)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceNeeded {
    pub node: NodeId,
    pub request: SurfaceRequest,
}

/// Emitted once a frame for each chunk whose depths changed (an edit,
/// snowfall, a re-flow): `from..to` are the changed span's world x.
/// Scripts hear it as `surface_changed(chunk, from_x, to_x)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceChanged {
    pub node: NodeId,
    pub chunk: i32,
    pub from_x: f32,
    pub to_x: f32,
}

/// Where a layer's base depth comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceSource {
    /// `base_depth` plus seeded noise of `depth_noise` pixels.
    #[default]
    Noise,
    /// A script answers `surface_needed` with `set_depth`.
    Script,
}

impl VariantValue for SurfaceSource {
    fn to_variant(&self) -> Variant {
        Variant::String(
            match self {
                Self::Noise => "Noise",
                Self::Script => "Script",
            }
            .into(),
        )
    }
    fn from_variant(v: &Variant) -> Option<Self> {
        Some(match v.as_str()? {
            "Noise" => Self::Noise,
            "Script" => Self::Script,
            _ => return None,
        })
    }
}

/// One chunk column of the map a layer lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundColumn {
    /// The chunk column `cx`.
    pub chunk: i32,
    /// The first row held in it.
    pub top: i64,
    /// The row past the last one held.
    pub bottom: i64,
    /// Every chunk held in it is finished (none is waiting for its
    /// `chunk_needed` handlers): a layer chunk is made only over a
    /// finished column.
    pub ready: bool,
}

/// What a layer reads from the map it lies on. `TileMap` and
/// `ChunkedTileMap` have it.
pub trait SurfaceGround {
    fn ground_cell_size(&self) -> Vec2;
    /// Cells per chunk side.
    fn ground_chunk_cells(&self) -> u32;
    /// The cell at the map's own `(0, 0)`.
    fn ground_origin(&self) -> (i64, i64);
    fn ground_transform(&self) -> Transform2D;
    /// Every chunk column held, sorted by `chunk`.
    fn ground_columns(&self, out: &mut Vec<GroundColumn>);
    /// Whether cell `(x, y)` holds a colliding tile.
    fn ground_solid(&self, x: i64, y: i64) -> bool;
    /// Moves with every change of a cell, and chunks made or dropped.
    fn ground_revision(&self) -> u64;
    fn ground_collision_layer(&self) -> u32;
    fn ground_seed(&self) -> i64;
}

impl SurfaceGround for ChunkedTileMap {
    fn ground_cell_size(&self) -> Vec2 {
        self.cell_size
    }
    fn ground_chunk_cells(&self) -> u32 {
        self.chunk_size()
    }
    fn ground_origin(&self) -> (i64, i64) {
        self.origin()
    }
    fn ground_transform(&self) -> Transform2D {
        self.transform
    }
    fn ground_columns(&self, out: &mut Vec<GroundColumn>) {
        let n = i64::from(self.chunk_size());
        for (cx, cy) in self.loaded_chunks() {
            let (top, bottom) = (i64::from(cy) * n, (i64::from(cy) + 1) * n);
            let ready = !self.is_chunk_generating((cx, cy));
            match out.last_mut() {
                Some(last) if last.chunk == cx => {
                    last.top = last.top.min(top);
                    last.bottom = last.bottom.max(bottom);
                    last.ready &= ready;
                }
                _ => out.push(GroundColumn {
                    chunk: cx,
                    top,
                    bottom,
                    ready,
                }),
            }
        }
    }
    fn ground_solid(&self, x: i64, y: i64) -> bool {
        self.tile_at(x, y).is_some_and(|t| t.collides)
    }
    fn ground_revision(&self) -> u64 {
        self.collision_revision()
    }
    fn ground_collision_layer(&self) -> u32 {
        self.collision_layer
    }
    fn ground_seed(&self) -> i64 {
        self.seed
    }
}

impl SurfaceGround for TileMap {
    fn ground_cell_size(&self) -> Vec2 {
        self.cell_size
    }
    fn ground_chunk_cells(&self) -> u32 {
        TILE_MAP_CHUNK
    }
    fn ground_origin(&self) -> (i64, i64) {
        (0, 0)
    }
    fn ground_transform(&self) -> Transform2D {
        self.transform
    }
    fn ground_columns(&self, out: &mut Vec<GroundColumn>) {
        let n = TILE_MAP_CHUNK as usize;
        for cx in 0..self.width().div_ceil(n) {
            out.push(GroundColumn {
                chunk: cx as i32,
                top: 0,
                bottom: self.height() as i64,
                ready: true,
            });
        }
    }
    fn ground_solid(&self, x: i64, y: i64) -> bool {
        let symbol = self.get_cell(x, y);
        symbol
            .and_then(|s| self.tile_set()?.tile(s))
            .is_some_and(|t| t.collides)
    }
    fn ground_revision(&self) -> u64 {
        self.collision_revision()
    }
    fn ground_collision_layer(&self) -> u32 {
        self.collision_layer
    }
    fn ground_seed(&self) -> i64 {
        0
    }
}

/// `node` as a map a layer can lie on.
pub fn as_ground(node: &dyn Node) -> Option<&dyn SurfaceGround> {
    let any = node.as_any();
    if let Some(m) = any.downcast_ref::<ChunkedTileMap>() {
        return Some(m);
    }
    any.downcast_ref::<TileMap>()
        .map(|m| m as &dyn SurfaceGround)
}

/// The map geometry a layer last followed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geo {
    cell: Vec2,
    /// Cells per chunk side.
    chunk_cells: u32,
    /// Columns per cell.
    per_cell: u32,
}

impl Geo {
    fn columns_per_chunk(&self) -> i64 {
        i64::from(self.chunk_cells) * i64::from(self.per_cell)
    }
    fn column_width(&self) -> f32 {
        self.cell.x / self.per_cell as f32
    }
}

#[derive(Debug, Clone)]
struct Chunk {
    loose: Vec<u16>,
    packed: Vec<u16>,
    /// What the base made, to tell edits.
    base: Vec<u16>,
    /// Per tile column: the row its snow rests on (`None`: no ground).
    rest: Vec<Option<i64>>,
    /// The rows of the map held in this chunk column.
    rows: (i64, i64),
    /// Asked for with `surface_needed`, not finished yet.
    generating: bool,
    /// The layer's revision at its last change.
    rev: u64,
}

#[derive(Debug, Clone)]
enum Pending {
    Needed(SurfaceRequest),
}

/// The meshes drawn, one per chunk, made again only when it changed.
#[derive(Default)]
struct Meshes(Mutex<BTreeMap<i32, (u64, Vec<ColorVertex>)>>);

impl Clone for Meshes {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A thin layer of snow (or sand, mud…) on a tile map. See the module
/// docs and ADR-127.
///
/// Saved properties: `map`, `column_width`, `max_depth`, `source`,
/// `base_depth`, `depth_noise`, `noise_size`, `stream`, `repose`,
/// `sink`, `press_keep`, `fall_rate`, `collides`, `collision_slope`,
/// `color`, `top_color`, `shade_color`, `pressed_color`, `edge_width`,
/// `smooth_top`, `smooth_collision`, `edits`, `visible`, `z`. It has no place of its own: it draws where
/// its map is.
#[derive(Clone)]
pub struct SurfaceLayer2D {
    name: String,
    /// The map's, copied each frame.
    transform: Transform2D,
    pub visible: bool,
    pub z: f32,
    /// Path to the map it lies on; empty: the first `TileMap` or
    /// `ChunkedTileMap` beside it.
    pub map: String,
    /// Width of one column, in pixels (a cell is split into whole
    /// columns).
    pub column_width: f32,
    /// The deepest a column gets, in pixels.
    pub max_depth: f32,
    pub source: SurfaceSource,
    /// The base depth's middle, in pixels (`source` Noise).
    pub base_depth: f32,
    /// How far the base depth goes up and down, in pixels.
    pub depth_noise: f32,
    /// The size of the base's bumps, in pixels.
    pub noise_size: f32,
    /// The name of the base noise's random stream.
    pub stream: String,
    /// After a change, a column stands at most this many pixels above a
    /// neighbour: the rest slides down. `0`: off.
    pub repose: f32,
    /// The share of loose depth a body sinks into (0 to 1).
    pub sink: f32,
    /// The share of pressed depth that stays, packed (0 to 1).
    pub press_keep: f32,
    /// Snow added everywhere, in pixels per second.
    pub fall_rate: f32,
    /// Bodies stand on it, on the map's `collision_layer`.
    pub collides: bool,
    /// The steepest the surface bodies stand on rises, in pixels per
    /// pixel: footprints and dug edges become ramps a walker climbs.
    /// `0`: the columns' own steps.
    pub collision_slope: f32,
    /// Bodies stand on a smooth surface: a line through the columns'
    /// middles, in sloping pieces whose seams never catch, instead of a
    /// box per run of columns. A walker glides over small steps (v0.5
    /// P1, ADR-129).
    pub smooth_collision: bool,
    /// The body's colour, near the top.
    pub color: Color,
    /// The thin top edge.
    pub top_color: Color,
    /// The body's colour at the bottom, against the ground.
    pub shade_color: Color,
    /// Packed snow (footprints, tracks).
    pub pressed_color: Color,
    /// The top edge's thickness, in pixels.
    pub edge_width: f32,
    /// Draw the top as a line through the columns' middles (the depths
    /// a little smoothed, for drawing only) instead of flat steps: at a
    /// close zoom the edge is a gentle slope at screen pixels, not
    /// blocks a column wide. Off: the columns' own steps (v0.5 P1).
    pub smooth_top: bool,
    generator: Option<Arc<dyn SurfaceGenerator>>,
    chunks: BTreeMap<i32, Chunk>,
    /// Per chunk, by column in the chunk: `(loose − base, packed)` ticks.
    edits: BTreeMap<i32, BTreeMap<u32, (i32, u16)>>,
    geo: Option<Geo>,
    origin: (i64, i64),
    ground_rev: Option<u64>,
    ground_layer: u32,
    seed: WorldSeed,
    revision: u64,
    layout: u64,
    fall_carry: f32,
    /// Calls of `fall_drifted` that added snow: picks its shares of a tick.
    drift_steps: u64,
    /// Per chunk, the columns changed since the last `surface_changed`.
    changed: BTreeMap<i32, (i64, i64)>,
    pending: Vec<Pending>,
    meshes: Meshes,
}

impl std::fmt::Debug for SurfaceLayer2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceLayer2D")
            .field("name", &self.name)
            .field("loaded", &self.chunks.len())
            .field("edited", &self.edits.len())
            .finish_non_exhaustive()
    }
}

impl Default for SurfaceLayer2D {
    fn default() -> Self {
        Self {
            name: "SurfaceLayer2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            z: 0.0,
            map: String::new(),
            column_width: 2.0,
            max_depth: 16.0,
            source: SurfaceSource::Noise,
            base_depth: 8.0,
            depth_noise: 4.0,
            noise_size: 160.0,
            stream: "snow".into(),
            repose: 3.0,
            sink: 0.0,
            press_keep: 0.5,
            fall_rate: 0.0,
            collides: true,
            collision_slope: 0.5,
            smooth_collision: false,
            color: Color::rgb(0.93, 0.95, 1.0),
            top_color: Color::rgb(1.0, 1.0, 1.0),
            shade_color: Color::rgb(0.72, 0.79, 0.92),
            pressed_color: Color::rgb(0.66, 0.73, 0.87),
            edge_width: 1.0,
            smooth_top: false,
            generator: None,
            chunks: BTreeMap::new(),
            edits: BTreeMap::new(),
            geo: None,
            origin: (0, 0),
            ground_rev: None,
            ground_layer: 0,
            seed: WorldSeed(0),
            revision: 0,
            layout: 0,
            fall_carry: 0.0,
            drift_steps: 0,
            changed: BTreeMap::new(),
            pending: Vec::new(),
            meshes: Meshes::default(),
        }
    }
}

fn ticks(px: f32) -> i64 {
    if px.is_finite() {
        (px * TICKS_PER_PIXEL).round().clamp(-1e9, 1e9) as i64
    } else {
        0
    }
}

fn px(ticks: i64) -> f32 {
    ticks as f32 / TICKS_PER_PIXEL
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl SurfaceLayer2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: lie on the map at `path`.
    pub fn on(mut self, path: &str) -> Self {
        self.map = path.into();
        self
    }

    /// Builder: make base depths with `generator`.
    pub fn with_generator(mut self, generator: impl SurfaceGenerator + 'static) -> Self {
        self.generator = Some(Arc::new(generator));
        self
    }

    /// Make base depths with `generator` (chunks made from now on;
    /// [`Self::regenerate`] makes the held ones again).
    pub fn set_generator(&mut self, generator: Arc<dyn SurfaceGenerator>) {
        self.generator = Some(generator);
    }

    pub fn clear_generator(&mut self) {
        self.generator = None;
    }

    /// Drop every chunk: they are made again, with their edits, the
    /// next time the layer follows its map.
    pub fn regenerate(&mut self) {
        self.chunks.clear();
        self.ground_rev = None;
        self.changed_layout();
    }

    fn changed_layout(&mut self) {
        self.revision += 1;
        self.layout = self.revision;
    }

    fn max_ticks(&self) -> u16 {
        ticks(self.max_depth.clamp(0.0, MAX_DEPTH_LIMIT)) as u16
    }

    /// One column's width in pixels (as split from the map's cells),
    /// once the layer followed its map.
    pub fn effective_column_width(&self) -> Option<f32> {
        self.geo.map(|g| g.column_width())
    }

    /// The chunks held, sorted.
    pub fn loaded_chunks(&self) -> Vec<i32> {
        self.chunks.keys().copied().collect()
    }

    pub fn is_chunk_loaded(&self, chunk: i32) -> bool {
        self.chunks.contains_key(&chunk)
    }

    /// The chunks with edits, sorted.
    pub fn edited_chunks(&self) -> Vec<i32> {
        self.edits.keys().copied().collect()
    }

    /// The layer's place: its map's, as last followed.
    pub fn transform(&self) -> Transform2D {
        self.transform
    }

    /// Moves with every change of a depth or a rest.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The layer's revision at chunk `chunk`'s last change, when held:
    /// what tells its mesh and its boxes to be made again.
    pub fn chunk_revision(&self, chunk: i32) -> Option<u64> {
        self.chunks.get(&chunk).map(|c| c.rev)
    }

    // --- Columns and coordinates ---

    fn locate(&self, col: i64) -> Option<(i32, usize)> {
        let n = self.geo?.columns_per_chunk();
        Some((clamp_i32(col.div_euclid(n)), col.rem_euclid(n) as usize))
    }

    /// The column under world x (the parent's space, as the map's
    /// `world_to_cell`).
    pub fn column_at(&self, x: f32) -> Option<i64> {
        let geo = self.geo?;
        let local = self.to_local(Vec2::new(x, 0.0))?.x;
        let abs = f64::from(local) + self.origin.0 as f64 * f64::from(geo.cell.x);
        let c = (abs / f64::from(geo.column_width())).floor();
        c.is_finite().then(|| c.clamp(-9e15, 9e15) as i64)
    }

    /// The columns `width` pixels wide centred on world x (at least the
    /// one at `x`).
    fn columns_around(&self, x: f32, width: f32) -> Option<(i64, i64)> {
        let geo = self.geo?;
        let at = self.column_at(x)?;
        let w = width.max(0.0) / geo.column_width();
        if w <= 1.0 {
            return Some((at, at + 1));
        }
        let a = self.column_at(x - width / 2.0)?;
        let b = self.column_at(x + width / 2.0 - 0.0001)?;
        Some((a.min(at), b.max(at) + 1))
    }

    fn to_local(&self, world: Vec2) -> Option<Vec2> {
        let m = self.transform.to_affine();
        (m.matrix2.determinant().abs() > 1e-12).then(|| m.inverse().transform_point2(world))
    }

    /// The local x of column `col`'s left edge.
    fn column_local_x(&self, geo: Geo, col: i64) -> f32 {
        let abs = col as f64 * f64::from(geo.column_width());
        (abs - self.origin.0 as f64 * f64::from(geo.cell.x)) as f32
    }

    /// The local y of the top of row `row`.
    fn row_local_y(&self, geo: Geo, row: i64) -> f32 {
        ((row - self.origin.1) as f64 * f64::from(geo.cell.y)) as f32
    }

    /// World x of the middle of column `col`.
    pub fn column_x(&self, col: i64) -> Option<f32> {
        let geo = self.geo?;
        let local = self.column_local_x(geo, col) + geo.column_width() / 2.0;
        Some(self.transform.apply(Vec2::new(local, 0.0)).x)
    }

    /// `(loose, packed, rest row)` of column `col`, when held.
    fn column(&self, col: i64) -> Option<(u16, u16, Option<i64>)> {
        let geo = self.geo?;
        let (key, i) = self.locate(col)?;
        let c = self.chunks.get(&key)?;
        Some((c.loose[i], c.packed[i], c.rest[i / geo.per_cell as usize]))
    }

    /// The depth at world x, in pixels (0 where nothing is held).
    pub fn depth_at(&self, x: f32) -> f32 {
        self.column_at(x)
            .and_then(|c| self.column(c))
            .map_or(0.0, |(l, p, _)| px(i64::from(l) + i64::from(p)))
    }

    /// The packed part of the depth at world x, in pixels.
    pub fn packed_at(&self, x: f32) -> f32 {
        self.column_at(x)
            .and_then(|c| self.column(c))
            .map_or(0.0, |(_, p, _)| px(i64::from(p)))
    }

    /// The depth of column `col` in pixels, when held.
    pub fn column_depth(&self, col: i64) -> Option<f32> {
        self.column(col)
            .map(|(l, p, _)| px(i64::from(l) + i64::from(p)))
    }

    /// The world y of the surface at world x: the top of the snow, or of
    /// the ground under it where there is none. `None` where nothing is
    /// held or there is no ground.
    pub fn surface_y(&self, x: f32) -> Option<f32> {
        let geo = self.geo?;
        let col = self.column_at(x)?;
        let (l, p, rest) = self.column(col)?;
        let local_y = self.row_local_y(geo, rest?) - px(i64::from(l) + i64::from(p));
        let local_x = self.to_local(Vec2::new(x, 0.0))?.x;
        Some(self.transform.apply(Vec2::new(local_x, local_y)).y)
    }

    /// The world y of the ground under the snow at world x.
    pub fn ground_y(&self, x: f32) -> Option<f32> {
        let geo = self.geo?;
        let col = self.column_at(x)?;
        let (_, _, rest) = self.column(col)?;
        let local_x = self.to_local(Vec2::new(x, 0.0))?.x;
        Some(
            self.transform
                .apply(Vec2::new(local_x, self.row_local_y(geo, rest?)))
                .y,
        )
    }

    // --- Edits ---

    /// Write column `col`. While its chunk is being made it is the base;
    /// otherwise an edit when it differs from the base. `true` if it
    /// changed.
    fn write(&mut self, col: i64, loose: u16, packed: u16) -> bool {
        let Some((key, i)) = self.locate(col) else {
            return false;
        };
        let Some(chunk) = self.chunks.get_mut(&key) else {
            return false;
        };
        if chunk.loose[i] == loose && chunk.packed[i] == packed {
            return false;
        }
        chunk.loose[i] = loose;
        chunk.packed[i] = packed;
        self.revision += 1;
        chunk.rev = self.revision;
        if chunk.generating {
            chunk.base[i] = loose;
            return true;
        } else {
            let d = i32::from(loose) - i32::from(chunk.base[i]);
            let edits = self.edits.entry(key).or_default();
            if d == 0 && packed == 0 {
                edits.remove(&(i as u32));
                if edits.is_empty() {
                    self.edits.remove(&key);
                }
            } else {
                edits.insert(i as u32, (d, packed));
            }
        }
        let span = self.changed.entry(key).or_insert((col, col + 1));
        span.0 = span.0.min(col);
        span.1 = span.1.max(col + 1);
        true
    }

    /// Change every held column of `cols` with `f(loose, packed)` →
    /// `(loose, packed)`, then let `repose` settle around them. Returns
    /// the ticks the columns lost (negative: gained).
    fn change(
        &mut self,
        cols: (i64, i64),
        f: impl Fn(u16, u16) -> (u16, u16),
        settle: bool,
    ) -> i64 {
        // A chunk being made takes depths over open ground too.
        let need_ground = !self
            .locate(cols.0)
            .and_then(|(k, _)| self.chunks.get(&k))
            .is_some_and(|c| c.generating);
        let mut lost = 0;
        let mut any = false;
        for col in cols.0..cols.1 {
            let Some((l, p, rest)) = self.column(col) else {
                continue;
            };
            if need_ground && rest.is_none() {
                continue;
            }
            let (nl, np) = f(l, p);
            if self.write(col, nl, np) {
                any = true;
                lost += i64::from(l) + i64::from(p) - i64::from(nl) - i64::from(np);
            }
        }
        if any && settle {
            self.settle(cols.0, cols.1);
        }
        lost
    }

    /// Take up to `amount` pixels off the top of the columns `width`
    /// pixels wide around world x (loose first, then packed). Returns
    /// how much it took, in square pixels.
    pub fn dig(&mut self, x: f32, amount: f32, width: f32) -> f32 {
        let (Some(cols), Some(geo)) = (self.columns_around(x, width), self.geo) else {
            return 0.0;
        };
        let a = ticks(amount).clamp(0, i64::from(u16::MAX)) as u16;
        let lost = self.change(
            cols,
            |l, p| {
                let from_loose = a.min(l);
                let from_packed = (a - from_loose).min(p);
                (l - from_loose, p - from_packed)
            },
            true,
        );
        px(lost) * geo.column_width()
    }

    /// Add up to `amount` pixels of loose snow to the columns `width`
    /// pixels wide around world x, up to `max_depth`. Returns how much
    /// it added, in square pixels.
    pub fn add(&mut self, x: f32, amount: f32, width: f32) -> f32 {
        let (Some(cols), Some(geo)) = (self.columns_around(x, width), self.geo) else {
            return 0.0;
        };
        let a = ticks(amount).clamp(0, i64::from(u16::MAX)) as u16;
        let max = self.max_ticks();
        let lost = self.change(
            cols,
            |l, p| {
                let room = max.saturating_sub(l.saturating_add(p));
                (l + a.min(room), p)
            },
            true,
        );
        -px(lost) * geo.column_width()
    }

    /// Press the columns `width` pixels wide around world x down by up
    /// to `amount` pixels of loose snow: `press_keep` of it stays,
    /// packed, under the loose snow left (a footprint, a track). Packed
    /// snow holds its walls: nothing slides into a print. Returns how
    /// much the surface went down, in square pixels.
    pub fn press(&mut self, x: f32, amount: f32, width: f32) -> f32 {
        let (Some(cols), Some(geo)) = (self.columns_around(x, width), self.geo) else {
            return 0.0;
        };
        let a = ticks(amount).clamp(0, i64::from(u16::MAX)) as u16;
        let keep = self.press_keep.clamp(0.0, 1.0);
        let lost = self.change(
            cols,
            |l, p| {
                let pressed = a.min(l);
                let kept = (f32::from(pressed) * keep).round() as u16;
                (l - pressed, p.saturating_add(kept))
            },
            // Packed snow holds its walls: no sliding into a print.
            false,
        );
        px(lost) * geo.column_width()
    }

    /// Set the columns `width` pixels wide around world x to `depth`
    /// pixels of loose snow (up to `max_depth`). Inside a
    /// `surface_needed` handler it sets the base.
    pub fn set_depth(&mut self, x: f32, depth: f32, width: f32) {
        let Some(cols) = self.columns_around(x, width) else {
            return;
        };
        self.set_columns(cols, depth);
    }

    /// Set columns `cols.0..cols.1` to `depth` pixels of loose snow.
    pub fn set_columns(&mut self, cols: (i64, i64), depth: f32) {
        let d = ticks(depth).clamp(0, i64::from(self.max_ticks())) as u16;
        let generating = self
            .locate(cols.0)
            .and_then(|(k, _)| self.chunks.get(&k))
            .is_some_and(|c| c.generating);
        self.change(cols, |_, _| (d, 0), !generating);
    }

    /// Add `amount` pixels of loose snow to every held column, up to
    /// `max_depth` (snowfall). Amounts under a tick are carried to the
    /// next call, so a weather node can call it every frame with
    /// `rate × dt`. Returns whether any column changed.
    pub fn fall(&mut self, amount: f32) -> bool {
        if !amount.is_finite() || amount <= 0.0 {
            return false;
        }
        self.fall_carry += amount * TICKS_PER_PIXEL;
        let whole = self.fall_carry.floor();
        self.fall_carry -= whole;
        if whole < 1.0 {
            return false;
        }
        let a = whole.min(f32::from(u16::MAX)) as u16;
        let max = self.max_ticks();
        let Some(geo) = self.geo else { return false };
        let n = geo.columns_per_chunk();
        let keys: Vec<i32> = self.chunks.keys().copied().collect();
        let mut any = false;
        for key in keys {
            let first = i64::from(key) * n;
            for col in first..first + n {
                let Some((l, p, Some(_))) = self.column(col) else {
                    continue;
                };
                let room = max.saturating_sub(l.saturating_add(p));
                any |= self.write(col, l + a.min(room), p);
            }
        }
        any
    }

    /// The chunks held, each with the world point at its middle, on its
    /// surface: where a weather node (`Snowfall2D`) asks for the wind
    /// before [`Self::fall_drifted`].
    pub fn drift_samples(&self) -> Vec<(i32, Vec2)> {
        let Some(geo) = self.geo else {
            return Vec::new();
        };
        let n = geo.columns_per_chunk();
        let y0 = self.transform.position.y;
        self.chunks
            .keys()
            .filter_map(|&key| {
                let x = self.column_x(i64::from(key) * n + n / 2)?;
                Some((key, Vec2::new(x, self.surface_y(x).unwrap_or(y0))))
            })
            .collect()
    }

    /// Snowfall blown by the wind: add `amount` pixels of loose snow on
    /// average to every held column (up to `max_depth`, carried under a
    /// tick as [`Self::fall`]), more on the lee side of rises and less
    /// on slopes facing the wind. `winds` gives, per chunk, the wind
    /// across in world pixels a second (from [`Self::drift_samples`];
    /// a chunk left out is calm). `drift` (0 to 1) is how strongly the
    /// wind sorts it: a column gets `1 ± drift × w × s` times the
    /// amount, `w` the wind over [`DRIFT_FULL_WIND`] (at most 1) and `s`
    /// the surface's slope across [`DRIFT_REACH`] pixels each side, in
    /// pixels per pixel, doubled (at most 1), rising into the wind
    /// counting as positive. A share of a tick goes to a column by a
    /// hash of the column and the call, so the same calls drift the
    /// same way. With no wind it is exactly [`Self::fall`].
    pub fn fall_drifted(&mut self, amount: f32, winds: &[(i32, f32)], drift: f32) -> bool {
        if !amount.is_finite() || amount <= 0.0 {
            return false;
        }
        self.fall_carry += amount * TICKS_PER_PIXEL;
        let whole = self.fall_carry.floor();
        self.fall_carry -= whole;
        if whole < 1.0 {
            return false;
        }
        let Some(geo) = self.geo else { return false };
        self.drift_steps = self.drift_steps.wrapping_add(1);
        let step = self.drift_steps;
        let drift = if drift.is_finite() {
            drift.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Columns run left to right in the world unless the map is
        // mirrored.
        let across = match (self.column_x(0), self.column_x(1)) {
            (Some(a), Some(b)) if b < a => -1.0,
            _ => 1.0,
        };
        let n = geo.columns_per_chunk();
        let reach = ((DRIFT_REACH / geo.column_width()).round() as i64).max(1);
        let cell_ticks = f64::from(geo.cell.y) * f64::from(TICKS_PER_PIXEL);
        // The surface's height in ticks, up positive.
        let height = |c: i64| -> Option<i64> {
            let (l, p, rest) = self.column(c)?;
            let ground = -(rest? as f64 * cell_ticks).round() as i64;
            Some(ground + i64::from(l) + i64::from(p))
        };
        let run = 2.0 * reach as f32 * geo.column_width() * TICKS_PER_PIXEL;
        let mut adds: Vec<(i64, u16)> = Vec::new();
        for &key in self.chunks.keys() {
            let wind = winds
                .iter()
                .find(|(k, _)| *k == key)
                .map_or(0.0, |(_, w)| w * across);
            let strength = drift * (wind.abs() / DRIFT_FULL_WIND).min(1.0);
            let first = i64::from(key) * n;
            for col in first..first + n {
                let Some(here) = height(col) else { continue };
                let bias = if strength > 0.0 && wind.is_finite() {
                    let left = height(col - reach).unwrap_or(here);
                    let right = height(col + reach).unwrap_or(here);
                    let slope = (right - left) as f32 / run * wind.signum();
                    1.0 - strength * (slope * 2.0).clamp(-1.0, 1.0)
                } else {
                    1.0
                };
                let t = whole * bias;
                let h = ember_core::hash::hash_u32_3(
                    0x5_70ad,
                    col as u32,
                    (col >> 32) as u32,
                    step as u32,
                );
                let dither = (h >> 8) as f32 / (1u32 << 24) as f32;
                let add = t.floor() + if dither < t.fract() { 1.0 } else { 0.0 };
                if add >= 1.0 {
                    adds.push((col, add.min(f32::from(u16::MAX)) as u16));
                }
            }
        }
        let max = self.max_ticks();
        let mut any = false;
        for (col, a) in adds {
            let Some((l, p, Some(_))) = self.column(col) else {
                continue;
            };
            let room = max.saturating_sub(l.saturating_add(p));
            any |= self.write(col, l + a.min(room), p);
        }
        any
    }

    /// Let loose snow slide so no column of `c0..c1` (and around it)
    /// stands more than `repose` above a neighbour.
    fn settle(&mut self, c0: i64, c1: i64) {
        let r = ticks(self.repose);
        let Some(geo) = self.geo else { return };
        if r <= 0 {
            return;
        }
        let max = i64::from(self.max_ticks());
        let (lo, hi) = (c0 - REPOSE_REACH, c1 + REPOSE_REACH);
        let cell_ticks = f64::from(geo.cell.y) * f64::from(TICKS_PER_PIXEL);
        // (ground height, loose, packed); `None` is a wall.
        let mut cols: Vec<Option<(i64, i64, i64)>> = (lo..hi)
            .map(|c| {
                let (l, p, rest) = self.column(c)?;
                let ground = -(rest? as f64 * cell_ticks).round() as i64;
                Some((ground, i64::from(l), i64::from(p)))
            })
            .collect();
        let before = cols.clone();
        for _ in 0..REPOSE_PASSES {
            let mut moved = false;
            for i in 0..cols.len().saturating_sub(1) {
                let (Some(a), Some(b)) = (cols[i], cols[i + 1]) else {
                    continue;
                };
                let ha = a.0 + a.1 + a.2;
                let hb = b.0 + b.1 + b.2;
                let (from, to, d) = if ha - hb > r {
                    (i, i + 1, ha - hb)
                } else if hb - ha > r {
                    (i + 1, i, hb - ha)
                } else {
                    continue;
                };
                let (f, t) = (cols[from].expect("some"), cols[to].expect("some"));
                let room = (max - t.1 - t.2).max(0);
                let m = f.1.min((d - r + 1) / 2).min(room);
                if m > 0 {
                    cols[from] = Some((f.0, f.1 - m, f.2));
                    cols[to] = Some((t.0, t.1 + m, t.2));
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        for (i, (now, was)) in cols.iter().zip(&before).enumerate() {
            if now != was
                && let Some((_, l, p)) = now
            {
                self.write(lo + i as i64, *l as u16, *p as u16);
            }
        }
    }

    // --- Edits (saved) ---

    /// The edits as saved (`edits`): per chunk `"cx"`, runs
    /// `"col,count=loose/packed"` of columns of the chunk, in ticks (an
    /// eighth of a pixel): `loose` is the difference from the base,
    /// `count` is left out when 1 and `/packed` when 0.
    pub fn edits_variant(&self) -> Variant {
        let mut map = BTreeMap::new();
        for (key, cols) in &self.edits {
            let mut runs: Vec<Variant> = Vec::new();
            let mut iter = cols.iter().peekable();
            while let Some((&i, &v)) = iter.next() {
                let mut count = 1;
                while let Some(&(&j, &w)) = iter.peek() {
                    if j == i + count && w == v {
                        count += 1;
                        iter.next();
                    } else {
                        break;
                    }
                }
                let value = if v.1 == 0 {
                    v.0.to_string()
                } else {
                    format!("{}/{}", v.0, v.1)
                };
                runs.push(Variant::String(if count == 1 {
                    format!("{i}={value}")
                } else {
                    format!("{i},{count}={value}")
                }));
            }
            map.insert(key.to_string(), Variant::Array(runs));
        }
        Variant::Map(map)
    }

    /// Take edits as saved (see [`Self::edits_variant`]). Held chunks
    /// are made again with them. `false` if it is not that shape.
    pub fn set_edits_variant(&mut self, value: &Variant) -> bool {
        let Variant::Map(map) = value else {
            return false;
        };
        let mut edits: BTreeMap<i32, BTreeMap<u32, (i32, u16)>> = BTreeMap::new();
        for (key, runs) in map {
            let Ok(key) = key.trim().parse::<i32>() else {
                return false;
            };
            let Variant::Array(runs) = runs else {
                return false;
            };
            for run in runs {
                let Variant::String(run) = run else {
                    return false;
                };
                let Some((place, value)) = run.split_once('=') else {
                    return false;
                };
                let (loose, packed) = match value.split_once('/') {
                    Some((l, p)) => (l.trim().parse::<i32>(), p.trim().parse::<u16>()),
                    None => (value.trim().parse::<i32>(), Ok(0)),
                };
                let (Ok(loose), Ok(packed)) = (loose, packed) else {
                    return false;
                };
                let parts: Vec<&str> = place.split(',').collect();
                let num = |t: &str| t.trim().parse::<u32>().ok();
                let (col, count) = match parts.as_slice() {
                    [c] => (num(c), Some(1)),
                    [c, k] => (num(c), num(k)),
                    _ => return false,
                };
                let (Some(col), Some(count)) = (col, count) else {
                    return false;
                };
                if count == 0 || col.checked_add(count).is_none_or(|e| e > 1 << 20) {
                    return false;
                }
                let cols = edits.entry(key).or_default();
                for k in 0..count {
                    if loose != 0 || packed != 0 {
                        cols.insert(col + k, (loose, packed));
                    }
                }
            }
        }
        edits.retain(|_, c| !c.is_empty());
        self.edits = edits;
        self.regenerate();
        true
    }

    // --- Following the map ---

    /// Follow `ground` (the map the layer lies on): take its place,
    /// make and drop chunks with its chunk columns, and let snow fall to
    /// new ground where cells changed. `seed` is the layer's seed (see
    /// [`layer_seed`]). Without a generator and with `source` Script,
    /// new chunks are asked for with `surface_needed` (sent by
    /// `process`). Returns how many chunks were made.
    pub fn follow(&mut self, ground: &dyn SurfaceGround, seed: WorldSeed) -> usize {
        self.follow_inner(ground, seed, true)
    }

    /// [`Self::follow`] for a tool's view (the editor), which runs no
    /// scripts: a Script layer's new chunks start empty, with their
    /// edits.
    pub fn preview_follow(&mut self, ground: &dyn SurfaceGround, seed: WorldSeed) -> usize {
        let made = self.follow_inner(ground, seed, false);
        self.pending.clear();
        self.changed.clear();
        made
    }

    fn follow_inner(&mut self, ground: &dyn SurfaceGround, seed: WorldSeed, ask: bool) -> usize {
        let cell = ground.ground_cell_size();
        if cell.x <= 0.0 || cell.y <= 0.0 || !cell.is_finite() {
            return 0;
        }
        let want = if self.column_width > 0.0 && self.column_width.is_finite() {
            self.column_width
        } else {
            cell.x
        };
        let geo = Geo {
            cell,
            chunk_cells: ground.ground_chunk_cells().max(1),
            per_cell: (cell.x / want).round().clamp(1.0, 64.0) as u32,
        };
        if let Some(old) = self.geo
            && old != geo
        {
            if old.per_cell != geo.per_cell || old.cell.x != geo.cell.x {
                // Columns mean other pixels now: the edits cannot follow.
                self.edits.clear();
            } else if old.chunk_cells != geo.chunk_cells {
                self.refile_edits(old, geo);
            }
            self.geo = Some(geo);
            self.regenerate();
        }
        self.geo = Some(geo);
        if seed != self.seed {
            self.seed = seed;
            if !self.chunks.is_empty() {
                self.regenerate();
            }
        }
        let origin = ground.ground_origin();
        if origin != self.origin {
            self.origin = origin;
            self.changed_layout();
        }
        self.transform = ground.ground_transform();
        self.ground_layer = ground.ground_collision_layer();

        let mut columns = Vec::new();
        ground.ground_columns(&mut columns);
        let gone: Vec<i32> = self
            .chunks
            .keys()
            .filter(|k| columns.binary_search_by_key(&**k, |c| c.chunk).is_err())
            .copied()
            .collect();
        for key in gone {
            self.chunks.remove(&key);
            self.changed.remove(&key);
            self.revision += 1;
        }
        let rev = ground.ground_revision();
        let moved_ground = self.ground_rev != Some(rev);
        self.ground_rev = Some(rev);
        let mut made = 0;
        let mut fell: Vec<(i64, i64)> = Vec::new();
        for column in &columns {
            let (cx, top, bottom) = (column.chunk, column.top, column.bottom);
            if let Some(chunk) = self.chunks.get_mut(&cx) {
                chunk.rows = (top, bottom);
                if moved_ground {
                    let first = i64::from(cx) * i64::from(geo.chunk_cells);
                    let mut changed = false;
                    for (i, rest) in chunk.rest.iter_mut().enumerate() {
                        let x = first + i as i64;
                        let now = rest_of(ground, x, *rest, top, bottom);
                        if now != *rest {
                            // Snow that fell or was lifted settles; ground
                            // that came or went does not move it.
                            if rest.is_some() && now.is_some() {
                                let p = i64::from(geo.per_cell);
                                fell.push((x * p, (x + 1) * p));
                            }
                            *rest = now;
                            changed = true;
                        }
                    }
                    if changed {
                        self.revision += 1;
                        chunk.rev = self.revision;
                    }
                }
                continue;
            }
            if column.ready {
                self.make_chunk(ground, cx, (top, bottom), ask);
                made += 1;
            }
        }
        for (a, b) in fell {
            let key = self.locate(a).map(|k| k.0);
            if let Some(key) = key {
                let span = self.changed.entry(key).or_insert((a, b));
                span.0 = span.0.min(a);
                span.1 = span.1.max(b);
            }
            self.settle(a, b);
        }
        made
    }

    /// Edits filed by another chunk size, filed again by the new one.
    fn refile_edits(&mut self, old: Geo, new: Geo) {
        let (on, nn) = (old.columns_per_chunk(), new.columns_per_chunk());
        let mut edits: BTreeMap<i32, BTreeMap<u32, (i32, u16)>> = BTreeMap::new();
        for (key, cols) in &self.edits {
            for (&i, &v) in cols {
                let col = i64::from(*key) * on + i64::from(i);
                edits
                    .entry(clamp_i32(col.div_euclid(nn)))
                    .or_default()
                    .insert(col.rem_euclid(nn) as u32, v);
            }
        }
        self.edits = edits;
    }

    fn make_chunk(&mut self, ground: &dyn SurfaceGround, cx: i32, rows: (i64, i64), ask: bool) {
        let Some(geo) = self.geo else { return };
        let n = geo.columns_per_chunk() as usize;
        let first = i64::from(cx) * geo.columns_per_chunk();
        let request = SurfaceRequest {
            chunk: cx,
            first_column: first,
            columns: n,
            column_width: geo.column_width(),
            seed: self.seed,
        };
        let max = self.max_ticks();
        let mut depths = vec![0.0f32; n];
        let generating = match (&self.generator, self.source) {
            (Some(g), _) => {
                g.generate(&request, &mut depths);
                false
            }
            (None, SurfaceSource::Noise) => {
                self.noise_base(&request, &mut depths);
                false
            }
            (None, SurfaceSource::Script) if ask => {
                self.pending.push(Pending::Needed(request));
                true
            }
            (None, SurfaceSource::Script) => false,
        };
        let base: Vec<u16> = depths
            .iter()
            .map(|d| ticks(*d).clamp(0, i64::from(max)) as u16)
            .collect();
        let first_cell = i64::from(cx) * i64::from(geo.chunk_cells);
        let rest = (0..i64::from(geo.chunk_cells))
            .map(|i| rest_of(ground, first_cell + i, None, rows.0, rows.1))
            .collect();
        self.revision += 1;
        self.chunks.insert(
            cx,
            Chunk {
                loose: base.clone(),
                packed: vec![0; n],
                base,
                rest,
                rows,
                generating: true,
                rev: self.revision,
            },
        );
        if !generating {
            self.finish(cx);
        }
    }

    fn noise_base(&self, request: &SurfaceRequest, out: &mut [f32]) {
        let mut params = NoiseParams::new(NoiseKind::Gradient, f64::from(self.noise_size.max(1.0)));
        params.amplitude = f64::from(self.depth_noise);
        params.offset = f64::from(self.base_depth);
        let noise = Noise::new(request.seed.stream(&self.stream), params);
        noise.fill1(request.column_x(0), f64::from(request.column_width), out);
    }

    /// What was made is final: lay the edits over it.
    fn finish(&mut self, cx: i32) {
        let max = self.max_ticks();
        let Some(chunk) = self.chunks.get_mut(&cx) else {
            return;
        };
        chunk.generating = false;
        if let Some(edits) = self.edits.get(&cx) {
            for (&i, &(d, p)) in edits {
                let Some(base) = chunk.base.get(i as usize) else {
                    continue;
                };
                let loose = (i32::from(*base) + d).clamp(0, i32::from(max)) as u16;
                chunk.loose[i as usize] = loose;
                chunk.packed[i as usize] = p;
            }
        }
        self.revision += 1;
        chunk.rev = self.revision;
    }

    /// Finish chunk `cx` if it was asked for and its handlers ran.
    pub fn finish_chunk(&mut self, cx: i32) {
        if self.chunks.get(&cx).is_some_and(|c| c.generating) {
            self.finish(cx);
        }
    }

    /// Finish every chunk asked for with `surface_needed`.
    pub fn finish_generating(&mut self) {
        let keys: Vec<i32> = self
            .chunks
            .iter()
            .filter(|(_, c)| c.generating)
            .map(|(k, _)| *k)
            .collect();
        for key in keys {
            self.finish(key);
        }
    }

    /// The changed spans since the last call, per chunk, as world x.
    pub fn take_changes(&mut self) -> Vec<(i32, f32, f32)> {
        let Some(geo) = self.geo else {
            self.changed.clear();
            return Vec::new();
        };
        let changed = std::mem::take(&mut self.changed);
        changed
            .into_iter()
            .filter(|(k, _)| self.chunks.contains_key(k))
            .map(|(k, (a, b))| {
                let xa = self.column_local_x(geo, a);
                let xb = self.column_local_x(geo, b);
                let wa = self.transform.apply(Vec2::new(xa, 0.0)).x;
                let wb = self.transform.apply(Vec2::new(xb, 0.0)).x;
                (k, wa.min(wb), wa.max(wb))
            })
            .collect()
    }

    // --- Drawing ---

    /// The triangles of chunk `key`, in the layer's own space.
    fn chunk_mesh(&self, geo: Geo, key: i32, chunk: &Chunk) -> Vec<ColorVertex> {
        if self.smooth_top {
            return self.smooth_chunk_mesh(geo, key);
        }
        let mut out = Vec::new();
        let n = geo.columns_per_chunk();
        let first = i64::from(key) * n;
        let cw = geo.column_width();
        let edge = self.edge_width.max(0.0);
        let mut i = 0usize;
        while i < n as usize {
            let rest = chunk.rest[i / geo.per_cell as usize];
            let (l, p) = (chunk.loose[i], chunk.packed[i]);
            let mut j = i + 1;
            while j < n as usize
                && chunk.loose[j] == l
                && chunk.packed[j] == p
                && chunk.rest[j / geo.per_cell as usize] == rest
            {
                j += 1;
            }
            let depth = px(i64::from(l) + i64::from(p));
            if let Some(row) = rest
                && depth > 0.0
            {
                let x0 = self.column_local_x(geo, first + i as i64);
                let x1 = x0 + cw * (j - i) as f32;
                let bottom = self.row_local_y(geo, row);
                let top = bottom - depth;
                // Packed snow lies under the loose: fresh snow covers a
                // footprint.
                let packed_top = bottom - px(i64::from(p));
                let e = edge.min(depth);
                if p > 0 {
                    let low = mix(self.pressed_color, self.shade_color, 0.5);
                    quad(
                        &mut out,
                        x0,
                        x1,
                        packed_top.max(top + e),
                        bottom,
                        self.pressed_color,
                        low,
                    );
                }
                if l > 0 && packed_top > top + e {
                    let share = (packed_top - top) / depth;
                    let low = mix(self.color, self.shade_color, share);
                    quad(&mut out, x0, x1, top + e, packed_top, self.color, low);
                }
                if e > 0.0 {
                    let loose = px(i64::from(l)).min(e);
                    let color = mix(self.top_color, self.pressed_color, (e - loose) / e);
                    quad(&mut out, x0, x1, top, top + e, color, color);
                }
            }
            i = j;
        }
        out
    }

    /// Column `col`'s drawn depth and packed depth in pixels, smoothed
    /// with its neighbours on the same ground (1, 2, 1), and its rest
    /// row. `None` where nothing is held or there is no ground.
    fn smoothed_column(&self, col: i64) -> Option<(f32, f32, i64)> {
        let (l, p, rest) = self.column(col)?;
        let rest = rest?;
        let own = (px(i64::from(l) + i64::from(p)), px(i64::from(p)));
        let side = |c: i64| match self.column(c) {
            Some((l, p, Some(r))) if r == rest => {
                (px(i64::from(l) + i64::from(p)), px(i64::from(p)))
            }
            _ => own,
        };
        let (a, b) = (side(col - 1), side(col + 1));
        let depth = (a.0 + 2.0 * own.0 + b.0) / 4.0;
        let packed = ((a.1 + 2.0 * own.1 + b.1) / 4.0).min(depth);
        Some((depth, packed, rest))
    }

    /// `smooth_top`'s triangles of chunk `key`: per run of columns on
    /// the same ground, the top is a line through the columns' middles
    /// (from smoothed depths), flat over the outer half of the run's end
    /// columns; the bands (top edge, loose, packed) follow it. Flat
    /// stretches are one quad.
    fn smooth_chunk_mesh(&self, geo: Geo, key: i32) -> Vec<ColorVertex> {
        let mut out = Vec::new();
        let n = geo.columns_per_chunk();
        let first = i64::from(key) * n;
        let cw = geo.column_width();
        let edge = self.edge_width.max(0.0);
        let cols: Vec<Option<(f32, f32, i64)>> = (first - 1..first + n + 1)
            .map(|c| self.smoothed_column(c))
            .collect();
        // A vertex of the profile: x, rest row, depth, packed.
        let mut run: Vec<(f32, i64, f32, f32)> = Vec::new();
        let flush = |run: &mut Vec<(f32, i64, f32, f32)>, out: &mut Vec<ColorVertex>| {
            // Drop the middle of flat stretches.
            let mut kept: Vec<(f32, i64, f32, f32)> = Vec::with_capacity(run.len());
            for (i, v) in run.iter().enumerate() {
                let flat = i > 0
                    && i + 1 < run.len()
                    && run[i - 1].2 == v.2
                    && run[i + 1].2 == v.2
                    && run[i - 1].3 == v.3
                    && run[i + 1].3 == v.3;
                if !flat {
                    kept.push(*v);
                }
            }
            for w in kept.windows(2) {
                self.smooth_segment(geo, edge, w[0], w[1], out);
            }
            run.clear();
        };
        for i in 0..n as usize {
            let at = i + 1;
            let Some((d, p, rest)) = cols[at] else {
                flush(&mut run, &mut out);
                continue;
            };
            let x0 = self.column_local_x(geo, first + i as i64);
            let mid = x0 + cw / 2.0;
            let same = |c: Option<(f32, f32, i64)>| c.filter(|c| c.2 == rest);
            // Left edge: halfway to the neighbour on the same ground,
            // else flat (a cliff stays upright).
            if run.is_empty() {
                let (ld, lp) =
                    same(cols[at - 1]).map_or((d, p), |c| ((c.0 + d) / 2.0, (c.1 + p) / 2.0));
                run.push((x0, rest, ld, lp));
            }
            run.push((mid, rest, d, p));
            let next = same(cols[at + 1]);
            let (rd, rp) = next.map_or((d, p), |c| ((c.0 + d) / 2.0, (c.1 + p) / 2.0));
            run.push((x0 + cw, rest, rd, rp));
            if next.is_none() {
                flush(&mut run, &mut out);
            }
        }
        flush(&mut run, &mut out);
        out
    }

    /// One stretch of `smooth_top`'s profile, from vertex `a` to `b`.
    fn smooth_segment(
        &self,
        geo: Geo,
        edge: f32,
        a: (f32, i64, f32, f32),
        b: (f32, i64, f32, f32),
        out: &mut Vec<ColorVertex>,
    ) {
        if a.2 <= 0.0 && b.2 <= 0.0 {
            return;
        }
        let bottom = self.row_local_y(geo, a.1);
        // Per end: top, edge's foot, packed snow's top, and colours.
        let bands = |(_, _, depth, packed): (f32, i64, f32, f32)| {
            let top = bottom - depth;
            let e = edge.min(depth);
            let foot = top + e;
            let packed_top = (bottom - packed).max(foot);
            let loose = (depth - packed).min(e);
            let edge_color = if e > 0.0 {
                mix(self.top_color, self.pressed_color, (e - loose) / e)
            } else {
                self.top_color
            };
            let share = if depth > 0.0 {
                (packed_top - top) / depth
            } else {
                0.0
            };
            (
                top,
                foot,
                packed_top,
                edge_color,
                mix(self.color, self.shade_color, share),
            )
        };
        let (ta, fa, ka, ea, la) = bands(a);
        let (tb, fb, kb, eb, lb) = bands(b);
        let (x0, x1) = (a.0, b.0);
        let low = mix(self.pressed_color, self.shade_color, 0.5);
        if a.3 > 0.0 || b.3 > 0.0 {
            trapezoid(
                out,
                x0,
                x1,
                (ka, kb),
                (bottom, bottom),
                (self.pressed_color, self.pressed_color),
                (low, low),
            );
        }
        if ka > fa || kb > fb {
            trapezoid(
                out,
                x0,
                x1,
                (fa, fb),
                (ka, kb),
                (self.color, self.color),
                (la, lb),
            );
        }
        if fa > ta || fb > tb {
            trapezoid(out, x0, x1, (ta, tb), (fa, fb), (ea, eb), (ea, eb));
        }
    }

    /// The local rectangle the held chunks may draw in.
    fn loaded_bounds(&self) -> Option<Rect> {
        let geo = self.geo?;
        let (first, last) = (
            *self.chunks.keys().next()?,
            *self.chunks.keys().next_back()?,
        );
        let n = geo.columns_per_chunk();
        let x0 = self.column_local_x(geo, i64::from(first) * n);
        let x1 = self.column_local_x(geo, (i64::from(last) + 1) * n);
        let (mut top, mut bottom) = (i64::MAX, i64::MIN);
        for c in self.chunks.values() {
            for r in c.rest.iter().flatten() {
                top = top.min(*r);
                bottom = bottom.max(*r);
            }
        }
        if top > bottom {
            return None;
        }
        let y1 = self.row_local_y(geo, bottom);
        let y0 = self.row_local_y(geo, top) - self.max_depth.max(0.0);
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    // --- Collision ---

    /// The firm top of each column of chunk `key` (local y), after the
    /// sink and the collision slope; `None` where it has no ground.
    fn firm_tops(&self, geo: Geo, key: i32) -> Vec<(Option<f32>, f32)> {
        let n = geo.columns_per_chunk();
        self.firm_tops_of(geo, i64::from(key) * n, n)
    }

    /// [`firm_tops`](Self::firm_tops) of the `n` columns from `first`.
    fn firm_tops_of(&self, geo: Geo, first: i64, n: i64) -> Vec<(Option<f32>, f32)> {
        let sink = self.sink.clamp(0.0, 1.0);
        let slope = self.collision_slope.max(0.0) * geo.column_width();
        let reach = if slope > 0.0 {
            ((self.max_depth.max(0.0) / slope).ceil() as i64).clamp(0, SLOPE_REACH)
        } else {
            0
        };
        // (rest, firm top) for every column in reach.
        let span: Vec<Option<(i64, f32)>> = (first - reach..first + n + reach)
            .map(|c| {
                let (l, p, rest) = self.column(c)?;
                let rest = rest?;
                let firm = px(i64::from(p)) + px(i64::from(l)) * (1.0 - sink);
                Some((rest, self.row_local_y(geo, rest) - firm))
            })
            .collect();
        (0..n)
            .map(|i| {
                let at = (i + reach) as usize;
                let Some((rest, mut y)) = span[at] else {
                    return (None, 0.0);
                };
                for d in 1..=reach {
                    for j in [at as i64 - d, at as i64 + d] {
                        if let Some(Some((r, yj))) = span.get(j as usize)
                            && *r == rest
                        {
                            y = y.max(yj - d as f32 * slope);
                        }
                    }
                }
                (Some(y), self.row_local_y(geo, rest))
            })
            .collect()
    }

    /// Follow the map in `tree` (`me` is the layer's id): what `process`
    /// does, for a layer checked out of `tree`.
    fn follow_in_tree(&mut self, tree: &NodeTree, me: NodeId, ask: bool) -> bool {
        let Some(map) = find_map(tree, me, &self.map) else {
            return false;
        };
        let Some(ground) = tree.get(map).and_then(as_ground) else {
            return false;
        };
        let seed = layer_seed(tree, ground);
        if ask {
            self.follow(ground, seed);
        } else {
            self.preview_follow(ground, seed);
        }
        true
    }
}

/// The seed a layer lying on `ground` draws its base from: the scene's
/// `WorldSeed` plus the map's `seed`.
pub fn layer_seed(tree: &NodeTree, ground: &dyn SurfaceGround) -> WorldSeed {
    WorldSeed(
        crate::world_seed(tree)
            .0
            .wrapping_add(ground.ground_seed() as u32),
    )
}

/// The map a layer `me` with `path` lies on: the node at `path` from the
/// layer, or (empty path) the first `TileMap` / `ChunkedTileMap` beside
/// it.
pub fn find_map(tree: &NodeTree, me: NodeId, path: &str) -> Option<NodeId> {
    if !path.trim().is_empty() {
        return tree.find(me, path.trim());
    }
    let parent = tree.parent(me)?;
    tree.children(parent)
        .iter()
        .copied()
        .find(|&c| c != me && tree.get(c).and_then(as_ground).is_some())
}

/// The row a column of snow rests on in tile column `x`, the rows
/// `top..bottom` held: from `was`, down while the cell is open (the
/// ground was dug away), up while the cell above is solid (something was
/// put on it). Without `was`, the first solid cell from the top.
fn rest_of(
    ground: &dyn SurfaceGround,
    x: i64,
    was: Option<i64>,
    top: i64,
    bottom: i64,
) -> Option<i64> {
    let mut r = match was {
        Some(r) if r >= top && r < bottom => r,
        _ => top,
    };
    while r < bottom && !ground.ground_solid(x, r) {
        r += 1;
    }
    if r >= bottom {
        return None;
    }
    while r > top && ground.ground_solid(x, r - 1) {
        r -= 1;
    }
    Some(r)
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

/// A quad from `x0` to `x1` whose top runs from `top.0` to `top.1` and
/// bottom from `bottom.0` to `bottom.1`, coloured per corner.
fn trapezoid(
    out: &mut Vec<ColorVertex>,
    x0: f32,
    x1: f32,
    top: (f32, f32),
    bottom: (f32, f32),
    top_color: (Color, Color),
    bottom_color: (Color, Color),
) {
    let a = ColorVertex::new(Vec2::new(x0, top.0), top_color.0);
    let b = ColorVertex::new(Vec2::new(x1, top.1), top_color.1);
    let c = ColorVertex::new(Vec2::new(x1, bottom.1), bottom_color.1);
    let d = ColorVertex::new(Vec2::new(x0, bottom.0), bottom_color.0);
    out.extend([a, b, c, a, c, d]);
}

fn quad(out: &mut Vec<ColorVertex>, x0: f32, x1: f32, y0: f32, y1: f32, top: Color, bottom: Color) {
    let (a, b) = (Vec2::new(x0, y0), Vec2::new(x1, y0));
    let (c, d) = (Vec2::new(x1, y1), Vec2::new(x0, y1));
    out.extend([
        ColorVertex::new(a, top),
        ColorVertex::new(b, top),
        ColorVertex::new(c, bottom),
        ColorVertex::new(a, top),
        ColorVertex::new(c, bottom),
        ColorVertex::new(d, bottom),
    ]);
}

/// Make every `SurfaceLayer2D` of `tree` follow its map, as `process`
/// would, for a tool's view (the editor's edit view runs no `process`):
/// no scripts, nothing asked for or announced, the scene not changed.
/// Call it after the maps made their chunks.
pub fn preview_surface_layers(tree: &mut NodeTree) {
    let layers: Vec<NodeId> = tree
        .iter()
        .filter(|(_, n)| n.as_any().is::<SurfaceLayer2D>())
        .map(|(id, _)| id)
        .collect();
    for id in layers {
        let Some(mut node) = tree.check_out(id) else {
            continue;
        };
        if let Some(layer) = node.as_any_mut().downcast_mut::<SurfaceLayer2D>() {
            layer.follow_in_tree(tree, id, false);
        }
        tree.check_in(id, node);
    }
}

impl TileCollider for SurfaceLayer2D {
    fn collision_layer(&self) -> u32 {
        if self.collides { self.ground_layer } else { 0 }
    }

    fn collision_cell_size(&self) -> Vec2 {
        self.geo
            .map_or(Vec2::ONE, |g| Vec2::new(g.column_width(), g.cell.y))
    }

    fn collision_revision(&self) -> u64 {
        self.revision
    }

    fn collision_layout(&self) -> u64 {
        self.layout
    }

    /// One "row" per chunk; it changes with the chunk or a neighbour
    /// (the collision slope reaches over the border).
    fn collision_rows(&self, f: &mut dyn FnMut(i64, u64)) {
        let rev = |k: i32| self.chunks.get(&k).map_or(0, |c| c.rev);
        for &key in self.chunks.keys() {
            let r = rev(key)
                .max(rev(key.saturating_sub(1)))
                .max(rev(key.saturating_add(1)));
            f(i64::from(key), r);
        }
    }

    fn collision_row_pieces(&self, row: i64, out: &mut Vec<RowPiece>) {
        if !self.smooth_collision {
            let mut runs = Vec::new();
            self.collision_row_runs(row, &mut runs);
            out.extend(runs.into_iter().map(RowPiece::boxed));
            return;
        }
        let Some(geo) = self.geo else { return };
        let key = clamp_i32(row);
        if self.chunks.contains_key(&key) {
            self.smooth_pieces(geo, key, out);
        }
    }

    /// Thin boxes from the firm top of each run of equal columns down to
    /// the tile it rests on.
    fn collision_row_runs(&self, row: i64, out: &mut Vec<Rect>) {
        let Some(geo) = self.geo else { return };
        let key = clamp_i32(row);
        if !self.chunks.contains_key(&key) {
            return;
        }
        let tops = self.firm_tops(geo, key);
        let first = i64::from(key) * geo.columns_per_chunk();
        let cw = geo.column_width();
        let mut i = 0;
        while i < tops.len() {
            let (top, bottom) = tops[i];
            let mut j = i + 1;
            while j < tops.len()
                && tops[j].1 == bottom
                && match (top, tops[j].0) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-4,
                    (None, None) => true,
                    _ => false,
                }
            {
                j += 1;
            }
            if let Some(top) = top
                && bottom - top > 1e-3
            {
                let x0 = self.column_local_x(geo, first + i as i64);
                out.push(Rect::new(x0, top, cw * (j - i) as f32, bottom - top));
            }
            i = j;
        }
    }
}

impl SurfaceLayer2D {
    /// `smooth_collision`'s pieces of chunk `key`: per stretch of columns
    /// on the same ground, a line through the columns' firm tops at
    /// their middles (flat over the outer half of the stretch's end
    /// columns), cut into ramps down to the ground, collinear ones
    /// merged. The piece from a chunk's last column to the next chunk's
    /// first belongs to this chunk.
    fn smooth_pieces(&self, geo: Geo, key: i32, out: &mut Vec<RowPiece>) {
        let n = geo.columns_per_chunk();
        let first = i64::from(key) * n;
        let cw = geo.column_width();
        // Columns first-1 ..= first+n.
        let tops = self.firm_tops_of(geo, first - 1, n + 2);
        let at = |i: i64| tops[(i + 1) as usize];
        let same = |a: (Option<f32>, f32), b: (Option<f32>, f32)| {
            a.0.is_some() && b.0.is_some() && a.1 == b.1
        };
        // (x0, x1, top0, top1, bottom, joined left, joined right)
        let mut segs: Vec<(f32, f32, f32, f32, f32, bool, bool)> = Vec::new();
        for i in 0..n {
            let (cur, prev, next) = (at(i), at(i - 1), at(i + 1));
            let Some(top) = cur.0 else { continue };
            let x0 = self.column_local_x(geo, first + i);
            let mid = x0 + cw / 2.0;
            if !same(prev, cur) {
                segs.push((x0, mid, top, top, cur.1, false, true));
            }
            match next.0 {
                Some(t) if same(cur, next) => {
                    segs.push((mid, mid + cw, top, t, cur.1, true, true));
                }
                _ => segs.push((mid, x0 + cw, top, top, cur.1, true, false)),
            }
        }
        // Merge pieces on one straight line.
        let mut merged: Vec<(f32, f32, f32, f32, f32, bool, bool)> = Vec::new();
        for s in segs {
            if let Some(m) = merged.last_mut() {
                let slope = |a: f32, b: f32, x0: f32, x1: f32| (b - a) / (x1 - x0);
                if (m.1 - s.0).abs() < 1e-4
                    && m.4 == s.4
                    && (m.3 - s.2).abs() < 1e-4
                    && (slope(m.2, m.3, m.0, m.1) - slope(s.2, s.3, s.0, s.1)).abs() < 1e-5
                {
                    m.1 = s.1;
                    m.3 = s.3;
                    m.6 = s.6;
                    continue;
                }
            }
            merged.push(s);
        }
        for (x0, x1, t0, t1, bottom, jl, jr) in merged {
            let top = t0.min(t1);
            if bottom - top <= 1e-3 {
                continue;
            }
            out.push(RowPiece {
                rect: Rect::new(x0, top, x1 - x0, bottom - top),
                drop: [t0 - top, t1 - top],
                joined: [jl, jr],
                one_way: false,
                ramp: false,
                past: None,
                // Never under a roof.
                under: [f32::MAX; 2],
            });
        }
    }
}

impl Object for SurfaceLayer2D {
    fn class_name() -> &'static str {
        "SurfaceLayer2D"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

const PROPERTIES: &[&str] = &[
    "map",
    "column_width",
    "max_depth",
    "source",
    "base_depth",
    "depth_noise",
    "noise_size",
    "stream",
    "repose",
    "sink",
    "press_keep",
    "fall_rate",
    "collides",
    "collision_slope",
    "smooth_collision",
    "color",
    "top_color",
    "shade_color",
    "pressed_color",
    "edge_width",
    "smooth_top",
    "edits",
    "visible",
    "z",
];

const SOURCES: &[&str] = &["Noise", "Script"];

impl NodeName for SurfaceLayer2D {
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
            "map" => Variant::String(self.map.clone()),
            "column_width" => self.column_width.to_variant(),
            "max_depth" => self.max_depth.to_variant(),
            "source" => self.source.to_variant(),
            "base_depth" => self.base_depth.to_variant(),
            "depth_noise" => self.depth_noise.to_variant(),
            "noise_size" => self.noise_size.to_variant(),
            "stream" => Variant::String(self.stream.clone()),
            "repose" => self.repose.to_variant(),
            "sink" => self.sink.to_variant(),
            "press_keep" => self.press_keep.to_variant(),
            "fall_rate" => self.fall_rate.to_variant(),
            "collides" => Variant::Bool(self.collides),
            "collision_slope" => self.collision_slope.to_variant(),
            "smooth_collision" => Variant::Bool(self.smooth_collision),
            "color" => Variant::Color(self.color),
            "top_color" => Variant::Color(self.top_color),
            "shade_color" => Variant::Color(self.shade_color),
            "pressed_color" => Variant::Color(self.pressed_color),
            "edge_width" => self.edge_width.to_variant(),
            "smooth_top" => Variant::Bool(self.smooth_top),
            "edits" => self.edits_variant(),
            "visible" => Variant::Bool(self.visible),
            "z" => Variant::Float(f64::from(self.z)),
            _ => return None,
        })
    }

    fn set_property(&mut self, key: &str, value: &Variant) -> bool {
        fn take<T: VariantValue>(v: &Variant, slot: &mut T) -> Option<()> {
            *slot = T::from_variant(v)?;
            Some(())
        }
        // What changes the base: held chunks are made again.
        let remake = matches!(
            key,
            "source" | "base_depth" | "depth_noise" | "noise_size" | "stream" | "max_depth"
        );
        let done = match key {
            "map" => take(value, &mut self.map),
            "column_width" => take(value, &mut self.column_width),
            "max_depth" => take(value, &mut self.max_depth),
            "source" => take(value, &mut self.source),
            "base_depth" => take(value, &mut self.base_depth),
            "depth_noise" => take(value, &mut self.depth_noise),
            "noise_size" => take(value, &mut self.noise_size),
            "stream" => take(value, &mut self.stream),
            "repose" => take(value, &mut self.repose),
            "sink" => take(value, &mut self.sink),
            "press_keep" => take(value, &mut self.press_keep),
            "fall_rate" => take(value, &mut self.fall_rate),
            "collides" => take(value, &mut self.collides),
            "collision_slope" => take(value, &mut self.collision_slope),
            "smooth_collision" => take(value, &mut self.smooth_collision),
            "color" => take(value, &mut self.color),
            "top_color" => take(value, &mut self.top_color),
            "shade_color" => take(value, &mut self.shade_color),
            "pressed_color" => take(value, &mut self.pressed_color),
            "edge_width" => take(value, &mut self.edge_width),
            "smooth_top" => take(value, &mut self.smooth_top),
            "edits" => self.set_edits_variant(value).then_some(()),
            "visible" => take(value, &mut self.visible),
            "z" => match value {
                Variant::Float(f) => {
                    self.z = *f as f32;
                    Some(())
                }
                Variant::Int(i) => {
                    self.z = *i as f32;
                    Some(())
                }
                _ => None,
            },
            _ => None,
        };
        if done.is_none() {
            return false;
        }
        if (remake || key == "map") && !self.chunks.is_empty() {
            self.regenerate();
        } else {
            // Colours, sink, slope: draw and collide again.
            self.changed_layout();
        }
        true
    }

    fn property_hint(&self, key: &str) -> PropertyHint {
        match key {
            "source" => PropertyHint::Enum(SOURCES),
            _ => PropertyHint::None,
        }
    }

    fn property_doc(&self, key: &str) -> &'static str {
        match key {
            "map" => {
                "The TileMap or ChunkedTileMap it lies on, as a path. Empty: the first one \
                 beside it."
            }
            "column_width" => {
                "How wide one column of snow is, in pixels: 1 or 2 is fine detail. A cell is \
                 split into whole columns."
            }
            "max_depth" => "The deepest the snow gets, in pixels.",
            "source" => {
                "Where the starting depth comes from: Noise (base_depth, depth_noise) or \
                 Script (the surface_needed signal)."
            }
            "base_depth" => "The starting depth's middle, in pixels.",
            "depth_noise" => "How far the starting depth goes up and down, in pixels.",
            "noise_size" => "How long the starting depth's bumps are, in pixels.",
            "stream" => {
                "The name of the starting depth's random stream: layers with other names \
                 differ, whatever the seed."
            }
            "repose" => {
                "After a change, a column stands at most this many pixels above its \
                 neighbour: the rest slides down. 0: off."
            }
            "sink" => {
                "How far bodies sink into loose snow: 0 stands on top, 1 sinks to the ground."
            }
            "press_keep" => {
                "How much of the snow a footprint presses down stays, packed: 0.5 keeps half."
            }
            "fall_rate" => "Snow added everywhere, in pixels per second. 0: none.",
            "collides" => "Bodies stand on it, on the map's collision layer.",
            "collision_slope" => {
                "The steepest bodies feel it rise, in pixels per pixel, so a walker climbs out \
                 of footprints and dug edges. 0: the columns' own steps."
            }
            "smooth_collision" => {
                "Bodies stand on a smooth line through the columns instead of their flat \
                 steps, so a walker glides over small steps at any speed."
            }
            "color" => "The snow's colour near the top.",
            "top_color" => "The thin top edge's colour.",
            "shade_color" => "The snow's colour at the bottom, against the ground.",
            "pressed_color" => "Packed snow's colour: footprints and tracks.",
            "edge_width" => "How thick the top edge is, in pixels.",
            "smooth_top" => {
                "Draw the top as a smooth line through the columns instead of flat steps: \
                 at a close zoom the edge slopes gently instead of showing blocks."
            }
            "edits" => {
                "The depths changed since they were made, by chunk. Saved; only chunks with \
                 changes are written."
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

impl Node for SurfaceLayer2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn local_bounds(&self) -> Option<Rect> {
        Some(
            self.loaded_bounds()
                .unwrap_or_else(|| Rect::new(0.0, 0.0, 64.0, 16.0)),
        )
    }

    /// Finish chunks the scripts filled, follow the map, let snow fall,
    /// and say what changed.
    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        self.finish_generating();
        self.follow_in_tree(ctx.tree(), me, true);
        if self.fall_rate > 0.0 && dt > 0.0 {
            self.fall(self.fall_rate * dt);
        }
        for event in std::mem::take(&mut self.pending) {
            match event {
                Pending::Needed(request) => {
                    ctx.emit_deferred(SurfaceNeeded { node: me, request });
                    let chunk = request.chunk;
                    ctx.tree().queue_emit(Box::new(move |ctx| {
                        if let Some(layer) = ctx.tree().get_as_mut::<SurfaceLayer2D>(me) {
                            layer.finish_chunk(chunk);
                        }
                    }));
                }
            }
        }
        for (chunk, from_x, to_x) in self.take_changes() {
            ctx.emit_deferred(SurfaceChanged {
                node: me,
                chunk,
                from_x,
                to_x,
            });
        }
    }

    /// Each held chunk in view, from its mesh (made again only when the
    /// chunk changed).
    fn draw(&self, ctx: &mut DrawContext) {
        let Some(geo) = self.geo else { return };
        let render = ctx.render();
        let to_screen = render.camera().to_affine() * render.transform();
        let view = render
            .visible_area()
            .filter(|_| to_screen.matrix2.determinant().abs() > 1e-12)
            .map(|area| bounds_of(to_screen.inverse(), area));
        let n = geo.columns_per_chunk();
        let mut meshes = self
            .meshes
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        meshes.retain(|k, _| self.chunks.contains_key(k));
        // A smooth top reads the neighbour chunks' border columns.
        let rev = |k: i32| self.chunks.get(&k).map_or(0, |c| c.rev);
        let stamp = |key: i32, own: u64| {
            let r = if self.smooth_top {
                own.max(rev(key.saturating_sub(1)))
                    .max(rev(key.saturating_add(1)))
            } else {
                own
            };
            r.max(self.layout)
        };
        for (&key, chunk) in &self.chunks {
            if let Some(v) = view {
                let x0 = self.column_local_x(geo, i64::from(key) * n);
                let x1 = self.column_local_x(geo, (i64::from(key) + 1) * n);
                if x1 < v.x || x0 > v.x + v.w {
                    continue;
                }
            }
            let fresh = meshes
                .get(&key)
                .is_some_and(|(r, _)| *r == stamp(key, chunk.rev));
            if !fresh {
                meshes.insert(
                    key,
                    (stamp(key, chunk.rev), self.chunk_mesh(geo, key, chunk)),
                );
            }
            let (_, mesh) = &meshes[&key];
            if !mesh.is_empty() {
                ctx.render().draw_triangles(mesh);
            }
        }
    }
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
    use crate::TileSet;

    /// Flat stone at row 4 (64 px), 32 cells wide; a layer of even 4 px
    /// snow with no repose, columns 2 px.
    fn flat() -> (TileMap, SurfaceLayer2D) {
        let set = TileSet::from_ron("(tile_size: (16.0, 16.0), tiles: [(symbol: '#')])").unwrap();
        let mut m = TileMap::from_rows(&["", "", "", "", &"#".repeat(32)], Vec2::splat(16.0))
            .with_tile_set(Arc::new(set));
        m.collision_layer = 1;
        let mut l = SurfaceLayer2D::new();
        l.depth_noise = 0.0;
        l.base_depth = 4.0;
        l.repose = 0.0;
        l.follow(&m, WorldSeed(1));
        (m, l)
    }

    /// The topmost y the triangles cover at `x`.
    fn top_at(mesh: &[ColorVertex], x: f32) -> Option<f32> {
        let mut top: Option<f32> = None;
        for t in mesh.chunks(3) {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (p, q) = (t[a].pos, t[b].pos);
                let (lo, hi) = if p.x <= q.x { (p, q) } else { (q, p) };
                if hi.x - lo.x < 1e-6 || x < lo.x || x > hi.x {
                    continue;
                }
                let y = lo.y + (hi.y - lo.y) * (x - lo.x) / (hi.x - lo.x);
                top = Some(top.map_or(y, |v: f32| v.min(y)));
            }
        }
        top
    }

    fn mesh(l: &SurfaceLayer2D) -> Vec<ColorVertex> {
        let geo = l.geo.unwrap();
        l.chunks
            .iter()
            .flat_map(|(&k, c)| l.chunk_mesh(geo, k, c))
            .collect()
    }

    /// A staircase of 2 px steps: flat steps by default, a gentle line
    /// with `smooth_top`, the same snow either way.
    #[test]
    fn a_smooth_top_draws_a_slope_where_the_columns_step() {
        let (_, mut l) = flat();
        for i in 0..8 {
            l.set_columns((40 + i, 41 + i), 4.0 + 2.0 * i as f32);
        }
        let steps = mesh(&l);
        l.smooth_top = true;
        let smooth = mesh(&l);
        let jump = |m: &[ColorVertex]| {
            let mut most = 0.0f32;
            let mut x = 70.1;
            while x < 90.0 {
                let (a, b) = (top_at(m, x).unwrap(), top_at(m, x + 0.25).unwrap());
                most = most.max((a - b).abs());
                x += 0.25;
            }
            most
        };
        assert!((jump(&steps) - 2.0).abs() < 1e-4, "steps: {}", jump(&steps));
        assert!(jump(&smooth) <= 0.26, "smooth: {}", jump(&smooth));
        // Flat snow far away is one quad per band in both.
        assert_eq!(top_at(&smooth, 20.0), Some(60.0));
        assert_eq!(top_at(&steps, 20.0), Some(60.0));
        // The middle of a step's column sits at its smoothed depth.
        let mid = 40.0 * 2.0 + 4.0 * 2.0 + 1.0;
        let want = 64.0 - (10.0 + 2.0 * 12.0 + 14.0) / 4.0;
        assert!((top_at(&smooth, mid).unwrap() - want).abs() < 1e-4);
    }

    /// A cliff in the ground stays upright, and a hole with no snow
    /// draws nothing.
    #[test]
    fn a_smooth_top_keeps_cliffs_and_holes() {
        let set = TileSet::from_ron("(tile_size: (16.0, 16.0), tiles: [(symbol: '#')])").unwrap();
        let mut m = TileMap::from_rows(
            &["", "", "", "    ####", &"#".repeat(16)],
            Vec2::splat(16.0),
        )
        .with_tile_set(Arc::new(set));
        m.collision_layer = 1;
        let mut l = SurfaceLayer2D::new();
        l.depth_noise = 0.0;
        l.base_depth = 4.0;
        l.repose = 0.0;
        l.smooth_top = true;
        l.follow(&m, WorldSeed(1));
        let mesh = mesh(&l);
        assert_eq!(top_at(&mesh, 63.0), Some(60.0), "below the cliff");
        assert_eq!(top_at(&mesh, 65.0), Some(44.0), "on the step");
        l.set_columns((10, 13), 0.0);
        let mesh2 = super::tests::mesh(&l);
        assert!(
            top_at(&mesh2, 23.0).is_none_or(|y| y >= 64.0 - 1e-4),
            "dug to the ground"
        );
        assert!(top_at(&mesh2, 19.5).unwrap() > 60.0, "tapers into the hole");
    }
}
