//! The test API (v0.5 E1): what `ember-editor test` gives a game's test
//! files and test scenes, on top of the engine API.
//!
//! A host made with [`LuaHost::for_tests`] has two more globals:
//!
//! | Call | |
//! |---|---|
//! | `test(name, fn)` | a test of this file: `fn` runs on its own, and passes unless it raises an error |
//! | `test.all(t)` | each function of the table `t` is a test, named by its key (sorted) |
//! | `test.pass()` | a test scene passed |
//! | `test.fail(msg)` | a test fails: a test scene ends, a test function stops |
//! | `check(cond, msg?)` | an error at this line unless `cond` |
//! | `check.equal(actual, expected, msg?)` | the same values (tables compared key by key) |
//! | `check.near(actual, expected, within?, msg?)` | numbers or vectors at most `within` apart (`1e-6`) |
//! | `check.fails(fn, part?)` | `fn` raises an error (whose message has `part`); returns the message |
//!
//! In a test scene, a test also has hands: `test.press(name)`,
//! `test.release(name)`, `test.tap(name)`, `test.hold(name, frames)` and
//! `test.click(x, y)`, applied from the next frame (ADR-159).
//!
//! `test.replay(file)` plays a recording in the test scene (ADR-161):
//! the scene starts again with the recording's random seed and saves,
//! then takes its input frame by frame. `test.replayed()` is true once
//! it has all been played.
//!
//! A failed check is an error at the line that called it:
//! `tests/forest.test.luau:12: expected 3, got 4`. The rest of the engine
//! API is the game's (`require`, `storage` in memory, `procgen`, `vec2`,
//! `math.random` from a fixed seed); what needs a node and a tree
//! (`tree`, `input`, `time`, `self`) belongs in a test scene, whose
//! scripts run in a scene played frame by frame.
//!
//! [`LuaHost::for_tests`]: crate::LuaHost::for_tests

