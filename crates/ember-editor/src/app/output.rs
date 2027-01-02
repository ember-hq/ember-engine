//! The Output panel (v0.3 E7, ADR-077): a tab of the bottom dock with
//! what the game printed, its script errors (red), warnings (amber),
//! and what the editor did (dim: Play, Stop, a pick, a save, a hot
//! reload, U2, D7.3), each line stamped with the time it came
//! (`12:44:02`).
//!
//! ```text
//!  [Output] [Console] …   Clear on play (o) 🗑 │ ×
//!  (All|Warnings|Errors 1)                          12 lines · 1 error
//!  ── ▶ Playing main.escene · 14:39 ─────────────────────────────
//!  14:39:48     coin ready                                      (×3)
//!  14:40:02  ×  attempt to index nil with "call"       forge.luau:47
//!  14:41:50     Stopped
//!  ── ▶ Playing main.escene · 14:42 ─────────────────────────────
//! ```
//!
//! The lines stay from one Play to the next: each Play starts with a
//! muted rule naming it ([`OutputLine::Divider`]). **Clear on play**
//! (`general.clear_output_on_play`, off unless turned on) wipes them
//! instead; the trash button clears them now. Long lines scroll
//! sideways.
//!
//! The same line again and again is one row with a count, at the time
//! of the last; every line is still kept. The filter shows the warnings
//! or the errors alone.
//!
//! An error or a warning that names a script's line
//! (`scripts/x.luau:12: …`) ends with that place, and a click on its
//! row shows the line in the script view (U2). Errors do
//! not open the dock: they are counted on the Output tab until seen
//! (D7.3, a quieter Play). Run > Output shows or hides it.

use super::atlas::editor_control;
use super::atoms::{self, text_sized};
use super::molecules::empty_state;
use super::shell_view::{StripTabs, bottom_rect, dock_frame, head_button, head_icons};
use super::style::{self, ROW_H, Tone, space};
use super::{
    BottomTab, CommandRequested, EditorCommand, EditorLayout, is_shown, node_mut, pin_panel,
    set_label, set_visible,
};
use crate::icons::{Icon, IconSheet};
use crate::play::OutputLine;
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeName, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// Lines kept; older ones go.
pub const OUTPUT_KEEP: usize = 500;
/// A line's row: its height, and its mark's column.
const LINE_H: f32 = 22.0;
const MARK_W: f32 = 14.0;
/// The filter's row.
const BAR_H: f32 = 24.0;
/// The filter's name: [`OutputPanel`] finds it again by it.
const FILTER: &str = "OutputFilter";

/// What the page says with no line at all.
const NOTHING: (&str, &str) = (
    "Nothing printed yet",
    "What the game prints, its warnings and its errors come here",
);

