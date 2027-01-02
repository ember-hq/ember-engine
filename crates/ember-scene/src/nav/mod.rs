//! What a [`NavMap2D`](crate::NavMap2D) is made of (ADR-165): the shapes
//! that block the way, read from the tree, and the two maps made round
//! them, [`Grid`](grid::Grid) and [`Mesh`](mesh::Mesh).
//!
//! The shapes come from the nodes and not from the `PhysicsServer`: a map is
//! then right in `ready`, before the first physics step, and where nothing
//! steps, as in the editor. They are the same boxes and circles the server
//! is given.

pub(crate) mod grid;
pub(crate) mod mesh;
pub(crate) mod steer;
pub(crate) mod why;

use crate::library::physics::{CollisionShape2D, ShapeOwner, shape_owner};
use crate::physics_world::carvable_boxes;
use crate::tile_collision::as_collider;
use crate::{CarvableSprite, KinematicBody2D, Matter2D, Node, NodeId, NodeTree, RigidBody2D};
use ember_core::Aabb;
use ember_servers::physics::Shape;
use glam::{DVec2, Vec2};

/// What only touches does not block, as in a cast: a body 16 wide fits a gap
/// of 16.
pub(crate) const SKIN: f64 = 0.01;

/// A box that holds everything.
pub(crate) const EVERYWHERE: Aabb = Aabb {
    min: Vec2::NEG_INFINITY,
    max: Vec2::INFINITY,
};

/// `a` with `by` more on every side.
pub(crate) fn grown(a: Aabb, by: f32) -> Aabb {
    Aabb {
        min: a.min - by,
        max: a.max + by,
    }
}

/// The box round both.
pub(crate) fn around(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

/// Something in the way, in the world: a convex piece with these corners, in
/// order round it, grown by `radius`. A circle has one corner four times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Blocker {
    pub corners: [Vec2; 4],
    pub radius: f32,
    /// It is read again when this is: its box, or that of the piece of
    /// matter it is cut from.
    pub with: Aabb,
}

/// The box round four corners.
fn round(corners: [Vec2; 4]) -> Aabb {
    let [a, b, c, d] = corners;
    Aabb {
        min: a.min(b).min(c.min(d)),
        max: a.max(b).max(c.max(d)),
    }
}

impl Blocker {
    pub fn of(shape: &Shape, center: Vec2) -> Self {
        let (corners, radius) = match shape.corners() {
            Some(corners) => (corners.map(|c| c + center), 0.0),
            None => ([center; 4], shape.as_aabb().max.x),
        };
        Self {
            corners,
            radius,
            with: grown(round(corners), radius),
        }
    }

    pub fn bounds(&self) -> Aabb {
        grown(round(self.corners), self.radius)
    }

    /// Orders them, and is the same for the same one only.
    fn key(&self) -> [u32; 9] {
        let [a, b, c, d] = self.corners;
        [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y, self.radius].map(f32::to_bits)
    }

    /// How far `p` is from it; negative inside.
    pub fn distance(&self, p: DVec2) -> f64 {
        let corners = self.corners.map(|c| c.as_dvec2());
        let mut nearest = f64::INFINITY;
        // On which sides of its sides `p` is.
        let (mut left, mut right) = (false, false);
        for (i, a) in corners.iter().enumerate() {
            let e = corners[(i + 1) % 4] - *a;
            let long = e.length_squared();
            let at = if long > 0.0 {
                ((p - *a).dot(e) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            nearest = nearest.min((*a + e * at).distance_squared(p));
            let side = e.perp_dot(p - *a);
            left |= side < 0.0;
            right |= side > 0.0;
        }
        let nearest = nearest.sqrt();
        let inside = left != right;
        (if inside { -nearest } else { nearest }) - f64::from(self.radius)
    }
}

/// Puts `list` in its one order, each blocker once.
pub(crate) fn settle(list: &mut Vec<Blocker>) {
    list.sort_unstable_by_key(Blocker::key);
    list.dedup_by_key(|b| b.key());
}

/// The boxes round what is in only one of two settled lists.
pub(crate) fn changed(old: &[Blocker], new: &[Blocker]) -> Vec<Aabb> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < old.len() || j < new.len() {
        let order = match (old.get(i), new.get(j)) {
            (Some(a), Some(b)) => a.key().cmp(&b.key()),
            (Some(_), None) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Greater,
        };
        if order.is_lt() {
            out.push(old[i].bounds());
        } else if order.is_gt() {
            out.push(new[j].bounds());
        }
        i += usize::from(order.is_le());
        j += usize::from(order.is_ge());
    }
    out
}

/// What a map wants to know of the scene.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    /// The layers that block.
    pub mask: u32,
    /// Where.
    pub area: Aabb,
    /// Matter comes in squares of this many of its pixels.
    pub matter: usize,
}

