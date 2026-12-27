//! Convex pieces: a mask's outlines cut into convex polygons of at most
//! [`PieceSettings::max_vertices`] corners, the shapes a rigid-body
//! library takes.
//!
//! Per 4-connected piece of the mask: trace its outer loop and holes,
//! simplify them, join each hole to the outline by a bridge (one loop),
//! cut that into triangles (ear clipping), merge neighbour triangles
//! while the result stays convex (Hertel–Mehlhorn), then drop slivers.
//! All the tests are exact integer tests on pixel corners. When a
//! simplified loop cannot be cut (its simplification crossed itself), it
//! is cut again unsimplified; if that fails too, the piece is covered by
//! rectangles ([`Mask::rects`]), which always works.

#[cfg(test)]
use super::PixelRect;
use super::outline::{Corner, area2, cross, simplify, trace};
use super::{Component, Connectivity, Mask};
use glam::Vec2;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A fast hasher for the edge maps (pairs of small indices); the
/// standard one is built to resist attacks, which costs here.
#[derive(Default)]
struct EdgeHasher(u64);

impl Hasher for EdgeHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type EdgeMap = HashMap<(usize, usize), usize, BuildHasherDefault<EdgeHasher>>;

/// How [`Mask::pieces`] builds its shapes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieceSettings {
    /// How far, in pixels, a simplified outline may stray from the
    /// pixels' edges. 0 keeps every corner (exact, many pieces).
    pub simplify: f32,
    /// The most corners a piece may have. Box2D (and Ember's physics, a
    /// fork of it) take at most 8.
    pub max_vertices: usize,
    /// Pieces smaller than this, in square pixels, are dropped.
    pub min_area: f32,
    /// Pieces thinner than this, in pixels (area ÷ longest side), are
    /// dropped: physics libraries refuse or misbehave on slivers.
    pub min_thickness: f32,
}

impl Default for PieceSettings {
    fn default() -> Self {
        Self {
            simplify: 0.75,
            max_vertices: 8,
            min_area: 0.5,
            min_thickness: 0.25,
        }
    }
}

/// A mask's collision shapes, in the mask's pixel space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pieces {
    /// Convex polygons, each with 3 to `max_vertices` corners, wound the
    /// same way as outer loops (positive area in the y-down pixel space).
    pub pieces: Vec<Vec<Vec2>>,
    /// The simplified outlines (outer loops and holes), for drawing and
    /// for libraries that cut shapes themselves.
    pub loops: Vec<Vec<Vec2>>,
    /// Mask pieces that had to be covered by rectangles.
    pub fallbacks: u32,
    /// Slivers dropped.
    pub dropped: u32,
}

/// Convex shapes in a body's own space, in metres: what a physics body
/// takes (`replace_shapes`). Each piece has 3 to 8 corners, wound
/// counter-clockwise in a y-up space (and so clockwise on a y-down
/// screen, see [`Pieces::to_metres`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConvexShapes {
    pub pieces: Vec<Vec<Vec2>>,
}

impl ConvexShapes {
    /// The total area, in square metres.
    pub fn area(&self) -> f32 {
        self.pieces.iter().map(|p| polygon_area(p).abs()).sum()
    }
}

/// Signed area of a polygon (shoelace).
pub fn polygon_area(p: &[Vec2]) -> f32 {
    let n = p.len();
    (0..n).map(|i| p[i].perp_dot(p[(i + 1) % n])).sum::<f32>() / 2.0
}

impl Pieces {
    /// The pieces in a body's space, in metres: pixel `origin` is the
    /// body's origin and one pixel is `metres_per_pixel`. With `flip_y`
    /// (a physics world whose y goes up), y changes sign; the winding is
    /// kept counter-clockwise either way.
    pub fn to_metres(&self, origin: Vec2, metres_per_pixel: f32, flip_y: bool) -> ConvexShapes {
        let sy = if flip_y { -1.0 } else { 1.0 };
        let pieces = self
            .pieces
            .iter()
            .map(|p| {
                let mut out: Vec<Vec2> = p
                    .iter()
                    .map(|v| {
                        let d = (*v - origin) * metres_per_pixel;
                        Vec2::new(d.x, d.y * sy)
                    })
                    .collect();
                if polygon_area(&out) < 0.0 {
                    out.reverse();
                }
                out
            })
            .collect();
        ConvexShapes { pieces }
    }
}

