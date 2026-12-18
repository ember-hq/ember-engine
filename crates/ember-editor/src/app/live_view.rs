//! The live inspector (D4, ADR-102): while the game plays, the right
//! dock shows the running node picked in the outline's Game tree, its
//! values following the game, and changes typed into it go to the
//! running game. **Keep** writes the selected node's changes into the
//! open scene, **Keep all** every change, each as one undo step.
//!
//! ```text
//!  ● Game · live values                    (green strip, as the status bar)
//!  Player
//!  Sprite · Player · from the scene
//!  [Keep] [Keep all (3)]   2 changed, not in the scene until Keep
//!  ─ PROPERTIES
//!  position •  [ 120 ] [ 64 ]  ×         (changed: accent, × puts it back)
//!  speed     [ 300 ]                      (the script's export)
//! ```
//!
//! Values are read again ten times a second and the tree four times a
//! second, never in a field being typed into. A field once clicked
//! takes the keys from the game; Enter sets the value and gives them
//! back, Escape gives them back.
//!
//! The data (the tree, a node's values, the changes and Keep) is in
//! [`crate::live`], headless; [`EditorApp`]'s `live_*` methods and
//! [`EditorApp::keep`] are what a tool driving the editor (D6) calls.

use super::inspector::{
    KEY_W, Kind, PAD, RowEditor, SWATCH, cycle_text, field_width, kind_of, toggle_text,
};
use super::style::{self, ROW_H};
use super::{
    Edit, EditorApp, EditorLayout, Inspector, Outline, TAB_H, add, node_mut, pin_panel, place,
    set_button, set_field, set_label, set_visible, with_panel,
};
use crate::live::{KeepReport, Live, LiveChange, LiveKey, LiveNode, LiveRow};
use crate::play::OutputLine;
use crate::value;
use ember_core::{Color, Variant};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// Seconds between two readings of the shown node's values.
pub const LIVE_EVERY: f32 = 0.1;
/// Seconds between two readings of the running tree.
pub const TREE_EVERY: f32 = 0.25;
/// Rows the Game tree shows at most; the rest is counted.
pub const MAX_LIVE_ROWS: usize = 300;
/// The node card: name, class and origin, the Keep row.
const CARD_H: f32 = 118.0;

/// What the Game tree and the live inspector ask of the editor.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveAsk {
    /// Show this running node.
    Select(NodeId),
    /// Change a value (a property or a script export) of a running node.
    Set {
        node: NodeId,
        key: String,
        edit: Edit,
    },
    /// Put a changed value back as it was, and forget the change.
    Revert { node: NodeId, key: String },
    /// Write this node's changes (`None`: every change) into the scene.
    Keep(Option<NodeId>),
}

/// Queue `ask` on the `EditorApp` above the node the handler runs on.
pub(crate) fn ask(ctx: &mut NodeContext, ask: LiveAsk) {
    let mut at = Some(ctx.current_id());
    let tree = ctx.tree();
    while let Some(id) = at {
        if let Some(app) = node_mut::<EditorApp>(tree, id) {
            app.live.asks.push(ask);
            return;
        }
        at = tree.parent(id);
    }
}

/// The editor's live state while playing.
#[derive(Debug, Default)]
pub struct LiveView {
    /// The changes not kept yet, and the running node shown.
    pub state: Live,
    asks: Vec<LiveAsk>,
    /// The live inspector's panel node.
    pub(super) panel: Option<NodeId>,
    /// The live panels show (the game plays).
    on: bool,
    /// The Play session they show.
    session: u64,
    values_in: f32,
    tree_in: f32,
    /// The Game tree's rows as last built: node and depth.
    shape: Vec<(NodeId, usize)>,
    /// Read again now, not at the next tick.
    dirty: bool,
    /// Give the keys back to the game (a value was entered).
    blur: bool,
    /// The scene's node for the one shown, to select after Stop.
    selected_doc: Option<NodeId>,
    /// Pick mode (ADR-106): a click in the game view picks the node
    /// under it instead of reaching the game.
    picking: bool,
}

/// What the Keep row says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeepSummary {
    /// Changes of the node shown, and whether they can be kept.
    pub node: usize,
    pub keepable: bool,
    /// Every change not kept yet.
    pub all: usize,
    /// The node shown was freed by the game.
    pub gone: bool,
}

