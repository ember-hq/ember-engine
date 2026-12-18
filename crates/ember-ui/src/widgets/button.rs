//! `Button`: a clickable text label, with an optional icon before it or
//! in its place (v0.4 D7.2). Emits [`ButtonClicked`](crate::ButtonClicked)
//! through `UiRoot` (ADR-036).

use super::icon::{ICON_GAP, ICON_SIZE, IconImage};
use crate::{Alignment, ButtonClicked, Control, ControlBase, Measure, UiDrawContext};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::MouseButton;
use glam::Vec2;

/// Horizontal padding around the text in the default themes, in pixels
/// (`Theme::button_padding`).
pub const BUTTON_PADDING_H: f32 = 16.0;
/// Vertical padding around the text in the default themes, in pixels.
pub const BUTTON_PADDING_V: f32 = 8.0;
/// Room left and right of a badge hint's text, inside its pill.
pub const BADGE_PAD: f32 = 5.0;
/// Room between the text and the [hint](Button::hint).
pub const HINT_GAP: f32 = 24.0;
/// How far a rounded tab's chip sits inside the top and bottom of its
/// box (`Theme::tab_radius` above 0).
const TAB_INSET: f32 = 4.0;

/// How a button is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonStyle {
    /// A filled, bordered button.
    #[default]
    Normal,
    /// No fill or border until hovered or pressed: menu items, list rows,
    /// toolbar buttons. `selected` fills it with `Theme::selection_bg`.
    Flat,
    /// Filled with the accent colour (or its `tint`): the main action.
    Accent,
    /// A tab: flat, dim text; `selected` gives it the panel colour, bright
    /// text and an accent underline.
    Tab,
}

/// What the button looks like this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonState {
    #[default]
    Normal,
    Hover,
    Pressed,
    Disabled,
}

/// Click = left press and release both on the button. Enter / Space /
/// gamepad South click it while it has focus.
pub struct Button {
    name: String,
    base: ControlBase,
    pub text: String,
    /// `None` = `Theme::font_size`.
    pub size: Option<f32>,
    /// Where the text sits inside the padding. Default `Center`.
    pub align: Alignment,
    pub style: ButtonStyle,
    /// On: a list row or tool that is the current one.
    pub selected: bool,
    /// Secondary text drawn dim at the right edge (a menu item's
    /// shortcut, a row's class). Counts in the measured width.
    pub hint: String,
    /// The hint drawn as a pill of this colour (a count badge: unread
    /// errors on a tab), its text in black or white, whichever reads.
    /// `None`: dim text.
    pub hint_badge: Option<Color>,
    /// Extra room before the text (a tree row's depth).
    pub indent: f32,
    /// Room around the text. `None` = `Theme::button_padding`.
    pub padding: Option<Vec2>,
    /// The accent colour of an `Accent` button, instead of the theme's.
    pub tint: Option<Color>,
    /// The text's colour instead of the style's (a dimmed tree row);
    /// not on a disabled button. `None` = the style's.
    pub text_color: Option<Color>,
    disabled: bool,
    state: ButtonState,
    /// A picture before the text, or instead of it (v0.4 D7.2).
    pub icon: Option<ButtonIcon>,
    /// Which of the theme's fonts the text is in (the hint keeps the
    /// default font).
    pub font: crate::FontRole,
}

/// A button's icon: a cell of an icon sheet, drawn before the text or,
/// with `only`, in its place. An icon-only button keeps its `text`: what
/// tests and tools find it by, and a name for its tooltip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonIcon {
    pub image: IconImage,
    /// The side it is drawn at, in window units.
    pub size: f32,
    /// Its colour; `None` = the text's colour (greyed when disabled).
    pub tint: Option<Color>,
    /// Only the icon is drawn, not the text.
    pub only: bool,
}

impl ButtonIcon {
    pub fn new(image: IconImage) -> Self {
        Self {
            image,
            size: ICON_SIZE,
            tint: None,
            only: false,
        }
    }
}

