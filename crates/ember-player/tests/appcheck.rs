//! The app-life check's game (`crates/ember-player/appcheck`, v0.5 H3,
//! ADR-123) runs headless: it saves when hidden and when closed, pauses
//! and goes quiet while hidden (its project asks), grows its saplings by
//! the time away when it comes back and when it starts again, and no
//! script fails. Its own test binary: it sets the log's sink.

use ember::MainLoop;
use ember::ProjectRun;
use ember::assets::storage::Storage;
use ember::core::log::{self, Level};
use ember::input::{AppState, Input, InputSink, Key};
use ember::scene::SceneLoop;
use ember::servers::{AudioServer, MockAudio, MockRenderer};
use std::cell::Cell;
use std::sync::Mutex;

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/appcheck");

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep(level: Level, line: &str) {
    if level == Level::Info {
        LINES.lock().unwrap().push(line.to_string());
    } else {
        panic!("{level:?}: {line}");
    }
}

thread_local! {
    static NOW: Cell<f64> = const { Cell::new(1_000_000.0) };
}

fn clock() -> Option<f64> {
    Some(NOW.get())
}

type Game = SceneLoop<MockRenderer, MockAudio>;

fn start(store: &Storage) -> Game {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the app check game loads");
    assert!(p.project.pause_when_hidden && p.project.mute_when_hidden);
    let mut game =
        p.with_storage(store.clone())
            .playing(MockRenderer::new(), MockAudio::new(), assets);
    game.tree.app_life_mut().set_clock(clock);
    assert!(game.init());
    game
}

fn frame(game: &mut Game, input: Input) {
    game.set_input(input);
    game.process(1.0 / 60.0);
    game.draw();
}

fn app(app: AppState) -> Input {
    Input {
        app,
        ..Default::default()
    }
}

fn radius(game: &Game, sapling: u32) -> f64 {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, &format!("Sapling{sapling}")).unwrap();
    match game.tree.get(id).unwrap().get_property("radius") {
        Some(ember::core::Variant::Float(r)) => r,
        other => panic!("{other:?}"),
    }
}

fn said(want: &str) -> bool {
    LINES.lock().unwrap().iter().any(|l| l == want)
}

#[test]
fn the_app_check_game_grows_its_saplings_while_away() {
    log::set_sink(keep);
    let dir = std::env::temp_dir().join(format!("ember-appcheck-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Storage::in_dir("ember-app-check", &dir);

    let mut game = start(&store);
    frame(&mut game, Input::default());
    assert!(
        radius(&game, 1) > 4.9 && radius(&game, 1) < 5.1,
        "a seedling"
    );
    assert_eq!(radius(&game, 2), 0.0, "not planted");
    let space = Input {
        keys_pressed: vec![Key::Space],
        keys_down: vec![Key::Space],
        ..Default::default()
    };
    frame(&mut game, space);
    frame(&mut game, Input::default());
    assert!(radius(&game, 2) > 0.0, "Space planted the second");
    assert!(said("app:\tplanted sapling 2"));

    // To the background: saved, paused, quiet.
    let hidden = AppState {
        hidden: true,
        focused: false,
        quitting: false,
    };
    frame(&mut game, app(hidden));
    assert!(said("app:\tsaved on pause"));
    assert!(store.contains("grove"));
    assert!(game.tree.paused());
    assert_eq!(game.audio().master_volume(), 0.0);
    let before = radius(&game, 1);
    for _ in 0..30 {
        frame(&mut game, app(hidden));
    }
    assert_eq!(radius(&game, 1), before, "nothing grows while paused");

    // Ten minutes later: ten rings.
    NOW.set(NOW.get() + 600.0);
    frame(&mut game, app(AppState::default()));
    assert!(!game.tree.paused());
    assert_eq!(game.audio().master_volume(), 1.0);
    assert!(said("app:\tback after 10 min 00 s: the saplings grew"));
    assert_eq!(radius(&game, 1), 24.0, "full size");

    // Closed: saved once more.
    let closing = AppState {
        quitting: true,
        ..AppState::default()
    };
    frame(&mut game, app(closing));
    assert!(said("app:\tsaved on quit"));
    game.finalize();
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());

    // Opened again an hour later: the second sapling grew meanwhile.
    NOW.set(NOW.get() + 3600.0);
    let mut again = start(&store);
    frame(&mut again, Input::default());
    assert!(said("app:\taway 1 h 00 min: the saplings grew"));
    assert_eq!(radius(&again, 2), 24.0);
    assert_eq!(radius(&again, 3), 0.0, "still not planted");
    assert_eq!(again.tree.take_script_errors(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&dir);
}
