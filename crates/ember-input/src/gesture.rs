//! Touch gestures (v0.5 H1, ADR-115): taps, double taps, long presses,
//! swipes, drags, pinches and two-finger pans, read from the fingers
//! frame after frame.
//!
//! A [`GestureRecognizer`] is fed every frame's [`TouchPoint`]s and the
//! clock, and returns the [`Gesture`]s that frame produced. `SceneLoop`
//! runs one and puts its result in [`Input::gestures`](crate::Input::gestures);
//! a test feeds one by hand:
//!
//! ```
//! # use ember_input::{GestureKind, GestureRecognizer, TouchPhase, TouchPoint};
//! # use glam::Vec2;
//! let mut g = GestureRecognizer::default();
//! let at = Vec2::new(40.0, 40.0);
//! g.update(&[TouchPoint::new(1, at, TouchPhase::Started)], 0.0);
//! let found = g.update(&[TouchPoint::new(1, at, TouchPhase::Ended)], 0.1);
//! assert_eq!(found[0].kind, GestureKind::Tap);
//! ```
//!
//! One finger makes taps, double taps, long presses, drags and swipes.
//! Two fingers make pinches and pans (both at once is fine: a map zooms
//! and moves); once a second finger is down, neither finger taps or
//! drags until it lifts. A third finger is ignored.

use crate::action::Swipe;
use crate::touch::{TouchPhase, TouchPoint};
use glam::Vec2;

/// What a [`Gesture`] is.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GestureKind {
    /// A finger touched and lifted quickly without moving.
    Tap,
    /// A second tap close to the first, soon after it. The second tap is
    /// also reported as a [`Tap`](Self::Tap), on the same frame.
    DoubleTap,
    /// A finger held still for [`GestureConfig::long_press_time`].
    LongPress,
    /// A finger moved far and fast, then lifted.
    Swipe,
    /// One finger moving: started, changed each frame it moves, ended.
    Drag,
    /// Two fingers moving apart or together.
    Pinch,
    /// Two fingers moving the same way.
    Pan,
}

impl GestureKind {
    /// Every kind, in the order above.
    pub const ALL: [Self; 7] = [
        Self::Tap,
        Self::DoubleTap,
        Self::LongPress,
        Self::Swipe,
        Self::Drag,
        Self::Pinch,
        Self::Pan,
    ];

    /// Its name for scripts: `tap`, `double_tap`, `long_press`,
    /// `swipe`, `drag`, `pinch` or `pan`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tap => "tap",
            Self::DoubleTap => "double_tap",
            Self::LongPress => "long_press",
            Self::Swipe => "swipe",
            Self::Drag => "drag",
            Self::Pinch => "pinch",
            Self::Pan => "pan",
        }
    }

    /// The kind named `name` ([`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Where a gesture is in its life. A gesture of one moment (tap, double
/// tap, long press, swipe) arrives once, as `Ended`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GesturePhase {
    /// The first frame of a drag, pinch or pan.
    Started,
    /// A later frame where it moved.
    Changed,
    /// Its last frame (a finger lifted), or a gesture of one moment.
    Ended,
}

impl GesturePhase {
    /// Its name for scripts: `started`, `changed` or `ended`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Changed => "changed",
            Self::Ended => "ended",
        }
    }
}

/// One gesture event of a frame. Positions are in screen (canvas)
/// units, like the touches'.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gesture {
    pub kind: GestureKind,
    pub phase: GesturePhase,
    /// Where it is now: the finger, or the middle of two fingers.
    pub position: Vec2,
    /// Where it began: where the finger touched down, or the middle of
    /// the two fingers when the second one did.
    pub start: Vec2,
    /// A drag's or a pan's movement since the last frame; a swipe's
    /// whole movement, from `start` to `position`.
    pub delta: Vec2,
    /// A swipe's speed, in units a second, as the finger left the
    /// screen. Zero for the others.
    pub velocity: Vec2,
    /// A pinch's size: the fingers' distance now over their distance at
    /// the start (above 1 spreads, below 1 squeezes). 1 for the others.
    pub scale: f32,
    /// A swipe's direction: the way it was going as it lifted.
    pub direction: Option<Swipe>,
}

