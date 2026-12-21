//! Touch controls' zones (v0.5 H1, ADR-115): fingers taken by buttons
//! and sticks press actions, the other fingers make gestures, the mouse
//! can play a finger.

use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_input::{
    ActionMap, ActionResolver, GestureKind, Input, InputSink, Key, MOUSE_TOUCH_ID, TouchPhase,
    TouchPoint,
};
use ember_scene::prelude::*;
use ember_scene::{TouchControls, TouchZone, TouchZoneKind, route_touch_input};
use ember_servers::{MockAudio, MockRenderer};
use glam::Vec2;
use std::sync::{Arc, Mutex};

fn button(action: &str, rect: Rect) -> TouchZone {
    TouchZone {
        rect,
        kind: TouchZoneKind::Button {
            action: action.into(),
        },
    }
}

fn stick(floating: bool, rect: Rect) -> TouchZone {
    TouchZone {
        rect,
        kind: TouchZoneKind::Joystick {
            floating,
            radius: 50.0,
            dead_zone: 0.2,
            actions: ["left".into(), "right".into(), "up".into(), "down".into()],
        },
    }
}

fn fingers(points: &[(u64, f32, f32, TouchPhase)]) -> Input {
    Input {
        touch_points: points
            .iter()
            .map(|&(id, x, y, p)| TouchPoint::new(id, Vec2::new(x, y), p))
            .collect(),
        ..Default::default()
    }
}

/// Node ids to key zones by.
fn ids(n: usize) -> Vec<NodeId> {
    let mut tree = NodeTree::new();
    (0..n)
        .map(|_| tree.insert(ember_scene::PlainNode::default()))
        .collect()
}

struct Pad {
    controls: TouchControls,
    actions: Option<ActionResolver>,
    zones: Vec<(NodeId, TouchZone)>,
}

impl Pad {
    fn new(zones: Vec<TouchZone>, map: Option<ActionMap>) -> Self {
        let zones = ids(zones.len()).into_iter().zip(zones).collect();
        Self {
            controls: TouchControls::new(),
            actions: map.map(ActionResolver::new),
            zones,
        }
    }

    fn frame(&mut self, mut input: Input) -> Input {
        for (id, z) in &self.zones {
            self.controls.publish(*id, z.clone());
        }
        route_touch_input(&mut self.controls, &mut input, &mut self.actions);
        self.controls.advance(1.0 / 60.0);
        input
    }

    fn state(&self, i: usize) -> ember_scene::TouchState {
        self.controls.state(self.zones[i].0).unwrap()
    }
}

use TouchPhase::*;

#[test]
fn a_button_holds_its_action_while_touched() {
    let mut pad = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        None,
    );
    let i = pad.frame(fingers(&[(1, 50.0, 50.0, Started)]));
    assert!(i.action_pressed("jump"), "no action map needed");
    assert!(pad.state(0).pressed);
    assert_eq!(i.claimed_touches, [1]);
    assert!(i.gestures.is_empty(), "a held finger makes no gesture");
    let i = pad.frame(fingers(&[(1, 50.0, 50.0, Stationary)]));
    assert!(i.action("jump") && !i.action_pressed("jump"));
    // Sliding off lets go; back on presses again.
    let i = pad.frame(fingers(&[(1, 150.0, 50.0, Moved)]));
    assert!(i.action_released("jump") && !pad.state(0).pressed);
    let i = pad.frame(fingers(&[(1, 60.0, 50.0, Moved)]));
    assert!(i.action_pressed("jump"));
    let i = pad.frame(fingers(&[(1, 60.0, 50.0, Ended)]));
    assert!(i.action_released("jump"));
    assert_eq!(pad.state(0).finger, None);
    assert!(i.gestures.is_empty(), "the lift is not a tap either");
}

