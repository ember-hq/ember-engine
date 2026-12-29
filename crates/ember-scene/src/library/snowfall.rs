//! `Snowfall2D` (v0.5 W1, ADR-125): endless snow in layers of depth.

use crate::material::set_material_param;
use crate::{DrawContext, Node, NodeContext, SurfaceLayer2D};
use ember_core::hash::hash_u32;
use ember_core::math::Rect;
use ember_core::{Color, Variant};
use ember_macros::Node;
use ember_servers::ColorVertex;
use glam::Vec2;

/// The most layers of depth.
pub const MAX_SNOW_LAYERS: usize = 4;

/// The most flakes drawn per layer in one frame, however far the camera
/// pulls back.
pub const MAX_FLAKES_PER_LAYER: usize = 3000;

/// The side of the square a layer's flakes repeat in, in world pixels,
/// for the nearest layer; farther ones use a little more, so the layers'
/// repeats never line up.
const TILE: f32 = 256.0;

/// Snow falling everywhere the camera looks, in `layers` of depth: far
/// flakes small, faint and slow, scrolling slower than the world (as a
/// `ParallaxLayer` far behind), near ones big, bright and fast, scrolling
/// faster. The wind (a `WindZone2D`) carries it by `wind_factor`.
///
/// `intensity` goes from 0 (none) through light snow to 1 (a blizzard):
/// more flakes, falling and drifting faster by `storm_speed`. The flakes
/// shown follow it over `blend_seconds`, adding or taking flakes one by
/// one, so it never pops. With `fog` naming a `ScreenEffect` (a
/// `whiteout` pass), its `amount` rises from 0 at `fog_from` to `fog_max`
/// at intensity 1: the blizzard's whiteout.
///
/// With `surface` naming a `SurfaceLayer2D`, the snow also settles on
/// the ground: `surface_rate` × intensity² pixels a second (light snow,
/// 0.3, a tenth of a blizzard's rate), drifted by the wind across the
/// layer's chunks by `drift`: deeper on the lee side of rises, thinner
/// on slopes facing the wind (`SurfaceLayer2D::fall_drifted`).
///
/// The flakes repeat in squares that tile the view, so the snow follows
/// the camera without end and costs the same anywhere; nothing is kept per
/// flake. The same `seed` falls the same way every run.
#[derive(Node, Debug, Clone)]
#[class_name = "Snowfall2D"]
pub struct Snowfall2D {
    name: String,
    /// How hard it snows: 0 none, around 0.3 light snow, 1 a blizzard.
    #[export]
    pub intensity: f32,
    /// How many seconds the snow takes to follow a change of intensity. 0: at
    /// once.
    #[export]
    pub blend_seconds: f32,
    /// How many layers of depth, 1 to 4.
    #[export]
    pub layers: u32,
    /// Flakes in each layer per 100 × 100 pixels, at intensity 1.
    #[export]
    pub density: f32,
    /// How fast the nearest flakes fall, in pixels a second. Far ones fall
    /// slower.
    #[export]
    pub fall_speed: f32,
    /// The nearest flakes' size, in pixels. The farthest are 1 pixel.
    #[export]
    pub flake_size: f32,
    /// How far each flake sways from side to side as it falls, in pixels.
    #[export]
    pub wobble: f32,
    /// How fast the nearest layer scrolls compared with the world: above 1
    /// it rushes past in front.
    #[export]
    pub near_scroll: f32,
    /// How fast the farthest layer scrolls compared with the world: below 1
    /// it is far behind.
    #[export]
    pub far_scroll: f32,
    /// The nearest flakes' colour.
    #[export]
    pub color: Color,
    /// The farthest flakes' colour: fainter, as seen through the snow.
    #[export]
    pub far_color: Color,
    /// How much the scene's wind carries the snow. 0: it falls straight.
    #[export]
    pub wind_factor: f32,
    /// How much faster it falls and drifts in a blizzard: at intensity 1 its
    /// speeds are this much more (1 doubles them).
    #[export]
    pub storm_speed: f32,
    /// A ScreenEffect (a whiteout pass) whose amount follows the intensity, as
    /// a path from this node. Empty: none.
    #[export]
    pub fog: String,
    /// The intensity where the fog starts.
    #[export]
    pub fog_from: f32,
    /// The fog's amount at intensity 1.
    #[export]
    pub fog_max: f32,
    /// A SurfaceLayer2D the snow settles on, as a path from this node.
    /// Empty: none.
    #[export]
    pub surface: String,
    /// How fast it settles on `surface` in a blizzard, in pixels a
    /// second; at intensity `i` it is this × i² (light snow is slow).
    #[export]
    pub surface_rate: f32,
    /// How strongly the wind drifts the settling snow (0 to 1): 0 lays
    /// it evenly, 1 piles it on the lee side of rises in a strong wind.
    #[export]
    pub drift: f32,
    /// Picks where the flakes are. The same seed falls the same way.
    #[export]
    pub seed: u32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    /// The intensity shown now, moving to `intensity`.
    shown: f32,
    /// How far each layer has fallen and drifted, in its repeat square.
    offsets: [Vec2; MAX_SNOW_LAYERS],
    /// The fog amount last set, so a still intensity sets nothing.
    fog_set: Option<f32>,
}