/// One value's row.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveField {
    pub key: String,
    pub row: NodeId,
    pub label: NodeId,
    /// `None`: shown, not changed (a file a node loads).
    pub editor: Option<RowEditor>,
    /// The value's text when it has no editor.
    pub text: Option<NodeId>,
    /// × to put a changed value back.
    pub revert: Option<NodeId>,
    pub value: Variant,
    pub changed: bool,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorLiveInspector"]
pub struct LiveInspector {
    pub name: String,
    pub panel: NodeId,
    pub title: NodeId,
    pub card: NodeId,
    /// The running node's name, and its class, path and origin.
    pub node_name: NodeId,
    pub header: NodeId,
    pub origin: NodeId,
    pub keep: NodeId,
    pub keep_all: NodeId,
    pub note: NodeId,
    /// Shown with nothing selected, or the node gone.
    pub empty: NodeId,
    pub empty_text: NodeId,
    pub scroll: NodeId,
    pub list: NodeId,
    /// The running node the rows show.
    pub node: Option<NodeId>,
    pub fields: Vec<LiveField>,
    pub captions: Vec<NodeId>,
}

impl LiveInspector {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_border(1.0, Some(style::palette().line))
                .hidden(),
        );
        let strip = add(
            tree,
            panel,
            Panel::new()
                .with_background(style::palette().playing_bar)
                .with_border(0.0, None)
                .with_anchors(Anchors::TOP_WIDE)
                .with_min_size(Vec2::new(0.0, TAB_H)),
        );
        let row = add(
            tree,
            strip,
            HBox::new()
                .with_padding(Margins::new(PAD, 0.0, PAD, 0.0))
                .with_anchors(Anchors::FULL_RECT),
        );
        let title = add(
            tree,
            row,
            Label::new("●  Game · live values")
                .with_color(Color::WHITE)
                .with_min_size(Vec2::new(0.0, TAB_H)),
        );
        let card = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(4.0)
                .with_padding(Margins::new(PAD, PAD, PAD, 0.0))
                .with_offset(Vec2::new(0.0, TAB_H)),
        );
        let node_name = add(tree, card, Label::new("").with_size(theme.font_size_large));
        let header = add(
            tree,
            card,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim),
        );
        let origin = add(
            tree,
            card,
            Label::new("").with_size(theme.font_size_small + 1.0),
        );
        let keep_row = add(tree, card, HBox::new().with_spacing(4.0));
        let keep = add(
            tree,
            keep_row,
            Button::new("Keep")
                .with_style(ButtonStyle::Accent)
                .with_min_size(Vec2::new(0.0, ROW_H + 2.0)),
        );
        let keep_all = add(
            tree,
            keep_row,
            Button::new("Keep all").with_min_size(Vec2::new(0.0, ROW_H + 2.0)),
        );
        let note = add(
            tree,
            card,
            Label::new("")
                .with_size(theme.font_size_small)
                .with_color(theme.text_dim),
        );
        let empty = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(6.0)
                .with_padding(Margins::all(16.0))
                .with_offset(Vec2::new(0.0, TAB_H + 8.0)),
        );
        add(
            tree,
            empty,
            Label::new("No running node shown").with_size(theme.font_size_large),
        );
        let empty_text = add(
            tree,
            empty,
            Label::new("Pick a node in the Game tree: its values follow the game.")
                .with_color(theme.text_dim),
        );
        let scroll = add(
            tree,
            panel,
            ScrollContainer::new().with_offset(Vec2::new(0.0, TAB_H + CARD_H)),
        );
        let list = add(
            tree,
            scroll,
            VBox::new()
                .with_spacing(4.0)
                .with_padding(Margins::new(PAD, 2.0, PAD, PAD)),
        );
        let me = Self {
            name: "LiveInspector".into(),
            panel,
            title,
            card,
            node_name,
            header,
            origin,
            keep,
            keep_all,
            note,
            empty,
            empty_text,
            scroll,
            list,
            node: None,
            fields: Vec::new(),
            captions: Vec::new(),
        };
        me.place(tree, layout);
        me
    }

    /// Fit the panel to the inspector's place.
    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        let r = layout.inspector();
        pin_panel(tree, self.panel, r, layout.window);
        let top = TAB_H + CARD_H;
        place::<VBox>(tree, self.card, Vec2::new(0.0, TAB_H), Vec2::new(r.w, 0.0));
        place::<ScrollContainer>(
            tree,
            self.scroll,
            Vec2::new(0.0, top),
            Vec2::new(r.w, (r.h - top).max(0.0)),
        );
    }

    /// The text fields of `key` (one, or one per part).
    pub fn fields_of(&self, key: &str) -> Vec<NodeId> {
        match self.fields.iter().find(|f| f.key == key).map(|f| &f.editor) {
            Some(Some(RowEditor::Fields { fields, .. })) => fields.clone(),
            _ => Vec::new(),
        }
    }

    /// The toggle or cycle button of `key`.
    pub fn button_of(&self, key: &str) -> Option<NodeId> {
        match self.fields.iter().find(|f| f.key == key)?.editor {
            Some(RowEditor::Toggle(b) | RowEditor::Cycle(b, _)) => Some(b),
            _ => None,
        }
    }

    /// The × of a changed `key`.
    pub fn revert_of(&self, key: &str) -> Option<NodeId> {
        self.fields.iter().find(|f| f.key == key)?.revert
    }

    /// Is `id` one of the value fields (typing in it takes the keys)?
    pub fn owns_field(&self, id: NodeId) -> bool {
        self.fields.iter().any(|f| match &f.editor {
            Some(RowEditor::Fields { fields, .. }) => fields.contains(&id),
            _ => false,
        })
    }

    /// Show `node` (`None`: nothing, or `gone`), rebuilding the rows
    /// when the node or its values' shape changed, else updating them
    /// in place, but never the `focused` field.
    pub fn show(
        &mut self,
        ctx: &mut NodeContext,
        node: Option<&LiveNode>,
        summary: &KeepSummary,
        focused: Option<NodeId>,
    ) {
        let tree = ctx.tree();
        set_visible(tree, self.card, node.is_some());
        set_visible(tree, self.scroll, node.is_some());
        set_visible(tree, self.empty, node.is_none());
        set_label(
            tree,
            self.empty_text,
            if summary.gone {
                "The game freed this node. Its changes can still be kept with Keep all."
            } else {
                "Pick a node in the Game tree: its values follow the game."
            },
        );
        set_button(tree, self.keep_all, format!("Keep all ({})", summary.all));
        if let Some(b) = node_mut::<Button>(tree, self.keep_all) {
            b.set_disabled(summary.all == 0);
        }
        if let Some(b) = node_mut::<Button>(tree, self.keep) {
            b.set_disabled(summary.node == 0 || !summary.keepable);
        }
        let Some(node) = node else {
            self.clear(ctx);
            return;
        };
        set_label(tree, self.node_name, node.name.clone());
        set_label(tree, self.header, format!("{} · {}", node.class, node.path));
        let (origin, colour) = match node.origin {
            Ok(_) => (
                "From the scene: Keep writes a change into it",
                style::theme().text_dim,
            ),
            Err(why) => (why.reason(), style::palette().accent_fg),
        };
        set_label(tree, self.origin, origin);
        if let Some(l) = node_mut::<Label>(tree, self.origin) {
            l.color = Some(colour);
        }
        set_label(
            tree,
            self.note,
            match summary.node {
                0 => "A change goes to the game; Keep writes it into the scene.".to_string(),
                1 => "1 change, not in the scene until Keep.".to_string(),
                n => format!("{n} changes, not in the scene until Keep."),
            },
        );
        let shape = |key: &str, v: &Variant, hint, editable: bool, changed: bool| {
            (key.to_string(), editable.then(|| kind_of(v, hint)), changed)
        };
        let same = self.node == Some(node.id)
            && self.fields.len() == node.values.len()
            && self.fields.iter().zip(&node.values).all(|(f, v)| {
                let old = (f.key.clone(), f.editor.as_ref().map(editor_kind), f.changed);
                old == shape(v.key.name(), &v.value, v.hint, v.editable, v.changed)
            });
        if same {
            let tree = ctx.tree();
            for (f, v) in self.fields.iter_mut().zip(&node.values) {
                f.value = v.value.clone();
                refresh(tree, f, focused);
            }
            return;
        }
        self.clear(ctx);
        self.node = Some(node.id);
        let mut section = None;
        for v in &node.values {
            let here = match &v.key {
                LiveKey::Property(_) => "Properties".to_string(),
                LiveKey::Export(_) => match &node.script {
                    Some(path) => format!("Script · {path}"),
                    None => "Script".to_string(),
                },
            };
            if section.as_ref() != Some(&here) {
                let c = ctx.spawn_child(self.list, style::caption(&here));
                self.captions.push(c);
                section = Some(here);
            }
            let field = spawn_field(ctx, self.list, v.key.name(), v);
            self.fields.push(field);
        }
        if let Some(scroll) = node_mut::<ScrollContainer>(ctx.tree(), self.scroll) {
            scroll.set_scroll(0.0);
        }
    }

    fn clear(&mut self, ctx: &mut NodeContext) {
        for f in std::mem::take(&mut self.fields) {
            ctx.despawn(f.row);
        }
        for c in std::mem::take(&mut self.captions) {
            ctx.despawn(c);
        }
        self.node = None;
    }

    /// What a click on `button` asks for, if it is one of ours.
    pub fn on_click(&self, button: NodeId) -> Option<LiveAsk> {
        if button == self.keep_all {
            return Some(LiveAsk::Keep(None));
        }
        let node = self.node?;
        if button == self.keep {
            return Some(LiveAsk::Keep(Some(node)));
        }
        self.fields.iter().find_map(|f| {
            if f.revert == Some(button) {
                return Some(LiveAsk::Revert {
                    node,
                    key: f.key.clone(),
                });
            }
            let edit = match &f.editor {
                Some(RowEditor::Toggle(b)) if *b == button => {
                    Edit::Set(Variant::Bool(!f.value.as_bool().unwrap_or(false)))
                }
                Some(RowEditor::Cycle(b, names)) if *b == button && !names.is_empty() => {
                    let at = names.iter().position(|n| Some(*n) == f.value.as_str());
                    let next = names[at.map_or(0, |i| (i + 1) % names.len())];
                    Edit::Set(Variant::String(next.into()))
                }
                _ => return None,
            };
            Some(LiveAsk::Set {
                node,
                key: f.key.clone(),
                edit,
            })
        })
    }

    /// What Enter in `input` asks for, if it is one of our fields.
    pub fn on_submit(&self, input: NodeId, text: &str) -> Option<LiveAsk> {
        let node = self.node?;
        self.fields.iter().find_map(|f| match &f.editor {
            Some(RowEditor::Fields { fields, .. }) => {
                let index = fields.iter().position(|&x| x == input)?;
                Some(LiveAsk::Set {
                    node,
                    key: f.key.clone(),
                    edit: Edit::Part {
                        index,
                        text: text.to_string(),
                    },
                })
            }
            _ => None,
        })
    }
}

