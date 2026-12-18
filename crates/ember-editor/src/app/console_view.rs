//! The Console panel (D2, ADR-098): a tab of the bottom strip beside
//! Output and Shell, with the lines typed and what they gave, and a
//! line to type into.
//!
//! ```text
//!  [Output] [Shell] [Console] │ Game: the running game's Luau   [Clear] [×]
//!  › tree.find("Player").position
//!    vec2(40, 200)
//!  › speed(0.5)
//!    0.5
//!  › [                                                              ]
//! ```
//!
//! While a game plays a line runs in it; otherwise on the open scene
//! with the `editor` table. Up and Down go through the lines typed
//! before ([`ConsoleInput`]), Enter runs one, Escape gives the keys
//! back (to the game while playing).
//!
//! Tab completes the word before the caret (ADR-106): the common part of
//! the names that fit, and the names listed in the transcript when there
//! are several. A line that leaves a chunk open (`function`, `do`, `if`,
//! a bracket or a long string) waits for the next one, shown above the
//! line with a `…` prompt; Shift+Enter always adds a line; Escape drops
//! the waiting lines. The history keeps such a chunk as one entry.

use super::atlas::editor_control;
use super::style::{self, ROW_H};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, pin_panel, set_label, set_visible,
};
use crate::console::ConsoleLine;
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::Key;
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// The strip's height.
pub const CONSOLE_H: f32 = 220.0;

const VALUE: Color = Color::new(0.62, 0.82, 0.98, 1.0);

/// The strip's area, over the bottom of the preview.
/// About how many characters of the transcript's font fit in the strip
/// (its padding taken off), erring short.
pub fn columns(layout: &EditorLayout) -> usize {
    let char_w = (style::theme().font_size_small + 1.0) * 0.55;
    ((console_rect(layout).w - 24.0) / char_w).max(20.0) as usize
}

/// `text` cut into rows of at most `cols` characters, at spaces where it
/// can; rows after the first keep the first's indent, so a reply reads
/// as one block. `cols` 0 (not placed yet) keeps it whole.
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    if cols == 0 || text.chars().count() <= cols {
        return vec![text.to_string()];
    }
    let indent: String = text.chars().take_while(|c| *c == ' ').collect();
    let indent = if indent.len() * 2 < cols {
        indent
    } else {
        String::new()
    };
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut len = 0;
    for word in text.split_inclusive(' ') {
        let mut word = word;
        loop {
            let n = word.chars().count();
            if len + n <= cols || (len == 0 && n <= cols) {
                row.push_str(word);
                len += n;
                break;
            }
            if len > indent.len() {
                rows.push(row.trim_end().to_string());
                row = indent.clone();
                len = indent.len();
                continue;
            }
            // A word longer than a row: cut it.
            let room = cols.saturating_sub(len).max(1);
            let cut = word.char_indices().nth(room).map_or(word.len(), |(i, _)| i);
            row.push_str(&word[..cut]);
            rows.push(row);
            row = indent.clone();
            len = indent.len();
            word = &word[cut..];
            if word.is_empty() {
                break;
            }
        }
    }
    if !row.trim().is_empty() {
        rows.push(row.trim_end().to_string());
    }
    rows
}

