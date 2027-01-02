//! Help while writing a script (ADR-162): what the checker finds,
//! underlined; the names that fit at the caret; the signature of the
//! call being typed and the type under the pointer.

use super::add;
use super::script_view::{ProblemRow, count_problems, set_problem};
use super::style::Tone;
use crate::typecheck::Types;
use ember_core::ClassDB;
use ember_scene::{NodeId, NodeTree};
use ember_script::reference::{ENTRIES, Entry, Scope};
use ember_ui::prelude::*;
use ember_ui::widgets::{CompletionItem, TextMark, Token, tokens};
use glam::Vec2;
use std::path::{Path, PathBuf};

/// Still typing: what is under the caret is not underlined yet.
const SETTLE: f32 = 0.6;
/// How long the pointer rests before a name's type shows.
const HOVER: f32 = 0.5;
/// The most names a list offers.
const OFFERED: usize = 100;
/// The problems listed under the code.
const LISTED: usize = 3;

#[derive(Default)]
pub(super) struct Assist {
    /// The game's scripts in a checker, and its folder.
    types: Option<(PathBuf, Types)>,
    /// A folder the checker could not be made for: not tried again until
    /// something is saved.
    failed: Option<PathBuf>,
    /// The file, text and caret last looked at.
    file: String,
    text: String,
    caret: (usize, usize),
    /// Since the text changed, and since the pointer moved.
    since_edit: f32,
    still: f32,
    pointer: Vec2,
    hovered: bool,
    found: Vec<TextMark>,
    /// The problems, as the panel lists them under the code: the first
    /// in its error line, the rest in `rows`.
    pub listed: Vec<(String, Tone)>,
    rows: Vec<NodeId>,
}

impl Assist {
    /// The problems after the first, under the error line `first`, while
    /// `shown`.
    pub fn list_rest(&mut self, tree: &mut NodeTree, first: NodeId, shown: bool) {
        let Some(column) = tree.parent(first) else {
            return;
        };
        // What does not compile is one problem.
        let n = if shown { self.found.len() } else { 1 };
        count_problems(tree, first, n);
        let rest = if shown {
            self.listed.get(1..).unwrap_or_default()
        } else {
            &[]
        };
        // A tree built anew has none of the old rows.
        self.rows.retain(|&row| tree.parent(row) == Some(column));
        while self.rows.len() < rest.len() {
            self.rows.push(add(tree, column, ProblemRow::new()));
        }
        for (i, &row) in self.rows.iter().enumerate() {
            let (said, tone) = rest
                .get(i)
                .map_or(("", Tone::Error), |(s, t)| (s.as_str(), *t));
            set_problem(tree, row, said, tone, i < rest.len());
        }
    }

    /// A file was saved or changed outside: read the game again.
    pub fn forget(&mut self) {
        self.types = None;
        self.failed = None;
        self.file.clear();
        self.listed.clear();
    }