/// The panel's area: the bottom dock.
pub fn output_rect(layout: &EditorLayout) -> Rect {
    bottom_rect(layout)
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorOutput"]
pub struct OutputPanel {
    pub name: String,
    pub panel: NodeId,
    /// The dock's chips.
    pub tabs: StripTabs,
    pub count: NodeId,
    /// Clear on play: the switch, and its name (a click on it flips it).
    pub clear_on_play: NodeId,
    pub clear_on_play_label: NodeId,
    pub clear: NodeId,
    pub hide: NodeId,
    pub scroll: NodeId,
    pub list: NodeId,
    /// While there are no lines: a quiet page, and its icon.
    pub empty: NodeId,
    pub empty_icon: NodeId,
    /// One row per line shown.
    pub labels: Vec<NodeId>,
    /// Each row that names a script's line, and that place.
    pub links: Vec<(NodeId, String, usize)>,
    /// The lines the rows show (the panel's copy, to spot changes), and
    /// when each came.
    pub shown: Vec<OutputLine>,
    pub stamps: Vec<String>,
    /// Frames left to keep the last line in view (new lines are laid
    /// out a frame after they come).
    pub follow: u8,
    /// Clear on play, as last shown.
    pub clearing: bool,
}

impl OutputPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let frame = dock_frame(tree, ui_root, BottomTab::Output);
        let actions = frame.actions;
        let mut filter = Segmented::new(["All", "Warnings", "Errors"], 0)
            .with_tooltip("Show every line, or the warnings or the errors alone");
        filter.size = Some(style::theme().font_size_small);
        filter.set_name(FILTER.into());
        // The filter and the count have a row of their own: the head has
        // no room left beside the tabs.
        let bar = super::add(
            tree,
            frame.column,
            HBox::new()
                .with_spacing(space::XS)
                .with_min_size(Vec2::new(0.0, BAR_H)),
        );
        super::add(tree, bar, filter);
        let count = super::add(
            tree,
            bar,
            Label::new("")
                .with_size(style::theme().font_size_small + 1.0)
                .with_color(style::palette().text_muted)
                .with_align(Alignment::Right)
                .with_ellipsis()
                .expanding(),
        );
        let tip = "Clear the output each time Play starts (otherwise each Play adds a divider)";
        let clear_on_play_label = super::add(
            tree,
            actions,
            Button::new("Clear on play")
                .flat()
                .with_size(style::theme().font_size_small + 1.0)
                .with_text_color(style::palette().text_secondary)
                .with_padding(Vec2::new(space::XS, 0.0))
                .with_tooltip(tip),
        );
        let clear_on_play = super::add(
            tree,
            actions,
            Switch::new(false)
                .with_track(super::atoms::SWITCH)
                .with_min_size(Vec2::new(super::atoms::SWITCH.x + space::XXS, 0.0))
                .with_tooltip(tip),
        );
        style::separator(tree, actions, true);
        let clear = head_button(tree, actions, "Clear", "Clear the output");
        let hide = frame.hide;
        // The lines, or a quiet line while there are none.
        let room = super::add(tree, frame.column, Panel::transparent().expanding());
        let page = empty_state(tree, room, NOTHING.0, NOTHING.1);
        let (empty, empty_icon) = (page.page, page.icon);
        let scroll = super::add(
            tree,
            room,
            ScrollContainer::new()
                .horizontal()
                .with_anchors(Anchors::FULL_RECT),
        );
        set_visible(tree, scroll, false);
        let list = super::add(
            tree,
            scroll,
            VBox::new().with_spacing(0.0).collapsing_hidden(),
        );
        let out = Self {
            name: "Output".into(),
            panel: frame.panel,
            tabs: frame.tabs,
            count,
            clear_on_play,
            clear_on_play_label,
            clear,
            hide,
            scroll,
            list,
            empty,
            empty_icon,
            labels: Vec::new(),
            links: Vec::new(),
            shown: Vec::new(),
            stamps: Vec::new(),
            follow: 0,
            clearing: false,
        };
        out.place(tree, layout);
        out
    }

    /// The head buttons' icons.
    pub fn set_icons(&self, tree: &mut NodeTree, sheet: IconSheet) {
        head_icons(
            tree,
            sheet,
            &[(self.clear, Icon::Delete), (self.hide, Icon::Close)],
        );
        if let Some(i) = super::node_mut::<ember_ui::Icon>(tree, self.empty_icon) {
            i.image = sheet.image(Icon::Output);
        }
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, output_rect(layout), layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.panel)
    }

    /// Show `lines` (new ones appended and stamped now; all again after
    /// a clear), kept scrolled to the last; `clearing`: Clear on play is
    /// on.
    pub fn sync(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        lines: &[OutputLine],
        clearing: bool,
    ) {
        set_visible(ctx.tree(), self.panel, open);
        if clearing != self.clearing {
            self.clearing = clearing;
            if let Some(s) = ctx.tree().get_as_mut::<Switch>(self.clear_on_play) {
                s.set_on(clearing);
            }
        }
        if self.follow > 0 {
            self.follow -= 1;
            // New rows join the tree a frame after they are made.
            self.show_rows(ctx.tree());
            if let Some(s) = ctx.tree().get_as_mut::<ScrollContainer>(self.scroll) {
                s.set_scroll(f32::MAX);
            }
        }
        if lines == self.shown.as_slice() {
            return;
        }
        self.follow = 3;
        let appended = lines.len() >= self.shown.len() && lines.starts_with(&self.shown);
        if !appended {
            // The oldest lines went (only so many are kept): the rest
            // keep their times.
            let kept = (0..self.shown.len())
                .find(|&k| lines.starts_with(&self.shown[k..]))
                .unwrap_or(self.shown.len());
            let stamps = self.stamps.split_off(kept.min(self.stamps.len()));
            for &l in &self.labels {
                ctx.despawn(l);
            }
            self.labels.clear();
            self.links.clear();
            self.shown.clear();
            self.stamps = stamps;
        }
        let now = crate::clock::now_hms();
        for (i, line) in lines.iter().enumerate().skip(self.shown.len()) {
            if self.stamps.len() <= i {
                self.stamps.push(now.clone());
            }
            if let OutputLine::Divider(text) = line {
                self.labels.push(divider(ctx, self.list, text));
                continue;
            }
            let place = match line {
                OutputLine::Error(m) | OutputLine::Warning(m) => script_place(m),
                _ => None,
            };
            let mut row = LogRow::new(&self.stamps[i], line, place.as_ref());
            let run = lines[..i].iter().rev().take_while(|l| *l == line);
            row.times = run.count() + 1;
            row.base.visible = lines.get(i + 1) != Some(line);
            let row = ctx.spawn_child(self.list, row);
            self.labels.push(row);
            if let Some((path, at)) = place {
                self.links.push((row, path, at));
            }
        }
        self.stamps.truncate(lines.len());
        self.shown = lines.to_vec();
        let errors = lines
            .iter()
            .filter(|l| matches!(l, OutputLine::Error(_)))
            .count();
        let said = lines
            .iter()
            .filter(|l| !matches!(l, OutputLine::Divider(_)))
            .count();
        let text = match (said, errors) {
            (0, _) => String::new(),
            (n, 0) => format!("{n} line{}", if n == 1 { "" } else { "s" }),
            (n, e) => format!(
                "{n} line{} · {e} error{}",
                if n == 1 { "" } else { "s" },
                if e == 1 { "" } else { "s" }
            ),
        };
        set_label(ctx.tree(), self.count, text);
        self.show_rows(ctx.tree());
    }

    /// The filter: a [`Segmented`] with All, Warnings and Errors.
    pub fn filter(&self, tree: &NodeTree) -> Option<NodeId> {
        let bar = tree.parent(self.count)?;
        let named = |id: &NodeId| tree.get(*id).is_some_and(|n| n.name() == FILTER);
        tree.children(bar).iter().copied().find(named)
    }

    /// Show the rows the filter lets through, the last of a run of the
    /// same line for them all, and how many warnings and errors there
    /// are in the filter.
    fn show_rows(&self, tree: &mut NodeTree) {
        let of = |kind: usize| {
            let is = |l: &&OutputLine| kind_of(l) == kind;
            self.shown.iter().filter(is).count()
        };
        let named = |name: &str, n: usize| match n {
            0 => name.to_string(),
            n => format!("{name} {n}"),
        };
        let names = [
            "All".into(),
            named("Warnings", of(WARNINGS)),
            named("Errors", of(ERRORS)),
        ];
        let mut picked = 0;
        if let Some(id) = self.filter(tree)
            && let Some(f) = node_mut::<Segmented>(tree, id)
        {
            picked = f.selected();
            f.options = names.into();
        }
        let (mut any, mut run) = (false, 1);
        for (i, (&row, line)) in self.labels.iter().zip(&self.shown).enumerate() {
            let last = self.shown.get(i + 1) != Some(line);
            // The next one takes its place once it is in the tree: with a
            // new one every frame, none would ever show.
            let next = self.labels.get(i + 1);
            let stays = last || next.is_some_and(|&n| tree.get(n).is_none());
            let shown = stays && (picked == 0 || kind_of(line) == picked);
            any |= shown;
            if let Some(r) = node_mut::<LogRow>(tree, row) {
                r.times = run;
                r.base.visible = shown;
            } else {
                set_visible(tree, row, shown);
            }
            run = if last { 1 } else { run + 1 };
        }
        set_visible(tree, self.empty, !any);
        set_visible(tree, self.scroll, any);
        let (title, note) = match picked {
            _ if self.shown.is_empty() => NOTHING,
            WARNINGS => ("No warnings", "The other lines are under All"),
            _ => ("No errors", "The other lines are under All"),
        };
        // The page's spacer and icon, then its words.
        if let [_, _, t, n, ..] = *tree.children(self.empty) {
            set_label(tree, t, title);
            set_label(tree, n, note);
        }
    }

    pub fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        if button == self.clear_on_play_label {
            Some(EditorCommand::ClearOutputOnPlay(!self.clearing))
        } else if button == self.clear {
            Some(EditorCommand::ClearOutput)
        } else if button == self.hide {
            Some(EditorCommand::ToggleDock(super::DockSide::Bottom))
        } else if let Some(c) = self.tabs.command(button) {
            Some(c)
        } else {
            self.links
                .iter()
                .find(|(b, ..)| *b == button)
                .map(|(_, path, line)| EditorCommand::OpenScriptAt(path.clone(), *line))
        }
    }
}

