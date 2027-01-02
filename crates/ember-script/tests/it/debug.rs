//! ADR-163: breakpoints, steps, locals and expressions.

use ember_input::Input;
use ember_scene::{Node2D, NodeTree, ScriptRef, Servers};
use ember_script::LuaHost;
use ember_script::debug::{Breakpoint, Debugger, Reason, Resume};
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

const UTIL: &str =
    "local M = {}\nfunction M.double(n)\n  local twice = n * 2\n  return twice\nend\nreturn M\n";

// line:      1
const MAIN: &str = r#"local util = require("scripts/util")
signals = { "hit" }

function ready(self)
  self.count = 1
  self:connect(self, "hit", "on_hit")
end

function on_hit(self, by)
  local total = util.double(by)
  self.count = total
end

function process(self, dt)
  local by = 21
  self:emit("hit", by)
  local after = self.count
end
"#;

/// Run two frames, answering each stop from `answers`, and say where each
/// was: `path:line function` and what `look` reads there.
fn run(
    breakpoints: &[(&str, u32, Option<&str>)],
    answers: &[Resume],
    look: &'static str,
) -> Vec<String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut answers: VecDeque<Resume> = answers.iter().copied().collect();
    let debugger = Debugger::new(move |stop| {
        let top = &stop.frames[0];
        let value = match stop.eval(0, look) {
            Ok(a) => a.value.value,
            Err(_) => "-".into(),
        };
        let reason = match &stop.reason {
            Reason::Breakpoint => "break",
            Reason::Step => "step",
            Reason::Condition(_) => "condition",
            Reason::Error(_) => "error",
        };
        log.borrow_mut()
            .push(format!("{reason} {}:{} {value}", top.path, top.line));
        answers.pop_front().unwrap_or(Resume::Continue)
    });
    for &(path, line, condition) in breakpoints {
        let mut all = debugger.breakpoints().remove(path).unwrap_or_default();
        all.push(Breakpoint {
            line,
            condition: condition.map(str::to_string),
        });
        debugger.set_breakpoints(path, all);
    }
    let host = LuaHost::from_sources([("scripts/main.luau", MAIN), ("scripts/util.luau", UTIL)])
        .unwrap()
        .with_debugger(&debugger);
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    tree.set_script(root, ScriptRef::new("scripts/main.luau"));
    let (mut render, mut audio, mut physics) =
        (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
    let input = Input::default();
    let mut servers = Servers {
        rendering: &mut render,
        audio: &mut audio,
        physics: &mut physics,
        input: &input,
        assets: None,
        scripts: Some(&host),
    };
    tree.flush(&mut servers);
    tree.process(&mut servers, 0.1);
    assert!(tree.take_script_errors().is_empty());
    seen.take()
}

#[test]
fn stops_in_a_handler_and_a_module_and_reads_locals() {
    let seen = run(&[("scripts/main.luau", 10, None)], &[], "by");
    assert_eq!(seen, ["break scripts/main.luau:10 21"]);
    let seen = run(&[("scripts/util.luau", 4, None)], &[], "twice");
    assert_eq!(seen, ["break scripts/util.luau:4 42"]);
}

#[test]
fn a_condition_picks_the_stop() {
    let seen = run(&[("scripts/util.luau", 3, Some("n > 100"))], &[], "n");
    assert!(seen.is_empty(), "{seen:?}");
    let seen = run(&[("scripts/util.luau", 3, Some("n == 21"))], &[], "n");
    assert_eq!(seen, ["break scripts/util.luau:3 21"]);
}

#[test]
fn steps_go_into_over_and_out() {
    use Resume::{Into, Out, Over};
    let lines = |seen: &[String]| -> Vec<String> {
        seen.iter()
            .map(|s| s.split(' ').nth(1).unwrap().replace("scripts/", ""))
            .collect()
    };
    // Into the module, out to its caller, on to the next line.
    let seen = run(&[("scripts/main.luau", 10, None)], &[Into, Out, Over], "by");
    assert_eq!(
        lines(&seen),
        [
            "main.luau:10",
            "util.luau:3",
            "main.luau:11",
            "main.luau:12"
        ],
        "{seen:?}"
    );
    // Over the call stays in the function.
    let seen = run(&[("scripts/main.luau", 10, None)], &[Over], "by");
    assert_eq!(lines(&seen), ["main.luau:10", "main.luau:11"]);
}

