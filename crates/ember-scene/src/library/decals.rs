//! `Decals2D` (v0.5 W1, ADR-125): marks left in the world, kept in
//! chunks, with a cap on memory.

use crate::{DrawContext, Node, NodeContext};
use ember_assets::{Handle, Texture};
use ember_core::Color;
use ember_core::math::Rect;
use ember_macros::Node;
use ember_servers::TextureFilter;
use glam::{Affine2, Vec2};
use std::collections::BTreeMap;

/// One mark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    /// Its centre, in world pixels.
    pub pos: Vec2,
    /// Turned by this many radians.
    pub rotation: f32,
    /// Which picture (an index into the layer's pictures; `u16::MAX`: the
    /// layer's own `texture`).
    pub picture: u16,
    /// Its size against the picture's (v0.5 E1): (1, 1) as drawn, (0.125,
    /// 0.125) an eighth. A negative axis mirrors it.
    pub scale: Vec2,
    /// The fade clock when it was made.
    pub born: f32,
    /// Makes the order of making: the oldest goes first.
    seq: u64,
}

/// The layer's own texture, for [`Stamp::picture`].
const OWN: u16 = u16::MAX;

/// The most pictures a layer stamps with.
pub const MAX_DECAL_PICTURES: usize = 64;

#[derive(Debug, Clone, Default)]
struct Picture {
    path: String,
    handle: Option<Handle<Texture>>,
    /// Tried to load (once).
    tried: bool,
}

/// Marks left in the world: footprints in the snow, drag lines, chop
/// marks, scorch. [`Self::stamp`] (Luau `decals:stamp(texture, pos,
/// rotation, scale)`) leaves one, a picture centred on a world point; empty
/// `texture` uses the layer's own, and with none a `size` square of
/// `color`. [`Self::stamp_scaled`] draws it bigger or smaller (v0.5 E1):
/// a chip drawn for a close-up, stamped at an eighth when the view goes
/// back. Draw it just above the ground with its `z`.
///
/// Marks are kept in square chunks of `chunk_size` pixels and only those
/// the camera sees are drawn, so an endless world costs what is on screen.
/// At most `max_stamps` are kept: past that the oldest goes. With
/// `fade_seconds` above 0 each fades out over that long and is dropped
/// (snow filling a footprint); `fade_rate` speeds the fading up or stops
/// it (0: tracks keep while it does not snow). Marks are not saved with
/// the scene.
#[derive(Node, Debug, Clone)]
#[class_name = "Decals2D"]
pub struct Decals2D {
    name: String,
    /// The picture a stamp uses when it names none. Empty: a square of color.
    #[export]
    pub texture: String,
    /// Multiplies every mark's colour (a square's colour without a texture).
    #[export]
    pub color: Color,
    /// The square's size, in pixels, when there is no texture.
    #[export]
    pub size: Vec2,
    /// The most marks kept. Past that the oldest goes.
    #[export]
    pub max_stamps: u32,
    /// The side of the squares marks are kept in, in pixels. Only the squares
    /// the camera sees are drawn.
    #[export]
    pub chunk_size: f32,
    /// How many seconds a mark takes to fade away. 0: marks stay.
    #[export]
    pub fade_seconds: f32,
    /// How fast marks fade: 1 as fade_seconds says, 2 twice as fast, 0 not at
    /// all for now.
    #[export]
    pub fade_rate: f32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    chunks: BTreeMap<(i32, i32), Vec<Stamp>>,
    count: usize,
    seq: u64,
    /// Seconds of fading so far (`fade_rate` times the time).
    clock: f32,
    pictures: Vec<Picture>,
    own: Picture,
}

