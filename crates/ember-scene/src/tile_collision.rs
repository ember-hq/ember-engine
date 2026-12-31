//! Tile maps' colliding runs, registered with the `PhysicsServer` row
//! by row (v0.5 T1, ADR-120; the runs themselves are ADR-070's).
//!
//! A map says, per row, the revision of its last change. Each step the
//! physics world rebuilds only the rows whose revision moved since it
//! last looked: digging one cell re-registers the runs of one row, not
//! the whole map. Everything is rebuilt when the map moved, its layer
//! or cell size changed, or it says its layout changed (rows added or
//! dropped, a new tile set, a shifted origin).
//!
//! Kept apart from `physics_world.rs` so the physics library can change
//! there without touching tiles: it only calls [`TileBodies::sync`] and
//! [`TileBodies::drop_map`].

use crate::NodeId;
use ember_core::math::Rect;
use ember_servers::physics::Shape;
use ember_servers::{CollisionMask, PhysicsServer};
use glam::{Affine2, Vec2};
use std::collections::{HashMap, HashSet};

/// A node whose cells collide: `TileMap`, `ChunkedTileMap`, the columns
/// of a `SurfaceLayer2D` (v0.5 W2) and a `Matter2D` near bodies (ADR-153).
pub(crate) trait TileCollider {
    /// The layers its colliding cells are on; `0` for none.
    fn collision_layer(&self) -> u32;
    fn collision_cell_size(&self) -> Vec2;
    /// Moves with every change of a cell.
    fn collision_revision(&self) -> u64;
    /// Moves when everything must be rebuilt.
    fn collision_layout(&self) -> u64;
    /// Every row that may hold runs, with its revision.
    fn collision_rows(&self, f: &mut dyn FnMut(i64, u64));
    /// The runs of `row`, in the map's own space.
    fn collision_row_runs(&self, row: i64, out: &mut Vec<Rect>);
    /// The pieces of `row`, in the map's own space: its runs as boxes,
    /// unless the collider has sloping pieces (a `SurfaceLayer2D` with
    /// `smooth_collision`, v0.5 P1).
    fn collision_row_pieces(&self, row: i64, out: &mut Vec<RowPiece>) {
        let mut runs = Vec::new();
        self.collision_row_runs(row, &mut runs);
        out.extend(runs.drain(..).map(RowPiece::boxed));
        self.collision_row_one_way(row, &mut runs);
        out.extend(runs.into_iter().map(|r| RowPiece {
            one_way: true,
            ..RowPiece::boxed(r)
        }));
    }
    /// The runs of `row`'s one-way tiles (v0.5 P1), apart from the
    /// others: they stop kinematic bodies only from above.
    fn collision_row_one_way(&self, _row: i64, _out: &mut Vec<Rect>) {}
}

/// One colliding piece of a row (v0.5 P1, ADR-129): the box `rect`, its
/// top-left corner lowered by `drop[0]` and its top-right by `drop[1]`,
/// `joined` where the same surface goes on past a side (see
/// [`Shape::Ramp`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RowPiece {
    pub rect: Rect,
    pub drop: [f32; 2],
    pub joined: [bool; 2],
    /// Stops kinematic bodies only from above (a one-way tile).
    pub one_way: bool,
    /// Register it as a [`Shape::Ramp`] even where it is flat, so `joined`
    /// counts.
    pub ramp: bool,
    /// Where it is one of many pieces of solid ground: how far the surface
    /// is lowered one cell past each side, as `drop`. Rigid bodies then slide
    /// over the joined sides; an open side is a wall.
    pub past: Option<[f32; 2]>,
    /// How far down from the box's top the ground past each side goes: lower
    /// down a joined side is a wall.
    pub under: [f32; 2],
}

impl RowPiece {
    pub(crate) fn boxed(rect: Rect) -> Self {
        Self {
            rect,
            drop: [0.0; 2],
            joined: [false; 2],
            one_way: false,
            ramp: false,
            past: None,
            under: [rect.h; 2],
        }
    }

    /// The piece's shape and centre after `global` (whose scale only is
    /// used for the size: tile colliders do not turn).
    /// How far under a placed ramp's top the ground past each side ends;
    /// `None`: it goes all the way down.
    fn ends_under(&self, global: Affine2) -> Option<[f32; 2]> {
        let ramp = self.drop != [0.0; 2] || self.ramp;
        let ends = ramp && self.under.iter().any(|u| *u < f32::MAX);
        let scale = global.matrix2.y_axis.length();
        ends.then(|| self.under.map(|u| u * scale))
    }

