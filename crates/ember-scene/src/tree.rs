//! `NodeTree`: the ownership container for every live node.
//!
//! Structural changes made through `NodeContext` (`spawn`, `despawn`)
//! are queued and applied by `flush`, so a pass never iterates a tree
//! that changes under it.

use crate::context::DrawPass;
use crate::library::{ParallaxView, WorldView, rect_in_space};
use crate::scene_change::{SceneChange, SceneLibrary};
use crate::signal::{ScopedConnection, SignalTable};
use crate::{DrawContext, Node, NodeContext, NodeId, SceneError, Servers, Signal};
use ember_servers::SoundId;
use glam::{Affine2, Vec2};
use slotmap::SlotMap;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

struct NodeSlot {
    /// `None` while the node's callback is running (checked out).
    node: Option<Box<dyn Node>>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    ready: bool,
    /// Spawned through a context but not yet flushed in.
    pending: bool,
    /// Groups this node is in, in join order (ADR-051).
    groups: Vec<String>,
    /// Sounds that stop when the node leaves the tree (ADR-069).
    sounds: Vec<SoundId>,
    /// The node's name while it is checked out, so paths through it
    /// still resolve (a signal handler run from its callback, U4). Read
    /// only while `node` is `None`; the buffer is kept for the next time.
    out_name: Option<String>,
    /// Its transform, kept while the node is checked out: where its
    /// children are then (v0.4 Q2).
    out_transform: Option<ember_core::math::Transform2D>,
    /// In the tree's `touched` list: a script wrote one of its
    /// properties in this pass (v0.5 Q12, ADR-132).
    touched: bool,
}

enum DeferredCmd {
    Activate(NodeId),
    Attach { child: NodeId, parent: NodeId },
    Despawn(NodeId),
    MakePersistent(NodeId),
}

/// Upper bound on ready/flush cascades (a `ready` that spawns nodes whose
/// `ready` spawns nodes ...). Hitting it means an unbounded spawn loop.
const MAX_FLUSH_ROUNDS: usize = 1000;

/// Upper bound on scene changes applied in one go (a new scene whose
/// `ready` asks for another, ...). Hitting it means a change loop.
const MAX_SCENE_CHANGES: usize = 64;

/// A `tree.after` or a task still waiting.
struct ScriptTimer {
    target: NodeId,
    left: f32,
    timer: u64,
    /// The first frame that counts.
    from: u64,
}

#[derive(Default)]
pub struct NodeTree {
    script_timers: Vec<ScriptTimer>,
    last_device: Option<&'static str>,
    action_map: Option<ember_input::ActionMap>,
    nodes: SlotMap<NodeId, NodeSlot>,
    root: Option<NodeId>,
    pending: Vec<DeferredCmd>,
    frame: u64,
    /// Seconds of `process` time so far (ADR-050).
    time: f64,
    needs_ready: bool,
    quit: bool,
    /// What nodes asked of the window, until the loop takes it (ADR-093).
    requests: Vec<ember_core::PlatformRequest>,
    /// `replay.record()` was called, and the name `replay.save` gave.
    recording: bool,
    replay_save: Option<String>,
    signals: SignalTable,
    deferred_emits: Vec<DeferredEmit>,
    /// Members of each group, in join order (ADR-051). A group with no
    /// members has no entry.
    groups: BTreeMap<String, Vec<NodeId>>,
    /// Requested by `change_scene`, applied by `apply_scene_change`
    /// (ADR-054). A later request replaces an earlier one.
    scene_change: Option<SceneChange>,
    /// Persistent nodes (ADR-059), in the order they were made
    /// persistent: floating subtrees that outlive scene changes and run
    /// before the scene.
    persistent: Vec<NodeId>,
    /// The world view a `Camera2D` set (ADR-069), applied by `draw` on
    /// top of the renderer's camera. Kept through a `process` (nodes
    /// read it before the camera runs) but dropped at its end if no
    /// camera set it again, and on a scene change: a camera that is gone
    /// stops moving the world.
    view: Option<WorldView>,
    /// A tool's camera in place of the view's, for drawing only.
    seen_from: Option<ember_servers::Camera2d>,
    /// Pixels of a sharp-pixel picture to a unit, less one.
    picture_detail: u32,
    view_set: bool,
    /// The sounds that have a place (ADR-157).
    pub(crate) places: crate::sound_places::Places,
    /// Sounds of removed nodes, stopped by the next `flush`.
    orphan_sounds: Vec<SoundId>,
    /// Textures a node made for itself (`own_texture`, v0.5 C1), and those
    /// of removed nodes, destroyed by the next `flush`.
    owned_textures: std::collections::HashMap<NodeId, Vec<ember_servers::TextureId>>,
    orphan_textures: Vec<ember_servers::TextureId>,
    /// The same for shaders (`own_shader`).
    owned_shaders: std::collections::HashMap<NodeId, Vec<ember_servers::ShaderId>>,
    orphan_shaders: Vec<ember_servers::ShaderId>,
    /// Body shapes registered with the `PhysicsServer`, and what each
    /// `Area2D` held after the last step (ADR-070).
    physics: crate::physics_world::PhysicsWorld,
    /// Rigid bodies and joints in the server's rigid world (v0.5 P1,
    /// ADR-118), with the project's physics settings. Kept through scene
    /// changes.
    rigid: crate::rigid_world::RigidWorld,
    /// Each scripted node's script (ADR-068).
    scripts: std::collections::HashMap<NodeId, crate::script::ScriptRef>,
    /// What the scripts with a `draw` drew last (ADR-166).
    script_draws: std::collections::HashMap<NodeId, Vec<crate::DrawCommand>>,
    /// Instances of removed scripted nodes, freed by the next `flush`.
    freed_scripts: Vec<u64>,
    /// Script errors not taken yet (`take_script_errors`), oldest first.
    script_errors: Vec<String>,
    /// Script warnings not taken yet (`take_script_warnings`).
    script_warnings: Vec<String>,
    /// While paused, only nodes whose mode is `Always` process (U3).
    paused: bool,
    /// Multiplies every pass's `dt` (U3).
    time_scale: TimeScale,
    /// Every light's shadows turned off at once (v0.4 L3, ADR-101).
    shadows_off: bool,
    /// Where each frame's time goes, when on (v0.4 D3).
    profiler: crate::profiler::Profiler,
    /// Nodes whose process mode is not `Inherit`.
    process_modes: std::collections::HashMap<NodeId, ProcessMode>,
    /// Nodes a script set a property on, caught up at the end of the
    /// pass ([`Node::catch_up`]).
    touched: Vec<NodeId>,
    /// Bumped whenever the live tree's shape changes (a node attached,
    /// detached, removed, made the root or persistent, activated) or a
    /// script is set or cleared: [`Self::passes`] is rebuilt then.
    shape: u64,
    /// The passes' lists as of `shape` (v0.5): walking the whole tree
    /// several times a frame cost the editor most of its time.
    passes: Option<PassLists>,
    /// The list `draw` fills, kept from one frame to the next: made
    /// anew each frame it was two items a node asked of the allocator,
    /// with all the growing on the way (v0.5 Q13, ADR-133). Behind a
    /// lock because `draw` takes `&self`.
    draw_items: std::sync::Mutex<Vec<DrawItem>>,
    /// On-screen touch controls, the gesture recogniser and the mouse
    /// finger (v0.5 H1, ADR-115). Kept through scene changes.
    touch: crate::touch::TouchControls,
    /// The app's life: shown, focused, closing (v0.5 H3, ADR-123).
    /// Kept through scene changes.
    app: crate::app_life::AppLife,
    /// The part of the screen no notch, corner or home bar covers, in
    /// screen units (v0.5 H2, ADR-122); `None`: all of it.
    safe_area: Option<ember_core::math::Rect>,
    /// The winds `WindZone2D`s gave (v0.5 W1, ADR-125): what queries read
    /// this frame, what zones said during it, and the shared list.
    winds: Vec<(NodeId, crate::library::Wind)>,
    winds_next: Vec<(NodeId, Option<crate::library::Wind>)>,
    /// The `Spring2D`s and `Reach2D`s to solve once the pass is done.
    springs: Vec<NodeId>,
    reaches: Vec<NodeId>,
    meshes: Vec<NodeId>,
    wind_list: Arc<[crate::library::Wind]>,
    /// The pass's step before the time scale (v0.5 E1): what
    /// `NodeContext::real_delta` reads, so a hit-stop does not freeze
    /// a script's own timers.
    real_delta: f32,
    /// Seconds of real time the tree has processed, time scale aside.
    real_time: f64,
    /// The scene file the running scene came from, when it came from one
    /// (v0.5 E1): its own actions file lies beside it.
    scene_path: Option<String>,
    /// A script asked the UI to focus a control, or to drop the focus
    /// (`tree.focus`, v0.5 E1); the `UiRoot` above it takes it.
    ui_focus: Option<Option<NodeId>>,
}

/// What each pass walks, in pass order (persistent nodes first, then the
/// scene; top-down, child order), kept until the tree's shape changes.
struct PassLists {
    shape: u64,
    /// Of every node a pass reaches, the ones `process` calls: they want it or have a script.
    process: Arc<[NodeId]>,
    /// The ones `physics_process` calls.
    physics: Arc<[NodeId]>,
    /// The ones the physics bookkeeping looks at (tile maps, shapes,
    /// areas), and any checked out when the lists were made.
    bodies: Arc<[NodeId]>,
    /// The `NavMap2D`s and the `NavAgent2D`s (ADR-165).
    nav_maps: Arc<[NodeId]>,
    nav_agents: Arc<[NodeId]>,
}

/// Whether a node processes while the tree is paused (v0.3 U3), or at
/// all (`Disabled`, v0.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessMode {
    /// As its parent; a top node is `Pausable`.
    #[default]
    Inherit,
    /// Stops while the tree is paused.
    Pausable,
    /// Runs while paused too: menus, overlays, the pause screen itself.
    Always,
    /// Never processes, paused tree or not, and nor does anything under
    /// it, whatever their own modes: a `Tween` holds still, a `Timer`
    /// stops counting, a player plays nothing. `ready` and `draw` still
    /// run. The editor's pause toggle in the Scene tree sets it.
    Disabled,
}

impl ProcessMode {
    /// Every mode, in the order the docs list them.
    pub const ALL: [Self; 4] = [Self::Inherit, Self::Pausable, Self::Always, Self::Disabled];

    /// The mode's name in scene files and scripts: `"inherit"`,
    /// `"pausable"`, `"always"` or `"disabled"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Pausable => "pausable",
            Self::Always => "always",
            Self::Disabled => "disabled",
        }
    }

    /// The mode named `name` (see [`Self::name`]).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The tree's time scale: 1 by default.
#[derive(Clone, Copy, Debug)]
struct TimeScale(f32);

impl Default for TimeScale {
    fn default() -> Self {
        Self(1.0)
    }
}

