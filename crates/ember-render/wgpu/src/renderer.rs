//! `WgpuRenderer`: the engine's draws on wgpu (stage 1 of ADR-134,
//! ADR-139).
//!
//! Every draw becomes coloured, textured triangles in surface units,
//! placed by the engine's own code (`ember_servers::mesh`), and joins
//! one list for the frame in the order it was asked. A run of draws
//! with the same picture, blend and clip is one draw call. Sprites wait
//! in the queue of ADR-126 first, as on the OpenGL backend, so sprites
//! of two pictures taking turns still cost few draw calls.
//!
//! The node transform is applied here, on the CPU: no model matrix on
//! the GPU, and so no draw call per matrix.
//!
//! A picture off screen (the game's canvas, ADR-140) is a second place
//! draws can land: what the frame holds is sent before draws change
//! place, and the picture is then shown with its pixels sharp.
//!
//! Not drawn yet, and said so through `supports`: layers, materials and
//! a game's shaders, lights. The trait draws those nodes plainly.

use std::collections::HashMap;
use std::sync::Arc;

use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_servers::mesh::circles::{self, QUAD_INDICES, ScreenCircle};
use ember_servers::mesh::place::{grow_by, scissor_box, snap_text};
use ember_servers::mesh::queue::{self, Queue};
use ember_servers::mesh::shapes::Shape;
use ember_servers::rounded::{self, RoundedMesh};
use ember_servers::text::{Fonts, GlyphQuad};
use ember_servers::{
    BlendMode, Camera2d, Circle, ClipStack, ColorVertex, FontId, RenderFeature, RenderStats,
    RenderingServer, ServerError, TextMetrics, TextureFilter, TextureId, TransformStack,
};
use glam::{Affine2, Vec2};

use crate::gpu::{FORMAT, Gpu, Look, Vertex};
use crate::window::WindowLink;

/// A texture on the GPU, with the group that binds it for a draw.
struct Picture {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    width: u32,
    height: u32,
}

/// Which picture a draw reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    /// None: a shape. A white pixel.
    White,
    /// A game's texture.
    Texture(u64),
    /// A page of a font's glyphs.
    Glyphs(Option<FontId>, usize),
    /// The game's canvas, as it was last drawn.
    Canvas,
    /// The canvas grown by a whole number.
    Grown,
}

/// A run of triangles drawn in one call.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Call {
    first: u32,
    count: u32,
    source: Source,
    look: Look,
    /// `(x, y, w, h)` in the target's pixels; `None`: all of it.
    scissor: Option<(u32, u32, u32, u32)>,
}

/// A picture drawn on off screen and read by later draws.
struct Canvas {
    picture: Picture,
    view: wgpu::TextureView,
}

/// The frame's own surface, kept while draws land on a picture.
struct Inside {
    width: u32,
    height: u32,
    scale: f32,
    cleared: bool,
    clear: Color,
    clip: ClipStack,
    camera: Camera2d,
}

/// What a frame is drawn on.
enum Target {
    /// A picture off screen.
    Picture {
        texture: wgpu::Texture,
        view: wgpu::TextureView,
    },
    Window(Box<WindowTarget>),
}

/// A window's surface, and the frame of it being drawn.
struct WindowTarget {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    frame: Option<(wgpu::SurfaceTexture, wgpu::TextureView)>,
    link: WindowLink,
}

pub struct WgpuRenderer {
    gpu: Arc<Gpu>,
    target: Target,
    /// The format draws are written in (never an sRGB one).
    format: wgpu::TextureFormat,
    /// The size of what draws land on now, in pixels: the frame, or the
    /// picture between `begin_picture` and `end_picture`.
    width: u32,
    height: u32,
    /// Its pixels per unit: 1 off screen and in a picture.
    scale: f32,
    /// The game's canvas and its grown copy, once a frame asked.
    canvas: Option<Canvas>,
    grown: Option<Canvas>,
    /// The frame's surface while draws land on the canvas.
    inside: Option<Inside>,

    viewport: Rect,
    camera: Camera2d,
    /// The camera with the node transform folded in, when it folds
    /// (ADR-064); else the identity, and `model` places the draws.
    draw_cam: Camera2d,
    model: Option<Affine2>,
    transforms: TransformStack,
    clip: ClipStack,
    current_z: f32,
    blend: BlendMode,
    clear: Color,
    /// Whether this frame's target has been cleared yet.
    cleared: bool,

    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    calls: Vec<Call>,
    queued: Queue<[Vertex; 4]>,

    textures: HashMap<u64, (Picture, TextureFilter)>,
    next_texture: u64,
    white: Picture,
    text: Fonts,
    glyph_pages: HashMap<(Option<FontId>, usize), Picture>,
    default_font: Option<FontId>,

    view_buffer: wgpu::Buffer,
    view_bind: wgpu::BindGroup,
    /// What the view buffer holds: it is written only when it changes.
    view_sent: Option<[f32; 4]>,
    vertex_buffer: Option<wgpu::Buffer>,
    index_buffer: Option<wgpu::Buffer>,

    shape: Shape,
    rounded: RoundedMesh,
    /// Corners being placed, kept between draws so none allocates.
    corners: Vec<Vertex>,
    circle_buffers: (Vec<circles::Point>, Vec<u16>),
    quads: Vec<GlyphQuad>,

    draws: u64,
    stats_start: u64,
    stats: RenderStats,
    last_stats: RenderStats,
}

