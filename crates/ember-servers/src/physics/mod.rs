//! Collision for the whole engine (ADR-066): one [`Shape`], one narrow
//! phase ([`contact`], [`overlaps`]), and the [`PhysicsServer`] trait with
//! its v0.1 backend, [`LinearPhysics`] (ADR-028), which answers with the
//! same tests.
//!
//! ## Handles, not NodeIds
//!
//! `register` returns an opaque `u64`, not a `NodeId`. `NodeId` lives in
//! `ember_scene` (L3); importing it here would violate the layer rule
//! (I1). The scene layer maps `NodeId ↔ u64` (ADR-017).

mod linear;
mod probe;
pub mod rigid;
pub mod shape;

pub use ember_physics::grains;
pub use linear::LinearPhysics;
pub use probe::Probe;
pub use rigid::{
    EmberRigid, GroundEdge, MAX_POLYGON_CORNERS, PieceShape, RigidBodyDef, RigidEvent,
    RigidJointDef, RigidJointKind, RigidKind, RigidPiece, RigidServer, RigidState,
};
pub use shape::{
    Collider, Contact, Shape, collide_contact, collides, contact, overlaps, segment_hit,
    swept_circle_vs_aabb, swept_circle_vs_obb,
};

use glam::Vec2;

#[non_exhaustive]
#[derive(Debug, Clone, Copy)]
pub struct CollisionMask(pub u32);

impl CollisionMask {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(u32::MAX);

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// True when the two masks share at least one layer.
    pub const fn overlaps(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    pub point: Vec2,
    pub normal: Vec2,
    pub distance: f32,
}

/// Shapes registered at a centre, queried with the narrow phase in
/// [`shape`].
pub trait PhysicsServer {
    /// Add `shape` centred on `center`; the handle names it from now on.
    fn register(&mut self, shape: Shape, center: Vec2, mask: CollisionMask) -> u64;
    fn unregister(&mut self, handle: u64);
    /// Moves or reshapes a registered shape. Unknown handles are ignored.
    fn update(&mut self, handle: u64, shape: Shape, center: Vec2);
    /// How far down from its top the ground past each side of the
    /// registered [`Shape::Ramp`] goes. A body whose middle is lower is
    /// under it, in a cave: there a joined side is a wall.
    fn set_ramp_under(&mut self, _handle: u64, _under: [f32; 2]) {}
    /// The handles whose shapes overlap `shape` at `center` ([`overlaps`]).
    fn query_overlaps(&self, shape: &Shape, center: Vec2, mask: CollisionMask) -> Vec<u64>;
    /// Like [`query_overlaps`](Self::query_overlaps), with each hit's
    /// [`Contact`]: the normal points from the registered shape to
    /// `shape`, and the depth is how far `shape` must move along it to
    /// stop overlapping (ADR-070: `move_and_slide` pushes out with it).
    fn query_contacts(
        &self,
        shape: &Shape,
        center: Vec2,
        mask: CollisionMask,
    ) -> Vec<(u64, Contact)>;
    fn raycast(&self, from: Vec2, to: Vec2, mask: CollisionMask) -> Option<RayHit>;
    /// Like [`raycast`](Self::raycast), through the shapes whose handles
    /// `skip` names. A server that cannot skip meets them all.
    fn raycast_except(
        &self,
        from: Vec2,
        to: Vec2,
        mask: CollisionMask,
        _skip: &dyn Fn(u64) -> bool,
    ) -> Option<RayHit> {
        self.raycast(from, to, mask)
    }
    /// The handles whose shapes `probe` overlaps at `center` (ADR-165). A
    /// server that cannot tell finds none.
    fn query_probe(&self, _probe: &Probe, _center: Vec2, _mask: CollisionMask) -> Vec<u64> {
        Vec::new()
    }
    /// The first shape `probe` meets on its way from `from` to `to`
    /// ([`Probe::cast`]), through those whose handles `skip` names. A server
    /// that cannot tell finds none.
    fn cast_probe(
        &self,
        _probe: &Probe,
        _from: Vec2,
        _to: Vec2,
        _mask: CollisionMask,
        _skip: &dyn Fn(u64) -> bool,
    ) -> Option<(u64, RayHit)> {
        None
    }
    fn rebuild(&mut self);

    /// The rigid-body world (v0.5 P1, ADR-118), made on first use. `None`
    /// for a server without one: rigid bodies then stay where they are.
    fn rigid(&mut self) -> Option<&mut dyn RigidServer> {
        None
    }

    /// The rigid-body world if it was made already.
    fn rigid_ref(&self) -> Option<&dyn RigidServer> {
        None
    }
}
