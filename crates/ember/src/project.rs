//! Run a game from its project folder (ADR-067).
//!
//! A project folder holds `game.eproject` (see
//! [`assets::project`](crate::assets::project)), its scenes and its
//! assets. [`run_project`] opens the window the project describes and
//! plays its main scene with the engine's built-in classes plus the ones
//! the game registers:
//!
//! ```no_run
//! fn main() {
//!     ember::run_project(env!("CARGO_MANIFEST_DIR"), |_classes| {
//!         // classes.register_node::<Player>();
//!     });
//! }
//! ```
//!
//! [`ProjectRun`] does the same with one more hook, on the tree once the
//! main scene is built (to add a persistent node, for example).
//! [`LoadedProject`] is the headless half: the tree, classes and action
//! map, ready for a [`SceneLoop`] on any servers (mocks in tests).
//!
//! A folder is read from the disk, so it is for native development.
//! A game that ships (or builds for the web) embeds its project files
//! and runs them with [`ProjectRun::embedded`].

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use ember_assets::project::{OpenProject, ProjectSource};
use ember_assets::{AssetError, AssetServer};
use ember_core::math::Rect;
use ember_core::{ClassDB, Image};
use ember_input::ActionMap;
use ember_render_macroquad::{WindowConfig, WindowIcon};
use ember_scene::{NodeTree, PackedScene, SceneError, SceneLoop, SceneSource, register_builtin};
use ember_servers::{AudioServer, RenderingServer};

pub use ember_assets::project::{DirSource, MemorySource, PROJECT_FILE, Project, ProjectWindow};

/// Why a project could not be loaded.
#[derive(Debug)]
pub enum ProjectError {
    /// The project file or a file it names: missing, unreadable, invalid.
    Asset(AssetError),
    /// The main scene did not parse or build.
    Scene(SceneError),
    /// The action map did not parse.
    Actions(String),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Asset(e) => write!(f, "{e}"),
            Self::Scene(e) => write!(f, "main scene: {e}"),
            Self::Actions(e) => write!(f, "action map: {e}"),
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<AssetError> for ProjectError {
    fn from(e: AssetError) -> Self {
        Self::Asset(e)
    }
}

impl From<SceneError> for ProjectError {
    fn from(e: SceneError) -> Self {
        Self::Scene(e)
    }
}

/// A project read and its main scene built, not yet running.
pub struct LoadedProject {
    pub project: Project,
    /// The built-in classes plus the game's.
    pub classes: Arc<ClassDB>,
    /// The main scene, as the tree's root.
    pub tree: NodeTree,
    pub actions: Option<ActionMap>,
    pub icon: Option<Image>,
}

impl LoadedProject {
    /// Read the project from `source`, register the built-in classes and
    /// then `register`'s, and build the main scene as the root.
    /// `instances` resolves `instance:` entries in the main scene (an
    /// `AssetServer` over the same folder); without it they fail.
    pub fn load(
        source: &dyn ProjectSource,
        instances: Option<&dyn SceneSource>,
        register: impl FnOnce(&mut ClassDB),
    ) -> Result<Self, ProjectError> {
        let OpenProject {
            project,
            main_scene,
            actions,
            icon,
        } = ember_assets::project::Project::open(source)?;
        let actions = actions
            .map(|text| ActionMap::from_ron(&text))
            .transpose()
            .map_err(|e| ProjectError::Actions(e.to_string()))?;

        let mut classes = ClassDB::new();
        register_builtin(&mut classes);
        register(&mut classes);

        let scene = PackedScene::from_ron(&main_scene)
            .map_err(|e| ProjectError::Scene(with_path(&project.main_scene, e)))?;
        let mut tree = NodeTree::new();
        let root = match instances {
            Some(source) => scene.instantiate_with(&classes, source, &mut tree),
            None => scene.instantiate(&classes, &mut tree),
        }
        .map_err(|e| ProjectError::Scene(with_path(&project.main_scene, e)))?;
        tree.set_root(root);

        Ok(Self {
            project,
            classes: Arc::new(classes),
            tree,
            actions,
            icon,
        })
    }

    /// The window the project asks for.
    pub fn window_config(&self) -> WindowConfig {
        let w = &self.project.window;
        let mut config = WindowConfig::new(self.project.title(), w.width as i32, w.height as i32)
            .resizable(w.resizable)
            .high_dpi(w.high_dpi);
        if let Some(icon) = &self.icon {
            config = config.with_icon(window_icon(icon));
        }
        config
    }

