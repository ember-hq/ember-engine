//! `Darkness2D` and `Light2D`: rooms in the dark, and shadows (v0.4 L3,
//! ADR-090, ADR-101).

use crate::{DrawContext, Node};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::{Light, Outlines};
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
/// nothing.
///
/// It fades from its origin to `radius`, in `color`. `energy` 1 shows the
/// picture as painted at the centre; more makes the bright part wider.
/// `spread` is how wide it shines, in degrees: 360 all around, less for a
/// beam along the node's +x (turn it with `rotation`), whose sides fade
/// over `softness` (0 to 1) of its width. A negative place in `z` does
/// not matter: a light shines on everything the darkness covers.
///
/// With `shadows` on, what casts a shadow stops it (ADR-101): a
/// `TileMap`'s colliding tiles, and a `Shape2D` or `CollisionShape2D`
/// with `casts_shadow`. Each costs a little, so it is off until asked
/// for; `tree.set_shadows(false)` turns every one off at once.
#[derive(Node, Debug, Clone)]
#[class_name = "Light2D"]
pub struct Light2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    #[export]
    pub color: Color,
    #[export]
    pub energy: f32,
    #[export]
    pub radius: f32,
    #[export]
    pub spread: f32,
    #[export]
    pub softness: f32,
    #[export]
    pub shadows: bool,
    #[export]
    pub visible: bool,
}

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
        Light {
            center: space.translation,
            radius: self.radius * m.x_axis.length().max(m.y_axis.length()),
            color: self.color,
            energy: self.energy * self.color.a,
            direction: m.x_axis.y.atan2(m.x_axis.x),
            spread: self.spread.to_radians(),
            softness: self.softness,
            shadows: self.shadows,
        }
    }
}

impl Node for Light2D {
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

fn push_within(corners: &[Vec2], area: Rect, out: &mut Outlines) {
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
