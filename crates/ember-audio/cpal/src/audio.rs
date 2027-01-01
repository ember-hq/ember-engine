//! [`CpalAudio`]: the `AudioServer` that plays the engine's mixer.
//!
//! The server lives on the game's thread and the mixer on the device's:
//! what a game asks becomes an [`Order`] in a queue the device's
//! callback empties before it mixes. Clips are shared with the mixer,
//! and a destroyed one is kept here until its sounds have faded, so the
//! callback never frees it.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ember_servers::mixer::{Mixer, Order, Pcm, sides, unit};
use ember_servers::{
    AudioClipId, AudioFeature, AudioServer, Buses, Graph, Levels, Mix, PlayOptions, ServerError,
    SoundId,
};

use crate::device::{self, Output};
use crate::feed::{Feed, Told};

/// Orders that can wait for the device's next callback. A game sends a
/// handful a frame; what is over this waits on the game's side.
const QUEUE: usize = 1024;

/// Orders that can wait on the game's side. Only a device that no longer
/// takes any gets there: a sound started or a volume is then dropped.
const LATE: usize = 1 << 16;

/// The rate the mixer has until a device gives its own.
const RATE: u32 = 48_000;

/// How long to wait before opening a device again after it was lost.
const RETRY: Duration = Duration::from_secs(1);

/// The most sound one frame plays unheard while the device is lost, so
/// a game that was held (a window dragged, a breakpoint) does not mix
/// minutes at once.
const UNHEARD: Duration = Duration::from_millis(250);

/// Where the frames go.
enum End {
    /// A device plays them.
    Device(Output),
    /// A device played them and was lost: tried again from `flush`.
    /// Meanwhile the sound goes on unheard, mixed from `flush` up to
    /// `played`, so what the game stops is stopped and its music is
    /// where it would be when a device is back.
    Lost { since: Instant, played: Instant },
    /// There was no device to begin with: nothing is heard.
    Silent,
    /// A [`Tap`] takes them.
    Buffer,
}

pub struct CpalAudio {
    /// First, so it is dropped first: the stream ends before the clips
    /// go, and the device's thread never holds the last of one.
    end: End,
    clips: HashMap<AudioClipId, Arc<Pcm>>,
    /// Destroyed clips whose sounds may still be fading.
    retired: Vec<Arc<Pcm>>,
    orders: SyncSender<Told>,
    /// The orders the queue had no room for, in their order: sent first
    /// as soon as it has.
    late: VecDeque<Told>,
    feed: Arc<Mutex<Feed>>,
    master: f32,
    next_clip: u64,
    next_sound: u64,
    /// The sounds started and not stopped.
    sounds: HashMap<SoundId, Playing>,
    /// The volume groups: the mixer is told each sound's volume with its
    /// group's already in it.
    levels: Levels,
    /// The effects and ducking the mixer was last given.
    graph: Graph,
    /// Buses the mixer let go of.
    /// In a `Mutex` only so the server can be shared: it is reached
    /// through `&mut self`.
    spent: Mutex<Receiver<Buses>>,
    /// The rate to make buses for.
    rate: u32,
    /// A bus for every group, to measure each.
    metered: bool,
    /// Frames a [`Tap`] has taken.
    taken: Arc<AtomicU64>,
    made: Instant,
}

struct Playing {
    clip: AudioClipId,
    /// When one that is not looped is over, on the server's clock.
    ends: Option<Duration>,
    /// Its own volume, before its group's.
    volume: f32,
    group: String,
    /// For how far away it is.
    far: f32,
}

impl Playing {
    fn over(&self, now: Duration) -> bool {
        self.ends.is_some_and(|end| now >= end)
    }
}

/// What a [`CpalAudio`] made by [`CpalAudio::to_buffer`] plays: asked
/// for frames as a device would ask.
pub struct Tap(Arc<Mutex<Feed>>, Arc<AtomicU64>);

