//! The built-in 2D node library (ADR-069, round N1): general nodes a
//! game made only in the editor builds from, all `#[derive(Node)]` with
//! `#[export]` properties so the inspector and `.escene` files see them.
//!
//! | Node | What it does |
//! |---|---|
//! | [`PlainNode`] (`Node`) | nothing: groups children, carries a script |
//! | [`Sprite`] | draws a texture, or a region of one |
//! | [`CarvableSprite`] | a sprite you cut pixel by pixel; its collision follows, a cut through splits it (v0.5 C1) |
//! | [`Shape2D`] | a filled or outlined rectangle, circle or regular polygon |
//! | [`Line2D`] | a line through points, with a width (ADR-166) |
//! | [`Polygon2D`] | a filled shape between points (ADR-166) |
//! | [`Label2D`] | text in the world |
//! | [`NinePatch`] | a box of any size from a picture cut in nine: corners kept, the rest stretched or tiled (v0.5 E1) |
//! | [`Camera2D`] | moves the world view: follows a node, keeps to limits, shakes |
//! | [`ParallaxLayer`] | a depth layer that scrolls slower or faster than the camera, with fog (v0.5 A6) |
//! | [`WorldSeed`](WorldSeedNode), [`NoiseLayer`], [`Scatter2D`], [`ScatterKind`] | procedural generation: a world's seed, noise fields, things placed by rules (v0.5 G1) |
//! | [`Timer`] | counts down and emits [`Timeout`] |
//! | [`AudioPlayer`] | plays one sound clip |
//! | [`MusicPlayer`] | loops a music clip, with fades |
//! | [`CollisionShape2D`] | gives its parent a rectangle, circle, capsule or polygon (ADR-070) |
//! | [`Area2D`] | reports bodies entering and leaving ([`BodyEntered`], [`BodyExited`]), and other areas ([`AreaEntered`], [`AreaExited`]) |
//! | [`StaticBody2D`] | a wall or floor other things meet |
//! | [`KinematicBody2D`] | moved by code: `move_and_slide`, `is_on_floor` |
//! | [`RigidBody2D`] | moved by the physics: falls, rolls, stacks, bounces (v0.5 P1) |
//! | [`HingeJoint2D`] | pins two bodies so they turn around it; breaks ([`JointBroken`]) |
//! | [`WeldJoint2D`] | glues two bodies; breaks ([`JointBroken`]) |
//! | [`NavMap2D`] | knows where one can walk, and finds the way (ADR-165) |
//! | [`NavAgent2D`] | walks its parent over a `NavMap2D`, clear of the others ([`AgentArrived`], [`AgentBlocked`]) |
//! | [`Tween`] | animates one property of a node, then emits [`TweenFinished`] |
//! | [`AnimationPlayer`] | plays the keyed animations of a `.eanim` file |
//! | [`StateMachine`] | keeps a script in one of a few states (ADR-166, [`StateChanged`]) |
//! | [`Skeleton2D`] | one character made of parts, drawn together |
//! | [`Bone2D`] | a bone its pictures and hitboxes hang on |
//! | [`Path2D`] | a line of points |
//! | [`PathFollow2D`] | rides its parent path ([`PathEnded`]) |
//! | [`Darkness2D`] | darkens what is below its `z` (v0.4 L3) |
//! | [`Light2D`] | a lamp or a beam in that dark |
//! | [`Occluder2D`] | a polygon that only stops light (v0.4 L3b) |
//! | [`Particles2D`] | a pooled emitter: sparks, smoke ([`ParticlesFinished`]) |
//! | [`Dissolve2D`] | one look turning into another (ADR-158) |
//! | [`ScreenEffect`] | a shader over what is drawn before it: CRT (v0.4 L2) |
//! | [`Matter2D`] | a world of live pixels: snow, water, fire (ADR-153) |
//! | [`Decals2D`] | marks left in the world: footprints, drag lines, in chunks (v0.5 W1) |
//! | [`Sky2D`] | a sky from night to day by the hour, stars, ambient light (v0.5 W1) |
//! | [`Grains2D`] | sand: a hundred thousand grains with mass and friction (ADR-154) |
//! | [`Snowfall2D`] | endless snow in layers of depth, light to blizzard (v0.5 W1) |
//! | [`WindZone2D`] | wind with gusts that particles, shaders and scripts read (v0.5 W1) |
//!
//! Nodes that name a file (a texture, a font, a clip) load it in `ready`
//! through the loop's `AssetServer` ([`NodeContext::assets`]); a game
//! without one sets what they need itself (`Sprite::set_texture`, …).
//! The drawable ones share the [`CanvasItem`] behaviour.

