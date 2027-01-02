//! `StateMachine` (ADR-166): a script in one of a few states.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    AnimationPlayer, Node2D, NodeId, NodeTree, ScriptHost, ScriptRef, Servers, StateMachine,
};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use std::sync::Arc;

const DT: f32 = 0.25;

const GUARD: &str = r#"(
    format: 1,
    animations: {
        "step": (length: 0.5, repeat: Loop),
        "swing": (length: 0.5),
    },
    machines: {
        "guard": (
            start: "idle",
            states: {
                "idle": (),
                "walk about": (animation: "step", speed: 2.0),
                "hit": (animation: "swing"),
            },
            transitions: [
                (from: "*", to: "hit", when: [Trigger("hurt")]),
                (from: "idle", to: "walk about", when: [Above("time", 0.4)]),
                (from: "walk about", to: "idle", when: [Is("tired", Bool(true))]),
                (from: "hit", to: "idle", at_end: true),
            ],
        ),
    },
)"#;

const SCRIPT: &str = r#"
export = { log = "", frame = 0 }
local function say(self, what) self.log = self.log .. what .. " " end
function enter_idle(self, from) say(self, "+idle<" .. from) end
function exit_idle(self, to) say(self, "-idle>" .. to) end
function update_idle(self, dt) say(self, ".") end
function enter_walk_about(self) say(self, "+walk") end
function on_change(self, from, to) say(self, "[" .. from .. ">" .. to .. "]") end
function ready(self)
  self:connect("Brain", "state_changed", "on_change")
end
"#;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    assets: Arc<AssetServer>,
    guard: NodeId,
    brain: NodeId,
    player: NodeId,
}

impl Game {
    fn new(script: &str, file: &str, set: impl FnOnce(&mut StateMachine)) -> Self {
        let mut source = MemorySource::new();
        source.insert("guard.luau", script.as_bytes().to_vec());
        source.insert("guard.eanim", file.as_bytes().to_vec());
        let assets = Arc::new(AssetServer::from_source(source).unwrap());
        let host = LuaHost::with_assets(assets.clone()).unwrap();
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let guard = tree.insert(Node2D::default().named("Guard"));
        tree.attach(guard, root).unwrap();
        let mut brain = StateMachine::new("guard.eanim").named("Brain");
        set(&mut brain);
        let brain = tree.insert(brain);
        tree.attach(brain, guard).unwrap();
        let player = tree.insert(AnimationPlayer::new("guard.eanim").named("Player"));
        tree.attach(player, guard).unwrap();
        tree.set_script(guard, ScriptRef::new("guard.luau"));
        Self {
            tree,
            host,
            assets,
            guard,
            brain,
            player,
        }
    }