impl Tap {
    /// The next `frames` frames, left and right, from -1 to 1.
    pub fn render(&self, frames: usize) -> Vec<[f32; 2]> {
        let mut out = vec![[0.0; 2]; frames];
        if let Ok(mut feed) = self.0.lock() {
            feed.fill(&mut out);
        }
        self.1.fetch_add(frames as u64, Ordering::Relaxed);
        out
    }

    /// The loudest sample of each group's bus since this was last asked,
    /// in the mix's order. Only of a [`metered`](CpalAudio::metered)
    /// server.
    pub fn peaks(&self) -> Vec<f32> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |mut feed| feed.mixer.take_peaks())
    }

    /// How many sounds are playing, those fading out included, as of
    /// the last `render`.
    pub fn voices(&self) -> usize {
        self.0.lock().map_or(0, |feed| feed.mixer.voices())
    }
}

impl CpalAudio {
    /// Sound on the default output device. With no device, or none it
    /// can play on, the server is silent: it never fails, and says so
    /// once in the log, where a silent game would otherwise read as a
    /// playing one.
    pub fn new() -> Self {
        let mut audio = Self::with(RATE, End::Silent);
        match device::open(&audio.feed) {
            Ok(output) => {
                audio.rate = output.rate;
                audio.end = End::Device(output);
            }
            Err(why) => ember_core::log_warn!("{why} (the game runs on without sound)"),
        }
        audio
    }

    /// Sound into a buffer, at `rate` frames a second: no device is
    /// opened, and the [`Tap`] gives what would have been played. For
    /// tests, and for writing a game's sound to a file.
    pub fn to_buffer(rate: u32) -> (Self, Tap) {
        let audio = Self::with(rate, End::Buffer);
        let tap = Tap(audio.feed.clone(), audio.taken.clone());
        (audio, tap)
    }

    fn with(rate: u32, end: End) -> Self {
        let (orders, waiting) = sync_channel(QUEUE);
        let (dropped, spent) = sync_channel(8);
        let feed = Feed {
            mixer: Mixer::new(rate),
            orders: waiting,
            spent: dropped,
            held: Arc::default(),
        };
        Self {
            clips: HashMap::new(),
            retired: Vec::new(),
            orders,
            late: VecDeque::new(),
            feed: Arc::new(Mutex::new(feed)),
            end,
            master: 1.0,
            next_clip: 0,
            next_sound: 0,
            sounds: HashMap::new(),
            levels: Levels::default(),
            graph: Graph::default(),
            spent: Mutex::new(spent),
            rate,
            metered: false,
            taken: Arc::default(),
            made: Instant::now(),
        }
    }

    /// A switch that holds all its sounds where they are, from anywhere:
    /// on while a debugger has the game stopped (ADR-163).
    pub fn hold_switch(&self) -> Arc<AtomicBool> {
        self.feed
            .lock()
            .map_or_else(|e| e.into_inner().held.clone(), |f| f.held.clone())
    }

    /// Give every group a bus of its own, so [`Tap::peaks`] can say how
    /// loud each is. It sounds the same.
    pub fn metered(mut self) -> Self {
        self.metered = true;
        self.wire();
        self
    }

    /// Time as the sounds see it: a buffer's is what was taken from it,
    /// so what is written to a file does not depend on how fast.
    fn now(&self) -> Duration {
        match self.end {
            End::Buffer => Duration::from_secs_f64(
                self.taken.load(Ordering::Relaxed) as f64 / f64::from(self.rate),
            ),
            _ => self.made.elapsed(),
        }
    }

    /// The rate of the device that is playing, if one is.
    pub fn device_rate(&self) -> Option<u32> {
        match &self.end {
            End::Device(output) => Some(output.rate),
            _ => None,
        }
    }

    /// Queue `order` for the mixer. With nobody to take it (no device
    /// from the start) it is dropped, so no clip is held by an order
    /// never read.
    fn tell(&mut self, order: Order) {
        let more = matches!(order, Order::Play { .. } | Order::Volume(..));
        self.send(Told::Order(order), more);
    }

