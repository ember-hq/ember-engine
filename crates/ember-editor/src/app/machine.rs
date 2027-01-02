//! What the state machine view's commands do: every change goes to the
//! `.eanim` file at once, as the timeline's do.

use super::EditorApp;
use super::machine_view::{
    Arrow, GraphCommand, GraphShow, NO_ANIMATION, Picked, StateBox, StatesMore,
};
use super::timeline::Timeline;
use crate::animations;
use ember_core::Variant;
use ember_scene::animation::{AnimationFile, Condition, Machine, MachineState, Transition};
use ember_scene::{AnimationPlayer, StateMachine};
use std::collections::BTreeMap;
use std::path::Path;

/// The places in `text` that are not between quotes.
fn bare(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let (mut quoted, mut escaped) = (false, false);
    text.char_indices().filter(move |&(_, c)| {
        let was = quoted;
        if escaped {
            escaped = false;
        } else if c == '\\' && quoted {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        }
        !was && c != '"'
    })
}

/// The conditions of `text`, each as it is written.
pub(super) fn split_conditions(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for (i, _) in bare(text).filter(|(_, c)| *c == ',') {
        parts.push(&text[from..i]);
        from = i + 1;
    }
    parts.push(&text[from..]);
    let parts = parts.into_iter().map(str::trim);
    parts.filter(|p| !p.is_empty()).collect()
}

/// `speed > 10`: the parameter, how it is compared, and with what.
/// `None` for a trigger.
pub(super) fn split_compare(one: &str) -> Option<(&str, &str, &str)> {
    let (at, c) = bare(one).find(|(_, c)| "!=<>".contains(*c))?;
    let long = one[at + c.len_utf8()..].starts_with('=');
    let end = at + 1 + usize::from(long);
    let op = match &one[at..end] {
        "==" => "=",
        op => op,
    };
    Some((one[..at].trim(), op, one[end..].trim()))
}

/// A text written without quotes reads back as itself.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.contains([',', '"', '\\', '=', '!', '<', '>'])
        && !matches!(s, "true" | "false")
        && s.parse::<f64>().is_err()
}

/// `speed > 10, jump, on = true`: conditions as a person writes them.
pub fn write_conditions(when: &[Condition]) -> String {
    let value = |v: &Variant| match v {
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) if f.fract() == 0.0 => format!("{f:.1}"),
        Variant::Float(f) => f.to_string(),
        Variant::String(s) if plain(s) => s.clone(),
        Variant::String(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        other => format!("{other:?}"),
    };
    let one = |c: &Condition| match c {
        Condition::Trigger(p) => p.clone(),
        Condition::Is(p, v) => format!("{p} = {}", value(v)),
        Condition::Not(p, v) => format!("{p} != {}", value(v)),
        Condition::Above(p, n) => format!("{p} > {n}"),
        Condition::Below(p, n) => format!("{p} < {n}"),
    };
    when.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// The other way: what [`write_conditions`] writes.
pub fn read_conditions(text: &str) -> Result<Vec<Condition>, String> {
    let value = |v: &str| match (v, v.parse::<i64>(), v.parse::<f64>()) {
        ("true", ..) => Variant::Bool(true),
        ("false", ..) => Variant::Bool(false),
        (_, Ok(i), _) => Variant::Int(i),
        (_, _, Ok(f)) => Variant::Float(f),
        _ => Variant::String(
            match v.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                Some(inner) => {
                    let mut out = String::new();
                    let mut chars = inner.chars();
                    while let Some(c) = chars.next() {
                        out.push(if c == '\\' {
                            chars.next().unwrap_or(c)
                        } else {
                            c
                        });
                    }
                    out
                }
                None => v.to_string(),
            },
        ),
    };
    let one = |part: &str| {
        let wrong =
            || format!("{part:?} is not a condition: `jump`, `speed > 10`, `on = true`, `a != 2`");
        if let Some((name, op, v)) = split_compare(part) {
            if name.is_empty() || v.is_empty() {
                return Err(wrong());
            }
            let name = name.to_string();
            let limit = || v.parse::<f64>().map_err(|_| wrong());
            return Ok(match op {
                "!=" => Condition::Not(name, value(v)),
                "=" => Condition::Is(name, value(v)),
                ">" => Condition::Above(name, limit()?),
                "<" => Condition::Below(name, limit()?),
                ">=" | "<=" => {
                    return Err(format!("{part:?}: only `>` and `<`, there is no `{op}`"));
                }
                _ => return Err(wrong()),
            });
        }
        if part.contains(char::is_whitespace) {
            return Err(wrong());
        }
        Ok(Condition::Trigger(part.to_string()))
    };
    split_conditions(text).into_iter().map(one).collect()
}