impl Default for Decals2D {
    fn default() -> Self {
        Self {
            name: "Decals2D".into(),
            texture: String::new(),
            color: Color::new(0.625, 0.703125, 0.8125, 0.796875),
            size: Vec2::new(3.0, 2.0),
            max_stamps: 2048,
            chunk_size: 256.0,
            fade_seconds: 0.0,
            fade_rate: 1.0,
            visible: true,
            z: 1.0,
            chunks: BTreeMap::new(),
            count: 0,
            seq: 0,
            clock: 0.0,
            pictures: Vec::new(),
            own: Picture::default(),
        }
    }
}

impl Decals2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    fn chunk_of(&self, pos: Vec2) -> (i32, i32) {
        let s = self.chunk_size.max(16.0);
        ((pos.x / s).floor() as i32, (pos.y / s).floor() as i32)
    }

    /// Leave a mark of `texture` (a path; empty: the layer's own) centred
    /// on `pos` (world), turned `rotation` radians. `false` when the layer
    /// already stamps with [`MAX_DECAL_PICTURES`] other pictures.
    pub fn stamp(&mut self, texture: &str, pos: Vec2, rotation: f32) -> bool {
        self.stamp_scaled(texture, pos, rotation, Vec2::ONE)
    }

    /// [`Self::stamp`], `scale` times the picture's size (v0.5 E1): 0.5
    /// on both axes is half as big; a negative axis mirrors it.
    pub fn stamp_scaled(&mut self, texture: &str, pos: Vec2, rotation: f32, scale: Vec2) -> bool {
        let texture = texture.trim();
        let picture = if texture.is_empty() || texture == self.texture {
            OWN
        } else {
            match self.pictures.iter().position(|p| p.path == texture) {
                Some(i) => i as u16,
                None if self.pictures.len() < MAX_DECAL_PICTURES => {
                    self.pictures.push(Picture {
                        path: texture.into(),
                        ..Picture::default()
                    });
                    (self.pictures.len() - 1) as u16
                }
                None => return false,
            }
        };
        self.seq += 1;
        let stamp = Stamp {
            pos,
            rotation,
            picture,
            scale,
            born: self.clock,
            seq: self.seq,
        };
        let key = self.chunk_of(pos);
        self.chunks.entry(key).or_default().push(stamp);
        self.count += 1;
        while self.count > self.max_stamps as usize {
            self.drop_oldest();
        }
        true
    }

    fn drop_oldest(&mut self) {
        let oldest = self
            .chunks
            .iter()
            .filter_map(|(k, v)| v.first().map(|s| (s.seq, *k)))
            .min();
        let Some((_, key)) = oldest else {
            self.count = 0;
            return;
        };
        if let Some(list) = self.chunks.get_mut(&key) {
            list.remove(0);
            self.count -= 1;
            if list.is_empty() {
                self.chunks.remove(&key);
            }
        }
    }

    /// How many marks are kept.
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// How many chunks hold marks.
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Forget every mark.
    pub fn clear(&mut self) {
        self.chunks.clear();
        self.count = 0;
    }

    /// Forget the marks in the chunks `rect` (world) touches: a chunk of an
    /// endless world that was dropped.
    pub fn clear_rect(&mut self, rect: Rect) {
        let (x0, y0) = self.chunk_of(Vec2::new(rect.x, rect.y));
        let (x1, y1) = self.chunk_of(Vec2::new(rect.x + rect.w, rect.y + rect.h));
        let gone: Vec<_> = self
            .chunks
            .range((x0, i32::MIN)..=(x1, i32::MAX))
            .filter(|((_, y), _)| (y0..=y1).contains(y))
            .map(|(k, _)| *k)
            .collect();
        for k in gone {
            if let Some(list) = self.chunks.remove(&k) {
                self.count -= list.len();
            }
        }
    }

    /// The marks in the chunks `rect` (world) touches, oldest first in each
    /// chunk.
    pub fn stamps_in(&self, rect: Rect) -> impl Iterator<Item = &Stamp> + '_ {
        let (x0, y0) = self.chunk_of(Vec2::new(rect.x, rect.y));
        let (x1, y1) = self.chunk_of(Vec2::new(rect.x + rect.w, rect.y + rect.h));
        self.chunks
            .range((x0, i32::MIN)..=(x1, i32::MAX))
            .filter(move |((_, y), _)| (y0..=y1).contains(y))
            .flat_map(|(_, v)| v.iter())
    }

    /// How much of a mark shows, 1 (new) to 0 (faded away).
    pub fn strength(&self, stamp: &Stamp) -> f32 {
        if self.fade_seconds <= 0.0 {
            return 1.0;
        }
        (1.0 - (self.clock - stamp.born) / self.fade_seconds).clamp(0.0, 1.0)
    }

    /// Move the fade clock `dt` seconds on and drop the marks faded away.
    pub fn advance(&mut self, dt: f32) {
        if self.fade_seconds <= 0.0 {
            return;
        }
        self.clock += dt.max(0.0) * self.fade_rate.max(0.0);
        let (clock, fade) = (self.clock, self.fade_seconds);
        let mut dropped = 0;
        self.chunks.retain(|_, list| {
            let keep = list
                .iter()
                .position(|s| clock - s.born < fade)
                .unwrap_or(list.len());
            dropped += keep;
            list.drain(..keep);
            !list.is_empty()
        });
        self.count -= dropped;
    }

    fn load(ctx: &mut NodeContext, node: &str, p: &mut Picture) {
        if p.tried || p.path.is_empty() {
            return;
        }
        p.tried = true;
        p.handle = super::load_texture(ctx, node, &p.path, TextureFilter::Nearest);
    }

    fn sync(&mut self, ctx: &mut NodeContext) {
        if self.own.path != self.texture {
            self.own = Picture {
                path: self.texture.clone(),
                ..Picture::default()
            };
        }
        let name = self.name.clone();
        Self::load(ctx, &name, &mut self.own);
        for p in &mut self.pictures {
            Self::load(ctx, &name, p);
        }
    }

    fn picture(&self, i: u16) -> Option<(ember_servers::TextureId, Vec2)> {
        let p = if i == OWN {
            &self.own
        } else {
            self.pictures.get(i as usize)?
        };
        let t = p.handle.as_ref()?.get();
        Some((t.id, Vec2::new(t.width as f32, t.height as f32)))
    }
}

