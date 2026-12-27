//! The carving shapes: what one cut takes out of a [`Mask`].
//!
//! Every shape is in the mask's own pixel space (x right, y down, the
//! top-left corner of pixel `(0, 0)` at the origin) and clears the solid
//! pixels whose **centre** is inside it. Each returns a [`Carved`]: how
//! many pixels went, and their bounds (the part of the picture to send
//! to the GPU again).

use super::{Carved, Mask, PixelRect};
use glam::Vec2;

/// The pixels a box from `min` to `max` (pixel space) may touch.
fn rect_around(min: Vec2, max: Vec2) -> PixelRect {
    let x0 = min.x.floor().max(0.0);
    let y0 = min.y.floor().max(0.0);
    let x1 = max.x.ceil().max(0.0);
    let y1 = max.y.ceil().max(0.0);
    if !(x1 > x0 && y1 > y0) || !x1.is_finite() || !y1.is_finite() {
        return PixelRect::new(0, 0, 0, 0);
    }
    let big = u32::MAX as f32 / 2.0;
    PixelRect::new(
        x0.min(big) as u32,
        y0.min(big) as u32,
        (x1 - x0).min(big) as u32,
        (y1 - y0).min(big) as u32,
    )
}

/// Whether `p` is inside the polygon `poly` (even-odd rule, so any
/// simple polygon, either winding).
pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

impl Mask {
    /// Clear a disc: a round hole, a bullet, a spade of earth.
    pub fn carve_circle(&mut self, center: Vec2, radius: f32) -> Carved {
        if radius <= 0.0 || !center.is_finite() {
            return Carved::default();
        }
        let r2 = radius * radius;
        let rect = rect_around(center - radius, center + radius);
        self.clear_where(rect, |x, y| Vec2::new(x, y).distance_squared(center) <= r2)
    }

    /// Clear inside a polygon (any simple polygon, either winding, at
    /// least 3 points).
    pub fn carve_polygon(&mut self, points: &[Vec2]) -> Carved {
        if points.len() < 3 || points.iter().any(|p| !p.is_finite()) {
            return Carved::default();
        }
        let min = points.iter().copied().reduce(Vec2::min).unwrap_or_default();
        let max = points.iter().copied().reduce(Vec2::max).unwrap_or_default();
        self.clear_where(rect_around(min, max), |x, y| {
            point_in_polygon(Vec2::new(x, y), points)
        })
    }

    /// Clear a cut `width` pixels wide from `a` to `b`, round at both
    /// ends: a saw kerf, a trench. A cut that crosses the whole piece
    /// splits it.
    pub fn carve_line(&mut self, a: Vec2, b: Vec2, width: f32) -> Carved {
        if width <= 0.0 || !a.is_finite() || !b.is_finite() {
            return Carved::default();
        }
        let r = width / 2.0;
        let (r2, ab) = (r * r, b - a);
        let len2 = ab.length_squared();
        let rect = rect_around(a.min(b) - r, a.max(b) + r);
        self.clear_where(rect, |x, y| {
            let p = Vec2::new(x, y);
            let t = if len2 > 0.0 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            p.distance_squared(a + ab * t) <= r2
        })
    }

    /// Clear the wedge between two rays from `apex`, along `dir_a` and
    /// `dir_b`, out to the edge of the mask: a felling notch. The opening
    /// is the angle between them and must be under 180°. A conventional
    /// notch facing right, with its apex at `p`: `dir_a = (1, -1)` (the
    /// 45° top cut, y is down) and `dir_b = (1, 0)` (the flat bottom).
    pub fn carve_wedge(&mut self, apex: Vec2, dir_a: Vec2, dir_b: Vec2) -> Carved {
        let (Some(a), Some(b)) = (dir_a.try_normalize(), dir_b.try_normalize()) else {
            return Carved::default();
        };
        if !apex.is_finite() || a.dot(b) <= -0.9999 {
            return Carved::default();
        }
        // Far enough to leave the mask from anywhere inside it.
        let far = (self.width() + self.height()) as f32 * 2.0 + apex.length() * 2.0 + 4.0;
        let mid = (a + b).normalize_or_zero();
        let quad = [apex, apex + a * far, apex + mid * far * 2.0, apex + b * far];
        self.carve_polygon(&quad)
    }

    /// One axe stroke. From `point`, go along `direction` until the first
    /// solid pixel (the surface; `point` may already be inside), then
    /// take out a V-shaped chip there: `width` pixels wide at the surface,
    /// narrowing to a point `depth` pixels in. Nothing when the line
    /// meets no solid pixel. Strokes at the same place dig deeper; turn
    /// `direction` up and down a little between strokes to open a notch,
    /// as a real axe does.
    pub fn bite(&mut self, point: Vec2, direction: Vec2, depth: f32, width: f32) -> Carved {
        let Some(dir) = direction.try_normalize() else {
            return Carved::default();
        };
        if depth <= 0.0 || width <= 0.0 || !point.is_finite() {
            return Carved::default();
        }
        let Some(hit) = self.first_solid(point, dir) else {
            return Carved::default();
        };
        let side = Vec2::new(-dir.y, dir.x) * (width / 2.0);
        // Start the chip a pixel outside, so the surface pixels go too.
        let base = hit - dir;
        self.carve_polygon(&[base + side, hit + dir * depth, base - side])
    }

