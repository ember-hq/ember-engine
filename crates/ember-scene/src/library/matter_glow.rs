//! The light of a `Matter2D`'s fires (ADR-153): a few lights that follow what
//! glows, so embers and flames shine in a [`Darkness2D`](crate::Darkness2D).

use ember_core::Color;
use ember_matter::{Glow, World};
use ember_servers::{LIGHT_HEIGHT, Light};
use glam::{Affine2, Vec2};

/// What the settings of a `Matter2D` ask for.
#[derive(Clone, Copy)]
pub(crate) struct Shine {
    pub color: Color,
    pub energy: f32,
    pub radius: f32,
}

/// One fire's light, on its way to where the fire is and how it burns. Its
/// place is the world's: it stays when a box that scrolls moves on.
#[derive(Clone, Copy, Debug)]
struct Fire {
    at: Vec2,
    /// 0 out, 1 a good fire.
    strength: f32,
    half: f32,
    /// Its own time in the flicker.
    phase: f32,
}

/// How many glowing pixels are a good fire (an ember with air counts as 3).
const GOOD_FIRE: f32 = 240.0;
/// A light goes on for a fire this near, in pixels.
const SAME: f32 = 64.0;
/// Fainter than this, a light is out.
const OUT: f32 = 0.02;

/// The lights in use.
#[derive(Default)]
pub(crate) struct Fires {
    fires: Vec<Fire>,
    glows: Vec<Glow>,
    clock: f32,
}

/// A smooth line between -1 and 1 that never repeats soon.
fn waver(t: f32) -> f32 {
    ((t * 7.3).sin() + (t * 11.9 + 1.7).sin() * 0.7 + (t * 3.1 + 0.6).sin() * 0.8) / 2.5
}

impl Fires {
    /// Moves the lights towards the fires of `world`, `dt` seconds.
    pub fn follow(&mut self, world: &World, most: usize, dt: f32) {
        if most == 0 {
            self.fires.clear();
            return;
        }
        world.glows(most, &mut self.glows);
        let [x, y] = world.corner().map(|n| n as f32);
        for glow in &mut self.glows {
            glow.at = [glow.at[0] + x, glow.at[1] + y];
        }
        if self.glows.is_empty() && self.fires.is_empty() {
            return;
        }
        self.clock += dt;
        let ease = |rate: f32| (rate * dt).min(1.0);
        let mut free = self.glows.clone();
        for fire in &mut self.fires {
            let near = free
                .iter()
                .map(|g| Vec2::from(g.at).distance(fire.at))
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|n| n.1 < SAME);
            let Some((n, _)) = near else {
                fire.strength -= fire.strength * ease(4.0);
                continue;
            };
            let glow = free.swap_remove(n);
            let strength = (glow.weight as f32 / GOOD_FIRE).sqrt().min(1.0);
            fire.at += (Vec2::from(glow.at) - fire.at) * ease(5.0);
            fire.half += (glow.half - fire.half) * ease(5.0);
            fire.strength += (strength - fire.strength) * ease(5.0);
        }
        self.fires.retain(|f| f.strength > OUT);
        for glow in free {
            // Room for a new one: the faintest that is going out leaves.
            let phase = glow.at[0] * 0.37 + glow.at[1] * 0.11;
            self.fires.push(Fire {
                at: glow.at.into(),
                strength: (glow.weight as f32 / GOOD_FIRE).sqrt().min(1.0) * 0.3 + OUT,
                half: glow.half,
                phase,
            });
        }
        if self.fires.len() > most {
            self.fires.sort_by(|a, b| b.strength.total_cmp(&a.strength));
            self.fires.truncate(most);
        }
    }

    /// The lights in world space: a wide one for each fire, and a small
    /// strong one that shows its embers as bright as they are.
    pub fn lights(&self, shine: Shine, space: Affine2, out: &mut Vec<Light>) {
        if shine.energy <= 0.0 || shine.radius <= 0.0 {
            return;
        }
        let m = space.matrix2;
        let scale = m.x_axis.length().max(m.y_axis.length());
        let light = |at: Vec2, radius: f32, color: Color, energy: f32| Light {
            center: space.transform_point2(at),
            radius: radius * scale,
            color,
            energy,
            direction: 0.0,
            spread: std::f32::consts::TAU,
            softness: 0.0,
            shadows: false,
            blur: 0.0,
            height: LIGHT_HEIGHT * scale,
        };
        for f in &self.fires {
            let w = waver(self.clock + f.phase);
            let sway = Vec2::new(waver(self.clock * 0.8 + f.phase + 9.0), 0.0) * 1.5;
            out.push(light(
                f.at + sway,
                shine.radius * (0.3 + 0.7 * f.strength) * (1.0 + 0.03 * w),
                shine.color,
                shine.energy * shine.color.a * (0.25 + 0.75 * f.strength) * (1.0 + 0.1 * w),
            ));
            // Strong in its middle: the embers' own colours show.
            out.push(light(
                f.at,
                f.half / 0.6 + 3.0,
                Color::rgb(1.0, 0.6, 0.35),
                1.6,
            ));
        }
    }
}
