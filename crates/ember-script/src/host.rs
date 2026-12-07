//! `LuaHost`: runs the scripts attached to nodes (ADR-068), as the
//! tree's [`ScriptHost`].
//!
//! A script file is loaded once and shared by every node that uses it;
//! each node gets an *instance*: a `self` handle and a table of its own
//! fields. The file's top-level locals are therefore shared by all its
//! nodes: per-node state goes on `self`.
//!
//! ```lua
//! -- scripts/bob.luau
//! export = { speed = 2, height = 8 }
//!
//! function ready(self)
//!   self.base = self.position        -- a field of this node's own
//! end
//!
//! function process(self, dt)
//!   self.t = (self.t or 0) + dt
//!   self.position = self.base + vec2(0, math.sin(self.t * self.speed) * self.height)
//! end
//! ```
//!
//! `self.key` reads the node's property `key` (`position`, `color`, …)
//! if it has one, else the instance's field (exports included). Writing
//! works the same way; a property only takes a value of its kind.
//! `self` works only inside the node's own callbacks.

use crate::bridge::{from_lua_like, to_lua};
use crate::{Script, ScriptError, ScriptVm};
use ember_assets::{Asset, AssetError, AssetLoadContext, AssetServer};
use ember_core::Variant;
use ember_scene::{Callback, Node, NodeContext, ScriptHost};
use mlua::{
    AnyUserData, Function, Lua, MetaMethod, Table, UserData, UserDataMethods, Value, Vector,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

/// A `.luau` file as an asset: its text.
pub struct LuauSource(pub String);

impl Asset for LuauSource {
    fn extensions() -> &'static [&'static str] {
        &["luau", "lua"]
    }

    fn load(bytes: &[u8], _ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        String::from_utf8(bytes.to_vec())
            .map(Self)
            .map_err(|e| AssetError::Parse(e.to_string()))
    }
}

/// Where script files come from: a path → its text.
type Source = Box<dyn Fn(&str) -> Option<String>>;

/// The node a callback runs on, while it runs. Raw pointers: the borrows
/// live in `ScriptHost::call`'s arguments, and `self`'s methods reach
/// them only between [`Frame`] being set and restored around one Lua
/// call (checked on every access).
#[derive(Clone, Copy)]
struct Frame {
    instance: u64,
    node: *mut dyn Node,
    // Read by the engine tables of S1 session 2.
    #[allow(dead_code)]
    ctx: *mut NodeContext<'static>,
}

type FrameSlot = Rc<Cell<Option<Frame>>>;

/// One loaded file.
struct Loaded {
    script: Script,
    /// `export = { … }`: the defaults, by name.
    exports: BTreeMap<String, Variant>,
}

struct Instance {
    loaded: Rc<Loaded>,
    fields: Table,
    this: AnyUserData,
}

/// `self` in a script: the instance's handle. Its methods find the node
/// through the current [`Frame`].
struct NodeSelf {
    instance: u64,
    fields: Table,
    frame: FrameSlot,
    lua: Lua,
}

impl NodeSelf {
    /// Lend the node to `f`, if this handle's callback is the one
    /// running. `f` must not call back into Lua.
    fn with_node<R>(&self, f: impl FnOnce(&mut dyn Node) -> R) -> mlua::Result<R> {
        match self.frame.get() {
            // SAFETY: the frame is set only while `LuaHost::call` holds
            // `&mut dyn Node` for this instance and is blocked in the Lua
            // call that got us here; it is restored before `call` returns.
            // The borrow ends with `f`, which runs no Lua, so no second
            // borrow of the node can overlap it.
            Some(frame) if frame.instance == self.instance => Ok(f(unsafe { &mut *frame.node })),
            _ => Err(located(
                &self.lua,
                "`self` can only be used inside its node's own callbacks".into(),
            )),
        }
    }
}

