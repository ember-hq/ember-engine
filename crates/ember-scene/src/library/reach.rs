//! `Reach2D` and `Spring2D` (ADR-156): bones that reach for a point and
//! bones that swing. Both ask to be solved in `process`, and the tree
//! solves them after every node has had its turn, springs first: so an
//! animation has written its pose wherever its player is in the tree.

use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use glam::{Affine2, Vec2};
use std::f32::consts::{PI, TAU};

use super::Bone2D;
use crate::{Node, NodeContext, NodeId, NodeTree};

/// An angle from -π to π.
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// What a bone was posed at, under what a solver writes over it. A
/// rotation that is not the one last written is a new pose.
#[derive(Debug, Clone, Copy, Default)]
struct Posed {
    pose: f32,
    wrote: Option<f32>,
}

impl Posed {
    fn read(&mut self, now: f32) -> f32 {
        if self.wrote != Some(now) {
            self.pose = now;
        }
        self.pose
    }
}

/// The rotation that points a bone's x axis along `along`, given in its
/// parent's space.
fn aim(bone: &Bone2D, along: Vec2) -> f32 {
    let mirrored = if bone.transform.scale.x < 0.0 {
        PI
    } else {
        0.0
    };
    wrap(along.to_angle() - mirrored)
}

/// Two bones, or one, reaching for a point: a foot for the ground, a hand
/// for a handle. `bone` is the lower one (the shin); its parent, when a
/// bone, turns with it.
#[derive(Node, Debug, Clone)]
#[class_name = "Reach2D"]
pub struct Reach2D {
    name: String,
    /// Where it reaches, when `target` is empty: drag it in the editor.
    #[transform]
    pub transform: Transform2D,
    /// The bone whose tip reaches, as a path from this node.
    #[export]
    pub bone: String,
    /// The node it reaches for, as a path from this node. Empty: this
    /// node's own place.
    #[export]
    pub target: String,
    /// Bend the joint between the two bones the other way.
    #[export]
    pub flip: bool,
    /// 0 keeps the pose, 1 reaches all the way.
    #[export]
    pub weight: f32,
    upper: Posed,
    lower: Posed,
}

impl Default for Reach2D {
    fn default() -> Self {
        Self {
            name: "Reach2D".into(),
            transform: Transform2D::IDENTITY,
            bone: String::new(),
            target: String::new(),
            flip: false,
            weight: 1.0,
            upper: Posed::default(),
            lower: Posed::default(),
        }
    }
}

impl Reach2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// The rotation each bone takes to reach, from the pose it has now:
    /// the upper bone (when there is one), then the lower. Changes
    /// nothing. `None` without a bone or a target.
    pub fn solve(tree: &NodeTree, id: NodeId) -> Option<Vec<(NodeId, f32)>> {
        let reach = tree.get_as::<Reach2D>(id)?;
        let lower_id = tree
            .find(id, &reach.bone)
            .filter(|_| !reach.bone.is_empty())?;
        let lower = tree.get_as::<Bone2D>(lower_id)?;
        let target = if reach.target.is_empty() {
            tree.global_position(id)
        } else {
            tree.global_position(tree.find(id, &reach.target)?)
        };
        let weight = reach.weight.clamp(0.0, 1.0);
        let mut posed = reach.lower;
        let lower_pose = posed.read(lower.transform.rotation);
        let blend = |pose: f32, to: f32| pose + wrap(to - pose) * weight;

        let upper_id = tree
            .parent(lower_id)
            .filter(|&p| tree.get_as::<Bone2D>(p).is_some());
        let Some(upper_id) = upper_id else {
            let space = tree.parent_transform(lower_id).inverse();
            let along = space.transform_point2(target) - lower.transform.position;
            return (along != Vec2::ZERO)
                .then(|| vec![(lower_id, blend(lower_pose, aim(lower, along)))]);
        };
        let upper = tree.get_as::<Bone2D>(upper_id)?;
        let mut posed = reach.upper;
        let upper_pose = posed.read(upper.transform.rotation);

        // All in the upper bone's parent space: a mirrored character
        // solves mirrored.
        let space: Affine2 = tree.parent_transform(upper_id).inverse();
        let root = upper.transform.position;
        let to = space.transform_point2(target) - root;
        // The first segment, from the upper joint to the lower one.
        let first = upper.transform.scale * lower.transform.position;
        let la = first.length();
        let lb = (lower.length * lower.transform.scale.x * upper.transform.scale.x).abs();
        if la <= f32::EPSILON || lb <= f32::EPSILON || to == Vec2::ZERO {
            return None;
        }
        let d = to.length().clamp((la - lb).abs().max(1e-3), la + lb);
        let spread = ((la * la + d * d - lb * lb) / (2.0 * la * d))
            .clamp(-1.0, 1.0)
            .acos();
        let side = if reach.flip { 1.0 } else { -1.0 };
        let segment = to.to_angle() + side * spread;
        let upper_full = wrap(segment - first.to_angle());
        // The lower bone aims from where the joint comes to be.
        let joint = Vec2::from_angle(segment) * la;
        let end = to.normalize() * d;
        let along = Vec2::from_angle(-upper_full).rotate(end - joint) / upper.transform.scale;
        let upper_turn = blend(upper_pose, upper_full);
        let lower_turn = blend(lower_pose, aim(lower, along));
        Some(vec![(upper_id, upper_turn), (lower_id, lower_turn)])
    }

    /// Turn the bones to what [`Self::solve`] gives.
    pub(crate) fn apply(tree: &mut NodeTree, id: NodeId) {
        let Some(turns) = Self::solve(tree, id) else {
            return;
        };
        let two = turns.len() == 2;
        for (i, (bone, turn)) in turns.into_iter().enumerate() {
            let Some(now) = tree.get_as::<Bone2D>(bone).map(|b| b.transform.rotation) else {
                continue;
            };
            if let Some(reach) = tree.get_as_mut::<Reach2D>(id) {
                let posed = if two && i == 0 {
                    &mut reach.upper
                } else {
                    &mut reach.lower
                };
                posed.read(now);
                posed.wrote = Some(turn);
            }
            if let Some(b) = tree.get_as_mut::<Bone2D>(bone) {
                b.transform.rotation = turn;
                tree.touch(bone);
            }
        }
    }
}

