//! Breakpoints and steps (ADR-163): Luau stops at a line, the host says
//! how to wait, and the script goes on when it answers.
//!
//! Stepping is breakpoints too: every line of every loaded file for as
//! long as the step lasts, so it works on code already running (Luau's
//! single step only takes hold when a function is entered).

pub mod wire;

/// What a script halted by Stop is told.
pub const HALTED: &str = "stopped by the debugger";

use mlua::ffi;
use mlua::{Function, Lua, Table, Value};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, c_int};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// Where the hook is kept for the VM's C callbacks.
const HOOK: &CStr = c"ember.debug";
/// Luau tells of an error before the stack is gone in a coroutine only, so
/// "stop on errors" looks at it in a message handler: of every script the
/// host runs, and of every `pcall`.
const GUARD: &str = r#"
local xpcall, pcall, error, on, seen = ...
local function pass(ok, ...)
    if ok then return ... end
    error((...), 0)
end
return function(f, ...)
    if on() then return xpcall(f, seen, ...) end
    return pcall(f, ...)
end, function(f, ...)
    return pass(xpcall(f, seen, ...))
end
"#;
/// The most entries of a table shown.
const CHILDREN: usize = 100;

/// A line to stop at, from 1, in a file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoint {
    pub line: u32,
    /// Stop only when this is true in the stopped frame.
    pub condition: Option<String>,
}

/// How to go on.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resume {
    Continue,
    /// To the next line, into a function it calls.
    Into,
    /// To the next line of this function, or of a caller.
    Over,
    /// To the next line of the caller.
    Out,
    /// End the game: the running script stops with an error.
    Stop,
}

/// Why it stopped.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    Breakpoint,
    Step,
    /// A condition that could not be read stops too.
    Condition(String),
    Error(String),
}

/// A named value.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    pub value: String,
    /// Luau's type name.
    pub kind: String,
    /// It has entries [`Stopped::eval`] lists.
    pub has_children: bool,
}

/// A function on the stack.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub path: String,
    pub line: u32,
    /// Empty for a function with no name and a file's top level.
    pub function: String,
    pub locals: Vec<Var>,
    pub upvalues: Vec<Var>,
}

/// What an expression gave.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub value: Var,
    pub children: Vec<Var>,
}

/// The stopped script, for the host's handler.
pub struct Stopped<'a> {
    pub reason: Reason,
    /// The innermost first.
    pub frames: Vec<Frame>,
    inner: &'a Inner,
    lua: &'a Lua,
    /// What each frame sees by name.
    scopes: Vec<Table>,
}

impl Stopped<'_> {
    /// Run `source` (an expression, or statements) as frame `frame` would
    /// see it. Locals are copies: assigning one changes nothing.
    pub fn eval(&self, frame: usize, source: &str) -> Result<Answer, String> {
        let scope = self.scopes.get(frame).ok_or("no such frame")?;
        let value = self.inner.eval(self.lua, scope, source)?;
        let mut children = Vec::new();
        if let Some(table) = self.inner.entries(&value) {
            for (key, value) in table.pairs::<Value, Value>().take(CHILDREN).flatten() {
                let key = match key {
                    Value::String(s) => s.to_string_lossy(),
                    other => format!("[{}]", self.inner.show(&other)),
                };
                children.push(self.inner.var(key, &value));
            }
            children.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Ok(Answer {
            value: self.inner.var(source.to_string(), &value),
            children,
        })
    }
}

/// How long an expression typed at a stop may run.
const EVAL_LIMIT: Duration = Duration::from_secs(2);

type Handler = Box<dyn FnMut(&Stopped) -> Resume>;
/// How a userdata (a node) reads.
pub(crate) type Describe = Box<dyn Fn(&mlua::AnyUserData) -> Option<String>>;

pub(crate) type Fields = Box<dyn Fn(&mlua::AnyUserData) -> Option<Table>>;

