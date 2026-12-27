//! Outlines: the boundary loops of a mask, on pixel corners, and their
//! simplification.
//!
//! Every point is a pixel **corner**, in whole numbers, so the tests the
//! decomposition makes on them are exact (64-bit integers, no rounding).

use super::Mask;

/// A pixel corner: `(x, y)`, y down.
pub type Corner = [i32; 2];

/// Twice the signed area of `a, b, c` (positive: a left turn in the
/// mask's y-down space as the outlines run, see [`trace`]).
#[inline]
pub(crate) fn cross(o: Corner, a: Corner, b: Corner) -> i64 {
    (a[0] - o[0]) as i64 * (b[1] - o[1]) as i64 - (a[1] - o[1]) as i64 * (b[0] - o[0]) as i64
}

/// Twice the signed area of a loop: positive for an outer loop, negative
/// for a hole.
pub fn area2(poly: &[Corner]) -> i64 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a[0] as i64 * b[1] as i64 - b[0] as i64 * a[1] as i64
        })
        .sum()
}

/// R, D, L, U as corner steps.
const STEP: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// The boundary loops of the solid pixels, as the corners where the
/// boundary turns. The solid side is always on the same hand, so an
/// outer loop has a positive [`area2`] and a hole a negative one.
///
/// Where two solid pixels touch only at a corner, the loop turns to
/// stay with the pixel it came along: pieces joined by a corner get
/// their own loops, as with [`super::Connectivity::Four`]. Loops come
/// in a fixed order (by their first corner, row by row), so the same
/// mask always gives the same loops.
pub fn trace(mask: &Mask) -> Vec<Vec<Corner>> {
    let (w, h) = (mask.width() as i32, mask.height() as i32);
    let cw = (w + 1) as usize;
    // Outgoing boundary edges at each corner: bit d for direction d.
    let mut out = vec![0u8; cw * (h + 1) as usize];
    let at = |x: i32, y: i32| y as usize * cw + x as usize;
    let px = mask.as_bytes();
    let wu = w as usize;
    let solid = |x: i32, y: i32| px[y as usize * wu + x as usize] != 0;
    for y in 0..h {
        let row = &px[y as usize * wu..(y as usize + 1) * wu];
        for x in 0..w {
            if row[x as usize] == 0 {
                continue;
            }
            if y == 0 || !solid(x, y - 1) {
                out[at(x, y)] |= 1 << 0;
            }
            if x + 1 == w || row[x as usize + 1] == 0 {
                out[at(x + 1, y)] |= 1 << 1;
            }
            if y + 1 == h || !solid(x, y + 1) {
                out[at(x + 1, y + 1)] |= 1 << 2;
            }
            if x == 0 || row[x as usize - 1] == 0 {
                out[at(x, y + 1)] |= 1 << 3;
            }
        }
    }
    // Turn toward the solid side first (it stays with the pixel), then
    // straight on, then away.
    let pick = |bits: u8, d: usize| {
        [(d + 1) % 4, d, (d + 3) % 4]
            .into_iter()
            .find(|&n| bits & (1 << n) != 0)
    };
    let mut loops = Vec::new();
    for start in 0..out.len() {
        while out[start] != 0 {
            let sx = (start % cw) as i32;
            let sy = (start / cw) as i32;
            let d0 = out[start].trailing_zeros() as usize;
            out[start] &= !(1 << d0);
            let mut pts = vec![[sx, sy]];
            let (mut x, mut y, mut d) = (sx, sy, d0);
            loop {
                x += STEP[d].0;
                y += STEP[d].1;
                let k = at(x, y);
                if k == start && pick(out[k] | (1 << d0), d) == Some(d0) {
                    if d == d0 {
                        // The start was on a straight run: not a corner.
                        pts.remove(0);
                    }
                    break;
                }
                let Some(n) = pick(out[k], d) else {
                    // Cannot happen on a mask's own edges; stop safely.
                    break;
                };
                out[k] &= !(1 << n);
                if n != d {
                    pts.push([x, y]);
                }
                d = n;
            }
            loops.push(pts);
        }
    }
    loops
}

/// Drop the points of a closed loop that lie on the line through their
/// neighbours (and the tips of zero-width spikes).
pub fn drop_collinear(poly: &[Corner]) -> Vec<Corner> {
    let mut pts: Vec<Corner> = poly.to_vec();
    loop {
        let n = pts.len();
        if n < 3 {
            return pts;
        }
        let keep: Vec<Corner> = (0..n)
            .filter(|&i| {
                let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                cross(a, b, c) != 0 && a != b
            })
            .map(|i| pts[i])
            .collect();
        if keep.len() == n {
            return pts;
        }
        pts = keep;
    }
}

