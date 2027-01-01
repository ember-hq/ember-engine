//! `WgpuRenderer`: the engine's draws on wgpu (ADR-139).
//!
//! Every draw becomes coloured, textured triangles in surface units,
//! placed by the engine's own code (`ember_servers::mesh`), and joins
//! one list for the frame in the order it was asked. A run of draws
//! with the same picture, blend and clip is one draw call. Sprites wait
//! in the queue of ADR-126 first, so sprites
//! of two pictures taking turns still cost few draw calls.
//!
//! The node transform is applied here, on the CPU: no model matrix on
//! the GPU, and so no draw call per matrix.
//!
//! A picture off screen (the game's canvas, ADR-140) is a second place
//! draws can land: what the frame holds is sent before draws change
//! place, and the picture is then shown with its pixels sharp.
//!
//! A layer is a third: draws land on a clear texture until it is laid
//! on what was there through a shader. A draw through a shader has a
//! pipeline of its own and a block of values, all the frame's blocks in
//! one buffer.
//!
//! Lights are a picture of their own, multiplied over what was drawn,
//! and a sprite's normal map is written into a third, the relief the
//! lights shade by (`lights`, ADR-141).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_servers::mesh::circles::{self, QUAD_INDICES, ScreenCircle};
use ember_servers::mesh::place::{grow_by, scissor_box, snap_text};
use ember_servers::mesh::queue::{self, Queue};
use ember_servers::mesh::shapes::Shape;
use ember_servers::rounded::{self, RoundedMesh};
use ember_servers::text::{Fonts, GlyphQuad};
use ember_servers::{
    BlendMode, Camera2d, Circle, ClipStack, ColorVertex, FontId, Light, Material, MeshVertex,
    Outlines, ParamKind, RenderFeature, RenderStats, RenderingServer, ServerError, ShaderCode,
    ShaderId, ShaderTarget, SpriteFx, TextMetrics, TextureFilter, TextureId, TransformStack,
    shader,
};
use glam::{Affine2, Vec2};

use crate::gpu::{FORMAT, Gpu, Look, Vertex};
use crate::shaders::{Frame, Lay, Program, Shaders};
use crate::window::{WindowLink, surface_size};

mod lights;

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
    /// The layer of that depth, as it was last drawn.
    Layer(usize),
    /// What was under a screen effect when it was drawn.
    Seen,
    /// A round light's fall-off.
    Glow,
    /// The light map, as the last lights left it.
    LightMap,
    /// The relief picture: the normals of what was drawn.
    Relief,
    /// The frame, kept beside a window that cannot be read.
    Frame,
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
    filter: TextureFilter,
    format: wgpu::TextureFormat,
}

/// An open layer: how the surface under it was left.
struct Layer {
    /// The box its shader sees, in surface units.
    area: Rect,
    cleared: bool,
    clear: Color,
}

/// One draw through a shader.
struct MaterialDraw {
    program: Arc<Program>,
    /// Where its block starts in the frame's blocks.
    block_at: u32,
    /// What it reads: the picture drawn, then its picture parameters.
    pictures: Vec<Source>,
}

/// What one pass reads. Every pass between two sends has its own: what
/// is written into a buffer is there before any of the passes sent with
/// it, so two passes cannot share one.
struct PassBuffers {
    view: wgpu::Buffer,
    view_bind: wgpu::BindGroup,
    /// What the view buffer holds: it is written only when it changes.
    view_sent: Option<[f32; 4]>,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    blocks: Option<wgpu::Buffer>,
}

impl PassBuffers {
    fn new(gpu: &Gpu) -> Self {
        let view = gpu.device.create_buffer(&wgpu::BufferDescriptor {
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
                resource: view.as_entire_binding(),
            }],
        });
        Self {
            view,
            view_bind,
            view_sent: None,
            vertices: None,
            indices: None,
            blocks: None,
        }
    }
}

/// The passes recorded and not sent yet. They go together, once a
/// frame: a browser's WebGL2 makes every send wait (ADR-151).
#[derive(Default)]
struct Recorded {
    encoder: Option<wgpu::CommandEncoder>,
    /// The game's textures these passes read: one that changes has them
    /// sent first.
    read: HashSet<u64>,
    /// How many of the renderer's `buffers` they use.
    passes: usize,
    /// Sends since the renderer was made.
    sends: u64,
}

/// Layers open at once, at most.
const MAX_LAYERS: usize = 4;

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
    /// Whether the window's picture can be read back. Where it cannot
    /// (a page's canvas, in WebGPU and WebGL alike) the frame is drawn
    /// on `beside` and shown at its end: a screen effect reads what is
    /// under it.
    readable: bool,
    beside: Option<Canvas>,
    link: WindowLink,
}

impl WindowTarget {
    /// The format draws are written to the window in: never an sRGB
    /// one.
    fn shown_format(&self) -> wgpu::TextureFormat {
        self.config.format.remove_srgb_suffix()
    }

