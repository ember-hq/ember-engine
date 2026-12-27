//! `RenderingServer` implementation on macroquad.
//!
//! Every method is a thin shim around a macroquad call. The few with
//! non-trivial logic are documented inline.
//!
//! ## Frame model
//!
//! `begin_frame` / `end_frame` are **markers only** — macroquad is
//! immediate-mode, so there's no batching to open or flush. The
//! caller (the `MainLoop`) is responsible for calling
//! `macroquad::window::next_frame().await` after `end_frame`.
//!
//! ## Font loading
//!
//! `create_font` parses the bytes with `load_ttf_font_from_bytes`, which
//! is synchronous on every target, wasm included. A web game embeds its
//! font (`include_bytes!`) or fetches the bytes itself (ADR-020).

use std::collections::{HashMap, HashSet};

use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_servers::{
    BlendMode, Camera2d, Circle, ClipStack, ColorVertex, FontId, Light, Material, Outlines,
    Picture, RenderFeature, RenderingServer, RoundedMesh, ServerError, ShaderCode, ShaderId,
    ShaderTarget, SpriteFx, TextMetrics, TextureFilter, TextureId, TransformStack, rounded, shader,
};
use glam::{Affine2, Vec2};
use macroquad::prelude::*;

use crate::batch;
use crate::convert::{color_to_mq, rect_to_mq};
use crate::looks::{self, Kind, Looks, Target};
use crate::queue::{self, Queue};
use crate::shaders::{Frame, Shaders};
use crate::stats::RenderStats;

/// How deep layers nest (a shaded node on a shaded node…).
const MAX_LAYERS: usize = 4;

pub struct MacroquadRenderer {
    viewport: Rect,
    /// The camera games set (ADR-040).
    camera: Camera2d,
    /// The camera draw calls use: `camera` with the node transform
    /// folded in, or the identity while a model matrix carries both
    /// (ADR-064).
    draw_cam: Camera2d,
    transforms: TransformStack,
    /// True while this renderer has a model matrix pushed on macroquad.
    model_pushed: bool,
    current_z: f32,
    textures: HashMap<TextureId, Texture2D>,
    /// Draw requests so far (`draw_count`, v0.4 D3).
    draws: u64,
    fonts: HashMap<FontId, Font>,
    next_texture: u64,
    next_font: u64,
    default_font: Option<FontId>,
    capabilities: Vec<RenderFeature>,
    clip: ClipStack,
    /// Reused by `draw_circles` (U5).
    circle_buffers: (Vec<batch::Point>, Vec<u16>),
    circle_vertices: Vec<Vertex>,
    /// Reused by the rounded rects (D7.1).
    rounded_mesh: RoundedMesh,
    blend: BlendMode,
    looks: Looks,
    /// The canvas at one pixel per unit, and grown to a whole number.
    canvas: Target,
    grown: Target,
    light_map: Target,
    /// The normal maps drawn so far this frame (v0.5 A2, ADR-111).
    normals: Normals,
    /// Set between `begin_picture` and `end_picture`.
    inside: Option<Inside>,
    shaders: Shaders,
    /// Draw on this picture instead of the window ([`Self::offscreen`]).
    offscreen: Option<Offscreen>,
    /// Open layers (L2), the last on top, and a picture for each depth.
    layers: Vec<Layer>,
    layer_targets: Vec<Target>,
    /// Text measured before (v0.5): measuring walks each glyph through
    /// macroquad's font atlas, and a UI measures the same labels every
    /// frame. Emptied when the fonts change.
    measured: std::cell::RefCell<Measured>,
    /// The glyphs in macroquad's font atlases, by font (`None`:
    /// macroquad's own), size and character, and whether one was added
    /// since text was last drawn. A new glyph grows the atlas, which
    /// deletes its texture at once while text already queued this frame
    /// still points at it: see [`Self::ready_glyphs`].
    glyphs: std::cell::RefCell<(HashSet<Glyph>, bool)>,
    /// This frame's counts, and the last whole frame's (Q10, ADR-126).
    stats: RenderStats,
    last_stats: RenderStats,
    /// `draws` when the frame began.
    stats_start: u64,
    /// Whether sprites may wait in `queued` (Q10, [`Self::queue_sprite`]);
    /// off for the effect and material sprites, whose own shaders draw
    /// them.
    may_queue: bool,
    /// The sprites drawn since anything else was, as their vertices
    /// (Q10, ADR-126), and the textures they are drawn with.
    queued: Queue<[Vertex; 4]>,
    queued_textures: Vec<(u64, Texture2D)>,
}

/// Measures by font (`None`: the default), size and the screen's scale
/// (glyphs are made at it), then by text; and how many there are.
type Measured = (
    HashMap<(Option<FontId>, u16, u32), HashMap<String, TextMetrics>>,
    usize,
);

/// A glyph in a font atlas: font (`None`: macroquad's own), size, character.
type Glyph = (Option<FontId>, u16, char);

/// Measures kept at most; past it the memory starts again.
const MEASURED_MAX: usize = 8192;

/// A surface's size in whole units and whether it is sharp: what the
/// relief picture was drawn for.
type SurfaceKey = (u32, u32, bool);

/// A normal map (or a flat spot) waiting to be written into the relief
/// picture: what [`MacroquadRenderer::draw_normal_map`] noted, placed
/// as the colour draw was.
struct PendingNormal {
    /// The normal map; the colour picture for a `flat` spot.
    texture: TextureId,
    rect: macroquad::math::Rect,
    source: Option<macroquad::math::Rect>,
    /// The model matrix the colour draw had, if any.
    model: Option<Affine2>,
    basis: [f32; 4],
    flip: [f32; 4],
    flat: bool,
    /// The colour picture drawn just before for the same place: its
    /// alpha cuts the normal map's.
    mask: Option<TextureId>,
    /// A flat spot of triangles (shapes, meshes) instead of a quad, in
    /// surface units with their alpha (v0.5 P1): what a mesh drawn over
    /// a normal-mapped sprite covers is lit flat, not by the relief
    /// under it.
    triangles: Vec<Vertex>,
}

/// The relief picture: a picture the size of the light map where each
/// pixel holds the normal of what was drawn there (rgb) and whether
/// anything was (alpha).
#[derive(Default)]
struct Normals {
    target: Target,
    pending: Vec<PendingNormal>,
    /// What `pending` was noted for.
    key: Option<SurfaceKey>,
    /// What the picture was cleared and drawn for this frame.
    filled: Option<SurfaceKey>,
    /// The mask the `NormalWrite` material has this frame, and whether
    /// draws that read it wait in macroquad's queue (Q10).
    mask: Option<TextureId>,
    masked_queued: bool,
}

/// A layer being drawn on: the size of the surface under it.
struct Layer {
    target: RenderTarget,
    /// The surface's size in units, and pixels per unit.
    width: f32,
    height: f32,
    scale: f32,
    /// The box the shader sees, in units.
    area: Rect,
}

/// What draws land on now: its size in units, pixels per unit, and
/// whether it is drawn sharp (a picture's pixels).
struct Surface {
    width: f32,
    height: f32,
    scale: f32,
    sharp: bool,
}

/// The picture an off-screen renderer draws each frame on, in place of
/// the window (D5, ADR-100).
struct Offscreen {
    width: u32,
    height: u32,
    target: Target,
}

/// The picture being drawn on, and the screen state to come back to.
struct Inside {
    target: RenderTarget,
    width: f32,
    height: f32,
    clip: ClipStack,
    camera: Camera2d,
}

impl MacroquadRenderer {
    /// What measuring `text` in `font` at `size` gave before, else
    /// `measure()`'s answer, kept.
    fn measured_or(
        &self,
        font: Option<FontId>,
        text: &str,
        size: f32,
        measure: impl FnOnce() -> TextMetrics,
    ) -> TextMetrics {
        let key = (
            font,
            size as u16,
            macroquad::miniquad::window::dpi_scale().to_bits(),
        );
        if let Some(m) = self.measured.borrow().0.get(&key).and_then(|t| t.get(text)) {
            return *m;
        }
        let m = measure();
        let mut memo = self.measured.borrow_mut();
        if memo.1 >= MEASURED_MAX {
            *memo = Measured::default();
        }
        memo.0.entry(key).or_default().insert(text.to_owned(), m);
        memo.1 += 1;
        m
    }

    /// Before drawing `text`: if a glyph was added to a font atlas since
    /// text was last drawn, get the atlas ready to grow. Growing makes a
    /// new atlas texture and deletes the old one at once (macroquad 0.4),
    /// and two things must not point at the old one then:
    ///
    /// - text queued earlier in the frame, which would draw from a
    ///   deleted texture: it is drawn first;
    /// - miniquad's note of the texture bound last, which it binds again
    ///   while making the new one (its `delete_texture` leaves the note,
    ///   0.4.11): "glBindTexture called with an already deleted texture"
    ///   on the web. An empty shape, drawn from macroquad's white
    ///   texture, binds that one instead.
    fn ready_glyphs(&mut self, font: Option<FontId>, text: &str, size: u16) {
        self.note_glyphs(font, text, size);
        let glyphs = self.glyphs.get_mut();
        if !std::mem::take(&mut glyphs.1) {
            return;
        }
        let font_ref = font.and_then(|id| self.fonts.get(&id));
        // Measuring adds the glyphs to the atlas; its texture is only
        // made again when text is next drawn, after the flushes below.
        measure_text(text, font_ref, size, 1.0);
        // SAFETY: each only draws macroquad's queue, as `set_camera`
        // does; nothing else holds the context here.
        unsafe { get_internal_gl() }.flush();
        // No area, so no pixel changes, whatever blend or shader is on.
        draw_rectangle(0.0, 0.0, 0.0, 0.0, BLANK);
        unsafe { get_internal_gl() }.flush();
    }