impl Default for Snowfall2D {
    fn default() -> Self {
        Self {
            name: "Snowfall2D".into(),
            intensity: 0.4,
            blend_seconds: 3.0,
            layers: 3,
            density: 8.0,
            fall_speed: 42.0,
            flake_size: 2.0,
            wobble: 4.0,
            near_scroll: 1.25,
            far_scroll: 0.4,
            color: Color::new(1.0, 1.0, 1.0, 0.953125),
            far_color: Color::new(0.796875, 0.859375, 0.953125, 0.5),
            wind_factor: 1.0,
            storm_speed: 1.0,
            fog: String::new(),
            fog_from: 0.6,
            fog_max: 0.7,
            surface: String::new(),
            surface_rate: 0.5,
            drift: 0.8,
            seed: 1,
            visible: true,
            z: 10.0,
            shown: 0.4,
            offsets: [Vec2::ZERO; MAX_SNOW_LAYERS],
            fog_set: None,
        }
    }
}

/// One layer's look, from far (`depth` 0) to near (1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowLayer {
    /// 0 the farthest, 1 the nearest.
    pub depth: f32,
    /// How fast it scrolls with the camera.
    pub scroll: f32,
    /// A flake's side, in whole pixels.
    pub size: f32,
    /// Its share of the nearest layer's speeds.
    pub speed: f32,
    pub color: Color,
    /// The side of its repeat square, in world pixels.
    pub tile: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A hash as 0..1.
fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

