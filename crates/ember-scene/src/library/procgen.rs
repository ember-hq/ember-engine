//! Procedural generation nodes (v0.5 G1, ADR-121): `WorldSeed`,
//! `NoiseLayer`, `Scatter2D` and its `ScatterKind`s. The maths is in
//! [`ember_core::procgen`]; these nodes set it up in a scene, preview it,
//! and answer scripts.

use crate::{DrawContext, Node, NodeContext, NodeId, NodeTree};
use ember_core::math::{Rect, Transform2D};
use ember_core::procgen::{
    Flat, KindRule, Noise, NoiseKind, NoiseParams, Point, Scatter, ScatterMode, Span, WorldSeed,
};
use ember_core::{Color, Variant, VariantValue};
use ember_macros::Node;
use ember_servers::ColorVertex;
use glam::Vec2;
use std::collections::HashMap;

/// The seed of a whole generated world. Put one in a scene: every
/// `NoiseLayer` and `Scatter2D` draws from it, each from its own named
/// stream, so the same seed always makes the same world, and a new game
/// can ask for a new one (`world.seed = math.random(0, 4294967295)`).
/// `seed:code()` gives a short code to show and share (`"3F7K-Q2M"`),
/// `seed:set_text(t)` reads one back, or any word.
#[derive(Node, Debug, Clone)]
#[class_name = "WorldSeed"]
pub struct WorldSeedNode {
    name: String,
    /// The world's seed, 0 to 4294967295. The same number makes the same world.
    #[export]
    pub seed: u32,
}

impl Default for WorldSeedNode {
    fn default() -> Self {
        Self {
            name: "WorldSeed".into(),
            seed: 0,
        }
    }
}

impl WorldSeedNode {
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn world_seed(&self) -> WorldSeed {
        WorldSeed(self.seed)
    }
}

impl Node for WorldSeedNode {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
}

/// The seed of the first `WorldSeed` in `tree` (from its root), or 0.
pub fn world_seed(tree: &NodeTree) -> WorldSeed {
    let Some(root) = tree.root() else {
        return WorldSeed(0);
    };
    let id = if tree.get_as::<WorldSeedNode>(root).is_some() {
        Some(root)
    } else {
        tree.find_by_class::<WorldSeedNode>(root)
    };
    id.and_then(|id| tree.get_as::<WorldSeedNode>(id))
        .map_or(WorldSeed(0), WorldSeedNode::world_seed)
}

/// What a [`NoiseLayer`] draws, to tune it by eye (in the editor too).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoisePreview {
    /// Nothing: the layer only answers scripts and other nodes.
    #[default]
    None,
    /// Its 1D values as a line: `y` is the value at each `x`.
    Line,
    /// The same line, filled down to the bottom of `preview_size`: ground.
    Ground,
    /// Its 2D values as a grid of cells from `low_color` to `color`.
    Field,
}

impl VariantValue for NoisePreview {
    fn to_variant(&self) -> Variant {
        Variant::String(
            match self {
                Self::None => "None",
                Self::Line => "Line",
                Self::Ground => "Ground",
                Self::Field => "Field",
            }
            .into(),
        )
    }
    fn from_variant(v: &Variant) -> Option<Self> {
        Some(match v.as_str()? {
            "None" => Self::None,
            "Line" => Self::Line,
            "Ground" => Self::Ground,
            "Field" => Self::Field,
            _ => return None,
        })
    }
}

/// A [`NoiseLayer`] made concrete with a seed: its noise and its flat
/// spots. Pure and cheap to copy around; what scripts and scatters sample.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerNoise {
    pub noise: Noise,
    pub flats: Vec<Flat>,
    pub flat_blend: f64,
}

impl LayerNoise {
    /// The 1D value at `x`, the flat spots held level.
    pub fn sample1(&self, x: f64) -> f64 {
        if self.flats.is_empty() {
            return self.noise.sample1(x);
        }
        let n = self.noise;
        ember_core::procgen::flatten(&|x| n.sample1(x), x, &self.flats, self.flat_blend)
    }

    /// The 2D value at `(x, y)` (flat spots do not apply).
    pub fn sample2(&self, x: f64, y: f64) -> f64 {
        self.noise.sample2(x, y)
    }
}

/// A small picture of a [`NoiseLayer`]: see [`NoiseLayer::thumbnail`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoiseThumb {
    /// `true`: `values` are 2D cells, row by row; else one per column, a
    /// line.
    pub field: bool,
    pub cols: usize,
    pub rows: usize,
    /// Each from 0 (lowest) to 1 (highest).
    pub values: Vec<f32>,
}

/// The most cells across a Field preview following the edit view.
const EDIT_FIELD_CELLS: f32 = 256.0;
/// The most points along a Line or Ground preview following the edit view.
const EDIT_LINE_POINTS: f32 = 2048.0;
/// The widest a scatter following the edit view fills, in pixels a side.
const EDIT_SCATTER_SPAN: f32 = 8192.0;

#[derive(Debug, Clone, PartialEq)]
struct PreviewKey {
    layer: LayerNoise,
    mode: NoisePreview,
    origin: Vec2,
    size: Vec2,
    step: f32,
}

