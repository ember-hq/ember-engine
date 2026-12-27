//! v0.5 G2 (ADR-121, "Editor previews"): the procedural nodes preview in
//! a view where no process runs (the editor's edit view) with the
//! scene's `WorldSeed`, give the points a game shows for the same view,
//! and make nothing again while nothing they read changed.

use ember_core::math::Rect;
use ember_core::procgen::WorldSeed;
use ember_core::{Color, MainLoop, Variant};
use ember_scene::{
    Camera2D, Node, Node2D, NodeId, NodeTree, NoiseLayer, NoisePreview, Scatter2D, ScatterKind,
    ScatterMarker, SceneLoop, WorldSeedNode, preview_procgen, scatter_setup,
};
use ember_servers::{ColorVertex, MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;

type Game = SceneLoop<MockRenderer, MockAudio>;

fn game(tree: NodeTree) -> Game {
    SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 640.0, 360.0),
    )
}

fn add(tree: &mut NodeTree, parent: NodeId, node: impl Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

/// Hills, and pines on crests and birches elsewhere standing on them.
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
    pine.color = Color::rgb(0.2, 0.5, 0.3);
    add(&mut tree, scatter, pine);
    let mut birch = ScatterKind::new("Birch", 28.0);
    birch.age = Vec2::new(0.0, 70.0);
    birch.color = Color::rgb(0.9, 0.9, 0.8);
    add(&mut tree, scatter, birch);
    (tree, hills, scatter)
}

/// What the camera at (5000, 250) shows on a 640 × 360 canvas.
const VIEW: Rect = Rect {
    x: 4680.0,
    y: 70.0,
    w: 640.0,
    h: 360.0,
};

fn triangles(g: &Game) -> Vec<Vec<ColorVertex>> {
    g.rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.clone()),
            _ => None,
        })
        .collect()
}

fn scatter(tree: &NodeTree, id: NodeId) -> &Scatter2D {
    tree.get_as::<Scatter2D>(id).unwrap()
}

fn set(tree: &mut NodeTree, id: NodeId, key: &str, v: Variant) {
    assert!(tree.get_mut(id).unwrap().set_property(key, &v), "{key}");
}

#[test]
fn the_edit_preview_uses_the_scene_seed_without_any_process() {
    let (mut tree, hills, trees) = forest(42);
    assert_eq!(scatter(&tree, trees).points().len(), 0);
    assert_eq!(preview_procgen(&mut tree, VIEW), 2);
    let layer = tree.get_as::<NoiseLayer>(hills).unwrap();
    assert_eq!(layer.seed(), WorldSeed(42));
    let s = scatter(&tree, trees);
    let want = scatter_setup(&tree, trees)
        .unwrap()
        .points((0.0, 0.0), (640.0, 360.0));
    assert!(want.len() > 8);
    assert_eq!(s.points(), &want[..]);
    // Each point stands on the ground layer with seed 42.
    for p in s.points() {
        assert_eq!(p.y, layer.sample(p.x));
    }
    // Drawn: the ground and one tree marker (trunk + crown) per pine.
    let mut g = game(tree);
    g.draw();
    assert!(!triangles(&g).is_empty());
}

#[test]
fn the_edit_view_shows_the_points_a_game_shows_for_the_same_view() {
    let follow = |tree: &mut NodeTree, hills: NodeId, trees: NodeId| {
        set(tree, trees, "follow_camera", Variant::Bool(true));
        set(tree, hills, "follow_camera", Variant::Bool(true));
    };
    // Played, with a camera at (5000, 250).
    let (mut tree, hills, trees) = forest(9);
    follow(&mut tree, hills, trees);
    let root = tree.root().unwrap();
    add(
        &mut tree,
        root,
        Camera2D::new().at(Vec2::new(5000.0, 250.0)),
    );
    let mut played = game(tree);
    played.init();
    played.process(0.016);
    played.draw();
    played.process(0.016);
    played.rendering_mut().take_calls();
    played.draw();
    // Edited: no process, the edit view over the same part of the world.
    let (mut tree, hills, trees) = forest(9);
    follow(&mut tree, hills, trees);
    preview_procgen(&mut tree, VIEW);
    let mut edited = game(tree);
    edited.draw();
    let (a, b) = (scatter(&played.tree, trees), scatter(&edited.tree, trees));
    assert!(a.points().len() > 4, "{}", a.points().len());
    assert_eq!(a.points(), b.points());
    // The same ground and markers, vertex for vertex.
    assert_eq!(triangles(&played), triangles(&edited));
    let _ = hills;
}

