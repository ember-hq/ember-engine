//! `SceneLoop`: drives a `NodeTree` as a `MainLoop`.

use crate::{DrawContext, DrawPass, NodeTree, SceneError, SceneLibrary, Servers};
use ember_assets::project::{CanvasFit, CanvasScale, Project, SafeAreaPreview};
use ember_assets::{AssetServer, Handle, Texture};
use ember_core::math::{Insets, Rect};
use ember_core::{ClassDB, Color, MainLoop};
use ember_input::{ActionMap, ActionResolver, Input, InputSink, StepInput};
use ember_servers::{AudioServer, Camera2d, LinearPhysics, Picture, RenderingServer};
use glam::Vec2;
use std::sync::Arc;

/// A fixed canvas the game draws on, scaled to fit the window with its
/// aspect kept; the rest is `bars` (ADR-041).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualResolution {
    pub size: Vec2,
    pub bars: Color,
}

/// Owns a tree plus the backends it runs against. The runner updates
/// `input_mut()` once per frame before calling `process`.
pub struct SceneLoop<R: RenderingServer, A: AudioServer> {
    pub tree: NodeTree,
    rendering: R,
    audio: A,
    physics: LinearPhysics,
    input: Input,
    /// `input` as `physics_process` sees it (ADR-088).
    steps: StepInput,
    /// `input` changed since `steps` last took it in.
    input_changed: bool,
    viewport: Rect,
    quit: bool,
    virtual_resolution: Option<VirtualResolution>,
    fit: CanvasFit,
    /// Any size, or a whole number of window pixels per canvas pixel.
    canvas_scale: CanvasScale,
    /// The most `fit` grows the canvas to (v0.5).
    max_canvas: Option<Vec2>,
    /// Keys renamed by the letters they type (an app's shortcuts).
    key_layout: Option<ember_input::KeyLayout>,
    sharp_pixels: bool,
    picture_scale: u32,
    backdrop: Option<String>,
    /// The backdrop, loaded in `init`.
    backdrop_texture: Option<Handle<Texture>>,
    /// Last size from `MainLoop::resize`; the viewport size until then.
    window: Vec2,
    /// Set by `with_viewport_following_window`.
    viewport_follows_window: bool,
    /// Fills `Input::actions` in `set_input` (ADR-052).
    actions: Option<ActionResolver>,
    /// The run so far, kept for `replay.save` (ADR-161), and the
    /// physics steps since the last frame.
    recorder: Option<Box<crate::replay::Recorder>>,
    steps_in_frame: u32,
    /// The project's action map, before a scene's own is laid over it
    /// (v0.5 E1).
    base_actions: Option<ActionMap>,
    /// The scene path whose actions file was last looked for.
    actions_scene: Option<Option<String>>,
    /// What scene changes build with (ADR-054).
    classes: Option<Arc<ClassDB>>,
    assets: Option<Arc<AssetServer>>,
    /// Runs the scripts attached to nodes (ADR-068).
    scripts: Option<Box<dyn crate::script::ScriptHost>>,
    /// The last scene change that failed, until taken.
    scene_error: Option<SceneError>,
    /// The dev console over the game (v0.4 D2), when this run has one.
    dev_console: Option<crate::DevConsole>,
    /// Where the time the game was last seen is kept (v0.5 H3,
    /// ADR-123): the game's save folder.
    app_storage: Option<ember_assets::storage::Storage>,
    /// The master volume before `mute_when_hidden` silenced it.
    app_muted: Option<f32>,
    /// `pause_when_hidden` paused the tree (not the game itself).
    app_paused_tree: bool,
    /// Real seconds since the time last seen was written.
    app_since_stamp: f32,
    /// What covers the window's edges, in window pixels, as the runner
    /// last said (v0.5 H2, ADR-122).
    platform_insets: Insets,
    /// The pretend phone, and the project's window size its own insets
    /// are measured on.
    preview: Option<(SafeAreaPreview, Vec2)>,
}

/// The storage key under which a game's last-seen time is kept
/// (ADR-123): seconds since 1970, written on pause, on quit, at the end
/// and every minute.
pub const APP_LAST_SEEN_KEY: &str = "ember-last-seen";

/// Seconds between two writes of the last-seen time while the game
/// runs, so a crash or a killed tab loses at most that much time away.
const APP_STAMP_EVERY: f32 = 60.0;