/// A field of smooth noise: hills along a side view (1D), patches of dry
/// ground, ore or fog (2D). Its numbers come from the scene's
/// `WorldSeed` and its own `stream` name, so two layers with different
/// streams never look alike, and the same seed always gives the same
/// values, native or web.
///
/// Scripts sample it (`layer:sample(x)`, `layer:sample2(x, y)`) and a
/// `Scatter2D` stands on it (`ground`) or masks with it. Its value is
/// `offset + amplitude * noise`, the noise in -1..1. `preview` draws it in
/// the node's own space, from (0, 0) to `preview_size` (or over the
/// camera's view with `follow_camera`): leave the node at (0, 0) to see it
/// where the world uses it.
#[derive(Node, Debug, Clone)]
#[class_name = "NoiseLayer"]
pub struct NoiseLayer {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: the preview is hidden with everything under it. Sampling still works.
    #[export]
    pub visible: bool,
    /// The name of its random stream: layers with different names are unrelated,
    /// whatever the seed.
    #[export]
    pub stream: String,
    /// Value is soft and blobby; Gradient (Perlin-style) has fewer grid marks.
    #[export(enum = "Value,Gradient")]
    pub kind: NoiseKind,
    /// The size of the biggest bumps, in pixels: 200 makes a hill about every 200
    /// pixels (the noise's scale; `scale` is the node's own size).
    #[export]
    pub feature_size: f32,
    /// How many layers of finer detail are added on top, 1 to 12.
    #[export]
    pub octaves: u32,
    /// How much finer each octave is than the one before (usually 2).
    #[export]
    pub lacunarity: f32,
    /// How much weaker each octave is than the one before (usually 0.5).
    #[export]
    pub gain: f32,
    /// On: the noise folds into sharp crests: ridges, ravines, veins.
    #[export]
    pub ridged: bool,
    /// How far another noise pushes this one around, in pixels: 0 is off, about
    /// half the scale twists it.
    #[export]
    pub warp: f32,
    /// What the noise (-1 to 1) is multiplied by: 60 makes hills 60 pixels up
    /// and down.
    #[export]
    pub amplitude: f32,
    /// What is added after amplitude: where the middle of the hills is.
    #[export]
    pub offset: f32,
    /// Stretches held level along x, each (centre x, half width): a cabin's spot.
    /// 1D values only.
    #[export]
    pub flats: Vec<Vec2>,
    /// How many pixels a flat stretch takes to ease back into the hills.
    #[export]
    pub flat_blend: f32,
    /// What it draws: None, Line (the 1D values), Ground (the line filled
    /// below) or Field (the 2D values as cells).
    #[export(enum = "None,Line,Ground,Field")]
    pub preview: NoisePreview,
    /// The area the preview covers, from the node's (0, 0).
    #[export]
    pub preview_size: Vec2,
    /// On: the preview covers the camera's view and follows it, endlessly, instead
    /// of preview_size.
    #[export]
    pub follow_camera: bool,
    /// The preview's detail in pixels: a line point or a field cell every that many.
    #[export]
    pub preview_step: f32,
    /// The line's or the ground's colour; the field's colour at its highest.
    #[export]
    pub color: Color,
    /// The field's colour at its lowest.
    #[export]
    pub low_color: Color,
    #[export]
    pub z: f32,
    /// The seed it drew with last: the scene's `WorldSeed`, read each frame.
    seed: WorldSeed,
    /// The preview's values, made while the game runs (the editor makes
    /// them as it draws).
    cache: Option<(PreviewKey, Vec<f32>)>,
    /// The view the preview follows (`follow_camera`): its corner and size.
    window: Option<(Vec2, Vec2)>,
    /// How many times the preview's values were made: what tests read
    /// to see an unchanged layer is not made again.
    remakes: u64,
}

impl Default for NoiseLayer {
    fn default() -> Self {
        Self {
            name: "NoiseLayer".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            stream: "noise".into(),
            kind: NoiseKind::Gradient,
            feature_size: 200.0,
            octaves: 3,
            lacunarity: 2.0,
            gain: 0.5,
            ridged: false,
            warp: 0.0,
            amplitude: 1.0,
            offset: 0.0,
            flats: Vec::new(),
            flat_blend: 48.0,
            preview: NoisePreview::None,
            preview_size: Vec2::new(640.0, 360.0),
            follow_camera: false,
            preview_step: 8.0,
            color: Color::rgb(0.86, 0.9, 0.96),
            low_color: Color::rgb(0.08, 0.1, 0.16),
            z: 0.0,
            seed: WorldSeed(0),
            cache: None,
            window: None,
            remakes: 0,
        }
    }
}

