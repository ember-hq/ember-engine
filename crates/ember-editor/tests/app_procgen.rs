//! v0.5 G2 (ADR-121, "Editor previews") in the editor window, headless:
//! the procedural nodes preview in the edit view with the scene's
//! `WorldSeed`, the points there are the points a game shows for the same
//! view, nothing is made again while nothing it reads changes, a slider
//! dragged updates the preview each frame, the NoiseLayer has a
//! thumbnail and the WorldSeed a code with Copy, New seed and Use; the
//! file saves as it was.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::procgen::WorldSeed;
use ember_core::{MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::procgen_view::{NoiseThumbView, ProcgenView};
use ember_editor::app::{EditorApp, Inspector, PropRow, build_app_tree, panel};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, NoiseLayer, Scatter2D, SceneLoop, scatter_setup};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://procgen_preview",
    nodes: [
        (
            name: "Forest",
            class: "Node2D",
        ),
        (
            name: "WorldSeed",
            class: "WorldSeed",
            parent: ".",
            properties: {
                "seed": Int(2026),
            },
        ),
        (
            name: "Camera",
            class: "Camera2D",
            parent: ".",
            properties: {
                "position": Vec2(5000.0, 250.0),
            },
        ),
        (
            name: "Hills",
            class: "NoiseLayer",
            parent: ".",
            properties: {
                "amplitude": Float(60.0),
                "feature_size": Float(300.0),
                "offset": Float(250.0),
                "preview": String("Ground"),
                "stream": String("hills"),
            },
        ),
        (
            name: "Trees",
            class: "Scatter2D",
            parent: ".",
            properties: {
                "ground": String("../Hills"),
                "stream": String("trees"),
            },
        ),
        (
            name: "Pine",
            class: "ScatterKind",
            parent: "Trees",
            properties: {
                "age": Vec2(0.0, 150.0),
                "marker": String("Tree"),
                "radius": Float(40.0),
                "relief": Vec2(0.0, 1000000.0),
            },
        ),
        (
            name: "Birch",
            class: "ScatterKind",
            parent: "Trees",
            properties: {
                "age": Vec2(0.0, 70.0),
                "radius": Float(28.0),
            },
        ),
    ],
)
"#;

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "ember-editor-procgen-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("forest.escene"), SCENE).unwrap();
    let doc = Document::open_with(
        dir.join("forest.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut app = EditorApp::new(doc);
    app.viewport = Some(Vec2::new(640.0, 360.0));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 1100.0),
    );
    assert!(e.init());
    e.draw();
    idle(&mut e);
    (e, dir)
}

fn step(e: &mut Editor, input: Input) -> bool {
    e.set_input(input);
    let running = e.process(1.0 / 60.0);
    e.draw();
    running
}

