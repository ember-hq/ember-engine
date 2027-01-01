//! The sound of a game the editor runs (ADR-157): muted, or really
//! mixed, and in both cases noted, so the Sound tab can show what sounds
//! and `play --sound` can report it.

use crate::backend::Mixed;
use std::collections::BTreeSet;

use ember_servers::{
    AudioClipId, AudioFeature, AudioServer, Mix, MockAudio, PlayOptions, ServerError, SoundId,
};

/// Where the sound goes.
pub enum Out {
    /// Nowhere: it is only noted.
    Muted(Box<MockAudio>),
    /// The engine's mixer, to a device or a buffer.
    Mixed(Box<Mixed>),
}

/// A sound the game started.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub sound: SoundId,
    /// The file in the game, `""` when it was not played by its path.
    pub file: String,
    pub group: String,
    pub looped: bool,
    /// The frames it started and ended on; no end while it sounds.
    pub start: u32,
    pub end: Option<u32>,
    /// Its own volume.
    own: f32,
    /// For how far away it is, and which side: -1 left, 1 right.
    far: f32,
    pan: f32,
    /// What its volume comes to now, and the most it came to: its own,
    /// its groups', the player's and the distance's, before ducking.
    pub level: f32,
    pub loudest: f32,
    /// The frame of `loudest`, and the side then.
    pub loudest_at: u32,
    pub side: f32,
}

/// An [`AudioServer`] that notes what it is asked to play.
pub struct Listening {
    out: Out,
    heard: Vec<Heard>,
    /// Keep ended sounds too (the report wants them all).
    keep: bool,
    frame: u32,
    /// Groups the Sound tab keeps quiet, and the one it plays alone.
    muted: BTreeSet<String>,
    solo: Option<String>,
    /// The master volume to go back to, while hushed.
    hushed: Option<f32>,
}

/// The most sounds kept for a report.
const KEPT: usize = 4096;

impl Listening {
    pub fn new(out: Out) -> Self {
        Self {
            out,
            heard: Vec::new(),
            keep: false,
            frame: 0,
            muted: BTreeSet::new(),
            solo: None,
            hushed: None,
        }
    }

    /// Nothing is played: what the editor's Play did before it had sound.
    pub fn muted() -> Self {
        Self::new(Out::Muted(Box::new(MockAudio::new())))
    }

