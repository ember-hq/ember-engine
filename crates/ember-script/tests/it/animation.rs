//! `AnimationPlayer` (ADR-155): tracks, repeats, and its script calls.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    AnimationPlayer, Node2D, NodeId, NodeTree, PlayOptions, ScriptHost, ScriptRef, Servers,
    builtin_classes,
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

/// Animations that hold one value each, so a blend can be read off.
const HELD: &str = r#"(format: 1, animations: {
    "one": (length: 1.0, repeat: Loop, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(1.0))]),
        Value(node: "Door", property: "visible", keys: [(at: 0.0, value: Bool(true))]),
    ]),
    "three": (length: 1.0, repeat: Loop, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(3.0))]),
        Value(node: "Door", property: "visible", keys: [(at: 0.0, value: Bool(false))]),
    ]),
    "none": (length: 1.0, repeat: Loop, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(0.0))]),
    ]),
    "lift": (length: 1.0, repeat: Loop, tracks: [
        Value(node: "Door", property: "position", keys: [(at: 0.0, value: Vec2(0.0, 8.0))]),
    ]),
    "shut": (length: 0.25, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(2.0))]),
    ]),
})"#;

struct Held {
    game: Game,
    door: NodeId,
    player: NodeId,
}

impl Held {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let door = tree.insert(Node2D::default().named("Door"));
        tree.attach(door, root).unwrap();
        let player = tree.insert(AnimationPlayer::new("held.eanim").named("Anim"));
        tree.attach(player, root).unwrap();
        let mut game = Game::project(tree, &[("held.eanim", HELD.as_bytes())]);
        game.frames(1);
        Self { game, door, player }
    }

    fn anim(&mut self) -> &mut AnimationPlayer {
        self.game
            .tree
            .get_as_mut::<AnimationPlayer>(self.player)
            .unwrap()
    }

    fn play(&mut self, name: &str, layer: u32, blend: f32, weight: f32) {
        let mut options = PlayOptions::default();
        (options.layer, options.blend, options.weight) = (layer, blend, Some(weight));
        assert!(self.anim().play_with(name, options));
    }

    /// The door's angle after `frames` more.
    fn after(&mut self, frames: usize) -> f64 {
        self.game.frames(frames);
        (angle(&self.game, self.door) * 1000.0).round() / 1000.0
    }

    fn get(&self, key: &str) -> Option<Variant> {
        self.game.tree.get(self.door).unwrap().get_property(key)
    }
}

#[test]
fn a_crossfade_goes_from_one_to_the_other() {
    let mut h = Held::new();
    h.play("one", 0, 1.0, 1.0);
    assert_eq!(h.after(1), 0.25, "from what the door held");
    assert_eq!(h.after(3), 1.0);
    h.play("three", 0, 1.0, 1.0);
    assert_eq!(h.after(1), 1.5);
    assert_eq!(h.get("visible"), Some(Variant::Bool(true)));
    assert_eq!(h.after(1), 2.0);
    assert_eq!(h.get("visible"), Some(Variant::Bool(false)));
    // Cut short: it goes on from where it had got to.
    h.play("none", 0, 1.0, 1.0);
    assert_eq!(h.after(1), 1.5);
    assert_eq!(h.after(3), 0.0);
}

#[test]
fn a_layer_covers_by_its_weight_and_gives_back() {
    let mut h = Held::new();
    h.play("one", 0, 0.0, 1.0);
    h.play("three", 1, 0.0, 0.5);
    assert_eq!(h.after(1), 2.0);
    h.anim().stop_layer(1, 0.0);
    assert_eq!(h.after(1), 1.0);
    // What only the layer keys comes back to what it was, over the blend.
    let start = h.get("position");
    h.play("lift", 1, 0.0, 1.0);
    h.after(1);
    assert_eq!(h.get("position"), Some(Variant::Vec2((0.0, 8.0).into())));
    assert_eq!(h.anim().current_on(1), "lift");
    h.anim().stop_layer(1, 0.5);
    h.after(1);
    assert_eq!(h.get("position"), Some(Variant::Vec2((0.0, 4.0).into())));
    assert_eq!(h.anim().current_on(1), "");
    h.after(1);
    assert_eq!(h.get("position"), start);
    // Another animation on the layer gives back what only the old one had.
    h.play("lift", 1, 0.0, 1.0);
    h.after(1);
    h.play("three", 1, 0.0, 1.0);
    assert_eq!(h.after(1), 3.0);
    assert_eq!(h.get("position"), start);
}

#[test]
fn a_finished_base_leaves_alone_what_no_moving_layer_keys() {
    let mut h = Held::new();
    h.play("shut", 0, 0.0, 1.0);
    assert_eq!(h.after(2), 2.0);
    assert!(!h.anim().is_playing());
    h.game
        .tree
        .get_mut(h.door)
        .unwrap()
        .set_property("rotation", &Variant::Float(0.75));
    h.play("lift", 1, 0.0, 1.0);
    assert_eq!(h.after(2), 0.75);
    h.play("none", 2, 0.0, 0.5);
    assert_eq!(h.after(1), 1.0, "half over the pose the base holds");
}