impl Mask {
    /// The mask's convex collision pieces (see the module notes). Every
    /// 4-connected piece of the mask is done on its own, so the result
    /// covers the whole mask, held together or not.
    pub fn pieces(&self, settings: &PieceSettings) -> Pieces {
        let mut out = Pieces::default();
        for c in self.components(Connectivity::Four) {
            c.pieces_into(settings, &mut out);
        }
        out
    }
}

impl Component {
    /// This piece's convex pieces, in the source mask's pixel space. A
    /// piece found with [`Connectivity::Eight`] may be several 4-joined
    /// blobs: each is done on its own.
    pub fn pieces(&self, settings: &PieceSettings) -> Pieces {
        let mut out = Pieces::default();
        self.pieces_into(settings, &mut out);
        out
    }

    fn pieces_into(&self, settings: &PieceSettings, out: &mut Pieces) {
        let offset = Vec2::new(self.rect.x as f32, self.rect.y as f32);
        let blobs = self.mask.components(Connectivity::Four);
        if blobs.len() == 1 {
            component_pieces(&self.mask, settings, offset, out);
            return;
        }
        for b in blobs {
            let at = offset + Vec2::new(b.rect.x as f32, b.rect.y as f32);
            component_pieces(&b.mask, settings, at, out);
        }
    }
}

fn to_vec2(c: Corner, offset: Vec2) -> Vec2 {
    Vec2::new(c[0] as f32, c[1] as f32) + offset
}

/// The pieces of one 4-connected mask (one outer loop, any holes).
fn component_pieces(mask: &Mask, s: &PieceSettings, offset: Vec2, out: &mut Pieces) {
    let loops = trace(mask);
    let max = s.max_vertices.max(3);
    let mut done = None;
    for eps in [s.simplify, 0.0] {
        let simple: Vec<Vec<Corner>> = loops
            .iter()
            .map(|l| simplify(l, eps))
            .filter(|l| l.len() >= 3 && area2(l) != 0)
            .collect();
        let (outer, holes): (Vec<_>, Vec<_>) = simple.iter().cloned().partition(|l| area2(l) > 0);
        let [outer] = &outer[..] else {
            // Not one outline: a corner-joined shape simplified oddly.
            if eps > 0.0 {
                continue;
            }
            break;
        };
        let Some(poly) = bridge(outer.clone(), holes) else {
            continue;
        };
        if let Some(mut tris) = triangulate(&poly) {
            delaunay_flips(&mut tris, &poly);
            done = Some((simple, merge_convex(&tris, &poly, max), poly));
            break;
        }
        if eps <= 0.0 {
            break;
        }
    }
    match done {
        Some((simple, polys, poly)) => {
            out.loops.extend(
                simple
                    .iter()
                    .map(|l| l.iter().map(|&c| to_vec2(c, offset)).collect()),
            );
            for p in polys {
                let pts: Vec<Corner> = p.iter().map(|&i| poly[i]).collect();
                push_piece(&pts, s, offset, out);
            }
        }
        None => {
            out.fallbacks += 1;
            out.loops.extend(
                loops
                    .iter()
                    .map(|l| l.iter().map(|&c| to_vec2(c, offset)).collect()),
            );
            for r in mask.rects() {
                let (x0, y0) = (r.x as i32, r.y as i32);
                let (x1, y1) = (x0 + r.w as i32, y0 + r.h as i32);
                push_piece(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], s, offset, out);
            }
        }
    }
}

