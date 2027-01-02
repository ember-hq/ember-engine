//! `Darkness2D`, `Light2D` and `Occluder2D`: rooms in the dark, and
//! shadows (v0.4 L3, ADR-090, ADR-101, ADR-105).

use crate::{DrawContext, Node};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::{BlendMode, ColorVertex, Light, Outlines};
use glam::{Affine2, Vec2};

/// Darkens everything drawn before it, down to `color`, except where a
/// [`Light2D`] shines: one per scene is enough.
///
/// What it darkens is a question of `z`: nodes of the world with a lower
/// `z` (and those before it in the tree at the same one) are in the dark;
/// nodes above it, and `CanvasLayer`s (a HUD), stay bright. White changes
/// nothing, black hides what no light reaches.
#[derive(Node, Debug, Clone)]
#[class_name = "Darkness2D"]
pub struct Darkness2D {
    name: String,
    /// What no light reaches turns this colour. White changes nothing,
    /// black hides it.
    #[export]
    pub color: Color,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
}

impl Default for Darkness2D {
    fn default() -> Self {
        Self {
            name: "Darkness2D".into(),
            color: Color::rgb(0.2, 0.22, 0.4),
            visible: true,
            z: 50.0,
        }
    }
}

impl Darkness2D {
    pub fn new(color: Color) -> Self {
        Self {
            color,
            ..Self::default()
        }
    }
}

impl Node for Darkness2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn darkness(&self) -> Option<Color> {
        Some(self.color)
    }
}

/// A light in a room darkened by a [`Darkness2D`]; without one it shows
/// nothing, unless it has a `glow`.
///
/// `glow` (v0.5 E1, 0 by default) also adds the light's colour over the
/// picture, blended additively, fading with the same reach, `spread` and
/// `softness`: a lamp by day, a spark's flash, a hot ember, with no
/// darkness in the scene. It is drawn where the light stands in the draw
/// order (its `z`), so it brightens what was drawn before it; under a
/// darkness it is darkened like the rest (put the light above the
/// darkness's `z` to keep it bright). It casts no shadow.
///
/// It fades from its origin to `radius`, in `color`. `energy` 1 shows the
/// picture as painted at the centre; more makes the bright part wider.
/// `spread` is how wide it shines, in degrees: 360 all around, less for a
/// beam along the node's +x (turn it with `rotation`), whose sides fade
/// over `softness` (0 to 1) of its width. A negative place in `z` does
/// not matter: a light shines on everything the darkness covers.
///
/// With `shadows` on, what casts a shadow stops it (ADR-101): a
/// `TileMap`'s colliding tiles, a `Shape2D` or `CollisionShape2D` with
/// `casts_shadow`, and an [`Occluder2D`] (ADR-105). Each costs a little,
/// so it is off until asked for; `tree.set_shadows(false)` turns every
/// one off at once. `shadow_blur` softens their edges (ADR-105): how big
/// the lamp looks to what casts the shadow, in units. 0, the default,
/// gives sharp edges; with more, each edge is a soft band that widens
/// away from the caster.
///
/// `height` is how high it hangs over the picture (v0.5, ADR-111): a
/// sprite, animated sprite or tile map with a `normal_map` is shaded by
/// the angle between its surface and the light, so a low light shows
/// relief and a high one lights it flat. What has no normal map is
/// lit as always.
#[derive(Node, Debug, Clone)]
#[class_name = "Light2D"]
pub struct Light2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The colour of the light.
    #[export]
    pub color: Color,
    /// How bright it is. 1 shows things as painted at the centre; more
    /// makes the bright part wider.
    #[export]
    pub energy: f32,
    /// How far it reaches, in pixels, fading to nothing at the edge.
    #[export]
    pub radius: f32,
    /// How wide it shines, in degrees: 360 all around, less for a beam
    /// along the node's +x. Turn the beam with `rotation`.
    #[export]
    pub spread: f32,
    /// How much of a beam's width fades at its sides, from 0 (a hard
    /// edge) to 1.
    #[export]
    pub softness: f32,
    /// On, walls, shapes and occluders that cast a shadow stop this
    /// light. Off until asked for: each shadow costs a little.
    #[export]
    pub shadows: bool,
    /// Softens the shadows' edges: how big the lamp looks, in pixels.
    /// 0 gives sharp edges.
    #[export]
    pub shadow_blur: f32,
    /// How high the light hangs over the picture, in pixels. Only what has
    /// a `normal_map` cares: a low light grazes it and shows its relief,
    /// a high one lights it nearly flat (ADR-111).
    #[export]
    pub height: f32,
    /// Adds the light's colour over the picture, blended additively, even
    /// with no Darkness2D: 1 adds it at full strength at the centre, fading
    /// to nothing at radius. 0 (the default): no glow.
    #[export]
    pub glow: f32,
    /// Where it is drawn among the others, for its glow: it brightens what
    /// has a lower z.
    #[export]
    pub z: f32,
    #[export]
    pub visible: bool,
}

