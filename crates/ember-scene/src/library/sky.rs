//! `Sky2D` (v0.5 W1, ADR-125): a sky that turns from night to day by a
//! time of day, with stars, and the ambient light to match.

use crate::{DrawContext, Node, NodeContext};
use ember_core::hash::hash_u32;
use ember_core::math::Rect;
use ember_core::{Color, Variant};
use ember_macros::Node;
use ember_servers::ColorVertex;
use glam::Vec2;

/// The most stars drawn.
pub const MAX_STARS: u32 = 1000;

/// A sky behind everything: a gradient from `*_top` at the top of the view
/// to `*_bottom` at the bottom, turning through night, dawn, day and dusk
/// as `time_of_day` goes round (hours, 0 to 24; dawn is at `sunrise`,
/// dusk at `sunset`). It covers whatever the camera shows, so it needs no
/// size.
///
/// On clear nights `stars` (0 to 1) shows `star_count` stars that twinkle
/// by `twinkle`, placed by `seed` and pinned to the view like a far sky.
/// Set `stars` to 0 for a cloudy night.
///
/// `ambient` is the light of the hour (`*_ambient`): with `darkness`
/// naming a `Darkness2D`, its colour follows it, so the lit world darkens
/// at night and lamps show. The darkness darkens the sky too (it is drawn
/// before it), so the sky then brightens its own colours by as much and
/// shows them as given; a star can only be as bright as the night's
/// ambient lets it, so snowy nights want a fairly light `night_ambient`. `bands` above 1 draws the gradient in that
/// many flat bands, as pixel art often does.
#[derive(Node, Debug, Clone)]
#[class_name = "Sky2D"]
pub struct Sky2D {
    name: String,
    /// The hour, 0 to 24: 0 is midnight, 12 noon. It wraps.
    #[export]
    pub time_of_day: f32,
    /// The hour the sun comes up: dawn's colours are there.
    #[export]
    pub sunrise: f32,
    /// The hour the sun goes down: dusk's colours are there.
    #[export]
    pub sunset: f32,
    /// The top of the sky at night.
    #[export]
    pub night_top: Color,
    /// The bottom of the sky at night, at the horizon.
    #[export]
    pub night_bottom: Color,
    /// The top of the sky at sunrise.
    #[export]
    pub dawn_top: Color,
    /// The bottom of the sky at sunrise, where the sun comes up.
    #[export]
    pub dawn_bottom: Color,
    /// The top of the sky by day.
    #[export]
    pub day_top: Color,
    /// The bottom of the sky by day, paler near the horizon.
    #[export]
    pub day_bottom: Color,
    /// The top of the sky at sunset.
    #[export]
    pub dusk_top: Color,
    /// The bottom of the sky at sunset.
    #[export]
    pub dusk_bottom: Color,
    /// The light at night: what the darkness turns things.
    #[export]
    pub night_ambient: Color,
    /// The light at sunrise.
    #[export]
    pub dawn_ambient: Color,
    /// The light by day. White changes nothing.
    #[export]
    pub day_ambient: Color,
    /// The light at sunset.
    #[export]
    pub dusk_ambient: Color,
    /// How bright the stars are on a clear night, 0 to 1. 0: none (clouds).
    #[export]
    pub stars: f32,
    /// How many stars.
    #[export]
    pub star_count: u32,
    /// How much the stars twinkle, 0 to 1.
    #[export]
    pub twinkle: f32,
    /// Picks where the stars are.
    #[export]
    pub seed: u32,
    /// A Darkness2D whose colour follows the ambient light, as a path from
    /// this node. Empty: none.
    #[export]
    pub darkness: String,
    /// Above 1: the gradient is drawn in that many flat bands. 0 or 1: smooth.
    #[export]
    pub bands: u32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    /// The darkness colour last set, so a still sky sets nothing; the
    /// sky makes up for it when it draws.
    darkness_set: Option<Color>,
}

impl Default for Sky2D {
    fn default() -> Self {
        Self {
            name: "Sky2D".into(),
            time_of_day: 12.0,
            sunrise: 7.0,
            sunset: 17.0,
            night_top: Color::new(0.015625, 0.03125, 0.09375, 1.0),
            night_bottom: Color::new(0.078125, 0.09375, 0.203125, 1.0),
            dawn_top: Color::new(0.234375, 0.296875, 0.515625, 1.0),
            dawn_bottom: Color::new(0.9375, 0.65625, 0.546875, 1.0),
            day_top: Color::new(0.453125, 0.625, 0.84375, 1.0),
            day_bottom: Color::new(0.796875, 0.875, 0.953125, 1.0),
            dusk_top: Color::new(0.203125, 0.203125, 0.421875, 1.0),
            dusk_bottom: Color::new(0.875, 0.5, 0.421875, 1.0),
            night_ambient: Color::new(0.3125, 0.359375, 0.53125, 1.0),
            dawn_ambient: Color::new(0.75, 0.6875, 0.703125, 1.0),
            day_ambient: Color::new(1.0, 1.0, 1.0, 1.0),
            dusk_ambient: Color::new(0.703125, 0.546875, 0.59375, 1.0),
            stars: 1.0,
            star_count: 140,
            twinkle: 0.5,
            seed: 1,
            darkness: String::new(),
            bands: 0,
            visible: true,
            z: -100.0,
            darkness_set: None,
        }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    if t >= 1.0 {
        return b;
    }
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// One look of the sky, at one hour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyLook {
    pub top: Color,
    pub bottom: Color,
    pub ambient: Color,
    /// How much of night it is, 0 (day) to 1 (night): the stars show by it.
    pub night: f32,
}

impl Sky2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: the sky at `hour`.
    pub fn at_hour(mut self, hour: f32) -> Self {
        self.time_of_day = hour;
        self
    }