fn editor_kind(editor: &RowEditor) -> Kind {
    match editor {
        RowEditor::Toggle(_) => Kind::Toggle,
        RowEditor::Cycle(..) => Kind::Cycle,
        RowEditor::Fields { fields, .. } => Kind::Fields(fields.len()),
    }
}

fn spawn_field(
    ctx: &mut NodeContext,
    list: NodeId,
    key: &str,
    v: &crate::live::LiveValue,
) -> LiveField {
    let theme = style::theme();
    let row = ctx.spawn_child(list, HBox::new().with_spacing(4.0));
    let label = ctx.spawn_child(
        row,
        Label::new(if v.changed {
            format!("{key} •")
        } else {
            key.to_string()
        })
        .with_color(if v.changed {
            style::palette().accent_fg
        } else {
            theme.text_dim
        })
        .with_min_size(Vec2::new(KEY_W, ROW_H + 2.0)),
    );
    let narrow = if v.changed { 28.0 } else { 0.0 };
    let width = |n: usize| (field_width(n) - narrow / n as f32).max(24.0);
    let (editor, text) = if !v.editable {
        let t = ctx.spawn_child(
            row,
            Label::new(value::format(&v.value))
                .with_color(theme.text_dim)
                .with_min_size(Vec2::new(field_width(1), ROW_H + 2.0)),
        );
        (None, Some(t))
    } else {
        let editor = match kind_of(&v.value, v.hint) {
            Kind::Toggle => RowEditor::Toggle(
                ctx.spawn_child(
                    row,
                    Button::new(toggle_text(&v.value))
                        .flat()
                        .with_selected(v.value.as_bool() == Some(true))
                        .with_min_size(Vec2::new(width(1), ROW_H + 2.0)),
                ),
            ),
            Kind::Cycle => {
                let names = match v.hint {
                    ember_scene::PropertyHint::Enum(names) => names,
                    ember_scene::PropertyHint::None => &[],
                };
                let b = Button::new(cycle_text(&v.value))
                    .with_align(Alignment::Left)
                    .with_min_size(Vec2::new(width(1), ROW_H + 2.0));
                RowEditor::Cycle(ctx.spawn_child(row, b), names)
            }
            Kind::Fields(n) => {
                let swatch = v.value.as_color().map(|c| {
                    ctx.spawn_child(
                        row,
                        Panel::new()
                            .with_background(c)
                            .with_border(1.0, Some(Color::new(1.0, 1.0, 1.0, 0.5)))
                            .with_min_size(Vec2::splat(SWATCH)),
                    )
                });
                let fields = value::components(&v.value)
                    .into_iter()
                    .map(|text| {
                        ctx.spawn_child(
                            row,
                            TextInput::new()
                                .with_text(text)
                                .with_min_size(Vec2::new(width(n), ROW_H + 2.0)),
                        )
                    })
                    .collect();
                RowEditor::Fields { fields, swatch }
            }
        };
        (Some(editor), None)
    };
    let revert = v.changed.then(|| {
        ctx.spawn_child(
            row,
            Button::new("×")
                .flat()
                .with_min_size(Vec2::new(22.0, ROW_H + 2.0)),
        )
    });
    LiveField {
        key: key.to_string(),
        row,
        label,
        editor,
        text,
        revert,
        value: v.value.clone(),
        changed: v.changed,
    }
}

