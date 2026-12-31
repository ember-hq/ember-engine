//! `AnimationPlayer`: plays the animations of a `.eanim` file (ADR-155).

use ember_assets::{AudioClip, Handle};
use ember_core::Variant;
use ember_macros::Node;
use ember_servers::SoundId;
use std::collections::{BTreeMap, BTreeSet};

use crate::animation::{Animation, AnimationFile, AnimationRepeat, SoundKey, Track, sample};
use crate::script::ScriptArg;
use crate::sprites::AnimationFinished;
use crate::{Node, NodeContext, NodeId};

/// What a track does when the time passes one of its keys.
enum Event {
    Call(String, String, Vec<Variant>),
    Sound(SoundKey),
}

/// Plays the named animations of a `.eanim` file on the nodes under
/// `root`: properties that move, script methods called and sounds, all
/// against one clock. It writes when its turn comes in `process`, in tree
/// order, and emits [`AnimationFinished`] at the end of one that does not
/// repeat.
#[derive(Node, Debug, Clone)]
#[class_name = "AnimationPlayer"]
pub struct AnimationPlayer {
    name: String,
    /// The animation file (.eanim) it plays from.
    #[export]
    pub file: String,
    /// The node the paths of the tracks start from, as a path from the
    /// player (.. is its parent).
    #[export]
    pub root: String,
    /// The animation it starts with. Empty: waits for play.
    #[export]
    pub autoplay: String,
    /// Multiplies time: 1 is the file's pace, 0 holds.
    #[export]
    pub speed: f32,
    current: String,
    playing: bool,
    /// Seconds into the run: past `length`, a `PingPong` is on its way back.
    phase: f32,
    /// The keys at the starting time are still to be run.
    starting: bool,
    /// Write the values again, though the time stands.
    stale: bool,
    handle: Option<Handle<AnimationFile>>,
    /// The `file` the handle is of.
    loaded: String,
    clips: BTreeMap<String, Handle<AudioClip>>,
    sounds: Vec<SoundId>,
    /// Stop the sounds at the next `process`.
    silence: bool,
    warned: BTreeSet<String>,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self {
            name: "AnimationPlayer".into(),
            file: String::new(),
            root: "..".into(),
            autoplay: String::new(),
            speed: 1.0,
            current: String::new(),
            playing: false,
            phase: 0.0,
            starting: false,
            stale: false,
            handle: None,
            loaded: String::new(),
            clips: BTreeMap::new(),
            sounds: Vec::new(),
            silence: false,
            warned: BTreeSet::new(),
        }
    }
}