/// Clean one piece (no repeated or collinear corners) and keep it unless
/// it is a sliver.
fn push_piece(pts: &[Corner], s: &PieceSettings, offset: Vec2, out: &mut Pieces) {
    let mut p: Vec<Corner> = Vec::with_capacity(pts.len());
    for &c in pts {
        if p.last() != Some(&c) {
            p.push(c);
        }
    }
    while p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    let p = super::outline::drop_collinear(&p);
    if p.len() < 3 {
        return;
    }
    let area = area2(&p) as f32 / 2.0;
    let longest = (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            (((b[0] - a[0]) as f32).powi(2) + ((b[1] - a[1]) as f32).powi(2)).sqrt()
        })
        .fold(0.0, f32::max);
    if area < s.min_area || area / longest.max(1e-6) < s.min_thickness {
        out.dropped += 1;
        return;
    }
    out.pieces
        .push(p.iter().map(|&c| to_vec2(c, offset)).collect());
}

/// Whether the segments `a b` and `c d` meet anywhere but at an end they
/// share (exact).
fn segments_cross(a: Corner, b: Corner, c: Corner, d: Corner) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let (d1, d2) = (cross(a, b, c), cross(a, b, d));
    let (d3, d4) = (cross(c, d, a), cross(c, d, b));
    if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
        return true;
    }
    let on = |p: Corner, q: Corner, r: Corner| {
        // r on the segment p q, given that they are collinear.
        r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    (d1 == 0 && on(a, b, c))
        || (d2 == 0 && on(a, b, d))
        || (d3 == 0 && on(c, d, a))
        || (d4 == 0 && on(c, d, b))
}

/// Whether the direction from `p` toward `m` points into the solid side
/// at corner `p` of a loop (`prev` and `next` its neighbours). The solid
/// side is on the left of every loop (positive cross).
fn into_solid(prev: Corner, p: Corner, next: Corner, m: Corner) -> bool {
    let (a, b) = (cross(prev, p, m), cross(p, next, m));
    if cross(prev, p, next) >= 0 {
        a > 0 && b > 0
    } else {
        a > 0 || b > 0
    }
}

/// Join every hole to the outer loop with a bridge (an edge there and
/// back), so the whole piece is one loop. The holes go right to left;
/// each joins from its rightmost corner to the nearest corner it can see
/// on the loop built so far. `None` if a hole sees nothing (a bad
/// simplification).
fn bridge(outer: Vec<Corner>, mut holes: Vec<Vec<Corner>>) -> Option<Vec<Corner>> {
    let rightmost = |h: &[Corner]| {
        (0..h.len())
            .max_by_key(|&i| (h[i][0], -h[i][1]))
            .unwrap_or(0)
    };
    holes.sort_by_key(|h| {
        let r = h[rightmost(h)];
        (std::cmp::Reverse(r[0]), r[1])
    });
    let mut poly = outer;
    for (k, hole) in holes.iter().enumerate() {
        let mi = rightmost(hole);
        let m = hole[mi];
        let hn = hole.len();
        let (mprev, mnext) = (hole[(mi + hn - 1) % hn], hole[(mi + 1) % hn]);
        let n = poly.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| {
            let (dx, dy) = ((poly[i][0] - m[0]) as i64, (poly[i][1] - m[1]) as i64);
            (dx * dx + dy * dy, i)
        });
        let seen = order.into_iter().find(|&i| {
            let p = poly[i];
            if p == m {
                return false;
            }
            if !into_solid(poly[(i + n - 1) % n], p, poly[(i + 1) % n], m)
                || !into_solid(mprev, m, mnext, p)
            {
                return false;
            }
            let blocked_by = |l: &[Corner]| {
                (0..l.len()).any(|j| segments_cross(m, p, l[j], l[(j + 1) % l.len()]))
            };
            !blocked_by(&poly) && !holes[k..].iter().any(|h| blocked_by(h))
        })?;
        let mut joined = Vec::with_capacity(n + hn + 2);
        joined.extend_from_slice(&poly[..=seen]);
        joined.extend((0..=hn).map(|j| hole[(mi + j) % hn]));
        joined.extend_from_slice(&poly[seen..]);
        poly = joined;
    }
    Some(poly)
}

