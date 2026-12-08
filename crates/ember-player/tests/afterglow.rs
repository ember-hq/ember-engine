//! Afterglow (the v0.3 proof game) is a project folder with no Rust:
//! Luau scripts on built-in nodes. These tests play it headless on mocks,
//! through the same path as `ember-player`: the hearth opens, a bot runs
//! course 1 through its door, the route is saved, an afterglow is bought
//! at the door and earns while the spark is elsewhere; Bellows' decks
//! carry the spark; the Chimney is too tall for one jump.

use ember::ProjectRun;
use ember::prelude::*;
use ember::scene::{KinematicBody2D, Label2D, PathFollow2D, SceneLoop, TileMap};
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

fn has(game: &Game, path: &str) -> bool {
    game.tree
        .root()
        .and_then(|r| game.tree.find(r, path))
        .is_some()
}

/// Changes scene the way a door does, and lets it settle.
fn goto(game: &mut Game, scene: &str) {
    game.tree.change_scene(scene);
    for _ in 0..3 {
        frame(game, &[], &[]);
    }
}

fn idle(game: &mut Game, frames: usize) {
    for _ in 0..frames {
        frame(game, &[], &[]);
    }
}

/// Walks to `path`'s x, stops, and presses Use.
fn walk_and_use(game: &mut Game, path: &str) {
    let target = game.tree.global_position(node(game, path)).x;
    for _ in 0..600 {
        let x = spark(game).transform.position.x;
        if (x - target).abs() < 3.0 {
            break;
        }
        let dir = if x < target { "right" } else { "left" };
        frame(game, &[dir], &[]);
    }
    idle(game, 20);
    frame(game, &[], &["use"]);
    idle(game, 3);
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

fn spark_mut(game: &mut Game) -> &mut KinematicBody2D {
    let id = node(game, "Spark");
    game.tree.get_as_mut::<KinematicBody2D>(id).unwrap()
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
/// or soot. Stops when the run is banked (the spark is sent home to the
/// hearth) or `limit` seconds pass, and returns the seconds the run
/// took, gate to gate.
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
        if has(game, "Doors") {
            return run_started.map(|s| t - s);
        }
        let running = !text(game, "Hud/Clock").is_empty();
        match run_started {
            None if running => run_started = Some(t),
            Some(_) if !running => run_started = None,
            _ => {}
        }
    }
    None
}

#[test]
fn the_hearth_opens_with_its_doors_and_shop() {
    let mut game = start();
    idle(&mut game, 120);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor(), "the spark stands in the hearth");
    assert_eq!(embers(&game), 0);
    assert_eq!(text(&game, "Shop/Value/Cost"), "10");
    assert_eq!(text(&game, "Shop/Double/Cost"), "150");
    assert_eq!(text(&game, "Doors/Glow1/Cost"), "finish a run");
    assert_eq!(text(&game, "Doors/Door1/Name"), "1 ASH STEPS");
    assert_eq!(text(&game, "Doors/Door1/Info"), "no route yet");
    assert_eq!(text(&game, "Doors/Door2/Info"), "finish ash steps");
    assert_eq!(text(&game, "Doors/Door3/Info"), "finish bellows");
    // A shut door does not open.
    walk_and_use(&mut game, "Doors/Door2");
    no_errors(&mut game);
    assert!(has(&game, "Doors"), "still in the hearth");
}

#[test]
fn a_run_through_door_one_buys_an_afterglow_that_earns_everywhere() {
    let mut game = start();
    walk_and_use(&mut game, "Doors/Door1");
    no_errors(&mut game);
    assert!(has(&game, "StartGate"), "in course 1");
    assert!(game.tree.nodes_in_group("motes").len() >= 20);

    let took = bot_run(&mut game, 40.0);
    no_errors(&mut game);
    let took = took.unwrap_or_else(|| {
        panic!(
            "the bot did not finish; the spark is at {:?}",
            spark(&game).transform.position
        )
    });
    assert!(took < 30.0, "{took}");
    idle(&mut game, 3);
    let after_run = embers(&game);
    assert!(after_run >= 15, "motes and the finish bonus: {after_run}");
    // Home, at door 1, which shows the best time; door 2 opens.
    let door = game.tree.global_position(node(&game, "Doors/Door1")).x;
    assert!((spark(&game).transform.position.x - door).abs() < 4.0);
    assert!(text(&game, "Doors/Door1/Info").contains("best "));
    assert!(
        !text(&game, "Doors/Door1/Info").contains('+'),
        "no income yet"
    );
    assert_eq!(text(&game, "Doors/Door2/Info"), "no route yet");

    // Buy course 1's first afterglow at its door.
    walk_and_use(&mut game, "Doors/Glow1");
    no_errors(&mut game);
    assert!(text(&game, "Doors/Glow1/Title").ends_with(" 1"));
    let bought = embers(&game);
    assert_eq!(bought, after_run - 15, "the first afterglow costs 15");
    assert_eq!(
        game.tree.nodes_in_group("glows").len(),
        0,
        "none in the hearth"
    );

    // In the hearth, course 1 earns by the formula: two loops of its route.
    idle(&mut game, (60.0 * took * 2.0) as usize);
    no_errors(&mut game);
    let off_screen = embers(&game);
    assert!(
        off_screen >= bought + 10,
        "earned off screen: {bought} → {off_screen}"
    );
    assert!(text(&game, "Doors/Door1/Info").contains("/s"));
    assert!(text(&game, "Hud/Rate").contains("1 afterglow"));

    // In course 1 the afterglow runs the route for real, and earns.
    walk_and_use(&mut game, "Doors/Door1");
    assert!(has(&game, "StartGate"));
    idle(&mut game, 3);
    assert_eq!(game.tree.nodes_in_group("glows").len(), 1);
    let entered = embers(&game);
    idle(&mut game, (60.0 * took * 2.0) as usize);
    no_errors(&mut game);
    assert!(
        embers(&game) >= entered + 10,
        "the afterglow gathered motes: {entered} → {}",
        embers(&game)
    );

    // R: home, to door 1.
    frame(&mut game, &[], &["restart"]);
    idle(&mut game, 3);
    assert!(has(&game, "Doors"));

    // Save up and buy the double jump: a second jump in the air climbs
    // higher than one jump.
    let single = jump_height(&mut game, false);
    for _ in 0..60 * 600 {
        if embers(&game) >= 150 {
            break;
        }
        frame(&mut game, &[], &[]);
    }
    walk_and_use(&mut game, "Shop/Double");
    no_errors(&mut game);
    assert_eq!(text(&game, "Shop/Double/Cost"), "[up] owned");
    let double = jump_height(&mut game, true);
    assert!(single < 45.0, "one jump: {single}");
    assert!(double > single + 20.0, "{single} → {double}");
}

