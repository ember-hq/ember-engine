//! What a window asks of the system around it (ADR-093), the part that
//! is no window library's: the clipboard, a file saved to the Downloads
//! folder, a file dropped on the window read as text.
//!
//! A crate of its own since the wgpu host (ADR-143): both hosts do
//! these the same way, as both read gamepads through `ember-gamepads`.
//! What a browser does instead stays with the host that runs in one.

pub mod clipboard;
pub mod files;

pub use clipboard::{Clipboard, TextBoard, paste_asked, pasted};
pub use files::{
    MAX_FILE_BYTES, as_text, downloads_dir, read_dropped, safe_name, save, save_in, unique_path,
};
