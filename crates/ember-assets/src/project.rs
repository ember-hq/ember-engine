//! A game as a project folder (ADR-067): `game.eproject` at its root
//! names the game, its window, its first scene and its action map.
//!
//! ```text
//! <game>/
//!   game.eproject     this file (RON)
//!   scenes/*.escene   the trees
//!   assets/           textures, sounds, fonts, tile sets
//!   actions.ron       the input action map (ADR-052)
//! ```
//!
//! Paths in the file are relative to the folder, `/`-separated, with no
//! `.` or `..`. A [`ProjectSource`] reads the folder: [`DirSource`] from
//! the disk, [`MemorySource`] from files already in memory (tests, and
//! the web, where there is no filesystem). [`Project::open`] reads the
//! project file and the files it names; building the tree from them is
//! the facade's job (`ember::run_project`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use ember_core::Image;

use crate::AssetError;
use crate::asset::decode_png;
use crate::server::normalize;

/// The project file's name, at the folder's root.
pub const PROJECT_FILE: &str = "game.eproject";

/// The version of the project format this build reads and writes.
pub const PROJECT_FORMAT: u32 = 1;

/// The contents of `game.eproject`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// The project format; [`PROJECT_FORMAT`] today.
    #[serde(default = "default_format")]
    pub format: u32,
    /// The game's name, as players read it.
    pub name: String,
    /// Lowercase letters, digits and `-`: save files and builds use it.
    pub slug: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub window: ProjectWindow,
    /// The `.escene` the game starts on.
    pub main_scene: String,
    /// The action map (`.ron`, ADR-052), if the game has one.
    #[serde(default)]
    pub actions: Option<String>,
    /// The window icon (`.png`), if any.
    #[serde(default)]
    pub icon: Option<String>,
}

/// How the game's window opens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectWindow {
    /// The title bar; the project's `name` when `None`.
    pub title: Option<String>,
    pub width: u32,
    pub height: u32,
    /// Draw on a fixed canvas, letterboxed into the window (ADR-041).
    pub virtual_resolution: Option<(u32, u32)>,
    pub high_dpi: bool,
    pub resizable: bool,
}

impl Default for ProjectWindow {
    fn default() -> Self {
        Self {
            title: None,
            width: 800,
            height: 600,
            virtual_resolution: None,
            high_dpi: false,
            resizable: true,
        }
    }
}

fn default_format() -> u32 {
    PROJECT_FORMAT
}

fn default_version() -> String {
    "0.1.0".into()
}

impl Project {
    /// A project named `name` starting on `main_scene`, with the default
    /// window.
    pub fn new(name: &str, slug: &str, main_scene: &str) -> Self {
        Self {
            format: PROJECT_FORMAT,
            name: name.into(),
            slug: slug.into(),
            version: default_version(),
            window: ProjectWindow::default(),
            main_scene: main_scene.into(),
            actions: None,
            icon: None,
        }
    }

    /// Parse and [`validate`](Self::validate) a project file.
    pub fn from_ron(text: &str) -> Result<Self, AssetError> {
        let project: Self =
            ron::from_str(text).map_err(|e| AssetError::Parse(format!("{PROJECT_FILE}: {e}")))?;
        project.validate()?;
        Ok(project)
    }

    /// The project file's text (`\n` line ends on every platform).
    pub fn to_ron(&self) -> String {
        let mut text = ron::ser::to_string_pretty(
            self,
            ron::ser::PrettyConfig::default().new_line("\n".into()),
        )
        .expect("a project serializes");
        text.push('\n');
        text
    }

    /// The window's title: `window.title`, else the name.
    pub fn title(&self) -> &str {
        self.window.title.as_deref().unwrap_or(&self.name)
    }

