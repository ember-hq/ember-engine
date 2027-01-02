//! Bodies on a [`Matter2D`] (ADR-153, round M2): which part of the matter
//! has collision, and the prints feet leave in its snow.
//!
//! Before the bodies are registered, [`follow`] tells each `Matter2D` where
//! the kinematic and rigid bodies are. It makes the ground in boxes of
//! [`SIDE`] pixels round them, and again only where matter changed; the
//! boxes are the rows of its [`TileCollider`]. Matter with no body near it
//! has no collision and costs nothing.

use crate::library::physics::CollisionShape2D;
use crate::matter_window::Grid;
use crate::physics_world::carvable_boxes;
use crate::tile_collision::{RowPiece, TileCollider};
use crate::{CarvableSprite, KinematicBody2D, Matter2D, Node, NodeId, NodeTree, RigidBody2D};
use ember_core::math::Rect;
use ember_matter::{Footing, Rect as Changed, World};
use ember_servers::physics::{Probe, RayHit};
use glam::{Affine2, DVec2, IVec2, Vec2};
use std::collections::BTreeMap;

/// The side of a box of ground, in pixels of matter.
const SIDE: usize = 32;
/// How far round a body there is ground, in pixels of matter, on top of what
/// it moves in two steps of 1/60 s.
const ROUND: f32 = 24.0;

/// A body that may stand on matter, in the matter's own space.
struct Body {
    id: NodeId,
    mask: u32,
    /// The box round all its shapes, and round the lowest one.
    all: Rect,
    feet: Rect,
    velocity: Vec2,
    stands: Stands,
}

/// How far a foot rolls over its print while it still presses, in pixels.
const ROLLS: f32 = 2.0;

#[derive(Clone, Copy, PartialEq)]
enum Stands {
    /// A kinematic body on a floor: it leaves a print at each stride.
    Walks,
    /// A rigid body with its flat side down, or not.
    Lies { flat: bool },
    /// In the air, or asleep: it presses nothing.
    No,
}

fn grow(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        (a.x + a.w).max(b.x + b.w) - x,
        (a.y + a.h).max(b.y + b.h) - y,
    )
}

/// The box round `r`'s corners after `m`.
fn moved(r: Rect, m: Affine2) -> Rect {
    let a = m.transform_point2(Vec2::new(r.x, r.y));
    [(r.w, 0.0), (r.w, r.h), (0.0, r.h)]
        .into_iter()
        .map(|(w, h)| m.transform_point2(Vec2::new(r.x + w, r.y + h)))
        .fold(Rect::new(a.x, a.y, 0.0, 0.0), |all, p| {
            grow(all, Rect::new(p.x, p.y, 0.0, 0.0))
        })
}