    /// One frame with the script `file` shown in `edit`.
    pub fn frame(
        &mut self,
        edit: &mut TextEdit,
        root: &Path,
        classes: &ClassDB,
        file: &str,
        pointer: Vec2,
        dt: f32,
    ) {
        if self.types.as_ref().is_some_and(|(at, _)| at != root) {
            self.forget();
        }
        if self.types.is_none() {
            if self.failed.as_deref() == Some(root) {
                return;
            }
            match Types::new(root, classes) {
                Ok(types) => self.types = Some((root.to_path_buf(), types)),
                Err(e) => {
                    eprintln!("ember-editor: type checking is off: {e}");
                    self.failed = Some(root.to_path_buf());
                    return;
                }
            }
        }
        let text = edit.text();
        let caret = edit.caret();
        let opened = self.file != file;
        let edited = !opened && self.text != text;
        let moved = self.caret != caret;
        // A character typed or taken back on the caret's line.
        let typed = edited && caret.0 == self.caret.0 && caret.1 == self.caret.1 + 1;
        let erased = edited && caret.0 == self.caret.0 && caret.1 + 1 == self.caret.1;
        let listing = !edit.completions().is_empty();

        self.since_edit += dt;
        if opened || edited {
            self.since_edit = 0.0;
            if let Some((_, types)) = &mut self.types {
                types.set(file, &text);
                let found = types.check(file);
                self.listed = listed(&found);
                self.found = found
                    .iter()
                    .map(|p| {
                        let line = p.line as usize;
                        let source = edit.lines().get(line).map_or("", String::as_str);
                        let start = column(source, p.column);
                        let end = if p.end_line == p.line {
                            column(source, p.end_column)
                        } else {
                            source.chars().count()
                        };
                        TextMark {
                            line,
                            start,
                            end: end.max(start + 1),
                            error: p.error,
                        }
                    })
                    .collect();
            }
        }
        if opened || edited || moved || self.since_edit >= SETTLE {
            let settled = self.since_edit >= SETTLE || opened;
            let marks: Vec<TextMark> = self
                .found
                .iter()
                .filter(|m| settled || m.line != caret.0 || caret.1 < m.start || caret.1 > m.end)
                .cloned()
                .collect();
            if edit.marks() != marks {
                edit.set_marks(marks);
            }
        }

        if opened || moved || edited {
            let line = edit.lines()[caret.0].clone();
            if typed || (erased && listing) {
                self.offer(edit, file, &line, caret);
            } else if edited || (moved && !listing) {
                edit.set_completions(Vec::new(), 0);
            }
            let call = (typed || erased).then(|| signature(&line, caret.1));
            edit.set_tip(call.flatten().map(|tip| (None, tip)));
            self.hovered = false;
        }

        if (pointer - self.pointer).length_squared() > 1.0 {
            self.pointer = pointer;
            self.still = 0.0;
            if self.hovered {
                edit.set_tip(None);
                self.hovered = false;
            }
        } else {
            self.still += dt;
        }
        if !self.hovered && self.still >= HOVER && edit.tip().is_none() && !listing {
            // Once per rest.
            self.still = f32::MIN;
            if let Some(at) = edit.position_at(pointer)
                && let Some(tip) = self.about(edit, file, at)
            {
                edit.set_tip(Some((Some(at), tip)));
                self.hovered = true;
            }
        }

        self.file = file.to_string();
        self.text = text;
        self.caret = caret;
    }

    /// The list for what is being typed before the caret.
    fn offer(&mut self, edit: &mut TextEdit, file: &str, line: &str, caret: (usize, usize)) {
        let before: String = line.chars().take(caret.1).collect();
        let prefix: String = {
            let tail: Vec<char> = before.chars().rev().take_while(|&c| is_name(c)).collect();
            tail.into_iter().rev().collect()
        };
        let head = &before[..before.len() - prefix.len()];
        let after = head.chars().next_back();
        let member = matches!(after, Some('.' | ':')) && !head.ends_with("..");
        let quiet = in_words(line, before.len())
            || prefix.starts_with(|c: char| c.is_ascii_digit())
            || (prefix.is_empty() && !member);
        let Some((_, types)) = &mut self.types else {
            return;
        };
        if quiet {
            return edit.set_completions(Vec::new(), 0);
        }
        let table = member
            .then(|| name_before(&head[..head.len() - 1]))
            .flatten();
        let method = after == Some(':');
        let mut items: Vec<CompletionItem> = types
            .complete(file, caret.0 as u32, before.len() as u32)
            .into_iter()
            .map(|c| {
                let entry = entry(table.as_deref(), &c.name, method);
                CompletionItem {
                    detail: entry.map_or(c.kind, |e| e.signature.to_string()),
                    doc: entry.map(|e| e.doc.to_string()).unwrap_or_default(),
                    label: c.name,
                }
            })
            .collect();
        // A node a script holds is anything to the checker.
        if items.is_empty() && method {
            items = ENTRIES
                .iter()
                .filter(|e| e.scope == Scope::Node)
                .map(|e| CompletionItem {
                    label: e.name.into(),
                    detail: e.signature.into(),
                    doc: e.doc.into(),
                })
                .collect();
            items.sort_by(|a, b| a.label.cmp(&b.label));
        }
        let lower = prefix.to_lowercase();
        items.retain(|i| i.label.to_lowercase().starts_with(&lower));
        // Typed in full: Enter is a new line again.
        if items.iter().any(|i| i.label == prefix) {
            items.clear();
        }
        items.truncate(OFFERED);
        edit.set_completions(items, prefix.chars().count());
    }

