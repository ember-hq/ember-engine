//! `Skeleton2D` and `Bone2D` (ADR-156): a character made of parts that
//! hang on bones.

use ember_core::Variant;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use glam::Vec2;

use super::SkinFile;
use crate::animation::{read_property, write_property};
use crate::{Node, NodeContext, NodeId};

/// The root of one character: its [`Bone2D`]s, and the pictures and
/// hitboxes on them, are its descendants. Its parts are drawn together:
/// their `z` orders them among themselves, and the skeleton's `z` places
/// the whole character among everything else.
#[derive(Node, Debug, Clone)]
#[class_name = "Skeleton2D"]
pub struct Skeleton2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: hidden with everything under it, in the game and the editor.
    /// It still runs, moves and collides.
    #[export]
    pub visible: bool,
    /// Draw order of the whole character: higher is drawn over lower.
    #[export]
    pub z: f32,
    /// The skin file (.eskin) its skins are in.
    #[export]
    pub skins: String,
    /// The skin it wears. Empty: the parts as the scene has them.
    #[export]
    pub skin: String,
    /// The `skins` and `skin` last put on.
    worn: (String, String),
    /// What the parts held before the skin.
    bare: Vec<(NodeId, String, Variant)>,
}

impl Default for Skeleton2D {
    fn default() -> Self {
        Self {
            name: "Skeleton2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            z: 0.0,
            skins: String::new(),
            skin: String::new(),
            worn: Default::default(),
            bare: Vec::new(),
        }
    }
}

impl Skeleton2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Take the worn skin off and put `skin` on, when either name changed.
    fn dress(&mut self, ctx: &mut NodeContext) {
        if self.worn.0 == self.skins && self.worn.1 == self.skin {
            return;
        }
        self.worn = (self.skins.clone(), self.skin.clone());
        for (node, property, value) in std::mem::take(&mut self.bare).into_iter().rev() {
            write(ctx, node, &property, &value);
        }
        if self.skins.is_empty() || self.skin.is_empty() {
            return;
        }
        let Some(assets) = ctx.assets() else { return };
        let file = match assets.load::<SkinFile>(&self.skins) {
            Ok(handle) => handle,
            Err(e) => {
                ember_core::log_warn!("⚠️  {}: {}: {e}", self.name, self.skins);
                return;
            }
        };
        let id = ctx.current_id();
        let (values, missing) = file.get().values(ctx.tree(), id, &self.skin);
        for why in missing {
            ember_core::log_warn!("⚠️  {}: {why}", self.name);
        }
        for (node, property, value) in values {
            let before = ctx
                .tree()
                .get(node)
                .and_then(|n| read_property(n, &property));
            match before {
                Some(before) if write(ctx, node, &property, &value) => {
                    self.bare.push((node, property, before));
                }
                _ => ember_core::log_warn!("⚠️  {}: cannot set {property:?}", self.name),
            }
        }
    }
}

/// Set a part's property as an animation does.
fn write(ctx: &mut NodeContext, node: NodeId, property: &str, value: &Variant) -> bool {
    let tree = ctx.tree();
    let written = tree
        .get_mut(node)
        .is_some_and(|n| write_property(n, property, value));
    if written {
        tree.touch(node);
    }
    written
}

impl Node for Skeleton2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.dress(ctx);
    }
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.dress(ctx);
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn draws_as_group(&self) -> bool {
        true
    }
}

/// One bone: it runs from its own place along its x axis for `length`
/// pixels. What is its child moves with it. Turn it, or key its
/// `rotation` on a timeline, to pose the character.
#[derive(Node, Debug, Clone)]
#[class_name = "Bone2D"]
pub struct Bone2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: hidden with everything under it, in the game and the editor.
    /// It still runs, moves and collides.
    #[export]
    pub visible: bool,
    /// Draw order among the parts of its skeleton.
    #[export]
    pub z: f32,
    /// From the joint to the tip, in pixels.
    #[export]
    pub length: f32,
    /// The position of the rest pose, the one the character was built in.
    #[export]
    pub rest_position: Vec2,
    /// The rotation of the rest pose.
    #[export]
    pub rest_rotation: f32,
    /// The scale of the rest pose. Zero: no rest pose is kept.
    #[export]
    pub rest_scale: Vec2,
    /// The pose it had when the game started.
    started: Option<Transform2D>,
}

impl Default for Bone2D {
    fn default() -> Self {
        Self {
            name: "Bone2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            z: 0.0,
            length: 32.0,
            rest_position: Vec2::ZERO,
            rest_rotation: 0.0,
            rest_scale: Vec2::ZERO,
            started: None,
        }
    }
}

impl Bone2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Where the tip is, in the bone's own space.
    pub fn tip(&self) -> Vec2 {
        Vec2::new(self.length, 0.0)
    }

    /// The rest pose it keeps, if it keeps one.
    pub fn rest(&self) -> Option<Transform2D> {
        (self.rest_scale != Vec2::ZERO).then(|| {
            let mut t = Transform2D::IDENTITY;
            t.position = self.rest_position;
            t.rotation = self.rest_rotation;
            t.scale = self.rest_scale;
            t
        })
    }

    /// Keep the pose it has now as its rest pose.
    pub fn set_rest(&mut self) {
        self.rest_position = self.transform.position;
        self.rest_rotation = self.transform.rotation;
        self.rest_scale = self.transform.scale;
    }

    /// Go back to the rest pose, or without one to the pose it had when
    /// the game started.
    pub fn reset_pose(&mut self) {
        if let Some(rest) = self.rest().or(self.started) {
            self.transform = rest;
        }
    }
}

impl Node for Bone2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    /// The bone's own box, for picking it in the editor.
    fn local_bounds(&self) -> Option<Rect> {
        Some(Rect::new(0.0, -6.0, self.length.max(1.0), 12.0))
    }
    fn ready(&mut self, _ctx: &mut NodeContext) {
        self.started = Some(self.transform);
    }
}
