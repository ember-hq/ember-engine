//! The web's `AudioServer`: the browser decodes and plays, through the
//! audio part of macroquad's JavaScript bundle (ADR-142).
//!
//! The bundle registers nine functions whether or not anything calls
//! them. quad-snd used to; since macroquad's `audio` feature is off on
//! the web, the engine calls them by the bindings below (`Browser`).
//! What a game hears is what it heard: the browser decodes a clip in
//! the background, so `load_clip` gives its number at once and a clip
//! played before it is ready is skipped (ADR-020); `pitch` is ignored;
//! and a volume or a stop is for every sound of the clip.
//!
//! The server is written over [`Js`] so its tests run with no browser.

use std::collections::{HashMap, VecDeque};

use ember_servers::{AudioClipId, AudioFeature, AudioServer, ServerError, SoundId};

/// What the JavaScript side gives: a buffer is a clip, by a number of
/// its own.
pub trait Js {
    /// Make the page's audio context, once; harmless again.
    fn init(&mut self);
    /// Hand `bytes` to the browser to decode; the buffer's number.
    fn add_buffer(&mut self, bytes: &[u8]) -> u32;
    /// Whether the browser is done decoding `buffer`.
    fn is_loaded(&self, buffer: u32) -> bool;
    fn play(&mut self, buffer: u32, volume: f32, looped: bool);
    /// The volume of every sound of `buffer` that is playing.
    fn set_volume(&mut self, buffer: u32, volume: f32);
    /// Stop every sound of `buffer`.
    fn stop(&mut self, buffer: u32);
    /// Stop them and forget the buffer.
    fn delete(&mut self, buffer: u32);
}

/// The page's own functions (`mq_js_bundle.js`, plugin
/// `macroquad_audio`, version 1).
#[cfg(target_arch = "wasm32")]
pub struct Browser;

#[cfg(target_arch = "wasm32")]
mod bindings {
    unsafe extern "C" {
        pub fn audio_init();
        pub fn audio_add_buffer(content: *const u8, content_len: u32) -> u32;
        pub fn audio_play_buffer(buffer: u32, volume: f32, repeat: bool) -> u32;
        pub fn audio_source_is_loaded(buffer: u32) -> bool;
        pub fn audio_source_set_volume(buffer: u32, volume: f32);
        pub fn audio_source_stop(buffer: u32);
        pub fn audio_source_delete(buffer: u32);
    }

    /// The bundle asks every plugin's crate for its version, and warns
    /// of a plugin "not used in the rust code" when nothing answers.
    #[unsafe(no_mangle)]
    pub extern "C" fn macroquad_audio_crate_version() -> u32 {
        1
    }
}

#[cfg(target_arch = "wasm32")]
impl Js for Browser {
    fn init(&mut self) {
        // SAFETY: the nine functions are plain calls into the page,
        // which copies what it is given before it returns.
        unsafe { bindings::audio_init() }
    }

    fn add_buffer(&mut self, bytes: &[u8]) -> u32 {
        // SAFETY: as in `init`; the page reads `bytes` during the call.
        unsafe { bindings::audio_add_buffer(bytes.as_ptr(), bytes.len() as u32) }
    }

    fn is_loaded(&self, buffer: u32) -> bool {
        // SAFETY: as in `init`.
        unsafe { bindings::audio_source_is_loaded(buffer) }
    }

    fn play(&mut self, buffer: u32, volume: f32, looped: bool) {
        // SAFETY: as in `init`.
        unsafe { bindings::audio_play_buffer(buffer, volume, looped) };
    }

    fn set_volume(&mut self, buffer: u32, volume: f32) {
        // SAFETY: as in `init`.
        unsafe { bindings::audio_source_set_volume(buffer, volume) }
    }

    fn stop(&mut self, buffer: u32) {
        // SAFETY: as in `init`.
        unsafe { bindings::audio_source_stop(buffer) }
    }

    fn delete(&mut self, buffer: u32) {
        // SAFETY: as in `init`.
        unsafe { bindings::audio_source_delete(buffer) }
    }
}

/// The sounds played once that are remembered for a `stop` or a
/// volume. The page does not say when one ends, so the oldest is
/// forgotten: a sound this many plays old has ended.
const REMEMBERED: usize = 256;

