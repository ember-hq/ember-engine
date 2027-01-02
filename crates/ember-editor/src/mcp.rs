//! `ember-editor mcp` (D6, ADR-103): the MCP server an MCP client
//! launches (`claude mcp add ember -- ember-editor mcp`). It speaks MCP's
//! JSON-RPC on stdin and stdout, one message a line, and forwards each
//! tool call to the editor window whose bridge the user turned on
//! ([`crate::bridge`]).
//!
//! - **Both eras of MCP.** The current revision, `2026-07-28`, carries
//!   its version in each request's `_meta` and has `server/discover`;
//!   the revisions before it (`2025-11-25` back to `2024-11-05`) open
//!   with `initialize`. Both are answered.
//! - **It starts with no editor.** The tools are listed at once; a call
//!   connects then (and again after the editor restarts), and says what
//!   to do while the bridge is off.
//! - **Finding the editor.** The session files of running bridges, in
//!   the editor's config folder, readable by the user only: the one
//!   whose game holds the current folder, else the newest. Or
//!   `EMBER_BRIDGE_PORT` and `EMBER_BRIDGE_TOKEN`, the token as the
//!   editor shows it.
//! - It reads no other file, starts no program, and writes nothing but
//!   MCP messages on stdout.

use crate::bridge::{self, Lines, PROTOCOL, SessionFile};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// The current MCP revision, answered statelessly.
pub const MODERN: &str = "2026-07-28";
/// The revisions that open with `initialize`, newest first.
pub const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// MCP's error for a version the server does not speak.
pub const UNSUPPORTED_VERSION: i64 = -32022;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";

/// What the server tells the model about itself.
pub const INSTRUCTIONS: &str = "\
These tools work in the Ember game editor window the user has open, live: what you change \
appears in their window at once and is one undo step there (they undo it with Cmd+Z). \
Start with editor_status, then scene_tree. Edit with run_luau (the editor's `editor` Luau \
table); look with viewport_picture; read errors with read_output. Nothing is saved until \
`editor.save()`: leave saving to the user unless they ask. While the game plays \
(play_game), editing is off: use game_console, then stop_game. To know what a change costs, \
call measure_game before and after it (save first: it plays what is saved). If a tool says the bridge \
is off, ask the user to choose Run > Editor Bridge (MCP) in the editor.";

/// How the server finds the editor.
#[derive(Debug, Clone, PartialEq)]
pub enum Connect {
    /// Session files in this folder.
    Sessions(PathBuf),
    /// A port and a token given by hand.
    Given { port: u16, token: String },
}

impl Connect {
    /// From `EMBER_BRIDGE_PORT` and `EMBER_BRIDGE_TOKEN` if both are set,
    /// else the session files in [`bridge::sessions_dir`].
    pub fn from_env() -> Result<Self, String> {
        let port = std::env::var("EMBER_BRIDGE_PORT").ok();
        let token = std::env::var("EMBER_BRIDGE_TOKEN").ok();
        match (port, token) {
            (Some(port), Some(token)) => Ok(Self::Given {
                port: port
                    .trim()
                    .parse()
                    .map_err(|_| format!("EMBER_BRIDGE_PORT is not a port: {port}"))?,
                token,
            }),
            (None, None) => Ok(Self::Sessions(bridge::sessions_dir())),
            _ => Err("set both EMBER_BRIDGE_PORT and EMBER_BRIDGE_TOKEN, or neither".into()),
        }
    }
}

/// One tool: its name, the bridge op it calls, and what the model reads.
struct Tool {
    name: &'static str,
    title: &'static str,
    op: &'static str,
    read_only: bool,
    description: String,
    schema: Value,
}

/// What a search is asked, and `more`.
fn searched(more: Value) -> Value {
    let mut all = json!({
        "find": { "type": "string", "description": "The text, or the regular expression." },
        "match_case": { "type": "boolean", "description": "Capitals count (false)." },
        "whole_word": { "type": "boolean", "description": "Not inside a longer name (false)." },
        "regex": { "type": "boolean", "description": "`find` is a regular expression; `$1` in `replace` is a group (false)." },
        "path": { "type": "string", "description": "Only this file or folder, e.g. `scripts`." }
    });
    if let (Value::Object(all), Value::Object(more)) = (&mut all, more) {
        all.extend(more);
    }
    all
}

fn no_args() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

/// The bridge's op behind a tool.
pub(crate) fn op_of(tool: &str) -> Option<&'static str> {
    tools().iter().find(|t| t.name == tool).map(|t| t.op)
}