fn bytes(color: Color) -> [u8; 4] {
    // As the OpenGL backend packs a colour: cut, not rounded.
    [
        (color.r * 255.0) as u8,
        (color.g * 255.0) as u8,
        (color.b * 255.0) as u8,
        (color.a * 255.0) as u8,
    ]
}

impl WgpuRenderer {
    /// A renderer that draws a picture of `width` × `height` pixels off
    /// screen, with no window (the tools' pictures, the tests). One
    /// pixel per unit. Or why this machine cannot.
    pub fn offscreen(width: u32, height: u32) -> Result<Self, String> {
        let gpu = crate::gpu::gpu()?;
        let (width, height) = (width.max(1), height.max(1));
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ember frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let target = Target::Picture { texture, view };
        Ok(Self::on(gpu, target, FORMAT, width, height, 1.0))
    }

    /// A renderer that draws in `window`, `width` × `height` pixels
    /// with `scale` of them to a unit, and the link its host keeps. Or
    /// why this machine cannot.
    pub fn in_window<W: wgpu::WindowHandle + wgpu::rwh::HasDisplayHandle + 'static>(
        window: W,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<(Self, WindowLink), String> {
        let gpu = crate::gpu::gpu()?;
        let surface = gpu
            .instance
            .create_surface(window)
            .map_err(|e| format!("wgpu cannot draw in this window: {e}"))?;
        let (width, height) = (width.max(1), height.max(1));
        let caps = surface.get_capabilities(&gpu.adapter);
        let mut config = surface
            .get_default_config(&gpu.adapter, width, height)
            .ok_or_else(|| format!("{} cannot draw in this window", gpu.adapter_name))?;
        // Colours are blended as the numbers they are (ADR-139): a
        // plain format where the window has one, else a plain view of
        // its sRGB one.
        let plain = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.remove_srgb_suffix() == *f);
        config.format = plain.unwrap_or(config.format);
        let format = config.format.remove_srgb_suffix();
        if format != config.format {
            config.view_formats = vec![format];
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        // Read back for a screenshot, where the system lets a window be.
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        surface.configure(&gpu.device, &config);
        let link = WindowLink::default();
        let target = Target::Window(Box::new(WindowTarget {
            surface,
            config,
            frame: None,
            link: link.clone(),
        }));
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Ok((Self::on(gpu, target, format, width, height, scale), link))
    }

