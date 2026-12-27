//! v0.5 G1 (ADR-121): `WorldSeed`, `NoiseLayer`, `Scatter2D` and
//! `ScatterKind`: seeded, previewed, the same chunk by chunk.

use ember_core::math::Rect;
use ember_core::procgen::{Noise, WorldSeed};
use ember_core::{MainLoop, Variant};
use ember_scene::{
    Camera2D, Node, Node2D, NodeId, NodeTree, NoiseLayer, NoisePreview, PackedScene, Scatter2D,
    ScatterKind, ScatterMarker, SceneLoop, WorldSeedNode, builtin_classes, scatter_setup,
    world_seed,
};
use ember_servers::{MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;

fn run(tree: NodeTree) -> SceneLoop<MockRenderer, MockAudio> {
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 640.0, 360.0),
    );
    g.init();
    g.process(0.016);
    g.draw();
    g
}

fn add(tree: &mut NodeTree, parent: NodeId, node: impl Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

/// A forest: a seed, hills, a scatter of pines on crests and birches
/// anywhere else, both aged.
fn forest(seed: u32) -> (NodeTree, NodeId, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    add(&mut tree, root, WorldSeedNode::new(seed));
    let hills = add(
        &mut tree,
        root,
        NoiseLayer::new("hills", 300.0)
            .named("Hills")
            .ranged(250.0, 60.0)
            .previewed(NoisePreview::Ground, Vec2::new(640.0, 360.0)),
    );
    let scatter = add(
        &mut tree,
        root,
        Scatter2D::new("trees").named("Trees").on_ground("../Hills"),
    );
    let mut pine = ScatterKind::new("Pine", 40.0);
    pine.relief = Vec2::new(0.0, 1.0e6);
    pine.age = Vec2::new(0.0, 150.0);
    pine.marker = ScatterMarker::Tree;
    add(&mut tree, scatter, pine);
    let mut birch = ScatterKind::new("Birch", 28.0);
    birch.age = Vec2::new(0.0, 70.0);
    birch.age_bias = 2.0;
    add(&mut tree, scatter, birch);
    (tree, hills, scatter)
}

#[test]
fn a_noise_layer_draws_from_the_world_seed() {
    let (tree, hills, _) = forest(42);
    let g = run(tree);
    let layer = g.tree.get_as::<NoiseLayer>(hills).unwrap();
    assert_eq!(layer.seed(), WorldSeed(42));
    let core = Noise::new(WorldSeed(42).stream("hills"), layer.params());
    assert_eq!(layer.sample(123.0), core.sample1(123.0));
    assert!((190.0..=310.0).contains(&layer.sample(123.0)));
    assert_eq!(world_seed(&g.tree), WorldSeed(42));
}

#[test]
fn without_a_world_seed_the_seed_is_zero() {
    let tree = NodeTree::with_root(Node2D::new());
    assert_eq!(world_seed(&tree), WorldSeed(0));
}

#[test]
fn the_ground_preview_fills_below_the_line() {
    let (tree, hills, _) = forest(7);
    let g = run(tree);
    let layer = g.tree.get_as::<NoiseLayer>(hills).unwrap();
    let tris: Vec<_> = g
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(tris.len(), 1);
    let v = &tris[0];
    // 80 segments of 8 pixels, two triangles each.
    assert_eq!(v.len(), 80 * 6);
    assert_eq!(v[0].pos, Vec2::new(0.0, layer.sample(0.0) as f32));
    assert_eq!(v[2].pos, Vec2::new(8.0, 360.0));
}

#[test]
fn a_field_preview_draws_cells() {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let mut field = NoiseLayer::new("fog", 40.0).previewed(NoisePreview::Field, Vec2::splat(64.0));
    field.preview_step = 16.0;
    add(&mut tree, root, field);
    let g = run(tree);
    let cells = g
        .rendering()
        .calls()
        .iter()
        .filter(|c| matches!(c, RecordedCall::DrawRect { .. }))
        .count();
    assert_eq!(cells, 16);
}

#[test]
fn a_scatter_follows_its_rules() {
    let (tree, hills, scatter) = forest(3);
    let g = run(tree);
    let s = g.tree.get_as::<Scatter2D>(scatter).unwrap();
    let layer = g.tree.get_as::<NoiseLayer>(hills).unwrap();
    let points = s.points();
    assert!(points.len() > 8, "{}", points.len());
    for p in points {
        assert!((0.0..640.0).contains(&p.x));
        assert_eq!(p.y, layer.sample(p.x));
        match p.kind {
            0 => assert!((0.0..=150.0).contains(&p.age)),
            1 => assert!((0.0..=70.0).contains(&p.age)),
            k => panic!("kind {k}"),
        }
    }
    for w in points.windows(2) {
        assert!(w[1].x - w[0].x >= 28.0);
    }
    // The preview draws the pines as trees (a trunk and a crown).
    let crowns = g
        .rendering()
        .calls()
        .iter()
        .filter(|c| matches!(c, RecordedCall::DrawTriangle { .. }))
        .count();
    assert_eq!(crowns, points.iter().filter(|p| p.kind == 0).count());
}

#[test]
fn the_same_seed_places_the_same_points_and_another_does_not() {
    let a = run(forest(5).0);
    let b = run(forest(5).0);
    let c = run(forest(6).0);
    let pts = |g: &SceneLoop<MockRenderer, MockAudio>| {
        let id = g.tree.find(g.tree.root().unwrap(), "Trees").unwrap();
        g.tree.get_as::<Scatter2D>(id).unwrap().points().to_vec()
    };
    assert_eq!(pts(&a), pts(&b));
    assert_ne!(pts(&a), pts(&c));
}

#[test]
fn chunks_ask_for_what_the_whole_has() {
    let (tree, _, scatter) = forest(9);
    let setup = scatter_setup(&tree, scatter).unwrap();
    let whole = setup.points((-1024.0, 0.0), (2048.0, 0.0));
    let mut chunks = Vec::new();
    for c in -4..8 {
        let x = f64::from(c) * 256.0;
        chunks.extend(setup.points((x, 0.0), (x + 256.0, 0.0)));
    }
    assert_eq!(whole, chunks);
}

#[test]
fn keep_out_and_masks() {
    let (mut tree, _, scatter) = forest(4);
    let root = tree.root().unwrap();
    add(&mut tree, root, NoiseLayer::new("dry", 120.0).named("Dry"));
    tree.get_as_mut::<Scatter2D>(scatter).unwrap().keep_out = vec![Vec2::new(100.0, 300.0)];
    let birch = tree.children(scatter)[1];
    let b = tree.get_as_mut::<ScatterKind>(birch).unwrap();
    b.mask = "../../Dry".into();
    b.mask_range = Vec2::new(0.0, 1.0);
    let setup = scatter_setup(&tree, scatter).unwrap();
    let dry = Noise::new(
        WorldSeed(4).stream("dry"),
        tree.get_as::<NoiseLayer>(tree.find(root, "Dry").unwrap())
            .unwrap()
            .params(),
    );
    let pts = setup.points((-2000.0, 0.0), (2000.0, 0.0));
    assert!(pts.iter().any(|p| p.kind == 1));
    for p in pts {
        assert!(!(100.0..300.0).contains(&p.x), "{}", p.x);
        if p.kind == 1 {
            assert!(dry.sample1(p.x) >= 0.0);
        }
    }
}

#[test]
fn a_scatter_following_the_camera_covers_the_view() {
    let (mut tree, _, scatter) = forest(2);
    let root = tree.root().unwrap();
    add(
        &mut tree,
        root,
        Camera2D::new().at(Vec2::new(5000.0, 250.0)),
    );
    tree.get_as_mut::<Scatter2D>(scatter).unwrap().follow_camera = true;
    let mut g = run(tree);
    // The canvas's size is known from the first frame drawn.
    g.process(0.016);
    let pts = g.tree.get_as::<Scatter2D>(scatter).unwrap().points();
    // The view shows x 4680..5320, widened to 256-pixel steps.
    let (lo, hi) = (
        pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
        pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max),
    );
    assert!((4608.0..4700.0).contains(&lo), "{lo}");
    assert!((5300.0..5376.0).contains(&hi), "{hi}");
}

