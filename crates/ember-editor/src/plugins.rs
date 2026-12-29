//! The editor's side of plugins (ADR-144). A game's plugins are folders
//! under `plugins/` with a `plugin.ron`; its `plugins.ron` says which
//! are on (`ember_assets::plugins`).
//!
//! - [`for_scripts`] and [`start`]: what every run and check of a game
//!   in the editor gives its scripts, as `ember-player` does.
//! - [`Listing`]: what the Plugins dialog and `ember-editor plugins`
//!   show: the game's plugins, and those of the library folders that it
//!   could add or update from.
//! - [`add`], [`remove`], [`set_enabled`], [`set_setting`]: what they
//!   change, each one whole file written at once.

use crate::plugin_git::{self, Address, Checked, Edited, Lock, Offer, Source};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ember_assets::AssetServer;
use ember_assets::plugins::{
    ENGINE_VERSION, FoundPlugin, PLUGINS_DIR, PluginManifest, PluginsFile, ProjectPlugins,
    SettingValue, find_plugins, game_plugins, install_plugin_with, remove_plugin,
};
use ember_assets::project::DirSource;
use ember_core::ClassDB;
use ember_scene::{NodeTree, add_autoload};

/// The plugins of the game in `root` that are on, for scripts that are
/// only read or checked: `require` then loads their files as in the
/// game. A plugin whose file does not parse is not among them, and the
/// others still are; `check` says what is wrong with it.
pub fn for_scripts(root: &Path) -> Arc<ProjectPlugins> {
    Arc::new(ProjectPlugins::open_readable(&DirSource::new(root)))
}

/// Start the plugins of the game in `root` in `tree`, whose root is
/// set: each plugin that is on has the scene it starts the game with
/// built and kept through scene changes. Returns them for the script
/// host, and what to warn about. An error is what `ember-player` would
/// stop on.
pub fn start(
    root: &Path,
    tree: &mut NodeTree,
    classes: &ClassDB,
    assets: Option<&AssetServer>,
) -> Result<(Arc<ProjectPlugins>, Vec<String>), String> {
    let plugins = ProjectPlugins::open(&DirSource::new(root)).map_err(|e| e.to_string())?;
    let mut warnings = plugins.notes.clone();
    for id in &plugins.missing {
        warnings.push(format!(
            "plugins.ron turns on the plugin `{id}`, but plugins/{id}/plugin.ron is not \
             there: it is off"
        ));
    }
    for scene in plugins.iter().filter_map(|plugin| plugin.autoload()) {
        let text =
            std::fs::read_to_string(root.join(&scene)).map_err(|e| format!("{scene}: {e}"))?;
        add_autoload(tree, classes, assets, &scene, &text).map_err(|e| e.to_string())?;
    }
    Ok((Arc::new(plugins), warnings))
}

/// One plugin, as the Plugins dialog lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    /// Its `plugin.ron`: the game's copy if it has one, else the
    /// library's. `Err` says why it does not read.
    pub manifest: Result<PluginManifest, String>,
    /// The game has it under `plugins/`.
    pub installed: bool,
    /// `plugins.ron` turns it on.
    pub enabled: bool,
    /// What the game set on it, changed settings only.
    pub settings: std::collections::BTreeMap<String, SettingValue>,
    /// The library folder that has it, if one does.
    pub library: Option<PathBuf>,
    /// The library's version when it is newer than the game's copy.
    pub update: Option<String>,
    /// Why it cannot be turned on: it needs a newer engine.
    pub blocked: Option<String>,
    /// `plugins.ron` names it and the game has no such folder: all
    /// there is to do is turn it off, or remove its line.
    pub lost: bool,
    /// The address it came from, as `plugins.lock` keeps it.
    pub source: Option<Source>,
}

impl Row {
    /// The name the editor shows: the plugin's, or its id while its
    /// file does not read.
    pub fn name(&self) -> &str {
        self.manifest
            .as_ref()
            .map_or(self.id.as_str(), |m| m.name.as_str())
    }

    /// One setting's value: the game's, or the plugin's default.
    pub fn value(&self, name: &str) -> Option<SettingValue> {
        let setting = self.manifest.as_ref().ok()?.setting(name)?;
        Some(
            self.settings
                .get(name)
                .and_then(|v| setting.accept(v).ok())
                .unwrap_or_else(|| setting.default.clone()),
        )
    }
}

/// The game's plugins, then those only a library has, each by id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub rows: Vec<Row>,
    /// Why `plugins.ron` does not read, if it does not: the panel shows
    /// it, and changes nothing until it is fixed.
    pub broken: Option<String>,
    /// Why `plugins.lock` does not read: where the plugins came from is
    /// not known, and none is added or removed until it is fixed.
    pub broken_lock: Option<String>,
}

