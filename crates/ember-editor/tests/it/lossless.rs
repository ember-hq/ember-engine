//! Lossless documents: a `Document` saves back what it opened,
//! ext resources, connections and unknown properties included.

use crate::nodes;

use ember_editor::Document;
use nodes::{Hit, Player};
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const FIXTURE: &str = "assets/test_fixtures/player.escene";

/// Every engine `.escene` (under `crates/` and `assets/`) and the test
/// that round-trips it. A new scene needs a byte-for-byte test and a line
/// here. Game scenes are covered by their game: see
/// `every_game_with_scenes_has_an_editor_test`.
const COVERED: &[(&str, &str)] = &[
    (
        "crates/ember-player/dissolvecheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (FIXTURE, "crates/ember-editor/tests/it/lossless.rs"),
    (
        "crates/ember-editor/tests/fixtures/brush/board.escene",
        "crates/ember-editor/tests/it/tile_brush.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/cycle/a.escene",
        "crates/ember-editor/tests/it/instances.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/cycle/b.escene",
        "crates/ember-editor/tests/it/instances.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/instances/levels/yard.escene",
        "crates/ember-editor/tests/it/instances.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/instances/pieces/crate.escene",
        "crates/ember-editor/tests/it/instances.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/transforms/group.escene",
        "crates/ember-editor/tests/it/transforms.rs",
    ),
    (
        "crates/ember-player/demo/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/demo/scenes/fox.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/hourglass/scenes/crate.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/hourglass/scenes/critter.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/hourglass/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/passcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/parallaxcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/procgencheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/chunkcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/physicscheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/carvecheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/fellcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/snowcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/mattercheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/touchcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/appcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/safecheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/fontcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/litcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/webcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/windowcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/padcheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/tonecheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-player/wintercheck/scenes/main.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-editor/tests/fixtures/scripts/scripted.escene",
        "crates/ember-editor/tests/it/lossless.rs",
    ),
    (
        "crates/ember-editor/templates/empty/scenes/main.escene",
        "crates/ember-editor/tests/it/start.rs",
    ),
    (
        "crates/ember-editor/templates/platformer/scenes/main.escene",
        "crates/ember-editor/tests/it/start.rs",
    ),
];

fn scenes_under(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !matches!(
                name.as_ref(),
                "target" | ".git" | ".claude" | "node_modules"
            ) {
                scenes_under(&path, root, out);
            }
        } else if name.ends_with(".escene") {
            let rel = path.strip_prefix(root).unwrap();
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The player's demo (built-in classes only, ADR-067) opens and saves
/// byte for byte, so it stays editable.
#[test]
fn the_player_demo_saves_unchanged() {
    let demo = repo().join("crates/ember-player/demo");
    let dir = std::env::temp_dir().join(format!("ember-demo-{}", std::process::id()));
    for rel in [
        "scenes/main.escene",
        "tiles/ember.etileset",
        "sprites/spark.esprites",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(demo.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The lit check's game (v0.5 A2): a normal-mapped sprite and a light
/// with a height open and save byte for byte.
#[test]
fn the_lit_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/litcheck");
    let dir = std::env::temp_dir().join(format!("ember-litcheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "art/stone.png", "art/stone_n.png"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The bones demo's fox, on the same game.
#[test]
fn the_player_demo_fox_saves_unchanged() {
    let game = repo().join("crates/ember-player/demo");
    let dir = std::env::temp_dir().join(format!("ember-fox-{}", std::process::id()));
    for rel in [
        "scenes/fox.escene",
        "scenes/fox.eanim",
        "art/fox_night.png",
        "art/fox_parts.png",
        "art/fox_paw.png",
        "art/fox_tail.png",
        "fox_paw.emesh",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/fox.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The parallax check's game (v0.5 A6): its parallax layers (scroll
/// factors, repeats, fog) open and save byte for byte.
#[test]
fn the_parallax_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/parallaxcheck");
    let dir = std::env::temp_dir().join(format!("ember-parallaxcheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/drive.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The procgen check's game (v0.5 G1): its seed, noise layers, scatters
/// and their kinds open and save byte for byte.
#[test]
fn the_procgen_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/procgencheck");
    let dir = std::env::temp_dir().join(format!("ember-procgencheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/forest.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The physics check's game (v0.5 P1): its rigid bodies and joints
/// (densities, limits, motor, break limits) open and save byte for byte.
#[test]
fn the_physics_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/physicscheck");
    let dir = std::env::temp_dir().join(format!("ember-physicscheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/check.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The chunk check's game (v0.5 T1): its endless map (chunk size and
/// rows, seed, rebase distance, no edits) opens and saves byte for byte,
/// though the edit view made chunks around it.
#[test]
fn the_chunk_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/chunkcheck");
    let dir = std::env::temp_dir().join(format!("ember-chunkcheck-{}", std::process::id()));
    for rel in [
        "game.eproject",
        "scenes/main.escene",
        "scripts/forest.luau",
        "tiles/forest.etileset",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.resolve_tile_sets();
    doc.stream_chunks(ember_core::math::Rect::new(-200.0, 0.0, 900.0, 400.0));
    let id = doc
        .tree()
        .find(doc.tree().root().unwrap(), "World/Ground")
        .unwrap();
    let held = doc
        .tree()
        .get_as::<ember_scene::ChunkedTileMap>(id)
        .unwrap()
        .loaded_chunks()
        .len();
    assert!(held > 0, "the edit view shows chunks");
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The snow check's game (v0.5 W2): its snow layer (no edits) opens and
/// saves byte for byte, though the edit view laid it over the map's
/// chunks.
#[test]
fn the_snow_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/snowcheck");
    let dir = std::env::temp_dir().join(format!("ember-snowcheck-{}", std::process::id()));
    for rel in [
        "game.eproject",
        "scenes/main.escene",
        "scripts/snow.luau",
        "scripts/walker.luau",
        "tiles/ground.etileset",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.resolve_tile_sets();
    let root = doc.tree().root().unwrap();
    doc.stream_chunks(ember_core::math::Rect::new(-200.0, 0.0, 900.0, 400.0));
    let snow = doc.tree().find(root, "World/Snow").unwrap();
    let layer = doc
        .tree()
        .get_as::<ember_scene::SurfaceLayer2D>(snow)
        .unwrap();
    assert!(
        !layer.loaded_chunks().is_empty(),
        "the edit view shows snow"
    );
    // Its starting depth from the noise; no ground under it, as the
    // map's chunks are made by the script, which the edit view does not
    // run.
    assert!(layer.depth_at(100.0) > 0.0);
    assert_eq!(layer.ground_y(100.0), None);
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The 100,000 grains demo (ADR-154): its room and the two scenes it
/// spawns.
#[test]
fn the_hourglass_demo_saves_unchanged() {
    let game = repo().join("crates/ember-player/hourglass");
    let dir = std::env::temp_dir().join(format!("ember-hourglass-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::copy(game.join("game.eproject"), dir.join("game.eproject")).unwrap();
    for name in ["main", "critter", "crate"] {
        let path = dir.join(format!("scenes/{name}.escene"));
        std::fs::copy(game.join(format!("scenes/{name}.escene")), &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut classes = ember_scene::builtin_classes();
        ember_ui::register_classes(&mut classes);
        let mut doc = Document::open(&path, classes).unwrap();
        doc.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The day and night example (ADR-158) opens and saves byte for byte.
#[test]
fn the_dissolve_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/dissolvecheck");
    let dir = std::env::temp_dir().join(format!("ember-dissolvecheck-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::copy(game.join("game.eproject"), dir.join("game.eproject")).unwrap();
    let path = dir.join("scenes/main.escene");
    std::fs::copy(game.join("scenes/main.escene"), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The matter check's game (ADR-153) opens and saves byte for byte, and the
/// matter its script puts in is not in the file.
#[test]
fn the_matter_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/mattercheck");
    let dir = std::env::temp_dir().join(format!("ember-mattercheck-{}", std::process::id()));
    for rel in [
        "game.eproject",
        "scenes/main.escene",
        "scripts/yard.luau",
        "scripts/walker.luau",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The carve check's game (v0.5 C1): its carvable sprites (a normal map,
/// a `carved_mask`, groups) open and save byte for byte.
#[test]
fn the_carve_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/carvecheck");
    let dir = std::env::temp_dir().join(format!("ember-carvecheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/yard.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The fell check's game (v0.5 wave 3): a chunked map, a noise layer
/// with a flat stretch, a scatter, a rigid body holding a carvable
/// sprite and a hinge with a motor and break limits open and save byte
/// for byte.
#[test]
fn the_fell_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/fellcheck");
    let dir = std::env::temp_dir().join(format!("ember-fellcheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/fell.luau", "art/trunk.png"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The look check's game (v0.5 A5): its screen passes and its palette swap
/// (picture parameters, a `visible` flag) open and save byte for byte.
#[test]
fn the_look_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/passcheck");
    let dir = std::env::temp_dir().join(format!("ember-passcheck-{}", std::process::id()));
    for rel in [
        "scenes/main.escene",
        "art/clearing.png",
        "art/hero.png",
        "art/hero_palette.png",
        "art/lut_evening.png",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The web check's game (`make web-check`): its v0.4 nodes (a light
/// with shadows, materials, a `ScreenEffect`) open and save byte for byte.
#[test]
fn the_web_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/webcheck");
    let dir = std::env::temp_dir().join(format!("ember-webcheck-{}", std::process::id()));
    for rel in [
        "scenes/main.escene",
        "tiles/walls.etileset",
        "shaders/tint.eshader",
        "art/flame.png",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The touch check's game (v0.5 H1): its stick and button, with their
/// actions and anchors, open and save byte for byte.
#[test]
fn the_touch_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/touchcheck");
    let dir = std::env::temp_dir().join(format!("ember-touchcheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/yard.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let mut doc = Document::open(&path, classes).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The app-life check's game (v0.5 H3): its saplings and labels open
/// and save byte for byte.
#[test]
fn the_app_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/appcheck");
    let dir = std::env::temp_dir().join(format!("ember-appcheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/clearing.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let mut doc = Document::open(&path, classes).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The safe area check's game (v0.5 H2): a `UiRoot` and its HUD open
/// and save byte for byte.
#[test]
fn the_safe_area_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/safecheck");
    let dir = std::env::temp_dir().join(format!("ember-safecheck-{}", std::process::id()));
    for rel in ["scenes/main.escene", "scripts/hud.luau"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    }
    let path = dir.join("scenes/main.escene");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let mut doc = Document::open(&path, classes).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// A scripted node (ADR-068) keeps its `script:` and its exported
/// fields (`height`, `speed`, which `Shape2D` does not have) through an
/// open and a save, and through an edit of a real property.
#[test]
fn a_scripted_node_keeps_its_script_and_exports() {
    let source = repo().join("crates/ember-editor/tests/fixtures/scripts/scripted.escene");
    let dir = std::env::temp_dir().join(format!("ember-scripted-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scripted.escene");
    std::fs::copy(&source, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    let bob = doc.find("Bob").unwrap();
    doc.set_property_text(bob, "position", "50, 20").unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        text.replace("Vec2(40.0, 20.0)", "Vec2(50.0, 20.0)"),
        "only the edited value moved"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_engine_escene_has_a_round_trip_test() {
    let root = repo().canonicalize().unwrap();
    let mut found = Vec::new();
    for dir in ["crates", "assets"] {
        scenes_under(&root.join(dir), &root, &mut found);
    }
    found.sort();
    let mut covered: Vec<_> = COVERED.iter().map(|(s, _)| s.to_string()).collect();
    covered.sort();
    assert_eq!(found, covered, "add a round-trip test for each new scene");
}

/// A game's scenes are its own to round-trip, with its own `ClassDB`:
/// any game folder holding an `.escene` has a `tests/editor.rs` that
/// opens and saves each one unchanged. A project folder has no crate to
/// hold one: `afterglow_files.rs` opens and saves its files.
#[test]
fn every_game_with_scenes_has_an_editor_test() {
    let root = repo().canonicalize().unwrap();
    let Ok(games) = std::fs::read_dir(root.join("games")) else {
        return;
    };
    for game in games.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let mut found = Vec::new();
        scenes_under(&game, &root, &mut found);
        if game.join("game.eproject").is_file() && !game.join("Cargo.toml").is_file() {
            continue;
        }
        if !found.is_empty() {
            assert!(
                game.join("tests/editor.rs").is_file(),
                "{} has scenes but no tests/editor.rs",
                game.display()
            );
        }
    }
}

fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ember-lossless-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("player.escene");
    std::fs::copy(repo().join(FIXTURE), &path).unwrap();
    path
}

#[test]
fn opening_and_saving_the_fixture_changes_no_byte() {
    let path = scratch("bytes");
    let before = std::fs::read(&path).unwrap();
    let mut doc = Document::open(&path, nodes::classes()).unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn an_edit_keeps_ext_resources_connections_and_unknown_properties() {
    let path = scratch("edit");
    let mut doc = Document::open(&path, nodes::classes()).unwrap();
    let sprite = doc.find("Sprite").unwrap();
    doc.set_property_text(sprite, "size", "64, 64").unwrap();
    doc.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for kept in [
        r#"uid: "uid://sprite_player_a3b1c""#,
        r#"path: "sprites/player.png""#,
        r#"method: "on_hit""#,
        r#""mystery": Bool(true)"#,
        r#""speed": Int(5)"#,
        "Vec2(64.0, 64.0)",
    ] {
        assert!(text.contains(kept), "`{kept}` missing from\n{text}");
    }
    // Defaults the file left out stay out.
    assert!(!text.contains("texture"), "{text}");
}

#[test]
fn an_edited_value_is_written_as_the_node_holds_it() {
    let path = scratch("retype");
    let mut doc = Document::open(&path, nodes::classes()).unwrap();
    doc.set_property_text(doc.root(), "speed", "7").unwrap();
    doc.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""speed": Float(7.0)"#), "{text}");
    assert!(!text.contains("Int(5)"), "{text}");
}

#[test]
fn the_fixture_connection_is_wired_in_the_document() {
    let doc = Document::open(scratch("wired"), nodes::classes()).unwrap();
    assert_eq!(doc.tree().signals().len(), 1);
    // The receiver itself, as the wired handler calls it.
    let mut p = Player::default();
    p.on_hit(&Hit);
    assert_eq!(p.hits, 1);
}

/// A scene written by a script (Afterglow's `make_courses.py`) says
/// `visible` and `z` as properties and ends with a line break: it saves
/// back as it was, and an edit lands in the property, not in a second
/// header field (E2, ADR-072).
#[test]
fn visible_and_z_written_as_properties_stay_properties() {
    let text = r#"(
    format: 1,
    uid: "uid://props",
    nodes: [
        (
            name: "Ghost",
            class: "Sprite",
            properties: {
                "visible": Bool(false),
                "z": Float(-10.0),
            },
        ),
    ],
)
"#;
    let path = scratch("props-visible").with_file_name("ghost.escene");
    std::fs::write(&path, text).unwrap();
    let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    let root = doc.root();
    doc.set_property(root, "visible", &ember_core::Variant::Bool(true))
        .unwrap();
    doc.set_property(root, "z", &ember_core::Variant::Float(2.0))
        .unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"visible\": Bool(true)"), "{saved}");
    assert!(saved.contains("\"z\": Float(2.0)"), "{saved}");
    assert!(
        !saved.contains("visible: ") && !saved.contains(" z: "),
        "{saved}"
    );
    assert!(saved.ends_with(")\n"));
    let again = Document::open(&path, ember_scene::builtin_classes()).unwrap();
    let node = again.tree().get(again.root()).unwrap();
    assert!(node.visible());
    assert_eq!(node.z(), 2.0);
}

/// The pixel font check's game (v0.5 E1): pixel-font labels, NinePatch
/// boxes and a skinned HUD open and save byte for byte.
#[test]
fn the_pixel_font_check_game_saves_unchanged() {
    let game = repo().join("crates/ember-player/fontcheck");
    let dir = std::env::temp_dir().join(format!("ember-fontcheck-{}", std::process::id()));
    let rel = "scenes/main.escene";
    std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
    std::fs::copy(game.join(rel), dir.join(rel)).unwrap();
    let path = dir.join(rel);
    let text = std::fs::read_to_string(&path).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let mut doc = Document::open(&path, classes).unwrap();
    doc.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved, text);
}

/// The CI rig's games (docs/guides/untouched-platforms.md): the window
/// check's picture and the gamepad and sound checks' scenes open and
/// save byte for byte.
#[test]
fn the_rig_check_games_save_unchanged() {
    for game in ["windowcheck", "padcheck", "tonecheck"] {
        let source = repo().join("crates/ember-player").join(game);
        let dir = std::env::temp_dir().join(format!("ember-{game}-{}", std::process::id()));
        let rel = "scenes/main.escene";
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(source.join(rel), dir.join(rel)).unwrap();
        let path = dir.join(rel);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut doc = Document::open(&path, ember_scene::builtin_classes()).unwrap();
        doc.save().unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved, text, "{game}");
    }
}
