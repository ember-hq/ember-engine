//! `TouchButton` and `TouchJoystick` in a scene (v0.5 H1, ADR-115):
//! anchored in a corner, they press actions from fingers (or the mouse,
//! when it plays one), two at once, and save back what they loaded.

use ember_core::math::Rect;
use ember_core::{ClassDB, MainLoop, Variant};
use ember_input::{ActionMap, Input, InputSink, Key, TouchPhase, TouchPoint};
use ember_scene::{NodeName, NodeTree, PackedScene, SceneLoop, register_builtin};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::{Control, TouchButton, TouchJoystick};
use glam::Vec2;

const PAD: &str = r#"(
    format: 1,
    uid: "uid://pad",
    nodes: [
        (name: "Game", class: "Node2D"),
        (name: "Hud", class: "CanvasLayer", parent: "."),
        (name: "Ui", class: "UiRoot", parent: "Hud", properties: { "keyboard": Bool(false) }),
        (name: "Stick", class: "TouchJoystick", parent: "Hud/Ui", properties: {
            "anchors": String("bottom_left"),
            "offset": Vec2(20.0, -220.0),
            "min_size": Vec2(200.0, 200.0),
            "radius": Float(50.0),
            "left": String("left"),
            "right": String("right"),
            "up": String("up"),
            "down": String("down"),
        }),
        (name: "Jump", class: "TouchButton", parent: "Hud/Ui", properties: {
            "anchors": String("bottom_right"),
            "offset": Vec2(-100.0, -100.0),
            "action": String("jump"),
            "text": String("A"),
            "touch_only": Bool(true),
        }),
    ],
)"#;

fn classes() -> ClassDB {
    let mut c = ClassDB::new();
    register_builtin(&mut c);
    ember_ui::register_classes(&mut c);
    c
}

fn game(mouse_touch: bool) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(PAD)
        .unwrap()
        .instantiate(&classes(), &mut tree)
        .unwrap();
    tree.set_root(root);
    let map = ActionMap::new().with_key("jump", Key::Space);
    let mut game = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 800.0, 600.0),
    )
    .with_action_map(map)
    .with_mouse_touch(mouse_touch);
    game.init();
    game.draw();
    // One frame lays the controls out and publishes their zones.
    frame(&mut game, Input::default());
    game
}

fn frame(game: &mut SceneLoop<MockRenderer, MockAudio>, input: Input) -> Input {
    game.set_input(input);
    game.process(1.0 / 60.0);
    game.input_mut().clone()
}

fn find(game: &SceneLoop<MockRenderer, MockAudio>, path: &str) -> ember_scene::NodeId {
    let root = game.tree.root().unwrap();
    game.tree.find(root, path).unwrap()
}

fn fingers(points: &[(u64, Vec2, TouchPhase)]) -> Input {
    Input {
        touch_points: points
            .iter()
            .map(|&(id, at, p)| TouchPoint::new(id, at, p))
            .collect(),
        ..Default::default()
    }
}

#[test]
fn the_controls_sit_in_their_corners() {
    let game = game(false);
    let stick = game
        .tree
        .get_as::<TouchJoystick>(find(&game, "Hud/Ui/Stick"))
        .unwrap();
    assert_eq!(stick.rect(), Rect::new(20.0, 380.0, 200.0, 200.0));
    let jump = game
        .tree
        .get_as::<TouchButton>(find(&game, "Hud/Ui/Jump"))
        .unwrap();
    assert_eq!(jump.rect(), Rect::new(700.0, 500.0, 80.0, 80.0));
    assert!(!jump.is_shown(), "touch only, and nothing touched yet");
    assert_eq!(game.tree.touch_controls().zones().count(), 2);
}

