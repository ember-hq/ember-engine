//! The editor scripts of a game's plugins (ADR-147), loaded in the
//! window: [`ember_script::editor_plugin`] with the open scene lent to
//! it, as the console's lines are ([`crate::console`]).

use crate::Document;
use crate::play::OutputLine;
use crate::scripting::Workspace;
use ember_core::{ClassDB, Variant};
use ember_scene::{ConsoleReply, NodeId};
use ember_script::editor::SceneEditor;
use ember_script::editor_plugin::{Place, PluginEditor, UiRow};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

/// A command a plugin adds to the Plugins menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCommand {
    /// The plugin, in the order they loaded, and its command.
    pub plugin: usize,
    pub command: usize,
    pub title: String,
    /// The plugin's name.
    pub from: String,
}

/// A row a plugin drew: where a click on it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowRef {
    pub plugin: usize,
    pub place: Place,
    pub act: usize,
}

/// A panel or an inspector section, drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub plugin: usize,
    pub place: Place,
    pub title: String,
    /// Its rows, or why its `draw` failed.
    pub rows: Result<Vec<UiRow>, String>,
}

/// What somebody asks of a plugin.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Command { plugin: usize, command: usize },
    Row { row: RowRef, value: Option<Variant> },
}

/// The files a plugin's editor scripts are read from, as last seen.
type Stamp = Vec<(PathBuf, Option<SystemTime>, u64)>;

struct Loaded {
    dir: PathBuf,
    stamp: Stamp,
    /// Each with the plugin's name.
    plugins: Vec<(String, PluginEditor)>,
    workspace: Option<Workspace>,
}

// A Luau VM is not `Send`: kept by the editor's thread, as the
// console's is.
thread_local! {
    static LOADED: RefCell<Option<Loaded>> = const { RefCell::new(None) };
}

/// The files to watch: `plugins.ron`, and each plugin's `plugin.ron`
/// and scripts.
fn stamp(dir: &Path) -> Stamp {
    fn walk(dir: &Path, depth: usize, out: &mut Stamp) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, out);
                }
            } else if path.extension().is_some_and(|e| e == "luau" || e == "ron") {
                out.push((path, meta.modified().ok(), meta.len()));
            }
        }
    }
    let mut out = Stamp::new();
    let file = dir.join(ember_assets::plugins::PLUGINS_FILE);
    // No `plugins.ron`: no plugin is on, and nothing needs watching.
    let Ok(meta) = std::fs::metadata(&file) else {
        return out;
    };
    out.push((file, meta.modified().ok(), meta.len()));
    walk(&dir.join(ember_assets::plugins::PLUGINS_DIR), 6, &mut out);
    out.sort();
    out
}

/// Load the editor scripts of the plugins that are on in the game at
/// `dir`, unless they are loaded and no file of theirs changed
/// (`None`). `Some`: what they printed and what went wrong; a plugin
/// that does not load adds nothing.
pub fn reload(dir: &Path) -> Option<Vec<OutputLine>> {
    let now = stamp(dir);
    let same = LOADED.with_borrow(|l| l.as_ref().is_some_and(|l| l.dir == dir && l.stamp == now));
    if same {
        return None;
    }
    let mut lines = Vec::new();
    let mut plugins = Vec::new();
    for plugin in crate::plugins::for_scripts(dir).iter() {
        let root = dir.to_path_buf();
        let source = Rc::new(move |p: &str| std::fs::read_to_string(root.join(p)).ok());
        let mut out = |line: &str| lines.push(OutputLine::Print(line.to_string()));
        match PluginEditor::load(&plugin.id, &plugin.settings, source, &mut out) {
            Ok(Some(p)) => plugins.push((plugin.manifest.name.clone(), p)),
            Ok(None) => {}
            Err(e) => lines.push(OutputLine::Error(e.message)),
        }
    }
    LOADED.set(Some(Loaded {
        dir: dir.to_path_buf(),
        stamp: now,
        plugins,
        workspace: None,
    }));
    Some(lines)
}

/// The commands the loaded plugins add, in their order.
pub fn commands() -> Vec<PluginCommand> {
    LOADED.with_borrow(|l| {
        let plugins = l.iter().flat_map(|l| l.plugins.iter().enumerate());
        plugins
            .flat_map(|(plugin, (from, p))| {
                p.commands()
                    .enumerate()
                    .map(move |(command, title)| PluginCommand {
                        plugin,
                        command,
                        title: title.to_string(),
                        from: from.clone(),
                    })
            })
            .collect()
    })
}

