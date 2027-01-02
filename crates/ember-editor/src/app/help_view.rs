//! Help (v0.5 D13, ADR-117): the editor's documentation in a window,
//! offline. Help › Help, or F1 (with a node selected: that node's page).
//!
//! ```text
//! ┌────────────────┬─────────────────────────────────────────────┐
//! │ [🔍 Search   ] │ Sprite                            Back   × │  header
//! │ START          │ Draws a picture, or a part of one           │
//! │ ▸ Help         ├─────────────────────────────────────────────┤
//! │ GUIDES         │ Draws an image from the project, whole or…  │  page
//! │   Aseprite …   │ ## Properties                               │  (scrolls)
//! │ NODES          │ | Name | Kind | Default | What it does |    │
//! │   Sprite       │                                             │
//! └────────────────┴─────────────────────────────────────────────┘
//! ```
//!
//! The list shows every page by part (Start, Guides, Luau API, Nodes,
//! Changes); typing in the search ranks them instead ([`Bundle::search`]).
//! ↑ ↓ open the page above or below, a click on a link opens its page
//! (a web address opens in the browser), Back (or Alt+←) goes back,
//! Esc, F1, the × or a click beside the card closes. The pages are
//! drawn by [`PageView`] from [`crate::help::layout`].

use super::dialog::{self, FIELD_H, HEADER_H, MARGIN, NAV_PAD, PAGE_PAD, RADIUS, ghost};
use super::image_view::Picture;
use super::style::{self, space};
use super::{EditorApp, Panels, add, is_shown, node_mut, set_label, set_visible};
use crate::help::layout::{self, Fill, Font, Ink, Laid, Metrics, Tone};
use crate::help::markdown::{self, Block};
use crate::help::{Bundle, Section};
use crate::icons::IconSheet;
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Input, Key, MouseButton};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::{Arc, Mutex};

/// The list's width.
pub const NAV_W: f32 = 248.0;
/// A page row, a part's title row, and the room around them.
pub const ROW_H: f32 = 28.0;
pub const GROUP_H: f32 = 30.0;
const LIST_PAD: f32 = space::XS;
/// The most a card grows to: a page reads best at about 80 letters.
pub const MAX_SIZE: Vec2 = Vec2::new(1120.0, 820.0);

/// Which page Help opens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpTarget {
    /// What F1 opens: the selected node's page, else the start page.
    Context,
    /// The changes of the editor's version.
    WhatsNew,
    /// A page by id (`changes/index`).
    Page(String),
    /// The start page with this typed in the search (a dev aid).
    Search(String),
}

// --- The list ---------------------------------------------------------------

/// A row of the list.
#[derive(Debug, Clone, PartialEq)]
pub enum TopicRow {
    /// A part's title.
    Group(&'static str),
    /// A page: its index in the bundle, its title, and (in search
    /// results) its part.
    Page {
        page: usize,
        title: String,
        part: Option<&'static str>,
    },
}

impl TopicRow {
    fn height(&self) -> f32 {
        match self {
            Self::Group(_) => GROUP_H,
            Self::Page { .. } => ROW_H,
        }
    }

    pub fn page(&self) -> Option<usize> {
        match self {
            Self::Page { page, .. } => Some(*page),
            Self::Group(_) => None,
        }
    }
}

/// The rows for `query`: every page under its part while it is empty,
/// else the search's results, best first.
pub fn topic_rows(bundle: &Bundle, query: &str) -> Vec<TopicRow> {
    if query.trim().is_empty() {
        let mut rows = Vec::new();
        for section in Section::ALL {
            let mut first = true;
            for (i, p) in bundle.pages.iter().enumerate() {
                if p.section != section {
                    continue;
                }
                if first {
                    rows.push(TopicRow::Group(section.title()));
                    first = false;
                }
                rows.push(TopicRow::Page {
                    page: i,
                    title: p.title.clone(),
                    part: None,
                });
            }
        }
        return rows;
    }
    bundle
        .search(query)
        .into_iter()
        .map(|i| TopicRow::Page {
            page: i,
            title: bundle.pages[i].title.clone(),
            part: Some(bundle.pages[i].section.title()),
        })
        .collect()
}

/// A page row of the list was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopicPressed {
    pub list: NodeId,
    pub row: usize,
}

/// The list of pages, drawn in one control inside a `ScrollContainer`.
pub struct TopicList {
    name: String,
    base: ControlBase,
    pub rows: Vec<TopicRow>,
    /// The row of the page shown, and the row under the pointer.
    pub current: Option<usize>,
    pub hover: Option<usize>,
    /// Said when there are no rows.
    pub empty: String,
}

impl TopicList {
    pub fn new() -> Self {
        Self {
            name: "TopicList".into(),
            base: ControlBase::new(),
            rows: Vec::new(),
            current: None,
            hover: None,
            empty: String::new(),
        }
    }

    /// Each row's top, from the list's top.
    pub fn tops(&self) -> Vec<f32> {
        let mut y = LIST_PAD;
        self.rows
            .iter()
            .map(|r| {
                let top = y;
                y += r.height();
                top
            })
            .collect()
    }

    pub fn height(&self) -> f32 {
        2.0 * LIST_PAD + self.rows.iter().map(TopicRow::height).sum::<f32>()
    }

    pub fn row_rect(&self, i: usize) -> Option<Rect> {
        let r = self.rect();
        let top = *self.tops().get(i)?;
        Some(Rect::new(r.x, r.y + top, r.w, self.rows[i].height()))
    }