    /// [`tell`](Self::tell) for anything the mixer takes. `more`: it
    /// may be dropped when far too much is waiting.
    fn send(&mut self, told: Told, more: bool) {
        if matches!(self.end, End::Silent) {
            return;
        }
        // An order that ends something is always kept: without it a
        // loop would play on for good.
        if more && self.late.len() >= LATE {
            return;
        }
        self.late.push_back(told);
        self.send_late();
    }

    /// Give the queue the orders it has room for, the oldest first.
    fn send_late(&mut self) {
        while let Some(order) = self.late.pop_front() {
            if let Err(TrySendError::Full(order)) = self.orders.try_send(order) {
                self.late.push_front(order);
                return;
            }
        }
    }

    /// Play `time` of sound to nobody: the orders are taken and every
    /// sound moves on. Only with no device, so the lock is nobody's.
    fn play_unheard(&mut self, time: Duration) {
        let Ok(mut feed) = self.feed.lock() else {
            return;
        };
        let frames = (time.as_secs_f64() * f64::from(feed.mixer.rate())) as usize;
        let mut nobody = [[0.0; 2]; 512];
        let mut left = frames;
        loop {
            let piece = left.min(nobody.len());
            feed.fill(&mut nobody[..piece]);
            left -= piece;
            if left == 0 {
                break;
            }
        }
    }

    /// Give the mixer the mix's buses, when they are not the ones it has.
    fn wire(&mut self) {
        let graph = if self.metered {
            self.levels.mix().full_graph()
        } else {
            self.levels.mix().graph()
        };
        if graph == self.graph {
            return;
        }
        self.graph = graph.clone();
        let buses = Box::new(Buses::new(graph, self.rate));
        self.send(Told::Buses(buses), false);
        if self.graph.buses.is_empty() {
            return;
        }
        let routes: Vec<(SoundId, usize)> = self
            .sounds
            .iter()
            .map(|(id, s)| (*id, self.levels.mix().bus_of(&s.group)))
            .collect();
        for (sound, bus) in routes {
            self.send(Told::Bus(sound, bus), false);
        }
    }

    /// Tell the mixer the volume of every sound again: a group's moved.
    fn follow_levels(&mut self) {
        let now = self.now();
        let volumes: Vec<(SoundId, f32)> = self
            .sounds
            .iter()
            .filter(|(_, s)| !s.over(now))
            .map(|(id, s)| (*id, s.volume * self.levels.gain(&s.group) * s.far))
            .collect();
        for (sound, volume) in volumes {
            self.tell(Order::Volume(sound, volume));
        }
    }

    fn start(&mut self, clip: AudioClipId, options: &PlayOptions) -> SoundId {
        let PlayOptions { volume, looped, .. } = *options;
        let pitch = if looped { 1.0 } else { options.pitch };
        self.next_sound += 1;
        let sound = SoundId::new(self.next_sound);
        if let Some(pcm) = self.clips.get(&clip).cloned() {
            // (what `is_playing` goes by: the mixer is on another thread)
            let seconds = pcm.frames() as f64 / f64::from(pcm.rate());
            let speed = f64::from(if pitch.is_finite() && pitch > 0.0 {
                pitch
            } else {
                1.0
            });
            let ends = (!looped).then(|| self.now() + Duration::from_secs_f64(seconds / speed));
            let group = self
                .levels
                .mix()
                .group_of(options.group, options.path, looped)
                .to_string();
            let far = options.placement.map_or(1.0, |(gain, _)| unit(gain));
            let heard = unit(volume) * self.levels.gain(&group) * far;
            let bus = (!self.graph.buses.is_empty()).then(|| self.levels.mix().bus_of(&group));
            self.sounds.insert(
                sound,
                Playing {
                    clip,
                    ends,
                    volume: unit(volume),
                    group,
                    far,
                },
            );
            self.tell(Order::Play {
                sound,
                of: clip,
                clip: pcm,
                volume: heard,
                pitch,
                looped,
            });
            if let Some(bus) = bus {
                self.send(Told::Bus(sound, bus), true);
            }
            if let Some((_, pan)) = options.placement {
                let (left, right) = sides(pan);
                self.send(Told::Sides(sound, left, right), true);
            }
        }
        sound
    }
}

