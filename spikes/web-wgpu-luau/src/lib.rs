//! Spike: winit + wgpu + the engine's Luau VM in one wasm-bindgen module.
//! See FINDINGS.md.

use wasm_bindgen::prelude::*;

#[cfg(feature = "gfx")]
mod gfx;
#[cfg(feature = "luau")]
mod luau;
#[cfg(feature = "luau")]
mod wasi;

/// Runs once when the module is instantiated (wasm-bindgen's start).
#[wasm_bindgen(start)]
fn start() {
    #[cfg(feature = "luau")]
    luau::init();
    #[cfg(feature = "gfx")]
    gfx::start();
}
