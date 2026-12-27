//! Wind (v0.5 W1, ADR-125): a [`Wind`] is a pure function of a world
//! point and the tree's clock; a [`WindZone2D`] node gives the tree one
//! each frame, and every system asks the sum through [`WindField`]
//! (`NodeTree::wind_at`, `NodeContext::wind_at`, `DrawContext::wind_at`,
//! Luau's `physics.wind_at`).

use crate::{Node, NodeContext};
use ember_core::hash::hash_u32;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use glam::Vec2;
use std::sync::Arc;

/// The most zones the tree sums. More are left out (a warning would be
/// noise every frame): a scene needs one, a few at most.
pub const MAX_WIND_ZONES: usize = 8;

/// One wind: a steady push along `direction`, gusts that roll across the
/// world, and turbulence. Everything comes from `seed` and the time, so
/// the same scene blows the same on every run, natively and on the web.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wind {
    /// Unit vector the wind blows along.
    pub direction: Vec2,
    /// The steady speed, in world pixels a second.
    pub strength: f32,
    /// How much a full gust adds, as a share of `strength`: 1 doubles it.
    pub gust_strength: f32,
    /// Average seconds from one gust to the next.
    pub gust_interval: f32,
    /// How fast a gust front rolls along the wind, in pixels a second. 0:
    /// a gust is everywhere at once.
    pub gust_speed: f32,
    /// Swirls on top, in pixels a second.
    pub turbulence: f32,
    /// How big one swirl is, in pixels.
    pub turbulence_size: f32,
    pub seed: u32,
    /// The world rect it blows in; `None` everywhere.
    pub area: Option<Rect>,
    /// With an area: how many pixels inside its edge it fades in.
    pub falloff: f32,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            direction: Vec2::X,
            strength: 30.0,
            gust_strength: 1.0,
            gust_interval: 4.0,
            gust_speed: 160.0,
            turbulence: 8.0,
            turbulence_size: 96.0,
            seed: 1,
            area: None,
            falloff: 32.0,
        }
    }
}

