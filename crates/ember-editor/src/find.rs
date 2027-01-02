//! Find and replace across a game's files (ADR-164): what is found, what
//! a replacement would make of it, and writing it. No window here: the
//! Search window, the MCP tools and `editor.find_in_project` share it.
//!
//! A match lies on one line. Text open in the script view is searched and
//! changed as it is there ([`Open`]), saved or not.

use crate::animations::Args;
use crate::files::{FileKind, skipped_folder};
use ember_core::Variant;
use regex::{Captures, Regex, RegexBuilder};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::ops::ControlFlow;
use std::path::Path;

/// The most matches listed, and replaced at once.
pub const MAX_HITS: usize = 2000;
/// The matches `find_in_project` gives unless asked for more.
const REPORTED: i64 = 200;
/// A longer file is not searched.
pub const MAX_FILE: u64 = 4 * 1024 * 1024;
/// The characters of a line kept on each side of a match.
const AROUND: usize = 160;

/// What to look for, and what to put instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub find: String,
    pub replace: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// A [`Query`] ready to run.
#[derive(Debug, Clone)]
pub struct Pattern {
    regex: Regex,
    replace: String,
    /// `$1` in the replacement is a group.
    groups: bool,
}

impl Pattern {
    /// `Err` says what is wrong with the regular expression.
    pub fn new(query: &Query) -> Result<Self, String> {
        let word = Regex::new(r"\w").expect("a word's sign");
        let word = |c: Option<char>| c.is_some_and(|c| word.is_match(c.encode_utf8(&mut [0; 4])));
        let mut source = if query.regex {
            format!("(?:{})", query.find)
        } else {
            regex::escape(&query.find)
        };
        if query.whole_word {
            // `(` beside a name is at a word's edge already.
            if query.regex || word(query.find.chars().next()) {
                source.insert_str(0, r"\b{start-half}");
            }
            if query.regex || word(query.find.chars().next_back()) {
                source.push_str(r"\b{end-half}");
            }
        }
        // Alone first: the message then shows what was typed.
        if query.regex {
            Regex::new(&query.find).map_err(|e| reason(&e))?;
        }
        let regex = RegexBuilder::new(&source)
            .case_insensitive(!query.match_case)
            .build()
            .map_err(|e| reason(&e))?;
        Ok(Self {
            regex,
            replace: match query.regex {
                true => numbered(&query.replace),
                false => query.replace.clone(),
            },
            groups: query.regex,
        })
    }

    /// The matches on `line`, in order: where, and what each becomes.
    fn on_line(&self, line: &str, mut each: impl FnMut(usize, usize, String) -> ControlFlow<()>) {
        for found in self.regex.captures_iter(line) {
            let whole = found.get_match();
            // `x*` matches nothing, everywhere.
            if whole.is_empty() {
                continue;
            }
            let mut new = String::new();
            if self.groups {
                found.expand(&self.replace, &mut new);
            } else {
                new.push_str(&self.replace);
            }
            if each(whole.start(), whole.end(), new).is_break() {
                return;
            }
        }
    }
}

/// `$1_x` is the first group, then `_x`: as it is, a group named `1_x`,
/// which there is not, would leave nothing of the match.
fn numbered(replace: &str) -> String {
    let group = Regex::new(r"\$(?:\$|(\d+))").expect("a group's number");
    let whole = |found: &Captures| match found.get(1) {
        Some(n) => format!("${{{}}}", n.as_str()),
        None => "$$".into(),
    };
    group.replace_all(replace, whole).into_owned()
}

/// The last line of a regex error says what is wrong.
fn reason(error: &regex::Error) -> String {
    let text = error.to_string();
    let last = text.lines().last().unwrap_or_default();
    last.trim().trim_start_matches("error: ").to_string()
}

/// One match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// From 0.
    pub line: usize,
    /// Where it starts and ends in its line, in bytes.
    pub start: usize,
    pub end: usize,
    /// Where it starts, in characters.
    pub column: usize,
    /// The line's text before it, the match, what it becomes, and the
    /// text after. The ends of a very long line are cut.
    pub before: String,
    pub old: String,
    pub new: String,
    pub after: String,
}

/// A file with matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHits {
    /// From the game folder, with `/`.
    pub path: String,
    /// Replace may change it; a scene or a data file is only listed.
    pub rewritable: bool,
    /// What was searched is not saved yet.
    pub unsaved: bool,
    pub hits: Vec<Hit>,
    /// Of the text searched, whatever its line ends.
    pub(crate) print: u64,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The files Replace may change first, each part sorted by path.
    pub files: Vec<FileHits>,
    pub total: usize,
    /// There are more than [`MAX_HITS`].
    pub more: bool,
    /// Files too long to search.
    pub too_long: Vec<String>,
}

