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

    /// Save the docks' arrangement; the section's other keys (such as
    /// `remember`) stay.
    pub fn set_layout(&mut self, layout: &DockLayout) {
        let Value::Object(docks) = layout.to_json() else {
            return;
        };
        let section = self.section_mut("layout");
        for (k, v) in docks {
            section.insert(k, v);
        }
    }

    /// Forget the docks' arrangement (View > Reset Layout); `remember`
    /// stays.
    pub fn clear_layout(&mut self) {
        let remember = self.get("layout", REMEMBER).cloned();
        self.sections.remove("layout");
        if let Some(r) = remember {
            self.set("layout", REMEMBER, r);
        }
    }

    // --- Editor Settings (v0.4 D7.7) -----------------------------------

    /// The value of `key` in `section`, if the file has it.
    pub fn get(&self, section: &str, key: &str) -> Option<&Value> {
        self.sections.get(section)?.get(key)
    }

    /// Set `key` in `section` (made, or replaced if it was not an
    /// object); the section's other keys stay.
    pub fn set(&mut self, section: &str, key: &str, value: impl Into<Value>) {
        self.section_mut(section).insert(key.into(), value.into());
    }

    fn section_mut(&mut self, section: &str) -> &mut Map<String, Value> {
        let slot = self
            .sections
            .entry(section.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        match slot {
            Value::Object(m) => m,
            _ => unreachable!("made an object above"),
        }
    }

    fn flag(&self, section: &str, key: &str, fallback: bool) -> bool {
        self.get(section, key)
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    }

    /// `plugins.libraries`: the folders the Plugins dialog offers plugins
    /// from (ADR-144), each holding plugin folders. None by default.
    pub fn plugin_libraries(&self) -> Vec<PathBuf> {
        self.get("plugins", "libraries")
            .and_then(Value::as_array)
            .map(|dirs| {
                dirs.iter()
                    .filter_map(Value::as_str)
                    // Written by hand too: `~` is the home folder, and
                    // a path from nowhere in particular names no folder.
                    .map(crate::app::start::expand_home)
                    .filter(|d| d.is_absolute())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Set the folders plugins are offered from, in order, each once.
    pub fn set_plugin_libraries(&mut self, dirs: &[PathBuf]) {
        let mut seen: Vec<String> = Vec::new();
        for dir in dirs {
            let dir = dir.to_string_lossy().into_owned();
            if !dir.trim().is_empty() && !seen.contains(&dir) {
                seen.push(dir);
            }
        }
        self.set("plugins", "libraries", seen);
    }

    /// `help.last_seen_version`: the editor version whose What's new
    /// was shown (D13, ADR-117).
    pub fn help_last_seen_version(&self) -> Option<&str> {
        self.get("help", "last_seen_version")
            .and_then(Value::as_str)
    }

    pub fn set_help_last_seen_version(&mut self, version: &str) {
        self.set("help", "last_seen_version", version);
    }

    /// `general.play_default`: where the Play button (F5) runs the game.
    pub fn play_default(&self) -> PlayDefault {
        match self.get("general", "play_default").and_then(Value::as_str) {
            Some("window") => PlayDefault::Window,
            _ => PlayDefault::Editor,
        }
    }

    pub fn set_play_default(&mut self, play: PlayDefault) {
        self.set("general", "play_default", play.key());
    }

    /// `general.pause_on_scene_tab`: the game waits while the Scene tab
    /// is in front (on unless turned off).
    pub fn pause_on_scene_tab(&self) -> bool {
        self.flag("general", "pause_on_scene_tab", true)
    }

    pub fn set_pause_on_scene_tab(&mut self, on: bool) {
        self.set("general", "pause_on_scene_tab", on);
    }

    /// `general.clear_output_on_play`: each Play clears the Output
    /// instead of adding a divider after the lines before (off unless
    /// turned on).
    pub fn clear_output_on_play(&self) -> bool {
        self.flag("general", "clear_output_on_play", false)
    }

    pub fn set_clear_output_on_play(&mut self, on: bool) {
        self.set("general", "clear_output_on_play", on);
    }

    /// `general.autosave`: recovery copies of unsaved work are kept (on
    /// unless turned off, D9).
    pub fn autosave(&self) -> bool {
        self.flag("general", "autosave", true)
    }

    pub fn set_autosave(&mut self, on: bool) {
        self.set("general", "autosave", on);
    }

    /// `general.autosave_seconds`: how often (default
    /// [`DEFAULT_AUTOSAVE_SECONDS`], kept between 5 and 600).
    pub fn autosave_seconds(&self) -> u32 {
        self.get("general", "autosave_seconds")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_AUTOSAVE_SECONDS, |s| s.clamp(5, 600) as u32)
    }

    pub fn set_autosave_seconds(&mut self, seconds: u32) {
        self.set("general", "autosave_seconds", seconds.clamp(5, 600));
    }

    /// `appearance.reduce_motion`: fewer animations (off unless turned
    /// on).
    pub fn reduce_motion(&self) -> bool {
        self.flag("appearance", "reduce_motion", false)
    }

    pub fn set_reduce_motion(&mut self, on: bool) {
        self.set("appearance", "reduce_motion", on);
    }

    /// `appearance.theme`: the editor's colours.
    pub fn theme_choice(&self) -> ThemeChoice {
        match self.get("appearance", "theme").and_then(Value::as_str) {
            Some("ember-light") => ThemeChoice::EmberLight,
            Some("file") => ThemeChoice::File,
            _ => ThemeChoice::EmberDark,
        }
    }

    pub fn set_theme_choice(&mut self, theme: ThemeChoice) {
        self.set("appearance", "theme", theme.key());
    }

    /// `appearance.accent`: the accent colour as `#RRGGBB`, when one
    /// was picked (else the theme's own).
    pub fn accent(&self) -> Option<&str> {
        self.get("appearance", "accent").and_then(Value::as_str)
    }

    pub fn set_accent(&mut self, hex: Option<&str>) {
        match hex {
            Some(h) => self.set("appearance", "accent", h),
            None => {
                if let Some(Value::Object(m)) = self.sections.get_mut("appearance") {
                    m.remove("accent");
                }
            }
        }
    }

    // --- Put back the defaults -----------------------------------------

    /// The General page shows its defaults: Play in the editor, pause
    /// on the Scene tab, the Output's lines kept.
    pub fn general_is_default(&self) -> bool {
        self.play_default() == PlayDefault::default()
            && self.pause_on_scene_tab()
            && !self.clear_output_on_play()
            && self.autosave()
            && self.autosave_seconds() == DEFAULT_AUTOSAVE_SECONDS
    }

    /// The General page's keys taken out of the file, so its settings
    /// are the defaults again; other keys stay.
    pub fn reset_general(&mut self) {
        self.forget("general", &GENERAL_KEYS);
    }

    /// The Appearance page shows its defaults: Ember Dark with its own
    /// accent, and all the motion.
    pub fn appearance_is_default(&self) -> bool {
        self.theme_choice() == ThemeChoice::default()
            && self.accent().is_none()
            && !self.reduce_motion()
    }

    /// The Appearance page's keys taken out of the file (the theme file
    /// itself stays on disk); other keys stay.
    pub fn reset_appearance(&mut self) {
        self.forget("appearance", &APPEARANCE_KEYS);
    }

    /// Take `keys` out of `section`, and the section out of the file
    /// when nothing is left in it (or it was not an object): a default
    /// is a key the file does not have.
    fn forget(&mut self, section: &str, keys: &[&str]) {
        let empty = match self.sections.get_mut(section) {
            Some(Value::Object(m)) => {
                for k in keys {
                    m.remove(*k);
                }
                m.is_empty()
            }
            Some(_) => true,
            None => false,
        };
        if empty {
            self.sections.remove(section);
        }
    }

    /// `layout.remember`: the docks come back as they were left (on
    /// unless turned off).
    pub fn remember_layout(&self) -> bool {
        self.flag("layout", REMEMBER, true)
    }

    pub fn set_remember_layout(&mut self, on: bool) {
        self.set("layout", REMEMBER, on);
    }
}

/// The key of the docks' "remember the layout" switch, in `layout`.
const REMEMBER: &str = "remember";

/// The General page's keys, in `general`.
const GENERAL_KEYS: [&str; 5] = [
    "play_default",
    "pause_on_scene_tab",
    "clear_output_on_play",
    "autosave",
    "autosave_seconds",
];

/// Seconds between recovery copies unless the settings say otherwise.
pub const DEFAULT_AUTOSAVE_SECONDS: u32 = 30;

/// The Appearance page's keys, in `appearance`.
const APPEARANCE_KEYS: [&str; 3] = ["theme", "accent", "reduce_motion"];

/// Where the Play button runs the game (`general.play_default`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayDefault {
    /// In the editor's Game tab.
    #[default]
    Editor,
    /// In a window of its own.
    Window,
}

impl PlayDefault {
    /// Its value in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::Window => "window",
        }
    }
}

