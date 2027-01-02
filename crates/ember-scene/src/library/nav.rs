//! `NavMap2D`: where one can walk, and the way from here to there
//! (ADR-165).

use crate::nav::grid::{Grid, MAX_CELLS, PLAIN};
use crate::nav::mesh::{MAX_FAR, Mesh};
use crate::nav::{self, Blocker, Look};
use crate::{Node, NodeTree};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Aabb, Variant, VariantValue};
use ember_macros::Node;
use glam::{DVec2, Vec2};

/// What a [`NavMap2D`] is made of.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavMode {
    /// Square cells.
    #[default]
    Grid,
    /// An outline cut into convex pieces.
    Mesh,
}

impl VariantValue for NavMode {
    fn to_variant(&self) -> Variant {
        Variant::String(
            match self {
                Self::Grid => "Grid",
                Self::Mesh => "Mesh",
            }
            .into(),
        )
    }

    fn from_variant(v: &Variant) -> Option<Self> {
        match v.as_str()? {
            "Grid" => Some(Self::Grid),
            "Mesh" => Some(Self::Mesh),
            _ => None,
        }
    }
}

/// Whether a way over a grid goes slanted from cell to cell.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Diagonals {
    /// It keeps to rows and columns.
    Never,
    /// Between two blocked cells too.
    Always,
    /// Only where both cells beside it are free.
    #[default]
    WhenFree,
}

impl VariantValue for Diagonals {
    fn to_variant(&self) -> Variant {
        Variant::String(
            match self {
                Self::Never => "Never",
                Self::Always => "Always",
                Self::WhenFree => "WhenFree",
            }
            .into(),
        )
    }

    fn from_variant(v: &Variant) -> Option<Self> {
        match v.as_str()? {
            "Never" => Some(Self::Never),
            "Always" => Some(Self::Always),
            "WhenFree" => Some(Self::WhenFree),
            _ => None,
        }
    }
}

/// The most [`NavMap2D::set_cost`] takes.
const MAX_COST: f32 = 1000.0;
/// How many pixels of matter a square of a mesh's is wide: each grain on its
/// own would make thousands of pieces.
const COARSE: usize = 8;

/// What a map was made from: with anything else it is made anew.
#[derive(Debug, Clone, PartialEq)]
struct Setup {
    origin: Vec2,
    size: Vec2,
    mode: NavMode,
    cell_size: f32,
    agent_radius: f32,
    mask: u32,
    diagonals: Diagonals,
    outline: Vec<Vec2>,
}

#[derive(Debug, Clone, Default)]
enum Made {
    /// Not read yet, or something is wrong with it.
    #[default]
    Nothing,
    Grid(Box<Grid>),
    Mesh(Box<Mesh>),
}

/// A rectangle of the world that knows where one can walk, and finds the
/// way (ADR-165). It begins at the node's place and is `size` wide.
///
/// What blocks are the shapes of `StaticBody2D`s and `RigidBody2D`s, tile
/// maps, surface layers and matter on the layers of `collision_mask`, as
/// the boxes and circles the physics meets. Areas do not, nor does a
/// `KinematicBody2D`: it is what walks.
///
/// It reads the scene at its first use, or at the first physics step, and
/// again only where [`refresh`](Self::refresh) says. After a change of its
/// properties or its place, call `refresh` too. Its rotation and scale do
/// not count.
///
/// [`NodeContext::nav_map`](crate::NodeContext::nav_map) gives a map that is
/// up to date.
#[derive(Node, Debug, Clone)]
#[class_name = "NavMap2D"]
pub struct NavMap2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// How big the map is, in pixels, from the node's place to the right and
    /// down.
    #[export]
    pub size: Vec2,
    /// Grid: square cells, for rooms, mazes and tiles. Mesh: an outline cut
    /// into pieces, for large open places and slanted edges.
    #[export(enum = "Grid,Mesh")]
    pub mode: NavMode,
    /// Grid: the side of a cell, in pixels. Keep it at most twice
    /// `agent_radius`, or a thin wall may slip between two cells.
    #[export]
    pub cell_size: f32,
    /// How far from everything the middle of what walks stays, in pixels:
    /// half its width.
    #[export]
    pub agent_radius: f32,
    /// The layers that block the way, as bits: 1 is layer 1, 2 is layer 2, 4
    /// is layer 3, and they add up.
    #[export]
    pub collision_mask: u32,
    /// Grid: whether a way goes slanted. WhenFree: only where both cells
    /// beside it are free. Never: it keeps to rows and columns. Always:
    /// between two blocked cells too.
    #[export(enum = "Never,Always,WhenFree")]
    pub diagonals: Diagonals,
    /// Mesh: the corners round the place to walk in, in pixels from the
    /// node. Without them it is the rectangle of `size`.
    #[export]
    pub outline: Vec<Vec2>,
    // --- Runtime state (not saved) ---
    made: Made,
    from: Option<Setup>,
    /// What blocks it, settled.
    known: Vec<Blocker>,
    /// Where to read the scene again.
    stale: Option<Aabb>,
    /// Where it was read while a node was out of the tree: the next physics
    /// step looks once more.
    again: Option<Aabb>,
    /// Costs given before there was a grid.
    costs: Vec<(Aabb, u32)>,
    revision: u64,
    problem: String,
}

