//! `check` on games laid out as the starter kit's are (ADR-091): what a
//! game that runs and opens in its own editor holds must not show as a
//! problem, and what is wrong is still found.

use ember_core::ClassDB;
use ember_editor::check::check;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

fn temp(what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-check-games-{what}-{}-{}",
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

fn lines(dir: &Path) -> Vec<String> {
    let report = check(dir, ClassDB::new()).unwrap();
    report.problems.iter().map(ToString::to_string).collect()
}

const PROJECT: &str = r#"(
    format: 1,
    name: "Test",
    slug: "test",
    main_scene: "scenes/main.escene",
)"#;

const MAIN: &str = r#"(
    format: 1,
    uid: "uid://main",
    nodes: [
        (
            name: "Main",
            class: "Node2D",
        ),
    ],
)"#;

/// A level in a scene folder the game's own editor opened (ADR-060):
/// its instance, tile set and script are named from `scenes/`, where
/// that editor keeps its `uid_registry.ron`.
const LEVEL: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (
            name: "Level",
            class: "Node2D",
            script: "logic/level.luau",
        ),
        (
            name: "Board",
            class: "TileMap",
            parent: ".",
            properties: {
                "tile_set": String("court.etileset"),
            },
        ),
        (
            name: "Lamp",
            parent: ".",
            instance: "pieces/lamp.escene",
            properties: {
                "position": Vec2(10.0, 20.0),
            },
        ),
    ],
    connections: [
        (
            signal: "ready",
            from: ".",
            to: ".",
            method: "on_ready",
        ),
    ],
)"#;

const LAMP: &str = r#"(
    format: 1,
    uid: "uid://lamp",
    nodes: [
        (
            name: "Lamp",
            class: "Node2D",
        ),
    ],
)"#;

/// A game whose levels are named from its scene folder.
fn scene_folder_game() -> PathBuf {
    let dir = temp("scene-folder");
    write(&dir, "game.eproject", PROJECT);
    write(&dir, "scenes/main.escene", MAIN);
    write(&dir, "scenes/levels/1.escene", LEVEL);
    write(&dir, "scenes/pieces/lamp.escene", LAMP);
    write(
        &dir,
        "scenes/court.etileset",
        "(tiles: [(symbol: '#', name: \"wall\")])\n",
    );
    write(
        &dir,
        "scenes/logic/level.luau",
        "export = { par = 3 }\n\nfunction on_ready(self) end\n",
    );
    write(
        &dir,
        "scenes/uid_registry.ron",
        "(\n    assets: {\n        \"pieces/lamp.escene\": \"uid://lamp\",\n    },\n)",
    );
    dir
}

#[test]
fn a_scene_folder_with_its_own_registry_names_files_from_there() {
    let dir = scene_folder_game();
    assert_eq!(lines(&dir), Vec::<String>::new());
    // Read only: the registry is as it was.
    assert!(
        !std::fs::read_to_string(dir.join("scenes/uid_registry.ron"))
            .unwrap()
            .contains("uid://level")
    );
}

#[test]
fn a_scene_folder_with_its_own_registry_still_finds_what_is_missing() {
    let dir = scene_folder_game();
    write(
        &dir,
        "scenes/levels/2.escene",
        &LEVEL
            .replace("uid://level", "uid://level2")
            .replace("court.etileset", "cuort.etileset")
            .replace("pieces/lamp.escene", "pieces/lump.escene")
            .replace("logic/level.luau", "logic/levle.luau"),
    );
    assert_eq!(
        lines(&dir),
        [
            "scenes/levels/2.escene:6: `Level`: no script `logic/levle.luau` (did you mean \
             `logic/level.luau`?)",
            "scenes/levels/2.escene:15: `Board`: `tile_set` names `cuort.etileset`, which is \
             not there (did you mean `court.etileset`?)",
            "scenes/levels/2.escene:19: `Lamp` instances `pieces/lump.escene`, which is not there \
             (did you mean `pieces/lamp.escene`?)",
        ]
    );
}

