//! `task`: code that waits without stopping the game (ADR-166).
//!
//! ```lua
//! function ready(self)
//!   task.start(function()
//!     self:say("Who goes there?")
//!     task.wait(2)
//!     local seen, who = task.wait_signal("Door", "body_entered", 10)
//!     self:say(seen and "You again." or "Nobody.")
//!   end)
//! end
//! ```
//!
//! A task is a Luau coroutine that belongs to the script instance that
//! started it. It runs until its first wait, and goes on from the tree's
//! timers or from a signal, as the same node's script: its errors are
//! that script's, it stands still while the node is paused, and it is
//! dropped with the node.
//!
//! Every wait has a number of its own (`Shared::next_timer`) and an entry
//! in `Shared::timers`. Whoever comes first, the clock or the signal,
//! takes the entry away, so the other finds nothing to do.

use crate::host::{Due, LuaHost, Shared};
use crate::node::{arg_to_lua, located, node_arg};
use ember_scene::{Node, NodeContext, NodeId, ScriptArg};
use mlua::{
    AnyUserData, Function, MetaMethod, MultiValue, Table, Thread, UserData, UserDataMethods, Value,
};
use std::rc::Rc;

/// The method name a signal is connected to for a waiting task, before
/// the wait's number. No Luau function can have it.
const METHOD: &str = "task:";

/// The waiting side, in Luau: only a Luau function can yield. `next`,
/// `seconds` and `signal` note what is waited for, in Rust.
const GLUE: &str = r#"
local next_frame, seconds, signal, yield = ...
local function wait(s)
    if s == nil then next_frame() else seconds(s) end
    return yield()
end
local function wait_signal(node, name, timeout)
    signal(node, name, timeout)
    return yield()
end
local function wait_until(done, timeout)
    local waited = 0
    while not done() do
        if timeout and waited >= timeout then return false end
        waited += wait()
    end
    return true
end
return wait, wait_signal, wait_until
"#;

/// A signal a task is connected to.
struct Link {
    source: NodeId,
    signal: String,
    wait: u64,
}

/// One task that is not over.
pub(crate) struct Task {
    pub instance: u64,
    node: NodeId,
    thread: Thread,
    link: Option<Link>,
    /// The wait it is in; `None` while it runs.
    wait: Option<u64>,
}

/// A task in Lua: what `task.start` gives.
struct Handle(u64);

impl UserData for Handle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("task {}", this.0))
        });
    }
}

fn handle(lua: &mlua::Lua, ud: &AnyUserData, what: &str) -> mlua::Result<u64> {
    ud.borrow::<Handle>().map(|h| h.0).map_err(|_| {
        located(
            lua,
            format!("`task.{what}` takes what `task.start` gave back"),
        )
    })
}

impl Shared {
    fn next_wait(&self) -> u64 {
        let wait = self.next_timer.get();
        self.next_timer.set(wait + 1);
        wait
    }

    /// The running task begins a wait: its number, and its node. `None`
    /// when it was stopped and only has to leave.
    fn begin_wait(&self, lua: &mlua::Lua, what: &str) -> mlua::Result<Option<(u64, NodeId)>> {
        let Some(id) = self.task.get() else {
            return Err(located(
                lua,
                format!("`task.{what}` only works in a task: start one with `task.start`"),
            ));
        };
        let wait = self.next_wait();
        let mut tasks = self.tasks.borrow_mut();
        let Some(task) = tasks.get_mut(&id) else {
            return Ok(None);
        };
        if lua.current_thread() != task.thread {
            return Err(located(
                lua,
                format!("`task.{what}` cannot wait inside a coroutine of your own"),
            ));
        }
        task.wait = Some(wait);
        self.timers
            .borrow_mut()
            .insert(wait, (task.instance, Due::Task(id)));
        Ok(Some((wait, task.node)))
    }

    /// Take `id`'s signal back, if it waits for one.
    fn unlink(&self, id: u64, ctx: &mut NodeContext) {
        let link = self.tasks.borrow_mut().get_mut(&id).and_then(|t| {
            let link = t.link.take()?;
            Some((t.node, link))
        });
        if let Some((node, link)) = link {
            let method = format!("{METHOD}{}", link.wait);
            ctx.tree()
                .disconnect_script(node, Some(link.source), &link.signal, &method);
        }
    }

    /// Run `id` on to its next wait or its end.
    fn step(&self, id: u64, args: MultiValue) -> mlua::Result<()> {
        let thread = {
            let mut tasks = self.tasks.borrow_mut();
            let Some(task) = tasks.get_mut(&id) else {
                return Ok(());
            };
            task.wait = None;
            task.thread.clone()
        };
        let outer = self.task.replace(Some(id));
        let result = thread.resume::<MultiValue>(args);
        self.task.set(outer);
        let over = result.is_err() || !thread.is_resumable();
        if over {
            self.tasks.borrow_mut().remove(&id);
            return result.map(|_| ());
        }
        // A bare `coroutine.yield()`: until the next frame.
        let bare = match self.tasks.borrow_mut().get_mut(&id) {
            Some(task) if task.wait.is_none() => {
                let wait = self.next_wait();
                task.wait = Some(wait);
                Some((wait, task.instance, task.node))
            }
            _ => None,
        };
        if let Some((wait, instance, node)) = bare {
            self.timers
                .borrow_mut()
                .insert(wait, (instance, Due::Task(id)));
            self.with_ctx(|ctx, _| ctx.tree().script_wait(node, 0.0, wait))?;
        }
        Ok(())
    }
}