/// Show `f.value` in its widgets, all but the `focused` field.
fn refresh(tree: &mut NodeTree, f: &LiveField, focused: Option<NodeId>) {
    if let Some(t) = f.text {
        set_label(tree, t, value::format(&f.value));
    }
    match &f.editor {
        None => {}
        Some(RowEditor::Toggle(b)) => {
            set_button(tree, *b, toggle_text(&f.value));
            if let Some(b) = node_mut::<Button>(tree, *b) {
                b.set_selected(f.value.as_bool() == Some(true));
            }
        }
        Some(RowEditor::Cycle(b, _)) => set_button(tree, *b, cycle_text(&f.value)),
        Some(RowEditor::Fields { fields, swatch }) => {
            for (&field, text) in fields.iter().zip(value::components(&f.value)) {
                if Some(field) != focused {
                    set_field(tree, field, text);
                }
            }
            if let (Some(s), Some(c)) = (swatch, f.value.as_color())
                && let Some(panel) = node_mut::<Panel>(tree, *s)
            {
                panel.background = Some(c);
            }
        }
    }
}

impl ember_scene::Node for LiveInspector {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let asked =
                node_mut::<LiveInspector>(ctx.tree(), me).and_then(|l| l.on_click(ev.button));
            if let Some(a) = asked {
                ask(ctx, a);
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let asked = node_mut::<LiveInspector>(ctx.tree(), me)
                .and_then(|l| l.on_submit(ev.input, &ev.text));
            if let Some(a) = asked {
                ask(ctx, a);
            }
        });
    }
}

