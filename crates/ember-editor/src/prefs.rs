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

    /// `section.key`, if it is there.
    fn value(&self, section: &str, key: &str) -> Option<&Value> {
        self.sections.get(section)?.get(key)
    }

    /// `general.play_default`: where the Play button and F5 play
    /// (`"editor"` when missing or not known).
    pub fn play_default(&self) -> PlayPlace {
        match self
            .value("general", "play_default")
            .and_then(Value::as_str)
        {
            Some("window") => PlayPlace::Window,
            _ => PlayPlace::Editor,
        }
    }

    /// `general.pause_on_scene_tab`: the game holds while the Scene tab
    /// is in front (true when missing).
    pub fn pause_on_scene_tab(&self) -> bool {
        self.value("general", "pause_on_scene_tab")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    /// `appearance.reduce_motion`: nothing animates (false when missing).
    pub fn reduce_motion(&self) -> bool {
        self.value("appearance", "reduce_motion")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

/// Where a game plays (`general.play_default`, v0.4 D7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayPlace {
    /// In the editor's scene view.
    #[default]
    Editor,
    /// In a window of its own (an `ember-player` process).
    Window,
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
    fn the_play_and_motion_settings_have_defaults_and_read_typed_values() {
        let read = |json: &str| EditorSettings {
            sections: match serde_json::from_str(json).unwrap() {
                Value::Object(m) => m,
                _ => unreachable!(),
            },
        };
        let none = read("{}");
        assert_eq!(none.play_default(), PlayPlace::Editor);
        assert!(none.pause_on_scene_tab());
        assert!(!none.reduce_motion());
        let set = read(
            r#"{"general": {"play_default": "window", "pause_on_scene_tab": false},
                "appearance": {"reduce_motion": true}}"#,
        );
        assert_eq!(set.play_default(), PlayPlace::Window);
        assert!(!set.pause_on_scene_tab());
        assert!(set.reduce_motion());
        // A wrong kind or an unknown word keeps the default.
        let odd = read(
            r#"{"general": {"play_default": "moon", "pause_on_scene_tab": "no"},
                "appearance": {"reduce_motion": 1}}"#,
        );
        assert_eq!(odd.play_default(), PlayPlace::Editor);
        assert!(odd.pause_on_scene_tab());
        assert!(!odd.reduce_motion());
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
