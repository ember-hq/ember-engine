//! The timeline's state and what its commands do. Every change goes to the
//! file at once ([`crate::animations`]); Undo keeps the file's texts, so a
//! change written by a script or an AI tool can be taken back the same way.

use super::machine_view::GraphCommand;
use super::timeline_view::{KeysMore, Lane, TimelineCommand, TimelineShow};
use super::{BottomTab, EditorApp};
use crate::animations;
use crate::icons::{Icon, Picture, class_picture};
use ember_core::Variant;
use ember_scene::NodeId;
use ember_scene::animation::{
    Animation, AnimationFile, AnimationRepeat, KeyData, KeyEase, Track, TrackId, sample,
};
use ember_scene::{AnimationPlayer, StateMachine};
use std::collections::BTreeMap;
use std::path::Path;

/// The eases the arrows go through, in order.
const EASES: [KeyEase; 16] = [
    KeyEase::Linear,
    KeyEase::QuadIn,
    KeyEase::QuadOut,
    KeyEase::QuadInOut,
    KeyEase::CubicIn,
    KeyEase::CubicOut,
    KeyEase::CubicInOut,
    KeyEase::SineIn,
    KeyEase::SineOut,
    KeyEase::SineInOut,
    KeyEase::Smoothstep,
    KeyEase::BackOut,
    KeyEase::ElasticOut,
    KeyEase::BounceOut,
    KeyEase::Hold,
    KeyEase::Curve(0.42, 0.0, 0.58, 1.0),
];

/// Seconds between two looks at the file, for changes made elsewhere.
const LOOK: f32 = 0.25;

#[derive(Debug, Default)]
pub struct Timeline {
    /// The `AnimationPlayer` or the `StateMachine` whose file is shown.
    pub player: Option<NodeId>,
    /// It is a `StateMachine`.
    pub scripted: bool,
    /// Its file, from the project folder.
    pub file: String,
    pub animation: String,
    pub time: f32,
    pub playing: bool,
    /// The selected key: its track and time.
    pub selected: Option<(TrackId, f32)>,
    /// The scene view shows the animation at `time`.
    pub previewing: bool,
    pub recording: bool,
    /// PingPong, on its way back.
    back: bool,
    /// The file is there and does not read: nothing is written over it.
    broken: bool,
    /// Where the states without a place of their own are shown.
    pub(super) places: BTreeMap<String, (f32, f32)>,
    /// Where the scene's undo stack stood before the change being recorded.
    mark: Option<usize>,
    /// The panel has the keys: Delete and Undo are its own.
    pub focused: bool,
    /// The tab shows the state machines, not the keys.
    pub states: bool,
    /// The machine shown, and what is selected in it.
    pub machine: String,
    pub picked: Option<super::machine_view::Picked>,
    /// The machines stay in the bottom dock, not over the centre.
    pub small: bool,
    pub data: AnimationFile,
    /// The file's text as last read; `None` while there is no file.
    seen: Option<String>,
    read: bool,
    pub undo: Vec<Option<String>>,
    pub redo: Vec<Option<String>>,
    pub note: String,
    since: f32,
}

impl Timeline {
    pub fn animation(&self) -> Option<&Animation> {
        self.data.animations.get(&self.animation)
    }

    /// Read the file again if it is another's text now; what it was goes
    /// on the undo stack.
    fn look(&mut self, root: &Path) {
        self.since = 0.0;
        if self.file.is_empty() {
            return;
        }
        let text = match animations::text(root, &self.file) {
            Ok(text) => text,
            Err(e) => {
                self.note = e;
                return;
            }
        };
        if self.read && text == self.seen {
            return;
        }
        if self.read {
            self.undo.push(self.seen.take());
            self.redo.clear();
        }
        self.read = true;
        self.take(text);
    }

    fn take(&mut self, text: Option<String>) {
        let read = text.as_deref().map(AnimationFile::from_ron);
        self.broken = matches!(read, Some(Err(_)));
        match read {
            Some(Ok(data)) => {
                self.data = data;
                self.note.clear();
            }
            Some(Err(e)) => self.note = format!("{}: {e}", self.file),
            None => self.data = AnimationFile::default(),
        }
        self.seen = text;
        if !self.data.animations.contains_key(&self.animation) {
            self.animation = self
                .data
                .animations
                .keys()
                .next()
                .cloned()
                .unwrap_or_default();
        }
    }