impl Gesture {
    /// A gesture at `position`, begun there, with nothing else.
    pub fn new(kind: GestureKind, phase: GesturePhase, position: Vec2) -> Self {
        Self {
            kind,
            phase,
            position,
            start: position,
            delta: Vec2::ZERO,
            velocity: Vec2::ZERO,
            scale: 1.0,
            direction: None,
        }
    }

    /// A swipe's speed, in units a second.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }
}

/// The thresholds a [`GestureRecognizer`] goes by, in screen units and
/// seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureConfig {
    /// How far a finger may move and still tap or long press; past it,
    /// it drags.
    pub tap_slop: f32,
    /// How long a finger held still takes to long press. A finger held
    /// longer does not tap when it lifts.
    pub long_press_time: f64,
    /// How soon after a tap a second one makes a double tap.
    pub double_tap_time: f64,
    /// How close to the first tap the second must land.
    pub double_tap_slop: f32,
    /// How far a finger must travel for a swipe.
    pub swipe_distance: f32,
    /// How fast it must be going as it lifts, in units a second.
    pub swipe_speed: f32,
    /// How much two fingers' distance (pinch) or middle (pan) must change
    /// before it counts.
    pub two_finger_slop: f32,
}

impl GestureConfig {
    /// The time over which a swipe's speed is measured, back from when
    /// the finger lifts.
    pub const SPEED_WINDOW: f64 = 0.1;
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self {
            tap_slop: 10.0,
            long_press_time: 0.5,
            double_tap_time: 0.3,
            double_tap_slop: 24.0,
            swipe_distance: 32.0,
            swipe_speed: 300.0,
            two_finger_slop: 8.0,
        }
    }
}

/// One finger the recogniser follows.
#[derive(Debug, Clone)]
struct Finger {
    id: u64,
    start: Vec2,
    start_time: f64,
    pos: Vec2,
    /// Where it was last frame.
    prev: Vec2,
    /// Recent `(time, position)`s, for a swipe's speed.
    samples: Vec<(f64, Vec2)>,
    dragging: bool,
    long_pressed: bool,
    /// Part of a two-finger gesture, now or before: no tap, drag or swipe.
    spent: bool,
}

/// Two fingers together.
#[derive(Debug, Clone, Copy)]
struct Pair {
    a: u64,
    b: u64,
    start_distance: f32,
    start_center: Vec2,
    last_distance: f32,
    last_center: Vec2,
    pinching: bool,
    panning: bool,
}

/// Turns touches into [`Gesture`]s. See the [module](self).
#[derive(Debug, Clone, Default)]
pub struct GestureRecognizer {
    pub config: GestureConfig,
    fingers: Vec<Finger>,
    pair: Option<Pair>,
    /// The last tap that may still become a double tap.
    last_tap: Option<(f64, Vec2)>,
}

fn ended(phase: TouchPhase) -> bool {
    matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
}

