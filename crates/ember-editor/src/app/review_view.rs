//! You keep or reject an AI's changes (ADR-160): the task under way, its
//! chip in the top bar, its changes in the left dock and the one looked
//! at over the view. Only the user ends a task:
//! no tool does.

use super::debug_view::DebugAction;
use super::frame::{self, SideTool};
use super::molecules::{self, ChangeRow};
use super::style::{self, Tone, space};
use super::{
    EditorApp, EditorCommand, MenuBar, Request, Toolbar, add, atoms, node_mut, pin_panel,
    set_visible,
};
use crate::bridge::{Call, Reply, SessionAt};
use crate::find::Change as TextChange;
use crate::icons::{Icon, IconSheet, More};
use crate::play::OutputLine;
use crate::review::{self, Change, FileChange, Side, Snapshot};
use ember_assets::AssetServer;
use ember_core::Variant;
use ember_core::math::Rect;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The bridge's ops that can change the game.
const CHANGING: [&str; 6] = [
    "run_luau",
    "animation_change",
    "sound_change",
    "skeleton_change",
    "undo",
    "redo",
];

fn may_change(call: &Call) -> bool {
    CHANGING.contains(&call.op.as_str()) || (call.op == "replace" && replaces(&call.args))
}

/// `replace_in_project` only answers with what it would change unless
/// told to.
pub(super) fn replaces(args: &Value) -> bool {
    args["apply"] == true || args["undo"] == true
}

/// How often the chip looks at the files, for what an AI writes with its
/// own tools.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What a button of the chip or the window does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReviewAction {
    Open,
    Close,
    Keep,
    RejectAll,
    Reject(String),
    Restore,
    /// Show a change in the centre.
    Look(String),
    /// Open its file.
    Edit(String),
}

#[derive(Default)]
pub(super) struct ReviewState {
    task: Option<Task>,
    /// What the last reject took away.
    rejected: Option<Rejected>,
    /// The outcome, to tell the client once.
    outcome: Option<&'static str>,
    chip: Option<NodeId>,
    /// The list in the left dock, and the change looked at over the view.
    list: Option<NodeId>,
    page: Option<NodeId>,
    look: Option<String>,
    /// A reject or a restore is showing a scene.
    showing: bool,
    actions: Vec<(NodeId, ReviewAction)>,
    changes: Vec<FileChange>,
    looked: Option<Instant>,
    /// The window's words are out of date.
    stale: bool,
}

struct Task {
    by: String,
    reason: String,
    snapshot: Snapshot,
    /// The scene open when the task began, and those opened since.
    scenes: BTreeMap<PathBuf, Before>,
    /// Open scripts with unsaved work that the client changed: their
    /// text before, and as it left it.
    texts: BTreeMap<String, (String, String)>,
    /// Files the user changed during the task too.
    yours: BTreeSet<String>,
    /// The open scene and its revision after the last call that may have
    /// changed it: another revision is the user's work.
    at: Option<(PathBuf, u64)>,
    /// The open scene's texts the client left, so that the user's undo
    /// back to one is not taken for work of theirs.
    left: BTreeSet<u64>,
}

/// A scene before the task touched it.
struct Before {
    text: String,
    /// It was on screen when the task began, so `text` may hold work the
    /// user had not saved.
    first: bool,
    /// Nothing was: `text` is the file as the editor shows it.
    saved: bool,
}

impl Before {
    /// A scene opened after the task began.
    fn later(text: String) -> Self {
        Self {
            text,
            first: false,
            saved: true,
        }
    }
}

#[derive(Default)]
struct Rejected {
    files: Vec<GoneFile>,
    /// The scenes as they were on screen.
    scenes: Vec<GoneScene>,
    /// Open scripts' unsaved text: put back, and taken away.
    texts: BTreeMap<String, (String, String)>,
    game: PathBuf,
}

struct GoneFile {
    path: String,
    bytes: Option<Vec<u8>>,
    /// What the reject left there.
    left: Option<Vec<u8>>,
}

struct GoneScene {
    path: PathBuf,
    text: String,
    /// What the reject left on screen.
    left: Option<String>,
}

impl Rejected {
    /// A later reject of the same task: both can be restored.
    fn add(&mut self, later: Rejected) {
        self.game = later.game;
        self.files
            .retain(|f| later.files.iter().all(|l| l.path != f.path));
        self.files.extend(later.files);
        self.scenes
            .retain(|s| later.scenes.iter().all(|l| l.path != s.path));
        self.scenes.extend(later.scenes);
        self.texts.extend(later.texts);
    }
}

impl ReviewState {
    pub(super) fn action(&self, button: NodeId) -> Option<ReviewAction> {
        self.actions
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, a)| a.clone())
    }

    fn open(&self) -> bool {
        self.list.is_some()
    }
}

pub(crate) fn json_of(value: &Variant) -> Value {
    match value {
        Variant::Nil => Value::Null,
        Variant::Bool(b) => json!(b),
        Variant::Int(i) => json!(i),
        Variant::Float(f) => json!(f),
        Variant::String(s) | Variant::ObjectRef(s) => json!(s),
        Variant::Vec2(v) => json!([v.x, v.y]),
        Variant::Color(c) => json!([c.r, c.g, c.b, c.a]),
        Variant::Array(a) => Value::Array(a.iter().map(json_of).collect()),
        Variant::Map(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), json_of(v))).collect()),
        _ => Value::Null,
    }
}

