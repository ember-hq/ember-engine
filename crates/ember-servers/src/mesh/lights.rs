//! Lights and their shadows as triangles (ADR-141): what a backend draws
//! into its light map for
//! [`RenderingServer::draw_lights`](crate::RenderingServer::draw_lights).
//! The fall-off picture, a light's fan, the shadows' pieces and soft
//! edges, and how a turned sprite turns its normals are worked out here,
//! with no GPU named: every backend lights a scene from the same
//! triangles.
//!
//! How they are laid into the map is the backend's (ADR-101, ADR-105):
//! the map is cleared to the ambient colour with alpha 1; for a light
//! that casts shadows the pieces write alpha 0 and the soft edges
//! multiply it, the light is added by that alpha, and the alpha is put
//! back to 1 for the next light.

use glam::Vec2;

use crate::{Light, Outlines};

/// The side of the fall-off picture, in pixels.
pub const GLOW: usize = 128;

/// The most times a light is drawn: a colour holds up to 1, so a light
/// of more `energy` is added again, up to this much.
pub const MAX_ENERGY: f32 = 8.0;

/// A round light's fall-off as RGBA bytes, [`GLOW`] pixels a side:
/// white, brightest in the middle, black at the circle's edge and past
/// it. Drawn with linear filtering.
pub fn glow_pixels() -> Vec<u8> {
    let half = GLOW as f32 / 2.0;
    let mut out = Vec::with_capacity(GLOW * GLOW * 4);
    for y in 0..GLOW {
        for x in 0..GLOW {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let d2 = ((dx * dx + dy * dy) / (half * half)).min(1.0);
            let v = ((1.0 - d2) * (1.0 - d2) * 255.0) as u8;
            out.extend([v, v, v, 255]);
        }
    }
    out
}

/// How many pixels of light map one unit of the surface gets. Light is
/// soft, so a window's map has half its pixels each way (`scale` is the
/// window's pixels per unit); a sharp picture's has one per canvas
/// pixel; with `relief` in the scene the map has every pixel of the
/// surface, as the relief picture does (ADR-111).
pub fn map_pixels(sharp: bool, scale: f32, relief: bool) -> f32 {
    match (sharp, relief) {
        (true, _) => 1.0,
        (false, true) => scale,
        (false, false) => 0.5 * scale,
    }
}

/// A map's side for a surface `units` long at `per` pixels a unit.
pub fn map_side(units: f32, per: f32) -> u32 {
    ((units * per).ceil() as u32).max(1)
}

/// The strengths a light of `energy` is drawn with, one draw each: 1 as
/// long as a whole one is left, then the rest. A light of 2.5 is drawn
/// at 1, 1 and 0.5.
pub fn passes(energy: f32) -> impl Iterator<Item = f32> {
    let mut left = energy.min(MAX_ENERGY);
    std::iter::from_fn(move || {
        (left > 0.0).then(|| {
            let e = left.min(1.0);
            left -= 1.0;
            e
        })
    })
}

/// One light as triangles of the fall-off picture: each point is where
/// it is (pixels), where it reads the picture, and how strong the light
/// is there (0..1); the indices make a fan around the first. `center`
/// and `radius` are the light's on the surface.
pub fn light_mesh(light: &Light, center: Vec2, radius: f32) -> (Vec<(Vec2, Vec2, f32)>, Vec<u16>) {
    let fan = light.fan();
    let mut points = vec![(center, Vec2::new(0.5, 0.5), 1.0)];
    for (angle, strength) in &fan {
        let d = Vec2::from_angle(*angle);
        // The glow reaches the corners of its picture's circle: the fan
        // is cut a little outside, where it is black already.
        points.push((center + d * radius * 1.02, d * 0.51 + 0.5, *strength));
    }
    let indices = (1..fan.len() as u16).flat_map(|i| [0, i, i + 1]).collect();
    (points, indices)
}

/// Shadow pieces as triangles in pixels, `place` mapping the world to
/// them: one fan per piece, each small enough for one draw call.
pub fn shadow_pieces(
    pieces: &Outlines,
    place: impl Fn(Vec2) -> Vec2,
) -> Vec<(Vec<Vec2>, Vec<u16>)> {
    pieces
        .iter()
        .map(|piece| {
            let points = piece.iter().map(|p| place(*p)).collect();
            let indices = (1..(piece.len() as u16).saturating_sub(1))
                .flat_map(|i| [0, i, i + 1])
                .collect();
            (points, indices)
        })
        .collect()
}