fn rdp(pts: &[Corner], eps: f64, out: &mut Vec<Corner>) {
    // pts[0] is already in `out`; this adds pts[1..].
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (dx, dy) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
    let len = (dx * dx + dy * dy).sqrt();
    let (mut best, mut at) = (0.0, 0);
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let (px, py) = ((p[0] - a[0]) as f64, (p[1] - a[1]) as f64);
        let d = if len > 0.0 {
            (px * dy - py * dx).abs() / len
        } else {
            (px * px + py * py).sqrt()
        };
        if d > best {
            best = d;
            at = i;
        }
    }
    if best > eps {
        rdp(&pts[..=at], eps, out);
        rdp(&pts[at..], eps, out);
    } else {
        out.push(b);
    }
}

/// Simplify a closed loop (Ramer–Douglas–Peucker): drop the corners
/// closer than `eps` pixels to the line their neighbours make. The
/// points left are a subset of the loop's, so still whole pixel
/// corners. `eps` 0 only drops points on straight runs.
pub fn simplify(poly: &[Corner], eps: f32) -> Vec<Corner> {
    let poly = drop_collinear(poly);
    if poly.len() <= 4 || eps <= 0.0 {
        return poly;
    }
    let d2 = |k: usize| {
        let (dx, dy) = (
            (poly[k][0] - poly[0][0]) as i64,
            (poly[k][1] - poly[0][1]) as i64,
        );
        dx * dx + dy * dy
    };
    // Split the loop at the point farthest from the first one.
    let far = (1..poly.len())
        .max_by_key(|&k| (d2(k), usize::MAX - k))
        .unwrap_or(1);
    let mut b: Vec<Corner> = poly[far..].to_vec();
    b.push(poly[0]);
    let mut out = vec![poly[0]];
    rdp(&poly[..=far], eps as f64, &mut out);
    let mut tail = Vec::new();
    rdp(&b, eps as f64, &mut tail);
    out.extend(tail);
    out.pop(); // the closing point is poly[0] again
    drop_collinear(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_rectangle_is_one_loop_of_four_corners() {
        let loops = trace(&Mask::full(5, 3));
        assert_eq!(loops, vec![vec![[0, 0], [5, 0], [5, 3], [0, 3]]]);
        assert_eq!(area2(&loops[0]), 30);
    }

    #[test]
    fn a_hole_runs_the_other_way() {
        let m = Mask::from_rows(&["####", "#..#", "####"]);
        let loops = trace(&m);
        assert_eq!(loops.len(), 2);
        let mut areas: Vec<i64> = loops.iter().map(|l| area2(l)).collect();
        areas.sort();
        assert_eq!(areas, [-4, 24]);
    }

    #[test]
    fn pixels_joined_by_a_corner_get_their_own_loops() {
        let m = Mask::from_rows(&["#.", ".#"]);
        let loops = trace(&m);
        assert_eq!(loops.len(), 2);
        assert!(loops.iter().all(|l| l.len() == 4 && area2(l) == 2));
    }

    #[test]
    fn a_ring_touching_itself_at_a_corner_closes() {
        // The hole touches the outside at one corner (top right).
        let m = Mask::from_rows(&["###.", "#.#.", "###."]);
        let loops = trace(&m);
        let total: i64 = loops.iter().map(|l| area2(l)).sum();
        assert_eq!(total, 2 * 8, "8 solid pixels");
    }

    #[test]
    fn simplify_turns_a_staircase_into_a_slope() {
        // A right triangle drawn in pixels: its stairs go.
        let rows: Vec<String> = (0..10)
            .map(|y| "#".repeat(y + 1) + &".".repeat(9 - y))
            .collect();
        let rows: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        let loops = trace(&Mask::from_rows(&rows));
        assert_eq!(loops.len(), 1);
        assert!(loops[0].len() > 15);
        let s = simplify(&loops[0], 0.75);
        assert_eq!(s.len(), 3, "{s:?}");
        assert_eq!(simplify(&loops[0], 0.0).len(), loops[0].len());
    }

    #[test]
    fn tracing_is_deterministic() {
        let m = Mask::from_rows(&["#.##", "####", ".#.#", "##.#"]);
        assert_eq!(trace(&m), trace(&m.clone()));
    }
}