impl EditorApp {
    /// The review window is open: the editor under it takes nothing.
    pub(super) fn reviewing(&self) -> bool {
        self.review.open()
    }

    fn game_dir(&self) -> Option<PathBuf> {
        let dir = self.files_root()?;
        Some(crate::project::project_dir(&dir).unwrap_or(dir))
    }

    /// The open scene's file and its text as on screen.
    fn scene_text(&self) -> Option<(PathBuf, String)> {
        let path = self.doc.path()?.to_path_buf();
        Some((path, self.doc.to_scene().ok()?.to_ron()))
    }

    fn begin_task(&mut self, by: &str, reason: &str) -> Result<(), String> {
        static COPIES: AtomicU32 = AtomicU32::new(0);
        let game = self.game_dir().ok_or("no game is open")?;
        let store = match &self.bridge.at {
            Some(SessionAt::In(dir)) => dir.clone(),
            _ => crate::recent::config_dir(),
        };
        review::remove_left_copies(&store.join("review"));
        let copy = store.join("review").join(format!(
            "{}-{}",
            std::process::id(),
            COPIES.fetch_add(1, Ordering::Relaxed)
        ));
        let snapshot = Snapshot::take(&game, &copy)?;
        let scene = self.scene_text();
        let saved = !self.doc.is_dirty();
        self.review.task = Some(Task {
            by: by.into(),
            reason: reason.into(),
            snapshot,
            scenes: scene
                .into_iter()
                .map(|(path, text)| {
                    let first = true;
                    (path, Before { text, first, saved })
                })
                .collect(),
            texts: BTreeMap::new(),
            yours: BTreeSet::new(),
            at: None,
            left: BTreeSet::new(),
        });
        self.note_client_work();
        self.review.rejected = None;
        self.review.changes.clear();
        self.review.stale = true;
        Ok(())
    }

    /// A tool to picture (`EMBER_EDITOR_TOOL`).
    pub(crate) fn dev_tool(&mut self, tool: &str) {
        match tool {
            "debug" => self.pending.push(Request::Debug(DebugAction::Show)),
            // Once the game runs.
            "held" => self.frame.hold_in = 8,
            "review" => {
                let _ = self.begin_task("Claude", "Make the title breathe");
                if let Some(task) = &mut self.review.task {
                    task.at = None;
                }
                self.request(EditorCommand::Rename("Title by Claude".into()));
                self.pending.push(Request::Review(ReviewAction::Open));
            }
            _ => {}
        }
    }

    /// The open scene is as a client's call left it.
    fn note_client_work(&mut self) {
        let Some((path, text)) = self.scene_text() else {
            return;
        };
        let revision = self.doc.revision();
        if let Some(task) = &mut self.review.task {
            task.at = Some((path, revision));
            task.left.insert(crate::recovery::fingerprint(&text));
        }
    }

    /// What changed in the open scene since a client's last call is the
    /// user's.
    fn note_user_work(&mut self) {
        let Some((path, revision)) = self.review.task.as_ref().and_then(|t| t.at.clone()) else {
            return;
        };
        let now = self.doc.revision();
        if now == revision || self.doc.path() != Some(path.as_path()) {
            return;
        }
        let text = self.scene_text().map(|(_, text)| text);
        let Some(task) = &mut self.review.task else {
            return;
        };
        task.at = Some((path.clone(), now));
        if text.is_some_and(|t| !task.left.contains(&crate::recovery::fingerprint(&t)))
            && let Some(rel) = crate::scene_rel_path(task.snapshot.game(), &path)
        {
            task.yours.insert(rel);
        }
    }

    /// Another scene was opened: what it is compared with.
    pub(super) fn review_scene_opened(&mut self) {
        if self.review.task.is_none() {
            return;
        }
        if !self.review.showing
            && let Some((path, text)) = self.scene_text()
            && let Some(task) = &mut self.review.task
        {
            task.scenes.insert(path, Before::later(text));
        }
        self.note_client_work();
    }

    /// A script opened another scene, and may have changed it already:
    /// it is compared with its file.
    pub(super) fn review_scene_swapped(&mut self) {
        if self.review.task.is_none() {
            return;
        }
        let (Some(path), Some(root)) = (self.doc.path(), self.scene_root.clone()) else {
            return;
        };
        let path = path.to_path_buf();
        let text = AssetServer::new(&root)
            .ok()
            .and_then(|assets| {
                crate::Document::open_with(&path, self.doc.shared_classes(), assets).ok()
            })
            .and_then(|doc| Some(doc.to_scene().ok()?.to_ron()));
        if let (Some(text), Some(task)) = (text, &mut self.review.task) {
            task.scenes.insert(path, Before::later(text));
        }
    }