// `Sync` too (a signal payload is `Send + Sync`), so a whole `NodeTree`
// is `Send + Sync` and can live inside a node, as the editor's
// document does.
type DeferredEmit = Box<dyn FnOnce(&mut NodeContext<'_>) + Send + Sync>;

const _: () = {
    fn send_sync<T: Send + Sync>() {}
    let _ = send_sync::<NodeTree>;
};

impl NodeTree {
    pub fn new() -> Self {
        Self::default()
    }

    /// A tree whose root is `node`.
    pub fn with_root(node: impl Node) -> Self {
        let mut tree = Self::new();
        let id = tree.insert(node);
        tree.set_root(id);
        tree
    }

    // --- Insert / remove ---

    /// Insert a floating node. Attach it or make it the root to bring it
    /// into the live tree.
    pub fn insert(&mut self, node: impl Node) -> NodeId {
        self.insert_boxed(Box::new(node))
    }

    pub fn insert_boxed(&mut self, node: Box<dyn Node>) -> NodeId {
        self.nodes.insert(NodeSlot {
            node: Some(node),
            parent: None,
            children: Vec::new(),
            ready: false,
            pending: false,
            groups: Vec::new(),
            sounds: Vec::new(),
            out_name: None,
            out_transform: None,
            touched: false,
        })
    }

    /// Remove `id` and all its descendants, running `finalize` on each
    /// bottom-up. Returns the removed node itself.
    pub fn remove(&mut self, id: NodeId) -> Option<Box<dyn Node>> {
        if !self.contains(id) {
            return None;
        }
        let order = self.postorder(id);
        self.shape += 1;
        if let Some(parent) = self.nodes[id].parent
            && let Some(p) = self.nodes.get_mut(parent)
        {
            p.children.retain(|c| *c != id);
        }
        if self.root == Some(id) {
            self.root = None;
        }
        // Only a subtree's top can be persistent (it has no parent).
        self.persistent.retain(|p| *p != id);
        let mut removed = None;
        for nid in order {
            let Some(slot) = self.nodes.remove(nid) else {
                continue;
            };
            self.signals.remove_target(nid);
            self.orphan_sounds.extend(slot.sounds.iter().copied());
            if let Some(textures) = self.owned_textures.remove(&nid) {
                self.orphan_textures.extend(textures);
            }
            if let Some(shaders) = self.owned_shaders.remove(&nid) {
                self.orphan_shaders.extend(shaders);
            }
            self.process_modes.remove(&nid);
            self.script_draws.remove(&nid);
            if let Some(instance) = self.scripts.remove(&nid).and_then(|s| s.instance()) {
                self.freed_scripts.push(instance);
            }
            for group in &slot.groups {
                self.leave_index(group, nid);
            }
            if let Some(mut node) = slot.node {
                node.finalize();
                if nid == id {
                    removed = Some(node);
                }
            }
        }
        removed
    }

    /// Remove every node, finalizing each.
    pub fn clear(&mut self) {
        let all: Vec<NodeId> = self.nodes.keys().collect();
        for id in all {
            self.remove(id);
        }
        self.pending.clear();
        self.deferred_emits.clear();
        self.groups.clear();
        self.scene_change = None;
        self.persistent.clear();
        self.root = None;
        self.winds.clear();
        self.winds_next.clear();
        self.springs.clear();
        self.reaches.clear();
        self.meshes.clear();
        self.wind_list = Arc::from([]);
        self.shape += 1;
    }

    // --- Access ---

    pub fn get(&self, id: NodeId) -> Option<&dyn Node> {
        let slot = self.nodes.get(id)?;
        if slot.pending {
            return None;
        }
        slot.node.as_deref()
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut dyn Node> {
        let slot = self.nodes.get_mut(id)?;
        if slot.pending {
            return None;
        }
        slot.node.as_deref_mut()
    }

    /// The node at `id` as its concrete type `T`; `None` if `id` is not
    /// live, is checked out (the node whose callback is running), or is
    /// not a `T` (ADR-051).
    pub fn get_as<T: Node>(&self, id: NodeId) -> Option<&T> {
        self.get(id)?.as_any().downcast_ref::<T>()
    }

    /// Mutable [`get_as`](Self::get_as).
    pub fn get_as_mut<T: Node>(&mut self, id: NodeId) -> Option<&mut T> {
        self.get_mut(id)?.as_any_mut().downcast_mut::<T>()
    }

    /// True if `id` is live (not stale, not merely queued by `spawn`).
    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(|s| !s.pending)
    }

    /// Number of live nodes.
    pub fn len(&self) -> usize {
        self.nodes.values().filter(|s| !s.pending).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // --- Structure ---

    pub fn attach(&mut self, child: NodeId, parent: NodeId) -> Result<(), SceneError> {
        if !self.contains(child) {
            return Err(SceneError::NotFound(child));
        }
        if !self.contains(parent) {
            return Err(SceneError::NotFound(parent));
        }
        if child == parent {
            return Err(SceneError::SelfParent(child));
        }
        if self.root == Some(child) {
            return Err(SceneError::IsRoot(child));
        }
        if self.is_persistent(child) {
            return Err(SceneError::IsPersistent(child));
        }
        if self.nodes[child].parent.is_some() {
            return Err(SceneError::AlreadyAttached(child));
        }
        if self.is_ancestor(child, parent) {
            return Err(SceneError::Cycle { child, parent });
        }
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
        self.shape += 1;
        self.needs_ready = true;
        Ok(())
    }

    /// Like [`Self::attach`], placing `child` at `index` among the
    /// parent's children (clamped to the end). ADR-045.
    pub fn attach_at(
        &mut self,
        child: NodeId,
        parent: NodeId,
        index: usize,
    ) -> Result<(), SceneError> {
        self.attach(child, parent)?;
        let children = &mut self.nodes[parent].children;
        if let Some(last) = children.pop() {
            children.insert(index.min(children.len()), last);
        }
        self.shape += 1;
        Ok(())
    }

    /// Make `child` a floating subtree. Its own children stay attached
    /// to it; the node is not removed.
    pub fn detach(&mut self, child: NodeId) -> Result<(), SceneError> {
        if !self.contains(child) {
            return Err(SceneError::NotFound(child));
        }
        let parent = self.nodes[child]
            .parent
            .take()
            .ok_or(SceneError::NotAttached(child))?;
        if let Some(p) = self.nodes.get_mut(parent) {
            p.children.retain(|c| *c != child);
        }
        self.shape += 1;
        Ok(())
    }

    /// Move `child` under `new_parent`, appended last. Leaves the tree
    /// untouched on error.
    pub fn reparent(&mut self, child: NodeId, new_parent: NodeId) -> Result<(), SceneError> {
        if !self.contains(child) {
            return Err(SceneError::NotFound(child));
        }
        if !self.contains(new_parent) {
            return Err(SceneError::NotFound(new_parent));
        }
        if child == new_parent {
            return Err(SceneError::SelfParent(child));
        }
        if self.root == Some(child) {
            return Err(SceneError::IsRoot(child));
        }
        if self.is_persistent(child) {
            return Err(SceneError::IsPersistent(child));
        }
        if self.is_ancestor(child, new_parent) {
            return Err(SceneError::Cycle {
                child,
                parent: new_parent,
            });
        }
        if self.nodes[child].parent.is_some() {
            self.detach(child)?;
        }
        self.attach(child, new_parent)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id)?.parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.nodes.get(id).map_or(&[], |s| &s.children)
    }

    /// Depth-first, top-down, in child order; excludes `id` itself.
    pub fn descendants(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.preorder(id).into_iter().skip(1)
    }

    // --- Root ---

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    /// Run `id`'s `ready` again at the next `flush`, as if it had just
    /// entered the tree: the editor does this after a property that
    /// names a file (a texture, a font) is edited. Ignored if `id` is
    /// not in the tree.
    pub fn request_ready(&mut self, id: NodeId) {
        if let Some(slot) = self.nodes.get_mut(id) {
            slot.ready = false;
            self.needs_ready = true;
        }
    }

    /// Make `id` the root. Ignored if `id` is not live, has a parent, or
    /// is persistent.
    /// A number that changes whenever the tree's shape may have: a node
    /// attached, detached or removed, the root set, a script added or
    /// taken. Equal numbers mean the same nodes under the same parents,
    /// in the same order (v0.5: callers keep lists they built from it).
    pub fn shape(&self) -> u64 {
        self.shape
    }

    pub fn set_root(&mut self, id: NodeId) {
        if self.contains(id) && self.nodes[id].parent.is_none() && !self.is_persistent(id) {
            self.root = Some(id);
            self.shape += 1;
            self.needs_ready = true;
        }
    }

    // --- Scripts (ADR-068) ---

    /// Attach `script` to `id`, replacing any script it had (whose
    /// instance is freed). The script's `ready` runs before its next
    /// callback. `false` if `id` is not in the tree.
    pub fn set_script(&mut self, id: NodeId, script: crate::script::ScriptRef) -> bool {
        if !self.contains(id) {
            return false;
        }
        let mut script = script;
        script.set_instance(None);
        self.shape += 1;
        if let Some(old) = self.scripts.insert(id, script).and_then(|s| s.instance()) {
            self.freed_scripts.push(old);
        }
        true
    }

    /// Detach `id`'s script, freeing its instance.
    pub fn clear_script(&mut self, id: NodeId) -> Option<crate::script::ScriptRef> {
        let old = self.scripts.remove(&id)?;
        self.script_draws.remove(&id);
        self.shape += 1;
        if let Some(instance) = old.instance() {
            self.freed_scripts.push(instance);
        }
        Some(old)
    }

    /// `id`'s script, if it has one.
    pub fn script(&self, id: NodeId) -> Option<&crate::script::ScriptRef> {
        self.scripts.get(&id)
    }

    /// Script errors since the last call, oldest first: each failing
    /// script once, as `path:line: message`.
    pub fn take_script_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.script_errors)
    }

    /// Script warnings since the last call, oldest first: mistakes the
    /// script host found that stop nothing.
    pub fn take_script_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.script_warnings)
    }

    /// Report a mistake that is not a script's (a shader that does not
    /// compile, v0.4 L2): printed, and kept for
    /// [`take_script_errors`](Self::take_script_errors), which the
    /// editor's Output shows. The game goes on.
    pub fn report_error(&mut self, message: String) {
        ember_core::log_error!("⚠️  {message}");
        self.script_errors.push(message);
    }

    /// Report a mistake in a script that does not stop it: printed, and
    /// kept for [`take_script_warnings`](Self::take_script_warnings). A
    /// script host calls it, once per mistake.
    pub fn script_warning(&mut self, message: String) {
        ember_core::log_warn!("⚠️  script warning: {message}");
        self.script_warnings.push(message);
    }

    /// Hot reload (v0.3 U2): ask `host` for the script files changed on
    /// disk and take them in. Running nodes keep their state and run the
    /// new functions from their next callback. A node whose script had
    /// failed starts again from a fresh instance (its `ready` first). A
    /// file that does not compile is reported as a script error and its
    /// old code goes on. Returns what the host looked at.
    pub fn reload_scripts(&mut self, host: &dyn crate::ScriptHost) -> Vec<crate::ScriptReload> {
        let reloaded = host.reload_changed();
        for r in &reloaded {
            match &r.error {
                Some(e) => self.script_errors.push(e.clone()),
                None => {
                    for script in self.scripts.values_mut().filter(|s| s.path == r.path) {
                        if script.failed() {
                            self.freed_scripts.extend(script.restart());
                        }
                    }
                }
            }
        }
        reloaded
    }

    /// Run a console line in the game's script host (D2), between
    /// passes: the scene's root is checked out as the running node (a
    /// script's `tree.spawn` puts a scene under it), and what the line
    /// spawns or removes is in the tree when this returns. A scene
    /// change it asks for waits for the loop, as one asked by a script.
    pub fn run_console(&mut self, servers: &mut Servers, source: &str) -> crate::ConsoleReply {
        use crate::ConsoleReply;
        let Some(host) = servers.scripts else {
            return ConsoleReply::failed("this game runs no scripts: the console needs Luau");
        };
        self.flush(servers);
        let Some(root) = self.root else {
            return ConsoleReply::failed("no scene is running");
        };
        let Some(mut node) = self.check_out(root) else {
            return ConsoleReply::failed("the scene's root is busy");
        };
        let reply = {
            let mut ctx = NodeContext::new(self, servers, root, 0.0);
            host.console(source, node.as_mut(), &mut ctx)
        };
        self.check_in(root, node);
        self.flush(servers);
        reply
    }

    /// What Tab completes in the console for `before`, the line up to
    /// the cursor (ADR-106): asked of the script host with the scene's
    /// root checked out, as [`run_console`](Self::run_console) does, but
    /// nothing runs and nothing is flushed.
    pub fn complete_console(&mut self, servers: &mut Servers, before: &str) -> crate::Completion {
        let (Some(host), Some(root)) = (servers.scripts, self.root) else {
            return crate::Completion::default();
        };
        let Some(mut node) = self.check_out(root) else {
            return crate::Completion::default();
        };
        let completion = {
            let mut ctx = NodeContext::new(self, servers, root, 0.0);
            host.console_complete(before, node.as_mut(), &mut ctx)
        };
        self.check_in(root, node);
        completion
    }

    // --- Profiling (v0.4 D3, ADR-099) ---

    /// Time each frame (see [`profiler`](crate::profiler)). Off by
    /// default; off, each place it would measure costs a `bool` test.
    pub fn set_profiling(&mut self, on: bool) {
        self.profiler.set_on(on);
    }

    pub fn profiling(&self) -> bool {
        self.profiler.is_on()
    }

    /// The last frame the loop closed ([`end_profile_frame`](Self::end_profile_frame)).
    pub fn profile(&self) -> &crate::profiler::FrameProfile {
        self.profiler.last()
    }

    /// Close the frame: the loop calls it after drawing, with the time
    /// `draw` took and the draw requests it made. Nothing when off.
    pub fn end_profile_frame(&mut self, draw_secs: f64, draw_calls: u64) {
        if self.profiler.is_on() {
            let nodes = self.len();
            self.profiler
                .end_frame(self.frame, draw_secs, draw_calls, nodes);
        }
    }

    /// The profiler, for a script's call timed elsewhere.
    pub(crate) fn profiler_mut(&mut self) -> &mut crate::profiler::Profiler {
        &mut self.profiler
    }

    // --- Queries ---

    /// Resolve a path: `""`/`"."` self, `".."` parent, `"A/B"` children
    /// by name.
    pub fn find(&self, from: NodeId, path: &str) -> Option<NodeId> {
        if !self.contains(from) {
            return None;
        }
        let mut cur = from;
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => cur = self.parent(cur)?,
                name => {
                    cur = self
                        .children(cur)
                        .iter()
                        .copied()
                        .find(|c| self.name_of(*c) == Some(name))?;
                }
            }
        }
        Some(cur)
    }

    /// `id`'s name, also while its callback runs (checked out).
    fn name_of(&self, id: NodeId) -> Option<&str> {
        let slot = self.nodes.get(id)?;
        match &slot.node {
            Some(n) => Some(n.name()),
            None => slot.out_name.as_deref(),
        }
    }

    /// The first descendant of `from` (not `from` itself) whose type is
    /// `T`, in [`descendants`](Self::descendants) order: depth-first,
    /// top-down, child order (ADR-051). A checked-out node is not seen.
    pub fn find_by_class<T: Node>(&self, from: NodeId) -> Option<NodeId> {
        self.descendants(from)
            .find(|id| self.get_as::<T>(*id).is_some())
    }

    /// Every descendant of `from` whose type is `T`, in
    /// [`descendants`](Self::descendants) order.
    pub fn find_all_by_class<T: Node>(&self, from: NodeId) -> Vec<NodeId> {
        self.descendants(from)
            .filter(|id| self.get_as::<T>(*id).is_some())
            .collect()
    }

    /// The direct children of `id` whose type is `T`, in child order,
    /// already downcast.
    pub fn children_of<T: Node>(&self, id: NodeId) -> impl Iterator<Item = (NodeId, &T)> + '_ {
        self.children(id)
            .iter()
            .filter_map(|c| Some((*c, self.get_as::<T>(*c)?)))
    }

    // --- Groups (ADR-051) ---

    /// Put `id` in `group`. Works on a node queued by `spawn` too, so a
    /// node can tag what it spawns. Returns `false` if `id` has no slot,
    /// `group` is empty, or `id` is in it already.
    pub fn add_to_group(&mut self, id: NodeId, group: &str) -> bool {
        let Some(slot) = self.nodes.get_mut(id) else {
            return false;
        };
        if group.is_empty() || slot.groups.iter().any(|g| g == group) {
            return false;
        }
        slot.groups.push(group.to_string());
        self.groups.entry(group.to_string()).or_default().push(id);
        true
    }

    /// Take `id` out of `group`. Returns `false` if it was not in it.
    pub fn remove_from_group(&mut self, id: NodeId, group: &str) -> bool {
        let Some(slot) = self.nodes.get_mut(id) else {
            return false;
        };
        let Some(at) = slot.groups.iter().position(|g| g == group) else {
            return false;
        };
        slot.groups.remove(at);
        self.leave_index(group, id);
        true
    }

    /// True if `id` is live and in `group`.
    pub fn is_in_group(&self, id: NodeId, group: &str) -> bool {
        self.nodes
            .get(id)
            .is_some_and(|s| !s.pending && s.groups.iter().any(|g| g == group))
    }

    /// The live members of `group`, in the order they joined; attached
    /// or floating. A node queued by `spawn` shows up once flushed.
    pub fn nodes_in_group(&self, group: &str) -> Vec<NodeId> {
        self.groups.get(group).map_or_else(Vec::new, |members| {
            members
                .iter()
                .copied()
                .filter(|id| self.contains(*id))
                .collect()
        })
    }

    /// The groups `id` is in, in the order it joined them. Empty for a
    /// stale id.
    pub fn groups_of(&self, id: NodeId) -> &[String] {
        self.nodes.get(id).map_or(&[], |s| &s.groups)
    }

    /// Every group with at least one member (live or queued), sorted
    /// by name.
    pub fn group_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.groups.keys().map(String::as_str)
    }

    /// Live nodes in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &dyn Node)> + '_ {
        self.nodes
            .iter()
            .filter(|(_, s)| !s.pending)
            .filter_map(|(id, s)| s.node.as_deref().map(|n| (id, n)))
    }

    /// Ask the loop to stop after the current frame.
    pub fn request_quit(&mut self) {
        self.quit = true;
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// Ask the window for something (ADR-093): carried out after the
    /// frame, in order.
    pub fn request_platform(&mut self, request: ember_core::PlatformRequest) {
        self.requests.push(request);
    }

    /// Keep this run's input to save it as a replay (ADR-161). Only
    /// from the start: `false` once a frame has passed without it.
    pub fn record_replay(&mut self) -> bool {
        self.recording |= self.frame == 0;
        self.recording
    }

    pub fn recording_replay(&self) -> bool {
        self.recording
    }

    /// Save the run after this frame; `false` if it is not recorded.
    pub fn save_replay(&mut self, name: &str) -> bool {
        if self.recording {
            self.replay_save = Some(name.to_string());
        }
        self.recording
    }

    /// The name [`save_replay`](Self::save_replay) was last given.
    pub fn take_replay_save(&mut self) -> Option<String> {
        self.replay_save.take()
    }

    /// The window requests made since the last call.
    pub fn take_platform_requests(&mut self) -> Vec<ember_core::PlatformRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Completed `process` passes. During the first pass it is `0`.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The touch controls' zones and states, the gestures and the mouse
    /// finger (v0.5 H1, ADR-115).
    pub fn touch_controls(&self) -> &crate::touch::TouchControls {
        &self.touch
    }

    pub fn touch_controls_mut(&mut self) -> &mut crate::touch::TouchControls {
        &mut self.touch
    }

    /// The app's life: paused, focused, time away (v0.5 H3, ADR-123).
    pub fn app_life(&self) -> &crate::app_life::AppLife {
        &self.app
    }

    pub fn app_life_mut(&mut self) -> &mut crate::app_life::AppLife {
        &mut self.app
    }

    /// Give `event` to every ready node, top-down in pass order, and to
    /// its script's function for it (`app_paused`, …), paused tree or
    /// not (ADR-123). A node added by a handler hears the next one.
    pub fn app_event(&mut self, servers: &mut Servers, event: crate::app_life::AppEvent) {
        self.flush(servers);
        let order: Vec<NodeId> = self
            .pass_tops()
            .into_iter()
            .flat_map(|top| self.preorder(top))
            .filter(|&id| self.nodes.get(id).is_some_and(|s| s.ready && !s.pending))
            .collect();
        let hook = Some(crate::script::Callback::App(event));
        for id in order {
            self.with_node(id, servers, 0.0, hook, |node, ctx| {
                node.app_event(event, ctx)
            });
        }
        self.flush(servers);
    }

    /// The part of the screen no notch, rounded corner or home bar
    /// covers, in screen units (those of the viewport and of a `UiRoot`),
    /// as the loop last set it (v0.5 H2, ADR-122). `None`: the whole
    /// screen. [`NodeContext::safe_area`](crate::NodeContext::safe_area)
    /// gives it with the viewport filled in.
    pub fn safe_area(&self) -> Option<ember_core::math::Rect> {
        self.safe_area
    }

    /// Set by the loop each frame (`SceneLoop`, the editor's Play).
    pub fn set_safe_area(&mut self, area: Option<ember_core::math::Rect>) {
        self.safe_area = area;
    }

    /// Seconds since the tree started (ADR-050): the sum of every
    /// `process` `dt` so far, the current one included, so it reads the
    /// same in `process`, `physics_process` and `draw` of one frame.
    /// `0.0` before the first `process`; a negative `dt` adds nothing.
    /// `f64`, so it keeps millisecond precision over days of play.
    pub fn time(&self) -> f64 {
        self.time
    }

    // --- Scene change (ADR-054) ---

    /// Ask for the current scene to be replaced. Nothing happens until
    /// the owner of the frame boundary calls
    /// [`apply_scene_change`](Self::apply_scene_change) (`SceneLoop` does
    /// at the end of each `process`). A second request before then
    /// replaces the first: the last one wins.
    pub fn change_scene(&mut self, change: impl Into<SceneChange>) {
        self.scene_change = Some(change.into());
    }

    /// True while a requested change waits to be applied.
    pub fn scene_change_pending(&self) -> bool {
        self.scene_change.is_some()
    }

    /// Drop a requested change without applying it.
    pub fn cancel_scene_change(&mut self) -> Option<SceneChange> {
        self.scene_change.take()
    }

    /// Apply the requested change, if any; call it between passes. The
    /// new scene is built first, as a floating subtree; on success every
    /// old node is finalized (the old root's subtree bottom-up, then any
    /// other old node in insertion order) except persistent subtrees
    /// (ADR-059), which stay as they are; queued emits are dropped, the
    /// new root becomes the root and is readied by a `flush`. A change
    /// the new scene asks for in its `ready` is applied next, in the same
    /// call (chained changes). On error nothing of the new scene is
    /// left, the current scene stays, and the error is returned.
    ///
    /// `None` when no change was pending; else the last result.
    pub fn apply_scene_change(
        &mut self,
        servers: &mut Servers,
        library: &SceneLibrary,
    ) -> Option<Result<NodeId, SceneError>> {
        let mut result = None;
        let mut applied = 0;
        while let Some(change) = self.scene_change.take() {
            applied += 1;
            if applied > MAX_SCENE_CHANGES {
                return Some(Err(SceneError::SceneChange(format!(
                    "scene changes never settled: {MAX_SCENE_CHANGES} in one frame, each from a `ready`"
                ))));
            }
            match self.replace_scene(change, servers, library) {
                Ok(root) => result = Some(Ok(root)),
                Err(e) => return Some(Err(e)),
            }
        }
        result
    }

    fn replace_scene(
        &mut self,
        change: SceneChange,
        servers: &mut Servers,
        library: &SceneLibrary,
    ) -> Result<NodeId, SceneError> {
        let old: HashSet<NodeId> = self.nodes.keys().collect();
        let path = match &change {
            SceneChange::Path(p) => Some(p.clone()),
            _ => None,
        };
        let built = change.run(self, library).and_then(|root| {
            let fresh = !old.contains(&root) && self.contains(root);
            if fresh && self.nodes[root].parent.is_none() && !self.is_persistent(root) {
                Ok(root)
            } else {
                Err(SceneError::SceneChange(format!(
                    "the builder returned {root:?}, which is not a new floating node"
                )))
            }
        });
        let new_root = match built {
            Ok(root) => root,
            Err(e) => {
                let leaked: Vec<NodeId> =
                    self.nodes.keys().filter(|id| !old.contains(id)).collect();
                for id in leaked {
                    self.remove(id);
                }
                return Err(e);
            }
        };
        // Queued spawns become live first so they are finalized too.
        self.apply_pending();
        if let Some(root) = self.root {
            self.remove(root);
        }
        let kept: HashSet<NodeId> = self
            .persistent
            .iter()
            .flat_map(|p| self.preorder(*p))
            .collect();
        let rest: Vec<NodeId> = self
            .nodes
            .keys()
            .filter(|id| old.contains(id) && !kept.contains(id))
            .collect();
        for id in rest {
            self.remove(id);
        }
        self.pending.clear();
        self.deferred_emits.clear();
        self.view = None;
        self.scene_path = path;
        self.ui_focus = None;
        self.set_root(new_root);
        self.flush(servers);
        Ok(new_root)
    }

    // --- Persistent nodes (ADR-059) ---

    /// Make `id` persistent: its subtree leaves the scene (detached from
    /// its parent if it has one), outlives every scene change, and is
    /// readied, processed and drawn before the scene, persistent nodes
    /// in the order they were made so. Any scene reaches it by name
    /// ([`persistent`](Self::persistent)). It goes only through
    /// [`remove`](Self::remove) (or `ctx.despawn`) or
    /// [`clear`](Self::clear).
    ///
    /// Already persistent: `Ok`, its place is kept. Errors: `NotFound`
    /// if `id` is not live or is checked out (from a node's own callback,
    /// use `ctx.make_persistent`, applied at flush), `IsRoot` for the
    /// scene's root, `DuplicatePersistent` if another persistent node has
    /// its name.
    pub fn make_persistent(&mut self, id: NodeId) -> Result<(), SceneError> {
        let name = self
            .get(id)
            .ok_or(SceneError::NotFound(id))?
            .name()
            .to_string();
        if self.is_persistent(id) {
            return Ok(());
        }
        if self.root == Some(id) {
            return Err(SceneError::IsRoot(id));
        }
        if self.find_persistent(&name).is_some() {
            return Err(SceneError::DuplicatePersistent(name));
        }
        if self.nodes[id].parent.is_some() {
            self.detach(id)?;
        }
        self.persistent.push(id);
        self.shape += 1;
        self.needs_ready = true;
        Ok(())
    }

    /// True if `id` is the top of a persistent subtree.
    pub fn is_persistent(&self, id: NodeId) -> bool {
        self.persistent.contains(&id)
    }

    /// The persistent nodes, in the order they were made persistent.
    pub fn persistent_nodes(&self) -> &[NodeId] {
        &self.persistent
    }

    /// The persistent node named `name`. `None` while it is checked out
    /// (its own callback is running).
    pub fn find_persistent(&self, name: &str) -> Option<NodeId> {
        self.persistent
            .iter()
            .copied()
            .find(|id| self.get(*id).is_some_and(|n| n.name() == name))
    }

    /// The persistent node named `name`, as its concrete type `T`.
    pub fn persistent<T: Node>(&self, name: &str) -> Option<&T> {
        self.get_as::<T>(self.find_persistent(name)?)
    }

    /// Mutable [`persistent`](Self::persistent).
    pub fn persistent_mut<T: Node>(&mut self, name: &str) -> Option<&mut T> {
        let id = self.find_persistent(name)?;
        self.get_as_mut::<T>(id)
    }

    // --- Signals ---

    /// Connect `handler` to signals of type `T`, run on behalf of
    /// `target`. Handlers run in connection order.
    pub fn connect<T: Signal>(
        &mut self,
        target: NodeId,
        handler: impl Fn(&mut NodeContext<'_>, &T) + Send + Sync + 'static,
    ) {
        self.signals.connect(target, handler);
    }

    /// Like `connect`; dropping the returned handle disconnects.
    pub fn connect_scoped<T: Signal>(
        &mut self,
        target: NodeId,
        handler: impl Fn(&mut NodeContext<'_>, &T) + Send + Sync + 'static,
    ) -> ScopedConnection {
        self.signals.connect_scoped(target, handler)
    }

    /// Remove every `T` handler targeting `target`.
    pub fn disconnect<T: Signal>(&mut self, target: NodeId) {
        self.signals.disconnect_type_target::<T>(target);
    }

    /// Call the script of `target` back in `seconds` of game time
    /// (`tree.after`). `timer` is the script host's own name for what to
    /// run. Time stands still for it while `target` does not process, and
    /// it is dropped with the node.
    pub fn script_after(&mut self, target: NodeId, seconds: f32, timer: u64) {
        self.script_timers.push(ScriptTimer {
            target,
            left: seconds.max(0.0),
            timer,
            from: 0,
        });
    }

    /// [`script_after`](Self::script_after) counted from the next frame
    /// on: with 0 seconds, the next frame (a task's wait, ADR-166).
    pub fn script_wait(&mut self, target: NodeId, seconds: f32, timer: u64) {
        self.script_timers.push(ScriptTimer {
            target,
            left: seconds.max(0.0),
            timer,
            from: self.frame + 1,
        });
    }

    fn run_script_timers(&mut self, servers: &mut Servers, dt: f32) {
        // Those a callback adds now wait for the next frame.
        let mut due = Vec::new();
        let mut waiting = std::mem::take(&mut self.script_timers);
        waiting.retain_mut(|t| {
            if !self.contains(t.target) {
                return false;
            }
            if t.from > self.frame || !self.processes(t.target) {
                return true;
            }
            t.left -= dt;
            if t.left > 0.0 {
                return true;
            }
            due.push((t.target, t.timer));
            false
        });
        self.script_timers = waiting;
        for (target, timer) in due {
            NodeContext::new(self, servers, target, dt).run_script_timer(target, timer);
        }
    }

    /// Ask every script that draws, and shows, for what it draws now. One
    /// that does not process keeps what it drew.
    fn run_script_draws(&mut self, servers: &mut Servers, dt: f32) {
        let Some(host) = servers.scripts else { return };
        let mut asked = Vec::new();
        let mut gone = Vec::new();
        for (&id, script) in &self.scripts {
            let instance = script.instance().filter(|_| !script.failed());
            if instance.is_some_and(|i| host.draws(i)) {
                asked.push(id);
            } else if self.script_draws.contains_key(&id) {
                gone.push(id);
            }
        }
        for id in gone {
            self.script_draws.remove(&id);
        }
        // The same order every run.
        asked.sort_unstable();
        for id in asked {
            let shown = self.get(id).is_some_and(|n| n.visible());
            if !shown || !self.processes(id) {
                continue;
            }
            match NodeContext::new(self, servers, id, dt).run_script_draw(id) {
                Some(drawn) => self.script_draws.insert(id, drawn),
                None => self.script_draws.remove(&id),
            };
        }
    }

    /// Draw what `id`'s script drew, in its node's space.
    fn draw_script(&self, id: NodeId, node: &dyn Node, ctx: &mut DrawContext) {
        let Some(commands) = self.script_draws.get(&id).filter(|c| !c.is_empty()) else {
            return;
        };
        set_blend(ctx, node);
        crate::script_draw::draw(commands, node, ctx);
    }

    /// What the player used last: `"keyboard"` (the mouse's buttons too),
    /// `"gamepad"` or `"touch"`. A keyboard until something else is seen.
    pub fn last_device(&self) -> &'static str {
        self.last_device.unwrap_or("keyboard")
    }

    fn note_device(&mut self, input: &ember_input::Input) {
        let pushed = input.gamepad_left_stick.length() > 0.5
            || input.gamepad_right_stick.length() > 0.5
            || input.gamepad_left_trigger > 0.5
            || input.gamepad_right_trigger > 0.5;
        if !input.gamepad_pressed.is_empty() || pushed {
            self.last_device = Some("gamepad");
        } else if !input.touch_points.is_empty() {
            self.last_device = Some("touch");
        } else if !input.keys_pressed.is_empty()
            || input.mouse_left_pressed
            || input.mouse_right_pressed
            || input.mouse_middle_pressed
        {
            self.last_device = Some("keyboard");
        }
    }

    /// The actions the game runs with, for scripts to read a binding
    /// from. The loop sets it.
    pub fn set_action_map(&mut self, map: Option<ember_input::ActionMap>) {
        self.action_map = map;
    }

    pub fn action_map(&self) -> Option<&ember_input::ActionMap> {
        self.action_map.as_ref()
    }

    /// Take back a script's connection
    /// ([`SignalTable::disconnect_script`](crate::SignalTable::disconnect_script)).
    pub fn disconnect_script(
        &mut self,
        target: NodeId,
        source: Option<NodeId>,
        signal: &str,
        method: &str,
    ) -> bool {
        self.signals
            .disconnect_script(target, source, signal, method)
    }

    pub fn signals(&self) -> &SignalTable {
        &self.signals
    }

    pub(crate) fn signals_mut(&mut self) -> &mut SignalTable {
        &mut self.signals
    }

    pub(crate) fn queue_emit(&mut self, emit: DeferredEmit) {
        self.deferred_emits.push(emit);
    }

    /// True while `id` has a slot, even one still queued by `spawn`.
    pub(crate) fn is_allocated(&self, id: NodeId) -> bool {
        self.nodes.contains_key(id)
    }

    // --- Frame loop ---

    /// Tie `sound` to `id`: when the node leaves the tree (removed,
    /// despawned, or its scene changed away), the next `flush` stops it
    /// (ADR-069). `false` for an unknown node.
    pub fn own_sound(&mut self, id: NodeId, sound: SoundId) -> bool {
        match self.nodes.get_mut(id) {
            Some(slot) => {
                slot.sounds.push(sound);
                true
            }
            None => false,
        }
    }

    /// Tie `texture` to `id`: a texture the node made for itself (a
    /// carvable sprite's, v0.5 C1). When the node leaves the tree, the
    /// next `flush` destroys it. `false` for an unknown node.
    pub fn own_texture(&mut self, id: NodeId, texture: ember_servers::TextureId) -> bool {
        if !self.nodes.contains_key(id) {
            return false;
        }
        self.owned_textures.entry(id).or_default().push(texture);
        true
    }

    /// Tie `shader` to `id`: one the node made for itself. When the node
    /// leaves the tree, the next `flush` destroys it. `false` for an unknown
    /// node.
    pub fn own_shader(&mut self, id: NodeId, shader: ember_servers::ShaderId) -> bool {
        if !self.nodes.contains_key(id) {
            return false;
        }
        self.owned_shaders.entry(id).or_default().push(shader);
        true
    }

    /// Untie a texture [`own_texture`](Self::own_texture) tied: the node
    /// destroyed it itself.
    pub fn release_texture(&mut self, id: NodeId, texture: ember_servers::TextureId) {
        if let Some(list) = self.owned_textures.get_mut(&id) {
            list.retain(|t| *t != texture);
        }
    }

    /// Untie a sound [`own_sound`](Self::own_sound) tied (it stopped).
    pub fn release_sound(&mut self, id: NodeId, sound: SoundId) {
        if let Some(slot) = self.nodes.get_mut(id) {
            slot.sounds.retain(|s| *s != sound);
        }
    }

    /// How many pixels of a sharp-pixel picture go to one unit, each way
    /// (`picture_scale` in a project's `window`).
    pub fn set_picture_scale(&mut self, scale: u32) {
        self.picture_detail = scale.saturating_sub(1);
    }

    /// See [`set_picture_scale`](Self::set_picture_scale). 1 by default.
    pub fn picture_scale(&self) -> u32 {
        self.picture_detail + 1
    }

    /// Draw the world through `camera` instead of the game's own view
    /// (`None`: the game's again), for a tool looking around a running
    /// game (ADR-164). The game cannot tell: [`view`](Self::view) and
    /// its scripts are unchanged.
    pub fn set_seen_from(&mut self, camera: Option<ember_servers::Camera2d>) {
        self.seen_from = camera;
    }

    /// The camera [`set_seen_from`](Self::set_seen_from) set.
    pub fn seen_from(&self) -> Option<ember_servers::Camera2d> {
        self.seen_from
    }

    /// The camera the world is drawn through on a canvas `size` big:
    /// [`set_seen_from`](Self::set_seen_from)'s, else the view's.
    pub fn world_camera(&self, size: Vec2) -> Option<ember_servers::Camera2d> {
        self.seen_from.or_else(|| Some(self.view?.camera(size)))
    }

    /// The world view `draw` applies: what the current `Camera2D` set
    /// (ADR-069). `None` draws the world through the renderer's camera
    /// as it is.
    pub fn view(&self) -> Option<WorldView> {
        self.view
    }

    /// Set the world view (a `Camera2D` does, in `ready` and each
    /// `process`). The last call in a frame wins.
    pub fn set_view(&mut self, view: Option<WorldView>) {
        self.view = view;
        self.view_set = true;
    }

    /// Variable-step pass: top-down, child insertion order.
    pub fn process(&mut self, servers: &mut Servers, dt: f32) {
        self.real_delta = dt.max(0.0);
        self.real_time += f64::from(self.real_delta);
        let dt = dt * self.time_scale.0;
        let mark = self.profiler.mark();
        self.view_set = false;
        self.time += f64::from(dt.max(0.0));
        self.flush(servers);
        self.note_device(servers.input);
        let hook = Some(crate::script::Callback::Process(dt));
        self.run_pass(servers, dt, hook, |node, ctx| node.process(dt, ctx));
        if !self.script_timers.is_empty() {
            self.run_script_timers(servers, dt);
        }
        self.flush(servers);
        self.catch_up(servers);
        self.solve_bones(servers);
        self.run_script_draws(servers, dt);
        self.update_sounds(servers.audio, servers.rendering);
        self.profiler
            .pass_done(mark, crate::profiler::Part::Process);
        if !self.view_set {
            self.view = None;
        }
        self.settle_winds();
        self.frame += 1;
    }

    pub(crate) fn queue_spring(&mut self, id: NodeId) {
        self.springs.push(id);
    }

    pub(crate) fn queue_reach(&mut self, id: NodeId) {
        self.reaches.push(id);
    }

    pub(crate) fn queue_mesh(&mut self, id: NodeId) {
        self.meshes.push(id);
    }

    /// Springs, then reaches, then the meshes over the bones (ADR-156):
    /// after everything that poses.
    fn solve_bones(&mut self, servers: &mut Servers) {
        if self.springs.is_empty() && self.reaches.is_empty() && self.meshes.is_empty() {
            return;
        }
        for id in std::mem::take(&mut self.springs) {
            crate::library::Spring2D::apply(self, id);
        }
        for id in std::mem::take(&mut self.reaches) {
            crate::library::Reach2D::apply(self, id);
        }
        self.catch_up(servers);
        for id in std::mem::take(&mut self.meshes) {
            crate::library::Mesh2D::pose(self, id, servers.assets);
        }
    }

    /// A `WindZone2D` says what it blows this frame (`None`: nothing).
    /// Queries see it from the end of this `process` on, so every node
    /// reads the same wind in a frame, whatever its place in the tree. A
    /// zone that says nothing (paused) keeps its last wind while it is in
    /// the tree.
    pub fn publish_wind(&mut self, id: NodeId, wind: Option<crate::library::Wind>) {
        match self.winds_next.iter_mut().find(|(n, _)| *n == id) {
            Some(slot) => slot.1 = wind,
            None => self.winds_next.push((id, wind)),
        }
    }

    fn settle_winds(&mut self) {
        let next = std::mem::take(&mut self.winds_next);
        if next.is_empty()
            && self
                .winds
                .iter()
                .all(|(id, _)| self.nodes.contains_key(*id))
        {
            return;
        }
        let old = std::mem::take(&mut self.winds);
        let mut list: Vec<(NodeId, crate::library::Wind)> = old
            .into_iter()
            .filter(|(id, _)| self.nodes.contains_key(*id) && !next.iter().any(|(n, _)| n == id))
            .collect();
        list.extend(next.into_iter().filter_map(|(id, w)| Some((id, w?))));
        list.truncate(crate::library::MAX_WIND_ZONES);
        let winds: Vec<_> = list.iter().map(|(_, w)| *w).collect();
        if *self.wind_list != *winds {
            self.wind_list = Arc::from(winds);
        }
        self.winds = list;
    }

    /// The winds as of now and the tree's clock (v0.5 W1): what
    /// [`Self::wind_at`] reads; cheap to keep.
    pub fn wind_field(&self) -> crate::library::WindField {
        crate::library::WindField::new(self.wind_list.clone(), self.time)
    }

    /// The summed wind at a world point, in pixels a second; zero without
    /// a `WindZone2D`. What a physics step pushes bodies with.
    pub fn wind_at(&self, pos: Vec2) -> Vec2 {
        self.wind_list
            .iter()
            .map(|w| w.velocity_at(pos, self.time))
            .sum()
    }

    /// Fixed-step pass; same order as `process`.
    ///
    /// The physics nodes (ADR-070) are kept in step around it: body
    /// shapes are registered or moved in the `PhysicsServer` before the
    /// pass (so a node's queries see where bodies are) and again after
    /// it; then each `Area2D` asks what it overlaps and emits
    /// `BodyEntered` / `BodyExited` (areas in tree order, bodies in id
    /// order, exits first), then `AreaEntered` / `AreaExited` for the
    /// other areas in the same order, and a last `flush` runs. A
    /// `NavMap2D` that was told to reads the scene before the pass, and
    /// every `NavAgent2D` is steered.
    ///
    /// The time scale multiplies `fixed_dt`. While the tree is paused
    /// only `Always` nodes run, and bodies and areas are left as they
    /// are (no sync, no area events).
    pub fn physics_process(&mut self, servers: &mut Servers, fixed_dt: f32) {
        let mark = self.profiler.mark();
        self.physics_pass(servers, fixed_dt);
        self.catch_up(servers);
        self.profiler
            .pass_done(mark, crate::profiler::Part::Physics);
    }

    fn physics_pass(&mut self, servers: &mut Servers, fixed_dt: f32) {
        self.real_delta = fixed_dt.max(0.0);
        let fixed_dt = fixed_dt * self.time_scale.0;
        if self.paused {
            self.flush(servers);
            self.steer_agents(servers, fixed_dt);
            let hook = Some(crate::script::Callback::PhysicsProcess(fixed_dt));
            self.run_pass(servers, fixed_dt, hook, |node, ctx| {
                node.physics_process(fixed_dt, ctx)
            });
            self.flush(servers);
            return;
        }
        self.flush(servers);
        self.touch_matter(servers, fixed_dt);
        self.sync_physics(servers);
        for &id in self.pass_lists().nav_maps.clone().iter() {
            self.read_nav_map(id, true);
        }
        self.steer_agents(servers, fixed_dt);
        let hook = Some(crate::script::Callback::PhysicsProcess(fixed_dt));
        self.run_pass(servers, fixed_dt, hook, |node, ctx| {
            node.physics_process(fixed_dt, ctx)
        });
        self.flush(servers);
        self.step_rigid(servers, fixed_dt);
        self.sync_physics(servers);
        self.detect_areas(servers);
        self.flush(servers);
    }

    /// The project's physics settings (v0.5 P1): pixels per metre,
    /// gravity, sub-steps.
    pub fn physics_settings(&self) -> crate::PhysicsSettings {
        self.rigid.settings
    }

    /// Set the physics settings; rigid bodies use them from the next
    /// step. `SceneLoop` sets the project's.
    pub fn set_physics_settings(&mut self, settings: crate::PhysicsSettings) {
        self.rigid.settings = settings;
    }

    /// One step of the rigid world (v0.5 P1, ADR-118), then its signals:
    /// `body_entered` / `body_exited` from rigid bodies, `broken` from
    /// joints.
    fn step_rigid(&mut self, servers: &mut Servers, dt: f32) {
        use crate::library::physics::{BodyEntered, BodyExited};
        use crate::library::rigid::JointBroken;
        use crate::rigid_world::RigidSignal;
        let order = self.pass_lists().bodies.clone();
        let order = if crate::rigid_world::split_carved_bodies(self, &order).is_empty() {
            order
        } else {
            self.pass_lists().bodies.clone()
        };
        let mut world = std::mem::take(&mut self.rigid);
        let signals = world.step(self, &order, &mut *servers.physics, dt);
        self.rigid = world;
        if signals.is_empty() {
            return;
        }
        let mut ctx = NodeContext::new(self, servers, NodeId::default(), 0.0);
        for signal in signals {
            match signal {
                RigidSignal::Entered { body, other } => ctx.emit(BodyEntered {
                    area: body,
                    body: other,
                }),
                RigidSignal::Exited { body, other } => ctx.emit(BodyExited {
                    area: body,
                    body: other,
                }),
                RigidSignal::Broken { joint } => ctx.emit(JointBroken { joint }),
            }
        }
    }

    /// A script set a property of `id`: it catches up at the end of the
    /// pass ([`Node::catch_up`]).
    ///
    /// The slot says whether the node is in the list already: looking
    /// through the list instead made a pass that wrote to `n` nodes cost
    /// `n²` (50,000 sprites moved from Luau: 566 ms a frame, ADR-132).
    pub fn touch(&mut self, id: NodeId) {
        if let Some(slot) = self.nodes.get_mut(id)
            && !slot.touched
        {
            slot.touched = true;
            self.touched.push(id);
        }
    }

    /// Run [`Node::catch_up`] on every node touched in this pass, then
    /// what that queued.
    fn catch_up(&mut self, servers: &mut Servers) {
        if self.touched.is_empty() {
            return;
        }
        let touched = std::mem::take(&mut self.touched);
        // The marks first: a node touched again by a `catch_up` below
        // joins the next list, as it did when the list was looked through.
        for &id in &touched {
            if let Some(slot) = self.nodes.get_mut(id) {
                slot.touched = false;
            }
        }
        for id in touched {
            self.with_node(id, servers, 0.0, None, |node, ctx| node.catch_up(ctx));
        }
        self.flush(servers);
    }

    /// The tree's physics bookkeeping (ADR-070).
    pub(crate) fn physics_world(&self) -> &crate::physics_world::PhysicsWorld {
        &self.physics
    }

    /// The nodes the physics bookkeeping looks at, in tree order.
    pub(crate) fn physics_nodes(&mut self) -> Arc<[NodeId]> {
        self.pass_lists().bodies.clone()
    }

    /// The `NavAgent2D`s and the `NavMap2D`s, in tree order.
    pub(crate) fn nav_nodes(&mut self) -> (Arc<[NodeId]>, Arc<[NodeId]>) {
        let lists = self.pass_lists();
        (lists.nav_agents.clone(), lists.nav_maps.clone())
    }

    /// Bring the server's body shapes in step with the tree (ADR-070).
    fn sync_physics(&mut self, servers: &mut Servers) {
        let order = self.pass_lists().bodies.clone();
        crate::matter_bodies::follow(self, &order);
        let mut world = std::mem::take(&mut self.physics);
        world.sync(self, &order, &mut *servers.physics);
        self.physics = world;
    }

    /// Bodies and matter push each other (ADR-153).
    fn touch_matter(&mut self, servers: &mut Servers, dt: f32) {
        if dt <= 0.0 {
            // A hit-stop: nothing pushes in no time.
            return;
        }
        let order = self.pass_lists().bodies.clone();
        let ice = crate::matter_touch::touch(self, &order, dt);
        if ice.is_empty() {
            return;
        }
        let mut ctx = NodeContext::new(self, servers, NodeId::default(), 0.0);
        for ice in ice {
            match ice {
                crate::matter_touch::Ice::Creaked(s) => ctx.emit(s),
                crate::matter_touch::Ice::Broke(s) => ctx.emit(s),
            }
        }
    }

    /// Areas' overlaps, stored on each `Area2D` and emitted as signals.
    fn detect_areas(&mut self, servers: &mut Servers) {
        use crate::library::physics::{Area2D, AreaEntered, AreaExited, BodyEntered, BodyExited};
        use crate::physics_world::AreaEvent;
        let order = self.pass_lists().bodies.clone();
        let mut world = std::mem::take(&mut self.physics);
        let (events, lists) = world.detect(self, &order, &*servers.physics);
        let (met, mut others) = world.detect_areas(lists.iter().map(|(area, _)| *area));
        self.physics = world;
        for (area, bodies) in lists {
            if let Some(a) = self.get_as_mut::<Area2D>(area) {
                a.set_overlapping(bodies);
                a.set_overlapping_areas(others.remove(&area).unwrap_or_default());
            }
        }
        if events.is_empty() && met.is_empty() {
            return;
        }
        let mut ctx = NodeContext::new(self, servers, NodeId::default(), 0.0);
        for event in events {
            match event {
                AreaEvent::Entered { area, body } => ctx.emit(BodyEntered { area, body }),
                AreaEvent::Exited { area, body } => ctx.emit(BodyExited { area, body }),
            }
        }
        for event in met {
            match event {
                AreaEvent::Entered { area, body: other } => ctx.emit(AreaEntered { area, other }),
                AreaEvent::Exited { area, body: other } => ctx.emit(AreaExited { area, other }),
            }
        }
    }

    /// What the passes walk, made again if the tree's shape changed
    /// since.
    fn pass_lists(&mut self) -> &PassLists {
        if self.passes.as_ref().is_none_or(|p| p.shape != self.shape) {
            let live: Vec<NodeId> = self
                .pass_tops()
                .into_iter()
                .flat_map(|top| self.preorder(top))
                .collect();
            let wants = |want: fn(&dyn Node) -> bool| -> Arc<[NodeId]> {
                live.iter()
                    .copied()
                    .filter(|id| {
                        self.scripts.contains_key(id)
                            || self.nodes[*id].node.as_deref().is_none_or(want)
                    })
                    .collect()
            };
            let process = wants(|n| n.wants_process());
            let physics = wants(|n| n.wants_physics_process());
            let bodies = wants(|n| {
                let any = n.as_any();
                any.is::<crate::TileMap>()
                    || any.is::<crate::ChunkedTileMap>()
                    || any.is::<crate::SurfaceLayer2D>()
                    || any.is::<crate::Matter2D>()
                    || any.is::<crate::CarvableSprite>()
                    || any.is::<crate::Grains2D>()
                    || any.is::<crate::library::physics::CollisionShape2D>()
                    || any.is::<crate::library::physics::Area2D>()
                    || any.is::<crate::library::physics::StaticBody2D>()
                    || any.is::<crate::library::physics::KinematicBody2D>()
                    || any.is::<crate::library::rigid::RigidBody2D>()
                    || any.is::<crate::library::rigid::HingeJoint2D>()
                    || any.is::<crate::library::rigid::WeldJoint2D>()
            });
            let only = |is: fn(&dyn std::any::Any) -> bool| -> Arc<[NodeId]> {
                (live.iter().copied())
                    .filter(|id| {
                        let node = self.nodes[*id].node.as_deref();
                        node.is_none_or(|n| is(n.as_any()))
                    })
                    .collect()
            };
            let nav_maps = only(|n| n.is::<crate::NavMap2D>());
            let nav_agents = only(|n| n.is::<crate::NavAgent2D>());
            self.passes = Some(PassLists {
                shape: self.shape,
                process,
                physics,
                bodies,
                nav_maps,
                nav_agents,
            });
        }
        self.passes.as_ref().expect("just made")
    }

    /// Top-down, tree order: persistent nodes first (ADR-059), then the
    /// scene. Each node sets the server's z first, then
    /// `draw`, its children, and `draw_after_children` (ADR-035). A node
    /// with `visible() == false` hides its whole subtree. `ctx.time()`
    /// reads this tree's [`time`](Self::time).
    pub fn draw(&self, ctx: &mut DrawContext) {
        ctx.set_time(self.time);
        ctx.set_wind(self.wind_field());
        let screen = ctx.camera();
        let mut parallax = None;
        let mut world = screen;
        let canvas = ctx.viewport();
        let size = Vec2::new(canvas.w, canvas.h);
        if let Some(camera) = self.world_camera(size) {
            let snap = self.seen_from.is_none() && self.view.is_some_and(|v| v.snap);
            // Where the camera is, for the parallax layers (A6): the
            // top-left of what it shows, snapped as it is.
            parallax = Some(ParallaxView {
                origin: camera.offset,
                zoom: camera.zoom,
                snap,
            });
            world = camera.then(screen);
            ctx.set_cameras(screen, world);
            ctx.render().set_camera(world);
        }
        let shown = {
            let r = ctx.render();
            r.visible_area().unwrap_or_else(|| r.viewport())
        };
        let walk = Walk {
            view: parallax,
            world: seen_through(world, shown),
            screen: seen_through(screen, shown),
        };
        // Every visible node, sorted by z (stable: tree order within a
        // z), each drawn in its own space (v0.3 U3).
        let mut items = self
            .draw_items
            .lock()
            .map(|mut kept| std::mem::take(&mut *kept))
            .unwrap_or_default();
        items.clear();
        for id in self.pass_tops() {
            self.collect_draws(
                id,
                Affine2::IDENTITY,
                0.0,
                (0, false, false),
                Blocks::default(),
                &walk,
                &mut items,
            );
        }
        for (seq, item) in items.iter_mut().enumerate() {
            item.seq = seq;
        }
        // Canvas layers first (the world is 0, U4), then z. A parallax
        // layer is one block at its own z, its nodes by theirs inside it
        // (A6); the rest keep tree order within a z.
        let order = |a: &DrawItem, b: &DrawItem| {
            a.layer
                .cmp(&b.layer)
                .then(a.band_z().total_cmp(&b.band_z()))
                .then(a.band_seq().cmp(&b.band_seq()))
                .then(a.look_key().0.total_cmp(&b.look_key().0))
                .then(a.look_key().1.cmp(&b.look_key().1))
                .then(a.look_side().cmp(&b.look_side()))
                .then(a.group_key().0.total_cmp(&b.group_key().0))
                .then(a.group_key().1.cmp(&b.group_key().1))
                .then(a.z.total_cmp(&b.z))
                .then(a.seq.cmp(&b.seq))
        };
        // Most trees are in order as walked (one layer, one z). When
        // not: no two items compare equal (`seq`), so the sort that
        // needs no second list gives the same order as a stable one.
        if !items.is_sorted_by(|a, b| order(a, b).is_le()) {
            items.sort_unstable_by(order);
        }
        // The space pushed now: draws in a row in one space share it.
        let mut pushed: Option<Affine2> = None;
        let mut in_screen = false;
        // The parallax layer being drawn, and whether its fog's layer is
        // open (A6).
        let mut band: Option<NodeId> = None;
        let mut fogged: Option<Band> = None;
        // The dissolve's look being drawn, whether it is on a layer, and
        // the look not to draw where there are no layers (ADR-158).
        let mut look: Option<(NodeId, usize)> = None;
        let mut laid: Option<Look> = None;
        let mut left_out: Option<(NodeId, usize)> = None;
        let pass = ctx.pass();
        let drawn = |item: &DrawItem| {
            self.get(item.id).is_some_and(|node| {
                pass == DrawPass::All || (item.screen || node.is_ui()) == (pass == DrawPass::Screen)
            })
        };
        // Layers the lights must not reach (ADR-129): once the last of
        // them before the first darkness is drawn, everything so far is
        // kept from that darkness's lights.
        let mut unlit_plan = items
            .iter()
            .position(|i| {
                matches!(i.kind, DrawKind::Node)
                    && drawn(i)
                    && self.get(i.id).and_then(|n| n.darkness()).is_some()
            })
            .and_then(|dark| {
                let last = items[..dark].iter().rposition(|i| i.unlit && drawn(i))?;
                Some((last + 1, dark))
            });
        for (index, item) in items.iter().enumerate() {
            let Some(node) = self.get(item.id) else {
                continue;
            };
            if !drawn(item) {
                continue;
            }
            let mut keep_out_lights =
                |ctx: &mut DrawContext, pushed: &mut Option<Affine2>, in_screen: bool| {
                    let Some((_, dark)) = unlit_plan.filter(|(after, _)| index >= *after) else {
                        return;
                    };
                    unlit_plan = None;
                    let Some(ambient) = self.get(items[dark].id).and_then(|n| n.darkness()) else {
                        return;
                    };
                    if pushed.take().is_some() {
                        ctx.render().pop_transform();
                    }
                    if in_screen {
                        ctx.leave_screen_space();
                    }
                    let (lights, shadows) = self.lights(&items, &items[dark], ctx);
                    ctx.render().draw_unlit(ambient, &lights, &shadows);
                    if in_screen {
                        ctx.enter_screen_space();
                    }
                };
            let item_band = item.band.map(|b| b.id);
            let item_look = item.look.map(|l| (l.id, l.side));
            // A look's layer closes before the fog's around it does.
            if item_look != look || item_band != band {
                if let Some(open) = laid.take() {
                    self.end_look(ctx, open);
                }
                look = None;
            }
            if item_band != band {
                if let Some(open) = fogged.take() {
                    end_fog(ctx, &open);
                }
                keep_out_lights(ctx, &mut pushed, in_screen);
                if let Some(b) = item.band.filter(|b| b.fog.is_some())
                    && ctx.render().begin_layer(shown)
                {
                    if ctx.render().blend() != ember_servers::BlendMode::Alpha {
                        ctx.render().set_blend(ember_servers::BlendMode::Alpha);
                    }
                    fogged = Some(b);
                }
                band = item_band;
            }
            if item_look != look {
                left_out = None;
                if let Some(open) = item.look {
                    let mut buf = [[0.0; 4]; ember_servers::shader::MAX_PARAMS];
                    let can = self.look_values(open, ctx.time(), &mut buf).is_some();
                    if can && ctx.render().begin_layer(shown) {
                        laid = Some(open);
                    } else if let Some(d) = self.get_as::<crate::Dissolve2D>(open.id) {
                        left_out = (open.side != d.nearer()).then_some((open.id, open.side));
                    }
                }
                look = item_look;
            }
            if item_look.is_some() && item_look == left_out {
                continue;
            }
            if laid.is_some() && ctx.render().blend() != ember_servers::BlendMode::Alpha {
                ctx.render().set_blend(ember_servers::BlendMode::Alpha);
            }
            keep_out_lights(ctx, &mut pushed, in_screen);
            if item.screen != in_screen {
                if pushed.take().is_some() {
                    ctx.render().pop_transform();
                }
                if item.screen {
                    ctx.enter_screen_space();
                } else {
                    ctx.leave_screen_space();
                }
                in_screen = item.screen;
            }
            // UI drawing is timed apart when profiling (v0.4 D3).
            let ui_start = match self.profiler.is_on() && node.is_ui() {
                true => ember_core::perf::now(),
                false => None,
            };
            let wanted = (item.space != Affine2::IDENTITY).then_some(item.space);
            if wanted != pushed {
                if pushed.is_some() {
                    ctx.render().pop_transform();
                }
                if let Some(space) = wanted {
                    ctx.render().push_transform(space);
                }
                pushed = wanted;
            }
            match item.kind {
                DrawKind::Node => {
                    if let Some(ambient) = node.darkness() {
                        // Lights stand in the world, not in this node.
                        if pushed.take().is_some() {
                            ctx.render().pop_transform();
                        }
                        let (lights, shadows) = self.lights(&items, item, ctx);
                        ctx.render().draw_lights(ambient, &lights, &shadows);
                    }
                    ctx.render().set_z(item.z);
                    draw_shaded(ctx, node, item.space);
                    self.draw_script(item.id, node, ctx);
                }
                DrawKind::After => {
                    ctx.render().set_z(item.z);
                    set_blend(ctx, node);
                    node.draw_after_children(ctx);
                }
                DrawKind::Subtree => self.draw_subtree(item.id, item.z, ctx),
            }
            // The clock only when this draw is timed: `Option::and` read
            // it for every item of every frame (v0.5 Q13, ADR-133).
            if let (Some(start), Some(end)) =
                (ui_start, ui_start.and_then(|_| ember_core::perf::now()))
            {
                self.profiler.add_ui_draw(end - start);
            }
        }
        if let Some(open) = laid.take() {
            self.end_look(ctx, open);
        }
        if let Some(open) = fogged.take() {
            end_fog(ctx, &open);
        }
        if ctx.render().blend() != ember_servers::BlendMode::Alpha {
            ctx.render().set_blend(ember_servers::BlendMode::Alpha);
        }
        if pushed.is_some() {
            ctx.render().pop_transform();
        }
        if in_screen {
            ctx.leave_screen_space();
        }
        if self.view.is_some() {
            ctx.render().set_camera(screen);
            ctx.clear_cameras();
        }
        // Kept for the next frame, unless the tree shrank a lot.
        if items.capacity() > items.len() * 4 + 1024 {
            items.shrink_to(items.len() * 2);
        }
        if let Ok(mut kept) = self.draw_items.lock() {
            *kept = items;
        }
    }

    /// The shader's values for one look of the dissolve `look`, in
    /// `buf`, and how many; `None` when it cannot draw (no material, a
    /// shader that is no dissolve).
    fn look_values<'a>(
        &self,
        look: Look,
        time: f64,
        buf: &'a mut [[f32; 4]; ember_servers::shader::MAX_PARAMS],
    ) -> Option<ember_servers::Material<'a>> {
        let node = self.get_as::<crate::Dissolve2D>(look.id)?;
        let m = crate::Node::material(node)?;
        let code = m.code()?;
        let at = |name| code.params.iter().position(|p| p.name == name);
        let (progress, inverse) = (at("progress")?, at("inverse")?);
        let resolved = m.resolve(time, buf)?;
        let (shader, time, n) = (resolved.shader, resolved.time, resolved.values.len());
        buf[progress] = [node.progress, 0.0, 0.0, 0.0];
        buf[inverse] = [look.side as f32, 0.0, 0.0, 0.0];
        Some(ember_servers::Material {
            shader,
            values: &buf[..n],
            time,
        })
    }

    /// Lay a look's layer through its dissolve's shader.
    fn end_look(&self, ctx: &mut DrawContext, look: Look) {
        let mut buf = [[0.0; 4]; ember_servers::shader::MAX_PARAMS];
        if ctx.render().blend() != ember_servers::BlendMode::Alpha {
            ctx.render().set_blend(ember_servers::BlendMode::Alpha);
        }
        if let Some(material) = self.look_values(look, ctx.time(), &mut buf) {
            ctx.render().end_layer(&material);
        }
    }

    /// The lights on the same canvas as `dark`, a darkness drawn there,
    /// and what casts each one's shadows there (ADR-101): nothing for a
    /// light without `shadows`, when they are all off, or on a renderer
    /// that cannot draw them.
    fn lights(
        &self,
        items: &[DrawItem],
        dark: &DrawItem,
        ctx: &mut DrawContext,
    ) -> (Vec<ember_servers::Light>, Vec<ember_servers::Outlines>) {
        let here = |i: &&DrawItem| {
            matches!(i.kind, DrawKind::Node) && (i.layer, i.screen) == (dark.layer, dark.screen)
        };
        let mut lights = Vec::new();
        for i in items.iter().filter(here) {
            if let Some(node) = self.get(i.id) {
                node.lights(i.space, &mut lights);
            }
        }
        let shaded = !self.shadows_off
            && lights.iter().any(|l| l.shadows)
            && ctx.render().supports(ember_servers::RenderFeature::Shadows);
        if !shaded {
            return (lights, Vec::new());
        }
        let casters: Vec<(&dyn Node, Affine2)> = items
            .iter()
            .filter(here)
            .filter_map(|i| self.get(i.id).map(|n| (n, i.space)))
            .filter(|(n, _)| n.casts_shadow())
            .collect();
        let shadows = lights
            .iter()
            .map(|light| {
                let mut out = ember_servers::Outlines::new();
                if light.shadows {
                    for (node, space) in &casters {
                        node.occluders(*space, light, &mut out);
                    }
                }
                out
            })
            .collect();
        (lights, shadows)
    }

    /// The `z` the tree draws `id` at: its own plus its ancestors', from
    /// the top or from its canvas layer down. What is drawn inside a
    /// node that brackets its subtree (a UI control) is at that node's.
    pub fn global_z(&self, id: NodeId) -> f32 {
        let mut z = 0.0;
        let mut cur = Some(id);
        while let Some(n) = cur {
            if let Some(node) = self.get(n) {
                if node.draws_with_children() {
                    z = 0.0;
                }
                z += node.z();
                if node.canvas_layer().is_some() {
                    break;
                }
            }
            cur = self.parent(n);
        }
        z
    }

    /// The map from `id`'s local space to the tree's (world) space: the
    /// product of the transforms on the path from the top down (ADR-064).
    /// Nodes without a transform add nothing. Identity for an unknown id.
    pub fn global_transform(&self, id: NodeId) -> Affine2 {
        let mut global = Affine2::IDENTITY;
        let mut cur = Some(id);
        while let Some(n) = cur {
            let node = self.get(n);
            let out = || self.nodes.get(n).and_then(|s| s.out_transform.as_ref());
            if let Some(t) = node.and_then(|node| node.transform()).or_else(out) {
                global = t.to_affine() * global;
            }
            // A canvas layer is a screen space of its own (U4).
            if node.is_some_and(|node| node.canvas_layer().is_some()) {
                break;
            }
            cur = self.parent(n);
        }
        global
    }

    /// Where the running (checked out) node `id` is now: it may have
    /// moved since its callback began. Script hosts call it before they
    /// ask for a place in the world.
    #[doc(hidden)]
    pub fn note_place(&mut self, id: NodeId, place: Option<ember_core::math::Transform2D>) {
        if let Some(slot) = self.nodes.get_mut(id).filter(|s| s.node.is_none()) {
            slot.out_transform = place;
        }
    }

    /// The world point of `id`'s local origin.
    pub fn global_position(&self, id: NodeId) -> Vec2 {
        self.global_transform(id).translation
    }

    /// The map from `id`'s parent space to world space: what a node's
    /// own `position` is relative to.
    pub fn parent_transform(&self, id: NodeId) -> Affine2 {
        self.parent(id)
            .map_or(Affine2::IDENTITY, |p| self.global_transform(p))
    }

    /// Apply queued structural changes, then call `ready` bottom-up on
    /// every newly reachable node. Repeats until nothing is pending.
    pub fn flush(&mut self, servers: &mut Servers) {
        for sound in std::mem::take(&mut self.orphan_sounds) {
            servers.audio.stop(sound);
        }
        for texture in std::mem::take(&mut self.orphan_textures) {
            servers.rendering.destroy_texture(texture);
        }
        for shader in std::mem::take(&mut self.orphan_shaders) {
            servers.rendering.destroy_shader(shader);
        }
        let freed = std::mem::take(&mut self.freed_scripts);
        if let Some(host) = servers.scripts {
            for instance in freed {
                host.free(instance);
            }
        }
        let mut rounds = 0;
        loop {
            self.apply_pending();
            self.signals.tick();
            if !self.deferred_emits.is_empty() {
                self.run_deferred_emits(servers);
            } else if self.needs_ready {
                self.needs_ready = false;
                self.ready_pass(servers);
            } else {
                break;
            }
            rounds += 1;
            // A script's mistake is reported, never a crash.
            if rounds >= MAX_FLUSH_ROUNDS && servers.scripts.is_some() {
                self.pending.clear();
                self.deferred_emits.clear();
                self.needs_ready = false;
                let message = "nodes never stopped spawning or emitting: does a `ready` spawn \
                               its own scene?";
                ember_core::log_error!("⚠️  script error: {message}");
                self.script_errors.push(message.into());
                break;
            }
            assert!(
                rounds < MAX_FLUSH_ROUNDS,
                "ready/spawn cascade never settled"
            );
        }
    }

    // --- Crate-internal: deferred commands ---

    pub(crate) fn spawn(&mut self, node: Box<dyn Node>, parent: Option<NodeId>) -> NodeId {
        let id = self.nodes.insert(NodeSlot {
            node: Some(node),
            parent: None,
            children: Vec::new(),
            ready: false,
            pending: true,
            groups: Vec::new(),
            sounds: Vec::new(),
            out_name: None,
            out_transform: None,
            touched: false,
        });
        self.pending.push(DeferredCmd::Activate(id));
        if let Some(parent) = parent {
            self.pending.push(DeferredCmd::Attach { child: id, parent });
        }
        id
    }

    pub(crate) fn despawn(&mut self, id: NodeId) {
        self.pending.push(DeferredCmd::Despawn(id));
    }

    pub(crate) fn make_persistent_deferred(&mut self, id: NodeId) {
        self.pending.push(DeferredCmd::MakePersistent(id));
    }

    // --- Internals ---

    fn leave_index(&mut self, group: &str, id: NodeId) {
        if let Some(members) = self.groups.get_mut(group) {
            members.retain(|m| *m != id);
            if members.is_empty() {
                self.groups.remove(group);
            }
        }
    }

    fn apply_pending(&mut self) {
        for cmd in std::mem::take(&mut self.pending) {
            match cmd {
                DeferredCmd::Activate(id) => {
                    if let Some(slot) = self.nodes.get_mut(id) {
                        slot.pending = false;
                        self.shape += 1;
                        self.needs_ready = true;
                    }
                }
                // A queued attach whose target vanished or became invalid
                // is dropped; the spawned node stays a floating node.
                DeferredCmd::Attach { child, parent } => {
                    let _ = self.attach(child, parent);
                }
                DeferredCmd::Despawn(id) => {
                    self.remove(id);
                }
                // Dropped on error, like a stale attach.
                DeferredCmd::MakePersistent(id) => {
                    let _ = self.make_persistent(id);
                }
            }
        }
    }

    /// FIFO. Emits queued by these emits wait for the next round.
    fn run_deferred_emits(&mut self, servers: &mut Servers) {
        let emits = std::mem::take(&mut self.deferred_emits);
        let mut ctx = NodeContext::new(self, servers, NodeId::default(), 0.0);
        for emit in emits {
            emit(&mut ctx);
        }
    }

    /// The tops a pass walks, in order: persistent nodes, then the root.
    fn pass_tops(&self) -> Vec<NodeId> {
        self.persistent.iter().copied().chain(self.root).collect()
    }

    fn ready_pass(&mut self, servers: &mut Servers) {
        let order: Vec<NodeId> = self
            .pass_tops()
            .into_iter()
            .flat_map(|top| self.postorder(top))
            .collect();
        for id in order {
            let due = self.nodes.get(id).is_some_and(|s| !s.ready && !s.pending);
            if !due {
                continue;
            }
            self.nodes[id].ready = true;
            let hook = Some(crate::script::Callback::Ready);
            self.with_node(id, servers, 0.0, hook, |node, ctx| node.ready(ctx));
        }
    }

    fn run_pass(
        &mut self,
        servers: &mut Servers,
        delta: f32,
        hook: Option<crate::script::Callback>,
        mut call: impl FnMut(&mut dyn Node, &mut NodeContext),
    ) {
        let physics = matches!(hook, Some(crate::script::Callback::PhysicsProcess(_)));
        let lists = self.pass_lists();
        let order = if physics {
            Arc::clone(&lists.physics)
        } else {
            Arc::clone(&lists.process)
        };
        // Who runs is settled before the first runs, as a pause or a
        // process mode set during the pass waits for the next one.
        let order: Vec<NodeId> = order
            .iter()
            .copied()
            .filter(|&id| self.processes(id))
            .collect();
        for id in order {
            self.with_node(id, servers, delta, hook, &mut call);
        }
    }

    // --- Pause and time scale (v0.3 U3) ---

    /// Pause or resume: while paused, `process` and `physics_process`
    /// run only the nodes whose [`ProcessMode`] comes out `Always` (and
    /// none under a `Disabled` node, paused or not);
    /// bodies and areas stand still. `ready`, `draw` and scene changes
    /// go on.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Multiply every pass's `dt` by `scale` (0 freezes time, 0.5 is
    /// slow motion); a negative or non-finite scale is taken as 0. The
    /// tree's clock (`time`) follows.
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = TimeScale(if scale.is_finite() {
            scale.max(0.0)
        } else {
            0.0
        });
    }

    pub fn time_scale(&self) -> f32 {
        self.time_scale.0
    }

    /// The running pass's step in real seconds, before the time scale
    /// (v0.5 E1): `process`'s frame time, or `physics_process`'s fixed
    /// step. With a time scale of 0 (a hit-stop) it still moves.
    pub fn real_delta(&self) -> f32 {
        self.real_delta
    }

    /// Seconds of real time processed since the tree started, the time
    /// scale aside (v0.5 E1).
    pub fn real_time(&self) -> f64 {
        self.real_time
    }

    /// The scene file the running scene was loaded from (`None`: built in
    /// code, or not known). Set by a change to a path and by the runner
    /// for the first scene (v0.5 E1).
    pub fn scene_path(&self) -> Option<&str> {
        self.scene_path.as_deref()
    }

    pub fn set_scene_path(&mut self, path: Option<String>) {
        self.scene_path = path;
    }

    /// Ask the UI to focus the control `id` (`None`: drop the focus), as
    /// a click would (v0.5 E1). The `UiRoot` above it takes the request
    /// in its next `process`.
    pub fn request_ui_focus(&mut self, id: Option<NodeId>) {
        self.ui_focus = Some(id);
    }

    /// The UI focus a script asked for, not taken yet.
    pub fn ui_focus_request(&self) -> Option<Option<NodeId>> {
        self.ui_focus
    }

    /// Take the UI focus request (the `UiRoot` that acts on it).
    pub fn take_ui_focus_request(&mut self) -> Option<Option<NodeId>> {
        self.ui_focus.take()
    }

    /// True if `node` is `ancestor` or under it.
    pub fn is_within(&self, node: NodeId, ancestor: NodeId) -> bool {
        self.is_ancestor(ancestor, node)
    }

    /// Turn every light's shadows off (`false`) or back on (v0.4 L3,
    /// ADR-101): for a game's settings, or a slow machine. A light still
    /// casts them only if its own `shadows` are on. Kept through scene
    /// changes.
    pub fn set_shadows(&mut self, on: bool) {
        self.shadows_off = !on;
    }

    /// Whether lights may cast shadows (`true` unless turned off).
    pub fn shadows(&self) -> bool {
        !self.shadows_off
    }

    /// `id`'s own process mode (`Inherit` unless set).
    pub fn set_process_mode(&mut self, id: NodeId, mode: ProcessMode) {
        if mode == ProcessMode::Inherit {
            self.process_modes.remove(&id);
        } else if self.nodes.contains_key(id) {
            self.process_modes.insert(id, mode);
        }
    }

    pub fn process_mode(&self, id: NodeId) -> ProcessMode {
        self.process_modes.get(&id).copied().unwrap_or_default()
    }

    /// Whether `id` runs while paused: the first mode that is not
    /// `Inherit` on the way up, `Pausable` at the top. Never under a
    /// `Disabled` node.
    pub fn runs_while_paused(&self, id: NodeId) -> bool {
        if self.is_process_disabled(id) {
            return false;
        }
        let mut cur = Some(id);
        while let Some(n) = cur {
            match self.process_mode(n) {
                ProcessMode::Always => return true,
                ProcessMode::Pausable | ProcessMode::Disabled => return false,
                ProcessMode::Inherit => cur = self.parent(n),
            }
        }
        false
    }

    /// `id` or a node above it is `Disabled`: it does not process.
    pub fn is_process_disabled(&self, id: NodeId) -> bool {
        if !self
            .process_modes
            .values()
            .any(|m| *m == ProcessMode::Disabled)
        {
            return false;
        }
        let mut cur = Some(id);
        while let Some(n) = cur {
            if self.process_mode(n) == ProcessMode::Disabled {
                return true;
            }
            cur = self.parent(n);
        }
        false
    }

    /// Whether `id`'s `process` and `physics_process` run this pass: not
    /// disabled, and the tree is not paused or it runs while paused.
    pub fn processes(&self, id: NodeId) -> bool {
        if self.paused {
            self.runs_while_paused(id)
        } else {
            !self.is_process_disabled(id)
        }
    }

    /// Check `id`'s node out of its slot, run `call` with a context, then
    /// the node's script for `hook` (ADR-068), and put it back. A node
    /// removed during its own callback is finalized.
    fn with_node(
        &mut self,
        id: NodeId,
        servers: &mut Servers,
        delta: f32,
        hook: Option<crate::script::Callback>,
        mut call: impl FnMut(&mut dyn Node, &mut NodeContext),
    ) {
        let Some(slot) = self.nodes.get_mut(id) else {
            return;
        };
        if slot.pending {
            return;
        }
        let Some(mut node) = slot.node.take() else {
            return;
        };
        // Its name into the slot's own buffer, kept between callbacks:
        // read only while the node is out.
        let name = slot.out_name.get_or_insert_with(String::new);
        name.clear();
        name.push_str(node.name());
        slot.out_transform = node.transform().copied();
        // The script's instance, made on its first callback. A fresh one
        // gets `ready` first, whatever the callback.
        let (instance, fresh) = match hook {
            Some(_) => self.script_instance(id, servers),
            None => (None, false),
        };
        // Profiling (v0.4 D3): UI nodes' own work, and the script's time
        // by its file.
        let profiling = self.profiler.is_on();
        let ui = profiling && node.is_ui();
        let path = match (profiling, instance) {
            (true, Some(_)) => self.scripts.get(&id).map(|s| s.path.clone()),
            _ => None,
        };
        let mut error = None;
        {
            let mut ctx = NodeContext::new(self, servers, id, delta);
            let start = if ui { ember_core::perf::now() } else { None };
            call(node.as_mut(), &mut ctx);
            // The clock only when this call is timed (as in `draw`).
            if let (Some(start), Some(end)) = (start, start.and_then(|_| ember_core::perf::now())) {
                ctx.tree().profiler.add_ui(end - start);
            }
            if let (Some(instance), Some(hook), Some(host)) = (instance, hook, ctx.scripts()) {
                let mut run = |cb| {
                    let timed = path.is_some() && ctx.tree().profiler.script_begin();
                    let result = host.call(instance, cb, node.as_mut(), &mut ctx);
                    if let (true, Some(path)) = (timed, &path) {
                        ctx.tree().profiler.script_end(path);
                    }
                    result
                };
                let ready = match (fresh, hook) {
                    (true, crate::script::Callback::Ready) | (false, _) => Ok(()),
                    (true, _) => run(crate::script::Callback::Ready),
                };
                error = ready.and_then(|()| run(hook)).err();
            }
        }
        if let Some(message) = error {
            self.script_failed(id, message);
        }
        match self.nodes.get_mut(id) {
            Some(slot) => {
                slot.node = Some(node);
                slot.out_transform = None;
            }
            None => node.finalize(),
        }
    }

    /// `id`'s live script instance, made now if it has none yet (`true`
    /// then). `None` without a host, a script, or for a failed one.
    fn script_instance(&mut self, id: NodeId, servers: &Servers) -> (Option<u64>, bool) {
        let Some(host) = servers.scripts else {
            return (None, false);
        };
        let Some(script) = self.scripts.get_mut(&id) else {
            return (None, false);
        };
        if script.failed() {
            return (None, false);
        }
        if let Some(instance) = script.instance() {
            return (Some(instance), false);
        }
        match host.instantiate(&script.path, id, &script.overrides) {
            Ok(instance) => {
                script.set_instance(Some(instance));
                (Some(instance), true)
            }
            Err(message) => {
                self.script_failed(id, message);
                (None, false)
            }
        }
    }

    /// `id`'s live script instance, without making one: `None` before
    /// its first callback, without a script, or for a failed one.
    pub(crate) fn live_instance(&self, id: NodeId) -> Option<u64> {
        self.scripts
            .get(&id)
            .filter(|s| !s.failed())
            .and_then(|s| s.instance())
    }

    /// Take `id`'s node out of its slot, outside a pass (a script method
    /// run by a signal). `None` if it is not live or already checked out.
    pub(crate) fn check_out(&mut self, id: NodeId) -> Option<Box<dyn Node>> {
        let slot = self.nodes.get_mut(id)?;
        if slot.pending {
            return None;
        }
        let node = slot.node.take()?;
        // Its name into the slot's own buffer, kept between callbacks:
        // read only while the node is out.
        let name = slot.out_name.get_or_insert_with(String::new);
        name.clear();
        name.push_str(node.name());
        slot.out_transform = node.transform().copied();
        Some(node)
    }

    /// Put back a node [`check_out`](Self::check_out) took; a node
    /// removed meanwhile is finalized.
    pub(crate) fn check_in(&mut self, id: NodeId, mut node: Box<dyn Node>) {
        match self.nodes.get_mut(id) {
            Some(slot) => {
                slot.node = Some(node);
                slot.out_transform = None;
            }
            None => node.finalize(),
        }
    }

    /// Stop `id`'s script and report `message` once.
    pub(crate) fn script_failed(&mut self, id: NodeId, message: String) {
        if let Some(script) = self.scripts.get_mut(&id) {
            script.fail();
        }
        // A debugger's Stop ends the script: not a mistake to report.
        if !message.ends_with("stopped by the debugger") {
            ember_core::log_error!("⚠️  script error: {message}");
        }
        self.script_errors.push(message);
    }

    /// The draws of `id`'s visible subtree, in tree order: `space` maps
    /// the parent's space to the tree's top. A node that
    /// [`draws_with_children`](Node::draws_with_children) is one item.
    /// `canvas` is the layer and whether it is in screen space (a
    /// `CanvasLayer` above, U4); `band` the parallax layer it is in (A6).
    #[allow(clippy::too_many_arguments)]
    fn collect_draws(
        &self,
        id: NodeId,
        space: Affine2,
        base_z: f32,
        canvas: (i32, bool, bool),
        blocks: Blocks,
        walk: &Walk,
        out: &mut Vec<DrawItem>,
    ) {
        let Some(node) = self.get(id) else { return };
        if !node.visible() {
            return;
        }
        let unlit = canvas.2 || node.unlit();
        let canvas = (canvas.0, canvas.1);
        // A canvas layer starts over: its own layer, screen space, none
        // of its ancestors' transforms.
        let (space, base_z, (layer, screen)) = match node.canvas_layer() {
            Some(l) => (Affine2::IDENTITY, 0.0, (l, true)),
            None => (space, base_z, canvas),
        };
        let z = base_z + node.z();
        let Blocks { band, group, look } = blocks;
        // A canvas layer under a dissolve is not part of its looks.
        let look = look.filter(|_| node.canvas_layer().is_none());
        // A group starts here, unless this is inside one already. A
        // canvas layer under a group is its own again.
        let group = match node.canvas_layer() {
            Some(_) => None,
            None => group,
        };
        let group = group.or_else(|| node.draws_as_group().then_some((z, out.len())));
        let item = |space, kind, band| DrawItem {
            z,
            layer,
            screen,
            id,
            space,
            kind,
            band,
            unlit,
            seq: 0,
            group,
            look,
        };
        if node.draws_with_children() {
            out.push(item(space, DrawKind::Subtree, band));
            return;
        }
        let own = match node.transform() {
            Some(t) if !t.is_identity() => space * t.to_affine(),
            _ => space,
        };
        // A parallax layer (A6): shifted by the camera at its factor, in
        // the top space, and a band of its own unless it is in one.
        let parallax = node.parallax();
        let (own, band) = match parallax {
            Some(p) => {
                let shift = p.shift(walk.view.as_ref(), screen);
                let own = match shift == Vec2::ZERO {
                    true => own,
                    false => Affine2::from_translation(shift) * own,
                };
                let band = band.or(Some(Band {
                    z,
                    seq: out.len(),
                    id,
                    fog: p.fog(),
                }));
                (own, band)
            }
            None => (own, band),
        };
        out.push(item(own, DrawKind::Node, band));
        // Its children once, or once per copy of a repeated layer.
        let ((x0, x1), (y0, y1)) = match parallax {
            Some(p) if p.repeat.x > 0.0 || p.repeat.y > 0.0 => {
                let visible = if screen { walk.screen } else { walk.world };
                rect_in_space(visible, own).map_or(((0, 0), (0, 0)), |r| p.copies(r))
            }
            _ => ((0, 0), (0, 0)),
        };
        let repeat = parallax.map_or(Vec2::ZERO, |p| p.repeat);
        // A dissolve's first two children are its looks (ADR-158): one
        // of them alone at either end, both in between.
        let dissolve = node.as_any().downcast_ref::<crate::Dissolve2D>().map(|d| {
            let only = match d.progress {
                p if p <= 0.0 => Some(0),
                p if p >= 1.0 => Some(1),
                // Inside another's look: no blend, the nearer one.
                _ => look.is_some().then(|| d.nearer()),
            };
            // In a group, its looks stay with the group.
            let (z, seq) = group.unwrap_or((z, out.len()));
            (only, z, seq)
        });
        for ky in y0..=y1 {
            for kx in x0..=x1 {
                let copy = match (kx, ky) {
                    (0, 0) => own,
                    _ => own * Affine2::from_translation(Vec2::new(kx as f32, ky as f32) * repeat),
                };
                for (index, child) in self.children(id).iter().enumerate() {
                    let look = match dissolve {
                        Some((Some(only), ..)) if index < 2 && index != only => continue,
                        Some((None, z, seq)) if index < 2 => Some(Look {
                            id,
                            side: index,
                            z,
                            seq,
                        }),
                        _ => look,
                    };
                    self.collect_draws(
                        *child,
                        copy,
                        z,
                        (layer, screen, unlit),
                        Blocks { band, group, look },
                        walk,
                        out,
                    );
                }
            }
        }
        out.push(item(own, DrawKind::After, band));
    }

    fn draw_subtree(&self, id: NodeId, z: f32, ctx: &mut DrawContext) {
        let Some(node) = self.get(id) else { return };
        if !node.visible() {
            return;
        }
        // A node with a transform draws itself and its subtree in its
        // own space (ADR-064); others pass their parent's through.
        let pushed = match node.transform() {
            Some(t) if !t.is_identity() => {
                ctx.render().push_transform(t.to_affine());
                true
            }
            _ => false,
        };
        ctx.render().set_z(z);
        set_blend(ctx, node);
        node.draw(ctx);
        self.draw_script(id, node, ctx);
        let children = self.children(id);
        for child in children {
            let child_z = self.get(*child).map_or(0.0, |c| c.z());
            self.draw_subtree(*child, z + child_z, ctx);
        }
        if !children.is_empty() {
            ctx.render().set_z(z);
        }
        set_blend(ctx, node);
        node.draw_after_children(ctx);
        if pushed {
            ctx.render().pop_transform();
        }
    }

    /// True if `ancestor` is `node` or one of its ancestors.
    fn is_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = self.parent(id);
        }
        false
    }

    fn preorder(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if self.nodes.contains_key(id) {
            let mut stack = vec![id];
            while let Some(n) = stack.pop() {
                out.push(n);
                stack.extend(self.children(n).iter().rev().copied());
            }
        }
        out
    }

    fn postorder(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if self.nodes.contains_key(id) {
            self.postorder_into(id, &mut out);
        }
        out
    }

    fn postorder_into(&self, id: NodeId, out: &mut Vec<NodeId>) {
        for child in self.children(id) {
            self.postorder_into(*child, out);
        }
        out.push(id);
    }
}

