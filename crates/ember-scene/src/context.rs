//! `NodeContext` and `DrawContext`, plus the `Servers` bundle the tree
//! hands to every callback.

use crate::physics_query::{self, QueryOptions};
use crate::scene_change::{SceneChange, SceneLibrary};
use crate::signal::ScopedConnection;
use crate::{Node, NodeId, NodeTree, SceneError, Signal};
use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_input::Input;
use ember_servers::physics::{Probe, RayHit};
use ember_servers::{AudioServer, Camera2d, PhysicsServer, RenderingServer};
use glam::Vec2;

/// The backends a frame runs against. Borrowed from the `MainLoop`.
pub struct Servers<'a> {
    pub rendering: &'a mut dyn RenderingServer,
    pub audio: &'a mut dyn AudioServer,
    pub physics: &'a mut dyn PhysicsServer,
    pub input: &'a Input,
    /// What nodes load their textures, fonts and sounds through in
    /// `ready` (ADR-069). `None` for a game that loads its own.
    pub assets: Option<&'a AssetServer>,
    /// Runs the scripts attached to nodes (ADR-068). `None`: scripted
    /// nodes run as plain nodes.
    pub scripts: Option<&'a dyn crate::script::ScriptHost>,
}

/// How deep under the root [`NodeContext::spawn_scene`] still spawns: a
/// scene that spawns itself under itself has no end.
const MAX_SPAWN_DEPTH: usize = 128;

/// Everything a node may touch during `ready`, `process` and
/// `physics_process`. A reborrow of the loop's state; never stored.
///
/// While a node's callback runs, the node itself is checked out of the
/// tree: `ctx.tree().get(ctx.current_id())` is `None`.
pub struct NodeContext<'a> {
    tree: &'a mut NodeTree,
    rendering: &'a mut dyn RenderingServer,
    audio: &'a mut dyn AudioServer,
    physics: &'a mut dyn PhysicsServer,
    input: &'a Input,
    assets: Option<&'a AssetServer>,
    scripts: Option<&'a dyn crate::script::ScriptHost>,
    current: NodeId,
    delta: f32,
}

impl<'a> NodeContext<'a> {
    pub(crate) fn new(
        tree: &'a mut NodeTree,
        servers: &'a mut Servers<'_>,
        current: NodeId,
        delta: f32,
    ) -> Self {
        Self {
            tree,
            rendering: &mut *servers.rendering,
            audio: &mut *servers.audio,
            physics: &mut *servers.physics,
            input: servers.input,
            assets: servers.assets,
            scripts: servers.scripts,
            current,
            delta,
        }
    }

    // --- Identity ---

    pub fn current_id(&self) -> NodeId {
        self.current
    }

    pub fn parent_id(&self) -> Option<NodeId> {
        self.tree.parent(self.current)
    }

    /// `dt` for `process`, the fixed step for `physics_process`, `0.0`
    /// for `ready`.
    pub fn delta(&self) -> f32 {
        self.delta
    }

    /// This pass's step in real seconds, before the tree's time scale
    /// (v0.5 E1): a script's own timers keep running through a
    /// hit-stop (`tree.set_time_scale(0)`).
    pub fn real_delta(&self) -> f32 {
        self.tree.real_delta()
    }

    // --- Frame snapshot (ADR-050) ---

    /// Seconds since the tree started: the sum of every `process` `dt`,
    /// this frame's included (`NodeTree::time`). The same value in
    /// `process`, `physics_process` and `draw` of one frame.
    pub fn time(&self) -> f64 {
        self.tree.time()
    }

    /// The summed wind at a world point, in pixels a second (v0.5 W1,
    /// ADR-125); zero without a `WindZone2D`.
    pub fn wind_at(&self, pos: Vec2) -> Vec2 {
        self.tree.wind_at(pos)
    }

    /// Completed `process` passes (`NodeTree::frame`).
    pub fn frame(&self) -> u64 {
        self.tree.frame()
    }

    /// The viewport of the frame being drawn, or of the last one drawn
    /// while `process` runs: with a virtual resolution, its canvas
    /// (ADR-041); else what the runner passed to `begin_frame`.
    pub fn viewport(&self) -> Rect {
        self.rendering.viewport()
    }

    /// The part of the viewport no notch, rounded corner or home bar
    /// covers (v0.5 H2, ADR-122): the tree's safe area inside the
    /// viewport, else the whole viewport. Before the first frame is
    /// drawn the viewport is still empty: the tree's safe area as set.
    pub fn safe_area(&self) -> Rect {
        let viewport = self.viewport();
        match self.tree.safe_area() {
            Some(area) if viewport.w <= 0.0 || viewport.h <= 0.0 => area,
            Some(area) => area.intersect(&viewport).unwrap_or(viewport),
            None => viewport,
        }
    }

