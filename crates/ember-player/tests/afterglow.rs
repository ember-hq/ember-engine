//! Afterglow (the v0.3 proof game) is a project folder with no Rust:
//! Luau scripts on built-in nodes. These tests play it headless on mocks,
//! through the same path as `ember-player`: the hearth opens, a bot runs
//! course 1 through its door, the route is saved, an afterglow is bought
//! at the door and earns while the spark is elsewhere; Bellows' decks
//! carry the spark; the Chimney is too tall for one jump; Slag Run's
//! floor crumbles and its tunnels need the dash; Flue is climbed by
//! wall-jumps; a Kindle trades the run for heat; Cinder Sky needs the
//! glide, Updraft the vents, Crown the blink; three Kindles light the
//! forge (the ending); the balance bot's table.

use ember::ProjectRun;
use ember::prelude::*;
use ember::scene::{
    AnimatedSprite, KinematicBody2D, Label2D, Node2D, PathFollow2D, SceneLoop, TileMap,
};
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

/// The HUD's embers, with `num.format`'s K and M read back.
fn embers(game: &Game) -> u64 {
    let label = text(game, "Hud/Embers");
    let n = label
        .strip_prefix("EMBERS ")
        .unwrap_or_else(|| panic!("{label:?}"));
    let (digits, scale) = match n.chars().last() {
        Some('K') => (&n[..n.len() - 1], 1e3),
        Some('M') => (&n[..n.len() - 1], 1e6),
        _ => (n, 1.0),
    };
    let value: f64 = digits.parse().unwrap_or_else(|_| panic!("{label:?}"));
    (value * scale) as u64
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
    // An AnimatedSprite draws from its frame's top-left: the spark's
    // 12 x 16 frame must be centred on its 10 x 14 body, base at the feet
    // (it was drawn 6 px right and 8 px low, sunk into every floor).
    let look = game
        .tree
        .get_as::<AnimatedSprite>(node(&game, "Spark/Look"))
        .unwrap();
    let top_left = look.transform.position;
    assert_eq!(top_left.x + 6.0, 0.0, "centred");
    assert_eq!(top_left.y + 16.0, 7.0, "base at the feet");
    assert_eq!(embers(&game), 0);
    assert_eq!(text(&game, "Shop/Value/Cost"), "10");
    assert_eq!(text(&game, "Shop/Double/Cost"), "150");
    assert_eq!(text(&game, "Doors/Glow1/Cost"), "finish a run");
    assert_eq!(text(&game, "Doors/Door1/Name"), "1 ASH STEPS");
    assert_eq!(text(&game, "Doors/Door1/Info"), "no route yet");
    assert_eq!(text(&game, "Doors/Door2/Info"), "finish ash steps");
    assert_eq!(text(&game, "Doors/Door3/Info"), "finish bellows");
    assert_eq!(text(&game, "Doors/Door4/Info"), "finish chimney");
    assert_eq!(text(&game, "Doors/Door5/Info"), "finish slag run");
    assert_eq!(text(&game, "Shop/Dash/Cost"), "1.5K");
    assert_eq!(text(&game, "Shop/Kindle/Cost"), "finish flue");
    assert_eq!(text(&game, "Doors/Door6/Info"), "finish flue");
    assert_eq!(text(&game, "Doors/Door7/Info"), "finish cinder sky");
    assert_eq!(text(&game, "Doors/Door8/Info"), "finish updraft");
    assert_eq!(text(&game, "Shop/Glide/Cost"), "after a kindle");
    assert_eq!(text(&game, "Shop/Blink/Cost"), "after 2 kindles");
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

/// Owns every move and adds 100K embers, through the test-only action.
fn grant(game: &mut Game) {
    frame(game, &[], &["test_grant"]);
    idle(game, 2);
}

fn place(game: &mut Game, x: f32, y: f32) {
    let s = spark_mut(game);
    s.transform.position = Vec2::new(x, y);
    s.velocity = Vec2::ZERO;
}

const T: f32 = 12.0;

#[test]
fn slag_run_crumbles_and_its_tunnels_need_the_dash() {
    let mut game = start();
    goto(&mut game, "scenes/course4.escene");
    idle(&mut game, 30);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor());
    assert_eq!(game.tree.nodes_in_group("motes").len(), 22);
    assert_eq!(game.tree.nodes_in_group("crumbles").len(), 9);

    // A crumbling block holds the spark a moment, then drops it.
    let block = |game: &Game| game.tree.global_position(node(game, "Crumbles/Bridge1")).y;
    let home_y = block(&game);
    place(&mut game, 12.0 * T, 149.0);
    idle(&mut game, 12);
    assert!(spark(&game).is_on_floor(), "on the block");
    let mut lowest = home_y;
    for _ in 0..45 {
        frame(&mut game, &[], &[]);
        lowest = lowest.max(block(&game));
    }
    assert!(lowest > home_y + 10.0, "the block fell");
    idle(&mut game, 120);
    assert!(
        spark(&game).transform.position.x < 40.0,
        "the spark fell and went back to the start"
    );
    assert_eq!(block(&game), home_y, "a fall puts the blocks back");
    no_errors(&mut game);

    // Tunnel 1 (a 5-tile pit under a low ceiling): without the dash the
    // spark falls in; a jump hits the ceiling. Returns the furthest x.
    let tunnel = |game: &mut Game, dash: bool| -> f32 {
        place(game, 27.0 * T, 137.0);
        idle(game, 10);
        let mut furthest: f32 = 0.0;
        for _ in 0..90 {
            let x = spark(game).transform.position.x;
            let pressed: &[&str] = if dash && (29.0 * T - 2.0..29.0 * T + 6.0).contains(&x) {
                &["dash"]
            } else {
                &[]
            };
            frame(game, &["right"], pressed);
            let x = spark(game).transform.position.x;
            if x < furthest - 50.0 {
                break; // fell, and went back to the start
            }
            furthest = furthest.max(x);
        }
        idle(game, 10);
        furthest
    };
    let x = tunnel(&mut game, true);
    assert!(x < 34.0 * T, "no dash yet: it falls in the pit, {x}");
    place(&mut game, 27.0 * T, 137.0);
    let h = jump_height(&mut game, false);
    assert!(h < 14.0, "the ceiling: {h}");

    // The cache on the high shelf grants the wall-jump.
    let cache = game.tree.global_position(node(&game, "Cache"));
    place(&mut game, cache.x, cache.y);
    idle(&mut game, 3);
    no_errors(&mut game);
    let gem = game
        .tree
        .get_as::<Node2D>(node(&game, "Cache/Gem"))
        .unwrap();
    assert!(!gem.visible, "the cache is taken");
    assert!(text(&game, "Hud/Hint").contains("wall-jump"));

    grant(&mut game);
    let x = tunnel(&mut game, true);
    no_errors(&mut game);
    assert!(x > 34.0 * T, "dashed across: {x}");
    assert!(spark(&game).is_on_floor());
}

