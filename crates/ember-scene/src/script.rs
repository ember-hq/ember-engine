//! Scripts attached to nodes (ADR-068): the tree's side.
//!
//! A script is not a node type. Any node can carry one, set with
//! [`NodeTree::set_script`](crate::NodeTree::set_script) or the
//! `script:` key of an `.escene` entry: the script *extends* that node,
//! and `self` in it is the node. The tree keeps a [`ScriptRef`] per
//! scripted node (plain data, so the tree stays `Send + Sync`) and calls
//! the loop's [`ScriptHost`] after each of the node's own callbacks:
//! `ready`, then `process(dt)` and `physics_process(dt)` every frame.
//!
//! The host is a server, like the `AssetServer`: `ember-scene` knows no
//! Lua. `ember_script::LuaHost` implements it; a game without scripts
//! has none, and scripted nodes then run as plain nodes.
//!
//! A script that fails (to load, or in a callback) is marked failed: its
//! node keeps running without it, and the error is reported once.
//!
//! Signals reach scripts by name (S1 session 2). An engine signal (a
//! Rust type such as [`Timeout`](crate::Timeout)) is registered once
//! with [`register_signal`], which says which node emitted it and what
//! a script handler gets as arguments; the engine's own are registered
//! already. A script's own signals are [`ScriptSignal`]s, which Rust
//! nodes can connect to as well. [`connect_script`] connects either
//! kind to a script method: scenes do it for their `connections:` whose
//! target is scripted, and scripts with `self:connect`.

use crate::sprites::AnimationFinished;
use crate::{
    AreaEntered, AreaExited, BodyEntered, BodyExited, Node, NodeContext, NodeId, NodeTree,
    ParticlesFinished, PathEnded, Signal, Timeout, TweenFinished,
};
use ember_core::Variant;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

/// Which callback a [`ScriptHost`] is asked to run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Callback {
    Ready,
    Process(f32),
    PhysicsProcess(f32),
    /// A change in the app's life (v0.5 H3): `app_paused`,
    /// `app_resumed(away)`, `app_focus(focused)` or `app_quit`.
    App(crate::AppEvent),
}

impl Callback {
    /// The function name a script defines for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Process(_) => "process",
            Self::PhysicsProcess(_) => "physics_process",
            Self::App(event) => event.callback_name(),
        }
    }
}

/// A value passed to a script method: a plain value, a node (a node
/// handle in the script), or a list of nodes (a table of handles, v0.5
/// C1: the pieces a carvable sprite split into).
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptArg {
    Value(Variant),
    Node(NodeId),
    Nodes(Vec<NodeId>),
}

impl From<Variant> for ScriptArg {
    fn from(v: Variant) -> Self {
        Self::Value(v)
    }
}

impl From<NodeId> for ScriptArg {
    fn from(id: NodeId) -> Self {
        Self::Node(id)
    }
}

/// A signal a script emitted (`self:emit("hit", 3)`): who, which, and
/// its arguments. Rust nodes connect to it like to any signal and match
/// on `name`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptSignal {
    pub from: NodeId,
    pub name: String,
    pub args: Vec<ScriptArg>,
}

/// Runs scripts for the tree (ADR-068). Every method takes `&self`, so a
/// host can be reached from inside a script's own callback.
pub trait ScriptHost {
    /// Load `path` (cached per file) and make an instance for one node:
    /// its exported fields start at the script's defaults, then take
    /// `overrides` (the scene file's values). `Err` is the message to
    /// report (`path:line: …`).
    /// `node` is the node it extends.
    fn instantiate(
        &self,
        path: &str,
        node: NodeId,
        overrides: &BTreeMap<String, Variant>,
    ) -> Result<u64, String>;

