//! Lines with a width and filled outlines, as triangles (ADR-166): what
//! `Line2D`, `Polygon2D` and a script's `draw` table are made of.
//!
//! A line's pieces share the inner side of every corner, so one that lets
//! the ground through shows no darker spots where it turns.

use ember_core::{Color, Variant, VariantValue};
use ember_servers::ColorVertex;
use glam::Vec2;

/// How a line turns a corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineJoint {
    /// Pointed; a corner too sharp for it is cut flat.
    #[default]
    Sharp,
    /// Cut flat.
    Bevel,
    Round,
}

impl LineJoint {
    pub const NAMES: [&'static str; 3] = ["Sharp", "Bevel", "Round"];
}

/// How a line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineCap {
    /// At the point.
    #[default]
    Flat,
    /// Half its width past the point.
    Square,
    /// Half a circle past the point.
    Round,
}

impl LineCap {
    pub const NAMES: [&'static str; 3] = ["Flat", "Square", "Round"];
}

macro_rules! named {
    ($t:ty, [$($v:ident),*]) => {
        impl VariantValue for $t {
            fn to_variant(&self) -> Variant {
                Variant::String(Self::NAMES[*self as usize].into())
            }

            fn from_variant(v: &Variant) -> Option<Self> {
                let at = Self::NAMES.iter().position(|n| Some(*n) == v.as_str())?;
                [$(Self::$v),*].get(at).copied()
            }
        }
    };
}
named!(LineJoint, [Sharp, Bevel, Round]);
named!(LineCap, [Flat, Square, Round]);

/// How a line is drawn. Width and colour go evenly from the first point to
/// the last, by length.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Stroke {
    pub width: f32,
    pub end_width: f32,
    pub color: Color,
    pub end_color: Color,
    pub joint: LineJoint,
    pub cap: LineCap,
    /// From the last point back to the first.
    pub closed: bool,
    /// How long each dash is; 0 for a whole line.
    pub dash: f32,
    /// How long the space after a dash is.
    pub gap: f32,
    /// Moves the dashes along the line.
    pub dash_offset: f32,
}

impl Stroke {
    pub fn new(width: f32, color: Color) -> Self {
        Self {
            width,
            end_width: width,
            color,
            end_color: color,
            joint: LineJoint::Sharp,
            cap: LineCap::Flat,
            closed: false,
            dash: 0.0,
            gap: 0.0,
            dash_offset: 0.0,
        }
    }
}

/// A sharp corner longer than this many half widths is cut flat.
const SHARPEST: f32 = 4.0;
/// The most dashes one line is cut into: smaller ones are made longer.
const MOST_DASHES: f32 = 4096.0;

/// A point of a line, and how far along it is, 0 to 1.
#[derive(Clone, Copy)]
struct Spot {
    at: Vec2,
    t: f32,
}

/// Add the triangles of the line through `points` to `out`. Points on top
/// of each other count once; fewer than two draw nothing.
pub fn stroke(points: &[Vec2], style: &Stroke, out: &mut Vec<ColorVertex>) {
    if !(style.width > 0.0 || style.end_width > 0.0) || points.iter().any(|p| !p.is_finite()) {
        return;
    }
    let near = |a: Vec2, b: Vec2| a.distance_squared(b) < 1e-8;
    let mut line: Vec<Vec2> = Vec::with_capacity(points.len() + 1);
    for &p in points {
        if line.last().is_none_or(|&l| !near(l, p)) {
            line.push(p);
        }
    }
    while style.closed && line.len() > 1 && near(line[0], line[line.len() - 1]) {
        line.pop();
    }
    if line.len() < 2 {
        return;
    }
    let closed = style.closed && line.len() > 2;
    let mut length: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    if closed {
        length += line[line.len() - 1].distance(line[0]);
    }
    let mut spots = Vec::with_capacity(line.len() + 1);
    let mut done = 0.0;
    for (i, &at) in line.iter().enumerate() {
        if i > 0 {
            done += line[i - 1].distance(at);
        }
        spots.push(Spot {
            at,
            t: done / length,
        });
    }
    if !(style.dash > 0.0 && style.gap > 0.0) {
        piece(&spots, closed, style, out);
        return;
    }
    if closed {
        spots.push(Spot {
            at: line[0],
            t: 1.0,
        });
    }
    let period = (style.dash + style.gap).max(length / MOST_DASHES);
    let dash = period * style.dash / (style.dash + style.gap);
    let mut start = -style.dash_offset.rem_euclid(period);
    if !start.is_finite() {
        start = 0.0;
    }
    while start < length {
        let (from, to) = (start.max(0.0), (start + dash).min(length));
        if to > from {
            piece(
                &between(&spots, from / length, to / length),
                false,
                style,
                out,
            );
        }
        start += period;
    }
}

