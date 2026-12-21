//! Gestures from synthetic finger streams (v0.5 H1, ADR-115): timing,
//! thresholds, two fingers, and touch controls' held actions.

use ember_input::{
    ActionMap, ActionResolver, Gesture, GestureKind, GesturePhase, GestureRecognizer, Input, Key,
    StepInput, Swipe, TouchPhase, TouchPoint,
};
use glam::Vec2;

const DT: f64 = 1.0 / 60.0;

fn at(id: u64, x: f32, y: f32, phase: TouchPhase) -> TouchPoint {
    TouchPoint::new(id, Vec2::new(x, y), phase)
}

/// Feeds frames one `DT` apart, from `t`; returns every gesture.
struct Run {
    g: GestureRecognizer,
    t: f64,
    seen: Vec<Gesture>,
}

impl Run {
    fn new() -> Self {
        Self {
            g: GestureRecognizer::default(),
            t: 0.0,
            seen: Vec::new(),
        }
    }

    fn frame(&mut self, touches: &[TouchPoint]) -> Vec<Gesture> {
        let out = self.g.update(touches, self.t);
        self.t += DT;
        self.seen.extend(out.iter().copied());
        out
    }

    fn wait(&mut self, seconds: f64) {
        self.t += seconds;
    }

    fn kinds(&self) -> Vec<(GestureKind, GesturePhase)> {
        self.seen.iter().map(|g| (g.kind, g.phase)).collect()
    }
}

use GestureKind::*;
use GesturePhase::*;

#[test]
fn a_quick_still_touch_is_a_tap() {
    let mut r = Run::new();
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Started)]);
    r.frame(&[at(1, 52.0, 51.0, TouchPhase::Moved)]); // within the slop
    let out = r.frame(&[at(1, 52.0, 51.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds(), [(Tap, Ended)]);
    assert_eq!(out[0].position, Vec2::new(52.0, 51.0));
}

#[test]
fn a_touch_that_starts_and_ends_in_one_frame_still_taps() {
    let mut r = Run::new();
    r.frame(&[at(1, 5.0, 5.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds(), [(Tap, Ended)]);
}

#[test]
fn two_taps_close_in_time_and_place_double_tap() {
    let mut r = Run::new();
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Started)]);
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Ended)]);
    r.wait(0.1);
    r.frame(&[at(2, 60.0, 55.0, TouchPhase::Started)]);
    r.frame(&[at(2, 60.0, 55.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds(), [(Tap, Ended), (Tap, Ended), (DoubleTap, Ended)]);
    // A third tap starts over: no second double tap.
    r.frame(&[at(3, 60.0, 55.0, TouchPhase::Started)]);
    r.frame(&[at(3, 60.0, 55.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds().len(), 4);
}

#[test]
fn taps_too_slow_or_too_far_apart_are_not_a_double_tap() {
    let mut r = Run::new();
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Ended)]);
    r.wait(0.4); // past double_tap_time
    r.frame(&[at(2, 50.0, 50.0, TouchPhase::Ended)]);
    r.frame(&[at(3, 150.0, 50.0, TouchPhase::Ended)]); // past double_tap_slop
    assert_eq!(r.kinds(), [(Tap, Ended), (Tap, Ended), (Tap, Ended)]);
}

