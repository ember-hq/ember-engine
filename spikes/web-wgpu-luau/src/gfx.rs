//! winit + wgpu on the page's canvas: a clear and one coloured quad, the
//! quad's colour asked from Luau every frame (when built with `luau`).

use std::cell::RefCell;
use std::sync::Arc;

use wasm_bindgen::prelude::*;
use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::{Window, WindowId};

const CANVAS_ID: &str = "spike-canvas";
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

const SHADER: &str = r"
struct VertexOut {
    @builtin(position) position: vec4f,
    @location(0) colour: vec3f,
}

@vertex
fn vs(@location(0) position: vec2f, @location(1) colour: vec3f) -> VertexOut {
    var out: VertexOut;
    out.position = vec4f(position, 0.0, 1.0);
    out.colour = colour;
    return out;
}

@fragment
fn fs(in: VertexOut) -> @location(0) vec4f {
    return vec4f(in.colour, 1.0);
}
";

/// Two triangles, x and y in clip space.
const QUAD: [[f32; 2]; 6] = [
    [-0.5, -0.5],
    [0.5, -0.5],
    [0.5, 0.5],
    [-0.5, -0.5],
    [0.5, 0.5],
    [-0.5, 0.5],
];

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    adapter: String,
    frames: u64,
    colour: [f32; 3],
    script_error: Option<String>,
}

thread_local! {
    static GFX: RefCell<Option<Gfx>> = const { RefCell::new(None) };
    static STATUS: RefCell<String> = const { RefCell::new(String::new()) };
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
    #[wasm_bindgen(js_namespace = console, js_name = log)]
    fn console_log(text: &str);
}

fn status(text: String) {
    console_log(&format!("gfx: {text}"));
    STATUS.with(|s| *s.borrow_mut() = text);
}

fn vertex_bytes(colour: [f32; 3]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(QUAD.len() * 5 * 4);
    for [x, y] in QUAD {
        for value in [x, y, colour[0], colour[1], colour[2]] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

impl Gfx {
    async fn new(window: Arc<Window>) -> Result<Self, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::GL;
        // With the `webgpu` feature the page asks for WebGPU first, unless
        // its address says `?backend=gl`.
        if cfg!(feature = "webgpu") && !page_query().contains("backend=gl") {
            desc.backends |= wgpu::Backends::BROWSER_WEBGPU;
        }
        // Drops WebGPU from the list when the browser has none.
        let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;

        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("create_surface: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request_adapter: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("spike"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request_device: {e}"))?;

        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        // A non-sRGB format, so the colour Luau returns is the pixel's.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .or(caps.formats.first().copied())
            .ok_or("no surface format")?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("the adapter cannot draw to the canvas")?;
        config.format = format;
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("quad"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("quad"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 5 * 4,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("quad"),
            contents: &vertex_bytes([1.0, 0.5, 0.0]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            pipeline,
            vertices,
            adapter: format!(
                "backend {:?}, adapter \"{}\", driver \"{}\" {}, surface {:?}",
                info.backend, info.name, info.driver, info.driver_info, format
            ),
            frames: 0,
            colour: [0.0; 3],
            script_error: None,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn draw(&mut self) {
        let t = (performance_now() / 1000.0) as f32;
        match colour(t) {
            Ok(colour) => {
                self.colour = colour;
                self.script_error = None;
            }
            Err(message) => self.script_error = Some(message),
        }
        self.queue
            .write_buffer(&self.vertices, 0, &vertex_bytes(self.colour));

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.05, g: 0.07, b: 0.15, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.draw(0..QUAD.len() as u32, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        self.frames += 1;
    }
}

/// The quad's colour at `t` seconds: Luau's `colour(t)` when the VM is in.
fn colour(t: f32) -> Result<[f32; 3], String> {
    #[cfg(feature = "luau")]
    return crate::luau::colour(t).map_err(|e| e.to_string());
    #[cfg(not(feature = "luau"))]
    Ok([t.sin() * 0.5 + 0.5, 0.5, 0.0])
}

fn page_query() -> String {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default()
}

#[derive(Default)]
struct App {
    window: Option<Arc<Window>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(CANVAS_ID))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("the page has no canvas");
        let attributes = Window::default_attributes()
            .with_canvas(Some(canvas))
            .with_inner_size(LogicalSize::new(WIDTH, HEIGHT));
        let window = Arc::new(event_loop.create_window(attributes).expect("window"));
        self.window = Some(window.clone());
        // wgpu's adapter and device arrive through promises: the renderer
        // is built in a task, frames start when it is there.
        wasm_bindgen_futures::spawn_local(async move {
            match Gfx::new(window.clone()).await {
                Ok(gfx) => {
                    status(format!("ready: {}", gfx.adapter));
                    GFX.with(|cell| *cell.borrow_mut() = Some(gfx));
                    window.request_redraw();
                }
                Err(message) => status(format!("FAILED: {message}")),
            }
        });
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        GFX.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(gfx) = guard.as_mut() else { return };
            match event {
                WindowEvent::Resized(size) => gfx.resize(size.width, size.height),
                WindowEvent::RedrawRequested => {
                    gfx.draw();
                    // On the web this is requestAnimationFrame.
                    gfx.window.request_redraw();
                }
                _ => {}
            }
        });
    }
}

pub fn start() {
    status("starting".to_string());
    let event_loop = EventLoop::new().expect("event loop");
    // Returns at once; the browser calls back into the app from then on.
    event_loop.spawn_app(App::default());
}

/// For the page: the renderer's state in one line.
#[wasm_bindgen]
pub fn gfx_info() -> String {
    GFX.with(|cell| match cell.borrow().as_ref() {
        Some(gfx) => format!(
            "{} {}x{} | frames {} | colour {:.3} {:.3} {:.3}{}",
            gfx.adapter,
            gfx.config.width,
            gfx.config.height,
            gfx.frames,
            gfx.colour[0],
            gfx.colour[1],
            gfx.colour[2],
            gfx.script_error
                .as_ref()
                .map(|e| format!(" | script error: {e}"))
                .unwrap_or_default()
        ),
        None => STATUS.with(|s| s.borrow().clone()),
    })
}
