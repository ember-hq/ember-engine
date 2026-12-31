//! Ember's side of the library (ADR-118): one [`PhysicsWorld`] with plain
//! `u64` handles, built on the Box2D port below it.
//!
//! What it adds on top of the port:
//!
//! - **Compound bodies**: a body holds any number of [`Piece`]s (boxes,
//!   circles, capsules, convex polygons of at most 8 corners).
//! - **Shape swaps that keep the body still**: [`PhysicsWorld::replace_shapes`]
//!   drops a body's pieces and adds new ones, then works the mass out once.
//!   The body keeps its place, turn and speed (carving uses it).
//! - **Breakable joints, checked by Ember**: after each step every joint with
//!   a `break_force` or `break_torque` reads its reaction and is removed when
//!   it passes the limit ([`Event::JointBroken`]). The port's own joint break
//!   event fires too early (the v0.5 physics benchmark), so it is never used.
//! - **Contacts per pair of bodies**: [`Event::ContactBegan`] when two bodies
//!   start touching, [`Event::ContactEnded`] when the last of their pieces stop.
//!   A shape swap in between sends nothing.
//!
//! Units are metres, kilograms and seconds; angles are radians. The world
//! has no "up": gravity is whatever vector you give it.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::{
    body_apply_angular_impulse, body_apply_force, body_apply_force_to_center,
    body_apply_linear_impulse, body_apply_linear_impulse_to_center, body_apply_mass_from_shapes,
    body_apply_torque, body_enable_sleep, body_get_angular_velocity, body_get_linear_velocity,
    body_get_mass, body_get_mass_data, body_get_position, body_get_rotation, body_get_type,
    body_get_world_center, body_is_awake, body_is_valid, body_set_angular_damping,
    body_set_angular_velocity, body_set_awake, body_set_bullet, body_set_gravity_scale,
    body_set_linear_damping, body_set_linear_velocity, body_set_mass_data, body_set_motion_locks,
    body_set_target_transform, body_set_transform, create_body, destroy_body,
};
use crate::collision::{Capsule, ChainSegment, Circle, GroundTop, Polygon, Segment};
use crate::core::NULL_INDEX;
use crate::geometry::{make_offset_box, make_polygon};
use crate::hull::compute_hull;
use crate::id::{BodyId, JointId, ShapeId};
use crate::joint::{
    create_revolute_joint, create_weld_joint, destroy_joint, joint_get_constraint_force,
    joint_get_constraint_torque, joint_get_type, joint_is_valid, joint_wake_bodies,
};
use crate::math_functions::{
    Rot, Transform, VEC2_ZERO, Vec2, add, inv_rotate_vector, inv_transform_point, left_perp,
    length, make_rot, rot_get_angle, sub, to_pos,
};
use crate::revolute_joint::revolute_joint_get_angle;
use crate::shape::{
    create_capsule_shape, create_circle_shape, create_polygon_shape, destroy_shape,
    get_shape_index, shape_get_body, shape_is_valid,
};
use crate::types::{
    BodyType, MotionLocks, default_body_def, default_revolute_joint_def, default_shape_def,
    default_weld_joint_def, default_world_def,
};
use crate::world::{World, world_get_contact_events, world_set_gravity, world_step};

/// The most corners one polygon piece may have (Box2D's limit).
pub const MAX_CORNERS: usize = crate::hull::MAX_POLYGON_VERTICES;

/// How a body moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BodyKind {
    /// Never moves by itself (floors, walls). It can be placed by hand.
    #[default]
    Static,
    /// Moves where code puts it, pushing dynamic bodies out of the way.
    Kinematic,
    /// Moved by the simulation: gravity, contacts, joints, impulses.
    Dynamic,
}

/// What a new body starts with. Positions in metres, angles in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodySettings {
    pub kind: BodyKind,
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    /// Slows the body down over time (air drag), per second.
    pub linear_damping: f32,
    pub angular_damping: f32,
    /// 1 falls normally, 0 floats, 2 falls twice as hard.
    pub gravity_scale: f32,
    /// The body may fall asleep when it stops moving (saves time).
    pub can_sleep: bool,
    /// Starts awake.
    pub awake: bool,
    /// Continuous collision against other moving bodies too (fast
    /// bullets, thrown axes). Against static bodies it is always on.
    pub bullet: bool,
    /// Never turns.
    pub fixed_rotation: bool,
    /// Kept for the caller (Ember stores nothing here).
    pub user: u64,
}

impl Default for BodySettings {
    fn default() -> Self {
        Self {
            kind: BodyKind::Static,
            position: VEC2_ZERO,
            angle: 0.0,
            linear_velocity: VEC2_ZERO,
            angular_velocity: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            can_sleep: true,
            awake: true,
            bullet: false,
            fixed_rotation: false,
            user: 0,
        }
    }
}