impl NoiseLayer {
    /// A layer drawing from `stream`, bumps `feature_size` pixels wide.
    pub fn new(stream: &str, feature_size: f32) -> Self {
        Self {
            stream: stream.into(),
            feature_size,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: values span `offset ± amplitude`.
    pub fn ranged(mut self, offset: f32, amplitude: f32) -> Self {
        self.offset = offset;
        self.amplitude = amplitude;
        self
    }

    /// Builder: what the preview draws, over `size` pixels.
    pub fn previewed(mut self, mode: NoisePreview, size: Vec2) -> Self {
        self.preview = mode;
        self.preview_size = size;
        self
    }

    /// The seed it drew with last (the scene's `WorldSeed`).
    pub fn seed(&self) -> WorldSeed {
        self.seed
    }

    /// Draw from `seed` until the next frame reads the scene's again.
    pub fn set_seed(&mut self, seed: WorldSeed) {
        self.seed = seed;
    }

    /// Its settings as the core's.
    pub fn params(&self) -> NoiseParams {
        NoiseParams {
            kind: self.kind,
            scale: f64::from(self.feature_size.max(0.001)),
            octaves: self.octaves.clamp(1, 12),
            lacunarity: f64::from(self.lacunarity),
            gain: f64::from(self.gain),
            ridged: self.ridged,
            warp: f64::from(self.warp),
            amplitude: f64::from(self.amplitude),
            offset: f64::from(self.offset),
        }
    }

    /// The layer made concrete with `seed`.
    pub fn layer(&self, seed: WorldSeed) -> LayerNoise {
        LayerNoise {
            noise: Noise::new(seed.stream(&self.stream), self.params()),
            flats: self
                .flats
                .iter()
                .map(|f| Flat {
                    x: f64::from(f.x),
                    half_width: f64::from(f.y),
                })
                .collect(),
            flat_blend: f64::from(self.flat_blend.max(0.0)),
        }
    }

    /// The 1D value at `x` with its last seed.
    pub fn sample(&self, x: f64) -> f64 {
        self.layer(self.seed).sample1(x)
    }

    /// The 2D value at `(x, y)` with its last seed.
    pub fn sample2(&self, x: f64, y: f64) -> f64 {
        self.layer(self.seed).sample2(x, y)
    }

    /// Reads the scene's seed and the camera, and makes the preview's
    /// values again if they changed.
    fn refresh(&mut self, ctx: &mut NodeContext) {
        self.seed = world_seed(ctx.tree());
        self.window = if self.follow_camera {
            let step = f64::from(self.preview_step.max(1.0));
            Some(window_of(view_range(ctx, self.transform.position, step)))
        } else {
            None
        };
        self.update_cache();
    }

    /// Make the preview's values again if what they show changed.
    fn update_cache(&mut self) -> bool {
        let key = self.preview_key(self.window);
        if self.cache.as_ref().is_some_and(|(k, _)| *k == key) {
            return false;
        }
        let values = self.preview_values(&key);
        self.cache = Some((key, values));
        self.remakes += 1;
        true
    }

    /// The preview in the editor's edit view, where no process runs
    /// (v0.5 G2, ADR-121): drawn with `seed` (the scene's `WorldSeed`)
    /// and, with `follow_camera`, over `view`, the edit view, as a game's
    /// camera would show it. A very
    /// wide view is cut to the part around its centre the preview can
    /// draw quickly. `true` when the values were made again.
    ///
    /// `view` is in world units; like the game's preview, only the node's
    /// own position is taken away, not its parents'.
    pub fn edit_preview(&mut self, seed: WorldSeed, view: Rect) -> bool {
        self.seed = seed;
        self.window = if self.follow_camera {
            let step = self.preview_step.max(1.0);
            let cells = match self.preview {
                NoisePreview::Field => EDIT_FIELD_CELLS,
                _ => EDIT_LINE_POINTS,
            };
            let view = around_centre(view, Vec2::splat(step * cells));
            Some(window_of(snap_range(
                view,
                self.transform.position,
                f64::from(step),
            )))
        } else {
            None
        };
        self.update_cache()
    }

    /// How many times the preview's values were made (tests).
    pub fn preview_remakes(&self) -> u64 {
        self.remakes
    }

    /// A small picture of the layer with `seed`, `cols` × `rows`, over
    /// its preview area from the node's (0, 0): the inspector's
    /// thumbnail (v0.5 G2). A Field preview gives its 2D values, any other
    /// its 1D line.
    pub fn thumbnail(&self, seed: WorldSeed, cols: usize, rows: usize) -> NoiseThumb {
        let layer = self.layer(seed);
        let size = self.preview_size.max(Vec2::splat(1.0));
        let (w, h) = (f64::from(size.x), f64::from(size.y));
        let (cols, rows) = (cols.max(2), rows.max(1));
        if self.preview == NoisePreview::Field {
            let mut values = Vec::with_capacity(cols * rows);
            for r in 0..rows {
                for c in 0..cols {
                    let x = (c as f64 + 0.5) * w / cols as f64;
                    let y = (r as f64 + 0.5) * h / rows as f64;
                    values.push(((layer.noise.raw2(x, y) + 1.0) * 0.5).clamp(0.0, 1.0) as f32);
                }
            }
            return NoiseThumb {
                field: true,
                cols,
                rows,
                values,
            };
        }
        // The line: 0 at offset - amplitude, 1 at offset + amplitude.
        let (lo, span) = (
            f64::from(self.offset - self.amplitude.abs()),
            f64::from(2.0 * self.amplitude.abs()).max(1e-9),
        );
        let values = (0..cols)
            .map(|c| {
                let x = c as f64 * w / (cols - 1) as f64;
                ((layer.sample1(x) - lo) / span).clamp(0.0, 1.0) as f32
            })
            .collect();
        NoiseThumb {
            field: false,
            cols,
            rows,
            values,
        }
    }

    fn preview_key(&self, window: Option<(Vec2, Vec2)>) -> PreviewKey {
        let (origin, size) = window.unwrap_or((Vec2::ZERO, self.preview_size.max(Vec2::ZERO)));
        PreviewKey {
            layer: self.layer(self.seed),
            mode: self.preview,
            origin,
            size,
            step: self.preview_step.max(1.0),
        }
    }

    /// The preview's values: one per line point, or one per field cell.
    fn preview_values(&self, key: &PreviewKey) -> Vec<f32> {
        let step = f64::from(key.step.max(1.0));
        let (ox, oy) = (f64::from(key.origin.x), f64::from(key.origin.y));
        let (w, h) = (f64::from(key.size.x), f64::from(key.size.y));
        match key.mode {
            NoisePreview::None => Vec::new(),
            NoisePreview::Line | NoisePreview::Ground => {
                let n = (w / step).ceil() as usize + 1;
                (0..n)
                    .map(|i| key.layer.sample1(ox + (i as f64 * step).min(w)) as f32)
                    .collect()
            }
            NoisePreview::Field => {
                let (cols, rows) = ((w / step).ceil() as usize, (h / step).ceil() as usize);
                let mut out = Vec::with_capacity(cols * rows);
                for r in 0..rows {
                    for c in 0..cols {
                        let x = ox + (c as f64 + 0.5) * step;
                        let y = oy + (r as f64 + 0.5) * step;
                        out.push(key.layer.noise.raw2(x, y) as f32);
                    }
                }
                out
            }
        }
    }
}

impl Node for NoiseLayer {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.refresh(ctx);
    }
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.refresh(ctx);
    }
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.refresh(ctx);
    }
    fn local_bounds(&self) -> Option<Rect> {
        (self.preview != NoisePreview::None && !self.follow_camera)
            .then(|| Rect::new(0.0, 0.0, self.preview_size.x, self.preview_size.y))
    }

    fn draw(&self, ctx: &mut DrawContext) {
        if self.preview == NoisePreview::None {
            return;
        }
        // Following the camera: the view the last frame's `process` saw
        // (the editor, which runs none, shows `preview_size`).
        let window = self.window.filter(|_| self.follow_camera);
        let key = self.preview_key(window);
        let made;
        let values = match &self.cache {
            Some((k, v)) if *k == key => v,
            _ => {
                made = self.preview_values(&key);
                &made
            }
        };
        let r = ctx.render();
        let (step, o) = (key.step, key.origin);
        let x_at = |i: usize| o.x + (i as f32 * step).min(key.size.x);
        match key.mode {
            NoisePreview::None => {}
            NoisePreview::Line => {
                for (i, w) in values.windows(2).enumerate() {
                    let a = Vec2::new(x_at(i), w[0]);
                    let b = Vec2::new(x_at(i + 1), w[1]);
                    r.draw_line(a, b, 2.0, self.color);
                }
            }
            NoisePreview::Ground => {
                let bottom = o.y + key.size.y;
                let mut tris = Vec::with_capacity(values.len() * 6);
                for (i, w) in values.windows(2).enumerate() {
                    let (x0, x1) = (x_at(i), x_at(i + 1));
                    let (a, b) = (Vec2::new(x0, w[0]), Vec2::new(x1, w[1]));
                    let (c, d) = (Vec2::new(x1, bottom), Vec2::new(x0, bottom));
                    for p in [a, b, c, a, c, d] {
                        tris.push(ColorVertex::new(p, self.color));
                    }
                }
                r.draw_triangles(&tris);
            }
            NoisePreview::Field => {
                let cols = (key.size.x / step).ceil().max(1.0) as usize;
                let (lo, hi) = (self.low_color, self.color);
                for (i, v) in values.iter().enumerate() {
                    let (c, row) = (i % cols, i / cols);
                    let t = ((v + 1.0) * 0.5).clamp(0.0, 1.0);
                    let col = Color::new(
                        lo.r + (hi.r - lo.r) * t,
                        lo.g + (hi.g - lo.g) * t,
                        lo.b + (hi.b - lo.b) * t,
                        lo.a + (hi.a - lo.a) * t,
                    );
                    let at = Vec2::new(o.x + c as f32 * step, o.y + row as f32 * step);
                    r.draw_rect(Rect::new(at.x, at.y, step, step), col);
                }
            }
        }
    }
}