    /// Change the file and write it.
    pub(super) fn change(
        &mut self,
        root: &Path,
        f: impl FnOnce(&mut AnimationFile) -> Result<(), String>,
    ) {
        self.look(root);
        if self.broken {
            self.note = format!("{}: mend the file first, it cannot be read", self.file);
            return;
        }
        let mut data = self.data.clone();
        data.format = ember_scene::animation::ANIMATION_FORMAT;
        let done = f(&mut data).and_then(|()| {
            if data == self.data && self.seen.is_some() {
                Ok(())
            } else {
                animations::save(root, &self.file, &data)
            }
        });
        match done {
            Ok(()) => self.look(root),
            Err(e) => self.note = e,
        }
    }

    fn step_back(&mut self, root: &Path, redo: bool) {
        self.look(root);
        let from = if redo { &mut self.redo } else { &mut self.undo };
        let Some(text) = from.pop() else {
            self.note = if redo {
                "Nothing to redo"
            } else {
                "Nothing to undo"
            }
            .into();
            return;
        };
        if let Err(e) = animations::write_text(root, &self.file, text.as_deref()) {
            self.note = e;
            return;
        }
        let now = self.seen.clone();
        if redo {
            self.undo.push(now);
        } else {
            self.redo.push(now);
        }
        self.take(text);
        self.selected = None;
    }

    /// The track of lane `lane` and the time of its key `key`.
    fn key(&self, lane: usize, key: usize) -> Option<(TrackId, f32)> {
        let track = self.animation()?.tracks.get(lane)?;
        Some((track.id(), *track.times().get(key)?))
    }

    fn selected_ease(&self) -> Option<KeyEase> {
        let (id, at) = self.selected.as_ref()?;
        match self.animation()?.track(id)? {
            Track::Value { keys, .. } => keys
                .iter()
                .find(|k| (k.at - at).abs() <= ember_scene::animation::SAME_TIME)
                .map(|k| k.ease),
            _ => None,
        }
    }
}

/// What a new key on `track` at `at` holds: what the track holds there.
fn same_as(track: &Track, at: f32) -> Option<KeyData> {
    let near = |times: Vec<f32>| times.iter().rposition(|&t| t <= at).unwrap_or(0);
    Some(match track {
        Track::Value { keys, .. } => KeyData::Value {
            value: sample(keys, at)?,
            ease: Some(keys.get(near(track.times()))?.ease),
        },
        Track::Call { keys, .. } => {
            let k = keys.get(near(track.times()))?;
            KeyData::Call {
                method: k.method.clone(),
                args: k.args.clone(),
            }
        }
        Track::Sound { keys } => {
            let k = keys.get(near(track.times()))?;
            KeyData::Sound {
                clip: k.clip.clone(),
                volume: k.volume,
                pitch: k.pitch,
            }
        }
    })
}

impl EditorApp {
    pub(super) fn timeline_shown(&self) -> bool {
        self.layout.docks.bottom_on(BottomTab::Timeline)
    }

    /// Each frame: follow the selection and the file, and move the clock.
    pub(super) fn timeline_frame(&mut self, dt: f32, held: bool) {
        self.record_end(held);
        if !self.timeline_shown() {
            self.timeline.previewing = false;
            self.timeline.playing = false;
            self.timeline.recording = false;
            self.timeline.focused = false;
            return;
        }
        // A file opened over the scene takes the centre from the machines.
        if self.states_over() && (self.script_view || self.sprite_view || self.tile_view) {
            self.timeline.states = false;
        }
        let Some(root) = self.files_root() else {
            return;
        };
        let is_player = |id: NodeId| {
            self.doc
                .tree()
                .get(id)
                .map(|n| n.as_any())
                .is_some_and(|n| n.is::<AnimationPlayer>() || n.is::<StateMachine>())
        };
        let selected = self.selected.filter(|&id| is_player(id));
        // Else the one shown before, else the scene's first.
        let player = selected
            .or_else(|| self.timeline.player.filter(|&id| is_player(id)))
            .or_else(|| {
                self.doc
                    .node_ids()
                    .iter()
                    .copied()
                    .find(|&id| is_player(id))
            });
        let file = player
            .and_then(|id| self.doc.tree().get(id))
            .and_then(|n| match n.get_property("file") {
                Some(Variant::String(s)) => Some(s),
                _ => None,
            })
            .unwrap_or_default();
        let text = |key: &str| match self.doc.tree().get(player?)?.get_property(key) {
            Some(Variant::String(s)) => Some(s),
            _ => None,
        };
        let machine = text("machine").unwrap_or_default();
        let scripted =
            player.is_some_and(|id| self.doc.tree().get_as::<StateMachine>(id).is_some());
        let t = &mut self.timeline;
        if player != t.player || file != t.file {
            *t = Timeline {
                // A machine has states to show and, often, no keys.
                states: t.states || scripted,
                scripted,
                machine,
                player,
                file,
                focused: t.focused,
                small: t.small,
                ..Timeline::default()
            };
            t.look(&root);
        }
        t.since += dt;
        if t.since >= LOOK {
            t.look(&root);
        }
        if let (true, Some(a)) = (t.playing, t.data.animations.get(&t.animation)) {
            let (length, repeat) = (a.length.max(0.001), a.repeat);
            let back = t.back && repeat == AnimationRepeat::PingPong;
            t.time += if back { -dt } else { dt };
            if back && t.time <= 0.0 {
                t.time = (-t.time).min(length);
                t.back = false;
            } else if t.time >= length {
                match repeat {
                    AnimationRepeat::Once => {
                        t.time = length;
                        t.playing = false;
                    }
                    AnimationRepeat::Loop => t.time %= length,
                    AnimationRepeat::PingPong => {
                        t.time = (2.0 * length - t.time).max(0.0);
                        t.back = true;
                    }
                }
            }
        } else {
            t.back = false;
        }
    }