impl Default for NavMap2D {
    fn default() -> Self {
        Self {
            name: "NavMap2D".into(),
            transform: Transform2D::IDENTITY,
            size: Vec2::new(320.0, 180.0),
            mode: NavMode::Grid,
            cell_size: 16.0,
            agent_radius: 8.0,
            collision_mask: 1,
            diagonals: Diagonals::WhenFree,
            outline: Vec::new(),
            made: Made::Nothing,
            from: None,
            known: Vec::new(),
            stale: Some(nav::EVERYWHERE),
            again: None,
            costs: Vec::new(),
            revision: 0,
            problem: String::new(),
        }
    }
}

/// The box of `size` round `center`; everything for numbers that are none.
fn box_round(center: Vec2, size: Vec2) -> Aabb {
    let half = size.abs() / 2.0;
    let b = Aabb {
        min: center - half,
        max: center + half,
    };
    if b.min.is_nan() || b.max.is_nan() {
        nav::EVERYWHERE
    } else {
        b
    }
}

impl NavMap2D {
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

    /// Reads the whole scene again, before the next question to it or at the
    /// next physics step. Only what moved is worked out again.
    pub fn refresh(&mut self) {
        self.stale = Some(nav::EVERYWHERE);
    }

    /// [`refresh`](Self::refresh) for a box of `size` round `center`, in the
    /// world: where something came, went or moved. Cheaper in a large scene.
    pub fn refresh_at(&mut self, center: Vec2, size: Vec2) {
        let here = box_round(center, size);
        self.stale = Some(self.stale.map_or(here, |b| nav::around(b, here)));
    }

    /// What walking costs in the cells whose middle is in a box of `size`
    /// round `center`, in the world: 1 is plain ground, 2 is twice as slow,
    /// 0.5 a road, and 0 blocks. It counts at once and stays through
    /// `refresh`. An error for a mesh, and for a cost that is none.
    pub fn set_cost(&mut self, center: Vec2, size: Vec2, cost: f32) -> Result<(), String> {
        if self.mode != NavMode::Grid {
            return Err("only the Grid mode has costs".into());
        }
        if !(0.0..=MAX_COST).contains(&cost) {
            return Err(format!("a cost is from 0 to {MAX_COST}, not {cost}"));
        }
        if !center.is_finite() || !size.is_finite() {
            return Err("the place and the size have to be numbers".into());
        }
        let area = box_round(center, size);
        let cost = match (cost * PLAIN as f32).round() as u32 {
            0 if cost > 0.0 => 1,
            cost => cost,
        };
        if let Made::Grid(grid) = &mut self.made {
            self.revision += u64::from(grid.set_cost(area, cost));
        } else {
            // What it hides is not needed.
            self.costs
                .retain(|(b, _)| !(area.contains(b.min) && area.contains(b.max)));
            self.costs.push((area, cost));
        }
        Ok(())
    }

    /// The way from `from` to `to`, in the world: both and the corners
    /// between them, pulled tight. `None` when there is none.
    ///
    /// From a little inside a wall, as a body that leans on it is, the way
    /// first leads out.
    pub fn path(&mut self, from: Vec2, to: Vec2) -> Option<Vec<Vec2>> {
        self.find(from, to, false)
    }

    /// The way to `to`, or else to the nearest place one can get to. `None`
    /// only on a map without any free place.
    pub fn path_near(&mut self, from: Vec2, to: Vec2) -> Option<Vec<Vec2>> {
        self.find(from, to, true)
    }

