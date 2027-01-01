//! ADR-163 against the real player: a game in a window, and one waiting
//! on a socket, stop at a breakpoint and go on. They open windows and
//! need `cargo build -p ember-player`, so they are run by hand:
//! `cargo test -p ember-editor --test it debug_window -- --ignored`.

use ember_editor::play_window::{PlayWindow, player_in};
use ember_script::debug::wire::{FromGame, ToGame};
use ember_script::debug::{Breakpoint, Resume};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SCRIPT: &str = "local count = 0\nfunction ready(self)\n  count = 1\nend\nfunction process(self, dt)\n  local twice = count * 2\n  count += 1\nend\n";

fn game(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ember-debug-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("game.eproject"),
        format!(
            r#"(format: 1, name: "Debug", slug: "{name}", window: (width: 320, height: 180), main_scene: "main.escene")"#
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("main.escene"),
        r#"(format: 1, uid: "uid://main", nodes: [(name: "Root", class: "Node2D", script: "scripts/main.luau")])"#,
    )
    .unwrap();
    std::fs::write(dir.join("scripts/main.luau"), SCRIPT).unwrap();
    dir
}

/// The built player: `EMBER_PLAYER_DIR`, else the nearest folder above
/// this test that has it.
fn player() -> PathBuf {
    if let Some(dir) = std::env::var_os("EMBER_PLAYER_DIR") {
        return player_in(dir.as_ref());
    }
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .map(player_in)
        .find(|player| player.is_file())
        .expect("cargo build -p ember-player, or set EMBER_PLAYER_DIR")
}

fn breakpoints(line: u32) -> BTreeMap<String, Vec<Breakpoint>> {
    let at = Breakpoint {
        line,
        condition: None,
    };
    BTreeMap::from([("scripts/main.luau".to_string(), vec![at])])
}

