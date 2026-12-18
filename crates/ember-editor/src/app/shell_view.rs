//! The Shell panel (D1, ADR-096): the user's own shell over the bottom
//! of the preview, a tab beside Output.
//!
//! ```text
//!  [Output] [Shell] │ [1 zsh ×] [2 zsh ×] [+]                     [×]
//!  ~/games/butterpaws $ ls
//!  game.eproject  scenes  scripts  sprites
//!  ~/games/butterpaws $ █
//! ```
//!
//! The terminals are held by `EditorApp` (`crate::shell`); this panel
//! shows the current one's [`Screen`] in a [`TerminalView`] and turns
//! clicks into `CommandRequested`. Keys, the wheel and drags are read by
//! `EditorApp` while the view has focus.

use std::sync::Mutex;

use super::atlas::editor_control;
use super::style::{self, ROW_H};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, is_shown, pin_panel, set_label, set_visible,
};
use crate::shell::{Screen, Size, default_rgb};
use ember_core::Color;
use ember_core::math::Rect;
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_servers::FontId;
use ember_ui::prelude::*;
use glam::Vec2;

/// The strip's height (taller than Output's: a shell wants rows).
pub const SHELL_H: f32 = 300.0;
/// The terminal's text size.
pub const SHELL_FONT_SIZE: f32 = 13.0;
/// Space around the grid.
const PAD: f32 = 6.0;

/// The strip's area, over the bottom of the preview.
pub fn shell_rect(layout: &EditorLayout) -> Rect {
    let preview = layout.preview();
    let h = SHELL_H.min(preview.h * 0.7);
    Rect::new(preview.x, preview.y + preview.h - h, preview.w, h)
}

/// The tab row: each shell's title, and which one is shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShellTabs {
    pub titles: Vec<String>,
    pub current: usize,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorShell"]
pub struct ShellPanel {
    pub name: String,
    pub panel: NodeId,
    pub to_output: NodeId,
    pub to_console: NodeId,
    pub to_profiler: NodeId,
    pub tab_row: NodeId,
    pub add_tab: NodeId,
    pub note: NodeId,
    pub hide: NodeId,
    pub view: NodeId,
    /// Each tab's button and its ×.
    pub tabs: Vec<(NodeId, NodeId)>,
    entries: Vec<NodeId>,
    shown: ShellTabs,
}

