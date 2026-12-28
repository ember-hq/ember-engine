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
    for (words, why) in [
        (&["plugins", "game", "add"][..], "add takes one plugin"),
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

    // A plugin file that does not read is named, not its scripts.
    write(
        &root,
        "plugins/kit/plugin.ron",
        r#"(name: "Kit", needs: "soon")"#,
    );
    let found = problems(&root);
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("plugins/kit/plugin.ron") && p.contains("`needs`")),
        "{found:#?}"
    );
    write(&root, "plugins.ron", "(plugins: oops)");
    let found = problems(&root);
    assert!(
        found.iter().any(|p| p.starts_with("plugins.ron")),
        "{found:#?}"
    );
    let _ = std::fs::remove_dir_all(root);
}
