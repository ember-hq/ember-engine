//! `AnimationPlayer`: plays the animations of a `.eanim` file (ADR-155).

use ember_assets::{AudioClip, Handle};
use ember_core::Variant;
use ember_macros::Node;
use ember_servers::SoundId;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::animation::{
    Animation, AnimationFile, AnimationRepeat, Condition, MachineState, SoundKey, Track,
    Transition, blend, sample,
};
use crate::script::ScriptArg;
use crate::sprites::AnimationFinished;
use crate::{Node, NodeContext, NodeId};

/// What a track does when the time passes one of its keys.
enum Event {
    Call(String, String, Vec<Variant>),
    Sound(SoundKey),
}

/// A property of a node.
type Key = (NodeId, String);
type Pose = HashMap<Key, Variant>;

/// An animation and where its clock is.
#[derive(Debug, Clone, Default)]
struct Run {
    name: String,
    /// Seconds into the run: past `length`, a `PingPong` is on its way back.
    phase: f32,
    /// The keys at the starting time are still to be run.
    starting: bool,
    /// Reached the end of one that does not repeat.
    ended: bool,
    /// One that repeats finished a lap in the last step.
    lapped: bool,
}

impl Run {
    fn new(animation: &str) -> Self {
        Self {
            name: animation.into(),
            starting: true,
            ..Self::default()
        }
    }
}

/// A state machine running on a layer.
#[derive(Debug, Clone)]
struct Driver {
    machine: String,
    /// Empty until the file is there and the first state is entered.
    state: String,
    /// The crossfade into that first state.
    blend: f32,
    /// Seconds in the state.
    time: f32,
}

/// What a crossfade comes from.
#[derive(Debug, Clone)]
enum Source {
    /// Whatever the properties hold.
    Nothing,
    /// The animation before, which goes on while it fades.
    Run(Run),
    /// Where a crossfade that was cut short had got to.
    Pose(Pose),
}

#[derive(Debug, Clone)]
struct Fade {
    elapsed: f32,
    duration: f32,
    from: Source,
}

impl Fade {
    fn new(duration: f32, from: Source) -> Self {
        Self {
            elapsed: 0.0,
            duration,
            from,
        }
    }

    /// How far it has got, 0 to 1.
    fn done(&self) -> f32 {
        if self.elapsed >= self.duration {
            1.0
        } else {
            self.elapsed / self.duration
        }
    }
}

#[derive(Debug, Clone)]
struct Layer {
    run: Run,
    paused: bool,
    weight: f32,
    fade: Option<Fade>,
    /// On its way out: `fade` takes its weight to nothing.
    leaving: bool,
    /// Write again, though its time stands.
    stale: bool,
    /// What it gave last, before its weight.
    last: Pose,
    /// The state's speed, for a layer a state machine drives.
    pace: f32,
    driver: Option<Driver>,
}

impl Layer {
    fn is_playing(&self) -> bool {
        !self.paused && !self.leaving && !self.run.ended
    }

    /// Its animation has ended, or a lap of it has; or it has none.
    fn at_end(&self) -> bool {
        self.run.ended || self.run.lapped || self.run.name.is_empty()
    }

    /// Whether a step of time changes what it gives.
    fn moves(&self) -> bool {
        !self.paused && (self.fade.is_some() || self.is_playing())
    }
}

