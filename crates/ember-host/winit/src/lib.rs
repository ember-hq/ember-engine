//! Ember's desktop host for the wgpu backend (ADR-139): a winit window,
//! its keys, mouse, touches and gamepads, and the loop that runs a game
//! in it.
//!
//! The frame's rules are the engine's (`FrameDriver`, ADR-136); this
//! crate answers its questions from winit. It is the only crate that
//! names winit, and it does not name wgpu: the renderer takes the
//! window as a plain handle.
//!
//! It is the window of every desktop game (ADR-145). What a game asks of the system around the window (the clipboard, a
//! saved file, dropped files) is `ember-platform`'s, shared with the
//! web's host (ADR-143); `system` keeps it between two frames.

mod input;
#[cfg(target_os = "macos")]
mod menu;
mod run;
mod system;

use ember_core::MainLoop;
use ember_input::InputSink;
use ember_render_wgpu::WgpuRenderer;
use ember_servers::WindowConfig;
use ember_servers::host::{FetchStep, Fetched, Host};

/// A winit window drawn with wgpu.
pub struct Winit;

static SMALLEST: std::sync::Mutex<Option<(u32, u32)>> = std::sync::Mutex::new(None);

impl Winit {
    /// Windows opened from now on cannot be made smaller than this, in
    /// logical pixels: for a tool whose panels need the room.
    pub fn smallest_window(width: u32, height: u32) {
        *SMALLEST.lock().unwrap_or_else(|e| e.into_inner()) = Some((width, height));
    }
}

impl Host for Winit {
    type Renderer = WgpuRenderer;

    const NAME: &'static str = "wgpu";

    /// A game's files are read from the disk, where a desktop game has
    /// them. A failure is written to the log and shown in the window
    /// until it is closed. `Err` when there was no window at all: no
    /// window system, no window, or nothing to draw in it with.
    fn run_fetching<L, F>(config: WindowConfig, step: F) -> Result<(), String>
    where
        L: MainLoop + InputSink + 'static,
        F: FnMut(&Fetched) -> FetchStep<L, Self::Renderer> + 'static,
    {
        run::run(config, step)
    }
}