    /// The renderer's camera as it is now (ADR-040): the last one set,
    /// by `ctx.render().set_camera` in this pass or by the last draw.
    pub fn camera(&self) -> Camera2d {
        self.rendering.camera()
    }

    /// The pointer in screen (viewport) coordinates: the mouse, or the
    /// first touch when one is down. With a virtual resolution these are
    /// canvas coordinates already (ADR-041).
    pub fn pointer(&self) -> Vec2 {
        self.input
            .touch_points
            .first()
            .map_or(self.input.mouse_pos, |t| t.position)
    }

    /// [`pointer`](Self::pointer) in world space: through the tree's
    /// view when a `Camera2D` set one (`NodeTree::view`), else through
    /// [`camera`](Self::camera). A game with its own world camera sets it
    /// (`ctx.render().set_camera`) before reading this, so hit tests
    /// and drawing agree on the same transform.
    pub fn pointer_world(&self) -> Vec2 {
        self.to_world(self.pointer())
    }

    /// A point in screen (viewport) coordinates, like a touch's
    /// position, in world space: the same way as
    /// [`pointer_world`](Self::pointer_world).
    pub fn to_world(&self, screen: Vec2) -> Vec2 {
        match self.tree.view() {
            Some(view) => {
                let canvas = self.viewport();
                view.camera(Vec2::new(canvas.w, canvas.h))
                    .screen_to_world(screen)
            }
            None => self.camera().screen_to_world(screen),
        }
    }

    // --- Servers ---

    pub fn render(&mut self) -> &mut dyn RenderingServer {
        &mut *self.rendering
    }

    pub fn audio(&mut self) -> &mut dyn AudioServer {
        &mut *self.audio
    }

    /// Play `clip` from a place (ADR-157): see
    /// [`NodeTree::play_sound`].
    pub fn play_sound(
        &mut self,
        clip: ember_servers::AudioClipId,
        options: ember_servers::PlayOptions,
        hearing: crate::Hearing,
    ) -> ember_servers::SoundId {
        self.tree
            .play_sound(self.audio, self.rendering, clip, options, hearing)
    }

    /// Move a placed sound ([`NodeTree::move_sound`]).
    pub fn move_sound(&mut self, sound: ember_servers::SoundId, to: Vec2) -> bool {
        self.tree.move_sound(sound, to)
    }

    /// Stop `sound` when the current node leaves the tree
    /// (`NodeTree::own_sound`).
    pub fn own_sound(&mut self, sound: ember_servers::SoundId) {
        self.tree.own_sound(self.current, sound);
    }

    /// Tie a texture the current node made for itself to it: destroyed
    /// when the node leaves the tree (`NodeTree::own_texture`).
    pub fn own_texture(&mut self, texture: ember_servers::TextureId) {
        self.tree.own_texture(self.current, texture);
    }

    /// Tie a shader the current node made for itself to it, as
    /// [`own_texture`](Self::own_texture) does.
    pub fn own_shader(&mut self, shader: ember_servers::ShaderId) {
        self.tree.own_shader(self.current, shader);
    }

    /// Untie a texture [`own_texture`](Self::own_texture) tied (the node
    /// destroyed it).
    pub fn release_texture(&mut self, texture: ember_servers::TextureId) {
        self.tree.release_texture(self.current, texture);
    }

    /// Untie a sound [`own_sound`](Self::own_sound) tied.
    pub fn release_sound(&mut self, sound: ember_servers::SoundId) {
        self.tree.release_sound(self.current, sound);
    }

    pub fn physics(&mut self) -> &mut dyn PhysicsServer {
        &mut *self.physics
    }

    /// Run `move_and_slide` on the `KinematicBody2D` at `body` (ADR-070)
    /// with this step's `dt`: what a controller node calls on the body it
    /// drives. `None` if `body` is not a live `KinematicBody2D`, or is
    /// the node whose callback is running (it calls
    /// [`KinematicBody2D::move_and_slide`](crate::KinematicBody2D::move_and_slide)
    /// on itself); else whether it hit anything.
    pub fn move_and_slide(&mut self, body: NodeId) -> Option<bool> {
        let mut moved = self.tree.get_as::<crate::KinematicBody2D>(body)?.clone();
        let hit = crate::physics_world::slide(
            self.tree,
            &mut *self.physics,
            body,
            &mut moved,
            self.delta,
        );
        *self.tree.get_as_mut::<crate::KinematicBody2D>(body)? = moved;
        Some(hit)
    }