    fn on(
        gpu: Arc<Gpu>,
        target: Target,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Self {
        let view_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ember view"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ember view"),
            layout: &gpu.view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buffer.as_entire_binding(),
            }],
        });
        let white = picture(&gpu, 1, 1, &[255; 4], TextureFilter::Nearest);
        Self {
            target,
            format,
            width,
            height,
            scale,
            canvas: None,
            grown: None,
            inside: None,
            viewport: Rect::new(0.0, 0.0, width as f32 / scale, height as f32 / scale),
            camera: Camera2d::IDENTITY,
            draw_cam: Camera2d::IDENTITY,
            model: None,
            transforms: TransformStack::new(),
            clip: ClipStack::new(),
            current_z: 0.0,
            blend: BlendMode::Alpha,
            clear: Color::BLACK,
            cleared: false,
            vertices: Vec::new(),
            indices: Vec::new(),
            calls: Vec::new(),
            queued: Queue::default(),
            textures: HashMap::new(),
            next_texture: 0,
            white,
            text: Fonts::new(),
            glyph_pages: HashMap::new(),
            default_font: None,
            view_buffer,
            view_bind,
            view_sent: None,
            vertex_buffer: None,
            index_buffer: None,
            shape: Shape::default(),
            rounded: RoundedMesh::default(),
            corners: Vec::new(),
            circle_buffers: (Vec::new(), Vec::new()),
            quads: Vec::new(),
            draws: 0,
            stats_start: 0,
            stats: RenderStats::default(),
            last_stats: RenderStats::default(),
            gpu,
        }
    }

    /// What draws: the adapter's name and its API.
    pub fn adapter(&self) -> &str {
        &self.gpu.adapter_name
    }

    /// The frame as drawn so far, top row first, every pixel opaque (as
    /// a window shows it).
    pub fn read_pixels(&mut self) -> Option<Image> {
        // While draws land on a picture the frame is not whole.
        if self.inside.is_some() {
            return None;
        }
        self.flush();
        let (w, h) = (self.width, self.height);
        let (texture, swapped) = match &self.target {
            Target::Picture { texture, .. } => (texture.clone(), false),
            Target::Window(window) => {
                let readable = window.config.usage.contains(wgpu::TextureUsages::COPY_SRC);
                let (frame, _) = window.frame.as_ref().filter(|_| readable)?;
                // Many windows keep blue first.
                let swapped = matches!(
                    window.config.format,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                );
                (frame.texture.clone(), swapped)
            }
        };
        // Rows in a copy start on a multiple of 256 bytes.
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ember read back"),
            size: u64::from(row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let start = y * row as usize;
            out.extend_from_slice(data.get(start..start + (w * 4) as usize)?);
        }
        drop(data);
        buffer.unmap();
        for pixel in out.as_chunks_mut::<4>().0 {
            if swapped {
                pixel.swap(0, 2);
            }
            pixel[3] = 255;
        }
        Image::from_rgba8(w, h, out)
    }

    /// Pixels per unit of the frame itself, also while draws land on a
    /// picture: text is rasterized for the window, as on OpenGL.
    fn frame_scale(&self) -> f32 {
        self.inside.as_ref().map_or(self.scale, |i| i.scale)
    }

    /// The size in units of what draws land on now.
    fn surface(&self) -> (f32, f32) {
        (
            self.width as f32 / self.scale,
            self.height as f32 / self.scale,
        )
    }

    /// Recompute how draws are placed after the camera or the node
    /// transform changed (ADR-064): a move and a positive even scale
    /// fold into the draw camera; anything else is a model transform.
    fn sync_transform(&mut self) {
        let current = self.transforms.current();
        match self.camera.folded(current) {
            Some(cam) => {
                self.draw_cam = cam;
                self.model = None;
            }
            None => {
                self.draw_cam = Camera2d::IDENTITY;
                self.model = Some(self.camera.to_affine() * current);
            }
        }
    }

    /// A point the draw camera placed, where it lands on the surface.
    fn place(&self, p: Vec2) -> Vec2 {
        match self.model {
            Some(m) => m.transform_point2(p),
            None => p,
        }
    }

    /// Physical pixels one unit covers now.
    fn pixels_per_unit(&self) -> f32 {
        let units = match self.model {
            Some(m) => m.matrix2.x_axis.length().max(m.matrix2.y_axis.length()),
            None => self.draw_cam.length(1.0),
        };
        units * self.scale
    }

    fn scissor(&self) -> Option<(u32, u32, u32, u32)> {
        let (x, y, w, h) = scissor_box(self.clip.current()?, self.scale);
        // Inside the target, as wgpu asks; an empty box draws nothing.
        let x0 = x.clamp(0, self.width as i32);
        let y0 = y.clamp(0, self.height as i32);
        let x1 = (x + w).clamp(0, self.width as i32);
        let y1 = (y + h).clamp(0, self.height as i32);
        Some((
            x0 as u32,
            y0 as u32,
            (x1 - x0).max(0) as u32,
            (y1 - y0).max(0) as u32,
        ))
    }

    /// Add triangles to the frame: `corners` already on the surface,
    /// `indices` into them.
    fn emit(&mut self, source: Source, corners: &[Vertex], indices: &[u16]) {
        self.emit_with(source, Look::Blend(self.blend), corners, indices);
    }

    /// [`emit`](Self::emit) with a look of its own.
    fn emit_with(&mut self, source: Source, look: Look, corners: &[Vertex], indices: &[u16]) {
        if indices.is_empty() {
            return;
        }
        let base = self.vertices.len() as u32;
        let first = self.indices.len() as u32;
        self.vertices.extend_from_slice(corners);
        self.indices
            .extend(indices.iter().map(|i| base + u32::from(*i)));
        self.stats.vertices += corners.len() as u64;
        let scissor = self.scissor();
        match self.calls.last_mut() {
            Some(c) if c.source == source && c.look == look && c.scissor == scissor => {
                c.count += indices.len() as u32;
            }
            last => {
                if last.is_some_and(|c| c.source != source) {
                    self.stats.texture_switches += 1;
                }
                self.stats.batches += 1;
                self.calls.push(Call {
                    first,
                    count: indices.len() as u32,
                    source,
                    look,
                    scissor,
                });
            }
        }
    }

    /// Draw the shape built in `self.shape`, in one colour.
    fn emit_shape(&mut self, color: Color) {
        let shape = std::mem::take(&mut self.shape);
        let mut corners = std::mem::take(&mut self.corners);
        let color = bytes(color);
        corners.clear();
        corners.extend(shape.points.iter().map(|p| {
            let p = self.place(*p);
            Vertex {
                position: [p.x, p.y],
                uv: [0.0, 0.0],
                color,
            }
        }));
        self.emit(Source::White, &corners, &shape.indices);
        self.corners = corners;
        self.shape = shape;
        self.shape.clear();
    }

    /// Count a draw request, and draw the queued sprites before it.
    /// Draws land on the frame again, as it was left; the camera it had
    /// then, if a picture was open.
    fn leave_picture(&mut self) -> Option<Camera2d> {
        let inside = self.inside.take()?;
        (self.width, self.height, self.scale) = (inside.width, inside.height, inside.scale);
        self.cleared = inside.cleared;
        self.clear = inside.clear;
        self.clip = inside.clip;
        Some(inside.camera)
    }

    fn begin_draw(&mut self) {
        self.draws += 1;
        self.draw_queued();
        self.shape.clear();
    }

    /// Draw the queued sprites, batch by batch, and empty the queue.
    fn draw_queued(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let mut queued = std::mem::take(&mut self.queued);
        for (kind, sprites) in queued.batches() {
            for corners in sprites {
                self.emit(Source::Texture(kind.texture), corners, &QUAD_INDICES);
            }
        }
        queued.clear();
        self.queued = queued;
    }

    /// The four corners of a picture's rectangle, placed.
    fn quad(&self, corners: [(f32, f32, f32, f32); 4], color: [u8; 4]) -> [Vertex; 4] {
        corners.map(|(x, y, u, v)| {
            let p = self.place(Vec2::new(x, y));
            Vertex {
                position: [p.x, p.y],
                uv: [u, v],
                color,
            }
        })
    }

    fn text_origin(&self, pos: Vec2) -> Vec2 {
        let p = self.draw_cam.world_to_screen(pos);
        if self.model.is_some() {
            return p;
        }
        snap_text(p, self.scale)
    }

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
        // A picture's pixels are sharp: no fade on its edges.
        let edge = if self.inside.is_some() {
            0.0
        } else {
            0.5 / pixels
        };
        let feather = fade.map_or(edge, |f| f.max(edge));
        let segments = rounded::corner_segments(rounded::clamp_radius(rect, radius) * pixels);
        let mut mesh = std::mem::take(&mut self.rounded);
        mesh.build(rect, radius, stroke, feather, segments);
        let c = bytes(color);
        let cam = self.draw_cam;
        let mut corners = std::mem::take(&mut self.corners);
        corners.clear();
        corners.extend(mesh.points.iter().zip(&mesh.alphas).map(|(p, a)| {
            let p = self.place(cam.world_to_screen(*p));
            Vertex {
                position: [p.x, p.y],
                uv: [0.0, 0.0],
                color: [c[0], c[1], c[2], (color.a * a * 255.0) as u8],
            }
        }));
        self.emit(Source::White, &corners, &mesh.indices);
        self.corners = corners;
        self.rounded = mesh;
    }

    fn draw_glyphs(
        &mut self,
        font: Option<FontId>,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        self.begin_draw();
        let p = self.text_origin(pos);
        let size = self.draw_cam.length(size) as u16;
        let mut quads = std::mem::take(&mut self.quads);
        quads.clear();
        let on_pixels = self.model.is_none();
        self.text.layout(
            font,
            text,
            size,
            self.frame_scale(),
            p,
            on_pixels,
            &mut quads,
        );
        self.upload_glyphs(font);
        let color = bytes(color);
        for q in &quads {
            let Some(page) = self.glyph_pages.get(&(font, q.page)) else {
                continue;
            };
            let corners = circles::glyph_corners(
                (page.width as f32, page.height as f32),
                (q.dst.x, q.dst.y, q.dst.w, q.dst.h),
                (q.src.x, q.src.y, q.src.w, q.src.h),
            );
            let corners = self.quad(corners, color);
            self.emit(Source::Glyphs(font, q.page), &corners, &QUAD_INDICES);
        }
        self.quads = quads;
    }

    /// Bring `font`'s textures up to its pages (ADR-137): a new page
    /// gets a texture, a page with new glyphs has their rows sent.
    fn upload_glyphs(&mut self, font: Option<FontId>) {
        for dirty in self.text.take_dirty(font) {
            let key = (font, dirty.page);
            if let Some(page) = self.glyph_pages.get(&key) {
                let Some(rows) = self.text.rows(font, dirty.page, dirty.rows.clone()) else {
                    continue;
                };
                write(&self.gpu, &page.texture, 0, dirty.rows.start, &rows);
            } else if let Some(page) = self.text.page(font, dirty.page) {
                let filter = match self.text.sharp(font) {
                    true => TextureFilter::Nearest,
                    false => TextureFilter::Linear,
                };
                let made = picture(
                    &self.gpu,
                    page.width(),
                    page.height(),
                    page.as_bytes(),
                    filter,
                );
                self.glyph_pages.insert(key, made);
            }
        }
    }

    /// Send what the frame holds to the GPU: one pass over what draws
    /// land on (the frame, or the picture being drawn), cleared first if
    /// it has not been yet.
    fn flush(&mut self) {
        self.draw_queued();
        if self.cleared && self.calls.is_empty() {
            return;
        }
        let dest = if self.inside.is_some() {
            self.canvas.as_ref().map(|c| (c.view.clone(), FORMAT))
        } else {
            let format = self.format;
            self.target_view().map(|view| (view, format))
        };
        let Some((view, format)) = dest else {
            // No frame to draw on (a window hidden or being resized):
            // this one is dropped.
            self.cleared = true;
            self.vertices.clear();
            self.indices.clear();
            self.calls.clear();
            return;
        };
        let load = if self.cleared {
            wgpu::LoadOp::Load
        } else {
            let c = self.clear;
            wgpu::LoadOp::Clear(wgpu::Color {
                r: f64::from(c.r),
                g: f64::from(c.g),
                b: f64::from(c.b),
                a: f64::from(c.a),
            })
        };
        let units = self.surface();
        self.pass(&view, format, (self.width, self.height), units, load);
        // A pass before the frame's end (something read the picture or
        // changed a texture) is counted; the frame's own is not: the
        // draw calls are already the batches.
        if self.cleared {
            self.stats.flushes += 1;
        }
        self.cleared = true;
    }

    /// [`flush`](Self::flush) for a change of place within the frame (a
    /// picture begun, ended or shown): not a pass the frame's numbers
    /// count, since its draw calls are already the batches.
    fn flush_between(&mut self) {
        let counted = self.stats.flushes;
        self.flush();
        self.stats.flushes = counted;
    }

    /// One render pass: the list drawn on `view`, which is `pixels`
    /// large and `units` across, then the list emptied.
    fn pass(
        &mut self,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        pixels: (u32, u32),
        units: (f32, f32),
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let gpu = self.gpu.clone();
        let to_clip: [f32; 4] = [2.0 / units.0, -2.0 / units.1, -1.0, 1.0];
        if self.view_sent != Some(to_clip) {
            gpu.queue
                .write_buffer(&self.view_buffer, 0, bytemuck::cast_slice(&to_clip));
            self.view_sent = Some(to_clip);
        }
        let vertices = grown(
            &gpu,
            &mut self.vertex_buffer,
            bytemuck::cast_slice(&self.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = grown(
            &gpu,
            &mut self.index_buffer,
            bytemuck::cast_slice(&self.indices),
            wgpu::BufferUsages::INDEX,
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ember frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !self.calls.is_empty() {
                pass.set_bind_group(0, &self.view_bind, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            }
            // Only what changed from one call to the next is said again.
            let mut look = None;
            let mut clip = None;
            let mut source = None;
            for call in &self.calls {
                let (x, y, cw, ch) = call.scissor.unwrap_or((0, 0, pixels.0, pixels.1));
                if cw == 0 || ch == 0 {
                    continue;
                }
                let bind = match call.source {
                    Source::White => Some(&self.white.bind),
                    Source::Texture(id) => self.textures.get(&id).map(|(p, _)| &p.bind),
                    Source::Glyphs(font, page) => {
                        self.glyph_pages.get(&(font, page)).map(|p| &p.bind)
                    }
                    Source::Canvas => self.canvas.as_ref().map(|c| &c.picture.bind),
                    Source::Grown => self.grown.as_ref().map(|c| &c.picture.bind),
                };
                // A texture destroyed since it was drawn with: skipped.
                let Some(bind) = bind else { continue };
                if look != Some(call.look) {
                    pass.set_pipeline(&gpu.pipeline(call.look, format));
                    look = Some(call.look);
                }
                if clip != Some((x, y, cw, ch)) {
                    pass.set_scissor_rect(x, y, cw, ch);
                    clip = Some((x, y, cw, ch));
                }
                if source != Some(call.source) {
                    pass.set_bind_group(1, bind, &[]);
                    source = Some(call.source);
                }
                pass.draw_indexed(call.first..call.first + call.count, 0, 0..1);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        self.vertices.clear();
        self.indices.clear();
        self.calls.clear();
    }

    /// Grow the canvas by a whole number onto its second picture,
    /// `width` × `height` pixels, each of its pixels a sharp square.
    fn grow(&mut self, width: u32, height: u32) -> bool {
        // The list is sent first: it may still read the picture as it
        // was grown the last time.
        self.flush_between();
        sized(
            &self.gpu,
            &mut self.grown,
            width,
            height,
            TextureFilter::Linear,
        );
        let Some(view) = self.grown.as_ref().map(|g| g.view.clone()) else {
            return false;
        };
        let (w, h) = (width as f32, height as f32);
        let whole = circles::sprite_corners((w, h), (0.0, 0.0, w, h), None);
        let whole = whole.map(|(x, y, u, v)| Vertex {
            position: [x, y],
            uv: [u, v],
            color: [255; 4],
        });
        self.vertices.extend_from_slice(&whole);
        self.indices
            .extend(QUAD_INDICES.iter().map(|i| u32::from(*i)));
        self.calls.push(Call {
            first: 0,
            count: QUAD_INDICES.len() as u32,
            source: Source::Canvas,
            look: Look::Opaque,
            scissor: None,
        });
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        self.pass(&view, FORMAT, (width, height), (w, h), clear);
        true
    }

    /// What this frame is drawn on. A window's frame is asked for the
    /// first time it is needed; `None` when the window has none to give.
    fn target_view(&mut self) -> Option<wgpu::TextureView> {
        let window = match &mut self.target {
            Target::Picture { view, .. } => return Some(view.clone()),
            Target::Window(window) => window,
        };
        if window.frame.is_none() {
            let mut tries = 0;
            let frame = loop {
                match window.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => break frame,
                    // The surface went stale (a resize the system did
                    // first): set it up again, once.
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost
                        if tries == 0 =>
                    {
                        tries += 1;
                        window.surface.configure(&self.gpu.device, &window.config);
                    }
                    _ => return None,
                }
            };
            let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.format),
                ..Default::default()
            });
            window.frame = Some((frame, view));
        }
        window.frame.as_ref().map(|(_, view)| view.clone())
    }

    /// Take the window's new size, if its host gave one.
    fn follow_window(&mut self) {
        let Target::Window(window) = &mut self.target else {
            return;
        };
        let Some((width, height, scale)) = window.link.take_size() else {
            return;
        };
        let (width, height) = (width.max(1), height.max(1));
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }
        if (width, height) != (self.width, self.height) {
            (self.width, self.height) = (width, height);
            (window.config.width, window.config.height) = (width, height);
            window.frame = None;
            window.surface.configure(&self.gpu.device, &window.config);
        }
    }

    /// Show the window's frame, giving its host the picture it asked
    /// for first.
    fn present(&mut self) {
        let asked = match &self.target {
            Target::Window(window) => window.link.capture_asked(),
            Target::Picture { .. } => return,
        };
        let picture = if asked { self.read_pixels() } else { None };
        let Target::Window(window) = &mut self.target else {
            return;
        };
        if let Some(picture) = picture {
            window.link.captured(picture);
        }
        if let Some((frame, _)) = window.frame.take() {
            self.gpu.queue.present(frame);
        }
    }

    fn font(&self) -> Option<FontId> {
        self.default_font.filter(|id| self.text.has(*id))
    }
}

