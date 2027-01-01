//! The tree's side of rigid bodies (v0.5 P1, ADR-118): which node is
//! which body in the server's rigid world, and one step of it.
//!
//! Each physics step, after the nodes' `physics_process` pass, the tree
//! calls [`RigidWorld::step`]. It
//!
//! 1. makes, moves or drops a body for every `RigidBody2D`, and (only
//!    while there is a rigid body or a `Grains2D`) a static or kinematic copy of every
//!    `StaticBody2D`, `KinematicBody2D` and colliding tile map, so rigid
//!    bodies meet them;
//! 2. swaps a body's pieces in when its shapes changed (no jump): a
//!    body with a `CarvableSprite` child takes the sprite's convex pieces
//!    instead of its `CollisionShape2D`s, again whenever the sprite's
//!    `shapes_version` moves (v0.5 wave 3);
//! 3. makes or drops the joints of `HingeJoint2D` / `WeldJoint2D`;
//! 4. hands the server the pushes queued by code, and steps it with the
//!    project's sub-steps;
//! 5. writes each rigid body's place, turn, speed and sleep back, and
//!    each joint's force, torque and angle;
//!    then steps every `Grains2D` among the bodies as they now are, and
//!    keeps the grains' pushes for the next step (ADR-154);
//! 6. returns what to emit: `body_entered` / `body_exited` and `broken`.
//!
//! Before that, [`split_carved_bodies`] gives each piece a carvable
//! sprite split off under a rigid body its own rigid body.
//!
//! Everything walks the live tree in pass order and keeps its maps
//! sorted, so the same scene gives the same world on every run.

use std::collections::{BTreeMap, BTreeSet};

use crate::library::physics::{
    CollisionShape2D, CollisionShapeKind, KinematicBody2D, StaticBody2D,
};
use crate::library::rigid::{Push, RigidBody2D, as_joint, as_joint_mut};
use crate::tile_collision::{RowPiece, TileCollider, as_collider};
use crate::{CarvableSprite, ConvexShapeSource, Grains2D, Matter2D};
use crate::{NodeId, NodeTree};
use ember_servers::PhysicsServer;
use ember_servers::physics::grains;
use ember_servers::physics::{
    GroundEdge, PieceShape, RigidBodyDef, RigidEvent, RigidJointDef, RigidJointKind, RigidKind,
    RigidPiece, RigidServer,
};
use glam::{Affine2, Vec2};

/// The project's physics numbers (`game.eproject`'s `physics`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsSettings {
    /// How many pixels make one metre. Rigid bodies move best when what
    /// moves is between 0.1 and 10 metres.
    pub pixels_per_metre: f32,
    /// Gravity down the screen, in metres per second squared.
    pub gravity: f32,
    /// Solver sub-steps per physics step. 4 is Box2D's advice.
    pub sub_steps: u32,
}

impl From<&ember_assets::project::ProjectPhysics> for PhysicsSettings {
    fn from(p: &ember_assets::project::ProjectPhysics) -> Self {
        Self {
            pixels_per_metre: p.pixels_per_metre,
            gravity: p.gravity,
            sub_steps: p.sub_steps,
        }
    }
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            pixels_per_metre: 32.0,
            gravity: 9.81,
            sub_steps: 4,
        }
    }
}

/// What one node is in the rigid world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Rigid,
    Static,
    Kinematic,
    Map,
}

/// The place, turn, speed and sleep last written to a rigid body node:
/// a change from code shows as a difference.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Written {
    position: Vec2,
    rotation: f32,
    linear_velocity: Vec2,
    angular_velocity: f32,
    sleeping: bool,
}

struct Body {
    handle: u64,
    role: Role,
    pieces: Vec<RigidPiece>,
    def: RigidBodyDef,
    mass: f32,
    /// The global pose sent last (static and kinematic copies).
    pose: (Vec2, f32),
    written: Option<Written>,
    /// A map's revision, layout and pose its pieces were made from.
    map_key: Option<(u64, u64, (Vec2, f32))>,
}

/// One box of a `Matter2D`'s ground, as registered.
struct GroundBox {
    handle: u64,
    revision: u64,
    layout: u64,
    layer: u32,
    pose: Affine2,
}

struct Joint {
    handle: u64,
    a: u64,
    b: u64,
    kind: RigidJointKind,
    collide: bool,
    /// Its anchor, from the place of each of the two.
    on_a: Vec2,
    on_b: Vec2,
}

/// A rigid body on a joint with one that does not move by itself.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// The joint's anchor on it.
    at: Vec2,
    turns: bool,
}

/// An event for the tree to emit after the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RigidSignal {
    /// `body` (a rigid body) started touching `other`.
    Entered {
        body: NodeId,
        other: NodeId,
    },
    Exited {
        body: NodeId,
        other: NodeId,
    },
    Broken {
        joint: NodeId,
    },
}