impl LuaHost {
    /// What `method` waits for, if a signal was connected for a task.
    pub(crate) fn wait_of(method: &str) -> Option<u64> {
        method.strip_prefix(METHOD)?.parse().ok()
    }

    /// Wait `wait` is over, by the clock or (with `args`) by its signal.
    pub(crate) fn resume_task(
        &self,
        instance: u64,
        task: u64,
        args: Option<&[ScriptArg]>,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> mlua::Result<()> {
        let shared = &self.shared;
        let signal = shared
            .tasks
            .borrow()
            .get(&task)
            .is_some_and(|t| t.link.is_some());
        shared.unlink(task, ctx);
        let mut values = MultiValue::new();
        match (signal, args) {
            (true, Some(args)) => {
                values.push_back(Value::Boolean(true));
                for arg in args {
                    values.push_back(arg_to_lua(shared, arg)?);
                }
            }
            (true, None) => values.push_back(Value::Boolean(false)),
            (false, _) => values.push_back(Value::Number(f64::from(ctx.delta()))),
        }
        self.with_frame(instance, node, ctx, || shared.step(task, values))
    }
}

/// The `task` table.
pub(crate) fn table(shared: &Rc<Shared>) -> mlua::Result<Table> {
    let lua = &shared.lua;
    let t = lua.create_table()?;

    let s = shared.clone();
    t.raw_set(
        "start",
        lua.create_function(move |lua, (f, args): (Function, MultiValue)| {
            let Some(frame) = s.frame.get().filter(|f| f.instance != 0) else {
                return Err(located(lua, "`task.start` is for a node's script".into()));
            };
            let id = s.next_wait();
            // Through the debugger, so "stop on errors" sees its errors.
            let guard = s.debugger.borrow().as_ref().and_then(|d| d.guard());
            let (body, args) = match guard {
                Some(guard) => {
                    let mut with = args;
                    with.push_front(Value::Function(f));
                    (guard, with)
                }
                None => (f, args),
            };
            s.tasks.borrow_mut().insert(
                id,
                Task {
                    instance: frame.instance,
                    node: frame.id,
                    thread: lua.create_thread(body)?,
                    link: None,
                    wait: None,
                },
            );
            s.step(id, args)?;
            lua.create_userdata(Handle(id))
        })?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "stop",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = handle(lua, &ud, "stop")?;
            s.with_ctx(|ctx, _| s.unlink(id, ctx))?;
            if let Some(task) = s.tasks.borrow_mut().remove(&id)
                && let Some(wait) = task.wait
            {
                s.timers.borrow_mut().remove(&wait);
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "is_running",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = handle(lua, &ud, "is_running")?;
            Ok(s.tasks.borrow().contains_key(&id))
        })?,
    )?;

    let s = shared.clone();
    let next_frame = lua.create_function(move |lua, ()| {
        if let Some((wait, node)) = s.begin_wait(lua, "wait")? {
            s.with_ctx(|ctx, _| ctx.tree().script_wait(node, 0.0, wait))?;
        }
        Ok(())
    })?;
    let s = shared.clone();
    let seconds = lua.create_function(move |lua, seconds: f32| {
        finite(lua, seconds, "wait")?;
        if let Some((wait, node)) = s.begin_wait(lua, "wait")? {
            s.with_ctx(|ctx, _| ctx.tree().script_wait(node, seconds, wait))?;
        }
        Ok(())
    })?;
    let s = shared.clone();
    let signal = lua.create_function(
        move |lua, (source, signal, timeout): (Value, String, Option<f32>)| {
            if let Some(timeout) = timeout {
                finite(lua, timeout, "wait_signal")?;
            }
            let from = s.with_ctx(|_, frame| frame.id)?;
            let source = node_arg(&s, lua, from, &source)?;
            crate::node::has_signal(&s, lua, source, &signal)?;
            let Some((wait, node)) = s.begin_wait(lua, "wait_signal")? else {
                return Ok(());
            };
            if let Some(id) = s.task.get()
                && let Some(task) = s.tasks.borrow_mut().get_mut(&id)
            {
                task.link = Some(Link {
                    source,
                    signal: signal.clone(),
                    wait,
                });
            }
            s.with_ctx(|ctx, _| {
                let method = format!("{METHOD}{wait}");
                ember_scene::connect_script(ctx.tree(), Some(source), &signal, node, &method);
                if let Some(timeout) = timeout {
                    ctx.tree().script_wait(node, timeout, wait);
                }
            })
        },
    )?;
    let yielding: Function = lua
        .globals()
        .get::<Table>("coroutine")?
        .get::<Function>("yield")?;
    let (wait, wait_signal, wait_until): (Function, Function, Function) = lua
        .load(GLUE)
        .set_name("=task")
        .call((next_frame, seconds, signal, yielding))?;
    t.raw_set("wait", wait)?;
    t.raw_set("wait_signal", wait_signal)?;
    t.raw_set("wait_until", wait_until)?;
    Ok(t)
}

fn finite(lua: &mlua::Lua, seconds: f32, what: &str) -> mlua::Result<()> {
    if seconds.is_finite() {
        return Ok(());
    }
    Err(located(
        lua,
        format!("`task.{what}`: the seconds must be a number"),
    ))
}
