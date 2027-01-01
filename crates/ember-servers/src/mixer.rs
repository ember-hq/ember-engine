//! What is heard, as numbers (ADR-142).
//!
//! A [`Mixer`] is told what to play ([`Order`]) and asked for frames
//! ([`Mixer::render`]). It has no device, no clock and no thread: the
//! same orders and the same number of frames give the same samples,
//! however the frames are asked for. A backend gives it a device (it
//! renders in the device's callback); a test gives it a buffer.
//!
//! A sound is a voice that walks a clip ([`Pcm`]) at a step: the clip's
//! rate against the mixer's, times the pitch, on a straight line
//! between two samples. A change of volume, a stop and the master
//! volume are spread over a few milliseconds ([`RAMP_SECONDS`]) so they
//! do not click.

use std::sync::Arc;

use crate::buses::BLOCK;
use crate::{AudioClipId, Buses, SoundId};

/// The most sounds at once. One more takes the place of the oldest one
/// that is not looped; when every voice is looped, it is not played.
pub const MAX_VOICES: usize = 64;

/// How long a change of volume takes, a stop included.
pub const RAMP_SECONDS: f32 = 0.005;

/// The lowest and highest pitch played; outside, the nearest.
const PITCH: (f32, f32) = (1.0 / 64.0, 64.0);

/// A decoded clip: 16-bit samples, one or two channels, at its own
/// rate. Stereo is interleaved, left first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcm {
    rate: u32,
    channels: u8,
    samples: Box<[i16]>,
}

impl Pcm {
    /// A clip of `samples` at `rate` frames a second. `None` for a
    /// rate of 0 or channels other than one or two. Half a frame at
    /// the end is left out.
    pub fn new(rate: u32, channels: u16, mut samples: Vec<i16>) -> Option<Self> {
        if rate == 0 || !(1..=2).contains(&channels) {
            return None;
        }
        samples.truncate(samples.len() - samples.len() % channels as usize);
        Some(Self {
            rate,
            channels: channels as u8,
            samples: samples.into_boxed_slice(),
        })
    }

    /// The same from samples of -1 to 1, as a decoder gives them:
    /// rounded to 16 bits, what is louder than 1 cut there.
    pub fn from_floats(rate: u32, channels: u16, samples: &[f32]) -> Option<Self> {
        let to_16 = |s: &f32| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        Self::new(rate, channels, samples.iter().map(to_16).collect())
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> u16 {
        u16::from(self.channels)
    }

    /// How many frames it has: samples of one channel.
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels as usize
    }

    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.rate as f32
    }

    /// Frame `i`, left and right, from -1 to 1.
    fn frame(&self, i: usize) -> [f32; 2] {
        const UNIT: f32 = 1.0 / 32767.0;
        if self.channels == 1 {
            let s = f32::from(self.samples[i]) * UNIT;
            [s, s]
        } else {
            [
                f32::from(self.samples[2 * i]) * UNIT,
                f32::from(self.samples[2 * i + 1]) * UNIT,
            ]
        }
    }
}

/// What a mixer is told. A backend whose mixer lives on the device's
/// thread sends these to it.
#[derive(Debug, Clone)]
pub enum Order {
    /// Start `sound`: `clip` (known as `of`) at `volume` (0 to 1) and
    /// `pitch` (1 is as recorded), once or on a loop.
    Play {
        sound: SoundId,
        of: AudioClipId,
        clip: Arc<Pcm>,
        volume: f32,
        pitch: f32,
        looped: bool,
    },
    /// Move one sound's volume. A sound that ended is not there.
    Volume(SoundId, f32),
    /// End one sound.
    Stop(SoundId),
    /// End every sound of a clip (the clip is being destroyed).
    StopClip(AudioClipId),
    /// End every sound.
    StopAll,
    /// The volume of everything, sounds already playing included.
    Master(f32),
}