/// Write down where each state is shown, before the states change: one
/// without a place of its own goes by its rank among the names.
fn keep_places(machine: &mut Machine, places: &BTreeMap<String, (f32, f32)>) {
    for (name, state) in &mut machine.states {
        if state.at.is_none() {
            state.at = places.get(name).copied();
        }
    }
}

impl Timeline {
    /// The machine shown: the one picked, else the file's first.
    fn shown_machine(&self) -> Option<(&String, &Machine)> {
        self.data
            .machines
            .get_key_value(&self.machine)
            .or_else(|| self.data.machines.iter().next())
    }

    /// Change the shown machine and write the file.
    fn change_machine(
        &mut self,
        root: &Path,
        with: impl FnOnce(&mut Machine, &AnimationFile) -> Result<(), String>,
    ) {
        let Some((name, _)) = self.shown_machine() else {
            self.note = "Name a new machine first".into();
            return;
        };
        let name = name.clone();
        self.change(root, |file| {
            let mut machine = file.machines.remove(&name).ok_or("No machine")?;
            with(&mut machine, file)?;
            // The last state gone, the machine goes with it.
            if machine.states.is_empty() {
                return Ok(());
            }
            machine.check(file)?;
            file.machines.insert(name.clone(), machine);
            Ok(())
        });
    }

    /// Take away the selected state, with its arrows, or transition.
    pub(super) fn remove_picked(&mut self, root: &Path) {
        let places = self.places.clone();
        match self.picked.take() {
            Some(Picked::State(name)) => self.change_machine(root, |m, _| {
                keep_places(m, &places);
                m.states.remove(&name);
                m.transitions.retain(|t| t.from != name && t.to != name);
                if m.start == name {
                    m.start = m.states.keys().next().cloned().unwrap_or_default();
                }
                Ok(())
            }),
            Some(Picked::Transition(i)) => self.change_machine(root, |m, _| {
                if i < m.transitions.len() {
                    m.transitions.remove(i);
                }
                Ok(())
            }),
            None => {}
        }
    }

