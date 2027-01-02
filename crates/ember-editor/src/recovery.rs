//! Recovery copies (v0.5 D9, ADR-113): the editor's autosave, as files.
//!
//! The editor never writes a game's own files by itself. While work is
//! unsaved it keeps a *copy* of it in the editor's own folder
//! (`<config folder>/recovery`, next to the settings, never in the
//! game's folder), and takes the copy away when the work is saved,
//! dropped on purpose, or the editor quits.
//!
//! ```text
//! recovery/
//!   <project key>/             one folder per game (a hash of its path)
//!     <session>/               one folder per editor that holds copies
//!       lock                   the editor's process id; its time is a heartbeat
//!       manifest.json          what the copies are, and the files' state then
//!       <hash>.copy            a scene (the saved format, RON) or a script
//! ```
//!
//! * A scene's copy is its normal saved text; the store does not know
//!   a second format.
//! * Every write is whole or not at all (a temp file renamed over).
//! * A *session* is one running editor. Its folder is made when it first
//!   has something unsaved, and removed when nothing is unsaved. A
//!   session folder that is still there at the next start was left by a
//!   crash or a forced quit: [`RecoveryStore::offers`] finds it. One
//!   whose editor is still running (two windows) is never offered.
//! * Nothing here touches the game's files, except reading their
//!   change time, to tell the user "this file changed on disk since".

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The manifest's format number.
pub const FORMAT: u32 = 1;

/// Days an unclaimed copy of a game that is gone is kept.
pub const KEEP_DAYS: u64 = 30;

const MANIFEST: &str = "manifest.json";
const LOCK: &str = "lock";
/// A session folder that could not be read is renamed with this ending.
const BAD: &str = ".bad";

/// What a copy holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Scene,
    Script,
}

/// A file's change time and size: enough to see it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub secs: u64,
    pub nanos: u32,
    pub len: u64,
}

impl Stamp {
    /// The stamp of the file at `path`, if it is there.
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let since = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some(Self {
            secs: since.as_secs(),
            nanos: since.subsec_nanos(),
            len: meta.len(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    kind: Kind,
    /// Project-relative, with `/`.
    rel: String,
    /// The copy's file name in the session folder.
    file: String,
    /// The real file's state when its work first became unsaved.
    #[serde(default)]
    disk: Option<Stamp>,
    /// When this copy was written, in seconds since the epoch.
    #[serde(default)]
    saved: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: u32,
    /// The game's folder and name when the copies were made.
    project: String,
    name: String,
    items: Vec<Entry>,
}

/// FNV-1a: a short stable name for a path, not a secret.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A cheap fingerprint of a text, for "did this change since the last
/// copy".
pub fn fingerprint(text: &str) -> u64 {
    fnv(text.as_bytes())
}

/// Write `bytes` to `path`, whole or not at all.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    ember_assets::storage::write_file(path, bytes)
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let text = std::fs::read_to_string(dir.join(MANIFEST)).ok()?;
    let m: Manifest = serde_json::from_str(&text).ok()?;
    (m.format == FORMAT).then_some(m)
}

/// Is the process `pid` running? (`lock` is the lock file, for systems
/// where only its heartbeat can tell.)
pub(crate) fn process_alive(pid: u32, lock: &Path) -> bool {
    #[cfg(unix)]
    {
        let _ = lock;
        if pid == 0 {
            return false;
        }
        // Signal 0 sends nothing; it only asks whether the process is
        // there. "Not allowed" still means it is.
        // SAFETY: `kill` with signal 0 has no effect on the process.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        // The editor touches its lock while it holds copies.
        std::fs::metadata(lock)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < 90)
    }
}

fn read_pid(lock: &Path) -> Option<u32> {
    std::fs::read_to_string(lock).ok()?.trim().parse().ok()
}

fn rel_text(rel: &str) -> String {
    rel.replace('\\', "/")
}

/// The editor's recovery folder.
#[derive(Clone)]
pub struct RecoveryStore {
    root: PathBuf,
    /// Is this editor (by process id and lock file) still running?
    alive: fn(u32, &Path) -> bool,
}

impl RecoveryStore {
    /// The store in `config`'s `recovery` folder (made when first
    /// written).
    pub fn in_dir(config: &Path) -> Self {
        Self {
            root: config.join("recovery"),
            alive: process_alive,
        }
    }

