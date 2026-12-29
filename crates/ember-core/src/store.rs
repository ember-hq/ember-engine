//! Texts a host keeps between two runs of a game, where there is no
//! disk: a page's `localStorage`. `ember_assets::storage` puts a web
//! game's saves here.
//!
//! The runner gives the store with [`set_store`], as it gives the clock
//! and the console (`ember-render-macroquad` gives the page's
//! `localStorage`). Until then, nothing is stored: [`get`] finds nothing,
//! [`set`] and [`remove`] answer `false`. A desktop sets none, and keeps
//! its saves in files.

use std::sync::OnceLock;

/// What a host answers with. Nothing here may panic: a full or refused
/// store is `None` or `false`.
#[derive(Debug, Clone, Copy)]
pub struct Store {
    /// The text under a key, `None` when there is none.
    pub get: fn(key: &str) -> Option<String>,
    /// Keep a text under a key: whether it was kept.
    pub set: fn(key: &str, text: &str) -> bool,
    /// Forget a key: whether it is absent afterwards (a missing key is).
    pub remove: fn(key: &str) -> bool,
}

static STORE: OnceLock<Store> = OnceLock::new();

/// Keep texts in `store`. The first call wins; later ones change
/// nothing. A game may read its save first thing in `main`, so a host
/// calls this before that.
pub fn set_store(store: Store) {
    let _ = STORE.set(store);
}

/// The text under `key`, exactly as the host names it.
pub fn get(key: &str) -> Option<String> {
    STORE.get().and_then(|s| (s.get)(key))
}

/// Keep `text` under `key`. `true` on success.
pub fn set(key: &str, text: &str) -> bool {
    STORE.get().is_some_and(|s| (s.set)(key, text))
}

/// Forget `key`. `true` if it is absent afterwards.
pub fn remove(key: &str) -> bool {
    STORE.get().is_some_and(|s| (s.remove)(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the store is the program's, set once.
    #[test]
    fn nothing_is_stored_until_a_host_gives_a_store_and_the_first_one_wins() {
        assert_eq!(get("a"), None);
        assert!(!set("a", "x"));
        assert!(!remove("a"));

        set_store(Store {
            get: |key| Some(format!("first {key}")),
            set: |_, _| true,
            remove: |_| true,
        });
        set_store(Store {
            get: |_| None,
            set: |_, _| false,
            remove: |_| false,
        });
        assert_eq!(get("a").as_deref(), Some("first a"));
        assert!(set("a", "x"));
        assert!(remove("a"));
    }
}
