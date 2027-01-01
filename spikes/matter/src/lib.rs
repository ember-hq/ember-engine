//! A measuring spike for the matter node: how many pixels can be alive?
//! Nothing here is the engine's API.

pub mod mats;
mod paint;
pub mod scenes;
#[cfg(target_arch = "wasm32")]
mod web;
pub mod world;