/// Whether `p` is inside or on the triangle `a b c` (wound positive).
fn in_triangle(p: Corner, a: Corner, b: Corner, c: Corner) -> bool {
    cross(a, b, p) >= 0 && cross(b, c, p) >= 0 && cross(c, a, p) >= 0
}

/// Cut a loop wound positive into triangles (ear clipping), as corner
/// indices. Corners repeated by bridges are fine. `None` when no ear can
/// be found (the loop crosses itself).
fn triangulate(poly: &[Corner]) -> Option<Vec<[usize; 3]>> {
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let mut next: Vec<usize> = (0..n).map(|i| (i + 1) % n).collect();
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    // Only a corner that is not convex can lie inside an ear: those are
    // the ones each ear is checked against.
    let mut alive = vec![true; n];
    let mut listed = vec![false; n];
    let mut concave: Vec<usize> = Vec::new();
    let note =
        |v: usize, prev: &[usize], next: &[usize], listed: &mut [bool], list: &mut Vec<usize>| {
            if !listed[v] && cross(poly[prev[v]], poly[v], poly[next[v]]) <= 0 {
                listed[v] = true;
                list.push(v);
            }
        };
    for v in 0..n {
        note(v, &prev, &next, &mut listed, &mut concave);
    }
    let mut left = n;
    let mut tris = Vec::with_capacity(n - 2);
    let mut i = 0;
    let mut tried = 0;
    while left > 3 {
        if tried > left {
            return None;
        }
        let (p, q) = (prev[i], next[i]);
        let (a, b, c) = (poly[p], poly[i], poly[q]);
        let turn = cross(a, b, c);
        let ear = turn > 0
            && !concave.iter().any(|&j| {
                let v = poly[j];
                alive[j]
                    && j != p
                    && j != q
                    && v != a
                    && v != b
                    && v != c
                    && cross(poly[prev[j]], v, poly[next[j]]) <= 0
                    && in_triangle(v, a, b, c)
            });
        if ear || turn == 0 {
            if ear {
                tris.push([p, i, q]);
            }
            // A straight or zero-width corner goes without a triangle.
            next[p] = q;
            prev[q] = p;
            alive[i] = false;
            left -= 1;
            tried = 0;
            note(p, &prev, &next, &mut listed, &mut concave);
            note(q, &prev, &next, &mut listed, &mut concave);
            i = p;
        } else {
            i = q;
            tried += 1;
        }
    }
    let (p, q) = (prev[i], next[i]);
    if cross(poly[p], poly[i], poly[q]) > 0 {
        tris.push([p, i, q]);
    }
    Some(tris)
}

/// Whether `d` is inside the circle through `a b c` (wound positive),
/// exactly.
fn in_circle(a: Corner, b: Corner, c: Corner, d: Corner) -> bool {
    let row = |p: Corner| {
        let (x, y) = ((p[0] - d[0]) as i128, (p[1] - d[1]) as i128);
        (x, y, x * x + y * y)
    };
    let (ax, ay, a2) = row(a);
    let (bx, by, b2) = row(b);
    let (cx, cy, c2) = row(c);
    let det = ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx);
    det > 0
}