#[test]
fn a_breakpoint_on_a_blank_line_moves_down() {
    // Line 13 is blank: the next code is line 14, where the file defines
    // `process` as it loads.
    let seen = run(&[("scripts/main.luau", 13, None)], &[], "dt");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(
        seen[0].starts_with("break scripts/main.luau:14"),
        "{seen:?}"
    );
}

#[test]
fn stop_ends_the_script() {
    let debugger = Debugger::new(|_| Resume::Stop);
    debugger.set_breakpoints(
        "scripts/util.luau",
        vec![Breakpoint {
            line: 1,
            condition: None,
        }],
    );
    let host = LuaHost::from_sources([(
        "scripts/util.luau",
        "for i = 1, 1000000 do end\nreturn {}\n",
    )])
    .unwrap()
    .with_time_limit(std::time::Duration::from_secs(5))
    .with_debugger(&debugger);
    assert!(host.describe("scripts/util.luau").is_err(), "stopped");
    assert!(debugger.breakpoints().is_empty());
}

#[test]
fn over_a_wire_the_game_waits_and_answers() {
    use ember_script::debug::wire::{self, FromGame, ToGame};
    let out: Rc<RefCell<Vec<u8>>> = Rc::default();
    struct Out(Rc<RefCell<Vec<u8>>>);
    impl std::io::Write for Out {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (send, heard) = wire::line_channel();
    // All said in advance: the game takes each when it gets there.
    for message in [
        ToGame::Breakpoints {
            path: "scripts/util.luau".into(),
            list: vec![Breakpoint {
                line: 1,
                condition: None,
            }],
        },
        ToGame::Go(Resume::Continue),
        ToGame::Eval {
            id: 7,
            frame: 0,
            source: "1 + 2".into(),
        },
        ToGame::Go(Resume::Continue),
    ] {
        assert_eq!(ToGame::read(&message.line()), Some(message.clone()));
        send.send(message).unwrap();
    }
    let served = wire::serve(heard, Out(out.clone()));
    served.wait_for_go();
    let host = LuaHost::from_sources([("scripts/util.luau", "local x = 1\nreturn {}\n")])
        .unwrap()
        .with_debugger(&served.debugger());
    host.describe("scripts/util.luau").unwrap();
    let said: Vec<FromGame> = String::from_utf8(out.take())
        .unwrap()
        .lines()
        .map(|line| FromGame::read(line).expect(line))
        .collect();
    assert!(
        matches!(
            &said[..],
            [
                FromGame::Stopped { frames, .. },
                FromGame::Answer { id: 7, answer: Ok(answer) },
                FromGame::Resumed,
            ] if frames[0].line == 1 && answer.value.value == "3"
        ),
        "{said:?}"
    );
}

#[test]
fn a_nil_local_is_not_the_global_of_its_name() {
    const NIL: &str = "function process(self, dt)\n  local time = nil\n  self.t = time\nend\n";
    assert_eq!(look_at(NIL, 3, "time"), ["nil"]);
}

/// An expression that never ends is stopped, and the script goes on.
#[test]
fn an_endless_expression_does_not_end_the_script() {
    const LOOP: &str =
        "function process(self, dt)\n  self.a = 1\n  for i = 1, 1000 do end\n  self.b = 2\nend\n";
    let seen = look_at(LOOP, 2, "(function() while true do end end)()");
    assert_eq!(seen, ["-"]);
}

/// What `look` reads at `line` of a script, which must end well.
fn look_at(source: &'static str, line: u32, look: &'static str) -> Vec<String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let debugger = Debugger::new(move |stop| {
        let value = stop.eval(0, look).map_or("-".into(), |a| a.value.value);
        log.borrow_mut().push(value);
        Resume::Continue
    });
    let at = Breakpoint {
        line,
        condition: None,
    };
    debugger.set_breakpoints("scripts/a.luau", vec![at]);
    let host = LuaHost::from_sources([("scripts/a.luau", source)])
        .unwrap()
        .with_time_limit(std::time::Duration::from_secs(1))
        .with_debugger(&debugger);
    let mut tree = NodeTree::with_root(Node2D::default());
    tree.set_script(tree.root().unwrap(), ScriptRef::new("scripts/a.luau"));
    let (mut render, mut audio, mut physics) =
        (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
    let input = Input::default();
    let mut servers = Servers {
        rendering: &mut render,
        audio: &mut audio,
        physics: &mut physics,
        input: &input,
        assets: None,
        scripts: Some(&host),
    };
    tree.flush(&mut servers);
    tree.process(&mut servers, 0.1);
    let errors = tree.take_script_errors();
    assert!(errors.is_empty(), "{errors:?}");
    seen.take()
}

/// Where "stop on errors" stops in `main`, two frames, and the errors left.
fn errors_at(main: &'static str, util: &'static str, on: bool) -> (Vec<String>, Vec<String>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let debugger = Debugger::new(move |stop| {
        let top = &stop.frames[0];
        let Reason::Error(said) = &stop.reason else {
            panic!("{:?}", stop.reason);
        };
        let n = stop.eval(0, "n").map_or("-".into(), |a| a.value.value);
        log.borrow_mut()
            .push(format!("{}:{} n={n} {said}", top.path, top.line));
        Resume::Continue
    });
    debugger.set_stop_on_error(on);
    let host = LuaHost::from_sources([("scripts/main.luau", main), ("scripts/util.luau", util)])
        .unwrap()
        .with_debugger(&debugger);
    let mut tree = NodeTree::with_root(Node2D::default());
    tree.set_script(tree.root().unwrap(), ScriptRef::new("scripts/main.luau"));
    let (mut render, mut audio, mut physics) =
        (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
    let input = Input::default();
    let mut servers = Servers {
        rendering: &mut render,
        audio: &mut audio,
        physics: &mut physics,
        input: &input,
        assets: None,
        scripts: Some(&host),
    };
    tree.flush(&mut servers);
    tree.process(&mut servers, 0.1);
    let errors = tree.take_script_errors();
    let errors = errors.iter().map(|e| format!("{e:?}")).collect();
    (seen.take(), errors)
}

#[test]
fn stops_where_an_error_is_raised() {
    const MAIN: &str =
        "function process(self, dt)\n  local n = 7\n  local a = nil\n  a.b = n\nend\n";
    let (seen, errors) = errors_at(MAIN, "", true);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("scripts/main.luau:4 n=7 "), "{seen:?}");
    assert!(seen[0].contains("nil"), "{seen:?}");
    // The same error is told as without it.
    let (none, plain) = errors_at(MAIN, "", false);
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors, plain);
}

