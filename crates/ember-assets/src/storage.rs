//! Cross-platform key/value storage for saves (ADR-058).
//!
//! One API, two backends:
//!
//! - **Native**: one file per key, `<dir>/<key>.ron`. `dir` is the
//!   working directory for [`Storage::new`], the one given to
//!   [`Storage::in_dir`], or the user's save folder for
//!   [`Storage::for_game`] (see [`saves_dir`]). The namespace is not part of the file name:
//!   games keep their files apart by directory.
//! - **Web** (`wasm32`): the browser's `localStorage`, key
//!   `"{namespace}:{key}"` (several games share one itch.io origin). This
//!   crate imports no JavaScript: the host gives the store
//!   ([`ember_core::store`]) before `main`. macroquad's goes through the
//!   miniquad plugin `crates/ember-assets/web/ember_storage.js`, which the
//!   page loads after `mq_js_bundle.js`. `dir` is ignored.
//!
//! Values are strings; [`Storage::load`] / [`Storage::save`] go through
//! RON. Every call is best-effort: a failure reads as `None` / `false`,
//! never a panic, so a broken save never stops a game.
//!
//! A key is 1–64 ASCII letters, digits, `-`, `_` or `.`, not starting with
//! `.` (it becomes a file name on native). Any other key reads as missing
//! and fails to write, on both targets.
//!
//! ```ignore
//! use ember_assets::storage::Storage;
//!
//! let store = Storage::new("accretion");          // web: "accretion:save"
//! let game: Game = store.load("save").unwrap_or_default();
//! store.save("save", &game);                      // native: ./save.ron
//! ```

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Longest key accepted, in bytes.
pub const MAX_KEY_LEN: usize = 64;

/// A namespaced key/value store: a game's saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    namespace: String,
    dir: PathBuf,
}

impl Storage {
    /// A store for `namespace` (the game's slug). Native files go in the
    /// working directory.
    pub fn new(namespace: &str) -> Self {
        Self::in_dir(namespace, ".")
    }

    /// A store whose native files go in `dir` (created on the first
    /// write). On the web `dir` is ignored.
    pub fn in_dir(namespace: &str, dir: impl Into<PathBuf>) -> Self {
        Self {
            namespace: namespace.to_owned(),
            dir: dir.into(),
        }
    }

    /// A game's saves: namespace `slug`, native files in
    /// [`saves_dir`]`(slug)` (made on the first write). What
    /// `ember-player` and the editor's Play give a game's scripts (U1).
    pub fn for_game(slug: &str) -> Self {
        Self::in_dir(slug, saves_dir(slug))
    }

    /// The namespace given at construction.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// The native directory (unused on the web).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The `localStorage` key used on the web: `"{namespace}:{key}"`.
    pub fn web_key(&self, key: &str) -> String {
        format!("{}:{key}", self.namespace)
    }

    /// The native file of `key`: `<dir>/<key>.ron`, or `None` for an
    /// invalid key.
    pub fn path(&self, key: &str) -> Option<PathBuf> {
        is_valid_key(key).then(|| self.dir.join(format!("{key}.ron")))
    }

    /// The stored string, or `None` if missing, unreadable or the key is
    /// invalid.
    pub fn get(&self, key: &str) -> Option<String> {
        if !is_valid_key(key) {
            return None;
        }
        backend::get(self, key)
    }

    /// Store `value` under `key`. `true` on success.
    pub fn set(&self, key: &str, value: &str) -> bool {
        is_valid_key(key) && backend::set(self, key, value)
    }

    /// Delete `key`. `true` if the key is absent afterwards (removing a
    /// missing key succeeds); `false` on an error or an invalid key.
    pub fn remove(&self, key: &str) -> bool {
        is_valid_key(key) && backend::remove(self, key)
    }

    /// Whether `key` holds a value.
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Read `key` as RON. `None` if missing or not a valid `T`.
    pub fn load<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        ron::from_str(&self.get(key)?).ok()
    }

    /// Write `value` to `key` as (pretty) RON. `true` on success.
    pub fn save<T: Serialize>(&self, key: &str, value: &T) -> bool {
        match ron::ser::to_string_pretty(
            value,
            ron::ser::PrettyConfig::default().new_line("\n".into()),
        ) {
            Ok(text) => self.set(key, &text),
            Err(_) => false,
        }
    }
}

