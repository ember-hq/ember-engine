//! The bridge in the editor window (D6, ADR-103): Run > Editor Bridge
//! (MCP) turns it on or off; once a frame the calls that came in are
//! answered on the editor's own thread; the menu bar's chip says it is
//! on, shows the session's token, and who is connected; every change a
//! client makes is one undo step and a line in Output.
//!
//! The wire and the listener are [`crate::bridge`]; the MCP front end a
//! client launches is [`crate::mcp`].

use super::{EditorApp, MenuBar, game_canvas, node_mut, set_button, set_visible};
use crate::bridge::{Bridge, Call, Event, PictureAsk, Reply, SessionAt};
use crate::play::OutputLine;
use ember_core::Variant;
use ember_scene::{DrawContext, NodeContext, NodeId};
use ember_ui::prelude::*;
use serde_json::{Map, Value, json};

/// The chip's colour while a client is connected; the accent while
/// waiting.
const CONNECTED: ember_core::Color = ember_core::Color::new(0.49, 0.36, 0.88, 1.0);

/// The most Output lines `output` gives.
const OUTPUT_MAX: usize = 500;

impl EditorApp {
    /// Help > a demo: a new editor window plays it; this one stays as
    /// it is.
    pub fn play_demo(&mut self, index: usize) {
        self.status = match crate::demo::launch_built_in(index) {
            Ok(()) => "A demo opens in a new window".into(),
            Err(e) => {
                self.output
                    .push(OutputLine::Error(format!("The demo cannot start: {e}")));
                format!("The demo cannot start: {e}")
            }
        };
    }

    /// Run > Editor Bridge (MCP), or the chip: on, or off.
    pub fn toggle_bridge(&mut self) {
        if self.bridge.is_on() {
            self.bridge_off("Bridge off: no MCP client can reach this window now");
        } else if let Err(e) = self.bridge_on() {
            self.output
                .push(OutputLine::Error(format!("The bridge cannot start: {e}")));
            self.status = format!("The bridge cannot start: {e}");
        }
    }

    /// Start the bridge for this window: a port on this machine, a new
    /// token, the session file `ember-editor mcp` reads.
    pub fn bridge_on(&mut self) -> Result<(), String> {
        if self.bridge.is_on() {
            return Ok(());
        }
        let at = self.bridge.at.clone().unwrap_or(SessionAt::Default);
        let (dir, game) = match &self.project {
            Some((dir, name)) => (Some(dir.clone()), Some(name.clone())),
            None => (self.files_root(), None),
        };
        let bridge = Bridge::start(&at, dir, game)?;
        let token = bridge.token.clone();
        let program = std::env::current_exe()
            .ok()
            .map_or_else(|| "ember-editor".into(), |p| p.display().to_string());
        self.output.push(OutputLine::Info(format!(
            "Bridge on, token {token}. MCP clients on this machine can now work in this \
             window: each change they make is one undo step (Cmd+Z) and a line here. \
             Run > Editor Bridge (MCP) turns it off."
        )));
        self.output.push(OutputLine::Info(format!(
            "To connect Claude Code (once): claude mcp add ember -- \"{program}\" mcp"
        )));
        self.status = format!("Bridge on · token {token} · waiting for an MCP client");
        self.bridge.bridge = Some(bridge);
        Ok(())
    }

    /// Stop the bridge: clients are cut off and the session file goes.
    pub fn bridge_off(&mut self, why: &str) {
        if self.bridge.bridge.take().is_none() {
            return;
        }
        if let Ok(mut picture) = self.bridge.picture.lock()
            && let Some(ask) = picture.take()
        {
            let _ = ask.reply.send(Err("the bridge was turned off".into()));
        }
        self.output.push(OutputLine::Info(why.to_string()));
        self.status = why.to_string();
    }

