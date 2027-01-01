//! Moving and copying nodes, `tree.after`, and what a button prompt asks.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    Node2D, NodeId, NodeTree, ScriptHost, ScriptRef, Servers, Shape2D, builtin_classes,
};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use std::sync::Arc;

const DT: f32 = 0.25;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    assets: Option<Arc<AssetServer>>,
    render: MockRenderer,
    audio: MockAudio,
    physics: LinearPhysics,
    input: Input,
}

impl Game {
    /// A game over a project in memory: scripts, scenes and sounds
    /// through one `AssetServer`.
    fn project(tree: NodeTree, files: &[(&str, &[u8])]) -> Self {
        let mut source = MemorySource::new();
        for (path, bytes) in files {
            source.insert(path, bytes.to_vec());
        }
        let assets = Arc::new(AssetServer::from_source(source).unwrap());
        let host = LuaHost::with_assets(assets.clone())
            .unwrap()
            .with_classes(Arc::new(builtin_classes()));
        Self::with_host(tree, host, Some(assets))
    }

    fn with_host(tree: NodeTree, host: LuaHost, assets: Option<Arc<AssetServer>>) -> Self {
        Self {
            tree,
            host,
            assets,
            render: MockRenderer::new(),
            audio: MockAudio::new(),
            physics: LinearPhysics::new(),
            input: Input::default(),
        }
    }

    fn servers(&mut self) -> Servers<'_> {
        Servers {
            rendering: &mut self.render,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: Some(&self.host),
        }
    }

    fn frames(&mut self, n: usize) {
        let mut tree = std::mem::take(&mut self.tree);
        tree.flush(&mut self.servers());
        for _ in 0..n {
            tree.process(&mut self.servers(), DT);
        }
        self.tree = tree;
    }

    fn field(&self, id: NodeId, key: &str) -> Option<Variant> {
        let instance = self.tree.script(id)?.instance()?;
        self.host.export(instance, key)
    }

    fn errors(&mut self) -> Vec<String> {
        self.tree.take_script_errors()
    }
}

/// A root with `A` (at 100, 0, running `script`) and `B` (at 0, 50).
fn two(script: &str) -> (Game, NodeId, NodeId, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let a = tree.insert(Shape2D::default().named("A"));
    let b = tree.insert(Shape2D::default().named("B"));
    tree.attach(a, root).unwrap();
    tree.attach(b, root).unwrap();
    for (id, at) in [(a, (100.0, 0.0)), (b, (0.0, 50.0))] {
        let node = tree.get_mut(id).unwrap();
        node.set_property("position", &Variant::Vec2(glam::Vec2::new(at.0, at.1)));
    }
    tree.set_script(a, ScriptRef::new("a.luau"));
    let files: &[(&str, &[u8])] = &[("a.luau", script.as_bytes()), ("b.luau", b"export = {}")];
    let game = Game::project(tree, files);
    (game, root, a, b)
}

fn vec(x: f32, y: f32) -> Option<Variant> {
    Some(Variant::Vec2(glam::Vec2::new(x, y)))
}

#[test]
fn a_node_moves_under_another_and_stays_put() {
    let (mut g, _, a, b) = two(
        "export = { local_ = vec2(0, 0), there = vec2(0, 0), back = vec2(0, 0), done = false }
         function process(self)
           if self.done then return end
           self.done = true
           local b = self:get_node(\"../B\")
           self:reparent(b)
           self.local_ = self.position
           self.there = self:to_global(vec2(1, 2))
           self.back = self:to_local(self.there)
         end",
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.tree.parent(a), Some(b));
    assert_eq!(g.field(a, "local_"), vec(100.0, -50.0));
    assert_eq!(g.field(a, "there"), vec(101.0, 2.0));
    assert_eq!(g.field(a, "back"), vec(1.0, 2.0));
}

#[test]
fn a_node_is_copied_with_its_properties() {
    let (mut g, root, _, _) = two("export = { done = false }
         function process(self)
           if self.done then return end
           self.done = true
           local copy = self:get_node(\"../B\"):duplicate()
           copy.position = vec2(7, 8)
           self:get_node(\"..\"):add_child(copy)
         end");
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    let children = g.tree.children(root).to_vec();
    assert_eq!(children.len(), 3);
    let copy = g.tree.get(children[2]).unwrap();
    assert_eq!(copy.name(), "B");
    assert_eq!(copy.get_property("position"), vec(7.0, 8.0));
}

#[test]
fn something_runs_later_once() {
    // A frame of the test game is a quarter of a second.
    let (mut g, _, a, _) = two("export = { rang = 0 }
         function ready(self)
           tree.after(0.6, function() self.rang += 1 end)
         end");
    g.frames(2);
    assert_eq!(g.field(a, "rang"), Some(Variant::Int(0)));
    g.frames(4);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(a, "rang"), Some(Variant::Int(1)));
}

#[test]
fn a_prompt_asks_what_was_used_and_what_is_bound() {
    let (mut g, _, a, _) = two("export = { device = \"\", key = \"\", none = false }
         function process(self)
           self.device = input.last_device()
           local b = input.bindings(\"jump\")
           if b then self.key = b.keys[1] end
           self.none = input.bindings(\"nothing\") == nil
         end");
    g.tree.set_action_map(Some(
        ember_input::ActionMap::from_ron("(actions: [(name: \"jump\", keys: [Space])])").unwrap(),
    ));
    g.frames(1);
    assert_eq!(
        g.field(a, "device"),
        Some(Variant::String("keyboard".into()))
    );
    assert_eq!(g.field(a, "key"), Some(Variant::String("Space".into())));
    assert_eq!(g.field(a, "none"), Some(Variant::Bool(true)));
    g.input.gamepad_pressed = vec![ember_input::GamepadButton::South];
    g.frames(1);
    assert_eq!(
        g.field(a, "device"),
        Some(Variant::String("gamepad".into()))
    );
    g.input = Input::default();
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(a, "device"),
        Some(Variant::String("gamepad".into()))
    );
}

#[test]
fn a_copy_keeps_its_script_and_a_node_cannot_copy_itself() {
    let (mut g, root, _, b) = two("export = { done = false }
         function process(self)
           if self.done then return end
           self.done = true
           self:get_node(\"..\"):add_child(self:get_node(\"../B\"):duplicate())
           self:duplicate()
         end");
    g.tree.set_script(b, ScriptRef::new("b.luau"));
    g.frames(3);
    let copy = g.tree.children(root)[2];
    assert_eq!(g.tree.script(copy).map(|s| s.path.as_str()), Some("b.luau"));
    let errors = g.errors().join("\n");
    assert!(errors.contains("`duplicate`"), "{errors}");
}

#[test]
fn a_delay_waits_while_the_game_is_paused() {
    let (mut g, _, a, _) = two("export = { rang = 0 }
         function ready(self)
           tree.after(0.4, function() self.rang += 1 end)
         end");
    g.frames(1);
    g.tree.set_paused(true);
    g.frames(5);
    assert_eq!(g.field(a, "rang"), Some(Variant::Int(0)));
    g.tree.set_paused(false);
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(a, "rang"), Some(Variant::Int(1)));
}