mod animation;
mod audio;
mod bones;
mod camera;
mod canvas;
mod canvas_layer;
mod carvable;
mod decals;
mod dissolve;
mod grains;
mod label;
mod light;
mod line;
mod matter;
mod matter_glow;
mod mesh;
pub(crate) mod nav;
pub(crate) mod nav_agent;
mod nine_patch;
mod parallax;
mod particles;
mod path;
pub mod physics;
mod plain;
mod procgen;
mod reach;
pub mod rigid;
mod screen;
mod shape;
mod skin;
mod sky;
mod snowfall;
mod sprite;
mod state_machine;
mod timer;
pub(crate) mod tween;
mod wind;

pub use animation::{AnimationPlayer, PlayOptions};
pub use audio::{AudioListener2D, AudioPlayer, MusicPlayer};
pub use bones::{Bone2D, Skeleton2D};
pub use camera::{Camera2D, FrameTarget, WorldView, whole_zoom};
pub use canvas::CanvasItem;
pub(crate) use canvas::tint;
pub use canvas_layer::CanvasLayer;
pub use carvable::{CarvableSprite, ConvexShapeSource, SpriteCarved, SpriteSplit, read_images};
pub use decals::{Decals2D, MAX_DECAL_PICTURES, Stamp};
pub use dissolve::Dissolve2D;
pub use grains::Grains2D;
pub use label::{Label2D, TextAlign};
pub use light::{Darkness2D, Light2D, Occluder2D};
pub use line::{Line2D, Polygon2D};
pub use matter::{Matter2D, MatterEvent};
pub use mesh::{Mesh2D, MeshFile, skeleton_of, to_skeleton};
pub use nav::{Diagonals, NavMap2D, NavMode};
pub use nav_agent::{AgentArrived, AgentBlocked, NavAgent2D};
pub use nine_patch::{NinePatch, SliceFill, SliceMargins, draw_nine_slices, nine_slices};
pub(crate) use parallax::rect_in_space;
pub use parallax::{MAX_COPIES, Parallax, ParallaxLayer, ParallaxView};
pub use particles::{Dot, EmissionShape, GroundHit, Particles2D, ParticlesFinished};
pub use path::{Path2D, PathEnded, PathFollow2D};
pub use physics::{
    Area2D, AreaEntered, AreaExited, BodyEntered, BodyExited, CollisionObject2D, CollisionShape2D,
    CollisionShapeKind, KinematicBody2D, SlideCollision, StaticBody2D,
};
pub use plain::PlainNode;
pub use procgen::{
    LayerNoise, NoiseGround, NoiseLayer, NoisePreview, NoiseThumb, Scatter2D, ScatterKind,
    ScatterMarker, ScatterSetup, WorldSeedNode, preview_procgen, preview_procgen_of, scatter_setup,
    world_seed,
};
pub use reach::{Reach2D, Spring2D};
pub use rigid::{HingeJoint2D, JointBroken, RigidBody2D, WeldJoint2D};
pub use screen::ScreenEffect;
pub use shape::{Shape2D, ShapeKind};
pub use skin::{Skin, SkinFile};
pub use sky::{MAX_STARS, Sky2D, SkyLook};
pub use snowfall::{MAX_FLAKES_PER_LAYER, MAX_SNOW_LAYERS, SnowLayer, Snowfall2D};
pub use sprite::Sprite;
pub use state_machine::{StateChanged, StateMachine};
pub use timer::{Timeout, Timer};
pub use tween::{Tween, TweenFinished};
pub use wind::{MAX_WIND_ZONES, Wind, WindField, WindZone2D};

