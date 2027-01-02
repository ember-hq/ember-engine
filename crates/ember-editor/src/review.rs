//! A copy of a game folder to compare with and put back from (ADR-160):
//! what an AI's task changed, and undoing it.
//!
//! The copy is made when the task begins, in the editor's config folder.
//! It holds every file but hidden ones and those under `export/`,
//! `dist/`, `target/` and `node_modules/`.

use ember_core::Variant;
use ember_scene::PackedScene;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most a game's files may weigh to be copied.
const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Folders that are made from the game, not part of it.
const LEFT_OUT: [&str; 4] = ["export", "dist", "target", "node_modules"];
/// The most changed lines shown for one file.
const MAX_LINES: usize = 40;
/// The longest file compared line by line.
const MAX_COMPARED: usize = 3000;

/// What happened to a file since the copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Removed => "removed",
        }
    }
}

/// The nodes of a scene that differ, by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeChanges {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

/// One file that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// From the game folder, with `/`.
    pub path: String,
    pub change: Change,
    /// The user saved it during the task too.
    pub you_saved: bool,
    /// Differs in the editor only: nothing on disk changed.
    pub unsaved: bool,
    /// `- old` and `+ new` lines, for a text file.
    pub lines: Vec<String>,
    /// For a scene.
    pub nodes: NodeChanges,
}

/// A game folder as it was. The copy is removed when this is dropped.
#[derive(Debug)]
pub struct Snapshot {
    game: PathBuf,
    copy: PathBuf,
    /// The game's files as listed when copied: only those that moved
    /// since are read again.
    seen: BTreeMap<String, (u64, Option<SystemTime>)>,
}

/// Every file of the game under `root`: its path with `/`, length and
/// time.
pub fn files(root: &Path) -> BTreeMap<String, (u64, Option<SystemTime>)> {
    let mut out = BTreeMap::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(root.join(&folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A link is not followed: its target is not the game's.
            let Ok(meta) = entry.metadata() else { continue };
            if name.starts_with('.') || meta.is_symlink() {
                continue;
            }
            let rel = match folder.as_str() {
                "" => name.clone(),
                folder => format!("{folder}/{name}"),
            };
            if meta.is_dir() {
                if !(folder.is_empty() && LEFT_OUT.contains(&name.as_str())) {
                    folders.push(rel);
                }
            } else if meta.is_file() {
                out.insert(rel, (meta.len(), meta.modified().ok()));
            }
        }
    }
    out
}

/// Put `bytes` at `rel` under `root`, or remove the file for `None`.
pub fn put(root: &Path, rel: &str, bytes: Option<&[u8]>) -> Result<(), String> {
    let path = root.join(rel);
    let fail = |e: std::io::Error| format!("{rel}: {e}");
    match bytes {
        Some(bytes) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(fail)?;
            }
            std::fs::write(&path, bytes).map_err(fail)
        }
        None => match std::fs::remove_file(&path) {
            Ok(()) => {
                // Folders the file leaves empty were made for it.
                let mut dir = path.parent();
                while let Some(d) = dir.filter(|d| *d != root) {
                    if std::fs::remove_dir(d).is_err() {
                        break;
                    }
                    dir = d.parent();
                }
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(fail(e)),
        },
    }
}

impl Snapshot {
    /// Copy the game folder `game` into the new folder `copy`.
    pub fn take(game: &Path, copy: &Path) -> Result<Self, String> {
        let list = files(game);
        let bytes: u64 = list.values().map(|(len, _)| len).sum();
        if bytes > MAX_BYTES {
            return Err(format!(
                "the game's files weigh {} MB: too much to copy for a review",
                bytes / (1024 * 1024)
            ));
        }
        let _ = std::fs::remove_dir_all(copy);
        std::fs::create_dir_all(copy).map_err(|e| format!("{}: {e}", copy.display()))?;
        let snapshot = Self {
            game: game.to_path_buf(),
            copy: copy.to_path_buf(),
            seen: list.clone(),
        };
        for rel in list.keys() {
            let bytes = std::fs::read(game.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
            put(copy, rel, Some(&bytes))?;
        }
        Ok(snapshot)
    }

    pub fn game(&self) -> &Path {
        &self.game
    }

    /// A file as it was.
    pub fn old(&self, rel: &str) -> Option<Vec<u8>> {
        std::fs::read(self.copy.join(rel)).ok()
    }

    /// A file as it is.
    pub fn now(&self, rel: &str) -> Option<Vec<u8>> {
        std::fs::read(self.game.join(rel)).ok()
    }

    /// The files that differ on disk, by path.
    pub fn changes(&self) -> Vec<FileChange> {
        let now = files(&self.game);
        let paths: BTreeSet<&String> = now
            .keys()
            .chain(self.seen.keys())
            .filter(|p| now.get(*p) != self.seen.get(*p))
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let (old, now) = (self.old(path), self.now(path));
                describe(path.clone(), old.as_deref(), now.as_deref())
            })
            .collect()
    }

    /// Put `rel` back as it was. What it held, to be restored.
    pub fn reject(&self, rel: &str) -> Result<Option<Vec<u8>>, String> {
        let now = self.now(rel);
        put(&self.game, rel, self.old(rel).as_deref())?;
        Ok(now)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.copy);
    }
}

/// A file's text; `None` for one that is not text.
fn text(bytes: Option<&[u8]>) -> Option<&str> {
    match bytes {
        Some(b) => std::str::from_utf8(b).ok().filter(|t| !t.contains('\0')),
        None => Some(""),
    }
}