/// Soft shadow edges as triangles in pixels (ADR-105), `place` mapping
/// the world to them: three points a wedge, `[corner, hard side, soft
/// side]`, each with the uv the penumbra shader reads: (0, 0) at the
/// corner that casts, (0, 1) on the hard edge and (1, 1) out in the
/// light, so `u / v` goes from none of the light to all of it across the
/// wedge, the same at any distance.
pub fn penumbra_points(wedges: &[[Vec2; 3]], place: impl Fn(Vec2) -> Vec2) -> Vec<(Vec2, Vec2)> {
    const UV: [Vec2; 3] = [
        Vec2::new(0.0, 0.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(1.0, 1.0),
    ];
    wedges
        .iter()
        .flat_map(|w| w.iter().zip(UV))
        .map(|(p, uv)| (place(*p), uv))
        .collect()
}

/// How a sprite's turn and flips change its normals, for the shader
/// that writes them into the relief picture (ADR-111): the columns of
/// the transform's linear part, made unit length (a flip stays). A
/// transform with no size leaves the normals as they are.
pub fn normal_basis(x_axis: Vec2, y_axis: Vec2) -> [f32; 4] {
    let (x, y) = (x_axis.normalize_or_zero(), y_axis.normalize_or_zero());
    if x == Vec2::ZERO || y == Vec2::ZERO {
        return [1.0, 0.0, 0.0, 1.0];
    }
    [x.x, x.y, y.x, y.y]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::Color;
    use std::f32::consts::TAU;

    fn light(spread: f32) -> Light {
        Light {
            center: Vec2::ZERO,
            radius: 50.0,
            color: Color::WHITE,
            energy: 1.0,
            direction: 0.0,
            spread,
            softness: 0.0,
            shadows: false,
            blur: 0.0,
            height: crate::LIGHT_HEIGHT,
        }
    }

    #[test]
    fn a_plain_sprite_keeps_its_normals_and_a_turned_one_gets_them_turned() {
        assert_eq!(
            normal_basis(Vec2::new(2.0, 0.0), Vec2::new(0.0, 3.0)),
            [1.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(
            normal_basis(Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0)),
            [-1.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(normal_basis(Vec2::ZERO, Vec2::ZERO), [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn the_glow_is_bright_in_the_middle_and_black_at_its_edge() {
        let p = glow_pixels();
        assert_eq!(p.len(), GLOW * GLOW * 4);
        let at = |x: usize, y: usize| p[(y * GLOW + x) * 4];
        assert!(at(GLOW / 2, GLOW / 2) > 250);
        assert_eq!(at(0, GLOW / 2), 0);
        assert_eq!(at(0, 0), 0);
    }

    #[test]
    fn a_strong_light_is_drawn_again_for_what_is_left() {
        assert_eq!(passes(1.0).collect::<Vec<_>>(), [1.0]);
        assert_eq!(passes(2.5).collect::<Vec<_>>(), [1.0, 1.0, 0.5]);
        assert_eq!(passes(0.25).collect::<Vec<_>>(), [0.25]);
        assert_eq!(passes(0.0).count(), 0);
        assert_eq!(passes(-1.0).count(), 0);
        assert_eq!(passes(100.0).count(), MAX_ENERGY as usize);
    }

    #[test]
    fn the_map_has_half_a_windows_pixels_and_all_of_a_sharp_pictures() {
        assert_eq!(map_pixels(false, 2.0, false), 1.0);
        assert_eq!(map_pixels(false, 2.0, true), 2.0);
        assert_eq!(map_pixels(true, 1.0, false), 1.0);
        assert_eq!(map_pixels(true, 1.0, true), 1.0);
        assert_eq!(map_side(320.0, 0.5), 160);
        assert_eq!(map_side(321.0, 0.5), 161);
        assert_eq!(map_side(0.0, 1.0), 1);
    }

    #[test]
    fn a_round_light_is_a_closed_fan_around_its_centre() {
        let (points, indices) = light_mesh(&light(TAU), Vec2::new(100.0, 60.0), 40.0);
        // The centre, then 32 sides whose last point is the first again.
        assert_eq!(points.len(), 34);
        assert_eq!(indices.len(), 32 * 3);
        assert_eq!(
            points[0],
            (Vec2::new(100.0, 60.0), Vec2::new(0.5, 0.5), 1.0)
        );
        assert!(points[1].0.abs_diff_eq(Vec2::new(140.8, 60.0), 1e-3));
        assert!(points[1].1.abs_diff_eq(Vec2::new(1.01, 0.5), 1e-5));
        assert!(points[33].0.abs_diff_eq(points[1].0, 1e-3));
        assert!(indices.chunks(3).all(|t| t[0] == 0 && t[2] == t[1] + 1));
        assert_eq!(indices.iter().max(), Some(&33));
    }

    #[test]
    fn a_light_that_shows_nothing_has_no_triangles() {
        let (points, indices) = light_mesh(&light(0.0), Vec2::ZERO, 40.0);
        assert_eq!(points.len(), 1);
        assert!(indices.is_empty());
    }

    #[test]
    fn a_shadow_piece_is_a_fan_and_a_soft_edge_three_points() {
        let mut pieces = Outlines::new();
        pieces.push([
            Vec2::new(0.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 4.0),
            Vec2::new(0.0, 4.0),
        ]);
        let placed = shadow_pieces(&pieces, |p| p * 2.0);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].0[2], Vec2::new(8.0, 8.0));
        assert_eq!(placed[0].1, [0, 1, 2, 0, 2, 3]);

        let wedge = [
            Vec2::new(1.0, 1.0),
            Vec2::new(2.0, 1.0),
            Vec2::new(2.0, 2.0),
        ];
        let soft = penumbra_points(&[wedge], |p| p + Vec2::new(10.0, 0.0));
        assert_eq!(
            soft,
            [
                (Vec2::new(11.0, 1.0), Vec2::new(0.0, 0.0)),
                (Vec2::new(12.0, 1.0), Vec2::new(0.0, 1.0)),
                (Vec2::new(12.0, 2.0), Vec2::new(1.0, 1.0)),
            ]
        );
    }
}
