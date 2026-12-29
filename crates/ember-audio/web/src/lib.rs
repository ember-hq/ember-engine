//! `AudioServer` for a page built with wasm-bindgen (ADR-149): the
//! browser decodes and mixes, with the nodes of its WebAudio.
//!
//! A sound is a source node and a gain node, and a master gain is over
//! them all. The browser runs them on a thread of its own, so a slow
//! frame makes no hole in the music. What a game asks means what it
//! means on the desktop (`ember-audio-cpal`): a pitch is heard, a volume
//! and a stop are for the one sound, the master volume is followed by
//! what is playing, and at most 64 sounds play. ADR-149 lists what
//! differs.
//!
//! * `ramp`: a volume that moves, and where it is at a given time.
//! * `page`: [`Page`], what is asked of a browser.
//! * `server`: [`WebAudio`], every decision, over any [`Page`]. Its
//!   tests run on the desktop with a page that is not there.
//! * `browser`: [`Browser`], the real page. Only on wasm32, and the
//!   only place that names web-sys.
//!
//! Nothing uses the crate yet: today's web build plays through
//! `ember-audio-macroquad`.

#[cfg(target_arch = "wasm32")]
mod browser;
mod page;
mod ramp;
mod server;

#[cfg(target_arch = "wasm32")]
pub use browser::Browser;
pub use page::{Decoding, Page, Volume};
pub use ramp::Ramp;
pub use server::WebAudio;
