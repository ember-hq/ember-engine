//! The engine's shapes as triangles (ADR-139): what a backend with no
//! shape functions of its own draws for a rect, a circle, a line.
//!
//! Every backend that draws these triangles draws the same shapes: a
//! circle is 20 sides, its outline 30, a rect's outline lies half
//! inside.
//!
//! All in surface units, y down.

use glam::{Mat4, Vec2, vec2, vec3, vec4};
use std::f32::consts::{PI, TAU};

/// Triangles: corners, and three indices into them for each.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Shape {
    pub points: Vec<Vec2>,
    pub indices: Vec<u16>,
}

/// The sides of a filled circle and of an ellipse.
pub const CIRCLE_SIDES: u8 = 20;
/// The sides of a circle's outline.
pub const CIRCLE_OUTLINE_SIDES: u8 = 30;

impl Shape {
    pub fn clear(&mut self) {
        self.points.clear();
        self.indices.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Add `points` with `indices` counted from the first of them.
    fn add(&mut self, points: &[Vec2], indices: &[u16]) {
        let first = self.points.len() as u16;
        self.points.extend_from_slice(points);
        self.indices.extend(indices.iter().map(|i| first + i));
    }

    pub fn triangle(&mut self, a: Vec2, b: Vec2, c: Vec2) {
        self.add(&[a, b, c], &[0, 1, 2]);
    }

    /// A filled rect, its top-left corner at `(x, y)`.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.add(
            &[
                vec2(x, y),
                vec2(x + w, y),
                vec2(x + w, y + h),
                vec2(x, y + h),
            ],
            &[0, 1, 2, 0, 2, 3],
        );
    }

    /// A rect's outline: half of `thickness`, inside the rect.
    pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, thickness: f32) {
        let t = thickness / 2.0;
        self.add(
            &[
                vec2(x, y),
                vec2(x + w, y),
                vec2(x + w, y + h),
                vec2(x, y + h),
                vec2(x + t, y + t),
                vec2(x + w - t, y + t),
                vec2(x + w - t, y + h - t),
                vec2(x + t, y + h - t),
            ],
            &[
                0, 1, 4, 1, 4, 5, 1, 5, 6, 1, 2, 6, 3, 7, 2, 2, 7, 6, 0, 4, 3, 3, 4, 7,
            ],
        );
    }

    /// A filled rect of size `(w, h)` centred on `(x, y)` and turned by
    /// `rotation` radians.
    pub fn rect_turned(&mut self, x: f32, y: f32, w: f32, h: f32, rotation: f32) {
        let m = Mat4::from_translation(vec3(x, y, 0.0))
            * Mat4::from_axis_angle(vec3(0.0, 0.0, 1.0), rotation)
            * Mat4::from_scale(vec3(w, h, 1.0));
        let corner = |cx: f32, cy: f32| {
            let v = m * vec4(cx - 0.5, cy - 0.5, 0.0, 1.0);
            vec2(v.x, v.y)
        };
        self.add(
            &[
                corner(0.0, 0.0),
                corner(0.0, 1.0),
                corner(1.0, 1.0),
                corner(1.0, 0.0),
            ],
            &[0, 1, 2, 0, 2, 3],
        );
    }

    /// A filled regular polygon: a fan about its centre. `rotation` in
    /// degrees.
    pub fn polygon(&mut self, x: f32, y: f32, sides: u8, radius: f32, rotation: f32) {
        let first = self.points.len() as u16;
        let rot = rotation.to_radians();
        self.points.push(vec2(x, y));
        for i in 0..=sides {
            let angle = i as f32 / sides as f32 * PI * 2. + rot;
            self.points
                .push(vec2(x + radius * angle.cos(), y + radius * angle.sin()));
            if i != sides {
                let i = i as u16;
                self.indices
                    .extend_from_slice(&[first, first + i + 1, first + i + 2]);
            }
        }
    }

    /// A filled circle.
    pub fn circle(&mut self, x: f32, y: f32, radius: f32) {
        self.polygon(x, y, CIRCLE_SIDES, radius, 0.0);
    }

    /// A band along part of a circle, from `radius` outwards by
    /// `thickness`: `arc` degrees from `rotation` degrees, cut into the
    /// share of `sides` the arc is of the whole turn. A negative `arc`
    /// goes the other way round.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        x: f32,
        y: f32,
        sides: u8,
        radius: f32,
        rotation: f32,
        thickness: f32,
        arc: f32,
    ) {
        let rot = rotation.to_radians();
        let part = arc.to_radians();
        if !part.is_finite() {
            return;
        }
        let sides = (sides as f32 * part.abs() / TAU).ceil().max(1.0);
        let span = part / sides;
        for i in 0..sides as usize {
            let start = i as f32 * span + rot;
            let end = start + span;
            let at = |angle: f32, radius: f32| vec2(x, y) + radius * Vec2::from_angle(angle);
            self.add(
                &[
                    at(start, radius),
                    at(start, radius + thickness),
                    at(end, radius),
                    at(end, radius + thickness),
                ],
                &[0, 1, 2, 2, 1, 3],
            );
        }
    }

    /// A regular polygon's outline, from `radius` outwards.
    pub fn polygon_outline(
        &mut self,
        x: f32,
        y: f32,
        sides: u8,
        radius: f32,
        rotation: f32,
        thickness: f32,
    ) {
        self.arc(x, y, sides, radius, rotation, thickness, 360.0);
    }

    /// A circle's outline, from `radius` outwards.
    pub fn circle_outline(&mut self, x: f32, y: f32, radius: f32, thickness: f32) {
        self.polygon_outline(x, y, CIRCLE_OUTLINE_SIDES, radius, 0.0, thickness);
    }

    /// The point of an ellipse of radii `(w, h)` about `(x, y)`, turned
    /// by the angle whose sine and cosine are `sr` and `cr`, at step `i`
    /// of [`CIRCLE_SIDES`].
    fn ellipse_point(x: f32, y: f32, w: f32, h: f32, sr: f32, cr: f32, i: u8) -> Vec2 {
        let angle = i as f32 / CIRCLE_SIDES as f32 * PI * 2.;
        let (px, py) = (w * angle.cos(), h * angle.sin());
        vec2(x + (px * cr - py * sr), y + (py * cr + px * sr))
    }

    /// A filled ellipse of radii `(w, h)`; `rotation` in degrees.
    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32, rotation: f32) {
        let first = self.points.len() as u16;
        let rot = rotation.to_radians();
        let (sr, cr) = (rot.sin(), rot.cos());
        self.points.push(vec2(x, y));
        for i in 0..=CIRCLE_SIDES {
            self.points.push(Self::ellipse_point(x, y, w, h, sr, cr, i));
            if i != CIRCLE_SIDES {
                let i = i as u16;
                self.indices
                    .extend_from_slice(&[first, first + i + 1, first + i + 2]);
            }
        }
    }

    /// An ellipse's outline: a line along each side.
    pub fn ellipse_outline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rotation: f32,
        thickness: f32,
    ) {
        let rot = rotation.to_radians();
        let (sr, cr) = (rot.sin(), rot.cos());
        for i in 0..CIRCLE_SIDES {
            let a = Self::ellipse_point(x, y, w, h, sr, cr, i);
            let b = Self::ellipse_point(x, y, w, h, sr, cr, i + 1);
            self.line(a, b, thickness);
        }
    }

    /// A line from `a` to `b`, `thickness` wide. Nothing when it has no
    /// length.
    pub fn line(&mut self, a: Vec2, b: Vec2, thickness: f32) {
        let (nx, ny) = (-(b.y - a.y), b.x - a.x);
        let tlen = (nx * nx + ny * ny).sqrt() / (thickness * 0.5);
        if tlen < f32::EPSILON {
            return;
        }
        let (tx, ty) = (nx / tlen, ny / tlen);
        self.add(
            &[
                vec2(a.x + tx, a.y + ty),
                vec2(a.x - tx, a.y - ty),
                vec2(b.x + tx, b.y + ty),
                vec2(b.x - tx, b.y - ty),
            ],
            &[0, 1, 2, 2, 1, 3],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(make: impl FnOnce(&mut Shape)) -> Shape {
        let mut s = Shape::default();
        make(&mut s);
        // Every index names a corner, three to a triangle.
        assert_eq!(s.indices.len() % 3, 0);
        assert!(s.indices.iter().all(|i| (*i as usize) < s.points.len()));
        s
    }

    /// The area the triangles cover (overlaps counted twice).
    fn area(s: &Shape) -> f32 {
        s.indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| s.points[t[k] as usize]);
                ((b - a).perp_dot(c - a) / 2.0).abs()
            })
            .sum()
    }

    #[test]
    fn a_rect_is_two_triangles_over_its_area() {
        let s = shape(|s| s.rect(10.0, 20.0, 30.0, 40.0));
        assert_eq!(s.points.len(), 4);
        assert_eq!(s.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(s.points[2], vec2(40.0, 60.0));
        assert_eq!(area(&s), 1200.0);
    }

    #[test]
    fn a_rects_outline_lies_half_its_thickness_inside() {
        let s = shape(|s| s.rect_outline(0.0, 0.0, 100.0, 50.0, 4.0));
        assert_eq!(s.points[4], vec2(2.0, 2.0));
        assert_eq!(s.points[6], vec2(98.0, 48.0));
        // The whole rect less the hole.
        assert!((area(&s) - (100.0 * 50.0 - 96.0 * 46.0)).abs() < 0.01);
    }

    #[test]
    fn a_circle_is_twenty_sides_and_its_outline_thirty() {
        let c = shape(|s| s.circle(50.0, 50.0, 10.0));
        assert_eq!(c.points.len(), 22);
        assert_eq!(c.indices.len(), 60);
        assert_eq!(c.points[0], vec2(50.0, 50.0));
        assert_eq!(c.points[1], vec2(60.0, 50.0));
        // A 20-gon is a little smaller than the circle.
        let true_area = PI * 100.0;
        assert!(area(&c) < true_area && area(&c) > true_area * 0.98);

        let o = shape(|s| s.circle_outline(50.0, 50.0, 10.0, 2.0));
        assert_eq!(o.indices.len(), 30 * 6);
        // From the radius outwards.
        assert_eq!(o.points[0], vec2(60.0, 50.0));
        assert_eq!(o.points[1], vec2(62.0, 50.0));
    }

    #[test]
    fn an_arc_takes_its_share_of_the_sides() {
        let quarter = shape(|s| s.arc(0.0, 0.0, 20, 10.0, 0.0, 1.0, 90.0));
        assert_eq!(quarter.indices.len(), 5 * 6);
        // It ends a quarter turn round: straight down.
        let last = quarter.points[quarter.points.len() - 2];
        assert!(
            last.x.abs() < 1e-4 && (last.y - 10.0).abs() < 1e-4,
            "{last}"
        );
        // Never fewer than one piece.
        let sliver = shape(|s| s.arc(0.0, 0.0, 4, 10.0, 0.0, 1.0, 1.0));
        assert_eq!(sliver.indices.len(), 6);
    }

    #[test]
    fn an_arc_turned_the_other_way_is_as_round() {
        let back = shape(|s| s.arc(0.0, 0.0, 20, 10.0, 0.0, 1.0, -90.0));
        assert_eq!(back.indices.len(), 5 * 6);
        // It ends a quarter turn back: straight up.
        let last = back.points[back.points.len() - 2];
        assert!(
            last.x.abs() < 1e-4 && (last.y + 10.0).abs() < 1e-4,
            "{last}"
        );
        // An endless one has no pieces to be cut into.
        assert!(shape(|s| s.arc(0.0, 0.0, 20, 10.0, 0.0, 1.0, f32::NEG_INFINITY)).is_empty());
    }

    #[test]
    fn a_line_is_as_wide_as_its_thickness() {
        let s = shape(|s| s.line(vec2(0.0, 5.0), vec2(10.0, 5.0), 2.0));
        assert_eq!(s.points[0], vec2(0.0, 6.0));
        assert_eq!(s.points[1], vec2(0.0, 4.0));
        assert_eq!(area(&s), 20.0);
        // No length, nothing drawn.
        assert!(shape(|s| s.line(vec2(1.0, 1.0), vec2(1.0, 1.0), 2.0)).is_empty());
    }

    #[test]
    fn a_turned_rect_keeps_its_centre_and_its_area() {
        let s = shape(|s| s.rect_turned(100.0, 100.0, 40.0, 20.0, 0.5));
        let centre = s.points.iter().copied().sum::<Vec2>() / 4.0;
        assert!((centre - vec2(100.0, 100.0)).length() < 1e-3);
        assert!((area(&s) - 800.0).abs() < 0.01);
        // Not turned, it is the rect about the centre.
        let flat = shape(|s| s.rect_turned(100.0, 100.0, 40.0, 20.0, 0.0));
        assert_eq!(flat.points[0], vec2(80.0, 90.0));
        assert_eq!(flat.points[2], vec2(120.0, 110.0));
    }

    #[test]
    fn an_ellipse_reaches_its_radii() {
        let s = shape(|s| s.ellipse(0.0, 0.0, 30.0, 10.0, 0.0));
        assert_eq!(s.points.len(), 22);
        assert_eq!(s.points[1], vec2(30.0, 0.0));
        let top = s.points[6];
        assert!(top.x.abs() < 1e-3 && (top.y - 10.0).abs() < 1e-3, "{top}");
        let o = shape(|s| s.ellipse_outline(0.0, 0.0, 30.0, 10.0, 0.0, 2.0));
        assert_eq!(o.indices.len(), 20 * 6);
    }

    #[test]
    fn shapes_add_up_in_one_mesh() {
        let s = shape(|s| {
            s.rect(0.0, 0.0, 1.0, 1.0);
            s.triangle(vec2(5.0, 5.0), vec2(6.0, 5.0), vec2(5.0, 6.0));
        });
        assert_eq!(s.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6]);
        let mut s = s;
        s.clear();
        assert!(s.is_empty() && s.points.is_empty());
    }
}