    pub(super) fn graph_command(&mut self, root: &Path, command: GraphCommand) {
        use GraphCommand as C;
        let places = self.places.clone();
        let state = match &self.picked {
            Some(Picked::State(s)) => s.clone(),
            _ => String::new(),
        };
        let transition = match self.picked {
            Some(Picked::Transition(i)) => Some(i),
            _ => None,
        };
        let changed = |m: &mut Machine, f: &dyn Fn(&mut Transition)| {
            if let Some(t) = transition.and_then(|i| m.transitions.get_mut(i)) {
                f(t);
            }
        };
        match command {
            C::Toggle => {
                self.states = !self.states;
                self.previewing &= !self.states;
                self.playing = false;
                self.recording = false;
            }
            C::Step(by) => {
                let names: Vec<&String> = self.data.machines.keys().collect();
                let now = self.shown_machine().map(|(n, _)| n);
                if let Some(i) = names.iter().position(|n| Some(*n) == now) {
                    let next = (i as i32 + by).rem_euclid(names.len() as i32) as usize;
                    self.machine = names[next].clone();
                    self.picked = None;
                }
            }
            C::Pick(name) => {
                if self.data.machines.contains_key(&name) {
                    self.machine = name;
                    self.picked = None;
                }
            }
            C::Plays(name) => self.change_machine(root, |m, _| {
                let s = m.states.get_mut(&state).ok_or("Select a state first")?;
                s.animation = match name.as_str() {
                    NO_ANIMATION => String::new(),
                    _ => name,
                };
                Ok(())
            }),
            C::Fill => self.small = !self.small,
            C::New(name) => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let scripted = self.scripted;
                self.change(root, |file| {
                    if !file.machines.contains_key(&name) {
                        // A script's states need no animation.
                        let first = file.animations.keys().next().filter(|_| !scripted);
                        let state = MachineState {
                            animation: first.cloned().unwrap_or_default(),
                            speed: 1.0,
                            at: None,
                        };
                        let first = first.cloned().unwrap_or_else(|| "idle".into());
                        let machine = Machine {
                            start: first.clone(),
                            states: [(first, state)].into(),
                            transitions: Vec::new(),
                        };
                        file.machines.insert(name.clone(), machine);
                    }
                    Ok(())
                });
                self.machine = name;
                self.picked = None;
            }
            C::NewState(x, y) => {
                let mut made = String::new();
                let scripted = self.scripted;
                self.change_machine(root, |m, file| {
                    keep_places(m, &places);
                    // Named after an animation no state is called by.
                    let free = |n: &str| !m.states.contains_key(n);
                    let mut all = file.animations.keys();
                    let animation = all
                        .find(|a| free(a))
                        .or_else(|| file.animations.keys().next())
                        .filter(|_| !scripted)
                        .cloned()
                        .unwrap_or_default();
                    let base = match animation.as_str() {
                        "" => "state",
                        animation => animation,
                    };
                    let mut name = base.to_string();
                    let mut n = 2;
                    while !free(&name) {
                        name = format!("{base}{n}");
                        n += 1;
                    }
                    let state = MachineState {
                        animation,
                        speed: 1.0,
                        at: Some((x, y)),
                    };
                    m.states.insert(name.clone(), state);
                    made = name;
                    Ok(())
                });
                self.picked = (!made.is_empty()).then_some(Picked::State(made));
            }
            C::SelectState(name) => {
                self.picked = (!name.is_empty()).then_some(Picked::State(name));
            }
            C::SelectTransition(i) => self.picked = Some(Picked::Transition(i)),
            C::MoveState(name, x, y) => self.change_machine(root, |m, _| {
                keep_places(m, &places);
                if let Some(s) = m.states.get_mut(&name) {
                    s.at = Some((x, y));
                }
                Ok(())
            }),
            C::Link(from, to) => {
                let mut made = None;
                self.change_machine(root, |m, _| {
                    m.transitions.push(Transition {
                        from,
                        to,
                        ..Transition::default()
                    });
                    made = Some(m.transitions.len() - 1);
                    Ok(())
                });
                if let Some(i) = made {
                    self.picked = Some(Picked::Transition(i));
                }
            }
            C::Animation(by) => self.change_machine(root, |m, file| {
                let names: Vec<&String> = file.animations.keys().collect();
                let s = m.states.get_mut(&state).ok_or("Select a state first")?;
                let i = names.iter().position(|n| **n == s.animation).unwrap_or(0);
                let next = (i as i32 + by).rem_euclid(names.len().max(1) as i32) as usize;
                if let Some(name) = names.get(next) {
                    s.animation.clone_from(name);
                }
                Ok(())
            }),
            C::Speed(text) => match text.trim().parse::<f32>() {
                Ok(speed) if speed >= 0.0 && speed.is_finite() => {
                    self.change_machine(root, |m, _| {
                        if let Some(s) = m.states.get_mut(&state) {
                            s.speed = speed;
                        }
                        Ok(())
                    });
                }
                _ => self.note = format!("{text:?} is not a speed"),
            },
            C::RenameState(to) => {
                let to = to.trim().to_string();
                if to.is_empty() || to == state {
                    return;
                }
                let mut done = false;
                self.change_machine(root, |m, _| {
                    if to == "*" || m.states.contains_key(&to) {
                        return Err(format!("there is already a state {to:?}"));
                    }
                    keep_places(m, &places);
                    let s = m.states.remove(&state).ok_or("Select a state first")?;
                    m.states.insert(to.clone(), s);
                    if m.start == state {
                        m.start.clone_from(&to);
                    }
                    for t in &mut m.transitions {
                        if t.from == state {
                            t.from.clone_from(&to);
                        }
                        if t.to == state {
                            t.to.clone_from(&to);
                        }
                    }
                    done = true;
                    Ok(())
                });
                if done {
                    self.picked = Some(Picked::State(to));
                }
            }
            C::Order(by) => {
                let mut now = None;
                self.change_machine(root, |m, _| {
                    let i = transition.ok_or("Select an arrow first")?;
                    let to = i as i32 + by;
                    if i < m.transitions.len() && (0..m.transitions.len() as i32).contains(&to) {
                        m.transitions.swap(i, to as usize);
                        now = Some(to as usize);
                    }
                    Ok(())
                });
                if let Some(i) = now {
                    self.picked = Some(Picked::Transition(i));
                }
            }
            C::RenameAnimation(to) => {
                let to = to.trim().to_string();
                let from = self.animation.clone();
                if to.is_empty() || to == from {
                    return;
                }
                let args = [("to".to_string(), Variant::String(to.clone()))].into();
                self.change(root, |file| {
                    animations::change(file, "rename", &from, &args)
                });
                if self.data.animations.contains_key(&to) {
                    self.animation = to;
                    self.selected = None;
                    self.note = "Scenes and scripts still say the old name".into();
                }
            }
            C::DeleteAnimation => {
                let name = self.animation.clone();
                self.change(root, |file| {
                    animations::change(file, "remove", &name, &Default::default())
                });
                if !self.data.animations.contains_key(&name) {
                    self.animation = self
                        .data
                        .animations
                        .keys()
                        .next()
                        .cloned()
                        .unwrap_or_default();
                    (self.time, self.selected, self.playing) = (0.0, None, false);
                }
            }
            C::Start => self.change_machine(root, |m, _| {
                if m.states.contains_key(&state) {
                    m.start.clone_from(&state);
                }
                Ok(())
            }),
            C::Blend(text) => match text.trim().parse::<f32>() {
                Ok(blend) if blend >= 0.0 && blend.is_finite() => {
                    self.change_machine(root, |m, _| {
                        changed(m, &|t| t.blend = blend);
                        Ok(())
                    });
                }
                _ => self.note = format!("{text:?} is not a time in seconds"),
            },
            C::AtEnd => self.change_machine(root, |m, _| {
                changed(m, &|t| t.at_end = !t.at_end);
                Ok(())
            }),
            C::When(text) => match read_conditions(&text) {
                Ok(when) => self.change_machine(root, |m, _| {
                    changed(m, &|t| t.when.clone_from(&when));
                    Ok(())
                }),
                Err(e) => self.note = e,
            },
        }
    }
}