impl Listing {
    /// Read the game in `root` and the `libraries` folders (each holds
    /// plugin folders). The first library that has a plugin is the one
    /// it is added and updated from.
    pub fn read(root: &Path, libraries: &[PathBuf]) -> Self {
        let (file, broken) = match PluginsFile::load(root) {
            Ok(file) => (file, None),
            Err(e) => (PluginsFile::default(), Some(e.to_string())),
        };
        let (lock, broken_lock) = match Lock::load(root) {
            Ok(lock) => (lock, None),
            Err(e) => (Lock::default(), Some(e)),
        };
        let mut shelf: Vec<FoundPlugin> = Vec::new();
        for dir in libraries {
            // A game's own plugins folder is not a library for itself.
            if same_dir(dir, &root.join(PLUGINS_DIR)) {
                continue;
            }
            for found in find_plugins(dir) {
                if !shelf.iter().any(|f| f.id == found.id) {
                    shelf.push(found);
                }
            }
        }
        let mut rows: Vec<Row> = game_plugins(root)
            .into_iter()
            .map(|found| {
                let from = shelf.iter().find(|f| f.id == found.id);
                let source = lock.plugins.get(&found.id).cloned();
                // One from an address is updated from there.
                let shelved = from.filter(|_| source.is_none());
                let update = match (&found.manifest, shelved.map(|f| &f.manifest)) {
                    (Ok(have), Some(Ok(new))) if newer(&new.version, &have.version) => {
                        Some(new.version.clone())
                    }
                    _ => None,
                };
                let state = file.plugins.get(&found.id);
                Row {
                    blocked: found.manifest.as_ref().ok().and_then(blocked),
                    installed: true,
                    enabled: state.is_some_and(|s| s.enabled),
                    settings: state.map(|s| s.settings.clone()).unwrap_or_default(),
                    library: from.map(|f| f.dir.clone()),
                    update,
                    lost: false,
                    source,
                    id: found.id,
                    manifest: found.manifest,
                }
            })
            .collect();
        // What plugins.ron names with no folder: listed, so it can be
        // turned off or taken out of the file from here.
        for (id, state) in &file.plugins {
            if rows.iter().any(|r| &r.id == id) {
                continue;
            }
            rows.push(Row {
                id: id.clone(),
                manifest: Err(format!(
                    "plugins.ron names it, and the game has no folder {PLUGINS_DIR}/{id}"
                )),
                installed: true,
                enabled: state.enabled,
                settings: state.settings.clone(),
                library: shelf.iter().find(|f| &f.id == id).map(|f| f.dir.clone()),
                update: None,
                blocked: None,
                lost: true,
                source: lock.plugins.get(id).cloned(),
            });
        }
        for found in shelf {
            if rows.iter().any(|r| r.id == found.id) {
                continue;
            }
            rows.push(Row {
                blocked: found.manifest.as_ref().ok().and_then(blocked),
                installed: false,
                enabled: false,
                settings: Default::default(),
                library: Some(found.dir),
                update: None,
                lost: false,
                source: None,
                id: found.id,
                manifest: found.manifest,
            });
        }
        rows.sort_by(|a, b| (!a.installed, &a.id).cmp(&(!b.installed, &b.id)));
        Self {
            rows,
            broken,
            broken_lock,
        }
    }