#[test]
fn a_tap_between_two_frames_presses_for_one_frame() {
    let mut pad = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        None,
    );
    let i = pad.frame(fingers(&[(1, 50.0, 50.0, Ended)]));
    assert!(i.action_pressed("jump"));
    assert!(i.gestures.is_empty(), "the button's tap is not a gesture");
    let i = pad.frame(Input::default());
    assert!(i.action_released("jump"));
    assert!(!pad.state(0).pressed);
}

#[test]
fn keys_and_buttons_press_the_same_action_once() {
    let map = ActionMap::new().with_key("jump", Key::Space);
    let mut pad = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        Some(map),
    );
    let mut input = fingers(&[(1, 50.0, 50.0, Started)]);
    input.keys_down = vec![Key::Space];
    input.keys_pressed = vec![Key::Space];
    let i = pad.frame(input);
    assert_eq!(i.actions.pressed, ["jump"]);
    let mut input = fingers(&[(1, 50.0, 50.0, Ended)]);
    input.keys_down = vec![Key::Space];
    let i = pad.frame(input);
    assert!(i.action("jump") && !i.action_released("jump"));
}

#[test]
fn a_finger_that_slides_onto_a_button_does_not_press_it() {
    let mut pad = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        None,
    );
    pad.frame(fingers(&[(1, 300.0, 50.0, Started)]));
    let i = pad.frame(fingers(&[(1, 50.0, 50.0, Moved)]));
    assert!(!i.action("jump"));
    assert!(i.claimed_touches.is_empty());
    assert_eq!(i.gestures[0].kind, GestureKind::Drag);
}

#[test]
fn a_fixed_stick_reads_its_value_with_a_dead_zone() {
    let mut pad = Pad::new(vec![stick(false, Rect::new(0.0, 0.0, 200.0, 200.0))], None);
    // Middle at (100, 100), radius 50, dead zone 0.2 (10 units).
    pad.frame(fingers(&[(1, 105.0, 100.0, Started)]));
    assert_eq!(pad.state(0).value, Vec2::ZERO, "inside the dead zone");
    assert!(pad.state(0).pressed);
    let i = pad.frame(fingers(&[(1, 130.0, 100.0, Moved)]));
    // 30 of 50 is 0.6; past the dead zone (0.6 - 0.2) / 0.8 = 0.5.
    assert!((pad.state(0).value.x - 0.5).abs() < 1e-5);
    assert!(i.action("right") && i.action_strength("right") > 0.49);
    assert!(!i.action("left"));
    // Far out: clamped to 1, the knob stays on the rim.
    let i = pad.frame(fingers(&[(1, 100.0, 0.0, Moved)]));
    assert_eq!(pad.state(0).value, Vec2::new(0.0, -1.0));
    assert_eq!(pad.state(0).knob, Vec2::new(100.0, 50.0));
    assert!(i.action_pressed("up") && i.action_released("right"));
    assert_eq!(
        i.action_vector("left", "right", "up", "down"),
        Vec2::new(0.0, -1.0)
    );
    let i = pad.frame(fingers(&[(1, 100.0, 0.0, Ended)]));
    assert!(i.action_released("up"));
    assert_eq!(pad.state(0).value, Vec2::ZERO);
    assert_eq!(pad.state(0).knob, Vec2::new(100.0, 100.0));
}

#[test]
fn a_floating_stick_centres_where_the_thumb_lands() {
    let mut pad = Pad::new(vec![stick(true, Rect::new(0.0, 0.0, 400.0, 400.0))], None);
    pad.frame(fingers(&[(1, 300.0, 300.0, Started)]));
    assert_eq!(pad.state(0).center, Vec2::new(300.0, 300.0));
    assert_eq!(pad.state(0).value, Vec2::ZERO);
    pad.frame(fingers(&[(1, 250.0, 300.0, Moved)]));
    assert_eq!(pad.state(0).value, Vec2::new(-1.0, 0.0));
}