    /// The task's changes now: the files that differ, and the open scene
    /// when it differs only on screen.
    fn task_changes(&self) -> Vec<FileChange> {
        let Some(task) = &self.review.task else {
            return Vec::new();
        };
        let mut changes = task.snapshot.changes();
        if let Some((path, now)) = self.scene_text()
            && let Some(before) = task.scenes.get(&path)
            && before.text != now
            && let Some(rel) = crate::scene_rel_path(task.snapshot.game(), &path)
        {
            match changes.iter_mut().find(|c| c.path == rel) {
                Some(entry) if before.first => {
                    entry.nodes = review::node_changes(&before.text, &now);
                }
                // Opened after the client changed its file, maybe.
                Some(entry) => {
                    if let Some(old) = task.snapshot.old(&rel) {
                        entry.nodes = review::node_changes(&String::from_utf8_lossy(&old), &now);
                    }
                }
                None => {
                    if let Some(mut entry) =
                        review::describe(rel, Some(before.text.as_bytes()), Some(now.as_bytes()))
                    {
                        entry.unsaved = true;
                        changes.push(entry);
                    }
                }
            }
        }
        for (path, (before, _)) in &task.texts {
            if let Some(now) = self.unsaved_text(path)
                && changes.iter().all(|c| c.path != *path)
                && let Some(mut entry) =
                    review::describe(path.clone(), Some(before.as_bytes()), Some(now.as_bytes()))
            {
                entry.unsaved = true;
                changes.push(entry);
            }
        }
        for change in &mut changes {
            change.you_saved = task.yours.contains(&change.path);
        }
        changes
    }

    /// The text of a script open with unsaved work.
    fn unsaved_text(&self, path: &str) -> Option<&str> {
        let s = self.scripts.iter().find(|s| s.path == path)?;
        s.is_dirty().then_some(s.text.as_str())
    }

    /// A client is about to change these files: the open ones with
    /// unsaved work are not on disk to be compared.
    pub(super) fn review_texts(&mut self, changes: &[TextChange]) {
        for change in changes {
            if self.unsaved_text(&change.path).is_none() {
                continue;
            }
            if let Some(task) = &mut self.review.task {
                let new = || (change.before.clone(), change.before.clone());
                let text = task.texts.entry(change.path.clone()).or_insert_with(new);
                // Not as the client left it, nor as it was: the user typed.
                if text.1 != change.before && text.0 != change.before {
                    task.yours.insert(change.path.clone());
                }
                text.1.clone_from(&change.after);
            }
        }
    }

    /// Put `to` in the open scripts that still say `from`; the others are
    /// named.
    fn swap_texts<'a>(
        &mut self,
        tree: &mut NodeTree,
        texts: impl Iterator<Item = (&'a String, &'a String, &'a String)>,
    ) -> Vec<String> {
        let mut changed = Vec::new();
        for (path, from, to) in texts {
            if self.unsaved_text(path) != Some(from.as_str()) {
                changed.push(path.clone());
                continue;
            }
            let change = TextChange {
                path: path.clone(),
                before: from.clone(),
                after: to.clone(),
                lines: Vec::new(),
            };
            let state = self.search.state_of(path, to);
            self.change_open(tree, &change, state.as_ref());
        }
        changed
    }

    fn refresh_changes(&mut self) {
        self.note_user_work();
        let changes = self.task_changes();
        if changes != self.review.changes {
            self.review.changes = changes;
            self.review.stale = true;
        }
        self.review.looked = Some(Instant::now());
    }

    /// The task as `review_changes` and `editor.changes()` give it.
    pub(super) fn review_report(&self) -> Option<Variant> {
        let task = self.review.task.as_ref()?;
        Some(review::report(&task.by, &task.reason, &self.task_changes()))
    }

    /// Before a client's call that may change the game: a task to compare
    /// with. Whether this call began it.
    pub(super) fn before_change(&mut self, call: &Call) -> Result<bool, String> {
        self.note_user_work();
        if self.review.task.is_some() || !may_change(call) || self.game_dir().is_none() {
            return Ok(false);
        }
        let (by, reason) = (call.client.clone(), format!("changes by {}", call.client));
        self.begin_task(&by, &reason)
            .map_err(|e| format!("not changed, the user could not review it: {e}"))?;
        Ok(true)
    }

    /// After it: a call that changed nothing leaves no task; and the
    /// client hears what the user decided.
    pub(super) fn after_change(&mut self, call: &Call, began: bool, reply: &mut Reply) {
        if !may_change(call) {
            return;
        }
        self.note_client_work();
        self.refresh_changes();
        if began && self.review.changes.is_empty() {
            self.review.task = None;
        }
        if let Ok(Value::Object(map)) = reply
            && let Some(outcome) = self.review.outcome.take()
        {
            map.insert("review".into(), json!(outcome));
        }
    }

    /// `start_task`.
    pub(super) fn bridge_start_task(&mut self, args: &Value, who: &str) -> Reply {
        let reason = args["reason"].as_str().map(str::trim).unwrap_or("");
        if reason.is_empty() {
            return Err("`reason` says what the task is for".into());
        }
        let told = self.review.outcome.take();
        match &mut self.review.task {
            // The changes so far stay to be judged, under the new name.
            Some(task) => {
                task.reason = reason.into();
                self.review.stale = true;
            }
            None => self.begin_task(who, reason)?,
        }
        self.output
            .push(OutputLine::Info(format!("Bridge · {who}: Task: {reason}")));
        Ok(json!({ "task": reason, "review": told }))
    }

    /// `check_scripts`.
    pub(super) fn bridge_check_scripts(&mut self, args: &Value) -> Reply {
        let Some((game, _)) = &self.project else {
            return Err("no game is open: check_scripts checks a game's scripts".into());
        };
        let found = crate::typecheck::report(game, self.doc.classes(), args["path"].as_str())?;
        let list: Vec<Value> = found.iter().map(json_of).collect();
        Ok(json!({ "problems": list }))
    }