/// The filter's segments.
const WARNINGS: usize = 1;
const ERRORS: usize = 2;

/// The filter's segment that shows `line` (0: All only).
fn kind_of(line: &OutputLine) -> usize {
    match line {
        OutputLine::Warning(_) => WARNINGS,
        OutputLine::Error(_) => ERRORS,
        _ => 0,
    }
}

/// A line of the Output: when it came, its mark, its words, how many
/// times it came in a row, and the script's line it names.
///
/// ```text
///  12:42:18  ×  attempt to index nil with "call"  (×3)  forge.luau:47
/// ```
#[derive(Debug, Clone)]
pub struct LogRow {
    name: String,
    base: ControlBase,
    time: String,
    text: String,
    /// The place it names, as shown: `forge.luau:47`.
    place: String,
    tone: Tone,
    /// What the editor did: quieter than what the game said.
    quiet: bool,
    times: usize,
}

impl LogRow {
    pub fn new(time: &str, line: &OutputLine, place: Option<&(String, usize)>) -> Self {
        let mut base = ControlBase::new();
        let mut text = line.text();
        let mut short = String::new();
        if let Some((path, at)) = place {
            base.tooltip = format!("Open {path} at line {at}");
            // The place is said once, at the end of the row.
            let rest = text.trim_start().strip_prefix(path.as_str());
            let rest = rest.and_then(|r| r.strip_prefix(':')).unwrap_or(text);
            let rest = rest.strip_prefix(&format!("{at}:")).unwrap_or(rest);
            text = rest.trim_start();
            let file = path.rsplit('/').next().unwrap_or(path);
            short = format!("{file}:{at}");
        }
        Self {
            name: "LogRow".into(),
            base,
            time: time.into(),
            // The font has no tab.
            text: text.replace('\t', "    "),
            place: short,
            tone: match line {
                OutputLine::Error(_) => Tone::Error,
                OutputLine::Warning(_) => Tone::Held,
                _ => Tone::Plain,
            },
            quiet: matches!(line, OutputLine::Info(_)),
            times: 1,
        }
    }

