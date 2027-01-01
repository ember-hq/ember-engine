//! `Matter2D`: a world of live pixels (ADR-153). The rules are
//! `ember-matter`'s; the node steps them in the fixed step, draws them as
//! one picture, and sends the GPU only the parts that changed.

use super::CarvableSprite;
use super::canvas::{canvas_item, tint};
use super::matter_glow::{Fires, Shine};
use crate::matter_bodies::Ground;
use crate::matter_touch::Touch;
use crate::{DrawContext, Node, NodeContext, NodeId};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Image};
use ember_macros::Node;
use ember_matter::{BLOCK, Edits, Event, Happening, Rect as Changed, World, merge};
use ember_servers::{Material, ShaderCode, ShaderId, ShaderRef, TextureFilter, TextureId};
use glam::{Affine2, UVec2, Vec2};

/// The smallest and the largest side of a world, in pixels.
const SIDES: (f32, f32) = (16.0, 2048.0);
/// Heat is worked out for each part one step in this many.
const HEAT_EVERY: u32 = 4;
/// The most steps caught up in one fixed step of a slower game.
const MOST_STEPS: u32 = 4;

/// Something happened in the matter of `node`: a sound to play. Only sent
/// while something is connected to it; at most one of each kind for each
/// place 64 pixels wide, four times a second (melting and freezing: twice).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatterEvent {
    pub node: NodeId,
    pub kind: Happening,
    /// Its middle, in the world.
    pub at: Vec2,
    /// How many pixels since the last one.
    pub amount: u32,
}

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
    /// How warm the earth is far below, in degrees Celsius: heat comes up
    /// from the bottom of the box. Below 0 the ground is frozen all through.
    #[export]
    pub ground_temperature: f32,
    /// How deep the frost reaches when a script puts ground in cold air, in
    /// pixels. From then on it grows on cold nights, more slowly under snow,
    /// and thaws.
    #[export]
    pub frost_depth: f32,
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
    /// Tints snow and ice where the sky shines on them, three pixels deep:
    /// white at noon, pink at dusk. Set it by the hour; no pixel is drawn
    /// again for it.
    #[export]
    pub snow_light: Color,
    /// Tints the body of snow and ice, in its own shade: bluer than
    /// `snow_light`.
    #[export]
    pub snow_shade: Color,
    /// The colour of the light its embers and flames give in the dark of a
    /// Darkness2D.
    #[export]
    pub glow_color: Color,
    /// How bright that light is: 1 shows things as painted near a good fire,
    /// more reaches further. 0: fires give no light.
    #[export]
    pub glow_energy: f32,
    /// How far a good fire lights, in pixels. A lone ember lights a third of
    /// that.
    #[export]
    pub glow_radius: f32,
    /// The most fires that give light at a time, the brightest first. Embers
    /// near each other are one fire.
    #[export]
    pub glow_lights: u32,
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
    /// The layers whose bodies hold its matter back, as bits: snow lies on
    /// them, they push it aside, and water carries them. 0: matter falls
    /// through every body. Leave the hero's layer out, or he wears a hat of
    /// snow.
    #[export]
    pub collision_mask: u32,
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
    /// The bodies that hold it back.
    pub(crate) touch: Touch,
    /// The lights of its fires.
    fires: Fires,
    /// What happened last, kept for its room.
    happened: Vec<Event>,
    /// The seed `world` was made with.
    made_with: u32,
    /// The settings `world` runs on: temperature, water speed, fire speed,
    /// ground temperature, frost depth.
    set: [f32; 5],
    /// Steps owed, and flakes owed.
    due: f32,
    flakes: f32,
    /// The picture, RGBA, and the parts of it to send.
    pixels: Vec<u32>,
    changed: Vec<Changed>,
    texture: Option<(TextureId, UVec2)>,
    /// What tints the snow, made when it is first asked for; `Some(None)`:
    /// this renderer has no shaders.
    sky: Option<Option<ShaderId>>,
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
            ground_temperature: 4.0,
            frost_depth: 12.0,
            sun: 0.0,
            snowfall: 0.0,
            wind: 0.0,
            water_speed: 4.0,
            fire_speed: 3.0,
            snow_light: Color::WHITE,
            snow_shade: Color::WHITE,
            glow_color: Color::rgb(1.0, 0.58, 0.16),
            glow_energy: 1.2,
            glow_radius: 130.0,
            glow_lights: 4,
            modulate: Color::WHITE,
            filter: TextureFilter::Nearest,
            collision_layer: 1,
            collision_mask: 0,
            stride: 14.0,
            visible: true,
            z: 0.0,
            edits: Edits::default(),
            world: None,
            ground: Ground::default(),
            touch: Touch::default(),
            fires: Fires::default(),
            happened: Vec::new(),
            made_with: 0,
            set: [0.0; 5],
            due: 0.0,
            flakes: 0.0,
            pixels: Vec::new(),
            changed: Vec::new(),
            texture: None,
            sky: None,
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
        let set = [
            self.temperature,
            self.water_speed,
            self.fire_speed,
            self.ground_temperature,
            self.frost_depth,
        ];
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
            world.set_ground(Some(set[3]), set[4]);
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
            world.set_ground(Some(set[3]), set[4]);
            self.set = set;
        }
        world.sky = self.sun;
        world.wind = (self.wind.clamp(-1.0, 1.0) * 256.0) as i32;
        world
    }

    /// The pixels of the matter that a cut picture covers, each with its
    /// colour: `to_picture` leads from the matter's cells to its own space.
    pub fn covered(sprite: &CarvableSprite, to_picture: Affine2) -> Vec<([i32; 2], [u8; 3])> {
        let mut out = Vec::new();
        let (mut a, mut b) = (UVec2::MAX, UVec2::ZERO);
        sprite.each_pixel(|x, y, _| {
            a = a.min(UVec2::new(x, y));
            b = b.max(UVec2::new(x + 1, y + 1));
        });
        let Some(image) = sprite.image().filter(|_| b.x > 0) else {
            return out;
        };
        let (a, b, to_cells) = (a.as_vec2(), b.as_vec2(), to_picture.inverse());
        let corners = [a, b, Vec2::new(a.x, b.y), Vec2::new(b.x, a.y)]
            .map(|p| to_cells.transform_point2(sprite.to_local(p)));
        let from = corners.into_iter().fold(Vec2::MAX, Vec2::min);
        let to = corners.into_iter().fold(Vec2::MIN, Vec2::max);
        // (no picture is that large: a node scaled out of all measure is)
        let to = to.min(from + 2048.0);
        for y in from.y.floor() as i32..=to.y.ceil() as i32 {
            for x in from.x.floor() as i32..=to.x.ceil() as i32 {
                let middle = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let p = sprite.to_pixel(to_picture.transform_point2(middle)).floor();
                if !sprite.pixel_solid(p.x as i32, p.y as i32) {
                    continue;
                }
                let i = (p.y as usize * image.width() as usize + p.x as usize) * 4;
                if let Some(&[r, g, b, _]) = image.as_bytes().get(i..i + 4) {
                    out.push(([x, y], [r, g, b]));
                }
            }
        }
        out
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

    /// Sends what happened in the matter to who listens.
    fn tell(&mut self, ctx: &mut NodeContext) {
        let mut happened = std::mem::take(&mut self.happened);
        self.world().events(&mut happened);
        if !happened.is_empty() {
            let node = ctx.current_id();
            let space = ctx.tree().parent_transform(node) * self.transform.to_affine();
            let corner = self.corner();
            for e in &happened {
                ctx.emit_deferred(MatterEvent {
                    node,
                    kind: e.kind,
                    at: space.transform_point2(corner + Vec2::from(e.at)),
                    amount: e.amount,
                });
            }
        }
        self.happened = happened;
    }

    fn tinted(&self) -> bool {
        let plain = |c: Color| (c.r, c.g, c.b) == (1.0, 1.0, 1.0);
        !(plain(self.snow_light) && plain(self.snow_shade))
    }

    /// Makes the shader that tints the snow, once it is needed.
    fn make_sky(&mut self, ctx: &mut NodeContext) {
        if self.sky.is_some() || !self.tinted() {
            return;
        }
        let code = ShaderCode::parse("Matter2D's snow", include_str!("matter.eshader"));
        let made = code
            .map_err(|e| e.to_string())
            .and_then(|code| ctx.render().create_shader(&code).map_err(|e| e.to_string()));
        self.sky = Some(match made {
            Ok(shader) => {
                ctx.own_shader(shader);
                Some(shader)
            }
            Err(e) => {
                ember_core::log_warn!("⚠️  {}: its snow is not tinted: {e}", self.name);
                None
            }
        });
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
        self.make_sky(ctx);
    }

    /// Edits given back: the ground is asked for before the next step.
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.ask(ctx);
    }

    fn physics_process(&mut self, fixed_dt: f32, ctx: &mut NodeContext) {
        let heard = ctx.tree().signals_mut().has::<MatterEvent>();
        self.world().listen(heard);
        if self.world().waits() {
            // A script gave edits back in this very pass: the ground beside
            // them comes at its end.
            self.scroll(ctx);
            return;
        }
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
        if heard {
            self.tell(ctx);
        }
        // After the steps: what comes in is filled before the next one.
        self.scroll(ctx);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.send(ctx);
        self.make_sky(ctx);
        if let Some(world) = &self.world {
            let most = if self.glow_energy > 0.0 {
                self.glow_lights as usize
            } else {
                0
            };
            self.fires.follow(world, most, dt);
        }
    }

    fn lights(&self, space: glam::Affine2, out: &mut Vec<ember_servers::Light>) {
        let shine = Shine {
            color: self.glow_color,
            energy: self.glow_energy,
            radius: self.glow_radius,
        };
        self.fires.lights(shine, space, out);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let Some((texture, _)) = self.texture else {
            return;
        };
        let tint = tint(Color::WHITE, self.modulate);
        let shader = self.sky.flatten().filter(|_| self.tinted());
        let [light, shade] = [self.snow_light, self.snow_shade].map(|c| [c.r, c.g, c.b, 1.0]);
        for (dst, src) in self.picture_parts() {
            let Some(shader) = shader else {
                ctx.render().draw_sprite(texture, dst, Some(src), tint);
                continue;
            };
            let (dst, src, rows) = if self.scrolls {
                self.whole_rows(dst, src)
            } else {
                (dst, src, 1.0)
            };
            let values = [light, [shade[0], shade[1], shade[2], rows]];
            let material = Material {
                shader: ShaderRef::Custom(shader),
                values: &values,
                time: 0.0,
            };
            ctx.render()
                .draw_sprite_material(texture, dst, Some(src), tint, &material);
        }
    }
}

canvas_item!(Matter2D, modulate);
