//! `Mesh2D` (ADR-156): a picture cut into triangles whose corners follow
//! bones, so it bends over a joint in place of breaking at it.

use ember_assets::{Asset, AssetError, AssetLoadContext, Handle, Texture};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Image};
use ember_macros::Node;
use ember_servers::{MeshVertex, TextureFilter, TextureId};
use glam::{Affine2, Vec2};
use serde::{Deserialize, Serialize};

use super::{Bone2D, Skeleton2D};
use crate::{DrawContext, Node, NodeContext, NodeId, NodeTree};

/// How many bones one corner follows at most.
const FOLLOWS: usize = 4;
/// A pixel this solid is part of the picture.
const SOLID: u8 = 8;

/// The mesh of one picture, as its `.emesh` file holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshFile {
    format: u32,
    /// The bones it follows, by path from the skeleton.
    #[serde(default)]
    pub bones: Vec<String>,
    /// The corners, in the picture's pixels.
    pub vertices: Vec<(f32, f32)>,
    /// Three corners each.
    pub triangles: Vec<[u16; 3]>,
    /// For each corner, the bones it follows (by index in `bones`) and how
    /// much.
    #[serde(default)]
    pub weights: Vec<Vec<(u16, f32)>>,
    /// Where each corner lies in the node's space, in the rest pose, when
    /// that is not where it is on the picture (an imported mesh).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<(f32, f32)>,
}

impl Default for MeshFile {
    fn default() -> Self {
        Self {
            format: 1,
            bones: Vec::new(),
            vertices: Vec::new(),
            triangles: Vec::new(),
            weights: Vec::new(),
            points: Vec::new(),
        }
    }
}

impl MeshFile {
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let file: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if file.format != 1 {
            return Err(format!("`format: {}` is not known; 1 is", file.format));
        }
        let corners = file.vertices.len();
        if (file.triangles.iter().flatten()).any(|&i| usize::from(i) >= corners) {
            return Err("a triangle names a corner that is not there".into());
        }
        Ok(file)
    }

    /// The file as text.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default().depth_limit(2))
            .map_err(|e| e.to_string())
    }

    /// A grid of triangles, `spacing` pixels apart, over the parts of
    /// `picture` that are not clear. It follows no bone yet.
    pub fn from_picture(picture: &Image, spacing: f32) -> Result<Self, String> {
        let (w, h) = (picture.width(), picture.height());
        let step = spacing.max(2.0).round() as u32;
        let (columns, rows) = (w.div_ceil(step), h.div_ceil(step));
        if u64::from(columns + 1) * u64::from(rows + 1) > u64::from(u16::MAX) {
            return Err(format!(
                "a {w}×{h} picture needs a wider spacing than {step}"
            ));
        }
        let bytes = picture.as_bytes();
        let solid = |x: u32, y: u32| bytes[((y * w + x) * 4 + 3) as usize] > SOLID;
        let mut file = Self::default();
        let mut made = std::collections::HashMap::new();
        for row in 0..rows {
            for column in 0..columns {
                let (x0, y0) = (column * step, row * step);
                let (x1, y1) = ((x0 + step).min(w), (y0 + step).min(h));
                if !(y0..y1).any(|y| (x0..x1).any(|x| solid(x, y))) {
                    continue;
                }
                let [a, b, c, d] = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|at| {
                    *made.entry(at).or_insert_with(|| {
                        file.vertices.push((at.0 as f32, at.1 as f32));
                        (file.vertices.len() - 1) as u16
                    })
                });
                file.triangles.push([a, b, c]);
                file.triangles.push([a, c, d]);
            }
        }
        if file.triangles.is_empty() {
            return Err("the picture is all clear".into());
        }
        Ok(file)
    }

    /// Give every corner its weights from how near it is to each bone.
    /// `bones` are paths with their joint and tip, and `corners` the
    /// corners, all in one space.
    pub fn weigh(&mut self, bones: &[(String, Vec2, Vec2)], corners: &[Vec2]) {
        self.bones = bones.iter().map(|b| b.0.clone()).collect();
        self.weights = corners
            .iter()
            .map(|&p| {
                let mut near: Vec<(u16, f32)> = bones
                    .iter()
                    .enumerate()
                    .map(|(i, (_, a, b))| {
                        let along = *b - *a;
                        let t = ((p - *a).dot(along) / along.length_squared().max(1e-6))
                            .clamp(0.0, 1.0);
                        let d = p.distance(*a + along * t);
                        (i as u16, (d + 1.0).powi(-4))
                    })
                    .collect();
                normalise(&mut near);
                near
            })
            .collect();
    }

    /// Add `amount` (negative takes away) of `bone`'s hold on the corner,
    /// the others giving way.
    pub fn paint(&mut self, corner: usize, bone: u16, amount: f32) {
        self.weights.resize(self.vertices.len(), Vec::new());
        let Some(held) = self.weights.get_mut(corner) else {
            return;
        };
        let now = held.iter().find(|w| w.0 == bone).map_or(0.0, |w| w.1);
        let others: f32 = held.iter().filter(|w| w.0 != bone).map(|w| w.1).sum();
        // A corner only this bone holds cannot give it up.
        if others <= 0.0 && amount < 0.0 {
            return;
        }
        let new = if others <= 0.0 {
            1.0
        } else {
            (now + amount).clamp(0.0, 1.0)
        };
        held.retain(|w| w.0 != bone);
        for w in held.iter_mut() {
            w.1 *= (1.0 - new) / others;
        }
        held.push((bone, new));
        normalise(held);
    }

    /// How much `bone` holds the corner, from 0 to 1.
    pub fn weight(&self, corner: usize, bone: u16) -> f32 {
        let held = self.weights.get(corner);
        held.and_then(|h| h.iter().find(|w| w.0 == bone))
            .map_or(0.0, |w| w.1)
    }
}