    fn step(&mut self, n: usize, physics_too: bool) {
        let (mut render, mut audio, mut physics) =
            (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
        let input = Input::default();
        let mut servers = Servers {
            rendering: &mut render,
            audio: &mut audio,
            physics: &mut physics,
            input: &input,
            assets: Some(&self.assets),
            scripts: Some(&self.host),
        };
        self.tree.flush(&mut servers);
        for _ in 0..n {
            if physics_too {
                self.tree.physics_process(&mut servers, DT);
            } else {
                self.tree.process(&mut servers, DT);
            }
        }
    }

    fn frames(&mut self, n: usize) {
        self.step(n, false);
        assert_eq!(self.tree.take_script_errors(), Vec::<String>::new());
    }

    fn log(&self) -> String {
        let instance = self.tree.script(self.guard).unwrap().instance().unwrap();
        match self.host.export(instance, "log") {
            Some(Variant::String(s)) => s.trim_end().to_string(),
            other => panic!("{other:?}"),
        }
    }

    fn now(&self) -> (&str, f32) {
        let b: &StateMachine = self.tree.get_as(self.brain).unwrap();
        (b.state(), b.time())
    }

    fn brain(&mut self) -> &mut StateMachine {
        self.tree.get_as_mut(self.brain).unwrap()
    }
}

#[test]
fn a_script_goes_through_its_states() {
    let mut g = Game::new(SCRIPT, GUARD, |_| {});
    assert_eq!(g.brain().state(), "");
    g.frames(1);
    assert_eq!(g.log(), "+idle< [>idle] .");
    g.frames(1);
    assert_eq!(g.now(), ("idle", 0.25));
    // 0.5 s in: past the 0.4 of `time`. A state's name becomes a name
    // Luau can have, and a function that is not there is not missed.
    g.frames(1);
    assert_eq!(
        g.log(),
        "+idle< [>idle] . . -idle>walk about +walk [idle>walk about]"
    );
    g.frames(3);
    assert_eq!(g.now(), ("walk about", 0.75));
    g.brain().set_param("tired", Variant::Bool(true));
    g.frames(1);
    assert!(g.log().ends_with("+idle<walk about [walk about>idle] ."));
}

#[test]
fn a_state_plays_its_animation_and_waits_for_its_end() {
    let mut g = Game::new(SCRIPT, GUARD, |b| b.player = "../Player".into());
    g.frames(3);
    let player = |g: &Game| {
        let p = g.tree.get_as::<AnimationPlayer>(g.player).unwrap();
        (p.current().to_string(), p.time())
    };
    assert_eq!(player(&g), ("step".into(), 0.0));
    // Twice as fast, as the state says.
    g.frames(1);
    assert_eq!(player(&g).1, 0.0, "a lap of 0.5 s at double speed");
    g.brain().trigger("hurt");
    g.frames(1);
    assert_eq!((g.now().0, player(&g)), ("hit", ("swing".into(), 0.0)));
    g.frames(1);
    assert_eq!(g.brain().state(), "hit");
    g.frames(1);
    // The swing is over. Idle plays nothing: the player stays where it is.
    assert_eq!((g.now().0, player(&g)), ("idle", ("swing".into(), 0.5)));
}

#[test]
fn at_end_does_not_wait_without_a_player() {
    let mut g = Game::new(SCRIPT, GUARD, |_| {});
    g.brain().trigger("hurt");
    g.frames(3);
    assert!(
        g.log()
            .starts_with("+idle< [>idle] . -idle>hit [idle>hit] +idle<hit")
    );
}

#[test]
fn a_script_drives_it() {
    let script = format!(
        "{SCRIPT}
function process(self)
  self.frame += 1
  local b = self:get_node('Brain')
  if self.frame == 2 then
    b:set_param('tired', false)
    say(self, tostring(b:param('tired')) .. b:state() .. b:time())
    b:go('hit')
    say(self, b:state())
  elseif self.frame == 3 then
    say(self, b:state())
    b:go('hit')
  end
end
function enter_hit(self)
  say(self, '+hit')
  self:get_node('Brain'):go('idle')
end"
    );
    let mut g = Game::new(&script, GUARD, |_| {});
    g.frames(2);
    assert_eq!(
        g.log(),
        "+idle< [>idle] . falseidle0 idle -idle>hit +hit [idle>hit]"
    );
    // What a state's own function asks for waits for the next step, and
    // what is asked last counts.
    g.frames(1);
    assert!(
        g.log().ends_with("[idle>hit] hit +hit [hit>hit]"),
        "{}",
        g.log()
    );
    g.frames(1);
    assert!(g.log().ends_with("+idle<hit [hit>idle] ."), "{}", g.log());
}

#[test]
fn it_stands_still_when_told_and_runs_with_the_physics() {
    let mut g = Game::new(SCRIPT, GUARD, |b| b.running = false);
    g.frames(3);
    assert_eq!(g.log(), "");
    g.brain().running = true;
    g.brain().physics = true;
    g.frames(3);
    assert_eq!(g.log(), "");
    g.step(1, true);
    assert_eq!(g.log(), "+idle< [>idle] .");
}

#[test]
fn a_mistake_in_a_state_is_the_scripts() {
    let mut g = Game::new(
        "function enter_idle(self)\n  local x = nil + 1\nend",
        GUARD,
        |_| {},
    );
    g.step(2, false);
    let errors = g.tree.take_script_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("guard.luau:2:"), "{errors:?}");
    let mut g = Game::new(
        "function process(self) self:get_node('Brain'):go('nowhere') end",
        GUARD,
        |_| {},
    );
    g.step(1, false);
    let errors = g.tree.take_script_errors();
    assert_eq!(errors, ["guard.luau:1: `go`: no state \"nowhere\""]);
}

#[test]
fn a_state_may_free_the_node() {
    let mut g = Game::new("function enter_idle(self) self:free() end", GUARD, |_| {});
    g.frames(3);
    assert!(!g.tree.contains(g.brain));
}

#[test]
fn a_machine_that_is_not_there_says_so_and_nothing_breaks() {
    for (machine, file) in [("nope", GUARD), ("", "(format: 1, animations: {})")] {
        let mut g = Game::new(SCRIPT, file, |b| b.machine = machine.into());
        g.frames(3);
        assert_eq!((g.now().0, g.log().as_str()), ("", ""));
    }
}

#[test]
fn an_animation_players_state_may_play_nothing() {
    let mut g = Game::new(SCRIPT, GUARD, |b| b.running = false);
    let p = g.tree.get_as_mut::<AnimationPlayer>(g.player).unwrap();
    p.machine = "guard".into();
    let state = |g: &Game| {
        let p = g.tree.get_as::<AnimationPlayer>(g.player).unwrap();
        (p.state().to_string(), p.current().to_string())
    };
    g.frames(1);
    assert_eq!(state(&g), ("idle".into(), String::new()));
    g.frames(3);
    assert_eq!(state(&g), ("walk about".into(), "step".into()));
    let p = g.tree.get_as_mut::<AnimationPlayer>(g.player).unwrap();
    p.set_param("tired", Variant::Bool(true));
    g.frames(1);
    assert_eq!(state(&g), ("idle".into(), "step".into()));
}
