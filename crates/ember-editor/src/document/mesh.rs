//! Meshes (ADR-156): making one from a picture, with weights from the
//! bones, and changing its corners and weights.

use super::{Document, EditorError};
use ember_core::Variant;
use ember_scene::{Bone2D, Mesh2D, MeshFile, NodeId, skeleton_of, to_skeleton};
use glam::Vec2;

fn failed(why: impl Into<String>) -> EditorError {
    EditorError::Io(why.into())
}

/// The paths of the bones under `skeleton`, from it.
fn paths_of_bones(doc: &Document, skeleton: NodeId) -> Vec<(NodeId, String)> {
    let mut out = Vec::new();
    let mut left: Vec<(NodeId, String)> = vec![(skeleton, String::new())];
    while let Some((id, path)) = left.pop() {
        if doc.tree.get_as::<Bone2D>(id).is_some() {
            out.push((id, path.clone()));
        }
        for &child in doc.tree.children(id).iter().rev() {
            let name = doc.tree.get(child).map_or("", |n| n.name());
            let below = match path.is_empty() {
                true => name.to_string(),
                false => format!("{path}/{name}"),
            };
            left.push((child, below));
        }
    }
    out
}

impl Document {
    /// The bones under `skeleton`, with their paths from it.
    pub(crate) fn bone_paths(&self, skeleton: NodeId) -> Vec<(NodeId, String)> {
        paths_of_bones(self, skeleton)
    }

    /// Show `mesh` on the node `id` without writing it (a stroke under
    /// way).
    pub(crate) fn show_mesh(&mut self, id: NodeId, mesh: MeshFile) {
        if let Some(node) = self.tree.get_as_mut::<Mesh2D>(id) {
            node.set_data(mesh);
        }
    }

    /// Make the mesh of `id`: a `Mesh2D`, or a `Sprite` that becomes one,
    /// under a skeleton. The triangles are `spacing` pixels wide (0: chosen
    /// from the picture's size) and follow the bones that lie over the
    /// picture. The node, and how many corners.
    pub fn make_mesh(&mut self, id: NodeId, spacing: f32) -> Result<(NodeId, usize), EditorError> {
        self.end_preview();
        let mark = self.history_mark();
        let done = self.make_mesh_steps(id, spacing);
        match done {
            Ok(done) => {
                self.group_since(mark);
                Ok(done)
            }
            Err(e) => {
                self.rollback_to(mark)?;
                Err(e)
            }
        }
    }