/// The part of `spots` from `a` to `b` along it.
fn between(spots: &[Spot], a: f32, b: f32) -> Vec<Spot> {
    let place = |t: f32| {
        let i = spots
            .partition_point(|s| s.t <= t)
            .clamp(1, spots.len() - 1);
        let (p, q) = (spots[i - 1], spots[i]);
        let f = ((t - p.t) / (q.t - p.t).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        Spot {
            at: p.at.lerp(q.at, f),
            t,
        }
    };
    let mut out = vec![place(a)];
    out.extend(spots.iter().filter(|s| s.t > a && s.t < b));
    out.push(place(b));
    out.dedup_by(|x, y| x.at.distance_squared(y.at) < 1e-10);
    out
}

/// How many straight pieces a turn of `angle` radians takes at `radius`.
fn pieces(angle: f32, radius: f32) -> usize {
    let round = 8.0 + 4.0 * radius.max(0.0).sqrt();
    ((angle.abs() / std::f32::consts::TAU * round.min(96.0)).ceil() as usize).max(1)
}

fn piece(spots: &[Spot], closed: bool, style: &Stroke, out: &mut Vec<ColorVertex>) {
    let n = spots.len();
    if n < 2 {
        return;
    }
    let half = |t: f32| (style.width + (style.end_width - style.width) * t).max(0.0) / 2.0;
    let color = |t: f32| {
        let (a, b) = (style.color, style.end_color);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Color::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
    };
    let sides = if closed { n } else { n - 1 };
    let way = |i: usize| (spots[(i + 1) % n].at - spots[i].at).normalize_or_zero();
    let long = |i: usize| spots[i].at.distance(spots[(i + 1) % n].at);
    let tri = |out: &mut Vec<ColorVertex>, t: f32, p: [Vec2; 3]| {
        out.extend(p.map(|p| ColorVertex::new(p, color(t))));
    };
    // The two sides of every piece where it starts and ends, moved where
    // a corner needs it: left is `-perp`, right is `+perp`.
    let mut starts = Vec::with_capacity(sides);
    let mut ends = Vec::with_capacity(sides);
    for i in 0..sides {
        let side = way(i).perp();
        let (a, b) = (spots[i], spots[(i + 1) % n]);
        // A closed line's last piece ends where the line is over.
        let bt = if i + 1 == n { 1.0 } else { b.t };
        starts.push([a.at - side * half(a.t), a.at + side * half(a.t)]);
        ends.push([b.at - side * half(bt), b.at + side * half(bt)]);
    }
    for i in if closed { 0..n } else { 1..n - 1 } {
        let before = (i + sides - 1) % sides;
        let (d0, d1) = (way(before), way(i));
        let Spot { at, t } = spots[i];
        let h = half(t);
        let turn = d0.perp_dot(d1);
        if h <= 0.0 || turn.abs() < 1e-4 && d0.dot(d1) > 0.0 {
            continue;
        }
        // The outside of the corner: left when it turns right.
        let (out_side, in_side) = if turn > 0.0 { (0, 1) } else { (1, 0) };
        let sign = if turn > 0.0 { -1.0 } else { 1.0 };
        let (n0, n1) = (d0.perp() * sign, d1.perp() * sign);
        let middle = (n0 + n1).normalize_or_zero();
        let stretch = 1.0 / middle.dot(n0).max(1e-3);
        // Both pieces meet at the inner corner, unless one is too short to
        // reach it.
        let reach = h * (stretch * stretch - 1.0).max(0.0).sqrt();
        let mut inner = at;
        if middle != Vec2::ZERO && reach < long(before).min(long(i)) {
            inner = at - middle * h * stretch;
            ends[before][in_side] = inner;
            starts[i][in_side] = inner;
        }
        let (a, b) = (at + n0 * h, at + n1 * h);
        ends[before][out_side] = a;
        starts[i][out_side] = b;
        match style.joint {
            LineJoint::Round => {
                let angle = n0.angle_between(n1);
                // Straight back: round the end.
                let angle = if middle == Vec2::ZERO {
                    std::f32::consts::PI
                } else {
                    angle
                };
                let many = pieces(angle, h);
                let on =
                    |k: usize| at + Vec2::from_angle(angle * k as f32 / many as f32).rotate(n0) * h;
                tri(out, t, [inner, a, at]);
                tri(out, t, [inner, at, b]);
                for k in 0..many {
                    tri(out, t, [at, on(k), on(k + 1)]);
                }
            }
            LineJoint::Sharp if middle != Vec2::ZERO && stretch <= SHARPEST => {
                let tip = at + middle * h * stretch;
                tri(out, t, [inner, a, tip]);
                tri(out, t, [inner, tip, b]);
            }
            _ => tri(out, t, [inner, a, b]),
        }
    }
    for i in 0..sides {
        let (ta, tb) = (spots[i].t, if i + 1 == n { 1.0 } else { spots[i + 1].t });
        let (ca, cb) = (color(ta), color(tb));
        let ([al, ar], [bl, br]) = (starts[i], ends[i]);
        out.extend([
            ColorVertex::new(al, ca),
            ColorVertex::new(ar, ca),
            ColorVertex::new(br, cb),
            ColorVertex::new(al, ca),
            ColorVertex::new(br, cb),
            ColorVertex::new(bl, cb),
        ]);
    }
    if closed || style.cap == LineCap::Flat {
        return;
    }
    let caps = [(spots[0], -way(0)), (spots[n - 1], way(n - 2))];
    for (Spot { at, t }, out_way) in caps {
        let h = half(t);
        if h <= 0.0 {
            continue;
        }
        let side = out_way.perp() * h;
        if style.cap == LineCap::Square {
            let far = out_way * h;
            tri(out, t, [at - side, at + side, at + side + far]);
            tri(out, t, [at - side, at + side + far, at - side + far]);
            continue;
        }
        let many = pieces(std::f32::consts::PI, h);
        let on = |k: usize| {
            let angle = std::f32::consts::PI * k as f32 / many as f32;
            at + Vec2::from_angle(angle).rotate(-side)
        };
        for k in 0..many {
            tri(out, t, [at, on(k), on(k + 1)]);
        }
    }
}

fn inside_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let (d0, d1, d2) = (
        (b - a).perp_dot(p - a),
        (c - b).perp_dot(p - b),
        (a - c).perp_dot(p - c),
    );
    d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0
}

