//! A game's notes (v0.5, ADR-130): where a note's links and pictures
//! lead in the game's folder.
//!
//! Notes are Markdown files, often an Obsidian vault in the game's
//! folder. A link is a path relative to the note (`../GDD.md#loop`) or
//! a wikilink by name (`[[GDD#Loop]]`), which Obsidian finds anywhere
//! in the vault: the file of that name nearest the note wins, then the
//! one with the shortest path. Pictures (`![[map.png]]`) are found the
//! same way.

use crate::help::markdown::{Block, slug, wiki_target};
use std::path::Path;

/// Every note and picture under `root`, as `/`-separated paths
/// relative to it (the folders the Project tab hides are skipped).
pub fn index(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk(root, "", &mut out, 0);
    out.sort();
    out
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 12 {
        return;
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | "export" | "node_modules") {
                walk(&path, &rel, out, depth + 1);
            }
        } else {
            out.push(rel);
        }
    }
}

/// The folder of `rel` (`""` at the root).
fn folder_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `path` with `.` and `..` taken out; `None` when it climbs above.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// `%20` and the other escapes of a Markdown link's path, read.
fn unescape(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_string())
}

/// Where a link leads: a file of the game, and a heading's anchor in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A file (`rel`), scrolled to `anchor` when it is a note.
    File { rel: String, anchor: Option<String> },
    /// A heading of the note itself.
    Here(String),
    /// A web address (or `mailto:`), for the browser.
    Web(String),
}

/// The file named `name` (a wikilink's, with or without `.md`, maybe
/// with folders) nearest `from`: in its folder, then any, shortest
/// path first. Names compare without case.
pub fn find_by_name(files: &[String], from: &str, name: &str) -> Option<String> {
    let name = name.trim().trim_start_matches('/');
    if name.is_empty() {
        return None;
    }
    let lower = name.to_lowercase();
    let with_md = if lower.contains('.') && !lower.ends_with('.') {
        // `Art Gate 1.5` has a dot but is a note: try both.
        vec![lower.clone(), format!("{lower}.md")]
    } else {
        vec![format!("{lower}.md")]
    };
    let here = folder_of(from).to_lowercase();
    let mut best: Option<(u8, usize, &String)> = None;
    for f in files {
        let fl = f.to_lowercase();
        let hit = with_md
            .iter()
            .any(|w| fl == *w || fl.ends_with(&format!("/{w}")));
        if !hit {
            continue;
        }
        let near = u8::from(folder_of(&fl) != here);
        let key = (near, f.len(), f);
        if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) {
            best = Some(key);
        }
    }
    best.map(|(_, _, f)| f.clone())
}

/// Where the link `target` of the note `from` leads, among `files`.
pub fn resolve(files: &[String], from: &str, target: &str) -> Option<Target> {
    let target = target.trim();
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
    {
        return Some(Target::Web(target.to_string()));
    }
    if let Some(wiki) = wiki_target(target) {
        let (name, heading) = match wiki.split_once('#') {
            Some((n, h)) => (n, Some(h.trim_start_matches('^'))),
            None => (wiki, None),
        };
        let anchor = heading.map(slug).filter(|a| !a.is_empty());
        if name.trim().is_empty() {
            return anchor.map(Target::Here);
        }
        let rel = find_by_name(files, from, name)?;
        return Some(Target::File { rel, anchor });
    }
    if let Some(anchor) = target.strip_prefix('#') {
        return Some(Target::Here(anchor.to_string()));
    }
    let (path, anchor) = match target.split_once('#') {
        Some((p, a)) => (p, Some(a.to_string())),
        None => (target, None),
    };
    let path = unescape(path);
    let base = folder_of(from);
    let joined = if path.starts_with('/') || base.is_empty() {
        path.trim_start_matches('/').to_string()
    } else {
        format!("{base}/{path}")
    };
    let lower = |s: &str| s.to_lowercase();
    if let Some(n) = normalize(&joined)
        && let Some(f) = files.iter().find(|f| lower(f) == lower(&n))
    {
        return Some(Target::File {
            rel: f.clone(),
            anchor,
        });
    }
    // Obsidian writes paths from the vault's root too: by name then.
    let rel = find_by_name(files, from, &path)?;
    Some(Target::File { rel, anchor })
}

/// Every picture `blocks` show (callouts' too), as written.
pub fn pictures(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Image { target, .. } if !out.contains(target) => out.push(target.clone()),
            Block::Callout { body, .. } => {
                for t in pictures(body) {
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The file a picture `target` of the note `from` is: a path from the
/// note, else (Obsidian's shortest links) by its name anywhere.
pub fn picture_file(files: &[String], from: &str, target: &str) -> Option<String> {
    match resolve(files, from, target)? {
        Target::File { rel, .. } => Some(rel),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<String> {
        [
            "vault/Home.md",
            "vault/Common/GDD.md",
            "vault/Common/Decisions.md",
            "vault/Common/Level Sheets/home_1.png",
            "vault/Logs/2026-12-21.md",
            "vault/Research/Research.md",
            "docs/GDD.md",
            "scripts/main.luau",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn file(rel: &str, anchor: Option<&str>) -> Option<Target> {
        Some(Target::File {
            rel: rel.into(),
            anchor: anchor.map(String::from),
        })
    }

    #[test]
    fn a_wikilink_finds_the_note_nearest_by_name() {
        let f = files();
        assert_eq!(
            resolve(&f, "vault/Home.md", "[[Decisions]]"),
            file("vault/Common/Decisions.md", None)
        );
        // Two notes named GDD: the one in the note's folder wins…
        assert_eq!(
            resolve(&f, "vault/Common/Decisions.md", "[[GDD]]"),
            file("vault/Common/GDD.md", None)
        );
        // …else the shortest path.
        assert_eq!(
            resolve(&f, "vault/Home.md", "[[gdd#The Core Loop]]"),
            file("docs/GDD.md", Some("the-core-loop"))
        );
        assert_eq!(
            resolve(&f, "vault/Home.md", "[[#Logs]]"),
            Some(Target::Here("logs".into()))
        );
        assert_eq!(resolve(&f, "vault/Home.md", "[[Nowhere]]"), None);
        assert_eq!(
            resolve(&f, "vault/Home.md", "[[2026-12-21]]"),
            file("vault/Logs/2026-12-21.md", None)
        );
    }

    #[test]
    fn a_path_is_from_the_note_and_read_unescaped() {
        let f = files();
        assert_eq!(
            resolve(&f, "vault/Common/GDD.md", "../Home.md#logs"),
            file("vault/Home.md", Some("logs"))
        );
        assert_eq!(
            resolve(&f, "vault/Common/GDD.md", "Level%20Sheets/home_1.png"),
            file("vault/Common/Level Sheets/home_1.png", None)
        );
        assert_eq!(
            resolve(&f, "vault/Home.md", "https://example.org"),
            Some(Target::Web("https://example.org".into()))
        );
        // Obsidian's shortest form: the name alone.
        assert_eq!(
            picture_file(&f, "vault/Home.md", "home_1.png"),
            Some("vault/Common/Level Sheets/home_1.png".into())
        );
        assert_eq!(
            picture_file(&f, "vault/Home.md", "[[home_1.png]]"),
            Some("vault/Common/Level Sheets/home_1.png".into())
        );
    }
}