/// Whether `key` can be stored: 1–[`MAX_KEY_LEN`] ASCII letters, digits,
/// `-`, `_` or `.`, not starting with `.`.
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && !key.starts_with('.')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Where a game's native saves go: `$EMBER_SAVE_HOME/<slug>` if that is
/// set, else the platform's data folder: `~/Library/Application
/// Support/Ember/saves/<slug>` on macOS and iOS (on iOS `~` is the app's
/// own container, where only `Library/` and `Documents/` can be written),
/// `%APPDATA%\Ember\saves\<slug>` on Windows, the app's private files
/// folder on Android (`/data/data/<package>/files/ember/saves/<slug>`:
/// it has no `HOME`), and `$XDG_DATA_HOME/ember/saves/<slug>` (or
/// `~/.local/share/ember/saves/<slug>`) elsewhere. A `slug` that is not
/// a valid key goes under `invalid` so it never escapes the folder.
pub fn saves_dir(slug: &str) -> PathBuf {
    let slug = if is_valid_key(slug) { slug } else { "invalid" };
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(home) = var("EMBER_SAVE_HOME") {
        return PathBuf::from(home).join(slug);
    }
    let package = if cfg!(target_os = "android") {
        android_package()
    } else {
        None
    };
    data_folder(std::env::consts::OS, &var, package.as_deref())
        .join("saves")
        .join(slug)
}

/// The folder `saves/` goes in, on the platform `os` (as
/// `std::env::consts::OS` names it), with the environment `var` and, on
/// Android, the app's package name. Pure, so every platform is tested
/// on any.
fn data_folder(
    os: &str,
    var: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    android_package: Option<&str>,
) -> PathBuf {
    let home = var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map(PathBuf::from);
    match os {
        "macos" | "ios" => home
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/Ember"),
        "windows" => var("APPDATA")
            .map(PathBuf::from)
            .or(home)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Ember"),
        "android" => match android_package {
            Some(package) => PathBuf::from("/data/data")
                .join(package)
                .join("files/ember"),
            None => home.unwrap_or_else(|| PathBuf::from(".")).join("ember"),
        },
        _ => var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from(".local/share"))
            .join("ember"),
    }
}

/// The running app's package name, read from `/proc/self/cmdline` (an
/// Android app's process is named after it; a second process of the
/// same app adds `:name`).
fn android_package() -> Option<String> {
    let line = std::fs::read("/proc/self/cmdline").ok()?;
    package_of(&line)
}

/// The package in a `/proc/self/cmdline`: its first word, up to a `:`.
fn package_of(cmdline: &[u8]) -> Option<String> {
    let first = cmdline.split(|b| *b == 0).next()?;
    let name = String::from_utf8_lossy(first);
    let name = name.split(':').next()?.trim();
    let valid = !name.is_empty()
        && name.contains('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'));
    valid.then(|| name.to_string())
}

