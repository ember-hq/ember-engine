//! The editor's molecules (v0.6.4): a few atoms that always travel
//! together. A panel is mostly a stack of these.
//!
//! ```text
//!  panel_head   Debug               [Continue]
//!  ListRow      ▾ self                   Anvil
//!  ChangeRow    ▣ scripts/forge.luau     +4 −2
//!                 Crackle fades over 260 px
//!  TimeTrack    ━━━━|━━━●────────
//!  empty_state  an icon, what this is for, what to do
//! ```
//!
//! Like the [atoms](super::atoms), what a canvas lays out many of (a
//! fader, a key, a state) is a `paint_…` function; the rest are
//! controls. A clicked row emits `ButtonClicked` with its own id, so a
//! panel treats it as any button.

use super::add;
use super::atlas::editor_control;
use super::atoms::{self, text_sized};
use super::style::{self, ROW_H, Tone, space};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::{NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// A panel's head is this high.
pub const HEAD_H: f32 = 36.0;
/// How far a row goes in for each level, and its chevron's column.
const INDENT: f32 = 14.0;
const FOLD: f32 = 12.0;
const ROW_ICON: f32 = 16.0;
/// A change row's two lines.
const CHANGE_H: f32 = 48.0;
/// A fader's cap.
const CAP: Vec2 = Vec2::new(20.0, 12.0);

/// `text` cut with an … to fit `w`.
pub(super) fn cut(ui: &mut UiDrawContext, font: FontRole, text: &str, size: f32, w: f32) -> String {
    let face = ui.theme().font(font);
    let wide = |ui: &mut UiDrawContext, t: &str| ui.render().measure_line(face, t, size).width;
    if wide(ui, text) <= w {
        return text.into();
    }
    // The longest start that fits, by halves.
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let (mut low, mut high) = (0, ends.len());
    while low + 1 < high {
        let mid = (low + high) / 2;
        if wide(ui, &format!("{}…", &text[..ends[mid]])) <= w {
            low = mid;
        } else {
            high = mid;
        }
    }
    format!("{}…", &text[..ends.get(low).copied().unwrap_or(0)])
}

// --- Panel head ---

/// The parts of a [`panel_head`].
#[derive(Debug, Clone, Copy)]
pub struct PanelHead {
    pub row: NodeId,
    pub title: NodeId,
    /// The quiet words after the title.
    pub note: NodeId,
}

/// What every panel starts with: what it is, on the left. What is added
/// to `row` after goes to the right.
pub fn panel_head(tree: &mut NodeTree, parent: NodeId, title: &str, note: &str) -> PanelHead {
    let row = add(
        tree,
        parent,
        HBox::new()
            .with_spacing(space::XS)
            .with_padding(space::xy(space::SM, space::XS))
            .with_min_size(Vec2::new(0.0, HEAD_H)),
    );
    let title = add(tree, row, Label::new(title).with_role(TextRole::Heading));
    let note = add(
        tree,
        row,
        Label::new(note)
            .with_role(TextRole::Caption)
            .with_ellipsis()
            .expanding(),
    );
    PanelHead { row, title, note }
}

/// A section's caption inside a panel's list.
pub fn section(tree: &mut NodeTree, parent: NodeId, title: &str) -> NodeId {
    add(
        tree,
        parent,
        Label::new(title)
            .with_font(FontRole::Strong)
            .with_size(style::theme().font_size_small + 1.0)
            .with_color(style::palette().text_secondary)
            .with_min_size(Vec2::new(0.0, ROW_H + space::XS)),
    )
}

// --- Buttons ---

/// A control-high button.
pub fn plain_button(text: &str) -> Button {
    Button::new(text).with_min_size(Vec2::new(0.0, style::CONTROL_H))
}

/// The one button a panel is for.
pub fn main_button(text: &str) -> Button {
    plain_button(text).with_style(ButtonStyle::Accent)
}

/// A button that throws work away.
pub fn danger_button(text: &str) -> Button {
    let p = style::palette();
    main_button(text)
        .with_tint(p.danger_bg)
        .with_text_color(p.error)
}

// --- Empty state ---

/// The parts of an [`empty_state`].
#[derive(Debug, Clone, Copy)]
pub struct EmptyState {
    pub page: NodeId,
    pub icon: NodeId,
    pub title: NodeId,
    pub note: NodeId,
    /// Under the words, centred: the one button that starts it.
    pub actions: NodeId,
}

/// A page for when there is nothing: what the place is for, and the way
/// to begin. It fills `parent`.
pub fn empty_state(tree: &mut NodeTree, parent: NodeId, title: &str, note: &str) -> EmptyState {
    let p = style::palette();
    let page = add(
        tree,
        parent,
        VBox::new()
            .with_spacing(space::STACK_GAP)
            .with_padding(space::xy(space::LG, space::SM))
            .with_anchors(Anchors::FULL_RECT),
    );
    style::spacer(tree, page);
    let icon = add(
        tree,
        page,
        ember_ui::Icon::default()
            .with_size(22.0)
            .with_tint(p.text_muted)
            .with_min_size(Vec2::new(0.0, 32.0)),
    );
    let title = add(
        tree,
        page,
        Label::new(title)
            .with_role(TextRole::Heading)
            .with_align(Alignment::Center),
    );
    let note = add(
        tree,
        page,
        Label::new(note)
            .with_role(TextRole::Secondary)
            .with_align(Alignment::Center)
            .with_color(p.text_muted),
    );
    let middle = add(tree, page, HBox::new().with_spacing(0.0));
    style::spacer(tree, middle);
    let actions = add(
        tree,
        middle,
        HBox::new()
            .with_spacing(space::SM)
            .with_padding(Margins::new(0.0, space::XS, 0.0, 0.0)),
    );
    style::spacer(tree, middle);
    style::spacer(tree, page);
    EmptyState {
        page,
        icon,
        title,
        note,
        actions,
    }
}

// --- List row ---

/// A row of a list: a name on the left, what it holds on the right. A
/// variable, a stack frame, a file, a parameter.
#[derive(Debug, Clone)]
pub struct ListRow {
    name: String,
    base: ControlBase,
    pub text: String,
    /// On the right, in mono.
    pub value: String,
    pub depth: usize,
    /// Something is inside: open or not.
    pub fold: Option<bool>,
    pub icon: Option<(IconImage, Color)>,
    pub selected: bool,
    /// The name is code: mono, in the colour of a name.
    pub code: bool,
    /// The row's fill: amber for a value that just changed.
    pub tone: Tone,
}

impl ListRow {
    pub fn new(text: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: "ListRow".into(),
            base: ControlBase::new(),
            text: text.into(),
            value: value.into(),
            depth: 0,
            fold: None,
            icon: None,
            selected: false,
            code: false,
            tone: Tone::Plain,
        }
    }

    /// A variable and its value.
    pub fn variable(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            code: true,
            ..Self::new(name, value)
        }
    }

    pub fn with_depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    pub fn with_fold(mut self, open: bool) -> Self {
        self.fold = Some(open);
        self
    }

    pub fn with_icon(mut self, icon: Option<IconImage>, tint: Color) -> Self {
        self.icon = icon.map(|i| (i, tint));
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn with_tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

editor_control!(ListRow, "EditorListRow");

/// A row answers a click as a button does.
macro_rules! clicks {
    () => {
        fn base(&self) -> &ControlBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ControlBase {
            &mut self.base
        }
        fn focusable(&self) -> bool {
            true
        }
        fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
            if button == MouseButton::Left && self.base.pressed && self.rect().contains(pos) {
                self.on_activate();
            }
        }
        fn on_activate(&mut self) {
            self.base.emit(|button| ButtonClicked { button });
        }
    };
}

