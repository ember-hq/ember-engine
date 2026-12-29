//! What the page gives the crates every host shares: the clock, the
//! console, the saves' store and the gamepads. Those crates import no
//! JavaScript themselves; they ask what the host gave them. On this host
//! it comes from miniquad and from the plugins `ember_storage.js` and
//! `ember_platform.js`.
//!
//! **When.** A game may read its save in `main`, before it opens a
//! window (with `run_window` it must: the game is built first), and one
//! that finds no save starts a new one over it. So the hooks do not wait
//! for the window: the page's loader asks for each plugin's
//! `*_crate_version` before it calls `main` (`init_plugins` in
//! `mq_js_bundle.js`), and those functions install the hooks. Every way
//! into a window installs them too, should a page have a loader of its
//! own.

/// The version of `ember_storage.js`, which declares the same number
/// (checked by a test).
#[cfg(any(target_arch = "wasm32", test))]
const STORAGE_PLUGIN_VERSION: u32 = 2;

/// Give the shared crates what the page has, once; harmless again.
/// Natively nothing is installed: they have the system's own.
pub(crate) fn install_hooks() {
    #[cfg(target_arch = "wasm32")]
    {
        // `Instant` and `SystemTime` panic in a page (ADR-099): both
        // clocks are its `Date.now()`, to the millisecond.
        ember_core::perf::set_clock(macroquad::miniquad::date::now);
        ember_core::wall::set_clock(macroquad::miniquad::date::now);
        // `println!` and `eprintln!` write nowhere there.
        ember_core::log::set_sink(to_console);
        ember_core::store::set_store(ember_core::store::Store {
            get: local_storage::get,
            set: local_storage::set,
            remove: local_storage::remove,
        });
        ember_gamepads::set_source(ember_gamepads::PadSource {
            read: pads::read,
            rumble: pads::rumble,
        });
    }
}

/// Read by miniquad's `init_plugins` and compared with the `version` of
/// `ember_storage.js`. See the top of this file for the hooks, and
/// ADR-058 for how it reaches the final wasm's exports.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn ember_storage_crate_version() -> u32 {
    install_hooks();
    STORAGE_PLUGIN_VERSION
}

/// A line to the page's console, at its level.
#[cfg(target_arch = "wasm32")]
fn to_console(level: ember_core::log::Level, line: &str) {
    use ember_core::log::Level;
    use macroquad::logging::{error, info, warn};
    // miniquad hands the line over as a C string: a NUL would panic.
    let clean;
    let line = if line.contains('\0') {
        clean = line.replace('\0', "\u{FFFD}");
        clean.as_str()
    } else {
        line
    };
    match level {
        Level::Info => {
            info!("{}", line);
        }
        Level::Warn => {
            warn!("{}", line);
        }
        Level::Error => {
            error!("{}", line);
        }
    }
}

/// The page's `localStorage`, through `ember_storage.js` (ADR-058).
#[cfg(target_arch = "wasm32")]
mod local_storage {
    use std::ffi::CString;

    // Provided by `ember_storage.js` (strings are NUL-terminated UTF-8).
    unsafe extern "C" {
        /// Byte length of the value, or -1 if missing / on error.
        fn ember_storage_len(key: *const u8) -> i32;
        /// Copies the value (+ NUL) into `out`; bytes written, -1 on error.
        fn ember_storage_get(key: *const u8, out: *mut u8, out_len: usize) -> i32;
        /// 0 on success, -1 on error (quota, private mode).
        fn ember_storage_set(key: *const u8, value: *const u8) -> i32;
        /// 0 on success, -1 on error.
        fn ember_storage_remove(key: *const u8) -> i32;
    }

    pub fn get(key: &str) -> Option<String> {
        let key = CString::new(key).ok()?;
        let len = unsafe { ember_storage_len(key.as_ptr() as *const u8) };
        if len < 0 {
            return None;
        }
        let cap = len as usize + 1;
        let mut buf = vec![0u8; cap];
        let n = unsafe { ember_storage_get(key.as_ptr() as *const u8, buf.as_mut_ptr(), cap) };
        if n < 0 {
            return None;
        }
        buf.truncate(n as usize);
        String::from_utf8(buf).ok()
    }

    pub fn set(key: &str, value: &str) -> bool {
        let (Ok(key), Ok(value)) = (CString::new(key), CString::new(value)) else {
            return false;
        };
        unsafe { ember_storage_set(key.as_ptr() as *const u8, value.as_ptr() as *const u8) == 0 }
    }

    pub fn remove(key: &str) -> bool {
        let Ok(key) = CString::new(key) else {
            return false;
        };
        unsafe { ember_storage_remove(key.as_ptr() as *const u8) == 0 }
    }
}

/// Bytes per pad from `ember_platform_pads`: a button mask, then six
/// `f32` (left x, y, right x, y, left trigger, right trigger),
/// little-endian.
#[cfg(any(target_arch = "wasm32", test))]
const PAD_BYTES: usize = 28;