    /// Check what the file can get wrong on its own: the format, the
    /// slug, the window size, and that each path is relative and has the
    /// right extension. Whether the files exist is [`Project::open`]'s.
    pub fn validate(&self) -> Result<(), AssetError> {
        let bad = |m: String| Err(AssetError::Parse(format!("{PROJECT_FILE}: {m}")));
        if self.format == 0 || self.format > PROJECT_FORMAT {
            return bad(format!(
                "format {} (this build reads up to {PROJECT_FORMAT})",
                self.format
            ));
        }
        if self.name.trim().is_empty() {
            return bad("`name` is empty".into());
        }
        if !is_slug(&self.slug) {
            return bad(format!(
                "`slug` {:?} must be lowercase letters, digits and `-`",
                self.slug
            ));
        }
        let w = &self.window;
        if w.width == 0 || w.height == 0 {
            return bad("the window needs a width and a height".into());
        }
        if let Some((vw, vh)) = w.virtual_resolution
            && (vw == 0 || vh == 0)
        {
            return bad("`virtual_resolution` needs a width and a height".into());
        }
        check_path("main_scene", &self.main_scene, "escene")?;
        if let Some(p) = &self.actions {
            check_path("actions", p, "ron")?;
        }
        if let Some(p) = &self.icon {
            check_path("icon", p, "png")?;
        }
        Ok(())
    }

    /// Read `game.eproject` from `source`, then the files it names: the
    /// main scene's text, the action map's text and the icon.
    pub fn open(source: &dyn ProjectSource) -> Result<OpenProject, AssetError> {
        let project = Self::from_ron(&source.read_text(PROJECT_FILE)?)?;
        let main_scene = source.read_text(&project.main_scene)?;
        let actions = match &project.actions {
            Some(p) => Some(source.read_text(p)?),
            None => None,
        };
        let icon = match &project.icon {
            Some(p) => Some(
                decode_png(&source.read(p)?).map_err(|e| AssetError::Parse(format!("{p}: {e}")))?,
            ),
            None => None,
        };
        Ok(OpenProject {
            project,
            main_scene,
            actions,
            icon,
        })
    }
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn check_path(field: &str, path: &str, ext: &str) -> Result<(), AssetError> {
    if path.contains('\\') {
        return Err(AssetError::Parse(format!(
            "{PROJECT_FILE}: `{field}` {path:?} must use `/`, on every platform"
        )));
    }
    let key = normalize(path).map_err(|_| {
        AssetError::Parse(format!(
            "{PROJECT_FILE}: `{field}` {path:?} must be relative, with no `.` or `..`"
        ))
    })?;
    if key != path {
        return Err(AssetError::Parse(format!(
            "{PROJECT_FILE}: `{field}` {path:?} must use `/` (write {key:?})"
        )));
    }
    let ok = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext));
    if !ok {
        return Err(AssetError::Parse(format!(
            "{PROJECT_FILE}: `{field}` {path:?} must be a .{ext} file"
        )));
    }
    Ok(())
}

/// A project file and the files it names, read.
#[derive(Debug, Clone)]
pub struct OpenProject {
    pub project: Project,
    /// The main scene's `.escene` text.
    pub main_scene: String,
    /// The action map's text, if the project names one.
    pub actions: Option<String>,
    /// The icon, decoded, if the project names one.
    pub icon: Option<Image>,
}

/// Where a project's files are read from. Paths are the project's own:
/// relative to its folder, `/`-separated.
pub trait ProjectSource {
    fn read(&self, path: &str) -> Result<Vec<u8>, AssetError>;

    /// [`read`](Self::read) as UTF-8.
    fn read_text(&self, path: &str) -> Result<String, AssetError> {
        String::from_utf8(self.read(path)?)
            .map_err(|_| AssetError::Parse(format!("{path}: not UTF-8")))
    }
}

/// A project folder on the disk.
#[derive(Debug, Clone)]
pub struct DirSource {
    root: PathBuf,
}

impl DirSource {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl ProjectSource for DirSource {
    fn read(&self, path: &str) -> Result<Vec<u8>, AssetError> {
        let key = normalize(path)?;
        std::fs::read(self.root.join(&key)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => AssetError::NotFound(key),
            _ => AssetError::Io(format!("{key}: {e}")),
        })
    }
}

/// A project held in memory: path → bytes.
#[derive(Debug, Clone, Default)]
pub struct MemorySource {
    files: HashMap<String, Vec<u8>>,
}