    /// Run `callback` of `instance` on `node`, the node it extends (checked
    /// out of the tree, as for its own callbacks). A script without that
    /// function is `Ok`.
    fn call(
        &self,
        instance: u64,
        callback: Callback,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<(), String>;

    /// Run the script function `method` of `instance` with `args` (after
    /// `self`), on `node`, as for [`call`](Self::call): a signal handler,
    /// or a call from another script. Returns its first result (`Nil`
    /// for none, or one that is not a plain value). A missing function
    /// is an `Err`.
    fn call_method(
        &self,
        instance: u64,
        method: &str,
        args: &[ScriptArg],
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<Variant, String>;

    /// Whether `instance`'s script has a top-level function `name`: asked
    /// before calls that a script may leave out (a `StateMachine`'s).
    fn has_function(&self, instance: u64, name: &str) -> bool {
        let _ = (instance, name);
        false
    }

    /// Whether `instance`'s script draws: [`draw`](Self::draw) is called
    /// for it, once a frame.
    fn draws(&self, instance: u64) -> bool {
        let _ = instance;
        false
    }

    /// Run the script's `draw(self)` on `node`, as for
    /// [`call`](Self::call), and give what it drew.
    fn draw(
        &self,
        instance: u64,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<Vec<crate::DrawCommand>, String> {
        let _ = (instance, node, ctx);
        Ok(Vec::new())
    }

    /// Run what `tree.after` was given, named `timer`, for `instance` on
    /// `node`. A host without timers does nothing.
    fn run_timer(
        &self,
        instance: u64,
        timer: u64,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<(), String> {
        let _ = (instance, timer, node, ctx);
        Ok(())
    }

    /// The current value of an exported field, `None` if the script does
    /// not export `key`.
    fn export(&self, instance: u64, key: &str) -> Option<Variant>;

    /// The names of `instance`'s exported fields, sorted.
    fn exports(&self, instance: u64) -> Vec<String>;

    /// Change an exported field of a running instance (the editor's
    /// live inspector, D4): `value` is taken as the export's kind, as a
    /// scene file's value is. Returns the value stored. A host that
    /// cannot says so.
    fn set_export(&self, instance: u64, key: &str, value: &Variant) -> Result<Variant, String> {
        let _ = (instance, value);
        Err(format!("cannot change `{key}` in this game's script host"))
    }

    /// The node is gone: drop the instance.
    fn free(&self, instance: u64);

    /// Hot reload (v0.3 U2): take in the script files changed since they
    /// were loaded. Live instances keep their state and run the new
    /// code. [`NodeTree::reload_scripts`](crate::NodeTree::reload_scripts)
    /// calls it. A host that cannot reload returns nothing.
    fn reload_changed(&self) -> Vec<ScriptReload> {
        Vec::new()
    }

    /// Run a console line (D2): `source` is Luau the user typed (or a
    /// tool sent), run in the game's own VM with its globals, between
    /// passes, on `node` (the scene's root, checked out as for a
    /// callback). [`NodeTree::run_console`](crate::NodeTree::run_console)
    /// calls it. A host without a console says so.
    fn console(&self, source: &str, node: &mut dyn Node, ctx: &mut NodeContext) -> ConsoleReply {
        let _ = (source, node, ctx);
        ConsoleReply::failed("this game's script host has no console")
    }

    /// What Tab completes in the console (ADR-106): the names that fit
    /// the word before the cursor (`before` is the text up to it), found
    /// without running any of the line: globals, the console's own
    /// variables and helpers, and the fields of a table or a node after
    /// `.` or `:`. Called as [`console`](Self::console) is, on the
    /// scene's root. A host without a console completes nothing.
    fn console_complete(
        &self,
        before: &str,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Completion {
        let _ = (before, node, ctx);
        Completion::default()
    }
}

/// What Tab completes in a console (ADR-106): the word before the cursor
/// starts at byte `start` of the text asked about, and `matches` are the
/// names that fit it, sorted, each once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completion {
    pub start: usize,
    pub matches: Vec<String>,
}

impl Completion {
    /// The longest text every match starts with (empty with none).
    pub fn common(&self) -> &str {
        let Some(first) = self.matches.first() else {
            return "";
        };
        let mut end = first.len();
        for m in &self.matches[1..] {
            end = first
                .char_indices()
                .zip(m.chars())
                .take_while(|((_, a), b)| a == b)
                .last()
                .map_or(0, |((i, a), _)| i + a.len_utf8())
                .min(end);
        }
        &first[..end]
    }
}

/// What a console line gave back (D2): what it printed, its value, or
/// its error. The same for the running game and for the editor's own
/// console on the open scene.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsoleReply {
    /// One entry per `print` the line ran, oldest first.
    pub printed: Vec<String>,
    /// Its results as Luau would write them (`12`, `"hi"`,
    /// `vec2(3, 4)`, `<Sprite Player>`), comma-separated; `None` for a
    /// statement or no result.
    pub value: Option<String>,
    /// Why it stopped: `console:1: message`.
    pub error: Option<String>,
}

impl ConsoleReply {
    /// A reply that is only an error.
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            error: Some(message.into()),
            ..Self::default()
        }
    }

    /// Every line to show, in order: prints, then the value or the error.
    pub fn lines(&self) -> Vec<String> {
        let mut out = self.printed.clone();
        out.extend(self.value.iter().cloned());
        out.extend(self.error.iter().cloned());
        out
    }
}

/// One script file a hot reload looked at ([`ScriptHost::reload_changed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptReload {
    /// The file, from the project root.
    pub path: String,
    /// Why it was not taken in (`path:line: …`): its old code goes on.
    pub error: Option<String>,
}

