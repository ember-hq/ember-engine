//! The console (D2, ADR-098): a line of Luau typed into the running
//! game, or into the editor's open scene (`editor.rs`).
//!
//! A line is compiled as an expression first (`return <line>`), so
//! `tree.find("Player").position` shows its value, then as a statement
//! (`speed(0.5)`, `x = 3`). Its results are written back as Luau would
//! write them ([`show`]); its error is `console:1: message`.
//!
//! In the game, a line runs in the game's own VM, with its globals and
//! nodes, and the scene's root checked out as the running node (`root`).
//! Variables a line sets are kept for the next one, in an environment of
//! the console's own: the game's scripts never see them. The console
//! adds a few short helpers ([`HELPERS`]) to that environment only.

use crate::bridge::Typed;
use crate::host::Shared;
use crate::node::{NodeHandle, located};
use ember_core::Variant;
use mlua::{AnyUserData, Function, Lua, MultiValue, Table, Value};
use std::fmt::Write;
use std::rc::Rc;

/// The console's own helpers, in the game and in the editor, as the
/// API reference lists them: name, call, what it does.
pub const HELPERS: &[(&str, &str, &str)] = &[
    (
        "scene",
        "scene(path?)",
        "Playing: changes to the scene at `path` now. Editing: opens it (`scene()` names the open one).",
    ),
    (
        "spawn",
        "spawn(what, at?) → node",
        "Adds a scene (`\"enemies/bat.escene\"`) or a node class (`\"Sprite\"`) under the scene's root, at the point `at` if given. Editing, it is one undo step and returns the new node's path.",
    ),
    (
        "pause",
        "pause()",
        "Playing: pauses the game (only `always` nodes run).",
    ),
    ("resume", "resume()", "Playing: lets the game run again."),
    (
        "speed",
        "speed(scale?) → number",
        "Playing: sets the time scale (`speed(0.25)` is slow motion, `speed(1)` normal) and returns it.",
    ),
    ("help", "help()", "Prints these helpers."),
];

/// What the API reference says about the console.
pub const ABOUT: &str = "Run > Console in the editor (the bottom strip's Console tab), or the dev console of `ember-player` (the key left of 1, under Escape, or F1). **While playing**, a line runs in the game: its globals (`tree`, `input`, `perf`…), its nodes, and `root`, the scene's root node. **While editing**, it runs on the open scene with the `editor` table, each call one undo step (Cmd+Z undoes it). A line that is an expression shows its value (`tree.find(\"Player\").position` → `vec2(40, 200)`); variables set by one line are kept for the next. Up and Down go through the lines typed before. Same sandbox as a game's scripts: no `os`, `io` or files. These helpers are in the console only, never in a game's scripts:";

/// Compile `source` in `env`: as an expression (`return <source>`) if it
/// is one, else as a statement. The error is the statement's.
pub(crate) fn compile(lua: &Lua, source: &str, env: &Table) -> mlua::Result<Function> {
    let expression = lua
        .load(format!("return {source}"))
        .set_name("@console")
        .set_environment(env.clone())
        .into_function();
    if let Ok(f) = expression {
        return Ok(f);
    }
    lua.load(source)
        .set_name("@console")
        .set_environment(env.clone())
        .into_function()
}

/// A new environment for console lines: reads the VM's globals, keeps
/// its own.
pub(crate) fn environment(lua: &Lua) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.raw_set("__index", lua.globals())?;
    env.set_metatable(Some(meta))?;
    Ok(env)
}

/// `values` as one line, `None` for none.
pub(crate) fn show_all(
    values: &MultiValue,
    node: &dyn Fn(&AnyUserData) -> Option<String>,
) -> Option<String> {
    if values.is_empty() {
        return None;
    }
    let parts: Vec<String> = values.iter().map(|v| show(v, node)).collect();
    Some(parts.join(", "))
}

/// `value` as Luau would write it: `12`, `"hi"`, `vec2(3, 4)`,
/// `{ 1, 2, x = 3 }`; a node as `node` describes it.
pub fn show(value: &Value, node: &dyn Fn(&AnyUserData) -> Option<String>) -> String {
    let mut out = String::new();
    write_value(&mut out, value, node, 0);
    out
}

/// Tables are written this deep, with at most this many entries each.
const DEPTH: usize = 2;
const ENTRIES: usize = 24;

