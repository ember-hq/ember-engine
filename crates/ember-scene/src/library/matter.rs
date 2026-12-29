//! `Matter2D`: a world of live pixels (ADR-153). The rules are
//! `ember-matter`'s; the node steps them in the fixed step, draws them as
//! one picture, and sends the GPU only the parts that changed.

use super::canvas::{canvas_item, tint};
use crate::matter_bodies::Ground;
use crate::{DrawContext, Node, NodeContext};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Image};
use ember_macros::Node;
use ember_matter::{BLOCK, Edits, Rect as Changed, World, merge};
use ember_servers::{TextureFilter, TextureId};
use glam::{UVec2, Vec2};

/// The smallest and the largest side of a world, in pixels.
const SIDES: (f32, f32) = (16.0, 2048.0);
/// Heat is worked out for each part one step in this many.
const HEAT_EVERY: u32 = 4;
/// The most steps caught up in one fixed step of a slower game.
const MOST_STEPS: u32 = 4;

/// A box of live pixels: snow that falls, packs, melts and freezes, water
/// that runs, wood that dries, burns and leaves embers, every pixel by
/// itself. It starts empty; a script puts matter in with `put` and `pour`,
/// takes it out with `dig_circle` and asks about it with `matter_at`.
///
/// Its top-left corner is at the node, and a pixel of matter is one pixel of
/// the node's space. It steps 60 times a second whatever the game's own
/// rate. The same `seed` and the same calls give the same world on every
/// machine.
#[derive(Node)]
#[class_name = "Matter2D"]
pub struct Matter2D {
    name: String,
    #[transform]
    transform: Transform2D,
    /// How many pixels wide and high, 16 to 2048 a side. Changing it starts
    /// an empty world. Matter at rest costs nothing: what moves does.
    #[export]
    pub size: Vec2,
    /// The box is a window onto a world without edges: it moves by blocks of
    /// 64 pixels to keep `follow` in its middle. New ground is asked for with
    /// the `matter_needed` signal, what it leaves is kept, and catches up with
    /// the clock when the box comes back. `size` is then a multiple of 64, at
    /// least the view and 128 pixels more each way; the outer 64 pixels left,
    /// right and below sleep. Off: a box with walls.
    #[export]
    pub scrolls: bool,
    /// With `scrolls`: the node the box follows, as a path. Empty: the
    /// camera's view.
    #[export]
    pub follow: String,
    /// The same seed and the same calls give the same world. Changing it
    /// starts an empty one.
    #[export]
    pub seed: u32,
    /// The air's temperature, in degrees Celsius. Below 0 water freezes,
    /// above it snow melts.
    #[export]
    pub temperature: f32,
    /// Sun on what lies under the sky, in watts a square metre: about 400 on
    /// a winter's noon, -60 on a clear night. Snow throws most of it back.
    #[export]
    pub sun: f32,
    /// How hard it snows, from 0 (none) to 1 (a blizzard).
    #[export]
    pub snowfall: f32,
    /// How hard the wind pushes flakes, smoke and flames: -1 to the left, 1
    /// to the right.
    #[export]
    pub wind: f32,
    /// How many times faster than nature water freezes and melts. At 1, a
    /// night of a few minutes freezes nothing.
    #[export]
    pub water_speed: f32,
    /// How many times faster than nature wood dries, catches and burns.
    #[export]
    pub fire_speed: f32,
    /// Tints the matter: white keeps its colours, and its alpha fades it.
    #[export]
    pub modulate: Color,
    /// Nearest keeps the pixels sharp when they grow. Linear smooths them.
    #[export(enum = "Linear,Nearest")]
    pub filter: TextureFilter,
    /// The layers its solid matter is on, as bits (1, 2, 4…): soil, stone,
    /// wood, ice and lying snow hold bodies up. 0: bodies pass through.
    #[export]
    pub collision_layer: u32,
    /// How far a walking body goes between two prints in the snow, in
    /// pixels. 0: it leaves one long furrow.
    #[export]
    pub stride: f32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    /// What was changed since it was filled, packed: what a game saves and
    /// gives back. With `scrolls` only the blocks that differ from what
    /// `matter_needed` filled in; without, all the matter in the box.
    #[export(via = "saved_edits")]
    pub(crate) edits: Edits,
    // --- Runtime state (not saved) ---
    pub(crate) world: Option<World>,
    /// What bodies stand on, round them.
    pub(crate) ground: Ground,
    /// The seed `world` was made with.
    made_with: u32,
    /// The settings `world` runs on: temperature, water speed, fire speed.
    set: [f32; 3],
    /// Steps owed, and flakes owed.
    due: f32,
    flakes: f32,
    /// The picture, RGBA, and the parts of it to send.
    pixels: Vec<u32>,
    changed: Vec<Changed>,
    texture: Option<(TextureId, UVec2)>,
}