    /// Tell by `alive` whether an editor still runs (tests play a crash
    /// and a second window with it).
    pub fn with_liveness(mut self, alive: fn(u32, &Path) -> bool) -> Self {
        self.alive = alive;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder name of a game: a hash of its path.
    pub fn key(project: &Path) -> String {
        let p = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
        format!("{:016x}", fnv(p.to_string_lossy().as_bytes()))
    }

    /// A new session for the game in `project` named `name`. Nothing is
    /// written until it holds a copy.
    pub fn session(&self, project: &Path, name: &str) -> Session {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!("{}-{:x}", std::process::id(), nanos);
        Session {
            dir: self.root.join(Self::key(project)).join(id),
            project: project.to_path_buf(),
            name: name.to_string(),
            held: Vec::new(),
        }
    }

    /// The session folders under `key`'s folder, not counting the ones
    /// set aside.
    fn sessions_in(&self, key_dir: &Path) -> Vec<PathBuf> {
        let Ok(read) = std::fs::read_dir(key_dir) else {
            return Vec::new();
        };
        let mut dirs: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && !p.to_string_lossy().ends_with(BAD))
            .collect();
        dirs.sort();
        dirs
    }

    fn live(&self, session: &Path) -> bool {
        let lock = session.join(LOCK);
        read_pid(&lock).is_some_and(|pid| (self.alive)(pid, &lock))
    }

    /// The unsaved work left by editors that are gone, for the game in
    /// `project` named `name`: its own folder's sessions, and the ones
    /// of a game of that name whose folder is gone (it was moved).
    /// Editors still running are skipped; a session that cannot be
    /// read is set aside and named in [`Offers::skipped`].
    pub fn offers(&self, project: &Path, name: &str) -> Offers {
        let mut found = Offers::default();
        let own = Self::key(project);
        let mut dirs: Vec<(PathBuf, bool)> = self
            .sessions_in(&self.root.join(&own))
            .into_iter()
            .map(|d| (d, false))
            .collect();
        if let Ok(read) = std::fs::read_dir(&self.root) {
            let mut others: Vec<PathBuf> = read
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != own.as_str()))
                .collect();
            others.sort();
            for key_dir in others {
                for d in self.sessions_in(&key_dir) {
                    dirs.push((d, true));
                }
            }
        }
        for (dir, elsewhere) in dirs {
            if self.live(&dir) {
                continue;
            }
            let Some(m) = read_manifest(&dir) else {
                // Not a manifest we can read: keep it aside, say so.
                let mut bad = dir.as_os_str().to_owned();
                bad.push(BAD);
                let _ = std::fs::rename(&dir, PathBuf::from(bad));
                found
                    .skipped
                    .push("A recovery copy could not be read; it was set aside".into());
                continue;
            };
            if elsewhere {
                let gone = crate::project::project_dir(Path::new(&m.project)).is_none();
                if !gone || m.name != name {
                    continue;
                }
                found.moved = true;
            }
            found.take(&dir, m, project);
        }
        found.finish_sorting();
        found
    }

    /// Remove what is left of games that are gone (or sessions set
    /// aside) after [`KEEP_DAYS`]; the folders left empty go too.
    /// Returns how many sessions went.
    pub fn prune(&self) -> usize {
        let now = crate::recent::now();
        let mut removed = 0;
        let Ok(read) = std::fs::read_dir(&self.root) else {
            return 0;
        };
        for key_dir in read.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            if let Ok(inner) = std::fs::read_dir(&key_dir) {
                for dir in inner.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
                    if self.live(&dir) {
                        continue;
                    }
                    let bad = dir.to_string_lossy().ends_with(BAD);
                    let m = read_manifest(&dir);
                    let orphan = m.as_ref().is_none_or(|m| {
                        crate::project::project_dir(Path::new(&m.project)).is_none()
                    });
                    // The manifest's time (a folder's time is not the copy's age).
                    let age = std::fs::metadata(dir.join(MANIFEST))
                        .or_else(|_| std::fs::metadata(&dir))
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| now.saturating_sub(d.as_secs()));
                    if (bad || orphan) && age > KEEP_DAYS * 86_400 {
                        removed += usize::from(std::fs::remove_dir_all(&dir).is_ok());
                    }
                }
            }
            // `remove_dir` only removes an empty folder.
            let _ = std::fs::remove_dir(&key_dir);
        }
        removed
    }
}

