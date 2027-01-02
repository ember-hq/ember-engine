//! `TextEdit`: a multi-line text editor for code (v0.3 E5, ADR-075).
//!
//! Line numbers in a gutter, Luau colouring (keywords, strings,
//! numbers, comments), a caret moved by arrows, Home / End, Page Up /
//! Down and clicks, auto-indent on Enter (one level more after `then`,
//! `do`, `function …(…)`, `else`, `repeat` and an open `{`), Tab and
//! Shift-free outdent with Backspace over an indent, undo / redo, find,
//! and lines underlined with an error.
//!
//! Lines are never wrapped: a longer one than the view scrolls sideways
//! (a swipe, Shift with the wheel, the bar at the bottom), and the view
//! follows the caret. The line numbers stay.
//!
//! The editor [captures keys](Control::captures_keys): Tab, the arrows
//! and Enter reach it instead of moving focus. Every edit emits
//! [`TextChanged`] with the whole text.

use super::scroll::{MIN_THUMB, SCROLLBAR_WIDTH, draw_bar};
use crate::{Control, ControlBase, FontRole, KeyMods, Measure, TextChanged, UiDrawContext};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Key, MouseButton};
use ember_servers::{FontId, TextMetrics};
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
    caret: (usize, usize),
}

/// A text with its caret, its place on screen and its undo steps, taken
/// out of a [`TextEdit`] that shows another one
/// ([`take_state`](TextEdit::take_state)).
#[derive(Clone, Debug)]
pub struct TextEditState {
    lines: Vec<String>,
    caret: (usize, usize),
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

/// Rows of the list shown at once.
const ROWS: usize = 8;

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

/// What draw measured, for clicks: the first line shown, the line
/// height, the text's edges (it is cut at `left`), and each shown line's
/// character x positions.
#[derive(Default)]
struct Layout {
    top: usize,
    left: f32,
    line_h: f32,
    text_y: f32,
    xs: Vec<Vec<f32>>,
}

impl Layout {
    /// The shown character under `pos`, none past a line's end.
    fn under(&self, pos: Vec2) -> Option<(usize, usize)> {
        if self.line_h <= 0.0 || pos.y < self.text_y || pos.x < self.left {
            return None;
        }
        let row = ((pos.y - self.text_y) / self.line_h).floor() as usize;
        let col = self
            .xs
            .get(row)?
            .windows(2)
            .position(|w| pos.x >= w[0] && pos.x < w[1])?;
        Some((self.top + row, col))
    }
}

pub struct TextEdit {
    name: String,
    base: ControlBase,
    lines: Vec<String>,
    /// `(line, column in characters)`.
    caret: (usize, usize),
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
            caret: (0, 0),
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
        self.caret = (0, 0);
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