impl Button {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            name: "Button".into(),
            base: ControlBase::new(),
            text: text.into(),
            size: None,
            align: Alignment::Center,
            style: ButtonStyle::Normal,
            selected: false,
            hint: String::new(),
            hint_badge: None,
            indent: 0.0,
            padding: None,
            tint: None,
            text_color: None,
            disabled: false,
            state: ButtonState::Normal,
            icon: None,
            font: crate::FontRole::Body,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// Draw the text in the theme's font for `role`.
    pub fn with_font(mut self, role: crate::FontRole) -> Self {
        self.font = role;
        self
    }

    pub fn with_align(mut self, align: Alignment) -> Self {
        self.align = align;
        self
    }

    pub fn with_style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// A [`ButtonStyle::Flat`] button, text on the left: a menu item or a
    /// list row.
    pub fn flat(self) -> Self {
        self.with_style(ButtonStyle::Flat)
            .with_align(Alignment::Left)
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn with_indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    pub fn with_padding(mut self, padding: Vec2) -> Self {
        self.padding = Some(padding);
        self
    }

    pub fn with_tint(mut self, tint: Color) -> Self {
        self.tint = Some(tint);
        self
    }

    /// Draw the text (and an untinted icon) in `color`, whatever the
    /// style says, unless disabled.
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn set_selected(&mut self, selected: bool) {
        self.selected = selected;
    }

    pub fn set_hint(&mut self, hint: impl Into<String>) {
        self.hint = hint.into();
    }

    pub fn disabled(mut self) -> Self {
        self.set_disabled(true);
        self
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// A disabled button ignores input and cannot take focus.
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.state = if disabled {
            ButtonState::Disabled
        } else if self.base.hovered {
            ButtonState::Hover
        } else {
            ButtonState::Normal
        };
    }

    pub fn state(&self) -> ButtonState {
        self.state
    }

    fn click(&mut self) {
        self.base.emit(|id| ButtonClicked { button: id });
    }
}

impl Default for Button {
    fn default() -> Self {
        Self::new("")
    }
}

/// The icon (v0.4 D7.2).
impl Button {
    /// Show `image` before the text, at [`ICON_SIZE`].
    pub fn with_icon(mut self, image: IconImage) -> Self {
        self.icon = Some(ButtonIcon::new(image));
        self
    }

    /// Draw only the icon (set one first); the text stays the button's
    /// name.
    pub fn icon_only(mut self) -> Self {
        if let Some(icon) = &mut self.icon {
            icon.only = true;
        }
        self
    }

    pub fn with_icon_size(mut self, size: f32) -> Self {
        if let Some(icon) = &mut self.icon {
            icon.size = size;
        }
        self
    }

    pub fn with_icon_tint(mut self, tint: Color) -> Self {
        if let Some(icon) = &mut self.icon {
            icon.tint = Some(tint);
        }
        self
    }

    pub fn set_icon(&mut self, icon: Option<ButtonIcon>) {
        self.icon = icon;
    }

    /// The text drawn: none for an icon-only button.
    fn shown_text(&self) -> &str {
        match self.icon {
            Some(ButtonIcon { only: true, .. }) => "",
            _ => &self.text,
        }
    }

    /// The icon and the text drawn after it, as one block (`size` the
    /// text's): width, and height.
    fn icon_block(&self, icon: &ButtonIcon, text: Vec2) -> Vec2 {
        let text_w = if text.x > 0.0 { ICON_GAP + text.x } else { 0.0 };
        Vec2::new(icon.size + text_w, icon.size.max(text.y))
    }