    /// The first body a line from `from` to `to` (world points) meets on
    /// the layers of `mask`, with the point and the side it hit (v0.4
    /// Q2). The node is `None` for a shape the game registered itself. A
    /// line that starts inside a shape does not meet it there. Bodies are
    /// where the last physics step left them.
    pub fn ray(
        &mut self,
        from: Vec2,
        to: Vec2,
        mask: u32,
    ) -> Option<(ember_servers::physics::RayHit, Option<NodeId>)> {
        // Matter answers by its pixels, wherever it is; the ground it has
        // round bodies is left out.
        let matter = crate::matter_bodies::ray(self.tree, from, to, mask);
        let mask = ember_servers::CollisionMask::from_bits(mask);
        let world = self.tree.physics_world();
        let hit = self
            .physics
            .raycast_except(from, to, mask, &|h| world.is_matter(h));
        let hit = match (hit, matter) {
            (Some(hit), Some((m, _))) if hit.distance <= m.distance => hit,
            (_, Some((m, id))) => return Some((m, Some(id))),
            (hit, None) => hit?,
        };
        // The server does not say whose shape it was: ask what lies at
        // the point, a hair inside.
        let probe = ember_servers::physics::Shape::Circle { radius: 0.01 };
        let body = self
            .physics
            .query_overlaps(&probe, hit.point - hit.normal * 0.005, mask)
            .into_iter()
            .filter(|h| !self.tree.physics_world().is_matter(*h))
            .find_map(|h| self.tree.physics_world().body_of(h));
        Some((hit, body))
    }

    /// The nodes at `point`, in the world (ADR-165): bodies, tile maps and
    /// matter, as [`ray`](Self::ray) meets them, and areas when `options`
    /// say so. Each is there once, in tree order, where the last physics
    /// step left it. A shape the game registered itself has no node and is
    /// left out.
    pub fn at_point(&self, point: Vec2, options: &QueryOptions) -> Vec<NodeId> {
        self.in_circle(point, 0.0, options)
    }

    /// The nodes a circle touches, as [`at_point`](Self::at_point). A
    /// negative radius counts as its positive one; a number that is none
    /// finds nothing.
    pub fn in_circle(&self, center: Vec2, radius: f32, options: &QueryOptions) -> Vec<NodeId> {
        let probe = Probe::circle(radius);
        physics_query::touching(self.tree, &*self.physics, &probe, center, options)
    }

    /// The nodes that overlap a rectangle of `size` round `center`, turned
    /// by the options' `angle`, as [`at_point`](Self::at_point). A box that
    /// only lies against it does not overlap.
    pub fn in_rect(&self, center: Vec2, size: Vec2, options: &QueryOptions) -> Vec<NodeId> {
        let probe = options.rect(size);
        physics_query::touching(self.tree, &*self.physics, &probe, center, options)
    }

    /// The first thing a circle meets on its way from `from` to `to`
    /// (ADR-165), with its node as [`ray`](Self::ray) gives it: `distance`
    /// is how far the circle went, `point` where the two touch, `normal` the
    /// side it met. One that starts in something meets it there: `distance`
    /// 0, `point` at `from` and `normal` back along the way. What it only
    /// touches, such as the floor it stands on, stops it when it goes into
    /// it.
    pub fn cast_circle(
        &self,
        from: Vec2,
        to: Vec2,
        radius: f32,
        options: &QueryOptions,
    ) -> Option<(RayHit, Option<NodeId>)> {
        let probe = Probe::circle(radius);
        physics_query::cast(self.tree, &*self.physics, &probe, (from, to), options)
    }

    /// The same for a rectangle of `size`, turned by the options' `angle`.
    pub fn cast_rect(
        &self,
        from: Vec2,
        to: Vec2,
        size: Vec2,
        options: &QueryOptions,
    ) -> Option<(RayHit, Option<NodeId>)> {
        let probe = options.rect(size);
        physics_query::cast(self.tree, &*self.physics, &probe, (from, to), options)
    }

    /// The `NavMap2D` `id` (ADR-165), up to date: it reads the scene first
    /// if it was told to, or never did. The node whose callback runs is out
    /// of the tree, so as an obstacle it counts from the next physics step.
    pub fn nav_map(&mut self, id: NodeId) -> Option<&mut crate::NavMap2D> {
        self.tree.read_nav_map(id, false);
        self.tree.get_as_mut(id)
    }

