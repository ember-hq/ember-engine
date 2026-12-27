//! The safe area (v0.5 H2, ADR-122): the part of the screen no notch,
//! rounded corner or home bar covers, and the pretend phone drawn over a
//! game to try it without one.
//!
//! The runner gives the window's insets in window pixels
//! (`MainLoop::set_safe_insets`); the loop turns them into a rectangle in
//! screen units (the viewport's, those a `UiRoot` lays out in) with
//! [`safe_rect`], and sets it on the tree (`NodeTree::set_safe_area`).

pub use ember_assets::project::{Orientation, SafeAreaPreview};
use ember_core::Color;
use ember_core::math::{Insets, Rect};
use ember_servers::{Camera2d, RenderingServer};
use glam::Vec2;

/// The safe part of `viewport`: the window (`window`, its pixels) less
/// `insets`, brought into the viewport's units through `screen` (the
/// camera that draws the viewport on the window: the letterbox with a
/// virtual resolution, else the identity), and kept inside the viewport.
/// A canvas inside bars may already be clear of the notch: then it is
/// the whole viewport.
pub fn safe_rect(viewport: Rect, window: Vec2, insets: Insets, screen: Camera2d) -> Rect {
    if insets.is_zero() {
        return viewport;
    }
    let safe = insets.shrink(Rect::new(0.0, 0.0, window.x, window.y));
    let a = screen.screen_to_world(safe.min());
    let b = screen.screen_to_world(safe.max());
    let mapped = Rect::new(a.x, a.y, b.x - a.x, b.y - a.y);
    mapped.intersect(&viewport).unwrap_or(Rect::new(
        mapped.x.clamp(viewport.x, viewport.x + viewport.w),
        mapped.y.clamp(viewport.y, viewport.y + viewport.h),
        0.0,
        0.0,
    ))
}

/// Draw a pretend phone over `screen` (in the renderer's current units):
/// black rounded corners of `corner` radius, a black notch in the middle
/// of the top band or of the left band (whichever is set; the top wins),
/// and a light home bar in the bottom band. Nothing for zero insets and
/// no corners.
pub fn draw_phone_frame(r: &mut dyn RenderingServer, screen: Rect, insets: Insets, corner: f32) {
    let insets = insets.sanitized();
    if insets.is_zero() && corner <= 0.0 {
        return;
    }
    let black = Color::BLACK;
    let corner = corner.min(screen.w / 2.0).min(screen.h / 2.0);
    if corner > 0.0 {
        let (x0, y0) = (screen.x, screen.y);
        let (x1, y1) = (screen.x + screen.w, screen.y + screen.h);
        // Each corner, with the arc's centre and the angle it starts at.
        let corners = [
            (
                Vec2::new(x0, y0),
                Vec2::new(x0 + corner, y0 + corner),
                180.0f32,
            ),
            (
                Vec2::new(x1, y0),
                Vec2::new(x1 - corner, y0 + corner),
                270.0,
            ),
            (Vec2::new(x1, y1), Vec2::new(x1 - corner, y1 - corner), 0.0),
            (Vec2::new(x0, y1), Vec2::new(x0 + corner, y1 - corner), 90.0),
        ];
        const STEPS: usize = 10;
        for (tip, centre, start) in corners {
            let point = |i: usize| {
                let a = (start + 90.0 * i as f32 / STEPS as f32).to_radians();
                centre + Vec2::new(a.cos(), a.sin()) * corner
            };
            for i in 0..STEPS {
                r.draw_triangle(tip, point(i), point(i + 1), black);
            }
        }
    }
    if insets.top > 0.0 {
        let w = (screen.w * 0.3).min(insets.top * 6.0);
        let h = insets.top * 0.55;
        let pill = Rect::new(
            screen.x + (screen.w - w) / 2.0,
            screen.y + insets.top * 0.2,
            w,
            h,
        );
        r.draw_rect_rounded(pill, h / 2.0, black);
    } else if insets.left > 0.0 {
        let w = insets.left * 0.55;
        let h = (screen.h * 0.3).min(insets.left * 6.0);
        let pill = Rect::new(
            screen.x + insets.left * 0.2,
            screen.y + (screen.h - h) / 2.0,
            w,
            h,
        );
        r.draw_rect_rounded(pill, w / 2.0, black);
    }
    if insets.bottom > 0.0 {
        let w = screen.w * if screen.w > screen.h { 0.22 } else { 0.35 };
        let h = (insets.bottom * 0.16).max(1.5);
        let bar = Rect::new(
            screen.x + (screen.w - w) / 2.0,
            screen.y + screen.h - insets.bottom / 2.0 - h / 2.0,
            w,
            h,
        );
        r.draw_rect_rounded(bar, h / 2.0, Color::new(1.0, 1.0, 1.0, 0.8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::{MockRenderer, RecordedCall};

    #[test]
    fn no_insets_is_the_whole_viewport() {
        let v = Rect::new(0.0, 0.0, 320.0, 180.0);
        let r = safe_rect(v, Vec2::new(640.0, 360.0), Insets::ZERO, Camera2d::IDENTITY);
        assert_eq!(r, v);
    }

    #[test]
    fn window_insets_reach_the_canvas_scaled() {
        // A 320 × 180 canvas drawn twice as big in a 640 × 360 window.
        let v = Rect::new(0.0, 0.0, 320.0, 180.0);
        let camera = Camera2d::placing_origin_at(Vec2::ZERO, 2.0);
        let insets = Insets::new(0.0, 40.0, 20.0, 60.0);
        let r = safe_rect(v, Vec2::new(640.0, 360.0), insets, camera);
        assert_eq!(r, Rect::new(30.0, 0.0, 270.0, 170.0));
    }

    #[test]
    fn a_canvas_inside_bars_may_be_clear_of_the_notch() {
        // A 100 × 100 canvas centred in a 300 × 100 window: bars of 100
        // either side, deeper than the 50-pixel notch.
        let v = Rect::new(0.0, 0.0, 100.0, 100.0);
        let camera = Camera2d::placing_origin_at(Vec2::new(100.0, 0.0), 1.0);
        let insets = Insets::new(0.0, 50.0, 0.0, 50.0);
        let r = safe_rect(v, Vec2::new(300.0, 100.0), insets, camera);
        assert_eq!(r, v);
    }

    #[test]
    fn the_pretend_phone_draws_corners_a_notch_and_a_home_bar() {
        let mut r = MockRenderer::new();
        let screen = Rect::new(0.0, 0.0, 393.0, 852.0);
        draw_phone_frame(&mut r, screen, Insets::new(59.0, 0.0, 34.0, 0.0), 55.0);
        let calls = r.calls();
        let triangles = calls
            .iter()
            .filter(|c| matches!(c, RecordedCall::DrawTriangle { .. }))
            .count();
        assert_eq!(triangles, 40, "ten slices a corner");
        let pills = calls
            .iter()
            .filter(|c| matches!(c, RecordedCall::DrawRectRounded { .. }))
            .count();
        assert_eq!(pills, 2, "the notch and the home bar");
        let mut none = MockRenderer::new();
        draw_phone_frame(&mut none, screen, Insets::ZERO, 0.0);
        assert!(none.calls().is_empty());
    }
}
