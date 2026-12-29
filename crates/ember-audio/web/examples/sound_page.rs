//! The server, called from JavaScript: what `scripts/web-sound-check.mjs`
//! plays and measures in real browsers (`make web-sound-check`).
#![cfg(target_arch = "wasm32")]

use ember_audio_web::{Browser, WebAudio};
use ember_servers::{AudioClipId, AudioServer, SoundId};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = warn)]
    fn console_warn(line: &str);
}

/// Clips and sounds are their numbers.
#[wasm_bindgen]
pub struct Sound(WebAudio<Browser>);

#[wasm_bindgen]
impl Sound {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ember_core::log::set_sink(|_, line| console_warn(line));
        Self(WebAudio::new())
    }

    pub fn load(&mut self, bytes: &[u8]) -> f64 {
        self.0.load_clip(bytes).expect("always a clip").raw() as f64
    }

    pub fn ready(&self, clip: f64) -> bool {
        self.0.is_clip_ready(AudioClipId::new(clip as u64))
    }

    pub fn play(&mut self, clip: f64, volume: f32, pitch: f32) -> f64 {
        let clip = AudioClipId::new(clip as u64);
        self.0.play(clip, volume, pitch).raw() as f64
    }

    pub fn looped(&mut self, clip: f64, volume: f32) -> f64 {
        let clip = AudioClipId::new(clip as u64);
        self.0.play_looped(clip, volume).raw() as f64
    }

    pub fn volume(&mut self, sound: f64, volume: f32) {
        self.0.set_volume(SoundId::new(sound as u64), volume);
    }

    pub fn master(&mut self, volume: f32) {
        self.0.set_master_volume(volume);
    }

    pub fn stop(&mut self, sound: f64) {
        self.0.stop(SoundId::new(sound as u64));
    }

    pub fn stop_all(&mut self) {
        self.0.stop_all();
    }

    pub fn destroy(&mut self, clip: f64) {
        self.0.destroy_clip(AudioClipId::new(clip as u64));
    }

    pub fn flush(&mut self) {
        self.0.flush();
    }
}