    /// The same for a script host, which holds the running node: it counts
    /// as an obstacle, and may be the map.
    #[doc(hidden)]
    pub fn read_nav_map(&mut self, id: NodeId, running: &mut dyn Node) {
        self.tree
            .note_place(self.current, running.transform().copied());
        let origin = self.tree.global_transform(id).translation;
        let order = self.tree.physics_nodes();
        let of = |map: Option<&crate::NavMap2D>| map.and_then(|m| m.look(origin, false));
        let own = id == self.current;
        let look = if own {
            of(running.as_any().downcast_ref())
        } else {
            of(self.tree.get_as(id))
        };
        let Some(look) = look else {
            return;
        };
        let asks = Some((self.current, &*running));
        let found = crate::nav::blockers(self.tree, &order, &look, asks);
        let map = if own {
            running.as_any_mut().downcast_mut()
        } else {
            self.tree.get_as_mut::<crate::NavMap2D>(id)
        };
        if let Some(map) = map {
            map.take(origin, &look, found, true);
        }
    }

    /// [`KinematicBody2D::move_and_slide`](crate::KinematicBody2D::move_and_slide)
    /// for a body that is `id` (checked out or not).
    pub(crate) fn slide_body(&mut self, id: NodeId, body: &mut crate::KinematicBody2D) -> bool {
        crate::physics_world::slide(self.tree, &mut *self.physics, id, body, self.delta)
    }

    pub fn input(&self) -> &Input {
        self.input
    }

