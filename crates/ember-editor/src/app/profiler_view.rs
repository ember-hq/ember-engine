//! The Profiler panel (D3, ADR-099): a tab of the bottom dock that
//! shows, while the game plays, where its frames' time goes.
//!
//! ```text
//!  [Output] [Console] [Shell] [Profiler]  16.4 ms · 61 fps · 42 draws…   [Pause] ×
//!  ▁▁▂▁▁▁▁▁█▁▁▁▂▁▁▁▁▁▁▁▁▁▁▁▁▁▂▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁ - - 16.7 ms   (the last 5 s)
//!  Scripts   3.10 ms ▕█████      ▏    Slowest scripts
//!  Physics   0.40 ms ▕█          ▏    scripts/slow.luau      2.80 ms ×1
//!  Process   0.20 ms ▕           ▏    scripts/player.luau    0.21 ms ×2
//!  UI        1.20 ms ▕██         ▏
//!  Draw      2.00 ms ▕███        ▏
//! ```
//!
//! While it is open the game is profiled (the tree's profiler, which
//! Luau's `perf` reads too); the numbers change four times a second so
//! they can be read. The bars are out of a 60 fps frame (16.7 ms), or
//! the frame when it took longer.
//!
//! The graph (ADR-106) shows the last frames ([`HISTORY_FRAMES`], about
//! five seconds), each a bar stacked by part, with the 16.7 ms line.
//! Hovering a bar shows that frame's numbers; a click picks it and
//! pauses the graph, so a spike can be read; **Resume** goes on with the
//! latest frames. The history is kept by the editor ([`FrameHistory`]),
//! only while the tab is open: the profiler's cost when off is unchanged.

use super::atlas::editor_control;
use super::shell_view::{StripTabs, bottom_rect, dock_frame, head_button, head_icons};
use super::style::{self, ROW_H};
use super::{
    BottomTab, CommandRequested, EditorCommand, EditorLayout, add, pin_panel, set_button,
    set_label, set_visible,
};
use crate::icons::{Icon, IconSheet};
use ember_core::Color;
use ember_core::math::Rect;
use ember_macros::Node;
use ember_scene::{FrameProfile, NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::collections::VecDeque;

/// Frames the history keeps: about five seconds at 60 fps.
pub const HISTORY_FRAMES: usize = 300;
/// The graph's height.
const GRAPH_H: f32 = 60.0;
/// Scripts listed.
pub const SCRIPT_ROWS: usize = 6;
/// Frames between two refreshes of the numbers.
const REFRESH: u8 = 15;
/// A 60 fps frame, in milliseconds: the bars' scale.
const FRAME_MS: f64 = 1000.0 / 60.0;

/// The panel's area: the bottom dock.
pub fn profiler_rect(layout: &EditorLayout) -> Rect {
    bottom_rect(layout)
}

/// The parts of a frame, as the rows name them.
pub const PARTS: [&str; 5] = ["Scripts", "Physics", "Process", "UI", "Draw"];

/// Each part's colour, in the graph and the legend: the theme's
/// `profile_*` tokens (D7.3).
pub fn part_colours() -> [Color; 5] {
    let p = style::palette();
    [
        p.profile_scripts,
        p.profile_physics,
        p.profile_process,
        p.profile_ui,
        p.profile_draw,
    ]
}

/// The rest of a frame (the time no part names: in the editor mostly
/// the wait for the screen), a faint ghost on top of a bar so the parts
/// stand out.
fn other_colour() -> Color {
    let o = style::palette().profile_other;
    Color::new(o.r, o.g, o.b, o.a * 0.22)
}

/// The budget line's name.
pub const BUDGET_LABEL: &str = "16.7 ms · 60 fps";

/// A part's bar this short still shows (two pixels), so a frame's
/// parts never vanish into the ghost.
const MIN_PART_PX: f32 = 2.0;

fn parts(f: &FrameProfile) -> [f64; 5] {
    [f.scripts_ms, f.physics_ms, f.process_ms, f.ui_ms, f.draw_ms]
}

/// The last frames of a Play, for the graph (ADR-106): kept by the
/// editor while the Profiler tab is open, at most [`HISTORY_FRAMES`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameHistory {
    frames: VecDeque<FrameProfile>,
    /// No frame is added: the graph holds still to be read.
    pub paused: bool,
    /// The frame picked by a click (its number), shown instead of the
    /// latest.
    pub picked: Option<u64>,
    /// The Play session the frames are from.
    session: u64,
}