    /// `review_changes`.
    pub(super) fn bridge_review(&mut self) -> Reply {
        self.refresh_changes();
        let report = self.review_report();
        Ok(json!({
            "task": report.as_ref().map(json_of),
            "review": self.review.outcome.take(),
        }))
    }

    /// The times and lengths of the game's files while a task runs, to
    /// see what a command of the user's saves.
    pub(super) fn before_user_command(
        &self,
    ) -> Option<BTreeMap<String, (u64, Option<std::time::SystemTime>)>> {
        let task = self.review.task.as_ref()?;
        Some(review::files(task.snapshot.game()))
    }

    pub(super) fn after_user_command(
        &mut self,
        before: BTreeMap<String, (u64, Option<std::time::SystemTime>)>,
    ) {
        let Some(task) = &mut self.review.task else {
            return;
        };
        for (path, stamp) in review::files(task.snapshot.game()) {
            if before.get(&path) != Some(&stamp) {
                task.yours.insert(path);
                self.review.stale = true;
            }
        }
    }

    pub(super) fn review_act(&mut self, action: ReviewAction, ctx: &mut NodeContext) {
        match action {
            ReviewAction::Open => {
                self.close_menus(ctx.tree());
                self.refresh_changes();
                self.show_review(ctx.tree());
            }
            ReviewAction::Close => self.close_review(ctx.tree()),
            ReviewAction::Keep => {
                if self.review.task.take().is_some() {
                    self.review.outcome = Some("the user kept your changes");
                    self.review.changes.clear();
                    self.status = "Kept the changes".into();
                }
                self.close_review(ctx.tree());
            }
            ReviewAction::Reject(path) => self.reject(&[path], ctx),
            ReviewAction::RejectAll => {
                self.refresh_changes();
                let paths: Vec<String> = self
                    .review
                    .changes
                    .iter()
                    .filter(|c| !c.you_saved)
                    .map(|c| c.path.clone())
                    .collect();
                if paths.is_empty() {
                    self.status = "You changed these too: reject them one by one".into();
                }
                self.reject(&paths, ctx);
            }
            ReviewAction::Restore => self.restore(ctx),
            ReviewAction::Look(path) => {
                self.review.look = Some(path);
                self.review.stale = true;
            }
            ReviewAction::Edit(path) => {
                self.leave_side(ctx.tree());
                self.open_script(&path, ctx);
            }
        }
    }

    fn reject(&mut self, paths: &[String], ctx: &mut NodeContext) {
        if paths.is_empty() {
            return;
        }
        if self.running() {
            self.stop("Stopped to put files back");
        }
        self.note_user_work();
        let screen = self.scene_text();
        let Some(task) = &self.review.task else {
            return;
        };
        let game = task.snapshot.game().to_path_buf();
        let paths = &task.snapshot.in_order(paths);
        let mut gone = Rejected {
            game: game.clone(),
            ..Rejected::default()
        };
        let mut problems = Vec::new();
        for path in paths {
            let unsaved = self
                .review
                .changes
                .iter()
                .any(|c| c.path == *path && c.unsaved);
            if unsaved {
                continue;
            }
            match task.snapshot.reject(path) {
                Ok(bytes) => gone.files.push(GoneFile {
                    path: path.clone(),
                    bytes,
                    left: task.snapshot.now(path),
                }),
                Err(e) => problems.push(e),
            }
        }
        let texts: BTreeMap<String, (String, String)> = (task.texts.iter())
            .filter(|(path, _)| paths.contains(path) && self.unsaved_text(path).is_some())
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect();
        // The open scene goes back on screen too.
        let gone_scene = |path: &PathBuf| {
            crate::scene_rel_path(&game, path).is_some_and(|rel| paths.contains(&rel))
        };
        if let Some((path, text)) = screen
            && gone_scene(&path)
        {
            // Only the first scene may have held unsaved work; a scene
            // the client made has no file left to show.
            let first = task.scenes.iter().find(|(_, b)| b.first);
            let back = match task.scenes.get(&path) {
                Some(b) if b.first => {
                    // Saved then, and the same file now: opened again, it
                    // is saved still.
                    let rel = crate::scene_rel_path(&game, &path);
                    let same = |rel: &String| {
                        let then = task.snapshot.old(rel);
                        then.is_some() && then == task.snapshot.now(rel)
                    };
                    let file = b.saved && rel.as_ref().is_some_and(same);
                    Some((path.clone(), (!file).then(|| b.text.clone())))
                }
                _ if path.is_file() => Some((path.clone(), None)),
                _ => first
                    .filter(|(p, _)| p.is_file())
                    .map(|(p, b)| (p.clone(), gone_scene(p).then(|| b.text.clone()))),
            };
            if let Some((path, text)) = back {
                self.show_scene_text(path, text.as_deref(), ctx);
            }
            let left = self.scene_text().filter(|(p, _)| *p == path);
            gone.scenes.push(GoneScene {
                path,
                text,
                left: left.map(|(_, text)| text),
            });
        }
        let back = texts.iter().map(|(path, (old, new))| (path, new, old));
        let yours = self.swap_texts(ctx.tree(), back);
        gone.texts = texts;
        for path in yours {
            gone.texts.remove(&path);
            problems.push(format!("you changed {path} since: edit it by hand"));
        }
        match &mut self.review.rejected {
            Some(before) => before.add(gone),
            None => self.review.rejected = Some(gone),
        }
        self.after_files_moved();
        self.refresh_changes();
        // Nothing left to judge: the task is over.
        if self.review.changes.is_empty() && problems.is_empty() {
            self.review.task = None;
        }
        self.review.outcome = Some("the user rejected changes of yours: read the files again");
        self.status = match problems.first() {
            Some(e) => format!("Not everything was put back: {e}"),
            None => "Rejected: Restore brings it back".into(),
        };
        self.review.stale = true;
    }