/// The host's side of one VM's clock and wording.
pub(crate) struct Host {
    pub deadline: Rc<Cell<Option<Instant>>>,
    pub overtime: Rc<Cell<bool>>,
    pub halted: Rc<Cell<bool>>,
    pub describe: Describe,
    /// What a script keeps on its `self`.
    pub fields: Fields,
}

struct Loaded {
    functions: Vec<Function>,
    lines: u32,
}

#[derive(Clone, Copy)]
struct Step {
    how: Resume,
    depth: c_int,
}

#[derive(Default)]
struct Inner {
    handler: RefCell<Option<Handler>>,
    wanted: RefCell<BTreeMap<String, Vec<Breakpoint>>>,
    /// The breakpoints by the line each ended on: one on a line with no
    /// code moves down.
    placed: RefCell<HashMap<String, BTreeMap<u32, Breakpoint>>>,
    /// Breakpoints to set again before a script next runs.
    dirty: Cell<bool>,
    stop_on_error: Cell<bool>,
    loaded: RefCell<HashMap<String, Loaded>>,
    step: Cell<Option<Step>>,
    /// Inside the handler or an expression: nothing stops.
    busy: Cell<bool>,
    host: RefCell<Option<Host>>,
    /// Runs a function so that its errors are seen ([`GUARD`]).
    guard: RefCell<Option<Function>>,
    /// The error last stopped at: it goes up through other scripts.
    raised: RefCell<Option<String>>,
}

/// Breakpoints for a VM, and what to do at them. Give it to
/// [`LuaHost::with_debugger`](crate::LuaHost::with_debugger).
#[derive(Clone)]
pub struct Debugger(Rc<Inner>);

impl Debugger {
    /// `handler` runs at each stop; the script waits for its answer.
    pub fn new(handler: impl FnMut(&Stopped) -> Resume + 'static) -> Self {
        let inner = Inner::default();
        *inner.handler.borrow_mut() = Some(Box::new(handler));
        Self(Rc::new(inner))
    }

    /// The breakpoints of `path`, in place of those it had.
    pub fn set_breakpoints(&self, path: &str, breakpoints: Vec<Breakpoint>) {
        let mut wanted = self.0.wanted.borrow_mut();
        if breakpoints.is_empty() {
            wanted.remove(path);
        } else {
            wanted.insert(path.to_string(), breakpoints);
        }
        self.0.dirty.set(true);
    }

    pub fn breakpoints(&self) -> BTreeMap<String, Vec<Breakpoint>> {
        self.0.wanted.borrow().clone()
    }

    /// Where `path`'s breakpoints ended up, once it is loaded: the line
    /// asked for and the line that stops.
    pub fn placed(&self, path: &str) -> Vec<(u32, u32)> {
        let placed = self.0.placed.borrow();
        placed.get(path).map_or_else(Vec::new, |lines| {
            lines.iter().map(|(at, b)| (b.line, *at)).collect()
        })
    }

    /// Stop where an error is raised, caught by a script or not.
    pub fn set_stop_on_error(&self, on: bool) {
        self.0.stop_on_error.set(on);
    }

    /// Put the hook in `lua`, before it loads any script.
    pub(crate) fn attach(&self, lua: &Lua, host: Host) -> mlua::Result<()> {
        *self.0.host.borrow_mut() = Some(host);
        // Every local named and every line there to stop on: constants
        // are not folded away.
        let compiler = mlua::chunk::Compiler::new()
            .set_debug_level(2)
            .set_optimization_level(0);
        lua.set_compiler(compiler);
        let inner: Weak<Inner> = Rc::downgrade(&self.0);
        let (on, seen) = (inner.clone(), inner.clone());
        let on = lua.create_function(move |_, ()| {
            Ok(on.upgrade().is_some_and(|inner| inner.stop_on_error.get()))
        })?;
        let seen = lua.create_function(move |lua, error: Value| {
            if let Some(inner) = seen.upgrade() {
                // What went wrong in the script matters more.
                let _ = inner.stopped(lua, Some(error.clone()));
            }
            Ok(error)
        })?;
        let globals = lua.globals();
        let global = |name: &str| globals.get::<Function>(name);
        let (pcall, guard): (Function, Function) = lua.load(GUARD).set_name("=debug").call((
            global("xpcall")?,
            global("pcall")?,
            global("error")?,
            on,
            seen,
        ))?;
        globals.set("pcall", pcall)?;
        *self.0.guard.borrow_mut() = Some(guard);
        let hook = lua.create_function(move |lua, (error, value): (bool, Value)| {
            if let Some(inner) = inner.upgrade() {
                inner.stopped(lua, error.then_some(value))?;
            }
            Ok(())
        })?;
        lua.set_named_registry_value(HOOK.to_str().unwrap_or_default(), hook)?;
        // SAFETY: the callbacks table lives as long as the VM, and these
        // two entries are ours: mlua sets neither.
        unsafe {
            lua.exec_raw::<()>((), |state| {
                let callbacks = ffi::lua_callbacks(state);
                (*callbacks).debugbreak = Some(at_line);
                (*callbacks).debugprotectederror = Some(at_error);
            })
        }
    }

