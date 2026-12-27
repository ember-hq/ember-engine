//! `Sprite`: a texture in the world (ADR-069).

use super::canvas::{canvas_item, tint};
use crate::material::{MaterialParams, MaterialRef, MaterialSlot, Shading};
use crate::{DrawContext, Node, NodeContext};
use ember_assets::{Handle, Texture};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::{BlendMode, SpriteFx, TextureFilter, TextureId};
use glam::Vec2;

/// Draws a texture, or a region of one, through its `transform`.
///
/// - `texture`: the asset path, loaded in `ready` through the loop's
///   `AssetServer`; a game without one calls [`Self::set_texture`].
/// - `region_size`: draw only this many texture pixels, from
///   `region_position`; zero draws the whole texture.
/// - `centered`: the drawn rect is centred on the origin (the default),
///   else its top-left is there; `offset` moves it from that.
/// - `flip_h` / `flip_v` mirror it; `modulate` tints it.
/// - `flash` paints it in a colour (a hit), `outline` draws a line
///   around it, `blend` lays it over what is there (`Add`: a glow).
/// - `filter`: `Nearest` keeps pixel art sharp when scaled.
/// - `material` draws it through a shader (v0.4 L2), which sees its
///   texture; `flash` and `outline` apply when it has none.
/// - `bend`, `wind_bend` and `wave_amplitude` (v0.5 E1) sway it in one
///   node: it is drawn as horizontal strips `strip_height` pixels tall,
///   each moved sideways by whole pixels. `bend` moves the top row that
///   many pixels and the bottom row not at all (`bend_curve` shapes the
///   bend between), `wind_bend` adds the wind where it stands, and the
///   wave runs a sine of `wave_amplitude` pixels up the rows. All 0 (the
///   default): one draw, as before.
///
/// Draws nothing until it has a texture.
#[derive(Node, Debug, Clone)]
#[class_name = "Sprite"]
pub struct Sprite {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The picture it draws: an image file from the project.
    #[export]
    pub texture: String,
    /// On: the picture is centred on the node. Off: its top-left corner is
    /// there.
    #[export]
    pub centered: bool,
    /// Moves the picture from the node's place, in pixels.
    #[export]
    pub offset: Vec2,
    /// The top-left of the part of the picture to draw, in texture pixels.
    #[export]
    pub region_position: Vec2,
    /// How much of the picture to draw, in texture pixels. (0, 0) draws all of
    /// it.
    #[export]
    pub region_size: Vec2,
    /// Mirrors the picture left to right.
    #[export]
    pub flip_h: bool,
    /// Mirrors the picture top to bottom.
    #[export]
    pub flip_v: bool,
    /// Tints the picture: white keeps its colours, and its alpha fades it.
    #[export]
    pub modulate: Color,
    /// Nearest keeps pixel art sharp when it grows. Linear smooths it.
    #[export(enum = "Linear,Nearest")]
    pub filter: TextureFilter,
    /// A normal map: an image file the size of `texture`, whose colours say
    /// which way each pixel faces (ADR-111). A `Light2D` shades the sprite
    /// with it. Empty: the sprite is lit flat, as always.
    #[export]
    pub normal_map: String,
    /// Paints the picture in this colour, for a hit. Its alpha is how much: 0
    /// is none.
    #[export]
    pub flash: Color,
    /// Draws a one-pixel line of this colour around the picture. Clear: none.
    #[export]
    pub outline: Color,
    #[export(enum = "Alpha,Add,Multiply,Screen")]
    pub blend: BlendMode,
    /// The shader it is drawn through: a built-in (outline, flash, dissolve,
    /// water, crt, palette_swap) or a project .eshader file. Empty: none. It sees the
    /// texture.
    #[export]
    pub material: String,
    /// The values the scene gives the shader's parameters, by name. The others
    /// keep the shader's defaults.
    #[export]
    pub material_params: MaterialParams,
    /// Sways the picture: how many pixels its top row moves sideways, its
    /// bottom row staying put (a tree or grass bending). 0: none.
    #[export]
    pub bend: f32,
    /// How the bend grows from the bottom row to the top: 1 is a straight
    /// slant, more keeps the lower part stiff and bends the top (1.6 for a
    /// tree).
    #[export]
    pub bend_curve: f32,
    /// Adds to the bend with the wind where the sprite stands: pixels of
    /// bend for each pixel a second of a WindZone2D's wind (0.05 bends a
    /// sprite 2 px in a 40 px/s wind). 0: the wind does not bend it.
    #[export]
    pub wind_bend: f32,
    /// A wave up the picture's rows, in pixels sideways: a flag, a heat haze,
    /// water. 0: none.
    #[export]
    pub wave_amplitude: f32,
    /// How many rows of the picture one wave spans.
    #[export]
    pub wave_length: f32,
    /// How many waves pass a row each second. 0 holds it still.
    #[export]
    pub wave_speed: f32,
    /// Where the wave starts, in waves (0 to 1), so sprites side by side do
    /// not sway together.
    #[export]
    pub wave_phase: f32,
    /// How tall each strip is, in texture pixels, while it bends or waves.
    /// 1 bends smoothest; more draws fewer strips.
    #[export]
    pub strip_height: f32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    loaded: Option<(TextureId, Vec2)>,
    /// Keeps the loaded texture cached (see `load_texture`).
    handle: Option<Handle<Texture>>,
    /// The `texture` path `loaded` came from (empty after `set_texture`).
    loaded_path: String,
    normal: super::NormalSlot,
    material_slot: MaterialSlot,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            name: "Sprite".into(),
            transform: Transform2D::IDENTITY,
            texture: String::new(),
            centered: true,
            offset: Vec2::ZERO,
            region_position: Vec2::ZERO,
            region_size: Vec2::ZERO,
            flip_h: false,
            flip_v: false,
            modulate: Color::WHITE,
            filter: TextureFilter::Linear,
            normal_map: String::new(),
            flash: SpriteFx::NONE.flash,
            outline: SpriteFx::NONE.outline,
            blend: BlendMode::Alpha,
            material: String::new(),
            material_params: MaterialParams::default(),
            bend: 0.0,
            bend_curve: 1.0,
            wind_bend: 0.0,
            wave_amplitude: 0.0,
            wave_length: 32.0,
            wave_speed: 1.0,
            wave_phase: 0.0,
            strip_height: 1.0,
            visible: true,
            z: 0.0,
            loaded: None,
            handle: None,
            loaded_path: String::new(),
            normal: super::NormalSlot::default(),
            material_slot: MaterialSlot::default(),
        }
    }
}

