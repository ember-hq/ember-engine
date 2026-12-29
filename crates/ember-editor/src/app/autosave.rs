//! Autosave and crash recovery in the editor window (v0.5 D9, ADR-113).
//!
//! The store ([`crate::recovery`]) knows files; this is the editor's
//! side of it:
//!
//! * [`Autosave`] is the state in `EditorApp`: the settings
//!   (`general.autosave`, `general.autosave_seconds`), the timers and the
//!   session that holds the copies.
//! * Each frame costs a few comparisons ([`EditorApp::autosave_frame`]).
//!   A copy is written every N seconds while something is unsaved, and
//!   a moment after a change; a scene is only turned into text when its
//!   revision moved, a script when its text did.
//! * The first frame looks for what an editor that is gone left
//!   unsaved. Found, a small question asks: Restore, Discard or Later
//!   ([`EditorCommand::RecoverRestore`] and the two others).
//! * Restoring opens the scene (and the scripts) as unsaved changes:
//!   nothing is written to the game until the user saves.
//!
//! The status line only says how many files, never where.

use super::alert::{AlertCommands, AlertText};
use super::{EditorApp, EditorCommand, Panels, UnsavedAlert, node_mut};
use crate::prefs::EditorSettings;
use crate::recovery::{Copy, Kind, Offers, RecoveryStore, Session, fingerprint};
use ember_assets::AssetServer;
use ember_scene::{NodeContext, NodeTree};
use std::path::{Path, PathBuf};

/// Seconds a change waits before its copy is written (typing in bursts
/// makes one copy, not one a key).
const SETTLE: f32 = 2.0;

/// The words of the restore question fit this many characters.
const MESSAGE_CHARS: usize = 150;

/// What the frame saw of the unsaved work: it moved, or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Seen {
    revision: u64,
    scene_dirty: bool,
    scripts: usize,
    script_chars: usize,
}

/// Autosave's state, kept in `EditorApp`.
#[derive(Default)]
pub struct Autosave {
    pub enabled: bool,
    pub seconds: u32,
    store: Option<RecoveryStore>,
    session: Option<Session>,
    /// Seconds since the last copy was written.
    since: f32,
    /// Seconds left before a change's copy is written.
    settle: Option<f32>,
    seen: Seen,
    started: bool,
    /// What an editor that is gone left, while the question is open.
    pub offers: Option<Offers>,
    /// The last write failed (said once, not every time).
    failed: bool,
}

impl Autosave {
    /// Use the recovery folder in `config` and its settings.
    pub fn use_dir(&mut self, config: &Path) {
        let settings = EditorSettings::load(config);
        self.enabled = settings.autosave();
        self.seconds = settings.autosave_seconds();
        if self.store.is_none() {
            self.store = Some(RecoveryStore::in_dir(config));
        }
    }

    /// Use `store` instead (tests tell it which editors still run).
    pub fn use_store(&mut self, store: RecoveryStore) {
        self.store = Some(store);
    }

    /// Take the settings as `s` has them.
    pub fn apply(&mut self, s: &EditorSettings) {
        self.enabled = s.autosave();
        self.seconds = s.autosave_seconds();
    }

    /// Copies held now.
    pub fn copies(&self) -> usize {
        self.session.as_ref().map_or(0, Session::count)
    }

    /// Where this editor's copies are (tests look inside).
    pub fn session_dir(&self) -> Option<PathBuf> {
        self.session.as_ref().map(|s| s.dir().to_path_buf())
    }

    /// The editor quits or the game closes for good: nothing unsaved is
    /// worth keeping, so its copies go.
    pub fn close(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.clear();
        }
    }

    /// The editor goes on but this game's editor is gone (back to the
    /// start screen): copies of work that was dropped without asking
    /// (scripts) stay for the next open, but no longer say "running".
    pub fn release(&mut self) {
        if let Some(s) = self.session.take() {
            s.release();
        }
    }
}

