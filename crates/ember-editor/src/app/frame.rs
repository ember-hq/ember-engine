//! The window's frame (v0.6.4): the rail's buttons, the gaps and round
//! corners between the panels, the open files' names on their tabs and
//! the problems counted in the status bar.
//!
//! ```text
//!  rail │ Scene, Files ─ Debug, AI ─┄─ Help, Settings
//! ```
//!
//! What the rail opens takes the left dock's place: a tab of the
//! [`Docks`](super::Docks), or a [`SideTool`]. A click on the lit icon hides
//! the dock. A new list gets a button
//! here, not a floating window.

use super::atlas::editor_control;
use super::docks::GAP;
use super::style::{self, Tone};
use super::*;
use crate::icons::{IconSheet, More};
use crate::play::OutputLine;
use ember_ui::ButtonIcon;

/// How round a panel is.
pub(super) const RADIUS: f32 = 10.0;
/// How thick the ring is that cuts a panel's corners: less than a gap.
const RING: f32 = GAP - 1.0;

/// A tool in the left dock's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SideTool {
    Debug,
    Review,
}

/// What a button of the frame does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FrameAction {
    Debug,
    Review,
    Help,
    Settings,
    Problems,
}

#[derive(Default)]
pub(super) struct FrameState {
    pub(super) tool: Option<SideTool>,
    /// The [`Frame`], to put panels under.
    pub(super) cover: Option<NodeId>,
    buttons: Vec<(NodeId, FrameAction)>,
    errors: Option<NodeId>,
    warnings: Option<NodeId>,
    icons: bool,
    /// Frames until the game is held, for a picture.
    pub(super) hold_in: u32,
}

/// Draws the ground between the panels, over them: so a panel is a
/// plain rect that knows nothing of its round corners.
#[derive(Debug, Clone)]
pub struct Frame {
    name: String,
    base: ControlBase,
    layout: EditorLayout,
    /// One view has the whole centre, the bottom dock's place too.
    whole: bool,
}

editor_control!(Frame, "EditorFrame");

impl Frame {
    pub(super) fn new(layout: EditorLayout) -> Self {
        Self {
            name: "Frame".into(),
            base: ControlBase::new(),
            layout,
            whole: false,
        }
    }
}

impl Control for Frame {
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
        let ground = style::palette().top_bar;
        let l = &self.layout;
        let centre = l.centre();
        let (view, bottom) = match self.whole {
            true => (centre, Rect::new(0.0, 0.0, 0.0, 0.0)),
            false => (l.viewport(), l.bottom_dock()),
        };
        let (top, h, end) = (TOP_H, l.body_h(), l.window.x);
        let left = l.left_rail().w + l.outline_w();
        let right = centre.x + centre.w;
        let inspector = l.inspector_w();
        let mut fill = |x: f32, y: f32, w: f32, h: f32| {
            if w > 0.0 && h > 0.0 {
                ui.draw_background(Rect::new(x, y, w, h), ground);
            }
        };
        fill(left, top, centre.x - left, h);
        fill(right, top, end - GAP - inspector - right, h);
        fill(end - GAP, top, GAP, h);
        if bottom.h > 0.0 {
            fill(bottom.x, bottom.y - GAP, bottom.w, GAP);
        }
        for r in [l.outline(), view, bottom, l.inspector()] {
            if r.w > 0.0 && r.h > 0.0 {
                // Over the panel's corners alone. What is drawn is the half
                // of the line inside `around`.
                let around = Rect::new(r.x - RING, r.y - RING, r.w + 2.0 * RING, r.h + 2.0 * RING);
                ui.push_clip(r);
                ui.draw_border_rounded(around, RADIUS + RING, 2.0 * RING, ground);
                ui.pop_clip();
            }
        }
    }
}

ember_ui::control_node!(Frame);

/// A flat button with one icon, its words its tooltip.
pub(super) fn icon_button(text: &str, tip: impl Into<String>) -> Button {
    Button::new(text)
        .flat()
        .with_align(Alignment::Center)
        .with_padding(Vec2::ZERO)
        .with_min_size(Vec2::splat(style::CONTROL_H))
        .with_tooltip(tip)
}