pub fn console_rect(layout: &EditorLayout) -> Rect {
    let preview = layout.preview();
    let h = CONSOLE_H.min(preview.h * 0.6);
    Rect::new(preview.x, preview.y + preview.h - h, preview.w, h)
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorConsole"]
pub struct ConsolePanel {
    pub name: String,
    pub panel: NodeId,
    pub to_output: NodeId,
    pub to_shell: NodeId,
    pub to_profiler: NodeId,
    pub mode: NodeId,
    pub clear: NodeId,
    pub hide: NodeId,
    pub scroll: NodeId,
    pub list: NodeId,
    /// The lines of an unfinished chunk, above the line (ADR-106).
    pub pending_list: NodeId,
    pub pending_labels: Vec<NodeId>,
    pub shown_pending: Vec<String>,
    /// `›`, or `…` while lines wait.
    pub prompt: NodeId,
    pub input: NodeId,
    pub labels: Vec<NodeId>,
    pub shown: Vec<ConsoleLine>,
    pub follow: u8,
    /// Characters a transcript row holds at the strip's width: longer
    /// lines wrap, as labels do not.
    pub cols: usize,
    pub shown_cols: usize,
}

impl ConsolePanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(style::palette().chrome)
                .with_border(1.0, Some(style::palette().line))
                .with_padding(Margins::new(8.0, 4.0, 8.0, 6.0)),
        );
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(2.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = add(tree, column, HBox::new().with_spacing(6.0));
        let tabs = super::shell_view::bottom_tabs(tree, head, super::shell_view::StripTab::Console);
        let mode = add(
            tree,
            head,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim)
                .with_min_size(Vec2::new(0.0, ROW_H))
                .expanding(),
        );
        let small = |text: &str| {
            Button::new(text)
                .flat()
                .with_min_size(Vec2::new(0.0, ROW_H))
        };
        let clear = add(tree, head, small("Clear"));
        let hide = add(tree, head, small("×"));
        let scroll = add(
            tree,
            column,
            ScrollContainer::new()
                .with_min_size(Vec2::new(0.0, 40.0))
                .expanding(),
        );
        let list = add(tree, scroll, VBox::new().with_spacing(0.0));
        let pending_list = add(tree, column, VBox::new().with_spacing(0.0));
        let row = add(tree, column, HBox::new().with_spacing(4.0));
        let prompt = add(
            tree,
            row,
            Label::new("›")
                .with_color(style::palette().accent_fg)
                .with_min_size(Vec2::new(12.0, ROW_H)),
        );
        let input = add(
            tree,
            row,
            ConsoleInput::new()
                .with_placeholder(
                    "Luau: tree.find(\"Player\").position, spawn(\"Sprite\"), speed(0.5), help()",
                )
                .expanding(),
        );
        set_visible(tree, panel, false);
        let mut out = Self {
            name: "Console".into(),
            panel,
            to_output: tabs.output,
            to_shell: tabs.shell,
            to_profiler: tabs.profiler,
            mode,
            clear,
            hide,
            scroll,
            list,
            pending_list,
            pending_labels: Vec::new(),
            shown_pending: Vec::new(),
            prompt,
            input,
            labels: Vec::new(),
            shown: Vec::new(),
            follow: 0,
            cols: 0,
            shown_cols: 0,
        };
        out.place(tree, layout);
        out.cols = columns(layout);
        out
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, console_rect(layout), layout.window);
    }

    /// Show or hide the strip, say where a line runs, give the input the
    /// history, and show `lines` (new ones appended; all again after a
    /// clear), kept scrolled to the last.
    pub fn sync(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        playing: bool,
        lines: &[ConsoleLine],
        history: &[String],
    ) {
        set_visible(ctx.tree(), self.panel, open);
        let mode = if playing {
            "Game: Luau in the running game (root, tree, input, perf…)"
        } else {
            "Scene: Luau on the open scene (editor.*), each call one undo step"
        };
        set_label(ctx.tree(), self.mode, mode);
        let mut pending = Vec::new();
        if let Some(i) = ctx.tree().get_as_mut::<ConsoleInput>(self.input) {
            if i.history.len() != history.len() || i.history.last() != history.last() {
                i.history = history.to_vec();
                i.browsing = None;
            }
            pending.clone_from(&i.pending);
        }
        self.show_pending(ctx, &pending);
        if self.follow > 0 {
            self.follow -= 1;
            if let Some(s) = ctx.tree().get_as_mut::<ScrollContainer>(self.scroll) {
                s.set_scroll(f32::MAX);
            }
        }
        let cols = self.cols;
        if lines == self.shown.as_slice() && cols == self.shown_cols {
            return;
        }
        self.follow = 3;
        let appended = cols == self.shown_cols
            && lines.len() >= self.shown.len()
            && lines.starts_with(&self.shown);
        self.shown_cols = cols;
        if !appended {
            for &l in &self.labels {
                ctx.despawn(l);
            }
            self.labels.clear();
            self.shown.clear();
        }
        let theme = style::theme();
        for line in &lines[self.shown.len()..] {
            let (text, color) = match line {
                // Each line of a chunk on a row: `›` first, `…` after.
                ConsoleLine::Input { text, playing } => (
                    text.split('\n')
                        .enumerate()
                        .map(|(i, l)| match (i, *playing) {
                            (0, true) => format!("▶ › {l}"),
                            (0, false) => format!("› {l}"),
                            (_, true) => format!("  … {l}"),
                            (_, false) => format!("… {l}"),
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    theme.text,
                ),
                ConsoleLine::Print(t) => (format!("  {t}"), theme.text_dim),
                ConsoleLine::Value(t) => (format!("  {t}"), VALUE),
                ConsoleLine::Error(t) => (format!("  × {t}"), style::palette().error),
                ConsoleLine::Choices(t) => (format!("  {t}"), theme.text_dim),
            };
            let rows: Vec<String> = text.split('\n').flat_map(|l| wrap(l, cols)).collect();
            for row in rows {
                let l = ctx.spawn_child(
                    self.list,
                    Label::new(row)
                        .with_size(theme.font_size_small + 1.0)
                        .with_color(color)
                        .with_min_size(Vec2::new(0.0, ROW_H - 6.0)),
                );
                self.labels.push(l);
            }
        }
        self.shown = lines.to_vec();
    }

    /// Show the lines of an unfinished chunk above the line, and the
    /// prompt that says more is expected.
    fn show_pending(&mut self, ctx: &mut NodeContext, pending: &[String]) {
        if pending == self.shown_pending.as_slice() {
            return;
        }
        for &l in &self.pending_labels {
            ctx.despawn(l);
        }
        self.pending_labels.clear();
        let theme = style::theme();
        for (i, line) in pending.iter().enumerate() {
            let mark = if i == 0 { "›" } else { "…" };
            let l = ctx.spawn_child(
                self.pending_list,
                Label::new(format!("{mark} {line}"))
                    .with_size(theme.font_size_small + 1.0)
                    .with_color(theme.text)
                    .with_min_size(Vec2::new(0.0, ROW_H - 6.0)),
            );
            self.pending_labels.push(l);
        }
        let prompt = if pending.is_empty() { "›" } else { "…" };
        set_label(ctx.tree(), self.prompt, prompt);
        self.shown_pending = pending.to_vec();
    }

    pub fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use EditorCommand as C;
        [
            (self.to_output, C::ShowOutput),
            (self.to_shell, C::ToggleShell),
            (self.to_profiler, C::ToggleProfiler),
            (self.clear, C::ClearConsole),
            (self.hide, C::ToggleConsole),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

impl ember_scene::Node for ConsolePanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<ConsolePanel>(me)
                .and_then(|p| p.on_click(ev.button));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = ctx
                .tree()
                .get_as::<ConsolePanel>(me)
                .is_some_and(|p| p.input == ev.input);
            if ours && !ev.text.trim().is_empty() {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::ConsoleRun(ev.text.clone()),
                });
            }
        });
    }
}