    /// Once a frame, before the editor's own work: what happened on the
    /// wire goes to Output, the calls waiting are answered, the chip
    /// follows.
    pub(super) fn poll_bridge(&mut self, ctx: &mut NodeContext) {
        let (events, mut calls, locked) = match &self.bridge.bridge {
            Some(b) => (b.events(), b.calls(), b.locked()),
            None => (Vec::new(), Vec::new(), false),
        };
        calls.append(&mut self.demo_calls);
        if !events.is_empty() || !calls.is_empty() {
            self.pace.poke();
        }
        for event in events {
            match event {
                Event::Connected(who) => {
                    self.output.push(OutputLine::Info(format!(
                        "Bridge: {who} connected. Its changes show here, one undo step each"
                    )));
                    self.status = format!("{who} is connected through the bridge");
                }
                Event::Left(who) => {
                    self.output
                        .push(OutputLine::Info(format!("Bridge: {who} left")));
                }
                Event::Refused(what) => {
                    self.output
                        .push(OutputLine::Warning(format!("Bridge: refused {what}")));
                }
            }
        }
        for call in calls {
            let began = match self.before_change(&call) {
                Ok(began) => began,
                Err(e) => {
                    let _ = call.reply.send(Err(e));
                    continue;
                }
            };
            if let Some(mut reply) = self.bridge_call(&call, ctx) {
                self.after_change(&call, began, &mut reply);
                let _ = call.reply.send(reply);
            }
        }
        if locked {
            self.bridge_off(
                "Bridge off: five connections came with a wrong token. Turn it on again \
                 for a new token (Run > Editor Bridge (MCP))",
            );
        }
        self.sync_bridge_chip(ctx);
    }

    /// The chip in the menu bar and the menu item's mark.
    fn sync_bridge_chip(&mut self, ctx: &mut NodeContext) {
        let chip = self.bridge.bridge.as_ref().map(|b| {
            let clients = b.clients();
            match clients.as_slice() {
                [] => (format!("●  Bridge · {}", b.token), false),
                [one] => (format!("●  {one}"), true),
                many => (format!("●  {} clients", many.len()), true),
            }
        });
        let text = chip.as_ref().map(|(t, _)| t.clone());
        if text == self.bridge.chip {
            return;
        }
        let Some(panels) = self.panels else { return };
        let tree = ctx.tree();
        let Some(menu) = node_mut::<MenuBar>(tree, panels.menu).cloned() else {
            return;
        };
        set_visible(tree, menu.bridge, chip.is_some());
        if let Some((text, connected)) = &chip {
            set_button(tree, menu.bridge, text);
            if let Some(b) = node_mut::<Button>(tree, menu.bridge) {
                let token = self.bridge.bridge.as_ref().map_or("", |b| &b.token);
                let how = if *connected {
                    "Connected"
                } else {
                    "Waiting for an AI"
                };
                b.base_mut().tooltip = format!("{how} · {token}. Click to turn the bridge off.");
                b.tint = Some(if *connected {
                    CONNECTED
                } else {
                    super::style::palette().accent
                });
            }
        }
        for (b, command) in menu.menus.iter().flat_map(|m| &m.items) {
            if *command == super::EditorCommand::ToggleBridge
                && let Some(button) = node_mut::<Button>(tree, *b)
            {
                button.set_selected(chip.is_some());
            }
        }
        self.bridge.chip = text;
    }

    /// The MCP animation tools: [`crate::animations::run`].
    fn bridge_animation(&mut self, args: &Value, op: &str, who: &str) -> Reply {
        let Some(root) = self.files_root() else {
            return Err("no game is open".into());
        };
        let args = args_of(args)?;
        let out = crate::animations::run(&root, op, &args)?;
        if op != "read" && op != "machines" {
            self.status = format!("{who} changed an animation");
        }
        Ok(json_of(&out))
    }

    fn bridge_sound(&mut self, args: &Value, op: &str, who: &str) -> Reply {
        let Some(root) = self.files_root() else {
            return Err("no game is open".into());
        };
        let args = args_of(args)?;
        let out = crate::sounds::run(&root, op, &args)?;
        if op != "read" {
            self.status = format!("{who} changed the sound mix");
        }
        Ok(json_of(&out))
    }

