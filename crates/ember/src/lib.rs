//! **Ember**, a 2D game engine in Rust: a tree of nodes with signals,
//! scenes saved as `.escene` files, swappable servers for rendering,
//! audio and input, and a scene editor. Native and web
//! (`wasm32-unknown-unknown`).
//!
//! This is the crate a game depends on. [`prelude`] has what most code
//! needs; the engine crates are also re-exported whole, by layer, for
//! the rest ([`core`], [`scene`], [`servers`], [`input`], [`assets`],
//! [`ui`]).
//!
//! ```no_run
//! use ember::prelude::*;
//!
//! #[derive(Node)]
//! #[class_name = "Hello"]
//! struct Hello {
//!     name: String,
//! }
//!
//! impl Node for Hello {
//!     fn draw(&self, ctx: &mut DrawContext) {
//!         ctx.render().draw_rect(Rect::new(40.0, 40.0, 80.0, 80.0), Color::WHITE);
//!     }
//! }
//!
//! fn main() {
//!     let mut tree = NodeTree::new();
//!     let root = tree.insert(Hello { name: "Hello".into() });
//!     tree.set_root(root);
//!     open_window(WindowConfig::new("Hello", 320, 240), move |renderer, audio| {
//!         SceneLoop::new(tree, renderer, audio, Rect::new(0.0, 0.0, 320.0, 240.0))
//!     });
//! }
//! ```
//!
//! The scene editor is a separate crate, `ember-editor`: a game plugs its
//! node classes into it, usually from an example or a dev-dependency.

pub use ember_core::MainLoop;
pub use project::{ProjectRun, run_project};

/// The window a game runs in: [`open_window`] (ADR-136).
pub mod host;
/// A dev run feeding the editor's Profiler tab from its own window.
#[cfg(not(target_arch = "wasm32"))]
pub mod profile_pipe;
/// Run a game from its project folder (`game.eproject`, ADR-067).
pub mod project;
pub use host::{WindowConfig, WindowIcon, open_window};
#[cfg(feature = "macroquad")]
#[allow(deprecated)]
pub use older::{run, run_window, run_window_with};

/// The names from before [`open_window`] (ADR-136). A game that uses
/// them makes its renderer before there is a window, which only
/// macroquad can do: they open macroquad's window, on the desktop too,
/// and go when macroquad does (ADR-145).
#[cfg(feature = "macroquad")]
mod older {
    use super::host::WindowConfig;
    use ember_core::MainLoop;
    use ember_input::InputSink;

    /// macroquad's renderer. [`open_window`](crate::open_window) hands a
    /// game the renderer of its window instead.
    #[deprecated(note = "use `open_window`, which gives the game its renderer")]
    pub type MacroquadRenderer = ember_render_macroquad::MacroquadRenderer;

    /// Run `game` inside an already-open macroquad context.
    #[deprecated(note = "use `open_window`, which gives the game its renderer")]
    pub async fn run<L: MainLoop + InputSink>(game: L) {
        ember_render_macroquad::run(game).await;
    }

    /// Open macroquad's window and run `game` until it ends.
    #[deprecated(note = "use `open_window`, which gives the game its renderer")]
    pub fn run_window<L: MainLoop + InputSink + 'static>(
        title: &str,
        width: i32,
        height: i32,
        game: L,
    ) {
        ember_render_macroquad::run_window(title, width, height, game);
    }

    /// `run_window` with a full `WindowConfig`.
    #[deprecated(note = "use `open_window`, which gives the game its renderer")]
    pub fn run_window_with<L: MainLoop + InputSink + 'static>(config: WindowConfig, game: L) {
        ember_render_macroquad::run_window_with(config, game);
    }
}

/// The `AssetServer`: textures, fonts, clips, scenes, hot reload.
pub use ember_assets as assets;
/// Math, colour, time, `Object`, `ClassDB`, variants, images.
pub use ember_core as core;
/// The per-frame `Input` snapshot and action maps (keys, gamepad, mouse,
/// touch, swipes).
pub use ember_input as input;
/// The node tree, signals, groups, `.escene` scenes, tile maps, sprites,
/// scene changes and the `SceneLoop`.
pub use ember_scene as scene;
/// The Luau script host (ADR-068), with the `script` feature.
#[cfg(feature = "script")]
pub use ember_script as script;
/// The server traits (`RenderingServer`, `AudioServer`, cameras) and
/// their mocks for headless tests.
pub use ember_servers as servers;
/// UI nodes: buttons, labels, containers, scrolling.
pub use ember_ui as ui;
#[doc(hidden)]
pub use ember_ui;

/// What `#[derive(Node)]` expands to outside the engine crates, so a game
/// needs only `ember` in its `Cargo.toml`. Not part of the public API.
#[doc(hidden)]
pub mod __private {
    pub use ember_core;
    pub use ember_scene;
}

/// What most game code needs: `use ember::prelude::*;`.
pub mod prelude {
    /// The window's sound under its older name, from when macroquad
    /// played it everywhere: [`crate::host::Audio`].
    pub use crate::host::Audio as MacroquadAudio;
    pub use crate::host::{WindowConfig, WindowIcon, open_window};
    #[cfg(feature = "macroquad")]
    #[allow(deprecated)]
    pub use crate::older::{MacroquadRenderer, run, run_window, run_window_with};
    pub use ember_core::math::{Rect, Transform2D};
    pub use ember_core::{Color, MainLoop, Object};
    pub use ember_input::prelude::*;
    pub use ember_macros::Node;
    pub use ember_scene::prelude::*;
    pub use ember_servers::{AudioServer, Camera2d, RenderingServer};
    pub use ember_ui::prelude::*;
    pub use glam::Vec2;
}
