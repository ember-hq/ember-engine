//! Reference `RenderingServer` implementation on macroquad.
//!
//! The only crate that imports `macroquad` for rendering. Everything
//! above it talks through `ember_servers::RenderingServer`.
//!
//! ## Usage
//!
//! ```ignore
//! use ember_render_macroquad::MacroquadRenderer;
//! use ember_servers::RenderingServer;
//!
//! let mut renderer = MacroquadRenderer::new();
//! renderer.begin_frame(Rect::new(0.0, 0.0, 800.0, 600.0));
//! // ... draw calls ...
//! renderer.end_frame();
//! macroquad::window::next_frame().await;
//! ```

mod app;
#[cfg(not(target_arch = "wasm32"))]
mod backend;
mod convert;
/// Gamepads (ADR-095): the crate every host shares.
pub use ember_gamepads as gamepad;
mod input;
mod looks;
mod page;
pub mod platform;
mod renderer;
mod run;
mod shaders;

pub use ember_servers as servers;
pub use ember_servers::RenderStats;
pub use ember_servers::host::{FetchStep, Fetched, Host};
pub use input::poll_input;
pub use platform::Platform;
pub use renderer::MacroquadRenderer;
#[cfg(not(target_arch = "wasm32"))]
pub use run::run_hidden;
pub use run::{WindowConfig, WindowIcon, conf_of, run, run_window, run_window_with};

/// macroquad, by name: the one type its two roles hang on. As a
/// [`Host`] it opens the window a player sees and runs a game in it;
/// as a [`Backend`](ember_servers::Backend) (not on the web) it draws
/// for the tools that need no window.
pub struct Macroquad;

// Re-export macroquad, the only path to it outside the two backend
// crates. No game imports it (checked by `make macroquad`).
pub use macroquad;