/// The fill of a row: selected, toned, under the pointer, or none.
fn paint_row(ui: &mut UiDrawContext, r: Rect, selected: bool, tone: Tone) {
    let p = style::palette();
    let fill = if selected {
        Some(p.selection)
    } else if tone != Tone::Plain {
        Some(p.tone(tone).tint)
    } else {
        ui.is_hovered().then_some(p.button_hover)
    };
    if let Some(fill) = fill {
        ui.draw_background_rounded(r, p.radius_tab, fill);
    }
    if ui.shows_focus_ring() {
        ui.draw_border_rounded(r, p.radius_tab, 1.0, p.accent);
    }
}

impl Control for ListRow {
    clicks!();

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, ROW_H).max(self.min_size())
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let mid = r.y + r.h / 2.0;
        paint_row(ui, r, self.selected, self.tone);
        let mut x = r.x + space::XS + INDENT * self.depth as f32;
        if let Some(open) = self.fold {
            let centre = Vec2::new(x + FOLD / 2.0, mid);
            // Pointing at the name while closed, down at what it holds.
            let mark = if open {
                [(-3.5, -1.75), (0.0, 1.75), (3.5, -1.75)]
            } else {
                [(-1.75, -3.5), (1.75, 0.0), (-1.75, 3.5)]
            };
            let points = mark.map(|(x, y)| centre + Vec2::new(x, y));
            ui.draw_stroke(&points, 1.5, p.text_muted);
        }
        x += FOLD + space::XS;
        if let Some((icon, tint)) = self.icon {
            icon.draw(ui, Vec2::new(x + ROW_ICON / 2.0, mid), ROW_ICON, tint);
            x += ROW_ICON + space::SM;
        }
        let end = r.x + r.w - space::SM;
        let size = ui.theme().font_size;
        let code = size - 1.0;
        let (font, name_size, ink) = match (self.code, self.selected) {
            (true, _) => (FontRole::Mono, code, p.tone(Tone::Info).ink),
            (false, true) => (FontRole::Body, size, p.text_strong),
            (false, false) => (FontRole::Body, size, p.text),
        };
        let face = ui.theme().font(font);
        let wide = ui.render().measure_line(face, &self.text, name_size).width;
        // The name keeps three fifths when both are long.
        let name_w = if self.value.is_empty() {
            end - x
        } else {
            wide.min((end - x) * 0.6)
        };
        let name = cut(ui, font, &self.text, name_size, name_w + 0.5);
        text_sized(ui, font, &name, Vec2::new(x, mid), name_size, ink);
        if self.value.is_empty() {
            return;
        }
        let room = end - x - name_w - space::SM;
        let value = cut(ui, FontRole::Mono, &self.value, code, room);
        let mono = ui.theme().font(FontRole::Mono);
        let w = ui.render().measure_line(mono, &value, code).width;
        let ink = if self.code {
            p.text_strong
        } else {
            p.text_muted
        };
        text_sized(
            ui,
            FontRole::Mono,
            &value,
            Vec2::new(end - w, mid),
            code,
            ink,
        );
    }
}

