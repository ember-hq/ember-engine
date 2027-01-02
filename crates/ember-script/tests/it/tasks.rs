//! Tasks (ADR-166): code that waits.

use ember_core::Variant;
use ember_input::Input;
use ember_scene::{Node2D, NodeId, NodeTree, ScriptHost, ScriptRef, Servers, Timer};
use ember_script::LuaHost;
use ember_script::debug::{Breakpoint, Debugger, Reason, Resume};
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const DT: f32 = 0.25;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    a: NodeId,
}

impl Game {
    /// A scripted node `A`, with a `Timer` child that is not running.
    fn new(script: &str) -> Self {
        Self::over(LuaHost::from_sources([("scripts/a.luau", script)]).unwrap())
    }

    fn over(host: LuaHost) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let a = tree.insert(Node2D::default().named("A"));
        tree.attach(a, root).unwrap();
        let clock = tree.insert(Timer::default().named("Clock"));
        tree.attach(clock, a).unwrap();
        tree.set_script(a, ScriptRef::new("scripts/a.luau"));
        Self { tree, host, a }
    }

    fn frames(&mut self, n: usize) {
        let (mut render, mut audio, mut physics) =
            (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
        let input = Input::default();
        let mut servers = Servers {
            rendering: &mut render,
            audio: &mut audio,
            physics: &mut physics,
            input: &input,
            assets: None,
            scripts: Some(&self.host),
        };
        self.tree.flush(&mut servers);
        for _ in 0..n {
            self.tree.process(&mut servers, DT);
        }
    }

    fn field(&self, key: &str) -> Variant {
        let instance = self.tree.script(self.a).unwrap().instance().unwrap();
        self.host.export(instance, key).unwrap()
    }

    fn log(&self) -> String {
        match self.field("log") {
            Variant::String(s) => s,
            other => panic!("{other:?}"),
        }
    }

    fn fine(&mut self) {
        assert_eq!(self.tree.take_script_errors(), Vec::<String>::new());
    }
}

fn say(body: &str) -> String {
    format!(
        "export = {{ log = \"\" }}\nsignals = {{ \"hit\" }}\n\
         function say(self, what) self.log = self.log .. what .. \" \" end\n{body}"
    )
}

