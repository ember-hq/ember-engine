//! Pixel fonts in `Label2D` and the `NinePatch` node (v0.5 E1), on the
//! mock servers.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::math::Rect;
use ember_core::{Color, MainLoop};
use ember_scene::{Label2D, NodeTree, TextAlign};
use ember_servers::{MockAudio, MockRenderer, RecordedCall, TextureId};
use glam::Vec2;

const FNT: &str = include_str!("../../../../assets/test_fixtures/ember_pixel.fnt");
const ATLAS: &[u8] = include_bytes!("../../../../assets/test_fixtures/ember_pixel.png");
const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");

fn assets() -> AssetServer {
    AssetServer::from_source(
        MemorySource::new()
            .with("fonts/pixel.fnt", FNT)
            .with("fonts/ember_pixel.png", ATLAS)
            .with("art/pixel.png", PIXEL),
    )
    .unwrap()
}

fn run(tree: NodeTree) -> ember_scene::SceneLoop<MockRenderer, MockAudio> {
    let mut game = ember_scene::SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 800.0, 600.0),
    )
    .with_assets(assets());
    game.init();
    game
}

fn sprites(calls: &[RecordedCall]) -> Vec<(TextureId, Rect, Option<Rect>, Color)> {
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawSprite {
                texture,
                dst,
                src,
                tint,
                ..
            } => Some((*texture, *dst, *src, *tint)),
            _ => None,
        })
        .collect()
}

fn pixel_label(text: &str) -> Label2D {
    let mut label = Label2D::new(text);
    label.font = "fonts/pixel.fnt".into();
    label.font_size = 18.0; // twice the font's 9 px
    label
}

#[test]
fn a_label_in_a_pixel_font_draws_glyphs_from_the_atlas() {
    let mut label = pixel_label("Hi");
    label.color = Color::RED;
    let mut game = run(NodeTree::with_root(label.at(Vec2::new(100.0, 50.0))));
    game.draw();
    let calls = game.rendering().calls();
    assert!(
        !calls.iter().any(|c| matches!(
            c,
            RecordedCall::DrawText { .. } | RecordedCall::DrawTextWithFont { .. }
        )),
        "no backend text"
    );
    let drawn = sprites(calls);
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    // H: 5 × 7 atlas pixels at scale 2, its top on the label's top
    // (the font's ink starts on its first row).
    let (_, dst, src, tint) = drawn[0];
    assert_eq!(dst, Rect::new(100.0, 50.0, 10.0, 14.0));
    assert_eq!(src.map(|s| (s.w, s.h)), Some((5.0, 7.0)));
    assert_eq!(tint, Color::RED);
    // i comes after H's advance (6 atlas pixels).
    assert_eq!(drawn[1].1.x, 112.0);
}

#[test]
fn a_centred_pixel_label_lands_on_whole_units_and_measures_like_a_font() {
    // "Hi" is 8 atlas pixels wide (16 units at scale 2): odd half-widths
    // round to whole units.
    let label = pixel_label("Hi!").aligned(TextAlign::Center);
    let mut game = run(NodeTree::with_root(label.at(Vec2::new(100.3, 50.6))));
    game.draw();
    let drawn = sprites(game.rendering().calls());
    assert_eq!(drawn.len(), 3);
    for (_, dst, _, _) in &drawn {
        assert_eq!(dst.x.fract(), 0.0, "{dst:?}");
        assert_eq!(dst.y.fract(), 0.0, "{dst:?}");
    }
    // H(6) + i(2) + !(2) = 10 atlas pixels, 20 units: centred on 100.3.
    let left = drawn[0].1.x;
    assert!((left - (100.3 - 10.0)).abs() <= 0.5, "{left}");
}

#[test]
fn pixel_label_lines_step_by_the_drawn_size_and_wrap() {
    // 17 is not a multiple of 9: it draws at scale 2 (18 units).
    let mut label = pixel_label("ab ab ab");
    label.font_size = 17.0;
    // "ab ab" is 6 + 6 + 3 + 6 + 6 = 27 atlas pixels (54 units), "ab ab ab" 84.
    label.wrap_width = 60.0;
    let mut game = run(NodeTree::with_root(label));
    game.draw();
    let drawn = sprites(game.rendering().calls());
    assert_eq!(drawn.len(), 6, "{drawn:?}");
    let label = game
        .tree
        .get_as::<Label2D>(game.tree.root().unwrap())
        .unwrap();
    assert_eq!(label.line_step(), 18.0 * 1.25);
    let lines: Vec<f32> = drawn.iter().map(|(_, d, _, _)| d.y).collect();
    // The third "a" is on the second line, 22.5 units (whole: 23 or 22) down.
    assert!(
        lines[4] - lines[0] >= 22.0 && lines[4] - lines[0] <= 23.0,
        "{lines:?}"
    );
}

// --- NinePatch ------------------------------------------------------

#[test]
fn a_nine_patch_loads_its_texture_and_draws_nine_pieces() {
    use ember_scene::{NinePatch, SliceMargins};
    // The 2 × 2 test picture, cut 1 px in from each side.
    let patch = NinePatch::new("art/pixel.png")
        .with_margins(SliceMargins::all(1.0))
        .sized(Vec2::new(20.0, 10.0))
        .at(Vec2::new(100.0, 50.0));
    let mut game = run(NodeTree::with_root(patch));
    game.draw();
    let drawn = sprites(game.rendering().calls());
    // A 2 px picture with 1 px margins has no edges and no middle.
    assert_eq!(drawn.len(), 4, "the four corners: {drawn:?}");
    let corners: Vec<Rect> = drawn.iter().map(|d| d.1).collect();
    assert!(corners.contains(&Rect::new(90.0, 45.0, 1.0, 1.0)));
    assert!(corners.contains(&Rect::new(109.0, 54.0, 1.0, 1.0)));
}

#[test]
fn a_nine_patch_is_a_builtin_class_with_its_properties() {
    use ember_core::{Variant, VariantValue};
    use ember_scene::{ClassDbNodes, NinePatch, SliceMargins, builtin_classes};
    let classes = builtin_classes();
    let mut node = classes.instantiate_node("NinePatch").expect("registered");
    assert!(node.set_property("margins", &Variant::String("2, 3, 4, 5".into())));
    assert!(node.set_property("size", &Variant::Vec2(Vec2::new(48.0, 16.0))));
    assert!(node.set_property("fill", &Variant::String("Tile".into())));
    let patch = node.as_any().downcast_ref::<NinePatch>().unwrap();
    assert_eq!(patch.margins, SliceMargins::new(2.0, 3.0, 4.0, 5.0));
    assert_eq!(patch.size, Vec2::new(48.0, 16.0));
    assert_eq!(
        node.get_property("margins")
            .as_ref()
            .and_then(SliceMargins::from_variant),
        Some(SliceMargins::new(2.0, 3.0, 4.0, 5.0))
    );
}