#[test]
fn a_stick_and_a_button_press_actions_at_once() {
    use TouchPhase::*;
    let mut game = game(false);
    let stick_mid = Vec2::new(120.0, 480.0);
    let jump_mid = Vec2::new(740.0, 540.0);
    frame(&mut game, fingers(&[(1, stick_mid, Started)]));
    let i = frame(
        &mut game,
        fingers(&[
            (1, stick_mid + Vec2::new(-50.0, 0.0), Moved),
            (2, jump_mid, Started),
        ]),
    );
    assert!(i.action_pressed("left") && i.action_pressed("jump"));
    assert_eq!(
        i.action_vector("left", "right", "up", "down"),
        Vec2::new(-1.0, 0.0)
    );
    let stick_id = find(&game, "Hud/Ui/Stick");
    let jump_id = find(&game, "Hud/Ui/Jump");
    let stick = game.tree.get_as::<TouchJoystick>(stick_id).unwrap();
    assert_eq!(stick.value(), Vec2::new(-1.0, 0.0));
    assert_eq!(
        stick.get_property("value"),
        Some(Variant::Vec2(Vec2::new(-1.0, 0.0)))
    );
    let jump = game.tree.get_as::<TouchButton>(jump_id).unwrap();
    assert!(
        jump.is_pressed() && jump.is_shown(),
        "a finger touched: shown"
    );
    let i = frame(
        &mut game,
        fingers(&[
            (1, stick_mid + Vec2::new(-50.0, 0.0), Ended),
            (2, jump_mid, Ended),
        ]),
    );
    assert!(i.action_released("left") && i.action_released("jump"));
    assert!(i.gestures.is_empty(), "the controls' fingers make no taps");
    let stick = game.tree.get_as::<TouchJoystick>(stick_id).unwrap();
    assert_eq!(stick.value(), Vec2::ZERO);
}

#[test]
fn the_mouse_presses_a_button_when_it_plays_a_finger() {
    let click = |pressed: bool, down: bool| Input {
        mouse_pos: Vec2::new(740.0, 540.0),
        mouse_left_pressed: pressed,
        mouse_left_down: down,
        mouse_left_released: !down,
        ..Default::default()
    };
    let mut off = game(false);
    assert!(!frame(&mut off, click(true, true)).action("jump"));
    let mut on = game(true);
    assert!(frame(&mut on, click(true, true)).action_pressed("jump"));
    let jump = on
        .tree
        .get_as::<TouchButton>(find(&on, "Hud/Ui/Jump"))
        .unwrap();
    assert!(
        jump.is_shown(),
        "touch only shows while the mouse plays a finger"
    );
    assert!(frame(&mut on, click(false, false)).action_released("jump"));
}

#[test]
fn a_hidden_control_presses_nothing() {
    let mut game = game(false);
    let jump = find(&game, "Hud/Ui/Jump");
    game.tree
        .get_mut(jump)
        .unwrap()
        .set_property("visible", &Variant::Bool(false));
    frame(&mut game, Input::default()); // the zone is dropped
    let i = frame(
        &mut game,
        fingers(&[(1, Vec2::new(740.0, 540.0), TouchPhase::Started)]),
    );
    assert!(!i.action("jump"));
    assert_eq!(i.gestures.len(), 0);
}

#[test]
fn touch_controls_save_what_they_loaded() {
    let game = game(false);
    let root = game.tree.root().unwrap();
    let saved = PackedScene::from_tree(&game.tree, root, &classes(), "uid://pad").unwrap();
    let text = saved.to_ron();
    for wanted in [
        "class: \"TouchJoystick\"",
        "\"radius\": Float(50.0)",
        "\"left\": String(\"left\")",
        "class: \"TouchButton\"",
        "\"action\": String(\"jump\")",
        "\"touch_only\": Bool(true)",
    ] {
        assert!(text.contains(wanted), "{wanted} in {text}");
    }
    assert!(!text.contains("\"value\""), "state is not saved: {text}");
    assert!(!text.contains("\"pressed\""), "state is not saved: {text}");
    let mut tree = NodeTree::new();
    let again = PackedScene::from_ron(&text)
        .unwrap()
        .instantiate(&classes(), &mut tree)
        .unwrap();
    tree.set_root(again);
    let resaved = PackedScene::from_tree(&tree, again, &classes(), "uid://pad").unwrap();
    assert_eq!(resaved.to_ron(), text);
}