    /// Draw the icon and the text after it, placed by `align` in `inner`.
    fn draw_icon_and_text(
        &self,
        ui: &mut UiDrawContext,
        icon: &ButtonIcon,
        inner: Rect,
        size: f32,
        text_color: Color,
    ) {
        let text = self.shown_text();
        let font = ui.theme().font(self.font);
        let metrics = (!text.is_empty()).then(|| ui.render().measure_line(font, text, size));
        let text_size = metrics.map_or(Vec2::ZERO, |m| Vec2::new(m.width, m.height));
        let block = self.icon_block(icon, text_size);
        // Too narrow for its padding (a small icon-only button): place it
        // in the whole width instead.
        let inner = if inner.w < block.x {
            let r = self.rect();
            let w = (r.w - self.indent).max(0.0);
            Rect::new(r.x + self.indent, inner.y, w, inner.h)
        } else {
            inner
        };
        let top_left = self.align.place(inner, block);
        let mid_y = top_left.y + block.y / 2.0;
        let centre = Vec2::new(top_left.x + icon.size / 2.0, mid_y);
        let tint = icon.tint.unwrap_or(text_color);
        icon.image.draw(ui, centre, icon.size, tint);
        if let Some(m) = metrics {
            let x = top_left.x + icon.size + ICON_GAP;
            let baseline = Vec2::new(x, mid_y - m.height / 2.0 + m.offset_y);
            ui.draw_text_in(font, text, baseline, size, text_color);
        }
    }
}

crate::widgets::ui_object!(
    Button,
    "Button",
    [
        "text", "size", "align", "style", "disabled", "selected", "hint", "tint"
    ]
);

const STYLES: &[(&str, ButtonStyle)] = &[
    ("normal", ButtonStyle::Normal),
    ("flat", ButtonStyle::Flat),
    ("accent", ButtonStyle::Accent),
    ("tab", ButtonStyle::Tab),
];

impl Button {
    fn own_property(&self, key: &str) -> Option<ember_core::Variant> {
        use crate::props::*;
        use ember_core::Variant;
        Some(match key {
            "text" => Variant::String(self.text.clone()),
            "size" => opt_float(self.size),
            "align" => named(self.align, ALIGNMENTS),
            "style" => named(self.style, STYLES),
            "disabled" => Variant::Bool(self.disabled),
            "selected" => Variant::Bool(self.selected),
            "hint" => Variant::String(self.hint.clone()),
            "tint" => opt_color(self.tint),
            _ => return None,
        })
    }
    fn set_own_property(&mut self, key: &str, v: &ember_core::Variant) -> bool {
        use crate::props::*;
        match key {
            "text" => put_string(&mut self.text, v),
            "size" => put_opt_float(&mut self.size, v),
            "align" => put_named(&mut self.align, v, ALIGNMENTS),
            "style" => put_named(&mut self.style, v, STYLES),
            "disabled" => {
                let mut d = self.disabled;
                put_bool(&mut d, v) && {
                    self.set_disabled(d);
                    true
                }
            }
            "selected" => put_bool(&mut self.selected, v),
            "hint" => put_string(&mut self.hint, v),
            "tint" => put_opt_color(&mut self.tint, v),
            _ => false,
        }
    }
    fn own_hint(&self, key: &str) -> ember_scene::PropertyHint {
        match key {
            "align" => ember_scene::PropertyHint::Enum(crate::props::ALIGN_NAMES),
            "style" => ember_scene::PropertyHint::Enum(&["normal", "flat", "accent", "tab"]),
            _ => ember_scene::PropertyHint::None,
        }
    }
}

impl Control for Button {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        let theme = m.theme();
        let size = self.size.unwrap_or(theme.font_size);
        let pad = self.padding.unwrap_or(theme.button_padding);
        let mut text = m.text_in(&self.text, size, theme.font(self.font));
        if let Some(icon) = &self.icon {
            let shown = self.shown_text();
            let words = if shown.is_empty() { Vec2::ZERO } else { text };
            text = self.icon_block(icon, words);
        }
        if !self.hint.is_empty() {
            let hint = m.text(&self.hint, theme.font_size_small.min(size));
            let pill = if self.hint_badge.is_some() {
                2.0 * BADGE_PAD
            } else {
                0.0
            };
            text.x += HINT_GAP + hint.x + pill;
        }
        let padded = Vec2::new(text.x + self.indent + pad.x * 2.0, text.y + pad.y * 2.0);
        padded.max(self.min_size())
    }