    pub(crate) fn placed(&self, global: Affine2) -> (Shape, Vec2) {
        let r = self.rect;
        let scale = Vec2::new(
            global.matrix2.x_axis.length(),
            global.matrix2.y_axis.length(),
        );
        let center = global.transform_point2(Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0));
        let half_size = (Vec2::new(r.w, r.h) * scale / 2.0).abs();
        let shape = if self.drop == [0.0; 2] && !self.ramp {
            Shape::Aabb { half_size }
        } else {
            Shape::Ramp {
                half_size,
                drop: self.drop.map(|d| d * scale.y),
                joined: self.joined,
            }
        };
        (shape, center)
    }

    /// The piece's corners in the map's own space, clockwise on screen
    /// from the top-left (a ramp dropped to its bottom repeats one).
    pub(crate) fn corners(&self) -> [Vec2; 4] {
        let r = self.rect;
        [
            Vec2::new(r.x, r.y + self.drop[0].clamp(0.0, r.h)),
            Vec2::new(r.x + r.w, r.y + self.drop[1].clamp(0.0, r.h)),
            Vec2::new(r.x + r.w, r.y + r.h),
            Vec2::new(r.x, r.y + r.h),
        ]
    }
}

/// `node` as a [`TileCollider`], if it is one.
pub(crate) fn as_collider(node: &dyn crate::Node) -> Option<&dyn TileCollider> {
    let any = node.as_any();
    if let Some(map) = any.downcast_ref::<crate::TileMap>() {
        return Some(map);
    }
    if let Some(layer) = any.downcast_ref::<crate::SurfaceLayer2D>() {
        return Some(layer);
    }
    if let Some(matter) = any.downcast_ref::<crate::Matter2D>() {
        return Some(matter);
    }
    any.downcast_ref::<crate::ChunkedTileMap>()
        .map(|m| m as &dyn TileCollider)
}

/// One row's registered runs.
struct RowBodies {
    rev: u64,
    handles: Vec<u64>,
}

/// One map, as registered.
struct MapBodies {
    layer: u32,
    global: Affine2,
    cell_size: Vec2,
    layout: u64,
    revision: u64,
    rows: HashMap<i64, RowBodies>,
}

/// Every tile map's registered runs.
#[derive(Default)]
pub(crate) struct TileBodies {
    maps: HashMap<NodeId, MapBodies>,
    /// The handles of one-way pieces.
    one_way: HashSet<u64>,
}

impl TileBodies {
    /// Make the server hold `map`'s runs at `global` (the map's own space
    /// to world space), rebuilding only rows that changed. `owners`
    /// learns each new handle's node, and forgets dropped ones.
    pub(crate) fn sync(
        &mut self,
        id: NodeId,
        map: &dyn TileCollider,
        global: Affine2,
        physics: &mut dyn PhysicsServer,
        owners: &mut HashMap<u64, NodeId>,
    ) {
        let layer = map.collision_layer();
        let cell_size = map.collision_cell_size();
        let layout = map.collision_layout();
        let revision = map.collision_revision();
        let same = self.maps.get(&id).is_some_and(|m| {
            m.layer == layer && m.global == global && m.cell_size == cell_size && m.layout == layout
        });
        if !same {
            self.drop_map(id, physics, owners);
            self.maps.insert(
                id,
                MapBodies {
                    layer,
                    global,
                    cell_size,
                    layout,
                    // Nothing seen yet: every row is new.
                    revision: u64::MAX,
                    rows: HashMap::new(),
                },
            );
        }
        let entry = self.maps.get_mut(&id).expect("inserted above");
        if entry.revision == revision {
            return;
        }
        entry.revision = revision;
        let mut seen = HashSet::new();
        let mut stale = Vec::new();
        map.collision_rows(&mut |row, rev| {
            seen.insert(row);
            if entry.rows.get(&row).is_none_or(|r| r.rev != rev) {
                stale.push((row, rev));
            }
        });
        let mut runs = Vec::new();
        for (row, rev) in stale {
            if let Some(old) = entry.rows.remove(&row) {
                for h in old.handles {
                    physics.unregister(h);
                    owners.remove(&h);
                    self.one_way.remove(&h);
                }
            }
            runs.clear();
            map.collision_row_pieces(row, &mut runs);
            let handles = runs
                .iter()
                .map(|piece| {
                    let (shape, center) = piece.placed(global);
                    let h = physics.register(shape, center, CollisionMask::from_bits(layer));
                    if let Some(under) = piece.ends_under(global) {
                        physics.set_ramp_under(h, under);
                    }
                    owners.insert(h, id);
                    if piece.one_way {
                        self.one_way.insert(h);
                    }
                    h
                })
                .collect();
            entry.rows.insert(row, RowBodies { rev, handles });
        }
        // Rows the map no longer has (an endless map's dropped chunks).
        let gone: Vec<i64> = entry
            .rows
            .keys()
            .filter(|r| !seen.contains(r))
            .copied()
            .collect();
        for row in gone {
            if let Some(old) = entry.rows.remove(&row) {
                for h in old.handles {
                    physics.unregister(h);
                    owners.remove(&h);
                    self.one_way.remove(&h);
                }
            }
        }
    }