    pub fn get(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Whether version `new` is above `have` (both `1.2` or `1.2.3`).
pub(crate) fn newer(new: &str, have: &str) -> bool {
    ember_assets::plugins::version_meets(new, have)
        && !ember_assets::plugins::version_meets(have, new)
}

pub(crate) fn blocked(manifest: &PluginManifest) -> Option<String> {
    (!manifest.runs_here()).then(|| {
        format!(
            "Needs Ember {}; this is Ember {ENGINE_VERSION}.",
            manifest.needs.as_deref().unwrap_or_default()
        )
    })
}

/// What [`add`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub id: String,
    /// The game had the plugin: its copy was replaced, and whether it
    /// is on was left as it was.
    pub updated: bool,
}

/// Copy the plugin folder `from` into the game in `root` and turn it
/// on; or, when the game has it, update the game's copy, keeping
/// whether it is on and what the game set on it. The copy an update
/// replaces goes to the folder `trash` ([`crate::files::trash_dir`]),
/// once the new one is whole: what was changed in it is not lost for
/// good, and a copy that fails leaves the game as it was. Where a copy
/// it replaces came from is forgotten: this one is from a folder.
pub fn add(root: &Path, from: &Path, trash: &Path) -> Result<Added, String> {
    let lock = Lock::load(root)?;
    let done = copy_in(root, from, trash, true)?;
    lock.forget(root, &done.id)?;
    Ok(done)
}

/// [`add`] without the lock file; `turn_on`: a plugin the game did not
/// have is turned on.
pub(crate) fn copy_in(
    root: &Path,
    from: &Path,
    trash: &Path,
    turn_on: bool,
) -> Result<Added, String> {
    let mut file = PluginsFile::load(root).map_err(|e| e.to_string())?;
    // A whole path: `kit` alone has no folder above it to look in.
    let from = &from.canonicalize().unwrap_or_else(|_| from.to_path_buf());
    let found = find_plugins(from.parent().unwrap_or(Path::new(".")))
        .into_iter()
        .find(|f| same_dir(&f.dir, from))
        .ok_or_else(|| format!("{}: not a plugin (it has no plugin.ron)", from.display()))?;
    // Nothing of the game's is touched for a plugin that would not run.
    let manifest = found.manifest?;
    if let Some(why) = blocked(&manifest) {
        return Err(format!("{}: {why}", manifest.name));
    }
    let updated = root.join(PLUGINS_DIR).join(&found.id).is_dir();
    // The files keep their paths, so what the game knows of them (their
    // uids, how they are imported) stays: only the folder moves.
    let id = install_plugin_with(from, root, &mut |old| {
        crate::files::move_to_trash(old, trash)
            .map(|_| ())
            .map_err(|e| ember_assets::AssetError::Io(e.to_string()))
    })
    .map_err(|e| e.to_string())?;
    if !updated && turn_on {
        file.set_enabled(&id, true);
        file.save(root).map_err(|e| e.to_string())?;
    }
    Ok(Added { id, updated })
}

/// Move the game's copy of plugin `id` to `trash`, as deleting a folder
/// in the Project tab does.
fn to_trash(root: &Path, id: &str, trash: &Path) -> Result<(), String> {
    crate::files::ProjectFiles::new(root)
        .delete_to(&format!("{PLUGINS_DIR}/{id}"), trash)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Take plugin `id` out of the game in `root`: its folder goes to
/// `trash`, and its line leaves `plugins.ron`.
pub fn remove(root: &Path, id: &str, trash: &Path) -> Result<(), String> {
    // The file first: a broken plugins.ron stops this before anything moves.
    let file = PluginsFile::load(root).map_err(|e| e.to_string())?;
    let there = root.join(PLUGINS_DIR).join(id).is_dir();
    // A line of plugins.ron with no folder is still the game's to remove.
    if !ember_assets::plugins::is_plugin_id(id) || !(there || file.plugins.contains_key(id)) {
        return Err(format!("the game has no plugin `{id}`"));
    }
    let lock = Lock::load(root)?;
    if there {
        to_trash(root, id, trash)?;
    }
    remove_plugin(root, id).map_err(|e| e.to_string())?;
    lock.forget(root, id)
}

/// The `plugin.ron` of the game's plugin `id`, or why there is none to
/// go by.
fn manifest_of(root: &Path, id: &str) -> Result<PluginManifest, String> {
    game_plugins(root)
        .into_iter()
        .find(|f| f.id == id)
        .ok_or_else(|| format!("the game has no plugin `{id}`"))?
        .manifest
}

/// Turn the game's plugin `id` on or off. One that needs a newer engine
/// cannot be turned on.
pub fn set_enabled(root: &Path, id: &str, enabled: bool) -> Result<(), String> {
    let mut file = PluginsFile::load(root).map_err(|e| e.to_string())?;
    if enabled {
        let manifest = manifest_of(root, id)?;
        if let Some(why) = blocked(&manifest) {
            return Err(format!("{}: {why}", manifest.name));
        }
    } else if !file.plugins.contains_key(id) && !root.join(PLUGINS_DIR).join(id).is_dir() {
        // Turning off asks nothing of the plugin's own file: one that
        // does not read, or is not there, would stop the game while on.
        return Err(format!("the game has no plugin `{id}`"));
    }
    file.set_enabled(id, enabled);
    file.save(root).map_err(|e| e.to_string())
}

/// Set one setting of the game's plugin `id`.
pub fn set_setting(root: &Path, id: &str, name: &str, value: &SettingValue) -> Result<(), String> {
    let manifest = manifest_of(root, id)?;
    let mut file = PluginsFile::load(root).map_err(|e| e.to_string())?;
    file.set_setting(id, &manifest, name, value)?;
    file.save(root).map_err(|e| e.to_string())
}

/// `text` as a value of the kind `like` is: what a text field or a
/// command line gives for a setting.
pub fn parse_value(like: &SettingValue, text: &str) -> Result<SettingValue, String> {
    let text = text.trim();
    match like {
        SettingValue::Bool(_) => match text {
            "true" | "on" | "yes" => Ok(SettingValue::Bool(true)),
            "false" | "off" | "no" => Ok(SettingValue::Bool(false)),
            _ => Err(format!("{text:?} is not true or false")),
        },
        SettingValue::Int(_) => text
            .parse()
            .map(SettingValue::Int)
            .map_err(|_| format!("{text:?} is not a whole number")),
        SettingValue::Float(_) => text
            .parse()
            .map(SettingValue::Float)
            .map_err(|_| format!("{text:?} is not a number")),
        SettingValue::Text(_) => Ok(SettingValue::Text(text.to_string())),
    }
}

/// `ember-editor plugins`: what it does to a game's plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    List,
    /// A plugin folder, or the id of a plugin in a library.
    Add(String),
    /// A plugin of the repository at an address.
    Get(Address),
    /// Ask the addresses for newer versions, and say what changed.
    Updates,
    /// Take the newer version of one plugin; `replace`: also over a
    /// copy the game changed.
    Update {
        id: String,
        replace: bool,
    },
    /// Get again the plugins whose folder is gone.
    Restore,
    Remove(String),
    Enable(String, bool),
    Set {
        id: String,
        name: String,
        value: String,
    },
}

/// The arguments of `ember-editor plugins`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginsArgs {
    pub project: String,
    pub action: Action,
    /// `--library` folders, looked in before the editor's own.
    pub libraries: Vec<String>,
    pub json: bool,
}

