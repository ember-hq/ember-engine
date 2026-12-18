//! Dev aid (`EMBER_EDITOR_PARTS=<file.json>`): where each piece of the
//! editor's UI sits, written as JSON while the editor runs, so a script
//! can cut a screenshot into its parts (`scripts/ui-shots.py`).
//!
//! The rects are in window points, `[x, y, w, h]`; a screenshot on a
//! Retina screen is twice that in pixels.

use super::prop_row::rect_of;
use super::{EditorApp, Panels};
use ember_core::math::Rect;
use ember_scene::{NodeId, NodeTree};

/// The control and every node above it are visible. A node out of the
/// tree for the moment (the editor itself, while it runs) counts as
/// visible.
fn shown(tree: &NodeTree, id: NodeId) -> bool {
    let mut at = Some(id);
    while let Some(id) = at {
        if !tree.get(id).is_none_or(|n| n.visible()) {
            return false;
        }
        at = tree.parent(id);
    }
    true
}

/// The rect of a shown control with some size.
fn shown_rect(tree: &NodeTree, id: NodeId) -> Option<Rect> {
    rect_of(tree, id).filter(|r| r.w > 0.0 && r.h > 0.0 && shown(tree, id))
}

impl EditorApp {
    /// The UI's pieces on screen now, by name: the bars, the docks, the
    /// scene view, the floating bars, and the dialog open, if any.
    pub fn ui_parts(&self, tree: &NodeTree) -> Vec<(&'static str, Rect)> {
        let l = &self.layout;
        let sized = |r: Rect| (r.w > 0.0 && r.h > 0.0).then_some(r);
        let mut parts: Vec<(&'static str, Option<Rect>)> = vec![
            ("top-bar", sized(l.top_bar())),
            ("status-bar", sized(l.status())),
            ("left-dock", sized(l.outline())),
            ("right-dock", sized(l.inspector())),
            ("scene-view", sized(l.viewport())),
            ("bottom-dock", sized(l.bottom_dock())),
            ("bottom-strip", sized(l.bottom_strip())),
        ];
        if let Some(p) = self.panels {
            parts.extend(self.floating_parts(tree, p));
        }
        parts
            .into_iter()
            .filter_map(|(name, r)| r.map(|r| (name, r)))
            .collect()
    }

    fn floating_parts(&self, tree: &NodeTree, p: Panels) -> Vec<(&'static str, Option<Rect>)> {
        let get = |id: NodeId| tree.get(id).map(|n| n.as_any());
        let zoom = get(p.zoom)
            .and_then(|n| n.downcast_ref::<super::zoom_bar::ZoomBar>())
            .and_then(|z| shown_rect(tree, z.panel));
        let tools = get(p.tools)
            .and_then(|n| n.downcast_ref::<super::tool_strip::ToolStrip>())
            .and_then(|t| shown_rect(tree, t.panel));
        let cards = [
            get(p.settings)
                .and_then(|n| n.downcast_ref::<super::settings_panel::SettingsPanel>())
                .map(|s| s.shell.card),
            get(p.editor_settings)
                .and_then(|n| n.downcast_ref::<super::editor_settings::EditorSettingsPanel>())
                .map(|s| s.shell.card),
            get(p.add_node)
                .and_then(|n| n.downcast_ref::<super::add_node::AddNodeDialog>())
                .map(|d| d.card),
            get(p.alert)
                .and_then(|n| n.downcast_ref::<super::alert::UnsavedAlert>())
                .map(|a| a.alert.card),
        ];
        let dialog = cards
            .into_iter()
            .flatten()
            .find_map(|c| shown_rect(tree, c));
        vec![
            ("zoom-bar", zoom),
            ("tool-strip", tools),
            ("dialog", dialog),
        ]
    }

    /// The parts as JSON: `{"window": [w, h], "parts": {"name": [x, y, w, h]}}`.
    pub fn ui_parts_json(&self, tree: &NodeTree) -> String {
        let parts: serde_json::Map<String, serde_json::Value> = self
            .ui_parts(tree)
            .into_iter()
            .map(|(name, r)| (name.to_string(), serde_json::json!([r.x, r.y, r.w, r.h])))
            .collect();
        serde_json::json!({
            "window": [self.layout.window.x, self.layout.window.y],
            "parts": parts,
        })
        .to_string()
    }

    /// With `EMBER_EDITOR_PARTS` set: write the parts when they change.
    pub(super) fn write_dev_parts(&mut self, tree: &NodeTree) {
        let Some(path) = self.dev_parts.as_ref() else {
            return;
        };
        let json = self.ui_parts_json(tree);
        if self.dev_parts_written.as_deref() != Some(json.as_str()) {
            let _ = std::fs::write(path, &json);
            self.dev_parts_written = Some(json);
        }
    }
}
