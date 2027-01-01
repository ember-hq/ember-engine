//! The state machine view of the Timeline tab (ADR-155): states as boxes,
//! transitions as arrows between them.
//!
//! ```text
//!  [Keys] ‹ hero › [new machine…]   ‹ walk › [1.0]  Start  Delete
//!  ┌ any ┐   ┌ idle ─ start ┐ ──speed > 10──▶ ┌ walk ┐
//!  └─────○   └ idle ────────○ ◀──speed < 10── └ walk ○
//! ```
//!
//! Drag a box to place it, drag from its dot to another to link them,
//! double-click the empty view for a new state.

use super::atlas::editor_control;
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

use super::style;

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

const BOX_W: f32 = 116.0;
const BOX_H: f32 = 36.0;
const ANY_W: f32 = 48.0;
const STEP_X: f32 = 190.0;
const STEP_Y: f32 = 72.0;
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
}

#[derive(Debug)]
pub struct Graph {
    name: String,
    base: ControlBase,
    pub show: GraphShow,
    held: Mutex<Held>,
}

impl Clone for Graph {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
            held: Mutex::new(Held {
                drag: held.drag.clone(),
                pan: held.pan,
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

    /// The `i`th place of the rows.
    fn slot(&self, i: usize) -> Vec2 {
        let left = 16.0;
        let columns = (((self.rect().w - left) / STEP_X).floor() as usize).max(1);
        Vec2::new(
            left + STEP_X * (i % columns) as f32,
            20.0 + STEP_Y * (i / columns) as f32,
        )
    }

    /// The box of the state called `name` (`*`: any state), on screen.
    pub fn box_of(&self, name: &str) -> Option<Rect> {
        let origin = self.origin();
        if name == "*" {
            if self.show.states.is_empty() {
                return None;
            }
            let mut at = self.slot(self.show.states.len()) + Vec2::new(34.0, 0.0);
            let taken = |at: Vec2| {
                let any = Rect::new(at.x, at.y, ANY_W, BOX_H);
                (0..self.show.states.len()).any(|i| {
                    let p = self.place(i);
                    any.x < p.x + BOX_W
                        && p.x < any.x + any.w
                        && any.y < p.y + BOX_H
                        && p.y < any.y + any.h
                })
            };
            while taken(at) {
                at.y += STEP_Y;
            }
            let at = origin + at;
            return Some(Rect::new(at.x, at.y, ANY_W, BOX_H));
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
        let side = Vec2::new(-way.y, way.x) * 7.0;
        // How far from a box's centre its edge is, going `way`.
        let reach = |r: Rect| {
            let x = (r.w / 2.0) / way.x.abs().max(0.0001);
            let y = (r.h / 2.0) / way.y.abs().max(0.0001);
            x.min(y) + 2.0
        };
        Some((from + way * reach(a) + side, to - way * reach(b) + side))
    }

    fn box_at(&self, pos: Vec2) -> Option<String> {
        let names = self.show.states.iter().rev().map(|s| s.name.as_str());
        names
            .chain(["*"])
            .find(|n| self.box_of(n).is_some_and(|r| r.contains(pos)))
            .map(str::to_string)
    }

    fn arrow_at(&self, pos: Vec2) -> Option<usize> {
        (0..self.show.arrows.len())
            .filter_map(|i| {
                let (a, b) = self.ends(i)?;
                let along = ((pos - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                Some((i, pos.distance(a + (b - a) * along)))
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
        ui.draw_background(r, p.scene_view);
        ui.draw_border(r, 1.0, p.line);
        ui.push_clip(r);
        if self.show.states.is_empty() {
            let at = Vec2::new(r.x + 12.0, r.y + 24.0);
            ui.draw_text(&self.show.empty, at, small + 1.0, p.text_muted);
        }
        let drag = self.held().drag.clone();
        for i in 0..self.show.arrows.len() {
            let Some((a, b)) = self.ends(i) else { continue };
            let on = self.show.picked == Some(Picked::Transition(i));
            let color = if on { p.accent } else { p.text_muted };
            ui.draw_stroke(&[a, b], if on { 2.0 } else { 1.0 }, color);
            let way = (b - a).normalize_or_zero();
            let side = Vec2::new(-way.y, way.x) * 4.0;
            ui.render()
                .draw_triangle(b, b - way * 8.0 + side, b - way * 8.0 - side, color);
        }
        if let Some(any) = self.box_of("*") {
            ui.draw_border(any, 1.0, p.field_border);
            let at = Vec2::new(any.x + 12.0, any.y + any.h / 2.0 + 4.0);
            ui.draw_text("any", at, small, p.text_muted);
        }
        for s in &self.show.states {
            let Some(b) = self.box_of(&s.name) else {
                continue;
            };
            let on = self.show.picked == Some(Picked::State(s.name.clone()));
            let live = self.show.current == s.name;
            ui.draw_background_rounded(b, 6.0, if live { p.accent } else { p.chrome });
            ui.draw_border(
                b,
                if on { 2.0 } else { 1.0 },
                if on { p.accent } else { p.field_border },
            );
            let (first, second) = if live {
                (p.scene_view, p.scene_view)
            } else {
                (p.text, p.text_muted)
            };
            ui.push_clip(Rect::new(b.x, b.y, b.w - 4.0, b.h));
            // The one it begins in has a mark before its name.
            let mut left = b.x + 8.0;
            if s.name == self.show.start {
                ui.render().draw_triangle(
                    Vec2::new(left, b.y + 7.0),
                    Vec2::new(left + 6.0, b.y + 11.0),
                    Vec2::new(left, b.y + 15.0),
                    first,
                );
                left += 10.0;
            }
            ui.draw_text(&s.name, Vec2::new(left, b.y + 15.0), small, first);
            let under = if s.speed == 1.0 {
                s.animation.clone()
            } else {
                format!("{} ×{}", s.animation, s.speed)
            };
            ui.draw_text(&under, Vec2::new(b.x + 8.0, b.y + 29.0), small, second);
            ui.pop_clip();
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
                ui.draw_background_rounded(dot, DOT, p.text_secondary);
            }
        }
        for (i, arrow) in self.show.arrows.iter().enumerate() {
            let Some((a, b)) = self.ends(i) else { continue };
            // Beside its own line, on the side away from the way back:
            // centred over a level one, outward of an upright one.
            let way = (b - a).normalize_or_zero();
            let away = Vec2::new(-way.y, way.x);
            let wide = arrow.label.chars().count() as f32 * small * 0.45;
            let middle = (a + b) / 2.0 + away * 9.0;
            let at = middle + Vec2::new(-wide * (0.5 - away.x * 0.5), 4.0);
            let on = self.show.picked == Some(Picked::Transition(i));
            let text = if on { p.text } else { p.text_secondary };
            ui.draw_text(&arrow.label, at, small, text);
        }
        if let Some(Drag::Link(from, end)) = drag
            && let Some(start) = self.dot_of(&from)
        {
            ui.draw_stroke(&[start, end], 1.5, p.accent);
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(Graph);
