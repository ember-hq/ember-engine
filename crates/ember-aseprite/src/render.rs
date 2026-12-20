//! Laying cels over each other: the blend modes and straight-alpha
//! "over", as Aseprite does it.

use crate::BlendMode;

/// One channel, `b` below and `s` above, both 0..=1.
fn channel(mode: BlendMode, b: f32, s: f32) -> f32 {
    use BlendMode::*;
    match mode {
        Normal | Hue | Saturation | Color | Luminosity => s,
        Multiply => b * s,
        Screen => b + s - b * s,
        Overlay => hard_light(s, b),
        Darken => b.min(s),
        Lighten => b.max(s),
        ColorDodge => {
            if b == 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
        HardLight => hard_light(b, s),
        SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 {
                    ((16.0 * b - 12.0) * b + 4.0) * b
                } else {
                    b.sqrt()
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        Difference => (b - s).abs(),
        Exclusion => b + s - 2.0 * b * s,
        Addition => (b + s).min(1.0),
        Subtract => (b - s).max(0.0),
        Divide => {
            if b == 0.0 {
                0.0
            } else if b >= s {
                1.0
            } else {
                b / s
            }
        }
    }
}

fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b * 2.0 * s
    } else {
        let s2 = 2.0 * s - 1.0;
        b + s2 - b * s2
    }
}

/// `src` laid over `back` (both straight RGBA) with `mode`, its alpha
/// times `opacity` (0..=255).
pub(crate) fn over(back: [u8; 4], src: [u8; 4], mode: BlendMode, opacity: u8) -> [u8; 4] {
    let sa = f32::from(src[3]) / 255.0 * f32::from(opacity) / 255.0;
    if sa <= 0.0 {
        return back;
    }
    let ba = f32::from(back[3]) / 255.0;
    if ba <= 0.0 {
        return [src[0], src[1], src[2], (sa * 255.0).round() as u8];
    }
    let ra = sa + ba - ba * sa;
    let mut out = [0u8; 4];
    for i in 0..3 {
        let b = f32::from(back[i]) / 255.0;
        let s = f32::from(src[i]) / 255.0;
        // Where the backdrop shows, the mode applies; where it does not,
        // the source is itself.
        let mixed = (1.0 - ba) * s + ba * channel(mode, b, s);
        let c = b + (mixed - b) * sa / ra;
        out[i] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    out[3] = (ra.clamp(0.0, 1.0) * 255.0).round() as u8;
    out
}
