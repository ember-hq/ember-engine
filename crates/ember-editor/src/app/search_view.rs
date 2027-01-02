//! The Search window (ADR-164): find a text in the whole game and
//! replace it. The searching and the writing are [`crate::find`]'s; here
//! are the window, the open scripts a replacement changes, and Undo
//! Replace.

use super::atoms::{CHECKBOX, paint_checkbox, text_sized};
use super::dialog::{self, FIELD_H, HEADER_H, PAGE_PAD, RADIUS};
use super::molecules::{self, EmptyState, cut};
use super::script_view::{DocView, ScriptPanel};
use super::style::{self, Tone, space};
use super::{EditorApp, EditorCommand, Outline, add, node_mut, panel_of, place};
use super::{project_tab, set_visible, with_panel};
use crate::files::FileKind;
use crate::find::{self, Change, FileHits, Found, Hit, Open, OpenText, Pattern, Query};
use crate::icons::{Icon, IconSheet};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Input, Key, MouseButton};
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use ember_ui::widgets::{CompletionItem, TextEditState};
use glam::Vec2;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

const ROW_H: f32 = space::XL;
const FILE_H: f32 = space::XXL;
const ICON: f32 = space::ICON;
/// Room for a line's number.
const NUMBER_W: f32 = 40.0;
/// Seconds without a key before a search.
const PAUSE: f32 = 0.12;

/// The replacements in open scripts that Undo still takes as one step.
const STEPS: usize = 32;

/// What a button or a row of the window does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchAction {
    Close,
    MatchCase,
    WholeWord,
    Regex,
    Replace,
    Undo,
    /// A row pressed; on its box, it is left out or taken back.
    Row(usize, bool),
}

/// A row of the results was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowPressed {
    pub row: usize,
    pub on_box: bool,
}

/// A match left out: its file, its line and where it starts.
type Left = (String, usize, usize);

/// The window's controls.
#[derive(Debug, Clone)]
pub struct SearchWindow {
    scrim: NodeId,
    pub card: NodeId,
    pub find: NodeId,
    pub replace_with: NodeId,
    pub match_case: NodeId,
    pub whole_word: NodeId,
    pub regex: NodeId,
    pub scroll: NodeId,
    pub list: NodeId,
    empty: EmptyState,
    pub message: NodeId,
    pub undo: NodeId,
    pub replace: NodeId,
    pub close: NodeId,
}

/// What Undo Replace puts back.
struct Done {
    changes: Vec<Change>,
    /// The open scripts as they were, with their undo steps.
    states: BTreeMap<String, TextEditState>,
    /// The client that asked for it; `None`: the user.
    by: Option<String>,
}

/// A replacement in an open script is a step for each line it changed;
/// Undo takes them as one.
struct Steps {
    before: String,
    after: String,
    count: usize,
}

struct Job {
    query: Query,
    found: Option<JoinHandle<Found>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct SearchState {
    window: Option<SearchWindow>,
    query: Query,
    /// The query [`Self::found`] answers.
    answered: Option<Query>,
    found: Arc<Found>,
    left_out: Arc<HashSet<Left>>,
    job: Option<Job>,
    wait: f32,
    /// What is wrong with the regular expression, or why a replacement
    /// was not made.
    error: Option<String>,
    /// What the last replacement did.
    said: Option<String>,
    /// Replacing with nothing was asked once.
    removing: bool,
    done: Option<Done>,
    steps: Vec<Steps>,
}

impl SearchState {
    pub(super) fn action(&self, button: NodeId) -> Option<SearchAction> {
        let w = self.window.as_ref()?;
        [
            (w.close, SearchAction::Close),
            (w.match_case, SearchAction::MatchCase),
            (w.whole_word, SearchAction::WholeWord),
            (w.regex, SearchAction::Regex),
            (w.replace, SearchAction::Replace),
            (w.undo, SearchAction::Undo),
        ]
        .into_iter()
        .find(|(id, _)| *id == button)
        .map(|(_, action)| action)
    }

    /// The results are of what the fields say now.
    fn fresh(&self) -> bool {
        self.job.is_none() && self.answered.as_ref() == Some(&self.query)
    }

    /// What each match becomes is shown.
    fn previews(&self) -> bool {
        self.removing || !self.query.replace.is_empty()
    }

    fn wants(&self, path: &str, hit: &Hit) -> bool {
        !self.left_out.contains(&left(path, hit))
    }

    /// The matches Replace would change, and in how many files.
    fn wanted(&self) -> (usize, usize) {
        let (mut matches, mut files) = (0, 0);
        for file in self.found.files.iter().filter(|f| f.rewritable) {
            let n = (file.hits.iter())
                .filter(|h| self.wants(&file.path, h))
                .count();
            matches += n;
            files += usize::from(n > 0);
        }
        (matches, files)
    }

    /// The open script `path` as it said `text`, with its undo steps,
    /// when the last replacement kept it.
    pub(super) fn state_of(&self, path: &str, text: &str) -> Option<TextEditState> {
        let state = self.done.as_ref()?.states.get(path)?;
        (state.text() == text).then(|| state.clone())
    }