/// The console's line: a text field (as `TextInput`) that keeps Up and
/// Down for the history, Enter to run and Tab to complete, so focus
/// stays in it. Emits [`TextSubmitted`] with the whole chunk and clears
/// itself when Enter ends one (ADR-106).
pub struct ConsoleInput {
    name: String,
    field: TextInput,
    /// The lines typed before, oldest first (the editor's copy). An
    /// entry of several lines is one chunk.
    pub history: Vec<String>,
    /// The history entry shown, counted from the newest; and what was
    /// being typed before Up was pressed (the waiting lines, the line).
    pub browsing: Option<(usize, Vec<String>, String)>,
    /// The lines of a chunk not finished yet, oldest first.
    pub pending: Vec<String>,
    /// Shift is held, so Enter adds a line (the editor sets it each
    /// frame: a control hears presses only).
    pub shift: bool,
    /// Tab asked to complete the text up to the caret; the editor
    /// answers with [`complete`](Self::complete).
    pub asked: Option<String>,
}

impl ConsoleInput {
    pub fn new() -> Self {
        Self {
            name: "ConsoleInput".into(),
            field: TextInput::new(),
            history: Vec::new(),
            browsing: None,
            pending: Vec::new(),
            shift: false,
            asked: None,
        }
    }

    pub fn with_placeholder(mut self, text: &str) -> Self {
        self.field.placeholder = text.to_string();
        self
    }

    pub fn expanding(mut self) -> Self {
        self.field = self.field.expanding();
        self
    }

    pub fn text(&self) -> &str {
        self.field.text()
    }

    pub fn set_text(&mut self, text: &str) {
        self.field.set_text(text);
    }

    /// The text up to the caret: what Tab completes.
    pub fn before_caret(&self) -> &str {
        let text = self.field.text();
        let at = text
            .char_indices()
            .nth(self.field.caret())
            .map_or(text.len(), |(i, _)| i);
        &text[..at]
    }

