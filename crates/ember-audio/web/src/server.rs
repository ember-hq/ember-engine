//! [`WebAudio`]: the `AudioServer`, over any [`Page`].

use std::collections::HashSet;

use ember_servers::mixer::{MAX_VOICES, RAMP_SECONDS, playable_pitch, sides, unit};
use ember_servers::{
    AudioClipId, AudioFeature, AudioServer, Graph, Levels, Mix, PlayOptions, ServerError, SoundId,
};

use crate::page::{Decoding, Page, Volume};
use crate::ramp::Ramp;

/// How far ahead a ramp starts. The browser makes its sound in pieces,
/// some 10 ms at a time, ahead of what this thread reads on the clock: a
/// ramp that started now would be half over when the browser hears of
/// it, and the volume would jump.
const AHEAD: f64 = 0.01;

/// How long a sound is kept past its end before the page lets go of it,
/// so one that started a little late is not cut.
const KEPT: f64 = 0.25;

/// A sound the page was told to play.
struct Voice {
    sound: SoundId,
    clip: AudioClipId,
    /// What the page plays it at: its own volume times its group's.
    volume: Ramp,
    /// Its own volume.
    own: f32,
    group: String,
    /// For how far away it is.
    far: f32,
    looped: bool,
    /// When it is over; never, for a loop nobody stopped.
    ends: Option<f64>,
    /// Told to stop, and fading out.
    ending: bool,
    /// Started since the last `flush`: this frame.
    new: bool,
}

impl Voice {
    fn over(&self, now: f64) -> bool {
        self.ends.is_some_and(|end| now >= end)
    }
}

/// `AudioServer` over a page.
///
/// - A clip is decoded in the background. Played before it is ready, it
///   is skipped: the sound gets its number and is never heard
///   (ADR-020).
/// - Before the player's first gesture the page may not play. What is
///   asked for then waits at its start and is heard from the gesture on,
///   unless it was stopped.
/// - With no page to play on, the server takes everything and is silent.
pub struct WebAudio<P: Page> {
    page: Option<P>,
    clips: HashSet<AudioClipId>,
    /// Clips the browser may still be decoding.
    waiting: Vec<AudioClipId>,
    /// Oldest first.
    voices: Vec<Voice>,
    /// The master volume as it was set, and as it moves there.
    master: Ramp,
    next_clip: u64,
    next_sound: u64,
    /// A sound the browser refused was told of.
    refusal_told: bool,
    /// The volume groups.
    levels: Levels,
    /// The effects and ducking the page was last given.
    graph: Graph,
    /// Where ducking has each bus, and is taking it.
    ducks: Vec<Ramp>,
}

impl<P: Page> WebAudio<P> {
    /// Sound on `page`, or silence where there is none.
    pub fn over(page: Option<P>) -> Self {
        Self {
            page,
            clips: HashSet::new(),
            waiting: Vec::new(),
            voices: Vec::new(),
            master: Ramp::held(1.0),
            next_clip: 0,
            next_sound: 0,
            refusal_told: false,
            levels: Levels::default(),
            graph: Graph::default(),
            ducks: Vec::new(),
        }
    }

    /// Clips still decoding, as of the last `flush`.
    pub fn pending_clips(&self) -> usize {
        self.waiting.len()
    }

    /// Give every sound its group's volume again: one moved.
    fn follow_levels(&mut self) {
        let Some(page) = &mut self.page else { return };
        for v in &mut self.voices {
            let to = v.own * self.levels.gain(&v.group) * v.far;
            move_to(page, v, to);
        }
    }

    /// Give the page the mix's buses, when they are not the ones it has.
    fn wire(&mut self) {
        let graph = self.levels.mix().graph();
        if graph == self.graph {
            return;
        }
        self.graph = graph;
        self.ducks = vec![Ramp::held(1.0); self.graph.buses.len()];
        let Some(page) = &mut self.page else { return };
        page.wire(&self.graph);
        if !self.graph.buses.is_empty() {
            for v in &self.voices {
                page.route(v.sound, self.levels.mix().bus_of(&v.group));
            }
        }
    }

