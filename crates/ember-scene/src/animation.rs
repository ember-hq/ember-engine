//! Animation files (`.eanim`, ADR-155): named animations of keyed tracks,
//! as data, and how a value is read out of them at a time.

use std::collections::BTreeMap;

use ember_assets::{Asset, AssetError, AssetLoadContext};
use ember_core::{Color, Variant};
use serde::{Deserialize, Serialize};

use crate::tween::Ease;

/// The format this build reads and writes.
pub const ANIMATION_FORMAT: u32 = 1;

/// A `.eanim` file: any number of animations, by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AnimationFile {
    pub format: u32,
    #[serde(default)]
    pub animations: BTreeMap<String, Animation>,
}

/// What an animation does at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AnimationRepeat {
    /// Stops at its end and emits `animation_finished`.
    #[default]
    Once,
    /// Starts over.
    Loop,
    /// Plays backwards from its end, then forwards again.
    PingPong,
}

/// One animation: `length` seconds of tracks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Animation {
    pub length: f32,
    #[serde(default)]
    pub repeat: AnimationRepeat,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

/// One line of the timeline. `node` is a path from the player's `root`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Track {
    /// A property of a node, `material_params/<name>` included.
    Value {
        node: String,
        property: String,
        keys: Vec<ValueKey>,
    },
    /// Calls to a node's script.
    Call { node: String, keys: Vec<CallKey> },
    /// Sounds.
    Sound { keys: Vec<SoundKey> },
}

/// A value at a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueKey {
    pub at: f32,
    pub value: Variant,
    /// How the value moves from this key to the next.
    #[serde(default)]
    pub ease: KeyEase,
}

/// A script method run when the time passes `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallKey {
    pub at: f32,
    pub method: String,
    #[serde(default)]
    pub args: Vec<Variant>,
}

/// A sound started when the time passes `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundKey {
    pub at: f32,
    pub clip: String,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default = "one")]
    pub pitch: f32,
}

fn one() -> f32 {
    1.0
}

macro_rules! key_ease {
    ($($name:ident),*) => {
        /// The stretch between two keys: one of the engine's curves
        /// ([`Ease`]), `Hold`, or a curve of its own.
        #[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
        pub enum KeyEase {
            #[default]
            Linear,
            $($name,)*
            /// Stays until the next key.
            Hold,
            /// The cubic curve through (0, 0), (x1, y1), (x2, y2), (1, 1).
            Curve(f32, f32, f32, f32),
        }

        impl KeyEase {
            /// How far along the values are when the time is `t` (0 to 1)
            /// of the stretch.
            pub fn apply(self, t: f32) -> f32 {
                match self {
                    Self::Linear => t.clamp(0.0, 1.0),
                    $(Self::$name => Ease::$name.apply(t),)*
                    Self::Hold => 0.0,
                    Self::Curve(x1, y1, x2, y2) => curve(x1, y1, x2, y2, t),
                }
            }
        }
    };
}

key_ease!(
    QuadIn, QuadOut, QuadInOut, CubicIn, CubicOut, CubicInOut, SineIn, SineOut, SineInOut,
    Smoothstep, BackOut, ElasticOut, BounceOut
);

