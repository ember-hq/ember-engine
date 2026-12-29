//! Rigid bodies and joints (v0.5 P1, ADR-118), run by Ember's own physics
//! library through the `PhysicsServer`'s rigid world.
//!
//! - A [`RigidBody2D`] falls, rolls, stacks and bounces. Its shape is its
//!   [`CollisionShape2D`](super::CollisionShape2D) children (several make
//!   one compound body), plus any pieces code gives it with
//!   [`RigidBody2D::set_pieces`] (carving).
//! - A [`HingeJoint2D`] pins two bodies so they turn around the joint's
//!   place; a [`WeldJoint2D`] glues them. Either breaks when it carries
//!   more than `break_force` or `break_torque`, and emits [`JointBroken`].
//! - Static and kinematic bodies and solid tiles stop rigid bodies, as
//!   they stop each other.
//!
//! Places and speeds are in pixels, as everywhere in Ember; angles in
//! degrees. The physics runs in metres: the project's
//! `physics.pixels_per_metre` turns one into the other. Masses are in
//! kilograms, densities in kilograms per square metre, joint limits in
//! newtons and newton metres (real numbers work). Pushes from code
//! (`apply_impulse`, `apply_force`, `apply_torque`) are in pixel units:
//! an impulse of 100 on a 1 kg body adds 100 pixels a second.

use crate::{Node, NodeId};
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use glam::Vec2;

/// Emitted when a joint breaks: it carried more than its `break_force`
/// or `break_torque`. `joint` is the joint node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JointBroken {
    pub joint: NodeId,
}

/// A push queued by code, applied at the next physics step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Push {
    /// Pixel units: kg·px/s, at a world point (pixels) or the centre.
    Impulse(Vec2, Option<Vec2>),
    /// kg·px/s² for one step.
    Force(Vec2, Option<Vec2>),
    /// kg·px²/s² for one step.
    Torque(f32),
    /// kg·px²/s.
    TorqueImpulse(f32),
}

/// A body moved by the physics: gravity pulls it, it bounces off and
/// rests on other bodies, joints hold it, and code pushes it with
/// [`Self::apply_impulse`], [`Self::apply_force`] and
/// [`Self::apply_torque`]. Give it one or more `CollisionShape2D`
/// children.
///
/// It writes its place, turn, `linear_velocity`, `angular_velocity` and
/// `sleeping` back after every step. Setting any of them from code moves
/// it there (a teleport), sets its speed, or wakes it.
///
/// It emits `body_entered` / `body_exited` (as [`BodyEntered`] and
/// [`BodyExited`] with `area` set to the rigid body) when it starts and
/// stops touching another body or a tile map.
///
/// [`BodyEntered`]: super::BodyEntered
/// [`BodyExited`]: super::BodyExited
#[derive(Node, Debug, Clone)]
#[class_name = "RigidBody2D"]
pub struct RigidBody2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: hidden with everything under it, in the game and the editor.
    /// It still runs, moves and collides.
    #[export]
    pub visible: bool,
    /// The layers it sits on (bit n is layer n + 1).
    #[export]
    pub collision_layer: u32,
    /// The layers it collides with. Two rigid bodies collide when each one's
    /// mask holds the other's layer.
    #[export]
    pub collision_mask: u32,
    /// Its weight in kilograms. 0 works it out from its shapes and density.
    #[export]
    pub mass: f32,
    /// Kilograms per square metre of its shapes, when mass is 0. Water is
    /// about 1000 per metre of depth; 1 makes a 1 m square weigh 1 kg.
    #[export]
    pub density: f32,
    /// How much it grips: 0 is ice, 0.5 wood on wood, 1 rubber.
    #[export]
    pub friction: f32,
    /// How much it bounces: 0 does not, 1 bounces back as fast.
    #[export]
    pub restitution: f32,
    /// Slows its movement down over time, like air (per second).
    #[export]
    pub linear_damping: f32,
    /// Slows its spin down over time (per second).
    #[export]
    pub angular_damping: f32,
    /// How strongly gravity pulls it: 1 normal, 0 floats, -1 falls up.
    #[export]
    pub gravity_scale: f32,
    /// How it moves, in pixels a second. Set it to throw the body.
    #[export]
    pub linear_velocity: Vec2,
    /// How fast it spins, in degrees a second (clockwise on screen).
    #[export]
    pub angular_velocity: f32,
    /// On: it may fall asleep when it stops, which saves time. A push or a
    /// hit wakes it.
    #[export]
    pub can_sleep: bool,
    /// Asleep now. Set it off to wake the body; on to start it asleep.
    #[export]
    pub sleeping: bool,
    /// On: fast bodies never pass through other moving bodies (thrown
    /// axes, bullets). Against walls and floors it is always on.
    #[export]
    pub ccd: bool,
    /// On: it never turns.
    #[export]
    pub lock_rotation: bool,
    /// How much a `WindZone2D`'s wind pushes it (v0.5 W1): newtons per
    /// metre a second of wind. 0 (the default) does not feel the wind; a
    /// light crate takes about 0.5, a sheet or a leaf a few times more.
    #[export]
    pub wind_drag: f32,
    /// Pieces given by code (carving), in the body's own pixels: each a
    /// convex polygon of at most 8 corners.
    pub(crate) pieces: Vec<Vec<Vec2>>,
    pub(crate) pushes: Vec<Push>,
    /// As the rigid world has it, since its last step.
    pub(crate) weight: crate::matter_touch::Weight,
}