/// How many slices a glow's circle is cut in.
const GLOW_SLICES: usize = 32;
/// How many rings, from the centre out, a glow fades through.
const GLOW_RINGS: usize = 4;

impl Default for Light2D {
    fn default() -> Self {
        Self {
            name: "Light2D".into(),
            transform: Transform2D::IDENTITY,
            color: Color::WHITE,
            energy: 1.0,
            radius: 64.0,
            spread: 360.0,
            softness: 0.3,
            shadows: false,
            shadow_blur: 0.0,
            height: ember_servers::LIGHT_HEIGHT,
            glow: 0.0,
            z: 0.0,
            visible: true,
        }
    }
}

impl Light2D {
    pub fn new(radius: f32, color: Color) -> Self {
        Self {
            radius,
            color,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// The light in world space, `space` being the node's own.
    fn shine(&self, space: Affine2) -> Light {
        let m = space.matrix2;
        let scale = m.x_axis.length().max(m.y_axis.length());
        Light {
            center: space.translation,
            radius: self.radius * scale,
            color: self.color,
            energy: self.energy * self.color.a,
            direction: m.x_axis.y.atan2(m.x_axis.x),
            spread: self.spread.to_radians(),
            softness: self.softness,
            shadows: self.shadows,
            blur: self.shadow_blur.max(0.0) * scale,
            height: self.height.max(1.0) * scale,
        }
    }

    /// How strong the glow is `t` of the way out (0 the centre, 1 the
    /// radius): `glow` times the light's falloff, `energy` widening it.
    pub fn glow_at(&self, t: f32) -> f32 {
        let fall = (1.0 - t.clamp(0.0, 1.0)).powi(2);
        self.glow.max(0.0) * (fall * self.energy.max(0.0)).min(1.0)
    }

    /// How much a beam shines at `angle` radians from its middle: 1 inside,
    /// fading over `softness` of its half width to 0 at its side.
    fn beam_at(&self, angle: f32) -> f32 {
        let half = self.spread.clamp(0.0, 360.0).to_radians() / 2.0;
        if half >= std::f32::consts::PI {
            return 1.0;
        }
        let soft = (self.softness.clamp(0.0, 1.0) * half).max(1e-4);
        ((half - angle.abs()) / soft).clamp(0.0, 1.0)
    }

    /// The glow's triangles, in the node's own space: a fan cut in rings,
    /// each corner coloured by [`Self::glow_at`] and the beam's sides.
    pub fn glow_triangles(&self) -> Vec<ColorVertex> {
        if self.glow <= 0.0 || self.radius <= 0.0 || self.spread <= 0.0 {
            return Vec::new();
        }
        let half = self.spread.clamp(0.0, 360.0).to_radians() / 2.0;
        let slices = ((GLOW_SLICES as f32 * half / std::f32::consts::PI).ceil() as usize).max(2);
        let corner = |ring: usize, slice: usize| {
            let t = ring as f32 / GLOW_RINGS as f32;
            let angle = -half + 2.0 * half * slice as f32 / slices as f32;
            let mut c = self.color;
            c.a *= self.glow_at(t) * self.beam_at(angle);
            ColorVertex::new(Vec2::from_angle(angle) * self.radius * t, c)
        };
        let mut out = Vec::with_capacity(slices * (GLOW_RINGS * 2 - 1) * 3);
        for slice in 0..slices {
            out.extend([corner(0, slice), corner(1, slice), corner(1, slice + 1)]);
            for ring in 1..GLOW_RINGS {
                let (a, b) = (corner(ring, slice), corner(ring, slice + 1));
                let (c, d) = (corner(ring + 1, slice), corner(ring + 1, slice + 1));
                out.extend([a, c, d, a, d, b]);
            }
        }
        out
    }
}

impl Node for Light2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn visible(&self) -> bool {
        self.visible
    }

    /// A small square on the origin, so the light can be picked in the
    /// editor without covering what it shines on.
    fn local_bounds(&self) -> Option<Rect> {
        Some(Rect::new(-8.0, -8.0, 16.0, 16.0))
    }

    fn light(&self, space: Affine2) -> Option<Light> {
        Some(self.shine(space))
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn blend(&self) -> BlendMode {
        if self.glow > 0.0 {
            BlendMode::Add
        } else {
            BlendMode::Alpha
        }
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let glow = self.glow_triangles();
        if !glow.is_empty() {
            ctx.render().draw_triangles(&glow);
        }
    }
}

/// A shape that only stops light (v0.4 L3b, ADR-105): a closed polygon
/// of `points` in the node's own space, moved, turned and scaled by its
/// `transform`. The game does not draw it; the editor shows its outline
/// and lets its points be dragged. For a shadow no sprite or shape gives:
/// a roof's edge, a slanted beam, a rock drawn on the background.
///
/// The points may go round either way and need not make a convex shape,
/// but the outline must not cross itself. Fewer than three points, or
/// points in a line, cast nothing. Like a wall, it is lit on the faces
/// that look at a light and dark behind; a light inside it casts nothing
/// from it. Hide it (`visible`) to let the light through.
#[derive(Node, Debug, Clone)]
#[class_name = "Occluder2D"]
pub struct Occluder2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The corners of the shape that stops light, in the node's own
    /// space. The outline must not cross itself.
    #[export]
    pub points: Vec<Vec2>,
    #[export]
    pub visible: bool,
}

impl Default for Occluder2D {
    /// A 32-unit square round its origin, so a new one shows and casts.
    fn default() -> Self {
        Self {
            name: "Occluder2D".into(),
            transform: Transform2D::IDENTITY,
            points: vec![
                Vec2::new(-16.0, -16.0),
                Vec2::new(16.0, -16.0),
                Vec2::new(16.0, 16.0),
                Vec2::new(-16.0, 16.0),
            ],
            visible: true,
        }
    }
}

impl Occluder2D {
    pub fn new(points: Vec<Vec2>) -> Self {
        Self {
            points,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }
}

impl Node for Occluder2D {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn visible(&self) -> bool {
        self.visible
    }

