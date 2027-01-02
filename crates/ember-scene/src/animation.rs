//! Animation files (`.eanim`, ADR-155): named animations of keyed tracks,
//! as data, and how a value is read out of them at a time.

use std::collections::{BTreeMap, BTreeSet};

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
    /// State machines over those animations, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machines: BTreeMap<String, Machine>,
}

/// States that each play an animation, and when to go from one to another.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Machine {
    /// The state it begins in.
    pub start: String,
    pub states: BTreeMap<String, MachineState>,
    /// In order: the first that holds is taken.
    #[serde(default)]
    pub transitions: Vec<Transition>,
}

/// One state of a [`Machine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineState {
    /// Empty: what played goes on.
    #[serde(default)]
    pub animation: String,
    /// Multiplies the player's speed while in this state.
    #[serde(default = "one")]
    pub speed: f32,
    /// Where the editor's state view draws it; the game ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<(f32, f32)>,
}

/// A way from one state to another.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Transition {
    /// A state, or `*` for any but `to`.
    pub from: String,
    pub to: String,
    /// Seconds of crossfade.
    #[serde(default)]
    pub blend: f32,
    /// All of these must hold.
    #[serde(default)]
    pub when: Vec<Condition>,
    /// Only once the animation reaches its end, or the end of a lap.
    #[serde(default)]
    pub at_end: bool,
}

/// What a [`Transition`] asks of the parameters a script sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Condition {
    Is(String, Variant),
    /// Also holds while the parameter is not set.
    Not(String, Variant),
    Above(String, f64),
    Below(String, f64),
    /// The trigger was pulled; taking the transition uses it up.
    Trigger(String),
}

impl Condition {
    /// The parameter or the trigger it asks about.
    pub fn name(&self) -> &str {
        match self {
            Self::Is(name, _)
            | Self::Not(name, _)
            | Self::Above(name, _)
            | Self::Below(name, _)
            | Self::Trigger(name) => name,
        }
    }

    /// Whether it holds for these parameters and pulled triggers.
    pub fn holds(&self, params: &BTreeMap<String, Variant>, triggers: &BTreeSet<String>) -> bool {
        let number = |name: &str| match params.get(name) {
            Some(Variant::Int(i)) => Some(*i as f64),
            Some(Variant::Float(f)) => Some(*f),
            _ => None,
        };
        let is = |name: &str, value: &Variant| match value {
            Variant::Int(i) => number(name) == Some(*i as f64),
            Variant::Float(f) => number(name) == Some(*f),
            _ => params.get(name) == Some(value),
        };
        match self {
            Self::Is(name, value) => is(name, value),
            Self::Not(name, value) => !is(name, value),
            Self::Above(name, limit) => number(name).is_some_and(|n| n > *limit),
            Self::Below(name, limit) => number(name).is_some_and(|n| n < *limit),
            Self::Trigger(name) => triggers.contains(name),
        }
    }
}

impl AnimationFile {
    /// The machine `name` and its name; the first for an empty one.
    pub fn machine(&self, name: &str) -> Option<(&String, &Machine)> {
        match name.is_empty() {
            true => self.machines.iter().next(),
            false => self.machines.get_key_value(name),
        }
    }
}