/// The kinematic and rigid bodies of the tree, in world space.
fn bodies(tree: &NodeTree, order: &[NodeId]) -> Vec<Body> {
    let mut out = Vec::new();
    for &id in order {
        let (mask, velocity, stands) = if let Some(b) = tree.get_as::<KinematicBody2D>(id) {
            let stands = if b.is_on_floor() {
                Stands::Walks
            } else {
                Stands::No
            };
            (b.collision_mask, b.velocity, stands)
        } else if let Some(b) = tree.get_as::<RigidBody2D>(id) {
            let x = tree.global_transform(id).matrix2.x_axis;
            // Within 3 degrees of a quarter turn.
            let flat = x.x.abs().min(x.y.abs()) < 0.05 * x.length();
            let stands = if b.sleeping {
                Stands::No
            } else {
                Stands::Lies { flat }
            };
            (b.collision_mask, b.linear_velocity, stands)
        } else {
            continue;
        };
        let mut boxes = Vec::new();
        let mut round = false;
        for &child in tree.children(id) {
            if let Some(shape) = tree.get_as::<CollisionShape2D>(child) {
                if !shape.disabled {
                    let (s, at) = shape.turned_world_shape(tree.global_transform(child));
                    round |= matches!(s, ember_servers::physics::Shape::Circle { .. });
                    let b = s.aabb_at(at);
                    let size = b.max - b.min;
                    boxes.push(Rect::new(b.min.x, b.min.y, size.x, size.y));
                }
            } else if let Some(sprite) = tree.get_as::<CarvableSprite>(child) {
                for (s, at) in carvable_boxes(tree, child, sprite) {
                    let b = s.aabb_at(at);
                    let size = b.max - b.min;
                    boxes.push(Rect::new(b.min.x, b.min.y, size.x, size.y));
                }
            }
        }
        if let Some(b) = tree.get_as::<RigidBody2D>(id) {
            let global = tree.global_transform(id);
            for piece in b.pieces().iter().filter(|p| !p.is_empty()) {
                let at = |p: &Vec2| {
                    let p = global.transform_point2(*p);
                    Rect::new(p.x, p.y, 0.0, 0.0)
                };
                boxes.push(piece[1..].iter().map(at).fold(at(&piece[0]), grow));
            }
        }
        let Some(all) = boxes.iter().copied().reduce(grow) else {
            continue;
        };
        let feet = boxes
            .into_iter()
            .max_by(|a, b| (a.y + a.h).total_cmp(&(b.y + b.h)))
            .unwrap_or(all);
        out.push(Body {
            id,
            mask,
            all,
            feet,
            velocity,
            stands: match stands {
                Stands::Lies { flat } => Stands::Lies {
                    flat: flat && !round,
                },
                other => other,
            },
        });
    }
    out
}

/// The box round the lowest shape of the body `id`, after `inside`.
pub(crate) fn feet(tree: &NodeTree, id: NodeId, inside: Affine2) -> Option<Rect> {
    bodies(tree, &[id]).first().map(|b| moved(b.feet, inside))
}

/// The carvable sprites of awake rigid bodies that have twigs to break, each
/// with its body's collision mask.
fn twiggy(tree: &NodeTree, order: &[NodeId]) -> Vec<(NodeId, u32)> {
    let mut out = Vec::new();
    for &id in order {
        let Some(body) = tree.get_as::<RigidBody2D>(id).filter(|b| !b.sleeping) else {
            continue;
        };
        for &child in tree.children(id) {
            if tree
                .get_as::<CarvableSprite>(child)
                .is_some_and(CarvableSprite::has_core)
            {
                out.push((child, body.collision_mask));
            }
        }
    }
    out
}

/// Faster than this up or down, a rigid body does not lie on the ground yet,
/// in pixels a second.
const FALLS: f32 = 30.0;

/// One broken twig pixel in this many lies on the ground as litter: needles
/// and twigs are mostly air.
const LITTER: usize = 4;

/// Breaks the twigs of `sprite` that are in the hard ground of the matter
/// `id`, and leaves some of them on it. `to` takes the sprite's space to the
/// matter's.
fn snap_twigs(tree: &mut NodeTree, id: NodeId, to: Affine2, sprite: NodeId, mask: u32) {
    let Some(matter) = tree.get_as_mut::<Matter2D>(id) else {
        return;
    };
    if matter.collision_layer & mask == 0 {
        return;
    }
    // Out of the tree while the sprite is changed.
    let Some(mut world) = matter.world.take() else {
        return;
    };
    let mut broken = Vec::new();
    if let Some(sprite) = tree.get_as_mut::<CarvableSprite>(sprite) {
        sprite.snap_twigs(|p| {
            let p = to.transform_point2(p);
            let at = (p.x.floor() as i32, p.y.floor() as i32);
            let snaps = world.snaps(at.0, at.1);
            if snaps {
                broken.push(at);
            }
            snaps
        });
    }
    if let Some(wood) = ember_matter::stuff("fresh wood") {
        for &(x, y) in broken.iter().step_by(LITTER) {
            world.litter(x, y, wood);
        }
    }
    if let Some(matter) = tree.get_as_mut::<Matter2D>(id) {
        matter.world = Some(world);
    }
}

