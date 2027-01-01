//! The Sound tab of the bottom dock (ADR-157): a strip a group on the
//! left, everything about the selected one on the right.
//!
//! ```text
//!  [Output] … [Sound]                      [new group…]  Quiet  Undo  Redo │ ×
//!  music    M S ▮▮▮▮▮▮▱▱ ▶ theme      │ Volume  ▮▮▮▮▱  │ Echo      on
//!  effects  M S ▮▮▮▮▮▮▮▮ ▶ drip, fire │ Low-pass  off  │ Time    ▮▱▱▱
//!  voice    M S ▮▮▮▮▮▮▮▮ ▶            │ Ducks   ‹ — ›  │ Feedback ▮▱▱
//! ```

use super::atlas::editor_control;
use super::shell_view::{StripTabs, dock_frame, head_button, head_icons};
use super::{BottomTab, EditorCommand, EditorLayout, node_mut, pin_panel, set_visible, style};
use crate::icons::{Icon, IconSheet};
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

/// A number of a group that a bar sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Knob {
    Volume,
    EchoTime,
    EchoFeedback,
    EchoMix,
    LowPass,
    HighPass,
    DuckTo,
    DuckRelease,
}

impl Knob {
    /// Its ends, and whether the bar goes by ratios (pitches).
    fn range(self) -> (f32, f32, bool) {
        match self {
            Self::Volume | Self::EchoMix | Self::DuckTo => (0.0, 1.0, false),
            Self::EchoTime => (0.02, 1.0, false),
            Self::EchoFeedback => (0.0, 0.9, false),
            Self::LowPass => (100.0, 20_000.0, true),
            Self::HighPass => (20.0, 5_000.0, true),
            Self::DuckRelease => (0.05, 3.0, false),
        }
    }

    /// The value `along` (0 to 1) of the bar.
    pub fn at(self, along: f32) -> f32 {
        let (low, high, ratio) = self.range();
        let a = along.clamp(0.0, 1.0);
        if ratio {
            (low * (high / low).powf(a)).round()
        } else {
            ((low + (high - low) * a) * 100.0).round() / 100.0
        }
    }

    /// Where `value` is along the bar.
    pub fn along(self, value: f32) -> f32 {
        let (low, high, ratio) = self.range();
        let a = if ratio {
            (value.max(low) / low).ln() / (high / low).ln()
        } else {
            (value - low) / (high - low)
        };
        a.clamp(0.0, 1.0)
    }

    fn text(self, value: f32) -> String {
        match self {
            Self::LowPass | Self::HighPass => format!("{value} Hz"),
            Self::EchoTime | Self::DuckRelease => format!("{value} s"),
            _ => format!("{value}"),
        }
    }
}

/// An effect a group has or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectKind {
    Echo,
    LowPass,
    HighPass,
}

/// What the Sound tab is asked to do.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SoundCommand {
    Select(String),
    Mute(String),
    Solo(String),
    Set(String, Knob, f32),
    /// Put an effect on the group, or take it off.
    Toggle(String, EffectKind),
    /// The group it ducks under: the one before (-1) or after (1).
    DuckUnder(String, i32),
    /// Play one of the group's sounds, here.
    Audition(String),
    NewGroup(String),
    /// Silence the whole of Play, or let it be heard.
    Quiet,
    Undo,
    Redo,
}

/// One group's strip.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strip {
    pub name: String,
    /// How deep in other groups it is.
    pub depth: usize,
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
    /// The loudest of what sounds in it now, and their names.
    pub level: f32,
    pub sounding: String,
    /// It has a sound to try.
    pub tries: bool,
}

/// Everything about the selected group.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Detail {
    pub name: String,
    pub volume: f32,
    /// Time, feedback and mix.
    pub echo: Option<[f32; 3]>,
    pub low_pass: Option<f32>,
    pub high_pass: Option<f32>,
    /// The group it ducks under, how far and how long back.
    pub duck: Option<(String, f32, f32)>,
}