    /// Turn down what something sounds over, and bring back what nothing
    /// does.
    fn duck(&mut self) {
        let Some(page) = &mut self.page else { return };
        if self.graph.ducks.is_empty() {
            return;
        }
        let now = page.now();
        // Which rules something sounds under: a sound nobody can hear
        // ducks nothing.
        let mut active = vec![false; self.graph.ducks.len()];
        for v in &self.voices {
            if v.ending || v.over(now) || v.volume.to <= 0.0 {
                continue;
            }
            let bus = self.levels.mix().bus_of(&v.group);
            for (rule, active) in self.graph.ducks.iter().zip(&mut active) {
                *active |= self.graph.inside(bus, rule.under);
            }
        }
        for (bus, ramp) in self.ducks.iter_mut().enumerate() {
            let rules = || {
                let on_bus = self.graph.ducks.iter().zip(&active);
                on_bus.filter(move |(rule, _)| rule.lower == bus)
            };
            let to: f32 = rules().filter(|(_, on)| **on).map(|(r, _)| r.to).product();
            if to == ramp.to {
                continue;
            }
            // As fast as the desktop goes: the whole way down takes
            // `attack`, the whole way back `release`.
            let down = to < ramp.to;
            let whole = 1.0 - rules().map(|(r, _)| r.to).product::<f32>();
            let seconds = rules()
                .filter(|(_, on)| **on == down)
                .map(|(r, _)| if down { r.attack } else { r.release })
                .fold(f32::MAX, f32::min);
            let start = now + AHEAD;
            let from = ramp.at(start);
            let part = ((to - from).abs() / whole.max(f32::EPSILON)).min(1.0);
            let seconds = (seconds.min(60.0) * part).max(RAMP_SECONDS);
            *ramp = Ramp {
                from,
                to,
                start,
                end: start + f64::from(seconds),
            };
            page.duck(bus, *ramp);
        }
    }

    /// Let go of the sounds that are over.
    fn tidy(&mut self) {
        let Some(page) = &mut self.page else { return };
        let now = page.now();
        self.voices.retain(|v| {
            let gone = v.over(now - KEPT);
            if gone {
                page.release(v.sound);
            }
            !gone
        });
    }

    /// Room for one more sound, as the desktop's mixer makes it: a sound
    /// that is over or fading out goes first, then the oldest that is
    /// not looped. None when all are loops.
    fn make_room(&mut self) -> bool {
        self.tidy();
        let Some(page) = &mut self.page else {
            return false;
        };
        if self.voices.len() < MAX_VOICES {
            return true;
        }
        let now = page.now();
        let leaving = |v: &Voice| v.ending || v.over(now);
        let oldest = self
            .voices
            .iter()
            .position(leaving)
            .or_else(|| self.voices.iter().position(|v| !v.looped));
        let Some(i) = oldest else { return false };
        page.release(self.voices.remove(i).sound);
        true
    }

    fn start(&mut self, clip: AudioClipId, options: &PlayOptions) -> SoundId {
        let looped = options.looped;
        let pitch = if looped { 1.0 } else { options.pitch };
        let own = unit(options.volume);
        let group = self
            .levels
            .mix()
            .group_of(options.group, options.path, looped)
            .to_string();
        let far = options.placement.map_or(1.0, |(gain, _)| unit(gain));
        let volume = own * self.levels.gain(&group) * far;
        self.next_sound += 1;
        let sound = SoundId::new(self.next_sound);
        let seconds = match &self.page {
            Some(page) if self.clips.contains(&clip) => match page.decoding(clip) {
                Decoding::Ready { seconds } if seconds > 0.0 => seconds,
                _ => return sound,
            },
            _ => return sound,
        };
        if !self.make_room() {
            return sound;
        }
        let Some(page) = &mut self.page else {
            return sound;
        };
        let (volume, pitch) = (unit(volume), playable_pitch(pitch));
        match page.start(sound, clip, volume, pitch, looped) {
            Ok(()) => {
                if !self.graph.buses.is_empty() {
                    page.route(sound, self.levels.mix().bus_of(&group));
                }
                if let Some((_, pan)) = options.placement {
                    let (left, right) = sides(pan);
                    page.place(sound, left, right, false);
                }
                self.voices.push(Voice {
                    sound,
                    clip,
                    volume: Ramp::held(volume),
                    own,
                    group,
                    far,
                    looped,
                    ends: (!looped).then(|| page.now() + seconds / f64::from(pitch)),
                    ending: false,
                    new: true,
                });
                self.duck();
            }
            Err(why) => {
                page.release(sound);
                if !self.refusal_told {
                    self.refusal_told = true;
                    page.warn(&format!(
                        "audio: the browser refused a sound: {why} (told once)"
                    ));
                }
            }
        }
        sound
    }

