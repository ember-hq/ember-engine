//! Rigid bodies behind the physics server (v0.5 P1, ADR-118): bodies that
//! fall, roll, stack and swing on joints, run by Ember's own library,
//! `ember-physics`.
//!
//! [`RigidServer`] works in **metres**, kilograms, seconds and radians; the
//! scene layer turns pixels into metres with the project's
//! `physics.pixels_per_metre`. Handles are plain `u64`s that stay unique
//! while the world lives: a stale one is ignored. The maths types are
//! glam's; `ember-physics` keeps its own and they are converted here only.
//!
//! [`RigidServer::replace_shapes`] is the stable entry for carving (C1):
//! it swaps all of a body's pieces at once and the body does not jump.

use ember_physics::Vec2 as PVec2;
use ember_physics::ember as phys;
use glam::Vec2;

/// How a rigid body moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RigidKind {
    /// Never moves by itself; may be placed by hand.
    #[default]
    Static,
    /// Moved by code; pushes dynamic bodies.
    Kinematic,
    /// Moved by the simulation.
    Dynamic,
}

/// A body's settings. Metres, radians, per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidBodyDef {
    pub kind: RigidKind,
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub can_sleep: bool,
    pub awake: bool,
    /// Continuous collision against moving bodies too (fast bodies).
    pub ccd: bool,
    pub fixed_rotation: bool,
}

impl Default for RigidBodyDef {
    fn default() -> Self {
        Self {
            kind: RigidKind::Static,
            position: Vec2::ZERO,
            angle: 0.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            can_sleep: true,
            awake: true,
            ccd: false,
            fixed_rotation: false,
        }
    }
}

/// A piece's form, in the body's own space (metres).
#[derive(Debug, Clone, PartialEq)]
pub enum PieceShape {
    /// A box `half_size` from `center`, turned by `angle`.
    Box {
        half_size: Vec2,
        center: Vec2,
        angle: f32,
    },
    Circle {
        center: Vec2,
        radius: f32,
    },
    /// The segment `a`–`b` grown by `radius`.
    Capsule {
        a: Vec2,
        b: Vec2,
        radius: f32,
    },
    /// A convex polygon: the hull of at most [`MAX_POLYGON_CORNERS`]
    /// points.
    Polygon {
        points: Vec<Vec2>,
    },
}

/// The most corners one polygon piece may have.
pub const MAX_POLYGON_CORNERS: usize = phys::MAX_CORNERS;

/// One convex piece of a body, with its material and layers.
#[derive(Debug, Clone, PartialEq)]
pub struct RigidPiece {
    pub shape: PieceShape,
    /// Kilograms per square metre.
    pub density: f32,
    pub friction: f32,
    pub restitution: f32,
    pub layer: u32,
    pub mask: u32,
}

/// The top of a piece of ground, in the body's own space (metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundEdge {
    /// Its ends, left to right as seen from above the ground.
    pub ends: [Vec2; 2],
    /// The next point of the surface past each end; `None`: an open side.
    pub past: [Option<Vec2>; 2],
    /// Where the ground past each end ends, straight under that end: lower
    /// down the side is a wall.
    pub under: [Vec2; 2],
}

impl RigidPiece {
    /// `shape` with density 1, friction 0.6, no bounce, layer and mask 1.
    pub fn new(shape: PieceShape) -> Self {
        Self {
            shape,
            density: 1.0,
            friction: 0.6,
            restitution: 0.0,
            layer: 1,
            mask: 1,
        }
    }
}

/// What a joint is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RigidJointKind {
    /// Turns around the anchor. `limits` in radians from where it started;
    /// `motor` is `(speed in radians a second, max torque in N·m)`.
    Hinge {
        limits: Option<(f32, f32)>,
        motor: Option<(f32, f32)>,
    },
    /// Glued at the anchor; `stiffness` 0 is rigid, else hertz.
    Weld { stiffness: f32, damping: f32 },
}

/// A joint between bodies `a` and `b` at `anchor` (world, metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidJointDef {
    pub a: u64,
    pub b: u64,
    pub anchor: Vec2,
    pub kind: RigidJointKind,
    pub collide_connected: bool,
    /// Newtons; `f32::INFINITY` or 0 never breaks.
    pub break_force: f32,
    /// Newton metres; `f32::INFINITY` or 0 never breaks.
    pub break_torque: f32,
}

/// Where a body is and how it moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidState {
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    pub awake: bool,
}

/// What happened in a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RigidEvent {
    /// Bodies `a < b` started touching.
    ContactBegan { a: u64, b: u64 },
    /// Bodies `a < b` stopped touching, or one went.
    ContactEnded { a: u64, b: u64 },
    /// A joint passed its break limit and was removed.
    JointBroken {
        joint: u64,
        a: u64,
        b: u64,
        force: f32,
        torque: f32,
    },
}