/// One draw of the sorted pass ([`NodeTree::draw`]).
struct DrawItem {
    z: f32,
    /// The canvas layer (0: the world) and whether it is screen space.
    layer: i32,
    screen: bool,
    id: NodeId,
    /// The node's space (or, for `Subtree`, its parent's) from the top.
    space: Affine2,
    kind: DrawKind,
    /// The parallax layer it is drawn in, if any (A6).
    band: Option<Band>,
    /// In a subtree the lights must not reach (`lit` off, ADR-129).
    unlit: bool,
    /// Its place in tree order, before sorting.
    seq: usize,
    /// The group it is drawn in, if any: the `z` and the place in tree
    /// order of the outermost node that draws as a group.
    group: Option<(f32, usize)>,
    /// The dissolve's look it is drawn in, if any (ADR-158).
    look: Option<Look>,
}

/// What the nodes above a node make it part of, as the draws are
/// collected.
#[derive(Debug, Clone, Copy, Default)]
struct Blocks {
    band: Option<Band>,
    group: Option<(f32, usize)>,
    look: Option<Look>,
}

/// One of a `Dissolve2D`'s two looks: its subtree is drawn as one block.
#[derive(Debug, Clone, Copy)]
struct Look {
    id: NodeId,
    /// 0 the look that leaves, 1 the one that comes.
    side: usize,
    /// Where the dissolve sorts.
    z: f32,
    seq: usize,
}

