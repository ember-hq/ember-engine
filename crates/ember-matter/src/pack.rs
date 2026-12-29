//! A block of cells as few bytes: for blocks away from the window, and for
//! saves.
//!
//! An adaptive range coder (as in LZMA: whole numbers only, so the same bytes
//! on every machine) writes each cell as "like the one on its left", "like the
//! one above", or in full. Water is kept to the last unit. Heat is kept in
//! steps of half a degree ([`PER_DEGREE`]), never across freezing or melting,
//! nor from thawed soil to frozen; the heat of air is not kept at all.
//!
//! Materials are written by their [`saved_code`], not by their numbers in
//! memory.

use crate::ground::{WARM, latent, thawed};
use crate::mats::*;
use crate::world::{BLOCK, Cell, MELT};

pub(crate) const CELLS: usize = BLOCK * BLOCK;
/// Steps of heat kept for each degree.
const PER_DEGREE: f32 = 2.0;
const MELTED: i32 = (MELT * PER_DEGREE) as i32;

const TOP: u32 = 1 << 24;
/// A chance of 12 bits, as LZMA's of 11.
const HALF: u16 = 1 << 11;
const LEARN: u32 = 4;

/// Reads or writes one bit whose chance is learnt: the same walk over the
/// cells does both.
trait Coder {
    fn bit(&mut self, chance: &mut u16, bit: bool) -> bool;
    fn plain(&mut self, bit: bool) -> bool;
}

struct Writer {
    low: u64,
    range: u32,
    held: u8,
    waiting: u32,
    out: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self {
            low: 0,
            range: u32::MAX,
            held: 0,
            waiting: 0,
            out: Vec::new(),
        }
    }
    fn shift(&mut self) {
        let carry = (self.low >> 32) as u8;
        if self.low < 0xff00_0000 || carry != 0 {
            self.out.push(self.held.wrapping_add(carry));
            for _ in 0..self.waiting {
                self.out.push(0xffu8.wrapping_add(carry));
            }
            self.waiting = 0;
            self.held = (self.low >> 24) as u8;
        } else {
            self.waiting += 1;
        }
        self.low = (self.low & 0x00ff_ffff) << 8;
    }
    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift();
        }
        // The first byte is always 0, and a reader takes missing ones as 0.
        self.out.remove(0);
        while self.out.last() == Some(&0) {
            self.out.pop();
        }
        self.out
    }
}

impl Coder for Writer {
    #[inline(always)]
    fn bit(&mut self, chance: &mut u16, bit: bool) -> bool {
        let bound = (self.range >> 12) * *chance as u32;
        if bit {
            self.low += bound as u64;
            self.range -= bound;
            *chance -= *chance >> LEARN;
        } else {
            self.range = bound;
            *chance += (4096 - *chance) >> LEARN;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.shift();
        }
        bit
    }
    fn plain(&mut self, bit: bool) -> bool {
        self.range >>= 1;
        if bit {
            self.low += self.range as u64;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.shift();
        }
        bit
    }
}

struct Reader<'a> {
    code: u32,
    range: u32,
    bytes: std::slice::Iter<'a, u8>,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let mut r = Self {
            code: 0,
            range: u32::MAX,
            bytes: bytes.iter(),
        };
        for _ in 0..4 {
            r.next();
        }
        r
    }
    fn next(&mut self) {
        self.code = self.code << 8 | self.bytes.next().copied().unwrap_or(0) as u32;
    }
}

impl Coder for Reader<'_> {
    #[inline(always)]
    fn bit(&mut self, chance: &mut u16, _: bool) -> bool {
        let bound = (self.range >> 12) * *chance as u32;
        let bit = self.code >= bound;
        if bit {
            self.code -= bound;
            self.range -= bound;
            *chance -= *chance >> LEARN;
        } else {
            self.range = bound;
            *chance += (4096 - *chance) >> LEARN;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.next();
        }
        bit
    }
    fn plain(&mut self, _: bool) -> bool {
        self.range >>= 1;
        let bit = self.code >= self.range;
        if bit {
            self.code -= self.range;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.next();
        }
        bit
    }
}

/// A whole number, small ones short: how many bits it has, then the bits,
/// the first two of them learnt.
struct Number {
    size: [u16; 18],
    lead: [[u16; 3]; 18],
}

