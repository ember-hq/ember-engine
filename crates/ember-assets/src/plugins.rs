//! Plugins (ADR-144): a folder of Luau, scenes, shaders and assets that a
//! game keeps under `plugins/<id>/` and turns on in `plugins.ron`.
//!
//! ```text
//! <game>/
//!   plugins.ron            which plugins are on, and their settings
//!   plugins/<id>/
//!     plugin.ron           what the plugin is: a [`PluginManifest`]
//!     …                    its scripts, scenes and assets
//!     editor/  tests/      never in a build
//! ```
//!
//! A plugin's id is its folder's name: lowercase letters, digits and `-`.
//! Its files are named from the game's folder like any other
//! (`plugins/dev-tool/menu.escene`), so a plugin works the same in every
//! game it is copied into.
//!
//! - [`PluginManifest`] is `plugin.ron`; [`PluginsFile`] is `plugins.ron`,
//!   which the editor writes.
//! - [`ProjectPlugins::open`] is what a running game knows: the plugins
//!   that are on and present, each setting at its value. It reads through
//!   a [`ProjectSource`], so it works on the web too.
//! - [`find_plugins`], [`install_plugin`] and [`remove_plugin`] work on
//!   folders, for the editor.
//! - [`ShippedPlugins`] says which plugin files a build takes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AssetError;
use crate::project::ProjectSource;
use crate::server::normalize;

/// The folder of a game that holds its plugins.
pub const PLUGINS_DIR: &str = "plugins";

/// A plugin's own file, at the root of its folder.
pub const PLUGIN_FILE: &str = "plugin.ron";

/// The game's file, at its root: which plugins are on.
pub const PLUGINS_FILE: &str = "plugins.ron";

/// The game's file that keeps which address and commit each plugin came
/// from (ADR-148). The editor reads and writes it; no build has it.
pub const PLUGINS_LOCK: &str = "plugins.lock";

/// The version of both formats this build reads and writes.
pub const PLUGIN_FORMAT: u32 = 1;

/// This engine's version, which a plugin's `needs` is held against.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The folders of a plugin no build takes: its editor scripts and its
/// own tests.
pub const PLUGIN_NOT_SHIPPED: [&str; 2] = ["editor", "tests"];

/// The folder of [`PLUGIN_NOT_SHIPPED`] that `rel`, a path from a
/// plugin's folder, is in. Case is not looked at: on most disks
/// `Editor/` and `editor/` are one folder.
pub fn unshipped_dir(rel: &str) -> Option<&'static str> {
    let (first, _) = rel.split_once('/')?;
    PLUGIN_NOT_SHIPPED
        .into_iter()
        .find(|dir| first.eq_ignore_ascii_case(dir))
}

/// The contents of `plugins/<id>/plugin.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    /// The plugin format; [`PLUGIN_FORMAT`] today.
    #[serde(default = "default_format")]
    pub format: u32,
    /// The plugin's name, as the editor shows it.
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    /// One or two sentences: what it adds to a game.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The oldest engine it runs on (`"0.5"`, `"0.5.1"`). `None`: any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// Whether builds of the game take it. `false` for a tool that only
    /// helps while making the game (a dev menu): no export has it, and
    /// there [`ProjectPlugins`] says it is off.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub ships: bool,
    /// A scene of the plugin (a path from its folder) the game starts
    /// with: built once, kept through every scene change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autoload: Option<String>,
    /// What the editor's Add Node dialog offers from this plugin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<PluginNode>,
    /// What the game sets on it, in the editor's Plugins dialog.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<PluginSetting>,
}

/// One entry of the Add Node dialog: a scene of the plugin, added as an
/// instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginNode {
    /// The name in the list, and the new node's.
    pub name: String,
    /// The scene, a path from the plugin's folder.
    pub scene: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// One setting of a plugin. Its kind is its default's: a switch, a whole
/// number, a number or a text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSetting {
    /// Lowercase letters, digits and `_`: scripts read it by this name.
    pub name: String,
    pub default: SettingValue,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The lowest and highest a number may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// For a text: the only values it may take.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// A setting's value. In RON it is written plainly: `true`, `3`, `1.5`,
/// `"hard"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl SettingValue {
    /// The kind, as a sentence names it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Bool(_) => "a switch (true or false)",
            Self::Int(_) => "a whole number",
            Self::Float(_) => "a number",
            Self::Text(_) => "a text",
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }
}

impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(i) => write!(f, "{i}"),
            Self::Float(x) => write!(f, "{x}"),
            Self::Text(s) => write!(f, "{s}"),
        }
    }
}

