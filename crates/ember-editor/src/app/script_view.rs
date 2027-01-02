//! The script view (v0.3 E5, ADR-075): Luau files edited in the
//! editor, over the preview area, behind the toolbar's Script tab.
//!
//! Since v0.5 (ADR-130) it also holds a game's notes and pictures, each
//! in a tab of the same row: a `.md` note reads rendered (headings,
//! lists, tables, callouts, its pictures; a link opens the note or file
//! it names), Edit shows its text to change and save, Read renders it
//! again; a `.png` shows fitted, the wheel zooms in whole steps, a drag
//! pans, a double click toggles its true size.
//!
//! ```text
//!  [forge.luau] ×  [door.luau •] ×              Reload  Open outside
//!  scripts / forge.luau / crackle  (1 problem) [Find in file] Next Save
//!  47    self.label.call()
//!  ×  47  attempt to index nil with "call"                     Show
//! ```
//!
//! One tab per open file (an unsaved one reads `name •`, × closes it),
//! Reload and "Open outside" (the system's editor for `.luau`); under
//! them the file's place with the function the caret is in, how many
//! problems it has, a Find field and Save; the code in a [`TextEdit`];
//! then a strip for each of the first problems, its line underlined in
//! the code: a click on one shows that line. The files
//! themselves are held by `EditorApp` (`scripts`); this panel shows
//! them and turns clicks into `CommandRequested`.

use super::atlas::editor_control;
use super::atoms::{self, text_sized};
use super::help_view::{LinkPressed, PageView};
use super::image_view::{PixelImage, zoom_text};
use super::molecules::cut;
use super::style::{self, CONTROL_H, Tone, space};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, is_shown, node_mut, pin_panel, set_label,
    set_visible,
};
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeName, NodeTree};
use ember_ui::prelude::*;
use ember_ui::widgets::CodeLook;
use glam::Vec2;

/// The bars over the code, and a problem's strip under it.
const TABS_H: f32 = 32.0;
const PATH_H: f32 = 34.0;
const PROBLEM_H: f32 = 30.0;
/// A tab's ×.
const CLOSE: f32 = 18.0;
/// The path and the chip counting problems: found again by these names.
const PATH: &str = "ScriptPath";
const PROBLEMS: &str = "ScriptProblems";

/// The code's colours in the theme.
pub(super) fn code_look() -> CodeLook {
    let p = style::palette();
    let mut look = CodeLook::default();
    look.keyword = p.kind_motion;
    look.string = p.success;
    look.number = p.kind_visual;
    look.call = p.tone(Tone::Info).ink;
    look.comment = p.text_muted;
    look.error = p.error;
    look.warning = p.warning;
    look.stopped = p.tone(Tone::Held).tint;
    look.current = p.chrome;
    look.popup = p.raised;
    look.popup_line = p.line;
    look.picked = p.selection;
    look
}

/// The function around line `caret` of a script: the last one a line
/// starts before its `end`.
pub fn function_at(lines: &[String], caret: usize) -> Option<&str> {
    for (i, line) in lines.iter().enumerate().take(caret + 1).rev() {
        if i < caret && line.trim_end() == "end" {
            return None;
        }
        let rest = line.strip_prefix("local ").unwrap_or(line);
        if let Some(rest) = rest.strip_prefix("function ") {
            return rest.split('(').next().map(str::trim);
        }
    }
    None
}

/// A tab's text: the file name, `•` while unsaved.
pub fn tab_text(path: &str, dirty: bool) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if dirty {
        format!("{name} •")
    } else {
        name.to_string()
    }
}

/// The widest a note's column reads (about 90 letters).
pub const NOTE_MAX_W: f32 = 760.0;

/// How the shown file is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DocView {
    /// Its text in the code editor (a script, a shader).
    #[default]
    Code,
    /// A note, rendered.
    Note,
    /// A note's text, to change.
    NoteText,
    /// A picture.
    Picture,
}

impl DocView {
    /// How `path` opens: a note rendered, a picture, else as code.
    pub fn of(path: &str, text: bool) -> Self {
        match crate::files::FileKind::of_name(path) {
            Some(crate::files::FileKind::Note) if text => Self::NoteText,
            Some(crate::files::FileKind::Note) => Self::Note,
            Some(crate::files::FileKind::Image) => Self::Picture,
            _ => Self::Code,
        }
    }
}