/// Jumps from where the spark stands (holding the button), and with
/// `twice` jumps again at the top. Returns the height climbed in pixels.
fn jump_height(game: &mut Game, twice: bool) -> f32 {
    idle(game, 10);
    let y0 = spark(game).transform.position.y;
    let mut top = y0;
    frame(game, &["jump"], &["jump"]);
    let mut jumped_again = !twice;
    for _ in 0..90 {
        let rising = spark(game).velocity.y < 0.0;
        if !jumped_again && !rising {
            jumped_again = true;
            frame(game, &["jump"], &["jump"]);
        } else {
            frame(game, &["jump"], &[]);
        }
        top = top.min(spark(game).transform.position.y);
    }
    frame_released(game, &[], &[], &["jump"]);
    idle(game, 30);
    y0 - top
}

#[test]
fn bellows_decks_move_and_carry_the_spark() {
    let mut game = start();
    goto(&mut game, "scenes/course2.escene");
    idle(&mut game, 60);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor());
    assert!(game.tree.nodes_in_group("motes").len() >= 15);

    let lift = node(&game, "Bellows1/Lift");
    let deck_x = |game: &Game| {
        game.tree
            .global_position(node(game, "Bellows1/Lift/Deck"))
            .x
    };
    let before = game.tree.get_as::<PathFollow2D>(lift).unwrap().progress;
    let x0 = deck_x(&game);
    idle(&mut game, 30);
    assert!(game.tree.get_as::<PathFollow2D>(lift).unwrap().progress != before);
    assert!(deck_x(&game) != x0, "the deck slides");

    // Drop the spark onto the deck: it rides along, above the pit.
    let deck = game.tree.global_position(node(&game, "Bellows1/Lift/Deck"));
    let s = spark_mut(&mut game);
    s.transform.position = deck - Vec2::new(0.0, 12.0);
    s.velocity = Vec2::ZERO;
    idle(&mut game, 10);
    assert!(spark(&game).is_on_floor(), "standing on the deck");
    let (sx, dx) = (spark(&game).transform.position.x, deck_x(&game));
    idle(&mut game, 40);
    no_errors(&mut game);
    let moved = spark(&game).transform.position.x - sx;
    let deck_moved = deck_x(&game) - dx;
    assert!(deck_moved.abs() > 10.0, "{deck_moved}");
    assert!(
        (moved - deck_moved).abs() < 2.0,
        "the spark rode {moved}, the deck went {deck_moved}"
    );
    assert!(spark(&game).is_on_floor());
}

#[test]
fn the_chimney_is_taller_than_one_jump() {
    let mut game = start();
    goto(&mut game, "scenes/course3.escene");
    idle(&mut game, 60);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor());
    let y = spark(&game).transform.position.y;
    assert!(y > 400.0, "the spark starts at the bottom: {y}");
    // Without the double jump, a second press in the air does nothing,
    // and one jump falls short of a shelf (four tiles up).
    let h = jump_height(&mut game, true);
    no_errors(&mut game);
    assert!(h < 48.0, "{h}");
    // R takes the spark home.
    frame(&mut game, &[], &["restart"]);
    idle(&mut game, 3);
    assert!(has(&game, "Doors"));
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

    // Escape: back to the hearth, the game's state as it was.
    frame(&mut game, &[], &["back"]);
    idle(&mut game, 3);
    no_errors(&mut game);
    assert!(has(&game, "Doors"));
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