fn stopped(window: &mut PlayWindow) -> u32 {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        for said in window.take_debug() {
            if let FromGame::Stopped { frames, .. } = said {
                return frames[0].line;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never stopped: {:?}", window.take_output());
}

#[test]
#[ignore = "opens a window"]
fn a_game_in_a_window_stops_and_goes_on() {
    let dir = game("window");
    let mut window =
        PlayWindow::start_debugged(&player(), &dir, None, &breakpoints(3), false).unwrap();
    assert_eq!(stopped(&mut window), 3, "ready stops");
    assert_eq!(window.eval(0, "count").unwrap().value.value, "0");
    window.tell(&ToGame::Breakpoints {
        path: "scripts/main.luau".into(),
        list: breakpoints(7).remove("scripts/main.luau").unwrap(),
    });
    window.tell(&ToGame::Go(Resume::Continue));
    assert_eq!(stopped(&mut window), 7);
    assert_eq!(window.eval(0, "twice").unwrap().value.value, "2");
    window.tell(&ToGame::Go(Resume::Continue));
    assert_eq!(stopped(&mut window), 7, "the next frame");
    assert_eq!(window.eval(0, "count").unwrap().value.value, "2");
    window.stop();
}

fn waiting(dir: &PathBuf) -> (Child, String, String) {
    let mut child = Command::new(player())
        .arg(dir)
        .args(["--debug", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    // `ember: waiting for a debugger on <address>, token <token>`
    let rest = line.trim().split(" on ").nth(1).expect(&line);
    let (address, token) = rest.split_once(", token ").expect(&line);
    (child, address.into(), token.into())
}

#[test]
#[ignore = "opens a window"]
fn a_game_waiting_on_a_socket_takes_only_its_token() {
    let dir = game("socket");
    let (mut child, address, token) = waiting(&dir);
    // A wrong token is refused: the connection closes, unanswered.
    let mut wrong = std::net::TcpStream::connect(&address).unwrap();
    writeln!(wrong, "{}", ToGame::Token("guess".into()).line()).unwrap();
    let mut line = String::new();
    assert_eq!(BufReader::new(wrong).read_line(&mut line).unwrap(), 0);

    let mut right = std::net::TcpStream::connect(&address).unwrap();
    let say = |m: ToGame| writeln!(right.try_clone().unwrap(), "{}", m.line()).unwrap();
    let mut heard = BufReader::new(right.try_clone().unwrap()).lines();
    say(ToGame::Token(token));
    say(ToGame::Breakpoints {
        path: "scripts/main.luau".into(),
        list: breakpoints(3).remove("scripts/main.luau").unwrap(),
    });
    say(ToGame::Go(Resume::Continue));
    let said = FromGame::read(&heard.next().unwrap().unwrap()).unwrap();
    assert!(
        matches!(&said, FromGame::Stopped { frames, .. } if frames[0].line == 3),
        "{said:?}"
    );
    let _ = right.flush();
    child.kill().unwrap();
    child.wait().unwrap();
}

/// A message as the protocol frames it.
fn framed(m: serde_json::Value) -> String {
    let body = m.to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

/// Read until `wanted` is found among the adapter's messages.
fn until(out: &mut impl BufRead, wanted: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    loop {
        let mut header = String::new();
        assert!(out.read_line(&mut header).unwrap() > 0, "the adapter left");
        let length: usize = header.trim().rsplit(' ').next().unwrap().parse().unwrap();
        out.read_line(&mut header).unwrap();
        let mut body = vec![0; length];
        std::io::Read::read_exact(out, &mut body).unwrap();
        let message: serde_json::Value = serde_json::from_slice(&body).unwrap();
        if wanted(&message) {
            return message;
        }
    }
}

#[test]
#[ignore = "opens a window"]
fn the_debug_adapter_stops_the_same_breakpoint() {
    use serde_json::json;
    let dir = game("adapter");
    let mut child = Command::new(env!("CARGO_BIN_EXE_ember-editor"))
        .arg("debug-adapter")
        .arg(&dir)
        .env("EMBER_PLAYER_DIR", player().parent().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let script = dir.join("scripts/main.luau");
    let mut seq = 0;
    let mut ask = |command: &str, arguments: serde_json::Value| {
        seq += 1;
        let m =
            json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments });
        write!(input, "{}", framed(m)).unwrap();
        input.flush().unwrap();
    };
    ask("initialize", json!({}));
    ask("launch", json!({}));
    ask(
        "setBreakpoints",
        json!({ "source": { "path": script }, "breakpoints": [{ "line": 7, "condition": "count == 3" }] }),
    );
    ask("configurationDone", json!({}));
    let stopped = until(&mut out, |m| m["event"] == "stopped");
    assert_eq!(stopped["body"]["reason"], "breakpoint", "{stopped}");
    ask("stackTrace", json!({ "threadId": 1 }));
    let stack = until(&mut out, |m| m["command"] == "stackTrace");
    assert_eq!(stack["body"]["stackFrames"][0]["line"], 7, "{stack}");
    ask("scopes", json!({ "frameId": 0 }));
    let scopes = until(&mut out, |m| m["command"] == "scopes");
    let locals = scopes["body"]["scopes"][0]["variablesReference"].clone();
    ask("variables", json!({ "variablesReference": locals }));
    let variables = until(&mut out, |m| m["command"] == "variables");
    assert!(
        variables["body"]["variables"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "twice" && v["value"] == "6"),
        "{variables}"
    );
    ask(
        "evaluate",
        json!({ "expression": "count * 10", "frameId": 0 }),
    );
    let value = until(&mut out, |m| m["command"] == "evaluate");
    assert_eq!(value["body"]["result"], "30", "{value}");
    ask("next", json!({ "threadId": 1 }));
    let stepped = until(&mut out, |m| m["event"] == "stopped");
    assert_eq!(stepped["body"]["reason"], "step", "{stepped}");
    ask("disconnect", json!({}));
    until(&mut out, |m| m["event"] == "terminated");
    assert!(child.wait().unwrap().success());
}