    /// The page row under `pos`, if any.
    pub fn row_at(&self, pos: Vec2) -> Option<usize> {
        (0..self.rows.len()).find(|&i| {
            self.rows[i].page().is_some() && self.row_rect(i).is_some_and(|r| r.contains(pos))
        })
    }
}

impl Default for TopicList {
    fn default() -> Self {
        Self::new()
    }
}

super::atlas::editor_control!(TopicList, "EditorHelpTopics");

/// The size, font and colour of the theme's `role`.
fn role(ui: &UiDrawContext, role: TextRole) -> (f32, Option<ember_servers::FontId>, Color) {
    let (size, font, color) = ui.theme().text_style(role);
    (size, ui.theme().font(font), color)
}

impl Control for TopicList {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, self.height())
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        if let Some(row) = self.row_at(pos) {
            self.current = Some(row);
            self.base.emit(move |list| TopicPressed { list, row });
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let rect = self.rect();
        let (body, _, _) = role(ui, TextRole::Body);
        if self.rows.is_empty() {
            let m = ui.render().measure_line(None, &self.empty, body);
            let at = Vec2::new(
                (rect.x + (rect.w - m.width) / 2.0).max(rect.x).round(),
                rect.y + space::XL + m.offset_y,
            );
            ui.draw_text(&self.empty, at, body, p.text_muted);
            return;
        }
        let (section, strong, section_color) = role(ui, TextRole::Section);
        let (caption, _, _) = role(ui, TextRole::Caption);
        for (i, row) in self.rows.iter().enumerate() {
            let Some(r) = self.row_rect(i) else { continue };
            match row {
                TopicRow::Group(title) => {
                    let title = title.to_uppercase();
                    let m = ui.render().measure_line(strong, &title, section);
                    let at = Vec2::new(
                        r.x + space::SM,
                        r.y + r.h - space::SM - m.height + m.offset_y,
                    );
                    ui.draw_text_in(strong, &title, at, section, section_color);
                }
                TopicRow::Page { title, part, .. } => {
                    let on = self.current == Some(i);
                    if on {
                        ui.draw_background_rounded(r, 7.0, p.selection);
                    } else if self.hover == Some(i) {
                        ui.draw_background_rounded(r, 7.0, p.button_hover);
                    }
                    let mid = r.y + r.h / 2.0;
                    let x = r.x + space::SM;
                    let mut room = r.w - 2.0 * space::SM;
                    if let Some(part) = part {
                        let m = ui.render().measure_line(None, part, caption);
                        let at = Vec2::new(
                            r.x + r.w - space::SM - m.width,
                            (mid - m.height / 2.0 + m.offset_y).round(),
                        );
                        ui.draw_text(part, at, caption, p.text_muted);
                        room -= m.width + space::SM;
                    }
                    let shown = {
                        let rs = ui.render();
                        Label::fitted(title, room, |t| rs.measure_line(None, t, body).width)
                    };
                    let m = ui.render().measure_line(None, &shown, body);
                    let color = if on { p.text_strong } else { p.text };
                    ui.draw_text(
                        &shown,
                        Vec2::new(x, (mid - m.height / 2.0 + m.offset_y).round()),
                        body,
                        color,
                    );
                }
            }
        }
    }
}

ember_ui::control_node!(TopicList);

// --- The page -----------------------------------------------------------------

/// A link on a page was pressed: its target, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPressed {
    pub view: NodeId,
    pub target: String,
}

/// The layout kept from the last measure: for this width and blocks.
#[derive(Default)]
struct Kept {
    width: f32,
    revision: u64,
    laid: Option<Arc<Laid>>,
}

/// One page, laid out at [`width`](Self::width) when measured (so the
/// scroll knows its height) and drawn from that layout.
pub struct PageView {
    name: String,
    base: ControlBase,
    blocks: Vec<Block>,
    revision: u64,
    /// The width it is laid out at (the page column's), set by the
    /// window when it is placed.
    pub width: f32,
    /// What shows of it (the scroll's viewport): only that is drawn.
    pub clip: Rect,
    /// The link under the pointer (its index in the layout's links).
    pub hover: Option<String>,
    /// A game's note (ADR-130): larger headings, and its pictures by
    /// their target as written.
    pub note: bool,
    pictures: Arc<std::collections::HashMap<String, Arc<Picture>>>,
    /// Pictures of a page shown before, released at the next draw.
    retired: Mutex<Vec<Arc<Picture>>>,
    kept: Mutex<Kept>,
}

impl PageView {
    pub fn new() -> Self {
        Self {
            name: "PageView".into(),
            base: ControlBase::new(),
            blocks: Vec::new(),
            revision: 0,
            width: 0.0,
            clip: Rect::default(),
            hover: None,
            note: false,
            pictures: Arc::default(),
            retired: Mutex::new(Vec::new()),
            kept: Mutex::new(Kept::default()),
        }
    }

    pub fn set_blocks(&mut self, blocks: Vec<Block>) {
        self.blocks = blocks;
        self.revision += 1;
        self.hover = None;
    }

