//! The Luau API reference (v0.3 U2, ADR-068): every global, engine
//! table function and node method a script can call, with its
//! signature and what it does, and the built-in nodes' properties read
//! from the `ClassDB`.
//!
//! [`ENTRIES`] is checked against the running VM (`tests/it/reference.rs`):
//! a function the engine registers without an entry here, or an entry
//! for one it does not register, fails the tests. [`markdown`] writes
//! the page, committed as `crates/ember-script/API.md`, with every
//! class the game can use (scene and UI); the `ember` facade's tests
//! (`tests/script_api.rs`, which see both) fail when that file or
//! [`SIGNALS`] is stale (`make script-api` writes it again).

use ember_core::{ClassDB, Variant};
use ember_scene::class_db::ClassDbNodes;
use std::fmt::Write;

/// Where a function lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// A global function (`vec2(x, y)`).
    Global,
    /// A function of an engine table (`input.pressed`).
    Table(&'static str),
    /// A method of a node handle (`h:get_node`).
    Node,
    /// A method of one built-in class (`timer:start`, v0.4 Q2).
    Class(&'static str),
}

/// One documented function.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub scope: Scope,
    pub name: &'static str,
    /// Its arguments and result, as a script writes the call.
    pub signature: &'static str,
    pub doc: &'static str,
}

const fn global(name: &'static str, signature: &'static str, doc: &'static str) -> Entry {
    Entry {
        scope: Scope::Global,
        name,
        signature,
        doc,
    }
}

const fn table(
    t: &'static str,
    name: &'static str,
    signature: &'static str,
    doc: &'static str,
) -> Entry {
    Entry {
        scope: Scope::Table(t),
        name,
        signature,
        doc,
    }
}

const fn node(name: &'static str, signature: &'static str, doc: &'static str) -> Entry {
    Entry {
        scope: Scope::Node,
        name,
        signature,
        doc,
    }
}

const fn class(
    of: &'static str,
    name: &'static str,
    signature: &'static str,
    doc: &'static str,
) -> Entry {
    Entry {
        scope: Scope::Class(of),
        name,
        signature,
        doc,
    }
}

/// The engine tables, in the order the page lists them.
pub const TABLES: &[(&str, &str)] = &[
    (
        "input",
        "The game's actions (`actions.ron`) and the pointer.",
    ),
    ("tree", "The scene tree: finding, spawning, scenes, pause."),
    ("audio", "Sounds."),
    (
        "physics",
        "Asking what is there. World points; bodies are where the last physics step left them.",
    ),
    (
        "replay",
        "Replays (ADR-161): the run's input, seed and saves in a file that the editor plays again. Typed text is not recorded.",
    ),
    ("time", "The tree's clock."),
    (
        "task",
        "Code that waits without stopping the game (ADR-166): cutscenes, attacks in steps, tutorials. A task belongs to the script that started it: it stands still while the node is paused, is dropped with it, and its errors are the script's. Luau's own `coroutine` library is there too. See docs/guides/tasks.md.",
    ),
    (
        "paint",
        "Drawing from a script (ADR-166), in its `draw(self)`: a function the engine calls once a frame, after everything has moved. Places are in the node's own space (a UI control's from its top left); what it draws lies over the node and under its children, and stays until the next `draw`. Colours are `{ r =, g =, b =, a = }`, white without one; an `outline` is how wide the shape's line is, filled without one. See docs/guides/drawing.md.",
    ),
    (
        "perf",
        "The profiler (v0.4 D3): where the last frame's time went, in milliseconds. Reading it turns it on; the editor's Profiler tab shows the same.",
    ),
    (
        "window",
        "The game's window: windowed or fullscreen (ADR-093), and the part of it a phone's notch, rounded corners and home bar leave clear (v0.5 H2).",
    ),
    (
        "app",
        "The app's life (v0.5 H3, ADR-123): in the background or not, focused or not, and how long it was away. A script hears the changes in its own functions: `app_paused(self)` (save here: a phone or a browser may close the game without another frame), `app_resumed(self, away)` (seconds away, wall clock), `app_focus(self, focused)` and `app_quit(self)` (the window is closing: its last frame).",
    ),
    (
        "clipboard",
        "The system clipboard. What the player pastes is `input.pasted()`.",
    ),
    (
        "files",
        "Text files: a save written to the player's Downloads folder (a download on the web), and files the player drops on the window or picks on the web.",
    ),
    (
        "storage",
        "The game's saves: `localStorage` on the web, a file per key natively (ADR-080). Works outside callbacks too.",
    ),
    (
        "saves",
        "The save kit on the same store (ADR-094): each save checked, with rolling backups, a version and steps from older ones, and a save code to copy or keep as a file. Works outside callbacks too.",
    ),
    (
        "procgen",
        "Procedural generation (v0.5 G1, ADR-121): seeds, noise, random streams and scatters. Pure and deterministic: the same seed gives the same numbers every run, native and web, and any chunk of a world can be made alone from (seed, coordinates). A seed is a whole number from 0 to 4294967295; a stream is a name (`\"trees\"`), so each part of the world has its own numbers. Works outside callbacks too. See docs/guides/procedural-generation.md.",
    ),
    (
        "assets",
        "The game's own files (v0.5 E1): whether one is there, before loading it.",
    ),
    (
        "plugins",
        "The game's plugins (ADR-144): which are on, and what the game set on them in the editor's Plugins dialog. A plugin that does not ship is off in an exported game. Works outside callbacks too. See docs/guides/plugins.md.",
    ),
];

