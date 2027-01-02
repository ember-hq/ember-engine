//! `TextEdit`: a multi-line text editor for code (v0.3 E5, ADR-075).
//!
//! Line numbers in a gutter, Luau colouring (keywords, strings,
//! numbers, comments), a caret moved by arrows, Home / End, Page Up /
//! Down and clicks, auto-indent on Enter (one level more after `then`,
//! `do`, `function …(…)`, `else`, `repeat` and an open `{`), Tab and
//! outdent with Shift+Tab or Backspace over an indent, undo / redo, find,
//! and lines underlined with an error.
//!
//! Shift with the arrows, a drag or a double click selects. Several
//! cursors edit together (ADR-164): Cmd / Ctrl+D adds the next place the
//! selection appears, Alt with a click or with Cmd / Ctrl and Up / Down
//! adds one, Escape goes back to the first. A code page folds what spans
//! lines, by the arrow beside a number or Cmd / Ctrl+Alt+`[` and `]`.
//!
//! Lines are never wrapped: a longer one than the view scrolls sideways
//! (a swipe, Shift with the wheel, the bar at the bottom), and the view
//! follows the caret. The line numbers stay.
//!
//! The editor [captures keys](Control::captures_keys): Tab, the arrows
//! and Enter reach it instead of moving focus. Every edit emits
//! [`TextChanged`] with the whole text.

mod cursors;
mod folds;

use super::scroll::{MIN_THUMB, SCROLLBAR_WIDTH, draw_bar};
use crate::{Control, ControlBase, FontRole, KeyMods, Measure, TextChanged, UiDrawContext};
use cursors::{Change, Cursor, Pos, byte_at, char_len};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Key, MouseButton};
use ember_servers::{FontId, TextMetrics};
use folds::Region;
use glam::Vec2;
use std::sync::Mutex;

/// Space between the gutter and the text, and around the edges.
pub const TEXT_EDIT_PADDING: f32 = 6.0;
/// One indent level.
pub const INDENT: &str = "  ";

const KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "if",
    "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// What a span of a line is, for colouring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Plain,
    Keyword,
    Str,
    Number,
    Comment,
}

/// Split one Luau line into coloured spans (byte ranges). A string
/// left open at the end of the line ends there; long strings and block
/// comments are coloured line by line as plain text after `--[[`.
pub fn tokens(line: &str) -> Vec<(Token, std::ops::Range<usize>)> {
    let bytes = line.as_bytes();
    let mut out: Vec<(Token, std::ops::Range<usize>)> = Vec::new();
    let mut push = |t: Token, r: std::ops::Range<usize>| {
        if r.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((last, range)) if *last == t && range.end == r.start => range.end = r.end,
            _ => out.push((t, r)),
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'-' && bytes.get(i + 1) == Some(&b'-') {
            push(Token::Comment, i..bytes.len());
            break;
        }
        if c == b'"' || c == b'\'' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != c {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(bytes.len());
            push(Token::Str, start..i);
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            push(Token::Number, start..i);
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let t = if KEYWORDS.contains(&word) {
                Token::Keyword
            } else {
                Token::Plain
            };
            push(t, start..i);
            continue;
        }
        // One character (a multi-byte one whole).
        let len = line[i..].chars().next().map_or(1, char::len_utf8);
        push(Token::Plain, i..i + len);
        i += len;
    }
    out
}

/// The indent Enter gives the line after `line`.
pub fn next_indent(line: &str) -> String {
    let lead: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let code = line.split("--").next().unwrap_or("").trim_end();
    let words: Vec<&str> = code
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    let last = words.last().copied().unwrap_or("");
    let opens = matches!(last, "then" | "do" | "else" | "repeat")
        || code.ends_with('{')
        || code.ends_with('(')
        || (words.contains(&"function") && code.ends_with(')') && !words.contains(&"end"));
    if opens {
        format!("{lead}{INDENT}")
    } else {
        lead
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    lines: Vec<String>,
    cursors: Vec<Cursor>,
}

/// A text with its cursors, its folds, its place on screen and its undo steps, taken
/// out of a [`TextEdit`] that shows another one
/// ([`take_state`](TextEdit::take_state)).
#[derive(Clone, Debug)]
pub struct TextEditState {
    lines: Vec<String>,
    cursors: Vec<Cursor>,
    folds: Vec<Region>,
    scroll: usize,
    x: f32,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl TextEditState {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// A stretch of a line to underline: columns in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMark {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    /// An error (red); else a warning (amber).
    pub error: bool,
}

/// A name offered at the caret.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    /// Shown beside it: its signature or type.
    pub detail: String,
    /// Shown under the list while it is picked.
    pub doc: String,
}

/// The look of a code page: no box around it, the code's colours, and
/// the list of names in two halves, the names and what the picked one
/// is.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CodeLook {
    pub keyword: Color,
    pub string: Color,
    pub number: Color,
    /// A name followed by `(`.
    pub call: Color,
    pub comment: Color,
    pub error: Color,
    pub warning: Color,
    /// Behind the line a script is stopped at, and the caret's line.
    pub stopped: Color,
    pub current: Color,
    /// The list of names: its ground, its edge and the picked row.
    pub popup: Color,
    pub popup_line: Color,
    pub picked: Color,
}

impl Default for CodeLook {
    fn default() -> Self {
        Self {
            keyword: KEYWORD,
            string: STRING,
            number: NUMBER,
            call: Color::new(0.52, 0.72, 0.97, 1.0),
            comment: COMMENT,
            error: ERROR,
            warning: WARNING,
            stopped: STOPPED,
            current: Color::new(1.0, 1.0, 1.0, 0.04),
            popup: Color::new(0.15, 0.15, 0.17, 1.0),
            popup_line: Color::new(0.23, 0.24, 0.27, 1.0),
            picked: Color::new(1.0, 1.0, 1.0, 0.10),
        }
    }
}

/// The list under the caret.
struct Completions {
    items: Vec<CompletionItem>,
    picked: usize,
    /// Characters before the caret that a pick replaces.
    prefix: usize,
}

/// The room of the arrows that fold, beside the numbers.
const FOLD_W: f32 = 12.0;

/// Rows of the list shown at once.
const ROWS: usize = 8;

/// The pointer held on the text, selecting.
#[derive(Clone, Copy)]
struct Selecting {
    /// Where it went down, and whether it moved since.
    from: Vec2,
    moved: bool,
    /// The word a double click took.
    word: Option<(Pos, Pos)>,
}

/// Where the text is sideways, and what draw measured for it.
#[derive(Default)]
struct Sideways {
    /// How far the text is moved to the left, in points.
    x: f32,
    /// Bring the caret into view at the next draw.
    follow: bool,
    /// The text's left edge, the width it shows in, and how far it goes.
    left: f32,
    room: f32,
    max: f32,
    /// The widest line, for this font and size, until the text changes.
    widest: Option<(Option<FontId>, f32, f32)>,
}

/// What draw measured, for clicks: the lines shown, the line height, the
/// text's edges (it is cut at `left`), and each shown line's character x
/// positions.
#[derive(Default)]
struct Layout {
    lines: Vec<usize>,
    left: f32,
    line_h: f32,
    text_y: f32,
    xs: Vec<Vec<f32>>,
    /// Where the arrows that fold are, from left to right.
    arrows: (f32, f32),
    /// What stands for a fold's hidden lines, by its first line.
    hidden: Vec<(usize, Rect)>,
}

impl Layout {
    fn row(&self, y: f32) -> usize {
        ((y - self.text_y) / self.line_h).floor().max(0.0) as usize
    }

    /// The shown character under `pos`, none past a line's end.
    fn under(&self, pos: Vec2) -> Option<Pos> {
        if self.line_h <= 0.0 || pos.y < self.text_y || pos.x < self.left {
            return None;
        }
        let row = self.row(pos.y);
        let col = self
            .xs
            .get(row)?
            .windows(2)
            .position(|w| pos.x >= w[0] && pos.x < w[1])?;
        Some((*self.lines.get(row)?, col))
    }

    /// The place nearest to `pos`, for a caret.
    fn nearest(&self, pos: Vec2) -> Option<Pos> {
        if self.line_h <= 0.0 {
            return None;
        }
        let row = self.row(pos.y);
        let Some(&line) = self.lines.get(row) else {
            return self.lines.last().map(|&l| (l, 0));
        };
        let x = pos.x.max(self.left);
        let col = self.xs.get(row).map_or(0, |xs| {
            xs.windows(2)
                .position(|w| x < (w[0] + w[1]) / 2.0)
                .unwrap_or(xs.len().saturating_sub(1))
        });
        Some((line, col))
    }
}

pub struct TextEdit {
    name: String,
    base: ControlBase,
    lines: Vec<String>,
    /// One at least. The first is the caret; the view follows the last.
    cursors: Vec<Cursor>,
    /// What is folded, by first line, and the lines that hides: the first
    /// and how many, none touching.
    folds: Vec<Region>,
    hidden: Vec<(usize, usize)>,
    /// What can be folded, until the text changes.
    regions: Mutex<Option<Vec<Region>>>,
    selecting: Option<Selecting>,
    /// The first line shown.
    pub scroll: usize,
    /// Wheel points not yet a whole line.
    wheel: f32,
    /// While the scrollbar's thumb is held: where on it.
    grab: Option<f32>,
    /// The same, of the one at the bottom.
    grab_x: Option<f32>,
    /// Lines with an error, and its message: underlined in red.
    pub errors: Vec<(usize, String)>,
    /// `None` = `Theme::font_size`.
    pub size: Option<f32>,
    /// Text that is not Luau (a note): drawn in one colour.
    pub plain: bool,
    /// The text's font.
    pub font: FontRole,
    /// Shown as a code page; `None`: a field in a box.
    pub look: Option<CodeLook>,
    marks: Vec<TextMark>,
    /// Lines with a breakpoint, when the gutter takes them.
    breakpoints: Option<Vec<usize>>,
    stopped_line: Option<usize>,
    gutter_click: Option<usize>,
    completions: Option<Completions>,
    /// A note by the text: where (the caret when `None`) and what.
    tip: Option<(Option<(usize, usize)>, String)>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last edit was typing on this line: keep adding to its undo
    /// step.
    typing: Option<usize>,
    /// Lines that fit, from the last draw.
    visible_lines: Mutex<usize>,
    /// Draw has less room than before, and the caret was in it.
    squeezed: Mutex<bool>,
    /// What the last find found: its line and columns.
    found: Option<(usize, usize, usize)>,
    /// The list of names as drawn: its rows' place, and the first's index.
    names: Mutex<Option<(Rect, Rect, usize)>>,
    layout: Mutex<Layout>,
    side: Mutex<Sideways>,
}

impl TextEdit {
    pub fn new() -> Self {
        Self {
            name: "TextEdit".into(),
            base: ControlBase::new(),
            lines: vec![String::new()],
            cursors: vec![Cursor::at((0, 0))],
            folds: Vec::new(),
            hidden: Vec::new(),
            regions: Mutex::new(None),
            selecting: None,
            scroll: 0,
            wheel: 0.0,
            grab: None,
            grab_x: None,
            errors: Vec::new(),
            size: None,
            plain: false,
            font: FontRole::Body,
            look: None,
            marks: Vec::new(),
            breakpoints: None,
            stopped_line: None,
            gutter_click: None,
            completions: None,
            tip: None,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
            visible_lines: Mutex::new(20),
            squeezed: Mutex::new(false),
            found: None,
            names: Mutex::new(None),
            layout: Mutex::new(Layout::default()),
            side: Mutex::new(Sideways::default()),
        }
    }

    pub fn with_text(mut self, text: &str) -> Self {
        self.set_text(text);
        self
    }

    pub fn with_font(mut self, font: FontRole) -> Self {
        self.font = font;
        self
    }

    pub fn with_look(mut self, look: CodeLook) -> Self {
        self.look = Some(look);
        self
    }

    /// The font's face; the body's is the default one.
    fn face(&self, theme: &crate::Theme) -> Option<FontId> {
        match self.font {
            FontRole::Body => None,
            font => theme.font(font),
        }
    }

    /// The whole text, lines joined with `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Replace the text (a file opened or reloaded): caret at the top,
    /// undo history cleared. Emits nothing.
    pub fn set_text(&mut self, text: &str) {
        self.lines = text.split('\n').map(str::to_string).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cursors = vec![Cursor::at((0, 0))];
        self.set_folds(Vec::new());
        self.forget_regions();
        self.selecting = None;
        self.scroll = 0;
        *self.side() = Sideways::default();
        self.undo.clear();
        self.redo.clear();
        self.typing = None;
        self.marks.clear();
        self.completions = None;
        self.tip = None;
        self.found = None;
    }

    /// The text with its cursors, folds, scroll and undo steps, for when another
    /// is shown in its place ([`put_state`](Self::put_state)).
    pub fn take_state(&mut self) -> TextEditState {
        let x = self.side().x;
        let state = TextEditState {
            lines: std::mem::take(&mut self.lines),
            cursors: std::mem::take(&mut self.cursors),
            folds: std::mem::take(&mut self.folds),
            scroll: self.scroll,
            x,
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
        };
        self.set_text("");
        state
    }