/// A short, path-free account of what is offered, in the question's
/// own words (at most [`MESSAGE_CHARS`] characters).
pub fn offer_text(offers: &Offers, now: u64) -> AlertText {
    let name = |rel: &str| rel.rsplit('/').next().unwrap_or(rel).to_string();
    let files = match offers.items.as_slice() {
        [one] => name(&one.rel),
        [a, b] => format!("{} and {}", name(&a.rel), name(&b.rel)),
        many => format!("{} files", many.len()),
    };
    let when = crate::recent::ago(offers.newest(), now);
    let verb = if offers.items.len() == 1 {
        "was"
    } else {
        "were"
    };
    let mut message = format!("{files} {verb} not saved when the editor stopped ({when}).");
    let changed: Vec<String> = offers
        .items
        .iter()
        .filter(|i| i.changed)
        .map(|i| name(&i.rel))
        .collect();
    if !changed.is_empty() {
        let (list, it) = match changed.as_slice() {
            [one] => (one.clone(), "it"),
            many => (format!("{} files", many.len()), "them"),
        };
        let extra = format!(" {list} changed on disk after that; saving replaces {it}.");
        if message.chars().count() + extra.chars().count() <= MESSAGE_CHARS {
            message.push_str(&extra);
        } else {
            message.push_str(" Some changed on disk after that.");
        }
    }
    let tail = " Restore opens them unsaved.";
    if message.chars().count() + tail.chars().count() <= MESSAGE_CHARS {
        message.push_str(tail);
    }
    AlertText {
        title: "Restore your unsaved work?".into(),
        message,
        danger: Some("Discard".into()),
        primary: "Restore".into(),
    }
}

impl EditorApp {
    /// Keep recovery copies in `config`'s folder (`with_storage` does).
    pub(super) fn autosave_dir(&mut self, config: &Path) {
        self.autosave.use_dir(config);
    }

    /// Keep recovery copies in `store`, which tells which editors still
    /// run (tests play a crash with it).
    pub fn with_recovery(mut self, store: RecoveryStore) -> Self {
        self.autosave.use_store(store);
        self
    }

    /// The game's name as the store knows it.
    pub(super) fn autosave_game(&self) -> Option<(PathBuf, String)> {
        let dir = self.files_root()?;
        let name = match &self.project {
            Some((_, name)) => name.clone(),
            None => dir
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        };
        Some((dir, name))
    }

    /// `path` as the store names it: relative to the game's folder.
    fn autosave_rel(root: &Path, path: &Path) -> String {
        let rel = path
            .strip_prefix(root)
            .map(Path::to_path_buf)
            .unwrap_or_else(|_| path.file_name().map(PathBuf::from).unwrap_or_default());
        rel.to_string_lossy().replace('\\', "/")
    }

    /// Settings changed in Editor Settings.
    pub(super) fn autosave_prefs_changed(&mut self) {
        let s = self.prefs.current.clone();
        self.autosave.apply(&s);
        // Off: the copies are not wanted any more.
        if !self.autosave.enabled {
            self.autosave.close();
        }
    }

    /// The unsaved work, as the frame sees it.
    fn autosave_seen(&self) -> Seen {
        let dirty: Vec<&crate::app::OpenScript> =
            self.scripts.iter().filter(|s| s.is_dirty()).collect();
        Seen {
            revision: self.doc.revision(),
            scene_dirty: self.doc.is_dirty(),
            scripts: dirty.len(),
            script_chars: dirty.iter().map(|s| s.text.len()).sum(),
        }
    }

    /// Every frame: the first looks for what was left behind; the next
    /// ones write a copy when it is time. Costs a few comparisons while
    /// nothing is unsaved.
    pub(super) fn autosave_frame(&mut self, dt: f32, ctx: &mut NodeContext, panels: Panels) {
        if self.autosave.store.is_none() {
            return;
        }
        if !self.autosave.started {
            self.autosave.started = true;
            self.autosave_look_back(ctx.tree(), panels);
        }
        if !self.autosave.enabled {
            return;
        }
        let seen = self.autosave_seen();
        let held = self.autosave.copies() > 0;
        if !seen.scene_dirty && seen.scripts == 0 && !held {
            // Nothing unsaved, nothing kept: idle.
            self.autosave.seen = seen;
            self.autosave.settle = None;
            self.autosave.since = 0.0;
            return;
        }
        if seen != self.autosave.seen {
            self.autosave.seen = seen;
            if self.autosave.settle.is_none() {
                self.autosave.settle = Some(SETTLE);
            }
        }
        self.autosave.since += dt;
        if let Some(left) = self.autosave.settle.as_mut() {
            *left -= dt;
        }
        let settled = self.autosave.settle.is_some_and(|left| left <= 0.0);
        let periodic = self.autosave.since >= self.autosave.seconds.max(1) as f32;
        if settled || periodic {
            self.autosave_write(ctx.tree());
        }
    }