/// A hash of an integer cell as 0..1.
fn cell(seed: u32, x: i32) -> f32 {
    (hash_u32(seed, x as u32) >> 8) as f32 / (1u32 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth 1D value noise in 0..1.
fn noise1(seed: u32, x: f32) -> f32 {
    let i = x.floor();
    let t = smooth(x - i);
    let i = i as i32;
    let a = cell(seed, i);
    let b = cell(seed, i.wrapping_add(1));
    a + (b - a) * t
}

/// Smooth 2D value noise in -1..1.
fn noise2(seed: u32, p: Vec2) -> f32 {
    let (ix, iy) = (p.x.floor(), p.y.floor());
    let (tx, ty) = (smooth(p.x - ix), smooth(p.y - iy));
    let (ix, iy) = (ix as i32, iy as i32);
    let at = |x: i32, y: i32| cell(hash_u32(seed, y as u32), x);
    let a = at(ix, iy);
    let b = at(ix.wrapping_add(1), iy);
    let c = at(ix, iy.wrapping_add(1));
    let d = at(ix.wrapping_add(1), iy.wrapping_add(1));
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    (top + (bottom - top) * ty) * 2.0 - 1.0
}

impl Wind {
    /// How strong the gust is at `pos` and `time`, 0 (calm) to 1 (a
    /// full gust). Mostly calm, a gust now and then, never a jump.
    pub fn gust_at(&self, pos: Vec2, time: f64) -> f32 {
        if self.gust_strength == 0.0 {
            return 0.0;
        }
        // A gust front reaches points further along the wind later.
        let along = if self.gust_speed > 0.0 {
            pos.dot(self.direction) / self.gust_speed
        } else {
            0.0
        };
        // Wrapped so f32 keeps its precision after hours of play.
        let t = ((time - f64::from(along)) / f64::from(self.gust_interval.max(0.05)))
            .rem_euclid(65_536.0) as f32;
        let n = noise1(self.seed, t);
        let g = ((n - 0.45) / 0.4).clamp(0.0, 1.0);
        smooth(g)
    }

    /// How much of the wind reaches `pos`: 1 inside its area (or
    /// everywhere without one), fading to 0 over `falloff` at the edge.
    pub fn weight_at(&self, pos: Vec2) -> f32 {
        let Some(a) = self.area else {
            return 1.0;
        };
        let inside = (pos.x - a.x)
            .min(a.x + a.w - pos.x)
            .min(pos.y - a.y)
            .min(a.y + a.h - pos.y);
        if inside <= 0.0 {
            0.0
        } else if self.falloff <= 0.0 {
            1.0
        } else {
            smooth((inside / self.falloff).min(1.0))
        }
    }

    /// The wind's velocity at `pos` at `time`, in pixels a second.
    pub fn velocity_at(&self, pos: Vec2, time: f64) -> Vec2 {
        let w = self.weight_at(pos);
        if w == 0.0 {
            return Vec2::ZERO;
        }
        let gust = self.gust_at(pos, time);
        let mut v = self.direction * self.strength * (1.0 + self.gust_strength * gust);
        if self.turbulence != 0.0 {
            // Swirls carried along by the wind, slowly changing.
            let size = self.turbulence_size.max(1.0);
            let drift = (time * f64::from(self.strength.max(4.0) / size)).rem_euclid(4096.0) as f32;
            let p = pos / size - self.direction * drift;
            let wobble = (time * 0.25).rem_euclid(4096.0) as f32;
            let swirl = Vec2::new(
                noise2(self.seed ^ 0x51ED, p + Vec2::new(wobble, 0.0)),
                noise2(self.seed ^ 0xA77E, p + Vec2::new(0.0, wobble)),
            );
            // Stronger in a gust, as real gusts are rough.
            v += swirl * self.turbulence * (1.0 + gust);
        }
        v * w
    }
}

/// The winds the tree has this frame and its clock: what a wind query
/// reads. Cheap to clone (shared list).
#[derive(Debug, Clone, Default)]
pub struct WindField {
    winds: Arc<[Wind]>,
    time: f64,
}

impl WindField {
    pub fn new(winds: Arc<[Wind]>, time: f64) -> Self {
        Self { winds, time }
    }

    /// No wind at all.
    pub fn is_calm(&self) -> bool {
        self.winds.is_empty()
    }

    pub fn winds(&self) -> &[Wind] {
        &self.winds
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// The summed wind velocity at a world point, in pixels a second.
    pub fn at(&self, pos: Vec2) -> Vec2 {
        self.winds
            .iter()
            .map(|w| w.velocity_at(pos, self.time))
            .sum()
    }

    /// The strongest gust at `pos`, 0..1 (what a sound or a crown's
    /// rustle can follow).
    pub fn gust_at(&self, pos: Vec2) -> f32 {
        self.winds
            .iter()
            .map(|w| w.gust_at(pos, self.time) * w.weight_at(pos))
            .fold(0.0, f32::max)
    }
}

/// Wind for the scene: particles that opt in (`wind_factor`), snowfall,
/// a shader with a `wind` parameter (the `sway` material bends a tree's
/// crown) and scripts (`physics.wind_at(pos)`) all read it.
///
/// It blows along `direction` at `strength` pixels a second; gusts add up
/// to `gust_strength` times more, about every `gust_interval` seconds,
/// and roll across the world at `gust_speed`; `turbulence` adds swirls of
/// `turbulence_size`. With `size` zero it blows everywhere; otherwise in
/// a box of that size centred on the node, fading in over `falloff`.
/// Several zones add up. The same `seed` blows the same way every run.
#[derive(Node, Debug, Clone)]
#[class_name = "WindZone2D"]
pub struct WindZone2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The way it blows. (1, 0) is to the right.
    #[export]
    pub direction: Vec2,
    /// The steady wind, in pixels a second.
    #[export]
    pub strength: f32,
    /// How much a full gust adds, as a share of strength: 1 doubles it, 0 has
    /// no gusts.
    #[export]
    pub gust_strength: f32,
    /// About how many seconds from one gust to the next.
    #[export]
    pub gust_interval: f32,
    /// How fast a gust rolls across the world, in pixels a second, so trees
    /// bend one after the other. 0: everywhere at once.
    #[export]
    pub gust_speed: f32,
    /// Swirls on top of the wind, in pixels a second. 0: smooth wind.
    #[export]
    pub turbulence: f32,
    /// How big one swirl is, in pixels.
    #[export]
    pub turbulence_size: f32,
    /// The box it blows in, centred on the node. (0, 0): everywhere.
    #[export]
    pub size: Vec2,
    /// With a size: how many pixels inside the box's edge the wind fades in.
    #[export]
    pub falloff: f32,
    /// Picks the gust pattern. The same seed blows the same way each time.
    #[export]
    pub seed: u32,
    /// Off: no wind from this zone.
    #[export]
    pub enabled: bool,
}

impl Default for WindZone2D {
    fn default() -> Self {
        let w = Wind::default();
        Self {
            name: "WindZone2D".into(),
            transform: Transform2D::IDENTITY,
            direction: w.direction,
            strength: w.strength,
            gust_strength: w.gust_strength,
            gust_interval: w.gust_interval,
            gust_speed: w.gust_speed,
            turbulence: w.turbulence,
            turbulence_size: w.turbulence_size,
            size: Vec2::ZERO,
            falloff: w.falloff,
            seed: w.seed,
            enabled: true,
        }
    }
}

impl WindZone2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: blow along `direction` at `strength` pixels a second.
    pub fn blowing(mut self, direction: Vec2, strength: f32) -> Self {
        self.direction = direction;
        self.strength = strength;
        self
    }

    /// The wind it gives, its box centred on `center` (world).
    pub fn wind(&self, center: Vec2) -> Wind {
        let area = (self.size.x > 0.0 && self.size.y > 0.0).then(|| {
            Rect::new(
                center.x - self.size.x / 2.0,
                center.y - self.size.y / 2.0,
                self.size.x,
                self.size.y,
            )
        });
        Wind {
            direction: self.direction.try_normalize().unwrap_or(Vec2::X),
            strength: self.strength,
            gust_strength: self.gust_strength.max(0.0),
            gust_interval: self.gust_interval.max(0.05),
            gust_speed: self.gust_speed.max(0.0),
            turbulence: self.turbulence,
            turbulence_size: self.turbulence_size.max(1.0),
            seed: self.seed,
            area,
            falloff: self.falloff.max(0.0),
        }
    }

    fn publish(&self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        let center = ctx
            .tree()
            .parent_transform(me)
            .transform_point2(self.transform.position);
        let wind = self.enabled.then(|| self.wind(center));
        ctx.tree().publish_wind(me, wind);
    }
}

impl Node for WindZone2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.publish(ctx);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.publish(ctx);
    }

    fn local_bounds(&self) -> Option<Rect> {
        (self.size.x > 0.0 && self.size.y > 0.0).then(|| {
            Rect::new(
                -self.size.x / 2.0,
                -self.size.y / 2.0,
                self.size.x,
                self.size.y,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_stays_in_range_and_is_smooth() {
        let mut last = noise1(3, 0.0);
        for i in 1..2000 {
            let x = i as f32 * 0.01;
            let n = noise1(3, x);
            assert!((0.0..=1.0).contains(&n));
            assert!((n - last).abs() < 0.05, "a jump at {x}");
            last = n;
            let m = noise2(3, Vec2::new(x, x * 0.7));
            assert!((-1.0..=1.0).contains(&m));
        }
    }

    #[test]
    fn a_calm_wind_blows_its_strength_along_its_direction() {
        let w = Wind {
            gust_strength: 0.0,
            turbulence: 0.0,
            strength: 40.0,
            direction: Vec2::NEG_X,
            ..Wind::default()
        };
        assert_eq!(
            w.velocity_at(Vec2::new(123.0, -9.0), 17.5),
            Vec2::new(-40.0, 0.0)
        );
    }

    #[test]
    fn gusts_come_and_go_and_roll_across_the_world() {
        let w = Wind {
            turbulence: 0.0,
            ..Wind::default()
        };
        let samples: Vec<f32> = (0..600)
            .map(|i| w.gust_at(Vec2::ZERO, i as f64 * 0.1))
            .collect();
        assert!(samples.contains(&0.0), "some calm");
        assert!(samples.iter().any(|g| *g > 0.8), "some strong gusts");
        // A point 160 px down the wind sees the same gust a second later.
        let here = w.gust_at(Vec2::ZERO, 10.0);
        let there = w.gust_at(Vec2::new(160.0, 0.0), 11.0);
        assert!((here - there).abs() < 1e-4);
        // Same seed, same wind; another seed, another.
        let other = Wind { seed: 9, ..w };
        assert_ne!(
            samples,
            (0..600)
                .map(|i| other.gust_at(Vec2::ZERO, i as f64 * 0.1))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_zone_with_an_area_fades_at_its_edge() {
        let w = Wind {
            area: Some(Rect::new(0.0, 0.0, 100.0, 100.0)),
            falloff: 20.0,
            gust_strength: 0.0,
            turbulence: 0.0,
            ..Wind::default()
        };
        assert_eq!(w.velocity_at(Vec2::new(-5.0, 50.0), 0.0), Vec2::ZERO);
        assert_eq!(
            w.velocity_at(Vec2::new(50.0, 50.0), 0.0),
            Vec2::new(30.0, 0.0)
        );
        let edge = w.velocity_at(Vec2::new(10.0, 50.0), 0.0).x;
        assert!(edge > 0.0 && edge < 30.0, "{edge}");
    }

    #[test]
    fn the_field_sums_its_winds_and_stays_precise_late() {
        let a = Wind {
            gust_strength: 0.0,
            turbulence: 0.0,
            ..Wind::default()
        };
        let b = Wind {
            direction: Vec2::Y,
            strength: 10.0,
            ..a
        };
        let f = WindField::new(Arc::from(vec![a, b]), 5.0);
        assert_eq!(f.at(Vec2::ZERO), Vec2::new(30.0, 10.0));
        assert!(WindField::default().is_calm());
        // Ten hours in, far away: still finite and in range.
        let w = Wind::default();
        let v = w.velocity_at(Vec2::new(1.0e6, 0.0), 36_000.0);
        assert!(v.is_finite() && v.length() < 200.0, "{v}");
    }
}