    /// End the sounds `which` picks: faded out when they are heard, cut
    /// when nobody has heard them yet.
    fn end(&mut self, which: impl Fn(&Voice) -> bool) {
        let Some(page) = &mut self.page else { return };
        let running = page.running();
        self.voices.retain_mut(|v| {
            if !which(v) {
                return true;
            }
            if v.new || !running {
                page.release(v.sound);
                return false;
            }
            if !v.ending {
                v.ending = true;
                let ramp = turn(page, Volume::Of(v.sound), v.volume, 0.0);
                v.volume = ramp;
                page.stop_at(v.sound, ramp.end);
                v.ends = Some(v.ends.map_or(ramp.end, |end| end.min(ramp.end)));
            }
            true
        });
        self.duck();
    }
}

/// Move `volume`, which is on its way along `was`, to `to` over
/// [`RAMP_SECONDS`]. Where it is then: the new ramp.
fn turn(page: &mut impl Page, volume: Volume, was: Ramp, to: f32) -> Ramp {
    let start = page.now() + AHEAD;
    let ramp = Ramp {
        from: was.at(start),
        to,
        start,
        end: start + f64::from(RAMP_SECONDS),
    };
    page.ramp(volume, ramp);
    ramp
}

/// Move a voice's volume to `to`. A game may say the same volume every
/// frame: said once.
fn move_to(page: &mut impl Page, v: &mut Voice, to: f32) {
    if v.ending || v.volume.to == to {
        return;
    }
    let of = Volume::Of(v.sound);
    v.volume = if v.new || !page.running() {
        put(page, of, to)
    } else {
        turn(page, of, v.volume, to)
    };
}

/// Put `volume` at `to` at once: nobody hears it move.
fn put(page: &mut impl Page, volume: Volume, to: f32) -> Ramp {
    page.set(volume, to);
    Ramp::held(to)
}