impl GestureRecognizer {
    pub fn new(config: GestureConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// Fingers it follows now.
    pub fn fingers(&self) -> usize {
        self.fingers.len()
    }

    /// Forget every finger: a drag, pinch or pan under way ends (and is
    /// returned), no tap fires.
    pub fn cancel(&mut self) -> Vec<Gesture> {
        let ids: Vec<u64> = self.fingers.iter().map(|f| f.id).collect();
        let mut out = Vec::new();
        for id in ids {
            self.lift(id, None, 0.0, false, &mut out);
        }
        out
    }

    /// This frame's gestures, from its `touches` (each finger at most
    /// once) at the time `now`, in seconds. A finger missing from
    /// `touches` that was there before counts as cancelled.
    pub fn update(&mut self, touches: &[TouchPoint], now: f64) -> Vec<Gesture> {
        let mut out = Vec::new();
        // 1. New fingers, and where every finger is.
        for t in touches {
            match self.fingers.iter_mut().find(|f| f.id == t.id) {
                Some(f) => {
                    f.prev = f.pos;
                    f.pos = t.position;
                    f.samples.push((now, t.position));
                    f.samples
                        .retain(|(at, _)| now - at <= GestureConfig::SPEED_WINDOW * 2.0);
                }
                None if t.phase != TouchPhase::Cancelled => self.add(t, now, &mut out),
                None => {}
            }
        }
        // 2. One finger: drags and long presses.
        let slop = self.config.tap_slop;
        let long = self.config.long_press_time;
        for f in self.fingers.iter_mut().filter(|f| !f.spent) {
            let last = f.prev;
            if !f.dragging && f.pos.distance(f.start) > slop {
                f.dragging = true;
                let mut g = Gesture::new(GestureKind::Drag, GesturePhase::Started, f.pos);
                g.start = f.start;
                g.delta = f.pos - f.start;
                out.push(g);
            } else if f.dragging && f.pos != last {
                let mut g = Gesture::new(GestureKind::Drag, GesturePhase::Changed, f.pos);
                g.start = f.start;
                g.delta = f.pos - last;
                out.push(g);
            }
            let lifting = touches.iter().any(|t| t.id == f.id && ended(t.phase));
            if !f.dragging && !f.long_pressed && !lifting && now - f.start_time >= long {
                f.long_pressed = true;
                let mut g = Gesture::new(GestureKind::LongPress, GesturePhase::Ended, f.pos);
                g.start = f.start;
                out.push(g);
            }
        }
        // 3. Two fingers: pinches and pans.
        self.track_pair(&mut out);
        // 4. Fingers that lifted, or that the backend stopped reporting.
        let gone: Vec<(u64, Option<Vec2>, bool)> = self
            .fingers
            .iter()
            .filter_map(|f| match touches.iter().find(|t| t.id == f.id) {
                Some(t) if ended(t.phase) => {
                    Some((f.id, Some(t.position), t.phase == TouchPhase::Ended))
                }
                Some(_) => None,
                None => Some((f.id, None, false)),
            })
            .collect();
        for (id, at, lifted) in gone {
            self.lift(id, at, now, lifted, &mut out);
        }
        out
    }

    fn add(&mut self, t: &TouchPoint, now: f64, out: &mut Vec<Gesture>) {
        let spent = !self.fingers.is_empty();
        self.fingers.push(Finger {
            id: t.id,
            start: t.position,
            start_time: now,
            pos: t.position,
            prev: t.position,
            samples: vec![(now, t.position)],
            dragging: false,
            long_pressed: false,
            spent,
        });
        if !spent || self.pair.is_some() {
            return;
        }
        // A second finger: the first one's drag ends, both are spent.
        for f in &mut self.fingers {
            if f.dragging && !f.spent {
                let mut g = Gesture::new(GestureKind::Drag, GesturePhase::Ended, f.pos);
                g.start = f.start;
                out.push(g);
            }
            f.spent = true;
        }
        let (a, b) = (&self.fingers[0], &self.fingers[1]);
        let distance = a.pos.distance(b.pos);
        let center = (a.pos + b.pos) / 2.0;
        self.pair = Some(Pair {
            a: a.id,
            b: b.id,
            start_distance: distance,
            start_center: center,
            last_distance: distance,
            last_center: center,
            pinching: false,
            panning: false,
        });
    }

    fn track_pair(&mut self, out: &mut Vec<Gesture>) {
        let Some(pair) = &mut self.pair else {
            return;
        };
        let pos = |id: u64| self.fingers.iter().find(|f| f.id == id).map(|f| f.pos);
        let (Some(a), Some(b)) = (pos(pair.a), pos(pair.b)) else {
            return;
        };
        let distance = a.distance(b);
        let center = (a + b) / 2.0;
        let slop = self.config.two_finger_slop;
        let scale = distance / pair.start_distance.max(1.0);
        let pinch = |phase| {
            let mut g = Gesture::new(GestureKind::Pinch, phase, center);
            g.start = pair.start_center;
            g.scale = scale;
            g
        };
        if !pair.pinching && (distance - pair.start_distance).abs() >= slop {
            pair.pinching = true;
            out.push(pinch(GesturePhase::Started));
        } else if pair.pinching && distance != pair.last_distance {
            out.push(pinch(GesturePhase::Changed));
        }
        let pan = |phase, delta| {
            let mut g = Gesture::new(GestureKind::Pan, phase, center);
            g.start = pair.start_center;
            g.delta = delta;
            g
        };
        if !pair.panning && center.distance(pair.start_center) >= slop {
            pair.panning = true;
            out.push(pan(GesturePhase::Started, center - pair.start_center));
        } else if pair.panning && center != pair.last_center {
            out.push(pan(GesturePhase::Changed, center - pair.last_center));
        }
        pair.last_distance = distance;
        pair.last_center = center;
    }

    /// Finger `id` is gone: at `at` (its last place when `None`), lifted
    /// (`true`) or cancelled.
    fn lift(&mut self, id: u64, at: Option<Vec2>, now: f64, lifted: bool, out: &mut Vec<Gesture>) {
        let Some(i) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let f = self.fingers.remove(i);
        let pos = at.unwrap_or(f.pos);
        if let Some(pair) = self.pair.filter(|p| p.a == id || p.b == id) {
            let end = |kind| {
                let mut g = Gesture::new(kind, GesturePhase::Ended, pair.last_center);
                g.start = pair.start_center;
                g
            };
            if pair.pinching {
                let mut g = end(GestureKind::Pinch);
                g.scale = pair.last_distance / pair.start_distance.max(1.0);
                out.push(g);
            }
            if pair.panning {
                out.push(end(GestureKind::Pan));
            }
            self.pair = None;
        }
        if f.spent {
            return;
        }
        if f.dragging {
            let mut g = Gesture::new(GestureKind::Drag, GesturePhase::Ended, pos);
            g.start = f.start;
            out.push(g);
            if lifted {
                self.swipe(&f, pos, now, out);
            }
        } else if lifted && !f.long_pressed {
            out.push(Gesture::new(GestureKind::Tap, GesturePhase::Ended, pos));
            let double = self.last_tap.is_some_and(|(at, p)| {
                now - at <= self.config.double_tap_time
                    && p.distance(pos) <= self.config.double_tap_slop
            });
            if double {
                out.push(Gesture::new(
                    GestureKind::DoubleTap,
                    GesturePhase::Ended,
                    pos,
                ));
                self.last_tap = None;
            } else {
                self.last_tap = Some((now, pos));
            }
        }
    }

    fn swipe(&self, f: &Finger, pos: Vec2, now: f64, out: &mut Vec<Gesture>) {
        let total = pos - f.start;
        if total.length() < self.config.swipe_distance {
            return;
        }
        // The oldest place within the window: the speed as it lifted.
        let (then, from) = f
            .samples
            .iter()
            .find(|(at, _)| now - at <= GestureConfig::SPEED_WINDOW && *at < now)
            .copied()
            .unwrap_or((f.start_time, f.start));
        let dt = (now - then).max(1.0 / 60.0) as f32;
        let velocity = (pos - from) / dt;
        if velocity.length() < self.config.swipe_speed || velocity == Vec2::ZERO {
            return;
        }
        let mut g = Gesture::new(GestureKind::Swipe, GesturePhase::Ended, pos);
        g.start = f.start;
        g.delta = total;
        g.velocity = velocity;
        g.direction = Some(Swipe::of(velocity));
        out.push(g);
    }
}
