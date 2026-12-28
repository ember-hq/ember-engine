//! `AudioServer` on cpal (ADR-142): the engine's own mixer
//! (`ember_servers::mixer`), played by the system's sound device.
//!
//! It needs no window. Where there is no device (a build machine, a
//! computer with no sound), [`CpalAudio::new`] still gives a server: it
//! loads clips and hands out sounds, and nothing is heard.
//!
//! * `decode`: WAV, Ogg Vorbis and MP3 bytes to a clip, by symphonia.
//! * `feed`: the mixer and the orders that wait for it, as the device's
//!   callback sees them.
//! * `device`: the only place that names cpal.
//! * `audio`: [`CpalAudio`], and [`Tap`] for what it plays with no
//!   device at all.

mod audio;
mod decode;
mod device;
mod feed;

pub use audio::{CpalAudio, Tap};
pub use decode::decode;