    /// Show a text as it was left.
    pub fn put_state(&mut self, state: TextEditState) {
        self.set_text("");
        self.lines = state.lines;
        self.cursors = state.cursors;
        self.set_folds(state.folds);
        self.scroll = state.scroll;
        self.side().x = state.x;
        self.undo = state.undo;
        self.redo = state.redo;
    }

    /// Scroll to the caret when what is under the text took its room
    /// since the last frame. Call it once a frame.
    pub fn keep_caret_shown(&mut self) {
        let squeezed = {
            let mut s = self.squeezed.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *s)
        };
        if squeezed {
            self.show_caret();
        }
    }

    /// Underline these.
    pub fn set_marks(&mut self, marks: Vec<TextMark>) {
        self.marks = marks;
    }

    pub fn marks(&self) -> &[TextMark] {
        &self.marks
    }

    /// Offer `items` at the caret, each replacing the `prefix`
    /// characters before it; none closes the list.
    pub fn set_completions(&mut self, items: Vec<CompletionItem>, prefix: usize) {
        self.completions = (!items.is_empty()).then_some(Completions {
            items,
            picked: 0,
            prefix,
        });
    }

    /// The names offered, none while the list is closed.
    pub fn completions(&self) -> &[CompletionItem] {
        self.completions.as_ref().map_or(&[], |c| &c.items)
    }

    /// A note of one or more lines by `(line, column)`, or by the caret.
    pub fn set_tip(&mut self, tip: Option<(Option<(usize, usize)>, String)>) {
        self.tip = tip;
    }

    pub fn tip(&self) -> Option<&str> {
        self.tip.as_ref().map(|(_, text)| text.as_str())
    }

    /// Lines (from 0) marked with a breakpoint. `Some` makes a click on
    /// a line number ask for one ([`take_gutter_click`](Self::take_gutter_click)).
    pub fn set_breakpoints(&mut self, lines: Option<Vec<usize>>) {
        self.breakpoints = lines;
    }

    /// The line a script is stopped at, highlighted.
    pub fn set_stopped_line(&mut self, line: Option<usize>) {
        self.stopped_line = line;
    }

    pub fn stopped_line(&self) -> Option<usize> {
        self.stopped_line
    }

    /// The line whose number was clicked since the last call.
    pub fn take_gutter_click(&mut self) -> Option<usize> {
        self.gutter_click.take()
    }

    /// Scroll so that `line` is in view, with the lines before it. A fold
    /// that hides it opens.
    pub fn reveal_line(&mut self, line: usize) {
        self.unhide(line, line);
        let (row, top, shown) = (self.row_of(line), self.row_of(self.scroll), self.shown());
        if row < top || row >= top + shown {
            self.scroll = self.line_of(row.saturating_sub(shown / 3));
        }
    }

    /// The `(line, column)` of the shown character under `pos`.
    pub fn position_at(&self, pos: Vec2) -> Option<(usize, usize)> {
        if !self.rect().contains(pos) {
            return None;
        }
        self.layout
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .under(pos)
    }

    /// Put the picked name in place of what was typed of it.
    fn accept(&mut self) {
        let Some(c) = self.completions.take() else {
            return;
        };
        let Some(item) = c.items.get(c.picked) else {
            return;
        };
        let first = self.cursors[0].end();
        let typed = |e: &Self, at: Pos| {
            let from = (at.0, at.1.saturating_sub(c.prefix));
            cursors::slice(&e.lines, from, at)
        };
        let prefix = typed(self, first);
        // At the other cursors too, where the same was typed.
        self.edit(false, |e, cursor| {
            let end = cursor.end();
            let same = typed(e, end) == prefix;
            let from = (end.0, end.1.saturating_sub(if same { c.prefix } else { 0 }));
            Some((from, end, item.label.clone()))
        });
    }

    /// The keys an open list takes; `true` when it took this one.
    fn list_key(&mut self, key: Key) -> bool {
        let Some(c) = &mut self.completions else {
            return false;
        };
        let last = c.items.len() - 1;
        match key {
            Key::Up => c.picked = c.picked.checked_sub(1).unwrap_or(last),
            Key::Down => c.picked = if c.picked == last { 0 } else { c.picked + 1 },
            Key::Tab | Key::Enter => self.accept(),
            Key::Escape => self.completions = None,
            _ => {
                self.completions = None;
                return false;
            }
        }
        true
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// `(line, column)`, both from 0, the column in characters: the first
    /// cursor's.
    pub fn caret(&self) -> (usize, usize) {
        self.cursors[0].head
    }

    /// Every cursor's place, the first one first.
    pub fn carets(&self) -> Vec<(usize, usize)> {
        self.cursors.iter().map(|c| c.head).collect()
    }

    /// What is selected, a line for each cursor that selects something, in
    /// the order of the text.
    pub fn selected_text(&self) -> String {
        let mut some: Vec<&Cursor> = self.cursors.iter().filter(|c| !c.is_empty()).collect();
        some.sort_by_key(|c| c.start());
        let text = some
            .iter()
            .map(|c| cursors::slice(&self.lines, c.start(), c.end()));
        text.collect::<Vec<_>>().join("\n")
    }

    /// Select from `from` to `to` (clamped; the caret goes to `to`) and
    /// show it.
    pub fn select(&mut self, from: (usize, usize), to: (usize, usize)) {
        let (from, to) = (self.clamp(from), self.clamp(to));
        self.set_cursors(vec![Cursor::over(from, to)]);
    }

    /// Cmd / Ctrl+D: with nothing selected, the word at each cursor; else
    /// one more cursor, on the next place the last one's selection
    /// appears (a whole word is found only as one). `false` when there is
    /// no other.
    pub fn select_next(&mut self) -> bool {
        if self.cursors.iter().any(Cursor::is_empty) {
            let mut all = self.cursors.clone();
            for c in all.iter_mut().filter(|c| c.is_empty()) {
                let (l, col) = c.head;
                if let Some((from, to)) = cursors::word_at(&self.lines[l], col) {
                    *c = Cursor::over((l, from), (l, to));
                }
            }
            let found = all != self.cursors;
            self.set_cursors(all);
            return found;
        }
        let Some(last) = self.cursors.last() else {
            return false;
        };
        let (from, to) = (last.start(), last.end());
        let needle = cursors::slice(&self.lines, from, to);
        let whole =
            from.0 == to.0 && cursors::word_at(&self.lines[from.0], from.1) == Some((from.1, to.1));
        let places = cursors::places(&self.lines, &needle, whole);
        let (before, after): (Vec<_>, Vec<_>) = places.into_iter().partition(|p| p.0 < to);
        let free = |p: &(Pos, Pos)| {
            let over = |c: &Cursor| c.start() < p.1 && p.0 < c.end();
            !self.cursors.iter().any(over)
        };
        let Some((a, b)) = after.into_iter().chain(before).find(free) else {
            return false;
        };
        let mut all = self.cursors.clone();
        all.push(Cursor::over(a, b));
        self.set_cursors(all);
        true
    }

    /// One more cursor, a line above the highest (`up`) or below the
    /// lowest. `false` at the text's end.
    pub fn add_cursor(&mut self, up: bool) -> bool {
        let heads = self.cursors.iter().copied();
        let edge = if up {
            heads.min_by_key(|c| c.head)
        } else {
            heads.max_by_key(|c| c.head)
        };
        let Some(edge) = edge else { return false };
        let next = self.step_rows(&edge, if up { -1 } else { 1 });
        if next.head.0 == edge.head.0 {
            return false;
        }
        let mut all = self.cursors.clone();
        all.push(Cursor {
            anchor: next.head,
            ..next
        });
        self.set_cursors(all);
        true
    }

    /// The text's last place.
    fn end(&self) -> Pos {
        self.clamp((usize::MAX, usize::MAX))
    }

    fn clamp(&self, (line, col): Pos) -> Pos {
        let line = line.min(self.lines.len() - 1);
        (line, col.min(char_len(&self.lines[line])))
    }

    /// Put these cursors in place of those there are, those that meet
    /// made one, and show the last.
    fn set_cursors(&mut self, cursors: Vec<Cursor>) {
        self.cursors = cursors;
        self.merge_cursors();
        self.typing = None;
        self.found = None;
        self.unhide_cursors();
        self.show_caret();
    }

    fn merge_cursors(&mut self) {
        if self.cursors.len() < 2 {
            return;
        }
        let mut order: Vec<(usize, Cursor)> = self.cursors.drain(..).enumerate().collect();
        order.sort_by_key(|(_, c)| (c.start(), c.end()));
        let mut kept: Vec<(usize, Cursor)> = Vec::new();
        for (i, c) in order {
            if let Some((first, k)) = kept.last_mut() {
                let (from, to) = (k.start(), k.end());
                let touch = c.start() == to && (c.is_empty() || k.is_empty());
                if c.start() < to || touch {
                    *first = (*first).min(i);
                    let to = to.max(c.end());
                    let back = if k.is_empty() { c } else { *k };
                    let back = back.head < back.anchor;
                    let column = k.column;
                    *k = if back {
                        Cursor::over(to, from)
                    } else {
                        Cursor::over(from, to)
                    };
                    k.column = column;
                    continue;
                }
            }
            kept.push((i, c));
        }
        kept.sort_by_key(|(i, _)| *i);
        self.cursors = kept.into_iter().map(|(_, c)| c).collect();
    }

    /// Whether this text folds: a code page's, not a note's.
    fn folds_here(&self) -> bool {
        self.look.is_some() && !self.plain
    }

    fn forget_regions(&mut self) {
        *self.regions.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn regions(&self) -> std::sync::MutexGuard<'_, Option<Vec<Region>>> {
        let mut regions = self.regions.lock().unwrap_or_else(|e| e.into_inner());
        if regions.is_none() && self.folds_here() {
            *regions = Some(folds::regions(&self.lines));
        }
        regions
    }

    /// The first lines of what is folded.
    pub fn folded(&self) -> Vec<usize> {
        self.folds.iter().map(|r| r.first).collect()
    }

    /// Fold the function, block or table around `line` (the smallest that
    /// is open). `false` when there is none.
    pub fn fold(&mut self, line: usize) -> bool {
        let found = self.regions().as_ref().and_then(|all| {
            all.iter()
                .filter(|r| (r.first..=r.last).contains(&line))
                .filter(|r| !self.folds.iter().any(|f| f.first == r.first))
                .min_by_key(|r| r.last - r.first)
                .copied()
        });
        found.inspect(|r| self.fold_region(*r)).is_some()
    }

    fn fold_region(&mut self, region: Region) {
        let mut folds = self.folds.clone();
        folds.push(region);
        // No cursor stays where it cannot be seen.
        let end = (region.first, char_len(&self.lines[region.first]));
        for c in &mut self.cursors {
            if region.hides(c.head.0) || region.hides(c.anchor.0) {
                *c = Cursor::at(end);
            }
        }
        self.merge_cursors();
        self.set_folds(folds);
        if region.hides(self.scroll) {
            self.scroll = region.first;
        }
        self.completions = None;
        self.tip = None;
    }

    /// Unfold what starts at `line`, or ends there. `false` when nothing
    /// does.
    pub fn unfold(&mut self, line: usize) -> bool {
        let at = self
            .folds
            .iter()
            .position(|f| f.first == line)
            .or_else(|| self.folds.iter().position(|f| f.last == line));
        let Some(at) = at else { return false };
        let mut folds = self.folds.clone();
        folds.remove(at);
        self.set_folds(folds);
        self.completions = None;
        self.tip = None;
        true
    }

    fn set_folds(&mut self, mut folds: Vec<Region>) {
        folds.sort_by_key(|f| f.first);
        self.hidden.clear();
        for f in &folds {
            let (from, to) = (f.first + 1, f.last);
            match self.hidden.last_mut() {
                Some((start, n)) if from <= *start + *n => *n = (*n).max(to - *start),
                _ => self.hidden.push((from, to - from)),
            }
        }
        self.folds = folds;
        // The text's height changed under the scrollbar.
        let last = self.line_of(self.rows().saturating_sub(1));
        self.scroll = self.scroll.min(last);
    }

    /// Open what hides any line from `from` to `to`.
    fn unhide(&mut self, from: usize, to: usize) {
        let hides = |f: &Region| f.first < to && from < f.last;
        if self.folds.iter().any(hides) {
            let folds = self.folds.iter().filter(|f| !hides(f)).copied();
            self.set_folds(folds.collect());
        }
    }

    fn unhide_cursors(&mut self) {
        if self.folds.is_empty() {
            return;
        }
        for c in self.cursors.clone() {
            self.unhide(c.head.0, c.head.0);
            self.unhide(c.anchor.0, c.anchor.0);
        }
    }

    /// Lines that are not hidden.
    fn rows(&self) -> usize {
        self.lines.len() - self.hidden.iter().map(|h| h.1).sum::<usize>()
    }

    /// How many shown lines are above `line`.
    fn row_of(&self, line: usize) -> usize {
        let above = self.hidden.iter().take_while(|h| h.0 < line);
        line - above.map(|&(from, n)| n.min(line - from)).sum::<usize>()
    }

    /// The shown line with `row` shown ones above it.
    fn line_of(&self, row: usize) -> usize {
        let mut line = row;
        for &(from, n) in &self.hidden {
            if from <= line {
                line += n;
            }
        }
        line
    }

    /// Put the caret at `(line, column)` (clamped) and show it.
    pub fn set_caret(&mut self, line: usize, col: usize) {
        let at = self.clamp((line, col));
        self.set_cursors(vec![Cursor::at(at)]);
    }

    /// Find `needle` after the caret (wrapping round): the caret moves
    /// to the end of the match. `false` when the text has none.
    pub fn find_next(&mut self, needle: &str) -> bool {
        if needle.is_empty() {
            return false;
        }
        let n = self.lines.len();
        let (line, col) = self.caret();
        for step in 0..=n {
            let l = (line + step) % n;
            let text = &self.lines[l];
            let from = if step == 0 { byte_at(text, col) } else { 0 };
            let hit = text
                .get(from..)
                .and_then(|rest| rest.find(needle))
                .map(|at| at + from)
                .or_else(|| (step == n).then(|| text.find(needle)).flatten());
            if let Some(at) = hit {
                let end = text[..at + needle.len()].chars().count();
                let wide = char_len(needle);
                self.set_caret(l, end);
                self.found = Some((l, end - wide, end));
                return true;
            }
        }
        false
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.restore(s);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        self.restore(s);
        true
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            lines: self.lines.clone(),
            cursors: self.cursors.clone(),
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.found = None;
        // Folds stay where the text around them is the same.
        if !self.folds.is_empty() {
            let now = cursors::line_between(&self.lines, &s.lines);
            self.move_folds(now);
        }
        self.lines = s.lines;
        self.cursors = s.cursors;
        self.set_folds(self.folds.clone());
        self.typing = None;
        self.unhide_cursors();
        self.show_caret();
        self.changed();
    }

    /// Save an undo step before an edit (typing on one line is one step).
    fn before_edit(&mut self, typing: bool) {
        self.found = None;
        if !(typing && self.typing == Some(self.caret().0)) {
            self.undo.push(self.snapshot());
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing.then_some(self.caret().0);
    }

    fn changed(&mut self) {
        self.side().widest = None;
        // The word a drag goes on from may be gone.
        self.selecting = None;
        self.forget_regions();
        let text = self.text();
        self.base.emit(move |input| TextChanged { input, text });
    }

    /// The lines that are folded, after an edit: one whose first or last
    /// line is gone opens.
    fn move_folds(&mut self, at: impl Fn(usize) -> Option<usize>) {
        self.folds = self
            .folds
            .iter()
            .filter_map(|f| {
                let (first, last) = (at(f.first)?, at(f.last)?);
                (last > first + 1).then_some(Region { first, last })
            })
            .collect();
    }

    /// One edit: at each cursor, the text `make` gives in place of what is
    /// between the two places it gives. An undo step of its own, unless
    /// `typing` goes on. `false`, and nothing happens, when it gives none.
    fn edit(
        &mut self,
        typing: bool,
        make: impl Fn(&Self, &Cursor) -> Option<(Pos, Pos, String)>,
    ) -> bool {
        let changes: Vec<Change> = self
            .cursors
            .iter()
            .enumerate()
            .filter_map(|(cursor, c)| {
                let (from, to, text) = make(self, c)?;
                Some(Change {
                    cursor,
                    from,
                    to,
                    text,
                })
            })
            .collect();
        self.change(typing, changes, true)
    }

    /// Make `changes`. Their cursors go to the end of the new text, or
    /// keep to the text they are on if not `to_end`.
    fn change(&mut self, typing: bool, changes: Vec<Change>, to_end: bool) -> bool {
        if changes.is_empty() {
            return false;
        }
        self.before_edit(typing);
        for c in &changes {
            self.unhide(c.from.0, c.to.0);
        }
        let (moved, places) = cursors::apply(&mut self.lines, changes);
        self.move_folds(|l| moved.line(l));
        self.set_folds(self.folds.clone());
        for c in &mut self.cursors {
            *c = Cursor::over(moved.now(c.anchor), moved.now(c.head));
        }
        if to_end {
            for (i, at) in places {
                self.cursors[i] = Cursor::at(at);
            }
        }
        self.merge_cursors();
        self.unhide_cursors();
        self.show_caret();
        self.changed();
        true
    }

    /// Put each text in place of the line (from 0) it is given with; it
    /// may have several lines. One undo step; the cursors and the view
    /// stay where they are in the text. `false` when nothing changes.
    pub fn replace_lines(&mut self, lines: &[(usize, String)]) -> bool {
        let changes = lines.iter().filter_map(|(l, new)| {
            let old = self.lines.get(*l)?;
            if old == new {
                return None;
            }
            // Only what differs, so a cursor beside it stays.
            let pairs = old.chars().zip(new.chars());
            let head = pairs.take_while(|(a, b)| a == b).count();
            let (long, wide) = (char_len(old), char_len(new));
            let pairs = old.chars().rev().zip(new.chars().rev());
            let tail = pairs.take_while(|(a, b)| a == b).count();
            let tail = tail.min(long.min(wide) - head);
            let text = new.chars().take(wide - tail).skip(head).collect();
            Some(Change {
                cursor: 0,
                from: (*l, head),
                to: (*l, long - tail),
                text,
            })
        });
        let changes: Vec<Change> = changes.collect();
        let added = |c: &Change| c.text.matches('\n').count();
        let above = changes.iter().filter(|c| c.from.0 < self.scroll);
        let scroll = self.scroll + above.map(added).sum::<usize>();
        let x = self.scroll_x();
        let changed = self.change(false, changes, false);
        if changed {
            self.completions = None;
            self.scroll = self.line_of(self.row_of(scroll));
            let mut side = self.side();
            (side.x, side.follow) = (x, false);
        }
        changed
    }

    /// `text` at every cursor, in place of what it selects.
    fn put(&mut self, typing: bool, text: &str) -> bool {
        self.edit(typing, |_, c| Some((c.start(), c.end(), text.to_string())))
    }

    fn newline(&mut self) {
        self.edit(false, |e, c| {
            let (from, to) = (c.start(), c.end());
            let line = &e.lines[from.0];
            let indent = next_indent(&line[..byte_at(line, from.1)]);
            let rest = &e.lines[to.0];
            let rest = &rest[byte_at(rest, to.1)..];
            let code = rest.trim_start_matches([' ', '\t']);
            let spaces = char_len(rest) - char_len(code);
            // Closing a block on its own line: one level less.
            let closes = ["end", "}", "else"].iter().any(|w| code.starts_with(w));
            let indent = match indent.strip_suffix(INDENT) {
                Some(less) if closes => less,
                _ => &indent,
            };
            Some((from, (to.0, to.1 + spaces), format!("\n{indent}")))
        });
    }

    /// Take away what is selected, else from each cursor to where `to`
    /// says.
    fn erase(&mut self, to: impl Fn(&Self, Pos) -> Pos) {
        let some = self.cursors.iter().any(|c| !c.is_empty());
        self.edit(false, |e, c| {
            let (from, to) = if some {
                (c.start(), c.end())
            } else {
                let to = to(e, c.head);
                (c.head.min(to), c.head.max(to))
            };
            (from != to).then(|| (from, to, String::new()))
        });
    }

    fn backspace(&mut self, mods: KeyMods) {
        let (word, line) = jumps(mods);
        self.erase(|e, (l, c)| {
            if c == 0 {
                // The line before, hidden in a fold or not.
                let before = l.saturating_sub(1);
                let end = if l > 0 { char_len(&e.lines[before]) } else { 0 };
                return (before, end);
            }
            let text = &e.lines[l];
            if line {
                return (l, 0);
            }
            if word {
                return (l, cursors::word_left(text, c));
            }
            // Over an indent: back one level.
            let lead = &text[..byte_at(text, c)];
            let back = if lead.chars().all(|ch| ch == ' ') && c >= INDENT.len() {
                match c % INDENT.len() {
                    0 => INDENT.len(),
                    over => over,
                }
            } else {
                1
            };
            (l, c - back)
        });
    }

    fn delete(&mut self, mods: KeyMods) {
        let (word, line) = jumps(mods);
        self.erase(|e, (l, c)| {
            let text = &e.lines[l];
            if c == char_len(text) {
                // The next line, hidden in a fold or not.
                let last = l + 1 == e.lines.len();
                if last { (l, c) } else { (l + 1, 0) }
            } else if line {
                (l, char_len(text))
            } else if word {
                (l, cursors::word_right(text, c))
            } else {
                (l, c + 1)
            }
        });
    }

    /// Tab: an indent at each cursor, or one more level for every line
    /// that is selected over several; `less` takes one away.
    fn tab(&mut self, less: bool) {
        let spans = self.cursors.iter().any(|c| c.head.0 != c.anchor.0);
        if !less && !spans {
            self.put(false, INDENT);
            return;
        }
        let mut lines: Vec<usize> = Vec::new();
        for c in &self.cursors {
            let (from, to) = (c.start(), c.end());
            // A selection that stops before a line leaves it alone.
            let last = if to.1 == 0 && to.0 > from.0 {
                to.0 - 1
            } else {
                to.0
            };
            lines.extend(from.0..=last);
        }
        lines.sort_unstable();
        lines.dedup();
        let changes = lines.into_iter().filter_map(|l| {
            let text = &self.lines[l];
            let taken = if text.starts_with('\t') {
                1
            } else {
                text.chars()
                    .take_while(|c| *c == ' ')
                    .take(INDENT.len())
                    .count()
            };
            let (to, text) = match less {
                true => (taken, ""),
                false => (0, INDENT),
            };
            let nothing = if less {
                taken == 0
            } else {
                self.lines[l].is_empty()
            };
            (!nothing).then(|| Change {
                cursor: 0,
                from: (l, 0),
                to: (l, to),
                text: text.into(),
            })
        });
        let changes = changes.collect();
        self.change(false, changes, false);
    }

    /// The place before `p`, past a fold.
    fn left_of(&self, (l, c): Pos) -> Pos {
        if c > 0 {
            return (l, c - 1);
        }
        match self.row_of(l).checked_sub(1) {
            Some(row) => {
                let l = self.line_of(row);
                (l, char_len(&self.lines[l]))
            }
            None => (0, 0),
        }
    }

    fn right_of(&self, (l, c): Pos) -> Pos {
        if c < char_len(&self.lines[l]) {
            return (l, c + 1);
        }
        let row = self.row_of(l) + 1;
        if row < self.rows() {
            (self.line_of(row), 0)
        } else {
            (l, c)
        }
    }

    /// `c` moved by shown lines; it keeps to its column past shorter ones.
    fn step_rows(&self, c: &Cursor, rows: isize) -> Cursor {
        let column = c.column.unwrap_or(c.head.1);
        let last = self.rows() as isize - 1;
        let row = (self.row_of(c.head.0) as isize + rows).clamp(0, last);
        let line = self.line_of(row as usize);
        Cursor {
            head: (line, column.min(char_len(&self.lines[line]))),
            anchor: c.anchor,
            column: Some(column),
        }
    }

    /// Every cursor to where `to` takes it, selecting on the way if
    /// `extend`.
    fn go(&mut self, extend: bool, to: impl Fn(&Self, &Cursor) -> Cursor) {
        let moved = self.cursors.iter().map(|c| {
            let mut new = to(self, c);
            new.anchor = if extend { c.anchor } else { new.head };
            new
        });
        let moved = moved.collect();
        self.set_cursors(moved);
    }

    /// The lines that fit, as last drawn.
    fn shown(&self) -> usize {
        (*self.visible_lines.lock().unwrap_or_else(|e| e.into_inner())).max(1)
    }

    /// The scrollbar's thumb at the right edge, while there are more
    /// lines than fit. Past the last page it stays at the bottom.
    pub fn thumb(&self) -> Option<Rect> {
        let (rows, shown) = (self.rows(), self.shown());
        if rows <= shown {
            return None;
        }
        let r = self.rect();
        let h = (r.h * shown as f32 / rows as f32).max(MIN_THUMB).min(r.h);
        let t = (self.row_of(self.scroll) as f32 / (rows - shown) as f32).min(1.0);
        let x = r.x + r.w - SCROLLBAR_WIDTH;
        Some(Rect::new(x, r.y + (r.h - h) * t, SCROLLBAR_WIDTH, h))
    }

    /// Scroll so the thumb's top is at `top` (screen y).
    fn thumb_to(&mut self, top: f32) {
        let Some(thumb) = self.thumb() else { return };
        let r = self.rect();
        let travel = r.h - thumb.h;
        if travel > 0.0 {
            let t = ((top - r.y) / travel).clamp(0.0, 1.0);
            let row = (t * (self.rows() - self.shown()) as f32).round() as usize;
            self.scroll = self.line_of(row);
            self.completions = None;
            self.tip = None;
        }
    }

    fn side(&self) -> std::sync::MutexGuard<'_, Sideways> {
        self.side.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How far the text is scrolled sideways, in points.
    pub fn scroll_x(&self) -> f32 {
        self.side().x
    }

    /// Scroll sideways to `x` points, as far as the longest line goes
    /// (as last drawn).
    pub fn set_scroll_x(&mut self, x: f32) {
        {
            let mut side = self.side();
            side.x = x.clamp(0.0, side.max);
            side.follow = false;
        }
        self.completions = None;
        self.tip = None;
    }

    /// The thumb of the bar at the bottom, under the text, while a line
    /// is longer than the view.
    pub fn thumb_x(&self) -> Option<Rect> {
        let side = self.side();
        if side.max <= 0.0 {
            return None;
        }
        let r = self.rect();
        let w = side.room * side.room / (side.room + side.max);
        let w = w.max(MIN_THUMB).min(side.room);
        let x = side.left + (side.room - w) * (side.x / side.max).min(1.0);
        let y = r.y + r.h - SCROLLBAR_WIDTH;
        Some(Rect::new(x, y, w, SCROLLBAR_WIDTH))
    }

    /// Scroll so that thumb's left is at `left` (screen x).
    fn thumb_x_to(&mut self, left: f32) {
        let Some(thumb) = self.thumb_x() else { return };
        let (from, travel, max) = {
            let side = self.side();
            (side.left, side.room - thumb.w, side.max)
        };
        if travel > 0.0 {
            self.set_scroll_x((left - from) / travel * max);
        }
    }

    /// The widest of all the lines. Measured again when the text or the
    /// font changed.
    fn widest(&self, ui: &mut UiDrawContext, face: Option<FontId>, size: f32, space: f32) -> f32 {
        if let Some((f, s, w)) = self.side().widest
            && (f, s) == (face, size)
        {
            return w;
        }
        // Where every letter is as wide, counting them is enough.
        let (i, m) = (
            measure(ui, face, "i", size).width,
            measure(ui, face, "M", size).width,
        );
        let w = if (i - m).abs() < 0.01 && (space - m).abs() < 0.01 {
            self.lines.iter().map(|l| char_len(l)).max().unwrap_or(0) as f32 * m
        } else {
            let widths = self.lines.iter().map(|l| {
                let words = l.split([' ', '\t']).filter(|w| !w.is_empty());
                let words: f32 = words.map(|w| measure(ui, face, w, size).width).sum();
                words + l.matches([' ', '\t']).count() as f32 * space
            });
            widths.fold(0.0, f32::max)
        };
        self.side().widest = Some((face, size, w));
        w
    }

    /// Scroll so the last cursor is shown.
    fn show_caret(&mut self) {
        self.side().follow = true;
        let line = self.cursors.last().map_or(0, |c| c.head.0);
        let (row, top, shown) = (self.row_of(line), self.row_of(self.scroll), self.shown());
        if row < top {
            self.scroll = line;
        } else if row >= top + shown {
            self.scroll = self.line_of(row + 1 - shown);
        }
    }
}

/// Whether a key goes by words, or by lines: Alt and Cmd on macOS, Ctrl
/// by words elsewhere.
fn jumps(mods: KeyMods) -> (bool, bool) {
    let mac = cfg!(target_os = "macos");
    (
        mods.alt || (mods.command && !mac),
        mods.command && mac && !mods.alt,
    )
}

impl Default for TextEdit {
    fn default() -> Self {
        Self::new()
    }
}

crate::widgets::ui_object!(TextEdit, "TextEdit", ["text", "size"]);

impl TextEdit {
    fn own_property(&self, key: &str) -> Option<ember_core::Variant> {
        Some(match key {
            "text" => ember_core::Variant::String(self.text()),
            "size" => crate::props::opt_float(self.size),
            _ => return None,
        })
    }
    fn set_own_property(&mut self, key: &str, v: &ember_core::Variant) -> bool {
        match (key, v) {
            ("text", ember_core::Variant::String(s)) => {
                self.set_text(s);
                true
            }
            ("size", _) => crate::props::put_opt_float(&mut self.size, v),
            _ => false,
        }
    }
    fn own_hint(&self, _key: &str) -> ember_scene::PropertyHint {
        ember_scene::PropertyHint::None
    }
}

const KEYWORD: Color = Color::new(0.80, 0.55, 0.95, 1.0);
const STRING: Color = Color::new(0.60, 0.85, 0.50, 1.0);
const NUMBER: Color = Color::new(0.95, 0.70, 0.40, 1.0);
const COMMENT: Color = Color::new(0.50, 0.55, 0.60, 1.0);
const WARNING: Color = Color::new(0.95, 0.72, 0.30, 1.0);
/// Behind the line a script is stopped at.
const STOPPED: Color = Color::new(0.95, 0.72, 0.2, 0.22);
const ERROR: Color = Color::new(0.95, 0.35, 0.30, 1.0);

impl Control for TextEdit {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        self.min_size()
    }

    fn focusable(&self) -> bool {
        true
    }

    fn captures_text(&self) -> bool {
        true
    }

    fn captures_keys(&self) -> bool {
        true
    }

    fn on_text_input(&mut self, ch: char) {
        self.completions = None;
        self.put(true, ch.encode_utf8(&mut [0; 4]));
    }

    /// Pasted text goes in as it is, line breaks included, as one undo
    /// step (no indent is added). As many lines as there are cursors: one
    /// for each, from the top.
    fn on_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = text
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect();
        if text.is_empty() {
            return;
        }
        let n = self.cursors.len();
        let parts: Vec<&str> = text
            .strip_suffix('\n')
            .unwrap_or(&text)
            .split('\n')
            .collect();
        if n == 1 || parts.len() != n {
            self.put(false, &text);
            return;
        }
        let mut order: Vec<Pos> = self.cursors.iter().map(Cursor::start).collect();
        order.sort_unstable();
        self.edit(false, |_, c| {
            let i = order.iter().position(|at| *at == c.start())?;
            Some((c.start(), c.end(), parts[i].to_string()))
        });
    }

    /// Cmd / Ctrl+C and X: a line for each cursor that selects something.
    fn copy_selection(&mut self, cut: bool) -> Option<String> {
        let text = self.selected_text();
        if text.is_empty() {
            return None;
        }
        if cut {
            self.erase(|_, at| at);
        }
        Some(text)
    }

    fn on_activate(&mut self) {
        if self.completions.is_some() {
            return self.accept();
        }
        self.newline();
    }

    fn on_key_press(&mut self, key: Key) {
        self.on_key(key, KeyMods::default());
    }

    fn on_key(&mut self, key: Key, mods: KeyMods) {
        let page = self.shown() as isize;
        let plain = !mods.command && !mods.alt;
        if plain && self.list_key(key) {
            return;
        }
        if !plain {
            self.completions = None;
        }
        let (word, line) = jumps(mods);
        let extend = mods.shift;
        let both = mods.command && mods.alt;
        match key {
            Key::Up | Key::Down if both => {
                self.add_cursor(key == Key::Up);
            }
            Key::BracketLeft if both => {
                self.fold(self.caret().0);
            }
            Key::BracketRight if both => {
                self.unfold(self.caret().0);
            }
            Key::D if mods.command && !mods.shift => {
                self.select_next();
            }
            Key::A if mods.command => {
                let last = self.lines.len() - 1;
                let end = (last, char_len(&self.lines[last]));
                // The view stays where it is.
                let (scroll, x) = (self.scroll, self.scroll_x());
                self.set_cursors(vec![Cursor::over((0, 0), end)]);
                self.scroll = scroll;
                let mut side = self.side();
                (side.x, side.follow) = (x, false);
            }
            Key::Escape => {
                let first = self.cursors[0];
                let many = self.cursors.len() > 1;
                self.set_cursors(vec![if many { first } else { Cursor::at(first.head) }]);
            }
            Key::Left => self.go(extend, |e, c| {
                let (l, col) = c.head;
                Cursor::at(if !extend && !c.is_empty() && !word && !line {
                    c.start()
                } else if line {
                    (l, home(&e.lines[l], col))
                } else if word && col > 0 {
                    (l, cursors::word_left(&e.lines[l], col))
                } else {
                    e.left_of(c.head)
                })
            }),
            Key::Right => self.go(extend, |e, c| {
                let (l, col) = c.head;
                let len = char_len(&e.lines[l]);
                Cursor::at(if !extend && !c.is_empty() && !word && !line {
                    c.end()
                } else if line {
                    (l, len)
                } else if word && col < len {
                    (l, cursors::word_right(&e.lines[l], col))
                } else {
                    e.right_of(c.head)
                })
            }),
            Key::Up if line => self.go(extend, |_, _| Cursor::at((0, 0))),
            Key::Down if line => self.go(extend, |e, _| Cursor::at(e.end())),
            Key::Up => self.go(extend, |e, c| e.step_rows(c, -1)),
            Key::Down => self.go(extend, |e, c| e.step_rows(c, 1)),
            Key::PageUp => self.go(extend, |e, c| e.step_rows(c, -page)),
            Key::PageDown => self.go(extend, |e, c| e.step_rows(c, page)),
            Key::Home if mods.command => self.go(extend, |_, _| Cursor::at((0, 0))),
            Key::End if mods.command => self.go(extend, |e, _| Cursor::at(e.end())),
            Key::Home => self.go(extend, |e, c| {
                Cursor::at((c.head.0, home(&e.lines[c.head.0], c.head.1)))
            }),
            Key::End => self.go(extend, |e, c| {
                Cursor::at((c.head.0, char_len(&e.lines[c.head.0])))
            }),
            Key::Enter => self.newline(),
            Key::Tab if plain => self.tab(mods.shift),
            Key::Backspace => self.backspace(mods),
            Key::Delete => self.delete(mods),
            _ => {}
        }
    }

    /// Three lines a wheel notch; a trackpad's points add up to lines.
    fn on_mouse_wheel(&mut self, delta: f32) {
        self.wheel += delta / (ember_input::NOTCH_POINTS / 3.0);
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        let last = self.rows().saturating_sub(1);
        let to = self.row_of(self.scroll) as f32 - lines;
        self.scroll = self.line_of((to.max(0.0) as usize).min(last));
        self.completions = None;
        self.tip = None;
    }

    /// A swipe goes one way at a time, so reading down never drifts
    /// sideways; Shift turns the wheel.
    fn on_mouse_wheel_2d(&mut self, delta: Vec2, mods: KeyMods) {
        let (mut dx, mut dy) = (delta.x, delta.y);
        if mods.shift && dx == 0.0 {
            (dx, dy) = (dy, 0.0);
        }
        if dx.abs() > dy.abs() {
            self.set_scroll_x(self.scroll_x() - dx);
        } else {
            self.on_mouse_wheel(dy);
        }
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        self.on_mouse_down_with(button, pos, KeyMods::default());
    }

    /// Shift selects up to the pointer, Alt adds a cursor there (or takes
    /// the one there away).
    fn on_mouse_down_with(&mut self, button: MouseButton, pos: Vec2, mods: KeyMods) {
        if button != MouseButton::Left {
            return;
        }
        self.selecting = None;
        // A name of the list: picked. Beside them, what it is: kept.
        let names = *self.names.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some((area, rows, first)), Some(c)) = (names, &mut self.completions)
            && area.contains(pos)
        {
            let row = ((pos.y - rows.y) / NAME_ROW).floor().max(0.0) as usize;
            if rows.contains(pos) && first + row < c.items.len() {
                c.picked = first + row;
                self.accept();
            }
            return;
        }
        if let Some(thumb) = self.thumb()
            && pos.x >= thumb.x
        {
            // On the thumb: held there. On its track: it comes, held by
            // its middle.
            if (thumb.y..thumb.y + thumb.h).contains(&pos.y) {
                self.grab = Some(pos.y - thumb.y);
            } else {
                self.grab = Some(thumb.h / 2.0);
                self.thumb_to(pos.y - thumb.h / 2.0);
            }
            return;
        }
        if let Some(thumb) = self.thumb_x()
            && pos.y >= thumb.y
            && pos.x >= self.side().left
        {
            if (thumb.x..thumb.x + thumb.w).contains(&pos.x) {
                self.grab_x = Some(pos.x - thumb.x);
            } else {
                self.grab_x = Some(thumb.w / 2.0);
                self.thumb_x_to(pos.x - thumb.w / 2.0);
            }
            return;
        }
        self.completions = None;
        enum Hit {
            Number(usize),
            Fold(usize),
            Text(Pos),
        }
        let hit = {
            let l = self.layout.lock().unwrap_or_else(|e| e.into_inner());
            if l.line_h <= 0.0 {
                return;
            }
            let line = l.lines.get(l.row(pos.y)).copied();
            let arrow = (l.arrows.0..l.arrows.1).contains(&pos.x);
            // Scrolled sideways, the dots slide under the numbers.
            let shown = pos.x >= l.left;
            let over = l.hidden.iter().find(|(_, r)| shown && r.contains(pos));
            if let Some((first, _)) = over {
                Hit::Fold(*first)
            } else if let (true, Some(line)) = (arrow, line) {
                Hit::Fold(line)
            } else if self.breakpoints.is_some() && pos.x < l.left - TEXT_EDIT_PADDING {
                match line {
                    Some(line) => Hit::Number(line),
                    None => return,
                }
            } else {
                match l.nearest(pos) {
                    Some(at) => Hit::Text(at),
                    None => return,
                }
            }
        };
        let at = match hit {
            Hit::Number(line) => {
                self.gutter_click = Some(line);
                return;
            }
            Hit::Fold(line) => {
                let first = |r: &&Region| r.first == line;
                let region = self.regions().iter().flatten().find(first).copied();
                if self.folds.iter().any(|f| f.first == line) {
                    self.unfold(line);
                } else if let Some(region) = region {
                    self.fold_region(region);
                }
                return;
            }
            Hit::Text(at) => self.clamp(at),
        };
        let held = Selecting {
            from: pos,
            moved: false,
            word: None,
        };
        let mut all = self.cursors.clone();
        if mods.alt {
            let there = all
                .iter()
                .position(|c| c.start() <= at && at <= c.end() && !mods.shift);
            match there {
                Some(i) if all.len() > 1 => {
                    all.remove(i);
                }
                Some(_) => {}
                None => all.push(Cursor::at(at)),
            }
        } else if mods.shift {
            all = vec![Cursor::over(all[0].anchor, at)];
            self.selecting = Some(held);
        } else {
            all = vec![Cursor::at(at)];
            self.selecting = Some(held);
        }
        self.set_cursors(all);
        // What was clicked is in view already.
        self.side().follow = false;
    }

    /// A double click selects the word there; held, the words up to the
    /// pointer.
    fn on_double_click(&mut self, _pos: Vec2) {
        let Some(held) = &mut self.selecting else {
            return;
        };
        let (l, col) = self.cursors[0].head;
        if let Some((from, to)) = cursors::word_at(&self.lines[l], col) {
            held.word = Some(((l, from), (l, to)));
            self.select((l, from), (l, to));
            self.side().follow = false;
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        if let Some(grab) = self.grab {
            self.thumb_to(pos.y - grab);
        }
        if let Some(grab) = self.grab_x {
            self.thumb_x_to(pos.x - grab);
        }
        let Some(Selecting { from, moved, word }) = self.selecting else {
            return;
        };
        // A hand that shakes selects nothing.
        if !moved && (pos - from).length_squared() < 9.0 {
            return;
        }
        self.selecting = Some(Selecting {
            from,
            moved: true,
            word,
        });
        // Past the top or the bottom, it scrolls.
        let r = self.rect();
        if pos.y < r.y {
            self.on_mouse_wheel(ember_input::NOTCH_POINTS / 3.0);
        } else if pos.y > r.y + r.h && self.thumb().is_some_and(|t| t.y + t.h < r.y + r.h) {
            self.on_mouse_wheel(-ember_input::NOTCH_POINTS / 3.0);
        }
        let near = {
            let l = self.layout.lock().unwrap_or_else(|e| e.into_inner());
            let bottom = l.text_y + (l.lines.len() as f32 - 0.5) * l.line_h;
            l.nearest(Vec2::new(pos.x, pos.y.min(bottom)))
        };
        let Some(at) = near.map(|at| self.clamp(at)) else {
            return;
        };
        let cursor = match word {
            Some((a, b)) => {
                let (from, to) = cursors::word_at(&self.lines[at.0], at.1).unwrap_or((at.1, at.1));
                if at < a {
                    Cursor::over(b, (at.0, from))
                } else {
                    Cursor::over(a, b.max((at.0, to)))
                }
            }
            None => Cursor::over(self.cursors[0].anchor, at),
        };
        if self.cursors[0] != cursor {
            let scroll = self.scroll;
            self.set_cursors(vec![cursor]);
            self.scroll = scroll;
        }
    }

    fn on_mouse_up(&mut self, _button: MouseButton, _pos: Vec2) {
        self.grab = None;
        self.grab_x = None;
        self.selecting = None;
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let rect = self.rect();
        let theme = ui.theme().clone();
        let size = self.size.unwrap_or(theme.font_size);
        let page = self.look.is_some();
        let look = self.look.unwrap_or_default();
        let face = self.face(&theme);
        let radius = theme.corner_radius;
        let focused = ui.is_focused();
        if page {
            ui.draw_background(rect, theme.field_bg);
        } else {
            ui.draw_background_rounded(rect, radius, theme.field_bg);
            ui.draw_border_rounded(
                rect,
                radius,
                if focused { 2.0 } else { 1.0 },
                if focused {
                    theme.focus_border
                } else {
                    theme.field_border
                },
            );
        }
        let m = measure(ui, face, "Mg", size);
        let line_h = (m.height * 1.35).max(size * 1.2);
        let digits = self.lines.len().to_string().len().max(2);
        // A breakpoint's dot has its own room beside the number.
        let dots = if self.breakpoints.is_some() {
            TEXT_EDIT_PADDING
        } else {
            0.0
        };
        // And so do the arrows that fold.
        let arrows = if self.folds_here() { FOLD_W } else { 0.0 };
        let gutter = measure(ui, face, &"0".repeat(digits), size).width
            + 2.0 * TEXT_EDIT_PADDING
            + dots
            + arrows;
        let last = *self.cursors.last().unwrap_or(&self.cursors[0]);
        let inner_h = (rect.h - 2.0 * TEXT_EDIT_PADDING).max(0.0);
        let shown = ((inner_h / line_h).floor() as usize).max(1);
        {
            let mut before = self.visible_lines.lock().unwrap_or_else(|e| e.into_inner());
            let (row, top) = (self.row_of(last.head.0), self.row_of(self.scroll));
            if row >= top + shown && row < top + *before {
                *self.squeezed.lock().unwrap_or_else(|e| e.into_inner()) = true;
            }
            *before = shown;
        }
        let left = rect.x + gutter + TEXT_EDIT_PADDING;
        let text_y = rect.y + TEXT_EDIT_PADDING;
        if !page {
            // Inside the border, so rounded with what is left of its corner.
            ui.draw_background_rounded(
                Rect::new(rect.x + 1.0, rect.y + 1.0, gutter, (rect.h - 2.0).max(0.0)),
                (radius - 1.0).max(0.0),
                Color::new(0.0, 0.0, 0.0, 0.18),
            );
        }
        // A space is a fixed width.
        let space_w = match face {
            Some(_) => measure(ui, face, "0", size).width,
            None => m.width / 4.0,
        };
        let top = self.row_of(self.scroll);
        let lines: Vec<usize> = (top..self.rows().min(top + shown))
            .map(|row| self.line_of(row))
            .collect();
        let columns: Vec<Vec<f32>> = lines
            .iter()
            .map(|&l| columns(ui, face, &self.lines[l], size, space_w))
            .collect();
        let widest = self.widest(ui, face, size, space_w);
        let text_x = {
            let mut side = self.side();
            side.left = left;
            side.room = (rect.x + rect.w - SCROLLBAR_WIDTH - left).max(1.0);
            // Some room past the longest line, and around the caret.
            let margin = (2.0 * space_w).min(side.room / 4.0);
            side.max = if widest + 2.0 > side.room {
                widest + margin - side.room
            } else {
                0.0
            };
            let row = lines.iter().position(|l| *l == last.head.0);
            let caret = row
                .and_then(|row| columns.get(row)?.get(last.head.1))
                .copied();
            if let (true, Some(at)) = (side.follow, caret) {
                // Back to the lines' start as soon as that shows it.
                let need = (at + margin - side.room).max(0.0);
                side.x = if need == 0.0 {
                    0.0
                } else {
                    side.x.min(at - margin).max(need)
                };
                side.follow = false;
            }
            side.x = side.x.clamp(0.0, side.max.max(0.0));
            left - side.x
        };
        ui.push_clip(Rect::new(rect.x, rect.y, rect.w, rect.h));
        let regions = self.regions();
        for (row, &l) in lines.iter().enumerate() {
            let y = text_y + row as f32 * line_h;
            let baseline = y + (line_h - m.height) / 2.0 + m.offset_y;
            // Line number, right-aligned.
            let num = (l + 1).to_string();
            let w = measure(ui, face, &num, size).width;
            // A fold answers for what it hides.
            let fold = self.folds.iter().find(|f| f.first == l);
            let here = |e: usize| e == l || fold.is_some_and(|f| f.hides(e));
            let error = self.errors.iter().any(|(e, _)| here(*e));
            let marked = self.marks.iter().any(|m| here(m.line) && m.error);
            let on = self.cursors.iter().any(|c| c.head.0 == l);
            let colour = if error || marked {
                look.error
            } else if on {
                theme.text
            } else {
                theme.text_dim
            };
            if self.stopped_line == Some(l) {
                ui.draw_background(
                    Rect::new(rect.x + 1.0, y, (rect.w - 2.0).max(0.0), line_h),
                    look.stopped,
                );
            }
            if self.breakpoints.iter().flatten().any(|b| here(*b)) {
                ui.render().draw_circle(
                    Vec2::new(rect.x + TEXT_EDIT_PADDING * 0.75, y + line_h / 2.0),
                    (line_h * 0.22).min(TEXT_EDIT_PADDING * 0.6),
                    look.error,
                );
            }
            ui.draw_text_in(
                face,
                &num,
                Vec2::new(rect.x + gutter - arrows - TEXT_EDIT_PADDING - w, baseline),
                size,
                colour,
            );
            if fold.is_some() || regions.iter().flatten().any(|r| r.first == l) {
                let at = Vec2::new(rect.x + gutter - arrows / 2.0 - 1.0, y + line_h / 2.0);
                let colour = if fold.is_some() {
                    theme.text
                } else {
                    theme.text_dim
                };
                draw_arrow(ui, at, fold.is_some(), colour);
            }
            if on && focused && self.stopped_line != Some(l) {
                ui.draw_background(
                    Rect::new(
                        left - 2.0,
                        y,
                        (rect.w - gutter - TEXT_EDIT_PADDING).max(0.0),
                        line_h,
                    ),
                    look.current,
                );
            }
        }
        drop(regions);
        // The text slides under the numbers' edge.
        ui.push_clip(Rect::new(
            left - 2.0,
            rect.y,
            (rect.x + rect.w - left + 2.0).max(0.0),
            rect.h,
        ));
        let mut xs_all = Vec::new();
        let mut hidden = Vec::new();
        for (row, xs) in columns.into_iter().enumerate() {
            let l = lines[row];
            let y = text_y + row as f32 * line_h;
            let text = &self.lines[l];
            let baseline = y + (line_h - m.height) / 2.0 + m.offset_y;
            let error = self.errors.iter().any(|(e, _)| *e == l);
            let xs: Vec<f32> = xs.into_iter().map(|x| text_x + x).collect();
            if let Some((_, from, to)) = self.found.filter(|f| f.0 == l) {
                let at = |col: usize| xs.get(col).or(xs.last()).copied().unwrap_or(text_x);
                let (from, to) = (at(from), at(to));
                ui.draw_background(
                    Rect::new(from, y, (to - from).max(2.0), line_h),
                    look.stopped,
                );
            }
            for c in self.cursors.iter().filter(|c| !c.is_empty()) {
                let (from, to) = (c.start(), c.end());
                if l < from.0 || l > to.0 {
                    continue;
                }
                let at = |col: usize| xs.get(col).or(xs.last()).copied().unwrap_or(text_x);
                let a = if l == from.0 { at(from.1) } else { at(0) };
                // The line's end is in it too.
                let b = if l == to.0 {
                    at(to.1)
                } else {
                    at(usize::MAX) + space_w
                };
                ui.draw_background(Rect::new(a, y, b - a, line_h), theme.text_selection);
            }
            let spans = if self.plain {
                vec![(Token::Plain, 0..text.len())]
            } else {
                tokens(text)
            };
            for (token, range) in spans {
                let colour = match token {
                    Token::Plain => theme.text,
                    Token::Keyword => look.keyword,
                    Token::Str => look.string,
                    Token::Number => look.number,
                    Token::Comment => look.comment,
                };
                let calls = page && token == Token::Plain && !self.plain;
                for (call, range) in with_calls(text, range, calls) {
                    let colour = if call { look.call } else { colour };
                    let mut i = text[..range.start].chars().count();
                    for piece in text[range].split_inclusive([' ', '\t']) {
                        let run = piece.trim_end_matches([' ', '\t']);
                        if !run.is_empty() {
                            let at = Vec2::new(xs[i], baseline);
                            ui.draw_text_in(face, run, at, size, colour);
                        }
                        i += piece.chars().count();
                    }
                }
            }
            for mark in self.marks.iter().filter(|m| m.line == l) {
                let at = |col: usize| xs.get(col).or(xs.last()).copied().unwrap_or(text_x);
                let from = at(mark.start);
                ui.draw_background(
                    Rect::new(from, y + line_h - 2.0, (at(mark.end) - from).max(8.0), 1.5),
                    if mark.error { look.error } else { look.warning },
                );
            }
            if error {
                let end = *xs.last().unwrap_or(&text_x);
                ui.draw_background(
                    Rect::new(text_x, y + line_h - 2.0, (end - text_x).max(8.0), 1.5),
                    look.error,
                );
            }
            if self.folds.iter().any(|f| f.first == l) {
                let end = *xs.last().unwrap_or(&text_x);
                let h = (line_h * 0.62).round();
                let chip = Rect::new(end + space_w, y + (line_h - h) / 2.0, 22.0, h);
                ui.draw_background_rounded(chip, 3.0, look.picked);
                ui.draw_border_rounded(chip, 3.0, 1.0, look.popup_line);
                for i in 0..3 {
                    let at = Vec2::new(chip.x + 6.0 + 5.0 * i as f32, y + line_h / 2.0);
                    ui.render().draw_circle(at, 1.1, theme.text_dim);
                }
                hidden.push((l, chip));
            }
            for c in self.cursors.iter().filter(|c| focused && c.head.0 == l) {
                let cx = xs.get(c.head.1).or(xs.last()).copied().unwrap_or(text_x);
                ui.draw_background(Rect::new(cx, y + 2.0, 1.5, line_h - 4.0), theme.text);
            }
            xs_all.push(xs);
        }
        ui.pop_clip();
        if let Some(thumb) = self.thumb_x() {
            let track = Rect::new(left, thumb.y, self.side().room, thumb.h);
            draw_bar(
                ui,
                thumb,
                track,
                false,
                ui.is_hovered(),
                self.grab_x.is_some(),
            );
        }
        if let Some(thumb) = self.thumb() {
            let track = Rect::new(thumb.x, rect.y, thumb.w, rect.h);
            draw_bar(ui, thumb, track, true, ui.is_hovered(), self.grab.is_some());
        }
        let layout = Layout {
            lines,
            left,
            line_h,
            text_y,
            xs: xs_all,
            arrows: (rect.x + gutter - arrows, rect.x + gutter),
            hidden,
        };
        self.draw_over(ui, &layout, size, text_x, focused);
        *self.layout.lock().unwrap_or_else(|e| e.into_inner()) = layout;
    }
}

