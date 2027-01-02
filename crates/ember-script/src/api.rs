//! The engine as scripts see it (ADR-068): globals registered once,
//! before the VM is sealed.
//!
//! | Global | |
//! |---|---|
//! | `vec2(x, y)` | a 2D point (a Luau `vector`) |
//! | `float(x)` / `int(x)` | a number of that kind, for `export` defaults (`phase = float(0)`) |
//! | `input.pressed(a)` / `down(a)` / `released(a)` | an action this frame |
//! | `input.axis(neg, pos)` / `input.vector(l, r, u, d)` | -1..1 / a unit vector |
//! | `input.pointer()` / `input.pointer_world()` | the mouse or first touch |
//! | `input.to_world(p)` | a screen point (a touch's position) in world units, through the camera |
//! | `input.touches()` | every finger: `{ id, position, phase, control }` |
//! | `input.gestures()` / `input.gesture(kind)` | this frame's taps, swipes, drags, pinches, pans (v0.5 H1) |
//! | `input.pasted()` | text the player pasted this frame, or `nil` |
//! | `input.key_down(k)` / `key_pressed` / `key_released` | a key by name (`"F"`, `"Space"`, `"1"`), not through an action (v0.5 E1) |
//! | `input.button_down(b)` / `button_pressed` / `button_released` | a pad button by name (`"South"`, `"Start"`) |
//! | `input.mouse_down(b?)` / `mouse_pressed` / `mouse_released` | a mouse button (`"left"`, `"right"`, `"middle"`) |
//! | `input.typed()` | the text typed this frame (`""` if none) |
//! | `input.rumble(strength?, ms?)` | rumble the gamepads, where the platform can |
//! | `tree.find(path)` | a node by path from the scene's root, or `nil` |
//! | `tree.group(name)` | the nodes in a group, in join order |
//! | `tree.spawn(scene, parent?)` | instance an `.escene` under `parent` (default: the running node) |
//! | `tree.new(class, props?, parent?)` / `parent:add_child(node)` | a node made from Luau, no scene file (v0.5 E1) |
//! | `tree.focus(control?)` | give a UI control (a `TextInput`) the keyboard focus; `nil` drops it |
//! | `tree.change_scene(scene)` / `tree.quit()` | at the end of the frame |
//! | `tree.set_paused(b)` / `tree.is_paused()` | only `"always"` nodes process while paused (`self:set_process_mode`) |
//! | `tree.set_time_scale(s)` / `tree.time_scale()` | every `dt` times `s` (slow motion, 0 freezes) |
//! | `tree.set_shadows(on)` / `tree.shadows()` | every light's shadows off or on (v0.4 L3) |
//! | `tree.view_size()` | the screen's size in screen units, grown by the canvas fit |
//! | `audio.play(clip, volume?, pitch?)` | play a sound once |
//! | `audio.set_master_volume(v)` / `audio.master_volume()` | every sound, 0..1 |
//! | `audio.set_group_volume(g, v)` / `audio.group_volume(g)` | one volume group |
//! | `physics.ray(from, to, mask?)` | the first body on a line, where and on which side |
//! | `physics.at_point(p, opts?)` / `in_circle(c, r, opts?)` / `in_rect(c, size, opts?)` | the nodes there (ADR-165) |
//! | `physics.cast_circle(from, to, r, opts?)` / `cast_rect(from, to, size, opts?)` | the first thing it meets on its way, as `ray` |
//! | `replay.record()` / `replay.save(name?)` | keep the run's input, then save it as a replay (ADR-161) |
//! | `time.now()` / `time.delta()` / `time.frame()` | the tree's clock |
//! | `time.real_delta()` / `time.real_now()` | real seconds, the time scale aside (v0.5 E1) |
//! | `perf.frame()` / `perf.scripts(n?)` / `perf.slowest()` / `perf.stop()` / `perf.clock()` | the profiler (v0.4 D3) |
//! | `window.set_fullscreen(on)` / `window.is_fullscreen()` | after the frame (ADR-093) |
//! | `app.time_away()` / `app.now()` / `app.is_paused()` / `app.is_focused()` / `app.vibrate(ms?)` | the app's life (v0.5 H3); scripts hear `app_paused`, `app_resumed`, `app_focus`, `app_quit` |
//! | `window.safe_area()` / `window.orientation()` | clear of a notch; which way up (v0.5 H2) |
//! | `app.platform()` / `app.is_touch()` | `"web"`, `"macos"`, `"windows"`, `"linux"`, `"ios"`, `"android"`; a touch screen (v0.5 E1) |
//! | `assets.exists(path)` | whether the project has that file (v0.5 E1) |
//! | `clipboard.copy(text)` | after the frame; on the web, after a click if need be |
//! | `files.export(name, text)` / `files.exported()` | a text file to Downloads, or a download |
//! | `files.pick(accept?)` / `files.opened()` | the web's picker; files dropped or picked |
//! | `storage.get(key, default?)` / `set(key, value)` / `remove(key)` / `has(key)` | the game's saves (`storage.rs`) |
//! | `saves.setup` / `write` / `read` / `backup` / `restore` / `erase` / `code` / `import` | the save kit: backups, versions, save codes (`save_kit.rs`) |
//! | `procgen.noise` / `random` / `hash` / `scatter` / `code` / `seed` / `cover` / `flattest` | seeded noise, randomness and scatters, the same native and web (`procgen.rs`, v0.5 G1) |
//! | `plugins.enabled(id)` / `plugins.settings(id)` / `plugins.list()` | the game's plugins that are on, and what it set on them (ADR-144) |
//! | `require("scripts/util")` | another file's result, loaded once; under `scripts/`, or in a plugin that is on (`plugins/<id>/…`) |
//!
//! Everything but `vec2`, `float`, `int`, `storage`, `procgen`, `plugins` and `require` works only inside a node's
//! callbacks.

use crate::ScriptVm;
use crate::host::Shared;
use crate::node::{NodeHandle, located};
use ember_core::Variant;
use ember_scene::{Hearing, NodeId, QueryOptions, SoundSource};
use ember_servers::physics::RayHit;
use ember_servers::{AudioServer, PlayOptions, SoundId};
use glam::Vec2;
use mlua::{AnyUserData, FromLua, Function, Lua, Table, UserData, UserDataMethods, Value, Vector};
use std::rc::{Rc, Weak};

fn vector(v: Vec2) -> Vector {
    Vector::new(v.x, v.y, 0.0)
}

fn place(v: Vector) -> Vec2 {
    Vec2::new(v.x(), v.y())
}

fn node(lua: &Lua, shared: &Rc<Shared>, id: ember_scene::NodeId) -> mlua::Result<Value> {
    Ok(Value::UserData(
        lua.create_userdata(NodeHandle::new(shared, id))?,
    ))
}

