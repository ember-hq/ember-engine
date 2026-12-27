//! Circles as one batch (v0.3 U5): what a backend draws for
//! [`RenderingServer::draw_circles`], and a sprite's corners. Written
//! for macroquad's batcher, whose limits the chunks keep to; any backend
//! can take the same triangles.
//!
//! macroquad's `draw_circle` is always a 20-sided fan (21 vertices, 60
//! indices), built and handed to its batcher one call at a time, and a
//! draw call holds at most 5,000 indices: about 83 circles. A particle
//! of a few pixels needs far fewer sides. Here every circle gets the
//! fewest sides that keep its edge within a quarter pixel of the true
//! circle (6 to 20, so a large one looks as before), and the whole batch
//! is written into one vertex and index buffer, cut into chunks the
//! batcher takes whole.
//!
//! [`RenderingServer::draw_circles`]: crate::RenderingServer::draw_circles

use std::f32::consts::PI;

/// Fewest and most sides a circle gets (macroquad draws 20).
pub const MIN_SIDES: u16 = 6;
pub const MAX_SIDES: u16 = 20;

/// The most vertices and indices in one chunk: under macroquad's
/// default draw call capacity (10,000 and 5,000), which `geometry`
/// clamps to.
pub const CHUNK_VERTICES: usize = 9_600;
pub const CHUNK_INDICES: usize = 4_800;

/// How far, in pixels, a side may cut inside the circle.
const TOLERANCE: f32 = 0.25;

/// Sides for a circle of `radius` screen pixels: the edge of a regular
/// polygon cuts in by `r (1 - cos(π / n))`; the smallest `n` keeping that
/// under a quarter pixel, between [`MIN_SIDES`] and [`MAX_SIDES`].
pub fn sides(radius: f32) -> u16 {
    if radius.is_nan() || radius <= TOLERANCE * 2.0 {
        return MIN_SIDES;
    }
    let n = (PI / (1.0 - TOLERANCE / radius).acos()).ceil();
    (n as u16).clamp(MIN_SIDES, MAX_SIDES)
}

/// One circle on screen: centre, radius (pixels), colour (RGBA bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenCircle {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub color: [u8; 4],
}

/// One vertex as macroquad lays it out (position, uv, colour).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub u: f32,
    pub v: f32,
    pub color: [u8; 4],
}

/// Fans for `circles`, cut into chunks: `emit(vertices, indices)` once
/// per chunk, indices from 0 in each. A circle with no area is skipped.
/// `pixels` is how many screen pixels one unit of radius covers (1 when
/// the circles are already on screen; the model matrix's scale when it
/// maps them there): the sides follow the size on screen. The buffers
/// are reused between chunks (and calls, through `scratch`).
pub fn tessellate(
    circles: impl IntoIterator<Item = ScreenCircle>,
    pixels: f32,
    scratch: &mut (Vec<Point>, Vec<u16>),
    mut emit: impl FnMut(&[Point], &[u16]),
) {
    let (vertices, indices) = scratch;
    vertices.clear();
    indices.clear();
    for c in circles {
        if c.radius.is_nan() || c.radius <= 0.0 {
            continue;
        }
        let n = sides(c.radius * pixels) as usize;
        if vertices.len() + n + 1 > CHUNK_VERTICES || indices.len() + 3 * n > CHUNK_INDICES {
            emit(vertices, indices);
            vertices.clear();
            indices.clear();
        }
        let base = vertices.len() as u16;
        vertices.push(Point {
            x: c.x,
            y: c.y,
            u: 0.0,
            v: 0.0,
            color: c.color,
        });
        for i in 0..n {
            let a = i as f32 / n as f32 * 2.0 * PI;
            let (s, co) = a.sin_cos();
            vertices.push(Point {
                x: c.x + c.radius * co,
                y: c.y + c.radius * s,
                u: co,
                v: s,
                color: c.color,
            });
            let next = (i + 1) % n;
            indices.extend_from_slice(&[base, base + 1 + i as u16, base + 1 + next as u16]);
        }
    }
    if !indices.is_empty() {
        emit(vertices, indices);
    }
}

/// A sprite's four corners as macroquad's `draw_texture_ex` makes them
/// (no turn, no flip, no atlas), the same arithmetic in the same order,
/// so a sprite placed here lands on the pixels it did there: corner
/// positions (top left, top right, bottom right, bottom left) and their
/// texture coordinates. `texture` is the picture's size in pixels.
pub fn sprite_corners(
    texture: (f32, f32),
    dst: (f32, f32, f32, f32),
    src: Option<(f32, f32, f32, f32)>,
) -> [(f32, f32, f32, f32); 4] {
    let (x, y, w, h) = dst;
    // macroquad turns each corner about the middle, even by nothing.
    corners_about(texture, dst, src, (x + w / 2.0, y + h / 2.0))
}

/// [`sprite_corners`] for a glyph: macroquad's text turned each glyph
/// about its top-left corner, and the engine's text does as it did
/// (ADR-137).
pub fn glyph_corners(
    page: (f32, f32),
    dst: (f32, f32, f32, f32),
    src: (f32, f32, f32, f32),
) -> [(f32, f32, f32, f32); 4] {
    corners_about(page, dst, Some(src), (dst.0, dst.1))
}