    /// Write the copies that are out of date, and drop the ones whose
    /// work was saved. Never touches the game's files.
    pub fn autosave_write(&mut self, tree: &mut NodeTree) {
        self.autosave.since = 0.0;
        self.autosave.settle = None;
        let Some((root, name)) = self.autosave_game() else {
            return;
        };
        let Some(store) = self.autosave.store.clone() else {
            return;
        };
        // The shown script's typing is read from its field.
        if self.script_view {
            self.store_script_text(tree);
        }
        let session = self
            .autosave
            .session
            .get_or_insert_with(|| store.session(&root, &name));
        let mut keep: Vec<String> = Vec::new();
        let mut failure: Option<std::io::Error> = None;
        if self.doc.is_dirty()
            && let Some(path) = self.doc.path().map(Path::to_path_buf)
        {
            let rel = Self::autosave_rel(&root, &path);
            let version = self.doc.revision();
            if !session.is_current(&rel, version) {
                match self.doc.to_scene() {
                    Ok(scene) => {
                        let mut text = scene.to_ron();
                        if !text.ends_with('\n') {
                            text.push('\n');
                        }
                        let r = session.write(Copy {
                            kind: Kind::Scene,
                            rel: &rel,
                            version,
                            text: &text,
                            real: Some(&path),
                        });
                        failure = failure.or(r.err());
                    }
                    Err(_) => failure = Some(std::io::Error::other("the scene cannot be written")),
                }
            }
            keep.push(rel);
        }
        for s in self.scripts.iter().filter(|s| s.is_dirty()) {
            let version = fingerprint(&s.text);
            if !session.is_current(&s.path, version) {
                let real = root.join(&s.path);
                let r = session.write(Copy {
                    kind: Kind::Script,
                    rel: &s.path,
                    version,
                    text: &s.text,
                    real: Some(&real),
                });
                failure = failure.or(r.err());
            }
            keep.push(s.path.clone());
        }
        let keep_refs: Vec<&str> = keep.iter().map(String::as_str).collect();
        if let Err(e) = session.retain(&keep_refs) {
            failure = failure.or(Some(e));
        }
        if cfg!(not(unix)) {
            session.heartbeat();
        }
        if session.count() == 0 {
            self.autosave.session = None;
        }
        match failure {
            // Said once; the path would not help the user.
            Some(e) if !self.autosave.failed => {
                self.autosave.failed = true;
                self.status = format!("Autosave failed ({})", e.kind());
            }
            Some(_) => {}
            None => self.autosave.failed = false,
        }
    }

    /// The editor's window lost the focus or went out of sight (v0.5
    /// H3, ADR-123): the user may be about to quit it from the Dock or
    /// the task bar, or the system may close it. Unsaved work is copied
    /// now, if its copy is not current, rather than at the next tick.
    pub(super) fn autosave_on_leave(&mut self, tree: &mut NodeTree) {
        if self.autosave.store.is_none() || !self.autosave.enabled {
            return;
        }
        let seen = self.autosave_seen();
        if seen.scene_dirty || seen.scripts > 0 {
            self.autosave_write(tree);
        }
    }

    /// The copies are not wanted: the editor quits, or the game closes
    /// with nothing left to ask. Call before leaving for good.
    pub(super) fn autosave_close(&mut self) {
        self.autosave.close();
    }

    /// Back to the start screen: scripts the editor drops without
    /// asking stay as copies for the next time.
    pub(super) fn autosave_leave(&mut self, tree: &mut NodeTree) {
        if self.autosave.enabled && self.scripts.iter().any(|s| s.is_dirty()) {
            // The scene was answered (saved or dropped on purpose).
            self.autosave_write_with(tree, false);
            self.autosave.release();
        } else {
            self.autosave.close();
        }
    }

