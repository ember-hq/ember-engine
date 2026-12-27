//! `Particles2D`: a pooled particle emitter (ADR-069, N3). Sparks,
//! smoke, embers, dust.

use super::canvas::canvas_item;
use crate::material::{MaterialParams, MaterialRef, MaterialSlot, Shading};
use crate::{DrawContext, Node, NodeContext, NodeId};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_core::rng::Rng;
use ember_macros::Node;
use ember_servers::{BlendMode, Circle, ColorVertex};
use glam::{Affine2, Vec2};

/// Where a [`Particles2D`] lets its particles out (v0.5 E1), in the
/// node's own space, sized by `emission_extents`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmissionShape {
    /// From the node's origin.
    #[default]
    Point,
    /// Anywhere on the segment from `-emission_extents` to
    /// `emission_extents`.
    Line,
    /// Anywhere in the box `emission_extents` wide either side.
    Rect,
    /// Anywhere in the ellipse of radii `emission_extents` (a circle
    /// when both are the same).
    Circle,
}

impl EmissionShape {
    /// The names a scene file and the inspector use.
    pub const NAMES: [&'static str; 4] = ["Point", "Line", "Rect", "Circle"];
}

impl ember_core::VariantValue for EmissionShape {
    fn to_variant(&self) -> ember_core::Variant {
        ember_core::Variant::String(Self::NAMES[*self as usize].into())
    }

    fn from_variant(v: &ember_core::Variant) -> Option<Self> {
        match v.as_str()? {
            "Point" => Some(Self::Point),
            "Line" => Some(Self::Line),
            "Rect" => Some(Self::Rect),
            "Circle" => Some(Self::Circle),
            _ => None,
        }
    }
}

/// What a [`Particles2D`]'s particle does when it reaches the ground
/// (v0.5 E1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroundHit {
    /// Nothing: particles fall through (as before).
    #[default]
    None,
    /// It lands and lies there until its lifetime ends.
    Stop,
    /// It bounces off, losing speed by `bounce`, and lies down once slow.
    Bounce,
    /// It dies at once.
    Die,
}

impl GroundHit {
    /// The names a scene file and the inspector use.
    pub const NAMES: [&'static str; 4] = ["None", "Stop", "Bounce", "Die"];
}

impl ember_core::VariantValue for GroundHit {
    fn to_variant(&self) -> ember_core::Variant {
        ember_core::Variant::String(Self::NAMES[*self as usize].into())
    }

    fn from_variant(v: &ember_core::Variant) -> Option<Self> {
        match v.as_str()? {
            "None" => Some(Self::None),
            "Stop" => Some(Self::Stop),
            "Bounce" => Some(Self::Bounce),
            "Die" => Some(Self::Die),
            _ => None,
        }
    }
}

/// Below this speed (pixels a second) a bouncing particle lies down.
const REST_SPEED: f32 = 8.0;

/// Emitted by a `one_shot` [`Particles2D`] when its last particle dies;
/// `node` is the emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParticlesFinished {
    pub node: NodeId,
}

/// One live particle, in world space (or the node's, with
/// `local_coords`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Seconds lived.
    pub age: f32,
    /// Lying on the ground (`collide`): it no longer moves.
    pub rest: bool,
}

