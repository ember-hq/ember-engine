//! The physics check's game (`crates/ember-player/physicscheck`, v0.5
//! P1, ADR-118) runs headless: the felled tree's hinge breaks when its
//! 70° notch closes and the tree lies down, the logs stay in their crib,
//! the crate tips the seesaw, no script fails, and two runs end the same.
//! Its own test binary: it sets the log's sink.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::log::{self, Level};
use ember::input::{Input, InputSink};
use ember::prelude::Vec2;
use ember::scene::{HingeJoint2D, RigidBody2D, SceneLoop};
use ember::servers::{MockAudio, MockRenderer};
use std::sync::Mutex;

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/physicscheck");

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep(level: Level, line: &str) {
    if level == Level::Info {
        LINES.lock().unwrap().push(line.to_string());
    } else {
        panic!("{level:?}: {line}");
    }
}

fn play(frames: usize) -> SceneLoop<MockRenderer, MockAudio> {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the physics check game loads");
    assert_eq!(p.project.physics.pixels_per_metre, 24.0);
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    for _ in 0..frames {
        game.set_input(Input::default());
        game.physics_process(1.0 / 60.0);
        game.process(1.0 / 60.0);
        game.draw();
    }
    game
}

fn body(game: &SceneLoop<MockRenderer, MockAudio>, path: &str) -> RigidBody2D {
    let root = game.tree.root().unwrap();
    let id = game.tree.find(root, path).expect(path);
    game.tree.get_as::<RigidBody2D>(id).expect(path).clone()
}

#[test]
fn the_physics_check_fells_its_tree_piles_its_logs_and_tips_its_seesaw() {
    log::set_sink(keep);
    let mut game = play(360);
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());

    let root = game.tree.root().unwrap();
    let hinge = game.tree.find(root, "Hinge").unwrap();
    let hinge = game.tree.get_as::<HingeJoint2D>(hinge).unwrap();
    assert!(hinge.is_broken());
    assert!((62.0..75.0).contains(&hinge.angle()), "{}", hinge.angle());
    let lines = LINES.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l.contains("the hinge broke at")),
        "{lines:#?}"
    );

    // The tree lies on the ground, top to the right, asleep.
    let trunk = body(&game, "Trunk");
    let lean = trunk.transform.rotation.to_degrees();
    assert!((75.0..100.0).contains(&lean), "{lean}");
    assert!(trunk.transform.position.x > 90.0);
    assert!(trunk.is_sleeping());

    // Every log is in the crib, on the ground or on other logs.
    for i in 1..=12 {
        let log = body(&game, &format!("Log{i}"));
        let p = log.transform.position;
        assert!(p.x > 216.0 && p.x < 262.0 && p.y < 160.0, "Log{i} at {p}");
    }

    // The crate sits on the seesaw's right end, which is down.
    let plank = body(&game, "Plank");
    assert!(plank.transform.rotation.to_degrees() > 15.0);
    let crate_ = body(&game, "Crate");
    assert!(crate_.transform.position.x > 294.0);
}

#[test]
fn the_physics_check_ends_the_same_twice() {
    let ends = || {
        let game = play(240);
        ["Trunk", "Log1", "Log7", "Log12", "Plank", "Crate"].map(|p| {
            let b = body(&game, p);
            (
                b.transform.position.x.to_bits(),
                b.transform.position.y.to_bits(),
                b.transform.rotation.to_bits(),
            )
        })
    };
    let (a, b) = (ends(), ends());
    assert_eq!(a, b);
    let moved: Vec2 = Vec2::new(f32::from_bits(a[0].0), f32::from_bits(a[0].1));
    assert!(moved.x > 60.0, "the tree fell: {moved}");
}