    /// Put in what Tab found for `before` (the text up to the caret when
    /// it was asked): the part every match shares, the caret after it.
    /// Nothing when the line changed since, or nothing is shared.
    pub fn complete(&mut self, before: &str, found: &ember_scene::Completion) {
        if self.before_caret() != before || found.start > before.len() {
            return;
        }
        let word = &before[found.start..];
        let common = found.common();
        if common.len() <= word.len() || !common.starts_with(word) {
            return;
        }
        let text = self.field.text().to_string();
        let after = &text[before.len()..];
        let back = after.chars().count();
        self.field
            .set_text(format!("{}{common}{after}", &before[..found.start]));
        for _ in 0..back {
            self.field.on_key_press(Key::Left);
        }
    }

    /// Drop the waiting lines of an unfinished chunk, and the line;
    /// `false` when none waited.
    pub fn drop_pending(&mut self) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        self.pending.clear();
        self.field.set_text("");
        self.browsing = None;
        true
    }

    /// Enter: the line ends the chunk and it is sent, or it waits for
    /// more (Luau says the chunk is open, or Shift is held).
    fn enter(&mut self) {
        let line = self.field.text().to_string();
        self.field.set_text("");
        self.browsing = None;
        self.pending.push(line);
        if self.shift {
            return;
        }
        let chunk = self.pending.join("\n");
        let blank = self.pending.len() == 1 && chunk.trim().is_empty();
        if !blank && ember_script::console::needs_more(&chunk) {
            return;
        }
        self.pending.clear();
        self.field
            .base_mut()
            .emit(move |input| TextSubmitted { input, text: chunk });
    }

    /// Up (`older`) or Down through the history. An entry of several
    /// lines comes back as waiting lines and the last one.
    fn browse(&mut self, older: bool) {
        let n = self.history.len();
        if n == 0 {
            return;
        }
        let at = match (&self.browsing, older) {
            (None, true) => Some(0),
            (None, false) => return,
            (Some((i, ..)), true) => Some((*i + 1).min(n - 1)),
            (Some((0, ..)), false) => None,
            (Some((i, ..)), false) => Some(i - 1),
        };
        match at {
            Some(i) => {
                let (pending, typed) = match self.browsing.take() {
                    Some((_, pending, typed)) => (pending, typed),
                    None => (
                        std::mem::take(&mut self.pending),
                        self.field.text().to_string(),
                    ),
                };
                let mut lines: Vec<String> = self.history[n - 1 - i]
                    .split('\n')
                    .map(str::to_string)
                    .collect();
                let last = lines.pop().unwrap_or_default();
                self.pending = lines;
                self.field.set_text(last);
                self.browsing = Some((i, pending, typed));
            }
            None => {
                let (pending, typed) = self
                    .browsing
                    .take()
                    .map(|(_, p, t)| (p, t))
                    .unwrap_or_default();
                self.pending = pending;
                self.field.set_text(typed);
            }
        }
    }
}

impl Default for ConsoleInput {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(ConsoleInput, "EditorConsoleInput");

impl Control for ConsoleInput {
    fn base(&self) -> &ControlBase {
        self.field.base()
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        self.field.base_mut()
    }
    fn measure(&self, available: Vec2, m: &Measure) -> Vec2 {
        let size = self.field.measure(available, m);
        Vec2::new(size.x.max(120.0), size.y)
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
        self.field.on_text_input(ch);
    }
    fn on_paste(&mut self, text: &str) {
        self.field.on_paste(text);
    }
    fn on_key_press(&mut self, key: Key) {
        match key {
            Key::Up => self.browse(true),
            Key::Down => self.browse(false),
            Key::Enter => self.enter(),
            Key::Tab => {
                let before = self.before_caret().to_string();
                if before.is_empty() || before.ends_with(char::is_whitespace) {
                    // Nothing to complete: indent.
                    self.field.on_text_input(' ');
                    self.field.on_text_input(' ');
                } else {
                    self.asked = Some(before);
                }
            }
            other => self.field.on_key_press(other),
        }
    }
    fn draw_control(&self, ui: &mut UiDrawContext) {
        self.field.draw_control(ui);
        if ui.is_focused() {
            let r = self.rect();
            let radius = ui.theme().corner_radius;
            ui.draw_border_rounded(r, radius, 1.0, style::accent_alpha(0.6));
        }
    }
}

ember_ui::control_node!(ConsoleInput);

impl super::EditorApp {
    /// The console strip is on screen.
    pub fn console_shown(&self) -> bool {
        self.show_console && !self.show_output && !self.show_profiler
    }