    /// [`Self::autosave_write`], leaving the scene out when `scene` is
    /// false.
    fn autosave_write_with(&mut self, tree: &mut NodeTree, scene: bool) {
        if scene {
            self.autosave_write(tree);
            return;
        }
        let Some((root, name)) = self.autosave_game() else {
            return;
        };
        let Some(store) = self.autosave.store.clone() else {
            return;
        };
        // The shown script's typing is read from its field.
        if self.script_view {
            self.store_script_text(tree);
        }
        let session = self
            .autosave
            .session
            .get_or_insert_with(|| store.session(&root, &name));
        let mut keep: Vec<String> = Vec::new();
        for s in self.scripts.iter().filter(|s| s.is_dirty()) {
            let real = root.join(&s.path);
            let _ = session.write(Copy {
                kind: Kind::Script,
                rel: &s.path,
                version: fingerprint(&s.text),
                text: &s.text,
                real: Some(&real),
            });
            keep.push(s.path.clone());
        }
        let keep_refs: Vec<&str> = keep.iter().map(String::as_str).collect();
        let _ = session.retain(&keep_refs);
    }

    // --- What a gone editor left ---------------------------------------

    fn autosave_look_back(&mut self, tree: &mut NodeTree, panels: Panels) {
        let Some(store) = self.autosave.store.clone() else {
            return;
        };
        let Some((root, name)) = self.autosave_game() else {
            return;
        };
        store.prune();
        let offers = store.offers(&root, &name);
        if let Some(first) = offers.skipped.first() {
            self.status = first.clone();
        }
        if offers.is_empty() {
            return;
        }
        let text = offer_text(&offers, crate::recent::now());
        let commands = AlertCommands {
            primary: EditorCommand::RecoverRestore,
            cancel: EditorCommand::RecoverLater,
            danger: Some(EditorCommand::RecoverDiscard),
        };
        if let Some(mut a) = node_mut::<UnsavedAlert>(tree, panels.alert).cloned() {
            a.ask(tree, &text, commands);
            a.alert.set_cancel(tree, "Later");
            if let Some(slot) = node_mut::<UnsavedAlert>(tree, panels.alert) {
                *slot = a;
            }
        }
        self.status = "Unsaved work from before is waiting: restore it?".into();
        self.autosave.offers = Some(offers);
    }

    /// Restore (as unsaved changes), Discard (delete the copies) or
    /// Later (keep them for the next start).
    pub(super) fn recover(&mut self, answer: EditorCommand, ctx: &mut NodeContext) {
        let Some(offers) = self.autosave.offers.take() else {
            return;
        };
        match answer {
            EditorCommand::RecoverLater => {
                self.status = "The recovery copies stay: they are offered next start".into();
            }
            EditorCommand::RecoverDiscard => {
                offers.finish();
                self.status = "Discarded the recovery copies".into();
            }
            _ => self.recover_restore(offers, ctx),
        }
    }