#[derive(Default)]
pub(crate) struct RigidWorld {
    pub(crate) settings: PhysicsSettings,
    /// The gravity sent to the server.
    gravity: Option<f32>,
    bodies: BTreeMap<NodeId, Body>,
    owners: BTreeMap<u64, NodeId>,
    joints: BTreeMap<NodeId, Joint>,
    /// The world anchor of a joint whose `node_a` is empty.
    anchors: BTreeMap<NodeId, u64>,
    /// A `Matter2D`'s ground (ADR-153): a static body for each of its
    /// boxes, so a changed pixel leaves what rests on the others alone.
    ground: BTreeMap<(NodeId, i64), GroundBox>,
    /// The rigid bodies on each box, by its handle.
    resting: BTreeSet<(NodeId, u64)>,
    /// Each carvable sprite's convex pieces in its own pixels, with the
    /// `shapes_version` they came from.
    carved: BTreeMap<NodeId, (u64, Vec<Vec<Vec2>>)>,
}

/// The angle `m` turns by. Through glam, whose arctangent is the same
/// on every system (the workspace builds it with `libm`): the system's
/// own differs in the last bit between macOS and Linux, and a pile of
/// bodies ends up elsewhere.
fn angle_of(m: &Affine2) -> f32 {
    m.matrix2.x_axis.to_angle()
}

fn scale_of(m: &Affine2) -> Vec2 {
    Vec2::new(m.matrix2.x_axis.length(), m.matrix2.y_axis.length())
}

/// `shape`'s piece in its body's space, `local` being the shape node's
/// transform in the body's (unturned, scaled) space; pixels → metres by
/// `k`.
fn piece_of(shape: &CollisionShape2D, local: Affine2, k: f32) -> Option<PieceShape> {
    let angle = angle_of(&local);
    let scale = scale_of(&local);
    let at = |p: Vec2| local.transform_point2(p) * k;
    Some(match shape.shape {
        CollisionShapeKind::Rect => PieceShape::Box {
            half_size: (shape.size * scale / 2.0).abs() * k,
            center: local.translation * k,
            angle,
        },
        CollisionShapeKind::Circle => PieceShape::Circle {
            center: local.translation * k,
            radius: shape.radius.abs() * scale.max_element() * k,
        },
        CollisionShapeKind::Capsule => {
            let (a, b, r) = shape.capsule_ends();
            PieceShape::Capsule {
                a: at(a),
                b: at(b),
                radius: r * scale.x * k,
            }
        }
        CollisionShapeKind::Polygon => {
            if shape.points.len() < 3 {
                return None;
            }
            PieceShape::Polygon {
                points: shape.points.iter().map(|p| at(*p)).collect(),
            }
        }
    })
}

struct Material {
    density: f32,
    friction: f32,
    restitution: f32,
    layer: u32,
    mask: u32,
}

/// The pieces of the body `id`: its enabled `CollisionShape2D` children
/// (or, when it has some, its carvable sprites' convex pieces `carved`
/// instead), then any `extra` pieces (body-local pixels both).
fn pieces_of(
    tree: &NodeTree,
    id: NodeId,
    scale: Vec2,
    carved: &[Vec<Vec2>],
    extra: &[Vec<Vec2>],
    m: &Material,
    k: f32,
) -> Vec<RigidPiece> {
    let body_space = Affine2::from_scale(scale);
    let mut out = Vec::new();
    let mut push = |shape: PieceShape| {
        out.push(RigidPiece {
            shape,
            density: m.density.max(0.0),
            friction: m.friction.max(0.0),
            restitution: m.restitution.max(0.0),
            layer: m.layer,
            mask: m.mask,
        });
    };
    for &child in tree.children(id) {
        if !carved.is_empty() {
            break;
        }
        let Some(shape) = tree.get_as::<CollisionShape2D>(child) else {
            continue;
        };
        if shape.disabled {
            continue;
        }
        if let Some(p) = piece_of(shape, body_space * shape.transform.to_affine(), k) {
            push(p);
        }
    }
    for points in carved.iter().chain(extra) {
        if points.len() >= 3 {
            push(PieceShape::Polygon {
                points: points.iter().map(|p| *p * scale * k).collect(),
            });
        }
    }
    out
}

/// A piece's corners and how far they are grown: one is a circle, two a
/// capsule.
fn corners_of(shape: &PieceShape) -> (Vec<Vec2>, f32) {
    match shape {
        PieceShape::Box {
            half_size: h,
            center,
            angle,
        } => {
            let turn = Vec2::from_angle(*angle);
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            let at = |(x, y)| *center + turn.rotate(Vec2::new(h.x * x, h.y * y));
            (corners.map(at).to_vec(), 0.0)
        }
        PieceShape::Circle { center, radius } => (vec![*center], *radius),
        PieceShape::Capsule { a, b, radius } => (vec![*a, *b], *radius),
        PieceShape::Polygon { points } => (points.clone(), 0.0),
    }
}

