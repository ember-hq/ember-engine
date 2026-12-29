//! The ground of a side view: its slope and relief, a cover lying on it
//! (snow, sand), level spots to build on (v0.5 G1, ADR-121).
//!
//! A surface is any `Fn(f64) -> f64` giving the ground's `y` at an `x`,
//! down positive like the rest of the engine: a [`Noise`](super::Noise)
//! times a height, often.

/// What the ground looks like at one `x`, for the rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    /// The ground's `y` (down is positive).
    pub y: f64,
    /// Steepness, rise per world unit, unsigned.
    pub slope: f64,
    /// Height above the ground around it (crest above 0, dip below).
    pub relief: f64,
}

/// The ground under `x` from a surface function (`y` down): steepness
/// measured over `step` units each side, relief against the ground
/// `reach` units each side.
pub fn ground_at(surface: &dyn Fn(f64) -> f64, x: f64, step: f64, reach: f64) -> Ground {
    let y = surface(x);
    let step = step.max(1e-6);
    let slope = ((surface(x + step) - surface(x - step)) / (2.0 * step)).abs();
    let relief = if reach > 0.0 {
        // y grows down: around minus here is how much higher here is.
        (surface(x - reach) + surface(x + reach)) * 0.5 - y
    } else {
        0.0
    };
    Ground { y, slope, relief }
}

/// How deep a cover (snow, sand, moss) lies at `x`: `depth` on flat
/// ground, less on steeper ground (none from `max_slope` up), more on the
/// side away from the wind. `wind` is from -1 (blowing toward -x) to 1
/// (toward +x); 0 is still air.
pub fn cover_depth(
    surface: &dyn Fn(f64) -> f64,
    x: f64,
    depth: f64,
    max_slope: f64,
    wind: f64,
    step: f64,
) -> f64 {
    let step = step.max(1e-6);
    // y down: dy > 0 means the ground falls toward +x.
    let dy = (surface(x + step) - surface(x - step)) / (2.0 * step);
    let steep = dy.abs();
    let lie = if max_slope > 0.0 {
        (1.0 - steep / max_slope).clamp(0.0, 1.0)
    } else {
        1.0
    };
    // A wind toward +x heaps snow where the ground falls away from it (the
    // lee side, dy > 0) and strips the side facing it.
    let facing = (dy / (steep + 0.05)).clamp(-1.0, 1.0);
    let drift = (1.0 + wind.clamp(-1.0, 1.0) * facing * 0.75).max(0.0);
    (depth * lie * drift).max(0.0)
}

/// The flattest place to build on between `x0` and `x1`: the start of the
/// `width`-wide stretch whose ground rises and falls the least, checked
/// every `step` units. `None` when the range is narrower than `width`, or
/// has no end.
pub fn flattest(
    surface: &dyn Fn(f64) -> f64,
    x0: f64,
    x1: f64,
    width: f64,
    step: f64,
) -> Option<f64> {
    if x1 - x0 < width || step <= 0.0 || width <= 0.0 {
        return None;
    }
    let samples = (width / step).ceil().max(1.0);
    if super::too_many((x1 - x0 - width) / step * samples) {
        return None;
    }
    let samples = samples as usize;
    let mut best: Option<(f64, f64)> = None;
    let mut x = x0;
    while x + width <= x1 + 1e-9 {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in 0..=samples {
            let y = surface(x + width * i as f64 / samples as f64);
            lo = lo.min(y);
            hi = hi.max(y);
        }
        let spread = hi - lo;
        if best.is_none_or(|(_, b)| spread < b) {
            best = Some((x, spread));
        }
        // Very far out, a small step does not move `x` at all.
        if x + step == x {
            break;
        }
        x += step;
    }
    best.map(|(x, _)| x)
}

/// A stretch of ground held level by [`flatten`]: `half_width` either
/// side of `x`, at the height the ground has at `x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flat {
    pub x: f64,
    pub half_width: f64,
}

/// The ground `surface` with each of `flats` held level (a cabin's spot,
/// a clearing), easing back to the ground over `blend` units each side.
pub fn flatten(surface: &dyn Fn(f64) -> f64, x: f64, flats: &[Flat], blend: f64) -> f64 {
    let mut y = surface(x);
    for f in flats {
        let d = (x - f.x).abs() - f.half_width.max(0.0);
        let w = if d <= 0.0 {
            1.0
        } else if blend > 0.0 && d < blend {
            let t = 1.0 - d / blend;
            t * t * (3.0 - 2.0 * t)
        } else {
            0.0
        };
        if w > 0.0 {
            let level = surface(f.x);
            y += (level - y) * w;
        }
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_and_flat_spots() {
        let hill = |x: f64| if x < 0.0 { 0.0 } else { -x * 0.5 };
        // Flat: full depth; on the slope (0.5 of max 1): half, more on the
        // lee side.
        assert_eq!(cover_depth(&hill, -100.0, 10.0, 1.0, 0.0, 1.0), 10.0);
        let still = cover_depth(&hill, 100.0, 10.0, 1.0, 0.0, 1.0);
        assert!((still - 5.0).abs() < 1e-9);
        // The ground rises toward +x (dy < 0): a wind toward +x hits it.
        let windward = cover_depth(&hill, 100.0, 10.0, 1.0, 1.0, 1.0);
        let lee = cover_depth(&hill, 100.0, 10.0, 1.0, -1.0, 1.0);
        assert!(windward < still && lee > still);
        assert_eq!(cover_depth(&hill, 100.0, 10.0, 0.4, 0.0, 1.0), 0.0);

        let bumpy = |x: f64| {
            if (300.0..400.0).contains(&x) {
                0.0
            } else {
                (x * 0.1).floor() % 7.0
            }
        };
        assert_eq!(flattest(&bumpy, 0.0, 1000.0, 90.0, 10.0), Some(300.0));
        assert_eq!(flattest(&bumpy, 0.0, 50.0, 90.0, 10.0), None);
    }

    #[test]
    fn a_search_that_has_no_end_gives_nothing() {
        let flat = |_: f64| 0.0;
        assert_eq!(flattest(&flat, 0.0, f64::INFINITY, 100.0, 8.0), None);
        assert_eq!(flattest(&flat, f64::NEG_INFINITY, 0.0, 100.0, 8.0), None);
        assert_eq!(flattest(&flat, 0.0, 1e300, 100.0, 8.0), None);
        assert_eq!(flattest(&flat, 0.0, 1e300, 1e299, 8.0), None);
        // So far out that a step does not move: the first spot is the one.
        assert_eq!(
            flattest(&flat, 1e18, 1e18 + 4096.0, 1024.0, 1.0),
            Some(1e18)
        );
    }

    #[test]
    fn flats_hold_the_ground_level() {
        let slope = |x: f64| x * 0.5;
        let flats = [Flat {
            x: 100.0,
            half_width: 20.0,
        }];
        assert_eq!(flatten(&slope, 90.0, &flats, 10.0), 50.0);
        assert_eq!(flatten(&slope, 120.0, &flats, 10.0), 50.0);
        let mid = flatten(&slope, 125.0, &flats, 10.0);
        assert!(mid > 50.0 && mid < 62.5, "{mid}");
        assert_eq!(flatten(&slope, 131.0, &flats, 10.0), 65.5);
        assert_eq!(flatten(&slope, 10.0, &[], 10.0), 5.0);
    }
}