impl Node for Reach2D {
    /// A small box round its place, for picking it in the editor.
    fn local_bounds(&self) -> Option<Rect> {
        Some(Rect::new(-6.0, -6.0, 12.0, 12.0))
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        let id = ctx.current_id();
        ctx.tree().queue_reach(id);
    }
}

/// Where a swinging bone's tip is, and how fast it moves.
#[derive(Debug, Clone, Copy)]
struct Swing {
    tip: Vec2,
    speed: Vec2,
    /// Whether the space above was mirrored.
    mirrored: bool,
}

/// Makes the bone it is under lag behind and settle: a tail, ears, hair.
/// The bone's pose (or what an animation writes) is where it settles.
#[derive(Node, Debug, Clone)]
#[class_name = "Spring2D"]
pub struct Spring2D {
    name: String,
    /// The bone that swings, as a path from this node (.. is its parent).
    #[export]
    pub bone: String,
    /// How hard it pulls back to the pose.
    #[export]
    pub stiffness: f32,
    /// How fast it stops swinging.
    #[export]
    pub damping: f32,
    /// A pull down on the tip, in pixels a second a second.
    #[export]
    pub gravity: f32,
    posed: Posed,
    swing: Option<Swing>,
    /// The time of this `process`.
    step: f32,
}

impl Default for Spring2D {
    fn default() -> Self {
        Self {
            name: "Spring2D".into(),
            bone: "..".into(),
            stiffness: 120.0,
            damping: 8.0,
            gravity: 0.0,
            posed: Posed::default(),
            swing: None,
            step: 0.0,
        }
    }
}

/// The longest step of the swing, and the most steps a frame.
const STEP: f32 = 1.0 / 120.0;
const STEPS: f32 = 12.0;

impl Spring2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub(crate) fn apply(tree: &mut NodeTree, id: NodeId) {
        let Some(spring) = tree.get_as::<Spring2D>(id) else {
            return;
        };
        let Some(bone_id) = tree.find(id, &spring.bone) else {
            return;
        };
        let Some(bone) = tree.get_as::<Bone2D>(bone_id) else {
            return;
        };
        let (mut posed, step) = (spring.posed, spring.step);
        let (stiffness, damping) = (spring.stiffness.max(0.0), spring.damping.max(0.0));
        let gravity = Vec2::new(0.0, spring.gravity);
        let pose = posed.read(bone.transform.rotation);
        let above = tree.parent_transform(bone_id);
        let mirrored = above.matrix2.determinant() < 0.0;
        let joint = above.transform_point2(bone.transform.position);
        let reach = Vec2::new(bone.length * bone.transform.scale.x, 0.0);
        let rest =
            above.transform_point2(bone.transform.position + Vec2::from_angle(pose).rotate(reach));
        let long = joint.distance(rest);
        if long <= f32::EPSILON {
            return;
        }
        // Turned round, the character starts over: nothing whips through.
        let mut swing = match spring.swing {
            Some(s) if s.mirrored == mirrored => s,
            _ => Swing {
                tip: rest,
                speed: Vec2::ZERO,
                mirrored,
            },
        };
        let count = (step / STEP).ceil().clamp(0.0, STEPS);
        for _ in 0..count as u32 {
            let h = step / count;
            swing.speed += ((rest - swing.tip) * stiffness + gravity) * h;
            swing.speed *= (-damping * h).exp();
            let moved = swing.tip + swing.speed * h - joint;
            let tip = joint + moved.normalize_or(Vec2::X) * long;
            swing.speed = (tip - swing.tip) / h;
            swing.tip = tip;
        }
        // A joint that moved since last frame drags the tip to its length.
        swing.tip = joint + (swing.tip - joint).normalize_or(Vec2::X) * long;
        let along = above.inverse().transform_vector2(swing.tip - joint);
        let turn = aim(bone, along);
        posed.wrote = Some(turn);
        if let Some(spring) = tree.get_as_mut::<Spring2D>(id) {
            spring.posed = posed;
            spring.swing = Some(swing);
        }
        if let Some(b) = tree.get_as_mut::<Bone2D>(bone_id) {
            b.transform.rotation = turn;
            tree.touch(bone_id);
        }
    }
}

impl Node for Spring2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.step = dt.max(0.0);
        let id = ctx.current_id();
        ctx.tree().queue_spring(id);
    }
}