/// Flip inner edges until every pair of triangles meets the Delaunay
/// test (Lawson): ear clipping leaves long thin triangles on pixel
/// stairs, and fat ones merge into far fewer convex pieces.
fn delaunay_flips(tris: &mut [[usize; 3]], pts: &[Corner]) {
    let mut owner: EdgeMap = EdgeMap::with_capacity_and_hasher(tris.len() * 3, Default::default());
    for (k, t) in tris.iter().enumerate() {
        for e in 0..3 {
            owner.insert((t[e], t[(e + 1) % 3]), k);
        }
    }
    // Edges to look at; a flip brings the quad's four sides back. Each
    // flip makes the triangulation strictly "more Delaunay", so this
    // ends; the cap is only a guard.
    let mut todo: Vec<(usize, usize)> = owner.keys().copied().filter(|&(u, v)| u < v).collect();
    todo.sort_unstable();
    let cap = tris.len() * tris.len() + 16;
    let mut flips = 0;
    while let Some((u, v)) = todo.pop() {
        if flips >= cap {
            break;
        }
        let (Some(&k), Some(&k2)) = (owner.get(&(u, v)), owner.get(&(v, u))) else {
            continue;
        };
        let (t, t2) = (tris[k], tris[k2]);
        let (Some(a), Some(b)) = (
            t.iter().copied().find(|&x| x != u && x != v),
            t2.iter().copied().find(|&x| x != u && x != v),
        ) else {
            continue;
        };
        let (pu, pv, pa, pb) = (pts[u], pts[v], pts[a], pts[b]);
        // The new edge a–b must cross u–v: the four make a convex quad.
        let (su, sv) = (cross(pa, pb, pu), cross(pa, pb, pv));
        if !((su > 0 && sv < 0) || (su < 0 && sv > 0)) || !in_circle(pu, pv, pa, pb) {
            continue;
        }
        for t in [t, t2] {
            for i in 0..3 {
                owner.remove(&(t[i], t[(i + 1) % 3]));
            }
        }
        tris[k] = [u, b, a];
        tris[k2] = [b, v, a];
        for (kk, t) in [(k, tris[k]), (k2, tris[k2])] {
            for i in 0..3 {
                owner.insert((t[i], t[(i + 1) % 3]), kk);
            }
        }
        for (x, y) in [(u, b), (b, v), (v, a), (a, u)] {
            todo.push((x.min(y), x.max(y)));
        }
        flips += 1;
    }
}

/// Whether the corners `idx` of `pts` make a convex polygon, and how
/// many real corners (not on a straight line) it has.
fn convex_corners(idx: &[usize], pts: &[Corner]) -> Option<usize> {
    let n = idx.len();
    let mut corners = 0;
    for i in 0..n {
        let t = cross(pts[idx[i]], pts[idx[(i + 1) % n]], pts[idx[(i + 2) % n]]);
        if t < 0 {
            return None;
        }
        corners += (t > 0) as usize;
    }
    Some(corners)
}

