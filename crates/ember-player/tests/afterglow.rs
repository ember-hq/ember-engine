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

/// Opens the Bench from the hearth (B) and adds `steps` × 50 afterglows.
fn bench(steps: usize) -> Game {
    let mut game = start();
    frame(&mut game, &[], &["bench"]);
    for _ in 0..3 {
        frame(&mut game, &[], &[]);
    }
    for _ in 0..steps {
        frame(&mut game, &[], &["more"]);
    }
    // Let the swarm spawn them (100 a frame) and the stats fill.
    for _ in 0..120 {
        frame(&mut game, &[], &[]);
    }
    game
}

#[test]
fn the_bench_opens_from_the_hearth_and_spawns_afterglows() {
    let mut game = bench(6);
    no_errors(&mut game);
    assert_eq!(game.tree.nodes_in_group("glows").len(), 300);
    assert_eq!(game.tree.nodes_in_group("motes").len(), 48);
    assert!(
        text(&game, "Overlay/Stats").starts_with("300 afterglows"),
        "{}",
        text(&game, "Overlay/Stats")
    );
    assert_eq!(text(&game, "Overlay/Mode"), "one script each, trails off");

    // Trails, one script for all, fewer: all without a script error.
    frame(&mut game, &[], &["trails"]);
    frame(&mut game, &[], &["mode"]);
    frame(&mut game, &[], &["less"]);
    for _ in 0..30 {
        frame(&mut game, &[], &[]);
    }
    no_errors(&mut game);
    assert_eq!(game.tree.nodes_in_group("glows").len(), 250);
    assert_eq!(text(&game, "Overlay/Mode"), "one script for all, trails on");
    let circles = |game: &mut Game| {
        game.rendering_mut().clear_calls();
        game.draw();
        game.rendering()
            .calls()
            .iter()
            .filter(|c| matches!(c, ember::servers::RecordedCall::DrawCircle { .. }))
            .count()
    };
    assert!(
        circles(&mut game) > 250 * 4,
        "trails: {}",
        circles(&mut game)
    );

    // Escape: back to the course, the game's state as it was.
    frame(&mut game, &[], &["back"]);
    for _ in 0..3 {
        frame(&mut game, &[], &[]);
    }
    no_errors(&mut game);
    assert!(
        game.tree
            .root()
            .and_then(|r| game.tree.find(r, "Spark"))
            .is_some()
    );
    assert_eq!(game.tree.nodes_in_group("glows").len(), 0);
}

/// Frame time on mocks for the game's own mode (one script per
/// afterglow): the physics pass (scripts, the `PhysicsWorld` sync and
/// mote overlaps), the process pass and the draw (draw calls recorded,
/// not rendered). Prints the table; fails if 300 afterglows with
/// trails do not fit in a 60 FPS frame. Timed only in release.
#[test]
#[cfg_attr(debug_assertions, ignore = "timing needs --release")]
fn bench_frame_time_on_mocks() {
    use std::time::Instant;
    println!("afterglows  trails  physics ms  process ms  draw ms  total ms");
    let mut at_300_trails = f64::MAX;
    for (count, trails) in [
        (300, false),
        (300, true),
        (1000, false),
        (1000, true),
        (2000, true),
    ] {
        let mut game = bench(count / 50);
        if trails {
            frame(&mut game, &[], &["trails"]);
        }
        for _ in 0..60 {
            frame(&mut game, &[], &[]);
        }
        assert_eq!(game.tree.nodes_in_group("glows").len(), count);
        let frames = 120;
        let (mut physics, mut process, mut draw) = (0.0, 0.0, 0.0);
        for _ in 0..frames {
            let t = Instant::now();
            game.physics_process(DT);
            physics += t.elapsed().as_secs_f64();
            let t = Instant::now();
            game.process(DT);
            process += t.elapsed().as_secs_f64();
            let t = Instant::now();
            game.draw();
            draw += t.elapsed().as_secs_f64();
            game.rendering_mut().clear_calls();
        }
        let ms = |s: f64| s * 1000.0 / frames as f64;
        let total = ms(physics + process + draw);
        println!(
            "{count:10}  {:6}  {:10.2}  {:10.2}  {:7.2}  {total:8.2}",
            if trails { "on" } else { "off" },
            ms(physics),
            ms(process),
            ms(draw)
        );
        no_errors(&mut game);
        if count == 300 && trails {
            at_300_trails = total;
        }
    }
    assert!(
        at_300_trails < 16.7,
        "300 afterglows with trails: {at_300_trails:.2} ms"
    );
}