    /// The text with its caret, scroll and undo steps, for when another
    /// is shown in its place ([`put_state`](Self::put_state)).
    pub fn take_state(&mut self) -> TextEditState {
        let x = self.side().x;
        let state = TextEditState {
            lines: std::mem::take(&mut self.lines),
            caret: self.caret,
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
        self.caret = state.caret;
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

    /// Scroll so that `line` is in view, with the lines before it.
    pub fn reveal_line(&mut self, line: usize) {
        let shown = (*self.visible_lines.lock().unwrap_or_else(|e| e.into_inner())).max(1);
        if line < self.scroll || line >= self.scroll + shown {
            self.scroll = line.saturating_sub(shown / 3);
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
        self.before_edit(false);
        let (l, col) = self.caret;
        let from = col.saturating_sub(c.prefix);
        let range = byte_at(&self.lines[l], from)..byte_at(&self.lines[l], col);
        self.lines[l].replace_range(range, &item.label);
        self.caret.1 = from + item.label.chars().count();
        self.show_caret();
        self.changed();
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

    /// `(line, column)`, both from 0, the column in characters.
    pub fn caret(&self) -> (usize, usize) {
        self.caret
    }

    /// Put the caret at `(line, column)` (clamped) and show it.
    pub fn set_caret(&mut self, line: usize, col: usize) {
        let line = line.min(self.lines.len() - 1);
        self.caret = (line, col.min(char_len(&self.lines[line])));
        self.typing = None;
        self.found = None;
        self.show_caret();
    }

    /// Find `needle` after the caret (wrapping round): the caret moves
    /// to the end of the match. `false` when the text has none.
    pub fn find_next(&mut self, needle: &str) -> bool {
        if needle.is_empty() {
            return false;
        }
        let n = self.lines.len();
        let (line, col) = self.caret;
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
            caret: self.caret,
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.found = None;
        self.lines = s.lines;
        self.caret = s.caret;
        self.typing = None;
        self.show_caret();
        self.changed();
    }

    /// Save an undo step before an edit (typing on one line is one step).
    fn before_edit(&mut self, typing: bool) {
        self.found = None;
        if !(typing && self.typing == Some(self.caret.0)) {
            self.undo.push(self.snapshot());
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing.then_some(self.caret.0);
    }

    fn changed(&mut self) {
        self.side().widest = None;
        let text = self.text();
        self.base.emit(move |input| TextChanged { input, text });
    }

    fn line(&self) -> &String {
        &self.lines[self.caret.0]
    }

    fn insert(&mut self, s: &str) {
        let (l, c) = self.caret;
        let at = byte_at(&self.lines[l], c);
        self.lines[l].insert_str(at, s);
        self.caret.1 += s.chars().count();
    }

    fn newline(&mut self) {
        self.before_edit(false);
        let (l, c) = self.caret;
        let at = byte_at(&self.lines[l], c);
        let rest = self.lines[l].split_off(at);
        let indent = next_indent(&self.lines[l]);
        let rest = rest.trim_start_matches([' ', '\t']).to_string();
        // Closing a block on its own line: one level less.
        let indent = if rest.starts_with("end") || rest.starts_with('}') || rest.starts_with("else")
        {
            indent.strip_suffix(INDENT).unwrap_or(&indent).to_string()
        } else {
            indent
        };
        self.lines.insert(l + 1, format!("{indent}{rest}"));
        self.caret = (l + 1, indent.chars().count());
        self.changed();
    }

    fn backspace(&mut self) {
        let (l, c) = self.caret;
        if c == 0 && l == 0 {
            return;
        }
        self.before_edit(false);
        if c == 0 {
            let line = self.lines.remove(l);
            let prev = char_len(&self.lines[l - 1]);
            self.lines[l - 1].push_str(&line);
            self.caret = (l - 1, prev);
        } else {
            // Over an indent: back one level.
            let lead = &self.lines[l][..byte_at(&self.lines[l], c)];
            let n = if lead.chars().all(|ch| ch == ' ') && c >= INDENT.len() {
                INDENT.len()
                    - (c % INDENT.len()).min(INDENT.len() - 1) * usize::from(c % INDENT.len() != 0)
            } else {
                1
            };
            let n = n.clamp(1, c);
            let from = byte_at(&self.lines[l], c - n);
            let to = byte_at(&self.lines[l], c);
            self.lines[l].replace_range(from..to, "");
            self.caret.1 = c - n;
        }
        self.changed();
    }

    fn delete(&mut self) {
        let (l, c) = self.caret;
        let len = char_len(&self.lines[l]);
        if c == len && l + 1 == self.lines.len() {
            return;
        }
        self.before_edit(false);
        if c == len {
            let next = self.lines.remove(l + 1);
            self.lines[l].push_str(&next);
        } else {
            let from = byte_at(&self.lines[l], c);
            let to = byte_at(&self.lines[l], c + 1);
            self.lines[l].replace_range(from..to, "");
        }
        self.changed();
    }

    fn move_caret(&mut self, line: isize, col: isize) {
        self.found = None;
        let (l, c) = self.caret;
        if line != 0 {
            let l = (l as isize + line).clamp(0, self.lines.len() as isize - 1) as usize;
            self.caret = (l, c.min(char_len(&self.lines[l])));
        } else if col < 0 && c == 0 && l > 0 {
            self.caret = (l - 1, char_len(&self.lines[l - 1]));
        } else if col > 0 && c == char_len(self.line()) && l + 1 < self.lines.len() {
            self.caret = (l + 1, 0);
        } else {
            let len = char_len(self.line()) as isize;
            self.caret.1 = (c as isize + col).clamp(0, len) as usize;
        }
        self.typing = None;
        self.show_caret();
    }

    /// The lines that fit, as last drawn.
    fn shown(&self) -> usize {
        (*self.visible_lines.lock().unwrap_or_else(|e| e.into_inner())).max(1)
    }

    /// The scrollbar's thumb at the right edge, while there are more
    /// lines than fit. Past the last page it stays at the bottom.
    pub fn thumb(&self) -> Option<Rect> {
        let (lines, shown) = (self.lines.len(), self.shown());
        if lines <= shown {
            return None;
        }
        let r = self.rect();
        let h = (r.h * shown as f32 / lines as f32).max(MIN_THUMB).min(r.h);
        let t = (self.scroll as f32 / (lines - shown) as f32).min(1.0);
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
            self.scroll = (t * (self.lines.len() - self.shown()) as f32).round() as usize;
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

    /// Scroll so the caret is shown.
    fn show_caret(&mut self) {
        self.side().follow = true;
        let shown = (*self.visible_lines.lock().unwrap_or_else(|e| e.into_inner())).max(1);
        let l = self.caret.0;
        if l < self.scroll {
            self.scroll = l;
        } else if l >= self.scroll + shown {
            self.scroll = l + 1 - shown;
        }
    }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(b, _)| b)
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
        self.before_edit(true);
        self.insert(&ch.to_string());
        self.show_caret();
        self.changed();
    }

    /// Pasted text goes in as it is, line breaks included, as one undo
    /// step (no indent is added).
    fn on_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = text
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect();
        if text.is_empty() {
            return;
        }
        self.before_edit(false);
        let (l, c) = self.caret;
        let at = byte_at(&self.lines[l], c);
        let rest = self.lines[l].split_off(at);
        let mut parts = text.split('\n');
        self.lines[l].push_str(parts.next().unwrap_or_default());
        let mut line = l;
        for part in parts {
            line += 1;
            self.lines.insert(line, part.to_string());
        }
        self.caret = (line, self.lines[line].chars().count());
        self.lines[line].push_str(&rest);
        self.show_caret();
        self.changed();
    }

    fn on_activate(&mut self) {
        if self.completions.is_some() {
            return self.accept();
        }
        self.newline();
        self.show_caret();
    }

    fn on_key_press(&mut self, key: Key) {
        let page = (*self.visible_lines.lock().unwrap_or_else(|e| e.into_inner())).max(1) as isize;
        if self.list_key(key) {
            return;
        }
        match key {
            Key::Left => self.move_caret(0, -1),
            Key::Right => self.move_caret(0, 1),
            Key::Up => self.move_caret(-1, 0),
            Key::Down => self.move_caret(1, 0),
            Key::PageUp => self.move_caret(-page, 0),
            Key::PageDown => self.move_caret(page, 0),
            Key::Home => {
                // First to the code, then to the very start.
                let lead = self
                    .line()
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
                self.caret.1 = if self.caret.1 == lead { 0 } else { lead };
                self.typing = None;
                self.show_caret();
            }
            Key::End => {
                self.caret.1 = char_len(self.line());
                self.typing = None;
                self.show_caret();
            }
            Key::Enter => {
                self.newline();
                self.show_caret();
            }
            Key::Tab => {
                self.before_edit(false);
                self.insert(INDENT);
                self.show_caret();
                self.changed();
            }
            Key::Backspace => {
                self.backspace();
                self.show_caret();
            }
            Key::Delete => {
                self.delete();
                self.show_caret();
            }
            _ => {}
        }
    }

    /// Three lines a wheel notch; a trackpad's points add up to lines.
    fn on_mouse_wheel(&mut self, delta: f32) {
        self.wheel += delta / (ember_input::NOTCH_POINTS / 3.0);
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        let last = self.lines.len().saturating_sub(1);
        let to = self.scroll as f32 - lines;
        self.scroll = (to.max(0.0) as usize).min(last);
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
        if button != MouseButton::Left {
            return;
        }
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
        self.found = None;
        let (line, col) = {
            let l = self.layout.lock().unwrap_or_else(|e| e.into_inner());
            if l.line_h <= 0.0 {
                return;
            }
            if self.breakpoints.is_some() && pos.x < l.left - TEXT_EDIT_PADDING {
                let row = ((pos.y - l.text_y) / l.line_h).floor().max(0.0) as usize;
                if l.top + row < self.lines.len() {
                    self.gutter_click = Some(l.top + row);
                }
                return;
            }
            let row = ((pos.y - l.text_y) / l.line_h).floor().max(0.0) as usize;
            let line = (l.top + row).min(self.lines.len() - 1);
            let col =
                l.xs.get(row)
                    .map(|xs| {
                        let x = pos.x.max(l.left);
                        xs.windows(2)
                            .position(|w| x < (w[0] + w[1]) / 2.0)
                            .unwrap_or(xs.len().saturating_sub(1))
                    })
                    .unwrap_or(0);
            (line, col)
        };
        self.caret = (line, col.min(char_len(&self.lines[line])));
        self.typing = None;
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        if let Some(grab) = self.grab {
            self.thumb_to(pos.y - grab);
        }
        if let Some(grab) = self.grab_x {
            self.thumb_x_to(pos.x - grab);
        }
    }

    fn on_mouse_up(&mut self, _button: MouseButton, _pos: Vec2) {
        self.grab = None;
        self.grab_x = None;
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
        let gutter =
            measure(ui, face, &"0".repeat(digits), size).width + 2.0 * TEXT_EDIT_PADDING + dots;
        let inner_h = (rect.h - 2.0 * TEXT_EDIT_PADDING).max(0.0);
        let shown = ((inner_h / line_h).floor() as usize).max(1);
        {
            let mut before = self.visible_lines.lock().unwrap_or_else(|e| e.into_inner());
            let row = self.caret.0.checked_sub(self.scroll);
            if row.is_some_and(|row| row >= shown && row < *before) {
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
        let columns: Vec<Vec<f32>> = (self.scroll..self.lines.len())
            .take(shown)
            .map(|l| columns(ui, face, &self.lines[l], size, space_w))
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
            let row = self.caret.0.checked_sub(self.scroll);
            let caret = row
                .and_then(|row| columns.get(row)?.get(self.caret.1))
                .copied();
            if let (true, Some(at)) = (side.follow, caret) {
                side.x = side.x.min(at - margin).max(at + margin - side.room);
                side.follow = false;
            }
            side.x = side.x.clamp(0.0, side.max.max(0.0));
            left - side.x
        };
        ui.push_clip(Rect::new(rect.x, rect.y, rect.w, rect.h));
        for (row, l) in (self.scroll..self.lines.len()).take(shown).enumerate() {
            let y = text_y + row as f32 * line_h;
            let baseline = y + (line_h - m.height) / 2.0 + m.offset_y;
            // Line number, right-aligned.
            let num = (l + 1).to_string();
            let w = measure(ui, face, &num, size).width;
            let error = self.errors.iter().any(|(e, _)| *e == l);
            let marked = self.marks.iter().any(|m| m.line == l && m.error);
            let colour = if error || marked {
                look.error
            } else if l == self.caret.0 {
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
            if self.breakpoints.as_ref().is_some_and(|b| b.contains(&l)) {
                ui.render().draw_circle(
                    Vec2::new(rect.x + TEXT_EDIT_PADDING * 0.75, y + line_h / 2.0),
                    (line_h * 0.22).min(TEXT_EDIT_PADDING * 0.6),
                    look.error,
                );
            }
            ui.draw_text_in(
                face,
                &num,
                Vec2::new(rect.x + gutter - TEXT_EDIT_PADDING - w, baseline),
                size,
                colour,
            );
            if l == self.caret.0 && focused {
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
        // The text slides under the numbers' edge.
        ui.push_clip(Rect::new(
            left - 2.0,
            rect.y,
            (rect.x + rect.w - left + 2.0).max(0.0),
            rect.h,
        ));
        let mut xs_all = Vec::new();
        for (row, xs) in columns.into_iter().enumerate() {
            let l = self.scroll + row;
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
            if focused && l == self.caret.0 {
                let cx = xs
                    .get(self.caret.1)
                    .or(xs.last())
                    .copied()
                    .unwrap_or(text_x);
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
            top: self.scroll,
            left,
            line_h,
            text_y,
            xs: xs_all,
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
            let row = line.checked_sub(layout.top)?;
            let xs = layout.xs.get(row)?;
            let x = xs.get(col).or(xs.last()).copied().unwrap_or(text_x);
            Some((x, layout.text_y + row as f32 * layout.line_h))
        };
        let caret = at(self.caret.0, self.caret.1);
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
            l.xs[e.caret.0 - l.top][e.caret.1]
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
}