impl<P: Page> AudioServer for WebAudio<P> {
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
        self.duck();
    }

    fn set_placement(&mut self, sound: SoundId, gain: f32, pan: f32) {
        let Some(v) = self.voices.iter_mut().find(|v| v.sound == sound) else {
            return;
        };
        v.far = unit(gain);
        let to = v.own * self.levels.gain(&v.group) * v.far;
        if let Some(page) = &mut self.page {
            move_to(page, v, to);
            let (left, right) = sides(pan);
            page.place(sound, left, right, !v.new && page.running());
        }
        self.duck();
    }

    fn mix(&self) -> Option<&Mix> {
        Some(self.levels.mix())
    }

    fn set_group_volume(&mut self, group: &str, volume: f32) {
        self.levels.set_player(group, volume);
        self.follow_levels();
        self.duck();
    }

    fn group_volume(&self, group: &str) -> f32 {
        self.levels.player(group)
    }

    /// Whether the browser is done with `clip`. One it could not decode
    /// is done too, and silent: music that starts together with it
    /// (`MusicPlayer`'s `sync`) must not wait for ever.
    fn is_clip_ready(&self, clip: AudioClipId) -> bool {
        self.clips.contains(&clip)
            && self
                .page
                .as_ref()
                .is_none_or(|page| page.decoding(clip) != Decoding::Waiting)
    }

    fn set_volume(&mut self, sound: SoundId, volume: f32) {
        let Some(v) = self.voices.iter_mut().find(|v| v.sound == sound) else {
            return;
        };
        v.own = unit(volume);
        let to = v.own * self.levels.gain(&v.group) * v.far;
        if let Some(page) = &mut self.page {
            move_to(page, v, to);
        }
        self.duck();
    }

    fn is_playing(&self, sound: SoundId) -> bool {
        let Some(page) = &self.page else {
            return false;
        };
        let now = page.now();
        self.voices
            .iter()
            .any(|v| v.sound == sound && !v.ending && !v.over(now))
    }

    fn stop(&mut self, sound: SoundId) {
        self.end(|v| v.sound == sound);
    }

    fn stop_all(&mut self) {
        self.end(|_| true);
    }

    /// Of what is playing too, as on the desktop.
    fn set_master_volume(&mut self, volume: f32) {
        let to = unit(volume);
        if to == self.master.to {
            return;
        }
        self.master = match &mut self.page {
            // Set before the frame's sounds, it is there when they start.
            Some(page) if self.voices.iter().all(|v| v.new) || !page.running() => {
                put(page, Volume::Master, to)
            }
            Some(page) => turn(page, Volume::Master, self.master, to),
            None => Ramp::held(to),
        };
    }

    fn master_volume(&self) -> f32 {
        self.master.to
    }

    /// Once a frame: let go of what is over, and tell of the clips the
    /// browser could not decode.
    fn flush(&mut self) {
        self.tidy();
        self.duck();
        for v in &mut self.voices {
            v.new = false;
        }
        let Some(page) = &mut self.page else { return };
        self.waiting.retain(|clip| match page.decoding(*clip) {
            Decoding::Waiting => true,
            Decoding::Ready { .. } => false,
            Decoding::Failed(why) => {
                page.warn(&format!(
                    "audio: the browser cannot decode clip {}: {why} (it stays silent)",
                    clip.raw()
                ));
                false
            }
        });
    }

    /// Always a clip: whether the browser can read it is known later.
    fn load_clip(&mut self, bytes: &[u8]) -> Result<AudioClipId, ServerError> {
        self.next_clip += 1;
        let clip = AudioClipId::new(self.next_clip);
        self.clips.insert(clip);
        if let Some(page) = &mut self.page {
            page.decode(clip, bytes);
            self.waiting.push(clip);
        }
        Ok(clip)
    }

    fn destroy_clip(&mut self, clip: AudioClipId) {
        if !self.clips.remove(&clip) {
            return;
        }
        self.end(|v| v.clip == clip);
        self.waiting.retain(|c| *c != clip);
        if let Some(page) = &mut self.page {
            page.forget(clip);
        }
    }

    fn supports(&self, feature: AudioFeature) -> bool {
        matches!(feature, AudioFeature::PitchShift)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Ref, RefCell, RefMut};
    use std::collections::HashMap;
    use std::rc::Rc;

    use super::*;

    /// A sound as the page has it.
    struct Node {
        clip: AudioClipId,
        started: f64,
        seconds: f64,
        volume: Ramp,
        pitch: f32,
        looped: bool,
        stop: Option<f64>,
    }

    /// A browser that is not there. Its clock moves when told; its
    /// volumes move as they were planned.
    struct State {
        now: f64,
        running: bool,
        clips: HashMap<AudioClipId, Decoding>,
        nodes: HashMap<SoundId, Node>,
        master: Ramp,
        ramps: usize,
        refuses: bool,
        warned: Vec<String>,
        graph: Graph,
        routes: HashMap<SoundId, usize>,
        ducks: HashMap<usize, Ramp>,
    }

    #[derive(Clone)]
    struct Fake(Rc<RefCell<State>>);

    impl Fake {
        fn get(&self) -> Ref<'_, State> {
            self.0.borrow()
        }
        fn edit(&self) -> RefMut<'_, State> {
            self.0.borrow_mut()
        }
        fn wait(&self, seconds: f64) {
            self.edit().now += seconds;
        }
        fn decoded(&self, clip: AudioClipId, seconds: f64) {
            self.edit().clips.insert(clip, Decoding::Ready { seconds });
        }
        /// How loud `sound` is now, the master volume in it.
        fn heard(&self, sound: SoundId) -> f32 {
            let page = self.get();
            let Some(node) = page.nodes.get(&sound).filter(|_| page.running) else {
                return 0.0;
            };
            let ended = !node.looped && page.now >= node.started + node.seconds;
            if ended || node.stop.is_some_and(|at| page.now >= at) {
                return 0.0;
            }
            node.volume.at(page.now) * page.master.at(page.now)
        }
    }

    impl State {
        fn volume(&mut self, of: Volume) -> &mut Ramp {
            match of {
                Volume::Master => &mut self.master,
                Volume::Of(sound) => &mut self.nodes.get_mut(&sound).expect("a sound").volume,
            }
        }
    }

    impl Page for Fake {
        fn now(&self) -> f64 {
            self.get().now
        }
        fn running(&self) -> bool {
            self.get().running
        }
        fn decode(&mut self, clip: AudioClipId, _: &[u8]) {
            self.edit().clips.insert(clip, Decoding::Waiting);
        }
        fn decoding(&self, clip: AudioClipId) -> Decoding {
            self.get().clips[&clip].clone()
        }
        fn forget(&mut self, clip: AudioClipId) {
            self.edit().clips.remove(&clip).expect("forgotten once");
        }
        fn start(
            &mut self,
            sound: SoundId,
            clip: AudioClipId,
            volume: f32,
            pitch: f32,
            looped: bool,
        ) -> Result<(), String> {
            let mut page = self.edit();
            if page.refuses {
                return Err("no".into());
            }
            let Decoding::Ready { seconds } = page.clips[&clip] else {
                panic!("started before it was decoded");
            };
            let node = Node {
                clip,
                started: page.now,
                seconds: seconds / f64::from(pitch),
                volume: Ramp::held(volume),
                pitch,
                looped,
                stop: None,
            };
            page.nodes.insert(sound, node);
            Ok(())
        }
        fn set(&mut self, volume: Volume, to: f32) {
            *self.edit().volume(volume) = Ramp::held(to);
        }
        fn ramp(&mut self, volume: Volume, ramp: Ramp) {
            let mut page = self.edit();
            assert!(ramp.start > page.now, "late: it would jump");
            let volume = page.volume(volume);
            let was = volume.at(ramp.start);
            assert!((was - ramp.from).abs() < 1e-6, "a jump from {was}");
            *volume = ramp;
            page.ramps += 1;
        }
        fn stop_at(&mut self, sound: SoundId, time: f64) {
            self.edit().nodes.get_mut(&sound).unwrap().stop = Some(time);
        }
        fn release(&mut self, sound: SoundId) {
            self.edit().nodes.remove(&sound);
        }
        fn warn(&mut self, line: &str) {
            self.edit().warned.push(line.into());
        }
        fn wire(&mut self, graph: &Graph) {
            self.edit().graph = graph.clone();
        }
        fn route(&mut self, sound: SoundId, bus: usize) {
            assert!(self.get().nodes.contains_key(&sound), "a sound");
            self.edit().routes.insert(sound, bus);
        }
        fn duck(&mut self, bus: usize, ramp: Ramp) {
            self.edit().ducks.insert(bus, ramp);
        }
    }

    /// Longer than any change of volume takes.
    const FADE: f64 = 0.02;

    /// A page that plays, or one still waiting for a gesture.
    fn audio(running: bool) -> (WebAudio<Fake>, Fake) {
        let page = Fake(Rc::new(RefCell::new(State {
            now: 0.0,
            running,
            clips: HashMap::new(),
            nodes: HashMap::new(),
            master: Ramp::held(1.0),
            ramps: 0,
            refuses: false,
            warned: Vec::new(),
            graph: Graph::default(),
            routes: HashMap::new(),
            ducks: HashMap::new(),
        })));
        (WebAudio::over(Some(page.clone())), page)
    }

    /// A clip of `seconds`, decoded.
    fn clip(audio: &mut WebAudio<Fake>, page: &Fake, seconds: f64) -> AudioClipId {
        let clip = audio.load_clip(b"x").unwrap();
        page.decoded(clip, seconds);
        clip
    }

    /// The end of a frame.
    fn frame(audio: &mut WebAudio<Fake>, page: &Fake) {
        audio.flush();
        page.wait(FADE);
    }

    #[test]
    fn a_clip_played_before_it_is_decoded_is_skipped() {
        let (mut audio, page) = audio(true);
        let clip = audio.load_clip(b"x").unwrap();
        assert!(!audio.is_clip_ready(clip));
        assert_eq!(audio.pending_clips(), 1);
        assert_eq!(audio.play(clip, 1.0, 1.0).raw(), 1);
        page.decoded(clip, 1.0);
        // Ready at once, with no flush between; the first stays unheard.
        assert!(audio.is_clip_ready(clip));
        let second = audio.play_looped(clip, 0.5);
        assert_eq!(page.get().nodes.len(), 1);
        assert_eq!(page.heard(second), 0.5);
        audio.flush();
        assert_eq!(audio.pending_clips(), 0);
    }

    #[test]
    fn a_clip_that_cannot_be_decoded_is_told_once_and_keeps_nobody_waiting() {
        let (mut audio, page) = audio(true);
        let clip = audio.load_clip(b"not a sound").unwrap();
        audio.flush();
        assert!(page.get().warned.is_empty());
        page.edit()
            .clips
            .insert(clip, Decoding::Failed("bad".into()));
        audio.flush();
        audio.flush();
        audio.play(clip, 1.0, 1.0);
        assert_eq!(page.get().warned.len(), 1);
        assert!(page.get().warned[0].contains("bad"));
        assert!(audio.is_clip_ready(clip));
        assert!(page.get().nodes.is_empty());
        audio.destroy_clip(clip);
        assert!(!audio.is_clip_ready(clip));
    }

    #[test]
    fn before_the_gesture_sounds_wait_and_a_stopped_one_is_never_heard() {
        let (mut audio, page) = audio(false);
        let clip = clip(&mut audio, &page, 1.0);
        let (music, stopped) = (audio.play_looped(clip, 1.0), audio.play(clip, 1.0, 1.0));
        audio.flush();
        // Nothing fades: nobody hears, and the clock stands still.
        audio.set_volume(music, 0.5);
        audio.set_master_volume(0.5);
        audio.stop(stopped);
        audio.flush();
        assert_eq!((page.get().ramps, page.get().nodes.len()), (0, 1));
        page.edit().running = true;
        assert_eq!(page.heard(music), 0.25);
        assert_eq!(page.get().nodes[&music].started, 0.0);
    }

    #[test]
    fn a_group_is_heard_on_what_plays_and_on_what_comes() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let cave = ember_servers::SoundGroup::new("cave").volume(0.5);
        audio.set_mix(&Mix::new(vec![cave], vec![]).unwrap());
        let music = audio.play_looped(clip, 1.0);
        let drip = audio.play_with(clip, &PlayOptions::new().group("cave"));
        assert_eq!((page.heard(music), page.heard(drip)), (1.0, 0.5));
        frame(&mut audio, &page);
        audio.set_group_volume("music", 0.5);
        audio.set_group_volume("cave", 0.5);
        frame(&mut audio, &page);
        assert_eq!((page.heard(music), page.heard(drip)), (0.5, 0.25));
        audio.set_volume(music, 0.5);
        frame(&mut audio, &page);
        assert_eq!(page.heard(music), 0.25);
    }

    #[test]
    fn effects_route_a_sound_and_ducking_follows_what_sounds() {
        use ember_servers::{Ducking, SoundEffect, SoundGroup};
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 1.0);
        let music = audio.play_looped(clip, 1.0);
        let cave = SoundGroup::new("cave").effect(SoundEffect::LowPass { hertz: 900.0 });
        let mix = Mix::new(vec![cave], vec![])
            .unwrap()
            .ducked(vec![Ducking::new("music", "voice", 0.25).times(0.2, 0.4)])
            .unwrap();
        // What plays already is sent its way.
        audio.set_mix(&mix);
        let (bus_music, bus_cave) = (mix.bus_of("music"), mix.bus_of("cave"));
        assert_eq!(page.get().graph, mix.graph());
        assert_eq!(page.get().routes[&music], bus_music);
        let drip = audio.play_with(clip, &PlayOptions::new().group("cave"));
        assert_eq!(page.get().routes[&drip], bus_cave);
        assert!(page.get().ducks.is_empty());
        frame(&mut audio, &page);
        let talk = audio.play_with(clip, &PlayOptions::new().group("voice"));
        let duck = page.get().ducks[&bus_music];
        assert_eq!((duck.from, duck.to), (1.0, 0.25));
        assert!((duck.end - duck.start - 0.2).abs() < 1e-6);
        // It ends by itself, and the music comes back.
        page.wait(1.1);
        audio.flush();
        let duck = page.get().ducks[&bus_music];
        assert_eq!((duck.from, duck.to), (0.25, 1.0));
        assert!((duck.end - duck.start - 0.4).abs() < 1e-6);
        audio.stop(talk);
        // No effect and no ducking: the page is told there are no buses.
        audio.set_mix(&Mix::default());
        assert_eq!(page.get().graph, Graph::default());
    }

    #[test]
    fn a_volume_and_a_stop_are_for_the_one_sound() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let (a, b, c) = (
            audio.play_looped(clip, 1.0),
            audio.play_looped(clip, 1.0),
            audio.play(clip, 1.0, 1.0),
        );
        frame(&mut audio, &page);
        audio.set_volume(a, 0.25);
        audio.stop(b);
        assert_eq!(page.heard(b), 1.0, "not cut");
        frame(&mut audio, &page);
        let heard = [a, b, c].map(|s| page.heard(s));
        assert_eq!(heard, [0.25, 0.0, 1.0]);
        // A stopped sound does not come back.
        audio.set_volume(b, 1.0);
        frame(&mut audio, &page);
        assert_eq!(page.heard(b), 0.0);
        audio.stop_all();
        frame(&mut audio, &page);
        assert_eq!(page.heard(a) + page.heard(c), 0.0);
        page.wait(KEPT);
        audio.flush();
        assert!(page.get().nodes.is_empty(), "let go of");
    }

    #[test]
    fn a_change_in_the_middle_of_another_starts_where_that_one_is() {
        // The page checks that no ramp starts elsewhere (`Fake::ramp`).
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let sound = audio.play_looped(clip, 0.0);
        audio.flush();
        for (volume, wait) in [(1.0, 0.0), (0.2, 0.003), (0.9, 0.004), (0.4, 0.012)] {
            audio.set_volume(sound, volume);
            audio.set_master_volume(volume);
            audio.flush();
            page.wait(wait);
        }
        audio.stop(sound);
        page.wait(FADE);
        assert_eq!(page.heard(sound), 0.0);
        // Four volumes, three masters (it was 1 already) and the stop.
        assert_eq!(page.get().ramps, 8);
    }

    #[test]
    fn a_sound_changed_in_the_frame_it_starts_starts_so() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        audio.set_master_volume(0.5);
        let (sound, stopped) = (audio.play(clip, 1.0, 1.0), audio.play(clip, 1.0, 1.0));
        audio.set_volume(sound, 0.5);
        audio.stop(stopped);
        assert_eq!(page.heard(sound), 0.25);
        assert_eq!((page.get().ramps, page.get().nodes.len()), (0, 1));
    }

    #[test]
    fn the_master_volume_reaches_what_is_playing() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let music = audio.play_looped(clip, 0.5);
        frame(&mut audio, &page);
        // As `mute_when_hidden` does in the last frame a page gets: no
        // flush comes after it.
        audio.set_master_volume(0.0);
        page.wait(FADE);
        assert_eq!((audio.master_volume(), page.heard(music)), (0.0, 0.0));
        audio.set_master_volume(9.0);
        page.wait(FADE);
        assert_eq!((audio.master_volume(), page.heard(music)), (1.0, 0.5));
    }

    #[test]
    fn the_same_volume_again_asks_nothing_of_the_page() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let music = audio.play_looped(clip, 1.0);
        for _ in 0..10 {
            frame(&mut audio, &page);
            audio.set_volume(music, 0.5);
            audio.set_master_volume(0.5);
        }
        assert_eq!(page.get().ramps, 2);
    }

    #[test]
    fn pitch_is_passed_and_a_sound_is_over_sooner_for_it() {
        let (mut audio, page) = audio(true);
        assert!(audio.supports(AudioFeature::PitchShift));
        assert!(!audio.supports(AudioFeature::PositionalAudio));
        let clip = clip(&mut audio, &page, 1.0);
        let sound = audio.play(clip, 1.0, 2.0);
        assert_eq!(page.get().nodes[&sound].pitch, 2.0);
        page.wait(0.5 + KEPT + 0.01);
        audio.flush();
        assert!(page.get().nodes.is_empty());
        // Over: nothing more is asked of the page for it.
        audio.set_volume(sound, 0.5);
        audio.stop(sound);
        for (pitch, plays) in [(0.0, 1.0), (f32::NAN, 1.0), (1e9, 64.0)] {
            let sound = audio.play(clip, 1.0, pitch);
            assert_eq!(page.get().nodes[&sound].pitch, plays);
        }
    }

    #[test]
    fn a_volume_that_is_no_number_is_silence() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 1.0);
        let sound = audio.play(clip, f32::NAN, 1.0);
        assert_eq!(page.heard(sound), 0.0);
        audio.set_volume(sound, 7.0);
        assert_eq!(page.heard(sound), 1.0);
        audio.set_master_volume(f32::NAN);
        assert_eq!(audio.master_volume(), 0.0);
    }

    #[test]
    fn one_sound_too_many_takes_the_place_of_the_oldest_played_once() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        let music = audio.play_looped(clip, 1.0);
        let once: Vec<SoundId> = (1..MAX_VOICES)
            .map(|_| audio.play(clip, 1.0, 1.0))
            .collect();
        audio.flush();
        let has = |sound: SoundId| page.get().nodes.contains_key(&sound);
        audio.play(clip, 1.0, 1.0);
        assert!(has(music) && !has(once[0]) && has(once[1]));
        // One that fades out goes before an older one, loop or not.
        audio.stop(music);
        let last = audio.play_looped(clip, 1.0);
        assert!(!has(music) && has(once[1]) && has(last));
        assert_eq!(page.get().nodes.len(), MAX_VOICES);
    }

    #[test]
    fn with_nothing_but_loops_one_more_is_not_played() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 9.0);
        for _ in 0..MAX_VOICES {
            audio.play_looped(clip, 1.0);
        }
        let extra = audio.play(clip, 1.0, 1.0);
        assert!(!page.get().nodes.contains_key(&extra));
        assert_eq!(page.get().nodes.len(), MAX_VOICES);
    }

    #[test]
    fn a_destroyed_clip_fades_and_the_others_play_on() {
        let (mut audio, page) = audio(true);
        let (a, b) = (clip(&mut audio, &page, 9.0), clip(&mut audio, &page, 9.0));
        let (first, second) = (audio.play_looped(a, 1.0), audio.play_looped(b, 1.0));
        audio.flush();
        audio.destroy_clip(a);
        assert_eq!(page.heard(first), 1.0, "not cut");
        assert!(!page.get().clips.contains_key(&a));
        page.wait(FADE);
        assert_eq!((page.heard(first), page.heard(second)), (0.0, 1.0));
        assert!(!audio.is_clip_ready(a) && audio.is_clip_ready(b));
        audio.play(a, 1.0, 1.0);
        audio.destroy_clip(a);
        // One still decoding is dropped, and not told of.
        let late = audio.load_clip(b"x").unwrap();
        audio.destroy_clip(late);
        audio.flush();
        assert_eq!(audio.pending_clips(), 0);
        assert!(page.get().nodes.values().all(|n| n.clip != late));
    }

    #[test]
    fn an_empty_clip_plays_nothing() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 0.0);
        audio.play_looped(clip, 1.0);
        assert!(page.get().nodes.is_empty());
    }

    #[test]
    fn a_browser_that_refuses_is_told_of_once() {
        let (mut audio, page) = audio(true);
        let clip = clip(&mut audio, &page, 1.0);
        page.edit().refuses = true;
        for _ in 0..3 {
            let sound = audio.play(clip, 1.0, 1.0);
            audio.set_volume(sound, 0.5);
            audio.stop(sound);
        }
        assert_eq!(page.get().warned.len(), 1);
        page.edit().refuses = false;
        let sound = audio.play(clip, 1.0, 1.0);
        assert_eq!(page.heard(sound), 1.0);
    }

    #[test]
    fn with_no_page_it_takes_everything() {
        let mut audio = WebAudio::<Fake>::over(None);
        let clip = audio.load_clip(b"x").unwrap();
        assert!(audio.is_clip_ready(clip), "nobody waits for ever");
        assert_eq!(audio.pending_clips(), 0);
        let music = audio.play_looped(clip, 1.0);
        assert_eq!(audio.play(clip, 1.0, 1.0).raw(), 2);
        audio.set_volume(music, 0.5);
        audio.set_master_volume(0.5);
        assert_eq!(audio.master_volume(), 0.5);
        audio.flush();
        audio.stop(music);
        audio.stop_all();
        audio.destroy_clip(clip);
        assert!(!audio.is_clip_ready(clip));
    }
}
