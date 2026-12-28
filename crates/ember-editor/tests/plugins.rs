//! A game's plugins in the editor (ADR-144): `ember-editor plugins`
//! reads its arguments, and `check` says what is wrong with a game's
//! plugins and leaves alone those that are off.

use ember_core::ClassDB;
use ember_editor::check::check;
use ember_editor::cli::Command;
use ember_editor::plugins::{Action, PluginsArgs};
use std::path::{Path, PathBuf};

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A game with one scripted scene, in a fresh folder.
fn game(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "ember-editor-plugins-it-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    write(
        &root,
        "game.eproject",
        r#"(name: "Plugged", slug: "plugged-check", main_scene: "scenes/main.escene")"#,
    );
    write(
        &root,
        "scenes/main.escene",
        r#"(format: 1, uid: "uid://plugged_check_main", nodes: [
            (name: "Main", class: "Node2D", script: "scripts/main.luau"),
        ])"#,
    );
    write(&root, "scripts/main.luau", "function ready(self) end\n");
    root
}

fn problems(root: &Path) -> Vec<String> {
    check(root, ClassDB::new())
        .unwrap()
        .problems
        .iter()
        .map(|p| p.to_string())
        .collect()
}

#[test]
fn the_plugins_command_reads_its_arguments() {
    let parse = |words: &[&str]| match Command::parse(&args(words)) {
        Some(Ok(Command::Plugins(args))) => Ok(args),
        Some(Err(e)) => Err(e),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        parse(&["plugins"]),
        Ok(PluginsArgs {
            project: ".".into(),
            action: Action::List,
            libraries: vec![],
            json: false,
        })
    );
    let list = parse(&[
        "plugins",
        "game",
        "--library",
        "a",
        "--json",
        "--library",
        "b",
    ])
    .unwrap();
    assert_eq!((list.project.as_str(), list.json), ("game", true));
    assert_eq!(list.libraries, ["a", "b"]);
    assert_eq!(
        parse(&["plugins", "game", "add", "kit"]).unwrap().action,
        Action::Add("kit".into())
    );
    assert_eq!(
        parse(&["plugins", "game", "remove", "kit"]).unwrap().action,
        Action::Remove("kit".into())
    );
    assert_eq!(
        parse(&["plugins", "game", "on", "kit"]).unwrap().action,
        Action::Enable("kit".into(), true)
    );
    assert_eq!(
        parse(&["plugins", "game", "off", "kit"]).unwrap().action,
        Action::Enable("kit".into(), false)
    );
    assert_eq!(
        parse(&["plugins", "game", "set", "kit", "speed", "2"])
            .unwrap()
            .action,
        Action::Set {
            id: "kit".into(),
            name: "speed".into(),
            value: "2".into(),
        }
    );
    let action = |words: &[&str]| parse(&[&["plugins", "game"], words].concat());
    let url = "https://example.com/me/kits";
    let Ok(Action::Get(address)) =
        action(&["add", url, "--at", "v1", "--folder", "kit/"]).map(|a| a.action)
    else {
        panic!("an address is got with git");
    };
    assert_eq!(
        (&*address.url, &*address.at, &*address.folder),
        (url, "v1", "kit")
    );
    assert_eq!(action(&["updates"]).unwrap().action, Action::Updates);
    assert_eq!(action(&["restore"]).unwrap().action, Action::Restore);
    assert_eq!(
        action(&["update", "kit", "--replace"]).unwrap().action,
        Action::Update {
            id: "kit".into(),
            replace: true,
        }
    );
    for (words, why) in [
        (
            &["plugins", "game", "add", "kit", "--at", "v1"][..],
            "go with add and an address",
        ),
        (&["plugins", "game", "add", "http://x.y/z"], "is not taken"),
        (
            &["plugins", "game", "on", "kit", "--replace"],
            "goes with update",
        ),
        (&["plugins", "game", "updates", "kit"], "takes nothing more"),
        (&["plugins", "game", "add"], "add takes one plugin"),
        (&["plugins", "game", "set", "kit", "speed"], "set takes"),
        (
            &["plugins", "game", "paint", "kit"],
            "unknown plugins command paint",
        ),
        (&["plugins", "game", "--fast"], "unknown option --fast"),
        (
            &["plugins", "game", "--library"],
            "--library needs a folder",
        ),
        (
            &["plugins", "game", "on", "kit", "--json"],
            "--json is for the list",
        ),
    ] {
        let e = parse(words).unwrap_err();
        assert!(e.contains(why), "{words:?}: {e}");
    }
    assert!(matches!(
        Command::parse(&args(&["plugins", "--help"])),
        Some(Ok(Command::Help(_)))
    ));
}