    /// The loop that plays the project on `rendering` and `audio`: the
    /// classes for scene changes, the action map, and the virtual
    /// resolution if the project has one (else the viewport follows the
    /// window).
    pub fn scene_loop<R: RenderingServer, A: AudioServer>(
        self,
        rendering: R,
        audio: A,
    ) -> SceneLoop<R, A> {
        let w = &self.project.window;
        let (vw, vh) = w
            .virtual_resolution
            .map_or((w.width as f32, w.height as f32), |(x, y)| {
                (x as f32, y as f32)
            });
        let mut game = SceneLoop::new(self.tree, rendering, audio, Rect::new(0.0, 0.0, vw, vh))
            .with_class_db(self.classes);
        if let Some(map) = self.actions {
            game = game.with_action_map(map);
        }
        if w.virtual_resolution.is_some() {
            game.with_virtual_resolution(vw, vh)
        } else {
            game.with_viewport_following_window()
        }
    }
}

/// A `SceneError` that says which file it came from.
fn with_path(path: &str, e: SceneError) -> SceneError {
    match e {
        SceneError::Parse(m) => SceneError::Parse(format!("{path}: {m}")),
        other => other,
    }
}

/// `image` at 16, 32 and 64 pixels square, each pixel the average of
/// the source pixels it covers.
pub fn window_icon(image: &Image) -> WindowIcon {
    WindowIcon {
        small: scaled(image, 16),
        medium: scaled(image, 32),
        big: scaled(image, 64),
    }
}

fn scaled(image: &Image, side: u32) -> Image {
    let (w, h) = (image.width().max(1), image.height().max(1));
    let src = image.as_bytes();
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        let (y0, y1) = span(y, side, h);
        for x in 0..side {
            let (x0, x1) = span(x, side, w);
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * image.width() + sx) * 4) as usize;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u32::from(src.get(i + c).copied().unwrap_or(0));
                    }
                }
            }
            let n = (x1 - x0) * (y1 - y0);
            out.extend(sum.map(|s| (s / n.max(1)) as u8));
        }
    }
    Image::from_rgba8(side, side, out).expect("side × side × 4 bytes")
}

/// The source pixels `[start, end)` that target pixel `i` of `side`
/// covers, at least one.
fn span(i: u32, side: u32, len: u32) -> (u32, u32) {
    let start = (i * len / side).min(len - 1);
    let end = ((i + 1) * len / side).clamp(start + 1, len);
    (start, end)
}

type ClassHook = Box<dyn FnOnce(&mut ClassDB)>;
type TreeHook = Box<dyn FnOnce(&mut NodeTree)>;

/// [`run_project`] with a hook on the tree as well.
/// Where a [`ProjectRun`] reads the project.
enum Origin {
    /// A folder on the disk.
    Dir(PathBuf),
    /// Files built into the game (`include_str!`): a released binary
    /// needs no folder next to it, and the web build has none.
    Embedded(MemorySource),
}

pub struct ProjectRun {
    origin: Origin,
    classes: Option<ClassHook>,
    tree: Option<TreeHook>,
}

impl ProjectRun {
    /// The project in the folder `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::from_origin(Origin::Dir(root.into()))
    }

    /// The project held in `files` (paths relative to the project
    /// folder, `game.eproject` among them). With no folder there is no
    /// `AssetServer`: scene changes go through scenes the game embeds.
    pub fn embedded(files: MemorySource) -> Self {
        Self::from_origin(Origin::Embedded(files))
    }

    fn from_origin(origin: Origin) -> Self {
        Self {
            origin,
            classes: None,
            tree: None,
        }
    }

    /// Register the game's classes, after the built-in ones.
    pub fn classes(mut self, register: impl FnOnce(&mut ClassDB) + 'static) -> Self {
        self.classes = Some(Box::new(register));
        self
    }

    /// Change the tree once the main scene is its root, before `ready`.
    pub fn tree(mut self, setup: impl FnOnce(&mut NodeTree) + 'static) -> Self {
        self.tree = Some(Box::new(setup));
        self
    }

    /// Load the project and run the hooks. From a folder, the
    /// `AssetServer` over it resolves `instance:` entries and scene
    /// changes by path.
    pub fn load(self) -> Result<(LoadedProject, Option<AssetServer>), ProjectError> {
        let register = self.classes;
        let register = |db: &mut ClassDB| {
            if let Some(register) = register {
                register(db);
            }
        };
        let (mut loaded, assets) = match &self.origin {
            Origin::Dir(root) => {
                let assets = AssetServer::new(root)?;
                let loaded = LoadedProject::load(&DirSource::new(root), Some(&assets), register)?;
                (loaded, Some(assets))
            }
            Origin::Embedded(files) => (LoadedProject::load(files, None, register)?, None),
        };
        if let Some(setup) = self.tree {
            setup(&mut loaded.tree);
        }
        Ok((loaded, assets))
    }

    /// Open the window and play. A project that does not load ends the
    /// program with the reason.
    pub fn run(self) {
        let place = match &self.origin {
            Origin::Dir(root) => format!("in {}", root.display()),
            Origin::Embedded(_) => "built into the game".to_string(),
        };
        let (loaded, assets) = match self.load() {
            Ok(ok) => ok,
            Err(e) => {
                eprintln!("ember: cannot run the project {place}: {e}");
                std::process::exit(1);
            }
        };
        let config = loaded.window_config();
        let mut game = loaded.scene_loop(
            ember_render_macroquad::MacroquadRenderer::new(),
            ember_audio_macroquad::MacroquadAudio::new(),
        );
        if let Some(assets) = assets {
            game = game.with_assets(assets);
        }
        ember_render_macroquad::run_window_with(config, game);
    }
}