    /// Undo or redo in the script view: a whole replacement at once.
    pub(super) fn step_text(&self, e: &mut TextEdit, redo: bool) {
        let step = |e: &mut TextEdit| if redo { e.redo() } else { e.undo() };
        let text = e.text();
        let ends = |s: &&Steps| match redo {
            true => s.before == text,
            false => s.after == text,
        };
        if let Some(steps) = self.steps.iter().rev().find(ends) {
            let kept = e.take_state();
            e.put_state(kept.clone());
            for _ in 0..steps.count {
                step(e);
            }
            let goal = if redo { &steps.after } else { &steps.before };
            if e.text() == *goal {
                return;
            }
            e.put_state(kept);
        }
        step(e);
    }
}

fn left(path: &str, hit: &Hit) -> Left {
    (path.into(), hit.line, hit.start)
}

fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// Change the lines `change` says, each a step of `e`'s undo. How many.
fn change_lines(e: &mut TextEdit, change: &Change) -> usize {
    let (caret, scroll, x) = (e.caret(), e.scroll, e.scroll_x());
    let mut steps = 0;
    // From the last: a line may become several.
    for (line, new) in change.lines.iter().rev() {
        e.set_caret(*line, usize::MAX);
        let (at, wide) = e.caret();
        if at != *line {
            continue;
        }
        let several = new.contains('\n');
        let label = if several { String::new() } else { new.clone() };
        let item = CompletionItem {
            label,
            ..CompletionItem::default()
        };
        e.set_completions(vec![item], wide);
        e.on_key_press(Key::Tab);
        steps += 1;
        if several {
            e.on_paste(new);
            steps += 1;
        }
    }
    e.set_caret(caret.0, caret.1);
    e.scroll = scroll;
    e.set_scroll_x(x);
    steps
}

// --- The list ------------------------------------------------------------------

/// The matches under their files. It draws only the rows on screen.
#[derive(Debug, Clone)]
pub struct HitList {
    name: String,
    base: ControlBase,
    found: Arc<Found>,
    left_out: Arc<HashSet<Left>>,
    /// Each row's top, its file, and its match (none: the file's own row).
    rows: Vec<(f32, usize, Option<usize>)>,
    height: f32,
    /// Show what each match becomes, and the boxes to leave one out.
    previews: bool,
    pub current: Option<usize>,
    hover: Option<usize>,
    clip: Rect,
    icons: Option<IconSheet>,
}

impl HitList {
    fn new(icons: Option<IconSheet>) -> Self {
        Self {
            name: "HitList".into(),
            base: ControlBase::new(),
            found: Arc::default(),
            left_out: Arc::default(),
            rows: Vec::new(),
            height: 0.0,
            previews: false,
            current: None,
            hover: None,
            clip: Rect::new(0.0, 0.0, 0.0, 0.0),
            icons,
        }
    }

    fn set_found(&mut self, found: Arc<Found>) {
        self.rows.clear();
        let mut y = space::XS;
        for (f, file) in found.files.iter().enumerate() {
            self.rows.push((y, f, None));
            y += FILE_H;
            for h in 0..file.hits.len() {
                self.rows.push((y, f, Some(h)));
                y += ROW_H;
            }
            y += space::XS;
        }
        self.height = y;
        self.found = found;
        self.current = None;
        self.hover = None;
    }

