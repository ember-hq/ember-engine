//! Editor plugins (ADR-147): the scripts in a plugin's `editor/`
//! folder, which add commands, panels and inspector sections to the
//! editor.
//!
//! [`PluginEditor::load`] runs `plugins/<id>/editor/main.luau` in a VM
//! of its own, with the sandbox of an editor script ([`crate::editor`]).
//! What it may do depends on why it runs:
//!
//! | Runs | `editor.command`, `panel`, `inspector` | reads the scene | changes it |
//! |---|---|---|---|
//! | the file itself, when a game opens | yes | no | no |
//! | a `draw` function | no | yes | no |
//! | a command, or a row somebody used | no | yes | yes, as one undo step |
//!
//! So opening a game changes nothing in it, whatever its plugins hold.
//!
//! A `draw` function describes rows ([`UiRow`]); the editor shows them
//! with its own widgets and calls back by number ([`PluginEditor::act`]).

use crate::bridge::{from_lua, to_lua};
use crate::editor::{ENTRIES, NodeInfo, SceneEditor};
use crate::node::located;
use crate::{ScriptError, ScriptVm};
use ember_assets::plugins::{SettingValue, plugin_of, plugin_path};
use ember_core::{Color, Variant};
use ember_scene::ConsoleReply;
use mlua::{Function, Lua, Table, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The file the editor runs, from the plugin's folder.
pub const MAIN: &str = "editor/main.luau";
/// How long the file may take to load.
pub const LOAD_LIMIT: Duration = Duration::from_secs(2);
/// How long a `draw` may take: it runs while somebody works.
pub const DRAW_LIMIT: Duration = Duration::from_millis(250);
/// How long a command or a row's function may take.
pub const ACT_LIMIT: Duration = Duration::from_secs(10);
/// The rows one `draw` may ask for.
pub const MAX_ROWS: usize = 200;

/// Only while the file loads: what a plugin adds, documented.
pub const REGISTER: &[(&str, &str, &str)] = &[
    (
        "command",
        "editor.command({ title, run })",
        "Adds an item to the **Plugins** menu. `run()` is one undo step, whatever it does.",
    ),
    (
        "panel",
        "editor.panel({ title, draw })",
        "Adds a panel to the **Plugins** tab of the right dock. `draw(ui)` says what it shows.",
    ),
    (
        "inspector",
        "editor.inspector({ class, title?, draw })",
        "Adds a section to the inspector for nodes of `class` (`\"*\"`: every node). `draw(ui, node)` gets the node's path.",
    ),
    (
        "settings",
        "editor.settings() -> table",
        "The plugin's settings, at the game's value or their default. Works anywhere in the plugin's editor scripts.",
    ),
];

/// What `ui` has inside a `draw` function, documented.
pub const UI: &[(&str, &str, &str)] = &[
    ("label", "ui.label(text)", "A line of text."),
    (
        "heading",
        "ui.heading(text)",
        "A title over the rows that follow.",
    ),
    (
        "button",
        "ui.button(text, on_click)",
        "A button. `on_click()` is one undo step.",
    ),
    (
        "toggle",
        "ui.toggle(label, value, on_change)",
        "A switch: `on_change(on)`.",
    ),
    (
        "number",
        "ui.number(label, value, on_change, { min?, max?, whole? }?)",
        "A number, typed or dragged by its label: `on_change(n)`.",
    ),
    (
        "text",
        "ui.text(label, value, on_change)",
        "A text field: `on_change(text)` on Return.",
    ),
    (
        "choice",
        "ui.choice(label, value, choices, on_change)",
        "One of a list of texts: `on_change(text)`.",
    ),
    (
        "color",
        "ui.color(label, value, on_change)",
        "A colour `{ r =, g =, b =, a = }`: `on_change(color)`.",
    ),
];

/// A row a `draw` function asked for. `act` is the number
/// [`PluginEditor::act`] takes.
#[derive(Debug, Clone, PartialEq)]
pub enum UiRow {
    Label(String),
    Heading(String),
    Button {
        text: String,
        act: usize,
    },
    /// A value to edit: a `Bool`, `Int`, `Float`, `String` or `Color`.
    Field {
        label: String,
        value: Variant,
        /// The only texts it takes.
        choices: Option<Vec<String>>,
        range: Option<[f32; 2]>,
        act: usize,
    },
}

/// What a `draw` function is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// The panel of this number, in [`PluginEditor::panels`]' order.
    Panel(usize),
    /// The inspector section, in [`PluginEditor::inspectors`]' order.
    Inspector(usize),
}