    /// The switch that holds the sounds, when they are really played.
    pub(crate) fn hold_switch(&self) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
        match &self.out {
            Out::Mixed(mixed) => Some(mixed.hold_switch()),
            Out::Muted(_) => None,
        }
    }

    /// Keep every sound, ended or not.
    pub fn keeping(mut self) -> Self {
        self.keep = true;
        self
    }

    /// Keep the groups of `muted` quiet, and all but `solo`'s when there
    /// is one. The game does not see it: its volumes stay as they are.
    pub fn hold(&mut self, muted: &BTreeSet<String>, solo: Option<&str>) {
        if self.muted == *muted && self.solo.as_deref() == solo {
            return;
        }
        self.muted.clone_from(muted);
        self.solo = solo.map(str::to_string);
        let volumes: Vec<(SoundId, f32)> = self
            .heard
            .iter()
            .filter(|h| h.end.is_none())
            .map(|h| (h.sound, self.let_through(&h.group, h.own)))
            .collect();
        for (sound, volume) in volumes {
            self.server_mut().set_volume(sound, volume);
        }
    }

    /// Silence everything while the game is held, and back.
    pub fn hush(&mut self, hushed: bool) {
        match (hushed, self.hushed) {
            (true, None) => {
                self.hushed = Some(self.master_volume());
                self.server_mut().set_master_volume(0.0);
            }
            (false, Some(volume)) => {
                self.server_mut().set_master_volume(volume);
                self.hushed = None;
            }
            _ => {}
        }
    }

    /// `volume`, or nothing when `group` is kept quiet.
    fn let_through(&self, group: &str, volume: f32) -> f32 {
        let mut chain = vec![group.to_string()];
        if let Some(mix) = self.server().mix() {
            let mut at = mix.group(group).and_then(|g| g.parent.clone());
            while let Some(name) = at {
                at = mix.group(&name).and_then(|g| g.parent.clone());
                chain.push(name);
            }
        }
        let muted = chain.iter().any(|g| self.muted.contains(g));
        let other = self.solo.as_ref().is_some_and(|s| !chain.contains(s));
        if muted || other { 0.0 } else { volume }
    }

    /// The group `options` plays in.
    fn group_for(&self, options: &PlayOptions) -> String {
        self.server()
            .mix()
            .map(|m| {
                m.group_of(options.group, options.path, options.looped)
                    .to_string()
            })
            .unwrap_or_default()
    }

    /// The muted server, when this is one.
    pub fn mock(&self) -> Option<&MockAudio> {
        match &self.out {
            Out::Muted(mock) => Some(mock),
            Out::Mixed(_) => None,
        }
    }

    /// The sounds, oldest first: those sounding, or all of them when
    /// [`keeping`](Self::keeping).
    pub fn heard(&self) -> &[Heard] {
        &self.heard
    }

    /// Once a frame, after the game's: where each sound is now.
    pub fn tick(&mut self, frame: u32) {
        self.frame = frame;
        let mut heard = std::mem::take(&mut self.heard);
        for h in heard.iter_mut().filter(|h| h.end.is_none()) {
            if !self.server().is_playing(h.sound) && !matches!(self.out, Out::Muted(_)) {
                h.end = Some(frame);
                h.level = 0.0;
                continue;
            }
            h.level = h.own * self.gain(&h.group) * h.far;
            if h.level > h.loudest {
                (h.loudest, h.loudest_at, h.side) = (h.level, frame, h.pan);
            }
        }
        if !self.keep {
            heard.retain(|h| h.end.is_none());
        }
        self.heard = heard;
    }

    /// What `group` and those it is in multiply a sound by.
    fn gain(&self, group: &str) -> f32 {
        let server = self.server();
        let Some(mix) = server.mix() else { return 1.0 };
        let mut at = mix.group(group);
        let mut gain = 1.0;
        while let Some(group) = at {
            gain *= group.volume * server.group_volume(&group.name);
            at = group.parent.as_deref().and_then(|p| mix.group(p));
        }
        gain
    }

    fn server(&self) -> &dyn AudioServer {
        match &self.out {
            Out::Muted(mock) => &**mock,
            Out::Mixed(mixed) => &**mixed,
        }
    }

    fn server_mut(&mut self) -> &mut dyn AudioServer {
        match &mut self.out {
            Out::Muted(mock) => &mut **mock,
            Out::Mixed(mixed) => &mut **mixed,
        }
    }

    fn note(&mut self, sound: SoundId, options: &PlayOptions) {
        if self.heard.len() >= KEPT {
            return;
        }
        let group = self.group_for(options);
        let (far, pan) = options.placement.unwrap_or((1.0, 0.0));
        let own = options.volume.clamp(0.0, 1.0);
        let level = own * self.gain(&group) * far;
        self.heard.push(Heard {
            sound,
            file: options.path.unwrap_or_default().to_string(),
            group,
            looped: options.looped,
            // The game's frame in progress.
            start: self.frame + 1,
            end: None,
            own,
            far,
            pan,
            level,
            loudest: level,
            loudest_at: self.frame + 1,
            side: pan,
        });
    }

    fn change(&mut self, sound: SoundId, with: impl FnOnce(&mut Heard)) {
        if let Some(h) = self.heard.iter_mut().find(|h| h.sound == sound) {
            with(h);
        }
    }

    fn end(&mut self, which: impl Fn(&Heard) -> bool) {
        let frame = self.frame + 1;
        for h in self.heard.iter_mut().filter(|h| h.end.is_none()) {
            if which(h) {
                h.end = Some(frame);
                h.level = 0.0;
            }
        }
    }
}

impl AudioServer for Listening {
    fn play(&mut self, clip: AudioClipId, volume: f32, pitch: f32) -> SoundId {
        self.play_with(clip, &PlayOptions::new().volume(volume).pitch(pitch))
    }

    fn play_looped(&mut self, clip: AudioClipId, volume: f32) -> SoundId {
        self.play_with(clip, &PlayOptions::new().volume(volume).looped(true))
    }

    fn play_with(&mut self, clip: AudioClipId, options: &PlayOptions) -> SoundId {
        let mut sent = *options;
        sent.volume = self.let_through(&self.group_for(options), options.volume);
        let sound = self.server_mut().play_with(clip, &sent);
        self.note(sound, options);
        sound
    }

    fn set_mix(&mut self, mix: &Mix) {
        self.server_mut().set_mix(mix);
    }

