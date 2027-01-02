//! The tree's side of the physics nodes (ADR-070): which body shapes
//! are registered with the `PhysicsServer` under which handle, and what
//! each `Area2D` held after the last step.
//!
//! The tree calls [`PhysicsWorld::sync`] before and after each
//! `physics_process` pass, and [`PhysicsWorld::detect`] after the
//! second sync. Both walk the live tree in pass order; nothing else
//! (a game's own `register` calls) is touched.

use crate::library::physics::{
    Area2D, CollisionShape2D, KinematicBody2D, ShapeOwner, SlideCollision, shape_owner,
};
use crate::matter_bodies::is_matter;
use crate::tile_collision::{TileBodies, as_collider};
use crate::{CarvableSprite, NodeId, NodeTree};
use ember_servers::physics::{Contact, Shape, overlaps};
use ember_servers::{CollisionMask, PhysicsServer};
use glam::Vec2;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// A body shape the server holds.
struct Registered {
    handle: u64,
    /// The body the shape belongs to.
    owner: NodeId,
    layer: u32,
    one_way: bool,
}

/// A shape of an `Area2D` (ADR-165). The server does not hold them.
pub(crate) struct AreaShape {
    pub area: NodeId,
    pub layer: u32,
    /// The layers it reports: none while `monitoring` is off.
    sees: u32,
    pub shape: Shape,
    pub center: Vec2,
}

/// What changed in one area during a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AreaEvent {
    Entered { area: NodeId, body: NodeId },
    Exited { area: NodeId, body: NodeId },
}

/// A carvable sprite's boxes (v0.5 C1), as registered.
struct CarvedRuns {
    /// The node its handles report: the sprite's body.
    owner: NodeId,
    layer: u32,
    /// Each box's shape and centre, in world space.
    runs: Vec<(Shape, Vec2)>,
    handles: Vec<u64>,
}

#[derive(Default)]
pub(crate) struct PhysicsWorld {
    /// By shape node.
    shapes: HashMap<NodeId, Registered>,
    /// Tile maps with a `collision_layer`, row by row (v0.5 T1).
    maps: TileBodies,
    /// Carvable sprites under a body, by sprite (v0.5 C1).
    carved: HashMap<NodeId, CarvedRuns>,
    /// The `Matter2D`s that collide: rays ask their pixels, and areas do
    /// not see them.
    matters: Vec<NodeId>,
    /// Handle → body.
    owners: HashMap<u64, NodeId>,
    /// Area → the bodies in it after the last step, sorted.
    areas: HashMap<NodeId, Vec<NodeId>>,
    /// The areas' shapes, in tree order.
    area_shapes: Vec<AreaShape>,
    /// Area → the other areas in it after the last step, sorted; only those
    /// with any.
    met: HashMap<NodeId, Vec<NodeId>>,
    /// The tree's physics nodes, in tree order.
    order: Arc<[NodeId]>,
    /// Shapes already warned about (no collision object above them).
    warned: HashSet<NodeId>,
    /// The handles of shapes with `one_way_collision` (v0.5 P1).
    one_way: HashSet<u64>,
}

