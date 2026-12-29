//! What the page gives the crates that run under every host: clocks, the
//! console, a place for saves, gamepads. Those crates know no browser;
//! they ask what the host gave them.
//!
//! **When.** A game may read its save first thing in `main`, before it
//! opens a window, and one that finds none starts a new game over it. So
//! [`start`] gives them first, and then runs `main`.

use ember_core::log::Level;
use ember_core::store::Store;
use ember_gamepads::{Pad, PadSource, standard_buttons};
use glam::Vec2;
use js_sys::Array;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Gamepad, GamepadButton, Storage, console, window};

use crate::page::call;

unsafe extern "C" {
    /// The game's `main`, under the name and the shape rustc gives it.
    fn main(argc: i32, argv: *const *const u8) -> i32;
}

/// What the page runs when the module is loaded. wasm-bindgen runs `main`
/// on its own only where a module has no start function like this one, so
/// it is called from here.
#[wasm_bindgen(start)]
fn start() {
    install();
    // SAFETY: the program's own, not run yet; there are no arguments, and
    // rustc's `main` does not read them in a page.
    unsafe { main(0, std::ptr::null()) };
}

/// Give the engine what the page has, once; harmless again.
pub fn install() {
    // `Instant` and `SystemTime` panic in a page (ADR-099).
    ember_core::perf::set_clock(|| {
        window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now() / 1000.0)
    });
    ember_core::wall::set_clock(|| js_sys::Date::now() / 1000.0);
    // `println!` and `eprintln!` write nowhere there.
    ember_core::log::set_sink(|level, line| {
        let line = JsValue::from_str(line);
        match level {
            Level::Info => console::log_1(&line),
            Level::Warn => console::warn_1(&line),
            Level::Error => console::error_1(&line),
        }
    });
    // A panic stops the module with a bare "unreachable": say why.
    std::panic::set_hook(Box::new(|info| {
        console::error_1(&JsValue::from_str(&info.to_string()));
    }));
    ember_core::store::set_store(Store {
        get: |key| storage()?.get_item(key).ok().flatten(),
        set: |key, text| storage().is_some_and(|s| s.set_item(key, text).is_ok()),
        remove: |key| storage().is_some_and(|s| s.remove_item(key).is_ok()),
    });
    ember_gamepads::set_source(PadSource { read, rumble });
}

/// The page's `localStorage`. A browser may refuse it (a private
/// window, a frame of another site).
fn storage() -> Option<Storage> {
    window()?.local_storage().ok().flatten()
}

/// The gamepads the page knows of: a browser shows one only once a
/// button on it was pressed.
fn connected() -> Vec<Gamepad> {
    let Some(window) = window() else {
        return Vec::new();
    };
    let pads = call(&window.navigator(), "getGamepads", &[]);
    pads.map(|pads| Array::from(&pads))
        .unwrap_or_default()
        .iter()
        .filter(|pad| pad.is_truthy())
        .map(JsCast::unchecked_into::<Gamepad>)
        .filter(Gamepad::connected)
        .collect()
}

fn read() -> Vec<Pad> {
    connected()
        .iter()
        .map(|pad| {
            let buttons: Vec<GamepadButton> =
                pad.buttons().iter().map(JsCast::unchecked_into).collect();
            let mask = buttons
                .iter()
                .take(16)
                .enumerate()
                .fold(0, |mask, (i, b)| mask | (u32::from(b.pressed()) << i));
            let pulled = |i: usize| buttons.get(i).map_or(0.0, |b| b.value() as f32);
            let axes = pad.axes();
            let axis = |i: u32| axes.get(i).as_f64().unwrap_or(0.0) as f32;
            Pad {
                name: pad.id(),
                down: standard_buttons(mask),
                left: Vec2::new(axis(0), axis(1)),
                right: Vec2::new(axis(2), axis(3)),
                left_trigger: pulled(6),
                right_trigger: pulled(7),
            }
        })
        .collect()
}

/// Rumble the pads that can: the Gamepad API's `vibrationActuator`,
/// which not every browser has.
fn rumble(strength: f32, ms: u32) {
    let effect = js_sys::Object::new();
    for (name, value) in [
        ("duration", f64::from(ms)),
        ("strongMagnitude", f64::from(strength)),
        ("weakMagnitude", f64::from(strength)),
    ] {
        let _ = js_sys::Reflect::set(&effect, &name.into(), &value.into());
    }
    for pad in connected() {
        let playing = js_sys::Reflect::get(&pad, &"vibrationActuator".into()).and_then(|a| {
            call(
                &a,
                "playEffect",
                &["dual-rumble".into(), effect.clone().into()],
            )
        });
        if let Ok(playing) = playing {
            // A pad that will not is no news.
            spawn_local(async move {
                let _ = JsFuture::from(js_sys::Promise::resolve(&playing)).await;
            });
        }
    }
}