    /// Before this frame's input: note where the scene stands, so that
    /// what changes can be keyed and taken back. `held`: a mouse button
    /// has been down since before this frame, so a drag may be going.
    pub(super) fn record_begin(&mut self, held: bool) {
        if !self.timeline.recording {
            self.timeline.mark = None;
        } else if self.timeline.mark.is_none() && !held && !self.doc.in_gesture() {
            self.timeline.mark = Some(self.doc.history_mark());
        }
    }

    /// A recorded change is under way: a drag in the view or the
    /// inspector, not keyed yet.
    pub(super) fn recording_change(&self) -> bool {
        let t = &self.timeline;
        t.recording
            && (self.doc.in_gesture() || t.mark.is_some_and(|m| self.doc.undo_stack().len() > m))
    }

    /// After the input: key what was changed, once the drag is over.
    fn record_end(&mut self, held: bool) {
        if held || self.doc.in_gesture() {
            return;
        }
        let Some(mark) = self.timeline.mark.take() else {
            return;
        };
        let changed = self.doc.properties_since(mark);
        let Some(changed) = changed.filter(|c| !c.is_empty()) else {
            return;
        };
        let Some(root) = self.files_root() else {
            return;
        };
        let tree = self.doc.tree();
        let player = self.timeline.player;
        let base = player.and_then(|p| match tree.get(p)?.get_property("root") {
            Some(Variant::String(path)) => tree.find(p, &path),
            _ => None,
        });
        // Every change must be one the animation can reach; else it stays
        // a change to the scene.
        let keys: Option<Vec<(TrackId, Variant)>> = changed
            .iter()
            .map(|&(node, property)| {
                let id = TrackId::Value {
                    node: path_from(tree, base?, node)?,
                    property: property.into(),
                };
                let value = tree.get(node)?.get_property(property)?;
                (Some(node) != player).then_some((id, value))
            })
            .collect();
        let Some(keys) = keys else {
            self.timeline.note = "Not under the player's root: a change to the scene".into();
            return;
        };
        if self.doc.rollback_to(mark).is_err() {
            return;
        }
        // What the scene itself holds, for the start of a new track.
        self.doc.end_preview();
        let tree = self.doc.tree();
        let before: Vec<Option<Variant>> = changed
            .iter()
            .map(|&(node, property)| tree.get(node)?.get_property(property))
            .collect();
        let (name, at) = (self.timeline.animation.clone(), self.timeline.time);
        self.timeline.change(&root, |file| {
            let a = file.animations.get_mut(&name).ok_or("No animation yet")?;
            for ((id, value), before) in keys.iter().zip(&before) {
                let data = |value: &Variant| KeyData::Value {
                    value: value.clone(),
                    ease: None,
                };
                if a.track(id).is_none()
                    && at > 0.0
                    && let Some(before) = before
                {
                    a.set_key(id, 0.0, data(before))?;
                }
                a.set_key(id, at, data(value))?;
            }
            Ok(())
        });
        self.timeline.selected = keys.last().map(|(id, _)| (id.clone(), at));
    }