impl RigidWorld {
    /// One rigid step of `dt` seconds (see the module docs). `order` is
    /// the live tree's physics nodes in pass order.
    pub(crate) fn step(
        &mut self,
        tree: &mut NodeTree,
        order: &[NodeId],
        physics: &mut dyn PhysicsServer,
        dt: f32,
    ) -> Vec<RigidSignal> {
        let any_rigid = order
            .iter()
            .any(|id| tree.get_as::<RigidBody2D>(*id).is_some());
        let grains: Vec<NodeId> = (order.iter().copied())
            .filter(|id| tree.get_as::<Grains2D>(*id).is_some())
            .collect();
        let any_rigid = any_rigid || !grains.is_empty();
        if !any_rigid && self.bodies.is_empty() && self.joints.is_empty() && self.ground.is_empty()
        {
            return Vec::new();
        }
        let Some(rigid) = physics.rigid() else {
            return Vec::new();
        };
        let k = 1.0 / self.settings.pixels_per_metre.max(1e-3);
        if self.gravity != Some(self.settings.gravity) {
            rigid.set_gravity(Vec2::new(0.0, self.settings.gravity));
            self.gravity = Some(self.settings.gravity);
        }

        // 1–2. Bodies.
        let mut seen = Vec::new();
        if any_rigid {
            for &id in order {
                if self.sync_body(tree, id, rigid, k, dt) {
                    seen.push(id);
                }
            }
        }
        let gone: Vec<NodeId> = self
            .bodies
            .keys()
            .filter(|id| !seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            if let Some(b) = self.bodies.remove(&id) {
                rigid.destroy_body(b.handle);
                self.owners.remove(&b.handle);
                self.resting.retain(|(body, _)| *body != id);
            }
        }

        self.carved.retain(|id, _| tree.contains(*id));
        // Which rigid body rests on which matter, before anything changes.
        let rested = self.resting_on_matter();
        self.sync_ground(tree, order, rigid, k, any_rigid);

        // 3. Joints.
        let mut joints_seen = Vec::new();
        for &id in order {
            if self.sync_joint(tree, id, rigid, k) {
                joints_seen.push(id);
            }
        }
        let gone: Vec<NodeId> = self
            .joints
            .keys()
            .filter(|id| !joints_seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            if let Some(j) = self.joints.remove(&id) {
                rigid.destroy_joint(j.handle);
            }
        }
        let gone: Vec<NodeId> = self
            .anchors
            .keys()
            .filter(|id| !joints_seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            if let Some(h) = self.anchors.remove(&id) {
                rigid.destroy_body(h);
            }
        }

        // 4. Pushes (the wind's too), then the step.
        for (&id, body) in &self.bodies {
            if body.role != Role::Rigid {
                continue;
            }
            // The wind (v0.5 W1, ADR-125): pixels a second at the body,
            // in metres a second, times its `wind_drag`, in newtons.
            let drag = tree.get_as::<RigidBody2D>(id).map_or(0.0, |n| n.wind_drag);
            if drag > 0.0 && dt > 0.0 {
                let wind = tree.wind_at(tree.global_transform(id).translation);
                if wind != Vec2::ZERO {
                    rigid.apply_force(body.handle, wind * k * drag, None);
                }
            }
            let Some(node) = tree.get_as_mut::<RigidBody2D>(id) else {
                continue;
            };
            // What scripts and forces make of its speed.
            let mut asked = node.linear_velocity - node.weight.was - node.weight.slowed;
            let mass = node.weight.mass.max(1e-3);
            for push in node.pushes.drain(..) {
                // In a step of no time (a hit-stop) a steady push does
                // nothing; the solver would keep them all for the next.
                if dt <= 0.0 && matches!(push, Push::Force(..) | Push::Torque(_)) {
                    continue;
                }
                match push {
                    Push::Impulse(i, _) => asked += i / mass,
                    Push::Force(f, _) => asked += f / mass * dt,
                    _ => {}
                }
                match push {
                    Push::Impulse(i, at) => {
                        rigid.apply_impulse(body.handle, i * k, at.map(|p| p * k))
                    }
                    Push::Force(f, at) => rigid.apply_force(body.handle, f * k, at.map(|p| p * k)),
                    Push::Torque(t) => rigid.apply_torque(body.handle, t * k * k),
                    Push::TorqueImpulse(t) => rigid.apply_angular_impulse(body.handle, t * k * k),
                }
            }
            node.weight.asked = asked;
            node.weight.slowed = Vec2::ZERO;
        }
        rigid.step(dt, self.settings.sub_steps.max(1));

        // 5. Write back.
        let ppm = self.settings.pixels_per_metre;
        for (&id, body) in self.bodies.iter_mut() {
            if body.role != Role::Rigid {
                continue;
            }
            let Some(state) = rigid.state(body.handle) else {
                continue;
            };
            let parent = tree.parent_transform(id);
            let position = parent.inverse().transform_point2(state.position * ppm);
            let rotation = state.angle - angle_of(&parent);
            let Some(node) = tree.get_as_mut::<RigidBody2D>(id) else {
                continue;
            };
            node.transform.position = position;
            node.transform.rotation = rotation;
            node.linear_velocity = state.linear_velocity * ppm;
            node.angular_velocity = state.angular_velocity.to_degrees();
            node.sleeping = !state.awake;
            node.weight = crate::matter_touch::Weight {
                asked: node.weight.asked,
                was: node.linear_velocity,
                slowed: Vec2::ZERO,
                mass: rigid.mass(body.handle),
                inertia: rigid.inertia(body.handle),
                centre: rigid.centre(body.handle).unwrap_or(state.position) * ppm,
            };
            body.written = Some(Written {
                position,
                rotation,
                linear_velocity: node.linear_velocity,
                angular_velocity: node.angular_velocity,
                sleeping: node.sleeping,
            });
        }
        for (&id, joint) in &self.joints {
            if !rigid.has_joint(joint.handle) {
                // Broken in this step: keep its last reading.
                continue;
            }
            let (force, torque, angle) = (
                rigid.joint_force(joint.handle),
                rigid.joint_torque(joint.handle),
                rigid.joint_angle(joint.handle),
            );
            if let Some(j) = tree.get_mut(id).and_then(as_joint_mut) {
                j.set_reading(force, torque, angle);
            }
        }

        let held = if grains.is_empty() {
            BTreeMap::new()
        } else {
            self.held(rigid)
        };
        for id in grains {
            self.step_grains(tree, id, rigid, &held, k, dt);
        }

        // 6. Events.
        let mut out = Vec::new();
        for event in rigid.drain_events() {
            match event {
                RigidEvent::ContactBegan { a, b } | RigidEvent::ContactEnded { a, b } => {
                    let began = matches!(event, RigidEvent::ContactBegan { .. });
                    if self.note_ground(a, b, began) {
                        continue;
                    }
                    let (Some(&na), Some(&nb)) = (self.owners.get(&a), self.owners.get(&b)) else {
                        continue;
                    };
                    for (body, other) in [(na, nb), (nb, na)] {
                        if self
                            .bodies
                            .get(&body)
                            .is_some_and(|b| b.role == Role::Rigid)
                        {
                            out.push(if began {
                                RigidSignal::Entered { body, other }
                            } else {
                                RigidSignal::Exited { body, other }
                            });
                        }
                    }
                }
                RigidEvent::JointBroken { joint, .. } => {
                    let Some(id) = self
                        .joints
                        .iter()
                        .find(|(_, j)| j.handle == joint)
                        .map(|(id, _)| *id)
                    else {
                        continue;
                    };
                    self.joints.remove(&id);
                    if let Some(j) = tree.get_mut(id).and_then(as_joint_mut) {
                        j.set_broken();
                    }
                    out.push(RigidSignal::Broken { joint: id });
                }
            }
        }
        // Matter counts as one body, whatever boxes it is made of.
        let rests = self.resting_on_matter();
        let gone = rested.difference(&rests);
        out.extend(gone.map(|&(body, other)| RigidSignal::Exited { body, other }));
        let new = rests.difference(&rested);
        out.extend(new.map(|&(body, other)| RigidSignal::Entered { body, other }));
        out
    }