/// `ember-editor plugins --help`.
pub const HELP: &str = "\
plugins lists and changes a game's plugins, as the editor's Plugins dialog does,
with no window. A plugin is a folder of Luau, scenes and assets with a
plugin.ron, kept in the game under plugins/<id>/; the game's plugins.ron says
which are on and what the game set on them (docs/guides/plugins.md).

  ember-editor plugins [<game folder>]              list them (the game's, then
                                                    those a library offers)
  ember-editor plugins <game folder> add <plugin>   copy a plugin into the game
                                                    and turn it on; again later
                                                    to update the game's copy
  ember-editor plugins <game folder> add <address> [--at <branch, tag or commit>]
                                     [--folder <folder in the repository>]
                                                    get one with git, and keep
                                                    its commit in plugins.lock
  ember-editor plugins <game folder> updates        ask the addresses for newer
                                                    versions: what changed
  ember-editor plugins <game folder> update <id> [--replace]
                                                    take the newer version;
                                                    --replace: also when the
                                                    game changed its own copy
  ember-editor plugins <game folder> restore        get again, at the same
                                                    commit, those whose folder
                                                    is gone
  ember-editor plugins <game folder> remove <id>    take it out of the game
  ember-editor plugins <game folder> on <id>        turn it on
  ember-editor plugins <game folder> off <id>       turn it off (it stays in
                                                    the game, out of builds)
  ember-editor plugins <game folder> set <id> <setting> <value>

  <plugin>          a plugin's folder, or the id of one in a library
  <address>         a git repository: https://…, ssh://… or git@host:me/kit, or
                    the page of one of its folders on GitHub or GitLab. Your
                    own git is used, with its sign-ins
  --library folder  a folder of plugin folders to offer from, before those the
                    editor's settings name (Editor Settings, or \"plugins\":
                    {\"libraries\": […]} in its settings.json); may come twice
  --json            list as JSON

Adding again replaces the game's copy whole with the library's; what the game
set on it is kept. The copy it replaces, like a plugin you remove, goes to the
trash.
Exit code: 0 done, 1 it failed (the reason is printed), 2 a bad command.";

impl PluginsArgs {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let (mut words, mut libraries, mut json) = (Vec::new(), Vec::new(), false);
        let (mut at, mut folder, mut replace) = (None, None, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--json" => json = true,
                "--library" => libraries.push(
                    args.next()
                        .ok_or_else(|| "--library needs a folder".to_string())?
                        .clone(),
                ),
                "--at" => {
                    at = Some(
                        args.next()
                            .ok_or("--at needs a branch, a tag or a commit")?,
                    )
                }
                "--folder" => folder = Some(args.next().ok_or("--folder needs a folder")?),
                "--replace" => replace = true,
                a if a.starts_with("--") => return Err(format!("unknown option {a}")),
                _ => words.push(arg.as_str()),
            }
        }
        let action = match words.get(1..).unwrap_or_default() {
            [] => Action::List,
            ["add", address] if Address::is_one(address) => {
                let mut address = Address::parse(address)?;
                if let Some(at) = at.take() {
                    address = address.at(at)?;
                }
                if let Some(folder) = folder.take() {
                    address = address.folder(folder)?;
                }
                Action::Get(address)
            }
            ["add", plugin] => Action::Add(plugin.to_string()),
            ["updates"] => Action::Updates,
            ["update", id] => Action::Update {
                id: id.to_string(),
                replace: std::mem::take(&mut replace),
            },
            ["restore"] => Action::Restore,
            ["remove", id] => Action::Remove(id.to_string()),
            ["on", id] => Action::Enable(id.to_string(), true),
            ["off", id] => Action::Enable(id.to_string(), false),
            ["set", id, name, value] => Action::Set {
                id: id.to_string(),
                name: name.to_string(),
                value: value.to_string(),
            },
            [verb @ ("updates" | "restore"), ..] => {
                return Err(format!("{verb} takes nothing more"));
            }
            [verb @ ("add" | "update" | "remove" | "on" | "off"), ..] => {
                return Err(format!("{verb} takes one plugin"));
            }
            ["set", ..] => return Err("set takes a plugin, a setting and a value".into()),
            [other, ..] => {
                return Err(format!(
                    "unknown plugins command {other} (add, updates, update, restore, remove, on, off, set)"
                ));
            }
        };
        if at.is_some() || folder.is_some() {
            return Err("--at and --folder go with add and an address".into());
        }
        if replace {
            return Err("--replace goes with update".into());
        }
        if json && action != Action::List {
            return Err("--json is for the list".into());
        }
        Ok(Self {
            project: words.first().map_or_else(|| ".".into(), |w| w.to_string()),
            action,
            libraries,
            json,
        })
    }
}

