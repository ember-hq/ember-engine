//! The tree's side of the physics nodes (ADR-070): which body shapes
//! are registered with the `PhysicsServer` under which handle, and what
//! each `Area2D` held after the last step.
//!
//! The tree calls [`PhysicsWorld::sync`] before and after each
//! `physics_process` pass, and [`PhysicsWorld::detect`] after the
//! second sync. Both walk the live tree in pass order; nothing else
//! (a game's own `register` calls) is touched.

use crate::library::physics::{Area2D, CollisionShape2D, ShapeOwner, shape_owner};
use crate::{NodeId, NodeTree};
use ember_servers::{CollisionMask, PhysicsServer};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A body shape the server holds.
struct Registered {
    handle: u64,
    /// The body the shape belongs to.
    owner: NodeId,
    layer: u32,
}

/// What changed in one area during a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AreaEvent {
    Entered { area: NodeId, body: NodeId },
    Exited { area: NodeId, body: NodeId },
}

#[derive(Default)]
pub(crate) struct PhysicsWorld {
    /// By shape node.
    shapes: HashMap<NodeId, Registered>,
    /// Handle → body.
    owners: HashMap<u64, NodeId>,
    /// Area → the bodies in it after the last step, sorted.
    areas: HashMap<NodeId, Vec<NodeId>>,
    /// Shapes already warned about (no collision object above them).
    warned: HashSet<NodeId>,
}

impl PhysicsWorld {
    /// Register, move or drop body shapes so the server matches the
    /// tree: every enabled `CollisionShape2D` under a body, at its
    /// global place on the body's layer. `order` is the live tree.
    pub(crate) fn sync(
        &mut self,
        tree: &NodeTree,
        order: &[NodeId],
        physics: &mut dyn PhysicsServer,
    ) {
        let mut seen = HashSet::new();
        for &id in order {
            let Some(shape) = tree.get_as::<CollisionShape2D>(id) else {
                continue;
            };
            let parent = tree.parent(id);
            let owner = parent.and_then(|p| Some((p, shape_owner(tree.get(p)?)?)));
            let Some((body, owner)) = owner else {
                if self.warned.insert(id) {
                    eprintln!(
                        "⚠️  {}: a CollisionShape2D needs an Area2D or a body as its parent; ignored",
                        shape_name(tree, id)
                    );
                }
                continue;
            };
            let ShapeOwner::Body { layer } = owner else {
                continue;
            };
            if shape.disabled {
                continue;
            }
            seen.insert(id);
            let (s, center) = shape.world_shape(tree.global_transform(id));
            match self.shapes.get(&id) {
                Some(r) if r.owner == body && r.layer == layer => {
                    physics.update(r.handle, s, center);
                }
                _ => {
                    self.drop_shape(id, physics);
                    let handle = physics.register(s, center, CollisionMask::from_bits(layer));
                    self.owners.insert(handle, body);
                    self.shapes.insert(
                        id,
                        Registered {
                            handle,
                            owner: body,
                            layer,
                        },
                    );
                }
            }
        }
        let gone: Vec<NodeId> = self
            .shapes
            .keys()
            .filter(|id| !seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.drop_shape(id, physics);
        }
        self.warned.retain(|id| tree.contains(*id));
    }

    fn drop_shape(&mut self, id: NodeId, physics: &mut dyn PhysicsServer) {
        if let Some(r) = self.shapes.remove(&id) {
            physics.unregister(r.handle);
            self.owners.remove(&r.handle);
        }
    }

    /// The body a server handle belongs to (`None` for a handle the
    /// game registered itself).
    pub(crate) fn body_of(&self, handle: u64) -> Option<NodeId> {
        self.owners.get(&handle).copied()
    }

    /// Ask the server what each monitoring area overlaps, and return
    /// the bodies that came and went since the last step: areas in tree
    /// order, then bodies in id order (exits before entries per area).
    /// Also returns each live area's new body list.
    pub(crate) fn detect(
        &mut self,
        tree: &NodeTree,
        order: &[NodeId],
        physics: &dyn PhysicsServer,
    ) -> (Vec<AreaEvent>, Vec<(NodeId, Vec<NodeId>)>) {
        let mut now: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        let mut areas = Vec::new();
        for &id in order {
            let Some(area) = tree.get_as::<Area2D>(id) else {
                continue;
            };
            let mut bodies = BTreeSet::new();
            if area.monitoring {
                let mask = CollisionMask::from_bits(area.collision_mask);
                for &child in tree.children(id) {
                    let Some(shape) = tree.get_as::<CollisionShape2D>(child) else {
                        continue;
                    };
                    if shape.disabled {
                        continue;
                    }
                    let (s, center) = shape.world_shape(tree.global_transform(child));
                    for handle in physics.query_overlaps(&s, center, mask) {
                        if let Some(body) = self.body_of(handle)
                            && body != id
                        {
                            bodies.insert(body);
                        }
                    }
                }
            }
            areas.push(id);
            now.insert(id, bodies.into_iter().collect());
        }
        let mut events = Vec::new();
        let mut lists = Vec::new();
        for area in areas {
            let new = now.remove(&area).unwrap_or_default();
            let old = self.areas.remove(&area).unwrap_or_default();
            for &body in old.iter().filter(|b| new.binary_search(b).is_err()) {
                events.push(AreaEvent::Exited { area, body });
            }
            for &body in new.iter().filter(|b| old.binary_search(b).is_err()) {
                events.push(AreaEvent::Entered { area, body });
            }
            lists.push((area, new));
        }
        // Areas no longer in the tree are forgotten with what they held.
        self.areas = lists.iter().cloned().collect();
        (events, lists)
    }
}

fn shape_name(tree: &NodeTree, id: NodeId) -> String {
    tree.get(id)
        .map_or_else(|| format!("{id:?}"), |n| n.name().to_string())
}
