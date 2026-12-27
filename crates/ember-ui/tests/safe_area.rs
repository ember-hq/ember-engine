//! A `UiRoot` lays its controls out in the safe area (v0.5 H2, ADR-122):
//! clear of the insets the runner gives, in canvas units under a virtual
//! resolution, and over the whole screen when its `safe_area` is off.

use ember_core::math::{Insets, Rect};
use ember_core::{ClassDB, MainLoop, Variant};
use ember_input::{Input, InputSink};
use ember_scene::safe_area::SafeAreaPreview;
use ember_scene::{NodeName, NodeTree, PackedScene, SceneLoop, register_builtin};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::{Control, Panel, TouchJoystick};

const HUD: &str = r#"(
    format: 1,
    uid: "uid://hud",
    nodes: [
        (name: "Game", class: "Node2D"),
        (name: "Back", class: "UiRoot", parent: ".", properties: { "safe_area": Bool(false) }),
        (name: "Sky", class: "Panel", parent: "Back", properties: { "anchors": String("full_rect") }),
        (name: "Ui", class: "UiRoot", parent: "."),
        (name: "Score", class: "Panel", parent: "Ui", properties: {
            "anchors": String("top_right"),
            "offset": Vec2(-60.0, 0.0),
            "min_size": Vec2(60.0, 20.0),
        }),
        (name: "Stick", class: "TouchJoystick", parent: "Ui", properties: {
            "anchors": String("bottom_left"),
            "offset": Vec2(0.0, -100.0),
            "min_size": Vec2(100.0, 100.0),
        }),
    ],
)"#;

fn classes() -> ClassDB {
    let mut c = ClassDB::new();
    register_builtin(&mut c);
    ember_ui::register_classes(&mut c);
    c
}

fn tree() -> NodeTree {
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(HUD)
        .unwrap()
        .instantiate(&classes(), &mut tree)
        .unwrap();
    tree.set_root(root);
    tree
}

fn run(mut game: SceneLoop<MockRenderer, MockAudio>) -> SceneLoop<MockRenderer, MockAudio> {
    game.init();
    game.draw();
    for _ in 0..2 {
        game.set_input(Input::default());
        game.process(1.0 / 60.0);
        game.draw();
    }
    game
}

fn rect_of<T: Control>(game: &SceneLoop<MockRenderer, MockAudio>, path: &str) -> Rect {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, path).unwrap();
    game.tree.get_as::<T>(id).unwrap().rect()
}

#[test]
fn no_insets_change_nothing() {
    let game = SceneLoop::new(
        tree(),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 400.0, 300.0),
    );
    let game = run(game);
    assert_eq!(game.tree.safe_area(), None);
    assert_eq!(
        rect_of::<Panel>(&game, "Ui/Score"),
        Rect::new(340.0, 0.0, 60.0, 20.0)
    );
    assert_eq!(
        rect_of::<TouchJoystick>(&game, "Ui/Stick"),
        Rect::new(0.0, 200.0, 100.0, 100.0)
    );
}

#[test]
fn controls_keep_clear_of_the_insets_and_a_backdrop_does_not() {
    let mut game = SceneLoop::new(
        tree(),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 400.0, 300.0),
    )
    .with_viewport_following_window();
    game.resize(400.0, 300.0);
    game.set_safe_insets(Insets::new(30.0, 10.0, 20.0, 40.0));
    let game = run(game);
    assert_eq!(game.safe_area(), Rect::new(40.0, 30.0, 350.0, 250.0));
    assert_eq!(
        rect_of::<Panel>(&game, "Ui/Score"),
        Rect::new(330.0, 30.0, 60.0, 20.0)
    );
    assert_eq!(
        rect_of::<TouchJoystick>(&game, "Ui/Stick"),
        Rect::new(40.0, 180.0, 100.0, 100.0)
    );
    assert_eq!(
        rect_of::<Panel>(&game, "Back/Sky"),
        Rect::new(0.0, 0.0, 400.0, 300.0)
    );
}

#[test]
fn window_insets_reach_a_virtual_canvas_in_its_units() {
    // A 200 × 150 canvas filling an 800 × 600 window: 4 window pixels a unit.
    let mut game = SceneLoop::new(
        tree(),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 200.0, 150.0),
    )
    .with_virtual_resolution(200.0, 150.0);
    game.resize(800.0, 600.0);
    game.set_safe_insets(Insets::new(0.0, 0.0, 40.0, 80.0));
    let game = run(game);
    assert_eq!(game.safe_area(), Rect::new(20.0, 0.0, 180.0, 140.0));
    assert_eq!(
        rect_of::<TouchJoystick>(&game, "Ui/Stick"),
        Rect::new(20.0, 40.0, 100.0, 100.0)
    );
}

#[test]
fn the_pretend_phone_makes_a_safe_area_on_a_desktop() {
    let mut game = SceneLoop::new(
        tree(),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 852.0, 393.0),
    )
    .with_viewport_following_window()
    .with_safe_area_preview(SafeAreaPreview::PhoneSideways, (852.0, 393.0));
    game.resize(852.0, 393.0);
    let game = run(game);
    assert_eq!(game.window_insets(), Insets::new(0.0, 59.0, 21.0, 59.0));
    assert_eq!(game.safe_area(), Rect::new(59.0, 0.0, 734.0, 372.0));
    assert_eq!(
        rect_of::<Panel>(&game, "Ui/Score"),
        Rect::new(733.0, 0.0, 60.0, 20.0)
    );
}

#[test]
fn safe_area_saves_and_loads() {
    let mut root = ember_ui::UiRoot::default();
    assert_eq!(root.get_property("safe_area"), Some(Variant::Bool(true)));
    assert!(root.set_property("safe_area", &Variant::Bool(false)));
    assert!(!root.safe_area());
    assert!(root.property_list().contains(&"safe_area"));
}
