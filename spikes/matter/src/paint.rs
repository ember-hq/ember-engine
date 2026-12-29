//! Cells to RGBA, only where something changed.

use crate::mats::*;
use crate::world::*;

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
    [rgb(0xffd27a), rgb(0xee7630), rgb(0xb3261a)],
    [rgb(0xa59f9b), rgb(0xa59f9b), rgb(0x8c8683)],
    [rgb(0xf3f6fa), rgb(0xccdae9), rgb(0xa6bad3)],
    [rgb(0xccdae9), rgb(0xa6bad3), rgb(0x7f93b2)],
    [rgb(0xb9e3e6), rgb(0x2b6f80), rgb(0x4d92a3)],
    [rgb(0x5fa7b5), rgb(0x174552), rgb(0x1f5668)],
];
const WET: u32 = rgb(0x8fa9b8);

fn mix(a: u32, b: u32, t: u32) -> u32 {
    let f = |s: u32| ((a >> s & 255) * (256 - t) + (b >> s & 255) * t) >> 8;
    0xff00_0000 | f(16) << 16 | f(8) << 8 | f(0)
}

impl World {
    /// Draws the changed rectangles into `out` (w x h) and lists them. The
    /// number of pixels drawn.
    pub fn draw(&mut self, out: &mut [u32], rects: &mut Vec<Rect>) -> u32 {
        rects.clear();
        let mut n = 0;
        for i in 0..self.paint.len() {
            let r = std::mem::replace(&mut self.paint[i], Rect::EMPTY);
            if r.is_empty() {
                continue;
            }
            rects.push(r);
            for y in r.y0 as usize..=r.y1 as usize {
                for x in r.x0 as usize..=r.x1 as usize {
                    out[y * self.w + x] = self.colour(x, y);
                }
            }
            n += (r.x1 - r.x0 + 1) as u32 * (r.y1 - r.y0 + 1) as u32;
        }
        n
    }

    #[inline(always)]
    fn colour(&self, x: usize, y: usize) -> u32 {
        let p = y * self.w + x;
        let c = self.cells[p];
        if c.mat == AIR {
            return 0;
        }
        let speck = ((x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663)) >> 7;
        let s = &SHADES[c.mat as usize];
        if c.mat == FIRE {
            return s[if c.life > 180 { 0 } else if c.life > 90 { 1 } else { 2 }];
        }
        if c.mat == EMBER {
            return s[if (speck + self.tick / 16) % 7 == 0 { 0 } else if (speck + self.tick / 8) % 3 != 0 { 1 } else { 2 }];
        }
        let lit = y > 0 && open(self.cells[p - self.w].mat);
        let v = if lit { s[0] } else if speck % 7 == 0 { s[2] } else { s[1] };
        if c.mat == SNOW && c.h > 0.0 { mix(v, WET, (c.h * 1.2) as u32 & 255) } else { v }
    }
}