impl Default for RigidBody2D {
    fn default() -> Self {
        Self {
            name: "RigidBody2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            collision_layer: 1,
            collision_mask: 1,
            mass: 0.0,
            density: 1.0,
            friction: 0.6,
            restitution: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            can_sleep: true,
            sleeping: false,
            ccd: false,
            lock_rotation: false,
            wind_drag: 0.0,
            pieces: Vec::new(),
            pushes: Vec::new(),
            weight: Default::default(),
        }
    }
}

impl RigidBody2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Builder: turned by `degrees`.
    pub fn turned(mut self, degrees: f32) -> Self {
        self.transform.rotation = degrees.to_radians();
        self
    }

    /// Builder: `density` kilograms per square metre.
    pub fn with_density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    /// Builder: friction and bounce.
    pub fn with_material(mut self, friction: f32, restitution: f32) -> Self {
        self.friction = friction;
        self.restitution = restitution;
        self
    }

    /// Give the body these convex pieces (body-local pixels, at most 8
    /// corners each), on top of its `CollisionShape2D` children. The next
    /// physics step swaps them in at once and works the mass out again;
    /// the body keeps its place, turn and speed. Carving calls this.
    /// Pieces that are too small or too thin are left out.
    pub fn set_pieces(&mut self, pieces: Vec<Vec<Vec2>>) {
        self.pieces = pieces;
    }

    /// The pieces given by [`Self::set_pieces`].
    pub fn pieces(&self) -> &[Vec<Vec2>] {
        &self.pieces
    }

    /// Push it once, in pixel units (kg·px/s): an impulse of 100 on a 1 kg
    /// body adds 100 pixels a second. `at` is a world point (pixels); none
    /// pushes its centre of mass, so it does not spin.
    pub fn apply_impulse(&mut self, impulse: Vec2, at: Option<Vec2>) {
        self.pushes.push(Push::Impulse(impulse, at));
    }

    /// Push it during the next step (kg·px/s²). Call it every step for a
    /// steady push, like wind or a rocket.
    pub fn apply_force(&mut self, force: Vec2, at: Option<Vec2>) {
        self.pushes.push(Push::Force(force, at));
    }

    /// Turn it during the next step (kg·px²/s², clockwise when positive).
    pub fn apply_torque(&mut self, torque: f32) {
        self.pushes.push(Push::Torque(torque));
    }

    /// Spin it once (kg·px²/s, clockwise when positive).
    pub fn apply_torque_impulse(&mut self, impulse: f32) {
        self.pushes.push(Push::TorqueImpulse(impulse));
    }

    /// Asleep after the last step.
    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }
}

