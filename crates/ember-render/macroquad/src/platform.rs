//! What a game asks of its window (ADR-093): fullscreen, copying and
//! taking pasted text, saving a file and taking files in, the mouse
//! pointer's shape. Natively
//! through miniquad; on the web through the `ember_platform.js` plugin,
//! since browsers allow fullscreen, copying and the file picker only
//! just after a click or a key.

use ember_core::{CursorIcon, PlatformRequest};
use ember_input::{Input, OpenedFile};
use ember_platform::TextBoard;
use std::path::PathBuf;

/// The plugin's version: `web/ember_platform.js` declares the same number
/// (checked by a test).
pub const PLUGIN_VERSION: u32 = 5;

/// The JS plugin's source, for builds that write the web files themselves.
pub const PLUGIN_JS: &str = include_str!("../web/ember_platform.js");

// What is no window library's is shared with the other host (ADR-143).
pub use ember_platform::{MAX_FILE_BYTES, as_text, downloads_dir, safe_name, unique_path};

/// The window's side of ADR-093, for one run.
pub struct Platform {
    /// Natively, the mode last asked for: miniquad cannot read it back.
    fullscreen: bool,
    /// Fullscreen requests are carried out (not in the editor's Play).
    allow_fullscreen: bool,
    /// Where the last save went, for the next frame's input.
    exported: Option<Result<String, String>>,
    /// Natively, the dropped files already taken (their paths): miniquad
    /// keeps the last drop's list until the next drop.
    seen: Vec<Option<PathBuf>>,
    /// The pointer's shape now: a request for the same one is not sent
    /// to the window again.
    cursor: CursorIcon,
    /// The most frames a second asked for, if any.
    frame_cap: Option<u32>,
    /// Where copied text goes, and natively where a paste is read.
    board: sys::Board,
}

impl Platform {
    /// A window opened fullscreen or not.
    pub fn new(fullscreen: bool) -> Self {
        Self {
            fullscreen,
            allow_fullscreen: true,
            exported: None,
            seen: Vec::new(),
            cursor: CursorIcon::Default,
            frame_cap: None,
            board: sys::board(),
        }
    }

    /// Carry out fullscreen requests (`true`, the default) or drop them.
    pub fn allow_fullscreen(mut self, on: bool) -> Self {
        self.allow_fullscreen = on;
        self
    }

    /// Carry out `requests`, in order.
    pub fn apply(&mut self, requests: Vec<PlatformRequest>) {
        for request in requests {
            match request {
                PlatformRequest::Fullscreen(on) if self.allow_fullscreen => {
                    self.fullscreen = on;
                    sys::set_fullscreen(on);
                }
                PlatformRequest::Fullscreen(_) => {}
                PlatformRequest::CopyText(text) => self.board.set(&text),
                PlatformRequest::SaveFile { name, text } => {
                    self.exported = Some(sys::save(&safe_name(&name), &text));
                }
                PlatformRequest::PickFile { accept } => sys::pick(accept.as_deref()),
                PlatformRequest::Cursor(icon) => {
                    if icon != self.cursor {
                        self.cursor = icon;
                        sys::set_cursor(icon);
                    }
                }
                PlatformRequest::FrameCap(fps) => self.frame_cap = fps.filter(|&f| f > 0),
                PlatformRequest::Maximize => sys::maximize(),
                PlatformRequest::Vibrate(ms) => sys::vibrate(ms),
                PlatformRequest::Orientation(o) => sys::set_orientation(o),
                // The loop gives these to its gamepads (`run.rs`).
                PlatformRequest::Rumble { .. } => {}
            }
        }
    }

    /// The shortest time a frame may take, from the last
    /// [`PlatformRequest::FrameCap`]: `None` when frames are not capped.
    /// What covers the window's edges now (a phone's notch, corners and
    /// home bar), in the window's pixels (v0.5 H2, ADR-122): on the web
    /// the page's `env(safe-area-inset-*)`; none on a desktop.
    pub fn safe_insets(&self) -> ember_core::math::Insets {
        sys::safe_insets().sanitized()
    }

    /// Whether the screen is a touch screen, as the platform tells it
    /// (v0.5 E1): a phone build, a browser on a touch device.
    pub fn is_touch(&self) -> bool {
        sys::is_touch()
    }

    pub fn frame_floor(&self) -> Option<std::time::Duration> {
        self.frame_cap
            .map(|fps| std::time::Duration::from_secs_f64(1.0 / f64::from(fps)))
    }

    /// The pointer's shape last asked for.
    pub fn cursor(&self) -> CursorIcon {
        self.cursor
    }

    /// Whether the window is fullscreen: on the web, what the page is.
    pub fn fullscreen(&self) -> bool {
        sys::is_fullscreen().unwrap_or(self.fullscreen)
    }