impl<R: RenderingServer, A: AudioServer> SceneLoop<R, A> {
    pub fn new(tree: NodeTree, rendering: R, audio: A, viewport: Rect) -> Self {
        Self {
            tree,
            rendering,
            audio,
            physics: LinearPhysics::new(),
            input: Input::default(),
            steps: StepInput::new(),
            input_changed: false,
            viewport,
            quit: false,
            virtual_resolution: None,
            fit: CanvasFit::Bars,
            max_canvas: None,
            key_layout: None,
            canvas_scale: CanvasScale::Fit,
            sharp_pixels: false,
            picture_scale: 1,
            backdrop: None,
            backdrop_texture: None,
            window: Vec2::new(viewport.w, viewport.h),
            viewport_follows_window: false,
            actions: None,
            recorder: None,
            steps_in_frame: 0,
            base_actions: None,
            actions_scene: None,
            classes: None,
            assets: None,
            scripts: None,
            scene_error: None,
            dev_console: None,
            app_storage: None,
            app_muted: None,
            app_paused_tree: false,
            app_since_stamp: 0.0,
            platform_insets: Insets::ZERO,
            preview: None,
        }
    }

    /// Everything `project` (a game's `game.eproject`) says of how the
    /// game runs and is drawn: the physics settings, the mouse as a
    /// finger, what hiding the game does, the orientation, and the
    /// virtual resolution with its fit (without one the viewport follows
    /// the window). One function for whatever plays a project, so that a
    /// setting is the same in all of them. Not the safe area's preview,
    /// which an exported game does not show.
    pub fn with_project(self, project: &Project) -> Self {
        let w = &project.window;
        let game = self
            .with_mouse_touch(project.mouse_touch)
            .with_physics_settings((&project.physics).into())
            .with_app_life(crate::AppLifeSettings {
                pause_when_hidden: project.pause_when_hidden,
                mute_when_hidden: project.mute_when_hidden,
            })
            .with_orientation(w.orientation);
        let Some((width, height)) = w.virtual_resolution else {
            return game.with_viewport_following_window();
        };
        game.with_virtual_resolution(width as f32, height as f32)
            .with_canvas_fit(w.fit)
            .with_canvas_scale(w.scale)
            .with_max_canvas(w.max_canvas.map(|(x, y)| (x as f32, y as f32)))
            .with_sharp_pixels(w.sharp_pixels)
            .with_picture_scale(w.picture_scale)
            .with_backdrop(w.backdrop.as_deref())
    }

    /// What to do while the game is hidden (v0.5 H3, ADR-123): pause
    /// the tree, mute the sound. Both off by default.
    pub fn with_app_life(mut self, settings: crate::AppLifeSettings) -> Self {
        self.tree.app_life_mut().set_settings(settings);
        self
    }

    /// Keep the run in `recorder` until it is known whether a script
    /// asked for it (`replay.record()`, from the first frame).
    pub fn with_recorder(mut self, recorder: crate::replay::Recorder) -> Self {
        self.recorder = Some(Box::new(recorder));
        self
    }

    /// After a frame: record it, and hand a save asked for to the window.
    fn record_frame(&mut self, dt: f32) {
        let steps = std::mem::take(&mut self.steps_in_frame);
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        recorder.frame(dt, steps, self.viewport, &self.tree);
        if !self.tree.recording_replay() {
            self.recorder = None;
            return;
        }
        if let Some(name) = self.tree.take_replay_save() {
            self.tree
                .request_platform(ember_core::PlatformRequest::SaveFile {
                    name: format!("{}.ereplay", name.trim_end_matches(".ereplay")),
                    text: recorder.recording().to_text(),
                });
        }
    }

    /// Keep the time the game was last seen in `storage` (the game's
    /// saves, ADR-123), under [`APP_LAST_SEEN_KEY`]: the next start reads
    /// it, so `time_away` counts the time the game was closed.
    pub fn with_app_storage(mut self, storage: ember_assets::storage::Storage) -> Self {
        self.app_storage = Some(storage);
        self
    }

    /// Write the time now as the time the game was last seen.
    fn stamp_last_seen(&mut self) {
        self.app_since_stamp = 0.0;
        if let (Some(store), Some(now)) = (&self.app_storage, self.tree.app_life().now()) {
            store.save(APP_LAST_SEEN_KEY, &now);
        }
    }