/// A volume as the page takes it. One that is no number is silence, as
/// on the desktop: the page throws on it, which stops the game.
fn unit(volume: f32) -> f32 {
    if volume.is_nan() {
        0.0
    } else {
        volume.clamp(0.0, 1.0)
    }
}

/// `AudioServer` over the page's audio.
pub struct WebAudio<J: Js> {
    js: J,
    clips: HashMap<AudioClipId, u32>,
    /// Clips the browser is still decoding.
    pending: Vec<(AudioClipId, u32)>,
    /// Buffers of clips destroyed while decoding: the page keeps what
    /// it decodes after a delete, so they are deleted once decoded.
    doomed: Vec<u32>,
    sound_to_clip: HashMap<SoundId, AudioClipId>,
    /// The sounds played once, oldest first (`REMEMBERED`).
    once: VecDeque<SoundId>,
    next_clip: u64,
    next_sound: u64,
    master_volume: f32,
}

#[cfg(target_arch = "wasm32")]
impl WebAudio<Browser> {
    pub fn new() -> Self {
        Self::over(Browser)
    }
}

#[cfg(target_arch = "wasm32")]
impl Default for WebAudio<Browser> {
    fn default() -> Self {
        Self::new()
    }
}

impl<J: Js> WebAudio<J> {
    pub fn over(mut js: J) -> Self {
        js.init();
        Self {
            js,
            clips: HashMap::new(),
            pending: Vec::new(),
            doomed: Vec::new(),
            sound_to_clip: HashMap::new(),
            once: VecDeque::new(),
            next_clip: 0,
            next_sound: 0,
            master_volume: 1.0,
        }
    }

    /// Clips still decoding.
    pub fn pending_clips(&self) -> usize {
        self.pending.len()
    }

    /// Move clips the browser finished decoding into `clips`.
    fn adopt_decoded(&mut self) {
        let (js, clips) = (&self.js, &mut self.clips);
        self.pending.retain(|(id, buffer)| {
            if !js.is_loaded(*buffer) {
                return true;
            }
            clips.insert(*id, *buffer);
            false
        });
        let js = &mut self.js;
        self.doomed.retain(|buffer| {
            if !js.is_loaded(*buffer) {
                return true;
            }
            js.delete(*buffer);
            false
        });
    }

    /// `play` and `play_looped`; a clip still decoding is skipped.
    fn start(&mut self, clip: AudioClipId, volume: f32, looped: bool) -> SoundId {
        self.adopt_decoded();
        self.next_sound += 1;
        let sound = SoundId::new(self.next_sound);
        if let Some(buffer) = self.clips.get(&clip) {
            self.js
                .play(*buffer, unit(volume) * self.master_volume, looped);
            self.sound_to_clip.insert(sound, clip);
            if !looped {
                self.once.push_back(sound);
                if self.once.len() > REMEMBERED
                    && let Some(old) = self.once.pop_front()
                {
                    self.sound_to_clip.remove(&old);
                }
            }
        }
        sound
    }
}

impl<J: Js> AudioServer for WebAudio<J> {
    fn play(&mut self, clip: AudioClipId, volume: f32, _pitch: f32) -> SoundId {
        self.start(clip, volume, false)
    }

    fn play_looped(&mut self, clip: AudioClipId, volume: f32) -> SoundId {
        self.start(clip, volume, true)
    }

    fn is_clip_ready(&self, clip: AudioClipId) -> bool {
        self.clips.contains_key(&clip)
    }

    fn set_volume(&mut self, sound: SoundId, volume: f32) {
        if let Some(buffer) = self
            .sound_to_clip
            .get(&sound)
            .and_then(|c| self.clips.get(c))
        {
            self.js
                .set_volume(*buffer, unit(volume) * self.master_volume);
        }
    }

    fn stop(&mut self, sound: SoundId) {
        if let Some(clip) = self.sound_to_clip.remove(&sound)
            && let Some(buffer) = self.clips.get(&clip)
        {
            self.js.stop(*buffer);
        }
    }

    fn stop_all(&mut self) {
        for buffer in self.clips.values() {
            self.js.stop(*buffer);
        }
        self.sound_to_clip.clear();
        self.once.clear();
    }

    fn set_master_volume(&mut self, volume: f32) {
        self.master_volume = unit(volume);
    }

    fn master_volume(&self) -> f32 {
        self.master_volume
    }

