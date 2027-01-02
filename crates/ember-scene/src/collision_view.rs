//! The collision geometry of a running tree, for a tool to draw over the
//! picture (ADR-164): what the physics server is given, as polygons in
//! the world.

use crate::library::physics::{Area2D, CollisionShape2D, ShapeOwner, shape_owner};
use crate::physics_world::carvable_boxes;
use crate::tile_collision::as_collider;
use crate::{CarvableSprite, HingeJoint2D, NodeId, NodeTree};
use ember_servers::physics::Shape;
use glam::{Affine2, Vec2};

/// What an outline stands for.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineKind {
    /// A body's shape.
    Body,
    /// An area's shape: it reports, nothing bumps into it.
    Area,
    /// A disabled shape.
    Disabled,
    /// A colliding piece of a tile map or layer.
    Tile,
    /// A joint's place.
    Joint,
}

/// One closed polygon, in world pixels.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct CollisionOutline {
    /// The shape, map or joint node.
    pub node: NodeId,
    pub points: Vec<Vec2>,
    pub kind: OutlineKind,
    /// It meets another shape or tile.
    pub touching: bool,
}

/// Sides of a drawn circle.
const SIDES: usize = 24;
/// How close two shapes are to count as touching: bodies at rest leave no
/// overlap.
const MARGIN: f32 = 0.6;

fn polygon(shape: Shape, center: Vec2) -> Vec<Vec2> {
    if let Some(corners) = shape.corners() {
        return corners.iter().map(|&c| center + c).collect();
    }
    let radius = shape.as_aabb().max.x;
    (0..SIDES)
        .map(|i| {
            let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

/// A shape node as its body turns it: the physics takes the box around a
/// turned shape, so that is what is drawn.
fn shape_polygon(tree: &NodeTree, id: NodeId, shape: &CollisionShape2D) -> Vec<Vec2> {
    let global: Affine2 = tree.global_transform(id);
    let rigid = tree
        .parent(id)
        .is_some_and(|p| tree.get_as::<crate::RigidBody2D>(p).is_some());
    let (s, center) = if rigid {
        shape.turned_world_shape(global)
    } else {
        shape.world_shape(global)
    };
    polygon(s, center)
}

/// Whether two convex polygons come within [`MARGIN`] of each other.
fn meet(a: &[Vec2], b: &[Vec2]) -> bool {
    [a, b].iter().all(|side| {
        (0..side.len()).all(|i| {
            let edge = side[(i + 1) % side.len()] - side[i];
            let Some(axis) = edge.perp().try_normalize() else {
                return true;
            };
            let span = |p: &[Vec2]| {
                p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                    let d = v.dot(axis);
                    (lo.min(d), hi.max(d))
                })
            };
            let ((al, ah), (bl, bh)) = (span(a), span(b));
            al <= bh + MARGIN && bl <= ah + MARGIN
        })
    })
}

/// The box around a polygon, [`MARGIN`] bigger: two that are apart need
/// no closer look.
fn around(points: &[Vec2]) -> (Vec2, Vec2) {
    let low = points.iter().fold(Vec2::MAX, |a, &b| a.min(b));
    let high = points.iter().fold(Vec2::MIN, |a, &b| a.max(b));
    (low - MARGIN, high + MARGIN)
}

fn near(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> bool {
    a.0.cmple(b.1).all() && b.0.cmple(a.1).all()
}

impl NodeTree {
    /// Every collision shape, colliding tile piece and joint, as the
    /// physics has them. For a tool's overlay: it walks the whole tree.
    pub fn collision_outlines(&self) -> Vec<CollisionOutline> {
        let mut shapes = Vec::new();
        // The body or area of each of `shapes`.
        let mut owners = Vec::new();
        let mut rest = Vec::new();
        let outline = |node, points, kind| CollisionOutline {
            node,
            points,
            kind,
            touching: false,
        };
        for (id, node) in self.iter() {
            if let Some(map) = as_collider(node) {
                if map.collision_layer() == 0 {
                    continue;
                }
                let global = self.global_transform(id);
                let mut rows = Vec::new();
                map.collision_rows(&mut |row, _| rows.push(row));
                let mut pieces = Vec::new();
                for row in rows {
                    map.collision_row_pieces(row, &mut pieces);
                }
                for piece in pieces {
                    let (s, center) = piece.placed(global);
                    rest.push(outline(id, polygon(s, center), OutlineKind::Tile));
                }
            } else if self.get_as::<HingeJoint2D>(id).is_some() {
                let at = self.global_position(id);
                let points = [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y];
                let points = points.iter().map(|&d| at + d * 3.0).collect();
                rest.push(outline(id, points, OutlineKind::Joint));
            } else if let Some(parent) = self.parent(id)
                && let Some(owner) = self.get(parent).and_then(shape_owner)
            {
                if let Some(sprite) = self.get_as::<CarvableSprite>(id) {
                    if matches!(owner, ShapeOwner::Body { .. }) {
                        for (s, center) in carvable_boxes(self, id, sprite) {
                            shapes.push(outline(id, polygon(s, center), OutlineKind::Body));
                            owners.push(parent);
                        }
                    }
                } else if let Some(shape) = self.get_as::<CollisionShape2D>(id) {
                    let kind = if shape.disabled {
                        OutlineKind::Disabled
                    } else if self.get_as::<Area2D>(parent).is_some() {
                        OutlineKind::Area
                    } else {
                        OutlineKind::Body
                    };
                    shapes.push(outline(id, shape_polygon(self, id, shape), kind));
                    owners.push(parent);
                }
            }
        }
        let boxes: Vec<_> = shapes.iter().map(|o| around(&o.points)).collect();
        let tiles: Vec<_> = rest.iter().map(|o| around(&o.points)).collect();
        for i in 0..shapes.len() {
            if shapes[i].kind == OutlineKind::Disabled {
                continue;
            }
            for j in i + 1..shapes.len() {
                if near(boxes[i], boxes[j])
                    && owners[i] != owners[j]
                    && shapes[j].kind != OutlineKind::Disabled
                    && meet(&shapes[i].points, &shapes[j].points)
                {
                    shapes[i].touching = true;
                    shapes[j].touching = true;
                }
            }
            for (tile, &at) in rest.iter_mut().zip(&tiles) {
                if tile.kind == OutlineKind::Tile
                    && near(boxes[i], at)
                    && meet(&shapes[i].points, &tile.points)
                {
                    shapes[i].touching = true;
                    tile.touching = true;
                }
            }
        }
        rest.extend(shapes);
        rest
    }
}