    /// One call, on the editor's thread. `None`: answered later (a
    /// picture, after the next draw).
    fn bridge_call(&mut self, call: &Call, ctx: &mut NodeContext) -> Option<Reply> {
        let who = call.client.as_str();
        let args = &call.args;
        let editing = || -> Result<(), String> {
            Err(
                "the game is playing: call stop_game first (game_console reaches the running game)"
                    .into(),
            )
        };
        Some(match call.op.as_str() {
            "status" => Ok(self.bridge_status()),
            "set_breakpoints" | "debug_state" | "debug_step" | "debug_eval" => {
                let canvas = game_canvas(self.viewport, &self.layout);
                let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
                self.bridge_debug(&call.op, args, who, &mut rendering)
            }
            "tree" => self.bridge_tree(args),
            "inspect" => self.bridge_inspect(args),
            "selection" => Ok(json!({ "selection": self.selection_paths() })),
            "select" => self.bridge_select(args, who),
            "run_luau" if self.game_here() => editing().map(|()| Value::Null),
            "run_luau" => self.bridge_luau(args, who, ctx),
            "animation_read" if args["machines"] == true => {
                self.bridge_animation(args, "machines", who)
            }
            "animation_read" => self.bridge_animation(args, "read", who),
            "animation_change" => {
                let op = args["op"].as_str().unwrap_or_default();
                match op {
                    "set" | "remove" | "rename" | "set_key" | "remove_key" | "move_key"
                    | "set_machine" | "remove_machine" => self.bridge_animation(args, op, who),
                    _ => Err(
                        "`op` is set, remove, rename, set_key, remove_key, move_key, \
                         set_machine or remove_machine"
                            .into(),
                    ),
                }
            }
            "skeleton_change" if self.game_here() => editing().map(|()| Value::Null),
            "skeleton_change" => skeleton_luau(args)
                .and_then(|code| self.bridge_luau(&json!({ "code": code }), who, ctx)),
            "sound_read" => self.bridge_sound(args, "read", who),
            "sound_change" => {
                let op = args["op"].as_str().unwrap_or_default();
                match op {
                    "set_group" | "remove_group" | "set_ducking" | "remove_ducking"
                    | "set_clip" | "remove_clip" => self.bridge_sound(args, op, who),
                    _ => Err(
                        "`op` is set_group, remove_group, set_ducking, remove_ducking, \
                         set_clip or remove_clip"
                            .into(),
                    ),
                }
            }
            "console" => self.bridge_console(args, who, ctx),
            "pause" => self.bridge_pause(args, who),
            "start_task" => self.bridge_start_task(args, who),
            "review" => self.bridge_review(),
            "find_path" => self.bridge_find_path(args),
            "check_scripts" => self.bridge_check_scripts(args),
            "find" => self.bridge_find_text(args, ctx.tree()),
            "replace" if self.game_here() && super::review_view::replaces(args) => {
                editing().map(|()| Value::Null)
            }
            "replace" => self.bridge_replace(args, who, ctx.tree()),
            "save_replay" => self.bridge_save_replay(args),
            "open_replay" => self.bridge_open_replay(args, ctx.render()),
            "seek" => self.bridge_seek(args, ctx.render()),
            "frames" => return self.bridge_frames(call),
            "test" => {
                let Some((game, _)) = self.project.clone() else {
                    return Some(Err("no game is open: test_game runs a game's tests".into()));
                };
                let exe = match std::env::current_exe() {
                    Ok(exe) => exe,
                    Err(e) => return Some(Err(format!("the editor cannot find itself: {e}"))),
                };
                let filter = args["filter"].as_str().map(str::to_string);
                let frames = args["frames"].as_u64();
                let unsaved = self.doc.is_dirty();
                self.output
                    .push(OutputLine::Info(format!("Bridge · {who}: Run tests")));
                let reply = call.reply.clone();
                std::thread::spawn(move || {
                    let result =
                        super::play_control::run_tests(&exe, &game, filter.as_deref(), frames);
                    let _ = reply.send(result.map(|mut report| {
                        if unsaved {
                            report["unsaved"] = json!(
                                "the open scene has unsaved changes: the files on disk were tested"
                            );
                        }
                        report
                    }));
                });
                return None;
            }
            "picture" => {
                let shapes = args["shapes"].as_bool().unwrap_or(false);
                let look = args["camera"].as_object().map(|c| {
                    let number = |k: &str| c.get(k).and_then(Value::as_f64).map(|v| v as f32);
                    let center =
                        glam::Vec2::new(number("x").unwrap_or(0.0), number("y").unwrap_or(0.0));
                    (center, number("zoom").unwrap_or(1.0))
                });
                if self.play.is_some() && (shapes || look.is_some()) {
                    self.picture_once(shapes, look);
                } else if shapes || look.is_some() {
                    return Some(Err(
                        "`shapes` and `camera` need a game running in the editor: play_game first"
                            .into(),
                    ));
                } else {
                    // The one before may still show its own camera.
                    self.put_back();
                }
                let max_side = args["max_side"].as_u64().unwrap_or(1024).clamp(64, 4096) as u32;
                let ask = PictureAsk {
                    reply: call.reply.clone(),
                    max_side,
                };
                match self.bridge.picture.lock() {
                    Ok(mut slot) => {
                        if let Some(old) = slot.replace(ask) {
                            let _ = old.reply.send(Err("another picture was asked".into()));
                        }
                        return None;
                    }
                    Err(_) => Err("the picture slot is broken".into()),
                }
            }
            "output" => {
                let last = args["last"]
                    .as_u64()
                    .unwrap_or(50)
                    .clamp(1, OUTPUT_MAX as u64) as usize;
                let from = self.output.len().saturating_sub(last);
                let lines: Vec<Value> = self.output[from..]
                    .iter()
                    .map(|l| {
                        let kind = match l {
                            OutputLine::Print(_) => "print",
                            OutputLine::Error(_) => "error",
                            OutputLine::Warning(_) => "warning",
                            OutputLine::Info(_) => "info",
                            OutputLine::Divider(_) => "play",
                        };
                        json!({ "kind": kind, "text": l.text() })
                    })
                    .collect();
                Ok(json!({
                    "lines": lines,
                    "total": self.output.len(),
                    "playing": self.game_here(),
                }))
            }
            "play" => {
                if self.game_here() {
                    return Some(Err("the game is already playing".into()));
                }
                let current = args["scene"].as_str() == Some("current");
                self.play_scene(ctx.render(), current);
                if self.game_here() {
                    // Held from the first step, so a client's frames start
                    // at the same place every time.
                    self.paused = args["held"].as_bool() == Some(true);
                    let what = self
                        .playing_scene
                        .clone()
                        .unwrap_or_else(|| "the open scene".into());
                    self.output
                        .push(OutputLine::Info(format!("Bridge · {who}: Play ({what})")));
                    Ok(self.bridge_status())
                } else {
                    Err(self.status.clone())
                }
            }
            "stop" => {
                if !self.game_here() {
                    return Some(Err("the game is not playing".into()));
                }
                self.stop(&format!("Stopped by {who} through the bridge"));
                self.output
                    .push(OutputLine::Info(format!("Bridge · {who}: Stop")));
                Ok(self.bridge_status())
            }
            "measure" => {
                let Some((game, _)) = self.project.clone() else {
                    return Some(Err(
                        "no game is open: measure_game times a game folder".into()
                    ));
                };
                let exe = match std::env::current_exe() {
                    Ok(exe) => exe,
                    Err(e) => return Some(Err(format!("the editor cannot find itself: {e}"))),
                };
                // An input script of the game's own: a path in its folder,
                // never one above or beside it.
                let input = match args["input"].as_str() {
                    None => None,
                    Some(path) => {
                        let inside = std::path::Path::new(path)
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)));
                        let file = game.join(path);
                        if !inside || !file.is_file() {
                            return Some(Err(format!(
                                "no input script at `{path}` (a path in the game folder, \
                                 like `tests/walk.input`)"
                            )));
                        }
                        Some(file)
                    }
                };
                let number = |key: &str, default: u64, min: u64, max: u64| {
                    args[key].as_u64().unwrap_or(default).clamp(min, max) as u32
                };
                let ask = crate::perf::MeasureAsk {
                    exe,
                    game,
                    scene: (args["scene"].as_str() == Some("current"))
                        .then(|| self.scene_name())
                        .flatten(),
                    input,
                    frames: number(
                        "frames",
                        u64::from(crate::perf::DEFAULT_FRAMES),
                        30,
                        u64::from(crate::perf::MEASURE_MAX_FRAMES),
                    ),
                    warmup: number("warmup", u64::from(crate::perf::DEFAULT_WARMUP), 0, 600),
                };
                self.output.push(OutputLine::Info(format!(
                    "Bridge · {who}: Measure ({} frames)",
                    ask.frames
                )));
                // The game plays in its own process: answered from a
                // thread, the editor's frames going on meanwhile.
                let reply = call.reply.clone();
                let unsaved = self.doc.is_dirty();
                std::thread::spawn(move || {
                    let _ = reply.send(crate::perf::measure_game(&ask).map(|mut result| {
                        if unsaved {
                            result["unsaved"] = json!(
                                "the open scene has unsaved changes: the files on disk were played"
                            );
                        }
                        result
                    }));
                });
                return None;
            }
            "undo" | "redo" if self.game_here() => editing().map(|()| Value::Null),
            "undo" | "redo" => {
                let undo = call.op == "undo";
                let done = if undo {
                    self.doc.undo()
                } else {
                    self.doc.redo()
                };
                match done {
                    Ok(done) => {
                        if done {
                            self.after_bridge_edit();
                            let word = if undo { "Undo" } else { "Redo" };
                            self.output
                                .push(OutputLine::Info(format!("Bridge · {who}: {word}")));
                            self.status = format!("{word} by {who}");
                        }
                        Ok(json!({
                            "done": done,
                            "can_undo": self.doc.can_undo(),
                            "can_redo": self.doc.can_redo(),
                            "unsaved": self.doc.is_dirty(),
                        }))
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            other => Err(format!("unknown op `{other}`")),
        })
    }

