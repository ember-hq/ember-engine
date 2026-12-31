//! Matter and bodies, both ways (ADR-153): once a physics step, before the
//! pass, each `Matter2D` learns which of its pixels the bodies on its
//! `collision_mask` cover. Snow lies on them, they push it aside, water
//! carries them; and the ice under any body that stands on it may break.
//!
//! The shape of a body is drawn into the matter only when it moved by a
//! third of a pixel, or changed: a yard at rest costs a look at each body's
//! place.

use crate::library::physics::{CollisionShape2D, CollisionShapeKind};
use crate::{
    CarvableSprite, ConvexShapeSource, KinematicBody2D, Matter2D, NodeId, NodeTree, RigidBody2D,
    StaticBody2D,
};
use ember_matter::{Cells, Motion, World};
use glam::{Affine2, Vec2};
use slotmap::Key;
use std::collections::BTreeMap;

/// How far a corner of a body goes before it is drawn again, in pixels.
const MOVED: f32 = 0.3;
/// From this speed on, at any corner, it may go through snow, m/s.
const PLOUGHS: f32 = 0.05;
/// Slower than that for so many steps it rests: snow may lie on its twigs.
const RESTS: u8 = 15;
/// How far past the next step's place it sweeps, in pixels.
const SKIN: f32 = 4.0;
/// The most places between here and the next step's that are swept.
const PLACES: f32 = 8.0;
/// Ice is looked at one step in this many, and so is what sleeps in water.
const TURN: u32 = 4;
/// The same for what sleeps where there was no water and no ice.
const DRY: u32 = 32;
/// Real ice of `h` cm carries 3.5 (never fails) to 7 kg (often does) for
/// each cm² of `h` squared.
const ICE: f32 = 5.0;
/// From this share of what the ice carries on, it creaks.
const CREAKS: f32 = 0.7;

/// The ice of `matter` under `body` creaks: `strain` is the body's weight
/// over what the ice carries. Over 1 it breaks within a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IceCreaked {
    pub matter: NodeId,
    pub body: NodeId,
    pub strain: f32,
}

/// The ice of `matter` under `body` broke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IceBroke {
    pub matter: NodeId,
    pub body: NodeId,
}

pub(crate) enum Ice {
    Creaked(IceCreaked),
    Broke(IceBroke),
}

/// What the rigid world says of a body after its step.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Weight {
    /// kg.
    pub mass: f32,
    /// kg·m².
    pub inertia: f32,
    /// Its centre of mass, in world pixels.
    pub centre: Vec2,
    /// What scripts and forces, but not what it hit, added to its velocity
    /// in the last step.
    pub asked: Vec2,
    /// Its velocity after that step.
    pub was: Vec2,
    /// What the snow it goes through took from it since.
    pub slowed: Vec2,
}

/// What a `Matter2D` remembers of the bodies.
#[derive(Default)]
pub(crate) struct Touch {
    /// The world it is about (`Ground::layout`).
    layout: u64,
    /// Where its box was ([`World::corner`]): all here is in its pixels.
    corner: [i32; 2],
    turn: u32,
    seen: BTreeMap<NodeId, Seen>,
    /// How far the ice under each body has given way, 0 to 1, and how long
    /// ago it creaked, in seconds.
    ice: BTreeMap<NodeId, (f32, f32)>,
}

struct Seen {
    pose: Affine2,
    /// Of its shapes.
    print: u64,
    rests: bool,
    /// For how many steps it has been slow.
    calm: u8,
    /// The box round it, in its own space.
    around: [Vec2; 4],
    level: Option<[f32; 2]>,
    /// The water it pushed aside when it was last awake, kg.
    aside: f32,
}

/// A body's shape in its own space.
enum Form {
    Polygon(Vec<Vec2>),
    /// A circle, or a rounded stick from one point to the other.
    Round(Vec2, Vec2, f32),
    /// A carvable sprite's pixels, and its place in the body.
    Wood(NodeId, Affine2),
}

/// How one body is now.
struct Now {
    id: NodeId,
    /// Its place in the matter's space.
    pose: Affine2,
    speed: Vec2,
    spin: f32,
    centre: Vec2,
    /// Where it goes on its way in the next step, over what stops it now.
    goes: Vec2,
    /// How hard it presses sideways on what stops it, N.
    press: f32,
    /// kg; 0 for what is not rigid.
    mass: f32,
    firm: bool,
    asleep: bool,
    rigid: bool,
}

