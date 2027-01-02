//! The Sound tab's state and what its commands do. A change goes to
//! `sound.emix` at once ([`crate::sounds`]) and to a running game; Undo
//! keeps the file's texts, so a change written by a script or an AI tool
//! can be taken back the same way. Mute, solo and quiet are the editor's
//! own: nothing of them is written.

use super::sound_view::{Detail, EffectKind, Knob, SoundCommand, SoundShow, Strip};
use super::{BottomTab, EditorApp};
use crate::listening::Listening;
use crate::sounds;
use ember_scene::sound_mix::{MixDucking, MixEffect, MixFile, MixGroup};
use ember_servers::{AudioServer, Mix, PlayOptions, SoundGroup};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

/// Seconds between two looks at the file, for changes made elsewhere.
const LOOK: f32 = 0.25;

#[derive(Default)]
pub struct Sound {
    pub data: MixFile,
    /// The file's text as last read; `None` while there is no file.
    seen: Option<String>,
    read: bool,
    /// The file is there and does not read: nothing is written over it.
    broken: bool,
    /// The last press was in the tab: undo is the mix's.
    pub(super) focused: bool,
    pub undo: Vec<Option<String>>,
    pub redo: Vec<Option<String>>,
    /// The group whose detail is shown.
    pub selected: String,
    pub muted: BTreeSet<String>,
    pub solo: Option<String>,
    pub quiet: bool,
    pub note: String,
    since: f32,
    /// The mix has changed and the running game has not heard it.
    changed: bool,
    /// What the play button plays on, and the sound it plays.
    pub preview: Option<Listening>,
    pub names: Vec<String>,
    /// `""` and the names, for the inspector's list.
    pub listed: &'static [&'static str],
}

impl Sound {
    /// Read the file again if it is another's text now; what it was goes
    /// on the undo stack.
    fn look(&mut self, root: &Path) {
        self.since = 0.0;
        let text = match sounds::text(root) {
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
        let read = text.as_deref().map(MixFile::from_ron);
        self.broken = matches!(read, Some(Err(_)));
        match read {
            Some(Ok(data)) => {
                self.data = data;
                self.note.clear();
            }
            Some(Err(e)) => self.note = format!("sound.emix: {e}"),
            None => self.data = MixFile::default(),
        }
        self.seen = text;
        self.changed = true;
        match self.data.to_mix() {
            Ok(mix) => {
                self.names = in_order(&mix).iter().map(|g| g.name.clone()).collect();
                self.listed = interned(&self.names);
            }
            Err(e) => self.note = e,
        }
        if !self.names.contains(&self.selected) {
            self.selected = self.names.first().cloned().unwrap_or_default();
        }
    }

    /// Change the file and write it. A wrong mix is not written.
    fn change(&mut self, root: &Path, with: impl FnOnce(&mut MixFile)) {
        self.look(root);
        if self.broken {
            self.note = "sound.emix: mend the file first, it cannot be read".into();
            return;
        }
        let mut data = self.data.clone();
        with(&mut data);
        if data == self.data {
            return;
        }
        match sounds::save(root, &data) {
            Ok(()) => {
                self.look(root);
                self.note.clear();
            }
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
        if let Err(e) = sounds::write_text(root, text.as_deref()) {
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
    }
}

/// `""` and `names`, kept for good: a list of the inspector's must be.
/// Each different list is kept once.
fn interned(names: &[String]) -> &'static [&'static str] {
    static KEPT: Mutex<Vec<&'static [&'static str]>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let same = |list: &&[&str]| {
        list.iter()
            .skip(1)
            .copied()
            .eq(names.iter().map(String::as_str))
    };
    if let Some(list) = kept.iter().find(|l| same(l)) {
        return list;
    }
    let leaked = names
        .iter()
        .map(|n| &*Box::leak(n.clone().into_boxed_str()));
    let list: &'static [&'static str] = Box::leak(
        std::iter::once("")
            .chain(leaked)
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    kept.push(list);
    list
}

/// The groups as they are shown: the built-in ones first, whether the
/// file names them yet or not, so that none moves at its first change.
fn in_order(mix: &Mix) -> Vec<&SoundGroup> {
    let mut groups: Vec<&SoundGroup> = mix.groups().iter().collect();
    let built_in = ["music", "effects", "voice"];
    groups.sort_by_key(|g| built_in.iter().position(|b| *b == g.name).unwrap_or(3));
    groups
}

/// `group` of the file, made if the file does not name it yet.
fn group<'a>(file: &'a mut MixFile, name: &str) -> &'a mut MixGroup {
    file.groups.entry(name.to_string()).or_default()
}

fn kind_of(effect: &MixEffect) -> EffectKind {
    match effect {
        MixEffect::Echo { .. } => EffectKind::Echo,
        MixEffect::LowPass { .. } => EffectKind::LowPass,
        MixEffect::HighPass { .. } => EffectKind::HighPass,
    }
}