impl Node for RigidBody2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn visible(&self) -> bool {
        self.visible
    }
}

impl super::physics::CollisionObject2D for RigidBody2D {
    fn collision_layer(&self) -> u32 {
        self.collision_layer
    }
    fn collision_mask(&self) -> u32 {
        self.collision_mask
    }
    fn set_collision_layer(&mut self, layer: u32) {
        self.collision_layer = layer;
    }
    fn set_collision_mask(&mut self, mask: u32) {
        self.collision_mask = mask;
    }
}

/// What both joints share.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct JointLink {
    pub node_a: String,
    pub node_b: String,
    pub collide_connected: bool,
    pub break_force: f32,
    pub break_torque: f32,
    pub broken: bool,
}

/// The joint nodes, as the physics step reads them.
pub(crate) trait Joint2D {
    fn link(&self) -> JointLink;
    fn kind(&self) -> ember_servers::physics::RigidJointKind;
    fn set_reading(&mut self, force: f32, torque: f32, angle: f32);
    fn set_broken(&mut self);
}

const JOINT_SIZE: f32 = 8.0;

macro_rules! joint_common {
    ($t:ty) => {
        impl $t {
            pub fn named(mut self, name: &str) -> Self {
                self.name = name.into();
                self
            }

            pub fn at(mut self, position: Vec2) -> Self {
                self.transform.position = position;
                self
            }

            /// Builder: join the nodes at these paths (from the joint).
            /// An empty `a` pins `b` to the world.
            pub fn between(mut self, a: &str, b: &str) -> Self {
                self.node_a = a.into();
                self.node_b = b.into();
                self
            }

            /// Builder: break above `force` newtons or `torque` newton
            /// metres (0: never).
            pub fn breaking_at(mut self, force: f32, torque: f32) -> Self {
                self.break_force = force;
                self.break_torque = torque;
                self
            }

            /// The force it carried in the last step, in newtons.
            pub fn force(&self) -> f32 {
                self.force
            }

            /// The torque it carried in the last step, in newton metres.
            pub fn torque(&self) -> f32 {
                self.torque
            }

            /// It broke (or `broken` was set). It holds nothing then.
            pub fn is_broken(&self) -> bool {
                self.broken
            }
        }

        impl Node for $t {
            fn wants_process(&self) -> bool {
                false
            }
            fn wants_physics_process(&self) -> bool {
                false
            }
            fn visible(&self) -> bool {
                self.visible
            }
            fn local_bounds(&self) -> Option<Rect> {
                Some(Rect::new(
                    -JOINT_SIZE / 2.0,
                    -JOINT_SIZE / 2.0,
                    JOINT_SIZE,
                    JOINT_SIZE,
                ))
            }
        }
    };
}