fn idle(e: &mut Editor) -> bool {
    step(e, Input::default())
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as::<EditorApp>(root).unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn id(e: &Editor, path: &str) -> NodeId {
    app(e).doc.find(path).unwrap()
}

fn select(e: &mut Editor, path: &str) {
    let id = id(e, path);
    app_mut(e).select(Some(id));
    idle(e);
    idle(e);
}

fn inspector(e: &Editor) -> Inspector {
    panel::<Inspector>(&e.tree).unwrap().clone()
}

fn row(e: &Editor, key: &str) -> PropRow {
    inspector(e)
        .rows
        .iter()
        .find(|r| r.key == key)
        .cloned()
        .unwrap_or_else(|| panic!("no row {key}"))
}

fn trees(e: &Editor) -> &Scatter2D {
    app(e)
        .doc
        .tree()
        .get_as::<Scatter2D>(id(e, "Trees"))
        .unwrap()
}

fn hills(e: &Editor) -> &NoiseLayer {
    app(e)
        .doc
        .tree()
        .get_as::<NoiseLayer>(id(e, "Hills"))
        .unwrap()
}

fn set(e: &mut Editor, path: &str, key: &str, v: Variant) {
    let id = id(e, path);
    app_mut(e).doc.set_property(id, key, &v).unwrap();
    idle(e);
}

fn rect(e: &Editor, id: NodeId) -> Rect {
    let n = e.tree.get(id).unwrap().as_any();
    n.downcast_ref::<Button>()
        .map(|b| b.rect())
        .or_else(|| n.downcast_ref::<Label>().map(|p| p.rect()))
        .or_else(|| n.downcast_ref::<TextInput>().map(|p| p.rect()))
        .or_else(|| n.downcast_ref::<NoiseThumbView>().map(|p| p.rect()))
        .unwrap()
}

fn centre(e: &Editor, id: NodeId) -> Vec2 {
    let r = rect(e, id);
    Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn mouse(pos: Vec2, pressed: bool, down: bool, released: bool) -> Input {
    Input {
        mouse_pos: pos,
        mouse_left_pressed: pressed,
        mouse_left_down: down,
        mouse_left_released: released,
        ..Input::default()
    }
}

fn click(e: &mut Editor, id: NodeId) {
    let at = centre(e, id);
    step(e, mouse(at, true, true, false));
    step(e, mouse(at, false, false, true));
    idle(e);
}

fn type_enter(e: &mut Editor, field: NodeId, text: &str) {
    click(e, field);
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text(text);
    step(
        e,
        Input {
            keys_pressed: vec![Key::Enter],
            keys_down: vec![Key::Enter],
            ..Input::default()
        },
    );
    idle(e);
    idle(e);
}

fn seed_of(e: &Editor) -> i64 {
    let id = id(e, "WorldSeed");
    match app(e)
        .doc
        .properties(id)
        .unwrap()
        .into_iter()
        .find(|(k, _)| *k == "seed")
    {
        Some((_, Variant::Int(v))) => v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_edit_view_previews_with_the_scene_seed() {
    let (e, _dir) = editor();
    assert!(!app(&e).is_playing());
    assert_eq!(hills(&e).seed(), WorldSeed(2026));
    let tree = app(&e).doc.tree();
    let want = scatter_setup(tree, id(&e, "Trees"))
        .unwrap()
        .points((0.0, 0.0), (640.0, 360.0));
    assert!(want.len() > 8, "{}", want.len());
    assert_eq!(trees(&e).points(), &want[..]);
    for p in trees(&e).points() {
        assert_eq!(p.y, hills(&e).sample(p.x), "standing on the ground");
    }
}

#[test]
fn the_edit_view_shows_the_points_a_game_shows_for_the_same_view() {
    let (mut e, _dir) = editor();
    set(&mut e, "Trees", "follow_camera", Variant::Bool(true));
    set(&mut e, "Hills", "follow_camera", Variant::Bool(true));
    app_mut(&mut e).select(None);
    step(
        &mut e,
        Input {
            keys_pressed: vec![Key::F5],
            keys_down: vec![Key::F5],
            ..Input::default()
        },
    );
    assert!(app(&e).is_playing(), "{}", app(&e).status);
    for _ in 0..3 {
        idle(&mut e);
    }
    let play = app(&e).play_session().unwrap().tree();
    let played_id = play.find(play.root().unwrap(), "Trees").unwrap();
    let played = play
        .get_as::<Scatter2D>(played_id)
        .unwrap()
        .points()
        .to_vec();
    assert!(played.len() > 4, "{}", played.len());
    // The camera at (5000, 250) shows 4680..5320 × 70..430 of the
    // 640 × 360 canvas: the edit view over the same part of the world.
    let view = Rect::new(4680.0, 70.0, 640.0, 360.0);
    app_mut(&mut e).doc.preview_procgen(view);
    assert_eq!(trees(&e).points(), &played[..]);
}

#[test]
fn unchanged_settings_make_nothing_again() {
    let (mut e, _dir) = editor();
    let made = trees(&e).preview_remakes();
    let layer_made = hills(&e).preview_remakes();
    for _ in 0..5 {
        idle(&mut e);
    }
    assert_eq!(trees(&e).preview_remakes(), made);
    assert_eq!(hills(&e).preview_remakes(), layer_made);
    // Its z: not read for the points.
    set(&mut e, "Trees", "z", Variant::Float(3.0));
    assert_eq!(trees(&e).preview_remakes(), made);
    // A kind's radius: once, and kept after.
    set(&mut e, "Trees/Pine", "radius", Variant::Float(60.0));
    idle(&mut e);
    assert_eq!(trees(&e).preview_remakes(), made + 1);
    // The seed: the ground and the trees.
    set(&mut e, "WorldSeed", "seed", Variant::Int(7));
    assert_eq!(hills(&e).seed(), WorldSeed(7));
    assert_eq!(trees(&e).preview_remakes(), made + 2);
    assert_eq!(hills(&e).preview_remakes(), layer_made + 1);
    // Undo puts the old world back.
    app_mut(&mut e).doc.undo().unwrap();
    idle(&mut e);
    assert_eq!(hills(&e).seed(), WorldSeed(2026));
}

/// Drag the label of `key`'s row by `dx` a frame for `frames` frames;
/// returns the trees' points and remakes after each frame, and the
/// slowest preview.
fn drag_row(
    e: &mut Editor,
    key: &str,
    dx: f32,
    frames: usize,
) -> (Vec<(Vec<ember_core::procgen::Point>, u64)>, f32) {
    let label = row(e, key).label;
    let from = centre(e, label);
    step(e, mouse(from, true, true, false));
    let mut seen = Vec::new();
    let mut worst = 0.0_f32;
    for i in 1..=frames {
        let at = from + Vec2::new(i as f32 * dx, 0.0);
        step(e, mouse(at, false, true, false));
        worst = worst.max(app(e).procgen_ms);
        seen.push((trees(e).points().to_vec(), trees(e).preview_remakes()));
    }
    let end = from + Vec2::new(frames as f32 * dx, 0.0);
    step(e, mouse(end, false, false, true));
    idle(e);
    (seen, worst)
}

#[test]
fn dragging_a_slider_updates_the_preview_each_frame() {
    let (mut e, _dir) = editor();
    // Every chunk in its own frame, however busy the machine is: the
    // remakes are counted below.
    app_mut(&mut e).doc.procgen_budget = std::time::Duration::from_secs(60);
    // A kind's radius: the points are made again every frame of the drag.
    select(&mut e, "Trees/Pine");
    let made = trees(&e).preview_remakes();
    let undo = app(&e).doc.undo_stack().len();
    let (seen, worst_radius) = drag_row(&mut e, "radius", 30.0, 6);
    // The inspector asks in one frame, the editor applies it the next.
    let remakes: Vec<u64> = seen.iter().map(|(_, m)| *m).collect();
    assert_eq!(remakes, (0..6).map(|i| made + i).collect::<Vec<_>>());
    assert_eq!(trees(&e).preview_remakes(), made + 6);
    assert_eq!(app(&e).doc.undo_stack().len(), undo + 1, "one undo step");
    // The ground's amplitude: the trees stand on new hills every frame.
    select(&mut e, "Hills");
    let before = trees(&e).points().to_vec();
    let (seen, worst_ground) = drag_row(&mut e, "amplitude", 20.0, 6);
    let mut last = before;
    for (points, _) in &seen[1..] {
        assert_ne!(points, &last, "the points followed the drag");
        last = points.clone();
    }
    let worst = worst_radius.max(worst_ground);
    eprintln!(
        "slowest preview while dragging: radius {worst_radius:.3} ms, amplitude {worst_ground:.3} ms"
    );
    if !cfg!(debug_assertions) {
        assert!(worst < 8.0, "{worst} ms");
    }
}

#[test]
fn a_noise_layer_shows_a_thumbnail_that_follows_its_settings() {
    let (mut e, _dir) = editor();
    select(&mut e, "Hills");
    let i = inspector(&e);
    let thumb_id = i.thumb.expect("a thumbnail");
    let thumb = |e: &Editor| {
        e.tree
            .get_as::<NoiseThumbView>(thumb_id)
            .unwrap()
            .thumb
            .clone()
    };
    let first = thumb(&e);
    assert!(!first.field);
    assert!(first.values.len() > 32);
    assert!(rect(&e, thumb_id).w > 100.0, "{:?}", rect(&e, thumb_id));
    // Octaves typed in change it in place: the same node.
    let field = row(&e, "octaves").fields()[0];
    type_enter(&mut e, field, "6");
    assert_eq!(
        app(&e)
            .doc
            .property_text(id(&e, "Hills"), "octaves")
            .unwrap(),
        "6"
    );
    assert_eq!(inspector(&e).thumb, Some(thumb_id));
    assert_ne!(thumb(&e), first);
    // A field preview pictures the 2D values.
    set(&mut e, "Hills", "preview", Variant::String("Field".into()));
    select(&mut e, "Trees");
    select(&mut e, "Hills");
    let t = inspector(&e).thumb.unwrap();
    assert!(e.tree.get_as::<NoiseThumbView>(t).unwrap().thumb.field);
}

#[test]
fn the_world_seed_has_a_code_copy_new_seed_and_use() {
    let (mut e, _dir) = editor();
    select(&mut e, "WorldSeed");
    let i = inspector(&e);
    let code = WorldSeed(2026).code();
    let label = i.seed_label.expect("the code");
    assert_eq!(e.tree.get_as::<Label>(label).unwrap().text, code);
    assert_eq!(
        i.shown.procgen,
        Some(ProcgenView::Seed {
            seed: 2026,
            code: code.clone()
        })
    );
    // Copy says so.
    use ember_editor::app::inspector::Action;
    let copy = i.action_button(&Action::CopySeed).unwrap();
    click(&mut e, copy);
    assert!(app(&e).status.contains(&code), "{}", app(&e).status);
    // New seed: another world, one undo step.
    let undo = app(&e).doc.undo_stack().len();
    let new = inspector(&e).action_button(&Action::NewSeed).unwrap();
    click(&mut e, new);
    let seed = seed_of(&e);
    assert_ne!(seed, 2026);
    assert_eq!(app(&e).doc.undo_stack().len(), undo + 1);
    assert_eq!(hills(&e).seed(), WorldSeed(seed as u32));
    let label = inspector(&e).seed_label.unwrap();
    assert_eq!(
        e.tree.get_as::<Label>(label).unwrap().text,
        WorldSeed(seed as u32).code()
    );
    // A code typed and Use: that world.
    let field = inspector(&e).seed_field.unwrap();
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text(code.to_lowercase());
    let use_b = inspector(&e).action_button(&Action::UseSeedText).unwrap();
    click(&mut e, use_b);
    assert_eq!(seed_of(&e), 2026);
    // Any word makes a seed too.
    let field = inspector(&e).seed_field.unwrap();
    click(&mut e, field);
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text("pines");
    step(
        &mut e,
        Input {
            keys_pressed: vec![Key::Enter],
            keys_down: vec![Key::Enter],
            ..Input::default()
        },
    );
    idle(&mut e);
    assert_eq!(seed_of(&e), i64::from(WorldSeed::from_text("pines").0));
}

#[test]
fn previews_leave_the_file_as_it_was() {
    let (mut e, dir) = editor();
    for _ in 0..3 {
        idle(&mut e);
    }
    select(&mut e, "Hills");
    select(&mut e, "WorldSeed");
    assert!(!app(&e).doc.is_dirty());
    app_mut(&mut e).doc.save().unwrap();
    let saved = std::fs::read_to_string(dir.join("forest.escene")).unwrap();
    assert_eq!(saved, SCENE);
}