    /// Its words, without the place it names.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How many times the line came in a row.
    pub fn times(&self) -> usize {
        self.times
    }
}

editor_control!(LogRow, "EditorLogRow");

/// A log's text size: mono reads larger.
fn log_size() -> f32 {
    style::theme().font_size - 1.0
}

impl Control for LogRow {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }
    fn wants_mouse(&self) -> bool {
        !self.place.is_empty()
    }
    fn focusable(&self) -> bool {
        !self.place.is_empty()
    }
    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left && self.base.pressed && self.rect().contains(pos) {
            self.on_activate();
        }
    }
    fn on_activate(&mut self) {
        if !self.place.is_empty() {
            self.base.emit(|button| ButtonClicked { button });
        }
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        let wide = |t: &str| m.text_in(t, log_size(), m.theme().font(FontRole::Mono)).x;
        let mut w = wide(&self.time) + MARK_W + wide(&self.text) + 3.0 * space::SM;
        if self.times > 1 {
            w += atoms::chip_width(m, &format!("×{}", self.times), false) + space::SM;
        }
        if !self.place.is_empty() {
            w += wide(&self.place) + space::SM;
        }
        Vec2::new(w + space::XS, LINE_H)
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let r = self.rect();
        let mid = r.y + r.h / 2.0;
        let tone = p.tone(self.tone);
        if self.tone == Tone::Error {
            ui.draw_background(r, tone.tint);
        } else if ui.is_hovered() {
            ui.draw_background(r, p.button_hover);
        }
        if ui.shows_focus_ring() {
            ui.draw_border(r, 1.0, p.accent);
        }
        let size = log_size();
        let mono = ui.theme().font(FontRole::Mono);
        let wide = |ui: &mut UiDrawContext, t: &str| ui.render().measure_line(mono, t, size).width;
        let say = |ui: &mut UiDrawContext, t: &str, x: f32, c: Color| {
            text_sized(ui, FontRole::Mono, t, Vec2::new(x, mid), size, c);
        };
        let mut x = r.x + space::XS;
        say(ui, &self.time, x, p.text_muted);
        x += wide(ui, &self.time) + space::SM;
        let mark = Vec2::new(x + MARK_W / 2.0, mid);
        match self.tone {
            Tone::Error => atoms::cross(ui, mark, 8.0, tone.ink),
            Tone::Held => warning_mark(ui, mark, tone.ink),
            _ => {}
        }
        x += MARK_W + space::SM;
        let ink = match (self.tone, self.quiet) {
            (Tone::Plain, true) => p.text_secondary,
            (Tone::Plain, false) => p.text,
            _ => tone.ink,
        };
        say(ui, &self.text, x, ink);
        // From the right: the place, then the count.
        let mut end = r.x + r.w - space::XS;
        if !self.place.is_empty() {
            end -= wide(ui, &self.place);
            let c = if ui.is_hovered() {
                p.text_strong
            } else {
                p.text_muted
            };
            say(ui, &self.place, end, c);
            let w = wide(ui, &self.place);
            ui.draw_background(Rect::new(end, (mid + size * 0.6).round(), w, 1.0), c);
            end -= space::SM;
        }
        if self.times > 1 {
            let text = format!("×{}", self.times);
            let small = ui.theme().font_size_small;
            let body = ui.theme().font(FontRole::Body);
            let w = ui.render().measure_line(body, &text, small).width + 2.0 * atoms::CHIP_PAD;
            let pill = Rect::new(end - w, r.y, w, r.h);
            atoms::paint_chip(ui, pill, &text, Tone::Plain, false);
        }
    }
}