impl DrawItem {
    /// The `z` it sorts by first: its parallax layer's, its group's, or
    /// its own.
    fn band_z(&self) -> f32 {
        self.band.map_or(self.look_key().0, |b| b.z)
    }

    /// What keeps a parallax layer's or a group's draws together: its
    /// place in tree order, or the item's own.
    fn band_seq(&self) -> usize {
        self.band.map_or(self.look_key().1, |b| b.seq)
    }

    /// What keeps a dissolve's draws together: its `z` and place, else
    /// the item's group's.
    fn look_key(&self) -> (f32, usize) {
        self.look.map_or(self.group_key(), |l| (l.z, l.seq))
    }

    /// The leaving look before the coming one.
    fn look_side(&self) -> usize {
        self.look.map_or(0, |l| l.side)
    }

    /// The `z` and place its group sorts by, or its own.
    fn group_key(&self) -> (f32, usize) {
        self.group.unwrap_or((self.z, self.seq))
    }
}

/// A parallax layer its subtree is drawn in as one block (A6): the
/// outermost one when they nest.
#[derive(Debug, Clone, Copy)]
struct Band {
    z: f32,
    /// The layer's own draw's place in tree order.
    seq: usize,
    id: NodeId,
    fog: Option<(ember_core::Color, f32)>,
}

