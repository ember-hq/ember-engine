//! The outline: a button per scene node (rebuilt after structural
//! edits) and Up / Down / In / Out buttons that move the selection
//! (`Document::shift`, one undoable `Reparent` each).

use super::{
    CommandRequested, EditorCommand, EditorLayout, NodeSelected, add, node_mut, pin_panel, place,
    set_button,
};
use crate::{Document, Shift};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

const MOVES_H: f32 = 30.0;

#[derive(Node, Clone, Debug)]
#[class_name = "EditorOutline"]
pub struct Outline {
    pub name: String,
    pub panel: NodeId,
    pub scroll: NodeId,
    /// The button list, rebuilt after structural edits.
    pub list: NodeId,
    /// `(button, scene node)` per row, in outline order.
    pub rows: Vec<(NodeId, NodeId)>,
    /// `(button, move)`: Up, Down, In, Out.
    pub moves: Vec<(NodeId, Shift)>,
}

impl Outline {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let panel = add(tree, ui_root, Panel::new().with_padding(Margins::all(6.0)));
        let bar = add(tree, panel, HBox::new().with_spacing(4.0));
        let moves = [
            ("Up", Shift::Up),
            ("Down", Shift::Down),
            ("In", Shift::In),
            ("Out", Shift::Out),
        ]
        .into_iter()
        .map(|(text, shift)| (add(tree, bar, Button::new(text)), shift))
        .collect();
        let scroll = add(
            tree,
            panel,
            ScrollContainer::new().with_offset(Vec2::new(0.0, MOVES_H)),
        );
        let list = add(tree, scroll, VBox::new().with_spacing(2.0));
        let outline = Self {
            name: "Outline".into(),
            panel,
            scroll,
            list,
            rows: Vec::new(),
            moves,
        };
        outline.place(tree, layout);
        outline
    }

    /// Fit the panel and its list to `layout`.
    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        let r = layout.outline();
        pin_panel(tree, self.panel, r, layout.window);
        let list = (Vec2::new(r.w, r.h) - Vec2::new(12.0, MOVES_H + 12.0)).max(Vec2::ZERO);
        place::<ScrollContainer>(tree, self.scroll, Vec2::new(0.0, MOVES_H), list);
    }

    fn text(doc: &Document, selected: Option<NodeId>, node: NodeId, depth: usize) -> String {
        let mark = if selected == Some(node) { "> " } else { "  " };
        let name = doc.tree().get(node).map_or("?", |n| n.name());
        format!("{mark}{}{name}", "    ".repeat(depth))
    }

    /// Replace the buttons with one per live node.
    pub fn rebuild(&mut self, ctx: &mut NodeContext, doc: &Document, selected: Option<NodeId>) {
        for &(button, _) in &self.rows {
            ctx.despawn(button);
        }
        self.rows = doc
            .outline()
            .iter()
            .map(|row| {
                let text = Self::text(doc, selected, row.id, row.depth);
                let b = ctx.spawn_child(self.list, Button::new(text).with_align(Alignment::Left));
                (b, row.id)
            })
            .collect();
    }

    /// Update the selection marker (and names) in place.
    pub fn refresh(&self, tree: &mut NodeTree, doc: &Document, selected: Option<NodeId>) {
        for (&(button, node), row) in self.rows.iter().zip(doc.outline()) {
            set_button(tree, button, Self::text(doc, selected, node, row.depth));
        }
    }
}

impl ember_scene::Node for Outline {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(outline) = node_mut::<Outline>(ctx.tree(), me) else {
                return;
            };
            if let Some(&(_, node)) = outline.rows.iter().find(|(b, _)| *b == ev.button) {
                ctx.emit(NodeSelected { sender: me, node });
            } else if let Some(&(_, shift)) = outline.moves.iter().find(|(b, _)| *b == ev.button) {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::Shift(shift),
                });
            }
        });
    }
}
