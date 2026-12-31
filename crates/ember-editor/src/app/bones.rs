//! Bones in the editor (ADR-156): drawing a new one from another's tip,
//! and the rest pose.

use super::{EditorApp, gizmo};
use ember_core::Variant;
use ember_scene::{Bone2D, NodeId, Reach2D, Skeleton2D, SkinFile};
use ember_servers::Camera2d;
use glam::Vec2;

impl EditorApp {
    /// A new bone at `parent`'s tip, its own tip following the pointer.
    pub(super) fn start_bone(&mut self, parent: NodeId, camera: &Camera2d, at: Vec2) {
        let Some(tip) = self.doc.tree().get_as::<Bone2D>(parent).map(Bone2D::tip) else {
            return;
        };
        let mark = self.doc.history_mark();
        let made = self.doc.add_node(parent, "Bone2D").and_then(|bone| {
            self.doc
                .set_property(bone, "position", &Variant::Vec2(tip))?;
            Ok(bone)
        });
        match made {
            Ok(bone) => {
                self.select(Some(bone));
                self.bone_mark = Some(mark);
                let (tip_handle, mode) = (gizmo::Handle::BoneTip, self.mode);
                let drag = gizmo::Drag::new(&self.doc, tip_handle, mode, &[bone], camera, at);
                self.gizmo_drag = Some(drag);
            }
            Err(e) => {
                let _ = self.doc.rollback_to(mark);
                self.status = e.to_string();
            }
        }
    }

    /// Show the skins the skeletons wear and where the reaches put their
    /// bones, without touching what the scene holds. Springs hold still.
    pub(super) fn bones_preview(&mut self) {
        // It would write over what is being changed.
        if self.recording_change() {
            return;
        }
        let ids: Vec<NodeId> = self.doc.node_ids().to_vec();
        for &id in &ids {
            let Some(skeleton) = self.doc.tree().get_as::<Skeleton2D>(id) else {
                continue;
            };
            let Some(assets) = self.doc.resource_assets() else {
                break;
            };
            if skeleton.skins.is_empty() || skeleton.skin.is_empty() {
                continue;
            }
            // The game says what is wrong with a skin; the view shows none.
            let Ok(file) = assets.load::<SkinFile>(&skeleton.skins) else {
                continue;
            };
            let (values, _) = file.get().values(self.doc.tree(), id, &skeleton.skin);
            self.doc.preview_more(&values);
        }
        for &id in &ids {
            let Some(turns) = Reach2D::solve(self.doc.tree(), id) else {
                continue;
            };
            let values: Vec<_> = turns
                .into_iter()
                .map(|(bone, turn)| (bone, "rotation".into(), Variant::Float(turn.into())))
                .collect();
            self.doc.preview_more(&values);
        }
    }

    /// Save the selected skeleton's pictures under the name in `skin`.
    pub(super) fn save_skin(&mut self) {
        let Some(id) = self.selected else {
            self.status = "Select a skeleton first".into();
            return;
        };
        self.inspector_stale = true;
        self.status = match self.doc.save_skin(id, "") {
            Ok(n) => format!("Skin saved ({n} parts)"),
            Err(e) => e.to_string(),
        };
    }

    /// Keep or go back to the rest pose of the selected node's bones.
    pub(super) fn rest_pose(&mut self, keep: bool) {
        let Some(id) = self.selected else {
            self.status = "Select a skeleton or a bone first".into();
            return;
        };
        // The recording would key the rest pose itself.
        if keep && self.timeline.recording {
            self.status = "Stop recording before setting the rest pose".into();
            return;
        }
        let done = match keep {
            true => self.doc.keep_rest(id),
            false => self.doc.reset_pose(id),
        };
        self.inspector_stale = true;
        self.status = match done {
            Ok(0) if keep => "No bones there".into(),
            Ok(0) => "No rest pose there: set one first".into(),
            Ok(n) if keep => format!("Rest pose set on {n} bones (Ctrl+Z to undo)"),
            Ok(n) => format!("{n} bones back at rest (Ctrl+Z to undo)"),
            Err(e) => e.to_string(),
        };
    }

    /// The pointer let go: keep the bone as one step, its pose as its
    /// rest, or drop it when it was never dragged out.
    pub(super) fn finish_bone(&mut self, mark: usize, dragged: bool) {
        self.doc.end_gesture();
        self.inspector_stale = true;
        if !dragged {
            let _ = self.doc.rollback_to(mark);
            self.select(None);
            return;
        }
        if let Some(bone) = self.selected {
            let _ = self.doc.keep_rest(bone);
        }
        self.doc.group_since(mark);
        self.status = "New bone (Ctrl+Z to undo)".into();
    }
}