    /// Call `function`, stopping at its errors when they are wanted.
    pub(crate) fn call<R: mlua::FromLuaMulti>(
        &self,
        function: &Function,
        mut args: mlua::MultiValue,
    ) -> mlua::Result<R> {
        match self.guard() {
            Some(guard) => {
                args.push_front(Value::Function(function.clone()));
                guard.call(args)
            }
            None => function.call(args),
        }
    }

    /// What calls a function so that its errors stop, when they are wanted.
    pub(crate) fn guard(&self) -> Option<Function> {
        let guard = self.0.guard.borrow().clone();
        guard.filter(|_| self.0.stop_on_error.get())
    }

    /// `path`'s top function is about to run.
    pub(crate) fn loaded(&self, lua: &Lua, path: &str, source: &str, function: &Function) {
        let lines = source.lines().count() as u32;
        let loaded = Loaded {
            functions: vec![function.clone()],
            lines,
        };
        self.0.loaded.borrow_mut().insert(path.to_string(), loaded);
        self.0.place(lua, path);
    }

    /// Set what changed since the last run.
    pub(crate) fn sync(&self, lua: &Lua) {
        self.0.raised.borrow_mut().take();
        if self.0.dirty.replace(false) {
            self.0.place_all(lua);
        }
    }
}

unsafe extern "C-unwind" fn at_line(state: *mut ffi::lua_State, _: *mut ffi::lua_Debug) {
    // SAFETY: Luau calls this with the running thread.
    unsafe { call_hook(state, false) }
}

unsafe extern "C-unwind" fn at_error(state: *mut ffi::lua_State) {
    // SAFETY: as above.
    unsafe { call_hook(state, true) }
}

/// Call the hook as a function, so that it runs as mlua expects.
///
/// # Safety
/// `state` is a running thread of a VM [`Debugger::attach`] was given.
unsafe fn call_hook(state: *mut ffi::lua_State, error: bool) {
    // SAFETY: room is made first, and the stack is left as it was.
    unsafe {
        if ffi::lua_checkstack(state, 5) == 0 {
            return;
        }
        let top = ffi::lua_gettop(state);
        ffi::lua_getfield(state, ffi::LUA_REGISTRYINDEX, HOOK.as_ptr());
        if ffi::lua_isfunction(state, -1) != 0 {
            ffi::lua_pushboolean(state, c_int::from(error));
            // The error is the last value of the thread it was raised in.
            if error && top > 0 {
                ffi::lua_pushvalue(state, top);
            } else {
                ffi::lua_pushnil(state);
            }
            ffi::lua_pcall(state, 2, 0, 0);
        }
        ffi::lua_settop(state, top);
    }
}