    /// Give the nodes the app's changes since the last frame (ADR-123),
    /// pausing and muting as the project asks: woken before a resume is
    /// told, put to sleep after a pause was (a handler may save, or
    /// play a last sound).
    fn run_app_events(&mut self) {
        if !self.tree.app_life().has_events() {
            return;
        }
        let settings = self.tree.app_life().settings();
        for event in self.tree.app_life_mut().take_events() {
            if let crate::AppEvent::Resumed { .. } = event {
                if std::mem::take(&mut self.app_paused_tree) {
                    self.tree.set_paused(false);
                }
                if let Some(volume) = self.app_muted.take() {
                    self.audio.set_master_volume(volume);
                }
            }
            let mut servers = Servers {
                rendering: &mut self.rendering,
                audio: &mut self.audio,
                physics: &mut self.physics,
                input: &self.input,
                assets: self.assets.as_deref(),
                scripts: self.scripts.as_deref(),
            };
            self.tree.app_event(&mut servers, event);
            match event {
                crate::AppEvent::Paused => {
                    self.stamp_last_seen();
                    if settings.pause_when_hidden && !self.tree.paused() {
                        self.tree.set_paused(true);
                        self.app_paused_tree = true;
                    }
                    if settings.mute_when_hidden && self.app_muted.is_none() {
                        self.app_muted = Some(self.audio.master_volume());
                        self.audio.set_master_volume(0.0);
                    }
                }
                crate::AppEvent::Quitting => self.stamp_last_seen(),
                _ => {}
            }
        }
    }

    /// The `ClassDB` scene changes instance with (ADR-054). Needed for
    /// `ctx.change_scene(packed_scene)` and for a path.
    pub fn with_class_db(mut self, classes: impl Into<Arc<ClassDB>>) -> Self {
        self.classes = Some(classes.into());
        self
    }

    /// The `AssetServer` scene changes load with: `ctx.change_scene(
    /// "levels/2.escene")`, and `instance:` entries in a changed-to scene.
    ///
    /// The project's volume groups (`sound.emix`, ADR-157) are read here
    /// and given to the `AudioServer`.
    pub fn with_assets(mut self, assets: impl Into<Arc<AssetServer>>) -> Self {
        let assets = assets.into();
        self.audio.set_mix(&crate::sound_mix::project_mix(&assets));
        self.assets = Some(assets);
        self
    }

    /// The host that runs scripts attached to nodes (ADR-068), such as
    /// `ember_script::LuaHost`. Without one, scripted nodes run as plain
    /// nodes.
    pub fn with_scripts(mut self, host: Box<dyn crate::script::ScriptHost>) -> Self {
        self.scripts = Some(host);
        self
    }

    /// The last scene change that failed, if any; taking it clears it.
    /// A failed change keeps the current scene.
    pub fn take_scene_error(&mut self) -> Option<SceneError> {
        self.scene_error.take()
    }

    /// Builder: a dev console over the game (v0.4 D2, ADR-098) when
    /// `on`: the key under Escape (or F1) opens it, and its lines run in
    /// the game's scripts ([`run_console`](Self::run_console)).
    pub fn with_dev_console(mut self, on: bool) -> Self {
        self.dev_console = on.then(crate::DevConsole::new);
        self
    }

    /// The dev console, if this run has one.
    pub fn dev_console(&self) -> Option<&crate::DevConsole> {
        self.dev_console.as_ref()
    }

    /// Draw the tree, and close the profiler's frame (v0.4 D3): the
    /// draw's time and requests, the node count.
    fn draw_tree(&mut self) {
        let drawn = self.draw_tree_pass(DrawPass::All);
        self.close_profile(drawn);
    }

    /// Draw one pass of the tree; when profiling, the time it took and
    /// the draw requests it made (zeros otherwise). The frame is closed
    /// once, after its last pass ([`close_profile`](Self::close_profile)):
    /// a frame drawn in two passes (a snapped camera with smooth
    /// scrolling) is one frame of the profiler.
    fn draw_tree_pass(&mut self, pass: DrawPass) -> (f64, u64) {
        let profiling = self.tree.profiling();
        let start = if profiling {
            ember_core::perf::now()
        } else {
            None
        };
        let before = self.rendering.draw_count();
        let sharp = self.sharp_pixels && self.virtual_resolution.is_some();
        self.tree.draw(
            &mut DrawContext::new(&mut self.rendering)
                .with_pass(pass)
                .with_sharp_pixels(sharp),
        );
        if !profiling {
            return (0.0, 0);
        }
        let secs = match (start, ember_core::perf::now()) {
            (Some(a), Some(b)) => b - a,
            _ => 0.0,
        };
        (secs, self.rendering.draw_count().saturating_sub(before))
    }

