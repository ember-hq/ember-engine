//! `Darkness2D` and `Light2D`: rooms in the dark (v0.4 L3, ADR-090).

use crate::{DrawContext, Node};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::Light;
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
