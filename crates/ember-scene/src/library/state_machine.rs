//! `StateMachine`: a script in one of a few states (ADR-166).

use ember_assets::Handle;
use ember_core::Variant;
use ember_macros::Node;
use std::collections::{BTreeMap, BTreeSet};

use super::AnimationPlayer;
use super::animation::{holds, used_triggers};
use crate::animation::{AnimationFile, MachineState};
use crate::script::ScriptArg;
use crate::{Node, NodeContext, NodeId};

/// Emitted by a [`StateMachine`] once it is in another state: after the
/// script's `exit_` and `enter_`. `from` is empty for the first state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateChanged {
    pub machine: NodeId,
    pub from: String,
    pub to: String,
}

/// Keeps a script in one of the states of a machine, drawn in the editor's
/// States view and kept in a `.eanim` file. Each frame, after every
/// `process`, it takes the first transition that holds and calls the
/// functions the `target`'s script has for its states:
///
/// - `exit_<state>(self, to)`, then `enter_<state>(self, from)`, when it
///   goes from one to another;
/// - `update_<state>(self, dt)`, every frame in the state.
///
/// A state's name with a space or a sign in it has `_` there. Transitions
/// ask about the values set with [`set_param`](Self::set_param), and about
/// `time`, the seconds in the state. Emits [`StateChanged`].
///
/// With a `player`, each state plays its animation there. A state without
/// one leaves the player as it is.
#[derive(Node, Debug, Clone)]
#[class_name = "StateMachine"]
pub struct StateMachine {
    name: String,
    /// The animation file (.eanim) the machine is in.
    #[export]
    pub file: String,
    /// The machine in the file. Empty: its first.
    #[export]
    pub machine: String,
    /// The node whose script has the states' functions, as a path from
    /// this node (.. is its parent).
    #[export]
    pub target: String,
    /// The AnimationPlayer that plays the states' animations, as a path
    /// from this node. Empty: none, and "at end" does not wait.
    #[export]
    pub player: String,
    /// Off: it stays as it is, and calls nothing.
    #[export]
    pub running: bool,
    /// On: it runs with the physics steps, as `physics_process` does.
    #[export]
    pub physics: bool,
    state: String,
    time: f32,
    params: BTreeMap<String, Variant>,
    triggers: BTreeSet<String>,
    /// Asked for with `go`.
    asked: Option<String>,
    handle: Option<Handle<AnimationFile>>,
    /// The `file` the handle is of.
    loaded: String,
    warned: BTreeSet<String>,
}

impl Default for StateMachine {
    fn default() -> Self {
        Self {
            name: "StateMachine".into(),
            file: String::new(),
            machine: String::new(),
            target: "..".into(),
            player: String::new(),
            running: true,
            physics: false,
            state: String::new(),
            time: 0.0,
            params: BTreeMap::new(),
            triggers: BTreeSet::new(),
            asked: None,
            handle: None,
            loaded: String::new(),
            warned: BTreeSet::new(),
        }
    }
}

/// A change of state.
struct Change {
    to: String,
    state: MachineState,
    blend: f32,
}

impl StateMachine {
    /// One that runs the first machine of the file at `file`.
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

    /// The script function for a state: `enter_`, `update_` or `exit_` and
    /// its name, as Luau can have it.
    pub fn function(kind: &str, state: &str) -> String {
        let letter = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
        kind.chars().chain(state.chars().map(letter)).collect()
    }

    /// The state it is in; empty before its first step.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// Seconds in that state.
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Go to `state` at the next step, whatever the transitions say: into
    /// the state it is in too, which starts over. `false` when the machine
    /// has no such state.
    pub fn go(&mut self, state: &str) -> bool {
        let known = match &self.handle {
            Some(h) if self.loaded == self.file => h
                .get()
                .machine(&self.machine)
                .is_none_or(|(_, m)| m.states.contains_key(state)),
            _ => true,
        };
        if known {
            self.asked = Some(state.into());
        }
        known
    }

    /// Set what the transitions ask about; `Nil` unsets it.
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