fn write_value(
    out: &mut String,
    value: &Value,
    node: &dyn Fn(&AnyUserData) -> Option<String>,
    depth: usize,
) {
    match value {
        Value::Nil => out.push_str("nil"),
        Value::Boolean(b) => {
            let _ = write!(out, "{b}");
        }
        Value::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Number(n) => out.push_str(&number(*n)),
        Value::Vector(v) => {
            let _ = write!(
                out,
                "vec2({}, {})",
                number(v.x().into()),
                number(v.y().into())
            );
        }
        Value::String(s) => {
            let _ = write!(out, "{:?}", s.to_string_lossy());
        }
        Value::Table(t) => write_table(out, t, node, depth),
        Value::Function(_) => out.push_str("function"),
        Value::UserData(ud) => {
            if let Ok(t) = ud.borrow::<Typed>() {
                match &t.0 {
                    Variant::Int(i) => {
                        let _ = write!(out, "{i}");
                    }
                    Variant::Float(f) => out.push_str(&number(*f)),
                    other => {
                        let _ = write!(out, "{other:?}");
                    }
                }
            } else if let Some(text) = node(ud) {
                out.push_str(&text);
            } else {
                out.push_str("userdata");
            }
        }
        other => out.push_str(other.type_name()),
    }
}

fn write_table(
    out: &mut String,
    t: &Table,
    node: &dyn Fn(&AnyUserData) -> Option<String>,
    depth: usize,
) {
    if depth >= DEPTH {
        out.push_str("{…}");
        return;
    }
    let len = t.raw_len();
    let mut items: Vec<String> = Vec::new();
    for i in 1..=len.min(ENTRIES) {
        let v: Value = t.raw_get(i).unwrap_or(Value::Nil);
        let mut s = String::new();
        write_value(&mut s, &v, node, depth + 1);
        items.push(s);
    }
    let mut keyed: Vec<(String, Value)> = t
        .pairs::<Value, Value>()
        .flatten()
        .filter_map(|(k, v)| match k {
            Value::Integer(i) if i >= 1 && (i as usize) <= len => None,
            Value::String(s) => {
                let s = s.to_string_lossy();
                let plain = s.chars().all(|c| c.is_alphanumeric() || c == '_')
                    && !s.starts_with(|c: char| c.is_ascii_digit())
                    && !s.is_empty();
                Some((if plain { s } else { format!("[{s:?}]") }, v))
            }
            Value::Integer(i) => Some((format!("[{i}]"), v)),
            Value::Number(n) => Some((format!("[{}]", number(n)), v)),
            other => Some((format!("[{}]", other.type_name()), v)),
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    let room = ENTRIES.saturating_sub(items.len());
    let more = len.saturating_sub(ENTRIES) + keyed.len().saturating_sub(room);
    for (k, v) in keyed.into_iter().take(room) {
        let mut s = format!("{k} = ");
        write_value(&mut s, &v, node, depth + 1);
        items.push(s);
    }
    if more > 0 {
        items.push(format!("… {more} more"));
    }
    if items.is_empty() {
        out.push_str("{}");
    } else {
        let _ = write!(out, "{{ {} }}", items.join(", "));
    }
}

/// A number as Luau prints it: `3`, `0.5`, `1e+20`.
fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else if n.is_finite() {
        let short = format!("{n:.6}");
        let short = short.trim_end_matches('0').trim_end_matches('.');
        if short.parse::<f64>().ok() == Some(n) || n.abs() >= 1e-4 {
            short.to_string()
        } else {
            format!("{n}")
        }
    } else if n.is_nan() {
        "nan".into()
    } else if n > 0.0 {
        "inf".into()
    } else {
        "-inf".into()
    }
}

/// The game console's environment: the VM's globals, then [`HELPERS`].
pub(crate) fn game_environment(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let env = environment(lua)?;
    let s = shared.clone();
    env.raw_set(
        "scene",
        lua.create_function(move |lua, path: Option<String>| {
            let Some(path) = path else {
                return Err(located(
                    lua,
                    "`scene(path)`: name the scene to change to (\"scenes/level2.escene\")".into(),
                ));
            };
            s.with_ctx(|ctx, _| ctx.change_scene(path))
        })?,
    )?;
    let s = shared.clone();
    env.raw_set(
        "spawn",
        lua.create_function(move |lua, (what, at): (String, Option<mlua::Vector>)| {
            spawn(lua, &s, &what, at)
        })?,
    )?;
    let s = shared.clone();
    env.raw_set(
        "pause",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().set_paused(true)))?,
    )?;
    let s = shared.clone();
    env.raw_set(
        "resume",
        lua.create_function(move |_, ()| s.with_ctx(|ctx, _| ctx.tree().set_paused(false)))?,
    )?;
    let s = shared.clone();
    env.raw_set(
        "speed",
        lua.create_function(move |_, scale: Option<f32>| {
            s.with_ctx(|ctx, _| {
                if let Some(scale) = scale {
                    ctx.tree().set_time_scale(scale);
                }
                ctx.tree().time_scale()
            })
        })?,
    )?;
    env.raw_set("help", help(lua, lua.globals().get("print")?)?)?;
    Ok(env)
}