/// `bytes` in a buffer at least that large, made again when it grew.
fn grown<'a>(
    gpu: &Gpu,
    slot: &'a mut Option<wgpu::Buffer>,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> &'a wgpu::Buffer {
    let needed = bytes.len() as u64;
    if slot.as_ref().is_none_or(|b| b.size() < needed) {
        *slot = Some(gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ember triangles"),
            // Room to grow, so a frame a little larger makes no new one.
            size: needed.next_power_of_two().max(1 << 14),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let buffer = slot.as_ref().expect("made above");
    if !bytes.is_empty() {
        gpu.queue.write_buffer(buffer, 0, bytes);
    }
    buffer
}

/// Make `slot` a picture of `width` × `height` pixels that draws can
/// land on and read with `filter`, unless it is one already.
fn sized(gpu: &Gpu, slot: &mut Option<Canvas>, width: u32, height: u32, filter: TextureFilter) {
    if slot
        .as_ref()
        .is_some_and(|c| (c.picture.width, c.picture.height) == (width, height))
    {
        return;
    }
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ember canvas"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&Default::default());
    let bind = bind(gpu, &texture, filter);
    *slot = Some(Canvas {
        picture: Picture {
            texture,
            bind,
            width,
            height,
        },
        view,
    });
}

/// A texture of `width` × `height` RGBA pixels, read with `filter`.
fn picture(gpu: &Gpu, width: u32, height: u32, rgba: &[u8], filter: TextureFilter) -> Picture {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ember picture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    write_bytes(gpu, &texture, 0, 0, width, height, rgba);
    let bind = bind(gpu, &texture, filter);
    Picture {
        texture,
        bind,
        width,
        height,
    }
}

/// The group that binds `texture` for a draw, read with `filter`.
fn bind(gpu: &Gpu, texture: &wgpu::Texture, filter: TextureFilter) -> wgpu::BindGroup {
    let view = texture.create_view(&Default::default());
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ember picture"),
        layout: &gpu.picture_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(gpu.sampler(filter)),
            },
        ],
    })
}