    /// Unregister everything of `id`.
    pub(crate) fn drop_map(
        &mut self,
        id: NodeId,
        physics: &mut dyn PhysicsServer,
        owners: &mut HashMap<u64, NodeId>,
    ) {
        if let Some(m) = self.maps.remove(&id) {
            for row in m.rows.into_values() {
                for h in row.handles {
                    physics.unregister(h);
                    owners.remove(&h);
                    self.one_way.remove(&h);
                }
            }
        }
    }

    /// `handle` is a one-way piece's.
    pub(crate) fn is_one_way(&self, handle: u64) -> bool {
        self.one_way.contains(&handle)
    }

    /// The maps registered now.
    pub(crate) fn ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.maps.keys().copied()
    }

    /// How many handles `id` holds (tests).
    #[cfg(test)]
    pub(crate) fn handle_count(&self, id: NodeId) -> usize {
        self.maps
            .get(&id)
            .map_or(0, |m| m.rows.values().map(|r| r.handles.len()).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeTree, TileMap, TileSet};
    use ember_servers::LinearPhysics;
    use std::sync::Arc;

    fn handles(bodies: &TileBodies, id: NodeId, row: i64) -> Vec<u64> {
        bodies.maps[&id].rows[&row].handles.clone()
    }

    /// Digging one cell re-registers that row's runs only.
    #[test]
    fn an_edit_rebuilds_only_its_row() {
        let set = TileSet::from_ron("(tiles: [(symbol: '#')])").unwrap();
        let mut map = TileMap::from_rows(&["####", "####", "####"], Vec2::splat(16.0))
            .with_tile_set(Arc::new(set));
        map.collision_layer = 1;
        let mut tree = NodeTree::new();
        let id = tree.insert(map);
        let mut physics = LinearPhysics::new();
        let mut owners = HashMap::new();
        let mut bodies = TileBodies::default();
        let sync = |tree: &NodeTree, b: &mut TileBodies, p: &mut LinearPhysics, o: &mut _| {
            let map = tree.get_as::<TileMap>(id).unwrap();
            b.sync(id, map, Affine2::IDENTITY, p, o);
        };
        sync(&tree, &mut bodies, &mut physics, &mut owners);
        let before: Vec<Vec<u64>> = (0..3).map(|r| handles(&bodies, id, r)).collect();
        assert_eq!(physics.len(), 3);
        tree.get_as_mut::<TileMap>(id).unwrap().place(1, 1, None);
        sync(&tree, &mut bodies, &mut physics, &mut owners);
        assert_eq!(handles(&bodies, id, 0), before[0]);
        assert_eq!(handles(&bodies, id, 2), before[2]);
        assert_ne!(handles(&bodies, id, 1), before[1]);
        assert_eq!(handles(&bodies, id, 1).len(), 2, "split in two");
        assert_eq!(physics.len(), 4);
        assert_eq!(owners.len(), 4);
        assert_eq!(bodies.handle_count(id), 4);
        // Nothing changed: nothing is touched.
        sync(&tree, &mut bodies, &mut physics, &mut owners);
        assert_eq!(handles(&bodies, id, 1).len(), 2);
        bodies.drop_map(id, &mut physics, &mut owners);
        assert_eq!(physics.len(), 0);
        assert!(owners.is_empty());
    }
}