    /// Close the profiler's frame with what its draw passes took.
    /// Nothing when the profiler is off.
    fn close_profile(&mut self, (secs, calls): (f64, u64)) {
        if self.tree.profiling() {
            self.tree.end_profile_frame(secs, calls);
        }
    }

    /// Draw the dev console over the frame, if it is open.
    fn draw_dev_console(&mut self) {
        if let Some(console) = &self.dev_console
            && console.open
        {
            console.draw(&mut self.rendering, self.window);
        }
    }

    /// Run a console line in the game (D2, `NodeTree::run_console`),
    /// between frames. A scene change it asks for is applied now; one
    /// that fails is the reply's error, and the scene stays.
    pub fn run_console(&mut self, source: &str) -> crate::ConsoleReply {
        let mut servers = Servers {
            rendering: &mut self.rendering,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: self.scripts.as_deref(),
        };
        let mut reply = self.tree.run_console(&mut servers, source);
        self.apply_scene_change();
        if let Some(e) = self.scene_error.take() {
            reply
                .error
                .get_or_insert(format!("{e}; keeping the current scene"));
        }
        reply
    }

    /// Apply a change the tree asked for (`NodeTree::apply_scene_change`).
    /// `init` and `process` call it at their end.
    fn apply_scene_change(&mut self) {
        if !self.tree.scene_change_pending() {
            return;
        }
        let mut servers = Servers {
            rendering: &mut self.rendering,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: self.scripts.as_deref(),
        };
        let library = SceneLibrary::new(self.classes.as_deref(), self.assets.as_deref());
        if let Some(Err(e)) = self.tree.apply_scene_change(&mut servers, &library) {
            ember_core::log_warn!("warning: {e}; keeping the current scene");
            self.scene_error = Some(e);
        }
        self.sync_scene_actions();
    }

    /// Resolve `map`'s named actions into every `Input` this loop is
    /// given, so nodes read `ctx.input().action_pressed("jump")`
    /// (ADR-052).
    pub fn with_action_map(mut self, map: ActionMap) -> Self {
        self.set_action_map(Some(map));
        self
    }

    /// Let the left mouse button play one finger (the project's
    /// `mouse_touch`, v0.5 H1): touch controls and gestures work with a
    /// mouse on the desktop.
    pub fn with_mouse_touch(mut self, on: bool) -> Self {
        self.tree.touch_controls_mut().set_mouse_touch(on);
        self
    }

    /// The project's physics settings (v0.5 P1): pixels per metre,
    /// gravity and sub-steps for rigid bodies.
    pub fn with_physics_settings(mut self, settings: crate::PhysicsSettings) -> Self {
        self.tree.set_physics_settings(settings);
        self
    }

    /// Draw a pretend phone over the game and keep its safe area clear
    /// of it (the project's `safe_area_preview`, v0.5 H2): for a run
    /// from a folder and the editor, never an export. `window` is the
    /// project's window size, which `Insets` are measured on.
    pub fn with_safe_area_preview(mut self, preview: SafeAreaPreview, window: (f32, f32)) -> Self {
        self.preview = (!preview.is_off()).then(|| (preview, Vec2::new(window.0, window.1)));
        self
    }

    /// The window's insets now, in its pixels: the platform's, or the
    /// pretend phone's where they are bigger.
    pub fn window_insets(&self) -> Insets {
        match self.preview {
            Some((preview, base)) => self
                .platform_insets
                .max(preview.insets((self.window.x, self.window.y), (base.x, base.y))),
            None => self.platform_insets,
        }
    }

    /// The safe area in screen units (the viewport's): what
    /// `ctx.safe_area()` and a `UiRoot` read (v0.5 H2, ADR-122).
    pub fn safe_area(&self) -> Rect {
        crate::safe_area::safe_rect(
            self.viewport,
            self.window,
            self.window_insets(),
            self.screen_camera(),
        )
    }

