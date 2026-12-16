//! What v0.4 adds to a draw call: blend modes, sprite effects, off-screen
//! pictures and lights (rounds L1 to L3, ADR-090).
//!
//! Every method that takes one of these has a default in
//! [`RenderingServer`](crate::RenderingServer) that draws plainly, so a
//! backend without them still shows the game.

use ember_core::Color;
use ember_core::math::Rect;
use glam::Vec2;

/// How a draw is laid over what is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlendMode {
    /// Over it, by its alpha.
    #[default]
    Alpha,
    /// Added to it: glows, sparks, beams of light.
    Add,
    /// Multiplied with it: shade, tinted glass.
    Multiply,
}

impl BlendMode {
    /// The names a scene file uses (`#[export(enum)]`).
    pub const NAMES: [&'static str; 3] = ["Alpha", "Add", "Multiply"];
}

impl ember_core::VariantValue for BlendMode {
    fn to_variant(&self) -> ember_core::Variant {
        ember_core::Variant::String(Self::NAMES[*self as usize].into())
    }

    fn from_variant(v: &ember_core::Variant) -> Option<Self> {
        match v.as_str()? {
            "Alpha" => Some(Self::Alpha),
            "Add" => Some(Self::Add),
            "Multiply" => Some(Self::Multiply),
            _ => None,
        }
    }
}

/// What [`draw_sprite_fx`](crate::RenderingServer::draw_sprite_fx) does
/// to a texture. [`SpriteFx::NONE`] is a plain sprite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteFx {
    /// Painted over the picture; its alpha is how much (1: a silhouette).
    pub flash: Color,
    /// A line one texture pixel wide around the picture; clear: none.
    pub outline: Color,
}

impl SpriteFx {
    pub const NONE: Self = Self {
        flash: Color::rgba(1.0, 1.0, 1.0, 0.0),
        outline: Color::rgba(1.0, 1.0, 1.0, 0.0),
    };

    pub fn is_none(&self) -> bool {
        self.flash.a <= 0.0 && self.outline.a <= 0.0
    }
}

impl Default for SpriteFx {
    fn default() -> Self {
        Self::NONE
    }
}

/// Which off-screen picture: a backend keeps one of each, and makes it
/// again when its size changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    /// The game's canvas, one picture pixel per canvas unit (sharp
    /// pixels, L1).
    Canvas,
}

/// One light, in world (camera) space, drawn on the dark of
/// [`draw_lights`](crate::RenderingServer::draw_lights).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub center: Vec2,
    /// Where the light has faded to nothing.
    pub radius: f32,
    pub color: Color,
    /// 1 shows the picture as painted at the centre; more makes the
    /// bright middle wider.
    pub energy: f32,
    /// The way a beam points, in radians (0 is +x, clockwise on screen).
    pub direction: f32,
    /// The beam's width in radians; a full turn or more is a round light.
    pub spread: f32,
    /// How much of the beam's width fades at its edges, 0..1.
    pub softness: f32,
}

impl Light {
    /// True for a light that shines all around.
    pub fn is_round(&self) -> bool {
        self.spread >= std::f32::consts::TAU - 1e-3
    }

    /// The square it can reach.
    pub fn bounds(&self) -> Rect {
        let r = self.radius.max(0.0);
        Rect::new(self.center.x - r, self.center.y - r, r * 2.0, r * 2.0)
    }

    /// The fan that draws it: around the centre, each direction (radians)
    /// and how strong the light is that way (0..1). Neighbours make one
    /// triangle with the centre. Empty for a light that shows nothing.
    pub fn fan(&self) -> Vec<(f32, f32)> {
        if self.radius <= 0.0 || self.energy <= 0.0 || self.spread <= 0.0 {
            return Vec::new();
        }
        if self.is_round() {
            const SIDES: usize = 32;
            return (0..=SIDES)
                .map(|i| (std::f32::consts::TAU * i as f32 / SIDES as f32, 1.0))
                .collect();
        }
        let half = self.spread / 2.0;
        let soft = half * self.softness.clamp(0.0, 1.0);
        let from = self.direction - half;
        let mut out = Vec::new();
        if soft > 0.0 {
            out.push((from, 0.0));
        }
        let full = self.spread - soft * 2.0;
        let steps = ((full / 0.2).ceil() as usize).max(1);
        for i in 0..=steps {
            out.push((from + soft + full * i as f32 / steps as f32, 1.0));
        }
        if soft > 0.0 {
            out.push((from + self.spread, 0.0));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beam(spread: f32, softness: f32) -> Light {
        Light {
            center: Vec2::ZERO,
            radius: 10.0,
            color: Color::WHITE,
            energy: 1.0,
            direction: 1.0,
            spread,
            softness,
        }
    }

    #[test]
    fn a_beam_fans_around_its_direction_and_fades_at_its_edges() {
        let fan = beam(1.0, 0.5).fan();
        let (first, last) = (fan[0], *fan.last().unwrap());
        assert!((first.0 - 0.5).abs() < 1e-5 && first.1 == 0.0);
        assert!((last.0 - 1.5).abs() < 1e-5 && last.1 == 0.0);
        assert!(fan.windows(2).all(|w| w[1].0 >= w[0].0));
        assert!(fan.iter().any(|(_, s)| *s == 1.0));
    }

    #[test]
    fn a_round_light_closes_and_a_dead_one_draws_nothing() {
        let fan = beam(std::f32::consts::TAU, 0.0).fan();
        assert!((fan.last().unwrap().0 - fan[0].0 - std::f32::consts::TAU).abs() < 1e-4);
        assert!(beam(0.0, 0.0).fan().is_empty());
        let mut off = beam(1.0, 0.0);
        off.energy = 0.0;
        assert!(off.fan().is_empty());
    }
}