/// What the tab row shows: `(path, unsaved)` per open file, and the
/// current one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tabs {
    pub files: Vec<(String, bool)>,
    pub current: usize,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorScriptPanel"]
pub struct ScriptPanel {
    pub name: String,
    pub panel: NodeId,
    /// The row of file tabs, rebuilt when the open files change.
    pub tab_row: NodeId,
    /// `(tab button, close button)` per open file.
    pub tabs: Vec<(NodeId, NodeId)>,
    /// What each tab entry was spawned as.
    pub entries: Vec<NodeId>,
    pub find: NodeId,
    pub find_next: NodeId,
    pub save: NodeId,
    pub reload: NodeId,
    pub external: NodeId,
    pub editor: NodeId,
    pub error: NodeId,
    /// Edit (a note's text) or Read (rendered again).
    pub mode: NodeId,
    /// A picture's zoom: out, the zoom in words, in, fitted.
    pub zoom_out: NodeId,
    pub zoom_label: NodeId,
    pub zoom_in: NodeId,
    pub zoom_fit: NodeId,
    /// A note rendered: its scroll, its column, its page.
    pub note_scroll: NodeId,
    pub note_column: NodeId,
    pub note: NodeId,
    /// A picture: its ground and the picture.
    pub picture_box: NodeId,
    pub picture: NodeId,
    /// The tabs as last shown.
    pub shown: Tabs,
    pub view: DocView,
}

