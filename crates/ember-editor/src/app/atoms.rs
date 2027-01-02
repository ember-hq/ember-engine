//! The editor's atoms (v0.6.4): the small controls `ember-ui` has no
//! equal for, so panels stop drawing their own.
//!
//! ```text
//!  Slider   ━━━━━━●────    Checkbox  [✓]     Chip  (● Live)
//!  FileTab  ▣ forge.luau ● ×                 LevelMeter  ▮▮▮▮▯▯
//! ```
//!
//! Each has two layers: a `paint_…` function that draws it in a rect,
//! for a control that lays out many of them itself (the Sound tab's
//! strips, the Timeline's lanes), and a control on top of it. Colours
//! come from [`style::palette`] and [`Tone`] alone, read as it draws, so
//! a live theme change reaches them by itself.

use super::atlas::editor_control;
use super::style::{self, CONTROL_H, Tone, space};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Key, MouseButton};
use ember_scene::NodeId;
use ember_ui::prelude::*;
use glam::Vec2;

/// A slider's track is this thick, and its handle this wide.
const TRACK_H: f32 = 4.0;
const HANDLE: f32 = 12.0;
/// The height a slider asks for.
pub const SLIDER_H: f32 = 16.0;
/// A chip's height, and the room at its ends.
pub const CHIP_H: f32 = 20.0;
pub(super) const CHIP_PAD: f32 = 7.0;
const CHIP_GAP: f32 = 5.0;
/// A chip's or a tab's dot.
const DOT: f32 = 6.0;
/// A checkbox's side.
pub const CHECKBOX: f32 = 16.0;
/// A switch's track in the editor.
pub const SWITCH: Vec2 = Vec2::new(30.0, 18.0);
/// A meter's thickness, and the level it turns amber at.
pub const METER_W: f32 = 5.0;
pub const LOUD: f32 = 0.7;
/// Inside a file tab: its ends, between its parts, its icon and its ×.
const TAB_PAD: f32 = 9.0;
const TAB_GAP: f32 = 6.0;
const TAB_ICON: f32 = 14.0;
const TAB_CLOSE: f32 = 12.0;

/// `text` on one line, its middle at `mid_y`.
fn text_at(ui: &mut UiDrawContext, font: FontRole, text: &str, x: f32, mid_y: f32, c: Color) {
    let size = ui.theme().font_size;
    text_sized(ui, font, text, Vec2::new(x, mid_y), size, c);
}

pub(super) fn text_sized(
    ui: &mut UiDrawContext,
    font: FontRole,
    text: &str,
    at: Vec2,
    size: f32,
    c: Color,
) {
    let font = ui.theme().font(font);
    let m = ui.render().measure_line(font, text, size);
    let y = at.y - m.height / 2.0 + m.offset_y;
    ui.draw_text_in(font, text, Vec2::new(at.x, y), size, c);
}

pub(super) fn dot(ui: &mut UiDrawContext, x: f32, mid_y: f32, c: Color) {
    let r = Rect::new(x, mid_y - DOT / 2.0, DOT, DOT);
    ui.draw_background_rounded(r, DOT / 2.0, c);
}

/// An × `size` wide centred on `centre`.
pub(super) fn cross(ui: &mut UiDrawContext, centre: Vec2, size: f32, c: Color) {
    let h = size / 2.0;
    for s in [1.0, -1.0] {
        let d = Vec2::new(h, h * s);
        ui.draw_stroke(&[centre - d, centre + d], 1.5, c);
    }
}

// --- Slider ---

/// The run a slider's handle has in `rect`: from its left end, this far.
fn slider_run(rect: Rect) -> (f32, f32) {
    (rect.x + HANDLE / 2.0, (rect.w - HANDLE).max(1.0))
}

/// How far along a slider in `rect` the point `x` is, 0 to 1.
pub fn slider_along(rect: Rect, x: f32) -> f32 {
    let (start, run) = slider_run(rect);
    ((x - start) / run).clamp(0.0, 1.0)
}