/// The part of the world the camera shows this frame, in the space of a
/// node placed at `at` (its parents' places not counted), widened out to
/// whole `step`s so it changes only when the view crosses one.
fn view_range(ctx: &mut NodeContext, at: Vec2, step: f64) -> Span2 {
    let view = ctx.viewport();
    // The camera this frame shows: a Camera2D's view, else the renderer's.
    let cam = match ctx.tree().view() {
        Some(v) => v.camera(Vec2::new(view.w, view.h)),
        None => ctx.camera(),
    };
    let zoom = cam.zoom.max(f32::MIN_POSITIVE);
    let shown = Rect::new(cam.offset.x, cam.offset.y, view.w / zoom, view.h / zoom);
    snap_range(shown, at, step)
}

/// The part of the world `view` shows, in the space of a node placed at
/// `at`, widened out to whole `step`s (see [`view_range`]).
fn snap_range(view: Rect, at: Vec2, step: f64) -> Span2 {
    let (left, right) = (view.x - at.x, view.x + view.w - at.x);
    let (top, bottom) = (view.y - at.y, view.y + view.h - at.y);
    let down = |v: f32| (f64::from(v) / step).floor() * step;
    let up = |v: f32| (f64::from(v) / step).ceil() * step;
    ((down(left), down(top)), (up(right), up(bottom)))
}

/// `view`, cut to at most `max` around its centre.
fn around_centre(view: Rect, max: Vec2) -> Rect {
    let size = Vec2::new(view.w.min(max.x), view.h.min(max.y));
    let centre = Vec2::new(view.x + view.w * 0.5, view.y + view.h * 0.5);
    Rect::new(
        centre.x - size.x * 0.5,
        centre.y - size.y * 0.5,
        size.x,
        size.y,
    )
}

/// A range as a corner and a size.
fn window_of(((x0, y0), (x1, y1)): Span2) -> (Vec2, Vec2) {
    (
        Vec2::new(x0 as f32, y0 as f32),
        Vec2::new((x1 - x0) as f32, (y1 - y0) as f32),
    )
}

/// How a [`ScatterKind`]'s points are drawn by its `Scatter2D`'s preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScatterMarker {
    /// Not drawn.
    None,
    /// A dot `size.x` wide.
    #[default]
    Dot,
    /// A trunk and a crown, `size.x` wide and up to `size.y` tall, taller with age.
    Tree,
    /// A low block `size` big, sitting on the point.
    Rock,
}

impl VariantValue for ScatterMarker {
    fn to_variant(&self) -> Variant {
        Variant::String(
            match self {
                Self::None => "None",
                Self::Dot => "Dot",
                Self::Tree => "Tree",
                Self::Rock => "Rock",
            }
            .into(),
        )
    }
    fn from_variant(v: &Variant) -> Option<Self> {
        Some(match v.as_str()? {
            "None" => Self::None,
            "Dot" => Self::Dot,
            "Tree" => Self::Tree,
            "Rock" => Self::Rock,
            _ => return None,
        })
    }
}

/// A span saved as `(min, max)`.
fn span(v: Vec2) -> Span {
    Span::new(f64::from(v.x), f64::from(v.y))
}

/// Allows everything a span can say.
const WIDE: Vec2 = Vec2::new(-1.0e6, 1.0e6);

/// One kind of thing a `Scatter2D` places (birch, pine, a rock), under it.
/// A spot keeps the kinds whose ranges it fits (each range is
/// `(min, max)`), picks one by `weight`, and keeps `radius` pixels from
/// every other point. The kind's name is the node's name.
#[derive(Node, Debug, Clone)]
#[class_name = "ScatterKind"]
pub struct ScatterKind {
    name: String,
    /// The space it keeps around itself, in pixels: no other point stands closer.
    #[export]
    pub radius: f32,
    /// How often it is chosen among the kinds allowed at a spot. 0 turns it off.
    #[export]
    pub weight: f32,
    /// The ground's y it may stand at (min, max), in pixels, down positive.
    #[export]
    pub height: Vec2,
    /// How steep the ground may be (min, max): 0 is flat, 1 is 45°.
    #[export]
    pub slope: Vec2,
    /// How much higher than the ground around it (min, max), in pixels: above 0 a
    /// crest, below 0 a sheltered hollow.
    #[export]
    pub relief: Vec2,
    /// How far below the ground (min, max), in pixels: Area scatters only.
    #[export]
    pub depth: Vec2,
    /// A NoiseLayer (a path from this node) whose value must fall in mask_range:
    /// dry ground, a clearing. Empty: no mask.
    #[export]
    pub mask: String,
    /// The mask's allowed values (min, max).
    #[export]
    pub mask_range: Vec2,
    /// The ages it is drawn with (min, max), in the game's own unit (years).
    #[export]
    pub age: Vec2,
    /// How ages spread: 1 evenly, 2 or more mostly young (a natural forest), below
    /// 1 mostly old.
    #[export]
    pub age_bias: f32,
    /// How its points are drawn when the scatter previews: None, Dot, Tree or Rock.
    #[export(enum = "None,Dot,Tree,Rock")]
    pub marker: ScatterMarker,
    /// The marker's colour.
    #[export]
    pub color: Color,
    /// The marker's size in pixels: a Tree's width and its height at the oldest age.
    #[export]
    pub size: Vec2,
}

impl Default for ScatterKind {
    fn default() -> Self {
        Self {
            name: "ScatterKind".into(),
            radius: 32.0,
            weight: 1.0,
            height: WIDE,
            slope: Vec2::new(0.0, 100.0),
            relief: WIDE,
            depth: WIDE,
            mask: String::new(),
            mask_range: Vec2::new(-1.0e6, 1.0e6),
            age: Vec2::ZERO,
            age_bias: 1.0,
            marker: ScatterMarker::Dot,
            color: Color::rgb(0.4, 0.75, 0.45),
            size: Vec2::new(8.0, 32.0),
        }
    }
}

impl ScatterKind {
    pub fn new(name: &str, radius: f32) -> Self {
        Self {
            name: name.into(),
            radius,
            ..Self::default()
        }
    }

    /// Its rule for the core scatter, with its mask made concrete.
    pub fn rule(&self, mask: Option<Noise>) -> KindRule {
        KindRule {
            name: self.name.clone(),
            radius: f64::from(self.radius.max(0.0)),
            weight: f64::from(self.weight),
            height: span(self.height),
            slope: span(self.slope),
            relief: span(self.relief),
            depth: span(self.depth),
            mask: mask.map(|n| (n, span(self.mask_range))),
            age: span(self.age),
            age_bias: f64::from(self.age_bias),
        }
    }
}

