//! The Timeline tab (ADR-155), driven as a person does: keys on lanes,
//! the playhead in the scene view, undo, and changes made elsewhere.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::{
    BottomTab, DockPlace, EditorApp, EditorCommand, Inspector, Lanes, TimelineCommand,
    TimelinePanel, build_app_tree, panel, preview_camera,
};
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_scene::animation::{AnimationFile, KeyEase, Track};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const LEVEL: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Door", class: "Node2D", parent: "."),
        (name: "Anim", class: "AnimationPlayer", parent: ".",
         properties: { "file": String("door.eanim") }),
    ],
)"#;

const DOOR: &str = r#"// The front door.
(format: 1, animations: {"open": (length: 1.0, tracks: [
    Value(node: "Door", property: "position", keys: [
        (at: 0.0, value: Vec2(0.0, 0.0)), (at: 1.0, value: Vec2(100.0, 0.0)),
    ]),
])})
"#;

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-timeline-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("level.escene"), LEVEL).unwrap();
    std::fs::write(dir.join("door.eanim"), DOOR).unwrap();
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
    let player = app(&e).doc.find("Anim").unwrap();
    app_mut(&mut e).selected = Some(player);
    command(
        &mut e,
        EditorCommand::OpenDock(DockPlace::Bottom(BottomTab::Timeline)),
    );
    (e, dir)
}
fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn idle(e: &mut Editor) {
    step(e, Input::default());
}