/// What the parallax layers need while the draws are collected: where
/// the camera is (`None` without a `Camera2D`), and the rects the
/// canvas shows, in world units and in screen units.
struct Walk {
    view: Option<ParallaxView>,
    world: ember_core::math::Rect,
    screen: ember_core::math::Rect,
}

/// The rect of the space `camera` maps to the screen that `shown` (a
/// screen rect) shows.
fn seen_through(
    camera: ember_servers::Camera2d,
    shown: ember_core::math::Rect,
) -> ember_core::math::Rect {
    let a = camera.screen_to_world(Vec2::new(shown.x, shown.y));
    let b = camera.screen_to_world(Vec2::new(shown.x + shown.w, shown.y + shown.h));
    ember_core::math::Rect::new(
        a.x.min(b.x),
        a.y.min(b.y),
        (b.x - a.x).abs(),
        (b.y - a.y).abs(),
    )
}

/// Close the layer a fogged parallax layer was drawn on, laying it down
/// through the built-in `flash` shader: every colour mixed toward the
/// fog's by its amount (A6, ADR-114).
fn end_fog(ctx: &mut DrawContext, band: &Band) {
    let Some((color, amount)) = band.fog else {
        return;
    };
    // `flash`'s parameters, in order: `color`, `amount`.
    let values = [
        [color.r, color.g, color.b, color.a],
        [amount, 0.0, 0.0, 0.0],
    ];
    let material = ember_servers::Material {
        shader: ember_servers::ShaderRef::Builtin(ember_servers::Builtin::Flash),
        values: &values,
        time: ctx.time() as f32,
    };
    if ctx.render().blend() != ember_servers::BlendMode::Alpha {
        ctx.render().set_blend(ember_servers::BlendMode::Alpha);
    }
    ctx.render().end_layer(&material);
}

