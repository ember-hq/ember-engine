//! What a circle or a turned box meets, where it is or on its way
//! (ADR-165).
//!
//! Both shapes are corners grown by a radius. One against the other is then
//! a point against the differences of their corners: it is near enough, or
//! a line brings it there. Worked out in `f64`, so far and huge ones hold.

use super::{RayHit, Shape};
use glam::{DVec2, Vec2};

/// A cast meets what comes this deep into it, in pixels: what it only
/// brushes, such as the floor it stands on, does not stop it.
const SKIN: f64 = 0.01;
/// Corners nearer than this are one.
const SAME: f64 = 1e-5;

/// Corners round a middle, grown by `radius`.
#[derive(Debug, Clone, Copy)]
struct Form {
    corners: [DVec2; 4],
    count: usize,
    radius: f64,
}

impl Form {
    fn circle(center: DVec2, radius: f64) -> Self {
        Self {
            corners: [center; 4],
            count: 1,
            radius,
        }
    }

    fn quad(corners: [DVec2; 4]) -> Self {
        Self {
            corners,
            count: 4,
            radius: 0.0,
        }
    }

    fn of(shape: &Shape, center: Vec2) -> Self {
        let at = center.as_dvec2();
        match (shape.corners(), shape) {
            (Some(corners), _) => Self::quad(corners.map(|c| at + c.as_dvec2())),
            (None, Shape::Circle { radius }) => Self::circle(at, f64::from(*radius)),
            // Only a circle has no corners.
            (None, _) => Self::circle(at, 0.0),
        }
    }

    fn corners(&self) -> &[DVec2] {
        &self.corners[..self.count]
    }

    /// From where to where it is along `axis`.
    fn span(&self, axis: DVec2) -> (f64, f64) {
        let (low, high) = self
            .corners()
            .iter()
            .map(|c| c.dot(axis))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                (lo.min(d), hi.max(d))
            });
        (low - self.radius, high + self.radius)
    }

    /// The ends of its side towards `normal`, along `tangent`.
    fn side(&self, normal: DVec2, tangent: DVec2) -> (f64, f64) {
        let top = self.span(normal).1 - self.radius;
        self.corners()
            .iter()
            .filter(|c| c.dot(normal) >= top - 1e-4)
            .map(|c| c.dot(tangent))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                (lo.min(d), hi.max(d))
            })
    }
}

/// The differences of the corners of two forms: they touch when it comes
/// within `near` of the origin.
struct Gap {
    /// Its corners, anticlockwise with y up.
    points: [DVec2; 32],
    count: usize,
    near: f64,
    /// Neither form is round: boxes side by side do not overlap.
    boxes: bool,
}

impl Gap {
    /// `a`, moved to `at`, against `b`.
    fn new(a: &Form, at: DVec2, b: &Form) -> Self {
        let mut all = [DVec2::ZERO; 16];
        let mut n = 0;
        for q in b.corners() {
            for p in a.corners() {
                all[n] = *q - at - *p;
                n += 1;
            }
        }
        let all = &mut all[..n];
        all.sort_unstable_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
        let mut points = [DVec2::ZERO; 32];
        let mut count = 0;
        // The hull: one way along the bottom, back along the top.
        let mut add = |p: DVec2, least: usize, count: &mut usize| {
            while *count >= least
                && (points[*count - 1] - points[*count - 2]).perp_dot(p - points[*count - 2]) <= 0.0
            {
                *count -= 1;
            }
            points[*count] = p;
            *count += 1;
        };
        for p in all.iter() {
            add(*p, 2, &mut count);
        }
        let least = count + 1;
        for p in all.iter().rev().skip(1) {
            add(*p, least, &mut count);
        }
        // Corners that fall together are one.
        let mut kept = 1;
        for i in 1..count {
            let p = points[i];
            if p.distance(points[kept - 1]) > SAME && p.distance(points[0]) > SAME {
                points[kept] = p;
                kept += 1;
            }
        }
        Self {
            points,
            count: kept,
            near: a.radius + b.radius,
            boxes: a.count > 1 && b.count > 1,
        }
    }