impl Sprite {
    /// A sprite showing the texture at `path` (loaded in `ready`).
    pub fn new(path: &str) -> Self {
        Self {
            texture: path.into(),
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Builder: [`Self::set_texture`].
    pub fn with_texture(mut self, id: TextureId, size: Vec2) -> Self {
        self.set_texture(id, size);
        self
    }

    /// Use a loaded texture of `size` pixels.
    pub fn set_texture(&mut self, id: TextureId, size: Vec2) {
        self.loaded = Some((id, size));
    }

    /// The file was saved again and reloaded: the texture is a new one,
    /// and the old id is gone. Called each frame; the editor's scene
    /// view, which runs no `process`, calls it too.
    pub fn follow_texture_reload(&mut self, render: &mut dyn ember_servers::RenderingServer) {
        if let (Some(handle), Some((id, _))) = (&self.handle, self.loaded)
            && let Some(now) = super::reloaded_texture(render, handle, id, self.filter)
        {
            self.loaded = Some(now);
        }
        self.normal.keep_sharp(render, self.filter);
    }

    /// Builder: shade with the normal map `id` (already loaded).
    pub fn with_normal_texture(mut self, id: TextureId) -> Self {
        self.normal.set(id);
        self
    }

    /// The loaded texture and its size, if any.
    pub fn loaded_texture(&self) -> Option<(TextureId, Vec2)> {
        self.loaded
    }

    /// The texture pixels drawn: the region, or the whole texture.
    pub fn source(&self) -> Option<Rect> {
        let (_, size) = self.loaded?;
        if self.region_size.x > 0.0 && self.region_size.y > 0.0 {
            let (p, s) = (self.region_position, self.region_size);
            Some(Rect::new(p.x, p.y, s.x, s.y))
        } else {
            Some(Rect::new(0.0, 0.0, size.x, size.y))
        }
    }

    /// The drawn rectangle in the sprite's own space (`None` without a
    /// texture).
    pub fn local_rect(&self) -> Option<Rect> {
        let src = self.source()?;
        let mut corner = self.offset;
        if self.centered {
            corner -= Vec2::new(src.w, src.h) / 2.0;
        }
        Some(Rect::new(corner.x, corner.y, src.w, src.h))
    }

    /// Whether it is drawn in strips (a bend or a wave is set).
    pub fn sways(&self) -> bool {
        self.bend != 0.0 || self.wind_bend != 0.0 || self.wave_amplitude != 0.0
    }

    /// How many whole pixels the row `from_top` pixels below the top of a
    /// picture `height` tall moves sideways, at `time` seconds in a wind
    /// blowing `wind` pixels a second sideways.
    pub fn sway_at(&self, from_top: f32, height: f32, time: f64, wind: f32) -> f32 {
        let up = if height > 0.0 {
            (1.0 - from_top / height).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bend = self.bend + self.wind_bend * wind;
        let mut dx = bend * up.powf(self.bend_curve.max(0.01));
        if self.wave_amplitude != 0.0 {
            let length = self.wave_length.abs().max(1.0) as f64;
            let turns =
                from_top as f64 / length - time * self.wave_speed as f64 + self.wave_phase as f64;
            dx += self.wave_amplitude * (std::f64::consts::TAU * turns.fract()).sin() as f32;
        }
        dx.round()
    }

    /// Draw in strips, each moved by [`Self::sway_at`]. `src` and `dst`
    /// before flips.
    fn draw_strips(
        &self,
        ctx: &mut DrawContext,
        texture: TextureId,
        src: Rect,
        dst: Rect,
        tint: Color,
        fx: SpriteFx,
    ) {
        let step = self.strip_height.max(1.0);
        let wind = if self.wind_bend != 0.0 {
            ctx.wind_here().x
        } else {
            0.0
        };
        let time = ctx.time();
        let mut row = 0.0;
        while row < src.h {
            let h = step.min(src.h - row);
            let top = if self.flip_v { src.h - row - h } else { row };
            let dx = self.sway_at(top + h / 2.0, dst.h, time, wind);
            let mut s = Rect::new(src.x, src.y + row, src.w, h);
            if self.flip_h {
                s.x += s.w;
                s.w = -s.w;
            }
            if self.flip_v {
                s.y += s.h;
                s.h = -s.h;
            }
            let d = Rect::new(dst.x + dx, dst.y + top, dst.w, h);
            let material = self.material().expect("a sprite has one");
            super::draw_sprite(ctx, texture, d, s, tint, fx, Some(material));
            self.normal.draw(ctx, d, s);
            row += h;
        }
    }
}

impl Node for Sprite {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            shading: Shading::Own,
        })
    }

