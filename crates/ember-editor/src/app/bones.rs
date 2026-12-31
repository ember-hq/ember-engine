//! Bones in the editor (ADR-156): drawing a new one from another's tip,
//! and the rest pose.

use super::preview::preview_camera;
use super::{EditorApp, command_held, gizmo, style};
use ember_core::Variant;
use ember_input::{Input, Key};
use ember_scene::{
    Bone2D, DrawContext, Mesh2D, NodeId, Reach2D, Skeleton2D, SkinFile, skeleton_of,
};
use ember_servers::Camera2d;
use glam::Vec2;

/// How near the pointer a corner is painted, in window pixels.
const BRUSH: f32 = 28.0;
/// How much a frame of painting gives at the brush's middle.
const DAB: f32 = 0.08;

/// Painting the weights of a mesh.
pub(super) struct MeshPaint {
    mesh: NodeId,
    /// The bone being given or taken, by path from the skeleton.
    bone: String,
    undo: Vec<ember_scene::MeshFile>,
    redo: Vec<ember_scene::MeshFile>,
    /// The mesh as the stroke under way found it.
    before: Option<ember_scene::MeshFile>,
    /// The corner being moved, and where the pointer was.
    moving: Option<(usize, Vec2)>,
    pointer: Vec2,
}

impl EditorApp {
    /// Turn the selected `Sprite` into a mesh, or remake a mesh.
    pub(super) fn make_mesh(&mut self) {
        let Some(id) = self.selected else {
            self.status = "Select a picture under a skeleton first".into();
            return;
        };
        self.mesh_paint = None;
        match self.doc.make_mesh(id, 0.0) {
            Ok((mesh, corners)) => {
                // A sprite became another node: the tree's rows too.
                self.changed();
                self.select(Some(mesh));
                self.status = format!("Mesh made ({corners} corners)");
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Start or stop painting the selected mesh.
    pub(super) fn toggle_paint(&mut self) {
        if self.mesh_paint.take().is_some() {
            self.status = "Stopped painting".into();
            return;
        }
        let Some(mesh) = self.selected else {
            self.status = "Select a mesh first".into();
            return;
        };
        match self.doc.read_mesh(mesh) {
            Ok((_, data)) => {
                let bone = data.bones.first().cloned().unwrap_or_default();
                self.paint_status(&bone);
                self.mesh_paint = Some(MeshPaint {
                    mesh,
                    bone,
                    undo: Vec::new(),
                    redo: Vec::new(),
                    before: None,
                    moving: None,
                    pointer: Vec2::ZERO,
                });
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn paint_status(&mut self, bone: &str) {
        self.status = format!(
            "Painting {bone}: drag gives, Shift takes, Tab next bone, Ctrl+drag moves a corner, Esc done"
        );
    }

    /// The bones of the painted mesh's skeleton, by path.
    fn paint_bones(&self, mesh: NodeId) -> Vec<(NodeId, String)> {
        match skeleton_of(self.doc.tree(), mesh) {
            Some(skeleton) => self.doc.bone_paths(skeleton),
            None => Vec::new(),
        }
    }

    /// The pointer and keys while painting. `false`: not painting.
    pub(super) fn paint_input(&mut self, input: &Input, inside: bool, escape: bool) -> bool {
        let Some(mut paint) = self.mesh_paint.take() else {
            return false;
        };
        // Another node picked, or Escape: painting is over.
        if self.selected != Some(paint.mesh) || escape {
            self.status = "Stopped painting".into();
            return escape;
        }
        paint.pointer = input.mouse_pos;
        let camera = preview_camera(self.viewport, &self.layout);
        let bones = self.paint_bones(paint.mesh);
        if input.is_key_pressed(Key::Tab) && !bones.is_empty() {
            let at = bones.iter().position(|b| b.1 == paint.bone);
            paint.bone = bones[at.map_or(0, |i| (i + 1) % bones.len())].1.clone();
            let bone = paint.bone.clone();
            self.paint_status(&bone);
        }
        let alt = input.is_key_down(Key::LeftAlt) || input.is_key_down(Key::RightAlt);
        let data = self
            .doc
            .tree()
            .get_as::<Mesh2D>(paint.mesh)
            .and_then(|m| Some((m.data()?.clone(), m.corners())));
        let Some((mut data, corners)) = data else {
            self.mesh_paint = Some(paint);
            return true;
        };
        let to_scene = self.doc.tree().global_transform(paint.mesh);
        let screen: Vec<Vec2> = corners
            .iter()
            .map(|&p| camera.world_to_screen(to_scene.transform_point2(p)))
            .collect();
        let at = input.mouse_pos;
        if input.mouse_left_pressed && inside {
            if alt {
                let picked = gizmo::bone_at(&self.doc, &camera, at);
                if let Some(b) = bones.iter().find(|b| Some(b.0) == picked) {
                    paint.bone = b.1.clone();
                    let bone = paint.bone.clone();
                    self.paint_status(&bone);
                }
                self.mesh_paint = Some(paint);
                return true;
            }
            paint.before = Some(data.clone());
            if command_held(input) {
                let near = screen
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i, p.distance(at)))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                paint.moving = near.filter(|n| n.1 <= gizmo::GRAB).map(|n| (n.0, at));
            }
        }
        if input.mouse_left_down && paint.before.is_some() {
            if let Some((corner, last)) = paint.moving {
                // What the pointer moved, in the node's space.
                let back = to_scene.inverse();
                let world = |p| camera.screen_to_world(p);
                let moved = back.transform_vector2(world(at) - world(last));
                data.vertices[corner].0 += moved.x;
                data.vertices[corner].1 += moved.y;
                paint.moving = Some((corner, at));
                self.doc.show_mesh(paint.mesh, data);
            } else if !command_held(input) {
                let take = input.is_key_down(Key::LeftShift) || input.is_key_down(Key::RightShift);
                let amount = if take { -DAB } else { DAB };
                let index = match data.bones.iter().position(|b| *b == paint.bone) {
                    Some(i) => i,
                    None => {
                        data.bones.push(paint.bone.clone());
                        data.bones.len() - 1
                    }
                };
                for (i, p) in screen.iter().enumerate() {
                    let d = p.distance(at);
                    if d < BRUSH {
                        data.paint(i, index as u16, amount * (1.0 - d / BRUSH));
                    }
                }
                self.doc.show_mesh(paint.mesh, data);
            }
        } else if let Some(before) = paint.before.take() {
            paint.moving = None;
            if before != data {
                match self.write_paint(paint.mesh, data) {
                    Ok(()) => {
                        paint.undo.push(before);
                        paint.redo.clear();
                    }
                    Err(e) => self.status = e,
                }
            }
        }
        self.mesh_paint = Some(paint);
        true
    }

    fn write_paint(&mut self, mesh: NodeId, data: ember_scene::MeshFile) -> Result<(), String> {
        let (file, _) = self.doc.read_mesh(mesh).map_err(|e| e.to_string())?;
        let written = self.doc.write_mesh(mesh, &file, data);
        written.map(|_| ()).map_err(|e| e.to_string())
    }

    /// Undo or redo a stroke. `false`: not painting.
    pub(super) fn paint_undo(&mut self, redo: bool) -> bool {
        let Some(mut paint) = self.mesh_paint.take() else {
            return false;
        };
        let taken = match redo {
            true => paint.redo.pop(),
            false => paint.undo.pop(),
        };
        match taken {
            Some(data) => {
                let now = self.doc.read_mesh(paint.mesh).ok().map(|m| m.1);
                match self.write_paint(paint.mesh, data) {
                    Ok(()) => {
                        let kept = match redo {
                            true => &mut paint.undo,
                            false => &mut paint.redo,
                        };
                        kept.extend(now);
                        self.status = if redo { "Redone" } else { "Undone" }.into();
                    }
                    Err(e) => self.status = e,
                }
            }
            None => self.status = "No stroke to take back".into(),
        }
        self.mesh_paint = Some(paint);
        true
    }

    /// The mesh's triangles and corners, marked by the painted bone's
    /// hold. `false`: not painting.
    pub(super) fn draw_paint(&self, ctx: &mut DrawContext) -> bool {
        let Some(paint) = &self.mesh_paint else {
            return false;
        };
        let tree = self.doc.tree();
        let Some(mesh) = tree.get_as::<Mesh2D>(paint.mesh) else {
            return false;
        };
        let Some(data) = mesh.data() else {
            return false;
        };
        let camera = preview_camera(self.viewport, &self.layout);
        let to_scene = tree.global_transform(paint.mesh);
        let screen = |p: Vec2| camera.world_to_screen(to_scene.transform_point2(p));
        let corners: Vec<Vec2> = mesh.corners().into_iter().map(screen).collect();
        let index = data.bones.iter().position(|b| *b == paint.bone);
        let p = style::palette();
        let bones = self.paint_bones(paint.mesh);
        let r = ctx.render();
        r.push_clip_rect(self.layout.preview());
        for t in &data.triangles {
            let [a, b, c] = t.map(|i| corners[usize::from(i)]);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                r.draw_line(from, to, 1.0, p.accent_alpha(0.3));
            }
        }
        for (i, &at) in corners.iter().enumerate() {
            let held = index.map_or(0.0, |b| data.weight(i, b as u16));
            r.draw_circle(at, 4.0, p.scene_view);
            r.draw_circle(at, 1.0 + 3.0 * held, p.accent);
            r.draw_circle_outline(at, 4.0, 1.0, p.accent_alpha(0.4 + 0.6 * held));
        }
        if let Some((bone, _)) = bones.iter().find(|b| b.1 == paint.bone)
            && let Some((joint, tip)) = gizmo::bone_segment(&self.doc, *bone, &camera)
        {
            r.draw_line(joint, tip, 3.0, p.gizmo_shape);
            r.draw_circle(joint, 4.0, p.gizmo_shape);
        }
        r.draw_circle_outline(paint.pointer, BRUSH, 1.0, p.accent_alpha(0.7));
        r.pop_clip_rect();
        true
    }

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
        // The meshes follow the bones as they are shown.
        for &id in &ids {
            self.doc.pose_mesh(id);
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