/// Tells every `Matter2D` of `order` where the bodies are: feet print its
/// snow, and it makes the ground round them.
pub(crate) fn follow(tree: &mut NodeTree, order: &[NodeId]) {
    let matters: Vec<NodeId> = order
        .iter()
        .copied()
        .filter(|id| tree.get_as::<Matter2D>(*id).is_some())
        .collect();
    if matters.is_empty() {
        return;
    }
    let bodies = bodies(tree, order);
    let twiggy = twiggy(tree, order);
    for id in matters {
        let inside = crate::matter_window::to_cells(tree, id);
        for &(sprite, mask) in &twiggy {
            let to = inside * tree.global_transform(sprite);
            snap_twigs(tree, id, to, sprite, mask);
        }
        let Some(matter) = tree.get_as_mut::<Matter2D>(id) else {
            continue;
        };
        let local: Vec<Body> = bodies
            .iter()
            .filter(|b| b.mask & matter.collision_layer != 0)
            .map(|b| Body {
                all: moved(b.all, inside),
                feet: moved(b.feet, inside),
                velocity: inside.transform_vector2(b.velocity),
                ..*b
            })
            .collect();
        matter.follow(&local);
    }
}

/// The ground of a `Matter2D` round the bodies.
#[derive(Default)]
pub(crate) struct Ground {
    /// Moves when the world is another one.
    layout: u64,
    revision: u64,
    /// By box, row by row: its revision, its pieces and the print of the
    /// matter they are made of.
    boxes: BTreeMap<i64, (u64, Vec<RowPiece>, u64)>,
    /// Where each walking body left its last print.
    prints: BTreeMap<NodeId, f32>,
    changed: Vec<Changed>,
    found: Vec<Footing>,
}

impl Ground {
    /// The ground of the world made after `old`'s: none yet.
    pub(crate) fn after(old: &Ground) -> Ground {
        Ground {
            layout: old.layout + 1,
            revision: old.revision + 1,
            ..Ground::default()
        }
    }

    /// Which world it is about.
    pub(crate) fn layout(&self) -> u64 {
        self.layout
    }

    /// Presses the snow under `body`.
    fn press(&mut self, world: &mut World, body: &Body, stride: f32) {
        let (r, mid) = (body.feet, body.feet.x + body.feet.w / 2.0);
        // Where the print is in the world, whatever the box does.
        let place = mid + world.corner()[0] as f32;
        let sole = r.y + r.h;
        let half = match body.stands {
            Stands::No => {
                self.prints.remove(&body.id);
                return;
            }
            Stands::Lies { flat: true } => r.w / 2.0,
            _ => r.w / 4.0,
        };
        if body.stands == Stands::Walks {
            let far = self.prints.get(&body.id).map(|x| (place - x).abs());
            if far.is_some_and(|far| far >= ROLLS && far < stride) {
                // Between two prints.
                return;
            }
            if world.tread(mid - half, mid + half, sole) > 0 && far.is_none_or(|far| far >= ROLLS) {
                self.prints.insert(body.id, place);
            }
            return;
        }
        let pack = body.velocity.y.abs() < FALLS;
        world.stand(mid - half, mid + half, sole, pack);
    }

