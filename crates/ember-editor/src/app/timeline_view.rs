//! The Timeline tab of the bottom dock (ADR-155): the keys of the
//! selected `AnimationPlayer`'s animations, on lanes against time.
//!
//! ```text
//!  [Output] … [Timeline]                      ▷ ● Record undo redo │ ×
//!  [Keys|States] [open ▾] ✎ +  [0.8 s] [Loop ▾]            [CubicOut ▾]
//!  ▣ Door · rotation  ◆━━━━━━━━(0.30)━━━━━━━━━━◆
//! ```

use super::atlas::editor_control;
use super::atoms::{SliderMoved, text_sized};
use super::machine_view::{
    GraphAsked, GraphCommand, GraphShow, StatesAsked, StatesMore, StatesPanel, show_options,
};
use super::molecules;
use super::shell_view::{StripTabs, dock_frame, head_button, head_icons};
use super::style::space;
use super::{BottomTab, EditorCommand, EditorLayout, node_mut, pin_panel, set_visible, style};
use crate::icons::{Icon, IconSheet, Picture};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

/// What the timeline is asked to do.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TimelineCommand {
    /// Put the playhead at this many seconds.
    Scrub(f32),
    PlayPause,
    /// The animation before (-1) or after (1).
    Step(i32),
    New(String),
    Length(String),
    Repeat,
    /// A key: its lane and its place on it.
    Select(usize, usize),
    Deselect,
    Move(usize, usize, f32),
    /// A key on a lane at a time, holding what the lane holds there.
    AddAt(usize, f32),
    Remove,
    /// The ease before (-1) or after (1) for the selected key.
    Ease(i32),
    Curve([f32; 4]),
    /// A key at the playhead: a script method, or a sound file.
    AddEvent(String),
    Undo,
    Redo,
    Record,
    /// The state machine view.
    Graph(GraphCommand),
    /// Show this animation.
    Pick(String),
    /// `Once`, `Loop` or `PingPong`.
    RepeatAs(String),
    /// The selected key's ease, by its name.
    EaseAs(String),
}

/// What the keys view shows that [`TimelineShow`] does not hold.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct KeysMore {
    pub animations: Vec<String>,
    pub eases: Vec<String>,
    /// Each lane's.
    pub icons: Vec<Picture>,
}

/// One lane.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lane {
    pub label: String,
    pub keys: Vec<f32>,
}

/// What the panel shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TimelineShow {
    pub animation: String,
    pub length: f32,
    pub repeat: String,
    pub ease: String,
    /// The selected key's ease, when it is a curve.
    pub curve: Option<[f32; 4]>,
    pub lanes: Vec<Lane>,
    pub time: f32,
    pub selected: Option<(usize, usize)>,
    pub playing: bool,
    pub recording: bool,
    /// Said in the empty lanes: why there is nothing to show.
    pub empty: String,
    pub note: String,
    /// The state view, when the tab shows it instead of the lanes.
    pub graph: Option<GraphShow>,
}

/// The lanes asked for something.
#[derive(Debug, Clone, PartialEq)]
pub struct LanesAsked {
    pub view: NodeId,
    pub command: TimelineCommand,
}

const RULER_H: f32 = 22.0;
const LANE_H: f32 = 24.0;
const LABEL_W: f32 = 200.0;
const LANE_ICON: f32 = 14.0;
/// About the playhead's pill.
const PILL_W: f32 = 38.0;
const EDGE: f32 = 20.0;
/// How near a key a click takes it.
const GRAB: f32 = 7.0;
const CURVE_SIDE: f32 = 96.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Playhead,
    /// A key, where it is being taken, and whether it has moved.
    Key(usize, usize, f32, bool),
    /// A handle of the curve: 0 or 1.
    Handle(usize),
}

#[derive(Debug, Default)]
struct Held {
    drag: Option<Drag>,
    scroll: f32,
    curve: Option<[f32; 4]>,
}

/// The lanes: a ruler, a row a track with its keys, the playhead, and the
/// curve of the selected key.
#[derive(Debug)]
pub struct Lanes {
    name: String,
    base: ControlBase,
    pub show: TimelineShow,
    /// Each lane's icon.
    icons: Vec<(IconImage, Color)>,
    held: Mutex<Held>,
}

