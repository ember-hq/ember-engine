//! What v0.4 adds to a draw call: blend modes, sprite effects, off-screen
//! pictures, lights and their shadows (rounds L1 to L3, ADR-090,
//! ADR-101).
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
    /// Whether what casts a shadow stops it (ADR-101).
    pub shadows: bool,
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

/// Outlines in world space: what casts a light's shadows, given with
/// each light to [`draw_lights`](crate::RenderingServer::draw_lights),
/// and the shadows themselves ([`Outlines::shadows`], ADR-101), which
/// are always convex. Kept in one list, so a map of a thousand tiles is
/// two vectors, not a thousand.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outlines {
    points: Vec<Vec2>,
    /// Where each outline ends in `points`.
    ends: Vec<u32>,
}

impl Outlines {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a closed outline, its corners in order either way round:
    /// convex or not (an `Occluder2D`, ADR-105), but not crossing itself.
    /// Fewer than three corners, or no area, adds nothing.
    pub fn push(&mut self, corners: impl IntoIterator<Item = Vec2>) {
        let start = self.points.len();
        self.points.extend(corners);
        let new = &mut self.points[start..];
        let area: f32 = (0..new.len())
            .map(|i| new[i].perp_dot(new[(i + 1) % new.len()]))
            .sum();
        if new.len() < 3 || !area.is_finite() || area.abs() < 1e-6 {
            self.points.truncate(start);
            return;
        }
        // One way round for all: the inside is where `(b - a).perp_dot(p
        // - a)` is positive, clockwise on a screen whose y points down.
        if area < 0.0 {
            new.reverse();
        }
        self.ends.push(self.points.len() as u32);
    }

    /// Add one edge of something solid, the solid side on its right as
    /// seen on the screen (where `(b - a).perp_dot(p - a)` is positive):
    /// the face of a wall of tiles, whose cells inside give none.
    pub fn push_edge(&mut self, a: Vec2, b: Vec2) {
        if a != b && a.is_finite() && b.is_finite() {
            self.points.extend([a, b]);
            self.ends.push(self.points.len() as u32);
        }
    }

    /// How many outlines (and edges).
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.ends.clear();
    }

    /// Each outline's corners; two for an edge alone.
    pub fn iter(&self) -> impl Iterator<Item = &[Vec2]> + '_ {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        starts
            .zip(self.ends.iter().copied())
            .map(|(a, b)| &self.points[a as usize..b as usize])
    }

    /// The shadows these outlines cast from a light at `center` that
    /// reaches `radius`: one convex piece behind each edge that faces
    /// away from it, out past `radius`. An outline is lit on the side
    /// that faces the light, as a wall is, and dark behind; one with the
    /// light inside it casts nothing (a lamp set in a wall). An outline
    /// that is not convex casts right too: whatever is behind it is
    /// behind the last face a ray from the light leaves it through.
    pub fn shadows(&self, center: Vec2, radius: f32) -> Outlines {
        let mut out = Outlines::new();
        if radius <= 0.0 {
            return out;
        }
        for outline in self.iter() {
            let n = outline.len();
            // An edge alone is not closed: it has one side.
            let count = if n == 2 { 1 } else { n };
            let edges = (0..count).map(|i| (outline[i], outline[(i + 1) % n]));
            if n > 2 && inside(outline, center) {
                continue;
            }
            for (a, b) in edges {
                if (b - a).perp_dot(center - a) <= 0.0 || segment_distance(center, a, b) >= radius {
                    continue;
                }
                cast(center, radius, a, b, &mut out);
            }
        }
        out
    }
}

/// True if `p` is inside the closed outline, convex or not: a ray
/// from it crosses the outline an odd number of times.
fn inside(outline: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    let mut j = outline.len() - 1;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[j];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            odd = !odd;
        }
        j = i;
    }
    odd
}