/// The height of the cubic Bézier where its `x` is `t`.
fn curve(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    let at = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // x goes up with s when x1 and x2 are within 0 and 1.
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..30 {
        let mid = (low + high) / 2.0;
        if at(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    at(y1, y2, (low + high) / 2.0)
}

/// The value the keys give at `time`; `None` without keys. Before the first
/// key and after the last, theirs.
pub fn sample(keys: &[ValueKey], time: f32) -> Option<Variant> {
    let next = keys.partition_point(|k| k.at <= time);
    if next == 0 {
        return keys.first().map(|k| k.value.clone());
    }
    let a = &keys[next - 1];
    let Some(b) = keys.get(next) else {
        return Some(a.value.clone());
    };
    let t = a.ease.apply((time - a.at) / (b.at - a.at));
    Some(mix(&a.value, &b.value, t))
}

/// `t` of the way from `a` to `b`; past either end where a curve overshoots.
/// What cannot be mixed stays `a`.
pub fn mix(a: &Variant, b: &Variant, t: f32) -> Variant {
    let num = |v: &Variant| match v {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    };
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    match (a, b) {
        (Variant::Vec2(x), Variant::Vec2(y)) => Variant::Vec2(*x + (*y - *x) * t),
        (Variant::Color(x), Variant::Color(y)) => Variant::Color(Color::new(
            lerp(x.r, y.r),
            lerp(x.g, y.g),
            lerp(x.b, y.b),
            lerp(x.a, y.a),
        )),
        _ => match (num(a), num(b)) {
            (Some(x), Some(y)) => Variant::Float(f64::from(lerp(x, y))),
            _ => a.clone(),
        },
    }
}

/// [`mix`] with `t` kept to what can be had: what cannot be mixed is `a`
/// until halfway, then `b`.
pub fn blend(a: &Variant, b: &Variant, t: f32) -> Variant {
    let mixable = matches!(
        (a, b),
        (Variant::Vec2(_), Variant::Vec2(_))
            | (Variant::Color(_), Variant::Color(_))
            | (
                Variant::Float(_) | Variant::Int(_),
                Variant::Float(_) | Variant::Int(_)
            )
    );
    match () {
        _ if t >= 1.0 => b.clone(),
        _ if t <= 0.0 => a.clone(),
        _ if mixable => mix(a, b, t),
        _ if t < 0.5 => a.clone(),
        _ => b.clone(),
    }
}

impl AnimationFile {
    /// Read the text of a `.eanim` file. Keys are put in time order.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let mut file: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if file.format != ANIMATION_FORMAT {
            return Err(format!(
                "format {} is not the one this engine reads ({ANIMATION_FORMAT})",
                file.format
            ));
        }
        for (name, animation) in &mut file.animations {
            if !(animation.length >= 0.0 && animation.length.is_finite()) {
                return Err(format!("{name}: `length` must be 0 or more seconds"));
            }
            for track in &mut animation.tracks {
                match track {
                    Track::Value { keys, .. } => keys.sort_by(|a, b| a.at.total_cmp(&b.at)),
                    Track::Call { keys, .. } => keys.sort_by(|a, b| a.at.total_cmp(&b.at)),
                    Track::Sound { keys } => keys.sort_by(|a, b| a.at.total_cmp(&b.at)),
                }
            }
        }
        Ok(file)
    }

    /// The file as text.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }
}

impl Asset for AnimationFile {
    fn extensions() -> &'static [&'static str] {
        &["eanim"]
    }

    fn load(bytes: &[u8], _ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let text = std::str::from_utf8(bytes).map_err(|e| AssetError::Parse(e.to_string()))?;
        Self::from_ron(text).map_err(AssetError::Parse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(at: f32, value: f64, ease: KeyEase) -> ValueKey {
        ValueKey {
            at,
            value: Variant::Float(value),
            ease,
        }
    }

    #[test]
    fn reads_the_text_of_the_design_and_orders_the_keys() {
        let file = AnimationFile::from_ron(
            r#"(format: 1, animations: {"open": (length: 0.8, tracks: [
                Value(node: "Door", property: "rotation", keys: [
                    (at: 0.8, value: Float(-1.6)),
                    (at: 0.0, value: Float(0.0), ease: CubicOut),
                ]),
                Call(node: ".", keys: [(at: 0.4, method: "let_light_in")]),
                Sound(keys: [(at: 0.0, clip: "sounds/creak.wav", volume: 0.8)]),
            ])})"#,
        )
        .unwrap();
        let open = &file.animations["open"];
        assert_eq!(open.repeat, AnimationRepeat::Once);
        let Track::Value { keys, .. } = &open.tracks[0] else {
            panic!("a value track first");
        };
        assert_eq!(keys[0].at, 0.0);
        assert_eq!(
            AnimationFile::from_ron(&file.to_ron().unwrap()).unwrap(),
            file
        );
    }

    #[test]
    fn refuses_another_format() {
        assert!(AnimationFile::from_ron("(format: 2)").is_err());
    }

    #[test]
    fn samples_between_before_and_after_the_keys() {
        let keys = [
            key(1.0, 0.0, KeyEase::Linear),
            key(2.0, 10.0, KeyEase::Hold),
            key(3.0, 20.0, KeyEase::Linear),
        ];
        let at = |t| sample(&keys, t).unwrap();
        for (time, value) in [
            (0.0, 0.0),
            (1.5, 5.0),
            (2.9, 10.0),
            (3.0, 20.0),
            (9.0, 20.0),
        ] {
            assert_eq!(at(time), Variant::Float(value), "{time}");
        }
        assert_eq!(sample(&[], 0.0), None);
    }

    #[test]
    fn a_curve_of_its_own_runs_from_0_to_1() {
        let straight = KeyEase::Curve(1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        assert!((straight.apply(0.3) - 0.3).abs() < 1e-4);
        let slow = KeyEase::Curve(0.42, 0.0, 1.0, 1.0);
        assert!(slow.apply(0.25) < 0.15);
        assert_eq!((slow.apply(0.0), slow.apply(1.0)), (0.0, 1.0));
    }
}