    /// Note `text`'s glyphs in `font` at `size`: macroquad adds the new
    /// ones to the font's atlas when it measures or draws the text.
    fn note_glyphs(&self, font: Option<FontId>, text: &str, size: u16) {
        let mut glyphs = self.glyphs.borrow_mut();
        let (known, grew) = &mut *glyphs;
        for c in text.chars() {
            *grew |= known.insert((font, size, c));
        }
    }

    pub fn new() -> Self {
        Self {
            viewport: Rect::default(),
            camera: Camera2d::IDENTITY,
            draw_cam: Camera2d::IDENTITY,
            transforms: TransformStack::new(),
            model_pushed: false,
            current_z: 0.0,
            draws: 0,
            textures: HashMap::new(),
            fonts: HashMap::new(),
            next_texture: 0,
            next_font: 0,
            default_font: None,
            capabilities: vec![
                RenderFeature::AlphaBlending,
                RenderFeature::CustomShaders,
                RenderFeature::BlendModes,
                RenderFeature::Pictures,
                RenderFeature::Lights,
                RenderFeature::Shadows,
            ],
            clip: ClipStack::new(),
            circle_buffers: Default::default(),
            circle_vertices: Vec::new(),
            rounded_mesh: RoundedMesh::default(),
            blend: BlendMode::Alpha,
            looks: Looks::default(),
            canvas: Target::default(),
            grown: Target::default(),
            light_map: Target::default(),
            normals: Normals::default(),
            inside: None,
            shaders: Shaders::default(),
            layers: Vec::new(),
            layer_targets: Vec::new(),
            measured: Default::default(),
            glyphs: Default::default(),
            offscreen: None,
            stats: RenderStats::default(),
            last_stats: RenderStats::default(),
            stats_start: 0,
            may_queue: true,
            queued: Queue::default(),
            queued_textures: Vec::new(),
        }
    }

    /// What the last whole frame sent the GPU (Q10, ADR-126).
    pub fn frame_stats(&self) -> RenderStats {
        self.last_stats
    }

    /// A renderer that draws every frame on a picture of `width` ×
    /// `height` pixels instead of the window, at one pixel per unit
    /// (D5, ADR-100): `ember-editor render` and `play` read it back with
    /// [`read_pixels`](Self::read_pixels), with the window hidden. Each
    /// frame starts black, as the window does.
    pub fn offscreen(width: u32, height: u32) -> Self {
        Self {
            offscreen: Some(Offscreen {
                width: width.max(1),
                height: height.max(1),
                target: Target::default(),
            }),
            ..Self::new()
        }
    }

    /// The last frame drawn by an [`offscreen`](Self::offscreen)
    /// renderer, top row first, every pixel opaque (as the window shows
    /// it). `None` for a renderer that draws on the window, or before
    /// its first frame.
    pub fn read_pixels(&mut self) -> Option<Image> {
        self.draw_queued();
        let (w, h, target) = self.offscreen.as_ref()?.target.get()?.clone();
        // SAFETY: as in `apply_scissor`. The flush runs the draws still
        // batched, so the picture holds the whole frame.
        unsafe { get_internal_gl() }.flush();
        let data = target.texture.get_texture_data();
        let row = w as usize * 4;
        let mut bytes = Vec::with_capacity(data.bytes.len());
        // A picture's rows are stored bottom first.
        for y in (0..h as usize).rev() {
            bytes.extend_from_slice(data.bytes.get(y * row..(y + 1) * row)?);
        }
        for alpha in bytes.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        Image::from_rgba8(w, h, bytes)
    }

    /// Run the draws still batched and wait until the GPU has drawn
    /// them (`glFinish`): what `ember-editor perf` times as a frame's
    /// whole cost (ADR-124). It stalls the pipeline on purpose; a game
    /// never calls it.
    pub fn wait_for_gpu(&mut self) {
        self.draw_queued();
        // SAFETY: as in `apply_scissor`.
        unsafe { get_internal_gl() }.flush();
        // SAFETY: a plain GL call on the thread that owns the context,
        // between draws.
        #[cfg(not(target_arch = "wasm32"))]
        unsafe {
            macroquad::miniquad::gl::glFinish();
        }
    }

    /// Adopt a font loaded externally (e.g., before the loop on wasm).
    /// See ADR-020.
    pub fn adopt_font(&mut self, font: Font) -> FontId {
        self.next_font += 1;
        let id = FontId::new(self.next_font);
        self.fonts.insert(id, font);
        id
    }

    /// The surface's size as the relief picture keys it.
    fn surface_key(&self) -> SurfaceKey {
        let s = self.surface();
        (s.width.ceil() as u32, s.height.ceil() as u32, s.sharp)
    }

    /// Note a normal map, or a `flat` spot where a sprite with none was
    /// drawn over one that has (it shows the flat normal there), to be
    /// written into the relief picture when the lights are drawn.
    fn note_normal(&mut self, texture: TextureId, dst: Rect, src: Option<Rect>, flat: bool) {
        // Over a layer, or in a blend that is not the plain one, the
        // relief is not kept: the light shades such draws flat.
        if !self.layers.is_empty() || self.blend != BlendMode::Alpha {
            return;
        }
        let key = self.surface_key();
        if flat && self.normals.filled != Some(key) && self.normals.pending.is_empty() {
            return; // nothing under it to cover
        }
        if self.normals.key != Some(key) {
            self.normals.pending.clear();
            self.normals.key = Some(key);
        }
        let rect = rect_to_mq(self.draw_cam.rect_to_screen(dst));
        let current = self.transforms.current();
        let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
        let src_mq = src.map(rect_to_mq);
        let (sx, sy) = src.map_or((1.0, 1.0), |r| (sign(r.w), sign(r.h)));
        // The colour draw just before this one, for the same place,
        // was a flat spot this replaces; its picture is the mask.
        let mut mask = None;
        if !flat
            && let Some(last) = self.normals.pending.last()
            && last.flat
            && last.triangles.is_empty()
            && last.rect == rect
        {
            mask = self.normals.pending.pop().map(|p| p.texture);
        }
        self.normals.pending.push(PendingNormal {
            texture,
            rect,
            source: src_mq,
            model: self.model_pushed.then(|| self.camera.to_affine() * current),
            basis: looks::normal_basis(current.matrix2.x_axis, current.matrix2.y_axis),
            flip: [
                sx,
                sy,
                if flat { 1.0 } else { 0.0 },
                if mask.is_some() { 1.0 } else { 0.0 },
            ],
            flat,
            mask,
            triangles: Vec::new(),
        });
    }

    /// Note the triangles `vertices` (surface units) as a flat spot over
    /// the relief picture, as [`note_normal`](Self::note_normal) does for
    /// a sprite: only when something is under it to cover.
    fn note_flat_triangles(&mut self, vertices: &[Vertex]) {
        if !self.layers.is_empty() || self.blend != BlendMode::Alpha || vertices.is_empty() {
            return;
        }
        let key = self.surface_key();
        if self.normals.filled != Some(key) && self.normals.pending.is_empty() {
            return;
        }
        if self.normals.key != Some(key) {
            self.normals.pending.clear();
            self.normals.key = Some(key);
        }
        let current = self.transforms.current();
        self.normals.pending.push(PendingNormal {
            texture: TextureId::new(0),
            rect: macroquad::math::Rect::new(0.0, 0.0, 0.0, 0.0),
            source: None,
            model: self.model_pushed.then(|| self.camera.to_affine() * current),
            basis: [1.0, 0.0, 0.0, 1.0],
            flip: [1.0, 1.0, 1.0, 0.0],
            flat: true,
            mask: None,
            triangles: vertices.to_vec(),
        });
    }

