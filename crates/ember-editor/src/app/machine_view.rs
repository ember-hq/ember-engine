//! The state machine view of the Timeline tab (ADR-155): states as boxes,
//! transitions as arrows between them. It takes the whole centre, with
//! what is selected in the right dock, or stays in the bottom dock to
//! leave the game in sight.
//!
//! ```text
//!  [Keys|States] [hero ▾] +   + State        undo redo │ fit delete │ ▁
//!  (Starts here)─▶┌ idle ● ┐ ──(1 speed > 10)──▶ ┌ walk ───┐
//!                 └ idle 1×┘ ◀──(2 speed < 10)── └ walk 1×─○
//!  (From any state)○
//! ```
//!
//! Drag a box to place it, drag from its dot to another to link them,
//! double-click the empty view for a new state.

use super::atlas::editor_control;
use super::atoms::{self, text_sized};
use super::molecules::{self, ListRow, StateLook};
use super::shell_view::{head_button, head_icons};
use super::style::{self, CONTROL_H, Tone, space};
use super::timeline_view::StateControls;
use super::{EditorLayout, TAB_H, add, node_mut, pin_panel, set_label, set_visible};
use crate::icons::{Icon, IconSheet};
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

/// What the state view is asked to do.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum GraphCommand {
    /// Show the states, or the keys again.
    Toggle,
    /// The machine before (-1) or after (1).
    Step(i32),
    New(String),
    /// A new state, at this place in the view.
    NewState(f32, f32),
    SelectState(String),
    SelectTransition(usize),
    MoveState(String, f32, f32),
    /// A transition from a state (or `*`) to a state.
    Link(String, String),
    /// The selected state's animation: the one before (-1) or after (1).
    Animation(i32),
    Speed(String),
    /// The selected state is the one to begin in.
    Start,
    Blend(String),
    AtEnd,
    /// The selected transition's conditions, written out.
    When(String),
    /// The selected state's new name.
    RenameState(String),
    /// The selected transition one earlier (-1) or later (1): the first
    /// that holds is taken.
    Order(i32),
    /// The timeline's animation, by another name.
    RenameAnimation(String),
    DeleteAnimation,
    /// Show this machine.
    Pick(String),
    /// The selected state plays this animation.
    Plays(String),
    /// Take the whole centre, or only the bottom dock.
    Fill,
}

/// One state's box.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StateBox {
    pub name: String,
    pub animation: String,
    pub speed: f32,
    pub at: Option<(f32, f32)>,
}

/// One arrow.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Arrow {
    pub from: String,
    pub to: String,
    /// Its conditions, written out.
    pub when: String,
    /// What is said beside it: `when`, and `at end`.
    pub label: String,
    pub blend: f32,
    pub at_end: bool,
}

/// What is selected.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Picked {
    State(String),
    Transition(usize),
}

/// What the view shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraphShow {
    pub machine: String,
    /// The state it begins in.
    pub start: String,
    pub states: Vec<StateBox>,
    pub arrows: Vec<Arrow>,
    pub picked: Option<Picked>,
    /// The state a running game is in.
    pub current: String,
    /// Said when there is nothing to show.
    pub empty: String,
}

/// The view asked for something.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphAsked {
    pub view: ember_scene::NodeId,
    pub command: GraphCommand,
}

const BOX_W: f32 = 160.0;
const BOX_H: f32 = 64.0;
/// The chips "Starts here" and "From any state".
const START_W: f32 = 78.0;
const START_GAP: f32 = 24.0;
const ANY_W: f32 = 104.0;
const CHIP_H: f32 = 22.0;
/// The places of states that have none: from here, this far apart.
const FIRST_X: f32 = 120.0;
const STEP_X: f32 = 280.0;
const STEP_Y: f32 = 110.0;
/// The dots behind the states.
const GRID: f32 = 20.0;
/// How many straight pieces draw an arrow's curve.
const PIECES: usize = 16;
const DOT: f32 = 5.0;
/// How far from an arrow a click still takes it.
const GRAB: f32 = 6.0;

#[derive(Debug, Clone)]
enum Drag {
    /// A box, where it is now, and whether it has moved.
    Box(String, Vec2, Vec2, bool),
    /// A link from a state, its end under the mouse.
    Link(String, Vec2),
    /// The view, from where the mouse was.
    Pan(Vec2),
}

#[derive(Debug, Default)]
struct Held {
    drag: Option<Drag>,
    pan: Vec2,
    /// The machine last drawn: another is brought into view once.
    seen: String,
    /// And the view's size then.
    size: Vec2,
}

#[derive(Debug)]
pub struct Graph {
    name: String,
    base: ControlBase,
    pub show: GraphShow,
    /// How far the state playing now is, 0 to 1.
    progress: Option<f32>,
    held: Mutex<Held>,
}

impl Clone for Graph {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
            progress: self.progress,
            held: Mutex::new(Held {
                drag: held.drag.clone(),
                pan: held.pan,
                seen: held.seen.clone(),
                size: held.size,
            }),
        }
    }
}

