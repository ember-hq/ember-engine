//! `Grains2D`: sand, corn, beads: a hundred thousand small round bodies
//! (ADR-154).

use super::canvas::{canvas_item, tint};
use crate::{DrawContext, Node, NodeContext};
use ember_core::math::{Rect, Transform2D};
use ember_core::rng::Rng;
use ember_core::{Color, Image};
use ember_macros::Node;
use ember_servers::physics::grains::{Body, GrainSettings, Grains, Reaction, Solid};
use ember_servers::{Circle, TextureFilter, TextureId};
use glam::Vec2;

/// The side of the picture a grain is drawn with.
const DOT: u32 = 16;
/// How much wider than it is a grain is drawn: a heap shows few holes.
const DRAWN_WIDER: f32 = 1.2;

/// A box of loose grains: sand, corn, snow, beads. Each has a mass, falls,
/// rubs on the others, piles up at a slope and runs through a gap. Grains
/// rest on every `StaticBody2D`, `KinematicBody2D`, `RigidBody2D` and
/// colliding tile map of the layers in `collision_mask`, and push the
/// rigid ones, which push back: sand turns a wheel, a crate sinks into a
/// heap.
///
/// They are not nodes: one `Grains2D` holds them all, which is what lets
/// there be a hundred thousand. A script pours them in, pushes them and
/// counts them. It starts empty.
///
/// The box begins at the node's place and is `size` wide. A grain that
/// leaves it is gone. Moving the node moves its grains along.
///
/// The work is shared by the machine's processor cores. A web page has
/// one, so use far fewer grains there.
#[derive(Node, Debug, Clone)]
#[class_name = "Grains2D"]
pub struct Grains2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The box grains live in, in pixels, from the node's place.
    #[export]
    pub size: Vec2,
    /// How wide a grain is, in pixels.
    #[export]
    pub grain_size: f32,
    /// Weight for its size, as a `RigidBody2D`'s: a body lighter than the
    /// grains stays on top.
    #[export]
    pub density: f32,
    /// 0 runs like water, 0.6 piles up like sand.
    #[export]
    pub friction: f32,
    /// The share of its speed a grain loses to the air in a second.
    #[export]
    pub drag: f32,
    /// Steps in one physics step. More keep fast grains and thin bodies
    /// apart, and cost as much more time.
    #[export]
    pub sub_steps: u32,
    /// The collision layers whose bodies the grains meet.
    #[export]
    pub collision_mask: u32,
    /// Pouring stops at this many.
    #[export]
    pub max_grains: u32,
    /// The colour of grains poured without one.
    #[export]
    pub color: Color,
    /// How much lighter or darker one grain is than another, 0 to 1.
    #[export]
    pub color_variation: f32,
    /// The same seed gives the same shades and the same pour.
    #[export]
    pub seed: u32,
    /// Tints all grains, and its alpha fades them.
    #[export]
    pub modulate: Color,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    // --- Runtime state (not saved) ---
    /// In the node's own pixels.
    grains: Grains,
    rng: Rng,
    /// The seed `rng` began with.
    seeded: Option<u32>,
    /// What to draw, and whether the grains changed since.
    dots: Vec<Circle>,
    stale: bool,
    drawn_with: (f32, Color),
    texture: Option<TextureId>,
}

impl Default for Grains2D {
    fn default() -> Self {
        Self {
            name: "Grains2D".into(),
            transform: Transform2D::IDENTITY,
            size: Vec2::new(320.0, 180.0),
            grain_size: 3.0,
            density: 1.0,
            friction: 0.5,
            drag: 0.05,
            sub_steps: 1,
            collision_mask: 1,
            max_grains: 100_000,
            color: Color::new(0.93, 0.74, 0.42, 1.0),
            color_variation: 0.15,
            seed: 1,
            modulate: Color::WHITE,
            visible: true,
            z: 0.0,
            grains: Grains::default(),
            rng: Rng::new(1),
            seeded: None,
            dots: Vec::new(),
            stale: false,
            drawn_with: (0.0, Color::WHITE),
            texture: None,
        }
    }
}