impl TextEdit {
    /// The list or the note, over the text, inside the box.
    fn draw_over(
        &self,
        ui: &mut UiDrawContext,
        layout: &Layout,
        size: f32,
        text_x: f32,
        focused: bool,
    ) {
        // `(x, top of the line)` of a character, if it is shown.
        let at = |line: usize, col: usize| {
            let row = layout.lines.iter().position(|l| *l == line)?;
            let xs = layout.xs.get(row)?;
            let x = xs.get(col).or(xs.last()).copied().unwrap_or(text_x);
            Some((x, layout.text_y + row as f32 * layout.line_h))
        };
        let caret = at(self.caret().0, self.caret().1);
        *self.names.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let (Some(c), Some((x, y)), true) = (&self.completions, caret, focused) {
            if let Some(look) = &self.look {
                return self.draw_names(ui, look, size, (x, y, layout.line_h), c);
            }
            let first = c.picked.saturating_sub(ROWS - 1);
            let mut rows: Vec<(String, String, bool)> = c
                .items
                .iter()
                .enumerate()
                .skip(first)
                .take(ROWS)
                .map(|(i, item)| (item.label.clone(), item.detail.clone(), i == c.picked))
                .collect();
            if let Some(item) = c.items.get(c.picked)
                && !item.doc.is_empty()
            {
                let words = wrap(&item.doc, 64);
                rows.extend(words.into_iter().map(|w| (String::new(), w, false)));
            }
            self.draw_box(ui, size, (x, y, layout.line_h), &rows);
        } else if let Some((place, text)) = &self.tip {
            let spot = match place {
                Some((line, col)) => at(*line, *col),
                None => caret.filter(|_| focused),
            };
            if let Some((x, y)) = spot {
                // As many letters a line as the box has room for.
                let room = self.rect().w - 4.0 * TEXT_EDIT_PADDING;
                let mut letters = 80;
                let fits = |ui: &mut UiDrawContext, letters: usize| {
                    text.lines()
                        .flat_map(|line| wrap(line, letters))
                        .all(|line| ui.render().measure_text(&line, size).width <= room)
                };
                while letters > 16 && !fits(ui, letters) {
                    letters -= 4;
                }
                let rows: Vec<(String, String, bool)> = text
                    .lines()
                    .flat_map(|line| wrap(line, letters))
                    .map(|line| (line, String::new(), false))
                    .collect();
                self.draw_box(ui, size, (x, y, layout.line_h), &rows);
            }
        }
    }