impl Node for ScatterKind {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
}

/// A scatter made concrete: its rules and the ground it stands on.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterSetup {
    pub scatter: Scatter,
    pub ground: Option<LayerNoise>,
}

impl ScatterSetup {
    /// The points in `from..to` (see [`Scatter::points`]).
    pub fn points(&self, from: (f64, f64), to: (f64, f64)) -> Vec<Point> {
        match &self.ground {
            Some(g) => self.scatter.points(from, to, Some(&|x| g.sample1(x))),
            None => self.scatter.points(from, to, None),
        }
    }

    /// The points that fall on a `ChunkedTileMap` chunk's cells (wave 3),
    /// `cell_size` the map's: inside its columns and its rows, so each
    /// point belongs to exactly one chunk, made alone. For a chunk
    /// generator or a `chunk_needed` handler to place things.
    pub fn chunk_points(&self, request: &crate::ChunkRequest, cell_size: Vec2) -> Vec<Point> {
        let r = request.rect;
        let (cw, ch) = (f64::from(cell_size.x), f64::from(cell_size.y));
        let from = (r.x as f64 * cw, r.y as f64 * ch);
        let to = ((r.x + r.w) as f64 * cw, (r.y + r.h) as f64 * ch);
        self.points(from, to)
            .into_iter()
            .filter(|p| p.x >= from.0 && p.x < to.0 && p.y >= from.1 && p.y < to.1)
            .collect()
    }
}

/// The setup of the `Scatter2D` at `id` in `tree`: its `ScatterKind`
/// children in order, its ground and masks, with the scene's seed.
pub fn scatter_setup(tree: &NodeTree, id: NodeId) -> Option<ScatterSetup> {
    setup_from(tree.get_as::<Scatter2D>(id)?, tree, id)
}

/// A box, `(from, to)`, in world units.
type Span2 = ((f64, f64), (f64, f64));

/// What a kind's marker needs, read when the points are made.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    marker: ScatterMarker,
    color: Color,
    size: Vec2,
    oldest: f32,
}

/// Places things by rules: trees by species, rocks, bushes, ore. Its
/// `ScatterKind` children say what may stand where and how far apart;
/// its `ground` (a `NoiseLayer`'s 1D values) is the surface they stand on.
/// Line scatters along x on the ground; Area anywhere in a box (stones in
/// the soil, with each kind's depth).
///
/// The same seed always places the same points, and any stretch of the
/// world gives the points the whole world would there: an endless world
/// asks for each new chunk as it comes (`scatter:points(x0, x1)` from a
/// script) and the chunks meet without seams. `preview` draws its
/// points over `region` (from the node's (0, 0)), or around the camera
/// with `follow_camera`, while the game runs.
#[derive(Node, Debug, Clone)]
#[class_name = "Scatter2D"]
pub struct Scatter2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: the preview is hidden with everything under it.
    #[export]
    pub visible: bool,
    /// The name of its random stream: scatters with different names never place
    /// alike.
    #[export]
    pub stream: String,
    /// Line: along x, on the ground. Area: anywhere in the region.
    #[export(enum = "Line,Area")]
    pub mode: ScatterMode,
    /// A NoiseLayer (a path from this node) whose 1D values are the ground's y.
    /// Empty: flat ground at y 0.
    #[export]
    pub ground: String,
    /// The area the preview fills, from the node's (0, 0): a Line uses its width.
    #[export]
    pub region: Vec2,
    /// On: the preview fills the camera's view and follows it, endlessly.
    #[export]
    pub follow_camera: bool,
    /// Candidate spots per cell, 1 to 16: more pack the points closer.
    #[export]
    pub tries: u32,
    /// The candidate grid's cell, in pixels. 0 uses the smallest kind radius.
    #[export]
    pub cell: f32,
    /// How far each side the ground is compared with for a kind's relief, in pixels.
    #[export]
    pub relief_reach: f32,
    /// How far each side the ground's slope is measured, in pixels.
    #[export]
    pub slope_step: f32,
    /// Stretches of x where nothing is placed, each (from, to): the cabin, a path.
    #[export]
    pub keep_out: Vec<Vec2>,
    /// On: its points are drawn with their kinds' markers.
    #[export]
    pub preview: bool,
    /// On: tinted bands show where each kind may stand (its rules and mask), in
    /// its marker's colour under the ground, and the keep-out ranges in red. To
    /// tune by eye.
    #[export]
    pub preview_rules: bool,
    #[export]
    pub z: f32,
    /// What the points were made from: the setup, the range and whether
    /// the rule bands were asked for.
    made: Option<(ScatterSetup, Span2, bool)>,
    points: Vec<Point>,
    looks: Vec<Look>,
    /// The rule overlay's samples (`preview_rules`).
    bands: Vec<Band>,
    /// How many times the points were made (tests).
    remakes: u64,
    /// The points by chunk of `FOLLOW_STEP` (each with its range, cut
    /// to the range shown), for `chunk_setup`: a pan makes only the
    /// chunks it brings in.
    chunks: HashMap<(i64, i64), (Span2, Vec<Point>)>,
    chunk_setup: Option<ScatterSetup>,
    /// Chunks of an older setup, drawn until theirs are made again (the
    /// editor makes as many as fit in a frame while a slider is dragged).
    stale: HashMap<(i64, i64), (Span2, Vec<Point>)>,
    /// Some chunks are still to make.
    pending: bool,
    /// How many chunks were made (tests).
    chunks_made: u64,
}

/// One sample of the rule overlay: a spot, the ground there, which kinds
/// may stand there and whether a keep-out covers it. A Line scatter's
/// samples run along x; an Area's are cells of `BAND_CELLS` a side.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    x: f32,
    y: f32,
    ground: f32,
    kinds: u32,
    kept_out: bool,
}

/// The most samples along a Line scatter's rule overlay.
const BAND_SAMPLES: f64 = 1024.0;
/// The most cells a side of an Area scatter's rule overlay.
const BAND_CELLS: f64 = 64.0;
/// The height of one kind's band under the ground, in pixels.
const BAND_H: f32 = 5.0;