fn settle(e: &mut Editor) {
    for _ in 0..3 {
        idle(e);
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

fn command(e: &mut Editor, c: EditorCommand) {
    app_mut(e).request(c);
    settle(e);
}

fn click_at(e: &mut Editor, pos: glam::Vec2) {
    for (pressed, down, released) in [(true, true, false), (false, false, true)] {
        step(
            e,
            Input {
                mouse_pos: pos,
                mouse_left_pressed: pressed,
                mouse_left_down: down,
                mouse_left_released: released,
                ..Input::default()
            },
        );
    }
    settle(e);
}

fn centre(r: Rect) -> glam::Vec2 {
    glam::Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(e: &mut Editor, id: ember_scene::NodeId) {
    let r = e.tree.get_as::<Button>(id).unwrap().rect();
    assert!(r.w > 0.0, "laid out");
    click_at(e, centre(r));
}
fn timeline(e: &Editor) -> TimelinePanel {
    panel::<TimelinePanel>(&e.tree).unwrap().clone()
}

fn lanes(e: &Editor) -> Lanes {
    e.tree.get_as::<Lanes>(timeline(e).lanes).unwrap().clone()
}

fn ask(e: &mut Editor, c: TimelineCommand) {
    command(e, EditorCommand::Timeline(c));
}

fn file(dir: &std::path::Path) -> AnimationFile {
    AnimationFile::from_ron(&std::fs::read_to_string(dir.join("door.eanim")).unwrap()).unwrap()
}

fn times(dir: &std::path::Path, lane: usize) -> Vec<f32> {
    file(dir).animations["open"].tracks[lane].times()
}

fn door_x(e: &Editor) -> f32 {
    let doc = &app(e).doc;
    let door = doc.tree().get(doc.find("Door").unwrap()).unwrap();
    match door.get_property("position") {
        Some(Variant::Vec2(v)) => v.x,
        other => panic!("{other:?}"),
    }
}

fn drag(e: &mut Editor, from: glam::Vec2, to: glam::Vec2) {
    let at = |e: &mut Editor, pos, pressed, down, released| {
        step(
            e,
            Input {
                mouse_pos: pos,
                mouse_left_pressed: pressed,
                mouse_left_down: down,
                mouse_left_released: released,
                ..Input::default()
            },
        )
    };
    at(e, from, true, true, false);
    at(e, from.lerp(to, 0.5), false, true, false);
    at(e, to, false, true, false);
    at(e, to, false, false, true);
    settle(e);
}

fn keys(e: &mut Editor, held: &[Key], pressed: Key) {
    let mut down = held.to_vec();
    down.push(pressed);
    step(
        e,
        Input {
            keys_down: down.into_iter().collect(),
            keys_pressed: [pressed].into_iter().collect(),
            ..Input::default()
        },
    );
    settle(e);
}

#[test]
fn keys_are_dragged_added_and_taken_away_on_the_lanes() {
    let (mut e, dir) = editor();
    let l = lanes(&e);
    assert!(l.rect().w > 400.0, "laid out: {:?}", l.rect());
    let y = l.lane_y(0);
    // The last key, dragged to the middle.
    let from = glam::Vec2::new(l.x_of(1.0), y);
    drag(&mut e, from, glam::Vec2::new(l.x_of(0.5), y));
    assert_eq!(times(&dir, 0), [0.0, 0.5]);
    // The panel has the keys: Delete takes the key, not the player.
    keys(&mut e, &[], Key::Delete);
    assert_eq!(times(&dir, 0), [0.0]);
    assert!(app(&e).doc.find("Anim").is_some());
    keys(&mut e, &[Key::LeftControl], Key::Z);
    assert_eq!(times(&dir, 0), [0.0, 0.5]);
    ask(&mut e, TimelineCommand::AddAt(0, 0.25));
    assert_eq!(times(&dir, 0), [0.0, 0.25, 0.5]);
    ask(&mut e, TimelineCommand::Ease(1));
    let Track::Value { keys: k, .. } = &file(&dir).animations["open"].tracks[0] else {
        panic!("a value track");
    };
    assert_eq!(k[1].ease, KeyEase::QuadIn);
    ask(&mut e, TimelineCommand::AddEvent("creak.wav".into()));
    ask(&mut e, TimelineCommand::AddEvent("let_light_in".into()));
    assert_eq!(file(&dir).animations["open"].tracks.len(), 3);
    let text = std::fs::read_to_string(dir.join("door.eanim")).unwrap();
    assert!(text.starts_with("// The front door."), "{text}");
}

#[test]
fn the_playhead_shows_the_pose_and_the_scene_keeps_its_own() {
    let (mut e, dir) = editor();
    let l = lanes(&e);
    // A click on the ruler.
    click_at(&mut e, glam::Vec2::new(l.x_of(0.5), l.rect().y + 8.0));
    assert_eq!(app(&e).timeline.time, 0.5);
    assert_eq!(door_x(&e), 50.0);
    assert!(!app(&e).doc.is_dirty());
    command(&mut e, EditorCommand::Save);
    let scene = std::fs::read_to_string(dir.join("level.escene")).unwrap();
    assert!(!scene.contains("50.0"), "{scene}");
    // Another tab: the scene is as it was.
    command(
        &mut e,
        EditorCommand::OpenDock(DockPlace::Bottom(BottomTab::Output)),
    );
    assert_eq!(door_x(&e), 0.0);
}

#[test]
fn a_change_made_elsewhere_shows_and_can_be_undone() {
    let (mut e, dir) = editor();
    let args = [
        ("file", Variant::String("door.eanim".into())),
        ("name", Variant::String("shut".into())),
    ]
    .map(|(k, v)| (k.to_string(), v));
    ember_editor::animations::run(&dir, "set", &args.into()).unwrap();
    for _ in 0..30 {
        idle(&mut e);
    }
    assert!(app(&e).timeline.data.animations.contains_key("shut"));
    ask(&mut e, TimelineCommand::Undo);
    assert!(!file(&dir).animations.contains_key("shut"));
    ask(&mut e, TimelineCommand::Redo);
    assert!(file(&dir).animations.contains_key("shut"));
    ask(&mut e, TimelineCommand::Step(1));
    assert_eq!(app(&e).timeline.animation, "shut");
}

#[test]
fn recording_keys_what_is_changed_and_leaves_the_scene() {
    let (mut e, dir) = editor();
    let l = lanes(&e);
    click_at(&mut e, glam::Vec2::new(l.x_of(0.5), l.rect().y + 8.0));
    let record = timeline(&e).record;
    click(&mut e, record);
    assert!(app(&e).timeline.recording);
    // A click in the scene view, then an arrow key nudges the door.
    click_at(&mut e, glam::Vec2::new(600.0, 200.0));
    let door = app(&e).doc.find("Door").unwrap();
    app_mut(&mut e).selected = Some(door);
    settle(&mut e);
    let steps = app(&e).doc.undo_stack().len();
    keys(&mut e, &[], Key::Right);
    let open = &file(&dir).animations["open"];
    assert_eq!(open.tracks[0].times(), [0.0, 0.5, 1.0], "{open:?}");
    assert_eq!(door_x(&e), 51.0, "shown at the playhead");
    assert_eq!(app(&e).doc.undo_stack().len(), steps, "not a scene change");
    assert!(!app(&e).doc.is_dirty());
    // Undo takes the key back.
    keys(&mut e, &[Key::LeftControl], Key::Z);
    assert_eq!(times(&dir, 0), [0.0, 1.0]);
    // In an animation without the track: it starts from what the scene holds.
    ask(&mut e, TimelineCommand::New("shut".into()));
    ask(&mut e, TimelineCommand::Scrub(0.5));
    ask(&mut e, TimelineCommand::Record);
    ask(&mut e, TimelineCommand::Record);
    keys(&mut e, &[], Key::Right);
    let shut = &file(&dir).animations["shut"];
    let Track::Value { keys: k, .. } = &shut.tracks[0] else {
        panic!("a value track: {shut:?}");
    };
    assert_eq!(
        k.iter()
            .map(|k| (k.at, k.value.clone()))
            .collect::<Vec<_>>(),
        [
            (0.0, Variant::Vec2(glam::Vec2::ZERO)),
            (0.5, Variant::Vec2(glam::Vec2::new(1.0, 0.0))),
        ]
    );
    command(&mut e, EditorCommand::Save);
    let scene = std::fs::read_to_string(dir.join("level.escene")).unwrap();
    assert!(!scene.contains("position"), "{scene}");
}

#[test]
fn a_drag_in_the_view_is_recorded_and_saving_keeps_the_scene() {
    let (mut e, dir) = editor();
    ask(&mut e, TimelineCommand::Scrub(0.5));
    ask(&mut e, TimelineCommand::Record);
    let door = app(&e).doc.find("Door").unwrap();
    app_mut(&mut e).selected = Some(door);
    settle(&mut e);
    let camera = preview_camera(app(&e).viewport, &app(&e).layout);
    let from = camera.world_to_screen(glam::Vec2::new(50.0, 0.0));
    drag(&mut e, from, from + glam::Vec2::new(40.0, 30.0));
    let open = &file(&dir).animations["open"];
    assert_eq!(open.tracks[0].times(), [0.0, 0.5, 1.0], "{open:?}");
    let Track::Value { keys: k, .. } = &open.tracks[0] else {
        panic!("a value track: {open:?}");
    };
    let Variant::Vec2(at) = k[1].value else {
        panic!("{k:?}");
    };
    assert!(at.x > 50.0 && at.y > 0.0, "{at}");
    assert_eq!(door_x(&e), at.x, "shown at the playhead");
    // Ctrl+S while recording writes the scene, not the pose.
    keys(&mut e, &[Key::LeftControl], Key::S);
    command(&mut e, EditorCommand::Save);
    let scene = std::fs::read_to_string(dir.join("level.escene")).unwrap();
    assert!(!scene.contains("position"), "{scene}");
}

#[test]
fn a_value_typed_in_the_inspector_is_recorded() {
    let (mut e, dir) = editor();
    ask(&mut e, TimelineCommand::Scrub(0.5));
    ask(&mut e, TimelineCommand::Record);
    let door = app(&e).doc.find("Door").unwrap();
    app_mut(&mut e).select(Some(door));
    settle(&mut e);
    let field = panel::<Inspector>(&e.tree).unwrap().fields("rotation")[0];
    let r = e.tree.get_as::<TextInput>(field).unwrap().rect();
    click_at(&mut e, centre(r));
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text("90");
    keys(&mut e, &[], Key::Enter);
    let tracks = &file(&dir).animations["open"].tracks;
    assert_eq!(tracks.len(), 2, "{tracks:?}");
    assert_eq!(tracks[1].times(), [0.0, 0.5]);
    assert!(!app(&e).doc.is_dirty(), "not a scene change");
}

#[test]
fn ping_pong_comes_back_down() {
    let (mut e, _dir) = editor();
    let t = &mut app_mut(&mut e).timeline;
    let name = t.animation.clone();
    let a = t.data.animations.get_mut(&name).unwrap();
    a.repeat = ember_scene::animation::AnimationRepeat::PingPong;
    let length = a.length;
    t.time = length - 0.05;
    t.playing = true;
    for _ in 0..12 {
        idle(&mut e);
    }
    let time = app(&e).timeline.time;
    assert!(time > length - 0.2 && time < length, "{time}");
}

/// After a field was used, a press on the lanes gives Delete to the keys.
#[test]
fn a_press_on_the_lanes_takes_the_keys_from_a_field() {
    let (mut e, dir) = editor();
    let before = times(&dir, 0).len();
    let field = timeline(&e).length;
    let r = e.tree.get_as::<TextInput>(field).unwrap().rect();
    click_at(&mut e, centre(r));
    let y = lanes(&e).lane_y(0);
    let x = lanes(&e).x_of(times(&dir, 0)[0]);
    click_at(&mut e, glam::Vec2::new(x, y));
    assert!(app(&e).timeline.selected.is_some());
    keys(&mut e, &[], Key::Delete);
    assert_eq!(times(&dir, 0).len(), before - 1);
}
