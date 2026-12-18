//! `Switch`: an on / off control drawn as a track with a round knob
//! (v0.4 D7.7), for a setting that takes effect as it is flipped.
//!
//! ```text
//!   off  (●   )        on  (   ●)   the track in the accent
//! ```
//!
//! A click, Enter or Space (while focused) flips it and emits
//! [`Toggled`]. Its owner may also set it from outside with
//! [`set_on`](Switch::set_on), which emits nothing.

use crate::{Control, ControlBase, UiDrawContext};
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::NodeId;
use glam::Vec2;

/// The default size of a switch: track width and height.
pub const SWITCH_SIZE: Vec2 = Vec2::new(34.0, 20.0);
/// Room between the knob and the track's edge.
const KNOB_INSET: f32 = 2.0;

/// A switch was flipped by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Toggled {
    pub switch: NodeId,
    pub on: bool,
}

/// See the [module docs](self).
pub struct Switch {
    name: String,
    base: ControlBase,
    on: bool,
    disabled: bool,
}

impl Switch {
    pub fn new(on: bool) -> Self {
        Self {
            name: "Switch".into(),
            base: ControlBase::new(),
            on,
            disabled: false,
        }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Set it from outside, without a signal.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
    }

    /// Flip it, as a click does: emits [`Toggled`] (nothing when
    /// disabled).
    pub fn toggle(&mut self) {
        if self.disabled {
            return;
        }
        self.on = !self.on;
        let on = self.on;
        self.base.emit(move |switch| Toggled { switch, on });
    }

    /// The track: [`SWITCH_SIZE`] at the left middle of its rect.
    pub fn track_rect(&self) -> Rect {
        let r = self.rect();
        let w = SWITCH_SIZE.x.min(r.w);
        let h = SWITCH_SIZE.y.min(r.h);
        Rect::new(r.x + r.w - w, r.y + (r.h - h) / 2.0, w, h)
    }

    /// The knob: at the left while off, at the right while on.
    pub fn knob_rect(&self) -> Rect {
        let t = self.track_rect();
        let side = (t.h - 2.0 * KNOB_INSET).max(0.0);
        let x = if self.on {
            t.x + t.w - KNOB_INSET - side
        } else {
            t.x + KNOB_INSET
        };
        Rect::new(x, t.y + KNOB_INSET, side, side)
    }
}

impl Default for Switch {
    fn default() -> Self {
        Self::new(false)
    }
}

crate::widgets::ui_object!(Switch, "Switch");

impl Control for Switch {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &crate::Measure) -> Vec2 {
        SWITCH_SIZE.max(self.min_size())
    }

    fn focusable(&self) -> bool {
        !self.disabled
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left && self.base.pressed && self.track_rect().contains(pos) {
            self.toggle();
        }
    }

    fn on_activate(&mut self) {
        self.toggle();
    }

    /// The track in the accent while on, `Theme::switch_off` while off
    /// (dimmed when disabled); the knob in `Theme::knob`.
    fn draw_control(&self, ui: &mut UiDrawContext) {
        let theme = ui.theme().clone();
        let track = self.track_rect();
        if track.w <= 0.0 || track.h <= 0.0 {
            return;
        }
        let mut fill = if self.on {
            theme.accent
        } else {
            theme.switch_off
        };
        if self.disabled {
            fill.a *= 0.45;
        }
        ui.draw_background_rounded(track, track.h / 2.0, fill);
        if ui.is_focused() && theme.button_focus_ring {
            ui.draw_border_rounded(track, track.h / 2.0, 2.0, theme.focus_border);
        }
        let knob = self.knob_rect();
        let mut color = theme.knob;
        if self.disabled {
            color.a *= 0.6;
        }
        ui.draw_background_rounded(knob, knob.h / 2.0, color);
    }
}

crate::control_node!(Switch);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_flips_and_queues_one_signal() {
        let mut s = Switch::new(false);
        s.toggle();
        assert!(s.is_on());
        assert_eq!(s.base().queued_signals(), 1);
        s.set_on(false);
        assert!(!s.is_on());
        assert_eq!(s.base().queued_signals(), 1, "set_on is silent");
        s.set_disabled(true);
        s.on_activate();
        assert!(!s.is_on(), "a disabled switch stays");
        assert!(!s.focusable());
    }

    #[test]
    fn the_knob_moves_to_the_side_it_is_on() {
        let mut s = Switch::new(false);
        s.set_rect(Rect::new(10.0, 0.0, 34.0, 20.0));
        assert_eq!(s.knob_rect(), Rect::new(12.0, 2.0, 16.0, 16.0));
        s.set_on(true);
        assert_eq!(s.knob_rect(), Rect::new(26.0, 2.0, 16.0, 16.0));
        // In a wider rect the track sits at its right end.
        s.set_rect(Rect::new(0.0, 0.0, 100.0, 30.0));
        assert_eq!(s.track_rect(), Rect::new(66.0, 5.0, 34.0, 20.0));
    }
}