/// Climbs a shaft by wall-jumps: pushes into a wall, jumps when it is
/// stopped against it in the air, then pushes the other way. Returns the
/// highest point (smallest y) and the frames it ran.
fn wall_climb(game: &mut Game, frames: usize) -> f32 {
    let mut dir = "right";
    let mut top = f32::MAX;
    frame(game, &[dir, "jump"], &["jump"]);
    for _ in 0..frames {
        let s = spark(game);
        let stuck = !s.is_on_floor() && s.velocity.x.abs() < 0.01 && s.velocity.y > -60.0;
        if stuck {
            dir = if dir == "right" { "left" } else { "right" };
            frame(game, &[dir, "jump"], &["jump"]);
        } else if s.is_on_floor() {
            frame(game, &[dir, "jump"], &["jump"]);
        } else {
            frame(game, &[dir, "jump"], &[]);
        }
        top = top.min(spark(game).transform.position.y);
        if top < 90.0 {
            break; // out of the shaft
        }
    }
    top
}

#[test]
fn flue_is_climbed_by_wall_jumps() {
    let mut game = start();
    goto(&mut game, "scenes/course5.escene");
    idle(&mut game, 30);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor());
    assert_eq!(game.tree.nodes_in_group("motes").len(), 20);

    // Shaft A, between the hanging wall and pillar A (top at y 96).
    let floor = 28.0 * T - 7.0;
    place(&mut game, 13.0 * T + 6.0, floor);
    idle(&mut game, 10);
    let top = wall_climb(&mut game, 240);
    assert!(top > 200.0, "no wall-jump yet: {top}");

    grant(&mut game);
    place(&mut game, 13.0 * T + 6.0, floor);
    idle(&mut game, 10);
    let top = wall_climb(&mut game, 400);
    no_errors(&mut game);
    assert!(top < 96.0, "climbed out: {top}");
    // Sliding: a fall along a wall is slow.
    place(&mut game, 14.0 * T, 150.0);
    for _ in 0..30 {
        frame(&mut game, &["right"], &[]);
    }
    let vy = spark(&game).velocity.y;
    assert!(vy > 0.0 && vy <= 56.0, "sliding at {vy}");
}