impl Default for CpalAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioServer for CpalAudio {
    fn play(&mut self, clip: AudioClipId, volume: f32, pitch: f32) -> SoundId {
        self.start(clip, &PlayOptions::new().volume(volume).pitch(pitch))
    }

    fn play_looped(&mut self, clip: AudioClipId, volume: f32) -> SoundId {
        self.start(clip, &PlayOptions::new().volume(volume).looped(true))
    }

    fn play_with(&mut self, clip: AudioClipId, options: &PlayOptions) -> SoundId {
        self.start(clip, options)
    }

    fn set_mix(&mut self, mix: &Mix) {
        self.levels.set_mix(mix.clone());
        self.wire();
        self.follow_levels();
    }

    fn set_placement(&mut self, sound: SoundId, gain: f32, pan: f32) {
        let Some(s) = self.sounds.get_mut(&sound) else {
            return;
        };
        s.far = unit(gain);
        let volume = s.volume * self.levels.gain(&s.group) * s.far;
        self.tell(Order::Volume(sound, volume));
        let (left, right) = sides(pan);
        self.send(Told::Sides(sound, left, right), true);
    }

    fn mix(&self) -> Option<&Mix> {
        Some(self.levels.mix())
    }

    fn set_group_volume(&mut self, group: &str, volume: f32) {
        self.levels.set_player(group, volume);
        self.follow_levels();
    }

    fn group_volume(&self, group: &str) -> f32 {
        self.levels.player(group)
    }

    fn is_clip_ready(&self, clip: AudioClipId) -> bool {
        self.clips.contains_key(&clip)
    }

    fn set_volume(&mut self, sound: SoundId, volume: f32) {
        let volume = match self.sounds.get_mut(&sound) {
            Some(s) => {
                s.volume = unit(volume);
                s.volume * self.levels.gain(&s.group) * s.far
            }
            None => volume,
        };
        self.tell(Order::Volume(sound, volume));
    }

    fn is_playing(&self, sound: SoundId) -> bool {
        self.sounds.get(&sound).is_some_and(|s| !s.over(self.now()))
    }

    fn stop(&mut self, sound: SoundId) {
        self.sounds.remove(&sound);
        self.tell(Order::Stop(sound));
    }

    fn stop_all(&mut self) {
        self.sounds.clear();
        self.tell(Order::StopAll);
    }

    /// Here the master volume is for what is playing too (ADR-142).
    fn set_master_volume(&mut self, volume: f32) {
        let volume = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        // Many games set it every frame.
        if volume != self.master {
            self.master = volume;
            self.tell(Order::Master(volume));
        }
    }

    fn master_volume(&self) -> f32 {
        self.master
    }

    /// Once a frame: send the orders that waited, let go of destroyed
    /// clips whose sounds are gone, and open the device again if it was
    /// lost.
    fn flush(&mut self) {
        self.send_late();
        if let Ok(spent) = self.spent.get_mut() {
            while spent.try_recv().is_ok() {}
        }
        let clock = self.now();
        self.sounds.retain(|_, s| !s.over(clock));
        self.retired.retain(|clip| Arc::strong_count(clip) > 1);
        let now = Instant::now();
        if let End::Device(output) = &self.end
            && output.broken()
        {
            // The stream goes with its `Output`: from here the mixer
            // is this thread's alone.
            self.end = End::Lost {
                since: now,
                played: now,
            };
        }
        let End::Lost { since, played } = self.end else {
            return;
        };
        self.play_unheard(now.duration_since(played).min(UNHEARD));
        self.end = if now.duration_since(since) < RETRY {
            End::Lost { since, played: now }
        } else {
            match device::open(&self.feed) {
                Ok(output) => {
                    self.rate = output.rate;
                    End::Device(output)
                }
                Err(_) => End::Lost {
                    since: now,
                    played: now,
                },
            }
        };
    }