impl Node for Decals2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    /// Marks are at world places: they go along (ADR-120).
    fn origin_shifted(&mut self, moved: Vec2) {
        for mut stamp in std::mem::take(&mut self.chunks).into_values().flatten() {
            stamp.pos += moved;
            let key = self.chunk_of(stamp.pos);
            self.chunks.entry(key).or_default().push(stamp);
        }
        // Marks of several chunks may share one now: oldest first in each.
        for list in self.chunks.values_mut() {
            list.sort_unstable_by_key(|s| s.seq);
        }
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.sync(ctx);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.sync(ctx);
        self.advance(dt);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        if self.count == 0 {
            return;
        }
        let cam = ctx.camera();
        let v = ctx.viewport();
        let a = cam.screen_to_world(Vec2::new(v.x, v.y));
        let b = cam.screen_to_world(Vec2::new(v.x + v.w, v.y + v.h));
        // A mark may stick out of its chunk: look one chunk further.
        let pad = self.chunk_size.max(16.0);
        let view = Rect::new(
            a.x - pad,
            a.y - pad,
            b.x - a.x + pad * 2.0,
            b.y - a.y + pad * 2.0,
        );
        let r = ctx.render();
        let back = r.transform().inverse();
        r.push_transform(back);
        for s in self.stamps_in(view) {
            let k = self.strength(s);
            if k <= 0.0 {
                continue;
            }
            let mut tint = self.color;
            tint.a *= k;
            let picture = self.picture(s.picture);
            let size = picture.map_or(self.size, |(_, size)| size) * s.scale.abs();
            let turned = s.rotation != 0.0;
            let dst = if turned {
                r.push_transform(Affine2::from_angle_translation(s.rotation, s.pos));
                Rect::new(-size.x / 2.0, -size.y / 2.0, size.x, size.y)
            } else {
                // Whole pixels, so an unturned mark is crisp.
                let c = (s.pos - size / 2.0).round();
                Rect::new(c.x, c.y, size.x, size.y)
            };
            match picture {
                Some((id, full)) => {
                    let mut src = Rect::new(0.0, 0.0, full.x, full.y);
                    if s.scale.x < 0.0 {
                        src.x += src.w;
                        src.w = -src.w;
                    }
                    if s.scale.y < 0.0 {
                        src.y += src.h;
                        src.h = -src.h;
                    }
                    r.draw_sprite(id, dst, Some(src), tint);
                }
                None => r.draw_rect(dst, tint),
            }
            if turned {
                r.pop_transform();
            }
        }
        r.pop_transform();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_are_kept_in_chunks_and_capped_oldest_first() {
        let mut d = Decals2D::new();
        d.max_stamps = 3;
        for i in 0..5 {
            assert!(d.stamp("", Vec2::new(i as f32 * 300.0, 0.0), 0.0));
        }
        assert_eq!(d.len(), 3);
        let xs: Vec<f32> = d
            .stamps_in(Rect::new(-1e6, -1e6, 2e6, 2e6))
            .map(|s| s.pos.x)
            .collect();
        assert_eq!(xs, vec![600.0, 900.0, 1200.0]);
        assert_eq!(d.chunk_count(), 3);
    }

    #[test]
    fn a_dropped_chunk_forgets_its_marks() {
        let mut d = Decals2D::new();
        d.stamp("", Vec2::new(10.0, 10.0), 0.0);
        d.stamp("", Vec2::new(20.0, 10.0), 0.0);
        d.stamp("", Vec2::new(1000.0, 10.0), 0.0);
        d.clear_rect(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(d.len(), 1);
        assert_eq!(d.stamps_in(Rect::new(0.0, 0.0, 100.0, 100.0)).count(), 0);
    }

    #[test]
    fn marks_fade_at_the_fade_rate_and_keep_without_it() {
        let mut d = Decals2D::new();
        d.fade_seconds = 2.0;
        d.stamp("", Vec2::ZERO, 0.0);
        d.advance(1.0);
        let s = *d
            .stamps_in(Rect::new(-10.0, -10.0, 20.0, 20.0))
            .next()
            .unwrap();
        assert!((d.strength(&s) - 0.5).abs() < 1e-6);
        d.fade_rate = 0.0;
        d.advance(10.0);
        assert_eq!(d.len(), 1, "no fading while the rate is 0");
        d.fade_rate = 1.0;
        d.advance(1.5);
        assert!(d.is_empty());
    }

    #[test]
    fn a_stamp_keeps_its_scale() {
        let mut d = Decals2D::new();
        d.stamp("", Vec2::ZERO, 0.0);
        d.stamp_scaled("", Vec2::ONE, 0.0, Vec2::new(0.125, -2.0));
        let scales: Vec<Vec2> = d
            .stamps_in(Rect::new(-10.0, -10.0, 20.0, 20.0))
            .map(|s| s.scale)
            .collect();
        assert_eq!(scales, vec![Vec2::ONE, Vec2::new(0.125, -2.0)]);
    }

    #[test]
    fn a_layer_stamps_with_a_few_pictures() {
        let mut d = Decals2D::new();
        for i in 0..MAX_DECAL_PICTURES {
            assert!(d.stamp(&format!("art/{i}.png"), Vec2::ZERO, 0.0));
        }
        assert!(d.stamp("art/0.png", Vec2::ZERO, 0.0), "one it has");
        assert!(!d.stamp("art/new.png", Vec2::ZERO, 0.0));
    }
}