    fn follow(&mut self, world: &mut World, bodies: &[Body], stride: f32) {
        for body in bodies {
            self.press(world, body, stride);
        }
        self.prints
            .retain(|id, _| bodies.iter().any(|b| b.id == *id));
        let grid = Grid::of(world, SIDE);
        let mut near: Vec<i64> = Vec::new();
        for b in bodies {
            let round = ROUND + b.velocity.length() / 30.0;
            // Which boxes from `at` on, over `long` pixels.
            let span = |at: f32, long: f32, n: usize| {
                let side = SIDE as f32;
                grid.within((at - round) / side, (at + long + round) / side, n)
            };
            for y in span(b.all.y, b.all.h, grid.sides[1]) {
                for x in span(b.all.x, b.all.w, grid.sides[0]) {
                    near.push(grid.key(x, y));
                }
            }
        }
        near.sort_unstable();
        near.dedup();
        world.changed(&mut self.changed);
        let held = self.boxes.len();
        self.boxes.retain(|key, _| near.binary_search(key).is_ok());
        if self.boxes.len() != held {
            self.revision += 1;
        }
        for key in near {
            // Outside the box the ground stays as it was.
            let Some((x, y)) = grid.pixel(key, SIDE) else {
                continue;
            };
            let old = self.boxes.get_mut(&key);
            // At its edge a slope would end where the box does. That ground
            // sleeps, and is looked at again when it wakes.
            let edge = x == 0 || x + SIDE >= world.w || y + SIDE >= world.h;
            if old.is_some() && edge && world.is_window() {
                continue;
            }
            if old.is_some() && !self.changed.iter().any(|c| Footing::feels(c, x, y, SIDE)) {
                continue;
            }
            let was = old.as_ref().map(|(_, _, print)| *print);
            let Some(print) = world.new_footings(x, y, SIDE, was, &mut self.found) else {
                continue;
            };
            let pieces: Vec<RowPiece> = self.found.iter().map(|f| piece(f, world)).collect();
            if let Some((_, _, of)) = old.filter(|(_, was, _)| *was == pieces) {
                *of = print;
                continue;
            }
            self.revision += 1;
            self.boxes.insert(key, (self.revision, pieces, print));
        }
    }

    /// The boxes held, each with its revision.
    pub(crate) fn boxes(&self) -> impl Iterator<Item = (i64, u64)> + '_ {
        self.boxes.iter().map(|(key, (rev, _, _))| (*key, *rev))
    }
}

/// A piece in the node's space.
fn piece(f: &Footing, world: &World) -> RowPiece {
    let (mut tops, mut past, corner) = (f.top, f.past, world.corner());
    if world.is_window() {
        // To a 256th of a pixel: the last bits of a slope depend on where the
        // box is, and ground that looks new wakes what sleeps on it.
        let round = |t: f32| (t * 256.0).round() / 256.0;
        (tops, past) = (tops.map(round), past.map(round));
    }
    let top = tops[0].min(tops[1]);
    let (x, y) = (f.x0 + corner[0] as f32, top + corner[1] as f32);
    RowPiece {
        rect: Rect::new(x, y, f.x1 - f.x0, f.bottom - top),
        drop: tops.map(|t| t - top),
        joined: f.joined,
        one_way: false,
        ramp: true,
        past: Some(past.map(|t| t - top)),
        under: f.under.map(|u| u - top),
    }
}

impl Matter2D {
    fn follow(&mut self, bodies: &[Body]) {
        self.world();
        let Some(world) = &mut self.world else {
            return;
        };
        self.ground.follow(world, bodies, self.stride);
    }

    /// Where the line from `from` to `to` (in this node's space) meets the
    /// first pixel that holds: how far along, and the side.
    pub(crate) fn cast(&self, from: Vec2, to: Vec2) -> Option<(f32, Vec2)> {
        let corner = self.corner();
        let hit = self
            .world
            .as_ref()?
            .cast((from - corner).into(), (to - corner).into())?;
        Some((hit.t, hit.normal.into()))
    }
}

impl TileCollider for Matter2D {
    fn collision_layer(&self) -> u32 {
        self.collision_layer
    }

    fn collision_cell_size(&self) -> Vec2 {
        Vec2::ONE
    }

    fn collision_revision(&self) -> u64 {
        self.ground.revision
    }

    fn collision_layout(&self) -> u64 {
        self.ground.layout
    }