impl PluginSetting {
    /// `value` as this setting takes it, or why it does not: the kind
    /// must be the default's (a whole number is fine for a number), a
    /// number within `min` and `max`, a text one of `choices`.
    pub fn accept(&self, value: &SettingValue) -> Result<SettingValue, String> {
        use SettingValue::{Bool, Float, Int, Text};
        let value = match (&self.default, value) {
            (Bool(_), Bool(_)) | (Int(_), Int(_)) | (Float(_), Float(_)) | (Text(_), Text(_)) => {
                value.clone()
            }
            (Float(_), Int(i)) => Float(*i as f64),
            (want, got) => {
                return Err(format!(
                    "`{}` is {}, not {}",
                    self.name,
                    want.kind(),
                    got.kind()
                ));
            }
        };
        if let Some(n) = value.number() {
            if !n.is_finite() {
                return Err(format!("`{}` must be a finite number", self.name));
            }
            if self.min.is_some_and(|min| n < min) || self.max.is_some_and(|max| n > max) {
                return Err(format!(
                    "`{}` must be {}",
                    self.name,
                    match (self.min, self.max) {
                        (Some(min), Some(max)) => format!("from {min} to {max}"),
                        (Some(min), None) => format!("{min} or more"),
                        (None, Some(max)) => format!("{max} or less"),
                        (None, None) => unreachable!("a bound was crossed"),
                    }
                ));
            }
        }
        if let Text(text) = &value
            && !self.choices.is_empty()
            && !self.choices.contains(text)
        {
            return Err(format!(
                "`{}` must be one of {}",
                self.name,
                self.choices
                    .iter()
                    .map(|c| format!("{c:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(value)
    }
}

fn default_format() -> u32 {
    PLUGIN_FORMAT
}

fn default_version() -> String {
    "0.1.0".into()
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

/// Whether `id` can name a plugin: lowercase letters, digits and `-`,
/// neither first nor last a `-`.
pub fn is_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.ends_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The game path of `rel`, a path from the folder of plugin `id`.
pub fn plugin_path(id: &str, rel: &str) -> String {
    format!("{PLUGINS_DIR}/{id}/{rel}")
}

/// The plugin a game path is in, and the path from that plugin's folder:
/// `plugins/dev-tool/ui/menu.luau` is (`dev-tool`, `ui/menu.luau`).
pub fn plugin_of(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix(PLUGINS_DIR)?.strip_prefix('/')?;
    let (id, rel) = rest.split_once('/')?;
    (!id.is_empty() && !rel.is_empty()).then_some((id, rel))
}

/// A version's numbers: `"0.5"` is (0, 5, 0).
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let mut parts = text.trim().split('.');
    let major = number(parts.next()?)?;
    let minor = number(parts.next()?)?;
    let patch = match parts.next() {
        Some(p) => number(p)?,
        None => 0,
    };
    parts.next().is_none().then_some((major, minor, patch))
}

/// Whether engine `engine` is new enough for a plugin that `needs` a
/// version. A version that does not read is not met. What follows a
/// `-` or a `+` in the engine's (`0.5.0-rc.1`) is not looked at.
pub fn version_meets(engine: &str, needs: &str) -> bool {
    let engine = engine.split(['-', '+']).next().unwrap_or(engine);
    match (parse_version(engine), parse_version(needs)) {
        (Some(have), Some(want)) => have >= want,
        _ => false,
    }
}

impl PluginManifest {
    /// A plugin named `name` with nothing else in it.
    pub fn new(name: &str) -> Self {
        Self {
            format: PLUGIN_FORMAT,
            name: name.into(),
            version: default_version(),
            description: String::new(),
            needs: None,
            ships: true,
            autoload: None,
            nodes: Vec::new(),
            settings: Vec::new(),
        }
    }

    /// Parse and [`validate`](Self::validate) the `plugin.ron` of plugin
    /// `id`. Errors name the file.
    pub fn from_ron(id: &str, text: &str) -> Result<Self, AssetError> {
        let file = plugin_path(id, PLUGIN_FILE);
        let manifest: Self =
            read_ron(text).map_err(|e| AssetError::Parse(format!("{file}: {e}")))?;
        manifest
            .validate()
            .map_err(|m| AssetError::Parse(format!("{file}: {m}")))?;
        Ok(manifest)
    }

    /// The file's text (`\n` line ends on every platform).
    pub fn to_ron(&self) -> String {
        pretty(self)
    }

    /// Check what the file can get wrong on its own. Whether the scenes
    /// it names exist is the editor's `check`.
    pub fn validate(&self) -> Result<(), String> {
        if self.format == 0 || self.format > PLUGIN_FORMAT {
            return Err(format!(
                "format {} (this build reads up to {PLUGIN_FORMAT})",
                self.format
            ));
        }
        if self.name.trim().is_empty() {
            return Err("`name` is empty".into());
        }
        if parse_version(&self.version).is_none() {
            return Err(format!(
                "`version` {:?} must be numbers with dots, like \"1.2\" or \"1.2.3\"",
                self.version
            ));
        }
        if let Some(needs) = &self.needs
            && parse_version(needs).is_none()
        {
            return Err(format!(
                "`needs` {needs:?} must be an engine version, like \"0.5\""
            ));
        }
        if let Some(scene) = &self.autoload {
            check_scene("autoload", scene)?;
        }
        let mut names = BTreeSet::new();
        for node in &self.nodes {
            if node.name.trim().is_empty() {
                return Err("a `nodes` entry has no `name`".into());
            }
            if !names.insert(node.name.as_str()) {
                return Err(format!("`nodes` has two entries named {:?}", node.name));
            }
            check_scene(&format!("nodes: {:?}: scene", node.name), &node.scene)?;
        }
        let mut names = BTreeSet::new();
        for setting in &self.settings {
            let name = &setting.name;
            let plain = !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !plain {
                return Err(format!(
                    "the setting name {name:?} must be lowercase letters, digits and `_`"
                ));
            }
            if !names.insert(name.as_str()) {
                return Err(format!("`settings` has two entries named {name:?}"));
            }
            let number = setting.default.number().is_some();
            if (setting.min.is_some() || setting.max.is_some()) && !number {
                return Err(format!("`{name}`: `min` and `max` are for numbers"));
            }
            if let (Some(min), Some(max)) = (setting.min, setting.max)
                && min > max
            {
                return Err(format!("`{name}`: `min` is above `max`"));
            }
            if !setting.choices.is_empty() && !matches!(setting.default, SettingValue::Text(_)) {
                return Err(format!("`{name}`: `choices` are for a text"));
            }
            setting
                .accept(&setting.default)
                .map_err(|e| format!("the default of {e}"))?;
        }
        Ok(())
    }

    /// The setting named `name`.
    pub fn setting(&self, name: &str) -> Option<&PluginSetting> {
        self.settings.iter().find(|s| s.name == name)
    }

    /// Whether this engine is new enough for the plugin.
    pub fn runs_here(&self) -> bool {
        self.needs
            .as_deref()
            .is_none_or(|needs| version_meets(ENGINE_VERSION, needs))
    }
}

/// A scene named in `plugin.ron`: a relative `.escene` path with `/`,
/// outside the folders no build takes.
fn check_scene(field: &str, path: &str) -> Result<(), String> {
    if let Some(dir) = unshipped_dir(path) {
        return Err(format!(
            "`{field}` {path:?} is in the plugin's `{dir}/` folder, which no build of the \
             game has"
        ));
    }
    let ok = !path.contains('\\')
        && normalize(path).is_ok_and(|key| key == path)
        && Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("escene"));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{field}` {path:?} must be an .escene file, a path from the plugin's folder \
             with `/` and no `.` or `..`"
        ))
    }
}

/// Both files read an optional value written plainly (`needs: "0.5"`)
/// as well as with `Some(…)`, which is how they are written back.
fn read_ron<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(text)
        .map_err(|e| e.to_string())
}

fn pretty<T: Serialize>(value: &T) -> String {
    let mut text = ron::ser::to_string_pretty(
        value,
        ron::ser::PrettyConfig::default().new_line("\n".into()),
    )
    .expect("plain data serializes");
    text.push('\n');
    text
}

/// The contents of the game's `plugins.ron`: which plugins are on and
/// what the game set on them. The editor writes it; a plugin it does not
/// name is off.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginsFile {
    #[serde(default = "default_format")]
    pub format: u32,
    /// By plugin id.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginState>,
}

/// One plugin's line in `plugins.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginState {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Only the settings the game changed; the rest are at their
    /// defaults.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, SettingValue>,
}

impl Default for PluginState {
    fn default() -> Self {
        Self {
            enabled: true,
            settings: BTreeMap::new(),
        }
    }
}

impl PluginsFile {
    /// Parse `plugins.ron`. Ids are checked; settings are held against
    /// each plugin's own file later ([`ProjectPlugins::open`]).
    pub fn from_ron(text: &str) -> Result<Self, AssetError> {
        let bad = |m: String| AssetError::Parse(format!("{PLUGINS_FILE}: {m}"));
        let file: Self = read_ron(text).map_err(bad)?;
        if file.format == 0 || file.format > PLUGIN_FORMAT {
            return Err(bad(format!(
                "format {} (this build reads up to {PLUGIN_FORMAT})",
                file.format
            )));
        }
        if let Some(id) = file.plugins.keys().find(|id| !is_plugin_id(id)) {
            return Err(bad(format!(
                "the plugin id {id:?} must be lowercase letters, digits and `-`"
            )));
        }
        Ok(file)
    }

    /// The file's text (`\n` line ends on every platform).
    pub fn to_ron(&self) -> String {
        let mut file = self.clone();
        file.format = PLUGIN_FORMAT;
        pretty(&file)
    }

    /// Whether the game turned plugin `id` on.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|p| p.enabled)
    }

    /// Turn plugin `id` on or off, keeping its settings.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        self.plugins.entry(id.to_string()).or_default().enabled = enabled;
    }

    /// Set one setting of plugin `id`, held against its `manifest`. A
    /// value equal to the default is not written.
    pub fn set_setting(
        &mut self,
        id: &str,
        manifest: &PluginManifest,
        name: &str,
        value: &SettingValue,
    ) -> Result<(), String> {
        let setting = manifest
            .setting(name)
            .ok_or_else(|| format!("the plugin `{id}` has no setting `{name}`"))?;
        let value = setting.accept(value)?;
        let state = self.plugins.entry(id.to_string()).or_insert(PluginState {
            enabled: false,
            settings: BTreeMap::new(),
        });
        if value == setting.default {
            state.settings.remove(name);
        } else {
            state.settings.insert(name.to_string(), value);
        }
        Ok(())
    }

    /// Read the game's `plugins.ron` in the folder `root`. A missing
    /// file is an empty one.
    pub fn load(root: &Path) -> Result<Self, AssetError> {
        let file = root.join(PLUGINS_FILE);
        match std::fs::read_to_string(&file) {
            Ok(text) => Self::from_ron(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(AssetError::Io(format!("{}: {e}", file.display()))),
        }
    }

    /// Write the game's `plugins.ron` in the folder `root`: a file
    /// beside it first, then renamed over it, so a crash half way leaves
    /// the old one.
    pub fn save(&self, root: &Path) -> Result<(), AssetError> {
        let file = root.join(PLUGINS_FILE);
        let part = root.join(format!(".{PLUGINS_FILE}.part"));
        let io = |e: std::io::Error| AssetError::Io(format!("{}: {e}", file.display()));
        std::fs::write(&part, self.to_ron()).map_err(io)?;
        std::fs::rename(&part, &file).map_err(io)
    }
}

/// A plugin that is on in a running game.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivePlugin {
    pub id: String,
    pub manifest: PluginManifest,
    /// Every setting of the plugin, at the game's value or its default.
    pub settings: BTreeMap<String, SettingValue>,
}

impl ActivePlugin {
    /// The game path of the scene the game starts with, if it has one.
    pub fn autoload(&self) -> Option<String> {
        self.manifest
            .autoload
            .as_deref()
            .map(|scene| plugin_path(&self.id, scene))
    }
}

/// The plugins a running game has: those `plugins.ron` turns on whose
/// folder is there. A plugin whose folder is missing is off (an export
/// leaves out those that do not ship) and named in
/// [`missing`](Self::missing).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectPlugins {
    active: Vec<ActivePlugin>,
    /// Ids `plugins.ron` turns on with no `plugins/<id>/plugin.ron`.
    pub missing: Vec<String>,
    /// What `plugins.ron` got wrong without stopping the game: a
    /// setting the plugin does not have, or a value it does not take
    /// (its default is used). Plain sentences.
    pub notes: Vec<String>,
}

impl ProjectPlugins {
    /// Read `plugins.ron` from `source`, then the `plugin.ron` of each
    /// plugin it turns on. No `plugins.ron`: no plugins. Errors: a file
    /// that does not parse, or a plugin that needs a newer engine.
    pub fn open(source: &dyn ProjectSource) -> Result<Self, AssetError> {
        Self::read(source, true)
    }

    /// [`open`](Self::open) for tools that only read the game's
    /// scripts: a plugin whose file does not parse, or that needs a
    /// newer engine, is left out and the others are still there. A
    /// `plugins.ron` that does not parse gives no plugins.
    pub fn open_readable(source: &dyn ProjectSource) -> Self {
        Self::read(source, false).unwrap_or_default()
    }

    fn read(source: &dyn ProjectSource, strict: bool) -> Result<Self, AssetError> {
        if !source.exists(PLUGINS_FILE) {
            return Ok(Self::default());
        }
        let file = PluginsFile::from_ron(&source.read_text(PLUGINS_FILE)?)?;
        let mut plugins = Self::default();
        for (id, state) in file.plugins.iter().filter(|(_, s)| s.enabled) {
            let path = plugin_path(id, PLUGIN_FILE);
            if !source.exists(&path) {
                plugins.missing.push(id.clone());
                continue;
            }
            let manifest = source
                .read_text(&path)
                .and_then(|text| PluginManifest::from_ron(id, &text));
            let manifest = match manifest {
                Ok(manifest) => manifest,
                Err(e) if strict => return Err(e),
                Err(_) => continue,
            };
            if !manifest.runs_here() {
                if !strict {
                    continue;
                }
                return Err(AssetError::Parse(format!(
                    "{path}: the plugin needs Ember {} and this is Ember {ENGINE_VERSION}",
                    manifest.needs.as_deref().unwrap_or_default()
                )));
            }
            let (settings, notes) = settled(id, &manifest, &state.settings);
            plugins.notes.extend(notes);
            plugins.active.push(ActivePlugin {
                id: id.clone(),
                manifest,
                settings,
            });
        }
        Ok(plugins)
    }

    /// The plugins that are on, by id.
    pub fn iter(&self) -> impl Iterator<Item = &ActivePlugin> {
        self.active.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    /// The plugin `id`, if it is on.
    pub fn get(&self, id: &str) -> Option<&ActivePlugin> {
        self.active.iter().find(|p| p.id == id)
    }

    /// Whether plugin `id` is on.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
}

/// Every setting of `manifest` at the value `set` gives it, or its
/// default; and what `set` got wrong.
fn settled(
    id: &str,
    manifest: &PluginManifest,
    set: &BTreeMap<String, SettingValue>,
) -> (BTreeMap<String, SettingValue>, Vec<String>) {
    let mut notes = Vec::new();
    for name in set.keys() {
        if manifest.setting(name).is_none() {
            notes.push(format!(
                "{PLUGINS_FILE}: the plugin `{id}` has no setting `{name}`"
            ));
        }
    }
    let values = manifest
        .settings
        .iter()
        .map(|setting| {
            let value = match set.get(&setting.name).map(|v| setting.accept(v)) {
                Some(Ok(value)) => value,
                Some(Err(why)) => {
                    notes.push(format!(
                        "{PLUGINS_FILE}: the plugin `{id}`: {why}; its default is used"
                    ));
                    setting.default.clone()
                }
                None => setting.default.clone(),
            };
            (setting.name.clone(), value)
        })
        .collect();
    (values, notes)
}

/// A plugin folder found on the disk.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundPlugin {
    pub id: String,
    /// Its folder.
    pub dir: PathBuf,
    /// Its `plugin.ron`, or why it does not read.
    pub manifest: Result<PluginManifest, String>,
}

/// The plugins in the folder `dir`: each folder in it that has a
/// `plugin.ron`, sorted by id. `dir` is a game's `plugins/` or a library
/// folder. A folder that cannot be listed has none.
pub fn find_plugins(dir: &Path) -> Vec<FoundPlugin> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<FoundPlugin> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let id = entry.file_name().to_string_lossy().into_owned();
            let file = dir.join(PLUGIN_FILE);
            if id.starts_with('.') || !file.is_file() {
                return None;
            }
            let manifest = if is_plugin_id(&id) {
                std::fs::read_to_string(&file)
                    .map_err(|e| format!("{}: {e}", file.display()))
                    .and_then(|text| {
                        PluginManifest::from_ron(&id, &text).map_err(|e| match e {
                            AssetError::Parse(m) => m,
                            other => other.to_string(),
                        })
                    })
            } else {
                Err(format!(
                    "the folder's name {id:?} must be lowercase letters, digits and `-`"
                ))
            };
            Some(FoundPlugin { id, dir, manifest })
        })
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The plugins of the game in the folder `root`.
pub fn game_plugins(root: &Path) -> Vec<FoundPlugin> {
    find_plugins(&root.join(PLUGINS_DIR))
}

