//! You keep or reject an AI's changes (ADR-160): the task under way, its
//! chip in the top bar and the review window. Only the user ends a task:
//! no tool does.

use super::style::{self, space};
use super::{EditorApp, MenuBar, add, node_mut, place, set_visible};
use crate::bridge::{Call, Reply, SessionAt};
use crate::play::OutputLine;
use crate::review::{self, Change, FileChange, Snapshot};
use ember_assets::AssetServer;
use ember_core::Variant;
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

/// How often the chip looks at the files, for what an AI writes with its
/// own tools.
const LOOK_EVERY: Duration = Duration::from_secs(2);

const WINDOW: Vec2 = Vec2::new(720.0, 520.0);

/// What a button of the chip or the window does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReviewAction {
    Open,
    Close,
    Keep,
    RejectAll,
    Reject(String),
    Restore,
}

#[derive(Default)]
pub(super) struct ReviewState {
    task: Option<Task>,
    /// What the last reject took away.
    rejected: Option<Rejected>,
    /// The outcome, to tell the client once.
    outcome: Option<&'static str>,
    chip: Option<NodeId>,
    window: Option<NodeId>,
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
    /// The open scene when the task began: its file and its text as on
    /// screen.
    scene: Option<(PathBuf, String)>,
    /// Files the user saved during the task.
    saved: BTreeSet<String>,
}

#[derive(Default)]
struct Rejected {
    files: Vec<(String, Option<Vec<u8>>)>,
    /// The open scene as it was on screen.
    scene: Option<(PathBuf, String)>,
    game: PathBuf,
}

impl ReviewState {
    pub(super) fn action(&self, button: NodeId) -> Option<ReviewAction> {
        self.actions
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, a)| a.clone())
    }

    fn open(&self) -> bool {
        self.window.is_some()
    }
}

