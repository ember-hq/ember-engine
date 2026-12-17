//! The game console (D2, ADR-098): a line of Luau run in the running
//! game's VM, between frames, with its globals and nodes.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{ConsoleReply, Node2D, NodeTree, PackedScene, Servers, builtin_classes};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use glam::Vec2;
use std::sync::Arc;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    assets: Arc<AssetServer>,
    render: MockRenderer,
    audio: MockAudio,
    physics: LinearPhysics,
    input: Input,
}

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Player", class: "Sprite", parent: ".", script: "scripts/player.luau", properties: { "position": Vec2(40.0, 200.0) }),
        (name: "Enemies", class: "Node2D", parent: "."),
    ],
)"#;

const BAT: &str = r#"(
    format: 1,
    uid: "uid://bat",
    nodes: [(name: "Bat", class: "Node2D")],
)"#;

const PLAYER: &str = "export = { lives = 3 }\nfunction process(self, dt) self.seen = x end\n";

impl Game {
    fn new() -> Self {
        let source = MemorySource::new()
            .with("scenes/level.escene", SCENE)
            .with("scenes/bat.escene", BAT)
            .with("scripts/player.luau", PLAYER);
        let assets = Arc::new(AssetServer::from_source(source).unwrap());
        let classes = Arc::new(builtin_classes());
        let host = LuaHost::with_assets(assets.clone())
            .unwrap()
            .with_classes(classes.clone());
        let scene = PackedScene::from_ron(SCENE).unwrap();
        let mut tree = NodeTree::new();
        let root = scene
            .instantiate_with(&classes, &*assets, &mut tree)
            .unwrap();
        tree.set_root(root);
        let mut game = Self {
            tree,
            host,
            assets,
            render: MockRenderer::new(),
            audio: MockAudio::new(),
            physics: LinearPhysics::new(),
            input: Input::default(),
        };
        game.frames(1);
        game
    }

    fn frames(&mut self, n: usize) {
        let mut tree = std::mem::take(&mut self.tree);
        let mut servers = Servers {
            rendering: &mut self.render,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: Some(&self.assets),
            scripts: Some(&self.host),
        };
        tree.flush(&mut servers);
        for _ in 0..n {
            tree.process(&mut servers, 0.25);
        }
        self.tree = tree;
    }

    fn line(&mut self, source: &str) -> ConsoleReply {
        let mut servers = Servers {
            rendering: &mut self.render,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: Some(&self.assets),
            scripts: Some(&self.host),
        };
        self.tree.run_console(&mut servers, source)
    }

    fn value(&mut self, source: &str) -> String {
        let reply = self.line(source);
        assert_eq!(reply.error, None, "{source}");
        reply.value.unwrap_or_default()
    }

    fn node(&self, path: &str) -> ember_scene::NodeId {
        let root = self.tree.root().unwrap();
        self.tree.find(root, path).unwrap()
    }
}

#[test]
fn an_expression_shows_its_value_as_luau_writes_it() {
    let mut g = Game::new();
    assert_eq!(g.value("1 + 2"), "3");
    assert_eq!(g.value("0.5"), "0.5");
    assert_eq!(g.value("\"hi\""), "\"hi\"");
    assert_eq!(g.value("vec2(3, 4)"), "vec2(3, 4)");
    assert_eq!(g.value("{ 1, 2, x = 3 }"), "{ 1, 2, x = 3 }");
    assert_eq!(g.value("1, nil, true"), "1, nil, true");
    assert_eq!(g.value("tree.find(\"Player\").position"), "vec2(40, 200)");
    assert_eq!(g.value("tree.find(\"Player\")"), "<Sprite Player>");
    assert_eq!(g.value("root"), "<Node2D .>");
    assert_eq!(g.value("tree.find(\"Player\").lives"), "3");
    // A statement has no value.
    assert_eq!(g.line("local a = 1").value, None);
}

#[test]
fn a_line_changes_the_running_game() {
    let mut g = Game::new();
    g.value("tree.find(\"Player\").position = vec2(1, 2)");
    let player = g.node("Player");
    assert_eq!(
        g.tree.get(player).unwrap().get_property("position"),
        Some(Variant::Vec2(Vec2::new(1.0, 2.0)))
    );
    g.value("tree.find(\"Player\").lives = 9");
    assert_eq!(g.value("tree.find(\"Player\").lives"), "9");
}

#[test]
fn variables_are_kept_for_the_next_line_and_scripts_never_see_them() {
    let mut g = Game::new();
    assert_eq!(g.line("x = 41").error, None);
    assert_eq!(g.value("x + 1"), "42");
    g.frames(1);
    // The player's script reads its own `x`: nil, not the console's.
    assert_eq!(g.value("tree.find(\"Player\").seen"), "nil");
}

#[test]
fn prints_come_back_with_the_reply_and_errors_name_the_line() {
    let mut g = Game::new();
    let reply = g.line("print('a', 1) print('b')");
    assert_eq!(reply.printed, ["a\t1", "b"]);
    assert_eq!(reply.value, None);
    let reply = g.line("nope()");
    assert!(
        reply.error.as_deref().unwrap().starts_with("console:1:"),
        "{reply:?}"
    );
    let reply = g.line("for");
    assert!(reply.error.unwrap().starts_with("console:1:"));
    let reply = g.line("spawn(\"Sprit\")");
    let e = reply.error.unwrap();
    assert!(
        e.starts_with("console:1: `spawn`: no scene or node class `Sprit`"),
        "{e}"
    );
}

#[test]
fn the_helpers_spawn_and_set_the_time() {
    let mut g = Game::new();
    assert_eq!(g.value("spawn(\"Sprite\", vec2(5, 6))"), "<Sprite Sprite>");
    let sprite = g.node("Sprite");
    assert_eq!(
        g.tree.get(sprite).unwrap().get_property("position"),
        Some(Variant::Vec2(Vec2::new(5.0, 6.0)))
    );
    assert_eq!(g.value("spawn(\"scenes/bat.escene\")"), "<Node2D Bat>");
    assert!(g.tree.find(g.tree.root().unwrap(), "Bat").is_some());
    assert_eq!(g.value("speed(0.25)"), "0.25");
    assert_eq!(g.tree.time_scale(), 0.25);
    assert_eq!(g.value("speed()"), "0.25");
    g.value("pause()");
    assert!(g.tree.paused());
    g.value("resume()");
    assert!(!g.tree.paused());
    let reply = g.line("help()");
    assert_eq!(reply.printed.len(), ember_script::console::HELPERS.len());
    assert!(reply.printed[0].starts_with("scene(path?)"));
    // A scene change waits for the loop, as one a script asks for.
    g.value("scene(\"scenes/bat.escene\")");
    assert!(g.tree.scene_change_pending());
}

#[test]
fn a_game_without_scripts_says_the_console_needs_luau() {
    let mut tree = NodeTree::with_root(Node2D::new());
    let (mut r, mut a, mut p, i) = (
        MockRenderer::new(),
        MockAudio::new(),
        LinearPhysics::new(),
        Input::default(),
    );
    let mut servers = Servers {
        rendering: &mut r,
        audio: &mut a,
        physics: &mut p,
        input: &i,
        assets: None,
        scripts: None,
    };
    let reply = tree.run_console(&mut servers, "1");
    assert!(reply.error.unwrap().contains("needs Luau"));
}
