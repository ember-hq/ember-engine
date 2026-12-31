//! The app's life in a `SceneLoop` (v0.5 H3, ADR-123): nodes hear the
//! game hide, come back, lose the focus and close; the tree pauses and
//! the sound goes quiet as the project asks; the time the game was last
//! seen is kept for the next start.

use ember_assets::storage::Storage;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_input::{AppState, Input, InputSink};
use ember_scene::prelude::*;
use ember_scene::{APP_LAST_SEEN_KEY, AppEvent, AppLifeSettings};
use ember_servers::{AudioServer, MockAudio, MockRenderer};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<Vec<String>>>;

/// Writes down every app event it hears, and counts its frames.
struct Ear {
    heard: Heard,
}

impl Object for Ear {
    fn class_name() -> &'static str {
        "Ear"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl NodeName for Ear {
    fn name(&self) -> &str {
        "Ear"
    }
    fn set_name(&mut self, _: String) {}
}

impl Node for Ear {
    fn process(&mut self, _dt: f32, _ctx: &mut NodeContext) {
        self.heard.lock().unwrap().push("frame".into());
    }
    fn app_event(&mut self, event: AppEvent, ctx: &mut NodeContext) {
        let paused = ctx.tree().paused();
        let line = match event {
            AppEvent::Paused => format!("paused (tree paused: {paused})"),
            AppEvent::Resumed { away } => format!("resumed after {away}"),
            AppEvent::FocusChanged(f) => format!("focus {f}"),
            AppEvent::Quitting => "quitting".into(),
        };
        self.heard.lock().unwrap().push(line);
    }
}

thread_local! {
    /// A clock each test moves (seconds since 1970).
    static NOW: Cell<f64> = const { Cell::new(1_000.0) };
}

fn test_clock() -> Option<f64> {
    Some(NOW.get())
}

fn set_now(seconds: f64) {
    NOW.set(seconds);
}

fn new_game(heard: &Heard) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::new();
    let root = tree.insert(Ear {
        heard: Arc::clone(heard),
    });
    tree.set_root(root);
    tree.app_life_mut().set_clock(test_clock);
    SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    )
}

fn frame(game: &mut SceneLoop<MockRenderer, MockAudio>, app: AppState) {
    game.set_input(Input {
        app,
        ..Default::default()
    });
    game.process(1.0 / 60.0);
}

fn hidden() -> AppState {
    AppState {
        hidden: true,
        focused: false,
        quitting: false,
    }
}

fn take(heard: &Heard) -> Vec<String> {
    std::mem::take(&mut *heard.lock().unwrap())
        .into_iter()
        .filter(|l| l != "frame")
        .collect()
}

fn temp_store(name: &str) -> Storage {
    let dir = std::env::temp_dir().join(format!("ember-app-life-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Storage::in_dir("test", dir)
}

#[test]
fn a_game_hears_itself_hide_and_come_back_with_the_time_away() {
    set_now(1000.0);
    let heard = Heard::default();
    let mut game = new_game(&heard);
    assert!(game.init());
    frame(&mut game, AppState::default());
    assert!(take(&heard).is_empty(), "nothing changed");

    frame(&mut game, hidden());
    assert_eq!(take(&heard), ["focus false", "paused (tree paused: false)"]);
    assert!(game.tree.app_life().is_paused());

    // Back after a night away.
    set_now(29_800.0);
    assert_eq!(game.tree.app_life().time_away(), 28_800.0, "so far");
    frame(&mut game, AppState::default());
    assert_eq!(take(&heard), ["resumed after 28800", "focus true"]);
    assert_eq!(game.tree.app_life().time_away(), 28_800.0);
    assert!(!game.tree.paused(), "nothing asked for a pause");
}

#[test]
fn the_project_can_pause_the_tree_and_mute_the_sound_while_hidden() {
    set_now(5000.0);
    let heard = Heard::default();
    let mut game = new_game(&heard).with_app_life(AppLifeSettings {
        pause_when_hidden: true,
        mute_when_hidden: true,
    });
    assert!(game.init());
    frame(&mut game, AppState::default());
    take(&heard);

    frame(&mut game, hidden());
    // The node heard the pause before the tree was paused: it may save
    // or play a last sound.
    assert_eq!(take(&heard), ["focus false", "paused (tree paused: false)"]);
    assert!(game.tree.paused());
    assert_eq!(game.audio().master_volume(), 0.0);

    // While paused, a pausable node does not run.
    frame(&mut game, hidden());
    assert!(heard.lock().unwrap().is_empty(), "no frame while paused");

    frame(&mut game, AppState::default());
    assert!(!game.tree.paused(), "woken");
    assert_eq!(game.audio().master_volume(), 1.0, "the volume is back");
    let lines = std::mem::take(&mut *heard.lock().unwrap());
    assert_eq!(lines, ["resumed after 0", "focus true", "frame"]);
}

#[test]
fn a_game_paused_by_itself_stays_paused_after_a_trip_away() {
    let heard = Heard::default();
    let mut game = new_game(&heard).with_app_life(AppLifeSettings {
        pause_when_hidden: true,
        mute_when_hidden: false,
    });
    assert!(game.init());
    game.tree.set_paused(true);
    frame(&mut game, hidden());
    frame(&mut game, AppState::default());
    assert!(game.tree.paused(), "the game's own pause is kept");
}

#[test]
fn closing_is_heard_once_and_the_last_seen_time_is_kept_for_the_next_start() {
    set_now(10_000.0);
    let store = temp_store("close");
    let heard = Heard::default();
    let mut game = new_game(&heard).with_app_storage(store.clone());
    assert!(game.init());
    assert_eq!(game.tree.app_life().time_away(), 0.0, "never ran before");
    let closing = AppState {
        quitting: true,
        ..AppState::default()
    };
    set_now(10_100.0);
    frame(&mut game, closing);
    frame(&mut game, closing);
    assert_eq!(take(&heard), ["quitting"]);
    assert_eq!(store.load::<f64>(APP_LAST_SEEN_KEY), Some(10_100.0));
    game.finalize();

    // Opened again an hour later: `time_away` says so from the start.
    set_now(13_700.0);
    let mut again = new_game(&heard).with_app_storage(store.clone());
    assert!(again.init());
    assert_eq!(again.tree.app_life().time_away(), 3600.0);
    assert_eq!(
        store.load::<f64>(APP_LAST_SEEN_KEY),
        Some(13_700.0),
        "started now"
    );
    let _ = std::fs::remove_dir_all(store.dir());
}

#[test]
fn a_pause_writes_the_last_seen_time() {
    set_now(20_000.0);
    let store = temp_store("pause");
    let heard = Heard::default();
    let mut game = new_game(&heard).with_app_storage(store.clone());
    assert!(game.init());
    set_now(20_050.0);
    frame(&mut game, hidden());
    assert_eq!(store.load::<f64>(APP_LAST_SEEN_KEY), Some(20_050.0));
    let _ = std::fs::remove_dir_all(store.dir());
}