impl MemorySource {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add (or replace) the file at `path`.
    pub fn with(mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Self {
        self.insert(path, bytes);
        self
    }

    pub fn insert(&mut self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.files.insert(path.to_string(), bytes.into());
    }
}

impl ProjectSource for MemorySource {
    fn read(&self, path: &str) -> Result<Vec<u8>, AssetError> {
        let key = normalize(path)?;
        self.files
            .get(&key)
            .cloned()
            .ok_or(AssetError::NotFound(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str =
        r#"(name: "Coin Run", slug: "coin-run", main_scene: "scenes/main.escene")"#;

    #[test]
    fn a_minimal_file_gets_the_defaults() {
        let p = Project::from_ron(MINIMAL).unwrap();
        assert_eq!(
            p,
            Project::new("Coin Run", "coin-run", "scenes/main.escene")
        );
        assert_eq!(p.title(), "Coin Run");
        assert_eq!((p.window.width, p.window.height), (800, 600));
    }

    #[test]
    fn a_project_survives_a_round_trip() {
        let mut p = Project::new("Moon Gate", "moon-gate", "scenes/main.escene");
        p.window = ProjectWindow {
            title: Some("Moon Gate - Powered by Ember".into()),
            width: 960,
            height: 640,
            virtual_resolution: Some((960, 640)),
            high_dpi: true,
            resizable: false,
        };
        p.actions = Some("actions.ron".into());
        p.icon = Some("assets/icon.png".into());
        let text = p.to_ron();
        assert!(!text.contains('\r'));
        assert_eq!(Project::from_ron(&text).unwrap(), p);
    }

    #[test]
    fn validation_names_what_is_wrong() {
        let err = |text: &str| Project::from_ron(text).unwrap_err().to_string();
        assert!(err(r#"(name: "A", slug: "Bad Slug", main_scene: "a.escene")"#).contains("slug"));
        assert!(err(r#"(name: " ", slug: "a", main_scene: "a.escene")"#).contains("name"));
        assert!(err(r#"(name: "A", slug: "a", main_scene: "../a.escene")"#).contains("relative"));
        assert!(err(r#"(name: "A", slug: "a", main_scene: "/a.escene")"#).contains("relative"));
        assert!(err(r#"(name: "A", slug: "a", main_scene: "a.ron")"#).contains(".escene"));
        assert!(err(r#"(name: "A", slug: "a", main_scene: "scenes\\a.escene")"#).contains("`/`"));
        assert!(
            err(r#"(name: "A", slug: "a", main_scene: "a.escene", actions: Some("a.txt"))"#)
                .contains(".ron")
        );
        assert!(
            err(r#"(name: "A", slug: "a", main_scene: "a.escene", window: (width: 0))"#)
                .contains("width")
        );
        assert!(
            err(r#"(format: 9, name: "A", slug: "a", main_scene: "a.escene")"#)
                .contains("format 9")
        );
        assert!(err("(name: 3)").contains(PROJECT_FILE));
    }

    #[test]
    fn open_reads_the_files_the_project_names() {
        let src = MemorySource::new()
            .with(
                PROJECT_FILE,
                r#"(name: "A", slug: "a", main_scene: "scenes/main.escene", actions: Some("actions.ron"))"#,
            )
            .with("scenes/main.escene", "(scene)")
            .with("actions.ron", "(actions)");
        let open = Project::open(&src).unwrap();
        assert_eq!(open.main_scene, "(scene)");
        assert_eq!(open.actions.as_deref(), Some("(actions)"));
        assert_eq!(open.icon, None);
    }

    #[test]
    fn open_fails_on_a_missing_file() {
        let src = MemorySource::new().with(PROJECT_FILE, MINIMAL);
        assert_eq!(
            Project::open(&src).unwrap_err(),
            AssetError::NotFound("scenes/main.escene".into())
        );
        assert_eq!(
            Project::open(&MemorySource::new()).unwrap_err(),
            AssetError::NotFound(PROJECT_FILE.into())
        );
    }

    #[test]
    fn a_dir_source_reads_from_its_folder() {
        let dir = std::env::temp_dir().join(format!("ember-project-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(dir.join(PROJECT_FILE), MINIMAL).unwrap();
        std::fs::write(dir.join("scenes/main.escene"), "(scene)").unwrap();
        let open = Project::open(&DirSource::new(&dir)).unwrap();
        assert_eq!(open.project.slug, "coin-run");
        assert_eq!(open.main_scene, "(scene)");
        assert!(matches!(
            DirSource::new(&dir).read("../escape"),
            Err(AssetError::InvalidPath(_))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