/// The point of a slider in `rect` that is `along` (0 to 1) it.
pub fn slider_x(rect: Rect, along: f32) -> f32 {
    let (start, run) = slider_run(rect);
    start + run * along.clamp(0.0, 1.0)
}

/// A slider in `rect`, its handle `along` (0 to 1), the track before it
/// in the accent, or grey when `off`.
pub fn paint_slider(ui: &mut UiDrawContext, rect: Rect, along: f32, off: bool) {
    let p = style::palette();
    let x = slider_x(rect, along);
    let mid = rect.y + rect.h / 2.0;
    let track = Rect::new(rect.x, mid - TRACK_H / 2.0, rect.w, TRACK_H);
    ui.draw_background_rounded(track, TRACK_H / 2.0, p.button_hover);
    let lit = Rect::new(track.x, track.y, x - track.x, TRACK_H);
    let fill = if off { p.text_disabled } else { p.accent };
    ui.draw_background_rounded(lit, TRACK_H / 2.0, fill);
    // The handle, cut out of the track by a ring of the panel.
    let around = HANDLE + 4.0;
    let ring = Rect::new(x - around / 2.0, mid - around / 2.0, around, around);
    ui.draw_background_rounded(ring, around / 2.0, p.dock);
    let handle = Rect::new(x - HANDLE / 2.0, mid - HANDLE / 2.0, HANDLE, HANDLE);
    let c = if off { p.text_disabled } else { p.text_strong };
    ui.draw_background_rounded(handle, HANDLE / 2.0, c);
}

/// A [`Slider`] was moved by the user.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SliderMoved {
    pub slider: NodeId,
    /// 0 to 1.
    pub value: f32,
    /// Let go (or set by a key or a double click): the value to keep.
    /// `false` while it is dragged.
    pub done: bool,
}

/// A value from 0 to 1 dragged along a track. Left and Right move it a
/// twentieth, with Shift a hundredth; a double click puts it back to its
/// [`rest`](Self::with_rest).
#[derive(Debug, Clone)]
pub struct Slider {
    name: String,
    base: ControlBase,
    value: f32,
    rest: Option<f32>,
    disabled: bool,
    dragging: bool,
}

impl Slider {
    pub fn new(value: f32) -> Self {
        Self {
            name: "Slider".into(),
            base: ControlBase::new(),
            value: value.clamp(0.0, 1.0),
            rest: None,
            disabled: false,
            dragging: false,
        }
    }

    /// Where a double click puts it back.
    pub fn with_rest(mut self, rest: f32) -> Self {
        self.rest = Some(rest.clamp(0.0, 1.0));
        self
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    /// Set it from outside, with no signal; ignored while it is dragged.
    pub fn set_value(&mut self, value: f32) {
        if !self.dragging {
            self.value = value.clamp(0.0, 1.0);
        }
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.dragging &= !disabled;
    }

    fn move_to(&mut self, value: f32, done: bool) {
        let value = value.clamp(0.0, 1.0);
        if value == self.value && !done {
            return;
        }
        self.value = value;
        self.base.emit(move |slider| SliderMoved {
            slider,
            value,
            done,
        });
    }
}

editor_control!(Slider, "EditorSlider");

impl Control for Slider {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(HANDLE * 4.0, SLIDER_H).max(self.min_size())
    }