/// An error raised from Rust inside a script, located like Lua's own:
/// `path:line: message`, at the nearest script line on the stack.
fn located(lua: &Lua, message: String) -> mlua::Error {
    for level in 0..8 {
        let place = lua.inspect_stack(level, |d| {
            let source = d.source();
            let path = source.source.as_deref()?.strip_prefix('@')?.to_string();
            Some(format!("{path}:{}", d.current_line()?))
        });
        match place {
            Some(Some(place)) => return mlua::Error::runtime(format!("{place}: {message}")),
            Some(None) => continue,
            None => break,
        }
    }
    mlua::Error::runtime(message)
}

impl UserData for NodeSelf {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, this, key: String| {
            match this.with_node(|node| node.get_property(&key))? {
                Some(v) => to_lua(lua, &v),
                None => this.fields.raw_get::<Value>(key),
            }
        });
        methods.add_meta_method(
            MetaMethod::NewIndex,
            |lua, this, (key, value): (String, Value)| {
                let Some(current) = this.with_node(|node| node.get_property(&key))? else {
                    return this.fields.raw_set(key, value);
                };
                let v = from_lua_like(&value, &current)
                    .map_err(|e| located(lua, format!("`self.{key}`: {e}")))?;
                if this.with_node(|node| node.set_property(&key, &v))? {
                    Ok(())
                } else {
                    Err(located(lua, format!("`self.{key}` would not take {v:?}")))
                }
            },
        );
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(match this.with_node(|node| node.name().to_string()) {
                Ok(name) => format!("Node({name})"),
                Err(_) => "Node(outside its callbacks)".to_string(),
            })
        });
    }
}

/// Runs scripts for a tree (ADR-068): give it to the loop with
/// `SceneLoop::with_scripts(Box::new(host))`.
pub struct LuaHost {
    vm: RefCell<ScriptVm>,
    lua: Lua,
    source: Source,
    files: RefCell<HashMap<String, Rc<Loaded>>>,
    instances: RefCell<HashMap<u64, Instance>>,
    next: Cell<u64>,
    frame: FrameSlot,
}

impl LuaHost {
    /// A host that reads script files through `source` (a path from the
    /// project root → its text, `None` when missing).
    pub fn new(source: impl Fn(&str) -> Option<String> + 'static) -> crate::Result<Self> {
        let mut vm = ScriptVm::new()?;
        let lua = vm.lua().clone();
        // `vec2(x, y)`: a 2D point as a Luau vector.
        let vec2 = lua.create_function(|_, (x, y): (f32, f32)| Ok(Vector::new(x, y, 0.0)))?;
        vm.set_global("vec2", vec2)?;
        vm.seal()?;
        Ok(Self {
            vm: RefCell::new(vm),
            lua,
            source: Box::new(source),
            files: RefCell::new(HashMap::new()),
            instances: RefCell::new(HashMap::new()),
            next: Cell::new(1),
            frame: Rc::new(Cell::new(None)),
        })
    }

    /// A host that loads `.luau` files through `assets` (from its root).
    pub fn with_assets(assets: Arc<AssetServer>) -> crate::Result<Self> {
        Self::new(move |path| {
            let handle = assets.load::<LuauSource>(path).ok()?;
            let text = handle.get().0.clone();
            Some(text)
        })
    }

    /// A host over scripts held in memory (tests, tools).
    pub fn from_sources<'a>(
        sources: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> crate::Result<Self> {
        let map: HashMap<String, String> = sources
            .into_iter()
            .map(|(p, s)| (p.to_string(), s.to_string()))
            .collect();
        Self::new(move |path| map.get(path).cloned())
    }

    /// Live instances (one per scripted node that ran).
    pub fn instances(&self) -> usize {
        self.instances.borrow().len()
    }

    /// Load `path` once.
    fn file(&self, path: &str) -> Result<Rc<Loaded>, String> {
        if let Some(loaded) = self.files.borrow().get(path) {
            return Ok(loaded.clone());
        }
        let text = (self.source)(path).ok_or_else(|| format!("{path}: script not found"))?;
        let script = self
            .vm
            .borrow_mut()
            .load(path, &text)
            .map_err(|e| e.message)?;
        let exports = self
            .read_exports(&script)
            .map_err(|e| format!("{path}: {e}"))?;
        let loaded = Rc::new(Loaded { script, exports });
        self.files
            .borrow_mut()
            .insert(path.to_string(), loaded.clone());
        Ok(loaded)
    }