fn write(gpu: &Gpu, texture: &wgpu::Texture, x: u32, y: u32, image: &Image) {
    write_bytes(
        gpu,
        texture,
        x,
        y,
        image.width(),
        image.height(),
        image.as_bytes(),
    );
}

fn write_bytes(
    gpu: &Gpu,
    texture: &wgpu::Texture,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// `area` (units, times `scale` pixels) of an RGBA picture `w` × `h`,
/// top row first.
fn crop(image: &Image, area: Rect, scale: f32) -> Option<Image> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let edge = |v: f32, most: usize| ((v * scale).round().max(0.0) as usize).min(most);
    let (x0, y0) = (edge(area.x, w), edge(area.y, h));
    let (x1, y1) = (edge(area.x + area.w, w), edge(area.y + area.h, h));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let bytes = image.as_bytes();
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        out.extend_from_slice(bytes.get((y * w + x0) * 4..(y * w + x1) * 4)?);
    }
    Image::from_rgba8((x1 - x0) as u32, (y1 - y0) as u32, out)
}

impl RenderingServer for WgpuRenderer {
    fn begin_frame(&mut self, viewport: Rect) {
        self.last_stats = std::mem::take(&mut self.stats);
        self.stats_start = self.draws;
        // A picture left open by the last frame is not this frame's.
        self.leave_picture();
        self.follow_window();
        self.viewport = viewport;
        self.clip.clear();
        self.transforms.clear();
        self.sync_transform();
        self.blend = BlendMode::Alpha;
        // The frame starts black because the engine says so (ADR-136).
        self.clear = Color::BLACK;
        self.cleared = false;
        self.queued.clear();
        self.vertices.clear();
        self.indices.clear();
        self.calls.clear();
    }