    /// The console's line has focus (its keys are the console's).
    pub(super) fn console_focused(&self, tree: &mut NodeTree) -> bool {
        let Some(panels) = self.panels else {
            return false;
        };
        if !self.console_shown() {
            return false;
        }
        let input = super::node_mut::<ConsolePanel>(tree, panels.console).map(|p| p.input);
        let focused = super::node_mut::<UiRoot>(tree, panels.ui_root).and_then(|r| r.focused());
        input.is_some() && input == focused
    }

    /// Typing goes to the console's line (`true`) or nowhere.
    fn focus_console(&mut self, ctx: &mut NodeContext, on: bool) {
        self.console_focus_pending = if on { 2 } else { 0 };
        let Some(panels) = self.panels else { return };
        let tree = ctx.tree();
        let input = super::node_mut::<ConsolePanel>(tree, panels.console).map(|p| p.input);
        if let Some(root) = super::node_mut::<UiRoot>(tree, panels.ui_root) {
            if on {
                root.set_keyboard(true);
            }
            root.request_focus(if on { input } else { None });
        }
    }

    /// What Tab completes in the console for `before`, the line up to
    /// the cursor (ADR-106): in the running game's VM while playing, else
    /// in the editing console's. Nothing runs. What a tool driving the
    /// editor calls too (D6).
    pub fn complete_console(
        &mut self,
        before: &str,
        rendering: &mut dyn ember_servers::RenderingServer,
    ) -> ember_scene::Completion {
        match self.play.as_mut() {
            Some(play) => play.complete_console(before, rendering),
            None => crate::console::complete_on_scene(before),
        }
    }

    /// Each frame, before the panels hear the keys: tell the console's
    /// line whether Shift is held, and answer a Tab it asked about.
    pub(super) fn console_frame(&mut self, ctx: &mut NodeContext, input: &ember_input::Input) {
        let Some(panels) = self.panels else { return };
        let shift = input.is_key_down(Key::LeftShift) || input.is_key_down(Key::RightShift);
        let Some(id) = super::node_mut::<ConsolePanel>(ctx.tree(), panels.console).map(|p| p.input)
        else {
            return;
        };
        let asked = ctx.tree().get_as_mut::<ConsoleInput>(id).and_then(|i| {
            i.shift = shift;
            i.asked.take()
        });
        let Some(before) = asked else { return };
        let canvas = super::game_canvas(self.viewport, &self.layout);
        let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
        let found = self.complete_console(&before, &mut rendering);
        if let Some(i) = ctx.tree().get_as_mut::<ConsoleInput>(id) {
            i.complete(&before, &found);
        }
        match found.matches.len() {
            0 => self.status = "Tab: nothing to complete there".into(),
            1 => {}
            _ => self.console.choices(&found.matches),
        }
    }

    /// Escape in the console with lines waiting: drop them, keep the
    /// keys. `false` when none waited.
    pub(super) fn drop_console_lines(&mut self, tree: &mut NodeTree) -> bool {
        let Some(panels) = self.panels else {
            return false;
        };
        let input = super::node_mut::<ConsolePanel>(tree, panels.console).map(|p| p.input);
        let dropped = input
            .and_then(|id| tree.get_as_mut::<ConsoleInput>(id))
            .is_some_and(ConsoleInput::drop_pending);
        if dropped {
            self.status = "Dropped the unfinished lines".into();
        }
        dropped
    }

    /// Escape in the console: the keys go back to the editor, or the game.
    pub(super) fn blur_console(&mut self, ctx: &mut NodeContext) {
        self.focus_console(ctx, false);
        if self.play.is_some() {
            self.status = "The keys are the game's again — F5 or Escape to stop".into();
        }
    }

    pub(super) fn console_command(&mut self, command: EditorCommand, ctx: &mut NodeContext) {
        use EditorCommand as C;
        match command {
            C::ToggleConsole if self.console_shown() => {
                self.show_console = false;
                self.focus_console(ctx, false);
            }
            C::ToggleConsole => {
                self.show_console = true;
                self.show_output = false;
                self.show_shell = false;
                self.show_profiler = false;
                self.focus_console(ctx, true);
            }
            C::ClearConsole => self.console.lines.clear(),
            C::ConsoleRun(line) => {
                let canvas = super::game_canvas(self.viewport, &self.layout);
                let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
                self.run_console(&line, &mut rendering);
            }
            _ => {}
        }
    }