// --- The editor's side ------------------------------------------------

impl LiveView {
    /// The live inspector shows (a game plays and its tree is read).
    pub fn is_on(&self) -> bool {
        self.on
    }
}

impl EditorApp {
    /// Pick mode is on (ADR-106): clicks in the game view pick a node.
    pub fn picking(&self) -> bool {
        self.live.picking && self.play.is_some()
    }

    /// Turn pick mode on or off (the Pick button over the game view).
    pub fn set_picking(&mut self, on: bool) {
        self.live.picking = on && self.play.is_some();
        self.status = if self.live.picking {
            "Pick: click a node in the game to inspect it. Pick again to play with the mouse".into()
        } else if self.play.is_some() {
            "The mouse is the game's again (Cmd or Ctrl+click still picks)".into()
        } else {
            self.status.clone()
        };
    }

    /// `screen` (a window point) is on the game, not on a strip over it.
    pub fn over_game(&self, screen: Vec2) -> bool {
        // The bottom dock sits under the game view, not over it (D7.3).
        self.layout.preview().contains(screen)
    }

    /// Pick the running node under `screen` (a window point) and show
    /// it in the Game tree and the live inspector, as a click in pick
    /// mode does. `fonts` measures text a node draws.
    pub fn pick_live_at(
        &mut self,
        screen: Vec2,
        fonts: &dyn ember_servers::RenderingServer,
    ) -> Option<NodeId> {
        let play = self.play.as_ref()?;
        if !self.over_game(screen) {
            return None;
        }
        let found =
            super::preview::pick_live(play.tree(), self.viewport, &self.layout, screen, fonts);
        match found {
            Some(id) => {
                let name = play.tree().get(id).map(|n| n.name().to_string());
                if let Some(name) = name {
                    self.output
                        .push(OutputLine::Info(format!("Picked {name} in the game")));
                }
                self.ask_live(LiveAsk::Select(id));
            }
            None => self.status = "Nothing to pick there".into(),
        }
        found
    }

