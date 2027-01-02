//! The editor's Luau API (ADR-091): an `editor` table that edits the
//! open scene, for `ember-editor run`, the console (D2) and the bridge
//! (D6).
//!
//! Only this crate may use `mlua`, and it cannot see the editor's
//! `Document`, so the editor comes in through [`SceneEditor`]: Variants
//! and node paths in, paths and errors out. [`run`] opens a VM with the
//! same sandbox as a game's scripts (no `os`, `io`, `require`), adds
//! `editor`, `vec2`, `float`, `int` and `print`, and runs one file.
//!
//! Each call that changes the scene is one undo step: the binding
//! brackets it with [`SceneEditor::begin_step`] and
//! [`SceneEditor::end_step`], which also undoes a call that failed half
//! way (an `add` whose third property was refused leaves nothing).

use crate::bridge::{Typed, from_lua, to_lua};
use crate::node::located;
use crate::{ScriptError, ScriptVm};
use ember_core::Variant;
use ember_scene::ConsoleReply;
use mlua::{Lua, Table, Value, Vector};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// One node of the open scene, as `editor.nodes()` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    /// From the root: `.` for the root, `Room/Shelves` below it.
    pub path: String,
    pub name: String,
    pub class: String,
    pub script: Option<String>,
    /// For an instance root: the scene it instances.
    pub instance: Option<String>,
    /// Inside an instance: its nested scene owns it.
    pub locked: bool,
}

/// What `editor.*` calls reach: the editor's open scene. Scenes and
/// scripts are named from the project folder, nodes by their path from
/// the root (`.` is the root). Errors are plain sentences; the binding
/// adds the script's file and line.
pub trait SceneEditor {
    /// Open `scene`; refused while the open one has unsaved changes.
    fn open(&mut self, scene: &str) -> Result<(), String>;
    /// Write a new scene with one `class` root named after the file,
    /// and open it.
    fn create(&mut self, scene: &str, class: &str) -> Result<(), String>;
    fn save(&mut self) -> Result<(), String>;
    /// What the AI's task under way has changed (ADR-160); `None` with
    /// no task, and where there is no window to review in.
    fn changes(&mut self) -> Option<Variant> {
        None
    }
    /// The breakpoints of the script `path` (ADR-163), lines from 1, in
    /// place of those it had; where there is no window to debug in, an
    /// error.
    fn breakpoints(&mut self, _path: &str, _lines: &[u32]) -> Result<(), String> {
        Err("breakpoints are set in the editor window".into())
    }
    /// Draw the running game's collision shapes, or stop (ADR-164).
    fn show_shapes(&mut self, _on: bool) -> Result<(), String> {
        Err("collision shapes are shown in the editor window".into())
    }
    /// What the type checker finds in the game's scripts, or in `path`
    /// (ADR-162), as a list.
    fn check(&mut self, _path: Option<&str>) -> Result<Variant, String> {
        Err("this editor cannot check scripts".into())
    }
    /// The way between two places of the open scene, or what closes it
    /// (ADR-165): `from`, `to` and the options of `editor.find_path`.
    fn find_path(
        &mut self,
        _args: &std::collections::BTreeMap<String, Variant>,
    ) -> Result<Variant, String> {
        Err("this editor cannot look for ways".into())
    }
    /// Where a text is in the game's files (ADR-164): `find`, and the
    /// options of `editor.find_in_project`.
    fn find_in_project(
        &mut self,
        _args: &std::collections::BTreeMap<String, Variant>,
    ) -> Result<Variant, String> {
        Err("the game's files are not open to this script".into())
    }
    /// What replacing `find` with `replace` changes, and with `apply` the
    /// change itself (ADR-164).
    fn replace_in_project(
        &mut self,
        _args: &std::collections::BTreeMap<String, Variant>,
    ) -> Result<Variant, String> {
        Err("the game's files are not open to this script".into())
    }
    /// The open scene, if any.
    fn scene(&self) -> Option<String>;
    /// Every scene of the project, sorted.
    fn scenes(&self) -> Vec<String>;
    /// `under` and the nodes below it, in outline order.
    fn nodes(&self, under: &str) -> Result<Vec<NodeInfo>, String>;
    /// The paths of the selected nodes, the main one first.
    fn selection(&self) -> Vec<String>;
    /// Select these nodes, the first as the main one; none clears it.
    /// Not an undo step, as a click in the scene is not.
    fn select(&mut self, nodes: &[String]) -> Result<(), String>;
    /// A new `class` node, last child of `parent`; returns its path.
    fn add(&mut self, class: &str, parent: &str, name: Option<&str>) -> Result<String, String>;
    /// An instance of `scene` (from the project folder), last child of
    /// `parent`; returns its path.
    fn instance(&mut self, scene: &str, parent: &str, name: Option<&str>)
    -> Result<String, String>;
    fn remove(&mut self, node: &str) -> Result<(), String>;
    /// Returns the new path.
    fn rename(&mut self, node: &str, name: &str) -> Result<String, String>;
    /// Under `parent`, at `index` (0-based; `None`: last). Returns the
    /// new path.
    fn reparent(
        &mut self,
        node: &str,
        parent: &str,
        index: Option<usize>,
    ) -> Result<String, String>;
    /// A property, or the value of the node's script export `key`.
    fn get(&self, node: &str, key: &str) -> Result<Variant, String>;
    /// A property, or the node's script export `key`. A number takes the
    /// kind the property holds.
    fn set(&mut self, node: &str, key: &str, value: &Variant) -> Result<(), String>;
    fn set_script(&mut self, node: &str, script: Option<&str>) -> Result<(), String>;
    fn set_group(&mut self, node: &str, group: &str, on: bool) -> Result<(), String>;
    fn connect(&mut self, from: &str, signal: &str, to: &str, method: &str) -> Result<(), String>;
    /// Keep (`keep`) or go back to the rest pose of the bones of `node`
    /// and under it. How many bones.
    fn rest_pose(&mut self, _node: &str, _keep: bool) -> Result<usize, String> {
        Err("no bones here".into())
    }
    /// Write the pictures of the skeleton `node` as the skin `name`.
    /// How many parts.
    fn save_skin(&mut self, _node: &str, _name: &str) -> Result<usize, String> {
        Err("no skins here".into())
    }
    /// Make the mesh of a `Sprite` or `Mesh2D`. How many corners.
    fn make_mesh(&mut self, _node: &str, _spacing: f32) -> Result<usize, String> {
        Err("no meshes here".into())
    }
    /// Give or take a bone's hold on the corners near a point of the
    /// picture. How many corners.
    fn paint_weight(
        &mut self,
        _node: &str,
        _bone: &str,
        _at: (f32, f32),
        _radius: f32,
        _amount: f32,
    ) -> Result<usize, String> {
        Err("no meshes here".into())
    }
    /// Make a scene from a Spine export in the game. A report.
    fn import_spine(&mut self, _json: &str, _into: &str) -> Result<String, String> {
        Err("no importer here".into())
    }
    /// An operation on a `.eanim` file, for `editor.animation` and the
    /// functions that change one.
    fn animation(
        &mut self,
        _op: &str,
        _args: &std::collections::BTreeMap<String, Variant>,
    ) -> Result<Variant, String> {
        Err("animation files are not open to this script".into())
    }
    /// An operation on the sound mix, `sound.emix`, for `editor.sound_mix`
    /// and the functions that change it.
    fn sound(
        &mut self,
        _op: &str,
        _args: &std::collections::BTreeMap<String, Variant>,
    ) -> Result<Variant, String> {
        Err("the sound mix is not open to this script".into())
    }
    fn undo(&mut self) -> Result<bool, String>;
    fn redo(&mut self) -> Result<bool, String>;
    /// The calls until [`Self::end_step`] are one undo step.
    fn begin_step(&mut self);
    /// Close the step: kept when `ok`, undone and dropped otherwise.
    fn end_step(&mut self, ok: bool);
}