/// An inspector section a plugin adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectorInfo {
    /// The class it is for; `*` is every node.
    pub class: String,
    pub title: String,
}

#[derive(Default)]
struct Hooks {
    commands: Vec<(String, Function)>,
    panels: Vec<(String, Function)>,
    inspectors: Vec<(InspectorInfo, Function)>,
}

/// One plugin's editor scripts, loaded.
pub struct PluginEditor {
    id: String,
    vm: ScriptVm,
    env: Table,
    /// The metatable of the script's `editor`: its `__index` is what
    /// `editor` can do right now.
    now: Table,
    hooks: Hooks,
    /// The functions of the rows each place last drew.
    drawn: BTreeMap<Place, Vec<Function>>,
}

/// Reads a file of the game by its path, for `require`.
pub type Source = Rc<dyn Fn(&str) -> Option<String>>;

impl PluginEditor {
    /// Run the editor script of plugin `id`. `Ok(None)` when it has
    /// none. What the script prints while it loads goes to `out`.
    pub fn load(
        id: &str,
        settings: &BTreeMap<String, SettingValue>,
        source: Source,
        out: &mut dyn FnMut(&str),
    ) -> crate::Result<Option<Self>> {
        let path = plugin_path(id, MAIN);
        let Some(text) = source(&path) else {
            return Ok(None);
        };
        let mut vm = ScriptVm::new()?;
        let lua = vm.lua();
        let g = lua.globals();
        crate::editor::numbers(lua, &g)?;
        // `print` goes where each call says; the table is made once, so
        // `local editor = editor` keeps working.
        let now = lua.create_table()?;
        now.raw_set("__metatable", false)?;
        let table = lua.create_table()?;
        table.set_metatable(Some(now.clone()))?;
        g.raw_set("editor", table)?;
        let settings = settings_function(lua, settings)?;
        g.raw_set("require", require(lua, id, source)?)?;
        vm.seal()?;

        let env = crate::console::environment(vm.lua())?;
        let mut plugin = Self {
            id: id.to_string(),
            vm,
            env,
            now,
            hooks: Hooks::default(),
            drawn: BTreeMap::new(),
        };
        // What `editor` answers for good, whatever else it can do.
        plugin.now.raw_set("settings", settings)?;
        plugin.hooks = plugin.run_main(&path, &text, out)?;
        Ok(Some(plugin))
    }

    /// The plugin's id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The titles of its commands, in the order it added them.
    pub fn commands(&self) -> impl Iterator<Item = &str> {
        self.hooks.commands.iter().map(|(t, _)| t.as_str())
    }

    /// The titles of its panels.
    pub fn panels(&self) -> impl Iterator<Item = &str> {
        self.hooks.panels.iter().map(|(t, _)| t.as_str())
    }

    pub fn inspectors(&self) -> impl Iterator<Item = &InspectorInfo> {
        self.hooks.inspectors.iter().map(|(i, _)| i)
    }

