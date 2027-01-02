//! A `NavMap2D` in the editor (ADR-165): its corners, and its free places
//! over the scene and over the running game.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::gizmo::{self, Drag, Handle, Mode};
use ember_editor::app::{EditorApp, build_app_tree, preview, style};
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_servers::{Camera2d, MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;

type Editor = SceneLoop<MockRenderer, MockAudio>;

/// A map in a turned and moved parent's place, and one with an outline.
const SCENE: &str = r#"(format: 1, uid: "uid://nav", nodes: [
    (name: "Root", class: "Node2D", script: "main.luau"),
    (name: "Floor", class: "TileMap", parent: "."),
    (name: "Room", class: "Node2D", parent: ".", properties: {"position": Vec2(10.0, 20.0)}),
    (name: "Nav", class: "NavMap2D", parent: "Room", properties: {"size": Vec2(200.0, 100.0), "cell_size": Float(10.0), "agent_radius": Float(5.0)}),
    (name: "Yard", class: "NavMap2D", parent: ".", properties: {
        "position": Vec2(300.0, 0.0), "mode": String("Mesh"),
        "outline": Array([Vec2(0.0, 0.0), Vec2(100.0, 0.0), Vec2(50.0, 80.0)]),
    }),
    (name: "Wall", class: "StaticBody2D", parent: ".", properties: {"position": Vec2(110.0, 70.0)}),
    (name: "Shape", class: "CollisionShape2D", parent: "Wall", properties: {"size": Vec2(10.0, 60.0)}),
    (name: "Guard", class: "Node2D", parent: ".", properties: {"position": Vec2(30.0, 70.0)}),
    (name: "Agent", class: "NavAgent2D", parent: "Guard"),
])"#;

const SCRIPT: &str = "function ready(self)
  self:get_node(\"Guard/Agent\"):go_to(vec2(190, 70))
end
";

fn game(scene: &str) -> (Document, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ember-nav-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.escene"), scene).unwrap();
    std::fs::write(dir.join("main.luau"), SCRIPT).unwrap();
    let project = r#"(format: 1, name: "Nav", slug: "nav", window: (width: 320, height: 180), main_scene: "main.escene")"#;
    std::fs::write(dir.join("game.eproject"), project).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let assets = AssetServer::new(&dir).unwrap();
    let doc = Document::open_with(dir.join("main.escene"), Arc::new(classes), assets).unwrap();
    (doc, dir)
}

#[test]
fn a_maps_corners_are_dragged_in_one_step_each() {
    let (mut doc, dir) = game(SCENE);
    let camera = Camera2d::IDENTITY;
    let id = doc.find("Room/Nav").unwrap();
    let v = Vec2::new;
    let was = ("0.0, 0.0".to_string(), "200.0, 100.0".to_string());
    let text = |doc: &Document| {
        let of = |key| doc.property_text(id, key).unwrap();
        (of("position"), of("size"))
    };
    assert_eq!(text(&doc), was);
    // Each corner, where to, and the place and size it gives.
    for (i, from, to, place, size) in [
        (
            0,
            v(10.0, 20.0),
            v(30.4, 10.0),
            "20.0, -10.0",
            "180.0, 110.0",
        ),
        (
            1,
            v(210.0, 20.0),
            v(250.0, 40.0),
            "0.0, 20.0",
            "240.0, 80.0",
        ),
        (
            2,
            v(210.0, 120.0),
            v(110.0, 220.0),
            "0.0, 0.0",
            "100.0, 200.0",
        ),
        // Past the other side it stays a map.
        (3, v(10.0, 120.0), v(900.0, 0.0), "199.0, 0.0", "1.0, 1.0"),
    ] {
        let hit = gizmo::hit(&doc, id, Mode::Scale, &camera, from);
        assert_eq!(hit, Some(Handle::Point(i)));
        let steps = doc.undo_stack().len();
        let mut drag = Drag::new(&doc, Handle::Point(i), Mode::Move, &[id], &camera, from);
        for part in [0.3, 0.7, 1.0] {
            drag.update(&mut doc, &camera, from.lerp(to, part), false, 0.0);
        }
        doc.end_gesture();
        assert_eq!(
            text(&doc),
            (place.to_string(), size.to_string()),
            "corner {i}"
        );
        assert_eq!(drag.done_text(), "Resized");
        assert_eq!(doc.undo_stack().len(), steps + 1);
        doc.undo().unwrap();
        assert_eq!(text(&doc), was);
    }
    let yard = doc.find("Yard").unwrap();
    let tip = v(350.0, 80.0);
    assert_eq!(
        gizmo::hit(&doc, yard, Mode::Scale, &camera, tip),
        Some(Handle::Point(2))
    );
    let mut drag = Drag::new(&doc, Handle::Point(2), Mode::Move, &[yard], &camera, tip);
    drag.update(&mut doc, &camera, v(343.0, 118.0), true, 10.0);
    doc.end_gesture();
    assert_eq!(drag.done_text(), "Moved the point");
    let said = drag.readout.unwrap().text;
    assert_eq!(said, "Point 3: 40, 120", "on the grid");
    std::fs::remove_dir_all(dir).unwrap();
}

fn editor(scene: &str) -> (Editor, PathBuf) {
    let (doc, dir) = game(scene);
    let mut app = EditorApp::new(doc).with_project(dir.clone(), "Nav".into());
    app.viewport = Some(Vec2::new(320.0, 180.0));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    settle(&mut e);
    (e, dir)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.physics_process(1.0 / 60.0);
    e.process(1.0 / 60.0);
    e.rendering_mut().clear_calls();
    e.draw();
}

fn settle(e: &mut Editor) {
    (0..3).for_each(|_| step(e, Input::default()));
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let id = e.tree.find(e.tree.root().unwrap(), "").unwrap_or_default();
    let found = e.tree.iter().find(|(_, n)| n.as_any().is::<EditorApp>());
    let id = found.map_or(id, |(id, _)| id);
    e.tree.get_as_mut(id).unwrap()
}

/// The tinted places a frame draws, in the scene.
fn places(e: &mut Editor) -> Vec<Rect> {
    let tint = style::palette().accent_alpha(0.16);
    e.rendering_mut().clear_calls();
    e.draw();
    let calls = e.rendering().calls();
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { rect, color, .. } if *color == tint => Some(*rect),
            _ => None,
        })
        .collect()
}