struct Voice {
    sound: SoundId,
    of: AudioClipId,
    clip: Arc<Pcm>,
    /// Where it is in the clip, in the clip's frames.
    at: f64,
    /// How far it moves for one frame of the mixer.
    step: f64,
    volume: f32,
    target: f32,
    /// What each side is multiplied by, and where that is going.
    sides: [f32; 2],
    sides_to: [f32; 2],
    /// The bus it draws on, when the mix has buses.
    bus: Option<usize>,
    looped: bool,
    /// Fading out: gone when its volume is 0.
    ending: bool,
    /// When it started, among the mixer's plays.
    order: u64,
}

impl Voice {
    /// Add its next frames to `out`: how many it gave, and whether there
    /// is more of it.
    fn draw(&mut self, out: &mut [[f32; 2]], ramp: f32) -> (usize, bool) {
        let frames = self.clip.frames();
        let length = frames as f64;
        for (given, frame) in out.iter_mut().enumerate() {
            if self.at >= length {
                if !self.looped {
                    return (given, false);
                }
                self.at %= length;
            }
            self.volume += (self.target - self.volume).clamp(-ramp, ramp);
            if self.ending && self.volume <= 0.0 {
                return (given, false);
            }
            let i = self.at as usize;
            let next = match i + 1 {
                n if n < frames => n,
                _ if self.looped => 0,
                _ => i,
            };
            let (a, b) = (self.clip.frame(i), self.clip.frame(next));
            let t = (self.at - i as f64) as f32;
            for side in 0..2 {
                self.sides[side] += (self.sides_to[side] - self.sides[side]).clamp(-ramp, ramp);
                frame[side] += (a[side] + (b[side] - a[side]) * t) * self.volume * self.sides[side];
            }
            self.at += self.step;
        }
        // Ended on this piece's last frame: gone before the next.
        (out.len(), self.looped || self.at < length)
    }
}

/// Mixes what it was told to play into stereo frames at one rate.
pub struct Mixer {
    rate: u32,
    voices: Vec<Voice>,
    master: f32,
    master_target: f32,
    plays: u64,
    buses: Buses,
}

