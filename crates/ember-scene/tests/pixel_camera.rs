//! v0.5 A5: a camera that snaps to whole canvas pixels, shows the part
//! it took by moving the picture, and a canvas scaled by whole numbers.

use ember_assets::project::CanvasScale;
use ember_core::math::Rect;
use ember_core::{Color, MainLoop, Variant};
use ember_scene::{Camera2D, CanvasLayer, Node2D, NodeName, NodeTree, SceneLoop, Shape2D};
use ember_servers::{Camera2d, MockAudio, MockRenderer, Picture, RecordedCall, RenderFeature};
use glam::Vec2;

/// A 16 × 9 canvas in a 175 × 100 window, a camera looking at
/// `(x, 4.5)` with the properties `set`, a world shape and a HUD shape.
fn game(
    x: f32,
    set: &[(&str, Variant)],
    scale: CanvasScale,
    pictures: bool,
) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let world =
        tree.insert(Shape2D::rect(Vec2::new(1.0, 4.0), Color::WHITE).at(Vec2::new(4.5, 4.5)));
    tree.attach(world, root).unwrap();
    let mut cam = Camera2D::new().at(Vec2::new(x, 4.5));
    for (k, v) in set {
        assert!(cam.set_property(k, v), "{k}");
    }
    let cam = tree.insert(cam);
    tree.attach(cam, root).unwrap();
    let hud = tree.insert(CanvasLayer::new(1));
    tree.attach(hud, root).unwrap();
    let dot = tree.insert(Shape2D::rect(Vec2::splat(2.0), Color::BLACK).at(Vec2::new(3.0, 3.0)));
    tree.attach(dot, hud).unwrap();
    let mut r = MockRenderer::new();
    if pictures {
        r.grant(RenderFeature::Pictures);
    }
    let mut g = SceneLoop::new(tree, r, MockAudio::new(), Rect::new(0.0, 0.0, 16.0, 9.0))
        .with_virtual_resolution(16.0, 9.0)
        .with_canvas_scale(scale)
        .with_sharp_pixels(pictures);
    g.resize(175.0, 100.0);
    g.init();
    g.process(0.016);
    g.draw();
    g
}

fn cameras(g: &SceneLoop<MockRenderer, MockAudio>) -> Vec<Camera2d> {
    g.rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::SetCamera(c) => Some(*c),
            _ => None,
        })
        .collect()
}

fn pictures(g: &SceneLoop<MockRenderer, MockAudio>) -> Vec<Rect> {
    g.rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawPicture {
                picture: Picture::Canvas,
                dst,
            } => Some(*dst),
            _ => None,
        })
        .collect()
}

const SNAP: (&str, Variant) = ("pixel_snap", Variant::Bool(true));

#[test]
fn a_camera_is_loose_by_default() {
    let g = game(8.3, &[], CanvasScale::Fit, false);
    assert!(
        cameras(&g)
            .iter()
            .any(|c| (c.offset.x - 0.3).abs() < 1e-4 && c.zoom > 10.0),
        "{:?}",
        cameras(&g)
    );
}

#[test]
fn a_snapped_camera_sits_on_a_whole_canvas_pixel() {
    let g = game(8.3, &[SNAP], CanvasScale::Fit, false);
    let world: Vec<Camera2d> = cameras(&g)
        .into_iter()
        .filter(|c| c.offset.x.abs() < 1e-4)
        .collect();
    assert!(!world.is_empty(), "{:?}", cameras(&g));
    // A zoom of 2 snaps in halves of a world unit: whole canvas pixels,
    // and what was rounded away is under half a pixel.
    for x in [8.0, 8.1, 8.3, 8.49, 8.6, 9.77] {
        let g = game(
            x,
            &[SNAP, ("zoom", Variant::Float(2.0))],
            CanvasScale::Fit,
            false,
        );
        let view = g.tree.view().unwrap();
        let canvas = Vec2::new(16.0, 9.0);
        let o = view.camera(canvas).offset * 2.0;
        assert!((o.x - o.x.round()).abs() < 1e-3 && (o.y - o.y.round()).abs() < 1e-3);
        let rem = view.pixel_remainder(canvas);
        assert!(
            rem.x.abs() <= 0.5 + 1e-4 && rem.y.abs() <= 0.5 + 1e-4,
            "{rem}"
        );
    }
}

#[test]
fn smooth_scrolling_shows_the_rounded_part_by_moving_the_picture() {
    // Scale 10 (175 × 100 → 160 × 90 at (7, 5)); 8.3 → 3 screen pixels.
    let g = game(8.3, &[SNAP], CanvasScale::Integer, true);
    assert_eq!(pictures(&g), vec![Rect::new(4.0, 5.0, 160.0, 90.0)]);
    // 8.6 snaps up to 1, and shows 4 pixels back.
    let g = game(8.6, &[SNAP], CanvasScale::Integer, true);
    assert_eq!(pictures(&g), vec![Rect::new(11.0, 5.0, 160.0, 90.0)]);
    // The HUD is drawn after the picture, at the window's whole scale.
    let calls = g.rendering().calls();
    let shown = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::DrawPicture { .. }))
        .unwrap();
    let hud = calls
        .iter()
        .rposition(|c| matches!(c, RecordedCall::DrawRect { color, .. } if *color == Color::BLACK))
        .unwrap();
    assert!(hud > shown);
    assert!(
        calls[shown..hud].contains(&RecordedCall::SetCamera(Camera2d::letterbox_integer(
            Vec2::new(175.0, 100.0),
            Vec2::new(16.0, 9.0)
        )))
    );
}

#[test]
fn without_smooth_scroll_the_picture_stays_on_the_grid() {
    let off = ("smooth_scroll", Variant::Bool(false));
    let g = game(8.3, &[SNAP, off], CanvasScale::Integer, true);
    assert_eq!(pictures(&g), vec![Rect::new(7.0, 5.0, 160.0, 90.0)]);
}

#[test]
fn a_game_without_the_feature_draws_the_picture_where_it_was() {
    let g = game(8.3, &[], CanvasScale::Fit, true);
    let at = pictures(&g);
    assert_eq!(at.len(), 1);
    // Fit scale 10.9: the picture is at the letterbox, unmoved.
    assert_eq!(
        at[0],
        Camera2d::letterbox_rect(Vec2::new(175.0, 100.0), Vec2::new(16.0, 9.0))
    );
}

/// A frame drawn in two passes (the world's picture, then the screen
/// space over it) is one frame of the profiler: both passes' draws, and
/// the frame's process time, not a second frame with the screen's draw
/// alone (v0.5 E1).
#[test]
fn a_frame_drawn_in_two_passes_closes_one_profile() {
    let mut g = game(8.3, &[SNAP], CanvasScale::Integer, true);
    g.tree.set_profiling(true);
    for _ in 0..3 {
        g.process(0.016);
        g.draw();
    }
    let f = g.tree.profile().clone();
    assert_eq!(f.frame, g.tree.frame(), "{f:?}");
    assert_eq!(f.draw_calls, 2, "the world's shape and the HUD's: {f:?}");
    assert!(f.total_ms >= f.draw_ms && f.total_ms > 0.0, "{f:?}");
    assert!(f.process_ms > 0.0, "the process pass is in it: {f:?}");
}
