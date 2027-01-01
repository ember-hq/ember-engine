//! The editor's fonts, built into the binary (v0.6.4): **Inter** for its
//! words and **JetBrains Mono** for values and code.
//!
//! Three files, cut down with `fonttools` from Inter 4.1 (Regular and
//! SemiBold) and JetBrains Mono NL 2.304 (Regular, the one with no
//! ligatures), about 40 KB each: Latin, Greek, Cyrillic, punctuation,
//! arrows, shapes (`▶ ■ ●`) and the keys' signs (`⌘ ⇧ ⌥ ✓`). Text is drawn
//! with one font and no fallback, so the few signs these lack (`◐ ▣ ⇦`)
//! are copied into the files from Noto Sans SC and Noto Sans Mono, the
//! editor's fonts before. All are under the SIL Open Font License 1.1
//! (`assets/OFL.txt`).
//!
//! Inter Regular becomes the renderer's default font in
//! `EditorApp::ready`, before the scene's own `ready`, so a previewed node
//! that installs its own default font still wins. Panels name the other two
//! through `ember_ui::FontRole` (`Strong`, `Mono`), resolved by the theme
//! ([`ui_fonts`]).

use ember_servers::{FontId, RenderingServer};
use std::sync::RwLock;

const FONT_BYTES: &[u8] = include_bytes!("../assets/Inter-EditorSubset.ttf");

/// Install the editor font as the default font. Returns `false` if it
/// does not parse (the built-in font stays).
pub fn install_default_font(gfx: &mut dyn RenderingServer) -> bool {
    match gfx.create_font(FONT_BYTES) {
        Ok(font) => {
            gfx.set_default_font(Some(font));
            true
        }
        Err(e) => {
            eprintln!("ember-editor: Inter-EditorSubset.ttf: {e}; using the built-in font");
            false
        }
    }
}

/// DejaVu Sans Mono for the shell panel (D1), a subset made with
/// `pyftsubset`: Latin, Greek, Cyrillic, punctuation, arrows, maths,
/// box drawing, blocks and shapes (`assets/DejaVuSansMono-ShellSubset.ttf`,
/// ≈ 190 KB; licence in `assets/DejaVu-LICENSE.txt`).
const MONO_BYTES: &[u8] = include_bytes!("../assets/DejaVuSansMono-ShellSubset.ttf");

/// Load the shell's monospace font; `None` (and a note) if it does not
/// parse.
pub fn create_mono_font(gfx: &mut dyn RenderingServer) -> Option<ember_servers::FontId> {
    gfx.create_font(MONO_BYTES)
        .map_err(|e| eprintln!("ember-editor: DejaVuSansMono-ShellSubset.ttf: {e}"))
        .ok()
}

const STRONG_BYTES: &[u8] = include_bytes!("../assets/Inter-SemiBold-EditorSubset.ttf");
const MONO_UI_BYTES: &[u8] = include_bytes!("../assets/JetBrainsMono-EditorSubset.ttf");

/// The SemiBold and Mono faces, once made (one renderer per editor run).
static UI_FONTS: RwLock<(Option<FontId>, Option<FontId>)> = RwLock::new((None, None));

/// Make the SemiBold and Mono faces, the first time only; the theme
/// draws `FontRole::Strong` and `FontRole::Mono` text in them from then
/// on ([`ui_fonts`]). A face that does not parse stays the default font.
pub fn install_ui_fonts(gfx: &mut dyn RenderingServer) -> (Option<FontId>, Option<FontId>) {
    let mut fonts = UI_FONTS.write().unwrap_or_else(|e| e.into_inner());
    if fonts.0.is_none() {
        fonts.0 = gfx
            .create_font(STRONG_BYTES)
            .map_err(|e| eprintln!("ember-editor: Inter-SemiBold-EditorSubset.ttf: {e}"))
            .ok();
    }
    if fonts.1.is_none() {
        fonts.1 = gfx
            .create_font(MONO_UI_BYTES)
            .map_err(|e| eprintln!("ember-editor: JetBrainsMono-EditorSubset.ttf: {e}"))
            .ok();
    }
    *fonts
}

/// The SemiBold and Mono faces, `None` before [`install_ui_fonts`].
pub fn ui_fonts() -> (Option<FontId>, Option<FontId>) {
    *UI_FONTS.read().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod ui_font_tests {
    use super::*;

    #[test]
    fn the_faces_parse_and_hold_the_editors_signs() {
        for (name, bytes) in [
            ("regular", FONT_BYTES),
            ("semibold", STRONG_BYTES),
            ("mono", MONO_UI_BYTES),
        ] {
            let face = ttf_parser::Face::parse(bytes, 0).unwrap_or_else(|e| panic!("{name}: {e}"));
            let signs: &[char] = if name == "mono" {
                &['0', '9', '.', '−', '×', '·', 'm', 's']
            } else {
                &['…', '−', '▾', '●', '◐', '⇧', '⌘', '⌥', 'É', 'ł', 'Ж']
            };
            for &c in signs {
                assert!(face.glyph_index(c).is_some(), "{name} lacks {c:?}");
            }
        }
    }
}
