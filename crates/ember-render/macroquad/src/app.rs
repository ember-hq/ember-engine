//! Is the game shown, and focused (v0.5 H3, ADR-123)? Read each frame
//! into `Input::app`.
//!
//! - **Web:** from the page, through `ember_platform.js`: hidden is the
//!   tab's `visibilityState` (or the page being left), focused is
//!   `document.hasFocus()`. A hidden tab draws no frames, so the plugin
//!   runs one frame itself when the tab hides or the page is left: the
//!   game hears `app_paused` and saves before the browser freezes it.
//! - **macOS:** from AppKit: focused while the app is active with a key
//!   window; hidden while every window is minimised or covered.
//! - **Elsewhere (Windows, Linux):** miniquad's focus events (it names
//!   them minimised and restored there, but sends them on focus
//!   changes). Hidden is never set: miniquad cannot tell a minimised
//!   window from one without the focus.

use ember_input::AppState;

/// Whether the game's loop runs (`true` from its first frame, `false`
/// after its last): the web plugin runs a frame on hide only then, as
/// miniquad's `frame` export panics before its window is up.
pub(crate) fn set_running(on: bool) {
    sys::set_running(on);
}

/// This frame's state; `focus_event` is the last focus change miniquad
/// reported since the last frame, if any (used where nothing better can
/// be read).
pub(crate) fn app_state(focus_event: Option<bool>) -> AppState {
    sys::state(focus_event)
}

#[cfg(target_arch = "wasm32")]
mod sys {
    use ember_input::AppState;

    unsafe extern "C" {
        // Provided by `web/ember_platform.js`: bit 0 hidden, bit 1 focused.
        fn ember_platform_app_state() -> i32;
        fn ember_platform_set_running(on: i32);
    }

    pub fn set_running(on: bool) {
        unsafe { ember_platform_set_running(i32::from(on)) }
    }

    pub fn state(_focus_event: Option<bool>) -> AppState {
        let bits = unsafe { ember_platform_app_state() };
        AppState {
            hidden: bits & 1 != 0,
            focused: bits & 2 != 0,
            quitting: false,
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use ember_input::AppState;
    use macroquad::miniquad::native::apple::frameworks::{
        BOOL, NO, ObjcId, class, msg_send, nil, sel, sel_impl,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    /// `NSWindowOcclusionStateVisible`.
    const VISIBLE: u64 = 1 << 1;

    /// A window was on screen once: before that (the first frames, while
    /// AppKit orders it in) it is not hidden, only not shown yet.
    static SHOWN_ONCE: AtomicBool = AtomicBool::new(false);

    pub fn set_running(_on: bool) {}

    pub fn state(_focus_event: Option<bool>) -> AppState {
        // SAFETY: plain AppKit reads on the main thread, where miniquad
        // runs the game, on objects AppKit owns; nothing is kept.
        unsafe {
            let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
            if app == nil {
                return AppState::default();
            }
            let active: BOOL = msg_send![app, isActive];
            let key: ObjcId = msg_send![app, keyWindow];
            let windows: ObjcId = msg_send![app, windows];
            let count: usize = if windows == nil {
                0
            } else {
                msg_send![windows, count]
            };
            let mut shown = count == 0;
            for i in 0..count {
                let window: ObjcId = msg_send![windows, objectAtIndex: i];
                let visible: BOOL = msg_send![window, isVisible];
                let minimised: BOOL = msg_send![window, isMiniaturized];
                let occlusion: u64 = msg_send![window, occlusionState];
                if visible != NO && minimised == NO && occlusion & VISIBLE != 0 {
                    shown = true;
                    break;
                }
            }
            if shown {
                SHOWN_ONCE.store(true, Ordering::Relaxed);
            }
            AppState {
                hidden: !shown && SHOWN_ONCE.load(Ordering::Relaxed),
                focused: active != NO && key != nil,
                quitting: false,
            }
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(target_arch = "wasm32")))]
mod sys {
    use ember_input::AppState;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The last focus miniquad reported: a window opens focused.
    static FOCUSED: AtomicBool = AtomicBool::new(true);

    pub fn set_running(_on: bool) {}

    pub fn state(focus_event: Option<bool>) -> AppState {
        if let Some(focused) = focus_event {
            FOCUSED.store(focused, Ordering::Relaxed);
        }
        AppState {
            hidden: false,
            focused: FOCUSED.load(Ordering::Relaxed),
            quitting: false,
        }
    }
}