/// The shape between `points` cut into triangles: three points each, all
/// wound alike. One whose sides cross is filled as well as it can be.
pub fn triangulate(points: &[Vec2]) -> Vec<Vec2> {
    if points.len() < 3 || points.iter().any(|p| !p.is_finite()) {
        return Vec::new();
    }
    let n = points.len();
    let area: f32 = (0..n)
        .map(|i| points[i].perp_dot(points[(i + 1) % n]))
        .sum();
    let mut idx: Vec<usize> = (0..n).collect();
    if area < 0.0 {
        idx.reverse();
    }
    let mut out = Vec::with_capacity((n - 2) * 3);
    let mut from = 0;
    while idx.len() > 3 {
        let n = idx.len();
        let corner = |i: usize| {
            [
                points[idx[(i + n - 1) % n]],
                points[idx[i % n]],
                points[idx[(i + 1) % n]],
            ]
        };
        // Looked for from where the last was cut: the next is often there.
        let ear = (0..n).map(|k| (from + k) % n).find(|&i| {
            let [a, b, c] = corner(i);
            (b - a).perp_dot(c - b) > 0.0
                && idx
                    .iter()
                    .map(|&j| points[j])
                    .filter(|&p| p != a && p != b && p != c)
                    .all(|p| !inside_triangle(p, a, b, c))
        });
        // None: a straight corner goes first, without a triangle.
        let flat = || {
            (0..n).find(|&i| {
                let [a, b, c] = corner(i);
                (b - a).perp_dot(c - b).abs() <= 1e-6
            })
        };
        let i = match ear {
            Some(i) => {
                out.extend(corner(i));
                i
            }
            None => match flat() {
                Some(i) => i,
                None => {
                    out.extend(corner(0));
                    0
                }
            },
        };
        idx.remove(i);
        from = i.saturating_sub(1);
    }
    let last = [points[idx[0]], points[idx[1]], points[idx[2]]];
    if (last[1] - last[0]).perp_dot(last[2] - last[1]) != 0.0 {
        out.extend(last);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn area(t: &[Vec2]) -> f32 {
        t.as_chunks::<3>()
            .0
            .iter()
            .map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() / 2.0)
            .sum()
    }

    fn drawn(points: &[Vec2], style: &Stroke) -> Vec<Vec2> {
        let mut out = Vec::new();
        stroke(points, style, &mut out);
        assert!(out.iter().all(|v| v.pos.is_finite()));
        out.iter().map(|v| v.pos).collect()
    }

    /// How many triangles hold `p`, away from their sides.
    fn layers(t: &[Vec2], p: Vec2) -> usize {
        t.as_chunks::<3>()
            .0
            .iter()
            .filter(|t| {
                let d = [0, 1, 2].map(|i| (t[(i + 1) % 3] - t[i]).perp_dot(p - t[i]));
                d.iter().all(|d| *d > 1e-3) || d.iter().all(|d| *d < -1e-3)
            })
            .count()
    }

    fn style() -> Stroke {
        Stroke::new(2.0, Color::WHITE)
    }

    #[test]
    fn a_line_has_its_width_and_its_ends() {
        let line = [v(0.0, 0.0), v(10.0, 0.0)];
        assert_eq!(area(&drawn(&line, &style())), 20.0);
        let mut s = style();
        s.cap = LineCap::Square;
        assert_eq!(area(&drawn(&line, &s)), 24.0);
        s.cap = LineCap::Round;
        let round = area(&drawn(&line, &s));
        assert!((round - 23.1).abs() < 0.3, "{round}");
        let mut s = style();
        s.end_width = 0.0;
        assert_eq!(area(&drawn(&line, &s)), 10.0);
    }

    #[test]
    fn a_corner_is_covered_once() {
        let corner = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)];
        // Two arms of 20, and the corner's own shape outside them.
        for (joint, expected) in [
            (LineJoint::Sharp, 40.0),
            (LineJoint::Bevel, 39.5),
            (LineJoint::Round, 39.7),
        ] {
            let mut s = style();
            s.joint = joint;
            let t = drawn(&corner, &s);
            assert!((area(&t) - expected).abs() < 0.15, "{joint:?} {}", area(&t));
            for x in 0..24 {
                for y in 0..24 {
                    let p = v(x as f32 * 0.5 - 0.57, y as f32 * 0.5 - 1.13);
                    assert!(layers(&t, p) <= 1, "{joint:?} {p}");
                }
            }
        }
        // The same when it turns the other way.
        let other = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, -10.0)];
        assert!((area(&drawn(&other, &style())) - 40.0).abs() < 1e-3);
    }

    #[test]
    fn a_closed_line_has_no_ends() {
        let square = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)];
        let mut s = style();
        s.closed = true;
        s.cap = LineCap::Square;
        let t = drawn(&square, &s);
        assert!((area(&t) - 80.0).abs() < 1e-3, "{}", area(&t));
        // The first point given again at its end is the same line.
        let mut again = square.to_vec();
        again.push(square[0]);
        assert!((area(&drawn(&again, &s)) - 80.0).abs() < 1e-3);
    }

    #[test]
    fn dashes_go_round_corners_and_stay_few() {
        let corner = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)];
        let mut s = style();
        (s.dash, s.gap) = (2.0, 2.0);
        // 20 long: five dashes of 2.
        assert!((area(&drawn(&corner, &s)) - 20.0).abs() < 1e-3);
        s.dash_offset = 1.0;
        assert!((area(&drawn(&corner, &s)) - 20.0).abs() < 0.01);
        (s.dash, s.gap, s.dash_offset) = (1e-6, 1e-6, f32::NAN);
        let many = drawn(&[v(0.0, 0.0), v(1e6, 0.0)], &s).len();
        assert!(many <= 6 * 4200, "{many}");
    }

    #[test]
    fn odd_lines_draw_what_they_can() {
        assert!(drawn(&[], &style()).is_empty());
        assert!(drawn(&[v(1.0, 1.0)], &style()).is_empty());
        assert!(drawn(&[v(1.0, 1.0); 4], &style()).is_empty());
        assert!(drawn(&[v(0.0, 0.0), v(f32::NAN, 1.0)], &style()).is_empty());
        for joint in [LineJoint::Sharp, LineJoint::Bevel, LineJoint::Round] {
            let mut s = style();
            s.joint = joint;
            // Straight back over itself, and a needle's point.
            assert!(!drawn(&[v(0.0, 0.0), v(9.0, 0.0), v(0.0, 0.0)], &s).is_empty());
            let needle = drawn(&[v(0.0, 0.0), v(50.0, 0.0), v(0.0, 1.0)], &s);
            assert!(needle.iter().all(|p| p.x < 55.0), "{joint:?}");
            s.closed = true;
            assert!(!drawn(&[v(0.0, 0.0), v(9.0, 0.0)], &s).is_empty());
        }
    }

    #[test]
    fn shapes_are_filled_once() {
        let l = [
            v(0.0, 0.0),
            v(3.0, 0.0),
            v(3.0, 1.0),
            v(1.0, 1.0),
            v(1.0, 3.0),
            v(0.0, 3.0),
        ];
        assert_eq!(area(&triangulate(&l)), 5.0);
        let mut back = l;
        back.reverse();
        assert_eq!(area(&triangulate(&back)), 5.0);
        // Points on a straight side.
        let side = [
            v(0.0, 0.0),
            v(1.0, 0.0),
            v(2.0, 0.0),
            v(2.0, 2.0),
            v(0.0, 2.0),
        ];
        assert_eq!(area(&triangulate(&side)), 4.0);
        assert!(triangulate(&[v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)]).is_empty());
        // Crossing itself: something, and it ends.
        let bow = [v(0.0, 0.0), v(2.0, 2.0), v(2.0, 0.0), v(0.0, 2.0)];
        assert!(!triangulate(&bow).is_empty());
        let star: Vec<Vec2> = (0..400)
            .map(|i| {
                let r = if i % 2 == 0 { 10.0 } else { 4.0 };
                Vec2::from_angle(i as f32 / 400.0 * std::f32::consts::TAU) * r
            })
            .collect();
        assert_eq!(triangulate(&star).len(), 398 * 3);
    }
}
