//! A game's plugins (ADR-144): the ones `plugins.ron` turns on run with
//! the game. Their scripts are `require`d, the scene one starts the game
//! with lives through scene changes, and a build takes only those that
//! are on and ship.

use ember::ProjectRun;
use ember::assets::storage::Storage;
use ember::prelude::*;
use ember::servers::{MockAudio, MockRenderer};
use std::path::{Path, PathBuf};

const PROJECT: &str =
    r#"(format: 1, name: "Plugged", slug: "plugged-test", main_scene: "scenes/main.escene")"#;
const MAIN: &str = r#"(format: 1, uid: "uid://plugged_main", nodes: [
    (name: "Main", class: "Node2D", script: "scripts/main.luau"),
])"#;
const SECOND: &str = r#"(format: 1, uid: "uid://plugged_second", nodes: [
    (name: "Second", class: "Node2D", script: "scripts/second.luau"),
])"#;
// The game uses the counter plugin's module, and the dev plugin only
// when it is there.
const MAIN_SCRIPT: &str = r#"
local count = require("plugins/counter/count")
function ready(self)
  storage.set("dev", plugins.enabled("dev-menu"))
  storage.set("step", plugins.settings("counter").step)
  count.add("main")
  tree.change_scene("scenes/second.escene")
end
"#;
const SECOND_SCRIPT: &str = r#"
local count = require("plugins/counter/count")
function ready(self)
  count.add("second")
  storage.set("seen", count.seen())
end
"#;

const COUNTER: &str = r#"(
    name: "Counter",
    version: "1.0",
    autoload: "counter.escene",
    settings: [(name: "step", default: 1, min: 1.0)],
)"#;
const COUNTER_SCENE: &str = r#"(format: 1, uid: "uid://counter_plugin", nodes: [
    (name: "Counter", class: "Node2D", script: "plugins/counter/counter.luau"),
])"#;
// One node for the whole run: it is readied once, and still ticks after
// the scene changed.
const COUNTER_SCRIPT: &str = r#"
local count = require("plugins/counter/count")
export = { ticks = 0 }
function ready(self)
  storage.set("readied", storage.get("readied", 0) + 1)
end
function process(self, dt)
  self.ticks += plugins.settings("counter").step
  storage.set("ticks", self.ticks)
end
"#;
const COUNT_MODULE: &str = r#"
local M = { names = {} }
function M.add(name) table.insert(M.names, name) end
function M.seen() return table.concat(M.names, ",") end
return M
"#;

const DEV_MENU: &str = r#"(name: "Dev Menu", ships: false, autoload: "menu.escene")"#;
const DEV_SCENE: &str = r#"(format: 1, uid: "uid://dev_menu_plugin", nodes: [
    (name: "DevMenu", class: "Node2D"),
])"#;

struct Game {
    root: PathBuf,
}