    fn end_frame(&mut self) {
        self.end_picture();
        self.draw_queued();
        self.stats.draws = self.draws - self.stats_start;
        self.blend = BlendMode::Alpha;
        self.clip.clear();
        if self.transforms.depth() > 0 {
            self.transforms.clear();
            self.sync_transform();
        }
        self.flush();
        self.present();
    }

    fn set_clear_color(&mut self, color: Color) {
        // A clear wipes what was drawn before it.
        self.queued.clear();
        self.vertices.clear();
        self.indices.clear();
        self.calls.clear();
        self.clear = color;
        self.cleared = false;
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
        self.clip.push(rect);
    }

    fn pop_clip_rect(&mut self) {
        self.draw_queued();
        self.clip.pop();
    }

    fn clip_rect(&self) -> Option<Rect> {
        self.clip.current()
    }

    fn visible_area(&self) -> Option<Rect> {
        let (w, h) = self.surface();
        Some(self.clip.current().unwrap_or(Rect::new(0.0, 0.0, w, h)))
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
        self.shape.rect(r.x, r.y, r.w, r.h);
        self.emit_shape(color);
    }

    fn draw_rect_outline(&mut self, rect: Rect, thickness: f32, color: Color) {
        self.begin_draw();
        let r = self.draw_cam.rect_to_screen(rect);
        let t = self.draw_cam.length(thickness);
        self.shape.rect_outline(r.x, r.y, r.w, r.h, t);
        self.emit_shape(color);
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
        // Half the thickness inside, as a square outline's.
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
        self.shape.rect_turned(r.x, r.y, r.w, r.h, rotation_radians);
        self.emit_shape(color);
    }

    fn draw_circle(&mut self, center: Vec2, radius: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        self.shape.circle(c.x, c.y, self.draw_cam.length(radius));
        self.emit_shape(color);
    }

    fn draw_circles(&mut self, batch: &[Circle]) {
        self.begin_draw();
        if batch.is_empty() {
            return;
        }
        let pixels = match self.model {
            Some(m) => m.matrix2.x_axis.length().max(m.matrix2.y_axis.length()),
            None => 1.0,
        };
        let cam = self.draw_cam;
        let screen = batch.iter().map(|c| {
            let p = cam.world_to_screen(c.center);
            ScreenCircle {
                x: p.x,
                y: p.y,
                radius: cam.length(c.radius),
                color: bytes(c.color),
            }
        });
        let mut buffers = std::mem::take(&mut self.circle_buffers);
        let mut corners = std::mem::take(&mut self.corners);
        let model = self.model;
        circles::tessellate(screen, pixels, &mut buffers, |points, indices| {
            corners.clear();
            corners.extend(points.iter().map(|p| {
                let at = Vec2::new(p.x, p.y);
                let at = model.map_or(at, |m| m.transform_point2(at));
                Vertex {
                    position: [at.x, at.y],
                    uv: [0.0, 0.0],
                    color: p.color,
                }
            }));
            self.emit(Source::White, &corners, indices);
        });
        self.corners = corners;
        self.circle_buffers = buffers;
    }