impl Clone for Lanes {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
            icons: self.icons.clone(),
            held: Mutex::new(Held {
                drag: held.drag,
                scroll: held.scroll,
                curve: held.curve,
            }),
        }
    }
}

impl Lanes {
    fn new() -> Self {
        Self {
            name: "Lanes".into(),
            base: ControlBase::new(),
            show: TimelineShow::default(),
            icons: Vec::new(),
            held: Mutex::new(Held::default()),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the times run, left to right.
    fn span(&self) -> (f32, f32) {
        let r = self.rect();
        let left = r.x + LABEL_W + EDGE;
        (left, (r.x + r.w - EDGE - left).max(1.0))
    }

    /// The screen x of `time` seconds (tests click it).
    pub fn x_of(&self, time: f32) -> f32 {
        let (left, width) = self.span();
        left + width * (time / self.show.length.max(0.001)).clamp(0.0, 1.0)
    }

    fn time_at(&self, x: f32) -> f32 {
        let (left, width) = self.span();
        let t = ((x - left) / width).clamp(0.0, 1.0) * self.show.length;
        (t * 100.0).round() / 100.0
    }

    /// The screen y of the middle of lane `i`.
    pub fn lane_y(&self, i: usize) -> f32 {
        self.rect().y + RULER_H + LANE_H * (i as f32 + 0.5) - self.scroll()
    }

    /// How far the lanes are scrolled: another animation may have fewer.
    fn scroll(&self) -> f32 {
        let most = (self.show.lanes.len() as f32 * LANE_H + RULER_H - self.rect().h).max(0.0);
        self.held().scroll.clamp(0.0, most)
    }

    fn lane_at(&self, y: f32) -> Option<usize> {
        let below = y - self.rect().y - RULER_H + self.scroll();
        let i = (below / LANE_H).floor();
        (below >= 0.0 && (i as usize) < self.show.lanes.len()).then_some(i as usize)
    }

    fn key_at(&self, pos: Vec2) -> Option<(usize, usize)> {
        let lane = self.lane_at(pos.y)?;
        self.show.lanes[lane]
            .keys
            .iter()
            .enumerate()
            .map(|(k, &t)| (k, (self.x_of(t) - pos.x).abs()))
            .filter(|(_, d)| *d <= GRAB)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| (lane, k))
    }

    /// Lane `i` holds things that happen, not a value that moves.
    fn happens(&self, i: usize) -> bool {
        let label = &self.show.lanes[i].label;
        label == "Sounds" || label == "Calls" || label.ends_with(" · calls")
    }

    /// The box the curve is drawn and dragged in, while there is one.
    pub fn curve_box(&self) -> Option<Rect> {
        self.show.curve?;
        let r = self.rect();
        let side = CURVE_SIDE.min(r.h - RULER_H - 8.0);
        Some(Rect::new(
            r.x + r.w - side - 8.0,
            r.y + RULER_H + 4.0,
            side,
            side,
        ))
    }

    fn handle_point(area: Rect, x: f32, y: f32) -> Vec2 {
        Vec2::new(area.x + area.w * x, area.y + area.h * (1.0 - y))
    }

    fn ask(&mut self, command: TimelineCommand) {
        self.base.emit(move |view| LanesAsked { view, command });
    }
}

editor_control!(Lanes, "EditorTimelineLanes");

impl Control for Lanes {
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
        if let (Some(area), Some(c)) = (self.curve_box(), self.show.curve)
            && area.contains(pos)
        {
            let near = |i: usize| Self::handle_point(area, c[2 * i], c[2 * i + 1]).distance(pos);
            let which = usize::from(near(1) < near(0));
            let mut held = self.held();
            held.drag = Some(Drag::Handle(which));
            held.curve = Some(c);
            return;
        }
        if let Some((lane, key)) = self.key_at(pos) {
            let at = self.show.lanes[lane].keys[key];
            self.held().drag = Some(Drag::Key(lane, key, at, false));
            self.ask(TimelineCommand::Select(lane, key));
            return;
        }
        if pos.x >= self.rect().x + LABEL_W {
            self.held().drag = Some(Drag::Playhead);
            let t = self.time_at(pos.x);
            if pos.y >= self.rect().y + RULER_H {
                self.ask(TimelineCommand::Deselect);
            }
            self.ask(TimelineCommand::Scrub(t));
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        let t = self.time_at(pos.x);
        let drag = self.held().drag;
        match drag {
            Some(Drag::Playhead) if t != self.show.time => self.ask(TimelineCommand::Scrub(t)),
            Some(Drag::Key(lane, key, at, moved)) => {
                let from = self.show.lanes.get(lane).and_then(|l| l.keys.get(key));
                // A click is not a move.
                let moved = moved || from.is_some_and(|&f| (self.x_of(f) - pos.x).abs() > 3.0);
                let at = if moved { t } else { at };
                self.held().drag = Some(Drag::Key(lane, key, at, moved));
            }
            Some(Drag::Handle(i)) => {
                let Some(area) = self.curve_box() else { return };
                let x = ((pos.x - area.x) / area.w).clamp(0.0, 1.0);
                let y = ((area.y + area.h - pos.y) / area.h).clamp(-0.5, 1.5);
                let round = |v: f32| (v * 100.0).round() / 100.0;
                if let Some(c) = &mut self.held().curve {
                    c[2 * i] = round(x);
                    c[2 * i + 1] = round(y);
                }
            }
            _ => {}
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, _pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        let (drag, curve) = {
            let mut held = self.held();
            (held.drag.take(), held.curve.take())
        };
        match drag {
            Some(Drag::Key(lane, key, to, true)) => {
                self.ask(TimelineCommand::Move(lane, key, to));
            }
            Some(Drag::Handle(_)) => {
                if let Some(c) = curve {
                    self.ask(TimelineCommand::Curve(c));
                }
            }
            _ => {}
        }
    }

    fn on_double_click(&mut self, pos: Vec2) {
        if pos.x >= self.rect().x + LABEL_W
            && self.key_at(pos).is_none()
            && let Some(lane) = self.lane_at(pos.y)
        {
            let t = self.time_at(pos.x);
            self.ask(TimelineCommand::AddAt(lane, t));
        }
    }

    fn on_mouse_wheel(&mut self, delta: f32) {
        let most = (self.show.lanes.len() as f32 * LANE_H + RULER_H - self.rect().h).max(0.0);
        let now = self.scroll();
        self.held().scroll = (now - delta).clamp(0.0, most);
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let small = ui.theme().font_size_small;
        let size = ui.theme().font_size;
        ui.draw_background(r, p.scene_view);
        ui.push_clip(r);
        if self.show.lanes.is_empty() {
            let w = ui.render().measure_line(None, &self.show.empty, size).width;
            let room = Vec2::new(r.w - w, r.h + RULER_H) / 2.0;
            let at = Vec2::new(r.x + room.x.max(space::SM), r.y + room.y);
            text_sized(ui, FontRole::Body, &self.show.empty, at, size, p.text_muted);
        }
        let (drag, dragged_curve) = {
            let held = self.held();
            (held.drag, held.curve)
        };
        for (i, lane) in self.show.lanes.iter().enumerate() {
            let y = self.lane_y(i);
            if y + LANE_H / 2.0 < r.y + RULER_H || y - LANE_H / 2.0 > r.y + r.h {
                continue;
            }
            let (top, foot) = (y - LANE_H / 2.0, y + LANE_H / 2.0);
            ui.draw_background(Rect::new(r.x + LABEL_W, foot - 1.0, r.w, 1.0), p.line);
            let on = self.show.selected.is_some_and(|(l, _)| l == i);
            if on {
                let row = Rect::new(r.x + 2.0, top, LABEL_W - space::SM, LANE_H);
                ui.draw_background_rounded(row, p.radius_tab, p.selection);
            }
            let mut x = r.x + space::SM;
            if let Some((icon, tint)) = self.icons.get(i) {
                icon.draw(ui, Vec2::new(x + LANE_ICON / 2.0, y), LANE_ICON, *tint);
                x += LANE_ICON + space::SM;
            }
            let room = r.x + LABEL_W - 2.0 * space::SM - x;
            let label = molecules::cut(ui, FontRole::Body, &lane.label, size, room);
            let ink = if on { p.text_strong } else { p.text };
            text_sized(ui, FontRole::Body, &label, Vec2::new(x, y), size, ink);
            let at = |k: usize| match drag {
                Some(Drag::Key(l, held, to, true)) if (l, held) == (i, k) => to,
                _ => lane.keys[k],
            };
            let spots: Vec<f32> = (0..lane.keys.len()).map(|k| self.x_of(at(k))).collect();
            let (from, to) = spots
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            // Between the keys of a value it moves; a call only happens.
            if spots.len() > 1 && !self.happens(i) {
                molecules::paint_key_span(ui, from, to, y);
            }
            for (k, &x) in spots.iter().enumerate() {
                let on = self.show.selected == Some((i, k));
                molecules::paint_key(ui, Vec2::new(x, y), on);
            }
        }
        // The ruler over the lanes, so they scroll under it.
        ui.draw_background(Rect::new(r.x, r.y, r.w, RULER_H), p.dock);
        ui.draw_background(Rect::new(r.x, r.y + RULER_H - 1.0, r.w, 1.0), p.line);
        if self.show.length > 0.0 {
            let mono = ui.theme().font(FontRole::Mono);
            let step = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0]
                .into_iter()
                .find(|s| self.span().1 * s / self.show.length >= 48.0)
                .unwrap_or(60.0);
            let mid = r.y + RULER_H / 2.0;
            let decimals = if step < 0.1 || step == 0.25 { 2 } else { 1 };
            let x = self.x_of(self.show.time);
            for n in 0..=(self.show.length / step + 0.001) as usize {
                let t = n as f32 * step;
                let text = format!("{t:.decimals$}");
                let w = ui.render().measure_line(mono, &text, small).width;
                // Under the playhead's pill.
                if (self.x_of(t) - x).abs() < w / 2.0 + PILL_W / 2.0 {
                    continue;
                }
                let at = Vec2::new(self.x_of(t) - w / 2.0, mid);
                text_sized(ui, FontRole::Mono, &text, at, small, p.text_muted);
            }
            let (head, ink) = if self.show.recording {
                (p.error, p.dock)
            } else {
                (p.accent, p.accent_text)
            };
            if !self.show.lanes.is_empty() {
                ui.draw_background(Rect::new(x - 0.75, r.y, 1.5, r.h), head);
            }
            let text = format!("{:.2}", self.show.time);
            let w = ui.render().measure_line(mono, &text, small).width;
            let pill = Rect::new(x - w / 2.0 - 5.0, r.y + 2.0, w + 10.0, 18.0);
            ui.draw_background_rounded(pill, 5.0, head);
            text_sized(
                ui,
                FontRole::Mono,
                &text,
                Vec2::new(x - w / 2.0, mid),
                small,
                ink,
            );
        }
        if let (Some(area), Some(shown)) = (self.curve_box(), self.show.curve) {
            let c = dragged_curve.unwrap_or(shown);
            ui.draw_background(area, p.field);
            ui.draw_border(area, 1.0, p.field_border);
            let ease = ember_scene::animation::KeyEase::Curve(c[0], c[1], c[2], c[3]);
            let points: Vec<Vec2> = (0..=24)
                .map(|n| {
                    let t = n as f32 / 24.0;
                    Self::handle_point(area, t, ease.apply(t))
                })
                .collect();
            ui.draw_stroke(&points, 1.5, p.text);
            for (i, from) in [(0, (0.0, 0.0)), (1, (1.0, 1.0))] {
                let h = Self::handle_point(area, c[2 * i], c[2 * i + 1]);
                let a = Self::handle_point(area, from.0, from.1);
                ui.draw_stroke(&[a, h], 1.0, p.text_muted);
                ui.draw_background_rounded(
                    Rect::new(h.x - 4.0, h.y - 4.0, 8.0, 8.0),
                    4.0,
                    p.accent,
                );
            }
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(Lanes);

/// The state view's row.
#[derive(Clone, Copy, Debug)]
pub struct StateControls {
    pub previous: NodeId,
    pub machine: NodeId,
    pub next: NodeId,
    pub new_name: NodeId,
    pub animation_before: NodeId,
    pub animation: NodeId,
    pub animation_after: NodeId,
    pub speed: NodeId,
    pub start: NodeId,
    pub blend: NodeId,
    pub at_end: NodeId,
    pub when: NodeId,
    pub delete: NodeId,
}

/// The Timeline tab's controls.
#[derive(Clone, Debug)]
pub struct TimelinePanel {
    name: String,
    pub panel: NodeId,
    pub tabs: StripTabs,
    note: NodeId,
    pub hide: NodeId,
    pub record: NodeId,
    pub play: NodeId,
    pub undo: NodeId,
    pub redo: NodeId,
    pub previous: NodeId,
    pub animation: NodeId,
    pub next: NodeId,
    pub new_name: NodeId,
    pub length: NodeId,
    pub repeat: NodeId,
    pub ease_before: NodeId,
    pub ease: NodeId,
    pub ease_after: NodeId,
    pub event: NodeId,
    pub lanes: NodeId,
    /// Keys or states.
    pub mode: NodeId,
    pub graph: NodeId,
    pub states: StateControls,
    /// The keys row shows the animation's name to change, and Delete.
    editing: bool,
    edit: NodeId,
    rename: NodeId,
    delete: NodeId,
    add_animation: NodeId,
    /// A new animation is being named.
    naming: bool,
    /// The new animation's field takes the keys once it shows.
    focus_name: bool,
    states_view: StatesPanel,
    shown: Option<TimelineShow>,
    more: KeysMore,
    sheet: Option<IconSheet>,
}

impl ember_core::Object for TimelinePanel {
    fn class_name() -> &'static str {
        "EditorTimelinePanel"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl ember_scene::NodeName for TimelinePanel {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

pub fn timeline_rect(layout: &EditorLayout) -> Rect {
    layout.bottom_dock()
}

impl TimelinePanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let frame = dock_frame(tree, ui_root, BottomTab::Timeline);
        let play = head_button(
            tree,
            frame.actions,
            "Play",
            "Play the animation in the scene view",
        );
        let record = add(
            tree,
            frame.actions,
            Button::new("● Record")
                .flat()
                .with_text_color(style::palette().error)
                .with_tooltip("Record: key what you change in the scene"),
        );
        let undo = head_button(
            tree,
            frame.actions,
            "Undo",
            "Take the last change to the file back",
        );
        let redo = head_button(tree, frame.actions, "Redo", "Do it again");
        let row = add(
            tree,
            frame.column,
            HBox::new()
                .with_spacing(space::XS)
                .collapsing_hidden()
                .with_min_size(Vec2::new(0.0, style::CONTROL_H)),
        );
        let field = |tree: &mut NodeTree, hint: &str, width: f32| {
            add(
                tree,
                row,
                TextInput::new()
                    .with_placeholder(hint)
                    .with_min_size(Vec2::new(width, style::CONTROL_H)),
            )
        };
        let picker = |tree: &mut NodeTree, tip: &str, width: f32| {
            add(
                tree,
                row,
                OptionButton::new(Vec::<String>::new(), None)
                    .shrinking()
                    .with_tooltip(tip)
                    .with_min_size(Vec2::new(width, style::CONTROL_H)),
            )
        };
        let mode = add(tree, row, Segmented::new(["Keys", "States"], 0));
        let animation = picker(tree, "The animation shown", 84.0);
        let rename = field(tree, "Name", 104.0);
        let delete = add(
            tree,
            row,
            Button::new("Delete")
                .with_style(ButtonStyle::Accent)
                .with_tint(style::palette().danger_bg)
                .with_text_color(style::palette().error)
                .with_tooltip("Take this animation out of the file"),
        );
        let edit = head_button(tree, row, "Edit", "Rename or delete this animation");
        let add_animation = head_button(tree, row, "+", "New animation");
        let new_name = field(tree, "New animation", 104.0);
        let length = add(
            tree,
            row,
            TextInput::new()
                .with_suffix("s")
                .with_tooltip("How long the animation is, in seconds")
                .with_min_size(Vec2::new(48.0, style::CONTROL_H)),
        );
        let repeat = picker(tree, "At its end: stop, start again, or go back", 88.0);
        if let Some(o) = node_mut::<OptionButton>(tree, repeat) {
            o.set_options(["Once", "Loop", "PingPong"].map(String::from).to_vec());
        }
        style::spacer(tree, row);
        let ease = picker(tree, "How the selected key moves to the next", 104.0);
        let event = add(
            tree,
            row,
            TextInput::new()
                .with_placeholder("Call or sound")
                .with_tooltip("At the playhead: a script's method, or a sound file")
                .with_min_size(Vec2::new(104.0, style::CONTROL_H)),
        );
        let lanes = add(tree, frame.column, Lanes::new().expanding());
        let states_view = StatesPanel::build(tree, ui_root);
        let built = Self {
            name: "TimelinePanel".into(),
            panel: frame.panel,
            tabs: frame.tabs,
            note: frame.note,
            hide: frame.hide,
            record,
            play,
            undo,
            redo,
            previous: animation,
            animation,
            next: animation,
            new_name,
            length,
            repeat,
            ease_before: ease,
            ease,
            ease_after: ease,
            event,
            lanes,
            mode,
            graph: states_view.graph,
            states: states_view.controls,
            editing: false,
            edit,
            rename,
            delete,
            add_animation,
            naming: false,
            focus_name: false,
            states_view,
            shown: None,
            more: KeysMore::default(),
            sheet: None,
        };
        built.place(tree, layout);
        built
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        let rect = timeline_rect(layout);
        pin_panel(tree, self.panel, rect, layout.window);
        // A narrow dock still holds the whole row.
        let narrow = rect.w < 560.0;
        if let Some(f) = node_mut::<TextInput>(tree, self.event) {
            f.placeholder = if narrow { "Call" } else { "Call or sound" }.into();
            f.base_mut().min_size.x = if narrow { 52.0 } else { 104.0 };
        }
        if let Some(o) = node_mut::<OptionButton>(tree, self.ease) {
            o.base_mut().min_size.x = if narrow { 72.0 } else { 104.0 };
        }
        self.states_view.place(tree, layout);
    }

    /// The head buttons' icons.
    pub fn set_icons(&mut self, tree: &mut NodeTree, sheet: IconSheet) {
        let buttons = [
            (self.play, Icon::Play),
            (self.undo, Icon::Undo),
            (self.redo, Icon::Redo),
            (self.hide, Icon::Close),
            (self.edit, Icon::Rename),
            (self.add_animation, Icon::Plus),
        ];
        head_icons(tree, sheet, &buttons);
        self.states_view.set_icons(tree, sheet);
        self.sheet = Some(sheet);
    }

    /// The fields and buttons that rename, delete and reorder, by what
    /// they do: for tests and editor demos.
    pub fn control(&self, name: &str) -> Option<NodeId> {
        Some(match name {
            "edit" => self.edit,
            "rename" => self.rename,
            "delete" => self.delete,
            "state_name" => self.states_view.state_name,
            "earlier" => self.states_view.earlier,
            "later" => self.states_view.later,
            "states_mode" => self.states_view.mode,
            _ => return None,
        })
    }

    /// What [`sync`](Self::sync) shows beside its `show`: before it, each
    /// frame.
    pub(super) fn show_more(
        &mut self,
        ctx: &mut NodeContext,
        graph: Option<&GraphShow>,
        states: &StatesMore,
        keys: KeysMore,
    ) {
        self.states_view.sync(ctx, graph, states);
        if self.more != keys {
            self.more = keys;
            self.shown = None;
        }
    }

    /// Show `show`, while the tab is up (`None` hides it).
    pub fn sync(&mut self, ctx: &mut NodeContext, show: Option<&TimelineShow>) {
        let tree = ctx.tree();
        set_visible(tree, self.panel, show.is_some());
        let Some(show) = show else {
            self.shown = None;
            return;
        };
        if self.shown.as_ref() == Some(show) {
            return;
        }
        let keys = show.graph.is_none();
        super::set_label(tree, self.note, if keys { show.note.as_str() } else { "" });
        show_options(tree, self.animation, &self.more.animations, &show.animation);
        show_options(tree, self.ease, &self.more.eases, &show.ease);
        if let Some(o) = node_mut::<OptionButton>(tree, self.repeat) {
            let at = o.options().iter().position(|r| *r == show.repeat);
            o.set_selected(at);
        }
        if let Some(s) = node_mut::<Segmented>(tree, self.mode) {
            s.set_selected(0);
        }
        if let Some(sheet) = self.sheet {
            let icon = if show.playing {
                Icon::Pause
            } else {
                Icon::Play
            };
            head_icons(tree, sheet, &[(self.play, icon)]);
        }
        if let Some(b) = node_mut::<Button>(tree, self.record) {
            b.set_text(if show.recording {
                "● Recording"
            } else {
                "● Record"
            });
            b.set_selected(show.recording);
        }
        let some = !show.animation.is_empty();
        // Rename and Delete take the place of the rest.
        let editing = self.editing && some;
        let eased = show.ease != "No key";
        let rest = some && !editing;
        for (id, on) in [
            (self.animation, rest),
            (self.edit, some),
            (self.add_animation, rest),
            // The first animation has only a name to be given.
            (self.new_name, !some || (rest && self.naming)),
            (self.rename, editing),
            (self.delete, editing),
            (self.play, rest),
            (self.record, rest),
            (self.length, rest),
            (self.repeat, rest),
            (self.ease, rest && eased),
            (self.event, rest && !eased),
        ] {
            set_visible(tree, id, keys && on);
        }
        if std::mem::take(&mut self.focus_name) {
            let mut at = tree.parent(self.new_name);
            while let Some(id) = at {
                if let Some(r) = node_mut::<UiRoot>(tree, id) {
                    r.request_focus(Some(self.new_name));
                    break;
                }
                at = tree.parent(id);
            }
        }
        set_visible(tree, self.lanes, keys);
        set_visible(tree, self.mode, keys);
        // Typed text stays until the value it stands for changes.
        let before = self.shown.as_ref();
        let renamed = before.is_none_or(|s| s.animation != show.animation);
        if renamed && let Some(f) = node_mut::<TextInput>(tree, self.rename) {
            f.set_text(show.animation.as_str());
        }
        if (renamed || before.is_some_and(|s| s.length != show.length))
            && let Some(f) = node_mut::<TextInput>(tree, self.length)
        {
            f.set_text(format!("{}", show.length));
        }
        let icons = self.sheet.map_or_else(Vec::new, |sheet| {
            let tint = |i: &Picture| i.kind().map_or(style::palette().text_muted, |k| k.color());
            let all = self.more.icons.iter();
            all.map(|i| (sheet.picture(*i), tint(i))).collect()
        });
        if let Some(l) = node_mut::<Lanes>(tree, self.lanes) {
            l.show = show.clone();
            l.icons = icons;
        }
        self.shown = Some(show.clone());
    }

    fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use TimelineCommand as T;
        if button == self.hide {
            return Some(EditorCommand::ToggleDock(super::DockSide::Bottom));
        }
        if let Some(tab) = self.tabs.command(button) {
            return Some(tab);
        }
        [
            (self.record, T::Record),
            (self.play, T::PlayPause),
            (self.undo, T::Undo),
            (self.redo, T::Redo),
            (self.delete, T::Graph(GraphCommand::DeleteAnimation)),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| EditorCommand::Timeline(c))
    }
}

fn add(tree: &mut NodeTree, parent: NodeId, node: impl ember_scene::Node) -> NodeId {
    super::add(tree, parent, node)
}

impl ember_scene::Node for TimelinePanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        let send = |ctx: &mut NodeContext, command| {
            let sender = ctx.current_id();
            ctx.emit(super::CommandRequested { sender, command });
        };
        ctx.connect::<ButtonClicked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut p) = node_mut::<TimelinePanel>(ctx.tree(), me).cloned() else {
                return;
            };
            let command = if ev.button == p.edit || ev.button == p.add_animation {
                if ev.button == p.edit {
                    p.editing = !p.editing;
                } else {
                    p.naming = !p.naming;
                    p.focus_name = p.naming;
                }
                // Shown again with the change.
                p.shown = None;
                None
            } else {
                p.states_view
                    .on_click(ctx.tree(), ev.button)
                    .map(|asked| match asked {
                        StatesAsked::Graph(c) => TimelineCommand::Graph(c),
                        StatesAsked::Undo => TimelineCommand::Undo,
                        StatesAsked::Redo => TimelineCommand::Redo,
                        StatesAsked::Remove => TimelineCommand::Remove,
                    })
                    .map(EditorCommand::Timeline)
                    .or_else(|| p.on_click(ev.button))
            };
            if let Some(slot) = node_mut::<TimelinePanel>(ctx.tree(), me) {
                *slot = p;
            }
            if let Some(command) = command {
                send(ctx, command);
            }
        });
        ctx.connect::<TextSubmitted>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut p) = node_mut::<TimelinePanel>(ctx.tree(), me).cloned() else {
                return;
            };
            let text = ev.text.clone();
            let command = if ev.input == p.new_name {
                p.naming = false;
                p.shown = None;
                Some(TimelineCommand::New(text))
            } else if ev.input == p.length {
                Some(TimelineCommand::Length(text))
            } else if ev.input == p.event {
                Some(TimelineCommand::AddEvent(text))
            } else if ev.input == p.rename {
                Some(TimelineCommand::Graph(GraphCommand::RenameAnimation(text)))
            } else {
                p.states_view
                    .on_text(ctx.tree(), ev.input, &text)
                    .map(TimelineCommand::Graph)
            };
            // A new name is taken; a value stays to be seen.
            if (ev.input == p.new_name || ev.input == p.event)
                && let Some(f) = node_mut::<TextInput>(ctx.tree(), ev.input)
            {
                f.set_text("");
            }
            if let Some(slot) = node_mut::<TimelinePanel>(ctx.tree(), me) {
                *slot = p;
            }
            let Some(command) = command else { return };
            send(ctx, EditorCommand::Timeline(command));
        });
        ctx.connect::<OptionPicked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let command = node_mut::<TimelinePanel>(ctx.tree(), me).and_then(|p| {
                let text = || ev.text.clone();
                if ev.control == p.animation {
                    Some(TimelineCommand::Pick(text()))
                } else if ev.control == p.repeat {
                    Some(TimelineCommand::RepeatAs(text()))
                } else if ev.control == p.ease {
                    Some(TimelineCommand::EaseAs(text()))
                } else {
                    let asked = p.states_view.on_pick(ev.control, ev.index, &ev.text);
                    asked.map(TimelineCommand::Graph)
                }
            });
            if let Some(command) = command {
                send(ctx, EditorCommand::Timeline(command));
            }
        });
        ctx.connect::<SegmentPicked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine = node_mut::<TimelinePanel>(ctx.tree(), me)
                .is_some_and(|p| ev.control == p.mode || ev.control == p.states_view.mode);
            if mine {
                let command = TimelineCommand::Graph(GraphCommand::Toggle);
                send(ctx, EditorCommand::Timeline(command));
            }
        });
        ctx.connect::<Toggled>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let command = node_mut::<TimelinePanel>(ctx.tree(), me)
                .and_then(|p| p.states_view.on_switch(ev.switch));
            if let Some(command) = command {
                send(
                    ctx,
                    EditorCommand::Timeline(TimelineCommand::Graph(command)),
                );
            }
        });
        ctx.connect::<SliderMoved>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let Some(p) = node_mut::<TimelinePanel>(ctx.tree(), me).cloned() else {
                return;
            };
            if let Some(command) = p.states_view.on_slide(ctx.tree(), ev) {
                send(
                    ctx,
                    EditorCommand::Timeline(TimelineCommand::Graph(command)),
                );
            }
        });
        ctx.connect::<GraphAsked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine =
                node_mut::<TimelinePanel>(ctx.tree(), me).is_some_and(|p| p.graph == ev.view);
            if mine {
                let command = TimelineCommand::Graph(ev.command.clone());
                send(ctx, EditorCommand::Timeline(command));
            }
        });
        ctx.connect::<LanesAsked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine =
                node_mut::<TimelinePanel>(ctx.tree(), me).is_some_and(|p| p.lanes == ev.view);
            if mine {
                send(ctx, EditorCommand::Timeline(ev.command.clone()));
            }
        });
    }
}