    /// Show a note's `blocks` with its `pictures` (by target).
    pub fn set_note(
        &mut self,
        blocks: Vec<Block>,
        pictures: std::collections::HashMap<String, Arc<Picture>>,
    ) {
        if let Ok(mut r) = self.retired.lock() {
            r.extend(self.pictures.values().cloned());
        }
        self.note = true;
        self.pictures = Arc::new(pictures);
        self.set_blocks(blocks);
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The layout from the last measure, if it is for these blocks.
    pub fn laid(&self) -> Option<Arc<Laid>> {
        let kept = self.kept.lock().ok()?;
        (kept.revision == self.revision)
            .then(|| kept.laid.clone())
            .flatten()
    }

    /// The link under `pos` (screen pixels).
    pub fn link_at(&self, pos: Vec2) -> Option<String> {
        let r = self.rect();
        let laid = self.laid()?;
        laid.link_at(pos - Vec2::new(r.x, r.y)).map(String::from)
    }

    fn lay_out(&self, measure: &layout::Measure, metrics: &Metrics) -> Arc<Laid> {
        let width = self.width.max(1.0);
        if let Ok(kept) = self.kept.lock()
            && kept.revision == self.revision
            && kept.width == width
            && let Some(l) = &kept.laid
        {
            return l.clone();
        }
        let pictures = self.pictures.clone();
        let size = move |t: &str| pictures.get(t).map(|p| p.size());
        let laid = Arc::new(layout::lay_out_with(
            &self.blocks,
            width,
            metrics,
            measure,
            &size,
        ));
        if let Ok(mut kept) = self.kept.lock() {
            *kept = Kept {
                width,
                revision: self.revision,
                laid: Some(laid.clone()),
            };
        }
        laid
    }
}

impl Default for PageView {
    fn default() -> Self {
        Self::new()
    }
}

super::atlas::editor_control!(PageView, "EditorHelpPage");

fn metrics(theme: &Theme) -> Metrics {
    Metrics::from_sizes(
        theme.font_size,
        theme.font_size_large,
        theme.font_size_small,
    )
}

/// A note's type sizes: a document's headings, a step apart.
fn note_metrics(theme: &Theme) -> Metrics {
    let body = theme.font_size;
    Metrics {
        body,
        code: (theme.font_size_small + body) / 2.0,
        h1: (body * 1.85).round(),
        h2: (body * 1.45).round(),
        h3: (body * 1.15).round(),
    }
}

impl PageView {
    fn metrics_for(&self, theme: &Theme) -> Metrics {
        if self.note {
            note_metrics(theme)
        } else {
            metrics(theme)
        }
    }
}

/// A callout's colour.
fn tone_color(p: &style::EditorTheme, tone: Tone) -> Color {
    match tone {
        Tone::Note => p.file_script,
        Tone::Tip => p.success,
        Tone::Warning => p.warning,
        Tone::Danger => p.error,
        Tone::Quiet => p.text_secondary,
    }
}

fn font_of(theme: &Theme, font: Font) -> Option<ember_servers::FontId> {
    theme.font(match font {
        Font::Body => FontRole::Body,
        Font::Strong => FontRole::Strong,
        Font::Mono => FontRole::Mono,
    })
}

impl Control for PageView {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        let theme = m.theme().clone();
        let measure = |f: Font, size: f32, t: &str| m.text_in(t, size, font_of(&theme, f)).x;
        let laid = self.lay_out(&measure, &self.metrics_for(&theme));
        Vec2::new(0.0, laid.height)
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        if let Some(target) = self.link_at(pos) {
            self.base.emit(move |view| LinkPressed { view, target });
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let theme = ui.theme().clone();
        let laid = match self.laid() {
            Some(l) => l,
            None => {
                let r = ui.render();
                let measure =
                    |f: Font, size: f32, t: &str| r.measure_line(font_of(&theme, f), t, size).width;
                self.lay_out(&measure, &self.metrics_for(&theme))
            }
        };
        let retired = self
            .retired
            .lock()
            .map(|mut r| std::mem::take(&mut *r))
            .unwrap_or_default();
        for old in retired {
            if Arc::strong_count(&old) == 1 {
                old.release(ui.render());
            }
        }
        let rect = self.rect();
        let origin = Vec2::new(rect.x, rect.y);
        // Only what the scroll shows.
        let (lo, hi) = if self.clip.h > 0.0 {
            (self.clip.y - rect.y, self.clip.y + self.clip.h - rect.y)
        } else {
            (f32::MIN, f32::MAX)
        };
        for s in &laid.shapes {
            if s.rect.y + s.rect.h < lo || s.rect.y > hi {
                continue;
            }
            let r = Rect::new(origin.x + s.rect.x, origin.y + s.rect.y, s.rect.w, s.rect.h);
            let color = match s.fill {
                // The nav's shade reads on the page in both themes.
                Fill::Code | Fill::Props => p.dialog_nav,
                Fill::Head => p.keycap,
                Fill::Line => p.line,
                Fill::Callout(t) => tone_color(&p, t).with_alpha(0.12),
                Fill::CalloutBar(t) => tone_color(&p, t),
                Fill::Missing => {
                    ui.draw_border_rounded(r, s.radius, 1.0, p.line);
                    continue;
                }
                Fill::TaskBox => {
                    ui.draw_border_rounded(r, s.radius, 1.5, p.text_muted);
                    continue;
                }
                Fill::TaskDone => {
                    ui.draw_background_rounded(r, s.radius, p.accent);
                    let c = Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
                    ui.draw_check(c, r.w * 0.7, p.accent_text);
                    continue;
                }
            };
            if s.radius > 0.0 {
                ui.draw_background_rounded(r, s.radius, color);
            } else {
                ui.draw_background(r, color);
            }
        }
        // Each face's height and baseline, measured once a frame.
        let mut faces: Vec<(Font, f32, f32, f32)> = Vec::new();
        for run in &laid.runs {
            if run.top + run.line_h < lo || run.top > hi {
                continue;
            }
            let font = font_of(&theme, run.font);
            let (h, oy) = match faces.iter().find(|f| f.0 == run.font && f.1 == run.size) {
                Some(f) => (f.2, f.3),
                None => {
                    let m = ui.render().measure_line(font, "Ag", run.size);
                    faces.push((run.font, run.size, m.height, m.offset_y));
                    (m.height, m.offset_y)
                }
            };
            let color = match run.ink {
                Ink::Text | Ink::Code => p.text,
                Ink::Strong => p.text_strong,
                Ink::Secondary => p.text_secondary,
                Ink::Link => p.accent_fg,
                Ink::Tone(t) => tone_color(&p, t),
            };
            let y = origin.y + run.top + ((run.line_h - h) / 2.0).round() + oy;
            ui.draw_text_in(
                font,
                &run.text,
                Vec2::new(origin.x + run.x, y),
                run.size,
                color,
            );
        }
        // A note's pictures.
        for (r, target) in &laid.images {
            if r.y + r.h < lo || r.y > hi {
                continue;
            }
            if let Some(pic) = self.pictures.get(target) {
                let dst = Rect::new(origin.x + r.x, origin.y + r.y, r.w, r.h);
                pic.draw(ui.render(), dst, Color::WHITE);
            }
        }
        // The link under the pointer is underlined.
        if let Some(target) = &self.hover
            && let Some(i) = laid.links.iter().position(|l| l == target)
        {
            for (r, _) in laid.boxes.iter().filter(|(_, at)| *at == i) {
                let line = Rect::new(origin.x + r.x, origin.y + r.y + r.h - 4.0, r.w, 1.0);
                ui.draw_background(line, p.accent_fg);
            }
        }
    }
}

ember_ui::control_node!(PageView);

/// `page`'s blocks as the window shows them: without the first heading
/// when it only repeats the title the header shows.
pub fn page_blocks(markdown: &str, title: &str) -> Vec<Block> {
    let mut blocks = markdown::parse(markdown);
    if let Some(Block::Heading {
        level: 1, spans, ..
    }) = blocks.first()
        && markdown::plain_text(spans) == title
    {
        blocks.remove(0);
    }
    blocks
}

// --- The window ---------------------------------------------------------------

/// The card's parts, placed by [`HelpWindow::place`].
#[derive(Debug, Clone, Copy, PartialEq)]
struct Parts {
    nav_round: NodeId,
    nav_square: NodeId,
    nav_line: NodeId,
    nav_box: NodeId,
    header_box: NodeId,
    header_line: NodeId,
    frame: NodeId,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorHelp"]
pub struct HelpWindow {
    pub name: String,
    pub scrim: NodeId,
    pub card: NodeId,
    parts: Parts,
    pub search: NodeId,
    pub list_scroll: NodeId,
    pub list: NodeId,
    pub title: NodeId,
    pub hint: NodeId,
    pub back: NodeId,
    pub close: NodeId,
    pub page_scroll: NodeId,
    pub page: NodeId,
    /// The pages, made the first time Help opens.
    pub bundle: Option<Arc<Bundle>>,
    pub query: String,
    pub rows: Vec<TopicRow>,
    /// The page shown.
    pub current: Option<usize>,
    /// Pages to go back to, with where they were scrolled.
    pub history: Vec<(usize, f32)>,
    /// A heading to scroll to once the page is laid out.
    pub pending_anchor: Option<String>,
    /// The lit row to scroll to once the list is laid out; `centre`d
    /// when Help opens.
    pub pending_reveal: bool,
    pub centre_reveal: bool,
    pub ui_root: NodeId,
}

fn fill(tree: &mut NodeTree, parent: NodeId, color: Color, radius: f32) -> NodeId {
    let mut p = Panel::new().with_background(color).with_border(0.0, None);
    if radius > 0.0 {
        p = p.with_corner_radius(radius);
    }
    add(tree, parent, p)
}

impl HelpWindow {
    /// A hidden window under `ui_root`.
    pub fn build(tree: &mut NodeTree, ui_root: NodeId) -> Self {
        let p = style::palette();
        let scrim = add(tree, ui_root, Panel::scrim(p.overlay));
        let card = add(
            tree,
            scrim,
            Panel::new()
                .with_background(p.dialog)
                .with_border(0.0, None)
                .with_corner_radius(RADIUS)
                .floating(),
        );
        let nav_round = fill(tree, card, p.dialog_nav, RADIUS);
        let nav_square = fill(tree, card, p.dialog_nav, 0.0);
        let nav_line = fill(tree, card, p.line, 0.0);
        let nav_box = add(tree, card, VBox::new().with_spacing(space::SM));
        let search = add(
            tree,
            nav_box,
            TextInput::new()
                .with_placeholder("Search Help")
                .with_min_size(Vec2::new(0.0, FIELD_H)),
        );
        let list_scroll = add(
            tree,
            nav_box,
            ScrollContainer::new().overlay_bar().expanding(),
        );
        let list = add(tree, list_scroll, TopicList::new());

        let header_box = add(tree, card, HBox::new().with_spacing(space::SM));
        let words = add(
            tree,
            header_box,
            VBox::new().with_spacing(space::XXS).expanding(),
        );
        style::spacer(tree, words);
        let title = add(tree, words, dialog::title_label("").with_ellipsis());
        let hint = add(
            tree,
            words,
            Label::new("")
                .with_role(TextRole::Secondary)
                .with_ellipsis(),
        );
        style::spacer(tree, words);
        let back_col = add(tree, header_box, VBox::new());
        style::spacer(tree, back_col);
        let back = add(tree, back_col, ghost("Back").with_tooltip("Back (Alt+←)"));
        style::spacer(tree, back_col);
        let close = dialog::close_centred(tree, header_box);
        let header_line = fill(tree, card, p.line, 0.0);
        let page_scroll = add(tree, card, ScrollContainer::new().overlay_bar());
        let column = add(
            tree,
            page_scroll,
            VBox::new().with_padding(Margins::new(
                PAGE_PAD,
                space::LG,
                PAGE_PAD,
                space::DIALOG_PAD,
            )),
        );
        let page = add(tree, column, PageView::new());
        let frame = add(
            tree,
            card,
            Panel::new()
                .with_background(Color::new(0.0, 0.0, 0.0, 0.0))
                .with_border(1.0, Some(p.dialog_border))
                .with_corner_radius(RADIUS),
        );
        set_visible(tree, scrim, false);
        Self {
            name: "Help".into(),
            scrim,
            card,
            parts: Parts {
                nav_round,
                nav_square,
                nav_line,
                nav_box,
                header_box,
                header_line,
                frame,
            },
            search,
            list_scroll,
            list,
            title,
            hint,
            back,
            close,
            page_scroll,
            page,
            bundle: None,
            query: String::new(),
            rows: Vec::new(),
            current: None,
            history: Vec::new(),
            pending_anchor: None,
            pending_reveal: false,
            centre_reveal: false,
            ui_root,
        }
    }

