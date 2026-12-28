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

/// The whole number a `size`-pixel picture is grown by, sharp, before it
/// is brought down to `shown` pixels: `None` when it can be drawn at that
/// size directly (a whole number already, or smaller than the picture).
pub fn grow_by(size: u32, shown: f32) -> Option<u32> {
    let scale = shown / size as f32;
    if scale <= 1.0 || (scale - scale.round()).abs() * (size as f32) < 0.5 {
        return None;
    }
    let most = (4096 / size.max(1)).max(1);
    Some((scale.ceil() as u32).min(most))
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

    #[test]
    fn a_picture_is_grown_to_the_next_whole_number() {
        assert_eq!(grow_by(270, 540.0), None, "twice: sharp as it is");
        assert_eq!(grow_by(270, 700.0), Some(3));
        assert_eq!(grow_by(270, 200.0), None);
        assert_eq!(grow_by(1920, 5000.0), Some(2), "never over 4096 pixels");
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
