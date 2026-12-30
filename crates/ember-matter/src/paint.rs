//! Cells to RGBA, only where something changed.

use crate::mats::*;
use crate::world::*;

/// What one more upload costs, in pixels of a larger one. A phone's browser
/// spent about 20 microseconds a call, whatever its size (ADR-153).
const CALL: usize = 12_000;

/// Merges rectangles while one larger upload is cheaper than two.
pub fn merge(rects: &mut Vec<Rect>) {
    let area = |r: &Rect| (r.x1 - r.x0 + 1) as usize * (r.y1 - r.y0 + 1) as usize;
    let both = |a: &Rect, b: &Rect| Rect {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    };
    // They come row by row: neighbours first, so one pass forward and one
    // back joins what lies together.
    for _ in 0..2 {
        let mut out: Vec<Rect> = Vec::with_capacity(rects.len());
        for r in rects.drain(..).rev() {
            match out
                .iter_mut()
                .find(|o| area(&both(o, &r)) <= area(o) + area(&r) + CALL)
            {
                Some(o) => *o = both(o, &r),
                None => out.push(r),
            }
        }
        *rects = out;
    }
}

const fn rgb(v: u32) -> u32 {
    0xff00_0000 | (v & 0xff) << 16 | (v & 0xff00) | (v >> 16)
}
/// Three shades a material: its lit top pixel, its body, its other body.
const SHADES: [[u32; 3]; COUNT] = [
    [0; 3],
    [rgb(0x6d6480) & 0x90ff_ffff; 3],
    [rgb(0xcfc6da) & 0x90ff_ffff; 3],
    [rgb(0xfff1c9), rgb(0xffb347), rgb(0xe5541f)],
    [rgb(0x4e3b31), rgb(0x3a2927), rgb(0x2a1d20)],
    [rgb(0x838296), rgb(0x585a66), rgb(0x3d3f4b)],
    [rgb(0x8a5a3a), rgb(0x6b4330), rgb(0x54382f)],
    [rgb(0x2a2227), rgb(0x1b1517), rgb(0x120d10)],
    [rgb(0xffd27a), rgb(0xee7630), rgb(0xb3261a)],
    [0; 3],
    [rgb(0xa59f9b), rgb(0xa59f9b), rgb(0x8c8683)],
    [rgb(0xf3f6fa), rgb(0xccdae9), rgb(0xa6bad3)],
    [rgb(0xccdae9), rgb(0xa6bad3), rgb(0x7f93b2)],
    [rgb(0xb9e3e6), rgb(0x2b6f80), rgb(0x4d92a3)],
    [rgb(0x5fa7b5), rgb(0x174552), rgb(0x1f5668)],
];
/// The alpha of snow and ice: under the sky, and below. So a shader can tint
/// them by the hour with no pixel sent again. (Nothing else has these two.)
pub const SNOW_LIT: u8 = 254;
pub const SNOW_BODY: u8 = 253;
const WET: u32 = rgb(0x8fa9b8);
const FROST: u32 = rgb(0xeef4fb);
const DAMP: u32 = rgb(0x1a1216);

pub(crate) fn mix(a: u32, b: u32, t: u32) -> u32 {
    let f = |s: u32| ((a >> s & 255) * (256 - t) + (b >> s & 255) * t) >> 8;
    0xff00_0000 | f(16) << 16 | f(8) << 8 | f(0)
}

impl World {
    /// Draws the changed rectangles into `out` (w x h, turned by
    /// [`seam`](Self::seam)) and lists them. The number of pixels drawn.
    pub fn draw(&mut self, out: &mut [u32], rects: &mut Vec<Rect>) -> u32 {
        rects.clear();
        let corner = self.corner();
        let mut n = 0;
        for i in 0..self.paint.len() {
            let r = std::mem::replace(&mut self.paint[i], Rect::EMPTY);
            if r.is_empty() {
                continue;
            }
            let on = self.on_picture(r);
            rects.push(on);
            for y in r.y0 as usize..=r.y1 as usize {
                let row = (on.y0 as usize + y - r.y0 as usize) * self.w + on.x0 as usize;
                for x in r.x0 as usize..=r.x1 as usize {
                    out[row + x - r.x0 as usize] = self.colour(x, y, corner);
                }
            }
            n += (r.x1 - r.x0 + 1) as u32 * (r.y1 - r.y0 + 1) as u32;
        }
        n
    }

    #[inline(always)]
    fn colour(&self, x: usize, y: usize, corner: [i32; 2]) -> u32 {
        let p = y * self.w + x;
        let c = self.cells[p];
        // The frame of stone round the world is not to be seen.
        if c.mat == AIR || c.mat == BODY || !self.inside(x as i32, y as i32) {
            return 0;
        }
        // By its place in the world, so a window that moves changes nothing.
        let (wx, wy) = ((x as i32 + corner[0]) as u32, (y as i32 + corner[1]) as u32);
        let speck = (wx.wrapping_mul(73_856_093) ^ wy.wrapping_mul(19_349_663)) >> 7;
        let s = &SHADES[c.mat as usize];
        if c.mat == FIRE {
            return s[if c.life > 180 {
                0
            } else if c.life > 90 {
                1
            } else {
                2
            }];
        }
        if c.mat == EMBER {
            return s[if (speck + self.tick / 16).is_multiple_of(7) {
                0
            } else if !(speck + self.tick / 8).is_multiple_of(3) {
                1
            } else {
                2
            }];
        }
        let lit = y > 0 && open(self.cells[p - self.w].mat);
        if c.mat == SOIL {
            return crate::ground::soil_colour(&c, wx as i32, wy as i32, lit);
        }
        let v = if lit {
            s[0]
        } else if speck.is_multiple_of(7) {
            s[2]
        } else {
            s[1]
        };
        let own = (c.mat == WOOD).then(|| self.wood_colour(&c)).flatten();
        let v = own.unwrap_or(v);
        let v = match c.mat {
            SNOW | PACKED if c.h > 0.0 => mix(v, WET, ((c.h * 1.5) as u32).min(255)),
            // Frost shows on the skin only; water darkens wood and soil.
            WOOD | STONE if c.life > 0 && lit => mix(v, FROST, 96 + c.life as u32 / 2),
            // (its own colours are those of what was laid, wet as it was)
            WOOD if c.amount() > 0 && own.is_none() => {
                mix(v, DAMP, (c.amount() as u32 / 4).min(120))
            }
            _ => v,
        };
        if matches!(c.mat, SNOW | PACKED | ICE) {
            let alpha = if lit { SNOW_LIT } else { SNOW_BODY };
            return v & 0x00ff_ffff | (alpha as u32) << 24;
        }
        v
    }
}
