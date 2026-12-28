//! `AudioServer` for the web: the browser decodes and plays, through
//! the audio part of macroquad's JavaScript bundle, by bindings of the
//! engine's own (`web.rs`, ADR-142).
//!
//! The desktop's sound is `ember-audio-cpal`. This crate no longer
//! names macroquad's Rust side at all: the `audio` feature and quad-snd
//! are out of the build, which is what lets cpal in.

pub mod web;

pub use ember_servers as servers;

/// The web's server, over the page's audio.
#[cfg(target_arch = "wasm32")]
pub type MacroquadAudio = web::WebAudio<web::Browser>;