    /// Where to go now, if anywhere. Uses up what it was asked with.
    fn next(&mut self, at_end: bool) -> Option<Change> {
        let handle = self.handle.clone()?;
        let file = handle.get();
        let Some((_, machine)) = file.machine(&self.machine) else {
            let why = match self.machine.as_str() {
                "" => format!("{} has no machine", self.file),
                name => format!("{} has no machine {name:?}", self.file),
            };
            self.warn(why);
            return None;
        };
        let asked = self.asked.take().and_then(|to| {
            let known = machine.states.contains_key(&to);
            if !known {
                self.warn(format!("{}: no state {to:?}", self.file));
            }
            known.then_some((to, 0.0))
        });
        let next = asked.or_else(|| {
            // The first step, or the state was taken out of the file.
            if !machine.states.contains_key(&self.state) {
                return Some((machine.start.clone(), 0.0));
            }
            let taken = machine.transitions.iter().find(|t| {
                holds(
                    t,
                    &self.state,
                    at_end,
                    self.time,
                    &self.params,
                    &self.triggers,
                )
            })?;
            for name in used_triggers(taken) {
                self.triggers.remove(name);
            }
            Some((taken.to.clone(), taken.blend))
        });
        let (to, blend) = next?;
        let Some(state) = machine.states.get(&to).cloned() else {
            self.warn(format!("{}: no state {to:?}", self.file));
            return None;
        };
        Some(Change { to, state, blend })
    }

    /// One step, once the pass is over: this node and its target are in
    /// the tree, so the script's functions reach both.
    fn step(ctx: &mut NodeContext, id: NodeId, dt: f32) {
        let Some(this) = ctx.tree().get_as_mut::<Self>(id) else {
            return;
        };
        if !this.state.is_empty() {
            this.time += dt;
        }
        let (target, player) = (this.target.clone(), this.player.clone());
        let found = ctx.tree().find(id, &target);
        let player_id = match player.is_empty() {
            true => None,
            false => ctx.tree().find(id, &player),
        };
        let at_end = player_id
            .and_then(|p| ctx.tree().get_as::<AnimationPlayer>(p))
            .is_none_or(AnimationPlayer::at_end);
        let Some(this) = ctx.tree().get_as_mut::<Self>(id) else {
            return;
        };
        if found.is_none() {
            this.warn(format!("no node at {target:?}"));
        }
        if !player.is_empty() && player_id.is_none() {
            this.warn(format!("no node at {player:?}"));
        }
        if let Some(Change { to, state, blend }) = this.next(at_end) {
            let from = this.state.clone();
            let text = |s: &str| vec![ScriptArg::Value(Variant::String(s.into()))];
            if let Some(target) = found.filter(|_| !from.is_empty()) {
                ctx.call_script_if(target, &Self::function("exit_", &from), text(&to));
            }
            let Some(this) = ctx.tree().get_as_mut::<Self>(id) else {
                return;
            };
            this.state.clone_from(&to);
            this.time = 0.0;
            if let Some(player) =
                player_id.and_then(|p| ctx.tree().get_as_mut::<AnimationPlayer>(p))
            {
                player.enter(&state, blend);
            }
            if let Some(target) = found {
                ctx.call_script_if(target, &Self::function("enter_", &to), text(&from));
            }
            ctx.emit(StateChanged {
                machine: id,
                from,
                to,
            });
        }
        let Some(this) = ctx.tree().get_as::<Self>(id) else {
            return;
        };
        if let (false, Some(target)) = (this.state.is_empty(), found) {
            let update = Self::function("update_", &this.state);
            let dt = ScriptArg::Value(Variant::Float(f64::from(dt)));
            ctx.call_script_if(target, &update, vec![dt]);
        }
    }

    fn run(&mut self, dt: f32, ctx: &mut NodeContext) {
        self.load(ctx);
        if !self.running || dt <= 0.0 {
            return;
        }
        let id = ctx.current_id();
        ctx.tree()
            .queue_emit(Box::new(move |ctx| Self::step(ctx, id, dt)));
    }
}

impl Node for StateMachine {
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.load(ctx);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        if !self.physics {
            self.run(dt, ctx);
        }
    }

    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        if self.physics {
            self.run(dt, ctx);
        }
    }
}