/// Everything in the way of `look`, settled. `order` is the tree's physics
/// nodes; `running` is the node whose callback asks, out of the tree
/// meanwhile.
pub(crate) fn blockers(
    tree: &NodeTree,
    order: &[NodeId],
    look: &Look,
    running: Option<(NodeId, &dyn Node)>,
) -> Vec<Blocker> {
    let mut out = Vec::new();
    each_blocker(tree, order, look, running, &mut |_, b| out.push(b));
    settle(&mut out);
    out
}

/// Gives `take` everything in the way of `look`, with the node it is of:
/// the body, the tile map or the matter.
///
/// Areas do not block, nor do kinematic bodies: they are what walks.
pub(crate) fn each_blocker(
    tree: &NodeTree,
    order: &[NodeId],
    look: &Look,
    running: Option<(NodeId, &dyn Node)>,
    take: &mut dyn FnMut(NodeId, Blocker),
) {
    let get = |id: NodeId| match running {
        Some((r, node)) if r == id => Some(node),
        _ => tree.get(id),
    };
    let mut add = |of: NodeId, b: Blocker| {
        let known = b.corners.iter().all(|c| c.is_finite()) && b.radius.is_finite();
        if known && b.with.overlaps(&look.area) {
            take(of, b);
        }
    };
    let mut pieces = Vec::new();
    for &id in order {
        let Some(node) = get(id) else {
            continue;
        };
        let any = node.as_any();
        if let Some(matter) = any.downcast_ref::<Matter2D>() {
            if matter.collision_layer & look.mask != 0 {
                crate::matter_bodies::held_boxes(tree, id, matter, look, &mut |corners, tile| {
                    let with = round(tile);
                    let radius = 0.0;
                    add(
                        id,
                        Blocker {
                            corners,
                            radius,
                            with,
                        },
                    )
                });
            }
            continue;
        }
        if let Some(map) = as_collider(node) {
            if map.collision_layer() & look.mask != 0 {
                let global = tree.global_transform(id);
                map.collision_rows(&mut |row, _| {
                    pieces.clear();
                    map.collision_row_pieces(row, &mut pieces);
                    for piece in &pieces {
                        let (shape, center) = piece.placed(global);
                        add(id, Blocker::of(&shape, center));
                    }
                });
            }
            continue;
        }
        let shape = any.downcast_ref::<CollisionShape2D>();
        let sprite = any.downcast_ref::<CarvableSprite>();
        if shape.is_none() && sprite.is_none() {
            continue;
        }
        let Some((of, body)) = tree.parent(id).and_then(|p| Some((p, get(p)?))) else {
            continue;
        };
        let Some(ShapeOwner::Body { layer }) = shape_owner(body) else {
            continue;
        };
        if layer & look.mask == 0 || body.as_any().is::<KinematicBody2D>() {
            continue;
        }
        if let Some(sprite) = sprite {
            for (shape, center) in carvable_boxes(tree, id, sprite) {
                add(of, Blocker::of(&shape, center));
            }
        } else if let Some(shape) = shape.filter(|s| !s.disabled) {
            let global = tree.global_transform(id);
            let (shape, center) = if body.as_any().is::<RigidBody2D>() {
                shape.turned_world_shape(global)
            } else {
                shape.world_shape(global)
            };
            add(of, Blocker::of(&shape, center));
        }
    }
}
