//! Touch input. v0.1 models per-point lifecycle so games that drag
//! (Freecell, jade-garden) can track a finger; games that just tap
//! should prefer `Input::primary_action()`.

use glam::Vec2;

/// The current lifecycle state of a touch point.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchPhase {
    /// The finger touched the screen this frame.
    Started,
    /// The finger is still down and has moved since last frame.
    Moved,
    /// The finger is still down and has not moved this frame.
    Stationary,
    /// The finger lifted off this frame.
    Ended,
    /// The system cancelled tracking (e.g. an incoming call).
    Cancelled,
}

/// One touch point, keyed by `id` across frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchPoint {
    pub id: u64,
    pub position: Vec2,
    pub phase: TouchPhase,
}

impl TouchPoint {
    pub fn new(id: u64, position: Vec2, phase: TouchPhase) -> Self {
        Self {
            id,
            position,
            phase,
        }
    }
}

/// The id of the finger the mouse plays ([`MouseTouch`]): no real
/// finger has it.
pub const MOUSE_TOUCH_ID: u64 = u64::MAX;

/// Makes the left mouse button one finger (v0.5 H1, ADR-115): press,
/// move and release become a [`TouchPoint`] with id [`MOUSE_TOUCH_ID`],
/// so touch controls and gestures can be tried with a mouse. The
/// project's `mouse_touch` setting turns it on.
///
/// It stays out of the way of real fingers: while one is down the mouse
/// adds nothing (a phone's browser also sends a mouse click for the
/// first finger), and a mouse finger under way is cancelled.
#[derive(Debug, Clone, Default)]
pub struct MouseTouch {
    /// Where the mouse finger was last frame, while the button is held.
    last: Option<Vec2>,
}

impl MouseTouch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the mouse is playing a finger now.
    pub fn is_down(&self) -> bool {
        self.last.is_some()
    }

    /// Add the mouse's finger to `input.touch_points`.
    pub fn apply(&mut self, input: &mut crate::Input) {
        let real = input.touch_points.iter().any(|t| t.id != MOUSE_TOUCH_ID);
        let at = input.mouse_pos;
        let point = |phase| TouchPoint::new(MOUSE_TOUCH_ID, at, phase);
        if real {
            if let Some(last) = self.last.take() {
                let gone = TouchPoint::new(MOUSE_TOUCH_ID, last, TouchPhase::Cancelled);
                input.touch_points.push(gone);
            }
            return;
        }
        let down = input.mouse_left_down || input.mouse_left_pressed;
        match self.last {
            Some(_) if input.mouse_left_released || !down => {
                input.touch_points.push(point(TouchPhase::Ended));
                self.last = None;
            }
            Some(last) => {
                let phase = if at == last {
                    TouchPhase::Stationary
                } else {
                    TouchPhase::Moved
                };
                input.touch_points.push(point(phase));
                self.last = Some(at);
            }
            None if input.mouse_left_pressed && input.mouse_left_released => {
                input.touch_points.push(point(TouchPhase::Ended));
            }
            None if input.mouse_left_pressed => {
                input.touch_points.push(point(TouchPhase::Started));
                self.last = Some(at);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse(x: f32, pressed: bool, down: bool, released: bool) -> crate::Input {
        crate::Input {
            mouse_pos: Vec2::new(x, 0.0),
            mouse_left_pressed: pressed,
            mouse_left_down: down,
            mouse_left_released: released,
            ..Default::default()
        }
    }

    fn phases(m: &mut MouseTouch, input: crate::Input) -> Vec<TouchPhase> {
        let mut input = input;
        m.apply(&mut input);
        input.touch_points.iter().map(|t| t.phase).collect()
    }

    #[test]
    fn the_mouse_plays_one_finger() {
        let mut m = MouseTouch::new();
        assert!(phases(&mut m, mouse(0.0, false, false, false)).is_empty());
        assert_eq!(
            phases(&mut m, mouse(1.0, true, true, false)),
            [TouchPhase::Started]
        );
        assert_eq!(
            phases(&mut m, mouse(1.0, false, true, false)),
            [TouchPhase::Stationary]
        );
        assert_eq!(
            phases(&mut m, mouse(5.0, false, true, false)),
            [TouchPhase::Moved]
        );
        assert_eq!(
            phases(&mut m, mouse(5.0, false, false, true)),
            [TouchPhase::Ended]
        );
        assert!(!m.is_down());
        assert!(phases(&mut m, mouse(5.0, false, false, false)).is_empty());
    }

    #[test]
    fn a_real_finger_wins_over_the_mouse() {
        let mut m = MouseTouch::new();
        phases(&mut m, mouse(1.0, true, true, false));
        let mut input = mouse(2.0, false, true, false);
        input
            .touch_points
            .push(TouchPoint::new(3, Vec2::ZERO, TouchPhase::Started));
        m.apply(&mut input);
        assert_eq!(input.touch_points.len(), 2);
        assert_eq!(input.touch_points[1].phase, TouchPhase::Cancelled);
        assert_eq!(input.touch_points[1].id, MOUSE_TOUCH_ID);
        // A phone's browser clicks for its first finger: no mouse finger.
        let mut input = mouse(2.0, true, true, false);
        input
            .touch_points
            .push(TouchPoint::new(3, Vec2::ZERO, TouchPhase::Started));
        m.apply(&mut input);
        assert_eq!(input.touch_points.len(), 1);
    }

    #[test]
    fn touch_point_carries_id_position_phase() {
        let t = TouchPoint::new(7, Vec2::new(10.0, 20.0), TouchPhase::Started);
        assert_eq!(t.id, 7);
        assert_eq!(t.position, Vec2::new(10.0, 20.0));
        assert_eq!(t.phase, TouchPhase::Started);
    }

    #[test]
    fn phases_are_distinct() {
        let all = [
            TouchPhase::Started,
            TouchPhase::Moved,
            TouchPhase::Stationary,
            TouchPhase::Ended,
            TouchPhase::Cancelled,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