    /// One "row" for each box of ground near a body.
    fn collision_rows(&self, f: &mut dyn FnMut(i64, u64)) {
        for (key, rev) in self.ground.boxes() {
            f(key, rev);
        }
    }

    fn collision_row_pieces(&self, row: i64, out: &mut Vec<RowPiece>) {
        if let Some((_, pieces, _)) = self.ground.boxes.get(&row) {
            out.extend_from_slice(pieces);
        }
    }

    fn collision_row_runs(&self, row: i64, out: &mut Vec<Rect>) {
        if let Some((_, pieces, _)) = self.ground.boxes.get(&row) {
            out.extend(pieces.iter().map(|p| p.rect));
        }
    }
}

/// The nearest `Matter2D` pixel that the line meets on `mask`: matter answers
/// a ray everywhere, not only where it has ground for bodies.
pub(crate) fn ray(tree: &NodeTree, from: Vec2, to: Vec2, mask: u32) -> Option<(RayHit, NodeId)> {
    let mut best: Option<(f32, Vec2, NodeId)> = None;
    for id in tree.physics_world().matters() {
        let Some(matter) = tree.get_as::<Matter2D>(id) else {
            continue;
        };
        if matter.collision_layer & mask == 0 {
            continue;
        }
        let global = tree.global_transform(id);
        let inside = global.inverse();
        let hit = matter.cast(inside.transform_point2(from), inside.transform_point2(to));
        if let Some((t, normal)) = hit
            && best.is_none_or(|(b, ..)| t < b)
        {
            let normal = global.transform_vector2(normal).normalize_or_zero();
            best = Some((t, normal, id));
        }
    }
    let (t, normal, id) = best?;
    let d = to - from;
    let hit = RayHit {
        point: from + d * t,
        normal,
        distance: d.length() * t,
    };
    Some((hit, id))
}

/// The pixels of a `Matter2D` as a probe in world space meets them
/// (ADR-165).
struct Pixels<'a> {
    world: &'a World,
    /// From the pixels of the box to world space, and back.
    out: Affine2,
    inside: Affine2,
}

impl<'a> Pixels<'a> {
    fn of(tree: &'a NodeTree, id: NodeId, mask: u32) -> Option<Self> {
        Self::new(tree, id, tree.get_as::<Matter2D>(id)?, mask)
    }

    /// The same for `matter`, which is the node `id`, in the tree or not.
    fn new(tree: &NodeTree, id: NodeId, matter: &'a Matter2D, mask: u32) -> Option<Self> {
        let out = tree.global_transform(id) * Affine2::from_translation(matter.corner());
        (matter.collision_layer & mask != 0).then_some(Self {
            world: matter.world.as_ref()?,
            out,
            inside: crate::matter_window::to_cells_of(tree, id, matter.corner()),
        })
    }

    /// The box round `probe` at `at`, in pixels.
    fn round(&self, probe: &Probe, at: Vec2) -> Rect {
        // No world is as large, and sums stay finite.
        let half = probe.half_size().min(Vec2::splat(1e9));
        let low = at - half;
        moved(
            Rect::new(low.x, low.y, 2.0 * half.x, 2.0 * half.y),
            self.inside,
        )
    }

    fn holds(&self, p: IVec2) -> bool {
        self.world.holds_at(p.x, p.y)
    }

    /// The pixels in `r` that hold.
    fn held(&self, r: Rect) -> impl Iterator<Item = IVec2> + '_ {
        let (w, h) = (self.world.w as i32, self.world.h as i32);
        let span = |at: f32, long: f32, n: i32| {
            (at.floor() as i32).max(0)..((at + long).floor() as i32).min(n - 1).saturating_add(1)
        };
        let (rows, columns) = (span(r.y, r.h, h), span(r.x, r.w, w));
        rows.flat_map(move |y| columns.clone().map(move |x| IVec2::new(x, y)))
            .filter(|p| self.holds(*p))
    }

    /// The corners of a pixel in world space.
    fn corners(&self, p: IVec2) -> [Vec2; 4] {
        [(0, 0), (1, 0), (1, 1), (0, 1)]
            .map(|d| self.out.transform_point2((p + IVec2::from(d)).as_vec2()))
    }

    /// A pixel with an open one beside it: what comes from outside meets one
    /// of these first.
    fn is_edge(&self, p: IVec2) -> bool {
        [IVec2::X, IVec2::Y, IVec2::NEG_X, IVec2::NEG_Y]
            .iter()
            .any(|d| !self.holds(p + *d))
    }
}

