//! `ember-editor perf --game` and the bridge's `measure` (v0.5 Q11,
//! ADR-130), through the real program: a game folder is played in a
//! process of its own and its numbers come back.
//!
//! The run opens a hidden window, so it needs a display: the tests are
//! `#[ignore]`d, and run with
//!
//! ```text
//! cargo test -p ember-editor --test perf_game -- --ignored
//! ```

use ember_editor::perf::{MeasureAsk, measure_game};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ask(game: &str) -> MeasureAsk {
    MeasureAsk {
        exe: PathBuf::from(env!("CARGO_BIN_EXE_ember-editor")),
        game: root().join(game),
        scene: None,
        input: None,
        frames: 30,
        warmup: 40,
    }
}

#[test]
#[ignore = "opens a hidden window: run with -- --ignored where there is a display"]
fn a_game_is_measured_in_its_own_process() {
    let r = measure_game(&ask("perf/calls")).expect("the game is measured");
    assert_eq!(r["name"], "calls", "{r}");
    assert_eq!(r["frames"], 30, "{r}");
    assert!(r["frame"]["mean"].as_f64().unwrap() > 0.0, "{r}");
    assert!(
        r["work"]["mean"].as_f64().unwrap() <= r["frame"]["mean"].as_f64().unwrap(),
        "{r}"
    );
    // The program counts its allocations; 4000 script calls make some.
    assert!(r["allocs"]["count"].as_f64().unwrap() > 0.0, "{r}");
    // The profiler's parts, with the script that runs 4000 times a frame.
    let slowest = &r["parts"]["slowest"][0];
    assert_eq!(slowest["path"], "scripts/empty.luau", "{r}");
    assert_eq!(slowest["calls"], 4000.0, "{r}");
    // What the game's scripts printed as `perf: …`.
    let names: Vec<&str> = r["numbers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Luau to engine: write node.position"),
        "{names:?}"
    );
    assert!(
        names.contains(&"engine to Luau: an empty callback"),
        "{names:?}"
    );
    assert_eq!(r["output"].as_array().map(Vec::len), Some(0), "{r}");
}

#[test]
#[ignore = "opens a hidden window: run with -- --ignored where there is a display"]
fn a_scene_and_hands_can_be_given_and_a_missing_game_fails() {
    let mut ramp = ask("perf/ramp");
    ramp.scene = Some("scenes/nodes.escene".into());
    let hands = std::env::temp_dir().join(format!("ember-perf-game-{}.input", std::process::id()));
    std::fs::write(&hands, "5 tap space\n").unwrap();
    ramp.input = Some(hands.clone());
    ramp.warmup = 20;
    let r = measure_game(&ramp).expect("the scene is measured");
    // Twenty frames of warm-up and thirty timed: the first step, 1000
    // nodes and the scene's own three.
    assert_eq!(r["nodes"], 1002, "{r}");
    assert!(r["steps"].is_null(), "a ramp only in the suite: {r}");
    let _ = std::fs::remove_file(&hands);

    let e = measure_game(&ask("perf/no-such-game")).unwrap_err();
    assert!(e.contains("could not be measured"), "{e}");
}