impl Game {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("ember-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = Self { root };
        game.write("game/game.eproject", PROJECT);
        game.write("game/scenes/main.escene", MAIN);
        game.write("game/scenes/second.escene", SECOND);
        game.write("game/scripts/main.luau", MAIN_SCRIPT);
        game.write("game/scripts/second.luau", SECOND_SCRIPT);
        game.write("game/plugins/counter/plugin.ron", COUNTER);
        game.write("game/plugins/counter/counter.escene", COUNTER_SCENE);
        game.write("game/plugins/counter/counter.luau", COUNTER_SCRIPT);
        game.write("game/plugins/counter/count.luau", COUNT_MODULE);
        game.write(
            "game/plugins/counter/editor/tools.luau",
            "-- for the editor",
        );
        game.write(
            "game/plugins/counter/tests/count.test.luau",
            "-- its own tests",
        );
        game.write("game/plugins/dev-menu/plugin.ron", DEV_MENU);
        game.write("game/plugins/dev-menu/menu.escene", DEV_SCENE);
        game
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn project(&self) -> PathBuf {
        self.root.join("game")
    }

    /// Play `frames` frames with no window; what the game saved, by key.
    fn play(&self, project: &Path, frames: usize) -> impl Fn(&str) -> String + use<> {
        let saves = self.root.join("saves");
        let _ = std::fs::remove_dir_all(&saves);
        let (p, assets) = ProjectRun::new(project).load().expect("the project loads");
        let p = p.with_storage(Storage::in_dir("plugged-test", &saves));
        let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
        assert!(game.init());
        for _ in 0..frames {
            game.process(1.0 / 60.0);
            assert_eq!(game.take_scene_error(), None);
        }
        assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
        move |key| std::fs::read_to_string(saves.join(format!("{key}.ron"))).unwrap_or_default()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn plugins_that_are_on_run_with_the_game() {
    let game = Game::new("on");
    game.write(
        "game/plugins.ron",
        r#"(plugins: {"counter": (settings: {"step": 2}), "dev-menu": ()})"#,
    );
    let (loaded, _) = ProjectRun::new(game.project()).load().unwrap();
    assert!(loaded.plugins.is_enabled("counter") && loaded.plugins.is_enabled("dev-menu"));
    for name in ["Counter", "DevMenu"] {
        assert!(
            loaded.tree.find_persistent(name).is_some(),
            "{name} starts with the game"
        );
    }

    let saved = game.play(&game.project(), 6);
    assert_eq!(saved("dev"), "Bool(true)");
    assert_eq!(saved("step"), "Int(2)", "the game's value, not the default");
    assert_eq!(
        saved("seen"),
        r#"String("main,second")"#,
        "one module for every script"
    );
    assert_eq!(saved("readied"), "Int(1)", "the scene change kept the node");
    assert_eq!(saved("ticks"), "Int(12)", "it ran every frame, two a frame");
}

#[test]
fn a_plugin_that_is_off_or_not_there_is_not_part_of_the_game() {
    let game = Game::new("off");
    // No plugins.ron: every plugin is off, and the game's `require` says so.
    let (loaded, assets) = ProjectRun::new(game.project()).load().unwrap();
    assert!(loaded.plugins.is_empty());
    assert!(loaded.tree.find_persistent("Counter").is_none());
    let mut run = loaded.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(run.init());
    run.process(1.0 / 60.0);
    let errors = run.tree.take_script_errors();
    assert!(
        errors
            .iter()
            .any(|e| e.contains("the plugin `counter` is not on in this game")),
        "{errors:?}"
    );

    // Turned on with its folder gone, as in an export of a plugin that
    // does not ship: off, and the game goes on.
    game.write(
        "game/plugins.ron",
        r#"(plugins: {"counter": (), "dev-menu": (), "gone": ()})"#,
    );
    std::fs::remove_dir_all(game.project().join("plugins/dev-menu")).unwrap();
    let (loaded, _) = ProjectRun::new(game.project()).load().unwrap();
    assert_eq!(loaded.plugins.missing, ["dev-menu", "gone"]);
    let saved = game.play(&game.project(), 3);
    assert_eq!(saved("dev"), "Bool(false)");
    assert_eq!(saved("step"), "Int(1)", "its default");
}

#[test]
fn a_build_takes_the_plugins_that_are_on_and_ship() {
    let game = Game::new("build");
    game.write(
        "game/plugins.ron",
        r#"(plugins: {"counter": (), "dev-menu": ()})"#,
    );
    let shipped = ember::project::shipped_files(&game.project()).unwrap();
    let plugin_files: Vec<&str> = shipped
        .iter()
        .map(String::as_str)
        .filter(|f| f.starts_with("plugins"))
        .collect();
    assert_eq!(
        plugin_files,
        [
            "plugins.ron",
            "plugins/counter/count.luau",
            "plugins/counter/counter.escene",
            "plugins/counter/counter.luau",
            "plugins/counter/plugin.ron",
        ],
        "no dev-menu (it does not ship), no editor/ and no tests/"
    );

    // The build, as an exported game has it: only those files.
    let built = game.root.join("built");
    for file in &shipped {
        let to = built.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(game.project().join(file), to).unwrap();
    }
    let saved = game.play(&built, 6);
    assert_eq!(
        saved("dev"),
        "Bool(false)",
        "the dev menu is not in the build"
    );
    assert_eq!(saved("seen"), r#"String("main,second")"#);
    assert_eq!(saved("ticks"), "Int(6)");
}

#[test]
fn what_is_wrong_with_a_plugin_stops_the_game_with_its_file_named() {
    let game = Game::new("wrong");
    game.write("game/plugins.ron", r#"(plugins: {"counter": ()})"#);
    let error = |game: &Game| {
        ProjectRun::new(game.project())
            .load()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };

    std::fs::remove_file(game.project().join("plugins/counter/counter.escene")).unwrap();
    assert!(
        error(&game).contains("plugins/counter/counter.escene"),
        "{}",
        error(&game)
    );

    game.write(
        "game/plugins/counter/counter.escene",
        "(format: 1, nodes: [",
    );
    assert!(
        error(&game).contains("plugins/counter/counter.escene"),
        "{}",
        error(&game)
    );

    game.write(
        "game/plugins/counter/plugin.ron",
        r#"(name: "Counter", needs: "99.0")"#,
    );
    assert!(
        error(&game).contains("needs Ember 99.0"),
        "{}",
        error(&game)
    );

    game.write("game/plugins.ron", "(plugins: oops)");
    assert!(error(&game).contains("plugins.ron"), "{}", error(&game));
}
