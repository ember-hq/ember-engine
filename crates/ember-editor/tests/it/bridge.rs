//! D6 (ADR-103), headless: the editor bridge. The window is a
//! `SceneLoop` on mock servers stepped by this thread; MCP requests go
//! through `ember_editor::mcp::Server` on another thread, over a real
//! loopback connection, as `ember-editor mcp` sends them.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::{EditorApp, EditorCommand, MenuBar, build_app_tree, panel};
use ember_editor::bridge::{self, MAX_FAILURES, PROTOCOL, SessionAt};
use ember_editor::mcp::{self, Connect, Server};
use ember_editor::play::OutputLine;
use ember_input::{Input, InputSink};
use ember_scene::SceneLoop;
use ember_servers::{MockAudio, MockRenderer};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

type Editor = SceneLoop<MockRenderer, MockAudio>;

const PROJECT: &str = r#"(
    format: 1,
    name: "Bridge",
    slug: "bridge",
    window: (width: 320, height: 180),
    main_scene: "main.escene",
)"#;

const MAIN: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/main.luau"),
    (name: "Player", class: "Sprite", parent: ".", properties: { "position": Vec2(40.0, 200.0) }),
    (name: "Room", class: "Node2D", parent: "."),
    (name: "Shelves", class: "Node2D", parent: "Room"),
])"#;

const SCRIPT: &str =
    "export = { lives = 3 }\nfunction ready(self)\n  print(\"hello from the game\")\nend\n";

fn temp(what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-bridge-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn project() -> PathBuf {
    let dir = temp("game");
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("game.eproject"), PROJECT).unwrap();
    std::fs::write(dir.join("main.escene"), MAIN).unwrap();
    std::fs::write(dir.join("scripts/main.luau"), SCRIPT).unwrap();
    dir
}

/// An editor on the test game; its bridge writes session files in
/// `sessions` (not the user's config folder).
fn editor(sessions: &Path) -> Editor {
    let dir = project();
    let doc = Document::open_with(
        dir.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut app = EditorApp::new(doc).with_project(dir, "Bridge".into());
    app.bridge.at = Some(SessionAt::In(sessions.to_path_buf()));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    e
}

fn step(e: &mut Editor) {
    e.set_input(Input::default());
    e.process(1.0 / 60.0);
    e.draw();
}

fn settle(e: &mut Editor) {
    for _ in 0..3 {
        step(e);
    }
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn bridge_on(e: &mut Editor) {
    app_mut(e).request(EditorCommand::ToggleBridge);
    settle(e);
    assert!(app(e).bridge.is_on(), "{}", app(e).status);
}

/// Run `server` on `lines` on another thread while the editor runs
/// frames here, as the window does; the answers, one per line.
fn talk(e: &mut Editor, server: Server, lines: Vec<Value>) -> (Server, Vec<Option<Value>>) {
    let worker = std::thread::spawn(move || {
        let mut server = server;
        let answers: Vec<Option<Value>> = lines
            .iter()
            .map(|l| {
                server
                    .handle(&l.to_string())
                    .map(|a| serde_json::from_str(&a).expect("an answer is JSON"))
            })
            .collect();
        (server, answers)
    });
    while !worker.is_finished() {
        step(e);
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(e);
    worker.join().unwrap()
}

fn call(name: &str, args: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } })
}

/// One tool call on a server that has said `initialize` as `client`.
fn tool(e: &mut Editor, sessions: &Path, name: &str, args: Value) -> Value {
    let server = Server::new(Connect::Sessions(sessions.to_path_buf()));
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test-client", "version": "1" } } });
    let (_, answers) = talk(e, server, vec![hello, call(name, args)]);
    answers[1].clone().unwrap()["result"].clone()
}

/// The JSON text of a tool result.
fn text(result: &Value) -> Value {
    let t = result["content"][0]["text"].as_str().expect("text content");
    serde_json::from_str(t).unwrap_or_else(|_| json!(t))
}

fn output(e: &Editor) -> Vec<String> {
    app(e).output.iter().map(|l| l.text().to_string()).collect()
}

#[test]
fn the_bridge_is_off_by_default_and_a_call_says_how_to_turn_it_on() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    assert!(!app(&e).bridge.is_on());
    assert!(
        bridge::read_sessions(&sessions).is_empty(),
        "no session file"
    );
    let menu = panel::<MenuBar>(&e.tree).unwrap().clone();
    assert!(!e.tree.get(menu.bridge).unwrap().visible(), "no chip");

    // The MCP server starts and lists its tools with no editor reachable.
    let server = Server::new(Connect::Sessions(sessions.clone()));
    let lines = vec![
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "c", "version": "1" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        call("editor_status", json!({})),
    ];
    let (_, answers) = talk(&mut e, server, lines);
    assert!(answers[1].is_none(), "a notification is not answered");
    assert!(answers[2].as_ref().unwrap()["result"]["tools"].is_array());
    let result = &answers[3].as_ref().unwrap()["result"];
    assert_eq!(result["isError"], true);
    let says = result["content"][0]["text"].as_str().unwrap();
    assert!(says.contains("Run > Editor Bridge (MCP)"), "{says}");
}

#[test]
fn mcp_answers_both_eras_of_the_protocol() {
    let mut s = Server::new(Connect::Sessions(temp("none")));
    let ask = |s: &mut Server, v: Value| -> Value {
        serde_json::from_str(&s.handle(&v.to_string()).expect("an answer")).unwrap()
    };
    // Legacy: initialize echoes a version it speaks, else its newest.
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }),
    );
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r["result"]["serverInfo"]["name"], "ember-editor");
    assert!(r["result"]["capabilities"]["tools"].is_object());
    assert!(r["result"].get("resultType").is_none());
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } }),
    );
    assert_eq!(r["result"]["protocolVersion"], mcp::LEGACY[0]);
    // Modern: per-request _meta, server/discover, resultType.
    let meta = json!({ "io.modelcontextprotocol/protocolVersion": mcp::MODERN,
        "io.modelcontextprotocol/clientInfo": { "name": "modern", "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {} });
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": { "_meta": meta } }),
    );
    assert_eq!(r["id"], "d");
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(r["result"]["supportedVersions"][0], mcp::MODERN);
    assert!(
        r["result"]["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!("2025-11-25"))
    );
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": { "_meta": meta } }),
    );
    assert_eq!(r["result"]["resultType"], "complete");
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list", "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "2030-01-01" } } }),
    );
    assert_eq!(r["error"]["code"], mcp::UNSUPPORTED_VERSION);
    assert_eq!(r["error"]["data"]["requested"], "2030-01-01");
    // Errors.
    let r: Value = serde_json::from_str(&s.handle("{not json").unwrap()).unwrap();
    assert_eq!(r["error"]["code"], -32700);
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
    );
    assert_eq!(r["error"]["code"], -32601);
    let r = ask(&mut s, call("no_such_tool", json!({})));
    assert_eq!(r["error"]["code"], -32602);
    let r = ask(
        &mut s,
        json!({ "jsonrpc": "2.0", "id": 6, "method": "ping" }),
    );
    assert_eq!(r["result"], json!({}));
}

#[test]
fn the_tools_are_described_and_none_reaches_a_shell_or_a_file() {
    let tools = mcp::tool_list();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "editor_status",
            "scene_tree",
            "inspect_node",
            "get_selection",
            "select_nodes",
            "run_luau",
            "viewport_picture",
            "read_output",
            "play_game",
            "stop_game",
            "start_task",
            "review_changes",
            "check_scripts",
            "find_path",
            "find_in_project",
            "replace_in_project",
            "set_breakpoints",
            "debug_state",
            "debug_step",
            "debug_eval",
            "save_replay",
            "open_replay",
            "seek",
            "pause_game",
            "play_frames",
            "test_game",
            "game_console",
            "measure_game",
            "undo",
            "redo",
            "skeleton_change",
            "animation_read",
            "animation_change",
            "sound_read",
            "sound_change"
        ]
    );
    for t in &tools {
        let d = t["description"].as_str().unwrap();
        assert!(d.len() > 120, "{} is described: {d}", t["name"]);
        assert_eq!(t["inputSchema"]["type"], "object");
        let n = t["name"].as_str().unwrap();
        assert!(!n.contains("shell") && !n.contains("file") && !n.contains("exec"));
    }
    // run_luau lists the whole `editor` table.
    let luau = tools.iter().find(|t| t["name"] == "run_luau").unwrap();
    for (name, _, _) in ember_script::editor::ENTRIES {
        assert!(
            luau["description"]
                .as_str()
                .unwrap()
                .contains(&format!("editor.{name}")),
            "{name}"
        );
    }
    // The ops the editor takes: no shell, no file, no script by name.
    for op in bridge::OPS {
        assert!(!["shell", "file", "exec", "run_file"].contains(op));
    }
}