impl Inner {
    /// Breakpoints on every line of `path` as wanted now.
    fn place(&self, lua: &Lua, path: &str) {
        let loaded = self.loaded.borrow();
        let Some(loaded) = loaded.get(path) else {
            return;
        };
        let wanted = self.wanted.borrow().get(path).cloned().unwrap_or_default();
        let stepping = self.step.get().is_some();
        let lines = loaded.lines;
        let placed = Rc::new(RefCell::new(BTreeMap::new()));
        for function in &loaded.functions {
            let (wanted, placed) = (wanted.clone(), placed.clone());
            // SAFETY: the one value pushed is a Luau function.
            let done = unsafe {
                lua.exec_raw::<()>(function.clone(), move |state| {
                    for line in 1..=lines {
                        ffi::lua_breakpoint(state, -1, line as c_int, 0);
                    }
                    for breakpoint in wanted {
                        let at = ffi::lua_breakpoint(state, -1, breakpoint.line as c_int, 1);
                        if at > 0 {
                            placed.borrow_mut().insert(at as u32, breakpoint);
                        }
                    }
                    if stepping {
                        for line in 1..=lines {
                            ffi::lua_breakpoint(state, -1, line as c_int, 1);
                        }
                    }
                    ffi::lua_settop(state, 0);
                })
            };
            if let Err(e) = done {
                eprintln!("ember: breakpoints of {path}: {e}");
            }
        }
        let placed = placed.take();
        self.placed.borrow_mut().insert(path.to_string(), placed);
    }

    fn place_all(&self, lua: &Lua) {
        let paths: Vec<String> = self.loaded.borrow().keys().cloned().collect();
        for path in paths {
            self.place(lua, &path);
        }
    }

    fn show(&self, value: &Value) -> String {
        let host = self.host.borrow();
        match (value, host.as_ref()) {
            (Value::String(s), _) => format!("\"{}\"", s.to_string_lossy()),
            (value, Some(host)) => {
                let values = mlua::MultiValue::from_iter([value.clone()]);
                crate::console::show_all(&values, &|ud| (host.describe)(ud)).unwrap_or_default()
            }
            (value, None) => value.type_name().to_string(),
        }
    }

    /// What `value` holds: a table's entries, a `self`'s fields.
    fn entries(&self, value: &Value) -> Option<Table> {
        match value {
            Value::Table(table) => Some(table.clone()),
            Value::UserData(ud) => (self.host.borrow().as_ref()?.fields)(ud),
            _ => None,
        }
    }

    fn var(&self, name: String, value: &Value) -> Var {
        Var {
            name,
            value: self.show(value),
            kind: value.type_name().to_string(),
            has_children: self
                .entries(value)
                .is_some_and(|t| t.pairs::<Value, Value>().next().is_some()),
        }
    }

    fn eval(&self, lua: &Lua, scope: &Table, source: &str) -> Result<Value, String> {
        let was = self.busy.replace(true);
        let clock = self.host.borrow().as_ref().map(|host| {
            let was = (host.deadline.get(), host.overtime.get());
            host.deadline
                .set(was.0.map(|_| Instant::now() + EVAL_LIMIT));
            host.overtime.set(false);
            was
        });
        // The script's limit is for the script: a fresh one for this.
        let load = |text: String| {
            lua.load(text)
                .set_name("=debug")
                .set_environment(scope.clone())
        };
        let chunk = load(format!("return {source}"))
            .into_function()
            .or_else(|_| load(source.to_string()).into_function());
        let value = chunk.and_then(|f| f.call::<Value>(()));
        if let (Some((deadline, overtime)), Some(host)) = (clock, self.host.borrow().as_ref()) {
            host.deadline.set(deadline);
            host.overtime.set(overtime);
        }
        self.busy.set(was);
        value.map_err(|e| crate::ScriptError::from(e).message)
    }