/// Every function a script can call.
pub const ENTRIES: &[Entry] = &[
    global(
        "vec2",
        "vec2(x: number, y: number) → vector",
        "A 2D point or direction (a Luau `vector`: `v.x`, `v.y`, `+`, `*`).",
    ),
    global(
        "float",
        "float(x: number) → any",
        "In `export`: makes a field a float, so `float(0)` can later hold `0.5`.",
    ),
    global(
        "int",
        "int(x: number) → any",
        "In `export`: makes a field an integer. An error for a number that is not whole.",
    ),
    global(
        "print",
        "print(…)",
        "Writes its arguments, tab-separated, to the Output panel (stdout in the player).",
    ),
    global(
        "require",
        "require(\"scripts/name\") → any",
        "Another file's result, run once and shared. Files under `scripts/`, or in a plugin that is on (`require(\"plugins/dev-tool/menu\")`), but not a plugin's `editor/` folder; `.luau` may be left off. A cycle is an error.",
    ),
    table(
        "plugins",
        "enabled",
        "plugins.enabled(id: string) → boolean",
        "Whether the plugin `id` (its folder's name under `plugins/`) is on in this game. `false` in an exported game for a plugin that does not ship.",
    ),
    table(
        "plugins",
        "settings",
        "plugins.settings(id: string) → { [string]: any }?",
        "The plugin's settings by name, each at the game's value or its default (`plugins.settings(\"dev-tool\").open_key`). Read-only. `nil` when the plugin is off.",
    ),
    table(
        "plugins",
        "list",
        "plugins.list() → { { id: string, name: string, version: string } }",
        "The plugins that are on, by id.",
    ),
    table(
        "input",
        "pressed",
        "input.pressed(action: string) → boolean",
        "The action went down this frame.",
    ),
    table(
        "input",
        "down",
        "input.down(action: string) → boolean",
        "The action is held.",
    ),
    table(
        "input",
        "released",
        "input.released(action: string) → boolean",
        "The action went up this frame.",
    ),
    table(
        "input",
        "axis",
        "input.axis(negative: string, positive: string) → number",
        "-1 to 1 from two actions: anything in between from a stick.",
    ),
    table(
        "input",
        "vector",
        "input.vector(left: string, right: string, up: string, down: string) → vector",
        "A direction of length at most 1 from four actions.",
    ),
    table(
        "input",
        "pointer",
        "input.pointer() → vector",
        "The mouse or first touch, in screen units.",
    ),
    table(
        "input",
        "pointer_world",
        "input.pointer_world() → vector",
        "The pointer in world units, through the camera.",
    ),
    table(
        "input",
        "touches",
        "input.touches() → { { id: number, position: vector, phase: string, control: any } }",
        "Every finger on the screen. `phase` is `started`, `moved`, `held`, `ended` or `cancelled`. `control` is true for a finger a `TouchButton` or `TouchJoystick` holds. Empty for a mouse, unless the project's `mouse_touch` makes it a finger.",
    ),
    table(
        "input",
        "gestures",
        "input.gestures() → { { kind: string, phase: string, position: vector, start: vector, delta: vector, velocity: vector, speed: number, scale: number, direction: string? } }",
        "This frame's gestures from the fingers no touch control holds. `kind` is `tap`, `double_tap`, `long_press`, `swipe`, `drag`, `pinch` or `pan`. A drag, pinch or pan has `phase` `started`, then `changed` each frame it moves, then `ended`; the others come once, `ended`. `position` is the finger (two fingers: their middle), `start` where it began, `delta` a drag's or pan's move this frame (a swipe's whole move), `velocity` and `speed` a swipe's in units a second, `direction` a swipe's (`left`, `right`, `up`, `down`), `scale` a pinch's size against its start.",
    ),
    table(
        "input",
        "gesture",
        "input.gesture(kind: string) → any",
        "The first gesture of `kind` this frame (as in `gestures()`), or `nil`: `if input.gesture(\"double_tap\") then zoom() end`.",
    ),
    table(
        "input",
        "to_world",
        "input.to_world(point: vector) → vector",
        "A point in screen units, like a finger's `position`, in world units through the camera: `pointer_world()` for any point.",
    ),
    table(
        "input",
        "pasted",
        "input.pasted() → string?",
        "The text the player pasted this frame (Cmd or Ctrl+V, or the browser's paste), or `nil`. A focused text field takes it on its own.",
    ),
    table(
        "input",
        "key_down",
        "input.key_down(key: string) → boolean",
        "Whether a key is held, by name (`\"F\"`, `\"Space\"`, `\"1\"`, `\"F5\"`, `\"LeftShift\"`), not through an action: for dev keys and tools. A game's controls belong in actions, which players can rebind.",
    ),
    table(
        "input",
        "key_pressed",
        "input.key_pressed(key: string) → boolean",
        "Whether a key went down this frame (see `key_down`).",
    ),
    table(
        "input",
        "key_released",
        "input.key_released(key: string) → boolean",
        "Whether a key came up this frame (see `key_down`).",
    ),
    table(
        "input",
        "button_down",
        "input.button_down(button: string) → boolean",
        "Whether a pad button is held, by name: `South`, `East`, `West`, `North`, `LeftBumper`, `RightBumper`, `LeftTrigger`, `RightTrigger`, `Select`, `Start`, `LeftThumb`, `RightThumb`, `DPadUp`, `DPadDown`, `DPadLeft`, `DPadRight`.",
    ),
    table(
        "input",
        "button_pressed",
        "input.button_pressed(button: string) → boolean",
        "Whether a pad button went down this frame.",
    ),
    table(
        "input",
        "button_released",
        "input.button_released(button: string) → boolean",
        "Whether a pad button came up this frame.",
    ),
    table(
        "input",
        "mouse_down",
        "input.mouse_down(button: string?) → boolean",
        "Whether a mouse button is held: `\"left\"` (the default), `\"right\"` or `\"middle\"`.",
    ),
    table(
        "input",
        "mouse_pressed",
        "input.mouse_pressed(button: string?) → boolean",
        "Whether a mouse button went down this frame.",
    ),
    table(
        "input",
        "mouse_released",
        "input.mouse_released(button: string?) → boolean",
        "Whether a mouse button came up this frame.",
    ),
    table(
        "input",
        "typed",
        "input.typed() → string",
        "The text typed this frame, as the keyboard's layout made it (`é`, shifted symbols), without Backspace, Enter or other keys: `\"\"` when nothing was typed. A focused `TextInput` takes it too.",
    ),
    table(
        "input",
        "rumble",
        "input.rumble(strength: number?, ms: number?)",
        "Rumbles the gamepads: `strength` 0 to 1 (0.5), for `ms` milliseconds (120, at most 5000), after this frame. Natively on Linux and Windows, in Chromium browsers on the web; nothing elsewhere. A phone shakes with `app.vibrate`.",
    ),
    table(
        "input",
        "strength",
        "input.strength(action: string) → number",
        "How strongly an action is held, 0 to 1: 1 from a key or a button, how far a bound stick is pushed past the map's dead zone.",
    ),
    table(
        "input",
        "stick",
        "input.stick(side: string) → vector",
        "The `\"left\"` or `\"right\"` stick, each part -1 to 1, `y` down like the screen, with no dead zone. With several pads, the one pushed furthest.",
    ),
    table(
        "input",
        "trigger",
        "input.trigger(side: string) → number",
        "How far the `\"left\"` or `\"right\"` trigger is pulled, 0 to 1.",
    ),
    table(
        "input",
        "gamepads",
        "input.gamepads() → { string }",
        "The names of the pads plugged in, oldest first; empty without one. Every pad drives the same actions. In a browser a pad shows once one of its buttons is pressed.",
    ),
    table(
        "tree",
        "find",
        "tree.find(path: string) → Node?",
        "A node by path from the scene's root, or `nil`.",
    ),
    table(
        "tree",
        "group",
        "tree.group(name: string) → { Node }",
        "The nodes in a group, in the order they joined it.",
    ),
    table(
        "tree",
        "spawn",
        "tree.spawn(scene: string, parent: Node?) → Node",
        "Instances an `.escene` under `parent` (default: the running node). It is readied at the end of the pass.",
    ),
    table(
        "tree",
        "new",
        "tree.new(class: string, props: { [string]: any }?, parent: Node?) → Node",
        "A node of a built-in (or the game's) class made without a scene file: `tree.new(\"Sprite\", { texture = \"art/bit.png\", position = vec2(4, 8) }, self)`. Each property is checked like `node.key = value`; `name` names it and `script` gives it a script. Without `parent` it waits, not drawn or run, until `parent:add_child(node)` (or `node:free()`). Readied at the end of the pass.",
    ),
    table(
        "tree",
        "focus",
        "tree.focus(control: Node?)",
        "Gives a UI control (a `TextInput`, a `Button`) the keyboard focus, as a click would, from the next frame of its `UiRoot`; `nil` drops the focus.",
    ),
    table(
        "tree",
        "change_scene",
        "tree.change_scene(scene: string)",
        "Replaces the running scene at the end of the frame.",
    ),
    table(
        "tree",
        "quit",
        "tree.quit()",
        "Ends the game at the end of the frame.",
    ),
    table(
        "tree",
        "set_paused",
        "tree.set_paused(paused: boolean)",
        "Pauses the tree: only nodes whose process mode comes out `always` run; bodies and areas stand still.",
    ),
    table(
        "tree",
        "is_paused",
        "tree.is_paused() → boolean",
        "Whether the tree is paused.",
    ),
    table(
        "tree",
        "set_time_scale",
        "tree.set_time_scale(scale: number)",
        "Multiplies every `dt` and the clock: 0.5 is slow motion. Negative is 0.",
    ),
    table(
        "tree",
        "time_scale",
        "tree.time_scale() → number",
        "The time scale (1 by default).",
    ),
    table(
        "tree",
        "after",
        "tree.after(seconds: number, fn: () -> ())",
        "Runs `fn` once, after that much game time, as this node's script. It waits while the node is paused, and is dropped with it.",
    ),
    table(
        "tree",
        "keep",
        "tree.keep(node: Node)",
        "Takes the node out of the scene, with its children, so it outlives `tree.change_scene` and runs before the scene. From the end of the pass. Its place is then in the world's, not its old parent's. An error for the scene's root, or a second kept node of one name.",
    ),
    table(
        "tree",
        "kept",
        "tree.kept(name: string) → Node?",
        "The kept node of that name, in any scene; `nil` if there is none.",
    ),
    table(
        "tree",
        "view_size",
        "tree.view_size() → vector",
        "The size of the screen in screen units, the ones of `input.pointer()` and of a `CanvasLayer`: what a HUD needs to stay at the bottom of a taller window.",
    ),
    table(
        "tree",
        "set_shadows",
        "tree.set_shadows(on: boolean)",
        "Turns every light's shadows off (`false`) or back on, through scene changes: for a game's settings or a slow machine. A `Light2D` casts them only if its own `shadows` are on.",
    ),
    table(
        "tree",
        "shadows",
        "tree.shadows() → boolean",
        "Whether lights may cast shadows (`true` unless turned off).",
    ),
    table(
        "audio",
        "play",
        "audio.play(clip: string, volume: number?, pitch: number?, options: { group: string?, at: any, near: number?, reach: number? }?) → any",
        "Plays a sound file once and gives back that sound: `sound:stop()`, `sound:set_volume(v)` (0 to 1), `sound:is_playing()`. `pitch` is how fast and high (1 is normal). Clips load on first use and stay loaded. `group` is a volume group of `sound.emix`; without it the mix file says, else `effects`. `at` (a vec2 of the world) gives it a place: quieter farther from the listener and to the side it is on, full within `near` pixels and silent from `reach` on (else as its group says). `sound:set_position(v)` moves it.",
    ),
    table(
        "input",
        "last_device",
        "input.last_device() → string",
        "What the player used last: `\"keyboard\"` (the mouse's buttons too), `\"gamepad\"` or `\"touch\"`. For button prompts.",
    ),
    table(
        "input",
        "bindings",
        "input.bindings(action: string) → any",
        "What triggers an action, as lists of names (`keys` as `key_down` takes them). `nil` for an action the game does not have.",
    ),
    table(
        "audio",
        "is_ready",
        "audio.is_ready(clip: string) → boolean",
        "Loads the clip and says whether it can play now. The web decodes in the background, and a `play` before that is skipped.",
    ),
    table(
        "audio",
        "set_group_volume",
        "audio.set_group_volume(group: string, volume: number)",
        "The player's volume of a volume group (`music`, `effects`, `voice` or one of `sound.emix`), 0 to 1, over the level the mix gives it. What is playing follows. A game keeps it in its saves.",
    ),
    table(
        "audio",
        "group_volume",
        "audio.group_volume(group: string) → number",
        "The player's volume of a group (1 until set).",
    ),
    table(
        "audio",
        "set_master_volume",
        "audio.set_master_volume(volume: number)",
        "The volume of every sound and music, 0 to 1.",
    ),
    table(
        "audio",
        "master_volume",
        "audio.master_volume() → number",
        "The volume of every sound and music (1 by default).",
    ),
    table(
        "physics",
        "ray",
        "physics.ray(from: vector, to: vector, mask: any) → any",
        "The first body on the line, or `nil`: `hit.node`, `hit.point`, `hit.normal` (the side it hit, pointing back) and `hit.distance`. `mask` is the collision layers to meet (all by default).",
    ),
    table(
        "physics",
        "at_point",
        "physics.at_point(point: vector, opts: { mask: number?, areas: boolean?, except: Node?, angle: number? }?) → { Node }",
        "The nodes at a world point, such as the one under the mouse: bodies, tile maps and matter, as `ray` meets them. Each is there once, in tree order. `opts` takes `mask` (the collision layers to meet, all by default), `areas` (`true`: an `Area2D` counts too), `except` (a node to leave out, such as `self`) and `angle` (how far a rectangle is turned, in degrees).",
    ),
    table(
        "physics",
        "in_circle",
        "physics.in_circle(center: vector, radius: number, opts: { mask: number?, areas: boolean?, except: Node?, angle: number? }?) → { Node }",
        "The nodes a circle touches: who is in a blast. Lists and options as `at_point`.",
    ),
    table(
        "physics",
        "in_rect",
        "physics.in_rect(center: vector, size: vector, opts: { mask: number?, areas: boolean?, except: Node?, angle: number? }?) → { Node }",
        "The nodes that overlap a rectangle of `size` round `center`, turned by the option `angle`. One that only lies against it does not count. Lists and options as `at_point`.",
    ),
    table(
        "physics",
        "cast_circle",
        "physics.cast_circle(from: vector, to: vector, radius: number, opts: { mask: number?, areas: boolean?, except: Node?, angle: number? }?) → any",
        "The first thing a circle meets on its way, or `nil`: a table as `ray`'s, where `distance` is how far the circle went and `point` where the two touch. One that starts in something meets it there: `distance` 0, `point` at `from`, `normal` back along the way. What it only touches, such as the floor under it, stops it when it goes into it. Options as `at_point`.",
    ),
    table(
        "physics",
        "cast_rect",
        "physics.cast_rect(from: vector, to: vector, size: vector, opts: { mask: number?, areas: boolean?, except: Node?, angle: number? }?) → any",
        "The same for a rectangle of `size`, turned by the option `angle`: does this box fit through there?",
    ),
    table(
        "physics",
        "wind_at",
        "physics.wind_at(position: vector) → vector",
        "The wind at a world point, in pixels a second: the sum of the scene's `WindZone2D`s, gusts and swirls included (v0.5 W1). `vec2(0, 0)` without one.",
    ),
    table(
        "physics",
        "gust_at",
        "physics.gust_at(position: vector) → number",
        "How strong the gust is at a world point, 0 (calm) to 1 (a full gust): what a rustle or a sway can follow.",
    ),
    table(
        "replay",
        "record",
        "replay.record() → boolean",
        "Keep this run, to save it. Call it in the first scene's `ready`: `false` once a frame has passed without it. It records up to an hour.",
    ),
    table(
        "replay",
        "save",
        "replay.save(name: string?) → boolean",
        "Save the run so far as `<name>.ereplay`: a file on desktop, a download on the web. `false` if the run is not recorded.",
    ),
    table(
        "time",
        "now",
        "time.now() → number",
        "Seconds since the tree started, scaled.",
    ),
    table(
        "time",
        "delta",
        "time.delta() → number",
        "This step's `dt`.",
    ),
    table(
        "time",
        "frame",
        "time.frame() → number",
        "Frames since the tree started.",
    ),
    table(
        "time",
        "real_delta",
        "time.real_delta() → number",
        "This step's seconds before the time scale: it keeps going while `tree.set_time_scale(0)` freezes the game (a hit-stop), for a script's own timers.",
    ),
    table(
        "time",
        "real_now",
        "time.real_now() → number",
        "Seconds of real time the tree has run, the time scale aside.",
    ),
    table(
        "task",
        "start",
        "task.start(fn: (...any) -> (), …) → any",
        "Runs `fn` with the other arguments as a task: now, until its first wait. Gives the task back, for `task.stop` and `task.is_running`.",
    ),
    table(
        "task",
        "stop",
        "task.stop(t: any)",
        "Ends a task where it waits. Nothing happens for one that is over. A task that stops itself goes on until its next wait: write `return` instead.",
    ),
    table(
        "task",
        "is_running",
        "task.is_running(t: any) → boolean",
        "Whether the task is not over: it runs or waits.",
    ),
    table(
        "task",
        "wait",
        "task.wait(seconds: number?) → number",
        "In a task: goes on after that much game time, or in the next frame without `seconds`. Returns the `dt` of the frame it goes on in, as `process` gets it.",
    ),
    table(
        "task",
        "wait_signal",
        "task.wait_signal(source: any, signal: string, timeout: number?) → (boolean, ...any)",
        "In a task: goes on when `source` (a node, or a path from this one) emits the signal. Returns `true` and the signal's arguments, or `false` once `timeout` seconds have passed.",
    ),
    table(
        "task",
        "wait_until",
        "task.wait_until(done: () -> boolean, timeout: number?) → boolean",
        "In a task: goes on once `done()` is true, asked now and then every frame. Returns `true`, or `false` once `timeout` seconds have passed.",
    ),
    table(
        "paint",
        "line",
        "paint.line(from: vector, to: vector, color: any, width: number?)",
        "A straight line, 1 wide without `width`.",
    ),
    table(
        "paint",
        "polyline",
        "paint.polyline(points: { vector }, color: any, opts: { width: number?, end_width: number?, end_color: any, closed: boolean?, joint: string?, cap: string?, dash: number?, gap: number?, dash_offset: number? }?)",
        "A line through a list of points. `opts` takes `width`, `end_width`, `end_color`, `closed`, `joint` (`\"Sharp\"`, `\"Bevel\"`, `\"Round\"`), `cap` (`\"Flat\"`, `\"Square\"`, `\"Round\"`), `dash`, `gap` and `dash_offset`, as a `Line2D` has them.",
    ),
    table(
        "paint",
        "rect",
        "paint.rect(center: vector, size: vector, color: any, outline: number?)",
        "A rectangle.",
    ),
    table(
        "paint",
        "circle",
        "paint.circle(center: vector, radius: number, color: any, outline: number?)",
        "A circle.",
    ),
    table(
        "paint",
        "arc",
        "paint.arc(center: vector, radius: number, from: number, to: number, color: any, width: number?)",
        "A part of a circle's line between two angles, in radians: 0 is right, and more goes clockwise. A cooldown, a gauge.",
    ),
    table(
        "paint",
        "polygon",
        "paint.polygon(points: { vector }, color: any, outline: number?)",
        "The shape between a list of points. It may bend inwards, but not cross itself.",
    ),
    table(
        "paint",
        "text",
        "paint.text(text: any, pos: vector, color: any, opts: { size: number?, align: string?, font: string? }?)",
        "Text, its top at `pos`; a line break starts a new line. `opts` takes `size` (16), `align` (`\"Left\"`, `\"Center\"`, `\"Right\"` of `pos`) and `font` (a file).",
    ),
    table(
        "paint",
        "picture",
        "paint.picture(path: string, center: vector, opts: { size: vector?, color: any, region_position: vector?, region_size: vector?, flip_h: boolean?, flip_v: boolean?, filter: string? }?)",
        "A picture from a file. `opts` takes `size` (its own without one), `color` (a tint), `region_position` and `region_size` (a part of it, in its pixels), `flip_h`, `flip_v` and `filter` (`\"Nearest\"` keeps pixel art sharp; it is set for the file, wherever it shows).",
    ),
    table(
        "paint",
        "place",
        "paint.place(pos: vector?, rotation: number?, scale: any)",
        "Moves, turns (radians) and scales everything drawn after it in this `draw`. Without arguments it is back to the node's own space.",
    ),
    table(
        "paint",
        "size",
        "paint.size() → vector",
        "How big the node is in its own space: a control's laid-out size, a sprite's picture. `vec2(0, 0)` for a node without a size.",
    ),
    table(
        "perf",
        "frame",
        "perf.frame() → any",
        "The last frame: `total`, `scripts`, `physics`, `process`, `ui` and `draw` in milliseconds (the CPU's), `fps`, `draw_calls` (requests to the renderer) and `nodes`. Zeros until a frame has been timed.",
    ),
    table(
        "perf",
        "scripts",
        "perf.scripts(n: number?) → { { path: string, ms: number, calls: number } }",
        "The scripts that ran in the last frame, slowest first (the first `n`). A handler a script ran counts for its own script.",
    ),
    table(
        "perf",
        "slowest",
        "perf.slowest() → { path: string, ms: number, calls: number }?",
        "The last frame's slowest script, or `nil`.",
    ),
    table(
        "perf",
        "stop",
        "perf.stop()",
        "Turn the profiler off again (reading turns it on).",
    ),
    table(
        "perf",
        "clock",
        "perf.clock() → number?",
        "Seconds from a fixed start, to time a piece of code: `local t = perf.clock()`… `perf.clock() - t`. `nil` on the web before the window opened.",
    ),
    table(
        "window",
        "set_fullscreen",
        "window.set_fullscreen(on: boolean)",
        "Fullscreen (`true`) or a window, after this frame. On the web, after the player's next click or key if the page may not yet. The editor's Play stays in its window.",
    ),
    table(
        "window",
        "is_fullscreen",
        "window.is_fullscreen() → boolean",
        "Whether the game fills the screen. On the web, Escape leaves fullscreen and this sees it.",
    ),
    table(
        "app",
        "time_away",
        "app.time_away() → number",
        "Seconds the game was last away (wall clock): from its last pause to when it came back, so far while paused, and before any pause, from when it last ran to its start (0 the first time). A sapling grows by it.",
    ),
    table(
        "app",
        "now",
        "app.now() → number?",
        "Seconds since 1970 (the wall clock), for times kept in a save: `planted_at = app.now()`. The player can set the clock back: treat a time earlier than the saved one as no time.",
    ),
    table(
        "app",
        "is_paused",
        "app.is_paused() → boolean",
        "Whether the game is in the background: a hidden tab, a minimised window (macOS), a phone's home screen.",
    ),
    table(
        "app",
        "is_focused",
        "app.is_focused() → boolean",
        "Whether the game's window or tab has the keyboard.",
    ),
    table(
        "app",
        "vibrate",
        "app.vibrate(ms: number?)",
        "Shakes the phone for `ms` milliseconds (40 by default, at most 5000), after this frame. Android browsers only for now; nothing elsewhere.",
    ),
    table(
        "app",
        "platform",
        "app.platform() → string",
        "Where the game runs: `\"web\"` (any browser, a phone's too), `\"macos\"`, `\"windows\"`, `\"linux\"`, `\"ios\"` or `\"android\"`.",
    ),
    table(
        "app",
        "is_touch",
        "app.is_touch() → boolean",
        "Whether the screen is a touch screen: a phone, a browser on a touch device, a finger seen, or the project's mouse playing a finger.",
    ),
    table(
        "window",
        "safe_area",
        "window.safe_area() → { position: vector, size: vector, top: number, right: number, bottom: number, left: number }",
        "The part of the screen no notch, rounded corner or home bar covers, in screen units (those of `tree.view_size()` and a `CanvasLayer`): `position` and `size` as vectors, and how far in each side is. The whole screen on a desktop, unless the project's phone preview is on. A `UiRoot` keeps its controls inside it by itself.",
    ),
    table(
        "window",
        "orientation",
        "window.orientation() → string",
        "`\"portrait\"` when the screen is taller than wide, else `\"landscape\"`.",
    ),
    table(
        "clipboard",
        "copy",
        "clipboard.copy(text: string)",
        "Puts `text` on the system clipboard after this frame: a save code to paste elsewhere. On the web, after the player's next click or key if the page may not yet.",
    ),
    table(
        "files",
        "export",
        "files.export(name: string, text: string)",
        "Saves `text` as a file after this frame: in the player's Downloads folder (never over a file: `save (2).txt`), or as a download on the web. Only a file name, no folder.",
    ),
    table(
        "files",
        "exported",
        "files.exported() → (string?, string?)",
        "On the frame after `files.export`: where the file went (its path, or its name on the web), or why it failed. `nil, nil` on other frames.",
    ),
    table(
        "files",
        "pick",
        "files.pick(accept: string?) → boolean",
        "Opens the browser's file picker (`accept`, e.g. `\".txt\"`) and answers `true`; the file comes in through `files.opened()`. Answers `false` on the desktop, where there is no picker: ask the player to drop the file on the window.",
    ),
    table(
        "files",
        "opened",
        "files.opened() → { { name: string, text: string } }",
        "The text files the player dropped on the window or picked this frame, oldest first. Files over 4 MB or not text are left out.",
    ),
    table(
        "saves",
        "setup",
        "saves.setup(options: { version: number?, backups: number?, every: number?, migrate: any })",
        "Once, before the first save: the data's `version` (1), how many `backups` each slot keeps (3, at most 9), how many writes from one backup to the next (`every`, 1; the first write of a session always makes one), and `migrate`, the function that makes each version from the one before: `{ [2] = function(d) d.wings = {} end }`.",
    ),
    table(
        "saves",
        "write",
        "saves.write(slot: string, data: any) → boolean",
        "Writes `data` (what `storage` carries) to `slot` (1 to 56 letters, digits, `-` or `_`), sealed with a checksum and the version. The save before it rolls back as backup 1 when one is due. `false` when the write failed.",
    ),
    table(
        "saves",
        "read",
        "saves.read(slot: string) → (any, any)",
        "The newest save of `slot` that is whole, brought up to the version through `migrate`; else its first whole backup, and `damaged` is `true` (the damaged one is kept as `<slot>.bad`). `nil, false` when there is none. A save made by a newer build is not read, and stays as a backup.",
    ),
    table(
        "saves",
        "backup",
        "saves.backup(slot: string, n: number) → any",
        "Backup `n` of `slot` (1 is the newest), brought up to the version: to show its play time or level before restoring it.",
    ),
    table(
        "saves",
        "restore",
        "saves.restore(slot: string, n: number) → boolean",
        "Puts backup `n` back in `slot`. What was in the slot becomes backup 1, so nothing is lost.",
    ),
    table(
        "saves",
        "erase",
        "saves.erase(slot: string) → boolean",
        "Removes the slot, its backups and its damaged copy: a \"delete this save\" button.",
    ),
    table(
        "saves",
        "code",
        "saves.code(slot: string) → string?",
        "The save of `slot` as one line (`EMBER1.…`), to copy (`clipboard.copy`) or keep as a file (`files.export`).",
    ),
    table(
        "saves",
        "import",
        "saves.import(slot: string, code: string) → (boolean, string?)",
        "Writes a save code (pasted, or a file's text) into `slot`; spaces and line breaks in it do not matter. The save it replaces becomes backup 1. `false` and why when it is damaged, another game's, or from a newer build.",
    ),
    table(
        "storage",
        "get",
        "storage.get(key: string, default: any) → any",
        "A saved value, or `default` (`nil`) when there is none.",
    ),
    table(
        "storage",
        "set",
        "storage.set(key: string, value: any) → boolean",
        "Saves a number, string, bool, vector or table of them; `nil` removes. `false` when the write failed.",
    ),
    table(
        "storage",
        "remove",
        "storage.remove(key: string) → boolean",
        "Removes a saved value. `false` when the write failed.",
    ),
    table(
        "storage",
        "has",
        "storage.has(key: string) → boolean",
        "Whether a value is saved under `key`.",
    ),
    table(
        "procgen",
        "code",
        "procgen.code(seed: number) → string",
        "The seed as a short code to show and share: `\"3F7K-Q2M\"`.",
    ),
    table(
        "procgen",
        "seed",
        "procgen.seed(text: string) → number",
        "A seed from what a player typed: a code (any case, dashes skipped), a whole number, or any other text, hashed (`\"snowy pines\"`).",
    ),
    table(
        "procgen",
        "noise",
        "procgen.noise(seed: number, stream: string, opts: any) → any",
        "A smooth noise field. `opts`: `kind` (`\"Gradient\"` or `\"Value\"`), `scale` (the biggest bumps' size in world units, 100), `octaves` (3), `lacunarity` (2), `gain` (0.5), `ridged`, `warp` (world units), `amplitude` (1), `offset` (0), `flats` (`{ vec2(x, half_width) }` held level) and `flat_blend` (48). Its methods: `n:sample(x)` (1D, the value is `offset + amplitude × noise`, the noise in -1..1), `n:sample2(x, y)`, `n:slope(x, h?)` (rise per world unit), `n:fill(x0, step, count) → {number}` (a chunk's row).",
    ),
    table(
        "procgen",
        "random",
        "procgen.random(seed: number, stream: string, x: number?, y: number?) → any",
        "A random generator of the stream, or of its whole coordinates `x` (and `y`): a chunk's own. Its methods: `r:next()` (0 to 1), `r:range(a, b)`, `r:int(a, b)` (both ends in), `r:chance(p) → bool`, `r:pick(weights) → index?` (from 1).",
    ),
    table(
        "procgen",
        "hash",
        "procgen.hash(seed: number, stream: string, x: number, y: number?) → number",
        "One number from 0 to 1 for whole coordinates, or text keys (`\"tree:12:3\"`, v0.5 E1): the same every time, in any order, native and web.",
    ),
    table(
        "procgen",
        "scatter",
        "procgen.scatter(seed: number, stream: string, opts: any) → any",
        "Kinds placed by rules, with spacing. `opts.kinds`: a list of `{ name, radius, weight, height, slope, relief, depth, mask, mask_range, age, age_bias }`, each range a `vec2(min, max)` and `mask` a noise. `opts`: `mode` (`\"Line\"` or `\"Area\"`), `ground` (a noise: the ground's y), `tries` (4), `cell`, `relief_reach` (96), `slope_step` (4), `keep_out` (`{ vec2(from, to) }`). Its method `s:points(x0, x1, y0?, y1?)` gives `{ x, y, kind, name, age, radius, roll, id }`s, sorted; two stretches that meet give what their whole gives.",
    ),
    table(
        "procgen",
        "cover",
        "procgen.cover(ground: any, x: number, depth: number, max_slope: number, wind: number?) → number",
        "How deep snow or sand lies at `x` on `ground` (a noise): `depth` on flat ground, none from `max_slope` up, more on the side away from the `wind` (-1 to 1, toward +x when above 0).",
    ),
    table(
        "procgen",
        "flattest",
        "procgen.flattest(ground: any, x0: number, x1: number, width: number, step: number?) → number?",
        "Where the flattest `width`-wide stretch of `ground` (a noise) between `x0` and `x1` starts, checked every `step` (8): a spot for a cabin. `nil` when the range is too narrow.",
    ),
    table(
        "assets",
        "exists",
        "assets.exists(path: string) → boolean",
        "Whether the game has a file at `path` (from the game folder: `\"art/hero.png\"`), without loading it.",
    ),
    node(
        "get_node",
        "h:get_node(path: string) → Node?",
        "A node by path from `h` (`\"Gun\"`, `\"../Hud/Score\"`), or `nil`.",
    ),
    node(
        "call",
        "h:call(method: string, …) → any",
        "Runs another scripted node's function with the arguments; its first result.",
    ),
    node(
        "reparent",
        "h:reparent(parent: Node)",
        "Moves the node under `parent` and leaves it where it is on screen. `add_child` keeps its own `position` instead.",
    ),
    node(
        "duplicate",
        "h:duplicate() → Node",
        "A copy of the node and its children, as new nodes with the same properties: their scripts start afresh. Put it in with `add_child`. A node cannot copy itself from its own callback.",
    ),
    node(
        "to_local",
        "h:to_local(point: vector) → vector",
        "A world point as seen from the node.",
    ),
    node(
        "to_global",
        "h:to_global(point: vector) → vector",
        "A point of the node's own space in the world.",
    ),
    node(
        "global_rotation",
        "h:global_rotation() → number",
        "How far the node is turned in the world, in radians.",
    ),
    node(
        "disconnect",
        "h:disconnect(source: Node, signal: string, method: string) → boolean",
        "Takes back a `connect` of `h`'s function `method` to `source`'s `signal`, one from the scene file too. `false` if there was none.",
    ),
    node(
        "has_property",
        "h:has_property(name: string) → boolean",
        "Whether the node has the property `name`, or its script exports it.",
    ),
    node(
        "emit",
        "h:emit(signal: string, …)",
        "Emits a signal the script declares in `signals = { … }`.",
    ),
    node(
        "connect",
        "h:connect(source: Node, signal: string, method: string)",
        "Calls `h`'s function `method` when `source` (a node or a path from `h`) emits `signal`.",
    ),
    node(
        "free",
        "h:free()",
        "Removes the node and its children at the end of the pass.",
    ),
    node(
        "add_child",
        "h:add_child(node: Node)",
        "Puts `node` under this one, last: a node from `tree.new`, or one moved from elsewhere in the tree. Readied at the end of the pass.",
    ),
    node(
        "is_valid",
        "h:is_valid() → boolean",
        "Whether the node is still in the tree.",
    ),
    node(
        "set_process_mode",
        "h:set_process_mode(mode: string)",
        "`\"inherit\"` (the default), `\"pausable\"` or `\"always\"`: whether the node runs while the tree is paused. `\"disabled\"` stops it and everything under it, paused tree or not (the editor's pause toggle). Children inherit it.",
    ),
    node(
        "process_mode",
        "h:process_mode() → string",
        "The node's own mode: `\"inherit\"`, `\"pausable\"`, `\"always\"` or `\"disabled\"`. Saved in the scene.",
    ),
    node(
        "move_and_slide",
        "h:move_and_slide() → boolean",
        "A `KinematicBody2D` moves by its `velocity` for this step, sliding along what it hits. Whether it hit anything.",
    ),
    node(
        "is_on_floor",
        "h:is_on_floor() → boolean",
        "A `KinematicBody2D` touched a floor in its last `move_and_slide`.",
    ),
    node(
        "is_on_wall",
        "h:is_on_wall() → boolean",
        "A `KinematicBody2D` touched a wall in its last `move_and_slide`.",
    ),
    node(
        "is_on_ceiling",
        "h:is_on_ceiling() → boolean",
        "A `KinematicBody2D` touched a ceiling in its last `move_and_slide`.",
    ),
    node(
        "node_name",
        "h:node_name() → string",
        "The node's name in the scene.",
    ),
    node(
        "parent",
        "h:parent() → Node?",
        "The node above, or `nil` for the root.",
    ),
    node(
        "children",
        "h:children() → { Node }",
        "The nodes right under it, in order.",
    ),
    node(
        "global_position",
        "h:global_position() → vector",
        "Where the node is in the world, its parents' places counted.",
    ),
    node(
        "groups",
        "h:groups() → { string }",
        "The groups the node is in.",
    ),
    node(
        "is_in_group",
        "h:is_in_group(name: string) → boolean",
        "Whether the node is in the group.",
    ),
    node(
        "add_to_group",
        "h:add_to_group(name: string) → boolean",
        "Puts the node in a group. `false` if it was in it already.",
    ),
    node(
        "remove_from_group",
        "h:remove_from_group(name: string) → boolean",
        "Takes the node out of a group. `false` if it was not in it.",
    ),
    node(
        "material_param",
        "h:material_param(name: string) → any",
        "A node that draws (`Sprite`, `Shape2D`, `ScreenEffect`, …): its material's parameter, as set or the shader's default.",
    ),
    node(
        "set_material_param",
        "h:set_material_param(name: string, value: any)",
        "Sets its material's parameter (`sprite:set_material_param(\"progress\", 0.5)`); `nil` puts back the shader's default. An error for a name or a kind the shader does not have.",
    ),
    class(
        "Timer",
        "start",
        "timer:start(seconds: number?)",
        "Counts down from the start: `seconds` (kept as its `wait_time`), or its `wait_time`.",
    ),
    class("Timer", "stop", "timer:stop()", "Stops it; no `timeout`."),
    class(
        "Timer",
        "time_left",
        "timer:time_left() → number",
        "Seconds to the next `timeout`; 0 when stopped.",
    ),
    class(
        "Tween",
        "play",
        "tween:play()",
        "Plays it from the start. A `from` left empty starts where the property is now. Its `property` may name a material's parameter: `tween.property = \"material_params/progress\"`.",
    ),
    class(
        "Tween",
        "stop",
        "tween:stop()",
        "Stops it where it is; no `tween_finished`.",
    ),
    class(
        "Tween",
        "is_playing",
        "tween:is_playing() → boolean",
        "Whether it is moving (or about to).",
    ),
    class(
        "AnimationPlayer",
        "play",
        "player:play(name: string?, options: { blend: number?, from: number?, speed: number?, layer: number?, weight: number? }?)",
        "Plays an animation of its file from the start; the one already playing goes on, a paused one goes on where it is. `blend` crossfades over that many seconds. `from` is in seconds, `speed` is kept as its `speed`. `layer` (0 is the base) covers the layers below by `weight` (0 to 1), in the properties it keys. An error for a name the file does not have.",
    ),
    class(
        "AnimationPlayer",
        "stop",
        "player:stop(options: { layer: number?, blend: number? }?)",
        "Stops everything and its sounds; values stay as they are. With `layer`, only that one; a layer above the base gives back what it covered, over `blend` seconds.",
    ),
    class(
        "AnimationPlayer",
        "pause",
        "player:pause(layer: number?)",
        "Holds where it is; `play` goes on.",
    ),
    class(
        "AnimationPlayer",
        "seek",
        "player:seek(seconds: number, layer: number?)",
        "Goes to a time in the current animation and shows it, calling no method and starting no sound.",
    ),
    class(
        "AnimationPlayer",
        "is_playing",
        "player:is_playing(layer: number?) → boolean",
        "Whether the clock of that layer, or of any, is running.",
    ),
    class(
        "AnimationPlayer",
        "current",
        "player:current(layer: number?) → string",
        "The animation playing or paused; `\"\"` when stopped.",
    ),
    class(
        "AnimationPlayer",
        "time",
        "player:time(layer: number?) → number",
        "Seconds into the current animation.",
    ),
    class(
        "AnimationPlayer",
        "start_machine",
        "player:start_machine(name: string, options: { layer: number?, blend: number?, weight: number? }?)",
        "Runs a state machine of its file: its first state, then whatever its transitions say. The one already running goes on; `play` on the same layer ends it. An error for a name the file does not have.",
    ),
    class(
        "AnimationPlayer",
        "state",
        "player:state(layer: number?) → string",
        "The state that layer's machine is in; `\"\"` without one.",
    ),
    class(
        "AnimationPlayer",
        "set_param",
        "player:set_param(name: string, value: any)",
        "Sets what machine transitions ask about; `nil` unsets it.",
    ),
    class(
        "AnimationPlayer",
        "param",
        "player:param(name: string) → any",
        "What `set_param` set, or `nil`.",
    ),
    class(
        "AnimationPlayer",
        "trigger",
        "player:trigger(name: string)",
        "Pulls a trigger: it stays pulled until a transition takes it.",
    ),
    class(
        "StateMachine",
        "go",
        "machine:go(state: string)",
        "Goes to that state at the end of this frame, whatever the transitions say. The state it is in starts over. An error for a state the machine does not have.",
    ),
    class(
        "StateMachine",
        "state",
        "machine:state() → string",
        "The state it is in; `\"\"` before its first step.",
    ),
    class(
        "StateMachine",
        "time",
        "machine:time() → number",
        "Seconds in that state. Transitions ask about it as `time`.",
    ),
    class(
        "StateMachine",
        "set_param",
        "machine:set_param(name: string, value: any)",
        "Sets what the transitions ask about; `nil` unsets it.",
    ),
    class(
        "StateMachine",
        "param",
        "machine:param(name: string) → any",
        "What `set_param` set, or `nil`.",
    ),
    class(
        "StateMachine",
        "trigger",
        "machine:trigger(name: string)",
        "Pulls a trigger: it stays pulled until a transition takes it.",
    ),
    class(
        "Bone2D",
        "reset_pose",
        "bone:reset_pose()",
        "Goes back to the rest pose, or without one to the pose it had when the game started.",
    ),
    class(
        "AnimatedSprite",
        "play",
        "sprite:play(clip: string?)",
        "Plays a clip: another one from its start, the one playing goes on undisturbed. An error for a clip it does not have.",
    ),
    class(
        "AnimatedSprite",
        "restart",
        "sprite:restart()",
        "Plays the clip again from its first frame.",
    ),
    class(
        "AnimatedSprite",
        "stop",
        "sprite:stop()",
        "Stops on the clip's first frame.",
    ),
    class(
        "AnimatedSprite",
        "is_playing",
        "sprite:is_playing() → boolean",
        "Whether the clip is moving.",
    ),
    class(
        "AnimatedSprite",
        "is_finished",
        "sprite:is_finished() → boolean",
        "Whether a clip that does not loop has reached its end.",
    ),
    class(
        "AnimatedSprite",
        "slice",
        "sprite:slice(name: string) → any",
        "The Aseprite slice `name` at the frame shown, as `{ x, y, w, h }` in the sprite's own pixels (turned with `flip_h`, `flip_v` and `centered`): a hit box to give a `CollisionShape2D`. A slice with a nine-patch centre adds `left`, `top`, `right`, `bottom`: the margins. `nil` when the sprite has no such slice or its `frames` is not an Aseprite file.",
    ),
    class(
        "Particles2D",
        "restart",
        "particles:restart(keep: boolean?)",
        "Clears the particles and emits again: how a `one_shot` fires once more. With `keep` true the particles alive stay and the random pattern goes on, so a one-shot fires again while its last burst is still in the air.",
    ),
    class(
        "Particles2D",
        "burst",
        "particles:burst(count: number, at: vector?)",
        "Sends `count` particles out at its next step, emitting or not, without clearing those alive: from `at` (a world `vec2`) or the node, through its `emission_shape`. No more than its pool has free (`amount` minus those alive).",
    ),
    class(
        "AudioPlayer",
        "play",
        "sound:play()",
        "Plays its clip from the start, over any playing.",
    ),
    class(
        "AudioPlayer",
        "stop",
        "sound:stop()",
        "Stops the last one played.",
    ),
    class(
        "MusicPlayer",
        "play",
        "music:play()",
        "Starts it, over `fade_in`. Its `volume` may change while it plays.",
    ),
    class(
        "MusicPlayer",
        "stop",
        "music:stop()",
        "Stops it, over `fade_out`.",
    ),
    class(
        "MusicPlayer",
        "is_playing",
        "music:is_playing() → boolean",
        "Whether it plays, or is waiting for its clip.",
    ),
    class(
        "CarvableSprite",
        "carve_circle",
        "sprite:carve_circle(center: vector, radius: number) → number",
        "Cuts a disc: `center` a world position, `radius` in the picture's pixels. Returns the pixels cut. The texture, the collision and any split follow before the frame is drawn.",
    ),
    class(
        "CarvableSprite",
        "carve_polygon",
        "sprite:carve_polygon(points: { vector }) → number",
        "Cuts inside a polygon: `points` a list of world positions (3 or more). Returns the pixels cut.",
    ),
    class(
        "CarvableSprite",
        "carve_line",
        "sprite:carve_line(from: vector, to: vector, width: number) → number",
        "Cuts a line `width` picture pixels wide between two world positions, round at the ends: a saw. A line right across splits the sprite.",
    ),
    class(
        "CarvableSprite",
        "carve_wedge",
        "sprite:carve_wedge(apex: vector, dir_a: vector, dir_b: vector) → number",
        "Cuts the wedge between two rays from `apex` (world), out to the picture's edge: a felling notch. The opening must be under 180°.",
    ),
    class(
        "CarvableSprite",
        "bite",
        "sprite:bite(point: vector, direction: vector, depth: number, width: number) → number",
        "One axe stroke: from `point` (world) along `direction`, at the first solid pixel, cuts a V `width` pixels wide and `depth` deep. 0 when it meets nothing.",
    ),
    class(
        "CarvableSprite",
        "pixel_solid",
        "sprite:pixel_solid(x: number, y: number) → boolean",
        "Whether the picture's pixel `(x, y)` is still there (from the top-left, in the picture's pixels).",
    ),
    class(
        "CarvableSprite",
        "count_solid",
        "sprite:count_solid(x: number, y: number, w: number, h: number) → number",
        "The solid pixels left in a rectangle of the picture: how thick the hinge between two cuts is.",
    ),
    class(
        "CarvableSprite",
        "to_pixel",
        "sprite:to_pixel(point: vector) → vector",
        "A world position as a position in the picture, in its pixels from the top-left: what `pixel_solid` and `count_solid` take. `sprite:pixel_solid(p.x, p.y)` says whether a click hit wood.",
    ),
    class(
        "CarvableSprite",
        "area",
        "sprite:area() → number",
        "The solid pixels left.",
    ),
    class(
        "Camera2D",
        "shake",
        "camera:shake(intensity: number, seconds: number)",
        "Shakes the view by up to `intensity` world units, fading out. A stronger shake goes on.",
    ),
    class(
        "NoiseLayer",
        "sample",
        "layer:sample(x: number) → number",
        "Its 1D value at `x`, with the scene's `WorldSeed`: `offset + amplitude × noise`, its flat stretches held level.",
    ),
    class(
        "NoiseLayer",
        "sample2",
        "layer:sample2(x: number, y: number) → number",
        "Its 2D value at `(x, y)`, with the scene's `WorldSeed`.",
    ),
    class(
        "NoiseLayer",
        "noise",
        "layer:noise() → any",
        "The layer as it is now, as a `procgen.noise`: fast to sample in a loop (a chunk's cells).",
    ),
    class(
        "Scatter2D",
        "points",
        "scatter:points(x0: number, x1: number, y0: number?, y1: number?) → { any }",
        "The points its `ScatterKind`s place from `x0` to `x1` (and `y0` to `y1` for an Area), each `{ x, y, kind, name, age, radius, roll, id }` (`kind` from 1, `id` a stable string to save what happened to it). Any stretch gives what the whole world has there: ask for each new chunk.",
    ),
    class(
        "WorldSeed",
        "code",
        "world:code() → string",
        "Its seed as a short code to show and share: `\"3F7K-Q2M\"`.",
    ),
    class(
        "WorldSeed",
        "set_text",
        "world:set_text(text: string) → number",
        "Sets its seed from what a player typed (a code, a number or any text) and gives it. The layers and scatters follow from the next frame.",
    ),
    class(
        "TileMap",
        "set_cell",
        "map:set_cell(x: number, y: number, tile: string) → boolean",
        "Puts `tile` (a symbol like `#` or a tile's name) in cell `x`, `y`; `nil` or an empty text empties it. Autotile terrain around it takes the tiles it calls for. Whether anything changed; cells outside the map are left alone.",
    ),
    class(
        "TileMap",
        "get_cell",
        "map:get_cell(x: number, y: number) → string?",
        "The symbol in cell `x`, `y`, or `nil` when it is empty or outside the map.",
    ),
    class(
        "TileMap",
        "erase_cell",
        "map:erase_cell(x: number, y: number) → boolean",
        "Empties cell `x`, `y` (autotiles around it follow). Whether anything changed.",
    ),
    class(
        "TileMap",
        "fill_rect",
        "map:fill_rect(x: number, y: number, w: number, h: number, tile: string) → number",
        "Puts `tile` in the `w` × `h` cells from `x`, `y` (`nil` empties them). How many cells changed.",
    ),
    class(
        "TileMap",
        "cells_in_rect",
        "map:cells_in_rect(x: number, y: number, w: number, h: number) → any",
        "The used cells of the `w` × `h` cells from `x`, `y`, row by row: `{ x, y, tile }` each.",
    ),
    class(
        "TileMap",
        "world_to_cell",
        "map:world_to_cell(position: vector) → (number?, number?)",
        "The cell under a position in the map's parent space (the world, for a map at the top). `nil` outside the map.",
    ),
    class(
        "TileMap",
        "cell_to_world",
        "map:cell_to_world(x: number, y: number) → vector",
        "The parent-space position of cell `x`, `y`'s top-left corner.",
    ),
    class(
        "TileMap",
        "cell_center",
        "map:cell_center(x: number, y: number) → vector",
        "The parent-space position of cell `x`, `y`'s centre.",
    ),
    class(
        "ChunkedTileMap",
        "set_cell",
        "map:set_cell(x: number, y: number, tile: string) → boolean",
        "As on a `TileMap`, for any cell, left of and above cell 0 too. On a chunk not made yet it is kept and used when the chunk is made. Inside a `chunk_needed` handler it is part of what the chunk is made of, not an edit.",
    ),
    class(
        "ChunkedTileMap",
        "get_cell",
        "map:get_cell(x: number, y: number) → string?",
        "The symbol in cell `x`, `y`; for a chunk not held, only what an edit put there.",
    ),
    class(
        "ChunkedTileMap",
        "erase_cell",
        "map:erase_cell(x: number, y: number) → boolean",
        "Empties cell `x`, `y`, as on a `TileMap`.",
    ),
    class(
        "ChunkedTileMap",
        "fill_rect",
        "map:fill_rect(x: number, y: number, w: number, h: number, tile: string) → number",
        "Fills the `w` × `h` cells from `x`, `y`, as on a `TileMap`: the fast way to make a chunk in `chunk_needed`.",
    ),
    class(
        "ChunkedTileMap",
        "cells_in_rect",
        "map:cells_in_rect(x: number, y: number, w: number, h: number) → any",
        "The known used cells of the rectangle, as on a `TileMap` (at most a million cells looked at).",
    ),
    class(
        "ChunkedTileMap",
        "world_to_cell",
        "map:world_to_cell(position: vector) → (number, number)",
        "The cell under a position in the map's parent space. Never `nil`: the map has no edge.",
    ),
    class(
        "ChunkedTileMap",
        "cell_to_world",
        "map:cell_to_world(x: number, y: number) → vector",
        "The parent-space position of cell `x`, `y`'s top-left corner (counted from the origin cell, which moves when the camera goes far).",
    ),
    class(
        "ChunkedTileMap",
        "cell_center",
        "map:cell_center(x: number, y: number) → vector",
        "The parent-space position of cell `x`, `y`'s centre.",
    ),
    class(
        "ChunkedTileMap",
        "chunk_of",
        "map:chunk_of(x: number, y: number) → (number, number)",
        "The chunk holding cell `x`, `y`.",
    ),
    class(
        "ChunkedTileMap",
        "chunk_rect",
        "map:chunk_rect(cx: number, cy: number) → (number, number, number, number)",
        "The cells of chunk `cx`, `cy`.",
    ),
    class(
        "ChunkedTileMap",
        "is_chunk_loaded",
        "map:is_chunk_loaded(cx: number, cy: number) → boolean",
        "Whether chunk `cx`, `cy` is held now.",
    ),
    class(
        "ChunkedTileMap",
        "loaded_chunks",
        "map:loaded_chunks() → any",
        "The chunks held now, as vectors (`c.x`, `c.y`), sorted.",
    ),
    class(
        "ChunkedTileMap",
        "edited_chunks",
        "map:edited_chunks() → any",
        "The chunks with edits (cells changed since they were made), as vectors, sorted.",
    ),
    class(
        "ChunkedTileMap",
        "origin_cell",
        "map:origin_cell() → (number, number)",
        "The cell at the map's own (0, 0). It moves by whole chunks when the camera goes far (`rebase_distance`), and the world moves back with it.",
    ),
    class(
        "SurfaceLayer2D",
        "dig",
        "layer:dig(x: number, amount: number, width: number?) → number",
        "Takes up to `amount` pixels of snow off the columns `width` pixels wide around world x (loose snow first, then packed); no `width`: the one column at `x`. Returns how much it took, in square pixels. Steep edges slide (`repose`).",
    ),
    class(
        "SurfaceLayer2D",
        "add",
        "layer:add(x: number, amount: number, width: number?) → number",
        "Adds up to `amount` pixels of loose snow around world x, up to `max_depth`. Returns how much it added, in square pixels.",
    ),
    class(
        "SurfaceLayer2D",
        "press",
        "layer:press(x: number, amount: number, width: number?) → number",
        "Presses up to `amount` pixels of loose snow down around world x: a footprint or a track. `press_keep` of it stays, packed (drawn in `pressed_color`). Returns how far the surface went down, in square pixels.",
    ),
    class(
        "SurfaceLayer2D",
        "set_depth",
        "layer:set_depth(x: number, depth: number, width: number?)",
        "Sets the columns around world x to `depth` pixels of loose snow. Inside a `surface_needed` handler it sets the starting depth, not an edit.",
    ),
    class(
        "SurfaceLayer2D",
        "fall",
        "layer:fall(amount: number) → boolean",
        "Adds `amount` pixels of loose snow to every column held, up to `max_depth`: snowfall. Less than an eighth of a pixel is carried to the next call, so a weather script can call it every frame with `rate * dt`. True if any column changed.",
    ),
    class(
        "SurfaceLayer2D",
        "depth_at",
        "layer:depth_at(x: number) → number",
        "The snow's depth at world x, in pixels (0 where nothing is held).",
    ),
    class(
        "SurfaceLayer2D",
        "packed_at",
        "layer:packed_at(x: number) → number",
        "The packed part of the depth at world x, in pixels.",
    ),
    class(
        "SurfaceLayer2D",
        "surface_y",
        "layer:surface_y(x: number) → number?",
        "The world y of the top of the snow at world x (of the ground where there is none); `nil` where nothing is held or there is no ground.",
    ),
    class(
        "SurfaceLayer2D",
        "ground_y",
        "layer:ground_y(x: number) → number?",
        "The world y of the ground under the snow at world x.",
    ),
    class(
        "SurfaceLayer2D",
        "column_at",
        "layer:column_at(x: number) → number?",
        "The column under world x: a whole number that never moves (columns are `column_width` pixels from the map's first cell).",
    ),
    class(
        "SurfaceLayer2D",
        "column_x",
        "layer:column_x(column: number) → number?",
        "The world x of a column's middle: to set depths in a `surface_needed` handler.",
    ),
    class(
        "Matter2D",
        "put",
        "matter:put(name: string, at: vector, size: vector) → number",
        "Fills the box from world position `at`, `size` pixels wide and high, with the matter called `name`; what was there is gone. Returns how many pixels it wrote. Soil and stone are as cold as their depth makes them (`ground_temperature`, `frost_depth`). The names: air, smoke, steam, flame, soil, loose soil, turf, clay, gravel, mud, stone, dry wood, fresh wood, char, ember, ash, fresh snow, snow, packed snow, ice, water.",
    ),
    class(
        "Matter2D",
        "pour",
        "matter:pour(name: string, at: vector, radius: number) → number",
        "Puts matter in the open pixels of a disc: a bucket of water, a shovel emptied. What is solid stays. Soil comes out loose and thawed: it heaps. Returns how many pixels it wrote.",
    ),
    class(
        "Matter2D",
        "dig_circle",
        "matter:dig_circle(at: vector, radius: number, hard: any) → any",
        "Takes what is loose out of a disc: snow, slush, water, ash, thawed soil. With `hard` it takes ice, stone, wood and frozen soil too. Returns how many pixels of each came out, by name: `{ snow = 12, ash = 3 }`.",
    ),
    class(
        "Matter2D",
        "press_snow",
        "matter:press_snow(x: number, width: number, from: number?) → number",
        "Presses the top of the snow down, `width` pixels wide around world x: a boot, a sled's runner. Pressed snow is packed: it carries weight and melts slower. `from` is a world y: snow higher than that is left alone. Returns how many pixels packed.",
    ),
    class(
        "Matter2D",
        "layer_soil",
        "matter:layer_soil(x: number?, width: number?) → number",
        "Gives the soil its layers by depth: a dark mat of roots, earth, lighter clay, then gravel, with stones from the clay down. All of it, or `width` pixels from world x on. Call it once, after the soil is put. Returns how many pixels of soil it found.",
    ),
    class(
        "Matter2D",
        "matter_at",
        "matter:matter_at(at: vector) → any",
        "What is at a world position: `name` (as in `put`, and also slush, frozen soil, frozen wood and tinder, laid wood that takes a spark), `water` (0 to 1), `degrees` (Celsius), `melted` (0 to 1) and, for soil, its `layer`: earth, turf, clay or gravel. `nil` outside the box.",
    ),
    class(
        "Matter2D",
        "top_y",
        "matter:top_y(x: number, from: number?) → number?",
        "The world y of the first thing at world x that rests on something: the ground, snow, a log. Falling flakes do not count. A body does not count either, but snow that lies on one does: `from`, a world y, looks from there down, for what is under a tree.",
    ),
    class(
        "Matter2D",
        "count_matter",
        "matter:count_matter(name: string, at: vector?, size: vector?) → number",
        "How many pixels of a material there are. Dry and fresh wood are one material, as are fresh and settled snow. It looks at every pixel, so not every frame. With `at` and `size`, only in that box, and by the names of `matter_at`: `\"ember\"`, `\"tinder\"`.",
    ),
    class(
        "Matter2D",
        "lay",
        "matter:lay(sprite: Node, water: any, fuel: any) → number",
        "Lays the wood of a `CarvableSprite` down as live pixels, where and as it is turned now: a log on a fire. It keeps its own colours till it burns, and falls as what is under it burns away. The sprite stays: free it. Where something solid is, nothing is laid. `water` is 0 (dry) to 1; 0.4 is a tree felled today, which only smokes. `fuel` is how long it burns, 0 to 1 (0.7); under 0.3 it is tinder, like bark: only that takes a spark. Returns how many pixels it laid.",
    ),
    class(
        "Matter2D",
        "room_under",
        "matter:room_under(sprite: Node) → number?",
        "How many pixels a `CarvableSprite` could go down from where it is before it meets something solid: 0 where it lies on something. `nil` where something is in its way now. To show where a piece will come to lie.",
    ),
    class(
        "Matter2D",
        "spark",
        "matter:spark(at: vector, radius: number?) → boolean",
        "A spark lands: one pixel of dry tinder or char within `radius` pixels (1) begins to glow. `false` when nothing there takes it: wet bark, a log.",
    ),
    class(
        "Matter2D",
        "blow",
        "matter:blow(at: vector, radius: number, hard: any)",
        "Blows on the embers in a disc, for this frame: they glow hotter, burn faster, light the wood beside them and flame up. `hard` is 0 to 1 (1). Call it each physics step for as long as somebody blows.",
    ),
    class(
        "NavMap2D",
        "path",
        "nav:path(from: vector, to: vector) → { vector }?",
        "The way between two world points: both, and the corners between them, pulled tight. `nil` when there is none. From a little inside a wall, as a body that leans on it is, the way first leads out.",
    ),
    class(
        "NavMap2D",
        "path_near",
        "nav:path_near(from: vector, to: vector) → { vector }?",
        "As `path`, but where there is no way it goes as near as one can get. `nil` only on a map without any free place.",
    ),
    class(
        "NavMap2D",
        "can_walk",
        "nav:can_walk(point: vector) → boolean",
        "Whether one can stand at a world point: on the map, and `agent_radius` away from everything in the way.",
    ),
    class(
        "NavMap2D",
        "nearest",
        "nav:nearest(point: vector) → vector?",
        "The place nearest to a world point where one can stand, such as where to go for a click on a wall. `nil` on a map without any.",
    ),
    class(
        "NavMap2D",
        "refresh",
        "nav:refresh(center: vector?, size: vector?)",
        "Reads the scene again, before the map's next answer: in the box of `size` round the world point `center`, where something came, went or moved, or all of it. Call it without either after a change of the map's own properties or place.",
    ),
    class(
        "NavMap2D",
        "set_cost",
        "nav:set_cost(center: vector, size: vector, cost: number)",
        "What walking costs in a box of the world: 1 is plain ground, 2 is twice as slow, 0.5 a road, 0 blocks; up to 1000. It counts for the cells whose middle is in the box, and stays through `refresh`. Grid mode only.",
    ),
    class(
        "NavAgent2D",
        "go_to",
        "agent:go_to(point: vector)",
        "Walks to a world point from the next physics step on, round the walls of its map and clear of the other agents. It emits `arrived` there, or `blocked` when there is no way. Calling it again changes where it goes.",
    ),
    class(
        "NavAgent2D",
        "follow",
        "agent:follow(node: Node | string)",
        "Walks after a node (or the node at a path) until `stop`, and waits `stop_distance` from it while it stands. `arrived` each time it has come up to it.",
    ),
    class(
        "NavAgent2D",
        "stop",
        "agent:stop()",
        "Stops where it is and forgets where it was going. No signal.",
    ),
    class(
        "NavAgent2D",
        "is_walking",
        "agent:is_walking() → boolean",
        "Whether it is on its way: not stopped, arrived or blocked.",
    ),
    class(
        "NavAgent2D",
        "is_blocked",
        "agent:is_blocked() → boolean",
        "Whether there is no way to where it was sent. It stands, and goes on by itself when the map has a way again.",
    ),
    class(
        "NavAgent2D",
        "way",
        "agent:way() → { vector }",
        "The world points still before it, the next one first. Empty when it stands.",
    ),
    class(
        "NavAgent2D",
        "problem",
        "agent:problem() → string",
        "Why it is blocked, in words; empty when it is not.",
    ),
    class(
        "Area2D",
        "overlapping_areas",
        "area:overlapping_areas() → { Node }",
        "The other areas in it after the last physics step: those whose `collision_layer` is in its `collision_mask`.",
    ),
    class(
        "RigidBody2D",
        "apply_impulse",
        "body:apply_impulse(impulse: vector, at: vector?)",
        "Pushes the body once at the next step. `impulse` is a `vector` in pixel units: 100 on a 1 kg body adds 100 pixels a second. `at` is a point in the world (pixels); without it the push goes through the centre of mass and does not spin the body.",
    ),
    class(
        "RigidBody2D",
        "apply_force",
        "body:apply_force(force: vector, at: vector?)",
        "Pushes the body during the next step (pixel units). Call it every physics step for a steady push, like wind or a rocket.",
    ),
    class(
        "RigidBody2D",
        "apply_torque",
        "body:apply_torque(torque: number)",
        "Turns the body during the next step (pixel units, clockwise when positive). Call it every physics step for a steady turn.",
    ),
    class(
        "RigidBody2D",
        "apply_torque_impulse",
        "body:apply_torque_impulse(impulse: number)",
        "Spins the body once (pixel units, clockwise when positive).",
    ),
    class(
        "RigidBody2D",
        "is_sleeping",
        "body:is_sleeping() → boolean",
        "The body stopped and fell asleep. A push or a hit wakes it; so does setting `sleeping` to false.",
    ),
    class(
        "RigidBody2D",
        "set_pieces",
        "body:set_pieces(pieces: any)",
        "Gives the body more pieces: a list of convex polygons, each a list of up to 8 `vector` corners in the body's own pixels. They join its shapes at the next step, which works the mass out again; the body keeps its place, turn and speed. `{}` takes them away. A `CarvableSprite` child does this itself.",
    ),
    class(
        "HingeJoint2D",
        "force",
        "joint:force() → number",
        "The force the joint carried in the last step, in newtons.",
    ),
    class(
        "HingeJoint2D",
        "torque",
        "joint:torque() → number",
        "The torque the joint carried in the last step, in newton metres.",
    ),
    class(
        "HingeJoint2D",
        "angle",
        "joint:angle() → number",
        "The angle between the two bodies after the last step, in degrees from where they started (clockwise is positive).",
    ),
    class(
        "HingeJoint2D",
        "is_broken",
        "joint:is_broken() → boolean",
        "The joint broke (or `broken` was set) and holds nothing.",
    ),
    class(
        "WeldJoint2D",
        "force",
        "joint:force() → number",
        "The force the weld carried in the last step, in newtons.",
    ),
    class(
        "WeldJoint2D",
        "torque",
        "joint:torque() → number",
        "The torque the weld carried in the last step, in newton metres.",
    ),
    class(
        "WeldJoint2D",
        "is_broken",
        "joint:is_broken() → boolean",
        "The weld broke (or `broken` was set) and holds nothing.",
    ),
    class(
        "Camera2D",
        "zoom_to",
        "camera:zoom_to(factor: number, seconds: number?, ease: string?)",
        "Glides `zoom` to `factor` over `seconds` (0.5 by default; 0 at once), along an ease named as a `Tween`'s (`\"QuadInOut\"` by default). With `whole_zoom` on, the view steps through whole zooms, so pixels stay sharp.",
    ),
    class(
        "Camera2D",
        "frame",
        "camera:frame(targets: any, margin: any, seconds: number?)",
        "Keeps every target (a `vec2` or a node, followed as it moves) in view: moves to their middle and zooms out as far as they need, with `margin` canvas pixels of room (16), never in past `zoom`; blends there over `seconds` (0.5). For a falling tree: `{stump, top}`.",
    ),
    class(
        "Camera2D",
        "release",
        "camera:release(seconds: number?)",
        "Stops framing: back to the camera's own view over `seconds` (0.5).",
    ),
    class(
        "Camera2D",
        "shown_center",
        "camera:shown_center() → vector?",
        "The world point in the middle of the view: following, `offset`, a `frame`, the limits and `nudge` included, a shake left out. `nil` before the camera has run.",
    ),
    class(
        "Camera2D",
        "shown_zoom",
        "camera:shown_zoom() → number",
        "The zoom the view shows this frame: `zoom`, or what a `frame` pulled it back to, made whole with `whole_zoom`. The camera's `nudge` and `camera:shake` move the view after its limits; `offset` stays inside them.",
    ),
    class(
        "Decals2D",
        "stamp",
        "decals:stamp(texture: string?, position: vector, rotation: number?, scale: any)",
        "Leaves a mark: the picture at `texture` (a path; `nil` or `\"\"`, the layer's own) centred on a world point, turned `rotation` radians, `scale` times its size (a number or a `vec2`; 1 by default, a negative axis mirrors it). Past `max_stamps` the oldest goes. An error past 64 different pictures.",
    ),
    class("Decals2D", "clear", "decals:clear()", "Forgets every mark."),
    class(
        "Grains2D",
        "fill_grains",
        "grains:fill_grains(at: vector, size: vector, color: any) → number",
        "Fills the box from world position `at`, `size` pixels wide and high, with grains side by side, whatever is there already. Without a colour they take the node's `color`. Returns how many went in: what is outside the node's box, or past `max_grains`, does not.",
    ),
    class(
        "Grains2D",
        "pour_grains",
        "grains:pour_grains(at: vector, radius: number, count: number, speed: any, color: any) → number",
        "Lets `count` grains out at random places in a disc, at `speed` (a `vec2`, pixels a second). Call it in every `physics_process` for a stream. Returns how many went in.",
    ),
    class(
        "Grains2D",
        "push_grains",
        "grains:push_grains(at: vector, radius: number, speed: any)",
        "Adds `speed` (a `vec2`, pixels a second) to the grains in a disc, less and less towards its edge: wind, a hand.",
    ),
    class(
        "Grains2D",
        "blast_grains",
        "grains:blast_grains(at: vector, radius: number, speed: any)",
        "Throws the grains in a disc away from its middle, at up to `speed` pixels a second. A negative speed pulls them in.",
    ),
    class(
        "Grains2D",
        "remove_grains",
        "grains:remove_grains(at: vector?, radius: number?) → number",
        "Takes the grains out of a disc, or all of them without `at`. Returns how many are gone.",
    ),
    class(
        "Grains2D",
        "count_grains",
        "grains:count_grains(at: vector?, size: vector?) → number",
        "How many grains there are: in the box from `at`, `size` pixels wide and high, or in all.",
    ),
    class(
        "Sky2D",
        "ambient",
        "sky:ambient() → any",
        "The light of the hour (`time_of_day`): what its `darkness` is set to.",
    ),
];