#[test]
fn nothing_is_made_again_while_nothing_it_reads_changes() {
    let (mut tree, hills, trees) = forest(4);
    set(&mut tree, trees, "follow_camera", Variant::Bool(true));
    set(&mut tree, hills, "follow_camera", Variant::Bool(true));
    preview_procgen(&mut tree, VIEW);
    let counts = |t: &NodeTree| {
        (
            t.get_as::<NoiseLayer>(hills).unwrap().preview_remakes(),
            scatter(t, trees).preview_remakes(),
        )
    };
    assert_eq!(counts(&tree), (1, 1));
    // The same view, then a pan inside the same steps: nothing.
    assert_eq!(preview_procgen(&mut tree, VIEW), 0);
    let nudged = Rect::new(VIEW.x + 3.0, VIEW.y, VIEW.w, VIEW.h);
    preview_procgen(&mut tree, nudged);
    assert_eq!(counts(&tree).1, 1, "a 3-pixel pan keeps the points");
    // A property the scatter does not read for its points: kept.
    set(&mut tree, trees, "z", Variant::Float(2.0));
    preview_procgen(&mut tree, nudged);
    assert_eq!(counts(&tree).1, 1);
    // A kind's radius: made again, once.
    let pine = tree.children(trees)[0];
    set(&mut tree, pine, "radius", Variant::Float(60.0));
    preview_procgen(&mut tree, nudged);
    preview_procgen(&mut tree, nudged);
    assert_eq!(counts(&tree).1, 2);
    // The ground's octaves: both made again.
    let before = counts(&tree);
    set(&mut tree, hills, "octaves", Variant::Int(5));
    preview_procgen(&mut tree, nudged);
    assert_eq!(counts(&tree), (before.0 + 1, before.1 + 1));
    // The seed: both again.
    let seed = tree.find(tree.root().unwrap(), "WorldSeed").unwrap();
    set(&mut tree, seed, "seed", Variant::Int(5));
    preview_procgen(&mut tree, nudged);
    assert_eq!(counts(&tree), (before.0 + 2, before.1 + 2));
    // A pan across a 256-pixel step: the scatter again.
    let far = Rect::new(VIEW.x + 300.0, VIEW.y, VIEW.w, VIEW.h);
    preview_procgen(&mut tree, far);
    assert_eq!(counts(&tree).1, before.1 + 3);
}

#[test]
fn a_huge_edit_view_is_cut_to_what_draws_quickly() {
    let (mut tree, hills, trees) = forest(4);
    set(&mut tree, trees, "follow_camera", Variant::Bool(true));
    set(&mut tree, hills, "follow_camera", Variant::Bool(true));
    let huge = Rect::new(-500_000.0, -500_000.0, 1_000_000.0, 1_000_000.0);
    preview_procgen(&mut tree, huge);
    let pts = scatter(&tree, trees).points();
    assert!(!pts.is_empty());
    assert!(
        pts.iter().all(|p| p.x.abs() <= 4096.0 + 256.0),
        "cut to 8192 px"
    );
}

#[test]
fn the_rule_overlay_tints_where_each_kind_may_stand_and_the_keep_outs() {
    let (mut tree, _, trees) = forest(4);
    set(&mut tree, trees, "preview", Variant::Bool(false));
    set(&mut tree, trees, "preview_rules", Variant::Bool(true));
    set(
        &mut tree,
        trees,
        "keep_out",
        Variant::Array(vec![Variant::Vec2(Vec2::new(100.0, 200.0))]),
    );
    preview_procgen(&mut tree, VIEW);
    let ground = tree.find(tree.root().unwrap(), "Hills").unwrap();
    set(&mut tree, ground, "preview", Variant::String("None".into()));
    let mut g = game(tree);
    g.draw();
    let tris = triangles(&g);
    assert_eq!(tris.len(), 1, "the overlay is one batch");
    let v = &tris[0];
    let red = v
        .iter()
        .filter(|v| v.color.r > 0.9 && v.color.g < 0.3)
        .count();
    let pine = v.iter().filter(|v| v.color.g == 0.5).count();
    let birch = v
        .iter()
        .filter(|v| v.color.r == 0.9 && v.color.g == 0.9)
        .count();
    assert!(red > 0 && pine > 0 && birch > 0, "{red} {pine} {birch}");
    // The keep-out is red across x 100..200 only.
    for p in v.iter().filter(|v| v.color.r > 0.9 && v.color.g < 0.3) {
        assert!((96.0..=204.0).contains(&p.pos.x), "{:?}", p.pos);
    }
}

#[test]
fn the_thumbnail_pictures_the_layer() {
    let (tree, hills, _) = forest(4);
    let layer = tree.get_as::<NoiseLayer>(hills).unwrap();
    let line = layer.thumbnail(WorldSeed(4), 64, 20);
    assert!(!line.field);
    assert_eq!(line.values.len(), 64);
    assert!(line.values.iter().all(|v| (0.0..=1.0).contains(v)));
    assert_ne!(line, layer.thumbnail(WorldSeed(5), 64, 20));
    let mut fog = layer.clone();
    fog.preview = NoisePreview::Field;
    let field = fog.thumbnail(WorldSeed(4), 32, 12);
    assert!(field.field);
    assert_eq!(field.values.len(), 32 * 12);
    let (lo, hi) = field
        .values
        .iter()
        .fold((1.0_f32, 0.0_f32), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(hi - lo > 0.2, "{lo}..{hi}");
}