    fn focusable(&self) -> bool {
        !self.disabled
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left && !self.disabled {
            self.dragging = true;
            self.move_to(slider_along(self.rect(), pos.x), false);
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        if self.dragging {
            self.move_to(slider_along(self.rect(), pos.x), false);
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, _pos: Vec2) {
        if button == MouseButton::Left && std::mem::take(&mut self.dragging) {
            self.move_to(self.value, true);
        }
    }

    fn on_double_click(&mut self, _pos: Vec2) {
        if let Some(rest) = self.rest.filter(|_| !self.disabled) {
            self.dragging = false;
            self.move_to(rest, true);
        }
    }

    fn on_key(&mut self, key: Key, mods: KeyMods) {
        let step = if mods.shift { 0.01 } else { 0.05 };
        match key {
            _ if self.disabled => {}
            Key::Left => self.move_to(self.value - step, true),
            Key::Right => self.move_to(self.value + step, true),
            _ => {}
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        if ui.shows_focus_ring() {
            ui.draw_focus_ring(r, r.h / 2.0);
            ui.draw_background_rounded(r, r.h / 2.0, style::palette().dock);
        }
        paint_slider(ui, r, self.value, self.disabled);
    }
}

ember_ui::control_node!(Slider);

// --- Checkbox ---

/// A checkbox filling `rect`.
pub fn paint_checkbox(ui: &mut UiDrawContext, rect: Rect, on: bool) {
    let p = style::palette();
    let (fill, edge) = if on {
        (p.accent, p.accent)
    } else {
        (p.field, p.raised_border)
    };
    ui.draw_background_rounded(rect, 4.0, fill);
    ui.draw_border_rounded(rect, 4.0, 1.0, edge);
    if on {
        let centre = Vec2::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        ui.draw_check(centre, rect.h * 0.6, p.accent_text);
    }
}

/// A switch at the left middle of `rect`, as `ember-ui`'s draws one.
pub fn paint_switch(ui: &mut UiDrawContext, rect: Rect, on: bool) {
    let p = style::palette();
    let size = SWITCH;
    let y = rect.y + (rect.h - size.y) / 2.0;
    let track = Rect::new(rect.x, y, size.x, size.y);
    let fill = if on { p.accent } else { p.switch_off };
    ui.draw_background_rounded(track, size.y / 2.0, fill);
    let side = size.y - 4.0;
    let x = if on { size.x - side - 2.0 } else { 2.0 };
    let knob = Rect::new(track.x + x, track.y + 2.0, side, side);
    ui.draw_background_rounded(knob, side / 2.0, p.knob);
}

/// A [`Checkbox`] was ticked or cleared by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Checked {
    pub checkbox: NodeId,
    pub on: bool,
}

/// A yes or no that is a value, or a choice in a list. (A
/// [`Switch`] is for a setting that acts at once.)
#[derive(Debug, Clone)]
pub struct Checkbox {
    name: String,
    base: ControlBase,
    on: bool,
}

impl Checkbox {
    pub fn new(on: bool) -> Self {
        Self {
            name: "Checkbox".into(),
            base: ControlBase::new(),
            on,
        }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Set it from outside, with no signal.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    fn toggle(&mut self) {
        self.on = !self.on;
        let on = self.on;
        self.base.emit(move |checkbox| Checked { checkbox, on });
    }

    fn square(&self) -> Rect {
        let r = self.rect();
        let y = r.y + (r.h - CHECKBOX) / 2.0;
        Rect::new(r.x, y, CHECKBOX, CHECKBOX)
    }
}

editor_control!(Checkbox, "EditorCheckbox");

impl Control for Checkbox {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::splat(CHECKBOX).max(self.min_size())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left && self.base.pressed && self.rect().contains(pos) {
            self.toggle();
        }
    }

    fn on_activate(&mut self) {
        self.toggle();
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.square();
        if ui.shows_focus_ring() {
            ui.draw_focus_ring(r, 4.0);
        }
        paint_checkbox(ui, r, self.on);
    }
}

ember_ui::control_node!(Checkbox);

// --- Chip ---

/// How wide a chip saying `text` is.
pub fn chip_width(m: &Measure, text: &str, dot: bool) -> f32 {
    let dot = if dot { DOT + CHIP_GAP } else { 0.0 };
    m.text(text, style::theme().font_size_small).x + dot + 2.0 * CHIP_PAD
}

/// A chip across `rect`, [`CHIP_H`] high at its middle.
pub fn paint_chip(ui: &mut UiDrawContext, rect: Rect, text: &str, tone: Tone, dotted: bool) {
    let c = style::palette().tone(tone);
    let mid = rect.y + rect.h / 2.0;
    let pill = Rect::new(rect.x, mid - CHIP_H / 2.0, rect.w, CHIP_H);
    ui.draw_background_rounded(pill, CHIP_H / 2.0, c.tint);
    let mut x = rect.x + CHIP_PAD;
    if dotted {
        dot(ui, x, mid, c.ink);
        x += DOT + CHIP_GAP;
    }
    let size = ui.theme().font_size_small;
    text_sized(ui, FontRole::Body, text, Vec2::new(x, mid), size, c.ink);
}

/// A state or a count in a pill: "Live", "1 error". Never a button to
/// find.
#[derive(Debug, Clone)]
pub struct Chip {
    name: String,
    base: ControlBase,
    pub text: String,
    pub tone: Tone,
    /// A dot before the text: it is so now.
    pub dot: bool,
}

impl Chip {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            name: "Chip".into(),
            base: ControlBase::new(),
            text: text.into(),
            tone,
            dot: false,
        }
    }

