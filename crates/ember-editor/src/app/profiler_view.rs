//! The Profiler panel (D3, ADR-099): a tab of the bottom strip that
//! shows, while the game plays, where its frames' time goes.
//!
//! ```text
//!  [Output] [Shell] [Console] [Profiler] │ 16.4 ms · 61 fps · 42 draws · 120 nodes   [×]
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

use super::style::{self, CHROME_BG, ROW_H, SEPARATOR};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, pin_panel, set_label, set_visible,
};
use ember_core::math::Rect;
use ember_macros::Node;
use ember_scene::{FrameProfile, NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// The strip's height.
pub const PROFILER_H: f32 = 180.0;
/// Scripts listed.
pub const SCRIPT_ROWS: usize = 6;
/// Frames between two refreshes of the numbers.
const REFRESH: u8 = 15;
/// A 60 fps frame, in milliseconds: the bars' scale.
const FRAME_MS: f64 = 1000.0 / 60.0;

/// The strip's area, over the bottom of the preview.
pub fn profiler_rect(layout: &EditorLayout) -> Rect {
    let preview = layout.preview();
    let h = PROFILER_H.min(preview.h * 0.6);
    Rect::new(preview.x, preview.y + preview.h - h, preview.w, h)
}

/// The parts of a frame, as the rows name them.
pub const PARTS: [&str; 5] = ["Scripts", "Physics", "Process", "UI", "Draw"];

fn parts(f: &FrameProfile) -> [f64; 5] {
    [f.scripts_ms, f.physics_ms, f.process_ms, f.ui_ms, f.draw_ms]
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorProfiler"]
pub struct ProfilerPanel {
    pub name: String,
    pub panel: NodeId,
    pub to_output: NodeId,
    pub to_shell: NodeId,
    pub to_console: NodeId,
    pub summary: NodeId,
    pub hide: NodeId,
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
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(CHROME_BG)
                .with_border(1.0, Some(SEPARATOR))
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
        let tabs =
            super::shell_view::bottom_tabs(tree, head, super::shell_view::StripTab::Profiler);
        let summary = add(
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
            Button::new("×").flat().with_min_size(Vec2::new(0.0, ROW_H)),
        );
        let body = add(tree, column, HBox::new().with_spacing(24.0).expanding());
        let left = add(tree, body, VBox::new().with_spacing(2.0).expanding());
        let right = add(tree, body, VBox::new().with_spacing(2.0).expanding());
        let small = theme.font_size_small + 1.0;
        let (mut values, mut bars) = (Vec::new(), Vec::new());
        for part in PARTS {
            let row = add(tree, left, HBox::new().with_spacing(8.0));
            add(
                tree,
                row,
                Label::new(part)
                    .with_size(small)
                    .with_color(theme.text)
                    .with_min_size(Vec2::new(64.0, ROW_H - 6.0)),
            );
            values.push(add(
                tree,
                row,
                Label::new("")
                    .with_size(small)
                    .with_color(theme.text_dim)
                    .with_min_size(Vec2::new(72.0, ROW_H - 6.0)),
            ));
            bars.push(add(
                tree,
                row,
                ProgressBar::new(0.0, FRAME_MS as f32)
                    .with_fill(style::BRAND)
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
        set_visible(tree, panel, false);
        let out = Self {
            name: "Profiler".into(),
            panel,
            to_output: tabs.output,
            to_shell: tabs.shell,
            to_console: tabs.console,
            summary,
            hide,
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

    /// Show or hide the strip and, every few frames, `profile` (the
    /// game's last frame; `None` when no game plays).
    pub fn sync(&mut self, ctx: &mut NodeContext, open: bool, profile: Option<&FrameProfile>) {
        set_visible(ctx.tree(), self.panel, open);
        if !open {
            return;
        }
        let Some(f) = profile else {
            if self.shown != u64::MAX - 1 {
                self.shown = u64::MAX - 1;
                self.show(ctx.tree(), None);
            }
            return;
        };
        if self.wait > 0 && self.shown != u64::MAX - 1 {
            self.wait -= 1;
            return;
        }
        if f.frame == self.shown {
            return;
        }
        self.wait = REFRESH;
        self.shown = f.frame;
        self.show(ctx.tree(), Some(f));
    }

    fn show(&self, tree: &mut NodeTree, f: Option<&FrameProfile>) {
        let Some(f) = f.filter(|f| f.frame > 0) else {
            let text = match f {
                Some(_) => "Timing the game's frames…",
                None => "Play the game (F5) to see where each frame's time goes",
            };
            set_label(tree, self.summary, text);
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
        set_label(tree, self.summary, summary(f));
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
        [
            (self.to_output, C::ShowOutput),
            (self.to_shell, C::ToggleShell),
            (self.to_console, C::ToggleConsole),
            (self.hide, C::ToggleProfiler),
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
    /// The profiler strip is on screen.
    pub fn profiler_shown(&self) -> bool {
        self.show_profiler && !self.show_output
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