/// The engine signals a script connects to by name (`h:connect(source,
/// "clicked", "on_click")`): name, the class that emits it, and what
/// the handler gets after `self`. Checked against
/// `ember_scene::engine_signals` (the `ember` facade's tests).
pub const SIGNALS: &[(&str, &str, &str)] = &[
    ("timeout", "Timer", "—"),
    ("animation_finished", "AnimatedSprite", "the clip's name"),
    (
        "animation_finished",
        "AnimationPlayer",
        "the animation's name",
    ),
    ("tween_finished", "Tween", "—"),
    ("path_ended", "PathFollow2D", "—"),
    ("particles_finished", "Particles2D", "—"),
    ("body_entered", "Area2D", "the body"),
    ("body_exited", "Area2D", "the body"),
    ("area_entered", "Area2D", "the other area"),
    ("area_exited", "Area2D", "the other area"),
    (
        "chunk_needed",
        "ChunkedTileMap",
        "the chunk's x and y, its first cell's x and y, its width and height in cells, and the map's seed",
    ),
    ("chunk_dropped", "ChunkedTileMap", "the chunk's x and y"),
    (
        "origin_shifted",
        "ChunkedTileMap",
        "how far everything beside the map moved (a vector)",
    ),
    (
        "surface_needed",
        "SurfaceLayer2D",
        "the chunk, its first column, how many columns, and the seed",
    ),
    (
        "surface_changed",
        "SurfaceLayer2D",
        "the chunk, and the changed span's first and last world x",
    ),
    (
        "matter_needed",
        "Matter2D",
        "the part to fill: its top left corner and its size in the world (vectors), and the seed",
    ),
    ("body_entered", "RigidBody2D", "the body it touches"),
    (
        "body_exited",
        "RigidBody2D",
        "the body it no longer touches",
    ),
    ("broken", "HingeJoint2D", "—"),
    ("broken", "WeldJoint2D", "—"),
    (
        "matter_event",
        "Matter2D",
        "what happened (caught, hissed, melted, froze, splashed, slumped or collapsed), where in the world (a vector), and how many pixels",
    ),
    (
        "carved",
        "CarvableSprite",
        "the pixels cut since the last one",
    ),
    ("split", "CarvableSprite", "a list of the new pieces"),
    (
        "ice_creaked",
        "Matter2D",
        "the body the ice gives way under, and how much too heavy it is: from 0.7; over 1 the ice breaks within a second",
    ),
    ("ice_broke", "Matter2D", "the body that broke the ice"),
    ("arrived", "NavAgent2D", "—"),
    ("blocked", "NavAgent2D", "—"),
    (
        "state_changed",
        "StateMachine",
        "the state it left (`\"\"` at first), the one it is in",
    ),
    ("clicked", "Button", "—"),
    ("text_changed", "TextInput", "the text"),
    ("text_submitted", "TextInput", "the text (Enter)"),
    ("value_changed", "ProgressBar", "the value"),
    (
        "option_picked",
        "OptionButton",
        "the choice's index (from 0) and its name",
    ),
];