#[test]
fn a_kindle_trades_embers_and_upgrades_for_heat() {
    let mut game = start();
    goto(&mut game, "scenes/course5.escene");
    grant(&mut game);
    // A route on Flue, through its gates (the climb is tested above).
    let gate = |game: &Game, g: &str| game.tree.global_position(node(game, g));
    let start_gate = gate(&game, "StartGate");
    place(&mut game, start_gate.x, start_gate.y + 11.0);
    idle(&mut game, 30);
    let finish = gate(&game, "FinishGate");
    place(&mut game, finish.x, finish.y + 11.0);
    idle(&mut game, 5);
    no_errors(&mut game);
    assert!(has(&game, "Doors"), "home after the finish");
    assert!(text(&game, "Hud/Hint").starts_with("route saved"));
    assert!(embers(&game) >= 100_000);

    walk_and_use(&mut game, "Shop/Kindle");
    assert_eq!(text(&game, "Shop/Kindle/Title"), "KINDLE");
    assert_eq!(text(&game, "Shop/Kindle/Cost"), "[up] again to kindle");
    frame(&mut game, &[], &["use"]);
    idle(&mut game, 3);
    no_errors(&mut game);
    assert_eq!(text(&game, "Shop/Kindle/Title"), "KINDLE  heat 1");
    assert_eq!(embers(&game), 0);
    // Moves stay; afterglows go; the next Kindle needs more courses.
    assert_eq!(text(&game, "Shop/Dash/Cost"), "owned");
    assert_eq!(text(&game, "Doors/Glow1/Title"), "AFTERGLOW 0");
}

/// Runs right from `x` on Cinder Sky's first island, jumps at its edge,
/// jumps again at the top and holds jump (a glide, once owned). Returns
/// the furthest x reached before landing or falling.
fn glide_gap(game: &mut Game) -> f32 {
    let floor = 14.0 * T - 7.0;
    place(game, 9.0 * T, floor);
    idle(game, 10);
    let mut furthest: f32 = 0.0;
    let mut jumped = 0;
    for _ in 0..240 {
        let s = spark(game);
        let x = s.transform.position.x;
        let press = (jumped == 0 && x > 12.0 * T + 4.0)
            || (jumped == 1 && !s.is_on_floor() && s.velocity.y >= 0.0);
        if press {
            jumped += 1;
            frame(game, &["right", "jump"], &["jump"]);
        } else if x > 29.0 * T {
            // Over the next island: let go and land.
            frame_released(game, &[], &[], &["jump"]);
        } else {
            frame(game, &["right", "jump"], &[]);
        }
        let s = spark(game);
        if s.transform.position.x < furthest - 50.0 {
            break; // fell, back at the start
        }
        furthest = furthest.max(s.transform.position.x);
        if jumped == 2 && s.is_on_floor() {
            break;
        }
    }
    furthest
}

#[test]
fn cinder_sky_is_crossed_by_gliding() {
    let mut game = start();
    goto(&mut game, "scenes/course6.escene");
    idle(&mut game, 30);
    no_errors(&mut game);
    assert!(spark(&game).is_on_floor());
    assert_eq!(game.tree.nodes_in_group("motes").len(), 24);
    // A double jump is not enough for a 14-tile gap.
    frame(&mut game, &[], &["test_grant"]);
    let x = glide_gap(&mut game);
    no_errors(&mut game);
    assert!(x > 27.0 * T, "glided across: {x}");
    assert!(spark(&game).is_on_floor(), "landed");
}