use crate::NodeContext;
use ember_assets::{AudioClip, Font, Handle, Texture};
use ember_servers::TextureFilter;
use serde::{Deserialize, Serialize};

/// Draw a sprite, through its material (v0.4 L2) or its effects only
/// when it has one: a plain sprite is the call it always was.
pub(crate) fn draw_sprite(
    ctx: &mut crate::DrawContext,
    texture: ember_servers::TextureId,
    dst: ember_core::math::Rect,
    src: ember_core::math::Rect,
    tint: ember_core::Color,
    fx: ember_servers::SpriteFx,
    material: Option<crate::MaterialRef>,
) {
    if let Some(m) = material.filter(|m| !m.name.is_empty()) {
        let mut buf = [[0.0; 4]; ember_servers::shader::MAX_PARAMS];
        let wind = ctx.wind_here();
        if let Some(material) = m.resolve_in_wind(ctx.time(), wind, &mut buf) {
            ctx.render()
                .draw_sprite_material(texture, dst, Some(src), tint, &material);
            return;
        }
    }
    if fx.is_none() {
        ctx.render().draw_sprite(texture, dst, Some(src), tint);
    } else {
        ctx.render()
            .draw_sprite_fx(texture, dst, Some(src), tint, fx);
    }
}

/// How `.etileset` and `.esprites` files write a texture filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum FilterWire {
    #[default]
    Linear,
    Nearest,
}

impl FilterWire {
    pub(crate) fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

impl From<FilterWire> for TextureFilter {
    fn from(f: FilterWire) -> Self {
        match f {
            FilterWire::Linear => Self::Linear,
            FilterWire::Nearest => Self::Nearest,
        }
    }
}

impl From<TextureFilter> for FilterWire {
    fn from(f: TextureFilter) -> Self {
        match f {
            TextureFilter::Linear => Self::Linear,
            TextureFilter::Nearest => Self::Nearest,
        }
    }
}

/// Load `path` as a texture through the context's `AssetServer`, drawn
/// with `filter`. `None` without a server or on failure (said on stderr,
/// naming `node`). The node keeps the handle: the server caches an asset
/// only while a handle to it lives, so one load per node, not per frame
/// or per user.
///
/// A texture is loaded once and shared, and the filter belongs to the
/// texture: `Nearest` asked by any user wins, as pixel art wants.
pub(crate) fn load_texture(
    ctx: &mut NodeContext,
    node: &str,
    path: &str,
    filter: TextureFilter,
) -> Option<Handle<Texture>> {
    let assets = ctx.assets()?;
    match assets.texture(path, ctx.render()) {
        Ok(handle) => {
            let id = handle.get().id;
            if filter == TextureFilter::Nearest {
                ctx.render().set_texture_filter(id, filter);
            }
            Some(handle)
        }
        Err(e) => {
            ember_core::log_warn!("⚠️  {node}: {path}: {e}");
            None
        }
    }
}

/// A texture reloaded from its file (hot reload) is a new one in the
/// renderer: the node's copy of its id is old, and the old texture is
/// gone. `Some(new id)` when `handle`'s texture is not `id`; the new one
/// is made sharp again if the node asked for `Nearest`.
pub(crate) fn reloaded_texture(
    render: &mut dyn ember_servers::RenderingServer,
    handle: &Handle<Texture>,
    id: ember_servers::TextureId,
    filter: TextureFilter,
) -> Option<(ember_servers::TextureId, glam::Vec2)> {
    let t = handle.get().clone();
    if t.id == id {
        return None;
    }
    if filter == TextureFilter::Nearest {
        render.set_texture_filter(t.id, filter);
    }
    Some((t.id, glam::Vec2::new(t.width as f32, t.height as f32)))
}

/// The normal map of a sprite, animated sprite or tile map (v0.5 A2,
/// ADR-111): loaded from the node's `normal_map` path, and read through
/// its handle each time, so a file edited while the game runs shows at
/// once (the asset server reloads it under the same handle).
#[derive(Debug, Clone, Default)]
pub struct NormalSlot {
    /// The path `handle` was loaded from.
    path: String,
    handle: Option<Handle<Texture>>,
    /// A texture the game set itself ([`Self::set`]); wins over a path.
    set: Option<ember_servers::TextureId>,
    /// The loaded texture last made sharp. A hot reload makes a new
    /// texture, and an Aseprite sheet tells its filter only once loaded:
    /// both are made sharp again here.
    sharp: Option<ember_servers::TextureId>,
}

impl NormalSlot {
    /// The normal texture to draw with, if there is one.
    pub fn id(&self) -> Option<ember_servers::TextureId> {
        self.set
            .or_else(|| self.handle.as_ref().map(|h| h.get().id))
    }

