//! Space taken from each side of a rectangle: a phone's notch, rounded
//! corners and home bar (v0.5 H2, ADR-122).

use crate::math::Rect;
use serde::{Deserialize, Serialize};

/// How far in from each side a rectangle's usable part starts, in the
/// rectangle's own units. All zero: the whole rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Insets {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    /// In CSS order: top, right, bottom, left.
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// The bigger of the two on each side.
    pub fn max(self, other: Self) -> Self {
        Self::new(
            self.top.max(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
            self.left.max(other.left),
        )
    }

    /// Never under zero, never NaN: what a platform sends may be odd.
    pub fn sanitized(self) -> Self {
        let side = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self::new(
            side(self.top),
            side(self.right),
            side(self.bottom),
            side(self.left),
        )
    }

    /// `rect` with these taken off its sides. Sides that would cross
    /// meet in the middle: the result is never negative in size.
    pub fn shrink(&self, rect: Rect) -> Rect {
        let i = self.sanitized();
        let w = rect.w - i.left - i.right;
        let h = rect.h - i.top - i.bottom;
        let (x, w) = if w >= 0.0 {
            (rect.x + i.left, w)
        } else {
            (rect.x + rect.w * i.left / (i.left + i.right), 0.0)
        };
        let (y, h) = if h >= 0.0 {
            (rect.y + i.top, h)
        } else {
            (rect.y + rect.h * i.top / (i.top + i.bottom), 0.0)
        };
        Rect::new(x, y, w, h)
    }

    /// The insets of `inner` inside `outer`: how far each side of
    /// `inner` is from `outer`'s (zero where `inner` reaches past it).
    pub fn between(outer: Rect, inner: Rect) -> Self {
        Self::new(
            inner.y - outer.y,
            (outer.x + outer.w) - (inner.x + inner.w),
            (outer.y + outer.h) - (inner.y + inner.h),
            inner.x - outer.x,
        )
        .sanitized()
    }

    /// Each side times a factor: `x` for left and right, `y` for top and
    /// bottom (insets measured on one window size, used on another).
    pub fn scaled(self, x: f32, y: f32) -> Self {
        Self::new(self.top * y, self.right * x, self.bottom * y, self.left * x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_takes_each_side_off() {
        let r = Insets::new(10.0, 2.0, 5.0, 4.0).shrink(Rect::new(0.0, 0.0, 100.0, 50.0));
        assert_eq!(r, Rect::new(4.0, 10.0, 94.0, 35.0));
    }

    #[test]
    fn sides_that_cross_meet_in_the_middle() {
        let r = Insets::new(0.0, 30.0, 0.0, 90.0).shrink(Rect::new(0.0, 0.0, 100.0, 10.0));
        assert_eq!(r, Rect::new(75.0, 0.0, 0.0, 10.0));
    }

    #[test]
    fn odd_values_count_as_zero() {
        let i = Insets::new(f32::NAN, -3.0, f32::INFINITY, 2.0).sanitized();
        assert_eq!(i, Insets::new(0.0, 0.0, 0.0, 2.0));
    }

    #[test]
    fn between_undoes_shrink() {
        let outer = Rect::new(5.0, 5.0, 200.0, 100.0);
        let i = Insets::new(12.0, 3.0, 8.0, 20.0);
        assert_eq!(Insets::between(outer, i.shrink(outer)), i);
    }

    #[test]
    fn max_and_scaled_work_per_side() {
        let a = Insets::new(1.0, 5.0, 0.0, 2.0);
        let b = Insets::new(3.0, 1.0, 4.0, 0.0);
        assert_eq!(a.max(b), Insets::new(3.0, 5.0, 4.0, 2.0));
        assert_eq!(a.scaled(2.0, 10.0), Insets::new(10.0, 10.0, 0.0, 4.0));
    }
}