/// What of a body's children its form is made from, as one number.
fn print_of(tree: &NodeTree, id: NodeId) -> u64 {
    let mut a = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: u64| a = (a ^ v).wrapping_mul(0x0100_0000_01b3);
    let bits = |v: Vec2| u64::from(v.x.to_bits()) << 32 | u64::from(v.y.to_bits());
    for &child in tree.children(id) {
        let place = if let Some(s) = tree.get_as::<CollisionShape2D>(child) {
            add(s.disabled as u64 | (s.shape as u64) << 1);
            add(bits(s.size));
            add(bits(Vec2::new(s.radius, s.height)));
            s.points.iter().for_each(|p| add(bits(*p)));
            &s.transform
        } else if let Some(s) = tree.get_as::<CarvableSprite>(child) {
            add(child.data().as_ffi());
            add(s.cuts());
            add(s.shapes_version());
            add(bits(s.offset));
            &s.transform
        } else {
            continue;
        };
        add(bits(place.position));
        add(bits(place.scale));
        add(u64::from(place.rotation.to_bits()));
    }
    if let Some(b) = tree.get_as::<RigidBody2D>(id) {
        for p in b.pieces().iter().flatten() {
            add(bits(*p));
        }
    }
    a
}

fn forms(tree: &NodeTree, id: NodeId) -> Vec<Form> {
    let mut out = Vec::new();
    let rigid = tree.get_as::<RigidBody2D>(id);
    for &child in tree.children(id) {
        let sprite = tree.get_as::<CarvableSprite>(child);
        if let Some(sprite) = sprite.filter(|s| s.size().min_element() > 0.0) {
            out.push(Form::Wood(child, sprite.transform.to_affine()));
        }
    }
    // A rigid body with wood is its wood.
    let wooden = rigid.is_some() && !out.is_empty();
    for &child in tree.children(id) {
        let shape = tree.get_as::<CollisionShape2D>(child);
        let Some(shape) = shape.filter(|s| !s.disabled && !wooden) else {
            continue;
        };
        let to = shape.transform.to_affine();
        let grown = |r: f32| r.abs() * to.matrix2.x_axis.length();
        out.push(match shape.shape {
            CollisionShapeKind::Rect => {
                let h = shape.size / 2.0;
                let corners = [(-h.x, -h.y), (h.x, -h.y), (h.x, h.y), (-h.x, h.y)];
                Form::Polygon(corners.map(|c| to.transform_point2(c.into())).to_vec())
            }
            CollisionShapeKind::Circle => {
                Form::Round(to.translation, to.translation, grown(shape.radius))
            }
            CollisionShapeKind::Capsule => {
                let (a, b, r) = shape.capsule_ends();
                Form::Round(to.transform_point2(a), to.transform_point2(b), grown(r))
            }
            CollisionShapeKind::Polygon => Form::Polygon(
                shape
                    .points
                    .iter()
                    .map(|p| to.transform_point2(*p))
                    .collect(),
            ),
        });
    }
    if let Some(body) = rigid {
        out.extend(body.pieces().iter().map(|p| Form::Polygon(p.clone())));
    }
    out
}

/// The corners of the box round `forms`; `None`: there is nothing.
fn around(tree: &NodeTree, forms: &[Form]) -> Option<[Vec2; 4]> {
    let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let mut add = |p: Vec2, r: f32| {
        min = min.min(p - r);
        max = max.max(p + r);
    };
    for form in forms {
        match form {
            Form::Polygon(points) => points.iter().for_each(|p| add(*p, 0.0)),
            Form::Round(a, b, r) => {
                add(*a, *r);
                add(*b, *r);
            }
            Form::Wood(id, to) => {
                let sprite = tree.get_as::<CarvableSprite>(*id)?;
                let (a, s) = (sprite.corner(), sprite.size());
                for (x, y) in [(0.0, 0.0), (s.x, 0.0), (s.x, s.y), (0.0, s.y)] {
                    add(to.transform_point2(a + Vec2::new(x, y)), 0.0);
                }
            }
        }
    }
    (min.x < max.x && min.y < max.y)
        .then(|| [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)])
}

