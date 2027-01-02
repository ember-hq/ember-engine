//! What scripts reach beyond `self` (ADR-068, S1 session 2): node
//! handles, signals by name both ways, script-to-script calls, the
//! `input` / `tree` / `audio` / `time` tables and `require`.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    Node2D, NodeId, NodeTree, PackedScene, ScriptArg, ScriptHost, ScriptRef, ScriptSignal, Servers,
    Shape2D, Timer, builtin_classes,
};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer, RecordedAudioCall};
use glam::Vec2;
use std::sync::{Arc, Mutex};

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
    fn new(tree: NodeTree, scripts: &[(&str, &str)]) -> Self {
        Self::with_host(
            tree,
            LuaHost::from_sources(scripts.iter().copied()).unwrap(),
            None,
        )
    }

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

fn named(name: &str) -> Shape2D {
    Shape2D::default().named(name)
}

/// A root with the children `names`, each scripted with `scripts[i]`
/// (`None`: plain).
fn tree_of(children: &[(&str, Option<&str>)]) -> (NodeTree, Vec<NodeId>) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let mut ids = Vec::new();
    for (name, script) in children {
        let id = tree.insert(named(name));
        tree.attach(id, root).unwrap();
        if let Some(path) = script {
            tree.set_script(id, ScriptRef::new(*path));
        }
        ids.push(id);
    }
    (tree, ids)
}

#[test]
fn an_engine_signal_reaches_a_script_method() {
    let ticker = r#"
export = { ticks = 0 }
function ready(self) self:connect("Clock", "timeout", "on_timeout") end
function on_timeout(self) self.ticks += 1 end
"#;
    let (mut tree, ids) = tree_of(&[("Ticker", Some("scripts/ticker.luau"))]);
    let clock = tree.insert(Timer::new(0.5).named("Clock").autostarting());
    tree.attach(clock, ids[0]).unwrap();
    // Another timer's timeouts are not the one connected to.
    let other = tree.insert(Timer::new(0.25).named("Other").autostarting());
    tree.attach(other, ids[0]).unwrap();
    let mut g = Game::new(tree, &[("scripts/ticker.luau", ticker)]);
    g.frames(8); // 2 s
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "ticks"), Some(Variant::Int(4)));
}

#[test]
fn a_script_signal_reaches_another_script_with_its_arguments() {
    let emitter = r#"
signals = { "hit" }
function process(self, dt) self:emit("hit", 3, "pow", self) end
"#;
    let listener = r#"
export = { got = "" }
function ready(self) self:connect(self:get_node("../Emitter"), "hit", "on_hit") end
function on_hit(self, n, word, from)
  self.got = string.format("%d %s %s", n, word, tostring(from))
end
"#;
    let (tree, ids) = tree_of(&[
        ("Emitter", Some("scripts/emitter.luau")),
        ("Listener", Some("scripts/listener.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[
            ("scripts/emitter.luau", emitter),
            ("scripts/listener.luau", listener),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    // The emitter is busy (emitting), but a handle still names it.
    assert_eq!(
        g.field(ids[1], "got"),
        Some(Variant::String("3 pow Node(unreachable)".into()))
    );
}

#[test]
fn a_rust_node_hears_a_script_signal() {
    let emitter = r#"
signals = { "scored" }
function ready(self) self:emit("scored", 10) end
"#;
    let (mut tree, ids) = tree_of(&[("Emitter", Some("scripts/emitter.luau"))]);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let log = heard.clone();
    let root = tree.root().unwrap();
    tree.connect::<ScriptSignal>(root, move |_, s| {
        log.lock()
            .unwrap()
            .push((s.from, s.name.clone(), s.args.clone()));
    });
    let mut g = Game::new(tree, &[("scripts/emitter.luau", emitter)]);
    g.frames(1);
    assert_eq!(
        *heard.lock().unwrap(),
        vec![(
            ids[0],
            "scored".to_string(),
            vec![ScriptArg::Value(Variant::Int(10))]
        )]
    );
}

#[test]
fn a_handler_on_a_busy_node_runs_at_the_end_of_the_pass() {
    // Ping emits; Pong answers at once; Ping is still emitting (checked
    // out), so its handler waits for the end of the pass, then runs.
    let ping = r#"
export = { log = "" }
signals = { "ping" }
function ready(self) self:connect("../Pong", "pong", "on_pong") end
function process(self, dt)
  if time.frame() == 0 then
    self:emit("ping")
    self.log ..= "emitted "
  end
end
function on_pong(self) self.log ..= "pong " end
"#;
    let pong = r#"
signals = { "pong" }
function ready(self) self:connect("../Ping", "ping", "on_ping") end
function on_ping(self) self:emit("pong") end
"#;
    let (tree, ids) = tree_of(&[
        ("Ping", Some("scripts/ping.luau")),
        ("Pong", Some("scripts/pong.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[("scripts/ping.luau", ping), ("scripts/pong.luau", pong)],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(ids[0], "log"),
        Some(Variant::String("emitted pong ".into()))
    );
}

#[test]
fn scripts_call_each_other_and_get_results() {
    let caller = r#"
export = { sum = 0, own = 0 }
function process(self, dt)
  self.sum = self:get_node("../Adder"):call("add", 2, 3)
  self.own = self:call("double", 4)
end
function double(self, n) return n * 2 end
"#;
    let adder = r#"
function add(self, a, b) return a + b end
"#;
    let (tree, ids) = tree_of(&[
        ("Caller", Some("scripts/caller.luau")),
        ("Adder", Some("scripts/adder.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[
            ("scripts/caller.luau", caller),
            ("scripts/adder.luau", adder),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "sum"), Some(Variant::Int(5)));
    assert_eq!(g.field(ids[0], "own"), Some(Variant::Int(8)));
}

#[test]
fn handles_read_and_write_other_nodes_but_not_busy_ones() {
    let boss = r#"
export = { reached_back = true }
function process(self, dt)
  local minion = self:get_node("../Minion")
  minion.position = vec2(5, 6)   -- a property
  minion.mood = "happy"          -- the minion script's field
  minion:call("look_back")
end
"#;
    let minion = r#"
export = { mood = "", back = true }
function look_back(self)
  -- the boss called us: it is busy
  self.back = pcall(function() return tree.find("Boss").position end)
end
"#;
    let (tree, ids) = tree_of(&[
        ("Boss", Some("scripts/boss.luau")),
        ("Minion", Some("scripts/minion.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[("scripts/boss.luau", boss), ("scripts/minion.luau", minion)],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let m = g.tree.get_as::<Shape2D>(ids[1]).unwrap();
    assert_eq!(m.transform.position, Vec2::new(5.0, 6.0));
    assert_eq!(
        g.field(ids[1], "mood"),
        Some(Variant::String("happy".into()))
    );
    assert_eq!(g.field(ids[1], "back"), Some(Variant::Bool(false)));
}

#[test]
fn mistakes_name_the_file_and_line() {
    let cases = [
        (
            "function ready(self)\n  self:emit(\"nope\")\nend",
            "scripts/s.luau:2: `nope` is not in the script's `signals",
        ),
        (
            "function ready(self)\n  self:connect(\"../Plain\", \"boom\", \"ready\")\nend",
            "scripts/s.luau:2: that node has no signal `boom`",
        ),
        (
            "function ready(self)\n  self:connect(\"../Plain\", \"timeout\", \"missing\")\nend",
            "scripts/s.luau:2: no function `missing` to connect",
        ),
        (
            "signals = { \"timeout\" }",
            "scripts/s.luau: `signals`: `timeout` is an engine signal's name",
        ),
        (
            "signals = \"hit\"",
            "scripts/s.luau: `signals` must be a list of names",
        ),
        // An argument mlua itself refuses, here and one call down.
        (
            "function ready(self)\n  input.down(nil)\nend",
            "scripts/s.luau:2: bad argument #1",
        ),
        (
            "local function held()\n  return input.down({})\nend\nfunction ready(self)\n  held()\nend",
            "scripts/s.luau:2: bad argument #1",
        ),
        ("function ready(self)\n  self.nothing_here = 1\nend", ""),
    ];
    for (source, expected) in cases {
        let (tree, _) = tree_of(&[("S", Some("scripts/s.luau")), ("Plain", None)]);
        let mut g = Game::new(tree, &[("scripts/s.luau", source)]);
        g.frames(1);
        let errors = g.errors();
        if expected.is_empty() {
            assert_eq!(errors, Vec::<String>::new(), "{source}");
        } else {
            assert_eq!(errors.len(), 1, "{source}: {errors:?}");
            assert!(errors[0].starts_with(expected), "{source}: {}", errors[0]);
        }
    }
}

#[test]
fn a_plain_node_takes_no_fields() {
    let s = r#"
export = { ok = true }
function ready(self)
  self.ok = not pcall(function() self:get_node("../Plain").mood = 1 end)
end
"#;
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau")), ("Plain", None)]);
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    assert_eq!(g.field(ids[0], "ok"), Some(Variant::Bool(true)));
}

#[test]
fn input_and_time_read_the_frame() {
    let s = r#"
-- Luau has one number type: a default written `0.0` is saved as an
-- integer, so the float fields start at a fraction.
export = { jumped = false, held = false, axis = 0.5, dir = vec2(0, 0), now = 0.5, dt = 0.5 }
function process(self, dt)
  self.jumped = input.pressed("jump")
  self.held = input.down("right")
  self.axis = input.axis("left", "right")
  self.dir = input.vector("left", "right", "up", "down")
  self.now = time.now()
  self.dt = time.delta()
end
"#;
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.input.actions.pressed = vec!["jump".into()];
    g.input.actions.down = vec!["jump".into(), "right".into()];
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "jumped"), Some(Variant::Bool(true)));
    assert_eq!(g.field(ids[0], "held"), Some(Variant::Bool(true)));
    assert_eq!(g.field(ids[0], "axis"), Some(Variant::Float(1.0)));
    assert_eq!(g.field(ids[0], "dir"), Some(Variant::Vec2(Vec2::X)));
    assert_eq!(g.field(ids[0], "now"), Some(Variant::Float(0.5)));
    assert_eq!(g.field(ids[0], "dt"), Some(Variant::Float(f64::from(DT))));
}

#[test]
fn the_tree_table_finds_groups_quits_and_changes_scene() {
    let s = r#"
export = { found = "", members = 0 }
function ready(self)
  self.found = tostring(tree.find("Other"))
  self.members = #tree.group("enemies")
  tree.change_scene("scenes/next.escene")
  tree.quit()
end
"#;
    let (mut tree, ids) = tree_of(&[("S", Some("scripts/s.luau")), ("Other", None)]);
    tree.add_to_group(ids[1], "enemies");
    tree.add_to_group(ids[0], "enemies");
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(ids[0], "found"),
        Some(Variant::String("Node(Other)".into()))
    );
    assert_eq!(g.field(ids[0], "members"), Some(Variant::Int(2)));
    assert!(g.tree.scene_change_pending());
    assert!(g.tree.quit_requested());
}

#[test]
fn the_window_and_clipboard_tables_ask_after_the_frame() {
    let s = r#"
export = { full = false, pasted = "" }
function process(self, dt)
  self.full = window.is_fullscreen()
  self.pasted = input.pasted() or "none"
  if not self.full then
    window.set_fullscreen(true)
    clipboard.copy("SAVE-1234")
  end
end
"#;
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(ids[0], "pasted"),
        Some(Variant::String("none".into()))
    );
    assert_eq!(
        g.tree.take_platform_requests(),
        [
            ember_core::PlatformRequest::Fullscreen(true),
            ember_core::PlatformRequest::CopyText("SAVE-1234".into()),
        ]
    );
    // The runner did it, and says so in the next frame's input.
    g.input.fullscreen = true;
    g.input.pasted = Some("CODE".into());
    g.frames(1);
    assert_eq!(g.field(ids[0], "full"), Some(Variant::Bool(true)));
    assert_eq!(
        g.field(ids[0], "pasted"),
        Some(Variant::String("CODE".into()))
    );
    assert_eq!(g.tree.take_platform_requests(), []);
}

#[test]
fn input_reads_the_sticks_triggers_and_pads() {
    let s = r#"
export = { lx = 0.5, ry = 0.5, rt = 0.5, pads = "", bad = "" }
function process(self, dt)
  self.lx = input.stick("left").x
  self.ry = input.stick("right").y
  self.rt = input.trigger("right")
  self.pads = table.concat(input.gamepads(), ",")
  local ok, err = pcall(input.stick, "middle")
  self.bad = tostring(err)
end
"#;
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.input.gamepad_left_stick = glam::Vec2::new(-0.5, 0.0);
    g.input.gamepad_right_stick = glam::Vec2::new(0.0, 0.25);
    g.input.gamepad_right_trigger = 0.75;
    g.input.gamepads = vec!["Xbox Wireless Controller".into(), "DualSense".into()];
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "lx"), Some(Variant::Float(-0.5)));
    assert_eq!(g.field(ids[0], "ry"), Some(Variant::Float(0.25)));
    assert_eq!(g.field(ids[0], "rt"), Some(Variant::Float(0.75)));
    assert_eq!(
        g.field(ids[0], "pads"),
        Some(Variant::String("Xbox Wireless Controller,DualSense".into()))
    );
    let Some(Variant::String(bad)) = g.field(ids[0], "bad") else {
        panic!("no error")
    };
    assert!(bad.contains("is not a side"), "{bad}");
}

#[test]
fn the_files_table_saves_after_the_frame_and_reads_what_came_in() {
    let s = r#"
export = { picker = true, went = "", failed = "", names = "", text = "" }
function ready(self)
  files.export("butterpaws-save.txt", "SAVE-1234")
  self.picker = files.pick(".txt")
end
function process(self, dt)
  local went, failed = files.exported()
  self.went = went or "nil"
  self.failed = failed or "nil"
  local names = {}
  for _, f in files.opened() do
    table.insert(names, f.name)
    self.text = f.text
  end
  self.names = table.concat(names, ",")
end
"#;
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    // Natively there is no picker: the game asks for a drop instead.
    assert_eq!(g.field(ids[0], "picker"), Some(Variant::Bool(false)));
    assert_eq!(
        g.tree.take_platform_requests(),
        [ember_core::PlatformRequest::SaveFile {
            name: "butterpaws-save.txt".into(),
            text: "SAVE-1234".into(),
        }]
    );
    assert_eq!(g.field(ids[0], "went"), Some(Variant::String("nil".into())));
    g.input.exported = Some(Ok("/home/me/Downloads/butterpaws-save.txt".into()));
    g.input.files = vec![
        ember_input::OpenedFile {
            name: "a.txt".into(),
            text: "one".into(),
        },
        ember_input::OpenedFile {
            name: "b.txt".into(),
            text: "two".into(),
        },
    ];
    g.frames(1);
    assert_eq!(
        g.field(ids[0], "went"),
        Some(Variant::String(
            "/home/me/Downloads/butterpaws-save.txt".into()
        ))
    );
    assert_eq!(
        g.field(ids[0], "failed"),
        Some(Variant::String("nil".into()))
    );
    assert_eq!(
        g.field(ids[0], "names"),
        Some(Variant::String("a.txt,b.txt".into()))
    );
    assert_eq!(g.field(ids[0], "text"), Some(Variant::String("two".into())));
    g.input.exported = Some(Err("disk full".into()));
    g.input.files.clear();
    g.frames(1);
    assert_eq!(g.field(ids[0], "went"), Some(Variant::String("nil".into())));
    assert_eq!(
        g.field(ids[0], "failed"),
        Some(Variant::String("disk full".into()))
    );
}

const COIN: &str = r#"(
    format: 1,
    uid: "uid://coin",
    nodes: [
        (name: "Coin", class: "Shape2D", script: "scripts/coin.luau"),
    ],
)"#;

#[test]
fn tree_spawn_builds_a_scene_and_audio_plays() {
    let spawner = r#"
export = { spawned = 0 }
function ready(self)
  for i = 1, 3 do
    local coin = tree.spawn("scenes/coin.escene")
    coin.position = vec2(i * 10, 0)
    self.spawned += 1
  end
  audio.play("sounds/ding.wav", 0.5)
  audio.play("sounds/ding.wav")
end
"#;
    let coin = r#"
export = { readied = false }
function ready(self) self.readied = true end
"#;
    let (tree, ids) = tree_of(&[("Spawner", Some("scripts/spawner.luau"))]);
    let mut g = Game::project(
        tree,
        &[
            ("scripts/spawner.luau", spawner.as_bytes()),
            ("scripts/coin.luau", coin.as_bytes()),
            ("scenes/coin.escene", COIN.as_bytes()),
            ("sounds/ding.wav", b"RIFF fake wav"),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let coins = g.tree.children(ids[0]).to_vec();
    assert_eq!(coins.len(), 3);
    for (i, coin) in coins.iter().enumerate() {
        let shape = g.tree.get_as::<Shape2D>(*coin).unwrap();
        assert_eq!(
            shape.transform.position,
            Vec2::new((i as f32 + 1.0) * 10.0, 0.0)
        );
        assert_eq!(g.field(*coin, "readied"), Some(Variant::Bool(true)));
    }
    let plays: Vec<f32> = g
        .audio
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedAudioCall::Play { volume, .. } => Some(*volume),
            _ => None,
        })
        .collect();
    assert_eq!(plays, vec![0.5, 1.0]);
}

#[test]
fn require_shares_a_module_and_stays_under_scripts() {
    let util = r#"
local M = { loads = 0 }
M.loads += 1
function M.twice(n) return n * 2 end
return M
"#;
    let a = r#"
local util = require("scripts/lib/util")
export = { r = 0, loads = 0, cycle = "" }
function ready(self)
  self.r = util.twice(21)
  self.loads = require("scripts/lib/util.luau").loads
  local ok, e = pcall(require, "scripts/loop_a")
  self.cycle = tostring(e)
end
"#;
    let loop_a = "return require(\"scripts/loop_b\")";
    let loop_b = "return require(\"scripts/loop_a\")";
    let (tree, ids) = tree_of(&[("A", Some("scripts/a.luau")), ("B", Some("scripts/a.luau"))]);
    let mut g = Game::new(
        tree,
        &[
            ("scripts/a.luau", a),
            ("scripts/lib/util.luau", util),
            ("scripts/loop_a.luau", loop_a),
            ("scripts/loop_b.luau", loop_b),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "r"), Some(Variant::Int(42)));
    assert_eq!(g.field(ids[1], "loads"), Some(Variant::Int(1)));
    let Some(Variant::String(cycle)) = g.field(ids[0], "cycle") else {
        panic!("no cycle message");
    };
    assert!(
        cycle.contains("a cycle: scripts/loop_a.luau → scripts/loop_b.luau → scripts/loop_a.luau"),
        "{cycle}"
    );
}

/// As 0.6.3 took it: a module that is one expression needs no `return`.
#[test]
fn require_takes_a_module_that_is_one_expression() {
    let a = r#"
export = { speed = 0, line = 0 }
function ready(self)
  self.speed = require("scripts/data").speed
  self.line = require("scripts/both").line
end
"#;
    let (tree, ids) = tree_of(&[("A", Some("scripts/a.luau"))]);
    let mut g = Game::new(
        tree,
        &[
            ("scripts/a.luau", a),
            ("scripts/data.luau", "{ speed = 5 }\n"),
            (
                "scripts/both.luau",
                "local line = 2\nreturn { line = line }\n",
            ),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "speed"), Some(Variant::Int(5)));
    assert_eq!(g.field(ids[0], "line"), Some(Variant::Int(2)));
}

#[test]
fn a_game_reads_its_plugins_and_requires_their_files() {
    use ember_assets::plugins::ProjectPlugins;
    let files = MemorySource::new()
        .with(
            "plugins.ron",
            r#"(plugins: {"kit": (settings: {"speed": 2}), "off": (enabled: false)})"#,
        )
        .with(
            "plugins/kit/plugin.ron",
            r#"(name: "Kit", version: "1.2", settings: [
                (name: "speed", default: 1.0),
                (name: "label", default: "hi"),
                (name: "lives", default: 3),
                (name: "loud", default: true),
            ])"#,
        )
        .with("plugins/off/plugin.ron", r#"(name: "Off")"#);
    let plugins = Arc::new(ProjectPlugins::open(&files).unwrap());

    let a = r#"
local kit = require("plugins/kit/lib/maths")
export = { r = 0, on = false, off = true, speed = float(0), label = "", lives = 0, loud = false,
           none = false, listed = "", frozen = "", refused = "", editor = "", outside = "",
           cased = "", slashed = "", named = 0 }
function ready(self)
  self.r = kit.twice(21)
  self.on = plugins.enabled("kit")
  self.off = plugins.enabled("off")
  local s = plugins.settings("kit")
  self.speed, self.label, self.lives, self.loud = s.speed, s.label, s.lives, s.loud
  self.none = plugins.settings("off") == nil
  local l = plugins.list()
  self.listed = #l .. ":" .. l[1].id .. ":" .. l[1].name .. ":" .. l[1].version
  local ok, e = pcall(function() s.speed = 9 end)
  self.frozen = tostring(e)
  ok, e = pcall(require, "plugins/off/x")
  self.refused = tostring(e)
  ok, e = pcall(require, "plugins/kit/editor/tools")
  self.editor = tostring(e)
  -- The same folder on most disks, and a path no other system reads.
  ok, e = pcall(require, "plugins/kit/Editor/tools")
  self.cased = tostring(e)
  ok, e = pcall(require, "plugins/kit/.\\editor/tools")
  self.slashed = tostring(e)
  -- A file named editor.luau is a file like another.
  self.named = require("plugins/kit/editor").n
  ok, e = pcall(require, "art/x")
  self.outside = tostring(e)
end
"#;
    // A plugin's file requires its own files and the game's by the same paths.
    let maths = r#"
local base = require("plugins/kit/lib/base")
return { twice = function(n) return n * base.two end }
"#;
    let (tree, ids) = tree_of(&[("A", Some("scripts/a.luau"))]);
    let host = LuaHost::from_sources([
        ("scripts/a.luau", a),
        ("plugins/kit/lib/maths.luau", maths),
        ("plugins/kit/lib/base.luau", "return { two = 2 }"),
        ("plugins/kit/editor/tools.luau", "return {}"),
        ("plugins/kit/editor.luau", "return { n = 7 }"),
        ("plugins/off/x.luau", "return {}"),
    ])
    .unwrap()
    .with_plugins(plugins);
    let mut g = Game::with_host(tree, host, None);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let text = |name: &str| match g.field(ids[0], name) {
        Some(Variant::String(s)) => s,
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(g.field(ids[0], "r"), Some(Variant::Int(42)));
    assert_eq!(g.field(ids[0], "on"), Some(Variant::Bool(true)));
    assert_eq!(g.field(ids[0], "off"), Some(Variant::Bool(false)));
    assert_eq!(g.field(ids[0], "speed"), Some(Variant::Float(2.0)));
    assert_eq!(text("label"), "hi");
    assert_eq!(g.field(ids[0], "lives"), Some(Variant::Int(3)));
    assert_eq!(g.field(ids[0], "loud"), Some(Variant::Bool(true)));
    assert_eq!(g.field(ids[0], "none"), Some(Variant::Bool(true)));
    assert_eq!(text("listed"), "1:kit:Kit:1.2");
    assert!(text("frozen").contains("readonly"), "{}", text("frozen"));
    assert!(
        text("refused").contains("the plugin `off` is not on in this game"),
        "{}",
        text("refused")
    );
    assert!(
        text("editor").contains("editor files"),
        "{}",
        text("editor")
    );
    assert!(text("cased").contains("editor files"), "{}", text("cased"));
    assert!(
        text("slashed").contains("is not a file under"),
        "{}",
        text("slashed")
    );
    assert_eq!(g.field(ids[0], "named"), Some(Variant::Int(7)));
    assert!(
        text("outside").contains("is not a file under `scripts/` or in a plugin"),
        "{}",
        text("outside")
    );
}

#[test]
fn a_game_with_no_plugins_requires_none() {
    let a = r#"
export = { on = true, e = "" }
function ready(self)
  self.on = plugins.enabled("kit")
  local ok, e = pcall(require, "plugins/kit/x")
  self.e = tostring(e)
end
"#;
    let (tree, ids) = tree_of(&[("A", Some("scripts/a.luau"))]);
    let mut g = Game::new(
        tree,
        &[("scripts/a.luau", a), ("plugins/kit/x.luau", "return 1")],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "on"), Some(Variant::Bool(false)));
    let Some(Variant::String(e)) = g.field(ids[0], "e") else {
        panic!("no message");
    };
    assert!(e.contains("the plugin `kit` is not on"), "{e}");
}

#[test]
fn scene_connections_reach_script_methods() {
    let scene = r#"(
    format: 1,
    uid: "uid://wired",
    nodes: [
        (name: "Root", class: "Node2D"),
        (name: "Clock", class: "Timer", parent: ".", properties: { "wait_time": Float(0.5), "autostart": Bool(true) }),
        (name: "Slow", class: "Timer", parent: ".", properties: { "wait_time": Float(100.0), "autostart": Bool(true) }),
        (name: "Bell", class: "Shape2D", parent: ".", script: "scripts/bell.luau"),
    ],
    connections: [
        (signal: "timeout", from: "Clock", to: "Bell", method: "ring"),
    ],
)"#;
    let bell = r#"
export = { rings = 0 }
function ring(self) self.rings += 1 end
"#;
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(scene)
        .unwrap()
        .instantiate(&builtin_classes(), &mut tree)
        .unwrap();
    tree.set_root(root);
    let bell_id = tree.find(root, "Bell").unwrap();
    let mut g = Game::new(tree, &[("scripts/bell.luau", bell)]);
    g.frames(4); // 1 s
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(bell_id, "rings"), Some(Variant::Int(2)));
}

/// A fresh folder for saves under the system temp dir; removed on drop.
struct SaveDir(std::path::PathBuf);

impl SaveDir {
    fn new(name: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ember-script-saves-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn store(&self) -> ember_assets::storage::Storage {
        ember_assets::storage::Storage::in_dir("test-game", &self.0)
    }
}

impl Drop for SaveDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One scripted node `Saver` running `script` on a host saving to `store`.
fn saver(script: &str, store: ember_assets::storage::Storage) -> (Game, NodeId) {
    let (tree, ids) = tree_of(&[("Saver", Some("scripts/saver.luau"))]);
    let host = LuaHost::from_sources([("scripts/saver.luau", script)])
        .unwrap()
        .with_storage(store);
    (Game::with_host(tree, host, None), ids[0])
}

#[test]
fn a_save_outlives_the_game_that_wrote_it() {
    let dir = SaveDir::new("round-trip");
    let writer = r#"
export = { ok = false }
function ready(self)
  self.ok = storage.set("save", {
    coins = 12, name = "Ash", done = true, best = { 1.5, 2 },
    at = vec2(3, 4), tint = { r = 1, g = 0.5, b = 0 },
  })
end
"#;
    let (mut g, id) = saver(writer, dir.store());
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "ok"), Some(Variant::Bool(true)));
    let text = std::fs::read_to_string(dir.0.join("save.ron")).unwrap();
    assert!(text.contains("\"coins\": Int(12)"), "{text}");

    // Another game, another VM, the same folder: everything comes back.
    let reader = r#"
export = { coins = 0, name = "", done = false, best = 0.5, at = 0.5, g = 0.25, has = false }
function ready(self)
  local s = storage.get("save")
  self.coins = s.coins
  self.name = s.name
  self.done = s.done
  self.best = s.best[1] + s.best[2]
  self.at = s.at.x + s.at.y
  self.g = s.tint.g
  self.has = storage.has("save")
end
"#;
    let (mut g, id) = saver(reader, dir.store());
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "coins"), Some(Variant::Int(12)));
    assert_eq!(g.field(id, "name"), Some(Variant::String("Ash".into())));
    assert_eq!(g.field(id, "done"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "best"), Some(Variant::Float(3.5)));
    assert_eq!(g.field(id, "at"), Some(Variant::Float(7.0)));
    assert_eq!(g.field(id, "g"), Some(Variant::Float(0.5)));
    assert_eq!(g.field(id, "has"), Some(Variant::Bool(true)));
}