/// Copy the plugin in the folder `from` into the game in `root`, as
/// `plugins/<id>/` (the id is `from`'s name). A copy already there is
/// replaced whole: that is an update. Hidden files are not copied.
/// `plugins.ron` is not touched. Returns the id.
pub fn install_plugin(from: &Path, root: &Path) -> Result<String, AssetError> {
    install_plugin_with(from, root, &mut |old| {
        std::fs::remove_dir_all(old).map_err(|e| AssetError::Io(format!("{}: {e}", old.display())))
    })
}

/// [`install_plugin`], where `put_away` is given the copy an update
/// replaces, put aside under another name once the new copy is whole,
/// and moves it elsewhere (the editor: to the trash). Nothing of the
/// game's is touched before the new copy is whole; if `put_away`
/// fails, the old copy is put back.
pub fn install_plugin_with(
    from: &Path,
    root: &Path,
    put_away: &mut dyn FnMut(&Path) -> Result<(), AssetError>,
) -> Result<String, AssetError> {
    let bad = |m: String| AssetError::Parse(format!("{}: {m}", from.display()));
    let id = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_plugin_id(&id) {
        return Err(bad(
            "a plugin's folder name must be lowercase letters, digits and `-`".into(),
        ));
    }
    let file = from.join(PLUGIN_FILE);
    let text = std::fs::read_to_string(&file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => bad(format!("not a plugin: it has no {PLUGIN_FILE}")),
        _ => AssetError::Io(format!("{}: {e}", file.display())),
    })?;
    PluginManifest::from_ron(&id, &text)?;

    let plugins = root.join(PLUGINS_DIR);
    let to = plugins.join(&id);
    let same = match (from.canonicalize(), to.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if same {
        return Ok(id);
    }
    // Copied beside its place first, then swapped in: a copy that fails
    // half way leaves the game's plugin as it was.
    let part = plugins.join(format!(".{id}.part"));
    let io = |path: &Path, e: std::io::Error| AssetError::Io(format!("{}: {e}", path.display()));
    if part.exists() {
        std::fs::remove_dir_all(&part).map_err(|e| io(&part, e))?;
    }
    copy_dir(from, &part).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&part);
    })?;
    if !to.exists() {
        std::fs::rename(&part, &to).map_err(|e| io(&to, e))?;
        return Ok(id);
    }
    // The old copy steps aside under the plugin's own name in a hidden
    // folder (the trash shows that name), the new one takes its place,
    // and only then is the old one put away.
    let aside = plugins.join(format!(".{id}.old"));
    if aside.exists() {
        std::fs::remove_dir_all(&aside).map_err(|e| io(&aside, e))?;
    }
    std::fs::create_dir_all(&aside).map_err(|e| io(&aside, e))?;
    let old = aside.join(&id);
    if let Err(e) = std::fs::rename(&to, &old) {
        let _ = std::fs::remove_dir_all(&part);
        let _ = std::fs::remove_dir_all(&aside);
        return Err(io(&to, e));
    }
    if let Err(e) = std::fs::rename(&part, &to) {
        let _ = std::fs::rename(&old, &to);
        let _ = std::fs::remove_dir_all(&part);
        let _ = std::fs::remove_dir_all(&aside);
        return Err(io(&to, e));
    }
    let away = put_away(&old);
    if away.is_err() && old.exists() {
        // Not put away: the game keeps the copy it had.
        let _ = std::fs::remove_dir_all(&to);
        let _ = std::fs::rename(&old, &to);
    }
    let _ = std::fs::remove_dir_all(&aside);
    away.map(|()| id)
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), AssetError> {
    let io = |path: &Path, e: std::io::Error| AssetError::Io(format!("{}: {e}", path.display()));
    std::fs::create_dir_all(to).map_err(|e| io(to, e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io(from, e))? {
        let entry = entry.map_err(|e| io(from, e))?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(&name));
        // A link is not followed: it could lead out of the plugin, or
        // back into it without end.
        let kind = entry.file_type().map_err(|e| io(&src, e))?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| io(&src, e))?;
        }
    }
    Ok(())
}