    /// The card's rect in a window of `window`'s size: [`MARGIN`] from
    /// its edges up to [`MAX_SIZE`], centred (as the settings dialogs).
    pub fn rect_for(window: Vec2) -> Rect {
        let fit = (window - 2.0 * MARGIN)
            .min(MAX_SIZE)
            .max(dialog::MIN_SIZE)
            .round();
        let x = ((window.x - fit.x) / 2.0).max(0.0).round();
        let y = ((window.y - fit.y) / 2.0).max(0.0).round();
        Rect::new(x, y, fit.x, fit.y)
    }

    /// Centre the card in a window of `window`'s size and lay it out.
    pub fn place(&self, tree: &mut NodeTree, window: Vec2) {
        let r = Self::rect_for(window);
        let (w, h) = (r.w, r.h);
        super::place::<Panel>(tree, self.card, Vec2::new(r.x, r.y), Vec2::new(w, h));
        let at = |tree: &mut NodeTree, id: NodeId, x: f32, y: f32, pw: f32, ph: f32| {
            let size = Vec2::new(pw.max(0.0), ph.max(0.0));
            if let Some(n) = tree.get_mut(id) {
                let any = n.as_any_mut();
                let base = if let Some(c) = any.downcast_mut::<Panel>() {
                    Some(c.base_mut())
                } else if let Some(c) = any.downcast_mut::<VBox>() {
                    Some(c.base_mut())
                } else if let Some(c) = any.downcast_mut::<HBox>() {
                    Some(c.base_mut())
                } else {
                    any.downcast_mut::<ScrollContainer>().map(|c| c.base_mut())
                };
                if let Some(b) = base {
                    b.offset = Vec2::new(x, y);
                    b.min_size = size;
                }
            }
        };
        let q = self.parts;
        let page_w = w - NAV_W - 1.0;
        at(tree, q.nav_round, 0.0, 0.0, NAV_W, h);
        at(tree, q.nav_square, NAV_W - RADIUS, 0.0, RADIUS, h);
        at(tree, q.nav_line, NAV_W, 0.0, 1.0, h);
        at(
            tree,
            q.nav_box,
            NAV_PAD,
            NAV_PAD + space::XS,
            NAV_W - 2.0 * NAV_PAD,
            h - 2.0 * NAV_PAD - space::XS,
        );
        at(
            tree,
            q.header_box,
            NAV_W + 1.0 + PAGE_PAD,
            0.0,
            page_w - 2.0 * PAGE_PAD,
            HEADER_H,
        );
        at(tree, q.header_line, NAV_W + 1.0, HEADER_H, page_w, 1.0);
        at(
            tree,
            self.page_scroll,
            NAV_W + 1.0,
            HEADER_H + 1.0,
            page_w,
            h - HEADER_H - 1.0 - RADIUS / 2.0,
        );
        at(tree, q.frame, 0.0, 0.0, w, h);
        if let Some(v) = node_mut::<PageView>(tree, self.page) {
            v.width = (page_w - 2.0 * PAGE_PAD).max(0.0);
        }
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.scrim)
    }