    /// Ask the window to stay this way up (the project's `orientation`,
    /// v0.5 H2): sent with the first frame's requests. A web page asks
    /// the screen in fullscreen; a desktop window ignores it.
    pub fn with_orientation(mut self, orientation: ember_core::Orientation) -> Self {
        if orientation != ember_core::Orientation::Any {
            self.tree
                .request_platform(ember_core::PlatformRequest::Orientation(orientation));
        }
        self
    }

    /// The pretend phone over the whole window, if there is one.
    fn draw_preview(&mut self) {
        let Some((preview, _)) = self.preview else {
            return;
        };
        let screen = Rect::new(0.0, 0.0, self.window.x, self.window.y);
        let insets = self.window_insets();
        let corner = preview.corner_radius((self.window.x, self.window.y));
        self.rendering.set_camera(Camera2d::IDENTITY);
        crate::safe_area::draw_phone_frame(&mut self.rendering, screen, insets, corner);
    }

    /// Swap the action map at runtime (rebinding), or
    /// drop it with `None`. Held actions start over: one held across
    /// the swap reads as pressed again on the next frame.
    pub fn set_action_map(&mut self, map: Option<ActionMap>) {
        self.base_actions = map.clone();
        self.tree.set_action_map(map.clone());
        self.actions = map.map(ActionResolver::new);
        // The running scene's own actions go over it again.
        self.actions_scene = None;
        self.sync_scene_actions();
    }

    /// The actions file of a scene: `scenes/forest.escene` brings
    /// `scenes/forest.actions.ron` (v0.5 E1).
    pub fn scene_actions_path(scene: &str) -> String {
        let stem = scene.strip_suffix(".escene").unwrap_or(scene);
        format!("{stem}.actions.ron")
    }

    /// When the running scene changed: lay its own actions file, if it
    /// has one, over the project's map (v0.5 E1). A test scene brings
    /// the dev keys it needs without editing the project's actions.
    fn sync_scene_actions(&mut self) {
        // Looked for once the loop can read files.
        if self.assets.is_none() {
            return;
        }
        let scene = self.tree.scene_path().map(str::to_string);
        if self.actions_scene.as_ref() == Some(&scene) {
            return;
        }
        self.actions_scene = Some(scene.clone());
        let own = scene
            .zip(self.assets.as_deref())
            .and_then(|(scene, assets)| {
                let path = Self::scene_actions_path(&scene);
                if !assets.exists(&path) {
                    return None;
                }
                match assets
                    .read_text(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|t| ActionMap::from_ron(&t).map_err(|e| e.to_string()))
                {
                    Ok(map) => Some(map),
                    Err(e) => {
                        ember_core::log_warn!("warning: {path}: {e}; the project's actions only");
                        None
                    }
                }
            });
        let map = match (&self.base_actions, own) {
            (Some(base), Some(own)) => Some(base.merged(&own)),
            (None, Some(own)) => Some(own),
            (base, None) => base.clone(),
        };
        let same = match (&self.actions, &map) {
            (Some(r), Some(m)) => r.map() == m,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.tree.set_action_map(map.clone());
            self.actions = map.map(ActionResolver::new);
        }
    }

    pub fn action_map(&self) -> Option<&ActionMap> {
        self.actions.as_ref().map(ActionResolver::map)
    }

    /// Make the viewport track the window: each `resize` sets it to
    /// `(0, 0, width, height)`, so a game that lays itself out on the
    /// window size reads that size from `RenderingServer::viewport` (from
    /// the next frame on). Ignored while a virtual resolution is set,
    /// whose canvas stays the viewport.
    pub fn with_viewport_following_window(mut self) -> Self {
        self.viewport_follows_window = true;
        self
    }

    /// Draw on a fixed `width` × `height` canvas, letterboxed into the
    /// window with black bars (ADR-041). Nodes see that canvas as their
    /// viewport, and mouse and touch positions arrive in its coordinates.
    pub fn with_virtual_resolution(mut self, width: f32, height: f32) -> Self {
        self.set_virtual_resolution(Some(VirtualResolution {
            size: Vec2::new(width, height),
            bars: Color::BLACK,
        }));
        self
    }

    pub fn set_virtual_resolution(&mut self, virtual_resolution: Option<VirtualResolution>) {
        self.virtual_resolution = virtual_resolution;
        self.fit_canvas();
    }