#[test]
fn the_save_kit_keeps_backups_migrates_and_travels_as_a_code() {
    let dir = SaveDir::new("kit");
    // Version 1 of the game: two nights, so the first is a backup.
    let v1 = r#"
export = { ok = false, code = "" }
function ready(self)
  saves.setup({ version = 1, backups = 2 })
  saves.write("night", { money = 5 })
  self.ok = saves.write("night", { money = 9 })
  self.code = saves.code("night")
end
"#;
    let (mut g, id) = saver(v1, dir.store());
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "ok"), Some(Variant::Bool(true)));
    let Some(Variant::String(code)) = g.field(id, "code") else {
        panic!("no code")
    };
    assert!(code.starts_with("EMBER1."), "{code}");
    let text = std::fs::read_to_string(dir.0.join("night.ron")).unwrap();
    assert!(text.starts_with("// ember save test-game 1 "), "{text}");
    assert!(dir.0.join("night.1.ron").is_file());

    // Version 2: the wings came; the old save is brought up to it.
    let v2 = r#"
export = { money = 0, wings = 0, damaged = true, old = 0, imported = false, why = "", back = 0, refused = "" }
function ready(self)
  saves.setup({ version = 2, migrate = {
    [2] = function(d) d.wings = { "dinosaurs" } end,
  } })
  local d, damaged = saves.read("night")
  self.money, self.wings, self.damaged = d.money, #d.wings, damaged
  self.old = saves.backup("night", 1).money
end
function process(self, dt)
  if self.imported then return end
  local ok, why = saves.import("other", CODE)
  self.imported, self.why = ok, why or ""
  self.back = saves.read("other").money
  local no, err = saves.import("other", "EMBER1.nonsense")
  self.refused = err
end
"#
    .replace("CODE", &format!("{code:?}"));
    let (mut g, id) = saver(&v2, dir.store());
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "money"), Some(Variant::Int(9)));
    assert_eq!(g.field(id, "wings"), Some(Variant::Int(1)));
    assert_eq!(g.field(id, "damaged"), Some(Variant::Bool(false)));
    assert_eq!(g.field(id, "old"), Some(Variant::Int(5)));
    assert_eq!(g.field(id, "imported"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "why"), Some(Variant::String(String::new())));
    assert_eq!(g.field(id, "back"), Some(Variant::Int(9)));
    assert_eq!(
        g.field(id, "refused"),
        Some(Variant::String("the save is damaged".into()))
    );

    // A crash cut the slot: the backup is played, the cut one kept aside.
    let cut = std::fs::read_to_string(dir.0.join("night.ron")).unwrap();
    std::fs::write(dir.0.join("night.ron"), &cut[..cut.len() - 4]).unwrap();
    let reader = r#"
export = { money = 0, damaged = false }
function ready(self)
  local d, damaged = saves.read("night")
  self.money, self.damaged = d.money, damaged
end
"#;
    let (mut g, id) = saver(reader, dir.store());
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "money"), Some(Variant::Int(5)));
    assert_eq!(g.field(id, "damaged"), Some(Variant::Bool(true)));
    assert!(dir.0.join("night.bad.ron").is_file());
}