impl ShellPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(style::palette().chrome)
                .with_border(1.0, Some(style::palette().line))
                .with_padding(Margins::new(6.0, 4.0, 6.0, 6.0)),
        );
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(2.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = add(tree, column, HBox::new().with_spacing(4.0));
        let tabs = bottom_tabs(tree, head, StripTab::Shell);
        style::separator(tree, head, true);
        let tab_row = add(tree, head, HBox::new().with_spacing(2.0));
        let add_tab = add(
            tree,
            head,
            Button::new("+")
                .flat()
                .with_min_size(Vec2::new(24.0, ROW_H)),
        );
        let note = add(
            tree,
            head,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim)
                .with_min_size(Vec2::new(0.0, ROW_H))
                .expanding(),
        );
        let hide = add(
            tree,
            head,
            Button::new("×")
                .flat()
                .with_min_size(Vec2::new(24.0, ROW_H)),
        );
        let view = add(tree, column, TerminalView::new().expanding());
        set_visible(tree, panel, false);
        let out = Self {
            name: "Shell".into(),
            panel,
            to_output: tabs.output,
            to_console: tabs.console,
            to_profiler: tabs.profiler,
            tab_row,
            add_tab,
            note,
            hide,
            view,
            tabs: Vec::new(),
            entries: Vec::new(),
            shown: ShellTabs::default(),
        };
        out.place(tree, layout);
        out
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, shell_rect(layout), layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.panel)
    }

    /// Show or hide the strip; rebuild the tab row when the shells or
    /// their titles changed; the view shows `screen`.
    pub fn sync(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        tabs: &ShellTabs,
        note: &str,
        screen: Option<Screen>,
        font: Option<FontId>,
    ) {
        set_visible(ctx.tree(), self.panel, open);
        set_label(ctx.tree(), self.note, note);
        if let Some(v) = ctx.tree().get_as_mut::<TerminalView>(self.view) {
            v.screen = screen;
            v.font = font;
        }
        if *tabs == self.shown {
            return;
        }
        for &e in &self.entries {
            ctx.despawn(e);
        }
        self.entries.clear();
        self.tabs.clear();
        for (i, title) in tabs.titles.iter().enumerate() {
            let entry = ctx.spawn_child(self.tab_row, HBox::new());
            let tab = ctx.spawn_child(
                entry,
                Button::new(title.clone())
                    .with_style(ButtonStyle::Tab)
                    .with_selected(i == tabs.current)
                    .with_min_size(Vec2::new(0.0, ROW_H)),
            );
            let close = ctx.spawn_child(
                entry,
                Button::new("×")
                    .flat()
                    .with_min_size(Vec2::new(20.0, ROW_H)),
            );
            self.entries.push(entry);
            self.tabs.push((tab, close));
        }
        self.shown = tabs.clone();
    }

    /// The command a click on `button` asks for, if it is ours.
    pub fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use EditorCommand as C;
        if let Some(i) = self.tabs.iter().position(|(t, _)| *t == button) {
            return Some(C::ShellTab(i));
        }
        if let Some(i) = self.tabs.iter().position(|(_, c)| *c == button) {
            return Some(C::CloseShell(i));
        }
        [
            (self.to_output, C::ShowOutput),
            (self.to_console, C::ToggleConsole),
            (self.to_profiler, C::ToggleProfiler),
            (self.add_tab, C::NewShell),
            (self.hide, C::ToggleShell),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

/// A tab of the bottom strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripTab {
    Output,
    Shell,
    Console,
    Profiler,
}

/// The strip's tab buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripTabs {
    pub output: NodeId,
    pub shell: NodeId,
    pub console: NodeId,
    pub profiler: NodeId,
}

/// The strip's tabs, Output, Shell, Console (D2) and Profiler (D3), at the head of
/// each of its panels, `shown` selected.
pub fn bottom_tabs(tree: &mut NodeTree, head: NodeId, shown: StripTab) -> StripTabs {
    let tab = |text: &str, selected: bool| {
        Button::new(text)
            .with_style(ButtonStyle::Tab)
            .with_selected(selected)
            .with_min_size(Vec2::new(0.0, ROW_H))
    };
    StripTabs {
        output: add(tree, head, tab("Output", shown == StripTab::Output)),
        shell: add(tree, head, tab("Shell", shown == StripTab::Shell)),
        console: add(tree, head, tab("Console", shown == StripTab::Console)),
        profiler: add(tree, head, tab("Profiler", shown == StripTab::Profiler)),
    }
}

impl ember_scene::Node for ShellPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<ShellPanel>(me)
                .and_then(|p| p.on_click(ev.button));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
    }
}

/// A grid's cell size and where it starts, measured as it is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Metrics {
    pub cell: Vec2,
    pub origin: Vec2,
    /// The room for cells.
    pub area: Vec2,
}

impl Metrics {
    /// How many cells fit.
    pub fn grid(&self) -> Option<Size> {
        if self.cell.x <= 0.0 || self.cell.y <= 0.0 {
            return None;
        }
        Some(Size {
            cols: (self.area.x / self.cell.x).floor().max(2.0) as usize,
            rows: (self.area.y / self.cell.y).floor().max(1.0) as usize,
        })
    }

    /// The cell under `pos`, held inside the grid.
    pub fn cell_at(&self, pos: Vec2) -> Option<(usize, usize)> {
        let size = self.grid()?;
        let at = (pos - self.origin) / self.cell;
        let col = (at.x.max(0.0) as usize).min(size.cols - 1);
        let row = (at.y.max(0.0) as usize).min(size.rows - 1);
        Some((col, row))
    }
}