/// The pads in `bytes`, [`PAD_BYTES`] each, with `names` one per line.
#[cfg(any(target_arch = "wasm32", test))]
fn pads_of(bytes: &[u8], names: &str) -> Vec<ember_gamepads::Pad> {
    use glam::Vec2;
    let mut names = names.split('\n');
    let (pads, _) = bytes.as_chunks::<PAD_BYTES>();
    pads.iter()
        .map(|pad| {
            let word = |k: usize| [pad[k], pad[k + 1], pad[k + 2], pad[k + 3]];
            let f = |k: usize| f32::from_le_bytes(word(4 + 4 * k));
            ember_gamepads::Pad {
                name: names.next().unwrap_or_default().to_string(),
                down: ember_gamepads::standard_buttons(u32::from_le_bytes(word(0))),
                left: Vec2::new(f(0), f(1)),
                right: Vec2::new(f(2), f(3)),
                left_trigger: f(4),
                right_trigger: f(5),
            }
        })
        .collect()
}

/// The page's Gamepad API, through `ember_platform.js` (ADR-095).
#[cfg(target_arch = "wasm32")]
mod pads {
    use super::PAD_BYTES;
    use ember_gamepads::Pad;

    const MAX_PADS: usize = 4;

    // Provided by `web/ember_platform.js`.
    unsafe extern "C" {
        fn ember_platform_pads(out: *mut u8, max: usize) -> i32;
        fn ember_platform_pad_names(out: *mut u8, out_len: usize) -> i32;
        fn ember_platform_rumble(strength: f32, ms: u32);
    }

    /// The Gamepad API's `vibrationActuator`, where the browser has it
    /// (Chromium); nothing elsewhere.
    pub fn rumble(strength: f32, ms: u32) {
        unsafe { ember_platform_rumble(strength, ms) }
    }

    pub fn read() -> Vec<Pad> {
        let mut buf = [0u8; PAD_BYTES * MAX_PADS];
        let n = unsafe { ember_platform_pads(buf.as_mut_ptr(), MAX_PADS) }.clamp(0, 4) as usize;
        let mut names = vec![0u8; 1024];
        let len = unsafe { ember_platform_pad_names(names.as_mut_ptr(), names.len()) };
        names.truncate(len.clamp(0, 1024) as usize);
        super::pads_of(&buf[..n * PAD_BYTES], &String::from_utf8_lossy(&names))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_input::GamepadButton as B;
    use glam::Vec2;

    /// The plugin's source. It stays where the build scripts look for
    /// it, beside `ember_assets::storage`.
    const STORAGE_PLUGIN_JS: &str = include_str!("../../../ember-assets/web/ember_storage.js");

    #[test]
    fn the_storage_plugin_declares_this_version_and_every_import() {
        assert!(
            STORAGE_PLUGIN_JS.contains(&format!("version: {STORAGE_PLUGIN_VERSION},")),
            "ember_storage.js must declare `version: {STORAGE_PLUGIN_VERSION},`"
        );
        assert!(STORAGE_PLUGIN_JS.contains("name: 'ember_storage'"));
        for import in [
            "ember_storage_len",
            "ember_storage_get",
            "ember_storage_set",
            "ember_storage_remove",
        ] {
            assert!(
                STORAGE_PLUGIN_JS.contains(&format!("importObject.env.{import} = {import};")),
                "the plugin must register {import}"
            );
        }
    }

    /// Only a page runs these functions, so their text is what is
    /// checked: a game that reads its save in `main` with no hook finds
    /// none, and saves a new game over it.
    #[test]
    fn the_hooks_are_there_before_main_and_in_every_way_into_a_window() {
        let (page, platform, run) = (
            include_str!("page.rs"),
            include_str!("platform.rs"),
            include_str!("run.rs"),
        );
        for (source, function) in [
            (page, "fn ember_storage_crate_version("),
            (platform, "fn ember_platform_crate_version("),
            (run, "pub async fn run<"),
            (run, "pub fn run_window_with<"),
            (run, "fn run_fetching<"),
        ] {
            let (_, after) = source.split_once(function).expect(function);
            let (_, body) = after.split_once("{\n").expect(function);
            let first = body.lines().next().unwrap_or_default().trim();
            assert!(
                first.ends_with("install_hooks();"),
                "{function} starts with {first:?}"
            );
        }
    }

    #[test]
    fn a_pad_is_read_from_the_bytes_the_plugin_writes() {
        let mut bytes = Vec::new();
        for (mask, axes) in [
            (1u32, [0.5f32, -1.0, 0.25, 0.0, 0.0, 1.0]),
            (1 << 9, [0.0; 6]),
        ] {
            bytes.extend(mask.to_le_bytes());
            bytes.extend(axes.iter().flat_map(|a| a.to_le_bytes()));
        }
        let pads = pads_of(&bytes, "One\nTwo");
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[0].name, "One");
        assert_eq!(pads[0].down, [B::South]);
        assert_eq!(pads[0].left, Vec2::new(0.5, -1.0));
        assert_eq!(pads[0].right, Vec2::new(0.25, 0.0));
        assert_eq!((pads[0].left_trigger, pads[0].right_trigger), (0.0, 1.0));
        assert_eq!(
            (pads[1].name.as_str(), &pads[1].down[..]),
            ("Two", &[B::Start][..])
        );
        // A pad without a name is still a pad; no bytes, no pads.
        assert_eq!(pads_of(&bytes, "")[1].name, "");
        assert!(pads_of(&[], "").is_empty());
    }
}