/// A file open in the script view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenText {
    /// Its lines end with `\n`, whatever the file has.
    pub text: String,
    pub unsaved: bool,
}

/// The files open in the script view, by path.
pub type Open = BTreeMap<String, OpenText>;

/// One file's text before and after a replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub before: String,
    pub after: String,
    /// The lines replaced, from 0, and the text each became.
    pub lines: Vec<(usize, String)>,
}

impl Change {
    fn back(&self) -> Self {
        Self {
            path: self.path.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
            lines: Vec::new(),
        }
    }
}

/// The same text with lines ended by `\n`.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Whether Replace changes files like `path`.
pub fn rewritable(path: &str) -> bool {
    matches!(
        FileKind::of_name(name(path)),
        Some(FileKind::Script | FileKind::Shader | FileKind::Note)
    )
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether the file may hold text worth searching, by its name.
fn may_be_text(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let file = parts.pop().unwrap_or_default();
    if parts
        .iter()
        .enumerate()
        .any(|(i, folder)| skipped_folder(folder, i == 0))
    {
        return false;
    }
    // The editor's own lists are not the game's text.
    if file == crate::files::REGISTRY_FILE || file == crate::imports::IMPORT_FILE {
        return false;
    }
    FileKind::of_name(file).is_none_or(FileKind::is_text)
}

/// Whether `path` is `within`, a file or a folder from the game folder.
fn inside(path: &str, within: &str) -> bool {
    let within = within.trim_start_matches("./").trim_end_matches('/');
    within.is_empty()
        || path
            .strip_prefix(within)
            .is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// The file's text; `None` when it is not text.
fn read_text(file: &Path) -> Option<String> {
    let mut file = std::fs::File::open(file).ok()?;
    let mut bytes = vec![0; 1024];
    let n = file.read(&mut bytes).ok()?;
    bytes.truncate(n);
    if bytes.contains(&0) {
        return None;
    }
    file.read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok().filter(|t| !t.contains('\0'))
}

/// Search the game at `root`. `within`: a file or a folder, from the
/// game folder. `stop` is asked before each file.
pub fn find(
    root: &Path,
    open: &Open,
    pattern: &Pattern,
    within: Option<&str>,
    stop: impl Fn() -> bool,
) -> Found {
    let mut files: Vec<(bool, String, u64)> = crate::review::files(root)
        .into_iter()
        .filter(|(path, _)| may_be_text(path) && within.is_none_or(|w| inside(path, w)))
        .map(|(path, (length, _))| (!rewritable(&path), path, length))
        .collect();
    files.sort();
    let mut found = Found::default();
    for (listed_only, path, length) in files {
        if found.more || stop() {
            break;
        }
        let opened = open.get(&path);
        if opened.is_none() && length > MAX_FILE {
            found.too_long.push(path);
            continue;
        }
        let read;
        let text = match opened {
            Some(o) => &o.text,
            None => {
                let Some(text) = read_text(&root.join(&path)) else {
                    continue;
                };
                read = text;
                &read
            }
        };
        let (hits, more) = hits_in(text, pattern, MAX_HITS - found.total);
        found.more = more;
        if hits.is_empty() {
            continue;
        }
        found.total += hits.len();
        found.files.push(FileHits {
            rewritable: !listed_only,
            unsaved: opened.is_some_and(|o| o.unsaved),
            hits,
            print: crate::recovery::fingerprint(&plain(text)),
            path,
        });
    }
    found
}

/// The first `most` matches in `text`, and whether there are more.
fn hits_in(text: &str, pattern: &Pattern, most: usize) -> (Vec<Hit>, bool) {
    let (mut hits, mut more) = (Vec::new(), false);
    for (number, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        pattern.on_line(line, |start, end, new| {
            if hits.len() == most {
                more = true;
                return ControlFlow::Break(());
            }
            let (before, after) = (&line[..start], &line[end..]);
            let from = before.char_indices().rev().take(AROUND).last();
            let to = after.char_indices().nth(AROUND);
            hits.push(Hit {
                line: number,
                start,
                end,
                column: before.chars().count(),
                before: before[from.map_or(start, |(i, _)| i)..].into(),
                old: line[start..end].into(),
                new,
                after: after[..to.map_or(after.len(), |(i, _)| i)].into(),
            });
            ControlFlow::Continue(())
        });
        if more {
            break;
        }
    }
    (hits, more)
}

/// `text` with these matches replaced, the rest as it was; and the lines
/// that changed.
fn replaced<'a>(text: &str, hits: impl Iterator<Item = &'a Hit>) -> (String, Vec<(usize, String)>) {
    let mut hits = hits.peekable();
    let mut out = String::with_capacity(text.len());
    let mut lines = Vec::new();
    for (number, line) in text.split_inclusive('\n').enumerate() {
        // The last line goes by the others.
        let windows = match line.ends_with('\n') {
            true => line.ends_with("\r\n"),
            false => text.contains("\r\n"),
        };
        let (mut at, from) = (0, out.len());
        while let Some(hit) = hits.next_if(|h| h.line == number) {
            out.push_str(&line[at..hit.start]);
            let new = plain(&hit.new);
            if windows {
                out.push_str(&new.replace('\n', "\r\n"));
            } else {
                out.push_str(&new);
            }
            at = hit.end;
        }
        out.push_str(&line[at..]);
        if at > 0 {
            let new = plain(&out[from..]);
            lines.push((number, new.strip_suffix('\n').unwrap_or(&new).into()));
        }
    }
    (out, lines)
}

/// What replacing the matches `wanted` keeps would change. `Err` names a
/// file that is not as it was searched.
pub fn changes(
    root: &Path,
    open: &Open,
    found: &Found,
    wanted: impl Fn(&str, &Hit) -> bool,
) -> Result<Vec<Change>, String> {
    let mut out = Vec::new();
    for file in found.files.iter().filter(|f| f.rewritable) {
        let hits: Vec<&Hit> = (file.hits.iter())
            .filter(|h| wanted(&file.path, h))
            .collect();
        if hits.is_empty() {
            continue;
        }
        let disk = || read_text(&root.join(&file.path));
        let text = match open.get(&file.path) {
            Some(o) if o.unsaved => Some(o.text.clone()),
            // As it is on disk: its lines may not all end the same.
            Some(o) => disk().filter(|t| plain(t) == o.text),
            None => disk(),
        };
        let text = text
            .filter(|t| crate::recovery::fingerprint(&plain(t)) == file.print)
            .ok_or_else(|| format!("{} changed since the search: search again", file.path))?;
        let (after, lines) = replaced(&text, hits.into_iter());
        if after != text {
            out.push(Change {
                path: file.path.clone(),
                before: text,
                after,
                lines,
            });
        }
    }
    Ok(out)
}

/// Write `changes`: all, or none. An open file's text changes in `open`;
/// one with unsaved work is not written, the others are. `Err` names the
/// files that are not as `before` says.
pub fn apply(root: &Path, open: &mut Open, changes: &[Change]) -> Result<(), String> {
    let moved: Vec<&str> = changes
        .iter()
        .filter(|c| {
            let disk = || read_text(&root.join(&c.path)).map(|t| plain(&t));
            let before = plain(&c.before);
            match open.get(&c.path) {
                Some(o) if o.text != before => true,
                Some(o) if o.unsaved => false,
                _ => disk() != Some(before),
            }
        })
        .map(|c| c.path.as_str())
        .collect();
    if !moved.is_empty() {
        return Err(format!(
            "{} changed since: nothing was written",
            moved.join(", ")
        ));
    }
    let mut written: Vec<&Change> = Vec::new();
    for change in changes {
        if open.get(&change.path).is_some_and(|o| o.unsaved) {
            continue;
        }
        if let Err(e) = write(root, &change.path, &change.after) {
            let mut left = Vec::new();
            for done in written {
                if write(root, &done.path, &done.before).is_err() {
                    left.push(done.path.as_str());
                }
            }
            let mut said = format!("cannot write {}: {e}", change.path);
            if !left.is_empty() {
                said += &format!(" (and {} could not be put back)", left.join(", "));
            }
            return Err(said);
        }
        written.push(change);
    }
    for change in changes {
        if let Some(o) = open.get_mut(&change.path) {
            o.text = plain(&change.after);
        }
    }
    Ok(())
}

/// Put back what [`apply`] wrote.
pub fn undo(root: &Path, open: &mut Open, changes: &[Change]) -> Result<Vec<Change>, String> {
    let back: Vec<Change> = changes.iter().map(Change::back).collect();
    apply(root, open, &back)?;
    Ok(back)
}

fn write(root: &Path, path: &str, text: &str) -> std::io::Result<()> {
    let file = root.join(path);
    if text.contains("\r\n") {
        // Its own line ends, mixed or not.
        ember_assets::storage::write_file(&file, text.as_bytes())
    } else {
        crate::app::write_code(&file, text)
    }
}

/// Changes made one after the other, as one for each file.
pub fn joined(changes: &[Change]) -> Vec<Change> {
    let mut first: Vec<Change> = Vec::new();
    for change in changes.iter().cloned() {
        match first.iter_mut().find(|c| c.path == change.path) {
            Some(c) => {
                c.after = change.after;
                c.lines.clear();
            }
            None => first.push(change),
        }
    }
    first
}

// --- For scripts and clients ---

/// What `find_in_project` and `replace_in_project` are asked.
struct Ask {
    query: Query,
    within: Option<String>,
    limit: usize,
    /// Files and folders, or places as `path:line`, left as they are.
    leave_out: Vec<String>,
    apply: bool,
}

impl Ask {
    fn read(args: &Args, replacing: bool) -> Result<Self, String> {
        let mut ask = Self {
            query: Query::default(),
            within: None,
            limit: REPORTED as usize,
            leave_out: Vec::new(),
            apply: false,
        };
        for (key, value) in args {
            let q = &mut ask.query;
            let flag = || match value {
                Variant::Bool(on) => Ok(*on),
                _ => Err(format!("`{key}` is true or false")),
            };
            let text = || match value {
                Variant::String(s) => Ok(s.clone()),
                _ => Err(format!("`{key}` is a text")),
            };
            match key.as_str() {
                _ if *value == Variant::Nil => {}
                "find" => q.find = text()?,
                "match_case" => q.match_case = flag()?,
                "whole_word" => q.whole_word = flag()?,
                "regex" => q.regex = flag()?,
                "path" => ask.within = Some(text()?),
                "limit" if !replacing => match value {
                    Variant::Int(n) => ask.limit = (*n).clamp(1, MAX_HITS as i64) as usize,
                    Variant::Float(n) => ask.limit = n.clamp(1.0, MAX_HITS as f64) as usize,
                    _ => return Err("`limit` is a number".into()),
                },
                "replace" if replacing => q.replace = text()?,
                "apply" if replacing => ask.apply = flag()?,
                "leave_out" if replacing => {
                    let list = match value {
                        Variant::Array(list) => list.as_slice(),
                        // An empty table.
                        Variant::Map(m) if m.is_empty() => &[],
                        one => std::slice::from_ref(one),
                    };
                    for place in list {
                        let Variant::String(place) = place else {
                            return Err("`leave_out` lists texts: `path` or `path:line`".into());
                        };
                        ask.leave_out.push(place.clone());
                    }
                }
                other => return Err(format!("no option `{other}`")),
            }
        }
        if ask.query.find.is_empty() {
            return Err("`find` is empty".into());
        }
        if replacing && matches!(args.get("replace"), None | Some(Variant::Nil)) {
            return Err("`replace` is missing (\"\" removes what is found)".into());
        }
        Ok(ask)
    }

    fn wants(&self, path: &str, hit: &Hit) -> bool {
        let place = format!("{path}:{}", hit.line + 1);
        let kept = |l: &String| inside(path, l) || l.trim_start_matches("./") == place;
        !self.leave_out.iter().any(kept)
    }
}

fn map(entries: Vec<(&str, Variant)>) -> Variant {
    let own = |(k, v): (&str, Variant)| (k.to_string(), v);
    Variant::Map(entries.into_iter().map(own).collect())
}

/// `found` as scripts and clients get it: `limit` matches, those `kept`
/// with the line each would make when `replacing`.
fn report(
    found: &Found,
    limit: usize,
    replacing: bool,
    kept: impl Fn(&str, &Hit) -> bool,
) -> (Variant, bool) {
    let mut left = limit;
    let mut files = Vec::new();
    let mut cut = found.more;
    for file in &found.files {
        let shown = file.hits.len().min(left);
        cut |= shown < file.hits.len();
        if shown == 0 {
            break;
        }
        left -= shown;
        let matches = file.hits[..shown].iter().map(|h| {
            let mut entries = vec![
                ("line", Variant::Int(h.line as i64 + 1)),
                ("column", Variant::Int(h.column as i64 + 1)),
                (
                    "text",
                    Variant::String(format!("{}{}{}", h.before, h.old, h.after)),
                ),
            ];
            if replacing && file.rewritable {
                if kept(&file.path, h) {
                    let new = format!("{}{}{}", h.before, h.new, h.after);
                    entries.push(("new_text", Variant::String(new)));
                } else {
                    entries.push(("left_out", Variant::Bool(true)));
                }
            }
            map(entries)
        });
        let mut entries = vec![
            ("path", Variant::String(file.path.clone())),
            ("unsaved", Variant::Bool(file.unsaved)),
            ("matches", Variant::Array(matches.collect())),
        ];
        if replacing {
            entries.push(("replaceable", Variant::Bool(file.rewritable)));
        }
        files.push(map(entries));
    }
    (Variant::Array(files), cut)
}

fn paths(list: impl Iterator<Item = String>) -> Variant {
    Variant::Array(list.map(Variant::String).collect())
}

/// `find_in_project`: the matches, by file.
pub fn find_report(root: &Path, open: &Open, args: &Args) -> Result<Variant, String> {
    let ask = Ask::read(args, false)?;
    let pattern = Pattern::new(&ask.query)?;
    let found = find(root, open, &pattern, ask.within.as_deref(), || false);
    let (files, more) = report(&found, ask.limit, false, |_, _| true);
    Ok(map(vec![
        ("files", files),
        ("total", Variant::Int(found.total as i64)),
        ("more", Variant::Bool(more)),
        ("too_long", paths(found.too_long.iter().cloned())),
    ]))
}

/// `replace_in_project`: what it would change, and with `apply` what it
/// changed.
pub fn replace_report(
    root: &Path,
    open: &mut Open,
    args: &Args,
) -> Result<(Variant, Vec<Change>), String> {
    let ask = Ask::read(args, true)?;
    let pattern = Pattern::new(&ask.query)?;
    let found = find(root, open, &pattern, ask.within.as_deref(), || false);
    let wanted = |path: &str, hit: &Hit| ask.wants(path, hit);
    let list = changes(root, open, &found, wanted)?;
    if ask.apply {
        apply(root, open, &list)?;
    }
    let (files, more) = report(&found, MAX_HITS, true, wanted);
    let count: usize = (found.files.iter().filter(|f| f.rewritable))
        .map(|f| f.hits.iter().filter(|h| wanted(&f.path, h)).count())
        .sum();
    let unsaved = list
        .iter()
        .filter(|c| open.get(&c.path).is_some_and(|o| o.unsaved))
        .map(|c| c.path.clone());
    let report = map(vec![
        ("applied", Variant::Bool(ask.apply)),
        ("files", files),
        ("replacements", Variant::Int(count as i64)),
        ("more", Variant::Bool(more)),
        ("not_saved", paths(unsaved)),
        ("too_long", paths(found.too_long.iter().cloned())),
    ]);
    Ok((report, if ask.apply { list } else { Vec::new() }))
}

#[derive(Default)]
struct Lent {
    open: Open,
    changed: Vec<Change>,
}

thread_local! {
    /// The open files while a script of the editor's runs in the window.
    static LENT: RefCell<Option<Lent>> = const { RefCell::new(None) };
}

/// Run `work` with `open` as what its editor scripts search and change;
/// then what they changed, in order.
pub fn lending<T>(open: Open, work: impl FnOnce() -> T) -> (T, Vec<Change>) {
    let changed = Vec::new();
    let before = LENT.replace(Some(Lent { open, changed }));
    let done = work();
    let lent = LENT.replace(before);
    (done, lent.map(|l| l.changed).unwrap_or_default())
}

/// `editor.find_in_project`.
pub(crate) fn script_find(root: &Path, args: &Args) -> Result<Variant, String> {
    LENT.with_borrow(|lent| match lent {
        Some(lent) => find_report(root, &lent.open, args),
        None => find_report(root, &Open::new(), args),
    })
}

/// `editor.replace_in_project`.
pub(crate) fn script_replace(root: &Path, args: &Args) -> Result<Variant, String> {
    LENT.with_borrow_mut(|lent| match lent {
        Some(lent) => {
            let (report, changed) = replace_report(root, &mut lent.open, args)?;
            lent.changed.extend(changed);
            Ok(report)
        }
        None => replace_report(root, &mut Open::new(), args).map(|(report, _)| report),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn game(files: &[(&str, &[u8])]) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ember-find-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, bytes) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        dir
    }

    fn query(find: &str, replace: &str) -> Query {
        Query {
            find: find.into(),
            replace: replace.into(),
            ..Query::default()
        }
    }

    /// The text `query` makes of `text`, and how many matches it has.
    fn made(text: &str, query: &Query) -> (String, usize) {
        let (hits, more) = hits_in(text, &Pattern::new(query).unwrap(), 100);
        assert!(!more);
        (replaced(text, hits.iter()).0, hits.len())
    }

    fn all(root: &Path, open: &Open, query: &Query) -> Found {
        find(root, open, &Pattern::new(query).unwrap(), None, || false)
    }

    #[test]
    fn case_and_whole_words_are_asked_for() {
        let text = "speed Speed speedy my_speed";
        let mut q = query("speed", "pace");
        assert_eq!(made(text, &q), ("pace pace pacey my_pace".into(), 4));
        q.match_case = true;
        assert_eq!(made(text, &q), ("pace Speed pacey my_pace".into(), 3));
        q.whole_word = true;
        assert_eq!(made(text, &q), ("pace Speed speedy my_speed".into(), 1));
        // A mark beside a name is no part of a word.
        q.find = "(speed".into();
        assert_eq!(made("go(speed) go(speedy)", &q).1, 1);
        // No regular expression unless asked.
        assert_eq!(made("a.c abc $1", &query("a.c", "$1")).0, "$1 abc $1");
    }

    #[test]
    fn a_regular_expression_puts_its_groups_back() {
        let mut q = query(r"(\w+)\.x, (\w+)\.y", "${2}.y, $1.x");
        q.regex = true;
        assert_eq!(made("at(a.x, b.y)", &q).0, "at(b.y, a.x)");
        q.find = "^x*".into();
        assert_eq!(made("abc\nxx1", &q).1, 1, "an empty match is none");
        q.find = "(a".into();
        let said = Pattern::new(&q).unwrap_err();
        assert!(said.contains("unclosed group"), "{said}");
    }

    #[test]
    fn text_of_any_language_keeps_its_places() {
        let (hits, _) = hits_in(
            "é = \"\u{65e5}\u{672c} speed\"",
            &Pattern::new(&query("SPEED", "\u{901f}")).unwrap(),
            9,
        );
        assert_eq!(
            (hits[0].column, hits[0].before.as_str()),
            (8, "é = \"\u{65e5}\u{672c} ")
        );
        assert_eq!(
            made("\u{65e5}\u{672c} été ÉTÉ", &query("été", "hiver")).0,
            "\u{65e5}\u{672c} hiver hiver"
        );
        // A long line is cut at characters.
        let long = format!("{}speed{}", "é".repeat(500), "\u{65e5}".repeat(500));
        let (hits, _) = hits_in(&long, &Pattern::new(&query("speed", "")).unwrap(), 9);
        assert_eq!(hits[0].before.chars().count(), AROUND);
        assert_eq!(hits[0].after.chars().count(), AROUND);
    }

    #[test]
    fn windows_line_ends_stay() {
        let root = game(&[("a.luau", b"one\r\ntwo one\r\n"), ("b.luau", b"one\r\nx\n")]);
        let mut q = query("one$", "1");
        q.regex = true;
        let mut open = Open::new();
        let text = "one\ntwo one\n".to_string();
        open.insert(
            "a.luau".into(),
            OpenText {
                text,
                unsaved: false,
            },
        );
        let found = all(&root, &open, &q);
        assert_eq!(found.total, 3);
        let list = changes(&root, &open, &found, |_, _| true).unwrap();
        apply(&root, &mut open, &list).unwrap();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read("a.luau"), "1\r\ntwo 1\r\n");
        assert_eq!(read("b.luau"), "1\r\nx\n");
        assert_eq!(list[0].lines, [(0, "1".into()), (1, "two 1".into())]);
        assert_eq!(open["a.luau"].text, "1\ntwo 1\n");
        // Closed since: put back all the same.
        undo(&root, &mut Open::new(), &list).unwrap();
        assert_eq!(read("a.luau"), "one\r\ntwo one\r\n");
        assert_eq!(read("b.luau"), "one\r\nx\n");
    }

    #[test]
    fn only_the_games_text_is_searched() {
        let long = vec![b'a'; MAX_FILE as usize + 1];
        let root = game(&[
            ("scripts/a.luau", b"gold"),
            ("notes/plan.md", b"gold"),
            ("main.escene", b"gold"),
            ("data/prices.json", b"gold"),
            ("art/gold.png", b"gold"),
            ("data/blob.bin", b"gold\0"),
            ("data/latin.txt", b"gold \xe9"),
            ("data/long.txt", &long),
            ("export/web/a.luau", b"gold"),
            ("target/a.luau", b"gold"),
            ("tools/a.luau", b"gold"),
            (".git/a.luau", b"gold"),
            ("libs/node_modules/a.luau", b"gold"),
            ("uid_registry.ron", b"gold"),
        ]);
        let found = all(&root, &Open::new(), &query("gold", ""));
        let listed: Vec<(&str, bool)> = (found.files.iter())
            .map(|f| (f.path.as_str(), f.rewritable))
            .collect();
        assert_eq!(
            listed,
            [
                ("notes/plan.md", true),
                ("scripts/a.luau", true),
                ("data/prices.json", false),
                ("main.escene", false),
            ]
        );
        assert_eq!(found.too_long, ["data/long.txt"]);
        // A scene is never written.
        let list = changes(&root, &Open::new(), &found, |_, _| true).unwrap();
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn too_many_matches_are_cut_and_said() {
        let many = "a\n".repeat(MAX_HITS);
        let root = game(&[("a.luau", many.as_bytes())]);
        assert!(!all(&root, &Open::new(), &query("a", "b")).more);
        std::fs::write(root.join("b.luau"), "a").unwrap();
        let found = all(&root, &Open::new(), &query("a", "b"));
        assert_eq!((found.total, found.more), (MAX_HITS, true));
    }

    #[test]
    fn a_file_changed_since_is_named_and_nothing_is_written() {
        let root = game(&[("a.luau", b"one"), ("b.luau", b"one")]);
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        let mut open = Open::new();
        let found = all(&root, &open, &query("one", "two"));
        let list = changes(&root, &open, &found, |_, _| true).unwrap();
        std::fs::write(root.join("b.luau"), "one more").unwrap();
        let said = changes(&root, &open, &found, |_, _| true).unwrap_err();
        assert!(said.starts_with("b.luau changed"), "{said}");
        assert!(
            apply(&root, &mut open, &list)
                .unwrap_err()
                .starts_with("b.luau ")
        );
        assert_eq!(read("a.luau"), "one");
        std::fs::write(root.join("b.luau"), "one").unwrap();
        apply(&root, &mut open, &list).unwrap();
        std::fs::write(root.join("a.luau"), "mine").unwrap();
        assert!(
            undo(&root, &mut open, &list)
                .unwrap_err()
                .starts_with("a.luau ")
        );
        assert_eq!(
            (read("a.luau"), read("b.luau")),
            ("mine".into(), "two".into())
        );
    }

    #[test]
    fn unsaved_text_is_searched_and_changed_but_not_written() {
        let root = game(&[("a.luau", b"saved")]);
        let mut open = Open::new();
        let text = "one".to_string();
        open.insert(
            "a.luau".into(),
            OpenText {
                text,
                unsaved: true,
            },
        );
        let found = all(&root, &open, &query("one", "two"));
        assert!(found.files[0].unsaved);
        let list = changes(&root, &open, &found, |_, _| true).unwrap();
        apply(&root, &mut open, &list).unwrap();
        assert_eq!(open["a.luau"].text, "two");
        assert_eq!(std::fs::read(root.join("a.luau")).unwrap(), b"saved");
        undo(&root, &mut open, &list).unwrap();
        assert_eq!(open["a.luau"].text, "one");
    }

    #[test]
    fn a_script_asks_with_options_and_hears_of_a_wrong_one() {
        let root = game(&[("a.luau", b"one\none"), ("sub/b.luau", b"one")]);
        let args = |list: &[(&str, Variant)]| -> Args {
            list.iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect()
        };
        let text = |t: &str| Variant::String(t.into());
        let said = |list: &[(&str, Variant)]| {
            replace_report(&root, &mut Open::new(), &args(list)).unwrap_err()
        };
        assert_eq!(
            said(&[("find", text("one"))]).split(' ').next(),
            Some("`replace`")
        );
        assert_eq!(
            said(&[("find", text("")), ("replace", text(""))]),
            "`find` is empty"
        );
        assert_eq!(said(&[("case", text("one"))]), "no option `case`");
        let asked = [
            ("find", text("one")),
            ("replace", text("two")),
            ("leave_out", Variant::Array(vec![text("a.luau:2")])),
            ("apply", Variant::Bool(true)),
        ];
        let (_, list) = replace_report(&root, &mut Open::new(), &args(&asked)).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(std::fs::read(root.join("a.luau")).unwrap(), b"two\none");
        std::fs::write(root.join("sub/b.luau"), "one").unwrap();
        for kept in ["./a.luau", "./a.luau:2", "sub", "sub/"] {
            let asked = [
                ("find", text("one")),
                ("replace", text("two")),
                ("leave_out", text(kept)),
            ];
            let asked = replace_report(&root, &mut Open::new(), &args(&asked));
            let Variant::Map(m) = asked.unwrap().0 else {
                panic!()
            };
            assert_eq!(m["replacements"], Variant::Int(1), "{kept}");
        }
        let inside = [("find", text("o")), ("path", text("sub"))];
        let Variant::Map(m) = find_report(&root, &Open::new(), &args(&inside)).unwrap() else {
            panic!()
        };
        assert_eq!(m["total"], Variant::Int(1));
    }

    /// Replace, then put back, each on the file as it was on disk.
    fn there_and_back(bytes: &[u8], query: &Query, opened: bool) -> (String, String) {
        let root = game(&[("a.luau", bytes)]);
        let read = || String::from_utf8(std::fs::read(root.join("a.luau")).unwrap()).unwrap();
        let mut open = Open::new();
        if opened {
            let text = plain(&read());
            let unsaved = false;
            open.insert("a.luau".into(), OpenText { text, unsaved });
        }
        let found = all(&root, &open, query);
        let list = changes(&root, &open, &found, |_, _| true).unwrap();
        apply(&root, &mut open, &list).unwrap();
        let after = read();
        undo(&root, &mut open, &list).unwrap();
        (after, read())
    }

    #[test]
    fn new_lines_end_as_the_files_do_and_undo_gives_every_byte_back() {
        for (old, find, new, after) in [
            ("one\ntwo\n", "one", "1\r\n1", "1\n1\ntwo\n"),
            ("one\r\ntwo", "two", "2\n2", "one\r\n2\r\n2"),
            ("one\r\ntwo\n", "two", "2", "one\r\n2\n"),
            ("\u{feff}one\r\n", "one", "1", "\u{feff}1\r\n"),
        ] {
            for opened in [false, true] {
                let (then, back) = there_and_back(old.as_bytes(), &query(find, new), opened);
                assert_eq!(then, after, "{old:?}, open: {opened}");
                assert_eq!(back, old, "{old:?}, open: {opened}");
            }
        }
    }

    #[test]
    fn a_group_keeps_its_number_beside_a_letter() {
        let mut q = query(r"(\w+)Speed", "$1_pace");
        q.regex = true;
        assert_eq!(made("maxSpeed", &q).0, "max_pace");
        q.replace = "${1}2 $$1 $1".into();
        assert_eq!(made("maxSpeed", &q).0, "max2 $1 max");
        q.find = r"(?<who>\w+)Speed".into();
        q.replace = "$who!".into();
        assert_eq!(made("maxSpeed", &q).0, "max!");
    }

    #[test]
    fn a_whole_word_may_end_with_a_mark() {
        let mut q = query("cafe\u{301}", "tea");
        q.whole_word = true;
        assert_eq!(made("cafe\u{301} cafe\u{301}s", &q).0, "tea cafe\u{301}s");
    }

    #[cfg(unix)]
    #[test]
    fn a_write_that_fails_half_way_puts_the_others_back() {
        use std::os::unix::fs::PermissionsExt;
        let root = game(&[
            ("a.luau", b"one\r\none\n"),
            ("b.luau", b"one"),
            ("shut/c.luau", b"one"),
        ]);
        let text = "one\none\n".to_string();
        let unsaved = false;
        let mut open = Open::from([("a.luau".into(), OpenText { text, unsaved })]);
        let found = all(&root, &open, &query("one", "two"));
        let list = changes(&root, &open, &found, |_, _| true).unwrap();
        let allow = |path: &str, mode| {
            let to = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(root.join(path), to).unwrap();
        };
        allow("shut/c.luau", 0o444);
        allow("shut", 0o555);
        let said = apply(&root, &mut open, &list);
        allow("shut", 0o755);
        let said = said.unwrap_err();
        assert!(said.starts_with("cannot write shut/c.luau"), "{said}");
        let read = |p: &str| std::fs::read(root.join(p)).unwrap();
        assert_eq!(read("a.luau"), b"one\r\none\n");
        assert_eq!(
            (read("b.luau"), read("shut/c.luau")),
            (b"one".into(), b"one".into())
        );
        assert_eq!(open["a.luau"].text, "one\none\n");
    }
}
