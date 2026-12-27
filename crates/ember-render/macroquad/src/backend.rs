//! This backend as the tools see it (ADR-135): [`Macroquad`], the
//! [`Backend`] of `ember-editor play`, `render`, `test` and `perf`.

use ember_servers::Backend;

use crate::MacroquadRenderer;

/// OpenGL through macroquad, in a window nobody sees: see
/// [`run_hidden`](crate::run_hidden) for what each system shows.
pub struct Macroquad;

impl Backend for Macroquad {
    type Renderer = MacroquadRenderer;
    const NAME: &'static str = "macroquad";
    const DRAWS: bool = true;

    /// Linux with no display cannot open the window the GL context
    /// needs.
    fn ready() -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return Err(
                "pictures need a display, and there is none here (no DISPLAY or \
                 WAYLAND_DISPLAY): run it under `xvfb-run`"
                    .into(),
            );
        }
        Ok(())
    }

    fn offscreen(width: u32, height: u32) -> MacroquadRenderer {
        MacroquadRenderer::offscreen(width, height)
    }

    fn run_hidden(title: &str, frame: impl FnMut() -> bool + 'static) {
        crate::run_hidden(title, frame);
    }
}