#[test]
fn cinder_sky_without_the_glide_falls_short() {
    let mut game = start();
    goto(&mut game, "scenes/course6.escene");
    idle(&mut game, 30);
    let x = glide_gap(&mut game);
    assert!(x < 27.0 * T, "no glide: {x}");
}

#[test]
fn updraft_vents_lift_a_gliding_spark() {
    let mut game = start();
    goto(&mut game, "scenes/course7.escene");
    idle(&mut game, 30);
    no_errors(&mut game);
    assert_eq!(game.tree.nodes_in_group("motes").len(), 21);
    let vent = 13.0 * T;
    let floor = 28.0 * T - 7.0;
    let ride = |game: &mut Game| -> f32 {
        place(game, vent, floor);
        idle(game, 10);
        frame(game, &["jump"], &["jump"]);
        let mut top = f32::MAX;
        for _ in 0..180 {
            frame(game, &["jump"], &[]);
            top = top.min(spark(game).transform.position.y);
        }
        frame_released(game, &[], &[], &["jump"]);
        idle(game, 30);
        top
    };
    let top = ride(&mut game);
    assert!(top > floor - 50.0, "no updraft yet: {top}");
    grant(&mut game);
    let top = ride(&mut game);
    no_errors(&mut game);
    assert!(top < 192.0 - 14.0, "rode above the wall (192): {top}");
}

#[test]
fn crown_has_thin_walls_only_a_blink_passes() {
    let mut game = start();
    goto(&mut game, "scenes/course8.escene");
    idle(&mut game, 30);
    no_errors(&mut game);
    assert_eq!(game.tree.nodes_in_group("motes").len(), 30);
    assert_eq!(game.tree.nodes_in_group("crumbles").len(), 5);
    let floor = 28.0 * T - 7.0;
    let blink_at = |game: &mut Game, x: f32| -> f32 {
        place(game, x, floor);
        for _ in 0..20 {
            frame(game, &["right"], &[]); // push against the wall
        }
        frame(game, &["right"], &["blink"]);
        idle(game, 5);
        spark(game).transform.position.x
    };
    // The first wall is the 1-tile column at c12.
    let x = blink_at(&mut game, 10.0 * T);
    assert!(x < 12.0 * T, "no blink yet: {x}");
    grant(&mut game);
    let x = blink_at(&mut game, 10.0 * T);
    assert!(x > 13.0 * T, "blinked through: {x}");
    // The 2-tile wall at c19-20.
    let x = blink_at(&mut game, 17.0 * T);
    assert!(x > 21.0 * T, "blinked through: {x}");
    assert!(spark(&game).is_on_floor());
    no_errors(&mut game);
}

/// A route on the course playing, through its gates; ends in the hearth.
fn route_by_gates(game: &mut Game) {
    let gate = |game: &Game, g: &str| game.tree.global_position(node(game, g));
    let start_gate = gate(game, "StartGate");
    place(game, start_gate.x, start_gate.y + 11.0);
    idle(game, 30);
    let finish = gate(game, "FinishGate");
    place(game, finish.x, finish.y + 11.0);
    idle(game, 5);
    assert!(has(game, "Doors"), "home after the finish");
}

fn kindle_now(game: &mut Game) {
    walk_and_use(game, "Shop/Kindle");
    assert_eq!(text(game, "Shop/Kindle/Cost"), "[up] again to kindle");
    frame(game, &[], &["use"]);
    idle(game, 3);
}