    /// Make, change and drop the static bodies of every `Matter2D`'s ground.
    /// Only the boxes whose revision moved are touched.
    fn sync_ground(
        &mut self,
        tree: &NodeTree,
        order: &[NodeId],
        rigid: &mut dyn RigidServer,
        k: f32,
        any_rigid: bool,
    ) {
        let mut seen = BTreeSet::new();
        let matters = order.iter().filter(|_| any_rigid);
        for &id in matters {
            let Some(matter) = tree.get_as::<Matter2D>(id) else {
                continue;
            };
            let layer = matter.collision_layer;
            if layer == 0 {
                continue;
            }
            let (pose, layout) = (tree.global_transform(id), matter.collision_layout());
            let m = Material {
                density: 1.0,
                friction: 0.6,
                restitution: 0.0,
                layer,
                mask: u32::MAX,
            };
            let mut boxes = Vec::new();
            matter.collision_rows(&mut |row, revision| boxes.push((row, revision)));
            for (row, revision) in boxes {
                seen.insert((id, row));
                let old = self.ground.get(&(id, row));
                if old.is_some_and(|b| {
                    (b.revision, b.layout, b.layer) == (revision, layout, layer) && b.pose == pose
                }) {
                    continue;
                }
                let handle = match old {
                    Some(b) => b.handle,
                    None => {
                        let handle = rigid.create_body(&RigidBodyDef {
                            kind: RigidKind::Static,
                            ..RigidBodyDef::default()
                        });
                        self.owners.insert(handle, id);
                        handle
                    }
                };
                let mut pieces = Vec::new();
                matter.collision_row_pieces(row, &mut pieces);
                let pieces: Vec<_> = pieces.iter().map(|p| rigid_piece(p, pose, &m, k)).collect();
                rigid.replace_ground(handle, &pieces);
                self.ground.insert(
                    (id, row),
                    GroundBox {
                        handle,
                        revision,
                        layout,
                        layer,
                        pose,
                    },
                );
            }
        }
        let gone: Vec<(NodeId, i64)> = self
            .ground
            .keys()
            .filter(|key| !seen.contains(key))
            .copied()
            .collect();
        for key in gone {
            if let Some(b) = self.ground.remove(&key) {
                rigid.destroy_body(b.handle);
                self.owners.remove(&b.handle);
                self.resting.retain(|(_, handle)| *handle != b.handle);
            }
        }
    }

    /// Which rigid body touches which `Matter2D`.
    fn resting_on_matter(&self) -> BTreeSet<(NodeId, NodeId)> {
        self.resting
            .iter()
            .filter_map(|(body, handle)| Some((*body, *self.owners.get(handle)?)))
            .collect()
    }

    /// A contact that began or ended between a body and a box of matter;
    /// `false` if neither is matter.
    fn note_ground(&mut self, a: u64, b: u64, began: bool) -> bool {
        for (ground, body) in [(a, b), (b, a)] {
            if !self.ground.values().any(|g| g.handle == ground) {
                continue;
            }
            if let Some(&body) = self.owners.get(&body)
                && self
                    .bodies
                    .get(&body)
                    .is_some_and(|b| b.role == Role::Rigid)
            {
                if began {
                    self.resting.insert((body, ground));
                } else {
                    self.resting.remove(&(body, ground));
                }
            }
            return true;
        }
        false
    }