    fn make_mesh_steps(
        &mut self,
        id: NodeId,
        spacing: f32,
    ) -> Result<(NodeId, usize), EditorError> {
        let skeleton =
            skeleton_of(&self.tree, id).ok_or_else(|| failed("a mesh goes under a Skeleton2D"))?;
        let id = match self.tree.get_as::<Mesh2D>(id) {
            Some(_) => id,
            None => self.mesh_of_sprite(id)?,
        };
        let text = |key: &str| match self.tree.get(id).and_then(|n| n.get_property(key)) {
            Some(Variant::String(s)) => s,
            _ => String::new(),
        };
        let (texture, mut file) = (text("texture"), text("mesh"));
        if texture.is_empty() {
            return Err(failed("give it a picture first: set `texture`"));
        }
        let assets = self
            .resource_assets()
            .ok_or_else(|| failed("this scene has no project folder"))?;
        let picture = assets.image(&texture).map_err(|e| failed(e.to_string()))?;
        let root = assets.root().to_path_buf();
        let size = Vec2::new(picture.width() as f32, picture.height() as f32);
        let spacing = match spacing > 0.0 {
            true => spacing,
            false => (size.max_element() / 16.0).clamp(4.0, 32.0),
        };
        let mut mesh = MeshFile::from_picture(&picture, spacing).map_err(failed)?;

        // The bones bend from their rest pose: keep one where there is none.
        let bones = self.bone_paths(skeleton);
        if bones.is_empty() {
            return Err(failed("that skeleton has no bone"));
        }
        for (bone, _) in &bones {
            let kept = self.tree.get_as::<Bone2D>(*bone).and_then(Bone2D::rest);
            if kept.is_none() {
                self.keep_rest_of(*bone)?;
            }
        }
        let centered = self.tree.get_as::<Mesh2D>(id).is_none_or(|m| m.centered);
        let middle = if centered { size / 2.0 } else { Vec2::ZERO };
        let bind = to_skeleton(&self.tree, skeleton, id, true);
        let corners: Vec<Vec2> = mesh
            .vertices
            .iter()
            .map(|&v| bind.transform_point2(Vec2::from(v) - middle))
            .collect();
        let segments: Vec<(String, Vec2, Vec2)> = bones
            .iter()
            .filter_map(|(bone, path)| {
                let tip = self.tree.get_as::<Bone2D>(*bone)?.tip();
                let space = to_skeleton(&self.tree, skeleton, *bone, true);
                Some((
                    path.clone(),
                    space.transform_point2(Vec2::ZERO),
                    space.transform_point2(tip),
                ))
            })
            .collect();
        // Those that lie over the picture; else the nearest one.
        let into = bind.inverse();
        let solid = |p: Vec2| {
            let at = into.transform_point2(p) + middle;
            at.cmpge(Vec2::ZERO).all()
                && at.cmplt(size).all()
                && picture.as_bytes()
                    [((at.y as u32 * picture.width() + at.x as u32) * 4 + 3) as usize]
                    > 8
        };
        let mut over: Vec<(String, Vec2, Vec2)> = segments
            .iter()
            .filter(|(_, a, b)| [0.25, 0.5, 0.75].iter().any(|&t| solid(a.lerp(*b, t))))
            .cloned()
            .collect();
        if over.is_empty() {
            let centre = bind.transform_point2(size / 2.0 - middle);
            let far = |s: &(String, Vec2, Vec2)| centre.distance_squared(s.1.lerp(s.2, 0.5));
            over.extend(
                segments
                    .iter()
                    .min_by(|a, b| far(a).total_cmp(&far(b)))
                    .cloned(),
            );
        }
        mesh.weigh(&over, &corners);

        if file.is_empty() {
            let name = |n: NodeId| self.tree.get(n).map_or("", |n| n.name()).to_lowercase();
            let base = format!("{}_{}", name(skeleton), name(id));
            file = format!("{base}.emesh");
            let mut n = 2;
            while root.join(&file).exists() {
                file = format!("{base}{n}.emesh");
                n += 1;
            }
        }
        let count = mesh.vertices.len();
        self.write_mesh(id, &file, mesh)?;
        self.set_property(id, "mesh", &Variant::String(file))?;
        Ok((id, count))
    }

    fn keep_rest_of(&mut self, bone: NodeId) -> Result<(), EditorError> {
        for (from, to) in [
            ("position", "rest_position"),
            ("rotation", "rest_rotation"),
            ("scale", "rest_scale"),
        ] {
            if let Some(value) = self.tree.get(bone).and_then(|n| n.get_property(from)) {
                self.set_property(bone, to, &value)?;
            }
        }
        Ok(())
    }

    /// A `Mesh2D` in place of the `Sprite` `id`, showing the same.
    fn mesh_of_sprite(&mut self, id: NodeId) -> Result<NodeId, EditorError> {
        let tree = &self.tree;
        let sprite = tree
            .get_as::<ember_scene::Sprite>(id)
            .ok_or_else(|| failed("select a Sprite or a Mesh2D"))?;
        if !tree.children(id).is_empty() {
            return Err(failed("move what is under the sprite elsewhere first"));
        }
        if sprite.region_size != Vec2::ZERO
            || sprite.offset != Vec2::ZERO
            || sprite.flip_h
            || sprite.flip_v
        {
            return Err(failed(
                "a mesh takes a whole picture: no region, offset or flip",
            ));
        }
        let parent = tree.parent(id).ok_or(EditorError::UnknownNode)?;
        let index = tree.children(parent).iter().position(|&c| c == id);
        let name = tree.get(id).map_or("Mesh2D", |n| n.name()).to_string();
        let held: Vec<(&str, Variant)> = [
            "position", "rotation", "scale", "texture", "centered", "modulate", "filter",
            "visible", "z",
        ]
        .into_iter()
        .filter_map(|key| Some((key, tree.get(id)?.get_property(key)?)))
        .collect();
        self.remove_node(id)?;
        let mesh = self.add_node_with(parent, "Mesh2D", &name, &held)?;
        self.reparent(mesh, parent, index)?;
        // Its picture loads as any node's does.
        self.attach_resources();
        Ok(mesh)
    }