/// Whether `probe` at `center` touches a pixel of the `Matter2D` `id` that
/// holds, if it is on `mask`.
pub(crate) fn touches(tree: &NodeTree, id: NodeId, probe: &Probe, center: Vec2, mask: u32) -> bool {
    let Some(pixels) = Pixels::of(tree, id, mask).filter(|_| center.is_finite()) else {
        return false;
    };
    pixels
        .held(pixels.round(probe, center))
        .any(|p| probe.touches_corners(center, &pixels.corners(p)))
}

/// The side of the tiles [`held_boxes`] goes by, in pixels of matter.
const TILE: usize = 64;

/// The ground of `matter`, the node `id`, as `look` wants it: boxes of
/// squares that hold somewhere, each given by its corners and those of its
/// tile. A tile comes whole or not at all, so its boxes do not depend on
/// where one looks.
pub(crate) fn held_boxes(
    tree: &NodeTree,
    id: NodeId,
    matter: &Matter2D,
    look: &crate::nav::Look,
    add: &mut dyn FnMut([Vec2; 4], [Vec2; 4]),
) {
    let Some(pixels) = Pixels::new(tree, id, matter, look.mask) else {
        return;
    };
    // No world is as large, and sums stay finite.
    let most = Vec2::splat(1e9);
    let low = look.area.min.clamp(-most, most);
    let size = look.area.max.clamp(-most, most) - low;
    let r = moved(Rect::new(low.x, low.y, size.x, size.y), pixels.inside);
    let (w, h) = (pixels.world.w, pixels.world.h);
    let side = look.matter.clamp(1, TILE);
    // One that only touches the place counts.
    let tiles = |at: f32, long: f32, n: usize| {
        let to = ((at + long + 1.0).ceil().max(0.0) as usize).min(n);
        ((at - 1.0).floor().max(0.0) as usize / TILE)..to.div_ceil(TILE)
    };
    let corners = |x0: usize, y0: usize, x1: usize, y1: usize| {
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
            let p = Vec2::new(x.min(w) as f32, y.min(h) as f32);
            pixels.out.transform_point2(p)
        })
    };
    let held = |x: usize, y: usize| {
        (y..(y + side).min(h))
            .any(|y| (x..(x + side).min(w)).any(|x| pixels.holds(IVec2::new(x as i32, y as i32))))
    };
    for (ty, tx) in tiles(r.y, r.h, h).flat_map(|y| tiles(r.x, r.w, w).map(move |x| (y, x))) {
        let (left, top) = (tx * TILE, ty * TILE);
        let tile = corners(left, top, left + TILE, top + TILE);
        // The runs of the row above, each with where it began: one that
        // goes on in the next row is one box.
        let mut above: Vec<((usize, usize), usize)> = Vec::new();
        for y in (top..=top + TILE).step_by(side) {
            let mut runs = Vec::new();
            let end = if y < top + TILE { left + TILE } else { left };
            let mut x = left;
            while x < end {
                let from = x;
                while x < end && held(x, y) {
                    x += side;
                }
                if x > from {
                    let goes_on = above.iter().position(|(run, _)| *run == (from, x));
                    let began = goes_on.map_or(y, |i| above.swap_remove(i).1);
                    runs.push(((from, x), began));
                }
                x += side;
            }
            for ((from, to), began) in std::mem::replace(&mut above, runs) {
                add(corners(from, began, to, y), tile);
            }
        }
    }
}