/// The editor's colours (`appearance.theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    EmberDark,
    EmberLight,
    /// The user's `theme.json` in the editor's config folder.
    File,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::EmberDark, Self::EmberLight, Self::File];

    /// Its value in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::EmberDark => "ember-dark",
            Self::EmberLight => "ember-light",
            Self::File => "file",
        }
    }
}

/// Read `dir`'s settings, change them with `f` and write them back, the
/// other keys kept.
pub fn update(dir: &Path, f: impl FnOnce(&mut EditorSettings)) -> std::io::Result<()> {
    let mut s = EditorSettings::load(dir);
    f(&mut s);
    s.save(dir)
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
    fn library_folders_written_by_hand_are_whole_paths() {
        let dir = temp("libraries");
        std::fs::create_dir_all(&dir).unwrap();
        let whole = dir.join("kits");
        let text = serde_json::json!({
            "plugins": {"libraries": [whole, "~/ember-plugins", "kits/here", "  "]}
        });
        std::fs::write(path_in(&dir), text.to_string()).unwrap();
        let found = EditorSettings::load(&dir).plugin_libraries();
        // The home folder's `~` is read; a path from nowhere is not.
        let mut want = vec![whole];
        if let Some(home) = crate::project::home_dir() {
            want.push(home.join("ember-plugins"));
        }
        assert_eq!(found, want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_settings_keys_round_trip_beside_the_layout() {
        let dir = temp("keys");
        let s = EditorSettings::load(&dir);
        assert_eq!(s.play_default(), PlayDefault::Editor);
        assert!(s.pause_on_scene_tab());
        assert!(!s.clear_output_on_play());
        assert!(!s.reduce_motion());
        assert_eq!(s.theme_choice(), ThemeChoice::EmberDark);
        assert_eq!(s.accent(), None);
        assert!(s.remember_layout());
        update(&dir, |s| {
            s.set_play_default(PlayDefault::Window);
            s.set_pause_on_scene_tab(false);
            s.set_clear_output_on_play(true);
            s.set_reduce_motion(true);
            s.set_theme_choice(ThemeChoice::File);
            s.set_accent(Some("#7C9CFF"));
            s.set_remember_layout(false);
        })
        .unwrap();
        save_layout(&dir, &DockLayout::default()).unwrap();
        let back = EditorSettings::load(&dir);
        assert_eq!(back.play_default(), PlayDefault::Window);
        assert!(!back.pause_on_scene_tab());
        assert!(back.clear_output_on_play());
        assert!(back.reduce_motion());
        assert_eq!(back.theme_choice(), ThemeChoice::File);
        assert_eq!(back.accent(), Some("#7C9CFF"));
        assert!(!back.remember_layout(), "saving the docks keeps the switch");
        assert_eq!(back.sections["general"]["play_default"], "window");
        assert_eq!(back.sections["appearance"]["theme"], "file");
        // Reset Layout forgets the docks, not the switch.
        let mut back = back;
        back.clear_layout();
        assert!(!back.remember_layout());
        assert_eq!(back.layout(), DockLayout::default());
        back.set_accent(None);
        assert_eq!(back.accent(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn putting_back_a_page_takes_its_keys_out_and_leaves_the_rest() {
        let mut s = EditorSettings::default();
        assert!(s.general_is_default() && s.appearance_is_default());
        s.set_play_default(PlayDefault::Window);
        s.set_clear_output_on_play(true);
        s.set("general", "later", "kept");
        s.set_theme_choice(ThemeChoice::File);
        s.set_accent(Some("#7C9CFF"));
        s.set_reduce_motion(true);
        s.set_remember_layout(false);
        s.set_layout(&DockLayout::default());
        assert!(!s.general_is_default() && !s.appearance_is_default());

        s.reset_appearance();
        assert!(s.appearance_is_default());
        assert!(!s.sections.contains_key("appearance"), "sparse: no section");
        assert!(!s.general_is_default(), "General is not touched");
        assert!(!s.remember_layout(), "Layout is not touched");

        s.reset_general();
        assert!(s.general_is_default());
        assert_eq!(
            s.sections["general"],
            serde_json::json!({ "later": "kept" }),
            "a key it does not know stays"
        );
        assert!(s.sections.contains_key("layout"));
        // A default written out in full counts as the default.
        s.set_pause_on_scene_tab(true);
        assert!(s.general_is_default());
        // A broken section goes.
        s.sections.insert("appearance".into(), Value::from(7));
        s.reset_appearance();
        assert!(!s.sections.contains_key("appearance"));
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let dir = temp("bad-keys");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            path_in(&dir),
            r#"{"general": {"play_default": 3, "pause_on_scene_tab": "yes"},
                "appearance": 7, "layout": {"remember": null}}"#,
        )
        .unwrap();
        let mut s = EditorSettings::load(&dir);
        assert_eq!(s.play_default(), PlayDefault::Editor);
        assert!(s.pause_on_scene_tab());
        assert_eq!(s.theme_choice(), ThemeChoice::EmberDark);
        assert!(s.remember_layout());
        // Writing into a section that is not an object makes one.
        s.set_reduce_motion(true);
        assert!(s.reduce_motion());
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

    #[test]
    fn autosave_defaults_on_every_thirty_seconds_and_keeps_its_bounds() {
        let mut s = EditorSettings::default();
        assert!(s.autosave());
        assert_eq!(s.autosave_seconds(), 30);
        s.set_autosave(false);
        s.set_autosave_seconds(1);
        assert!(!s.autosave());
        assert_eq!(s.autosave_seconds(), 5);
        s.set_autosave_seconds(100_000);
        assert_eq!(s.autosave_seconds(), 600);
        assert!(!s.general_is_default());
        s.reset_general();
        assert!(s.autosave() && s.general_is_default());
    }
}