    /// What a window of another shape shows (v0.4 H2): with `Taller` or
    /// `Wider` the viewport itself grows, and nodes read it as ever.
    /// Only with a virtual resolution.
    pub fn with_canvas_fit(mut self, fit: CanvasFit) -> Self {
        self.fit = fit;
        self.fit_canvas();
        self
    }

    /// How the canvas is scaled into the window (v0.5 A5): any size
    /// (`Fit`, the default), or the biggest whole number of window pixels
    /// per canvas pixel (`Integer`). Only with a virtual resolution.
    pub fn with_canvas_scale(mut self, scale: CanvasScale) -> Self {
        self.canvas_scale = scale;
        self
    }

    /// Where the canvas lands in the window, bars around it.
    fn canvas_rect(&self, size: Vec2) -> Rect {
        match self.canvas_scale {
            CanvasScale::Fit => Camera2d::letterbox_rect(self.window, size),
            CanvasScale::Integer => Camera2d::letterbox_integer_rect(self.window, size),
        }
    }

    /// Name keys by the letters they type on the player's keyboard, not
    /// by where they sit: an app's shortcuts (Cmd+Z is the key that types
    /// `z`, on AZERTY too). Games keep physical keys. The physical ones
    /// stay in `Input::physical` (v0.4.2).
    pub fn with_typed_keys(mut self) -> Self {
        self.key_layout = Some(ember_input::KeyLayout::new());
        self
    }

    /// The most `fit` grows the canvas to, `(width, height)`: past it
    /// the window shows bars, or the backdrop (v0.5). A side under the
    /// virtual resolution's counts as that side.
    pub fn with_max_canvas(mut self, max: Option<(f32, f32)>) -> Self {
        self.max_canvas = max.map(|(w, h)| Vec2::new(w, h));
        self.fit_canvas();
        self
    }

    /// Draw the canvas at one pixel per unit, then grow it with every
    /// pixel sharp: pixel art (v0.4 L1). Only with a virtual resolution;
    /// a backend without off-screen pictures draws as before.
    pub fn with_sharp_pixels(mut self, on: bool) -> Self {
        self.sharp_pixels = on;
        self
    }

    /// With sharp pixels: the canvas's picture takes this many pixels to
    /// a unit, each way.
    pub fn with_picture_scale(mut self, scale: u32) -> Self {
        self.picture_scale = scale.max(1);
        self
    }

    /// The picture behind the canvas, filling the window, loaded through
    /// the loop's `AssetServer`: what the bars show (v0.4 H2).
    pub fn with_backdrop(mut self, path: Option<&str>) -> Self {
        self.backdrop = path.map(str::to_string);
        self
    }

    /// The canvas drawn now: the virtual resolution, grown as `fit` says.
    fn canvas_size(&self) -> Option<Vec2> {
        let size = self.virtual_resolution?.size;
        let (w, h) = self.fit.canvas_within(
            (size.x, size.y),
            (self.window.x, self.window.y),
            self.max_canvas.map(|m| (m.x, m.y)),
        );
        Some(Vec2::new(w, h))
    }

    /// The viewport follows the canvas.
    fn fit_canvas(&mut self) {
        if let Some(size) = self.canvas_size() {
            self.viewport = Rect::new(0.0, 0.0, size.x, size.y);
        }
    }

    fn load_backdrop(&mut self) {
        let (Some(path), Some(assets)) = (&self.backdrop, &self.assets) else {
            return;
        };
        match assets.texture(path, &mut self.rendering) {
            Ok(t) => self.backdrop_texture = Some(t),
            Err(e) => ember_core::log_warn!("⚠️  backdrop {path}: {e}"),
        }
    }

    /// The backdrop, covering the window from its middle.
    fn draw_backdrop(&mut self) {
        let Some(t) = &self.backdrop_texture else {
            return;
        };
        let t = t.get();
        let size = Vec2::new(t.width as f32, t.height as f32);
        let scale = (self.window / size).max_element();
        let shown = size * scale;
        let at = (self.window - shown) / 2.0;
        self.rendering.draw_sprite(
            t.id,
            Rect::new(at.x, at.y, shown.x, shown.y),
            None,
            Color::WHITE,
        );
    }

    pub fn virtual_resolution(&self) -> Option<VirtualResolution> {
        self.virtual_resolution
    }

    pub fn window_size(&self) -> Vec2 {
        self.window
    }