/// Draw `node`, through its material when the tree does that (v0.4
/// L2): on a layer laid through the shader, or as a screen effect. A
/// material that cannot draw (none, a broken file, a backend without
/// layers) leaves the plain draw. `space` maps the node's own space to
/// the camera's.
fn draw_shaded(ctx: &mut DrawContext, node: &dyn Node, space: Affine2) {
    use crate::material::Shading;
    let shaded = node
        .material()
        .filter(|m| !matches!(m.shading, Shading::Own) && !m.name.is_empty());
    let Some(m) = shaded else {
        set_blend(ctx, node);
        node.draw(ctx);
        return;
    };
    let mut buf = [[0.0; 4]; ember_servers::shader::MAX_PARAMS];
    let time = ctx.time();
    // The wind where it is (v0.5 W1): a screen pass reads the middle of
    // the view's.
    let wind = match m.shading {
        Shading::Screen if !ctx.wind().is_calm() => {
            let v = ctx.viewport();
            let middle = ctx.screen_to_world(Vec2::new(v.x + v.w / 2.0, v.y + v.h / 2.0));
            ctx.wind_at(middle)
        }
        _ => ctx.wind_here(),
    };
    let Some(material) = m.resolve_in_wind(time, wind, &mut buf) else {
        set_blend(ctx, node);
        node.draw(ctx);
        return;
    };
    let view = {
        let r = ctx.render();
        r.visible_area().unwrap_or_else(|| r.viewport())
    };
    match m.shading {
        Shading::Screen => {
            set_blend(ctx, node);
            ctx.render().draw_screen_material(view, &material);
        }
        Shading::Layer(local) => {
            let area = match local {
                Some(rect) => screen_box(ctx.render().camera(), space, rect),
                None => view,
            };
            if ctx.render().begin_layer(area) {
                if ctx.render().blend() != ember_servers::BlendMode::Alpha {
                    ctx.render().set_blend(ember_servers::BlendMode::Alpha);
                }
                node.draw(ctx);
                set_blend(ctx, node);
                ctx.render().end_layer(&material);
            } else {
                set_blend(ctx, node);
                node.draw(ctx);
            }
        }
        Shading::Own => unreachable!("filtered above"),
    }
}

