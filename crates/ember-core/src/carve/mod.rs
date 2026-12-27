//! Carving (v0.5 C1, ADR-119): a picture you cut pixel by pixel, whose
//! collision shapes follow the cuts, and which falls apart into pieces
//! when a cut goes all the way through.
//!
//! Pure geometry, no renderer and no physics:
//!
//! - [`Mask`]: which pixels are still solid, made from a picture's alpha.
//! - The cuts, each returning what it took ([`Carved`]):
//!   [`Mask::carve_circle`], [`Mask::carve_polygon`], [`Mask::carve_line`]
//!   (a kerf of some width), [`Mask::carve_wedge`] (a felling notch) and
//!   [`Mask::bite`] (one axe stroke from a side).
//! - [`Mask::components`]: the separate pieces ([`Connectivity`]).
//! - [`outline`]: boundary loops on pixel corners and their
//!   simplification.
//! - [`Mask::pieces`]: convex pieces of at most 8 corners with slivers
//!   dropped ([`PieceSettings`]), and [`Pieces::to_metres`], the hook to
//!   a physics body's space ([`ConvexShapes`]).
//! - [`Mask::rects`]: rectangles that cover the mask exactly, for the
//!   box-only physics Ember has today.
//!
//! Everything is in the mask's pixel space: x right, y down, pixel
//! `(x, y)` covering `x..x+1, y..y+1`. Everything is deterministic: the
//! same cuts give the same pieces on every machine (the decomposition
//! uses only whole-number tests).

mod mask;
pub mod outline;
mod pieces;
mod shapes;

pub use mask::{Component, Connectivity, Mask};
pub use pieces::{ConvexShapes, PieceSettings, Pieces, polygon_area};
pub use shapes::point_in_polygon;

/// A rectangle of whole pixels: `x, y` its top-left, `w × h` its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PixelRect {
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// The part inside a `width × height` grid, `None` if none.
    pub fn clip(self, width: u32, height: u32) -> Option<Self> {
        let x1 = self.x.saturating_add(self.w).min(width);
        let y1 = self.y.saturating_add(self.h).min(height);
        (x1 > self.x && y1 > self.y).then(|| Self::new(self.x, self.y, x1 - self.x, y1 - self.y))
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: Self) -> Self {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = (self.x + self.w).max(other.x + other.w);
        let y1 = (self.y + self.h).max(other.y + other.h);
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn area(self) -> u32 {
        self.w * self.h
    }
}

/// What one cut took out of a mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Carved {
    /// Pixels cleared (that were solid).
    pub removed: u32,
    /// Their bounds; `None` when nothing was cleared.
    pub rect: Option<PixelRect>,
}

impl Carved {
    pub(crate) fn add(&mut self, x: u32, y: u32) {
        self.removed += 1;
        let one = PixelRect::new(x, y, 1, 1);
        self.rect = Some(self.rect.map_or(one, |r| r.union(one)));
    }

    /// Both cuts together.
    pub fn merge(self, other: Self) -> Self {
        let rect = match (self.rect, other.rect) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
        Self {
            removed: self.removed + other.removed,
            rect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_clip_and_union() {
        let r = PixelRect::new(3, 3, 10, 10);
        assert_eq!(r.clip(8, 20), Some(PixelRect::new(3, 3, 5, 10)));
        assert_eq!(r.clip(3, 20), None);
        assert_eq!(
            PixelRect::new(0, 0, 1, 1).union(PixelRect::new(4, 2, 1, 1)),
            PixelRect::new(0, 0, 5, 3)
        );
    }

    #[test]
    fn carved_merges() {
        let mut a = Carved::default();
        a.add(1, 1);
        let mut b = Carved::default();
        b.add(5, 0);
        let m = a.merge(b).merge(Carved::default());
        assert_eq!(m.removed, 2);
        assert_eq!(m.rect, Some(PixelRect::new(1, 0, 5, 2)));
    }
}