/// Show `image` alone on a button, `size` wide.
pub(super) fn only_icon(tree: &mut NodeTree, id: NodeId, image: ember_ui::IconImage, size: f32) {
    if let Some(b) = node_mut::<Button>(tree, id) {
        b.set_icon(Some(ButtonIcon {
            size,
            only: true,
            ..ButtonIcon::new(image)
        }));
    }
}

/// An icon's colour on the rail: in the accent when `on`.
fn light(tree: &mut NodeTree, id: NodeId, on: bool) {
    let p = style::palette();
    if let Some(b) = node_mut::<Button>(tree, id) {
        b.set_selected(on);
        if let Some(icon) = &mut b.icon {
            icon.tint = Some(if on { p.accent_fg } else { p.text_muted });
        }
    }
}

impl EditorApp {
    /// The editor's icons, once loaded.
    pub(super) fn icon_sheet(&self, tree: &mut NodeTree) -> Option<IconSheet> {
        node_mut::<Toolbar>(tree, self.panels?.toolbar)?.icons
    }

    /// The rail's tools and the status bar's counts.
    pub(super) fn add_frame_buttons(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        let Some(rail) = node_mut::<Docks>(tree, panels.docks).map(|d| d.left_rail) else {
            return;
        };
        let Some(&column) = tree.children(rail).first() else {
            return;
        };
        let tool = |text: &str, tip: String| docks::rail_button(text).with_tooltip(tip);
        let mut put = |tree: &mut NodeTree, action, button| {
            let id = add(tree, column, button);
            self.frame.buttons.push((id, action));
        };
        put(tree, FrameAction::Debug, tool("Debug", "Debug".into()));
        put(tree, FrameAction::Review, tool("AI", "AI changes".into()));
        style::spacer(tree, column);
        put(tree, FrameAction::Help, tool("Help", "Help (F1)".into()));
        let keys = format!("Settings ({})", style::command_key(","));
        put(tree, FrameAction::Settings, tool("Settings", keys));

        let Some((bar, summary)) =
            node_mut::<Toolbar>(tree, panels.toolbar).map(|t| (t.status_bar, t.summary))
        else {
            return;
        };
        let Some(&line) = tree.children(bar).first() else {
            return;
        };
        let at = tree.children(line).iter().position(|&c| c == summary);
        let mut count = |tree: &mut NodeTree, tip: &str| {
            let b = Button::new("")
                .flat()
                .with_size(style::theme().font_size_small)
                .with_padding(Vec2::new(style::space::XS, 0.0))
                .with_tooltip(tip)
                .hidden();
            let id = tree.insert(b);
            let _ = tree.attach_at(id, line, at.unwrap_or(0));
            self.frame.buttons.push((id, FrameAction::Problems));
            id
        };
        // The second goes before the first.
        let warnings = count(tree, "Warnings: show the Output");
        let errors = count(tree, "Errors: show the Output");
        (self.frame.errors, self.frame.warnings) = (Some(errors), Some(warnings));
    }

    /// What a click on `button` asks for.
    pub(super) fn frame_request(&self, button: NodeId) -> Option<Request> {
        let (_, action) = self.frame.buttons.iter().find(|(b, _)| *b == button)?;
        let hide = Request::Command(EditorCommand::ToggleDock(DockSide::Left));
        let tool = self.frame.tool;
        Some(match action {
            // A click on the lit icon hides what it shows.
            FrameAction::Debug if tool == Some(SideTool::Debug) => hide,
            FrameAction::Review if tool == Some(SideTool::Review) => hide,
            FrameAction::Debug => Request::Debug(debug_view::DebugAction::Show),
            FrameAction::Review => Request::Review(review_view::ReviewAction::Open),
            FrameAction::Help => {
                Request::Command(EditorCommand::OpenHelp(help_view::HelpTarget::Context))
            }
            FrameAction::Settings => Request::Command(EditorCommand::OpenEditorSettings {
                page: EditorPage::General,
            }),
            FrameAction::Problems => Request::Command(EditorCommand::OpenDock(DockPlace::Bottom(
                BottomTab::Output,
            ))),
        })
    }

    /// Put `tool` in the left dock (`None`: its own tab again).
    pub(super) fn show_side(&mut self, tool: Option<SideTool>) {
        self.frame.tool = tool;
        if tool.is_some() {
            self.layout.docks.set_shown(DockSide::Left, true);
        }
    }