/// The functions of `scope`, in [`ENTRIES`] order.
pub fn entries(scope: Scope) -> impl Iterator<Item = &'static Entry> {
    ENTRIES.iter().filter(move |e| e.scope == scope)
}

const INTRO: &str = "\
<!-- Generated by ember-script (src/reference.rs). Do not edit: run `make script-api`. -->

# The Ember Luau API

A script is a `.luau` file attached to a node (`script:` in the scene, or the
inspector). It **extends** that node: `self` is the node, with its built-in
properties (`self.position`) and the script's own fields. Luau's `math`,
`string`, `table` and `vector` libraries are there; `os`, `io` and file
access are not.

```lua
export = { speed = 120, phase = float(0) }  -- fields the inspector shows and the scene saves
signals = { \"died\" }                       -- signals this script may emit

function ready(self) end                    -- once, when the node enters the tree
function process(self, dt) end              -- every frame
function physics_process(self, dt) end      -- every fixed step (1/60 s)
function app_paused(self) end               -- the game went to the background: save
function app_resumed(self, away) end        -- back, after `away` seconds
function jump(self, height) end             -- your own: self:jump(3), other:call(\"jump\", 3)
```

In an `export` table written over several lines, a `--` comment after a
field, or on the lines just above it, says what the field does: the
inspector shows it when the pointer rests on the field.