    fn load_clip(&mut self, bytes: &[u8]) -> Result<AudioClipId, ServerError> {
        let pcm = crate::decode(bytes).map_err(ServerError::Backend)?;
        self.next_clip += 1;
        let id = AudioClipId::new(self.next_clip);
        self.clips.insert(id, Arc::new(pcm));
        Ok(id)
    }

    fn destroy_clip(&mut self, clip: AudioClipId) {
        if let Some(pcm) = self.clips.remove(&clip) {
            self.sounds.retain(|_, s| s.clip != clip);
            self.tell(Order::StopClip(clip));
            self.retired.push(pcm);
        }
    }

    fn supports(&self, feature: AudioFeature) -> bool {
        matches!(feature, AudioFeature::PitchShift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::wav;
    use ember_servers::{Ducking, SoundEffect, SoundGroup};

    const RATE: u32 = 8_000;
    /// More frames than a change of volume takes.
    const FADE: usize = 100;

    /// A clip that holds `level` (of 32767) for `frames`.
    fn level(audio: &mut CpalAudio, level: i16, frames: usize) -> AudioClipId {
        audio
            .load_clip(&wav(&vec![level; frames], RATE, 1))
            .unwrap()
    }

    fn last(frames: &[[f32; 2]]) -> f32 {
        frames.last().unwrap()[0]
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn a_clip_is_loaded_played_and_heard() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        assert!(tap.render(8).iter().all(|f| *f == [0.0; 2]));
        let clip = level(&mut audio, 16_384, 400);
        assert!(audio.is_clip_ready(clip));
        let sound = audio.play(clip, 0.5, 1.0);
        assert_eq!(sound.raw(), 1);
        let out = tap.render(800);
        assert!(
            near(out[0][0], 0.25) && near(out[399][1], 0.25),
            "{:?}",
            out[0]
        );
        assert_eq!(out[400], [0.0; 2]);
        assert_eq!(tap.voices(), 0);
    }

    #[test]
    fn a_group_is_heard_on_what_plays_and_on_what_comes() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let clip = level(&mut audio, 16_384, 4_000);
        let cave = SoundGroup::new("cave").volume(0.5);
        audio.set_mix(&Mix::new(vec![cave], vec![("a/".into(), "cave".into())]).unwrap());
        let music = audio.play_looped(clip, 1.0);
        audio.play_with(clip, &PlayOptions::new().path("a/b.wav"));
        assert!(near(last(&tap.render(FADE)), 0.5 + 0.25));
        audio.set_group_volume("music", 0.5);
        assert!(near(last(&tap.render(FADE)), 0.25 + 0.25));
        // A sound's own volume stays under its group's.
        audio.set_volume(music, 0.5);
        assert!(near(last(&tap.render(FADE)), 0.125 + 0.25));
        audio.set_group_volume("cave", 0.0);
        assert!(near(last(&tap.render(FADE)), 0.125));
        // Without the mix the player's volumes stay.
        audio.set_mix(&Mix::default());
        assert_eq!(audio.group_volume("music"), 0.5);
        assert!(near(last(&tap.render(FADE)), 0.125 + 0.5));
    }

    /// A server with `groups` and `ducking`, at [`RATE`].
    fn mixed(groups: Vec<SoundGroup>, ducking: Vec<Ducking>) -> (CpalAudio, Tap) {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let mix = Mix::new(groups, vec![]).and_then(|m| m.ducked(ducking));
        audio.set_mix(&mix.unwrap());
        (audio, tap)
    }

    #[test]
    fn an_echo_comes_back_and_fades() {
        let cave = SoundGroup::new("cave").effect(SoundEffect::Echo {
            seconds: 0.01,
            feedback: 0.5,
            mix: 0.5,
        });
        let (mut audio, tap) = mixed(vec![cave], vec![]);
        let click = level(&mut audio, 16_384, 1);
        audio.play_with(click, &PlayOptions::new().group("cave"));
        let out = tap.render(1_000);
        // 80 frames are 10 ms: the echo, then the echo of it.
        for (at, want) in [(0, 0.5), (80, 0.25), (160, 0.125), (240, 0.0625)] {
            assert!(near(out[at][0], want), "{at}: {}", out[at][0]);
        }
        assert_eq!((out[1], out[79], out[81]), ([0.0; 2], [0.0; 2], [0.0; 2]));
        // A sound of another group goes by it.
        audio.play(click, 1.0, 1.0);
        assert_eq!(tap.render(200)[80], [0.0; 2]);
    }

    #[test]
    fn a_low_pass_keeps_what_is_slow_and_a_high_pass_takes_it_away() {
        for (effect, want) in [
            (SoundEffect::LowPass { hertz: 1_000.0 }, 0.5),
            (SoundEffect::HighPass { hertz: 1_000.0 }, 0.0),
        ] {
            // In a group inside one with no effect: both are on the way.
            let inner = SoundGroup::new("in").parent("cave").effect(effect);
            let (mut audio, tap) = mixed(vec![SoundGroup::new("cave"), inner], vec![]);
            let flat = level(&mut audio, 16_384, 800);
            audio.play_with(flat, &PlayOptions::new().group("in"));
            let out = tap.render(400);
            assert!(near(last(&out), want), "{effect:?}: {}", last(&out));
        }
    }

    #[test]
    fn music_is_turned_down_while_a_voice_sounds_and_comes_back() {
        let rule = Ducking::new("music", "voice", 0.5).times(0.01, 0.02);
        let (mut audio, tap) = mixed(vec![], vec![rule]);
        let long = level(&mut audio, 16_384, 800);
        let line = level(&mut audio, 1, 200);
        audio.play_looped(long, 1.0);
        assert!(near(last(&tap.render(100)), 0.5));
        audio.play_with(line, &PlayOptions::new().group("voice"));
        let out = tap.render(600);
        // Half way down after half the attack's 80 frames.
        assert!(near(out[39][0], 0.375), "{}", out[39][0]);
        assert!(near(out[150][0], 0.25), "{}", out[150][0]);
        // The line ends at 200; the release's 160 frames from there.
        assert!(near(out[279][0], 0.375), "{}", out[279][0]);
        assert!(near(out[500][0], 0.5), "{}", out[500][0]);
        // One nobody can hear ducks nothing.
        let quiet = audio.play_with(line, &PlayOptions::new().group("voice").volume(0.0));
        assert!(near(last(&tap.render(150)), 0.5));
        audio.stop(quiet);
    }

    #[test]
    fn with_effects_the_samples_do_not_depend_on_how_they_are_asked_for() {
        let run = |piece: usize| {
            let cave = SoundGroup::new("cave")
                .effect(SoundEffect::Echo {
                    seconds: 0.05,
                    feedback: 0.4,
                    mix: 0.5,
                })
                .effect(SoundEffect::LowPass { hertz: 900.0 });
            let rule = Ducking::new("music", "cave", 0.3).times(0.03, 0.2);
            let (mut audio, tap) = mixed(vec![cave], vec![rule]);
            let clip = level(&mut audio, 16_384, 700);
            audio.play_looped(clip, 0.5);
            audio.play_with(clip, &PlayOptions::new().group("cave"));
            let mut out = Vec::new();
            while out.len() < 4_000 {
                out.extend(tap.render(piece.min(4_000 - out.len())));
            }
            out
        };
        let whole = run(4_000);
        for piece in [1, 37, 512, 513] {
            assert!(run(piece) == whole, "in pieces of {piece}");
        }
    }

    #[test]
    fn a_new_mix_reaches_what_is_playing_and_the_old_buses_are_freed() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let flat = level(&mut audio, 16_384, 800);
        audio.play_looped(flat, 1.0);
        assert!(near(last(&tap.render(FADE)), 0.5));
        let thin = SoundGroup::new("music").effect(SoundEffect::HighPass { hertz: 1_000.0 });
        audio.set_mix(&Mix::new(vec![thin], vec![]).unwrap());
        assert!(near(last(&tap.render(400)), 0.0));
        audio.set_mix(&Mix::default());
        assert!(near(last(&tap.render(FADE)), 0.5));
        audio.flush();
        assert!(audio.spent.get_mut().unwrap().try_recv().is_err(), "taken");
    }