fn corners_about(
    texture: (f32, f32),
    dst: (f32, f32, f32, f32),
    src: Option<(f32, f32, f32, f32)>,
    (px, py): (f32, f32),
) -> [(f32, f32, f32, f32); 4] {
    let (width, height) = texture;
    let (sx, sy, sw, sh) = src.unwrap_or((0.0, 0.0, width, height));
    let (x, y, w, h) = dst;
    let corner = |cx: f32, cy: f32| {
        let (dx, dy) = (cx - px, cy - py);
        (dx * 1.0 - dy * 0.0 + px, dx * 0.0 + dy * 1.0 + py)
    };
    let p = [
        corner(x, y),
        corner(x + w, y),
        corner(x + w, y + h),
        corner(x, y + h),
    ];
    let (u0, v0, u1, v1) = (
        sx / width,
        sy / height,
        (sx + sw) / width,
        (sy + sh) / height,
    );
    [
        (p[0].0, p[0].1, u0, v0),
        (p[1].0, p[1].1, u1, v0),
        (p[2].0, p[2].1, u1, v1),
        (p[3].0, p[3].1, u0, v1),
    ]
}

/// The two triangles of a quad made by [`sprite_corners`].
pub const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_follow_the_destination_and_the_source() {
        let c = sprite_corners(
            (64.0, 32.0),
            (10.0, 20.0, 16.0, 8.0),
            Some((16.0, 0.0, 16.0, 16.0)),
        );
        assert_eq!(c[0], (10.0, 20.0, 0.25, 0.0));
        assert_eq!(c[1], (26.0, 20.0, 0.5, 0.0));
        assert_eq!(c[2], (26.0, 28.0, 0.5, 0.5));
        assert_eq!(c[3], (10.0, 28.0, 0.25, 0.5));
        // No source: the whole picture.
        let whole = sprite_corners((64.0, 32.0), (0.0, 0.0, 64.0, 32.0), None);
        assert_eq!((whole[2].2, whole[2].3), (1.0, 1.0));
        // A flipped source turns the coordinates round.
        let flipped = sprite_corners(
            (64.0, 32.0),
            (0.0, 0.0, 8.0, 8.0),
            Some((16.0, 0.0, -16.0, 16.0)),
        );
        assert_eq!((flipped[0].2, flipped[1].2), (0.25, 0.0));
    }

    fn circle(radius: f32) -> ScreenCircle {
        ScreenCircle {
            x: 10.0,
            y: 20.0,
            radius,
            color: [255, 128, 0, 255],
        }
    }

    #[test]
    fn small_circles_get_few_sides_and_large_ones_twenty() {
        assert_eq!(sides(0.0), MIN_SIDES);
        assert_eq!(sides(1.0), MIN_SIDES);
        assert_eq!(sides(4.0), 9);
        assert_eq!(sides(8.0), 13);
        assert_eq!(sides(40.0), MAX_SIDES);
        assert_eq!(sides(f32::NAN), MIN_SIDES);
        // Each count keeps the edge within the tolerance.
        for r in [1.0f32, 2.0, 3.0, 5.0, 8.0, 12.0, 15.0] {
            let n = sides(r) as f32;
            assert!(n == MAX_SIDES as f32 || r * (1.0 - (PI / n).cos()) <= TOLERANCE + 1e-4);
        }
    }

    #[test]
    fn a_fan_is_a_centre_and_a_closed_ring() {
        let mut scratch = Default::default();
        let mut chunks = Vec::new();
        tessellate([circle(4.0)], 1.0, &mut scratch, |v, i| {
            chunks.push((v.to_vec(), i.to_vec()))
        });
        assert_eq!(chunks.len(), 1);
        let (v, i) = &chunks[0];
        assert_eq!(v.len(), 1 + 9);
        assert_eq!(i.len(), 3 * 9);
        assert_eq!((v[0].x, v[0].y), (10.0, 20.0));
        assert_eq!(&i[..3], &[0, 1, 2]);
        assert_eq!(
            &i[i.len() - 3..],
            &[0, 9, 1],
            "the last side closes the ring"
        );
        for p in &v[1..] {
            let d = ((p.x - 10.0).powi(2) + (p.y - 20.0).powi(2)).sqrt();
            assert!((d - 4.0).abs() < 1e-4);
            assert_eq!(p.color, [255, 128, 0, 255]);
        }
    }

    #[test]
    fn many_circles_fill_whole_chunks_and_skip_empty_ones() {
        let mut scratch = Default::default();
        let mut chunks = Vec::new();
        let circles = (0..2_000).map(|k| circle(if k % 10 == 0 { 0.0 } else { 1.0 }));
        tessellate(circles, 1.0, &mut scratch, |v, i| {
            chunks.push((v.len(), i.len()))
        });
        // 1,800 circles of 6 sides: 7 vertices and 18 indices each, so
        // 266 a chunk (4,788 indices).
        let total: usize = chunks.iter().map(|c| c.1).sum();
        assert_eq!(total, 1_800 * 18);
        assert_eq!(chunks.len(), 7);
        for (v, i) in &chunks {
            assert!(*v <= CHUNK_VERTICES && *i <= CHUNK_INDICES);
        }
        assert_eq!(chunks[0], (266 * 7, 266 * 18));
    }

    #[test]
    fn sides_follow_the_size_on_screen() {
        // A radius of 2 units drawn 4 pixels per unit is 8 pixels wide.
        let mut scratch = Default::default();
        let mut n = 0;
        tessellate([circle(2.0)], 4.0, &mut scratch, |_, i| n = i.len() / 3);
        assert_eq!(n, sides(8.0) as usize);
    }

    #[test]
    fn nothing_to_draw_emits_nothing() {
        let mut scratch = Default::default();
        let mut called = false;
        tessellate([circle(0.0), circle(-1.0)], 1.0, &mut scratch, |_, _| {
            called = true
        });
        assert!(!called);
    }
}