#[test]
fn a_bad_slot_or_setup_is_a_script_error() {
    let (tree, ids) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let s = r#"
function ready(self)
  saves.write("a.b", 1)
end
"#;
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    let errors = g.errors();
    assert!(
        errors.len() == 1 && errors[0].contains("is not a slot"),
        "{errors:?}"
    );
    let _ = ids;
    let (tree, _) = tree_of(&[("S", Some("scripts/s.luau"))]);
    let s = r#"
function ready(self)
  saves.setup({ migrate = { [2] = "not a function" } })
end
"#;
    let mut g = Game::new(tree, &[("scripts/s.luau", s)]);
    g.frames(1);
    let errors = g.errors();
    assert!(
        errors.len() == 1 && errors[0].contains("`migrate` maps"),
        "{errors:?}"
    );
}

#[test]
fn missing_keys_read_as_the_default_and_nil_or_remove_deletes() {
    let dir = SaveDir::new("defaults");
    let script = r#"
export = { missing = 0, bare = false, had = true, cleared = false, removed = false, again = false, left = 9 }
function ready(self)
  self.missing = storage.get("nothing", 7)
  self.bare = storage.get("nothing") == nil
  self.had = storage.has("nothing")
  storage.set("a", 1)
  storage.set("b", 2)
  self.cleared = storage.set("a", nil)
  self.removed = storage.remove("b")
  self.again = storage.remove("b")
  self.left = (storage.has("a") and 1 or 0) + (storage.has("b") and 1 or 0)
end
"#;
    let (mut g, id) = saver(script, dir.store());
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join("broken.ron"), "not ron at all").unwrap();
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "missing"), Some(Variant::Int(7)));
    assert_eq!(g.field(id, "bare"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "had"), Some(Variant::Bool(false)));
    assert_eq!(g.field(id, "cleared"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "removed"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "again"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "left"), Some(Variant::Int(0)));
    assert!(!dir.0.join("a.ron").exists() && !dir.0.join("b.ron").exists());

    // A file that is not a save reads as missing, not as an error.
    let (mut g, id) = saver(
        "export = { v = '' }\nfunction ready(self) self.v = storage.get('broken', 'fresh') end",
        dir.store(),
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "v"), Some(Variant::String("fresh".into())));
}

#[test]
fn a_bad_key_or_value_is_an_error_but_a_failed_write_is_false() {
    let dir = SaveDir::new("mistakes");
    let (mut g, _) = saver(
        "function ready(self)\n  storage.set('../escape', 1)\nend\n",
        dir.store(),
    );
    g.frames(1);
    let errors = g.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("scripts/saver.luau:2: `storage.set`: \"../escape\" is not a key"),
        "{errors:?}"
    );

    let (mut g, _) = saver(
        "function ready(self)\n  storage.set('fn', { f = print })\nend\n",
        dir.store(),
    );
    g.frames(1);
    let errors = g.errors();
    assert!(
        errors[0]
            .starts_with("scripts/saver.luau:2: `storage.set`: fn: a function cannot be saved"),
        "{errors:?}"
    );

    // The save folder is a file: the write fails quietly.
    std::fs::write(&dir.0, "in the way").unwrap();
    let (mut g, id) = saver(
        "export = { ok = true }\nfunction ready(self) self.ok = storage.set('save', 1) end",
        dir.store(),
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "ok"), Some(Variant::Bool(false)));
    let _ = std::fs::remove_file(&dir.0);
}

#[test]
fn without_a_store_saves_live_in_memory_and_work_at_the_top_level() {
    // No `with_storage`: tests and tools keep saves in the host.
    let script = r#"
export = { boot = 0 }
storage.set("boot", 1)
function ready(self) self.boot = storage.get("boot") end
"#;
    let (tree, ids) = tree_of(&[("Saver", Some("scripts/saver.luau"))]);
    let mut g = Game::new(tree, &[("scripts/saver.luau", script)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "boot"), Some(Variant::Int(1)));
}

impl Game {
    fn physics_frames(&mut self, n: usize) {
        let mut tree = std::mem::take(&mut self.tree);
        tree.flush(&mut self.servers());
        for _ in 0..n {
            tree.physics_process(&mut self.servers(), DT);
        }
        self.tree = tree;
    }
}

#[test]
fn self_calls_the_scripts_own_functions_with_a_colon() {
    let script = r#"
export = { got = "", jumped = 0 }
function jump(self, height)
  self.jumped += 1
  return height * 2
end
function ready(self)
  local h = self:jump(3)
  -- A field shadows a function of the same name.
  self.label = function() return "field" end
  self.got = string.format("%d %s %s", h, self.label(), tostring(self.nothing))
end
"#;
    let (tree, ids) = tree_of(&[("Spark", Some("scripts/spark.luau"))]);
    let mut g = Game::new(tree, &[("scripts/spark.luau", script)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "jumped"), Some(Variant::Int(1)));
    assert_eq!(
        g.field(ids[0], "got"),
        Some(Variant::String("6 field nil".into()))
    );
}

#[test]
fn another_nodes_functions_are_not_reached_with_a_colon() {
    let target = "function hello(self) return 1 end\n";
    let caller = r#"
export = { direct = "", called = 0 }
function ready(self)
  local t = self:get_node("../Target")
  self.direct = tostring(t.hello)
  self.called = t:call("hello")
end
"#;
    let (tree, ids) = tree_of(&[
        ("Target", Some("scripts/target.luau")),
        ("Caller", Some("scripts/caller.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[
            ("scripts/target.luau", target),
            ("scripts/caller.luau", caller),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(ids[1], "direct"),
        Some(Variant::String("nil".into()))
    );
    assert_eq!(g.field(ids[1], "called"), Some(Variant::Int(1)));
}

#[test]
fn float_and_int_give_an_export_its_kind() {
    let script = r#"
export = { phase = float(0), count = int(2), plain = 0 }
function ready(self)
  self.phase = 0.5
  self.plain = 0.5
end
"#;
    let (tree, ids) = tree_of(&[("Bob", Some("scripts/bob.luau"))]);
    let host = LuaHost::from_sources([("scripts/bob.luau", script)]).unwrap();
    let info = host.describe("scripts/bob.luau").unwrap();
    assert_eq!(info.exports["phase"], Variant::Float(0.0));
    assert_eq!(info.exports["count"], Variant::Int(2));
    assert_eq!(info.exports["plain"], Variant::Int(0));
    let mut g = Game::with_host(tree, host, None);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "phase"), Some(Variant::Float(0.5)));
    // Without `float`, 0 made it an integer: 0.5 does not read back.
    assert_eq!(g.field(ids[0], "plain"), None);

    let (tree, _) = tree_of(&[("Bad", Some("scripts/bad.luau"))]);
    let mut g = Game::new(tree, &[("scripts/bad.luau", "export = { n = int(1.5) }\n")]);
    g.frames(1);
    let errors = g.errors();
    assert!(
        errors[0].contains("`int(1.5)`: not a whole number"),
        "{errors:?}"
    );
}

#[test]
fn a_body_knows_when_it_is_against_a_wall_or_a_ceiling() {
    use ember_scene::{CollisionShape2D, KinematicBody2D, StaticBody2D};
    let script = r#"
export = { wall = false, ceiling = true, floor = true }
function physics_process(self, dt)
  self.velocity = vec2(80, 0)
  self:move_and_slide()
  self.wall = self:is_on_wall()
  self.ceiling = self:is_on_ceiling()
  self.floor = self:is_on_floor()
end
"#;
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let body = tree.insert(KinematicBody2D::default().named("Body"));
    tree.attach(body, root).unwrap();
    let shape = tree.insert(CollisionShape2D::rect(Vec2::splat(10.0)));
    tree.attach(shape, body).unwrap();
    tree.set_script(body, ScriptRef::new("scripts/body.luau"));
    let wall = tree.insert(StaticBody2D::new().at(Vec2::new(30.0, 0.0)));
    tree.attach(wall, root).unwrap();
    let wall_shape = tree.insert(CollisionShape2D::rect(Vec2::new(10.0, 100.0)));
    tree.attach(wall_shape, wall).unwrap();
    let mut g = Game::new(tree, &[("scripts/body.luau", script)]);
    g.physics_frames(4);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(body, "wall"), Some(Variant::Bool(true)));
    assert_eq!(g.field(body, "ceiling"), Some(Variant::Bool(false)));
    assert_eq!(g.field(body, "floor"), Some(Variant::Bool(false)));
}

#[test]
fn scripts_pause_the_tree_and_keep_their_menu_running() {
    let menu = r#"
export = { ticks = 0, step = 0.25 }
function ready(self)
  self:set_process_mode("always")
  tree.set_paused(true)
  tree.set_time_scale(0.5)
end
function process(self, dt)
  self.ticks += 1
  self.step = tree.time_scale() * dt
  self.paused = tree.is_paused()
end
"#;
    let game = r#"
export = { ticks = 0 }
function process(self, dt) self.ticks += 1 end
"#;
    let (tree, ids) = tree_of(&[
        ("Menu", Some("scripts/menu.luau")),
        ("Game", Some("scripts/game.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[("scripts/menu.luau", menu), ("scripts/game.luau", game)],
    );
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "ticks"), Some(Variant::Int(3)));
    // The menu comes first and paused the tree in its `ready`, so the
    // game never processed.
    assert_eq!(g.field(ids[1], "ticks"), Some(Variant::Int(0)));
    // dt is scaled: 0.25 × 0.5, then the scale again.
    assert_eq!(g.field(ids[0], "step"), Some(Variant::Float(0.0625)));

    let (tree, _) = tree_of(&[("Bad", Some("scripts/bad.luau"))]);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/bad.luau",
            "function ready(self) self:set_process_mode('sometimes') end\n",
        )],
    );
    g.frames(1);
    assert!(g.errors()[0].contains("\"sometimes\" is not"));
}

#[test]
fn scripts_read_and_write_a_disabled_mode() {
    let boss = r#"
export = { before = "", after = "" }
function ready(self)
  local worker = self:get_node("../Worker")
  self.before = worker:process_mode()
  worker:set_process_mode("disabled")
  self.after = worker:process_mode()
end
"#;
    let worker = r#"
export = { ticks = 0 }
function process(self, dt) self.ticks += 1 end
"#;
    let (tree, ids) = tree_of(&[
        ("Boss", Some("scripts/boss.luau")),
        ("Worker", Some("scripts/worker.luau")),
    ]);
    let mut g = Game::new(
        tree,
        &[("scripts/boss.luau", boss), ("scripts/worker.luau", worker)],
    );
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(ids[0], "before"),
        Some(Variant::String("inherit".into()))
    );
    assert_eq!(
        g.field(ids[0], "after"),
        Some(Variant::String("disabled".into()))
    );
    // Disabled in the boss's `ready`: the worker never processed.
    assert_eq!(g.field(ids[1], "ticks"), Some(Variant::Int(0)));
}

/// What `ready` prints when it runs `body`.
fn printed(body: &str) -> Vec<String> {
    let mut g = Game::new(rooted("scripts/a.luau"), &[]);
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let text = format!("signals = {{ \"told\" }}\nfunction ready(self)\n{body}\nend");
    g.host = LuaHost::from_sources([("scripts/a.luau", text.as_str())])
        .unwrap()
        .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    said.lock().unwrap().clone()
}

#[test]
fn printing_half_a_letter_stops_nothing() {
    let said = printed("print(('é'):sub(1, 1), 1)\nprint('after')");
    assert_eq!(said, ["\u{FFFD}\t1", "after"]);
}

#[test]
fn a_saved_table_comes_back_whole() {
    let said = printed(
        r#"
storage.set("gems", { r = 3, g = 1, b = 2, y = 5 })
local g = storage.get("gems")
print(g.r, g.g, g.b, g.y, g.a)
storage.set("odd", { r = 3, g = 1, b = 2, a = "all" })
print(storage.get("odd").a)
storage.set("holes", { 1, nil, 3 })
local h = storage.get("holes")
print(h[1], h[2], h[3])
saves.write("slot", { items = { r = 1, g = 2, b = 3, big = true } })
print(saves.read("slot").items.big)
-- A colour is still one, its alpha 1 when it is not said.
storage.set("tint", { r = 1, g = 0.5, b = 0 })
print(storage.get("tint").a)
"#,
    );
    assert_eq!(said, ["3\t1\t2\t5\tnil", "all", "1\tnil\t3", "true", "1"]);
}

#[test]
fn a_colour_with_a_name_of_its_own_still_tints() {
    // Where a colour is asked for, what else the table has is not read.
    let mut g = Game::new(
        rooted("scripts/a.luau"),
        &[(
            "scripts/a.luau",
            "local red = { r = 1, g = 0, b = 0, name = 'red' }\n\
             export = { tint = { r = 0, g = 0, b = 1, name = 'blue' } }\n\
             function ready(self) self.tint = red end",
        )],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let id = g.tree.root().unwrap();
    assert_eq!(
        g.field(id, "tint"),
        Some(Variant::Color(ember_core::Color::RED))
    );
}

// --- Hot reload (v0.3 U2) ---

/// Script files the test edits while the game runs.
#[derive(Clone, Default)]
struct Disk(std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, String>>>);

impl Disk {
    fn write(&self, path: &str, text: &str) {
        self.0.borrow_mut().insert(path.into(), text.into());
    }
    fn host(&self) -> LuaHost {
        let files = self.0.clone();
        LuaHost::new(move |p| files.borrow().get(p).cloned()).unwrap()
    }
}

impl Game {
    fn reload(&mut self) -> Vec<ember_scene::ScriptReload> {
        self.tree.reload_scripts(&self.host)
    }
}

#[test]
fn a_reloaded_script_keeps_the_nodes_state_and_runs_the_new_code() {
    let disk = Disk::default();
    disk.write(
        "scripts/count.luau",
        "export = { n = 0, step = 1 }\nfunction process(self, dt) self.n += self.step end\n",
    );
    let (tree, ids) = tree_of(&[("A", Some("scripts/count.luau"))]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(3);
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(3)));
    assert!(g.reload().is_empty(), "nothing changed");

    disk.write(
        "scripts/count.luau",
        "export = { n = 0, step = 1, bonus = 100 }\n\
         function process(self, dt) self.n += self.step * 10 + self.bonus end\n",
    );
    let reloaded = g.reload();
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].path, "scripts/count.luau");
    assert_eq!(reloaded[0].error, None);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    // 3 kept, then 10 + the new export's default.
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(113)));
}

#[test]
fn a_broken_edit_is_reported_and_the_old_code_goes_on() {
    let disk = Disk::default();
    disk.write(
        "scripts/count.luau",
        "export = { n = 0 }\nfunction process(self, dt) self.n += 1 end\n",
    );
    let (tree, ids) = tree_of(&[("A", Some("scripts/count.luau"))]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(1);
    disk.write(
        "scripts/count.luau",
        "export = { n = 0 }\nfunction process(self\n",
    );
    let reloaded = g.reload();
    let error = reloaded[0].error.clone().unwrap();
    assert!(error.starts_with("scripts/count.luau:"), "{error}");
    assert_eq!(g.errors(), [error]);
    g.frames(1);
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(2)));
}

#[test]
fn fixing_a_failed_script_runs_it_again_from_ready() {
    let disk = Disk::default();
    disk.write(
        "scripts/boom.luau",
        "export = { readied = 0, n = 0 }\n\
         function ready(self) self.readied += 1 end\n\
         function process(self, dt) self.n += nope.x end\n",
    );
    let (tree, ids) = tree_of(&[("A", Some("scripts/boom.luau"))]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(2);
    let errors = g.errors();
    assert_eq!(errors.len(), 1, "reported once: {errors:?}");
    assert!(errors[0].starts_with("scripts/boom.luau:3:"), "{errors:?}");
    disk.write(
        "scripts/boom.luau",
        "export = { readied = 0, n = 0 }\n\
         function ready(self) self.readied += 1 end\n\
         function process(self, dt) self.n += 1 end\n",
    );
    g.reload();
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    // A fresh instance: `ready` ran on it, then two frames.
    assert_eq!(g.field(ids[0], "readied"), Some(Variant::Int(1)));
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(2)));
}