/// `help()`: prints the helpers through `print`, one a line.
pub(crate) fn help(lua: &Lua, print: Function) -> mlua::Result<Function> {
    lua.create_function(move |_, ()| {
        for (_, call, doc) in HELPERS {
            print.call::<()>(format!("{call}: {doc}"))?;
        }
        Ok(())
    })
}

/// `spawn(what, at?)` in the game: a scene or a class under the root.
fn spawn(
    lua: &Lua,
    shared: &Rc<Shared>,
    what: &str,
    at: Option<mlua::Vector>,
) -> mlua::Result<Value> {
    let classes = shared.classes.borrow().clone().ok_or_else(|| {
        located(
            lua,
            "`spawn`: this game's script host has no classes to build with".into(),
        )
    })?;
    let place = at.map(|v| Variant::Vec2(glam::Vec2::new(v.x(), v.y())));
    let made = shared.with_ctx(|ctx, frame| -> Result<ember_scene::NodeId, String> {
        if what.ends_with(".escene") {
            let id = ctx
                .spawn_scene(&classes, what, frame.id)
                .map_err(|e| e.to_string())?;
            if let (Some(p), Some(n)) = (&place, ctx.tree().get_mut(id)) {
                n.set_property("position", p);
            }
            return Ok(id);
        }
        use ember_scene::ClassDbNodes;
        let Some(mut node) = classes.instantiate_node(what) else {
            let names = classes.names();
            let near = names
                .iter()
                .find(|n| n.eq_ignore_ascii_case(what))
                .map(|n| format!(" (did you mean `{n}`?)"))
                .unwrap_or_default();
            return Err(format!(
                "no scene or node class `{what}`{near}: a scene's path ends in .escene"
            ));
        };
        if let Some(p) = &place {
            node.set_property("position", p);
        }
        let tree = ctx.tree();
        let id = tree.insert_boxed(node);
        if let Err(e) = tree.attach(id, frame.id) {
            tree.remove(id);
            return Err(e.to_string());
        }
        Ok(id)
    })?;
    match made {
        Ok(id) => Ok(Value::UserData(
            lua.create_userdata(NodeHandle::new(shared, id))?,
        )),
        Err(e) => Err(located(lua, format!("`spawn`: {e}"))),
    }
}

/// A node handle as the console shows it: `<Sprite Level/Player>`, its
/// class and its path from the scene's root (`.` for the root); a node
/// that is gone is `<node, gone>`. `None` for other userdata.
pub(crate) fn describe_node(shared: &Rc<Shared>, ud: &AnyUserData) -> Option<String> {
    let id = ud.borrow::<NodeHandle>().ok()?.id;
    let classes = shared.classes.borrow().clone();
    let text = shared.with_ctx(|ctx, frame| {
        let tree = ctx.tree();
        // The running node is checked out: its own name and class come
        // from the frame.
        let name_of = |tree: &ember_scene::NodeTree, n: ember_scene::NodeId| -> Option<String> {
            if n == frame.id {
                // SAFETY: the frame's node, lent for the frame's life;
                // read only, no Lua runs meanwhile.
                return Some(unsafe { &*frame.node }.name().to_string());
            }
            tree.get(n).map(|node| node.name().to_string())
        };
        let class = if id == frame.id {
            // SAFETY: as above.
            classes
                .as_ref()
                .and_then(|c| c.class_name_of(unsafe { &*frame.node }))
        } else {
            tree.get(id)
                .and_then(|node| classes.as_ref().and_then(|c| c.class_name_of(node)))
        };
        if name_of(tree, id).is_none() {
            return "<node, gone>".to_string();
        }
        let mut names = Vec::new();
        let mut at = Some(id);
        while let Some(n) = at {
            if Some(n) == tree.root() {
                break;
            }
            names.push(name_of(tree, n).unwrap_or_default());
            at = tree.parent(n);
        }
        names.reverse();
        let path = if names.is_empty() {
            ".".to_string()
        } else {
            names.join("/")
        };
        format!("<{} {path}>", class.unwrap_or("Node"))
    });
    text.ok()
}
