//! ADR-106 in the editor window, headless: while playing, the running
//! node shown in the live inspector is outlined in the game view, and a
//! click in the game picks the node under it, in pick mode (the Pick
//! button over the game view) or with Cmd or Ctrl held. A picking click
//! never reaches the game; a plain click still does.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::{
    DockSide, EditorApp, EditorCommand, Toolbar, build_app_tree, panel, preview,
};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer, RecordedCall};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

/// A box at (100, 60), a label (no size, no bounds: what it draws), and
/// a HUD: a full-screen layout box with a button in a corner.
const MAIN: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/main.luau"),
    (name: "Box", class: "Shape2D", parent: ".", properties: { "position": Vec2(100.0, 60.0), "size": Vec2(40.0, 20.0) }),
    (name: "Ground", class: "TileMap", parent: "."),
    (name: "Hud", class: "UiRoot", parent: "."),
    (name: "Fill", class: "VBox", parent: "Hud", properties: { "anchors": String("full_rect") }),
])"#;

/// Counts the game's clicks.
const SCRIPT: &str = r#"export = { clicks = 0 }
function process(self, dt)
  if input.pressed("click") then self.clicks += 1 end
end
"#;

/// A camera that looks 100 units right of the box.
const CAMERA: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/main.luau"),
    (name: "Box", class: "Shape2D", parent: ".", properties: { "position": Vec2(100.0, 60.0), "size": Vec2(40.0, 20.0) }),
    (name: "Eye", class: "Camera2D", parent: ".", properties: { "position": Vec2(260.0, 90.0) }),
])"#;

fn project(main: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-pick-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let project = r#"(format: 1, name: "Pick", slug: "pick", window: (width: 320, height: 180), main_scene: "main.escene")"#;
    std::fs::write(dir.join("game.eproject"), project).unwrap();
    std::fs::write(dir.join("main.escene"), main).unwrap();
    std::fs::write(dir.join("scripts/main.luau"), SCRIPT).unwrap();
    dir
}

fn classes() -> std::sync::Arc<ember_core::ClassDB> {
    let mut c = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut c);
    std::sync::Arc::new(c)
}