/// One editor's copies of its unsaved work, being written.
pub struct Session {
    dir: PathBuf,
    project: PathBuf,
    name: String,
    held: Vec<Held>,
}

struct Held {
    entry: Entry,
    /// What the editor said the text was when it was written (a
    /// revision, a fingerprint): the same again needs no new write.
    version: u64,
}

/// One unsaved thing, to be copied.
pub struct Copy<'a> {
    pub kind: Kind,
    /// Project-relative.
    pub rel: &'a str,
    /// Changes whenever `text` does.
    pub version: u64,
    pub text: &'a str,
    /// The real file, only to see its change time.
    pub real: Option<&'a Path>,
}

impl Session {
    /// A copy of `rel` with this `version` is already written.
    pub fn is_current(&self, rel: &str, version: u64) -> bool {
        self.held
            .iter()
            .any(|h| h.entry.rel == rel && h.version == version)
    }

    /// How many copies it holds.
    pub fn count(&self) -> usize {
        self.held.len()
    }

    /// The session's folder (a test looks inside).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Write (or replace) the copy of `c.rel`.
    pub fn write(&mut self, c: Copy) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let rel = rel_text(c.rel);
        let file = format!("{:016x}.copy", fnv(rel.as_bytes()));
        put(&self.dir.join(&file), c.text.as_bytes())?;
        let saved = crate::recent::now();
        match self.held.iter_mut().find(|h| h.entry.rel == rel) {
            Some(h) => {
                h.version = c.version;
                h.entry.saved = saved;
            }
            None => self.held.push(Held {
                entry: Entry {
                    kind: c.kind,
                    rel,
                    file,
                    // The file as it was when its work first became
                    // unsaved: "changed on disk since" compares to it.
                    disk: c.real.and_then(Stamp::of),
                    saved,
                },
                version: c.version,
            }),
        }
        self.write_manifest()
    }

    /// Drop every copy whose `rel` is not in `keep` (saved, dropped on
    /// purpose). The session's folder goes when nothing is left.
    /// `true` when something went.
    pub fn retain(&mut self, keep: &[&str]) -> std::io::Result<bool> {
        let before = self.held.len();
        let gone: Vec<String> = self
            .held
            .iter()
            .filter(|h| !keep.contains(&h.entry.rel.as_str()))
            .map(|h| h.entry.file.clone())
            .collect();
        if gone.is_empty() {
            return Ok(false);
        }
        self.held.retain(|h| keep.contains(&h.entry.rel.as_str()));
        if self.held.is_empty() {
            self.clear();
        } else {
            self.write_manifest()?;
            for f in gone {
                let _ = std::fs::remove_file(self.dir.join(f));
            }
        }
        Ok(self.held.len() != before)
    }

    /// Remove the session's folder and everything in it (a clean quit).
    pub fn clear(&mut self) {
        self.held.clear();
        let _ = std::fs::remove_dir_all(&self.dir);
        // The game's folder, when it was the last session in it.
        if let Some(parent) = self.dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }

    /// This editor goes on without this game: the copies stay for the
    /// next open, but no editor owns them any more.
    pub fn release(self) {
        let _ = std::fs::remove_file(self.dir.join(LOCK));
    }

    /// Say "still running" again (systems that tell by the lock's time
    /// only). A no-op without copies.
    pub fn heartbeat(&self) {
        if !self.held.is_empty() {
            let _ = put(
                &self.dir.join(LOCK),
                std::process::id().to_string().as_bytes(),
            );
        }
    }

    fn write_manifest(&self) -> std::io::Result<()> {
        let m = Manifest {
            format: FORMAT,
            project: self.project.to_string_lossy().into_owned(),
            name: self.name.clone(),
            items: self.held.iter().map(|h| h.entry.clone()).collect(),
        };
        let text = serde_json::to_string_pretty(&m).map_err(std::io::Error::other)?;
        // The lock first: a manifest never appears without its owner.
        put(
            &self.dir.join(LOCK),
            std::process::id().to_string().as_bytes(),
        )?;
        put(&self.dir.join(MANIFEST), text.as_bytes())
    }
}