    /// The loop's `AssetServer` (`SceneLoop::with_assets`), if it has
    /// one. Library nodes load what they name through it in `ready`.
    pub fn assets(&self) -> Option<&'a AssetServer> {
        self.assets
    }

    /// The loop's script host (`SceneLoop::with_scripts`, ADR-068), if it
    /// has one.
    pub fn scripts(&self) -> Option<&'a dyn crate::script::ScriptHost> {
        self.scripts
    }

    // --- Tree ---

    pub fn tree(&mut self) -> &mut NodeTree {
        self.tree
    }

    /// The tree and the renderer at once, for passes that walk the tree
    /// and measure text in the same loop (`ember_ui` layout). Separate
    /// `tree()` / `render()` calls cannot be held together.
    pub fn tree_and_render(&mut self) -> (&mut NodeTree, &mut dyn RenderingServer) {
        (self.tree, &mut *self.rendering)
    }

    /// Resolve `path` relative to the current node (see `NodeTree::find`).
    pub fn find(&self, path: &str) -> Option<NodeId> {
        self.tree.find(self.current, path)
    }

    // --- Typed queries and groups (ADR-051) ---

    /// The first node of type `T` in the whole tree, from the root in
    /// `NodeTree::descendants` order (the root itself included). The
    /// current node is checked out, so it is never found. For a subtree,
    /// use `ctx.tree().find_by_class::<T>(id)`.
    pub fn find_by_class<T: Node>(&self) -> Option<NodeId> {
        let root = self.tree.root()?;
        if self.tree.get_as::<T>(root).is_some() {
            return Some(root);
        }
        self.tree.find_by_class::<T>(root)
    }

    /// Every node of type `T` in the whole tree, in the order of
    /// [`find_by_class`](Self::find_by_class).
    pub fn find_all_by_class<T: Node>(&self) -> Vec<NodeId> {
        let Some(root) = self.tree.root() else {
            return Vec::new();
        };
        let mut all = Vec::new();
        if self.tree.get_as::<T>(root).is_some() {
            all.push(root);
        }
        all.extend(self.tree.find_all_by_class::<T>(root));
        all
    }

    /// The current node's children of type `T`, in child order.
    pub fn children_of<T: Node>(&self) -> impl Iterator<Item = (NodeId, &T)> + '_ {
        self.tree.children_of::<T>(self.current)
    }

    /// Put the current node in `group` (`NodeTree::add_to_group`).
    pub fn add_to_group(&mut self, group: &str) -> bool {
        self.tree.add_to_group(self.current, group)
    }

    /// Take the current node out of `group`.
    pub fn remove_from_group(&mut self, group: &str) -> bool {
        self.tree.remove_from_group(self.current, group)
    }

    /// True if the current node is in `group`.
    pub fn is_in_group(&self, group: &str) -> bool {
        self.tree.is_in_group(self.current, group)
    }

    /// The live members of `group`, in join order (`NodeTree::nodes_in_group`).
    pub fn nodes_in_group(&self, group: &str) -> Vec<NodeId> {
        self.tree.nodes_in_group(group)
    }

    // --- Persistent nodes (ADR-059) ---

    /// The persistent node named `name`, as a `T` (`NodeTree::persistent`).
    /// `None` if there is none, it is not a `T`, or it is the current node.
    pub fn persistent<T: Node>(&self, name: &str) -> Option<&T> {
        self.tree.persistent::<T>(name)
    }

    /// Mutable [`persistent`](Self::persistent).
    pub fn persistent_mut<T: Node>(&mut self, name: &str) -> Option<&mut T> {
        self.tree.persistent_mut::<T>(name)
    }

    /// Make `id` persistent at flush time (`NodeTree::make_persistent`),
    /// so it works on a node just spawned or on the current node. A
    /// request that fails there (a duplicate name, the root) is dropped.
    pub fn make_persistent(&mut self, id: NodeId) {
        self.tree.make_persistent_deferred(id);
    }

    /// End the game after the current frame.
    pub fn quit(&mut self) {
        self.tree.request_quit();
    }

    // --- The window (ADR-093) ---

    /// Go fullscreen or back to a window, after this frame. The
    /// editor's Play ignores it.
    pub fn set_fullscreen(&mut self, on: bool) {
        self.tree
            .request_platform(ember_core::PlatformRequest::Fullscreen(on));
    }

    /// Whether the window is fullscreen (`Input::fullscreen`).
    pub fn is_fullscreen(&self) -> bool {
        self.input().fullscreen
    }

    /// Put `text` on the system clipboard, after this frame.
    pub fn copy_text(&mut self, text: impl Into<String>) {
        self.tree
            .request_platform(ember_core::PlatformRequest::CopyText(text.into()));
    }

    /// Save `text` as a file named `name` after this frame: in the
    /// Downloads folder natively, never over a file; a download on the
    /// web. `Input::exported` then says where it went.
    pub fn save_file(&mut self, name: impl Into<String>, text: impl Into<String>) {
        self.tree
            .request_platform(ember_core::PlatformRequest::SaveFile {
                name: name.into(),
                text: text.into(),
            });
    }

    /// Open the browser's file picker (`accept`: e.g. `".txt"`); the file
    /// comes in as `Input::files`. `false` natively, where there is no
    /// picker: files come in by drag and drop.
    pub fn pick_file(&mut self, accept: Option<String>) -> bool {
        let web = cfg!(target_arch = "wasm32");
        if web {
            self.tree
                .request_platform(ember_core::PlatformRequest::PickFile { accept });
        }
        web
    }

    /// Show the `icon` shape of mouse pointer over the window from the
    /// next frame until asked for another. Ask when the shape should
    /// change, not every frame: each call is one request to the runner.
    pub fn set_cursor(&mut self, icon: ember_core::CursorIcon) {
        self.tree
            .request_platform(ember_core::PlatformRequest::Cursor(icon));
    }

    /// Draw at most `fps` frames a second from the next frame, or as many
    /// as the display shows (`None`). Ask when it changes, not every frame.
    pub fn set_frame_cap(&mut self, fps: Option<u32>) {
        self.tree
            .request_platform(ember_core::PlatformRequest::FrameCap(fps));
    }

    // --- Signals ---

    /// Call every `T` handler now, in connection order. Inside a handler
    /// `current_id()` is the handler's target. Handlers may emit again;
    /// the inner dispatch finishes first. A target that is not live is
    /// skipped (and, if gone for good, disconnected).
    pub fn emit<T: Signal>(&mut self, payload: T) {
        let listeners = self.tree.signals_mut().snapshot::<T>();
        let mut stale = Vec::new();
        let outer = self.current;
        for (id, target, handler) in listeners {
            if !self.tree.contains(target) {
                if !self.tree.is_allocated(target) {
                    stale.push(id);
                }
                continue;
            }
            if !self.tree.signals().is_connected(id) {
                continue;
            }
            self.current = target;
            (**handler)(self, &payload);
        }
        self.current = outer;
        self.tree.signals_mut().disconnect_ids(&stale);
    }

    /// Queue an emit for the end of the pass (FIFO). Use it where an
    /// immediate emit could recurse.
    pub fn emit_deferred<T: Signal>(&mut self, payload: T) {
        self.tree.queue_emit(Box::new(move |ctx| ctx.emit(payload)));
    }

    pub fn connect<T: Signal>(
        &mut self,
        target: NodeId,
        handler: impl Fn(&mut NodeContext<'_>, &T) + Send + Sync + 'static,
    ) {
        self.tree.connect(target, handler);
    }

    pub fn connect_scoped<T: Signal>(
        &mut self,
        target: NodeId,
        handler: impl Fn(&mut NodeContext<'_>, &T) + Send + Sync + 'static,
    ) -> ScopedConnection {
        self.tree.connect_scoped(target, handler)
    }

    pub fn disconnect<T: Signal>(&mut self, target: NodeId) {
        self.tree.disconnect::<T>(target);
    }

    // --- Wiring a root (ADR-107) ---

    /// Call `method` on the current node's first child of type `N` with
    /// every `S` emitted anywhere in the tree. Made for a root's `ready`,
    /// where the root only wires its children to each other:
    ///
    /// ```ignore
    /// fn ready(&mut self, ctx: &mut NodeContext) {
    ///     ctx.wire(Paddle::obey); // fn obey(&mut self, orders: &Orders)
    ///     ctx.wire(Ball::obey);
    /// }
    /// ```
    ///
    /// Returns the child, or `None` with a warning when the current node
    /// has no child of type `N` (nothing is connected then). The
    /// connection targets the child, so it goes when the child is freed.
    /// A child does not hear what is emitted during its own callback
    /// (it is out of the tree until the callback returns): a node that
    /// should hear the answer to its own signal emits it with
    /// [`emit_deferred`](Self::emit_deferred).
    pub fn wire<S: Signal, N: Node>(
        &mut self,
        method: impl Fn(&mut N, &S) + Send + Sync + 'static,
    ) -> Option<NodeId> {
        self.relay(move |n: &mut N, s: &S| {
            method(n, s);
            None::<()>
        })
    }

    /// [`wire`](Self::wire) for a method that answers: its answer, when
    /// it gives one, is emitted in turn, as any `ctx.emit` would.
    ///
    /// ```ignore
    /// // fn point_scored(&mut self, p: &PointScored) -> Option<Orders>
    /// ctx.relay(Hud::point_scored);
    /// ```
    pub fn relay<S: Signal, N: Node, A: Signal>(
        &mut self,
        method: impl Fn(&mut N, &S) -> Option<A> + Send + Sync + 'static,
    ) -> Option<NodeId> {
        let Some((child, _)) = self.children_of::<N>().next() else {
            let class = std::any::type_name::<N>()
                .rsplit("::")
                .next()
                .unwrap_or("?");
            ember_core::log_warn!(
                "⚠️  wire: the node has no child of type {class}, so it hears no {}",
                std::any::type_name::<S>()
                    .rsplit("::")
                    .next()
                    .unwrap_or("?")
            );
            return None;
        };
        self.connect::<S>(child, move |ctx, signal| {
            let me = ctx.current_id();
            let answer = ctx
                .tree()
                .get_as_mut::<N>(me)
                .and_then(|n| method(n, signal));
            if let Some(answer) = answer {
                ctx.emit(answer);
            }
        });
        Some(child)
    }

    // --- Scripts (ADR-068) ---

    /// Run `target`'s script function `method` with `args`, now: what a
    /// signal connected to a script method does. Its first result, or
    /// `None` if it did not run: no host, `target` has no live script
    /// instance (or a failed one), or the method failed (reported, and
    /// the script stops). A `target` whose own callback is running
    /// (checked out, as the current node is) gets the call at the end
    /// of the pass instead, and this returns `None`.
    pub fn call_script(
        &mut self,
        target: NodeId,
        method: &str,
        args: Vec<crate::script::ScriptArg>,
    ) -> Option<ember_core::Variant> {
        let host = self.scripts?;
        let instance = self.tree.live_instance(target)?;
        let Some(mut node) = self.tree.check_out(target) else {
            if self.tree.contains(target) || self.tree.is_allocated(target) {
                let method = method.to_string();
                self.tree.queue_emit(Box::new(move |ctx| {
                    ctx.call_script(target, &method, args);
                }));
            }
            return None;
        };
        let outer = self.current;
        self.current = target;
        // Its time counts for its own script (v0.4 D3).
        let path = match self.tree.profiling() {
            true => self.tree.script(target).map(|s| s.path.clone()),
            false => None,
        };
        let timed = path.is_some() && self.tree.profiler_mut().script_begin();
        let result = host.call_method(instance, method, &args, node.as_mut(), self);
        if let (true, Some(path)) = (timed, &path) {
            self.tree.profiler_mut().script_end(path);
        }
        self.current = outer;
        self.tree.check_in(target, node);
        match result {
            Ok(v) => Some(v),
            Err(message) => {
                self.tree.script_failed(target, message);
                None
            }
        }
    }

    /// [`call_script`](Self::call_script) when the script has that
    /// function; nothing otherwise.
    pub(crate) fn call_script_if(
        &mut self,
        target: NodeId,
        method: &str,
        args: Vec<crate::script::ScriptArg>,
    ) {
        let has = self.scripts.is_some_and(|host| {
            let instance = self.tree.live_instance(target);
            instance.is_some_and(|i| host.has_function(i, method))
        });
        if has {
            self.call_script(target, method, args);
        }
    }

    /// Run `target`'s script's `draw`. `None` when it failed.
    pub(crate) fn run_script_draw(&mut self, target: NodeId) -> Option<Vec<crate::DrawCommand>> {
        let host = self.scripts?;
        let instance = self.tree.live_instance(target)?;
        let mut node = self.tree.check_out(target)?;
        let outer = self.current;
        self.current = target;
        let path = match self.tree.profiling() {
            true => self.tree.script(target).map(|s| s.path.clone()),
            false => None,
        };
        let timed = path.is_some() && self.tree.profiler_mut().script_begin();
        let result = host.draw(instance, node.as_mut(), self);
        if let (true, Some(path)) = (timed, &path) {
            self.tree.profiler_mut().script_end(path);
        }
        self.current = outer;
        self.tree.check_in(target, node);
        result
            .map_err(|message| self.tree.script_failed(target, message))
            .ok()
    }

    pub(crate) fn run_script_timer(&mut self, target: NodeId, timer: u64) {
        let Some(host) = self.scripts else { return };
        let Some(instance) = self.tree.live_instance(target) else {
            return;
        };
        let Some(mut node) = self.tree.check_out(target) else {
            return;
        };
        let outer = self.current;
        self.current = target;
        let result = host.run_timer(instance, timer, node.as_mut(), self);
        self.current = outer;
        self.tree.check_in(target, node);
        if let Err(message) = result {
            self.tree.script_failed(target, message);
        }
    }

    /// Instantiate the scene at `path` (through the `AssetServer`, with
    /// `classes`) under `parent`, now: its nodes are in the tree at
    /// once, readied at the end of the pass. The new root's id.
    pub fn spawn_scene(
        &mut self,
        classes: &ember_core::ClassDB,
        path: &str,
        parent: NodeId,
    ) -> Result<NodeId, SceneError> {
        let assets = self.assets.ok_or_else(|| {
            SceneError::Asset(format!("{path}: no AssetServer to load the scene with"))
        })?;
        let mut depth = 0;
        let mut above = Some(parent);
        while let Some(id) = above {
            depth += 1;
            above = self.tree.parent(id);
        }
        if depth > MAX_SPAWN_DEPTH {
            return Err(SceneError::InstanceCycle(format!(
                "{path} spawned {depth} nodes deep: does its `ready` spawn it again?"
            )));
        }
        let library = crate::SceneLibrary::new(Some(classes), Some(assets));
        let root = library.instantiate_path(path, self.tree)?;
        if let Err(e) = self.tree.attach(root, parent) {
            self.tree.remove(root);
            return Err(e);
        }
        Ok(root)
    }

    // --- Deferred structure changes ---

    /// Queue `node` for insertion. The id is valid immediately, but the
    /// node is only visible to the tree after the current pass flushes.
    pub fn spawn(&mut self, node: impl Node) -> NodeId {
        self.tree.spawn(Box::new(node), None)
    }

    /// Like `spawn`, attached under `parent` at flush time.
    pub fn spawn_child(&mut self, parent: NodeId, node: impl Node) -> NodeId {
        self.tree.spawn(Box::new(node), Some(parent))
    }

    /// Queue `id` and its descendants for removal at flush time.
    pub fn despawn(&mut self, id: NodeId) {
        self.tree.despawn(id);
    }

    // --- Scene change (ADR-054) ---

    /// Replace the whole scene at the end of this frame's `process`
    /// (`NodeTree::change_scene`): a `PackedScene`, an `.escene` path,
    /// or a [`SceneChange::build`]. The last request in a frame wins.
    pub fn change_scene(&mut self, change: impl Into<SceneChange>) {
        self.tree.change_scene(change);
    }

    /// [`change_scene`](Self::change_scene) with a builder: it gets the
    /// tree and the loop's [`SceneLibrary`], and returns the new root,
    /// floating.
    pub fn change_scene_with(
        &mut self,
        build: impl for<'l> FnOnce(&mut NodeTree, &SceneLibrary<'l>) -> Result<NodeId, SceneError>
        + Send
        + Sync
        + 'static,
    ) {
        self.tree.change_scene(SceneChange::build(build));
    }
}