    /// After a change from the bridge: the panels show it, and a node
    /// gone is no longer selected.
    fn after_bridge_edit(&mut self) {
        if self.selected.is_some_and(|s| !self.doc.is_live(s)) {
            self.selected = None;
        }
        self.also.retain(|&n| self.doc.is_live(n));
        self.outline_stale = true;
        self.inspector_stale = true;
    }

    fn scene_name(&self) -> Option<String> {
        let path = self.doc.path()?;
        let root = self.files_root();
        root.as_deref()
            .and_then(|r| crate::project::project_dir(r).or(Some(r.to_path_buf())))
            .and_then(|r| crate::scene_rel_path(&r, path))
            .or_else(|| Some(path.display().to_string()))
    }

    fn selection_paths(&self) -> Vec<String> {
        self.selection()
            .into_iter()
            .map(|id| self.node_path(id))
            .collect()
    }

    pub(super) fn bridge_status(&self) -> Value {
        let stopped = self.debug_stop().map(|stop| {
            let top = stop.frames.first();
            json!({ "path": top.map(|f| &f.path), "line": top.map(|f| f.line) })
        });
        json!({
            "stopped_at": stopped,
            "game": self.project.as_ref().map(|(_, n)| n.clone()),
            "scene": self.scene_name(),
            "unsaved": self.doc.is_dirty(),
            "playing": self.game_here(),
            "playing_scene": self.play.as_ref().map(|_| {
                self.playing_scene.clone().unwrap_or_else(|| "the open scene".into())
            }),
            "selection": self.selection_paths(),
            "nodes": self.doc.outline().len(),
            "can_undo": self.doc.can_undo(),
            "can_redo": self.doc.can_redo(),
            "game_screen": self.viewport.map(|v| [v.x, v.y]),
            "status_bar": self.status,
        })
    }