    /// Use a texture already loaded (a game without an `AssetServer`).
    pub fn set(&mut self, id: ember_servers::TextureId) {
        self.set = Some(id);
    }

    /// Load `path` when it is not the one loaded; an empty path drops the
    /// normal map. Pixel art wants its normals sampled sharp, like its
    /// colours: `filter` is the node's.
    pub(crate) fn sync(
        &mut self,
        ctx: &mut NodeContext,
        node: &str,
        path: &str,
        filter: TextureFilter,
    ) {
        if self.path != path {
            self.path = path.into();
            self.handle = None;
            self.sharp = None;
            if !path.is_empty() {
                self.handle = load_texture(ctx, node, path, filter);
            }
        }
        self.keep_sharp(ctx.render(), filter);
    }

    /// Make the loaded normal map sharp when the node is (`filter` is
    /// `Nearest`) and it is not yet: after a hot reload, or when the
    /// node learned its filter after loading it. Called from `sync` and
    /// from the node's `follow_texture_reload`, which the editor's edit
    /// view calls.
    pub(crate) fn keep_sharp(
        &mut self,
        render: &mut dyn ember_servers::RenderingServer,
        filter: TextureFilter,
    ) {
        if filter != TextureFilter::Nearest {
            return;
        }
        let id = self.handle.as_ref().map(|h| h.get().id);
        if let Some(id) = id
            && self.sharp != Some(id)
        {
            render.set_texture_filter(id, filter);
            self.sharp = Some(id);
        }
    }

    /// Draw the normal map of the sprite drawn just before: the same
    /// `dst` and `src`. Nothing without one.
    pub(crate) fn draw(
        &self,
        ctx: &mut crate::DrawContext,
        dst: ember_core::math::Rect,
        src: ember_core::math::Rect,
    ) {
        if let Some(id) = self.id() {
            ctx.render().draw_normal_map(id, dst, Some(src));
        }
    }
}

/// A texture a node outside `ember-scene` loaded by path (a UI
/// `Image`, U4): its backend id and pixel size when loaded, kept loaded
/// while this value lives. A hot reload makes a new texture: draw with
/// [`Self::current`], not `id`.
#[derive(Clone)]
pub struct LoadedTexture {
    pub id: ember_servers::TextureId,
    pub size: glam::Vec2,
    keep: Handle<Texture>,
    /// The raw id of the texture last made sharp (shared by clones,
    /// which hold the same texture).
    sharp: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl LoadedTexture {
    /// The texture as it is now. After a hot reload it is a new one (the
    /// old is gone), made sharp again here once.
    pub fn current(
        &self,
        render: &mut dyn ember_servers::RenderingServer,
    ) -> ember_servers::TextureId {
        use std::sync::atomic::Ordering;
        let id = self.keep.get().id;
        if self.sharp.swap(id.raw(), Ordering::Relaxed) != id.raw() {
            render.set_texture_filter(id, TextureFilter::Nearest);
        }
        id
    }
}

impl std::fmt::Debug for LoadedTexture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedTexture")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish()
    }
}

