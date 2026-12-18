//! The editor's look: a compact dark theme, the chrome colours, and a
//! few widget helpers shared by the panels.
//!
//! Sizes follow desktop tools: 13 px body text, 11 px captions, 28 px
//! rows, spacing on an 8 px rhythm. Colours are neutral greys (no blue
//! cast) with one ember orange accent for selection, focus and the main
//! action, green for Play and red for Stop. Fields and buttons have 6 px
//! corners, dock tabs 7, tooltips 8, popups and dialogs 10 with a soft
//! shadow (v0.4 D7).
//!
//! Every text colour stays at 4.5:1 or more on every surface it is drawn
//! on (tested below). A few values moved from the approved proposal for
//! it: muted text is `#999EA7` (was `#8D929B`, 3.9:1 on a hovered row),
//! error text `#F86256` (was `#F05A4E`, 4.2:1 in a dialog), Stop's label
//! is white (`Theme::accent_text_alt`), and text that says "it worked"
//! is the Y axis's green, not Play's.

use super::add;
use ember_core::Color;
use ember_scene::{NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

const fn with_alpha(c: Color, a: f32) -> Color {
    Color::new(c.r, c.g, c.b, a)
}

// --- Surfaces, darkest to lightest ---

/// Behind the scene in the preview and the other views.
pub const VIEWPORT_BG: Color = rgb(0x0F, 0x10, 0x12);
/// The window, behind everything.
pub const WINDOW_BG: Color = rgb(0x12, 0x13, 0x15);
/// The tab strips and the view header.
pub const CHROME_BG: Color = rgb(0x14, 0x15, 0x18);
/// The docks (outline, inspector) and other panels.
pub const DOCK_BG: Color = rgb(0x17, 0x18, 0x1B);
/// The menu bar and the toolbar under it.
pub const MENU_BG: Color = rgb(0x17, 0x18, 0x1B);
pub const STATUS_BG: Color = rgb(0x17, 0x18, 0x1B);
/// A text field.
pub const FIELD_BG: Color = rgb(0x1A, 0x1B, 0x1F);
pub const FIELD_BORDER: Color = rgb(0x2B, 0x2D, 0x33);
/// Lines between areas.
pub const SEPARATOR: Color = rgb(0x26, 0x28, 0x2D);
/// Dropdowns, menus, dialogs and tooltips: raised over the rest.
pub const POPUP_BG: Color = rgb(0x2A, 0x2C, 0x31);
pub const POPUP_BORDER: Color = rgb(0x3A, 0x3D, 0x44);
pub const BUTTON_BG: Color = rgb(0x2A, 0x2C, 0x32);
pub const BUTTON_HOVER: Color = rgb(0x33, 0x35, 0x3B);
pub const BUTTON_PRESSED: Color = rgb(0x23, 0x24, 0x28);
/// Behind a modal dialog.
pub const OVERLAY: Color = Color::new(0.0, 0.0, 0.0, 0.55);
/// Under popups and tooltips.
pub const SHADOW: Color = Color::new(0.0, 0.0, 0.0, 0.45);

// --- Text ---

/// Titles, the strongest text.
pub const TEXT_STRONG: Color = rgb(0xF1, 0xF2, 0xF4);
/// Body text (`Theme::text`).
pub const TEXT: Color = rgb(0xD5, 0xD8, 0xDE);
pub const TEXT_SECONDARY: Color = rgb(0xA9, 0xAD, 0xB6);
/// Captions and hints (`Theme::text_dim`).
pub const TEXT_MUTED: Color = rgb(0x99, 0x9E, 0xA7);
pub const TEXT_DISABLED: Color = rgb(0x55, 0x58, 0x5F);

// --- The accent: ember orange ---

pub const ACCENT: Color = rgb(0xF2, 0x8C, 0x38);
pub const ACCENT_HOVER: Color = rgb(0xF5, 0xA1, 0x5A);
/// Text on an accent fill.
pub const ACCENT_TEXT: Color = rgb(0x1A, 0x12, 0x08);
/// The accent used as text or an icon on a dark surface.
pub const ACCENT_FG: Color = rgb(0xF5, 0xA1, 0x5A);
/// The brand mark in the menu bar.
pub const BRAND: Color = ACCENT;
/// A selected row and its text.
pub const SELECTION_BG: Color = rgb(0x3A, 0x2A, 0x1C);
pub const SELECTION_TEXT: Color = rgb(0xFF, 0xE2, 0xC4);
/// The current tab of a dock and its text.
pub const TAB_ACTIVE_BG: Color = rgb(0x2A, 0x25, 0x20);
pub const TAB_ACTIVE_TEXT: Color = rgb(0xFF, 0xD3, 0xA8);
pub const FOCUS: Color = ACCENT;
/// Around a value changed while the game plays.
pub const CHANGED_BORDER: Color = rgb(0x6B, 0x4A, 0x2A);
/// The running node picked in the game view.
pub const PICKED: Color = rgb(0xF2, 0xC1, 0x4E);

// --- States ---

pub const PLAY_GREEN: Color = rgb(0x2E, 0x9E, 0x5B);
pub const STOP_RED: Color = rgb(0xC2, 0x44, 0x3C);
/// The status bar while playing.
pub const STATUS_PLAY_BG: Color = rgb(0x1D, 0x5A, 0x38);
pub const WARNING: Color = rgb(0xE8, 0xB0, 0x4E);
/// Errors (a script's compile error), as text.
pub const ERROR: Color = rgb(0xF8, 0x62, 0x56);
/// "It worked" as text (a free project name).
pub const SUCCESS: Color = rgb(0x5B, 0xC0, 0x7A);

// --- Node kinds and axes ---

/// Nodes that draw (sprites, shapes, text).
pub const KIND_VISUAL: Color = rgb(0xE9, 0xA6, 0x6B);
/// Bodies, areas and collision shapes.
pub const KIND_PHYSICS: Color = rgb(0x6C, 0xC4, 0xA8);
/// Tweens, paths, animation.
pub const KIND_MOTION: Color = rgb(0xB9, 0xA3, 0xE8);
/// Plain nodes.
pub const KIND_BASE: Color = rgb(0xA8, 0xAD, 0xB8);
pub const AXIS_X: Color = rgb(0xF0, 0x5A, 0x4E);
pub const AXIS_Y: Color = rgb(0x5B, 0xC0, 0x7A);

// --- Sizes ---

/// Row height of lists, menus and toolbar buttons.
pub const ROW_H: f32 = 28.0;
/// Corners of fields and buttons, dock tabs, tooltips, and floating
/// panels (popups, menus, dialogs).
pub const FIELD_RADIUS: f32 = 6.0;
pub const TAB_RADIUS: f32 = 7.0;
pub const TOOLTIP_RADIUS: f32 = 8.0;
pub const POPUP_RADIUS: f32 = 10.0;

/// The accent at `alpha`: a highlight over a picture or a terminal.
pub const fn accent_alpha(alpha: f32) -> Color {
    with_alpha(ACCENT, alpha)
}

/// The editor theme: `Theme::dark` made compact, neutral and rounded.
pub fn theme() -> Theme {
    let mut t = Theme::dark();
    t.font_size = 13.0;
    t.font_size_large = 15.0;
    t.font_size_small = 11.0;
    t.button_padding = Vec2::new(10.0, 5.0);
    t.text = TEXT;
    t.text_dim = TEXT_MUTED;
    t.panel_bg = DOCK_BG;
    t.panel_border = POPUP_BORDER;
    t.button_bg_normal = BUTTON_BG;
    t.button_bg_hover = BUTTON_HOVER;
    t.button_bg_pressed = BUTTON_PRESSED;
    t.button_bg_disabled = BUTTON_PRESSED;
    t.button_text_normal = TEXT;
    t.button_text_disabled = TEXT_DISABLED;
    t.focus_border = FOCUS;
    t.scrollbar = rgb(0x4A, 0x4D, 0x55);
    t.accent = ACCENT;
    t.accent_hover = ACCENT_HOVER;
    t.accent_text = ACCENT_TEXT;
    t.accent_text_alt = Color::WHITE;
    t.selection_bg = SELECTION_BG;
    t.selection_text = SELECTION_TEXT;
    t.tab_selected_bg = TAB_ACTIVE_BG;
    t.tab_selected_text = TAB_ACTIVE_TEXT;
    t.field_bg = FIELD_BG;
    t.field_border = FIELD_BORDER;
    t.shadow = SHADOW;
    t.corner_radius = FIELD_RADIUS;
    t.tab_radius = TAB_RADIUS;
    t.tooltip_radius = TOOLTIP_RADIUS;
    t.popup_radius = POPUP_RADIUS;
    t.button_focus_ring = false;
    t
}

/// A floating panel on the popup surface: a dropdown, a menu, a dialog,
/// a sheet. Rounded, over a soft shadow.
pub fn popup() -> Panel {
    Panel::new()
        .with_background(POPUP_BG)
        .with_border(1.0, Some(POPUP_BORDER))
        .floating()
}

/// A 1 px line in a box (vertical in an `HBox`, horizontal in a `VBox`).
pub fn separator(tree: &mut NodeTree, parent: NodeId, vertical: bool) -> NodeId {
    let size = if vertical {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(0.0, 1.0)
    };
    add(
        tree,
        parent,
        Panel::new().with_background(SEPARATOR).with_min_size(size),
    )
}

/// An empty, growing gap in a box: what follows it goes to the far end.
pub fn spacer(tree: &mut NodeTree, parent: NodeId) -> NodeId {
    add(tree, parent, Panel::transparent().expanding())
}

/// A small, dim caption ("PROPERTIES").
pub fn caption(text: &str) -> Label {
    let t = theme();
    Label::new(text.to_uppercase())
        .with_size(t.font_size_small)
        .with_color(t.text_dim)
}

/// The shortcut text for `key` with the platform's command key
/// ("⌘S" on macOS, "Ctrl+S" elsewhere).
pub fn command_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// [`command_key`] with Shift.
pub fn shift_command_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⇧⌘{key}")
    } else {
        format!("Ctrl+Shift+{key}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn luminance(c: Color) -> f32 {
        let f = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    fn check(texts: &[(&str, Color)], surfaces: &[(&str, Color)]) {
        let mut low = Vec::new();
        for (tn, t) in texts {
            for (sn, s) in surfaces {
                let c = contrast(*t, *s);
                if c < 4.5 {
                    low.push(format!("{tn} on {sn}: {c:.2}"));
                }
            }
        }
        assert!(low.is_empty(), "under 4.5:1: {low:?}");
    }

    /// Where the editor draws text: every surface a label, a field or a
    /// row can sit on.
    const SURFACES: &[(&str, Color)] = &[
        ("viewport", VIEWPORT_BG),
        ("window", WINDOW_BG),
        ("chrome", CHROME_BG),
        ("dock", DOCK_BG),
        ("field", FIELD_BG),
        ("popup", POPUP_BG),
        ("button", BUTTON_BG),
        ("hovered row", BUTTON_HOVER),
        ("pressed", BUTTON_PRESSED),
        ("selected row", SELECTION_BG),
        ("current tab", TAB_ACTIVE_BG),
    ];

    #[test]
    fn every_text_colour_reads_on_every_surface() {
        check(
            &[
                ("strong", TEXT_STRONG),
                ("body", TEXT),
                ("secondary", TEXT_SECONDARY),
                ("muted", TEXT_MUTED),
                ("accent text", ACCENT_FG),
                ("selected text", SELECTION_TEXT),
                ("tab text", TAB_ACTIVE_TEXT),
                ("warning", WARNING),
                ("picked", PICKED),
            ],
            SURFACES,
        );
    }

    #[test]
    fn errors_and_successes_read_where_they_are_shown() {
        // Labels in docks, strips and dialogs, not on hovered rows.
        check(
            &[("error", ERROR), ("success", SUCCESS)],
            &[
                ("viewport", VIEWPORT_BG),
                ("window", WINDOW_BG),
                ("chrome", CHROME_BG),
                ("dock", DOCK_BG),
                ("field", FIELD_BG),
                ("popup", POPUP_BG),
                ("button", BUTTON_BG),
            ],
        );
    }

    #[test]
    fn the_playing_status_bar_and_the_buttons_read() {
        check(
            &[("strong", TEXT_STRONG), ("body", TEXT)],
            &[("playing bar", STATUS_PLAY_BG)],
        );
        let t = theme();
        check(&[("on accent", ACCENT_TEXT)], &[("accent", ACCENT)]);
        check(&[("on accent", ACCENT_TEXT)], &[("hover", ACCENT_HOVER)]);
        // Play and Stop are tinted accent buttons: each gets the label
        // that reads best.
        for tint in [PLAY_GREEN, STOP_RED] {
            check(&[("label", t.accent_text_on(tint))], &[("tint", tint)]);
        }
    }

    #[test]
    fn the_theme_is_rounded_and_orange() {
        let t = theme();
        assert_eq!(t.corner_radius, 6.0);
        assert_eq!(t.tab_radius, 7.0);
        assert_eq!(t.tooltip_radius, 8.0);
        assert_eq!(t.popup_radius, 10.0);
        assert_eq!(t.accent, ACCENT);
        assert_eq!(t.focus_border, ACCENT);
        assert_eq!(popup().radius(&t), 10.0);
    }
}