/// How far `p` is from the segment `a`–`b`.
fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// The shadow of the edge `a`–`b` from `center`: the edge, then points
/// on the rays through its ends, far enough out that the piece covers
/// all the light reaches behind it. Steps of at most a quarter turn keep
/// the far side outside the light's circle.
fn cast(center: Vec2, radius: f32, a: Vec2, b: Vec2, out: &mut Outlines) {
    let (da, db) = (a - center, b - center);
    let far = 2.0 * radius.max(da.length()).max(db.length());
    let from = db.y.atan2(db.x);
    let turn = db.perp_dot(da).atan2(db.dot(da));
    let steps = ((turn.abs() / std::f32::consts::FRAC_PI_2).ceil() as usize).max(1);
    let rim = (0..=steps).map(|i| {
        let angle = from + turn * i as f32 / steps as f32;
        center + Vec2::from_angle(angle) * far
    });
    out.push([a, b].into_iter().chain(rim));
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
            shadows: false,
        }
    }

    fn square(x: f32, y: f32, size: f32) -> [Vec2; 4] {
        [
            Vec2::new(x, y),
            Vec2::new(x, y + size),
            Vec2::new(x + size, y + size),
            Vec2::new(x + size, y),
        ]
    }

    /// True if `p` is inside one of `pieces` (convex, one way round).
    fn shaded(pieces: &Outlines, p: Vec2) -> bool {
        pieces
            .iter()
            .any(|o| (0..o.len()).all(|i| (o[(i + 1) % o.len()] - o[i]).perp_dot(p - o[i]) >= 0.0))
    }

    #[test]
    fn outlines_turn_one_way_and_drop_what_has_no_area() {
        let mut o = Outlines::new();
        o.push(square(0.0, 0.0, 1.0));
        o.push([Vec2::ZERO, Vec2::X]);
        o.push([Vec2::ZERO, Vec2::X, Vec2::X * 2.0]);
        assert_eq!(o.len(), 1);
        let first = o.iter().next().unwrap();
        assert_eq!(first.len(), 4);
        assert!((first[1] - first[0]).perp_dot(Vec2::splat(0.5) - first[0]) > 0.0);
    }

    #[test]
    fn a_box_shades_what_is_behind_it_and_not_its_own_face() {
        let mut o = Outlines::new();
        o.push(square(10.0, -1.0, 2.0));
        let pieces = o.shadows(Vec2::ZERO, 30.0);
        assert!(!pieces.is_empty());
        assert!(shaded(&pieces, Vec2::new(20.0, 0.0)), "behind it");
        assert!(shaded(&pieces, Vec2::new(29.0, 0.5)), "out to the radius");
        assert!(!shaded(&pieces, Vec2::new(5.0, 0.0)), "before it");
        assert!(!shaded(&pieces, Vec2::new(10.5, 0.0)), "its lit face");
        assert!(!shaded(&pieces, Vec2::new(20.0, 10.0)), "beside its shadow");
        assert!(shaded(
            &o.shadows(Vec2::new(11.0, 10.0), 30.0),
            Vec2::new(11.0, -10.0)
        ));
    }

    #[test]
    fn a_light_close_to_a_long_wall_is_stopped_all_along_it() {
        let mut o = Outlines::new();
        o.push([
            Vec2::new(-100.0, 1.0),
            Vec2::new(100.0, 1.0),
            Vec2::new(100.0, 2.0),
            Vec2::new(-100.0, 2.0),
        ]);
        let pieces = o.shadows(Vec2::ZERO, 50.0);
        for x in [-45.0, -10.0, 0.0, 10.0, 45.0] {
            assert!(shaded(&pieces, Vec2::new(x, 4.0)), "under the wall at {x}");
        }
        assert!(!shaded(&pieces, Vec2::new(0.0, -10.0)));
    }

    #[test]
    fn an_edge_alone_casts_only_from_its_solid_side() {
        let mut o = Outlines::new();
        o.push_edge(Vec2::new(-5.0, 10.0), Vec2::new(5.0, 10.0));
        o.push_edge(Vec2::ZERO, Vec2::ZERO);
        assert_eq!(o.len(), 1);
        assert!(
            o.shadows(Vec2::ZERO, 30.0).is_empty(),
            "the light is on its open side"
        );
        let pieces = o.shadows(Vec2::new(0.0, 20.0), 30.0);
        assert!(shaded(&pieces, Vec2::new(0.0, 5.0)));
        assert!(!shaded(&pieces, Vec2::new(0.0, 15.0)));
    }

    #[test]
    fn a_light_inside_an_outline_or_out_of_reach_casts_nothing() {
        let mut o = Outlines::new();
        o.push(square(-1.0, -1.0, 2.0));
        assert!(o.shadows(Vec2::ZERO, 30.0).is_empty(), "a lamp in a wall");
        assert!(o.shadows(Vec2::new(100.0, 0.0), 30.0).is_empty(), "too far");
        assert!(o.shadows(Vec2::new(5.0, 0.0), 0.0).is_empty(), "no light");
    }

    #[test]
    fn an_outline_that_is_not_convex_casts_from_its_far_faces() {
        // An L: the arm along the top, the leg down the left.
        let l = [
            Vec2::new(0.0, 0.0),
            Vec2::new(30.0, 0.0),
            Vec2::new(30.0, 10.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(10.0, 30.0),
            Vec2::new(0.0, 30.0),
        ];
        let mut o = Outlines::new();
        o.push(l);
        let first = o.iter().next().unwrap().to_vec();
        assert_eq!(first.len(), 6, "kept whole");
        // A lamp in the notch: the arm shades above, the leg to the left.
        let lamp = Vec2::new(20.0, 20.0);
        let pieces = o.shadows(lamp, 60.0);
        assert!(shaded(&pieces, Vec2::new(20.0, -10.0)), "above the arm");
        assert!(shaded(&pieces, Vec2::new(-10.0, 20.0)), "left of the leg");
        assert!(!shaded(&pieces, Vec2::new(40.0, 40.0)), "the open side");
        assert!(!shaded(&pieces, Vec2::new(15.0, 15.0)), "the notch itself");
        assert!(!shaded(&pieces, Vec2::new(25.0, 5.0)), "the arm's lit face");
        // A lamp inside the L, in the arm or the leg, casts nothing.
        assert!(o.shadows(Vec2::new(25.0, 5.0), 60.0).is_empty());
        assert!(o.shadows(Vec2::new(5.0, 25.0), 60.0).is_empty());
        // In the notch, it is outside even if the box around it is not.
        assert!(!inside(&first, lamp));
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