/// Run the project in the folder `root`, with the built-in classes and
/// those `register` adds (ADR-067).
pub fn run_project(root: impl Into<PathBuf>, register: impl FnOnce(&mut ClassDB) + 'static) {
    ProjectRun::new(root).classes(register).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::{MockAudio, MockRenderer};

    const SCENE: &str = r#"(
    format: 1,
    uid: "uid://test_main",
    nodes: [
        (name: "World", class: "Node2D", properties: {}),
        (name: "Map", class: "TileMap", parent: ".", properties: {}),
    ],
)"#;

    fn source(project: &str) -> MemorySource {
        MemorySource::new()
            .with(PROJECT_FILE, project)
            .with("scenes/main.escene", SCENE)
            .with(
                "actions.ron",
                r#"(actions: [(name: "jump", keys: [Space])])"#,
            )
    }

    #[test]
    fn the_main_scene_becomes_the_root_with_the_builtin_classes() {
        let src =
            source(r#"(name: "Coin Run", slug: "coin-run", main_scene: "scenes/main.escene")"#);
        let p = LoadedProject::load(&src, None, |_| {}).unwrap();
        let root = p.tree.root().unwrap();
        assert_eq!(p.tree.get(root).unwrap().name(), "World");
        assert!(p.tree.find(root, "Map").is_some());
        assert!(p.actions.is_none());
        let config = p.window_config();
        assert_eq!(
            (config.title.as_str(), config.width, config.height),
            ("Coin Run", 800, 600)
        );
    }

    #[test]
    fn the_project_sets_actions_window_and_canvas() {
        let src = source(
            r#"(name: "A", slug: "a", main_scene: "scenes/main.escene", actions: Some("actions.ron"),
                window: (title: Some("A!"), width: 1280, height: 720, virtual_resolution: Some((320, 180)), high_dpi: true, resizable: false))"#,
        );
        let p = LoadedProject::load(&src, None, |_| {}).unwrap();
        assert!(p.actions.is_some());
        let config = p.window_config();
        assert_eq!(config.title, "A!");
        assert!(config.high_dpi && !config.resizable);
        let game = p.scene_loop(MockRenderer::new(), MockAudio::new());
        let vr = game.virtual_resolution().unwrap();
        assert_eq!(vr.size, glam::Vec2::new(320.0, 180.0));
        assert!(game.action_map().is_some());
    }

    /// A game class, written out by hand (`#[derive(Node)]` names
    /// `::ember`, which this crate cannot see as itself).
    #[derive(Default)]
    struct Player {
        name: String,
    }

    impl ember_core::Object for Player {
        fn class_name() -> &'static str {
            "Player"
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    impl ember_scene::NodeName for Player {
        fn name(&self) -> &str {
            &self.name
        }
        fn set_name(&mut self, name: String) {
            self.name = name;
        }
    }

    impl ember_scene::Node for Player {}

    #[test]
    fn the_game_registers_its_classes_after_the_builtin_ones() {
        let src = source(r#"(name: "A", slug: "a", main_scene: "scenes/main.escene")"#).with(
            "scenes/main.escene",
            r#"(format: 1, uid: "uid://test_hero", nodes: [(name: "World", class: "Node2D", properties: {}), (name: "Hero", class: "Player", parent: ".", properties: {})])"#,
        );
        let err = LoadedProject::load(&src, None, |_| {}).err().unwrap();
        assert!(matches!(err, ProjectError::Scene(_)), "{err}");
        let p = LoadedProject::load(&src, None, |db| {
            ember_scene::ClassDbNodes::register_node::<Player>(db);
        })
        .unwrap();
        let root = p.tree.root().unwrap();
        let hero = p.tree.find(root, "Hero").unwrap();
        assert!(p.tree.get(hero).unwrap().as_any().is::<Player>());
    }

    #[test]
    fn errors_name_the_file() {
        let bad_scene = source(r#"(name: "A", slug: "a", main_scene: "scenes/main.escene")"#)
            .with("scenes/main.escene", "(nodes: oops");
        let err = LoadedProject::load(&bad_scene, None, |_| {})
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("scenes/main.escene"), "{err}");

        let bad_actions = source(
            r#"(name: "A", slug: "a", main_scene: "scenes/main.escene", actions: Some("actions.ron"))"#,
        )
        .with("actions.ron", "nope");
        let err = LoadedProject::load(&bad_actions, None, |_| {})
            .err()
            .unwrap();
        assert!(matches!(err, ProjectError::Actions(_)));
    }

    #[test]
    fn the_icon_is_scaled_to_the_three_sizes() {
        let mut image = Image::new(128, 128);
        image.set_pixel(0, 0, ember_core::Color::WHITE);
        let icon = window_icon(&image);
        assert_eq!(
            (icon.small.width(), icon.medium.width(), icon.big.width()),
            (16, 32, 64)
        );
        // The white pixel is one of the 2×2 pixels the big icon's first
        // pixel covers: a quarter of its brightness.
        assert_eq!(icon.big.as_bytes()[0], 63);
        let tiny = window_icon(&Image::new(8, 8));
        assert_eq!(tiny.big.as_bytes().len(), 64 * 64 * 4);
    }
}