/// Keep the strongest few, adding up to 1.
fn normalise(held: &mut Vec<(u16, f32)>) {
    held.sort_by(|a, b| b.1.total_cmp(&a.1));
    held.truncate(FOLLOWS);
    let all: f32 = held.iter().map(|w| w.1).sum();
    if all <= 0.0 {
        return;
    }
    held.retain(|w| w.1 / all >= 0.02);
    let kept: f32 = held.iter().map(|w| w.1).sum();
    for w in held {
        w.1 /= kept;
    }
}

impl Asset for MeshFile {
    fn extensions() -> &'static [&'static str] {
        &["emesh"]
    }

    fn load(bytes: &[u8], _ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let text = std::str::from_utf8(bytes).map_err(|e| AssetError::Parse(e.to_string()))?;
        Self::from_ron(text).map_err(AssetError::Parse)
    }
}

/// A picture that bends with the bones of its skeleton. Its corners keep
/// their places in the bones' rest pose; posing the bones carries them.
#[derive(Node, Debug, Clone)]
#[class_name = "Mesh2D"]
pub struct Mesh2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The picture.
    #[export]
    pub texture: String,
    /// Its triangles and weights (.emesh).
    #[export]
    pub mesh: String,
    /// The picture's middle is on the node's place.
    #[export]
    pub centered: bool,
    /// Tints the picture: white keeps its colours, and its alpha fades it.
    #[export]
    pub modulate: Color,
    /// Nearest keeps pixel art sharp when it grows. Linear smooths it.
    #[export(enum = "Linear,Nearest")]
    pub filter: TextureFilter,
    /// How far each corner is moved from its place, for a timeline to
    /// key: a face that squashes, cloth that folds.
    #[export]
    pub deform: Vec<Vec2>,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    loaded: Option<(TextureId, Vec2)>,
    handle: Option<Handle<Texture>>,
    loaded_path: String,
    data: Option<MeshFile>,
    loaded_mesh: String,
    /// Where the bones put the corners, in the node's space.
    posed: Vec<Vec2>,
}