    /// Each corner, with the edge to the next.
    fn edges(&self) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
        (0..self.count).map(|i| {
            let p = self.points[i];
            (p, self.points[(i + 1) % self.count] - p)
        })
    }

    /// How far the origin is from it; negative inside.
    fn distance(&self) -> f64 {
        let mut inside = f64::NEG_INFINITY;
        let mut nearest = f64::INFINITY;
        for (p, e) in self.edges() {
            let long = e.length_squared();
            let along = if long > 0.0 {
                (-p.dot(e) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            nearest = nearest.min((p + e * along).length());
            if long > 0.0 {
                inside = inside.max(e.perp_dot(p) / long.sqrt());
            }
        }
        if self.count > 2 && inside <= 0.0 {
            inside
        } else {
            nearest
        }
    }

    fn touches(&self) -> bool {
        let d = self.distance();
        d < self.near || (!self.boxes && d <= self.near)
    }

    /// Where the origin, going along `d`, first comes near enough: how far
    /// along, and the side it meets. For one that is not there yet.
    fn first(&self, d: DVec2) -> Option<(f64, DVec2)> {
        let mut best: Option<(f64, DVec2)> = None;
        let mut meet = |t: f64, normal: DVec2| {
            // On a corner two sides are met at once: the one it heads for.
            let sooner = best
                .is_none_or(|(b, n)| t < b - 1e-9 || (t < b + 1e-9 && d.dot(normal) < d.dot(n)));
            if (-1e-9..=1.0).contains(&t) && sooner {
                best = Some((t.max(0.0), normal));
            }
        };
        let long = d.length_squared();
        for (p, e) in self.edges() {
            if let Some(out) = DVec2::new(e.y, -e.x).try_normalize() {
                let into = d.dot(out);
                let t = (p.dot(out) + self.near) / into;
                let along = (d * t - p).dot(e) / e.length_squared();
                if into < 0.0 && (-1e-9..=1.0 + 1e-9).contains(&along) {
                    meet(t, out);
                }
            }
            if self.near > 0.0 && long > 0.0 {
                // The round corner.
                let b = p.dot(d);
                let left = b * b - long * (p.length_squared() - self.near * self.near);
                if left >= 0.0 {
                    let t = (b - left.sqrt()) / long;
                    meet(t, (d * t - p) / self.near);
                }
            }
        }
        best
    }
}

/// A circle or a turned box to ask the physics with
/// ([`PhysicsServer::query_probe`](super::PhysicsServer::query_probe),
/// [`PhysicsServer::cast_probe`](super::PhysicsServer::cast_probe)). A
/// negative size counts as its positive one; one that is not a number meets
/// nothing.
#[derive(Debug, Clone, Copy)]
pub struct Probe {
    whole: Form,
    /// The same, [`SKIN`] smaller.
    core: Form,
    /// Which way its sides look.
    turn: DVec2,
}

impl Probe {
    /// A circle; a `radius` of 0 is a point.
    pub fn circle(radius: f32) -> Self {
        let radius = f64::from(radius.abs().clamp(0.0, f32::MAX));
        Self {
            whole: Form::circle(DVec2::ZERO, radius),
            core: Form::circle(DVec2::ZERO, (radius - SKIN).max(0.0)),
            turn: DVec2::X,
        }
    }

    /// A box of `size` round its middle, turned by `angle` (radians).
    pub fn rect(size: Vec2, angle: f32) -> Self {
        let half = size.abs().clamp(Vec2::ZERO, Vec2::MAX).as_dvec2() / 2.0;
        // glam's own sine, the same on every system; rounded, so that a
        // quarter turn is one.
        let turn = (Vec2::from_angle(angle).as_dvec2() * 1e7).round() / 1e7;
        let form = |h: DVec2| {
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            Form::quad(corners.map(|(x, y)| turn.rotate(DVec2::new(h.x * x, h.y * y))))
        };
        Self {
            whole: form(half),
            core: form((half - SKIN).max(DVec2::ZERO)),
            turn,
        }
    }

    /// Half the size of the upright box round it.
    pub fn half_size(&self) -> Vec2 {
        Vec2::new(
            self.whole.span(DVec2::X).1 as f32,
            self.whole.span(DVec2::Y).1 as f32,
        )
    }

    /// Whether `other` is clear of all its way from `from` to `to`, by a
    /// quick look. Numbers that are none are clear of everything.
    fn clear(&self, from: DVec2, to: DVec2, other: &Form) -> bool {
        let way = (to - from).perp().normalize_or_zero();
        ![DVec2::X, DVec2::Y, self.turn, self.turn.perp(), way]
            .iter()
            .all(|axis| {
                let (low, high) = self.whole.span(*axis);
                let (a, b) = (from.dot(*axis), to.dot(*axis));
                let (least, most) = other.span(*axis);
                a.min(b) + low <= most && least <= a.max(b) + high
            })
    }

    /// Whether it overlaps `shape`, as [`overlaps`](super::overlaps) says:
    /// two boxes side by side do not, a circle or a point that touches does.
    pub fn touches(&self, center: Vec2, shape: &Shape, shape_center: Vec2) -> bool {
        self.touches_form(center, &Form::of(shape, shape_center))
    }

    /// [`touches`](Self::touches) for a convex piece with these corners.
    pub fn touches_corners(&self, center: Vec2, corners: &[Vec2; 4]) -> bool {
        self.touches_form(center, &Form::quad(corners.map(|c| c.as_dvec2())))
    }

    fn touches_form(&self, center: Vec2, other: &Form) -> bool {
        let at = center.as_dvec2();
        at.is_finite() && !self.clear(at, at, other) && Gap::new(&self.whole, at, other).touches()
    }

    /// Where it first meets `shape` on its way from `from` to `to`: `point`
    /// is where they touch, `distance` how far it went. One that starts in
    /// the shape meets it there: `distance` 0, `point` at `from`, and
    /// `normal` back along the way. Only touching it at the start stops it
    /// when it goes into it.
    pub fn cast(&self, from: Vec2, to: Vec2, shape: &Shape, center: Vec2) -> Option<RayHit> {
        self.cast_form(from, to, &Form::of(shape, center))
    }

    /// [`cast`](Self::cast) for a convex piece with these corners.
    pub fn cast_corners(&self, from: Vec2, to: Vec2, corners: &[Vec2; 4]) -> Option<RayHit> {
        self.cast_form(from, to, &Form::quad(corners.map(|c| c.as_dvec2())))
    }

    fn cast_form(&self, from: Vec2, to: Vec2, other: &Form) -> Option<RayHit> {
        let (start, d) = (from.as_dvec2(), to.as_dvec2() - from.as_dvec2());
        if !start.is_finite() || !d.is_finite() || self.clear(start, start + d, other) {
            return None;
        }
        let core = Gap::new(&self.core, start, other);
        if core.distance() < core.near {
            return Some(RayHit {
                point: from,
                normal: (-d).normalize_or_zero().as_vec2(),
                distance: 0.0,
            });
        }
        let (late, side) = core.first(d)?;
        let whole = Gap::new(&self.whole, start, other);
        let (t, normal) = if whole.distance() < whole.near {
            (0.0, side)
        } else {
            whole.first(d).unwrap_or((late, side))
        };
        // Where their sides lie on each other, in the middle.
        let tangent = normal.perp();
        let shift = (start + d * t).dot(tangent);
        let (a, b) = self.whole.side(-normal, tangent);
        let (c, e) = other.side(normal, tangent);
        let middle = ((a + shift).max(c) + (b + shift).min(e)) / 2.0;
        let point = normal * other.span(normal).1 + tangent * middle;
        Some(RayHit {
            point: point.as_vec2(),
            // No minus zeros: a script prints them.
            normal: (normal + DVec2::ZERO).as_vec2(),
            distance: (d.length() * t) as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::overlaps;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    fn bx(x: f32, y: f32) -> Shape {
        Shape::Aabb {
            half_size: Vec2::new(x, y),
        }
    }

    fn near(a: Vec2, b: Vec2) -> bool {
        a.distance(b) < 1e-3
    }

    /// The same answer as the areas' test, touching included.
    #[test]
    fn it_agrees_with_overlaps() {
        let ramp = Shape::Ramp {
            half_size: Vec2::splat(5.0),
            drop: [6.0, 0.0],
            joined: [true, false],
        };
        // Beside a slope, `f32` does not tell a touch from an overlap.
        let all = [
            (bx(4.0, 2.0), 0.0),
            (Shape::Circle { radius: 3.0 }, 0.0),
            (ramp, 0.013),
        ];
        for (other, off) in all {
            for i in 0..1600 {
                let at = Vec2::new((i % 40) as f32, (i / 40) as f32) * 0.5 - 10.0 + off;
                for (probe, shape) in [
                    (Probe::circle(2.0), Shape::Circle { radius: 2.0 }),
                    (Probe::circle(0.0), Shape::Circle { radius: 0.0 }),
                    (Probe::rect(Vec2::new(6.0, 2.0), 0.0), bx(3.0, 1.0)),
                ] {
                    assert_eq!(
                        probe.touches(at, &other, Vec2::ZERO),
                        overlaps(at, &shape, Vec2::ZERO, &other),
                        "{shape:?} at {at} on {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_turned_box_reaches_where_it_points() {
        let wall = bx(1.0, 1.0);
        let long = Vec2::new(20.0, 2.0);
        let at = Vec2::new(0.0, 9.0);
        assert!(!Probe::rect(long, 0.0).touches(at, &wall, Vec2::ZERO));
        assert!(Probe::rect(long, FRAC_PI_2).touches(at, &wall, Vec2::ZERO));
        // Side by side after a quarter turn: still no overlap.
        let at = Vec2::new(0.0, 11.0);
        assert!(!Probe::rect(long, FRAC_PI_2).touches(at, &wall, Vec2::ZERO));
        // In the upright box round it, not in it.
        let slanted = Probe::rect(long, FRAC_PI_4);
        assert!(!slanted.touches(Vec2::new(-5.0, 5.0), &wall, Vec2::ZERO));
        assert!(slanted.touches(Vec2::new(5.0, 5.0), &wall, Vec2::ZERO));
    }

    #[test]
    fn a_cast_stops_where_it_touches() {
        let to = Vec2::new(100.0, 0.0);
        let at = Vec2::new(50.0, 0.0);
        let hit = Probe::circle(5.0)
            .cast(Vec2::ZERO, to, &bx(10.0, 10.0), at)
            .unwrap();
        assert!((hit.distance - 35.0).abs() < 1e-4, "{hit:?}");
        assert!(near(hit.point, Vec2::new(40.0, 0.0)) && hit.normal == Vec2::NEG_X);
        // Two boxes half beside each other: the middle of what touches.
        let hit = Probe::rect(Vec2::splat(20.0), 0.0)
            .cast(Vec2::new(0.0, 10.0), to, &bx(10.0, 10.0), at)
            .unwrap();
        assert!(hit.distance < 31.0, "{hit:?}");
        assert!(hit.normal == Vec2::NEG_X && (hit.point.x - 40.0).abs() < 1e-3);
        assert!((0.0..=10.0).contains(&hit.point.y), "{hit:?}");
        // A corner first.
        let hit = Probe::rect(Vec2::splat(10.0), FRAC_PI_4)
            .cast(Vec2::ZERO, to, &bx(10.0, 10.0), at)
            .unwrap();
        assert!(
            (hit.distance - (40.0 - 50f32.sqrt())).abs() < 1e-3,
            "{hit:?}"
        );
        assert!(near(hit.point, Vec2::new(40.0, 0.0)));
        // A round one on a corner: pushed off at a slant.
        let hit = Probe::circle(5.0)
            .cast(
                Vec2::new(0.0, -13.0),
                to - Vec2::Y * 13.0,
                &bx(10.0, 10.0),
                at,
            )
            .unwrap();
        assert!((hit.distance - 36.0).abs() < 1e-3, "{hit:?}");
        assert!(near(hit.point, Vec2::new(40.0, -10.0)) && near(hit.normal, Vec2::new(-0.8, -0.6)));
        // Too short, and past it.
        let probe = Probe::circle(5.0);
        assert!(
            probe
                .cast(Vec2::ZERO, Vec2::new(34.0, 0.0), &bx(10.0, 10.0), at)
                .is_none()
        );
        let beside = Vec2::new(0.0, 15.5);
        assert!(
            probe
                .cast(beside, to + beside, &bx(10.0, 10.0), at)
                .is_none()
        );
    }

    #[test]
    fn a_cast_from_inside_hits_at_once_and_one_from_beside_only_going_in() {
        let floor = bx(50.0, 5.0);
        let probe = Probe::rect(Vec2::splat(10.0), 0.0);
        let hit = probe
            .cast(Vec2::ZERO, Vec2::new(0.0, 9.0), &floor, Vec2::ZERO)
            .unwrap();
        assert_eq!((hit.distance, hit.point), (0.0, Vec2::ZERO));
        assert_eq!(hit.normal, Vec2::NEG_Y);
        // No way to go: in it or not.
        assert!(
            probe
                .cast(Vec2::ZERO, Vec2::ZERO, &floor, Vec2::ZERO)
                .is_some()
        );
        let far = Vec2::new(0.0, 30.0);
        assert!(probe.cast(far, far, &floor, Vec2::ZERO).is_none());
        // On the floor, and a hair in it, as a body that landed.
        for y in [-10.0, -9.9999] {
            let on = Vec2::new(0.0, y);
            for way in [Vec2::X, Vec2::NEG_X, Vec2::NEG_Y, Vec2::new(1.0, -1.0)] {
                let hit = probe.cast(on, on + way * 20.0, &floor, Vec2::ZERO);
                assert!(hit.is_none(), "{way}: {hit:?}");
            }
            let hit = probe
                .cast(on, on + Vec2::new(5.0, 5.0), &floor, Vec2::ZERO)
                .unwrap();
            assert!(hit.distance < 1e-3 && hit.normal == Vec2::NEG_Y, "{hit:?}");
        }
    }

    #[test]
    fn odd_numbers_never_panic() {
        let odd = [
            0.0,
            -3.0,
            1e-30,
            1e30,
            f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        let shapes = [bx(1.0, 1.0), bx(0.0, 0.0), Shape::Circle { radius: 1.0 }];
        for a in odd {
            for b in odd {
                for probe in [Probe::circle(a), Probe::rect(Vec2::new(a, b), b)] {
                    for shape in shapes {
                        let _ = probe.touches(Vec2::new(b, a), &shape, Vec2::ZERO);
                        let _ = probe.touches(Vec2::ZERO, &shape, Vec2::new(a, b));
                        for (from, to) in
                            [(Vec2::ZERO, Vec2::new(a, b)), (Vec2::new(a, b), Vec2::X)]
                        {
                            if let Some(hit) = probe.cast(from, to, &shape, Vec2::ZERO) {
                                assert!(!hit.distance.is_nan() && !hit.normal.is_nan(), "{hit:?}");
                            }
                        }
                    }
                }
            }
        }
        let unit = bx(1.0, 1.0);
        assert!(!Probe::circle(f32::NAN).touches(Vec2::ZERO, &unit, Vec2::ZERO));
        assert!(!Probe::circle(1.0).touches(Vec2::NAN, &unit, Vec2::ZERO));
        assert!(Probe::circle(f32::INFINITY).touches(Vec2::ZERO, &unit, Vec2::ZERO));
        assert!(Probe::rect(Vec2::splat(-4.0), 0.0).touches(Vec2::X * 2.0, &unit, Vec2::ZERO));
    }
}