/// What the panel shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SoundShow {
    pub strips: Vec<Strip>,
    pub detail: Detail,
    /// Play is quiet.
    pub quiet: bool,
    pub note: String,
}

/// The strips asked for something.
#[derive(Debug, Clone, PartialEq)]
pub struct StripsAsked {
    pub view: NodeId,
    pub command: SoundCommand,
}

const ROW_H: f32 = 22.0;
const NAME_W: f32 = 84.0;
const BOX: f32 = 18.0;
/// The strips' share of the width.
const LEFT: f32 = 0.5;
const LABEL_W: f32 = 76.0;
/// Room after a bar for its number and the ×.
const VALUE_W: f32 = 66.0;
/// Under this width the detail is one column, and scrolls.
const TWO_COLUMNS: f32 = 440.0;

/// What is at a point of the control.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    Name(usize),
    Mute(usize),
    Solo(usize),
    Volume(usize),
    Try(usize),
    Knob(Knob),
    Toggle(EffectKind),
    Under(i32),
}

#[derive(Debug, Default)]
struct Held {
    /// The bar being dragged, its group, and where it is.
    drag: Option<(Spot, String, f32)>,
    scroll: f32,
    /// The detail's, when it is one column.
    down: f32,
}

#[derive(Debug)]
pub struct Strips {
    name: String,
    base: ControlBase,
    pub show: SoundShow,
    held: Mutex<Held>,
}

impl Clone for Strips {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
            held: Mutex::new(Held {
                drag: held.drag.clone(),
                scroll: held.scroll,
                down: held.down,
            }),
        }
    }
}

