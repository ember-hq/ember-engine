//! The fell check's game (`crates/ember-player/fellcheck`, v0.5 wave 3)
//! runs headless, felled by clicks: the procgen ground is made in chunks
//! and holds the stump, the notch and the back cut thin the trunk's
//! wood until the tree tips over, its hinge breaks when the notch
//! closes, the tree lies down, and a saw cut splits it into two rigid
//! logs. No script fails. Its own test binary: it sets the log's sink.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::log::{self, Level};
use ember::input::{Input, InputSink};
use ember::prelude::Vec2;
use ember::scene::{CarvableSprite, ChunkedTileMap, HingeJoint2D, NodeId, RigidBody2D, SceneLoop};
use ember::servers::{MockAudio, MockRenderer};
use std::sync::Mutex;

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fellcheck");

type Game = SceneLoop<MockRenderer, MockAudio>;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep(level: Level, line: &str) {
    if level == Level::Info {
        LINES.lock().unwrap().push(line.to_string());
    } else {
        panic!("{level:?}: {line}");
    }
}

fn frame(game: &mut Game, input: Input) {
    game.set_input(input);
    game.physics_process(1.0 / 60.0);
    game.process(1.0 / 60.0);
    game.draw();
}

fn frames(game: &mut Game, n: usize) {
    for _ in 0..n {
        frame(game, Input::default());
    }
}

/// A left click at a point of the 320 × 180 world (the mock screen is
/// the game's own size, so screen and world agree).
fn click(game: &mut Game, at: Vec2) {
    let down = |pressed: bool| Input {
        mouse_pos: at,
        mouse_left_pressed: pressed,
        mouse_left_down: pressed,
        mouse_left_released: !pressed,
        ..Default::default()
    };
    frame(game, down(true));
    frame(game, down(false));
}

fn find(game: &Game, path: &str) -> Option<NodeId> {
    let root = game.tree.root().unwrap();
    game.tree.find(root, path)
}

fn body(game: &Game, path: &str) -> RigidBody2D {
    let id = find(game, path).expect(path);
    game.tree.get_as::<RigidBody2D>(id).expect(path).clone()
}

fn rigid_bodies(game: &Game) -> Vec<String> {
    let root = game.tree.root().unwrap();
    game.tree
        .children(root)
        .iter()
        .filter_map(|c| game.tree.get_as::<RigidBody2D>(*c))
        .map(|b| ember::scene::NodeName::name(b).to_string())
        .collect()
}

#[test]
fn the_fell_check_fells_its_tree_and_saws_it_in_two() {
    log::set_sink(keep);
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the fell check game loads");
    assert_eq!(p.project.physics.pixels_per_metre, 24.0);
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    frames(&mut game, 30);

    // The ground came from chunks, and the tree stands on its stump,
    // leaning 3° toward the notch side.
    let map = find(&game, "Ground").unwrap();
    let map = game.tree.get_as::<ChunkedTileMap>(map).unwrap();
    assert!(map.loaded_chunks().len() >= 3);
    let stump = game.tree.global_transform(find(&game, "Stump").unwrap());
    let below = map.world_to_cell(stump.translation + Vec2::new(0.0, 8.0));
    assert!(
        below.is_some_and(|(x, y)| map.get_cell(x, y).is_some()),
        "ground under the stump"
    );
    let tree = body(&game, "Tree");
    assert!((tree.transform.rotation.to_degrees() - 3.0).abs() < 0.2);

    // The notch: three strokes from the right take the wood to half.
    // A fourth does nothing: the notch is deep enough.
    for _ in 0..4 {
        click(&mut game, Vec2::new(100.0, 130.0));
    }
    let wood = |game: &Game| {
        let t = find(game, "Tree/Trunk").unwrap();
        let t = game.tree.get_as::<CarvableSprite>(t).unwrap();
        (104..=118)
            .map(|row| t.count_solid(0, row, 14, 1))
            .min()
            .unwrap()
    };
    assert_eq!(wood(&game), 7);
    frames(&mut game, 30);
    let still = body(&game, "Tree").transform.rotation.to_degrees();
    assert!(
        (still - 3.0).abs() < 0.2,
        "half the wood still holds it: {still}"
    );

    // The back cut: two strokes from the left leave 4 pixels of wood (a
    // third does nothing: the last wood is the hinge), too thin to hold
    // the tree: it tips over, the hinge breaks when the
    // notch closes (70°), and the tree lies on the ground.
    for _ in 0..3 {
        click(&mut game, Vec2::new(30.0, 130.0));
    }
    assert_eq!(wood(&game), 4);
    frames(&mut game, 240);
    let hinge = find(&game, "Hinge").unwrap();
    let hinge = game.tree.get_as::<HingeJoint2D>(hinge).unwrap();
    assert!(hinge.is_broken());
    assert!((62.0..75.0).contains(&hinge.angle()), "{}", hinge.angle());
    let fallen = body(&game, "Tree");
    let lean = fallen.transform.rotation.to_degrees();
    assert!((80.0..100.0).contains(&lean), "lies down: {lean}");
    assert!(fallen.transform.position.x > 110.0, "top to the right");
    assert!(fallen.linear_velocity.length() < 1.0);
    assert_eq!(rigid_bodies(&game), ["Tree"]);

    // A saw cut across the fallen trunk: two logs, each its own rigid
    // body, both lying where the trunk lay (the butt log may slant from
    // the stump down to the ground).
    let at = fallen.transform.position - Vec2::new(24.0, 0.0);
    click(&mut game, at);
    frames(&mut game, 120);
    assert_eq!(rigid_bodies(&game), ["Tree", "Tree_1"]);
    for name in ["Tree", "Tree_1"] {
        let log = body(&game, name);
        let lean = log.transform.rotation.to_degrees();
        assert!((60.0..120.0).contains(&lean), "{name} lies: {lean}");
        assert!(log.linear_velocity.length() < 1.0, "{name} rests");
    }
    let piece = find(&game, "Tree_1/Trunk_1").expect("the sawn-off log's wood");
    let piece = game.tree.get_as::<CarvableSprite>(piece).unwrap();
    let kept = find(&game, "Tree/Trunk").unwrap();
    let kept = game.tree.get_as::<CarvableSprite>(kept).unwrap();
    assert!(
        piece.area() > 200 && kept.area() > piece.area(),
        "{} {}",
        piece.area(),
        kept.area()
    );
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());

    let lines = LINES.lock().unwrap().clone();
    for want in [
        "fell: the hinge broke at",
        "fell:\tsaw\tTree/Trunk",
        "fell:\tsplit\t1",
    ] {
        assert!(
            lines.iter().any(|l| l.starts_with(want)),
            "{want:?} not in {lines:#?}"
        );
    }
}
