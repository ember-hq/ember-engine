//! Ember's second rendering backend: wgpu, which draws with each
//! system's own graphics API (Metal, Vulkan, Direct3D 12).
//!
//! Stage 1 of ADR-134 (ADR-139): sprites, shapes, text, clipping, the
//! transform stack and the four blend modes, drawn to a picture with no
//! window or to a window the host crate opens. Stage 2 (ADR-140): the
//! picture off screen, layers, screen effects, the built-in shaders
//! and a game's own. Stage 3 (ADR-141): lights and their shadows;
//! relief from normal maps comes next, and until then a sprite with a
//! normal map is lit flat.
//!
//! This is the only crate that names wgpu (`make gates`).

mod gpu;
mod renderer;
mod shaders;
mod window;

pub use renderer::WgpuRenderer;
pub use window::WindowLink;

use ember_servers::Backend;

/// wgpu as the tools see it (ADR-135): the [`Backend`] behind
/// `--backend wgpu`.
pub struct Wgpu;

impl Backend for Wgpu {
    type Renderer = WgpuRenderer;
    const NAME: &'static str = "wgpu";
    const DRAWS: bool = true;

    /// A machine with no graphics adapter at all (not even a software
    /// one) cannot draw.
    fn ready() -> Result<(), String> {
        gpu::gpu().map(|_| ())
    }

    /// # Panics
    ///
    /// When there is no graphics adapter: ask [`ready`](Self::ready)
    /// first.
    fn offscreen(width: u32, height: u32) -> WgpuRenderer {
        WgpuRenderer::offscreen(width, height).unwrap_or_else(|why| panic!("{why}"))
    }

    /// No window is needed to draw a picture: the frames just run.
    fn run_hidden(_title: &str, mut frame: impl FnMut() -> bool + 'static) {
        while frame() {}
    }
}
