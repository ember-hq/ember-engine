//! v0.5 A6 (ADR-114): `ParallaxLayer`, a depth layer shifted by the
//! camera at its scroll factor, repeated, fogged, drawn as one block.

use ember_core::math::Rect;
use ember_core::{Color, MainLoop, Variant};
use ember_scene::{
    Camera2D, CanvasLayer, Node2D, NodeName, NodeTree, PackedScene, ParallaxLayer, SceneLoop,
    Shape2D, builtin_classes,
};
use ember_servers::{Builtin, MockAudio, MockRenderer, RecordedCall, ShaderRef};
use glam::Vec2;

const FAR: Color = Color::new(0.0, 0.0, 1.0, 1.0);
const WORLD: Color = Color::new(1.0, 0.0, 0.0, 1.0);
const NEAR: Color = Color::new(0.0, 1.0, 0.0, 1.0);

fn rect(color: Color, at: Vec2, z: f32) -> Shape2D {
    let mut s = Shape2D::rect(Vec2::splat(10.0), color).at(at);
    s.z = z;
    s
}

/// An 800 × 600 canvas, a camera at `camera` (with `set` on it, `None`:
/// no camera), and what `build` adds under the root.
fn game(
    camera: Option<Vec2>,
    set: &[(&str, Variant)],
    build: impl FnOnce(&mut NodeTree, ember_scene::NodeId),
) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    if let Some(at) = camera {
        let mut cam = Camera2D::new().at(at);
        for (k, v) in set {
            assert!(cam.set_property(k, v), "{k}");
        }
        let cam = tree.insert(cam);
        tree.attach(cam, root).unwrap();
    }
    build(&mut tree, root);
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 800.0, 600.0),
    );
    g.init();
    g.process(0.016);
    g.draw();
    g
}

/// Adds `layer` under `parent` with one shape in it.
fn layer_with(
    tree: &mut NodeTree,
    parent: ember_scene::NodeId,
    layer: ParallaxLayer,
    shape: Shape2D,
) -> ember_scene::NodeId {
    let l = tree.insert(layer);
    tree.attach(l, parent).unwrap();
    let s = tree.insert(shape);
    tree.attach(s, l).unwrap();
    l
}

fn rects(g: &SceneLoop<MockRenderer, MockAudio>) -> Vec<(Color, Rect)> {
    g.rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { color, rect, .. } => Some((*color, *rect)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_layer_follows_the_camera_at_its_factor() {
    // The camera looks at (500, 300) on an 800 × 600 canvas: it shows the
    // world from (100, 0). A half-speed layer is pushed half of that, so
    // its shape at (0, 0) is drawn around (50, 0).
    let g = game(Some(Vec2::new(500.0, 300.0)), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::splat(0.5)),
            rect(FAR, Vec2::ZERO, 0.0),
        );
        let w = t.insert(rect(WORLD, Vec2::ZERO, 0.0));
        t.attach(w, root).unwrap();
    });
    assert_eq!(
        rects(&g),
        [
            (FAR, Rect::new(45.0, -5.0, 10.0, 10.0)),
            (WORLD, Rect::new(-5.0, -5.0, 10.0, 10.0)),
        ]
    );
}

#[test]
fn without_a_camera_a_layer_sits_where_it_is_placed() {
    let g = game(None, &[], |t, root| {
        let mut l = ParallaxLayer::new(Vec2::ZERO);
        l.scroll_offset = Vec2::new(3.0, 4.0);
        layer_with(t, root, l, rect(FAR, Vec2::new(20.0, 20.0), 0.0));
    });
    assert_eq!(rects(&g), [(FAR, Rect::new(18.0, 19.0, 10.0, 10.0))]);
}

#[test]
fn a_layer_draws_as_one_block_at_its_z() {
    // The far layer is at z -10, its shape at +100 inside it: it still
    // draws behind the world at 0. The near layer at 10 draws on top,
    // though its shape says -100.
    let g = game(Some(Vec2::ZERO), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::splat(1.2)).at_z(10.0),
            rect(NEAR, Vec2::ZERO, -100.0),
        );
        let w = t.insert(rect(WORLD, Vec2::ZERO, 0.0));
        t.attach(w, root).unwrap();
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::splat(0.5)).at_z(-10.0),
            rect(FAR, Vec2::ZERO, 100.0),
        );
    });
    let order: Vec<Color> = rects(&g).into_iter().map(|(c, _)| c).collect();
    assert_eq!(order, [FAR, WORLD, NEAR]);
}

#[test]
fn a_repeated_layer_covers_the_whole_view() {
    // A pinned layer (factor 0) repeating every 100 pixels: the camera at
    // (500, 300) shows x 100..900; the copies of the shape at x 50 must
    // cover all of it, plus a spare on each side.
    let g = game(Some(Vec2::new(500.0, 300.0)), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::ZERO).repeating(Vec2::new(100.0, 0.0)),
            rect(FAR, Vec2::new(50.0, 0.0), 0.0),
        );
    });
    let xs: Vec<f32> = rects(&g).iter().map(|(_, r)| r.x + 5.0).collect();
    assert_eq!(xs.len(), 11, "{xs:?}");
    for pair in xs.windows(2) {
        assert_eq!(pair[1] - pair[0], 100.0);
    }
    assert!(xs[0] < 100.0 && *xs.last().unwrap() > 900.0, "{xs:?}");
    // The pinned layer: what is on screen does not move with the camera.
    let moved = game(Some(Vec2::new(537.0, 300.0)), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::ZERO).repeating(Vec2::new(100.0, 0.0)),
            rect(FAR, Vec2::new(50.0, 0.0), 0.0),
        );
    });
    let on_screen = |g: &SceneLoop<MockRenderer, MockAudio>, cam: f32| -> Vec<f32> {
        rects(g).iter().map(|(_, r)| r.x - (cam - 400.0)).collect()
    };
    assert_eq!(on_screen(&g, 500.0), on_screen(&moved, 537.0));
}