    /// The camera that maps the canvas onto the window: the letterbox
    /// with a virtual resolution, else the identity.
    pub fn screen_camera(&self) -> Camera2d {
        match self.canvas_size() {
            Some(size) => {
                let r = self.canvas_rect(size);
                Camera2d::placing_origin_at(
                    Vec2::new(r.x, r.y),
                    (r.w / size.x).max(f32::MIN_POSITIVE),
                )
            }
            None => Camera2d::IDENTITY,
        }
    }

    pub fn input_mut(&mut self) -> &mut Input {
        self.input_changed = true;
        &mut self.input
    }

    /// Give `steps` this frame's input, once. Both passes call it, so a
    /// frame with no physics step is not lost.
    fn feed_steps(&mut self) {
        if std::mem::take(&mut self.input_changed) {
            self.steps.feed(&self.input);
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }

    pub fn rendering(&self) -> &R {
        &self.rendering
    }

    pub fn rendering_mut(&mut self) -> &mut R {
        &mut self.rendering
    }

    pub fn physics_mut(&mut self) -> &mut LinearPhysics {
        &mut self.physics
    }

    pub fn audio(&self) -> &A {
        &self.audio
    }

    pub fn audio_mut(&mut self) -> &mut A {
        &mut self.audio
    }

    /// Make the next `process` return `false`.
    pub fn request_quit(&mut self) {
        self.quit = true;
    }
}

impl<R: RenderingServer, A: AudioServer> MainLoop for SceneLoop<R, A> {
    fn init(&mut self) -> bool {
        self.load_backdrop();
        // How long the game was closed, before any `ready` asks.
        let left_at = self
            .app_storage
            .as_ref()
            .and_then(|store| store.load::<f64>(APP_LAST_SEEN_KEY));
        if let Some(left_at) = left_at {
            self.tree.app_life_mut().started_after(left_at);
        }
        self.stamp_last_seen();
        let mut servers = Servers {
            rendering: &mut self.rendering,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: self.scripts.as_deref(),
        };
        self.tree.flush(&mut servers);
        self.apply_scene_change();
        self.sync_scene_actions();
        true
    }

    fn process(&mut self, dt: f32) -> bool {
        self.feed_steps();
        self.run_app_events();
        self.app_since_stamp += dt;
        if self.app_since_stamp >= APP_STAMP_EVERY {
            self.stamp_last_seen();
        }
        self.tree.touch_controls_mut().advance(dt);
        let safe = self.safe_area();
        self.tree
            .set_safe_area((safe != self.viewport).then_some(safe));
        let mut servers = Servers {
            rendering: &mut self.rendering,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: self.scripts.as_deref(),
        };
        self.tree.process(&mut servers, dt);
        // The frame boundary: the new scene is readied before `draw`.
        self.apply_scene_change();
        self.record_frame(dt);
        !(self.quit || self.tree.quit_requested())
    }

    /// The tree's script errors (`NodeTree::take_script_errors`).
    fn take_errors(&mut self) -> Vec<String> {
        self.tree.take_script_errors()
    }

    /// The tree's script warnings (`NodeTree::take_script_warnings`).
    fn take_warnings(&mut self) -> Vec<String> {
        self.tree.take_script_warnings()
    }

    /// The tree's window requests (`NodeTree::take_platform_requests`).
    fn take_requests(&mut self) -> Vec<ember_core::PlatformRequest> {
        self.tree.take_platform_requests()
    }

    /// Nodes read the input of [`StepInput`]: a press is seen by exactly
    /// one step, whatever the display's rate (ADR-088).
    fn physics_process(&mut self, fixed_dt: f32) {
        self.feed_steps();
        let mut servers = Servers {
            rendering: &mut self.rendering,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: self.steps.input(),
            assets: self.assets.as_deref(),
            scripts: self.scripts.as_deref(),
        };
        self.tree.physics_process(&mut servers, fixed_dt);
        self.steps.stepped();
        self.steps_in_frame += 1;
    }