    /// Write what was noted into the relief picture, a pixel per pixel
    /// of the light map, and give the picture if anything is in it.
    fn flush_normals(&mut self, per: f32) -> Option<RenderTarget> {
        let key = self.surface_key();
        let pending = std::mem::take(&mut self.normals.pending);
        let drawn = self.normals.filled == Some(key);
        if pending.is_empty() || self.normals.key != Some(key) {
            return drawn
                .then(|| self.normals.target.get().map(|(_, _, t)| t.clone()))
                .flatten();
        }
        let material = self.looks.material(Kind::NormalWrite)?;
        let s = self.surface();
        let size = |v: f32| ((v * per).ceil() as u32).max(1);
        let target = self
            .normals
            .target
            .sized(size(s.width), size(s.height), FilterMode::Nearest);
        self.unmodel();
        set_camera(&looks::over(&target, s.width, s.height));
        self.stats.target_switches += 1;
        // SAFETY: as in `apply_scissor`.
        unsafe { get_internal_gl() }.quad_gl.scissor(None);
        if !drawn {
            // Alpha 0: nothing here has a normal, the light shades it flat.
            clear_background(macroquad::color::Color::new(0.5, 0.5, 1.0, 0.0));
        }
        gl_use_material(&material);
        // Normal maps that need the same uniforms and mask go into one
        // draw call (Q10, ADR-126): a uniform is set only when it
        // changes (setting one starts a draw call), and the queue is
        // drawn only before the mask changes, since macroquad reads a
        // material's textures when it draws its queue, not per draw.
        let mut uniforms = None;
        for p in pending {
            if !p.triangles.is_empty() {
                if uniforms != Some((p.basis, p.flip)) {
                    material.set_uniform("basis", p.basis);
                    material.set_uniform("flip", p.flip);
                    uniforms = Some((p.basis, p.flip));
                    self.stats.material_changes += 1;
                }
                self.stats.vertices += p.triangles.len() as u64;
                if let Some(m) = p.model {
                    Self::model_matrix(Some(m));
                }
                // SAFETY: as in `apply_scissor`.
                let gl = unsafe { get_internal_gl() };
                gl.quad_gl.texture(None);
                gl.quad_gl.draw_mode(DrawMode::Triangles);
                for chunk in p.triangles.chunks(TRIANGLE_BATCH) {
                    let indices: Vec<u16> = (0..chunk.len() as u16).collect();
                    gl.quad_gl.geometry(chunk, &indices);
                }
                if p.model.is_some() {
                    Self::model_matrix(None);
                }
                continue;
            }
            let Ok(texture) = self.texture(p.texture).cloned() else {
                continue;
            };
            if uniforms != Some((p.basis, p.flip)) {
                material.set_uniform("basis", p.basis);
                material.set_uniform("flip", p.flip);
                uniforms = Some((p.basis, p.flip));
                self.stats.material_changes += 1;
            }
            self.stats.vertices += 4;
            if let Some(id) = p.mask
                && self.normals.mask != Some(id)
                && let Ok(m) = self.texture(id).cloned()
            {
                if self.normals.masked_queued {
                    // SAFETY: as in `apply_scissor`.
                    unsafe { get_internal_gl() }.flush();
                    self.stats.flushes += 1;
                }
                material.set_texture("Mask", m);
                self.normals.mask = Some(id);
                self.normals.masked_queued = false;
                self.stats.material_changes += 1;
            }
            if p.mask.is_some() {
                self.normals.masked_queued = true;
            }
            if let Some(m) = p.model {
                Self::model_matrix(Some(m));
            }
            draw_texture_ex(
                &texture,
                p.rect.x,
                p.rect.y,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(p.rect.w, p.rect.h)),
                    source: p.source,
                    ..Default::default()
                },
            );
            if p.model.is_some() {
                Self::model_matrix(None);
            }
        }
        self.normals.filled = Some(key);
        Some(target)
    }

    fn texture(&self, id: TextureId) -> Result<&Texture2D, ServerError> {
        self.textures.get(&id).ok_or(ServerError::UnknownHandle)
    }

    fn font(&self, id: FontId) -> Result<&Font, ServerError> {
        self.fonts.get(&id).ok_or(ServerError::UnknownHandle)
    }

    /// Apply `clip` (screen pixels, top-left origin) as the GL scissor;
    /// `None` disables it. Same call as jade-garden's help modal.
    fn apply_scissor(&self, clip: Option<Rect>) {
        // Clip rects are in logical pixels; the GL scissor wants physical
        // ones, which differ on a high-DPI window (ADR-047), not in a
        // picture.
        let dpi = self.surface().scale;
        let scissor = clip.map(|r| scissor_box(r, dpi));
        // SAFETY: `get_internal_gl` is unsafe because it exposes macroquad's
        // internal GL state. We only set the scissor between draw calls, on
        // the main thread, and never hold the reference past this call.
        let gl = unsafe { get_internal_gl() };
        gl.quad_gl.scissor(scissor);
    }

    /// Draw on the screen, the picture between `begin_picture` and
    /// `end_picture`, or the top layer, again.
    fn back_to_surface(&self) {
        match (self.layers.last(), &self.inside) {
            (Some(l), _) => set_camera(&looks::over(&l.target, l.width, l.height)),
            (None, Some(p)) => set_camera(&looks::over(&p.target, p.width, p.height)),
            (None, None) => match self.offscreen.as_ref().and_then(|s| s.target.get()) {
                Some((w, h, target)) => set_camera(&looks::over(target, *w as f32, *h as f32)),
                None => set_default_camera(),
            },
        }
        self.apply_scissor(self.clip.current());
    }

    /// What draws land on now.
    fn surface(&self) -> Surface {
        match (self.layers.last(), &self.inside) {
            (Some(l), p) => Surface {
                width: l.width,
                height: l.height,
                scale: l.scale,
                sharp: p.is_some(),
            },
            (None, Some(p)) => Surface {
                width: p.width,
                height: p.height,
                scale: 1.0,
                sharp: true,
            },
            (None, None) => match &self.offscreen {
                // An off-screen picture is at one pixel per unit (D5).
                Some(o) => Surface {
                    width: o.width as f32,
                    height: o.height as f32,
                    scale: 1.0,
                    sharp: false,
                },
                None => Surface {
                    width: screen_width(),
                    height: screen_height(),
                    scale: macroquad::window::screen_dpi_scale(),
                    sharp: false,
                },
            },
        }
    }

    /// Take the node transform off macroquad's model matrix, to draw in
    /// the surface's units; [`sync_transform`](Self::sync_transform)
    /// puts it back.
    fn unmodel(&mut self) {
        self.draw_queued();
        if self.model_pushed {
            Self::model_matrix(None);
            self.model_pushed = false;
        }
    }

    /// Draw with the light map's `kind` from now on, unless it is in use.
    fn use_kind(&mut self, kind: Kind, in_use: &mut Option<Kind>) {
        if *in_use != Some(kind)
            && let Some(m) = self.looks.material(kind)
        {
            gl_use_material(&m);
            *in_use = Some(kind);
            self.stats.material_changes += 1;
        }
    }

    /// Recompute how draws are placed after the camera or the node
    /// transform changed (ADR-064). A translation plus a positive uniform
    /// scale folds into `draw_cam`, so the common case draws exactly as
    /// before; anything else goes through macroquad's model matrix, with
    /// the camera folded into it.
    fn sync_transform(&mut self) {
        let current = self.transforms.current();
        let folded = self.camera.folded(current);
        if self.model_pushed {
            Self::model_matrix(None);
            self.model_pushed = false;
        }
        match folded {
            Some(cam) => self.draw_cam = cam,
            None => {
                self.draw_cam = Camera2d::IDENTITY;
                Self::model_matrix(Some(self.camera.to_affine() * current));
                self.model_pushed = true;
            }
        }
    }

    /// Where a line of text starts on screen, on a whole pixel when the
    /// draw camera places it ([`snap_text`]). Under a model matrix
    /// (rotation, a flip) the glyphs land between pixels anyway, so the
    /// origin is left alone.
    fn text_origin(&self, pos: Vec2) -> Vec2 {
        let p = self.draw_cam.world_to_screen(pos);
        if self.model_pushed {
            return p;
        }
        snap_text(p, self.surface().scale)
    }

    /// Screen pixels (physical ones) one unit covers now: through the
    /// draw camera, or the model matrix while one is pushed.
    fn pixels_per_unit(&self) -> f32 {
        let units = if self.model_pushed {
            let m = (self.camera.to_affine() * self.transforms.current()).matrix2;
            m.x_axis.length().max(m.y_axis.length())
        } else {
            self.draw_cam.length(1.0)
        };
        units * self.surface().scale
    }

    /// A rounded rect (filled, or a band `stroke` thick inside its edge)
    /// as one mesh. Its edge fades over one physical pixel, so corners
    /// are smooth without multisampling and an edge on a pixel boundary
    /// is as sharp as `draw_rectangle`'s; `fade` (units, each side of the
    /// edge) widens that for a soft rect. A sharp picture's pixels get
    /// no fade.
    fn draw_rounded(
        &mut self,
        rect: Rect,
        radius: f32,
        stroke: Option<f32>,
        fade: Option<f32>,
        color: Color,
    ) {
        self.begin_draw();
        let pixels = self.pixels_per_unit();
        if !(pixels.is_finite() && pixels > 0.0) {
            return;
        }
        let edge = if self.surface().sharp {
            0.0
        } else {
            0.5 / pixels
        };
        let feather = fade.map_or(edge, |f| f.max(edge));
        let segments = rounded::corner_segments(rounded::clamp_radius(rect, radius) * pixels);
        let mut mesh = std::mem::take(&mut self.rounded_mesh);
        mesh.build(rect, radius, stroke, feather, segments);
        let mq = color_to_mq(color);
        let cam = self.draw_cam;
        let mut verts = std::mem::take(&mut self.circle_vertices);
        verts.clear();
        verts.extend(mesh.points.iter().zip(&mesh.alphas).map(|(p, a)| {
            let p = cam.world_to_screen(*p);
            Vertex {
                position: vec3(p.x, p.y, 0.0),
                uv: vec2(0.0, 0.0),
                color: [
                    (mq.r * 255.0) as u8,
                    (mq.g * 255.0) as u8,
                    (mq.b * 255.0) as u8,
                    (mq.a * a * 255.0) as u8,
                ],
                normal: vec4(0.0, 0.0, 0.0, 0.0),
            }
        }));
        if !mesh.indices.is_empty() {
            // SAFETY: as in `apply_scissor`: main thread, between draw
            // calls, the reference is not held past this call.
            let gl = unsafe { get_internal_gl() };
            gl.quad_gl.texture(None);
            gl.quad_gl.draw_mode(DrawMode::Triangles);
            gl.quad_gl.geometry(&verts, &mesh.indices);
        }
        self.circle_vertices = verts;
        self.rounded_mesh = mesh;
    }

    /// Queue a sprite (Q10, ADR-126): it waits with the sprites around
    /// it until something else is drawn, then [`Self::draw_queued`]
    /// draws them in as few draw calls as the picture allows. Under a
    /// model matrix (a turn, a flip) the sprite keeps the matrix's turn
    /// and scale, which sprites under one parent share, and gives its
    /// move with each vertex ([`Kind::Placed`]'s shader puts it back):
    /// the GPU gets the same numbers as before and draws the same
    /// pixels, without a draw call per matrix. The corners are
    /// macroquad's own ([`batch::sprite_corners`]). `false` when the
    /// sprite cannot wait (another blend, a layer).
    fn queue_sprite(
        &mut self,
        texture: TextureId,
        tex: &Texture2D,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
    ) -> bool {
        if !self.may_queue || self.blend != BlendMode::Alpha || self.looks.layered {
            return false;
        }
        let corners = batch::sprite_corners(
            (tex.width(), tex.height()),
            (dst.x, dst.y, dst.w, dst.h),
            src.map(|r| (r.x, r.y, r.w, r.h)),
        );
        let color = color_to_mq(tint);
        let model = self
            .model_pushed
            .then(|| self.camera.to_affine() * self.transforms.current());
        let mut quad = [(0.0, 0.0); 4];
        let mut vertices = [Vertex::new(0.0, 0.0, 0.0, 0.0, 0.0, color); 4];
        for (i, (x, y, u, v)) in corners.into_iter().enumerate() {
            let mut vertex = Vertex::new(x, y, 0.0, u, v, color);
            quad[i] = match model {
                Some(m) => {
                    vertex.normal = vec4(m.translation.x, m.translation.y, 0.0, 0.0);
                    m.transform_point2(Vec2::new(x, y)).into()
                }
                None => (x, y),
            };
            vertices[i] = vertex;
        }
        if model.is_some() {
            self.stats.placed += 1;
        }
        let kind = queue::Kind {
            texture: texture.raw(),
            turn: model.map(|m| m.matrix2.to_cols_array()),
        };
        if !self
            .queued_textures
            .iter()
            .any(|(id, _)| *id == kind.texture)
        {
            self.queued_textures.push((kind.texture, tex.clone()));
        }
        let s = self.surface();
        self.queued.push(kind, quad, vertices, s.width, s.height);
        true
    }

    /// Draw the queued sprites, batch by batch, and empty the queue. The
    /// model matrix and the blend's material are as they were after.
    fn draw_queued(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let placed = self.looks.material(Kind::Placed);
        // Off comes this transform's model matrix: each batch has its own.
        if self.model_pushed {
            Self::model_matrix(None);
        }
        let mut last: Option<queue::Kind> = None;
        let mut batches = 0;
        let mut queued = std::mem::take(&mut self.queued);
        for (kind, sprites) in queued.batches() {
            batches += 1;
            if last.is_some_and(|l| l.texture != kind.texture) {
                self.stats.texture_switches += 1;
            }
            if last.is_none_or(|l| l.turn != kind.turn) {
                if last.is_some_and(|l| l.turn.is_some()) {
                    Self::model_matrix(None);
                }
                match (kind.turn, &placed) {
                    (Some(turn), Some(material)) => {
                        let linear = glam::Mat2::from_cols_array(&turn);
                        Self::model_matrix(Some(Affine2::from_mat2(linear)));
                        gl_use_material(material);
                    }
                    _ => gl_use_default_material(),
                }
            }
            last = Some(kind);
            let texture = self
                .queued_textures
                .iter()
                .find(|(id, _)| *id == kind.texture)
                .map(|(_, t)| t);
            // SAFETY: as in `apply_scissor`: main thread, between draw
            // calls, the reference is not held past this call.
            let gl = unsafe { get_internal_gl() };
            gl.quad_gl.draw_mode(DrawMode::Triangles);
            gl.quad_gl.texture(texture);
            for vertices in sprites {
                gl.quad_gl.geometry(vertices, &batch::QUAD_INDICES);
            }
        }
        self.stats.batches += batches;
        if last.is_some_and(|l| l.turn.is_some()) {
            Self::model_matrix(None);
        }
        queued.clear();
        self.queued = queued;
        self.queued_textures.clear();
        if self.model_pushed {
            Self::model_matrix(Some(self.camera.to_affine() * self.transforms.current()));
        }
        self.looks.use_blend(self.blend);
    }

    /// Count a draw request, and draw the queued sprites before it.
    fn begin_draw(&mut self) {
        self.draws += 1;
        self.draw_queued();
    }

    /// Push `m` as macroquad's model matrix, or pop the one pushed.
    fn model_matrix(m: Option<Affine2>) {
        // SAFETY: as in `apply_scissor`: main thread, between draw calls,
        // the reference is not held past this call.
        let gl = unsafe { get_internal_gl() };
        match m {
            Some(m) => gl.quad_gl.push_model_matrix(affine_to_mat4(m)),
            None => gl.quad_gl.pop_model_matrix(),
        }
    }
}

