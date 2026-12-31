//! What the server asks of a browser.

use ember_servers::{AudioClipId, Graph, SoundId};

use crate::ramp::Ramp;

/// How far the browser is with a clip.
#[derive(Debug, Clone, PartialEq)]
pub enum Decoding {
    /// Not done yet.
    Waiting,
    /// Done: how long the clip is.
    Ready { seconds: f64 },
    /// It cannot read it, and why.
    Failed(String),
}

/// Which volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Volume {
    Master,
    Of(SoundId),
}

/// A page that plays sound. It keeps the browser's objects by the
/// server's own numbers and decides nothing. Times are the page's sound
/// clock, in seconds: it stands still while the page may not play.
///
/// None of these may panic, whatever the browser answers.
pub trait Page {
    fn now(&self) -> f64;
    /// Whether sound is coming out. Not before the player's first
    /// gesture, nor while the system holds the page's sound.
    fn running(&self) -> bool;

    /// Hand `bytes` to the browser to decode as `clip`.
    fn decode(&mut self, clip: AudioClipId, bytes: &[u8]);
    fn decoding(&self, clip: AudioClipId) -> Decoding;
    /// Let go of `clip`, decoded or not. A sound still playing it goes on.
    fn forget(&mut self, clip: AudioClipId);

    /// Play `clip` from its start as `sound`, now. While the page is not
    /// running it is held at its first sample, and heard from there once
    /// the page runs.
    fn start(
        &mut self,
        sound: SoundId,
        clip: AudioClipId,
        volume: f32,
        pitch: f32,
        looped: bool,
    ) -> Result<(), String>;
    /// Put a volume at `to` at once, whatever it was moving to.
    fn set(&mut self, volume: Volume, to: f32);
    /// Move a volume along `ramp`. What was planned before `ramp.start`
    /// still happens, what was planned after it does not.
    fn ramp(&mut self, volume: Volume, ramp: Ramp);
    /// End `sound` at `time`.
    fn stop_at(&mut self, sound: SoundId, time: f64);
    /// Cut `sound` if it still plays, and let go of it.
    fn release(&mut self, sound: SoundId);

    /// What `sound`'s left and right are multiplied by, 0 to 1 each:
    /// at once, or `smooth`ly over a moment.
    fn place(&mut self, _sound: SoundId, _left: f32, _right: f32, _smooth: bool) {}

    /// Build the buses of a mix's effects and ducking, in place of those
    /// there were; an empty graph: none. Sounds go straight to the master
    /// until [`route`](Self::route) says otherwise.
    fn wire(&mut self, _graph: &Graph) {}
    /// Send `sound` through a bus.
    fn route(&mut self, _sound: SoundId, _bus: usize) {}
    /// Move what ducking leaves of a bus along `ramp`.
    fn duck(&mut self, _bus: usize, _ramp: Ramp) {}

    /// Tell the developer.
    fn warn(&mut self, line: &str);
}
