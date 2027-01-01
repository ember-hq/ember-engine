// Ember's own: solid ground made of many polygons, whose inner sides push
// nothing (ADR-153). A box that slides from one piece to the next would else
// meet the side of the next one, though it is inside the ground.
//
// A piece stays a solid polygon. Only when the way out of it goes through a
// side where the ground goes on is its top taken instead, by the one-sided
// chain rule (Gauss map), which knows the neighbours' slopes. What is under the
// ground, in a cave, meets its underside and the walls there.

use super::{
    collide_chain_segment_and_circle, collide_chain_segment_and_polygon,
    collide_polygon_and_circle, collide_polygons, make_capsule_polygon, make_id,
};
use crate::collision::{Circle, GroundTop, LocalManifold, Polygon, ShapeGeometry};
use crate::constants::speculative_distance;
use crate::distance::SimplexCache;
use crate::hull::MAX_POLYGON_VERTICES;
use crate::math_functions::{
    Transform, VEC2_ZERO, Vec2, cross, dot, lerp, mul_add, normalize, right_perp, sub,
    transform_point,
};

/// Half a degree.
const SIN_TOL: f32 = 0.01;

impl GroundTop {
    /// Whether the ground may push something that it meets `at` along
    /// `normal`: not through a side where it goes on, but for what leans over
    /// the edge between two slopes.
    pub fn pushes(&self, normal: Vec2, at: Vec2) -> bool {
        let (p1, p2) = (self.top.segment.point1, self.top.segment.point2);
        let edge = normalize(sub(p2, p1));
        let aside = dot(normal, edge);
        if aside.abs() <= SIN_TOL {
            return true;
        }
        let (joined, next) = if aside < 0.0 {
            (self.joined[0], normalize(sub(p1, self.top.ghost1)))
        } else {
            (self.joined[1], normalize(sub(self.top.ghost2, p2)))
        };
        // Under what is beside it, a side is open.
        if !joined || self.is_under((aside > 0.0) as usize, at) {
            return true;
        }
        let over = right_perp(next);
        // Between its own top's normal and the next one's.
        if aside < 0.0 {
            dot(normal, over) > 0.0 && cross(next, edge) > SIN_TOL && cross(normal, over) <= SIN_TOL
        } else {
            dot(normal, over) > 0.0 && cross(edge, next) > SIN_TOL && cross(over, normal) <= SIN_TOL
        }
    }

    /// The way down: along the sides.
    fn down(&self) -> Vec2 {
        normalize(sub(self.under[0], self.top.segment.point1))
    }

    /// Whether `p` is lower than the ground past that end.
    fn is_under(&self, end: usize, p: Vec2) -> bool {
        dot(sub(p, self.under[end]), self.down()) > 0.0
    }

    /// Whether what has its middle at `p` is in this piece: over its lowest
    /// point and between its sides.
    fn holds(&self, solid: &Polygon, p: Vec2) -> bool {
        let down = self.down();
        let aside = right_perp(down);
        let points = &solid.vertices[..solid.count as usize];
        let along = |way: Vec2| {
            let of = |v: &Vec2| dot(sub(*v, p), way);
            let least = points.iter().map(of).fold(f32::MAX, f32::min);
            (least, points.iter().map(of).fold(f32::MIN, f32::max))
        };
        let (from, to) = along(aside);
        from <= 0.0 && to >= 0.0 && along(down).1 > 0.0
    }

    /// Whether `whole`, the contact with the solid piece, is the right one.
    /// `inside`: whether what it meets has its middle in the piece.
    fn takes(&self, whole: &LocalManifold, inside: impl Fn() -> bool) -> bool {
        let n = whole.point_count as usize;
        let mut at = VEC2_ZERO;
        for point in &whole.points[..n] {
            at = mul_add(at, 1.0 / n as f32, point.point);
        }
        if self.pushes(whole.normal, at) {
            return true;
        }
        // Out through the underside, by something that leans.
        let down = self.down();
        dot(whole.normal, down) > cross(whole.normal, down).abs() && !inside()
    }
}