/// Take plugin `id` out of the game in `root`: its folder, and its line
/// in `plugins.ron`. A plugin that is not there is not an error.
pub fn remove_plugin(root: &Path, id: &str) -> Result<(), AssetError> {
    if !is_plugin_id(id) {
        return Err(AssetError::InvalidPath(id.to_string()));
    }
    // The file first: one that does not parse stops this before
    // anything is deleted.
    let mut file = PluginsFile::load(root)?;
    let dir = root.join(PLUGINS_DIR).join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| AssetError::Io(format!("{}: {e}", dir.display())))?;
    }
    if file.plugins.remove(id).is_some() {
        file.save(root)?;
    }
    Ok(())
}

/// Which plugin files a build of a game takes: those of the plugins that
/// are on and ship, without their `editor/` and `tests/` folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShippedPlugins {
    ids: BTreeSet<String>,
}

impl ShippedPlugins {
    /// For the game in the folder `root`. Errors: a `plugins.ron`, or
    /// the `plugin.ron` of a plugin that is on, that does not parse.
    pub fn of(root: &Path) -> Result<Self, AssetError> {
        let file = PluginsFile::load(root)?;
        let mut ids = BTreeSet::new();
        for found in game_plugins(root) {
            if !file.is_enabled(&found.id) {
                continue;
            }
            if found.manifest.map_err(AssetError::Parse)?.ships {
                ids.insert(found.id);
            }
        }
        Ok(Self { ids })
    }