    /// Put `panel` at the end of what the [`Frame`] covers, so menus and
    /// dialogs stay over it.
    pub(super) fn under_frame(&self, tree: &mut NodeTree, panel: impl Node) -> Option<NodeId> {
        let root = self.panels?.ui_root;
        let at = tree
            .children(root)
            .iter()
            .position(|&c| Some(c) == self.frame.cover)?;
        let id = tree.insert(panel);
        tree.attach_at(id, root, at).ok()?;
        Some(id)
    }

    /// Each frame, after the docks: the frame's own pieces.
    pub(super) fn sync_frame(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        if !self.layout.docks.left_shown {
            self.frame.tool = None;
        }
        let tool = self.frame.tool;
        let whole = self.states_over();
        if let Some(cover) = self.frame.cover
            && let Some(f) = node_mut::<Frame>(tree, cover)
        {
            f.layout = self.layout;
            f.whole = whole;
            f.base_mut().min_size = self.layout.window;
        }
        let sheet = self.icon_sheet(tree);
        if let Some(sheet) = sheet
            && !std::mem::replace(&mut self.frame.icons, true)
        {
            for (id, action) in &self.frame.buttons {
                let image = match action {
                    FrameAction::Debug => sheet.more(More::Bug),
                    FrameAction::Review => sheet.more(More::Ai),
                    FrameAction::Help => sheet.more(More::Help),
                    FrameAction::Settings => sheet.image(crate::icons::Icon::Settings),
                    FrameAction::Problems => continue,
                };
                only_icon(tree, *id, image, docks::RAIL_ICON);
            }
            if let Some(chip) = self.review_chip()
                && let Some(b) = node_mut::<Button>(tree, chip)
            {
                b.set_icon(Some(ButtonIcon {
                    size: 12.0,
                    ..ButtonIcon::new(sheet.more(More::Ai))
                }));
            }
        }
        if let Some(docks) = node_mut::<Docks>(tree, panels.docks).cloned() {
            let d = self.layout.docks;
            for (id, place) in docks.buttons {
                if let DockPlace::Left(tab) = place {
                    light(
                        tree,
                        id,
                        d.left_shown && tool.is_none() && tab == d.left_tab,
                    );
                }
            }
        }
        let changes = self.review_count();
        for (id, action) in self.frame.buttons.clone() {
            match action {
                FrameAction::Debug => light(tree, id, tool == Some(SideTool::Debug)),
                FrameAction::Review => {
                    light(tree, id, tool == Some(SideTool::Review));
                    if let Some(b) = node_mut::<Button>(tree, id) {
                        let tip = match changes {
                            0 => "AI changes".to_string(),
                            n => format!("AI changes ({n})"),
                        };
                        b.base_mut().tooltip = tip;
                        if changes > 0
                            && let Some(icon) = &mut b.icon
                        {
                            icon.tint = Some(style::palette().tone(Tone::Ai).ink);
                        }
                    }
                }
                FrameAction::Help | FrameAction::Settings => light(tree, id, false),
                FrameAction::Problems => {}
            }
        }
        if let Some(o) = node_mut::<Outline>(tree, panels.outline).map(|o| o.panel) {
            set_visible(tree, o, self.layout.docks.left_shown && tool.is_none());
        }
        if self.frame.hold_in > 0 {
            self.frame.hold_in -= 1;
            if self.frame.hold_in == 0 {
                self.request(EditorCommand::PauseGame);
            }
        }
        self.sync_pill(tree, panels);
        self.sync_problems(tree);
        self.name_tabs(tree, panels, sheet);
    }

    /// The pill's colour, and its words at a breakpoint.
    fn sync_pill(&self, tree: &mut NodeTree, panels: Panels) {
        let Some(t) = node_mut::<Toolbar>(tree, panels.toolbar) else {
            return;
        };
        let (pill, dot, text) = (t.pill, t.pill_dot, t.pill_text);
        let stopped = self.debug_stop().is_some();
        let held = stopped || self.paused;
        let tone = style::palette().tone(if held { Tone::Held } else { Tone::Live });
        if let Some(panel) = node_mut::<Panel>(tree, pill) {
            panel.background = Some(tone.tint);
        }
        for id in [dot, text] {
            if let Some(l) = node_mut::<Label>(tree, id) {
                l.color = Some(tone.ink);
            }
        }
        if stopped {
            set_label(tree, text, "Stopped");
        }
    }