impl AnimationPlayer {
    /// A player of the file at `file`.
    pub fn new(file: &str) -> Self {
        Self {
            file: file.into(),
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: play `animation` once ready.
    pub fn autoplaying(mut self, animation: &str) -> Self {
        self.autoplay = animation.into();
        self
    }

    /// Play `animation` from its start. The one already playing goes on
    /// undisturbed; a paused one goes on where it is. `false` when the file
    /// is loaded and has no animation of that name.
    pub fn play(&mut self, animation: &str) -> bool {
        if !self.has(animation) {
            return false;
        }
        if self.current != animation {
            self.current = animation.into();
            self.phase = 0.0;
            self.starting = true;
        } else if !self.playing && self.is_at_end() {
            self.phase = 0.0;
            self.starting = true;
        }
        self.playing = true;
        true
    }

    /// Stop, and forget which animation it was. Values stay as they are.
    pub fn stop(&mut self) {
        self.playing = false;
        self.starting = false;
        self.phase = 0.0;
        self.current.clear();
        self.silence = true;
    }

    /// Hold where it is; [`play`](Self::play) of the same one goes on.
    pub fn pause(&mut self) {
        self.playing = false;
    }

    /// Go to `time` seconds into the current animation. No method is called
    /// and no sound starts on the way.
    pub fn seek(&mut self, time: f32) {
        let length = self.with_current(|a| a.length).unwrap_or(f32::MAX);
        self.phase = time.clamp(0.0, length);
        self.starting = false;
        self.stale = true;
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// The animation playing or paused; empty when stopped.
    pub fn current(&self) -> &str {
        &self.current
    }

    /// Seconds into the current animation.
    pub fn time(&self) -> f32 {
        match self.with_current(|a| a.length) {
            Some(length) if self.phase > length => 2.0 * length - self.phase,
            _ => self.phase,
        }
    }

    /// Whether the file, if it is loaded, holds `animation`.
    fn has(&self, animation: &str) -> bool {
        match &self.handle {
            Some(h) if self.loaded == self.file => h.get().animations.contains_key(animation),
            _ => true,
        }
    }

    fn with_current<R>(&self, f: impl FnOnce(&Animation) -> R) -> Option<R> {
        let handle = self.handle.as_ref()?;
        let file = handle.get();
        file.animations.get(&self.current).map(f)
    }

    fn is_at_end(&self) -> bool {
        self.with_current(|a| a.repeat == AnimationRepeat::Once && self.phase >= a.length)
            .unwrap_or(false)
    }

    fn warn(&mut self, why: String) {
        if self.warned.insert(why.clone()) {
            ember_core::log_warn!("⚠️  {}: {why}", self.name);
        }
    }

    fn load(&mut self, ctx: &mut NodeContext) {
        if self.loaded == self.file {
            return;
        }
        self.loaded = self.file.clone();
        self.handle = None;
        if self.file.is_empty() {
            return;
        }
        let Some(assets) = ctx.assets() else { return };
        match assets.load::<AnimationFile>(&self.file) {
            Ok(handle) => self.handle = Some(handle),
            Err(e) => self.warn(format!("{}: {e}", self.file)),
        }
    }

    /// Move the clock on by `step` seconds, gathering the events passed.
    /// `true` when an animation that does not repeat reached its end.
    fn advance(&mut self, animation: &Animation, step: f32, events: &mut Vec<Event>) -> bool {
        let length = animation.length;
        if std::mem::take(&mut self.starting) {
            let at = self.time_of(animation);
            gather(animation, events, |k| k == at);
        }
        if length <= 0.0 {
            return animation.repeat == AnimationRepeat::Once;
        }
        let lap = match animation.repeat {
            AnimationRepeat::PingPong => 2.0 * length,
            _ => length,
        };
        // A step longer than a few laps runs their events once over.
        let mut left = step.min(4.0 * lap);
        while left > 0.0 {
            let back = self.phase >= length && animation.repeat == AnimationRepeat::PingPong;
            let end = if back { 2.0 * length } else { length };
            let next = (self.phase + left).min(end);
            left -= next - self.phase;
            if back {
                let (from, to) = (2.0 * length - self.phase, 2.0 * length - next);
                gather_back(animation, events, |k| k >= to && k < from);
            } else {
                let from = self.phase;
                gather(animation, events, |k| k > from && k <= next);
            }
            self.phase = next;
            if next < end {
                break;
            }
            match animation.repeat {
                AnimationRepeat::Once => return true,
                AnimationRepeat::Loop => {
                    self.phase = 0.0;
                    gather(animation, events, |k| k == 0.0);
                }
                AnimationRepeat::PingPong if back => self.phase = 0.0,
                AnimationRepeat::PingPong => {}
            }
        }
        false
    }

    fn time_of(&self, animation: &Animation) -> f32 {
        if self.phase > animation.length {
            2.0 * animation.length - self.phase
        } else {
            self.phase
        }
    }

    /// Write every value track at the current time.
    fn pose(&mut self, animation: &Animation, root: NodeId, ctx: &mut NodeContext) {
        let time = self.time_of(animation);
        for track in &animation.tracks {
            let Track::Value {
                node,
                property,
                keys,
            } = track
            else {
                continue;
            };
            let Some(value) = sample(keys, time) else {
                continue;
            };
            let Some(target) = ctx.tree().find(root, node) else {
                self.warn(format!("no node at {node:?}"));
                continue;
            };
            let written = ctx
                .tree()
                .get_mut(target)
                .is_some_and(|n| super::tween::write_like(n, property, &value));
            if written {
                ctx.tree().touch(target);
            } else if target != ctx.current_id() {
                self.warn(format!("{node:?}: {property:?} would not take {value:?}"));
            }
        }
    }

    fn run(&mut self, event: Event, root: NodeId, ctx: &mut NodeContext) {
        match event {
            Event::Call(node, method, args) => {
                let Some(target) = ctx.tree().find(root, &node) else {
                    self.warn(format!("no node at {node:?}"));
                    return;
                };
                let args = args.into_iter().map(ScriptArg::Value).collect();
                ctx.call_script(target, &method, args);
            }
            Event::Sound(key) => {
                if !self.clips.contains_key(&key.clip) {
                    let Some(clip) = super::load_clip(ctx, &self.name, &key.clip) else {
                        return;
                    };
                    self.clips.insert(key.clip.clone(), clip);
                }
                let clip = self.clips[&key.clip].get().id;
                let sound = ctx.audio().play(clip, key.volume, key.pitch);
                ctx.own_sound(sound);
                self.sounds.push(sound);
            }
        }
    }

    /// Let go of the sounds that are over, or of all of them, stopped.
    fn drop_sounds(&mut self, ctx: &mut NodeContext, stop: bool) {
        self.sounds.retain(|&sound| {
            if stop {
                ctx.audio().stop(sound);
            }
            let keep = !stop && ctx.audio().is_playing(sound);
            if !keep {
                ctx.release_sound(sound);
            }
            keep
        });
    }
}

/// The events whose time `wanted` accepts, in time order.
fn gather(animation: &Animation, events: &mut Vec<Event>, wanted: impl Fn(f32) -> bool) {
    let mut timed = Vec::new();
    for track in &animation.tracks {
        match track {
            Track::Call { node, keys } => {
                for k in keys.iter().filter(|k| wanted(k.at)) {
                    let event = Event::Call(node.clone(), k.method.clone(), k.args.clone());
                    timed.push((k.at, event));
                }
            }
            Track::Sound { keys } => {
                for k in keys.iter().filter(|k| wanted(k.at)) {
                    timed.push((k.at, Event::Sound(k.clone())));
                }
            }
            Track::Value { .. } => {}
        }
    }
    timed.sort_by(|a, b| a.0.total_cmp(&b.0));
    events.extend(timed.into_iter().map(|(_, e)| e));
}

/// [`gather`] on the way back: latest first.
fn gather_back(animation: &Animation, events: &mut Vec<Event>, wanted: impl Fn(f32) -> bool) {
    let from = events.len();
    gather(animation, events, wanted);
    events[from..].reverse();
}

impl Node for AnimationPlayer {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.load(ctx);
        if !self.autoplay.is_empty() && self.current.is_empty() {
            let name = self.autoplay.clone();
            if !self.play(&name) {
                self.warn(format!("{} has no animation {name:?}", self.file));
            }
        }
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.load(ctx);
        let stop = std::mem::take(&mut self.silence);
        self.drop_sounds(ctx, stop);
        let stale = std::mem::take(&mut self.stale);
        let step = (dt * self.speed).max(0.0);
        let moves = self.playing && step > 0.0;
        if self.current.is_empty() || !(moves || stale) {
            return;
        }
        // Copied out: a call may play another, and the file may reload.
        let Some(animation) = self.with_current(Clone::clone) else {
            if self.handle.is_some() {
                self.warn(format!("{} has no animation {:?}", self.file, self.current));
                self.playing = false;
            }
            return;
        };
        let Some(root) = ctx.find(&self.root) else {
            self.warn(format!("no node at {:?}", self.root));
            return;
        };
        let mut events = Vec::new();
        let finished = moves && self.advance(&animation, step, &mut events);
        if finished {
            self.playing = false;
        }
        self.pose(&animation, root, ctx);
        let name = self.current.clone();
        for event in events {
            self.run(event, root, ctx);
        }
        if finished {
            ctx.emit(AnimationFinished {
                node: ctx.current_id(),
                clip: name,
            });
        }
    }
}
