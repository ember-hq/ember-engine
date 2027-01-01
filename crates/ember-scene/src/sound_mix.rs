//! The mix file (ADR-157): a project's volume groups, as data.
//!
//! ```ron
//! (
//!     format: 1,
//!     groups: {
//!         "music": (volume: 0.8),
//!         "cave":  (parent: "effects", volume: 0.6, effects: [
//!             Echo(seconds: 0.18, feedback: 0.35, mix: 0.3),
//!             LowPass(hertz: 2400.0),
//!         ]),
//!     },
//!     ducking: [(lower: "music", under: "voice", to: 0.35)],
//!     clips: {
//!         "sounds/voice/": "voice",
//!         "sounds/drip.wav": "cave",
//!     },
//! )
//! ```

use ember_assets::AssetServer;
use ember_servers::{Ducking, Mix, SoundEffect, SoundGroup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The mix file, at the project's root.
pub const MIX_FILE: &str = "sound.emix";

/// The format this build reads.
const MIX_FORMAT: u32 = 1;

/// `sound.emix` as it is written: what tools read, change and write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixFile {
    pub format: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, MixGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ducking: Vec<MixDucking>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clips: BTreeMap<String, String>,
}

/// One group of a [`MixFile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixGroup {
    #[serde(default = "full", skip_serializing_if = "is_full")]
    pub volume: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub near: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reach: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<MixEffect>,
}

impl Default for MixGroup {
    fn default() -> Self {
        Self {
            volume: 1.0,
            parent: String::new(),
            near: 0.0,
            reach: 0.0,
            effects: Vec::new(),
        }
    }
}

/// One ducking rule of a [`MixFile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixDucking {
    pub lower: String,
    pub under: String,
    #[serde(default = "ducked")]
    pub to: f32,
    #[serde(default = "attack")]
    pub attack: f32,
    #[serde(default = "release")]
    pub release: f32,
}

impl MixDucking {
    pub fn new(lower: impl Into<String>, under: impl Into<String>) -> Self {
        Self {
            lower: lower.into(),
            under: under.into(),
            to: ducked(),
            attack: attack(),
            release: release(),
        }
    }
}

/// One effect of a group of a [`MixFile`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MixEffect {
    Echo {
        seconds: f32,
        feedback: f32,
        mix: f32,
    },
    LowPass {
        hertz: f32,
    },
    HighPass {
        hertz: f32,
    },
}

fn full() -> f32 {
    1.0
}

fn is_full(v: &f32) -> bool {
    *v == 1.0
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn ducked() -> f32 {
    0.35
}

fn attack() -> f32 {
    0.1
}

fn release() -> f32 {
    0.5
}

impl Default for MixFile {
    /// A file that changes nothing.
    fn default() -> Self {
        Self {
            format: MIX_FORMAT,
            groups: BTreeMap::new(),
            ducking: Vec::new(),
            clips: BTreeMap::new(),
        }
    }
}

impl MixFile {
    /// The file `text` writes out, its values not yet checked
    /// ([`to_mix`](Self::to_mix) does that).
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let file: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if file.format != MIX_FORMAT {
            return Err(format!(
                "format {} is not the one this engine reads ({MIX_FORMAT})",
                file.format
            ));
        }
        Ok(file)
    }

    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// The mix the file describes, or what is wrong with it.
    pub fn to_mix(&self) -> Result<Mix, String> {
        let mut groups = Vec::new();
        for (name, group) in &self.groups {
            if !(0.0..=1.0).contains(&group.volume) {
                return Err(format!("group `{name}`: `volume` is 0 to 1"));
            }
            if !(group.near >= 0.0 && group.reach >= 0.0 && group.reach.is_finite())
                || (group.reach > 0.0 && group.near >= group.reach)
            {
                return Err(format!(
                    "group `{name}`: `near` and `reach` are pixels, `near` under `reach`"
                ));
            }
            let mut made = SoundGroup::new(name.clone())
                .volume(group.volume)
                .heard(group.near, group.reach);
            for &effect in &group.effects {
                made = made.effect(match effect {
                    MixEffect::Echo {
                        seconds,
                        feedback,
                        mix,
                    } => SoundEffect::Echo {
                        seconds,
                        feedback,
                        mix,
                    },
                    MixEffect::LowPass { hertz } => SoundEffect::LowPass { hertz },
                    MixEffect::HighPass { hertz } => SoundEffect::HighPass { hertz },
                });
            }
            groups.push(if group.parent.is_empty() {
                made
            } else {
                made.parent(group.parent.clone())
            });
        }
        let ducking = self
            .ducking
            .iter()
            .map(|r| {
                Ducking::new(r.lower.clone(), r.under.clone(), r.to).times(r.attack, r.release)
            })
            .collect();
        let clips = self.clips.clone().into_iter().collect();
        Mix::new(groups, clips)?.ducked(ducking)
    }
}