fn tools() -> Vec<Tool> {
    let mut editor_api = String::new();
    for (_, signature, doc) in ember_script::editor::ENTRIES {
        editor_api += &format!("\n- {signature}: {doc}");
    }
    let path_note = "Node paths are from the scene's root: `.` is the root, `Player` its child, `Room/Shelves` below that.";
    vec![
        Tool {
            name: "editor_status",
            title: "Editor status",
            op: "status",
            read_only: true,
            description: "What the Ember editor window has open, right now: the game, the open \
                scene (path from the game folder), whether it has unsaved changes, whether the game \
                is playing (and which scene), the selected nodes' paths, the node count, whether \
                undo/redo are possible, the game's screen size, and the editor's status-bar text. \
                Call it first; it is cheap. If the bridge is off or no editor is open, it says so."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "scene_tree",
            title: "Scene tree",
            op: "tree",
            read_only: true,
            description: format!(
                "The open scene's nodes in outline order (the scene as edited, also while the game \
                 plays). Each node: path, name, class, depth below `under`, and when they apply \
                 script (file), instance (the scene it instances), locked (inside an instance: \
                 not editable), selected, groups. With properties=true each node also has every \
                 property as a Luau literal (`vec2(40, 200)`, `\"art/bat.png\"`, `true`) and its \
                 script's values: much longer, so prefer inspect_node for one node. {path_note}"
            ),
            schema: json!({
                "type": "object",
                "properties": {
                    "under": { "type": "string", "description": "Only this node and the nodes below it. Default `.` (the whole scene)." },
                    "properties": { "type": "boolean", "description": "Add every node's properties. Default false." }
                },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "inspect_node",
            title: "Inspect a node",
            op: "inspect",
            read_only: true,
            description: format!(
                "Everything about one node of the open scene: class, every property as a Luau \
                 literal (what the inspector shows), its script and the values the scene gives \
                 the script's exports, groups, the properties an instance overrides, the \
                 connections from and to it, and its children's paths. {path_note}"
            ),
            schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "The node's path, e.g. `Player` or `Room/Shelves`; `.` for the root." } },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "get_selection",
            title: "Get the selection",
            op: "selection",
            read_only: true,
            description: "The paths of the nodes selected in the editor, the primary one first \
                (the one the inspector shows). Empty when nothing is selected. The user may \
                select nodes to show you what they mean."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "select_nodes",
            title: "Select nodes",
            op: "select",
            read_only: false,
            description: format!(
                "Select nodes in the editor, as clicking in the outline does: the first path \
                 becomes the primary selection (the inspector shows it), the rest are added. An \
                 empty list clears the selection. Selecting changes nothing in the scene and is \
                 not an undo step; it is noted in Output. Fails on an unknown path, selecting \
                 nothing. {path_note}"
            ),
            schema: json!({
                "type": "object",
                "properties": { "paths": { "type": "array", "items": { "type": "string" }, "description": "Node paths; [] clears." } },
                "required": ["paths"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "run_luau",
            title: "Run Luau on the scene",
            op: "run_luau",
            read_only: false,
            description: format!(
                "Run Luau code on the open scene, in the editor's console VM, with the `editor` \
                 table. Changes appear in the user's window at once. Everything one call changes \
                 is ONE undo step in the editor (Cmd+Z, or the undo tool, takes it all back) and \
                 one line in Output. A call that fails half way keeps what it did before the \
                 failing line (the failing `editor` call itself is undone): check the result's \
                 error and undo if needed. Nothing is written to disk unless the code calls \
                 `editor.save()`. Returns: printed (what print wrote), value (the last \
                 expression, as Luau writes it), error, undo_step (true if the scene changed), \
                 scene, unsaved. Limits: 10 s per call; the sandbox has no `os`, `io`, `require`, \
                 files or network; paths in `editor` calls are inside the game folder; refused \
                 while the game plays (use game_console). Variables persist between calls (the \
                 same VM as the editor's Console tab, which shows your calls). {path_note} \
                 Values are written as inspect_node shows them: vec2(x, y), numbers, strings, \
                 booleans, colours as {{ r = 1, g = 0.5, b = 0, a = 1 }}. Helpers: spawn(class_or_scene, at?) adds a node \
                 under the root; scene(path?) opens or names the scene.\n\nThe `editor` table:{editor_api}\n\n\
                 Every class and property: `ember-editor classes --json` in a shell, or \
                 inspect_node on a node of that class."
            ),
            schema: json!({
                "type": "object",
                "properties": { "code": { "type": "string", "description": "Luau source; several lines are fine. An expression's value is returned." } },
                "required": ["code"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "viewport_picture",
            title: "Picture of the viewport",
            op: "picture",
            read_only: true,
            description: "A PNG of the editor's viewport as the user sees it this frame: the edit \
                view of the open scene (with the selection's outline and handles, and the game's \
                screen framed), or the running game while it plays. Panels over the viewport \
                (Output, menus) are not in it. It is the window's own pixels, so a Retina \
                screen gives twice the size; it is shrunk by a whole factor to at most max_side \
                pixels on its longer side (default 1024). Returns the image and a line saying \
                what it shows."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "max_side": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "Longest side in pixels. Default 1024." },
                    "shapes": { "type": "boolean", "description": "While the game plays: draw its collision shapes over it." },
                    "camera": {
                        "type": "object",
                        "description": "While the game plays: look from here instead of the game's camera, for this picture only.",
                        "properties": { "x": { "type": "number" }, "y": { "type": "number" }, "zoom": { "type": "number", "exclusiveMinimum": 0 } },
                        "required": ["x", "y"],
                        "additionalProperties": false
                    }
                },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "read_output",
            title: "Read Output",
            op: "output",
            read_only: true,
            description: "The last lines of the editor's Output panel, oldest first, each with \
                its kind: print (a game script's print), error (a script error, often \
                `scripts/x.luau:12: message`), warning, info (the editor's own notes, the \
                bridge's log). Output is cleared each time the game starts playing. Returns \
                lines, total (lines held) and playing."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "last": { "type": "integer", "minimum": 1, "maximum": 500, "description": "How many lines. Default 50." } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "play_game",
            title: "Play",
            op: "play",
            read_only: false,
            description: "Start the game in the editor's viewport, as the Play button does. \
                scene `main` (default) plays the game's main scene from its file, as F5; \
                `current` plays the open scene as edited, unsaved changes included, as F6. \
                The game runs its own scripts, sandboxed as in the player. While it plays, \
                editing tools are refused; use game_console, viewport_picture and read_output, \
                then stop_game. held true starts it held, for play_frames. Output is cleared when \
                it starts. Returns the status; fails with \
                the reason if the game cannot start."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "held": { "type": "boolean", "description": "Start held at step 0." },
                    "scene": { "type": "string", "enum": ["main", "current"], "description": "Default main." } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "stop_game",
            title: "Stop",
            op: "stop",
            read_only: false,
            description: "Stop the running game; the editor goes back to the scene as edited \
                (what the game changed while running is dropped). Returns the status."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "start_task",
            title: "Start a task",
            op: "start_task",
            read_only: false,
            description: "Say what you are about to do, before your first change, editing \
                files with your own tools included. The editor copies the game then, so the \
                user can see what you changed and keep or reject it; without this the copy is \
                made at your first change through the editor. Only the user ends a task: you \
                hear the outcome in a later reply, as `review`."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "reason": { "type": "string", "description": "A short line, e.g. `make the jump higher`." } },
                "required": ["reason"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "review_changes",
            title: "Changes to be reviewed",
            op: "review",
            read_only: true,
            description: "What has changed in your task so far, as the user will see it: files \
                (path, change, changed lines), the nodes of a changed scene, and whether the \
                user saved a file too. task is null with no task. You cannot keep or reject: \
                only the user does."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "check_scripts",
            title: "Type check scripts",
            op: "check_scripts",
            read_only: true,
            description: "Type check the game's Luau scripts as saved: a function the engine \
                does not have, a wrong argument, an unknown name. Each problem has its file, \
                line, column, severity and message. Without a path, every script. Run it after \
                writing or changing a script."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "e.g. `scripts/player.luau`." } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "find_path",
            title: "Find a way to walk",
            op: "find_path",
            read_only: true,
            description: "The way between two places over a NavMap2D, in the open scene or in \
                the game while it plays: `points` and `length`. Without one, `found` is false, \
                `why` says it in words, and `blocked_by` names what is in the way, a door \
                before the wall it is in, with its place. `widest_gap` is there when a gap is \
                only too narrow for the map's `agent_radius`. Ask this first when a character \
                stands still or takes an odd way."
                .into(),
            schema: {
                let end = |what: &str| {
                    json!({
                        "description": format!("{what}: a node's path, e.g. `Level/Guard`, or a place, `[x, y]`."),
                        "anyOf": [
                            { "type": "string" },
                            { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
                        ]
                    })
                };
                json!({
                    "type": "object",
                    "properties": {
                        "from": end("Where the way begins"),
                        "to": end("Where it goes"),
                        "map": { "type": "string", "description": "The NavMap2D's path. Else the one the NavAgent2D at `from` takes, or the one `from` is on." }
                    },
                    "required": ["from", "to"],
                    "additionalProperties": false
                })
            },
        },
        Tool {
            name: "find_in_project",
            title: "Find in the game's text",
            op: "find",
            read_only: true,
            description: "Find a text in the game's scripts, shaders, notes, scenes and data: \
                each match with its line, column and text, grouped by path. Text not saved yet \
                in the user's Script view is what is searched. A match lies on one line. \
                `more` is true when matches are missing: narrow the search or raise `limit`."
                .into(),
            schema: json!({
                "type": "object",
                "properties": searched(json!({
                    "limit": { "type": "integer", "description": "The most matches (200; up to 2000)." }
                })),
                "required": ["find"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "replace_in_project",
            title: "Replace in the game's text",
            op: "replace",
            read_only: false,
            description: "Replace a text in the game's scripts, shaders and notes. Without \
                `apply` nothing changes: you get each match with its `new_text`, to read first. \
                Then the same call with `apply: true`, and `leave_out` for what must stay. \
                Scenes and data are listed, never changed. A script the user has open with \
                unsaved work is changed there and stays unsaved (`not_saved`). `undo: true` \
                alone puts back your last replacement, unless one of its files changed since."
                .into(),
            schema: json!({
                "type": "object",
                "properties": searched(json!({
                    "replace": { "type": "string", "description": "What to put instead; empty removes." },
                    "leave_out": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "What to keep: `scripts/a.luau`, or one line, `scripts/a.luau:12`."
                    },
                    "apply": { "type": "boolean", "description": "Make the change (false)." },
                    "undo": { "type": "boolean", "description": "Put back your last replacement." }
                })),
                "additionalProperties": false
            }),
        },
        Tool {
            name: "set_breakpoints",
            title: "Set breakpoints",
            op: "set_breakpoints",
            read_only: false,
            description: "Stop the game where a script reaches a line. Gives the breakpoints \
                of `path`, in place of those it had (an empty list removes them), and turns \
                stop_on_error on or off. Then play_game or play_frames, and debug_state."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "e.g. `scripts/player.luau`." },
                    "breakpoints": {
                        "type": "array",
                        "description": "Line numbers from 1, or { line, condition }.",
                        "items": { "oneOf": [
                            { "type": "integer" },
                            { "type": "object",
                              "properties": { "line": { "type": "integer" }, "condition": { "type": "string" } },
                              "required": ["line"] }
                        ] }
                    },
                    "stop_on_error": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "debug_state",
            title: "Where the game is stopped",
            op: "debug_state",
            read_only: true,
            description: "Whether the game is stopped in a script, and if so why, the call \
                stack with each frame's locals and upvalues, and what the script keeps on \
                self. Also the breakpoints."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "debug_step",
            title: "Go on",
            op: "debug_step",
            read_only: false,
            description: "Go on from a stop: continue, over (the next line), into (a \
                function), out (to the caller), or stop (end the game). Returns debug_state."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "action": { "type": "string", "enum": ["continue", "over", "into", "out", "stop"] } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "debug_eval",
            title: "Ask the stopped script",
            op: "debug_eval",
            read_only: false,
            description: "Run a Luau expression or statement as a stopped stack frame would \
                see it (frame 0 is where it stopped). A table or self comes with its \
                entries. Locals are copies: assigning one changes nothing."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "expression": { "type": "string" }, "frame": { "type": "integer" } },
                "required": ["expression"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "save_replay",
            title: "Save the run",
            op: "save_replay",
            read_only: false,
            description: "Save the run being played (its input, seed and saves) as a replay \
                in the game's replays folder, to look at again or to make a test of \
                (test.replay). Returns its path."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "open_replay",
            title: "Open a replay",
            op: "open_replay",
            read_only: false,
            description: "Replay a saved run on the game as it is now, held at its start; \
                without a name, list the replays. Use seek to move in it, then \
                game_console to look. differs_at_seconds says when it first went another \
                way than recorded."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "seek",
            title: "Go to a step",
            op: "seek",
            read_only: false,
            description: "Hold the running game or replay at a physics step (60 a second, \
                from 0), back or forward. Going back runs the game again from its start, so \
                it takes a while in a long run."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "step": { "type": "integer", "minimum": 0 } },
                "required": ["step"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "pause_game",
            title: "Hold the game",
            op: "pause",
            read_only: false,
            description: "Hold the running game (paused true, the default) or let it go on \
                (false), as F7 does. A held game moves only by play_frames. Returns the status."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "paused": { "type": "boolean" } },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "play_frames",
            title: "Play some frames",
            op: "frames",
            read_only: false,
            description: "Play the running game for exactly `frames` steps of 1/60 s with the \
                input you give, then hold it. Call play_game with held true first, and the same \
                input from there does the same thing each time (unless the game draws random \
                numbers). `input` is the lines of an .input file, frames counted from 1 at this call: \
                `1 hold right 60`, `10 tap jump`, `20 press Space`, `40 release Space`, \
                `5 click 120 80` (the game's pixels). A name is an action of the game or a key. \
                What is pressed stays down across calls until released. The user's keys do not \
                reach the game meanwhile; they can interrupt with F7. Played at game speed so \
                they can watch; fast true plays as quickly as the editor draws. Returns ran, \
                step (steps since Play), held, interrupted (why, or null), printed, errors. Use \
                game_console to read positions and state."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "frames": { "type": "integer", "minimum": 1, "maximum": 600 },
                    "input": { "type": "string", "description": "Lines `<frame> <verb> <name> …`, newline separated." },
                    "fast": { "type": "boolean" }
                },
                "required": ["frames"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "test_game",
            title: "Run the game's tests",
            op: "test",
            read_only: true,
            description: "Run the game's tests (*.test.luau and *.test.escene, as `ember-editor \
                test` does) on the saved files, in a process of its own. A test scene presses \
                input with test.press, release, tap, hold, click. Returns passed, failed and \
                tests (path, name, ok, error, output)."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Only tests whose `path › name` has this." },
                    "frames": { "type": "integer", "minimum": 1, "description": "Frames a test scene may play. Default 600." }
                },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "game_console",
            title: "Console in the running game",
            op: "console",
            read_only: false,
            description: "Run Luau in the running game, as the editor's Console tab does while \
                playing (call play_game first). The code sees the game's globals (`tree`, \
                `input`, `perf`…) and `root`, the scene's root node; `tree.find(\"Player\")` \
                reaches a node. Helpers: scene(path) changes scene, spawn(what, at?), pause(), \
                resume(), speed(scale). Changes last until the game stops; they are not undo \
                steps and never reach the scene file. Returns printed, value (as Luau writes \
                it), error, and script_errors the line caused in the game. 10 s limit, same \
                sandbox as the game's scripts."
                .into(),
            schema: json!({
                "type": "object",
                "properties": { "code": { "type": "string", "description": "Luau source." } },
                "required": ["code"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "measure_game",
            title: "Measure the game",
            op: "measure",
            read_only: true,
            description: "Time the game: play it with no window, in a process of its own, for a \
                fixed number of frames, and say where the time goes (as `ember-editor perf \
                --game` does). It plays what is saved, so save first; the editor's own Play \
                is not touched and may be running. scene `main` (default) is the game's main \
                scene, `current` the open scene as saved. `input` is the path, in the game \
                folder, of an input script (`tests/walk.input`: one line an event, `10 hold \
                right 60`, `40 tap jump`), for a game that needs a player. Returns, in \
                milliseconds a frame: frame (mean, p95, max, with the GPU done), work (the \
                engine on the CPU), over_60 (the share of frames, in per cent, longer than the \
                16.7 ms a 60 Hz screen waits), parts (scripts, physics, process, ui, draw, and the \
                slowest scripts with their calls a frame), allocs (allocations a frame and \
                their kilobytes), draw_calls, nodes, peak_mb, load_ms, numbers (what the \
                game's scripts printed as `perf: <name> <value> <unit>`), and output (the \
                game's errors and warnings). Compare two calls to see what a change did; the \
                same machine gives the same numbers within about 15%. Takes a few seconds; \
                fails if the game cannot start or does not finish in 50 s."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "frames": { "type": "integer", "minimum": 30, "maximum": 1200, "description": "Frames timed. Default 300." },
                    "warmup": { "type": "integer", "minimum": 0, "maximum": 600, "description": "Frames played first, not timed. Default 30." },
                    "scene": { "type": "string", "enum": ["main", "current"], "description": "Default main." },
                    "input": { "type": "string", "description": "An input script in the game folder, like tests/walk.input." }
                },
                "additionalProperties": false
            }),
        },
        Tool {
            name: "undo",
            title: "Undo",
            op: "undo",
            read_only: false,
            description: "Undo the editor's last change, as Cmd+Z: a run_luau call is one step, \
                but the user's own edits are steps too, so check editor_status or scene_tree \
                first. Returns done (false if there was nothing), can_undo, can_redo, unsaved. \
                Refused while the game plays."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "redo",
            title: "Redo",
            op: "redo",
            read_only: false,
            description: "Redo the step undo took back last, as Shift+Cmd+Z; any new change \
                after an undo clears what could be redone. Returns done (false if there was \
                nothing), can_undo, can_redo, unsaved. Refused while the game plays."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "skeleton_change",
            title: "Rig a character",
            op: "skeleton_change",
            read_only: false,
            description: "Bones work that setting properties cannot do. Bones themselves are \
                nodes (Skeleton2D, Bone2D): add and move them with run_luau. op: make_mesh (turn \
                the Sprite at node into a mesh that bends; spacing in pixels, smaller bends \
                more smoothly), paint_weight (give or take a bone's hold on the mesh's corners \
                within radius of x, y in picture pixels; amount -1 to 1), save_skin (write the \
                pictures of the Skeleton2D at node as the skin name), import_spine (make a \
                scene from a Spine JSON export in the game). One undo step. Refused while the \
                game plays."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "op": { "type": "string", "enum": ["make_mesh", "paint_weight", "save_skin", "import_spine"] },
                    "node": { "type": "string", "description": "The node's path. Not for import_spine." },
                    "spacing": { "type": "number", "description": "make_mesh." },
                    "bone": { "type": "string", "description": "paint_weight: the bone." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number" },
                    "amount": { "type": "number" },
                    "name": { "type": "string", "description": "save_skin: the skin's name." },
                    "json": { "type": "string", "description": "import_spine: the export, from the game folder." },
                    "folder": { "type": "string", "description": "import_spine: where to write." },
                },
                "required": ["op"],
                "additionalProperties": false,
            }),
        },
        Tool {
            name: "animation_read",
            title: "Read animations",
            op: "animation_read",
            read_only: true,
            description: "The animations of one .eanim file of the game, which an AnimationPlayer \
                node plays: each animation's length, repeat and tracks. A value track has a node \
                (a path from the player's root), a property and keys {at, value, ease}; a call \
                track a node and keys {at, method, args}; the sound track keys {at, clip, volume, \
                pitch}. With machines: true, the file's state machines instead."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "From the game folder, ending in .eanim." },
                    "machines": { "type": "boolean" },
                },
                "required": ["file"],
                "additionalProperties": false,
            }),
        },
        Tool {
            name: "animation_change",
            title: "Change an animation",
            op: "animation_change",
            read_only: false,
            description: "Change one animation of a .eanim file, written at once; the timeline \
                panel shows it and its Undo takes it back. op: set (make the animation, and the \
                file, or change length/repeat), remove, rename (to: the new name), set_key, remove_key, move_key. A key with \
                node and property moves that property (value: a number, true/false, text, [x, y] \
                or [r, g, b, a]); with method it calls a script method; with clip it plays a \
                sound. For remove_key and move_key, node and property name the track, node alone \
                the calls, neither the sounds. set_machine makes or replaces a state machine \
                (name, start, states, transitions) and remove_machine takes one out."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "From the game folder, ending in .eanim." },
                    "op": { "type": "string", "enum": ["set", "remove", "rename", "set_key", "remove_key", "move_key", "set_machine", "remove_machine"] },
                    "name": { "type": "string", "description": "The animation, or the machine." },
                    "start": { "type": "string", "description": "set_machine: the first state." },
                    "states": { "type": "object", "description": "set_machine: name to an animation, or to {animation, speed}. For a StateMachine node a state needs none: an empty text, or {}." },
                    "transitions": { "type": "array", "description": "set_machine: {from, to, blend, at_end, when}; from may be *; when lists [param] (a trigger) or [param, is|not|above|below, value]." },
                    "length": { "type": "number", "description": "set: seconds." },
                    "repeat": { "type": "string", "enum": ["Once", "Loop", "PingPong"] },
                    "at": { "type": "number", "description": "set_key, remove_key: seconds." },
                    "from": { "type": "number", "description": "move_key: the key's time now." },
                    "to": { "description": "move_key: its new time, a number. rename: the new name." },
                    "node": { "type": "string", "description": "From the player's root; `.` is the root." },
                    "property": { "type": "string" },
                    "value": { "description": "set_key on a property." },
                    "ease": { "description": "A name (Linear, CubicOut, Hold, ...) or [x1, y1, x2, y2]." },
                    "method": { "type": "string" },
                    "args": { "type": "array" },
                    "clip": { "type": "string" },
                    "volume": { "type": "number" },
                    "pitch": { "type": "number" },
                },
                "required": ["file", "op", "name"],
                "additionalProperties": false,
            }),
        },
        Tool {
            name: "sound_read",
            title: "Read the sound mix",
            op: "sound_read",
            read_only: true,
            description: "The game's sound mix, sound.emix: volume groups (volume 0 to 1, parent, \
                near and reach in pixels for sounds with a place, effects), ducking rules (lower \
                a group while anything sounds under another) and clips (which group a file or \
                folder plays in). To hear what a game does without ears: \
                ember-editor play <game> --sound out.wav writes the sound and prints a report."
                .into(),
            schema: no_args(),
        },
        Tool {
            name: "sound_change",
            title: "Change the sound mix",
            op: "sound_change",
            read_only: false,
            description: "Change sound.emix, checked and written at once; the Sound tab shows it \
                and its Undo takes it back. set_group makes a group or changes what is given \
                (effects is the whole list, of {type: Echo, seconds, feedback, mix}, {type: \
                LowPass, hertz}, {type: HighPass, hertz}); set_ducking takes lower, under, to, \
                attack, release; set_clip takes path (a folder ends in /) and group."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "op": { "type": "string", "enum": ["set_group", "remove_group", "set_ducking", "remove_ducking", "set_clip", "remove_clip"] },
                    "name": { "type": "string", "description": "set_group, remove_group: the group." },
                    "volume": { "type": "number" },
                    "parent": { "type": "string", "description": "A group; empty is the master." },
                    "near": { "type": "number" },
                    "reach": { "type": "number" },
                    "effects": { "type": "array" },
                    "lower": { "type": "string" },
                    "under": { "type": "string" },
                    "to": { "type": "number" },
                    "attack": { "type": "number" },
                    "release": { "type": "number" },
                    "path": { "type": "string" },
                    "group": { "type": "string" },
                },
                "required": ["op"],
                "additionalProperties": false,
            }),
        },
    ]
}