impl Number {
    const NEW: Number = Number {
        size: [HALF; 18],
        lead: [[HALF; 3]; 18],
    };
    fn code(&mut self, c: &mut impl Coder, value: u32) -> u32 {
        // One more, so that 0 has a first bit too.
        let value = value + 1;
        let bits = value.ilog2() as usize;
        let mut n = 0;
        while n < 17 && c.bit(&mut self.size[n], n < bits) {
            n += 1;
        }
        let mut out = 1u32;
        let mut seen = 0;
        for i in (0..n).rev() {
            let bit = value >> i & 1 == 1;
            let bit = if seen < 3 {
                let b = c.bit(&mut self.lead[n][seen], bit);
                seen = seen * 2 + 1 + b as usize;
                b
            } else {
                c.plain(bit)
            };
            out = out << 1 | bit as u32;
        }
        out - 1
    }
}

/// The most materials a save can tell apart, and the bits they take.
const CODES: usize = 1 << CODE_BITS;
const CODE_BITS: usize = 5;
/// The material of each code ([`from_saved_code`]); air where there is none.
const MADE: [u8; CODES] = {
    let mut made = [AIR; CODES];
    let mut m = COUNT as u8;
    while m > 0 {
        m -= 1;
        // Air's own number is the lowest of those saved as air.
        made[saved_code(m) as usize] = m;
    }
    made
};

/// A cell with its heat in steps.
#[derive(Clone, Copy, PartialEq)]
struct Coded {
    /// The code of its material, 0 for air.
    code: u8,
    life: u8,
    mass: u16,
    heat: i32,
}

/// What the material of a code is like.
fn made_of(code: u8) -> &'static Mat {
    &MATS[MADE[code as usize] as usize]
}

const NOTHING: Coded = Coded {
    code: 0,
    life: 0,
    mass: 0,
    heat: 0,
};

fn heat_in(c: &Cell) -> i32 {
    if saved_code(c.mat) == 0 {
        return 0;
    }
    let near = |h: f32| (h * PER_DEGREE + 0.5) as i32;
    if c.mat == SOIL && c.h >= 0.0 {
        // On the side of thawed it is on: `life` says which, too.
        let q = near(c.h).max((c.h > 0.0) as i32);
        let as_it_is = |q: &i32| {
            let h = *q as f32 / PER_DEGREE;
            thawed(&Cell { h, ..*c }) == thawed(c)
        };
        return [q, q + 1, q - 1].into_iter().find(as_it_is).unwrap_or(q);
    }
    if c.h < 0.0 {
        return (-near(-c.h)).min(-1);
    }
    let q = near(c.h).max((c.h > 0.0) as i32);
    if !MATS[c.mat as usize].h2o {
        q
    } else if c.h < MELT {
        q.min(MELTED - 1)
    } else {
        q.max(MELTED)
    }
}

/// `life` as it is written, or back: that thawed soil is marked so goes
/// without saying, only soil marked otherwise is written as such.
fn life_of(c: &Cell, heat: i32) -> u8 {
    let h = heat as f32 / PER_DEGREE;
    let warm = c.mat == SOIL && thawed(&Cell { h, ..*c });
    c.life ^ if warm { WARM } else { 0 }
}

/// The heat a cell comes back with.
fn kept_heat(c: &Cell, air: f32) -> f32 {
    if c.mat == AIR {
        air
    } else {
        heat_in(c) as f32 / PER_DEGREE
    }
}

/// The heat `like` would have, as warm as `c` is: soil that thawed and water
/// that melted hold more at the same temperature. `None` for air, or when it
/// cannot be told.
fn heat_like(c: Coded, like: Coded) -> Option<i32> {
    if c.code == 0 {
        return None;
    }
    if (c.code, c.mass) == (like.code, like.mass) {
        return Some(c.heat);
    }
    // What it holds at 0 degrees.
    let held = |c: Coded| match MADE[c.code as usize] {
        SOIL => (latent(c.mass) * PER_DEGREE) as i32,
        _ if made_of(c.code).h2o => MELTED,
        _ => 0,
    };
    let degrees = c.heat.min((c.heat - held(c)).max(0));
    if made_of(c.code).h2o != made_of(like.code).h2o && degrees > 0 {
        return None;
    }
    Some(if degrees > 0 {
        degrees + held(like)
    } else {
        degrees
    })
}

struct Model {
    row: [u16; 2],
    left: [u16; 16],
    above: [u16; 16],
    same_mat: [u16; 3],
    code: [[u16; CODES]; CODES],
    life: [Number; 2],
    same_mass: [[u16; 3]; CODES],
    mass: [Number; CODES],
    level: [u16; 45],
    up: [u16; 5],
    heat: [Number; 2],
}