impl Default for Scatter2D {
    fn default() -> Self {
        Self {
            name: "Scatter2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            stream: "scatter".into(),
            mode: ScatterMode::Line,
            ground: String::new(),
            region: Vec2::new(640.0, 360.0),
            follow_camera: false,
            tries: 4,
            cell: 0.0,
            relief_reach: 96.0,
            slope_step: 4.0,
            keep_out: Vec::new(),
            preview: true,
            preview_rules: false,
            z: 0.0,
            made: None,
            points: Vec::new(),
            looks: Vec::new(),
            bands: Vec::new(),
            remakes: 0,
            chunks: HashMap::new(),
            chunk_setup: None,
            stale: HashMap::new(),
            pending: false,
            chunks_made: 0,
        }
    }
}

/// The width of a follow-camera preview's steps: it remakes its points
/// only when the view crosses one.
const FOLLOW_STEP: f64 = 256.0;

impl Scatter2D {
    pub fn new(stream: &str) -> Self {
        Self {
            stream: stream.into(),
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: stand on the `NoiseLayer` at `path`.
    pub fn on_ground(mut self, path: &str) -> Self {
        self.ground = path.into();
        self
    }

    /// Its setup, as [`scatter_setup`], for a node lent out of `tree` at
    /// `id` (a script running on it): its own settings from `self`.
    pub fn setup(&self, tree: &NodeTree, id: NodeId) -> Option<ScatterSetup> {
        setup_from(self, tree, id)
    }

    /// The points the preview made last (in the node's own space).
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// The rule overlay: each kind's band where it may stand, keep-outs
    /// in red (`preview_rules`).
    fn draw_bands(&self, ctx: &mut DrawContext) {
        let Some((_, ((_, y0), (_, y1)), _)) = &self.made else {
            return;
        };
        let (y0, y1) = (*y0 as f32, *y1 as f32);
        let tint = |c: Color, a: f32| Color::new(c.r, c.g, c.b, a);
        let red = Color::new(0.95, 0.25, 0.2, 0.28);
        let mut tris: Vec<ColorVertex> = Vec::new();
        // From x0 to x1: its top from (x0, top.0) to (x1, top.1), as tall
        // as `h` (a band following the ground, or a box).
        let mut quad = |x0: f32, x1: f32, top: (f32, f32), h: f32, c: Color| {
            let (a, b) = (Vec2::new(x0, top.0), Vec2::new(x1, top.1));
            let (cc, d) = (Vec2::new(x1, top.1 + h), Vec2::new(x0, top.0 + h));
            for p in [a, b, cc, a, cc, d] {
                tris.push(ColorVertex::new(p, c));
            }
        };
        match self.mode {
            ScatterMode::Line => {
                for w in self.bands.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if a.kept_out {
                        quad(a.x, b.x, (y0, y0), y1 - y0, red);
                        continue;
                    }
                    for (i, look) in self.looks.iter().enumerate().take(32) {
                        if a.kinds & (1 << i) != 0 {
                            let down = 2.0 + i as f32 * BAND_H;
                            let top = (a.ground + down, b.ground + down);
                            quad(a.x, b.x, top, BAND_H - 1.0, tint(look.color, 0.7));
                        }
                    }
                }
            }
            ScatterMode::Area => {
                let step = match self.bands.as_slice() {
                    [a, b, ..] if b.x > a.x => b.x - a.x,
                    _ => return,
                };
                for b in &self.bands {
                    let c = if b.kept_out {
                        red
                    } else if let Some(look) = (0..self.looks.len().min(32))
                        .find(|i| b.kinds & (1 << i) != 0)
                        .and_then(|i| self.looks.get(i))
                    {
                        tint(look.color, 0.25)
                    } else {
                        continue;
                    };
                    quad(b.x, b.x + step, (b.y, b.y), step, c);
                }
            }
        }
        if !tris.is_empty() {
            ctx.render().draw_triangles(&tris);
        }
    }

    /// How many times the points were made (tests).
    pub fn preview_remakes(&self) -> u64 {
        self.remakes
    }

    /// How many chunks of points were made (tests): a pan makes only the
    /// new ones.
    pub fn chunks_made(&self) -> u64 {
        self.chunks_made
    }

    /// Some of its chunks are still to be made (a preview cut short by
    /// the editor's frame budget); the next call goes on.
    pub fn preview_pending(&self) -> bool {
        self.pending
    }

    /// The range the preview covers now.
    fn range(&self, ctx: &mut NodeContext) -> Span2 {
        if self.follow_camera {
            view_range(ctx, self.transform.position, FOLLOW_STEP)
        } else {
            self.region_range()
        }
    }

    fn region_range(&self) -> Span2 {
        (
            (0.0, 0.0),
            (f64::from(self.region.x), f64::from(self.region.y)),
        )
    }

    fn remake(&mut self, ctx: &mut NodeContext) {
        let id = ctx.current_id();
        let range = self.range(ctx);
        let tree = ctx.tree();
        let looks = looks_of(tree, id);
        let Some(setup) = setup_from(self, tree, id) else {
            return;
        };
        self.update(setup, range, looks, &|| false);
    }

    /// Make the points (and the rule bands) again if their setup or
    /// range changed; `true` when they were.
    fn update(
        &mut self,
        setup: ScatterSetup,
        range: Span2,
        looks: Vec<Look>,
        out_of_time: &dyn Fn() -> bool,
    ) -> bool {
        self.looks = looks;
        let rules = self.preview_rules;
        let same = |made: &Option<(ScatterSetup, Span2, bool)>| {
            made.as_ref()
                .is_some_and(|(s, r, b)| *s == setup && *r == range && *b == rules)
        };
        if same(&self.made) && !self.pending {
            return false;
        }
        // Another setup: what was made is kept on screen, by chunk, until
        // each chunk is made again.
        if self.chunk_setup.as_ref() != Some(&setup) {
            for (k, v) in self.chunks.drain() {
                self.stale.insert(k, v);
            }
            self.chunk_setup = Some(setup.clone());
        }
        let mode = setup.scatter.mode;
        let wanted = chunks_of(range, mode);
        let keep: std::collections::HashSet<(i64, i64)> = wanted.iter().map(|(k, _)| *k).collect();
        self.chunks
            .retain(|k, (r, _)| keep.contains(k) && wanted.iter().any(|(w, wr)| w == k && wr == r));
        self.stale.retain(|k, _| keep.contains(k));
        let mut made_any = false;
        let mut pending = false;
        for (key, r) in &wanted {
            if self.chunks.contains_key(key) {
                continue;
            }
            if made_any && out_of_time() {
                pending = true;
                continue;
            }
            let points = setup.points(r.0, r.1);
            self.chunks.insert(*key, (*r, points));
            self.chunks_made += 1;
            made_any = true;
        }
        let mut points: Vec<Point> = Vec::new();
        for (key, _) in &wanted {
            if let Some((_, p)) = self.chunks.get(key).or_else(|| self.stale.get(key)) {
                points.extend_from_slice(p);
            }
        }
        // The order the whole range gives.
        match mode {
            ScatterMode::Line => points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.id.cmp(&b.id))),
            ScatterMode::Area => points.sort_by(|a, b| {
                a.y.total_cmp(&b.y)
                    .then(a.x.total_cmp(&b.x))
                    .then(a.id.cmp(&b.id))
            }),
        }
        self.points = points;
        if !pending {
            self.stale.clear();
        }
        self.pending = pending;
        if !same(&self.made) || !pending {
            self.bands = if rules {
                bands_of(&setup, range)
            } else {
                Vec::new()
            };
        }
        self.made = Some((setup, range, rules));
        self.remakes += 1;
        true
    }
}