fn editor_on(main: &str) -> (Editor, PathBuf) {
    let dir = project(main);
    let doc = Document::open_with(
        dir.join("main.escene"),
        classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let actions =
        ember_input::ActionMap::from_ron(r#"(actions: [(name: "click", mouse: [Left])])"#).unwrap();
    let mut app = EditorApp::new(doc)
        .with_project(dir.clone(), "Pick".into())
        .with_action_map(Some(actions));
    // The game's canvas, as `game.eproject`'s window gives it.
    app.viewport = Some(Vec2::new(320.0, 180.0));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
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

fn key(e: &mut Editor, k: Key) {
    step(
        e,
        Input {
            keys_pressed: vec![k],
            keys_down: vec![k],
            ..Input::default()
        },
    );
    settle(e);
}

/// A left click at `at` (a window point), `held` keys down meanwhile.
fn click(e: &mut Editor, at: Vec2, held: &[Key]) {
    let base = Input {
        mouse_pos: at,
        keys_down: held.to_vec(),
        ..Input::default()
    };
    step(
        e,
        Input {
            mouse_left_pressed: true,
            mouse_left_down: true,
            ..base.clone()
        },
    );
    step(
        e,
        Input {
            mouse_left_released: true,
            ..base.clone()
        },
    );
    step(e, base);
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn live(e: &Editor, path: &str) -> NodeId {
    app(e)
        .live_find(path)
        .unwrap_or_else(|| panic!("no running {path}"))
}

/// Where the game point `game` is in the window, through the preview.
fn on_screen(e: &Editor, game: Vec2) -> Vec2 {
    let a = app(e);
    preview::game_camera(a.viewport, &a.layout).world_to_screen(game)
}

fn clicks(e: &Editor) -> i64 {
    let root = live(e, ".");
    let node = app(e).live_node(root).unwrap();
    match node
        .values
        .into_iter()
        .find(|v| v.key.name() == "clicks")
        .unwrap()
        .value
    {
        Variant::Int(n) => n,
        Variant::Float(f) => f as i64,
        other => panic!("clicks is {other:?}"),
    }
}

/// The outlines of the picked running node a frame draws.
fn outlines(e: &mut Editor) -> Vec<Rect> {
    e.rendering_mut().clear_calls();
    e.draw();
    e.rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRectOutline { rect, color, .. } if *color == preview::picked() => {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

fn play(main: &str) -> Editor {
    let (mut e, _dir) = editor_on(main);
    key(&mut e, Key::F6);
    assert!(app(&e).is_playing(), "{}", app(&e).status);
    e
}

#[test]
fn the_pick_button_shows_while_playing_and_turns_pick_mode_on() {
    let (mut e, _dir) = editor_on(MAIN);
    let pick = panel::<Toolbar>(&e.tree).unwrap().pick;
    let button = |e: &Editor| -> (bool, bool) {
        let b = e.tree.get_as::<Button>(pick).unwrap();
        (b.base().visible, b.selected)
    };
    assert!(!button(&e).0, "no Pick while editing");
    key(&mut e, Key::F6);
    assert!(button(&e).0);
    assert!(!app(&e).picking());
    app_mut(&mut e).request(EditorCommand::TogglePick);
    settle(&mut e);
    assert!(app(&e).picking());
    assert!(button(&e).1, "the button reads on");
    // Stop: pick mode is gone with the game.
    key(&mut e, Key::F6);
    assert!(!app(&e).picking());
    assert!(!button(&e).0);
}

#[test]
fn a_click_in_pick_mode_picks_the_node_and_does_not_reach_the_game() {
    let mut e = play(MAIN);
    app_mut(&mut e).set_picking(true);
    let at = on_screen(&e, Vec2::new(105.0, 62.0));
    click(&mut e, at, &[]);
    settle(&mut e);
    assert_eq!(app(&e).live_selected(), Some(live(&e, "Box")));
    assert_eq!(clicks(&e), 0, "the game never saw the click");
    // Off again: the game gets its clicks, the selection stays.
    app_mut(&mut e).set_picking(false);
    click(&mut e, at, &[]);
    settle(&mut e);
    assert_eq!(clicks(&e), 1);
    assert_eq!(app(&e).live_selected(), Some(live(&e, "Box")));
}

#[test]
fn cmd_or_ctrl_click_picks_without_pick_mode() {
    let mut e = play(MAIN);
    let at = on_screen(&e, Vec2::new(100.0, 60.0));
    for held in [Key::LeftSuper, Key::LeftControl] {
        app_mut(&mut e).select_live(None);
        click(&mut e, at, &[held]);
        settle(&mut e);
        assert_eq!(app(&e).live_selected(), Some(live(&e, "Box")), "{held:?}");
    }
    assert_eq!(clicks(&e), 0);
}

#[test]
fn a_click_on_empty_ground_or_a_layout_box_picks_them_last() {
    let mut e = play(MAIN);
    app_mut(&mut e).set_picking(true);
    // On the box: the box, not the full-screen VBox over it.
    let at = on_screen(&e, Vec2::new(100.0, 60.0));
    click(&mut e, at, &[]);
    assert_eq!(app(&e).live_selected(), Some(live(&e, "Box")));
    // Away from it, only the HUD's layout box covers the point.
    let at = on_screen(&e, Vec2::new(250.0, 150.0));
    click(&mut e, at, &[]);
    assert_eq!(app(&e).live_selected(), Some(live(&e, "Hud/Fill")));
}

#[test]
fn a_click_outside_the_game_or_on_a_strip_picks_nothing() {
    let mut e = play(MAIN);
    app_mut(&mut e).set_picking(true);
    // The console's strip covers the bottom of the game view.
    app_mut(&mut e).request(EditorCommand::ToggleConsole);
    settle(&mut e);
    let a = app(&e);
    let strip = ember_editor::app::console_rect(&a.layout);
    let in_strip = Vec2::new(strip.x + strip.w / 2.0, strip.y + strip.h / 2.0);
    assert!(!a.over_game(in_strip));
    let outside = Vec2::new(2.0, 2.0);
    assert!(!a.over_game(outside));
    click(&mut e, in_strip, &[]);
    click(&mut e, outside, &[]);
    assert_eq!(app(&e).live_selected(), None);
}

#[test]
fn the_selected_running_node_is_outlined_in_the_game_view() {
    let mut e = play(MAIN);
    assert!(outlines(&mut e).is_empty(), "nothing selected");
    let id = live(&e, "Box");
    app_mut(&mut e).select_live(Some(id));
    settle(&mut e);
    let drawn = outlines(&mut e);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    // Around the box's 40 × 20 (centred on its position, drawn in its
    // own space), a few points out at the preview's zoom.
    let r = drawn[0];
    assert!(
        r.w > 40.0 && r.h > 20.0 && r.w < 60.0 && r.h < 40.0,
        "{r:?}"
    );
    let centre = Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
    assert!((centre - Vec2::new(100.0, 60.0)).length() < 0.01, "{r:?}");
    app_mut(&mut e).select_live(None);
    settle(&mut e);
    assert!(outlines(&mut e).is_empty());
}

#[test]
fn picking_follows_the_games_camera() {
    let mut e = play(CAMERA);
    app_mut(&mut e).set_picking(true);
    // The camera centres (260, 90) on the 320 × 180 canvas: the world is
    // drawn 100 to the left, so the box at (100, 60) shows at (0, 60).
    let shown_at = on_screen(&e, Vec2::new(0.0, 60.0) + Vec2::new(2.0, 2.0));
    click(&mut e, shown_at, &[]);
    assert_eq!(app(&e).live_selected(), Some(live(&e, "Box")));
    // Where the box sits in the world is empty on screen.
    app_mut(&mut e).select_live(None);
    let at = on_screen(&e, Vec2::new(100.0, 60.0));
    click(&mut e, at, &[]);
    assert_ne!(app(&e).live_selected(), Some(live(&e, "Box")));
}

/// A body on a floor, and a camera that looks away from a far crate.
const SHAPES: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/main.luau"),
    (name: "Box", class: "StaticBody2D", parent: ".", properties: { "position": Vec2(100.0, 60.0) }),
    (name: "Shape", class: "CollisionShape2D", parent: "Box", properties: { "size": Vec2(40.0, 20.0) }),
    (name: "Far", class: "Shape2D", parent: ".", properties: { "position": Vec2(1000.0, 60.0), "size": Vec2(40.0, 20.0) }),
    (name: "Eye", class: "Camera2D", parent: ".", properties: { "position": Vec2(160.0, 90.0) }),
])"#;

/// The lines a frame draws in the colour of a body's shape.
fn shape_lines(e: &mut Editor) -> Vec<(Vec2, Vec2)> {
    let colour = ember_editor::app::style::palette().collision;
    e.rendering_mut().clear_calls();
    e.draw();
    let calls = e.rendering().calls();
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawLine { a, b, color, .. } if *color == colour => Some((*a, *b)),
            _ => None,
        })
        .collect()
}

/// The button that reads `text`, drawn and hit as any other.
fn press(e: &mut Editor, text: &str) {
    let id = e
        .tree
        .iter()
        .find(|(_, n)| {
            n.as_any()
                .downcast_ref::<Button>()
                .is_some_and(|b| b.text == text)
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no button {text}"));
    let b = e.tree.get_as::<Button>(id).unwrap();
    assert!(b.base().visible, "{text} is hidden");
    let r = b.base().rect;
    click(e, Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0), &[]);
    settle(e);
}

fn drag(e: &mut Editor, from: Vec2, to: Vec2, right: bool) {
    for (i, at) in [from, from.lerp(to, 0.5), to].into_iter().enumerate() {
        let input = Input {
            mouse_pos: at,
            mouse_left_pressed: !right && i == 0,
            mouse_left_down: !right,
            mouse_right_down: right,
            ..Input::default()
        };
        step(e, input);
    }
    settle(e);
}

#[test]
fn the_shapes_button_draws_the_running_games_collision_shapes() {
    let mut e = play(SHAPES);
    assert!(shape_lines(&mut e).is_empty());
    press(&mut e, "Shapes");
    assert!(app(&e).shows_shapes());
    let lines = shape_lines(&mut e);
    assert_eq!(lines.len(), 4, "{lines:?}");
    let low = lines.iter().fold(Vec2::MAX, |a, l| a.min(l.0));
    let high = lines.iter().fold(Vec2::MIN, |a, l| a.max(l.0));
    assert_eq!((low, high), (Vec2::new(80.0, 50.0), Vec2::new(120.0, 70.0)));
    press(&mut e, "Shapes");
    assert!(shape_lines(&mut e).is_empty());
}

#[test]
fn the_free_camera_finds_picks_and_moves_a_node_off_screen() {
    let mut e = play(SHAPES);
    press(&mut e, "Free camera");
    let before = clicks(&e);
    let start = app(&e).free_camera().expect("on");
    assert_eq!(start.offset, Vec2::ZERO, "starts where the game looks");

    // The right button pans, the wheel zooms about the mouse.
    let (a, b) = (Vec2::new(200.0, 90.0), Vec2::new(100.0, 90.0));
    let (from, to) = (on_screen(&e, a), on_screen(&e, b));
    drag(&mut e, from, to, true);
    let panned = app(&e).free_camera().unwrap();
    assert!((panned.offset - Vec2::new(100.0, 0.0)).length() < 0.01);
    let under = panned.screen_to_world(b);
    let wheel = Input {
        mouse_pos: to,
        mouse_wheel: Vec2::new(0.0, 1.0),
        ..Input::default()
    };
    step(&mut e, wheel);
    let zoomed = app(&e).free_camera().unwrap();
    assert!(zoomed.zoom > panned.zoom);
    assert!((zoomed.screen_to_world(b) - under).length() < 0.01);

    // Off the game's screen: looked at, picked, dragged.
    app_mut(&mut e).look_at(Vec2::new(1000.0, 60.0), 1.0);
    settle(&mut e);
    let at = on_screen(&e, Vec2::new(160.0, 90.0));
    let to = on_screen(&e, Vec2::new(190.0, 100.0));
    drag(&mut e, at, to, false);
    let far = live(&e, "Far");
    assert_eq!(app(&e).live_selected(), Some(far));
    let place = app(&e).live_node(far).unwrap().values;
    let place = place.iter().find(|v| v.key.name() == "position").unwrap();
    assert_eq!(place.value, Variant::Vec2(Vec2::new(1030.0, 70.0)));
    assert_eq!(clicks(&e), before, "the game never saw the mouse");

    // Off: the game has its mouse back.
    press(&mut e, "Free camera");
    assert!(app(&e).free_camera().is_none());
    let before = clicks(&e);
    let at = on_screen(&e, Vec2::new(160.0, 90.0));
    click(&mut e, at, &[]);
    settle(&mut e);
    assert_eq!(clicks(&e), before + 1);
}

#[test]
fn the_free_camera_ends_with_the_game() {
    let mut e = play(SHAPES);
    press(&mut e, "Free camera");
    key(&mut e, Key::F6);
    assert!(!app(&e).is_playing());
    assert!(app(&e).free_camera().is_none());
    key(&mut e, Key::F6);
    assert!(app(&e).free_camera().is_none(), "the next run starts plain");
}

#[test]
fn in_a_narrow_window_the_buttons_over_the_game_stay_in_view() {
    let (mut e, _dir) = editor_on(SHAPES);
    // A long size, as most games have.
    app_mut(&mut e).viewport = Some(Vec2::new(1920.0, 1080.0));
    key(&mut e, Key::F6);
    let right = app(&e).layout.viewport();
    let right = right.x + right.w;
    for text in ["Shapes", "Free camera", "Pick"] {
        let b = e.tree.iter().find_map(|(_, n)| {
            let b = n.as_any().downcast_ref::<Button>()?;
            (b.text == text && b.base().visible).then_some(b.base().rect)
        });
        let r = b.unwrap_or_else(|| panic!("no {text}"));
        assert!(
            r.x + r.w <= right,
            "{text} ends at {} of {right}",
            r.x + r.w
        );
    }
}

/// A button over the running game.
fn over_game(e: &Editor, text: &str) -> ember_core::math::Rect {
    let b = e.tree.iter().find_map(|(_, n)| {
        let b = n.as_any().downcast_ref::<Button>()?;
        (b.text == text && b.base().visible && b.base().rect.w > 0.0).then_some(b.base().rect)
    });
    b.unwrap_or_else(|| panic!("no {text}"))
}

#[test]
fn the_buttons_over_the_game_keep_apart_and_inside_their_bar() {
    let mut e = play(SHAPES);
    // Room for the view's size too.
    app_mut(&mut e).request(EditorCommand::ToggleDock(DockSide::Left));
    settle(&mut e);
    let bar = app(&e).layout.viewport();
    let all = ["Shapes", "Free camera", "Pick"].map(|t| over_game(&e, t));
    for r in &all {
        assert_eq!(r.h, 24.0, "{all:?}");
        assert!(r.y > bar.y + 3.0, "{all:?} in {bar:?}");
        assert!(r.y + r.h < app(&e).layout.preview().y - 3.0, "{all:?}");
    }
    for pair in all.windows(2) {
        assert!(pair[1].x - (pair[0].x + pair[0].w) >= 3.0, "{all:?}");
    }
    let info = panel::<Toolbar>(&e.tree).unwrap().view_info;
    let info = e.tree.get_as::<Label>(info).unwrap().base();
    assert!(info.visible);
    let info = info.rect;
    assert!(
        info.x - (all[2].x + all[2].w) >= 6.0,
        "{all:?}, then {info:?}"
    );
}