    /// The rigid bodies on a joint with one that does not move by itself.
    /// The grains have to know: a wheel on its axle does not go where its
    /// mass says, and they would press on after it, ever closer.
    fn held(&self, rigid: &dyn RigidServer) -> BTreeMap<u64, Held> {
        let moves = |handle: u64| {
            let body = self.owners.get(&handle).and_then(|n| self.bodies.get(n));
            body.is_some_and(|b| b.role == Role::Rigid)
        };
        let mut out = BTreeMap::new();
        for j in self.joints.values() {
            for (body, other, at) in [(j.a, j.b, j.on_a), (j.b, j.a, j.on_b)] {
                if !moves(body) || moves(other) || !rigid.has_body(body) {
                    continue;
                }
                let turns = matches!(j.kind, RigidJointKind::Hinge { .. });
                let held = Held { at, turns };
                // On two joints it cannot turn either.
                (out.entry(body).and_modify(|h: &mut Held| h.turns = false)).or_insert(held);
            }
        }
        out
    }

    /// Step the `Grains2D` `id` among the bodies it meets, in its own
    /// pixels, and push those back.
    fn step_grains(
        &mut self,
        tree: &mut NodeTree,
        id: NodeId,
        rigid: &mut dyn RigidServer,
        held: &BTreeMap<u64, Held>,
        k: f32,
        dt: f32,
    ) {
        let place = tree.global_transform(id);
        // Its place and turn; grains do not grow with the node.
        let place = Affine2::from_angle_translation(angle_of(&place), place.translation);
        let back = place.inverse();
        let Some(node) = tree.get_as_mut::<Grains2D>(id) else {
            return;
        };
        let (mask, size) = (node.collision_mask, node.size);
        let (mut solids, mut bodies, mut whose) = (Vec::new(), Vec::new(), Vec::new());
        for body in self.bodies.values() {
            if !body.pieces.iter().any(|p| p.layer & mask != 0) {
                continue;
            }
            let (Some(state), Some(centre)) = (rigid.state(body.handle), rigid.centre(body.handle))
            else {
                continue;
            };
            let to_metres = Affine2::from_angle_translation(state.angle, state.position);
            let to = |p: Vec2| back.transform_point2(to_metres.transform_point2(p) / k);
            let had = solids.len();
            for piece in body.pieces.iter().filter(|p| p.layer & mask != 0) {
                let (points, radius) = corners_of(&piece.shape);
                let points: Vec<Vec2> = points.into_iter().map(to).collect();
                let radius = radius / k;
                let none = (Vec2::INFINITY, Vec2::NEG_INFINITY);
                let (min, max) = (points.iter()).fold(none, |(a, b), p| (a.min(*p), b.max(*p)));
                let near = max.cmpge(Vec2::splat(-radius)).all()
                    && min.cmple(size + Vec2::splat(radius)).all();
                if !near {
                    continue;
                }
                solids.push(grains::Solid {
                    body: bodies.len(),
                    points: points.into_iter().map(Into::into).collect(),
                    radius,
                    friction: piece.friction,
                });
            }
            if solids.len() == had {
                continue;
            }
            let moved = |amount: f32| if amount > 0.0 { 1.0 / amount } else { 0.0 };
            let (mass, inertia) = match body.role {
                Role::Rigid if body.def.fixed_rotation => (rigid.mass(body.handle), 0.0),
                Role::Rigid => (rigid.mass(body.handle), rigid.inertia(body.handle)),
                _ => (0.0, 0.0),
            };
            // One on an axle turns about that.
            let held = held.get(&body.handle);
            let about = held.map_or(centre, |h| to_metres.transform_point2(h.at));
            let arm = about - centre;
            let velocity = state.linear_velocity + arm.perp() * state.angular_velocity;
            let inertia = match held {
                Some(h) if !h.turns => 0.0,
                Some(_) => inertia + mass * arm.length_squared(),
                None => inertia,
            };
            bodies.push(grains::Body {
                centre: back.transform_point2(about / k).into(),
                velocity: back.transform_vector2(velocity / k).into(),
                spin: state.angular_velocity,
                per_mass: if held.is_some() { 0.0 } else { moved(mass) },
                per_inertia: moved(inertia / (k * k)),
            });
            whose.push((body.handle, body.role == Role::Rigid, arm));
        }
        let gravity = back.transform_vector2(Vec2::new(0.0, self.settings.gravity / k));
        let mut pushes = Vec::new();
        node.step(dt, gravity, k * k, &bodies, &solids, &mut pushes);
        for (push, (handle, moves, arm)) in pushes.into_iter().zip(whose) {
            let impulse = place.transform_vector2(Vec2::from(push.impulse)) * k;
            // About its centre of mass.
            let twist = push.twist * k * k + arm.perp_dot(impulse);
            if moves && (impulse != Vec2::ZERO || twist != 0.0) {
                rigid.apply_impulse(handle, impulse, None);
                rigid.apply_angular_impulse(handle, twist);
            }
        }
    }