    /// The first point from `from` along `dir` (unit) inside a solid
    /// pixel, in half-pixel steps, up to the far side of the mask.
    pub fn first_solid(&self, from: Vec2, dir: Vec2) -> Option<Vec2> {
        let reach = from.length() + (self.width() + self.height()) as f32 * 2.0;
        let steps = (reach * 2.0).ceil() as u32;
        (0..=steps)
            .map(|i| from + dir * (i as f32 * 0.5))
            .find(|p| self.get(p.x.floor() as i32, p.y.floor() as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_clears_the_pixels_whose_centres_it_holds() {
        let mut m = Mask::full(10, 10);
        let c = m.carve_circle(Vec2::new(5.0, 5.0), 2.0);
        // Centres within 2 px of (5, 5): three in each quarter.
        assert_eq!(c.removed, 12);
        assert_eq!(c.rect, Some(PixelRect::new(3, 3, 4, 4)));
        assert_eq!(m.area(), 100 - 12);
        assert_eq!(m.carve_circle(Vec2::new(5.0, 5.0), 2.0).removed, 0);
    }

    #[test]
    fn shapes_off_the_mask_do_nothing() {
        let mut m = Mask::full(8, 8);
        assert_eq!(
            m.carve_circle(Vec2::new(-50.0, 3.0), 4.0),
            Carved::default()
        );
        assert_eq!(
            m.carve_line(Vec2::splat(20.0), Vec2::splat(30.0), 3.0)
                .removed,
            0
        );
        assert_eq!(m.carve_circle(Vec2::NAN, 4.0).removed, 0);
        assert_eq!(m.area(), 64);
    }

    #[test]
    fn a_line_across_splits_a_log_in_two() {
        let mut m = Mask::full(40, 12);
        let c = m.carve_line(Vec2::new(20.0, -2.0), Vec2::new(20.0, 14.0), 2.0);
        assert_eq!(c.removed, 24, "two columns of 12");
        assert_eq!(m.components(super::super::Connectivity::Four).len(), 2);
    }

    #[test]
    fn a_polygon_clears_inside_only() {
        let mut m = Mask::full(10, 10);
        let tri = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
        ];
        let c = m.carve_polygon(&tri);
        assert_eq!(c.removed, 45, "under the diagonal, not on it");
        assert!(!m.get(0, 0) && m.get(9, 9));
    }

    #[test]
    fn a_conventional_notch_has_a_flat_floor_and_a_45_degree_roof() {
        let mut m = Mask::full(20, 30);
        m.carve_wedge(
            Vec2::new(12.25, 20.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(1.0, 0.0),
        );
        // The floor: row 20 stays whole, row 19 is cut from x = 13.
        assert_eq!(m.count_in(PixelRect::new(0, 20, 20, 1)), 20);
        assert_eq!(m.count_in(PixelRect::new(0, 19, 20, 1)), 13);
        // The roof: 8 rows up the cut starts 8 px further right.
        assert_eq!(m.count_in(PixelRect::new(0, 12, 20, 1)), 20);
        assert_eq!(m.count_in(PixelRect::new(0, 13, 20, 1)), 19);
        assert!(m.get(12, 19) && !m.get(13, 19));
    }

    #[test]
    fn a_bite_finds_the_surface_and_digs_deeper_each_stroke() {
        let mut m = Mask::new(30, 20);
        for y in 0..20 {
            for x in 10..20 {
                m.set(x, y, true);
            }
        }
        // From the left, outside the trunk.
        let first = m.bite(Vec2::new(0.0, 10.0), Vec2::X, 3.0, 4.0);
        assert!(first.removed > 0);
        assert!(!m.get(10, 9) && !m.get(10, 10), "the surface went");
        assert!(m.get(14, 10));
        let deepest = |m: &Mask| (10..20).find(|&x| m.get(x, 10)).unwrap();
        let d1 = deepest(&m);
        m.bite(Vec2::new(0.0, 10.0), Vec2::X, 3.0, 4.0);
        assert!(deepest(&m) > d1, "the second stroke went deeper");
        // A stroke that misses everything.
        assert_eq!(
            m.bite(Vec2::new(0.0, 10.0), Vec2::NEG_X, 3.0, 4.0).removed,
            0
        );
    }

    #[test]
    fn point_in_polygon_either_winding() {
        let sq = [
            Vec2::ZERO,
            Vec2::new(4.0, 0.0),
            Vec2::splat(4.0),
            Vec2::new(0.0, 4.0),
        ];
        let rev: Vec<Vec2> = sq.iter().rev().copied().collect();
        for poly in [&sq[..], &rev[..]] {
            assert!(point_in_polygon(Vec2::splat(2.0), poly));
            assert!(!point_in_polygon(Vec2::new(5.0, 2.0), poly));
        }
    }
}