/// Pins two bodies together at its place: they turn around it, like a
/// door on its hinge or a felled tree on its stump. `node_a` and `node_b`
/// are paths from the joint to the two bodies (a `RigidBody2D`,
/// `StaticBody2D` or `KinematicBody2D`); an empty `node_a` pins `node_b`
/// to the world.
///
/// With `limit_enabled` the angle between them stays from `lower_angle`
/// to `upper_angle` (degrees, from where they started; clockwise is
/// positive). With `motor_enabled` it turns at `motor_speed` with at most
/// `max_motor_torque`; a speed of 0 makes the motor a brake (a tree's
/// bending hinge). It breaks when it carries more than `break_force` or
/// `break_torque` (0: never) and emits `broken`.
#[derive(Node, Debug, Clone)]
#[class_name = "HingeJoint2D"]
pub struct HingeJoint2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: hidden with everything under it, in the game and the editor.
    /// It still runs, moves and collides.
    #[export]
    pub visible: bool,
    /// The path from the joint to the first body. Empty pins node_b to the
    /// world.
    #[export]
    pub node_a: String,
    /// The path from the joint to the second body.
    #[export]
    pub node_b: String,
    /// On: the two bodies still bump into each other.
    #[export]
    pub collide_connected: bool,
    /// On: the angle between the bodies stays between lower_angle and
    /// upper_angle.
    #[export]
    pub limit_enabled: bool,
    /// The smallest angle, in degrees from where they started.
    #[export]
    pub lower_angle: f32,
    /// The largest angle, in degrees from where they started.
    #[export]
    pub upper_angle: f32,
    /// On: a motor turns the bodies at motor_speed.
    #[export]
    pub motor_enabled: bool,
    /// The motor's speed in degrees a second. 0 makes it a brake.
    #[export]
    pub motor_speed: f32,
    /// The most the motor can turn, in newton metres.
    #[export]
    pub max_motor_torque: f32,
    /// It breaks when pulled harder than this, in newtons. 0 never breaks.
    #[export]
    pub break_force: f32,
    /// It breaks when twisted harder than this, in newton metres. 0 never
    /// breaks.
    #[export]
    pub break_torque: f32,
    /// On: broken, holding nothing. Set it off to join the bodies again.
    #[export]
    pub broken: bool,
    pub(crate) force: f32,
    pub(crate) torque: f32,
    pub(crate) angle: f32,
}

impl Default for HingeJoint2D {
    fn default() -> Self {
        Self {
            name: "HingeJoint2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            node_a: String::new(),
            node_b: String::new(),
            collide_connected: false,
            limit_enabled: false,
            lower_angle: 0.0,
            upper_angle: 0.0,
            motor_enabled: false,
            motor_speed: 0.0,
            max_motor_torque: 0.0,
            break_force: 0.0,
            break_torque: 0.0,
            broken: false,
            force: 0.0,
            torque: 0.0,
            angle: 0.0,
        }
    }
}

joint_common!(HingeJoint2D);

impl HingeJoint2D {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder: keep the angle between `lower` and `upper` degrees.
    pub fn with_limits(mut self, lower: f32, upper: f32) -> Self {
        self.limit_enabled = true;
        self.lower_angle = lower;
        self.upper_angle = upper;
        self
    }

    /// Builder: a motor at `speed` degrees a second, at most `max_torque`
    /// newton metres.
    pub fn with_motor(mut self, speed: f32, max_torque: f32) -> Self {
        self.motor_enabled = true;
        self.motor_speed = speed;
        self.max_motor_torque = max_torque;
        self
    }

    /// The angle between the bodies after the last step, in degrees from
    /// where they started.
    pub fn angle(&self) -> f32 {
        self.angle
    }
}

impl Joint2D for HingeJoint2D {
    fn link(&self) -> JointLink {
        JointLink {
            node_a: self.node_a.clone(),
            node_b: self.node_b.clone(),
            collide_connected: self.collide_connected,
            break_force: self.break_force,
            break_torque: self.break_torque,
            broken: self.broken,
        }
    }

    fn kind(&self) -> ember_servers::physics::RigidJointKind {
        ember_servers::physics::RigidJointKind::Hinge {
            limits: self
                .limit_enabled
                .then(|| (self.lower_angle.to_radians(), self.upper_angle.to_radians())),
            motor: self.motor_enabled.then(|| {
                (
                    self.motor_speed.to_radians(),
                    self.max_motor_torque.max(0.0),
                )
            }),
        }
    }

    fn set_reading(&mut self, force: f32, torque: f32, angle: f32) {
        self.force = force;
        self.torque = torque;
        self.angle = angle.to_degrees();
    }

    fn set_broken(&mut self) {
        self.broken = true;
    }
}