#[test]
fn without_its_own_registry_a_scene_folder_names_files_from_the_project() {
    // A project game's scenes name files from the game folder: the
    // player reads them so, and `pieces/lamp.escene` is not there.
    let dir = scene_folder_game();
    std::fs::remove_file(dir.join("scenes/uid_registry.ron")).unwrap();
    let found = lines(&dir);
    assert!(
        found.contains(
            &"scenes/levels/1.escene:19: `Lamp` instances `pieces/lamp.escene`, which is not \
              there (did you mean `scenes/pieces/lamp.escene`?)"
                .to_string()
        ),
        "{found:#?}"
    );
}

/// A piece whose class the game's Rust code makes.
const PIECE: &str = r#"(
    format: 1,
    uid: "uid://piece",
    nodes: [
        (
            name: "Piece",
            class: "Piece",
        ),
    ],
)"#;

#[test]
fn a_class_of_the_games_rust_code_is_told_once_with_how_to_check_it() {
    let dir = temp("rust-classes");
    write(&dir, "game.eproject", PROJECT);
    write(&dir, "scenes/main.escene", MAIN);
    write(&dir, "scenes/piece.escene", PIECE);
    write(
        &dir,
        "scenes/board.escene",
        r#"(
    format: 1,
    uid: "uid://board",
    nodes: [
        (
            name: "Board",
            class: "Node2D",
        ),
        (
            name: "Piece",
            parent: ".",
            instance: "scenes/piece.escene",
        ),
    ],
)"#,
    );
    // The instance does not tell it again: the piece's scene does.
    let found = lines(&dir);
    assert_eq!(
        found,
        ["scenes/piece.escene:6: `Piece`: no node class `Piece`"]
    );
    assert!(check(&dir, ClassDB::new()).unwrap().notes.is_empty());
    // A game folder that is a Rust crate gets a note on how to check
    // it with its own classes.
    write(&dir, "Cargo.toml", "[package]\nname = \"test\"\n");
    let report = check(&dir, ClassDB::new()).unwrap();
    assert_eq!(report.problems.len(), 1);
    assert_eq!(report.notes.len(), 1);
    assert!(
        report.notes[0]
            .starts_with("`Piece` is not built in, and this game folder is a Rust crate"),
        "{}",
        report.notes[0]
    );
    assert!(report.notes[0].contains("-- check <game folder>"));
}

#[test]
fn the_main_scene_names_files_from_the_game_folder_as_the_player_reads_it() {
    // In the scene folder with its own registry, but the player opens it.
    let dir = scene_folder_game();
    write(
        &dir,
        "scenes/main.escene",
        r#"(
    format: 1,
    uid: "uid://main",
    nodes: [
        (
            name: "Main",
            class: "Node2D",
        ),
        (
            name: "Lamp",
            parent: ".",
            instance: "pieces/lamp.escene",
        ),
    ],
)"#,
    );
    assert_eq!(
        lines(&dir),
        [
            "scenes/main.escene:10: `Lamp` instances `pieces/lamp.escene`, which is not there \
          (did you mean `scenes/pieces/lamp.escene`?)"
        ]
    );
}

#[test]
fn an_export_folder_is_not_read_as_the_game() {
    let dir = temp("export");
    write(&dir, "game.eproject", PROJECT);
    write(&dir, "scenes/main.escene", MAIN);
    // What File > Export leaves: copies of the game's scenes, same uids.
    write(&dir, "export/web/scenes/main.escene", MAIN);
    write(&dir, "export/desktop/test/scenes/main.escene", MAIN);
    assert_eq!(lines(&dir), Vec::<String>::new());
    // A folder named `export` deeper in the game is still the game's.
    write(&dir, "levels/export/copy.escene", MAIN);
    let found = lines(&dir);
    assert!(
        found
            .iter()
            .any(|l| l.contains("levels/export/copy.escene")),
        "{found:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