    fn draw(&mut self) {
        self.rendering.begin_frame(self.viewport);
        if let (Some(v), Some(size)) = (self.virtual_resolution, self.canvas_size()) {
            let rect = self.canvas_rect(size);
            // Bars first; the canvas is drawn over them, clipped to it.
            self.rendering.set_clear_color(v.bars);
            self.draw_backdrop();
            let (w, h) = (size.x as u32, size.y as u32);
            let scale = self.picture_scale;
            if self.sharp_pixels
                && self
                    .rendering
                    .begin_scaled_picture(Picture::Canvas, w, h, scale, v.bars)
            {
                // A snapped camera with smooth scrolling: the world's
                // picture is shown moved by the part of a pixel the snap
                // took, and the screen space is drawn after it, still.
                let shift = self
                    .tree
                    .view()
                    .filter(|view| view.snap && view.smooth)
                    .map(|view| view.pixel_remainder(size));
                if let Some(rem) = shift {
                    let world = self.draw_tree_pass(DrawPass::World);
                    self.rendering.end_picture();
                    let scale = rect.w / size.x;
                    let moved = Rect::new(
                        rect.x - (rem.x * scale).round(),
                        rect.y - (rem.y * scale).round(),
                        rect.w,
                        rect.h,
                    );
                    self.rendering.push_clip_rect(rect);
                    self.rendering.draw_picture(Picture::Canvas, moved);
                    self.rendering.set_camera(self.screen_camera());
                    let screen = self.draw_tree_pass(DrawPass::Screen);
                    self.close_profile((world.0 + screen.0, world.1 + screen.1));
                    self.rendering.set_camera(Camera2d::IDENTITY);
                    self.rendering.pop_clip_rect();
                    self.draw_preview();
                    self.draw_dev_console();
                    self.rendering.end_frame();
                    self.audio.flush();
                    return;
                }
                self.draw_tree();
                self.rendering.end_picture();
                self.rendering.draw_picture(Picture::Canvas, rect);
                self.draw_preview();
                self.draw_dev_console();
                self.rendering.end_frame();
                self.audio.flush();
                return;
            }
            self.rendering.set_camera(self.screen_camera());
            self.rendering.push_clip_rect(rect);
            if self.backdrop_texture.is_some() {
                // The canvas hides it: a scene may leave gaps.
                let canvas = Rect::new(0.0, 0.0, size.x, size.y);
                self.rendering.draw_rect(canvas, v.bars);
            }
        }
        self.draw_tree();
        if self.virtual_resolution.is_some() {
            self.rendering.pop_clip_rect();
            self.rendering.set_camera(Camera2d::IDENTITY);
        }
        self.draw_preview();
        self.draw_dev_console();
        self.rendering.end_frame();
        self.audio.flush();
    }

    fn finalize(&mut self) {
        self.stamp_last_seen();
        self.tree.clear();
    }

    fn set_safe_insets(&mut self, insets: Insets) {
        self.platform_insets = insets.sanitized();
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.window = Vec2::new(width, height);
        self.fit_canvas();
        if self.viewport_follows_window && self.virtual_resolution.is_none() {
            self.viewport = Rect::new(0.0, 0.0, width, height);
        }
    }
}

impl<R: RenderingServer, A: AudioServer> InputSink for SceneLoop<R, A> {
    /// With a virtual resolution, mouse and touch positions are mapped
    /// from window pixels to canvas coordinates. Then, with an action
    /// map, `input.actions` is filled (swipe distances are therefore in
    /// canvas units). Touch controls and gestures are routed in between
    /// (`touch::route_touch_input`).
    fn set_input(&mut self, mut input: Input) {
        if let Some(layout) = &mut self.key_layout {
            layout.apply(&mut input);
        }
        // The dev console takes its keys first (D2): none reach the game.
        let lines = match self.dev_console.as_mut() {
            Some(console) => console.take_input(&mut input),
            None => Vec::new(),
        };
        if self.virtual_resolution.is_some() {
            let camera = self.screen_camera();
            input.mouse_pos = camera.screen_to_world(input.mouse_pos);
            for touch in &mut input.touch_points {
                touch.position = camera.screen_to_world(touch.position);
            }
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.input(&input);
        }
        // Touch controls take their fingers and hold their actions; the
        // other fingers make gestures (v0.5 H1, ADR-115).
        crate::touch::route_touch_input(
            self.tree.touch_controls_mut(),
            &mut input,
            &mut self.actions,
        );
        self.tree.app_life_mut().observe(input.app);
        self.input = input;
        self.input_changed = true;
        for line in lines {
            let reply = self.run_console(&line);
            if let Some(console) = self.dev_console.as_mut() {
                console.record(&line, &reply);
            }
        }
    }
}
