//! Smooth noise in 1D and 2D: value and gradient (Perlin-style) noise,
//! fBm octaves, ridges and domain warp (v0.5 G1, ADR-121).
//!
//! Deterministic on every machine: the lattice is hashed with integers
//! ([`mix2`](super::mix2)), and the rest is `+`, `-`, `*`, `/` and
//! `floor` on `f64`, which IEEE 754 rounds the same everywhere (Rust never
//! fuses them into FMAs on its own). No `sin`, `exp` or `powf`, whose
//! results differ between math libraries.

use super::seed::{Stream, mix, mix2, unit};

/// Which smooth noise a [`Noise`] is built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoiseKind {
    /// Random heights at whole coordinates, smoothly joined: soft, blobby.
    Value,
    /// Random slopes at whole coordinates (Ken Perlin's gradient noise):
    /// fewer grid marks, the usual choice.
    #[default]
    Gradient,
}

impl NoiseKind {
    pub const NAMES: &'static [&'static str] = &["Value", "Gradient"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Value => "Value",
            Self::Gradient => "Gradient",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Value" => Some(Self::Value),
            "Gradient" | "Perlin" => Some(Self::Gradient),
            _ => None,
        }
    }
}

impl crate::VariantValue for NoiseKind {
    fn to_variant(&self) -> crate::Variant {
        crate::Variant::String(self.name().into())
    }
    fn from_variant(v: &crate::Variant) -> Option<Self> {
        Self::from_name(v.as_str()?)
    }
}

/// The settings of a [`Noise`]. All sizes are in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseParams {
    pub kind: NoiseKind,
    /// The size of the biggest bumps, in world units: 200 makes a hill
    /// about every 200 pixels. Above 0.
    pub scale: f64,
    /// How many layers of finer detail are added, 1 to 12.
    pub octaves: u32,
    /// How much finer each octave is than the one before (usually 2).
    pub lacunarity: f64,
    /// How much weaker each octave is than the one before (usually 0.5).
    pub gain: f64,
    /// Folds the noise into sharp crests: ridges, ravines, veins.
    pub ridged: bool,
    /// How far the noise is pushed around by another noise of the same
    /// scale, in world units: 0 is off, about `scale / 2` twists it.
    pub warp: f64,
    /// What the noise is multiplied by: the output spans
    /// `offset - amplitude ..= offset + amplitude`.
    pub amplitude: f64,
    /// What is added after `amplitude`.
    pub offset: f64,
}

impl Default for NoiseParams {
    fn default() -> Self {
        Self {
            kind: NoiseKind::Gradient,
            scale: 100.0,
            octaves: 3,
            lacunarity: 2.0,
            gain: 0.5,
            ridged: false,
            warp: 0.0,
            amplitude: 1.0,
            offset: 0.0,
        }
    }
}

impl NoiseParams {
    /// Settings with this kind and scale, the rest by default.
    pub fn new(kind: NoiseKind, scale: f64) -> Self {
        Self {
            kind,
            scale,
            ..Self::default()
        }
    }
}

/// The quintic fade, `6t⁵ − 15t⁴ + 10t³`: smooth to the second
/// derivative, so the joins between cells do not show.
#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A number in `[-1, 1)` from a hash.
#[inline]
fn signed(h: u64) -> f64 {
    unit(h) * 2.0 - 1.0
}

/// Eight unit directions, for 2D gradient noise.
const DIAG: f64 = std::f64::consts::FRAC_1_SQRT_2;
const GRADIENTS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (DIAG, DIAG),
    (-DIAG, DIAG),
    (DIAG, -DIAG),
    (-DIAG, -DIAG),
];

/// One octave of 1D noise at `x` (in lattice units), in about `[-1, 1]`.
pub fn base1(kind: NoiseKind, key: u64, x: f64) -> f64 {
    let x0 = x.floor();
    let i = x0 as i64;
    let i1 = i.wrapping_add(1);
    let t = x - x0;
    let u = fade(t);
    match kind {
        NoiseKind::Value => lerp(signed(mix(key, i)), signed(mix(key, i1)), u),
        NoiseKind::Gradient => {
            let g0 = signed(mix(key, i));
            let g1 = signed(mix(key, i1));
            // Slopes in [-1, 1] reach at most 0.5: double it.
            2.0 * lerp(g0 * t, g1 * (t - 1.0), u)
        }
    }
}