    /// What `animation`, on the nodes under `root`, holds at `time`. A
    /// player it sets running is followed, so many deep.
    fn sample_into(
        &self,
        animation: &Animation,
        root: NodeId,
        time: f32,
        depth: u8,
        out: &mut Vec<(NodeId, String, Variant)>,
    ) {
        let tree = self.doc.tree();
        for track in &animation.tracks {
            let Track::Value {
                node,
                property,
                keys,
            } = track
            else {
                continue;
            };
            let (Some(target), Some(value)) = (tree.find(root, node), sample(keys, time)) else {
                continue;
            };
            out.push((target, property.clone(), value.clone()));
            if property != "animation" || depth >= 3 {
                continue;
            }
            // Since the key that set it running.
            let since = keys
                .iter()
                .rev()
                .find(|k| k.at <= time)
                .map_or(0.0, |k| k.at);
            let (Variant::String(name), Some(child)) =
                (value, tree.get_as::<AnimationPlayer>(target))
            else {
                continue;
            };
            let (Some(assets), Some(child_root)) =
                (self.doc.resource_assets(), tree.find(target, &child.root))
            else {
                continue;
            };
            let Ok(file) = assets.load::<AnimationFile>(&child.file) else {
                continue;
            };
            let file = file.get();
            if let Some(inner) = file.animations.get(&name) {
                let local = (time - since) * child.speed.max(0.0);
                let local = match inner.repeat {
                    AnimationRepeat::Once => local.min(inner.length),
                    _ if inner.length > 0.0 => local % inner.length,
                    _ => 0.0,
                };
                self.sample_into(inner, child_root, local, depth + 1, out);
            }
        }
    }

    /// Show the animation at the playhead in the scene view, without
    /// touching what the scene holds.
    pub(super) fn timeline_preview(&mut self) {
        // It would write over what is being changed.
        if self.recording_change() {
            return;
        }
        let t = &self.timeline;
        let (true, Some(player), Some(animation)) = (t.previewing, t.player, t.animation()) else {
            return;
        };
        let tree = self.doc.tree();
        let root = tree.get(player).and_then(|n| match n.get_property("root") {
            Some(Variant::String(path)) => tree.find(player, &path),
            _ => None,
        });
        let Some(root) = root else {
            return;
        };
        let mut values = Vec::new();
        self.sample_into(animation, root, t.time, 0, &mut values);
        self.doc.preview(&values);
    }

    pub(super) fn timeline_show(&self) -> TimelineShow {
        let t = &self.timeline;
        let animation = t.animation();
        let tracks = animation.map(|a| a.tracks.as_slice()).unwrap_or_default();
        let lanes = tracks
            .iter()
            .map(|track| Lane {
                label: match track {
                    Track::Value { node, property, .. } if node == "." => property.clone(),
                    Track::Value { node, property, .. } => format!("{node} · {property}"),
                    Track::Call { node, .. } if node == "." => "Calls".into(),
                    Track::Call { node, .. } => format!("{node} · calls"),
                    Track::Sound { .. } => "Sounds".into(),
                },
                keys: track.times(),
            })
            .collect();
        let selected = t.selected.as_ref().and_then(|(id, at)| {
            let lane = tracks.iter().position(|tr| tr.id() == *id)?;
            let key = tracks[lane]
                .times()
                .iter()
                .position(|k| (k - at).abs() <= ember_scene::animation::SAME_TIME)?;
            Some((lane, key))
        });
        let ease = t.selected_ease();
        let empty = match (t.player, t.file.is_empty(), animation) {
            (None, ..) => "Add an AnimationPlayer node to the scene to animate it",
            (_, true, _) => "Set the node's File, for example anims/door.eanim",
            (_, _, None) => "Name a new animation above",
            _ => "Press Record and change a node, or add a method or a sound at the right",
        };
        TimelineShow {
            graph: self.graph_show(),
            animation: t.animation.clone(),
            length: animation.map_or(0.0, |a| a.length),
            repeat: animation.map_or_else(|| "Once".into(), |a| format!("{:?}", a.repeat)),
            ease: match ease {
                Some(KeyEase::Curve(..)) => "Curve".into(),
                Some(e) => animations::ease_name(e),
                None => "No key".into(),
            },
            curve: match ease {
                Some(KeyEase::Curve(a, b, c, d)) => Some([a, b, c, d]),
                _ => None,
            },
            lanes,
            time: t.time,
            selected,
            playing: t.playing,
            recording: t.recording,
            empty: empty.into(),
            note: t.note.clone(),
        }
    }