    fn recover_restore(&mut self, offers: Offers, ctx: &mut NodeContext) {
        let Some((root, _)) = self.autosave_game() else {
            return;
        };
        let mut restored = 0usize;
        let mut problems: Vec<String> = Vec::new();
        let mut left: Vec<crate::recovery::OfferItem> = Vec::new();
        let mut scene_done = false;
        for item in &offers.items {
            let name = item.rel.rsplit('/').next().unwrap_or(&item.rel).to_string();
            let text = match offers.read(item) {
                Ok(t) if !t.is_empty() => t,
                _ => {
                    problems.push(format!("{name}: its copy could not be read"));
                    left.push(item.clone());
                    continue;
                }
            };
            match item.kind {
                Kind::Scene if scene_done => {
                    // One scene is open at a time: this copy waits.
                    left.push(item.clone());
                }
                Kind::Scene => {
                    let Some(scene_root) = self.scene_root.clone() else {
                        left.push(item.clone());
                        continue;
                    };
                    let path = root.join(&item.rel);
                    let opened = AssetServer::new(&scene_root)
                        .map_err(|e| crate::EditorError::Io(e.to_string()))
                        .and_then(|assets| {
                            crate::Document::open_recovered(
                                &path,
                                &text,
                                self.doc.shared_classes(),
                                assets,
                            )
                        });
                    match opened {
                        Ok(doc) => {
                            self.install_doc(doc, ctx);
                            scene_done = true;
                            restored += 1;
                        }
                        // Kept: what it needs may be missing only now
                        // (a scene it instances, in the middle of a merge).
                        Err(_) => {
                            problems.push(format!("{name}: its copy did not open, skipped"));
                            left.push(item.clone());
                        }
                    }
                }
                Kind::Script => {
                    let file = root.join(&item.rel);
                    let on_disk = std::fs::read_to_string(&file).unwrap_or_default();
                    let stamp = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
                    match self.scripts.iter_mut().find(|s| s.path == item.rel) {
                        Some(s) => s.text = text,
                        None => self.scripts.push(crate::app::OpenScript {
                            path: item.rel.clone(),
                            text,
                            saved: on_disk,
                            stamp,
                            ..Default::default()
                        }),
                    }
                    self.inspector_stale = true;
                    restored += 1;
                }
            }
        }
        // One of them may be the script in front.
        self.fill_script_box(ctx.tree());
        // The copies that were used are the editor's own work again;
        // the ones left over stay where they are.
        offers.finish_except(&left);
        self.autosave.seen = Seen::default();
        self.autosave.settle = Some(SETTLE);
        let mut status = match restored {
            0 => "Nothing could be restored".to_string(),
            1 => "Restored 1 file as unsaved changes: Save keeps it".to_string(),
            n => format!("Restored {n} files as unsaved changes: Save keeps them"),
        };
        if !left.is_empty() {
            status.push_str(&match left.len() {
                1 => "; 1 copy stays for later".to_string(),
                n => format!("; {n} copies stay for later"),
            });
        }
        if let Some(p) = problems.first() {
            status.push_str(&format!(" ({p})"));
        }
        self.status = status;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::DEFAULT_AUTOSAVE_SECONDS;
    use crate::recovery::OfferItem;

    fn item(rel: &str, changed: bool) -> OfferItem {
        OfferItem {
            kind: Kind::Scene,
            rel: rel.into(),
            file: PathBuf::from("x"),
            session: PathBuf::from("s"),
            saved: 1000,
            changed,
            gone: false,
        }
    }

    fn offers(items: Vec<OfferItem>) -> Offers {
        let mut o = Offers::default();
        o.items = items;
        o
    }

    fn lines(t: &AlertText) -> usize {
        crate::app::dialog::wrap(&t.message, 50).len()
    }

    #[test]
    fn the_question_names_the_files_and_stays_in_three_lines() {
        for items in [
            vec![item("scenes/main.escene", false)],
            vec![item("scenes/main.escene", true), item("player.luau", false)],
            vec![
                item("a/very_long_scene_name_indeed.escene", true),
                item("b.luau", true),
                item("c.luau", true),
            ],
        ] {
            let t = offer_text(&offers(items), 1300);
            assert!(lines(&t) <= 3, "{}: {}", lines(&t), t.message);
            assert!(!t.message.contains('/'), "no path in {}", t.message);
        }
        let t = offer_text(&offers(vec![item("scenes/main.escene", true)]), 1300);
        assert!(t.message.contains("main.escene was not saved"));
        assert!(t.message.contains("changed on disk"));
        assert!(t.message.contains("5 min ago"));
        assert_eq!(t.primary, "Restore");
        assert_eq!(t.danger.as_deref(), Some("Discard"));
    }

    #[test]
    fn the_settings_apply_and_default() {
        let mut a = Autosave::default();
        a.apply(&EditorSettings::default());
        assert!(a.enabled);
        assert_eq!(a.seconds, DEFAULT_AUTOSAVE_SECONDS);
        let mut s = EditorSettings::default();
        s.set_autosave(false);
        s.set_autosave_seconds(1);
        a.apply(&s);
        assert!(!a.enabled);
        assert_eq!(a.seconds, 5, "kept between 5 and 600");
    }
}