/// Load the texture at `path` through the tree's `AssetServer` for
/// node `node` (named in the warning when it fails). `None` without an
/// `AssetServer` or when it fails.
pub fn load_texture_by_path(
    ctx: &mut NodeContext,
    node: &str,
    path: &str,
) -> Option<LoadedTexture> {
    let handle = load_texture(ctx, node, path, TextureFilter::Nearest)?;
    let t = handle.get().clone();
    Some(LoadedTexture {
        id: t.id,
        size: glam::Vec2::new(t.width as f32, t.height as f32),
        keep: handle,
        sharp: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(t.id.raw())),
    })
}

/// A font a node outside `ember-scene` loaded by path (a UI control's
/// `font`, v0.5 E1): a `.ttf` / `.otf`, or a bitmap `.fnt`. Kept loaded
/// while this value lives.
#[derive(Clone)]
pub struct LoadedFont {
    keep: Handle<Font>,
}

impl LoadedFont {
    /// The font's id, as it is now (a bitmap font keeps its id through
    /// a hot reload; a TTF font may get a new one).
    pub fn id(&self) -> ember_servers::FontId {
        self.keep.get().id
    }
}

impl std::fmt::Debug for LoadedFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedFont")
            .field("id", &self.id())
            .finish()
    }
}

/// Load the font at `path` through the tree's `AssetServer` for node
/// `node` (named in the warning when it fails). `None` without an
/// `AssetServer` or when it fails.
pub fn load_font_by_path(ctx: &mut NodeContext, node: &str, path: &str) -> Option<LoadedFont> {
    load_font(ctx, node, path).map(|keep| LoadedFont { keep })
}

/// [`load_texture`] for a font.
pub(crate) fn load_font(ctx: &mut NodeContext, node: &str, path: &str) -> Option<Handle<Font>> {
    let assets = ctx.assets()?;
    match assets.font(path, ctx.render()) {
        Ok(handle) => Some(handle),
        Err(e) => {
            ember_core::log_warn!("⚠️  {node}: {path}: {e}");
            None
        }
    }
}

/// [`load_texture`] for a sound clip.
pub(crate) fn load_clip(
    ctx: &mut NodeContext,
    node: &str,
    path: &str,
) -> Option<Handle<AudioClip>> {
    let assets = ctx.assets()?;
    match assets.audio_clip(path, ctx.audio()) {
        Ok(handle) => Some(handle),
        Err(e) => {
            ember_core::log_warn!("⚠️  {node}: {path}: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::{MockRenderer, RecordedCall};

    const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");

    #[test]
    fn a_loaded_texture_follows_a_hot_reload_and_is_made_sharp_once() {
        let dir = std::env::temp_dir().join(format!("ember-loaded-texture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p.png"), PIXEL).unwrap();
        let assets = ember_assets::AssetServer::new(&dir).unwrap();
        let mut r = MockRenderer::new();
        let handle = assets.texture("p.png", &mut r).unwrap();
        let first = handle.get().id;
        let loaded = LoadedTexture {
            id: first,
            size: glam::Vec2::ONE,
            keep: handle,
            sharp: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(first.raw())),
        };
        assert_eq!(loaded.current(&mut r), first);

        std::fs::File::options()
            .write(true)
            .open(dir.join("p.png"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(assets.reload_changed(Some(&mut r), None).len(), 1);
        r.take_calls();
        let now = loaded.current(&mut r);
        assert_ne!(now, first, "the reloaded texture");
        loaded.current(&mut r);
        let sharp: Vec<_> = r
            .take_calls()
            .into_iter()
            .filter(|c| matches!(c, RecordedCall::SetTextureFilter(id, TextureFilter::Nearest) if *id == now))
            .collect();
        assert_eq!(sharp.len(), 1, "made sharp once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