    fn restore(&mut self, ctx: &mut NodeContext) {
        let Some(mut gone) = self.review.rejected.take() else {
            return;
        };
        if self.running() {
            self.stop("Stopped to put files back");
        }
        // What changed since the reject is the user's: it stays, and so
        // does what was rejected, to be restored later.
        let names = review::files(&gone.game);
        let mut kept: BTreeSet<String> = gone
            .files
            .iter()
            .filter(|f| {
                let now = names
                    .contains_key(&f.path)
                    .then(|| std::fs::read(gone.game.join(&f.path)).ok())
                    .flatten();
                now != f.left
            })
            .map(|f| f.path.clone())
            .collect();
        let screen = self.scene_text();
        for scene in &gone.scenes {
            let changed = match &screen {
                Some((path, now)) if *path == scene.path => scene.left.as_ref() != Some(now),
                _ => self.doc.is_dirty(),
            };
            if changed && let Some(rel) = crate::scene_rel_path(&gone.game, &scene.path) {
                kept.insert(rel);
            }
        }
        let game = gone.game.clone();
        let stays = |path: &PathBuf| {
            crate::scene_rel_path(&game, path).is_some_and(|rel| kept.contains(&rel))
        };
        let (left_files, files) = gone.files.into_iter().partition(|f| kept.contains(&f.path));
        gone.files = left_files;
        let (left_scenes, scenes) = gone.scenes.into_iter().partition(|s| stays(&s.path));
        gone.scenes = left_scenes;
        let (files, scenes): (Vec<GoneFile>, Vec<GoneScene>) = (files, scenes);

        let mut problems = Vec::new();
        // Backwards: a name that differs in case only is made last.
        for file in files.iter().rev() {
            if let Err(e) = review::put(&game, &file.path, file.bytes.as_deref()) {
                problems.push(e);
            }
        }
        for scene in &scenes {
            self.show_scene_text(scene.path.clone(), Some(&scene.text), ctx);
        }
        let texts = std::mem::take(&mut gone.texts);
        let again = texts.iter().map(|(path, (old, new))| (path, old, new));
        for path in self.swap_texts(ctx.tree(), again) {
            if let Some(text) = texts.get(&path) {
                gone.texts.insert(path.clone(), text.clone());
            }
            kept.insert(path);
        }
        if !kept.is_empty() {
            self.review.rejected = Some(gone);
        }
        self.after_files_moved();
        self.refresh_changes();
        self.review.outcome = Some("the user restored your changes");
        self.status = match problems.first() {
            Some(e) => format!("Not everything was restored: {e}"),
            None if !kept.is_empty() => format!(
                "Not restored, you changed it since: {}",
                kept.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
            None => "Restored".into(),
        };
        self.review.stale = true;
    }

    /// Open `text` as the scene of `path`: from the file when they agree
    /// or for no text, else as unsaved changes.
    fn show_scene_text(&mut self, path: PathBuf, text: Option<&str>, ctx: &mut NodeContext) {
        let Some(root) = self.scene_root.clone() else {
            return;
        };
        let classes = self.doc.shared_classes();
        let opened = AssetServer::new(&root)
            .map_err(|e| crate::EditorError::Io(e.to_string()))
            .and_then(|assets| {
                let disk = crate::Document::open_with(&path, classes.clone(), assets);
                let Some(text) = text else { return disk };
                if let Ok(doc) = disk
                    && doc.to_scene().is_ok_and(|s| s.to_ron() == text)
                {
                    return Ok(doc);
                }
                let assets =
                    AssetServer::new(&root).map_err(|e| crate::EditorError::Io(e.to_string()))?;
                crate::Document::open_recovered(&path, text, classes.clone(), assets)
            });
        match opened {
            Ok(doc) => {
                self.review.showing = true;
                self.install_doc(doc, ctx);
                self.review.showing = false;
            }
            Err(e) => self.output.push(OutputLine::Error(format!(
                "Review: the scene did not open: {e}"
            ))),
        }
    }

    fn after_files_moved(&mut self) {
        self.outline_stale = true;
        self.inspector_stale = true;
    }

    /// An entry of a menu was chosen.
    pub(super) fn close_menus(&self, tree: &mut NodeTree) {
        if let Some(panels) = self.panels
            && let Some(mut bar) = node_mut::<MenuBar>(tree, panels.menu).cloned()
        {
            bar.close(tree);
            if let Some(slot) = node_mut::<MenuBar>(tree, panels.menu) {
                slot.open = bar.open;
            }
        }
    }

    fn close_review(&mut self, tree: &mut NodeTree) {
        self.clear_review(tree);
        if self.frame.tool == Some(SideTool::Review) {
            self.show_side(None);
        }
    }

    fn clear_review(&mut self, tree: &mut NodeTree) {
        let panels = [self.review.list.take(), self.review.page.take()];
        for panel in panels.into_iter().flatten() {
            tree.remove(panel);
        }
        let chip = self.review.chip;
        self.review
            .actions
            .retain(|(b, a)| *a == ReviewAction::Open || Some(*b) == chip);
    }

    /// The left dock goes back to its own tabs.
    pub(super) fn leave_side(&mut self, tree: &mut NodeTree) {
        self.clear_review(tree);
        self.show_side(None);
    }

    /// The chip in the top bar.
    pub(super) fn review_chip(&self) -> Option<NodeId> {
        self.review.chip
    }

    /// How many files an AI changed and nobody judged yet.
    pub(super) fn review_count(&self) -> usize {
        self.review
            .task
            .as_ref()
            .map_or(0, |_| self.review.changes.len())
    }

    /// Put the side panels where the docks are.
    pub(super) fn place_side_panels(&mut self, tree: &mut NodeTree) {
        if self.frame.tool != Some(SideTool::Review) && self.review.open() {
            self.clear_review(tree);
        }
        let (left, view) = (self.layout.outline(), self.layout.viewport());
        let window = self.layout.window;
        let debug = self.frame.tool == Some(SideTool::Debug);
        for (panel, rect, shown) in [
            (self.debug.panel(), left, debug),
            (self.review.list, left, true),
            (self.review.page, view, true),
        ] {
            if let Some(panel) = panel {
                pin_panel(tree, panel, rect, window);
                set_visible(tree, panel, shown);
            }
        }
    }

    /// Build the list and the change looked at anew.
    fn show_review(&mut self, tree: &mut NodeTree) {
        self.clear_review(tree);
        self.show_side(Some(SideTool::Review));
        self.review.stale = false;
        let p = style::palette();
        let sheet = self.icon_sheet(tree);
        let panel = || {
            Panel::new()
                .with_background(p.dock)
                .with_border(0.0, None)
                .blocking()
        };
        let Some(side) = self.under_frame(tree, panel()) else {
            return;
        };
        self.review.list = Some(side);
        let whole = || {
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT)
        };
        let column = add(tree, side, whole());
        let head = molecules::panel_head(tree, column, "AI changes", "");
        if self.review.task.is_some() {
            add(tree, head.row, atoms::Chip::new("Task open", Tone::Ai));
        }
        let close = add(
            tree,
            head.row,
            frame::icon_button("Close", "Back to the scene tree (Esc)"),
        );
        if let Some(sheet) = sheet {
            frame::only_icon(tree, close, sheet.image(Icon::Close), space::ICON);
        }
        self.review.actions.push((close, ReviewAction::Close));
        let changes = self.review.changes.clone();
        if let Some(task) = &self.review.task {
            let words = add(
                tree,
                column,
                VBox::new()
                    .with_spacing(space::XXS)
                    .with_padding(space::xy(space::SM, space::SM)),
            );
            // The reason as given, a line for each.
            for line in task.reason.lines() {
                add(
                    tree,
                    words,
                    Label::new(line)
                        .with_role(TextRole::Title)
                        .with_size(style::theme().font_size + 2.0)
                        .with_ellipsis(),
                );
            }
            let n = changes.len();
            let plural = if n == 1 { "change" } else { "changes" };
            add(
                tree,
                words,
                Label::new(format!("{} · {n} {plural}", task.by)).with_role(TextRole::Caption),
            );
        }
        style::separator(tree, column, false);
        if changes.is_empty() {
            let room = add(tree, column, Panel::transparent().expanding());
            let (title, note) = if self.review.rejected.is_some() {
                ("Rejected", "Restore works until the next task.")
            } else {
                ("No changes to review", "What an AI changes waits here.")
            };
            let empty = molecules::empty_state(tree, room, title, note);
            if let Some(sheet) = sheet
                && let Some(i) = node_mut::<ember_ui::Icon>(tree, empty.icon)
            {
                i.image = sheet.more(More::Ai);
            }
        } else {
            let scroll = add(tree, column, ScrollContainer::new().expanding());
            let list = add(
                tree,
                scroll,
                VBox::new()
                    .with_spacing(space::XXS)
                    .with_padding(Margins::all(space::SM)),
            );
            let known = |path: &String| changes.iter().any(|c| c.path == *path);
            if !self.review.look.as_ref().is_some_and(known) {
                self.review.look = changes.first().map(|c| c.path.clone());
            }
            for change in &changes {
                let (icon, tint) = file_icon(&change.path);
                let (added, removed) = line_counts(change);
                let row = ChangeRow::new(&change.path, summary(change))
                    .with_lines(added, removed)
                    .with_icon(sheet.map(|s| s.image(icon)), tint)
                    .with_selected(self.review.look.as_ref() == Some(&change.path));
                let id = add(tree, list, row);
                let look = ReviewAction::Look(change.path.clone());
                self.review.actions.push((id, look));
            }
        }
        type Made = (&'static str, fn(&str) -> Button, ReviewAction);
        let mut buttons: Vec<Made> = Vec::new();
        if self.review.task.is_some() {
            buttons.push(("Keep all", molecules::main_button, ReviewAction::Keep));
            buttons.push((
                "Reject all",
                molecules::danger_button,
                ReviewAction::RejectAll,
            ));
        }
        if self.review.rejected.is_some() {
            buttons.push(("Restore", molecules::plain_button, ReviewAction::Restore));
        }
        if !buttons.is_empty() {
            style::separator(tree, column, false);
            let foot = add(
                tree,
                column,
                HBox::new()
                    .with_spacing(space::SM)
                    .with_padding(Margins::all(space::SM)),
            );
            for (text, make, action) in buttons {
                let id = add(tree, foot, make(text));
                self.review.actions.push((id, action));
            }
        }
        let looked = self
            .review
            .look
            .as_ref()
            .and_then(|path| changes.iter().find(|c| c.path == *path));
        if let Some(change) = looked
            && let Some(page) = self.under_frame(tree, panel())
        {
            self.review.page = Some(page);
            let column = add(tree, page, whole());
            self.show_change(tree, column, change, sheet);
        }
        self.place_side_panels(tree);
    }

    /// The change looked at: its file's lines, old and new.
    fn show_change(
        &mut self,
        tree: &mut NodeTree,
        column: NodeId,
        change: &FileChange,
        sheet: Option<IconSheet>,
    ) {
        let (added, removed) = line_counts(change);
        let name = change.path.rsplit('/').next().unwrap_or(&change.path);
        let note = format!("+{added} −{removed}   {}", summary(change));
        let head = molecules::panel_head(tree, column, name, &note);
        let text = change.path.ends_with(".luau") || change.path.ends_with(".eshader");
        let mut button = |tree: &mut NodeTree, button: Button, action| {
            let id = add(
                tree,
                head.row,
                button.with_min_size(Vec2::new(0.0, style::CONTROL_H)),
            );
            self.review.actions.push((id, action));
        };
        if text && change.change != Change::Removed {
            button(
                tree,
                Button::new("Open file").flat(),
                ReviewAction::Edit(change.path.clone()),
            );
        }
        button(
            tree,
            molecules::danger_button("Reject").with_tooltip("Put this file back as it was"),
            ReviewAction::Reject(change.path.clone()),
        );
        let lines = self.diff_lines(change);
        let room = add(
            tree,
            column,
            Panel::new()
                .with_background(style::palette().scene_view)
                .with_border(0.0, None)
                .expanding(),
        );
        if lines.is_empty() {
            let empty = molecules::empty_state(
                tree,
                room,
                "No lines to show",
                "This file is not text, or too much of it changed.",
            );
            if let Some(sheet) = sheet
                && let Some(i) = node_mut::<ember_ui::Icon>(tree, empty.icon)
            {
                i.image = sheet.image(file_icon(&change.path).0);
            }
            return;
        }
        let scroll = add(
            tree,
            room,
            ScrollContainer::new()
                .horizontal()
                .with_anchors(Anchors::FULL_RECT),
        );
        add(tree, scroll, DiffLines::new(lines));
    }

    /// The lines that differ in a changed file, with a few around them.
    fn diff_lines(&self, change: &FileChange) -> Vec<DiffLine> {
        let Some(task) = &self.review.task else {
            return Vec::new();
        };
        let snapshot = &task.snapshot;
        let text = |bytes: Option<Vec<u8>>| match bytes {
            None => Some(String::new()),
            Some(b) => String::from_utf8(b).ok().filter(|t| !t.contains('\0')),
        };
        let script = task.texts.get(&change.path).filter(|_| change.unsaved);
        let (old, now) = if let Some((old, _)) = script {
            let now = self.unsaved_text(&change.path);
            (Some(old.clone()), now.map(str::to_string))
        } else if change.unsaved {
            (
                self.doc
                    .path()
                    .and_then(|p| task.scenes.get(p))
                    .map(|b| b.text.clone()),
                self.scene_text().map(|(_, t)| t),
            )
        } else {
            (
                text(snapshot.old(&change.path)),
                text(snapshot.now(&change.path)),
            )
        };
        let (Some(old), Some(now)) = (old, now) else {
            return Vec::new();
        };
        let Some(all) = review::compared(&old, &now) else {
            return Vec::new();
        };
        let near = |i: usize| {
            let from = i.saturating_sub(AROUND);
            all[from..(i + AROUND + 1).min(all.len())]
                .iter()
                .any(|(side, ..)| *side != Side::Same)
        };
        let mut out = Vec::new();
        let mut skipped = false;
        for (i, &(side, number, text)) in all.iter().enumerate() {
            if !near(i) {
                skipped = true;
                continue;
            }
            if std::mem::take(&mut skipped) {
                out.push(DiffLine::Gap);
            }
            out.push(DiffLine::Text(side, number, text.replace('\t', "    ")));
        }
        out
    }

    /// The chip's words, and the window kept up to date.
    pub(super) fn poll_review(&mut self, tree: &mut NodeTree) {
        if self.review.task.is_some()
            && self.review.looked.is_none_or(|t| t.elapsed() >= LOOK_EVERY)
        {
            self.refresh_changes();
        }
        if let Some(chip) = self.review.chip {
            let count = self.review.changes.len();
            let shown = self.review.task.is_some() && count > 0;
            set_visible(tree, chip, shown);
            if shown
                && let Some(task) = &self.review.task
                && let Some(b) = node_mut::<Button>(tree, chip)
            {
                let plural = if count == 1 { "change" } else { "changes" };
                let words = format!("AI · {count} {plural}");
                if b.text != words {
                    b.set_text(&words);
                    b.base_mut().tooltip = format!("Look at what {} changed", task.by);
                }
                let tone = style::palette().tone(Tone::Ai);
                b.tint = Some(tone.tint);
                b.text_color = Some(tone.ink);
            }
        }
        if self.review.open() && self.review.stale {
            self.show_review(tree);
        }
    }

    /// The chip in the top bar, and Run > Review AI Changes.
    pub(super) fn add_review_buttons(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        let Some(bar) = node_mut::<MenuBar>(tree, panels.menu).cloned() else {
            return;
        };
        let Some(slot) = node_mut::<Toolbar>(tree, panels.toolbar).map(|t| t.file_slot) else {
            return;
        };
        let chip = add(
            tree,
            slot,
            Button::new("AI changes")
                .with_style(ButtonStyle::Accent)
                .with_size(style::theme().font_size_small + 1.0)
                .with_min_size(Vec2::new(0.0, atoms::CHIP_H + space::XXS)),
        );
        set_visible(tree, chip, false);
        self.review.chip = Some(chip);
        self.review.actions.push((chip, ReviewAction::Open));
        if let Some(entry) = bar.add_entry(tree, "Run", "Review AI Changes", "") {
            self.review.actions.push((entry, ReviewAction::Open));
        }
    }
}

/// Lines shown around each change.
const AROUND: usize = 3;
const LINE_H: f32 = 20.0;
/// Before a line's words: its number, then its sign.
const NUMBER_W: f32 = 44.0;
const SIGN_W: f32 = 20.0;

fn file_icon(path: &str) -> (Icon, ember_core::Color) {
    let p = style::palette();
    match path.rsplit('.').next().unwrap_or("") {
        "luau" | "lua" => (Icon::Script, p.tone(Tone::Info).ink),
        "escene" => (Icon::FileScene, p.accent_fg),
        "png" | "jpg" | "aseprite" => (Icon::FileImage, p.kind_visual),
        "ogg" | "wav" | "mp3" | "emix" => (Icon::FileAudio, p.kind_base),
        "eshader" => (Icon::FileShader, p.kind_visual),
        _ => (Icon::File, p.kind_base),
    }
}

fn line_counts(change: &FileChange) -> (usize, usize) {
    let count = |sign: char| change.lines.iter().filter(|l| l.starts_with(sign)).count();
    (count('+'), count('-'))
}

/// A change in words: its nodes, or what became of the file.
fn summary(change: &FileChange) -> String {
    let mut parts = Vec::new();
    for (word, nodes) in [
        ("added", &change.nodes.added),
        ("removed", &change.nodes.removed),
        ("changed", &change.nodes.changed),
    ] {
        let name = |path: &String| path.rsplit('/').next().unwrap_or(path).to_string();
        match nodes.as_slice() {
            [] => {}
            [one] => parts.push(format!("{} {word}", name(one))),
            many => parts.push(format!("{} nodes {word}", many.len())),
        }
    }
    if parts.is_empty() {
        parts.push(format!("File {}", change.change.word()));
    }
    if change.unsaved {
        parts.push("not saved".into());
    }
    if change.you_saved {
        parts.push(
            if change.unsaved {
                "you changed this too"
            } else {
                "you saved this too"
            }
            .into(),
        );
    }
    parts.join(" · ")
}

/// A row of a [`DiffLines`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DiffLine {
    /// Lines that are the same in both, left out.
    Gap,
    Text(Side, usize, String),
}