/// Emits `rate` particles a second while `emitting`, never more than
/// `amount` alive at once (the pool is allocated once). Each leaves the
/// node's origin along `direction` (turned with the node), within
/// `spread` degrees either side, at `speed_min..speed_max`; then falls
/// with `gravity`, slows by `drag` per second, and fades from
/// `color_start` to `color_end` over `lifetime` seconds, drawn as a
/// circle of radius `size`.
///
/// Particles live in the world by default, so a moving emitter leaves a
/// trail; `local_coords` keeps them in the node's space instead.
/// A `one_shot` emitter fires all `amount` at once when it starts, then
/// stops, and emits [`ParticlesFinished`] when the last one dies. The
/// same `seed` gives the same particles.
///
/// Since v0.5 E1: `emission_shape` lets them out along a line, in a box
/// or in a circle instead of one point; `color_mid` adds a middle stop
/// to the colour ramp; `pixel` draws square, pixel-snapped dots;
/// `collide` makes them stop, bounce or die on a ground (a flat
/// `ground_y` line, or the `TileMap`, `ChunkedTileMap` or
/// `SurfaceLayer2D` at `ground`); [`Self::burst`] sends some out now
/// without clearing those alive, and [`Self::restart_keeping`] fires a
/// one-shot again the same way. Every one is off by default.
#[derive(Node, Debug, Clone)]
#[class_name = "Particles2D"]
pub struct Particles2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// On: it sends out particles. Off: no new ones; those alive finish.
    #[export]
    pub emitting: bool,
    /// The most particles alive at once. A one-shot burst sends this many.
    #[export]
    pub amount: u32,
    /// How many particles it sends out a second.
    #[export]
    pub rate: f32,
    /// On: it sends one burst of amount particles, then stops and emits
    /// finished.
    #[export]
    pub one_shot: bool,
    /// How many seconds each particle lives.
    #[export]
    pub lifetime: f32,
    /// The way particles leave, turned with the node. (0, -1) is up.
    #[export]
    pub direction: Vec2,
    /// How far particles may stray from direction, in degrees either side.
    #[export]
    pub spread: f32,
    /// The slowest a particle leaves, in pixels a second.
    #[export]
    pub speed_min: f32,
    /// The fastest a particle leaves, in pixels a second.
    #[export]
    pub speed_max: f32,
    /// Pulls every particle, in pixels a second per second. (0, 98) falls down.
    #[export]
    pub gravity: Vec2,
    /// Slows particles down: the share of speed lost each second. 0 keeps their
    /// speed.
    #[export]
    pub drag: f32,
    /// Each particle's radius, in pixels.
    #[export]
    pub size: f32,
    /// A particle's colour when it is born.
    #[export]
    pub color_start: Color,
    /// A particle's colour when it dies. It fades there over its lifetime.
    #[export]
    pub color_end: Color,
    /// A colour on the way from color_start to color_end, reached at
    /// color_mid_at.
    #[export]
    pub color_mid: Color,
    /// Where in a particle's life it has color_mid, from 0 to 1. 0 (the
    /// default): no middle colour, it fades straight from start to end.
    #[export]
    pub color_mid_at: f32,
    /// Where particles come out: Point (the node's origin), Line, Rect or
    /// Circle, sized by emission_extents and turned with the node.
    #[export(enum = "Point,Line,Rect,Circle")]
    pub emission_shape: EmissionShape,
    /// The size of the emission shape, in pixels: a Line runs from minus
    /// this to this, a Rect reaches this far either side, a Circle has
    /// these radii.
    #[export]
    pub emission_extents: Vec2,
    /// On: each particle is a square of whole pixels (size × 2 wide, at
    /// least 1), snapped to the pixel grid, for pixel art. Off: a round dot
    /// of radius size.
    #[export]
    pub pixel: bool,
    /// What a particle does when it reaches the ground: None (falls
    /// through), Stop (lies there), Bounce or Die.
    #[export(enum = "None,Stop,Bounce,Die")]
    pub collide: GroundHit,
    /// The ground particles land on: a TileMap, ChunkedTileMap (its colliding
    /// tiles; every tile without a tile set) or SurfaceLayer2D, as a path from
    /// this node. Empty: the flat line at ground_y.
    #[export]
    pub ground: String,
    /// The world y of a flat ground, used when ground is empty and collide is
    /// on.
    #[export]
    pub ground_y: f32,
    /// How much speed a bouncing particle keeps, from 0 to 1.
    #[export]
    pub bounce: f32,
    /// Picks the random pattern. The same seed gives the same particles each
    /// time.
    #[export]
    pub seed: u32,
    /// On: particles move with the node. Off: they stay in the world, so a
    /// moving emitter leaves a trail.
    #[export]
    pub local_coords: bool,
    /// How much the scene's wind (a WindZone2D) carries the particles: 1 moves
    /// them with the air, 0 (the default) ignores it.
    #[export]
    pub wind_factor: f32,
    #[export(enum = "Alpha,Add,Multiply,Screen")]
    pub blend: BlendMode,
    /// The shader it is drawn through: a built-in (outline, flash, dissolve,
    /// water, crt, palette_swap) or a project .eshader file. Empty: none.
    #[export]
    pub material: String,
    /// The values the scene gives the shader's parameters, by name. The others
    /// keep the shader's defaults.
    #[export]
    pub material_params: MaterialParams,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    dots: Vec<Dot>,
    /// Fraction of a particle owed by the last frame.
    owed: f32,
    rng: Rng,
    /// A one-shot fired and is waiting for its last particle.
    shot: bool,
    /// Bursts asked for ([`Self::burst`]): how many, and where (world).
    bursts: Vec<(u32, Option<Vec2>)>,
    material_slot: MaterialSlot,
}