/// What each `ScatterKind` under `id` is drawn with, in order.
fn looks_of(tree: &NodeTree, id: NodeId) -> Vec<Look> {
    tree.children(id)
        .iter()
        .filter_map(|&k| tree.get_as::<ScatterKind>(k))
        .map(|k| Look {
            marker: k.marker,
            color: k.color,
            size: k.size,
            oldest: k.age.y.max(k.age.x),
        })
        .collect()
}

/// The chunks of `FOLLOW_STEP` covering `range`, each cut to it, nearest
/// the middle first. A Line scatter's chunks run along x only.
fn chunks_of(((x0, y0), (x1, y1)): Span2, mode: ScatterMode) -> Vec<((i64, i64), Span2)> {
    let s = FOLLOW_STEP;
    let cells = |a: f64, b: f64| {
        let (lo, hi) = ((a / s).floor() as i64, (b / s).ceil() as i64);
        lo..hi.max(lo + 1)
    };
    let rows = match mode {
        ScatterMode::Line => 0..1,
        ScatterMode::Area => cells(y0, y1),
    };
    let mut out = Vec::new();
    for cy in rows {
        for cx in cells(x0, x1) {
            let (ax, bx) = ((cx as f64 * s).max(x0), ((cx + 1) as f64 * s).min(x1));
            let (ay, by) = match mode {
                ScatterMode::Line => (0.0, 0.0),
                ScatterMode::Area => ((cy as f64 * s).max(y0), ((cy + 1) as f64 * s).min(y1)),
            };
            if bx > ax && (mode == ScatterMode::Line || by > ay) {
                out.push(((cx, cy), ((ax, ay), (bx, by))));
            }
        }
    }
    let (mx, my) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let far = |r: &Span2| {
        let (cx, cy) = ((r.0.0 + r.1.0) * 0.5, (r.0.1 + r.1.1) * 0.5);
        (cx - mx).abs()
            + if mode == ScatterMode::Area {
                (cy - my).abs()
            } else {
                0.0
            }
    };
    out.sort_by(|a, b| far(&a.1).total_cmp(&far(&b.1)).then(a.0.cmp(&b.0)));
    out
}

/// The rule overlay's samples over `range`.
fn bands_of(setup: &ScatterSetup, ((x0, y0), (x1, y1)): Span2) -> Vec<Band> {
    let ground = setup.ground.as_ref();
    let surface = |x: f64| ground.map_or(0.0, |g| g.sample1(x));
    let s: &dyn Fn(f64) -> f64 = &surface;
    let band = |x: f64, y: f64| {
        let a = setup.scatter.allowed_at(x, y, Some(s));
        Band {
            x: x as f32,
            y: y as f32,
            ground: a.ground as f32,
            kinds: a.kinds,
            kept_out: a.kept_out,
        }
    };
    let (w, h) = ((x1 - x0).max(0.0), (y1 - y0).max(0.0));
    match setup.scatter.mode {
        ScatterMode::Line => {
            let step = (w / BAND_SAMPLES).max(4.0);
            let n = (w / step).ceil() as usize;
            (0..=n)
                .map(|i| band((x0 + i as f64 * step).min(x1), 0.0))
                .collect()
        }
        ScatterMode::Area => {
            let step = (w.max(h) / BAND_CELLS).max(8.0);
            let (cols, rows) = ((w / step).ceil() as usize, (h / step).ceil() as usize);
            let mut out = Vec::with_capacity(cols * rows);
            for r in 0..rows {
                for c in 0..cols {
                    out.push(band(x0 + c as f64 * step, y0 + r as f64 * step));
                }
            }
            out
        }
    }
}

/// Make every procedural preview in `tree` for the editor's edit view,
/// where no process runs (v0.5 G2, ADR-121): each `NoiseLayer` draws
/// with the scene's `WorldSeed`, and each `Scatter2D` makes its points
/// (and rule bands) on its ground, over its `region` or, following the
/// camera, over `view` (the edit view, in world units) as a game's camera
/// showing it would (like a game's, only the node's own position is
/// taken away, not its parents'). Nothing is made again unless a setting, the seed or
/// the view (past a step) changed. Returns how many previews were made
/// again.
pub fn preview_procgen(tree: &mut NodeTree, view: Rect) -> usize {
    let seed = world_seed(tree);
    let mut layers = Vec::new();
    let mut scatters = Vec::new();
    for (id, node) in tree.iter() {
        let any = node.as_any();
        if any.is::<NoiseLayer>() {
            layers.push(id);
        } else if any.is::<Scatter2D>() {
            scatters.push(id);
        }
    }
    preview_procgen_of(tree, seed, view, &layers, &scatters, &|| false)
}

/// [`preview_procgen`] for the layers and scatters already found. A
/// scatter makes its chunks nearest the middle first and, once
/// `out_of_time()` says so, leaves the rest for the next call, showing
/// the chunks it made before for them meanwhile (at least one chunk is
/// made each call): the editor keeps a slider drag within a frame.
pub fn preview_procgen_of(
    tree: &mut NodeTree,
    seed: WorldSeed,
    view: Rect,
    layers: &[NodeId],
    scatters: &[NodeId],
    out_of_time: &dyn Fn() -> bool,
) -> usize {
    let mut made = 0;
    for &id in layers {
        if let Some(layer) = tree.get_as_mut::<NoiseLayer>(id) {
            made += usize::from(layer.edit_preview(seed, view));
        }
    }
    for &id in scatters {
        let Some(node) = tree.get_as::<Scatter2D>(id) else {
            continue;
        };
        let range = if node.follow_camera {
            let view = around_centre(view, Vec2::splat(EDIT_SCATTER_SPAN));
            snap_range(view, node.transform.position, FOLLOW_STEP)
        } else {
            node.region_range()
        };
        let looks = looks_of(tree, id);
        let Some(setup) = setup_from(node, tree, id) else {
            continue;
        };
        if let Some(node) = tree.get_as_mut::<Scatter2D>(id) {
            made += usize::from(node.update(setup, range, looks, out_of_time));
        }
    }
    made
}