/// One octave of 2D noise at `(x, y)` (in lattice units), in about
/// `[-1, 1]`.
pub fn base2(kind: NoiseKind, key: u64, x: f64, y: f64) -> f64 {
    let x0 = x.floor();
    let y0 = y.floor();
    let (i, j) = (x0 as i64, y0 as i64);
    let (i1, j1) = (i.wrapping_add(1), j.wrapping_add(1));
    let (tx, ty) = (x - x0, y - y0);
    let (u, v) = (fade(tx), fade(ty));
    match kind {
        NoiseKind::Value => {
            let a = signed(mix2(key, i, j));
            let b = signed(mix2(key, i1, j));
            let c = signed(mix2(key, i, j1));
            let d = signed(mix2(key, i1, j1));
            lerp(lerp(a, b, u), lerp(c, d, u), v)
        }
        NoiseKind::Gradient => {
            let dot = |ci: i64, cj: i64, dx: f64, dy: f64| {
                let (gx, gy) = GRADIENTS[(mix2(key, ci, cj) >> 61) as usize];
                gx * dx + gy * dy
            };
            let a = dot(i, j, tx, ty);
            let b = dot(i1, j, tx - 1.0, ty);
            let c = dot(i, j1, tx, ty - 1.0);
            let d = dot(i1, j1, tx - 1.0, ty - 1.0);
            // Unit gradients reach at most √2 / 2: scale to about 1.
            std::f64::consts::SQRT_2 * lerp(lerp(a, b, u), lerp(c, d, u), v)
        }
    }
}

/// A deterministic smooth noise field: a [`Stream`]'s key and
/// [`NoiseParams`]. Cheap to copy; sampling allocates nothing.
///
/// ```
/// use ember_core::procgen::{Noise, NoiseParams, WorldSeed};
///
/// let hills = Noise::new(WorldSeed(42).stream("hills"), NoiseParams::default());
/// let y = hills.sample1(1234.5);
/// assert!((-1.0..=1.0).contains(&y));
/// assert_eq!(y, hills.sample1(1234.5));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    pub params: NoiseParams,
    key: u64,
}

impl Noise {
    pub fn new(stream: Stream, params: NoiseParams) -> Self {
        Self {
            params,
            key: stream.key(),
        }
    }

    /// The key of the stream it draws from.
    pub fn key(&self) -> u64 {
        self.key
    }

    fn warp_key(&self, axis: i64) -> u64 {
        mix(self.key ^ 0x5741_5250_5741_5250, axis)
    }

    /// fBm of one key at `x` world units: in `[-1, 1]`, before
    /// `amplitude` and `offset`.
    fn fbm1(&self, key: u64, x: f64) -> f64 {
        let p = &self.params;
        let mut freq = 1.0 / p.scale.max(1e-9);
        let (mut amp, mut sum, mut norm) = (1.0, 0.0, 0.0);
        for o in 0..p.octaves.clamp(1, 12) {
            let mut n = base1(p.kind, mix(key, i64::from(o) + 1), x * freq);
            if p.ridged {
                let r = 1.0 - n.abs();
                n = 2.0 * r * r - 1.0;
            }
            sum += n * amp;
            norm += amp;
            amp *= p.gain;
            freq *= p.lacunarity;
        }
        (sum / norm).clamp(-1.0, 1.0)
    }

    fn fbm2(&self, key: u64, x: f64, y: f64) -> f64 {
        let p = &self.params;
        let mut freq = 1.0 / p.scale.max(1e-9);
        let (mut amp, mut sum, mut norm) = (1.0, 0.0, 0.0);
        for o in 0..p.octaves.clamp(1, 12) {
            let mut n = base2(p.kind, mix(key, i64::from(o) + 1), x * freq, y * freq);
            if p.ridged {
                let r = 1.0 - n.abs();
                n = 2.0 * r * r - 1.0;
            }
            sum += n * amp;
            norm += amp;
            amp *= p.gain;
            freq *= p.lacunarity;
        }
        (sum / norm).clamp(-1.0, 1.0)
    }

    /// The raw noise at `x`, in `[-1, 1]` (no `amplitude` or `offset`).
    pub fn raw1(&self, x: f64) -> f64 {
        let x = if self.params.warp != 0.0 {
            x + self.params.warp * self.fbm1(self.warp_key(0), x)
        } else {
            x
        };
        self.fbm1(self.key, x)
    }

    /// The raw noise at `(x, y)`, in `[-1, 1]`.
    pub fn raw2(&self, x: f64, y: f64) -> f64 {
        let (x, y) = if self.params.warp != 0.0 {
            (
                x + self.params.warp * self.fbm2(self.warp_key(0), x, y),
                y + self.params.warp * self.fbm2(self.warp_key(1), x, y),
            )
        } else {
            (x, y)
        };
        self.fbm2(self.key, x, y)
    }

    /// The noise at `x` world units (a height along a side view):
    /// `offset + amplitude * raw`.
    pub fn sample1(&self, x: f64) -> f64 {
        self.params.offset + self.params.amplitude * self.raw1(x)
    }

    /// The noise at `(x, y)` world units: `offset + amplitude * raw`.
    pub fn sample2(&self, x: f64, y: f64) -> f64 {
        self.params.offset + self.params.amplitude * self.raw2(x, y)
    }