    /// Show it on the page `id` (the start page when there is none),
    /// the search set to `query` and focused.
    pub fn open(&mut self, tree: &mut NodeTree, bundle: Arc<Bundle>, id: &str, query: &str) {
        self.bundle = Some(bundle.clone());
        set_visible(tree, self.scrim, true);
        if let Some(f) = node_mut::<TextInput>(tree, self.search) {
            f.set_text(query);
        }
        self.history.clear();
        self.set_query(tree, query);
        let page = bundle
            .find(id)
            .or_else(|| bundle.find("index"))
            .unwrap_or(0);
        self.show(tree, page, None, false);
        self.centre_reveal = true;
        if let Some(r) = node_mut::<UiRoot>(tree, self.ui_root) {
            r.request_focus(Some(self.search));
        }
    }

    pub fn close(&self, tree: &mut NodeTree) {
        set_visible(tree, self.scrim, false);
        if let Some(r) = node_mut::<UiRoot>(tree, self.ui_root) {
            r.request_focus(None);
        }
    }

    pub fn set_icons(&mut self, tree: &mut NodeTree, sheet: IconSheet) {
        if let Some(f) = node_mut::<TextInput>(tree, self.search) {
            f.icon = Some(sheet.image(crate::icons::Icon::Search));
        }
        dialog::paint_close(tree, self.close, sheet);
    }