#[test]
fn fog_lays_the_layer_through_the_flash_shader() {
    let mist = Color::new(0.7, 0.8, 0.9, 1.0);
    let g = game(Some(Vec2::new(400.0, 300.0)), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::splat(0.3)).foggy(mist, 0.6),
            rect(FAR, Vec2::ZERO, 0.0),
        );
        let w = t.insert(rect(WORLD, Vec2::ZERO, 1.0));
        t.attach(w, root).unwrap();
    });
    let calls = g.rendering().calls();
    let begin = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::BeginLayer { .. }))
        .expect("a layer for the fog");
    let far = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::DrawRect { color, .. } if *color == FAR))
        .unwrap();
    let end = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::EndLayer { .. }))
        .unwrap();
    let world = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::DrawRect { color, .. } if *color == WORLD))
        .unwrap();
    assert!(begin < far && far < end && end < world, "{calls:#?}");
    let RecordedCall::EndLayer { shader, values, .. } = &calls[end] else {
        unreachable!()
    };
    assert_eq!(*shader, ShaderRef::Builtin(Builtin::Flash));
    assert_eq!(values[0], [0.7, 0.8, 0.9, 1.0]);
    assert_eq!(values[1][0], 0.6);
}

#[test]
fn a_layer_without_fog_takes_no_offscreen_layer() {
    let g = game(Some(Vec2::ZERO), &[], |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::splat(0.3)),
            rect(FAR, Vec2::ZERO, 0.0),
        );
    });
    assert!(
        !g.rendering()
            .calls()
            .iter()
            .any(|c| matches!(c, RecordedCall::BeginLayer { .. }))
    );
}

#[test]
fn a_snapping_camera_keeps_layers_on_whole_canvas_pixels() {
    // Zoom 2 and a camera between pixels: the world camera is snapped
    // (A5), and so is the layer's shift, so the shape lands on a whole
    // canvas pixel.
    let set = [
        ("pixel_snap", Variant::Bool(true)),
        ("zoom", Variant::Float(2.0)),
    ];
    let g = game(Some(Vec2::new(100.37, 50.81)), &set, |t, root| {
        layer_with(
            t,
            root,
            ParallaxLayer::new(Vec2::new(0.3, 0.7)),
            rect(FAR, Vec2::new(10.0, 10.0), 0.0),
        );
    });
    let camera = g
        .rendering()
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            RecordedCall::SetCamera(c) if c.zoom == 2.0 => Some(*c),
            _ => None,
        })
        .unwrap();
    let (_, r) = rects(&g)[0];
    let on_canvas = camera.world_to_screen(Vec2::new(r.x, r.y));
    assert_eq!(on_canvas, on_canvas.round(), "{on_canvas:?}");
}

#[test]
fn under_a_canvas_layer_it_moves_in_screen_pixels() {
    // A backdrop on layer -1: the camera at x 100 (zoom 2) has moved the
    // world 200 screen pixels from x 0; a quarter-speed layer moves 50.
    let set = [("zoom", Variant::Float(2.0))];
    let at = |x: f32| {
        let g = game(Some(Vec2::new(x, 0.0)), &set, |t, root| {
            let back = t.insert(CanvasLayer::new(-1));
            t.attach(back, root).unwrap();
            layer_with(
                t,
                back,
                ParallaxLayer::new(Vec2::splat(0.25)),
                rect(FAR, Vec2::new(20.0, 20.0), 0.0),
            );
        });
        rects(&g)[0].1.x
    };
    assert_eq!(at(0.0) - at(100.0), 50.0);
}

const SCENE: &str = r##"(
    format: 1,
    uid: "uid://parallax_test",
    nodes: [
        (name: "Root", class: "Node2D"),
        (name: "Hills", class: "ParallaxLayer", parent: ".", properties: {
            "scroll_factor": Vec2(0.4, 0.9),
            "scroll_offset": Vec2(12.0, -3.0),
            "repeat_size": Vec2(320.0, 0.0),
            "fog_color": Color(0.5, 0.6, 0.7, 1.0),
            "fog_amount": Float(0.35),
            "z": Float(-20.0),
            "position": Vec2(0.0, 40.0),
        }),
    ],
)"##;

#[test]
fn a_layer_saves_and_loads_its_properties() {
    let classes = builtin_classes();
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(SCENE)
        .unwrap()
        .instantiate(&classes, &mut tree)
        .unwrap();
    let check = |tree: &NodeTree, root| {
        let hills = tree.find(root, "Hills").unwrap();
        let l = tree.get_as::<ParallaxLayer>(hills).unwrap();
        assert_eq!(l.scroll_factor, Vec2::new(0.4, 0.9));
        assert_eq!(l.scroll_offset, Vec2::new(12.0, -3.0));
        assert_eq!(l.repeat_size, Vec2::new(320.0, 0.0));
        assert_eq!(l.fog_color, Color::new(0.5, 0.6, 0.7, 1.0));
        assert_eq!((l.fog_amount, l.z), (0.35, -20.0));
        assert_eq!(l.transform.position, Vec2::new(0.0, 40.0));
    };
    check(&tree, root);
    let saved = PackedScene::from_tree(&tree, root, &classes, "uid://parallax_test")
        .unwrap()
        .to_ron();
    let mut again = NodeTree::new();
    let root2 = PackedScene::from_ron(&saved)
        .unwrap()
        .instantiate(&classes, &mut again)
        .unwrap();
    check(&again, root2);
}