    /// Whether a build takes the game path `path`. A path outside
    /// `plugins/` is not this rule's to refuse.
    pub fn takes(&self, path: &str) -> bool {
        // It may name a private repository.
        if path == PLUGINS_LOCK {
            return false;
        }
        let Some(rest) = path
            .strip_prefix(PLUGINS_DIR)
            .and_then(|r| r.strip_prefix('/'))
        else {
            return true;
        };
        let Some((id, rel)) = rest.split_once('/') else {
            // A loose file in `plugins/` belongs to no plugin.
            return true;
        };
        self.ids.contains(id) && unshipped_dir(rel).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::MemorySource;

    const FULL: &str = r#"(
        name: "Dev Tool",
        version: "1.2",
        description: "A menu for the people making the game.",
        needs: "0.1",
        ships: false,
        autoload: "menu.escene",
        nodes: [(name: "DevMarker", scene: "nodes/marker.escene", description: "A named place.")],
        settings: [
            (name: "open_key", default: "F1", description: "The key that opens the menu."),
            (name: "speed", default: 1.0, min: 0.25, max: 8.0),
            (name: "pages", default: 3, min: 1.0),
            (name: "overlay", default: false),
            (name: "corner", default: "top", choices: ["top", "bottom"]),
        ],
    )"#;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ember-plugins-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn a_manifest_reads_and_survives_a_round_trip() {
        let m = PluginManifest::from_ron("dev-tool", FULL).unwrap();
        assert_eq!(m.name, "Dev Tool");
        assert!(!m.ships);
        assert_eq!(m.autoload.as_deref(), Some("menu.escene"));
        assert_eq!(m.nodes[0].scene, "nodes/marker.escene");
        assert_eq!(m.settings[0].default, SettingValue::Text("F1".into()));
        assert_eq!(m.settings[1].default, SettingValue::Float(1.0));
        assert_eq!(m.settings[2].default, SettingValue::Int(3));
        assert_eq!(m.settings[3].default, SettingValue::Bool(false));
        assert_eq!(
            PluginManifest::from_ron("dev-tool", &m.to_ron()).unwrap(),
            m
        );

        let small = PluginManifest::from_ron("a", r#"(name: "A")"#).unwrap();
        assert_eq!(small, PluginManifest::new("A"));
        assert!(small.ships && small.runs_here());
        let text = small.to_ron();
        for absent in ["ships", "needs", "autoload", "nodes", "settings"] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
    }