    fn set_placement(&mut self, sound: SoundId, gain: f32, pan: f32) {
        self.server_mut().set_placement(sound, gain, pan);
        self.change(sound, |h| (h.far, h.pan) = (gain, pan));
    }

    fn mix(&self) -> Option<&Mix> {
        self.server().mix()
    }

    fn set_group_volume(&mut self, group: &str, volume: f32) {
        self.server_mut().set_group_volume(group, volume);
    }

    fn group_volume(&self, group: &str) -> f32 {
        self.server().group_volume(group)
    }

    fn is_clip_ready(&self, clip: AudioClipId) -> bool {
        self.server().is_clip_ready(clip)
    }

    fn set_volume(&mut self, sound: SoundId, volume: f32) {
        let held = self.heard.iter().find(|h| h.sound == sound);
        let sent = held.map_or(volume, |h| self.let_through(&h.group, volume));
        self.server_mut().set_volume(sound, sent);
        self.change(sound, |h| h.own = volume.clamp(0.0, 1.0));
    }

    fn is_playing(&self, sound: SoundId) -> bool {
        self.server().is_playing(sound)
    }

    fn stop(&mut self, sound: SoundId) {
        self.server_mut().stop(sound);
        self.end(|h| h.sound == sound);
    }

    fn stop_all(&mut self) {
        self.server_mut().stop_all();
        self.end(|_| true);
    }

    fn set_master_volume(&mut self, volume: f32) {
        match self.hushed.as_mut() {
            Some(held) => *held = volume.clamp(0.0, 1.0),
            None => self.server_mut().set_master_volume(volume),
        }
    }

    fn master_volume(&self) -> f32 {
        self.hushed.unwrap_or_else(|| self.server().master_volume())
    }

    fn flush(&mut self) {
        self.server_mut().flush();
    }

    fn load_clip(&mut self, bytes: &[u8]) -> Result<AudioClipId, ServerError> {
        self.server_mut().load_clip(bytes)
    }

    fn destroy_clip(&mut self, clip: AudioClipId) {
        self.server_mut().destroy_clip(clip);
    }

    fn supports(&self, feature: AudioFeature) -> bool {
        self.server().supports(feature)
    }
}

/// Frames a second of a sound written to a file.
pub const RATE: u32 = 48_000;

/// `frames` as a 16-bit stereo WAV file.
pub fn wav(frames: &[[f32; 2]]) -> Vec<u8> {
    let data = (frames.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for word in [16u32, 0x0002_0001, RATE, RATE * 4, 0x0010_0004] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for side in frames.iter().flatten() {
        let sample = (side.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Where a side is, in words.
fn side(pan: f32) -> String {
    let much = (pan.abs() * 100.0).round();
    match () {
        () if much < 1.0 => "middle".to_string(),
        () if pan < 0.0 => format!("left {much}%"),
        () => format!("right {much}%"),
    }
}

/// The report of `play --sound`: every sound, then each group's loudest
/// sample in each second (`levels`: per second, per group of `groups`,
/// and the whole last).
pub fn report(heard: &[Heard], groups: &[String], levels: &[Vec<f32>], frames: u32) -> Vec<String> {
    let at = |frame: u32| f64::from(frame.saturating_sub(1)) / 60.0;
    let mut lines = vec![format!("{} sounds", heard.len())];
    for h in heard {
        let file = if h.file.is_empty() {
            "(a clip)"
        } else {
            &h.file
        };
        let until = match h.end {
            Some(end) => format!("{:.2} s", at(end)),
            None => format!("{:.2} s, still sounding", at(frames + 1)),
        };
        lines.push(format!(
            "  {:.2} s to {until}: {file} in {}{}, volume at most {:.2} (at {:.2} s, {})",
            at(h.start),
            h.group,
            if h.looped { ", looped" } else { "" },
            h.loudest,
            at(h.loudest_at),
            side(h.side),
        ));
    }
    lines.push("the loudest sample in each second, 0 to 1:".into());
    let names = groups.iter().map(String::as_str).chain(["everything"]);
    for (i, name) in names.enumerate() {
        let row: Vec<f32> = levels
            .iter()
            .map(|s| s.get(i).copied().unwrap_or(0.0))
            .collect();
        if row.iter().all(|&v| v == 0.0) && name != "everything" {
            continue;
        }
        let row: Vec<String> = row.iter().map(|v| format!("{v:.2}")).collect();
        lines.push(format!("  {name:<10} {}", row.join(" ")));
    }
    lines
}