/// The mix `text` describes, or what is wrong with it.
pub fn read_mix(text: &str) -> Result<Mix, String> {
    MixFile::from_ron(text)?.to_mix()
}

/// The project's mix: the file's, or the plain one when there is none.
/// A file that does not read is told of and the plain mix is used.
pub fn project_mix(assets: &AssetServer) -> Mix {
    if !assets.exists(MIX_FILE) {
        return Mix::default();
    }
    assets
        .read_text(MIX_FILE)
        .map_err(|e| e.to_string())
        .and_then(|text| read_mix(&text))
        .unwrap_or_else(|e| {
            ember_core::log_warn!("⚠️  {MIX_FILE}: {e} (the groups are all at full volume)");
            Mix::default()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mix_file_reads() {
        let mix = read_mix(
            r#"(
                format: 1,
                groups: { "music": (volume: 0.8), "cave": (parent: "effects"), "ui": () },
                clips: { "sounds/voice/": "voice" },
            )"#,
        )
        .unwrap();
        assert_eq!(mix.group("music").unwrap().volume, 0.8);
        assert_eq!(
            mix.group("cave").unwrap().parent.as_deref(),
            Some("effects")
        );
        assert_eq!(
            mix.group_of(None, Some("sounds/voice/a.ogg"), false),
            "voice"
        );
        assert_eq!(read_mix("(format: 1)").unwrap(), Mix::default());
    }

    #[test]
    fn effects_and_ducking_read() {
        let mix = read_mix(
            r#"(
                format: 1,
                groups: { "cave": (parent: "effects", effects: [
                    Echo(seconds: 0.18, feedback: 0.35, mix: 0.3),
                    LowPass(hertz: 2400.0),
                ]) },
                ducking: [(lower: "music", under: "voice")],
            )"#,
        )
        .unwrap();
        assert_eq!(mix.group("cave").unwrap().effects.len(), 2);
        assert_eq!(mix.ducking(), [Ducking::new("music", "voice", 0.35)]);
        let wrong = |text: &str| read_mix(text).unwrap_err();
        let effect = |e: &str| {
            wrong(&format!(
                r#"(format: 1, groups: {{"a": (effects: [{e}])}})"#
            ))
        };
        assert!(effect("LowPass(hertz: 0.0)").contains("10 to 20000"));
        assert!(effect("Echo(seconds: 3.0, feedback: 0.0, mix: 0.0)").contains("0.01 to 2"));
        assert!(effect("Echo(seconds: 1.0, feedback: 1.0, mix: 0.0)").contains("0 to 0.95"));
        assert!(effect("Reverb()").contains("Reverb"));
        let duck = |r: &str| wrong(&format!("(format: 1, ducking: [({r})])"));
        assert!(duck(r#"lower: "music", under: "x""#).contains("no group `x`"));
        assert!(duck(r#"lower: "music", under: "music""#).contains("part of"));
        assert!(duck(r#"lower: "music", under: "voice", to: 2.0"#).contains("0 to 1"));
    }

    #[test]
    fn a_wrong_file_says_what_is_wrong() {
        let wrong = |text| read_mix(text).unwrap_err();
        assert!(wrong("(format: 2)").contains("format 2"));
        assert!(wrong(r#"(format: 1, group: {})"#).contains("group"));
        assert!(wrong(r#"(format: 1, groups: {"a": (volume: 2.0)})"#).contains("0 to 1"));
        assert!(wrong(r#"(format: 1, groups: {"a": (parent: "b")})"#).contains("no group `b`"));
        assert!(wrong(r#"(format: 1, groups: {"a": (loud: 1.0)})"#).contains("loud"));
    }
}