    fn casts_shadow(&self) -> bool {
        self.points.len() >= 3
    }

    fn occluders(&self, space: Affine2, light: &Light, out: &mut Outlines) {
        let corners: Vec<Vec2> = self
            .points
            .iter()
            .map(|p| space.transform_point2(*p))
            .collect();
        push_within(&corners, light.bounds(), out);
    }

    /// The points' box, for picking and the selection's outline.
    fn local_bounds(&self) -> Option<Rect> {
        let first = *self.points.first()?;
        let (lo, hi) = self
            .points
            .iter()
            .fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        Some(Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y))
    }

    fn draw(&self, _ctx: &mut DrawContext) {}
}

/// Add `rect` (in the space `space` maps to the world) to `out` if it
/// may reach into `area`.
pub(crate) fn rect_occluder(space: Affine2, rect: Rect, area: Rect, out: &mut Outlines) {
    let corners = [
        Vec2::new(rect.x, rect.y),
        Vec2::new(rect.x + rect.w, rect.y),
        Vec2::new(rect.x + rect.w, rect.y + rect.h),
        Vec2::new(rect.x, rect.y + rect.h),
    ]
    .map(|p| space.transform_point2(p));
    push_within(&corners, area, out);
}

/// Add a polygon of `sides` corners on a circle of `radius` round the
/// origin, the first at `start` radians, if it may reach into `area`.
pub(crate) fn round_occluder(
    space: Affine2,
    radius: f32,
    sides: u32,
    start: f32,
    area: Rect,
    out: &mut Outlines,
) {
    let sides = sides.clamp(3, 64);
    let corners: Vec<Vec2> = (0..sides)
        .map(|i| {
            let angle = start + std::f32::consts::TAU * i as f32 / sides as f32;
            space.transform_point2(Vec2::from_angle(angle) * radius)
        })
        .collect();
    push_within(&corners, area, out);
}

/// How many sides a circle's shadow takes: enough that its edge looks
/// round.
pub(crate) const CIRCLE_SIDES: u32 = 24;

pub(crate) fn push_within(corners: &[Vec2], area: Rect, out: &mut Outlines) {
    let (min, max) = corners.iter().fold(
        (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let apart =
        max.x < area.x || max.y < area.y || min.x > area.x + area.w || min.y > area.y + area.h;
    if !apart {
        out.push(corners.iter().copied());
    }
}