    #[test]
    fn pitch_is_heard_and_said_to_be() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        assert!(audio.supports(AudioFeature::PitchShift));
        assert!(!audio.supports(AudioFeature::PositionalAudio));
        let clip = level(&mut audio, 16_384, 400);
        audio.play(clip, 1.0, 2.0);
        let out = tap.render(800);
        assert!(out[199][0] > 0.4 && out[200][0] == 0.0, "half as long");
    }

    #[test]
    fn a_volume_and_a_stop_are_for_the_one_sound() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let clip = level(&mut audio, 8_192, 4000);
        let (a, b, c) = (
            audio.play_looped(clip, 1.0),
            audio.play_looped(clip, 1.0),
            audio.play(clip, 1.0, 1.0),
        );
        assert!(near(last(&tap.render(FADE)), 0.75));
        audio.set_volume(a, 0.0);
        audio.stop(b);
        assert!(near(last(&tap.render(FADE)), 0.25), "the third alone");
        assert_eq!(tap.voices(), 2);
        audio.stop(c);
        audio.set_volume(a, 1.0);
        assert!(near(last(&tap.render(FADE)), 0.25), "the first is back");
        audio.stop_all();
        assert_eq!((last(&tap.render(FADE)), tap.voices()), (0.0, 0));
    }

    #[test]
    fn the_master_volume_is_kept_and_heard_on_what_plays() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let clip = level(&mut audio, 16_384, 64);
        audio.play_looped(clip, 1.0);
        tap.render(FADE);
        audio.set_master_volume(0.5);
        assert_eq!(audio.master_volume(), 0.5);
        assert!(near(last(&tap.render(FADE)), 0.25));
        audio.set_master_volume(7.0);
        assert_eq!(audio.master_volume(), 1.0);
        audio.set_master_volume(-1.0);
        assert_eq!(audio.master_volume(), 0.0);
        assert_eq!(last(&tap.render(FADE)), 0.0);
    }

    #[test]
    fn a_destroyed_clip_stops_and_is_let_go_once_its_sounds_are_gone() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let clip = level(&mut audio, 16_384, 64);
        let kept = level(&mut audio, 8_192, 64);
        audio.play_looped(clip, 1.0);
        audio.play_looped(kept, 1.0);
        tap.render(FADE);
        audio.destroy_clip(clip);
        assert!(!audio.is_clip_ready(clip) && audio.is_clip_ready(kept));
        // Still fading in the mixer: not let go yet.
        audio.flush();
        assert_eq!(audio.retired.len(), 1);
        assert!(near(last(&tap.render(FADE)), 0.25), "the other plays on");
        audio.flush();
        assert!(audio.retired.is_empty());
        // Played again: a sound number, and nothing more heard.
        let sound = audio.play(clip, 1.0, 1.0);
        assert_eq!(sound.raw(), 3);
        assert_eq!(tap.voices(), 1);
        audio.destroy_clip(clip);
    }

    #[test]
    fn what_is_not_there_is_ignored() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let unknown = AudioClipId::new(999);
        assert!(!audio.is_clip_ready(unknown));
        assert_eq!(audio.play(unknown, 1.0, 1.0).raw(), 1);
        assert_eq!(audio.play_looped(unknown, 1.0).raw(), 2);
        audio.stop(SoundId::new(999));
        audio.set_volume(SoundId::new(999), 0.5);
        audio.destroy_clip(unknown);
        audio.stop_all();
        audio.flush();
        assert_eq!(tap.voices(), 0);
        assert!(matches!(
            audio.load_clip(b"not a sound"),
            Err(ServerError::Backend(_))
        ));
    }

    #[test]
    fn with_or_without_a_device_it_starts_and_takes_everything() {
        // On a machine with sound this opens the device and plays
        // silence; on one without, it is the silent server.
        let mut audio = CpalAudio::new();
        if let Some(rate) = audio.device_rate() {
            assert!(rate >= 8_000, "{rate}");
        }
        let clip = level(&mut audio, 0, 64);
        let sound = audio.play_looped(clip, 0.0);
        audio.set_volume(sound, 0.0);
        audio.set_master_volume(0.0);
        audio.flush();
        audio.stop(sound);
        audio.destroy_clip(clip);
        audio.stop_all();
        audio.flush();
    }

    #[test]
    fn while_a_device_is_lost_the_sound_goes_on_unheard() {
        let now = Instant::now();
        let lost = End::Lost {
            since: now,
            played: now,
        };
        let mut audio = CpalAudio::with(RATE, lost);
        let (short, long) = (
            level(&mut audio, 16_384, 480),
            level(&mut audio, 16_384, 64),
        );
        audio.play(short, 1.0, 1.0);
        let music = audio.play_looped(long, 1.0);
        let voices = |audio: &CpalAudio| audio.feed.lock().unwrap().mixer.voices();
        audio.play_unheard(Duration::ZERO);
        assert_eq!(voices(&audio), 2, "orders are taken with no device");
        // 480 frames are 10 ms at 48,000: the short one ends unheard.
        audio.play_unheard(Duration::from_millis(100));
        assert_eq!(voices(&audio), 1);
        audio.stop(music);
        audio.play_unheard(Duration::from_millis(100));
        assert_eq!(voices(&audio), 0, "what the game stopped is stopped");
        audio.destroy_clip(long);
        audio.play_unheard(Duration::from_millis(10));
        audio.retired.retain(|clip| Arc::strong_count(clip) > 1);
        assert!(audio.retired.is_empty());
    }

    #[test]
    fn a_stop_is_never_lost_however_much_is_asked_at_once() {
        let (mut audio, tap) = CpalAudio::to_buffer(RATE);
        let clip = level(&mut audio, 16_384, 64);
        // More than the queue holds, before the device takes any.
        let music = audio.play_looped(clip, 1.0);
        for i in 0..(3 * QUEUE) {
            audio.set_volume(music, (i % 2) as f32);
        }
        audio.stop(music);
        let next = audio.play_looped(clip, 0.5);
        for _ in 0..4 {
            audio.flush();
            tap.render(FADE);
        }
        assert_eq!(tap.voices(), 1, "the first stopped, the next plays");
        assert!(near(last(&tap.render(FADE)), 0.25));
        audio.stop(next);
        tap.render(FADE);
        assert_eq!(tap.voices(), 0);
    }

    #[test]
    fn a_device_that_takes_nothing_does_not_fill_the_memory() {
        let (mut audio, _tap) = CpalAudio::to_buffer(RATE);
        let sound = SoundId::new(1);
        for _ in 0..(2 * LATE) {
            audio.set_volume(sound, 0.5);
        }
        assert_eq!(audio.late.len(), LATE);
        audio.stop(sound);
        assert_eq!(audio.late.len(), LATE + 1, "a stop is kept all the same");
    }

    #[test]
    fn a_master_volume_told_again_is_no_order() {
        let (mut audio, _tap) = CpalAudio::to_buffer(RATE);
        for _ in 0..(2 * QUEUE) {
            audio.set_master_volume(0.5);
        }
        assert!(audio.late.is_empty());
        let waiting = audio.feed.lock().unwrap().orders.try_iter().count();
        assert_eq!(waiting, 1);
    }

    #[test]
    fn with_no_device_no_clip_is_held_by_an_order_nobody_reads() {
        let mut audio = CpalAudio::with(RATE, End::Silent);
        let clip = level(&mut audio, 16_384, 64);
        for _ in 0..(2 * QUEUE) {
            audio.play_looped(clip, 1.0);
        }
        audio.destroy_clip(clip);
        audio.flush();
        assert!(audio.retired.is_empty());
    }
}
