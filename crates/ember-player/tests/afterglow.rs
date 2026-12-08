//! Afterglow (AG1, the v0.3 proof game) is a project folder with no
//! Rust: Luau scripts on built-in nodes. These tests play it headless on
//! mocks, through the same path as `ember-player`: a bot runs course 1,
//! the route is saved, an afterglow is bought, and it earns on its own.

use ember::ProjectRun;
use ember::prelude::*;
use ember::scene::{KinematicBody2D, Label2D, SceneLoop, TileMap};
use ember::servers::{MockAudio, MockRenderer};

const AFTERGLOW: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/afterglow");
const DT: f32 = 1.0 / 60.0;

type Game = SceneLoop<MockRenderer, MockAudio>;

fn start() -> Game {
    let (p, assets) = ProjectRun::new(AFTERGLOW).load().expect("afterglow loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    game
}

fn node(game: &Game, path: &str) -> NodeId {
    let root = game.tree.root().unwrap();
    game.tree
        .find(root, path)
        .unwrap_or_else(|| panic!("{path}"))
}

/// One frame with `down` held and `pressed` pressed this frame.
fn frame(game: &mut Game, down: &[&str], pressed: &[&str]) {
    frame_released(game, down, pressed, &[]);
}

fn frame_released(game: &mut Game, down: &[&str], pressed: &[&str], released: &[&str]) {
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
    let actions = &mut game.input_mut().actions;
    actions.down = strings(down);
    actions.pressed = strings(pressed);
    actions.released = strings(released);
    game.process(DT);
    game.physics_process(DT);
}

fn spark(game: &Game) -> &KinematicBody2D {
    game.tree
        .get_as::<KinematicBody2D>(node(game, "Spark"))
        .unwrap()
}

fn text(game: &Game, path: &str) -> String {
    game.tree
        .get_as::<Label2D>(node(game, path))
        .unwrap()
        .text
        .clone()
}

fn embers(game: &Game) -> u64 {
    text(game, "Hud/Embers")
        .strip_prefix("EMBERS ")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{:?}", text(game, "Hud/Embers")))
}

fn no_errors(game: &mut Game) {
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
}

/// The ground's height in tiles under each column of course 1 (0 is a
/// pit), and whether the column is soot.
fn ground(game: &Game) -> Vec<(usize, bool)> {
    let map = game.tree.get_as::<TileMap>(node(game, "Ground")).unwrap();
    let rows = map.rows();
    let width = rows.iter().map(|r| r.chars().count()).max().unwrap();
    (0..width)
        .map(|col| {
            let mut h = 0;
            let mut soot = false;
            for row in (0..rows.len()).rev() {
                match map.cell(col, row) {
                    Some('s') => {
                        soot = true;
                        h += 1;
                    }
                    Some(_) => h += 1,
                    None => break,
                }
            }
            (h, soot)
        })
        .collect()
}

/// Holds right and jumps when a step, a pit or soot is just ahead: a
/// short hop (the button let go early) up a step, a full jump over a pit
/// or soot. Stops when the run is banked or `limit` seconds pass, and
/// returns the seconds the run took, gate to gate.
fn bot_run(game: &mut Game, limit: f32) -> Option<f32> {
    let ground = ground(game);
    let mut t = 0.0;
    let mut run_started = None;
    let mut holding = 0; // frames left to hold the jump button
    while t < limit {
        let s = spark(game);
        let x = s.transform.position.x;
        let here = ground[(x / 12.0) as usize].0;
        let ahead = ground[((x + 14.0) / 12.0) as usize];
        let pit = ahead.0 == 0 || ahead.1;
        let step = !pit && ahead.0 > here;
        if s.is_on_floor() && holding == 0 && (pit || step) {
            holding = if pit {
                40
            } else {
                9 + 8 * (ahead.0 - here - 1)
            };
            frame(game, &["right", "jump"], &["jump"]);
        } else if holding > 1 {
            holding -= 1;
            frame(game, &["right", "jump"], &[]);
        } else if holding == 1 {
            holding = 0;
            frame_released(game, &["right"], &[], &["jump"]);
        } else {
            frame(game, &["right"], &[]);
        }
        t += DT;
        let running = !text(game, "Hud/Clock").is_empty();
        match run_started {
            None if running => run_started = Some(t),
            Some(_) if !running && !text(game, "Hud/Best").is_empty() => {
                return run_started.map(|s| t - s);
            }
            Some(_) if !running => run_started = None,
            _ => {}
        }
    }
    None
}

#[test]
fn afterglow_loads_and_idles_without_script_errors() {
    let mut game = start();
    for _ in 0..120 {
        frame(&mut game, &[], &[]);
    }
    no_errors(&mut game);
    let s = spark(&game);
    assert!(s.is_on_floor(), "the spark stands in the hearth");
    assert_eq!(embers(&game), 0);
    assert_eq!(text(&game, "Shop/Glow/Cost"), "finish a run");
    assert_eq!(text(&game, "Shop/Value/Cost"), "10");
    assert!(game.tree.nodes_in_group("motes").len() >= 20);
}

#[test]
fn a_bot_clears_course_one_and_its_afterglow_earns() {
    let mut game = start();
    let took = bot_run(&mut game, 40.0);
    no_errors(&mut game);
    let took = took.unwrap_or_else(|| {
        panic!(
            "the bot did not finish; the spark is at {:?}",
            spark(&game).transform.position
        )
    });
    assert!(took < 30.0, "{took}");
    let after_run = embers(&game);
    assert!(after_run >= 15, "motes and the finish bonus: {after_run}");
    assert!(text(&game, "Hud/Best").starts_with("BEST "));
    // Back at the hearth.
    assert!(spark(&game).transform.position.x < 100.0);

    // Walk to the Afterglow pedestal.
    let pedestal = game.tree.global_position(node(&game, "Shop/Glow"));
    for _ in 0..240 {
        let x = spark(&game).transform.position.x;
        if (x - pedestal.x).abs() < 3.0 {
            break;
        }
        let dir = if x < pedestal.x { "right" } else { "left" };
        frame(&mut game, &[dir], &[]);
    }
    for _ in 0..20 {
        frame(&mut game, &[], &[]);
    }
    frame(&mut game, &[], &["use"]);
    frame(&mut game, &[], &[]);
    frame(&mut game, &[], &[]);
    no_errors(&mut game);
    assert_eq!(text(&game, "Shop/Glow/Title"), "AFTERGLOW 1");
    let glows = game.tree.nodes_in_group("glows");
    assert_eq!(glows.len(), 1, "one afterglow spawned");
    let bought = embers(&game);
    assert_eq!(bought, after_run - 15, "the first afterglow costs 15");

    // Stand still for two loops of the route: the afterglow earns.
    for _ in 0..(60.0 * took * 2.0) as usize {
        frame(&mut game, &[], &[]);
    }
    no_errors(&mut game);
    assert!(
        embers(&game) >= bought + 20,
        "the afterglow gathered motes: {} → {}",
        bought,
        embers(&game)
    );
    assert!(text(&game, "Hud/Rate").contains("1 afterglow"));
}