/// Rigid bodies, their pieces and joints, in metres.
pub trait RigidServer {
    fn set_gravity(&mut self, gravity: Vec2);
    /// A new body with no pieces; never 0.
    fn create_body(&mut self, def: &RigidBodyDef) -> u64;
    /// Removes the body, its pieces and its joints.
    fn destroy_body(&mut self, body: u64);
    fn has_body(&self, body: u64) -> bool;
    /// Swap all of `body`'s pieces for `pieces` and work its mass out once.
    /// It keeps its place, turn and speed (no jump). Returns how many
    /// pieces were refused (too small, too thin, too many corners).
    fn replace_shapes(&mut self, body: u64, pieces: &[RigidPiece]) -> usize;
    /// [`replace_shapes`](Self::replace_shapes) for solid ground: a box or
    /// polygon that is one of many pieces of it comes with its top, so that
    /// nothing catches where two pieces meet.
    fn replace_ground(&mut self, body: u64, pieces: &[(RigidPiece, Option<GroundEdge>)]) -> usize {
        let pieces: Vec<RigidPiece> = pieces.iter().map(|(p, _)| p.clone()).collect();
        self.replace_shapes(body, &pieces)
    }
    /// Change damping, gravity scale, sleep, CCD and fixed rotation (not
    /// kind, place or speed).
    fn set_settings(&mut self, body: u64, def: &RigidBodyDef);
    /// The body weighs `mass` kg whatever its density (0: from density).
    fn set_mass(&mut self, body: u64, mass: f32);
    fn mass(&self, body: u64) -> f32;
    /// Put the body somewhere at once.
    fn teleport(&mut self, body: u64, position: Vec2, angle: f32);
    /// Move a kinematic body there over the next `dt`, pushing what is in
    /// the way.
    fn move_kinematic(&mut self, body: u64, position: Vec2, angle: f32, dt: f32);
    fn set_velocity(&mut self, body: u64, linear: Vec2, angular: f32);
    fn set_awake(&mut self, body: u64, awake: bool);
    fn state(&self, body: u64) -> Option<RigidState>;
    /// How hard it is to turn, about its centre of mass (kg·m²).
    fn inertia(&self, _body: u64) -> f32 {
        0.0
    }
    /// Its centre of mass in the world: what it turns about.
    fn centre(&self, body: u64) -> Option<Vec2> {
        self.state(body).map(|s| s.position)
    }
    /// Newton seconds at `point` (world) or the centre of mass.
    fn apply_impulse(&mut self, body: u64, impulse: Vec2, point: Option<Vec2>);
    /// Newtons for the next step, at `point` (world) or the centre of mass.
    fn apply_force(&mut self, body: u64, force: Vec2, point: Option<Vec2>);
    fn apply_torque(&mut self, body: u64, torque: f32);
    fn apply_angular_impulse(&mut self, body: u64, impulse: f32);
    /// `None` if either body is gone.
    fn create_joint(&mut self, def: &RigidJointDef) -> Option<u64>;
    fn destroy_joint(&mut self, joint: u64);
    fn has_joint(&self, joint: u64) -> bool;
    fn set_joint_break(&mut self, joint: u64, force: f32, torque: f32);
    /// Change a joint's limits, motor or springiness in place, keeping
    /// where its angle counts from and waking its bodies. `false` when
    /// it cannot (another kind of joint, or gone): then make a new one.
    fn set_joint_kind(&mut self, _joint: u64, _kind: RigidJointKind) -> bool {
        false
    }
    /// Newtons carried in the last step.
    fn joint_force(&self, joint: u64) -> f32;
    /// Newton metres carried in the last step.
    fn joint_torque(&self, joint: u64) -> f32;
    /// A hinge's angle from where it started (radians).
    fn joint_angle(&self, joint: u64) -> f32;
    /// Move on by `dt` in `sub_steps` sub-steps; then breakable joints are
    /// checked and contact events gathered.
    fn step(&mut self, dt: f32, sub_steps: u32);
    fn drain_events(&mut self) -> Vec<RigidEvent>;
    fn body_count(&self) -> usize;
    /// Same inputs, same hash, on every machine and on the web.
    fn state_hash(&self) -> u64;
}

fn to_p(v: Vec2) -> PVec2 {
    PVec2::new(v.x, v.y)
}

fn from_p(v: PVec2) -> Vec2 {
    Vec2::new(v.x, v.y)
}