    #[test]
    fn a_manifest_says_what_is_wrong_and_names_its_file() {
        for (text, want) in [
            (r#"(name: " ")"#, "`name` is empty"),
            (r#"(name: "A", format: 9)"#, "format 9"),
            (r#"(name: "A", version: "one")"#, "`version`"),
            (r#"(name: "A", needs: "soon")"#, "`needs`"),
            (r#"(name: "A", autoload: "../menu.escene")"#, "`autoload`"),
            (r#"(name: "A", autoload: "menu.luau")"#, "`autoload`"),
            // No build has these folders, so nothing starts from them.
            (r#"(name: "A", autoload: "tests/hud.escene")"#, "`tests/`"),
            (
                r#"(name: "A", nodes: [(name: "N", scene: "Editor/n.escene")])"#,
                "`editor/`",
            ),
            // A field the file does not know is said, not passed over.
            (r#"(name: "A", ship: false)"#, "ship"),
            (
                r#"(name: "A", settings: [(name: "a", default: 1, mini: 0.0)])"#,
                "mini",
            ),
            (
                r#"(name: "A", nodes: [(name: "N", scene: "a.escene"), (name: "N", scene: "b.escene")])"#,
                "two entries named \"N\"",
            ),
            (
                r#"(name: "A", settings: [(name: "Open Key", default: 1)])"#,
                "setting name",
            ),
            (
                r#"(name: "A", settings: [(name: "a", default: 1), (name: "a", default: 2)])"#,
                "two entries named \"a\"",
            ),
            (
                r#"(name: "A", settings: [(name: "a", default: 9, max: 5.0)])"#,
                "the default of `a` must be 5 or less",
            ),
            (
                r#"(name: "A", settings: [(name: "a", default: true, min: 0.0)])"#,
                "for numbers",
            ),
            (
                r#"(name: "A", settings: [(name: "a", default: "x", choices: ["y"])])"#,
                "must be one of \"y\"",
            ),
            (
                r#"(name: "A", settings: [(name: "a", default: 1, choices: ["y"])])"#,
                "for a text",
            ),
        ] {
            let err = PluginManifest::from_ron("a", text).unwrap_err().to_string();
            assert!(err.contains("plugins/a/plugin.ron"), "{err}");
            assert!(err.contains(want), "{text}: {err}");
        }
    }

    #[test]
    fn a_setting_takes_only_its_kind_and_range() {
        let m = PluginManifest::from_ron("dev-tool", FULL).unwrap();
        let speed = m.setting("speed").unwrap();
        assert_eq!(
            speed.accept(&SettingValue::Int(2)),
            Ok(SettingValue::Float(2.0)),
            "a whole number is a number"
        );
        assert!(speed.accept(&SettingValue::Float(9.0)).is_err());
        assert!(speed.accept(&SettingValue::Float(f64::NAN)).is_err());
        assert!(speed.accept(&SettingValue::Text("fast".into())).is_err());
        let pages = m.setting("pages").unwrap();
        assert!(
            pages.accept(&SettingValue::Float(2.5)).is_err(),
            "a number is not a whole number"
        );
        assert_eq!(
            pages.accept(&SettingValue::Int(0)).unwrap_err(),
            "`pages` must be 1 or more"
        );
        let corner = m.setting("corner").unwrap();
        assert!(corner.accept(&SettingValue::Text("bottom".into())).is_ok());
        assert!(corner.accept(&SettingValue::Text("left".into())).is_err());
    }

    #[test]
    fn ids_paths_and_versions() {
        for id in ["dev-tool", "a", "save2"] {
            assert!(is_plugin_id(id), "{id}");
        }
        for id in ["", "Dev", "dev_tool", "-a", "a-", "a/b", "a b"] {
            assert!(!is_plugin_id(id), "{id}");
        }
        assert_eq!(plugin_path("a", "x/y.luau"), "plugins/a/x/y.luau");
        assert_eq!(plugin_of("plugins/a/x/y.luau"), Some(("a", "x/y.luau")));
        for none in [
            "plugins/a",
            "plugins/a/",
            "plugins//x",
            "scripts/a/b",
            "pluginsx/a/b",
        ] {
            assert_eq!(plugin_of(none), None, "{none}");
        }
        assert!(version_meets("0.5.0", "0.5"));
        assert!(version_meets("0.5.1", "0.5"));
        assert!(version_meets("1.0.0", "0.9.9"));
        assert!(!version_meets("0.4.3", "0.5"));
        assert!(!version_meets("0.5.0", "0.5.1"));
        assert!(!version_meets("0.5.0", "next"));
        // An engine version's tag is not looked at; a sign is no number.
        assert!(version_meets("0.5.0-rc.1", "0.5"));
        assert!(version_meets("0.5.0+build.7", "0.5.0"));
        assert!(!version_meets("0.5.0", "+0.+5"));
        assert_eq!(unshipped_dir("editor/tools.luau"), Some("editor"));
        assert_eq!(unshipped_dir("Tests/a.test.luau"), Some("tests"));
        // A file of that name, and a folder that only starts like it.
        assert_eq!(unshipped_dir("editor"), None);
        assert_eq!(unshipped_dir("editorial/a.luau"), None);
        assert_eq!(unshipped_dir("ui/editor/a.luau"), None);
    }

    #[test]
    fn the_games_file_turns_plugins_on_and_keeps_changed_settings() {
        let m = PluginManifest::from_ron("dev-tool", FULL).unwrap();
        let mut file = PluginsFile::default();
        assert!(!file.is_enabled("dev-tool"), "a plugin not named is off");
        file.set_enabled("dev-tool", true);
        file.set_setting("dev-tool", &m, "speed", &SettingValue::Int(2))
            .unwrap();
        file.set_setting("dev-tool", &m, "overlay", &SettingValue::Bool(false))
            .unwrap();
        assert_eq!(
            file.plugins["dev-tool"].settings,
            BTreeMap::from([("speed".to_string(), SettingValue::Float(2.0))]),
            "a default is not written"
        );
        file.set_setting("dev-tool", &m, "speed", &SettingValue::Float(1.0))
            .unwrap();
        assert!(file.plugins["dev-tool"].settings.is_empty());
        assert!(
            file.set_setting("dev-tool", &m, "nope", &SettingValue::Int(1))
                .is_err()
        );
        assert!(
            file.set_setting("dev-tool", &m, "speed", &SettingValue::Float(99.0))
                .is_err()
        );
        file.set_setting(
            "dev-tool",
            &m,
            "corner",
            &SettingValue::Text("bottom".into()),
        )
        .unwrap();
        file.set_enabled("dev-tool", false);
        assert!(!file.is_enabled("dev-tool"));
        let text = file.to_ron();
        assert_eq!(PluginsFile::from_ron(&text).unwrap(), {
            let mut f = file.clone();
            f.format = PLUGIN_FORMAT;
            f
        });
        assert!(text.contains("\"corner\": \"bottom\""), "{text}");

        let hand = PluginsFile::from_ron(r#"(plugins: {"a": (), "b": (enabled: false)})"#).unwrap();
        assert!(hand.is_enabled("a") && !hand.is_enabled("b"));
        assert!(PluginsFile::from_ron(r#"(plugins: {"Bad Id": ()})"#).is_err());
        assert!(PluginsFile::from_ron("(format: 7)").is_err());
    }

    #[test]
    fn a_running_game_has_the_plugins_that_are_on_and_present() {
        let none = ProjectPlugins::open(&MemorySource::new()).unwrap();
        assert!(none.is_empty() && none.missing.is_empty());

        let source = MemorySource::new()
            .with(
                PLUGINS_FILE,
                r#"(plugins: {
                    "dev-tool": (settings: {"speed": 2, "pages": "many", "gone": 1}),
                    "off": (enabled: false),
                    "left-out": (),
                })"#,
            )
            .with("plugins/dev-tool/plugin.ron", FULL)
            .with("plugins/off/plugin.ron", r#"(name: "Off")"#);
        let plugins = ProjectPlugins::open(&source).unwrap();
        assert_eq!(
            plugins.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["dev-tool"]
        );
        assert!(plugins.is_enabled("dev-tool"));
        assert!(!plugins.is_enabled("off") && !plugins.is_enabled("left-out"));
        assert_eq!(plugins.missing, ["left-out"]);
        let dev = plugins.get("dev-tool").unwrap();
        assert_eq!(
            dev.autoload().as_deref(),
            Some("plugins/dev-tool/menu.escene")
        );
        assert_eq!(dev.settings["speed"], SettingValue::Float(2.0));
        assert_eq!(dev.settings["pages"], SettingValue::Int(3), "its default");
        assert_eq!(dev.settings["open_key"], SettingValue::Text("F1".into()));
        assert_eq!(dev.settings.len(), 5, "every setting has a value");
        assert_eq!(plugins.notes.len(), 2, "{:?}", plugins.notes);
        assert!(
            plugins
                .notes
                .iter()
                .any(|n| n.contains("no setting `gone`"))
        );
        assert!(
            plugins
                .notes
                .iter()
                .any(|n| n.contains("`pages` is a whole number"))
        );
    }

    #[test]
    fn a_plugin_that_needs_a_newer_engine_or_does_not_parse_stops_the_game() {
        let newer = MemorySource::new()
            .with(PLUGINS_FILE, r#"(plugins: {"a": ()})"#)
            .with("plugins/a/plugin.ron", r#"(name: "A", needs: "999.0")"#);
        let err = ProjectPlugins::open(&newer).unwrap_err().to_string();
        assert!(err.contains("needs Ember 999.0"), "{err}");

        let broken = MemorySource::new()
            .with(PLUGINS_FILE, r#"(plugins: {"a": ()})"#)
            .with("plugins/a/plugin.ron", "(name: )");
        let err = ProjectPlugins::open(&broken).unwrap_err().to_string();
        assert!(err.contains("plugins/a/plugin.ron"), "{err}");

        // Turned off, neither matters.
        let off = MemorySource::new()
            .with(PLUGINS_FILE, r#"(plugins: {"a": (enabled: false)})"#)
            .with("plugins/a/plugin.ron", "(name: )");
        assert!(ProjectPlugins::open(&off).unwrap().is_empty());

        // A misspelt word in plugins.ron would leave a plugin on.
        let typo = MemorySource::new().with(PLUGINS_FILE, r#"(plugins: {"a": (enable: false)})"#);
        let err = ProjectPlugins::open(&typo).unwrap_err().to_string();
        assert!(err.contains("enable"), "{err}");
    }

    #[test]
    fn reading_scripts_leaves_out_only_the_plugins_that_are_wrong() {
        let game = MemorySource::new()
            .with(
                PLUGINS_FILE,
                r#"(plugins: {"good": (), "broken": (), "newer": ()})"#,
            )
            .with("plugins/good/plugin.ron", r#"(name: "Good")"#)
            .with("plugins/broken/plugin.ron", "(name: )")
            .with("plugins/newer/plugin.ron", r#"(name: "N", needs: "999.0")"#);
        assert!(ProjectPlugins::open(&game).is_err());
        let plugins = ProjectPlugins::open_readable(&game);
        let ids: Vec<&str> = plugins.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["good"]);
        // A plugins.ron that does not parse: none.
        let bad = MemorySource::new().with(PLUGINS_FILE, "(plugins: oops)");
        assert!(ProjectPlugins::open_readable(&bad).is_empty());
    }

    #[test]
    fn plugins_are_found_installed_updated_and_removed() {
        let library = dir("library");
        write(&library, "dev-tool/plugin.ron", FULL);
        write(&library, "dev-tool/menu.escene", "v1");
        write(&library, "dev-tool/ui/menu.luau", "-- menu");
        write(&library, "dev-tool/.DS_Store", "x");
        write(&library, "Broken Name/plugin.ron", r#"(name: "B")"#);
        write(&library, "bad/plugin.ron", "(name: )");
        write(&library, "not-a-plugin/readme.md", "hello");

        let found = find_plugins(&library);
        assert_eq!(
            found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["Broken Name", "bad", "dev-tool"]
        );
        assert!(
            found[0]
                .manifest
                .as_ref()
                .unwrap_err()
                .contains("folder's name")
        );
        assert!(found[1].manifest.is_err());
        assert_eq!(found[2].manifest.as_ref().unwrap().version, "1.2");

        // A link back into the plugin: not followed, or the copy would
        // never end.
        #[cfg(unix)]
        std::os::unix::fs::symlink(library.join("dev-tool"), library.join("dev-tool/ui/loop"))
            .unwrap();

        let game = dir("game");
        assert!(game_plugins(&game).is_empty());
        let id = install_plugin(&library.join("dev-tool"), &game).unwrap();
        assert_eq!(id, "dev-tool");
        assert!(game.join("plugins/dev-tool/ui/menu.luau").is_file());
        assert!(!game.join("plugins/dev-tool/.DS_Store").exists());
        assert!(!game.join("plugins/dev-tool/ui/loop").exists());
        assert!(
            !game.join(PLUGINS_FILE).exists(),
            "installing turns nothing on"
        );

        // An update replaces the copy whole.
        write(
            &game,
            "plugins/dev-tool/old.luau",
            "-- gone in the new version",
        );
        write(&library, "dev-tool/menu.escene", "v2");
        install_plugin(&library.join("dev-tool"), &game).unwrap();
        assert_eq!(
            std::fs::read_to_string(game.join("plugins/dev-tool/menu.escene")).unwrap(),
            "v2"
        );
        assert!(!game.join("plugins/dev-tool/old.luau").exists());
        assert!(!game.join("plugins/.dev-tool.part").exists());
        assert!(!game.join("plugins/.dev-tool.old").exists());

        // The copy an update replaces is handed over whole, once the
        // new one is in place.
        write(&game, "plugins/dev-tool/mine.luau", "-- changed here");
        write(&library, "dev-tool/menu.escene", "v3");
        let mut seen = None;
        install_plugin_with(&library.join("dev-tool"), &game, &mut |old| {
            seen = Some((
                old.file_name().unwrap().to_string_lossy().into_owned(),
                old.join("mine.luau").is_file(),
                std::fs::read_to_string(game.join("plugins/dev-tool/menu.escene")).unwrap(),
            ));
            std::fs::remove_dir_all(old).map_err(|e| AssetError::Io(e.to_string()))
        })
        .unwrap();
        assert_eq!(seen, Some(("dev-tool".into(), true, "v3".into())));
        assert!(!game.join("plugins/.dev-tool.old").exists());

        // It could not be put away: the game keeps the copy it had.
        write(&game, "plugins/dev-tool/mine.luau", "-- changed again");
        write(&library, "dev-tool/menu.escene", "v4");
        let refused = install_plugin_with(&library.join("dev-tool"), &game, &mut |_| {
            Err(AssetError::Io("the trash is full".into()))
        });
        assert!(refused.is_err());
        assert_eq!(
            std::fs::read_to_string(game.join("plugins/dev-tool/menu.escene")).unwrap(),
            "v3"
        );
        assert!(game.join("plugins/dev-tool/mine.luau").is_file());
        assert!(!game.join("plugins/.dev-tool.old").exists());
        assert!(!game.join("plugins/.dev-tool.part").exists());
        // A source that cannot be copied whole changes nothing either.
        assert!(install_plugin(&library.join("gone"), &game).is_err());
        assert!(game.join("plugins/dev-tool/mine.luau").is_file());
        // Onto itself: nothing to do, nothing lost.
        install_plugin(&game.join("plugins/dev-tool"), &game).unwrap();
        assert!(game.join("plugins/dev-tool/menu.escene").is_file());

        assert!(install_plugin(&library.join("not-a-plugin"), &game).is_err());
        assert!(install_plugin(&library.join("bad"), &game).is_err());
        assert!(install_plugin(&library.join("Broken Name"), &game).is_err());
        assert_eq!(game_plugins(&game).len(), 1);

        let mut file = PluginsFile::load(&game).unwrap();
        file.set_enabled("dev-tool", true);
        file.save(&game).unwrap();
        assert!(PluginsFile::load(&game).unwrap().is_enabled("dev-tool"));
        // A plugins.ron that does not parse: nothing is deleted.
        let kept = std::fs::read_to_string(game.join(PLUGINS_FILE)).unwrap();
        write(&game, PLUGINS_FILE, "(plugins: oops)");
        assert!(remove_plugin(&game, "dev-tool").is_err());
        assert!(game.join("plugins/dev-tool/plugin.ron").is_file());
        write(&game, PLUGINS_FILE, &kept);

        remove_plugin(&game, "dev-tool").unwrap();
        assert!(!game.join("plugins/dev-tool").exists());
        assert!(PluginsFile::load(&game).unwrap().plugins.is_empty());
        remove_plugin(&game, "dev-tool").unwrap();

        let _ = std::fs::remove_dir_all(library);
        let _ = std::fs::remove_dir_all(game);
    }

    #[test]
    fn a_build_takes_the_plugins_that_are_on_and_ship() {
        let game = dir("ship");
        write(&game, "plugins/dev-tool/plugin.ron", FULL);
        write(&game, "plugins/kit/plugin.ron", r#"(name: "Kit")"#);
        write(&game, "plugins/unused/plugin.ron", r#"(name: "Unused")"#);
        write(
            &game,
            PLUGINS_FILE,
            r#"(plugins: {"dev-tool": (), "kit": (), "unused": (enabled: false)})"#,
        );
        let ships = ShippedPlugins::of(&game).unwrap();
        for taken in [
            "plugins/kit/plugin.ron",
            "plugins/kit/ui/button.luau",
            "plugins/kit/editorial/a.luau",
            // A file of that name is not the folder.
            "plugins/kit/editor",
            "plugins/readme.md",
            "plugins.ron",
            "scripts/game.luau",
        ] {
            assert!(ships.takes(taken), "{taken}");
        }
        for left in [
            "plugins/kit/editor/tools.luau",
            "plugins/kit/Editor/tools.luau",
            "plugins/kit/tests/kit.test.luau",
            "plugins/dev-tool/plugin.ron",
            "plugins/unused/plugin.ron",
            "plugins/never-installed/a.luau",
        ] {
            assert!(!ships.takes(left), "{left}");
        }
        // A plugin that is on and does not parse stops the build.
        write(&game, "plugins/kit/plugin.ron", "(name: )");
        assert!(ShippedPlugins::of(&game).is_err());
        let _ = std::fs::remove_dir_all(game);
    }
}