/// A piece's form, in the body's own space (metres).
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// A box `half_size` from its centre, turned by `angle`.
    Box {
        half_size: Vec2,
        center: Vec2,
        angle: f32,
    },
    Circle {
        center: Vec2,
        radius: f32,
    },
    /// A rounded stick: the segment `a`–`b` grown by `radius`.
    Capsule {
        a: Vec2,
        b: Vec2,
        radius: f32,
    },
    /// The convex hull of `points` (at most [`MAX_CORNERS`]), with corners
    /// rounded by `radius` (0 for sharp ones).
    Polygon {
        points: Vec<Vec2>,
        radius: f32,
    },
}

/// How a piece feels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// Kilograms per square metre. The body's mass is the sum of its
    /// pieces' area times density.
    pub density: f32,
    /// 0 is ice, 0.6 wood on wood, 1 rubber.
    pub friction: f32,
    /// Bounce: 0 does not bounce, 1 bounces back as fast.
    pub restitution: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            density: 1.0,
            friction: 0.6,
            restitution: 0.0,
        }
    }
}

/// One convex piece of a body.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub geometry: Geometry,
    pub material: Material,
    /// The layers the piece sits on (bit n is layer n + 1).
    pub layer: u32,
    /// The layers it collides with. Two pieces collide when each one's
    /// mask holds the other's layer.
    pub mask: u32,
}

/// The top of a piece of ground and where the ground goes on beside it, so
/// that nothing catches on the side between two pieces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundEdge {
    /// The ends of the top: with its solid side on the right hand as one goes
    /// from the first to the second, in a world whose y points down.
    pub ends: [Vec2; 2],
    /// The next point of the surface past each end. `None`: an open side.
    pub past: [Option<Vec2>; 2],
    /// Where the ground past each end ends, straight under that end. A side
    /// that goes on further down is open there: the wall of a cave.
    pub under: [Vec2; 2],
}

impl GroundEdge {
    fn top(&self) -> GroundTop {
        let [a, b] = self.ends;
        // An open side is a corner, straight down from the top.
        let down = left_perp(sub(b, a));
        GroundTop {
            top: ChainSegment {
                ghost1: self.past[0].unwrap_or(add(a, down)),
                segment: Segment {
                    point1: a,
                    point2: b,
                },
                ghost2: self.past[1].unwrap_or(add(b, down)),
                chain_id: NULL_INDEX,
            },
            joined: self.past.map(|p| p.is_some()),
            under: self.under,
        }
    }
}

impl Piece {
    /// `geometry` with the default material, on layer 1, colliding with
    /// layer 1.
    pub fn new(geometry: Geometry) -> Self {
        Self {
            geometry,
            material: Material::default(),
            layer: 1,
            mask: 1,
        }
    }

    pub fn with_material(mut self, material: Material) -> Self {
        self.material = material;
        self
    }

    pub fn with_layers(mut self, layer: u32, mask: u32) -> Self {
        self.layer = layer;
        self.mask = mask;
        self
    }
}

/// A motor on a hinge: it turns at `speed` (radians a second) with at most
/// `max_torque` (newton metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motor {
    pub speed: f32,
    pub max_torque: f32,
}

/// What a joint is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
    /// The bodies turn around the anchor (a hinge, a pin). `limits` keep the
    /// angle between them (from where they started, radians) inside
    /// `(lower, upper)`.
    Revolute {
        limits: Option<(f32, f32)>,
        motor: Option<Motor>,
    },
    /// The bodies are glued at the anchor. `stiffness` 0 is rigid; above 0
    /// it bends like a spring of that many hertz, with `damping` (0 to 1).
    Weld { stiffness: f32, damping: f32 },
}

/// A new joint between bodies `a` and `b`, pinned at `anchor` in world
/// space (metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointSettings {
    pub a: u64,
    pub b: u64,
    pub anchor: Vec2,
    pub kind: JointKind,
    /// The two bodies still collide with each other.
    pub collide_connected: bool,
    /// The joint breaks when its reaction force passes this (newtons).
    /// `f32::INFINITY` never breaks.
    pub break_force: f32,
    /// The joint breaks when its reaction torque passes this (newton
    /// metres). `f32::INFINITY` never breaks.
    pub break_torque: f32,
}

impl JointSettings {
    /// An unbreakable joint of `kind` at `anchor`.
    pub fn new(a: u64, b: u64, anchor: Vec2, kind: JointKind) -> Self {
        Self {
            a,
            b,
            anchor,
            kind,
            collide_connected: false,
            break_force: f32::INFINITY,
            break_torque: f32::INFINITY,
        }
    }
}

/// Where a body is and how it moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyState {
    /// The body's origin (not its centre of mass).
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    pub awake: bool,
}

/// Something that happened during [`PhysicsWorld::step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Bodies `a` and `b` started touching (`a < b`).
    ContactBegan { a: u64, b: u64 },
    /// Bodies `a` and `b` stopped touching (`a < b`), or one of them went.
    ContactEnded { a: u64, b: u64 },
    /// A joint passed its `break_force` or `break_torque` and was removed.
    /// `force` and `torque` are what it carried in its last step.
    JointBroken {
        joint: u64,
        a: u64,
        b: u64,
        force: f32,
        torque: f32,
    },
}

