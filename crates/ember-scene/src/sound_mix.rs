//! The mix file (ADR-157): a project's volume groups, as data.
//!
//! ```ron
//! (
//!     format: 1,
//!     groups: {
//!         "music": (volume: 0.8),
//!         "cave":  (parent: "effects", volume: 0.6),
//!     },
//!     clips: {
//!         "sounds/voice/": "voice",
//!         "sounds/drip.wav": "cave",
//!     },
//! )
//! ```

use ember_assets::AssetServer;
use ember_servers::{Mix, SoundGroup};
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
        let made = SoundGroup::new(name)
            .volume(group.volume)
            .heard(group.near, group.reach);
        groups.push(if group.parent.is_empty() {
            made
        } else {
            made.parent(group.parent)
        });
    }
    Mix::new(groups, file.clips.into_iter().collect())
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
    fn a_wrong_file_says_what_is_wrong() {
        let wrong = |text| read_mix(text).unwrap_err();
        assert!(wrong("(format: 2)").contains("format 2"));
        assert!(wrong(r#"(format: 1, group: {})"#).contains("group"));
        assert!(wrong(r#"(format: 1, groups: {"a": (volume: 2.0)})"#).contains("0 to 1"));
        assert!(wrong(r#"(format: 1, groups: {"a": (parent: "b")})"#).contains("no group `b`"));
        assert!(wrong(r#"(format: 1, groups: {"a": (loud: 1.0)})"#).contains("loud"));
    }
}