#[test]
fn a_stick_and_a_button_work_at_once() {
    let mut pad = Pad::new(
        vec![
            stick(false, Rect::new(0.0, 300.0, 200.0, 200.0)),
            button("jump", Rect::new(600.0, 400.0, 100.0, 100.0)),
        ],
        None,
    );
    pad.frame(fingers(&[(1, 100.0, 400.0, Started)]));
    let i = pad.frame(fingers(&[
        (1, 150.0, 400.0, Moved),
        (2, 650.0, 450.0, Started),
        (3, 400.0, 100.0, Started),
    ]));
    assert!(i.action("right") && i.action_pressed("jump"));
    assert_eq!(i.claimed_touches, [1, 2]);
    // The third finger is free: lifting it taps.
    let i = pad.frame(fingers(&[
        (1, 150.0, 400.0, Stationary),
        (2, 650.0, 450.0, Stationary),
        (3, 400.0, 100.0, Ended),
    ]));
    assert_eq!(i.gestures.len(), 1);
    assert_eq!(i.gestures[0].kind, GestureKind::Tap);
    assert!(i.action("right") && i.action("jump"));
}

#[test]
fn the_zone_published_last_wins_and_a_gone_zone_lets_go() {
    let mut pad = Pad::new(
        vec![
            button("under", Rect::new(0.0, 0.0, 100.0, 100.0)),
            button("over", Rect::new(50.0, 0.0, 100.0, 100.0)),
        ],
        None,
    );
    let i = pad.frame(fingers(&[(1, 75.0, 50.0, Started)]));
    assert!(i.action("over") && !i.action("under"));
    // The top button is no longer published (hidden): it lets go.
    pad.zones.truncate(1);
    let i = pad.frame(fingers(&[(1, 75.0, 50.0, Stationary)]));
    assert!(i.action_released("over"));
    assert!(pad.controls.zones().count() == 1);
}

#[test]
fn the_mouse_plays_a_finger_when_asked() {
    let mut pad = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        None,
    );
    let click = Input {
        mouse_pos: Vec2::new(50.0, 50.0),
        mouse_left_pressed: true,
        mouse_left_down: true,
        ..Default::default()
    };
    assert!(!pad.frame(click.clone()).action("jump"), "off by default");
    assert!(!pad.controls.touch_device());
    let mut pad2 = Pad::new(
        vec![button("jump", Rect::new(0.0, 0.0, 100.0, 100.0))],
        None,
    );
    pad2.controls.set_mouse_touch(true);
    let i = pad2.frame(click);
    assert!(i.action_pressed("jump"));
    assert_eq!(i.claimed_touches, [MOUSE_TOUCH_ID]);
    assert!(pad2.controls.touch_device());
}

// --- In a running loop ---

/// Publishes a button over the top-left quarter and records `jump`.
struct Hud {
    seen: Arc<Mutex<Vec<bool>>>,
}

impl Object for Hud {
    fn class_name() -> &'static str {
        "Hud"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl NodeName for Hud {
    fn name(&self) -> &str {
        "Hud"
    }
    fn set_name(&mut self, _: String) {}
}

impl Node for Hud {
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.seen
            .lock()
            .unwrap()
            .push(ctx.input().action_pressed("jump"));
        let me = ctx.current_id();
        ctx.tree()
            .touch_controls_mut()
            .publish(me, button("jump", Rect::new(0.0, 0.0, 500.0, 500.0)));
    }
}

#[test]
fn a_scene_loop_routes_fingers_to_published_zones() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let tree = NodeTree::with_root(Hud { seen: seen.clone() });
    let mut l = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1000.0, 1000.0),
    )
    .with_mouse_touch(true);
    assert!(l.init());
    l.set_input(Input::default());
    l.process(1.0 / 60.0); // the zone is published
    l.set_input(Input {
        mouse_pos: Vec2::new(100.0, 100.0),
        mouse_left_pressed: true,
        mouse_left_down: true,
        ..Default::default()
    });
    l.process(1.0 / 60.0);
    assert_eq!(*seen.lock().unwrap(), [false, true]);
}
