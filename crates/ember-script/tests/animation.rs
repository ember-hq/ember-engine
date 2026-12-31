//! `AnimationPlayer` (ADR-155): tracks, repeats, and its script calls.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    AnimationPlayer, Node2D, NodeId, NodeTree, ScriptHost, ScriptRef, Servers, builtin_classes,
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

const FILE: &str = r#"(format: 1, animations: {
    "open": (length: 1.0, tracks: [
        Value(node: "Door", property: "rotation", keys: [
            (at: 0.0, value: Float(0.0)), (at: 1.0, value: Float(2.0)),
        ]),
        Value(node: "Door", property: "visible", keys: [
            (at: 0.0, value: Bool(true)), (at: 1.0, value: Bool(false)),
        ]),
        Call(node: ".", keys: [(at: 0.0, method: "tick"), (at: 0.5, method: "tick", args: [Int(10)])]),
        Sound(keys: [(at: 0.5, clip: "creak.wav")]),
    ]),
    "beat": (length: 0.5, repeat: Loop, tracks: [
        Call(node: ".", keys: [(at: 0.25, method: "tick")]),
    ]),
    "swing": (length: 0.5, repeat: PingPong, tracks: [
        Value(node: "Door", property: "rotation", keys: [
            (at: 0.0, value: Float(0.0)), (at: 0.5, value: Float(1.0)),
        ]),
        Call(node: ".", keys: [(at: 0.0, method: "tick"), (at: 0.5, method: "tick", args: [Int(100)])]),
    ]),
})"#;

/// A root running `script`, with a `Door` and a player of [`FILE`].
fn door(script: &str, autoplay: &str) -> (Game, NodeId, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let door = tree.insert(Node2D::default().named("Door"));
    tree.attach(door, root).unwrap();
    let player = tree.insert(
        AnimationPlayer::new("door.eanim")
            .named("Anim")
            .autoplaying(autoplay),
    );
    tree.attach(player, root).unwrap();
    tree.set_script(root, ScriptRef::new("a.luau"));
    let files: &[(&str, &[u8])] = &[
        ("a.luau", script.as_bytes()),
        ("door.eanim", FILE.as_bytes()),
        ("creak.wav", b"RIFF"),
    ];
    (Game::project(tree, files), root, door)
}

const COUNTS: &str = "export = { ticks = 0, ends = \"\" }
    function ready(self) self:connect(\"Anim\", \"animation_finished\", \"over\") end
    function tick(self, n) self.ticks += n or 1 end
    function over(self, name) self.ends ..= name end";

fn angle(g: &Game, door: NodeId) -> f64 {
    match g.tree.get(door).unwrap().get_property("rotation") {
        Some(Variant::Float(a)) => a,
        other => panic!("{other:?}"),
    }
}

#[test]
fn one_animation_moves_calls_sounds_and_ends_once() {
    let (mut g, root, door) = door(COUNTS, "open");
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert!((angle(&g, door) - 1.0).abs() < 1e-5);
    assert_eq!(g.field(root, "ticks"), Some(Variant::Int(11)));
    g.frames(6);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert!((angle(&g, door) - 2.0).abs() < 1e-5);
    assert_eq!(
        g.tree.get(door).unwrap().get_property("visible"),
        Some(Variant::Bool(false))
    );
    assert_eq!(g.field(root, "ticks"), Some(Variant::Int(11)));
    assert_eq!(g.field(root, "ends"), Some(Variant::String("open".into())));
}

#[test]
fn a_loop_calls_each_lap_and_a_ping_pong_on_its_way_back() {
    let (mut g, root, _) = door(COUNTS, "beat");
    g.frames(8);
    // Two seconds of half-second laps.
    assert_eq!(g.field(root, "ticks"), Some(Variant::Int(4)));
    let (mut g, root, door) = door(COUNTS, "swing");
    g.frames(3);
    assert!((angle(&g, door) - 0.5).abs() < 1e-5, "on its way back");
    g.frames(1);
    assert!(angle(&g, door).abs() < 1e-5);
    // 0 at the start, the far end once, 0 again.
    assert_eq!(g.field(root, "ticks"), Some(Variant::Int(102)));
}

#[test]
fn a_script_plays_pauses_seeks_and_stops() {
    let (mut g, root, door) = door(
        "export = { n = 0, ticks = 0, seen = 0.5, which = \"\", still = true, bad = false }
         function tick(self) self.ticks += 1 end
         function process(self)
           local a = self:get_node(\"Anim\")
           self.n += 1
           if self.n == 1 then
             self.bad = not pcall(function() a:play(\"nope\") end)
             a:play(\"open\", { speed = 2 })
           elseif self.n == 2 then
             a:pause()
           elseif self.n == 3 then
             a:seek(0.75)
           elseif self.n == 4 then
             self.seen, self.which, self.still = a:time(), a:current(), a:is_playing()
             a:stop()
           end
         end",
        "",
    );
    g.frames(5);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(root, "bad"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "seen"), Some(Variant::Float(0.75)));
    assert_eq!(g.field(root, "which"), Some(Variant::String("open".into())));
    assert_eq!(g.field(root, "still"), Some(Variant::Bool(false)));
    // At twice the speed the first step passed both calls; seeking showed
    // the value and ran none.
    assert!((angle(&g, door) - 1.5).abs() < 1e-5);
    assert_eq!(g.field(root, "ticks"), Some(Variant::Int(2)));
}