ember_ui::control_node!(ListRow);

// --- Change row ---

/// A file something changed: its name, what changed in words, and how
/// many lines.
#[derive(Debug, Clone)]
pub struct ChangeRow {
    name: String,
    base: ControlBase,
    pub text: String,
    pub words: String,
    pub added: usize,
    pub removed: usize,
    pub icon: Option<(IconImage, Color)>,
    pub selected: bool,
}

impl ChangeRow {
    pub fn new(text: impl Into<String>, words: impl Into<String>) -> Self {
        Self {
            name: "ChangeRow".into(),
            base: ControlBase::new(),
            text: text.into(),
            words: words.into(),
            added: 0,
            removed: 0,
            icon: None,
            selected: false,
        }
    }

    pub fn with_lines(mut self, added: usize, removed: usize) -> Self {
        (self.added, self.removed) = (added, removed);
        self
    }

    pub fn with_icon(mut self, icon: Option<IconImage>, tint: Color) -> Self {
        self.icon = icon.map(|i| (i, tint));
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

editor_control!(ChangeRow, "EditorChangeRow");

/// "+4 −2" ending at `end`; where it starts.
pub(super) fn paint_lines(
    ui: &mut UiDrawContext,
    end: f32,
    mid: f32,
    added: usize,
    removed: usize,
) -> f32 {
    let p = style::palette();
    let size = ui.theme().font_size_small;
    let mut x = end;
    for (n, sign, c) in [(removed, '−', p.error), (added, '+', p.success)] {
        if n > 0 {
            let text = format!("{sign}{n}");
            let font = ui.theme().font(FontRole::Mono);
            x -= ui.render().measure_line(font, &text, size).width;
            text_sized(ui, FontRole::Mono, &text, Vec2::new(x, mid), size, c);
            x -= space::SM;
        }
    }
    x
}

impl Control for ChangeRow {
    clicks!();

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, CHANGE_H).max(self.min_size())
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        if self.selected {
            ui.draw_background_rounded(r, p.radius_tab, p.tone(Tone::Ai).tint);
        } else {
            paint_row(ui, r, false, Tone::Plain);
        }
        let (top, under) = (r.y + 15.0, r.y + 34.0);
        let mut x = r.x + space::SM;
        if let Some((icon, tint)) = self.icon {
            icon.draw(ui, Vec2::new(x + ROW_ICON / 2.0, top), ROW_ICON, tint);
        }
        x += ROW_ICON + space::SM;
        let end = r.x + r.w - space::SM;
        let size = ui.theme().font_size;
        let numbers = paint_lines(ui, end, top, self.added, self.removed);
        let name = cut(ui, FontRole::Strong, &self.text, size, numbers - x);
        text_sized(
            ui,
            FontRole::Strong,
            &name,
            Vec2::new(x, top),
            size,
            p.text_strong,
        );
        let words = cut(ui, FontRole::Body, &self.words, size - 1.0, end - x);
        text_sized(
            ui,
            FontRole::Body,
            &words,
            Vec2::new(x, under),
            size - 1.0,
            p.text_muted,
        );
    }
}