    /// The node at `path` (`.` or empty: the root; `Room/Shelves`).
    /// `find_path`: in the running game as it is now, else in the scene.
    fn bridge_find_path(&self, args: &Value) -> Reply {
        let args = args_of(args)?;
        let tree = match &self.play {
            Some(play) => play.tree(),
            None if self.game_here() => {
                return Err("the game is stopped in a script: let it go on first".into());
            }
            None => self.doc.tree(),
        };
        let found = crate::ways::find_path(tree, self.doc.classes(), &args, self.play.is_some())?;
        let mut found = super::review_view::json_of(&found);
        found["in"] = json!(if self.play.is_some() {
            "the running game"
        } else {
            "the open scene"
        });
        Ok(found)
    }

    fn bridge_find(&self, path: &str) -> Result<NodeId, String> {
        let p = path.trim().trim_start_matches("./");
        let p = if p == "." { "" } else { p };
        self.doc
            .find(p)
            .filter(|&id| self.doc.is_live(id))
            .ok_or_else(|| {
                format!(
                    "no node at `{path}` (paths are from the root: `.`, `Player`, `Room/Shelves`)"
                )
            })
    }

    /// One node as the bridge shows it; `full` adds its properties,
    /// script values, groups and instance overrides.
    fn bridge_node(&self, id: NodeId, full: bool) -> Value {
        let doc = &self.doc;
        let mut node = Map::new();
        node.insert("path".into(), json!(self.node_path(id)));
        node.insert(
            "name".into(),
            json!(doc.tree().get(id).map(|n| n.name().to_string())),
        );
        node.insert("class".into(), json!(doc.class_of(id)));
        if let Some(script) = doc.script_of(id) {
            node.insert("script".into(), json!(script.path));
            if full && !script.overrides.is_empty() {
                let values: Map<String, Value> = script
                    .overrides
                    .iter()
                    .map(|(k, v)| (k.clone(), json!(ember_script::reference::literal(v))))
                    .collect();
                node.insert("script_values".into(), Value::Object(values));
            }
        }
        if let Some(scene) = doc.instance_of(id) {
            node.insert("instance".into(), json!(scene));
        }
        if doc.is_locked(id) {
            node.insert("locked".into(), json!(true));
        }
        if self.selection().contains(&id) {
            node.insert("selected".into(), json!(true));
        }
        let groups = doc.tree().groups_of(id);
        if !groups.is_empty() {
            node.insert("groups".into(), json!(groups));
        }
        if full {
            let properties: Map<String, Value> = doc
                .properties(id)
                .unwrap_or_default()
                .into_iter()
                .map(|(k, v)| (k.to_string(), json!(ember_script::reference::literal(&v))))
                .collect();
            node.insert("properties".into(), Value::Object(properties));
            let overrides: Vec<&str> = doc.overrides(id).into_iter().map(|(k, _)| k).collect();
            if !overrides.is_empty() {
                node.insert("instance_overrides".into(), json!(overrides));
            }
        }
        Value::Object(node)
    }