    fn flush(&mut self) {
        self.adopt_decoded();
    }

    fn load_clip(&mut self, bytes: &[u8]) -> Result<AudioClipId, ServerError> {
        self.next_clip += 1;
        let id = AudioClipId::new(self.next_clip);
        let buffer = self.js.add_buffer(bytes);
        self.pending.push((id, buffer));
        Ok(id)
    }

    fn destroy_clip(&mut self, clip: AudioClipId) {
        if let Some(buffer) = self.clips.remove(&clip) {
            self.js.delete(buffer);
        }
        // One the browser is still decoding: the page would keep what
        // it decodes after a delete, so the delete waits for it.
        let (js, doomed) = (&mut self.js, &mut self.doomed);
        self.pending.retain(|(id, buffer)| {
            if *id == clip {
                if js.is_loaded(*buffer) {
                    js.delete(*buffer);
                } else {
                    doomed.push(*buffer);
                }
            }
            *id != clip
        });
        self.sound_to_clip.retain(|_, c| *c != clip);
    }

    fn supports(&self, _feature: AudioFeature) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// A page that writes down what it is asked and decodes when told.
    #[derive(Default)]
    struct Page {
        said: Vec<String>,
        buffers: u32,
        loaded: Vec<u32>,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Page>>);

    impl Fake {
        fn said(&self) -> Vec<String> {
            std::mem::take(&mut self.0.borrow_mut().said)
        }
        fn decode(&self, buffer: u32) {
            self.0.borrow_mut().loaded.push(buffer);
        }
    }

    impl Js for Fake {
        fn init(&mut self) {
            self.0.borrow_mut().said.push("init".into());
        }
        fn add_buffer(&mut self, bytes: &[u8]) -> u32 {
            let mut page = self.0.borrow_mut();
            page.buffers += 1;
            let buffer = 10 * page.buffers;
            page.said
                .push(format!("add {} bytes -> {buffer}", bytes.len()));
            buffer
        }
        fn is_loaded(&self, buffer: u32) -> bool {
            self.0.borrow().loaded.contains(&buffer)
        }
        fn play(&mut self, buffer: u32, volume: f32, looped: bool) {
            let said = format!("play {buffer} at {volume} looped {looped}");
            self.0.borrow_mut().said.push(said);
        }
        fn set_volume(&mut self, buffer: u32, volume: f32) {
            let said = format!("volume {buffer} {volume}");
            self.0.borrow_mut().said.push(said);
        }
        fn stop(&mut self, buffer: u32) {
            self.0.borrow_mut().said.push(format!("stop {buffer}"));
        }
        fn delete(&mut self, buffer: u32) {
            self.0.borrow_mut().said.push(format!("delete {buffer}"));
        }
    }

    fn audio() -> (WebAudio<Fake>, Fake) {
        let page = Fake::default();
        let audio = WebAudio::over(page.clone());
        assert_eq!(page.said(), ["init"]);
        (audio, page)
    }

    #[test]
    fn a_clip_is_handed_over_at_once_and_ready_when_the_browser_is_done() {
        let (mut audio, page) = audio();
        let clip = audio.load_clip(b"twelve bytes").unwrap();
        assert_eq!(page.said(), ["add 12 bytes -> 10"]);
        assert!(!audio.is_clip_ready(clip));
        assert_eq!(audio.pending_clips(), 1);
        // Played before it is ready: a sound number, and nothing asked.
        assert_eq!(audio.play(clip, 1.0, 1.0).raw(), 1);
        audio.flush();
        assert!(page.said().is_empty());
        page.decode(10);
        assert!(!audio.is_clip_ready(clip), "not before the next look");
        audio.flush();
        assert!(audio.is_clip_ready(clip));
        assert_eq!(audio.pending_clips(), 0);
    }

    #[test]
    fn a_play_looks_first_so_a_clip_just_decoded_is_not_missed() {
        let (mut audio, page) = audio();
        let clip = audio.load_clip(b"x").unwrap();
        page.said();
        page.decode(10);
        audio.play_looped(clip, 0.5);
        assert_eq!(page.said(), ["play 10 at 0.5 looped true"]);
    }