    fn run_main(&self, path: &str, text: &str, out: &mut dyn FnMut(&str)) -> crate::Result<Hooks> {
        let lua = self.vm.lua();
        let hooks = RefCell::new(Hooks::default());
        let out = RefCell::new(out);
        limit(lua, LOAD_LIMIT);
        let result = lua.scope(|scope| {
            let t = lua.create_table()?;
            let h = &hooks;
            t.raw_set(
                "command",
                scope.create_function(move |lua, spec: Table| {
                    let title = title_of(lua, &spec, "editor.command")?;
                    let run = function_of(lua, &spec, "run", "editor.command")?;
                    h.borrow_mut().commands.push((title, run));
                    Ok(())
                })?,
            )?;
            t.raw_set(
                "panel",
                scope.create_function(move |lua, spec: Table| {
                    let title = title_of(lua, &spec, "editor.panel")?;
                    let draw = function_of(lua, &spec, "draw", "editor.panel")?;
                    h.borrow_mut().panels.push((title, draw));
                    Ok(())
                })?,
            )?;
            t.raw_set(
                "inspector",
                scope.create_function(move |lua, spec: Table| {
                    let what = "editor.inspector";
                    let class = text_of(lua, &spec, "class", what)?.ok_or_else(|| {
                        located(lua, format!("{what}: `class` says which nodes it is for"))
                    })?;
                    let title = match text_of(lua, &spec, "title", what)? {
                        Some(t) => t,
                        None => self.id.clone(),
                    };
                    let draw = function_of(lua, &spec, "draw", what)?;
                    h.borrow_mut()
                        .inspectors
                        .push((InspectorInfo { class, title }, draw));
                    Ok(())
                })?,
            )?;
            for (name, _, _) in ENTRIES {
                t.raw_set(
                    *name,
                    lua.create_function(move |lua, _: mlua::MultiValue| -> mlua::Result<()> {
                        Err(located(
                            lua,
                            format!(
                                "editor.{name} works in a command or a draw function, not \
                                 while the plugin loads"
                            ),
                        ))
                    })?,
                )?;
            }
            self.answer(t)?;
            self.env
                .raw_set("print", crate::editor::printer(scope, &out)?)?;
            lua.load(text)
                .set_name(format!("@{path}"))
                .set_environment(self.env.clone())
                .exec()
        });
        lua.remove_interrupt();
        result?;
        Ok(hooks.into_inner())
    }

    /// Make `t` what the script's `editor` answers with, `settings`
    /// kept.
    fn answer(&self, t: Table) -> mlua::Result<()> {
        let settings: Function = self.now.raw_get("settings")?;
        t.raw_set("settings", settings)?;
        for (name, _, _) in REGISTER {
            if !t.contains_key(*name)? {
                t.raw_set(
                    *name,
                    self.vm.lua().create_function(
                        move |lua, _: mlua::MultiValue| -> mlua::Result<()> {
                            Err(located(
                                lua,
                                format!("editor.{name} is for while the plugin loads"),
                            ))
                        },
                    )?,
                )?;
            }
        }
        self.now.raw_set("__index", t)
    }

    /// Run `f` with the script's `editor` on `editor`, stopped after
    /// `time`: what it printed, and its result.
    fn with_editor<R>(
        &self,
        editor: &mut dyn SceneEditor,
        time: Duration,
        f: impl FnOnce(&Lua) -> mlua::Result<R>,
    ) -> (Vec<String>, Result<R, String>) {
        let lua = self.vm.lua();
        let printed = RefCell::new(Vec::<String>::new());
        let mut sink = |line: &str| printed.borrow_mut().push(line.to_string());
        let editor = RefCell::new(editor);
        let out = RefCell::new(&mut sink as &mut dyn FnMut(&str));
        limit(lua, time);
        let result = lua.scope(|scope| {
            let (t, print) = crate::editor::api(lua, scope, &editor, &out)?;
            self.answer(t)?;
            self.env.raw_set("print", print)?;
            f(lua)
        });
        lua.remove_interrupt();
        (
            printed.take(),
            result.map_err(|e| ScriptError::from(e).message),
        )
    }

    /// Run `f` as one undo step on `editor`: undone whole if it fails.
    fn as_step(
        &self,
        editor: &mut dyn SceneEditor,
        f: impl FnOnce(&Lua) -> mlua::Result<()>,
    ) -> ConsoleReply {
        editor.begin_step();
        let (printed, result) = self.with_editor(editor, ACT_LIMIT, f);
        editor.end_step(result.is_ok());
        ConsoleReply {
            printed,
            value: None,
            error: result.err(),
        }
    }

    /// Run command `index` of [`Self::commands`]: one undo step.
    pub fn run_command(&self, index: usize, editor: &mut dyn SceneEditor) -> ConsoleReply {
        match self.hooks.commands.get(index) {
            Some((_, run)) => self.as_step(editor, |_| run.call::<()>(())),
            None => ConsoleReply::failed(format!("`{}` has no command {index}", self.id)),
        }
    }

