//! Touch controls and gestures, the tree's side (v0.5 H1, ADR-115).
//!
//! On-screen controls (`TouchButton`, `TouchJoystick` in `ember-ui`)
//! **publish** a [`TouchZone`] each frame: where they are and what they
//! press. Before the next frame's nodes run, the loop **routes** that
//! frame's fingers through the zones ([`TouchControls::route`]):
//!
//! 1. the mouse plays a finger, if the project asks for it
//!    ([`MouseTouch`]);
//! 2. a finger that lands in a zone belongs to that control until it
//!    lifts (the zone published last wins where two overlap); each
//!    control works out its [`TouchState`] (pressed, the stick's value);
//! 3. the controls' actions are held: the action map presses them like
//!    keys ([`ActionResolver::resolve_with`]), so the same game code
//!    runs with a keyboard, a pad and a touch screen;
//! 4. the other fingers go through a [`GestureRecognizer`] into
//!    [`Input::gestures`].
//!
//! Zones lag a frame behind (they are where the controls were laid out
//! last frame); the fingers do not. A zone not published again before
//! the next route is gone (its control was hidden or removed), and its
//! finger with it.

use crate::NodeId;
use ember_core::math::Rect;
use ember_input::{ActionMap, ActionResolver, GestureRecognizer, Input, MouseTouch, TouchPhase};
use glam::Vec2;

/// What a touch control presses.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TouchZoneKind {
    /// Holds `action` while a finger is on it. A finger that slides off
    /// lets go; it is still the button's until it lifts.
    Button { action: String },
    /// A thumb stick. With `floating`, the stick's middle is where the
    /// thumb lands anywhere in the zone; else the zone's middle. Its
    /// value is the thumb's offset over `radius`, at most 1 long, zero
    /// inside `dead_zone` (a fraction of `radius`) and growing from
    /// there. `actions` (left, right, up, down; empty for none) are held
    /// as strong as the stick is pushed their way.
    Joystick {
        floating: bool,
        radius: f32,
        dead_zone: f32,
        actions: [String; 4],
    },
}

/// Where a control takes fingers, in screen (canvas) units, and what
/// it presses.
#[derive(Debug, Clone, PartialEq)]
pub struct TouchZone {
    pub rect: Rect,
    pub kind: TouchZoneKind,
}

/// What one control's finger is doing, after a route.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TouchState {
    /// The finger it holds, if any.
    pub finger: Option<u64>,
    /// A button: the finger is on it. A joystick: a finger holds it.
    pub pressed: bool,
    /// A joystick's value: each part -1 to 1, `y` down like the screen,
    /// never longer than 1. Zero for a button.
    pub value: Vec2,
    /// A joystick's middle, in screen units: where the thumb landed when
    /// floating. The zone's middle while nothing holds it.
    pub center: Vec2,
    /// Where the knob is drawn: the thumb, kept within `radius` of
    /// `center`.
    pub knob: Vec2,
}

#[derive(Debug, Clone)]
struct Entry {
    id: NodeId,
    zone: TouchZone,
    state: TouchState,
    /// Published since the last route.
    fresh: bool,
}

/// The tree's touch controls, gesture recogniser and mouse finger. See
/// the [module](self).
#[derive(Debug, Clone, Default)]
pub struct TouchControls {
    zones: Vec<Entry>,
    gestures: GestureRecognizer,
    mouse: MouseTouch,
    mouse_touch: bool,
    touch_seen: bool,
    /// The fingers down at the last route: one already known is not
    /// new, and no control takes it.
    known: Vec<u64>,
    /// Seconds of real time ([`advance`](Self::advance)): gestures time
    /// themselves by it, paused or slowed down or not.
    clock: f64,
}

/// What a route gives the action map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TouchFrame {
    /// `(action, strength)` the controls hold this frame.
    pub held: Vec<(String, f32)>,
}

impl TouchControls {
    pub fn new() -> Self {
        Self::default()
    }

    /// Let the left mouse button play one finger (the project's
    /// `mouse_touch`), or not (the default).
    pub fn set_mouse_touch(&mut self, on: bool) {
        self.mouse_touch = on;
        if !on {
            self.mouse = MouseTouch::new();
        }
    }

    pub fn mouse_touch(&self) -> bool {
        self.mouse_touch
    }

    /// Whether this is a touch screen, as far as can be told: a real
    /// finger has touched it, or the mouse plays one. Controls shown
    /// only on touch screens go by it.
    pub fn touch_device(&self) -> bool {
        self.touch_seen || self.mouse_touch
    }

    /// Add `dt` seconds of real time to the gestures' clock. The loop
    /// calls it once a frame, before `process`.
    pub fn advance(&mut self, dt: f32) {
        self.clock += f64::from(dt.max(0.0));
    }

    /// The gestures' thresholds ([`ember_input::GestureConfig`]).
    pub fn gesture_config_mut(&mut self) -> &mut ember_input::GestureConfig {
        &mut self.gestures.config
    }

    /// The control `id` takes fingers in `zone` from the next route on.
    /// Its state goes on if the zone's kind did not change.
    pub fn publish(&mut self, id: NodeId, zone: TouchZone) {
        match self.zones.iter().position(|e| e.id == id) {
            Some(i) => {
                let e = &mut self.zones[i];
                if std::mem::discriminant(&e.zone.kind) != std::mem::discriminant(&zone.kind) {
                    e.state = TouchState::default();
                }
                e.zone = zone;
                e.fresh = true;
                // The last published wins where zones overlap: keep
                // publication order.
                let e = self.zones.remove(i);
                self.zones.push(e);
            }
            None => self.zones.push(Entry {
                id,
                state: TouchState {
                    center: zone.rect.center(),
                    knob: zone.rect.center(),
                    ..TouchState::default()
                },
                zone,
                fresh: true,
            }),
        }
    }