    fn material_params_mut(&mut self) -> Option<&mut MaterialParams> {
        Some(&mut self.material_params)
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn z(&self) -> f32 {
        self.z
    }

    /// The drawn rect; without a texture, a 16×16 square on the origin
    /// so an empty sprite can still be picked in the editor.
    fn local_bounds(&self) -> Option<Rect> {
        self.local_rect()
            .or(Some(Rect::new(-8.0, -8.0, 16.0, 16.0)))
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
        self.normal
            .sync(ctx, &self.name, &self.normal_map, self.filter);
        // Run again after `texture` changed (the editor asks): load the
        // new path, or drop what the old one loaded.
        // A texture the game set itself (`set_texture`) stays.
        let set_by_game = self.loaded.is_some() && self.loaded_path.is_empty();
        if set_by_game || self.texture == self.loaded_path {
            return;
        }
        let path = self.texture.clone();
        self.loaded_path = path.clone();
        self.loaded = None;
        self.handle = None;
        if path.is_empty() {
            return;
        }
        if let Some(handle) = super::load_texture(ctx, &self.name, &path, self.filter) {
            let t = handle.get().clone();
            self.loaded = Some((t.id, Vec2::new(t.width as f32, t.height as f32)));
            self.handle = Some(handle);
        }
    }

    /// A `texture` changed while the game runs is loaded here.
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
        self.normal
            .sync(ctx, &self.name, &self.normal_map, self.filter);
        if self.texture != self.loaded_path {
            self.ready(ctx);
        }
        self.follow_texture_reload(ctx.render());
    }

    /// A `texture` a script set loads before the frame is drawn.
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.process(0.0, ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let (Some((texture, _)), Some(mut src), Some(dst)) =
            (self.loaded, self.source(), self.local_rect())
        else {
            return;
        };
        if self.sways() {
            let fx = SpriteFx {
                flash: self.flash,
                outline: self.outline,
            };
            let tint = tint(Color::WHITE, self.modulate);
            self.draw_strips(ctx, texture, src, dst, tint, fx);
            return;
        }
        if self.flip_h {
            src.x += src.w;
            src.w = -src.w;
        }
        if self.flip_v {
            src.y += src.h;
            src.h = -src.h;
        }
        let fx = SpriteFx {
            flash: self.flash,
            outline: self.outline,
        };
        let material = self.material().expect("a sprite has one");
        super::draw_sprite(
            ctx,
            texture,
            dst,
            src,
            tint(Color::WHITE, self.modulate),
            fx,
            Some(material),
        );
        self.normal.draw(ctx, dst, src);
    }
}

canvas_item!(Sprite, modulate);
