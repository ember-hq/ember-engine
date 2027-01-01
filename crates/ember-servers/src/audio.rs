//! The audio trait. Games never call a sound library directly.
//!
//! The desktop's backend is the engine's own mixer on the system's
//! device (`ember-audio-cpal`, ADR-142); the web's is the browser
//! (`ember-audio-web`, ADR-149). A game hears the same from both.

use crate::{AudioClipId, AudioFeature, Mix, PlayOptions, ServerError, SoundId};

pub trait AudioServer {
    /// Play `clip` at `volume` (0..1) and `pitch` (1.0 = normal, see
    /// `supports(PitchShift)`). Returns a
    /// `SoundId` which can be passed to `stop`. Finished sounds are
    /// auto-removed; `stop` on a finished sound is a no-op.
    fn play(&mut self, clip: AudioClipId, volume: f32, pitch: f32) -> SoundId;

    /// Play `clip` on a loop at `volume` (0..1) until `stop` or
    /// `stop_all` (ADR-043). Music is a looped clip.
    fn play_looped(&mut self, clip: AudioClipId, volume: f32) -> SoundId;

    /// Play `clip` as `options` says, in the group the mix gives it
    /// (ADR-157). The default knows no groups: it plays or loops.
    fn play_with(&mut self, clip: AudioClipId, options: &PlayOptions) -> SoundId {
        if options.looped {
            self.play_looped(clip, options.volume)
        } else {
            self.play(clip, options.volume, options.pitch)
        }
    }

    /// The game's volume groups (ADR-157): what is playing follows.
    fn set_mix(&mut self, _mix: &Mix) {}

    /// Where a playing sound is heard from (ADR-157): `gain` (0..1)
    /// over its volume and its group's, for how far it is, and `pan`
    /// from -1 (left) to 1 (right). The scene works both out.
    fn set_placement(&mut self, _sound: SoundId, _gain: f32, _pan: f32) {}

    /// The mix in use, of a server that knows groups.
    fn mix(&self) -> Option<&Mix> {
        None
    }

    /// The player's volume of a group, 0..1, over the mix's own: what is
    /// playing follows. It stays when the mix changes.
    fn set_group_volume(&mut self, _group: &str, _volume: f32) {}

    /// The player's volume of a group: 1 until set.
    fn group_volume(&self, _group: &str) -> f32 {
        1.0
    }

    /// Whether `clip` can play now. A backend that decodes in the
    /// background (the web) reports `false` until it is done, and a
    /// `play` before then is skipped; callers that must not miss the
    /// start (music) wait for this.
    fn is_clip_ready(&self, clip: AudioClipId) -> bool;

    /// Change a playing sound's `volume` (0..1, before the master
    /// volume), for fades (ADR-069's `MusicPlayer`). A finished or
    /// unknown sound is ignored.
    fn set_volume(&mut self, sound: SoundId, volume: f32);

    fn stop(&mut self, sound: SoundId);

    /// Whether `sound` still plays: not stopped, and not past its end (a
    /// looped sound has none). A backend that cannot tell says `false`.
    fn is_playing(&self, _sound: SoundId) -> bool {
        false
    }
    fn stop_all(&mut self);

    /// Master volume, 0..1, of everything: what is playing follows it.
    fn set_master_volume(&mut self, volume: f32);
    fn master_volume(&self) -> f32;

    /// Flush any buffered playback to the device. Called by `MainLoop`
    /// once per frame after `process`/`draw`.
    fn flush(&mut self);

    /// Load a WAV, Ogg Vorbis or MP3 clip from raw bytes (MP3 since
    /// ADR-043). Path resolution is `ember_assets`.
    fn load_clip(&mut self, bytes: &[u8]) -> Result<AudioClipId, ServerError>;
    fn destroy_clip(&mut self, clip: AudioClipId);

    fn supports(&self, feature: AudioFeature) -> bool;
}
