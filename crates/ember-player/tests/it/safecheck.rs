//! The safe area check's game (`crates/ember-player/safecheck`, v0.5 H2)
//! runs headless: a run from its folder pretends to be a phone held
//! sideways and keeps the HUD clear of it; an export does not pretend,
//! but follows the insets a phone's browser gives. No script fails.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::Variant;
use ember::core::math::{Insets, Rect};
use ember::input::{Input, InputSink};
use ember::scene::SceneLoop;
use ember::servers::{MockAudio, MockRenderer};

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/safecheck");

fn game(dev: bool) -> SceneLoop<MockRenderer, MockAudio> {
    let (p, assets) = ProjectRun::new(GAME)
        .dev_run(dev)
        .load()
        .expect("the safe area check game loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    // The project's own window: 852 × 393, a phone's shape.
    game.resize(852.0, 393.0);
    game
}

fn frames(game: &mut SceneLoop<MockRenderer, MockAudio>, n: usize) {
    for _ in 0..n {
        game.set_input(Input::default());
        game.process(1.0 / 60.0);
        game.draw();
    }
}

fn text(game: &SceneLoop<MockRenderer, MockAudio>, path: &str) -> String {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, path).unwrap();
    match game.tree.get(id).unwrap().get_property("text") {
        Some(Variant::String(s)) => s,
        other => panic!("{other:?}"),
    }
}

fn near(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.5
        && (a.y - b.y).abs() < 0.5
        && (a.w - b.w).abs() < 0.5
        && (a.h - b.h).abs() < 0.5
}

#[test]
fn a_run_from_the_folder_pretends_to_be_a_phone() {
    let mut game = game(true);
    frames(&mut game, 3);
    // The canvas grows to 390 × 180 (fit: Both); 59 window pixels each
    // side and 21 at the bottom are 27 and 9.6 canvas units.
    let scale = 393.0 / 180.0;
    let (side, bottom) = (59.0 / scale, 21.0 / scale);
    let want = Rect::new(side, 0.0, 390.0 - 2.0 * side, 180.0 - bottom);
    assert!(near(game.safe_area(), want), "{:?}", game.safe_area());
    assert_eq!(game.tree.safe_area(), Some(game.safe_area()));
    assert_eq!(text(&game, "Hud/Ui/Area"), "safe 27,0 336x170 landscape");
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
}

#[test]
fn an_export_follows_the_phone_and_pretends_nothing() {
    let mut game = game(false);
    frames(&mut game, 2);
    assert_eq!(game.tree.safe_area(), None);
    assert_eq!(text(&game, "Hud/Ui/Area"), "safe 0,0 390x180 landscape");
    // A phone's browser says where its notch is.
    game.set_safe_insets(Insets::new(0.0, 0.0, 0.0, 131.0));
    frames(&mut game, 2);
    assert_eq!(text(&game, "Hud/Ui/Area"), "safe 60,0 330x180 landscape");
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
}