    /// What `place` shows now, for `node` (a path, for an inspector
    /// section). The scene can be read, not changed.
    pub fn draw(
        &mut self,
        place: Place,
        node: Option<&str>,
        editor: &mut dyn SceneEditor,
    ) -> (Vec<String>, Result<Vec<UiRow>, String>) {
        self.drawn.remove(&place);
        let draw = match place {
            Place::Panel(i) => self.hooks.panels.get(i).map(|(_, f)| f.clone()),
            Place::Inspector(i) => self.hooks.inspectors.get(i).map(|(_, f)| f.clone()),
        };
        let Some(draw) = draw else {
            return (
                Vec::new(),
                Err(format!("`{}` has no such panel now", self.id)),
            );
        };
        let page = Rc::new(RefCell::new(Page::default()));
        let mut look = LookOnly(editor);
        let (printed, result) = self.with_editor(&mut look, DRAW_LIMIT, |lua| {
            let ui = ui_table(lua, &page)?;
            draw.call::<()>((ui, node))
        });
        // A `ui` the script kept draws nowhere from here on.
        let page = page.take();
        let rows = result.map(|()| page.rows);
        if rows.is_ok() {
            self.drawn.insert(place, page.acts);
        }
        (printed, rows)
    }

    /// Somebody used row `act` that `place` last drew: its function is
    /// called with `value` (`None` for a button), as one undo step.
    pub fn act(
        &self,
        place: Place,
        act: usize,
        value: Option<&Variant>,
        editor: &mut dyn SceneEditor,
    ) -> ConsoleReply {
        let Some(f) = self.drawn.get(&place).and_then(|d| d.get(act)).cloned() else {
            return ConsoleReply::failed(format!("`{}`: that row is not there now", self.id));
        };
        self.as_step(editor, |lua| match value {
            Some(v) => f.call::<()>(to_lua(lua, v)?),
            None => f.call::<()>(()),
        })
    }
}

/// Stop whatever runs in `lua` after `time`.
fn limit(lua: &Lua, time: Duration) {
    let deadline = Instant::now() + time;
    lua.set_interrupt(move |lua| {
        if Instant::now() >= deadline {
            let time = match time.as_secs() {
                0 => format!("{} ms", time.as_millis()),
                s => format!("{s} s"),
            };
            return Err(located(
                lua,
                format!("ran for more than {time} without stopping (a loop that never ends?)"),
            ));
        }
        Ok(mlua::VmState::Continue)
    });
}

/// `editor.settings`: a new table each call, so a script cannot change
/// what the next one reads.
fn settings_function(
    lua: &Lua,
    settings: &BTreeMap<String, SettingValue>,
) -> mlua::Result<Function> {
    let settings = settings.clone();
    lua.create_function(move |lua, ()| {
        let t = lua.create_table()?;
        for (name, value) in &settings {
            match value {
                SettingValue::Bool(b) => t.raw_set(name.as_str(), *b)?,
                SettingValue::Int(i) => t.raw_set(name.as_str(), *i as f64)?,
                SettingValue::Float(x) => t.raw_set(name.as_str(), *x)?,
                SettingValue::Text(s) => t.raw_set(name.as_str(), s.as_str())?,
            }
        }
        Ok(t)
    })
}

/// `require(name)`: another file of the same plugin, by its path from
/// the game's folder, run once in its own environment.
fn require(lua: &Lua, id: &str, source: Source) -> mlua::Result<Function> {
    let id = id.to_string();
    // `None` while a file is being loaded: asking again is a cycle.
    let loaded: RefCell<BTreeMap<String, Option<Value>>> = RefCell::default();
    lua.create_function(move |lua, name: String| {
        let inside = !name.contains('\\')
            && !name
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
            && plugin_of(&name).is_some_and(|(of, _)| of == id);
        if !inside {
            return Err(located(
                lua,
                format!(
                    "`require`: `{name}`: an editor script loads files of its own plugin \
                     (`plugins/{id}/…`)"
                ),
            ));
        }
        let path = if name.ends_with(".luau") {
            name
        } else {
            format!("{name}.luau")
        };
        match loaded.borrow().get(&path) {
            Some(Some(v)) => return Ok(v.clone()),
            Some(None) => {
                return Err(located(lua, format!("`require`: `{path}` loads itself")));
            }
            None => {}
        }
        let Some(text) = source(&path) else {
            return Err(located(lua, format!("`require`: `{path}` not found")));
        };
        loaded.borrow_mut().insert(path.clone(), None);
        let result = lua
            .load(text)
            .set_name(format!("@{path}"))
            .set_environment(crate::console::environment(lua)?)
            .eval::<Value>();
        match result {
            Ok(v) => {
                let v = if v.is_nil() { Value::Boolean(true) } else { v };
                loaded.borrow_mut().insert(path, Some(v.clone()));
                Ok(v)
            }
            Err(e) => {
                loaded.borrow_mut().remove(&path);
                Err(e)
            }
        }
    })
}