ember_ui::control_node!(ChangeRow);

// --- Time track ---

/// Where a held run or a replay is, with marks on it. What holds it
/// reads the pointer: it has more to grab than the line drawn.
#[derive(Debug, Clone)]
pub struct TimeTrack {
    name: String,
    base: ControlBase,
    /// 0 to 1.
    pub along: f32,
    /// Where something happened, 0 to 1, and what kind.
    pub marks: Vec<(f32, Tone)>,
}

impl TimeTrack {
    pub fn new() -> Self {
        Self {
            name: "TimeTrack".into(),
            base: ControlBase::new(),
            along: 0.0,
            marks: Vec::new(),
        }
    }
}

impl Default for TimeTrack {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(TimeTrack, "EditorTimeTrack");

impl Control for TimeTrack {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(60.0, atoms::SLIDER_H).max(self.min_size())
    }

    fn wants_mouse(&self) -> bool {
        false
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let mid = r.y + r.h / 2.0;
        let line = Rect::new(r.x, mid - 2.0, r.w, 4.0);
        ui.draw_background_rounded(line, 2.0, p.button_hover);
        let x = atoms::slider_x(r, self.along);
        let gone = Rect::new(r.x, line.y, x - r.x, 4.0);
        ui.draw_background_rounded(gone, 2.0, p.tone(Tone::Held).ink);
        for &(at, tone) in &self.marks {
            let mark = Rect::new(atoms::slider_x(r, at) - 1.0, mid - 5.0, 2.0, 10.0);
            ui.draw_background_rounded(mark, 1.0, p.tone(tone).ink);
        }
        for (size, c) in [(14.0, p.raised), (10.0, p.text_strong)] {
            let knob = Rect::new(x - size / 2.0, mid - size / 2.0, size, size);
            ui.draw_background_rounded(knob, size / 2.0, c);
        }
    }
}

ember_ui::control_node!(TimeTrack);

// --- Fader ---

/// The point `along` (0 at the foot, 1 at the top) a fader in `rect`.
pub fn fader_y(rect: Rect, along: f32) -> f32 {
    let run = (rect.h - CAP.y).max(1.0);
    rect.y + rect.h - CAP.y / 2.0 - run * along.clamp(0.0, 1.0)
}

/// How far up a fader in `rect` the point `y` is, 0 to 1.
pub fn fader_along(rect: Rect, y: f32) -> f32 {
    let run = (rect.h - CAP.y).max(1.0);
    ((rect.y + rect.h - CAP.y / 2.0 - y) / run).clamp(0.0, 1.0)
}

/// A volume as an upright fader in `rect`.
pub fn paint_fader(ui: &mut UiDrawContext, rect: Rect, along: f32, off: bool) {
    let p = style::palette();
    let middle = rect.x + rect.w / 2.0;
    let slot = Rect::new(middle - 2.0, rect.y, 4.0, rect.h);
    ui.draw_background_rounded(slot, 2.0, p.button_hover);
    let y = fader_y(rect, along) - CAP.y / 2.0;
    let cap = Rect::new(middle - CAP.x / 2.0, y, CAP.x, CAP.y);
    ui.draw_background_rounded(cap, 4.0, p.text_muted);
    let face = Rect::new(cap.x, cap.y, cap.w, cap.h - 2.0);
    let c = if off { p.text_disabled } else { p.text_strong };
    ui.draw_background_rounded(face, 4.0, c);
}