/// `r` grown by `by` on every side.
fn grow(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + by * 2.0, r.h + by * 2.0)
}

/// Where `a` and `b` overlap, if they do.
fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// `area` (surface units) drawn from the same place of a `w` × `h`
/// surface's picture, whose rows are stored bottom first.
fn quad(texture: Option<&Texture2D>, area: Rect, w: f32, h: f32) {
    let white = macroquad::color::Color::new(1.0, 1.0, 1.0, 1.0);
    let (x0, y0, x1, y1) = (area.x, area.y, area.x + area.w, area.y + area.h);
    let (u0, u1) = (x0 / w, x1 / w);
    let (v0, v1) = (1.0 - y0 / h, 1.0 - y1 / h);
    let vertices = [
        Vertex::new(x0, y0, 0.0, u0, v0, white),
        Vertex::new(x1, y0, 0.0, u1, v0, white),
        Vertex::new(x1, y1, 0.0, u1, v1, white),
        Vertex::new(x0, y1, 0.0, u0, v1, white),
    ];
    // SAFETY: as in `apply_scissor`: main thread, between draw calls,
    // the reference is not held past this call.
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.texture(texture);
    gl.quad_gl.draw_mode(DrawMode::Triangles);
    gl.quad_gl.geometry(&vertices, &[0, 1, 2, 0, 2, 3]);
}

