//! The editor's own settings, per user and never in a game (v0.4
//! D7.3): `settings.json` in the editor's config folder
//! ([`crate::recent::config_dir`], next to the recent games, ADR-058).
//!
//! ```json
//! { "layout": { "left_width": 250, "left_shown": true, … } }
//! ```
//!
//! The file is one JSON object of sections. Each part of the editor
//! reads and writes its own key (`"layout"`: the docks); keys it does not
//! know are kept as they are when it writes the file back, so later
//! settings (the Play button's default, a theme file) can go in beside.
//! Reading is lenient: a missing, unreadable or broken file, or a bad
//! value, falls back to the defaults, never a crash. Writing is atomic
//! (a whole new file, renamed over the old one).

use crate::app::docks::DockLayout;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The file's name in the config folder.
pub const FILE: &str = "settings.json";

/// The settings file's content: its sections by key.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditorSettings {
    pub sections: Map<String, Value>,
}

impl EditorSettings {
    /// The file in `dir`: empty when missing or not a JSON object.
    pub fn load(dir: &Path) -> Self {
        let sections = std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        Self { sections }
    }

    /// Write the file in `dir` (made if missing), whole or not at all.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut text = serde_json::to_string_pretty(&Value::Object(self.sections.clone()))
            .map_err(std::io::Error::other)?;
        text.push('\n');
        ember_assets::storage::write_file(&dir.join(FILE), text.as_bytes())
    }

    /// The docks as saved, or the defaults.
    pub fn layout(&self) -> DockLayout {
        self.sections
            .get("layout")
            .map(DockLayout::from_json)
            .unwrap_or_default()
    }

    pub fn set_layout(&mut self, layout: &DockLayout) {
        self.sections.insert("layout".into(), layout.to_json());
    }

    /// Forget the docks' arrangement (View > Reset Layout).
    pub fn clear_layout(&mut self) {
        self.sections.remove("layout");
    }
}

/// Read `dir`'s file, set its layout to `layout` and write it back, the
/// other keys kept.
pub fn save_layout(dir: &Path, layout: &DockLayout) -> std::io::Result<()> {
    let mut s = EditorSettings::load(dir);
    s.set_layout(layout);
    s.save(dir)
}

/// Where the file is for a store in `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::docks::{BottomTab, DockSide};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ember-prefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_layout_round_trips_and_other_keys_stay() {
        let dir = temp("round");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            path_in(&dir),
            r#"{"play": {"default": "scene"}, "layout": {"left_width": 1}}"#,
        )
        .unwrap();
        let mut d = DockLayout::default();
        d.set_size(DockSide::Left, 333.0);
        d.open(crate::app::docks::DockPlace::Bottom(BottomTab::Shell));
        save_layout(&dir, &d).unwrap();
        let back = EditorSettings::load(&dir);
        assert_eq!(back.layout(), d);
        assert_eq!(back.sections["play"]["default"], "scene");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_broken_file_gives_the_defaults() {
        let dir = temp("broken");
        assert_eq!(EditorSettings::load(&dir).layout(), DockLayout::default());
        std::fs::create_dir_all(&dir).unwrap();
        for text in ["{ not json", "[1, 2]", r#"{"layout": 5}"#, ""] {
            std::fs::write(path_in(&dir), text).unwrap();
            assert_eq!(EditorSettings::load(&dir).layout(), DockLayout::default());
        }
        // Writing over a broken file makes a good one.
        save_layout(&dir, &DockLayout::default()).unwrap();
        assert!(EditorSettings::load(&dir).sections.contains_key("layout"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