/// Whether a loaded plugin adds a panel.
pub fn has_panels() -> bool {
    LOADED.with_borrow(|l| {
        l.iter()
            .flat_map(|l| &l.plugins)
            .any(|(_, p)| p.panels().next().is_some())
    })
}

/// Whether a loaded plugin adds a section for nodes of `class`.
pub fn inspects(class: &str) -> bool {
    LOADED.with_borrow(|l| {
        l.iter()
            .flat_map(|l| &l.plugins)
            .any(|(_, p)| p.inspectors().any(|i| i.class == "*" || i.class == class))
    })
}

/// The open scene, lent for one call.
pub struct Lent {
    pub doc: Document,
    /// Its path from the project folder.
    pub scene: Option<String>,
    pub selection: Vec<NodeId>,
}

/// The scene given back, and what the call answered.
pub struct Back<R> {
    pub doc: Document,
    pub selection: Vec<NodeId>,
    /// A script opened or made another scene.
    pub replaced: bool,
    pub answer: R,
}

/// Lend `lent` to `f` with the loaded plugins; `none` when there are
/// none, or no workspace can be made.
fn lend<R>(
    classes: Arc<ClassDB>,
    lent: Lent,
    none: R,
    f: impl FnOnce(&mut [(String, PluginEditor)], &mut Workspace) -> R,
) -> Back<R> {
    LOADED.with_borrow_mut(|slot| {
        let back = |lent: Lent, answer| Back {
            doc: lent.doc,
            selection: lent.selection,
            replaced: false,
            answer,
        };
        let Some(l) = slot.as_mut() else {
            return back(lent, none);
        };
        if l.workspace.is_none() {
            l.workspace = Workspace::with_classes(&l.dir, classes).ok();
        }
        let Some(w) = l.workspace.as_mut() else {
            return back(lent, none);
        };
        w.adopt(lent.doc, lent.scene);
        w.set_selected(lent.selection);
        let before = w.generation();
        let answer = f(&mut l.plugins, w);
        let replaced = w.generation() != before;
        let selection = w.selected().to_vec();
        let (doc, _) = w.take_document().expect("the workspace holds a document");
        Back {
            doc,
            selection,
            replaced,
            answer,
        }
    })
}

/// Draw every panel, or the sections for the node at `path` of `class`.
/// What the scripts printed comes with them.
pub fn draw(
    classes: Arc<ClassDB>,
    lent: Lent,
    node: Option<(&str, &str)>,
) -> Back<(Vec<Section>, Vec<String>)> {
    lend(classes, lent, Default::default(), |plugins, w| {
        let (mut sections, mut printed) = (Vec::new(), Vec::new());
        for (plugin, (_, p)) in plugins.iter_mut().enumerate() {
            let places: Vec<(Place, String)> = match node {
                None => (p.panels().enumerate())
                    .map(|(i, t)| (Place::Panel(i), t.to_string()))
                    .collect(),
                Some((_, class)) => (p.inspectors().enumerate())
                    .filter(|(_, s)| s.class == "*" || s.class == class)
                    .map(|(i, s)| (Place::Inspector(i), s.title.clone()))
                    .collect(),
            };
            for (place, title) in places {
                let (said, rows) = p.draw(place, node.map(|n| n.0), w);
                printed.extend(said);
                sections.push(Section {
                    plugin,
                    place,
                    title,
                    rows,
                });
            }
        }
        (sections, printed)
    })
}

/// Do what `ask` asks: one undo step. The reply, and the plugin's name
/// and command for what is said about it.
pub fn act(classes: Arc<ClassDB>, lent: Lent, ask: &Ask) -> Back<ConsoleReply> {
    let gone = ConsoleReply::failed("that plugin is not loaded any more");
    lend(classes, lent, gone.clone(), |plugins, w| {
        let w: &mut dyn SceneEditor = w;
        match ask {
            Ask::Command { plugin, command } => match plugins.get(*plugin) {
                Some((_, p)) => p.run_command(*command, w),
                None => gone,
            },
            Ask::Row { row, value } => match plugins.get(row.plugin) {
                Some((_, p)) => p.act(row.place, row.act, value.as_ref(), w),
                None => gone,
            },
        }
    })
}