/// Keys of `editor.add` / `editor.instance`'s table that are not
/// properties. No built-in class exports one of them (tested).
pub const RESERVED: &[&str] = &["parent", "name", "script", "groups"];

/// The `editor` table's functions, documented (`API.md`); checked
/// against what [`run`] registers.
pub const ENTRIES: &[(&str, &str, &str)] = &[
    (
        "open",
        "editor.open(scene)",
        "Opens a scene (`\"scenes/level1.escene\"`, from the project folder). Refused while the open one has unsaved changes.",
    ),
    (
        "new",
        "editor.new(scene, class?)",
        "Writes a new scene whose root is a `class` (default `Node2D`) named after the file, and opens it. Refused if the file exists.",
    ),
    (
        "save",
        "editor.save()",
        "Saves the open scene. Nothing is saved without it.",
    ),
    (
        "changes",
        "editor.changes() -> table?",
        "What the AI's task under way has changed: `{ by, reason, files = { { path, change, you_saved, unsaved, lines, nodes } } }`; `nil` with no task. Keeping and rejecting are the user's, in the editor window.",
    ),
    (
        "check",
        "editor.check(path?) -> { problems }",
        "Type checks the game's saved scripts, or the one at `path`: `{ file, line, column, severity, message }` each.",
    ),
    (
        "find_path",
        "editor.find_path(from, to, { map? }?) -> table",
        "The way between two places of the open scene over a `NavMap2D`, each a vector or a node's path: `{ found, map, agent_radius, points, length }`. Without one, `why` says it in words and `blocked_by = { { path, class, at } }` names what is in the way; `widest_gap = { at, agent_radius }` is a gap that is only too narrow. `map` is the map's path; else it is the one the `NavAgent2D` at `from` takes, or the one `from` is on.",
    ),
    (
        "find_in_project",
        "editor.find_in_project(find, { match_case?, whole_word?, regex?, path?, limit? }?) -> table",
        "Finds a text in the game's scripts, shaders, notes, scenes and data: `{ files = { { path, unsaved, matches = { { line, column, text } } } }, total, more, too_long }`. `path` keeps to a file or a folder; `limit` is 200 unless given. A match lies on one line. Text not saved yet in the Script view is what is searched.",
    ),
    (
        "replace_in_project",
        "editor.replace_in_project(find, replace, { match_case?, whole_word?, regex?, path?, leave_out?, apply? }?) -> table",
        "What replacing a text in the scripts, shaders and notes would change, each match with its `new_text`; with `apply = true`, changes it. Scenes and data files are listed, never changed. `leave_out` lists files or places (`\"scripts/a.luau:12\"`) to keep. With `regex`, `$1` is a group. Files are written at once, but one with unsaved work in the Script view stays unsaved (`not_saved`). **Undo Replace** in the Search window puts them back.",
    ),
    (
        "show_shapes",
        "editor.show_shapes(on)",
        "Draw the collision shapes over the running game, or stop. Only in the editor window.",
    ),
    (
        "breakpoints",
        "editor.breakpoints(path, lines)",
        "Stop Play where the script at `path` reaches one of `lines` (from 1), in place of the breakpoints it had; `{}` removes them. Only in the editor window.",
    ),
    (
        "scene",
        "editor.scene() -> string?",
        "The open scene's path.",
    ),
    (
        "scenes",
        "editor.scenes() -> { string }",
        "Every scene of the project, sorted.",
    ),
    (
        "nodes",
        "editor.nodes(under?) -> { node }",
        "The nodes from `under` (default the root) down, in outline order: `{ path, name, class, script?, instance?, locked }`.",
    ),
    (
        "selection",
        "editor.selection() -> { string }",
        "The paths of the selected nodes, the main one first; empty with none.",
    ),
    (
        "select",
        "editor.select(nodes)",
        "Selects a node by its path, or a list of them; `{}` clears the selection. Not an undo step.",
    ),
    (
        "add",
        "editor.add(class, fields?) -> path",
        "Adds a node. `fields` may hold `parent` (default `\".\"`), `name`, `script`, `groups`, then properties and script exports: `editor.add(\"Sprite\", { parent = \"Room\", texture = \"art/bone.png\", position = vec2(40, 200) })`.",
    ),
    (
        "instance",
        "editor.instance(scene, fields?) -> path",
        "Places an instance of another scene, with the same `fields` as `add` (no `script`).",
    ),
    (
        "set",
        "editor.set(node, key, value) / editor.set(node, { key = value, … })",
        "Sets properties or script exports. A number takes the kind the property holds. A file it names (a texture, a tile set, a shader, a scene…) must be in the project: an error names the nearest one; `\"\"` clears it.",
    ),
    (
        "get",
        "editor.get(node, key) -> value",
        "A property or a script export's value.",
    ),
    (
        "remove",
        "editor.remove(node)",
        "Removes a node and its children.",
    ),
    (
        "rename",
        "editor.rename(node, name) -> path",
        "Renames a node; returns its new path.",
    ),
    (
        "move",
        "editor.move(node, parent, index?) -> path",
        "Moves a node under `parent`, at `index` (1 is first; default last); returns its new path.",
    ),
    (
        "script",
        "editor.script(node, path?)",
        "Attaches a script (`\"scripts/door.luau\"`), or detaches it with no path.",
    ),
    (
        "set_rest",
        "editor.set_rest(node) -> count",
        "Keeps the pose of the bones of `node` and under it as their rest pose.",
    ),
    (
        "reset_pose",
        "editor.reset_pose(node) -> count",
        "Puts the bones of `node` and under it back in their rest pose.",
    ),
    (
        "save_skin",
        "editor.save_skin(node, name) -> count",
        "Writes the pictures the parts of a `Skeleton2D` show now into its `.eskin` file as the skin `name`.",
    ),
    (
        "make_mesh",
        "editor.make_mesh(node, spacing?) -> count",
        "Makes the mesh of a `Sprite` or `Mesh2D` under a skeleton: triangles `spacing` pixels wide that follow the bones over the picture. Returns how many corners.",
    ),
    (
        "paint_weight",
        "editor.paint_weight(node, bone, x, y, radius, amount) -> count",
        "Gives (`amount` up to 1) or takes (down to -1) a bone's hold on the mesh corners within `radius` of the picture pixel `x, y`. `bone` is a path from the skeleton.",
    ),
    (
        "import_spine",
        "editor.import_spine(json, folder?) -> report",
        "Makes a scene, its animations and skins from a Spine JSON export lying in the game folder, into `folder` (default `spine/<name>`).",
    ),
    (
        "group",
        "editor.group(node, group, on?)",
        "Puts the node in a group, or takes it out with `on = false`.",
    ),
    (
        "connect",
        "editor.connect(from, signal, to, method)",
        "Connects a signal of `from` to a function of `to`, saved with the scene.",
    ),
    (
        "undo",
        "editor.undo() -> boolean",
        "Undoes the last change (one `editor` call is one change); false if there was none.",
    ),
    (
        "redo",
        "editor.redo() -> boolean",
        "Does again what `undo` undid; false if there was nothing.",
    ),
    (
        "animation",
        "editor.animation(file) -> table",
        "The animations of a `.eanim` file, by name: `{ length, repeat, tracks }`, each track with its `node`, `property` and `keys`.",
    ),
    (
        "set_animation",
        "editor.set_animation(file, name, { length?, repeat? }?)",
        "Makes an animation, and its file, or changes its length or `repeat` (`\"Once\"`, `\"Loop\"`, `\"PingPong\"`). Written at once, like every change to a `.eanim` file.",
    ),
    (
        "remove_animation",
        "editor.remove_animation(file, name)",
        "Takes an animation out of its file.",
    ),
    (
        "rename_animation",
        "editor.rename_animation(file, name, to)",
        "Renames an animation; the states of the file's machines that play it follow. Scenes and scripts that name it are left as they are.",
    ),
    (
        "machines",
        "editor.machines(file) -> table",
        "The state machines of a `.eanim` file, by name: `{ start, states, transitions }`.",
    ),
    (
        "set_machine",
        "editor.set_machine(file, name, { start, states, transitions? })",
        "Makes or replaces a state machine. `states` maps a name to an animation, or to `{ animation, speed? }`. A transition is `{ from, to, blend?, at_end?, when? }`; `from` may be `\"*\"`, and `when` lists `{ param }` (a trigger) or `{ param, \"is\"|\"not\"|\"above\"|\"below\", value }`.",
    ),
    (
        "remove_machine",
        "editor.remove_machine(file, name)",
        "Takes a state machine out of its file.",
    ),
    (
        "sound_mix",
        "editor.sound_mix() -> table",
        "The sound mix (`sound.emix`): `groups` by name (`volume`, `parent`, `near`, `reach`, `effects`), `ducking` and `clips`.",
    ),
    (
        "set_group",
        "editor.set_group(name, { volume?, parent?, near?, reach?, effects? }?)",
        "Makes a volume group, or changes what is given. `parent = \"\"` is the master. `effects` is the whole list: `{ type = \"Echo\", seconds, feedback, mix }`, `{ type = \"LowPass\", hertz }`, `{ type = \"HighPass\", hertz }`. Written at once, like every change to the mix.",
    ),
    (
        "remove_group",
        "editor.remove_group(name)",
        "Takes a group out of the file; `music`, `effects` and `voice` go back to their plain selves.",
    ),
    (
        "set_ducking",
        "editor.set_ducking(lower, under, { to?, attack?, release? }?)",
        "Turns `lower` down while anything sounds in `under`, or changes how.",
    ),
    (
        "remove_ducking",
        "editor.remove_ducking(lower, under)",
        "Takes a ducking rule away.",
    ),
    (
        "set_clip",
        "editor.set_clip(path, group)",
        "A sound file, or a folder ending in `/`, and the group it plays in.",
    ),
    (
        "remove_clip",
        "editor.remove_clip(path)",
        "Takes a file or folder out of the list.",
    ),
    (
        "set_key",
        "editor.set_key(file, name, at, key)",
        "A key at `at` seconds, in place of one there. `{ node, property, value, ease? }` moves a property, `{ node?, method, args? }` calls a script method, `{ clip, volume?, pitch? }` plays a sound.",
    ),
    (
        "remove_key",
        "editor.remove_key(file, name, at, track?)",
        "Takes a key away. `track` is `{ node, property }`, `{ node }` for calls, or nothing for sounds.",
    ),
    (
        "move_key",
        "editor.move_key(file, name, from, to, track?)",
        "Moves the key at `from` seconds to `to`, on the same track.",
    ),
];