use crate::ScriptError;
use crate::host::Shared;
use crate::node::located;
use mlua::{Function, Lua, Table, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The globals this module adds (`LuaHost`'s drop takes them out again).
pub(crate) const GLOBALS: &[&str] = &["test", "check"];

/// The checks and `test`'s table, in Luau: they find what to say, and
/// the engine's functions passed in raise it at the caller's line.
const PRELUDE: &str = r#"
local register, raise, scene_pass, scene_fail, send, replay, replayed = ...

local function show(v, depth)
    depth = depth or 0
    if type(v) == "string" then
        return string.format("%q", v)
    end
    if type(v) ~= "table" or depth >= 2 then
        return tostring(v)
    end
    local parts, n = {}, 0
    for i, item in ipairs(v) do
        n += 1
        if n > 8 then
            table.insert(parts, "…")
            break
        end
        table.insert(parts, show(item, depth + 1))
    end
    local len = #v
    local keys = {}
    for k in pairs(v) do
        if type(k) ~= "number" or k < 1 or k > len or k % 1 ~= 0 then
            table.insert(keys, k)
        end
    end
    table.sort(keys, function(a, b)
        return tostring(a) < tostring(b)
    end)
    for _, k in keys do
        n += 1
        if n > 8 then
            table.insert(parts, "…")
            break
        end
        local name = if type(k) == "string" and string.match(k, "^[%a_][%w_]*$") then k else "[" .. show(k, 2) .. "]"
        table.insert(parts, name .. " = " .. show(v[k], depth + 1))
    end
    return "{" .. table.concat(parts, ", ") .. "}"
end

local function same(a, b)
    if a == b then
        return true
    end
    if type(a) ~= "table" or type(b) ~= "table" then
        return false
    end
    for k, v in pairs(a) do
        if not same(v, b[k]) then
            return false
        end
    end
    for k in pairs(b) do
        if a[k] == nil then
            return false
        end
    end
    return true
end

local function said(msg, text)
    if msg ~= nil then
        return tostring(msg) .. ": " .. text
    end
    return text
end

local check = setmetatable({}, {
    __call = function(_, cond, msg)
        if not cond then
            raise(if msg ~= nil then tostring(msg) else "check failed")
        end
        return cond
    end,
})

function check.equal(actual, expected, msg)
    if not same(actual, expected) then
        raise(said(msg, "expected " .. show(expected) .. ", got " .. show(actual)))
    end
end

function check.near(actual, expected, within, msg)
    within = within or 1e-6
    local apart
    if type(actual) == "vector" and type(expected) == "vector" then
        apart = vector.magnitude(actual - expected)
    elseif type(actual) == "number" and type(expected) == "number" then
        apart = math.abs(actual - expected)
    else
        raise(said(msg, "check.near takes two numbers or two vectors, got " .. show(actual) .. " and " .. show(expected)))
    end
    if not (apart <= within) then
        raise(said(msg, "expected " .. show(expected) .. " (within " .. tostring(within) .. "), got " .. show(actual)))
    end
end

function check.fails(fn, part)
    local ok, err = pcall(fn)
    if ok then
        raise(if part ~= nil then "expected an error with " .. show(part) else "expected an error")
    end
    local text = tostring(err)
    if part ~= nil and not string.find(text, part, 1, true) then
        raise("expected an error with " .. show(part) .. ", got " .. show(text))
    end
    return text
end

local test = setmetatable({}, {
    __call = function(_, name, fn)
        if type(name) ~= "string" or type(fn) ~= "function" then
            raise("test(name, fn) takes a name and a function")
        end
        register(name, fn)
    end,
})

function test.all(t)
    if type(t) ~= "table" then
        raise("test.all(t) takes a table of functions")
    end
    local names = {}
    for k, v in pairs(t) do
        if type(v) == "function" then
            table.insert(names, tostring(k))
        end
    end
    table.sort(names)
    for _, name in names do
        local fn = t[name]
        if fn == nil then
            fn = t[tonumber(name)]
        end
        register(name, fn)
    end
end

function test.pass()
    scene_pass()
end

function test.fail(msg)
    scene_fail(if msg ~= nil then tostring(msg) else "test.fail()")
end

local function word(what, name)
    if type(name) ~= "string" or name == "" or string.find(name, "[%s#]") then
        raise(what .. " takes an action or a key (\"jump\", \"Space\")")
    end
    return name
end

local function whole(n)
    return type(n) == "number" and n >= 1 and n % 1 == 0
end

function test.press(name)
    send("press " .. word("test.press(name)", name))
end

function test.release(name)
    send("release " .. word("test.release(name)", name))
end

function test.tap(name)
    send("tap " .. word("test.tap(name)", name))
end

function test.hold(name, frames)
    if not whole(frames) then
        raise("test.hold(name, frames) holds for 1 frame or more")
    end
    send("hold " .. word("test.hold(name, frames)", name) .. " " .. tostring(frames))
end

function test.click(x, y)
    if type(x) ~= "number" or type(y) ~= "number" then
        raise("test.click(x, y) takes a point in the game's pixels")
    end
    send("click " .. tostring(x) .. " " .. tostring(y))
end

function test.replay(file)
    if type(file) ~= "string" or file == "" then
        raise("test.replay(file) takes a replay of the game (\"replays/stuck.ereplay\")")
    end
    replay(file)
end

function test.replayed()
    return replayed()
end

return test, check
"#;

/// What the test globals share with the runner.
#[derive(Default)]
pub(crate) struct TestState {
    /// The tests registered since the last file started, in order.
    registered: RefCell<Vec<(String, Function)>>,
    /// The file loaded last and its tests.
    file: RefCell<String>,
    loaded: RefCell<Vec<(String, Function)>>,
    /// Scripts run in a test scene: `test(name, fn)` is refused there,
    /// `test.pass()` and `test.fail()` end it.
    scene: Cell<bool>,
    /// How the scene ended, first call wins: `Ok` passed, `Err` failed.
    outcome: RefCell<Option<Result<(), String>>>,
    /// Input lines a test scene asked for and the runner has not taken.
    input: RefCell<Vec<String>>,
    /// The recording a test scene asked for (`test.replay`).
    replay: RefCell<Option<String>>,
    /// The runner has played all of it.
    replayed: Cell<bool>,
}

/// Add `test` and `check` to the VM (before it is sealed).
pub(crate) fn register(lua: &Lua, state: &Rc<TestState>) -> mlua::Result<(Table, Table)> {
    let s = state.clone();
    let register = lua.create_function(move |lua, (name, f): (String, Function)| {
        if s.scene.get() {
            return Err(located(
                lua,
                format!(
                    "test(\"{name}\", …): a test scene ends with test.pass() or \
                     test.fail(msg); test(name, fn) belongs in a .test.luau file"
                ),
            ));
        }
        let mut list = s.registered.borrow_mut();
        if list.iter().any(|(n, _)| *n == name) {
            return Err(located(lua, format!("test \"{name}\" is there twice")));
        }
        list.push((name, f));
        Ok(())
    })?;
    let raise = lua.create_function(|lua, msg: String| Err::<(), _>(located(lua, msg)))?;
    let s = state.clone();
    let scene_pass = lua.create_function(move |lua, ()| {
        if !s.scene.get() {
            return Err(located(
                lua,
                "test.pass() ends a test scene; a test function passes when it returns".into(),
            ));
        }
        s.outcome.borrow_mut().get_or_insert(Ok(()));
        Ok(())
    })?;
    let s = state.clone();
    let scene_fail = lua.create_function(move |lua, msg: String| {
        let error = located(lua, msg);
        if s.scene.get() {
            s.outcome
                .borrow_mut()
                .get_or_insert(Err(ScriptError::from(error.clone()).message));
        }
        Err::<(), _>(error)
    })?;
    let s = state.clone();
    let send = lua.create_function(move |lua, line: String| {
        if !s.scene.get() {
            return Err(located(
                lua,
                "a test scene plays the game: test files have no input".into(),
            ));
        }
        s.input.borrow_mut().push(line);
        Ok(())
    })?;
    let s = state.clone();
    let replay = lua.create_function(move |lua, file: String| {
        if !s.scene.get() {
            return Err(located(
                lua,
                "a test scene plays a replay: test files run no game".into(),
            ));
        }
        s.replay.borrow_mut().get_or_insert(file);
        Ok(())
    })?;
    let s = state.clone();
    let replayed = lua.create_function(move |_, ()| Ok(s.replayed.get()))?;
    lua.load(PRELUDE).set_name("=test").call((
        register, raise, scene_pass, scene_fail, send, replay, replayed,
    ))
}

/// One test's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    /// `None` when it passed; else `path:line: message`.
    pub error: Option<String>,
}

/// The runner's side of a host made with [`LuaHost::for_tests`]: run a
/// test file's tests, or read how a test scene ended.
///
/// [`LuaHost::for_tests`]: crate::LuaHost::for_tests
pub struct Tests {
    pub(crate) shared: Rc<Shared>,
    pub(crate) state: Rc<TestState>,
}

impl Tests {
    /// Load the test file `path`: its top level runs and registers its
    /// tests. Their names, in order; `Err` when the file did not load
    /// (then none of its tests run).
    pub fn load_file(&self, path: &str) -> Result<Vec<String>, String> {
        self.state.scene.set(false);
        self.state.registered.borrow_mut().clear();
        self.state.loaded.borrow_mut().clear();
        *self.state.file.borrow_mut() = path.to_string();
        // Not the host's cache: each load runs the file's top level.
        let text = (self.shared.source)(path).ok_or_else(|| format!("{path}: file not found"))?;
        let loaded = self.shared.compile(path, text);
        let tests = std::mem::take(&mut *self.state.registered.borrow_mut());
        loaded.map_err(|e| in_file(path, e))?;
        let names = tests.iter().map(|(n, _)| n.clone()).collect();
        *self.state.loaded.borrow_mut() = tests;
        Ok(names)
    }

    /// Run the test `name` of the file loaded last, on its own, under
    /// the host's time limit: `Err` with `path:line: message` when it
    /// raised an error (or there is no such test).
    pub fn run_test(&self, name: &str) -> Result<(), String> {
        let path = self.state.file.borrow().clone();
        let f = self
            .state
            .loaded
            .borrow()
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, f)| f.clone())
            .ok_or_else(|| format!("{path}: no test \"{name}\""))?;
        self.shared
            .timed(|| f.call::<Value>(()))
            .map(drop)
            .map_err(|e| in_file(&path, ScriptError::from(e).message))
    }

    /// [`load_file`](Self::load_file), then [`run_test`](Self::run_test)
    /// for each test whose name `keep` accepts, in order.
    pub fn run_file(
        &self,
        path: &str,
        keep: impl Fn(&str) -> bool,
    ) -> Result<Vec<TestResult>, String> {
        Ok(self
            .load_file(path)?
            .into_iter()
            .filter(|name| keep(name))
            .map(|name| TestResult {
                error: self.run_test(&name).err(),
                name,
            })
            .collect())
    }

    /// Scripts run from now on are a test scene's: `test.pass()` and
    /// `test.fail(msg)` end it ([`scene_outcome`](Self::scene_outcome)).
    pub fn start_scene(&self) {
        self.state.scene.set(true);
        self.state.outcome.borrow_mut().take();
        self.state.input.borrow_mut().clear();
    }

    /// The input lines a test scene asked for since the last call, in the
    /// form of an `.input` file's lines without their frame.
    pub fn take_replay(&self) -> Option<String> {
        self.state.replay.borrow_mut().take()
    }

    /// Tell the scripts the replay has all been played.
    pub fn set_replayed(&self) {
        self.state.replayed.set(true);
    }

    pub fn take_input(&self) -> Vec<String> {
        std::mem::take(&mut self.state.input.borrow_mut())
    }

    /// How the test scene ended, once a script called `test.pass()`
    /// (`Ok`) or `test.fail(msg)` (`Err` with `path:line: msg`).
    pub fn scene_outcome(&self) -> Option<Result<(), String>> {
        self.state.outcome.borrow().clone()
    }
}