    /// The list for `query`, the page shown lit in it.
    pub fn set_query(&mut self, tree: &mut NodeTree, query: &str) {
        let Some(bundle) = self.bundle.clone() else {
            return;
        };
        self.query = query.to_string();
        self.rows = topic_rows(&bundle, query);
        if let Some(l) = node_mut::<TopicList>(tree, self.list) {
            l.rows = self.rows.clone();
            l.hover = None;
            l.empty = format!("Nothing matches \u{201c}{}\u{201d}", query.trim());
        }
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.list_scroll) {
            s.set_scroll(0.0);
        }
        self.light_current(tree);
    }

    /// The row of the page shown, lit (or none when it is not listed).
    fn light_current(&self, tree: &mut NodeTree) {
        let row = self
            .current
            .and_then(|c| self.rows.iter().position(|r| r.page() == Some(c)));
        if let Some(l) = node_mut::<TopicList>(tree, self.list) {
            l.current = row;
        }
    }

    /// Show page `page`, scrolled to `anchor` (a heading) or its top;
    /// `remember` puts the page shown before on the Back list.
    pub fn show(
        &mut self,
        tree: &mut NodeTree,
        page: usize,
        anchor: Option<String>,
        remember: bool,
    ) {
        let Some(bundle) = self.bundle.clone() else {
            return;
        };
        let Some(p) = bundle.pages.get(page) else {
            return;
        };
        let scroll =
            node_mut::<ScrollContainer>(tree, self.page_scroll).map_or(0.0, |s| s.scroll());
        if let Some(c) = self.current
            && remember
            && (c != page || anchor.is_some())
        {
            self.history.push((c, scroll));
        }
        let same = self.current == Some(page);
        self.current = Some(page);
        set_label(tree, self.title, p.title.clone());
        set_label(tree, self.hint, p.hint.clone());
        if !same && let Some(v) = node_mut::<PageView>(tree, self.page) {
            v.set_blocks(page_blocks(&p.markdown, &p.title));
        }
        if !same && let Some(s) = node_mut::<ScrollContainer>(tree, self.page_scroll) {
            s.set_scroll(0.0);
        }
        self.pending_anchor = anchor;
        self.light_current(tree);
        self.sync_back(tree);
        self.pending_reveal = true;
    }

    /// Back to the page before, where it was scrolled.
    pub fn go_back(&mut self, tree: &mut NodeTree) {
        let Some((page, scroll)) = self.history.pop() else {
            return;
        };
        self.show(tree, page, None, false);
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.page_scroll) {
            s.set_scroll(scroll);
        }
    }

    fn sync_back(&self, tree: &mut NodeTree) {
        if let Some(b) = node_mut::<Button>(tree, self.back) {
            b.set_disabled(self.history.is_empty());
        }
    }

    /// Follow a link of the page shown: another page (or a heading of
    /// it), or a web address in the browser. Says what went wrong.
    pub fn follow(&mut self, tree: &mut NodeTree, target: &str) -> Option<String> {
        let bundle = self.bundle.clone()?;
        if target.starts_with("http://") || target.starts_with("https://") {
            return crate::files::open_outside(std::path::Path::new(target))
                .err()
                .map(|e| format!("Cannot open {target}: {e}"));
        }
        let from = bundle.pages.get(self.current?)?.id.clone();
        match bundle.resolve(&from, target) {
            Some((page, anchor)) => {
                self.show(tree, page, anchor, true);
                None
            }
            None => Some(format!("No page for {target}")),
        }
    }

    /// Open the page `by` rows above or below the one shown (↑ ↓).
    pub fn step(&mut self, tree: &mut NodeTree, by: isize) {
        let pages: Vec<usize> = self.rows.iter().filter_map(TopicRow::page).collect();
        if pages.is_empty() {
            return;
        }
        let at = self
            .current
            .and_then(|c| pages.iter().position(|&p| p == c));
        let next = match at {
            Some(i) => (i as isize + by).clamp(0, pages.len() as isize - 1) as usize,
            None if by > 0 => 0,
            None => pages.len() - 1,
        };
        if Some(pages[next]) != self.current {
            self.show(tree, pages[next], None, true);
        }
    }

    /// Scroll the list so the lit row shows (in the middle, `centre`).
    fn reveal(&self, tree: &mut NodeTree, centre: bool) {
        let Some(l) = tree.get_as::<TopicList>(self.list) else {
            return;
        };
        let Some(row) = l.current else { return };
        let tops = l.tops();
        let Some(&top) = tops.get(row) else { return };
        // The part's title above a first row shows too.
        let top = if row > 0 && self.rows[row - 1].page().is_none() {
            tops[row - 1]
        } else {
            top
        };
        let bottom = top + ROW_H + LIST_PAD;
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.list_scroll) {
            let view = s.rect().h;
            let at = s.scroll();
            if centre && (top < at || bottom > at + view) {
                s.set_scroll((top - (view - ROW_H) / 2.0).max(0.0));
            } else if top < at {
                s.set_scroll(top);
            } else if bottom > at + view {
                s.set_scroll(bottom - view);
            }
        }
    }

    /// `pos` is outside the card.
    pub fn outside(&self, tree: &NodeTree, pos: Vec2) -> bool {
        tree.get_as::<Panel>(self.card)
            .is_some_and(|c| !c.rect().contains(pos))
    }

    /// Each frame while open: what shows of the page, the link under
    /// the pointer, the list's hover, and a heading to scroll to.
    pub fn frame(&mut self, tree: &mut NodeTree, pointer: Vec2) {
        let viewport = tree
            .get_as::<ScrollContainer>(self.page_scroll)
            .map(|s| s.rect())
            .unwrap_or_default();
        let over_page = viewport.contains(pointer);
        if let Some(v) = node_mut::<PageView>(tree, self.page) {
            v.clip = viewport;
            v.hover = over_page.then(|| v.link_at(pointer)).flatten();
        }
        let over_list = tree
            .get_as::<ScrollContainer>(self.list_scroll)
            .is_some_and(|s| s.rect().contains(pointer));
        let hover = over_list
            .then(|| tree.get_as::<TopicList>(self.list)?.row_at(pointer))
            .flatten();
        if let Some(l) = node_mut::<TopicList>(tree, self.list) {
            l.hover = hover;
        }
        let laid_out = tree
            .get_as::<ScrollContainer>(self.list_scroll)
            .is_some_and(|s| s.rect().h > 0.0);
        if self.pending_reveal && laid_out {
            self.reveal(tree, self.centre_reveal);
            self.pending_reveal = false;
            self.centre_reveal = false;
        }
        if let Some(anchor) = self.pending_anchor.clone() {
            let y = tree
                .get_as::<PageView>(self.page)
                .and_then(|v| v.laid())
                .map(|l| l.anchor(&anchor));
            // Once laid out: scroll there (or stay at the top when the
            // heading is not there).
            if let Some(y) = y {
                if let Some(y) = y
                    && let Some(s) = node_mut::<ScrollContainer>(tree, self.page_scroll)
                {
                    s.set_scroll((y + space::LG - space::SM).max(0.0));
                }
                self.pending_anchor = None;
            }
        }
    }

    /// Scroll the page by `pages` of its height (Page Up / Down).
    pub fn scroll_page(&self, tree: &mut NodeTree, pages: f32) {
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.page_scroll) {
            let view = s.rect().h - space::XXL;
            let at = s.scroll();
            s.set_scroll((at + pages * view.max(0.0)).max(0.0));
        }
    }
}