impl Machine {
    /// What is wrong with it against the animations of `file`, if anything.
    pub fn check(&self, file: &AnimationFile) -> Result<(), String> {
        let state = |name: &str| {
            self.states
                .contains_key(name)
                .then_some(())
                .ok_or_else(|| format!("there is no state {name:?}"))
        };
        state(&self.start)?;
        for (name, s) in &self.states {
            if !s.animation.is_empty() && !file.animations.contains_key(&s.animation) {
                return Err(format!(
                    "state {name:?}: there is no animation {:?}",
                    s.animation
                ));
            }
            if !(s.speed >= 0.0 && s.speed.is_finite()) {
                return Err(format!("state {name:?}: `speed` is 0 or more"));
            }
        }
        for t in &self.transitions {
            if t.from != "*" {
                state(&t.from)?;
            }
            state(&t.to)?;
        }
        Ok(())
    }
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

/// What `property` of `node` holds, a `material_params/<name>` included,
/// as an animation reads it.
pub fn read_property(node: &dyn crate::Node, property: &str) -> Option<Variant> {
    crate::library::tween::read(node, property).ok()
}

/// Write `value` as an animation does: in the kind the property has.
pub fn write_property(node: &mut dyn crate::Node, property: &str, value: &Variant) -> bool {
    crate::library::tween::write_like(node, property, value)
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
        // Lists of the same length mix item by item: a mesh's `deform`.
        (Variant::Array(x), Variant::Array(y)) if x.len() == y.len() => {
            Variant::Array(x.iter().zip(y).map(|(a, b)| mix(a, b, t)).collect())
        }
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
            | (Variant::Array(_), Variant::Array(_))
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

// --- Editing (ADR-155): the operations the editor, its API and the
// tools share -------------------------------------------------------

/// How close two times are to be the same key.
pub const SAME_TIME: f32 = 0.0005;

/// Which track: by what it moves or does.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrackId {
    Value { node: String, property: String },
    Call { node: String },
    Sound,
}

/// What a new key holds.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum KeyData {
    /// An `ease` of `None` keeps the one of a key already there.
    Value {
        value: Variant,
        ease: Option<KeyEase>,
    },
    Call {
        method: String,
        args: Vec<Variant>,
    },
    Sound {
        clip: String,
        volume: f32,
        pitch: f32,
    },
}

impl Track {
    pub fn id(&self) -> TrackId {
        match self {
            Self::Value { node, property, .. } => TrackId::Value {
                node: node.clone(),
                property: property.clone(),
            },
            Self::Call { node, .. } => TrackId::Call { node: node.clone() },
            Self::Sound { .. } => TrackId::Sound,
        }
    }

    /// The times of its keys, in order.
    pub fn times(&self) -> Vec<f32> {
        match self {
            Self::Value { keys, .. } => keys.iter().map(|k| k.at).collect(),
            Self::Call { keys, .. } => keys.iter().map(|k| k.at).collect(),
            Self::Sound { keys } => keys.iter().map(|k| k.at).collect(),
        }
    }
}

/// The key at `at` in a list in time order: `Ok` its index, `Err` where one
/// would go.
fn find<K>(keys: &[K], at: f32, time: impl Fn(&K) -> f32) -> Result<usize, usize> {
    match keys.iter().position(|k| (time(k) - at).abs() <= SAME_TIME) {
        Some(i) => Ok(i),
        None => Err(keys.partition_point(|k| time(k) < at)),
    }
}

fn put<K>(keys: &mut Vec<K>, key: K, time: impl Fn(&K) -> f32) {
    match find(keys, time(&key), &time) {
        Ok(i) => keys[i] = key,
        Err(i) => keys.insert(i, key),
    }
}