struct BodyInfo {
    /// The total mass the caller asked for (0: from the pieces' density).
    mass: f32,
    /// Its pieces, each with the shape made of it: the ones that stay when
    /// they are swapped keep their contacts.
    pieces: Vec<(Piece, Option<GroundEdge>, ShapeId)>,
}

/// Two pieces that are the same have the same one of these.
fn print_of(piece: &Piece) -> u64 {
    // FNV-1a over the bits of its form.
    let mut print = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |v: f32| {
        // -0 and 0 are the same number.
        print = (print ^ u64::from((v + 0.0).to_bits())).wrapping_mul(0x0100_0000_01b3);
    };
    match &piece.geometry {
        Geometry::Box {
            half_size,
            center,
            angle,
        } => [half_size.x, half_size.y, center.x, center.y, *angle]
            .into_iter()
            .for_each(&mut add),
        Geometry::Circle { center, radius } => {
            [center.x, center.y, *radius].into_iter().for_each(&mut add)
        }
        Geometry::Capsule { a, b, radius } => {
            [a.x, a.y, b.x, b.y, *radius].into_iter().for_each(&mut add)
        }
        Geometry::Polygon { points, radius } => {
            points.iter().flat_map(|p| [p.x, p.y]).for_each(&mut add);
            add(*radius);
        }
    }
    print
}

struct JointInfo {
    a: u64,
    b: u64,
    break_force: f32,
    break_torque: f32,
    /// The reaction after the last step.
    force: f32,
    torque: f32,
}

/// A whole simulation: bodies, their pieces, joints. Bodies and joints are
/// named by `u64` handles that stay unique while the world lives (a stale
/// handle is ignored, never mistaken for a new body).
pub struct PhysicsWorld {
    world: World,
    bodies: BTreeMap<u64, BodyInfo>,
    joints: BTreeMap<u64, JointInfo>,
    /// Contact key → the body pair it joined (for end events of pieces
    /// that are gone).
    contacts: BTreeMap<[u32; 3], (u64, u64)>,
    /// Pairs of bodies touching, with how many piece contacts.
    touching: BTreeMap<(u64, u64), u32>,
    events: Vec<Event>,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new(Vec2::new(0.0, -10.0))
    }
}

fn kind_type(kind: BodyKind) -> BodyType {
    match kind {
        BodyKind::Static => BodyType::Static,
        BodyKind::Kinematic => BodyType::Kinematic,
        BodyKind::Dynamic => BodyType::Dynamic,
    }
}

/// `points`' convex hull as a polygon piece, or `None` when the points
/// are too few, too many, or too thin to make one.
pub fn convex_polygon(points: &[Vec2], radius: f32) -> Option<Polygon> {
    if points.len() < 3 || points.len() > MAX_CORNERS {
        return None;
    }
    let hull = compute_hull(points);
    if hull.count < 3 {
        return None;
    }
    Some(make_polygon(&hull, radius.max(0.0)))
}

impl PhysicsWorld {
    /// An empty world pulled by `gravity` (metres per second squared).
    pub fn new(gravity: Vec2) -> Self {
        let mut def = default_world_def();
        def.gravity = gravity;
        Self {
            world: World::new(&def),
            bodies: BTreeMap::new(),
            joints: BTreeMap::new(),
            contacts: BTreeMap::new(),
            touching: BTreeMap::new(),
            events: Vec::new(),
        }
    }

    /// The Box2D world underneath, for what this layer does not wrap.
    pub fn raw(&self) -> &World {
        &self.world
    }

    /// The Box2D world underneath, mutable. Bodies made here are not
    /// tracked by this layer.
    pub fn raw_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn set_gravity(&mut self, gravity: Vec2) {
        world_set_gravity(&mut self.world, gravity);
    }

    fn body_id(&self, handle: u64) -> Option<BodyId> {
        if !self.bodies.contains_key(&handle) {
            return None;
        }
        let id = BodyId::load(handle);
        body_is_valid(&self.world, id).then_some(id)
    }

    fn joint_id(&self, handle: u64) -> Option<JointId> {
        if !self.joints.contains_key(&handle) {
            return None;
        }
        let id = JointId::load(handle);
        joint_is_valid(&self.world, id).then_some(id)
    }

    /// Whether `handle` names a live body.
    pub fn has_body(&self, handle: u64) -> bool {
        self.body_id(handle).is_some()
    }