    fn find(&mut self, from: Vec2, to: Vec2, near: bool) -> Option<Vec<Vec2>> {
        match &mut self.made {
            Made::Nothing => None,
            Made::Grid(grid) => {
                let setup = self.from.as_ref()?;
                grid.path(from, to, setup.agent_radius + setup.cell_size, near)
            }
            Made::Mesh(mesh) => {
                let radius = self.from.as_ref()?.agent_radius;
                mesh.path(from, to, 2.0 * radius, near)
            }
        }
    }

    /// Whether one can stand at `point`, in the world.
    pub fn can_walk(&self, point: Vec2) -> bool {
        match &self.made {
            Made::Nothing => false,
            Made::Grid(grid) => grid.can_walk(point),
            Made::Mesh(mesh) => mesh.can_walk(point),
        }
    }

    /// The place nearest to `point` where one can stand; `None` on a map
    /// without any.
    pub fn nearest(&self, point: Vec2) -> Option<Vec2> {
        match &self.made {
            Made::Nothing => None,
            Made::Grid(grid) => grid.nearest(point),
            Made::Mesh(mesh) => mesh.nearest(point),
        }
    }

    /// Moves whenever the map changed: a way found at another revision may
    /// be blocked by now. 0 before the scene was read.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What is wrong with its properties, so that there is no map; empty
    /// when nothing is.
    pub fn problem(&self) -> &str {
        &self.problem
    }

    /// The corners it is made in, from the node.
    fn corners(&self) -> Vec<Vec2> {
        if self.mode == NavMode::Mesh && self.outline.len() >= 3 {
            return self.outline.clone();
        }
        let s = self.size;
        vec![Vec2::ZERO, Vec2::new(s.x, 0.0), s, Vec2::new(0.0, s.y)]
    }

    /// The box round [`corners`](Self::corners).
    fn extent(&self) -> Aabb {
        let corners = self.corners();
        corners.iter().fold(
            Aabb {
                min: corners[0],
                max: corners[0],
            },
            |b, p| Aabb {
                min: b.min.min(*p),
                max: b.max.max(*p),
            },
        )
    }

    /// How many cells there are, or why there is no map.
    fn checked(&self, setup: &Setup) -> Result<[usize; 2], String> {
        let Setup {
            size, cell_size, ..
        } = setup;
        if !(setup.agent_radius >= 0.0 && setup.agent_radius.is_finite()) {
            let r = setup.agent_radius;
            return Err(format!("agent_radius is {r}: it has to be 0 or more"));
        }
        let corners = self.corners();
        let far = MAX_FAR as f32;
        if !corners.iter().all(|p| p.is_finite()) || !setup.origin.is_finite() {
            return Err("its place, size and outline have to be numbers".into());
        }
        if setup.mode == NavMode::Mesh {
            if corners.iter().any(|p| p.abs().max_element() > far) {
                return Err(format!("the outline goes further than {far} pixels"));
            }
            return Ok([0; 2]);
        }
        if size.min_element() <= 0.0 {
            return Err(format!("size is {size}: it has to be above 0"));
        }
        if !(*cell_size > 0.0 && cell_size.is_finite()) {
            return Err(format!("cell_size is {cell_size}: it has to be above 0"));
        }
        // A cell for a last bit of one, and none for a rounding.
        let count = |long: f32| {
            (f64::from(long) / f64::from(*cell_size) - 1e-3)
                .ceil()
                .max(1.0)
        };
        let (columns, rows) = (count(size.x), count(size.y));
        if columns * rows > MAX_CELLS as f64 {
            return Err(format!(
                "{columns} x {rows} cells, and the most is {MAX_CELLS}: make cell_size larger"
            ));
        }
        Ok([columns as usize, rows as usize])
    }