fn set(file: &mut MixFile, name: &str, knob: Knob, value: f32) {
    match knob {
        Knob::Volume => group(file, name).volume = value,
        Knob::DuckTo | Knob::DuckRelease => {
            if let Some(rule) = file.ducking.iter_mut().find(|r| r.lower == name) {
                if knob == Knob::DuckTo {
                    rule.to = value;
                } else {
                    rule.release = value;
                }
            }
        }
        _ => {
            for effect in &mut group(file, name).effects {
                match (effect, knob) {
                    (MixEffect::Echo { seconds, .. }, Knob::EchoTime) => *seconds = value,
                    (MixEffect::Echo { feedback, .. }, Knob::EchoFeedback) => *feedback = value,
                    (MixEffect::Echo { mix, .. }, Knob::EchoMix) => *mix = value,
                    (MixEffect::LowPass { hertz }, Knob::LowPass)
                    | (MixEffect::HighPass { hertz }, Knob::HighPass) => *hertz = value,
                    _ => {}
                }
            }
        }
    }
}

fn toggle(file: &mut MixFile, name: &str, kind: EffectKind) {
    let effects = &mut group(file, name).effects;
    let had = effects.len();
    effects.retain(|e| kind_of(e) != kind);
    if effects.len() == had {
        effects.push(match kind {
            EffectKind::Echo => MixEffect::Echo {
                seconds: 0.25,
                feedback: 0.4,
                mix: 0.35,
            },
            EffectKind::LowPass => MixEffect::LowPass { hertz: 1_200.0 },
            EffectKind::HighPass => MixEffect::HighPass { hertz: 300.0 },
        });
    }
}

/// Make `name` duck under the group before or after the one it does:
/// nothing, then each other group.
fn duck_under(file: &mut MixFile, names: &[String], name: &str, step: i32) {
    let mut choices = vec![""];
    // Not itself, nor a group that plays through it.
    let within = |n: &str| {
        let mut at = Some(n);
        for _ in 0..=file.groups.len() {
            match at {
                Some(n) if n == name => return true,
                Some(n) => at = file.groups.get(n).map(|g| g.parent.as_str()),
                None => break,
            }
        }
        false
    };
    choices.extend(names.iter().map(String::as_str).filter(|n| !within(n)));
    let at = file.ducking.iter().position(|r| r.lower == name);
    let now = at.map_or("", |i| file.ducking[i].under.as_str());
    let i = choices.iter().position(|c| *c == now).unwrap_or(0) as i32;
    let next = choices[(i + step).rem_euclid(choices.len() as i32) as usize].to_string();
    match (at, next.is_empty()) {
        (Some(i), true) => {
            file.ducking.remove(i);
        }
        (Some(i), false) => file.ducking[i].under = next,
        (None, false) => file.ducking.push(MixDucking::new(name, next)),
        (None, true) => {}
    }
}

impl EditorApp {
    pub(super) fn sound_shown(&self) -> bool {
        self.layout.docks.bottom_on(BottomTab::Sound)
    }

    /// Each frame: follow the file, and tell a running game what the tab
    /// holds.
    pub(super) fn sound_frame(&mut self, dt: f32) {
        let Some(root) = self.files_root() else {
            return;
        };
        let s = &mut self.sound;
        s.since += dt;
        if !s.read || s.since >= LOOK {
            let before = s.listed;
            s.look(&root);
            self.inspector_stale |= before != s.listed;
        }
        let changed = std::mem::take(&mut s.changed);
        let mix = changed.then(|| s.data.to_mix().ok()).flatten();
        if let (Some(preview), Some(mix)) = (s.preview.as_mut(), mix.as_ref()) {
            preview.set_mix(mix);
        }
        if let Some(preview) = s.preview.as_mut() {
            preview.flush();
        }
        if let Some(play) = self.play.as_mut().or(self.backstage.as_mut()) {
            let game = play.hearing();
            if let Some(mix) = &mix {
                game.set_mix(mix);
            }
            game.hold(&self.sound.muted, self.sound.solo.as_deref());
        }
    }