    /// Bring the body of node `id` in step; `false` if `id` is not a body
    /// the rigid world holds.
    fn sync_body(
        &mut self,
        tree: &mut NodeTree,
        id: NodeId,
        rigid: &mut dyn RigidServer,
        k: f32,
        dt: f32,
    ) -> bool {
        let global = tree.global_transform(id);
        let scale = scale_of(&global);
        let pose = (global.translation * k, angle_of(&global));
        let carved = self.carved_of(tree, id);
        let (role, pieces, def, mass) = if let Some(n) = tree.get_as::<RigidBody2D>(id) {
            let m = Material {
                density: n.density,
                friction: n.friction,
                restitution: n.restitution,
                layer: n.collision_layer,
                mask: n.collision_mask,
            };
            let def = RigidBodyDef {
                kind: RigidKind::Dynamic,
                position: pose.0,
                angle: pose.1,
                linear_velocity: n.linear_velocity * k,
                angular_velocity: n.angular_velocity.to_radians(),
                linear_damping: n.linear_damping.max(0.0),
                angular_damping: n.angular_damping.max(0.0),
                gravity_scale: n.gravity_scale,
                can_sleep: n.can_sleep,
                awake: !n.sleeping,
                ccd: n.ccd,
                fixed_rotation: n.lock_rotation,
            };
            let pieces = pieces_of(tree, id, scale, &carved, &n.pieces, &m, k);
            (Role::Rigid, pieces, def, n.mass.max(0.0))
        } else {
            let (role, layer) = if let Some(n) = tree.get_as::<StaticBody2D>(id) {
                (Role::Static, n.collision_layer)
            } else if let Some(n) = tree.get_as::<KinematicBody2D>(id) {
                (Role::Kinematic, n.collision_layer)
            } else if let Some(map) = tree.get(id).and_then(as_collider) {
                // Matter has a body for each box of its ground instead.
                if map.collision_layer() == 0 || tree.get_as::<Matter2D>(id).is_some() {
                    return false;
                }
                // Rebuild a map's runs only when a cell, its layout or
                // its place changed (T1's revisions, ADR-120).
                let key = (map.collision_revision(), map.collision_layout(), pose);
                if let Some(b) = self.bodies.get(&id)
                    && b.role == Role::Map
                    && b.map_key == Some(key)
                {
                    return true;
                }
                (Role::Map, map.collision_layer())
            } else {
                return false;
            };
            let m = Material {
                density: 1.0,
                friction: 0.6,
                restitution: 0.0,
                layer,
                // A copy meets whatever looks at its layer: the rigid
                // body's mask decides.
                mask: u32::MAX,
            };
            let pieces = if role == Role::Map {
                map_pieces(tree, id, &m, k)
            } else {
                pieces_of(tree, id, scale, &carved, &[], &m, k)
            };
            if pieces.is_empty() {
                return false;
            }
            let kind = if role == Role::Kinematic {
                RigidKind::Kinematic
            } else {
                RigidKind::Static
            };
            let (position, angle) = if role == Role::Map {
                (Vec2::ZERO, 0.0)
            } else {
                pose
            };
            let def = RigidBodyDef {
                kind,
                position,
                angle,
                ..RigidBodyDef::default()
            };
            (role, pieces, def, 0.0)
        };

        let Some(body) = self.bodies.get_mut(&id) else {
            let handle = rigid.create_body(&def);
            rigid.replace_shapes(handle, &pieces);
            if mass > 0.0 {
                rigid.set_mass(handle, mass);
            }
            self.owners.insert(handle, id);
            self.bodies.insert(
                id,
                Body {
                    handle,
                    role,
                    pieces,
                    def,
                    mass,
                    pose: (def.position, def.angle),
                    written: None,
                    map_key: map_key(tree, id, role, pose),
                },
            );
            return true;
        };
        if role == Role::Map {
            body.map_key = map_key(tree, id, role, pose);
        }
        if body.pieces != pieces {
            rigid.replace_shapes(body.handle, &pieces);
            body.pieces = pieces;
        }
        match role {
            Role::Rigid => {
                let settings_changed = {
                    let (a, b) = (&body.def, &def);
                    a.linear_damping != b.linear_damping
                        || a.angular_damping != b.angular_damping
                        || a.gravity_scale != b.gravity_scale
                        || a.can_sleep != b.can_sleep
                        || a.ccd != b.ccd
                        || a.fixed_rotation != b.fixed_rotation
                };
                if settings_changed {
                    rigid.set_settings(body.handle, &def);
                }
                body.def = def;
                if body.mass != mass {
                    rigid.set_mass(body.handle, mass);
                    body.mass = mass;
                }
                let node = tree.get_as::<RigidBody2D>(id).expect("checked above");
                if let Some(w) = body.written {
                    if node.transform.position != w.position
                        || node.transform.rotation != w.rotation
                    {
                        rigid.teleport(body.handle, pose.0, pose.1);
                    }
                    if node.linear_velocity != w.linear_velocity
                        || node.angular_velocity != w.angular_velocity
                    {
                        rigid.set_velocity(
                            body.handle,
                            node.linear_velocity * k,
                            node.angular_velocity.to_radians(),
                        );
                    }
                    if node.sleeping != w.sleeping {
                        rigid.set_awake(body.handle, !node.sleeping);
                    }
                }
            }
            Role::Kinematic => {
                rigid.move_kinematic(body.handle, pose.0, pose.1, dt);
                body.pose = pose;
            }
            Role::Static => {
                if body.pose != pose {
                    rigid.teleport(body.handle, pose.0, pose.1);
                    body.pose = pose;
                }
            }
            Role::Map => {}
        }
        true
    }