impl Default for Matter2D {
    fn default() -> Self {
        Self {
            name: "Matter2D".into(),
            transform: Transform2D::IDENTITY,
            size: Vec2::new(320.0, 180.0),
            scrolls: false,
            follow: String::new(),
            seed: 1,
            temperature: -8.0,
            sun: 0.0,
            snowfall: 0.0,
            wind: 0.0,
            water_speed: 4.0,
            fire_speed: 3.0,
            modulate: Color::WHITE,
            filter: TextureFilter::Nearest,
            collision_layer: 1,
            stride: 14.0,
            visible: true,
            z: 0.0,
            edits: Edits::default(),
            world: None,
            ground: Ground::default(),
            made_with: 0,
            set: [0.0; 3],
            due: 0.0,
            flakes: 0.0,
            pixels: Vec::new(),
            changed: Vec::new(),
            texture: None,
        }
    }
}

impl Matter2D {
    pub fn new() -> Self {
        Self::default()
    }

    /// `size` in whole pixels, within what a world can be.
    fn sides(&self) -> UVec2 {
        let sides = self
            .size
            .round()
            .clamp(Vec2::splat(SIDES.0), Vec2::splat(SIDES.1))
            .as_uvec2();
        if self.scrolls {
            crate::matter_window::sides(sides)
        } else {
            sides
        }
    }

    /// The matter itself, made now if `size` or `seed` changed.
    pub fn world(&mut self) -> &mut World {
        let sides = self.sides();
        let stale = self.made_with != self.seed
            || self.world.as_ref().is_some_and(|w| {
                (w.w, w.h) != (sides.x as usize, sides.y as usize) || w.is_window() != self.scrolls
            });
        if stale {
            self.world = None;
        }
        let set = [self.temperature, self.water_speed, self.fire_speed];
        let world = self.world.get_or_insert_with(|| {
            let (w, h) = (sides.x as usize, sides.y as usize);
            let mut world = if self.scrolls {
                World::window(w, h, self.seed, set[0], (0, 0))
            } else {
                World::new(w, h, self.seed, set[0])
            };
            world.set_heat_every(HEAT_EVERY);
            world.set_water_speed(set[1]);
            world.set_fire_speed(set[2]);
            world.set_edits(&std::mem::take(&mut self.edits));
            // The frame of stone is drawn too.
            world.redraw();
            self.set = set;
            self.made_with = self.seed;
            // None of the old ground is there any more.
            self.ground = Ground::after(&self.ground);
            (self.due, self.flakes) = (0.0, 0.0);
            self.pixels = vec![0; w * h];
            world
        });
        if self.set != set {
            if self.set[0] != set[0] {
                world.set_ambient(set[0]);
            }
            world.set_water_speed(set[1]);
            world.set_fire_speed(set[2]);
            self.set = set;
        }
        world.sky = self.sun;
        world.wind = (self.wind.clamp(-1.0, 1.0) * 256.0) as i32;
        world
    }