impl Strips {
    fn new() -> Self {
        Self {
            name: "Strips".into(),
            base: ControlBase::new(),
            show: SoundShow::default(),
            held: Mutex::new(Held::default()),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn left_w(&self) -> f32 {
        self.rect().w * LEFT
    }

    /// The volume bars' width: what the strip leaves, within reason.
    fn bar_w(&self) -> f32 {
        (self.left_w() - NAME_W - 3.0 * BOX - 80.0).clamp(40.0, 120.0)
    }

    fn two_columns(&self) -> bool {
        self.rect().w - self.left_w() >= TWO_COLUMNS
    }

    /// How far down the one column goes past the panel, when the second
    /// part starts after `first` rows.
    fn overflow_of(&self, first: usize) -> f32 {
        let echo = if self.show.detail.echo.is_some() {
            4
        } else {
            1
        };
        if self.two_columns() || self.show.detail.name.is_empty() {
            return 0.0;
        }
        ((first + echo) as f32 * ROW_H + 12.0 - self.rect().h).max(0.0)
    }

    fn row_y(&self, i: usize) -> f32 {
        self.rect().y + 4.0 + ROW_H * i as f32 - self.held().scroll
    }

    /// The parts of strip `i`: name, M, S, volume, try.
    fn strip_parts(&self, i: usize) -> [Rect; 5] {
        let (x, y) = (self.rect().x + 6.0, self.row_y(i) + 2.0);
        let h = ROW_H - 4.0;
        let mute = x + NAME_W;
        let bar = mute + 2.0 * (BOX + 3.0) + 6.0;
        let bar_w = self.bar_w();
        [
            Rect::new(x, y, NAME_W - 4.0, h),
            Rect::new(mute, y, BOX, h),
            Rect::new(mute + BOX + 3.0, y, BOX, h),
            Rect::new(bar, y, bar_w, h),
            Rect::new(bar + bar_w + 8.0, y, BOX, h),
        ]
    }

    /// The two columns of the detail: each row's label and value.
    fn cell(&self, column: usize, row: usize) -> (Rect, Rect) {
        let r = self.rect();
        let start = r.x + self.left_w() + 10.0;
        let all = r.x + r.w - start - 8.0;
        let (w, x, y) = if self.two_columns() {
            let w = all / 2.0;
            (w, start + w * column as f32, r.y + 6.0 + ROW_H * row as f32)
        } else {
            // The second column's rows come after the first's.
            let ducks = if self.show.detail.duck.is_some() {
                6
            } else {
                4
            };
            let row = row + column * ducks;
            let down = self.held().down.min(self.overflow_of(ducks));
            (all, start, r.y + 6.0 + ROW_H * row as f32 - down)
        };
        let h = ROW_H - 4.0;
        (
            Rect::new(x, y, LABEL_W, h),
            Rect::new(x + LABEL_W, y, (w - LABEL_W - VALUE_W).max(40.0), h),
        )
    }

    /// The detail's rows: where, what it is called and what it holds.
    fn rows(&self) -> Vec<(usize, usize, &'static str, Row)> {
        let d = &self.show.detail;
        if d.name.is_empty() {
            return Vec::new();
        }
        let knob = |k, v| Row::Knob(k, v);
        let mut rows = vec![
            (0, 0, "Volume", knob(Knob::Volume, d.volume)),
            (
                0,
                1,
                "Low-pass",
                d.low_pass
                    .map_or(Row::Off(EffectKind::LowPass), |v| knob(Knob::LowPass, v)),
            ),
            (
                0,
                2,
                "High-pass",
                d.high_pass
                    .map_or(Row::Off(EffectKind::HighPass), |v| knob(Knob::HighPass, v)),
            ),
            (
                0,
                3,
                "Ducks under",
                Row::Under(d.duck.as_ref().map_or("nothing", |d| &d.0).to_string()),
            ),
            (
                1,
                0,
                "Echo",
                if d.echo.is_some() {
                    Row::On(EffectKind::Echo)
                } else {
                    Row::Off(EffectKind::Echo)
                },
            ),
        ];
        if let Some((_, to, release)) = d.duck {
            rows.push((0, 4, "  down to", knob(Knob::DuckTo, to)));
            rows.push((0, 5, "  back in", knob(Knob::DuckRelease, release)));
        }
        if let Some([time, feedback, mix]) = d.echo {
            rows.push((1, 1, "  time", knob(Knob::EchoTime, time)));
            rows.push((1, 2, "  feedback", knob(Knob::EchoFeedback, feedback)));
            rows.push((1, 3, "  mix", knob(Knob::EchoMix, mix)));
        }
        rows
    }

    /// The switch beside a pitch filter that is on.
    fn off_box(&self, row: usize) -> Rect {
        let (_, value) = self.cell(0, row);
        Rect::new(value.x + value.w + 52.0, value.y, 12.0, value.h)
    }

    /// The screen point of the middle of strip `i`'s name, M, S, volume
    /// or try button (tests click it).
    pub fn strip_point(&self, i: usize, part: usize) -> Vec2 {
        let r = self.strip_parts(i)[part];
        Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// The screen point `along` the detail's row called `label`.
    pub fn detail_point(&self, label: &str, along: f32) -> Option<Vec2> {
        let (column, row, ..) = self.rows().into_iter().find(|r| r.2.trim() == label)?;
        let (_, value) = self.cell(column, row);
        Some(Vec2::new(
            value.x + value.w * along.clamp(0.01, 0.99),
            value.y + value.h / 2.0,
        ))
    }

    fn spot(&self, pos: Vec2) -> Option<Spot> {
        if pos.x < self.rect().x + self.left_w() {
            return (0..self.show.strips.len()).find_map(|i| {
                let part = self.strip_parts(i).iter().position(|r| r.contains(pos))?;
                Some([
                    Spot::Name,
                    Spot::Mute,
                    Spot::Solo,
                    Spot::Volume,
                    Spot::Try,
                ][part](i))
            });
        }
        self.rows().into_iter().find_map(|(column, row, _, what)| {
            if matches!(what, Row::Knob(Knob::LowPass | Knob::HighPass, _))
                && self.off_box(row).contains(pos)
            {
                let kind = if row == 1 {
                    EffectKind::LowPass
                } else {
                    EffectKind::HighPass
                };
                return Some(Spot::Toggle(kind));
            }
            let (_, value) = self.cell(column, row);
            value.contains(pos).then_some(match what {
                Row::Knob(k, _) => Spot::Knob(k),
                Row::On(kind) | Row::Off(kind) => Spot::Toggle(kind),
                Row::Under(_) => Spot::Under(if pos.x < value.x + value.w / 2.0 {
                    -1
                } else {
                    1
                }),
            })
        })
    }

    /// Where `pos` is along the bar of `spot`.
    fn along(&self, spot: &Spot, x: f32) -> Option<f32> {
        let bar = match spot {
            Spot::Volume(i) => self.strip_parts(*i)[3],
            Spot::Knob(k) => {
                let (column, row, ..) = self
                    .rows()
                    .into_iter()
                    .find(|r| matches!(r.3, Row::Knob(other, _) if other == *k))?;
                self.cell(column, row).1
            }
            _ => return None,
        };
        Some(((x - bar.x) / bar.w).clamp(0.0, 1.0))
    }

    fn ask(&mut self, command: SoundCommand) {
        self.base.emit(move |view| StripsAsked { view, command });
    }

    fn draw_bar(ui: &mut UiDrawContext, bar: Rect, along: f32, color: ember_core::Color) {
        let p = style::palette();
        ui.draw_background(bar, p.field);
        ui.draw_background(Rect::new(bar.x, bar.y, bar.w * along, bar.h), color);
        ui.draw_border(bar, 1.0, p.field_border);
    }
}

/// One row of the detail.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    Knob(Knob, f32),
    On(EffectKind),
    Off(EffectKind),
    Under(String),
}

editor_control!(Strips, "EditorSoundStrips");

impl Control for Strips {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        let Some(spot) = self.spot(pos) else { return };
        let detail = self.show.detail.name.clone();
        let strip = |i: usize| self.show.strips[i].name.clone();
        let command = match spot {
            Spot::Name(i) => SoundCommand::Select(strip(i)),
            Spot::Mute(i) => SoundCommand::Mute(strip(i)),
            Spot::Solo(i) => SoundCommand::Solo(strip(i)),
            Spot::Try(i) => SoundCommand::Audition(strip(i)),
            Spot::Toggle(kind) => SoundCommand::Toggle(detail, kind),
            Spot::Under(step) => SoundCommand::DuckUnder(detail, step),
            Spot::Volume(i) => {
                let name = strip(i);
                let along = self.along(&spot, pos.x).unwrap_or_default();
                self.held().drag = Some((spot, name, along));
                return;
            }
            Spot::Knob(_) => {
                let along = self.along(&spot, pos.x).unwrap_or_default();
                self.held().drag = Some((spot, detail, along));
                return;
            }
        };
        self.ask(command);
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        let spot = self.held().drag.as_ref().map(|d| d.0.clone());
        if let Some(along) = spot.and_then(|s| self.along(&s, pos.x))
            && let Some(drag) = &mut self.held().drag
        {
            drag.2 = along;
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, _pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        // Written once, when the bar is let go.
        let drag = self.held().drag.take();
        let Some((spot, name, along)) = drag else {
            return;
        };
        let knob = match spot {
            Spot::Volume(_) => Knob::Volume,
            Spot::Knob(k) => k,
            _ => return,
        };
        self.ask(SoundCommand::Set(name, knob, knob.at(along)));
    }

    fn on_mouse_wheel(&mut self, delta: f32) {
        let most = (self.show.strips.len() as f32 * ROW_H + 8.0 - self.rect().h).max(0.0);
        let ducks = if self.show.detail.duck.is_some() {
            6
        } else {
            4
        };
        let down = self.overflow_of(ducks);
        let mut held = self.held();
        held.scroll = (held.scroll - delta).clamp(0.0, most);
        held.down = (held.down - delta).clamp(0.0, down);
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let small = ui.theme().font_size_small;
        let left = self.left_w();
        let drag = self.held().drag.clone();
        ui.draw_background(r, p.scene_view);
        ui.draw_border(r, 1.0, p.line);
        ui.push_clip(r);
        ui.draw_background(Rect::new(r.x + left, r.y, 1.0, r.h), p.line);
        ui.push_clip(Rect::new(r.x, r.y, left, r.h));
        for (i, strip) in self.show.strips.iter().enumerate() {
            let [name, mute, solo, bar, try_] = self.strip_parts(i);
            let base = name.y + name.h - 4.0;
            if strip.name == self.show.detail.name {
                ui.draw_background(
                    Rect::new(r.x + 1.0, name.y - 1.0, left, ROW_H - 2.0),
                    p.field,
                );
            }
            let indent = 10.0 * strip.depth as f32;
            ui.draw_text(&strip.name, Vec2::new(name.x + indent, base), small, p.text);
            for (area, letter, on) in [(mute, "M", strip.muted), (solo, "S", strip.solo)] {
                ui.draw_background(area, if on { p.accent } else { p.chrome });
                ui.draw_border(area, 1.0, p.field_border);
                let color = if on { p.scene_view } else { p.text_muted };
                ui.draw_text(letter, Vec2::new(area.x + 5.0, base), small, color);
            }
            let volume = match &drag {
                Some((Spot::Volume(at), _, along)) if *at == i => *along,
                _ => strip.volume,
            };
            Self::draw_bar(ui, bar, volume, p.text_muted);
            // How loud it is now, under the volume.
            let lit = Rect::new(
                bar.x,
                bar.y + bar.h - 3.0,
                bar.w * strip.level.min(1.0),
                3.0,
            );
            ui.draw_background(lit, p.accent);
            if strip.tries {
                let (x, y) = (try_.x + 5.0, try_.y + 3.0);
                ui.render().draw_triangle(
                    Vec2::new(x, y),
                    Vec2::new(x + 9.0, y + (try_.h - 6.0) / 2.0),
                    Vec2::new(x, y + try_.h - 6.0),
                    p.text_secondary,
                );
            }
            ui.draw_text(
                &strip.sounding,
                Vec2::new(try_.x + try_.w + 8.0, base),
                small,
                p.accent,
            );
        }
        ui.pop_clip();
        for (column, row, label, what) in self.rows() {
            let (name, value) = self.cell(column, row);
            let base = name.y + name.h - 4.0;
            ui.draw_text(label, Vec2::new(name.x, base), small, p.text_secondary);
            match what {
                Row::Knob(knob, held) => {
                    let (along, shown) = match &drag {
                        Some((Spot::Knob(k), _, along)) if *k == knob => (*along, knob.at(*along)),
                        _ => (knob.along(held), held),
                    };
                    Self::draw_bar(ui, value, along, p.text_muted);
                    let at = Vec2::new(value.x + value.w + 6.0, base);
                    ui.draw_text(&knob.text(shown), at, small, p.text);
                    if matches!(knob, Knob::LowPass | Knob::HighPass) {
                        let off = self.off_box(row);
                        ui.draw_text("×", Vec2::new(off.x + 2.0, base), small, p.text_muted);
                    }
                }
                Row::On(_) | Row::Off(_) => {
                    let on = matches!(what, Row::On(_));
                    let button = Rect::new(value.x, value.y, 40.0, value.h);
                    ui.draw_background(button, if on { p.accent } else { p.chrome });
                    ui.draw_border(button, 1.0, p.field_border);
                    let color = if on { p.scene_view } else { p.text_muted };
                    let word = if on { "on" } else { "off" };
                    ui.draw_text(word, Vec2::new(button.x + 11.0, base), small, color);
                }
                Row::Under(group) => {
                    let text = format!("‹  {group}  ›");
                    ui.draw_text(&text, Vec2::new(value.x, base), small, p.text);
                }
            }
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(Strips);

/// The Sound tab's controls.
#[derive(Clone, Debug)]
pub struct SoundPanel {
    name: String,
    pub panel: NodeId,
    pub tabs: StripTabs,
    note: NodeId,
    pub hide: NodeId,
    pub quiet: NodeId,
    pub undo: NodeId,
    pub redo: NodeId,
    pub new_name: NodeId,
    pub strips: NodeId,
    shown: Option<SoundShow>,
}

impl ember_core::Object for SoundPanel {
    fn class_name() -> &'static str {
        "EditorSoundPanel"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl ember_scene::NodeName for SoundPanel {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl SoundPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let frame = dock_frame(tree, ui_root, BottomTab::Sound);
        let undo = head_button(tree, frame.actions, "Undo", "Take the last change back");
        let redo = head_button(tree, frame.actions, "Redo", "Do it again");
        let row = super::add(
            tree,
            frame.column,
            HBox::new()
                .with_spacing(style::space::XS)
                .with_min_size(Vec2::new(0.0, style::CONTROL_H)),
        );
        let new_name = super::add(
            tree,
            row,
            TextInput::new()
                .with_placeholder("New group")
                .with_min_size(Vec2::new(130.0, style::CONTROL_H)),
        );
        let quiet = super::add(
            tree,
            row,
            Button::new("Quiet")
                .flat()
                .with_tooltip("Play without its sound"),
        );
        let strips = super::add(tree, frame.column, Strips::new().expanding());
        let built = Self {
            name: "SoundPanel".into(),
            panel: frame.panel,
            tabs: frame.tabs,
            note: frame.note,
            hide: frame.hide,
            quiet,
            undo,
            redo,
            new_name,
            strips,
            shown: None,
        };
        built.place(tree, layout);
        built
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, layout.bottom_dock(), layout.window);
    }

    /// The head buttons' icons.
    pub fn set_icons(&self, tree: &mut NodeTree, sheet: IconSheet) {
        let buttons = [
            (self.undo, Icon::Undo),
            (self.redo, Icon::Redo),
            (self.hide, Icon::Close),
        ];
        head_icons(tree, sheet, &buttons);
    }

    /// Show `show`, while the tab is up (`None` hides it).
    pub fn sync(&mut self, ctx: &mut NodeContext, show: Option<&SoundShow>) {
        let tree = ctx.tree();
        set_visible(tree, self.panel, show.is_some());
        let Some(show) = show else {
            self.shown = None;
            return;
        };
        if self.shown.as_ref() == Some(show) {
            return;
        }
        super::set_label(tree, self.note, show.note.as_str());
        let quiet = if show.quiet { "● Quiet" } else { "Quiet" };
        super::set_button(tree, self.quiet, quiet);
        if let Some(s) = node_mut::<Strips>(tree, self.strips) {
            s.show = show.clone();
        }
        self.shown = Some(show.clone());
    }

    fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use SoundCommand as S;
        if button == self.hide {
            return Some(EditorCommand::ToggleDock(super::DockSide::Bottom));
        }
        if let Some(tab) = self.tabs.command(button) {
            return Some(tab);
        }
        [
            (self.quiet, S::Quiet),
            (self.undo, S::Undo),
            (self.redo, S::Redo),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| EditorCommand::Sound(c))
    }
}

impl ember_scene::Node for SoundPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        let send = |ctx: &mut NodeContext, command| {
            let sender = ctx.current_id();
            ctx.emit(super::CommandRequested { sender, command });
        };
        ctx.connect::<ButtonClicked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let command =
                node_mut::<SoundPanel>(ctx.tree(), me).and_then(|p| p.on_click(ev.button));
            if let Some(command) = command {
                send(ctx, command);
            }
        });
        ctx.connect::<TextSubmitted>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine =
                node_mut::<SoundPanel>(ctx.tree(), me).is_some_and(|p| p.new_name == ev.input);
            if !mine {
                return;
            }
            if let Some(f) = node_mut::<TextInput>(ctx.tree(), ev.input) {
                f.set_text("");
            }
            send(
                ctx,
                EditorCommand::Sound(SoundCommand::NewGroup(ev.text.clone())),
            );
        });
        ctx.connect::<StripsAsked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine = node_mut::<SoundPanel>(ctx.tree(), me).is_some_and(|p| p.strips == ev.view);
            if mine {
                send(ctx, EditorCommand::Sound(ev.command.clone()));
            }
        });
    }
}
