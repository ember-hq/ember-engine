//! The state machine view of the Timeline tab (ADR-155), driven as a
//! person does: states placed, linked and told when to change.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{
    BottomTab, DockPlace, EditorApp, EditorCommand, Graph, GraphCommand, Lanes, Picked,
    TimelineCommand, TimelinePanel, build_app_tree, panel, read_conditions, write_conditions,
};
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_scene::animation::{AnimationFile, Condition, Machine};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const LEVEL: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Anim", class: "AnimationPlayer", parent: ".",
         properties: { "file": String("hero.eanim") }),
    ],
)"#;

const HERO: &str = r#"// The hero.
(format: 1, animations: {
    "idle": (length: 1.0, tracks: []),
    "walk": (length: 1.0, tracks: []),
})
"#;

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-machine-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("level.escene"), LEVEL).unwrap();
    std::fs::write(dir.join("hero.eanim"), HERO).unwrap();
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

/// The other of Keys and States, as their two halves are clicked.
fn switch_view(e: &mut Editor) {
    let states = app(e).timeline.states;
    let t = timeline(e);
    let mode = if states {
        t.control("states_mode").unwrap()
    } else {
        t.mode
    };
    let s = e.tree.get_as::<Segmented>(mode).unwrap();
    let to = s.segment_rect(usize::from(!states));
    assert!(to.w > 0.0, "laid out");
    click_at(e, centre(to));
    assert_eq!(app(e).timeline.states, !states);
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

fn timeline(e: &Editor) -> TimelinePanel {
    panel::<TimelinePanel>(&e.tree).unwrap().clone()
}

fn graph(e: &Editor) -> Graph {
    e.tree.get_as::<Graph>(timeline(e).graph).unwrap().clone()
}

fn ask(e: &mut Editor, c: GraphCommand) {
    command(e, EditorCommand::Timeline(TimelineCommand::Graph(c)));
}

fn machine(dir: &Path) -> Machine {
    let text = std::fs::read_to_string(dir.join("hero.eanim")).unwrap();
    AnimationFile::from_ron(&text).unwrap().machines["hero"].clone()
}

fn type_in(e: &mut Editor, field: ember_scene::NodeId, text: &str) {
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text(text);
    let r = e.tree.get_as::<TextInput>(field).unwrap().rect();
    assert!(r.w > 0.0, "laid out");
    click_at(e, glam::Vec2::new(r.x + 4.0, r.y + r.h / 2.0));
    keys(e, &[], Key::Enter);
    // Leave the field, so keys go to the panel again.
    let g = graph(e).rect();
    click_at(e, glam::Vec2::new(g.x + g.w - 4.0, g.y + g.h - 4.0));
}

fn state_centre(e: &Editor, name: &str) -> glam::Vec2 {
    centre(graph(e).box_of(name).unwrap())
}

#[test]
fn a_machine_is_built_with_the_mouse() {
    let (mut e, dir) = editor();
    switch_view(&mut e);
    assert!(graph(&e).rect().w > 400.0, "laid out");
    let lanes = e.tree.get_as::<Lanes>(timeline(&e).lanes).unwrap();
    assert!(!lanes.base().visible, "the keys are put away");
    let name = timeline(&e).states.new_name;
    type_in(&mut e, name, "hero");
    let m = machine(&dir);
    assert_eq!(m.start, "idle");
    assert_eq!(m.states.keys().collect::<Vec<_>>(), ["idle"]);

    // A double click on the empty view adds a state there.
    let g = graph(&e).rect();
    let at = glam::Vec2::new(g.x + 420.0, g.y + 30.0);
    click_at(&mut e, at);
    click_at(&mut e, at);
    let m = machine(&dir);
    assert_eq!(m.states["walk"].animation, "walk");
    assert_eq!(m.states["walk"].at, Some((420.0, 30.0)));

    // Dragged, its place is kept.
    let from = state_centre(&e, "walk");
    drag(&mut e, from, from + glam::Vec2::new(40.0, 20.0));
    assert_eq!(machine(&dir).states["walk"].at, Some((460.0, 50.0)));

    // From one dot to another box: a transition, then its conditions.
    let dot = graph(&e).dot_of("idle").unwrap();
    let to = state_centre(&e, "walk");
    drag(&mut e, dot, to);
    assert_eq!(app(&e).timeline.picked, Some(Picked::Transition(0)));
    let c = timeline(&e).states;
    type_in(&mut e, c.when, "speed > 10, jump");
    // The click that left the field let go of the arrow: take it again.
    let pill = graph(&e).pill_of(0).unwrap();
    click_at(&mut e, centre(pill));
    assert_eq!(app(&e).timeline.picked, Some(Picked::Transition(0)));
    let at_end = e.tree.get_as::<Switch>(c.at_end).unwrap().rect();
    click_at(
        &mut e,
        glam::Vec2::new(at_end.x + 8.0, at_end.y + at_end.h / 2.0),
    );
    ask(&mut e, GraphCommand::Blend("0.2".into()));
    let t = machine(&dir).transitions[0].clone();
    assert_eq!((t.from.as_str(), t.to.as_str()), ("idle", "walk"));
    assert_eq!((t.at_end, t.blend), (true, 0.2));
    assert_eq!(
        t.when,
        [
            Condition::Above("speed".into(), 10.0),
            Condition::Trigger("jump".into())
        ]
    );
    // From any state too.
    let dot = graph(&e).dot_of("*").unwrap();
    let to = state_centre(&e, "idle");
    drag(&mut e, dot, to);
    assert_eq!(machine(&dir).transitions[1].from, "*");

    // A state's own: speed and where to begin.
    let walk = state_centre(&e, "walk");
    click_at(&mut e, walk);
    ask(&mut e, GraphCommand::Speed("1.5".into()));
    click(&mut e, c.start);
    let m = machine(&dir);
    assert_eq!((m.start.as_str(), m.states["walk"].speed), ("walk", 1.5));

    // Delete takes the state and its arrows, and Undo gives them back.
    keys(&mut e, &[], Key::Delete);
    let m = machine(&dir);
    assert_eq!(m.states.keys().collect::<Vec<_>>(), ["idle"]);
    assert_eq!(m.start, "idle");
    assert_eq!(m.transitions.len(), 1);
    assert!(app(&e).doc.find("Anim").is_some());
    keys(&mut e, &[Key::LeftControl], Key::Z);
    assert_eq!(machine(&dir).transitions.len(), 2);

    let text = std::fs::read_to_string(dir.join("hero.eanim")).unwrap();
    assert!(text.starts_with("// The hero."), "{text}");
    // And back to the keys.
    switch_view(&mut e);
    assert!(!app(&e).timeline.states);
}

#[test]
fn conditions_read_as_they_are_written() {
    let text = "jump, speed > 10, y < -0.5, on = true, n != 2, f = 2.0, name = run";
    let when = read_conditions(text).unwrap();
    assert_eq!(write_conditions(&when), text);
    assert_eq!(read_conditions(" ").unwrap(), []);
    for wrong in ["speed > fast", "> 2", "on =", "two words"] {
        assert!(read_conditions(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_running_game_lights_the_state_it_is_in() {
    let (mut e, _) = editor();
    ask(&mut e, GraphCommand::Toggle);
    ask(&mut e, GraphCommand::New("hero".into()));
    let player = app(&e).doc.find("Anim").unwrap();
    app_mut(&mut e)
        .doc
        .set_property(
            player,
            "machine",
            &ember_core::Variant::String("hero".into()),
        )
        .unwrap();
    assert_eq!(graph(&e).show.current, "");
    command(&mut e, EditorCommand::TogglePlay);
    settle(&mut e);
    assert_eq!(graph(&e).show.current, "idle");
    command(&mut e, EditorCommand::TogglePlay);
    assert_eq!(graph(&e).show.current, "");
}

#[test]
fn states_and_animations_are_renamed_reordered_and_deleted() {
    let (mut e, dir) = editor();
    ask(&mut e, GraphCommand::Toggle);
    ask(&mut e, GraphCommand::New("hero".into()));
    ask(&mut e, GraphCommand::NewState(300.0, 20.0));
    ask(&mut e, GraphCommand::Link("idle".into(), "walk".into()));
    ask(&mut e, GraphCommand::Link("walk".into(), "idle".into()));

    // The second arrow, looked at first.
    ask(&mut e, GraphCommand::SelectTransition(1));
    let earlier = timeline(&e).control("earlier").unwrap();
    click(&mut e, earlier);
    assert_eq!(machine(&dir).transitions[0].from, "walk");
    assert_eq!(app(&e).timeline.picked, Some(Picked::Transition(0)));

    // A state by a new name keeps its arrows and its mark.
    ask(&mut e, GraphCommand::SelectState("idle".into()));
    let field = timeline(&e).control("state_name").unwrap();
    type_in(&mut e, field, "rest");
    let m = machine(&dir);
    assert_eq!(m.start, "rest");
    assert_eq!(m.transitions[0].to, "rest");
    assert_eq!(m.transitions[1].from, "rest");
    ask(&mut e, GraphCommand::SelectState("rest".into()));
    ask(&mut e, GraphCommand::RenameState("walk".into()));
    assert!(machine(&dir).states.contains_key("rest"), "taken already");

    // In the keys view, the animation by a new name; its states follow.
    ask(&mut e, GraphCommand::Toggle);
    let edit = timeline(&e).control("edit").unwrap();
    click(&mut e, edit);
    let rename = timeline(&e).control("rename").unwrap();
    e.tree
        .get_as_mut::<TextInput>(rename)
        .unwrap()
        .set_text("stand");
    let r = e.tree.get_as::<TextInput>(rename).unwrap().rect();
    assert!(r.w > 0.0, "laid out");
    click_at(&mut e, glam::Vec2::new(r.x + 4.0, r.y + r.h / 2.0));
    keys(&mut e, &[], Key::Enter);
    assert_eq!(machine(&dir).states["rest"].animation, "stand");
    assert_eq!(app(&e).timeline.animation, "stand");

    // One a state plays stays; a free one goes.
    ask(&mut e, GraphCommand::DeleteAnimation);
    assert_eq!(app(&e).timeline.animation, "stand");
    assert!(app(&e).timeline.note.contains("plays"), "says why");
    command(
        &mut e,
        EditorCommand::Timeline(TimelineCommand::New("spare".into())),
    );
    let delete = timeline(&e).control("delete").unwrap();
    click(&mut e, delete);
    let text = std::fs::read_to_string(dir.join("hero.eanim")).unwrap();
    assert!(!text.contains("spare"), "{text}");
}

#[test]
fn the_machines_take_the_centre_and_give_it_back() {
    let (mut e, dir) = editor();
    switch_view(&mut e);
    let centre_rect = app(&e).layout.centre();
    assert!(
        graph(&e).rect().h > centre_rect.h - 60.0,
        "the whole centre"
    );
    ask(&mut e, GraphCommand::New("hero".into()));
    ask(&mut e, GraphCommand::New("door".into()));
    ask(&mut e, GraphCommand::Pick("hero".into()));
    assert_eq!(graph(&e).show.machine, "hero");
    ask(&mut e, GraphCommand::SelectState("idle".into()));
    ask(&mut e, GraphCommand::Plays("walk".into()));
    assert_eq!(machine(&dir).states["idle"].animation, "walk");
    // In the dock, the scene is in sight again.
    ask(&mut e, GraphCommand::Fill);
    let dock = app(&e).layout.bottom_dock();
    let g = graph(&e).rect();
    assert!(g.y > dock.y && g.y + g.h <= dock.y + dock.h + 0.5, "{g:?}");
    let b = graph(&e).box_of("idle").unwrap();
    assert!(
        g.contains(centre(b)),
        "the states come along: {b:?} in {g:?}"
    );
    ask(&mut e, GraphCommand::Fill);
    // A script opened takes the centre from them.
    std::fs::write(dir.join("a.luau"), "return {}").unwrap();
    command(&mut e, EditorCommand::OpenScriptAt("a.luau".into(), 1));
    assert!(!app(&e).timeline.states);
    switch_view(&mut e);
    assert!(!app(&e).script_view);
}

#[test]
fn a_condition_is_added_changed_and_dropped_in_the_details() {
    let (mut e, dir) = editor();
    switch_view(&mut e);
    ask(&mut e, GraphCommand::New("hero".into()));
    ask(&mut e, GraphCommand::NewState(420.0, 20.0));
    ask(&mut e, GraphCommand::Link("idle".into(), "walk".into()));
    let when = timeline(&e).states.when;
    type_in(&mut e, when, "jump");
    ask(&mut e, GraphCommand::SelectTransition(0));
    type_in(&mut e, when, "speed > 10");
    let m = machine(&dir);
    assert_eq!(write_conditions(&m.transitions[0].when), "jump, speed > 10");
}