    /// Whether `handle` names a live joint.
    pub fn has_joint(&self, handle: u64) -> bool {
        self.joint_id(handle).is_some()
    }

    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    /// Add a body with no pieces yet; returns its handle (never 0).
    pub fn create_body(&mut self, settings: &BodySettings) -> u64 {
        let mut def = default_body_def();
        def.type_ = kind_type(settings.kind);
        def.position = to_pos(settings.position);
        def.rotation = make_rot(settings.angle);
        def.linear_velocity = settings.linear_velocity;
        def.angular_velocity = settings.angular_velocity;
        def.linear_damping = settings.linear_damping;
        def.angular_damping = settings.angular_damping;
        def.gravity_scale = settings.gravity_scale;
        def.enable_sleep = settings.can_sleep;
        def.is_awake = settings.awake;
        def.is_bullet = settings.bullet;
        def.user_data = settings.user;
        def.motion_locks = MotionLocks {
            angular_z: settings.fixed_rotation,
            ..MotionLocks::default()
        };
        let id = create_body(&mut self.world, &def);
        let handle = id.store();
        self.bodies.insert(
            handle,
            BodyInfo {
                mass: 0.0,
                pieces: Vec::new(),
            },
        );
        handle
    }

    /// Remove a body, its pieces and its joints. Contacts it had end.
    pub fn destroy_body(&mut self, handle: u64) {
        let Some(id) = self.body_id(handle) else {
            return;
        };
        let gone: Vec<u64> = self
            .joints
            .iter()
            .filter(|(_, j)| j.a == handle || j.b == handle)
            .map(|(h, _)| *h)
            .collect();
        for joint in gone {
            self.destroy_joint(joint);
        }
        destroy_body(&mut self.world, id);
        self.bodies.remove(&handle);
        let pairs: Vec<(u64, u64)> = self
            .touching
            .keys()
            .filter(|(a, b)| *a == handle || *b == handle)
            .copied()
            .collect();
        for (a, b) in pairs {
            self.touching.remove(&(a, b));
            self.events.push(Event::ContactEnded { a, b });
        }
        self.contacts
            .retain(|_, (a, b)| *a != handle && *b != handle);
    }