    pub(super) fn sound_command(&mut self, command: SoundCommand) {
        use SoundCommand as S;
        let Some(root) = self.files_root() else {
            return;
        };
        let s = &mut self.sound;
        match command {
            S::Select(name) => s.selected = name,
            S::Mute(name) => {
                if !s.muted.remove(&name) {
                    s.muted.insert(name);
                }
            }
            S::Solo(name) => s.solo = (s.solo.as_ref() != Some(&name)).then_some(name),
            S::Quiet => s.quiet = !s.quiet,
            S::Set(name, knob, value) => {
                s.selected.clone_from(&name);
                s.change(&root, |f| set(f, &name, knob, value));
            }
            S::Toggle(name, kind) => s.change(&root, |f| toggle(f, &name, kind)),
            S::DuckUnder(name, step) => {
                let names = s.names.clone();
                s.change(&root, |f| duck_under(f, &names, &name, step));
            }
            S::StopDucking(name) => {
                s.change(&root, |f| f.ducking.retain(|r| r.lower != name));
            }
            S::NewGroup(name) => {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    s.change(&root, |f| {
                        group(f, &name);
                    });
                    s.selected = name;
                }
            }
            S::Audition(name) => self.audition(&root, &name),
            S::Undo => s.step_back(&root, false),
            S::Redo => s.step_back(&root, true),
        }
    }

    /// A sound of `group` to try: one the file puts there, or one a
    /// player of the scene plays in it.
    fn clip_of(&self, group: &str) -> Option<String> {
        let mix = self.sound.data.to_mix().ok()?;
        if let Some((path, _)) = self.sound.data.clips.iter().find(|(_, g)| *g == group) {
            return Some(path.clone());
        }
        let tree = self.doc.tree();
        self.doc.node_ids().iter().find_map(|&id| {
            let node = tree.get(id)?;
            let text = |name: &str| match node.get_property(name) {
                Some(ember_core::Variant::String(s)) => Some(s),
                _ => None,
            };
            let path = text("stream").filter(|p| !p.is_empty())?;
            let asked = text("volume_group").filter(|g| !g.is_empty());
            let music = node.as_any().is::<ember_scene::MusicPlayer>();
            let plays = mix.group_of(asked.as_deref(), Some(&path), music);
            (plays == group).then_some(path)
        })
    }

    fn audition(&mut self, root: &Path, group: &str) {
        let Some(path) = self.clip_of(group) else {
            self.sound.note = format!("No sound of `{group}` in this scene or sound.emix");
            return;
        };
        let bytes = match std::fs::read(root.join(&path)) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.sound.note = format!("{path}: {e}");
                return;
            }
        };
        let s = &mut self.sound;
        let preview = s.preview.get_or_insert_with(crate::backend::play_audio);
        preview.stop_all();
        if let Ok(mix) = s.data.to_mix() {
            preview.set_mix(&mix);
        }
        match preview.load_clip(&bytes) {
            Ok(clip) => {
                let options = PlayOptions::new().group(group).path(&path);
                preview.play_with(clip, &options);
                preview.destroy_clip(clip);
                s.note = format!("Playing {path}");
            }
            Err(e) => s.note = format!("{path}: {e}"),
        }
    }

    pub(super) fn sound_show(&mut self) -> SoundShow {
        let mut playing: Vec<(String, f32, String)> = Vec::new();
        if let Some(play) = self.play.as_mut().or(self.backstage.as_mut()) {
            for h in play.hearing().heard().iter().filter(|h| h.end.is_none()) {
                let name = Path::new(&h.file)
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                playing.push((h.group.clone(), h.level, name));
            }
        }
        let tries: Vec<bool> = self
            .sound
            .names
            .iter()
            .map(|n| self.clip_of(n).is_some())
            .collect();
        let s = &self.sound;
        let mix = s.data.to_mix().unwrap_or_default();
        let strips = in_order(&mix)
            .into_iter()
            .zip(tries)
            .map(|(g, tries)| {
                let mut depth = 0;
                let mut at = g.parent.as_deref();
                while let Some(parent) = at {
                    depth += 1;
                    at = mix.group(parent).and_then(|p| p.parent.as_deref());
                }
                let mine = playing.iter().filter(|p| p.0 == g.name);
                let mut sounding: Vec<&str> = mine.clone().map(|p| p.2.as_str()).collect();
                sounding.sort_unstable();
                sounding.dedup();
                Strip {
                    name: g.name.clone(),
                    depth,
                    volume: g.volume,
                    muted: s.muted.contains(&g.name),
                    solo: s.solo.as_ref() == Some(&g.name),
                    level: mine.map(|p| p.1).fold(0.0, f32::max),
                    sounding: sounding.join(", "),
                    tries,
                }
            })
            .collect();
        let held = s.data.groups.get(&s.selected);
        let effects = held.map(|g| g.effects.as_slice()).unwrap_or_default();
        let detail = Detail {
            name: s.selected.clone(),
            volume: held.map_or(1.0, |g| g.volume),
            echo: effects.iter().find_map(|e| match *e {
                MixEffect::Echo {
                    seconds,
                    feedback,
                    mix,
                } => Some([seconds, feedback, mix]),
                _ => None,
            }),
            low_pass: effects.iter().find_map(|e| match *e {
                MixEffect::LowPass { hertz } => Some(hertz),
                _ => None,
            }),
            high_pass: effects.iter().find_map(|e| match *e {
                MixEffect::HighPass { hertz } => Some(hertz),
                _ => None,
            }),
            duck: s
                .data
                .ducking
                .iter()
                .find(|r| r.lower == s.selected)
                .map(|r| (r.under.clone(), r.to, r.release)),
        };
        SoundShow {
            strips,
            detail,
            quiet: s.quiet,
            note: s.note.clone(),
        }
    }
}