impl Default for Particles2D {
    fn default() -> Self {
        Self {
            name: "Particles2D".into(),
            transform: Transform2D::IDENTITY,
            emitting: true,
            amount: 32,
            rate: 16.0,
            one_shot: false,
            lifetime: 1.0,
            direction: Vec2::NEG_Y,
            spread: 30.0,
            speed_min: 20.0,
            speed_max: 50.0,
            gravity: Vec2::ZERO,
            drag: 0.0,
            size: 2.0,
            color_start: Color::new(1.0, 0.8, 0.3, 1.0),
            color_end: Color::new(1.0, 0.3, 0.1, 0.0),
            color_mid: Color::new(1.0, 0.55, 0.2, 0.5),
            color_mid_at: 0.0,
            emission_shape: EmissionShape::Point,
            emission_extents: Vec2::new(8.0, 8.0),
            pixel: false,
            collide: GroundHit::None,
            ground: String::new(),
            ground_y: 0.0,
            bounce: 0.4,
            seed: 1,
            local_coords: false,
            wind_factor: 0.0,
            blend: BlendMode::Alpha,
            material: String::new(),
            material_params: MaterialParams::default(),
            visible: true,
            z: 0.0,
            dots: Vec::new(),
            owed: 0.0,
            rng: Rng::new(1),
            shot: false,
            bursts: Vec::new(),
            material_slot: MaterialSlot::default(),
        }
    }
}

impl Particles2D {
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

    /// Builder: fire `amount` once, then stop.
    pub fn one_shot(mut self, amount: u32) -> Self {
        self.one_shot = true;
        self.amount = amount;
        self
    }

    /// Builder: up to `amount` alive, `rate` new ones a second.
    pub fn flowing(mut self, amount: u32, rate: f32) -> Self {
        self.amount = amount;
        self.rate = rate;
        self
    }

    /// A preset (v0.5 W1): one breath in the cold, a small puff that
    /// leaves forward and a little up, rises, slows and fades, carried a
    /// little by the wind. Point `direction` the way the face looks and
    /// call [`Self::restart`] on each breath out.
    pub fn breath() -> Self {
        Self {
            name: "Breath".into(),
            one_shot: true,
            emitting: false,
            amount: 6,
            lifetime: 1.2,
            direction: Vec2::new(1.0, -0.3),
            spread: 25.0,
            speed_min: 8.0,
            speed_max: 18.0,
            gravity: Vec2::new(0.0, -6.0),
            drag: 1.5,
            size: 1.5,
            color_start: Color::new(0.953125, 0.96875, 1.0, 0.546875),
            color_end: Color::new(0.953125, 0.96875, 1.0, 0.0),
            wind_factor: 0.6,
            ..Self::default()
        }
    }

    /// A preset (v0.5 W1): a puff of snow shaken off a branch or a roof,
    /// that falls, spreads and fades. [`Self::restart`] it at each stroke;
    /// a bigger `amount` and `spread` make a felled tree's powder cloud.
    pub fn snow_puff() -> Self {
        Self {
            name: "SnowPuff".into(),
            one_shot: true,
            emitting: false,
            amount: 24,
            lifetime: 1.6,
            direction: Vec2::Y,
            spread: 70.0,
            speed_min: 5.0,
            speed_max: 30.0,
            gravity: Vec2::new(0.0, 60.0),
            drag: 0.8,
            size: 1.0,
            color_start: Color::new(1.0, 1.0, 1.0, 0.953125),
            color_end: Color::new(0.90625, 0.9375, 1.0, 0.0),
            wind_factor: 0.8,
            ..Self::default()
        }
    }

    /// The live particles.
    pub fn dots(&self) -> &[Dot] {
        &self.dots
    }

    pub fn alive(&self) -> usize {
        self.dots.len()
    }

    /// Clear every particle and start emitting again from `seed`.
    pub fn restart(&mut self) {
        self.dots.clear();
        self.bursts.clear();
        self.owed = 0.0;
        self.rng = Rng::new(self.seed);
        self.shot = false;
        self.emitting = true;
    }