    /// The convex pieces of `body`'s `CarvableSprite` children in the
    /// body's own (unscaled) pixels; empty when it has none, or none
    /// with pieces yet. A sprite's pieces are read again only when its
    /// `shapes_version` moved. The sprite's metres come back to pixels
    /// at its own `pixels_per_metre`, so the project's alone decides the
    /// rigid world's scale.
    fn carved_of(&mut self, tree: &NodeTree, body: NodeId) -> Vec<Vec<Vec2>> {
        let mut out = Vec::new();
        for &child in tree.children(body) {
            let Some(sprite) = tree.get_as::<CarvableSprite>(child) else {
                continue;
            };
            let version = sprite.shapes_version();
            let fresh = self.carved.get(&child).is_some_and(|(v, _)| *v == version);
            if !fresh {
                let ppm = if sprite.pixels_per_metre > 0.0 {
                    sprite.pixels_per_metre
                } else {
                    100.0
                };
                let polys = sprite
                    .convex_shapes()
                    .pieces
                    .iter()
                    .map(|p| p.iter().map(|v| *v * ppm).collect())
                    .collect();
                self.carved.insert(child, (version, polys));
            }
            let local = sprite.transform.to_affine();
            let (_, polys) = &self.carved[&child];
            out.extend(polys.iter().map(|p: &Vec<Vec2>| {
                p.iter()
                    .map(|v| local.transform_point2(*v))
                    .collect::<Vec<Vec2>>()
            }));
        }
        out
    }

    /// Bring the joint of node `id` in step; `false` if `id` is no joint.
    fn sync_joint(
        &mut self,
        tree: &NodeTree,
        id: NodeId,
        rigid: &mut dyn RigidServer,
        k: f32,
    ) -> bool {
        let Some(joint) = tree.get(id).and_then(as_joint) else {
            return false;
        };
        let link = joint.link();
        let kind = joint.kind();
        let never = |limit: f32| if limit > 0.0 { limit } else { f32::INFINITY };
        if link.broken {
            if let Some(j) = self.joints.remove(&id) {
                rigid.destroy_joint(j.handle);
            }
            return true;
        }
        let anchor = tree.global_transform(id).translation * k;
        let handle_of = |path: &str| {
            let node = tree.find(id, path)?;
            self.bodies.get(&node).map(|b| b.handle)
        };
        let b = if link.node_b.is_empty() {
            None
        } else {
            handle_of(&link.node_b)
        };
        let a = if link.node_a.is_empty() {
            Some(*self.anchors.entry(id).or_insert_with(|| {
                rigid.create_body(&RigidBodyDef {
                    position: anchor,
                    ..RigidBodyDef::default()
                })
            }))
        } else {
            handle_of(&link.node_a)
        };
        let (Some(a), Some(b)) = (a, b) else {
            if let Some(j) = self.joints.remove(&id) {
                rigid.destroy_joint(j.handle);
            }
            return true;
        };
        if let Some(j) = self.joints.get_mut(&id) {
            let same = j.a == a
                && j.b == b
                && j.collide == link.collide_connected
                && rigid.has_joint(j.handle);
            // A new motor speed or limit changes the joint in place
            // (v0.5 P1): made again, a hinge would count its angle from
            // where it is now and the bodies' turn would jump.
            if same && (j.kind == kind || rigid.set_joint_kind(j.handle, kind)) {
                j.kind = kind;
                rigid.set_joint_break(j.handle, never(link.break_force), never(link.break_torque));
                return true;
            }
            rigid.destroy_joint(j.handle);
            self.joints.remove(&id);
        }
        let def = RigidJointDef {
            a,
            b,
            anchor,
            kind,
            collide_connected: link.collide_connected,
            break_force: never(link.break_force),
            break_torque: never(link.break_torque),
        };
        let on = |body: u64| {
            rigid.state(body).map_or(Vec2::ZERO, |s| {
                Vec2::from_angle(-s.angle).rotate(anchor - s.position)
            })
        };
        let (on_a, on_b) = (on(a), on(b));
        if let Some(handle) = rigid.create_joint(&def) {
            self.joints.insert(
                id,
                Joint {
                    handle,
                    a,
                    b,
                    kind,
                    collide: link.collide_connected,
                    on_a,
                    on_b,
                },
            );
        }
        true
    }

    /// The rigid body handle of node `id`, if it has one.
    #[allow(dead_code)]
    pub(crate) fn handle_of(&self, id: NodeId) -> Option<u64> {
        self.bodies.get(&id).map(|b| b.handle)
    }
}

/// What a map's pieces were made from (see `Body::map_key`).
fn map_key(
    tree: &NodeTree,
    id: NodeId,
    role: Role,
    pose: (Vec2, f32),
) -> Option<(u64, u64, (Vec2, f32))> {
    if role != Role::Map {
        return None;
    }
    let map = tree.get(id).and_then(as_collider)?;
    Some((map.collision_revision(), map.collision_layout(), pose))
}

