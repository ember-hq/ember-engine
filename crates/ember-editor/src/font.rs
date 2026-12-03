//! The editor's font: DejaVu Sans Mono, built into the binary.
//!
//! Macroquad's built-in font is ASCII only, so the status bar's `—`,
//! accents typed in the inspector or arrows in names drew as missing
//! glyphs. DejaVu covers Latin, Greek, Cyrillic, arrows, box drawing
//! and common symbols (not CJK). It becomes the renderer's default font
//! in `EditorApp::ready`, before the scene's own `ready`, so a previewed
//! node that installs its own default font still wins.

use ember_servers::RenderingServer;

const FONT_BYTES: &[u8] = include_bytes!("../assets/DejaVuSansMono.ttf");

/// Install DejaVu Sans Mono as the default font. Returns `false` if it
/// does not parse (the built-in font stays).
pub fn install_default_font(gfx: &mut dyn RenderingServer) -> bool {
    match gfx.create_font(FONT_BYTES) {
        Ok(font) => {
            gfx.set_default_font(Some(font));
            true
        }
        Err(e) => {
            eprintln!("ember-editor: DejaVuSansMono.ttf: {e}; using the built-in font");
            false
        }
    }
}