/// The least a probe goes between two looks at the matter round it, in
/// pixels of matter.
const LOOK: f64 = 8.0;

/// Where `probe` first meets a pixel of the `Matter2D` `id` that holds, if it
/// is on `mask`.
pub(crate) fn cast(
    tree: &NodeTree,
    id: NodeId,
    probe: &Probe,
    from: Vec2,
    to: Vec2,
    mask: u32,
) -> Option<RayHit> {
    let way = to.as_dvec2() - from.as_dvec2();
    let pixels = Pixels::of(tree, id, mask).filter(|_| from.is_finite() && to.is_finite())?;
    let first = pixels.round(probe, from);
    // Where it stands, deep inside matter too.
    let stuck = pixels
        .held(first)
        .find_map(|p| probe.cast_corners(from, from, &pixels.corners(p)));
    if stuck.is_some() {
        return Some(RayHit {
            point: from,
            normal: -way.normalize_or_zero().as_vec2(),
            distance: 0.0,
        });
    }
    // The part of the way where it may meet the box of pixels.
    let d = pixels.inside.matrix2.as_dmat2() * way;
    let size = DVec2::new(pixels.world.w as f64, pixels.world.h as f64);
    let low = Vec2::new(first.x, first.y).as_dvec2();
    let high = low + Vec2::new(first.w, first.h).as_dvec2();
    // A pixel, and what the numbers of a far place leave out.
    let slack = 1.0 + (low.abs().max(high.abs()) + d.abs()).max_element() * 1e-6;
    let (mut start, mut end) = (0.0f64, 1.0f64);
    for i in 0..2 {
        let (least, most) = (-high[i] - slack, size[i] - low[i] + slack);
        if d[i] == 0.0 {
            if least > 0.0 || most < 0.0 {
                return None;
            }
            continue;
        }
        let (a, b) = (least / d[i], most / d[i]);
        start = start.max(a.min(b));
        end = end.min(a.max(b));
    }
    if start > end {
        return None;
    }
    // From look to look, so that matter behind the first hit costs nothing.
    let far = (high - low).max_element().max(slack).max(LOOK);
    let looks = ((d * (end - start)).length() / far).ceil().clamp(1.0, 1e4) as u32;
    let step = (end - start) / f64::from(looks);
    let mut best: Option<RayHit> = None;
    for look in 0..looks {
        let at = |n: u32| d * (start + step * f64::from(n));
        let (a, b) = (at(look), at(look + 1));
        let least = (low + a.min(b) - slack).as_vec2();
        let long = (high + a.max(b) + slack).as_vec2() - least;
        let round = Rect::new(least.x, least.y, long.x, long.y);
        for p in pixels.held(round).filter(|p| pixels.is_edge(*p)) {
            if let Some(hit) = probe.cast_corners(from, to, &pixels.corners(p))
                && best.is_none_or(|b| hit.distance < b.distance)
            {
                best = Some(hit);
            }
        }
        let gone = way.length() * (start + step * f64::from(look + 1));
        if best.is_some_and(|b| f64::from(b.distance) <= gone) {
            break;
        }
    }
    best
}

/// Whether the `Matter2D` `id` has snow at `at`, in world space.
pub(crate) fn snow_at(tree: &NodeTree, id: NodeId, at: Vec2) -> bool {
    let local = crate::matter_window::to_cells(tree, id).transform_point2(at);
    let (x, y) = (local.x.floor() as i32, local.y.floor() as i32);
    tree.get_as::<Matter2D>(id)
        .and_then(|m| m.world.as_ref()?.look(x, y))
        .is_some_and(|l| l.name.ends_with("snow") || l.name == "slush")
}

/// Whether `node` is matter.
pub(crate) fn is_matter(node: &dyn Node) -> bool {
    node.as_any().is::<Matter2D>()
}