/// `forms` for a body that moves: the outlines of wood in place of its
/// pixels. They are what it collides with, and quick to draw.
fn outlined(tree: &NodeTree, forms: Vec<Form>) -> Vec<Form> {
    let mut out = Vec::with_capacity(forms.len());
    for form in forms {
        let mut lines = Vec::new();
        if matches!(form, Form::Wood(..)) {
            outlines(tree, &form, Affine2::IDENTITY, &mut lines);
        }
        if lines.is_empty() {
            out.push(form);
        }
        out.extend(lines.into_iter().map(Form::Polygon));
    }
    out
}

/// The pixels whose middle is in the form at `pose`: a row, and from where
/// to where (not in it).
fn draw(tree: &NodeTree, form: &Form, pose: Affine2, f: &mut impl FnMut(i32, i32, i32)) {
    let row = |y: i32, a: f32, b: f32, f: &mut dyn FnMut(i32, i32, i32)| {
        f(y, (a - 0.5).ceil() as i32, (b - 0.5).ceil() as i32);
    };
    let polygon = |points: &[Vec2], f: &mut dyn FnMut(i32, i32, i32)| {
        let (mut top, mut low) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in points {
            (top, low) = (top.min(p.y), low.max(p.y));
        }
        if !(top.is_finite() && low.is_finite()) {
            return;
        }
        for y in (top - 0.5).ceil().max(0.0) as i32..(low - 0.5).ceil().min(4096.0) as i32 {
            let mid = y as f32 + 0.5;
            let (mut a, mut b) = (f32::INFINITY, f32::NEG_INFINITY);
            for (i, p) in points.iter().enumerate() {
                let q = points[(i + 1) % points.len()];
                if (p.y > mid) != (q.y > mid) {
                    let x = p.x + (mid - p.y) * (q.x - p.x) / (q.y - p.y);
                    (a, b) = (a.min(x), b.max(x));
                }
            }
            if a < b {
                row(y, a, b, f);
            }
        }
    };
    match form {
        Form::Polygon(points) => {
            let points: Vec<Vec2> = points.iter().map(|p| pose.transform_point2(*p)).collect();
            polygon(&points, f);
        }
        Form::Round(a, b, r) => {
            let r = r * pose.matrix2.x_axis.length();
            let (a, b) = (pose.transform_point2(*a), pose.transform_point2(*b));
            for c in [a, b] {
                let (top, low) = ((c.y - r - 0.5).ceil(), (c.y + r - 0.5).ceil());
                for y in top.max(0.0) as i32..low.min(4096.0) as i32 {
                    let dy = y as f32 + 0.5 - c.y;
                    let half = (r * r - dy * dy).max(0.0).sqrt();
                    row(y, c.x - half, c.x + half, f);
                }
            }
            let side = (b - a).normalize_or_zero().perp() * r;
            if side != Vec2::ZERO {
                polygon(&[a + side, b + side, b - side, a - side], f);
            }
        }
        Form::Wood(id, to) => {
            let Some(sprite) = tree.get_as::<CarvableSprite>(*id) else {
                return;
            };
            let pose = pose * *to * Affine2::from_translation(sprite.corner());
            let (dx, dy) = (pose.matrix2.x_axis, pose.matrix2.y_axis);
            let mut dot = |p: Vec2| {
                let p = p.floor();
                f(p.y as i32, p.x as i32, p.x as i32 + 1);
            };
            sprite.each_pixel(|x, y, inner| {
                let corner = pose.translation + dx * x as f32 + dy * y as f32;
                dot(corner + (dx + dy) * 0.5);
                // Turned, its pixels would leave holes: their corners too,
                // where there is wood all round.
                if inner {
                    dot(corner);
                }
            });
        }
    }
}