/// A node's script, as the tree keeps it: the file, the scene file's
/// values for its exported fields, and, once `ready` ran, the host's
/// instance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptRef {
    /// The script file, from the project root (`scripts/player.luau`).
    pub path: String,
    /// Values for the script's exported fields, as the scene file wrote
    /// them. Saved back unchanged.
    pub overrides: BTreeMap<String, Variant>,
    instance: Option<u64>,
    failed: bool,
}

impl ScriptRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// Builder: a value for exported field `key`.
    pub fn with(mut self, key: &str, value: Variant) -> Self {
        self.overrides.insert(key.into(), value);
        self
    }

    /// The host's instance, once the node was readied with a host.
    pub fn instance(&self) -> Option<u64> {
        self.instance
    }

    /// The script failed to load or in a callback: it no longer runs.
    pub fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn set_instance(&mut self, instance: Option<u64>) {
        self.instance = instance;
    }

    pub(crate) fn fail(&mut self) {
        self.failed = true;
    }

    /// Run again from a fresh instance (`ready` first): a failed
    /// script whose file was fixed (hot reload, U2).
    pub(crate) fn restart(&mut self) -> Option<u64> {
        self.failed = false;
        self.instance.take()
    }
}

// --- Signals by name (S1 session 2) -----------------------------------

/// Connects a script method to one engine signal type: `(tree, source,
/// target, method)` → the connection id.
type Connector = Arc<dyn Fn(&mut NodeTree, Option<NodeId>, NodeId, String) -> u64 + Send + Sync>;

fn registry() -> &'static RwLock<HashMap<String, Connector>> {
    static SIGNALS: OnceLock<RwLock<HashMap<String, Connector>>> = OnceLock::new();
    SIGNALS.get_or_init(|| {
        let signals = RwLock::new(HashMap::new());
        register_builtin_signals(&mut signals.write().unwrap_or_else(PoisonError::into_inner));
        signals
    })
}

fn connector<T: Signal>(from: fn(&T) -> NodeId, args: fn(&T) -> Vec<ScriptArg>) -> Connector {
    Arc::new(move |tree, source, target, method| {
        tree.signals_mut()
            .connect::<T>(target, move |ctx, payload| {
                if source.is_none_or(|s| s == from(payload)) {
                    ctx.call_script(target, &method, args(payload));
                }
            })
    })
}