/// Run `ember-editor plugins`; returns the exit code.
pub fn run(args: PluginsArgs) -> i32 {
    let Some(root) = crate::project::project_dir(Path::new(&args.project)) else {
        eprintln!(
            "ember-editor: {}: not a game folder (no game.eproject)",
            args.project
        );
        return 2;
    };
    let mut libraries: Vec<PathBuf> = args.libraries.iter().map(PathBuf::from).collect();
    libraries.extend(
        crate::prefs::EditorSettings::load(&crate::recent::config_dir()).plugin_libraries(),
    );
    let trash = crate::files::trash_dir(&root);
    let done = match &args.action {
        Action::List => {
            let listing = Listing::read(&root, &libraries);
            print!(
                "{}",
                if args.json {
                    listing_json(&listing)
                } else {
                    listing_text(&listing)
                }
            );
            return i32::from(listing.broken.is_some() || listing.broken_lock.is_some());
        }
        Action::Add(plugin) => {
            let listing = Listing::read(&root, &libraries);
            let from = if Path::new(plugin)
                .join(ember_assets::plugins::PLUGIN_FILE)
                .is_file()
            {
                Ok(PathBuf::from(plugin))
            } else {
                listing
                    .get(plugin)
                    .and_then(|row| row.library.clone())
                    .ok_or_else(|| {
                        format!(
                            "{plugin}: neither a plugin's folder (it has no plugin.ron) nor a \
                             plugin of a library"
                        )
                    })
            };
            from.and_then(|from| {
                add(&root, &from, &trash).map(|done| {
                    let id = done.id;
                    if done.updated {
                        format!("updated {id} (the copy it replaces is in the trash)")
                    } else {
                        format!("added {id}, turned on")
                    }
                })
            })
        }
        Action::Get(address) => {
            eprintln!("getting {}", plugin_git::short(&address.url));
            get(&root, address, &trash)
        }
        Action::Updates => plugin_git::check(&root, None).and_then(|checked| {
            let text = updates_text(&checked);
            if checked.iter().any(|c| c.result.is_err()) {
                print!("{text}");
                return Err("not every address could be asked".into());
            }
            Ok(text.trim_end().to_string())
        }),
        Action::Update { id, replace } => update(&root, id, *replace, &trash),
        Action::Restore => restore(&root, &trash),
        Action::Remove(id) => {
            remove(&root, id, &trash).map(|()| format!("removed {id} (it is in the trash)"))
        }
        Action::Enable(id, on) => set_enabled(&root, id, *on)
            .map(|()| format!("{id} is {}", if *on { "on" } else { "off" })),
        Action::Set { id, name, value } => manifest_of(&root, id)
            .and_then(|manifest| {
                let setting = manifest
                    .setting(name)
                    .ok_or_else(|| format!("the plugin `{id}` has no setting `{name}`"))?;
                parse_value(&setting.default, value)
            })
            .and_then(|value| {
                set_setting(&root, id, name, &value).map(|()| format!("{id}: {name} = {value}"))
            }),
    };
    match done {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("ember-editor: {e}");
            1
        }
    }
}