#[test]
fn a_script_that_never_loaded_runs_once_it_is_fixed() {
    const PATH: &str = "scripts/a.luau";
    let good = "export = { n = 0 }\nfunction ready(self) self.n = 1 end\n";
    // A mistake in the file, no file at all, a mistake in a module.
    for first in [Some("function ready(self\n"), None] {
        let disk = Disk::default();
        if let Some(text) = first {
            disk.write(PATH, text);
        }
        let (tree, ids) = tree_of(&[("A", Some(PATH))]);
        let mut g = Game::with_host(tree, disk.host(), None);
        g.frames(1);
        assert_eq!(g.errors().len(), 1, "{first:?}");
        assert!(g.reload().is_empty(), "nothing changed");
        disk.write(PATH, good);
        assert_eq!(g.reload().len(), 1);
        g.frames(1);
        assert_eq!(g.errors(), Vec::<String>::new());
        assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(1)), "{first:?}");
        assert!(g.reload().is_empty());
    }
    let disk = Disk::default();
    disk.write("scripts/tune.luau", "return {");
    disk.write(PATH, &format!("require(\"scripts/tune\")\n{good}"));
    let (tree, ids) = tree_of(&[("A", Some(PATH))]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(1);
    assert_eq!(g.errors().len(), 1);
    assert!(g.reload().is_empty(), "nothing changed");
    disk.write("scripts/tune.luau", "return {}");
    assert_eq!(g.reload().len(), 1);
    g.frames(1);
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(1)));
}