#[test]
fn a_task_waits_and_goes_on() {
    let mut g = Game::new(&say("function ready(self)
           task.start(function(who)
             say(self, who)
             local dt = task.wait()
             say(self, \"dt\" .. dt)
             task.wait(0.5)
             say(self, \"end\")
           end, \"start\")
           say(self, \"ready\")
         end"));
    g.frames(0);
    assert_eq!(g.log(), "start ready ");
    // `ready` ran before this frame: the next one is the frame after it.
    g.frames(1);
    assert_eq!(g.log(), "start ready ");
    g.frames(1);
    assert_eq!(g.log(), "start ready dt0.25 ");
    g.frames(1);
    assert_eq!(g.log(), "start ready dt0.25 ");
    g.frames(1);
    assert_eq!(g.log(), "start ready dt0.25 end ");
    g.fine();
}

#[test]
fn a_frame_wait_takes_a_frame_wherever_it_starts() {
    let mut g = Game::new(&say("function process(self)
           if self.on then return end
           self.on = true
           task.start(function()
             for i = 1, 3 do say(self, i) task.wait() end
           end)
         end"));
    for log in ["1 ", "1 2 ", "1 2 3 ", "1 2 3 "] {
        g.frames(1);
        assert_eq!(g.log(), log);
    }
    g.fine();
}

#[test]
fn a_signal_wakes_a_task_once() {
    let mut g = Game::new(&say("export.frame = 0
         function ready(self)
           task.start(function()
             while true do
               local ok, by = task.wait_signal(self, \"hit\")
               say(self, by)
             end
           end)
           task.start(function()
             say(self, tostring(task.wait_signal(self, \"hit\", 0.5)))
             say(self, tostring(task.wait_signal(\"Clock\", \"timeout\", 0.5)))
           end)
         end
         function process(self)
           self.frame += 1
           if self.frame == 2 then self:emit(\"hit\", \"two\") end
           if self.frame == 3 then self:emit(\"hit\", \"three\") end
         end"));
    g.frames(1);
    assert_eq!(g.log(), "");
    g.frames(1);
    assert_eq!(g.log(), "two true ");
    g.frames(1);
    assert_eq!(g.log(), "two true three ");
    g.frames(3);
    assert_eq!(g.log(), "two true three false ");
    // Only the first task is connected still.
    assert_eq!(g.tree.signals().len(), 1);
    g.fine();
}

#[test]
fn a_task_waits_until_something_is_true() {
    let mut g = Game::new(&say("export.n = 0
         function ready(self)
           task.start(function()
             say(self, tostring(task.wait_until(function() return true end)))
             say(self, tostring(task.wait_until(function() return self.n >= 3 end)) .. self.n)
             say(self, tostring(task.wait_until(function() return false end, 0.5)))
           end)
         end
         function process(self) self.n += 1 end"));
    g.frames(0);
    assert_eq!(g.log(), "true ");
    g.frames(8);
    assert_eq!(g.log(), "true true3 false ");
    g.fine();
}

#[test]
fn a_task_can_be_stopped() {
    let mut g = Game::new(&say("export.frame = 0
         function ready(self)
           self.t = task.start(function()
             while true do say(self, \"a\") task.wait() end
           end)
           self.s = task.start(function()
             task.wait_signal(self, \"hit\")
             say(self, \"never\")
           end)
           local own
           own = task.start(function()
             task.wait()
             task.stop(own)
             say(self, \"last\")
             task.wait()
             say(self, \"never\")
           end)
         end
         function process(self)
           self.frame += 1
           if self.frame == 3 then
             say(self, tostring(task.is_running(self.t)))
             task.stop(self.t)
             task.stop(self.t)
             task.stop(self.s)
             say(self, tostring(task.is_running(self.t)))
             self:emit(\"hit\")
           end
         end"));
    g.frames(8);
    assert_eq!(g.log(), "a a last true false ");
    assert_eq!(g.tree.signals().len(), 0);
    g.fine();
}

#[test]
fn a_paused_task_stands_still_and_a_freed_one_is_gone() {
    let mut g = Game::new(&say("function ready(self)
           task.start(function()
             while true do say(self, \"a\") task.wait() end
           end)
         end"));
    g.frames(1);
    g.tree.set_paused(true);
    g.frames(5);
    assert_eq!(g.log(), "a ");
    g.tree.set_paused(false);
    g.frames(1);
    assert_eq!(g.log(), "a a ");
    g.tree.remove(g.a);
    g.frames(3);
    assert_eq!(g.host.instances(), 0);
    g.fine();
}

#[test]
fn a_bare_yield_is_a_frame_and_own_coroutines_work() {
    let mut g = Game::new(&say("function ready(self)
           local three = coroutine.wrap(function()
             for i = 1, 3 do coroutine.yield(i) end
           end)
           say(self, three() + three() + three())
           task.start(function()
             coroutine.yield()
             say(self, \"yielded\")
             local ok = pcall(function() task.wait() say(self, \"in pcall\") error(\"x\") end)
             say(self, tostring(ok))
           end)
         end"));
    g.frames(5);
    assert_eq!(g.log(), "6 yielded in pcall false ");
    g.fine();
}

#[test]
fn mistakes_say_where() {
    let wrong = [
        (
            "function ready(self)\n  task.wait(1)\nend",
            "scripts/a.luau:2: `task.wait` only works in a task: start one with `task.start`",
        ),
        (
            "function ready(self)\n  task.start(function()\n    task.wait()\n    local x = nil + 1\n  end)\nend",
            "scripts/a.luau:4: attempt to perform arithmetic (add) on nil and number",
        ),
        (
            "function ready(self)\n  task.start(function()\n    task.wait_signal(self, \"nope\")\n  end)\nend",
            "scripts/a.luau:3: that node has no signal `nope`",
        ),
        (
            "function ready(self)\n  task.start(function()\n    coroutine.wrap(function() task.wait() end)()\n  end)\nend",
            "scripts/a.luau:3: `task.wait` cannot wait inside a coroutine of your own",
        ),
        (
            "function ready(self)\n  task.stop(3 :: any)\nend",
            "userdata",
        ),
        (
            "task.start(function() end)",
            "scripts/a.luau:1: `task.start` is for a node's script",
        ),
        (
            "function ready(self)\n  task.start(function()\n    task.wait(0/0)\n  end)\nend",
            "scripts/a.luau:3: `task.wait`: the seconds must be a number",
        ),
    ];
    for (script, expected) in wrong {
        let mut g = Game::new(script);
        g.frames(4);
        let errors = g.tree.take_script_errors();
        assert_eq!(errors.len(), 1, "{script}: {errors:?}");
        assert!(errors[0].contains(expected), "{script}: {errors:?}");
    }
}

#[test]
fn a_task_that_never_ends_is_stopped() {
    let host = LuaHost::from_sources([(
        "scripts/a.luau",
        "function ready(self)\n  task.start(function()\n    task.wait()\n    \
         while true do pcall(function() end) end\n  end)\nend",
    )])
    .unwrap()
    .with_time_limit(Duration::from_millis(50));
    let mut g = Game::over(host);
    g.frames(3);
    let errors = g.tree.take_script_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("scripts/a.luau:4: ran for more"),
        "{errors:?}"
    );
}

#[test]
fn the_debugger_stops_in_a_task() {
    let source = "function ready(self)\n  task.start(function()\n    local n = 7\n    \
                  task.wait()\n    n += 1\n    error(\"bad\")\n  end)\nend";
    for stop_on_error in [false, true] {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let debugger = Debugger::new(move |stop| {
            let n = stop.eval(0, "n").map(|a| a.value.value).unwrap_or_default();
            let error = matches!(stop.reason, Reason::Error(_));
            log.borrow_mut().push((stop.frames[0].line, n, error));
            Resume::Continue
        });
        debugger.set_breakpoints(
            "scripts/a.luau",
            vec![Breakpoint {
                line: 5,
                condition: None,
            }],
        );
        debugger.set_stop_on_error(stop_on_error);
        let host = LuaHost::from_sources([("scripts/a.luau", source)])
            .unwrap()
            .with_debugger(&debugger);
        let mut g = Game::over(host);
        g.frames(3);
        let errors = g.tree.take_script_errors();
        assert_eq!(errors, ["scripts/a.luau:6: bad"], "{stop_on_error}");
        let mut expected = vec![(5, "7".to_string(), false)];
        if stop_on_error {
            expected.push((6, "8".to_string(), true));
        }
        assert_eq!(*seen.borrow(), expected);
    }
}