impl Default for Mesh2D {
    fn default() -> Self {
        Self {
            name: "Mesh2D".into(),
            transform: Transform2D::IDENTITY,
            texture: String::new(),
            mesh: String::new(),
            centered: true,
            modulate: Color::WHITE,
            filter: TextureFilter::Linear,
            deform: Vec::new(),
            visible: true,
            z: 0.0,
            loaded: None,
            handle: None,
            loaded_path: String::new(),
            data: None,
            loaded_mesh: String::new(),
            posed: Vec::new(),
        }
    }
}

/// The skeleton `id` is in.
pub fn skeleton_of(tree: &NodeTree, id: NodeId) -> Option<NodeId> {
    std::iter::successors(tree.parent(id), |&p| tree.parent(p))
        .find(|&n| tree.get_as::<Skeleton2D>(n).is_some())
}

/// From `id`'s space to its skeleton's: in the rest pose, or as it is.
pub fn to_skeleton(tree: &NodeTree, skeleton: NodeId, id: NodeId, rest: bool) -> Affine2 {
    let mut out = Affine2::IDENTITY;
    let mut at = Some(id);
    while let Some(n) = at.filter(|&n| n != skeleton) {
        let kept = tree
            .get_as::<Bone2D>(n)
            .filter(|_| rest)
            .and_then(Bone2D::rest);
        let local = kept.or_else(|| tree.get(n).and_then(|node| node.transform()).copied());
        if let Some(local) = local {
            out = local.to_affine() * out;
        }
        at = tree.parent(n);
    }
    out
}