```lua
export = {
    -- How fast it runs, in pixels a second.
    speed = 120,
    lives = 3,  -- lost on a hit; at 0 the game ends
}
```

An error stops that node's script (the node goes on without it) and is
reported once as `path:line: message`. While playing in the editor, saving
the fixed script reloads it: nodes keep their fields, a stopped script
starts again from `ready`.

Engine tables and node methods work only inside a callback; `vec2`, `float`,
`int`, `print`, `require`, `storage`, `saves`, `procgen` and `plugins` work anywhere.
";

const HANDLES: &str = "\
A node handle (`self`, `h:get_node(…)`, `tree.find(…)`, a signal's
arguments) reads and writes the node's **properties** by name
(`h.position = vec2(0, 0)`), then its methods (below), then, for a scripted
node, its script's fields. On `self` only, `self:name(…)` also calls the
script's own function `name`.

Properties and methods win over a field, so an export named like one is
hidden: with `export = { width = 36 }` on a `Path2D`, `self.width` is the
path's own `width`, and an export `free` is hidden by `h:free()` on any
node. The engine warns about it once; rename the export (`deck_width`).
";

/// The whole reference page: the functions, then `classes`' nodes and
/// their properties (name, kind, default).
pub fn markdown(classes: &ClassDB) -> String {
    let mut out = String::from(INTRO);
    let row = |out: &mut String, e: &Entry| {
        let _ = writeln!(out, "| `{}` | {} |", e.signature, e.doc);
    };
    out.push_str("\n## Globals\n\n| Call | |\n|---|---|\n");
    for e in entries(Scope::Global) {
        row(&mut out, e);
    }
    for (name, about) in TABLES {
        let _ = write!(out, "\n## `{name}`\n\n{about}\n\n| Call | |\n|---|---|\n");
        for e in entries(Scope::Table(name)) {
            row(&mut out, e);
        }
    }
    out.push_str("\n## Nodes\n\n");
    out.push_str(HANDLES);
    out.push_str("\n| Method | |\n|---|---|\n");
    for e in entries(Scope::Node) {
        row(&mut out, e);
    }
    out.push_str("\n## Methods of one class\n\nOn a node of that class only. A script's own field or function of the same name comes first.\n\n| Class | Method | |\n|---|---|---|\n");
    for e in ENTRIES {
        if let Scope::Class(of) = e.scope {
            let _ = writeln!(out, "| {of} | `{}` | {} |", e.signature, e.doc);
        }
    }
    out.push_str("\n## Engine signals\n\nConnect a script function to them by name: `self:connect(\"Start\", \"clicked\", \"on_start\")`.\n\n| Signal | Emitted by | The handler gets (after `self`) |\n|---|---|---|\n");
    for (name, class, args) in SIGNALS {
        let _ = writeln!(out, "| `{name}` | {class} | {args} |");
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = write!(
            out,
            "\n## `editor` (editor scripts only)\n\n{}\n\n| Call | |\n|---|---|\n",
            crate::editor::ABOUT
        );
        for (_, signature, doc) in crate::editor::ENTRIES {
            let _ = writeln!(out, "| `{signature}` | {doc} |");
        }
        out.push_str("\n### In a plugin's `editor/main.luau`\n\nRun when the editor opens a game with the plugin on. While the file loads it adds what follows, and cannot edit; a `draw` function reads the scene; a command and a row's function edit it, each as one undo step. `require` loads the plugin's own files.\n\n| Call | |\n|---|---|\n");
        for (_, signature, doc) in crate::editor_plugin::REGISTER {
            let _ = writeln!(out, "| `{signature}` | {doc} |");
        }
        out.push_str("\nThe rows of a `draw` function:\n\n| Call | |\n|---|---|\n");
        for (_, signature, doc) in crate::editor_plugin::UI {
            let _ = writeln!(out, "| `{signature}` | {doc} |");
        }
    }
    let _ = write!(
        out,
        "\n## The console\n\n{}\n\n| Call | |\n|---|---|\n",
        crate::console::ABOUT
    );
    for (_, signature, doc) in crate::console::HELPERS {
        let _ = writeln!(out, "| `{signature}` | {doc} |");
    }
    out.push_str("\n## Built-in node properties\n\nWhat `h.name` reads and writes on each built-in class, with its kind, its default and what it does. UI controls (`Label`, `Button`, `Panel`, …) lay out and take input only under a `UiRoot`, placed by `anchors` and `offset`; put the `UiRoot` under a `CanvasLayer` for a HUD the camera does not move. `nil` leaves a colour or size to the theme.\n");
    let mut names = classes.names();
    names.sort_unstable();
    for class in names {
        let Some(node) = classes.instantiate_node(class) else {
            continue;
        };
        let props = node.property_list();
        if props.is_empty() {
            continue;
        }
        let _ = write!(
            out,
            "\n### {class}\n\n| Property | Kind | Default | What it does |\n|---|---|---|---|\n"
        );
        for p in props {
            let (kind, default) = match node.get_property(p) {
                Some(v) => (kind(&v), literal(&v)),
                None => ("—", String::new()),
            };
            let default = default.replace('|', "\\|");
            let doc = node.property_doc(p).replace('|', "\\|");
            let _ = writeln!(out, "| `{p}` | {kind} | `{default}` | {doc} |");
        }
        for (of, p, doc) in READ_ONLY {
            if *of != class {
                continue;
            }
            let kind = node.get_property(p).as_ref().map_or("—", kind);
            let _ = writeln!(out, "| `{p}` | {kind} | read only | {doc} |");
        }
    }
    out
}