fn register_builtin_signals(map: &mut HashMap<String, Connector>) {
    map.insert(
        "timeout".into(),
        connector::<Timeout>(|s| s.node, |_| Vec::new()),
    );
    map.insert(
        "animation_finished".into(),
        connector::<AnimationFinished>(
            |s| s.node,
            |s| vec![ScriptArg::Value(Variant::String(s.clip.clone()))],
        ),
    );
    map.insert(
        "tween_finished".into(),
        connector::<TweenFinished>(|s| s.node, |_| Vec::new()),
    );
    map.insert(
        "path_ended".into(),
        connector::<PathEnded>(|s| s.node, |_| Vec::new()),
    );
    map.insert(
        "particles_finished".into(),
        connector::<ParticlesFinished>(|s| s.node, |_| Vec::new()),
    );
    map.insert(
        "body_entered".into(),
        connector::<BodyEntered>(|s| s.area, |s| vec![ScriptArg::Node(s.body)]),
    );
    map.insert(
        "body_exited".into(),
        connector::<BodyExited>(|s| s.area, |s| vec![ScriptArg::Node(s.body)]),
    );
    map.insert(
        "area_entered".into(),
        connector::<AreaEntered>(|s| s.area, |s| vec![ScriptArg::Node(s.other)]),
    );
    map.insert(
        "area_exited".into(),
        connector::<AreaExited>(|s| s.area, |s| vec![ScriptArg::Node(s.other)]),
    );
    // An endless tile map's (v0.5 T1, ADR-120).
    map.insert(
        "chunk_needed".into(),
        connector::<crate::ChunkNeeded>(
            |s| s.node,
            |s| {
                let r = &s.request;
                [
                    i64::from(r.chunk.0),
                    i64::from(r.chunk.1),
                    r.rect.x,
                    r.rect.y,
                    r.rect.w,
                    r.rect.h,
                    r.seed,
                ]
                .into_iter()
                .map(|v| ScriptArg::Value(Variant::Int(v)))
                .collect()
            },
        ),
    );
    map.insert(
        "chunk_dropped".into(),
        connector::<crate::ChunkDropped>(
            |s| s.node,
            |s| {
                vec![
                    ScriptArg::Value(Variant::Int(i64::from(s.chunk.0))),
                    ScriptArg::Value(Variant::Int(i64::from(s.chunk.1))),
                ]
            },
        ),
    );
    map.insert(
        "origin_shifted".into(),
        connector::<crate::OriginShifted>(
            |s| s.node,
            |s| vec![ScriptArg::Value(Variant::Vec2(s.moved))],
        ),
    );
    // A surface layer's (v0.5 W2, ADR-127).
    map.insert(
        "surface_needed".into(),
        connector::<crate::SurfaceNeeded>(
            |s| s.node,
            |s| {
                let r = &s.request;
                vec![
                    ScriptArg::Value(Variant::Int(i64::from(r.chunk))),
                    ScriptArg::Value(Variant::Int(r.first_column)),
                    ScriptArg::Value(Variant::Int(r.columns as i64)),
                    ScriptArg::Value(Variant::Int(i64::from(r.seed.0))),
                ]
            },
        ),
    );
    map.insert(
        "surface_changed".into(),
        connector::<crate::SurfaceChanged>(
            |s| s.node,
            |s| {
                vec![
                    ScriptArg::Value(Variant::Int(i64::from(s.chunk))),
                    ScriptArg::Value(Variant::Float(f64::from(s.from_x))),
                    ScriptArg::Value(Variant::Float(f64::from(s.to_x))),
                ]
            },
        ),
    );
    // Live matter's (ADR-153).
    map.insert(
        "matter_needed".into(),
        connector::<crate::MatterNeeded>(
            |s| s.node,
            |s| {
                vec![
                    ScriptArg::Value(Variant::Vec2(s.at)),
                    ScriptArg::Value(Variant::Vec2(s.size)),
                    ScriptArg::Value(Variant::Int(i64::from(s.seed))),
                ]
            },
        ),
    );
    map.insert(
        "broken".into(),
        connector::<crate::JointBroken>(|s| s.joint, |_| Vec::new()),
    );
    // A live matter's (ADR-153).
    map.insert(
        "matter_event".into(),
        connector::<crate::MatterEvent>(
            |s| s.node,
            |s| {
                vec![
                    ScriptArg::Value(Variant::String(s.kind.name().into())),
                    ScriptArg::Value(Variant::Vec2(s.at)),
                    ScriptArg::Value(Variant::Int(i64::from(s.amount))),
                ]
            },
        ),
    );
    map.insert(
        "carved".into(),
        connector::<crate::SpriteCarved>(
            |s| s.node,
            |s| vec![ScriptArg::Value(Variant::Int(s.removed as i64))],
        ),
    );
    map.insert(
        "split".into(),
        connector::<crate::SpriteSplit>(|s| s.node, |s| vec![ScriptArg::Nodes(s.pieces.clone())]),
    );
    // A Matter2D's ice (ADR-153).
    map.insert(
        "ice_creaked".into(),
        connector::<crate::IceCreaked>(
            |s| s.matter,
            |s| {
                vec![
                    ScriptArg::Node(s.body),
                    ScriptArg::Value(Variant::Float(s.strain.into())),
                ]
            },
        ),
    );
    map.insert(
        "ice_broke".into(),
        connector::<crate::IceBroke>(|s| s.matter, |s| vec![ScriptArg::Node(s.body)]),
    );
    // A NavAgent2D's (ADR-165).
    map.insert(
        "arrived".into(),
        connector::<crate::AgentArrived>(|s| s.agent, |_| Vec::new()),
    );
    map.insert(
        "blocked".into(),
        connector::<crate::AgentBlocked>(|s| s.agent, |_| Vec::new()),
    );
    // A StateMachine's (ADR-166).
    map.insert(
        "state_changed".into(),
        connector::<crate::StateChanged>(
            |s| s.machine,
            |s| {
                [&s.from, &s.to]
                    .map(|s| ScriptArg::Value(Variant::String(s.clone())))
                    .into()
            },
        ),
    );
}