fn text_of(lua: &Lua, spec: &Table, key: &str, what: &str) -> mlua::Result<Option<String>> {
    match spec.raw_get::<Value>(key)? {
        Value::Nil => Ok(None),
        Value::String(s) if !s.to_string_lossy().trim().is_empty() => Ok(Some(s.to_string_lossy())),
        Value::String(_) => Err(located(lua, format!("{what}: `{key}` is empty"))),
        other => Err(located(
            lua,
            format!("{what}: `{key}` is a text, not a {}", other.type_name()),
        )),
    }
}

fn title_of(lua: &Lua, spec: &Table, what: &str) -> mlua::Result<String> {
    text_of(lua, spec, "title", what)?
        .ok_or_else(|| located(lua, format!("{what}: give it a `title`")))
}

fn function_of(lua: &Lua, spec: &Table, key: &str, what: &str) -> mlua::Result<Function> {
    match spec.raw_get::<Value>(key)? {
        Value::Function(f) => Ok(f),
        Value::Nil => Err(located(lua, format!("{what}: `{key}` is missing"))),
        other => Err(located(
            lua,
            format!("{what}: `{key}` is a function, not a {}", other.type_name()),
        )),
    }
}

/// The rows of a `draw` so far, and their functions.
#[derive(Default)]
struct Page {
    rows: Vec<UiRow>,
    acts: Vec<Function>,
}

impl Page {
    fn row(&mut self, lua: &Lua, row: UiRow) -> mlua::Result<()> {
        if self.rows.len() >= MAX_ROWS {
            return Err(located(
                lua,
                format!("a draw function may add {MAX_ROWS} rows"),
            ));
        }
        self.rows.push(row);
        Ok(())
    }

    fn act(&mut self, f: Function) -> usize {
        self.acts.push(f);
        self.acts.len() - 1
    }

    fn field(
        &mut self,
        lua: &Lua,
        label: String,
        value: Variant,
        choices: Option<Vec<String>>,
        range: Option<[f32; 2]>,
        f: Function,
    ) -> mlua::Result<()> {
        let act = self.act(f);
        self.row(
            lua,
            UiRow::Field {
                label,
                value,
                choices,
                range,
                act,
            },
        )
    }
}