impl Snowfall2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// The intensity shown now (it follows `intensity` over
    /// `blend_seconds`).
    pub fn shown_intensity(&self) -> f32 {
        self.shown
    }

    fn layer_count(&self) -> usize {
        (self.layers as usize).clamp(1, MAX_SNOW_LAYERS)
    }

    /// Layer `i` of the snow, 0 the farthest.
    pub fn layer(&self, i: usize) -> SnowLayer {
        let n = self.layer_count();
        let depth = if n == 1 {
            1.0
        } else {
            i as f32 / (n - 1) as f32
        };
        let (a, b) = (self.far_color, self.color);
        SnowLayer {
            depth,
            scroll: mix(self.far_scroll, self.near_scroll, depth),
            size: mix(1.0, self.flake_size.max(1.0), depth).round().max(1.0),
            speed: mix(0.35, 1.0, depth),
            color: Color::new(
                mix(a.r, b.r, depth),
                mix(a.g, b.g, depth),
                mix(a.b, b.b, depth),
                mix(a.a, b.a, depth),
            ),
            tile: TILE * (1.0 + 0.37 * (n - 1 - i) as f32),
        }
    }

    /// How many flakes one repeat square of `layer` holds at intensity 1.
    fn per_tile(&self, layer: &SnowLayer) -> usize {
        let area = layer.tile * layer.tile / 10_000.0;
        ((self.density.max(0.0) * area) as usize).min(MAX_FLAKES_PER_LAYER)
    }

    /// Move the snow `dt` seconds on: the shown intensity toward the
    /// wanted one, and each layer by its fall and by `wind` (the wind
    /// where the camera looks).
    pub fn advance(&mut self, dt: f32, wind: Vec2) {
        let dt = dt.max(0.0);
        let want = self.intensity.clamp(0.0, 1.0);
        if self.blend_seconds <= 0.0 {
            self.shown = want;
        } else {
            let step = dt / self.blend_seconds;
            self.shown += (want - self.shown).clamp(-step, step);
        }
        let storm = 1.0 + self.storm_speed * self.shown;
        for i in 0..self.layer_count() {
            let l = self.layer(i);
            let push =
                (Vec2::new(0.0, self.fall_speed) + wind * self.wind_factor) * l.speed * storm;
            let o = self.offsets[i] + push * dt;
            // Kept inside the square: positions repeat with it anyway,
            // and f32 stays precise for hours.
            self.offsets[i] = Vec2::new(o.x.rem_euclid(l.tile), o.y.rem_euclid(l.tile));
        }
    }

    /// The fog amount for the shown intensity.
    pub fn fog_amount(&self) -> f32 {
        let from = self.fog_from.clamp(0.0, 0.999);
        let t = ((self.shown - from) / (1.0 - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t) * self.fog_max
    }

    /// Every flake inside `view` (a world rect) this frame: its top-left
    /// corner, its side and its colour, far layers first. `time` is the
    /// tree's clock (the flakes' sway).
    pub fn flakes(&self, view: Rect, time: f64, out: &mut Vec<(Vec2, f32, Color)>) {
        let wrap_t = time.rem_euclid(3600.0) as f32;
        for i in 0..self.layer_count() {
            let l = self.layer(i);
            let full = self.per_tile(&l) as f32 * self.shown.clamp(0.0, 1.0);
            let count = full.ceil() as usize;
            if count == 0 {
                continue;
            }
            // The camera's corner moves this layer at its scroll factor:
            // its squares are laid from `shift`.
            let origin = Vec2::new(view.x, view.y);
            let shift = origin * (1.0 - l.scroll) + self.offsets[i];
            let first = ((view.x - shift.x - l.size - self.wobble) / l.tile).floor() as i32;
            let last = ((view.x + view.w - shift.x + self.wobble) / l.tile).floor() as i32;
            let top = ((view.y - shift.y - l.size) / l.tile).floor() as i32;
            let bottom = ((view.y + view.h - shift.y) / l.tile).floor() as i32;
            let mut drawn = 0;
            let layer_seed = hash_u32(self.seed, i as u32 + 1);
            for k in 0..count {
                let h = hash_u32(layer_seed, k as u32);
                let base = Vec2::new(unit(h), unit(hash_u32(h, 7))) * l.tile;
                let phase = unit(hash_u32(h, 13)) * std::f32::consts::TAU;
                let rate = 0.6 + unit(hash_u32(h, 17)) * 0.9;
                let sway = (wrap_t * rate + phase).sin() * self.wobble * mix(0.5, 1.0, l.depth);
                let mut color = l.color;
                if k + 1 == count && full.fract() > 0.0 {
                    color.a *= full.fract();
                }
                for ty in top..=bottom {
                    for tx in first..=last {
                        let p = shift + base + Vec2::new(tx as f32, ty as f32) * l.tile;
                        let p = Vec2::new((p.x + sway).round(), p.y.round());
                        if p.x + l.size < view.x
                            || p.x > view.x + view.w
                            || p.y + l.size < view.y
                            || p.y > view.y + view.h
                        {
                            continue;
                        }
                        out.push((p, l.size, color));
                        drawn += 1;
                    }
                }
                if drawn >= MAX_FLAKES_PER_LAYER {
                    break;
                }
            }
        }
    }

    /// How many pixels settle on `surface` in `dt` seconds at the shown
    /// intensity: `surface_rate` × intensity² × dt.
    pub fn settle_amount(&self, dt: f32) -> f32 {
        let i = self.shown.clamp(0.0, 1.0);
        (self.surface_rate.max(0.0) * i * i * dt.max(0.0)).min(1.0e3)
    }

    /// Let the snow settle on `surface`, drifted by the wind at each of
    /// its chunks.
    fn feed_surface(&mut self, dt: f32, ctx: &mut NodeContext) {
        if self.surface.is_empty() {
            return;
        }
        let amount = self.settle_amount(dt);
        if amount <= 0.0 {
            return;
        }
        let Some(id) = ctx.find(&self.surface) else {
            return;
        };
        let samples = match ctx.tree().get_as::<SurfaceLayer2D>(id) {
            Some(layer) => layer.drift_samples(),
            None => {
                let msg = format!(
                    "{}: surface {} is not a SurfaceLayer2D",
                    self.name, self.surface
                );
                ctx.tree().script_warning(msg);
                self.surface = String::new();
                return;
            }
        };
        let winds: Vec<(i32, f32)> = if self.drift > 0.0 && self.wind_factor != 0.0 {
            samples
                .iter()
                .map(|&(chunk, at)| (chunk, ctx.wind_at(at).x * self.wind_factor))
                .collect()
        } else {
            Vec::new()
        };
        if let Some(layer) = ctx.tree().get_as_mut::<SurfaceLayer2D>(id) {
            layer.fall_drifted(amount, &winds, self.drift);
        }
    }

    fn sync_fog(&mut self, ctx: &mut NodeContext) {
        if self.fog.is_empty() {
            return;
        }
        let amount = self.fog_amount();
        if self.fog_set == Some(amount) {
            return;
        }
        if let Some(id) = ctx.find(&self.fog)
            && let Some(node) = ctx.tree().get_mut(id)
        {
            match set_material_param(node, "amount", &Variant::Float(amount as f64)) {
                Ok(()) => self.fog_set = Some(amount),
                Err(e) => {
                    let msg = format!("{}: fog {}: {e}", self.name, self.fog);
                    ctx.tree().script_warning(msg);
                    self.fog = String::new();
                }
            }
        }
    }
}