    #[test]
    fn volumes_go_by_the_master_and_pitch_is_not_passed() {
        let (mut audio, page) = audio();
        let clip = audio.load_clip(b"x").unwrap();
        page.decode(10);
        page.said();
        audio.set_master_volume(0.5);
        assert_eq!(audio.master_volume(), 0.5);
        let sound = audio.play(clip, 3.0, 2.0);
        assert_eq!(page.said(), ["play 10 at 0.5 looped false"]);
        audio.set_volume(sound, 0.5);
        assert_eq!(page.said(), ["volume 10 0.25"]);
        audio.set_master_volume(9.0);
        assert_eq!(audio.master_volume(), 1.0);
        assert!(page.said().is_empty(), "the master is for the next play");
        assert!(!audio.supports(AudioFeature::PitchShift));
    }

    #[test]
    fn a_volume_and_a_stop_are_for_the_clip_as_they_were() {
        let (mut audio, page) = audio();
        let (a, b) = (
            audio.load_clip(b"a").unwrap(),
            audio.load_clip(b"b").unwrap(),
        );
        page.decode(10);
        page.decode(20);
        let (first, second) = (audio.play(a, 1.0, 1.0), audio.play(b, 1.0, 1.0));
        page.said();
        audio.stop(first);
        assert_eq!(page.said(), ["stop 10"]);
        audio.stop(first);
        audio.set_volume(first, 0.5);
        audio.stop(SoundId::new(99));
        assert!(page.said().is_empty(), "a stopped sound is not there");
        audio.set_volume(second, 0.5);
        assert_eq!(page.said(), ["volume 20 0.5"]);
        audio.stop_all();
        let mut said = page.said();
        said.sort();
        assert_eq!(said, ["stop 10", "stop 20"]);
        audio.stop(second);
        assert!(page.said().is_empty());
    }

    #[test]
    fn a_destroyed_clip_is_deleted_at_once_or_when_the_page_has_decoded_it() {
        let (mut audio, page) = audio();
        let (a, b) = (
            audio.load_clip(b"a").unwrap(),
            audio.load_clip(b"b").unwrap(),
        );
        page.decode(10);
        let sound = audio.play(a, 1.0, 1.0);
        page.said();
        audio.destroy_clip(a);
        audio.destroy_clip(b);
        assert_eq!(page.said(), ["delete 10"]);
        assert!(!audio.is_clip_ready(a));
        assert_eq!(audio.pending_clips(), 0);
        audio.stop(sound);
        audio.play(a, 1.0, 1.0);
        audio.destroy_clip(a);
        audio.flush();
        assert!(page.said().is_empty(), "the page is still decoding b");
        // A delete before then would be undone by the page, which
        // keeps what it decodes: the clip would never be let go.
        page.decode(20);
        audio.flush();
        assert_eq!(page.said(), ["delete 20"]);
        audio.flush();
        assert!(page.said().is_empty());
        assert!(!audio.is_clip_ready(b));
    }

    #[test]
    fn a_volume_that_is_no_number_is_silence() {
        let (mut audio, page) = audio();
        let clip = audio.load_clip(b"x").unwrap();
        page.decode(10);
        page.said();
        let sound = audio.play(clip, f32::NAN, 1.0);
        audio.set_volume(sound, f32::NAN);
        assert_eq!(page.said(), ["play 10 at 0 looped false", "volume 10 0"]);
        audio.set_master_volume(f32::NAN);
        assert_eq!(audio.master_volume(), 0.0);
        audio.play(clip, 1.0, 1.0);
        assert_eq!(page.said(), ["play 10 at 0 looped false"]);
    }

    #[test]
    fn sounds_played_once_are_not_remembered_for_ever() {
        let (mut audio, page) = audio();
        let clip = audio.load_clip(b"x").unwrap();
        page.decode(10);
        let music = audio.play_looped(clip, 1.0);
        let first = audio.play(clip, 1.0, 1.0);
        for _ in 0..(4 * REMEMBERED) {
            audio.play(clip, 1.0, 1.0);
        }
        let last = audio.play(clip, 1.0, 1.0);
        assert_eq!(audio.sound_to_clip.len(), REMEMBERED + 1);
        page.said();
        audio.stop(first);
        assert!(page.said().is_empty(), "long ended");
        audio.set_volume(last, 0.5);
        audio.stop(music);
        assert_eq!(page.said(), ["volume 10 0.5", "stop 10"]);
    }
}