    /// The frame as drawn so far, where it can be read.
    fn drawn(&self) -> Option<&wgpu::Texture> {
        if self.readable {
            self.frame.as_ref().map(|(frame, _)| &frame.texture)
        } else {
            self.beside.as_ref().map(|c| &c.picture.texture)
        }
    }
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
    /// The layers open now, and a texture for each depth.
    layers: Vec<Layer>,
    layer_targets: Vec<Option<Canvas>>,
    /// What a screen effect reads: a copy of what was under it.
    seen: Option<Canvas>,
    /// The light map and a light's fall-off, once a frame had lights.
    light_map: Option<Canvas>,
    glow: Option<Picture>,
    relief: lights::Relief,
    shaders: Shaders,
    /// The list's draws through a shader, and their blocks end to end.
    materials: Vec<MaterialDraw>,
    blocks: Vec<u8>,
    /// A block starts on a multiple of this.
    block_align: usize,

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

    /// The buffers of each pass, kept from frame to frame.
    buffers: Vec<PassBuffers>,
    recorded: Recorded,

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
    // Cut, not rounded.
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
        gpu.takes("a picture", width, height)?;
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
        Self::on_surface(gpu, surface, width, height, scale)
    }

    /// A renderer that draws in a page's `canvas`, `width` × `height`
    /// pixels with `scale` of them to a unit, and the link its host
    /// keeps. Or why this browser cannot.
    ///
    /// By the browser's WebGPU, or by WebGL2 where it has none or
    /// `webgpu` is false. A canvas keeps the first of the two it was
    /// drawn on with. The renderer sets the canvas's size in pixels;
    /// its size on the page is the page's own.
    #[cfg(target_arch = "wasm32")]
    pub async fn on_canvas(
        canvas: wgpu::web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
        scale: f32,
        webgpu: bool,
    ) -> Result<(Self, WindowLink), String> {
        let mut wanted = wgpu::InstanceDescriptor::new_without_display_handle();
        wanted.backends = wgpu::Backends::GL;
        if webgpu {
            wanted.backends |= wgpu::Backends::BROWSER_WEBGPU;
        }
        let instance = wgpu::util::new_instance_with_webgpu_detection(wanted).await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| format!("this browser cannot draw with WebGPU or WebGL2: {e}"))?;
        let gpu = Arc::new(Gpu::open(instance, Some(&surface)).await?);
        Self::on_surface(gpu, surface, width, height, scale)
    }

    fn on_surface(
        gpu: Arc<Gpu>,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<(Self, WindowLink), String> {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let (width, height, scale) = surface_size(width, height, scale, gpu.most());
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
        // Read back for a screen effect or a screenshot, where the
        // system lets a window be.
        let readable = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        if readable {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        surface.configure(&gpu.device, &config);
        let link = WindowLink::default();
        let target = Target::Window(Box::new(WindowTarget {
            surface,
            config,
            frame: None,
            readable,
            beside: None,
            link: link.clone(),
        }));
        let drawn = if readable { format } else { FORMAT };
        Ok((Self::on(gpu, target, drawn, width, height, scale), link))
    }

    fn on(
        gpu: Arc<Gpu>,
        target: Target,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Self {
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
            layers: Vec::new(),
            layer_targets: Vec::new(),
            seen: None,
            light_map: None,
            glow: None,
            relief: lights::Relief::default(),
            shaders: Shaders::default(),
            materials: Vec::new(),
            blocks: Vec::new(),
            block_align: gpu.device.limits().min_uniform_buffer_offset_alignment as usize,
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
            buffers: Vec::new(),
            recorded: Recorded::default(),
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

    /// How many times work was sent to the GPU since the renderer was
    /// made: once a frame, and once more where a texture changes after
    /// it was drawn or the frame is read back.
    pub fn sends(&self) -> u64 {
        self.recorded.sends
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
                let drawn = window.drawn()?.clone();
                // Many windows keep blue first.
                let swapped = matches!(
                    drawn.format(),
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                );
                (drawn, swapped)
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
        self.encoder().copy_texture_to_buffer(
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
        self.send();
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
    /// picture: text is rasterized for the window.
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
        // A clip "with no end" is as wide as a number can be.
        let x1 = x.saturating_add(w).clamp(0, self.width as i32);
        let y1 = y.saturating_add(h).clamp(0, self.height as i32);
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
        self.emit_with(source, self.look(), corners, indices);
    }

    /// How a plain draw is laid down now: the blend, which on a layer
    /// keeps the layer's alpha right.
    fn look(&self) -> Look {
        match self.blend {
            BlendMode::Alpha if !self.layers.is_empty() => Look::LayerAlpha,
            blend => Look::Blend(blend),
        }
    }

    /// The format of what draws land on now.
    fn dest_format(&self) -> wgpu::TextureFormat {
        if self.inside.is_some() || !self.layers.is_empty() {
            FORMAT
        } else {
            self.format
        }
    }

    /// The texture `source` names and how it is read, if it is there.
    fn texture_of(&self, source: Source) -> Option<(&wgpu::Texture, TextureFilter)> {
        fn canvas(c: &Option<Canvas>) -> Option<(&wgpu::Texture, TextureFilter)> {
            c.as_ref().map(|c| (&c.picture.texture, c.filter))
        }
        match source {
            Source::White => Some((&self.white.texture, TextureFilter::Nearest)),
            Source::Texture(id) => self.textures.get(&id).map(|(p, f)| (&p.texture, *f)),
            Source::Glyphs(font, page) => self
                .glyph_pages
                .get(&(font, page))
                .map(|p| (&p.texture, TextureFilter::Linear)),
            Source::Canvas => canvas(&self.canvas),
            Source::Grown => canvas(&self.grown),
            Source::Layer(depth) => self.layer_targets.get(depth).and_then(canvas),
            Source::Seen => canvas(&self.seen),
            Source::Glow => self
                .glow
                .as_ref()
                .map(|p| (&p.texture, TextureFilter::Linear)),
            Source::LightMap => canvas(&self.light_map),
            Source::Relief => canvas(&self.relief.target),
            Source::Frame => match &self.target {
                Target::Window(window) => canvas(&window.beside),
                Target::Picture { .. } => None,
            },
        }
    }

    /// Ready `use_` for one draw that reads `drawn`: its program for
    /// this place and its block of values. The number to draw it with
    /// (`Look::Material`), or `None` when it cannot be drawn: then draw
    /// plainly.
    fn material(
        &mut self,
        use_: &Material,
        target: ShaderTarget,
        lay: Lay,
        frame: &Frame,
        drawn: Source,
    ) -> Option<u32> {
        let format = self.dest_format();
        self.material_on(use_, target, lay, frame, drawn, format, &[])
    }

    /// [`material`](Self::material) for a draw on a picture of the
    /// renderer's own, in `format`. `own` gives its picture parameters,
    /// in order, the renderer's pictures to read in place of a game's
    /// texture.
    #[allow(clippy::too_many_arguments)]
    fn material_on(
        &mut self,
        use_: &Material,
        target: ShaderTarget,
        lay: Lay,
        frame: &Frame,
        drawn: Source,
        format: wgpu::TextureFormat,
        own: &[Source],
    ) -> Option<u32> {
        let gpu = self.gpu.clone();
        let program = self
            .shaders
            .program(&gpu, use_.shader, target, lay, format)?;
        let code = self.shaders.code(use_.shader)?;
        let mut pictures = vec![drawn];
        let mut sizes = Vec::new();
        for (param, v) in code.params.iter().zip(use_.values) {
            if param.kind != ParamKind::Image {
                continue;
            }
            if let Some(source) = own.get(pictures.len() - 1) {
                let size = self
                    .texture_of(*source)
                    .map(|(t, _)| (t.width(), t.height()));
                let (w, h) = size.map_or((0.0, 0.0), |(w, h)| (w as f32, h as f32));
                pictures.push(*source);
                sizes.push([w, h, 1.0 / w.max(1.0), 1.0 / h.max(1.0)]);
                continue;
            }
            // `[texture, width, height, 1]` from the node's slot; a
            // picture that is gone reads white, with no size.
            let id = v[0] as u64;
            match (v[3] > 0.5).then(|| self.textures.get(&id)).flatten() {
                Some((p, _)) => {
                    let (w, h) = (p.width as f32, p.height as f32);
                    pictures.push(Source::Texture(id));
                    sizes.push([w, h, 1.0 / w, 1.0 / h]);
                }
                None => {
                    pictures.push(Source::White);
                    sizes.push([0.0; 4]);
                }
            }
        }
        let at = self.blocks.len().next_multiple_of(self.block_align.max(1));
        self.blocks.resize(at, 0);
        program.write_block(code, use_, frame, &sizes, &mut self.blocks);
        self.materials.push(MaterialDraw {
            program,
            block_at: at as u32,
            pictures,
        });
        Some(self.materials.len() as u32 - 1)
    }

    /// A rectangle of the surface drawn from the same place of a
    /// picture as large as the surface: no camera, no node transform.
    fn emit_same_place(&mut self, source: Source, look: Look, area: Rect) {
        let (w, h) = self.surface();
        let (x0, y0, x1, y1) = (area.x, area.y, area.x + area.w, area.y + area.h);
        let corner = |x: f32, y: f32| Vertex {
            position: [x, y],
            uv: [x / w, y / h],
            color: [255; 4],
        };
        let corners = [
            corner(x0, y0),
            corner(x1, y0),
            corner(x1, y1),
            corner(x0, y1),
        ];
        self.emit_with(source, look, &corners, &QUAD_INDICES);
    }

    /// Copy what draws have landed on so far, for a screen effect to
    /// read. `false` when there is no picture (a window hidden or
    /// being resized): the effect is then not drawn.
    fn see(&mut self) -> bool {
        self.flush_between();
        let under = if let Some(depth) = self.layers.len().checked_sub(1) {
            self.texture_of(Source::Layer(depth))
                .map(|(t, _)| t.clone())
        } else if self.inside.is_some() {
            self.texture_of(Source::Canvas).map(|(t, _)| t.clone())
        } else {
            match &self.target {
                Target::Picture { texture, .. } => Some(texture.clone()),
                Target::Window(window) => window.drawn().cloned(),
            }
        };
        let Some(under) = under else {
            return false;
        };
        let (width, height) = (under.width(), under.height());
        sized(
            &self.gpu,
            &mut self.seen,
            width,
            height,
            TextureFilter::Linear,
            under.format(),
        );
        let Some(seen) = &self.seen else {
            return false;
        };
        let seen = seen.picture.texture.clone();
        self.encoder().copy_texture_to_texture(
            under.as_image_copy(),
            seen.as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        true
    }

    /// [`emit`](Self::emit) with a look of its own.
    fn emit_with(&mut self, source: Source, look: Look, corners: &[Vertex], indices: &[u16]) {
        self.emit_clipped(source, look, self.scissor(), corners, indices);
    }

    /// [`emit_with`](Self::emit_with) with a clip of its own: `None`
    /// for none at all.
    fn emit_clipped(
        &mut self,
        source: Source,
        look: Look,
        scissor: Option<(u32, u32, u32, u32)>,
        corners: &[Vertex],
        indices: &[u16],
    ) {
        if indices.is_empty() {
            return;
        }
        let base = self.vertices.len() as u32;
        let first = self.indices.len() as u32;
        self.vertices.extend_from_slice(corners);
        self.indices
            .extend(indices.iter().map(|i| base + u32::from(*i)));
        self.emitted(source, look, scissor, corners.len(), first);
    }

    /// Say how to draw the indices from `first` on, just laid down with
    /// `corners` vertices.
    fn emitted(
        &mut self,
        source: Source,
        look: Look,
        scissor: Option<(u32, u32, u32, u32)>,
        corners: usize,
        first: u32,
    ) {
        let count = self.indices.len() as u32 - first;
        self.stats.vertices += corners as u64;
        match self.calls.last_mut() {
            Some(c) if c.source == source && c.look == look && c.scissor == scissor => {
                c.count += count;
            }
            last => {
                if last.is_some_and(|c| c.source != source) {
                    self.stats.texture_switches += 1;
                }
                self.stats.batches += 1;
                self.calls.push(Call {
                    first,
                    count,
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

    /// A sprite through the material draw of that `number`, `by`
    /// texture pixels more on every side: room for a line or a glow.
    #[allow(clippy::too_many_arguments)]
    fn emit_sprite_grown(
        &mut self,
        texture: TextureId,
        size: (f32, f32),
        dst: Rect,
        src: Rect,
        by: f32,
        tint: Color,
        number: u32,
    ) {
        // Lit, it covers the relief under it as a plain sprite does: the
        // sprite itself, not the margin.
        let own = self.draw_cam.rect_to_screen(dst);
        let corners = circles::sprite_corners(
            size,
            (own.x, own.y, own.w, own.h),
            Some((src.x, src.y, src.w, src.h)),
        );
        let corners = self.quad(corners, bytes(tint));
        self.note_sprite(texture, own, &corners);
        let (px, py) = (dst.w / src.w.abs() * by, dst.h / src.h.abs() * by);
        let (sx, sy) = (src.w.signum() * by, src.h.signum() * by);
        let dst = Rect::new(dst.x - px, dst.y - py, dst.w + px * 2.0, dst.h + py * 2.0);
        let src = Rect::new(src.x - sx, src.y - sy, src.w + sx * 2.0, src.h + sy * 2.0);
        self.draws += 1;
        self.stats.sprites += 1;
        let dst = self.draw_cam.rect_to_screen(dst);
        let corners = circles::sprite_corners(
            size,
            (dst.x, dst.y, dst.w, dst.h),
            Some((src.x, src.y, src.w, src.h)),
        );
        let corners = self.quad(corners, bytes(tint));
        if self.model.is_some() {
            self.stats.placed += 1;
        }
        let source = Source::Texture(texture.raw());
        self.emit_with(source, Look::Material(number), &corners, &QUAD_INDICES);
    }

    /// Close the newest layer: its list is drawn on it, and draws land
    /// on what was under it again. The layer and its depth, to lay it.
    fn leave_layer(&mut self) -> Option<(Layer, usize)> {
        if self.layers.is_empty() {
            return None;
        }
        self.flush_between();
        let layer = self.layers.pop()?;
        self.cleared = layer.cleared;
        self.clear = layer.clear;
        Some((layer, self.layers.len()))
    }

    /// Count a draw request, and draw the queued sprites before it.
    fn begin_draw(&mut self) {
        self.draws += 1;
        self.draw_queued();
        self.shape.clear();
        self.relief.before = None;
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
                // A character many times as wide as high: left out.
                if let Err(e) = self.gpu.takes("a glyph", page.width(), page.height()) {
                    ember_core::log_warn!("⚠️  text: {e}");
                    continue;
                }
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

    /// Where passes and copies are recorded until they are sent.
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        let gpu = &self.gpu;
        self.recorded
            .encoder
            .get_or_insert_with(|| gpu.device.create_command_encoder(&Default::default()))
    }

    /// Send the passes recorded to the GPU, in one go.
    fn send(&mut self) {
        let recorded = &mut self.recorded;
        recorded.read.clear();
        recorded.passes = 0;
        if let Some(encoder) = recorded.encoder.take() {
            self.gpu.queue.submit([encoder.finish()]);
            recorded.sends += 1;
        }
    }

    /// Record what the frame holds: one pass over what draws land on
    /// (the frame, or the picture being drawn), cleared first if it has
    /// not been yet.
    fn flush(&mut self) {
        self.draw_queued();
        if self.cleared && self.calls.is_empty() {
            return;
        }
        let dest = if let Some(depth) = self.layers.len().checked_sub(1) {
            self.layer_targets
                .get(depth)
                .and_then(|t| t.as_ref())
                .map(|c| (c.view.clone(), FORMAT))
        } else if self.inside.is_some() {
            self.canvas.as_ref().map(|c| (c.view.clone(), FORMAT))
        } else {
            let format = self.format;
            self.target_view().map(|view| (view, format))
        };
        let Some((view, format)) = dest else {
            // No frame to draw on (a window hidden or being resized):
            // this one is dropped.
            self.cleared = true;
            self.forget_list();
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
        let number = self.recorded.passes;
        self.recorded.passes += 1;
        if self.buffers.len() == number {
            self.buffers.push(PassBuffers::new(&gpu));
        }
        let own = &mut self.buffers[number];
        if own.view_sent != Some(to_clip) {
            gpu.queue
                .write_buffer(&own.view, 0, bytemuck::cast_slice(&to_clip));
            own.view_sent = Some(to_clip);
        }
        let view_bind = own.view_bind.clone();
        let vertices = grown(
            &gpu,
            &mut own.vertices,
            bytemuck::cast_slice(&self.vertices),
            wgpu::BufferUsages::VERTEX,
        )
        .clone();
        let indices = grown(
            &gpu,
            &mut own.indices,
            bytemuck::cast_slice(&self.indices),
            wgpu::BufferUsages::INDEX,
        )
        .clone();
        // Each draw through a shader reads its block and its pictures
        // through a group of its own, made for this pass.
        let groups: Vec<Option<wgpu::BindGroup>> = if self.materials.is_empty() {
            Vec::new()
        } else {
            let blocks = grown(
                &gpu,
                &mut own.blocks,
                &self.blocks,
                wgpu::BufferUsages::UNIFORM,
            )
            .clone();
            self.materials
                .iter()
                .map(|m| self.material_group(m, &blocks))
                .collect()
        };
        for source in self
            .calls
            .iter()
            .map(|c| &c.source)
            .chain(self.materials.iter().flat_map(|m| &m.pictures))
        {
            if let Source::Texture(id) = source {
                self.recorded.read.insert(*id);
            }
        }
        let mut encoder = (self.recorded.encoder.take())
            .unwrap_or_else(|| gpu.device.create_command_encoder(&Default::default()));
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
                pass.set_bind_group(0, &view_bind, &[]);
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
                if let Look::Material(number) = call.look {
                    let made = self
                        .materials
                        .get(number as usize)
                        .zip(groups.get(number as usize).and_then(|group| group.as_ref()));
                    // A picture gone since the draw was asked: skipped.
                    let Some((material, group)) = made else {
                        continue;
                    };
                    pass.set_pipeline(&material.program.pipeline);
                    if clip != Some((x, y, cw, ch)) {
                        pass.set_scissor_rect(x, y, cw, ch);
                        clip = Some((x, y, cw, ch));
                    }
                    pass.set_bind_group(1, group, &[material.block_at]);
                    pass.draw_indexed(call.first..call.first + call.count, 0, 0..1);
                    // The next plain draw says its pipeline and its
                    // picture again: this group took their place.
                    look = Some(call.look);
                    source = None;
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
                    Source::Layer(depth) => self
                        .layer_targets
                        .get(depth)
                        .and_then(|t| t.as_ref())
                        .map(|c| &c.picture.bind),
                    Source::Seen => self.seen.as_ref().map(|c| &c.picture.bind),
                    Source::Glow => self.glow.as_ref().map(|p| &p.bind),
                    Source::LightMap => self.light_map.as_ref().map(|c| &c.picture.bind),
                    Source::Relief => self.relief.target.as_ref().map(|c| &c.picture.bind),
                    Source::Frame => match &self.target {
                        Target::Window(window) => window.beside.as_ref().map(|c| &c.picture.bind),
                        Target::Picture { .. } => None,
                    },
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
        self.recorded.encoder = Some(encoder);
        self.forget_list();
    }

    /// Empty the list of what is waiting to be drawn.
    fn forget_list(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.calls.clear();
        self.materials.clear();
        self.blocks.clear();
    }

    /// The group one draw through a shader reads: its block in
    /// `blocks`, then each of its pictures. `None` when one is gone.
    fn material_group(
        &self,
        draw: &MaterialDraw,
        blocks: &wgpu::Buffer,
    ) -> Option<wgpu::BindGroup> {
        let mut views = Vec::with_capacity(draw.pictures.len());
        for source in &draw.pictures {
            let (texture, filter) = self.texture_of(*source)?;
            // Colours are read as the numbers they are (ADR-139), also
            // from a window's picture kept in an sRGB format.
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(texture.format().remove_srgb_suffix()),
                ..Default::default()
            });
            views.push((view, filter));
        }
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: shader::BLOCK_BINDING,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: blocks,
                offset: 0,
                size: draw.program.block_binding_size(),
            }),
        }];
        for (i, (view, filter)) in views.iter().enumerate() {
            let (texture, sampler) = shader::picture_bindings(i);
            entries.push(wgpu::BindGroupEntry {
                binding: texture,
                resource: wgpu::BindingResource::TextureView(view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: sampler,
                resource: wgpu::BindingResource::Sampler(self.gpu.sampler(*filter)),
            });
        }
        Some(
            self.gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ember material"),
                    layout: &draw.program.group,
                    entries: &entries,
                }),
        )
    }

    /// Grow the canvas by a whole number onto its second picture,
    /// `width` × `height` pixels, each of its pixels a sharp square.
    /// `false` when the GPU takes none that large.
    fn grow(&mut self, width: u32, height: u32) -> bool {
        if width.max(height) > self.gpu.most() {
            return false;
        }
        // The list is sent first: it may still read the picture as it
        // was grown the last time.
        self.flush_between();
        sized(
            &self.gpu,
            &mut self.grown,
            width,
            height,
            TextureFilter::Linear,
            FORMAT,
        );
        let Some(view) = self.grown.as_ref().map(|g| g.view.clone()) else {
            return false;
        };
        self.show_whole(Source::Canvas, &view, FORMAT, (width, height));
        true
    }

    /// A pass of its own: `source` laid whole over `view`, `size`
    /// pixels large, alpha 1. The list must be empty.
    fn show_whole(
        &mut self,
        source: Source,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) {
        let (w, h) = (size.0 as f32, size.1 as f32);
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
            source,
            look: Look::Opaque,
            scissor: None,
        });
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        self.pass(view, format, size, (w, h), clear);
    }

    /// What this frame is drawn on; `None` when the window has nothing
    /// to give.
    fn target_view(&mut self) -> Option<wgpu::TextureView> {
        match &mut self.target {
            Target::Picture { view, .. } => Some(view.clone()),
            Target::Window(window) if !window.readable => {
                let (w, h) = (self.width, self.height);
                let filter = TextureFilter::Nearest;
                sized(&self.gpu, &mut window.beside, w, h, filter, FORMAT);
                window.beside.as_ref().map(|c| c.view.clone())
            }
            Target::Window(_) => self.window_view(),
        }
    }

    /// The window's own frame, asked for the first time it is needed;
    /// `None` when the window has none to give.
    fn window_view(&mut self) -> Option<wgpu::TextureView> {
        let Target::Window(window) = &mut self.target else {
            return None;
        };
        if window.frame.is_none() {
            let mut tries = 0;
            let frame = loop {
                // The display's pace is kept here: the wait for it is told
                // to the host apart from the game's work.
                // The engine's clock, for a page has no `Instant`.
                let asked = ember_core::perf::now();
                let frame = window.surface.get_current_texture();
                if let Some((from, to)) = asked.zip(ember_core::perf::now()) {
                    window
                        .link
                        .waited(Duration::from_secs_f64((to - from).max(0.0)));
                }
                match frame {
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
                format: Some(window.shown_format()),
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
        let most = self.gpu.most();
        let scale = match scale.is_finite() && scale > 0.0 {
            true => scale,
            false => self.scale,
        };
        let (width, height, scale) = surface_size(width, height, scale, most);
        self.scale = scale;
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
            Target::Picture { .. } => return self.send(),
        };
        let picture = if asked { self.read_pixels() } else { None };
        self.show_beside();
        self.send();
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

    /// Lay the frame drawn beside the window over the window's own.
    fn show_beside(&mut self) {
        let format = match &self.target {
            Target::Window(window) if !window.readable && window.beside.is_some() => {
                window.shown_format()
            }
            _ => return,
        };
        if let Some(view) = self.window_view() {
            self.show_whole(Source::Frame, &view, format, (self.width, self.height));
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

/// Make `slot` a picture of `width` × `height` pixels in `format`
/// that draws can land on, be copied to and from, and read with
/// `filter`, unless it is one already.
fn sized(
    gpu: &Gpu,
    slot: &mut Option<Canvas>,
    width: u32,
    height: u32,
    filter: TextureFilter,
    format: wgpu::TextureFormat,
) {
    if slot.as_ref().is_some_and(|c| {
        (c.picture.width, c.picture.height, c.filter, c.format) == (width, height, filter, format)
    }) {
        return;
    }
    // Read as the numbers it holds, whatever the format says (ADR-139).
    let plain = format.remove_srgb_suffix();
    let view_formats: &[wgpu::TextureFormat] = if plain == format { &[] } else { &[plain] };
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
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats,
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(plain),
        ..Default::default()
    });
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ember canvas"),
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
    });
    *slot = Some(Canvas {
        picture: Picture {
            texture,
            bind,
            width,
            height,
        },
        view,
        filter,
        format,
    });
}

/// `r` grown by `by` on every side.
fn grow_rect(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + by * 2.0, r.h + by * 2.0)
}

/// Where `a` and `b` overlap, if they do.
fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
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
        // A layer or a picture left open by the last frame is not this
        // frame's.
        self.layers.clear();
        self.leave_picture();
        // Drawn outside a frame: sent before the window may change.
        self.send();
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
        self.forget_list();
        self.relief.new_frame();
        self.shaders.settle();
    }

    fn end_frame(&mut self) {
        // A layer left open is closed unshown, then the picture.
        while self.leave_layer().is_some() {}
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
        if self.relief_under() {
            let alpha = bytes(color)[3];
            let shape = std::mem::take(&mut self.shape);
            let corners = shape.points.iter().map(|p| self.place(*p));
            let corners: Vec<(Vec2, u8)> = corners.map(|p| (p, alpha)).collect();
            self.note_flat(&corners, &shape.indices);
            self.shape = shape;
        }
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

    fn draw_dots(&mut self, texture: TextureId, dots: &[Circle]) {
        self.begin_draw();
        if dots.is_empty() || !self.textures.contains_key(&texture.raw()) {
            return;
        }
        let (cam, model) = (self.draw_cam, self.model);
        // Straight into the frame's lists: a hundred thousand are eight
        // megabytes, not to be copied twice.
        let base = self.vertices.len() as u32;
        let first = self.indices.len() as u32;
        self.vertices.reserve(dots.len() * 4);
        self.indices.reserve(dots.len() * 6);
        let turn = model.map_or(glam::Mat2::IDENTITY, |m| m.matrix2);
        for (n, d) in dots.iter().enumerate() {
            let at = cam.world_to_screen(d.center);
            let at = model.map_or(at, |m| m.transform_point2(at));
            let r = cam.length(d.radius);
            let (x, y) = (turn.x_axis * r, turn.y_axis * r);
            let color = bytes(d.color);
            let corner = |p: Vec2, uv: [f32; 2]| Vertex {
                position: [p.x, p.y],
                uv,
                color,
            };
            self.vertices.extend([
                corner(at - x - y, [0.0, 0.0]),
                corner(at + x - y, [1.0, 0.0]),
                corner(at + x + y, [1.0, 1.0]),
                corner(at - x + y, [0.0, 1.0]),
            ]);
            let from = base + n as u32 * 4;
            self.indices
                .extend(QUAD_INDICES.map(|i| from + u32::from(i)));
        }
        self.stats.sprites += dots.len() as u64;
        let (look, scissor) = (self.look(), self.scissor());
        let source = Source::Texture(texture.raw());
        self.emitted(source, look, scissor, dots.len() * 4, first);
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
            if self.relief_under() {
                let spot = corners.iter().map(|v| (Vec2::from(v.position), v.color[3]));
                let spot: Vec<(Vec2, u8)> = spot.collect();
                self.note_flat(&spot, &indices);
            }
            self.emit(Source::White, &corners, &indices);
        }
        indices.clear();
        self.shape.indices = indices;
        self.corners = corners;
    }

    fn draw_mesh(&mut self, texture: TextureId, vertices: &[MeshVertex], indices: &[u16]) {
        self.begin_draw();
        let Some((picture, _)) = self.textures.get(&texture.raw()) else {
            return;
        };
        let size = Vec2::new(picture.width as f32, picture.height as f32);
        // What sixteen-bit indices can name.
        if vertices.len() > usize::from(u16::MAX) + 1 {
            return;
        }
        let cam = self.draw_cam;
        let corners: Vec<Vertex> = vertices
            .iter()
            .map(|v| {
                let p = self.place(cam.world_to_screen(v.pos));
                let uv = v.uv / size;
                Vertex {
                    position: [p.x, p.y],
                    uv: [uv.x, uv.y],
                    color: bytes(v.color),
                }
            })
            .collect();
        let indices: Vec<u16> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|&i| usize::from(i) < corners.len()))
            .flatten()
            .copied()
            .collect();
        if indices.is_empty() {
            return;
        }
        if self.relief_under() {
            let spot = corners.iter().map(|v| (Vec2::from(v.position), v.color[3]));
            let spot: Vec<(Vec2, u8)> = spot.collect();
            self.note_flat(&spot, &indices);
        }
        self.emit(Source::Texture(texture.raw()), &corners, &indices);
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
        self.note_sprite(texture, dst, &corners);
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
        self.begin_scaled_picture(picture, width, height, 1, clear)
    }

    fn begin_scaled_picture(
        &mut self,
        picture: ember_servers::Picture,
        width: u32,
        height: u32,
        scale: u32,
        clear: Color,
    ) -> bool {
        self.draw_queued();
        // A picture the graphics card cannot take is drawn one to one.
        let scale = match width.max(height).checked_mul(scale) {
            Some(most) if most <= self.gpu.most() => scale.max(1),
            _ => 1,
        };
        if self.inside.is_some()
            || !self.layers.is_empty()
            || width == 0
            || height == 0
            || width.max(height) > self.gpu.most()
        {
            return false;
        }
        let ember_servers::Picture::Canvas = picture;
        // What the frame holds so far is under the picture: sent first.
        self.flush_between();
        sized(
            &self.gpu,
            &mut self.canvas,
            width * scale,
            height * scale,
            TextureFilter::Nearest,
            FORMAT,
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
        // `scale` picture pixels to a unit: the size here is in pixels.
        (self.width, self.height, self.scale) = (width * scale, height * scale, scale as f32);
        self.clear = clear;
        self.cleared = false;
        self.set_camera(Camera2d::IDENTITY);
        true
    }

    fn end_picture(&mut self) {
        if self.inside.is_none() {
            return;
        }
        // A layer begun in the picture and left open ends with it,
        // unshown.
        while self.leave_layer().is_some() {}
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

    fn draw_normal_map(&mut self, normal: TextureId, dst: Rect, src: Option<Rect>) {
        self.note_normal(normal, dst, src);
    }

    fn draw_lights(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.lights_over(ambient, lights, shadows, false);
    }

    fn draw_unlit(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.lights_over(ambient, lights, shadows, true);
    }

    fn draw_sprite_fx(
        &mut self,
        texture: TextureId,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
        fx: SpriteFx,
    ) {
        // The effects are made for the plain blend; a glow has no outline.
        if fx.is_none() || self.blend != BlendMode::Alpha {
            return self.draw_sprite(texture, dst, src, tint);
        }
        let size = self.textures.get(&texture.raw());
        let Some((tw, th)) = size.map(|(p, _)| (p.width as f32, p.height as f32)) else {
            return;
        };
        let src = src.unwrap_or(Rect::new(0.0, 0.0, tw, th));
        if src.w == 0.0 || src.h == 0.0 {
            return;
        }
        let Some(shader) = self.shaders.fx() else {
            return self.draw_sprite(texture, dst, Some(src), tint);
        };
        let edges = |at: f32, len: f32, of: f32| (at.min(at + len) / of, at.max(at + len) / of);
        let ((u0, u1), (v0, v1)) = (edges(src.x, src.w, tw), edges(src.y, src.h, th));
        let frame = Frame {
            bounds: [u0, v0, u1, v1],
            texel: [1.0 / tw, 1.0 / th, src.w.abs(), src.h.abs()],
            premultiplied: false,
        };
        let (f, o) = (fx.flash, fx.outline);
        let values = [[f.r, f.g, f.b, f.a], [o.r, o.g, o.b, o.a]];
        let material = Material {
            shader,
            values: &values,
            time: 0.0,
        };
        self.draw_queued();
        let source = Source::Texture(texture.raw());
        let lay = Lay::Blend(self.blend);
        let Some(number) = self.material(&material, ShaderTarget::Picture, lay, &frame, source)
        else {
            return self.draw_sprite(texture, dst, Some(src), tint);
        };
        // One texture pixel more on every side, for the outline.
        self.emit_sprite_grown(texture, (tw, th), dst, src, 1.0, tint, number);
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
        let size = self.textures.get(&texture.raw());
        let Some((tw, th)) = size.map(|(p, _)| (p.width as f32, p.height as f32)) else {
            return;
        };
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
        self.draw_queued();
        let source = Source::Texture(texture.raw());
        let lay = Lay::Blend(self.blend);
        let Some(number) = self.material(material, ShaderTarget::Picture, lay, &frame, source)
        else {
            return self.draw_sprite(texture, dst, Some(src), tint);
        };
        // `MARGIN` texture pixels more on every side.
        self.emit_sprite_grown(texture, (tw, th), dst, src, shader::MARGIN, tint, number);
    }

    fn begin_layer(&mut self, area: Rect) -> bool {
        let (w, h) = self.surface();
        let reach = grow_rect(area, shader::MARGIN);
        if self.layers.len() >= MAX_LAYERS
            || area.w <= 0.0
            || area.h <= 0.0
            || !reach.intersects(&Rect::new(0.0, 0.0, w, h))
        {
            return false;
        }
        // What is under the layer is drawn before draws change place.
        self.flush_between();
        let depth = self.layers.len();
        if self.layer_targets.len() <= depth {
            self.layer_targets.push(None);
        }
        // In a picture the layer's pixels are the picture's: sharp.
        let filter = if self.inside.is_some() {
            TextureFilter::Nearest
        } else {
            TextureFilter::Linear
        };
        sized(
            &self.gpu,
            &mut self.layer_targets[depth],
            self.width,
            self.height,
            filter,
            FORMAT,
        );
        self.layers.push(Layer {
            area,
            cleared: self.cleared,
            clear: self.clear,
        });
        self.clear = Color::new(0.0, 0.0, 0.0, 0.0);
        self.cleared = false;
        true
    }

    fn end_layer(&mut self, material: &Material) {
        let Some((layer, depth)) = self.leave_layer() else {
            return;
        };
        let (w, h) = self.surface();
        let area = layer.area;
        let frame = Frame {
            bounds: [
                area.x / w,
                area.y / h,
                (area.x + area.w) / w,
                (area.y + area.h) / h,
            ],
            texel: [1.0 / w, 1.0 / h, area.w, area.h],
            premultiplied: true,
        };
        let source = Source::Layer(depth);
        let lay = Lay::Blend(self.blend);
        match self.material(material, ShaderTarget::Picture, lay, &frame, source) {
            Some(number) => {
                let shown = grow_rect(area, shader::MARGIN);
                self.emit_same_place(source, Look::Material(number), shown);
            }
            // Drawn plainly: the layer, as it is.
            None => self.emit_same_place(source, self.look(), area),
        }
    }

    fn draw_screen_material(&mut self, area: Rect, material: &Material) {
        let (w, h) = self.surface();
        let Some(area) = intersection(area, Rect::new(0.0, 0.0, w, h)) else {
            return;
        };
        let frame = Frame {
            bounds: [
                area.x / w,
                area.y / h,
                (area.x + area.w) / w,
                (area.y + area.h) / h,
            ],
            texel: [1.0 / w, 1.0 / h, area.w, area.h],
            premultiplied: false,
        };
        if !self.see() {
            return;
        }
        let made = self.material(
            material,
            ShaderTarget::Screen,
            Lay::Replace,
            &frame,
            Source::Seen,
        );
        if let Some(number) = made {
            self.emit_same_place(Source::Seen, Look::Material(number), area);
        }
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
        self.gpu
            .takes("a picture", image.width(), image.height())
            .map_err(ServerError::Backend)?;
        // Smoothed until the engine says otherwise.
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
        if self.recorded.read.contains(&id.raw()) {
            self.send();
        }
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
        matches!(
            feature,
            RenderFeature::AlphaBlending
                | RenderFeature::BlendModes
                | RenderFeature::Pictures
                | RenderFeature::CustomShaders
                | RenderFeature::Lights
                | RenderFeature::Shadows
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
        self.send();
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
        if self.calls.iter().any(|c| c.source == source)
            || self.materials.iter().any(|m| m.pictures.contains(&source))
        {
            self.flush();
        }
    }
}
