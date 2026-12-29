//! Procedural generation building blocks (v0.5 G1, ADR-121): pure
//! functions of a seed and coordinates, the same on every machine, native
//! and web, so a world can be made again exactly and any chunk of it can
//! be made alone.
//!
//! | Piece | |
//! |---|---|
//! | [`WorldSeed`] | one 32-bit number for a whole world, with a short code to share (`"3F7K-Q2M"`) |
//! | [`Stream`] | a named, independent source of randomness from a seed: `seed.stream("trees")` |
//! | [`Pcg32`] | a small generator for many numbers in a row |
//! | [`Noise`] | value or gradient noise in 1D and 2D, fBm octaves, ridges, domain warp |
//! | [`scatter_line`] / [`scatter_area`] | blue-noise points with per-kind spacing, seamless across chunks |
//! | [`Scatter`] | kinds placed by rules: height, slope, relief, depth, masks, keep-out, ages |
//! | [`ground_at`], [`cover_depth`], [`flattest`], [`flatten`] | the ground's slope and relief, snow by slope and wind, finding and making a flat spot to build on |
//!
//! ## Filling a chunk
//!
//! Everything takes world coordinates, so a chunk callback needs no state
//! of its own:
//!
//! ```
//! use ember_core::procgen::{Noise, NoiseParams, WorldSeed};
//!
//! fn fill_chunk(seed: WorldSeed, chunk_x: i64, width: usize, cell: f64, out: &mut [f32]) {
//!     let hills = Noise::new(seed.stream("hills"), NoiseParams::default());
//!     hills.fill1(chunk_x as f64 * width as f64 * cell, cell, &mut out[..width]);
//! }
//! let mut row = [0.0; 16];
//! fill_chunk(WorldSeed(1), 3, 16, 8.0, &mut row);
//! ```

mod noise;
mod scatter;
mod seed;
mod terrain;

pub use noise::{Noise, NoiseKind, NoiseParams, base1, base2};
pub use scatter::{
    Allowed, Candidate, KindRule, Point, Proposal, Scatter, ScatterMode, Span, scatter_area,
    scatter_line,
};
pub use seed::{
    Pcg32, Stream, WorldSeed, fnv1a64, mix, mix2, mix3, pick_weighted, splitmix64, unit,
};
pub use terrain::{Flat, Ground, cover_depth, flatten, flattest, ground_at};

/// The most spots one call looks at. A range that is infinite, or so wide
/// that the call would not come back (a script's time limit cannot stop
/// it), has more: it finds nothing.
const MAX_SPOTS: f64 = (1_u64 << 26) as f64;

/// Whether `spots` are too many to look at ([`MAX_SPOTS`]), or no number.
fn too_many(spots: f64) -> bool {
    spots.is_nan() || spots > MAX_SPOTS
}

/// A fingerprint of everything a seed makes with the default settings: a
/// stretch of 1D and 2D noise of both kinds (with ridges and a warp) and
/// a two-kind scatter. Two machines that print the same fingerprint make
/// the same worlds; the native and web players are checked with it.
pub fn fingerprint(seed: WorldSeed) -> u64 {
    let mut h: u64 = 0;
    let mut eat = |v: u64| h = splitmix64(h ^ v);
    for (i, kind) in [NoiseKind::Value, NoiseKind::Gradient]
        .into_iter()
        .enumerate()
    {
        let params = NoiseParams {
            kind,
            octaves: 5,
            ridged: i == 1,
            warp: 20.0,
            ..NoiseParams::new(kind, 64.0)
        };
        let n = Noise::new(seed.stream(kind.name()), params);
        for s in 0..256 {
            let x = f64::from(s) * 7.25 - 900.0;
            eat(n.sample1(x).to_bits());
            eat(n.sample2(x, x * 0.5 + 3.0).to_bits());
        }
    }
    let hills = Noise::new(
        seed.stream("hills"),
        NoiseParams::new(NoiseKind::Gradient, 300.0),
    );
    let surface = |x: f64| hills.sample1(x) * 80.0;
    let kinds = vec![
        KindRule {
            relief: Span::new(0.0, f64::INFINITY),
            age: Span::new(0.0, 150.0),
            age_bias: 2.0,
            ..KindRule::new("pine", 40.0)
        },
        KindRule {
            age: Span::new(0.0, 70.0),
            ..KindRule::new("birch", 28.0)
        },
    ];
    let sc = Scatter::new(seed.stream("trees"), kinds);
    for p in sc.points((-2000.0, 0.0), (2000.0, 0.0), Some(&surface)) {
        eat(p.x.to_bits());
        eat(p.y.to_bits());
        eat(p.kind as u64);
        eat(p.age.to_bits());
        eat(p.id);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worlds of these seeds must never change by accident: a new
    /// number here means every saved world looks different. Change it
    /// only on purpose, with a line in the changelog.
    #[test]
    fn fingerprints_never_change() {
        let got: Vec<String> = [0, 1, 42, 0xDEAD_BEEF]
            .into_iter()
            .map(|s| format!("{:016x}", fingerprint(WorldSeed(s))))
            .collect();
        assert_eq!(
            got,
            [
                "b29f340573111cb3",
                "e15a87d4f5363efb",
                "9b47b9cdff95adb9",
                "e60a0ecffb6cd3dc"
            ]
        );
    }
}