impl ScriptPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(style::palette().chrome)
                .with_border(1.0, Some(style::palette().line))
                .with_padding(Margins::all(1.0)),
        );
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(0.0)
                .collapsing_hidden()
                .with_anchors(Anchors::FULL_RECT),
        );
        let bar_row = |tree: &mut NodeTree, h: f32| {
            let row = HBox::new()
                .with_spacing(space::XS)
                .with_padding(space::xy(space::SM, space::XXS))
                .with_min_size(Vec2::new(0.0, h))
                .collapsing_hidden();
            let row = add(tree, column, row);
            style::separator(tree, column, false);
            row
        };
        let bar = bar_row(tree, TABS_H);
        let tab_row = add(tree, bar, HBox::new().with_spacing(space::XXS).expanding());
        let path_row = bar_row(tree, PATH_H);
        let mut path = PathBar::new().expanding();
        path.set_name(PATH.into());
        add(tree, path_row, path);
        let mut count = atoms::Chip::new("", Tone::Error)
            .with_tooltip("They are listed under the code")
            .hidden();
        count.set_name(PROBLEMS.into());
        add(tree, path_row, count);
        let find = add(
            tree,
            path_row,
            TextInput::new()
                .with_placeholder("Find in file")
                .with_min_size(Vec2::new(120.0, CONTROL_H)),
        );
        let small = |text: &str| {
            Button::new(text)
                .flat()
                .with_padding(Vec2::new(space::SM, 0.0))
                .with_min_size(Vec2::new(0.0, CONTROL_H))
        };
        let find_next = add(tree, path_row, small("Next"));
        let zoom_out = add(tree, path_row, small("−").with_tooltip("Zoom out"));
        let zoom_label = add(
            tree,
            path_row,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_font(FontRole::Mono)
                .with_color(style::palette().text_secondary)
                .with_align(Alignment::Center)
                .with_min_size(Vec2::new(44.0, CONTROL_H)),
        );
        let zoom_in = add(tree, path_row, small("+").with_tooltip("Zoom in"));
        let zoom_fit = add(
            tree,
            path_row,
            small("Fit").with_tooltip("Show it whole (double-click: its true size)"),
        );
        let mode = add(
            tree,
            path_row,
            small("Edit").with_tooltip("Edit the note's text (Read shows it rendered)"),
        );
        let save = add(
            tree,
            path_row,
            Button::new("Save")
                .with_padding(Vec2::new(space::MD, 0.0))
                .with_min_size(Vec2::new(0.0, CONTROL_H))
                .with_tooltip(format!("Save the file ({})", style::command_key("S"))),
        );
        let reload = add(tree, bar, small("Reload"));
        let external = add(tree, bar, small("Open outside"));
        let editor = add(
            tree,
            column,
            TextEdit::new()
                .with_font(FontRole::Mono)
                .with_look(code_look())
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        // A note, rendered, in a column of reading width.
        let note_scroll = add(
            tree,
            column,
            ScrollContainer::new()
                .overlay_bar()
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        let note_column = add(
            tree,
            note_scroll,
            VBox::new().with_padding(Margins::new(space::XL, space::LG, space::XL, space::XXL)),
        );
        let note = add(tree, note_column, PageView::new());
        // A picture on the scene view's ground.
        let picture_box = add(
            tree,
            column,
            Panel::new()
                .with_background(style::palette().scene_view)
                .with_border(1.0, Some(style::palette().line))
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        let picture = add(
            tree,
            picture_box,
            PixelImage::new()
                .with_pad(space::LG)
                .interactive()
                .with_anchors(Anchors::FULL_RECT),
        );
        let error = add(tree, column, ProblemRow::new());
        set_visible(tree, panel, false);
        let view = Self {
            name: "ScriptPanel".into(),
            panel,
            tab_row,
            tabs: Vec::new(),
            entries: Vec::new(),
            find,
            find_next,
            save,
            reload,
            external,
            editor,
            error,
            mode,
            zoom_out,
            zoom_label,
            zoom_in,
            zoom_fit,
            note_scroll,
            note_column,
            note,
            picture_box,
            picture,
            shown: Tabs::default(),
            view: DocView::Code,
        };
        view.show_parts(tree, DocView::Code);
        view.place(tree, layout);
        view
    }

    /// Cover the preview.
    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, layout.preview(), layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.panel)
    }

    /// Show the parts `view` uses (the code editor, the rendered note
    /// or the picture) and the bar's buttons it has.
    pub fn show_parts(&self, tree: &mut NodeTree, view: DocView) {
        let text = matches!(view, DocView::Code | DocView::NoteText);
        let picture = view == DocView::Picture;
        let note = matches!(view, DocView::Note | DocView::NoteText);
        set_visible(tree, self.editor, text);
        set_visible(tree, self.note_scroll, view == DocView::Note);
        set_visible(tree, self.picture_box, picture);
        for id in [self.find, self.find_next] {
            set_visible(tree, id, text);
        }
        for id in [self.zoom_out, self.zoom_label, self.zoom_in, self.zoom_fit] {
            set_visible(tree, id, picture);
        }
        set_visible(tree, self.save, !picture);
        set_visible(tree, self.mode, note);
        if let Some(b) = node_mut::<Button>(tree, self.mode) {
            let words = if view == DocView::NoteText {
                "Read"
            } else {
                "Edit"
            };
            if b.text != words {
                b.set_text(words);
            }
        }
    }

    /// Each frame while shown: the note's column at reading width in
    /// the middle, what of it shows, the link under `pointer`; the
    /// picture's zoom in words.
    pub fn frame(&self, tree: &mut NodeTree, pointer: Vec2) {
        match self.view {
            DocView::Note => {
                let viewport = tree
                    .get_as::<ScrollContainer>(self.note_scroll)
                    .map(|s| s.rect())
                    .unwrap_or_default();
                if viewport.w <= 0.0 {
                    return;
                }
                let room = viewport.w - 2.0 * space::XL;
                let width = room.clamp(1.0, NOTE_MAX_W).floor();
                let side = ((viewport.w - width) / 2.0).floor();
                if let Some(c) = node_mut::<VBox>(tree, self.note_column)
                    && (c.padding.left - side).abs() > 0.5
                {
                    c.padding = Margins::new(side, space::LG, side, space::XXL);
                }
                let over = viewport.contains(pointer);
                if let Some(v) = node_mut::<PageView>(tree, self.note) {
                    v.width = width;
                    v.clip = viewport;
                    v.hover = over.then(|| v.link_at(pointer)).flatten();
                }
            }
            DocView::Picture => {
                let words = node_mut::<PixelImage>(tree, self.picture).map(|v| {
                    v.pointer = pointer;
                    if v.picture().is_none() {
                        String::new()
                    } else {
                        zoom_text(v.scale())
                    }
                });
                if let Some(words) = words {
                    set_label(tree, self.zoom_label, words);
                }
            }
            _ => {}
        }
        let place = match self.view {
            DocView::Code => tree
                .get_as::<TextEdit>(self.editor)
                .and_then(|e| function_at(e.lines(), e.caret().0))
                .map(str::to_string),
            _ => None,
        };
        let file = self.shown.files.get(self.shown.current);
        let path = file.map_or("", |(path, _)| path.as_str());
        let bar = tree.parent(self.find).and_then(|r| named(tree, r, PATH));
        if let Some(b) = bar.and_then(|id| node_mut::<PathBar>(tree, id)) {
            b.show(path, place.as_deref().unwrap_or_default());
        }
    }

    /// Show or hide the view; with `tabs`, rebuild the tab row when the
    /// files or their unsaved marks changed; `error` under the code;
    /// the shown file as `view` shows it.
    pub fn show(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        tabs: &Tabs,
        (error, tone): (&str, Tone),
        view: DocView,
    ) {
        set_visible(ctx.tree(), self.panel, open);
        if view != self.view {
            self.view = view;
            self.show_parts(ctx.tree(), view);
        }
        let wrong = view == DocView::Code && !error.is_empty();
        set_problem(ctx.tree(), self.error, error, tone, wrong);
        let row = ctx.tree().parent(self.find);
        let chip = row.and_then(|r| named(ctx.tree(), r, PROBLEMS));
        if let Some(c) = chip.and_then(|id| node_mut::<atoms::Chip>(ctx.tree(), id)) {
            c.base_mut().visible = wrong;
            c.tone = tone;
        }
        if *tabs == self.shown {
            return;
        }
        for &e in &self.entries {
            ctx.despawn(e);
        }
        self.entries.clear();
        self.tabs.clear();
        for (i, (path, dirty)) in tabs.files.iter().enumerate() {
            let entry = ctx.spawn_child(self.tab_row, HBox::new());
            let tab = ctx.spawn_child(
                entry,
                Button::new(tab_text(path, *dirty))
                    .with_style(ButtonStyle::Tab)
                    .with_selected(i == tabs.current)
                    .with_tooltip(path.clone())
                    .with_padding(Vec2::new(space::SM, 0.0))
                    .with_min_size(Vec2::new(0.0, CONTROL_H)),
            );
            let close = ctx.spawn_child(
                entry,
                Button::new("×")
                    .flat()
                    .with_align(Alignment::Center)
                    .with_padding(Vec2::ZERO)
                    .with_text_color(style::palette().text_muted)
                    .with_tooltip("Close the file")
                    .with_min_size(Vec2::new(CLOSE, CONTROL_H)),
            );
            self.entries.push(entry);
            self.tabs.push((tab, close));
        }
        self.shown = tabs.clone();
    }

    /// The command a click on `button` asks for, if it is ours.
    pub fn on_click(&self, tree: &NodeTree, button: NodeId) -> Option<EditorCommand> {
        use EditorCommand as C;
        if let Some(i) = self.tabs.iter().position(|(t, _)| *t == button) {
            return Some(C::ScriptTab(i));
        }
        if let Some(i) = self.tabs.iter().position(|(_, c)| *c == button) {
            return Some(C::CloseScript(i));
        }
        if let Some(row) = tree.get_as::<ProblemRow>(button) {
            let (path, _) = self.shown.files.get(self.shown.current)?;
            let path = row.path.as_ref().unwrap_or(path);
            return Some(C::OpenScriptAt(path.clone(), row.line?));
        }
        if button == self.find_next {
            let text = tree
                .get_as::<TextInput>(self.find)
                .map(|f| f.text().to_string())
                .unwrap_or_default();
            return Some(C::FindInScript(text));
        }
        [
            (self.save, C::SaveScript),
            (self.reload, C::ReloadScript),
            (self.external, C::ExternalScript),
            (self.mode, C::ToggleNoteText),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

/// The control named `name` in `row`.
fn named(tree: &NodeTree, row: NodeId, name: &str) -> Option<NodeId> {
    let is = |id: &NodeId| tree.get(*id).is_some_and(|n| n.name() == name);
    tree.children(row).iter().copied().find(is)
}

/// Say how many problems the shown script has, `first` its first strip.
pub(super) fn count_problems(tree: &mut NodeTree, first: NodeId, n: usize) {
    let Some(column) = tree.parent(first) else {
        return;
    };
    let chip = tree
        .children(column)
        .iter()
        .find_map(|&row| named(tree, row, PROBLEMS));
    if let Some(c) = chip.and_then(|id| node_mut::<atoms::Chip>(tree, id)) {
        c.text = format!("{n} problem{}", if n == 1 { "" } else { "s" });
    }
}

/// Where the shown file is, and the function the caret is in.
///
/// ```text
///  scripts / forge.luau / crackle
/// ```
pub struct PathBar {
    name: String,
    base: ControlBase,
    path: String,
    place: String,
}

impl PathBar {
    fn new() -> Self {
        Self {
            name: "PathBar".into(),
            base: ControlBase::new(),
            path: String::new(),
            place: String::new(),
        }
    }

    fn show(&mut self, path: &str, place: &str) {
        if self.path != path {
            self.path = path.into();
        }
        if self.place != place {
            self.place = place.into();
        }
    }

    /// The function shown, if the caret is in one.
    pub fn place(&self) -> &str {
        &self.place
    }
}

editor_control!(PathBar, "EditorPathBar");

impl Control for PathBar {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, CONTROL_H)
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let size = ui.theme().font_size;
        let (folder, file) = self.path.rsplit_once('/').unwrap_or(("", &self.path));
        let mut parts = vec![(FontRole::Body, file, p.text_strong, size)];
        if !folder.is_empty() {
            parts.insert(0, (FontRole::Body, folder, p.text_muted, size));
        }
        if !self.place.is_empty() {
            let ink = p.tone(Tone::Info).ink;
            parts.push((FontRole::Mono, &self.place, ink, size - 1.0));
        }
        let wide = |ui: &mut UiDrawContext, font, text: &str, size| {
            let face = ui.theme().font(font);
            ui.render().measure_line(face, text, size).width
        };
        let gap = space::XS;
        let slash = wide(ui, FontRole::Body, "/", size) + 2.0 * gap;
        // Too narrow: the folder goes first.
        let all: f32 = parts
            .iter()
            .map(|&(f, t, _, s)| wide(ui, f, t, s) + slash)
            .sum();
        if all - slash > r.w - gap && !folder.is_empty() {
            parts.remove(0);
        }
        let (mut x, end) = (r.x + gap, r.x + r.w);
        for (i, &(font, text, ink, size)) in parts.iter().enumerate() {
            let mid = r.y + r.h / 2.0;
            if i > 0 {
                if x + slash >= end {
                    break;
                }
                let at = Vec2::new(x + gap, mid);
                text_sized(ui, FontRole::Body, "/", at, size, p.text_muted);
                x += slash;
            }
            let text = cut(ui, font, text, size, end - x);
            text_sized(ui, font, &text, Vec2::new(x, mid), size, ink);
            x += wide(ui, font, &text, size);
        }
    }
}