/// A 2D affine map as the 4×4 matrix macroquad multiplies vertices by.
fn affine_to_mat4(m: Affine2) -> Mat4 {
    let (x, y, t) = (m.matrix2.x_axis, m.matrix2.y_axis, m.translation);
    Mat4::from_cols(
        Vec4::new(x.x, x.y, 0.0, 0.0),
        Vec4::new(y.x, y.y, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(t.x, t.y, 0.0, 1.0),
    )
}

/// Vertices of one `draw_triangles` batch: whole triangles, far under
/// macroquad's per-draw vertex cap.
const TRIANGLE_BATCH: usize = 3 * 1000;

/// A logical clip rect as the GL scissor box `(x, y, w, h)` in physical
/// pixels, grown outward to whole pixels.
/// A DPI scale as `pixel_density` reports it: a missing (zero, NaN)
/// one reads as 1.
fn density(dpi: f32) -> f32 {
    if dpi > 0.0 { dpi } else { 1.0 }
}

/// A text origin in screen units, moved to the nearest whole pixel of a
/// surface with `scale` pixels per unit. Glyphs are drawn from their
/// atlas with linear filtering, so an origin on a half pixel (a centred
/// line an odd number of pixels wide) smears every stroke over two
/// pixels at half strength. A bad scale leaves the origin as it is.
fn snap_text(p: Vec2, scale: f32) -> Vec2 {
    if !(scale.is_finite() && scale > 0.0) {
        return p;
    }
    (p * scale).round() / scale
}

fn scissor_box(r: Rect, dpi: f32) -> (i32, i32, i32, i32) {
    let x0 = (r.x * dpi).floor();
    let y0 = (r.y * dpi).floor();
    let x1 = ((r.x + r.w) * dpi).ceil();
    let y1 = ((r.y + r.h) * dpi).ceil();
    (x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
}

impl Default for MacroquadRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl MacroquadRenderer {
    /// Draw the light map of `lights` over `ambient`, then lay it over
    /// the surface with `over` (multiply: the darkness; unlit: what the
    /// lights must not reach, ADR-129). The caller has called
    /// `begin_draw`.
    fn lights_over(
        &mut self,
        ambient: Color,
        lights: &[Light],
        shadows: &[Outlines],
        over: &macroquad::material::Material,
    ) {
        if self.looks.material(Kind::Add).is_none() {
            return;
        }
        // The map covers the whole surface: one pixel per canvas pixel in
        // a picture, half the window's otherwise (light is soft).
        let surface = self.surface();
        let (w, h) = (surface.width, surface.height);
        // With normal maps in the scene the light map has the pixels of
        // the screen, as the relief picture does (v0.5 A2, ADR-111).
        let full = if surface.sharp { 1.0 } else { surface.scale };
        let relief = match (
            self.flush_normals(full),
            self.looks.material(Kind::AddLit),
            self.looks.material(Kind::ThroughLit),
        ) {
            (Some(t), Some(_), Some(_)) => Some(t),
            _ => None,
        };
        let per = if relief.is_some() {
            full
        } else if surface.sharp {
            1.0
        } else {
            0.5 * surface.scale
        };
        let (add_kind, through_kind) = if relief.is_some() {
            (Kind::AddLit, Kind::ThroughLit)
        } else {
            (Kind::Add, Kind::Through)
        };
        let size = |v: f32| ((v * per).ceil() as u32).max(1);
        let map = self.light_map.sized(size(w), size(h), FilterMode::Linear);
        // Lights are placed by the camera alone, not by a node's transform.
        self.unmodel();
        set_camera(&looks::over(&map, w, h));
        self.stats.target_switches += 2;
        // SAFETY: as in `apply_scissor`.
        unsafe { get_internal_gl() }.quad_gl.scissor(None);
        // Alpha 1 everywhere: no shadow yet (ADR-101).
        clear_background(color_to_mq(Color::rgba(
            ambient.r, ambient.g, ambient.b, 1.0,
        )));
        let glow = self.looks.glow();
        let surface = Rect::new(0.0, 0.0, w, h);
        let mut in_use = None;
        for (i, light) in lights.iter().enumerate() {
            if !surface.intersects(&self.camera.rect_to_screen(light.bounds())) {
                continue;
            }
            // What stops it, through the camera: convex pieces, alpha 0 in
            // the map while it is drawn, then 1 again.
            let pieces = match shadows.get(i) {
                Some(casters) if light.shadows && !casters.is_empty() => {
                    looks::shadow_pieces(&casters.shadows(light.center, light.radius), |p| {
                        self.camera.world_to_screen(p)
                    })
                }
                _ => Vec::new(),
            };
            let shaded = !pieces.is_empty()
                && self.looks.material(Kind::ShadowMask).is_some()
                && self.looks.material(through_kind).is_some();
            // Soft edges, outside the hard ones (ADR-105).
            let soft = match shadows.get(i) {
                Some(casters)
                    if shaded
                        && light.blur > 0.0
                        && self.looks.material(Kind::Penumbra).is_some() =>
                {
                    let wedges = casters.penumbrae(light.center, light.radius, light.blur);
                    looks::penumbra_vertices(&wedges, |p| self.camera.world_to_screen(p))
                }
                _ => Vec::new(),
            };
            if shaded {
                let piece_vertices: usize = pieces.iter().map(|p| p.0.len()).sum();
                self.stats.vertices += 2 * (piece_vertices + soft.len()) as u64;
                self.use_kind(Kind::ShadowMask, &mut in_use);
                looks::draw_pieces(&pieces, 0.0);
                if !soft.is_empty() {
                    self.use_kind(Kind::Penumbra, &mut in_use);
                    looks::draw_penumbrae(&soft);
                }
                self.use_kind(through_kind, &mut in_use);
            } else {
                self.use_kind(add_kind, &mut in_use);
            }
            let (center, radius) = (
                self.camera.world_to_screen(light.center),
                self.camera.length(light.radius),
            );
            if let Some(normals) = &relief
                && let Some(m) = self.looks.material(add_kind)
                && let Some(t) = self.looks.material(through_kind)
            {
                let height = self.camera.length(light.height);
                self.stats.material_changes += 6;
                for m in [m, t] {
                    m.set_uniform("light", [center.x, center.y, height.max(0.001), 0.0]);
                    m.set_uniform("view", [w, h, 0.0, 0.0]);
                    m.set_texture("Normals", normals.texture.clone());
                }
            }
            let (points, indices) = looks::light_mesh(light, center, radius);
            // A colour holds up to 1: a stronger light is drawn again.
            let mut left = light.energy.min(8.0);
            while left > 0.0 {
                let e = left.min(1.0);
                left -= 1.0;
                let vertices: Vec<Vertex> = points
                    .iter()
                    .map(|(p, uv, strength)| {
                        let c = light.color;
                        let color = macroquad::color::Color::new(c.r, c.g, c.b, e * strength);
                        Vertex::new(p.x, p.y, 0.0, uv.x, uv.y, color)
                    })
                    .collect();
                self.stats.vertices += vertices.len() as u64;
                // SAFETY: as in `apply_scissor`.
                let gl = unsafe { get_internal_gl() };
                gl.quad_gl.texture(Some(&glow));
                gl.quad_gl.draw_mode(DrawMode::Triangles);
                gl.quad_gl.geometry(&vertices, &indices);
            }
            if shaded {
                self.use_kind(Kind::ShadowMask, &mut in_use);
                looks::draw_pieces(&pieces, 1.0);
                looks::draw_penumbrae(&soft);
            }
        }
        self.back_to_surface();
        gl_use_material(over);
        looks::draw_target(&map.texture, macroquad::math::Rect::new(0.0, 0.0, w, h));
        self.looks.use_blend(self.blend);
        self.sync_transform();
    }
}

impl RenderingServer for MacroquadRenderer {
    fn begin_frame(&mut self, viewport: Rect) {
        self.last_stats = std::mem::take(&mut self.stats);
        self.stats_start = self.draws;
        self.shaders.new_frame();
        self.normals.pending.clear();
        self.normals.key = None;
        self.normals.filled = None;
        self.normals.mask = None;
        self.normals.masked_queued = false;
        self.viewport = viewport;
        self.clip.clear();
        if let Some(s) = &mut self.offscreen {
            s.target.sized(s.width, s.height, FilterMode::Nearest);
            self.back_to_surface();
            clear_background(BLACK);
        }
        self.apply_scissor(None);
        self.transforms.clear();
        self.sync_transform();
        self.set_blend(BlendMode::Alpha);
    }

    fn end_frame(&mut self) {
        self.draw_queued();
        self.stats.draws = self.draws - self.stats_start;
        if !self.layers.is_empty() {
            // Unbalanced: what they held is dropped.
            self.layers.clear();
            self.looks.layered = false;
            self.back_to_surface();
        }
        if self.inside.is_some() {
            self.end_picture();
        }
        self.set_blend(BlendMode::Alpha);
        // The MainLoop calls next_frame().await. An unbalanced push must
        // not leak into the next frame or into macroquad's own drawing.
        if self.clip.depth() > 0 {
            self.clip.clear();
            self.apply_scissor(None);
        }
        if self.transforms.depth() > 0 {
            self.transforms.clear();
            self.sync_transform();
        }
    }

    fn set_clear_color(&mut self, color: Color) {
        clear_background(color_to_mq(color));
    }

    fn viewport(&self) -> Rect {
        self.viewport
    }

    fn set_camera(&mut self, camera: Camera2d) {
        self.draw_queued();
        self.camera = camera;
        self.sync_transform();
    }

    fn camera(&self) -> Camera2d {
        self.camera
    }

    fn set_z(&mut self, z: f32) {
        self.current_z = z;
    }

    fn current_z(&self) -> f32 {
        self.current_z
    }

    fn push_clip_rect(&mut self, rect: Rect) {
        self.draw_queued();
        let effective = self.clip.push(rect);
        self.apply_scissor(Some(effective));
    }

    fn pop_clip_rect(&mut self) {
        self.draw_queued();
        let current = self.clip.pop();
        self.apply_scissor(current);
    }

    fn clip_rect(&self) -> Option<Rect> {
        self.clip.current()
    }

    fn visible_area(&self) -> Option<Rect> {
        let s = self.surface();
        let window = Rect::new(0.0, 0.0, s.width, s.height);
        Some(self.clip.current().unwrap_or(window))
    }

    fn push_transform(&mut self, t: Affine2) {
        self.transforms.push(t);
        self.sync_transform();
    }

    fn pop_transform(&mut self) {
        if self.transforms.depth() == 0 {
            return;
        }
        self.transforms.pop();
        self.sync_transform();
    }

    fn transform(&self) -> Affine2 {
        self.transforms.current()
    }

    fn draw_rect(&mut self, rect: Rect, color: Color) {
        self.begin_draw();
        let r = self.draw_cam.rect_to_screen(rect);
        draw_rectangle(r.x, r.y, r.w, r.h, color_to_mq(color));
        if !self.normals.pending.is_empty() || self.normals.filled.is_some() {
            let mq = color_to_mq(color);
            let c = [255, 255, 255, (mq.a * 255.0) as u8];
            let v = |x: f32, y: f32| Vertex {
                position: vec3(x, y, 0.0),
                uv: vec2(0.0, 0.0),
                color: c,
                normal: vec4(0.0, 0.0, 0.0, 0.0),
            };
            let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
            let quad = [
                v(x0, y0),
                v(x1, y0),
                v(x1, y1),
                v(x0, y0),
                v(x1, y1),
                v(x0, y1),
            ];
            self.note_flat_triangles(&quad);
        }
    }

    fn draw_rect_outline(&mut self, rect: Rect, thickness: f32, color: Color) {
        self.begin_draw();
        let r = self.draw_cam.rect_to_screen(rect);
        let t = self.draw_cam.length(thickness);
        draw_rectangle_lines(r.x, r.y, r.w, r.h, t, color_to_mq(color));
    }

    fn draw_rect_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        if rounded::clamp_radius(rect, radius) <= 0.0 {
            self.draw_rect(rect, color);
            return;
        }
        self.draw_rounded(rect, radius, None, None, color);
    }

    fn draw_rect_rounded_outline(&mut self, rect: Rect, radius: f32, thickness: f32, color: Color) {
        if rounded::clamp_radius(rect, radius) <= 0.0 {
            self.draw_rect_outline(rect, thickness, color);
            return;
        }
        // macroquad's `draw_rectangle_lines` lays half the thickness
        // inside the rect: the same here, so a rounded border is as heavy
        // as a square one beside it.
        self.draw_rounded(rect, radius, Some(thickness / 2.0), None, color);
    }

    fn draw_rect_soft(&mut self, rect: Rect, radius: f32, softness: f32, color: Color) {
        if softness.is_nan() || softness <= 0.0 {
            self.draw_rect_rounded(rect, radius, color);
            return;
        }
        self.draw_rounded(rect, radius, None, Some(softness / 2.0), color);
    }

    fn draw_rect_rotated(&mut self, rect: Rect, rotation_radians: f32, color: Color) {
        self.begin_draw();
        let r = self.draw_cam.rect_to_screen(rect);
        draw_rectangle_ex(
            r.x,
            r.y,
            r.w,
            r.h,
            DrawRectangleParams {
                offset: vec2(0.5, 0.5),
                rotation: rotation_radians,
                color: color_to_mq(color),
            },
        );
    }

    fn draw_circle(&mut self, center: Vec2, radius: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let r = self.draw_cam.length(radius);
        draw_circle(c.x, c.y, r, color_to_mq(color));
    }

    fn draw_circles(&mut self, circles: &[Circle]) {
        self.begin_draw();
        if circles.is_empty() {
            return;
        }
        // Circles go through the draw camera to screen pixels, unless a
        // model matrix is pushed (rotation, flips): then its largest axis
        // says how many pixels a unit of radius covers.
        let pixels = if self.model_pushed {
            let m = (self.camera.to_affine() * self.transforms.current()).matrix2;
            m.x_axis.length().max(m.y_axis.length())
        } else {
            1.0
        };
        let cam = self.draw_cam;
        let screen = circles.iter().map(|c| {
            let p = cam.world_to_screen(c.center);
            let mq = color_to_mq(c.color);
            batch::ScreenCircle {
                x: p.x,
                y: p.y,
                radius: cam.length(c.radius),
                color: [
                    (mq.r * 255.0) as u8,
                    (mq.g * 255.0) as u8,
                    (mq.b * 255.0) as u8,
                    (mq.a * 255.0) as u8,
                ],
            }
        });
        let mut verts = std::mem::take(&mut self.circle_vertices);
        // SAFETY: as in `apply_scissor`: main thread, between draw
        // calls, the reference is not held past this call.
        let gl = unsafe { get_internal_gl() };
        gl.quad_gl.texture(None);
        gl.quad_gl.draw_mode(DrawMode::Triangles);
        batch::tessellate(
            screen,
            pixels,
            &mut self.circle_buffers,
            |points, indices| {
                verts.clear();
                verts.extend(points.iter().map(|p| Vertex {
                    position: vec3(p.x, p.y, 0.0),
                    uv: vec2(p.u, p.v),
                    color: p.color,
                    normal: vec4(0.0, 0.0, 0.0, 0.0),
                }));
                gl.quad_gl.geometry(&verts, indices);
            },
        );
        self.circle_vertices = verts;
    }

    fn draw_circle_outline(&mut self, center: Vec2, radius: f32, thickness: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let (r, t) = (
            self.draw_cam.length(radius),
            self.draw_cam.length(thickness),
        );
        draw_circle_lines(c.x, c.y, r, t, color_to_mq(color));
    }

    fn draw_regular_polygon(
        &mut self,
        center: Vec2,
        sides: u8,
        radius: f32,
        rotation: f32,
        color: Color,
    ) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let r = self.draw_cam.length(radius);
        draw_poly(
            c.x,
            c.y,
            sides,
            r,
            rotation.to_degrees(),
            color_to_mq(color),
        );
    }

    fn draw_regular_polygon_outline(
        &mut self,
        center: Vec2,
        sides: u8,
        radius: f32,
        rotation: f32,
        thickness: f32,
        color: Color,
    ) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let (r, t) = (
            self.draw_cam.length(radius),
            self.draw_cam.length(thickness),
        );
        let deg = rotation.to_degrees();
        draw_poly_lines(c.x, c.y, sides, r, deg, t, color_to_mq(color));
    }

    fn draw_arc(
        &mut self,
        center: Vec2,
        radius: f32,
        start: f32,
        sweep: f32,
        thickness: f32,
        segments: u8,
        color: Color,
    ) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let (r, t) = (
            self.draw_cam.length(radius),
            self.draw_cam.length(thickness),
        );
        let (from, arc) = (start.to_degrees(), sweep.to_degrees());
        draw_arc(c.x, c.y, segments, r, from, t, arc, color_to_mq(color));
    }

    fn draw_ellipse(&mut self, center: Vec2, radii: Vec2, rotation: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let r = radii * self.draw_cam.zoom;
        let deg = rotation.to_degrees();
        draw_ellipse(c.x, c.y, r.x, r.y, deg, color_to_mq(color));
    }

    fn draw_ellipse_outline(
        &mut self,
        center: Vec2,
        radii: Vec2,
        rotation: f32,
        thickness: f32,
        color: Color,
    ) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let (r, t) = (radii * self.draw_cam.zoom, self.draw_cam.length(thickness));
        let deg = rotation.to_degrees();
        draw_ellipse_lines(c.x, c.y, r.x, r.y, deg, t, color_to_mq(color));
    }

    fn draw_line(&mut self, a: Vec2, b: Vec2, thickness: f32, color: Color) {
        self.begin_draw();
        let (a, b) = (
            self.draw_cam.world_to_screen(a),
            self.draw_cam.world_to_screen(b),
        );
        let t = self.draw_cam.length(thickness);
        draw_line(a.x, a.y, b.x, b.y, t, color_to_mq(color));
    }

    fn draw_triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, color: Color) {
        self.begin_draw();
        let cam = self.draw_cam;
        draw_triangle(
            cam.world_to_screen(a),
            cam.world_to_screen(b),
            cam.world_to_screen(c),
            color_to_mq(color),
        );
    }

    fn draw_triangles(&mut self, vertices: &[ColorVertex]) {
        self.begin_draw();
        let whole = vertices.len() / 3 * 3;
        if whole == 0 {
            return;
        }
        let cam = self.draw_cam;
        let mut verts = std::mem::take(&mut self.circle_vertices);
        // Whole triangles per batch, well under macroquad's vertex cap.
        for chunk in vertices[..whole].chunks(TRIANGLE_BATCH) {
            verts.clear();
            verts.extend(chunk.iter().map(|v| {
                let p = cam.world_to_screen(v.pos);
                let mq = color_to_mq(v.color);
                Vertex {
                    position: vec3(p.x, p.y, 0.0),
                    uv: vec2(0.0, 0.0),
                    color: [
                        (mq.r * 255.0) as u8,
                        (mq.g * 255.0) as u8,
                        (mq.b * 255.0) as u8,
                        (mq.a * 255.0) as u8,
                    ],
                    normal: vec4(0.0, 0.0, 0.0, 0.0),
                }
            }));
            let indices: Vec<u16> = (0..chunk.len() as u16).collect();
            // SAFETY: as in `apply_scissor`: main thread, between draw
            // calls, the reference is not held past this call.
            let gl = unsafe { get_internal_gl() };
            gl.quad_gl.texture(None);
            gl.quad_gl.draw_mode(DrawMode::Triangles);
            gl.quad_gl.geometry(&verts, &indices);
            self.note_flat_triangles(&verts);
        }
        self.circle_vertices = verts;
    }

    fn draw_sprite(&mut self, texture: TextureId, dst: Rect, src: Option<Rect>, tint: Color) {
        self.draws += 1; // not `begin_draw`: the queue goes on
        let Ok(tex) = self.texture(texture).cloned() else {
            return;
        };
        self.stats.sprites += 1;
        self.stats.vertices += 4;
        let dst_mq = self.draw_cam.rect_to_screen(dst);
        let src_mq = src.map(rect_to_mq);
        self.note_normal(texture, dst, src, true);
        if self.queue_sprite(texture, &tex, dst_mq, src, tint) {
            return;
        }
        self.draw_queued();
        self.stats.batches += 1;
        if self.model_pushed {
            self.stats.model_draws += 1;
        }
        draw_texture_ex(
            &tex,
            dst_mq.x,
            dst_mq.y,
            color_to_mq(tint),
            DrawTextureParams {
                dest_size: Some(vec2(dst_mq.w, dst_mq.h)),
                source: src_mq,
                ..Default::default()
            },
        );
    }

    fn draw_normal_map(&mut self, normal: TextureId, dst: Rect, src: Option<Rect>) {
        self.note_normal(normal, dst, src, false);
    }

    fn draw_sprite_fx(
        &mut self,
        texture: TextureId,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
        fx: SpriteFx,
    ) {
        self.begin_draw();
        // The effects are made for the plain blend; a glow has no outline.
        if fx.is_none() || self.blend != BlendMode::Alpha {
            return self.draw_sprite(texture, dst, src, tint);
        }
        let Ok(tex) = self.texture(texture).cloned() else {
            return;
        };
        let Some(material) = self.looks.material(Kind::SpriteFx) else {
            return self.draw_sprite(texture, dst, src, tint);
        };
        let (tw, th) = (tex.width(), tex.height());
        let src = src.unwrap_or(Rect::new(0.0, 0.0, tw, th));
        if src.w == 0.0 || src.h == 0.0 {
            return;
        }
        let edges = |at: f32, len: f32, of: f32| (at.min(at + len) / of, at.max(at + len) / of);
        let ((u0, u1), (v0, v1)) = (edges(src.x, src.w, tw), edges(src.y, src.h, th));
        material.set_uniform("bounds", [u0, v0, u1, v1]);
        material.set_uniform("texel", [1.0 / tw, 1.0 / th, 0.0, 0.0]);
        material.set_uniform("flash", [fx.flash.r, fx.flash.g, fx.flash.b, fx.flash.a]);
        let o = fx.outline;
        material.set_uniform("outline", [o.r, o.g, o.b, o.a]);
        // One texture pixel more on every side, for the outline.
        let (px, py) = (dst.w / src.w.abs(), dst.h / src.h.abs());
        let (sx, sy) = (src.w.signum(), src.h.signum());
        let dst = Rect::new(dst.x - px, dst.y - py, dst.w + px * 2.0, dst.h + py * 2.0);
        let src = Rect::new(src.x - sx, src.y - sy, src.w + sx * 2.0, src.h + sy * 2.0);
        gl_use_material(&material);
        self.may_queue = false;
        self.draw_sprite(texture, dst, Some(src), tint);
        self.may_queue = true;
        self.looks.use_blend(self.blend);
    }

    fn set_blend(&mut self, blend: BlendMode) {
        if blend != self.blend {
            self.draw_queued();
            self.blend = blend;
            self.looks.use_blend(blend);
        }
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn begin_picture(&mut self, picture: Picture, width: u32, height: u32, clear: Color) -> bool {
        self.draw_queued();
        if self.inside.is_some() || !self.layers.is_empty() || width == 0 || height == 0 {
            return false;
        }
        let Picture::Canvas = picture;
        let target = self.canvas.sized(width, height, FilterMode::Nearest);
        self.inside = Some(Inside {
            target,
            width: width as f32,
            height: height as f32,
            clip: std::mem::take(&mut self.clip),
            camera: self.camera,
        });
        self.back_to_surface();
        clear_background(color_to_mq(clear));
        self.set_camera(Camera2d::IDENTITY);
        true
    }

    fn end_picture(&mut self) {
        self.draw_queued();
        let Some(inside) = self.inside.take() else {
            return;
        };
        self.clip = inside.clip;
        self.back_to_surface();
        self.set_camera(inside.camera);
    }

    fn draw_picture(&mut self, picture: Picture, dst: Rect) {
        self.begin_draw();
        let Picture::Canvas = picture;
        let Some((w, h, small)) = self.canvas.get().cloned() else {
            return;
        };
        let opaque = self.looks.material(Kind::Opaque);
        let start = || match &opaque {
            Some(m) => gl_use_material(m),
            None => gl_use_default_material(),
        };
        let shown = dst.w * self.surface().scale;
        let texture = match looks::grow_by(w, shown) {
            Some(by) => {
                let (gw, gh) = (w * by, h * by);
                let big = self.grown.sized(gw, gh, FilterMode::Linear);
                let whole = macroquad::math::Rect::new(0.0, 0.0, gw as f32, gh as f32);
                set_camera(&looks::over(&big, whole.w, whole.h));
                // SAFETY: as in `apply_scissor`.
                unsafe { get_internal_gl() }.quad_gl.scissor(None);
                start();
                looks::draw_target(&small.texture, whole);
                self.back_to_surface();
                big.texture
            }
            None => small.texture,
        };
        start();
        looks::draw_target(&texture, rect_to_mq(dst));
        self.looks.use_blend(self.blend);
    }

    fn draw_lights(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.begin_draw();
        let Some(multiply) = self.looks.material(Kind::Multiply) else {
            return;
        };
        self.lights_over(ambient, lights, shadows, &multiply);
    }

    fn draw_unlit(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.begin_draw();
        let Some(unlit) = self.looks.material(Kind::Unlit) else {
            return;
        };
        unlit.set_uniform("ambient", [ambient.r, ambient.g, ambient.b, 1.0]);
        self.stats.material_changes += 1;
        self.lights_over(ambient, lights, shadows, &unlit);
    }

    fn create_shader(&mut self, code: &ShaderCode) -> Result<ShaderId, ServerError> {
        self.shaders.create(code)
    }

    fn destroy_shader(&mut self, id: ShaderId) {
        self.shaders.destroy(id);
    }

    fn draw_sprite_material(
        &mut self,
        texture: TextureId,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
        material: &Material,
    ) {
        self.draw_queued();
        let Ok(tex) = self.texture(texture).cloned() else {
            return;
        };
        let (tw, th) = (tex.width(), tex.height());
        let src = src.unwrap_or(Rect::new(0.0, 0.0, tw, th));
        if src.w == 0.0 || src.h == 0.0 {
            return;
        }
        // The frame as drawn (a flip turns it): LOCAL follows the screen.
        let frame = Frame {
            bounds: [
                src.x / tw,
                src.y / th,
                (src.x + src.w) / tw,
                (src.y + src.h) / th,
            ],
            texel: [
                src.w.signum() / tw,
                src.h.signum() / th,
                src.w.abs(),
                src.h.abs(),
            ],
            premultiplied: false,
        };
        let blend = self.blend;
        if !self.shaders.apply(
            material,
            ShaderTarget::Picture,
            Some(blend),
            &frame,
            &self.textures,
        ) {
            return self.draw_sprite(texture, dst, Some(src), tint);
        }
        // `MARGIN` texture pixels more on every side.
        let m = shader::MARGIN;
        let (px, py) = (dst.w / src.w.abs() * m, dst.h / src.h.abs() * m);
        let (sx, sy) = (src.w.signum() * m, src.h.signum() * m);
        let dst = Rect::new(dst.x - px, dst.y - py, dst.w + px * 2.0, dst.h + py * 2.0);
        let src = Rect::new(src.x - sx, src.y - sy, src.w + sx * 2.0, src.h + sy * 2.0);
        self.may_queue = false;
        self.draw_sprite(texture, dst, Some(src), tint);
        self.may_queue = true;
        self.looks.use_blend(self.blend);
    }

    fn begin_layer(&mut self, area: Rect) -> bool {
        self.draw_queued();
        let s = self.surface();
        let reach = grow(area, shader::MARGIN);
        if self.layers.len() >= MAX_LAYERS
            || area.w <= 0.0
            || area.h <= 0.0
            || !reach.intersects(&Rect::new(0.0, 0.0, s.width, s.height))
        {
            return false;
        }
        let pixels = |v: f32| ((v * s.scale).ceil() as u32).max(1);
        let depth = self.layers.len();
        if self.layer_targets.len() <= depth {
            self.layer_targets.push(Target::default());
        }
        let filter = if s.sharp {
            FilterMode::Nearest
        } else {
            FilterMode::Linear
        };
        let target = self.layer_targets[depth].sized(pixels(s.width), pixels(s.height), filter);
        self.layers.push(Layer {
            target,
            width: s.width,
            height: s.height,
            scale: s.scale,
            area,
        });
        self.looks.layered = true;
        self.back_to_surface();
        clear_background(macroquad::color::Color::new(0.0, 0.0, 0.0, 0.0));
        self.looks.use_blend(self.blend);
        true
    }

    fn end_layer(&mut self, material: &Material) {
        self.draw_queued();
        let Some(layer) = self.layers.pop() else {
            return;
        };
        self.looks.layered = !self.layers.is_empty();
        self.back_to_surface();
        let (w, h, area) = (layer.width, layer.height, layer.area);
        let frame = Frame {
            bounds: [
                area.x / w,
                1.0 - area.y / h,
                (area.x + area.w) / w,
                1.0 - (area.y + area.h) / h,
            ],
            texel: [1.0 / w, -1.0 / h, area.w, area.h],
            premultiplied: true,
        };
        self.unmodel();
        let shown = grow(area, shader::MARGIN);
        let blend = self.blend;
        if self.shaders.apply(
            material,
            ShaderTarget::Picture,
            Some(blend),
            &frame,
            &self.textures,
        ) {
            quad(Some(&layer.target.texture), shown, w, h);
        } else {
            // Drawn plainly: the layer, as it is.
            self.looks.use_blend(blend);
            quad(Some(&layer.target.texture), area, w, h);
        }
        self.looks.use_blend(self.blend);
        self.sync_transform();
    }

    fn draw_screen_material(&mut self, area: Rect, material: &Material) {
        self.draw_queued();
        let s = self.surface();
        let Some(area) = intersection(area, Rect::new(0.0, 0.0, s.width, s.height)) else {
            return;
        };
        let (w, h) = (s.width, s.height);
        let frame = Frame {
            bounds: [
                area.x / w,
                1.0 - area.y / h,
                (area.x + area.w) / w,
                1.0 - (area.y + area.h) / h,
            ],
            texel: [1.0 / w, -1.0 / h, area.w, area.h],
            premultiplied: false,
        };
        self.unmodel();
        if self
            .shaders
            .apply(material, ShaderTarget::Screen, None, &frame, &self.textures)
        {
            quad(None, area, w, h);
        }
        self.looks.use_blend(self.blend);
        self.sync_transform();
    }

    fn draw_text(&mut self, text: &str, pos: Vec2, size: f32, color: Color) {
        self.begin_draw();
        let p = self.text_origin(pos);
        let size = self.draw_cam.length(size);
        let font_id = self.default_font.filter(|id| self.fonts.contains_key(id));
        self.ready_glyphs(font_id, text, size as u16);
        if let Some(font_id) = font_id
            && let Ok(font) = self.font(font_id)
        {
            draw_text_ex(
                text,
                p.x,
                p.y,
                TextParams {
                    font: Some(font),
                    font_size: size as u16,
                    color: color_to_mq(color),
                    ..Default::default()
                },
            );
            return;
        }
        draw_text(text, p.x, p.y, size, color_to_mq(color));
    }

    fn draw_text_with_font(
        &mut self,
        font: FontId,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        self.begin_draw();
        let p = self.text_origin(pos);
        let size = self.draw_cam.length(size);
        if !self.fonts.contains_key(&font) {
            return;
        }
        self.ready_glyphs(Some(font), text, size as u16);
        let Ok(font_ref) = self.font(font) else {
            return;
        };
        draw_text_ex(
            text,
            p.x,
            p.y,
            TextParams {
                font: Some(font_ref),
                font_size: size as u16,
                color: color_to_mq(color),
                ..Default::default()
            },
        );
    }

    fn measure_text(&self, text: &str, size: f32) -> TextMetrics {
        self.measured_or(None, text, size, || {
            let font = self.default_font.filter(|id| self.fonts.contains_key(id));
            self.note_glyphs(font, text, size as u16);
            let dims = match self.default_font.and_then(|id| self.fonts.get(&id)) {
                Some(font) => measure_text(text, Some(font), size as u16, 1.0),
                None => measure_text(text, None, size as u16, 1.0),
            };
            TextMetrics {
                width: dims.width,
                height: dims.height,
                offset_y: dims.offset_y,
            }
        })
    }

    fn measure_text_with_font(&self, font: FontId, text: &str, size: f32) -> TextMetrics {
        let Ok(font_ref) = self.font(font) else {
            return self.measure_text(text, size);
        };
        self.measured_or(Some(font), text, size, || {
            self.note_glyphs(Some(font), text, size as u16);
            let dims = measure_text(text, Some(font_ref), size as u16, 1.0);
            TextMetrics {
                width: dims.width,
                height: dims.height,
                offset_y: dims.offset_y,
            }
        })
    }

    fn set_default_font(&mut self, font: Option<FontId>) {
        if font != self.default_font {
            *self.measured.get_mut() = Measured::default();
        }
        self.default_font = font;
    }

    fn create_texture(&mut self, image: &Image) -> Result<TextureId, ServerError> {
        if image.width() == 0 || image.height() == 0 {
            return Err(ServerError::Backend("empty image".into()));
        }
        let texture = Texture2D::from_rgba8(
            image.width() as u16,
            image.height() as u16,
            image.as_bytes(),
        );
        self.next_texture += 1;
        let id = TextureId::new(self.next_texture);
        self.textures.insert(id, texture);
        Ok(id)
    }

    fn destroy_texture(&mut self, id: TextureId) {
        self.textures.remove(&id);
    }

    fn update_texture(&mut self, id: TextureId, x: u32, y: u32, image: &Image) -> bool {
        let Ok(texture) = self.texture(id).cloned() else {
            return false;
        };
        let (w, h) = (image.width(), image.height());
        let fits = x
            .checked_add(w)
            .is_some_and(|r| r as f32 <= texture.width())
            && y.checked_add(h)
                .is_some_and(|b| b as f32 <= texture.height());
        if w == 0 || h == 0 || !fits {
            return false;
        }
        // Queued sprites go to macroquad first, as they were before the
        // queue (ADR-126): the texture changes after what came before.
        self.draw_queued();
        let part = macroquad::texture::Image {
            bytes: image.as_bytes().to_vec(),
            width: w as u16,
            height: h as u16,
        };
        texture.update_part(&part, x as i32, y as i32, w as i32, h as i32);
        true
    }

    fn set_texture_filter(&mut self, id: TextureId, filter: TextureFilter) {
        if let Ok(texture) = self.texture(id) {
            texture.set_filter(match filter {
                TextureFilter::Linear => FilterMode::Linear,
                TextureFilter::Nearest => FilterMode::Nearest,
            });
        }
    }

    /// Parses on every target: `load_ttf_font_from_bytes` is synchronous
    /// on wasm too (only fetching a file is async there).
    fn create_font(&mut self, bytes: &[u8]) -> Result<FontId, ServerError> {
        let font = load_ttf_font_from_bytes(bytes)
            .map_err(|e| ServerError::Backend(format!("font loading failed: {e}")))?;
        self.next_font += 1;
        let id = FontId::new(self.next_font);
        self.fonts.insert(id, font);
        Ok(id)
    }

    fn destroy_font(&mut self, id: FontId) {
        self.glyphs
            .get_mut()
            .0
            .retain(|(font, _, _)| *font != Some(id));
        *self.measured.get_mut() = Measured::default();
        self.fonts.remove(&id);
        if self.default_font == Some(id) {
            self.default_font = None;
        }
    }

    fn supports(&self, feature: RenderFeature) -> bool {
        self.capabilities.contains(&feature)
    }

    fn draw_count(&self) -> u64 {
        self.draws
    }

    /// The window's DPI scale (1 unless the window is high-DPI); 1 in
    /// an off-screen picture (D5), which has a pixel per unit.
    fn pixel_density(&self) -> f32 {
        let screen = if self.offscreen.is_some() {
            1.0
        } else {
            macroquad::window::screen_dpi_scale()
        };
        density(screen)
    }

    fn read_back(&mut self, area: Rect) -> Option<Image> {
        self.draw_queued();
        if self.offscreen.is_some() {
            // One pixel per unit, top row first already.
            let frame = self.read_pixels()?;
            let (w, h) = (frame.width() as usize, frame.height() as usize);
            return crop(frame.as_bytes(), w, h, area, 1.0, false);
        }
        // Flushes what is batched, then copies the window's pixels
        // (bottom row first, at the screen's own pixels).
        let screen = get_screen_data();
        let scale = f32::from(screen.width) / screen_width().max(1.0);
        crop(
            &screen.bytes,
            usize::from(screen.width),
            usize::from(screen.height),
            area,
            scale,
            true,
        )
    }
}