    fn draw_circle_outline(&mut self, center: Vec2, radius: f32, thickness: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let (r, t) = (
            self.draw_cam.length(radius),
            self.draw_cam.length(thickness),
        );
        self.shape.circle_outline(c.x, c.y, r, t);
        self.emit_shape(color);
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
        self.shape
            .polygon(c.x, c.y, sides, r, rotation.to_degrees());
        self.emit_shape(color);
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
        self.shape
            .polygon_outline(c.x, c.y, sides, r, rotation.to_degrees(), t);
        self.emit_shape(color);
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
        self.shape.arc(
            c.x,
            c.y,
            segments,
            r,
            start.to_degrees(),
            t,
            sweep.to_degrees(),
        );
        self.emit_shape(color);
    }

    fn draw_ellipse(&mut self, center: Vec2, radii: Vec2, rotation: f32, color: Color) {
        self.begin_draw();
        let c = self.draw_cam.world_to_screen(center);
        let r = radii * self.draw_cam.zoom;
        self.shape
            .ellipse(c.x, c.y, r.x, r.y, rotation.to_degrees());
        self.emit_shape(color);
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
        self.shape
            .ellipse_outline(c.x, c.y, r.x, r.y, rotation.to_degrees(), t);
        self.emit_shape(color);
    }

    fn draw_line(&mut self, a: Vec2, b: Vec2, thickness: f32, color: Color) {
        self.begin_draw();
        let (a, b) = (
            self.draw_cam.world_to_screen(a),
            self.draw_cam.world_to_screen(b),
        );
        self.shape.line(a, b, self.draw_cam.length(thickness));
        self.emit_shape(color);
    }