    /// Start emitting again, keeping the particles alive (v0.5 E1): a
    /// one-shot fires once more while its last burst is still in the
    /// air. The random pattern goes on (not back to `seed`), so two
    /// bursts differ. A one-shot sends what is left of its pool:
    /// `amount` minus those alive.
    pub fn restart_keeping(&mut self) {
        self.owed = 0.0;
        self.shot = false;
        self.emitting = true;
    }

    /// Send `count` particles out at the next step, whether it is
    /// emitting or not, without clearing those alive (v0.5 E1): from
    /// `at` (a world point) when given, else from the node, through its
    /// emission shape. No more than the pool has free (`amount` minus
    /// those alive). A one-shot emits [`ParticlesFinished`] when they
    /// have all died.
    pub fn burst(&mut self, count: u32, at: Option<Vec2>) {
        if count > 0 {
            self.bursts.push((count, at));
        }
    }

    /// Advance the particles `dt` seconds and emit new ones from `origin`
    /// (affine: the node's place in the space particles live in). `true`
    /// when a one-shot's last particle died in it.
    pub fn advance(&mut self, dt: f32, origin: Affine2) -> bool {
        self.advance_in_wind(dt, origin, None)
    }

    /// [`Self::advance`] in a wind (v0.5 W1): each particle is carried by
    /// `wind_factor` times the wind where it is. With `local_coords`, by
    /// the wind at `node`, the node's place in the world, turned into
    /// the node's space. `None`, or a factor of 0: no wind.
    pub fn advance_in_wind(
        &mut self,
        dt: f32,
        origin: Affine2,
        wind: Option<(&super::WindField, Affine2)>,
    ) -> bool {
        let world = match wind {
            Some((_, node)) => node,
            None if self.local_coords => Affine2::IDENTITY,
            None => origin,
        };
        self.step(dt, origin, world, wind.map(|(f, _)| f), None)
    }

    /// One step, everything given (v0.5 E1): `origin` is the node's place
    /// in the space particles live in, `world` its place in the world
    /// (the same unless `local_coords`), `wind` the scene's, and `solid`
    /// says whether a world point is in the ground, for `collide`
    /// (`None`: no ground). `true` when a one-shot's last particle died.
    pub fn step(
        &mut self,
        dt: f32,
        origin: Affine2,
        world: Affine2,
        wind: Option<&super::WindField>,
        solid: Option<&dyn Fn(Vec2) -> bool>,
    ) -> bool {
        let dt = dt.max(0.0);
        if let Some(field) = wind.filter(|f| self.wind_factor != 0.0 && !f.is_calm()) {
            let k = self.wind_factor * dt;
            if self.local_coords {
                let push = world
                    .inverse()
                    .transform_vector2(field.at(world.translation) * k);
                for d in self.dots.iter_mut().filter(|d| !d.rest) {
                    d.pos += push;
                }
            } else {
                for d in self.dots.iter_mut().filter(|d| !d.rest) {
                    d.pos += field.at(d.pos) * k;
                }
            }
        }
        let damp = (1.0 - self.drag * dt).max(0.0);
        let life = self.lifetime.max(0.0);
        // The ground, in the particles' own space.
        let hit = self.collide;
        let local = self.local_coords;
        let ground = solid.filter(|_| hit != GroundHit::None);
        let in_ground = |p: Vec2| -> bool {
            ground.is_some_and(|f| f(if local { world.transform_point2(p) } else { p }))
        };
        let down = self.gravity.try_normalize();
        let bounce = self.bounce.clamp(0.0, 1.0);
        for d in &mut self.dots {
            d.age += dt;
            if d.rest {
                // The ground under it went (dug away): it falls again.
                if let Some(down) = down
                    && ground.is_some()
                    && !in_ground(d.pos + down)
                {
                    d.rest = false;
                }
                continue;
            }
            let prev = d.pos;
            d.vel = (d.vel + self.gravity * dt) * damp;
            d.pos += d.vel * dt;
            if ground.is_none() || !in_ground(d.pos) {
                continue;
            }
            if in_ground(prev) {
                // Born in the ground: only Die cares.
                if hit == GroundHit::Die {
                    d.age = f32::MAX;
                }
                continue;
            }
            // Where it met the ground, within a sixty-fourth of the step.
            let (mut out, mut inside) = (prev, d.pos);
            for _ in 0..6 {
                let mid = (out + inside) / 2.0;
                if in_ground(mid) {
                    inside = mid;
                } else {
                    out = mid;
                }
            }
            match hit {
                GroundHit::None => {}
                GroundHit::Die => d.age = f32::MAX,
                GroundHit::Stop => {
                    d.pos = out;
                    d.vel = Vec2::ZERO;
                    d.rest = true;
                }
                GroundHit::Bounce => {
                    d.pos = out;
                    // A floor or a ceiling turns its fall; a wall its run.
                    if in_ground(Vec2::new(prev.x, inside.y)) {
                        d.vel.y = -d.vel.y * bounce;
                        d.vel.x *= bounce;
                    } else {
                        d.vel.x = -d.vel.x * bounce;
                        d.vel.y *= bounce;
                    }
                    if d.vel.length() < REST_SPEED {
                        d.vel = Vec2::ZERO;
                        d.rest = true;
                    }
                }
            }
        }
        self.dots.retain(|d| d.age < life);

        let cap = self.amount as usize;
        if self.dots.capacity() < cap {
            self.dots.reserve_exact(cap - self.dots.len());
        }
        if self.emitting {
            let count = if self.one_shot {
                self.emitting = false;
                self.shot = true;
                cap
            } else {
                self.owed += self.rate.max(0.0) * dt;
                // A hair of slack, so 60 × (5 / 60) makes 5, not 4.9999.
                let whole = (self.owed + 1e-4).floor();
                self.owed = self.owed.max(whole);
                self.owed -= whole;
                whole as usize
            };
            for _ in 0..count.min(cap.saturating_sub(self.dots.len())) {
                let dot = self.spawn(origin);
                self.dots.push(dot);
            }
        }
        for (count, at) in std::mem::take(&mut self.bursts) {
            let mut from = origin;
            if let Some(at) = at {
                from.translation = if local {
                    world.inverse().transform_point2(at)
                } else {
                    at
                };
            }
            for _ in 0..(count as usize).min(cap.saturating_sub(self.dots.len())) {
                let dot = self.spawn(from);
                self.dots.push(dot);
            }
            if self.one_shot {
                self.shot = true;
            }
        }
        if self.shot && self.dots.is_empty() {
            self.shot = false;
            return true;
        }
        false
    }