    /// The shape made of `piece`; `None`: it was refused.
    fn add_piece(
        &mut self,
        id: BodyId,
        piece: &Piece,
        ground: Option<&GroundEdge>,
        update_mass: bool,
    ) -> Option<ShapeId> {
        let mut def = default_shape_def();
        def.density = piece.material.density.max(0.0);
        def.material.friction = piece.material.friction.max(0.0);
        def.material.restitution = piece.material.restitution.max(0.0);
        def.filter.category_bits = piece.layer as u64;
        def.filter.mask_bits = piece.mask as u64;
        def.enable_contact_events = true;
        def.update_body_mass = update_mass;
        let shape = match &piece.geometry {
            Geometry::Box {
                half_size,
                center,
                angle,
            } => {
                if !(half_size.x > 0.0 && half_size.y > 0.0) {
                    return None;
                }
                let polygon = make_offset_box(half_size.x, half_size.y, *center, make_rot(*angle));
                create_polygon_shape(&mut self.world, id, &def, &polygon)
            }
            Geometry::Circle { center, radius } => {
                if *radius <= 0.0 {
                    return None;
                }
                let circle = Circle {
                    center: *center,
                    radius: *radius,
                };
                create_circle_shape(&mut self.world, id, &def, &circle)
            }
            Geometry::Capsule { a, b, radius } => {
                if *radius <= 0.0 {
                    return None;
                }
                let capsule = Capsule {
                    center1: *a,
                    center2: *b,
                    radius: *radius,
                };
                let shape = create_capsule_shape(&mut self.world, id, &def, &capsule);
                if shape.is_null() {
                    // Too short to be a capsule: a circle.
                    let circle = Circle {
                        center: Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5),
                        radius: *radius,
                    };
                    create_circle_shape(&mut self.world, id, &def, &circle)
                } else {
                    shape
                }
            }
            Geometry::Polygon { points, radius } => {
                let polygon = convex_polygon(points, *radius)?;
                create_polygon_shape(&mut self.world, id, &def, &polygon)
            }
        };
        if let (true, Some(ground)) = (shape.is_non_null(), ground) {
            let index = get_shape_index(&self.world, shape);
            self.world.ground_tops.insert(index, ground.top());
        }
        shape.is_non_null().then_some(shape)
    }

    /// Add one piece to a body; `false` if the piece was refused (too
    /// small, too thin, more than [`MAX_CORNERS`] corners) or the body is
    /// gone.
    pub fn add_piece_to(&mut self, handle: u64, piece: &Piece) -> bool {
        let Some(id) = self.body_id(handle) else {
            return false;
        };
        let added = self.add_piece(id, piece, None, true);
        if let (Some(shape), Some(info)) = (added, self.bodies.get_mut(&handle)) {
            info.pieces.push((piece.clone(), None, shape));
        }
        self.apply_mass(handle, id);
        added.is_some()
    }

    /// [`add_piece_to`](Self::add_piece_to) for a piece of solid ground, with
    /// its top.
    pub fn add_ground_to(&mut self, handle: u64, piece: &Piece, ground: GroundEdge) -> bool {
        let Some(id) = self.body_id(handle) else {
            return false;
        };
        let added = self.add_piece(id, piece, Some(&ground), true);
        if let (Some(shape), Some(info)) = (added, self.bodies.get_mut(&handle)) {
            info.pieces.push((piece.clone(), Some(ground), shape));
        }
        self.apply_mass(handle, id);
        added.is_some()
    }

    /// Swap all of a body's pieces for `pieces` in one go, and work its mass
    /// out once. The body keeps its origin, turn, speed and spin, so it does
    /// not jump (carving). A piece a static body had already stays as it is,
    /// with what rests on it: ground that changes a pixel shakes nothing
    /// further on. (Of a body that moves the balance point goes elsewhere, and
    /// its contacts are about that.)
    /// Returns how many pieces were refused.
    pub fn replace_shapes(&mut self, handle: u64, pieces: &[Piece]) -> usize {
        let pieces: Vec<(Piece, Option<GroundEdge>)> =
            pieces.iter().map(|p| (p.clone(), None)).collect();
        self.replace_ground_shapes(handle, &pieces)
    }

    /// [`replace_shapes`](Self::replace_shapes) for solid ground, each piece
    /// with its top if it has one.
    pub fn replace_ground_shapes(
        &mut self,
        handle: u64,
        pieces: &[(Piece, Option<GroundEdge>)],
    ) -> usize {
        let Some(id) = self.body_id(handle) else {
            return pieces.len();
        };
        let mut had: Vec<Option<(Piece, Option<GroundEdge>, ShapeId)>> =
            match self.bodies.get_mut(&handle) {
                Some(info) => info.pieces.drain(..).map(Some).collect(),
                None => Vec::new(),
            };
        let mut by_print: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        if body_get_type(&self.world, id) == BodyType::Static {
            for (at, (piece, ..)) in had.iter().flatten().enumerate() {
                by_print.entry(print_of(piece)).or_default().push(at);
            }
        }
        let kept: Vec<Option<ShapeId>> = pieces
            .iter()
            .map(|(piece, ground)| {
                let same = by_print.get(&print_of(piece))?;
                let at = same.iter().find(|at| {
                    had[**at]
                        .as_ref()
                        .is_some_and(|(was, top, _)| was == piece && top == ground)
                })?;
                had[*at].take().map(|(.., shape)| shape)
            })
            .collect();
        for (.., shape) in had.into_iter().rev().flatten() {
            destroy_shape(&mut self.world, shape, false);
        }
        let mut refused = 0;
        let mut now = Vec::with_capacity(pieces.len());
        for ((piece, ground), shape) in pieces.iter().zip(kept) {
            match shape.or_else(|| self.add_piece(id, piece, ground.as_ref(), false)) {
                Some(shape) => now.push((piece.clone(), *ground, shape)),
                None => refused += 1,
            }
        }
        if let Some(info) = self.bodies.get_mut(&handle) {
            info.pieces = now;
        }
        body_apply_mass_from_shapes(&mut self.world, id);
        self.apply_mass(handle, id);
        // New pieces may rest or press differently: let the solver see.
        body_set_awake(&mut self.world, id, true);
        refused
    }

    /// Make the body weigh `mass` kilograms whatever its pieces' density
    /// (0: back to the density). Its balance point stays where the pieces
    /// put it.
    pub fn set_mass(&mut self, handle: u64, mass: f32) {
        let Some(id) = self.body_id(handle) else {
            return;
        };
        if let Some(info) = self.bodies.get_mut(&handle) {
            info.mass = mass.max(0.0);
        }
        body_apply_mass_from_shapes(&mut self.world, id);
        self.apply_mass(handle, id);
    }

    fn apply_mass(&mut self, handle: u64, id: BodyId) {
        let wanted = self.bodies.get(&handle).map_or(0.0, |b| b.mass);
        if wanted <= 0.0 {
            return;
        }
        let mut data = body_get_mass_data(&self.world, id);
        if data.mass <= 0.0 {
            return;
        }
        let k = wanted / data.mass;
        data.mass = wanted;
        data.rotational_inertia *= k;
        body_set_mass_data(&mut self.world, id, data);
    }

    /// The body's mass in kilograms (0 for static and kinematic bodies).
    pub fn mass(&self, handle: u64) -> f32 {
        self.body_id(handle)
            .map_or(0.0, |id| body_get_mass(&self.world, id))
    }

    /// How hard it is to turn, about its centre of mass (kg·m²).
    pub fn inertia(&self, handle: u64) -> f32 {
        self.body_id(handle).map_or(0.0, |id| {
            body_get_mass_data(&self.world, id).rotational_inertia
        })
    }

    /// The body's centre of mass in world space.
    pub fn center_of_mass(&self, handle: u64) -> Option<Vec2> {
        let id = self.body_id(handle)?;
        let c = body_get_world_center(&self.world, id);
        Some(Vec2::new(c.x as f32, c.y as f32))
    }

    pub fn state(&self, handle: u64) -> Option<BodyState> {
        let id = self.body_id(handle)?;
        let p = body_get_position(&self.world, id);
        Some(BodyState {
            position: Vec2::new(p.x as f32, p.y as f32),
            angle: rot_get_angle(body_get_rotation(&self.world, id)),
            linear_velocity: body_get_linear_velocity(&self.world, id),
            angular_velocity: body_get_angular_velocity(&self.world, id),
            awake: body_is_awake(&self.world, id),
        })
    }

    /// Put the body somewhere at once (a teleport: no push on the way).
    pub fn set_transform(&mut self, handle: u64, position: Vec2, angle: f32) {
        if let Some(id) = self.body_id(handle) {
            body_set_transform(&mut self.world, id, to_pos(position), make_rot(angle));
        }
    }

    /// Move a kinematic body to `position`/`angle` over the next step of
    /// `dt` seconds, with the speed that takes, so it pushes what is in
    /// the way.
    pub fn move_kinematic(&mut self, handle: u64, position: Vec2, angle: f32, dt: f32) {
        if let Some(id) = self.body_id(handle) {
            let target = Transform {
                p: position,
                q: make_rot(angle),
            };
            body_set_target_transform(&mut self.world, id, target, dt, true);
        }
    }

    pub fn set_velocity(&mut self, handle: u64, linear: Vec2, angular: f32) {
        if let Some(id) = self.body_id(handle) {
            body_set_linear_velocity(&mut self.world, id, linear);
            body_set_angular_velocity(&mut self.world, id, angular);
        }
    }

    /// Change what [`BodySettings`] set after the body was made (all but
    /// its kind, place and speed).
    pub fn set_settings(&mut self, handle: u64, settings: &BodySettings) {
        let Some(id) = self.body_id(handle) else {
            return;
        };
        body_set_linear_damping(&mut self.world, id, settings.linear_damping);
        body_set_angular_damping(&mut self.world, id, settings.angular_damping);
        body_set_gravity_scale(&mut self.world, id, settings.gravity_scale);
        body_enable_sleep(&mut self.world, id, settings.can_sleep);
        body_set_bullet(&mut self.world, id, settings.bullet);
        body_set_motion_locks(
            &mut self.world,
            id,
            MotionLocks {
                angular_z: settings.fixed_rotation,
                ..MotionLocks::default()
            },
        );
    }

    /// Wake the body up, or send it to sleep.
    pub fn set_awake(&mut self, handle: u64, awake: bool) {
        if let Some(id) = self.body_id(handle) {
            body_set_awake(&mut self.world, id, awake);
        }
    }

    /// A push (newton seconds) at `point` in world space, or at the centre
    /// of mass. It wakes the body.
    pub fn apply_impulse(&mut self, handle: u64, impulse: Vec2, point: Option<Vec2>) {
        let Some(id) = self.body_id(handle) else {
            return;
        };
        match point {
            Some(p) => body_apply_linear_impulse(&mut self.world, id, impulse, to_pos(p), true),
            None => body_apply_linear_impulse_to_center(&mut self.world, id, impulse, true),
        }
    }

    /// A force (newtons) for the next step, at `point` in world space or
    /// at the centre of mass. It wakes the body.
    pub fn apply_force(&mut self, handle: u64, force: Vec2, point: Option<Vec2>) {
        let Some(id) = self.body_id(handle) else {
            return;
        };
        match point {
            Some(p) => body_apply_force(&mut self.world, id, force, to_pos(p), true),
            None => body_apply_force_to_center(&mut self.world, id, force, true),
        }
    }

    /// A turning force (newton metres) for the next step.
    pub fn apply_torque(&mut self, handle: u64, torque: f32) {
        if let Some(id) = self.body_id(handle) {
            body_apply_torque(&mut self.world, id, torque, true);
        }
    }

    /// A turning push (newton metre seconds).
    pub fn apply_angular_impulse(&mut self, handle: u64, impulse: f32) {
        if let Some(id) = self.body_id(handle) {
            body_apply_angular_impulse(&mut self.world, id, impulse, true);
        }
    }

    /// Join two bodies; `None` if either is gone or they are the same.
    pub fn create_joint(&mut self, settings: &JointSettings) -> Option<u64> {
        let a = self.body_id(settings.a)?;
        let b = self.body_id(settings.b)?;
        if settings.a == settings.b {
            return None;
        }
        let frame = |world: &World, id: BodyId| {
            let p = body_get_position(world, id);
            let q = body_get_rotation(world, id);
            let t = Transform {
                p: Vec2::new(p.x as f32, p.y as f32),
                q,
            };
            (inv_transform_point(t, settings.anchor), q)
        };
        let (local_a, rot_a) = frame(&self.world, a);
        let (local_b, rot_b) = frame(&self.world, b);
        // Both frames point the same way in world space, so the angle
        // between the bodies starts at 0.
        let world_frame = |q: Rot| inv_rotate_rot(q);
        let mut base_a = Transform {
            p: local_a,
            q: world_frame(rot_a),
        };
        let mut base_b = Transform {
            p: local_b,
            q: world_frame(rot_b),
        };
        normalize_rot(&mut base_a.q);
        normalize_rot(&mut base_b.q);
        let id = match settings.kind {
            JointKind::Revolute { limits, motor } => {
                let mut def = default_revolute_joint_def();
                def.base.body_id_a = a;
                def.base.body_id_b = b;
                def.base.local_frame_a = base_a;
                def.base.local_frame_b = base_b;
                def.base.collide_connected = settings.collide_connected;
                if let Some((lower, upper)) = limits {
                    def.enable_limit = true;
                    def.lower_angle = lower.min(upper);
                    def.upper_angle = upper.max(lower);
                }
                if let Some(m) = motor {
                    def.enable_motor = true;
                    def.motor_speed = m.speed;
                    def.max_motor_torque = m.max_torque.max(0.0);
                }
                create_revolute_joint(&mut self.world, &def)
            }
            JointKind::Weld { stiffness, damping } => {
                let mut def = default_weld_joint_def();
                def.base.body_id_a = a;
                def.base.body_id_b = b;
                def.base.local_frame_a = base_a;
                def.base.local_frame_b = base_b;
                def.base.collide_connected = settings.collide_connected;
                def.linear_hertz = stiffness.max(0.0);
                def.angular_hertz = stiffness.max(0.0);
                def.linear_damping_ratio = damping.max(0.0);
                def.angular_damping_ratio = damping.max(0.0);
                create_weld_joint(&mut self.world, &def)
            }
        };
        let handle = id.store();
        self.joints.insert(
            handle,
            JointInfo {
                a: settings.a,
                b: settings.b,
                break_force: positive_or_never(settings.break_force),
                break_torque: positive_or_never(settings.break_torque),
                force: 0.0,
                torque: 0.0,
            },
        );
        Some(handle)
    }

    /// Change a joint's limits, motor or springiness in place, keeping
    /// where its angle counts from (v0.5 P1): a hinge whose motor turns on
    /// is not a new hinge. `false` (nothing changed) when `kind` is not
    /// the joint's kind (a hinge cannot become a weld) or the joint is
    /// gone. The bodies wake.
    pub fn set_joint_kind(&mut self, handle: u64, kind: JointKind) -> bool {
        use crate::revolute_joint as r;
        use crate::weld_joint as w;
        let Some(id) = self.joint_id(handle) else {
            return false;
        };
        let world = &mut self.world;
        match (joint_get_type(world, id), kind) {
            (crate::joint::JointType::Revolute, JointKind::Revolute { limits, motor }) => {
                r::revolute_joint_enable_limit(world, id, limits.is_some());
                if let Some((lower, upper)) = limits {
                    r::revolute_joint_set_limits(world, id, lower.min(upper), upper.max(lower));
                }
                r::revolute_joint_enable_motor(world, id, motor.is_some());
                if let Some(m) = motor {
                    r::revolute_joint_set_motor_speed(world, id, m.speed);
                    r::revolute_joint_set_max_motor_torque(world, id, m.max_torque.max(0.0));
                }
            }
            (crate::joint::JointType::Weld, JointKind::Weld { stiffness, damping }) => {
                w::weld_joint_set_linear_hertz(world, id, stiffness.max(0.0));
                w::weld_joint_set_angular_hertz(world, id, stiffness.max(0.0));
                w::weld_joint_set_linear_damping_ratio(world, id, damping.max(0.0));
                w::weld_joint_set_angular_damping_ratio(world, id, damping.max(0.0));
            }
            _ => return false,
        }
        joint_wake_bodies(world, id);
        true
    }

    /// Change when a joint breaks (`f32::INFINITY`: never).
    pub fn set_joint_break(&mut self, handle: u64, force: f32, torque: f32) {
        if let Some(j) = self.joints.get_mut(&handle) {
            j.break_force = positive_or_never(force);
            j.break_torque = positive_or_never(torque);
        }
    }

    /// Remove a joint; the bodies it held wake up.
    pub fn destroy_joint(&mut self, handle: u64) {
        if let Some(id) = self.joint_id(handle) {
            destroy_joint(&mut self.world, id, true);
        }
        self.joints.remove(&handle);
    }

    /// The force (newtons) the joint carried in the last step.
    pub fn joint_force(&self, handle: u64) -> f32 {
        self.joints.get(&handle).map_or(0.0, |j| j.force)
    }

    /// The torque (newton metres) the joint carried in the last step.
    pub fn joint_torque(&self, handle: u64) -> f32 {
        self.joints.get(&handle).map_or(0.0, |j| j.torque)
    }

    /// The angle between a revolute joint's bodies, from where they
    /// started (radians). 0 for other joints.
    pub fn joint_angle(&self, handle: u64) -> f32 {
        let Some(id) = self.joint_id(handle) else {
            return 0.0;
        };
        if crate::joint::joint_get_type(&self.world, id) == crate::joint::JointType::Revolute {
            revolute_joint_get_angle(&self.world, id)
        } else {
            0.0
        }
    }

    /// Move the world on by `dt` seconds in `sub_steps` solver sub-steps
    /// (4 is Box2D's advice), then check breakable joints and gather
    /// contact events.
    pub fn step(&mut self, dt: f32, sub_steps: u32) {
        world_step(&mut self.world, dt, sub_steps.max(1) as i32);
        self.read_joints();
        self.read_contacts();
    }

    fn read_joints(&mut self) {
        let mut broken = Vec::new();
        for (handle, info) in self.joints.iter_mut() {
            let id = JointId::load(*handle);
            if !joint_is_valid(&self.world, id) {
                broken.push((*handle, false));
                continue;
            }
            info.force = length(joint_get_constraint_force(&self.world, id));
            info.torque = joint_get_constraint_torque(&self.world, id).abs();
            if info.force > info.break_force || info.torque > info.break_torque {
                broken.push((*handle, true));
            }
        }
        for (handle, emit) in broken {
            let Some(info) = self.joints.remove(&handle) else {
                continue;
            };
            let id = JointId::load(handle);
            if joint_is_valid(&self.world, id) {
                destroy_joint(&mut self.world, id, true);
            }
            if emit {
                self.events.push(Event::JointBroken {
                    joint: handle,
                    a: info.a,
                    b: info.b,
                    force: info.force,
                    torque: info.torque,
                });
            }
        }
    }

    fn body_of_shape(&self, shape: ShapeId) -> Option<u64> {
        if !shape_is_valid(&self.world, shape) {
            return None;
        }
        let body = shape_get_body(&self.world, shape).store();
        self.bodies.contains_key(&body).then_some(body)
    }

    fn read_contacts(&mut self) {
        let before: BTreeSet<(u64, u64)> = self.touching.keys().copied().collect();
        let (begins, ends): (Vec<_>, Vec<_>) = {
            let events = world_get_contact_events(&self.world);
            (
                events
                    .begin_events
                    .iter()
                    .map(|e| (e.contact_id.store(), e.shape_id_a, e.shape_id_b))
                    .collect(),
                events
                    .end_events
                    .iter()
                    .map(|e| (e.contact_id.store(), e.shape_id_a, e.shape_id_b))
                    .collect(),
            )
        };
        for (key, sa, sb) in ends {
            let pair = self.contacts.remove(&key).or_else(|| {
                let (a, b) = (self.body_of_shape(sa)?, self.body_of_shape(sb)?);
                Some((a.min(b), a.max(b)))
            });
            if let Some(pair) = pair
                && let Some(n) = self.touching.get_mut(&pair)
            {
                *n -= 1;
                if *n == 0 {
                    self.touching.remove(&pair);
                }
            }
        }
        for (key, sa, sb) in begins {
            let (Some(a), Some(b)) = (self.body_of_shape(sa), self.body_of_shape(sb)) else {
                continue;
            };
            if a == b {
                continue;
            }
            let pair = (a.min(b), a.max(b));
            self.contacts.insert(key, pair);
            *self.touching.entry(pair).or_insert(0) += 1;
        }
        for &(a, b) in before.iter() {
            if !self.touching.contains_key(&(a, b)) {
                self.events.push(Event::ContactEnded { a, b });
            }
        }
        for &(a, b) in self.touching.keys() {
            if !before.contains(&(a, b)) {
                self.events.push(Event::ContactBegan { a, b });
            }
        }
    }

    /// The events since the last call, oldest first.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// The bodies touching `handle` now, sorted.
    pub fn touching(&self, handle: u64) -> Vec<u64> {
        let mut out: Vec<u64> = self
            .touching
            .keys()
            .filter_map(|&(a, b)| {
                if a == handle {
                    Some(b)
                } else if b == handle {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// How many bodies are awake (asleep ones cost nothing).
    pub fn awake_count(&self) -> usize {
        crate::world::world_get_awake_body_count(&self.world).max(0) as usize
    }

    /// A hash of every body's place, turn and speed: two runs with the same
    /// inputs give the same hash, on every machine and on the web.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bits: u32| {
            for byte in bits.to_le_bytes() {
                h ^= byte as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for handle in self.bodies.keys() {
            if let Some(s) = self.state(*handle) {
                for v in [
                    s.position.x,
                    s.position.y,
                    s.angle,
                    s.linear_velocity.x,
                    s.linear_velocity.y,
                    s.angular_velocity,
                ] {
                    eat(v.to_bits());
                }
            }
        }
        h
    }
}

fn positive_or_never(limit: f32) -> f32 {
    if limit > 0.0 && !limit.is_nan() {
        limit
    } else {
        f32::INFINITY
    }
}

/// The rotation that undoes `q` (a frame pointing along world space, seen
/// from a body turned by `q`).
fn inv_rotate_rot(q: Rot) -> Rot {
    let x = inv_rotate_vector(q, Vec2::new(1.0, 0.0));
    Rot { c: x.x, s: x.y }
}

fn normalize_rot(q: &mut Rot) {
    let n = (q.c * q.c + q.s * q.s).sqrt();
    if n > 0.0 {
        q.c /= n;
        q.s /= n;
    }
}