impl Graph {
    pub(super) fn new() -> Self {
        Self {
            name: "Graph".into(),
            base: ControlBase::new(),
            show: GraphShow::default(),
            progress: None,
            held: Mutex::new(Held::default()),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The view's own zero, on screen.
    fn origin(&self) -> Vec2 {
        Vec2::new(self.rect().x, self.rect().y) + self.held().pan
    }

    /// Where a state's box is, in the view: its own place, else in rows.
    fn place(&self, i: usize) -> Vec2 {
        match self.show.states.get(i).and_then(|s| s.at) {
            Some((x, y)) => Vec2::new(x, y),
            None => self.slot(i),
        }
    }

    /// Where each state is shown.
    pub(super) fn places(&self) -> std::collections::BTreeMap<String, (f32, f32)> {
        let states = self.show.states.iter().enumerate();
        states
            .map(|(i, s)| (s.name.clone(), self.place(i).into()))
            .collect()
    }

    /// The `i`th place of the rows.
    fn slot(&self, i: usize) -> Vec2 {
        let columns = (((self.rect().w - FIRST_X) / STEP_X).floor() as usize).max(1);
        Vec2::new(
            FIRST_X + STEP_X * (i % columns) as f32,
            20.0 + STEP_Y * (i / columns) as f32,
        )
    }

    /// Every box, in the view.
    fn bounds(&self) -> Option<Rect> {
        let places = (0..self.show.states.len()).map(|i| self.place(i));
        let (low, high) = places.fold(None, |b: Option<(Vec2, Vec2)>, p| {
            let end = p + Vec2::new(BOX_W, BOX_H);
            Some(b.map_or((p, end), |(l, h)| (l.min(p), h.max(end))))
        })?;
        Some(Rect::new(low.x, low.y, high.x - low.x, high.y - low.y))
    }

    /// Bring the machine into view: one seen for the first time that
    /// reaches out of it, and any that a change of the view's size
    /// leaves out of sight.
    fn first_sight(&self) {
        let r = self.rect();
        let size = Vec2::new(r.w, r.h);
        let (new, resized) = {
            let mut held = self.held();
            let (new, resized) = (held.seen != self.show.machine, held.size != size);
            if new {
                held.seen.clone_from(&self.show.machine);
                held.pan = Vec2::ZERO;
            }
            held.size = size;
            (new, resized)
        };
        let out = |b: Rect| b.x < 0.0 || b.y < 0.0 || b.x + b.w > r.w || b.y + b.h > r.h;
        let whole =
            |b: Rect| b.x >= r.x && b.y >= r.y && b.x + b.w <= r.x + r.w && b.y + b.h <= r.y + r.h;
        let lost = || {
            let mut boxes = self.show.states.iter().filter_map(|s| self.box_of(&s.name));
            !boxes.any(whole)
        };
        if new && self.whole().is_some_and(out) || resized && lost() {
            self.fit();
        }
    }

    /// The boxes and the two chips beside them, in the view.
    fn whole(&self) -> Option<Rect> {
        let b = self.bounds()?;
        let any = self.any_at()?;
        let mut left = b.x.min(any.x);
        if let Some(i) = self
            .show
            .states
            .iter()
            .position(|s| s.name == self.show.start)
        {
            left = left.min(self.place(i).x - START_W - START_GAP);
        }
        let foot = any.y + CHIP_H;
        Some(Rect::new(left, b.y, b.x + b.w - left, foot - b.y))
    }

    /// Put the machine in the middle of the view; where it is larger
    /// than the view, the state it starts in.
    fn fit(&self) {
        let Some(b) = self.whole() else { return };
        let states = &self.show.states;
        let start = states.iter().position(|s| s.name == self.show.start);
        let start = self.place(start.unwrap_or(0));
        let r = self.rect();
        let x = if b.w <= r.w {
            (r.w - b.w) / 2.0 - b.x
        } else {
            // Its chip at the left; all of the machine's left if the
            // state still shows.
            let chip = start.x - START_W - START_GAP;
            let seen = start.x + BOX_W - b.x + space::MD <= r.w;
            space::MD - if seen { b.x } else { chip }
        };
        let y = if b.h <= r.h {
            (r.h - b.h) / 2.0 - b.y
        } else {
            (r.h - BOX_H) / 2.0 - start.y
        };
        self.held().pan = Vec2::new(x, y).round();
    }

    /// Where "From any state" goes: under the states, at their left.
    fn any_at(&self) -> Option<Vec2> {
        let b = self.bounds()?;
        Some(Vec2::new(b.x.min(FIRST_X) - 64.0, b.y + b.h + 32.0))
    }

    /// The box of the state called `name` (`*`: any state), on screen.
    pub fn box_of(&self, name: &str) -> Option<Rect> {
        let origin = self.origin();
        if name == "*" {
            let at = origin + self.any_at()?;
            return Some(Rect::new(at.x, at.y, ANY_W, CHIP_H));
        }
        let i = self.show.states.iter().position(|s| s.name == name)?;
        let dragged = match &self.held().drag {
            Some(Drag::Box(n, at, _, true)) if n == name => Some(*at),
            _ => None,
        };
        let at = origin + dragged.unwrap_or_else(|| self.place(i));
        Some(Rect::new(at.x, at.y, BOX_W, BOX_H))
    }

    /// The dot to drag a link from.
    pub fn dot_of(&self, name: &str) -> Option<Vec2> {
        let r = self.box_of(name)?;
        Some(Vec2::new(r.x + r.w, r.y + r.h / 2.0))
    }

    /// The two ends of arrow `i`: from box edge to box edge, a little to
    /// one side so the way back is its own line.
    pub fn ends(&self, i: usize) -> Option<(Vec2, Vec2)> {
        let arrow = self.show.arrows.get(i)?;
        let (a, b) = (self.box_of(&arrow.from)?, self.box_of(&arrow.to)?);
        let centre = |r: Rect| Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        let (from, to) = (centre(a), centre(b));
        let way = (to - from).normalize_or_zero();
        if way == Vec2::ZERO {
            return None;
        }
        let side = Vec2::new(-way.y, way.x) * 9.0;
        // How far along this line, `side` off the centres, a box's edge is,
        // going `to` (way, or back along it).
        let reach = |r: Rect, to: Vec2| {
            let one =
                |half: f32, off: f32, to: f32| (half - off * to.signum()) / to.abs().max(0.0001);
            one(r.w / 2.0, side.x, to.x).min(one(r.h / 2.0, side.y, to.y)) + 2.0
        };
        Some((
            from + side + way * reach(a, way),
            to + side - way * reach(b, -way),
        ))
    }

    fn box_at(&self, pos: Vec2) -> Option<String> {
        let names = self.show.states.iter().rev().map(|s| s.name.as_str());
        names
            .chain(["*"])
            .find(|n| self.box_of(n).is_some_and(|r| r.contains(pos)))
            .map(str::to_string)
    }

    /// Arrow `i` as it is drawn: a curve, out to its own side.
    fn curve(&self, i: usize) -> Option<Vec<Vec2>> {
        let (a, b) = self.ends(i)?;
        let way = b - a;
        let out = Vec2::new(-way.y, way.x).normalize_or_zero();
        let bend = (a + b) / 2.0 + out * (way.length() * 0.16).min(36.0);
        let at = |t: f32| a.lerp(bend, t).lerp(bend.lerp(b, t), t);
        Some((0..=PIECES).map(|n| at(n as f32 / PIECES as f32)).collect())
    }

    /// The pill on arrow `i`: its place in the order, and its conditions.
    pub fn pill_of(&self, i: usize) -> Option<Rect> {
        let curve = self.curve(i)?;
        let way = curve[PIECES] - curve[0];
        // Short of the middle of an arrow that climbs, so that the pills
        // of a pair do not meet.
        let steep = way.y.abs() > way.x.abs() * 0.5;
        let middle = curve[if steep { PIECES * 3 / 8 } else { PIECES / 2 }];
        // Mono: every character is 0.6 of its size wide.
        let wide = |t: &str| t.chars().count() as f32 * style::theme().font_size_small * 0.6;
        let label = &self.show.arrows[i].label;
        let gap = if label.is_empty() { 0.0 } else { space::XS };
        let w = wide(&(i + 1).to_string()) + gap + wide(label) + 2.0 * space::SM;
        // One of a pair that climbs is beside its curve, on the side it
        // bends to: between two states there is no room for both.
        let arrow = &self.show.arrows[i];
        let back = |a: &Arrow| a.from == arrow.to && a.to == arrow.from;
        let paired = steep && self.show.arrows.iter().any(back);
        let left = match paired {
            true if way.y > 0.0 => middle.x - w,
            true => middle.x,
            false => middle.x - w / 2.0,
        };
        Some(Rect::new(
            left.round(),
            (middle.y - CHIP_H / 2.0).round(),
            w,
            CHIP_H,
        ))
    }

    fn arrow_at(&self, pos: Vec2) -> Option<usize> {
        let pill = |i: &usize| self.pill_of(*i).is_some_and(|r| r.contains(pos));
        if let Some(i) = (0..self.show.arrows.len()).rev().find(pill) {
            return Some(i);
        }
        let far = |a: Vec2, b: Vec2| {
            let along = ((pos - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            pos.distance(a + (b - a) * along)
        };
        (0..self.show.arrows.len())
            .filter_map(|i| {
                let curve = self.curve(i)?;
                let near = curve.windows(2).map(|p| far(p[0], p[1]));
                Some((i, near.fold(f32::MAX, f32::min)))
            })
            .filter(|(_, far)| *far <= GRAB)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn ask(&mut self, command: GraphCommand) {
        self.base.emit(move |view| GraphAsked { view, command });
    }
}

editor_control!(Graph, "EditorStateGraph");

/// The dashes round the pill `b`.
fn pill_dashes(b: Rect) -> Vec<Vec<Vec2>> {
    const DASH: f32 = 3.0;
    let round = b.h / 2.0;
    let flat = b.w - b.h;
    let bend = std::f32::consts::PI * round;
    // The point `d` along the edge, from the top left.
    let at = |d: f32| {
        let turn = |centre: f32, from: f32, d: f32| {
            let a = from + d / round;
            Vec2::new(centre + a.cos() * round, b.y + round + a.sin() * round)
        };
        let quarter = std::f32::consts::FRAC_PI_2;
        if d < flat {
            Vec2::new(b.x + round + d, b.y)
        } else if d < flat + bend {
            turn(b.x + b.w - round, -quarter, d - flat)
        } else if d < 2.0 * flat + bend {
            Vec2::new(b.x + b.w - round - (d - flat - bend), b.y + b.h)
        } else {
            turn(b.x + round, quarter, d - 2.0 * flat - bend)
        }
    };
    let count = (2.0 * (flat + bend) / (DASH * 2.0)) as usize;
    (0..count)
        .map(|n| n as f32 * DASH * 2.0)
        .map(|d| vec![at(d), at(d + DASH / 2.0), at(d + DASH)])
        .collect()
}

impl Control for Graph {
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
        let linking = self
            .show
            .states
            .iter()
            .map(|s| s.name.as_str())
            .chain(["*"])
            .find(|n| self.dot_of(n).is_some_and(|d| d.distance(pos) <= DOT + 3.0))
            .map(str::to_string);
        if let Some(from) = linking {
            self.held().drag = Some(Drag::Link(from, pos));
            return;
        }
        match self.box_at(pos) {
            Some(name) if name != "*" => {
                let Some(r) = self.box_of(&name) else { return };
                let origin = self.origin();
                let at = Vec2::new(r.x, r.y) - origin;
                let grip = pos - Vec2::new(r.x, r.y);
                self.held().drag = Some(Drag::Box(name.clone(), at, grip, false));
                self.ask(GraphCommand::SelectState(name));
            }
            Some(_) => {}
            None => match self.arrow_at(pos) {
                Some(i) => self.ask(GraphCommand::SelectTransition(i)),
                None => {
                    self.held().drag = Some(Drag::Pan(pos));
                    self.ask(GraphCommand::SelectState(String::new()));
                }
            },
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        let origin = self.origin();
        let mut held = self.held();
        let held = &mut *held;
        match &mut held.drag {
            Some(Drag::Box(_, at, grip, moved)) => {
                let to = (pos - *grip - origin).round();
                // A click is not a move.
                *moved |= to.distance(*at) > 3.0;
                if *moved {
                    *at = to;
                }
            }
            Some(Drag::Link(_, end)) => *end = pos,
            Some(Drag::Pan(last)) => {
                held.pan += pos - *last;
                *last = pos;
            }
            None => {}
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        let drag = self.held().drag.take();
        match drag {
            Some(Drag::Box(name, at, _, true)) => {
                self.ask(GraphCommand::MoveState(name, at.x, at.y));
            }
            Some(Drag::Link(from, _)) => {
                if let Some(to) = self.box_at(pos).filter(|to| to != "*" && *to != from) {
                    self.ask(GraphCommand::Link(from, to));
                }
            }
            _ => {}
        }
    }

    fn on_double_click(&mut self, pos: Vec2) {
        if self.box_at(pos).is_none() && self.arrow_at(pos).is_none() {
            let at = (pos - self.origin()).round();
            self.ask(GraphCommand::NewState(at.x, at.y));
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let small = ui.theme().font_size_small;
        self.first_sight();
        ui.draw_background(r, p.scene_view);
        ui.push_clip(r);
        let pan = self.held().pan;
        let (columns, rows) = ((r.w / GRID) as i32 + 1, (r.h / GRID) as i32 + 1);
        let first = Vec2::new(pan.x.rem_euclid(GRID), pan.y.rem_euclid(GRID));
        for n in 0..columns * rows {
            let at = Vec2::new((n % columns) as f32, (n / columns) as f32) * GRID + first;
            ui.draw_background(Rect::new(r.x + at.x, r.y + at.y, 1.0, 1.0), p.raised_border);
        }
        if self.show.states.is_empty() {
            let size = ui.theme().font_size;
            let wide = |t: &str| ui.render().measure_line(None, t, size).width;
            let room = (r.w - 2.0 * space::LG).max(1.0);
            let lines: Vec<(f32, String)> = super::add_node::wrap_to(&self.show.empty, room, wide)
                .into_iter()
                .map(|l| (ui.render().measure_line(None, &l, size).width, l))
                .collect();
            let line_h = size * 1.5;
            let top = r.y + (r.h - line_h * lines.len().saturating_sub(1) as f32) / 2.0;
            for (i, (w, line)) in lines.iter().enumerate() {
                let at = Vec2::new(r.x + (r.w - w) / 2.0, top + line_h * i as f32);
                text_sized(ui, FontRole::Body, line, at, size, p.text_muted);
            }
        }
        let drag = self.held().drag.clone();
        let edge = |i: usize| {
            let arrow = &self.show.arrows[i];
            if self.show.picked == Some(Picked::Transition(i)) {
                (p.accent, 2.4)
            } else if !self.show.current.is_empty() && arrow.from == self.show.current {
                (p.tone(Tone::Live).ink, 1.8)
            } else {
                (p.text_muted, 1.6)
            }
        };
        let head = |ui: &mut UiDrawContext, tip: Vec2, way: Vec2, c| {
            let side = Vec2::new(-way.y, way.x) * 5.0;
            let back = tip - way * 9.0;
            ui.render().draw_triangle(tip, back + side, back - side, c);
        };
        for i in 0..self.show.arrows.len() {
            let Some(mut curve) = self.curve(i) else {
                continue;
            };
            let (c, thick) = edge(i);
            let tip = curve[PIECES];
            let way = (tip - curve[PIECES - 1]).normalize_or_zero();
            // The line ends inside the head, not past its point.
            curve[PIECES] = tip - way * 5.0;
            ui.draw_stroke(&curve, thick, c);
            head(ui, tip, way, c);
        }
        let chip = |ui: &mut UiDrawContext, b: Rect, text: &str, dashed: bool| {
            ui.draw_background_rounded(b, CHIP_H / 2.0, p.button);
            if dashed {
                for dash in pill_dashes(b) {
                    ui.draw_stroke(&dash, 1.0, p.text_muted);
                }
            } else {
                ui.draw_border_rounded(b, CHIP_H / 2.0, 1.0, p.raised_border);
            }
            let at = Vec2::new(b.x + space::SM, b.y + b.h / 2.0);
            text_sized(ui, FontRole::Body, text, at, small, p.text);
        };
        if let Some(any) = self.box_of("*") {
            chip(ui, any, "From any state", true);
        }
        if let Some(b) = self.box_of(&self.show.start) {
            let mid = b.y + b.h / 2.0;
            let c = p.text_muted;
            let x = b.x - START_W - START_GAP;
            chip(
                ui,
                Rect::new(x, mid - CHIP_H / 2.0, START_W, CHIP_H),
                "Starts here",
                false,
            );
            let from = Vec2::new(x + START_W, mid);
            ui.draw_stroke(&[from, Vec2::new(b.x - 7.0, mid)], 1.6, c);
            head(ui, Vec2::new(b.x - 2.0, mid), Vec2::X, c);
        }
        for s in &self.show.states {
            let Some(b) = self.box_of(&s.name) else {
                continue;
            };
            let look = StateLook {
                live: self.show.current == s.name,
                selected: self.show.picked == Some(Picked::State(s.name.clone())),
            };
            let speed = format!("{}×", s.speed);
            molecules::paint_state(ui, b, &s.name, &s.animation, &speed, look);
            if let (true, Some(along)) = (look.live, self.progress) {
                let w = b.w - 24.0;
                let bar = Rect::new(b.x + 12.0, b.y + b.h - 4.0, w, 2.0);
                ui.draw_background(bar, p.button_hover);
                let gone = Rect::new(bar.x, bar.y, w * along.clamp(0.0, 1.0), 2.0);
                ui.draw_background(gone, p.tone(Tone::Live).ink);
            }
        }
        for name in self
            .show
            .states
            .iter()
            .map(|s| s.name.as_str())
            .chain(["*"])
        {
            if let Some(d) = self.dot_of(name) {
                let dot = Rect::new(d.x - DOT, d.y - DOT, DOT * 2.0, DOT * 2.0);
                ui.draw_background_rounded(dot, DOT, p.dock);
                let on = self.show.picked == Some(Picked::State(name.into()));
                let c = if on { p.accent } else { p.text_muted };
                ui.draw_border_rounded(dot, DOT, 1.5, c);
            }
        }
        for (i, arrow) in self.show.arrows.iter().enumerate() {
            let Some(b) = self.pill_of(i) else { continue };
            let on = self.show.picked == Some(Picked::Transition(i));
            let (fill, line, ink) = if on {
                (p.selection, p.accent, p.accent_fg)
            } else {
                (p.raised, p.line, p.text)
            };
            ui.draw_background_rounded(b, CHIP_H / 2.0, fill);
            ui.draw_border_rounded(b, CHIP_H / 2.0, 1.0, line);
            let number = (i + 1).to_string();
            let at = Vec2::new(b.x + space::SM, b.y + b.h / 2.0);
            text_sized(ui, FontRole::Mono, &number, at, small, p.text_muted);
            let over = number.len() as f32 * small * 0.6 + space::XS;
            let at = Vec2::new(at.x + over, at.y);
            text_sized(ui, FontRole::Mono, &arrow.label, at, small, ink);
        }
        if let Some(Drag::Link(from, end)) = drag
            && let Some(start) = self.dot_of(&from)
        {
            ui.draw_stroke(&[start, end], 2.0, p.accent);
            head(ui, end, (end - start).normalize_or_zero(), p.accent);
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(Graph);

// --- The view: its bar, and the details of what is selected ---

/// The details' width when there is no right dock to put them in.
const SIDE_W: f32 = 280.0;
/// The view's bar, and the line under it.
const BAR_H: f32 = 37.0;
/// The label column of the details.
const LABEL_W: f32 = 84.0;
/// The longest blend the slider gives, in seconds; more can be typed.
const MOST_BLEND: f32 = 1.0;

/// How a condition compares, as the details say it, and as it is
/// written.
const COMPARES: [(&str, &str); 5] = [
    ("is set", ""),
    ("=", "="),
    ("is not", "!="),
    (">", ">"),
    ("<", "<"),
];

/// The functions of a `StateMachine`'s script for `state`.
fn state_calls(state: &str, scripted: bool) -> [String; 4] {
    if !scripted {
        return Default::default();
    }
    let f = |kind| ember_scene::StateMachine::function(kind, state);
    [
        "Its script may have these:".into(),
        format!("{}(self, from)", f("enter_")),
        format!("{}(self, dt)", f("update_")),
        format!("{}(self, to)", f("exit_")),
    ]
}

/// What a state without an animation plays.
pub(super) const NO_ANIMATION: &str = "No animation";

/// What the view shows that [`GraphShow`] does not hold.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct StatesMore {
    pub machines: Vec<String>,
    pub animations: Vec<String>,
    /// The parameters the conditions name, and what each holds, or what
    /// it is while no game runs.
    pub parameters: Vec<(String, String)>,
    pub live: bool,
    pub progress: Option<f32>,
    /// In the bottom dock, not over the centre.
    pub small: bool,
    /// A `StateMachine`'s: a script has functions for the states.
    pub scripted: bool,
    pub note: String,
}

/// Where the view and its details go.
pub(super) fn states_rects(layout: &EditorLayout, small: bool) -> (Rect, Rect) {
    let all = if small {
        let d = layout.bottom_dock();
        Rect::new(d.x, d.y + TAB_H, d.w, (d.h - TAB_H).max(0.0))
    } else {
        layout.centre()
    };
    let right = layout.inspector();
    if !small && right.w > 0.0 {
        return (all, right);
    }
    // Over the view's right, under its bar.
    let w = SIDE_W.min(all.w / 2.0);
    let h = (all.h - BAR_H).max(0.0);
    (all, Rect::new(all.x + all.w - w, all.y + BAR_H, w, h))
}

/// `speed > 10` in its parts: the parameter, its place in [`COMPARES`],
/// and the value.
fn condition_parts(one: &str) -> (String, usize, String) {
    if let Some((name, op, value)) = super::machine::split_compare(one)
        && let Some(how) = COMPARES.iter().position(|c| c.1 == op)
    {
        return (name.into(), how, value.into());
    }
    (one.trim().into(), 0, String::new())
}

fn condition_text(name: &str, how: usize, value: &str) -> String {
    if how == 0 {
        return name.into();
    }
    let value = if value.is_empty() { "0" } else { value };
    format!("{name} {} {value}", COMPARES[how].1)
}

fn conditions_of(when: &str) -> Vec<String> {
    let parts = super::machine::split_conditions(when);
    parts.into_iter().map(Into::into).collect()
}

/// One condition's controls.
#[derive(Debug, Clone, Copy)]
struct ConditionRow {
    row: NodeId,
    how: NodeId,
    value: NodeId,
    drop: NodeId,
}

/// The state machine view's controls.
#[derive(Debug, Clone)]
pub(super) struct StatesPanel {
    panel: NodeId,
    side: NodeId,
    room: NodeId,
    pub graph: NodeId,
    pub mode: NodeId,
    add_machine: NodeId,
    naming: bool,
    add_state: NodeId,
    note: NodeId,
    undo: NodeId,
    redo: NodeId,
    fit: NodeId,
    fill: NodeId,
    pub controls: StateControls,
    head: NodeId,
    live: NodeId,
    arrow: NodeId,
    state: NodeId,
    /// What a script may have for the state.
    calls: [NodeId; 4],
    nothing: NodeId,
    title: NodeId,
    conditions: NodeId,
    rows: Vec<ConditionRow>,
    blend: NodeId,
    pub place: NodeId,
    pub earlier: NodeId,
    pub later: NodeId,
    pub state_name: NodeId,
    parameters: NodeId,
    parameter_rows: Vec<NodeId>,
    shown: Option<(GraphShow, StatesMore)>,
}

/// A label, and beside it what `parent` is given.
fn detail(tree: &mut NodeTree, parent: NodeId, label: &str) -> NodeId {
    let row = add(
        tree,
        parent,
        HBox::new()
            .with_spacing(space::SM)
            .with_min_size(Vec2::new(0.0, CONTROL_H)),
    );
    add(
        tree,
        row,
        Label::new(label)
            .with_role(TextRole::Secondary)
            .with_min_size(Vec2::new(LABEL_W, 0.0)),
    );
    row
}

fn field(tree: &mut NodeTree, parent: NodeId, input: TextInput, width: f32) -> NodeId {
    let input = input.with_min_size(Vec2::new(width, CONTROL_H));
    add(tree, parent, input)
}

fn picker(tip: &str) -> OptionButton {
    OptionButton::new(Vec::<String>::new(), None)
        .shrinking()
        .with_tooltip(tip)
}

/// Show `options` in the picker `id`, `now` picked.
pub(super) fn show_options(tree: &mut NodeTree, id: NodeId, options: &[String], now: &str) {
    let Some(o) = node_mut::<OptionButton>(tree, id) else {
        return;
    };
    if o.options() != options {
        o.set_options(options.to_vec());
    }
    let at = options.iter().position(|n| n == now);
    if o.selected() != at {
        o.set_selected(at);
    }
}

impl StatesPanel {
    /// Built over the docks and the bars that float on the scene view.
    pub fn build(tree: &mut NodeTree, ui_root: NodeId) -> Self {
        let p = style::palette();
        let ground = || {
            Panel::new()
                .with_background(p.dock)
                .with_border(1.0, Some(p.line))
                .blocking()
                .clipping()
                .hidden()
        };
        let panel = add(tree, ui_root, ground());
        let side = add(tree, ui_root, ground());
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let bar = add(
            tree,
            column,
            HBox::new()
                .with_spacing(space::XS)
                .collapsing_hidden()
                .with_padding(space::xy(space::SM, space::XS))
                .with_min_size(Vec2::new(0.0, BAR_H - 1.0)),
        );
        let mode = add(tree, bar, Segmented::new(["Keys", "States"], 1));
        let wide = Vec2::new(76.0, CONTROL_H);
        let machine = add(
            tree,
            bar,
            picker("The state machine shown").with_min_size(wide),
        );
        let add_machine = head_button(tree, bar, "+", "New state machine");
        let hint = TextInput::new().with_placeholder("New machine");
        let new_name = field(tree, bar, hint, 104.0);
        style::separator(tree, bar, true);
        let add_state = add(
            tree,
            bar,
            Button::new("+ State").with_tooltip("A new state (or double-click the view)"),
        );
        let note = add(
            tree,
            bar,
            Label::new("")
                .with_role(TextRole::Secondary)
                .with_color(p.tone(Tone::Held).ink)
                .with_ellipsis()
                .expanding(),
        );
        let undo = head_button(tree, bar, "Undo", "Take the last change to the file back");
        let redo = head_button(tree, bar, "Redo", "Do it again");
        style::separator(tree, bar, true);
        let fit = head_button(tree, bar, "Fit", "Bring the states back into view");
        let delete = head_button(tree, bar, "Delete", "Take what is selected out (Delete)");
        let tip = "Over the scene view, or in the bottom dock with the game in sight";
        let fill = head_button(tree, bar, "Dock", tip);
        style::separator(tree, column, false);
        let body = add(
            tree,
            column,
            HBox::new()
                .with_spacing(0.0)
                .collapsing_hidden()
                .expanding(),
        );
        let graph = add(tree, body, Graph::new().expanding());
        // Room for the details, when they are over the view.
        let room = add(tree, body, Panel::transparent().hidden());

        // The details.
        let column = add(
            tree,
            side,
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = molecules::panel_head(tree, column, "Machine", "").title;
        style::separator(tree, column, false);
        let scroll = add(tree, column, ScrollContainer::new().expanding());
        let list = add(
            tree,
            scroll,
            VBox::new()
                .with_spacing(space::ROW_GAP)
                .collapsing_hidden()
                .with_padding(space::xy(space::MD, space::SM)),
        );
        let part = |tree: &mut NodeTree| {
            let part = VBox::new().with_spacing(space::ROW_GAP).collapsing_hidden();
            add(tree, list, part)
        };
        let words = |tree: &mut NodeTree, parent, text: &str| {
            for line in text.lines() {
                add(
                    tree,
                    parent,
                    Label::new(line)
                        .with_role(TextRole::Caption)
                        .with_ellipsis(),
                );
            }
        };

        let nothing = part(tree);
        words(
            tree,
            nothing,
            "Click a state or an arrow to change it.\nDrag from its dot to link it to another.\nDouble-click the view for a new state.",
        );

        let arrow = part(tree);
        let title = add(tree, arrow, Label::new("").with_role(TextRole::Heading));
        molecules::section(tree, arrow, "Taken when");
        let conditions = add(tree, arrow, VBox::new().with_spacing(space::XS));
        let hint = TextInput::new()
            .with_placeholder("Add: speed > 10, or jump")
            .with_tooltip("A parameter alone is a trigger. Or compare it: =, !=, >, <");
        let when = field(tree, arrow, hint, 0.0);
        let row = detail(tree, arrow, "At the end");
        let at_end = add(
            tree,
            row,
            Switch::new(false)
                .with_track(atoms::SWITCH)
                .with_tooltip("Wait for the animation to end"),
        );
        let row = detail(tree, arrow, "Blend");
        let blend_slider = add(
            tree,
            row,
            atoms::Slider::new(0.0)
                .expanding()
                .with_tooltip("How long one animation turns into the other"),
        );
        let blend = field(tree, row, TextInput::new().with_suffix("s"), 64.0);
        let row = detail(tree, arrow, "Order");
        let earlier = add(
            tree,
            row,
            Button::new("‹").with_tooltip("Looked at earlier"),
        );
        let place = add(
            tree,
            row,
            Label::new("").with_align(Alignment::Center).expanding(),
        );
        let later = add(tree, row, Button::new("›").with_tooltip("Looked at later"));
        words(tree, arrow, "The first arrow that holds is taken.");

        let state = part(tree);
        let row = detail(tree, state, "Name");
        let state_name = add(
            tree,
            row,
            TextInput::new()
                .with_min_size(Vec2::new(48.0, CONTROL_H))
                .expanding(),
        );
        let row = detail(tree, state, "Plays");
        let animation = add(
            tree,
            row,
            picker("The animation this state plays")
                .with_min_size(Vec2::new(0.0, CONTROL_H))
                .expanding(),
        );
        let row = detail(tree, state, "Speed");
        let speed = add(
            tree,
            row,
            TextInput::new()
                .with_suffix("×")
                .with_min_size(Vec2::new(48.0, CONTROL_H))
                .expanding(),
        );
        let row = detail(tree, state, "Starts here");
        let start = add(
            tree,
            row,
            Button::new("Start here").with_tooltip("Begin in this state"),
        );
        let calls = [(); 4].map(|()| {
            let label = Label::new("").with_role(TextRole::Caption);
            add(tree, state, label.with_ellipsis())
        });

        style::separator(tree, list, false);
        let row = add(tree, list, HBox::new().collapsing_hidden());
        molecules::section(tree, row, "Parameters");
        style::spacer(tree, row);
        let live = add(tree, row, atoms::Chip::new("Live", Tone::Live).with_dot());
        let parameters = add(tree, list, VBox::new().with_spacing(0.0));
        words(tree, list, "Scripts set these with set_param.");

        Self {
            panel,
            side,
            room,
            graph,
            mode,
            add_machine,
            naming: false,
            add_state,
            note,
            undo,
            redo,
            fit,
            fill,
            controls: StateControls {
                previous: machine,
                machine,
                next: machine,
                new_name,
                animation_before: animation,
                animation,
                animation_after: animation,
                speed,
                start,
                blend,
                at_end,
                when,
                delete,
            },
            head,
            live,
            arrow,
            state,
            calls,
            nothing,
            title,
            conditions,
            rows: Vec::new(),
            blend: blend_slider,
            place,
            earlier,
            later,
            state_name,
            parameters,
            parameter_rows: Vec::new(),
            shown: None,
        }
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        let small = self.shown.as_ref().is_some_and(|(_, m)| m.small);
        let (view, side) = states_rects(layout, small);
        pin_panel(tree, self.panel, view, layout.window);
        pin_panel(tree, self.side, side, layout.window);
        let over = side.x < view.x + view.w;
        set_visible(tree, self.room, over);
        if let Some(r) = node_mut::<Panel>(tree, self.room) {
            r.base_mut().min_size = Vec2::new(side.w, 0.0);
        }
    }

    pub fn set_icons(&self, tree: &mut NodeTree, sheet: IconSheet) {
        let buttons = [
            (self.add_machine, Icon::Plus),
            (self.undo, Icon::Undo),
            (self.redo, Icon::Redo),
            (self.fit, Icon::Fit),
            (self.controls.delete, Icon::Delete),
            (self.fill, Icon::DockBottom),
        ];
        head_icons(tree, sheet, &buttons);
    }

    /// Show `graph` (`None`: put the view away).
    pub fn sync(&mut self, ctx: &mut NodeContext, graph: Option<&GraphShow>, more: &StatesMore) {
        let tree = ctx.tree();
        for id in [self.panel, self.side] {
            set_visible(tree, id, graph.is_some());
        }
        let Some(graph) = graph else {
            self.shown = None;
            return;
        };
        let now = (graph.clone(), more.clone());
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let c = self.controls;
        if let Some(s) = node_mut::<Segmented>(tree, self.mode) {
            s.set_selected(1);
        }
        let some = !graph.states.is_empty();
        show_options(tree, c.machine, &more.machines, &graph.machine);
        set_visible(tree, c.machine, some);
        set_visible(tree, self.add_machine, some);
        // The first machine has only a name to be given.
        set_visible(tree, c.new_name, self.naming || !some);
        set_visible(tree, self.add_state, some);
        // The dock's head has its own.
        set_visible(tree, self.undo, !more.small);
        set_visible(tree, self.redo, !more.small);
        set_label(tree, self.note, more.note.as_str());
        if let Some(b) = node_mut::<Button>(tree, c.delete) {
            b.set_disabled(graph.picked.is_none());
        }
        if let Some(b) = node_mut::<Button>(tree, self.fill) {
            b.set_selected(more.small);
        }
        if let Some(g) = node_mut::<Graph>(tree, self.graph) {
            g.show = graph.clone();
            g.progress = more.progress;
        }

        let state = match &graph.picked {
            Some(Picked::State(s)) => graph.states.iter().find(|b| b.name == *s),
            _ => None,
        };
        let arrow = match graph.picked {
            Some(Picked::Transition(i)) => graph.arrows.get(i).map(|a| (i, a)),
            _ => None,
        };
        let what = match (state, arrow) {
            (Some(_), _) => "State",
            (_, Some(_)) => "Transition",
            _ => "State machine",
        };
        set_label(tree, self.head, what);
        set_visible(tree, self.state, state.is_some());
        set_visible(tree, self.arrow, arrow.is_some());
        set_visible(
            tree,
            self.nothing,
            state.is_none() && arrow.is_none() && some,
        );
        // Typed text stays until what it stands for changes.
        let stale = self.shown.as_ref().is_none_or(|(g, _)| {
            g.picked != graph.picked || g.states != graph.states || g.arrows != graph.arrows
        });
        let say = |tree: &mut NodeTree, id: NodeId, text: String| {
            if stale && let Some(f) = node_mut::<TextInput>(tree, id) {
                f.set_text(text);
            }
        };
        if let Some(s) = state {
            let mut options = vec![NO_ANIMATION.to_string()];
            options.extend(more.animations.iter().cloned());
            let now = match s.animation.as_str() {
                "" => NO_ANIMATION,
                name => name,
            };
            show_options(tree, c.animation, &options, now);
            for (label, text) in self
                .calls
                .into_iter()
                .zip(state_calls(&s.name, more.scripted))
            {
                set_visible(tree, label, !text.is_empty());
                set_label(tree, label, text);
            }
            say(tree, self.state_name, s.name.clone());
            say(tree, c.speed, s.speed.to_string());
            let first = graph.start == s.name;
            if let Some(b) = node_mut::<Button>(tree, c.start) {
                b.set_text(if first { "It does" } else { "Start here" });
                b.set_disabled(first);
            }
        }
        if let Some((i, a)) = arrow {
            let from = if a.from == "*" { "Any state" } else { &a.from };
            set_label(tree, self.title, format!("{from}  →  {}", a.to));
            set_label(
                tree,
                self.place,
                format!("{} of {}", i + 1, graph.arrows.len()),
            );
            if let Some(s) = node_mut::<Switch>(tree, c.at_end) {
                s.set_on(a.at_end);
            }
            if let Some(s) = node_mut::<atoms::Slider>(tree, self.blend) {
                s.set_value(a.blend / MOST_BLEND);
            }
            say(tree, c.blend, a.blend.to_string());
        }
        set_visible(tree, self.live, more.live);
        let when = arrow.map(|(_, a)| a.when.as_str()).unwrap_or_default();
        if stale {
            self.show_conditions(ctx, when);
        }
        self.show_parameters(ctx, &more.parameters);
        self.shown = Some(now);
    }

    fn show_conditions(&mut self, ctx: &mut NodeContext, when: &str) {
        for r in std::mem::take(&mut self.rows) {
            ctx.despawn(r.row);
        }
        for one in conditions_of(when) {
            let (name, how, value) = condition_parts(&one);
            let row = ctx.spawn_child(self.conditions, HBox::new().with_spacing(space::XS));
            ctx.spawn_child(
                row,
                Label::new(name)
                    .with_font(FontRole::Mono)
                    .with_size(style::theme().font_size - 1.0)
                    .with_ellipsis()
                    .expanding(),
            );
            let how_width = Vec2::new(66.0, CONTROL_H);
            let hows = OptionButton::new(COMPARES.map(|(said, _)| said), Some(how))
                .with_min_size(how_width);
            let how_id = ctx.spawn_child(row, hows);
            let mut field = TextInput::new().with_text(value);
            field.set_disabled(how == 0);
            let value = ctx.spawn_child(row, field.with_min_size(Vec2::new(62.0, CONTROL_H)));
            let drop = Button::new("×").flat().with_tooltip("Remove the condition");
            let drop = ctx.spawn_child(row, drop);
            self.rows.push(ConditionRow {
                row,
                how: how_id,
                value,
                drop,
            });
        }
    }

    fn show_parameters(&mut self, ctx: &mut NodeContext, all: &[(String, String)]) {
        let before = self.shown.as_ref().map(|(_, m)| m.parameters.as_slice());
        let same = before
            .is_some_and(|b| b.len() == all.len() && b.iter().zip(all).all(|(a, b)| a.0 == b.0));
        if !same {
            for id in std::mem::take(&mut self.parameter_rows) {
                ctx.despawn(id);
            }
            for (name, value) in all {
                let row = ListRow::variable(name.as_str(), value.as_str());
                self.parameter_rows
                    .push(ctx.spawn_child(self.parameters, row));
            }
            return;
        }
        for (&id, (_, value)) in self.parameter_rows.iter().zip(all) {
            if let Some(r) = node_mut::<ListRow>(ctx.tree(), id) {
                r.value.clone_from(value);
            }
        }
    }

    /// The selected arrow's conditions with one changed: `with` gives
    /// its new text, or takes it out.
    fn changed(&self, at: usize, with: Option<String>) -> Option<GraphCommand> {
        let (graph, _) = self.shown.as_ref()?;
        let Some(Picked::Transition(i)) = graph.picked else {
            return None;
        };
        let mut all = conditions_of(&graph.arrows.get(i)?.when);
        match with {
            Some(text) if at < all.len() => all[at] = text,
            Some(text) => all.push(text),
            None if at < all.len() => {
                all.remove(at);
            }
            None => {}
        }
        Some(GraphCommand::When(all.join(", ")))
    }

    fn condition(&self, at: usize) -> Option<(String, usize, String)> {
        let (graph, _) = self.shown.as_ref()?;
        let Some(Picked::Transition(i)) = graph.picked else {
            return None;
        };
        let all = conditions_of(&graph.arrows.get(i)?.when);
        all.get(at).map(|one| condition_parts(one))
    }

    /// What a click on `button` asks for. `view` is where a new state
    /// goes.
    pub fn on_click(&mut self, tree: &mut NodeTree, button: NodeId) -> Option<StatesAsked> {
        use GraphCommand as C;
        if button == self.add_machine {
            self.naming = !self.naming;
            set_visible(tree, self.controls.new_name, self.naming);
            return None;
        }
        if button == self.fit {
            if let Some(g) = node_mut::<Graph>(tree, self.graph) {
                g.fit();
            }
            return None;
        }
        if let Some(at) = self.rows.iter().position(|r| r.drop == button) {
            return self.changed(at, None).map(StatesAsked::Graph);
        }
        let command = if button == self.add_state {
            let g = node_mut::<Graph>(tree, self.graph)?;
            // The first place of the rows no state is near.
            let free = |at: &Vec2| {
                let far = |p: Vec2| (p.x - at.x).abs() > BOX_W || (p.y - at.y).abs() > BOX_H;
                (0..g.show.states.len()).all(|i| far(g.place(i)))
            };
            let at = (0..).map(|i| g.slot(i)).find(free)?;
            C::NewState(at.x, at.y)
        } else if button == self.controls.start {
            C::Start
        } else if button == self.earlier {
            C::Order(-1)
        } else if button == self.later {
            C::Order(1)
        } else if button == self.fill {
            C::Fill
        } else if button == self.undo {
            return Some(StatesAsked::Undo);
        } else if button == self.redo {
            return Some(StatesAsked::Redo);
        } else if button == self.controls.delete {
            return Some(StatesAsked::Remove);
        } else {
            return None;
        };
        Some(StatesAsked::Graph(command))
    }

    pub fn on_pick(&self, control: NodeId, index: usize, text: &str) -> Option<GraphCommand> {
        if control == self.controls.machine {
            return Some(GraphCommand::Pick(text.into()));
        }
        if control == self.controls.animation {
            return Some(GraphCommand::Plays(text.into()));
        }
        let at = self.rows.iter().position(|r| r.how == control)?;
        let (name, _, value) = self.condition(at)?;
        self.changed(at, Some(condition_text(&name, index, &value)))
    }

    pub fn on_text(
        &mut self,
        tree: &mut NodeTree,
        input: NodeId,
        text: &str,
    ) -> Option<GraphCommand> {
        use GraphCommand as C;
        let c = self.controls;
        if input == c.new_name || input == c.when {
            // Taken: the field is for the next one.
            if let Some(f) = node_mut::<TextInput>(tree, input) {
                f.set_text("");
            }
        }
        let text = text.to_string();
        Some(if input == c.new_name {
            self.naming = false;
            set_visible(tree, input, false);
            C::New(text)
        } else if input == self.state_name {
            C::RenameState(text)
        } else if input == c.speed {
            C::Speed(text)
        } else if input == c.blend {
            C::Blend(text)
        } else if input == c.when {
            return self.changed(usize::MAX, Some(text));
        } else {
            let at = self.rows.iter().position(|r| r.value == input)?;
            let (name, how, _) = self.condition(at)?;
            return self.changed(at, Some(condition_text(&name, how, text.trim())));
        })
    }

    pub fn on_switch(&self, switch: NodeId) -> Option<GraphCommand> {
        (switch == self.controls.at_end).then_some(GraphCommand::AtEnd)
    }

    /// The blend's slider: the field follows, and the file once it is
    /// let go.
    pub fn on_slide(
        &self,
        tree: &mut NodeTree,
        moved: &atoms::SliderMoved,
    ) -> Option<GraphCommand> {
        if moved.slider != self.blend {
            return None;
        }
        let blend = (moved.value * MOST_BLEND * 100.0).round() / 100.0;
        if let Some(f) = node_mut::<TextInput>(tree, self.controls.blend) {
            f.set_text(blend.to_string());
        }
        moved.done.then(|| GraphCommand::Blend(blend.to_string()))
    }
}

/// What a button of the view asks for.
pub(super) enum StatesAsked {
    Graph(GraphCommand),
    Undo,
    Redo,
    Remove,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_condition_is_taken_apart_and_put_back() {
        for (text, how) in [
            ("jump", 0),
            ("on = true", 1),
            ("n != 2", 2),
            ("speed > 10", 3),
            ("y < -0.5", 4),
        ] {
            let (name, found, value) = condition_parts(text);
            assert_eq!(found, how, "{text}");
            assert_eq!(condition_text(&name, how, &value), text);
        }
        assert_eq!(condition_text("speed", 3, ""), "speed > 0");
    }

    #[test]
    fn the_view_takes_the_centre_or_stays_in_the_dock() {
        let l = EditorLayout::new(Vec2::new(1440.0, 900.0));
        let (view, side) = states_rects(&l, false);
        assert_eq!((view, side), (l.centre(), l.inspector()));
        let (view, side) = states_rects(&l, true);
        let dock = l.bottom_dock();
        assert_eq!((view.y, view.w), (dock.y + TAB_H, dock.w));
        assert_eq!(side.x + side.w, dock.x + dock.w, "at the dock's right");
        assert_eq!(side.y, view.y + BAR_H, "the bar stays whole");
    }
}
