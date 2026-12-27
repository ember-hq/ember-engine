//! The carve check's game (`crates/ember-player/carvecheck`, v0.5 C1)
//! runs headless: clicks on the trunk bite it from the clicked side, a
//! click on a log saws it in two, the old log starts notched from its
//! `carved_mask`, and no script fails. Its own test binary: it sets the
//! log's sink.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::log::{self, Level};
use ember::input::{Input, InputSink};
use ember::prelude::Vec2;
use ember::scene::{CarvableSprite, SceneLoop};
use ember::servers::{MockAudio, MockRenderer};
use std::sync::Mutex;

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/carvecheck");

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

/// A left click at a point of the 320 × 180 world (the mock screen is
/// the game's own size, so screen and world agree).
fn click(game: &mut SceneLoop<MockRenderer, MockAudio>, at: Vec2) {
    let down = |pressed: bool| Input {
        mouse_pos: at,
        mouse_left_pressed: pressed,
        mouse_left_down: pressed,
        mouse_left_released: !pressed,
        ..Default::default()
    };
    frame(game, down(true));
    frame(game, down(false));
}

fn carvable<'a>(game: &'a SceneLoop<MockRenderer, MockAudio>, path: &str) -> &'a CarvableSprite {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, path).unwrap();
    game.tree.get_as::<CarvableSprite>(id).unwrap()
}

#[test]
fn the_carve_check_game_chops_and_saws() {
    log::set_sink(keep);
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the carve check game loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    for _ in 0..3 {
        frame(&mut game, Input::default());
    }
    let whole = carvable(&game, "Tree/Trunk").area();
    assert_eq!(whole, 28 * 134);
    let log_area = carvable(&game, "Log").area();
    assert_eq!(log_area, 112 * 22);
    assert!(carvable(&game, "OldLog").area() < log_area, "notched");

    // Four strokes from the left at the trunk's foot, then four from the
    // right: the left side loses wood first.
    for _ in 0..4 {
        click(&mut game, Vec2::new(40.0, 130.0));
    }
    let trunk = carvable(&game, "Tree/Trunk");
    let left_bitten = whole - trunk.area();
    assert!(left_bitten > 20, "{left_bitten}");
    // The strokes land around picture y 114 (world 130, the picture's top
    // at world 16): the left half lost wood there, the right half none.
    let half = |t: &CarvableSprite, x0: u32| 14 * 30 - t.count_solid(x0, 100, 14, 30);
    assert!(half(trunk, 0) > 20, "{}", half(trunk, 0));
    assert_eq!(half(trunk, 14), 0);
    for _ in 0..4 {
        click(&mut game, Vec2::new(100.0, 130.0));
    }
    let trunk = carvable(&game, "Tree/Trunk");
    assert!(half(trunk, 14) > 20, "{}", half(trunk, 14));

    // A saw cut through the lower log: it splits in two.
    click(&mut game, Vec2::new(200.0, 137.0));
    frame(&mut game, Input::default());
    let kept = carvable(&game, "Log").area();
    assert!(kept < log_area);
    let root = game.tree.root().unwrap();
    let piece = game.tree.find(root, "Log_1").expect("the sawn-off piece");
    let piece = game.tree.get_as::<CarvableSprite>(piece).unwrap();
    assert!(kept + piece.area() < log_area, "the kerf is gone");
    assert!(kept + piece.area() > log_area - 2 * 22 * 3);
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());

    let lines = LINES.lock().unwrap().clone();
    for want in ["carve:\tsaw\tLog", "carve:\tsplit\tLog_1"] {
        assert!(
            lines.iter().any(|l| l.starts_with(want)),
            "{want:?} not in {lines:#?}"
        );
    }
}