/// One thing a crashed editor left unsaved.
#[derive(Debug, Clone, PartialEq)]
pub struct OfferItem {
    pub kind: Kind,
    /// Project-relative.
    pub rel: String,
    /// The copy's file.
    pub file: PathBuf,
    /// The session folder it is in.
    pub session: PathBuf,
    /// When the copy was written.
    pub saved: u64,
    /// The real file changed after the copy's work began.
    pub changed: bool,
    /// The real file is not there (now, or it was not before).
    pub gone: bool,
}

/// What the start finds left by editors that are gone.
#[derive(Debug, Default)]
pub struct Offers {
    /// The newest copy of each file, newest first.
    pub items: Vec<OfferItem>,
    /// The copies were made under another folder: the game moved.
    pub moved: bool,
    /// Short sentences about what could not be used.
    pub skipped: Vec<String>,
    dirs: Vec<PathBuf>,
}

impl Offers {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// When the newest copy was written.
    pub fn newest(&self) -> u64 {
        self.items.iter().map(|i| i.saved).max().unwrap_or(0)
    }

    fn take(&mut self, dir: &Path, m: Manifest, project: &Path) {
        self.dirs.push(dir.to_path_buf());
        for e in m.items {
            let file = dir.join(&e.file);
            let ok = std::fs::metadata(&file).is_ok_and(|f| f.len() > 0);
            if !ok {
                self.skipped
                    .push(format!("The copy of {} is missing or empty", e.rel));
                continue;
            }
            let now = Stamp::of(&project.join(&e.rel));
            self.items.push(OfferItem {
                kind: e.kind,
                changed: now.is_some() && now != e.disk,
                gone: now.is_none(),
                rel: e.rel,
                file,
                session: dir.to_path_buf(),
                saved: e.saved,
            });
        }
    }

    /// Newest first, one per file.
    fn finish_sorting(&mut self) {
        self.items
            .sort_by(|a, b| (b.saved, &b.session).cmp(&(a.saved, &a.session)));
        let mut seen: Vec<(Kind, String)> = Vec::new();
        self.items.retain(|i| {
            let key = (i.kind, i.rel.clone());
            let new = !seen.contains(&key);
            if new {
                seen.push(key);
            }
            new
        });
    }

    /// The text of `item`'s copy.
    pub fn read(&self, item: &OfferItem) -> std::io::Result<String> {
        std::fs::read_to_string(&item.file)
    }