/// A `StateMachine` and the player it has, or an `AnimationPlayer` alone.
struct Live<'a> {
    machine: Option<&'a StateMachine>,
    player: Option<&'a AnimationPlayer>,
}

impl Live<'_> {
    fn state(&self) -> &str {
        match (self.machine, self.player) {
            (Some(m), _) => m.state(),
            (None, Some(p)) => p.state(),
            (None, None) => "",
        }
    }

    fn param(&self, name: &str) -> Option<&Variant> {
        match self.machine {
            Some(m) => m.param(name),
            None => self.player?.param(name),
        }
    }
}

impl EditorApp {
    /// What runs this file's machine in a running game.
    fn live(&self) -> Option<Live<'_>> {
        let play = self.play.as_ref().or(self.backstage.as_ref())?;
        let tree = self.doc.tree();
        let path = super::timeline::path_from(tree, tree.root()?, self.timeline.player?)?;
        let running = play.tree();
        let id = running.find(running.root()?, &path)?;
        match running.get_as::<StateMachine>(id) {
            Some(machine) => {
                let player = running.find(id, &machine.player);
                let player = player.filter(|_| !machine.player.is_empty());
                Some(Live {
                    machine: Some(machine),
                    player: player.and_then(|p| running.get_as(p)),
                })
            }
            None => Some(Live {
                machine: None,
                player: Some(running.get_as(id)?),
            }),
        }
    }

    /// The state machines are over the centre: nothing there is the
    /// scene view's.
    pub(super) fn states_over(&self) -> bool {
        self.timeline_shown() && self.timeline.states && !self.timeline.small
    }

    /// `pos` is in the Timeline tab, or in the state view.
    pub(super) fn in_timeline(&self, pos: glam::Vec2) -> bool {
        let t = &self.timeline;
        let (view, side) = super::machine_view::states_rects(&self.layout, t.small);
        self.timeline_shown()
            && (super::timeline_rect(&self.layout).contains(pos)
                || t.states && (view.contains(pos) || side.contains(pos)))
    }

    /// What the state view shows beside the machine.
    pub(super) fn states_more(&self) -> StatesMore {
        let t = &self.timeline;
        let live = self.live();
        let mut parameters: Vec<(String, String)> = Vec::new();
        // The seconds in the state are there without a script setting them.
        let clock = |name: &str| {
            let machine = live.as_ref()?.machine?;
            (name == "time").then(|| Variant::Float(f64::from(machine.time())))
        };
        let when = t
            .shown_machine()
            .into_iter()
            .flat_map(|(_, m)| &m.transitions)
            .flat_map(|t| &t.when);
        for c in when {
            let (name, kind) = match c {
                Condition::Trigger(p) => (p, "trigger"),
                Condition::Is(p, v) | Condition::Not(p, v) => (
                    p,
                    match v {
                        Variant::Bool(_) => "yes or no",
                        Variant::Int(_) | Variant::Float(_) => "number",
                        _ => "text",
                    },
                ),
                Condition::Above(p, _) | Condition::Below(p, _) => (p, "number"),
            };
            if parameters.iter().any(|(n, _)| n == name) {
                continue;
            }
            let held = live.as_ref().and_then(|l| l.param(name).cloned());
            let held = held.or_else(|| clock(name)).map(|v| match v {
                Variant::Float(f) => format!("{f:.2}"),
                Variant::Bool(b) => b.to_string(),
                Variant::Int(i) => i.to_string(),
                Variant::String(s) => s,
                other => format!("{other:?}"),
            });
            parameters.push((name.clone(), held.unwrap_or_else(|| kind.into())));
        }
        let progress = live.as_ref().and_then(|l| {
            let p = l.player?;
            let length = t.data.animations.get(p.current())?.length;
            (length > 0.0 && !l.state().is_empty()).then(|| p.time() / length)
        });
        StatesMore {
            machines: t.data.machines.keys().cloned().collect(),
            animations: t.data.animations.keys().cloned().collect(),
            parameters,
            live: live.is_some(),
            scripted: t.scripted,
            progress,
            small: t.small,
            note: t.note.clone(),
        }
    }

    pub(super) fn graph_show(&self) -> Option<GraphShow> {
        let t = &self.timeline;
        if !t.states {
            return None;
        }
        let empty = match (t.player, t.file.is_empty(), t.scripted) {
            (None, ..) => "Add a StateMachine or an AnimationPlayer node to the scene",
            (_, true, true) => "Set the node's File, for example anims/guard.eanim",
            (_, true, _) => "Set the player's File, for example anims/door.eanim",
            (_, _, true) => {
                "Name a new machine above, for a script that is in one state or another"
            }
            _ => "Name a new machine above, to play one animation or another as the game goes",
        };
        let Some((name, machine)) = t.shown_machine() else {
            return Some(GraphShow {
                empty: empty.into(),
                ..GraphShow::default()
            });
        };
        let states = machine
            .states
            .iter()
            .map(|(name, s)| StateBox {
                name: name.clone(),
                animation: s.animation.clone(),
                speed: s.speed,
                at: s.at,
            })
            .collect();
        let arrows = machine
            .transitions
            .iter()
            .map(|t| {
                let when = write_conditions(&t.when);
                let mut label = when.clone();
                if t.at_end {
                    let and = if label.is_empty() { "" } else { ", " };
                    label = format!("{label}{and}at end");
                }
                Arrow {
                    from: t.from.clone(),
                    to: t.to.clone(),
                    when,
                    label,
                    blend: t.blend,
                    at_end: t.at_end,
                }
            })
            .collect();
        // One that an undo or another tool took away is not selected.
        let picked = t.picked.clone().filter(|p| match p {
            Picked::State(s) => machine.states.contains_key(s),
            Picked::Transition(i) => *i < machine.transitions.len(),
        });
        Some(GraphShow {
            machine: name.clone(),
            start: machine.start.clone(),
            states,
            arrows,
            picked,
            current: self.live().map(|l| l.state().into()).unwrap_or_default(),
            empty: empty.into(),
        })
    }
}
