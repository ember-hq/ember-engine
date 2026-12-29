//! The window a game runs in, and what makes its sound (ADR-136).
//!
//! This is the one place in `ember` that says which host that is. A
//! game that opens its window with [`open_window`] is handed its
//! renderer and its audio and names neither: it is the same code when
//! the engine draws with something else.
//!
//! ```no_run
//! use ember::prelude::*;
//!
//! let window = WindowConfig::new("Hello", 320, 240);
//! ember::open_window(window, |renderer, audio| {
//!     let tree = NodeTree::new();
//!     SceneLoop::new(tree, renderer, audio, Rect::new(0.0, 0.0, 320.0, 240.0))
//! });
//! ```

use ember_core::MainLoop;
use ember_input::InputSink;
pub use ember_servers::host::{
    FetchStep, Fetched, FrameDriver, Host, HostWindow, WindowConfig, WindowIcon,
};

/// What opens the window: winit's, drawn with wgpu (ADR-145).
#[cfg(not(target_arch = "wasm32"))]
pub type Window = ember_host_winit::Winit;

/// What opens the window: the page's canvas, drawn with wgpu.
#[cfg(all(target_arch = "wasm32", feature = "wgpu-web"))]
pub type Window = ember_host_web::Web;

/// What opens the window: the page's canvas, drawn by macroquad until
/// the web moves too (ADR-134).
#[cfg(all(target_arch = "wasm32", not(feature = "wgpu-web")))]
pub type Window = ember_render_macroquad::Macroquad;

/// What draws in it.
pub type Renderer = <Window as Host>::Renderer;

/// What plays the sound: the system's sound device (ADR-142). With
/// no device it is silent and still takes everything it is asked.
#[cfg(not(target_arch = "wasm32"))]
pub type Audio = ember_audio_cpal::CpalAudio;

/// What plays the sound: the browser, with its own nodes (ADR-149).
#[cfg(all(target_arch = "wasm32", feature = "wgpu-web"))]
pub type Audio = ember_audio_web::WebAudio<ember_audio_web::Browser>;

/// What plays the sound: the browser, through macroquad.
#[cfg(all(target_arch = "wasm32", not(feature = "wgpu-web")))]
pub type Audio = ember_audio_macroquad::MacroquadAudio;

/// Open a window and run the game `make` builds, until it ends. `make`
/// is called once, when the window is open and can be drawn in, with
/// the renderer and the audio the game is to use.
///
/// With no window to open (no display, no graphics adapter) the reason
/// is written to the log and the program ends with exit code 1.
pub fn open_window<L>(config: WindowConfig, make: impl FnOnce(Renderer, Audio) -> L + 'static)
where
    L: MainLoop + InputSink + 'static,
{
    ended(Window::run(config, move |renderer| {
        make(renderer, Audio::new())
    }));
}

/// [`open_window`] for a game whose files come over the network, after
/// the window is open (the web): see [`Host::run_fetching`].
pub fn open_window_fetching<L, F>(config: WindowConfig, step: F)
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, Renderer> + 'static,
{
    ended(Window::run_fetching(config, step));
}

/// A game that had no window to run in did not run: say why and end
/// the program with a failure, so whoever started it can tell.
fn ended(result: Result<(), String>) {
    if let Err(why) = result {
        ember_core::log_error!("{why}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    /// A desktop game draws with wgpu (ADR-145).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_desktop_window_draws_with_wgpu() {
        use super::Host;
        assert_eq!(super::Window::NAME, "wgpu");
    }

    /// The door stays shut (ADR-136): in this crate only this file and
    /// `lib.rs` (the older `run_window` and `MacroquadRenderer`, kept
    /// for the games that use them) name a backend.
    #[test]
    fn only_two_files_name_a_backend() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // Written in pieces, so this test does not match itself.
        let names = [
            concat!("ember_render_", "macroquad"),
            concat!("ember_render_", "wgpu"),
            concat!("ember_host_", "winit"),
            concat!("ember_host_", "web"),
            concat!("ember_audio_", "macroquad"),
            concat!("ember_audio_", "cpal"),
            concat!("ember_audio_", "web"),
            concat!("Cpal", "Audio"),
            concat!("Macroquad", "Renderer"),
            concat!("Macroquad", "Audio"),
        ];
        let mut seen = 0;
        for entry in std::fs::read_dir(&src).unwrap() {
            let path = entry.unwrap().path();
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            seen += 1;
            if file == "host.rs" || file == "lib.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for name in names {
                let found: Vec<_> = text.lines().filter(|l| l.contains(name)).collect();
                assert!(found.is_empty(), "{file} names {name}: {found:?}");
            }
        }
        assert!(seen >= 3, "the crate's sources were not found");
    }
}