impl Model {
    fn new() -> Self {
        Self {
            row: [HALF; 2],
            left: [HALF; 16],
            above: [HALF; 16],
            same_mat: [HALF; 3],
            code: [[HALF; CODES]; CODES],
            life: [Number::NEW; 2],
            same_mass: [[HALF; 3]; CODES],
            mass: [Number::NEW; CODES],
            level: [HALF; 45],
            up: [HALF; 5],
            heat: [Number::NEW; 2],
        }
    }

    /// Everything but its heat.
    fn matter(&mut self, c: &mut impl Coder, v: Coded, left: Coded, above: Coded) -> Coded {
        let mut out = NOTHING;
        // Its material: the left one's, the one above's, or another.
        out.code = if c.bit(&mut self.same_mat[0], v.code == left.code) {
            left.code
        } else if above.code != left.code && c.bit(&mut self.same_mat[1], v.code == above.code) {
            above.code
        } else {
            let tree = &mut self.code[left.code as usize];
            let mut n = 1;
            for i in (0..CODE_BITS).rev() {
                n = n * 2 + c.bit(&mut tree[n], v.code >> i & 1 == 1) as usize;
            }
            // Bytes from nowhere give no material there is not.
            let code = (n - CODES) as u8;
            if MADE[code as usize] == AIR { 0 } else { code }
        };
        if out.code == 0 {
            return out;
        }
        let m = out.code as usize;
        let same = &mut self.same_mass[m];
        out.mass = if left.code == out.code && c.bit(&mut same[0], v.mass == left.mass) {
            left.mass
        } else if above.code == out.code && c.bit(&mut same[1], v.mass == above.mass) {
            above.mass
        } else {
            self.mass[m].code(c, v.mass as u32).min(u16::MAX as u32) as u16
        };
        let gas = (made_of(out.code).moves == Move::Gas) as usize;
        out.life = self.life[gas].code(c, v.life as u32).min(255) as u8;
        out
    }

    /// Walks a block's cells: writes `cells`, or reads them back.
    fn walk(&mut self, c: &mut impl Coder, cells: &mut [Coded; CELLS]) {
        let mut before = [NOTHING; BLOCK];
        for row in cells.as_chunks_mut::<BLOCK>().0 {
            if c.bit(&mut self.row[0], *row == before) {
                *row = before;
                continue;
            }
            let mut left = NOTHING;
            // Whether the last cells were like their left, or above.
            let mut was = 0usize;
            let mut steady = 0usize;
            for x in 0..BLOCK {
                let (v, above) = (row[x], before[x]);
                let corner = if x > 0 { before[x - 1] } else { NOTHING };
                let bare = |c: Coded| Coded { heat: 0, ..c };
                let ctx = was & 3
                    | ((bare(left) == bare(above)) as usize) << 2
                    | ((bare(corner) == bare(above)) as usize) << 3;
                let mut out = if c.bit(&mut self.left[ctx], bare(v) == bare(left)) {
                    was = was << 1 | 1;
                    bare(left)
                } else {
                    was <<= 1;
                    if c.bit(&mut self.above[ctx], bare(v) == bare(above)) {
                        bare(above)
                    } else {
                        self.matter(c, bare(v), bare(left), bare(above))
                    }
                };
                if out.code != 0 {
                    // Its heat, from the cells beside it.
                    let [l, a, d] = [left, above, corner].map(|o| heat_like(o, out));
                    let mut lean = 2;
                    let guess = match (l, a, d) {
                        // Along the row, as the row above did; one step may
                        // be the rounding only, and is learnt.
                        (Some(l), Some(a), Some(d)) => {
                            lean = (a - l).clamp(-2, 2) + 2;
                            let step = (a - d).clamp(-4, 4);
                            if step.abs() > 1 { l + step } else { l }
                        }
                        (Some(l), ..) => l,
                        (_, Some(a), _) => a,
                        _ => 0,
                    };
                    let off = v.heat - guess;
                    let ctx = steady + 9 * lean as usize;
                    if c.bit(&mut self.level[ctx], off != 0) {
                        let up = c.bit(&mut self.up[lean as usize], off > 0);
                        let far = self.heat[(steady < 4) as usize]
                            .code(c, off.unsigned_abs().saturating_sub(1))
                            as i32
                            + 1;
                        out.heat = guess + if up { far } else { -far };
                        steady = steady * 3 % 9 + if far == 1 { 1 } else { 2 };
                    } else {
                        out.heat = guess;
                        steady = steady * 3 % 9;
                    }
                }
                row[x] = out;
                left = out;
            }
            before = *row;
        }
    }
}