    /// Remove the copies that were offered: restored (the editor holds
    /// the work now, and keeps its own copy) or discarded.
    pub fn finish(self) {
        for d in &self.dirs {
            let _ = std::fs::remove_dir_all(d);
            if let Some(parent) = d.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }
}

impl Offers {
    /// [`Self::finish`], but the copies in `left` stay (a second scene
    /// that could not be opened too): their sessions keep only them.
    pub fn finish_except(self, left: &[OfferItem]) {
        if left.is_empty() {
            return self.finish();
        }
        for d in &self.dirs {
            let mine: Vec<&OfferItem> = left.iter().filter(|i| &i.session == d).collect();
            if mine.is_empty() {
                let _ = std::fs::remove_dir_all(d);
                if let Some(parent) = d.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
                continue;
            }
            let Some(mut m) = read_manifest(d) else {
                continue;
            };
            let keep = |file: &str| {
                mine.iter()
                    .any(|i| i.file.file_name().is_some_and(|n| n == file))
            };
            for e in m.items.iter().filter(|e| !keep(&e.file)) {
                let _ = std::fs::remove_file(d.join(&e.file));
            }
            m.items.retain(|e| keep(&e.file));
            if let Ok(text) = serde_json::to_string_pretty(&m) {
                let _ = put(&d.join(MANIFEST), text.as_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ember-recovery-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn game(dir: &Path) -> PathBuf {
        let g = dir.join("game");
        std::fs::create_dir_all(g.join("scenes")).unwrap();
        std::fs::write(g.join("game.eproject"), "()").unwrap();
        std::fs::write(g.join("scenes/main.escene"), "on disk").unwrap();
        g
    }

    fn dead(_: u32, _: &Path) -> bool {
        false
    }
    fn running(_: u32, _: &Path) -> bool {
        true
    }

    fn scene<'a>(text: &'a str, version: u64, real: &'a Path) -> Copy<'a> {
        Copy {
            kind: Kind::Scene,
            rel: "scenes/main.escene",
            version,
            text,
            real: Some(real),
        }
    }

    #[test]
    fn a_copy_is_written_read_and_cleared() {
        let dir = temp("round");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        let real = g.join("scenes/main.escene");
        s.write(scene("v1", 1, &real)).unwrap();
        assert!(s.is_current("scenes/main.escene", 1));
        assert!(!s.is_current("scenes/main.escene", 2));
        s.write(scene("v2", 2, &real)).unwrap();
        assert_eq!(s.count(), 1, "the same file keeps one copy");
        // The editor "dies": its session is offered to the next one.
        drop(s);
        let offers = store.offers(&g, "Game");
        assert_eq!(offers.items.len(), 1);
        assert_eq!(offers.read(&offers.items[0]).unwrap(), "v2");
        assert!(!offers.items[0].changed && !offers.items[0].gone);
        offers.finish();
        assert!(store.offers(&g, "Game").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn retain_and_clear_take_copies_away() {
        let dir = temp("retain");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        s.write(scene("a", 1, &g.join("scenes/main.escene")))
            .unwrap();
        s.write(Copy {
            kind: Kind::Script,
            rel: "player.luau",
            version: 1,
            text: "print(1)",
            real: None,
        })
        .unwrap();
        // The scene was saved: only the script stays.
        assert!(s.retain(&["player.luau"]).unwrap());
        assert!(!s.retain(&["player.luau"]).unwrap());
        let offers = store.offers(&g, "Game");
        assert_eq!(offers.items.len(), 1);
        assert_eq!(offers.items[0].rel, "player.luau");
        // Nothing unsaved: the folder is gone, not left empty.
        assert!(s.retain(&[]).unwrap());
        assert!(store.offers(&g, "Game").is_empty());
        assert!(!s.dir().exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_running_editors_copies_are_not_offered() {
        let dir = temp("live");
        let g = game(&dir);
        let cfg = dir.join("cfg");
        let mut s = RecoveryStore::in_dir(&cfg)
            .with_liveness(dead)
            .session(&g, "Game");
        s.write(scene("x", 1, &g.join("scenes/main.escene")))
            .unwrap();
        let second_window = RecoveryStore::in_dir(&cfg).with_liveness(running);
        assert!(second_window.offers(&g, "Game").is_empty());
        let after_crash = RecoveryStore::in_dir(&cfg).with_liveness(dead);
        assert_eq!(after_crash.offers(&g, "Game").items.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_real_file_changing_is_told() {
        let dir = temp("changed");
        let g = game(&dir);
        let real = g.join("scenes/main.escene");
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        s.write(scene("mine", 1, &real)).unwrap();
        drop(s);
        std::fs::write(&real, "somebody else wrote a longer text").unwrap();
        let offers = store.offers(&g, "Game");
        assert!(offers.items[0].changed);
        std::fs::remove_file(&real).unwrap();
        let offers = store.offers(&g, "Game");
        assert!(offers.items[0].gone);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_corrupt_manifest_is_set_aside_not_a_crash() {
        let dir = temp("corrupt");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        s.write(scene("x", 1, &g.join("scenes/main.escene")))
            .unwrap();
        let session = s.dir().to_path_buf();
        drop(s);
        std::fs::write(session.join(MANIFEST), "{ not json").unwrap();
        let offers = store.offers(&g, "Game");
        assert!(offers.is_empty());
        assert_eq!(offers.skipped.len(), 1);
        assert!(!session.exists(), "set aside, not offered again");
        // And a second look finds nothing more to complain about.
        assert!(store.offers(&g, "Game").skipped.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_or_missing_copy_is_skipped_the_rest_is_kept() {
        let dir = temp("empty");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        s.write(scene("x", 1, &g.join("scenes/main.escene")))
            .unwrap();
        s.write(Copy {
            kind: Kind::Script,
            rel: "a.luau",
            version: 1,
            text: "ok",
            real: None,
        })
        .unwrap();
        let session = s.dir().to_path_buf();
        drop(s);
        let file = format!("{:016x}.copy", fnv(b"scenes/main.escene"));
        std::fs::write(session.join(file), "").unwrap();
        let offers = store.offers(&g, "Game");
        assert_eq!(offers.items.len(), 1);
        assert_eq!(offers.items[0].rel, "a.luau");
        assert_eq!(offers.skipped.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_games_keep_their_copies_apart() {
        let dir = temp("two");
        let a = game(&dir);
        let b = dir.join("other");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("game.eproject"), "()").unwrap();
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut sa = store.session(&a, "A");
        sa.write(scene("a", 1, &a.join("scenes/main.escene")))
            .unwrap();
        let mut sb = store.session(&b, "B");
        sb.write(Copy {
            kind: Kind::Script,
            rel: "b.luau",
            version: 1,
            text: "b",
            real: None,
        })
        .unwrap();
        drop((sa, sb));
        let oa = store.offers(&a, "A");
        let ob = store.offers(&b, "B");
        assert_eq!(oa.items.len(), 1);
        assert_eq!(oa.items[0].rel, "scenes/main.escene");
        assert_eq!(ob.items.len(), 1);
        assert_eq!(ob.items[0].rel, "b.luau");
        // Answering for one leaves the other.
        oa.finish();
        assert_eq!(store.offers(&b, "B").items.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_moved_game_finds_its_copies_by_name() {
        let dir = temp("moved");
        let old = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&old, "Game");
        s.write(scene("mine", 1, &old.join("scenes/main.escene")))
            .unwrap();
        drop(s);
        let new = dir.join("moved-here");
        std::fs::rename(&old, &new).unwrap();
        let offers = store.offers(&new, "Game");
        assert!(offers.moved);
        assert_eq!(offers.items.len(), 1);
        // Another game's name does not take them.
        assert!(store.offers(&new, "Other").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_deleted_game_is_pruned_after_the_keeping_time_only() {
        let dir = temp("prune");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg")).with_liveness(dead);
        let mut s = store.session(&g, "Game");
        s.write(scene("mine", 1, &g.join("scenes/main.escene")))
            .unwrap();
        let session = s.dir().to_path_buf();
        drop(s);
        std::fs::remove_dir_all(&g).unwrap();
        assert_eq!(store.prune(), 0, "young copies stay");
        assert!(session.exists());
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
        // A file, not the folder: Windows will not open a folder to write.
        std::fs::File::options()
            .write(true)
            .open(session.join(MANIFEST))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(store.prune(), 1);
        assert!(!session.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The real check: a running process owns its copies, a dead one
    /// does not (a child started and killed here).
    #[cfg(unix)]
    #[test]
    fn the_operating_system_tells_a_crashed_editor_from_a_running_one() {
        let dir = temp("os");
        let g = game(&dir);
        let store = RecoveryStore::in_dir(&dir.join("cfg"));
        let mut s = store.session(&g, "Game");
        s.write(scene("x", 1, &g.join("scenes/main.escene")))
            .unwrap();
        let lock = s.dir().join(LOCK);
        // Its lock names this very process: running.
        assert!(store.offers(&g, "Game").is_empty());
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        std::fs::write(&lock, child.id().to_string()).unwrap();
        assert!(store.offers(&g, "Game").is_empty(), "the child runs");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(store.offers(&g, "Game").items.len(), 1, "the child is gone");
        let _ = std::fs::remove_dir_all(dir);
    }
}