    fn sync_problems(&self, tree: &mut NodeTree) {
        let count =
            |wanted: fn(&OutputLine) -> bool| self.output.iter().filter(|l| wanted(l)).count();
        let p = style::palette();
        for (id, n, mark, ink) in [
            (
                self.frame.errors,
                count(|l| matches!(l, OutputLine::Error(_))),
                "×",
                p.error,
            ),
            (
                self.frame.warnings,
                count(|l| matches!(l, OutputLine::Warning(_))),
                "△",
                p.warning,
            ),
        ] {
            let Some(id) = id else { continue };
            set_visible(tree, id, n > 0);
            if let Some(b) = node_mut::<Button>(tree, id) {
                let words = format!("{mark} {n}");
                if n > 0 && b.text != words {
                    b.set_text(words);
                }
                b.text_color = Some(ink);
            }
        }
    }

    /// The open files' names on the tabs over the view, a dot on what is
    /// not saved; the Game tab only while there is a game.
    fn name_tabs(&self, tree: &mut NodeTree, panels: Panels, sheet: Option<IconSheet>) {
        use crate::icons::Icon;
        let Some(t) = node_mut::<Toolbar>(tree, panels.toolbar).cloned() else {
            return;
        };
        let p = style::palette();
        let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
        let script = self.scripts.get(self.script_current);
        let game = self.game_here() || self.backstage.is_some();
        let looking = self.game_here() && !self.play_script;
        // The names share what the other tabs and the buttons over the
        // game leave, about a letter's width at a time; those buttons
        // lose their words first.
        const LETTER: f32 = 7.0;
        const AROUND: f32 = 54.0;
        let file = self.file_name();
        let scripted = script.map_or_else(|| "Script".into(), |s| name(&s.path));
        let open = !self.scripts.is_empty();
        let shown = [(true, &file), (open, &scripted)];
        let wants: f32 = shown
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, t)| t.chars().count() as f32 * LETTER + AROUND)
            .sum();
        let others = [game, self.sprites.is_some(), self.tiles.is_some()];
        let mut room = self.layout.viewport_tabs().w - 20.0;
        room -= others.iter().filter(|on| **on).count() as f32 * 66.0;
        let worded = looking && wants + 240.0 <= room;
        if looking {
            room -= if worded { 240.0 } else { 90.0 };
        }
        self.say_words(tree, worded);
        let files = shown.iter().filter(|(on, _)| *on).count() as f32;
        // A short name leaves its room to the long one.
        let short = shown
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, t)| t.chars().count() as f32 * LETTER + AROUND)
            .filter(|w| *w <= room / files)
            .fold(0.0, f32::max);
        let each = if short > 0.0 && files > 1.0 {
            room - short
        } else {
            room / files
        };
        let letters = (((each - AROUND) / LETTER).max(0.0) as usize).max(8);
        let cut = |name: &str| super::alert::cut_middle(name, letters);
        for (id, text, dirty, icon, tint) in [
            (
                t.scene_tab,
                cut(&file),
                self.doc.is_dirty(),
                Icon::FileScene,
                p.accent_fg,
            ),
            (t.game_tab, "Game".into(), false, Icon::Play, p.playing_text),
            (
                t.script_tab,
                cut(&scripted),
                self.scripts.iter().any(|s| s.is_dirty()),
                Icon::Script,
                p.tone(Tone::Info).ink,
            ),
        ] {
            let Some(b) = node_mut::<Button>(tree, id) else {
                continue;
            };
            if b.text != text {
                b.set_text(text);
            }
            let hint = if dirty { "●" } else { "" };
            if b.hint != hint {
                b.set_hint(hint);
            }
            if let Some(sheet) = sheet {
                b.set_icon(Some(ButtonIcon {
                    size: 14.0,
                    tint: Some(tint),
                    ..ButtonIcon::new(sheet.image(icon))
                }));
            }
        }
        for (id, whole) in [(t.scene_tab, &file), (t.script_tab, &scripted)] {
            if let Some(b) = node_mut::<Button>(tree, id) {
                let tip = if b.text == *whole { "" } else { whole };
                if b.base().tooltip != tip {
                    b.base_mut().tooltip = tip.into();
                }
            }
        }
        set_visible(tree, t.game_tab, game);
    }
}
