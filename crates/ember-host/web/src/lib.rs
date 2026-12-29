//! Ember's browser host for the wgpu backend: a page's canvas, its
//! keys, mouse and fingers, and the loop that runs a game in it.
//!
//! The frame's rules are the engine's (`FrameDriver`, ADR-136); this
//! crate answers its questions from the page, through web-sys. It does
//! not name wgpu: the renderer takes the canvas.
//!
//! What events mean ([`input`]) has no browser in it and is tested on
//! the desktop, where the rest of the crate is not built.
//!
//! A page needs a canvas whose size its style gives, with the id
//! `glcanvas` ([`CANVAS`]). Where the browser can draw nothing the
//! canvas gets an event, [`FAILED`], with the reason as its `detail`:
//! the page says so in its own words.

#[cfg(target_arch = "wasm32")]
mod hooks;
pub mod input;
#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
mod run;
#[cfg(target_arch = "wasm32")]
mod system;
#[cfg(any(target_arch = "wasm32", test))]
mod waiting;

/// The id of the canvas a game plays in.
pub const CANVAS: &str = "glcanvas";

/// The event a canvas gets when no game can be drawn in it.
pub const FAILED: &str = "emberfailed";

/// A page's canvas drawn with wgpu.
#[cfg(target_arch = "wasm32")]
pub struct Web;

#[cfg(target_arch = "wasm32")]
impl ember_servers::host::Host for Web {
    type Renderer = ember_render_wgpu::WgpuRenderer;

    const NAME: &'static str = "wgpu";

    /// Returns at once: the page keeps the game going. `Err` when the
    /// page has no canvas; a browser that cannot draw in it is only
    /// known later, and told to the page ([`FAILED`]).
    fn run_fetching<L, F>(config: ember_servers::WindowConfig, step: F) -> Result<(), String>
    where
        L: ember_core::MainLoop + ember_input::InputSink + 'static,
        F: FnMut(
                &ember_servers::host::Fetched,
            ) -> ember_servers::host::FetchStep<L, Self::Renderer>
            + 'static,
    {
        run::run(config, step)
    }
}