    pub fn with_dot(mut self) -> Self {
        self.dot = true;
        self
    }
}

editor_control!(Chip, "EditorChip");

impl Control for Chip {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        Vec2::new(chip_width(m, &self.text, self.dot), CHIP_H).max(self.min_size())
    }

    fn wants_mouse(&self) -> bool {
        // For its tooltip.
        !self.base.tooltip.is_empty()
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        paint_chip(ui, self.rect(), &self.text, self.tone, self.dot);
    }
}

ember_ui::control_node!(Chip);

// --- Level meter ---

/// How loud `level` (0 to 1) is, in `rect`: green, then amber past
/// [`LOUD`]. It rises in a tall rect and runs right in a wide one.
pub fn paint_meter(ui: &mut UiDrawContext, rect: Rect, level: f32) {
    let p = style::palette();
    let level = level.clamp(0.0, 1.0);
    let radius = rect.w.min(rect.h) / 2.0;
    let part = |from: f32, to: f32| {
        if rect.h > rect.w {
            let h = rect.h * (to - from);
            Rect::new(rect.x, rect.y + rect.h * (1.0 - to), rect.w, h)
        } else {
            Rect::new(rect.x + rect.w * from, rect.y, rect.w * (to - from), rect.h)
        }
    };
    ui.draw_background_rounded(rect, radius, p.button_hover);
    // Each colour is the whole bar, cut to its part: round ends outside,
    // a straight join between them.
    for (from, to, tone) in [
        (0.0, level.min(LOUD), Tone::Live),
        (LOUD, level, Tone::Held),
    ] {
        if to > from {
            ui.push_clip(part(from, to));
            ui.draw_background_rounded(rect, radius, p.tone(tone).ink);
            ui.pop_clip();
        }
    }
}

/// How loud a sound group is now.
#[derive(Debug, Clone)]
pub struct LevelMeter {
    name: String,
    base: ControlBase,
    /// 0 to 1.
    pub level: f32,
}

impl LevelMeter {
    pub fn new() -> Self {
        Self {
            name: "LevelMeter".into(),
            base: ControlBase::new(),
            level: 0.0,
        }
    }
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(LevelMeter, "EditorLevelMeter");

impl Control for LevelMeter {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::splat(METER_W).max(self.min_size())
    }

    fn wants_mouse(&self) -> bool {
        false
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        paint_meter(ui, self.rect(), self.level);
    }
}

ember_ui::control_node!(LevelMeter);

// --- Letter toggle ---

