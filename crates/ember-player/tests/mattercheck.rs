//! The matter check's game (`crates/ember-player/mattercheck`, ADR-153)
//! runs headless: the fire dries and lights its logs, the poured water and
//! the walker's tracks are there, a night freezes the pond, the walker walks,
//! jumps, stops at a post and falls into a hole, the same frames make the
//! same yard, and no script fails.

use ember::MainLoop;
use ember::ProjectRun;
use ember::input::{Input, InputSink};
use ember::prelude::Vec2;
use ember::scene::{KinematicBody2D, Matter2D, SceneLoop};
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

/// Where the walker's soles are, and whether he stands.
fn walker(game: &Game) -> (Vec2, bool) {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, "Walker").unwrap();
    let body = game.tree.get_as::<KinematicBody2D>(id).unwrap();
    let at = game.tree.global_transform(id).translation;
    (at + Vec2::new(0.0, 12.0), body.is_on_floor())
}

/// `n` frames with an action held from the first one.
fn hold(game: &mut Game, action: &str, n: usize) {
    for i in 0..n {
        let actions = &mut game.input_mut().actions;
        actions.down = vec![action.into()];
        actions.pressed = if i == 0 {
            vec![action.into()]
        } else {
            Vec::new()
        };
        game.physics_process(1.0 / 60.0);
        game.process(1.0 / 60.0);
    }
    let actions = &mut game.input_mut().actions;
    (actions.down, actions.pressed) = (Vec::new(), Vec::new());
}

#[test]
fn the_walker_walks_jumps_stops_and_falls() {
    let mut game = start(false);
    frame(&mut game, 400);
    let (at, stands) = walker(&game);
    assert!(stands && (90.0..97.0).contains(&at.x), "{at}");
    let id = game.tree.find(game.tree.root().unwrap(), "Matter").unwrap();
    // His boots left packed snow behind him.
    let tracks = |game: &mut Game| {
        let world = game.tree.get_as_mut::<Matter2D>(id).unwrap().world();
        let top = |x: i32| world.surface(x).unwrap() as i32;
        (95..150)
            .filter(|&x| world.look(x, top(x)).unwrap().name == "packed snow")
            .count()
    };
    assert!(
        (10..30).contains(&tracks(&mut game)),
        "{}",
        tracks(&mut game)
    );
    // A jump: about a metre, and down again.
    let ground = at.y;
    hold(&mut game, "jump", 18);
    let (up, stands) = walker(&game);
    assert!(!stands && (18.0..32.0).contains(&(ground - up.y)), "{up}");
    frame(&mut game, 60);
    assert!((walker(&game).0.y - ground).abs() < 1.5);
    // Over the logs of the fire, until the wet heap behind it is too steep
    // or his head meets the roof of the lean-to: a wall.
    hold(&mut game, "right", 300);
    let (at, stands) = walker(&game);
    assert!(stands && (190.0..223.0).contains(&at.x), "{at}");
    // The ground dug away under him.
    let world = game.tree.get_as_mut::<Matter2D>(id).unwrap().world();
    world.dig_circle(at.x, at.y + 6.0, 12.0, true);
    frame(&mut game, 60);
    let (down, stands) = walker(&game);
    assert!(stands && down.y > at.y + 8.0, "{at} to {down}");
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
}

/// It snows for 15 seconds, he slips off the edge of his own hollow, and
/// wades back out of it.
#[test]
fn he_gets_out_of_the_snow_that_fell() {
    let mut game = start(false);
    frame(&mut game, 5);
    hold(&mut game, "right", 1);
    frame(&mut game, 4);
    hold(&mut game, "snow", 1);
    frame(&mut game, 889);
    hold(&mut game, "snow", 1);
    frame(&mut game, 399);
    hold(&mut game, "right", 40);
    frame(&mut game, 5);
    let from = walker(&game).0.x;
    hold(&mut game, "left", 170);
    let (at, _) = walker(&game);
    println!("from {from} to {}", at.x);
    assert!(from > 145.0 && at.x < 100.0, "from {from} to {at}");
    // And up on the right of the pond again, where the snow lies deep.
    hold(&mut game, "right", 170);
    let (back, _) = walker(&game);
    assert!(back.x > at.x + 40.0, "from {at} to {back}");
}

#[test]
fn the_yard_lives_and_is_the_same_twice() {
    let run = || {
        let mut game = start(false);
        frame(&mut game, 1200);
        assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
        let found = names(&mut game);
        ((hash(&mut game), walker(&game).0.to_array()), found)
    };
    let (hash, found) = run();
    println!("{found:?}");
    assert!(found["packed snow"] > 5, "tracks");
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