/// The tools as `tools/list` gives them.
pub fn tool_list() -> Vec<Value> {
    tools()
        .into_iter()
        .map(|t| {
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
                "inputSchema": t.schema,
                "annotations": {
                    "title": t.title,
                    "readOnlyHint": t.read_only,
                    "destructiveHint": false,
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}

/// A connection to an editor's bridge.
struct Link {
    out: TcpStream,
    lines: Lines,
    next: u64,
}

/// What a call to the editor gave: its result, or why not.
enum Sent {
    Done(Result<Value, String>),
    /// The request could not be written: nothing ran.
    Unsent,
}

impl Link {
    fn open(port: u16, token: &str, client: &str) -> Result<Self, String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
            .map_err(|e| format!("no editor answers on port {port}: {e}"))?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let mut out = stream.try_clone().map_err(|e| e.to_string())?;
        let mut lines = Lines::new(stream);
        writeln!(
            out,
            "{}",
            json!({ "bridge": PROTOCOL, "token": token, "client": client })
        )
        .map_err(|e| e.to_string())?;
        let never = AtomicBool::new(false);
        let reply = lines
            .next(&never, Some(Instant::now() + bridge::HELLO_TIME))?
            .ok_or("the editor closed the connection")?;
        let reply: Value = serde_json::from_str(&reply).map_err(|_| "not a bridge's answer")?;
        if reply["ok"] != true {
            return Err(reply["error"]
                .as_str()
                .unwrap_or("the editor refused the connection")
                .to_string());
        }
        Ok(Self {
            out,
            lines,
            next: 1,
        })
    }

    fn call(&mut self, op: &str, args: &Value) -> Sent {
        let id = self.next;
        self.next += 1;
        if writeln!(self.out, "{}", json!({ "id": id, "op": op, "args": args })).is_err() {
            return Sent::Unsent;
        }
        let never = AtomicBool::new(false);
        let deadline = Instant::now() + bridge::REPLY_TIME + Duration::from_secs(5);
        loop {
            let line = match self.lines.next(&never, Some(deadline)) {
                Ok(Some(line)) => line,
                Ok(None) => return Sent::Done(Err(LOST.into())),
                Err(e) => return Sent::Done(Err(format!("{LOST} ({e})"))),
            };
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if reply["id"] != id {
                continue;
            }
            return Sent::Done(if reply["ok"] == true {
                Ok(reply["result"].clone())
            } else {
                Err(reply["error"]
                    .as_str()
                    .unwrap_or("the editor failed")
                    .to_string())
            });
        }
    }
}

const LOST: &str = "the connection to the editor was lost during the call; it may or may not \
    have run: check with editor_status";

/// What a call says while no editor can be reached.
pub const BRIDGE_OFF: &str = "The Ember editor cannot be reached: no editor window has its \
    bridge on. Ask the user to open their game in the Ember editor and choose Run > Editor \
    Bridge (MCP) (the menu bar then shows a chip with the session's token), then call the tool \
    again.";

/// The MCP server: one message in, at most one out.
pub struct Server {
    connect: Connect,
    link: Option<Link>,
    /// The client's name, from `initialize` or `_meta`, sent to the
    /// editor to show.
    client: String,
    /// The folder the client started us in: its game's editor is
    /// preferred.
    here: Option<PathBuf>,
}

impl Server {
    pub fn new(connect: Connect) -> Self {
        Self {
            connect,
            link: None,
            client: String::new(),
            here: std::env::current_dir().ok(),
        }
    }

    /// The answer to one line from the client, if it needs one.
    pub fn handle(&mut self, line: &str) -> Option<String> {
        let message: Value = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(_) => return Some(error(Value::Null, -32700, "Parse error", None)),
        };
        let method = message["method"].as_str()?;
        // A notification (no id) is not answered.
        let id = message.get("id")?.clone();
        let params = &message["params"];
        let meta = &params["_meta"];
        if let Some(name) = meta[META_CLIENT]["name"].as_str() {
            self.client = name.into();
        }
        let modern = match meta[META_VERSION].as_str() {
            Some(MODERN) => true,
            Some(other) => {
                return Some(error(
                    id,
                    UNSUPPORTED_VERSION,
                    "Unsupported protocol version",
                    Some(json!({ "supported": supported(), "requested": other })),
                ));
            }
            None => false,
        };
        let result = match method {
            "initialize" => {
                if let Some(name) = params["clientInfo"]["name"].as_str() {
                    self.client = name.into();
                }
                let asked = params["protocolVersion"].as_str().unwrap_or("");
                let version = if LEGACY.contains(&asked) {
                    asked
                } else {
                    LEGACY[0]
                };
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                })
            }
            "server/discover" => json!({
                "supportedVersions": supported(),
                "capabilities": { "tools": {} },
                "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
                "instructions": INSTRUCTIONS,
            }),
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tool_list() }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let Some(tool) = tools().into_iter().find(|t| t.name == name) else {
                    return Some(error(id, -32602, &format!("Unknown tool: {name}"), None));
                };
                let args = match &params["arguments"] {
                    Value::Null => json!({}),
                    Value::Object(_) => params["arguments"].clone(),
                    _ => {
                        return Some(error(id, -32602, "`arguments` must be an object", None));
                    }
                };
                self.call_tool(&tool, &args)
            }
            _ => {
                return Some(error(
                    id,
                    -32601,
                    &format!("Method not found: {method}"),
                    None,
                ));
            }
        };
        let mut result = result;
        if modern && let Value::Object(map) = &mut result {
            map.insert("resultType".into(), json!("complete"));
        }
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
    }

    /// Run a tool through the editor: an MCP tool result.
    fn call_tool(&mut self, tool: &Tool, args: &Value) -> Value {
        match self.send(tool.op, args) {
            Ok(result) => tool_result(tool.name, result),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        }
    }

    /// `op` on the editor, connecting first if needed; once more on a
    /// fresh connection if the request could not be written.
    fn send(&mut self, op: &str, args: &Value) -> Result<Value, String> {
        for _ in 0..2 {
            if self.link.is_none() {
                self.link = Some(self.open()?);
            }
            let Some(link) = self.link.as_mut() else {
                continue;
            };
            match link.call(op, args) {
                Sent::Done(Ok(v)) => return Ok(v),
                Sent::Done(Err(e)) => {
                    if e.starts_with(LOST) {
                        self.link = None;
                    }
                    return Err(e);
                }
                Sent::Unsent => self.link = None,
            }
        }
        Err(BRIDGE_OFF.into())
    }

    /// Connect to an editor: the one given, or the session files' best.
    fn open(&self) -> Result<Link, String> {
        let client = if self.client.is_empty() {
            "an MCP client"
        } else {
            &self.client
        };
        let candidates: Vec<(u16, String)> = match &self.connect {
            Connect::Given { port, token } => vec![(*port, token.clone())],
            Connect::Sessions(dir) => self
                .ranked(bridge::read_sessions(dir))
                .into_iter()
                .map(|s| (s.port, s.token))
                .collect(),
        };
        let mut refused = None;
        for (port, token) in candidates {
            match Link::open(port, &token, client) {
                Ok(link) => return Ok(link),
                // A stale file (the editor crashed) answers nothing.
                Err(e) if e.starts_with("no editor answers") => {}
                Err(e) => refused = Some(e),
            }
        }
        Err(match refused {
            Some(e) => format!("The editor refused the connection: {e}"),
            None => BRIDGE_OFF.into(),
        })
    }

    /// The editors whose game holds the current folder first, then the
    /// newest.
    fn ranked(&self, sessions: Vec<(PathBuf, SessionFile)>) -> Vec<SessionFile> {
        let (mut mine, others): (Vec<SessionFile>, Vec<SessionFile>) = sessions
            .into_iter()
            .map(|(_, s)| s)
            .partition(|s| match (&self.here, &s.project) {
                (Some(here), Some(game)) => here.starts_with(game),
                _ => false,
            });
        mine.extend(others);
        mine
    }
}