    /// The four looks and the hours they hold, in order round the day:
    /// night until an hour before sunrise, dawn at sunrise, day from two
    /// hours after it to two before sunset, dusk at sunset, night from an
    /// hour and a half after it.
    fn keys(&self) -> [(f32, SkyLook); 6] {
        let rise = self.sunrise.clamp(2.0, 11.0);
        let set = self.sunset.clamp(rise + 4.5, 22.0);
        let night = SkyLook {
            top: self.night_top,
            bottom: self.night_bottom,
            ambient: self.night_ambient,
            night: 1.0,
        };
        let dawn = SkyLook {
            top: self.dawn_top,
            bottom: self.dawn_bottom,
            ambient: self.dawn_ambient,
            night: 0.3,
        };
        let day = SkyLook {
            top: self.day_top,
            bottom: self.day_bottom,
            ambient: self.day_ambient,
            night: 0.0,
        };
        let dusk = SkyLook {
            top: self.dusk_top,
            bottom: self.dusk_bottom,
            ambient: self.dusk_ambient,
            night: 0.3,
        };
        [
            (rise - 1.0, night),
            (rise, dawn),
            (rise + 2.0, day),
            (set - 2.0, day),
            (set, dusk),
            (set + 1.5, night),
        ]
    }

    /// The sky at `hour` (wrapped to 0..24).
    pub fn look_at(&self, hour: f32) -> SkyLook {
        let h = hour.rem_euclid(24.0);
        let keys = self.keys();
        let (first, last) = (keys[0], keys[keys.len() - 1]);
        if h <= first.0 || h >= last.0 {
            return last.1;
        }
        for pair in keys.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if h <= b {
                let t = ((h - a) / (b - a).max(1e-3)).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t);
                return SkyLook {
                    top: mix(la.top, lb.top, t),
                    bottom: mix(la.bottom, lb.bottom, t),
                    ambient: mix(la.ambient, lb.ambient, t),
                    night: la.night + (lb.night - la.night) * t,
                };
            }
        }
        last.1
    }

    /// The sky now.
    pub fn look(&self) -> SkyLook {
        self.look_at(self.time_of_day)
    }

    /// The ambient light now.
    pub fn ambient(&self) -> Color {
        self.look().ambient
    }

    /// Every star inside `view` (a world rect) at `time`: its top-left,
    /// its side and its colour. None by day or with `stars` 0.
    pub fn star_points(
        &self,
        view: Rect,
        night: f32,
        time: f64,
        out: &mut Vec<(Vec2, f32, Color)>,
    ) {
        let shine = (self.stars.clamp(0.0, 1.0) * ((night - 0.3) / 0.7).clamp(0.0, 1.0)).min(1.0);
        if shine <= 0.0 {
            return;
        }
        let t = time.rem_euclid(3600.0) as f32;
        for i in 0..self.star_count.min(MAX_STARS) {
            let h = hash_u32(self.seed, i);
            // In the upper two thirds, thinning toward the horizon.
            let u = unit(h);
            let v = unit(hash_u32(h, 3));
            let v = v * v * 0.66;
            let big = unit(hash_u32(h, 5)) > 0.93;
            let base = 0.35 + 0.65 * unit(hash_u32(h, 7));
            let rate = 0.8 + 2.2 * unit(hash_u32(h, 11));
            let phase = unit(hash_u32(h, 13)) * std::f32::consts::TAU;
            let flicker =
                1.0 - self.twinkle.clamp(0.0, 1.0) * 0.5 * (1.0 + (t * rate + phase).sin());
            // Few steps of brightness, as pixel art.
            let a = ((base * flicker * shine * 4.0).round() / 4.0).min(1.0);
            if a <= 0.0 {
                continue;
            }
            let blue = unit(hash_u32(h, 17)) * 0.15;
            let p = Vec2::new(view.x + u * view.w, view.y + v * view.h).round();
            out.push((
                p,
                if big { 2.0 } else { 1.0 },
                Color::new(1.0 - blue, 1.0 - blue * 0.4, 1.0, a),
            ));
        }
    }

    fn sync_darkness(&mut self, ctx: &mut NodeContext) {
        if self.darkness.is_empty() {
            return;
        }
        let ambient = self.ambient();
        if self.darkness_set == Some(ambient) {
            return;
        }
        if let Some(id) = ctx.find(&self.darkness)
            && let Some(node) = ctx.tree().get_mut(id)
            && node.set_property("color", &Variant::Color(ambient))
        {
            self.darkness_set = Some(ambient);
        }
    }
}