/// The `ui` table of one `draw`.
fn ui_table(lua: &Lua, page: &Rc<RefCell<Page>>) -> mlua::Result<Table> {
    let ui = lua.create_table()?;
    let p = page.clone();
    ui.raw_set(
        "label",
        lua.create_function(move |lua, text: String| p.borrow_mut().row(lua, UiRow::Label(text)))?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "heading",
        lua.create_function(move |lua, text: String| {
            p.borrow_mut().row(lua, UiRow::Heading(text))
        })?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "button",
        lua.create_function(move |lua, (text, f): (String, Function)| {
            let mut p = p.borrow_mut();
            let act = p.act(f);
            p.row(lua, UiRow::Button { text, act })
        })?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "toggle",
        lua.create_function(move |lua, (label, on, f): (String, bool, Function)| {
            p.borrow_mut()
                .field(lua, label, Variant::Bool(on), None, None, f)
        })?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "number",
        lua.create_function(
            move |lua, (label, n, f, o): (String, f64, Function, Option<Table>)| {
                let (mut min, mut max, mut whole) = (None, None, false);
                if let Some(o) = o {
                    min = o.raw_get::<Option<f64>>("min")?;
                    max = o.raw_get::<Option<f64>>("max")?;
                    whole = o.raw_get::<Option<bool>>("whole")?.unwrap_or(false);
                }
                let low = min.unwrap_or(f64::from(f32::MIN)) as f32;
                let high = max.unwrap_or(f64::from(f32::MAX)) as f32;
                if !n.is_finite() || low.is_nan() || high.is_nan() || low > high {
                    return Err(located(
                        lua,
                        format!("ui.number: `{label}`: {n} between {low} and {high}"),
                    ));
                }
                let range = (min.is_some() || max.is_some()).then_some([low, high]);
                let value = if whole {
                    Variant::Int(n.round() as i64)
                } else {
                    Variant::Float(n)
                };
                p.borrow_mut().field(lua, label, value, None, range, f)
            },
        )?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "text",
        lua.create_function(move |lua, (label, text, f): (String, String, Function)| {
            p.borrow_mut()
                .field(lua, label, Variant::String(text), None, None, f)
        })?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "choice",
        lua.create_function(
            move |lua, (label, value, choices, f): (String, String, Vec<String>, Function)| {
                if choices.is_empty() {
                    return Err(located(lua, format!("ui.choice: `{label}`: no choices")));
                }
                p.borrow_mut()
                    .field(lua, label, Variant::String(value), Some(choices), None, f)
            },
        )?,
    )?;
    let p = page.clone();
    ui.raw_set(
        "color",
        lua.create_function(move |lua, (label, value, f): (String, Value, Function)| {
            let color: Option<Color> = from_lua(&value).ok().and_then(|v| v.as_color());
            let Some(color) = color else {
                return Err(located(
                    lua,
                    format!("ui.color: `{label}`: a colour is {{ r =, g =, b =, a = }}"),
                ));
            };
            p.borrow_mut()
                .field(lua, label, Variant::Color(color), None, None, f)
        })?,
    )?;
    Ok(ui)
}

/// A scene that can be read and not changed: what a `draw` gets.
struct LookOnly<'a>(&'a mut dyn SceneEditor);

const LOOK_ONLY: &str = "a draw function only shows things: change the scene from a button, a \
                         field or a command";

impl SceneEditor for LookOnly<'_> {
    fn open(&mut self, _: &str) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn create(&mut self, _: &str, _: &str) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn save(&mut self) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn scene(&self) -> Option<String> {
        self.0.scene()
    }
    fn scenes(&self) -> Vec<String> {
        self.0.scenes()
    }
    fn nodes(&self, under: &str) -> Result<Vec<NodeInfo>, String> {
        self.0.nodes(under)
    }
    fn selection(&self) -> Vec<String> {
        self.0.selection()
    }
    fn select(&mut self, _: &[String]) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn add(&mut self, _: &str, _: &str, _: Option<&str>) -> Result<String, String> {
        Err(LOOK_ONLY.into())
    }
    fn instance(&mut self, _: &str, _: &str, _: Option<&str>) -> Result<String, String> {
        Err(LOOK_ONLY.into())
    }
    fn remove(&mut self, _: &str) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn rename(&mut self, _: &str, _: &str) -> Result<String, String> {
        Err(LOOK_ONLY.into())
    }
    fn reparent(&mut self, _: &str, _: &str, _: Option<usize>) -> Result<String, String> {
        Err(LOOK_ONLY.into())
    }
    fn get(&self, node: &str, key: &str) -> Result<Variant, String> {
        self.0.get(node, key)
    }
    fn set(&mut self, _: &str, _: &str, _: &Variant) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn set_script(&mut self, _: &str, _: Option<&str>) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn set_group(&mut self, _: &str, _: &str, _: bool) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn connect(&mut self, _: &str, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err(LOOK_ONLY.into())
    }
    fn undo(&mut self) -> Result<bool, String> {
        Err(LOOK_ONLY.into())
    }
    fn redo(&mut self) -> Result<bool, String> {
        Err(LOOK_ONLY.into())
    }
    // Every call here fails or reads: there is no step to keep or undo.
    fn begin_step(&mut self) {}
    fn end_step(&mut self, _: bool) {}
}
