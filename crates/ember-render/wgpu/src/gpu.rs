//! The GPU and what every renderer on it shares: the device, the draw
//! pipelines (one per blend mode and target format), the samplers.

use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

use ember_servers::{BlendMode, TextureFilter};

/// One corner as the GPU reads it: 20 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// Where, in surface units.
    pub position: [f32; 2],
    /// Where in the picture, 0 to 1.
    pub uv: [f32; 2],
    /// The tint, 0 to 255 a channel.
    pub color: [u8; 4],
}

/// How a draw is laid on what is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look {
    /// Through a blend mode.
    Blend(BlendMode),
    /// The plain blend on a layer, where alpha adds up as "over" does:
    /// the layer's own alpha is then right when it is laid down.
    LayerAlpha,
    /// Whole, in place of what is there, alpha 1: a picture shown.
    Opaque,
    /// Through a shader: the frame's material draw of that number.
    Material(u32),
    /// Writes only alpha, as given: shadows (0) in the light map, and
    /// the light again (1) once drawn (ADR-101).
    ShadowMask,
    /// Adds a light by the map's alpha, which it leaves as it is.
    Through,
    /// Multiplies the map's alpha by a soft shadow edge (ADR-105).
    Penumbra,
}

/// The format of a picture drawn off screen and of every texture. Not
/// an sRGB one: colours are blended as the numbers they are.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Kept for the windows' surfaces.
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    /// What the adapter calls itself, for a message.
    pub adapter_name: String,
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// Group 0: the view.
    pub view_layout: wgpu::BindGroupLayout,
    /// Group 1: a picture and how it is read.
    pub picture_layout: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    pipelines: Mutex<HashMap<(Look, wgpu::TextureFormat), Arc<wgpu::RenderPipeline>>>,
}

/// The GPU, found once for the whole program; or why there is none.
#[cfg(not(target_arch = "wasm32"))]
pub fn gpu() -> Result<Arc<Gpu>, String> {
    static GPU: OnceLock<Result<Arc<Gpu>, String>> = OnceLock::new();
    GPU.get_or_init(|| {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        pollster::block_on(Gpu::open(instance, None)).map(Arc::new)
    })
    .clone()
}

/// A page has no GPU of its own: one is found for a canvas, and the
/// page cannot wait for it (`WgpuRenderer::on_canvas`).
#[cfg(target_arch = "wasm32")]
pub fn gpu() -> Result<Arc<Gpu>, String> {
    Err("in a page the GPU is found for a canvas".into())
}

