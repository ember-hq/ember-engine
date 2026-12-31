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
use serde::Deserialize;
use std::collections::BTreeMap;

/// The mix file, at the project's root.
pub const MIX_FILE: &str = "sound.emix";

/// The format this build reads.
const MIX_FORMAT: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    #[serde(default)]
    groups: BTreeMap<String, Group>,
    #[serde(default)]
    clips: BTreeMap<String, String>,
    #[serde(default)]
    ducking: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    lower: String,
    under: String,
    #[serde(default = "ducked")]
    to: f32,
    #[serde(default = "attack")]
    attack: f32,
    #[serde(default = "release")]
    release: f32,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Effect {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    #[serde(default = "full")]
    volume: f32,
    #[serde(default)]
    parent: String,
    #[serde(default)]
    near: f32,
    #[serde(default)]
    reach: f32,
    #[serde(default)]
    effects: Vec<Effect>,
}

fn full() -> f32 {
    1.0
}

/// The mix `text` describes, or what is wrong with it.
pub fn read_mix(text: &str) -> Result<Mix, String> {
    let file: File = ron::from_str(text).map_err(|e| e.to_string())?;
    if file.format != MIX_FORMAT {
        return Err(format!(
            "format {} is not the one this engine reads ({MIX_FORMAT})",
            file.format
        ));
    }
    let mut groups = Vec::new();
    for (name, group) in file.groups {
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
        let mut made = SoundGroup::new(name)
            .volume(group.volume)
            .heard(group.near, group.reach);
        for effect in group.effects {
            made = made.effect(match effect {
                Effect::Echo {
                    seconds,
                    feedback,
                    mix,
                } => SoundEffect::Echo {
                    seconds,
                    feedback,
                    mix,
                },
                Effect::LowPass { hertz } => SoundEffect::LowPass { hertz },
                Effect::HighPass { hertz } => SoundEffect::HighPass { hertz },
            });
        }
        groups.push(if group.parent.is_empty() {
            made
        } else {
            made.parent(group.parent)
        });
    }
    let ducking = file
        .ducking
        .into_iter()
        .map(|r| Ducking::new(r.lower, r.under, r.to).times(r.attack, r.release))
        .collect();
    Mix::new(groups, file.clips.into_iter().collect())?.ducked(ducking)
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