/// The setup of `node`, whose place in `tree` is `id`: it may be checked
/// out of the tree (running), so its settings come from `node` and its
/// children, ground and masks from the tree.
fn setup_from(node: &Scatter2D, tree: &NodeTree, id: NodeId) -> Option<ScatterSetup> {
    let seed = world_seed(tree);
    let layer_at = |from: NodeId, path: &str| {
        if path.is_empty() {
            return None;
        }
        let at = tree.find(from, path)?;
        tree.get_as::<NoiseLayer>(at).map(|l| l.layer(seed))
    };
    let kinds = tree
        .children(id)
        .iter()
        .filter_map(|&k| {
            let kind = tree.get_as::<ScatterKind>(k)?;
            Some(kind.rule(layer_at(k, &kind.mask).map(|l| l.noise)))
        })
        .collect();
    let mut scatter = Scatter::new(seed.stream(&node.stream), kinds);
    scatter.mode = node.mode;
    scatter.tries = node.tries.clamp(1, 16);
    scatter.cell = f64::from(node.cell.max(0.0));
    scatter.relief_reach = f64::from(node.relief_reach.max(0.0));
    scatter.slope_step = f64::from(node.slope_step.max(0.01));
    scatter.keep_out = node
        .keep_out
        .iter()
        .map(|r| (f64::from(r.x), -1.0e12, f64::from(r.y), 1.0e12))
        .collect();
    Some(ScatterSetup {
        scatter,
        ground: layer_at(id, &node.ground),
    })
}

impl Node for Scatter2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.remake(ctx);
    }
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.remake(ctx);
    }
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.remake(ctx);
    }
    fn local_bounds(&self) -> Option<Rect> {
        (!self.follow_camera).then(|| Rect::new(0.0, 0.0, self.region.x, self.region.y))
    }

    fn draw(&self, ctx: &mut DrawContext) {
        if self.preview_rules {
            self.draw_bands(ctx);
        }
        if !self.preview {
            return;
        }
        let r = ctx.render();
        for p in &self.points {
            let Some(look) = self.looks.get(p.kind) else {
                continue;
            };
            let at = Vec2::new(p.x as f32, p.y as f32);
            let size = look.size.max(Vec2::splat(1.0));
            match look.marker {
                ScatterMarker::None => {}
                ScatterMarker::Dot => r.draw_circle(at, size.x * 0.5, look.color),
                ScatterMarker::Rock => r.draw_rect(
                    Rect::new(at.x - size.x * 0.5, at.y - size.y, size.x, size.y),
                    look.color,
                ),
                ScatterMarker::Tree => {
                    let grown = if look.oldest > 0.0 {
                        (p.age as f32 / look.oldest).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let h = size.y * (0.25 + 0.75 * grown);
                    let w = size.x * (0.4 + 0.6 * grown);
                    let trunk = (w * 0.18).max(1.0);
                    let bark = Color::new(
                        look.color.r * 0.45,
                        look.color.g * 0.4,
                        look.color.b * 0.35,
                        look.color.a,
                    );
                    let stem = h * 0.45;
                    r.draw_rect(
                        Rect::new(at.x - trunk * 0.5, at.y - stem, trunk, stem),
                        bark,
                    );
                    let crown = at.y - h * 0.3;
                    r.draw_triangle(
                        Vec2::new(at.x - w * 0.5, crown),
                        Vec2::new(at.x + w * 0.5, crown),
                        Vec2::new(at.x, at.y - h),
                        look.color,
                    );
                }
            }
        }
    }
}

/// A side-view ground for a `ChunkedTileMap` from a 1D noise (v0.5 wave
/// 3): each column's top is the noise at its middle (in pixels), and the
/// cells under it take `layers` in turn, each `(thickness in pixels,
/// symbol)`; the last one goes down forever. Above the top stays empty.
///
/// ```ignore
/// let hills = layer.layer(world_seed(tree)); // a NoiseLayer's noise
/// map.set_generator(Arc::new(NoiseGround::new(hills, map.cell_size)
///     .with_layer(16.0, 's').with_layer(48.0, 'd').with_layer(0.0, '#')));
/// ```
///
/// It reads world pixels from absolute cells, so an origin rebase changes
/// nothing, and the same noise gives the same chunk every time.
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseGround {
    pub height: LayerNoise,
    pub cell_size: Vec2,
    pub layers: Vec<(f32, char)>,
}

impl NoiseGround {
    pub fn new(height: LayerNoise, cell_size: Vec2) -> Self {
        Self {
            height,
            cell_size,
            layers: Vec::new(),
        }
    }

    /// One more layer under the last: `thickness` pixels of `symbol`.
    pub fn with_layer(mut self, thickness: f32, symbol: char) -> Self {
        self.layers.push((thickness, symbol));
        self
    }

    /// The ground's top at world x (pixels): the column's noise.
    pub fn top_at(&self, x: f64) -> f64 {
        self.height.sample1(x)
    }

    /// The symbol at cell (`col`, `row`), `None` for air.
    pub fn cell(&self, col: i64, row: i64) -> Option<char> {
        let (cw, ch) = (f64::from(self.cell_size.x), f64::from(self.cell_size.y));
        let top = self.top_at((col as f64 + 0.5) * cw);
        let depth = (row as f64 + 0.5) * ch - top;
        if depth < 0.0 {
            return None;
        }
        let mut below = 0.0;
        for (i, &(thickness, symbol)) in self.layers.iter().enumerate() {
            below += f64::from(thickness.max(0.0));
            if depth < below || i + 1 == self.layers.len() {
                return Some(symbol);
            }
        }
        None
    }
}

impl crate::ChunkGenerator for NoiseGround {
    fn generate(&self, request: &crate::ChunkRequest, out: &mut crate::ChunkBuffer<'_>) {
        let r = request.rect;
        for col in r.x..r.x + r.w {
            // Runs of one symbol down the column, one fill each.
            let mut start = r.y;
            let mut current = self.cell(col, r.y);
            for row in r.y + 1..=r.y + r.h {
                let next = if row < r.y + r.h {
                    self.cell(col, row)
                } else {
                    None
                };
                if row == r.y + r.h || next != current {
                    if current.is_some() {
                        out.fill_rect(col, start, 1, row - start, current);
                    }
                    start = row;
                    current = next;
                }
            }
        }
    }
}