ember_ui::control_node!(PathBar);

/// A problem of the shown script, in a strip under the code. A click
/// shows its line.
///
/// ```text
///  ×  47  attempt to index nil with "call"                     Show
/// ```
pub struct ProblemRow {
    name: String,
    base: ControlBase,
    said: String,
    line: Option<usize>,
    /// The script it is in, when it names one.
    path: Option<String>,
    text: String,
    tone: Tone,
}

impl ProblemRow {
    pub(super) fn new() -> Self {
        Self {
            name: "ProblemRow".into(),
            base: ControlBase::new(),
            said: String::new(),
            line: None,
            path: None,
            text: String::new(),
            tone: Tone::Error,
        }
    }

    /// The line it is on (from 1).
    pub fn line(&self) -> Option<usize> {
        self.line
    }

    /// What is wrong, without the line.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// A problem as `(line, words)`: `line 47: …` or `scripts/x.luau:47: …`.
fn problem(said: &str) -> (Option<usize>, &str) {
    let (place, text) = said.split_once(": ").unwrap_or(("", said));
    let number = place
        .strip_prefix("line ")
        .or_else(|| place.rsplit_once(':').map(|(_, n)| n));
    match number.and_then(|n| n.trim().parse().ok()) {
        Some(line) => (Some(line), text),
        None => (None, said),
    }
}

/// Show `said` in the strip `id`, or hide it.
pub(super) fn set_problem(tree: &mut NodeTree, id: NodeId, said: &str, tone: Tone, shown: bool) {
    let Some(row) = node_mut::<ProblemRow>(tree, id) else {
        return;
    };
    row.base.visible = shown;
    row.tone = tone;
    if row.said != said {
        let place = super::error_place(said);
        let (line, text) = match place {
            Some((path, line)) => {
                let at = said.find(&format!("{path}:{line}:")).unwrap_or(0);
                let rest = &said[at + path.len()..];
                let words = rest.split_once(' ').map_or("", |(_, words)| words);
                (Some(line), words)
            }
            None => problem(said),
        };
        row.path = place.map(|(path, _)| path.to_string());
        row.line = line;
        row.text = text.into();
        row.said = said.into();
        row.base.tooltip = text.into();
    }
}

editor_control!(ProblemRow, "EditorProblemRow");

impl Control for ProblemRow {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }
    fn focusable(&self) -> bool {
        self.line.is_some()
    }
    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left && self.base.pressed && self.rect().contains(pos) {
            self.on_activate();
        }
    }
    fn on_activate(&mut self) {
        if self.line.is_some() {
            self.base.emit(|button| ButtonClicked { button });
        }
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, PROBLEM_H)
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let tone = p.tone(self.tone);
        let r = self.rect();
        let mid = r.y + r.h / 2.0;
        ui.draw_background(r, tone.tint);
        ui.draw_background(Rect::new(r.x, r.y, r.w, 1.0), p.line);
        if ui.shows_focus_ring() {
            ui.draw_border(r, 1.0, p.accent);
        }
        let size = ui.theme().font_size;
        let code = size - 1.0;
        let mut x = r.x + space::MD;
        atoms::cross(ui, Vec2::new(x + 5.0, mid), 8.0, tone.ink);
        x += 10.0 + space::SM;
        let mut end = r.x + r.w - space::MD;
        if let Some(line) = self.line {
            let line = line.to_string();
            let mono = ui.theme().font(FontRole::Mono);
            let at = Vec2::new(x, mid);
            text_sized(ui, FontRole::Mono, &line, at, code, tone.ink);
            x += ui.render().measure_line(mono, &line, code).width + space::SM;
            let body = ui.theme().font(FontRole::Body);
            end -= ui.render().measure_line(body, "Show", size).width;
            let ink = if ui.is_hovered() {
                p.text_strong
            } else {
                p.text
            };
            text_sized(ui, FontRole::Body, "Show", Vec2::new(end, mid), size, ink);
            end -= space::SM;
        }
        let text = cut(ui, FontRole::Body, &self.text, size, end - x);
        text_sized(ui, FontRole::Body, &text, Vec2::new(x, mid), size, tone.ink);
    }
}