    /// What is at a place: the engine's word on it, else its type.
    fn about(
        &mut self,
        edit: &TextEdit,
        file: &str,
        (line, col): (usize, usize),
    ) -> Option<String> {
        let source = edit.lines().get(line)?;
        let chars: Vec<char> = source.chars().collect();
        if !chars.get(col).copied().is_some_and(is_name) {
            return None;
        }
        let problem = self
            .found
            .iter()
            .any(|m| m.line == line && (m.start..m.end).contains(&col));
        if problem {
            // The list under the code says what.
            return None;
        }
        let mut start = col;
        while start > 0 && is_name(chars[start - 1]) {
            start -= 1;
        }
        let name: String = chars[start..].iter().take_while(|&&c| is_name(c)).collect();
        let head: String = chars[..start].iter().collect();
        let method = head.ends_with(':');
        let table = (head.ends_with('.') || method)
            .then(|| name_before(&head[..head.len() - 1]))
            .flatten();
        if let Some(e) = entry(table.as_deref(), &name, method) {
            return Some(format!("{}\n{}", e.signature, e.doc));
        }
        let (_, types) = self.types.as_mut()?;
        let byte = source
            .char_indices()
            .nth(col)
            .map_or(source.len(), |(b, _)| b);
        let kind = types.hover(file, line as u32, byte as u32)?;
        Some(format!("{name}: {kind}"))
    }
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The name that ends `head`.
fn name_before(head: &str) -> Option<String> {
    let tail: Vec<char> = head.chars().rev().take_while(|&c| is_name(c)).collect();
    (!tail.is_empty()).then(|| tail.into_iter().rev().collect())
}

/// The engine's function called `name` on `table` (`input`), or as a
/// method.
fn entry(table: Option<&str>, name: &str, method: bool) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| {
        e.name == name
            && match e.scope {
                Scope::Global => table.is_none(),
                Scope::Table(t) => !method && table == Some(t),
                Scope::Node | Scope::Class(_) => method,
            }
    })
}

/// The signature and words of the engine's call the caret is inside.
fn signature(line: &str, col: usize) -> Option<String> {
    let before: String = line.chars().take(col).collect();
    let mut depth = 0;
    let open = before.char_indices().rev().find_map(|(i, c)| {
        match c {
            ')' => depth += 1,
            '(' if depth == 0 => return Some(i),
            '(' => depth -= 1,
            _ => {}
        }
        None
    })?;
    let head = &before[..open];
    let name = name_before(head)?;
    let head = &head[..head.len() - name.len()];
    let method = head.ends_with(':');
    let table = (head.ends_with('.') || method)
        .then(|| name_before(&head[..head.len() - 1]))
        .flatten();
    let e = entry(table.as_deref(), &name, method)?;
    Some(format!("{}\n{}", e.signature, e.doc))
}

/// Inside a string or a comment, `bytes` into `line`.
fn in_words(line: &str, bytes: usize) -> bool {
    tokens(line).iter().any(|(token, range)| {
        matches!(token, Token::Comment | Token::Str) && range.start < bytes && bytes <= range.end
    })
}

/// Luau's byte column as a character column.
fn column(line: &str, bytes: u32) -> usize {
    line.char_indices()
        .take_while(|(i, _)| *i < bytes as usize)
        .count()
}

/// The first problems, errors first, as lines.
fn listed(found: &[ember_luau_analysis::Problem]) -> Vec<(String, Tone)> {
    let mut found: Vec<_> = found.iter().collect();
    found.sort_by_key(|p| (!p.error, p.line));
    let mut lines: Vec<(String, Tone)> = found
        .iter()
        .take(LISTED)
        .map(|p| {
            let message = p.message.lines().next().unwrap_or_default();
            let tone = if p.error { Tone::Error } else { Tone::Held };
            (format!("line {}: {message}", p.line + 1), tone)
        })
        .collect();
    if found.len() > LISTED
        && let Some((last, _)) = lines.last_mut()
    {
        last.push_str(&format!("  (+{} more)", found.len() - LISTED));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_around_the_caret_is_found() {
        let line = "local x = input.axis(\"a\", ";
        let tip = signature(line, line.len()).unwrap();
        assert!(tip.starts_with("input.axis(negative: string"), "{tip}");
        assert!(signature("print(tree.find(\"a\"))", 21).is_none());
        assert!(in_words("x = \"input.", 11) && !in_words("x = input.", 10));
    }
}