/// Write `bytes` to `path` whole or not at all: into a file beside it,
/// then renamed over it, so a crash or a full disk leaves the old one.
/// A link is followed; the file keeps its permissions.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let written = std::fs::write(&temp, bytes).and_then(|()| {
        if let Ok(old) = std::fs::metadata(&path) {
            std::fs::set_permissions(&temp, old.permissions())?;
        }
        std::fs::rename(&temp, &path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

// ─── Native: one RON file per key ───────────────────────────────────────

#[cfg(not(target_arch = "wasm32"))]
mod backend {
    use super::Storage;

    pub fn get(store: &Storage, key: &str) -> Option<String> {
        std::fs::read_to_string(store.path(key)?).ok()
    }

    pub fn set(store: &Storage, key: &str, value: &str) -> bool {
        let Some(path) = store.path(key) else {
            return false;
        };
        if !store.dir.as_os_str().is_empty() && std::fs::create_dir_all(&store.dir).is_err() {
            return false;
        }
        super::write_file(&path, value.as_bytes()).is_ok()
    }

    pub fn remove(store: &Storage, key: &str) -> bool {
        let Some(path) = store.path(key) else {
            return false;
        };
        match std::fs::remove_file(path) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    }
}

// ─── Web: the store the host gives ──────────────────────────────────────

/// Built for the tests too, which play a page on the desktop.
#[cfg(any(target_arch = "wasm32", test))]
mod hosted {
    use ember_core::store;

    use super::Storage;

    pub fn get(store: &Storage, key: &str) -> Option<String> {
        store::get(&store.web_key(key))
    }

    pub fn set(store: &Storage, key: &str, value: &str) -> bool {
        store::set(&store.web_key(key), value)
    }

    pub fn remove(store: &Storage, key: &str) -> bool {
        store::remove(&store.web_key(key))
    }
}

#[cfg(target_arch = "wasm32")]
use hosted as backend;

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| OsString::from(v))
        }
    }

    // One test: the host's store is the program's, set once.
    #[test]
    fn a_page_keeps_saves_under_the_same_keys_as_ever() {
        use std::collections::BTreeMap;
        use std::sync::Mutex;
        static PAGE: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

        // Before the host gives its store: nothing stored, no panic.
        let store = Storage::new("my-game");
        assert_eq!(hosted::get(&store, "save"), None);
        assert!(!hosted::set(&store, "save", "(level: 1)"));
        assert!(!hosted::remove(&store, "save"));

        ember_core::store::set_store(ember_core::store::Store {
            get: |key| PAGE.lock().unwrap().get(key).cloned(),
            set: |key, text| {
                PAGE.lock().unwrap().insert(key.into(), text.into());
                true
            },
            remove: |key| {
                PAGE.lock().unwrap().remove(key);
                true
            },
        });
        assert_eq!(hosted::get(&store, "save"), None);
        assert!(hosted::set(&store, "save", "(level: 1)"));
        assert!(hosted::set(
            &Storage::in_dir("other", "x"),
            "best-times",
            "[]"
        ));
        // Players' saves are under these names: another one loses them.
        let keys: Vec<String> = PAGE.lock().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["my-game:save", "other:best-times"]);
        assert_eq!(hosted::get(&store, "save").as_deref(), Some("(level: 1)"));
        assert!(hosted::remove(&store, "save"));
        assert_eq!(hosted::get(&store, "save"), None);
    }

    #[test]
    fn each_platform_has_its_data_folder() {
        let home = env(&[("HOME", "/h")]);
        assert_eq!(
            data_folder("macos", &home, None),
            PathBuf::from("/h/Library/Application Support/Ember")
        );
        assert_eq!(
            data_folder("linux", &home, None),
            PathBuf::from("/h/.local/share/ember")
        );
        let xdg = env(&[("HOME", "/h"), ("XDG_DATA_HOME", "/x")]);
        assert_eq!(data_folder("linux", &xdg, None), PathBuf::from("/x/ember"));
        let win = env(&[("USERPROFILE", "C:/u"), ("APPDATA", "C:/a")]);
        assert_eq!(
            data_folder("windows", &win, None),
            PathBuf::from("C:/a/Ember")
        );
    }

    #[test]
    fn ios_saves_in_the_containers_library() {
        // Only Library/, Documents/ and tmp/ of the container are writable.
        let home = env(&[("HOME", "/var/mobile/Containers/Data/Application/ID")]);
        assert_eq!(
            data_folder("ios", &home, None),
            PathBuf::from(
                "/var/mobile/Containers/Data/Application/ID/Library/Application Support/Ember"
            )
        );
    }

    #[test]
    fn android_saves_in_the_apps_files_folder() {
        let none = env(&[]);
        assert_eq!(
            data_folder("android", &none, Some("rs.ember.butterpaws")),
            PathBuf::from("/data/data/rs.ember.butterpaws/files/ember")
        );
        // No package found: never the root of the disk.
        assert_eq!(
            data_folder("android", &none, None),
            PathBuf::from("./ember")
        );
    }

    #[test]
    fn the_package_is_the_first_word_of_the_command_line() {
        assert_eq!(
            package_of(b"rs.ember.butterpaws\0\0\0"),
            Some("rs.ember.butterpaws".into())
        );
        assert_eq!(
            package_of(b"rs.ember.butterpaws:music\0"),
            Some("rs.ember.butterpaws".into())
        );
        // Not a package: a plain program, a path, nothing.
        assert_eq!(package_of(b"ember-player\0game\0"), None);
        assert_eq!(package_of(b"/system/bin/app_process\0"), None);
        assert_eq!(package_of(b""), None);
    }
}