fn json_of(value: &Variant) -> Value {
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
        let copy = store.join("review").join(format!(
            "{}-{}",
            std::process::id(),
            COPIES.fetch_add(1, Ordering::Relaxed)
        ));
        self.review.task = Some(Task {
            by: by.into(),
            reason: reason.into(),
            snapshot: Snapshot::take(&game, &copy)?,
            scene: self.scene_text(),
            saved: BTreeSet::new(),
        });
        self.review.rejected = None;
        self.review.changes.clear();
        self.review.stale = true;
        Ok(())
    }

    /// The task's changes now: the files that differ, and the open scene
    /// when it differs only on screen.
    fn task_changes(&self) -> Vec<FileChange> {
        let Some(task) = &self.review.task else {
            return Vec::new();
        };
        let mut changes = task.snapshot.changes();
        if let (Some((path, before)), Some((now_path, now))) = (&task.scene, self.scene_text())
            && *path == now_path
            && *before != now
            && let Some(rel) = crate::scene_rel_path(task.snapshot.game(), path)
        {
            match changes.iter_mut().find(|c| c.path == rel) {
                Some(entry) => entry.nodes = review::node_changes(before, &now),
                None => {
                    if let Some(mut entry) =
                        review::describe(rel, Some(before.as_bytes()), Some(now.as_bytes()))
                    {
                        entry.unsaved = true;
                        changes.push(entry);
                    }
                }
            }
        }
        for change in &mut changes {
            change.you_saved = task.saved.contains(&change.path);
        }
        changes
    }

    fn refresh_changes(&mut self) {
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
        if self.review.task.is_some()
            || !CHANGING.contains(&call.op.as_str())
            || self.game_dir().is_none()
        {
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
        if !CHANGING.contains(&call.op.as_str()) {
            return;
        }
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
                task.saved.insert(path);
                self.review.stale = true;
            }
        }
    }

    pub(super) fn review_act(&mut self, action: ReviewAction, ctx: &mut NodeContext) {
        match action {
            ReviewAction::Open => {
                if let Some(panels) = self.panels
                    && let Some(mut bar) = node_mut::<MenuBar>(ctx.tree(), panels.menu).cloned()
                {
                    bar.close(ctx.tree());
                    if let Some(slot) = node_mut::<MenuBar>(ctx.tree(), panels.menu) {
                        slot.open = bar.open;
                    }
                }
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
                self.reject(&paths, ctx);
            }
            ReviewAction::Restore => self.restore(ctx),
        }
    }

    fn reject(&mut self, paths: &[String], ctx: &mut NodeContext) {
        if paths.is_empty() {
            return;
        }
        if self.running() {
            self.stop("Stopped to put files back");
        }
        let screen = self.scene_text();
        let Some(task) = &self.review.task else {
            return;
        };
        let game = task.snapshot.game().to_path_buf();
        let before_scene = task.scene.clone();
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
                Ok(bytes) => gone.files.push((path.clone(), bytes)),
                Err(e) => problems.push(e),
            }
        }
        // The open scene goes back on screen too.
        let open = screen
            .as_ref()
            .and_then(|(p, _)| crate::scene_rel_path(&game, p));
        if let Some((path, before)) = before_scene
            && open.is_some_and(|rel| paths.contains(&rel))
        {
            gone.scene = screen;
            self.show_scene_text(path, &before, ctx);
        }
        self.review.rejected = Some(gone);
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
        let Some(gone) = self.review.rejected.take() else {
            return;
        };
        if self.running() {
            self.stop("Stopped to put files back");
        }
        let mut problems = Vec::new();
        for (path, bytes) in &gone.files {
            if let Err(e) = review::put(&gone.game, path, bytes.as_deref()) {
                problems.push(e);
            }
        }
        if let Some((path, text)) = &gone.scene {
            self.show_scene_text(path.clone(), text, ctx);
        }
        self.after_files_moved();
        self.refresh_changes();
        self.review.outcome = Some("the user restored your changes");
        self.status = match problems.first() {
            Some(e) => format!("Not everything was restored: {e}"),
            None => "Restored".into(),
        };
        self.review.stale = true;
    }

    /// Open `text` as the scene of `path`: from the file when they agree,
    /// else as unsaved changes.
    fn show_scene_text(&mut self, path: PathBuf, text: &str, ctx: &mut NodeContext) {
        let Some(root) = self.scene_root.clone() else {
            return;
        };
        let classes = self.doc.shared_classes();
        let opened = AssetServer::new(&root)
            .map_err(|e| crate::EditorError::Io(e.to_string()))
            .and_then(|assets| {
                let disk = crate::Document::open_with(&path, classes.clone(), assets);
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
            Ok(doc) => self.install_doc(doc, ctx),
            Err(e) => self.output.push(OutputLine::Error(format!(
                "Review: the scene did not open: {e}"
            ))),
        }
    }

    fn after_files_moved(&mut self) {
        self.outline_stale = true;
        self.inspector_stale = true;
    }

    fn close_review(&mut self, tree: &mut NodeTree) {
        if let Some(window) = self.review.window.take() {
            tree.remove(window);
        }
        self.review
            .actions
            .retain(|(_, a)| *a == ReviewAction::Open);
    }

    /// Build the window anew.
    fn show_review(&mut self, tree: &mut NodeTree) {
        self.close_review(tree);
        let Some(panels) = self.panels else { return };
        let p = style::palette();
        let window = self.layout.window;
        let size = WINDOW.min(window - Vec2::splat(space::XXL * 2.0));
        let scrim = add(tree, panels.ui_root, Panel::scrim(p.overlay));
        place::<Panel>(tree, scrim, Vec2::ZERO, window);
        set_visible(tree, scrim, true);
        let card = add(
            tree,
            scrim,
            Panel::new()
                .with_background(p.dialog)
                .with_corner_radius(12.0)
                .floating(),
        );
        place::<Panel>(tree, card, (window - size) * 0.5, size);
        let column = add(
            tree,
            card,
            VBox::new()
                .with_spacing(space::SM)
                .with_padding(space::xy(space::LG, space::LG))
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = match &self.review.task {
            Some(task) => format!("{}: {}", task.by, task.reason),
            None => "AI changes".into(),
        };
        add(tree, column, super::dialog::title_label(head));
        let scroll = add(tree, column, ScrollContainer::new().expanding());
        let list = add(tree, scroll, VBox::new().with_spacing(space::XXS));
        if self.review.changes.is_empty() {
            let words = if self.review.rejected.is_some() {
                "Rejected. Restore brings it back until the next task starts."
            } else {
                "Nothing has changed."
            };
            add(tree, list, Label::new(words));
        }
        for change in self.review.changes.clone() {
            self.add_change(tree, list, &change);
        }
        let foot = add(tree, column, HBox::new().with_spacing(space::SM));
        let mut buttons = vec![("Close", ReviewAction::Close)];
        if self.review.task.is_some() {
            buttons.push(("Keep", ReviewAction::Keep));
            buttons.push(("Reject All", ReviewAction::RejectAll));
        }
        if self.review.rejected.is_some() {
            buttons.push(("Restore", ReviewAction::Restore));
        }
        for (text, action) in buttons {
            let b = add(tree, foot, Button::new(text));
            self.review.actions.push((b, action));
        }
        self.review.window = Some(scrim);
        self.review.stale = false;
    }

    fn add_change(&mut self, tree: &mut NodeTree, list: NodeId, change: &FileChange) {
        let row = add(tree, list, HBox::new().with_spacing(space::SM));
        let mut text = format!("{}  {}", change.change.word(), change.path);
        if change.unsaved {
            text.push_str("  (not saved)");
        }
        if change.you_saved {
            text.push_str("  · you saved this too");
        }
        add(tree, row, Label::new(text).with_ellipsis().expanding());
        // A change on screen alone is what Undo is for, and Reject All.
        let b = add(tree, row, Button::new("Reject").flat());
        self.review
            .actions
            .push((b, ReviewAction::Reject(change.path.clone())));
        let nodes = [
            ("node added", &change.nodes.added),
            ("node removed", &change.nodes.removed),
            ("node changed", &change.nodes.changed),
        ];
        for (what, paths) in nodes {
            for path in paths {
                add(
                    tree,
                    list,
                    Label::new(format!("    {what}: {path}")).with_role(TextRole::Secondary),
                );
            }
        }
        // A scene's nodes say it better than its lines.
        if change.nodes == review::NodeChanges::default() && change.change != Change::Removed {
            for line in &change.lines {
                add(
                    tree,
                    list,
                    Label::new(format!("    {line}"))
                        .with_role(TextRole::Caption)
                        .with_ellipsis(),
                );
            }
        }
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
                let words = format!("{}: {count} {plural}", task.by);
                if b.text != words {
                    b.set_text(&words);
                }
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
        let chip = add(tree, bar.strip, Button::new("AI changes"));
        set_visible(tree, chip, false);
        self.review.chip = Some(chip);
        self.review.actions.push((chip, ReviewAction::Open));
        if let Some(entry) = bar.add_entry(tree, "Run", "Review AI Changes", "") {
            self.review.actions.push((entry, ReviewAction::Open));
        }
    }
}