impl Gpu {
    /// Find the GPU and open it. `surface` is what it must draw on:
    /// WebGL has no GPU without one. A browser answers later, so this
    /// is a future; elsewhere it is ready at once.
    pub async fn open(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'static>>,
    ) -> Result<Self, String> {
        let options = |software| wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            force_fallback_adapter: software,
            compatible_surface: surface,
            ..Default::default()
        };
        let adapter = match instance.request_adapter(&options(false)).await {
            Ok(adapter) => Ok(adapter),
            // No GPU: a software one will do (a CI machine).
            Err(_) => instance.request_adapter(&options(true)).await,
        }
        .map_err(|e| format!("no graphics adapter for wgpu: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("ember"),
                // Nothing WebGL2 lacks is asked for (ADR-134).
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("wgpu could not open {}: {e}", info.name))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ember draw"),
            source: wgpu::ShaderSource::Wgsl(include_str!("draw.wgsl").into()),
        });
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ember view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let picture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ember picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ember draw"),
            bind_group_layouts: &[Some(&view_layout), Some(&picture_layout)],
            immediate_size: 0,
        });
        let sampler = |filter: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ember picture"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        Ok(Self {
            nearest: sampler(wgpu::FilterMode::Nearest),
            linear: sampler(wgpu::FilterMode::Linear),
            adapter_name: format!("{} ({:?})", info.name, info.backend),
            instance,
            adapter,
            shader,
            layout,
            view_layout,
            picture_layout,
            pipelines: Mutex::new(HashMap::new()),
            device,
            queue,
        })
    }

    /// The most pixels a texture or a window's surface may be wide or
    /// high. wgpu ends the program over it.
    pub fn most(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Whether it takes a texture of `width` × `height` pixels; or an
    /// error that says how large `what` is.
    pub fn takes(&self, what: &str, width: u32, height: u32) -> Result<(), String> {
        let most = self.most();
        if width.max(height) <= most {
            return Ok(());
        }
        Err(format!(
            "{what} of {width}x{height} pixels is larger than this GPU takes ({most} a side)"
        ))
    }

    pub fn sampler(&self, filter: TextureFilter) -> &wgpu::Sampler {
        match filter {
            TextureFilter::Nearest => &self.nearest,
            TextureFilter::Linear => &self.linear,
        }
    }

    /// The pipeline that draws with `look` on a target of `format`, made
    /// the first time it is asked for.
    pub fn pipeline(&self, look: Look, format: wgpu::TextureFormat) -> Arc<wgpu::RenderPipeline> {
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        pipelines
            .entry((look, format))
            .or_insert_with(|| Arc::new(self.make_pipeline(look, format)))
            .clone()
    }

    /// A pipeline that draws through a shader's `fragment` stage (entry
    /// `main`, ADR-138), which reads `group` as its group 1, laid as
    /// `lay` on a target of `format`.
    pub fn material_pipeline(
        &self,
        label: &str,
        fragment: &wgpu::ShaderModule,
        group: &wgpu::BindGroupLayout,
        lay: crate::shaders::Lay,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        use crate::shaders::Lay;
        use wgpu::{BlendComponent, BlendFactor, BlendOperation};
        let add = |src_factor, dst_factor| BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        };
        // Alpha adds up as "over" does, so a layer's alpha is right; on
        // an opaque screen it stays 1.
        let alpha_over = add(BlendFactor::One, BlendFactor::OneMinusSrcAlpha);
        let keep = add(BlendFactor::Zero, BlendFactor::One);
        let mut write_mask = wgpu::ColorWrites::ALL;
        let (color, alpha) = match lay {
            Lay::Blend(BlendMode::Alpha) => (
                add(BlendFactor::SrcAlpha, BlendFactor::OneMinusSrcAlpha),
                alpha_over,
            ),
            Lay::Blend(BlendMode::Add) => (
                add(BlendFactor::SrcAlpha, BlendFactor::One),
                add(BlendFactor::One, BlendFactor::One),
            ),
            // The shader gives `mix(1, colour, alpha)`.
            Lay::Blend(BlendMode::Multiply) => (
                add(BlendFactor::Dst, BlendFactor::Zero),
                add(BlendFactor::Zero, BlendFactor::One),
            ),
            // The shader gives the colour times its alpha.
            Lay::Blend(BlendMode::Screen) => {
                (add(BlendFactor::One, BlendFactor::OneMinusSrc), alpha_over)
            }
            // The screen is opaque after a screen effect: its alpha too.
            Lay::Replace => (
                add(BlendFactor::One, BlendFactor::Zero),
                add(BlendFactor::One, BlendFactor::Zero),
            ),
            // As `Look::Blend(Add)` and `Look::Through` lay a light.
            Lay::Light => (add(BlendFactor::SrcAlpha, BlendFactor::One), keep),
            Lay::LightThrough => {
                write_mask = wgpu::ColorWrites::COLOR;
                (add(BlendFactor::DstAlpha, BlendFactor::One), keep)
            }
        };
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&self.view_layout), Some(group)],
                immediate_size: 0,
            });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4];
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: fragment,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState { color, alpha }),
                        write_mask,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }

    fn make_pipeline(&self, look: Look, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        use wgpu::{BlendComponent, BlendFactor, BlendOperation};
        let add = |src_factor, dst_factor| BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        };
        // What is there keeps its alpha, but under the plain blend,
        // which lays alpha as it lays colour.
        let keep = add(BlendFactor::Zero, BlendFactor::One);
        let over = add(BlendFactor::SrcAlpha, BlendFactor::OneMinusSrcAlpha);
        let mut write_mask = wgpu::ColorWrites::ALL;
        let (entry, blend) = match look {
            Look::Blend(BlendMode::Alpha) => ("plain", Some((over, over))),
            Look::Blend(BlendMode::Add) => (
                "plain",
                Some((add(BlendFactor::SrcAlpha, BlendFactor::One), keep)),
            ),
            Look::Blend(BlendMode::Multiply) => (
                "multiply",
                Some((add(BlendFactor::Dst, BlendFactor::Zero), keep)),
            ),
            Look::Blend(BlendMode::Screen) => (
                "screen",
                Some((add(BlendFactor::One, BlendFactor::OneMinusSrc), keep)),
            ),
            Look::LayerAlpha => (
                "plain",
                Some((over, add(BlendFactor::One, BlendFactor::OneMinusSrcAlpha))),
            ),
            // No blend: what is drawn takes the place of what is there.
            Look::Opaque => ("opaque", None),
            // A material has a pipeline of its own (`material_pipeline`);
            // asked here it is drawn plainly.
            Look::Material(_) => ("plain", Some((over, over))),
            // The light map's alpha holds the shadows of the light
            // being drawn: only these two write it, and write no colour.
            Look::ShadowMask => {
                write_mask = wgpu::ColorWrites::ALPHA;
                ("plain", None)
            }
            // The map's alpha times the edge's: a shadow (0) stays one,
            // two soft edges over each other darken it more.
            Look::Penumbra => {
                write_mask = wgpu::ColorWrites::ALPHA;
                (
                    "penumbra",
                    Some((keep, add(BlendFactor::Zero, BlendFactor::SrcAlpha))),
                )
            }
            Look::Through => {
                write_mask = wgpu::ColorWrites::COLOR;
                (
                    "through",
                    Some((add(BlendFactor::DstAlpha, BlendFactor::One), keep)),
                )
            }
        };
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4];
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ember draw"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: blend.map(|(color, alpha)| wgpu::BlendState { color, alpha }),
                        write_mask,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }
}
