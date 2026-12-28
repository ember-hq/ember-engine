//! Reference `AudioServer` implementation on macroquad.
//!
//! On the desktop macroquad plays (`audio.rs`). On the web the browser
//! does, through the audio part of macroquad's JavaScript bundle, by
//! bindings of the engine's own (`web.rs`, ADR-142).

#[cfg(not(target_arch = "wasm32"))]
mod audio;
#[cfg(not(target_arch = "wasm32"))]
mod mp3;
pub mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use audio::MacroquadAudio;
pub use ember_servers as servers;

/// On the web, the server over the page's audio.
#[cfg(target_arch = "wasm32")]
pub type MacroquadAudio = web::WebAudio<web::Browser>;