/// Read-only rendering access for `Node::draw`. There is no tree here by
/// construction.
pub struct DrawContext<'a> {
    rendering: &'a mut dyn RenderingServer,
    time: f64,
    /// The camera before the tree's view was applied, and with it.
    screen: Option<Camera2d>,
    world: Option<Camera2d>,
    /// How many [`enter_screen_space`](Self::enter_screen_space) calls
    /// are open: screen space nests (a `UiRoot` in a `CanvasLayer`), and
    /// only the last `leave` goes back to the world camera.
    screen_depth: u32,
    pass: DrawPass,
    /// The game draws sharp pixels (`sharp_pixels` with a virtual
    /// resolution): text and other placed art snap to whole units.
    sharp_pixels: bool,
    /// The tree's winds (v0.5 W1): a shader's `wind` parameter reads them.
    wind: crate::library::WindField,
}

/// Which nodes a [`NodeTree::draw`](crate::NodeTree::draw) draws: all of
/// them (as always), or one half of a frame whose world and HUD are
/// drawn apart (v0.5 A5, smooth pixel scrolling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrawPass {
    #[default]
    All,
    /// Only what moves with the camera.
    World,
    /// Only screen space: canvas layers and the UI.
    Screen,
}

impl<'a> DrawContext<'a> {
    pub fn new(rendering: &'a mut dyn RenderingServer) -> Self {
        Self {
            rendering,
            time: 0.0,
            screen: None,
            world: None,
            screen_depth: 0,
            pass: DrawPass::All,
            sharp_pixels: false,
            wind: crate::library::WindField::default(),
        }
    }