/// What the scripts and paths section of `API.md` says about `editor`.
pub const ABOUT: &str = "Only in an **editor script**, run by `ember-editor run <project> <script.luau>`, the editor's Console tab while no game plays, and the editor bridge's `run_luau`; never in a game. It edits scenes as the editor's own panels do: each call is one undo step, checked like an inspector edit. Nodes are named by their path from the root (`\".\"` is the root, `\"Room/Shelves\"` below it). `vec2`, `float`, `int`, `print` and Luau's `math`, `string`, `table` and `vector` work as in a game; `os`, `io`, `require` and the game's tables (`input`, `tree`…) do not.";

/// How long a script may run before it is stopped.
pub const TIME_LIMIT: Duration = Duration::from_secs(60);

/// Run the editor script `source` (named `path` in errors) on `editor`,
/// lines of `print` going to `out`.
pub fn run(
    path: &str,
    source: &str,
    editor: &mut dyn SceneEditor,
    out: &mut dyn FnMut(&str),
) -> crate::Result<()> {
    let vm = ScriptVm::new()?;
    let lua = vm.lua();
    let deadline = Instant::now() + TIME_LIMIT;
    lua.set_interrupt(move |lua| {
        if Instant::now() >= deadline {
            return Err(located(
                lua,
                format!(
                    "ran for more than {} s without stopping (a loop that never ends?)",
                    TIME_LIMIT.as_secs()
                ),
            ));
        }
        Ok(mlua::VmState::Continue)
    });
    let editor = RefCell::new(editor);
    let out = RefCell::new(out);
    lua.scope(|scope| {
        let g = lua.globals();
        numbers(lua, &g)?;
        let (t, print) = api(lua, scope, &editor, &out)?;
        g.set("print", print)?;
        g.set("editor", t)?;
        // As `ScriptVm::seal`: the libraries and these globals become
        // read-only; the script's own globals go to its environment.
        lua.sandbox(true)?;
        lua.load(source).set_name(format!("@{path}")).exec()
    })
    .map_err(ScriptError::from)
}