    /// Each Play frame, before the game's: a left click on the game in
    /// pick mode, or with Cmd or Ctrl held (the editor's modifier), picks.
    /// `true` when the mouse is the editor's this frame (the game gets no
    /// buttons).
    pub(super) fn pick_frame(
        &mut self,
        input: &ember_input::Input,
        fonts: &dyn ember_servers::RenderingServer,
    ) -> bool {
        use ember_input::Key;
        let held = [
            Key::LeftControl,
            Key::RightControl,
            Key::LeftSuper,
            Key::RightSuper,
        ]
        .iter()
        .any(|&k| input.is_key_down(k));
        let mine = self.picking() || (held && self.over_game(input.mouse_pos));
        if mine && input.mouse_left_pressed {
            self.pick_live_at(input.mouse_pos, fonts);
        }
        mine
    }

    /// Play runs the editor's copy of the open scene (F6, or F5 on the
    /// main scene), not another file.
    fn plays_open_scene(&self) -> bool {
        self.playing_scene.is_none()
    }

    /// The live panels show: the game plays (D4).
    pub fn shows_live(&self) -> bool {
        self.live.on
    }

    /// The running tree, depth first (empty when not playing).
    pub fn live_rows(&self) -> Vec<LiveRow> {
        self.play
            .as_ref()
            .map(|p| crate::live::rows(p, &self.doc, self.plays_open_scene()))
            .unwrap_or_default()
    }

    /// The running node at `path` (`.` for the root, `Player/Gun`).
    pub fn live_find(&self, path: &str) -> Option<NodeId> {
        crate::live::find(self.play.as_ref()?.tree(), path)
    }

    /// Running node `id` with its values now.
    pub fn live_node(&self, id: NodeId) -> Option<LiveNode> {
        let play = self.play.as_ref()?;
        self.live
            .state
            .node(play, &self.doc, self.plays_open_scene(), id)
    }

    /// The running node the live inspector shows.
    pub fn live_selected(&self) -> Option<NodeId> {
        self.live.state.selected
    }

    /// Show running node `id` in the live inspector.
    pub fn select_live(&mut self, id: Option<NodeId>) {
        self.live.state.selected = id;
        self.live.selected_doc = id.and_then(|id| self.live_node(id)?.origin.ok());
        self.live.dirty = true;
    }

    /// The changes made while playing, not kept yet.
    pub fn live_changes(&self) -> &[LiveChange] {
        &self.live.state.changes
    }

    /// Set `key` (a property, or the script's export) of running node
    /// `id` to `value`. Returns the value stored.
    pub fn set_live(&mut self, id: NodeId, key: &str, value: &Variant) -> Result<Variant, String> {
        let from_doc = self.plays_open_scene();
        let play = self.play.as_mut().ok_or("the game is not playing")?;
        let r = self
            .live
            .state
            .set(play, &self.doc, from_doc, id, key, value);
        self.live.dirty = true;
        r
    }

    /// [`set_live`](Self::set_live) from text, read as the value's kind.
    pub fn set_live_text(&mut self, id: NodeId, key: &str, text: &str) -> Result<Variant, String> {
        let from_doc = self.plays_open_scene();
        let play = self.play.as_mut().ok_or("the game is not playing")?;
        let r = self
            .live
            .state
            .set_text(play, &self.doc, from_doc, id, key, text);
        self.live.dirty = true;
        r
    }