impl Node for Snowfall2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    /// The camera's corner jumps by `moved`, which is no camera move: each
    /// layer takes back what its scroll factor makes of it (ADR-120).
    fn origin_shifted(&mut self, moved: Vec2) {
        for i in 0..self.layer_count() {
            let l = self.layer(i);
            let o = self.offsets[i] + moved * l.scroll;
            self.offsets[i] = Vec2::new(o.x.rem_euclid(l.tile), o.y.rem_euclid(l.tile));
        }
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.shown = self.intensity.clamp(0.0, 1.0);
        self.sync_fog(ctx);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let wind = if self.wind_factor != 0.0 {
            let v = ctx.viewport();
            let canvas = Vec2::new(v.w, v.h);
            let center = match ctx.tree().view() {
                Some(view) => view.clamped_center(canvas),
                None => canvas / 2.0,
            };
            ctx.wind_at(center)
        } else {
            Vec2::ZERO
        };
        self.advance(dt, wind);
        self.feed_surface(dt, ctx);
        self.sync_fog(ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let cam = ctx.camera();
        let v = ctx.viewport();
        let a = cam.screen_to_world(Vec2::new(v.x, v.y));
        let b = cam.screen_to_world(Vec2::new(v.x + v.w, v.y + v.h));
        let view = Rect::new(a.x, a.y, b.x - a.x, b.y - a.y);
        let mut flakes = Vec::new();
        self.flakes(view, ctx.time(), &mut flakes);
        if flakes.is_empty() {
            return;
        }
        let mut verts = Vec::with_capacity(flakes.len() * 6);
        for (p, s, c) in flakes {
            let (q, r, t) = (
                p + Vec2::new(s, 0.0),
                p + Vec2::splat(s),
                p + Vec2::new(0.0, s),
            );
            for at in [p, q, r, p, r, t] {
                verts.push(ColorVertex::new(at, c));
            }
        }
        let r = ctx.render();
        // World flakes: undo the node's place (it has none of its own,
        // but a parent may).
        let back = r.transform().inverse();
        r.push_transform(back);
        r.draw_triangles(&verts);
        r.pop_transform();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> Rect {
        Rect::new(0.0, 0.0, 640.0, 360.0)
    }

    #[test]
    fn more_intensity_shows_more_flakes_and_none_at_zero() {
        let mut s = Snowfall2D::new();
        let mut count = |i: f32| {
            s.intensity = i;
            s.blend_seconds = 0.0;
            s.advance(0.0, Vec2::ZERO);
            let mut out = Vec::new();
            s.flakes(view(), 0.0, &mut out);
            out.len()
        };
        assert_eq!(count(0.0), 0);
        let light = count(0.3);
        let blizzard = count(1.0);
        assert!(light > 50 && blizzard > light * 2, "{light} {blizzard}");
    }

    #[test]
    fn the_intensity_blends_over_its_seconds() {
        let mut s = Snowfall2D::new();
        s.intensity = 1.0;
        s.blend_seconds = 2.0;
        s.shown = 0.0;
        s.advance(1.0, Vec2::ZERO);
        assert!((s.shown_intensity() - 0.5).abs() < 1e-6);
        s.advance(5.0, Vec2::ZERO);
        assert_eq!(s.shown_intensity(), 1.0);
    }

    #[test]
    fn layers_go_from_small_slow_and_faint_to_big_fast_and_bright() {
        let s = Snowfall2D::new();
        let (far, near) = (s.layer(0), s.layer(2));
        assert!(far.size < near.size && far.speed < near.speed);
        assert!(far.scroll < 1.0 && near.scroll > 1.0);
        assert!(far.color.a < near.color.a);
        assert_ne!(far.tile, near.tile);
    }

    #[test]
    fn the_snow_covers_any_view_on_whole_pixels() {
        let mut s = Snowfall2D::new();
        s.intensity = 1.0;
        s.shown = 1.0;
        s.advance(0.37, Vec2::new(13.0, 0.0));
        let far_away = Rect::new(1.0e5, -3.0e4, 640.0, 360.0);
        let mut out = Vec::new();
        s.flakes(far_away, 1234.5, &mut out);
        assert!(out.len() > 200);
        for (p, size, _) in &out {
            assert_eq!(p.x, p.x.round());
            assert_eq!(p.y, p.y.round());
            assert!(p.x + size >= far_away.x && p.x <= far_away.x + far_away.w);
        }
    }

    #[test]
    fn the_wind_drifts_it_and_the_same_seed_falls_the_same() {
        let run = |wind: Vec2| {
            let mut s = Snowfall2D::new();
            for _ in 0..60 {
                s.advance(1.0 / 60.0, wind);
            }
            s.offsets
        };
        assert_eq!(run(Vec2::ZERO), run(Vec2::ZERO));
        assert_ne!(run(Vec2::ZERO)[2].x, run(Vec2::new(50.0, 0.0))[2].x);
    }

    #[test]
    fn the_fog_starts_at_its_intensity() {
        let mut s = Snowfall2D::new();
        s.shown = 0.5;
        assert_eq!(s.fog_amount(), 0.0);
        s.shown = 1.0;
        assert!((s.fog_amount() - 0.7).abs() < 1e-6);
    }
}