#[test]
fn three_kindles_light_the_forge() {
    let mut game = start();
    for (course, grants) in [(5, 1), (7, 10), (8, 100)] {
        goto(&mut game, &format!("scenes/course{course}.escene"));
        for _ in 0..grants {
            frame(&mut game, &[], &["test_grant"]);
        }
        route_by_gates(&mut game);
        no_errors(&mut game);
        kindle_now(&mut game);
        no_errors(&mut game);
    }
    // The ending: the forge lit, the afterglows around it.
    idle(&mut game, 3);
    assert!(has(&game, "Ring"), "the ending");
    assert_eq!(text(&game, "Text/Title"), "THE FORGE IS LIT");
    assert!(text(&game, "Text/Time").starts_with("relit in "));
    assert!(!game.tree.nodes_in_group("glows").is_empty());
    idle(&mut game, 60 * 5);
    assert_eq!(text(&game, "Text/Back"), "[up] back to the hearth");
    frame(&mut game, &[], &["use"]);
    idle(&mut game, 3);
    no_errors(&mut game);
    assert!(has(&game, "Doors"));
    assert_eq!(text(&game, "Shop/Kindle/Cost"), "the forge is lit");
}

#[test]
fn the_balance_bot_lights_the_forge_in_about_two_hours() {
    let mut game = start();
    goto(&mut game, "scenes/balance.escene");
    no_errors(&mut game);
    let minutes = |line: &str, key: &str| -> Option<f32> {
        let mut words = line.split_whitespace();
        words.position(|w| w == key)?;
        words.next()?.strip_suffix('m')?.parse().ok()
    };
    for (i, who) in ["good", "average", "slow"].iter().enumerate() {
        let line = text(&game, &format!("Line{}", i + 1));
        println!("{line}");
        assert!(line.starts_with(who), "{line}");
        for key in ["k1", "k2", "k3"] {
            assert!(
                minutes(&line, key).is_some(),
                "{who} never reaches {key}: {line}"
            );
        }
    }
    // The average player: act 1 ends in about half an hour, the forge is
    // lit in about two hours (the design's 2-3 h, the low end).
    let line = text(&game, "Line2");
    let kindle = minutes(&line, "k1").unwrap();
    let end = minutes(&line, "k3").unwrap();
    assert!((25.0..=60.0).contains(&kindle), "{kindle} min");
    assert!((100.0..=180.0).contains(&end), "{end} min");
    assert!((25.0..=60.0).contains(&kindle), "{kindle} min");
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

/// Every Bellows deck, ridden for five seconds (through its turns) at a
/// 120 Hz display's pacing (two frames a physics step): the spark's feet
/// stay on the deck's top, and the deck never turns (a turned deck is
/// drawn turned but collides as an unturned box).
#[test]
fn every_bellows_deck_carries_the_spark_through_its_turns() {
    for n in 1..=5 {
        let mut game = start();
        goto(&mut game, "scenes/course2.escene");
        let deck = format!("Bellows{n}/Lift/Deck");
        let lift = node(&game, &format!("Bellows{n}/Lift"));
        let d = game.tree.global_position(node(&game, &deck));
        place(&mut game, d.x, d.y - 12.0);
        idle(&mut game, 10);
        let (mut lowest, mut highest) = (f32::MAX, f32::MIN);
        let mut travel = Vec2::ZERO;
        let mut last = d;
        for i in 0..300 {
            game.process(DT / 2.0);
            game.process(DT / 2.0);
            game.physics_process(DT);
            let d = game.tree.global_position(node(&game, &deck));
            let s = spark(&game);
            let gap = (d.y - 4.0) - (s.transform.position.y + 7.0);
            assert!(
                gap.abs() < 1.0,
                "deck {n}, frame {i}: feet {gap} px off the deck"
            );
            assert!(s.is_on_floor(), "deck {n}, frame {i}: off the deck");
            let rotation = game
                .tree
                .get_as::<PathFollow2D>(lift)
                .unwrap()
                .transform
                .rotation;
            assert_eq!(rotation, 0.0, "deck {n} turned");
            lowest = lowest.min(d.x + d.y);
            highest = highest.max(d.x + d.y);
            travel += (d - last).abs();
            last = d;
        }
        no_errors(&mut game);
        assert!(
            highest - lowest > 30.0,
            "deck {n} moved {}",
            highest - lowest
        );
        // No jumps back to the start: the deck goes there and back, so
        // its travel is about its speed x time.
        let speed = game.tree.get_as::<PathFollow2D>(lift).unwrap().speed;
        let expected = speed * 5.0;
        let total = travel.x + travel.y;
        assert!(
            (total - expected).abs() < expected * 0.05,
            "deck {n} travelled {total}, expected {expected}"
        );
    }
}