/// The block's cells as bytes.
pub(crate) fn pack(cells: &[Cell; CELLS]) -> Vec<u8> {
    let mut coded = Box::new([NOTHING; CELLS]);
    for (o, c) in coded.iter_mut().zip(cells) {
        let code = saved_code(c.mat);
        *o = if code == 0 {
            NOTHING
        } else {
            let heat = heat_in(c);
            Coded {
                code,
                life: life_of(c, heat),
                mass: c.mass,
                heat,
            }
        };
    }
    let mut w = Writer::new();
    Model::new().walk(&mut w, &mut coded);
    w.finish()
}

/// The cells of [`pack`]'s bytes; `air` is how warm air is. Any bytes give
/// some block.
pub(crate) fn unpack(bytes: &[u8], air: f32) -> Box<[Cell; CELLS]> {
    let mut coded = Box::new([NOTHING; CELLS]);
    Model::new().walk(&mut Reader::new(bytes), &mut coded);
    let mut out = Box::new([Cell::default(); CELLS]);
    for (o, c) in out.iter_mut().zip(coded.iter()) {
        *o = Cell {
            mat: MADE[c.code as usize],
            life: c.life,
            mass: c.mass,
            h: c.heat as f32 / PER_DEGREE,
        };
        o.life = life_of(o, c.heat);
        o.h = kept_heat(o, air);
    }
    out
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Bytes as text that is safe in any save (base64url, no padding).
pub(crate) fn to_text(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for part in bytes.chunks(3) {
        let n = part
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..=part.len() {
            out.push(LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

pub(crate) fn from_text(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for part in text.trim().as_bytes().chunks(4) {
        let mut n = 0u32;
        for (i, b) in part.iter().enumerate() {
            let v = LETTERS.iter().position(|l| l == b)? as u32;
            n |= v << (18 - 6 * i);
        }
        out.extend(
            (0..part.len().checked_sub(1).filter(|n| *n > 0)?).map(|i| (n >> (16 - 8 * i)) as u8),
        );
    }
    Some(out)
}

/// A whole number in 7 bits a byte.
pub(crate) fn put_number(out: &mut Vec<u8>, mut n: u64) {
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

pub(crate) fn take_number(bytes: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        n |= ((first & 127) as u64) << shift;
        if first & 128 == 0 {
            return Some(n);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(f: impl Fn(usize, usize) -> Cell) -> Box<[Cell; CELLS]> {
        let mut out = Box::new([Cell::default(); CELLS]);
        for (i, c) in out.iter_mut().enumerate() {
            *c = f(i % BLOCK, i / BLOCK);
        }
        out
    }

    /// Any mix comes back: materials, life and water to the unit, heat to a
    /// quarter of a degree and never on the other side of 0 or of melting.
    #[test]
    fn a_block_comes_back() {
        let mut s = 77u32;
        let mut roll = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s >> 4
        };
        for wild in [1, 9, 200] {
            let mut cells = block(|_, y| Cell {
                mat: if y < 30 { SNOW } else { SOIL },
                life: 0,
                mass: 250,
                h: -8.0,
            });
            for c in cells.iter_mut() {
                if roll() % 200 < wild {
                    *c = Cell {
                        mat: from_saved_code(roll() as u8 % 14).unwrap(),
                        life: roll() as u8,
                        mass: roll() as u16,
                        h: (roll() % 90_000) as f32 / 100.0 - 60.0,
                    };
                    if roll() % 5 == 0 {
                        c.h = [0.0, 0.01, -0.01, MELT, MELT - 0.01][roll() as usize % 5];
                    }
                }
            }
            let bytes = pack(&cells);
            let back = unpack(&bytes, -3.0);
            for (a, b) in cells.iter().zip(back.iter()) {
                assert_eq!(a.mat, b.mat);
                if a.mat == AIR {
                    assert_eq!((b.life, b.mass, b.h), (0, 0, -3.0));
                    continue;
                }
                assert_eq!((a.life, a.mass), (b.life, b.mass));
                assert!((a.h - b.h).abs() <= 0.5, "{} {}", a.h, b.h);
                assert_eq!(a.h < 0.0, b.h < 0.0);
                assert_eq!(a.h > 0.0, b.h > 0.0);
                if a.mat >= SNOW {
                    assert_eq!(a.h < MELT, b.h < MELT);
                }
            }
            // Packing what came back changes nothing more.
            assert_eq!(pack(&back), bytes);
        }
    }

    /// Saves out in the world are made of these: never change one that is
    /// here, only add.
    #[test]
    fn the_codes_of_saves_never_change() {
        let name = |code| from_saved_code(code).map(|m| MATS[m as usize].name);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13].map(|c| name(c).unwrap()),
            [
                "air",
                "smoke",
                "steam",
                "fire",
                "soil",
                "stone",
                "wood",
                "char",
                "ember",
                "ash",
                "snow",
                "packed snow",
                "ice",
                "water",
            ]
        );
        // Every material has one of its own, but a body, which draws itself
        // again: where one is, a save has air.
        for m in 0..COUNT as u8 {
            assert_eq!(MADE[saved_code(m) as usize] == m, m != BODY);
        }
        let body = Cell {
            mat: BODY,
            life: 1,
            mass: 3,
            h: 9.0,
        };
        let back = unpack(&pack(&block(|_, _| body)), -3.0);
        let air = |c: &Cell| (c.mat, c.life, c.mass, c.h) == (AIR, 0, 0, -3.0);
        assert!(back.iter().all(air));

        // A block of an old save: a row of each, all with life, water and
        // heat of their own.
        let old = block(|x, y| match from_saved_code((y / 4) as u8) {
            Some(mat) if x > y => Cell {
                mat,
                life: (x / 8 * 3) as u8,
                mass: (y * 11) as u16,
                h: x as f32 / 2.0 - 9.0,
            },
            _ => Cell::default(),
        });
        let text = to_text(&pack(&old));
        assert_eq!(
            text,
            "8e5bqI_4T71_x4diueI7EAGP58XqxZxkwA5N75FitMozVQKzKjoaQIQXV2qYshrIoWN9wMviXuCw\
             RzyYb3tmNhhNWuudBmgEQ6ZqZbNalS5Hcjn6XXKzLMOxTBoKLnsI4YNYkdl24H-1Y6fDYg4uXAJO\
             RtFK9LeU3v9frd8DP9mr2aj2ZaknMKw_6_rdzfVPJ9aIC1f-ab-mKhSs8J_r-mvst91yqO_lPHRU\
             8171i6b6balcN5NsOo9spjRPKR90jfpO_SGC7Rfn7fgTYJPOFd-aMdHmFG_6rYYWrCRYrHAQorKG\
             PGggf1PgbGG4oUBvTcvtsVtAfCbQAPcjqCwXO4dW13zxlz15WkGxdWQJZN141pA5NetoOjDnwfI8\
             in0P6S6O74b7Z_sr6RYSEGUT2-oAup2AwA_wW420cf65NV0ZQDfMSJBghjd5Kbuq80GNLWeX6ss8\
             Yv8gbySnyEDtGksYnjmGKPwDWrbG4OqC7pwl6Gjvcwkd60UGjognSCHItLj2AOZYLscQ54xyGi7h\
             6E83xoIhXKQXoU1FqVOhneogkbhYyPLkC8Nn-vluDTDfSSONyYMzUZc"
        );
        for (a, b) in old
            .iter()
            .zip(unpack(&from_text(&text).unwrap(), 0.0).iter())
        {
            assert_eq!(a.mat, b.mat);
            let all = |c: &Cell| (c.life, c.mass, c.h);
            assert!(a.mat == AIR || all(a) == all(b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_block_of_one_thing_is_a_few_bytes() {
        let air = pack(&block(|_, _| Cell::default()));
        let soil = pack(&block(|_, _| Cell {
            mat: SOIL,
            life: 0,
            mass: 0,
            h: -8.0,
        }));
        assert!(
            air.len() < 6 && soil.len() < 24,
            "{} {}",
            air.len(),
            soil.len()
        );
    }

    #[test]
    fn broken_bytes_give_a_block_and_no_crash() {
        let mut s = 9u32;
        for n in 0..300 {
            let bytes: Vec<u8> = (0..n)
                .map(|_| {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (s >> 24) as u8
                })
                .collect();
            assert!(unpack(&bytes, 0.0).iter().all(|c| (c.mat as usize) < COUNT));
            assert_eq!(from_text(&to_text(&bytes)), Some(bytes));
        }
        assert_eq!(from_text("a$b"), None);
    }
}