/// A one-letter toggle filling `rect`: a strip's M and S. Lit, it is
/// filled with `tone`.
pub fn paint_letter(ui: &mut UiDrawContext, rect: Rect, letter: &str, on: bool, tone: Tone) {
    let p = style::palette();
    let (fill, ink) = match (on, tone) {
        (false, _) => (p.button, p.text_muted),
        (true, Tone::Accent) => (p.accent, p.accent_text),
        (true, Tone::Plain) => (p.text_strong, p.dock),
        (true, _) => (p.tone(tone).ink, p.dock),
    };
    ui.draw_background_rounded(rect, 4.0, fill);
    let size = ui.theme().font_size_small;
    let font = ui.theme().font(FontRole::Strong);
    let w = ui.render().measure_line(font, letter, size).width;
    let at = Vec2::new(rect.x + (rect.w - w) / 2.0, rect.y + rect.h / 2.0);
    text_sized(ui, FontRole::Strong, letter, at, size, ink);
}

// --- File tab ---

/// What a click on a [`FileTab`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TabAsked {
    pub tab: NodeId,
    /// Its × was clicked; else the tab itself.
    pub close: bool,
}

/// An open file's tab: its icon, its name, a dot while it is not saved,
/// and an × to close it.
#[derive(Debug, Clone)]
pub struct FileTab {
    name: String,
    base: ControlBase,
    pub text: String,
    /// The icon and its colour.
    pub icon: Option<(IconImage, Color)>,
    pub selected: bool,
    /// Not saved.
    pub dirty: bool,
    pub closable: bool,
}

impl FileTab {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            name: "FileTab".into(),
            base: ControlBase::new(),
            text: text.into(),
            icon: None,
            selected: false,
            dirty: false,
            closable: false,
        }
    }

    pub fn with_icon(mut self, icon: IconImage, tint: Color) -> Self {
        self.icon = Some((icon, tint));
        self
    }

    pub fn closable(mut self) -> Self {
        self.closable = true;
        self
    }

    /// Where the × is clicked, larger than it is drawn.
    pub fn close_rect(&self) -> Option<Rect> {
        let r = self.rect();
        let side = TAB_CLOSE + space::SM;
        let centre = r.x + r.w - TAB_PAD - TAB_CLOSE / 2.0;
        self.closable
            .then(|| Rect::new(centre - side / 2.0, r.y + (r.h - side) / 2.0, side, side))
    }
}

editor_control!(FileTab, "EditorFileTab");

impl Control for FileTab {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        let mut w = m.text(&self.text, m.theme().font_size).x + 2.0 * TAB_PAD;
        for (shown, side) in [
            (self.icon.is_some(), TAB_ICON),
            (self.dirty, DOT),
            (self.closable, TAB_CLOSE),
        ] {
            if shown {
                w += side + TAB_GAP;
            }
        }
        Vec2::new(w, CONTROL_H).max(self.min_size())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if !self.base.pressed || !self.rect().contains(pos) || button != MouseButton::Left {
            return;
        }
        let close = self.close_rect().is_some_and(|r| r.contains(pos));
        self.base.emit(move |tab| TabAsked { tab, close });
    }

    fn on_activate(&mut self) {
        self.base.emit(|tab| TabAsked { tab, close: false });
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let mid = r.y + r.h / 2.0;
        let chip = Rect::new(r.x, mid - CONTROL_H / 2.0, r.w, CONTROL_H);
        if ui.shows_focus_ring() {
            ui.draw_focus_ring(chip, p.radius_tab);
            ui.draw_background_rounded(chip, p.radius_tab, p.chrome);
        }
        let ink = if self.selected {
            ui.draw_background_rounded(chip, p.radius_tab, p.tab_active);
            p.tab_active_text
        } else if ui.is_hovered() {
            ui.draw_background_rounded(chip, p.radius_tab, p.button_hover);
            p.text
        } else {
            p.text_muted
        };
        let mut x = r.x + TAB_PAD;
        if let Some((icon, tint)) = self.icon {
            icon.draw(ui, Vec2::new(x + TAB_ICON / 2.0, mid), TAB_ICON, tint);
            x += TAB_ICON + TAB_GAP;
        }
        text_at(ui, FontRole::Body, &self.text, x, mid, ink);
        let mut end = r.x + r.w - TAB_PAD;
        if self.closable {
            cross(ui, Vec2::new(end - TAB_CLOSE / 2.0, mid), 7.0, p.text_muted);
            end -= TAB_CLOSE + TAB_GAP;
        }
        if self.dirty {
            dot(ui, end - DOT, mid, p.accent);
        }
    }
}

