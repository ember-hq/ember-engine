//! The demo project plays on mocks with no game code: the built-in
//! classes, the tile sets and sprite frames attached by path, and their
//! textures loaded in `ready` (ADR-069).

use ember::ProjectRun;
use ember::prelude::*;
use ember::servers::{MockAudio, MockRenderer, RecordedCall};

const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/demo");

#[test]
fn the_demo_loads_with_the_builtin_classes() {
    let (p, _assets) = ProjectRun::new(DEMO).load().expect("the demo loads");
    assert_eq!(p.project.slug, "ember-player-demo");
    let root = p.tree.root().unwrap();
    for name in [
        "Word",
        "Ground",
        "Spark",
        "Moon",
        "LeftFlame",
        "RightFlame",
        "Caption",
    ] {
        assert!(p.tree.find(root, name).is_some(), "{name}");
    }
    let word = p.tree.find(root, "Word").unwrap();
    assert!(p.tree.get_as::<TileMap>(word).unwrap().tile_set().is_some());
}

#[test]
fn the_demo_draws_textured_tiles_sprites_a_shape_and_text() {
    let (p, assets) = ProjectRun::new(DEMO).load().unwrap();
    let mut game = p
        .scene_loop(MockRenderer::new(), MockAudio::new())
        .with_assets(assets);
    assert!(game.init());
    game.process(1.0 / 60.0);
    game.draw();
    let calls = game.rendering().calls();
    let count = |f: &dyn Fn(&RecordedCall) -> bool| calls.iter().filter(|c| f(c)).count();
    // Three textures, all pixel art: loaded once each, drawn Nearest.
    let created: std::collections::BTreeSet<_> = calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::CreateTexture(id) => Some(id.raw()),
            _ => None,
        })
        .collect();
    let nearest: std::collections::BTreeSet<_> = calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::SetTextureFilter(id, ember::servers::TextureFilter::Nearest) => {
                Some(id.raw())
            }
            _ => None,
        })
        .collect();
    assert_eq!(created.len(), 3);
    assert_eq!(nearest, created);
    // EMBER is 53 lit cells, the ground 2 × 27, plus the spark's frame
    // and two flames: every one a textured sprite, no fallback colour.
    assert_eq!(
        count(&|c| matches!(c, RecordedCall::DrawSprite { .. })),
        53 + 54 + 1 + 2
    );
    assert_eq!(count(&|c| matches!(c, RecordedCall::DrawRect { .. })), 0);
    assert_eq!(count(&|c| matches!(c, RecordedCall::DrawCircle { .. })), 1);
    assert!(calls.iter().any(|c| matches!(c,
        RecordedCall::DrawText { text, .. } if text == "built-in nodes, no code")));
}

#[test]
fn the_index_lists_the_demo() {
    let files = ember::project::index_files(std::path::Path::new(DEMO)).unwrap();
    assert_eq!(
        files,
        [
            "art/flame.png",
            "art/spark.png",
            "art/tiles.png",
            "game.eproject",
            "scenes/main.escene",
            "sprites/spark.esprites",
            "tiles/ember.etileset",
            "uid_registry.ron"
        ]
    );
}