#[test]
fn stops_at_an_error_a_script_catches() {
    const MAIN: &str = "function process(self, dt)\n  local ok, e = pcall(function(n)\n    error(\"no \" .. n)\n  end, 3)\n  self.said = e\n  assert(not ok)\nend\n";
    let (seen, errors) = errors_at(MAIN, "", true);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("scripts/main.luau:3 n=3 "), "{seen:?}");
    assert!(seen[0].ends_with("no 3"), "{seen:?}");
    assert!(errors.is_empty(), "{errors:?}");
}

/// Once, where it is raised, not again in each script it goes up through.
#[test]
fn an_error_in_a_module_stops_once_in_the_module() {
    const MAIN: &str = "local util = require(\"scripts/util\")\nfunction process(self, dt)\n  local n = 1\n  util.go(n)\nend\n";
    const UTIL: &str = "local M = {}\nfunction M.go(n)\n  error(\"broken\")\nend\nreturn M\n";
    let (seen, _) = errors_at(MAIN, UTIL, true);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("scripts/util.luau:3 n=1"), "{seen:?}");
    const LOAD: &str = "local n = 5\nerror(\"broken\")\nreturn {}\n";
    let (seen, _) = errors_at(MAIN, LOAD, true);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("scripts/util.luau:2 n=5"), "{seen:?}");
}