/// Hertel–Mehlhorn: remove each inner edge between two triangles (or the
/// polygons they became) when the polygon left is still convex with at
/// most `max` corners.
fn merge_convex(tris: &[[usize; 3]], pts: &[Corner], max: usize) -> Vec<Vec<usize>> {
    let mut polys: Vec<Option<Vec<usize>>> = tris.iter().map(|t| Some(t.to_vec())).collect();
    let mut owner: EdgeMap = EdgeMap::with_capacity_and_hasher(tris.len() * 3, Default::default());
    let mut inner = Vec::new();
    for (k, t) in tris.iter().enumerate() {
        for e in 0..3 {
            let (u, v) = (t[e], t[(e + 1) % 3]);
            owner.insert((u, v), k);
            if u < v {
                inner.push((u, v));
            }
        }
    }
    inner.retain(|&(u, v)| owner.contains_key(&(v, u)));
    // Long edges first: merging across them leaves fatter pieces.
    let len2 = |&(u, v): &(usize, usize)| {
        let (dx, dy) = (
            (pts[u][0] - pts[v][0]) as i64,
            (pts[u][1] - pts[v][1]) as i64,
        );
        dx * dx + dy * dy
    };
    inner.sort_by_key(|e| (std::cmp::Reverse(len2(e)), *e));
    for (u, v) in inner {
        let (Some(&a), Some(&b)) = (owner.get(&(u, v)), owner.get(&(v, u))) else {
            continue;
        };
        if a == b {
            continue;
        }
        let (Some(pa), Some(pb)) = (&polys[a], &polys[b]) else {
            continue;
        };
        let (Some(i), Some(j)) = (
            (0..pa.len()).find(|&i| pa[i] == u && pa[(i + 1) % pa.len()] == v),
            (0..pb.len()).find(|&j| pb[j] == v && pb[(j + 1) % pb.len()] == u),
        ) else {
            continue;
        };
        // a from v round to u, then b from after u round to before v.
        let mut m: Vec<usize> = (0..pa.len()).map(|k| pa[(i + 1 + k) % pa.len()]).collect();
        m.extend((2..pb.len()).map(|k| pb[(j + k) % pb.len()]));
        if !convex_corners(&m, pts).is_some_and(|c| c <= max) {
            continue;
        }
        let moved = polys[b].take().unwrap_or_default();
        for k in 0..moved.len() {
            owner.insert((moved[k], moved[(k + 1) % moved.len()]), a);
        }
        owner.remove(&(u, v));
        owner.remove(&(v, u));
        polys[a] = Some(m);
    }
    polys.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(p: &Pieces, s: &PieceSettings) {
        for piece in &p.pieces {
            assert!(
                piece.len() >= 3 && piece.len() <= s.max_vertices,
                "{piece:?}"
            );
            assert!(polygon_area(piece) > 0.0, "wound positive: {piece:?}");
            let n = piece.len();
            for i in 0..n {
                let (a, b, c) = (piece[i], piece[(i + 1) % n], piece[(i + 2) % n]);
                assert!(
                    (b - a).perp_dot(c - b) > 0.0,
                    "convex, no straight corner: {piece:?}"
                );
            }
        }
    }

    fn area(p: &Pieces) -> f32 {
        p.pieces.iter().map(|x| polygon_area(x)).sum()
    }

    #[test]
    fn a_full_box_is_one_piece() {
        let s = PieceSettings::default();
        let p = Mask::full(40, 200).pieces(&s);
        assert_eq!(p.pieces.len(), 1);
        assert_eq!(p.pieces[0].len(), 4);
        assert_eq!(area(&p), 8000.0);
    }

    #[test]
    fn a_hole_is_kept_out_of_the_pieces() {
        let s = PieceSettings::default();
        let mut m = Mask::full(30, 30);
        m.clear_where(PixelRect::new(10, 10, 10, 10), |_, _| true);
        let p = m.pieces(&s);
        check(&p, &s);
        assert_eq!(p.fallbacks, 0);
        assert_eq!(area(&p), 800.0, "900 minus the 100-pixel hole");
        assert_eq!(p.loops.len(), 2);
    }

    #[test]
    fn a_round_hole_and_a_notch() {
        let s = PieceSettings::default();
        let mut m = Mask::full(58, 120);
        m.carve_circle(Vec2::new(29.0, 30.0), 9.0);
        m.carve_wedge(
            Vec2::new(30.0, 80.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(1.0, 0.0),
        );
        let p = m.pieces(&s);
        check(&p, &s);
        assert_eq!(p.fallbacks, 0);
        // Simplified to 0.75 px: the area stays within a few percent.
        let solid = m.area() as f32;
        assert!(
            (area(&p) - solid).abs() < solid * 0.03,
            "{} vs {solid}",
            area(&p)
        );
    }

    #[test]
    fn separate_blobs_each_get_pieces_at_their_place() {
        let s = PieceSettings::default();
        let m = Mask::from_rows(&["##....", "##....", "....##", "....##"]);
        let p = m.pieces(&s);
        assert_eq!(p.pieces.len(), 2);
        let mut xs: Vec<f32> = p
            .pieces
            .iter()
            .map(|q| q.iter().map(|v| v.x).fold(9e9, f32::min))
            .collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs, [0.0, 4.0]);
    }

    #[test]
    fn slivers_are_dropped() {
        let s = PieceSettings::default();
        // One lone pixel is above every default limit.
        let p = Mask::full(1, 1).pieces(&s);
        assert_eq!(p.pieces.len(), 1);
        let strict = PieceSettings { min_area: 2.0, ..s };
        let p = Mask::full(1, 1).pieces(&strict);
        assert_eq!((p.pieces.len(), p.dropped), (0, 1));
    }

    #[test]
    fn many_random_carvings_never_break_the_pieces() {
        let s = PieceSettings::default();
        let mut rng = crate::Rng::new(7);
        let (mut fallbacks, mut missed, mut solid_total) = (0, 0, 0);
        for round in 0..60 {
            let mut m = Mask::full(48, 96);
            for _ in 0..12 {
                let c = Vec2::new(rng.next_f32_range(0.0, 48.0), rng.next_f32_range(0.0, 96.0));
                match rng.next_range(4) {
                    0 => {
                        m.carve_circle(c, rng.next_f32_range(1.0, 9.0));
                    }
                    1 => {
                        let d = Vec2::from_angle(rng.next_f32_range(0.0, std::f32::consts::TAU));
                        m.bite(
                            c - d * 40.0,
                            d,
                            rng.next_f32_range(2.0, 8.0),
                            rng.next_f32_range(2.0, 8.0),
                        );
                    }
                    2 => {
                        let e =
                            c + Vec2::from_angle(rng.next_f32_range(0.0, std::f32::consts::TAU))
                                * 30.0;
                        m.carve_line(c, e, rng.next_f32_range(1.0, 3.0));
                    }
                    _ => {
                        let a = Vec2::from_angle(rng.next_f32_range(0.0, std::f32::consts::TAU));
                        let b = Vec2::from_angle(a.to_angle() + rng.next_f32_range(0.3, 2.0));
                        m.carve_wedge(c, a, b);
                    }
                }
            }
            let p = m.pieces(&s);
            check(&p, &s);
            fallbacks += p.fallbacks;
            let exact = m.pieces(&PieceSettings { simplify: 0.0, ..s });
            assert_eq!(exact.fallbacks, 0, "round {round}");
            missed += assert_covers(&m, &exact);
            solid_total += m.area();
            let solid = m.area() as f32;
            let got = area(&p);
            // Simplification and dropped slivers move the area a little.
            assert!(
                (got - solid).abs() <= solid * 0.06 + 20.0,
                "round {round}: {got} vs {solid} ({} fallbacks)",
                p.fallbacks
            );
        }
        assert_eq!(fallbacks, 0);
        // Measured: 87 of 133 337 pixels (0.07 %), all in slivers.
        assert!(
            missed * 500 <= solid_total,
            "{missed} of {solid_total} missed"
        );
    }

    /// Unsimplified pieces hold no empty pixel's centre and no centre
    /// twice. A solid centre may be missed inside a dropped sliver
    /// (thinner than half a pixel): how many were.
    fn assert_covers(m: &Mask, p: &Pieces) -> u32 {
        let mut missed = 0;
        for y in 0..m.height() as i32 {
            for x in 0..m.width() as i32 {
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let n = p
                    .pieces
                    .iter()
                    .filter(|q| super::super::point_in_polygon(c, q))
                    .count();
                if m.get(x, y) {
                    assert!(n <= 1, "pixel {x},{y} in {n} pieces");
                    missed += (n == 0) as u32;
                } else {
                    assert_eq!(n, 0, "empty pixel {x},{y} covered");
                }
            }
        }
        missed
    }

    #[test]
    fn metres_flip_y_and_keep_the_winding() {
        let s = PieceSettings::default();
        let p = Mask::full(4, 2).pieces(&s);
        let m = p.to_metres(Vec2::new(2.0, 1.0), 0.01, true);
        assert!((m.area() - 0.0008).abs() < 1e-7);
        let piece = &m.pieces[0];
        assert!(polygon_area(piece) > 0.0);
        let min = piece.iter().copied().reduce(Vec2::min).unwrap();
        assert!((min - Vec2::new(-0.02, -0.01)).length() < 1e-6);
    }

    #[test]
    fn triangulate_and_merge_an_l_shape() {
        let l: Vec<Corner> = vec![[0, 0], [2, 0], [2, 1], [1, 1], [1, 2], [0, 2]];
        assert!(area2(&l) > 0);
        let t = triangulate(&l).unwrap();
        assert_eq!(t.len(), 4);
        let m = merge_convex(&t, &l, 8);
        assert_eq!(m.len(), 2, "an L is two convex pieces");
    }
}