fn body_settings(def: &RigidBodyDef) -> phys::BodySettings {
    phys::BodySettings {
        kind: match def.kind {
            RigidKind::Static => phys::BodyKind::Static,
            RigidKind::Kinematic => phys::BodyKind::Kinematic,
            RigidKind::Dynamic => phys::BodyKind::Dynamic,
        },
        position: to_p(def.position),
        angle: def.angle,
        linear_velocity: to_p(def.linear_velocity),
        angular_velocity: def.angular_velocity,
        linear_damping: def.linear_damping,
        angular_damping: def.angular_damping,
        gravity_scale: def.gravity_scale,
        can_sleep: def.can_sleep,
        awake: def.awake,
        bullet: def.ccd,
        fixed_rotation: def.fixed_rotation,
        user: 0,
    }
}

fn piece(p: &RigidPiece) -> phys::Piece {
    let geometry = match &p.shape {
        PieceShape::Box {
            half_size,
            center,
            angle,
        } => phys::Geometry::Box {
            half_size: to_p(*half_size),
            center: to_p(*center),
            angle: *angle,
        },
        PieceShape::Circle { center, radius } => phys::Geometry::Circle {
            center: to_p(*center),
            radius: *radius,
        },
        PieceShape::Capsule { a, b, radius } => phys::Geometry::Capsule {
            a: to_p(*a),
            b: to_p(*b),
            radius: *radius,
        },
        PieceShape::Polygon { points } => phys::Geometry::Polygon {
            points: points.iter().map(|v| to_p(*v)).collect(),
            radius: 0.0,
        },
    };
    phys::Piece {
        geometry,
        material: phys::Material {
            density: p.density,
            friction: p.friction,
            restitution: p.restitution,
        },
        layer: p.layer,
        mask: p.mask,
    }
}

/// [`RigidServer`] on `ember-physics` (ADR-118). Y points wherever the
/// gravity says: Ember gives it `(0, 9.81)`, down the screen.
pub struct EmberRigid {
    world: phys::PhysicsWorld,
}

impl Default for EmberRigid {
    fn default() -> Self {
        Self::new(Vec2::new(0.0, 9.81))
    }
}

impl EmberRigid {
    pub fn new(gravity: Vec2) -> Self {
        Self {
            world: phys::PhysicsWorld::new(to_p(gravity)),
        }
    }

    /// The library's own world, for what the server does not wrap.
    pub fn world(&self) -> &phys::PhysicsWorld {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut phys::PhysicsWorld {
        &mut self.world
    }
}

/// The physics crate's joint kind for `kind`.
fn joint_kind(kind: RigidJointKind) -> phys::JointKind {
    match kind {
        RigidJointKind::Hinge { limits, motor } => phys::JointKind::Revolute {
            limits,
            motor: motor.map(|(speed, max_torque)| phys::Motor { speed, max_torque }),
        },
        RigidJointKind::Weld { stiffness, damping } => phys::JointKind::Weld { stiffness, damping },
    }
}

impl RigidServer for EmberRigid {
    fn set_gravity(&mut self, gravity: Vec2) {
        self.world.set_gravity(to_p(gravity));
    }

    fn create_body(&mut self, def: &RigidBodyDef) -> u64 {
        self.world.create_body(&body_settings(def))
    }

    fn destroy_body(&mut self, body: u64) {
        self.world.destroy_body(body);
    }

    fn has_body(&self, body: u64) -> bool {
        self.world.has_body(body)
    }

    fn replace_shapes(&mut self, body: u64, pieces: &[RigidPiece]) -> usize {
        let pieces: Vec<phys::Piece> = pieces.iter().map(piece).collect();
        self.world.replace_shapes(body, &pieces)
    }

    fn replace_ground(&mut self, body: u64, pieces: &[(RigidPiece, Option<GroundEdge>)]) -> usize {
        let pieces: Vec<(phys::Piece, Option<phys::GroundEdge>)> = pieces
            .iter()
            .map(|(p, g)| {
                let edge = g.map(|g| phys::GroundEdge {
                    ends: g.ends.map(to_p),
                    past: g.past.map(|p| p.map(to_p)),
                    under: g.under.map(to_p),
                });
                (piece(p), edge)
            })
            .collect();
        self.world.replace_ground_shapes(body, &pieces)
    }

    fn set_settings(&mut self, body: u64, def: &RigidBodyDef) {
        self.world.set_settings(body, &body_settings(def));
    }

    fn set_mass(&mut self, body: u64, mass: f32) {
        self.world.set_mass(body, mass);
    }

    fn mass(&self, body: u64) -> f32 {
        self.world.mass(body)
    }

    fn teleport(&mut self, body: u64, position: Vec2, angle: f32) {
        self.world.set_transform(body, to_p(position), angle);
    }

    fn move_kinematic(&mut self, body: u64, position: Vec2, angle: f32, dt: f32) {
        self.world.move_kinematic(body, to_p(position), angle, dt);
    }

    fn set_velocity(&mut self, body: u64, linear: Vec2, angular: f32) {
        self.world.set_velocity(body, to_p(linear), angular);
    }