/// Let scripts connect to the engine signal `T` as `name`: `from` says
/// which node emitted it (a script connecting to one node hears only
/// that node's), `args` what the handler gets after `self`. Registering
/// a name again replaces it. The engine's own are registered already:
/// `timeout`, `animation_finished` (clip), `tween_finished`,
/// `path_ended`, `particles_finished`, `body_entered` / `body_exited`
/// (body; from an `Area2D` or a `RigidBody2D`), `area_entered` /
/// `area_exited` (the other area; from an `Area2D`), `broken` (a joint),
/// `chunk_needed` (chunk x, y, its cells x, y, w, h, seed),
/// `chunk_dropped` (chunk x, y), `origin_shifted` (moved),
/// `surface_needed` (chunk, first column, columns, seed),
/// `surface_changed` (chunk, from x, to x), `matter_needed` (its place, its
/// size, seed), `matter_event` (kind, where, how many pixels),
/// `ice_creaked` (body, strain), `ice_broke` (body), `carved` (pixels taken),
/// `split` (the new pieces), and `arrived` and `blocked` (a `NavAgent2D`).
pub fn register_signal<T: Signal>(
    name: &str,
    from: fn(&T) -> NodeId,
    args: fn(&T) -> Vec<ScriptArg>,
) {
    registry()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(name.to_string(), connector(from, args));
}

/// Every engine signal's name ([`register_signal`]), sorted: what the
/// API reference lists (U4).
pub fn engine_signals() -> Vec<String> {
    let mut names: Vec<String> = registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// `true` if `name` is an engine signal ([`register_signal`]).
pub fn is_engine_signal(name: &str) -> bool {
    registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .contains_key(name)
}

/// `true` for an engine signal whose name scripts may give to one of their
/// own too: it came after games that use it (ADR-165). Who connects to it
/// hears both.
pub fn is_shared_signal(name: &str) -> bool {
    matches!(name, "arrived" | "blocked" | "state_changed")
}

/// Connect `target`'s script method `method` to the signal `signal`:
/// an engine signal if one has that name, else a [`ScriptSignal`].
/// With a `source`, only that node's emits reach it. The handler runs
/// `method` through the loop's script host (`NodeContext::call_script`);
/// the connection goes when `target` does. Returns the connection id.
pub fn connect_script(
    tree: &mut NodeTree,
    source: Option<NodeId>,
    signal: &str,
    target: NodeId,
    method: &str,
) -> u64 {
    let engine = registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(signal)
        .cloned();
    let own = (engine.is_none() || is_shared_signal(signal)).then(|| {
        let (signal, method) = (signal.to_string(), method.to_string());
        tree.signals_mut()
            .connect::<ScriptSignal>(target, move |ctx, s| {
                if s.name == signal && source.is_none_or(|from| from == s.from) {
                    ctx.call_script(target, &method, s.args.clone());
                }
            })
    });
    let engine = engine.map(|connect| connect(tree, source, target, method.to_string()));
    let signals = tree.signals_mut();
    for id in own.into_iter().chain(engine) {
        signals.mark_script(id, source, signal, method);
    }
    engine.or(own).unwrap_or_default()
}