/// `area` (units, times `scale` pixels) of an RGBA picture `w` × `h`,
/// top row first and opaque; `flip` when its rows are stored bottom
/// first. `None` when nothing of it is on the picture.
fn crop(bytes: &[u8], w: usize, h: usize, area: Rect, scale: f32, flip: bool) -> Option<Image> {
    let x0 = ((area.x * scale).round().max(0.0) as usize).min(w);
    let y0 = ((area.y * scale).round().max(0.0) as usize).min(h);
    let x1 = (((area.x + area.w) * scale).round().max(0.0) as usize).min(w);
    let y1 = (((area.y + area.h) * scale).round().max(0.0) as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        let row = if flip { h - 1 - y } else { y };
        out.extend_from_slice(bytes.get((row * w + x0) * 4..(row * w + x1) * 4)?);
    }
    for alpha in out.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    Image::from_rgba8((x1 - x0) as u32, (y1 - y0) as u32, out)
}

#[cfg(test)]
mod transform_tests {
    use super::*;

    #[test]
    fn test_affine_to_mat4_maps_points_the_same() {
        let m =
            Affine2::from_scale_angle_translation(Vec2::new(2.0, 3.0), 0.7, Vec2::new(5.0, -1.0));
        let p = Vec2::new(1.5, -4.0);
        let want = m.transform_point2(p);
        let got = affine_to_mat4(m).transform_point3(p.extend(0.0));
        assert!((got.truncate() - want).length() < 1e-4);
    }
}