    fn bridge_tree(&self, args: &Value) -> Reply {
        let under = args["under"].as_str().unwrap_or(".");
        let top = self.bridge_find(under)?;
        let full = args["properties"].as_bool().unwrap_or(false);
        let mut inside = false;
        let mut top_depth = 0;
        let mut nodes = Vec::new();
        for row in self.doc.outline() {
            if row.id == top {
                inside = true;
                top_depth = row.depth;
            } else if inside && row.depth <= top_depth {
                break;
            }
            if inside {
                let mut node = self.bridge_node(row.id, full);
                node["depth"] = json!(row.depth - top_depth);
                nodes.push(node);
            }
        }
        Ok(json!({
            "scene": self.scene_name(),
            "unsaved": self.doc.is_dirty(),
            "playing": self.game_here(),
            "nodes": nodes,
        }))
    }

    fn bridge_inspect(&self, args: &Value) -> Reply {
        let path = args["path"].as_str().ok_or("`path` is missing")?;
        let id = self.bridge_find(path)?;
        let mut node = self.bridge_node(id, true);
        let connections: Vec<Value> = self
            .doc
            .connections()
            .iter()
            .filter(|c| c.from == id || c.to == id)
            .map(|c| {
                json!({
                    "from": self.node_path(c.from),
                    "signal": c.signal,
                    "to": self.node_path(c.to),
                    "method": c.method,
                })
            })
            .collect();
        node["connections"] = json!(connections);
        let children: Vec<String> = self
            .doc
            .tree()
            .children(id)
            .iter()
            .filter(|&&c| self.doc.is_live(c))
            .map(|&c| self.node_path(c))
            .collect();
        node["children"] = json!(children);
        Ok(node)
    }