    /// What the keys view shows beside [`TimelineShow`].
    pub(super) fn keys_more(&self) -> KeysMore {
        let t = &self.timeline;
        let tree = self.doc.tree();
        let base = t.player.and_then(|p| {
            let path = tree.get(p)?.get_property("root")?;
            tree.find(p, path.as_str()?)
        });
        let tracks = t.animation().map(|a| a.tracks.as_slice());
        let icon = |track: &Track| match track {
            Track::Value { node, .. } => {
                let id = base.and_then(|b| tree.find(b, node));
                let class = id.and_then(|id| self.doc.class_of(id)).unwrap_or("Node");
                let placed = id
                    .and_then(|id| tree.get(id))
                    .is_some_and(|n| n.get_property("position").is_some());
                class_picture(class, placed)
            }
            Track::Call { .. } => Picture::Icon(Icon::Script),
            Track::Sound { .. } => Picture::Icon(Icon::AudioPlayer),
        };
        KeysMore {
            animations: t.data.animations.keys().cloned().collect(),
            eases: EASES
                .iter()
                .map(|e| match e {
                    KeyEase::Curve(..) => "Curve".into(),
                    e => animations::ease_name(*e),
                })
                .collect(),
            icons: tracks.unwrap_or_default().iter().map(icon).collect(),
        }
    }