    /// One step of the matter: 1/60 s.
    pub fn step(&mut self) {
        // A blizzard: a flake a step for each 80 pixels of width.
        let mut wide = self.sides().x as f32;
        if self.scrolls {
            // It falls on what is stepped only.
            wide -= 2.0 * BLOCK as f32;
        }
        self.flakes += self.snowfall.clamp(0.0, 1.0) * wide / 80.0;
        let flakes = self.flakes as u32;
        self.flakes -= flakes as f32;
        let world = self.world();
        world.flakes = flakes;
        world.step();
    }

    /// Sends the changed parts of the picture to the GPU.
    fn send(&mut self, ctx: &mut NodeContext) {
        self.world();
        let Some(world) = &mut self.world else {
            return;
        };
        world.draw(&mut self.pixels, &mut self.changed);
        let sides = UVec2::new(world.w as u32, world.h as u32);
        if let Some((old, was)) = self.texture
            && was != sides
        {
            ctx.render().destroy_texture(old);
            ctx.release_texture(old);
            self.texture = None;
        }
        if let Some((texture, _)) = self.texture {
            merge(&mut self.changed);
            let sent = self.changed.iter().all(|r| {
                part(&self.pixels, sides.x, *r).is_some_and(|image| {
                    ctx.render()
                        .update_texture(texture, r.x0 as u32, r.y0 as u32, &image)
                })
            });
            if sent {
                return;
            }
            ctx.render().destroy_texture(texture);
            ctx.release_texture(texture);
            self.texture = None;
        }
        let whole = Changed {
            x0: 0,
            y0: 0,
            x1: world.w as u16 - 1,
            y1: world.h as u16 - 1,
        };
        let Some(image) = part(&self.pixels, sides.x, whole) else {
            return;
        };
        match ctx.render().create_texture(&image) {
            Ok(texture) => {
                ctx.render().set_texture_filter(texture, self.filter);
                ctx.own_texture(texture);
                self.texture = Some((texture, sides));
            }
            Err(e) => ember_core::log_warn!("⚠️  {}: {e}", self.name),
        }
    }

    pub(crate) fn local_rect(&self) -> Rect {
        let (at, s) = (self.corner(), self.sides().as_vec2());
        Rect::new(at.x, at.y, s.x, s.y)
    }
}

/// The part `r` of a picture `wide` pixels wide.
fn part(pixels: &[u32], wide: u32, r: Changed) -> Option<Image> {
    let (w, h) = ((r.x1 - r.x0) as usize + 1, (r.y1 - r.y0) as usize + 1);
    let mut bytes = Vec::with_capacity(w * h * 4);
    for y in r.y0 as usize..r.y0 as usize + h {
        let from = y * wide as usize + r.x0 as usize;
        for p in &pixels[from..from + w] {
            bytes.extend_from_slice(&p.to_le_bytes());
        }
    }
    Image::from_rgba8(w as u32, h as u32, bytes)
}

impl Node for Matter2D {
    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn local_bounds(&self) -> Option<Rect> {
        Some(self.local_rect())
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.scroll(ctx);
        self.send(ctx);
    }

    /// Edits given back: the ground is asked for before the next step.
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.ask(ctx);
    }

    fn physics_process(&mut self, fixed_dt: f32, ctx: &mut NodeContext) {
        self.due += fixed_dt * 60.0;
        for _ in 0..MOST_STEPS {
            // A hair under one: 60 × 1/60 is not always 1.
            if self.due < 0.999 {
                break;
            }
            self.due -= 1.0;
            self.step();
        }
        self.due = self.due.min(1.0);
        // After the steps: what comes in is filled before the next one.
        self.scroll(ctx);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.send(ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let Some((texture, _)) = self.texture else {
            return;
        };
        for (dst, src) in self.picture_parts() {
            ctx.render()
                .draw_sprite(texture, dst, Some(src), tint(Color::WHITE, self.modulate));
        }
    }
}

canvas_item!(Matter2D, modulate);
