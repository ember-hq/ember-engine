//! The matter check's game (`crates/ember-player/mattercheck`, ADR-153)
//! runs headless: the fire dries and lights its logs, the poured water and
//! the boot marks are there, a night freezes the pond, the hands put and
//! dig, the same frames make the same yard, and no script fails.

use ember::MainLoop;
use ember::ProjectRun;
use ember::input::{Input, InputSink};
use ember::scene::{Matter2D, SceneLoop};
use ember::servers::{MockAudio, MockRenderer};

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/mattercheck");

type Game = SceneLoop<MockRenderer, MockAudio>;

fn start(night: bool) -> Game {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the matter check loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    if night {
        frame(&mut game, 1);
        game.input_mut().actions.pressed = vec!["night".into()];
        game.process(1.0 / 60.0);
        game.input_mut().actions.pressed = Vec::new();
    }
    game
}

fn step(game: &mut Game, input: Input) {
    game.set_input(input);
    game.physics_process(1.0 / 60.0);
    game.process(1.0 / 60.0);
    game.draw();
}

fn frame(game: &mut Game, n: usize) {
    for _ in 0..n {
        step(game, Input::default());
    }
}

/// How many pixels are called each name.
fn names(game: &mut Game) -> std::collections::BTreeMap<&'static str, u32> {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, "Matter").unwrap();
    let world = game.tree.get_as_mut::<Matter2D>(id).unwrap().world();
    let mut out = std::collections::BTreeMap::new();
    for y in 0..world.h as i32 {
        for x in 0..world.w as i32 {
            if let Some(look) = world.look(x, y) {
                *out.entry(look.name).or_default() += 1;
            }
        }
    }
    out
}

fn hash(game: &mut Game) -> u32 {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, "Matter").unwrap();
    game.tree.get_as_mut::<Matter2D>(id).unwrap().world().hash()
}

#[test]
fn the_yard_lives_and_is_the_same_twice() {
    let run = || {
        let mut game = start(false);
        frame(&mut game, 1200);
        assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
        let found = names(&mut game);
        (hash(&mut game), found)
    };
    let (hash, found) = run();
    println!("{found:?}");
    assert!(found["packed snow"] > 5, "boot marks");
    assert!(found["ember"] > 20, "the fire burns");
    assert!(found["water"] > 300, "the pond");
    assert_eq!(run().0, hash);
}

/// How thick the ice is on the middle of the pond, in pixels: from its level
/// (row 143) down, over 40 columns.
fn pond_ice(game: &mut Game) -> f32 {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, "Matter").unwrap();
    let world = game.tree.get_as_mut::<Matter2D>(id).unwrap().world();
    let icy = |x: i32, y: i32| world.look(x, y).is_some_and(|l| l.name == "ice");
    let n = (34..74)
        .map(|x| (143..150).filter(|&y| icy(x, y)).count())
        .sum::<usize>();
    n as f32 / 40.0
}

#[test]
fn a_night_freezes_the_pond() {
    let mut game = start(true);
    assert_eq!(pond_ice(&mut game), 0.0);
    frame(&mut game, 216 * 60);
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
    let thick = pond_ice(&mut game);
    println!("{thick} pixels of ice");
    assert!((1.5..=3.0).contains(&thick), "{thick} pixels of ice");
}