// --- Keys ---

/// A key on a lane.
pub fn paint_key(ui: &mut UiDrawContext, centre: Vec2, selected: bool) {
    let p = style::palette();
    let mut diamond = |side: f32, c: Color| {
        let (v, h) = (Vec2::new(0.0, side), Vec2::new(side, 0.0));
        ui.render()
            .draw_triangle(centre - v, centre + h, centre + v, c);
        ui.render()
            .draw_triangle(centre - v, centre + v, centre - h, c);
    };
    if selected {
        diamond(9.0, p.text_strong);
        diamond(6.5, p.accent);
    } else {
        diamond(6.5, p.kind_motion);
    }
}

/// The bar between a lane's first and last key: where it moves.
pub fn paint_key_span(ui: &mut UiDrawContext, from: f32, to: f32, mid: f32) {
    let c = style::palette().kind_motion;
    let bar = Rect::new(from, mid - 2.0, (to - from).max(0.0), 4.0);
    ui.draw_background_rounded(bar, 2.0, Color::new(c.r, c.g, c.b, 0.35));
}

// --- State box ---

/// How a [`paint_state`] stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StateLook {
    /// Playing now.
    pub live: bool,
    pub selected: bool,
}

/// A state of a machine: its name, and the animation it plays at
/// `speed`.
pub fn paint_state(
    ui: &mut UiDrawContext,
    rect: Rect,
    name: &str,
    animation: &str,
    speed: &str,
    look: StateLook,
) {
    let p = style::palette();
    let live = p.tone(Tone::Live);
    let fill = if look.live { live.tint } else { p.button };
    let (edge, thick) = match look {
        StateLook { selected: true, .. } => (p.accent, 2.0),
        StateLook { live: true, .. } => (live.ink, 1.5),
        _ => (p.raised_border, 1.0),
    };
    ui.draw_background_rounded(rect, 8.0, fill);
    ui.draw_border_rounded(rect, 8.0, thick, edge);
    let size = ui.theme().font_size;
    let small = ui.theme().font_size_small;
    let (x, end) = (rect.x + 10.0, rect.x + rect.w - 10.0);
    let (top, under) = (rect.y + rect.h * 0.32, rect.y + rect.h * 0.7);
    let dot_w = if look.live { 12.0 } else { 0.0 };
    let text = cut(ui, FontRole::Strong, name, size, end - x - dot_w);
    text_sized(
        ui,
        FontRole::Strong,
        &text,
        Vec2::new(x, top),
        size,
        p.text_strong,
    );
    if look.live {
        atoms::dot(ui, end - 6.0, top, live.ink);
    }
    let mono = ui.theme().font(FontRole::Mono);
    let w = ui.render().measure_line(mono, speed, small).width;
    let text = cut(
        ui,
        FontRole::Body,
        animation,
        small,
        end - x - w - space::XS,
    );
    text_sized(
        ui,
        FontRole::Body,
        &text,
        Vec2::new(x, under),
        small,
        p.text_muted,
    );
    text_sized(
        ui,
        FontRole::Mono,
        speed,
        Vec2::new(end - w, under),
        small,
        p.text_muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fader_goes_up_and_comes_back_to_the_same_place() {
        let r = Rect::new(0.0, 10.0, 20.0, 112.0);
        assert_eq!(fader_along(r, 116.0), 0.0, "the cap's middle at the foot");
        assert_eq!(fader_along(r, 16.0), 1.0);
        assert_eq!(fader_along(r, -50.0), 1.0);
        assert!((fader_along(r, fader_y(r, 0.3)) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_row_is_clicked_as_a_button_is() {
        let mut row = ListRow::variable("self", "Anvil").with_fold(false);
        row.set_rect(Rect::new(0.0, 0.0, 200.0, 24.0));
        row.on_mouse_up(MouseButton::Left, Vec2::new(5.0, 5.0));
        assert_eq!(row.base().queued_signals(), 0, "pressed elsewhere");
        row.base_mut().pressed = true;
        row.on_mouse_up(MouseButton::Left, Vec2::new(5.0, 50.0));
        assert_eq!(row.base().queued_signals(), 0, "let go elsewhere");
        row.on_mouse_up(MouseButton::Left, Vec2::new(5.0, 5.0));
        assert_eq!(row.base().queued_signals(), 1);
    }
}