/// The contact between a piece of ground and a circle, capsule or polygon.
pub fn collide_ground(
    ground: &GroundTop,
    solid: &Polygon,
    other: &ShapeGeometry,
    xf: Transform,
    cache: &mut SimplexCache,
) -> LocalManifold {
    if let ShapeGeometry::Circle(circle) = other {
        let whole = collide_polygon_and_circle(solid, circle, xf);
        let inside = || ground.holds(solid, transform_point(xf, circle.center));
        if whole.point_count == 0 || ground.takes(&whole, inside) {
            return whole;
        }
        let top = collide_chain_segment_and_circle(&ground.top, circle, xf);
        if top.point_count > 0 {
            return top;
        }
        return if inside() {
            circle_out(ground, circle, xf)
        } else {
            LocalManifold::default()
        };
    }
    let capsule;
    let polygon = match other {
        ShapeGeometry::Polygon(p) => p,
        ShapeGeometry::Capsule(c) => {
            capsule = make_capsule_polygon(c.center1, c.center2, c.radius);
            &capsule
        }
        _ => return LocalManifold::default(),
    };
    let whole = collide_polygons(solid, polygon, xf);
    let inside = || ground.holds(solid, transform_point(xf, polygon.centroid));
    if whole.point_count == 0 || ground.takes(&whole, inside) {
        return whole;
    }
    *cache = SimplexCache::default();
    let top = collide_chain_segment_and_polygon(&ground.top, polygon, xf, cache);
    if top.point_count > 0 {
        return top;
    }
    if inside() {
        polygon_out(ground, polygon, xf)
    } else {
        LocalManifold::default()
    }
}

/// The top's line: its left end, its way and what is up.
fn line(ground: &GroundTop) -> (Vec2, Vec2, f32, Vec2) {
    let (p1, p2) = (ground.top.segment.point1, ground.top.segment.point2);
    let edge = normalize(sub(p2, p1));
    (p1, edge, dot(sub(p2, p1), edge), right_perp(edge))
}

/// A circle whose middle is in the ground goes up. One that is over it
/// belongs to the piece beside.
fn circle_out(ground: &GroundTop, circle: &Circle, xf: Transform) -> LocalManifold {
    let mut manifold = LocalManifold::default();
    let (p1, edge, long, up) = line(ground);
    let from = sub(transform_point(xf, circle.center), p1);
    let (along, over) = (dot(from, edge), dot(from, up));
    if over >= 0.0 || along < 0.0 || along > long {
        return manifold;
    }
    let deepest = mul_add(add_along(p1, edge, along), over - circle.radius, up);
    manifold.normal = up;
    manifold.points[0].point = lerp(add_along(p1, edge, along), deepest, 0.5);
    manifold.points[0].separation = over - circle.radius;
    manifold.point_count = 1;
    manifold
}

fn add_along(p: Vec2, way: Vec2, far: f32) -> Vec2 {
    mul_add(p, far, way)
}

/// A body whose middle is in the ground goes up.
fn polygon_out(ground: &GroundTop, polygon: &Polygon, xf: Transform) -> LocalManifold {
    let mut manifold = LocalManifold::default();
    let (p1, edge, long, up) = line(ground);
    if dot(sub(transform_point(xf, polygon.centroid), p1), up) >= 0.0 {
        return manifold;
    }
    let count = polygon.count as usize;
    let mut points = [VEC2_ZERO; MAX_POLYGON_VERTICES];
    let mut deepest = (f32::MAX, 0);
    let (mut from, mut to) = (f32::MAX, f32::MIN);
    for i in 0..count {
        points[i] = transform_point(xf, polygon.vertices[i]);
        let at = sub(points[i], p1);
        let (along, over) = (dot(at, edge), dot(at, up));
        (from, to) = (from.min(along), to.max(along));
        if over < deepest.0 {
            deepest = (over, i);
        }
    }
    let (over, i) = deepest;
    let separation = over - polygon.radius;
    if to < 0.0 || from > long || separation > speculative_distance() {
        return manifold;
    }
    let along = dot(sub(points[i], p1), edge).clamp(0.0, long);
    let top = add_along(p1, edge, along);
    manifold.normal = up;
    manifold.points[0].point = mul_add(top, 0.5 * separation, up);
    manifold.points[0].separation = separation;
    manifold.points[0].id = make_id(2, i as i32);
    manifold.point_count = 1;
    manifold
}