/// `vec2`, `float` and `int`, as in a game.
pub(crate) fn numbers(lua: &Lua, g: &Table) -> mlua::Result<()> {
    g.set(
        "vec2",
        lua.create_function(|_, (x, y): (f32, f32)| Ok(Vector::new(x, y, 0.0)))?,
    )?;
    g.set(
        "float",
        lua.create_function(|_, x: f64| Ok(Typed(Variant::Float(x))))?,
    )?;
    g.set(
        "int",
        lua.create_function(|lua, x: f64| {
            if x.fract() != 0.0 || !x.is_finite() {
                return Err(located(lua, format!("`int({x})`: not a whole number")));
            }
            Ok(Typed(Variant::Int(x as i64)))
        })?,
    )?;
    Ok(())
}

type Out<'a> = RefCell<&'a mut dyn FnMut(&str)>;
type Ed<'a> = RefCell<&'a mut dyn SceneEditor>;

/// `print`, reaching `out` for the life of `scope`.
pub(crate) fn printer<'scope, 'env, 'b: 'env>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    out: &'env Out<'b>,
) -> mlua::Result<mlua::Function> {
    scope.create_function(|lua, args: mlua::Variadic<Value>| {
        let tostring: mlua::Function = lua.globals().get("tostring")?;
        let mut parts = Vec::with_capacity(args.len());
        for v in args {
            parts.push(tostring.call::<String>(v)?);
        }
        (out.borrow_mut())(&parts.join("\t"));
        Ok(())
    })
}