/// `add <address>`: the one plugin the address holds.
fn get(root: &Path, address: &Address, trash: &Path) -> Result<String, String> {
    let offers = plugin_git::look(address)?;
    let [offer] = offers.as_slice() else {
        let folders: Vec<&str> = offers.iter().map(|o| o.source.folder.as_str()).collect();
        return Err(format!(
            "it holds {} plugins: name one with --folder ({})",
            offers.len(),
            folders.join(", ")
        ));
    };
    let done = plugin_git::install(root, offer, trash)?;
    let (id, version, words) = (&done.id, &offer.source.version, offer.source.words());
    Ok(if done.updated {
        format!("updated {id} to {version} from {words} (the copy it replaces is in the trash)")
    } else {
        format!("added {id} {version} from {words}, turned on")
    })
}

/// `update <id>`: one of a library, or of an address, is refused over a
/// copy the game changed, unless told to replace it.
fn update(root: &Path, id: &str, replace: bool, trash: &Path) -> Result<String, String> {
    let checked = plugin_git::check(root, Some(id))?;
    let Some(checked) = checked.into_iter().next() else {
        manifest_of(root, id)?;
        return Err(format!(
            "{id} did not come from an address: `add` it again from its folder or library"
        ));
    };
    let Some(new) = checked.result.map_err(|e| format!("{id}: {e}"))? else {
        return Ok(format!("{id} is up to date"));
    };
    if let (false, Some(warning)) = (replace, new.warning()) {
        let warning = match new.edited {
            Edited::Files(_) => warning.trim_end_matches('.').to_string(),
            _ => "whether this game changed its copy cannot be told".into(),
        };
        return Err(format!(
            "{id}: {warning}. --replace updates it all the same (its copy goes to the trash)"
        ));
    }
    plugin_git::install(root, &new.offer, trash)?;
    Ok(format!(
        "updated {id} from {} to {} (the copy it replaces is in the trash)\n{}",
        new.have,
        new.version(),
        bullets(&new.change_lines())
    ))
}

/// `restore`: every plugin whose folder is gone and whose commit is
/// known.
fn restore(root: &Path, trash: &Path) -> Result<String, String> {
    let offers: Vec<Offer> = plugin_git::missing(root, None)?;
    if offers.is_empty() {
        return Ok("nothing to restore: every plugin of plugins.lock is there".into());
    }
    let mut lines = Vec::new();
    for offer in &offers {
        plugin_git::put_back(root, offer, trash)?;
        lines.push(format!(
            "restored {} from {}",
            offer.id,
            offer.source.words()
        ));
    }
    Ok(lines.join("\n"))
}

fn bullets(lines: &[String]) -> String {
    let lines: Vec<String> = lines.iter().map(|l| format!("  - {l}")).collect();
    lines.join("\n")
}

/// What `updates` found, as people read it.
pub fn updates_text(checked: &[Checked]) -> String {
    use std::fmt::Write;
    if checked.is_empty() {
        return "no plugin of the game came from an address\n".into();
    }
    let mut out = String::new();
    for Checked { id, result } in checked {
        let _ = match result {
            Err(e) => writeln!(out, "{id}: {e}"),
            Ok(None) => writeln!(out, "{id}: up to date"),
            Ok(Some(new)) => {
                let _ = writeln!(out, "{id}: {} -> {}", new.have, new.version());
                let _ = writeln!(out, "{}", bullets(&new.change_lines()));
                if let Some(why) = new.offer.manifest.as_ref().ok().and_then(blocked) {
                    let _ = writeln!(out, "  {why}");
                }
                match new.warning() {
                    Some(warning) => writeln!(out, "  {warning}"),
                    None => Ok(()),
                }
            }
        };
    }
    out
}

/// The list as people read it.
pub fn listing_text(listing: &Listing) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    if let Some(broken) = &listing.broken {
        let _ = writeln!(out, "{broken}");
    }
    if let Some(broken) = &listing.broken_lock {
        let _ = writeln!(out, "{broken}");
    }
    if listing.rows.is_empty() {
        out.push_str("no plugins: the game has none, and no library offers any\n");
        return out;
    }
    let width = listing.rows.iter().map(|r| r.id.len()).max().unwrap_or(0);
    for row in &listing.rows {
        let state = match (row.installed, row.enabled) {
            (true, true) => "on ",
            (true, false) => "off",
            (false, _) => " + ",
        };
        let _ = write!(out, "{state}  {:width$}  ", row.id);
        match &row.manifest {
            Ok(m) => {
                let _ = write!(out, "{} {}", m.name, m.version);
                if let Some(new) = &row.update {
                    let _ = write!(out, " (the library has {new})");
                }
                if !row.installed {
                    out.push_str(" (in a library, not in the game)");
                }
                if !m.ships {
                    out.push_str(", not in builds");
                }
                if let Some(why) = &row.blocked {
                    let _ = write!(out, ". {why}");
                }
                out.push('\n');
                if !m.description.is_empty() {
                    let _ = writeln!(out, "     {:width$}  {}", "", m.description);
                }
                if let Some(source) = &row.source {
                    let _ = writeln!(out, "     {:width$}  from {}", "", source.words());
                }
                for setting in &m.settings {
                    if let Some(value) = row.value(&setting.name) {
                        let changed = if value == setting.default {
                            ""
                        } else {
                            " (set)"
                        };
                        let _ = writeln!(
                            out,
                            "     {:width$}  {} = {value}{changed}",
                            "", setting.name
                        );
                    }
                }
            }
            Err(e) => {
                let _ = writeln!(out, "does not read: {e}");
            }
        }
    }
    out
}