/// How [`AnimationPlayer::play_with`] plays.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct PlayOptions {
    /// Which layer: 0 is the base, and a higher one covers those below.
    pub layer: u32,
    /// Seconds to crossfade from what the layer had.
    pub blend: f32,
    /// Seconds into the animation to start at.
    pub from: Option<f32>,
    /// How much the layer covers those below, 0 to 1. `None` leaves it as
    /// it was; a new layer has 1.
    pub weight: Option<f32>,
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
    /// The state machine it runs from the start, in place of `autoplay`.
    #[export]
    pub machine: String,
    /// The animation it plays: setting it plays that one, empty stops.
    /// Key it on another player's timeline to run this one inside it.
    #[export]
    pub animation: String,
    /// The `animation` last obeyed.
    obeyed: String,
    /// Multiplies time: 1 is the file's pace, 0 holds.
    #[export]
    pub speed: f32,
    layers: BTreeMap<u32, Layer>,
    /// What the state machines' transitions ask about.
    params: BTreeMap<String, Variant>,
    triggers: BTreeSet<String>,
    /// What a property held before something covered it.
    rest: Pose,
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
            machine: String::new(),
            animation: String::new(),
            obeyed: String::new(),
            speed: 1.0,
            layers: BTreeMap::new(),
            params: BTreeMap::new(),
            triggers: BTreeSet::new(),
            rest: Pose::new(),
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

    /// Play `animation` on the base layer from its start. The one already
    /// playing goes on undisturbed; a paused one goes on where it is.
    /// `false` when the file is loaded and has no animation of that name.
    pub fn play(&mut self, animation: &str) -> bool {
        self.play_with(animation, PlayOptions::default())
    }

    /// [`play`](Self::play) on any layer, with a crossfade or a weight. A
    /// state machine on that layer gives way to it.
    pub fn play_with(&mut self, animation: &str, options: PlayOptions) -> bool {
        if !self.has(animation) {
            return false;
        }
        let layer = options.layer;
        self.switch(animation, options, false);
        if let Some(l) = self.layers.get_mut(&layer) {
            l.driver = None;
            l.pace = 1.0;
        }
        if let Some(from) = options.from {
            self.seek_layer(layer, from);
        }
        true
    }

    /// Put `animation` on a layer. `restart`: from its start even when it
    /// is the one already there.
    fn switch(&mut self, animation: &str, options: PlayOptions, restart: bool) {
        let blend = options.blend.max(0.0);
        let weight = options.weight.map(|w| w.clamp(0.0, 1.0));
        let run = Run::new(animation);
        match self.layers.get_mut(&options.layer) {
            None => {
                let fade = (blend > 0.0).then(|| Fade::new(blend, Source::Nothing));
                self.layers.insert(
                    options.layer,
                    Layer {
                        run,
                        paused: false,
                        weight: weight.unwrap_or(1.0),
                        fade,
                        leaving: false,
                        stale: false,
                        last: Pose::new(),
                        pace: 1.0,
                        driver: None,
                    },
                );
            }
            Some(layer) => {
                if restart || layer.run.name != animation || layer.leaving {
                    let old = std::mem::replace(&mut layer.run, run);
                    let from = match layer.fade {
                        Some(_) => Source::Pose(layer.last.clone()),
                        None => Source::Run(old),
                    };
                    // Even of no length: it gives back what only the old
                    // one covered.
                    layer.fade = Some(Fade::new(blend, from));
                    layer.leaving = false;
                } else if layer.run.ended {
                    layer.run = run;
                }
                layer.paused = false;
                if let Some(weight) = weight {
                    layer.stale |= weight != layer.weight;
                    layer.weight = weight;
                }
            }
        }
    }

    /// Run the state machine `machine` of the file on a layer, from its
    /// first state. The one already running goes on. `from` is not used.
    /// `false` when the file is loaded and has no machine of that name.
    pub fn start_machine(&mut self, machine: &str, options: PlayOptions) -> bool {
        match &self.handle {
            Some(h) if self.loaded == self.file && !h.get().machines.contains_key(machine) => {
                return false;
            }
            _ => {}
        }
        if let Some(l) = self.layers.get_mut(&options.layer)
            && !l.leaving
            && l.driver.as_ref().is_some_and(|d| d.machine == machine)
        {
            l.paused = false;
            return true;
        }
        let driver = Driver {
            machine: machine.into(),
            state: String::new(),
            blend: options.blend,
            time: 0.0,
        };
        let weight = options.weight.map(|w| w.clamp(0.0, 1.0));
        match self.layers.get_mut(&options.layer) {
            Some(l) => {
                l.leaving = false;
                l.paused = false;
                if let Some(weight) = weight {
                    l.weight = weight;
                }
                l.driver = Some(driver);
            }
            // The first state gives the layer its animation.
            None => {
                self.switch("", options, false);
                if let Some(l) = self.layers.get_mut(&options.layer) {
                    l.fade = None;
                    l.driver = Some(driver);
                }
            }
        }
        true
    }

    /// The state the base layer's machine is in; empty without one.
    pub fn state(&self) -> &str {
        self.state_on(0)
    }

    pub fn state_on(&self, layer: u32) -> &str {
        match self.layers.get(&layer) {
            Some(l) if !l.leaving => l.driver.as_ref().map_or("", |d| &d.state),
            _ => "",
        }
    }

    /// Set what the machines' transitions ask about; `Nil` unsets it.
    pub fn set_param(&mut self, name: &str, value: Variant) {
        if value == Variant::Nil {
            self.params.remove(name);
            self.triggers.remove(name);
        } else {
            self.params.insert(name.into(), value);
        }
    }

    pub fn param(&self, name: &str) -> Option<&Variant> {
        self.params.get(name)
    }

    /// Pull a trigger: it stays pulled until a transition uses it.
    pub fn trigger(&mut self, name: &str) {
        self.triggers.insert(name.into());
    }

    /// Take at most one transition on each layer that runs a machine.
    fn step_machines(&mut self, file: &AnimationFile, step: f32) {
        let mut enter = Vec::new();
        let mut used = Vec::new();
        let mut gone = Vec::new();
        for (&number, layer) in &mut self.layers {
            let at_end = layer.at_end();
            let Some(driver) = &mut layer.driver else {
                continue;
            };
            if layer.leaving || layer.paused {
                continue;
            }
            driver.time += step;
            let Some(machine) = file.machines.get(&driver.machine) else {
                gone.push((number, format!("no machine {:?}", driver.machine)));
                continue;
            };
            let next = if driver.state.is_empty() {
                Some((machine.start.as_str(), driver.blend))
            } else if step > 0.0 {
                let taken = machine.transitions.iter().find(|t| {
                    holds(
                        t,
                        &driver.state,
                        at_end,
                        driver.time,
                        &self.params,
                        &self.triggers,
                    )
                });
                taken.map(|t| {
                    used.extend(used_triggers(t).cloned());
                    (t.to.as_str(), t.blend)
                })
            } else {
                None
            };
            let Some((to, blend)) = next else {
                continue;
            };
            match machine.states.get(to) {
                Some(state) => enter.push((number, to.to_string(), state.clone(), blend)),
                None => gone.push((number, format!("no state {to:?}"))),
            }
        }
        for name in used {
            self.triggers.remove(&name);
        }
        for (number, why) in gone {
            self.warn(format!("{}: {why}", self.file));
            if let Some(l) = self.layers.get_mut(&number) {
                l.driver = None;
            }
        }
        for (number, name, state, blend) in enter {
            let options = PlayOptions {
                layer: number,
                blend,
                ..PlayOptions::default()
            };
            let first = self
                .layers
                .get(&number)
                .is_some_and(|l| l.run.name.is_empty());
            // One that plays nothing leaves what there is.
            let plays = !state.animation.is_empty();
            if plays {
                self.switch(&state.animation, options, true);
            }
            if let Some(l) = self.layers.get_mut(&number) {
                // Nothing came before the first: fade from what is there.
                if first && plays {
                    let fade = (blend > 0.0).then(|| Fade::new(blend, Source::Nothing));
                    l.fade = fade;
                }
                l.stale = true;
                l.pace = state.speed.max(0.0);
                if let Some(d) = &mut l.driver {
                    d.state = name;
                    d.time = 0.0;
                }
            }
        }
    }

    /// Play a state's animation on the base layer, for a `StateMachine`. A
    /// state without one leaves what plays.
    pub(crate) fn enter(&mut self, state: &MachineState, blend: f32) {
        if !state.animation.is_empty() {
            if !self.has(&state.animation) {
                self.warn(format!(
                    "{} has no animation {:?}",
                    self.file, state.animation
                ));
                return;
            }
            let options = PlayOptions {
                blend,
                ..PlayOptions::default()
            };
            self.switch(&state.animation, options, true);
        }
        if let Some(l) = self.layers.get_mut(&0) {
            l.driver = None;
            l.pace = state.speed.max(0.0);
        }
    }

    /// Whether the base layer's animation is at its end, or at the end of
    /// a lap. Nothing that plays is at its end too.
    pub(crate) fn at_end(&self) -> bool {
        self.layers.get(&0).is_none_or(Layer::at_end)
    }

    /// Stop every layer, and forget what played. Values stay as they are.
    pub fn stop(&mut self) {
        self.layers.clear();
        self.rest.clear();
        self.silence = true;
    }

    /// Stop everything: the layers above the base give back what they
    /// covered over `blend` seconds.
    pub fn stop_all(&mut self, blend: f32) {
        self.stop_layer(0, 0.0);
        let above: Vec<u32> = self.layers.keys().copied().collect();
        above.iter().for_each(|&l| self.stop_layer(l, blend));
    }

    /// Stop one layer over `blend` seconds. A layer above the base gives
    /// back what it covered; the base leaves its values as they are.
    pub fn stop_layer(&mut self, layer: u32, blend: f32) {
        if layer == 0 {
            self.layers.remove(&0);
        } else if let Some(l) = self.layers.get_mut(&layer) {
            l.fade = Some(Fade::new(blend.max(0.0), Source::Nothing));
            l.leaving = true;
            l.paused = false;
            l.stale = true;
        }
    }

    /// Hold every layer where it is; [`play`](Self::play) of the same
    /// animation goes on.
    pub fn pause(&mut self) {
        self.layers.values_mut().for_each(|l| l.paused = true);
    }

    pub fn pause_layer(&mut self, layer: u32) {
        if let Some(l) = self.layers.get_mut(&layer) {
            l.paused = true;
        }
    }

    /// Go to `time` seconds into the base layer's animation. No method is
    /// called and no sound starts on the way.
    pub fn seek(&mut self, time: f32) {
        self.seek_layer(0, time);
    }

    pub fn seek_layer(&mut self, layer: u32, time: f32) {
        let length = self.length_on(layer).unwrap_or(f32::MAX);
        if let Some(l) = self.layers.get_mut(&layer) {
            l.run.phase = time.clamp(0.0, length);
            l.run.starting = false;
            // A finished one holds there until it is played.
            l.paused |= std::mem::take(&mut l.run.ended);
            l.stale = true;
        }
    }

    /// Whether any layer's clock is running.
    pub fn is_playing(&self) -> bool {
        self.layers.values().any(Layer::is_playing)
    }

    pub fn is_playing_on(&self, layer: u32) -> bool {
        self.layers.get(&layer).is_some_and(Layer::is_playing)
    }

    /// The base layer's animation, playing or paused; empty when stopped.
    pub fn current(&self) -> &str {
        self.current_on(0)
    }

    pub fn current_on(&self, layer: u32) -> &str {
        match self.layers.get(&layer) {
            Some(l) if !l.leaving => &l.run.name,
            _ => "",
        }
    }

    /// Seconds into the base layer's animation.
    pub fn time(&self) -> f32 {
        self.time_on(0)
    }

    pub fn time_on(&self, layer: u32) -> f32 {
        let Some(l) = self.layers.get(&layer) else {
            return 0.0;
        };
        match self.length_on(layer) {
            Some(length) => l.run.time(length),
            None => l.run.phase,
        }
    }

    /// Whether the file, if it is loaded, holds `animation`.
    fn has(&self, animation: &str) -> bool {
        match &self.handle {
            Some(h) if self.loaded == self.file => h.get().animations.contains_key(animation),
            _ => true,
        }
    }

    fn length_on(&self, layer: u32) -> Option<f32> {
        let name = &self.layers.get(&layer)?.run.name;
        let handle = self.handle.as_ref()?;
        let file = handle.get();
        file.animations.get(name).map(|a| a.length)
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

    /// Every value `run` keys, at its time.
    fn sample_run(
        &mut self,
        animation: &Animation,
        run: &Run,
        root: NodeId,
        ctx: &mut NodeContext,
    ) -> Vec<(Key, Variant)> {
        let time = run.time(animation.length);
        let mut values = Vec::new();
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
            match ctx.tree().find(root, node) {
                Some(target) => values.push(((target, property.clone()), value)),
                None => self.warn(format!("no node at {node:?}")),
            }
        }
        values
    }

    /// Put the layers together and write what changed.
    fn pose(&mut self, file: &AnimationFile, moved: &[u32], root: NodeId, ctx: &mut NodeContext) {
        // In writing order; `true` when it is to be written.
        let mut out: Vec<(Key, Variant, bool)> = Vec::new();
        let mut index: HashMap<Key, usize> = HashMap::new();
        let mut rest = Pose::new();
        let mut layers = std::mem::take(&mut self.layers);
        for (&number, layer) in &mut layers {
            let Some(animation) = file.animations.get(&layer.run.name) else {
                continue;
            };
            let live = moved.contains(&number);
            let done = layer.fade.as_ref().map_or(1.0, Fade::done);
            let new = self.sample_run(animation, &layer.run, root, ctx);
            let old: Vec<(Key, Variant)> = match layer.fade.as_ref().map(|f| &f.from) {
                _ if layer.leaving => Vec::new(),
                Some(Source::Run(run)) => match file.animations.get(&run.name) {
                    Some(a) => self.sample_run(a, run, root, ctx),
                    None => Vec::new(),
                },
                Some(Source::Pose(pose)) => {
                    pose.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
                }
                _ => Vec::new(),
            };
            let fading_in = !layer.leaving && done < 1.0;
            let mut values: Vec<(Key, Option<Variant>, Option<Variant>)> =
                new.into_iter().map(|(k, v)| (k, None, Some(v))).collect();
            for (key, value) in old {
                match values.iter_mut().find(|v| v.0 == key) {
                    Some(v) => v.1 = Some(value),
                    None => values.push((key, Some(value), None)),
                }
            }
            layer.last.clear();
            for (key, old, new) in values {
                let at = index.get(&key).copied();
                // What is under this layer: the layers below, or what the
                // property held before it was covered.
                let under = at.map(|i| out[i].1.clone()).or_else(|| {
                    let needed = number > 0 || fading_in;
                    let held = self.rest.get(&key).cloned();
                    let held = held.or_else(|| needed.then(|| read(ctx, &key)).flatten())?;
                    rest.insert(key.clone(), held.clone());
                    Some(held)
                });
                let from_under = |to: &Variant, t: f32| match &under {
                    Some(u) => blend(u, to, t),
                    None => to.clone(),
                };
                let value = match (old, new) {
                    (Some(a), Some(b)) => blend(&a, &b, done),
                    (None, Some(b)) if fading_in => from_under(&b, done),
                    (None, Some(b)) => b,
                    // Only the one before keys it: above the base it goes
                    // back to what was under, on the base it stays.
                    (Some(a), None) if number > 0 => from_under(&a, 1.0 - done),
                    (Some(a), None) => a,
                    (None, None) => continue,
                };
                layer.last.insert(key.clone(), value.clone());
                let weight = layer.weight * if layer.leaving { 1.0 - done } else { 1.0 };
                let value = if weight >= 1.0 {
                    value
                } else {
                    from_under(&value, weight)
                };
                match at {
                    Some(i) => {
                        out[i].1 = value;
                        out[i].2 |= live;
                    }
                    None => {
                        index.insert(key.clone(), out.len());
                        out.push((key, value, live));
                    }
                }
            }
        }
        layers.retain(|_, l| !(l.leaving && l.fade.as_ref().is_none_or(|f| f.done() >= 1.0)));
        for layer in layers.values_mut() {
            layer.stale = false;
            if layer.fade.as_ref().is_some_and(|f| f.done() >= 1.0) {
                layer.fade = None;
            }
        }
        self.layers = layers;
        self.rest = rest;
        for ((target, property), value, live) in out {
            if !live {
                continue;
            }
            let written = ctx
                .tree()
                .get_mut(target)
                .is_some_and(|n| super::tween::write_like(n, &property, &value));
            if written {
                ctx.tree().touch(target);
            } else if target != ctx.current_id() {
                let name = ctx.tree().get(target).map(|n| n.name().to_string());
                self.warn(format!(
                    "{}: {property:?} would not take {value:?}",
                    name.unwrap_or_default()
                ));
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
                let options = ember_servers::PlayOptions::new()
                    .volume(key.volume)
                    .pitch(key.pitch)
                    .path(&key.clip);
                let hearing = crate::Hearing {
                    source: crate::SoundSource::Node(root),
                    own: (0.0, 0.0),
                    of_group: true,
                };
                let sound = ctx.play_sound(clip, options, hearing);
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

/// Whether `t` is to be taken from `state`, `time` seconds into it. The
/// condition `time` asks about those seconds, unless a script sets a
/// parameter of that name.
pub(crate) fn holds(
    t: &Transition,
    state: &str,
    at_end: bool,
    time: f32,
    params: &BTreeMap<String, Variant>,
    triggers: &BTreeSet<String>,
) -> bool {
    let from = t.from == state || (t.from == "*" && t.to != state);
    from && (!t.at_end || at_end)
        && t.when.iter().all(|c| {
            if c.name() == "time" && !params.contains_key("time") {
                let clock = [("time".to_string(), Variant::Float(f64::from(time)))];
                return c.holds(&clock.into(), triggers);
            }
            c.holds(params, triggers)
        })
}

/// The triggers that taking `t` uses up.
pub(crate) fn used_triggers(t: &Transition) -> impl Iterator<Item = &String> {
    t.when.iter().filter_map(|c| match c {
        Condition::Trigger(name) => Some(name),
        _ => None,
    })
}

impl Run {
    /// Where in the animation it is.
    fn time(&self, length: f32) -> f32 {
        if self.phase > length {
            2.0 * length - self.phase
        } else {
            self.phase
        }
    }

    /// Move the clock on by `step` seconds, gathering the events passed.
    /// `true` when an animation that does not repeat reached its end.
    fn advance(&mut self, animation: &Animation, step: f32, events: &mut Vec<Event>) -> bool {
        let length = animation.length;
        self.lapped = false;
        if std::mem::take(&mut self.starting) {
            let at = self.time(animation.length);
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
                    self.lapped = true;
                    self.phase = 0.0;
                    gather(animation, events, |k| k == 0.0);
                }
                AnimationRepeat::PingPong if back => {
                    self.lapped = true;
                    self.phase = 0.0;
                }
                AnimationRepeat::PingPong => {}
            }
        }
        false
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

/// The value a property holds now.
fn read(ctx: &mut NodeContext, (target, property): &Key) -> Option<Variant> {
    let node = ctx.tree().get(*target)?;
    super::tween::read(node, property).ok()
}

impl Node for AnimationPlayer {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.load(ctx);
        if !self.machine.is_empty() {
            let name = self.machine.clone();
            if !self.layers.contains_key(&0) && !self.start_machine(&name, PlayOptions::default()) {
                self.warn(format!("{} has no machine {name:?}", self.file));
            }
        } else if !self.autoplay.is_empty() && self.current().is_empty() {
            let name = self.autoplay.clone();
            if !self.play(&name) {
                self.warn(format!("{} has no animation {name:?}", self.file));
            }
        }
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.load(ctx);
        if self.animation != self.obeyed && self.handle.is_some() {
            self.obeyed = self.animation.clone();
            let name = self.animation.clone();
            if name.is_empty() {
                self.stop();
            } else if !self.play(&name) {
                self.warn(format!("{} has no animation {name:?}", self.file));
            }
        }
        let stop = std::mem::take(&mut self.silence);
        self.drop_sounds(ctx, stop);
        let step = (dt * self.speed).max(0.0);
        if self.layers.values().any(|l| l.driver.is_some())
            && let Some(handle) = self.handle.clone()
        {
            self.step_machines(&handle.get(), step);
        }
        let moved: Vec<u32> = self
            .layers
            .iter()
            .filter(|(_, l)| l.stale || (step > 0.0 && l.moves()))
            .map(|(&n, _)| n)
            .collect();
        if moved.is_empty() {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let Some(root) = ctx.find(&self.root) else {
            self.warn(format!("no node at {:?}", self.root));
            return;
        };
        let mut events = Vec::new();
        let mut finished = Vec::new();
        let file = handle.get();
        let mut layers = std::mem::take(&mut self.layers);
        layers.retain(|number, layer| {
            if layer.driver.is_some() && layer.run.name.is_empty() {
                return true;
            }
            let Some(animation) = file.animations.get(&layer.run.name) else {
                let why = format!("{} has no animation {:?}", self.file, layer.run.name);
                self.warn(why);
                return false;
            };
            if step <= 0.0 || !moved.contains(number) || !layer.moves() {
                return true;
            }
            let pace = layer.pace;
            if let Some(fade) = &mut layer.fade {
                fade.elapsed += step;
                if let Source::Run(run) = &mut fade.from
                    && let Some(before) = file.animations.get(&run.name)
                    && !run.ended
                {
                    // It goes on, but calls and sounds no more.
                    run.starting = false;
                    run.ended = run.advance(before, step, &mut Vec::new());
                }
            }
            if layer.is_playing() && layer.run.advance(animation, step * pace, &mut events) {
                layer.run.ended = true;
                finished.push(layer.run.name.clone());
            }
            true
        });
        self.layers = layers;
        self.pose(&file, &moved, root, ctx);
        drop(file);
        for event in events {
            self.run(event, root, ctx);
        }
        for clip in finished {
            ctx.emit(AnimationFinished {
                node: ctx.current_id(),
                clip,
            });
        }
    }
}
