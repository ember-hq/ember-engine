//! Where things land on the pixels: the rules every backend follows, so
//! a clip and a line of text sit on the same pixels whatever draws them.

use ember_core::math::Rect;
use glam::Vec2;

/// A DPI scale as `pixel_density` reports it: a missing (zero, NaN)
/// one reads as 1.
pub fn density(dpi: f32) -> f32 {
    if dpi > 0.0 { dpi } else { 1.0 }
}

/// A text origin in screen units, moved to the nearest whole pixel of a
/// surface with `scale` pixels per unit. A smooth font's glyphs are drawn
/// with linear filtering, so an origin on a half pixel (a centred
/// line an odd number of pixels wide) smears every stroke over two
/// pixels at half strength. A bad scale leaves the origin as it is.
pub fn snap_text(p: Vec2, scale: f32) -> Vec2 {
    if !(scale.is_finite() && scale > 0.0) {
        return p;
    }
    (p * scale).round() / scale
}

/// A logical clip rect as the scissor box `(x, y, w, h)` in physical
/// pixels, grown outward to whole pixels.
pub fn scissor_box(r: Rect, dpi: f32) -> (i32, i32, i32, i32) {
    let x0 = (r.x * dpi).floor();
    let y0 = (r.y * dpi).floor();
    let x1 = ((r.x + r.w) * dpi).ceil();
    let y1 = ((r.y + r.h) * dpi).ceil();
    (x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
}

#[cfg(test)]
mod scissor_tests {
    use super::*;

    #[test]
    fn at_dpi_one_the_box_is_the_rect_grown_to_whole_pixels() {
        assert_eq!(
            scissor_box(Rect::new(10.5, 20.0, 100.2, 50.0), 1.0),
            (10, 20, 101, 50)
        );
    }

    #[test]
    fn the_pixel_density_is_the_dpi_scale_or_one() {
        assert_eq!(density(2.0), 2.0);
        assert_eq!(density(1.0), 1.0);
        assert_eq!(density(0.0), 1.0);
        assert_eq!(density(f32::NAN), 1.0);
    }

    #[test]
    fn a_high_dpi_window_scales_the_box() {
        assert_eq!(
            scissor_box(Rect::new(10.0, 20.0, 100.0, 50.0), 2.0),
            (20, 40, 200, 100)
        );
    }
}

#[cfg(test)]
mod text_snap_tests {
    use super::*;

    #[test]
    fn a_half_pixel_origin_moves_to_a_whole_pixel() {
        let p = snap_text(Vec2::new(131.5, 40.25), 1.0);
        assert_eq!(p, Vec2::new(132.0, 40.0));
    }

    #[test]
    fn a_whole_pixel_origin_stays() {
        assert_eq!(snap_text(Vec2::new(12.0, 7.0), 1.0), Vec2::new(12.0, 7.0));
    }

    #[test]
    fn on_a_high_dpi_window_it_snaps_to_physical_pixels() {
        // Half a logical pixel is a whole physical one at 2x.
        assert_eq!(snap_text(Vec2::new(10.5, 3.3), 2.0), Vec2::new(10.5, 3.5));
    }

    #[test]
    fn a_bad_scale_leaves_the_origin_alone() {
        let p = Vec2::new(1.5, 2.5);
        assert_eq!(snap_text(p, 0.0), p);
        assert_eq!(snap_text(p, f32::NAN), p);
    }
}