    /// Draw only one half of the tree (see [`DrawPass`]).
    pub fn with_pass(mut self, pass: DrawPass) -> Self {
        self.pass = pass;
        self
    }

    /// The game draws sharp pixels (v0.5 E1): `SceneLoop` sets it with
    /// the project's `sharp_pixels` and a virtual resolution.
    pub fn with_sharp_pixels(mut self, on: bool) -> Self {
        self.sharp_pixels = on;
        self
    }

    /// True while a sharp-pixel game is drawn: a node may place its art on
    /// whole units (a centred `Label2D` does), so nothing lands between
    /// two pixels and blurs.
    pub fn sharp_pixels(&self) -> bool {
        self.sharp_pixels
    }

    pub(crate) fn pass(&self) -> DrawPass {
        self.pass
    }

    /// Set by `NodeTree::draw` when a `Camera2D` gave the tree a view.
    pub(crate) fn set_cameras(&mut self, screen: Camera2d, world: Camera2d) {
        self.screen = Some(screen);
        self.world = Some(world);
    }

    pub(crate) fn clear_cameras(&mut self) {
        self.screen = None;
        self.world = None;
        self.screen_depth = 0;
    }

    /// Draw in screen space (the canvas, ignoring a `Camera2D`) until
    /// [`leave_screen_space`](Self::leave_screen_space): for a HUD under
    /// a moving camera (`UiRoot` does this). Nothing changes when the
    /// tree has no view.
    /// Calls nest: inside a canvas layer (already screen space), a
    /// `UiRoot`'s `leave` keeps the screen camera for what comes after it.
    pub fn enter_screen_space(&mut self) {
        self.screen_depth += 1;
        if let Some(screen) = self.screen {
            self.rendering.set_camera(screen);
        }
    }