ember_ui::control_node!(LogRow);

/// A small triangle with a mark in it, centred on `at`.
fn warning_mark(ui: &mut UiDrawContext, at: Vec2, c: Color) {
    let (top, left, right) = (
        at + Vec2::new(0.0, -5.0),
        at + Vec2::new(-5.5, 4.5),
        at + Vec2::new(5.5, 4.5),
    );
    ui.draw_stroke(&[top, right, left, top], 1.3, c);
    ui.draw_stroke(
        &[at + Vec2::new(0.0, -1.5), at + Vec2::new(0.0, 1.0)],
        1.3,
        c,
    );
    ui.draw_background(Rect::new(at.x - 0.7, at.y + 2.2, 1.4, 1.4), c);
}

/// The rule a Play starts with, under `list`: a short line, `▶` and
/// `text` in the muted colour, then a line to the end.
///
/// ```text
///  ── ▶ Playing main.escene · 14:39 ─────────────────────────────
/// ```
fn divider(ctx: &mut NodeContext, list: NodeId, text: &str) -> NodeId {
    let p = style::palette();
    let theme = style::theme();
    let row = ctx.spawn_child(
        list,
        HBox::new()
            .with_spacing(space::SM)
            .with_min_size(Vec2::new(0.0, ROW_H)),
    );
    let rule = |ctx: &mut NodeContext, w: f32, expand: bool| {
        let mut slot = Panel::transparent().with_min_size(Vec2::new(w, 0.0));
        if expand {
            slot = slot.expanding();
        }
        let slot = ctx.spawn_child(row, slot);
        ctx.spawn_child(
            slot,
            Panel::new()
                .with_background(p.line)
                .with_border(0.0, None)
                .with_anchors(Anchors::new(0.0, 0.5, 1.0, 0.5))
                .with_min_size(Vec2::new(0.0, 1.0)),
        );
    };
    rule(ctx, space::LG, false);
    ctx.spawn_child(
        row,
        Label::new(format!("▶  {text}"))
            .with_size(theme.font_size_small)
            .with_color(p.text_muted),
    );
    rule(ctx, space::XL, true);
    row
}

/// The script and line an error names: `scripts/x.luau:12: …` →
/// (`scripts/x.luau`, 12); a script named without a line opens at 1.
pub fn script_place(message: &str) -> Option<(String, usize)> {
    let (path, rest) = message.split_once(':')?;
    let path = path.trim();
    let text = path.ends_with(".luau") || path.ends_with(".lua") || path.ends_with(".eshader");
    if !text || path.contains(' ') {
        return None;
    }
    let line = rest
        .split_once(':')
        .and_then(|(n, _)| n.trim().parse().ok())
        .unwrap_or(1);
    Some((path.to_string(), line))
}

impl ember_scene::Node for OutputPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<OutputPanel>(me)
                .and_then(|o| o.on_click(ev.button));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
        ctx.connect::<SegmentPicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(o) = ctx.tree().get_as::<OutputPanel>(me).cloned() else {
                return;
            };
            if o.filter(ctx.tree()) == Some(ev.control) {
                o.show_rows(ctx.tree());
                if let Some(mine) = ctx.tree().get_as_mut::<OutputPanel>(me) {
                    mine.follow = 3;
                }
            }
        });
        ctx.connect::<Toggled>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = ctx
                .tree()
                .get_as::<OutputPanel>(me)
                .is_some_and(|o| o.clear_on_play == ev.switch);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::ClearOutputOnPlay(ev.on),
                });
            }
        });
    }
}
