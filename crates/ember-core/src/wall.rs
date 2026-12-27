//! The wall clock: seconds since 1970, for time that goes on while the
//! game is closed (v0.5 H3, ADR-123: a sapling grows while the player is
//! away).
//!
//! Natively it is `SystemTime`. On the web (`wasm32`) `SystemTime`
//! panics, so the runner installs the page's clock with [`set_clock`]
//! (`ember-render-macroquad` gives miniquad's `date::now`, the page's
//! `Date.now()`); until then [`now`] is `None`. The player can move the
//! clock: a game should treat a time earlier than a saved one as no
//! time at all.

use std::sync::OnceLock;

static CLOCK: OnceLock<fn() -> f64> = OnceLock::new();

/// Use `clock` (seconds since 1970) instead of the built-in one. The
/// first call wins; later ones change nothing.
pub fn set_clock(clock: fn() -> f64) {
    let _ = CLOCK.set(clock);
}

/// Seconds since 1970 (UTC), or `None` when this platform has no clock
/// (the web, before the runner set one).
pub fn now() -> Option<f64> {
    if let Some(clock) = CLOCK.get() {
        return Some(clock());
    }
    system_now()
}

#[cfg(not(target_arch = "wasm32"))]
fn system_now() -> Option<f64> {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs_f64())
}

#[cfg(target_arch = "wasm32")]
fn system_now() -> Option<f64> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_wall_clock_is_after_2025() {
        // 2025-01-01T00:00:00Z.
        assert!(super::now().unwrap() > 1_735_689_600.0);
    }
}
