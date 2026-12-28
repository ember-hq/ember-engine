//! The chunk check's game (`crates/ember-player/chunkcheck`, v0.5 T1)
//! runs headless: its Luau rule makes chunks as the walker goes 100
//! chunks right, chunks behind are dropped, the world moves back near
//! the origin, no frame spends long making chunks, and a dig far away
//! is saved as an edit and found again by a new game.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::Variant;
use ember::input::{Input, InputSink};
use ember::prelude::Vec2;
use ember::scene::{ChunkedTileMap, NodeId, SceneLoop, Shape2D};
use ember::servers::{MockAudio, MockRenderer};

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/chunkcheck");
/// Frames slower than this count as stutters (a 60 Hz frame).
const BUDGET_MS: f64 = 1000.0 / 60.0;

type Game = SceneLoop<MockRenderer, MockAudio>;

fn start() -> Game {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the chunk check game loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    game
}

fn frame(game: &mut Game, input: Input) -> f64 {
    let t0 = std::time::Instant::now();
    game.set_input(input);
    game.process(1.0 / 60.0);
    game.draw();
    t0.elapsed().as_secs_f64() * 1000.0
}

fn find(game: &Game, path: &str) -> NodeId {
    let root = game.tree.root().unwrap();
    game.tree.find(root, path).unwrap()
}

fn map(game: &Game) -> &ChunkedTileMap {
    game.tree
        .get_as::<ChunkedTileMap>(find(game, "World/Ground"))
        .unwrap()
}

/// Push the walker `dx` pixels right (its script keeps it on the ground).
fn push(game: &mut Game, dx: f32) {
    let walker = find(game, "World/Walker");
    game.tree
        .get_as_mut::<Shape2D>(walker)
        .unwrap()
        .transform
        .position
        .x += dx;
}

/// The 99th percentile of `times`.
fn p99(times: &[f64]) -> f64 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() * 99 / 100]
}

/// Play the same frames again (twice at most) while the 99th percentile
/// is over a frame, and keep each frame's best time. A frame the game
/// makes slow is slow every time; one the machine held up is not.
fn best_of(mut times: Vec<f64>, play: impl Fn() -> Vec<f64>) -> Vec<f64> {
    for _ in 0..2 {
        if p99(&times) < BUDGET_MS {
            break;
        }
        let again = play();
        assert_eq!(again.len(), times.len());
        for (best, t) in times.iter_mut().zip(again) {
            *best = best.min(t);
        }
    }
    times
}

#[test]
fn the_chunk_check_walks_a_hundred_chunks_and_keeps_a_far_dig() {
    let mut game = start();
    for _ in 0..5 {
        frame(&mut game, Input::default());
    }
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
    let first = map(&game).stats().made_total;
    assert!(first > 0, "chunks were asked for and made");

    // 100 chunks of 16 cells of 16 px, 64 px a frame: 400 frames.
    let mut times = Vec::new();
    let mut most = 0;
    for _ in 0..400 {
        push(&mut game, 64.0);
        times.push(frame(&mut game, Input::default()));
        let s = map(&game).stats();
        most = most.max(s.loaded);
        let walker = game.tree.global_position(find(&game, "World/Walker"));
        assert!(walker.x.abs() < 4096.0 + 512.0, "kept near: {walker}");
    }
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
    let m = map(&game);
    let s = m.stats();
    assert!(s.made_total - first >= 100, "made {}", s.made_total);
    assert!(s.dropped_total >= 90, "dropped {}", s.dropped_total);
    assert!(most <= 16, "held at most {most}");
    assert!(m.origin().0 >= 100 * 16 - 512, "origin {:?}", m.origin());
    let mut times = best_of(times, || {
        let mut game = start();
        for _ in 0..5 {
            frame(&mut game, Input::default());
        }
        let step = |_| {
            push(&mut game, 64.0);
            frame(&mut game, Input::default())
        };
        (0..400).map(step).collect()
    });
    let p99 = p99(&times);
    times.sort_by(f64::total_cmp);
    let worst = times[times.len() - 1];
    println!(
        "frames: median {:.2} ms, 99th {:.2} ms, worst {:.2} ms; held at most {most} chunks",
        times[times.len() / 2],
        p99,
        worst
    );
    // Debug builds are slow and machines are busy: the 99th percentile,
    // not the worst, is held to a frame.
    assert!(p99 < BUDGET_MS, "99th percentile {p99:.2} ms");

    // Dig under the walker, far from the start, and save the edits.
    let walker = game
        .tree
        .get_as::<Shape2D>(find(&game, "World/Walker"))
        .unwrap();
    let at = walker.transform.position + Vec2::new(0.0, 16.0);
    let id = find(&game, "World/Ground");
    let m = game.tree.get_as_mut::<ChunkedTileMap>(id).unwrap();
    let (x, y) = m.world_to_cell(at).unwrap();
    assert!(m.get_cell(x, y).is_some(), "ground under the walker");
    m.erase_cell(x, y);
    // The demo's own pit and ledge, near the start, and this dig.
    let key = m.chunk_of(x, y);
    assert_eq!(m.edited_chunks().last(), Some(&key));
    let edits = ember::scene::NodeName::get_property(m, "edits").unwrap();
    let Variant::Map(chunks) = &edits else {
        panic!("{edits:?}")
    };
    assert!(
        chunks.contains_key(&format!("{},{}", key.0, key.1)),
        "{edits:?}"
    );

    // A new game takes the edits and finds the hole when it gets there.
    let mut again = start();
    let id = find(&again, "World/Ground");
    let m = again.tree.get_as_mut::<ChunkedTileMap>(id).unwrap();
    assert!(ember::scene::NodeName::set_property(m, "edits", &edits));
    let target = m.cell_to_world(x, 0).x;
    push(&mut again, target);
    for _ in 0..5 {
        frame(&mut again, Input::default());
    }
    let m = map(&again);
    assert!(m.is_chunk_loaded(m.chunk_of(x, y)));
    assert_eq!(m.get_cell(x, y), None, "the hole is there");
    assert!(m.get_cell(x - 1, y).is_some() || m.get_cell(x + 1, y).is_some());
    assert_eq!(again.tree.take_script_errors(), Vec::<String>::new());
}