    fn draw_triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, color: Color) {
        self.begin_draw();
        let cam = self.draw_cam;
        self.shape.triangle(
            cam.world_to_screen(a),
            cam.world_to_screen(b),
            cam.world_to_screen(c),
        );
        self.emit_shape(color);
    }

    fn draw_triangles(&mut self, vertices: &[ColorVertex]) {
        self.begin_draw();
        let whole = vertices.len() / 3 * 3;
        let cam = self.draw_cam;
        // Whole triangles, under what sixteen-bit indices can name.
        let mut corners = std::mem::take(&mut self.corners);
        let mut indices = std::mem::take(&mut self.shape.indices);
        for chunk in vertices[..whole].chunks(3 * 20_000) {
            corners.clear();
            corners.extend(chunk.iter().map(|v| {
                let p = self.place(cam.world_to_screen(v.pos));
                Vertex {
                    position: [p.x, p.y],
                    uv: [0.0, 0.0],
                    color: bytes(v.color),
                }
            }));
            indices.clear();
            indices.extend(0..chunk.len() as u16);
            self.emit(Source::White, &corners, &indices);
        }
        indices.clear();
        self.shape.indices = indices;
        self.corners = corners;
    }

    fn draw_sprite(&mut self, texture: TextureId, dst: Rect, src: Option<Rect>, tint: Color) {
        self.draws += 1; // not `begin_draw`: the queue goes on
        let Some((picture, _)) = self.textures.get(&texture.raw()) else {
            return;
        };
        let size = (picture.width as f32, picture.height as f32);
        self.stats.sprites += 1;
        let dst = self.draw_cam.rect_to_screen(dst);
        let corners = circles::sprite_corners(
            size,
            (dst.x, dst.y, dst.w, dst.h),
            src.map(|r| (r.x, r.y, r.w, r.h)),
        );
        let corners = self.quad(corners, bytes(tint));
        if self.model.is_some() {
            self.stats.placed += 1;
        }
        // Sprites wait for each other in the plain blend only (ADR-126).
        if self.blend != BlendMode::Alpha {
            self.draw_queued();
            self.emit(Source::Texture(texture.raw()), &corners, &QUAD_INDICES);
            return;
        }
        let kind = queue::Kind {
            texture: texture.raw(),
            turn: None,
        };
        let quad = corners.map(|v| (v.position[0], v.position[1]));
        let (w, h) = self.surface();
        self.queued.push(kind, quad, corners, w, h);
    }

    fn set_blend(&mut self, blend: BlendMode) {
        if blend != self.blend {
            self.draw_queued();
            self.blend = blend;
        }
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn begin_picture(
        &mut self,
        picture: ember_servers::Picture,
        width: u32,
        height: u32,
        clear: Color,
    ) -> bool {
        self.draw_queued();
        let most = self.gpu.device.limits().max_texture_dimension_2d;
        if self.inside.is_some() || width == 0 || height == 0 || width.max(height) > most {
            return false;
        }
        let ember_servers::Picture::Canvas = picture;
        // What the frame holds so far is under the picture: sent first.
        self.flush_between();
        sized(
            &self.gpu,
            &mut self.canvas,
            width,
            height,
            TextureFilter::Nearest,
        );
        self.inside = Some(Inside {
            width: self.width,
            height: self.height,
            scale: self.scale,
            cleared: self.cleared,
            clear: self.clear,
            clip: std::mem::take(&mut self.clip),
            camera: self.camera,
        });
        // One picture pixel to a unit.
        (self.width, self.height, self.scale) = (width, height, 1.0);
        self.clear = clear;
        self.cleared = false;
        self.set_camera(Camera2d::IDENTITY);
        true
    }

    fn end_picture(&mut self) {
        if self.inside.is_none() {
            return;
        }
        self.flush_between();
        let camera = self.leave_picture();
        self.set_camera(camera.unwrap_or(self.camera));
    }

    fn draw_picture(&mut self, picture: ember_servers::Picture, dst: Rect) {
        self.begin_draw();
        let ember_servers::Picture::Canvas = picture;
        // A picture is not read while draws land on it.
        if self.inside.is_some() {
            return;
        }
        let Some((w, h)) = self
            .canvas
            .as_ref()
            .map(|c| (c.picture.width, c.picture.height))
        else {
            return;
        };
        // Shown at a whole number of times its size it is sharp as it
        // is; else it is first grown to the next whole number, sharp,
        // and that is brought down smoothly.
        let shown = dst.w * self.scale;
        let (source, size) = match grow_by(w, shown) {
            Some(by) if self.grow(w * by, h * by) => (Source::Grown, (w * by, h * by)),
            _ => (Source::Canvas, (w, h)),
        };
        let corners = circles::sprite_corners(
            (size.0 as f32, size.1 as f32),
            (dst.x, dst.y, dst.w, dst.h),
            None,
        );
        let corners = corners.map(|(x, y, u, v)| Vertex {
            position: [x, y],
            uv: [u, v],
            color: [255; 4],
        });
        self.emit_with(source, Look::Opaque, &corners, &QUAD_INDICES);
    }

    fn draw_text(&mut self, text: &str, pos: Vec2, size: f32, color: Color) {
        self.draw_glyphs(self.font(), text, pos, size, color);
    }

    fn draw_text_with_font(
        &mut self,
        font: FontId,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        if self.text.has(font) {
            self.draw_glyphs(Some(font), text, pos, size, color);
        }
    }

    fn measure_text(&self, text: &str, size: f32) -> TextMetrics {
        self.text
            .measure(self.font(), text, size as u16, self.frame_scale())
    }

    fn measure_text_with_font(&self, font: FontId, text: &str, size: f32) -> TextMetrics {
        if !self.text.has(font) {
            return self.measure_text(text, size);
        }
        self.text
            .measure(Some(font), text, size as u16, self.frame_scale())
    }

    fn set_default_font(&mut self, font: Option<FontId>) {
        self.default_font = font;
    }

    fn create_texture(&mut self, image: &Image) -> Result<TextureId, ServerError> {
        if image.width() == 0 || image.height() == 0 {
            return Err(ServerError::Backend("empty image".into()));
        }
        // Smoothed until the engine says otherwise, as on OpenGL.
        let filter = TextureFilter::Linear;
        let made = picture(
            &self.gpu,
            image.width(),
            image.height(),
            image.as_bytes(),
            filter,
        );
        self.next_texture += 1;
        self.textures.insert(self.next_texture, (made, filter));
        Ok(TextureId::new(self.next_texture))
    }

    fn destroy_texture(&mut self, id: TextureId) {
        // Sprites still queued with it are drawn first.
        self.flush_before_change(id);
        self.textures.remove(&id.raw());
    }

    fn set_texture_filter(&mut self, id: TextureId, filter: TextureFilter) {
        if self
            .textures
            .get(&id.raw())
            .is_none_or(|(_, f)| *f == filter)
        {
            return;
        }
        self.flush_before_change(id);
        if let Some((picture, was)) = self.textures.get_mut(&id.raw()) {
            picture.bind = bind(&self.gpu, &picture.texture, filter);
            *was = filter;
        }
    }

    fn update_texture(&mut self, id: TextureId, x: u32, y: u32, image: &Image) -> bool {
        let Some((picture, _)) = self.textures.get(&id.raw()) else {
            return false;
        };
        let fits = x
            .checked_add(image.width())
            .is_some_and(|r| r <= picture.width)
            && y.checked_add(image.height())
                .is_some_and(|b| b <= picture.height);
        if !fits || image.width() == 0 || image.height() == 0 {
            return false;
        }
        // What was drawn with the old pixels is drawn before they go.
        self.flush_before_change(id);
        let Some((picture, _)) = self.textures.get(&id.raw()) else {
            return false;
        };
        write(&self.gpu, &picture.texture, x, y, image);
        true
    }

    fn create_font(&mut self, bytes: &[u8]) -> Result<FontId, ServerError> {
        self.text.add(bytes)
    }

    fn destroy_font(&mut self, id: FontId) {
        if self.text.remove(id) {
            self.flush();
            self.glyph_pages.retain(|(font, _), _| *font != Some(id));
        }
    }

    fn supports(&self, feature: RenderFeature) -> bool {
        // Layers and a game's shaders, lights and shadows are the next
        // steps (ADR-134).
        matches!(
            feature,
            RenderFeature::AlphaBlending | RenderFeature::BlendModes | RenderFeature::Pictures
        )
    }

    fn draw_count(&self) -> u64 {
        self.draws
    }

    fn pixel_density(&self) -> f32 {
        self.frame_scale()
    }

    fn read_back(&mut self, area: Rect) -> Option<Image> {
        let frame = self.read_pixels()?;
        crop(&frame, area, self.scale)
    }

    fn wait_for_gpu(&mut self) {
        self.flush();
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    fn frame_stats(&self) -> RenderStats {
        self.last_stats
    }
}

impl WgpuRenderer {
    /// Draw what the frame holds before texture `id` changes under it,
    /// if anything was drawn with it.
    fn flush_before_change(&mut self, id: TextureId) {
        self.draw_queued();
        let source = Source::Texture(id.raw());
        if self.calls.iter().any(|c| c.source == source) {
            self.flush();
        }
    }
}