    /// Rows of `(text, dimmed text, picked)` in a box by a line: below it,
    /// or above when there is more room there.
    fn draw_box(
        &self,
        ui: &mut UiDrawContext,
        size: f32,
        (x, y, line_h): (f32, f32, f32),
        rows: &[(String, String, bool)],
    ) {
        let theme = ui.theme().clone();
        let rect = self.rect();
        let pad = TEXT_EDIT_PADDING;
        let gap = 3.0 * pad;
        let mut width = |s: &str| ui.render().measure_text(s, size).width;
        let column = rows
            .iter()
            .filter(|(a, b, _)| !a.is_empty() && !b.is_empty())
            .fold(0.0f32, |w, (a, ..)| w.max(width(a) + gap));
        let w = rows
            .iter()
            .fold(0.0f32, |w, (a, b, _)| {
                let left = if a.is_empty() || b.is_empty() {
                    width(a)
                } else {
                    column
                };
                w.max(left + width(b))
            })
            .min(rect.w - 4.0 * pad)
            + 2.0 * pad;
        let h = rows.len() as f32 * line_h + pad;
        let below = y + line_h;
        let top = if below + h <= rect.y + rect.h || y - h < rect.y {
            below
        } else {
            y - h
        };
        let left = x.min(rect.x + rect.w - w - pad).max(rect.x + pad);
        let area = Rect::new(left, top, w, h);
        // Opaque: the code under it must not show through.
        for ground in [theme.field_bg, theme.panel_bg] {
            let solid = Color::new(ground.r, ground.g, ground.b, 1.0);
            ui.draw_background_rounded(area, theme.corner_radius, solid);
        }
        ui.draw_border_rounded(area, theme.corner_radius, 1.0, theme.field_border);
        ui.push_clip(area);
        for (i, (a, b, picked)) in rows.iter().enumerate() {
            let row_y = top + pad / 2.0 + i as f32 * line_h;
            if *picked {
                ui.draw_background(
                    Rect::new(left + 1.0, row_y, w - 2.0, line_h),
                    Color::new(1.0, 1.0, 1.0, 0.10),
                );
            }
            let m = ui.render().measure_text("Mg", size);
            let baseline = row_y + (line_h - m.height) / 2.0 + m.offset_y;
            if !a.is_empty() {
                ui.draw_text(a, Vec2::new(left + pad, baseline), size, theme.text);
            }
            if !b.is_empty() {
                let bx = left + pad + if a.is_empty() { 0.0 } else { column };
                ui.draw_text(b, Vec2::new(bx, baseline), size, theme.text_dim);
            }
        }
        ui.pop_clip();
    }
}

