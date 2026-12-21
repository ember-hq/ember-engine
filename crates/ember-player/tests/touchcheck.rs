//! The touch check's game (`crates/ember-player/touchcheck`, v0.5 H1)
//! runs headless: its stick and button press actions from fingers and
//! from the mouse (the project's `mouse_touch`), a tap outside them is a
//! gesture its script reads, and no script fails. Its own test binary:
//! it sets the log's sink.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::log::{self, Level};
use ember::input::{Input, InputSink, TouchPhase, TouchPoint};
use ember::prelude::Vec2;
use ember::scene::SceneLoop;
use ember::servers::{MockAudio, MockRenderer};
use std::sync::Mutex;

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/touchcheck");

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep(level: Level, line: &str) {
    if level == Level::Info {
        LINES.lock().unwrap().push(line.to_string());
    } else {
        panic!("{level:?}: {line}");
    }
}

fn frame(game: &mut SceneLoop<MockRenderer, MockAudio>, input: Input) {
    game.set_input(input);
    game.process(1.0 / 60.0);
    game.draw();
}

fn finger(id: u64, at: Vec2, phase: TouchPhase) -> Input {
    Input {
        touch_points: vec![TouchPoint::new(id, at, phase)],
        ..Default::default()
    }
}

fn node_position(game: &SceneLoop<MockRenderer, MockAudio>, path: &str) -> Vec2 {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, path).unwrap();
    match game.tree.get(id).unwrap().get_property("position") {
        Some(ember::core::Variant::Vec2(v)) => v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_touch_check_game_answers_fingers_and_the_mouse() {
    log::set_sink(keep);
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the touch check game loads");
    assert!(p.project.mouse_touch);
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    for _ in 0..3 {
        frame(&mut game, Input::default());
    }
    // The canvas is 640 × 360: the stick's box is (16, 124) to (236, 344),
    // the button (528, 248) to (608, 328).
    let stick = Vec2::new(126.0, 234.0);
    let start = node_position(&game, "Ember");
    frame(&mut game, finger(1, stick, TouchPhase::Started));
    for _ in 0..20 {
        frame(
            &mut game,
            finger(1, stick + Vec2::new(60.0, 0.0), TouchPhase::Moved),
        );
    }
    frame(
        &mut game,
        finger(1, stick + Vec2::new(60.0, 0.0), TouchPhase::Ended),
    );
    let moved = node_position(&game, "Ember");
    assert!(moved.x > start.x + 20.0, "{start} → {moved}");
    assert!((moved.y - start.y).abs() < 1e-3);

    // The mouse presses the button.
    let click = |pressed: bool| Input {
        mouse_pos: Vec2::new(568.0, 288.0),
        mouse_left_pressed: pressed,
        mouse_left_down: pressed,
        mouse_left_released: !pressed,
        ..Default::default()
    };
    frame(&mut game, click(true));
    frame(&mut game, click(false));

    // A tap in the open moves the ember there.
    let open = Vec2::new(400.0, 100.0);
    frame(&mut game, finger(2, open, TouchPhase::Started));
    frame(&mut game, finger(2, open, TouchPhase::Ended));
    frame(&mut game, Input::default());
    assert_eq!(node_position(&game, "Ember"), open);
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());

    let lines = LINES.lock().unwrap().clone();
    for want in ["touch:\tjump", "touch:\ttap ended"] {
        assert!(
            lines.iter().any(|l| l == want),
            "{want:?} not in {lines:#?}"
        );
    }
}
