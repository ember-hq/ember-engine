//! Bones in the editor (ADR-156), driven as a person does: turning and
//! shaping them in the view, drawing new ones, and the rest pose.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::{EditorApp, EditorCommand, build_app_tree, preview_camera};
use ember_editor::scripting::Workspace;
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_script::editor::run;
use ember_servers::{MockAudio, MockRenderer};
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const LEVEL: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Hero", class: "Skeleton2D", parent: "."),
        (name: "Arm", class: "Bone2D", parent: "Hero", properties: { "length": Float(80.0) }),
    ],
)"#;

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-bones-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("level.escene"), LEVEL).unwrap();
    std::fs::write(
        dir.join("game.eproject"),
        r#"(format: 1, name: "Bones", slug: "bones", main_scene: "level.escene",
            logical_size: (640.0, 360.0))"#,
    )
    .unwrap();
    let doc = Document::open_with(
        dir.join("level.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut editor = EditorApp::new(doc);
    editor.scene_root = Some(dir.clone());
    let mut e = SceneLoop::new(
        build_app_tree(editor),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 800.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    (e, dir)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn settle(e: &mut Editor) {
    for _ in 0..3 {
        step(e, Input::default());
    }
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn key(k: Key) -> Input {
    Input {
        keys_down: vec![k],
        keys_pressed: vec![k],
        ..Input::default()
    }
}

fn command(e: &mut Editor, c: EditorCommand) {
    app_mut(e).request(c);
    settle(e);
}

/// The window point of scene point `world`.
fn at(e: &Editor, world: Vec2) -> Vec2 {
    preview_camera(app(e).viewport, &app(e).layout).world_to_screen(world)
}

fn drag(e: &mut Editor, from: Vec2, to: Vec2, held: &[Key]) {
    let mouse = |pos, pressed, down, released| Input {
        mouse_pos: pos,
        mouse_left_pressed: pressed,
        mouse_left_down: down,
        mouse_left_released: released,
        keys_down: held.to_vec(),
        ..Input::default()
    };
    step(e, mouse(from, true, true, false));
    for t in [0.5, 1.0] {
        step(e, mouse(from.lerp(to, t), false, true, false));
    }
    step(e, mouse(to, false, false, true));
    settle(e);
}

fn id(e: &Editor, path: &str) -> NodeId {
    app(e).doc.find(path).unwrap()
}

fn number(e: &Editor, path: &str, key: &str) -> f64 {
    let doc = &app(e).doc;
    match doc.tree().get(id(e, path)).unwrap().get_property(key) {
        Some(Variant::Float(f)) => f,
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
fn a_bone_is_turned_by_its_shaft_and_shaped_by_its_tip() {
    let (mut e, _) = editor();
    // A press on the shaft selects it and turns it.
    let (from, to) = (at(&e, Vec2::new(40.0, 0.0)), at(&e, Vec2::new(30.0, 30.0)));
    drag(&mut e, from, to, &[]);
    assert_eq!(app(&e).selected, Some(id(&e, "Hero/Arm")));
    let eighth = std::f64::consts::FRAC_PI_4;
    assert!((number(&e, "Hero/Arm", "rotation") - eighth).abs() < 0.02);
    assert_eq!(number(&e, "Hero/Arm", "length"), 80.0);
    // (Well clear of the floating tool strip on the view's left.)
    // The tip aims it and sets its length.
    let (from, to) = (
        at(&e, Vec2::from_angle(std::f32::consts::FRAC_PI_4) * 80.0),
        at(&e, Vec2::new(120.0, 0.0)),
    );
    drag(&mut e, from, to, &[]);
    assert!(number(&e, "Hero/Arm", "rotation").abs() < 0.02);
    assert!((number(&e, "Hero/Arm", "length") - 120.0).abs() <= 1.0);
    command(&mut e, EditorCommand::Undo);
    assert_eq!(number(&e, "Hero/Arm", "length"), 80.0);
}

#[test]
fn a_new_bone_is_drawn_from_a_tip_in_one_step() {
    let (mut e, _) = editor();
    let arm = id(&e, "Hero/Arm");
    app_mut(&mut e).select(Some(arm));
    settle(&mut e);
    let steps = app(&e).doc.undo_stack().len();
    let (from, to) = (at(&e, Vec2::new(80.0, 0.0)), at(&e, Vec2::new(80.0, 60.0)));
    drag(&mut e, from, to, &[Key::LeftControl]);
    let hand = "Hero/Arm/Bone2D";
    assert_eq!(app(&e).selected, Some(id(&e, hand)));
    assert!((number(&e, hand, "length") - 60.0).abs() <= 1.0);
    let quarter = std::f64::consts::FRAC_PI_2;
    assert!((number(&e, hand, "rotation") - quarter).abs() < 0.02);
    assert_eq!(
        number(&e, hand, "rest_rotation"),
        number(&e, hand, "rotation")
    );
    assert_eq!(app(&e).doc.undo_stack().len(), steps + 1);
    command(&mut e, EditorCommand::Undo);
    assert!(app(&e).doc.find(hand).is_none());
    // A press without a drag makes nothing.
    let arm = id(&e, "Hero/Arm");
    app_mut(&mut e).select(Some(arm));
    settle(&mut e);
    drag(&mut e, from, from, &[Key::LeftControl]);
    assert!(app(&e).doc.find(hand).is_none());
}

#[test]
fn the_rest_pose_is_kept_and_gone_back_to() {
    let (mut e, _) = editor();
    let hero = id(&e, "Hero");
    app_mut(&mut e).select(Some(hero));
    command(&mut e, EditorCommand::SetRestPose);
    let (from, to) = (at(&e, Vec2::new(70.0, 0.0)), at(&e, Vec2::new(0.0, 70.0)));
    drag(&mut e, from, to, &[]);
    assert!(number(&e, "Hero/Arm", "rotation") > 1.0);
    let hero = id(&e, "Hero");
    app_mut(&mut e).select(Some(hero));
    command(&mut e, EditorCommand::ResetPose);
    assert_eq!(number(&e, "Hero/Arm", "rotation"), 0.0);
}

#[test]
fn a_script_keeps_and_resets_the_rest_pose() {
    let (e, dir) = editor();
    drop(e);
    let mut ws = Workspace::new(&dir, ember_scene::builtin_classes()).unwrap();
    let mut out = Vec::new();
    let mut print = |l: &str| out.push(l.to_string());
    let source = r#"
        editor.open("level.escene")
        print(editor.set_rest("Hero"))
        editor.set("Hero/Arm", "rotation", 1)
        print(editor.reset_pose("."), editor.get("Hero/Arm", "rotation"))
        "#;
    run("edit.luau", source, &mut ws, &mut print)
        .map_err(|e| e.message)
        .unwrap();
    assert_eq!(out, ["1", "1\t0"]);
}

#[test]
fn a_reach_is_dragged_in_the_view_without_changing_the_pose() {
    let (mut e, _) = editor();
    let root = app(&e).doc.root();
    let doc = &mut app_mut(&mut e).doc;
    let reach = doc.add_node(root, "Reach2D").unwrap();
    doc.set_property(reach, "bone", &Variant::String("../Hero/Arm".into()))
        .unwrap();
    doc.set_property(reach, "position", &Variant::Vec2(Vec2::new(60.0, 60.0)))
        .unwrap();
    settle(&mut e);
    // The arm points at it, and the scene still holds its own pose.
    let eighth = std::f64::consts::FRAC_PI_4;
    assert!((number(&e, "Hero/Arm", "rotation") - eighth).abs() < 0.01);
    let (from, to) = (at(&e, Vec2::new(60.0, 60.0)), at(&e, Vec2::new(90.0, 0.0)));
    drag(&mut e, from, to, &[]);
    assert_eq!(app(&e).selected, Some(id(&e, "Reach2D")));
    assert!(number(&e, "Hero/Arm", "rotation").abs() < 0.02);
    app_mut(&mut e).doc.end_preview();
    assert_eq!(number(&e, "Hero/Arm", "rotation"), 0.0);
}

#[test]
fn a_skin_is_saved_from_the_parts_and_worn() {
    let (e, dir) = editor();
    drop(e);
    for file in ["knight.png", "plain.png"] {
        std::fs::write(dir.join(file), b"not read here").unwrap();
    }
    let mut ws = Workspace::new(&dir, ember_scene::builtin_classes()).unwrap();
    let mut out = Vec::new();
    let mut print = |l: &str| out.push(l.to_string());
    let source = r#"
        editor.open("level.escene")
        editor.add("Sprite", { parent = "Hero/Arm", name = "Art" })
        editor.set("Hero/Arm/Art", "texture", "knight.png")
        print(editor.save_skin("Hero", "knight"))
        editor.set("Hero/Arm/Art", "texture", "plain.png")
        editor.set("Hero", "skin", "")
        editor.save()
        "#;
    run("edit.luau", source, &mut ws, &mut print)
        .map_err(|e| e.message)
        .unwrap();
    assert_eq!(out, ["1"]);
    let text = std::fs::read_to_string(dir.join("hero.eskin")).unwrap();
    assert!(text.contains("knight.png"), "{text}");

    // The view shows the skin it wears; the scene keeps its own picture.
    let doc = Document::open_with(
        dir.join("level.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut app_state = EditorApp::new(doc);
    app_state.scene_root = Some(dir.clone());
    let mut e = SceneLoop::new(
        build_app_tree(app_state),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 800.0),
    );
    assert!(e.init());
    settle(&mut e);
    let worn = |e: &Editor| {
        let doc = &app(e).doc;
        let art = doc.find("Hero/Arm/Art").unwrap();
        doc.tree().get(art).unwrap().get_property("texture")
    };
    assert_eq!(worn(&e), Some(Variant::String("plain.png".into())));
    let hero = id(&e, "Hero");
    app_mut(&mut e)
        .doc
        .set_property(hero, "skin", &Variant::String("knight".into()))
        .unwrap();
    settle(&mut e);
    assert_eq!(worn(&e), Some(Variant::String("knight.png".into())));
    app_mut(&mut e).doc.end_preview();
    assert_eq!(worn(&e), Some(Variant::String("plain.png".into())));
}

/// A white 80×16 picture with a clear end, as a PNG.
fn strip_png(path: &std::path::Path) {
    let mut bytes = Vec::new();
    for _ in 0..16 {
        for x in 0..80 {
            bytes.extend([255, 255, 255, if x < 72 { 255 } else { 0 }]);
        }
    }
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 80, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&bytes)
        .unwrap();
}

#[test]
fn a_sprite_becomes_a_mesh_that_bends_and_is_painted() {
    let (mut e, dir) = editor();
    strip_png(&dir.join("strip.png"));
    let hero = id(&e, "Hero");
    let arm = id(&e, "Hero/Arm");
    let doc = &mut app_mut(&mut e).doc;
    let hand = doc.add_node(arm, "Bone2D").unwrap();
    doc.rename_node(hand, "Hand").unwrap();
    doc.set_property(hand, "position", &Variant::Vec2(Vec2::new(40.0, 0.0)))
        .unwrap();
    doc.set_property(hand, "length", &Variant::Float(32.0))
        .unwrap();
    doc.set_property(arm, "length", &Variant::Float(40.0))
        .unwrap();
    let art = doc.add_node(hero, "Sprite").unwrap();
    doc.rename_node(art, "Art").unwrap();
    doc.set_property(art, "texture", &Variant::String("strip.png".into()))
        .unwrap();
    doc.set_property(art, "position", &Variant::Vec2(Vec2::new(40.0, 0.0)))
        .unwrap();
    app_mut(&mut e).select(Some(art));
    let steps = app(&e).doc.undo_stack().len();
    command(&mut e, EditorCommand::MakeMesh);
    let mesh = id(&e, "Hero/Art");
    assert_eq!(app(&e).selected, Some(mesh), "{}", app(&e).status);
    assert_eq!(app(&e).doc.undo_stack().len(), steps + 1);
    let read = |e: &Editor| app(e).doc.read_mesh(id(e, "Hero/Art")).unwrap().1;
    let data = read(&e);
    assert_eq!(data.bones, ["Arm", "Arm/Hand"]);
    // The clear end has no corner past the last solid cell.
    assert!(data.vertices.iter().all(|v| v.0 <= 75.0));
    let drawn = e.rendering().meshes().last().expect("a mesh drawn").clone();
    assert_eq!(drawn.vertices.len(), data.vertices.len());

    // Turning the hand bends what is drawn.
    let hand = id(&e, "Hero/Arm/Hand");
    app_mut(&mut e)
        .doc
        .set_property(hand, "rotation", &Variant::Float(1.0))
        .unwrap();
    settle(&mut e);
    let bent = e.rendering().meshes().last().unwrap().clone();
    assert_ne!(bent.vertices, drawn.vertices);

    // Painting the arm's hold over the hand's end, then taking it back.
    // (The view's left edge is under the floating tool strip.)
    app_mut(&mut e).select(Some(mesh));
    command(&mut e, EditorCommand::PaintWeights);
    step(&mut e, key(Key::Tab));
    assert!(app(&e).status.starts_with("Painting Arm/Hand"));
    settle(&mut e);
    step(&mut e, key(Key::Tab));
    settle(&mut e);
    let hold = |data: &ember_scene::MeshFile| {
        let corner = data.vertices.iter().position(|&v| v == (60.0, 0.0));
        data.weight(corner.unwrap(), 0)
    };
    let before = hold(&read(&e));
    let (from, to) = (at(&e, Vec2::new(60.0, -8.0)), at(&e, Vec2::new(62.0, -8.0)));
    drag(&mut e, from, to, &[]);
    assert!(
        hold(&read(&e)) > before + 0.05,
        "{before} {}",
        app(&e).status
    );
    command(&mut e, EditorCommand::Undo);
    assert_eq!(hold(&read(&e)), before);
    step(&mut e, key(Key::Escape));
    command(&mut e, EditorCommand::Undo);
    assert_eq!(app(&e).status, "Undone");
}