    /// Put `key` of `id` back as it was before it was changed.
    pub fn revert_live(&mut self, id: NodeId, key: &str) -> Result<(), String> {
        let play = self.play.as_mut().ok_or("the game is not playing")?;
        let r = self.live.state.revert(play, id, key);
        self.live.dirty = true;
        r
    }

    /// Write the changes of running node `node` (`None`: every change)
    /// into the open scene, as one undo step (Keep, Keep all).
    pub fn keep(&mut self, node: Option<NodeId>) -> KeepReport {
        let report = self.live.state.keep(&mut self.doc, node);
        if !report.kept.is_empty() {
            self.outline_stale = true;
            self.inspector_stale = true;
        }
        self.status = report.summary();
        self.live.dirty = true;
        report
    }

    /// The live inspector has a value field in focus: its keys are not
    /// the game's.
    pub(super) fn live_focused(&self, tree: &mut NodeTree) -> bool {
        let (Some(panels), Some(panel)) = (self.panels, self.live.panel) else {
            return false;
        };
        if !self.live.on {
            return false;
        }
        let focused = node_mut::<UiRoot>(tree, panels.ui_root).and_then(|r| r.focused());
        focused.is_some_and(|f| {
            node_mut::<LiveInspector>(tree, panel).is_some_and(|l| l.owns_field(f))
        })
    }

    /// Each Play frame: carry out what the Game tree and the live
    /// inspector asked, and count down to the next readings.
    pub(super) fn live_frame(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.live.values_in -= dt;
        self.live.tree_in -= dt;
        for a in std::mem::take(&mut self.live.asks) {
            self.ask_live(a);
        }
        if std::mem::take(&mut self.live.blur)
            && let Some(p) = self.panels
            && let Some(root) = node_mut::<UiRoot>(ctx.tree(), p.ui_root)
        {
            root.request_focus(None);
        }
    }

    /// Do what the Game tree or the live inspector asks, as a click or
    /// Enter there does (a tool may send the same).
    pub fn ask_live(&mut self, ask: LiveAsk) {
        match ask {
            LiveAsk::Select(id) => {
                self.select_live(Some(id));
                let name = self
                    .play
                    .as_ref()
                    .and_then(|p| p.tree().get(id))
                    .map(|n| n.name().to_string())
                    .unwrap_or_default();
                self.status =
                    format!("{name} as it runs: change a value, Keep writes it into the scene");
            }
            LiveAsk::Set { node, key, edit } => {
                let typed = matches!(edit, Edit::Part { .. });
                let r = match edit {
                    Edit::Set(v) => self.set_live(node, &key, &v),
                    Edit::Part { index, text } => {
                        let from_doc = self.plays_open_scene();
                        match self.play.as_mut() {
                            Some(play) => self
                                .live
                                .state
                                .set_part(play, &self.doc, from_doc, node, &key, index, &text),
                            None => Err("the game is not playing".into()),
                        }
                    }
                };
                self.live.dirty = true;
                self.status = match r {
                    Ok(v) => {
                        let kept = match self.live_node(node).map(|n| n.origin) {
                            Some(Err(why)) => format!(" ({})", why.reason()),
                            _ => " — Keep writes it into the scene".to_string(),
                        };
                        format!("{key} = {} in the game{kept}", value::format(&v))
                    }
                    Err(e) => e,
                };
                // Enter set it: the keys go back to the game.
                self.live.blur |= typed;
            }
            LiveAsk::Revert { node, key } => {
                self.status = match self.revert_live(node, &key) {
                    Ok(()) => format!("{key} is back as it was"),
                    Err(e) => e,
                };
            }
            LiveAsk::Keep(node) => {
                self.keep(node);
            }
        }
    }