    fn set_awake(&mut self, body: u64, awake: bool) {
        self.world.set_awake(body, awake);
    }

    fn state(&self, body: u64) -> Option<RigidState> {
        self.world.state(body).map(|s| RigidState {
            position: from_p(s.position),
            angle: s.angle,
            linear_velocity: from_p(s.linear_velocity),
            angular_velocity: s.angular_velocity,
            awake: s.awake,
        })
    }

    fn inertia(&self, body: u64) -> f32 {
        self.world.inertia(body)
    }

    fn centre(&self, body: u64) -> Option<Vec2> {
        self.world.center_of_mass(body).map(from_p)
    }

    fn apply_impulse(&mut self, body: u64, impulse: Vec2, point: Option<Vec2>) {
        self.world
            .apply_impulse(body, to_p(impulse), point.map(to_p));
    }

    fn apply_force(&mut self, body: u64, force: Vec2, point: Option<Vec2>) {
        self.world.apply_force(body, to_p(force), point.map(to_p));
    }

    fn apply_torque(&mut self, body: u64, torque: f32) {
        self.world.apply_torque(body, torque);
    }

    fn apply_angular_impulse(&mut self, body: u64, impulse: f32) {
        self.world.apply_angular_impulse(body, impulse);
    }

    fn create_joint(&mut self, def: &RigidJointDef) -> Option<u64> {
        let kind = joint_kind(def.kind);
        self.world.create_joint(&phys::JointSettings {
            a: def.a,
            b: def.b,
            anchor: to_p(def.anchor),
            kind,
            collide_connected: def.collide_connected,
            break_force: def.break_force,
            break_torque: def.break_torque,
        })
    }

    fn destroy_joint(&mut self, joint: u64) {
        self.world.destroy_joint(joint);
    }

    fn has_joint(&self, joint: u64) -> bool {
        self.world.has_joint(joint)
    }

    fn set_joint_break(&mut self, joint: u64, force: f32, torque: f32) {
        self.world.set_joint_break(joint, force, torque);
    }

    fn set_joint_kind(&mut self, joint: u64, kind: RigidJointKind) -> bool {
        self.world.set_joint_kind(joint, joint_kind(kind))
    }

    fn joint_force(&self, joint: u64) -> f32 {
        self.world.joint_force(joint)
    }

    fn joint_torque(&self, joint: u64) -> f32 {
        self.world.joint_torque(joint)
    }

    fn joint_angle(&self, joint: u64) -> f32 {
        self.world.joint_angle(joint)
    }

    fn step(&mut self, dt: f32, sub_steps: u32) {
        self.world.step(dt, sub_steps);
    }

    fn drain_events(&mut self) -> Vec<RigidEvent> {
        self.world
            .drain_events()
            .into_iter()
            .map(|e| match e {
                phys::Event::ContactBegan { a, b } => RigidEvent::ContactBegan { a, b },
                phys::Event::ContactEnded { a, b } => RigidEvent::ContactEnded { a, b },
                phys::Event::JointBroken {
                    joint,
                    a,
                    b,
                    force,
                    torque,
                } => RigidEvent::JointBroken {
                    joint,
                    a,
                    b,
                    force,
                    torque,
                },
            })
            .collect()
    }

    fn body_count(&self) -> usize {
        self.world.body_count()
    }

    fn state_hash(&self) -> u64 {
        self.world.state_hash()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_falls_down_the_screen_and_lands_on_the_floor() {
        let mut r = EmberRigid::default();
        let floor = r.create_body(&RigidBodyDef {
            position: Vec2::new(0.0, 5.0),
            ..RigidBodyDef::default()
        });
        r.replace_shapes(
            floor,
            &[RigidPiece::new(PieceShape::Box {
                half_size: Vec2::new(10.0, 0.5),
                center: Vec2::ZERO,
                angle: 0.0,
            })],
        );
        let b = r.create_body(&RigidBodyDef {
            kind: RigidKind::Dynamic,
            ..RigidBodyDef::default()
        });
        let refused = r.replace_shapes(
            b,
            &[RigidPiece::new(PieceShape::Polygon {
                points: vec![
                    Vec2::new(-0.5, -0.5),
                    Vec2::new(0.5, -0.5),
                    Vec2::new(0.5, 0.5),
                    Vec2::new(-0.5, 0.5),
                ],
            })],
        );
        assert_eq!(refused, 0);
        assert!((r.mass(b) - 1.0).abs() < 1e-4);
        let mut began = false;
        for _ in 0..180 {
            r.step(1.0 / 60.0, 4);
            began |= r
                .drain_events()
                .iter()
                .any(|e| matches!(e, RigidEvent::ContactBegan { .. }));
        }
        let s = r.state(b).unwrap();
        assert!((s.position.y - 4.0).abs() < 0.02, "{s:?}");
        assert!(began);
    }
}
