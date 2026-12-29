//! World seeds, named random streams, a coordinate hash and a small PCG
//! generator (v0.5 G1, ADR-121).
//!
//! Everything here is integer arithmetic, so the same seed gives the same
//! numbers on every machine, native or web.

/// The SplitMix64 finalizer: a fast, well-mixed 64-bit hash of one word.
///
/// From Steele, Lea and Flood, *Fast splittable pseudorandom number
/// generators* (2014); the same constants as Java's `SplittableRandom`.
#[inline]
pub const fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// FNV-1a, 64-bit: a stable hash of a name (`"trees"`) or a typed seed.
pub const fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
        i += 1;
    }
    h
}

/// Mixes `key` with one integer coordinate.
#[inline]
pub const fn mix(key: u64, a: i64) -> u64 {
    splitmix64(key ^ (a as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
}

/// Mixes `key` with two integer coordinates (`x` then `y`).
#[inline]
pub const fn mix2(key: u64, a: i64, b: i64) -> u64 {
    mix(mix(key, a), b)
}

/// Mixes `key` with three integer coordinates.
#[inline]
pub const fn mix3(key: u64, a: i64, b: i64, c: i64) -> u64 {
    mix(mix2(key, a, b), c)
}

/// The top 53 bits of `h` as a number in `[0, 1)`.
#[inline]
pub fn unit(h: u64) -> f64 {
    (h >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

/// The symbols of a seed code: Crockford's base 32 (no I, L, O or U).
const CODE: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The value of one code symbol, read leniently (lower case, `O` for 0,
/// `I` and `L` for 1), or `None`.
fn code_value(c: u8) -> Option<u32> {
    let c = c.to_ascii_uppercase();
    let c = match c {
        b'O' => b'0',
        b'I' | b'L' => b'1',
        c => c,
    };
    CODE.iter().position(|&s| s == c).map(|p| p as u32)
}

/// A world's seed: one number that remakes the whole world.
///
/// It is 32 bits, so it fits a Luau number exactly and its code is short
/// (`"3F7K-Q2M"`, seven symbols). Everything random in a world is drawn
/// from a named [`Stream`] of it (`seed.stream("trees")`), so adding a new
/// stream later never changes what an old one gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WorldSeed(pub u32);

impl WorldSeed {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// The seed as a number.
    pub const fn value(self) -> u32 {
        self.0
    }

    /// A seed from what a player typed: a seed code (`"3F7K-Q2M"`, any
    /// case, dashes and spaces skipped), a whole number (`"12345"`), or
    /// any other text, hashed (`"snowy pines"`). The same text always
    /// gives the same seed.
    pub fn from_text(text: &str) -> Self {
        let trimmed = text.trim();
        if let Some(seed) = Self::from_code(trimmed) {
            return seed;
        }
        if let Ok(n) = trimmed.parse::<u32>() {
            return Self(n);
        }
        let h = fnv1a64(trimmed.as_bytes());
        Self((h ^ (h >> 32)) as u32)
    }

    /// The seed of a code made by [`code`](Self::code), or `None` when
    /// `code` is not exactly seven code symbols (dashes and spaces
    /// skipped).
    pub fn from_code(code: &str) -> Option<Self> {
        let symbols: Vec<u8> = code.bytes().filter(|b| *b != b'-' && *b != b' ').collect();
        if symbols.len() != 7 {
            return None;
        }
        let mut v: u64 = 0;
        for s in symbols {
            v = (v << 5) | u64::from(code_value(s)?);
        }
        // 7 × 5 = 35 bits: the top 3 must be clear.
        u32::try_from(v).ok().map(Self)
    }

    /// The seed as a short code to show and share: seven symbols in two
    /// groups, `"3F7K-Q2M"`. [`from_text`](Self::from_text) reads it back.
    pub fn code(self) -> String {
        let mut out = String::with_capacity(8);
        for i in (0..7).rev() {
            let s = (u64::from(self.0) >> (i * 5)) & 31;
            out.push(CODE[s as usize] as char);
            if i == 3 {
                out.push('-');
            }
        }
        out
    }

    /// The stream named `name`: the random numbers of one part of the
    /// world (`"terrain"`, `"trees"`, `"rocks"`).
    pub fn stream(self, name: &str) -> Stream {
        Stream::root(self).child(name)
    }
}

/// A named, independent source of random numbers drawn from a
/// [`WorldSeed`]. It is a key, not a position: asking it about the same
/// coordinates always gives the same answer, in any order, so a chunk of
/// the world can be made alone, from `(seed, chunk coordinates)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stream {
    key: u64,
}

impl Stream {
    /// The seed's own stream, the root of every named one.
    pub fn root(seed: WorldSeed) -> Self {
        Self {
            key: splitmix64(u64::from(seed.0) ^ 0x456D_6265_7247_3121),
        }
    }

    /// A stream from a raw key (what [`key`](Self::key) gave).
    pub const fn from_key(key: u64) -> Self {
        Self { key }
    }

    /// The stream's key: save it, or hand it to a noise or a scatter.
    pub const fn key(self) -> u64 {
        self.key
    }

    /// A stream inside this one: `seed.stream("trees").child("birch")`.
    pub fn child(self, name: &str) -> Self {
        Self {
            key: splitmix64(self.key ^ fnv1a64(name.as_bytes())),
        }
    }

    /// A stream inside this one, by number (an octave, a layer).
    pub fn index(self, i: i64) -> Self {
        Self {
            key: mix(self.key, i),
        }
    }

    /// A hash of one integer coordinate.
    pub fn hash(self, x: i64) -> u64 {
        mix(self.key, x)
    }

    /// A hash of two integer coordinates (a chunk, a cell).
    pub fn hash2(self, x: i64, y: i64) -> u64 {
        mix2(self.key, x, y)
    }

    /// A number in `[0, 1)` for one integer coordinate.
    pub fn unit(self, x: i64) -> f64 {
        unit(self.hash(x))
    }

    /// A number in `[0, 1)` for two integer coordinates.
    pub fn unit2(self, x: i64, y: i64) -> f64 {
        unit(self.hash2(x, y))
    }

    /// A generator for drawing many numbers in a row from this stream.
    pub fn rng(self) -> Pcg32 {
        Pcg32::new(self.key, 0)
    }

    /// A generator of its own for one integer coordinate (a column).
    pub fn rng_at(self, x: i64) -> Pcg32 {
        Pcg32::new(self.hash(x), 0)
    }

    /// A generator of its own for two integer coordinates (a chunk).
    pub fn rng_at2(self, x: i64, y: i64) -> Pcg32 {
        Pcg32::new(self.hash2(x, y), 0)
    }
}

/// PCG-XSH-RR 64/32 (O'Neill, 2014): a small, fast, well-tested generator
/// of 32-bit numbers. Deterministic; not for anything secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

impl Pcg32 {
    const MUL: u64 = 6_364_136_223_846_793_005;

    /// A generator from a seed and a sequence number (two generators with
    /// the same seed and other sequences give unrelated numbers).
    pub fn new(seed: u64, sequence: u64) -> Self {
        let mut g = Self {
            state: 0,
            inc: (sequence << 1) | 1,
        };
        g.next_u32();
        g.state = g.state.wrapping_add(seed);
        g.next_u32();
        g
    }

    /// The next 32-bit number.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(Self::MUL).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    /// A number in `[0, 1)` with 53 random bits.
    pub fn next_f64(&mut self) -> f64 {
        let hi = u64::from(self.next_u32());
        let lo = u64::from(self.next_u32());
        unit((hi << 32) | lo)
    }

    /// A number in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    /// A number in `[min, max)`.
    pub fn range(&mut self, min: f64, max: f64) -> f64 {
        min + self.next_f64() * (max - min)
    }

    /// A whole number in `[min, max]` (both ends included).
    pub fn range_int(&mut self, min: i64, max: i64) -> i64 {
        if max <= min {
            return min;
        }
        // From one end of `i64` to the other there are 2^64 numbers.
        let span = u128::from(max.wrapping_sub(min) as u64) + 1;
        // Lemire's multiply-shift: no modulo bias worth the name.
        let x = (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32());
        min.wrapping_add(((u128::from(x) * span) >> 64) as i64)
    }

    /// `true` with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        self.next_f64() < p
    }

    /// An index drawn by weight (`[3.0, 1.0]` picks 0 three times as often
    /// as 1), or `None` when no weight is above 0.
    pub fn pick_weighted(&mut self, weights: &[f64]) -> Option<usize> {
        pick_weighted(weights, self.next_f64())
    }
}

/// The index `u` (in `[0, 1)`) falls on, each weight taking its share;
/// `None` when no weight is above 0.
pub fn pick_weighted(weights: &[f64], u: f64) -> Option<usize> {
    let total: f64 = weights.iter().filter(|w| **w > 0.0).sum();
    if total <= 0.0 {
        return None;
    }
    let mut at = u * total;
    let mut last = None;
    for (i, w) in weights.iter().enumerate() {
        if *w <= 0.0 {
            continue;
        }
        last = Some(i);
        if at < *w {
            return Some(i);
        }
        at -= *w;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values_never_change() {
        // Golden numbers: a change here changes every generated world.
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(fnv1a64(b""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xAF63_DC4C_8601_EC8C);
        // PCG32's reference output for seed 42, sequence 54.
        let mut g = Pcg32::new(42, 54);
        let first: Vec<u32> = (0..6).map(|_| g.next_u32()).collect();
        assert_eq!(
            first,
            [
                0xA15C_02B7,
                0x7B47_F409,
                0xBA1D_3330,
                0x83D2_F293,
                0xBFA4_784B,
                0xCBED_606E
            ]
        );
    }

    #[test]
    fn streams_are_independent_and_stable() {
        let seed = WorldSeed(7);
        let trees = seed.stream("trees");
        assert_eq!(trees, WorldSeed(7).stream("trees"));
        assert_ne!(trees, seed.stream("rocks"));
        assert_ne!(trees, WorldSeed(8).stream("trees"));
        assert_ne!(trees.hash2(1, 2), trees.hash2(2, 1));
        assert_eq!(trees.child("birch"), seed.stream("trees").child("birch"));
        let u = trees.unit(5);
        assert!((0.0..1.0).contains(&u));
    }

    #[test]
    fn codes_round_trip() {
        for s in [0, 1, 31, 32, 12345, 0xDEAD_BEEF, u32::MAX] {
            let code = WorldSeed(s).code();
            assert_eq!(code.len(), 8, "{code}");
            assert_eq!(WorldSeed::from_text(&code), WorldSeed(s), "{code}");
            assert_eq!(
                WorldSeed::from_text(&code.to_lowercase()),
                WorldSeed(s),
                "{code}"
            );
        }
        assert_eq!(WorldSeed(0).code(), "0000-000");
        // Ambiguous letters read as digits.
        assert_eq!(WorldSeed::from_code("OOOO-OOI"), Some(WorldSeed(1)));
        // Too big for 32 bits.
        assert_eq!(WorldSeed::from_code("ZZZZ-ZZZ"), None);
    }

    #[test]
    fn typed_seeds_are_stable() {
        assert_eq!(WorldSeed::from_text("12345"), WorldSeed(12345));
        assert_eq!(WorldSeed::from_text(" 42 "), WorldSeed(42));
        let a = WorldSeed::from_text("snowy pines");
        assert_eq!(a, WorldSeed::from_text("snowy pines"));
        assert_ne!(a, WorldSeed::from_text("snowy pine"));
    }

    #[test]
    fn pcg_ranges() {
        let mut g = WorldSeed(3).stream("x").rng();
        for _ in 0..1000 {
            let v = g.range_int(-2, 2);
            assert!((-2..=2).contains(&v));
            let f = g.range(5.0, 6.0);
            assert!((5.0..6.0).contains(&f));
            assert!((0.0..1.0).contains(&g.next_f32()));
        }
        assert_eq!(g.range_int(4, 4), 4);
        // The widest range there is, and one wider than an `i64`.
        let widest: Vec<i64> = (0..8).map(|_| g.range_int(i64::MIN, i64::MAX)).collect();
        assert!(widest.windows(2).all(|w| w[0] != w[1]), "{widest:?}");
        assert!(g.range_int(-2, i64::MAX) >= -2);
        assert_eq!(pick_weighted(&[0.0, 0.0], 0.5), None);
        assert_eq!(pick_weighted(&[1.0, 3.0], 0.1), Some(0));
        assert_eq!(pick_weighted(&[1.0, 3.0], 0.5), Some(1));
        assert_eq!(pick_weighted(&[0.0, 2.0, 0.0], 0.99), Some(1));
    }
}