/// The list of names as a code page shows it: a row's height, the names'
/// half and the picked one's.
const NAME_ROW: f32 = 24.0;
const NAMES_W: f32 = 170.0;
const ABOUT_W: f32 = 252.0;

impl TextEdit {
    /// The names that fit from `first` on, and beside them the picked
    /// one's signature and words.
    fn draw_names(
        &self,
        ui: &mut UiDrawContext,
        look: &CodeLook,
        size: f32,
        (x, y, line_h): (f32, f32, f32),
        c: &Completions,
    ) {
        let theme = ui.theme().clone();
        let face = self.face(&theme);
        let rect = self.rect();
        let pad = TEXT_EDIT_PADDING;
        let small = theme.font_size_small;
        let item = &c.items[c.picked];
        // As wide as the longest name, up to half the view.
        let longest = c.items.iter().map(|i| &i.label);
        let longest = longest.fold(0.0_f32, |w, l| w.max(measure(ui, face, l, size).width));
        let names_w = (longest + pad + 22.0 + 8.0).clamp(NAMES_W, NAMES_W.max(rect.w * 0.5));
        let room = (rect.w - 2.0 * pad - names_w).clamp(0.0, ABOUT_W);
        let silent = item.detail.is_empty() && item.doc.is_empty();
        let about = if silent || room < 120.0 { 0.0 } else { room };
        let letter = measure(ui, face, "0", size).width.max(1.0);
        let inner = (about - 2.0 * pad).max(1.0);
        let signature = wrap(&item.detail, (inner / letter) as usize);
        // The body's letters are about half their size wide.
        let words = wrap(&item.doc, (inner / (small * 0.52)) as usize);
        // Under the line, or over it, or where there is more room, with
        // the rows that fit there.
        let (under, over) = (rect.y + rect.h - y - line_h, y - rect.y);
        let room_h = |rows: usize| rows as f32 * NAME_ROW + 2.0 * pad;
        let mut shown = c.items.len().min(ROWS);
        while shown > 1 && room_h(shown) > under.max(over) {
            shown -= 1;
        }
        let first = c.picked.saturating_sub(shown - 1);
        let small_h = small * 1.45;
        let told = signature.len() as f32 * line_h + words.len() as f32 * small_h + 3.0 * pad;
        let list_h = shown as f32 * NAME_ROW + 2.0 * pad;
        let h = if about > 0.0 {
            list_h.max(told.min(under.max(over)))
        } else {
            list_h
        };
        let w = names_w + about;
        let top = if h <= under || (h > over && under >= over) {
            y + line_h
        } else {
            y - h
        };
        let left = x.min(rect.x + rect.w - w - pad).max(rect.x + pad);
        let area = Rect::new(left, top, w, h);
        let rows = Rect::new(left, top + pad, names_w, shown as f32 * NAME_ROW);
        *self.names.lock().unwrap_or_else(|e| e.into_inner()) = Some((area, rows, first));
        let radius = theme.corner_radius;
        ui.draw_background_rounded(area, radius, look.popup);
        ui.draw_border_rounded(area, radius, 1.0, look.popup_line);
        ui.push_clip(area);
        let say = |ui: &mut UiDrawContext, face, text: &str, at: Vec2, h: f32, size, colour| {
            let m = measure(ui, face, "Mg", size);
            let y = at.y + (h - m.height) / 2.0 + m.offset_y;
            ui.draw_text_in(face, text, Vec2::new(at.x, y), size, colour);
        };
        for (i, item) in c.items.iter().enumerate().skip(first).take(shown) {
            let at = Vec2::new(left + pad, top + pad + (i - first) as f32 * NAME_ROW);
            if i == c.picked {
                let row = Rect::new(left + 4.0, at.y, names_w - 8.0, NAME_ROW);
                ui.draw_background_rounded(row, 5.0, look.picked);
            }
            if item.detail.contains('(') {
                let at = at + Vec2::new(4.0, 0.0);
                say(ui, face, "f", at, NAME_ROW, size, look.call);
            }
            let at = at + Vec2::new(22.0, 0.0);
            // A long name is cut short of what it is.
            let room = names_w - pad - 22.0 - 6.0;
            let mut label = item.label.clone();
            let mut keep = label.chars().count();
            while keep > 1 && measure(ui, face, &label, size).width > room {
                keep -= 1;
                label = item.label.chars().take(keep).collect::<String>() + "…";
            }
            say(ui, face, &label, at, NAME_ROW, size, theme.text);
        }
        if about > 0.0 {
            let x = left + names_w;
            ui.draw_background(Rect::new(x, top + 1.0, 1.0, h - 2.0), look.popup_line);
            let mut at = Vec2::new(x + pad + 2.0, top + pad);
            for line in signature.iter().filter(|l| !l.is_empty()) {
                say(ui, face, line, at, line_h, size, theme.text);
                at.y += line_h;
            }
            at.y += pad / 2.0;
            for line in &words {
                say(ui, None, line, at, small_h, small, theme.text_dim);
                at.y += small_h;
            }
        }
        ui.pop_clip();
    }
}