/// A tile map's colliding runs (a `TileMap`'s or a `ChunkedTileMap`'s
/// held chunks, through T1's `TileCollider`) as boxes in world space
/// (metres).
fn map_pieces(tree: &NodeTree, id: NodeId, m: &Material, k: f32) -> Vec<RigidPiece> {
    let Some(map) = tree.get(id).and_then(as_collider) else {
        return Vec::new();
    };
    let global = tree.global_transform(id);
    let mut rows = Vec::new();
    map.collision_rows(&mut |row, _| rows.push(row));
    rows.sort_unstable();
    let mut runs = Vec::new();
    for row in rows {
        map.collision_row_pieces(row, &mut runs);
    }
    runs.iter()
        .map(|piece| rigid_piece(piece, global, m, k).0)
        .collect()
}

/// A colliding piece after `global`, in metres.
fn rigid_piece(
    piece: &RowPiece,
    global: Affine2,
    m: &Material,
    k: f32,
) -> (RigidPiece, Option<GroundEdge>) {
    let r = piece.rect;
    let center = global.transform_point2(Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0));
    let shape = if piece.drop == [0.0; 2] {
        PieceShape::Box {
            half_size: (Vec2::new(r.w, r.h) * scale_of(&global) / 2.0).abs() * k,
            center: center * k,
            angle: 0.0,
        }
    } else {
        // A ramp (a SurfaceLayer2D's smooth surface): its hull.
        let mut points: Vec<Vec2> = Vec::with_capacity(4);
        for p in piece.corners() {
            let p = global.transform_point2(p) * k;
            if !points.iter().any(|q| q.distance_squared(p) < 1e-10) {
                points.push(p);
            }
        }
        PieceShape::Polygon { points }
    };
    // The top of ground, and one cell further where it goes on.
    let ground = piece.past.map(|past| {
        let to = |x: f32, drop: f32| global.transform_point2(Vec2::new(x, r.y + drop)) * k;
        let mut edge = GroundEdge {
            ends: [to(r.x, piece.drop[0]), to(r.x + r.w, piece.drop[1])],
            past: [
                piece.joined[0].then(|| to(r.x - 1.0, past[0])),
                piece.joined[1].then(|| to(r.x + r.w + 1.0, past[1])),
            ],
            under: [to(r.x, piece.under[0]), to(r.x + r.w, piece.under[1])],
        };
        if global.matrix2.determinant() < 0.0 {
            // Mirrored: left is right.
            edge.ends.reverse();
            edge.past.reverse();
            edge.under.reverse();
        }
        edge
    });
    let piece = RigidPiece {
        shape,
        density: m.density,
        friction: m.friction,
        restitution: m.restitution,
        layer: m.layer,
        mask: m.mask,
    };
    (piece, ground)
}

/// Give each carvable sprite that split off under a rigid body its own
/// rigid body (v0.5 wave 3). A `CarvableSprite` keeps its largest piece
/// and puts the others beside it, under the same body; here every
/// carvable child after the first moves into a copy of the body: the
/// same settings, place, turn and speeds, beside the body under its
/// parent. A body with a `mass` shares it out by the pieces' areas; one
/// without weighs its pieces by `density`. The new bodies' ids.
pub(crate) fn split_carved_bodies(tree: &mut NodeTree, order: &[NodeId]) -> Vec<NodeId> {
    let mut made = Vec::new();
    for &id in order {
        let Some(body) = tree.get_as::<RigidBody2D>(id) else {
            continue;
        };
        let sprites: Vec<NodeId> = tree
            .children(id)
            .iter()
            .copied()
            .filter(|c| tree.get_as::<CarvableSprite>(*c).is_some())
            .collect();
        if sprites.len() < 2 {
            continue;
        }
        let Some(parent) = tree.parent(id) else {
            continue;
        };
        let template = body.clone();
        let area = |tree: &NodeTree, s: NodeId| {
            tree.get_as::<CarvableSprite>(s)
                .map_or(0.0, |c| c.area() as f32)
        };
        let total: f32 = sprites.iter().map(|s| area(tree, *s)).sum();
        let mut kept_mass = template.mass;
        for &sprite in &sprites[1..] {
            let mut copy = template.clone();
            copy.pieces.clear();
            copy.pushes.clear();
            // Awake, so it keeps the body's speeds.
            copy.sleeping = false;
            if template.mass > 0.0 && total > 0.0 {
                copy.mass = template.mass * area(tree, sprite) / total;
                kept_mass -= copy.mass;
            }
            let base = crate::NodeName::name(&template).to_string();
            let mut n = 1;
            let name = loop {
                let name = format!("{base}_{n}");
                let taken = tree
                    .children(parent)
                    .iter()
                    .any(|c| tree.get(*c).is_some_and(|node| node.name() == name));
                if !taken {
                    break name;
                }
                n += 1;
            };
            let copy = copy.named(&name);
            let new_body = tree.insert(copy);
            if tree.attach(new_body, parent).is_err() || tree.reparent(sprite, new_body).is_err() {
                tree.remove(new_body);
                continue;
            }
            // The copy is in the body's groups (v0.5 P1): a game that
            // tags its wood finds every piece.
            for group in tree.groups_of(id).to_vec() {
                tree.add_to_group(new_body, &group);
            }
            made.push(new_body);
        }
        if template.mass > 0.0
            && let Some(b) = tree.get_as_mut::<RigidBody2D>(id)
        {
            b.mass = kept_mass.max(0.0);
        }
    }
    made
}