ember_ui::control_node!(ProblemRow);

impl ember_scene::Node for ScriptPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            // The picture's zoom buttons act on it here.
            if let Some(v) = ctx.tree().get_as::<ScriptPanel>(me).cloned() {
                let step = if ev.button == v.zoom_in {
                    Some(1)
                } else if ev.button == v.zoom_out {
                    Some(-1)
                } else if ev.button == v.zoom_fit {
                    Some(0)
                } else {
                    None
                };
                if let Some(step) = step {
                    if let Some(p) = node_mut::<PixelImage>(ctx.tree(), v.picture) {
                        if step == 0 {
                            p.fit();
                        } else {
                            p.step(step);
                        }
                    }
                    return;
                }
            }
            let command = ctx
                .tree()
                .get_as::<ScriptPanel>(me)
                .cloned()
                .and_then(|v| v.on_click(ctx.tree(), ev.button));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
        ctx.connect::<LinkPressed>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = ctx
                .tree()
                .get_as::<ScriptPanel>(me)
                .is_some_and(|v| v.note == ev.view);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::FollowNoteLink(ev.target.clone()),
                });
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = node_mut::<ScriptPanel>(ctx.tree(), me).is_some_and(|v| v.find == ev.input);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::FindInScript(ev.text.clone()),
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_names_the_function_around_the_caret() {
        let code = "local a = 1\nlocal function crackle(self, dt)\n  if a then\n  end\nend\n\nfunction process(self)\nend";
        let lines: Vec<String> = code.lines().map(Into::into).collect();
        let at = |i| function_at(&lines, i);
        assert_eq!(at(0), None);
        assert_eq!(at(1), Some("crackle"));
        assert_eq!(at(4), Some("crackle"), "on its end");
        assert_eq!(at(5), None, "between two");
        assert_eq!(at(7), Some("process"));
    }

    #[test]
    fn a_problem_is_its_line_and_its_words() {
        assert_eq!(problem("line 47: no: way"), (Some(47), "no: way"));
        assert_eq!(problem("scripts/a.luau:3: bad"), (Some(3), "bad"));
        assert_eq!(problem("cannot read"), (None, "cannot read"));
    }
}
