//! Questions to the physics (ADR-165): who is at a place, and what a
//! circle or a box meets on its way. Bodies, tile maps and matter answer as
//! they do to `NodeContext::ray`, and areas when asked.

use crate::{NodeId, NodeTree, matter_bodies};
use ember_servers::physics::{Probe, RayHit};
use ember_servers::{CollisionMask, PhysicsServer};
use glam::Vec2;

/// What counts in a question to the physics, such as
/// [`NodeContext::in_circle`](crate::NodeContext::in_circle): by default
/// every layer, and no areas.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueryOptions {
    /// The collision layers to meet.
    pub mask: u32,
    /// Whether an `Area2D` counts, by its `collision_layer`.
    pub areas: bool,
    /// A node to leave out, such as the one that asks.
    pub except: Option<NodeId>,
    /// How far a rectangle is turned, in degrees, clockwise.
    pub angle: f32,
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            areas: false,
            except: None,
            angle: 0.0,
        }
    }
}

impl QueryOptions {
    /// Builder: meet the layers of `mask`.
    pub fn with_mask(mut self, mask: u32) -> Self {
        self.mask = mask;
        self
    }

    /// Builder: areas count too.
    pub fn with_areas(mut self) -> Self {
        self.areas = true;
        self
    }

    /// Builder: leave `node` out.
    pub fn without(mut self, node: NodeId) -> Self {
        self.except = Some(node);
        self
    }

    /// Builder: a rectangle turned by `degrees`.
    pub fn turned(mut self, degrees: f32) -> Self {
        self.angle = degrees;
        self
    }

    pub(crate) fn rect(&self, size: Vec2) -> Probe {
        Probe::rect(size, self.angle.to_radians())
    }

    /// `id` may be an answer: not left out, nor freed since the last step.
    fn takes(&self, tree: &NodeTree, id: NodeId) -> bool {
        self.except != Some(id) && tree.contains(id)
    }
}

/// The nodes `probe` touches at `center`, each once, in tree order.
pub(crate) fn touching(
    tree: &NodeTree,
    physics: &dyn PhysicsServer,
    probe: &Probe,
    center: Vec2,
    options: &QueryOptions,
) -> Vec<NodeId> {
    let world = tree.physics_world();
    // Matter answers by its pixels: the ground it has round bodies is left
    // out, as in a ray.
    let mut found: Vec<NodeId> = physics
        .query_probe(probe, center, CollisionMask::from_bits(options.mask))
        .into_iter()
        .filter(|h| !world.is_matter(*h))
        .filter_map(|h| world.body_of(h))
        .collect();
    found.extend(
        world
            .matters()
            .filter(|id| matter_bodies::touches(tree, *id, probe, center, options.mask)),
    );
    if options.areas {
        found.extend(
            world
                .area_shapes()
                .iter()
                .filter(|a| a.layer & options.mask != 0)
                .filter(|a| probe.touches(center, &a.shape, a.center))
                .map(|a| a.area),
        );
    }
    found.retain(|id| options.takes(tree, *id));
    world.in_tree_order(found)
}

/// The first thing `probe` meets from `from` to `to`. At the same distance
/// bodies come before matter, and matter before areas.
pub(crate) fn cast(
    tree: &NodeTree,
    physics: &dyn PhysicsServer,
    probe: &Probe,
    (from, to): (Vec2, Vec2),
    options: &QueryOptions,
) -> Option<(RayHit, Option<NodeId>)> {
    let world = tree.physics_world();
    let skip =
        |h: u64| world.is_matter(h) || world.body_of(h).is_some_and(|id| !options.takes(tree, id));
    let mask = CollisionMask::from_bits(options.mask);
    let mut best = physics
        .cast_probe(probe, from, to, mask, &skip)
        .map(|(h, hit)| (hit, world.body_of(h)));
    let mut nearer = |hit: Option<RayHit>, id: NodeId| {
        if let Some(hit) = hit
            && best.is_none_or(|(b, _)| hit.distance < b.distance)
        {
            best = Some((hit, Some(id)));
        }
    };
    for id in world.matters().filter(|id| options.takes(tree, *id)) {
        nearer(
            matter_bodies::cast(tree, id, probe, from, to, options.mask),
            id,
        );
    }
    if options.areas {
        for a in world.area_shapes() {
            if a.layer & options.mask != 0 && options.takes(tree, a.area) {
                nearer(probe.cast(from, to, &a.shape, a.center), a.area);
            }
        }
    }
    best
}