/// A small arrow: right when `folded`, else down.
fn draw_arrow(ui: &mut UiDrawContext, at: Vec2, folded: bool, colour: Color) {
    let (long, short) = (3.0, 1.75);
    let points = [
        Vec2::new(-long, -short),
        Vec2::new(0.0, short),
        Vec2::new(long, -short),
    ];
    let points = points.map(|p| at + if folded { Vec2::new(p.y, p.x) } else { p });
    ui.render().draw_line(points[0], points[1], 1.4, colour);
    ui.render().draw_line(points[1], points[2], 1.4, colour);
}

/// Home from `col`: first to the code, then to the very start.
fn home(line: &str, col: usize) -> usize {
    let lead = line.chars().take_while(|c| c.is_whitespace()).count();
    if col == lead { 0 } else { lead }
}

/// Character positions from the line's left (for the caret and clicks).
/// Inside a word, each is the width of the word up to it, as the font
/// draws it (kerning included); a space is `space_w` wide. Words are
/// drawn one by one at these positions, so a coloured span never drifts
/// from the text around it.
fn columns(
    ui: &mut UiDrawContext,
    face: Option<FontId>,
    text: &str,
    size: f32,
    space_w: f32,
) -> Vec<f32> {
    let mut xs = vec![0.0];
    let mut x = 0.0;
    let mut word: Option<(usize, f32)> = None; // (byte start, x)
    for (at, ch) in text.char_indices() {
        if ch == ' ' || ch == '\t' {
            word = None;
            x += space_w;
        } else {
            let (start, x0) = *word.get_or_insert((at, x));
            let end = at + ch.len_utf8();
            x = x0 + measure(ui, face, &text[start..end], size).width;
        }
        xs.push(x);
    }
    xs
}

