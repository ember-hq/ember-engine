//! The Timeline tab of the bottom dock (ADR-155): the keys of the
//! selected `AnimationPlayer`'s animations, on lanes against time.
//!
//! ```text
//!  [Output] … [Timeline]                    Record  Play  Undo  Redo │ ×
//!  ‹ open ›  [new…]  Length [0.8]  Once  ‹ CubicOut ›  [method or sound…]
//!  ┌──────────────┬ 0 ─────── 0.2 ─────── 0.4 ─────── 0.6 ─────── 0.8 ┐
//!  │Door · rotation│ ◆                    ┃                        ◆ │
//! ```

use super::atlas::editor_control;
use super::machine_view::{Graph, GraphAsked, GraphCommand, GraphShow, Picked};
use super::shell_view::{StripTabs, dock_frame, head_button, head_icons};
use super::{BottomTab, EditorCommand, EditorLayout, node_mut, pin_panel, set_visible, style};
use crate::icons::{Icon, IconSheet};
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

const RULER_H: f32 = 20.0;
const LANE_H: f32 = 22.0;
const LABEL_W: f32 = 190.0;
const EDGE: f32 = 12.0;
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
    held: Mutex<Held>,
}

impl Clone for Lanes {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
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
        self.rect().y + RULER_H + LANE_H * (i as f32 + 0.5) - self.held().scroll
    }

    fn lane_at(&self, y: f32) -> Option<usize> {
        let below = y - self.rect().y - RULER_H + self.held().scroll;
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
        let mut held = self.held();
        held.scroll = (held.scroll - delta).clamp(0.0, most);
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let small = ui.theme().font_size_small;
        ui.draw_background(r, p.scene_view);
        ui.draw_border(r, 1.0, p.line);
        ui.push_clip(r);
        if self.show.lanes.is_empty() {
            let at = Vec2::new(r.x + 12.0, r.y + RULER_H + 20.0);
            ui.draw_text(&self.show.empty, at, small + 1.0, p.text_muted);
        }
        let (drag, dragged_curve) = {
            let held = self.held();
            (held.drag, held.curve)
        };
        for (i, lane) in self.show.lanes.iter().enumerate() {
            let y = self.lane_y(i);
            if y + LANE_H / 2.0 < r.y + RULER_H {
                continue;
            }
            let line = Rect::new(r.x, y + LANE_H / 2.0 - 1.0, r.w, 1.0);
            ui.draw_background(line, p.line);
            ui.push_clip(Rect::new(r.x, y - LANE_H / 2.0, LABEL_W, LANE_H));
            ui.draw_text(
                &lane.label,
                Vec2::new(r.x + 8.0, y + 4.0),
                small,
                p.text_secondary,
            );
            ui.pop_clip();
            for (k, &t) in lane.keys.iter().enumerate() {
                let t = match drag {
                    Some(Drag::Key(l, held, to, true)) if (l, held) == (i, k) => to,
                    _ => t,
                };
                let c = Vec2::new(self.x_of(t), y);
                let on = self.show.selected == Some((i, k));
                let (size, color) = if on {
                    (6.0, p.accent)
                } else {
                    (5.0, p.text_secondary)
                };
                let (up, down) = (c - Vec2::new(0.0, size), c + Vec2::new(0.0, size));
                let (left, right) = (c - Vec2::new(size, 0.0), c + Vec2::new(size, 0.0));
                ui.render().draw_triangle(up, right, down, color);
                ui.render().draw_triangle(up, down, left, color);
            }
        }
        // The ruler over the lanes, so they scroll under it.
        ui.draw_background(Rect::new(r.x, r.y, r.w, RULER_H), p.chrome);
        ui.draw_background(Rect::new(r.x + LABEL_W, r.y, 1.0, r.h), p.line);
        if self.show.length > 0.0 {
            let step = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0]
                .into_iter()
                .find(|s| self.span().1 * s / self.show.length >= 48.0)
                .unwrap_or(60.0);
            for n in 0..=(self.show.length / step + 0.001) as usize {
                let t = n as f32 * step;
                let x = self.x_of(t);
                ui.draw_background(Rect::new(x, r.y + RULER_H - 5.0, 1.0, 5.0), p.text_muted);
                let text = format!("{}", (t * 100.0).round() / 100.0);
                ui.draw_text(&text, Vec2::new(x + 3.0, r.y + 13.0), small, p.text_muted);
            }
            let x = self.x_of(self.show.time);
            let head = if self.show.recording {
                p.error
            } else {
                p.accent
            };
            ui.draw_background(Rect::new(x - 0.5, r.y, 1.5, r.h), head);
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
    state_name: NodeId,
    earlier: NodeId,
    place: NodeId,
    later: NodeId,
    shown: Option<TimelineShow>,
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
        let record = head_button(
            tree,
            frame.actions,
            "Rec",
            "Record: key what you change in the scene",
        );
        let play = head_button(
            tree,
            frame.actions,
            "Play",
            "Play the animation in the scene view",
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
                .with_spacing(style::space::XS)
                .collapsing_hidden()
                .with_min_size(Vec2::new(0.0, style::CONTROL_H)),
        );
        let small = |tree: &mut NodeTree, text: &str, tip: &str| {
            add(tree, row, Button::new(text).flat().with_tooltip(tip))
        };
        let mode = small(tree, "States", "The state machines, or the keys");
        let previous = small(tree, "‹", "The animation before");
        let animation = add(
            tree,
            row,
            Label::new("").with_min_size(Vec2::new(56.0, 0.0)),
        );
        let next = small(tree, "›", "The animation after");
        let field = |tree: &mut NodeTree, hint: &str, width: f32| {
            add(
                tree,
                row,
                TextInput::new()
                    .with_placeholder(hint)
                    .with_min_size(Vec2::new(width, style::CONTROL_H)),
            )
        };
        let new_name = field(tree, "New animation", 104.0);
        let length = field(tree, "Seconds", 44.0);
        let repeat = small(tree, "Once", "Once, Loop or PingPong");
        let ease_before = small(tree, "‹", "The ease before");
        let ease = add(
            tree,
            row,
            Label::new("").with_min_size(Vec2::new(78.0, 0.0)),
        );
        let ease_after = small(tree, "›", "The ease after");
        let event = field(tree, "Method or sound", 130.0);
        let edit = small(tree, "Edit", "Rename or delete this animation");
        let rename = field(tree, "Name", 96.0);
        let delete = small(tree, "Delete", "Take this animation out of the file");
        let state_name = field(tree, "Name", 72.0);
        let earlier = small(tree, "‹", "Looked at earlier");
        let place = add(tree, row, Label::new(""));
        let later = small(tree, "›", "Looked at later");
        let states = {
            let previous = small(tree, "‹", "The machine before");
            let machine = add(
                tree,
                row,
                Label::new("").with_min_size(Vec2::new(48.0, 0.0)),
            );
            let next = small(tree, "›", "The machine after");
            let new_name = field(tree, "New machine", 96.0);
            let animation_before = small(tree, "‹", "The animation before");
            let animation = add(
                tree,
                row,
                Label::new("").with_min_size(Vec2::new(48.0, 0.0)),
            );
            let animation_after = small(tree, "›", "The animation after");
            let speed = field(tree, "Speed", 40.0);
            let start = small(tree, "Start", "Begin in this state");
            let blend = field(tree, "Blend", 40.0);
            let at_end = small(tree, "At end", "Wait for the animation to end");
            let when = field(tree, "speed > 10, jump", 130.0);
            let delete = small(tree, "Delete", "Take it out (Delete)");
            StateControls {
                previous,
                machine,
                next,
                new_name,
                animation_before,
                animation,
                animation_after,
                speed,
                start,
                blend,
                at_end,
                when,
                delete,
            }
        };
        let lanes = add(tree, frame.column, Lanes::new().expanding());
        let graph = add(tree, frame.column, Graph::new().expanding());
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
            previous,
            animation,
            next,
            new_name,
            length,
            repeat,
            ease_before,
            ease,
            ease_after,
            event,
            lanes,
            mode,
            graph,
            states,
            editing: false,
            edit,
            rename,
            delete,
            state_name,
            earlier,
            place,
            later,
            shown: None,
            sheet: None,
        };
        built.place(tree, layout);
        built
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, timeline_rect(layout), layout.window);
    }

    /// The head buttons' icons.
    pub fn set_icons(&mut self, tree: &mut NodeTree, sheet: IconSheet) {
        let buttons = [
            (self.play, Icon::Play),
            (self.undo, Icon::Undo),
            (self.redo, Icon::Redo),
            (self.hide, Icon::Close),
        ];
        head_icons(tree, sheet, &buttons);
        self.sheet = Some(sheet);
    }

    /// Show `show`, while the tab is up (`None` hides it).
    /// The fields and buttons that rename, delete and reorder, by what
    /// they do: for tests and editor demos.
    pub fn control(&self, name: &str) -> Option<NodeId> {
        Some(match name {
            "edit" => self.edit,
            "rename" => self.rename,
            "delete" => self.delete,
            "state_name" => self.state_name,
            "earlier" => self.earlier,
            "later" => self.later,
            _ => return None,
        })
    }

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
        super::set_label(tree, self.note, show.note.as_str());
        super::set_label(tree, self.animation, show.animation.as_str());
        super::set_label(tree, self.ease, show.ease.as_str());
        super::set_button(tree, self.repeat, show.repeat.as_str());
        if let Some(sheet) = self.sheet {
            let icon = if show.playing {
                Icon::Pause
            } else {
                Icon::Play
            };
            head_icons(tree, sheet, &[(self.play, icon)]);
        }
        let record = if show.recording { "● Rec" } else { "Rec" };
        super::set_button(tree, self.record, record);
        let keys = show.graph.is_none();
        let eased = keys && show.ease != "No key";
        for id in [self.ease_before, self.ease, self.ease_after] {
            set_visible(tree, id, eased);
        }
        set_visible(tree, self.event, keys && !eased);
        for id in [
            self.previous,
            self.animation,
            self.next,
            self.new_name,
            self.length,
            self.repeat,
            self.lanes,
            self.record,
            self.play,
        ] {
            set_visible(tree, id, keys);
        }
        super::set_button(tree, self.mode, if keys { "States" } else { "Keys" });
        self.sync_states(tree, show.graph.as_ref());
        // The animation's name and Delete, in place of what a new one takes.
        let editing = keys && self.editing && !show.animation.is_empty();
        set_visible(tree, self.edit, keys && !show.animation.is_empty());
        super::set_button(tree, self.edit, if editing { "Done" } else { "Edit" });
        for id in [self.rename, self.delete] {
            set_visible(tree, id, editing);
        }
        if editing {
            for id in [
                self.new_name,
                self.length,
                self.repeat,
                self.ease_before,
                self.ease,
                self.ease_after,
                self.event,
            ] {
                set_visible(tree, id, false);
            }
            let stale = self
                .shown
                .as_ref()
                .is_none_or(|s| s.animation != show.animation);
            if stale && let Some(f) = node_mut::<TextInput>(tree, self.rename) {
                f.set_text(show.animation.as_str());
            }
        }
        // Typed text stays until the value it stands for changes.
        let stale = self
            .shown
            .as_ref()
            .is_none_or(|s| s.length != show.length || s.animation != show.animation);
        if stale && let Some(f) = node_mut::<TextInput>(tree, self.length) {
            f.set_text(format!("{}", show.length));
        }
        if let Some(l) = node_mut::<Lanes>(tree, self.lanes) {
            l.show = show.clone();
        }
        self.shown = Some(show.clone());
    }

    /// The state view and its row: what is there for what is selected.
    fn sync_states(&self, tree: &mut NodeTree, graph: Option<&GraphShow>) {
        let c = self.states;
        let on = graph.is_some();
        let picked = graph.and_then(|g| g.picked.as_ref());
        let state = graph.zip(picked).and_then(|(g, p)| match p {
            Picked::State(s) => g.states.iter().find(|b| b.name == *s),
            Picked::Transition(_) => None,
        });
        let arrow = graph.zip(picked).and_then(|(g, p)| match p {
            Picked::Transition(i) => g.arrows.get(*i),
            Picked::State(_) => None,
        });
        set_visible(tree, self.graph, on);
        // Room for what is selected: one machine at a time is enough then.
        for id in [c.previous, c.machine, c.next] {
            set_visible(tree, id, on && picked.is_none());
        }
        set_visible(tree, self.state_name, state.is_some());
        for id in [self.earlier, self.place, self.later] {
            set_visible(tree, id, arrow.is_some());
        }
        if let (Some(g), Some(Picked::Transition(i))) = (graph, picked) {
            let place = format!("{} of {}", i + 1, g.arrows.len());
            super::set_label(tree, self.place, place.as_str());
        }
        set_visible(tree, c.new_name, on && picked.is_none());
        for id in [
            c.animation_before,
            c.animation,
            c.animation_after,
            c.speed,
            c.start,
        ] {
            set_visible(tree, id, state.is_some());
        }
        for id in [c.blend, c.at_end, c.when] {
            set_visible(tree, id, arrow.is_some());
        }
        set_visible(tree, c.delete, picked.is_some());
        let Some(graph) = graph else { return };
        super::set_label(tree, c.machine, graph.machine.as_str());
        // Typed text stays until what it stands for changes.
        let stale = self
            .shown
            .as_ref()
            .and_then(|s| s.graph.as_ref())
            .is_none_or(|g| {
                g.picked != graph.picked || g.states != graph.states || g.arrows != graph.arrows
            });
        if let Some(s) = state {
            super::set_label(tree, c.animation, s.animation.as_str());
            if stale && let Some(f) = node_mut::<TextInput>(tree, self.state_name) {
                f.set_text(s.name.as_str());
            }
            if stale && let Some(f) = node_mut::<TextInput>(tree, c.speed) {
                f.set_text(format!("{}", s.speed));
            }
        }
        if let Some(a) = arrow {
            let waits = if a.at_end { "● At end" } else { "At end" };
            super::set_button(tree, c.at_end, waits);
            if stale {
                if let Some(f) = node_mut::<TextInput>(tree, c.blend) {
                    f.set_text(format!("{}", a.blend));
                }
                if let Some(f) = node_mut::<TextInput>(tree, c.when) {
                    f.set_text(a.when.as_str());
                }
            }
        }
        if let Some(g) = node_mut::<Graph>(tree, self.graph) {
            g.show = graph.clone();
        }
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
            (self.previous, T::Step(-1)),
            (self.next, T::Step(1)),
            (self.repeat, T::Repeat),
            (self.ease_before, T::Ease(-1)),
            (self.ease_after, T::Ease(1)),
            (self.mode, T::Graph(GraphCommand::Toggle)),
            (self.states.previous, T::Graph(GraphCommand::Step(-1))),
            (self.states.next, T::Graph(GraphCommand::Step(1))),
            (
                self.states.animation_before,
                T::Graph(GraphCommand::Animation(-1)),
            ),
            (
                self.states.animation_after,
                T::Graph(GraphCommand::Animation(1)),
            ),
            (self.states.start, T::Graph(GraphCommand::Start)),
            (self.states.at_end, T::Graph(GraphCommand::AtEnd)),
            (self.states.delete, T::Remove),
            (self.delete, T::Graph(GraphCommand::DeleteAnimation)),
            (self.earlier, T::Graph(GraphCommand::Order(-1))),
            (self.later, T::Graph(GraphCommand::Order(1))),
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
            let command = node_mut::<TimelinePanel>(ctx.tree(), me).and_then(|p| {
                if ev.button == p.edit {
                    p.editing = !p.editing;
                    // Shown again with the change.
                    let shown = p.shown.take();
                    return shown.map(|s| EditorCommand::Timeline(TimelineCommand::Scrub(s.time)));
                }
                p.on_click(ev.button)
            });
            if let Some(command) = command {
                send(ctx, command);
            }
        });
        ctx.connect::<TextSubmitted>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let Some(p) = node_mut::<TimelinePanel>(ctx.tree(), me) else {
                return;
            };
            let command = if ev.input == p.new_name {
                TimelineCommand::New(ev.text.clone())
            } else if ev.input == p.length {
                TimelineCommand::Length(ev.text.clone())
            } else if ev.input == p.event {
                TimelineCommand::AddEvent(ev.text.clone())
            } else if ev.input == p.rename {
                TimelineCommand::Graph(GraphCommand::RenameAnimation(ev.text.clone()))
            } else if ev.input == p.state_name {
                TimelineCommand::Graph(GraphCommand::RenameState(ev.text.clone()))
            } else if ev.input == p.states.new_name {
                TimelineCommand::Graph(GraphCommand::New(ev.text.clone()))
            } else if ev.input == p.states.speed {
                TimelineCommand::Graph(GraphCommand::Speed(ev.text.clone()))
            } else if ev.input == p.states.blend {
                TimelineCommand::Graph(GraphCommand::Blend(ev.text.clone()))
            } else if ev.input == p.states.when {
                TimelineCommand::Graph(GraphCommand::When(ev.text.clone()))
            } else {
                return;
            };
            // A new name is taken; a value stays to be seen.
            if matches!(
                command,
                TimelineCommand::New(_)
                    | TimelineCommand::AddEvent(_)
                    | TimelineCommand::Graph(GraphCommand::New(_))
            ) && let Some(f) = node_mut::<TextInput>(ctx.tree(), ev.input)
            {
                f.set_text("");
            }
            send(ctx, EditorCommand::Timeline(command));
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