    fn read_exports(&self, script: &Script) -> Result<BTreeMap<String, Variant>, String> {
        let Some(table) = script.global::<Option<Table>>("export").flatten() else {
            return Ok(BTreeMap::new());
        };
        let mut exports = BTreeMap::new();
        for pair in table.pairs::<String, Value>() {
            let (key, value) = pair.map_err(|_| "`export` keys must be names".to_string())?;
            let v = crate::bridge::from_lua(&value).map_err(|e| format!("`export.{key}`: {e}"))?;
            exports.insert(key, v);
        }
        Ok(exports)
    }

    fn fail(path: &str, e: mlua::Error) -> String {
        let message = ScriptError::from(e).message;
        if message.starts_with(path) {
            message
        } else {
            format!("{path}: {message}")
        }
    }
}

impl ScriptHost for LuaHost {
    fn instantiate(
        &self,
        path: &str,
        overrides: &BTreeMap<String, Variant>,
    ) -> Result<u64, String> {
        let loaded = self.file(path)?;
        let fields = self.lua.create_table().map_err(|e| Self::fail(path, e))?;
        for (key, default) in &loaded.exports {
            let value = match overrides.get(key) {
                Some(v) => from_lua_like(
                    &to_lua(&self.lua, v).map_err(|e| Self::fail(path, e))?,
                    default,
                )
                .map_err(|e| format!("{path}: export `{key}` from the scene: {e}"))?,
                None => default.clone(),
            };
            let value = to_lua(&self.lua, &value).map_err(|e| Self::fail(path, e))?;
            fields
                .raw_set(key.as_str(), value)
                .map_err(|e| Self::fail(path, e))?;
        }
        for key in overrides
            .keys()
            .filter(|k| !loaded.exports.contains_key(*k))
        {
            eprintln!("⚠️  {path}: the scene sets `{key}`, which the script does not export");
        }
        let instance = self.next.get();
        self.next.set(instance + 1);
        let this = self
            .lua
            .create_userdata(NodeSelf {
                instance,
                fields: fields.clone(),
                frame: self.frame.clone(),
                lua: self.lua.clone(),
            })
            .map_err(|e| Self::fail(path, e))?;
        self.instances.borrow_mut().insert(
            instance,
            Instance {
                loaded,
                fields,
                this,
            },
        );
        Ok(instance)
    }

    fn call(
        &self,
        instance: u64,
        callback: Callback,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<(), String> {
        let (function, this, path) = {
            let instances = self.instances.borrow();
            let Some(i) = instances.get(&instance) else {
                return Ok(());
            };
            let f: Option<Function> = i.loaded.script.function(callback.name());
            (f, i.this.clone(), i.loaded.script.path().to_string())
        };
        let Some(function) = function else {
            return Ok(());
        };
        let frame = Frame {
            instance,
            node: node as *mut dyn Node,
            ctx: (ctx as *mut NodeContext<'_>).cast::<NodeContext<'static>>(),
        };
        let previous = self.frame.replace(Some(frame));
        let result = match callback {
            Callback::Ready => function.call::<()>(this),
            Callback::Process(dt) | Callback::PhysicsProcess(dt) => function.call::<()>((this, dt)),
        };
        self.frame.set(previous);
        result.map_err(|e| Self::fail(&path, e))
    }

    fn export(&self, instance: u64, key: &str) -> Option<Variant> {
        let instances = self.instances.borrow();
        let i = instances.get(&instance)?;
        let default = i.loaded.exports.get(key)?;
        let value: Value = i.fields.raw_get(key).ok()?;
        from_lua_like(&value, default).ok()
    }

    fn exports(&self, instance: u64) -> Vec<String> {
        self.instances
            .borrow()
            .get(&instance)
            .map(|i| i.loaded.exports.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn free(&self, instance: u64) {
        self.instances.borrow_mut().remove(&instance);
    }
}