    pub(super) fn timeline_command(&mut self, command: TimelineCommand) {
        use TimelineCommand as C;
        let Some(root) = self.files_root() else {
            return;
        };
        if command == C::Graph(GraphCommand::Toggle) && !self.timeline.states {
            // The machines take the centre from a file shown there.
            (self.script_view, self.sprite_view, self.tile_view) = (false, false, false);
        }
        let t = &mut self.timeline;
        // The other view opens with nothing to show in it too.
        if t.file.is_empty() && command != C::Graph(GraphCommand::Toggle) {
            return;
        }
        let name = t.animation.clone();
        let on = |file: &mut AnimationFile, f: &dyn Fn(&mut Animation) -> Result<(), String>| {
            let a = file.animations.get_mut(&name).ok_or("No animation yet")?;
            f(a)
        };
        match command {
            C::Scrub(at) => {
                t.time = at;
                t.playing = false;
                t.previewing = true;
            }
            C::PlayPause => {
                let length = t.animation().map_or(0.0, |a| a.length);
                if !t.playing && t.time >= length {
                    t.time = 0.0;
                }
                t.playing = !t.playing && length > 0.0;
                t.previewing = true;
            }
            C::Step(by) => {
                let names: Vec<&String> = t.data.animations.keys().collect();
                if let Some(i) = names.iter().position(|n| **n == t.animation) {
                    let next = (i as i32 + by).rem_euclid(names.len() as i32) as usize;
                    t.animation = names[next].clone();
                    (t.time, t.selected, t.playing) = (0.0, None, false);
                }
            }
            C::Pick(name) => {
                if t.data.animations.contains_key(&name) {
                    t.animation = name;
                    (t.time, t.selected, t.playing) = (0.0, None, false);
                }
            }
            C::New(new) => {
                let new = new.trim().to_string();
                if new.is_empty() {
                    return;
                }
                t.change(&root, |file| {
                    animations::change(file, "set", &new, &Default::default())
                });
                if t.data.animations.contains_key(&new) {
                    t.animation = new;
                    (t.time, t.selected, t.playing) = (0.0, None, false);
                }
            }
            C::Length(text) => match text.trim().parse::<f32>() {
                Ok(length) if length > 0.0 && length.is_finite() => t.change(&root, |file| {
                    on(file, &|a| {
                        a.length = length;
                        Ok(())
                    })
                }),
                _ => t.note = format!("{text:?} is not a length in seconds"),
            },
            C::RepeatAs(text) => t.change(&root, |file| {
                let all = [
                    AnimationRepeat::Once,
                    AnimationRepeat::Loop,
                    AnimationRepeat::PingPong,
                ];
                let repeat = all.into_iter().find(|r| format!("{r:?}") == text);
                let repeat =
                    repeat.ok_or_else(|| format!("{text:?} is not Once, Loop or PingPong"))?;
                on(file, &|a| {
                    a.repeat = repeat;
                    Ok(())
                })
            }),
            C::Repeat => t.change(&root, |file| {
                on(file, &|a| {
                    a.repeat = match a.repeat {
                        AnimationRepeat::Once => AnimationRepeat::Loop,
                        AnimationRepeat::Loop => AnimationRepeat::PingPong,
                        AnimationRepeat::PingPong => AnimationRepeat::Once,
                    };
                    Ok(())
                })
            }),
            C::Select(lane, key) => {
                t.selected = t.key(lane, key);
                if let Some((_, at)) = t.selected {
                    t.time = at;
                    t.playing = false;
                    t.previewing = true;
                }
            }
            C::Deselect => t.selected = None,
            C::Move(lane, key, to) => {
                let Some((id, from)) = t.key(lane, key) else {
                    return;
                };
                t.change(&root, |file| {
                    on(file, &|a| {
                        a.move_key(&id, from, to);
                        Ok(())
                    })
                });
                t.selected = Some((id, to));
                t.time = to;
            }
            C::AddAt(lane, at) => {
                let Some(track) = t.animation().and_then(|a| a.tracks.get(lane)) else {
                    return;
                };
                let (id, Some(data)) = (track.id(), same_as(track, at)) else {
                    return;
                };
                t.change(&root, |file| {
                    on(file, &|a| a.set_key(&id, at, data.clone()))
                });
                t.selected = Some((id, at));
                t.time = at;
            }
            C::Graph(command) => t.graph_command(&root, command),
            C::Remove if t.states => t.remove_picked(&root),
            C::Remove => {
                let Some((id, at)) = t.selected.take() else {
                    return;
                };
                t.change(&root, |file| {
                    on(file, &|a| {
                        a.remove_key(&id, at);
                        Ok(())
                    })
                });
            }
            C::Ease(by) => {
                let (Some((id, at)), Some(ease)) = (t.selected.clone(), t.selected_ease()) else {
                    t.note = "Select a key of a property first".into();
                    return;
                };
                let kind = std::mem::discriminant(&ease);
                let i = EASES
                    .iter()
                    .position(|e| std::mem::discriminant(e) == kind)
                    .unwrap_or(0);
                let next = EASES[(i as i32 + by).rem_euclid(EASES.len() as i32) as usize];
                t.change(&root, |file| {
                    on(file, &|a| {
                        a.set_ease(&id, at, next);
                        Ok(())
                    })
                });
            }
            C::EaseAs(name) => {
                let named = |e: &&KeyEase| match e {
                    KeyEase::Curve(..) => name == "Curve",
                    e => animations::ease_name(**e) == name,
                };
                let (Some((id, at)), Some(&ease)) = (t.selected.clone(), EASES.iter().find(named))
                else {
                    return;
                };
                t.change(&root, |file| {
                    on(file, &|a| {
                        a.set_ease(&id, at, ease);
                        Ok(())
                    })
                });
            }
            C::Curve([x1, y1, x2, y2]) => {
                let Some((id, at)) = t.selected.clone() else {
                    return;
                };
                t.change(&root, |file| {
                    on(file, &|a| {
                        a.set_ease(&id, at, KeyEase::Curve(x1, y1, x2, y2));
                        Ok(())
                    })
                });
            }
            C::AddEvent(text) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                let sound = [".wav", ".ogg", ".mp3"].iter().any(|e| text.ends_with(e));
                let (id, data) = if sound {
                    let data = KeyData::Sound {
                        clip: text,
                        volume: 1.0,
                        pitch: 1.0,
                    };
                    (TrackId::Sound, data)
                } else {
                    let data = KeyData::Call {
                        method: text,
                        args: Vec::new(),
                    };
                    (TrackId::Call { node: ".".into() }, data)
                };
                let at = t.time;
                t.change(&root, |file| {
                    on(file, &|a| a.set_key(&id, at, data.clone()))
                });
                t.selected = Some((id, at));
            }
            C::Undo => t.step_back(&root, false),
            C::Redo => t.step_back(&root, true),
            C::Record => {
                t.recording = !t.recording && t.animation().is_some();
                t.previewing |= t.recording;
                t.playing = false;
            }
        }
    }
}

/// The path of `node` from `root`; `None` when it is not under it.
pub(super) fn path_from(
    tree: &ember_scene::NodeTree,
    root: NodeId,
    node: NodeId,
) -> Option<String> {
    let mut names = Vec::new();
    let mut at = node;
    while at != root {
        names.push(tree.get(at)?.name().to_string());
        at = tree.parent(at)?;
    }
    names.reverse();
    Some(if names.is_empty() {
        ".".into()
    } else {
        names.join("/")
    })
}