/// `message`, starting with the place it happened: `path:` when it does
/// not name a file and line already.
fn in_file(path: &str, message: String) -> String {
    let first = message.split(": ").next().unwrap_or("");
    let located = first
        .rsplit_once(':')
        .is_some_and(|(file, line)| !file.is_empty() && line.parse::<u32>().is_ok());
    if located || message.starts_with(path) {
        message
    } else {
        format!("{path}: {message}")
    }
}

#[cfg(test)]
mod tests {
    use crate::LuaHost;
    use std::collections::HashMap;

    fn host(files: &[(&str, &str)]) -> (LuaHost, super::Tests) {
        let map: HashMap<String, String> = files
            .iter()
            .map(|(p, s)| (p.to_string(), s.to_string()))
            .collect();
        LuaHost::for_tests(move |p| map.get(p).cloned()).unwrap()
    }

    fn run(file: &str) -> Result<Vec<(String, Option<String>)>, String> {
        let (_host, tests) = host(&[("t.test.luau", file)]);
        tests
            .run_file("t.test.luau", |_| true)
            .map(|r| r.into_iter().map(|t| (t.name, t.error)).collect())
    }

    #[test]
    fn tests_run_in_order_and_errors_name_their_line() {
        let r = run("test(\"one\", function() check(1 + 1 == 2) end)\n\
             test(\"two\", function()\n  check(false, \"nope\")\nend)\n\
             test(\"three\", function() error(\"boom\") end)\n")
        .unwrap();
        assert_eq!(
            r,
            vec![
                ("one".into(), None),
                ("two".into(), Some("t.test.luau:3: nope".into())),
                ("three".into(), Some("t.test.luau:5: boom".into())),
            ]
        );
    }