impl PhysicsWorld {
    /// Register, move or drop body shapes so the server matches the
    /// tree: every enabled `CollisionShape2D` under a body, at its
    /// global place on the body's layer. `order` is the live tree.
    pub(crate) fn sync(
        &mut self,
        tree: &NodeTree,
        order: &Arc<[NodeId]>,
        physics: &mut dyn PhysicsServer,
    ) {
        self.order = order.clone();
        self.area_shapes.clear();
        let mut seen = HashSet::new();
        let mut maps_seen = HashSet::new();
        let mut carved_seen = HashSet::new();
        self.matters.clear();
        for &id in order.iter() {
            if let Some(map) = tree.get(id).and_then(as_collider) {
                if map.collision_layer() != 0 {
                    maps_seen.insert(id);
                    if tree.get(id).is_some_and(is_matter) {
                        self.matters.push(id);
                    }
                    let global = tree.global_transform(id);
                    self.maps.sync(id, map, global, physics, &mut self.owners);
                }
                continue;
            }
            if let Some(sprite) = tree.get_as::<CarvableSprite>(id) {
                let body = tree
                    .parent(id)
                    .and_then(|p| Some((p, shape_owner(tree.get(p)?)?)));
                if let Some((body, ShapeOwner::Body { layer })) = body {
                    carved_seen.insert(id);
                    let runs = carvable_boxes(tree, id, sprite);
                    self.sync_runs(id, body, layer, runs, physics);
                } else if let Some((area, ShapeOwner::Area)) = body {
                    for (shape, center) in carvable_boxes(tree, id, sprite) {
                        self.add_area_shape(tree, area, shape, center);
                    }
                }
                continue;
            }
            let Some(shape) = tree.get_as::<CollisionShape2D>(id) else {
                continue;
            };
            let parent = tree.parent(id);
            let owner = parent.and_then(|p| Some((p, shape_owner(tree.get(p)?)?)));
            let Some((body, owner)) = owner else {
                if self.warned.insert(id) {
                    ember_core::log_warn!(
                        "⚠️  {}: a CollisionShape2D needs an Area2D or a body as its parent; ignored",
                        shape_name(tree, id)
                    );
                }
                continue;
            };
            let ShapeOwner::Body { layer } = owner else {
                if !shape.disabled {
                    let (s, center) = shape.world_shape(tree.global_transform(id));
                    self.add_area_shape(tree, body, s, center);
                }
                continue;
            };
            if shape.disabled {
                continue;
            }
            seen.insert(id);
            // A rigid body turns: register the box around its turned shape.
            let (s, center) = if tree.get_as::<crate::RigidBody2D>(body).is_some() {
                shape.turned_world_shape(tree.global_transform(id))
            } else {
                shape.world_shape(tree.global_transform(id))
            };
            let one_way = shape.one_way_collision;
            match self.shapes.get(&id) {
                Some(r) if r.owner == body && r.layer == layer && r.one_way == one_way => {
                    physics.update(r.handle, s, center);
                }
                _ => {
                    self.drop_shape(id, physics);
                    let handle = physics.register(s, center, CollisionMask::from_bits(layer));
                    self.owners.insert(handle, body);
                    if one_way {
                        self.one_way.insert(handle);
                    }
                    self.shapes.insert(
                        id,
                        Registered {
                            handle,
                            owner: body,
                            layer,
                            one_way,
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
        let gone: Vec<NodeId> = self
            .maps
            .ids()
            .filter(|id| !maps_seen.contains(id))
            .collect();
        for id in gone {
            self.maps.drop_map(id, physics, &mut self.owners);
        }
        let gone: Vec<NodeId> = self
            .carved
            .keys()
            .filter(|id| !carved_seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.drop_carved(id, physics);
        }
        self.warned.retain(|id| tree.contains(*id));
    }

    fn add_area_shape(&mut self, tree: &NodeTree, id: NodeId, shape: Shape, center: Vec2) {
        if let Some(area) = tree.get_as::<Area2D>(id) {
            self.area_shapes.push(AreaShape {
                area: id,
                layer: area.collision_layer,
                sees: if area.monitoring {
                    area.collision_mask
                } else {
                    0
                },
                shape,
                center,
            });
        }
    }

    /// The areas' shapes where the last sync left them, in tree order.
    pub(crate) fn area_shapes(&self) -> &[AreaShape] {
        &self.area_shapes
    }

    /// `found`, each node once, in tree order.
    pub(crate) fn in_tree_order(&self, mut found: Vec<NodeId>) -> Vec<NodeId> {
        found.sort_unstable();
        found.dedup();
        if found.len() < 2 {
            return found;
        }
        self.order
            .iter()
            .copied()
            .filter(|id| found.binary_search(id).is_ok())
            .collect()
    }

    /// Register `runs` for node `id` on `layer`, their handles reporting
    /// `owner`; again only when they, the owner or the layer changed.
    fn sync_runs(
        &mut self,
        id: NodeId,
        owner: NodeId,
        layer: u32,
        runs: Vec<(Shape, Vec2)>,
        physics: &mut dyn PhysicsServer,
    ) {
        if self
            .carved
            .get(&id)
            .is_some_and(|m| m.owner == owner && m.layer == layer && m.runs == runs)
        {
            return;
        }
        // What only moved keeps its handles: a felled tree has hundreds.
        if let Some(m) = self.carved.get_mut(&id)
            && m.owner == owner
            && m.layer == layer
            && m.runs.len() == runs.len()
        {
            for (h, (shape, center)) in m.handles.iter().zip(&runs) {
                physics.update(*h, *shape, *center);
            }
            m.runs = runs;
            return;
        }
        self.drop_carved(id, physics);
        let handles = runs
            .iter()
            .map(|(shape, center)| {
                let h = physics.register(*shape, *center, CollisionMask::from_bits(layer));
                self.owners.insert(h, owner);
                h
            })
            .collect();
        self.carved.insert(
            id,
            CarvedRuns {
                owner,
                layer,
                runs,
                handles,
            },
        );
    }

    fn drop_carved(&mut self, id: NodeId, physics: &mut dyn PhysicsServer) {
        if let Some(m) = self.carved.remove(&id) {
            for h in m.handles {
                physics.unregister(h);
                self.owners.remove(&h);
            }
        }
    }

    fn drop_shape(&mut self, id: NodeId, physics: &mut dyn PhysicsServer) {
        if let Some(r) = self.shapes.remove(&id) {
            physics.unregister(r.handle);
            self.owners.remove(&r.handle);
            self.one_way.remove(&r.handle);
        }
    }

    /// `handle` stops kinematic bodies only from above: a one-way tile's
    /// or a `one_way_collision` shape's (v0.5 P1).
    pub(crate) fn is_one_way(&self, handle: u64) -> bool {
        self.one_way.contains(&handle) || self.maps.is_one_way(handle)
    }

    /// The server handles of `body`'s shapes, with each shape node.
    pub(crate) fn handles_of(&self, body: NodeId) -> Vec<(NodeId, u64)> {
        self.shapes
            .iter()
            .filter(|(_, r)| r.owner == body)
            .map(|(shape, r)| (*shape, r.handle))
            .collect()
    }

    /// The server handles of the carvable sprites' boxes `body` owns.
    pub(crate) fn run_handles_of(&self, body: NodeId) -> impl Iterator<Item = u64> + '_ {
        self.carved
            .values()
            .filter(move |m| m.owner == body)
            .flat_map(|m| m.handles.iter().copied())
    }

    /// The `Matter2D`s that collide, in tree order.
    pub(crate) fn matters(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.matters.iter().copied()
    }

    /// `handle` is a piece of a `Matter2D`'s ground.
    pub(crate) fn is_matter(&self, handle: u64) -> bool {
        self.body_of(handle)
            .is_some_and(|id| self.matters.contains(&id))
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
                    if let Some(sprite) = tree.get_as::<CarvableSprite>(child) {
                        for (s, center) in carvable_boxes(tree, child, sprite) {
                            for handle in physics.query_overlaps(&s, center, mask) {
                                if let Some(body) = self.body_of(handle)
                                    && body != id
                                    && !self.matters.contains(&body)
                                {
                                    bodies.insert(body);
                                }
                            }
                        }
                        continue;
                    }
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
                            && !self.matters.contains(&body)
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

    /// The same for the other areas each monitoring area overlaps (ADR-165):
    /// what came and went, for the live `areas` in their order, and the
    /// areas with any other in them.
    pub(crate) fn detect_areas(
        &mut self,
        areas: impl Iterator<Item = NodeId>,
    ) -> (Vec<AreaEvent>, HashMap<NodeId, Vec<NodeId>>) {
        let now = self.areas_met();
        let mut events = Vec::new();
        if now == self.met {
            return (events, now);
        }
        for area in areas {
            let new = now.get(&area).map_or(&[][..], |l| l);
            let old = self.met.get(&area).map_or(&[][..], |l| l);
            if new == old {
                continue;
            }
            for &body in old.iter().filter(|b| new.binary_search(b).is_err()) {
                events.push(AreaEvent::Exited { area, body });
            }
            for &body in new.iter().filter(|b| old.binary_search(b).is_err()) {
                events.push(AreaEvent::Entered { area, body });
            }
        }
        // Areas no longer in the tree are forgotten with what they held.
        self.met = now.clone();
        (events, now)
    }

    /// Area → the other areas it sees now, sorted; only those with any. Only
    /// shapes beside each other from left to right are compared.
    fn areas_met(&self) -> HashMap<NodeId, Vec<NodeId>> {
        let mut row: Vec<_> = self
            .area_shapes
            .iter()
            .map(|s| (s.shape.aabb_at(s.center), s))
            .collect();
        row.sort_unstable_by(|(a, _), (b, _)| a.min.x.total_cmp(&b.min.x));
        // What each shape of `row` met.
        let mut met: Vec<Vec<NodeId>> = vec![Vec::new(); row.len()];
        for (i, (on, a)) in row.iter().enumerate() {
            for (j, (at, b)) in row.iter().enumerate().skip(i + 1) {
                if at.min.x > on.max.x {
                    break;
                }
                let (a_sees, b_sees) = (a.sees & b.layer != 0, b.sees & a.layer != 0);
                if (a_sees || b_sees)
                    && a.area != b.area
                    && at.min.y <= on.max.y
                    && on.min.y <= at.max.y
                    && overlaps(a.center, &a.shape, b.center, &b.shape)
                {
                    if a_sees {
                        met[i].push(b.area);
                    }
                    if b_sees {
                        met[j].push(a.area);
                    }
                }
            }
        }
        let mut by_area: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for ((_, shape), others) in row.iter().zip(met) {
            if !others.is_empty() {
                by_area.entry(shape.area).or_default().extend(others);
            }
        }
        for others in by_area.values_mut() {
            others.sort_unstable();
            others.dedup();
        }
        by_area
    }
}

/// A carvable sprite's collision boxes in world space: each box's
/// bounds after the sprite's scale and turn (a turned sprite, under a
/// rigid body, gets the box around each turned box).
pub(crate) fn carvable_boxes(
    tree: &NodeTree,
    id: NodeId,
    sprite: &CarvableSprite,
) -> Vec<(Shape, Vec2)> {
    let global = tree.global_transform(id);
    let (ax, ay) = (global.matrix2.x_axis, global.matrix2.y_axis);
    sprite
        .local_boxes()
        .map(|(center, half)| {
            let half_size = Vec2::new(
                (ax.x * half.x).abs() + (ay.x * half.y).abs(),
                (ax.y * half.x).abs() + (ay.y * half.y).abs(),
            );
            (Shape::Aabb { half_size }, global.transform_point2(center))
        })
        .collect()
}

fn shape_name(tree: &NodeTree, id: NodeId) -> String {
    tree.get(id)
        .map_or_else(|| format!("{id:?}"), |n| n.name().to_string())
}

/// A contact this shallow is a touch, not an overlap to push out of.
const TOUCH: f32 = 1e-4;
/// How deep (pixels) past what it fell in a sub-step a body may be in a
/// one-way surface and still land on it.
const ONE_WAY_SLACK: f32 = 0.5;
/// Matter is rough: what is up to this much steeper than a floor may be, in
/// degrees, still is one, and anything steeper is a wall (ADR-153).
const ROUGH: f32 = 8.0;
/// Deeper in matter than this, past what it moved (pixels), a body did not
/// walk into it: matter fell on it. It comes out upwards, `CLIMB` pixels a
/// `move_and_slide`.
const BURIED: f32 = 2.0;
const CLIMB: f32 = 2.0;
/// How fast a body gets up an edge of matter it walks into, in pixels a
/// `move_and_slide`: through snow, and on anything harder.
const WADE: [f32; 2] = [1.0, 2.0];
/// How far down it follows the ground it walks on, in pixels a
/// `move_and_slide`: down a slope, or when a grain rolls away under it.
const FOLLOW: f32 = 2.0;
/// How many steps it stays up when the snow it wades through slips away,
/// before it sinks with it, a pixel a step.
const CRUMBLES: u8 = 4;
/// At most this many sub-steps per `move_and_slide`.
const MAX_STEPS: usize = 64;

/// `move_and_slide` for `body`, the node `id` (ADR-070). `body` may be
/// checked out of the tree (its own callback is running): its place is
/// built from its parent's transform and its own, never read from the
/// tree. Moves by `velocity × dt` in sub-steps no longer than half its
/// smallest shape, pushing out of the deepest contact up to
/// `max_slides` times per sub-step and removing the velocity going
/// into each surface. Its own registered shapes are moved at once, so
/// the rest of the pass sees where it is. `true` if it hit anything.
pub(crate) fn slide(
    tree: &NodeTree,
    physics: &mut dyn PhysicsServer,
    id: NodeId,
    body: &mut KinematicBody2D,
    dt: f32,
) -> bool {
    let parent = tree.parent_transform(id);
    let global = parent * body.transform.to_affine();
    let origin = global.translation;
    let shapes: Vec<(NodeId, Shape, Vec2)> = tree
        .children(id)
        .iter()
        .filter_map(|&c| {
            let s = tree.get_as::<CollisionShape2D>(c)?;
            if s.disabled {
                return None;
            }
            let (shape, center) = s.world_shape(global * s.transform.to_affine());
            Some((c, shape, center - origin))
        })
        .collect();
    let stood = body.on_floor;
    body.on_floor = false;
    body.on_wall = false;
    body.on_ceiling = false;
    body.floor_normal = Vec2::ZERO;
    body.collisions.clear();

    let world = tree.physics_world();
    let own: HashSet<u64> = world
        .handles_of(id)
        .iter()
        .map(|(_, h)| *h)
        .chain(world.run_handles_of(id))
        .collect();
    let mask = CollisionMask::from_bits(body.collision_mask);
    let up = body.up_direction.try_normalize().unwrap_or(Vec2::NEG_Y);
    let floor_cos = body.floor_max_angle.to_radians().cos();
    let rough_cos = (body.floor_max_angle + ROUGH).to_radians().cos();
    let smallest = shapes
        .iter()
        .map(|(_, s, _)| match s {
            Shape::Aabb { half_size } | Shape::Ramp { half_size, .. } => half_size.min_element(),
            Shape::Circle { radius } => *radius,
        })
        .fold(f32::INFINITY, f32::min)
        .max(0.5);
    let motion = body.velocity * dt;
    let steps = if shapes.is_empty() {
        1
    } else {
        ((motion.length() / (smallest / 2.0)).ceil() as usize).clamp(1, MAX_STEPS)
    };

    let mut climbed = false;
    // The matter that stops it sideways, and the way out of it.
    let mut edge: Option<(u64, Vec2)> = None;
    let mut pos = origin;
    let mut velocity = body.velocity;
    for _ in 0..steps {
        let step = velocity * dt / steps as f32;
        pos += step;
        // How far this sub-step went down: a one-way surface holds only
        // what came onto it from above (v0.5 P1).
        let fell = (-step.dot(up)).max(0.0);
        // The way out of steep matter met in this sub-step.
        let mut steep: Option<Vec2> = None;
        for _ in 0..body.max_slides.max(1) {
            let mut deepest: Option<(u64, Contact)> = None;
            for (_, shape, offset) in &shapes {
                for (handle, c) in physics.query_contacts(shape, pos + *offset, mask) {
                    if own.contains(&handle) || c.penetration <= TOUCH {
                        continue;
                    }
                    if world.is_one_way(handle)
                        && (c.normal.dot(up) < floor_cos.max(0.5)
                            || c.penetration > fell + ONE_WAY_SLACK)
                    {
                        continue;
                    }
                    if climbed && world.is_matter(handle) {
                        continue;
                    }
                    if deepest.is_none_or(|(_, d)| c.penetration > d.penetration) {
                        deepest = Some((handle, c));
                    }
                }
            }
            let Some((handle, c)) = deepest else {
                break;
            };
            let (mut n, mut depth) = (c.normal, c.penetration);
            let matter = world.is_matter(handle);
            let floor_cos = if matter { rough_cos } else { floor_cos };
            let side = n;
            let along = n.dot(up);
            if matter {
                let out = (n - up * along).normalize_or_zero();
                if along >= floor_cos {
                    // A floor of matter carries a body straight up: on a
                    // slope it stands still, and climbs as fast as it walks.
                    (n, depth) = (up, depth / along);
                } else if along > 0.0 && out != Vec2::ZERO && steep.is_none_or(|s| s.dot(out) > 0.0)
                {
                    // Steep matter stops it like a wall: it does not ride
                    // up. Between two such sides it does, or it would sink
                    // in.
                    steep = Some(out);
                    (n, depth) = (out, depth / n.dot(out));
                }
                if depth > step.length() + BURIED {
                    climbed = true;
                    (n, depth) = (up, CLIMB);
                }
            }
            if matter && n.dot(up).abs() < 0.1 && body.velocity.dot(n) < -1.0 {
                edge = Some((handle, n));
            }
            pos += n * depth;
            let into = velocity.dot(n);
            if into < 0.0 {
                velocity -= n * into;
            }
            let along_up = n.dot(up);
            if along_up >= floor_cos {
                body.on_floor = true;
                body.floor_normal = side;
                body.stood_at = pos.dot(up);
            } else if along_up <= -floor_cos {
                body.on_ceiling = true;
            } else {
                body.on_wall = true;
            }
            body.collisions.push(SlideCollision {
                collider: world.body_of(handle).unwrap_or_default(),
                normal: n,
            });
        }
    }
    let mut waded = false;
    if let Some((handle, out)) = edge
        && stood
        && !climbed
        && body.velocity.dot(up) <= 0.0
    {
        // Walking into matter it stands before.
        let touches = |at: Vec2, slack: f32| {
            shapes.iter().any(|(_, shape, offset)| {
                physics
                    .query_contacts(shape, at + *offset, mask)
                    .iter()
                    .any(|(h, c)| !own.contains(h) && c.penetration > slack)
            })
        };
        let reach = Reach {
            out,
            up,
            high: body.matter_wade_height,
            steepest: rough_cos.acos().tan(),
        };
        let on = shapes
            .iter()
            .map(|(_, s, o)| s.aabb_at(*o))
            .reduce(|a, b| ember_core::Aabb::from_corners(a.min.min(b.min), a.max.max(b.max)));
        let base = origin + up * (body.stood_at - origin.dot(up));
        if let Some(on) = on
            && reach.can(base, on, physics, mask, &touches)
        {
            let snow = world
                .body_of(handle)
                .is_some_and(|id| crate::matter_bodies::snow_at(tree, id, reach.toe(origin, on)));
            let most = WADE[usize::from(!snow)];
            // Where it wants to go, as low as it can.
            let ahead = origin + body.velocity.reject_from(up) * dt;
            if touches(ahead + up * most, TOUCH) {
                // Beside the edge still.
                pos += up * (origin + up * most - pos).dot(up);
            } else {
                let (mut low, mut high) = (0.0, most);
                for _ in 0..8 {
                    let mid = (low + high) / 2.0;
                    if touches(ahead + up * mid, TOUCH) {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                pos = ahead + up * high;
            }
            velocity -= up * velocity.dot(up);
            body.wading = CRUMBLES;
            waded = true;
            body.on_floor = true;
            body.floor_normal = up;
        } else if (pos - origin).dot(out) > -0.05
            && touches(origin - up, TOUCH)
            && !touches(origin, 0.5)
        {
            // It gets no further: it stands, or it would tremble between
            // the floor and the steep side.
            pos = origin;
            velocity = Vec2::ZERO;
            body.on_floor = true;
            if body.floor_normal == Vec2::ZERO {
                body.floor_normal = up;
            }
        }
    }
    if body.wading > 0 && !waded {
        let high = origin.dot(up) - body.stood_at;
        body.wading -= u8::from(body.wading > 1);
        if body.on_floor || body.velocity.dot(up) > 0.0 || high <= 0.0 {
            body.wading = 0;
        } else {
            // The edge slipped from under it.
            let pushes = body.velocity.reject_from(up).length() > 1.0;
            let sinks = if pushes && body.wading > 1 {
                0.0
            } else {
                high.min(1.0)
            };
            pos += up * ((origin - pos).dot(up) - sinks);
            velocity -= up * velocity.dot(up);
            body.on_floor = true;
            body.floor_normal = up;
        }
    }
    if stood
        && !body.on_floor
        && !climbed
        && body.velocity.dot(up) <= 0.0
        && world.matters().next().is_some()
    {
        // The first contact under it, if that is a floor of matter.
        let under = |down: f32| {
            let mut first: Option<(u64, Contact)> = None;
            for (_, shape, offset) in &shapes {
                for (h, c) in physics.query_contacts(shape, pos - up * down + *offset, mask) {
                    let deeper = first.is_none_or(|(_, d)| c.penetration > d.penetration);
                    if !own.contains(&h) && c.penetration > TOUCH && deeper {
                        first = Some((h, c));
                    }
                }
            }
            first
        };
        if under(0.0).is_none() && under(FOLLOW).is_some() {
            let (mut low, mut high) = (0.0, FOLLOW);
            for _ in 0..8 {
                let mid = (low + high) / 2.0;
                if under(mid).is_none() {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            if let Some((h, c)) = under(high)
                && world.is_matter(h)
                && c.normal.dot(up) >= rough_cos
            {
                pos -= up * low;
                velocity -= up * velocity.dot(up);
                body.on_floor = true;
                body.floor_normal = c.normal;
                body.stood_at = pos.dot(up);
            }
        }
    }
    body.asked = body.velocity;
    body.velocity = velocity;
    body.transform.position = parent.inverse().transform_point2(pos);
    for (shape_node, handle) in world.handles_of(id) {
        if let Some((_, shape, offset)) = shapes.iter().find(|(n, ..)| *n == shape_node) {
            physics.update(handle, *shape, pos + *offset);
        }
    }
    !body.collisions.is_empty()
}

/// Whether a body can get up the edge of matter it walks into.
struct Reach {
    /// Away from the edge, and up.
    out: Vec2,
    up: Vec2,
    high: f32,
    /// Pixels up for one along, on the steepest floor of matter.
    steepest: f32,
}

impl Reach {
    /// The middle of the lower front corner of the box `on` round a body at
    /// `at`, a hair ahead of it.
    fn toe(&self, at: Vec2, on: ember_core::Aabb) -> Vec2 {
        let (mid, half) = (on.center(), on.half_size());
        at + mid - self.out * (half.dot(self.out.abs()) + 0.75) - self.up * half.dot(self.up.abs())
    }

    /// There is room for the body `high` above `base`, where it last stood,
    /// and what lies ahead is an edge and not a steep slope: the ground a
    /// little further on is no higher than a floor would reach.
    fn can(
        &self,
        base: Vec2,
        on: ember_core::Aabb,
        physics: &dyn PhysicsServer,
        mask: CollisionMask,
        touches: &dyn Fn(Vec2, f32) -> bool,
    ) -> bool {
        if self.high <= 0.0 {
            return false;
        }
        let over = base + self.up * self.high;
        if touches(over, 0.5) || touches(over - self.out * 2.0, 0.5) {
            return false;
        }
        let toe = self.toe(base, on);
        let probe = Shape::Aabb {
            half_size: Vec2::splat(0.25),
        };
        [1.0, 2.0].iter().any(|times| {
            let far = self.high * times;
            let at = toe - self.out * far + self.up * (far * self.steepest).max(self.high);
            physics.query_overlaps(&probe, at, mask).is_empty()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node2D, Servers, StaticBody2D};
    use ember_servers::{LinearPhysics, MockAudio, MockRenderer};

    /// `slide` on a body checked out of the tree: it moves the copy it
    /// is given, from that copy's place, and leaves the tree's alone.
    #[test]
    fn a_checked_out_body_slides_from_its_own_copy() {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let floor = tree.insert(StaticBody2D::new().at(Vec2::new(0.0, 100.0)));
        tree.attach(floor, root).unwrap();
        let shape = tree.insert(CollisionShape2D::rect(Vec2::new(200.0, 20.0)));
        tree.attach(shape, floor).unwrap();
        let id = tree.insert(KinematicBody2D::new().at(Vec2::new(0.0, 80.0)));
        tree.attach(id, root).unwrap();
        let own = tree.insert(CollisionShape2D::rect(Vec2::splat(10.0)));
        tree.attach(own, id).unwrap();

        let (mut r, mut a, mut p) = (MockRenderer::new(), MockAudio::new(), LinearPhysics::new());
        let input = ember_input::Input::default();
        let mut servers = Servers {
            rendering: &mut r,
            audio: &mut a,
            physics: &mut p,
            input: &input,
            assets: None,
            scripts: None,
        };
        tree.flush(&mut servers);
        tree.physics_process(&mut servers, 0.0);

        let mut copy = tree.get_as::<KinematicBody2D>(id).unwrap().clone();
        copy.velocity = Vec2::new(0.0, 600.0);
        // The tree's copy is far away: reading it would miss the floor.
        tree.get_as_mut::<KinematicBody2D>(id)
            .unwrap()
            .transform
            .position
            .x = 5000.0;

        assert!(slide(&tree, &mut p, id, &mut copy, 0.1));
        assert!((copy.transform.position.y - 85.0).abs() < 0.01);
        assert!(copy.is_on_floor());
        assert_eq!(copy.slide_collisions()[0].collider, floor);
        let left = tree.get_as::<KinematicBody2D>(id).unwrap();
        assert_eq!(left.transform.position, Vec2::new(5000.0, 80.0));
    }
}