    /// Run one console line (D2, ADR-098) and note it in the Console tab:
    /// in the running game while playing, else on the open scene with
    /// the `editor` table (each call one undo step). What a tool driving
    /// the editor calls too (D6).
    pub fn run_console(
        &mut self,
        line: &str,
        rendering: &mut dyn ember_servers::RenderingServer,
    ) -> ember_scene::ConsoleReply {
        let line = line.trim();
        let playing = self.play.is_some();
        let reply = match self.play.as_mut() {
            Some(play) => {
                let reply = play.console(line, rendering, self.doc.classes());
                let lines = play.take_output();
                if lines
                    .iter()
                    .any(|l| matches!(l, crate::play::OutputLine::Error(_)))
                {
                    self.status = "The console's line made a script error: see Output".into();
                }
                self.output.extend(lines);
                reply
            }
            None => self.console_on_scene(line, rendering),
        };
        self.console.record(line, playing, &reply);
        reply
    }

    /// A console line on the open scene: the document is lent to the
    /// console's workspace for it, and taken back (or the scene a line
    /// opened).
    fn console_on_scene(
        &mut self,
        line: &str,
        rendering: &mut dyn ember_servers::RenderingServer,
    ) -> ember_scene::ConsoleReply {
        let Some(dir) = self.files_root() else {
            return ember_scene::ConsoleReply::failed(
                "the console edits a game's scenes: open a game folder (File > Open Game…)",
            );
        };
        let dir = crate::project::project_dir(&dir).unwrap_or(dir);
        self.doc.end_stroke();
        let classes = self.doc.shared_classes();
        let scene = self.doc.path().and_then(|p| crate::scene_rel_path(&dir, p));
        let from = self.doc.path().map(std::path::Path::to_path_buf);
        let doc = std::mem::replace(&mut self.doc, crate::console::stand_in(classes.clone()));
        let run = crate::console::run_on_document(&dir, classes, doc, scene, line);
        self.doc = run.doc;
        if run.replaced {
            self.selected = None;
            self.also.clear();
            self.placing = None;
            self.hover = None;
            self.last_cell = None;
            self.swap_scene_view(from);
            self.status = format!(
                "Opened {}",
                self.doc
                    .path()
                    .and_then(|p| p.file_name())
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            );
        }
        let mut servers = ember_scene::Servers {
            rendering,
            audio: &mut self.preview_audio,
            physics: &mut self.preview_physics,
            input: &self.preview_input,
            assets: None,
            scripts: None,
        };
        self.doc.ready(&mut servers);
        if self.selected.is_some_and(|s| !self.doc.is_live(s)) {
            self.selected = None;
        }
        self.also.retain(|&n| self.doc.is_live(n));
        self.outline_stale = true;
        self.inspector_stale = true;
        self.files_stale = true;
        self.scenes = self
            .scene_root
            .as_deref()
            .map(crate::list_scenes)
            .unwrap_or_default();
        run.reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_and_down_go_through_the_history_and_back_to_the_typing() {
        let mut i = ConsoleInput::new();
        i.history = vec!["a = 1".into(), "a + 1".into()];
        i.set_text("pri");
        i.on_key_press(Key::Up);
        assert_eq!(i.text(), "a + 1");
        i.on_key_press(Key::Up);
        assert_eq!(i.text(), "a = 1");
        i.on_key_press(Key::Up);
        assert_eq!(i.text(), "a = 1", "the oldest stays");
        i.on_key_press(Key::Down);
        assert_eq!(i.text(), "a + 1");
        i.on_key_press(Key::Down);
        assert_eq!(i.text(), "pri", "back to what was typed");
        i.on_key_press(Key::Down);
        assert_eq!(i.text(), "pri");
    }

    #[test]
    fn enter_clears_the_line_and_queues_it() {
        let mut i = ConsoleInput::new();
        for c in "1+1".chars() {
            i.on_text_input(c);
        }
        let before = i.base().queued_signals();
        i.on_key_press(Key::Enter);
        assert_eq!(i.text(), "");
        assert_eq!(i.base().queued_signals(), before + 1);
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::wrap;

    #[test]
    fn short_lines_stay_whole_and_long_ones_wrap_at_spaces() {
        assert_eq!(wrap("  a b", 0), vec!["  a b"]);
        assert_eq!(wrap("  a b", 10), vec!["  a b"]);
        let rows = wrap("  one two three four five", 12);
        assert_eq!(rows, vec!["  one two", "  three", "  four five"]);
        assert!(rows.iter().all(|r| r.chars().count() <= 12));
    }

    #[test]
    fn a_word_longer_than_a_row_is_cut() {
        let rows = wrap("abcdefghijklmnop", 6);
        assert_eq!(rows, vec!["abcdef", "ghijkl", "mnop"]);
    }
}
