//! Where the panels go for a window size, so the editor follows the
//! window when it is resized.
//!
//! ```text
//! ┌──────────────────── toolbar (full width) ────────────────────┐
//! │ outline │            preview (the rest)          │ inspector │
//! └─────────┴────────────────────────────────────────┴───────────┘
//! ```
//!
//! The side panels keep their widths while the preview has at least
//! [`MIN_PREVIEW_W`]; in a narrower window both shrink by the same ratio.

use super::{INSPECTOR_W, OUTLINE_W, TOOLBAR_H, WINDOW_H, WINDOW_W};
use ember_core::math::Rect;
use glam::Vec2;

/// The preview's width before the side panels start to shrink.
pub const MIN_PREVIEW_W: f32 = 240.0;

/// The panel rects for one window size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorLayout {
    pub window: Vec2,
}

impl Default for EditorLayout {
    /// The window the editor opens with.
    fn default() -> Self {
        Self::new(Vec2::new(WINDOW_W, WINDOW_H))
    }
}

impl EditorLayout {
    pub fn new(window: Vec2) -> Self {
        Self {
            window: window.max(Vec2::ZERO),
        }
    }

    /// How much the side panels shrink: 1 when they fit.
    fn side_scale(&self) -> f32 {
        let room = (self.window.x - MIN_PREVIEW_W).max(0.0);
        (room / (OUTLINE_W + INSPECTOR_W)).min(1.0)
    }

    pub fn outline_w(&self) -> f32 {
        OUTLINE_W * self.side_scale()
    }

    pub fn inspector_w(&self) -> f32 {
        INSPECTOR_W * self.side_scale()
    }

    /// Height under the toolbar.
    pub fn body_h(&self) -> f32 {
        (self.window.y - TOOLBAR_H).max(0.0)
    }

    pub fn outline(&self) -> Rect {
        Rect::new(0.0, TOOLBAR_H, self.outline_w(), self.body_h())
    }

    pub fn inspector(&self) -> Rect {
        let w = self.inspector_w();
        Rect::new(self.window.x - w, TOOLBAR_H, w, self.body_h())
    }

    /// Between the outline and the inspector.
    pub fn preview(&self) -> Rect {
        let x = self.outline_w();
        let w = (self.window.x - x - self.inspector_w()).max(0.0);
        Rect::new(x, TOOLBAR_H, w, self.body_h())
    }

    /// Top-left of a dialog `width` wide: centred, a third of the way
    /// down (never off the left edge).
    pub fn dialog_at(&self, width: f32) -> Vec2 {
        Vec2::new(
            ((self.window.x - width) / 2.0).max(0.0),
            self.window.y / 3.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_window_keeps_the_fixed_widths() {
        let l = EditorLayout::default();
        assert_eq!(l.outline(), Rect::new(0.0, 40.0, 240.0, 660.0));
        assert_eq!(l.inspector(), Rect::new(780.0, 40.0, 320.0, 660.0));
        assert_eq!(l.preview(), Rect::new(240.0, 40.0, 540.0, 660.0));
    }

    #[test]
    fn a_bigger_window_grows_the_preview() {
        let l = EditorLayout::new(Vec2::new(1600.0, 1000.0));
        assert_eq!(l.outline_w(), 240.0);
        assert_eq!(l.inspector(), Rect::new(1280.0, 40.0, 320.0, 960.0));
        assert_eq!(l.preview(), Rect::new(240.0, 40.0, 1040.0, 960.0));
    }

    #[test]
    fn a_narrow_window_shrinks_the_side_panels_and_keeps_the_preview() {
        let l = EditorLayout::new(Vec2::new(680.0, 500.0));
        let p = l.preview();
        assert!((p.w - MIN_PREVIEW_W).abs() < 0.01, "{p:?}");
        assert!(l.outline_w() < 240.0 && l.inspector_w() < 320.0);
        assert!((l.outline_w() + p.w + l.inspector_w() - 680.0).abs() < 0.01);
    }

    #[test]
    fn a_tiny_window_gives_empty_rects_not_negative_ones() {
        let l = EditorLayout::new(Vec2::new(100.0, 20.0));
        for r in [l.outline(), l.preview(), l.inspector()] {
            assert!(r.w >= 0.0 && r.h >= 0.0, "{r:?}");
        }
        assert_eq!(l.dialog_at(420.0).x, 0.0);
    }
}