/// What [`register`] adds (`LuaHost`'s drop takes them out again).
pub(crate) const GLOBALS: &[&str] = &[
    "vec2",
    "float",
    "int",
    "input",
    "tree",
    "audio",
    "physics",
    "time",
    "task",
    "paint",
    "perf",
    "window",
    "app",
    "clipboard",
    "files",
    "storage",
    "saves",
    "replay",
    "procgen",
    "assets",
    "plugins",
    "require",
    "print",
];

/// Register every global in `vm`.
pub(crate) fn register(vm: &ScriptVm, shared: &Rc<Shared>) -> crate::Result<()> {
    let lua = vm.lua();
    vm.set_global(
        "vec2",
        lua.create_function(|_, (x, y): (f32, f32)| Ok(Vector::new(x, y, 0.0)))?,
    )?;
    vm.set_global(
        "float",
        lua.create_function(|_, x: f64| Ok(crate::bridge::Typed(Variant::Float(x))))?,
    )?;
    vm.set_global(
        "int",
        lua.create_function(|lua, x: f64| {
            if x.fract() != 0.0 || !x.is_finite() {
                return Err(located(lua, format!("`int({x})`: not a whole number")));
            }
            Ok(crate::bridge::Typed(Variant::Int(x as i64)))
        })?,
    )?;
    vm.set_global("input", input(lua, shared)?)?;
    vm.set_global("tree", tree(lua, shared)?)?;
    vm.set_global("audio", audio(lua, shared)?)?;
    vm.set_global("physics", physics(lua, shared)?)?;
    vm.set_global("time", time(lua, shared)?)?;
    vm.set_global("task", crate::tasks::table(shared)?)?;
    vm.set_global("paint", crate::paint::table(shared)?)?;
    vm.set_global("perf", perf(lua, shared)?)?;
    vm.set_global("window", window(lua, shared)?)?;
    vm.set_global("app", app(lua, shared)?)?;
    vm.set_global("clipboard", clipboard(lua, shared)?)?;
    vm.set_global("files", files(lua, shared)?)?;
    vm.set_global("storage", crate::storage::table(lua, &shared.saves)?)?;
    vm.set_global("saves", crate::save_kit::table(lua, &shared.saves)?)?;
    vm.set_global("replay", replay(lua, shared)?)?;
    vm.set_global("procgen", crate::procgen::table(lua)?)?;
    vm.set_global("assets", assets(lua, shared)?)?;
    vm.set_global("plugins", plugins(lua, shared)?)?;
    vm.set_global("require", require(lua, shared)?)?;
    let s = shared.clone();
    vm.set_global(
        "print",
        lua.create_function(move |lua, args: mlua::Variadic<mlua::Value>| {
            let tostring: mlua::Function = lua.globals().get("tostring")?;
            let mut parts = Vec::with_capacity(args.len());
            for v in args {
                // Any bytes: half a letter (`("é"):sub(1, 1)`) is no error.
                parts.push(tostring.call::<mlua::LuaString>(v)?.to_string_lossy());
            }
            let line = parts.join("\t");
            if let Some(lines) = s.capture.borrow_mut().as_mut() {
                lines.push(line);
                return Ok(());
            }
            match &*s.print.borrow() {
                Some(sink) => sink(&line),
                None => ember_core::log::info(&line),
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

fn input(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "pressed",
        lua.create_function(move |_, a: String| {
            s.with_ctx(|ctx, _| ctx.input().action_pressed(&a))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "down",
        lua.create_function(move |_, a: String| s.with_ctx(|ctx, _| ctx.input().action(&a)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "released",
        lua.create_function(move |_, a: String| {
            s.with_ctx(|ctx, _| ctx.input().action_released(&a))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "axis",
        lua.create_function(move |_, (neg, pos): (String, String)| {
            s.with_ctx(|ctx, _| ctx.input().action_axis(&neg, &pos))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "vector",
        lua.create_function(move |_, (l, r, u, d): (String, String, String, String)| {
            s.with_ctx(|ctx, _| vector(ctx.input().action_vector(&l, &r, &u, &d)))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "last_device",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().last_device()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "bindings",
        lua.create_function(move |lua, name: String| {
            let action = s.with_ctx(|ctx, _| {
                ctx.tree()
                    .action_map()
                    .and_then(|m| m.actions.iter().find(|a| a.name == name))
                    .cloned()
            })?;
            let Some(a) = action else {
                return Ok(None);
            };
            // Named as `input.key_down` and the actions file name them.
            fn names<T: serde::Serialize>(lua: &Lua, list: &[T]) -> mlua::Result<Table> {
                let t = lua.create_table()?;
                for item in list {
                    t.raw_push(ron::to_string(item).map_err(mlua::Error::external)?)?;
                }
                Ok(t)
            }
            let t = lua.create_table()?;
            t.raw_set("keys", names(lua, &a.keys)?)?;
            t.raw_set("gamepad", names(lua, &a.gamepad)?)?;
            t.raw_set("mouse", names(lua, &a.mouse)?)?;
            Ok(Some(t))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pointer",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| vector(ctx.pointer())))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pointer_world",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| vector(ctx.pointer_world())))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "to_world",
        lua.create_function(move |_, p: mlua::Vector| {
            s.with_ctx(|ctx, _| vector(ctx.to_world(Vec2::new(p.x(), p.y()))))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "touches",
        lua.create_function(move |lua, ()| {
            let (points, claimed) = s.with_ctx(|ctx, _| {
                let i = ctx.input();
                (i.touch_points.clone(), i.claimed_touches.clone())
            })?;
            let list = lua.create_table_with_capacity(points.len(), 0)?;
            for p in points {
                let one = lua.create_table()?;
                one.raw_set("id", p.id)?;
                one.raw_set("control", claimed.contains(&p.id))?;
                one.raw_set("position", vector(p.position))?;
                one.raw_set(
                    "phase",
                    match p.phase {
                        ember_input::TouchPhase::Started => "started",
                        ember_input::TouchPhase::Moved => "moved",
                        ember_input::TouchPhase::Stationary => "held",
                        ember_input::TouchPhase::Ended => "ended",
                        _ => "cancelled",
                    },
                )?;
                list.raw_push(one)?;
            }
            Ok(list)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "gestures",
        lua.create_function(move |lua, ()| {
            let found = s.with_ctx(|ctx, _| ctx.input().gestures.clone())?;
            let list = lua.create_table_with_capacity(found.len(), 0)?;
            for g in &found {
                list.raw_push(gesture(lua, g)?)?;
            }
            Ok(list)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "gesture",
        lua.create_function(move |lua, kind: String| {
            let Some(kind) = ember_input::GestureKind::from_name(&kind) else {
                return Err(crate::node::located(
                    lua,
                    format!(
                        "input.gesture: no gesture `{kind}` (tap, double_tap, long_press, \
                         swipe, drag, pinch, pan)"
                    ),
                ));
            };
            let found = s.with_ctx(|ctx, _| ctx.input().gesture(kind).copied())?;
            match found {
                Some(g) => Ok(Value::Table(gesture(lua, &g)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pasted",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.input().pasted.clone()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "strength",
        lua.create_function(move |_, a: String| {
            s.with_ctx(|ctx, _| ctx.input().action_strength(&a))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "stick",
        lua.create_function(move |lua, side: String| {
            let right = side_of(lua, "stick", &side)?;
            s.with_ctx(|ctx, _| {
                let i = ctx.input();
                vector(if right {
                    i.gamepad_right_stick
                } else {
                    i.gamepad_left_stick
                })
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "trigger",
        lua.create_function(move |lua, side: String| {
            let right = side_of(lua, "trigger", &side)?;
            s.with_ctx(|ctx, _| {
                let i = ctx.input();
                if right {
                    i.gamepad_right_trigger
                } else {
                    i.gamepad_left_trigger
                }
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "gamepads",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.input().gamepads.clone()))?,
    )?;
    raw_controls(lua, shared, &t)?;
    Ok(t)
}

/// A key by the name scripts write: `"F"`, `"f"`, `"Space"`, `"space"`,
/// `"1"` (`Num1`), `"F5"`, `"LeftShift"` — the names of the action map.
pub(crate) fn key_named(name: &str) -> Option<ember_input::Key> {
    let name = name.trim();
    let mut tries = vec![name.to_string()];
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_digit() {
            tries.insert(0, format!("Num{c}"));
        } else {
            tries.insert(0, c.to_ascii_uppercase().to_string());
        }
    }
    let mut cap = name.chars();
    if let Some(first) = cap.next() {
        tries.push(first.to_ascii_uppercase().to_string() + cap.as_str());
    }
    tries
        .iter()
        .filter(|t| !t.starts_with("Unknown") && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .find_map(|t| ron::from_str::<ember_input::Key>(t).ok())
}

/// A pad button (`"South"`, `"start"`, `"DPadLeft"`) or a mouse button
/// (`"left"`, `"Right"`) by name.
fn named<T: serde_like::FromName>(name: &str) -> Option<T> {
    let name = name.trim();
    let mut cap = name.chars();
    let capitalised = cap
        .next()
        .map(|f| f.to_ascii_uppercase().to_string() + cap.as_str())
        .unwrap_or_default();
    [name.to_string(), capitalised]
        .iter()
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .find_map(|t| T::from_name(t))
}

mod serde_like {
    /// A unit enum read from its variant's name (through RON).
    pub trait FromName: Sized {
        fn from_name(name: &str) -> Option<Self>;
    }
    impl FromName for ember_input::GamepadButton {
        fn from_name(name: &str) -> Option<Self> {
            ron::from_str(name).ok()
        }
    }
    impl FromName for ember_input::MouseButton {
        fn from_name(name: &str) -> Option<Self> {
            ron::from_str(name).ok()
        }
    }
}

/// v0.5 E1: keys, pad buttons and mouse buttons by name, not through an
/// action; the text typed this frame; the pads' rumble.
fn raw_controls(lua: &Lua, shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    use ember_input::{GamepadButton, Input, Key, MouseButton};
    type KeyTest = fn(&Input, Key) -> bool;
    let key_tests: [(&str, KeyTest); 3] = [
        ("key_down", |i, k| i.keys_down.contains(&k)),
        ("key_pressed", |i, k| i.keys_pressed.contains(&k)),
        ("key_released", |i, k| i.keys_released.contains(&k)),
    ];
    for (call, test) in key_tests {
        let s = shared.clone();
        t.raw_set(
            call,
            lua.create_function(move |lua, name: String| {
                let Some(key) = key_named(&name) else {
                    return Err(located(
                        lua,
                        format!(
                            "`input.{call}`: no key `{name}` (A to Z, 0 to 9, F1 to F12, Space, \
                             Enter, Escape, Tab, Left, Up, LeftShift…)"
                        ),
                    ));
                };
                s.with_ctx(|ctx, _| test(ctx.input(), key))
            })?,
        )?;
    }
    type PadTest = fn(&Input, GamepadButton) -> bool;
    let pad_tests: [(&str, PadTest); 3] = [
        ("button_down", |i, b| i.gamepad_down.contains(&b)),
        ("button_pressed", |i, b| i.gamepad_pressed.contains(&b)),
        ("button_released", |i, b| i.gamepad_released.contains(&b)),
    ];
    for (call, test) in pad_tests {
        let s = shared.clone();
        t.raw_set(
            call,
            lua.create_function(move |lua, name: String| {
                let Some(button) = named::<GamepadButton>(&name) else {
                    return Err(located(
                        lua,
                        format!(
                            "`input.{call}`: no pad button `{name}` (South, East, West, North, \
                             Start, Select, LeftBumper, DPadUp…)"
                        ),
                    ));
                };
                s.with_ctx(|ctx, _| test(ctx.input(), button))
            })?,
        )?;
    }
    type MouseTest = fn(&Input, MouseButton) -> bool;
    let mouse_tests: [(&str, MouseTest); 3] = [
        ("mouse_down", |i, b| match b {
            MouseButton::Left => i.mouse_left_down,
            MouseButton::Right => i.mouse_right_down,
            _ => i.mouse_middle_down,
        }),
        ("mouse_pressed", |i, b| match b {
            MouseButton::Left => i.mouse_left_pressed,
            MouseButton::Right => i.mouse_right_pressed,
            _ => i.mouse_middle_pressed,
        }),
        ("mouse_released", |i, b| match b {
            MouseButton::Left => i.mouse_left_released,
            MouseButton::Right => i.mouse_right_released,
            _ => i.mouse_middle_released,
        }),
    ];
    for (call, test) in mouse_tests {
        let s = shared.clone();
        t.raw_set(
            call,
            lua.create_function(move |lua, name: Option<String>| {
                let name = name.unwrap_or_else(|| "left".into());
                let Some(button) = named::<MouseButton>(&name) else {
                    return Err(located(
                        lua,
                        format!("`input.{call}`: no mouse button `{name}` (left, right, middle)"),
                    ));
                };
                s.with_ctx(|ctx, _| test(ctx.input(), button))
            })?,
        )?;
    }
    let s = shared.clone();
    t.raw_set(
        "typed",
        lua.create_function(move |_, ()| {
            s.with_ctx(|ctx, _| ctx.input().chars_typed.iter().collect::<String>())
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "rumble",
        lua.create_function(move |_, (strength, ms): (Option<f32>, Option<f64>)| {
            let strength = strength.unwrap_or(0.5);
            let strength = if strength.is_finite() {
                strength.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let ms = ms.unwrap_or(120.0).clamp(0.0, 5000.0) as u32;
            s.with_ctx(|ctx, _| {
                ctx.tree()
                    .request_platform(ember_core::PlatformRequest::Rumble { strength, ms })
            })
        })?,
    )?;
    Ok(())
}

/// A gesture as scripts read it: `{ kind, phase, position, start,
/// delta, velocity, speed, scale, direction }` (`direction` only on a
/// swipe).
fn gesture(lua: &Lua, g: &ember_input::Gesture) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("kind", g.kind.name())?;
    t.raw_set("phase", g.phase.name())?;
    t.raw_set("position", vector(g.position))?;
    t.raw_set("start", vector(g.start))?;
    t.raw_set("delta", vector(g.delta))?;
    t.raw_set("velocity", vector(g.velocity))?;
    t.raw_set("speed", g.speed())?;
    t.raw_set("scale", g.scale)?;
    if let Some(d) = g.direction {
        t.raw_set(
            "direction",
            match d {
                ember_input::Swipe::Left => "left",
                ember_input::Swipe::Right => "right",
                ember_input::Swipe::Up => "up",
                _ => "down",
            },
        )?;
    }
    Ok(t)
}

/// `"right"` is `true`, `"left"` is `false`; anything else is an error.
fn side_of(lua: &Lua, call: &str, side: &str) -> mlua::Result<bool> {
    match side {
        "left" => Ok(false),
        "right" => Ok(true),
        _ => Err(crate::node::located(
            lua,
            format!("`input.{call}`: {side:?} is not a side (\"left\" or \"right\")"),
        )),
    }
}

/// The game's window (ADR-093).
fn window(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "set_fullscreen",
        lua.create_function(move |_, on: bool| s.with_ctx(|ctx, _| ctx.set_fullscreen(on)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_fullscreen",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.is_fullscreen()))?,
    )?;
    // The safe area (v0.5 H2, ADR-122), in screen units.
    let s = shared.clone();
    t.raw_set(
        "safe_area",
        lua.create_function(move |lua, ()| {
            let (area, view) = s.with_ctx(|ctx, _| (ctx.safe_area(), ctx.viewport()))?;
            let inset = ember_core::math::Insets::between(view, area);
            let out = lua.create_table()?;
            out.raw_set("position", Vector::new(area.x, area.y, 0.0))?;
            out.raw_set("size", Vector::new(area.w, area.h, 0.0))?;
            out.raw_set("top", inset.top)?;
            out.raw_set("right", inset.right)?;
            out.raw_set("bottom", inset.bottom)?;
            out.raw_set("left", inset.left)?;
            Ok(out)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "orientation",
        lua.create_function(move |_, ()| {
            // Before the first frame is drawn the viewport is empty:
            // the safe area is already known then.
            let view = s.with_ctx(|ctx, _| {
                let view = ctx.viewport();
                if view.w > 0.0 && view.h > 0.0 {
                    view
                } else {
                    ctx.safe_area()
                }
            })?;
            Ok(match ember_core::Orientation::of(view.w, view.h) {
                ember_core::Orientation::Portrait => "portrait",
                _ => "landscape",
            })
        })?,
    )?;
    Ok(t)
}

/// `app`: the app's life (v0.5 H3, ADR-123): paused, focused, the time
/// the game was away, the wall clock, a shake.
fn app(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "time_away",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().app_life().time_away()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "now",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().app_life().now()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_paused",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().app_life().is_paused()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_focused",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().app_life().is_focused()))?,
    )?;
    t.raw_set(
        "platform",
        lua.create_function(|_, ()| Ok(platform_name()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_touch",
        lua.create_function(move |_, ()| {
            s.with_ctx(|ctx, _| {
                cfg!(any(target_os = "ios", target_os = "android"))
                    || ctx.input().touch_screen
                    || !ctx.input().touch_points.is_empty()
                    || ctx.tree().touch_controls().touch_device()
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "vibrate",
        lua.create_function(move |_, ms: Option<f64>| {
            let ms = ms.unwrap_or(40.0).clamp(0.0, 5000.0) as u32;
            s.with_ctx(|ctx, _| {
                ctx.tree()
                    .request_platform(ember_core::PlatformRequest::Vibrate(ms))
            })
        })?,
    )?;
    Ok(t)
}

/// The system the game runs on (v0.5 E1): `"web"` for any browser (a
/// phone's too), else the native system.
pub(crate) fn platform_name() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "web"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// `assets`: the project's files (v0.5 E1).
fn assets(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "exists",
        lua.create_function(move |_, path: String| {
            s.with_ctx(|ctx, _| ctx.assets().is_some_and(|a| a.exists(&path)))
        })?,
    )?;
    Ok(t)
}

/// Text files in and out (ADR-093): saved to Downloads or as a download,
/// taken in by drag and drop or, on the web, the picker.
fn files(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "export",
        lua.create_function(move |_, (name, text): (String, String)| {
            s.with_ctx(|ctx, _| ctx.save_file(name, text))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "exported",
        lua.create_function(move |_, ()| {
            s.with_ctx(|ctx, _| match ctx.input().exported.clone() {
                Some(Ok(path)) => (Some(path), None),
                Some(Err(e)) => (None, Some(e)),
                None => (None, None),
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pick",
        lua.create_function(move |_, accept: Option<String>| {
            s.with_ctx(|ctx, _| ctx.pick_file(accept))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "opened",
        lua.create_function(move |lua, ()| {
            let opened = s.with_ctx(|ctx, _| ctx.input().files.clone())?;
            let list = lua.create_table()?;
            for file in opened {
                let one = lua.create_table()?;
                one.raw_set("name", file.name)?;
                one.raw_set("text", file.text)?;
                list.raw_push(one)?;
            }
            Ok(list)
        })?,
    )?;
    Ok(t)
}

/// The system clipboard (ADR-093). Pasting is `input.pasted()`.
fn clipboard(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "copy",
        lua.create_function(move |_, text: String| s.with_ctx(|ctx, _| ctx.copy_text(text)))?,
    )?;
    Ok(t)
}

/// What a ray or a cast met, as a script reads it.
fn met(
    lua: &Lua,
    shared: &Rc<Shared>,
    hit: Option<(RayHit, Option<NodeId>)>,
) -> mlua::Result<Value> {
    let Some((hit, body)) = hit else {
        return Ok(Value::Nil);
    };
    let out = lua.create_table()?;
    out.raw_set("point", vector(hit.point))?;
    out.raw_set("normal", vector(hit.normal))?;
    out.raw_set("distance", hit.distance)?;
    if let Some(id) = body {
        out.raw_set("node", node(lua, shared, id)?)?;
    }
    Ok(Value::Table(out))
}

/// The options of a question to the physics (ADR-165).
fn query_options(options: Option<&Table>) -> Result<QueryOptions, String> {
    let mut asked = QueryOptions::default();
    let Some(options) = options else {
        return Ok(asked);
    };
    for pair in options.pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|e| e.to_string())?;
        let key = match &key {
            Value::String(key) => key.to_string_lossy(),
            _ => return Err("the options are by name, as `{ mask = 2 }`".into()),
        };
        match (key.as_str(), &value) {
            ("mask", value) => {
                asked.mask = match value {
                    Value::Integer(n) => u32::try_from(*n).ok(),
                    Value::Number(n) if n.fract() == 0.0 && (0.0..=4294967295.0).contains(n) => {
                        Some(*n as u32)
                    }
                    _ => None,
                }
                .ok_or("`mask` is a whole number, the layers to meet")?;
            }
            ("areas", Value::Boolean(on)) => asked.areas = *on,
            ("areas", _) => return Err("`areas` is true or false".into()),
            ("except", Value::UserData(ud)) if ud.is::<NodeHandle>() => {
                asked.except = Some(ud.borrow::<NodeHandle>().map_err(|e| e.to_string())?.id);
            }
            ("except", _) => return Err("`except` is a node".into()),
            ("angle", Value::Number(n)) => asked.angle = *n as f32,
            ("angle", Value::Integer(n)) => asked.angle = *n as f32,
            ("angle", _) => return Err("`angle` is a number of degrees".into()),
            _ => {
                return Err(format!(
                    "there is no option `{key}` (there are `mask`, `areas`, `except`, `angle`)"
                ));
            }
        }
    }
    Ok(asked)
}

/// [`query_options`] of the call `physics.name`.
fn asked(lua: &Lua, name: &str, options: Option<Table>) -> mlua::Result<QueryOptions> {
    query_options(options.as_ref()).map_err(|e| located(lua, format!("`physics.{name}`: {e}")))
}

/// A list of node handles.
pub(crate) fn nodes(lua: &Lua, shared: &Rc<Shared>, ids: Vec<NodeId>) -> mlua::Result<Table> {
    let list = lua.create_table_with_capacity(ids.len(), 0)?;
    for id in ids {
        list.raw_push(node(lua, shared, id)?)?;
    }
    Ok(list)
}

fn physics(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "ray",
        lua.create_function(
            move |lua, (from, to, mask): (Vector, Vector, Option<u32>)| {
                let at = |v: Vector| Vec2::new(v.x(), v.y());
                let hit =
                    s.with_ctx(|ctx, _| ctx.ray(at(from), at(to), mask.unwrap_or(u32::MAX)))?;
                met(lua, &s, hit)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "at_point",
        lua.create_function(move |lua, (at, opts): (Vector, Option<Table>)| {
            let opts = asked(lua, "at_point", opts)?;
            let found = s.with_ctx(|ctx, _| ctx.at_point(place(at), &opts))?;
            nodes(lua, &s, found)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "in_circle",
        lua.create_function(
            move |lua, (center, radius, opts): (Vector, f32, Option<Table>)| {
                let opts = asked(lua, "in_circle", opts)?;
                let found = s.with_ctx(|ctx, _| ctx.in_circle(place(center), radius, &opts))?;
                nodes(lua, &s, found)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "in_rect",
        lua.create_function(
            move |lua, (center, size, opts): (Vector, Vector, Option<Table>)| {
                let opts = asked(lua, "in_rect", opts)?;
                let found = s.with_ctx(|ctx, _| ctx.in_rect(place(center), place(size), &opts))?;
                nodes(lua, &s, found)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "cast_circle",
        lua.create_function(
            move |lua, (from, to, radius, opts): (Vector, Vector, f32, Option<Table>)| {
                let opts = asked(lua, "cast_circle", opts)?;
                let found =
                    s.with_ctx(|ctx, _| ctx.cast_circle(place(from), place(to), radius, &opts))?;
                met(lua, &s, found)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "cast_rect",
        lua.create_function(
            move |lua, (from, to, size, opts): (Vector, Vector, Vector, Option<Table>)| {
                let opts = asked(lua, "cast_rect", opts)?;
                let found =
                    s.with_ctx(|ctx, _| ctx.cast_rect(place(from), place(to), place(size), &opts))?;
                met(lua, &s, found)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "wind_at",
        lua.create_function(move |_, at: Vector| {
            let v = s.with_ctx(|ctx, _| ctx.wind_at(Vec2::new(at.x(), at.y())))?;
            Ok(vector(v))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "gust_at",
        lua.create_function(move |_, at: Vector| {
            s.with_ctx(|ctx, _| ctx.tree().wind_field().gust_at(Vec2::new(at.x(), at.y())))
        })?,
    )?;
    Ok(t)
}

fn tree(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "find",
        lua.create_function(move |lua, path: String| {
            let found = s.with_ctx(|ctx, _| {
                let tree = ctx.tree();
                tree.root().and_then(|root| tree.find(root, &path))
            })?;
            found.map_or(Ok(Value::Nil), |id| node(lua, &s, id))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "group",
        lua.create_function(move |lua, name: String| {
            let ids = s.with_ctx(|ctx, _| ctx.nodes_in_group(&name))?;
            let list = lua.create_table_with_capacity(ids.len(), 0)?;
            for id in ids {
                list.raw_push(node(lua, &s, id)?)?;
            }
            Ok(list)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "spawn",
        lua.create_function(move |lua, (path, parent): (String, Option<AnyUserData>)| {
            let parent = match parent {
                Some(ud) => Some(
                    ud.borrow::<NodeHandle>()
                        .map_err(|_| {
                            located(lua, "`tree.spawn`: the parent must be a node".into())
                        })?
                        .id,
                ),
                None => None,
            };
            let classes = s.classes.borrow().clone().ok_or_else(|| {
                located(
                    lua,
                    "`tree.spawn`: this game's script host has no classes to build with".into(),
                )
            })?;
            let spawned = s.with_ctx(|ctx, frame| {
                ctx.spawn_scene(&classes, &path, parent.unwrap_or(frame.id))
            })?;
            match spawned {
                Ok(id) => node(lua, &s, id),
                Err(e) => Err(located(lua, format!("`tree.spawn`: {e}"))),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "new",
        lua.create_function(
            move |lua, (class, props, parent): (String, Option<Table>, Option<AnyUserData>)| {
                new_node(lua, &s, &class, props, parent)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "focus",
        lua.create_function(move |lua, target: Option<AnyUserData>| {
            let id = match target {
                Some(ud) => Some(
                    ud.borrow::<NodeHandle>()
                        .map_err(|_| located(lua, "`tree.focus`: give a node, or nil".into()))?
                        .id,
                ),
                None => None,
            };
            s.with_ctx(|ctx, _| ctx.tree().request_ui_focus(id))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "change_scene",
        lua.create_function(move |_, path: String| s.with_ctx(|ctx, _| ctx.change_scene(path)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "set_paused",
        lua.create_function(move |_, on: bool| s.with_ctx(|ctx, _| ctx.tree().set_paused(on)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_paused",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().paused()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "set_time_scale",
        lua.create_function(move |_, scale: f32| {
            s.with_ctx(|ctx, _| ctx.tree().set_time_scale(scale))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "time_scale",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().time_scale()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "set_shadows",
        lua.create_function(move |_, on: bool| s.with_ctx(|ctx, _| ctx.tree().set_shadows(on)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "shadows",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().shadows()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "after",
        lua.create_function(move |lua, (seconds, f): (f32, Function)| {
            let Some(frame) = s.frame.get() else {
                return Err(located(lua, "`tree.after` is for a node's script".into()));
            };
            if !seconds.is_finite() {
                return Err(located(
                    lua,
                    "`tree.after`: the seconds must be a number".into(),
                ));
            }
            let timer = s.next_timer.get();
            s.next_timer.set(timer + 1);
            s.timers
                .borrow_mut()
                .insert(timer, (frame.instance, crate::host::Due::Call(f)));
            s.with_ctx(|ctx, _| ctx.tree().script_after(frame.id, seconds, timer))
        })?,
    )?;
    // Persistent nodes (ADR-059).
    let s = shared.clone();
    t.raw_set(
        "keep",
        lua.create_function(move |lua, ud: AnyUserData| {
            let (id, name) = {
                let h = ud
                    .borrow::<NodeHandle>()
                    .map_err(|_| located(lua, "`tree.keep` takes a node".into()))?;
                (h.id, h.with_node(|n| n.name().to_string())?)
            };
            let refused = s.with_ctx(|ctx, _| {
                let tree = ctx.tree();
                if tree.root() == Some(id) {
                    return Some("the scene's root cannot be kept".to_string());
                }
                if tree.find_persistent(&name).is_some_and(|other| other != id) {
                    return Some(format!("a node named `{name}` is kept already"));
                }
                ctx.make_persistent(id);
                None
            })?;
            match refused {
                Some(why) => Err(located(lua, format!("`tree.keep`: {why}"))),
                None => Ok(()),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "kept",
        lua.create_function(move |lua, name: String| {
            match s.with_ctx(|ctx, _| ctx.tree().find_persistent(&name))? {
                Some(id) => node(lua, &s, id),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "view_size",
        lua.create_function(move |_, ()| {
            let r = s.with_ctx(|ctx, _| ctx.viewport())?;
            Ok(mlua::Vector::new(r.w, r.h, 0.0))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "quit",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.quit()))?,
    )?;
    Ok(t)
}

/// `tree.new(class, props?, parent?)` (v0.5 E1): a node of a registered
/// class, its properties set from `props` (each checked like a script's
/// `node.key = value`; `name` names it, `script` gives it a script),
/// added under `parent` if one is given, else left floating until
/// `parent:add_child(node)`.
fn new_node(
    lua: &Lua,
    s: &Rc<Shared>,
    class: &str,
    props: Option<Table>,
    parent: Option<AnyUserData>,
) -> mlua::Result<Value> {
    use ember_scene::ClassDbNodes;
    let classes = s.classes.borrow().clone().ok_or_else(|| {
        located(
            lua,
            "`tree.new`: this game's script host has no classes to build with".into(),
        )
    })?;
    let Some(mut made_node) = classes.instantiate_node(class) else {
        let known = ember_scene::BUILTIN_CLASSES;
        let near = known
            .iter()
            .find(|k| k.eq_ignore_ascii_case(class))
            .map(|k| format!(" (did you mean {k}?)"))
            .unwrap_or_default();
        return Err(located(
            lua,
            format!("`tree.new`: no node class `{class}`{near}"),
        ));
    };
    let mut script = None;
    if let Some(props) = props {
        for pair in props.pairs::<String, Value>() {
            let (key, value) = pair?;
            match key.as_str() {
                "name" => {
                    let name = String::from_lua(value, lua)
                        .map_err(|_| located(lua, "`tree.new`: `name` is text".into()))?;
                    made_node.set_name(name);
                    continue;
                }
                "script" => {
                    let path = String::from_lua(value, lua)
                        .map_err(|_| located(lua, "`tree.new`: `script` is a path".into()))?;
                    script = Some(path);
                    continue;
                }
                _ => {}
            }
            let Some(current) = made_node.get_property(&key) else {
                return Err(located(
                    lua,
                    format!("`tree.new`: a {class} has no property `{key}`"),
                ));
            };
            let v = crate::bridge::from_lua_like(&value, &current)
                .map_err(|e| located(lua, format!("`tree.new`: `{key}`: {e}")))?;
            if !made_node.set_property(&key, &v) {
                return Err(located(
                    lua,
                    format!("`tree.new`: `{key}` would not take {v:?}"),
                ));
            }
        }
    }
    let parent = match parent {
        Some(ud) => Some(
            ud.borrow::<NodeHandle>()
                .map_err(|_| located(lua, "`tree.new`: the parent must be a node".into()))?
                .id,
        ),
        None => None,
    };
    let made = s.with_ctx(|ctx, _| {
        let tree = ctx.tree();
        let id = tree.insert_boxed(made_node);
        if let Some(path) = script {
            tree.set_script(id, ember_scene::ScriptRef::new(path));
        }
        if let Some(parent) = parent
            && let Err(e) = tree.attach(id, parent)
        {
            tree.remove(id);
            return Err(e.to_string());
        }
        Ok(id)
    })?;
    match made {
        Ok(id) => node(lua, s, id),
        Err(e) => Err(located(lua, format!("`tree.new`: {e}"))),
    }
}

/// What `audio.play` gives back: one playing sound.
struct Sound {
    shared: Weak<Shared>,
    id: SoundId,
}

impl Sound {
    fn audio<R>(&self, f: impl FnOnce(&mut dyn AudioServer, SoundId) -> R) -> mlua::Result<R> {
        let shared = self
            .shared
            .upgrade()
            .ok_or_else(|| mlua::Error::runtime("the game of this sound is gone"))?;
        shared.with_ctx(|ctx, _| f(ctx.audio(), self.id))
    }
}

impl UserData for Sound {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("stop", |_, this, ()| this.audio(|a, id| a.stop(id)));
        methods.add_method("set_volume", |_, this, volume: f32| {
            this.audio(|a, id| a.set_volume(id, volume.clamp(0.0, 1.0)))
        });
        methods.add_method("is_playing", |_, this, ()| {
            this.audio(|a, id| a.is_playing(id))
        });
        methods.add_method("set_position", |lua, this, to: Vector| {
            let shared = this
                .shared
                .upgrade()
                .ok_or_else(|| mlua::Error::runtime("the game of this sound is gone"))?;
            let moved =
                shared.with_ctx(|ctx, _| ctx.move_sound(this.id, Vec2::new(to.x(), to.y())))?;
            if moved {
                Ok(())
            } else {
                Err(located(
                    lua,
                    "`sound:set_position`: this sound has no place: give `at` when playing it"
                        .to_string(),
                ))
            }
        });
    }
}

/// What `audio.play`'s last argument asks for.
#[derive(Default)]
struct Asked {
    group: String,
    at: Option<Vec2>,
    near: f32,
    reach: f32,
}

fn play_asked(options: &Table) -> Result<Asked, String> {
    let mut asked = Asked::default();
    let pixels = |key: &str, value: &mlua::Value| {
        let number = match value {
            mlua::Value::Number(n) => *n as f32,
            mlua::Value::Integer(n) => *n as f32,
            _ => -1.0,
        };
        (number >= 0.0 && number.is_finite())
            .then_some(number)
            .ok_or_else(|| format!("`{key}` is a number of pixels"))
    };
    for pair in options.pairs::<String, mlua::Value>() {
        let (key, value) = pair.map_err(|e| e.to_string())?;
        match (key.as_str(), &value) {
            ("group", mlua::Value::String(name)) => asked.group = name.to_string_lossy(),
            ("group", _) => return Err("`group` is a name".into()),
            ("at", mlua::Value::Vector(at)) => asked.at = Some(Vec2::new(at.x(), at.y())),
            ("at", _) => return Err("`at` is a vec2".into()),
            ("near", value) => asked.near = pixels("near", value)?,
            ("reach", value) => asked.reach = pixels("reach", value)?,
            _ => {
                return Err(format!(
                    "there is no option `{key}` (there are `group`, `at`, `near`, `reach`)"
                ));
            }
        }
    }
    Ok(asked)
}

/// Whether the group a sound of `path` would play in has a distance.
fn group_reaches(audio: &dyn AudioServer, group: &str, path: &str) -> bool {
    let group = (!group.is_empty()).then_some(group);
    audio
        .mix()
        .is_some_and(|mix| mix.hearing(mix.group_of(group, Some(path), false)).1 > 0.0)
}

/// Refuse a group the mix does not have: a typo would be silent.
fn check_group(audio: &dyn AudioServer, group: &str) -> Result<(), String> {
    match audio.mix() {
        Some(mix) if !group.is_empty() && mix.group(group).is_none() => {
            let names: Vec<&str> = mix.groups().iter().map(|g| g.name.as_str()).collect();
            Err(format!(
                "there is no group `{group}` (there are: {})",
                names.join(", ")
            ))
        }
        _ => Ok(()),
    }
}

fn audio(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "play",
        lua.create_function(
            move |lua,
                  (path, volume, pitch, options): (
                String,
                Option<f32>,
                Option<f32>,
                Option<Table>,
            )| {
                let asked = match &options {
                    Some(options) => play_asked(options)
                        .map_err(|e| located(lua, format!("`audio.play`: {e}")))?,
                    None => Asked::default(),
                };
                let cached = s.clips.borrow().get(&path).map(|h| h.get().id);
                let played = s.with_ctx(|ctx, _| {
                    let clip = match cached {
                        Some(id) => id,
                        None => {
                            let assets = ctx
                                .assets()
                                .ok_or_else(|| "no AssetServer to load it with".to_string())?;
                            let handle = assets
                                .audio_clip(&path, ctx.audio())
                                .map_err(|e| e.to_string())?;
                            let id = handle.get().id;
                            s.clips.borrow_mut().insert(path.clone(), handle);
                            id
                        }
                    };
                    check_group(ctx.audio(), &asked.group)?;
                    let options = PlayOptions::new()
                        .volume(volume.unwrap_or(1.0))
                        .pitch(pitch.unwrap_or(1.0))
                        .group(&asked.group)
                        .path(&path);
                    let Some(at) = asked.at else {
                        return Ok::<_, String>(ctx.audio().play_with(clip, &options));
                    };
                    if asked.reach <= 0.0 && !group_reaches(ctx.audio(), &asked.group, &path) {
                        return Err(
                            "`at` needs a distance: give `reach`, or give its group one in \
                             sound.emix"
                                .to_string(),
                        );
                    }
                    let hearing = Hearing {
                        source: SoundSource::At(at),
                        own: (asked.near, asked.reach),
                        of_group: true,
                    };
                    Ok(ctx.play_sound(clip, options, hearing))
                })?;
                let sound =
                    played.map_err(|e| located(lua, format!("`audio.play`: {path}: {e}")))?;
                lua.create_userdata(Sound {
                    shared: Rc::downgrade(&s),
                    id: sound,
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_ready",
        lua.create_function(move |lua, path: String| {
            let cached = s.clips.borrow().get(&path).map(|h| h.get().id);
            let ready = s.with_ctx(|ctx, _| {
                let clip = match cached {
                    Some(id) => id,
                    None => {
                        let assets = ctx
                            .assets()
                            .ok_or_else(|| "no AssetServer to load it with".to_string())?;
                        let handle = assets
                            .audio_clip(&path, ctx.audio())
                            .map_err(|e| e.to_string())?;
                        let id = handle.get().id;
                        s.clips.borrow_mut().insert(path.clone(), handle);
                        id
                    }
                };
                Ok::<_, String>(ctx.audio().is_clip_ready(clip))
            })?;
            ready.map_err(|e| located(lua, format!("`audio.is_ready`: {path}: {e}")))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "set_group_volume",
        lua.create_function(move |lua, (group, volume): (String, f32)| {
            let set = s.with_ctx(|ctx, _| {
                check_group(ctx.audio(), &group)?;
                ctx.audio().set_group_volume(&group, volume);
                Ok::<_, String>(())
            })?;
            set.map_err(|e| located(lua, format!("`audio.set_group_volume`: {e}")))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "group_volume",
        lua.create_function(move |lua, group: String| {
            let volume = s.with_ctx(|ctx, _| {
                check_group(ctx.audio(), &group)?;
                Ok::<_, String>(ctx.audio().group_volume(&group))
            })?;
            volume.map_err(|e| located(lua, format!("`audio.group_volume`: {e}")))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "set_master_volume",
        lua.create_function(move |_, volume: f32| {
            s.with_ctx(|ctx, _| ctx.audio().set_master_volume(volume.clamp(0.0, 1.0)))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "master_volume",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.audio().master_volume()))?,
    )?;
    Ok(t)
}

fn time(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "now",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.time()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "delta",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.delta()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "frame",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.frame()))?,
    )?;
    // Real time, the time scale aside (v0.5 E1): timers that run on
    // through a hit-stop.
    let s = shared.clone();
    t.raw_set(
        "real_delta",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.real_delta()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "real_now",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().real_time()))?,
    )?;
    Ok(t)
}

/// `replay`: keep the run, and save it (ADR-161).
fn replay(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "record",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().record_replay()))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "save",
        lua.create_function(move |_, name: Option<String>| {
            let name = name.unwrap_or_else(|| "replay".into());
            s.with_ctx(|ctx, _| ctx.tree().save_replay(&name))
        })?,
    )?;
    Ok(t)
}

/// `perf`: the profiler's last frame (v0.4 D3, ADR-099). Reading it turns
/// the profiler on; the first frame reads as zeros until one closes.
fn perf(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    use ember_scene::{FrameProfile, ScriptTime};
    fn last(ctx: &mut ember_scene::NodeContext) -> FrameProfile {
        let tree = ctx.tree();
        tree.set_profiling(true);
        tree.profile().clone()
    }
    fn script(lua: &Lua, s: &ScriptTime) -> mlua::Result<Table> {
        let t = lua.create_table()?;
        t.raw_set("path", s.path.as_str())?;
        t.raw_set("ms", s.ms)?;
        t.raw_set("calls", s.calls)?;
        Ok(t)
    }
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "frame",
        lua.create_function(move |lua, ()| {
            let f = s.with_ctx(|ctx, _| last(ctx))?;
            let t = lua.create_table()?;
            t.raw_set("frame", f.frame)?;
            t.raw_set("total", f.total_ms)?;
            t.raw_set("scripts", f.scripts_ms)?;
            t.raw_set("physics", f.physics_ms)?;
            t.raw_set("process", f.process_ms)?;
            t.raw_set("ui", f.ui_ms)?;
            t.raw_set("draw", f.draw_ms)?;
            t.raw_set("fps", f.fps)?;
            t.raw_set("draw_calls", f.draw_calls)?;
            t.raw_set("nodes", f.nodes)?;
            Ok(t)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "scripts",
        lua.create_function(move |lua, n: Option<usize>| {
            let f = s.with_ctx(|ctx, _| last(ctx))?;
            let list = lua.create_table()?;
            for (i, st) in f.scripts.iter().take(n.unwrap_or(usize::MAX)).enumerate() {
                list.raw_set(i + 1, script(lua, st)?)?;
            }
            Ok(list)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "slowest",
        lua.create_function(move |lua, ()| {
            let f = s.with_ctx(|ctx, _| last(ctx))?;
            f.slowest().map(|st| script(lua, st)).transpose()
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "stop",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().set_profiling(false)))?,
    )?;
    t.raw_set(
        "clock",
        lua.create_function(|_, ()| Ok(ember_core::perf::now()))?,
    )?;
    Ok(t)
}

/// `plugins`: the game's plugins that are on (ADR-144). Works outside
/// callbacks too.
fn plugins(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    use ember_assets::plugins::SettingValue;
    let t = lua.create_table()?;
    let s = shared.clone();
    t.raw_set(
        "enabled",
        lua.create_function(move |_, id: String| Ok(s.plugins.borrow().is_enabled(&id)))?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "settings",
        lua.create_function(move |lua, id: String| {
            let plugins = s.plugins.borrow();
            let Some(plugin) = plugins.get(&id) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            for (name, value) in &plugin.settings {
                match value {
                    SettingValue::Bool(b) => t.raw_set(name.as_str(), *b)?,
                    SettingValue::Int(i) => t.raw_set(name.as_str(), *i)?,
                    SettingValue::Float(f) => t.raw_set(name.as_str(), *f)?,
                    SettingValue::Text(text) => t.raw_set(name.as_str(), text.as_str())?,
                }
            }
            t.set_readonly(true);
            Ok(Value::Table(t))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "list",
        lua.create_function(move |lua, ()| {
            let list = lua.create_table()?;
            for (i, plugin) in s.plugins.borrow().iter().enumerate() {
                let t = lua.create_table()?;
                t.raw_set("id", plugin.id.as_str())?;
                t.raw_set("name", plugin.manifest.name.as_str())?;
                t.raw_set("version", plugin.manifest.version.as_str())?;
                list.raw_set(i + 1, t)?;
            }
            Ok(list)
        })?,
    )?;
    Ok(t)
}

/// Why `name` is not a file `require` may load, if it is not: it must be
/// under `scripts/`, or in the folder of a plugin that is on, outside
/// that plugin's `editor/` (which no build of the game has).
fn require_refusal(shared: &Shared, name: &str) -> Option<String> {
    if name.contains('\\')
        || name
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty())
    {
        return Some(format!(
            "`require`: `{name}` is not a file under `scripts/` or in a plugin"
        ));
    }
    if name.starts_with("scripts/") {
        return None;
    }
    let Some((id, rel)) = ember_assets::plugins::plugin_of(name) else {
        return Some(format!(
            "`require`: `{name}` is not a file under `scripts/` or in a plugin \
             (`plugins/<id>/…`)"
        ));
    };
    if !shared.plugins.borrow().is_enabled(id) {
        return Some(format!(
            "`require`: `{name}`: the plugin `{id}` is not on in this game \
             (the editor's Plugins dialog turns it on)"
        ));
    }
    if ember_assets::plugins::unshipped_dir(rel) == Some("editor") {
        return Some(format!(
            "`require`: `{name}` is one of the plugin's editor files, which no build of \
             the game has"
        ));
    }
    None
}

/// `require(name)`: a file under `scripts/` or in a plugin that is on
/// (`.luau` or `.lua` may be left off), run once in its own
/// environment; its result is cached.
fn require(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<mlua::Function> {
    let s = shared.clone();
    lua.create_function(move |lua, name: String| {
        if let Some(why) = require_refusal(&s, &name) {
            return Err(located(lua, why));
        }
        let candidates: Vec<String> = if name.ends_with(".luau") || name.ends_with(".lua") {
            vec![name.clone()]
        } else {
            vec![format!("{name}.luau"), format!("{name}.lua")]
        };
        if let Some(path) = candidates
            .iter()
            .find(|p| s.modules.borrow().contains_key(*p))
        {
            return Ok(s.modules.borrow()[path].clone());
        }
        let Some((path, text)) = candidates
            .iter()
            .find_map(|p| (s.source)(p).map(|t| (p.clone(), t)))
        else {
            return Err(located(lua, format!("`require`: `{name}` not found")));
        };
        if s.requiring.borrow().contains(&path) {
            let chain = s.requiring.borrow().join(" → ");
            return Err(located(
                lua,
                format!("`require`: a cycle: {chain} → {path}"),
            ));
        }
        let env = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set("__index", lua.globals())?;
        env.set_metatable(Some(meta))?;
        s.requiring.borrow_mut().push(path.clone());
        s.module_texts
            .borrow_mut()
            .insert(path.clone(), text.clone());
        // Not borrowed while the module runs: it may require another.
        let debugger = s.debugger.borrow().clone();
        let load = |text: &str| {
            lua.load(text)
                .set_name(format!("@{path}"))
                .set_environment(env.clone())
                .into_function()
        };
        // A module may be one expression, without its `return`.
        let result = load(&format!("return {text}"))
            .or_else(|_| load(&text))
            .and_then(|function| {
                if let Some(debugger) = &debugger {
                    debugger.loaded(lua, &path, &text, &function);
                    return debugger.call(&function, mlua::MultiValue::new());
                }
                function.call::<Value>(())
            });
        s.requiring.borrow_mut().pop();
        let value = match result? {
            Value::Nil => Value::Boolean(true),
            v => v,
        };
        s.modules.borrow_mut().insert(path, value.clone());
        Ok(value)
    })
}