impl Mixer {
    /// A mixer for a device of `rate` frames a second (at least 1).
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1),
            voices: Vec::with_capacity(MAX_VOICES),
            master: 1.0,
            master_target: 1.0,
            plays: 0,
            buses: Buses::default(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Go on at another rate (the device was changed for another):
    /// what is playing keeps its place and its pitch.
    pub fn set_rate(&mut self, rate: u32) {
        let rate = rate.max(1);
        let change = f64::from(self.rate) / f64::from(rate);
        for v in &mut self.voices {
            v.step *= change;
        }
        self.rate = rate;
        self.buses.set_rate(rate);
    }

    /// Run sounds through `buses` from here on, and give the old ones
    /// back: whoever may free memory drops them. Every sound goes
    /// straight out until [`set_bus`](Self::set_bus) says otherwise.
    /// Buses made for another rate are remade, which takes memory.
    pub fn set_buses(&mut self, mut buses: Buses) -> Buses {
        if !buses.is_empty() && buses.rate() != self.rate {
            buses.set_rate(self.rate);
        }
        for v in &mut self.voices {
            v.bus = None;
        }
        std::mem::replace(&mut self.buses, buses)
    }

    /// The loudest sample each bus put out since this was last asked, by
    /// bus. It takes memory: not for a device's thread.
    pub fn take_peaks(&mut self) -> Vec<f32> {
        self.buses.take_peaks()
    }

    /// Draw `sound` on a bus.
    pub fn set_bus(&mut self, sound: SoundId, bus: usize) {
        for v in self.voices.iter_mut().filter(|v| v.sound == sound) {
            v.bus = Some(bus);
        }
    }

    /// How many sounds are playing, those fading out included.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// Whether `sound` is playing and was not told to stop.
    pub fn is_playing(&self, sound: SoundId) -> bool {
        self.voices.iter().any(|v| v.sound == sound && !v.ending)
    }

    pub fn tell(&mut self, order: Order) {
        match order {
            Order::Play {
                sound,
                of,
                clip,
                volume,
                pitch,
                looped,
            } => self.play(sound, of, clip, volume, pitch, looped),
            Order::Volume(sound, volume) => {
                let volume = unit(volume);
                for v in self.voices.iter_mut().filter(|v| v.sound == sound) {
                    if !v.ending {
                        v.target = volume;
                    }
                }
            }
            Order::Stop(sound) => self.end(|v| v.sound == sound),
            Order::StopClip(of) => self.end(|v| v.of == of),
            Order::StopAll => self.end(|_| true),
            Order::Master(volume) => self.master_target = unit(volume),
        }
    }

    /// What `sound`'s left and right are multiplied by, 0 to 1 each
    /// (see [`sides`]). Before it is first heard this is at once;
    /// after, it moves there over [`RAMP_SECONDS`].
    pub fn set_sides(&mut self, sound: SoundId, left: f32, right: f32) {
        let to = [unit(left), unit(right)];
        for v in self.voices.iter_mut().filter(|v| v.sound == sound) {
            v.sides_to = to;
            if v.at == 0.0 {
                v.sides = to;
            }
        }
    }

    fn play(
        &mut self,
        sound: SoundId,
        of: AudioClipId,
        clip: Arc<Pcm>,
        volume: f32,
        pitch: f32,
        looped: bool,
    ) {
        if clip.frames() == 0 {
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            // A voice that is fading out is all but gone, looped or
            // not: it goes first. Then the oldest that is not looped.
            let oldest = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.ending || !v.looped)
                .min_by_key(|(_, v)| (!v.ending, v.order))
                .map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    self.voices.swap_remove(i);
                }
                None => return,
            }
        }
        let volume = unit(volume);
        self.plays += 1;
        self.voices.push(Voice {
            sound,
            of,
            step: f64::from(clip.rate) / f64::from(self.rate) * f64::from(playable_pitch(pitch)),
            clip,
            at: 0.0,
            volume,
            target: volume,
            sides: [1.0; 2],
            sides_to: [1.0; 2],
            bus: None,
            looped,
            ending: false,
            order: self.plays,
        });
    }

    fn end(&mut self, which: impl Fn(&Voice) -> bool) {
        for v in self.voices.iter_mut().filter(|v| which(v)) {
            v.ending = true;
            v.target = 0.0;
        }
    }

    /// The next frames, left and right, from -1 to 1: what is in `out`
    /// is replaced. It takes no memory and gives none back, but for a
    /// clip whose last holder was a sound that ended here: a backend
    /// keeps its clips until their sounds are gone.
    pub fn render(&mut self, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        let ramp = 1.0 / (self.rate as f32 * RAMP_SECONDS);
        if self.buses.is_empty() {
            self.voices.retain_mut(|v| v.draw(out, ramp).1);
        } else {
            for block in out.chunks_mut(BLOCK) {
                let buses = &mut self.buses;
                buses.clear(block.len());
                self.voices.retain_mut(|v| {
                    // One nobody can hear ducks nothing.
                    let heard = !v.ending && v.target > 0.0;
                    let bus = v.bus;
                    let into = bus.and_then(|b| buses.frames(b));
                    let (frames, stays) = match into {
                        Some(into) => v.draw(&mut into[..block.len()], ramp),
                        None => v.draw(block, ramp),
                    };
                    if let (Some(bus), true) = (bus, heard) {
                        buses.sounded(bus, frames);
                    }
                    stays
                });
                buses.mix_into(block);
            }
        }
        for frame in out.iter_mut() {
            self.master += (self.master_target - self.master).clamp(-ramp, ramp);
            frame[0] = (frame[0] * self.master).clamp(-1.0, 1.0);
            frame[1] = (frame[1] * self.master).clamp(-1.0, 1.0);
        }
    }
}

