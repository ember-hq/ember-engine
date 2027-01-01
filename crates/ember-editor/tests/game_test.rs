//! v0.5 E1: `ember-editor test`, a game's own Luau tests.
//!
//! Test files need no window and run here. Test scenes draw off-screen,
//! so they need a graphics adapter: they are `#[ignore]`d, and run with
//!
//! ```text
//! cargo test -p ember-editor --test game_test -- --ignored
//! ```

use ember_editor::cli::Command;
use ember_editor::game_test::{TestArgs, find_tests};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicU32, Ordering};

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn temp(what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-game-test-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A game with a module, and no tests yet.
fn game() -> PathBuf {
    let dir = temp("game");
    write(
        &dir,
        "game.eproject",
        r#"(format: 1, name: "Tested", slug: "tested", window: (width: 160, height: 90), main_scene: "scenes/main.escene")"#,
    );
    write(
        &dir,
        "scenes/main.escene",
        r#"(format: 1, uid: "uid://tested_main", nodes: [(name: "Main", class: "Node2D")])"#,
    );
    write(
        &dir,
        "scripts/add.luau",
        "return function(a, b) return a + b end\n",
    );
    dir
}

fn editor(args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_ember-editor"))
        .args(args)
        .output()
        .expect("ember-editor runs")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn test_is_a_command_with_options() {
    let Some(Ok(Command::Test(t))) = Command::parse(&args("test games/mila --filter seed --json"))
    else {
        panic!("test is a command");
    };
    assert_eq!(
        t,
        TestArgs {
            project: "games/mila".into(),
            filter: Some("seed".into()),
            frames: 600,
            json: true,
            verbose: false,
            backend: ember_editor::backend::Which::Wgpu,
        }
    );
    let Some(Ok(Command::Test(t))) = Command::parse(&args("test --frames=30 -v")) else {
        panic!("the folder may be left out");
    };
    assert_eq!((t.project.as_str(), t.frames, t.verbose), (".", 30, true));
    assert!(matches!(
        Command::parse(&args("test --help")),
        Some(Ok(Command::Help(_)))
    ));
    for bad in [
        "test --frames 0",
        "test a b",
        "test --nope",
        "test --filter",
    ] {
        assert!(
            matches!(Command::parse(&args(bad)), Some(Err(_))),
            "{bad} is refused"
        );
    }
}

#[test]
fn tests_are_found_by_name_outside_skipped_folders() {
    let dir = game();
    for f in [
        "tests/a.test.luau",
        "scripts/forest/life.test.luau",
        "scenes/walk.test.escene",
        "scripts/forest/tests.luau",
        "scenes/forest_test.escene",
        "export/web/x.test.luau",
        ".hidden/y.test.luau",
        "plugins/on/tests/on.test.luau",
        "plugins/off/tests/off.test.luau",
        "plugins/off/tests/off.test.escene",
    ] {
        write(&dir, f, "");
    }
    // A plugin's own tests run only while it is on: off, its files
    // could not `require` one another.
    write(&dir, "plugins/on/plugin.ron", r#"(name: "On")"#);
    write(&dir, "plugins/off/plugin.ron", r#"(name: "Off")"#);
    write(
        &dir,
        "plugins.ron",
        r#"(plugins: {"on": (), "off": (enabled: false)})"#,
    );
    let (files, scenes) = find_tests(&dir);
    assert_eq!(
        files,
        [
            "plugins/on/tests/on.test.luau",
            "scripts/forest/life.test.luau",
            "tests/a.test.luau"
        ]
    );
    assert_eq!(scenes, ["scenes/walk.test.escene"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn passing_tests_exit_with_zero() {
    let dir = game();
    write(
        &dir,
        "tests/add.test.luau",
        "local add = require(\"scripts/add\")\n\
         test(\"adds\", function() check.equal(add(2, 3), 5) end)\n\
         test(\"saves in memory\", function()\n  storage.set(\"best\", 3)\n  check.equal(storage.get(\"best\"), 3)\nend)\n\
         local T = {}\nfunction T.near() check.near(add(0.1, 0.2), 0.3) end\ntest.all(T)\n",
    );
    let out = editor(&["test", dir.to_str().unwrap()]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{log}");
    assert!(log.contains("1 test file, 0 test scenes"), "{log}");
    assert!(log.contains("ok   tests/add.test.luau › adds\n"), "{log}");
    assert!(log.contains("ok   tests/add.test.luau › near\n"), "{log}");
    assert!(log.ends_with("3 passed, 0 failed\n"), "{log}");
    // The game's saves folder is not touched: storage is in memory.
    assert!(!dir.join("saves").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failure_or_an_error_names_its_line_and_exits_with_one() {
    let dir = game();
    write(
        &dir,
        "tests/math.test.luau",
        "test(\"fine\", function() end)\n\
         test(\"wrong\", function()\n  print(\"working it out\")\n  check.equal(2 + 2, 5, \"sum\")\nend)\n\
         test(\"broken\", function() local t = nil; return t.x end)\n",
    );
    write(&dir, "tests/bad.test.luau", "test(\"x\", function() end\n");
    write(&dir, "tests/empty.test.luau", "local x = 1\n");
    let out = editor(&["test", dir.to_str().unwrap()]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("FAIL tests/bad.test.luau: tests/bad.test.luau:"),
        "{log}"
    );
    assert!(
        log.contains("FAIL tests/empty.test.luau: no tests in it"),
        "{log}"
    );
    assert!(log.contains("ok   tests/math.test.luau › fine\n"), "{log}");
    assert!(
        log.contains(
            "FAIL tests/math.test.luau › wrong: tests/math.test.luau:4: sum: expected 5, got 4\n     print: working it out\n"
        ),
        "{log}"
    );
    assert!(
        log.contains(
            "FAIL tests/math.test.luau › broken: tests/math.test.luau:6: attempt to index nil"
        ),
        "{log}"
    );
    assert!(log.ends_with("1 passed, 4 failed\n"), "{log}");
    // --filter keeps the matching tests; --json says the same as JSON.
    let out = editor(&["test", dir.to_str().unwrap(), "--filter", "fine", "--json"]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{log}");
    assert!(
        log.starts_with("{\n  \"passed\": 1,\n  \"failed\": 0,"),
        "{log}"
    );
    assert!(
        log.contains("\"path\": \"tests/math.test.luau\", \"name\": \"fine\", \"ok\": true"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_tests_or_a_bad_command_say_so() {
    let dir = game();
    let out = editor(&["test", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "no tests found is a failure");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no tests found"));
    let out = editor(&["test", "/no/such/game"]);
    assert_eq!(out.status.code(), Some(2));
    let out = editor(&["test", dir.to_str().unwrap(), "--frames", "x"]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Three test scenes: one passes on frame 5, one fails a check on frame
/// 3, one never ends.
fn scene_game() -> PathBuf {
    let dir = game();
    for name in ["pass", "fail", "slow"] {
        write(
            &dir,
            &format!("scenes/{name}.test.escene"),
            &format!(
                r#"(format: 1, uid: "uid://tested_{name}", nodes: [(name: "Main", class: "Node2D", script: "scripts/{name}.luau")])"#
            ),
        );
    }
    write(
        &dir,
        "scripts/pass.luau",
        "local n = 0\nfunction process(self, dt)\n  n += 1\n  if n == 5 then print(\"five\"); test.pass() end\nend\n",
    );
    write(
        &dir,
        "scripts/fail.luau",
        "function ready(self) self.n = 0 end\nfunction process(self, dt)\n  self.n += 1\n  check(self.n < 3, \"n stays small\")\nend\n",
    );
    write(
        &dir,
        "scripts/slow.luau",
        "function process(self, dt) end\n",
    );
    dir
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn test_scenes_pass_fail_and_time_out() {
    let dir = scene_game();
    let out = editor(&["test", dir.to_str().unwrap(), "--frames", "30"]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(log.contains("0 test files, 3 test scenes"), "{log}");
    assert!(
        log.contains("ok   scenes/pass.test.escene (5 frames)\n"),
        "{log}"
    );
    assert!(
        log.contains("FAIL scenes/fail.test.escene: frame 3: scripts/fail.luau:4: n stays small\n"),
        "{log}"
    );
    assert!(
        log.contains(
            "FAIL scenes/slow.test.escene: neither test.pass() nor test.fail() within 30 frames"
        ),
        "{log}"
    );
    assert!(log.ends_with("1 passed, 2 failed\n"), "{log}");
    let out = editor(&["test", dir.to_str().unwrap(), "--filter", "pass"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same scenes with the headless backend (ADR-135): no window and
/// no display, so this one runs everywhere, and says the same.
#[test]
fn test_scenes_run_with_no_display_on_the_headless_backend() {
    let dir = scene_game();
    let game = dir.to_str().unwrap();
    let out = editor(&["test", game, "--frames", "30", "--backend", "headless"]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("ok   scenes/pass.test.escene (5 frames)\n"),
        "{log}"
    );
    assert!(
        log.contains("FAIL scenes/fail.test.escene: frame 3: scripts/fail.luau:4: n stays small\n"),
        "{log}"
    );
    assert!(log.ends_with("1 passed, 2 failed\n"), "{log}");
    // The variable names it too; the option wins over it.
    let run = |backend: &str, args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_ember-editor"))
            .args(args)
            .env("EMBER_BACKEND", backend)
            .output()
            .expect("ember-editor runs")
    };
    let out = run("headless", &["test", game, "--filter", "pass"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    let out = run("no-such", &["test", game, "--filter", "pass"]);
    assert_eq!(out.status.code(), Some(2));
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(
        why.contains("EMBER_BACKEND") && why.contains("no-such"),
        "{why}"
    );
    let out = run(
        "no-such",
        &["test", game, "--filter", "pass", "--backend", "headless"],
    );
    assert_eq!(
        out.status.code(),
        Some(2),
        "a bad variable is said, not passed over"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn test_fail_ends_a_scene_with_its_message() {
    let dir = game();
    write(
        &dir,
        "scenes/quits.test.escene",
        r#"(format: 1, uid: "uid://tested_quits", nodes: [(name: "Main", class: "Node2D", script: "scripts/quits.luau")])"#,
    );
    write(
        &dir,
        "scripts/quits.luau",
        "function ready(self)\n  test.fail(\"the door is shut\")\nend\n",
    );
    let out = editor(&["test", dir.to_str().unwrap()]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("FAIL scenes/quits.test.escene: scripts/quits.luau:2: the door is shut\n"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A test scene plays the game: it presses, and checks what came of it
/// (ADR-159). Run Tests and `test_game` read the same report.
#[test]
fn a_test_scene_presses_the_games_buttons() {
    let dir = game();
    write(
        &dir,
        "game.eproject",
        r#"(format: 1, name: "Tested", slug: "tested", window: (width: 160, height: 90), main_scene: "scenes/main.escene", actions: Some("actions.ron"))"#,
    );
    write(
        &dir,
        "actions.ron",
        r#"(actions: [(name: "jump", keys: [Space]), (name: "right", keys: [Right])])"#,
    );
    write(
        &dir,
        "scenes/hands.test.escene",
        r#"(format: 1, uid: "uid://tested_hands", nodes: [(name: "Main", class: "Node2D", script: "scripts/hands.luau")])"#,
    );
    write(
        &dir,
        "scripts/hands.luau",
        r#"local n, held, taps = 0, 0, 0
function ready(self)
  test.hold("right", 3)
end
function physics_process(self, dt)
  n += 1
  if input.down("right") then held += 1 end
  if input.pressed("jump") then taps += 1 end
  if n == 5 then test.tap("jump") end
  if n == 10 then
    check.equal(held, 3)
    check.equal(taps, 1)
    test.pass()
  end
end
"#,
    );
    write(
        &dir,
        "scenes/typo.test.escene",
        r#"(format: 1, uid: "uid://tested_typo", nodes: [(name: "Main", class: "Node2D", script: "scripts/typo.luau")])"#,
    );
    write(
        &dir,
        "scripts/typo.luau",
        "function ready(self)\n  test.tap(\"jmup\")\nend\n",
    );
    let exe = Path::new(env!("CARGO_BIN_EXE_ember-editor"));
    let run = |filter: &str| {
        let out = std::process::Command::new(exe)
            .args(["test", dir.to_str().unwrap(), "--json", "--filter", filter])
            .env("EMBER_BACKEND", "headless")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let report = run("hands");
    assert!(
        report.contains("\"passed\": 1, ") || report.contains("\"passed\": 1,\n"),
        "{report}"
    );
    let report = run("typo");
    assert!(
        report.contains("\"failed\": 1") && report.contains("jmup"),
        "{report}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