    /// The file and the match of row `i`.
    pub fn row(&self, i: usize) -> Option<(&FileHits, Option<&Hit>)> {
        let (_, f, h) = *self.rows.get(i)?;
        let file = self.found.files.get(f)?;
        Some((file, h.and_then(|h| file.hits.get(h))))
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    /// Where row `i` is, in window points.
    pub fn row_rect(&self, i: usize) -> Option<Rect> {
        let r = self.rect();
        let (top, _, hit) = *self.rows.get(i)?;
        let h = if hit.is_some() { ROW_H } else { FILE_H };
        let edge = PAGE_PAD - space::SM;
        let (x, w) = (r.x + edge, r.w - 2.0 * edge);
        Some(Rect::new(x, r.y + top, w, h))
    }

    /// Its box, when it has one.
    pub fn box_rect(&self, i: usize) -> Option<Rect> {
        let (file, _) = self.row(i)?;
        let r = self.row_rect(i)?;
        (self.previews && file.rewritable).then(|| {
            let y = r.y + (r.h - CHECKBOX) / 2.0;
            Rect::new(r.x + space::SM, y.round(), CHECKBOX, CHECKBOX)
        })
    }

    fn row_at(&self, pos: Vec2) -> Option<usize> {
        let y = pos.y - self.rect().y;
        let i = self.rows.partition_point(|(top, ..)| *top <= y);
        let i = i.checked_sub(1)?;
        self.row_rect(i)?.contains(pos).then_some(i)
    }

    /// The match `by` rows from the lit one.
    fn step(&self, by: isize) -> Option<usize> {
        let is_hit = |i: &usize| self.rows[*i].2.is_some();
        match self.current {
            None => (0..self.rows.len()).find(is_hit),
            Some(at) if by > 0 => (at + 1..self.rows.len()).find(is_hit).or(Some(at)),
            Some(at) => (0..at).rev().find(is_hit).or(Some(at)),
        }
    }

    fn draw_file(&self, ui: &mut UiDrawContext, i: usize, r: Rect) {
        let p = style::palette();
        let Some((file, _)) = self.row(i) else { return };
        let mid = r.y + r.h / 2.0;
        let mut x = r.x + space::SM;
        if let Some(b) = self.box_rect(i) {
            let kept = (file.hits.iter())
                .filter(|h| !self.left_out.contains(&left(&file.path, h)))
                .count();
            paint_checkbox(ui, b, kept == file.hits.len());
            if kept > 0 && kept < file.hits.len() {
                let bar = Rect::new(b.x + 4.0, mid - 1.0, b.w - 8.0, 2.0);
                ui.draw_background(bar, p.accent);
            }
            x += CHECKBOX + space::SM;
        }
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        if let Some(sheet) = self.icons {
            let kind = FileKind::of_name(name);
            let icon = kind.map_or(Icon::File, |k| project_tab::file_icon(k, false));
            let tint = kind.map_or(p.file_other, project_tab::kind_color);
            let centre = Vec2::new(x + ICON / 2.0, mid);
            sheet.image(icon).draw(ui, centre, ICON, tint);
            x += ICON + space::SM;
        }
        let small = ui.theme().font_size_small;
        let size = ui.theme().font_size;
        let mut end = r.x + r.w - space::SM;
        let wide = |ui: &mut UiDrawContext, font, text: &str, size| {
            let face = ui.theme().font(font);
            ui.render().measure_line(face, text, size).width
        };
        let n = file.hits.len().to_string();
        end -= wide(ui, FontRole::Body, &n, small);
        let at = Vec2::new(end, mid);
        text_sized(ui, FontRole::Body, &n, at, small, p.text_muted);
        end -= space::MD;
        for (shown, words) in [
            (file.unsaved, "Not saved"),
            (!file.rewritable, "Only listed"),
        ] {
            if shown {
                end -= wide(ui, FontRole::Body, words, small);
                let at = Vec2::new(end, mid);
                text_sized(ui, FontRole::Body, words, at, small, p.text_muted);
                end -= space::MD;
            }
        }
        let text = cut(ui, FontRole::Strong, name, size, end - x);
        let at = Vec2::new(x, mid);
        text_sized(ui, FontRole::Strong, &text, at, size, p.text_strong);
        x += wide(ui, FontRole::Strong, &text, size) + space::SM;
        if let Some((folder, _)) = file.path.rsplit_once('/')
            && end - x > 2.0 * space::XL
        {
            let folder = cut_start(ui, FontRole::Body, folder, small, end - x);
            let at = Vec2::new(x, mid);
            text_sized(ui, FontRole::Body, &folder, at, small, p.text_muted);
        }
    }

    fn draw_hit(&self, ui: &mut UiDrawContext, i: usize, r: Rect) {
        let p = style::palette();
        let Some((file, Some(hit))) = self.row(i) else {
            return;
        };
        let boxed = self.box_rect(i);
        let kept = !self.left_out.contains(&left(&file.path, hit));
        if let Some(b) = boxed {
            paint_checkbox(ui, b, kept);
        }
        let becomes = boxed.is_some() && kept;
        let mid = r.y + r.h / 2.0;
        let size = ui.theme().font_size - 1.0;
        let face = ui.theme().font(FontRole::Mono);
        let wide =
            |ui: &mut UiDrawContext, text: &str| ui.render().measure_line(face, text, size).width;
        let put = |ui: &mut UiDrawContext, x: f32, text: &str, c| {
            text_sized(ui, FontRole::Mono, text, Vec2::new(x, mid), size, c);
        };
        let mut x = r.x + space::SM;
        if boxed.is_some() {
            x += CHECKBOX + space::XS;
        }
        let number = (hit.line + 1).to_string();
        let w = wide(ui, &number);
        put(ui, x + NUMBER_W - w, &number, p.text_muted);
        x += NUMBER_W + space::MD;
        let room = (r.x + r.w - space::SM - x).max(0.0);
        let clean = |t: &str| t.replace('\t', "    ").replace('\n', "\\n");
        // The match is always seen: what is before it gives way first.
        let old = clean(&hit.old);
        let old = cut(ui, FontRole::Mono, &old, size, room * 0.35);
        let old_w = wide(ui, &old);
        let new = if becomes {
            clean(&hit.new)
        } else {
            String::new()
        };
        let new = cut(ui, FontRole::Mono, &new, size, room * 0.35);
        let new_w = wide(ui, &new);
        let rest = (room - old_w - new_w - space::XXS).max(0.0);
        let before = clean(hit.before.trim_start());
        let after = clean(&hit.after);
        let after_w = wide(ui, &after).min(rest * 0.4);
        let before = cut_start(ui, FontRole::Mono, &before, size, rest - after_w);
        let ink = if boxed.is_some() && !kept {
            p.text_muted
        } else {
            p.text
        };
        put(ui, x, &before, ink);
        x += wide(ui, &before);
        let pill = |ui: &mut UiDrawContext, x: f32, w: f32, c| {
            let rect = Rect::new(x, r.y + 3.0, w, r.h - 6.0);
            ui.draw_background_rounded(rect, 3.0, c);
        };
        let (error, live) = (p.tone(Tone::Error), p.tone(Tone::Live));
        let (tint, old_ink) = if becomes {
            (error.tint, error.ink)
        } else if boxed.is_some() {
            (p.button_hover, p.text_muted)
        } else {
            (p.tone(Tone::Info).tint, p.tone(Tone::Info).ink)
        };
        pill(ui, x, old_w, tint);
        put(ui, x, &old, old_ink);
        if becomes {
            ui.draw_background(Rect::new(x, mid.round(), old_w, 1.0), error.ink);
        }
        x += old_w;
        if !new.is_empty() {
            x += space::XXS;
            pill(ui, x, new_w, live.tint);
            put(ui, x, &new, live.ink);
            x += new_w;
        }
        let end = r.x + r.w - space::SM;
        let after = cut(ui, FontRole::Mono, &after, size, end - x);
        put(ui, x, &after, ink);
    }
}

/// `text` without its start, an … there, to fit `w`.
fn cut_start(ui: &mut UiDrawContext, font: FontRole, text: &str, size: f32, w: f32) -> String {
    let face = ui.theme().font(font);
    let wide = |ui: &mut UiDrawContext, t: &str| ui.render().measure_line(face, t, size).width;
    if wide(ui, text) <= w {
        return text.into();
    }
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let (mut low, mut high) = (0, starts.len());
    while low < high {
        let mid = (low + high) / 2;
        if wide(ui, &format!("…{}", &text[starts[mid]..])) <= w {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let from = starts.get(low).copied().unwrap_or(text.len());
    format!("…{}", &text[from..])
}

super::atlas::editor_control!(HitList, "EditorHitList");

impl Control for HitList {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, self.height)
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        if let Some(row) = self.row_at(pos) {
            self.current = Some(row);
            // The box, and the gap around it.
            let on_box = self
                .box_rect(row)
                .is_some_and(|b| pos.x < b.x + b.w + space::XS);
            self.base.emit(move |_| RowPressed { row, on_box });
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let top = self.clip.y - self.rect().y - FILE_H;
        let first = self.rows.partition_point(|(y, ..)| *y < top);
        for i in first..self.rows.len() {
            let Some(r) = self.row_rect(i) else { break };
            if r.y > self.clip.y + self.clip.h {
                break;
            }
            let fill = if self.current == Some(i) {
                Some(p.selection)
            } else {
                (self.hover == Some(i)).then_some(p.button_hover)
            };
            if let Some(fill) = fill {
                ui.draw_background_rounded(r, p.radius_tab, fill);
            }
            match self.rows[i].2 {
                None => self.draw_file(ui, i, r),
                Some(_) => self.draw_hit(ui, i, r),
            }
        }
    }
}

ember_ui::control_node!(HitList);

// --- The window ----------------------------------------------------------------

fn line(tree: &mut NodeTree, parent: NodeId) {
    add(
        tree,
        parent,
        Panel::new()
            .with_background(style::palette().line)
            .with_border(0.0, None)
            .with_min_size(Vec2::new(0.0, 1.0)),
    );
}

impl SearchWindow {
    fn build(
        tree: &mut NodeTree,
        ui_root: NodeId,
        window: Vec2,
        query: &Query,
        icons: Option<IconSheet>,
    ) -> Self {
        let p = style::palette();
        let scrim = add(tree, ui_root, Panel::scrim(p.overlay));
        set_visible(tree, scrim, true);
        let card = add(
            tree,
            scrim,
            Panel::new()
                .with_background(p.dialog)
                .with_border(1.0, Some(p.dialog_border))
                .with_corner_radius(RADIUS)
                .floating(),
        );
        let column = add(
            tree,
            card,
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = add(
            tree,
            column,
            HBox::new()
                .with_spacing(space::SM)
                .with_padding(space::xy(PAGE_PAD, 0.0))
                .with_min_size(Vec2::new(0.0, HEADER_H)),
        );
        add(tree, head, dialog::title_label("Search").expanding());
        let close = dialog::close_centred(tree, head);
        let fields = add(
            tree,
            column,
            VBox::new()
                .with_spacing(space::SM)
                .with_padding(Margins::new(PAGE_PAD, 0.0, PAGE_PAD, space::LG)),
        );
        let field = |tree: &mut NodeTree, row, hint: &str, text: &str| {
            let input = TextInput::new()
                .with_placeholder(hint)
                .with_text(text)
                .with_min_size(Vec2::new(dialog::MIN_FIELD_W, FIELD_H))
                .expanding();
            add(tree, row, input)
        };
        let row = add(tree, fields, HBox::new().with_spacing(space::SM));
        let find = field(tree, row, "Find in scripts, notes and scenes", &query.find);
        let switch = |tree: &mut NodeTree, text: &str, tip: &str, on: bool| {
            let b = dialog::ghost(text).with_tooltip(tip).with_selected(on);
            add(tree, row, b)
        };
        let match_case = switch(
            tree,
            "Match case",
            "Speed and speed are not the same",
            query.match_case,
        );
        let whole_word = switch(
            tree,
            "Whole word",
            "Finds speed, not speedy",
            query.whole_word,
        );
        let regex = switch(
            tree,
            "Regular expression",
            "$1 puts a group in the replacement",
            query.regex,
        );
        let row = add(tree, fields, HBox::new().with_spacing(space::SM));
        let replace_with = field(tree, row, "Replace with", &query.replace);
        line(tree, column);
        let area = add(
            tree,
            column,
            Panel::new()
                .with_background(Color::new(0.0, 0.0, 0.0, 0.0))
                .with_border(0.0, None)
                .expanding(),
        );
        let scroll = add(
            tree,
            area,
            ScrollContainer::new()
                .overlay_bar()
                .with_anchors(Anchors::FULL_RECT),
        );
        let list = add(tree, scroll, HitList::new(icons));
        let empty = molecules::empty_state(tree, area, "", "");
        if let (Some(sheet), Some(icon)) = (icons, node_mut::<ember_ui::Icon>(tree, empty.icon)) {
            icon.image = sheet.image(Icon::Search);
        }
        line(tree, column);
        let foot = add(
            tree,
            column,
            HBox::new()
                .with_spacing(space::SM)
                .with_padding(space::xy(PAGE_PAD, space::LG)),
        );
        let message = add(
            tree,
            foot,
            Label::new("")
                .with_role(TextRole::Secondary)
                .with_ellipsis()
                .expanding(),
        );
        let undo = add(
            tree,
            foot,
            dialog::ghost("Undo Replace").with_tooltip("Put back every file the last one changed"),
        );
        let replace = add(tree, foot, dialog::primary("Replace"));
        if let Some(sheet) = icons {
            dialog::paint_close(tree, close, sheet);
            if let Some(f) = node_mut::<TextInput>(tree, find) {
                f.icon = Some(sheet.image(Icon::Search));
            }
        }
        let w = Self {
            scrim,
            card,
            find,
            replace_with,
            match_case,
            whole_word,
            regex,
            scroll,
            list,
            empty,
            message,
            undo,
            replace,
            close,
        };
        w.place(tree, window);
        w
    }

    fn place(&self, tree: &mut NodeTree, window: Vec2) {
        let r = dialog::Shell::rect_for(window);
        place::<Panel>(tree, self.card, Vec2::new(r.x, r.y), r.size());
    }
}

impl EditorApp {
    /// The Search window's controls, while it is open.
    pub fn search_window(&self) -> Option<&SearchWindow> {
        self.search.window.as_ref()
    }

    pub(super) fn searching(&self) -> bool {
        self.search.window.is_some()
    }

    /// The next search asked by a picture (`EMBER_EDITOR_DIALOG`).
    pub(super) fn dev_search(&mut self, find: &str, replace: &str) {
        self.search.query.find = find.into();
        self.search.query.replace = replace.into();
    }

    pub(super) fn open_search(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        if self.game_here() {
            self.status = "Stop the game first to search the project".into();
            return;
        }
        if self.files_root().is_none() {
            self.status = "Open a game first: Search looks in its files".into();
            return;
        }
        if self.search.window.is_none() {
            self.close_menus(tree);
            let sheet = self.icon_sheet(tree);
            let size = self.layout.window;
            let w = SearchWindow::build(tree, panels.ui_root, size, &self.search.query, sheet);
            self.search.window = Some(w);
            // The files may have changed since.
            self.search.answered = None;
            self.search.job = None;
            self.search.wait = 0.0;
            self.search.error = None;
            self.search.said = None;
            self.search.removing = false;
            self.search.found = Arc::default();
        }
        if let (Some(w), Some(r)) = (
            &self.search.window,
            node_mut::<UiRoot>(tree, panels.ui_root),
        ) {
            r.request_focus(Some(w.find));
        }
    }

    pub(super) fn close_search(&mut self, tree: &mut NodeTree) {
        let Some(w) = self.search.window.take() else {
            return;
        };
        self.search.job = None;
        tree.remove(w.scrim);
        if let Some(r) = self
            .panels
            .and_then(|p| node_mut::<UiRoot>(tree, p.ui_root))
        {
            r.request_focus(None);
        }
    }

    /// The window each frame: its keys, its fields, its search.
    pub(super) fn search_frame(
        &mut self,
        dt: f32,
        input: &Input,
        escape: bool,
        ctx: &mut NodeContext,
    ) {
        let (Some(panels), Some(w)) = (self.panels, self.search.window.clone()) else {
            return;
        };
        let tree = ctx.tree();
        w.place(tree, self.layout.window);
        let card = tree.get_as::<Panel>(w.card).map(|c| c.rect());
        let outside = input.mouse_left_pressed
            && card.is_some_and(|c| c.w > 0.0 && !c.contains(input.mouse_pos));
        if escape || outside || self.game_here() {
            self.close_search(tree);
            return;
        }
        let text = |tree: &NodeTree, id| {
            let f = tree.get_as::<TextInput>(id);
            f.map(|f| f.text().to_string()).unwrap_or_default()
        };
        let query = Query {
            find: text(tree, w.find),
            replace: text(tree, w.replace_with),
            ..self.search.query.clone()
        };
        if query != self.search.query {
            self.set_query(query);
        }
        self.search_step(dt, tree);
        let clip = tree.get_as::<ScrollContainer>(w.scroll).map(|s| s.rect());
        let clip = clip.unwrap_or_default();
        let over = clip.contains(input.mouse_pos);
        let focused = node_mut::<UiRoot>(tree, panels.ui_root).and_then(|r| {
            r.hold_keys(&[Key::Up, Key::Down]);
            r.focused()
        });
        let mut open = None;
        let mut reveal = None;
        if let Some(l) = node_mut::<HitList>(tree, w.list) {
            l.clip = clip;
            l.hover = over.then(|| l.row_at(input.mouse_pos)).flatten();
            let by = i32::from(input.is_key_pressed(Key::Down))
                - i32::from(input.is_key_pressed(Key::Up));
            if by != 0 {
                l.current = l.step(by as isize);
                reveal = l
                    .current
                    .and_then(|i| l.row_rect(i))
                    .map(|r| r.y - l.rect().y);
            }
            if input.is_key_pressed(Key::Enter) && focused == Some(w.find) {
                open = l.current;
            }
        }
        if let (Some(y), Some(s)) = (reveal, node_mut::<ScrollContainer>(tree, w.scroll)) {
            s.reveal(y - FILE_H, ROW_H + 2.0 * FILE_H);
        }
        if let Some(row) = open {
            // Not typed in the script it opens.
            if let Some(r) = node_mut::<UiRoot>(ctx.tree(), panels.ui_root) {
                r.hold_keys(&[Key::Enter]);
            }
            self.open_hit(row, ctx);
            return;
        }
        self.sync_search(ctx.tree());
    }

    fn set_query(&mut self, query: Query) {
        let s = &mut self.search;
        let same_matches = Query {
            replace: query.replace.clone(),
            ..s.query.clone()
        } == query;
        if !same_matches {
            s.left_out = Arc::default();
        }
        s.query = query;
        s.removing = false;
        s.error = None;
        s.said = None;
        s.job = None;
        s.wait = PAUSE;
    }

    /// Begin the search the fields ask for, or take its results.
    fn search_step(&mut self, dt: f32, tree: &mut NodeTree) {
        if let Some(job) = &mut self.search.job {
            let Some(found) = job.found.take_if(|f| f.is_finished()) else {
                return;
            };
            self.search.answered = Some(job.query.clone());
            self.search.job = None;
            let found = found.join().unwrap_or_else(|_| {
                self.search.error = Some("The search failed".into());
                Found::default()
            });
            self.search.found = Arc::new(found);
            self.show_found(tree);
            return;
        }
        if self.search.fresh() {
            return;
        }
        self.search.wait -= dt;
        if self.search.wait > 0.0 {
            return;
        }
        let query = self.search.query.clone();
        let pattern = match (query.find.is_empty(), Pattern::new(&query)) {
            (false, Ok(pattern)) => Some(pattern),
            (true, _) => None,
            (_, Err(e)) => {
                self.search.error = Some(format!("Not a regular expression: {e}"));
                None
            }
        };
        let (Some(pattern), Some(root)) = (pattern, self.files_root()) else {
            self.search.answered = Some(query);
            self.search.found = Arc::default();
            self.show_found(tree);
            return;
        };
        let open = self.open_texts(tree);
        let stop = Arc::new(AtomicBool::new(false));
        let asked = stop.clone();
        let found = std::thread::spawn(move || {
            let stopped = || asked.load(Ordering::Relaxed);
            find::find(&root, &open, &pattern, None, stopped)
        });
        self.search.job = Some(Job {
            query,
            found: Some(found),
            stop,
        });
    }

    fn show_found(&mut self, tree: &mut NodeTree) {
        let Some(w) = &self.search.window else { return };
        if let Some(l) = node_mut::<HitList>(tree, w.list) {
            l.set_found(self.search.found.clone());
        }
        if let Some(s) = node_mut::<ScrollContainer>(tree, w.scroll) {
            s.set_scroll(0.0);
        }
    }

    /// The words, the buttons and the boxes.
    fn sync_search(&mut self, tree: &mut NodeTree) {
        let s = &self.search;
        let Some(w) = &s.window else { return };
        let p = style::palette();
        let (matches, files) = s.wanted();
        let previews = s.previews();
        if let Some(l) = node_mut::<HitList>(tree, w.list) {
            l.previews = previews;
            l.left_out = s.left_out.clone();
        }
        for (id, on) in [
            (w.match_case, s.query.match_case),
            (w.whole_word, s.query.whole_word),
            (w.regex, s.query.regex),
        ] {
            if let Some(b) = node_mut::<Button>(tree, id) {
                // Only a flat button shows that it is on.
                b.style = if on {
                    ButtonStyle::Flat
                } else {
                    ButtonStyle::Normal
                };
                b.set_selected(on);
            }
        }
        if let Some(b) = node_mut::<Button>(tree, w.replace) {
            let verb = if s.removing { "Remove" } else { "Replace" };
            b.set_text(match matches {
                0 => verb.to_string(),
                n => format!("{verb} {n}"),
            });
            b.set_disabled(!s.fresh() || matches == 0);
            // Nothing to put instead yet: not the thing to press.
            (b.style, b.text_color) = match previews {
                true => (ButtonStyle::Accent, Some(p.accent_text)),
                false => (ButtonStyle::default(), None),
            };
        }
        set_visible(tree, w.undo, s.done.is_some());
        let none = s.found.files.is_empty();
        set_visible(tree, w.scroll, !none);
        set_visible(tree, w.empty.page, none);
        let words = if s.query.find.is_empty() {
            let title = s.said.as_deref().unwrap_or("Find a text in the whole game");
            (
                title.to_string(),
                "Scripts, shaders, notes, scenes and data files".to_string(),
            )
        } else if !s.fresh() {
            (String::new(), String::new())
        } else if s.error.is_some() {
            ("Nothing to show".into(), "See the message below".into())
        } else if let Some(said) = &s.said {
            (said.clone(), "No match is left".into())
        } else {
            let switched = s.query.match_case || s.query.whole_word || s.query.regex;
            let more = match switched {
                true => "Try with fewer of the three switches on",
                false => "Unsaved text in open scripts was searched too",
            };
            ("No match".into(), more.into())
        };
        for (id, text) in [(w.empty.title, words.0), (w.empty.note, words.1)] {
            if let Some(l) = node_mut::<Label>(tree, id)
                && l.text != text
            {
                l.text = text;
            }
        }
        let (text, color) = if let Some(e) = &s.error {
            (e.clone(), p.error)
        } else if s.query.find.is_empty() {
            (String::new(), p.text_muted)
        } else if !s.fresh() {
            ("Searching…".into(), p.text_muted)
        } else if s.removing {
            let n = count(matches, "match", "matches");
            let text = format!("Remove {n} and put nothing instead? Press Remove to do it");
            (text, p.text)
        } else {
            (self.search_words(matches, files), p.text_muted)
        };
        if let Some(l) = node_mut::<Label>(tree, w.message) {
            if l.text != text {
                l.text = text;
            }
            l.color = Some(color);
        }
    }

    fn search_words(&self, matches: usize, files: usize) -> String {
        let s = &self.search;
        let found = &s.found;
        let mut words = Vec::new();
        if let Some(said) = &s.said {
            words.push(said.clone());
        }
        if found.more {
            words.push(format!(
                "The first {} matches: make the text longer to see the others",
                found.total
            ));
        } else if s.previews()
            && !found.files.is_empty()
            && !found.files.iter().any(|f| f.rewritable)
        {
            words.push(format!(
                "{} in files that are only listed",
                count(found.total, "match", "matches")
            ));
        } else if s.previews() && found.total > 0 {
            words.push(format!(
                "{} of {} to change in {}",
                matches,
                count(found.total, "match", "matches"),
                count(files, "file", "files")
            ));
        } else if found.total > 0 {
            words.push(format!(
                "{} in {}",
                count(found.total, "match", "matches"),
                count(found.files.len(), "file", "files")
            ));
        }
        match found.too_long.as_slice() {
            [] => {}
            [one] => words.push(format!("{one} is too long to search")),
            many => words.push(format!("{} files are too long to search", many.len())),
        }
        words.join(" · ")
    }

    pub(super) fn search_act(&mut self, action: SearchAction, ctx: &mut NodeContext) {
        let mut query = self.search.query.clone();
        match action {
            SearchAction::Close => return self.close_search(ctx.tree()),
            SearchAction::MatchCase => query.match_case = !query.match_case,
            SearchAction::WholeWord => query.whole_word = !query.whole_word,
            SearchAction::Regex => query.regex = !query.regex,
            SearchAction::Replace => return self.search_replace(ctx.tree()),
            SearchAction::Undo => {
                if let Err(e) = self.undo_replace(ctx.tree()) {
                    self.search.error = Some(e);
                }
                return;
            }
            SearchAction::Row(row, true) => return self.leave_out(row, ctx.tree()),
            SearchAction::Row(row, false) => return self.open_hit(row, ctx),
        }
        self.set_query(query);
        self.search.wait = 0.0;
    }

    /// Leave a match or a whole file out, or take it back.
    fn leave_out(&mut self, row: usize, tree: &mut NodeTree) {
        let Some(w) = &self.search.window else { return };
        let Some(list) = tree.get_as::<HitList>(w.list) else {
            return;
        };
        let Some((file, hit)) = list.row(row) else {
            return;
        };
        let all: Vec<Left> = match hit {
            Some(hit) => vec![left(&file.path, hit)],
            None => file.hits.iter().map(|h| left(&file.path, h)).collect(),
        };
        let out = Arc::make_mut(&mut self.search.left_out);
        if all.iter().any(|l| out.contains(l)) {
            out.retain(|l| !all.contains(l));
        } else {
            out.extend(all);
        }
    }

    /// Show a row's file at its match.
    fn open_hit(&mut self, row: usize, ctx: &mut NodeContext) {
        let Some(w) = &self.search.window else { return };
        let list = ctx.tree().get_as::<HitList>(w.list);
        let Some((file, hit)) = list.and_then(|l| l.row(row)) else {
            return;
        };
        let (path, hit) = (file.path.clone(), hit.or(file.hits.first()).cloned());
        self.close_search(ctx.tree());
        match FileKind::of_name(&path) {
            Some(FileKind::Script | FileKind::Shader | FileKind::Note) => {
                self.open_script(&path, ctx);
                let i = self.script_current;
                let Some(s) = self.scripts.get_mut(i).filter(|s| s.path == path) else {
                    return;
                };
                if s.view() == DocView::Note {
                    s.note_text = true;
                    self.load_script(i, ctx);
                }
                let tree = ctx.tree();
                if let Some(hit) = hit
                    && let Some(e) = self.code_box(tree)
                {
                    e.set_caret(hit.line, hit.column);
                }
            }
            Some(FileKind::Scene) => self.request(EditorCommand::OpenScene(path)),
            Some(FileKind::Sprites) => self.request(EditorCommand::OpenSpritesFile(path)),
            Some(FileKind::TileSet) => self.request(EditorCommand::OpenTilesFile(path)),
            _ => {
                let line = hit.map_or(1, |h| h.line + 1);
                self.status = format!("{path}: shown in Project (the match is on line {line})");
                if let Some(p) = self.panels {
                    with_panel::<Outline>(ctx, p.outline, |o, _| o.project.reveal_row(&path));
                }
                self.files_stale = true;
            }
        }
    }

    fn code_box<'t>(&self, tree: &'t mut NodeTree) -> Option<&'t mut TextEdit> {
        let panel = self.panels?.script;
        let editor = panel_of::<ScriptPanel>(tree, panel)?.editor;
        node_mut::<TextEdit>(tree, editor)
    }

    // --- Replacing ---

    /// The files open in the script view, as they are now.
    pub(super) fn open_texts(&mut self, tree: &mut NodeTree) -> Open {
        if self.script_view {
            self.store_script_text(tree);
        }
        self.scripts
            .iter()
            .filter(|s| s.picture.is_none())
            .map(|s| {
                let text = OpenText {
                    text: s.text.clone(),
                    unsaved: s.is_dirty(),
                };
                (s.path.clone(), text)
            })
            .collect()
    }

    fn search_replace(&mut self, tree: &mut NodeTree) {
        if !self.search.fresh() {
            return;
        }
        if !self.search.previews() {
            // Nothing is typed: it may be a slip.
            self.search.removing = true;
            return;
        }
        let Some(root) = self.files_root() else {
            return;
        };
        let (matches, files) = self.search.wanted();
        let mut open = self.open_texts(tree);
        let s = &self.search;
        let list = find::changes(&root, &open, &s.found, |path, h| s.wants(path, h))
            .and_then(|list| find::apply(&root, &mut open, &list).map(|()| list));
        match list {
            Ok(list) => {
                let verb = if s.removing { "Removed" } else { "Replaced" };
                let waiting = list
                    .iter()
                    .filter(|c| open.get(&c.path).is_some_and(|o| o.unsaved))
                    .count();
                let mut said = format!(
                    "{verb} {} in {}",
                    count(matches, "match", "matches"),
                    count(files, "file", "files")
                );
                if waiting > 0 {
                    said += &format!(" ({waiting} open, still to save)");
                }
                self.take_changes(tree, &list, None);
                self.status.clone_from(&said);
                self.search.said = Some(said);
            }
            Err(e) => self.search.error = Some(e),
        }
        self.search.removing = false;
        self.search.answered = None;
        self.search.wait = 0.0;
    }

    /// Files were changed by [`crate::find`]: the open ones follow, and
    /// Undo Replace can put all back. `by`: the client that asked.
    pub(super) fn take_changes(
        &mut self,
        tree: &mut NodeTree,
        changes: &[Change],
        by: Option<&str>,
    ) {
        if changes.is_empty() {
            return;
        }
        if by.is_some() {
            self.review_texts(changes);
        }
        let mut states = BTreeMap::new();
        for change in changes {
            if let Some(state) = self.change_open(tree, change, None) {
                states.entry(change.path.clone()).or_insert(state);
            }
        }
        self.search.done = Some(Done {
            changes: find::joined(changes),
            states,
            by: by.map(str::to_string),
        });
        self.after_replace(tree, changes);
    }

    /// Put back what the last replacement changed: everything, or nothing
    /// and why.
    pub(super) fn undo_replace(&mut self, tree: &mut NodeTree) -> Result<Vec<String>, String> {
        let root = self.files_root().ok_or("no game is open")?;
        let mut open = self.open_texts(tree);
        let done = self.search.done.take().ok_or("nothing to put back")?;
        let back = match find::undo(&root, &mut open, &done.changes) {
            Ok(back) => back,
            Err(e) => {
                self.search.done = Some(done);
                return Err(e);
            }
        };
        for change in &back {
            self.change_open(tree, change, done.states.get(&change.path));
        }
        self.after_replace(tree, &back);
        let said = format!("Put back {}", count(back.len(), "file", "files"));
        self.status.clone_from(&said);
        self.search.said = Some(said);
        self.search.error = None;
        self.search.answered = None;
        self.search.wait = 0.0;
        Ok(back.into_iter().map(|c| c.path).collect())
    }

    /// `change` in the script view, when its file is open there; its undo
    /// steps stay, or are `back`'s. What the text was before.
    pub(super) fn change_open(
        &mut self,
        tree: &mut NodeTree,
        change: &Change,
        back: Option<&TextEditState>,
    ) -> Option<TextEditState> {
        let file = self.files_root()?.join(&change.path);
        let s = self.scripts.iter_mut().find(|s| s.path == change.path)?;
        let before = std::mem::replace(&mut s.text, change.after.replace("\r\n", "\n"));
        if s.saved == before {
            s.saved.clone_from(&s.text);
            s.stamp = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        }
        let after = s.text.clone();
        self.debug.follow_edit(&change.path, &before, &after);
        let mut aside = TextEdit::new();
        let shown = self.box_path.as_ref() == Some(&change.path);
        let e = if shown {
            self.code_box(tree)?
        } else {
            aside.put_state(self.edits.remove(&change.path)?);
            &mut aside
        };
        let was = e.take_state();
        let mut count = 0;
        match back {
            Some(back) if back.text() == after => e.put_state(back.clone()),
            _ => {
                e.put_state(was.clone());
                count = change_lines(e, change);
            }
        }
        if e.text() != after {
            e.set_text(&after);
        }
        if !shown {
            self.edits.insert(change.path.clone(), aside.take_state());
        }
        if count > 1 {
            // Each holds the whole text twice.
            let over = (self.search.steps.len() + 1).saturating_sub(STEPS);
            self.search.steps.drain(..over);
            self.search.steps.push(Steps {
                before,
                after,
                count,
            });
        }
        Some(was)
    }

    /// As after a save, for the files `changes` wrote.
    fn after_replace(&mut self, tree: &mut NodeTree, changes: &[Change]) {
        if self.play_window.is_some() {
            self.tell_breakpoints();
        }
        self.assist.forget();
        for change in changes {
            self.shaders_saved |= change.path.ends_with(".eshader");
            self.script_infos.remove(&change.path);
        }
        self.inspector_stale = true;
        if self.script_view {
            self.check_script(tree);
            self.show_doc(tree);
        }
    }

    // --- For a client ---

    /// `find_in_project`.
    pub(super) fn bridge_find_text(
        &mut self,
        args: &serde_json::Value,
        tree: &mut NodeTree,
    ) -> crate::bridge::Reply {
        let root = self.searched_game()?;
        let open = self.open_texts(tree);
        let found = find::find_report(&root, &open, &super::bridge_view::args_of(args)?)?;
        Ok(super::review_view::json_of(&found))
    }

    /// `replace_in_project`.
    pub(super) fn bridge_replace(
        &mut self,
        args: &serde_json::Value,
        who: &str,
        tree: &mut NodeTree,
    ) -> crate::bridge::Reply {
        let root = self.searched_game()?;
        let log = |app: &mut Self, what: String| {
            let line = format!("Bridge · {who}: {what}");
            app.output.push(crate::play::OutputLine::Info(line));
        };
        if args["undo"] == true {
            match &self.search.done {
                None => return Err("nothing to put back".into()),
                Some(done) if done.by.is_none() => {
                    return Err("the last replacement is the user's: only they undo it".into());
                }
                Some(_) => {}
            }
            let files = self.undo_replace(tree)?;
            log(self, format!("Undo Replace ({} files)", files.len()));
            return Ok(serde_json::json!({ "put_back": files }));
        }
        let mut args = super::bridge_view::args_of(args)?;
        args.remove("undo");
        let mut open = self.open_texts(tree);
        let (report, changes) = find::replace_report(&root, &mut open, &args)?;
        if !changes.is_empty() {
            self.take_changes(tree, &changes, Some(who));
            let files = count(changes.len(), "file", "files");
            log(self, format!("Replace in {files}"));
            self.status = format!("{who} replaced text in {files}: Undo Replace is in Search");
        }
        Ok(super::review_view::json_of(&report))
    }

    fn searched_game(&self) -> Result<std::path::PathBuf, String> {
        match &self.project {
            Some(_) => self.files_root().ok_or_else(|| "no game is open".into()),
            None => Err("no game is open: this looks in a game's files".into()),
        }
    }
}