/// A line's ink in `face` (`None`: the default font).
fn measure(ui: &mut UiDrawContext, face: Option<FontId>, text: &str, size: f32) -> TextMetrics {
    match face {
        Some(face) => ui.render().measure_text_with_font(face, text, size),
        None => ui.render().measure_text(text, size),
    }
}

/// `range` of `line` cut where a name is called (`name(`), if `calls`:
/// whether each part is such a name.
fn with_calls(
    line: &str,
    range: std::ops::Range<usize>,
    calls: bool,
) -> Vec<(bool, std::ops::Range<usize>)> {
    if !calls {
        return vec![(false, range)];
    }
    let mut out = Vec::new();
    let mut from = range.start;
    for (at, _) in line[range.clone()].match_indices('(') {
        let open = range.start + at;
        let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let start = open
            - line[from..open]
                .chars()
                .rev()
                .take_while(|&c| name(c))
                .count();
        if start < open {
            if from < start {
                out.push((false, from..start));
            }
            out.push((true, start..open));
            from = open;
        }
    }
    if from < range.end {
        out.push((false, from..range.end));
    }
    out
}

/// `text` in lines of at most `width` characters, broken at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(word.to_string());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

crate::control_node!(TextEdit);

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(e: &mut TextEdit, s: &str) {
        for ch in s.chars() {
            if ch == '\n' {
                e.on_key_press(Key::Enter);
            } else {
                e.on_text_input(ch);
            }
        }
    }

    #[test]
    fn a_called_name_is_told_apart() {
        let line = "x = a.find(b, c (1))";
        let found: Vec<&str> = with_calls(line, 0..line.len(), true)
            .into_iter()
            .filter(|(call, _)| *call)
            .map(|(_, r)| &line[r])
            .collect();
        assert_eq!(found, ["find"]);
        assert_eq!(with_calls(line, 2..9, false), [(false, 2..9)]);
    }

    #[test]
    fn a_paste_keeps_its_lines_as_one_undo_step() {
        let mut e = TextEdit::new().with_text("if x then end");
        e.set_caret(0, 10);
        e.on_paste("print(1)\r\n  print(2)\n");
        assert_eq!(e.text(), "if x then print(1)\n  print(2)\nend");
        assert_eq!(e.caret(), (2, 0));
        assert!(e.undo());
        assert_eq!(e.text(), "if x then end");
    }

    #[test]
    fn a_long_text_has_a_bar_to_drag() {
        let mut e = TextEdit::new().with_text("one\ntwo");
        e.set_rect(Rect::new(0.0, 0.0, 200.0, 100.0));
        *e.visible_lines.lock().unwrap() = 10;
        assert_eq!(e.thumb(), None, "it all fits");
        e.set_text(&["line"; 40].join("\n"));
        e.set_caret(0, 0);
        let thumb = e.thumb().unwrap();
        assert_eq!((thumb.x, thumb.y, thumb.h), (190.0, 0.0, 25.0));
        // Held, it follows the pointer to the last page and no further.
        e.on_mouse_down(MouseButton::Left, Vec2::new(195.0, 5.0));
        e.on_mouse_drag(Vec2::new(195.0, 42.5));
        assert_eq!(e.scroll, 15);
        e.on_mouse_drag(Vec2::new(195.0, 400.0));
        assert_eq!((e.scroll, e.caret()), (30, (0, 0)));
        e.on_mouse_up(MouseButton::Left, Vec2::ZERO);
        e.on_mouse_drag(Vec2::new(195.0, 0.0));
        assert_eq!(e.scroll, 30, "let go");
        // A press on the track brings it there.
        e.on_mouse_down(MouseButton::Left, Vec2::new(195.0, 2.0));
        assert_eq!(e.scroll, 0);
    }

    /// A text with lines too long for a 200 wide view, as drawn.
    #[test]
    fn a_long_line_scrolls_sideways_and_the_view_follows_the_caret() {
        let mut e = TextEdit::new().with_text("one\ntwo");
        e.set_rect(Rect::new(0.0, 0.0, 200.0, 100.0));
        let mut r = ember_servers::MockRenderer::new();
        let mut draw = |e: &TextEdit| {
            let mut inner = ember_scene::DrawContext::new(&mut r);
            let theme = crate::Theme::default();
            e.draw_control(&mut UiDrawContext::new(&mut inner, &theme, true, false));
        };
        draw(&e);
        assert_eq!(e.thumb_x(), None, "it all fits");
        let long = format!("{}end\nshort", "word ".repeat(30));
        e.set_text(&long);
        draw(&e);
        let (thumb, left) = (e.thumb_x().unwrap(), e.side().left);
        assert_eq!((thumb.x, thumb.y), (left, 90.0));
        let caret_x = |e: &TextEdit| {
            let l = e.layout.lock().unwrap();
            l.xs[l.lines.iter().position(|l| *l == e.caret().0).unwrap()][e.caret().1]
        };
        let in_view = |e: &TextEdit| (left..left + e.side().room).contains(&caret_x(e));

        // To the end of the line and back, as the End and Home keys do.
        e.on_key_press(Key::End);
        draw(&e);
        assert!(e.scroll_x() > 0.0 && in_view(&e));
        assert_eq!(e.scroll_x(), e.side().max);
        e.set_caret(1, 0);
        draw(&e);
        assert_eq!(e.scroll_x(), 0.0);

        // A swipe moves it one way; the wheel with Shift too.
        let shift = KeyMods {
            shift: true,
            ..KeyMods::default()
        };
        e.on_mouse_wheel_2d(Vec2::new(-30.0, 4.0), KeyMods::default());
        assert_eq!((e.scroll_x(), e.scroll), (30.0, 0));
        e.on_mouse_wheel_2d(Vec2::new(0.0, 20.0), shift);
        assert_eq!(e.scroll_x(), 10.0);
        draw(&e);
        assert_eq!(e.scroll_x(), 10.0, "the caret does not pull it back");
        // A click lands on the character under it.
        let (x, y) = {
            let l = e.layout.lock().unwrap();
            (l.xs[0][7], l.text_y + 1.0)
        };
        e.on_mouse_down(MouseButton::Left, Vec2::new(x, y));
        assert_eq!(e.caret(), (0, 7));

        // The bar: held, it goes to the end and no further.
        let thumb = e.thumb_x().unwrap();
        e.on_mouse_down(MouseButton::Left, Vec2::new(thumb.x + 2.0, 95.0));
        e.on_mouse_drag(Vec2::new(900.0, 95.0));
        assert_eq!(e.scroll_x(), e.side().max);
        e.on_mouse_up(MouseButton::Left, Vec2::ZERO);
        assert_eq!(e.caret(), (0, 7), "the bar does not move the caret");

        // The long line gone, so is the bar.
        e.set_caret(0, 0);
        e.set_text("short");
        draw(&e);
        assert_eq!((e.thumb_x(), e.scroll_x()), (None, 0.0));
    }

    #[test]
    fn typing_lines_and_auto_indent() {
        let mut e = TextEdit::new();
        typed(&mut e, "function ready(self)\nprint(1)\nend");
        assert_eq!(e.text(), "function ready(self)\n  print(1)\n  end");
        // `end` typed then Enter on a fresh line before it outdents.
        let mut e = TextEdit::new().with_text("if x then");
        e.set_caret(0, 9);
        e.on_key_press(Key::Enter);
        assert_eq!(e.text(), "if x then\n  ");
        assert_eq!(e.caret(), (1, 2));
        e.on_key_press(Key::Backspace);
        assert_eq!(e.caret(), (1, 0), "Backspace over an indent takes a level");
        let mut e = TextEdit::new().with_text("if x then end");
        e.set_caret(0, 10);
        e.on_key_press(Key::Enter);
        assert_eq!(e.text(), "if x then \nend");
    }

    #[test]
    fn caret_moves_and_joins_lines() {
        let mut e = TextEdit::new().with_text("ab\ncd");
        e.set_caret(1, 0);
        e.on_key_press(Key::Left);
        assert_eq!(e.caret(), (0, 2));
        e.on_key_press(Key::Delete);
        assert_eq!(e.text(), "abcd");
        e.on_key_press(Key::Backspace);
        assert_eq!(e.text(), "acd");
        e.on_key_press(Key::End);
        e.on_key_press(Key::Right);
        assert_eq!(e.caret(), (0, 3), "end of the text");
        let mut e = TextEdit::new().with_text("  x = 1");
        e.on_key_press(Key::End);
        e.on_key_press(Key::Home);
        assert_eq!(e.caret(), (0, 2), "to the code first");
        e.on_key_press(Key::Home);
        assert_eq!(e.caret(), (0, 0));
    }

    #[test]
    fn undo_groups_typing_on_a_line() {
        let mut e = TextEdit::new();
        typed(&mut e, "abc");
        e.on_key_press(Key::Enter);
        typed(&mut e, "de");
        assert!(e.undo());
        assert_eq!(e.text(), "abc\n");
        assert!(e.undo());
        assert_eq!(e.text(), "abc");
        assert!(e.undo());
        assert_eq!(e.text(), "");
        assert!(!e.undo());
        assert!(e.redo());
        assert_eq!(e.text(), "abc");
        assert_eq!(e.base().queued_signals(), 10, "every edit and undo says so");
    }

    #[test]
    fn a_text_put_away_comes_back_as_it_was() {
        let mut e = TextEdit::new().with_text("one\ntwo");
        e.set_caret(1, 3);
        typed(&mut e, "!");
        let state = e.take_state();
        assert_eq!(state.text(), "one\ntwo!");
        assert_eq!((e.text().as_str(), e.can_undo()), ("", false));
        e.set_text("another");
        e.put_state(state);
        assert_eq!((e.text().as_str(), e.caret()), ("one\ntwo!", (1, 4)));
        assert!(e.undo());
        assert_eq!(e.text(), "one\ntwo");
    }

    #[test]
    fn find_wraps_round() {
        let mut e = TextEdit::new().with_text("speed = 1\nlocal speed\nx");
        assert!(e.find_next("speed"));
        assert_eq!(e.caret(), (0, 5));
        assert!(e.find_next("speed"));
        assert_eq!(e.caret(), (1, 11));
        assert!(e.find_next("speed"));
        assert_eq!(e.caret(), (0, 5), "wrapped");
        assert!(!e.find_next("nope"));
    }

    #[test]
    fn a_picked_name_replaces_what_was_typed_of_it() {
        let mut e = TextEdit::new().with_text("input.ax");
        e.set_caret(0, 8);
        let item = |label: &str| CompletionItem {
            label: label.into(),
            ..CompletionItem::default()
        };
        e.set_completions(vec![item("axes"), item("axis")], 2);
        e.on_key_press(Key::Down);
        e.on_key_press(Key::Enter);
        assert_eq!(e.text(), "input.axis");
        assert!(e.completions().is_empty());
        e.set_completions(vec![item("other")], 0);
        e.on_key_press(Key::Escape);
        assert!(e.completions().is_empty());
        assert_eq!(e.text(), "input.axis");
    }

    #[test]
    fn luau_tokens() {
        let t = tokens("local x = \"a -- b\" + 12 -- note");
        let kinds: Vec<_> = t.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            [
                Token::Keyword,
                Token::Plain,
                Token::Str,
                Token::Plain,
                Token::Number,
                Token::Plain,
                Token::Comment
            ]
        );
        assert_eq!(
            &"local x = \"a -- b\" + 12 -- note"[t[2].1.clone()],
            "\"a -- b\""
        );
        assert_eq!(next_indent("  for i = 1, 3 do"), "    ");
        assert_eq!(next_indent("  local t = {"), "    ");
        assert_eq!(next_indent("  x = 1 -- then"), "  ");
        assert_eq!(next_indent("function M.go(a)"), "  ");
        assert_eq!(next_indent("local f = function() end"), "");
    }

    const SHIFT: KeyMods = KeyMods {
        shift: true,
        command: false,
        alt: false,
    };
    const COMMAND: KeyMods = KeyMods {
        shift: false,
        command: true,
        alt: false,
    };
    const BOTH: KeyMods = KeyMods {
        shift: false,
        command: true,
        alt: true,
    };

    fn code(text: &str) -> TextEdit {
        let mut e = TextEdit::new()
            .with_look(CodeLook::default())
            .with_text(text);
        e.set_rect(Rect::new(0.0, 0.0, 400.0, 300.0));
        e
    }

    fn draw(e: &TextEdit) {
        let mut r = ember_servers::MockRenderer::new();
        let mut inner = ember_scene::DrawContext::new(&mut r);
        let theme = crate::Theme::default();
        e.draw_control(&mut UiDrawContext::new(&mut inner, &theme, true, false));
    }

    /// On the character `col` of the shown line `row`.
    fn spot(e: &TextEdit, row: usize, col: usize) -> Vec2 {
        let l = e.layout.lock().unwrap();
        Vec2::new(l.xs[row][col], l.text_y + (row as f32 + 0.5) * l.line_h)
    }

    #[test]
    fn one_word_typed_changes_three_places_and_one_undo_restores_them() {
        let text = "speed = 1\nold_speed = speed\nprint(speed)";
        let mut e = code(text);
        e.set_caret(0, 2);
        for _ in 0..3 {
            e.on_key(Key::D, COMMAND);
        }
        assert_eq!(e.carets(), [(0, 5), (1, 17), (2, 11)]);
        assert!(!e.select_next(), "no fourth: old_speed is another word");
        typed(&mut e, "rate");
        assert_eq!(e.text(), "rate = 1\nold_speed = rate\nprint(rate)");
        assert!(e.undo());
        assert_eq!(e.text(), text);
        assert_eq!(e.selected_text(), "speed\nspeed\nspeed");
        e.on_key_press(Key::Escape);
        assert_eq!((e.carets().len(), e.selected_text().as_str()), (1, "speed"));
        e.on_key_press(Key::Escape);
        assert_eq!(e.selected_text(), "");
    }

    #[test]
    fn every_edit_is_made_at_each_cursor() {
        let mut e = code("a\nbb\nc");
        e.on_key(Key::Down, BOTH);
        e.on_key(Key::Down, BOTH);
        assert_eq!(e.carets(), [(0, 0), (1, 0), (2, 0)]);
        e.on_key(Key::Down, BOTH);
        assert_eq!(e.carets().len(), 3, "the text ends there");
        e.on_key_press(Key::Tab);
        e.on_key_press(Key::End);
        typed(&mut e, "!");
        assert_eq!(e.text(), "  a!\n  bb!\n  c!");
        e.on_key_press(Key::Backspace);
        e.on_key(Key::Tab, SHIFT);
        assert_eq!(e.text(), "a\nbb\nc");
        // As many lines as cursors: one each. Else all of it at each.
        e.on_paste("1\n2\n3\n");
        assert_eq!(e.text(), "a1\nbb2\nc3");
        e.on_paste("x\ny");
        assert_eq!(e.text(), "a1x\ny\nbb2x\ny\nc3x\ny");
        assert_eq!(e.carets(), [(1, 1), (3, 1), (5, 1)]);
        assert!(e.undo());
        e.on_key_press(Key::Enter);
        assert_eq!(e.text(), "a1\n\nbb2\n\nc3\n");
        // Cursors that meet are one.
        e.on_key(
            Key::Up,
            if cfg!(target_os = "macos") {
                COMMAND
            } else {
                BOTH
            },
        );
        e.set_caret(0, 0);
        e.add_cursor(false);
        e.on_key(Key::Home, COMMAND);
        assert_eq!(e.carets(), [(0, 0)]);
    }

    #[test]
    fn shift_selects_over_lines_and_a_cut_takes_it() {
        let mut e = code("one\ntwo\nthree");
        e.set_caret(0, 1);
        e.on_key(Key::Down, SHIFT);
        e.on_key(Key::Right, SHIFT);
        assert_eq!(e.selected_text(), "ne\ntw");
        assert_eq!(e.copy_selection(true).as_deref(), Some("ne\ntw"));
        assert_eq!((e.text().as_str(), e.caret()), ("oo\nthree", (0, 1)));
        assert_eq!(e.copy_selection(false), None);
        e.on_key(Key::A, COMMAND);
        e.on_key_press(Key::Tab);
        assert_eq!(e.text(), "  oo\n  three");
        e.on_key_press(Key::Left);
        assert_eq!(e.caret(), (0, 2), "to where the selection starts");
        // Up and down keep to the column past a short line.
        let mut e = code("long line\n\nlong line");
        e.set_caret(0, 6);
        e.on_key_press(Key::Down);
        e.on_key_press(Key::Down);
        assert_eq!(e.caret(), (2, 6));
    }

    #[test]
    fn the_pointer_selects_words_and_adds_cursors() {
        let mut e = code("local a = speed\nspeed = 2");
        draw(&e);
        let (at, to) = (spot(&e, 0, 11), spot(&e, 1, 3));
        e.on_mouse_down(MouseButton::Left, at);
        e.on_mouse_drag(at);
        e.on_mouse_drag(to);
        e.on_mouse_up(MouseButton::Left, to);
        assert_eq!(e.selected_text(), "peed\nspe");
        // A double click, as it is routed: down, double, drag.
        e.on_mouse_down(MouseButton::Left, at);
        e.on_double_click(at);
        e.on_mouse_drag(at);
        assert_eq!(e.selected_text(), "speed");
        e.on_mouse_drag(to);
        assert_eq!(e.selected_text(), "speed\nspeed", "whole words");
        e.on_mouse_up(MouseButton::Left, to);
        let alt = KeyMods {
            alt: true,
            ..KeyMods::default()
        };
        e.on_mouse_down(MouseButton::Left, spot(&e, 0, 2));
        e.on_mouse_up(MouseButton::Left, at);
        e.on_mouse_down_with(MouseButton::Left, to, alt);
        assert_eq!(e.carets(), [(0, 2), (1, 3)]);
        e.on_mouse_down_with(MouseButton::Left, to, alt);
        assert_eq!(e.carets(), [(0, 2)], "a second one takes it away");
        e.on_mouse_down_with(MouseButton::Left, to, SHIFT);
        assert_eq!(e.selected_text(), "cal a = speed\nspe");
    }

    const FOLDS: &str = "local a\nfunction f()\n  if a then\n    g()\n  end\nend\nlocal b";

    #[test]
    fn a_fold_hides_its_lines_and_opens_for_what_goes_inside() {
        let mut e = code(FOLDS);
        e.set_caret(3, 0);
        e.on_key(Key::BracketLeft, BOTH);
        assert_eq!((e.folded(), e.caret()), (vec![2], (2, 11)));
        e.on_key(Key::BracketLeft, BOTH);
        assert_eq!((e.folded(), e.caret()), (vec![1, 2], (1, 12)));
        assert!(!e.fold(0));
        assert_eq!((e.rows(), e.line_of(2), e.row_of(6)), (4, 5, 3));
        // The caret goes past it, and down a shown line at a time.
        e.on_key_press(Key::Right);
        assert_eq!(e.caret(), (5, 0));
        e.on_key_press(Key::Left);
        assert_eq!(e.caret(), (1, 12));
        e.on_key_press(Key::Down);
        e.on_key_press(Key::Down);
        assert_eq!(e.caret(), (6, 7));
        draw(&e);
        assert_eq!(e.layout.lock().unwrap().lines, [0, 1, 5, 6]);

        // It keeps its place while the text above changes, and in a text
        // put away.
        e.set_caret(0, 0);
        e.on_key_press(Key::Enter);
        assert_eq!(e.folded(), [2, 3]);
        let state = e.take_state();
        assert!(e.folded().is_empty());
        e.put_state(state);
        e.undo();
        assert_eq!(e.folded(), [1, 2]);

        // A stop inside opens what hides it, and no more.
        e.reveal_line(2);
        assert_eq!(e.folded(), [2]);
        e.reveal_line(3);
        assert!(e.folded().is_empty());
        e.fold(3);
        e.fold(3);
        assert!(e.find_next("g()"));
        assert_eq!((e.caret(), e.folded().len()), ((3, 7), 0));

        // A note does not fold.
        e.plain = true;
        e.set_text(FOLDS);
        assert!(!e.fold(3));
    }

    #[test]
    fn a_folded_block_is_edited_whole() {
        let mut e = code(FOLDS);
        e.fold(1);
        e.fold(3);
        // Selected from the line before to its end, it all goes.
        e.select((1, 0), (5, 3));
        e.on_key_press(Key::Backspace);
        assert_eq!(e.text(), "local a\n\nlocal b");
        assert!(e.folded().is_empty());
        e.undo();
        assert_eq!(e.text(), FOLDS);
        // Enter after its first line goes inside, so it opens.
        e.fold(1);
        e.set_caret(1, 12);
        e.on_key_press(Key::Enter);
        assert!(e.folded().is_empty());
        assert_eq!(e.caret(), (2, 2));
    }

    #[test]
    fn the_arrow_folds_and_the_dots_unfold() {
        let mut e = code(FOLDS);
        draw(&e);
        let arrow = |e: &TextEdit, row| {
            let l = e.layout.lock().unwrap();
            let x = (l.arrows.0 + l.arrows.1) / 2.0;
            Vec2::new(x, l.text_y + (row as f32 + 0.5) * l.line_h)
        };
        e.set_breakpoints(Some(Vec::new()));
        draw(&e);
        e.on_mouse_down(MouseButton::Left, arrow(&e, 0));
        assert_eq!((e.folded().len(), e.take_gutter_click()), (0, None));
        e.on_mouse_down(MouseButton::Left, arrow(&e, 1));
        assert_eq!(e.folded(), [1]);
        draw(&e);
        let dots = e.layout.lock().unwrap().hidden[0].1;
        e.on_mouse_down(MouseButton::Left, Vec2::new(dots.x + 4.0, dots.y + 4.0));
        assert!(e.folded().is_empty());
        // The number still asks for a breakpoint.
        draw(&e);
        let at = arrow(&e, 2) - Vec2::new(FOLD_W, 0.0);
        e.on_mouse_down(MouseButton::Left, at);
        assert_eq!(e.take_gutter_click(), Some(2));
    }

    #[test]
    fn lines_are_replaced_in_one_step_and_the_caret_stays() {
        let mut e = code("a = speed\nb\nspeed = speed");
        e.set_caret(2, 6);
        let new = [(0, "a = rate".into()), (2, "rate\n= speed".into())];
        assert!(e.replace_lines(&new));
        assert_eq!(e.text(), "a = rate\nb\nrate\n= speed");
        assert_eq!(e.caret(), (3, 0));
        assert!(!e.replace_lines(&[(1, "b".into()), (9, "x".into())]));
        assert!(e.undo());
        assert_eq!(e.text(), "a = speed\nb\nspeed = speed");
        assert!(!e.can_undo());
    }

    #[test]
    fn backspace_and_delete_beside_a_fold_keep_what_it_hides() {
        let mut e = code(FOLDS);
        e.fold(1);
        e.set_caret(5, 0);
        e.on_key_press(Key::Backspace);
        assert_eq!(e.text(), FOLDS.replace("end\nend", "endend"));
        assert!(e.folded().is_empty(), "it opens: the edit is inside");
        e.undo();
        e.fold(1);
        e.set_caret(1, 12);
        e.on_key_press(Key::Delete);
        assert_eq!(e.text(), FOLDS.replace("f()\n", "f()"));
    }

    #[test]
    fn moving_with_a_modifier_closes_the_list() {
        for mods in [
            COMMAND,
            BOTH,
            KeyMods {
                command: false,
                ..BOTH
            },
        ] {
            let mut e = code("local a = spe");
            e.on_key_press(Key::End);
            let item = CompletionItem {
                label: "speed".into(),
                ..CompletionItem::default()
            };
            e.set_completions(vec![item], 3);
            e.on_key(Key::Left, mods);
            assert!(e.completions().is_empty(), "{mods:?}");
        }
    }

    #[test]
    fn a_drag_goes_on_after_the_text_is_cut_under_it() {
        let mut e = code("one\ntwo");
        draw(&e);
        let (at, to) = (spot(&e, 1, 1), spot(&e, 0, 1));
        e.on_mouse_down(MouseButton::Left, at);
        e.on_double_click(at);
        e.on_key_press(Key::Backspace);
        e.on_key_press(Key::Backspace);
        assert_eq!(e.text(), "one");
        draw(&e);
        e.on_mouse_drag(to);
        e.on_mouse_drag(to);
        e.on_text_input('x');
        assert_eq!(e.lines().len(), 1);
    }

    #[test]
    fn a_number_is_clicked_where_the_dots_slid_under_it() {
        let text = format!("local a\nfunction f()\n  g()\nend\n-- {}", "x".repeat(200));
        let mut e = code(&text);
        e.set_breakpoints(Some(Vec::new()));
        e.fold(1);
        draw(&e);
        let dots = e.layout.lock().unwrap().hidden[0].1;
        e.set_scroll_x(dots.x - 4.0);
        draw(&e);
        let dots = e.layout.lock().unwrap().hidden[0].1;
        e.on_mouse_down(MouseButton::Left, Vec2::new(dots.x + 2.0, dots.y + 4.0));
        assert_eq!((e.take_gutter_click(), e.folded()), (Some(1), vec![1]));
    }
}