    fn stopped(&self, lua: &Lua, error: Option<Value>) -> mlua::Result<()> {
        if self.busy.get() || (error.is_some() && !self.stop_on_error.get()) {
            return Ok(());
        }
        let error = match error {
            Some(Value::Error(e)) => Some(crate::ScriptError::from(*e).message),
            Some(value) => Some(value.to_string()?),
            None => None,
        };
        if error.is_some() && *self.raised.borrow() == error {
            return Ok(());
        }
        let stack = walk(lua)?;
        let depth: c_int = stack.get("depth")?;
        let raw: Vec<Table> = stack.get("frames")?;
        let Some(top) = raw.first() else {
            return Ok(());
        };
        let path: String = top.get("path")?;
        let line: u32 = top.get("line")?;

        let mut scopes = Vec::new();
        let mut frames = Vec::new();
        for f in &raw {
            let env: Table = f.get("env")?;
            let scope = lua.create_table()?;
            let meta = lua.create_table()?;
            // A local that holds nil is not in `scope`, and is not the
            // global of its name either.
            let locals = lua.create_table()?;
            let names = locals.clone();
            let globals = env.clone();
            meta.raw_set(
                "__index",
                lua.create_function(move |_, (_, key): (Value, Value)| {
                    if names.raw_get::<Option<bool>>(key.clone())?.is_some() {
                        return Ok(Value::Nil);
                    }
                    globals.get::<Value>(key)
                })?,
            )?;
            let names = locals.clone();
            meta.raw_set(
                "__newindex",
                lua.create_function(move |_, (scope, key, value): (Table, Value, Value)| {
                    if names.raw_get::<Option<bool>>(key.clone())?.is_some() {
                        return scope.raw_set(key, value);
                    }
                    env.set(key, value)
                })?,
            )?;
            scope.set_metatable(Some(meta))?;
            let vars = |key: &str| -> mlua::Result<Vec<Var>> {
                let mut out = Vec::new();
                for pair in f.get::<Vec<Table>>(key)? {
                    let name: String = pair.get(1)?;
                    let value: Value = pair.get(2)?;
                    out.push(self.var(name.clone(), &value));
                    locals.raw_set(name.as_str(), true)?;
                    scope.raw_set(name, value)?;
                }
                Ok(out)
            };
            // Upvalues first: a local of the same name is nearer.
            let upvalues = vars("upvalues")?;
            let locals = vars("locals")?;
            frames.push(Frame {
                path: f.get("path")?,
                line: f.get("line")?,
                function: f.get("function")?,
                locals,
                upvalues,
            });
            scopes.push(scope);
        }

        let reason = if let Some(error) = error {
            *self.raised.borrow_mut() = Some(error.clone());
            Reason::Error(error)
        } else {
            let breakpoint = self
                .placed
                .borrow()
                .get(&path)
                .and_then(|lines| lines.get(&line).cloned());
            let stepped = self.step.get().is_some_and(|s| match s.how {
                Resume::Into => true,
                Resume::Over => depth <= s.depth,
                Resume::Out => depth < s.depth,
                Resume::Continue | Resume::Stop => false,
            });
            match breakpoint {
                Some(Breakpoint {
                    condition: Some(condition),
                    ..
                }) => match self.eval(lua, &scopes[0], &condition) {
                    Ok(Value::Nil | Value::Boolean(false)) if !stepped => return Ok(()),
                    Ok(Value::Nil | Value::Boolean(false)) => Reason::Step,
                    Ok(_) => Reason::Breakpoint,
                    Err(e) => Reason::Condition(e),
                },
                Some(_) => Reason::Breakpoint,
                None if stepped => Reason::Step,
                None => return Ok(()),
            }
        };

        let Some(mut handler) = self.handler.borrow_mut().take() else {
            return Ok(());
        };
        let began = Instant::now();
        self.busy.set(true);
        let resume = handler(&Stopped {
            reason,
            frames,
            inner: self,
            lua,
            scopes,
        });
        self.busy.set(false);
        *self.handler.borrow_mut() = Some(handler);

        if let Some(host) = self.host.borrow().as_ref() {
            // Waiting is not running.
            host.deadline
                .set(host.deadline.get().map(|at| at + began.elapsed()));
            if resume == Resume::Stop {
                host.overtime.set(true);
                host.halted.set(true);
            }
        }
        if resume == Resume::Stop {
            self.wanted.borrow_mut().clear();
            self.stop_on_error.set(false);
        }
        let was_stepping = self.step.get().is_some();
        self.step.set(match resume {
            Resume::Into | Resume::Over | Resume::Out => Some(Step { how: resume, depth }),
            Resume::Continue | Resume::Stop => None,
        });
        if self.dirty.replace(false) || was_stepping != self.step.get().is_some() {
            self.place_all(lua);
        }
        Ok(())
    }
}