    /// The state of the control `id` after the last route; `None` for a
    /// control that never published.
    pub fn state(&self, id: NodeId) -> Option<TouchState> {
        self.zones.iter().find(|e| e.id == id).map(|e| e.state)
    }

    /// Every zone, in publication order.
    pub fn zones(&self) -> impl Iterator<Item = (NodeId, &TouchZone)> {
        self.zones.iter().map(|e| (e.id, &e.zone))
    }

    /// Route this frame's fingers (see the [module](self)): the mouse
    /// finger added, `input.claimed_touches` and `input.gestures`
    /// filled. Returns what the controls hold, for the action map.
    pub fn route(&mut self, input: &mut Input) -> TouchFrame {
        if self.mouse_touch {
            self.mouse.apply(input);
        }
        if input
            .touch_points
            .iter()
            .any(|t| t.id != ember_input::MOUSE_TOUCH_ID)
        {
            self.touch_seen = true;
        }
        // Zones not published since the last route are gone.
        self.zones.retain(|e| e.fresh);
        for e in &mut self.zones {
            e.fresh = false;
        }
        // New fingers go to the topmost zone they land in.
        let mut landed = Vec::new();
        for t in &input.touch_points {
            if t.phase == TouchPhase::Cancelled
                || self.zones.iter().any(|e| e.state.finger == Some(t.id))
            {
                continue;
            }
            // Only a finger that just landed: one that slides onto a
            // control from elsewhere stays what it was.
            if self.known.contains(&t.id) {
                continue;
            }
            if let Some(e) = self
                .zones
                .iter_mut()
                .rev()
                .find(|e| e.state.finger.is_none() && e.zone.rect.contains(t.position))
            {
                e.state.finger = Some(t.id);
                landed.push(t.id);
                e.state.center = match e.zone.kind {
                    TouchZoneKind::Joystick { floating: true, .. } => t.position,
                    _ => e.zone.rect.center(),
                };
            }
        }
        // Each control follows its finger.
        let mut frame = TouchFrame::default();
        input.claimed_touches.clear();
        for e in &mut self.zones {
            let finger = e
                .state
                .finger
                .and_then(|id| input.touch_points.iter().find(|t| t.id == id));
            let Some(t) = finger.copied() else {
                release(e);
                continue;
            };
            input.claimed_touches.push(t.id);
            match t.phase {
                // A tap that landed and lifted between two frames (a quick
                // click, a quick finger) still presses for one frame; the
                // next route lets go, as the finger is gone.
                TouchPhase::Ended if landed.contains(&t.id) => {
                    follow(e, t.position, &mut frame);
                    e.state.finger = None;
                }
                TouchPhase::Ended | TouchPhase::Cancelled => release(e),
                _ => follow(e, t.position, &mut frame),
            }
        }
        // The other fingers make gestures.
        let free: Vec<_> = input
            .touch_points
            .iter()
            .filter(|t| !input.claimed_touches.contains(&t.id))
            .copied()
            .collect();
        input.gestures = self.gestures.update(&free, self.clock);
        self.known = input
            .touch_points
            .iter()
            .filter(|t| !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled))
            .map(|t| t.id)
            .collect();
        frame
    }
}

fn release(e: &mut Entry) {
    let center = e.zone.rect.center();
    e.state = TouchState {
        center,
        knob: center,
        ..TouchState::default()
    };
}

fn follow(e: &mut Entry, at: Vec2, frame: &mut TouchFrame) {
    match &e.zone.kind {
        TouchZoneKind::Button { action } => {
            e.state.pressed = e.zone.rect.contains(at);
            if e.state.pressed && !action.is_empty() {
                frame.held.push((action.clone(), 1.0));
            }
        }
        TouchZoneKind::Joystick {
            radius,
            dead_zone,
            actions,
            ..
        } => {
            let radius = radius.max(1.0);
            let offset = (at - e.state.center).clamp_length_max(radius);
            e.state.pressed = true;
            e.state.knob = e.state.center + offset;
            let length = offset.length() / radius;
            let zone = dead_zone.clamp(0.0, 0.95);
            e.state.value = if length <= zone {
                Vec2::ZERO
            } else {
                offset.normalize() * ((length - zone) / (1.0 - zone)).min(1.0)
            };
            let v = e.state.value;
            for (action, strength) in actions.iter().zip([-v.x, v.x, -v.y, v.y]) {
                if !action.is_empty() && strength > 0.0 {
                    frame.held.push((action.clone(), strength));
                }
            }
        }
    }
}

/// Route `input`'s fingers through `tree`'s touch controls and resolve
/// its actions: what `SceneLoop` and the editor's Play do before every
/// frame. With no action map but a control holding an action, an empty
/// map is made, so `input.pressed("jump")` works with touch alone.
pub fn route_touch_input(
    controls: &mut TouchControls,
    input: &mut Input,
    actions: &mut Option<ActionResolver>,
) {
    let frame = controls.route(input);
    if actions.is_none() && !frame.held.is_empty() {
        *actions = Some(ActionResolver::new(ActionMap::new()));
    }
    if let Some(resolver) = actions {
        resolver.resolve_with(input, &frame.held);
    }
}