impl Mesh2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// The picture's size, when it is loaded.
    pub fn picture_size(&self) -> Option<Vec2> {
        self.loaded.map(|l| l.1)
    }

    /// Its triangles and weights, when loaded.
    pub fn data(&self) -> Option<&MeshFile> {
        self.data.as_ref()
    }

    /// Use these triangles (what an editor changes before it writes them).
    pub fn set_data(&mut self, data: MeshFile) {
        self.loaded_mesh = self.mesh.clone();
        self.data = Some(data);
        self.posed.clear();
    }

    /// Read the file again at the next look.
    pub fn forget(&mut self) {
        self.loaded_mesh.clear();
        self.data = None;
        self.posed.clear();
    }

    /// Where the node's space puts a point of the picture, unbent.
    pub fn local_of(&self, pixel: Vec2) -> Vec2 {
        match (self.centered, self.loaded) {
            (true, Some((_, size))) => pixel - size / 2.0,
            _ => pixel,
        }
    }

    /// A corner's place in the node's space, before any bone.
    fn unbent(&self, data: &MeshFile, i: usize) -> Vec2 {
        let place = match data.points.get(i) {
            Some(&p) => p.into(),
            None => self.local_of(data.vertices[i].into()),
        };
        place + self.deform.get(i).copied().unwrap_or(Vec2::ZERO)
    }

    /// The corners as they are drawn, in the node's space.
    pub fn corners(&self) -> Vec<Vec2> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        if self.posed.len() == data.vertices.len() {
            return self.posed.clone();
        }
        let all = 0..data.vertices.len();
        all.map(|i| self.unbent(data, i)).collect()
    }

    /// Where the bones put the corners of the mesh `id` now.
    fn bent(tree: &NodeTree, id: NodeId) -> Vec<Vec2> {
        let Some(mesh) = tree.get_as::<Mesh2D>(id) else {
            return Vec::new();
        };
        let (Some(data), Some(skeleton)) = (&mesh.data, skeleton_of(tree, id)) else {
            return Vec::new();
        };
        // No bone holds it: it moves with its node.
        if data.weights.iter().all(Vec::is_empty) {
            return Vec::new();
        }
        // What each bone does to a point since the rest pose.
        let moves: Vec<Option<Affine2>> = data
            .bones
            .iter()
            .map(|path| {
                let bone = tree.find(skeleton, path)?;
                let rest = to_skeleton(tree, skeleton, bone, true);
                Some(to_skeleton(tree, skeleton, bone, false) * rest.inverse())
            })
            .collect();
        let bind = to_skeleton(tree, skeleton, id, true);
        let back = to_skeleton(tree, skeleton, id, false).inverse();
        (0..data.vertices.len())
            .map(|i| {
                let rest = bind.transform_point2(mesh.unbent(data, i));
                let (mut sum, mut all) = (Vec2::ZERO, 0.0);
                for &(bone, weight) in data.weights.get(i).into_iter().flatten() {
                    if let Some(Some(moved)) = moves.get(usize::from(bone)) {
                        sum += moved.transform_point2(rest) * weight;
                        all += weight;
                    }
                }
                // What no bone holds stays where it was built.
                back.transform_point2(if all > 0.0 { sum / all } else { rest })
            })
            .collect()
    }

    /// Read the mesh file if it is not read, and put the corners where the
    /// bones are.
    pub fn pose(tree: &mut NodeTree, id: NodeId, assets: Option<&ember_assets::AssetServer>) {
        let Some(mesh) = tree.get_as_mut::<Mesh2D>(id) else {
            return;
        };
        if mesh.loaded_mesh != mesh.mesh
            && let Some(assets) = assets
        {
            mesh.loaded_mesh = mesh.mesh.clone();
            mesh.data = None;
            if !mesh.mesh.is_empty() {
                match assets.load::<MeshFile>(&mesh.mesh) {
                    Ok(file) => mesh.data = Some(file.get().clone()),
                    Err(e) => ember_core::log_warn!("⚠️  {}: {}: {e}", mesh.name, mesh.mesh),
                }
            }
        }
        let posed = Self::bent(tree, id);
        if let Some(mesh) = tree.get_as_mut::<Mesh2D>(id) {
            mesh.posed = posed;
        }
    }

    fn load_picture(&mut self, ctx: &mut NodeContext) {
        if self.texture == self.loaded_path {
            return;
        }
        self.loaded_path = self.texture.clone();
        self.loaded = None;
        self.handle = None;
        if self.texture.is_empty() {
            return;
        }
        if let Some(handle) = super::load_texture(ctx, &self.name, &self.texture, self.filter) {
            let t = handle.get().clone();
            self.loaded = Some((t.id, Vec2::new(t.width as f32, t.height as f32)));
            self.handle = Some(handle);
        }
    }

    /// A picture changed on disk takes the old one's place.
    pub fn follow_texture_reload(&mut self, render: &mut dyn ember_servers::RenderingServer) {
        if let (Some(handle), Some((id, _))) = (&self.handle, self.loaded)
            && let Some(now) = super::reloaded_texture(render, handle, id, self.filter)
        {
            self.loaded = Some(now);
        }
    }
}

impl Node for Mesh2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn local_bounds(&self) -> Option<Rect> {
        let corners = self.corners();
        let mut all = corners.iter();
        let first = *all.next()?;
        let (min, max) = all.fold((first, first), |(a, b), &p| (a.min(p), b.max(p)));
        Some(Rect::new(min.x, min.y, max.x - min.x, max.y - min.y))
    }
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.load_picture(ctx);
    }
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.load_picture(ctx);
        self.follow_texture_reload(ctx.render());
        let id = ctx.current_id();
        ctx.tree().queue_mesh(id);
    }
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.load_picture(ctx);
    }
    fn draw(&self, ctx: &mut DrawContext) {
        let (Some((texture, _)), Some(data)) = (self.loaded, &self.data) else {
            return;
        };
        let vertices: Vec<MeshVertex> = self
            .corners()
            .into_iter()
            .zip(&data.vertices)
            .map(|(p, &uv)| MeshVertex::new(p, uv.into(), self.modulate))
            .collect();
        let indices: Vec<u16> = data.triangles.iter().flatten().copied().collect();
        ctx.render().draw_mesh(texture, &vertices, &indices);
    }
}