/// The list as JSON: an object with `plugins`, and `error` when
/// `plugins.ron` does not read.
pub fn listing_json(listing: &Listing) -> String {
    use serde_json::{Value, json};
    let value = |v: &SettingValue| match v {
        SettingValue::Bool(b) => json!(b),
        SettingValue::Int(i) => json!(i),
        SettingValue::Float(f) => json!(f),
        SettingValue::Text(t) => json!(t),
    };
    let rows: Vec<Value> = listing
        .rows
        .iter()
        .map(|row| {
            let mut out = json!({
                "id": row.id,
                "installed": row.installed,
                "enabled": row.enabled,
                "library": row.library.as_ref().map(|p| p.to_string_lossy()),
                "update": row.update,
                "blocked": row.blocked,
                "source": row.source,
            });
            match &row.manifest {
                Ok(m) => {
                    out["name"] = json!(m.name);
                    out["version"] = json!(m.version);
                    out["description"] = json!(m.description);
                    out["ships"] = json!(m.ships);
                    out["settings"] = m
                        .settings
                        .iter()
                        .map(|s| {
                            json!({
                                "name": s.name,
                                "value": row.value(&s.name).as_ref().map(value),
                                "default": value(&s.default),
                                "description": s.description,
                            })
                        })
                        .collect();
                }
                Err(e) => out["error"] = json!(e),
            }
            out
        })
        .collect();
    let mut text = serde_json::to_string_pretty(&json!({
        "plugins": rows,
        "error": listing.broken.as_ref().or(listing.broken_lock.as_ref()),
    }))
    .unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ember-editor-plugins-{name}-{}",
            std::process::id()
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
    fn the_listing_has_the_games_plugins_then_the_librarys() {
        let base = dir("listing");
        let (game, library) = (base.join("game"), base.join("library"));
        write(
            &library,
            "kit/plugin.ron",
            r#"(name: "Kit", version: "1.1",
            settings: [(name: "speed", default: 1.0, max: 4.0)])"#,
        );
        write(&library, "kit/kit.luau", "return 2");
        write(
            &library,
            "dev-tool/plugin.ron",
            r#"(name: "Dev Tool", ships: false)"#,
        );
        write(
            &library,
            "future/plugin.ron",
            r#"(name: "Future", needs: "99.0")"#,
        );
        write(
            &game,
            "plugins/kit/plugin.ron",
            r#"(name: "Kit", version: "1.0",
            settings: [(name: "speed", default: 1.0, max: 4.0)])"#,
        );
        write(&game, "plugins/own/plugin.ron", r#"(name: "Own")"#);
        write(
            &game,
            "plugins.ron",
            r#"(plugins: {"kit": (settings: {"speed": 2.0})})"#,
        );

        let libraries = [library.clone(), game.join("plugins")];
        let trash = base.join("trash");
        let list = Listing::read(&game, &libraries);
        assert_eq!(list.broken, None);
        let ids: Vec<(&str, bool)> = list
            .rows
            .iter()
            .map(|r| (r.id.as_str(), r.installed))
            .collect();
        assert_eq!(
            ids,
            [
                ("kit", true),
                ("own", true),
                ("dev-tool", false),
                ("future", false)
            ]
        );
        let kit = list.get("kit").unwrap();
        assert!(kit.enabled);
        assert_eq!(kit.update.as_deref(), Some("1.1"));
        assert_eq!(kit.value("speed"), Some(SettingValue::Float(2.0)));
        assert_eq!(kit.name(), "Kit");
        let own = list.get("own").unwrap();
        assert!(!own.enabled && own.library.is_none() && own.update.is_none());
        assert!(list.get("future").unwrap().blocked.is_some());

        // Add from the library: copied and on. Update: the settings stay.
        let added = |id: &str, updated| Added {
            id: id.into(),
            updated,
        };
        assert_eq!(
            add(&game, &library.join("dev-tool"), &trash).unwrap(),
            added("dev-tool", false)
        );
        assert_eq!(
            add(&game, &library.join("kit"), &trash).unwrap(),
            added("kit", true)
        );
        assert!(add(&game, &library.join("future"), &trash).is_err());
        let list = Listing::read(&game, &libraries);
        assert!(list.get("dev-tool").unwrap().enabled);
        let kit = list.get("kit").unwrap();
        assert_eq!(kit.update, None);
        assert_eq!(kit.manifest.as_ref().unwrap().version, "1.1");
        assert_eq!(kit.value("speed"), Some(SettingValue::Float(2.0)));
        assert!(game.join("plugins/kit/kit.luau").is_file());
        assert!(
            trash.join("kit/plugin.ron").is_file(),
            "the copy the update replaced is in the trash"
        );

        // A plugin turned off by hand stays off through an update.
        set_enabled(&game, "kit", false).unwrap();
        add(&game, &library.join("kit"), &trash).unwrap();
        assert!(!Listing::read(&game, &libraries).get("kit").unwrap().enabled);

        // So does one plugins.ron never named: a folder made by hand.
        write(
            &game,
            "plugins/dev-tool/plugin.ron",
            r#"(name: "Dev Tool")"#,
        );
        let mut file = PluginsFile::load(&game).unwrap();
        file.plugins.remove("dev-tool");
        file.save(&game).unwrap();
        assert_eq!(
            add(&game, &library.join("dev-tool"), &trash).unwrap(),
            added("dev-tool", true)
        );
        assert!(
            !Listing::read(&game, &libraries)
                .get("dev-tool")
                .unwrap()
                .enabled
        );

        // A plugin whose file does not read can be turned off (while on
        // it stops the game), not on.
        write(&game, "plugins/own/plugin.ron", "(name: )");
        set_enabled(&game, "own", true).unwrap_err();
        let mut file = PluginsFile::load(&game).unwrap();
        file.set_enabled("own", true);
        file.save(&game).unwrap();
        set_enabled(&game, "own", false).unwrap();
        assert!(!PluginsFile::load(&game).unwrap().is_enabled("own"));
        write(&game, "plugins/own/plugin.ron", r#"(name: "Own")"#);

        // What plugins.ron names with no folder is listed, and can be
        // turned off or taken out of the file.
        let mut file = PluginsFile::load(&game).unwrap();
        file.set_enabled("lost", true);
        file.save(&game).unwrap();
        let list = Listing::read(&game, &libraries);
        let lost = list.get("lost").unwrap();
        assert!(lost.lost && lost.installed && lost.enabled && lost.manifest.is_err());
        set_enabled(&game, "lost", false).unwrap();
        assert!(
            !Listing::read(&game, &libraries)
                .get("lost")
                .unwrap()
                .enabled
        );
        remove(&game, "lost", &trash).unwrap();
        assert!(Listing::read(&game, &libraries).get("lost").is_none());
        assert!(!trash.join("lost").exists(), "there was no folder to move");

        set_enabled(&game, "own", true).unwrap();
        set_setting(&game, "kit", "speed", &SettingValue::Int(3)).unwrap();
        assert!(set_setting(&game, "kit", "speed", &SettingValue::Float(9.0)).is_err());
        assert!(set_setting(&game, "kit", "nope", &SettingValue::Int(1)).is_err());
        assert!(set_enabled(&game, "nope", true).is_err());
        let list = Listing::read(&game, &libraries);
        assert!(list.get("own").unwrap().enabled);
        assert_eq!(
            list.get("kit").unwrap().value("speed"),
            Some(SettingValue::Float(3.0))
        );

        remove(&game, "kit", &trash).unwrap();
        assert!(remove(&game, "kit", &trash).is_err());
        assert!(
            trash.join("kit 3/plugin.ron").is_file(),
            "it is in the trash"
        );
        let list = Listing::read(&game, &libraries);
        assert!(
            !list.get("kit").unwrap().installed,
            "the library still has it"
        );

        write(&game, "plugins.ron", "(plugins: oops)");
        assert!(Listing::read(&game, &libraries).broken.is_some());
        assert!(
            set_enabled(&game, "own", false).is_err(),
            "nothing is written over it"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_typed_value_takes_the_settings_kind() {
        use SettingValue::{Bool, Float, Int, Text};
        assert_eq!(parse_value(&Bool(false), " on "), Ok(Bool(true)));
        assert_eq!(parse_value(&Bool(true), "false"), Ok(Bool(false)));
        assert!(parse_value(&Bool(true), "maybe").is_err());
        assert_eq!(parse_value(&Int(0), "12"), Ok(Int(12)));
        assert!(parse_value(&Int(0), "1.5").is_err());
        assert_eq!(parse_value(&Float(0.0), "1.5"), Ok(Float(1.5)));
        assert_eq!(parse_value(&Float(0.0), "2"), Ok(Float(2.0)));
        assert_eq!(
            parse_value(&Text(String::new()), " F1 "),
            Ok(Text("F1".into()))
        );
    }
}