#[test]
fn a_changed_seed_moves_everything_next_frame() {
    let (tree, hills, scatter) = forest(1);
    let mut g = run(tree);
    let before = g
        .tree
        .get_as::<Scatter2D>(scatter)
        .unwrap()
        .points()
        .to_vec();
    let seed = g.tree.find(g.tree.root().unwrap(), "WorldSeed").unwrap();
    assert!(
        g.tree
            .get_mut(seed)
            .unwrap()
            .set_property("seed", &Variant::Int(2))
    );
    g.process(0.016);
    assert_eq!(
        g.tree.get_as::<NoiseLayer>(hills).unwrap().seed(),
        WorldSeed(2)
    );
    assert_ne!(
        g.tree.get_as::<Scatter2D>(scatter).unwrap().points(),
        &before[..]
    );
}

#[test]
fn the_nodes_save_and_load() {
    let (tree, _, _) = forest(77);
    let packed = PackedScene::from_tree(
        &tree,
        tree.root().unwrap(),
        &builtin_classes(),
        "uid://forest",
    )
    .unwrap();
    let text = packed.to_ron();
    assert!(text.contains("class: \"NoiseLayer\""), "{text}");
    assert!(text.contains("class: \"ScatterKind\""));
    let back = PackedScene::from_ron(&text).unwrap();
    let mut again = NodeTree::new();
    let top = back.instantiate(&builtin_classes(), &mut again).unwrap();
    again.set_root(top);
    assert_eq!(world_seed(&again), WorldSeed(77));
    let trees = again.find(again.root().unwrap(), "Trees").unwrap();
    let pine = again.children(trees)[0];
    let pine = again.get_as::<ScatterKind>(pine).unwrap();
    assert_eq!(pine.marker, ScatterMarker::Tree);
    assert_eq!(pine.age, Vec2::new(0.0, 150.0));
}

#[test]
fn a_noise_preview_following_the_camera_covers_the_view() {
    let (mut tree, hills, _) = forest(2);
    let root = tree.root().unwrap();
    add(
        &mut tree,
        root,
        Camera2D::new().at(Vec2::new(5000.0, 250.0)),
    );
    tree.get_as_mut::<NoiseLayer>(hills).unwrap().follow_camera = true;
    let mut g = run(tree);
    g.process(0.016);
    g.rendering_mut().take_calls();
    g.draw();
    let v = g
        .rendering()
        .calls()
        .iter()
        .find_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.clone()),
            _ => None,
        })
        .unwrap();
    let layer = g.tree.get_as::<NoiseLayer>(hills).unwrap();
    // The view shows x 4680..5320 and y 70..430, in 8-pixel steps.
    assert_eq!(v[0].pos, Vec2::new(4680.0, layer.sample(4680.0) as f32));
    assert_eq!(v[2].pos, Vec2::new(4688.0, 432.0));
    assert_eq!(v.last().unwrap().pos.x, 5312.0);
}