    /// Back to the world camera after
    /// [`enter_screen_space`](Self::enter_screen_space).
    pub fn leave_screen_space(&mut self) {
        self.screen_depth = self.screen_depth.saturating_sub(1);
        if self.screen_depth > 0 {
            return;
        }
        if let Some(world) = self.world {
            self.rendering.set_camera(world);
        }
    }

    /// Seconds since the tree started, as `NodeContext::time` (ADR-050).
    /// `NodeTree::draw` sets it; `0.0` on a context drawn outside a tree.
    pub fn time(&self) -> f64 {
        self.time
    }

    pub(crate) fn set_time(&mut self, time: f64) {
        self.time = time;
    }

    pub(crate) fn set_wind(&mut self, wind: crate::library::WindField) {
        self.wind = wind;
    }

    /// The tree's winds as `NodeTree::draw` gave them (v0.5 W1, ADR-125).
    pub fn wind(&self) -> &crate::library::WindField {
        &self.wind
    }

    /// The wind at a world point, in pixels a second; zero drawn outside
    /// a tree or without a `WindZone2D`.
    pub fn wind_at(&self, pos: Vec2) -> Vec2 {
        self.wind.at(pos)
    }

    /// The wind where the current transform's origin is (the node being
    /// drawn).
    pub fn wind_here(&self) -> Vec2 {
        if self.wind.is_calm() {
            return Vec2::ZERO;
        }
        self.wind.at(self.rendering.transform().translation)
    }

    pub fn render(&mut self) -> &mut dyn RenderingServer {
        &mut *self.rendering
    }

    pub fn viewport(&self) -> Rect {
        self.rendering.viewport()
    }

    /// The renderer's camera (ADR-040).
    pub fn camera(&self) -> Camera2d {
        self.rendering.camera()
    }

    pub fn current_z(&self) -> f32 {
        self.rendering.current_z()
    }

    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        self.camera().world_to_screen(world)
    }

    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        self.camera().screen_to_world(screen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::MockRenderer;

    #[test]
    fn world_screen_round_trip_through_camera() {
        let mut r = MockRenderer::new();
        r.set_camera(Camera2d::at(Vec2::new(10.0, 20.0)).with_zoom(2.0));
        let ctx = DrawContext::new(&mut r);
        let w = Vec2::new(15.0, 25.0);
        assert_eq!(ctx.world_to_screen(w), Vec2::new(10.0, 10.0));
        assert_eq!(ctx.screen_to_world(ctx.world_to_screen(w)), w);
    }
}