/// Draws a terminal's [`Screen`] in a monospace font. Focusable, and
/// takes every key while focused.
pub struct TerminalView {
    name: String,
    base: ControlBase,
    pub screen: Option<Screen>,
    pub font: Option<FontId>,
    metrics: Mutex<Metrics>,
}

impl TerminalView {
    pub fn new() -> Self {
        Self {
            name: "TerminalView".into(),
            base: ControlBase::new(),
            screen: None,
            font: None,
            metrics: Mutex::new(Metrics::default()),
        }
    }

    /// The cell size and grid area of the last frame drawn.
    pub fn metrics(&self) -> Metrics {
        *self.metrics.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for TerminalView {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(TerminalView, "EditorTerminalView");

fn rgb(i: usize) -> Color {
    let c = default_rgb(i);
    Color::new(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        1.0,
    )
}

impl Control for TerminalView {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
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

    fn draw_control(&self, ui: &mut UiDrawContext) {
        use alacritty_terminal::vte::ansi::NamedColor;
        let rect = self.rect();
        let background = rgb(NamedColor::Background as usize);
        let focused = ui.is_focused();
        ui.draw_background(rect, background);
        ui.draw_border(
            rect,
            1.0,
            if focused {
                style::accent_alpha(0.5)
            } else {
                style::palette().line
            },
        );
        let Some(font) = self.font else { return };
        let size = SHELL_FONT_SIZE;
        // The average advance of many glyphs: what a run of text takes.
        let probe = "0".repeat(64);
        let width = ui.render().measure_text_with_font(font, &probe, size).width / 64.0;
        let line = ui.render().measure_text_with_font(font, "Mgy|", size);
        let cell = Vec2::new(width, (size * 1.3).round());
        let baseline = ((cell.y - line.height) / 2.0 + line.offset_y).round();
        let origin = Vec2::new(rect.x + PAD, rect.y + PAD);
        let metrics = Metrics {
            cell,
            origin,
            area: Vec2::new(rect.w - 2.0 * PAD, rect.h - 2.0 * PAD),
        };
        *self.metrics.lock().unwrap_or_else(|e| e.into_inner()) = metrics;
        let Some(screen) = &self.screen else { return };
        ui.push_clip(rect);
        let cols = screen.size.cols;
        // The accent, faint enough for any text colour over it.
        let selection = style::accent_alpha(0.35);
        for row in 0..screen.size.rows {
            let y = origin.y + row as f32 * cell.y;
            let cells = &screen.cells[row * cols..(row + 1) * cols];
            // Backgrounds, in runs of one colour.
            let mut col = 0;
            while col < cols {
                let (bg, sel) = (cells[col].bg, cells[col].selected);
                let start = col;
                while col < cols && cells[col].bg == bg && cells[col].selected == sel {
                    col += 1;
                }
                let r = Rect::new(
                    origin.x + start as f32 * cell.x,
                    y,
                    (col - start) as f32 * cell.x,
                    cell.y,
                );
                if bg != background {
                    ui.draw_background(r, bg);
                }
                if sel {
                    ui.draw_background(r, selection);
                }
            }
            // Text, in runs of one colour (spaces cut at both ends).
            let mut col = 0;
            while col < cols {
                let fg = cells[col].fg;
                let start = col;
                let mut text = String::new();
                while col < cols && cells[col].fg == fg {
                    text.push(cells[col].c);
                    col += 1;
                }
                let lead = text.len() - text.trim_start_matches(' ').len();
                let text = text.trim();
                if !text.is_empty() {
                    let x = origin.x + (start + lead) as f32 * cell.x;
                    ui.render().draw_text_with_font(
                        font,
                        text,
                        Vec2::new(x, y + baseline),
                        size,
                        fg,
                    );
                }
            }
            for (c, cl) in cells.iter().enumerate() {
                if cl.underline {
                    let x = origin.x + c as f32 * cell.x;
                    ui.draw_background(Rect::new(x, y + cell.y - 2.0, cell.x, 1.0), cl.fg);
                }
            }
        }
        if let Some((col, row)) = screen.cursor
            && screen.scrolled == 0
        {
            let r = Rect::new(
                origin.x + col as f32 * cell.x,
                origin.y + row as f32 * cell.y,
                cell.x,
                cell.y,
            );
            let color = rgb(NamedColor::Cursor as usize);
            if focused {
                ui.draw_background(r, color);
                if let Some(c) = screen.cell(col, row).filter(|c| c.c != ' ') {
                    let mut buf = [0u8; 4];
                    ui.render().draw_text_with_font(
                        font,
                        c.c.encode_utf8(&mut buf),
                        Vec2::new(r.x, r.y + baseline),
                        size,
                        background,
                    );
                }
            } else {
                ui.draw_border(r, 1.0, color);
            }
        }
        if screen.scrolled > 0 {
            let text = format!("↑ {} lines back", screen.scrolled);
            let theme = ui.theme().clone();
            let w = ui.render().measure_text(&text, theme.font_size_small).width;
            ui.draw_background(
                Rect::new(rect.x + rect.w - w - 18.0, rect.y + 4.0, w + 12.0, 18.0),
                style::palette().chrome,
            );
            ui.draw_text(
                &text,
                Vec2::new(rect.x + rect.w - w - 12.0, rect.y + 17.0),
                theme.font_size_small,
                theme.text_dim,
            );
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(TerminalView);

/// A shell open in a tab.
pub struct OpenShell {
    pub shell: crate::shell::Shell,
    /// Its number in the tab row (1, 2, …; not reused while open).
    pub number: usize,
    /// The program's name (`zsh`), until it sets a title.
    pub program: String,
}

impl OpenShell {
    /// `1 zsh`: the number and the program's name. (The title a shell
    /// sets is the running command or `user@host:path`: not kept.)
    pub fn tab_title(&self) -> String {
        format!("{} {}", self.number, self.program)
    }
}

/// How long a key is held before the shell repeats it, then how often.
const REPEAT_DELAY: f32 = 0.45;
const REPEAT_EVERY: f32 = 0.035;
/// Lines per wheel step.
const WHEEL_LINES: f32 = 3.0;

impl super::EditorApp {
    /// The shell strip is on screen.
    pub fn shell_shown(&self) -> bool {
        self.show_shell
            && !self.show_output
            && !self.show_console
            && !self.show_profiler
            && !self.shells.is_empty()
    }

    /// The folder a new shell opens in: the game's.
    fn shell_folder(&self) -> std::path::PathBuf {
        self.project
            .as_ref()
            .map(|(dir, _)| dir.clone())
            .or_else(|| self.scene_root.clone())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    }

    /// Starts a shell in a new tab, in front.
    fn open_shell(&mut self) {
        let dir = self.shell_folder();
        match crate::shell::Shell::spawn(&dir, Size { cols: 80, rows: 16 }) {
            Ok(shell) => {
                self.shell_count += 1;
                self.shells.push(OpenShell {
                    shell,
                    number: self.shell_count,
                    program: default_program(),
                });
                self.shell_current = self.shells.len() - 1;
                self.shell_note.clear();
            }
            Err(e) => {
                self.shell_note = format!("Cannot start a shell: {e}");
                self.status = self.shell_note.clone();
            }
        }
    }

    pub(super) fn shell_command(&mut self, command: EditorCommand, ctx: &mut NodeContext) {
        use EditorCommand as C;
        match command {
            C::ToggleShell if self.shell_shown() => {
                self.show_shell = false;
                return;
            }
            C::ToggleShell => {
                self.show_shell = true;
                self.show_output = false;
                self.show_console = false;
                self.show_profiler = false;
                if self.shells.is_empty() {
                    self.open_shell();
                }
            }
            C::ShowOutput => {
                self.show_output = true;
                return;
            }
            C::NewShell => self.open_shell(),
            C::ShellTab(i) if i < self.shells.len() => self.shell_current = i,
            C::CloseShell(i) if i < self.shells.len() => {
                self.shells.remove(i);
                self.shell_current = self.shell_current.min(self.shells.len().saturating_sub(1));
            }
            _ => return,
        }
        self.shell_repeat = None;
        self.shell_selecting = false;
        self.focus_shell(ctx);
    }

    /// Typing goes to the shell shown.
    fn focus_shell(&self, ctx: &mut NodeContext) {
        let Some(panels) = self.panels else { return };
        let tree = ctx.tree();
        let view = super::node_mut::<ShellPanel>(tree, panels.shell).map(|p| p.view);
        if self.shell_shown()
            && let Some(view) = view
            && let Some(root) = super::node_mut::<UiRoot>(tree, panels.ui_root)
        {
            root.request_focus(Some(view));
        }
    }

    /// The terminal view has focus (its keys are the shell's).
    pub(super) fn shell_focused(&self, tree: &mut NodeTree) -> bool {
        let Some(panels) = self.panels else {
            return false;
        };
        if !self.shell_shown() {
            return false;
        }
        let view = super::node_mut::<ShellPanel>(tree, panels.shell).map(|p| p.view);
        let focused = super::node_mut::<UiRoot>(tree, panels.ui_root).and_then(|r| r.focused());
        view.is_some() && view == focused
    }

    /// Every frame, playing or not: takes what the shells said and drops
    /// the ones that ended.
    pub(super) fn poll_shells(&mut self) {
        for s in &mut self.shells {
            s.shell.poll();
        }
        let before = self.shells.len();
        self.shells.retain(|s| !s.shell.exited);
        if self.shells.len() != before {
            self.shell_current = self.shell_current.min(self.shells.len().saturating_sub(1));
            if self.shells.is_empty() {
                self.show_shell = false;
                self.status = "The shell ended".into();
            }
        }
    }

    /// The shown shell's frame: its size follows the panel, the wheel
    /// scrolls it, a drag selects, and while `focused` the keys, typed
    /// text and pastes go to it.
    pub(super) fn shell_frame(
        &mut self,
        dt: f32,
        input: &ember_input::Input,
        ctx: &mut NodeContext,
        focused: bool,
    ) {
        use ember_input::Key;
        if !self.shell_shown() {
            self.shell_repeat = None;
            self.shell_selecting = false;
            return;
        }
        let Some(panels) = self.panels else { return };
        if self.shell_font.is_none() {
            self.shell_font = crate::font::create_mono_font(ctx.render());
        }
        let view = super::node_mut::<ShellPanel>(ctx.tree(), panels.shell).map(|p| p.view);
        let Some((metrics, rect)) = view
            .and_then(|v| ctx.tree().get_as::<TerminalView>(v))
            .map(|v| (v.metrics(), v.rect()))
        else {
            return;
        };
        let Some(open) = self.shells.get_mut(self.shell_current) else {
            return;
        };
        let shell = &mut open.shell;
        if let Some(size) = metrics.grid() {
            shell.resize(size);
        }
        let over = rect.contains(input.mouse_pos);
        if over && input.mouse_wheel.y != 0.0 {
            self.shell_wheel += input.mouse_wheel.y * WHEEL_LINES;
            let lines = self.shell_wheel.trunc();
            self.shell_wheel -= lines;
            shell.scroll(lines as i32);
        }
        if over
            && input.mouse_left_pressed
            && let Some((col, row)) = metrics.cell_at(input.mouse_pos)
        {
            shell.select_from(col, row);
            self.shell_selecting = true;
        } else if self.shell_selecting
            && input.mouse_left_down
            && let Some((col, row)) = metrics.cell_at(input.mouse_pos)
        {
            shell.select_to(col, row);
        }
        if !input.mouse_left_down {
            self.shell_selecting = false;
        }
        if !focused {
            self.shell_repeat = None;
            return;
        }
        // A quick Ctrl+C can press and let go of Ctrl inside one frame
        // (as Cmd+V, ADR-093), so "held" is down, pressed or released.
        let down = |keys: &[Key]| {
            keys.iter().any(|&k| {
                input.is_key_down(k) || input.is_key_pressed(k) || input.is_key_released(k)
            })
        };
        let ctrl = down(&[Key::LeftControl, Key::RightControl]);
        let command = down(&[Key::LeftSuper, Key::RightSuper]);
        let shift = down(&[Key::LeftShift, Key::RightShift]);
        let mods = crate::shell::Mods { shift, ctrl };
        let pressed = |k| input.is_key_pressed(k);
        // Copy: Cmd+C on macOS; elsewhere Ctrl+Shift+C, or Ctrl+C while
        // text is selected (Ctrl+C alone interrupts).
        let selected = shell.selected_text();
        let copy = if cfg!(target_os = "macos") {
            command && pressed(Key::C)
        } else {
            ctrl && pressed(Key::C) && (shift || selected.is_some())
        };
        if copy {
            if let Some(text) = selected {
                ctx.copy_text(text);
                shell.clear_selection();
                self.status = "Copied from the shell".into();
            }
            return;
        }
        if let Some(text) = &input.pasted {
            shell.paste(text);
        }
        if !command {
            let typed: String = input
                .chars_typed
                .iter()
                .filter(|c| !c.is_control())
                .collect();
            if !typed.is_empty() {
                shell.write(typed.as_bytes());
            }
            // Ctrl+letter as the layout made it (AZERTY's Ctrl+A is ^A).
            let controls: String = input.ctrl_chars.iter().collect();
            shell.write(controls.as_bytes());
        }
        let layout_ctrl = !input.ctrl_chars.is_empty();
        let app_cursor = shell.app_cursor();
        for &key in &input.keys_pressed {
            if command
                || (input.pasted.is_some() && key == Key::V)
                || (layout_ctrl && crate::shell::is_letter(key))
            {
                continue;
            }
            if let Some(bytes) = crate::shell::key_bytes(key, mods, app_cursor) {
                shell.write(&bytes);
                self.shell_repeat = crate::shell::repeats(key).then_some((key, 0.0));
            }
        }
        // The shell's own key repeat (the window sends a held key once).
        if let Some((key, held)) = &mut self.shell_repeat {
            if input.is_key_down(*key) && !input.is_key_pressed(*key) {
                *held += dt;
                while *held > REPEAT_DELAY {
                    if let Some(bytes) = crate::shell::key_bytes(*key, mods, app_cursor) {
                        shell.write(&bytes);
                    }
                    *held -= REPEAT_EVERY;
                }
            } else if !input.is_key_down(*key) {
                self.shell_repeat = None;
            }
        }
    }
}

/// The shell's name for the first tab: `$SHELL`'s file name.
fn default_program() -> String {
    std::env::var("SHELL")
        .ok()
        .and_then(|s| s.rsplit('/').next().map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell".into()
            } else {
                "sh".into()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_what_fits_and_a_point_finds_its_cell() {
        let m = Metrics {
            cell: Vec2::new(8.0, 16.0),
            origin: Vec2::new(10.0, 20.0),
            area: Vec2::new(805.0, 330.0),
        };
        assert_eq!(
            m.grid(),
            Some(Size {
                cols: 100,
                rows: 20
            })
        );
        assert_eq!(m.cell_at(Vec2::new(10.0, 20.0)), Some((0, 0)));
        assert_eq!(m.cell_at(Vec2::new(27.0, 37.0)), Some((2, 1)));
        // Outside the grid: held to its edge.
        assert_eq!(m.cell_at(Vec2::new(5000.0, 5000.0)), Some((99, 19)));
        assert_eq!(Metrics::default().grid(), None);
    }
}