    fn bridge_select(&mut self, args: &Value, who: &str) -> Reply {
        let paths: Vec<&str> = args["paths"]
            .as_array()
            .ok_or("`paths` is missing (a list; empty clears the selection)")?
            .iter()
            .map(|p| p.as_str().ok_or("`paths` holds strings"))
            .collect::<Result<_, _>>()?;
        let ids: Vec<NodeId> = paths
            .iter()
            .map(|p| self.bridge_find(p))
            .collect::<Result<_, _>>()?;
        self.select(ids.first().copied());
        for &id in ids.iter().skip(1) {
            if !self.selection().contains(&id) {
                self.toggle_selected(id);
            }
        }
        self.outline_stale = true;
        self.inspector_stale = true;
        let shown = self.selection_paths();
        self.output.push(OutputLine::Info(format!(
            "Bridge · {who}: selected {}",
            if shown.is_empty() {
                "nothing".to_string()
            } else {
                shown.join(", ")
            }
        )));
        Ok(json!({ "selection": shown }))
    }

    /// A Luau chunk on the open scene, with the `editor` table: all it
    /// changes is one undo step.
    fn bridge_luau(&mut self, args: &Value, who: &str, ctx: &mut NodeContext) -> Reply {
        let code = args["code"].as_str().ok_or("`code` is missing")?;
        if code.trim().is_empty() {
            return Err("`code` is empty".into());
        }
        let scene_before = self.doc.path().map(std::path::Path::to_path_buf);
        let mark = self.doc.history_mark();
        let open = self.open_texts(ctx.tree());
        let (reply, replaced) = crate::find::lending(open, || {
            let canvas = game_canvas(self.viewport, &self.layout);
            let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
            self.run_console(code, &mut rendering)
        });
        self.take_changes(ctx.tree(), &replaced, Some(who));
        let same_scene = self.doc.path() == scene_before.as_deref();
        if same_scene {
            self.doc.group_since(mark);
        }
        let changed = same_scene && self.doc.undo_stack().len() > mark;
        self.after_bridge_edit();
        let first = code.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        let more = if code.trim().lines().count() > 1 {
            " …"
        } else {
            ""
        };
        let what = match (&reply.error, changed) {
            (Some(_), _) => "failed",
            (None, true) => "one undo step",
            (None, false) => "no change",
        };
        let line = format!("Bridge · {who}: Luau `{}`{more} — {what}", clip(first, 60));
        self.output.push(if reply.error.is_some() {
            OutputLine::Warning(line)
        } else {
            OutputLine::Info(line)
        });
        if changed {
            self.status = format!("{who} changed the scene: Cmd+Z undoes it");
        }
        Ok(json!({
            "printed": reply.printed,
            "value": reply.value,
            "error": reply.error,
            "undo_step": changed,
            "scene": self.scene_name(),
            "opened_another_scene": !same_scene,
            "unsaved": self.doc.is_dirty(),
        }))
    }

    /// A line in the running game (D2's console).
    fn bridge_console(&mut self, args: &Value, who: &str, ctx: &mut NodeContext) -> Reply {
        if !self.game_here() {
            return Err(
                "no game is playing: call play_game first (run_luau edits the scene)".into(),
            );
        }
        let code = args["code"].as_str().ok_or("`code` is missing")?;
        let before = self.output.len();
        let reply = {
            let canvas = game_canvas(self.viewport, &self.layout);
            let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
            self.run_console(code, &mut rendering)
        };
        let errors: Vec<String> = self.output[before.min(self.output.len())..]
            .iter()
            .filter(|l| matches!(l, OutputLine::Error(_)))
            .map(|l| l.text().to_string())
            .collect();
        self.output.push(OutputLine::Info(format!(
            "Bridge · {who}: console `{}`",
            clip(code.lines().next().unwrap_or(""), 60)
        )));
        Ok(json!({
            "printed": reply.printed,
            "value": reply.value,
            "error": reply.error,
            "script_errors": errors,
        }))
    }