    fn spawn(&mut self, origin: Affine2) -> Dot {
        let half = self.spread.to_radians() / 2.0;
        let turn = self.rng.next_f32_range(-half, half);
        let dir = origin
            .transform_vector2(self.direction)
            .try_normalize()
            .unwrap_or(Vec2::NEG_Y);
        let (lo, hi) = (
            self.speed_min.min(self.speed_max),
            self.speed_max.max(self.speed_min),
        );
        let speed = self.rng.next_f32_range(lo, hi);
        // Drawn after the rest, so a Point emitter's pattern is as it was.
        let at = self.emission_offset();
        Dot {
            pos: origin.transform_point2(at),
            vel: Vec2::from_angle(turn).rotate(dir) * speed,
            age: 0.0,
            rest: false,
        }
    }

    /// A random place in the emission shape, in the node's own space.
    fn emission_offset(&mut self) -> Vec2 {
        let e = self.emission_extents;
        match self.emission_shape {
            EmissionShape::Point => Vec2::ZERO,
            EmissionShape::Line => e * self.rng.next_f32_range(-1.0, 1.0),
            EmissionShape::Rect => Vec2::new(
                e.x * self.rng.next_f32_range(-1.0, 1.0),
                e.y * self.rng.next_f32_range(-1.0, 1.0),
            ),
            EmissionShape::Circle => {
                let angle = self.rng.next_f32_range(0.0, std::f32::consts::TAU);
                // The square root spreads them evenly over the area.
                let r = self.rng.next_f32_range(0.0, 1.0).sqrt();
                Vec2::from_angle(angle) * e * r
            }
        }
    }