/// The screen box around `rect` (a node's own space), through `space`
/// and the camera.
fn screen_box(
    camera: ember_servers::Camera2d,
    space: Affine2,
    rect: ember_core::math::Rect,
) -> ember_core::math::Rect {
    let corners = [
        Vec2::new(rect.x, rect.y),
        Vec2::new(rect.x + rect.w, rect.y),
        Vec2::new(rect.x, rect.y + rect.h),
        Vec2::new(rect.x + rect.w, rect.y + rect.h),
    ]
    .map(|p| camera.world_to_screen(space.transform_point2(p)));
    let (mut lo, mut hi) = (corners[0], corners[0]);
    for c in &corners[1..] {
        lo = lo.min(*c);
        hi = hi.max(*c);
    }
    ember_core::math::Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y)
}

/// Draw `node` the way it blends; nothing is said when it already is so.
fn set_blend(ctx: &mut DrawContext, node: &dyn Node) {
    let blend = node.blend();
    if ctx.render().blend() != blend {
        ctx.render().set_blend(blend);
    }
}

enum DrawKind {
    /// `draw`.
    Node,
    /// `draw_after_children`.
    After,
    /// The whole subtree in tree order (`draws_with_children`).
    Subtree,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Dummy;

    #[test]
    fn attach_rejects_cycles_and_double_parents() {
        let mut t = NodeTree::new();
        let a = t.insert(Dummy::named("a"));
        let b = t.insert(Dummy::named("b"));
        let c = t.insert(Dummy::named("c"));
        t.attach(b, a).unwrap();
        t.attach(c, b).unwrap();
        assert_eq!(
            t.attach(a, c),
            Err(SceneError::Cycle {
                child: a,
                parent: c
            })
        );
        assert_eq!(t.attach(a, a), Err(SceneError::SelfParent(a)));
        assert_eq!(t.attach(c, a), Err(SceneError::AlreadyAttached(c)));
    }