/// A raw connection: the greeting with `token`, and the first answer.
fn greet(port: u16, line: &str) -> (TcpStream, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    writeln!(s, "{line}").unwrap();
    let mut answer = String::new();
    BufReader::new(s.try_clone().unwrap())
        .read_line(&mut answer)
        .unwrap();
    (s, serde_json::from_str(&answer).unwrap_or(Value::Null))
}

#[test]
fn turned_on_it_listens_on_loopback_with_a_token_in_a_private_file() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let (port, token, addr) = {
        let b = app(&e).bridge.bridge.as_ref().unwrap();
        (b.port, b.token.clone(), b.addr)
    };
    assert!(addr.ip().is_loopback(), "{addr}");
    let found = bridge::read_sessions(&sessions);
    assert_eq!(found.len(), 1);
    let (file, session) = &found[0];
    assert_eq!(
        (session.port, session.token.as_str()),
        (port, token.as_str())
    );
    assert_eq!(session.game.as_deref(), Some("Bridge"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only the user reads it");
        let dir = std::fs::metadata(&sessions).unwrap().permissions().mode();
        assert_eq!(dir & 0o777, 0o700);
    }
    // The token is on screen: the chip and Output.
    let menu = panel::<MenuBar>(&e.tree).unwrap().clone();
    assert!(e.tree.get(menu.bridge).unwrap().visible());
    let chip = e
        .tree
        .get(menu.bridge)
        .unwrap()
        .get_property("text")
        .unwrap();
    assert!(
        matches!(&chip, Variant::String(t) if t.contains(&token)),
        "{chip:?}"
    );
    assert!(output(&e).iter().any(|l| l.contains(&token)));

    // Wrong, missing, and not-a-bridge greetings are refused.
    let wrong = json!({ "bridge": PROTOCOL, "token": "AAAAA-AAAAA-AAAAA-AAAAA", "client": "x" });
    let (_, answer) = greet(port, &wrong.to_string());
    assert_eq!(answer["ok"], false);
    let (_, answer) = greet(
        port,
        &json!({ "bridge": PROTOCOL, "client": "x" }).to_string(),
    );
    assert_eq!(answer["ok"], false);
    let (_, answer) = greet(port, "GET / HTTP/1.1");
    assert_eq!(answer["ok"], false);
    settle(&mut e);
    assert!(app(&e).bridge.is_on(), "three failures are not enough");
    assert!(
        output(&e)
            .iter()
            .any(|l| l.contains("refused a client with a wrong token"))
    );

    // The right one, written as the user might paste it.
    let right = json!({ "bridge": PROTOCOL, "token": token.to_lowercase(), "client": "raw" });
    let (mut s, answer) = greet(port, &right.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["game"], "Bridge");
    // An op the bridge does not have (a shell) is refused by name.
    writeln!(
        s,
        "{}",
        json!({ "id": 1, "op": "shell", "args": { "cmd": "ls" } })
    )
    .unwrap();
    let mut line = String::new();
    BufReader::new(s.try_clone().unwrap())
        .read_line(&mut line)
        .unwrap();
    let answer: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["ok"], false);
    assert!(answer["error"].as_str().unwrap().contains("unknown op"));
    drop(s);

    // A wrong token given by hand: the tool says the editor refused.
    let server = Server::new(Connect::Given {
        port,
        token: "WRONG".into(),
    });
    let (_, answers) = talk(&mut e, server, vec![call("editor_status", json!({}))]);
    let result = &answers[0].as_ref().unwrap()["result"];
    assert_eq!(result["isError"], true);
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("refused")
    );

    // Turned off: the file goes and nothing listens.
    app_mut(&mut e).request(EditorCommand::ToggleBridge);
    settle(&mut e);
    assert!(!app(&e).bridge.is_on());
    assert!(!file.exists());
    assert!(!e.tree.get(menu.bridge).unwrap().visible());
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn five_wrong_tokens_turn_the_bridge_off() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let port = app(&e).bridge.bridge.as_ref().unwrap().port;
    for _ in 0..MAX_FAILURES {
        let wrong = json!({ "bridge": PROTOCOL, "token": "nope", "client": "x" });
        let _ = greet(port, &wrong.to_string());
    }
    settle(&mut e);
    assert!(!app(&e).bridge.is_on());
    assert!(output(&e).iter().any(|l| l.contains("wrong token")));
    assert!(bridge::read_sessions(&sessions).is_empty());
}

#[test]
fn a_luau_call_is_one_undo_step_and_a_line_in_output() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let steps = app(&e).doc.undo_stack().len();
    let code = "local a = editor.add(\"Sprite\", { name = \"Bone\", position = vec2(10, 20) })\n\
                editor.add(\"Node2D\", { name = \"Den\", parent = \"Room\" })\n\
                editor.set(\"Player\", \"position\", vec2(1, 2))\n\
                print(a)\n\
                return #editor.nodes()";
    let result = tool(&mut e, &sessions, "run_luau", json!({ "code": code }));
    assert_eq!(result["isError"], false, "{result}");
    let r = text(&result);
    assert_eq!(r["undo_step"], true);
    assert_eq!(r["printed"], json!(["Bone"]));
    assert_eq!(r["value"], "6");
    assert_eq!(r["unsaved"], true);
    let doc = &app(&e).doc;
    assert!(doc.find("Bone").is_some() && doc.find("Room/Den").is_some());
    assert_eq!(doc.undo_stack().len(), steps + 1, "one step for the call");
    assert!(
        output(&e)
            .iter()
            .any(|l| l.contains("Bridge · test-client: Luau") && l.contains("one undo step")),
        "{:?}",
        output(&e)
    );
    // Cmd+Z, as the user presses it, takes the whole call back.
    app_mut(&mut e).request(EditorCommand::Undo);
    settle(&mut e);
    let doc = &app(&e).doc;
    assert!(doc.find("Bone").is_none() && doc.find("Room/Den").is_none());
    assert_eq!(
        doc.tree()
            .get(doc.find("Player").unwrap())
            .unwrap()
            .get_property("position"),
        Some(Variant::Vec2(glam::Vec2::new(40.0, 200.0)))
    );
    // And the redo tool brings it back.
    let r = text(&tool(&mut e, &sessions, "redo", json!({})));
    assert_eq!(r["done"], true);
    assert!(app(&e).doc.find("Bone").is_some());

    // A failing call is a tool error; what it did before stays, as one step.
    let steps = app(&e).doc.undo_stack().len();
    let result = tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": "editor.add(\"Node2D\", { name = \"Kept\" })\neditor.set(\"Nobody\", \"position\", vec2(0, 0))" }),
    );
    assert_eq!(result["isError"], true);
    let r = text(&result);
    assert!(r["error"].as_str().unwrap().contains("Nobody"), "{r}");
    assert_eq!(r["undo_step"], true);
    assert!(app(&e).doc.find("Kept").is_some());
    assert_eq!(app(&e).doc.undo_stack().len(), steps + 1);
    let r = text(&tool(&mut e, &sessions, "undo", json!({})));
    assert_eq!(r["done"], true);
    assert!(app(&e).doc.find("Kept").is_none());

    // Reading changes nothing.
    let steps = app(&e).doc.undo_stack().len();
    let r = text(&tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": "editor.get(\"Player\", \"position\")" }),
    ));
    assert_eq!(r["value"], "vec2(1, 2)");
    assert_eq!(r["undo_step"], false);
    assert_eq!(app(&e).doc.undo_stack().len(), steps);
    // Nothing was saved.
    let on_disk = std::fs::read_to_string(app(&e).doc.path().unwrap()).unwrap();
    assert!(!on_disk.contains("Bone"));
}