    /// Fills `out` with `sample1` at `x0`, `x0 + step`, `x0 + 2 step`… (a
    /// row of a chunk).
    pub fn fill1(&self, x0: f64, step: f64, out: &mut [f32]) {
        for (i, v) in out.iter_mut().enumerate() {
            *v = self.sample1(x0 + step * i as f64) as f32;
        }
    }

    /// Fills `out`, `width` values a row, with `sample2` on a grid from
    /// `(x0, y0)`, `step` apart (a chunk's cells, row by row).
    pub fn fill2(&self, x0: f64, y0: f64, step: f64, width: usize, out: &mut [f32]) {
        if width == 0 {
            return;
        }
        for (i, v) in out.iter_mut().enumerate() {
            let (cx, cy) = (i % width, i / width);
            *v = self.sample2(x0 + step * cx as f64, y0 + step * cy as f64) as f32;
        }
    }

    /// How steep `sample1` is at `x`: its rise per world unit, measured
    /// over `h` world units each side.
    pub fn slope1(&self, x: f64, h: f64) -> f64 {
        let h = h.max(1e-6);
        (self.sample1(x + h) - self.sample1(x - h)) / (2.0 * h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen::WorldSeed;

    fn noise(kind: NoiseKind) -> Noise {
        Noise::new(WorldSeed(1).stream("n"), NoiseParams::new(kind, 32.0))
    }

    #[test]
    fn noise_at_the_end_of_the_world_is_only_noise() {
        for kind in [NoiseKind::Value, NoiseKind::Gradient] {
            let n = Noise::new(WorldSeed(1).stream("t"), NoiseParams::new(kind, 10.0));
            for x in [f64::INFINITY, f64::NEG_INFINITY, 1e300] {
                let _ = (n.sample1(x), n.sample2(x, 0.0), n.sample2(0.0, x));
            }
        }
    }

    #[test]
    fn stays_in_range_and_is_smooth() {
        for kind in [NoiseKind::Value, NoiseKind::Gradient] {
            for ridged in [false, true] {
                for warp in [0.0, 16.0] {
                    let mut n = noise(kind);
                    n.params.ridged = ridged;
                    n.params.warp = warp;
                    n.params.octaves = 4;
                    let mut last = n.sample1(-500.0);
                    let mut x = -500.0;
                    while x < 500.0 {
                        let v = n.sample1(x);
                        assert!((-1.0..=1.0).contains(&v), "{kind:?} {v}");
                        // Small steps, small changes (a warp folds the
                        // ridges tighter).
                        let most = if warp > 0.0 { 0.7 } else { 0.4 };
                        assert!(
                            (v - last).abs() < most,
                            "{kind:?} r{ridged} w{warp} jump at {x}: {}",
                            (v - last).abs()
                        );
                        last = v;
                        let w = n.sample2(x, x * 0.37 + 11.0);
                        assert!((-1.0..=1.0).contains(&w));
                        x += 0.5;
                    }
                }
            }
        }
    }

    #[test]
    fn spans_most_of_its_range() {
        let n = Noise::new(
            WorldSeed(9).stream("n"),
            NoiseParams {
                octaves: 1,
                ..NoiseParams::new(NoiseKind::Gradient, 10.0)
            },
        );
        let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
        for i in 0..20_000 {
            let v = n.sample1(i as f64 * 0.37);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!(lo < -0.6 && hi > 0.6, "{lo} {hi}");
    }

    #[test]
    fn whole_coordinates_of_gradient_noise_are_zero() {
        let n = Noise::new(
            WorldSeed(2).stream("g"),
            NoiseParams {
                octaves: 1,
                ..NoiseParams::new(NoiseKind::Gradient, 1.0)
            },
        );
        for i in -5..5 {
            assert_eq!(n.sample1(f64::from(i)), 0.0);
            assert_eq!(n.sample2(f64::from(i), 3.0), 0.0);
        }
    }

    #[test]
    fn amplitude_and_offset() {
        let mut n = noise(NoiseKind::Value);
        let raw = n.raw1(10.3);
        n.params.amplitude = 40.0;
        n.params.offset = 200.0;
        assert_eq!(n.sample1(10.3), 200.0 + 40.0 * raw);
    }

    #[test]
    fn fills_match_samples() {
        let n = noise(NoiseKind::Gradient);
        let mut row = [0.0_f32; 16];
        n.fill1(100.0, 4.0, &mut row);
        assert_eq!(row[5], n.sample1(120.0) as f32);
        let mut grid = [0.0_f32; 12];
        n.fill2(-8.0, 4.0, 2.0, 4, &mut grid);
        assert_eq!(grid[6], n.sample2(-4.0, 6.0) as f32);
    }

    #[test]
    fn far_from_the_origin_still_works() {
        let n = noise(NoiseKind::Gradient);
        let far = 1.0e9;
        let a = n.sample1(far);
        let b = n.sample1(far + 1.0);
        assert!((-1.0..=1.0).contains(&a));
        assert!((a - b).abs() < 0.5);
    }
}