    /// After the panels are synced: show the live panels while playing
    /// (the Game tree and the live inspector) and the scene's when not;
    /// read the running game again when it is time.
    pub(super) fn sync_live(&mut self, ctx: &mut NodeContext) {
        let Some(p) = self.panels else { return };
        let Some(panel) = self.live.panel else { return };
        let serial = self.play.as_ref().map(|p| p.serial());
        let want = serial.is_some();
        // Stop, or a new Play: what was not kept is gone.
        if (!want && self.live.on) || serial.is_some_and(|s| s != self.live.session) {
            let unkept = self.live.state.changes.len();
            if unkept > 0 {
                let what = if unkept == 1 {
                    "1 change made while playing was".to_string()
                } else {
                    format!("{unkept} changes made while playing were")
                };
                self.output.push(OutputLine::Info(format!(
                    "{what} not kept (Keep writes one into the scene)"
                )));
            }
            if !want && let Some(d) = self.live.selected_doc.filter(|&d| self.doc.is_live(d)) {
                self.select(Some(d));
            }
            let session = serial.unwrap_or(0);
            self.live.state = Live::default();
            self.live.session = session;
            self.live.selected_doc = None;
            self.live.picking = false;
            self.live.shape.clear();
            self.live.dirty = true;
        }
        if want != self.live.on {
            self.live.on = want;
            let (doc, selected) = (&self.doc, self.selected);
            with_panel::<Outline>(ctx, p.outline, |o, ctx| {
                o.set_live(ctx.tree(), want);
                if !want {
                    o.rebuild(ctx, doc, selected);
                }
            });
            let tree = ctx.tree();
            if let Some(i) = node_mut::<Inspector>(tree, p.inspector).map(|i| i.panel) {
                set_visible(tree, i, !want);
            }
            if let Some(l) = node_mut::<LiveInspector>(tree, panel).map(|l| l.panel) {
                set_visible(tree, l, want);
            }
            // Playing the open scene: show the selection as it runs.
            if want && self.live.state.selected.is_none() {
                let path = self.selected.map(|id| self.node_path(id));
                let found = path.and_then(|path| self.live_find(&path));
                let maps = found
                    .and_then(|f| self.live_node(f))
                    .is_some_and(|n| n.origin.is_ok());
                if maps {
                    self.live.state.selected = found;
                }
            }
        }
        if !want {
            return;
        }
        let layout = self.layout;
        if let Some(l) = node_mut::<LiveInspector>(ctx.tree(), panel).cloned() {
            l.place(ctx.tree(), &layout);
        }
        let dirty = std::mem::take(&mut self.live.dirty);
        if dirty || self.live.tree_in <= 0.0 {
            self.live.tree_in = TREE_EVERY;
            self.refresh_live_tree(ctx);
        }
        if dirty || self.live.values_in <= 0.0 {
            self.live.values_in = LIVE_EVERY;
            self.refresh_live_node(ctx);
        }
    }

    fn refresh_live_tree(&mut self, ctx: &mut NodeContext) {
        let Some(p) = self.panels else { return };
        let rows = self.live_rows();
        let more = rows.len().saturating_sub(MAX_LIVE_ROWS);
        let rows = &rows[..rows.len().min(MAX_LIVE_ROWS)];
        let shape: Vec<(NodeId, usize)> = rows.iter().map(|r| (r.id, r.depth)).collect();
        let selected = self.live.state.selected;
        let rebuild = shape != self.live.shape;
        with_panel::<Outline>(ctx, p.outline, |o, ctx| {
            if rebuild {
                o.show_live(ctx, rows, selected, more);
            } else {
                o.refresh_live(ctx.tree(), rows, selected);
            }
        });
        self.live.shape = shape;
    }

    fn refresh_live_node(&mut self, ctx: &mut NodeContext) {
        let (Some(p), Some(panel)) = (self.panels, self.live.panel) else {
            return;
        };
        let selected = self.live.state.selected;
        let node = selected.and_then(|id| self.live_node(id));
        if let Some(n) = &node {
            self.live.selected_doc = n.origin.ok();
        }
        let changes = &self.live.state.changes;
        let summary = KeepSummary {
            node: selected.map_or(0, |id| changes.iter().filter(|c| c.node == id).count()),
            keepable: node.as_ref().is_some_and(|n| n.origin.is_ok()),
            all: changes.len(),
            gone: selected.is_some() && node.is_none(),
        };
        let focused = node_mut::<UiRoot>(ctx.tree(), p.ui_root).and_then(|r| r.focused());
        with_panel::<LiveInspector>(ctx, panel, |l, ctx| {
            l.show(ctx, node.as_ref(), &summary, focused)
        });
    }
}