    /// Text the player pasted this frame. Natively, the clipboard when
    /// `input` has Cmd+V (macOS) or Ctrl+V pressed; on the web, what
    /// the page's paste event brought.
    pub fn pasted(&mut self, input: &Input) -> Option<String> {
        sys::pasted(input, &mut self.board)
    }

    /// Where the last save went, once.
    pub fn take_exported(&mut self) -> Option<Result<String, String>> {
        self.exported.take()
    }

    /// The text files dropped (or picked, on the web) since the last call.
    pub fn files(&mut self) -> Vec<OpenedFile> {
        sys::files(&mut self.seen)
    }
}

/// miniquad's pointer shape for `icon` (the same set on every platform
/// and in browsers).
pub fn miniquad_cursor(icon: CursorIcon) -> macroquad::miniquad::CursorIcon {
    use macroquad::miniquad::CursorIcon as Mq;
    match icon {
        CursorIcon::Default => Mq::Default,
        CursorIcon::Pointer => Mq::Pointer,
        CursorIcon::Text => Mq::Text,
        CursorIcon::Crosshair => Mq::Crosshair,
        CursorIcon::Move => Mq::Move,
        CursorIcon::NotAllowed => Mq::NotAllowed,
        CursorIcon::ResizeEw => Mq::EWResize,
        CursorIcon::ResizeNs => Mq::NSResize,
        CursorIcon::ResizeNesw => Mq::NESWResize,
        CursorIcon::ResizeNwse => Mq::NWSEResize,
        CursorIcon::Wait => Mq::Wait,
        CursorIcon::Help => Mq::Help,
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod sys {
    use super::{OpenedFile, as_text, downloads_dir};
    use macroquad::miniquad::window;
    use std::path::PathBuf;

    pub fn set_fullscreen(on: bool) {
        window::set_fullscreen(on);
    }

    pub fn set_cursor(icon: ember_core::CursorIcon) {
        window::set_mouse_cursor(super::miniquad_cursor(icon));
    }

    pub fn is_fullscreen() -> Option<bool> {
        None
    }

    /// A desktop window has no notch.
    pub fn safe_insets() -> ember_core::math::Insets {
        ember_core::math::Insets::ZERO
    }

    pub fn set_orientation(_orientation: ember_core::Orientation) {}

    /// The window over its screen's visible frame (below the menu bar,
    /// beside the Dock), through miniquad's own objc: miniquad has no
    /// way to read a screen's size.
    #[cfg(target_os = "macos")]
    pub fn maximize() {
        use macroquad::miniquad::native::apple::frameworks::{
            NSRect, ObjcId, YES, class, msg_send, nil, sel, sel_impl,
        };
        unsafe {
            let view = window::apple_view();
            if view == nil {
                return;
            }
            let win: ObjcId = msg_send![view, window];
            if win == nil {
                return;
            }
            let mut screen: ObjcId = msg_send![win, screen];
            if screen == nil {
                screen = msg_send![class!(NSScreen), mainScreen];
            }
            if screen == nil {
                return;
            }
            let frame: NSRect = msg_send![screen, visibleFrame];
            let () = msg_send![win, setFrame: frame display: YES];
        }
    }

    /// miniquad cannot read the screen's size here: the window keeps
    /// its own.
    #[cfg(not(target_os = "macos"))]
    pub fn maximize() {}

    /// A desktop has nothing to shake.
    pub fn vibrate(_ms: u32) {}

    /// A phone's own build is a touch screen; a desktop is not known to be.
    pub fn is_touch() -> bool {
        cfg!(any(target_os = "ios", target_os = "android"))
    }

    /// The clipboard on macOS is the shared crate's (ADR-143):
    /// miniquad 0.4.11's is empty functions there.
    #[cfg(target_os = "macos")]
    pub type Board = ember_platform::Clipboard;

    #[cfg(target_os = "macos")]
    pub fn board() -> Board {
        ember_platform::Clipboard::new()
    }

    /// Elsewhere miniquad's own, which answers through its window.
    #[cfg(not(target_os = "macos"))]
    pub struct Board;

    #[cfg(not(target_os = "macos"))]
    pub fn board() -> Board {
        Board
    }

    #[cfg(not(target_os = "macos"))]
    impl ember_platform::TextBoard for Board {
        fn set(&mut self, text: &str) {
            window::clipboard_set(text);
        }

        fn get(&mut self) -> Option<String> {
            window::clipboard_get()
        }
    }

    /// A desktop sends no paste event: the clipboard is read when the
    /// player presses the shortcut, by the rule both hosts share.
    pub fn pasted(input: &ember_input::Input, board: &mut Board) -> Option<String> {
        ember_platform::pasted(input, board)
    }

    pub fn save(name: &str, text: &str) -> Result<String, String> {
        ember_platform::save_in(&downloads_dir(), name, text)
    }

    /// Natively, files come in by drag and drop only (user, 2026-12-17).
    pub fn pick(_accept: Option<&str>) {}

    /// A drop is a change in miniquad's list: it keeps the last drop's
    /// files until the next one.
    pub fn files(seen: &mut Vec<Option<PathBuf>>) -> Vec<OpenedFile> {
        let count = window::dropped_file_count();
        let paths: Vec<Option<PathBuf>> = (0..count).map(window::dropped_file_path).collect();
        if paths == *seen {
            return Vec::new();
        }
        *seen = paths;
        (0..count)
            .filter_map(|i| {
                let path = window::dropped_file_path(i);
                let name = path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "dropped file".into());
                let bytes = window::dropped_file_bytes(i)?;
                as_text(&name, bytes)
                    .map_err(|e| ember_core::log_warn!("⚠️  {e}"))
                    .ok()
            })
            .collect()
    }
}

#[cfg(target_arch = "wasm32")]
mod sys {
    use super::{OpenedFile, as_text};
    use std::ffi::CString;
    use std::path::PathBuf;

    // Provided by `web/ember_platform.js`.
    unsafe extern "C" {
        fn ember_platform_set_fullscreen(on: i32);
        fn ember_platform_is_fullscreen() -> i32;
        fn ember_platform_copy(text: *const u8);
        fn ember_platform_paste_len() -> i32;
        fn ember_platform_take_paste(out: *mut u8, out_len: usize) -> i32;
        fn ember_platform_save(name: *const u8, text: *const u8);
        fn ember_platform_pick(accept: *const u8);
        fn ember_platform_file_len() -> i32;
        fn ember_platform_take_file(out: *mut u8, out_len: usize) -> i32;
        fn ember_platform_vibrate(ms: u32);
        fn ember_platform_safe_insets(out: *mut f32) -> i32;
        fn ember_platform_set_orientation(kind: i32);
        fn ember_platform_is_touch() -> i32;
    }

    /// `text` up to a NUL, which would end it on the way to JS anyway.
    fn c_text(text: &str) -> CString {
        let text = text.split('\0').next().unwrap_or_default();
        CString::new(text).unwrap_or_default()
    }

    /// What a `len` / `take` pair of imports gives, or `None`.
    fn taken(len: i32, take: impl FnOnce(*mut u8, usize) -> i32) -> Option<Vec<u8>> {
        if len < 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let got = take(buf.as_mut_ptr(), buf.len());
        if got < 0 {
            return None;
        }
        buf.truncate(got as usize);
        Some(buf)
    }

    pub fn set_fullscreen(on: bool) {
        unsafe { ember_platform_set_fullscreen(on as i32) }
    }

    /// A page is as big as the browser makes it.
    pub fn maximize() {}

    pub fn vibrate(ms: u32) {
        unsafe { ember_platform_vibrate(ms) }
    }

    /// The page's touch screen, as the browser tells it.
    pub fn is_touch() -> bool {
        unsafe { ember_platform_is_touch() == 1 }
    }

    /// Through miniquad's own loader (`sapp_set_cursor`, in every
    /// `mq_js_bundle.js`): the plugin needs nothing new.
    pub fn set_cursor(icon: ember_core::CursorIcon) {
        macroquad::miniquad::window::set_mouse_cursor(super::miniquad_cursor(icon));
    }

    pub fn is_fullscreen() -> Option<bool> {
        Some(unsafe { ember_platform_is_fullscreen() } == 1)
    }

    /// The page's insets, already in canvas pixels.
    pub fn safe_insets() -> ember_core::math::Insets {
        let mut out = [0.0f32; 4];
        if unsafe { ember_platform_safe_insets(out.as_mut_ptr()) } != 1 {
            return ember_core::math::Insets::ZERO;
        }
        ember_core::math::Insets::new(out[0], out[1], out[2], out[3])
    }

    pub fn set_orientation(orientation: ember_core::Orientation) {
        let kind = match orientation {
            ember_core::Orientation::Any => 0,
            ember_core::Orientation::Portrait => 1,
            ember_core::Orientation::Landscape => 2,
        };
        unsafe { ember_platform_set_orientation(kind) }
    }

    /// The page's clipboard, written through the plugin. It is never
    /// read from here: a page is handed pasted text by a paste event.
    pub struct Board;

    pub fn board() -> Board {
        Board
    }

    impl ember_platform::TextBoard for Board {
        fn set(&mut self, text: &str) {
            unsafe { ember_platform_copy(c_text(text).as_ptr().cast()) }
        }

        fn get(&mut self) -> Option<String> {
            None
        }
    }

    /// What the page's last paste event brought, whatever the keys.
    pub fn pasted(_input: &ember_input::Input, _board: &mut Board) -> Option<String> {
        let len = unsafe { ember_platform_paste_len() };
        let bytes = taken(len, |out, n| unsafe { ember_platform_take_paste(out, n) })?;
        String::from_utf8(bytes).ok().filter(|t| !t.is_empty())
    }

    pub fn save(name: &str, text: &str) -> Result<String, String> {
        let (n, t) = (c_text(name), c_text(text));
        unsafe { ember_platform_save(n.as_ptr().cast(), t.as_ptr().cast()) }
        Ok(name.to_string())
    }

    pub fn pick(accept: Option<&str>) {
        let accept = c_text(accept.unwrap_or_default());
        unsafe { ember_platform_pick(accept.as_ptr().cast()) }
    }

    /// The plugin's queue: each file as `name`, a NUL, then its bytes.
    /// miniquad's own list of dropped files is not read on the web.
    pub fn files(_seen: &mut Vec<Option<PathBuf>>) -> Vec<OpenedFile> {
        let mut out = Vec::new();
        loop {
            let len = unsafe { ember_platform_file_len() };
            let Some(bytes) = taken(len, |o, n| unsafe { ember_platform_take_file(o, n) }) else {
                return out;
            };
            let Some(cut) = bytes.iter().position(|&b| b == 0) else {
                continue;
            };
            let name = String::from_utf8_lossy(&bytes[..cut]).into_owned();
            match as_text(&name, bytes[cut + 1..].to_vec()) {
                Ok(file) => out.push(file),
                Err(e) => {
                    macroquad::logging::warn!("⚠️  {}", e);
                }
            }
        }
    }

    /// Asked by the page's loader before `main`: see `page.rs`.
    #[unsafe(no_mangle)]
    pub extern "C" fn ember_platform_crate_version() -> u32 {
        crate::page::install_hooks();
        super::PLUGIN_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_declares_this_version_and_every_import() {
        assert!(
            PLUGIN_JS.contains(&format!("version: {PLUGIN_VERSION},")),
            "web/ember_platform.js must declare `version: {PLUGIN_VERSION},`"
        );
        for name in [
            "ember_platform_set_fullscreen",
            "ember_platform_is_fullscreen",
            "ember_platform_copy",
            "ember_platform_paste_len",
            "ember_platform_take_paste",
            "ember_platform_save",
            "ember_platform_pick",
            "ember_platform_file_len",
            "ember_platform_take_file",
            "ember_platform_pads",
            "ember_platform_pad_names",
            "ember_platform_app_state",
            "ember_platform_set_running",
            "ember_platform_vibrate",
            "ember_platform_safe_insets",
            "ember_platform_set_orientation",
            "ember_platform_rumble",
            "ember_platform_is_touch",
        ] {
            assert!(
                PLUGIN_JS.contains(&format!("importObject.env.{name} = {name};")),
                "web/ember_platform.js must provide {name}"
            );
        }
    }

    #[test]
    fn every_pointer_shape_has_its_own_miniquad_shape() {
        use CursorIcon as C;
        let all = [
            C::Default,
            C::Pointer,
            C::Text,
            C::Crosshair,
            C::Move,
            C::NotAllowed,
            C::ResizeEw,
            C::ResizeNs,
            C::ResizeNesw,
            C::ResizeNwse,
            C::Wait,
            C::Help,
        ];
        let shapes: Vec<_> = all.iter().map(|&c| miniquad_cursor(c)).collect();
        for (i, a) in shapes.iter().enumerate() {
            for b in &shapes[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(
            miniquad_cursor(C::default()),
            macroquad::miniquad::CursorIcon::Default
        );
        // A window starts with the arrow: asking for it sends nothing.
        let mut p = Platform::new(false);
        assert_eq!(p.cursor(), C::Default);
        p.apply(vec![PlatformRequest::Cursor(C::Default)]);
        assert_eq!(p.cursor(), C::Default);
    }

    #[test]
    fn a_frame_cap_holds_until_lifted_and_zero_means_none() {
        use std::time::Duration;
        let mut p = Platform::new(false);
        assert_eq!(p.frame_floor(), None, "uncapped at first");
        p.apply(vec![PlatformRequest::FrameCap(Some(20))]);
        assert_eq!(p.frame_floor(), Some(Duration::from_millis(50)));
        p.apply(vec![PlatformRequest::FrameCap(Some(0))]);
        assert_eq!(p.frame_floor(), None);
        p.apply(vec![
            PlatformRequest::FrameCap(Some(30)),
            PlatformRequest::FrameCap(None),
        ]);
        assert_eq!(p.frame_floor(), None, "the last request wins");
    }
}