/// Properties a script reads but never sets, and a scene does not save
/// (v0.5 H1): the state of a touch control.
pub const READ_ONLY: &[(&str, &str, &str)] = &[
    (
        "TouchButton",
        "pressed",
        "True while a finger is on it (this frame).",
    ),
    (
        "TouchJoystick",
        "value",
        "Where the stick points: each part -1 to 1, y down, never longer than 1. Zero inside the dead zone and while no finger holds it.",
    ),
    (
        "TouchJoystick",
        "pressed",
        "True while a finger holds the stick.",
    ),
];

/// A property's kind as a script sees it.
pub fn kind(v: &Variant) -> &'static str {
    match v {
        Variant::Nil => "nil",
        Variant::Bool(_) => "bool",
        Variant::Int(_) => "integer",
        Variant::Float(_) => "number",
        Variant::String(_) => "string",
        Variant::Vec2(_) => "vector",
        Variant::Color(_) => "color",
        Variant::Array(_) => "array",
        Variant::Map(_) => "table",
        Variant::ObjectRef(_) => "node",
        other => other.type_name(),
    }
}

fn number(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        format!("{x:.0}")
    } else {
        format!("{x}")
    }
}

/// A value as a script writes it.
pub fn literal(v: &Variant) -> String {
    match v {
        Variant::Nil => "nil".into(),
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) => number(*f),
        Variant::String(s) => format!("{s:?}"),
        Variant::Vec2(v) => format!(
            "vec2({}, {})",
            number(f64::from(v.x)),
            number(f64::from(v.y))
        ),
        Variant::Color(c) => format!(
            "{{ r = {}, g = {}, b = {}, a = {} }}",
            number(f64::from(c.r)),
            number(f64::from(c.g)),
            number(f64::from(c.b)),
            number(f64::from(c.a))
        ),
        Variant::Array(a) if a.is_empty() => "{}".into(),
        Variant::Map(m) if m.is_empty() => "{}".into(),
        other => other.to_ron(),
    }
}