    #[test]
    fn find_resolves_relative_paths() {
        let mut t = NodeTree::new();
        let root = t.insert(Dummy::named("root"));
        let a = t.insert(Dummy::named("a"));
        let b = t.insert(Dummy::named("b"));
        t.attach(a, root).unwrap();
        t.attach(b, root).unwrap();
        assert_eq!(t.find(root, "a"), Some(a));
        assert_eq!(t.find(a, "../b"), Some(b));
        assert_eq!(t.find(a, ".."), Some(root));
        assert_eq!(t.find(a, "."), Some(a));
        assert_eq!(t.find(root, "nope"), None);
    }

    #[test]
    fn reparent_moves_and_keeps_tree_on_error() {
        let mut t = NodeTree::new();
        let a = t.insert(Dummy::named("a"));
        let b = t.insert(Dummy::named("b"));
        let c = t.insert(Dummy::named("c"));
        t.attach(b, a).unwrap();
        t.attach(c, b).unwrap();
        assert!(t.reparent(a, c).is_err());
        assert_eq!(t.children(a), &[b]);
        t.reparent(c, a).unwrap();
        assert_eq!(t.children(a), &[b, c]);
        assert!(t.children(b).is_empty());
    }

    #[test]
    fn fog_uses_the_flash_parameters_in_order() {
        let code = ember_servers::Builtin::Flash.code();
        let names: Vec<_> = code.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["color", "amount"]);
    }

    #[test]
    fn remove_takes_the_subtree() {
        let mut t = NodeTree::new();
        let a = t.insert(Dummy::named("a"));
        let b = t.insert(Dummy::named("b"));
        t.attach(b, a).unwrap();
        assert!(t.remove(a).is_some());
        assert!(t.is_empty());
        assert!(t.get(b).is_none());
    }
}