    /// The colour of a particle `age` seconds old.
    pub fn color_at(&self, age: f32) -> Color {
        let t = if self.lifetime > 0.0 {
            (age / self.lifetime).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if t >= 1.0 {
            return self.color_end;
        }
        let m = self.color_mid_at;
        if m > 0.0 && m < 1.0 {
            return if t < m {
                mix(self.color_start, self.color_mid, t / m)
            } else {
                mix(self.color_mid, self.color_end, (t - m) / (1.0 - m))
            };
        }
        mix(self.color_start, self.color_end, t)
    }

    /// The ground test for `collide` this frame: whether a world point is
    /// in the ground. `None` when `collide` is off, or `ground` names
    /// nothing a particle can land on.
    fn ground_test<'a>(&self, ctx: &'a mut NodeContext) -> Option<Box<dyn Fn(Vec2) -> bool + 'a>> {
        if self.collide == GroundHit::None {
            return None;
        }
        if self.ground.is_empty() {
            let y = self.ground_y;
            return Some(Box::new(move |p: Vec2| p.y >= y));
        }
        let id = ctx.find(&self.ground)?;
        let tree: &'a crate::NodeTree = ctx.tree();
        // Each answers in its parent's space.
        let back = tree.parent_transform(id).inverse();
        if let Some(map) = tree.get_as::<super::super::TileMap>(id) {
            return Some(Box::new(move |p: Vec2| {
                let Some((c, r)) = map.world_to_cell(back.transform_point2(p)) else {
                    return false;
                };
                map.get_cell(c as i64, r as i64).is_some_and(|s| {
                    map.tile_set()
                        .is_none_or(|set| set.tile(s).is_some_and(|t| t.collides))
                })
            }));
        }
        if let Some(map) = tree.get_as::<super::super::ChunkedTileMap>(id) {
            return Some(Box::new(move |p: Vec2| {
                let Some((c, r)) = map.world_to_cell(back.transform_point2(p)) else {
                    return false;
                };
                map.get_cell(c, r).is_some_and(|s| {
                    map.tile_set()
                        .is_none_or(|set| set.tile(s).is_some_and(|t| t.collides))
                })
            }));
        }
        if let Some(layer) = tree.get_as::<super::super::SurfaceLayer2D>(id) {
            return Some(Box::new(move |p: Vec2| {
                let q = back.transform_point2(p);
                layer.surface_y(q.x).is_some_and(|y| q.y >= y)
            }));
        }
        None
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

impl Node for Particles2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    /// Particles in the world move with it (ADR-120).
    fn origin_shifted(&mut self, moved: Vec2) {
        if !self.local_coords {
            for d in &mut self.dots {
                d.pos += moved;
            }
        }
    }
    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            shading: Shading::Layer(None),
        })
    }

    fn material_params_mut(&mut self) -> Option<&mut MaterialParams> {
        Some(&mut self.material_params)
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
        self.rng = Rng::new(self.seed);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
        // Checked out while it runs: its place is its parent's plus its
        // own, by hand.
        let me = ctx.current_id();
        let world = ctx.tree().parent_transform(me) * self.transform.to_affine();
        let origin = if self.local_coords {
            Affine2::IDENTITY
        } else {
            world
        };
        let wind = (self.wind_factor != 0.0).then(|| ctx.tree().wind_field());
        let solid = self.ground_test(ctx);
        let done = self.step(dt, origin, world, wind.as_ref(), solid.as_deref());
        drop(solid);
        if done {
            ctx.emit(ParticlesFinished {
                node: ctx.current_id(),
            });
        }
    }

    fn local_bounds(&self) -> Option<Rect> {
        let r = self.size.max(4.0);
        Some(Rect::new(-r, -r, r * 2.0, r * 2.0))
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn draw(&self, ctx: &mut DrawContext) {
        if self.dots.is_empty() {
            return;
        }
        let r = ctx.render();
        // World-space particles: undo the node's transform for them.
        let world = !self.local_coords;
        if world {
            let back = r.transform().inverse();
            r.push_transform(back);
        }
        if self.pixel {
            // Squares of whole pixels on the pixel grid (v0.5 E1), one
            // batch of triangles.
            let side = (self.size * 2.0).round().max(1.0);
            let mut quads = Vec::with_capacity(self.dots.len() * 6);
            for d in &self.dots {
                let c = self.color_at(d.age);
                let a = (d.pos - Vec2::splat(side / 2.0)).round();
                let b = a + Vec2::splat(side);
                let (ab, ba) = (Vec2::new(b.x, a.y), Vec2::new(a.x, b.y));
                for p in [a, ab, b, a, b, ba] {
                    quads.push(ColorVertex::new(p, c));
                }
            }
            r.draw_triangles(&quads);
        } else {
            // One batch for the whole emitter (v0.3 U5).
            let circles: Vec<Circle> = self
                .dots
                .iter()
                .map(|d| Circle::new(d.pos, self.size, self.color_at(d.age)))
                .collect();
            r.draw_circles(&circles);
        }
        if world {
            r.pop_transform();
        }
    }
}

canvas_item!(Particles2D, color_start);