ember_ui::control_node!(FileTab);

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: MouseButton = MouseButton::Left;

    fn slider() -> Slider {
        let mut s = Slider::new(0.5).with_rest(0.8);
        s.set_rect(Rect::new(0.0, 0.0, 112.0, 16.0));
        s
    }

    #[test]
    fn a_slider_follows_the_pointer_between_its_ends() {
        let r = Rect::new(10.0, 0.0, 112.0, 16.0);
        assert_eq!(slider_along(r, 16.0), 0.0, "the handle's middle");
        assert_eq!(slider_along(r, 66.0), 0.5);
        assert_eq!(slider_along(r, 900.0), 1.0);
        let mut s = slider();
        s.on_mouse_down(LEFT, Vec2::new(31.0, 8.0));
        assert_eq!(s.value(), 0.25);
        s.set_value(0.9);
        assert_eq!(s.value(), 0.25, "nothing moves it under the hand");
        s.on_mouse_drag(Vec2::new(81.0, 40.0));
        s.on_mouse_up(LEFT, Vec2::new(81.0, 40.0));
        assert_eq!(s.value(), 0.75);
        assert_eq!(s.base().queued_signals(), 3, "two moves and letting go");
        s.set_value(0.9);
        assert_eq!(s.value(), 0.9);
    }

    #[test]
    fn a_slider_steps_by_key_and_rests_on_a_double_click() {
        let mut s = slider();
        s.on_key(Key::Right, KeyMods::default());
        assert!((s.value() - 0.55).abs() < 1e-6);
        let fine = KeyMods {
            shift: true,
            ..KeyMods::default()
        };
        s.on_key(Key::Left, fine);
        assert!((s.value() - 0.54).abs() < 1e-6);
        s.on_double_click(Vec2::ZERO);
        assert_eq!(s.value(), 0.8);
        s.set_disabled(true);
        s.on_key(Key::Left, fine);
        s.on_mouse_down(LEFT, Vec2::ZERO);
        s.on_double_click(Vec2::ZERO);
        assert_eq!(s.value(), 0.8, "disabled");
        assert!(!s.focusable());
    }

    #[test]
    fn a_checkbox_flips_once_a_click() {
        let mut c = Checkbox::new(false);
        c.set_rect(Rect::new(0.0, 0.0, 16.0, 16.0));
        c.on_mouse_up(LEFT, Vec2::new(4.0, 4.0));
        assert!(!c.is_on(), "the press began elsewhere");
        c.base_mut().pressed = true;
        c.on_mouse_up(LEFT, Vec2::new(4.0, 4.0));
        assert!(c.is_on());
        c.set_on(false);
        assert_eq!(c.base().queued_signals(), 1, "set_on is silent");
    }

    #[test]
    fn a_file_tab_tells_its_cross_from_itself() {
        let mut t = FileTab::new("forge.luau");
        t.set_rect(Rect::new(0.0, 0.0, 120.0, 26.0));
        assert_eq!(t.close_rect(), None);
        t.closable = true;
        let close = t.close_rect().unwrap();
        assert!(close.contains(Vec2::new(105.0, 13.0)), "{close:?}");
        assert!(!close.contains(Vec2::new(60.0, 13.0)));
        assert!(close.x + close.w <= 120.0);
    }
}