#[test]
fn a_script_layers_and_blends() {
    let (mut g, root, _) = door(
        "export = { n = 0, one = \"\", two = \"\", on = false, off = true }
         function tick(self) end
         function process(self)
           local a = self:get_node(\"Anim\")
           self.n += 1
           if self.n == 1 then
             a:play(\"beat\")
             a:play(\"swing\", { layer = 1, weight = 0.5, blend = 0.5 })
           elseif self.n == 2 then
             self.one, self.two, self.on = a:current(), a:current(1), a:is_playing(1)
             a:pause(1)
             a:seek(0.25, 1)
             a:stop({ layer = 1, blend = 0.25 })
           elseif self.n == 4 then
             self.off = a:is_playing(1)
             a:stop()
           end
         end",
        "",
    );
    g.frames(5);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(root, "one"), Some(Variant::String("beat".into())));
    assert_eq!(g.field(root, "two"), Some(Variant::String("swing".into())));
    assert_eq!(g.field(root, "on"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "off"), Some(Variant::Bool(false)));
}

const MACHINE: &str = r#"(format: 1, animations: {
    "idle": (length: 1.0, repeat: Loop, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(1.0))]),
    ]),
    "walk": (length: 0.5, repeat: Loop, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(3.0))]),
    ]),
    "jump": (length: 0.5, tracks: [
        Value(node: "Door", property: "rotation", keys: [(at: 0.0, value: Float(5.0))]),
        Call(node: ".", keys: [(at: 0.0, method: "tick")]),
    ]),
}, machines: {
    "hero": (
        start: "idle",
        states: {
            "idle": (animation: "idle"),
            "walk": (animation: "walk"),
            "jump": (animation: "jump"),
        },
        transitions: [
            (from: "*", to: "jump", when: [Trigger("jump")]),
            (from: "idle", to: "walk", blend: 0.5, when: [Above("speed", 10.0)]),
            (from: "walk", to: "idle", when: [Below("speed", 10.0), Is("tired", Bool(true))], at_end: true),
            (from: "jump", to: "idle", at_end: true),
        ],
    ),
})"#;

/// A root running `script`, with a `Door` and a player of [`MACHINE`].
fn hero(script: &str) -> (Game, NodeId, NodeId, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let door = tree.insert(Node2D::default().named("Door"));
    tree.attach(door, root).unwrap();
    let mut player = AnimationPlayer::new("hero.eanim").named("Anim");
    player.machine = "hero".into();
    let player = tree.insert(player);
    tree.attach(player, root).unwrap();
    tree.set_script(root, ScriptRef::new("a.luau"));
    let files: &[(&str, &[u8])] = &[
        ("a.luau", script.as_bytes()),
        ("hero.eanim", MACHINE.as_bytes()),
    ];
    (Game::project(tree, files), root, door, player)
}

#[test]
fn a_machine_goes_where_its_parameters_and_ends_lead() {
    let (mut g, _, door, player) = hero("export = {} function tick(self) end");
    macro_rules! anim {
        () => {
            g.tree.get_as_mut::<AnimationPlayer>(player).unwrap()
        };
    }
    g.frames(1);
    assert_eq!(
        g.tree
            .get_as_mut::<AnimationPlayer>(player)
            .unwrap()
            .state(),
        "idle"
    );
    assert_eq!(angle(&g, door), 1.0);
    anim!().set_param("speed", Variant::Int(20));
    g.frames(1);
    assert_eq!(anim!().state(), "walk");
    assert_eq!(angle(&g, door), 2.0, "half way through the blend");
    g.frames(1);
    assert_eq!(angle(&g, door), 3.0);
    // Slow is not enough: both conditions, and only at a lap's end.
    anim!().set_param("speed", Variant::Float(0.0));
    g.frames(3);
    assert_eq!(anim!().state(), "walk");
    anim!().set_param("tired", Variant::Bool(true));
    g.frames(2);
    assert_eq!(anim!().state(), "idle");
    // A trigger is used by the transition that takes it.
    anim!().trigger("jump");
    g.frames(1);
    assert_eq!(anim!().state(), "jump");
    assert_eq!(angle(&g, door), 5.0);
    g.frames(3);
    assert_eq!(
        anim!().state(),
        "idle",
        "back at its end, and no second jump"
    );
    // Playing by hand ends the machine.
    assert!(anim!().play("walk"));
    g.frames(1);
    assert_eq!(anim!().state(), "");
    assert_eq!(angle(&g, door), 3.0);
    assert_eq!(g.errors(), Vec::<String>::new());
}

#[test]
fn a_script_drives_a_machine() {
    let (mut g, root, _, _) = hero(
        "export = { n = 0, a = \"\", b = \"\", speed = 0, bad = false, ticks = 0 }
         function tick(self) self.ticks += 1 end
         function process(self)
           local anim = self:get_node(\"Anim\")
           self.n += 1
           if self.n == 1 then
             self.bad = not pcall(function() anim:start_machine(\"nope\") end)
             anim:set_param(\"speed\", 20)
             self.speed = anim:param(\"speed\")
           elseif self.n == 3 then
             self.a = anim:state()
             anim:trigger(\"jump\")
           elseif self.n == 4 then
             self.b = anim:state()
             anim:set_param(\"speed\", nil)
             anim:start_machine(\"hero\", { layer = 1 })
           end
         end",
    );
    g.frames(6);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(root, "bad"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "speed"), Some(Variant::Int(20)));
    assert_eq!(g.field(root, "a"), Some(Variant::String("walk".into())));
    assert_eq!(g.field(root, "b"), Some(Variant::String("jump".into())));
    assert!(matches!(g.field(root, "ticks"), Some(Variant::Int(n)) if n >= 1));
}