/// How `path` differs between `old` and `now`; `None` when it does not.
pub fn describe(path: String, old: Option<&[u8]>, now: Option<&[u8]>) -> Option<FileChange> {
    let change = match (old, now) {
        (None, Some(_)) => Change::Added,
        (Some(_), None) => Change::Removed,
        (Some(a), Some(b)) if a != b => Change::Changed,
        _ => return None,
    };
    let (mut lines, mut nodes) = (Vec::new(), NodeChanges::default());
    if let (Some(old), Some(now)) = (text(old), text(now)) {
        lines = changed_lines(old, now);
        if path.ends_with(".escene") && change == Change::Changed {
            nodes = node_changes(old, now);
        }
    }
    Some(FileChange {
        path,
        change,
        you_saved: false,
        unsaved: false,
        lines,
        nodes,
    })
}

/// A line of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// In both texts.
    Same,
    Old,
    New,
}

/// Every line of both texts in order: which it is in, its number there
/// (the new one for a line in both) and its words. `None` when too much
/// differs to compare.
pub(crate) fn compared<'a>(old: &'a str, now: &'a str) -> Option<Vec<(Side, usize, &'a str)>> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = now.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a_end, b_end) = (a.len() - tail, b.len() - tail);
    if a_end - head > MAX_COMPARED || b_end - head > MAX_COMPARED {
        return None;
    }
    // The longest run of lines the two share, back to front.
    let width = b_end - head + 1;
    let at = |i: usize, j: usize| (i - head) * width + j - head;
    let mut common = vec![0u32; (a_end - head + 1) * width];
    for i in (head..a_end).rev() {
        for j in (head..b_end).rev() {
            common[at(i, j)] = if a[i] == b[j] {
                common[at(i + 1, j + 1)] + 1
            } else {
                common[at(i + 1, j)].max(common[at(i, j + 1)])
            };
        }
    }
    let same = |j: usize| (Side::Same, j + 1, b[j]);
    let mut out: Vec<(Side, usize, &str)> = (0..head).map(same).collect();
    let (mut i, mut j) = (head, head);
    while i < a_end || j < b_end {
        if i < a_end && j < b_end && a[i] == b[j] {
            out.push(same(j));
            (i, j) = (i + 1, j + 1);
        } else if i < a_end && (j == b_end || common[at(i + 1, j)] >= common[at(i, j + 1)]) {
            out.push((Side::Old, i + 1, a[i]));
            i += 1;
        } else {
            out.push((Side::New, j + 1, b[j]));
            j += 1;
        }
    }
    out.extend((b_end..b.len()).map(same));
    Some(out)
}

/// The lines `now` drops (`- `) and gains (`+ `), in order.
pub fn changed_lines(old: &str, now: &str) -> Vec<String> {
    let Some(lines) = compared(old, now) else {
        let n = |t: &str| t.lines().count();
        return vec![format!("{} lines became {}", n(old), n(now))];
    };
    let mut out: Vec<String> = lines
        .into_iter()
        .filter_map(|(side, _, line)| match side {
            Side::Same => None,
            Side::Old => Some(format!("- {line}")),
            Side::New => Some(format!("+ {line}")),
        })
        .collect();
    if out.len() > MAX_LINES {
        let more = out.len() - MAX_LINES;
        out.truncate(MAX_LINES);
        out.push(format!("… {more} more lines"));
    }
    out
}

/// The nodes two scene texts differ by; nothing when either cannot be
/// read.
pub fn node_changes(old: &str, now: &str) -> NodeChanges {
    let read = |text: &str| -> Option<BTreeMap<String, String>> {
        Some(
            PackedScene::from_ron(text)
                .ok()?
                .node_texts()
                .into_iter()
                .collect(),
        )
    };
    let (Some(old), Some(now)) = (read(old), read(now)) else {
        return NodeChanges::default();
    };
    NodeChanges {
        added: now
            .keys()
            .filter(|k| !old.contains_key(*k))
            .cloned()
            .collect(),
        removed: old
            .keys()
            .filter(|k| !now.contains_key(*k))
            .cloned()
            .collect(),
        changed: now
            .iter()
            .filter(|(k, v)| old.get(*k).is_some_and(|o| o != *v))
            .map(|(k, _)| k.clone())
            .collect(),
    }
}

fn strings(list: &[String]) -> Variant {
    Variant::Array(list.iter().cloned().map(Variant::String).collect())
}

/// What `review_changes` and `editor.changes()` give.
pub fn report(by: &str, reason: &str, changes: &[FileChange]) -> Variant {
    let map = |entries: Vec<(&str, Variant)>| {
        Variant::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    };
    let files = changes
        .iter()
        .map(|c| {
            map(vec![
                ("path", Variant::String(c.path.clone())),
                ("change", Variant::String(c.change.word().into())),
                ("you_saved", Variant::Bool(c.you_saved)),
                ("unsaved", Variant::Bool(c.unsaved)),
                ("lines", strings(&c.lines)),
                (
                    "nodes",
                    map(vec![
                        ("added", strings(&c.nodes.added)),
                        ("removed", strings(&c.nodes.removed)),
                        ("changed", strings(&c.nodes.changed)),
                    ]),
                ),
            ])
        })
        .collect();
    map(vec![
        ("by", Variant::String(by.into())),
        ("reason", Variant::String(reason.into())),
        ("files", Variant::Array(files)),
    ])
}

thread_local! {
    /// The report of the task under way, while a script of the editor's
    /// runs.
    static CURRENT: std::cell::RefCell<Option<Variant>> = const { std::cell::RefCell::new(None) };
}

/// Run `run` with `report` as what `editor.changes()` gives.
pub fn with_report<T>(report: Option<Variant>, run: impl FnOnce() -> T) -> T {
    let before = CURRENT.replace(report);
    let out = run();
    CURRENT.set(before);
    out
}

/// The report [`with_report`] set.
pub fn current_report() -> Option<Variant> {
    CURRENT.with_borrow(Clone::clone)
}