    #[test]
    fn checks_say_what_they_expected() {
        let r = run(r#"
test("equal", function() check.equal({1, {a = 2}}, {1, {a = 3}}) end)
test("equal ok", function() check.equal({x = vec2(1, 2)}, {x = vec2(1, 2)}) end)
test("near", function() check.near(1.5, 1, 0.1, "speed") end)
test("near ok", function() check.near(vec2(1, 1), vec2(1, 1.05), 0.1) end)
test("fails", function() check.fails(function() end) end)
test("fails ok", function()
    local msg = check.fails(function() error("bad key") end, "bad")
    check(string.find(msg, "bad key", 1, true) ~= nil)
end)
test("fails wrong", function() check.fails(function() error("other") end, "bad") end)
"#)
        .unwrap();
        let error = |name: &str| r.iter().find(|t| t.0 == name).unwrap().1.clone();
        assert_eq!(
            error("equal").as_deref(),
            Some("t.test.luau:2: expected {1, {a = 3}}, got {1, {a = 2}}")
        );
        assert_eq!(error("equal ok"), None);
        assert_eq!(
            error("near").as_deref(),
            Some("t.test.luau:4: speed: expected 1 (within 0.1), got 1.5")
        );
        assert_eq!(error("near ok"), None);
        assert_eq!(
            error("fails").as_deref(),
            Some("t.test.luau:6: expected an error")
        );
        assert_eq!(error("fails ok"), None);
        let wrong = error("fails wrong").unwrap();
        assert!(
            wrong.starts_with("t.test.luau:11: expected an error with \"bad\", got"),
            "{wrong}"
        );
    }

    #[test]
    fn a_table_of_tests_runs_by_name() {
        let r = run("local T = {}\nT.b = function() end\nT.a = function() test.fail(\"no\") end\ntest.all(T)\n")
            .unwrap();
        assert_eq!(
            r,
            vec![
                ("a".into(), Some("t.test.luau:3: no".into())),
                ("b".into(), None)
            ]
        );
    }

    #[test]
    fn a_file_that_does_not_load_says_why() {
        let e = run("test(\"a\", function() end)\nerror(\"top\")\n").unwrap_err();
        assert_eq!(e, "t.test.luau:2: top");
        let e = run("test(\"a\", function() end\n").unwrap_err();
        assert!(e.starts_with("t.test.luau:"), "{e}");
        let e = run("test(\"a\", function() end)\ntest(\"a\", function() end)\n").unwrap_err();
        assert_eq!(e, "t.test.luau:2: test \"a\" is there twice");
    }

    #[test]
    fn modules_storage_and_a_filter() {
        let (_host, tests) = host(&[
            (
                "scripts/add.luau",
                "return function(a, b) return a + b end\n",
            ),
            (
                "t.test.luau",
                "local add = require(\"scripts/add\")\n\
                 test(\"adds\", function() check.equal(add(2, 3), 5) end)\n\
                 test(\"saves\", function()\n  storage.set(\"k\", 4)\n  check.equal(storage.get(\"k\"), 4)\nend)\n\
                 test(\"tree\", function() tree.find(\"x\") end)\n",
            ),
        ]);
        let names = tests.load_file("t.test.luau").unwrap();
        assert_eq!(names, ["adds", "saves", "tree"]);
        let r = tests.run_file("t.test.luau", |n| n != "saves").unwrap();
        assert_eq!(r.len(), 2);
        assert!(
            tests
                .run_test("nope")
                .unwrap_err()
                .contains("no test \"nope\"")
        );
        assert_eq!(r[0].error, None);
        let tree = r[1].error.as_deref().unwrap();
        assert!(
            tree.contains("only reachable inside a node's callbacks"),
            "{tree}"
        );
    }

    #[test]
    fn a_scene_ends_with_pass_or_fail() {
        let (_host, tests) = host(&[]);
        let lua = &tests.shared.lua;
        assert!(lua.load("test.pass()").exec().is_err(), "not in a scene");
        tests.start_scene();
        assert_eq!(tests.scene_outcome(), None);
        lua.load("test.pass()").exec().unwrap();
        assert_eq!(tests.scene_outcome(), Some(Ok(())));
        tests.start_scene();
        let e = lua
            .load("test.fail(\"late\")")
            .set_name("@scripts/s.luau")
            .exec()
            .unwrap_err();
        assert!(e.to_string().contains("late"));
        assert_eq!(
            tests.scene_outcome(),
            Some(Err("scripts/s.luau:1: late".into()))
        );
        let e = lua.load("test(\"x\", function() end)").exec().unwrap_err();
        assert!(e.to_string().contains("test.pass()"), "{e}");
    }

    #[test]
    fn a_test_that_never_stops_is_stopped_alone() {
        let map: HashMap<String, String> = [(
            "t.test.luau".to_string(),
            "test(\"loop\", function() while true do end end)\ntest(\"next\", function() end)\n"
                .to_string(),
        )]
        .into();
        let (host, tests) = LuaHost::for_tests(move |p| map.get(p).cloned()).unwrap();
        let _host = host.with_time_limit(std::time::Duration::from_millis(100));
        let r = tests.run_file("t.test.luau", |_| true).unwrap();
        assert!(
            r[0].error.as_deref().unwrap().contains("without stopping"),
            "{r:?}"
        );
        assert_eq!(r[1].error, None, "the next test has its own time");
    }
}