/// The left and right of a sound at `pan`, -1 (left) to 1 (right): equal
/// power, so it does not get quieter as it crosses, and both full in the
/// middle, so a sound with no place is as it was.
pub fn sides(pan: f32) -> (f32, f32) {
    if pan.is_nan() || pan == 0.0 {
        return (1.0, 1.0);
    }
    let turn = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let loud = |s: f32| (std::f32::consts::SQRT_2 * s).clamp(0.0, 1.0);
    (loud(turn.cos()), loud(turn.sin()))
}

/// A volume: 0 to 1, and 0 for what is not a number.
pub fn unit(volume: f32) -> f32 {
    if volume.is_nan() {
        0.0
    } else {
        volume.clamp(0.0, 1.0)
    }
}

/// A pitch that can be played: 1/64 to 64, and 1 (as recorded) for what
/// is no pitch (0, less, not a number).
pub fn playable_pitch(pitch: f32) -> f32 {
    if pitch.is_finite() && pitch > 0.0 {
        pitch.clamp(PITCH.0, PITCH.1)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 8_000;
    /// Frames a change of volume takes at `RATE`.
    const RAMP: usize = (RATE as f32 * RAMP_SECONDS) as usize;

    fn clip(rate: u32, samples: &[f32]) -> Arc<Pcm> {
        Arc::new(Pcm::from_floats(rate, 1, samples).unwrap())
    }

    /// A clip that holds `value` for `frames`.
    fn level(value: f32, frames: usize) -> Arc<Pcm> {
        clip(RATE, &vec![value; frames])
    }

    fn play(sound: u64, of: u64, clip: &Arc<Pcm>, volume: f32) -> Order {
        Order::Play {
            sound: SoundId::new(sound),
            of: AudioClipId::new(of),
            clip: clip.clone(),
            volume,
            pitch: 1.0,
            looped: false,
        }
    }

    fn looped(sound: u64, clip: &Arc<Pcm>, volume: f32) -> Order {
        Order::Play {
            sound: SoundId::new(sound),
            of: AudioClipId::new(sound),
            clip: clip.clone(),
            volume,
            pitch: 1.0,
            looped: true,
        }
    }

    fn pitched(clip: &Arc<Pcm>, pitch: f32) -> Order {
        Order::Play {
            sound: SoundId::new(1),
            of: AudioClipId::new(1),
            clip: clip.clone(),
            volume: 1.0,
            pitch,
            looped: false,
        }
    }

    fn render(mixer: &mut Mixer, frames: usize) -> Vec<[f32; 2]> {
        let mut out = vec![[9.0; 2]; frames];
        mixer.render(&mut out);
        out
    }

    fn left(frames: &[[f32; 2]]) -> Vec<f32> {
        frames.iter().map(|f| f[0]).collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.0005
    }

    #[test]
    fn a_clip_wants_a_rate_and_one_or_two_channels() {
        assert!(Pcm::new(0, 1, vec![1]).is_none());
        assert!(Pcm::new(8_000, 0, vec![1]).is_none());
        assert!(Pcm::new(8_000, 3, vec![1, 2, 3]).is_none());
        let stereo = Pcm::new(8_000, 2, vec![1, 2, 3]).unwrap();
        assert_eq!((stereo.frames(), stereo.channels()), (1, 2));
        let loud = Pcm::from_floats(4, 1, &[2.0, -2.0, 0.5, 0.0]).unwrap();
        assert_eq!(&*loud.samples, &[32767, -32767, 16384, 0]);
        assert_eq!(loud.seconds(), 1.0);
    }

    #[test]
    fn with_nothing_to_play_it_is_silent() {
        let mut mixer = Mixer::new(RATE);
        assert!(render(&mut mixer, 16).iter().all(|f| *f == [0.0; 2]));
    }

    #[test]
    fn a_sound_is_its_clip_at_its_volume_and_then_it_is_gone() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(play(1, 1, &clip(RATE, &[0.5, -0.5, 1.0, 0.25]), 0.5));
        assert!(mixer.is_playing(SoundId::new(1)));
        let out = left(&render(&mut mixer, 6));
        for (got, want) in out.iter().zip([0.25, -0.25, 0.5, 0.125, 0.0, 0.0]) {
            assert!(near(*got, want), "{out:?}");
        }
        assert_eq!(mixer.voices(), 0);
        assert!(!mixer.is_playing(SoundId::new(1)));
    }

    #[test]
    fn a_sound_that_ends_with_the_piece_is_gone_before_the_next() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(play(1, 1, &level(0.5, 4), 1.0));
        render(&mut mixer, 4);
        assert_eq!(mixer.voices(), 0);
    }

    #[test]
    fn stereo_keeps_its_sides_and_mono_is_on_both() {
        let mut mixer = Mixer::new(RATE);
        let stereo = Arc::new(Pcm::from_floats(RATE, 2, &[0.5, -0.25, 0.5, -0.25]).unwrap());
        mixer.tell(play(1, 1, &stereo, 1.0));
        let out = render(&mut mixer, 2);
        assert!(near(out[0][0], 0.5) && near(out[0][1], -0.25), "{out:?}");
        mixer.tell(play(2, 2, &level(0.5, 2), 1.0));
        let out = render(&mut mixer, 2);
        assert!(near(out[1][0], 0.5) && near(out[1][1], 0.5), "{out:?}");
    }

    #[test]
    fn pitch_is_how_fast_the_clip_is_walked() {
        let ramp: Vec<f32> = (0..800).map(|i| i as f32 / 1000.0).collect();
        let ends = |pitch: f32| {
            let mut mixer = Mixer::new(RATE);
            mixer.tell(pitched(&clip(RATE, &ramp), pitch));
            let out = left(&render(&mut mixer, 4000));
            (out.iter().rposition(|s| *s != 0.0).unwrap(), out)
        };
        let (end, out) = ends(1.0);
        assert_eq!(end, 799);
        assert!(near(out[400], 0.4));
        let (end, out) = ends(2.0);
        assert_eq!(end, 399);
        assert!(near(out[200], 0.4), "twice as fast: {}", out[200]);
        let (end, out) = ends(0.5);
        assert_eq!(end, 1599);
        // Between two samples, on the line from one to the next.
        assert!(near(out[801], 0.4005), "half as fast: {}", out[801]);
    }

    #[test]
    fn a_pitch_that_is_no_pitch_plays_as_recorded() {
        for pitch in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let mut mixer = Mixer::new(RATE);
            mixer.tell(pitched(&level(0.5, 100), pitch));
            let out = left(&render(&mut mixer, 200));
            assert_eq!(out.iter().filter(|s| **s != 0.0).count(), 100, "{pitch}");
        }
    }

    #[test]
    fn a_clip_of_another_rate_lasts_as_long() {
        // Half the mixer's rate: each of its frames is two of ours.
        let ramp: Vec<f32> = (0..400).map(|i| i as f32 / 1000.0).collect();
        let mut mixer = Mixer::new(RATE);
        mixer.tell(pitched(&clip(RATE / 2, &ramp), 1.0));
        let out = left(&render(&mut mixer, 1000));
        assert_eq!(out.iter().rposition(|s| *s != 0.0).unwrap(), 799);
        assert!(near(out[400], 0.2) && near(out[401], 0.2005));
    }

    #[test]
    fn at_another_rate_what_is_playing_keeps_its_place_and_pitch() {
        let ramp: Vec<f32> = (0..800).map(|i| i as f32 / 1000.0).collect();
        let mut mixer = Mixer::new(RATE);
        mixer.tell(pitched(&clip(RATE, &ramp), 1.0));
        render(&mut mixer, 400);
        mixer.set_rate(2 * RATE);
        assert_eq!(mixer.rate(), 2 * RATE);
        // 400 frames of the clip are left: 800 at twice the rate.
        let out = left(&render(&mut mixer, 1000));
        assert!(near(out[0], 0.4) && near(out[1], 0.4005), "{:?}", &out[..2]);
        assert_eq!(out.iter().rposition(|s| *s != 0.0).unwrap(), 799);
    }

    #[test]
    fn a_loop_goes_round_with_no_gap() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &clip(RATE, &[0.1, 0.2, 0.3]), 1.0));
        let out = left(&render(&mut mixer, 8));
        for (got, want) in out.iter().zip([0.1, 0.2, 0.3, 0.1, 0.2, 0.3, 0.1, 0.2]) {
            assert!(near(*got, want), "{out:?}");
        }
        assert_eq!(mixer.voices(), 1);
        // Between its last sample and its first, the line goes on.
        let mut mixer = Mixer::new(RATE);
        mixer.tell(Order::Play {
            sound: SoundId::new(1),
            of: AudioClipId::new(1),
            clip: clip(RATE, &[0.2, 0.4]),
            volume: 1.0,
            pitch: 0.5,
            looped: true,
        });
        let out = left(&render(&mut mixer, 5));
        for (got, want) in out.iter().zip([0.2, 0.3, 0.4, 0.3, 0.2]) {
            assert!(near(*got, want), "{out:?}");
        }
    }

    #[test]
    fn a_change_of_volume_is_spread_and_does_not_click() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &level(1.0, 64), 1.0));
        render(&mut mixer, 10);
        mixer.tell(Order::Volume(SoundId::new(1), 0.0));
        let out = left(&render(&mut mixer, 2 * RAMP));
        let step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(step < 1.5 / RAMP as f32, "largest step {step}");
        assert!(out[0] < 1.0 && out[RAMP / 2] > 0.3 && out[RAMP / 2] < 0.7);
        assert!(near(out[RAMP + 1], 0.0));
        // Quiet is not stopped: it is still there, and comes back.
        assert!(mixer.is_playing(SoundId::new(1)));
        mixer.tell(Order::Volume(SoundId::new(1), 5.0));
        assert!(near(
            *left(&render(&mut mixer, 2 * RAMP)).last().unwrap(),
            1.0
        ));
    }

    #[test]
    fn a_stop_fades_out_and_then_the_sound_is_gone() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &level(1.0, 64), 1.0));
        render(&mut mixer, 10);
        mixer.tell(Order::Stop(SoundId::new(1)));
        assert!(!mixer.is_playing(SoundId::new(1)));
        let out = left(&render(&mut mixer, 2 * RAMP));
        assert!(out[0] > 0.9 && out[RAMP / 2] > 0.3, "{:?}", &out[..4]);
        assert!(out[RAMP + 1..].iter().all(|s| *s == 0.0));
        assert_eq!(mixer.voices(), 0);
        // A volume for a sound that is ending does not bring it back,
        // and what is not there is not an error.
        mixer.tell(looped(2, &level(1.0, 64), 1.0));
        mixer.tell(Order::Stop(SoundId::new(2)));
        mixer.tell(Order::Volume(SoundId::new(2), 1.0));
        mixer.tell(Order::Stop(SoundId::new(77)));
        mixer.tell(Order::Volume(SoundId::new(77), 1.0));
        render(&mut mixer, 2 * RAMP);
        assert_eq!(mixer.voices(), 0);
    }

    #[test]
    fn a_volume_and_a_stop_are_for_one_sound_not_for_its_clip() {
        let mut mixer = Mixer::new(RATE);
        let step = level(0.25, 4000);
        mixer.tell(play(1, 7, &step, 1.0));
        mixer.tell(play(2, 7, &step, 1.0));
        mixer.tell(play(3, 7, &step, 1.0));
        mixer.tell(Order::Volume(SoundId::new(1), 0.0));
        mixer.tell(Order::Stop(SoundId::new(2)));
        let out = left(&render(&mut mixer, 4 * RAMP));
        assert!(near(*out.last().unwrap(), 0.25), "the third alone is heard");
        assert_eq!(mixer.voices(), 2);
        assert!(mixer.is_playing(SoundId::new(1)) && mixer.is_playing(SoundId::new(3)));
    }

    #[test]
    fn stopping_a_clip_ends_its_sounds_and_stop_all_every_sound() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(play(1, 7, &level(0.25, 4000), 1.0));
        mixer.tell(play(2, 7, &level(0.25, 4000), 1.0));
        mixer.tell(play(3, 8, &level(0.5, 4000), 1.0));
        mixer.tell(Order::StopClip(AudioClipId::new(7)));
        let out = left(&render(&mut mixer, 4 * RAMP));
        assert!(near(*out.last().unwrap(), 0.5));
        assert_eq!(mixer.voices(), 1);
        mixer.tell(Order::StopAll);
        let out = left(&render(&mut mixer, 4 * RAMP));
        assert_eq!((*out.last().unwrap(), mixer.voices()), (0.0, 0));
    }

    #[test]
    fn the_master_volume_is_for_what_is_playing_too() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &level(0.8, 64), 1.0));
        render(&mut mixer, 10);
        mixer.tell(Order::Master(0.5));
        let out = left(&render(&mut mixer, 2 * RAMP));
        assert!(
            out[0] < 0.8 && out[0] > 0.7,
            "spread, not a step: {}",
            out[0]
        );
        assert!(near(*out.last().unwrap(), 0.4));
        mixer.tell(play(2, 2, &level(0.2, 4000), 1.0));
        assert!(near(*left(&render(&mut mixer, 8)).last().unwrap(), 0.5));
        mixer.tell(Order::Master(f32::NAN));
        assert_eq!(*left(&render(&mut mixer, 2 * RAMP)).last().unwrap(), 0.0);
    }

    #[test]
    fn what_adds_up_past_one_is_cut_there() {
        let mut mixer = Mixer::new(RATE);
        for sound in 0..4 {
            mixer.tell(play(sound, sound, &level(0.9, 16), 1.0));
            mixer.tell(play(10 + sound, sound, &level(-0.9, 16), 0.2));
        }
        // 4 × 0.9 − 4 × 0.18 = 2.88.
        assert!(render(&mut mixer, 16).iter().all(|f| *f == [1.0; 2]));
    }

    #[test]
    fn one_sound_too_many_takes_the_oldest_that_is_not_looped() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &level(0.001, 64), 1.0));
        for sound in 2..=MAX_VOICES as u64 {
            mixer.tell(play(sound, 1, &level(0.001, 4000), 1.0));
        }
        assert_eq!(mixer.voices(), MAX_VOICES);
        mixer.tell(play(100, 1, &level(0.001, 4000), 1.0));
        assert_eq!(mixer.voices(), MAX_VOICES);
        assert!(mixer.is_playing(SoundId::new(100)), "the new one plays");
        assert!(mixer.is_playing(SoundId::new(1)), "the loop is kept");
        assert!(!mixer.is_playing(SoundId::new(2)), "the oldest gave way");
        assert!(mixer.is_playing(SoundId::new(3)));
        // Nothing but loops: the new one is not played.
        let mut mixer = Mixer::new(RATE);
        for sound in 1..=MAX_VOICES as u64 {
            mixer.tell(looped(sound, &level(0.001, 64), 1.0));
        }
        mixer.tell(play(100, 1, &level(0.001, 64), 1.0));
        assert!(!mixer.is_playing(SoundId::new(100)));
        assert_eq!(mixer.voices(), MAX_VOICES);
    }

    #[test]
    fn a_voice_that_is_fading_out_gives_way_first() {
        // A change of scene: every loop is stopped and the next
        // scene's music starts, in the same frame.
        let mut mixer = Mixer::new(RATE);
        for sound in 1..=MAX_VOICES as u64 {
            mixer.tell(looped(sound, &level(0.001, 64), 1.0));
        }
        mixer.tell(Order::StopAll);
        mixer.tell(looped(100, &level(0.001, 64), 1.0));
        assert!(mixer.is_playing(SoundId::new(100)), "the music starts");
        // And no live sound is cut while a dying one is there.
        let mut mixer = Mixer::new(RATE);
        for sound in 1..=MAX_VOICES as u64 {
            mixer.tell(play(sound, 1, &level(0.001, 4000), 1.0));
        }
        mixer.tell(Order::Stop(SoundId::new(40)));
        mixer.tell(play(100, 1, &level(0.001, 4000), 1.0));
        assert!(mixer.is_playing(SoundId::new(100)));
        assert!(mixer.is_playing(SoundId::new(1)), "the oldest is kept");
        assert_eq!(mixer.voices(), MAX_VOICES);
    }

    #[test]
    fn an_empty_clip_plays_nothing() {
        let mut mixer = Mixer::new(RATE);
        mixer.tell(looped(1, &clip(RATE, &[]), 1.0));
        assert_eq!(mixer.voices(), 0);
        render(&mut mixer, 4);
    }

    /// What a second of sound costs with 32 voices, in pieces of 512
    /// frames as a device asks: `cargo test -p ember-servers --lib
    /// mixer -- --ignored --nocapture`, with and without `--release`.
    #[test]
    #[ignore = "a timing, printed: run it by hand"]
    fn timing_of_32_voices_for_a_second() {
        let tone: Vec<f32> = (0..22_050)
            .map(|i| (i as f32 * 0.125).sin() * 0.3)
            .collect();
        let tone = clip(22_050, &tone);
        let mut mixer = Mixer::new(48_000);
        for sound in 0..32u64 {
            mixer.tell(Order::Play {
                sound: SoundId::new(sound),
                of: AudioClipId::new(1),
                clip: tone.clone(),
                volume: 0.03,
                pitch: 1.0 + sound as f32 * 0.01,
                looped: true,
            });
        }
        let mut out = vec![[0.0; 2]; 512];
        let start = std::time::Instant::now();
        let mut slowest = std::time::Duration::ZERO;
        for _ in 0..(48_000 / 512) {
            let piece = std::time::Instant::now();
            mixer.render(&mut out);
            slowest = slowest.max(piece.elapsed());
        }
        println!(
            "32 voices, 1 s of sound: {:.2} ms; the slowest piece of 512 frames (10.7 ms of sound): {:.3} ms",
            start.elapsed().as_secs_f64() * 1000.0,
            slowest.as_secs_f64() * 1000.0
        );
    }

    #[test]
    fn the_samples_do_not_depend_on_how_the_frames_are_asked_for() {
        let tone: Vec<f32> = (0..300).map(|i| (i as f32 * 0.21).sin() * 0.6).collect();
        let tone = clip(11_025, &tone);
        let run = |piece: usize| {
            let mut mixer = Mixer::new(RATE);
            let mut out = vec![[0.0; 2]; 1200];
            let mut done = 0;
            // The orders fall at the same frames whatever the piece.
            let orders = |mixer: &mut Mixer, frame: usize| match frame {
                0 => {
                    mixer.tell(looped(1, &tone, 0.7));
                    mixer.tell(pitched(&tone, 1.3));
                }
                240 => mixer.tell(Order::Volume(SoundId::new(1), 0.2)),
                480 => mixer.tell(Order::Master(0.5)),
                720 => mixer.tell(Order::Stop(SoundId::new(1))),
                _ => {}
            };
            while done < out.len() {
                orders(&mut mixer, done);
                let next = (done / 240 + 1) * 240;
                let end = (done + piece).min(next);
                mixer.render(&mut out[done..end]);
                done = end;
            }
            out
        };
        let whole = run(240);
        assert!(whole.iter().any(|f| f[0] != 0.0));
        for piece in [1, 7, 64, 239] {
            assert!(run(piece) == whole, "in pieces of {piece}");
        }
    }
}