#[test]
fn a_selected_map_shows_where_one_can_walk() {
    let (mut e, dir) = editor(SCENE);
    assert!(places(&mut e).is_empty());
    let nav = app_mut(&mut e).doc.find("Room/Nav").unwrap();
    app_mut(&mut e).select(Some(nav));
    settle(&mut e);
    let inside = |list: &[Rect], x: f32, y: f32| list.iter().any(|r| r.contains(Vec2::new(x, y)));
    let before = places(&mut e);
    assert!(inside(&before, 20.0, 70.0) && inside(&before, 200.0, 70.0));
    assert!(!inside(&before, 110.0, 70.0), "the wall is not free");
    // The wall moves, and with it what is free.
    let app = app_mut(&mut e);
    let wall = app.doc.find("Wall").unwrap();
    app.doc
        .set_property_text(wall, "position", "60.0, 70.0")
        .unwrap();
    settle(&mut e);
    let after = places(&mut e);
    assert!(inside(&after, 110.0, 70.0) && !inside(&after, 60.0, 70.0));
    // The scene itself was not touched.
    assert_eq!(app_mut(&mut e).doc.undo_stack().len(), 1);
    app_mut(&mut e).select(None);
    settle(&mut e);
    assert!(places(&mut e).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A map of a million cells: what is drawn is what is seen.
#[test]
fn a_large_map_draws_what_is_seen() {
    let mut scene = SCENE.replace("Vec2(200.0, 100.0)", "Vec2(10000.0, 10000.0)");
    let mut more = String::new();
    for i in 0..900 {
        let (x, y) = (i % 30 * 330 + 40, i / 30 * 330 + 40);
        more += &format!(
            r#"(name: "W{i}", class: "StaticBody2D", parent: ".", properties: {{"position": Vec2({x}.0, {y}.0)}}),
            (name: "Shape", class: "CollisionShape2D", parent: "W{i}", properties: {{"size": Vec2(60.0, 60.0)}}),"#
        );
    }
    scene.truncate(scene.len() - 2);
    let (mut e, dir) = editor(&format!("{scene}{more}])"));
    let nav = app_mut(&mut e).doc.find("Room/Nav").unwrap();
    app_mut(&mut e).select(Some(nav));
    settle(&mut e);
    (0..60).for_each(|_| step(&mut e, Input::default()));
    let near = places(&mut e).len();
    assert!(near > 3 && near < 200, "{near}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_map_is_picked_after_the_floor() {
    let (e, dir) = editor(SCENE);
    let app = e
        .tree
        .iter()
        .find_map(|(_, n)| n.as_any().downcast_ref::<EditorApp>());
    let app = app.unwrap();
    let at = |x: f32, y: f32| {
        let camera = ember_editor::app::preview_camera(app.viewport, &app.layout);
        let id = preview::pick(
            &app.doc,
            app.viewport,
            &app.layout,
            camera.world_to_screen(Vec2::new(x, y)),
        );
        id.map(|id| app.doc.tree().get(id).unwrap().name().to_string())
    };
    assert_eq!(at(110.0, 70.0).as_deref(), Some("Shape"));
    assert_eq!(at(180.0, 100.0).as_deref(), Some("Nav"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shapes_shows_maps_ways_and_agents() {
    let (mut e, dir) = editor(SCENE);
    let press = Input {
        keys_pressed: vec![Key::F6],
        keys_down: vec![Key::F6],
        ..Input::default()
    };
    step(&mut e, press);
    settle(&mut e);
    assert!(app_mut(&mut e).is_playing());
    let colour = style::palette().gizmo_point;
    let seen = |e: &mut Editor| {
        let free = places(e).len();
        let (mut lines, mut rings) = (0, 0);
        for c in e.rendering().calls() {
            match c {
                RecordedCall::DrawLine { color, .. } => lines += usize::from(*color == colour),
                RecordedCall::DrawCircleOutline { color, .. } => {
                    rings += usize::from(*color == colour);
                }
                _ => {}
            }
        }
        (free, lines, rings)
    };
    assert_eq!(seen(&mut e), (0, 0, 0));
    app_mut(&mut e).set_show_shapes(true);
    settle(&mut e);
    let (free, lines, rings) = seen(&mut e);
    assert!(free > 2 && lines >= 2, "{free} {lines}");
    assert_eq!(rings, 1);
    std::fs::remove_dir_all(dir).unwrap();
}