/// The `editor` table and `print`, reaching `editor` and `out` for the
/// life of `scope`.
pub(crate) fn api<'scope, 'env, 'a: 'env, 'b: 'env>(
    lua: &Lua,
    scope: &'scope mlua::Scope<'scope, 'env>,
    editor: &'env Ed<'a>,
    out: &'env Out<'b>,
) -> mlua::Result<(Table, mlua::Function)> {
    let print = printer(scope, out)?;
    let t = lua.create_table()?;
    let ed = editor;

    t.set(
        "open",
        scope.create_function(move |lua, scene: String| step(lua, ed, |e| e.open(&scene)))?,
    )?;
    t.set(
        "new",
        scope.create_function(move |lua, (scene, class): (String, Option<String>)| {
            step(lua, ed, |e| {
                e.create(&scene, class.as_deref().unwrap_or("Node2D"))
            })
        })?,
    )?;
    t.set(
        "save",
        scope.create_function(move |lua, ()| {
            let r = ed.borrow_mut().save();
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    t.set(
        "changes",
        scope.create_function(move |lua, ()| {
            let report = ed.borrow_mut().changes();
            match report {
                Some(report) => crate::bridge::to_lua(lua, &report),
                None => Ok(mlua::Value::Nil),
            }
        })?,
    )?;
    t.set(
        "check",
        scope.create_function(move |lua, path: Option<String>| {
            let report = ed.borrow_mut().check(path.as_deref());
            let report = report.map_err(|m| located(lua, m))?;
            crate::bridge::to_lua(lua, &report)
        })?,
    )?;
    t.set(
        "find_path",
        scope.create_function(move |lua, values: mlua::MultiValue| {
            let args = named_args(lua, &["from", "to"], values)?;
            let report = ed.borrow_mut().find_path(&args);
            let report = report.map_err(|m| located(lua, m))?;
            crate::bridge::to_lua(lua, &report)
        })?,
    )?;
    t.set(
        "find_in_project",
        scope.create_function(move |lua, values: mlua::MultiValue| {
            let args = named_args(lua, &["find"], values)?;
            let report = ed.borrow_mut().find_in_project(&args);
            let report = report.map_err(|m| located(lua, m))?;
            crate::bridge::to_lua(lua, &report)
        })?,
    )?;
    t.set(
        "replace_in_project",
        scope.create_function(move |lua, values: mlua::MultiValue| {
            let args = named_args(lua, &["find", "replace"], values)?;
            let report = ed.borrow_mut().replace_in_project(&args);
            let report = report.map_err(|m| located(lua, m))?;
            crate::bridge::to_lua(lua, &report)
        })?,
    )?;
    t.set(
        "show_shapes",
        scope.create_function(move |lua, on: bool| {
            let r = ed.borrow_mut().show_shapes(on);
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    t.set(
        "breakpoints",
        scope.create_function(move |lua, (path, lines): (String, Vec<u32>)| {
            let r = ed.borrow_mut().breakpoints(&path, &lines);
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    t.set(
        "scene",
        scope.create_function(move |_, ()| Ok(ed.borrow().scene()))?,
    )?;
    t.set(
        "scenes",
        scope.create_function(move |_, ()| Ok(ed.borrow().scenes()))?,
    )?;
    t.set(
        "nodes",
        scope.create_function(move |lua, under: Option<String>| {
            let list = ed
                .borrow()
                .nodes(under.as_deref().unwrap_or("."))
                .map_err(|m| located(lua, m))?;
            let rows = lua.create_table_with_capacity(list.len(), 0)?;
            for n in list {
                let row = lua.create_table()?;
                row.set("path", n.path)?;
                row.set("name", n.name)?;
                row.set("class", n.class)?;
                row.set("script", n.script)?;
                row.set("instance", n.instance)?;
                row.set("locked", n.locked)?;
                rows.raw_push(row)?;
            }
            Ok(rows)
        })?,
    )?;
    t.set(
        "selection",
        scope.create_function(move |_, ()| Ok(ed.borrow().selection()))?,
    )?;
    t.set(
        "select",
        scope.create_function(move |lua, nodes: Value| {
            let nodes = match nodes {
                Value::String(s) => vec![s.to_string_lossy()],
                Value::Table(t) => t
                    .sequence_values::<String>()
                    .collect::<mlua::Result<Vec<_>>>()?,
                other => {
                    return Err(located(
                        lua,
                        format!(
                            "editor.select takes a path or a list of them, not a {}",
                            other.type_name()
                        ),
                    ));
                }
            };
            let r = ed.borrow_mut().select(&nodes);
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    t.set(
        "add",
        scope.create_function(move |lua, (class, fields): (String, Option<Table>)| {
            let fields = Fields::read(lua, fields, true)?;
            step(lua, ed, |e| {
                let path = e.add(&class, &fields.parent, fields.name.as_deref())?;
                fields.apply(e, &path)
            })
        })?,
    )?;
    for (name, op) in [
        ("animation", "read"),
        ("set_animation", "set"),
        ("remove_animation", "remove"),
        ("rename_animation", "rename"),
        ("machines", "machines"),
        ("set_machine", "set_machine"),
        ("remove_machine", "remove_machine"),
        ("set_key", "set_key"),
        ("remove_key", "remove_key"),
        ("move_key", "move_key"),
    ] {
        t.set(
            name,
            scope.create_function(move |lua, values: mlua::MultiValue| {
                let args = animation_args(lua, op, values)?;
                let mut e = ed
                    .try_borrow_mut()
                    .map_err(|_| located(lua, "an editor call inside another".into()))?;
                let out = e.animation(op, &args).map_err(|m| located(lua, m))?;
                crate::bridge::to_lua(lua, &out)
            })?,
        )?;
    }
    for (name, op, leading) in [
        ("sound_mix", "read", &[][..]),
        ("set_group", "set_group", &["name"]),
        ("remove_group", "remove_group", &["name"]),
        ("set_ducking", "set_ducking", &["lower", "under"]),
        ("remove_ducking", "remove_ducking", &["lower", "under"]),
        ("set_clip", "set_clip", &["path", "group"]),
        ("remove_clip", "remove_clip", &["path"]),
    ] {
        t.set(
            name,
            scope.create_function(move |lua, values: mlua::MultiValue| {
                let args = named_args(lua, leading, values)?;
                let mut e = ed
                    .try_borrow_mut()
                    .map_err(|_| located(lua, "an editor call inside another".into()))?;
                let out = e.sound(op, &args).map_err(|m| located(lua, m))?;
                crate::bridge::to_lua(lua, &out)
            })?,
        )?;
    }
    t.set(
        "instance",
        scope.create_function(move |lua, (scene, fields): (String, Option<Table>)| {
            let fields = Fields::read(lua, fields, false)?;
            step(lua, ed, |e| {
                let path = e.instance(&scene, &fields.parent, fields.name.as_deref())?;
                fields.apply(e, &path)
            })
        })?,
    )?;
    t.set(
        "set",
        scope.create_function(
            move |lua, (node, key, value): (String, Value, Option<Value>)| {
                let pairs = match (key, value) {
                    (Value::String(k), Some(v)) => {
                        vec![(k.to_string_lossy(), value_of(lua, &v)?)]
                    }
                    (Value::Table(t), None) => properties(lua, &t, &[])?,
                    _ => {
                        return Err(located(
                            lua,
                            "editor.set(node, key, value) or editor.set(node, { key = value })"
                                .into(),
                        ));
                    }
                };
                step(lua, ed, |e| {
                    for (k, v) in &pairs {
                        e.set(&node, k, v).map_err(|m| format!("`{k}`: {m}"))?;
                    }
                    Ok(())
                })
            },
        )?,
    )?;
    t.set(
        "get",
        scope.create_function(move |lua, (node, key): (String, String)| {
            let v = ed.borrow().get(&node, &key).map_err(|m| located(lua, m))?;
            to_lua(lua, &v)
        })?,
    )?;
    t.set(
        "remove",
        scope.create_function(move |lua, node: String| step(lua, ed, |e| e.remove(&node)))?,
    )?;
    for (name, keep) in [("set_rest", true), ("reset_pose", false)] {
        t.set(
            name,
            scope.create_function(move |lua, node: String| {
                step(lua, ed, |e| e.rest_pose(&node, keep))
            })?,
        )?;
    }
    t.set(
        "save_skin",
        scope.create_function(move |lua, (node, name): (String, String)| {
            step(lua, ed, |e| e.save_skin(&node, &name))
        })?,
    )?;
    t.set(
        "make_mesh",
        scope.create_function(move |lua, (node, spacing): (String, Option<f32>)| {
            step(lua, ed, |e| e.make_mesh(&node, spacing.unwrap_or(0.0)))
        })?,
    )?;
    t.set(
        "paint_weight",
        scope.create_function(
            move |lua, (node, bone, x, y, radius, amount): (String, String, f32, f32, f32, f32)| {
                step(lua, ed, |e| {
                    e.paint_weight(&node, &bone, (x, y), radius, amount)
                })
            },
        )?,
    )?;
    t.set(
        "import_spine",
        scope.create_function(move |lua, (json, into): (String, Option<String>)| {
            step(lua, ed, |e| {
                e.import_spine(&json, into.as_deref().unwrap_or(""))
            })
        })?,
    )?;
    t.set(
        "rename",
        scope.create_function(move |lua, (node, name): (String, String)| {
            step(lua, ed, |e| e.rename(&node, &name))
        })?,
    )?;
    t.set(
        "move",
        scope.create_function(
            move |lua, (node, parent, index): (String, String, Option<i64>)| {
                let index = match index {
                    None => None,
                    Some(i) if i >= 1 => Some(i as usize - 1),
                    Some(i) => {
                        return Err(located(lua, format!("index {i}: the first is 1")));
                    }
                };
                step(lua, ed, |e| e.reparent(&node, &parent, index))
            },
        )?,
    )?;
    t.set(
        "script",
        scope.create_function(move |lua, (node, script): (String, Option<String>)| {
            step(lua, ed, |e| e.set_script(&node, script.as_deref()))
        })?,
    )?;
    t.set(
        "group",
        scope.create_function(
            move |lua, (node, group, on): (String, String, Option<bool>)| {
                step(lua, ed, |e| e.set_group(&node, &group, on.unwrap_or(true)))
            },
        )?,
    )?;
    t.set(
        "connect",
        scope.create_function(
            move |lua, (from, signal, to, method): (String, String, String, String)| {
                step(lua, ed, |e| e.connect(&from, &signal, &to, &method))
            },
        )?,
    )?;
    t.set(
        "undo",
        scope.create_function(move |lua, ()| {
            let r = ed.borrow_mut().undo();
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    t.set(
        "redo",
        scope.create_function(move |lua, ()| {
            let r = ed.borrow_mut().redo();
            r.map_err(|m| located(lua, m))
        })?,
    )?;
    Ok((t, print))
}

/// How long one console line may run before it is stopped.
pub const LINE_LIMIT: Duration = Duration::from_secs(10);

/// The editor's console with no game playing (D2, ADR-098): one VM kept
/// between lines, so a variable set by one is there for the next, with
/// the `editor` table on whichever [`SceneEditor`] each line is given
/// (the window's open scene). The console helpers
/// ([`crate::console::HELPERS`]) work on the scene: `scene` opens one,
/// `spawn` adds a node or an instance; the ones for a running game
/// say so.
pub struct EditorConsole {
    vm: ScriptVm,
    env: Table,
}

impl EditorConsole {
    pub fn new() -> crate::Result<Self> {
        let mut vm = ScriptVm::new()?;
        numbers(vm.lua(), &vm.lua().globals())?;
        vm.seal()?;
        let env = crate::console::environment(vm.lua())?;
        Ok(Self { vm, env })
    }

    /// Run one line on `editor`: what it printed, its value or its error.
    pub fn run(&mut self, source: &str, editor: &mut dyn SceneEditor) -> ConsoleReply {
        let lua = self.vm.lua();
        let deadline = Instant::now() + LINE_LIMIT;
        lua.set_interrupt(move |lua| {
            if Instant::now() >= deadline {
                return Err(located(
                    lua,
                    format!(
                        "ran for more than {} s without stopping (a loop that never ends?)",
                        LINE_LIMIT.as_secs()
                    ),
                ));
            }
            Ok(mlua::VmState::Continue)
        });
        let printed = RefCell::new(Vec::<String>::new());
        let mut sink = |line: &str| printed.borrow_mut().push(line.to_string());
        let editor = RefCell::new(editor);
        let out = RefCell::new(&mut sink as &mut dyn FnMut(&str));
        let env = &self.env;
        let result = lua.scope(|scope| {
            let (t, print) = api(lua, scope, &editor, &out)?;
            env.raw_set("editor", t)?;
            env.raw_set("help", crate::console::help(lua, print.clone())?)?;
            env.raw_set("print", print)?;
            let ed = &editor;
            env.raw_set(
                "scene",
                scope.create_function(move |lua, path: Option<String>| match path {
                    Some(p) => step(lua, ed, |e| e.open(&p)).map(|()| None),
                    None => Ok(ed.borrow().scene()),
                })?,
            )?;
            env.raw_set(
                "spawn",
                scope.create_function(move |lua, (what, at): (String, Option<mlua::Vector>)| {
                    step(lua, ed, |e| {
                        let path = if what.ends_with(".escene") {
                            e.instance(&what, ".", None)?
                        } else {
                            e.add(&what, ".", None)?
                        };
                        if let Some(at) = at {
                            let p = Variant::Vec2(glam::Vec2::new(at.x(), at.y()));
                            e.set(&path, "position", &p)
                                .map_err(|m| format!("`position`: {m}"))?;
                        }
                        Ok(path)
                    })
                })?,
            )?;
            for name in ["pause", "resume", "speed"] {
                env.raw_set(
                    name,
                    lua.create_function(
                        move |lua, _: mlua::Variadic<Value>| -> mlua::Result<()> {
                            Err(located(
                                lua,
                                format!("`{name}()` works while the game plays (F5)"),
                            ))
                        },
                    )?,
                )?;
            }
            let f = crate::console::compile(lua, source, env)?;
            let values = f.call::<mlua::MultiValue>(())?;
            Ok(crate::console::show_all(&values, &|_| None))
        });
        lua.remove_interrupt();
        let printed = printed.take();
        match result {
            Ok(value) => ConsoleReply {
                printed,
                value,
                error: None,
            },
            Err(e) => ConsoleReply {
                printed,
                value: None,
                error: Some(ScriptError::from(e).message),
            },
        }
    }
}

impl EditorConsole {
    /// What Tab completes for `before`, the line up to the cursor
    /// (ADR-106): the helpers, `editor` and its functions, the kept
    /// variables and the globals. Nothing runs.
    pub fn complete(&self, before: &str) -> ember_scene::Completion {
        let mut top: Vec<&str> = crate::console::HELPERS.iter().map(|h| h.0).collect();
        top.push("editor");
        let fixed = |path: &[String]| {
            (path.len() == 1 && path[0] == "editor")
                .then(|| ENTRIES.iter().map(|e| e.0.to_string()).collect())
        };
        crate::complete::complete(&self.env, before, &top, &fixed, &crate::complete::NoReach)
    }
}

/// Compile an editor script without running it (`ember-editor check`):
/// its syntax errors, as `path:line: message`.
pub fn compile(path: &str, source: &str) -> crate::Result<()> {
    let vm = ScriptVm::new()?;
    vm.lua()
        .load(source)
        .set_name(format!("@{path}"))
        .into_function()?;
    Ok(())
}

/// Run `f` as one undo step, raising its error at the script's line.
fn step<R>(
    lua: &Lua,
    ed: &RefCell<&mut dyn SceneEditor>,
    f: impl FnOnce(&mut dyn SceneEditor) -> Result<R, String>,
) -> mlua::Result<R> {
    let mut e = ed
        .try_borrow_mut()
        .map_err(|_| located(lua, "an editor call inside another".into()))?;
    e.begin_step();
    let r = f(&mut **e);
    e.end_step(r.is_ok());
    r.map_err(|m| located(lua, m))
}

/// The arguments of an animation function, by name: its leading ones, then
/// the entries of its table.
fn animation_args(
    lua: &Lua,
    op: &str,
    values: mlua::MultiValue,
) -> mlua::Result<std::collections::BTreeMap<String, Variant>> {
    let leading: &[&str] = match op {
        "read" | "machines" => &["file"],
        "set" | "remove" | "set_machine" | "remove_machine" => &["file", "name"],
        "move_key" => &["file", "name", "from", "to"],
        "rename" => &["file", "name", "to"],
        _ => &["file", "name", "at"],
    };
    named_args(lua, leading, values)
}

/// The first values by the names in `leading`, then a table's entries.
fn named_args(
    lua: &Lua,
    leading: &[&str],
    values: mlua::MultiValue,
) -> mlua::Result<std::collections::BTreeMap<String, Variant>> {
    let mut args = std::collections::BTreeMap::new();
    let mut values = values.into_iter();
    for key in leading {
        let value = values.next().unwrap_or(Value::Nil);
        args.insert((*key).to_string(), value_of(lua, &value)?);
    }
    if let Some(Value::Table(table)) = values.next() {
        for pair in table.pairs::<String, Value>() {
            let (key, value) = pair?;
            args.insert(key, value_of(lua, &value)?);
        }
    }
    Ok(args)
}

/// `value` as a Variant, the error at the script's line.
fn value_of(lua: &Lua, value: &Value) -> mlua::Result<Variant> {
    from_lua(value).map_err(|m| located(lua, m))
}

/// The string-keyed entries of `t` but `skip`, sorted by key (so the
/// order a script wrote them in does not matter, and runs repeat).
fn properties(lua: &Lua, t: &Table, skip: &[&str]) -> mlua::Result<Vec<(String, Variant)>> {
    let mut out = Vec::new();
    for pair in t.pairs::<Value, Value>() {
        let (k, v) = pair?;
        let Value::String(k) = k else {
            return Err(located(lua, "property names are strings".into()));
        };
        let k = k.to_string_lossy();
        if skip.contains(&k.as_str()) {
            continue;
        }
        let v = value_of(lua, &v).map_err(|e| located(lua, format!("`{k}`: {e}")))?;
        out.push((k, v));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The table `editor.add` / `editor.instance` take.
struct Fields {
    parent: String,
    name: Option<String>,
    script: Option<String>,
    groups: Vec<String>,
    values: Vec<(String, Variant)>,
}

impl Fields {
    fn read(lua: &Lua, t: Option<Table>, script: bool) -> mlua::Result<Self> {
        let Some(t) = t else {
            return Ok(Self {
                parent: ".".into(),
                name: None,
                script: None,
                groups: Vec::new(),
                values: Vec::new(),
            });
        };
        let text = |k: &str| -> mlua::Result<Option<String>> {
            match t.raw_get::<Value>(k)? {
                Value::Nil => Ok(None),
                Value::String(s) => Ok(Some(s.to_string_lossy())),
                other => Err(located(
                    lua,
                    format!("`{k}` is a string, not a {}", other.type_name()),
                )),
            }
        };
        let script_path = text("script")?;
        if script_path.is_some() && !script {
            return Err(located(
                lua,
                "an instance keeps its scene's script; set it with editor.script".into(),
            ));
        }
        let groups = match t.raw_get::<Value>("groups")? {
            Value::Nil => Vec::new(),
            Value::Table(g) => g
                .sequence_values::<String>()
                .collect::<mlua::Result<Vec<_>>>()?,
            other => {
                return Err(located(
                    lua,
                    format!("`groups` is a list of names, not a {}", other.type_name()),
                ));
            }
        };
        Ok(Self {
            parent: text("parent")?.unwrap_or_else(|| ".".into()),
            name: text("name")?,
            script: script_path,
            groups,
            values: properties(lua, &t, RESERVED)?,
        })
    }

    /// Script, groups, then values on the node at `path`; returns `path`.
    fn apply(&self, e: &mut dyn SceneEditor, path: &str) -> Result<String, String> {
        if let Some(s) = &self.script {
            e.set_script(path, Some(s))?;
        }
        for g in &self.groups {
            e.set_group(path, g, true)?;
        }
        for (k, v) in &self.values {
            e.set(path, k, v).map_err(|m| format!("`{k}`: {m}"))?;
        }
        Ok(path.to_string())
    }
}