impl FrameHistory {
    /// Add the frame the game closed last, unless paused or already in.
    pub fn push(&mut self, f: &FrameProfile) {
        if self.paused || f.frame == 0 || self.frames.back().is_some_and(|b| b.frame >= f.frame) {
            return;
        }
        if self.frames.len() == HISTORY_FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(f.clone());
    }

    /// Start over for Play session `session` (a new Play).
    pub fn begin(&mut self, session: u64) {
        if self.session != session {
            *self = Self {
                session,
                ..Self::default()
            };
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Oldest first.
    pub fn frames(&self) -> impl Iterator<Item = &FrameProfile> {
        self.frames.iter()
    }

    pub fn get(&self, index: usize) -> Option<&FrameProfile> {
        self.frames.get(index)
    }

    /// The frame numbered `frame`, if still kept.
    pub fn find(&self, frame: u64) -> Option<&FrameProfile> {
        self.frames.iter().find(|f| f.frame == frame)
    }

    /// What the numbers show: the frame picked, else the latest.
    pub fn shown(&self) -> Option<&FrameProfile> {
        self.picked
            .and_then(|p| self.find(p))
            .or_else(|| self.frames.back())
    }

    /// The slowest frame kept, in ms.
    pub fn peak_ms(&self) -> f64 {
        self.frames.iter().map(|f| f.total_ms).fold(0.0, f64::max)
    }
}

/// The history as bars, newest at the right: each frame's parts, its
/// total, and which one is lit (hovered or picked).
pub struct FrameGraph {
    name: String,
    base: ControlBase,
    /// Per frame: its parts in ms and its total.
    pub bars: Vec<([f32; 5], f32)>,
    /// The bar lit, an index into `bars`.
    pub lit: Option<usize>,
    /// The milliseconds the graph's height stands for.
    pub scale_ms: f32,
}

impl FrameGraph {
    pub fn new() -> Self {
        Self {
            name: "FrameGraph".into(),
            base: ControlBase::new(),
            bars: Vec::new(),
            lit: None,
            scale_ms: 2.0 * FRAME_MS as f32,
        }
    }

    /// The width of one frame's slot.
    fn slot(&self) -> f32 {
        self.rect().w / HISTORY_FRAMES as f32
    }

    /// The bar under the window point `at`, if any.
    pub fn bar_at(&self, at: Vec2) -> Option<usize> {
        let r = self.rect();
        if !r.contains(at) || self.bars.is_empty() {
            return None;
        }
        let from_right = ((r.x + r.w - at.x) / self.slot()).floor() as usize;
        self.bars.len().checked_sub(from_right + 1)
    }
}

impl Default for FrameGraph {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(FrameGraph, "EditorFrameGraph");

impl Control for FrameGraph {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }
    fn wants_mouse(&self) -> bool {
        false
    }
    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        ui.draw_background(r, style::palette().scene_view);
        ui.draw_border(r, 1.0, style::palette().line);
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let px = r.h / self.scale_ms.max(1.0);
        let slot = self.slot();
        let w = (slot - 1.0).max(1.0).min(slot);
        let n = self.bars.len();
        for (i, (parts, total)) in self.bars.iter().enumerate() {
            let x = r.x + r.w - (n - i) as f32 * slot;
            let mut y = r.y + r.h;
            let mut sum = 0.0;
            for (ms, colour) in parts.iter().zip(part_colours()) {
                let h = if *ms > 0.0 {
                    (ms * px).max(MIN_PART_PX)
                } else {
                    0.0
                }
                .min(y - r.y);
                if h > 0.0 {
                    y -= h;
                    ui.draw_background(Rect::new(x, y, w, h), colour);
                }
                sum += ms;
            }
            let h = ((total - sum).max(0.0) * px).min(y - r.y);
            if h > 0.0 {
                y -= h;
                ui.draw_background(Rect::new(x, y, w, h), other_colour());
            }
            if self.lit == Some(i) {
                let top = (r.y + r.h - total * px).max(r.y);
                ui.draw_border(
                    Rect::new(x - 1.0, top - 1.0, w + 2.0, r.y + r.h - top + 1.0),
                    1.0,
                    style::palette().text,
                );
            }
        }
        // The 60 fps budget: a line, and its name in a small chip at the
        // right so it reads over the bars.
        let line = r.y + r.h - FRAME_MS as f32 * px;
        if line > r.y {
            let warn = style::palette().changed;
            ui.draw_background(
                Rect::new(r.x, line, r.w, 1.0),
                Color::new(warn.r, warn.g, warn.b, 0.6),
            );
            let size = style::theme().font_size_small - 1.0;
            let text = BUDGET_LABEL;
            let m = ui.render().measure_line(None, text, size);
            let chip = Rect::new(
                r.x + r.w - m.width - 12.0,
                (line - m.height - 4.0).max(r.y + 1.0),
                m.width + 8.0,
                m.height + 2.0,
            );
            ui.draw_background_rounded(chip, 3.0, style::palette().scene_view);
            ui.draw_text(
                text,
                Vec2::new(chip.x + 4.0, chip.y + 1.0 + m.offset_y),
                size,
                warn,
            );
        }
    }
}

ember_ui::control_node!(FrameGraph);

#[derive(Node, Clone, Debug)]
#[class_name = "EditorProfiler"]
pub struct ProfilerPanel {
    pub name: String,
    pub panel: NodeId,
    /// The dock's chips.
    pub tabs: StripTabs,
    pub summary: NodeId,
    /// Pause, or Resume while the graph holds still (ADR-106).
    pub pause: NodeId,
    pub hide: NodeId,
    /// The last frames' graph.
    pub graph: NodeId,
    /// The bar under the pointer, and the frame the numbers show.
    pub hovered: Option<u64>,
    /// The graph as last filled: newest frame, count, lit bar.
    pub drawn: (u64, usize, Option<usize>),
    /// A bar clicked this frame: the editor picks its frame.
    pub clicked: Option<u64>,
    /// Per part: its time and its bar.
    pub values: Vec<NodeId>,
    pub bars: Vec<NodeId>,
    /// The slowest scripts' rows.
    pub scripts: Vec<NodeId>,
    /// The frame shown, and frames to the next refresh.
    pub shown: u64,
    pub wait: u8,
}

impl ProfilerPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let frame = dock_frame(tree, ui_root, BottomTab::Profiler);
        let (panel, head, column) = (frame.panel, frame.head, frame.column);
        // Cut short with "…" when the dock is narrow: it never runs into
        // Pause.
        let summary = add(
            tree,
            head,
            Label::new("")
                .with_font(FontRole::Mono)
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim)
                .with_ellipsis()
                .with_min_size(Vec2::new(0.0, ROW_H))
                .expanding(),
        );
        let pause = add(
            tree,
            head,
            Button::new("Pause")
                .flat()
                .with_tooltip("Hold the graph still to read a frame")
                .with_min_size(Vec2::new(64.0, ROW_H - 4.0)),
        );
        let hide = head_button(tree, head, "×", "Hide the bottom dock (Cmd+J)");
        let graph = add(
            tree,
            column,
            FrameGraph::new().with_min_size(Vec2::new(0.0, GRAPH_H)),
        );
        let body = add(tree, column, HBox::new().with_spacing(24.0).expanding());
        let left = add(tree, body, VBox::new().with_spacing(2.0).expanding());
        let right = add(tree, body, VBox::new().with_spacing(2.0).expanding());
        let small = theme.font_size_small + 1.0;
        let (mut values, mut bars) = (Vec::new(), Vec::new());
        for (part, colour) in PARTS.into_iter().zip(part_colours()) {
            let row = add(tree, left, HBox::new().with_spacing(8.0));
            // Named in its colour in the graph: the legend.
            add(
                tree,
                row,
                Label::new(part)
                    .with_size(small)
                    .with_color(colour)
                    .with_min_size(Vec2::new(64.0, ROW_H - 6.0)),
            );
            values.push(add(
                tree,
                row,
                Label::new("")
                    .with_font(FontRole::Mono)
                    .with_size(small)
                    .with_color(theme.text_dim)
                    .with_min_size(Vec2::new(72.0, ROW_H - 6.0)),
            ));
            bars.push(add(
                tree,
                row,
                ProgressBar::new(0.0, FRAME_MS as f32)
                    .with_fill(colour)
                    .with_min_size(Vec2::new(80.0, 10.0))
                    .expanding(),
            ));
        }
        add(
            tree,
            right,
            Label::new("Slowest scripts")
                .with_size(small)
                .with_color(theme.text)
                .with_min_size(Vec2::new(0.0, ROW_H - 6.0)),
        );
        let scripts = (0..SCRIPT_ROWS)
            .map(|_| {
                add(
                    tree,
                    right,
                    Label::new("")
                        .with_size(small)
                        .with_color(theme.text_dim)
                        .with_min_size(Vec2::new(0.0, ROW_H - 6.0)),
                )
            })
            .collect();
        let out = Self {
            name: "Profiler".into(),
            panel,
            tabs: frame.tabs,
            summary,
            pause,
            hide,
            graph,
            hovered: None,
            drawn: (0, 0, None),
            clicked: None,
            values,
            bars,
            scripts,
            shown: u64::MAX,
            wait: 0,
        };
        out.place(tree, layout);
        out
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, profiler_rect(layout), layout.window);
    }

    /// The head buttons' icons.
    pub fn set_icons(&self, tree: &mut NodeTree, sheet: IconSheet) {
        head_icons(tree, sheet, &[(self.hide, Icon::Close)]);
    }

    /// Show or hide the strip; draw the graph of `history` and read the
    /// pointer over it (a hover shows that frame, a click picks it);
    /// every few frames show the latest frame's numbers, or at once the
    /// frame hovered or picked. `playing`: a game runs.
    pub fn sync(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        playing: bool,
        history: &FrameHistory,
    ) {
        set_visible(ctx.tree(), self.panel, open);
        if !open {
            self.hovered = None;
            return;
        }
        let input = ctx.input().clone();
        let bar = ctx
            .tree()
            .get_as::<FrameGraph>(self.graph)
            .and_then(|g| g.bar_at(input.mouse_pos));
        self.hovered = bar.and_then(|i| history.get(i)).map(|f| f.frame);
        if input.mouse_left_pressed && self.hovered.is_some() {
            self.clicked = self.hovered;
        }
        set_button(
            ctx.tree(),
            self.pause,
            if history.paused { "Resume" } else { "Pause" },
        );
        self.fill_graph(ctx.tree(), history);
        if history.is_empty() {
            let state = if playing { u64::MAX - 2 } else { u64::MAX - 1 };
            if self.shown != state {
                self.shown = state;
                let text = if playing {
                    "Timing the game's frames…"
                } else {
                    "Play the game (F5) to see where each frame's time goes"
                };
                self.show(ctx.tree(), None, text);
            }
            return;
        }
        // A hovered or picked frame shows at once; the latest waits.
        let fixed = self
            .hovered
            .or(history.picked.filter(|&p| history.find(p).is_some()));
        let f = match fixed.and_then(|p| history.find(p)) {
            Some(f) => f,
            None => {
                if self.wait > 0 && self.shown < u64::MAX - 2 {
                    self.wait -= 1;
                    return;
                }
                match history.shown() {
                    Some(f) => f,
                    None => return,
                }
            }
        };
        if f.frame == self.shown {
            return;
        }
        self.wait = REFRESH;
        self.shown = f.frame;
        let mut head = summary(f);
        head.push_str(&format!("  ·  peak {:.1} ms", history.peak_ms()));
        if fixed.is_some() {
            head = format!("Frame {} · {head}", f.frame);
        }
        if history.paused {
            head = format!("Paused · {head}");
        }
        self.show(ctx.tree(), Some(f), &head);
    }

    /// Give the graph the history's bars, when they changed.
    fn fill_graph(&mut self, tree: &mut NodeTree, history: &FrameHistory) {
        let lit_frame = self.hovered.or(history.picked);
        let lit = lit_frame.and_then(|p| history.frames().position(|f| f.frame == p));
        let newest = history.frames().last().map_or(0, |f| f.frame);
        let drawn = (newest, history.len(), lit);
        if drawn == self.drawn {
            return;
        }
        self.drawn = drawn;
        let Some(g) = tree.get_as_mut::<FrameGraph>(self.graph) else {
            return;
        };
        g.bars = history
            .frames()
            .map(|f| (parts(f).map(|ms| ms as f32), f.total_ms as f32))
            .collect();
        g.lit = lit;
        g.scale_ms = (history.peak_ms() as f32 * 1.1).max(2.0 * FRAME_MS as f32);
    }

    /// The numbers of frame `f` under the head line `head`; none, with
    /// `head` alone, for `None`.
    fn show(&self, tree: &mut NodeTree, f: Option<&FrameProfile>, head: &str) {
        set_label(tree, self.summary, head);
        let Some(f) = f else {
            for (&v, &b) in self.values.iter().zip(&self.bars) {
                set_label(tree, v, "");
                if let Some(bar) = tree.get_as_mut::<ProgressBar>(b) {
                    bar.set_value(0.0);
                }
            }
            for &s in &self.scripts {
                set_label(tree, s, "");
            }
            return;
        };
        let scale = f.total_ms.max(FRAME_MS) as f32;
        for ((&v, &b), ms) in self.values.iter().zip(&self.bars).zip(parts(f)) {
            set_label(tree, v, format!("{ms:.2} ms"));
            if let Some(bar) = tree.get_as_mut::<ProgressBar>(b) {
                bar.max = scale;
                bar.set_value(ms as f32);
            }
        }
        for (i, &row) in self.scripts.iter().enumerate() {
            let text = match f.scripts.get(i) {
                Some(s) => format!("{}   {:.2} ms ×{}", s.path, s.ms, s.calls),
                None if i == 0 => "No script ran".into(),
                None => String::new(),
            };
            set_label(tree, row, text);
        }
    }

    pub fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use EditorCommand as C;
        if let Some(c) = self.tabs.command(button) {
            return Some(c);
        }
        [
            (self.pause, C::PauseProfiler),
            (self.hide, C::ToggleDock(super::DockSide::Bottom)),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

/// The head line: `16.4 ms · 61 fps · 42 draws · 120 nodes`.
pub fn summary(f: &FrameProfile) -> String {
    format!(
        "{:.1} ms · {:.0} fps · {} draw{} · {} nodes",
        f.total_ms,
        f.fps,
        f.draw_calls,
        if f.draw_calls == 1 { "" } else { "s" },
        f.nodes
    )
}

impl ember_scene::Node for ProfilerPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<ProfilerPanel>(me)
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

impl super::EditorApp {
    /// The last frames of the Play, as the Profiler tab's graph shows
    /// them (ADR-106). Kept only while the tab is open.
    pub fn profiler_history(&self) -> &FrameHistory {
        &self.profile_history
    }

    /// Hold the graph still (`true`), or go on with the latest frames,
    /// which also lets go of a picked frame.
    pub fn pause_profiler(&mut self, paused: bool) {
        self.profile_history.paused = paused;
        if !paused {
            self.profile_history.picked = None;
        }
    }

    /// Show frame `frame`'s numbers (`None`: the latest again). Picking
    /// one pauses the graph, so it stays to be read.
    pub fn pick_profiler_frame(&mut self, frame: Option<u64>) {
        self.profile_history.picked = frame;
        if frame.is_some() {
            self.profile_history.paused = true;
        }
    }

    /// After a Play frame: keep it in the history while the tab is open.
    pub(super) fn record_profile(&mut self) {
        if !self.profiler_shown() {
            return;
        }
        let Some(play) = self.play.as_ref() else {
            return;
        };
        if play.tree().profiling() {
            self.profile_history.begin(play.serial());
            self.profile_history.push(play.profile());
        }
    }

    /// The profiler strip is on screen.
    pub fn profiler_shown(&self) -> bool {
        self.layout.docks.bottom_on(super::BottomTab::Profiler)
    }

    /// While the Profiler tab is open, the game is profiled; closing it
    /// stops what it started (a script's `perf` keeps its own).
    pub(super) fn sync_profiling(&mut self) {
        let want = self.profiler_shown();
        let Some(play) = self.play.as_mut() else {
            self.profiling_by_tab = false;
            return;
        };
        if want && !play.tree().profiling() {
            play.set_profiling(true);
            self.profiling_by_tab = true;
        } else if !want && self.profiling_by_tab {
            play.set_profiling(false);
            self.profiling_by_tab = false;
        }
    }
}