#[test]
fn check_reads_the_plugins_that_are_on_and_says_what_is_wrong() {
    let root = game("check");
    write(
        &root,
        "plugins/kit/plugin.ron",
        r#"(
    name: "Kit",
    autoload: "kit.escene",
    nodes: [(name: "KitButton", scene: "button.escene")],
    settings: [(name: "speed", default: 1.0, max: 4.0)],
)"#,
    );
    write(
        &root,
        "plugins/kit/kit.escene",
        r#"(format: 1, uid: "uid://kit_plugin", nodes: [
            (name: "Kit", class: "Node2D", script: "plugins/kit/kit.luau"),
        ])"#,
    );
    write(
        &root,
        "plugins/kit/kit.luau",
        "local m = require(\"plugins/kit/lib\")\nfunction ready(self) end\n",
    );
    write(&root, "plugins/kit/lib.luau", "return {}\n");
    write(&root, "plugins/kit/editor/tools.luau", "editor.save()\n");
    // Test files need `test` and `check`: compiled, not run. A broken
    // one is still said.
    write(
        &root,
        "plugins/kit/tests/kit.test.luau",
        "test(\"one\", function()\n    check.equal(1, 1)\nend)\n",
    );
    write(
        &root,
        "tests/own.test.luau",
        "test(\"mine\", function() end)\n",
    );
    write(
        &root,
        "tests/broken.test.luau",
        "test(\"cut\", function()\n",
    );
    // Off: its broken script and its missing scene are nobody's problem.
    write(
        &root,
        "plugins/old/plugin.ron",
        r#"(name: "Old", autoload: "gone.escene")"#,
    );
    write(&root, "plugins/old/old.luau", "this is not Luau");
    write(
        &root,
        "plugins.ron",
        r#"(plugins: {
    "kit": (settings: {"speed": 9.0, "colour": "red"}),
    "old": (enabled: false),
    "lost": (),
})"#,
    );
    write(
        &root,
        "scripts/main.luau",
        "local kit = require(\"plugins/kit/lib\")\nlocal old = require(\"plugins/old/old\")\n",
    );

    let found = problems(&root);
    let has = |file: &str, what: &str| {
        assert!(
            found
                .iter()
                .any(|p| p.starts_with(file) && p.contains(what)),
            "nothing about {what:?} in {file}: {found:#?}"
        );
    };
    has(
        "plugins/kit/plugin.ron:4",
        "`nodes`: the plugin has no scene `button.escene`",
    );
    has(
        "plugins.ron:4",
        "the plugin `lost` is on, but `plugins/lost/plugin.ron` is not there",
    );
    has("plugins.ron", "`speed` must be 4 or less");
    has("plugins.ron", "the plugin `kit` has no setting `colour`");
    has(
        "scripts/main.luau:2",
        "the plugin `old` is not on in this game",
    );
    has("tests/broken.test.luau:2", "");
    assert_eq!(found.len(), 6, "{found:#?}");

    // Fixed: nothing wrong, and the plugin's files were read.
    std::fs::remove_file(root.join("tests/broken.test.luau")).unwrap();
    write(
        &root,
        "plugins/kit/button.escene",
        r#"(format: 1, uid: "uid://kit_button", nodes: [
        (name: "KitButton", class: "Node2D"),
    ])"#,
    );
    write(
        &root,
        "plugins.ron",
        r#"(plugins: {"kit": (settings: {"speed": 2.0})})"#,
    );
    write(
        &root,
        "scripts/main.luau",
        "local kit = require(\"plugins/kit/lib\")\n",
    );
    let report = check(&root, ClassDB::new()).unwrap();
    assert_eq!(report.problems, vec![], "{:#?}", report.problems);
    // The two test files count among the scripts.
    assert_eq!((report.scenes, report.scripts), (3, 6));

    // A scene of the game that leans on a plugin no build has: one
    // that is off, or one for making the game only. The plugin's own
    // scenes and test scenes may.
    write(
        &root,
        "plugins/dev/plugin.ron",
        r#"(name: "Dev", ships: false)"#,
    );
    write(
        &root,
        "plugins/dev/marker.escene",
        r#"(format: 1, uid: "uid://dev_marker", nodes: [
        (name: "Marker", class: "Node2D", script: "plugins/dev/marker.luau"),
    ])"#,
    );
    write(
        &root,
        "plugins/dev/marker.luau",
        "function ready(self) end\n",
    );
    write(
        &root,
        "plugins/old/old.escene",
        r#"(format: 1, uid: "uid://old", nodes: [(name: "Old", class: "Node2D")])"#,
    );
    write(
        &root,
        "plugins.ron",
        r#"(plugins: {"kit": (settings: {"speed": 2.0}), "dev": ()})"#,
    );
    let level = r#"(format: 1, uid: "uid://level", nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Marker", parent: ".", instance: "plugins/dev/marker.escene"),
        (name: "Old", parent: ".", instance: "plugins/old/old.escene"),
        (name: "Scripted", class: "Node2D", parent: ".", script: "plugins/dev/marker.luau"),
        (name: "Button", parent: ".", instance: "plugins/kit/button.escene"),
    ])"#;
    write(&root, "scenes/level.escene", level);
    write(
        &root,
        "scenes/level.test.escene",
        &level.replace("uid://level", "uid://level_test"),
    );
    let found = problems(&root);
    let has = |file: &str, what: &str| {
        assert!(
            found
                .iter()
                .any(|p| p.starts_with(file) && p.contains(what)),
            "nothing about {what:?} in {file}: {found:#?}"
        );
    };
    has(
        "scenes/level.escene",
        "`Marker` instances `plugins/dev/marker.escene`: the plugin `dev` is for making the game",
    );
    has(
        "scenes/level.escene",
        "`Old` instances `plugins/old/old.escene`: the plugin `old` is not on in this game",
    );
    has(
        "scenes/level.escene",
        "`Scripted` has the script `plugins/dev/marker.luau`: the plugin `dev`",
    );
    // Nothing about the test scene, which no build has either.
    assert_eq!(found.len(), 3, "{found:#?}");
    std::fs::remove_file(root.join("scenes/level.escene")).unwrap();
    std::fs::remove_file(root.join("scenes/level.test.escene")).unwrap();

    // A plugin file that does not read is named, and that is all: the
    // scripts of the other plugins still load what they `require`.
    write(
        &root,
        "plugins/dev/plugin.ron",
        r#"(name: "Dev", needs: "soon")"#,
    );
    let found = problems(&root);
    assert!(
        found[0].starts_with("plugins/dev/plugin.ron") && found[0].contains("`needs`"),
        "{found:#?}"
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    write(&root, "plugins.ron", "(plugins: oops)");
    let found = problems(&root);
    assert!(
        found.iter().any(|p| p.starts_with("plugins.ron")),
        "{found:#?}"
    );
    let _ = std::fs::remove_dir_all(root);
}