#[test]
fn a_node_made_after_the_fix_does_not_leave_the_failed_one_behind() {
    const PATH: &str = "scripts/a.luau";
    let disk = Disk::default();
    disk.write(PATH, "function ready(self\n");
    let (tree, ids) = tree_of(&[("A", Some(PATH)), ("B", None)]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(1);
    disk.write(
        PATH,
        "export = { n = 0 }\nfunction ready(self) self.n = 1 end\n",
    );
    // B loads the fixed file before the next look at the disk.
    g.tree.set_script(ids[1], ScriptRef::new(PATH));
    g.frames(1);
    assert_eq!(g.field(ids[1], "n"), Some(Variant::Int(1)));
    g.reload();
    g.frames(1);
    assert_eq!(g.field(ids[0], "n"), Some(Variant::Int(1)));
}

#[test]
fn a_broken_save_is_reported_once() {
    const PATH: &str = "scripts/a.luau";
    let (good, broken) = ("function ready(self) end\n", "function ready(self\n");
    let disk = Disk::default();
    disk.write(PATH, good);
    let (tree, _) = tree_of(&[("A", Some(PATH))]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(1);
    disk.write(PATH, broken);
    assert_eq!(g.reload().len(), 1);
    assert!(g.reload().is_empty(), "said once");
    // Another mistake is said, and so is the first one made again.
    disk.write(PATH, "function ready(\n");
    assert_eq!(g.reload().len(), 1);
    disk.write(PATH, good);
    g.reload();
    disk.write(PATH, broken);
    assert_eq!(g.reload().len(), 1);
    assert_eq!(g.errors().len(), 3);
}

#[test]
fn a_changed_module_reaches_the_scripts_that_require_it() {
    let disk = Disk::default();
    disk.write("scripts/tune.luau", "return { speed = 2 }\n");
    disk.write(
        "scripts/mover.luau",
        "local tune = require(\"scripts/tune\")\n\
         export = { x = 0 }\n\
         function process(self, dt) self.x += tune.speed end\n",
    );
    let (tree, ids) = tree_of(&[
        ("A", Some("scripts/mover.luau")),
        ("B", Some("scripts/mover.luau")),
    ]);
    let mut g = Game::with_host(tree, disk.host(), None);
    g.frames(1);
    disk.write("scripts/tune.luau", "return { speed = 5 }\n");
    let reloaded = g.reload();
    assert_eq!(reloaded.len(), 1, "the one script file, recompiled");
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    for id in ids {
        assert_eq!(g.field(id, "x"), Some(Variant::Int(7)));
    }
}

// --- v0.4 Q2: the library nodes, groups, rays ---

fn spawn<N: ember_scene::Node>(tree: &mut NodeTree, node: N) -> NodeId {
    let root = tree.root().unwrap();
    let id = tree.insert(node);
    tree.attach(id, root).unwrap();
    id
}

fn rooted(script: &str) -> NodeTree {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    tree.set_script(root, ScriptRef::new(script));
    tree
}

#[test]
fn scripts_start_and_stop_library_nodes() {
    let mut tree = rooted("scripts/a.luau");
    let timer = spawn(&mut tree, Timer::new(9.0).named("Wait"));
    let tween = spawn(
        &mut tree,
        ember_scene::Tween::to("position", Vec2::new(8.0, 0.0), 1.0)
            .named("Slide")
            .paused(),
    );
    let camera = spawn(&mut tree, ember_scene::Camera2D::new().named("View"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { left = float(0), moving = false }
function ready(self)
    self:get_node("Wait"):start(2)
    self:get_node("Slide"):play()
    self:get_node("View"):shake(3, 5)
end
function process(self)
    self.left = self:get_node("Wait"):time_left()
    self.moving = self:get_node("Slide"):is_playing()
    if time.frame() == 2 then self:get_node("Wait"):stop() end
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let t = g.tree.get_as::<Timer>(timer).unwrap();
    assert_eq!(t.wait_time, 2.0);
    assert!(!t.is_stopped() && t.time_left() < 2.0);
    assert!(
        g.tree
            .get_as::<ember_scene::Tween>(tween)
            .unwrap()
            .is_running()
    );
    let root = g.tree.root().unwrap();
    let x = g.tree.global_position(root).x;
    assert!(x > 0.0, "the tween moves the root: {x}");
    let cam = g.tree.get_as::<ember_scene::Camera2D>(camera).unwrap();
    assert!(cam.is_shaking());
    g.frames(2);
    assert!(g.tree.get_as::<Timer>(timer).unwrap().is_stopped());
}

/// v0.5 A6: a script reads and sets a `ParallaxLayer`'s properties, and
/// drifts its clouds through `scroll_offset`.
#[test]
fn scripts_read_and_set_a_parallax_layer() {
    let mut tree = rooted("scripts/a.luau");
    let layer = spawn(
        &mut tree,
        ember_scene::ParallaxLayer::default().named("Clouds"),
    );
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { factor = vec2(0, 0) }
function ready(self)
    local clouds = self:get_node("Clouds")
    self.factor = clouds.scroll_factor
    clouds.scroll_factor = vec2(0.2, 1)
    clouds.repeat_size = vec2(320, 0)
    clouds.fog_amount = 0.4
    clouds.fog_color = { r = 0.5, g = 0.5, b = 0.75, a = 1 }
end
function process(self, dt)
    local clouds = self:get_node("Clouds")
    clouds.scroll_offset = clouds.scroll_offset + vec2(10, 0)
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let l = g.tree.get_as::<ember_scene::ParallaxLayer>(layer).unwrap();
    assert_eq!(l.scroll_factor, Vec2::new(0.2, 1.0));
    assert_eq!(l.repeat_size, Vec2::new(320.0, 0.0));
    assert_eq!(l.fog_amount, 0.4);
    assert_eq!(l.fog_color, ember_core::Color::new(0.5, 0.5, 0.75, 1.0));
    assert_eq!(l.scroll_offset, Vec2::new(20.0, 0.0));
    let root = g.tree.root().unwrap();
    assert_eq!(
        g.field(root, "factor"),
        Some(Variant::Vec2(Vec2::splat(0.5)))
    );
}

/// v0.5 C1: a script cuts a `CarvableSprite` in world positions, hears
/// `carved` and `split`, and gets the new piece as a node.
#[test]
fn scripts_carve_a_sprite_and_hear_it_split() {
    let mut tree = rooted("scripts/a.luau");
    let mut img = ember_core::Image::new(60, 10);
    for y in 0..10 {
        for x in 0..60 {
            img.set_pixel(x, y, ember_core::Color::WHITE);
        }
    }
    let log = spawn(
        &mut tree,
        ember_scene::CarvableSprite::from_image(img)
            .named("Log")
            .at(Vec2::new(100.0, 50.0)),
    );
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { cut = 0, bitten = 0, pieces = 0, piece_area = 0, solid = true, hinge = 0, left = 0 }
function ready(self)
    self:connect("Log", "carved", "on_carved")
    self:connect("Log", "split", "on_split")
end
local done = false
function process(self, dt)
    if done then return end
    done = true
    local log = self:get_node("Log")
    -- World x 100 is the picture's middle; the left edge is world x 70.
    self.bitten = log:bite(vec2(60, 50), vec2(1, 0), 3, 4)
    log:carve_line(vec2(90, 40), vec2(90, 60), 2)
    self.solid = log:pixel_solid(0, 0)
    self.hinge = log:count_solid(0, 4, 60, 1)
    self.left = log:area()
end
function on_carved(self, n)
    self.cut = self.cut + n
end
function on_split(self, pieces)
    self.pieces = #pieces
    self.piece_area = pieces[1]:area()
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let int = |g: &Game, k: &str| match g.field(root, k) {
        Some(Variant::Int(n)) => n,
        Some(Variant::Float(f)) => f as i64,
        other => panic!("{k}: {other:?}"),
    };
    assert!(int(&g, "bitten") > 0);
    assert_eq!(int(&g, "pieces"), 1);
    assert_eq!(g.field(root, "solid"), Some(Variant::Bool(true)));
    // The cut at world x 90 is picture x 20: the piece left of it.
    let piece_area = int(&g, "piece_area");
    let kept = g
        .tree
        .get_as::<ember_scene::CarvableSprite>(log)
        .unwrap()
        .area() as i64;
    assert!(piece_area > 100 && piece_area < 200, "{piece_area}");
    assert_eq!(int(&g, "left"), kept + piece_area, "before the split");
    assert_eq!(int(&g, "cut"), 600 - kept - piece_area);
    assert!(int(&g, "hinge") < 60);
}

/// v0.5 W1 (ADR-125): a script reads the wind, stamps tracks, zooms and
/// frames the camera, and reads the sky's light.
#[test]
fn scripts_drive_the_winter_world() {
    let mut tree = rooted("scripts/a.luau");
    let mut zone = ember_scene::WindZone2D::new().blowing(Vec2::X, 50.0);
    zone.gust_strength = 0.0;
    zone.turbulence = 0.0;
    spawn(&mut tree, zone);
    let decals = spawn(&mut tree, ember_scene::Decals2D::new().named("Tracks"));
    let cam = spawn(&mut tree, ember_scene::Camera2D::new().named("Cam"));
    spawn(
        &mut tree,
        ember_scene::Sky2D::new().at_hour(12.0).named("Sky"),
    );
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { wind = vec2(0, 0), gust = -1, light = 0 }
function process(self, dt)
    self.wind = physics.wind_at(vec2(10, 20))
    self.gust = physics.gust_at(vec2(10, 20))
    self.light = self:get_node("Sky"):ambient().r
    local tracks = self:get_node("Tracks")
    tracks:stamp(nil, vec2(5, 5), 0.5)
    tracks:stamp("", vec2(6, 5))
    tracks:stamp("", vec2(7, 5), 0, 0.5)
    tracks:stamp("", vec2(8, 5), 0, vec2(2, -1))
    assert(not pcall(function() tracks:stamp("", vec2(8, 5), 0, "big") end))
end
function ready(self)
    local cam = self:get_node("Cam")
    cam:zoom_to(4, 0)
    cam:frame({ vec2(0, 0), vec2(10, 10), self:get_node("Tracks") }, 8, 0)
    cam:release(0)
    cam:zoom_to(2, 1, "Linear")
    assert(cam:shown_zoom() == 4)
end
"#,
        )],
    );
    g.frames(3);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(
        g.field(root, "wind"),
        Some(Variant::Vec2(Vec2::new(50.0, 0.0)))
    );
    // Whole numbers come back from Luau as ints.
    assert_eq!(g.field(root, "gust"), Some(Variant::Int(0)));
    assert_eq!(g.field(root, "light"), Some(Variant::Int(1)));
    assert_eq!(
        g.tree
            .get_as::<ember_scene::Decals2D>(decals)
            .unwrap()
            .len(),
        12
    );
    let scales: Vec<Vec2> = g
        .tree
        .get_as::<ember_scene::Decals2D>(decals)
        .unwrap()
        .stamps_in(ember_core::math::Rect::new(-100.0, -100.0, 200.0, 200.0))
        .map(|s| s.scale)
        .take(4)
        .collect();
    assert_eq!(
        scales,
        [Vec2::ONE, Vec2::ONE, Vec2::splat(0.5), Vec2::new(2.0, -1.0)]
    );
    let c = g.tree.get_as::<ember_scene::Camera2D>(cam).unwrap();
    assert!(c.is_zooming() && !c.is_framing());
    assert!(c.zoom < 4.0 && c.zoom > 2.0, "{}", c.zoom);
}

/// v0.5 E1: a script bursts particles without clearing those alive, and
/// fires a one-shot again keeping its last burst.
#[test]
fn scripts_burst_particles_and_keep_them_on_a_restart() {
    let mut tree = rooted("scripts/a.luau");
    let sparks = spawn(&mut tree, {
        let mut p = ember_scene::Particles2D::new().one_shot(4).named("Sparks");
        p.amount = 12;
        p.emitting = false;
        p.lifetime = 10.0;
        p.speed_min = 0.0;
        p.speed_max = 0.0;
        p
    });
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { n = 0 }
function process(self, dt)
    self.n += 1
    local sparks = self:get_node("Sparks")
    if self.n == 1 then
        sparks:burst(3)
        sparks:burst(2, vec2(40, 50))
    elseif self.n == 3 then
        sparks:restart(true)
    end
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let p = g.tree.get_as::<ember_scene::Particles2D>(sparks).unwrap();
    assert_eq!(p.alive(), 5);
    assert_eq!(
        p.dots()
            .iter()
            .filter(|d| d.pos == Vec2::new(40.0, 50.0))
            .count(),
        2
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    // The kept restart fills what is left of the pool.
    let p = g.tree.get_as::<ember_scene::Particles2D>(sparks).unwrap();
    assert_eq!(p.alive(), 12);
}

#[test]
fn a_bad_ease_or_target_is_an_error() {
    let mut tree = rooted("scripts/a.luau");
    spawn(&mut tree, ember_scene::Camera2D::new().named("Cam"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
function ready(self)
    assert(not pcall(function() self:get_node("Cam"):zoom_to(2, 1, "Wobbly") end))
    assert(not pcall(function() self:get_node("Cam"):frame({ 3 }) end))
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
}

#[test]
fn a_method_of_another_class_is_not_there_and_a_scripts_own_comes_first() {
    let mut tree = rooted("scripts/a.luau");
    spawn(&mut tree, Shape2D::default());
    let timer = spawn(&mut tree, Timer::new(1.0).named("Own"));
    tree.set_script(timer, ScriptRef::new("scripts/own.luau"));
    let mut g = Game::new(
        tree,
        &[
            (
                "scripts/a.luau",
                r#"
function ready(self)
    assert(self:get_node("Shape2D").start == nil)
    assert(self:get_node("Shape2D").shake == nil)
    assert(self:get_node("Own"):node_name() == "Own")
end
"#,
            ),
            (
                "scripts/own.luau",
                r#"
export = { ran = false }
function start(self) self.ran = true end
function ready(self) self:start() end
"#,
            ),
        ],
    );
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    assert!(
        g.tree.get_as::<Timer>(timer).unwrap().is_stopped(),
        "the script's own `start` ran, not the timer's"
    );
}

#[test]
fn a_node_knows_its_place_its_family_and_its_groups() {
    let mut tree = rooted("scripts/a.luau");
    let root = tree.root().unwrap();
    tree.get_as_mut::<Node2D>(root).unwrap().transform.position = Vec2::new(10.0, 5.0);
    let a = tree.insert(Node2D::new().named("A").at(Vec2::new(1.0, 2.0)));
    tree.attach(a, root).unwrap();
    tree.add_to_group(a, "loot");
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
function ready(self)
    local a = self:children()[1]
    assert(a:parent() == self and self:parent() == nil)
    assert(a:global_position() == vec2(11, 7))
    assert(self:global_position() == vec2(10, 5))
    assert(a:is_in_group("loot") and a:groups()[1] == "loot")
    assert(a:remove_from_group("loot") and not a:is_in_group("loot"))
    assert(a:add_to_group("gold") and #tree.group("gold") == 1)
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
}

#[test]
fn a_ray_says_what_it_hit_where_and_on_which_side() {
    let mut tree = rooted("scripts/a.luau");
    let wall = spawn(
        &mut tree,
        ember_scene::StaticBody2D::default().at(Vec2::new(50.0, 0.0)),
    );
    let shape = tree.insert(ember_scene::CollisionShape2D::rect(Vec2::new(20.0, 20.0)));
    tree.attach(shape, wall).unwrap();
    let mut g = Game::new(tree, &[]);
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    g.host = LuaHost::from_sources([(
        "scripts/a.luau",
        "function physics_process(self) local h = physics.ray(vec2(0,0), vec2(100,0)); print(h.node:node_name(), h.normal.x, h.distance); assert(physics.ray(vec2(0,0), vec2(0,100)) == nil and physics.ray(vec2(0,0), vec2(100,0), 2) == nil) end",
    )])
    .unwrap()
    .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
    let mut tree = std::mem::take(&mut g.tree);
    tree.flush(&mut g.servers());
    tree.physics_process(&mut g.servers(), 1.0 / 60.0);
    assert_eq!(tree.take_script_errors(), Vec::<String>::new());
    assert_eq!(*said.lock().unwrap(), vec!["StaticBody2D\t-1\t40"]);
}

/// The questions of ADR-165 and the areas' signals, as a script asks and
/// hears them; a wrong option says which.
#[test]
fn a_script_asks_who_is_there_and_hears_areas_meet() {
    let mut tree = rooted("scripts/a.luau");
    let mut add = |node: Box<dyn ember_scene::Node>, name: &str| {
        let root = tree.root().unwrap();
        let id = tree.insert_boxed(node);
        tree.get_mut(id).unwrap().set_name(name.into());
        tree.attach(id, root).unwrap();
        let shape = tree.insert(ember_scene::CollisionShape2D::rect(Vec2::splat(20.0)));
        tree.attach(shape, id).unwrap();
        id
    };
    let at = Vec2::new(50.0, 0.0);
    add(
        Box::new(ember_scene::StaticBody2D::default().at(at)),
        "Wall",
    );
    let coin = add(Box::new(ember_scene::Area2D::new().at(at)), "Coin");
    add(Box::new(ember_scene::Area2D::new().at(at)), "Gate");
    let mut g = Game::new(tree, &[]);
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let script = r#"
function ready(self)
  self:connect("Coin", "area_entered", "on_in")
  self:connect("Coin", "area_exited", "on_out")
end
function on_in(self, other) print("in", other:node_name(), #self:get_node("Coin"):overlapping_areas()) end
function on_out(self, other) print("out", other:node_name(), #self:get_node("Coin"):overlapping_areas()) end
local function names(list)
  local out = {}
  for _, n in list do table.insert(out, n:node_name()) end
  return table.concat(out, " ")
end
local function refuses(f, ...)
  local ok, why = pcall(f, ...)
  assert(not ok)
  print((tostring(why):gsub("^.-`physics", "`physics"):match("^[^\n]*")))
end
function physics_process(self)
  local wall = self:get_node("Wall")
  local at = vec2(50, 0)
  if self.asked then
    self:get_node("Gate").position = vec2(500, 0)
    return
  end
  self.asked = true
  print(names(physics.at_point(at)), names(physics.at_point(at, { areas = true })))
  print(names(physics.in_circle(vec2(50, 15), 6, { mask = 1, areas = true, except = wall })))
  print(#physics.in_rect(vec2(50, 16), vec2(30, 2)), #physics.in_rect(vec2(50, 16), vec2(30, 2), { angle = 90 }))
  local round = physics.cast_circle(vec2(0, 0), vec2(100, 0), 5)
  print(round.node:node_name(), round.distance, round.point.x, round.normal.x)
  print(physics.cast_rect(vec2(0, 0), vec2(100, 0), vec2(8, 8)).distance)
  print(physics.cast_rect(vec2(0, 0), vec2(100, 0), vec2(8, 8), { except = wall }))
  print(#physics.in_circle(at, 0/0), #physics.in_circle(at, math.huge))
  refuses(physics.at_point, at, { maks = 1 })
  refuses(physics.in_circle, at, 1, { mask = -1 })
  refuses(physics.in_circle, at, 1, { mask = "1" })
  refuses(physics.in_rect, at, at, { angle = "up" })
  refuses(physics.cast_circle, at, at, 1, { areas = 1 })
  refuses(physics.cast_rect, at, at, at, { except = "Wall" })
  refuses(physics.at_point, at, { 2 })
end
"#;
    g.host = LuaHost::from_sources([("scripts/a.luau", script)])
        .unwrap()
        .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
    let mut tree = std::mem::take(&mut g.tree);
    tree.flush(&mut g.servers());
    for _ in 0..3 {
        tree.physics_process(&mut g.servers(), 1.0 / 60.0);
    }
    assert_eq!(tree.take_script_errors(), Vec::<String>::new());
    let said = said.lock().unwrap();
    let want = [
        "Wall\tWall Coin Gate",
        "Coin Gate",
        "0\t1",
        "Wall\t35\t40\t-1",
        "36",
        "nil",
        "0\t1",
        "`physics.at_point`: there is no option `maks` (there are `mask`, `areas`, `except`, `angle`)",
        "`physics.in_circle`: `mask` is a whole number, the layers to meet",
        "`physics.in_circle`: `mask` is a whole number, the layers to meet",
        "`physics.in_rect`: `angle` is a number of degrees",
        "`physics.cast_circle`: `areas` is true or false",
        "`physics.cast_rect`: `except` is a node",
        "`physics.at_point`: the options are by name, as `{ mask = 2 }`",
        "in\tGate\t1",
        "out\tGate\t0",
    ];
    assert_eq!(*said, want);
    let area = tree.get_as::<ember_scene::Area2D>(coin).unwrap();
    assert!(area.overlapping_areas().is_empty());
}

/// A `NavMap2D` in a script (ADR-165): it answers in `ready`, a wall moved
/// counts after `refresh`, and strange calls say what is wrong.
#[test]
fn a_script_finds_its_way() {
    let mut tree = rooted("scripts/a.luau");
    let root = tree.root().unwrap();
    let mut map = ember_scene::NavMap2D::new();
    (map.size, map.cell_size, map.agent_radius) = (Vec2::new(200.0, 100.0), 10.0, 5.0);
    let mut wall = ember_scene::StaticBody2D::default().at(Vec2::new(100.0, 40.0));
    ember_scene::NodeName::set_name(&mut wall, "Wall".into());
    for node in [Box::new(map) as Box<dyn ember_scene::Node>, Box::new(wall)] {
        let id = tree.insert_boxed(node);
        tree.attach(id, root).unwrap();
        if tree.get(id).unwrap().name() == "Wall" {
            let shape = ember_scene::CollisionShape2D::rect(Vec2::new(10.0, 80.0));
            let shape = tree.insert(shape);
            tree.attach(shape, id).unwrap();
        }
    }
    let mut g = Game::new(tree, &[]);
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let script = r#"
local function refuses(f, ...)
  local ok, why = pcall(f, ...)
  assert(not ok)
  print((tostring(why):gsub("^.-`set_cost", "`set_cost"):match("^[^\n]*")))
end
function ready(self)
  local nav = self:get_node("NavMap2D")
  local wall = self:get_node("Wall")
  local a, b = vec2(15, 15), vec2(185, 15)
  local way = nav:path(a, b)
  print(#way > 2, way[1] == a, way[#way] == b)
  print(nav:can_walk(vec2(100, 40)), nav:can_walk(a), nav:nearest(a) == a)
  print(nav:path(a, vec2(100, 40)), #nav:path_near(a, vec2(100, 40)) > 1)
  wall.position = vec2(100, 400)
  print(#nav:path(a, b) > 2)
  nav:refresh(vec2(100, 40), vec2(10, 80))
  print(#nav:path(a, b))
  nav:set_cost(vec2(100, 50), vec2(10, 100), 0)
  print(nav:path(a, b))
  nav:refresh()
  print(nav:path(a, b), nav:nearest(vec2(0/0, 1)))
  refuses(nav.set_cost, nav, a, b, -1)
end
"#;
    g.host = LuaHost::from_sources([("scripts/a.luau", script)])
        .unwrap()
        .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
    let mut tree = std::mem::take(&mut g.tree);
    tree.flush(&mut g.servers());
    assert_eq!(tree.take_script_errors(), Vec::<String>::new());
    let said = said.lock().unwrap();
    assert_eq!(
        said[..8],
        [
            "true\ttrue\ttrue",
            "false\ttrue\ttrue",
            "nil\ttrue",
            "true",
            "2",
            "nil",
            "nil\tnil",
            "`set_cost`: a cost is from 0 to 1000, not -1",
        ]
    );
}

/// A `NavAgent2D` in a script (ADR-165): sent, sent after a node, stopped,
/// and heard. Another script's own `blocked` signal still works.
#[test]
fn a_script_sends_an_agent() {
    let mut tree = rooted("scripts/a.luau");
    let root = tree.root().unwrap();
    let mut map = ember_scene::NavMap2D::new();
    (map.size, map.cell_size, map.agent_radius) = (Vec2::new(200.0, 100.0), 10.0, 5.0);
    let map = tree.insert(map);
    tree.attach(map, root).unwrap();
    let guard = tree.insert(Node2D::default().at(Vec2::new(20.0, 50.0)));
    tree.get_mut(guard).unwrap().set_name("Guard".into());
    tree.attach(guard, root).unwrap();
    let agent = tree.insert(ember_scene::NavAgent2D::new());
    tree.attach(agent, guard).unwrap();
    let mut g = Game::new(tree, &[]);
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let script = r#"
signals = { "blocked" }
function ready(self)
  self.agent = self:get_node("Guard/NavAgent2D")
  self:connect(self.agent, "arrived", "on_arrived")
  self:connect(self.agent, "blocked", "on_blocked")
  self:connect(self, "blocked", "on_own")
  self:emit("blocked", 7)
  self.agent:go_to(vec2(120, 50))
  print(self.agent:is_walking(), #self.agent:way(), self.agent:problem() == "")
end
function on_own(self, n) print("own", n) end
function on_arrived(self)
  print("arrived", self.agent:is_walking(), self:get_node("Guard").position.x > 110)
  self.agent:go_to(vec2(900, 50))
end
function on_blocked(self)
  print("blocked", self.agent:is_blocked(), self.agent:problem() ~= "")
  self.agent:stop()
  print(self.agent:is_blocked())
  self.agent:follow("../../Nobody")
end
"#;
    g.host = LuaHost::from_sources([("scripts/a.luau", script)])
        .unwrap()
        .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
    let mut tree = std::mem::take(&mut g.tree);
    for _ in 0..120 {
        tree.physics_process(&mut g.servers(), 1.0 / 60.0);
    }
    let errors = tree.take_script_errors();
    assert!(
        errors.len() == 1 && errors[0].contains("no node at"),
        "{errors:?}"
    );
    assert_eq!(
        *said.lock().unwrap(),
        [
            "true\t0\ttrue",
            "own\t7",
            "arrived\tfalse\ttrue",
            "blocked\ttrue\ttrue",
            "false",
        ]
    );
}

#[test]
fn a_seed_makes_math_random_draw_the_same_numbers() {
    let draws = |seed: u32| {
        let mut g = Game::new(rooted("scripts/a.luau"), &[]);
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        g.host = LuaHost::from_sources([(
            "scripts/a.luau",
            "function ready(self) print(math.random(1, 1000000), math.random()) end",
        )])
        .unwrap()
        .with_random_seed(seed)
        .with_print(move |l| sink.lock().unwrap().push(l.to_string()));
        let mut tree = std::mem::take(&mut g.tree);
        tree.flush(&mut g.servers());
        assert_eq!(tree.take_script_errors(), Vec::<String>::new());
        said.lock().unwrap().clone()
    };
    assert_eq!(draws(7), draws(7));
    assert_ne!(draws(7), draws(8));
}

#[test]
fn every_finger_reaches_a_script() {
    use ember_input::{TouchPhase, TouchPoint};
    let mut g = Game::new(
        rooted("scripts/a.luau"),
        &[(
            "scripts/a.luau",
            r#"
function process(self)
    local t = input.touches()
    assert(#t == 2 and t[1].id == 4 and t[1].phase == "held")
    assert(t[2].phase == "started" and t[2].position == vec2(3, 9))
end
"#,
        )],
    );
    g.input.touch_points = vec![
        TouchPoint::new(4, Vec2::ZERO, TouchPhase::Stationary),
        TouchPoint::new(7, Vec2::new(3.0, 9.0), TouchPhase::Started),
    ];
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
}

/// H1: gestures and the fingers touch controls hold.
#[test]
fn gestures_reach_a_script() {
    use ember_input::{Gesture, GestureKind, GesturePhase, Swipe, TouchPhase, TouchPoint};
    let mut g = Game::new(
        rooted("scripts/a.luau"),
        &[(
            "scripts/a.luau",
            r#"
function process(self)
    local all = input.gestures()
    assert(#all == 2 and all[1].kind == "tap" and all[1].phase == "ended")
    assert(all[1].position == vec2(5, 6) and all[1].direction == nil)
    local s = input.gesture("swipe")
    assert(s.direction == "left" and s.speed == 500 and s.delta == vec2(-80, 0))
    assert(s.start == vec2(100, 0) and s.scale == 1)
    assert(input.gesture("pinch") == nil)
    assert(not pcall(input.gesture, "wave"))
    local t = input.touches()
    assert(t[1].control == true and t[2].control == false)
end
"#,
        )],
    );
    let mut swipe = Gesture::new(
        GestureKind::Swipe,
        GesturePhase::Ended,
        Vec2::new(20.0, 0.0),
    );
    swipe.start = Vec2::new(100.0, 0.0);
    swipe.delta = Vec2::new(-80.0, 0.0);
    swipe.velocity = Vec2::new(-500.0, 0.0);
    swipe.direction = Some(Swipe::Left);
    g.input.gestures = vec![
        Gesture::new(GestureKind::Tap, GesturePhase::Ended, Vec2::new(5.0, 6.0)),
        swipe,
    ];
    g.input.touch_points = vec![
        TouchPoint::new(1, Vec2::ZERO, TouchPhase::Stationary),
        TouchPoint::new(2, Vec2::ZERO, TouchPhase::Stationary),
    ];
    g.input.claimed_touches = vec![1];
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
}

/// H2: a HUD asks how tall the screen is.
#[test]
fn a_script_reads_the_size_of_the_screen() {
    use ember_servers::RenderingServer as _;
    let mut tree = NodeTree::new();
    let t = tree.insert(Timer::new(1.0).named("Hud"));
    tree.set_root(t);
    tree.set_script(t, ScriptRef::new("scripts/a.luau"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            "export = { tall = float(0) }\nfunction process(self) self.tall = tree.view_size().y end",
        )],
    );
    g.render
        .begin_frame(ember_core::math::Rect::new(0.0, 0.0, 270.0, 600.0));
    g.render.end_frame();
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    assert_eq!(g.field(t, "tall"), Some(Variant::Float(600.0)));
}

/// v0.5 H2: a HUD asks where the notch leaves room, and which way up.
#[test]
fn a_script_reads_the_safe_area_and_the_orientation() {
    use ember_core::math::Rect;
    use ember_servers::RenderingServer as _;
    let mut tree = NodeTree::new();
    let t = tree.insert(Timer::new(1.0).named("Hud"));
    tree.set_root(t);
    tree.set_script(t, ScriptRef::new("scripts/a.luau"));
    tree.set_safe_area(Some(Rect::new(0.0, 40.0, 270.0, 530.0)));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            "export = { top = float(0), bottom = float(0), y = float(0), h = float(0), way = \"\" }\n\
             function process(self)\n\
               local a = window.safe_area()\n\
               self.top = a.top self.bottom = a.bottom self.y = a.position.y self.h = a.size.y\n\
               self.way = window.orientation()\n\
             end",
        )],
    );
    g.render.begin_frame(Rect::new(0.0, 0.0, 270.0, 600.0));
    g.render.end_frame();
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    assert_eq!(g.field(t, "top"), Some(Variant::Float(40.0)));
    assert_eq!(g.field(t, "bottom"), Some(Variant::Float(30.0)));
    assert_eq!(g.field(t, "y"), Some(Variant::Float(40.0)));
    assert_eq!(g.field(t, "h"), Some(Variant::Float(530.0)));
    assert_eq!(g.field(t, "way"), Some(Variant::String("portrait".into())));
}

/// `is_valid` is for a node that may be gone: it says so, with no error.
#[test]
fn is_valid_is_false_for_a_node_that_was_freed() {
    let mut tree = NodeTree::new();
    let root = tree.insert(Timer::new(1.0).named("Root"));
    tree.set_root(root);
    tree.set_script(root, ScriptRef::new("scripts/a.luau"));
    spawn(&mut tree, Timer::new(1.0).named("Gone"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            "export = { was = false, is = true }\n\
             function ready(self) self.other = self:get_node('Gone') self.was = self.other:is_valid() self.other:free() end\n\
             function process(self) self.is = self.other:is_valid() end",
        )],
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    assert_eq!(g.field(root, "was"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "is"), Some(Variant::Bool(false)));
}

// --- v0.4 L2: materials ---

#[test]
fn a_script_reads_and_sets_a_materials_parameters() {
    let mut tree = rooted("scripts/a.luau");
    let mut fade = Shape2D::default().named("Fade");
    fade.material = "dissolve".into();
    let fade = spawn(&mut tree, fade);
    spawn(&mut tree, Shape2D::default().named("Bare"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { before = float(0), after = float(0) }
function ready(self)
    local fade = self:get_node("Fade")
    self.before = fade:material_param("progress")
    fade:set_material_param("progress", 1)
    fade:set_material_param("edge_color", { r = 0, g = 1, b = 0, a = 1 })
    self.after = fade:material_param("progress")
    fade:set_material_param("grain", 6)
    fade:set_material_param("grain", nil)
    assert(self.material_param == nil)
    local ok, e = pcall(function() fade:set_material_param("progres", 1) end)
    assert(not ok and string.find(tostring(e), "has no parameter `progres`", 1, true), tostring(e))
    ok, e = pcall(function() fade:set_material_param("progress", "half") end)
    assert(not ok and string.find(tostring(e), "is a number", 1, true), tostring(e))
    ok, e = pcall(function() self:get_node("Bare"):material_param("x") end)
    assert(not ok and string.find(tostring(e), "`Bare` has no material", 1, true), tostring(e))
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(g.field(root, "before"), Some(Variant::Float(0.5)));
    assert_eq!(g.field(root, "after"), Some(Variant::Float(1.0)));
    let s = g.tree.get_as::<Shape2D>(fade).unwrap();
    assert_eq!(
        s.material_params.get("progress"),
        Some(&Variant::Float(1.0))
    );
    assert_eq!(
        s.material_params.get("edge_color"),
        Some(&Variant::Color(ember_core::Color::rgba(0.0, 1.0, 0.0, 1.0)))
    );
    assert_eq!(s.material_params.get("grain"), None, "nil resets");
}

#[test]
fn a_script_tweens_a_materials_parameter() {
    let mut tree = rooted("scripts/a.luau");
    let mut toy = Shape2D::default().named("Toy");
    toy.material = "dissolve".into();
    let toy = spawn(&mut tree, toy);
    let fade = tree.insert(ember_scene::Tween::default().named("Fade").paused());
    tree.attach(fade, toy).unwrap();
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { seen = float(0) }
function ready(self)
    local fade = self:get_node("Toy/Fade")
    fade.property = "material_params/progress"
    fade.from = 0
    fade.to = 1
    fade.duration = 1
    fade:play()
end
function process(self)
    self.seen = self:get_node("Toy"):material_param("progress")
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.tree.take_script_errors(), Vec::<String>::new());
    let s = g.tree.get_as::<Shape2D>(toy).unwrap();
    assert_eq!(
        s.material_params.get("progress"),
        Some(&Variant::Float(0.5))
    );
    let root = g.tree.root().unwrap();
    // The script runs before the tween in a frame: it saw the first step.
    assert_eq!(g.field(root, "seen"), Some(Variant::Float(0.25)));
}

#[test]
fn a_texture_a_script_sets_shows_in_the_frame_it_was_set() {
    const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");
    // The sprite runs first, then the script that changes it: without a
    // catch-up the frame would draw the old picture once.
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let pic = tree.insert(ember_scene::Sprite::new("art/a.png").named("Pic"));
    tree.attach(pic, root).unwrap();
    let brain = tree.insert(named("Brain"));
    tree.attach(brain, root).unwrap();
    tree.set_script(brain, ScriptRef::new("scripts/brain.luau"));
    let script = br#"
function process(self, dt)
    tree.find("Pic").texture = "art/b.png"
end
"#;
    let mut g = Game::project(
        tree,
        &[
            ("art/a.png", PIXEL),
            ("art/b.png", PIXEL),
            ("scripts/brain.luau", script),
        ],
    );
    g.frames(1);
    assert!(g.errors().is_empty());
    let assets = g.assets.clone().unwrap();
    let b = assets.texture("art/b.png", &mut g.render).unwrap().get().id;
    let a = assets.texture("art/a.png", &mut g.render).unwrap().get().id;
    assert_ne!(a, b);
    let sprite = g.tree.get_as::<ember_scene::Sprite>(pic).unwrap();
    assert_eq!(sprite.loaded_texture().map(|(id, _)| id), Some(b));
}

#[test]
fn a_carvable_sprite_a_script_makes_has_its_pixels_at_once() {
    const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");
    // Made and counted in the same call (v0.5 P1): no frame of 0 pixels.
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    tree.set_script(root, ScriptRef::new("scripts/a.luau"));
    let script = br#"
export = { made = -1, counted = -1, cut = -1 }
local done = false
function process(self, dt)
    if done then return end
    done = true
    local log = tree.new("CarvableSprite", { texture = "art/log.png" }, self)
    self.made = log:area()
    self.counted = log:count_solid(0, 0, 2, 1)
    self.cut = log:carve_circle(log:global_position(), 3)
end
"#;
    let mut g = Game::project(tree, &[("art/log.png", PIXEL), ("scripts/a.luau", script)]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let int = |g: &Game, k: &str| match g.field(root, k) {
        Some(Variant::Int(n)) => n,
        Some(Variant::Float(f)) => f as i64,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(int(&g, "made"), 4);
    assert_eq!(int(&g, "counted"), 2);
    assert!(int(&g, "cut") > 0, "cut in the frame it was made");
}

#[test]
fn a_script_reads_the_slices_of_an_aseprite_sprite() {
    // 4 × 2 pixels; `body` is a hit box, `panel` has a nine-patch centre.
    let mut b = ember_aseprite::builder::AseBuilder::rgba(4, 2);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 4, 2, &[9, 9, 9, 255].repeat(8));
    b.tag("idle", 0, 0);
    b.slice("body", 1, 0, 2, 2);
    b.slice_nine("panel", (0, 0, 4, 2), (1, 1, 2, 1));

    let mut tree = rooted("scripts/a.luau");
    let mut hero = ember_scene::AnimatedSprite::default().named("Hero");
    ember_scene::NodeName::set_property(
        &mut hero,
        "frames",
        &Variant::String("art/hero.aseprite".into()),
    );
    spawn(&mut tree, hero);
    let script = br#"
export = { w = float(0), left = float(-1), has_nine = true, nothing = false, x = float(0) }
function ready(self)
    local sprite = self:get_node("Hero")
    local body = sprite:slice("body")
    self.w = body.w
    self.x = body.x
    self.has_nine = body.left ~= nil
    self.nothing = sprite:slice("nope") == nil
    self.left = sprite:slice("panel").left
end
"#;
    let hero_bytes = b.build();
    let mut g = Game::project(
        tree,
        &[
            ("art/hero.aseprite", &hero_bytes),
            ("scripts/a.luau", script),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(g.field(root, "w"), Some(Variant::Float(2.0)));
    assert_eq!(g.field(root, "x"), Some(Variant::Float(1.0)));
    assert_eq!(g.field(root, "has_nine"), Some(Variant::Bool(false)));
    assert_eq!(g.field(root, "nothing"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "left"), Some(Variant::Float(1.0)));
}

/// v0.5 G1 (ADR-121): `procgen` from Luau gives what the engine gives in
/// Rust, the same every time, and chunks meet without seams.
#[test]
fn procgen_is_seeded_and_seamless_from_luau() {
    use ember_core::procgen::{Noise, NoiseParams, WorldSeed};
    let tree = rooted("scripts/a.luau");
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
-- At the top level: procgen needs no node.
local hills = procgen.noise(42, "hills", { scale = 300, amplitude = 60, offset = 250 })
local at = hills:sample(123)
export = { at = float(0), code = "", back = int(0), chunks_ok = false, count = int(0),
           rolls = "", hash_ok = false, flat = float(0), noise_builtin = false }
function ready(self)
    self.at = at
    self.code = procgen.code(12345)
    self.back = procgen.seed(self.code)
    local trees = procgen.scatter(42, "trees", {
        ground = hills,
        kinds = {
            { name = "pine", radius = 40, relief = vec2(0, 1e6), age = vec2(0, 150) },
            { name = "birch", radius = 28, age = vec2(0, 70), age_bias = 2 },
        },
    })
    local whole = trees:points(-1024, 1024)
    local parts = {}
    for c = -4, 3 do
        for _, p in trees:points(c * 256, c * 256 + 256) do
            table.insert(parts, p)
        end
    end
    local ok = #whole == #parts and #whole > 10
    for i, p in whole do
        local q = parts[i]
        if not q or q.x ~= p.x or q.id ~= p.id or q.name ~= p.name or q.y ~= hills:sample(p.x) then
            ok = false
        end
    end
    self.chunks_ok = ok
    self.count = #whole
    local r = procgen.random(1, "rolls", 3, 4)
    local s = procgen.random(1, "rolls", 3, 4)
    self.rolls = tostring(r:int(1, 6) == s:int(1, 6) and r:next() == s:next())
    local h = procgen.hash(1, "h", 5, 6)
    self.hash_ok = h == procgen.hash(1, "h", 5, 6) and h >= 0 and h < 1
    self.flat = procgen.flattest(hills, 0, 2000, 96, 8) or -1
    self.noise_builtin = math.noise ~= nil
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let hills = Noise::new(
        WorldSeed(42).stream("hills"),
        NoiseParams {
            scale: 300.0,
            amplitude: 60.0,
            offset: 250.0,
            ..NoiseParams::default()
        },
    );
    assert_eq!(
        g.field(root, "at"),
        Some(Variant::Float(hills.sample1(123.0)))
    );
    assert_eq!(
        g.field(root, "code"),
        Some(Variant::String(WorldSeed(12345).code()))
    );
    assert_eq!(g.field(root, "back"), Some(Variant::Int(12345)));
    assert_eq!(g.field(root, "chunks_ok"), Some(Variant::Bool(true)));
    assert_eq!(g.field(root, "rolls"), Some(Variant::String("true".into())));
    assert_eq!(g.field(root, "hash_ok"), Some(Variant::Bool(true)));
    let flat = ember_core::procgen::flattest(&|x| hills.sample1(x), 0.0, 2000.0, 96.0, 8.0);
    assert_eq!(g.field(root, "flat"), Some(Variant::Float(flat.unwrap())));
    // Luau's own Perlin noise is there too (unseeded): see ADR-121.
    assert_eq!(g.field(root, "noise_builtin"), Some(Variant::Bool(true)));
}

/// v0.5 G1: the nodes' methods: a seed's code, a layer's samples with
/// the scene's seed, a scatter's points.
#[test]
fn scripts_ask_procgen_nodes() {
    use ember_core::procgen::WorldSeed;
    let mut tree = rooted("scripts/a.luau");
    spawn(&mut tree, ember_scene::WorldSeedNode::new(5).named("World"));
    let hills = spawn(
        &mut tree,
        ember_scene::NoiseLayer::new("hills", 300.0)
            .named("Hills")
            .ranged(250.0, 60.0),
    );
    let trees = spawn(
        &mut tree,
        ember_scene::Scatter2D::new("trees")
            .named("Trees")
            .on_ground("../Hills"),
    );
    let kind = tree.insert(ember_scene::ScatterKind::new("Birch", 30.0));
    tree.attach(kind, trees).unwrap();
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { code = "", at = float(0), fast = float(0), first = float(0), name = "", seed = int(0) }
function ready(self)
    local world = self:get_node("World")
    self.code = world:code()
    local hills = self:get_node("Hills")
    self.at = hills:sample(77)
    self.fast = hills:noise():sample(77)
    local pts = self:get_node("Trees"):points(0, 640)
    self.first = pts[1].x
    self.name = pts[1].name
    self.seed = world:set_text("snowy pines")
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(
        g.field(root, "code"),
        Some(Variant::String(WorldSeed(5).code()))
    );
    let layer = g.tree.get_as::<ember_scene::NoiseLayer>(hills).unwrap();
    let want = layer.layer(WorldSeed(5)).sample1(77.0);
    assert_eq!(g.field(root, "at"), Some(Variant::Float(want)));
    assert_eq!(g.field(root, "fast"), Some(Variant::Float(want)));
    // The script set the seed from text last: put back the one it used.
    let world = g.tree.find(root, "World").unwrap();
    g.tree
        .get_as_mut::<ember_scene::WorldSeedNode>(world)
        .unwrap()
        .seed = 5;
    let setup = ember_scene::scatter_setup(&g.tree, trees).unwrap();
    let first = setup.points((0.0, 0.0), (640.0, 0.0))[0].x;
    assert_eq!(g.field(root, "first"), Some(Variant::Float(first)));
    assert_eq!(g.field(root, "name"), Some(Variant::String("Birch".into())));
    let seed = i64::from(WorldSeed::from_text("snowy pines").value());
    assert_eq!(g.field(root, "seed"), Some(Variant::Int(seed)));
}

/// v0.5 G1: the procedural generation guide's chunk filler runs as
/// written, and gives air above the ground and stone deep down.
#[test]
fn the_procgen_guides_chunk_filler_runs() {
    let guide = include_str!("../../../../docs/guides/procedural-generation.md");
    let start = guide.find("local seed = 2026").unwrap();
    let end = start + guide[start..].find("```").unwrap();
    let source = format!(
        "{}\nexport = {{ top = \"\", deep = \"\" }}\nfunction ready(self)\n    self.top = cell(0, -20) or \"air\"\n    self.deep = cell(0, 40) or \"air\"\nend\n",
        &guide[start..end]
    );
    let tree = rooted("scripts/a.luau");
    let mut g = Game::new(tree, &[("scripts/a.luau", source.as_str())]);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(g.field(root, "top"), Some(Variant::String("air".into())));
    assert_eq!(g.field(root, "deep"), Some(Variant::String("stone".into())));
}

/// v0.5 T1: a script edits a `TileMap`'s cells (with names and
/// symbols), reads them back and converts between cells and the world.
#[test]
fn scripts_edit_tile_map_cells() {
    let mut tree = rooted("scripts/a.luau");
    let set = ember_scene::TileSet::from_ron(
        "(tile_size: (16.0, 16.0), tiles: [(symbol: '#', name: \"stone\"), (symbol: 's', name: \"snow\")])",
    )
    .unwrap();
    let map = spawn(
        &mut tree,
        ember_scene::TileMap::new(6, 4, Vec2::splat(16.0))
            .with_tile_set(std::sync::Arc::new(set))
            .at(Vec2::new(100.0, 0.0))
            .named("Map"),
    );
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r##"
export = { got = "", cell = vec2(0, 0), corner = vec2(0, 0), n = 0, out = false }
function ready(self)
    local map = self:get_node("Map")
    map:fill_rect(0, 3, 6, 1, "stone")
    map:set_cell(2, 2, "s")
    map:erase_cell(1, 3)
    self.got = map:get_cell(2, 2) .. (map:get_cell(1, 3) or "-")
    local x, y = map:world_to_cell(vec2(140, 50))
    self.cell = vec2(x, y)
    self.corner = map:cell_to_world(2, 3)
    self.n = #map:cells_in_rect(0, 0, 6, 4)
    self.out = map:set_cell(-1, 0, "#")
end
"##,
        )],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert_eq!(g.field(root, "got"), Some(Variant::String("s-".into())));
    assert_eq!(
        g.field(root, "cell"),
        Some(Variant::Vec2(Vec2::new(2.0, 3.0)))
    );
    assert_eq!(
        g.field(root, "corner"),
        Some(Variant::Vec2(Vec2::new(132.0, 48.0)))
    );
    assert_eq!(g.field(root, "n"), Some(Variant::Int(6)));
    assert_eq!(g.field(root, "out"), Some(Variant::Bool(false)));
    let m = g.tree.get_as::<ember_scene::TileMap>(map).unwrap();
    assert_eq!(m.rows()[3], "# ####");
}

/// v0.5 T1: a script fills an endless map's chunks from `chunk_needed`
/// with `math.noise` hills, then digs; only the dig is an edit.
#[test]
fn a_script_fills_chunks_from_chunk_needed() {
    let mut tree = rooted("scripts/a.luau");
    let set = ember_scene::TileSet::from_ron("(tile_size: (16.0, 16.0), tiles: [(symbol: '#')])")
        .unwrap();
    let mut chunked = ember_scene::ChunkedTileMap::new(Vec2::splat(16.0), 8)
        .with_tile_set(std::sync::Arc::new(set))
        .named("World");
    chunked.load_radius = 1;
    chunked.chunks_per_frame = 8;
    chunked.chunk_rows = 2;
    let map = spawn(&mut tree, chunked);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r##"
export = { asked = 0, noise = 0, saved = 0 }
function ready(self)
    self:connect("World", "chunk_needed", "fill")
    self.noise = math.noise(0.5, 0.25, seed or 0)
end
function fill(self, cx, cy, x, y, w, h, seed)
    self.asked += 1
    local map = self:get_node("World")
    for col = x, x + w - 1 do
        local top = 6 + math.floor(math.noise(col / 8, seed) * 3)
        map:fill_rect(col, top, 1, 16 - top, "#")
    end
end
function process(self, dt)
    local map = self:get_node("World")
    if map:is_chunk_loaded(0, 1) and #map:edited_chunks() == 0 and self.asked > 0 then
        map:erase_cell(3, 12)
        -- A save: the edits as a table, and back.
        local edits = map.edits
        self.saved = #edits["0,1"]
        map.edits = edits
    end
end
"##,
        )],
    );
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    // The view (no frame drawn: a point at 0, 0) and one chunk around it,
    // in chunk rows 0 and 1: six; then six again, as setting `edits` makes
    // the chunks again.
    assert_eq!(g.field(root, "asked"), Some(Variant::Int(12)));
    let m = g.tree.get_as::<ember_scene::ChunkedTileMap>(map).unwrap();
    assert_eq!(m.get_cell(3, 12), None);
    assert_eq!(m.get_cell(4, 15), Some('#'));
    assert_eq!(m.edited_chunks(), vec![(0, 1)]);
    assert_eq!(g.field(root, "saved"), Some(Variant::Int(1)));
}

/// v0.5 W2: a script makes a surface layer's starting depths
/// (`surface_needed`), digs, adds and presses it by world x, reads its
/// surface, hears `surface_changed`, and saves its edits.
#[test]
fn a_script_makes_digs_and_saves_a_snow_layer() {
    let mut tree = rooted("scripts/a.luau");
    let set = ember_scene::TileSet::from_ron("(tile_size: (16.0, 16.0), tiles: [(symbol: '#')])")
        .unwrap();
    let mut chunked = ember_scene::ChunkedTileMap::new(Vec2::splat(16.0), 8)
        .with_tile_set(std::sync::Arc::new(set))
        .named("Ground")
        .with_generator(
            |req: &ember_scene::ChunkRequest, out: &mut ember_scene::ChunkBuffer<'_>| {
                let r = req.rect;
                out.fill_rect(r.x, 10, r.w, 1000, Some('#'));
            },
        );
    chunked.chunk_rows = 2;
    chunked.load_radius = 1;
    chunked.chunks_per_frame = 8;
    spawn(&mut tree, chunked);
    let mut snow = ember_scene::SurfaceLayer2D::new().named("Snow");
    snow.source = ember_scene::SurfaceSource::Script;
    snow.repose = 0.0;
    let layer = spawn(&mut tree, snow);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r##"
export = { asked = 0, changed = 0, dug = 0, top = 0, saved = 0, packed = 0 }
function ready(self)
    self:connect("Snow", "surface_needed", "base")
    self:connect("Snow", "surface_changed", "heard")
end
function base(self, chunk, first, count, seed)
    self.asked += 1
    local snow = self:get_node("Snow")
    for col = first, first + count - 1 do
        snow:set_depth(snow:column_x(col), 6)
    end
end
function heard(self, chunk, from_x, to_x)
    self.changed += 1
end
local frames = 0
function process(self, dt)
    frames += 1
    local snow = self:get_node("Snow")
    if frames == 3 then
        self.dug = snow:dig(10, 2, 4)
        snow:add(40, 3)
        snow:press(70, 4, 2)
        self.top = snow:surface_y(10)
        self.packed = snow:packed_at(70)
        local edits = snow.edits
        self.saved = #edits["0"]
        snow.edits = edits
    end
end
"##,
        )],
    );
    g.frames(5);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    assert!(matches!(g.field(root, "asked"), Some(Variant::Int(n)) if n >= 2));
    assert_eq!(g.field(root, "dug"), Some(Variant::Int(8)));
    assert_eq!(g.field(root, "top"), Some(Variant::Int(156)));
    assert_eq!(g.field(root, "packed"), Some(Variant::Int(2)));
    assert_eq!(g.field(root, "saved"), Some(Variant::Int(3)));
    assert!(matches!(g.field(root, "changed"), Some(Variant::Int(n)) if n >= 1));
    let l = g.tree.get_as::<ember_scene::SurfaceLayer2D>(layer).unwrap();
    assert_eq!(l.depth_at(10.0), 4.0);
    assert_eq!(l.depth_at(40.0), 9.0);
    assert_eq!(l.depth_at(100.0), 6.0);
    assert_eq!(l.edited_chunks(), vec![0]);
}

/// Wave 3: a script gives a rigid body convex pieces from Luau
/// (`set_pieces`, body-local pixels), and takes them away again.
#[test]
fn a_script_sets_a_rigid_bodys_pieces() {
    let mut tree = rooted("scripts/a.luau");
    let body = spawn(&mut tree, ember_scene::RigidBody2D::new().named("Body"));
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
function ready(self)
    local body = self:get_node("Body")
    body:set_pieces({
        { vec2(-10, -10), vec2(10, -10), vec2(10, 10), vec2(-10, 10) },
        { vec2(10, -5), vec2(20, 0), vec2(10, 5) },
    })
end
export = { n = int(0) }
function process(self, dt)
    self.n += 1
    if self.n == 2 then
        self:get_node("Body"):set_pieces({})
    end
end
"#,
        )],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    let pieces = g
        .tree
        .get_as::<ember_scene::RigidBody2D>(body)
        .unwrap()
        .pieces()
        .to_vec();
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0][2], Vec2::new(10.0, 10.0));
    assert_eq!(
        pieces[1],
        [
            Vec2::new(10.0, -5.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(10.0, 5.0)
        ]
    );
    g.frames(1);
    let body = g.tree.get_as::<ember_scene::RigidBody2D>(body).unwrap();
    assert!(body.pieces().is_empty(), "an empty list takes them away");
}

/// Wave 3: the procedural generation guide's chunked map example runs as
/// written: chunks come from the noise, column by column, and each tree
/// of the scatter is planted once, by the chunk whose cells it is on.
#[test]
fn the_procgen_guides_chunked_map_runs() {
    let guide = include_str!("../../../../docs/guides/procedural-generation.md");
    let start = guide
        .find("-- An endless snowy ground, made chunk by chunk")
        .unwrap();
    let end = start + guide[start..].find("```").unwrap();
    let source = format!(
        "{}{}",
        &guide[start..end],
        r#"
export = { planted = int(0), expected = int(0), top = int(0) }
function process(self)
    local n = 0
    for _ in planted do n += 1 end
    self.planted = n
    self.top = math.floor(hills:sample(3 * CELL + CELL / 2) / CELL)
    -- Every tree over the loaded columns (they all stand in rows 0..15).
    local x0, x1 = math.huge, -math.huge
    for _, c in self:get_node("Ground"):loaded_chunks() do
        x0 = math.min(x0, c.x * 8 * CELL)
        x1 = math.max(x1, (c.x + 1) * 8 * CELL)
    end
    self.expected = #trees:points(x0, x1)
end
"#
    );
    let mut tree = rooted("scripts/a.luau");
    let set = ember_scene::TileSet::from_ron(
        "(tile_size: (16.0, 16.0), tiles: [(symbol: 's', name: \"snow\"), (symbol: '#', name: \"stone\")])",
    )
    .unwrap();
    let mut chunked = ember_scene::ChunkedTileMap::new(Vec2::splat(16.0), 8)
        .with_tile_set(std::sync::Arc::new(set))
        .named("Ground");
    chunked.load_radius = 1;
    chunked.chunks_per_frame = 64;
    let map = spawn(&mut tree, chunked);
    // A camera far enough down to hold the hills (y 80..160 px).
    let cam = spawn(&mut tree, ember_scene::Camera2D::new());
    place_camera(&mut tree, cam, Vec2::new(64.0, 128.0));
    let mut g = Game::new(tree, &[("scripts/a.luau", source.as_str())]);
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let Some(Variant::Int(top)) = g.field(root, "top") else {
        panic!("no top");
    };
    let m = g.tree.get_as::<ember_scene::ChunkedTileMap>(map).unwrap();
    assert!(m.is_chunk_loaded((0, 0)) && m.is_chunk_loaded((0, 1)));
    assert_eq!(m.get_cell(3, top - 1), None, "air above");
    assert_eq!(m.get_cell(3, top), Some('s'), "snow on top");
    assert_eq!(m.get_cell(3, top + 5), Some('#'), "stone under");
    // Each tree over the loaded columns planted once.
    let Some(Variant::Int(planted)) = g.field(root, "planted") else {
        panic!("no count");
    };
    assert!(planted >= 2, "{planted}");
    assert_eq!(g.field(root, "expected"), Some(Variant::Int(planted)));
}

fn place_camera(tree: &mut NodeTree, id: NodeId, at: Vec2) {
    tree.get_as_mut::<ember_scene::Camera2D>(id)
        .unwrap()
        .transform
        .position = at;
}

const FLAKE: &str = r#"(
    format: 1,
    uid: "uid://flake",
    nodes: [
        (name: "Flake", class: "Shape2D", properties: { "size": Vec2(2.0, 2.0) }),
    ],
)"#;

#[test]
fn a_node_spawned_in_process_keeps_the_position_set_that_frame() {
    let spawner = r#"
export = { read = "", later = "" }
function process(self, dt)
  if self.flake == nil then
    self.flake = tree.spawn("scenes/flake.escene")
    self.flake.position = vec2(12, 34)
    self.read = tostring(self.flake.position)
  else
    self.later = tostring(self.flake.position)
  end
end
"#;
    let (tree, ids) = tree_of(&[("Spawner", Some("scripts/spawner.luau")), ("Holder", None)]);
    let mut g = Game::project(
        tree,
        &[
            ("scripts/spawner.luau", spawner.as_bytes()),
            ("scenes/flake.escene", FLAKE.as_bytes()),
        ],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let flake = g.tree.children(ids[0])[0];
    assert_eq!(
        g.tree.get_as::<Shape2D>(flake).unwrap().transform.position,
        Vec2::new(12.0, 34.0)
    );
    assert_eq!(g.field(ids[0], "read"), g.field(ids[0], "later"));
}

/// v0.5 E1: raw keys, pad and mouse buttons, the typed text, rumble,
/// real time through a hit-stop, the platform, a file check, string
/// hashes and `bit32`.
#[test]
fn scripts_read_raw_controls_real_time_and_the_platform() {
    use ember_input::{GamepadButton, Key};
    let script = r#"
export = { f = false, space = false, one = false, south = false, left = false,
  typed = "", real = float(0), scaled = float(-1), platform = "", touch = true, has = false,
  missing = true, same = false, differ = false, bits = 0, bad = "" }
function process(self, dt)
  self.f = input.key_down("f")
  self.space = input.key_pressed("Space")
  self.one = input.key_down("1")
  self.south = input.button_pressed("South")
  self.left = input.mouse_down()
  self.typed = input.typed()
  tree.set_time_scale(0)
  self.real = time.real_delta()
  self.scaled = dt
  self.platform = app.platform()
  self.touch = app.is_touch()
  self.has = assets.exists("scripts/probe.luau")
  self.missing = assets.exists("art/none.png")
  self.same = procgen.hash(1, "s", "tree:3") == procgen.hash(1, "s", "tree:3")
  self.differ = procgen.hash(1, "s", "tree:3") ~= procgen.hash(1, "s", "tree:4")
  self.bits = bit32.band(0xFF, 0x0F) + bit32.lshift(1, 4)
  local ok, e = pcall(input.key_down, "NotAKey")
  self.bad = tostring(e)
  input.rumble(0.8, 200)
end
"#;
    let (tree, ids) = tree_of(&[("Probe", Some("scripts/probe.luau"))]);
    let mut g = Game::project(tree, &[("scripts/probe.luau", script.as_bytes())]);
    g.input.keys_down = vec![Key::F, Key::Num1];
    g.input.keys_pressed = vec![Key::Space];
    g.input.gamepad_pressed = vec![GamepadButton::South];
    g.input.mouse_left_down = true;
    g.input.chars_typed = vec!['é', 'a'];
    // The second frame runs frozen (the first set the scale to 0).
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let get = |k: &str| g.field(ids[0], k);
    for k in [
        "f", "space", "one", "south", "left", "has", "same", "differ",
    ] {
        assert_eq!(get(k), Some(Variant::Bool(true)), "{k}");
    }
    assert_eq!(get("missing"), Some(Variant::Bool(false)));
    assert_eq!(get("touch"), Some(Variant::Bool(false)));
    assert_eq!(get("typed"), Some(Variant::String("éa".into())));
    assert_eq!(get("real"), Some(Variant::Float(f64::from(DT))));
    assert_eq!(get("scaled"), Some(Variant::Float(0.0)));
    assert_eq!(get("bits"), Some(Variant::Int(31)));
    let platform = get("platform").unwrap();
    assert!(
        ["macos", "linux", "windows"].contains(&platform.as_str().unwrap()),
        "{platform:?}"
    );
    assert!(
        get("bad")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("no key `NotAKey`"),
        "{:?}",
        get("bad")
    );
    let requests = g.tree.take_platform_requests();
    assert!(
        requests.contains(&ember_core::PlatformRequest::Rumble {
            strength: 0.8,
            ms: 200
        }),
        "{requests:?}"
    );
}

/// v0.5 E1: `tree.new` makes a checked node without a scene file;
/// `add_child` puts it in; `tree.focus` asks the UI for focus.
#[test]
fn scripts_make_nodes_without_a_scene_file() {
    let script = r#"
export = { made = "", floating = false, err1 = "", err2 = "", readied = false }
function ready(self)
  local a = tree.new("Shape2D", { name = "Dot", position = vec2(3, 4) }, self)
  local b = tree.new("Shape2D", { size = vec2(2, 2) })
  self.floating = b:parent() == nil
  self:add_child(b)
  b.position = vec2(7, 8)
  self.made = a:node_name()
  local ok, e = pcall(tree.new, "Sprit", {})
  self.err1 = tostring(e)
  ok, e = pcall(tree.new, "Shape2D", { colour = 1 })
  self.err2 = tostring(e)
  local c = tree.new("Node2D", { script = "scripts/child.luau" }, self)
  tree.focus(c)
end
"#;
    let child = "export = { readied = false }\nfunction ready(self) self.readied = true end\n";
    let (tree, ids) = tree_of(&[("Maker", Some("scripts/maker.luau"))]);
    let mut g = Game::project(
        tree,
        &[
            ("scripts/maker.luau", script.as_bytes()),
            ("scripts/child.luau", child.as_bytes()),
        ],
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(ids[0], "made"), Some(Variant::String("Dot".into())));
    assert_eq!(g.field(ids[0], "floating"), Some(Variant::Bool(true)));
    let e1 = g.field(ids[0], "err1").unwrap();
    assert!(
        e1.as_str().unwrap().contains("no node class `Sprit`"),
        "{e1:?}"
    );
    let e2 = g.field(ids[0], "err2").unwrap();
    assert!(
        e2.as_str().unwrap().contains("no property `colour`"),
        "{e2:?}"
    );
    let kids = g.tree.children(ids[0]).to_vec();
    assert_eq!(kids.len(), 3);
    let dot = g.tree.get_as::<Shape2D>(kids[0]).unwrap();
    assert_eq!(dot.transform.position, Vec2::new(3.0, 4.0));
    let b = g.tree.get_as::<Shape2D>(kids[1]).unwrap();
    assert_eq!(b.transform.position, Vec2::new(7.0, 8.0));
    assert_eq!(b.size, Vec2::new(2.0, 2.0));
    assert_eq!(g.field(kids[2], "readied"), Some(Variant::Bool(true)));
    assert_eq!(g.tree.ui_focus_request(), Some(Some(kids[2])));
}

/// ADR-153: a script lays a cut picture down as firewood, lights and blows on
/// it.
#[test]
fn scripts_lay_and_light_wood() {
    let mut tree = rooted("scripts/a.luau");
    let mut m = ember_scene::Matter2D::new();
    m.size = Vec2::new(128.0, 96.0);
    spawn(&mut tree, m);
    let image = ember_core::Image::from_rgba8(20, 4, [200, 150, 100, 255].repeat(80)).unwrap();
    let mut log = ember_scene::CarvableSprite::from_image(image);
    log.transform.position = Vec2::new(160.0, 100.0);
    spawn(&mut tree, log);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { room = 0, laid = 0, name = "", none = false, lit = true, bark = 0, takes = false, ember = 0 }
function ready(self)
    local m, log = self:get_node("Matter2D"), self:get_node("CarvableSprite")
    m.position = vec2(100, 50)
    m:put("stone", vec2(101, 130), vec2(126, 10))
    self.room = m:room_under(log)
    log.position += vec2(0, self.room)
    self.laid = m:lay(log)
    self.name = m:matter_at(vec2(160, 129)).name
    self.none = m:room_under(log) == nil and m:lay(log) == 0
    self.lit = m:spark(vec2(160, 125), 2)
    log.rotation = math.pi / 2
    log.position = vec2(190, 120)
    self.bark = m:lay(log, 0, 0.2)
    self.takes = m:spark(vec2(190, 110), 2)
    m:blow(vec2(190, 110), 6, 0.5)
    self.ember = m:count_matter("ember", vec2(185, 100), vec2(10, 30))
        + 100 * m:count_matter("ember", vec2(110, 100), vec2(60, 30))
        + (if m:count_matter("tinder", vec2(185, 100), vec2(10, 30)) == 79 then 0 else 1000)
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let get = |k: &str| g.field(root, k).unwrap_or_else(|| panic!("no {k}"));
    let whole = |k: &str| match get(k) {
        Variant::Int(n) => n as f32,
        Variant::Float(f) => f as f32,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(whole("room"), 28.0, "from 102 down to 130");
    assert_eq!((whole("laid"), whole("bark")), (80.0, 80.0));
    assert_eq!(get("name"), Variant::String("dry wood".into()));
    assert_eq!(get("none"), Variant::Bool(true));
    assert_eq!(get("lit"), Variant::Bool(false), "a log takes no spark");
    assert_eq!(get("takes"), Variant::Bool(true));
    assert_eq!(whole("ember"), 1.0);
}

/// ADR-153: a script fills, digs and reads a `Matter2D` in world positions.
#[test]
fn scripts_work_live_matter() {
    let mut tree = rooted("scripts/a.luau");
    let mut m = ember_scene::Matter2D::new();
    m.size = Vec2::new(128.0, 96.0);
    spawn(&mut tree, m);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { put = 0, dug = 0, packed = 0, top = 0, under = 0, under_packed = 0, beyond = false, name = "", degrees = 0, out = true, wood = 0, poured = 0, wrong = "", soil = 0, layer = "", none = false }
function ready(self)
    local m = self:get_node("Matter2D")
    m.position = vec2(100, 50)
    self.put = m:put("stone", vec2(101, 130), vec2(126, 10))
    m:put("snow", vec2(101, 110), vec2(126, 20))
    m:put("dry wood", vec2(110, 100), vec2(20, 4))
    self.top = m:top_y(200)
    self.under = m:top_y(115, 105)
    self.beyond = m:top_y(200, 1000) == nil and m:top_y(200, -1000) == self.top
    m:put("snow", vec2(190, 80), vec2(20, 2)) -- (over a gap: it falls later)
    self.under_packed = m:press_snow(200, 10, 100)
    self.beyond = self.beyond and m:matter_at(vec2(200, 80)).name ~= "packed snow"
    m:put("air", vec2(190, 80), vec2(20, 2))
    m:put("snow", vec2(190, 110), vec2(20, 20))
    local dug = m:dig_circle(vec2(160, 120), 4)
    self.dug = dug.snow
    self.packed = m:press_snow(200, 10)
    local at = m:matter_at(vec2(115, 102))
    self.name, self.degrees = at.name, at.degrees
    self.out = m:matter_at(vec2(0, 0)) == nil
    self.wood = m:count_matter("fresh wood")
    self.poured = m:pour("water", vec2(180, 70), 3)
    m:put("soil", vec2(101, 130), vec2(126, 10))
    self.soil = m:layer_soil(110, 20)
    self.layer = m:matter_at(vec2(115, 131)).layer
    self.none = m:matter_at(vec2(140, 131)).layer == "earth" and at.layer == nil
    local ok, why = pcall(function() m:put("cheese", vec2(110, 60), vec2(1, 1)) end)
    self.wrong = tostring(why)
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let num = |k: &str| match g.field(root, k) {
        Some(Variant::Int(n)) => n as f32,
        Some(Variant::Float(f)) => f as f32,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(num("put"), 1260.0);
    assert_eq!(num("top"), 110.0);
    assert_eq!(num("under"), 110.0, "the snow under the wood");
    assert_eq!(num("under_packed"), 10.0);
    assert_eq!(g.field(root, "beyond"), Some(Variant::Bool(true)));
    assert!((40.0..60.0).contains(&num("dug")), "{}", num("dug"));
    assert_eq!(num("packed"), 10.0);
    assert_eq!(
        g.field(root, "name"),
        Some(Variant::String("dry wood".into()))
    );
    assert_eq!(num("degrees"), -8.0);
    assert_eq!(g.field(root, "out"), Some(Variant::Bool(true)));
    assert_eq!(num("wood"), 80.0);
    assert!(num("poured") > 20.0);
    assert_eq!(num("soil"), 200.0);
    assert_eq!(g.field(root, "layer"), Some(Variant::String("turf".into())));
    assert_eq!(g.field(root, "none"), Some(Variant::Bool(true)));
    match g.field(root, "wrong") {
        Some(Variant::String(s)) => {
            assert!(s.contains("cheese") && s.contains("packed snow"), "{s}")
        }
        other => panic!("{other:?}"),
    }
}

/// A script hears what happens in the matter: what, where, how much.
#[test]
fn scripts_hear_live_matter() {
    let mut tree = rooted("scripts/a.luau");
    let mut m = ember_scene::Matter2D::new();
    m.size = Vec2::new(128.0, 96.0);
    spawn(&mut tree, m);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { kind = "", x = 0, y = 0, amount = 0 }
function ready(self)
    local m = self:get_node("Matter2D")
    m.position = vec2(100, 50)
    m:put("stone", vec2(101, 130), vec2(126, 10))
    m:put("water", vec2(150, 90), vec2(8, 4))
    self:connect("Matter2D", "matter_event", "on_matter")
end
function on_matter(self, kind, at, amount)
    -- The puddle freezes over later: another kind.
    if kind ~= "splashed" then return end
    self.kind, self.x, self.y = kind, at.x, at.y
    self.amount = self.amount + amount
end
"#,
        )],
    );
    let mut tree = std::mem::take(&mut g.tree);
    tree.flush(&mut g.servers());
    for _ in 0..120 {
        // Matter moves in the fixed step.
        tree.physics_process(&mut g.servers(), DT);
        tree.process(&mut g.servers(), DT);
    }
    g.tree = tree;
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let num = |k: &str| match g.field(root, k) {
        Some(Variant::Int(n)) => n as f32,
        Some(Variant::Float(f)) => f as f32,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(
        g.field(root, "kind"),
        Some(Variant::String("splashed".into()))
    );
    assert!((num("x") - 154.0).abs() < 8.0, "{}", num("x"));
    assert!((num("y") - 129.0).abs() < 4.0, "{}", num("y"));
    assert!(num("amount") > 0.0);
}

/// ADR-153: a script fills the parts a scrolling `Matter2D` asks for, takes
/// its edits out and gives them back.
#[test]
fn scripts_fill_and_save_a_matter_that_scrolls() {
    let mut tree = rooted("scripts/a.luau");
    let mut m = ember_scene::Matter2D::new();
    m.size = Vec2::new(256.0, 192.0);
    m.scrolls = true;
    m.follow = "../Shape2D".into();
    spawn(&mut tree, m);
    spawn(
        &mut tree,
        Shape2D::rect(Vec2::splat(4.0), ember_core::Color::WHITE),
    );
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { asked = 0, n = 0, before = "", hole = "", far = "", back = "", loaded = "", blocks = 0, clock = false, seed = 0 }
local HOLE = vec2(30, 110)
local function name(m, at)
    local there = m:matter_at(at)
    return if there then there.name else "nothing"
end
function ready(self)
    local m = self:get_node("Matter2D")
    m.position = vec2(100, 50)
    self:get_node("Shape2D").position = vec2(40, 80)
    self:connect("Matter2D", "matter_needed", "fill")
end
function fill(self, at, size, seed)
    self.asked += 1
    self.seed = seed
    self:get_node("Matter2D"):put("stone", vec2(at.x, 100), vec2(size.x, 1000))
end
function physics_process(self, dt)
    local m, eye = self:get_node("Matter2D"), self:get_node("Shape2D")
    self.n += 1
    if self.n == 3 then
        self.before = name(m, HOLE)
        m:dig_circle(HOLE, 5, true)
        self.hole = name(m, HOLE)
        eye.position = vec2(3000, 80)
    elseif self.n == 6 then
        self.far = name(m, vec2(3000, 110)) .. ", " .. name(m, HOLE)
        eye.position = vec2(40, 80)
    elseif self.n == 9 then
        self.back = name(m, HOLE)
        local edits = m.edits
        for key in edits do
            if key == "clock" then self.clock = true else self.blocks += 1 end
        end
        m.edits = {}
        m.edits = edits
    elseif self.n == 12 then
        self.loaded = name(m, HOLE) .. ", " .. name(m, vec2(60, 110))
    end
end
"#,
        )],
    );
    g.physics_frames(14);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let text = |k: &str| match g.field(root, k) {
        Some(Variant::String(s)) => s,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(text("before"), "stone");
    assert_eq!(text("hole"), "air");
    assert_eq!(text("far"), "stone, nothing");
    assert_eq!(text("back"), "air");
    assert_eq!(text("loaded"), "air, stone");
    assert_eq!(g.field(root, "clock"), Some(Variant::Bool(true)));
    // The hole's block, and at most those it touches.
    match g.field(root, "blocks") {
        Some(Variant::Int(n)) => assert!((1..=4).contains(&n), "{n}"),
        other => panic!("{other:?}"),
    }
}

/// ADR-154: a script pours, pushes, counts and takes out grains in world
/// positions.
#[test]
fn scripts_work_loose_grains() {
    let mut tree = rooted("scripts/a.luau");
    let mut g = ember_scene::Grains2D::new();
    g.size = Vec2::new(200.0, 100.0);
    g.grain_size = 4.0;
    g.max_grains = 500;
    spawn(&mut tree, g);
    let mut g = Game::new(
        tree,
        &[(
            "scripts/a.luau",
            r#"
export = { filled = 0, outside = 0, box = 0, poured = 0, gone = 0, left = 0, full = 0, none = 9 }
function ready(self)
    local s = self:get_node("Grains2D")
    s.position = vec2(1000, 50)
    self.filled = s:fill_grains(vec2(1010, 60), vec2(40, 20), { r = 1, g = 0, b = 0 })
    self.outside = s:fill_grains(vec2(0, 0), vec2(40, 20))
    self.box = s:count_grains(vec2(1000, 50), vec2(100, 100))
    self.poured = s:pour_grains(vec2(1150, 90), 10, 25, vec2(0, 30))
    self.gone = s:remove_grains(vec2(1150, 90), 11)
    self.left = s:count_grains()
    s:push_grains(vec2(1030, 70), 40, vec2(10, 0))
    s:blast_grains(vec2(1030, 70), 40, 100)
    self.full = s:fill_grains(vec2(1000, 50), vec2(200, 100)) + self.left
    s:remove_grains()
    self.none = s:count_grains()
end
"#,
        )],
    );
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    let root = g.tree.root().unwrap();
    let n = |name: &str| g.field(root, name).unwrap().as_f64().unwrap();
    assert!((40.0..70.0).contains(&n("filled")), "{}", n("filled"));
    assert_eq!(n("outside"), 0.0);
    assert_eq!(n("box"), n("filled"));
    assert_eq!((n("poured"), n("gone")), (25.0, 25.0));
    assert_eq!(n("left"), n("filled"));
    assert_eq!((n("full"), n("none")), (500.0, 0.0));
}