    fn focusable(&self) -> bool {
        !self.disabled
    }

    fn on_mouse_enter(&mut self) {
        if !self.disabled {
            self.state = if self.base.pressed {
                ButtonState::Pressed
            } else {
                ButtonState::Hover
            };
        }
    }

    fn on_mouse_leave(&mut self) {
        if !self.disabled {
            self.state = ButtonState::Normal;
        }
    }

    fn on_mouse_down(&mut self, button: MouseButton, _pos: Vec2) {
        if !self.disabled && button == MouseButton::Left {
            self.state = ButtonState::Pressed;
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if self.disabled || button != MouseButton::Left {
            return;
        }
        let inside = self.rect().contains(pos);
        // Only a press that started here counts (`pressed` is cleared by
        // the root right after this call).
        if inside && self.base.pressed {
            self.click();
        }
        self.state = if inside {
            ButtonState::Hover
        } else {
            ButtonState::Normal
        };
    }

    fn on_activate(&mut self) {
        if !self.disabled {
            self.click();
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let rect = self.rect();
        let theme = ui.theme().clone();
        let focused = ui.is_focused() && ui.theme().button_focus_ring;
        let state = self.state;
        let disabled = state == ButtonState::Disabled;
        let mut text_color = theme.button_text(state);
        // Fill and border for the style.
        let (bg, border) = match self.style {
            ButtonStyle::Normal => (Some(theme.button_bg(state)), Some(theme.panel_border)),
            ButtonStyle::Flat => {
                let bg = match state {
                    ButtonState::Hover => Some(theme.button_bg_hover),
                    ButtonState::Pressed => Some(theme.button_bg_pressed),
                    _ if self.selected => Some(theme.selection_bg),
                    _ => None,
                };
                let bg = if self.selected && !disabled {
                    text_color = theme.selection_text;
                    Some(theme.selection_bg)
                } else {
                    bg
                };
                (bg, None)
            }
            ButtonStyle::Accent => {
                let base = self.tint.unwrap_or(theme.accent);
                let bg = match state {
                    ButtonState::Disabled => theme.button_bg_disabled,
                    ButtonState::Hover => lighten(base, theme.accent_hover, self.tint.is_some()),
                    ButtonState::Pressed => darken(base),
                    ButtonState::Normal => base,
                };
                if !disabled {
                    text_color = theme.accent_text_on(bg);
                }
                (Some(bg), None)
            }
            ButtonStyle::Tab => {
                let bg = if self.selected {
                    Some(theme.tab_selected_bg)
                } else if state == ButtonState::Hover {
                    Some(theme.button_bg_hover)
                } else {
                    None
                };
                if !disabled {
                    text_color = if self.selected {
                        theme.tab_selected_text
                    } else {
                        theme.text_dim
                    };
                }
                (bg, None)
            }
        };
        if !disabled && let Some(c) = self.text_color {
            text_color = c;
        }
        // A rounded tab is a chip a little inside its strip.
        let (shape, radius) = match self.style {
            ButtonStyle::Tab if theme.tab_radius > 0.0 => {
                let inset = (rect.h / 4.0).min(TAB_INSET);
                let chip = Rect::new(rect.x, rect.y + inset, rect.w, rect.h - 2.0 * inset);
                (chip, theme.tab_radius)
            }
            ButtonStyle::Tab => (rect, 0.0),
            _ => (rect, theme.corner_radius),
        };
        if let Some(bg) = bg {
            ui.draw_background_rounded(shape, radius, bg);
        }
        if self.style == ButtonStyle::Tab && self.selected && radius <= 0.0 {
            let line = Rect::new(rect.x, rect.y + rect.h - 2.0, rect.w, 2.0);
            ui.draw_background(line, theme.accent);
        }
        if focused {
            ui.draw_border_rounded(shape, radius, 2.0, theme.focus_border);
        } else if let Some(border) = border {
            ui.draw_border_rounded(shape, radius, 1.0, border);
        }
        let size = self.size.unwrap_or(theme.font_size);
        let pad = self.padding.unwrap_or(theme.button_padding);
        let mut inner = Rect::new(
            rect.x + pad.x + self.indent,
            rect.y,
            (rect.w - 2.0 * pad.x - self.indent).max(0.0),
            rect.h,
        );
        if !self.hint.is_empty() {
            let hint_size = theme.font_size_small.min(size);
            let m = ui.render().measure_line(None, &self.hint, hint_size);
            let pill = if self.hint_badge.is_some() {
                BADGE_PAD
            } else {
                0.0
            };
            let x = inner.x + inner.w - m.width - pill;
            let y = rect.y + (rect.h - m.height) / 2.0 + m.offset_y;
            let mut color = if disabled {
                theme.button_text_disabled
            } else {
                theme.text_dim
            };
            if let Some(fill) = self.hint_badge {
                let h = m.height + 4.0;
                let badge = Rect::new(
                    x - BADGE_PAD,
                    rect.y + (rect.h - h) / 2.0,
                    m.width + 2.0 * BADGE_PAD,
                    h,
                );
                ui.draw_background_rounded(badge, h / 2.0, fill);
                let (black, white) = (Color::BLACK, Color::WHITE);
                color = if crate::contrast(fill, black) >= crate::contrast(fill, white) {
                    black
                } else {
                    white
                };
            }
            ui.draw_text(&self.hint, Vec2::new(x, y), hint_size, color);
            inner.w = (inner.w - m.width - 2.0 * pill - HINT_GAP).max(0.0);
        }
        if let Some(icon) = &self.icon {
            self.draw_icon_and_text(ui, icon, inner, size, text_color);
            return;
        }
        if self.text.is_empty() {
            return;
        }
        let font = ui.theme().font(self.font);
        let metrics = ui.render().measure_line(font, &self.text, size);
        let top_left = self
            .align
            .place(inner, Vec2::new(metrics.width, metrics.height));
        // `draw_text` takes the baseline.
        let baseline = Vec2::new(top_left.x, top_left.y + metrics.offset_y);
        ui.draw_text_in(font, &self.text, baseline, size, text_color);
    }
}

/// The hover colour of an accent: the theme's, or the tint lightened.
fn lighten(base: Color, theme_hover: Color, tinted: bool) -> Color {
    if !tinted {
        return theme_hover;
    }
    let up = |v: f32| (v + (1.0 - v) * 0.15).min(1.0);
    Color::new(up(base.r), up(base.g), up(base.b), base.a)
}

fn darken(c: Color) -> Color {
    Color::new(c.r * 0.82, c.g * 0.82, c.b * 0.82, c.a)
}

crate::control_node!(Button);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_sets_the_state_and_blocks_focus() {
        let mut b = Button::new("Quit");
        assert!(b.focusable());
        b.set_disabled(true);
        assert_eq!(b.state(), ButtonState::Disabled);
        assert!(!b.focusable());
        b.on_mouse_enter();
        assert_eq!(b.state(), ButtonState::Disabled);
        b.set_disabled(false);
        assert_eq!(b.state(), ButtonState::Normal);
    }

    #[test]
    fn activation_queues_one_click() {
        let mut b = Button::new("Play");
        b.on_activate();
        assert_eq!(b.base().queued_signals(), 1);
        b.disabled = true;
        b.on_activate();
        assert_eq!(b.base().queued_signals(), 1);
    }

    #[test]
    fn release_without_press_does_not_click() {
        let mut b = Button::new("Play");
        b.base_mut().rect = ember_core::math::Rect::new(0.0, 0.0, 100.0, 40.0);
        b.on_mouse_up(MouseButton::Left, Vec2::new(10.0, 10.0));
        assert_eq!(b.base().queued_signals(), 0);
        b.base_mut().pressed = true;
        b.on_mouse_up(MouseButton::Left, Vec2::new(10.0, 10.0));
        assert_eq!(b.base().queued_signals(), 1);
        assert_eq!(b.state(), ButtonState::Hover);
    }
}
