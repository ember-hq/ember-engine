//! The demo project plays on mocks with no game code: the built-in
//! classes, the tile sets and sprite frames attached by path.

use ember::ProjectRun;
use ember::prelude::*;
use ember::servers::{MockAudio, MockRenderer, RecordedCall};

const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/demo");

#[test]
fn the_demo_loads_with_the_builtin_classes() {
    let (p, _assets) = ProjectRun::new(DEMO).load().expect("the demo loads");
    assert_eq!(p.project.slug, "ember-player-demo");
    let root = p.tree.root().unwrap();
    for name in ["Word", "Ground", "Spark"] {
        assert!(p.tree.find(root, name).is_some(), "{name}");
    }
    let word = p.tree.find(root, "Word").unwrap();
    assert!(p.tree.get_as::<TileMap>(word).unwrap().tile_set().is_some());
}

#[test]
fn the_demo_draws_its_tiles_and_spark() {
    let (p, assets) = ProjectRun::new(DEMO).load().unwrap();
    let mut game = p
        .scene_loop(MockRenderer::new(), MockAudio::new())
        .with_assets(assets);
    assert!(game.init());
    game.process(1.0 / 60.0);
    game.draw();
    let ember = Color::new(1.0, 0.45, 0.15, 1.0);
    let spark = Color::new(1.0, 0.85, 0.4, 1.0);
    let fills: Vec<Color> = game
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { color, .. } => Some(*color),
            _ => None,
        })
        .collect();
    // EMBER is 5 rows of 21 cells, 53 of them lit.
    assert_eq!(fills.iter().filter(|&&c| c == ember).count(), 53);
    assert_eq!(fills.iter().filter(|&&c| c == spark).count(), 1);
}

#[test]
fn the_index_lists_the_demo() {
    let files = ember::project::index_files(std::path::Path::new(DEMO)).unwrap();
    assert_eq!(
        files,
        [
            "game.eproject",
            "scenes/main.escene",
            "sprites/spark.esprites",
            "tiles/ember.etileset",
            "uid_registry.ron"
        ]
    );
}