impl Node for Sky2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.sync_darkness(ctx);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.sync_darkness(ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let cam = ctx.camera();
        let v = ctx.viewport();
        let a = cam.screen_to_world(Vec2::new(v.x, v.y));
        let b = cam.screen_to_world(Vec2::new(v.x + v.w, v.y + v.h));
        let view = Rect::new(a.x, a.y, b.x - a.x, b.y - a.y);
        let mut look = self.look();
        // Under the darkness it sets, the sky is darkened by the ambient
        // like the world: show its own colours by brightening them first.
        let lift = |c: Color, by: Color| {
            let up = |c: f32, by: f32| if by > 0.0 { (c / by).min(1.0) } else { c };
            Color::new(up(c.r, by.r), up(c.g, by.g), up(c.b, by.b), c.a)
        };
        let under = self.darkness_set;
        if let Some(by) = under {
            look.top = lift(look.top, by);
            look.bottom = lift(look.bottom, by);
        }
        let mut verts = Vec::with_capacity(6 * 2 + 6 * self.star_count.min(MAX_STARS) as usize);
        let mut quad = |p: Vec2, size: Vec2, top: Color, bottom: Color| {
            let (q, r, s) = (
                p + Vec2::new(size.x, 0.0),
                p + size,
                p + Vec2::new(0.0, size.y),
            );
            verts.extend([
                ColorVertex::new(p, top),
                ColorVertex::new(q, top),
                ColorVertex::new(r, bottom),
                ColorVertex::new(p, top),
                ColorVertex::new(r, bottom),
                ColorVertex::new(s, bottom),
            ]);
        };
        if self.bands > 1 {
            let n = self.bands.min(64);
            let h = view.h / n as f32;
            for i in 0..n {
                let c = mix(look.top, look.bottom, (i as f32 + 0.5) / n as f32);
                let y = (view.y + h * i as f32).floor();
                let next = (view.y + h * (i + 1) as f32).ceil();
                quad(Vec2::new(view.x, y), Vec2::new(view.w, next - y), c, c);
            }
        } else {
            quad(
                Vec2::new(view.x, view.y),
                Vec2::new(view.w, view.h),
                look.top,
                look.bottom,
            );
        }
        let mut stars = Vec::new();
        self.star_points(view, look.night, ctx.time(), &mut stars);
        for (p, s, c) in stars {
            let c = under.map_or(c, |by| lift(c, by));
            quad(p, Vec2::splat(s), c, c);
        }
        let r = ctx.render();
        let back = r.transform().inverse();
        r.push_transform(back);
        r.draw_triangles(&verts);
        r.pop_transform();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sky_turns_round_the_day() {
        let s = Sky2D::new();
        assert_eq!(s.look_at(12.0).top, s.day_top);
        assert_eq!(s.look_at(0.0).top, s.night_top);
        assert_eq!(s.look_at(24.0).top, s.night_top);
        assert_eq!(s.look_at(s.sunrise).bottom, s.dawn_bottom);
        assert_eq!(s.look_at(s.sunset).bottom, s.dusk_bottom);
        assert_eq!(s.look_at(12.0).ambient, s.day_ambient);
        assert_eq!(s.look_at(2.0).night, 1.0);
        // Between dusk and night, between their colours.
        let late = s.look_at(s.sunset + 0.75);
        assert!(late.night > 0.3 && late.night < 1.0);
    }

    #[test]
    fn stars_show_on_clear_nights_only_and_twinkle() {
        let mut s = Sky2D::new();
        let view = Rect::new(0.0, 0.0, 640.0, 360.0);
        let count = |s: &Sky2D, night: f32, t: f64| {
            let mut out = Vec::new();
            s.star_points(view, night, t, &mut out);
            out
        };
        assert!(count(&s, 0.0, 0.0).is_empty(), "none by day");
        let night = count(&s, 1.0, 0.0);
        assert!(night.len() > 60);
        assert_ne!(night, count(&s, 1.0, 0.7), "they twinkle");
        assert_eq!(night, count(&s, 1.0, 0.0), "the same at the same time");
        s.stars = 0.0;
        assert!(count(&s, 1.0, 0.0).is_empty(), "a cloudy night");
        for (p, _, _) in night {
            assert!(p.y <= 0.67 * 360.0 && p.x == p.x.round());
        }
    }
}