#[cfg(test)]
mod scissor_tests {
    use super::*;

    #[test]
    fn at_dpi_one_the_box_is_the_rect_grown_to_whole_pixels() {
        assert_eq!(
            scissor_box(Rect::new(10.5, 20.0, 100.2, 50.0), 1.0),
            (10, 20, 101, 50)
        );
    }

    #[test]
    fn the_pixel_density_is_the_dpi_scale_or_one() {
        assert_eq!(density(2.0), 2.0);
        assert_eq!(density(1.0), 1.0);
        assert_eq!(density(0.0), 1.0);
        assert_eq!(density(f32::NAN), 1.0);
    }

    #[test]
    fn a_high_dpi_window_scales_the_box() {
        assert_eq!(
            scissor_box(Rect::new(10.0, 20.0, 100.0, 50.0), 2.0),
            (20, 40, 200, 100)
        );
    }
}

#[cfg(test)]
mod text_snap_tests {
    use super::*;

    #[test]
    fn a_half_pixel_origin_moves_to_a_whole_pixel() {
        let p = snap_text(Vec2::new(131.5, 40.25), 1.0);
        assert_eq!(p, Vec2::new(132.0, 40.0));
    }

    #[test]
    fn a_whole_pixel_origin_stays() {
        assert_eq!(snap_text(Vec2::new(12.0, 7.0), 1.0), Vec2::new(12.0, 7.0));
    }

    #[test]
    fn on_a_high_dpi_window_it_snaps_to_physical_pixels() {
        // Half a logical pixel is a whole physical one at 2x.
        assert_eq!(snap_text(Vec2::new(10.5, 3.3), 2.0), Vec2::new(10.5, 3.5));
    }

    #[test]
    fn a_bad_scale_leaves_the_origin_alone() {
        let p = Vec2::new(1.5, 2.5);
        assert_eq!(snap_text(p, 0.0), p);
        assert_eq!(snap_text(p, f32::NAN), p);
    }
}