    /// After the preview is drawn: the picture a client asked for, of
    /// the viewport (the edit view, or the game while playing).
    pub(super) fn serve_picture(&self, ctx: &mut DrawContext) {
        let Ok(mut slot) = self.bridge.picture.lock() else {
            return;
        };
        let Some(ask) = slot.take() else { return };
        let area = self.layout.preview();
        let shows = match &self.play {
            Some(_) => format!(
                "the running game ({})",
                self.playing_scene
                    .clone()
                    .unwrap_or_else(|| "the open scene".into())
            ),
            None => format!(
                "the edit view of {}",
                self.scene_name().unwrap_or_else(|| "the open scene".into())
            ),
        };
        let reply = match ctx.render().read_back(area) {
            Some(image) => {
                let (w, h) = (image.width(), image.height());
                let image = crate::bridge::shrink(image, ask.max_side);
                crate::bridge::png_bytes(&image).map(|png| {
                    json!({
                        "png": crate::bridge::base64(&png),
                        "width": image.width(),
                        "height": image.height(),
                        "screen_pixels": [w, h],
                        "shows": shows,
                    })
                })
            }
            None => Err("this editor cannot read its pixels back".into()),
        };
        let _ = ask.reply.send(reply);
    }
}

/// `text` cut to `max` characters, with `…` when cut.
fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// The arguments of a call, by name.
pub(super) fn args_of(args: &Value) -> Result<crate::animations::Args, String> {
    let Value::Object(given) = args else {
        return Err("the arguments are an object".into());
    };
    let own = |(k, v): (&String, &Value)| (k.clone(), variant_of(v));
    Ok(given.iter().map(own).collect())
}

fn variant_of(v: &Value) -> Variant {
    match v {
        Value::Null => Variant::Nil,
        Value::Bool(b) => Variant::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Variant::Int(i),
            None => Variant::Float(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => Variant::String(s.clone()),
        Value::Array(a) => Variant::Array(a.iter().map(variant_of).collect()),
        Value::Object(o) => {
            Variant::Map(o.iter().map(|(k, v)| (k.clone(), variant_of(v))).collect())
        }
    }
}

fn json_of(v: &Variant) -> Value {
    match v {
        Variant::Bool(b) => json!(b),
        Variant::Int(i) => json!(i),
        Variant::Float(f) => json!(f),
        Variant::String(s) | Variant::ObjectRef(s) => json!(s),
        Variant::Vec2(v) => json!([v.x, v.y]),
        Variant::Color(c) => json!([c.r, c.g, c.b, c.a]),
        Variant::Array(a) => Value::Array(a.iter().map(json_of).collect()),
        Variant::Map(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), json_of(v))).collect()),
        _ => Value::Null,
    }
}

/// `skeleton_change` as the editor script call it stands for.
fn skeleton_luau(args: &Value) -> Result<String, String> {
    // A quoted Rust string reads as the same string in Luau.
    let text = |key: &str| {
        args[key]
            .as_str()
            .map(|s| format!("{s:?}"))
            .ok_or_else(|| format!("`{key}` is needed, a string"))
    };
    let number = |key: &str| {
        args[key]
            .as_f64()
            .ok_or_else(|| format!("`{key}` is needed, a number"))
    };
    Ok(match args["op"].as_str().unwrap_or_default() {
        "make_mesh" => match args["spacing"].as_f64() {
            Some(s) => format!("return editor.make_mesh({}, {s})", text("node")?),
            None => format!("return editor.make_mesh({})", text("node")?),
        },
        "paint_weight" => format!(
            "return editor.paint_weight({}, {}, {}, {}, {}, {})",
            text("node")?,
            text("bone")?,
            number("x")?,
            number("y")?,
            number("radius")?,
            number("amount")?
        ),
        "save_skin" => format!(
            "return editor.save_skin({}, {})",
            text("node")?,
            text("name")?
        ),
        "import_spine" => match args["folder"].as_str() {
            Some(folder) => format!("return editor.import_spine({}, {folder:?})", text("json")?),
            None => format!("return editor.import_spine({})", text("json")?),
        },
        _ => return Err("`op` is make_mesh, paint_weight, save_skin or import_spine".into()),
    })
}