/// The versions this server speaks, newest first.
fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN)
        .chain(LEGACY.iter().copied())
        .collect()
}

fn server_info() -> Value {
    json!({ "name": "ember-editor", "title": "Ember editor bridge", "version": env!("CARGO_PKG_VERSION") })
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> String {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()
}

/// The editor's answer as an MCP tool result: a picture as image
/// content, the rest as JSON text. A Luau error is a tool error.
fn tool_result(tool: &str, result: Value) -> Value {
    if let Some(png) = result["png"].as_str() {
        let text = format!(
            "{}×{} PNG of {}.",
            result["width"],
            result["height"],
            result["shows"].as_str().unwrap_or("the viewport")
        );
        return json!({
            "content": [
                { "type": "image", "data": png, "mimeType": "image/png" },
                { "type": "text", "text": text },
            ]
        });
    }
    let failed = matches!(tool, "run_luau" | "game_console") && !result["error"].is_null();
    let text = serde_json::to_string_pretty(&result).unwrap_or_default();
    json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
}

/// `ember-editor mcp`: serve on stdin and stdout until stdin closes.
pub fn run() -> i32 {
    let connect = match Connect::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ember-editor mcp: {e}");
            return 2;
        }
    };
    let mut server = Server::new(connect);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = server.handle(&line)
            && (writeln!(stdout, "{answer}").is_err() || stdout.flush().is_err())
        {
            break;
        }
    }
    0
}