/// The running thread's Luau frames: `{ depth, frames = { { path,
/// line, function, env, locals, upvalues } } }`.
fn walk(lua: &Lua) -> mlua::Result<Table> {
    // SAFETY: only the stack of `state` is used, and one table is left on
    // it for mlua to take.
    unsafe {
        lua.exec_raw((), |state| {
            ffi::lua_newtable(state);
            let result = ffi::lua_gettop(state);
            ffi::lua_newtable(state);
            let frames = ffi::lua_gettop(state);
            let mut count = 0;
            let mut depth = 0;
            let mut ar: ffi::lua_Debug = std::mem::zeroed();
            let mut level = 0;
            while ffi::lua_getinfo(state, level, c"sln".as_ptr(), &mut ar) != 0 {
                let source = (!ar.source.is_null()).then(|| CStr::from_ptr(ar.source));
                let path = source.and_then(|s| s.to_bytes().strip_prefix(b"@"));
                if let Some(path) = path
                    && ffi::lua_checkstack(state, 8) != 0
                {
                    count += 1;
                    ffi::lua_newtable(state);
                    let frame = ffi::lua_gettop(state);
                    ffi::lua_pushlstring(state, path.as_ptr().cast(), path.len());
                    ffi::lua_setfield(state, frame, c"path".as_ptr());
                    ffi::lua_pushinteger(state, ar.currentline as _);
                    ffi::lua_setfield(state, frame, c"line".as_ptr());
                    if ar.name.is_null() {
                        ffi::lua_pushstring(state, c"".as_ptr());
                    } else {
                        ffi::lua_pushstring(state, ar.name);
                    }
                    ffi::lua_setfield(state, frame, c"function".as_ptr());

                    named_values(state, frame, c"locals", |n| {
                        ffi::lua_getlocal(state, level, n)
                    });
                    ffi::lua_getinfo(state, level, c"f".as_ptr(), &mut ar);
                    let function = ffi::lua_gettop(state);
                    ffi::lua_getfenv(state, function);
                    ffi::lua_setfield(state, frame, c"env".as_ptr());
                    named_values(state, frame, c"upvalues", |n| {
                        ffi::lua_getupvalue(state, function, n)
                    });
                    ffi::lua_remove(state, function);
                    ffi::lua_rawseti(state, frames, count);
                }
                depth += 1;
                level += 1;
            }
            ffi::lua_setfield(state, result, c"frames".as_ptr());
            ffi::lua_pushinteger(state, depth as _);
            ffi::lua_setfield(state, result, c"depth".as_ptr());
        })
    }
}

/// `frame[key] = { { name, value } }` from `get`, which pushes the value
/// of the `n`th name.
///
/// # Safety
/// `state` is running and `frame` is a table on its stack.
unsafe fn named_values(
    state: *mut ffi::lua_State,
    frame: c_int,
    key: &CStr,
    mut get: impl FnMut(c_int) -> *const std::ffi::c_char,
) {
    // SAFETY: each turn leaves the stack as it found it.
    unsafe {
        ffi::lua_newtable(state);
        let list = ffi::lua_gettop(state);
        let mut count = 0;
        for n in 1.. {
            let name = get(n);
            if name.is_null() {
                break;
            }
            let value = ffi::lua_gettop(state);
            if CStr::from_ptr(name).to_bytes().is_empty() {
                ffi::lua_settop(state, value - 1);
                continue;
            }
            count += 1;
            ffi::lua_createtable(state, 2, 0);
            ffi::lua_pushstring(state, name);
            ffi::lua_rawseti(state, -2, 1);
            ffi::lua_pushvalue(state, value);
            ffi::lua_rawseti(state, -2, 2);
            ffi::lua_rawseti(state, list, count);
            ffi::lua_settop(state, value - 1);
        }
        ffi::lua_setfield(state, frame, key.as_ptr());
    }
}