#[test]
fn the_tree_the_selection_and_a_node_are_read_and_set() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let status = text(&tool(&mut e, &sessions, "editor_status", json!({})));
    assert_eq!(status["game"], "Bridge");
    assert_eq!(status["scene"], "main.escene");
    assert_eq!(status["playing"], false);
    assert_eq!(status["nodes"], 4);

    let tree = text(&tool(&mut e, &sessions, "scene_tree", json!({})));
    let paths: Vec<&str> = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, [".", "Player", "Room", "Room/Shelves"]);
    assert_eq!(tree["nodes"][0]["script"], "scripts/main.luau");
    assert!(tree["nodes"][1].get("properties").is_none());
    let room = text(&tool(
        &mut e,
        &sessions,
        "scene_tree",
        json!({ "under": "Room", "properties": true }),
    ));
    assert_eq!(room["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(room["nodes"][1]["depth"], 1);
    assert!(room["nodes"][0]["properties"]["position"].is_string());

    let player = text(&tool(
        &mut e,
        &sessions,
        "inspect_node",
        json!({ "path": "Player" }),
    ));
    assert_eq!(player["class"], "Sprite");
    assert_eq!(player["properties"]["position"], "vec2(40, 200)");
    let bad = tool(
        &mut e,
        &sessions,
        "inspect_node",
        json!({ "path": "Nobody" }),
    );
    assert_eq!(bad["isError"], true);

    let r = text(&tool(
        &mut e,
        &sessions,
        "select_nodes",
        json!({ "paths": ["Room/Shelves", "Player"] }),
    ));
    assert_eq!(r["selection"], json!(["Room/Shelves", "Player"]));
    let shelves = app(&e).doc.find("Room/Shelves");
    assert_eq!(app(&e).selected, shelves);
    let r = text(&tool(&mut e, &sessions, "get_selection", json!({})));
    assert_eq!(r["selection"], json!(["Room/Shelves", "Player"]));
    assert!(
        output(&e)
            .iter()
            .any(|l| l.contains("selected Room/Shelves, Player"))
    );
    let r = text(&tool(
        &mut e,
        &sessions,
        "select_nodes",
        json!({ "paths": [] }),
    ));
    assert_eq!(r["selection"], json!([]));
    assert_eq!(app(&e).selected, None);
}

#[test]
fn the_viewport_comes_back_as_a_png() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let result = tool(
        &mut e,
        &sessions,
        "viewport_picture",
        json!({ "max_side": 256 }),
    );
    let image = &result["content"][0];
    assert_eq!(image["type"], "image", "{result}");
    assert_eq!(image["mimeType"], "image/png");
    // A PNG's signature, in base64.
    assert!(image["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    let says = result["content"][1]["text"].as_str().unwrap();
    assert!(says.contains("edit view of main.escene"), "{says}");
    let preview = app(&e).layout.preview();
    let factor = (preview.w.max(preview.h) / 256.0).ceil() as u32;
    assert!(
        says.starts_with(&format!("{}×", preview.w as u32 / factor)),
        "{says}"
    );
}

#[test]
fn play_the_console_and_stop_through_the_bridge() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let no = tool(
        &mut e,
        &sessions,
        "game_console",
        json!({ "code": "1 + 1" }),
    );
    assert_eq!(no["isError"], true);

    let status = text(&tool(
        &mut e,
        &sessions,
        "play_game",
        json!({ "scene": "current" }),
    ));
    assert_eq!(status["playing"], true, "{status}");
    assert!(app(&e).is_playing());
    let lines = text(&tool(
        &mut e,
        &sessions,
        "read_output",
        json!({ "last": 10 }),
    ));
    assert!(
        lines["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["kind"] == "print" && l["text"] == "hello from the game"),
        "{lines}"
    );

    // Editing is off while playing.
    let refused = tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": "editor.remove(\"Player\")" }),
    );
    assert_eq!(refused["isError"], true);
    assert!(app(&e).doc.find("Player").is_some());

    let r = text(&tool(
        &mut e,
        &sessions,
        "game_console",
        json!({ "code": "root.lives + 1" }),
    ));
    assert_eq!(r["value"], "4", "{r}");
    assert!(
        app(&e)
            .console
            .lines
            .iter()
            .any(|l| l.text() == "root.lives + 1")
    );

    let picture = tool(&mut e, &sessions, "viewport_picture", json!({}));
    assert!(
        picture["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("running game")
    );

    // One picture from elsewhere, with the shapes: then as it was.
    let look = json!({ "shapes": true, "camera": { "x": 500, "y": 40, "zoom": 2 } });
    let picture = tool(&mut e, &sessions, "viewport_picture", look.clone());
    assert_eq!(picture["content"][0]["type"], "image", "{picture}");
    for _ in 0..2 {
        e.process(1.0 / 60.0);
        e.draw();
    }
    assert!(app(&e).free_camera().is_none() && !app(&e).shows_shapes());

    let status = text(&tool(&mut e, &sessions, "stop_game", json!({})));
    assert_eq!(status["playing"], false);
    assert!(!app(&e).is_playing());
    assert!(matches!(app(&e).output.last(), Some(OutputLine::Info(t)) if t.contains("Stop")));
    let no = tool(&mut e, &sessions, "viewport_picture", look);
    assert_eq!(no["isError"], true, "nothing plays");
}

#[test]
fn the_front_end_prefers_the_editor_of_its_own_folder() {
    // Two sessions in one folder: neither listens, so the error says the
    // bridge is off, and the stale files are left alone.
    let sessions = temp("sessions");
    for (pid, started) in [(1, 10), (2, 20)] {
        let s = bridge::SessionFile {
            protocol: PROTOCOL.into(),
            port: 1,
            token: "T".into(),
            pid,
            project: None,
            game: None,
            started,
        };
        std::fs::write(
            sessions.join(format!("{pid}.json")),
            serde_json::to_string(&s).unwrap(),
        )
        .unwrap();
    }
    let found = bridge::read_sessions(&sessions);
    assert_eq!(found.iter().map(|(_, s)| s.pid).collect::<Vec<_>>(), [2, 1]);
    let mut s = Server::new(Connect::Sessions(sessions.clone()));
    let r: Value = serde_json::from_str(
        &s.handle(&call("editor_status", json!({})).to_string())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(r["result"]["isError"], true);
    assert_eq!(bridge::read_sessions(&sessions).len(), 2);
}

#[test]
fn mcp_is_a_command_that_takes_no_token_on_the_command_line() {
    use ember_editor::cli::Command;
    let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    assert_eq!(Command::parse(&args("mcp")), Some(Ok(Command::Mcp)));
    assert!(matches!(
        Command::parse(&args("mcp --token ABC")),
        Some(Err(e)) if e.contains("EMBER_BRIDGE_TOKEN")
    ));
}

/// The editor answers `measure_game`: with no game open it says so,
/// not that it does not know the op.
#[test]
fn measure_game_reaches_the_editor() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    app_mut(&mut e).project = None;
    let r = tool(&mut e, &sessions, "measure_game", json!({}));
    assert_eq!(r["isError"], true);
    let said = r["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("no game is open"), "{said}");
}

#[test]
fn the_animation_tools_change_a_file_and_read_it_back() {
    let sessions = temp("anim-sessions");
    let mut e = editor(&sessions);
    app_mut(&mut e).request(EditorCommand::ToggleBridge);
    settle(&mut e);
    let f = "anims/bone.eanim";
    for args in [
        json!({ "file": f, "op": "set", "name": "hop", "repeat": "Loop" }),
        json!({ "file": f, "op": "set_key", "name": "hop", "at": 0.5,
                "node": "Bone", "property": "position", "value": [1, 2], "ease": "Hold" }),
    ] {
        let r = tool(&mut e, &sessions, "animation_change", args);
        assert_ne!(r["isError"], true, "{r}");
    }
    let r = text(&tool(
        &mut e,
        &sessions,
        "animation_read",
        json!({ "file": f }),
    ));
    assert_eq!(r["hop"]["repeat"], "Loop");
    assert_eq!(r["hop"]["tracks"][0]["keys"][0]["value"], json!([1.0, 2.0]));
    let r = tool(
        &mut e,
        &sessions,
        "animation_change",
        json!({ "file": f, "op": "read", "name": "hop" }),
    );
    assert_eq!(r["isError"], true, "{r}");
    let machine = json!({ "file": f, "op": "set_machine", "name": "m", "start": "a",
        "states": { "a": "hop" },
        "transitions": [{ "from": "*", "to": "a", "when": [["go"]] }] });
    let r = tool(&mut e, &sessions, "animation_change", machine);
    assert_ne!(r["isError"], true, "{r}");
    let args = json!({ "file": f, "machines": true });
    let r = text(&tool(&mut e, &sessions, "animation_read", args));
    assert_eq!(r["m"]["states"]["a"]["animation"], "hop");
    assert_eq!(r["m"]["transitions"][0]["when"][0][0], "go");
}

#[test]
fn a_character_is_rigged_with_the_skeleton_tool() {
    let sessions = temp("rig-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = app(&e).doc.path().unwrap().parent().unwrap().to_path_buf();
    let file = std::fs::File::create(dir.join("strip.png")).unwrap();
    let mut png = png::Encoder::new(file, 80, 16);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()
        .unwrap()
        .write_image_data(&[255; 80 * 16 * 4])
        .unwrap();
    let code = r#"
        editor.add("Skeleton2D", { name = "Hero" })
        editor.add("Bone2D", { parent = "Hero", name = "Arm" })
        editor.add("Sprite", { parent = "Hero", name = "Art" })
        editor.set("Hero/Art", "texture", "strip.png")
    "#;
    let r = text(&tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": code }),
    ));
    assert_eq!(r["error"], Value::Null, "{r}");
    for args in [
        json!({ "op": "save_skin", "node": "Hero", "name": "plain \"one\"" }),
        json!({ "op": "make_mesh", "node": "Hero/Art", "spacing": 8 }),
        json!({ "op": "paint_weight", "node": "Hero/Art", "bone": "Arm",
                "x": 10, "y": 8, "radius": 6, "amount": 1 }),
    ] {
        let r = text(&tool(&mut e, &sessions, "skeleton_change", args));
        assert_eq!(r["error"], Value::Null, "{r}");
    }
    let r = tool(
        &mut e,
        &sessions,
        "skeleton_change",
        json!({ "op": "make_mesh" }),
    );
    assert_eq!(r["isError"], true, "{r}");
}

/// An editor on a copy of the platformer template, its bridge on.
fn platformer(sessions: &Path) -> Editor {
    let dir = temp("platformer");
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/platformer");
    for rel in [
        "game.eproject",
        "actions.ron",
        "uid_registry.ron",
        "scenes/main.escene",
        "scripts/player.luau",
        "tiles/ground.etileset",
    ] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(template.join(rel), dir.join(rel)).unwrap();
    }
    for entry in std::fs::read_dir(template.join("tiles")).unwrap() {
        let from = entry.unwrap().path();
        std::fs::copy(&from, dir.join("tiles").join(from.file_name().unwrap())).unwrap();
    }
    let doc = Document::open_with(
        dir.join("scenes/main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let actions = std::fs::read_to_string(dir.join("actions.ron")).unwrap();
    let actions = ember_input::ActionMap::from_ron(&actions).unwrap();
    let mut app = EditorApp::new(doc)
        .with_project(dir, "Platformer".into())
        .with_action_map(Some(actions));
    app.bridge.at = Some(SessionAt::In(sessions.to_path_buf()));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    bridge_on(&mut e);
    e
}

fn player(e: &mut Editor, sessions: &Path) -> String {
    let code = r#"local p = tree.find("Player").position print(p.x, p.y)"#;
    let r = text(&tool(e, sessions, "game_console", json!({ "code": code })));
    r["printed"].to_string()
}

#[test]
fn an_ai_plays_exact_frames_and_the_same_input_gives_the_same_place() {
    let sessions = temp("frames-sessions");
    let mut e = platformer(&sessions);
    let r = tool(&mut e, &sessions, "play_frames", json!({ "frames": 5 }));
    assert_eq!(r["isError"], true, "not playing yet: {r}");

    let mut runs = Vec::new();
    for _ in 0..2 {
        tool(&mut e, &sessions, "play_game", json!({ "held": true }));
        // Held: editor frames do not move the game.
        for _ in 0..10 {
            step(&mut e);
        }
        let landed = text(&tool(
            &mut e,
            &sessions,
            "play_frames",
            json!({ "frames": 60, "fast": true }),
        ));
        assert_eq!(landed["ran"], 60, "{landed}");
        assert_eq!(landed["step"], 60, "exactly 60 steps: {landed}");
        assert_eq!(landed["held"], true);
        let start = player(&mut e, &sessions);
        let r = tool(
            &mut e,
            &sessions,
            "play_frames",
            json!({ "frames": 30, "input": "1 hold right 20\n5 tap jump" }),
        );
        assert_ne!(r["isError"], true, "{r}");
        let moved = player(&mut e, &sessions);
        assert_ne!(start, moved);
        runs.push((start, moved));
        tool(&mut e, &sessions, "stop_game", json!({}));
    }
    assert_eq!(runs[0], runs[1]);

    let bad = tool(&mut e, &sessions, "play_frames", json!({ "frames": 0 }));
    assert_eq!(bad["isError"], true);
    tool(&mut e, &sessions, "play_game", json!({ "held": true }));
    let bad = tool(
        &mut e,
        &sessions,
        "play_frames",
        json!({ "frames": 5, "input": "1 tap jmup" }),
    );
    assert!(bad["content"][0]["text"].as_str().unwrap().contains("jmup"));

    // The Run menu's Step Ten, and F8, run that many steps.
    app_mut(&mut e).request(EditorCommand::StepGame);
    settle(&mut e);
    let r = text(&tool(
        &mut e,
        &sessions,
        "play_frames",
        json!({ "frames": 1 }),
    ));
    assert_eq!(r["step"], 2, "{r}");
    assert!(output(&e).iter().any(|l| l.contains("Play 1 frames")));
}

#[test]
fn f7_takes_the_game_back_from_an_ai_and_it_is_told() {
    let sessions = temp("f7-sessions");
    let mut e = platformer(&sessions);
    tool(&mut e, &sessions, "play_game", json!({ "held": true }));
    let server = Server::new(Connect::Sessions(sessions.clone()));
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test-client", "version": "1" } } });
    let lines = [hello, call("play_frames", json!({ "frames": 600 }))];
    let worker = std::thread::spawn(move || {
        let mut server = server;
        lines
            .iter()
            .filter_map(|l| server.handle(&l.to_string()))
            .last()
            .unwrap()
    });
    let mut frames = 0;
    while !worker.is_finished() {
        // The user's keys do not reach the game; F7 reaches the editor.
        let mut input = Input::default();
        if app(&e).status.contains("is playing:") {
            frames += 1;
            if frames == 10 {
                input.keys_pressed = vec![ember_input::Key::F7];
            }
        }
        e.set_input(input);
        e.process(1.0 / 60.0);
        e.draw();
        std::thread::sleep(Duration::from_millis(1));
    }
    let answer: Value = serde_json::from_str(&worker.join().unwrap()).unwrap();
    let r = text(&answer["result"]);
    assert_eq!(r["interrupted"], "the user pressed F7", "{r}");
    assert_eq!(r["held"], true);
    assert!(r["ran"].as_u64().unwrap() < 30, "{r}");
}

use ember_ui::prelude::Control as _;

/// The button that reads `text` and is on screen.
fn button(e: &Editor, text: &str) -> Option<ember_scene::NodeId> {
    let mut all = vec![e.tree.root().unwrap()];
    while let Some(id) = all.pop() {
        let node = e.tree.get(id).unwrap().as_any();
        if node
            .downcast_ref::<ember_ui::Panel>()
            .is_some_and(|p| !p.base().visible)
        {
            continue;
        }
        all.extend(e.tree.children(id));
        if node
            .downcast_ref::<ember_ui::Button>()
            .is_some_and(|b| b.base().visible && b.text == text)
        {
            return Some(id);
        }
    }
    None
}

fn click(e: &mut Editor, text: &str) {
    let id = button(e, text).unwrap_or_else(|| panic!("no button {text}: {}", app(e).status));
    let node = e.tree.get(id).unwrap().as_any();
    let r = node.downcast_ref::<ember_ui::Button>().unwrap().rect();
    let pos = glam::Vec2::new(r.x + r.w * 0.5, r.y + r.h * 0.5);
    for down in [true, false] {
        e.set_input(Input {
            mouse_pos: pos,
            mouse_left_pressed: down,
            mouse_left_down: down,
            mouse_left_released: !down,
            ..Input::default()
        });
        e.process(1.0 / 60.0);
        e.draw();
    }
    settle(e);
}

/// What an AI changes in the test game: the scene (saved), a new
/// animation file, and a script written with its own tools.
fn a_task(e: &mut Editor, sessions: &Path) -> PathBuf {
    let dir = app(e).doc.path().unwrap().parent().unwrap().to_path_buf();
    let r = text(&tool(
        e,
        sessions,
        "start_task",
        json!({ "reason": "a second life" }),
    ));
    assert_eq!(r["task"], "a second life", "{r}");
    let code = r#"editor.add("Node2D", { name = "Extra" }) editor.save()"#;
    let r = text(&tool(e, sessions, "run_luau", json!({ "code": code })));
    assert_eq!(r["error"], Value::Null, "{r}");
    let r = tool(
        e,
        sessions,
        "animation_change",
        json!({ "op": "set", "file": "moves.eanim", "name": "bob", "length": 1.0 }),
    );
    assert_ne!(r["isError"], true, "{r}");
    std::fs::write(dir.join("scripts/main.luau"), "export = { lives = 4 }\n").unwrap();
    dir
}

#[test]
fn reject_all_puts_back_what_an_ai_changed_and_restore_brings_it_again() {
    let sessions = temp("review-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = app(&e).doc.path().unwrap().parent().unwrap().to_path_buf();
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).ok();
    let before = [
        read("main.escene"),
        read("scripts/main.luau"),
        read("moves.eanim"),
    ];
    a_task(&mut e, &sessions);
    let after = [
        read("main.escene"),
        read("scripts/main.luau"),
        read("moves.eanim"),
    ];
    assert!(before.iter().zip(&after).all(|(a, b)| a != b));

    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    let files = r["task"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "{r}");
    assert!(
        r.to_string().contains("Root/Extra") || r.to_string().contains("Extra"),
        "{r}"
    );
    let luau = text(&tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": "print(#editor.changes().files)" }),
    ));
    assert!(luau["printed"].to_string().contains('3'), "{luau}");

    click(&mut e, "AI · 3 changes");
    click(&mut e, "Reject all");
    let now = [
        read("main.escene"),
        read("scripts/main.luau"),
        read("moves.eanim"),
    ];
    assert_eq!(now, before);
    assert!(app(&e).doc.find("Extra").is_none(), "the screen too");
    assert!(!app(&e).doc.is_dirty());

    click(&mut e, "Restore");
    let now = [
        read("main.escene"),
        read("scripts/main.luau"),
        read("moves.eanim"),
    ];
    assert_eq!(now, after);
    assert!(app(&e).doc.find("Extra").is_some());
    click(&mut e, "Close");
}

#[test]
fn keep_leaves_the_changes_and_the_ai_is_told() {
    let sessions = temp("keep-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = a_task(&mut e, &sessions);
    tool(&mut e, &sessions, "review_changes", json!({}));
    click(&mut e, "AI · 3 changes");
    click(&mut e, "Keep all");
    assert!(app(&e).doc.find("Extra").is_some());
    assert!(dir.join("moves.eanim").is_file());
    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert_eq!(r["task"], Value::Null, "{r}");
    assert_eq!(r["review"], "the user kept your changes", "{r}");
}

#[test]
fn a_file_the_user_saved_too_survives_reject_all_and_a_read_leaves_no_task() {
    let sessions = temp("yours-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    // Looking is no task.
    tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": "print(editor.scene())" }),
    );
    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert_eq!(r["task"], Value::Null, "{r}");

    let dir = a_task(&mut e, &sessions);
    // The user edits the open scene and saves it.
    let code = r#"editor.add("Node2D", { name = "Mine" })"#;
    tool(&mut e, &sessions, "run_luau", json!({ "code": code }));
    app_mut(&mut e).request(EditorCommand::Save);
    settle(&mut e);
    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert!(r.to_string().contains("\"you_saved\":true"), "{r}");
    let saved = std::fs::read_to_string(dir.join("main.escene")).unwrap();
    click(&mut e, "AI · 3 changes");
    click(&mut e, "Reject all");
    assert_eq!(
        std::fs::read_to_string(dir.join("main.escene")).unwrap(),
        saved
    );
    assert!(!dir.join("moves.eanim").exists());
}

#[test]
fn an_unsaved_change_is_rejected_on_screen_and_the_users_own_unsaved_work_stays() {
    let sessions = temp("unsaved-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    // The user's own, not saved: there before the task.
    let add =
        |name: &str| json!({ "code": format!("editor.add(\"Node2D\", {{ name = \"{name}\" }})") });
    tool(&mut e, &sessions, "run_luau", add("Mine"));
    click(&mut e, "AI · 1 change");
    click(&mut e, "Keep all");
    tool(&mut e, &sessions, "run_luau", add("Theirs"));
    click(&mut e, "AI · 1 change");
    click(&mut e, "Reject all");
    assert!(app(&e).doc.find("Theirs").is_none());
    assert!(app(&e).doc.find("Mine").is_some());
    assert!(app(&e).doc.is_dirty(), "still not saved");
}

/// The user's own node, added by hand while a task runs.
fn by_hand(e: &mut Editor) {
    let root = app(e).doc.root();
    app_mut(e).select(Some(root));
    app_mut(e).request(EditorCommand::Add("Shape2D"));
    settle(e);
    assert!(app(e).doc.find("Shape2D").is_some(), "{}", app(e).status);
}

#[test]
fn reject_all_leaves_the_users_unsaved_work_in_the_scene() {
    let sessions = temp("mixed-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = app(&e).doc.path().unwrap().parent().unwrap().to_path_buf();
    tool(
        &mut e,
        &sessions,
        "start_task",
        json!({ "reason": "a file" }),
    );
    std::fs::write(dir.join("theirs.txt"), "1").unwrap();
    by_hand(&mut e);
    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert!(r.to_string().contains("\"you_saved\":true"), "{r}");
    click(&mut e, "AI · 2 changes");
    click(&mut e, "Reject all");
    assert!(!dir.join("theirs.txt").exists());
    assert!(app(&e).doc.find("Shape2D").is_some());
    assert!(app(&e).doc.can_undo());
}

#[test]
fn restore_keeps_what_the_user_did_since_the_reject() {
    let sessions = temp("since-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = a_task(&mut e, &sessions);
    tool(&mut e, &sessions, "review_changes", json!({}));
    click(&mut e, "AI · 3 changes");
    click(&mut e, "Reject all");
    by_hand(&mut e);
    app_mut(&mut e).request(EditorCommand::Save);
    settle(&mut e);
    std::fs::write(dir.join("scripts/main.luau"), "-- mine\n").unwrap();
    click(&mut e, "Restore");
    assert!(app(&e).doc.find("Shape2D").is_some());
    assert!(app(&e).doc.find("Extra").is_none());
    let luau = std::fs::read_to_string(dir.join("scripts/main.luau")).unwrap();
    assert_eq!(luau, "-- mine\n");
    assert!(dir.join("moves.eanim").is_file(), "the rest is restored");
    assert!(app(&e).status.contains("main.escene"), "{}", app(&e).status);
}

#[test]
fn two_rejects_are_both_restored() {
    let sessions = temp("two-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = a_task(&mut e, &sessions);
    tool(&mut e, &sessions, "review_changes", json!({}));
    click(&mut e, "AI · 3 changes");
    // The one looked at, then the next.
    for _ in 0..3 {
        click(&mut e, "Reject");
    }
    assert!(!dir.join("moves.eanim").exists());
    assert!(app(&e).doc.find("Extra").is_none());
    click(&mut e, "Restore");
    assert!(dir.join("moves.eanim").is_file());
    let luau = std::fs::read_to_string(dir.join("scripts/main.luau")).unwrap();
    assert_eq!(luau, "export = { lives = 4 }\n");
    assert!(app(&e).doc.find("Extra").is_some());
}

#[test]
fn a_scene_opened_during_a_task_is_reviewed_and_put_back_in_place() {
    let sessions = temp("other-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = app(&e).doc.path().unwrap().parent().unwrap().to_path_buf();
    let other = "(format: 1, uid: \"uid://other\", nodes: [(name: \"Other\", class: \"Node2D\")])";
    std::fs::write(dir.join("other.escene"), other).unwrap();
    let code = r#"scene("other.escene") editor.add("Node2D", { name = "New" })"#;
    let r = text(&tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": code }),
    ));
    assert_eq!(r["error"], Value::Null, "{r}");
    settle(&mut e);
    let r = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert!(r.to_string().contains("other.escene"), "{r}");
    click(&mut e, "AI · 1 change");
    click(&mut e, "Reject all");
    assert!(app(&e).doc.path().unwrap().ends_with("other.escene"));
    assert!(app(&e).doc.find("New").is_none());
}

#[test]
fn a_held_game_is_rewound_replayed_saved_and_opened_again() {
    let sessions = temp("replay-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    tool(&mut e, &sessions, "play_game", json!({}));
    for _ in 0..90 {
        step(&mut e);
    }
    tool(&mut e, &sessions, "pause_game", json!({}));
    let player = |e: &Editor| {
        let play = app(e).play_session().unwrap();
        ember_scene::replay::fingerprint(play.tree())
    };
    let run = app(&e).play_session().unwrap().recorded_frames();
    let end = player(&e);
    // Save, then drag the bar back to its start and to its end.
    click(&mut e, "Save replay");
    assert!(
        app(&e).status.starts_with("Saved replays/replay-1"),
        "{}",
        app(&e).status
    );
    let bar = time_bar(&e);
    drag(&mut e, bar.x + 1.0, bar);
    let play = app(&e).play_session().unwrap();
    assert!(play.replay_position().unwrap().0 < 3, "rewound");
    drag(&mut e, bar.x + bar.w - 0.1, bar);
    // A slow machine takes several editor frames to get there.
    for _ in 0..500 {
        let at = app(&e).play_session().and_then(|p| p.replay_position());
        if at == Some((run, run)) {
            break;
        }
        step(&mut e);
    }
    let play = app(&e).play_session().unwrap();
    assert_eq!(play.replay_position(), Some((run, run)));
    assert_eq!(play.replay_differs(), None);
    assert_eq!(player(&e), end, "the same places again");
    // A client saves, seeks in it and opens it again.
    let saved = answer(&mut e, &sessions, "save_replay", json!({ "name": "mine" }));
    assert_eq!(saved["saved"], "replays/mine.ereplay", "{saved}");
    let half = answer(&mut e, &sessions, "seek", json!({ "step": 40 }));
    assert_eq!(half["step"], 40, "{half}");
    let listed = answer(&mut e, &sessions, "open_replay", json!({}));
    assert_eq!(listed["replays"][0], "mine.ereplay", "{listed}");
    let opened = answer(&mut e, &sessions, "open_replay", json!({ "name": "mine" }));
    assert_eq!(opened["frame"], 0, "{opened}");
    let there = answer(&mut e, &sessions, "seek", json!({ "step": 100000 }));
    assert_eq!(there["frame"], run, "{there}");
    assert_eq!(player(&e), end);
    click(&mut e, "Play from here");
    let play = app(&e).play_session().unwrap();
    assert_eq!(play.replay_position(), None);
    assert!(!app(&e).paused);
}

/// An opened replay stepped with F8 prints what the game prints.
#[test]
fn stepping_an_opened_replay_prints() {
    let sessions = temp("replay-steps");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let root = app(&e).files_root().unwrap();
    std::fs::write(
        root.join("scripts/main.luau"),
        "function ready(self)\n  self.n = 0\nend\nfunction process(self, dt)\n  self.n += 1\n  if self.n == 5 then print('five') end\nend\n",
    )
    .unwrap();
    tool(&mut e, &sessions, "play_game", json!({}));
    for _ in 0..30 {
        step(&mut e);
    }
    answer(&mut e, &sessions, "save_replay", json!({ "name": "run" }));
    answer(&mut e, &sessions, "open_replay", json!({ "name": "run" }));
    let fives = |e: &Editor| app(e).output.iter().filter(|l| l.text() == "five").count();
    let before = fives(&e);
    for _ in 0..8 {
        e.set_input(Input {
            keys_pressed: vec![ember_input::Key::F8],
            ..Input::default()
        });
        e.process(1.0 / 60.0);
        e.draw();
        settle(&mut e);
    }
    assert_eq!(fives(&e), before + 1, "{:?}", app(&e).output);
}

fn time_bar(e: &Editor) -> Rect {
    let mut all = vec![e.tree.root().unwrap()];
    while let Some(id) = all.pop() {
        all.extend(e.tree.children(id));
        let node = e.tree.get(id).unwrap().as_any();
        if let Some(bar) = node.downcast_ref::<ember_editor::app::molecules::TimeTrack>() {
            use ember_ui::prelude::Control as _;
            if bar.rect().w > 60.0 {
                return bar.rect();
            }
        }
    }
    panic!("no time bar");
}

/// Press on the bar at `x`, let the editor catch up, and let go.
fn drag(e: &mut Editor, x: f32, bar: Rect) {
    let pos = glam::Vec2::new(x, bar.y + bar.h * 0.5);
    for (pressed, down) in [(true, true), (false, true), (false, false)] {
        e.set_input(Input {
            mouse_pos: pos,
            mouse_left_pressed: pressed,
            mouse_left_down: down,
            mouse_left_released: !down,
            ..Input::default()
        });
        e.process(1.0 / 60.0);
        e.draw();
    }
    settle(e);
}

/// A tool's answer, as the JSON it wrote.
/// ADR-163: a wrong value found with the tools alone, no `print` added.
#[test]
fn a_client_stops_the_game_and_reads_what_is_wrong() {
    let sessions = temp("sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let root = app(&e).files_root().unwrap();
    std::fs::write(
        root.join("scripts/main.luau"),
        "function ready(self)\n  self.hp = 10\nend\nfunction process(self, dt)\n  local hit = self.hp * 2\n  self.hp -= hit\nend\n",
    )
    .unwrap();

    let set = answer(
        &mut e,
        &sessions,
        "set_breakpoints",
        json!({ "path": "scripts/main.luau", "breakpoints": [6] }),
    );
    assert_eq!(
        set["breakpoints"]["scripts/main.luau"][0]["line"], 6,
        "{set}"
    );
    tool(&mut e, &sessions, "play_game", json!({}));
    for _ in 0..3 {
        step(&mut e);
    }
    let state = answer(&mut e, &sessions, "debug_state", json!({}));
    assert_eq!(state["stopped"], true, "{state}");
    assert_eq!(state["stack"][0]["line"], 6);
    assert_eq!(state["stack"][0]["function"], "process");
    let hit = state["stack"][0]["locals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "hit")
        .unwrap();
    assert_eq!(hit["value"], "20", "{state}");
    assert_eq!(state["self"][0]["name"], "hp", "{state}");
    let asked = answer(
        &mut e,
        &sessions,
        "debug_eval",
        json!({ "expression": "self.hp - hit" }),
    );
    assert_eq!(asked["value"], "-10");
    let console = answer(
        &mut e,
        &sessions,
        "game_console",
        json!({ "code": "self.hp" }),
    );
    assert_eq!(console["value"], "10", "{console}");
    let status = answer(&mut e, &sessions, "editor_status", json!({}));
    assert_eq!(status["stopped_at"]["line"], 6, "{status}");
    let refused = tool(&mut e, &sessions, "play_frames", json!({ "frames": 2 }));
    assert_eq!(refused["isError"], true, "{refused}");

    let next = answer(&mut e, &sessions, "debug_step", json!({ "action": "over" }));
    assert_eq!(next["stack"][0]["line"], 7, "{next}");
    let ended = answer(&mut e, &sessions, "debug_step", json!({ "action": "stop" }));
    assert_eq!(ended["playing"], false, "{ended}");

    // Fast frames end at a breakpoint and say so. The game is held while
    // it is set, so however slow the machine, no frame reaches it first.
    let breakpoints = |e: &mut Editor, list: Value| {
        let args = json!({ "path": "scripts/main.luau", "breakpoints": list });
        tool(e, &sessions, "set_breakpoints", args);
    };
    breakpoints(&mut e, json!([]));
    tool(&mut e, &sessions, "play_game", json!({}));
    tool(&mut e, &sessions, "pause_game", json!({}));
    let later = "(function() self.n = (self.n or 0) + 1 return self.n > 12 end)()";
    breakpoints(&mut e, json!([{ "line": 6, "condition": later }]));
    let fast = answer(
        &mut e,
        &sessions,
        "play_frames",
        json!({ "frames": 40, "fast": true }),
    );
    assert!(fast["ran"].as_u64().unwrap() < 40, "{fast}");
    assert!(
        fast["interrupted"].to_string().contains("breakpoint"),
        "{fast}"
    );
    answer(&mut e, &sessions, "debug_step", json!({ "action": "stop" }));

    // An editor script sets them too.
    app_mut(&mut e).run_console(
        "editor.breakpoints(\"scripts/main.luau\", { 5, 6 })",
        &mut MockRenderer::new(),
    );
    assert_eq!(app(&e).breakpoints()["scripts/main.luau"].len(), 2);
}

fn answer(e: &mut Editor, sessions: &Path, name: &str, args: Value) -> Value {
    let reply = tool(e, sessions, name, args);
    let text = reply["content"][0]["text"].as_str().unwrap_or_default();
    serde_json::from_str(text).unwrap_or_else(|_| panic!("{reply}"))
}

// --- Find and replace (ADR-164) ---

/// Two more scripts, one of them open with unsaved work.
fn with_scripts(e: &mut Editor) -> PathBuf {
    let dir = app(e).doc.path().unwrap().parent().unwrap().to_path_buf();
    std::fs::write(dir.join("scripts/a.luau"), "local gold = 1\nprint(gold)\n").unwrap();
    std::fs::write(dir.join("scripts/b.luau"), "return gold\n").unwrap();
    app_mut(e).request(EditorCommand::OpenScriptFile("scripts/b.luau".into()));
    settle(e);
    for (keys, chars) in [
        (vec![], "-- mine gold"),
        (vec![ember_input::Key::Enter], ""),
    ] {
        e.set_input(Input {
            keys_pressed: keys,
            chars_typed: chars.chars().collect(),
            ..Input::default()
        });
        e.process(1.0 / 60.0);
        e.draw();
    }
    settle(e);
    assert_eq!(open_text(e), "-- mine gold\nreturn gold\n");
    dir
}

fn open_text(e: &Editor) -> &str {
    &app(e).scripts[0].text
}

#[test]
fn a_client_finds_then_replaces_then_puts_back() {
    let sessions = temp("replace-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = with_scripts(&mut e);
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    let ask = |e: &mut Editor, name: &str, args: Value| text(&tool(e, &sessions, name, args));

    let r = ask(&mut e, "find_in_project", json!({ "find": "gold" }));
    assert_eq!(r["total"], 4, "{r}");
    assert_eq!(r["files"][0]["path"], "scripts/a.luau");
    let second = json!({ "line": 2, "column": 7, "text": "print(gold)" });
    assert_eq!(r["files"][0]["matches"][1], second, "{r}");
    assert_eq!(r["files"][1]["unsaved"], true, "what is on screen: {r}");

    // First only what it would do, and no task for it.
    let what = json!({ "find": "gold", "replace": "coins", "leave_out": ["scripts/a.luau:1"] });
    let r = ask(&mut e, "replace_in_project", what.clone());
    assert_eq!(
        (&r["applied"], &r["replacements"]),
        (&json!(false), &json!(3))
    );
    assert_eq!(r["files"][0]["matches"][0]["left_out"], true, "{r}");
    assert_eq!(r["files"][0]["matches"][1]["new_text"], "print(coins)");
    assert_eq!(read("scripts/a.luau"), "local gold = 1\nprint(gold)\n");
    let r = ask(&mut e, "review_changes", json!({}));
    assert_eq!(r["task"], Value::Null, "{r}");

    let mut apply = what;
    apply["apply"] = json!(true);
    let r = ask(&mut e, "replace_in_project", apply);
    assert_eq!(r["applied"], true, "{r}");
    assert_eq!(r["not_saved"], json!(["scripts/b.luau"]));
    assert_eq!(read("scripts/a.luau"), "local gold = 1\nprint(coins)\n");
    assert_eq!(
        read("scripts/b.luau"),
        "return gold\n",
        "not saved for them"
    );
    assert_eq!(open_text(&e), "-- mine coins\nreturn coins\n");

    // The user reviews both.
    let r = ask(&mut e, "review_changes", json!({}));
    let files = r["task"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{r}");

    let r = ask(&mut e, "replace_in_project", json!({ "undo": true }));
    let both = json!(["scripts/a.luau", "scripts/b.luau"]);
    assert_eq!(r["put_back"], both, "{r}");
    assert_eq!(read("scripts/a.luau"), "local gold = 1\nprint(gold)\n");
    assert_eq!(open_text(&e), "-- mine gold\nreturn gold\n");
    let r = tool(
        &mut e,
        &sessions,
        "replace_in_project",
        json!({ "undo": true }),
    );
    assert_eq!(r["isError"], true, "{r}");

    for (args, says) in [
        (json!({ "find": "(", "regex": true }), "unclosed group"),
        (json!({ "find": "" }), "`find` is empty"),
        (json!({ "find": "a", "wrong": 1 }), "wrong"),
    ] {
        let r = tool(&mut e, &sessions, "find_in_project", args);
        assert!(r.to_string().contains(says), "{says}: {r}");
    }
}

#[test]
fn a_replacement_in_unsaved_text_is_rejected_and_restored() {
    let sessions = temp("replace-review");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = with_scripts(&mut e);
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    // From a script this time.
    let code = r#"
        local r = editor.replace_in_project("gold", "coins", { whole_word = true, apply = true })
        print(r.replacements, #editor.find_in_project("coins").files)
    "#;
    let r = text(&tool(
        &mut e,
        &sessions,
        "run_luau",
        json!({ "code": code }),
    ));
    assert!(
        r["printed"].to_string().contains("4\\t2") || r["printed"].to_string().contains("4 2"),
        "{r}"
    );
    assert_eq!(open_text(&e), "-- mine coins\nreturn coins\n");
    let asked = text(&tool(&mut e, &sessions, "review_changes", json!({})));
    assert_eq!(
        asked["task"]["files"].as_array().unwrap().len(),
        2,
        "{asked}"
    );

    click(&mut e, "AI · 2 changes");
    click(&mut e, "Reject all");
    assert_eq!(
        open_text(&e),
        "-- mine gold\nreturn gold\n",
        "their own work stays"
    );
    assert_eq!(read("scripts/a.luau"), "local gold = 1\nprint(gold)\n");
    assert_eq!(read("scripts/b.luau"), "return gold\n");
    click(&mut e, "Restore");
    assert_eq!(open_text(&e), "-- mine coins\nreturn coins\n");
    assert_eq!(read("scripts/a.luau"), "local coins = 1\nprint(coins)\n");
    assert_eq!(read("scripts/b.luau"), "return gold\n");
}

#[test]
fn a_client_does_not_replace_while_the_game_plays() {
    let sessions = temp("replace-play");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    tool(&mut e, &sessions, "play_game", json!({}));
    let args = json!({ "find": "hello", "replace": "bye", "apply": true });
    let r = tool(&mut e, &sessions, "replace_in_project", args);
    assert!(r.to_string().contains("stop_game"), "{r}");
    let args = json!({ "find": "hello", "replace": "bye" });
    let r = tool(&mut e, &sessions, "replace_in_project", args);
    assert_eq!(text(&r)["replacements"], 1, "{r}");
}

#[test]
fn a_client_does_not_undo_the_users_replacement() {
    let sessions = temp("replace-users");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    app_mut(&mut e).request(EditorCommand::FindInProject);
    settle(&mut e);
    let w = app(&e).search_window().unwrap().clone();
    for (field, text) in [(w.find, "hello"), (w.replace_with, "bye")] {
        let input = e.tree.get_as_mut::<ember_ui::TextInput>(field).unwrap();
        input.set_text(text);
    }
    let begun = std::time::Instant::now();
    while button(&e, "Replace 1").is_none() {
        step(&mut e);
        assert!(begun.elapsed() < Duration::from_secs(20), "no answer");
    }
    click(&mut e, "Replace 1");
    settle(&mut e);
    let find = |e: &mut Editor| {
        let r = tool(e, &sessions, "find_in_project", json!({ "find": "bye" }));
        text(&r).to_string().contains("bye from the game")
    };
    assert!(find(&mut e), "the user replaced it");
    let undo = json!({ "undo": true });
    let r = tool(&mut e, &sessions, "replace_in_project", undo);
    assert!(r.to_string().contains("only they undo it"), "{r}");
    assert!(find(&mut e), "and it stays");
}

/// An edit of the user's in the open script.
fn type_in_script(e: &mut Editor, text: &str) {
    e.set_input(Input {
        chars_typed: text.chars().collect(),
        ..Input::default()
    });
    e.process(1.0 / 60.0);
    e.draw();
    settle(e);
}

#[test]
fn reject_all_keeps_what_the_user_typed_between_two_replacements() {
    let sessions = temp("replace-typed");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    with_scripts(&mut e);
    let swap = |e: &mut Editor, find: &str, new: &str| {
        let args = json!({ "find": find, "replace": new, "path": "scripts/b.luau", "apply": true });
        let r = text(&tool(e, &sessions, "replace_in_project", args));
        assert_eq!(r["applied"], true, "{r}");
    };
    swap(&mut e, "gold", "coins");
    type_in_script(&mut e, "MINE ");
    swap(&mut e, "coins", "cash");
    assert!(open_text(&e).contains("MINE"), "{}", open_text(&e));
    click(&mut e, "AI · 1 change");
    click(&mut e, "Reject all");
    assert!(open_text(&e).contains("MINE"), "{}", open_text(&e));
}

#[test]
fn a_replacement_the_client_put_back_itself_is_not_the_users_work() {
    let sessions = temp("replace-undone");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    with_scripts(&mut e);
    for args in [
        json!({ "find": "gold", "replace": "coins", "path": "scripts/b.luau", "apply": true }),
        json!({ "find": "coins", "replace": "cash", "path": "scripts/b.luau", "apply": true }),
        json!({ "undo": true }),
    ] {
        tool(&mut e, &sessions, "replace_in_project", args);
    }
    assert_eq!(open_text(&e), "-- mine coins\nreturn coins\n");
    click(&mut e, "AI · 1 change");
    click(&mut e, "Reject all");
    assert_eq!(open_text(&e), "-- mine gold\nreturn gold\n");
}

#[test]
fn breakpoints_follow_a_replacement_in_a_closed_script() {
    let sessions = temp("replace-stops");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let dir = app(&e).doc.path().unwrap().parent().unwrap().to_path_buf();
    std::fs::write(dir.join("scripts/a.luau"), "local gold = 1\nprint(gold)\n").unwrap();
    let stop = json!({ "path": "scripts/a.luau", "breakpoints": [2] });
    let r = tool(&mut e, &sessions, "set_breakpoints", stop);
    assert_ne!(r["isError"], true, "{r}");
    let args = json!({ "find": "local gold", "replace": "-- money\nlocal gold", "apply": true });
    tool(&mut e, &sessions, "replace_in_project", args);
    let lines = |e: &Editor| -> Vec<u32> {
        let all = app(e).breakpoints();
        all["scripts/a.luau"].iter().map(|b| b.line).collect()
    };
    assert_eq!(lines(&e), [3]);
    tool(
        &mut e,
        &sessions,
        "replace_in_project",
        json!({ "undo": true }),
    );
    assert_eq!(lines(&e), [2]);
}

/// ADR-165: why a guard cannot reach a door, from `find_path` alone.
#[test]
fn a_client_finds_out_what_closes_the_way() {
    let sessions = temp("way-sessions");
    let mut e = editor(&sessions);
    bridge_on(&mut e);
    let build = r#"
        local function wall(name, x, y, w, h)
          local body = editor.add("StaticBody2D", { name = name, position = vec2(x, y) })
          editor.add("CollisionShape2D", { parent = body, size = vec2(w, h) })
        end
        editor.add("NavMap2D", { name = "Nav", size = vec2(320, 180), cell_size = 8 })
        editor.add("Node2D", { name = "Guard", position = vec2(40, 90) })
        editor.add("NavAgent2D", { parent = "Guard", name = "Agent" })
        editor.add("Node2D", { name = "Exit", position = vec2(280, 90) })
        wall("Wall", 160, 35, 16, 70)
        wall("WallBelow", 160, 145, 16, 70)
        wall("Door", 160, 90, 8, 40)
    "#;
    let ask = |e: &mut Editor, args: Value| text(&tool(e, &sessions, "find_path", args));
    let way = json!({ "from": "Guard", "to": "Exit" });
    let r = tool(&mut e, &sessions, "find_path", way.clone());
    assert_eq!(r["isError"], true, "no such nodes yet: {r}");
    let r = tool(&mut e, &sessions, "run_luau", json!({ "code": build }));
    assert_ne!(r["isError"], true, "{r}");

    let r = ask(&mut e, way.clone());
    assert_eq!(
        (&r["found"], &r["map"]),
        (&json!(false), &json!("Nav")),
        "{r}"
    );
    assert_eq!(r["blocked_by"][0]["path"], "Door", "{r}");
    assert_eq!(r["blocked_by"][0]["class"], "StaticBody2D", "{r}");
    let why = r["why"].as_str().unwrap();
    assert!(why.starts_with("Door closes the way at (1"), "{why}");
    assert!(r["nearest"][0].as_f64().unwrap() < 160.0, "{r}");

    // A script of the editor's says the same, and the way once it is open.
    let code = r#"
        assert(editor.find_path("Guard", "Exit").blocked_by[1].path == "Door")
        editor.set("Door", "position", vec2(160, 400))
        local open = editor.find_path("Guard", vec2(280, 90), { map = "Nav" })
        assert(open.found and open.points[1] == vec2(40, 90) and open.length == 240)
        editor.set("Nav", "agent_radius", 25)
        local narrow = editor.find_path("Guard", "Exit")
        assert(not narrow.found and narrow.widest_gap.agent_radius < 22, narrow.why)
        print(narrow.why)
        editor.set("Nav", "agent_radius", 8)
    "#;
    let r = tool(&mut e, &sessions, "run_luau", json!({ "code": code }));
    assert_ne!(r["isError"], true, "{r}");
    assert!(r.to_string().contains("The widest gap, at (1"), "{r}");

    for (args, says) in [
        (json!({ "from": "Nobody", "to": "Exit" }), "no node at"),
        (json!({ "from": [1], "to": "Exit" }), "`from` is a place"),
        (json!({ "from": "Guard" }), "`to` is a place"),
        (
            json!({ "from": "Guard", "to": "Exit", "map": "Wall" }),
            "no NavMap2D",
        ),
        (
            json!({ "from": "Guard", "to": "Exit", "by": 1 }),
            "no option `by`",
        ),
    ] {
        let r = tool(&mut e, &sessions, "find_path", args);
        assert_eq!(r["isError"], true, "{r}");
        assert!(r.to_string().contains(says), "{r}");
    }
    let r = ask(&mut e, json!({ "from": "Guard", "to": "Wall" }));
    assert!(
        r["why"]
            .as_str()
            .unwrap()
            .starts_with("Wall is in the way itself"),
        "{r}"
    );

    // In the running game: what moved counts after `refresh`, and it says so.
    tool(&mut e, &sessions, "play_game", json!({ "held": true }));
    tool(&mut e, &sessions, "play_frames", json!({ "frames": 2 }));
    let r = ask(&mut e, way.clone());
    assert_eq!(
        (&r["found"], &r["in"]),
        (&json!(true), &json!("the running game"))
    );
    assert_eq!(r["out_of_date"], Value::Null, "{r}");
    let code = json!({ "code": "tree.find(\"Door\").position = vec2(160, 90)" });
    let moved = tool(&mut e, &sessions, "game_console", code);
    assert_ne!(moved["isError"], true, "{moved}");
    let r = ask(&mut e, way.clone());
    assert_eq!(
        (&r["found"], &r["out_of_date"]),
        (&json!(true), &json!(true)),
        "{r}"
    );
    assert!(
        r["why"].as_str().unwrap().contains("call its `refresh`"),
        "{r}"
    );
    let code = json!({ "code": "tree.find(\"Nav\"):refresh()" });
    tool(&mut e, &sessions, "game_console", code);
    tool(&mut e, &sessions, "play_frames", json!({ "frames": 1 }));
    let r = ask(&mut e, way);
    assert_eq!(r["blocked_by"][0]["path"], "Door", "{r}");
}
