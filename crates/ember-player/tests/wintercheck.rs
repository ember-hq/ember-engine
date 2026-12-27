//! The winter check's game (`crates/ember-player/wintercheck`, v0.5 W1)
//! runs headless with no script error: the walker leaves footprints, the
//! weather cycles to a blizzard and a clear night, the camera zooms close
//! up and frames the tall pine, the frost comes. And it is deterministic:
//! the same keys draw the same frames on every run.

use ember::MainLoop;
use ember::ProjectRun;
use ember::input::{Input, InputSink, Key};
use ember::scene::SceneLoop;
use ember::servers::{MockAudio, MockRenderer, RecordedCall};

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/wintercheck");

fn keys(pressed: &[Key], down: &[Key]) -> Input {
    Input {
        keys_pressed: pressed.to_vec(),
        keys_down: down.iter().chain(pressed).copied().collect(),
        ..Default::default()
    }
}

fn start() -> SceneLoop<MockRenderer, MockAudio> {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the winter check game loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    game
}

/// The game played through every feature, the frames' draw calls kept
/// every 30 frames.
fn play() -> (SceneLoop<MockRenderer, MockAudio>, Vec<Vec<RecordedCall>>) {
    let mut game = start();
    let mut kept = Vec::new();
    for f in 0..420 {
        let input = match f {
            10 => keys(&[Key::F], &[]),
            60 => keys(&[Key::C], &[]),
            150 => keys(&[Key::Z], &[]),
            200 => keys(&[Key::Z], &[]),
            240 => keys(&[Key::C], &[]),
            260 => keys(&[Key::X], &[]),
            20..=140 => keys(&[], &[Key::Right]),
            300..=360 => keys(&[], &[Key::Left]),
            _ => Input::default(),
        };
        game.set_input(input);
        game.process(1.0 / 60.0);
        game.rendering_mut().take_calls();
        game.draw();
        if f % 30 == 29 {
            kept.push(game.rendering().calls().to_vec());
        }
    }
    (game, kept)
}

fn node<'a, T: ember::scene::Node>(
    game: &'a SceneLoop<MockRenderer, MockAudio>,
    path: &str,
) -> &'a T {
    let root = game.tree.root().unwrap();
    let id = game
        .tree
        .find(root, path)
        .unwrap_or_else(|| panic!("{path}"));
    game.tree.get_as::<T>(id).unwrap()
}

#[test]
fn the_winter_check_plays_every_feature_without_an_error() {
    let (game, _) = play();
    let mut game = game;
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
    // Footprints behind the walker, both ways.
    let tracks = node::<ember::scene::Decals2D>(&game, "Tracks");
    assert!(tracks.len() >= 15, "{}", tracks.len());
    // A clear night now, the pine framed (zoomed out to a whole share).
    let sky = node::<ember::scene::Sky2D>(&game, "Sky");
    assert_eq!(sky.time_of_day, 1.0);
    let snow = node::<ember::scene::Snowfall2D>(&game, "Snow");
    assert_eq!(snow.intensity, 0.0);
    let view = game.tree.view().unwrap();
    assert!(
        view.zoom < 1.0 && (1.0 / view.zoom).fract() == 0.0,
        "{}",
        view.zoom
    );
    // The darkness follows the night's light.
    let dark = node::<ember::scene::Darkness2D>(&game, "Dark");
    assert_eq!(dark.color, sky.ambient());
    // The wind blows on the pines.
    assert!(game.tree.wind_at(ember::prelude::Vec2::new(100.0, 120.0)).x > 0.0);
}

#[test]
fn the_winter_check_draws_the_same_on_every_run() {
    let (_, a) = play();
    let (_, b) = play();
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(&b).enumerate() {
        assert!(a == b, "frame {} differs", i * 30 + 29);
    }
}

/// The CPU cost of a blizzard frame (snow, whiteout, frost) against the
/// same clearing without them, with the mock renderer: what the engine
/// does before the GPU. `cargo test --release -p ember-player --test
/// wintercheck -- --ignored --nocapture`.
#[test]
#[ignore = "a timing: run it by hand, in release"]
fn blizzard_frame_cost() {
    let time = |blizzard: bool| {
        let mut game = start();
        let root = game.tree.root().unwrap();
        for (path, on) in [
            ("Snow", blizzard),
            ("Whiteout", blizzard),
            ("Frost", blizzard),
        ] {
            let id = game.tree.find(root, path).unwrap();
            game.tree
                .get_mut(id)
                .unwrap()
                .set_property("visible", &ember::core::Variant::Bool(on));
        }
        let snow = game.tree.find(root, "Snow").unwrap();
        game.tree
            .get_mut(snow)
            .unwrap()
            .set_property("intensity", &ember::core::Variant::Float(1.0));
        for f in 0..60 {
            game.set_input(keys(if f == 1 { &[Key::C] } else { &[] }, &[]));
            game.process(1.0 / 60.0);
            game.draw();
        }
        let start = std::time::Instant::now();
        let frames = 600;
        for _ in 0..frames {
            game.set_input(Input::default());
            game.process(1.0 / 60.0);
            game.rendering_mut().take_calls();
            game.draw();
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let vertices: usize = game
            .rendering()
            .calls()
            .iter()
            .map(|c| match c {
                RecordedCall::DrawTriangles { vertices, .. } => vertices.len(),
                _ => 0,
            })
            .sum();
        (ms, vertices)
    };
    let ((calm, a), (storm, b)) = (time(false), time(true));
    println!(
        "wintercheck frame (mock renderer): calm {calm:.3} ms ({a} vertices), blizzard {storm:.3} ms ({b} vertices), snow and passes {:.3} ms",
        storm - calm
    );
}