/// Glues two bodies together at its place, so they move as one until it
/// breaks: a branch on a trunk, a plank nailed to a post. `node_a` and
/// `node_b` are paths from the joint to the bodies; an empty `node_a`
/// glues `node_b` to the world. `stiffness` 0 is rigid; above 0 it bends
/// like a spring (hertz) with `damping`. It breaks when it carries more
/// than `break_force` or `break_torque` (0: never) and emits `broken`.
#[derive(Node, Debug, Clone)]
#[class_name = "WeldJoint2D"]
pub struct WeldJoint2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Off: hidden with everything under it, in the game and the editor.
    /// It still runs, moves and collides.
    #[export]
    pub visible: bool,
    /// The path from the joint to the first body. Empty glues node_b to the
    /// world.
    #[export]
    pub node_a: String,
    /// The path from the joint to the second body.
    #[export]
    pub node_b: String,
    /// On: the two bodies still bump into each other.
    #[export]
    pub collide_connected: bool,
    /// 0 is rigid. Above 0 it bends like a spring, this many times a second.
    #[export]
    pub stiffness: f32,
    /// How fast a bending weld stops wobbling: 0 never, 1 at once.
    #[export]
    pub damping: f32,
    /// It breaks when pulled harder than this, in newtons. 0 never breaks.
    #[export]
    pub break_force: f32,
    /// It breaks when twisted harder than this, in newton metres. 0 never
    /// breaks.
    #[export]
    pub break_torque: f32,
    /// On: broken, holding nothing. Set it off to glue the bodies again.
    #[export]
    pub broken: bool,
    pub(crate) force: f32,
    pub(crate) torque: f32,
}

impl Default for WeldJoint2D {
    fn default() -> Self {
        Self {
            name: "WeldJoint2D".into(),
            transform: Transform2D::IDENTITY,
            visible: true,
            node_a: String::new(),
            node_b: String::new(),
            collide_connected: false,
            stiffness: 0.0,
            damping: 0.0,
            break_force: 0.0,
            break_torque: 0.0,
            broken: false,
            force: 0.0,
            torque: 0.0,
        }
    }
}

joint_common!(WeldJoint2D);

impl WeldJoint2D {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Joint2D for WeldJoint2D {
    fn link(&self) -> JointLink {
        JointLink {
            node_a: self.node_a.clone(),
            node_b: self.node_b.clone(),
            collide_connected: self.collide_connected,
            break_force: self.break_force,
            break_torque: self.break_torque,
            broken: self.broken,
        }
    }

    fn kind(&self) -> ember_servers::physics::RigidJointKind {
        ember_servers::physics::RigidJointKind::Weld {
            stiffness: self.stiffness.max(0.0),
            damping: self.damping.max(0.0),
        }
    }

    fn set_reading(&mut self, force: f32, torque: f32, _angle: f32) {
        self.force = force;
        self.torque = torque;
    }

    fn set_broken(&mut self) {
        self.broken = true;
    }
}

/// `node` as a joint, if it is one.
pub(crate) fn as_joint(node: &dyn Node) -> Option<&dyn Joint2D> {
    let any = node.as_any();
    if let Some(j) = any.downcast_ref::<HingeJoint2D>() {
        return Some(j);
    }
    any.downcast_ref::<WeldJoint2D>().map(|j| j as &dyn Joint2D)
}

/// `node` as a joint to change, if it is one.
pub(crate) fn as_joint_mut(node: &mut dyn Node) -> Option<&mut dyn Joint2D> {
    if node.as_any().is::<HingeJoint2D>() {
        return node
            .as_any_mut()
            .downcast_mut::<HingeJoint2D>()
            .map(|j| j as &mut dyn Joint2D);
    }
    node.as_any_mut()
        .downcast_mut::<WeldJoint2D>()
        .map(|j| j as &mut dyn Joint2D)
}