fn store(ctx: &mut NodeContext, me: NodeId, w: HelpWindow) {
    if let Some(slot) = node_mut::<HelpWindow>(ctx.tree(), me) {
        *slot = w;
    }
}

impl ember_scene::Node for HelpWindow {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<TextChanged>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut w) = ctx.tree().get_as::<HelpWindow>(me).cloned() else {
                return;
            };
            if ev.input != w.search || !w.is_open(ctx.tree()) {
                return;
            }
            w.set_query(ctx.tree(), &ev.text);
            store(ctx, me, w);
        });
        ctx.connect::<TopicPressed>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut w) = ctx.tree().get_as::<HelpWindow>(me).cloned() else {
                return;
            };
            if ev.list != w.list {
                return;
            }
            if let Some(page) = w.rows.get(ev.row).and_then(TopicRow::page) {
                w.show(ctx.tree(), page, None, true);
            }
            // The keys stay in the search.
            if let Some(r) = node_mut::<UiRoot>(ctx.tree(), w.ui_root) {
                r.request_focus(Some(w.search));
            }
            store(ctx, me, w);
        });
        ctx.connect::<LinkPressed>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut w) = ctx.tree().get_as::<HelpWindow>(me).cloned() else {
                return;
            };
            if ev.view != w.page {
                return;
            }
            let problem = w.follow(ctx.tree(), &ev.target);
            store(ctx, me, w);
            if let Some(problem) = problem {
                eprintln!("ember-editor: Help: {problem}");
            }
        });
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut w) = ctx.tree().get_as::<HelpWindow>(me).cloned() else {
                return;
            };
            if ev.button == w.close {
                w.close(ctx.tree());
            } else if ev.button == w.back {
                w.go_back(ctx.tree());
            } else {
                return;
            }
            store(ctx, me, w);
        });
    }
}

// --- The editor's side ---------------------------------------------------------

impl EditorApp {
    fn help_window(tree: &mut NodeTree, panels: Panels) -> Option<HelpWindow> {
        node_mut::<HelpWindow>(tree, panels.help).cloned()
    }

    fn store_help(tree: &mut NodeTree, panels: Panels, w: HelpWindow) {
        if let Some(slot) = node_mut::<HelpWindow>(tree, panels.help) {
            *slot = w;
        }
    }

    /// Help shows.
    pub(super) fn help_open(&self, tree: &mut NodeTree, panels: Panels) -> bool {
        Self::help_window(tree, panels).is_some_and(|w| w.is_open(tree))
    }

    /// The page `target` names (F1: the selected node's).
    pub(super) fn help_page(&self, bundle: &Bundle, target: &HelpTarget) -> String {
        match target {
            HelpTarget::Context => {
                let class = self
                    .selected
                    .filter(|&id| self.doc.is_live(id))
                    .and_then(|id| self.doc.class_of(id));
                crate::help::f1_page(bundle, class)
            }
            HelpTarget::WhatsNew => bundle.whats_new_page(),
            HelpTarget::Page(id) => id.clone(),
            HelpTarget::Search(_) => "index".into(),
        }
    }