/// The outlines of the form at `pose`, for what of it is under water.
fn outlines(tree: &NodeTree, form: &Form, pose: Affine2, out: &mut Vec<Vec<Vec2>>) {
    let moved = |points: &[Vec2], to: Affine2| -> Vec<Vec2> {
        points.iter().map(|p| to.transform_point2(*p)).collect()
    };
    match form {
        Form::Polygon(points) => out.push(moved(points, pose)),
        Form::Round(a, b, r) => {
            // Eight corners each end, as wide as the circle's area.
            const EIGHTH: [(f32, f32); 8] = [
                (1.0, 0.414),
                (0.414, 1.0),
                (-0.414, 1.0),
                (-1.0, 0.414),
                (-1.0, -0.414),
                (-0.414, -1.0),
                (0.414, -1.0),
                (1.0, -0.414),
            ];
            let along = (*b - *a).normalize_or(Vec2::X);
            let r = r * 0.974;
            let points: Vec<Vec2> = (0..8)
                .map(|i| {
                    // From the far end's side round to the near one's.
                    let (x, y) = EIGHTH[(i + 6) % 8];
                    let end = if x > 0.0 { *b } else { *a };
                    end + (along * x + along.perp() * y) * r
                })
                .collect();
            out.push(moved(&points, pose));
        }
        Form::Wood(id, to) => {
            let Some(sprite) = tree.get_as::<CarvableSprite>(*id) else {
                return;
            };
            let metre = if sprite.pixels_per_metre > 0.0 {
                sprite.pixels_per_metre
            } else {
                100.0
            };
            let to = pose * *to * Affine2::from_scale(Vec2::splat(metre));
            out.extend(sprite.convex_shapes().pieces.iter().map(|p| moved(p, to)));
        }
    }
}