#[test]
fn a_finger_held_still_long_presses_once_and_does_not_tap() {
    let mut r = Run::new();
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Started)]);
    r.wait(0.3);
    r.frame(&[at(1, 50.0, 50.0, TouchPhase::Stationary)]);
    assert!(r.seen.is_empty(), "0.3 s is not long yet");
    r.wait(0.3);
    let out = r.frame(&[at(1, 51.0, 50.0, TouchPhase::Moved)]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].kind, LongPress);
    r.frame(&[at(1, 51.0, 50.0, TouchPhase::Stationary)]);
    r.frame(&[at(1, 51.0, 50.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds(), [(LongPress, Ended)]);
}

#[test]
fn a_moving_finger_drags_with_start_and_deltas() {
    let mut r = Run::new();
    r.frame(&[at(1, 10.0, 10.0, TouchPhase::Started)]);
    let out = r.frame(&[at(1, 30.0, 10.0, TouchPhase::Moved)]);
    assert_eq!((out[0].kind, out[0].phase), (Drag, Started));
    assert_eq!(out[0].start, Vec2::new(10.0, 10.0));
    assert_eq!(out[0].delta, Vec2::new(20.0, 0.0));
    assert!(
        r.frame(&[at(1, 30.0, 10.0, TouchPhase::Stationary)])
            .is_empty()
    );
    let out = r.frame(&[at(1, 33.0, 14.0, TouchPhase::Moved)]);
    assert_eq!((out[0].kind, out[0].phase), (Drag, Changed));
    assert_eq!(out[0].delta, Vec2::new(3.0, 4.0));
    r.wait(0.5); // slow: no swipe when it lifts
    r.frame(&[at(1, 33.0, 14.0, TouchPhase::Ended)]);
    assert_eq!(r.kinds(), [(Drag, Started), (Drag, Changed), (Drag, Ended)]);
}

#[test]
fn a_far_fast_stroke_swipes_with_direction_and_speed() {
    let mut r = Run::new();
    r.frame(&[at(1, 100.0, 300.0, TouchPhase::Started)]);
    r.frame(&[at(1, 100.0, 270.0, TouchPhase::Moved)]);
    r.frame(&[at(1, 100.0, 230.0, TouchPhase::Moved)]);
    let out = r.frame(&[at(1, 100.0, 200.0, TouchPhase::Ended)]);
    let swipe = out.iter().find(|g| g.kind == Swipe).expect("a swipe");
    assert_eq!(swipe.direction, Some(Swipe::Up));
    assert_eq!(swipe.delta, Vec2::new(0.0, -100.0));
    // 100 units in 3 frames: 2,000 units a second.
    assert!((swipe.speed() - 2000.0).abs() < 1.0, "{}", swipe.speed());
    assert_eq!(r.kinds().last(), Some(&(Swipe, Ended)));
}

#[test]
fn a_short_or_slow_stroke_does_not_swipe() {
    let mut r = Run::new();
    // Far enough, but slow (40 units over a second).
    r.frame(&[at(1, 0.0, 0.0, TouchPhase::Started)]);
    for i in 1..=10 {
        r.wait(0.1);
        r.frame(&[at(1, 4.0 * i as f32, 0.0, TouchPhase::Moved)]);
    }
    r.frame(&[at(1, 40.0, 0.0, TouchPhase::Ended)]);
    // Fast, but short (20 units).
    r.frame(&[at(2, 0.0, 0.0, TouchPhase::Started)]);
    r.frame(&[at(2, 20.0, 0.0, TouchPhase::Ended)]);
    assert!(!r.seen.iter().any(|g| g.kind == Swipe));
}

#[test]
fn a_cancelled_finger_neither_taps_nor_swipes() {
    let mut r = Run::new();
    r.frame(&[at(1, 0.0, 0.0, TouchPhase::Started)]);
    r.frame(&[at(1, 0.0, 0.0, TouchPhase::Cancelled)]);
    r.frame(&[at(2, 0.0, 0.0, TouchPhase::Started)]);
    r.frame(&[at(2, 90.0, 0.0, TouchPhase::Cancelled)]);
    assert_eq!(r.kinds(), [(Drag, Started), (Drag, Ended)]);
    // A finger the backend stops reporting is cancelled too.
    r.frame(&[at(3, 0.0, 0.0, TouchPhase::Started)]);
    r.frame(&[]);
    assert_eq!(r.g.fingers(), 0);
    assert_eq!(r.kinds().len(), 2);
}

#[test]
fn two_fingers_spreading_pinch_with_a_scale() {
    let mut r = Run::new();
    r.frame(&[
        at(1, 100.0, 100.0, TouchPhase::Started),
        at(2, 200.0, 100.0, TouchPhase::Started),
    ]);
    let out = r.frame(&[
        at(1, 50.0, 100.0, TouchPhase::Moved),
        at(2, 250.0, 100.0, TouchPhase::Moved),
    ]);
    assert_eq!(out.len(), 1, "the middle did not move: no pan");
    assert_eq!((out[0].kind, out[0].phase), (Pinch, Started));
    assert_eq!(out[0].scale, 2.0);
    assert_eq!(out[0].position, Vec2::new(150.0, 100.0));
    let out = r.frame(&[
        at(1, 75.0, 100.0, TouchPhase::Moved),
        at(2, 225.0, 100.0, TouchPhase::Moved),
    ]);
    assert_eq!(
        (out[0].kind, out[0].phase, out[0].scale),
        (Pinch, Changed, 1.5)
    );
    let out = r.frame(&[
        at(1, 75.0, 100.0, TouchPhase::Ended),
        at(2, 225.0, 100.0, TouchPhase::Stationary),
    ]);
    assert_eq!(
        (out[0].kind, out[0].phase, out[0].scale),
        (Pinch, Ended, 1.5)
    );
    // The finger left behind is spent: lifting it taps nothing.
    r.frame(&[at(2, 225.0, 100.0, TouchPhase::Ended)]);
    assert!(!r.seen.iter().any(|g| matches!(g.kind, Tap | Drag | Swipe)));
}

#[test]
fn two_fingers_moving_together_pan() {
    let mut r = Run::new();
    r.frame(&[
        at(1, 100.0, 100.0, TouchPhase::Started),
        at(2, 200.0, 100.0, TouchPhase::Started),
    ]);
    let out = r.frame(&[
        at(1, 100.0, 120.0, TouchPhase::Moved),
        at(2, 200.0, 120.0, TouchPhase::Moved),
    ]);
    assert_eq!((out[0].kind, out[0].phase), (Pan, Started));
    assert_eq!(out[0].delta, Vec2::new(0.0, 20.0));
    let out = r.frame(&[
        at(1, 105.0, 120.0, TouchPhase::Moved),
        at(2, 205.0, 120.0, TouchPhase::Moved),
    ]);
    assert_eq!((out[0].kind, out[0].phase), (Pan, Changed));
    assert_eq!(out[0].delta, Vec2::new(5.0, 0.0));
    assert_eq!(out[0].start, Vec2::new(150.0, 100.0));
    let out = r.frame(&[]);
    assert_eq!((out[0].kind, out[0].phase), (Pan, Ended));
    assert!(!r.seen.iter().any(|g| g.kind == Pinch));
}

#[test]
fn a_second_finger_ends_the_first_ones_drag() {
    let mut r = Run::new();
    r.frame(&[at(1, 0.0, 0.0, TouchPhase::Started)]);
    r.frame(&[at(1, 30.0, 0.0, TouchPhase::Moved)]);
    r.frame(&[
        at(1, 30.0, 0.0, TouchPhase::Stationary),
        at(2, 130.0, 0.0, TouchPhase::Started),
    ]);
    assert_eq!(r.kinds(), [(Drag, Started), (Drag, Ended)]);
    // Three fingers: the third is ignored, the pair goes on.
    r.frame(&[
        at(1, 30.0, 0.0, TouchPhase::Stationary),
        at(2, 130.0, 0.0, TouchPhase::Stationary),
        at(3, 300.0, 300.0, TouchPhase::Started),
    ]);
    r.frame(&[
        at(1, 30.0, 0.0, TouchPhase::Stationary),
        at(2, 130.0, 0.0, TouchPhase::Stationary),
        at(3, 300.0, 300.0, TouchPhase::Ended),
    ]);
    assert_eq!(r.kinds().len(), 2);
}

#[test]
fn kinds_and_phases_have_script_names() {
    for k in GestureKind::ALL {
        assert_eq!(GestureKind::from_name(k.name()), Some(k));
    }
    assert_eq!(GestureKind::DoubleTap.name(), "double_tap");
    assert_eq!(GesturePhase::Changed.name(), "changed");
}

#[test]
fn touch_controls_hold_actions_through_the_resolver() {
    let map = ActionMap::new().with_key("jump", Key::Space);
    let mut r = ActionResolver::new(map);
    let held = |s: f32| vec![("jump".to_string(), s), ("fire".to_string(), s)];

    let mut input = Input::default();
    r.resolve_with(&mut input, &held(1.0));
    assert!(input.action_pressed("jump") && input.action_pressed("fire"));
    // The key joins in: no second press.
    let mut input = Input {
        keys_down: vec![Key::Space],
        ..Default::default()
    };
    r.resolve_with(&mut input, &held(1.0));
    assert!(input.action("jump") && !input.action_pressed("jump"));
    assert!(input.action("fire") && !input.action_pressed("fire"));
    // A joystick half pushed: strength, not down.
    let mut input = Input::default();
    r.resolve_with(&mut input, &held(0.3));
    assert!(input.action_released("jump") && input.action_released("fire"));
    assert_eq!(input.action_strength("fire"), 0.3);
    assert_eq!(input.action_axis("jump", "fire"), 0.0);
    let mut input = Input::default();
    r.resolve(&mut input);
    assert!(input.actions.down.is_empty() && input.actions.strength.is_empty());
}

#[test]
fn a_claimed_finger_makes_no_swipe() {
    let map = ActionMap::new().with_swipe("dash", Swipe::Right);
    let mut r = ActionResolver::new(map);
    for (x, phase) in [(0.0, TouchPhase::Started), (200.0, TouchPhase::Moved)] {
        let mut input = Input {
            touch_points: vec![at(4, x, 0.0, phase)],
            claimed_touches: vec![4],
            ..Default::default()
        };
        r.resolve(&mut input);
        assert!(input.swipe().is_none());
    }
}

#[test]
fn a_gesture_waits_for_a_fixed_step() {
    let mut s = StepInput::new();
    let tap = Gesture::new(Tap, Ended, Vec2::ZERO);
    s.feed(&Input {
        gestures: vec![tap],
        ..Default::default()
    });
    s.feed(&Input::default());
    assert_eq!(s.input().gesture(Tap), Some(&tap));
    s.stepped();
    assert!(s.input().gestures.is_empty());
}