impl Grains2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// How many grains there are.
    pub fn count(&self) -> usize {
        self.grains.len()
    }

    /// Every grain's place in the node's pixels.
    pub fn places(&self) -> impl ExactSizeIterator<Item = Vec2> + '_ {
        self.grains.iter().map(|g| Vec2::from(g.0))
    }

    fn wide(&self) -> f32 {
        // NaN too is brought to the least.
        self.grain_size.max(0.25)
    }

    /// One more, unless the box is full or `at` is out of it.
    fn add(&mut self, at: Vec2, speed: Vec2, color: Color) -> bool {
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < self.size.x && at.y < self.size.y;
        if !inside || self.count() >= self.max_grains as usize {
            return false;
        }
        if self.seeded != Some(self.seed) {
            self.rng = Rng::new(self.seed);
            self.seeded = Some(self.seed);
        }
        let shade = 1.0 + self.rng.next_f32_range(-1.0, 1.0) * self.color_variation;
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let tag = u32::from_le_bytes([
            byte(color.r * shade),
            byte(color.g * shade),
            byte(color.b * shade),
            byte(color.a),
        ]);
        self.grains.add(at.into(), speed.into(), tag);
        self.stale = true;
        true
    }

    /// Fills a box (the node's pixels) with grains side by side, whatever
    /// is there already. How many went in.
    pub fn fill(&mut self, area: Rect, color: Option<Color>) -> usize {
        let (wide, color) = (self.wide(), color.unwrap_or(self.color));
        let was = self.count();
        let (left, right) = (area.x.max(0.0), (area.x + area.w).min(self.size.x));
        let top = area.y.max(0.0);
        // From the bottom up, each row in the dents of the one under it.
        let mut y = (area.y + area.h).min(self.size.y) - wide / 2.0;
        let mut dent = false;
        while y >= top {
            let mut x = left + if dent { wide } else { wide / 2.0 };
            while x < right {
                if !self.add(Vec2::new(x, y), Vec2::ZERO, color)
                    && self.count() >= self.max_grains as usize
                {
                    return self.count() - was;
                }
                x += wide * 1.001;
            }
            y -= wide * 0.87;
            dent = !dent;
        }
        self.count() - was
    }

    /// Lets `count` grains out at random places in a disc (the node's
    /// pixels), at `speed` pixels a second. How many went in.
    pub fn pour(
        &mut self,
        at: Vec2,
        radius: f32,
        count: usize,
        speed: Vec2,
        color: Option<Color>,
    ) -> usize {
        let color = color.unwrap_or(self.color);
        let was = self.count();
        for _ in 0..count.min(self.max_grains as usize) {
            let turn = self.rng.next_f32() * std::f32::consts::TAU;
            let out = self.rng.next_f32().sqrt() * radius;
            self.add(at + Vec2::from_angle(turn) * out, speed, color);
        }
        self.count() - was
    }

    /// Adds `speed` to the grains in a disc, and `outward` away from its
    /// middle, less and less towards its edge.
    pub fn push(&mut self, at: Vec2, radius: f32, speed: Vec2, outward: f32) {
        if radius.is_nan() || radius <= 0.0 {
            return;
        }
        self.grains.push(|p, v| {
            let d = Vec2::from(p) - at;
            let far = d.length();
            if far < radius {
                let add = (speed + d.normalize_or_zero() * outward) * (1.0 - far / radius);
                v[0] += add.x;
                v[1] += add.y;
            }
        });
    }

    /// Takes the grains out of a disc (the node's pixels), or all of them.
    /// How many are gone.
    pub fn remove(&mut self, disc: Option<(Vec2, f32)>) -> usize {
        let was = self.count();
        match disc {
            Some((at, r)) => self
                .grains
                .retain(|p, _| Vec2::from(p).distance_squared(at) > r * r),
            None => self.grains.clear(),
        }
        self.stale |= self.count() != was;
        was - self.count()
    }

    /// How many grains are in a box of the node's pixels.
    pub fn count_in(&self, area: Rect) -> usize {
        self.places().filter(|p| area.contains(*p)).count()
    }

    /// One physics step among the `solids` of `bodies`; everything in the node's pixels.
    /// `kilo` is what a grain of density 1 weighs per square pixel.
    pub(crate) fn step(
        &mut self,
        dt: f32,
        gravity: Vec2,
        kilo: f32,
        bodies: &[Body],
        solids: &[Solid],
        out: &mut Vec<Reaction>,
    ) {
        self.grains.settings = GrainSettings {
            radius: self.wide() / 2.0,
            density: self.density.max(0.0) * kilo,
            friction: self.friction.max(0.0),
            drag: self.drag.max(0.0),
            sub_steps: self.sub_steps,
            min: [0.0; 2],
            max: self.size.into(),
        };
        self.stale |= !self.grains.is_empty();
        self.grains.step(dt, gravity.into(), bodies, solids, out);
    }

    /// Bring `dots` up to date.
    fn redraw(&mut self) {
        let with = (self.wide() / 2.0 * DRAWN_WIDER, self.modulate);
        if !self.stale && self.drawn_with == with {
            return;
        }
        (self.stale, self.drawn_with) = (false, with);
        self.dots.clear();
        self.dots.extend(self.grains.iter().map(|(at, _, tag)| {
            let [r, g, b, a] = tag.to_le_bytes().map(|v| f32::from(v) / 255.0);
            Circle::new(at.into(), with.0, tint(Color::new(r, g, b, a), with.1))
        }));
    }
}

/// A white disc with a soft edge.
fn dot() -> Option<Image> {
    let middle = DOT as f32 / 2.0;
    let mut bytes = Vec::with_capacity((DOT * DOT * 4) as usize);
    for y in 0..DOT {
        for x in 0..DOT {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let edge = middle - at.distance(Vec2::splat(middle));
            let alpha = (edge / 2.0).clamp(0.0, 1.0);
            bytes.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    Image::from_rgba8(DOT, DOT, bytes)
}

impl Node for Grains2D {
    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn local_bounds(&self) -> Option<Rect> {
        Some(Rect::new(0.0, 0.0, self.size.x, self.size.y))
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        if self.texture.is_some() {
            return;
        }
        let Some(image) = dot() else {
            return;
        };
        match ctx.render().create_texture(&image) {
            Ok(texture) => {
                ctx.render()
                    .set_texture_filter(texture, TextureFilter::Linear);
                ctx.own_texture(texture);
                self.texture = Some(texture);
            }
            Err(e) => ember_core::log_warn!("⚠️  {}: {e}", self.name),
        }
    }

    fn process(&mut self, _dt: f32, _ctx: &mut NodeContext) {
        self.redraw();
    }

    fn draw(&self, ctx: &mut DrawContext) {
        if let Some(texture) = self.texture
            && !self.dots.is_empty()
        {
            ctx.render().draw_dots(texture, &self.dots);
        }
    }
}

canvas_item!(Grains2D, modulate);