impl Animation {
    pub fn track(&self, id: &TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id() == *id)
    }

    fn track_mut(&mut self, id: &TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id() == *id)
    }

    /// Put a key at `at`, in place of one already there; the track is made
    /// when there is none. A time past the end lengthens the animation.
    pub fn set_key(&mut self, id: &TrackId, at: f32, data: KeyData) -> Result<(), String> {
        if !(at >= 0.0 && at.is_finite()) {
            return Err("a key's time must be 0 or more seconds".into());
        }
        let fits = matches!(
            (id, &data),
            (TrackId::Value { .. }, KeyData::Value { .. })
                | (TrackId::Call { .. }, KeyData::Call { .. })
                | (TrackId::Sound, KeyData::Sound { .. })
        );
        if !fits {
            return Err("that key does not go on that track".into());
        }
        if self.track(id).is_none() {
            self.tracks.push(match id.clone() {
                TrackId::Value { node, property } => Track::Value {
                    node,
                    property,
                    keys: Vec::new(),
                },
                TrackId::Call { node } => Track::Call {
                    node,
                    keys: Vec::new(),
                },
                TrackId::Sound => Track::Sound { keys: Vec::new() },
            });
        }
        match (self.track_mut(id), data) {
            (Some(Track::Value { keys, .. }), KeyData::Value { value, ease }) => {
                let kept = find(keys, at, |k| k.at).ok().map(|i| keys[i].ease);
                let ease = ease.or(kept).unwrap_or_default();
                put(keys, ValueKey { at, value, ease }, |k| k.at);
            }
            (Some(Track::Call { keys, .. }), KeyData::Call { method, args }) => {
                put(keys, CallKey { at, method, args }, |k| k.at);
            }
            (
                Some(Track::Sound { keys }),
                KeyData::Sound {
                    clip,
                    volume,
                    pitch,
                },
            ) => {
                let key = SoundKey {
                    at,
                    clip,
                    volume,
                    pitch,
                };
                put(keys, key, |k| k.at);
            }
            _ => unreachable!("the data was checked against the track"),
        }
        self.length = self.length.max(at);
        Ok(())
    }

    /// Take away the key at `at`, and its track with the last one. `false`
    /// when there is none.
    pub fn remove_key(&mut self, id: &TrackId, at: f32) -> bool {
        let Some(track) = self.track_mut(id) else {
            return false;
        };
        macro_rules! take {
            ($keys:ident) => {
                find($keys, at, |k| k.at)
                    .map(|i| drop($keys.remove(i)))
                    .is_ok()
            };
        }
        let removed = match track {
            Track::Value { keys, .. } => take!(keys),
            Track::Call { keys, .. } => take!(keys),
            Track::Sound { keys } => take!(keys),
        };
        if removed && track.times().is_empty() {
            self.tracks.retain(|t| t.id() != *id);
        }
        removed
    }

    /// Move the key at `from` to `to`, taking the place of one there.
    pub fn move_key(&mut self, id: &TrackId, from: f32, to: f32) -> bool {
        if !(to >= 0.0 && to.is_finite()) {
            return false;
        }
        let Some(track) = self.track_mut(id) else {
            return false;
        };
        macro_rules! shift {
            ($keys:ident) => {
                match find($keys, from, |k| k.at) {
                    Ok(i) => {
                        let mut key = $keys.remove(i);
                        key.at = to;
                        put($keys, key, |k| k.at);
                        true
                    }
                    Err(_) => false,
                }
            };
        }
        let moved = match track {
            Track::Value { keys, .. } => shift!(keys),
            Track::Call { keys, .. } => shift!(keys),
            Track::Sound { keys } => shift!(keys),
        };
        if moved {
            self.length = self.length.max(to);
        }
        moved
    }

    /// The ease that leaves the value key at `at`.
    pub fn set_ease(&mut self, id: &TrackId, at: f32, ease: KeyEase) -> bool {
        let Some(Track::Value { keys, .. }) = self.track_mut(id) else {
            return false;
        };
        match find(keys, at, |k| k.at) {
            Ok(i) => {
                keys[i].ease = ease;
                true
            }
            Err(_) => false,
        }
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

    #[test]
    fn keys_are_set_moved_and_removed_in_order() {
        let mut a = Animation {
            length: 1.0,
            ..Default::default()
        };
        let door = TrackId::Value {
            node: "Door".into(),
            property: "rotation".into(),
        };
        let value = |v| KeyData::Value {
            value: Variant::Float(v),
            ease: None,
        };
        a.set_key(&door, 1.5, value(2.0)).unwrap();
        a.set_key(&door, 0.0, value(0.0)).unwrap();
        assert_eq!(a.length, 1.5, "a late key lengthens it");
        assert!(a.set_ease(&door, 0.0, KeyEase::Hold));
        a.set_key(&door, 0.0, value(1.0)).unwrap();
        let Track::Value { keys, .. } = a.track(&door).unwrap() else {
            panic!("a value track");
        };
        assert_eq!((keys.len(), keys[0].ease), (2, KeyEase::Hold));
        assert!(a.move_key(&door, 0.0, 2.0));
        assert_eq!(a.track(&door).unwrap().times(), [1.5, 2.0]);
        assert!(a.remove_key(&door, 1.5) && a.remove_key(&door, 2.0));
        assert!(a.tracks.is_empty() && !a.remove_key(&door, 2.0));
        assert!(a.set_key(&TrackId::Sound, 0.0, value(0.0)).is_err());
        assert!(a.set_key(&door, -1.0, value(0.0)).is_err());
    }
}
