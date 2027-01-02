//! What a tool sees of maps and ways (ADR-165): the free places to draw, and
//! why there is no way. None of it changes the tree.

use crate::nav::why::Cells;
use crate::nav::{Look, each_blocker};
use crate::{NavAgent2D, NavMap2D, NodeId, NodeTree};
use glam::Vec2;

/// Why there is no way between two places ([`NodeTree::why_no_way`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoWay {
    /// The place that is off the map or in something, if that is why.
    pub end: Option<Vec2>,
    /// What is in the way, and where: bodies, tile maps, matter.
    pub blockers: Vec<(NodeId, Vec2)>,
    /// Without any one of `blockers` there would be a way, the smallest
    /// first. Else they close it together.
    pub alone: bool,
    /// The widest gap between the two, and the largest `agent_radius` that
    /// fits it: less than the map's.
    pub gap: Option<(Vec2, f32)>,
}

impl NodeTree {
    /// A copy of the `NavMap2D` `id`, up to date with the tree: for a tool
    /// that looks at a game and changes nothing in it.
    pub fn nav_map(&self, id: NodeId) -> Option<NavMap2D> {
        let mut map = self.get_as::<NavMap2D>(id)?.clone();
        self.read_nav_map_copy(id, &mut map);
        Some(map)
    }

    /// Brings `map`, a copy of the `NavMap2D` `id`, up to date once more
    /// after its [`refresh`](NavMap2D::refresh).
    pub fn read_nav_map_copy(&self, id: NodeId, map: &mut NavMap2D) {
        let origin = self.global_position(id);
        if let Some(look) = map.look(origin, true) {
            let found = crate::nav::blockers(self, &self.all_nodes(), &look, None);
            map.take(origin, &look, found, true);
        }
    }

    /// The map a `NavAgent2D` of `radius` at `at` takes when it names none:
    /// of those it is on the tightest it fits in, else the nearest.
    pub fn nav_map_at(&self, at: Vec2, radius: f32) -> Option<NodeId> {
        let maps = self.all_nodes().into_iter();
        crate::library::nav_agent::nearest_map(maps.filter_map(|id| self.nav_place(id)), at, radius)
    }

    /// The map the `NavAgent2D` `id` takes.
    pub fn nav_map_of(&self, id: NodeId) -> Option<NodeId> {
        let agent = self.get_as::<NavAgent2D>(id)?;
        if agent.map.is_empty() {
            return self.nav_map_at(self.global_position(id), agent.radius);
        }
        self.find(id, &agent.map)
            .filter(|id| self.get_as::<NavMap2D>(*id).is_some())
    }

    /// Why `map`, a copy of the `NavMap2D` `id` ([`nav_map`](Self::nav_map)),
    /// has no way from `from` to `to`.
    pub fn why_no_way(&self, id: NodeId, map: &NavMap2D, from: Vec2, to: Vec2) -> NoWay {
        let mut why = NoWay::default();
        let Some(cells) = map.cells(self.global_position(id)) else {
            return why;
        };
        let radius = map.agent_radius;
        let (mut nodes, mut blockers) = (Vec::new(), Vec::new());
        let look = Look {
            matter: 1,
            ..map.look_all(self.global_position(id))
        };
        each_blocker(self, &self.all_nodes(), &look, None, &mut |node, b| {
            let place = nodes.iter().position(|n| *n == node);
            let place = place.unwrap_or_else(|| {
                nodes.push(node);
                nodes.len() - 1
            });
            blockers.push((place as u32, b));
        });
        for end in [from, to] {
            let near = map.nearest(end);
            if near.is_some_and(|p| p.distance(end) <= map.slack()) {
                continue;
            }
            // In something, or nowhere near the map.
            why.end = Some(end);
            for (node, b) in &blockers {
                let id = nodes[*node as usize];
                let known = why.blockers.iter().any(|(n, _)| *n == id);
                if !known && b.distance(end.as_dvec2()) < f64::from(radius) {
                    why.blockers.push((id, end));
                }
            }
            return why;
        }
        let found = cells.why(&nodes, &blockers, radius, (from, to));
        (why.blockers, why.alone, why.gap) = (found.blockers, found.alone, found.gap);
        why
    }

    fn all_nodes(&self) -> Vec<NodeId> {
        let root = self.root();
        root.into_iter()
            .chain(root.into_iter().flat_map(|r| self.descendants(r)))
            .collect()
    }
}

impl NavMap2D {
    /// Where one can walk within `seen`, in the world, as pieces with four
    /// corners: of a copy from [`NodeTree::nav_map`], or of a map in a game.
    /// On a grid, what is smaller than `least` is put together.
    pub fn free_places(&self, seen: ember_core::math::Rect, least: f32) -> Vec<[Vec2; 4]> {
        let seen = ember_core::Aabb {
            min: Vec2::new(seen.x, seen.y),
            max: Vec2::new(seen.x + seen.w, seen.y + seen.h),
        };
        let mut out = Vec::new();
        self.each_free_place(seen, least, &mut |piece| out.push(piece));
        out
    }

    /// For [`NodeTree::why_no_way`]: its own cells, or for a mesh small ones.
    fn cells(&self, origin: Vec2) -> Option<Cells> {
        let b = self.extent();
        if let Some(([columns, rows], outside)) = self.grid_cells() {
            return Some(Cells {
                origin: (b.min + origin).as_dvec2(),
                cell: f64::from(self.cell_size),
                columns,
                rows,
                outside,
            });
        }
        if !self.problem().is_empty() {
            return None;
        }
        let size = b.max - b.min;
        let cell = (self.agent_radius / 2.0).max(size.max_element() / 400.0);
        let cell = cell.max(1.0);
        let (columns, rows) = ((size.x / cell).ceil(), (size.y / cell).ceil());
        let mut cells = Cells {
            origin: (b.min + origin).as_dvec2(),
            cell: f64::from(cell),
            columns: columns as usize,
            rows: rows as usize,
            outside: Vec::new(),
        };
        cells.outside = (0..cells.columns * cells.rows)
            .map(|i| {
                let at = Vec2::new((i % cells.columns) as f32, (i / cells.columns) as f32);
                !self.in_outline(b.min + (at + 0.5) * cell)
            })
            .collect();
        Some(cells)
    }
}