    /// What to ask the scene for, if it is to be read again: `origin` is
    /// where the node is, and `step` says that a physics step asks.
    pub(crate) fn look(&self, origin: Vec2, step: bool) -> Option<Look> {
        let again = self.again.filter(|_| step);
        let stale = match (self.stale, again) {
            (Some(a), Some(b)) => nav::around(a, b),
            (a, b) => a.or(b)?,
        };
        let setup = self.setup(origin);
        let whole = self.extent();
        let whole = Aabb {
            min: whole.min + origin,
            max: whole.max + origin,
        };
        let anew = self.from.as_ref() != Some(&setup);
        let area = if anew {
            whole
        } else {
            Aabb {
                min: whole.min.max(stale.min),
                max: whole.max.min(stale.max),
            }
        };
        let coarse = setup.mode == NavMode::Mesh;
        // A cell reaches over the edge of the map.
        let more = if coarse { 0.0 } else { self.cell_size };
        Some(Look {
            mask: self.collision_mask,
            area: nav::grown(area, self.agent_radius + more),
            matter: if coarse { COARSE } else { 1 },
        })
    }

    fn setup(&self, origin: Vec2) -> Setup {
        Setup {
            origin,
            size: self.size,
            mode: self.mode,
            cell_size: self.cell_size,
            agent_radius: self.agent_radius,
            mask: self.collision_mask,
            diagonals: self.diagonals,
            outline: self.outline.clone(),
        }
    }

    /// Takes what [`look`](Self::look) asked for. Without `whole` something
    /// may be missing in it, and the next physics step reads it again.
    pub(crate) fn take(&mut self, origin: Vec2, look: &Look, found: Vec<Blocker>, whole: bool) {
        let stale = self.stale.take();
        if !whole {
            self.again = self
                .again
                .map_or(stale, |b| Some(stale.map_or(b, |a| nav::around(a, b))));
        }
        let setup = self.setup(origin);
        let anew = self.from.as_ref() != Some(&setup);
        let before = std::mem::take(&mut self.known);
        let before = if anew { Vec::new() } else { before };
        self.known = found;
        self.known
            .extend(before.iter().filter(|b| !b.with.overlaps(&look.area)));
        nav::settle(&mut self.known);
        if !anew && before == self.known {
            return;
        }
        let made = self.make(&setup, &before, anew);
        self.from = Some(setup);
        self.revision += u64::from(anew || made != Ok(false));
        let problem = made.err().unwrap_or_default();
        if !problem.is_empty() {
            self.made = Made::Nothing;
            if problem != self.problem {
                ember_core::log_warn!("⚠️  {}: no way to find, {problem}", self.name);
            }
        }
        self.problem = problem;
    }

    /// Brings the map from the blockers `before` to those known now. Whether
    /// it changed, or why there is none.
    fn make(&mut self, setup: &Setup, before: &[Blocker], anew: bool) -> Result<bool, String> {
        let cells = self.checked(setup)?;
        if setup.mode == NavMode::Mesh {
            let outline: Vec<DVec2> = self.corners().iter().map(|p| p.as_dvec2()).collect();
            let origin = setup.origin.as_dvec2();
            let mesh = Mesh::new(origin, &outline, &self.known, setup.agent_radius)?;
            self.made = Made::Mesh(Box::new(mesh));
            return Ok(true);
        }
        if anew {
            let mut grid = Grid::new(setup.origin, setup.cell_size, cells, setup.diagonals);
            if let Made::Grid(old) = &self.made {
                grid.costs_from(old);
            }
            for (area, cost) in self.costs.drain(..) {
                grid.set_cost(area, cost);
            }
            self.made = Made::Grid(Box::new(grid));
        }
        let Made::Grid(grid) = &mut self.made else {
            return Ok(false);
        };
        let changed = nav::changed(before, &self.known);
        Ok(grid.block(&self.known, &changed, setup.agent_radius))
    }
}

impl NodeTree {
    /// Brings the `NavMap2D` `id` up to date, if it asked for it. `whole`:
    /// no node is out of the tree, running its callback.
    pub(crate) fn read_nav_map(&mut self, id: crate::NodeId, whole: bool) {
        let origin = self.global_transform(id).translation;
        let map = self.get_as::<NavMap2D>(id);
        let Some(look) = map.and_then(|m| m.look(origin, whole)) else {
            return;
        };
        let order = self.physics_nodes();
        let found = nav::blockers(self, &order, &look, None);
        if let Some(map) = self.get_as_mut::<NavMap2D>(id) {
            if whole {
                map.again = None;
            }
            map.take(origin, &look, found, whole);
        }
    }
}

impl Node for NavMap2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn local_bounds(&self) -> Option<Rect> {
        let b = self.extent();
        let size = b.size();
        Some(Rect::new(b.min.x, b.min.y, size.x, size.y))
    }
}