    /// Read the mesh of `id` if it is a `Mesh2D`, and bend it as the
    /// bones are now.
    pub(crate) fn pose_mesh(&mut self, id: NodeId) {
        let assets = self.project_assets.as_ref().or(self.assets.as_ref());
        Mesh2D::pose(&mut self.tree, id, assets);
    }

    /// Write `mesh` to `file` and give it to the node `id`. The text the
    /// file had before.
    pub fn write_mesh(
        &mut self,
        id: NodeId,
        file: &str,
        mesh: MeshFile,
    ) -> Result<Option<String>, EditorError> {
        let root = self
            .resource_assets()
            .map(|a| a.root().to_path_buf())
            .ok_or_else(|| failed("this scene has no project folder"))?;
        let path = root.join(file);
        let before = std::fs::read_to_string(&path).ok();
        let text = mesh.to_ron().map_err(failed)?;
        std::fs::write(&path, text).map_err(|e| failed(e.to_string()))?;
        if let Some(node) = self.tree.get_as_mut::<Mesh2D>(id) {
            node.set_data(mesh);
            self.tree.touch(id);
        }
        Ok(before)
    }

    /// The mesh of the node `id`, read from its file.
    pub fn read_mesh(&self, id: NodeId) -> Result<(String, MeshFile), EditorError> {
        let file = match self.tree.get(id).and_then(|n| n.get_property("mesh")) {
            Some(Variant::String(s)) if !s.is_empty() => s,
            _ => return Err(failed("that node has no mesh: make one first")),
        };
        let text = self
            .resource_assets()
            .ok_or_else(|| failed("this scene has no project folder"))?
            .read_text(&file)
            .map_err(|e| failed(e.to_string()))?;
        Ok((file, MeshFile::from_ron(&text).map_err(failed)?))
    }

    /// Give or take `amount` of the bone's hold on the corners within
    /// `radius` picture pixels of `at`, less towards the edge. `bone` is a
    /// path from the skeleton. How many corners, and the file before.
    pub fn paint_mesh(
        &mut self,
        id: NodeId,
        bone: &str,
        at: Vec2,
        radius: f32,
        amount: f32,
    ) -> Result<(usize, Option<String>), EditorError> {
        let (file, mut mesh) = self.read_mesh(id)?;
        let index = match mesh.bones.iter().position(|b| b == bone) {
            Some(i) => i,
            None => {
                let skeleton = skeleton_of(&self.tree, id)
                    .ok_or_else(|| failed("a mesh goes under a Skeleton2D"))?;
                if !self.bone_paths(skeleton).iter().any(|b| b.1 == bone) {
                    return Err(failed(format!("no bone at {bone:?}")));
                }
                mesh.bones.push(bone.to_string());
                mesh.bones.len() - 1
            }
        };
        let mut count = 0;
        for i in 0..mesh.vertices.len() {
            let d = Vec2::from(mesh.vertices[i]).distance(at);
            if d < radius {
                let fade = 1.0 - d / radius;
                mesh.paint(i, index as u16, amount * fade);
                count += 1;
            }
        }
        if count == 0 {
            return Ok((0, None));
        }
        let before = self.write_mesh(id, &file, mesh)?;
        Ok((count, before))
    }
}