/// A file's changed lines: old ones on red, new ones on green.
#[derive(Debug, Clone)]
pub struct DiffLines {
    name: String,
    base: ControlBase,
    lines: Vec<DiffLine>,
}

impl DiffLines {
    fn new(lines: Vec<DiffLine>) -> Self {
        Self {
            name: "DiffLines".into(),
            base: ControlBase::new(),
            lines,
        }
    }
}

super::atlas::editor_control!(DiffLines, "EditorDiffLines");

impl Control for DiffLines {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn wants_mouse(&self) -> bool {
        false
    }

    fn measure(&self, available: Vec2, m: &Measure) -> Vec2 {
        let size = m.theme().font_size - 1.0;
        let font = m.theme().font(FontRole::Mono);
        let widest = self
            .lines
            .iter()
            .map(|l| match l {
                DiffLine::Text(_, _, text) => m.text_in(text, size, font).x,
                DiffLine::Gap => 0.0,
            })
            .fold(0.0, f32::max);
        let w = NUMBER_W + SIGN_W + widest + space::LG;
        Vec2::new(
            w.max(available.x.min(4096.0)),
            self.lines.len() as f32 * LINE_H + 2.0 * space::SM,
        )
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let size = ui.theme().font_size - 1.0;
        for (i, line) in self.lines.iter().enumerate() {
            let y = r.y + space::SM + i as f32 * LINE_H;
            let mid = y + LINE_H / 2.0;
            let put = |ui: &mut UiDrawContext, x: f32, text: &str, c| {
                atoms::text_sized(ui, FontRole::Mono, text, Vec2::new(x, mid), size, c);
            };
            let DiffLine::Text(side, number, text) = line else {
                put(ui, r.x + NUMBER_W, "…", p.text_muted);
                continue;
            };
            let marked = match side {
                Side::Same => None,
                Side::Old => Some(("−", Tone::Error)),
                Side::New => Some(("+", Tone::Live)),
            };
            if let Some((sign, tone)) = marked {
                let tone = p.tone(tone);
                ui.draw_background(Rect::new(r.x, y, r.w, LINE_H), tone.tint);
                put(ui, r.x + NUMBER_W + 4.0, sign, tone.ink);
            }
            put(ui, r.x + space::SM, &format!("{number:>4}"), p.text_muted);
            put(ui, r.x + NUMBER_W + SIGN_W, text, p.text);
        }
    }
}

ember_ui::control_node!(DiffLines);
