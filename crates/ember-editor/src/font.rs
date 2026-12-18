//! The editor's font: Noto Sans (Latin, Greek, arrows, symbols),
//! built into the binary.
//!
//! A proportional UI font, like desktop tools use; the earlier DejaVu
//! Sans Mono made the window read like a terminal. The file is a subset
//! of Noto Sans SC (Google / Adobe, SIL Open Font License 1.1) made with
//! `pyftsubset`: Basic Latin, Latin-1 and Extended-A/B, Greek, general
//! punctuation, arrows, geometric shapes (`▶ ■ ●`), `⌘ ⇧ ✓`
//! (`assets/NotoSans-EditorSubset.ttf`, ≈ 110 KB). The SC font's `…`
//! is a full-width, centred CJK ellipsis; the subset's `ellipsis` glyph
//! is rebuilt as three of its periods on the baseline (v0.4 D7.5), so
//! "Attach…" reads as in a Latin font, and an Option sign (`⌥`, U+2325,
//! for shortcuts such as ⌥↑) is drawn into it from straight strokes.
//! It becomes the
//! renderer's default font in `EditorApp::ready`, before the scene's own
//! `ready`, so a previewed node that installs its own default font still
//! wins.

use ember_servers::RenderingServer;

const FONT_BYTES: &[u8] = include_bytes!("../assets/NotoSans-EditorSubset.ttf");

/// Install the editor font as the default font. Returns `false` if it
/// does not parse (the built-in font stays).
pub fn install_default_font(gfx: &mut dyn RenderingServer) -> bool {
    match gfx.create_font(FONT_BYTES) {
        Ok(font) => {
            gfx.set_default_font(Some(font));
            true
        }
        Err(e) => {
            eprintln!("ember-editor: NotoSans-EditorSubset.ttf: {e}; using the built-in font");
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