/// What of `outlines` is under the water that stands at `level` left and
/// right of `x`: its area and middle, and the area of it all, in pixels.
fn under_water(outlines: &[Vec<Vec2>], level: [f32; 2], x: [f32; 2]) -> (f32, Vec2, f32) {
    let slope = (level[1] - level[0]) / (x[1] - x[0]).max(1.0);
    let deep = |p: Vec2| p.y - (level[0] + (p.x - x[0]) * slope);
    let area = |points: &[Vec2]| -> (f32, Vec2) {
        let (mut sum, mut at) = (0.0, Vec2::ZERO);
        let Some(&o) = points.first() else {
            return (0.0, at);
        };
        for w in points.windows(2) {
            let a = (w[0] - o).perp_dot(w[1] - o) / 2.0;
            sum += a;
            at += (o + w[0] + w[1]) / 3.0 * a;
        }
        (sum.abs(), if sum == 0.0 { o } else { at / sum })
    };
    let (mut wet, mut middle, mut all) = (0.0, Vec2::ZERO, 0.0);
    let mut cut = Vec::new();
    for points in outlines {
        all += area(points).0;
        cut.clear();
        for (i, &p) in points.iter().enumerate() {
            let q = points[(i + 1) % points.len()];
            let (dp, dq) = (deep(p), deep(q));
            if dp >= 0.0 {
                cut.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                cut.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
        let (a, at) = area(&cut);
        wet += a;
        middle += at * a;
    }
    (wet, if wet > 0.0 { middle / wet } else { middle }, all)
}

impl Now {
    /// The body `id` in the matter at `place`.
    fn of(tree: &NodeTree, id: NodeId, place: &Place, dt: f32) -> Option<(Now, u32)> {
        let (inside, ppm) = (place.inside, place.ppm);
        let global = tree.global_transform(id);
        let mut now = Now {
            id,
            pose: inside * global,
            speed: Vec2::ZERO,
            spin: 0.0,
            goes: Vec2::ZERO,
            press: 0.0,
            mass: 0.0,
            centre: inside.transform_point2(global.translation),
            firm: false,
            asleep: false,
            rigid: false,
        };
        let layer = if let Some(b) = tree.get_as::<StaticBody2D>(id) {
            now.firm = true;
            b.collision_layer
        } else if let Some(b) = tree.get_as::<KinematicBody2D>(id) {
            // Nothing it hits slows what a script moves.
            now.speed = inside.transform_vector2(b.velocity);
            let asked = inside.transform_vector2(b.asked).x;
            if asked.abs() > now.speed.x.abs() + 1.0 {
                now.speed.x = asked;
            }
            now.goes = now.speed;
            b.collision_layer
        } else {
            let b = tree.get_as::<RigidBody2D>(id)?;
            now.rigid = true;
            now.asleep = b.sleeping;
            now.mass = b.weight.mass;
            if !b.sleeping {
                now.speed = inside.transform_vector2(b.linear_velocity);
                now.goes = now.speed;
                now.spin = b.angular_velocity.to_radians();
                if b.weight.mass > 0.0 {
                    now.centre = inside.transform_point2(b.weight.centre);
                    let asked = inside.transform_vector2(b.weight.asked).x;
                    if asked.abs() > 0.1 && asked * now.speed.x > -1.0 {
                        now.goes.x += asked;
                        let pull = b.weight.asked.x.abs() / ppm / dt.max(1e-4);
                        now.press = b.weight.mass * pull;
                    }
                }
            }
            b.collision_layer
        };
        Some((now, layer))
    }

    /// Its place a share `t` of a step of `dt` on, and [`SKIN`] further: the
    /// ground a body feels is smoothed, and begins before its pixels do.
    fn ahead(&self, dt: f32, t: f32) -> Affine2 {
        let way = self.speed * dt + self.goes.normalize_or_zero() * SKIN;
        Affine2::from_translation(self.centre + way * t)
            * Affine2::from_angle(self.spin * dt * t)
            * Affine2::from_translation(-self.centre)
            * self.pose
    }
}

/// The largest way a corner goes from one place to another.
fn way(around: &[Vec2; 4], a: Affine2, b: Affine2) -> f32 {
    around
        .iter()
        .map(|p| (a.transform_point2(*p) - b.transform_point2(*p)).length())
        .fold(0.0, f32::max)
}

/// The pixels of a body at `now`, and those it sweeps in the next step.
fn drawn(
    tree: &NodeTree,
    world: &World,
    forms: &[Form],
    around: &[Vec2; 4],
    now: &Now,
    sweep: f32,
    dt: f32,
) -> Cells {
    let next = now.ahead(dt, 1.0);
    let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let ends = [now.pose, next];
    for pose in &ends[..if sweep > 0.0 { 2 } else { 1 }] {
        for p in around.iter().map(|p| pose.transform_point2(*p)) {
            (min, max) = (min.min(p), max.max(p));
        }
    }
    // Turning, it bulges a little out of the box round both ends.
    let (min, max) = (min.floor() - 2.0, max.ceil() + 2.0);
    let whole @ [x0, y0, x1, y1] = [min.x, min.y, max.x, max.y].map(|v| v as i32);
    let Some(mut cells) = world.cells(x0, y0, x1, y1) else {
        return Cells::outside(whole);
    };
    for form in forms {
        draw(tree, form, now.pose, &mut |y, a, b| cells.cover(y, a, b));
        if sweep > 0.0 {
            let places = (sweep / 2.0).ceil().clamp(1.0, PLACES);
            for i in 1..=places as u32 {
                let pose = now.ahead(dt, i as f32 / places);
                draw(tree, form, pose, &mut |y, a, b| cells.sweep(y, a, b));
            }
        }
    }
    cells
}

/// Tells every `Matter2D` of `order` which bodies hold its matter back, and
/// pushes those bodies as their snow and water do. What its ice did.
pub(crate) fn touch(tree: &mut NodeTree, order: &[NodeId], dt: f32) -> Vec<Ice> {
    let mut out = Vec::new();
    for &id in order {
        let global = tree.global_transform(id);
        let Some(matter) = tree.get_as_mut::<Matter2D>(id) else {
            continue;
        };
        let global = matter.cells_to_world(global);
        if matter.world().waits() {
            // Ground still to be filled in would fall on them.
            continue;
        }
        let layout = matter.ground.layout();
        // Out of the tree while the bodies are looked at.
        let Some(mut world) = matter.world.take() else {
            continue;
        };
        let mut touch = std::mem::take(&mut matter.touch);
        let (layer, mask) = (matter.collision_layer, matter.collision_mask);
        if touch.layout != layout {
            touch = Touch {
                layout,
                ..Touch::default()
            };
        }
        touch.go_with(&world);
        touch.turn = touch.turn.wrapping_add(1);
        let place = Place {
            id,
            layer,
            dt,
            global,
            inside: global.inverse(),
            ppm: tree.physics_settings().pixels_per_metre.max(1e-3),
            gravity: tree.physics_settings().gravity,
        };
        if mask != 0 || !touch.seen.is_empty() {
            touch.hold(tree, order, &mut world, &place, mask, dt);
        }
        if layer != 0 && touch.turn.is_multiple_of(TURN) {
            touch.ice(tree, order, &mut world, &place, &mut out);
        }
        if let Some(matter) = tree.get_as_mut::<Matter2D>(id) {
            matter.world = Some(world);
            matter.touch = touch;
        }
    }
    out
}

/// Where a `Matter2D` is, and how heavy things are there.
struct Place {
    id: NodeId,
    layer: u32,
    /// The step, in seconds.
    dt: f32,
    global: Affine2,
    inside: Affine2,
    /// World pixels in a metre.
    ppm: f32,
    gravity: f32,
}

impl Place {
    /// Pixels of matter in a metre.
    fn metre(&self) -> f32 {
        self.ppm * self.inside.matrix2.x_axis.length()
    }
}

impl Touch {
    /// The box moved over the world, and nothing in it did.
    fn go_with(&mut self, world: &World) {
        let now = world.corner();
        let by = [0, 1].map(|i| (now[i] - self.corner[i]) as f32);
        self.corner = now;
        if by == [0.0; 2] {
            return;
        }
        for seen in self.seen.values_mut() {
            seen.pose.translation -= Vec2::from(by);
            seen.level = seen.level.map(|at| at.map(|y| y - by[1]));
        }
    }

    fn hold(
        &mut self,
        tree: &mut NodeTree,
        order: &[NodeId],
        world: &mut World,
        place: &Place,
        mask: u32,
        dt: f32,
    ) {
        let metre = place.metre();
        let mut here = Vec::new();
        for &id in order {
            let Some((now, layer)) = Now::of(tree, id, place, dt) else {
                continue;
            };
            if layer & mask == 0 {
                continue;
            }
            here.push(id);
            self.follow(tree, world, place, &now, metre, dt);
        }
        self.seen.retain(|id, _| {
            let stays = here.contains(id);
            if !stays {
                world.uncover(id.data().as_ffi());
            }
            stays
        });
        world.keep_out();
    }

    fn follow(
        &mut self,
        tree: &mut NodeTree,
        world: &mut World,
        place: &Place,
        now: &Now,
        metre: f32,
        dt: f32,
    ) {
        let key = now.id.data().as_ffi();
        let print = print_of(tree, now.id);
        let old = self.seen.get(&now.id);
        let same = old.filter(|s| s.print == print);
        let mut shape = None;
        let round = match same {
            Some(s) => s.around,
            None => {
                let forms = forms(tree, now.id);
                let Some(round) = around(tree, &forms) else {
                    self.seen.remove(&now.id);
                    world.uncover(key);
                    return;
                };
                shape = Some(forms);
                round
            }
        };
        let size = (round[2] - round[0]).length();
        let fast = (now.speed.length() + now.spin.abs() * size) / metre;
        let (sweep, calm) = if fast > PLOUGHS || now.press > 0.0 {
            (way(&round, now.pose, now.ahead(dt, 1.0)), 0)
        } else {
            (0.0, old.map_or(0, |s| s.calm).saturating_add(1))
        };
        let rests = now.firm || now.asleep || calm >= RESTS;
        let moved = same.is_none_or(|s| way(&round, s.pose, now.pose) > MOVED || s.rests != rests)
            || sweep > 0.0
            || world.again(key);
        let mut level = old.and_then(|s| s.level);
        let aside = old.map_or(0.0, |s| s.aside);
        if moved {
            let mut now_is = shape.take().unwrap_or_else(|| forms(tree, now.id));
            if !rests {
                now_is = outlined(tree, now_is);
            }
            let forms = shape.insert(now_is);
            let cells = drawn(tree, world, forms, &round, now, sweep, dt);
            let pushed = world.cover(
                key,
                cells,
                &Motion {
                    speed: now.speed.into(),
                    spin: now.spin,
                    centre: now.centre.into(),
                    goes: now.goes.into(),
                    press: now.press,
                    mass: now.mass,
                    metre,
                    firm: now.firm,
                },
            );
            if now.rigid && !now.asleep && pushed.mass > 0.0 {
                ploughed(tree, place, now, metre, pushed);
            }
            let seen = Seen {
                pose: now.pose,
                print,
                rests,
                calm,
                around: round,
                level,
                aside,
            };
            self.seen.insert(now.id, seen);
        } else if let Some(s) = self.seen.get_mut(&now.id) {
            s.calm = calm;
        }
        let dry = level.is_none();
        let turn = if dry { DRY } else { TURN };
        if !now.rigid || now.asleep && !self.turn.is_multiple_of(turn) {
            return;
        }
        let stands = world.covers(key).and_then(|cells| {
            let [x0, _, x1, _] = cells.bounds();
            Some((world.level(cells)?, [x0 as f32, x1 as f32]))
        });
        let outside = world.is_window() && world.covers(key).is_none_or(Cells::is_cut);
        let stands = match (stands, level) {
            // The water it floated in is out of the box: it is still there.
            (None, Some([a, b])) if outside && !now.asleep => Some(([(a + b) / 2.0; 2], [0.0; 2])),
            (None, _) if outside => return,
            _ => stands,
        };
        let Some((now_at, x)) = stands else {
            if let Some(s) = self.seen.get_mut(&now.id) {
                s.level = None;
                if now.asleep && s.aside > 0.0 {
                    wake(tree, now.id);
                }
                s.aside = 0.0;
            }
            return;
        };
        // The surface trembles; what floats on it does not.
        level = Some(match level {
            Some([a, b]) if !now.asleep => [a + (now_at[0] - a) * 0.25, b + (now_at[1] - b) * 0.25],
            _ => now_at,
        });
        let forms = shape.unwrap_or_else(|| forms(tree, now.id));
        let mut lines = Vec::new();
        for form in &forms {
            outlines(tree, form, now.pose, &mut lines);
        }
        let (wet, middle, all) = under_water(&lines, level.unwrap_or(now_at), x);
        let m2 = 1.0 / (metre * metre);
        let water = wet * m2 * 1000.0;
        if now.asleep {
            let mass = tree
                .get_as::<RigidBody2D>(now.id)
                .map_or(0.0, |b| b.weight.mass);
            if (water - aside).abs() > 0.05 * mass {
                wake(tree, now.id);
            }
        } else {
            float(tree, place, now, water, middle, all * m2, dt);
        }
        if let Some(s) = self.seen.get_mut(&now.id) {
            s.level = level;
            if !now.asleep {
                s.aside = water;
            }
        }
    }

    /// The ice under everything that stands on it.
    fn ice(
        &mut self,
        tree: &NodeTree,
        order: &[NodeId],
        world: &mut World,
        place: &Place,
        out: &mut Vec<Ice>,
    ) {
        let (metre, dt) = (place.metre(), place.dt * TURN as f32);
        let (matter, layer) = (place.id, place.layer);
        let mut here = Vec::new();
        for &id in order {
            let mass = if let Some(b) = tree.get_as::<KinematicBody2D>(id) {
                let stands = b.is_on_floor() && b.collision_mask & layer != 0;
                if stands { b.matter_mass } else { 0.0 }
            } else if let Some(b) = tree.get_as::<RigidBody2D>(id) {
                let looks =
                    !b.sleeping || self.ice.contains_key(&id) || self.turn.is_multiple_of(DRY);
                let meets = looks && b.collision_mask & layer != 0;
                // What floats does not stand on the ice that touches it.
                let water = self.seen.get(&id).map_or(0.0, |s| s.aside);
                let floats = water > 0.5 * b.weight.mass;
                if meets && !floats {
                    b.weight.mass - water
                } else {
                    0.0
                }
            } else {
                continue;
            };
            // Half a pixel of ice carries more than this.
            if mass < 10.0 {
                continue;
            }
            let soles: Vec<(i32, i32)> = match world.covers(id.data().as_ffi()) {
                Some(cells) => cells.soles().iter().map(|(x, y)| (*x, y + 1)).collect(),
                None => {
                    let Some(feet) = crate::matter_bodies::feet(tree, id, place.inside) else {
                        continue;
                    };
                    let y = (feet.y + feet.h).round() as i32;
                    let (a, b) = (feet.x.round() as i32, (feet.x + feet.w).round() as i32);
                    (a..b.max(a + 1)).map(|x| (x, y)).collect()
                }
            };
            let Some((thick, wide, share)) = world.ice_load(&soles) else {
                continue;
            };
            here.push(id);
            let cm = thick * 100.0 / metre;
            let carries = ICE * cm * cm * (wide as f32 / metre).max(1.0);
            let strain = mass * share / carries;
            let (worn, quiet) = self.ice.entry(id).or_insert((0.0, f32::INFINITY));
            *worn = if strain > 1.0 {
                *worn + dt * strain.min(4.0)
            } else {
                (*worn - dt).max(0.0)
            };
            *quiet += dt;
            if strain > CREAKS && *quiet >= 0.5 {
                *quiet = 0.0;
                out.push(Ice::Creaked(IceCreaked {
                    matter,
                    body: id,
                    strain,
                }));
            }
            if *worn >= 1.0 {
                (*worn, *quiet) = (0.0, f32::INFINITY);
                world.break_ice(&soles);
                out.push(Ice::Broke(IceBroke { matter, body: id }));
            }
        }
        self.ice.retain(|id, _| here.contains(id));
    }
}

fn wake(tree: &mut NodeTree, id: NodeId) {
    if let Some(body) = tree.get_as_mut::<RigidBody2D>(id) {
        body.sleeping = false;
    }
}

/// The snow a body went through slows it: it takes the body's speed on, and
/// it takes work to crush. It never turns the body back.
fn ploughed(tree: &mut NodeTree, place: &Place, now: &Now, metre: f32, snow: ember_matter::Pushed) {
    let Some(body) = tree.get_as_mut::<RigidBody2D>(now.id) else {
        return;
    };
    let w = body.weight;
    let m2 = 1.0 / (metre * metre);
    let (at, mass) = (Vec2::from(snow.at), snow.mass * m2);
    let arm = (at - now.centre) / metre;
    let v = now.speed / metre + arm.perp() * now.spin;
    let fast = v.length();
    if w.mass <= 0.0 || fast < 0.05 {
        return;
    }
    // How heavy the body is where and how the snow meets it.
    let turns = arm.perp_dot(v / fast);
    let turns = if w.inertia > 0.0 {
        turns * turns / w.inertia
    } else {
        0.0
    };
    let m = 1.0 / (1.0 / w.mass + turns);
    let work = snow.crush * 1000.0 * m2 / (0.5 * m * fast * fast);
    let left = (1.0 - work).max(0.0).sqrt() * m / (m + mass);
    let mut push = -v * m * (1.0 - left);
    // Snow pressed under a sled's nose lifts it.
    push -= place.inside.transform_vector2(Vec2::Y).normalize_or_zero()
        * (push.length() * snow.under / snow.mass);
    let push = place.global.transform_vector2(push).normalize_or_zero() * push.length();
    body.weight.slowed += push / w.mass * place.ppm;
    body.apply_impulse(push * place.ppm, Some(place.global.transform_point2(at)));
}

/// Water carries and slows a body: `water` kg of it are pushed aside, with
/// their middle at `middle`; the body's own area is `area` m².
///
/// The body moves as much water as it pushes aside along with it. So even a
/// feather is never thrown out faster than it would fall.
fn float(
    tree: &mut NodeTree,
    place: &Place,
    now: &Now,
    water: f32,
    middle: Vec2,
    area: f32,
    dt: f32,
) {
    let Some(body) = tree.get_as_mut::<RigidBody2D>(now.id) else {
        return;
    };
    let w = body.weight;
    if w.mass <= 0.0 || water <= 0.0 {
        return;
    }
    let ppm = place.ppm;
    let g = place.gravity * body.gravity_scale;
    let share = w.mass / (w.mass + water);
    let along = 1.0 - share;
    let v = body.linear_velocity / ppm;
    let spin = body.angular_velocity.to_radians();
    let up = share * water * g;
    let arm = (place.global.transform_point2(middle) - w.centre) / ppm;
    let turn = -arm.x * up;
    // Water slows it, more the faster it goes.
    let long = area.sqrt().max(0.05);
    let slowed = |rate: f32| 1.0 - 1.0 / (1.0 + rate * along * dt);
    let drag = slowed(5.0 + 3.0 * v.length() / long);
    let brake = slowed(8.0 + 3.0 * spin.abs());
    let falls = (w.mass - water) * g / (w.mass + water);
    let level = falls.abs() < 0.25
        && v.length() < 0.06
        && spin.abs() < 0.1
        && turn.abs() < 0.5 * w.inertia.max(1e-6);
    if level {
        // Near enough: it lies still, and may sleep.
        body.apply_force(Vec2::new(0.0, -w.mass * g * ppm), None);
    } else {
        body.apply_force(Vec2::new(0.0, -2.0 * up * ppm), None);
        body.apply_torque(turn * ppm * ppm);
    }
    body.apply_force(-v * (w.mass * drag / dt) * ppm, None);
    body.apply_torque(-spin * (w.inertia * brake / dt) * ppm * ppm);
}