    /// Open Help on `target`'s page; its pages are made the first time.
    pub(super) fn open_help(&mut self, target: &HelpTarget, tree: &mut NodeTree, panels: Panels) {
        let Some(mut w) = Self::help_window(tree, panels) else {
            return;
        };
        let mut bundle = w
            .bundle
            .clone()
            .unwrap_or_else(|| Arc::new(Bundle::build(self.doc.classes())));
        // The open game's scripts, as they are now.
        if let Some(root) = self.files_root() {
            let mut with_game = (*bundle).clone();
            with_game.set_game(&root);
            if with_game != *bundle {
                bundle = Arc::new(with_game);
            }
        }
        let id = self.help_page(&bundle, target);
        let query = match target {
            HelpTarget::Search(q) => q.as_str(),
            _ => "",
        };
        w.place(tree, self.layout.window);
        w.open(tree, bundle.clone(), &id, query);
        Self::store_help(tree, panels, w);
        if let Some(p) = bundle.page(&id) {
            self.status = format!("Help: {}", p.title);
        }
    }

    pub(super) fn close_help(&mut self, tree: &mut NodeTree, panels: Panels) {
        if let Some(w) = Self::help_window(tree, panels) {
            w.close(tree);
        }
    }

    /// The keys and the pointer while Help is open: ↑ ↓ open the page
    /// above or below, Page Up / Down scroll, Alt+← goes back, Esc, F1
    /// or a click beside the card closes.
    pub(super) fn help_keys(
        &mut self,
        input: &Input,
        escape: bool,
        tree: &mut NodeTree,
        panels: Panels,
    ) {
        let Some(mut w) = Self::help_window(tree, panels) else {
            return;
        };
        w.place(tree, self.layout.window);
        let pressed = |k| input.is_key_pressed(k);
        let held = [Key::Up, Key::Down, Key::Tab, Key::PageUp, Key::PageDown];
        if let Some(r) = node_mut::<UiRoot>(tree, panels.ui_root) {
            r.hold_keys(&held);
        }
        if pressed(Key::Down) {
            w.step(tree, 1);
        }
        if pressed(Key::Up) {
            w.step(tree, -1);
        }
        if pressed(Key::PageDown) {
            w.scroll_page(tree, 1.0);
        }
        if pressed(Key::PageUp) {
            w.scroll_page(tree, -1.0);
        }
        let alt = input.is_key_down(Key::LeftAlt) || input.is_key_down(Key::RightAlt);
        if alt && pressed(Key::Left) {
            w.go_back(tree);
        }
        w.frame(tree, input.mouse_pos);
        let outside = input.mouse_left_pressed && w.outside(tree, input.mouse_pos);
        if escape || outside || pressed(Key::F1) {
            w.close(tree);
        }
        Self::store_help(tree, panels, w);
    }

    /// At a start: Help on the version's changes, once per version
    /// (ADR-117). Not in pictures made with `EMBER_SCREENSHOT`.
    pub fn offer_whats_new(&mut self) {
        if std::env::var_os("EMBER_SCREENSHOT").is_some() {
            return;
        }
        let Some(dir) = self.prefs_dir() else { return };
        let mut settings = crate::prefs::EditorSettings::load(&dir);
        let version = crate::help::VERSION;
        let seen = settings.help_last_seen_version().map(String::from);
        let has = !settings.sections.is_empty();
        match crate::help::whats_new(seen.as_deref(), has, version) {
            crate::help::WhatsNew::Nothing => return,
            crate::help::WhatsNew::Show => {
                self.request(super::EditorCommand::OpenHelp(HelpTarget::WhatsNew));
            }
            crate::help::WhatsNew::Record => {}
        }
        settings.set_help_last_seen_version(version);
        if let Err(e) = settings.save(&dir) {
            eprintln!("ember-editor: {}: {e}", dir.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Bundle {
        let classes = crate::cli::with_library(ember_core::ClassDB::new());
        Bundle::build_for(&classes, "0.4.3")
    }

    #[test]
    fn the_list_groups_pages_by_part_or_ranks_a_search() {
        let b = bundle();
        let rows = topic_rows(&b, "");
        assert_eq!(rows[0], TopicRow::Group("Start"));
        assert_eq!(rows[1].page(), b.find("index"));
        let groups: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                TopicRow::Group(g) => Some(*g),
                _ => None,
            })
            .collect();
        assert_eq!(groups, ["Start", "Guides", "Luau API", "Nodes", "Changes"]);
        assert_eq!(
            rows.iter().filter(|r| r.page().is_some()).count(),
            b.pages.len()
        );
        let found = topic_rows(&b, "timer");
        assert!(
            found.iter().all(|r| r.page().is_some()),
            "flat when searching"
        );
        assert_eq!(found[0].page(), b.find("nodes/Timer"));
        assert!(matches!(
            &found[0],
            TopicRow::Page {
                part: Some("Nodes"),
                ..
            }
        ));
    }

    #[test]
    fn a_page_drops_the_heading_the_header_shows() {
        let blocks = page_blocks("# Sprite\n\ntext", "Sprite");
        assert_eq!(blocks.len(), 1);
        let kept = page_blocks("# Other\n\ntext", "Sprite");
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn the_card_grows_with_the_window_up_to_its_most() {
        let big = HelpWindow::rect_for(Vec2::new(2000.0, 1400.0));
        assert_eq!(big.size(), MAX_SIZE);
        let usual = HelpWindow::rect_for(Vec2::new(1100.0, 700.0));
        assert_eq!((usual.x, usual.y), (MARGIN, MARGIN));
        let tiny = HelpWindow::rect_for(Vec2::new(300.0, 200.0));
        assert_eq!(tiny.size(), dialog::MIN_SIZE);
    }
}
