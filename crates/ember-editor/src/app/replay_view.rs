//! Replays in the editor (ADR-161): the time bar under a held game, and
//! Save Replay and Open Replay.

use std::path::PathBuf;
use std::time::Instant;

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_scene::replay::Recording;
use ember_scene::{NodeId, NodeTree};
use ember_servers::RenderingServer;
use ember_ui::prelude::*;
use glam::Vec2;
use serde_json::{Value, json};

use super::style::{self, space};
use super::{EditorApp, MenuBar, add, molecules, node_mut, place, set_visible};
use crate::bridge::Reply;
use crate::play::OutputLine;
use crate::{Document, PlaySession};

const BAR_H: f32 = 40.0;
const LIST: Vec2 = Vec2::new(360.0, 320.0);
/// How long one editor frame replays while seeking.
const SLICE_MS: u128 = 12;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ReplayAction {
    Save,
    OpenList,
    Open(String),
    CloseList,
    PlayFromHere,
}

#[derive(Default)]
pub(super) struct ReplayView {
    /// The whole run being looked through, once the bar moved in it or a
    /// file was opened.
    timeline: Option<Recording>,
    /// The frame to replay up to.
    target: Option<usize>,
    dragging: bool,
    said_differs: bool,
    /// The frames whose prints and errors were shown.
    told: usize,
    /// Said that the recording ended before the game.
    said_ended: bool,
    /// The scene played, as it was: it may not be in its file.
    played: Option<Played>,
    bar: Option<Bar>,
    list: Option<NodeId>,
    pub(super) actions: Vec<(NodeId, ReplayAction)>,
}

struct Played {
    scene: ember_scene::PackedScene,
    path: Option<PathBuf>,
}

#[derive(Clone, Copy)]
struct Bar {
    panel: NodeId,
    now: NodeId,
    progress: NodeId,
    words: NodeId,
    take: NodeId,
    save: NodeId,
}

impl ReplayView {
    pub(super) fn action(&self, button: NodeId) -> Option<ReplayAction> {
        self.actions
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, a)| a.clone())
    }

    /// Play stopped: nothing is being looked through.
    pub(super) fn reset(&mut self) {
        self.timeline = None;
        self.target = None;
        self.dragging = false;
        self.said_differs = false;
        self.told = 0;
        self.said_ended = false;
    }

    /// Play starts on `doc`.
    pub(super) fn starts(&mut self, doc: &Document) {
        self.reset();
        self.played = doc.to_scene().ok().map(|scene| Played {
            scene,
            path: doc.path().map(Into::into),
        });
    }

    /// The file of the scene played, if it has one.
    pub(super) fn played_path(&self) -> Option<&std::path::Path> {
        self.played.as_ref()?.path.as_deref()
    }
}

/// Seconds as a clock shows them: `0:12.4`.
fn clock(seconds: f32) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u32;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

fn seconds(recording: &Recording, frames: usize) -> f32 {
    recording.frames.iter().take(frames).map(|f| f.dt).sum()
}

impl EditorApp {
    /// The time bar (hidden) and the Run menu's entries.
    pub(super) fn add_replay_controls(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        let panel = add(tree, panels.ui_root, style::popup().blocking().hidden());
        let row = add(
            tree,
            panel,
            HBox::new()
                .with_spacing(space::SM)
                .with_padding(Margins::all(space::SM))
                .with_anchors(Anchors::FULL_RECT),
        );
        let now = add(
            tree,
            row,
            Label::new("")
                .with_font(FontRole::Mono)
                .with_color(style::palette().text_strong)
                .with_min_size(Vec2::new(48.0, 0.0)),
        );
        let progress = add(tree, row, molecules::TimeTrack::new().expanding());
        // A fixed width: the bar must not move under the pointer.
        let words = add(
            tree,
            row,
            Label::new("")
                .with_font(FontRole::Mono)
                .with_color(style::palette().text_muted)
                .with_min_size(Vec2::new(48.0, 0.0)),
        );
        let take = add(
            tree,
            row,
            Button::new("Play from here")
                .with_style(ButtonStyle::Accent)
                .with_tooltip("Leave the replay: the game goes on with your own keys."),
        );
        let save = add(
            tree,
            row,
            Button::new("Save replay").with_tooltip("Save this run in the game's replays folder."),
        );
        self.replay.actions.push((take, ReplayAction::PlayFromHere));
        self.replay.actions.push((save, ReplayAction::Save));
        self.replay.bar = Some(Bar {
            panel,
            now,
            progress,
            words,
            take,
            save,
        });
        let Some(bar) = node_mut::<MenuBar>(tree, panels.menu).cloned() else {
            return;
        };
        for (text, action) in [
            ("Save Replay", ReplayAction::Save),
            ("Open Replay…", ReplayAction::OpenList),
        ] {
            if let Some(button) = bar.add_entry(tree, "Run", text, "") {
                self.replay.actions.push((button, action));
            }
        }
    }

    pub(super) fn replay_listing(&self) -> bool {
        self.replay.list.is_some()
    }

    pub(super) fn replay_act(
        &mut self,
        action: ReplayAction,
        tree: &mut NodeTree,
        rendering: &mut dyn RenderingServer,
    ) {
        if let Some(panels) = self.panels
            && let Some(mut bar) = node_mut::<MenuBar>(tree, panels.menu).cloned()
        {
            bar.close(tree);
            if let Some(slot) = node_mut::<MenuBar>(tree, panels.menu) {
                slot.open = bar.open;
            }
        }
        match action {
            ReplayAction::Save => self.save_replay(),
            ReplayAction::OpenList => self.show_replays(tree),
            ReplayAction::CloseList => self.close_replays(tree),
            ReplayAction::Open(name) => {
                self.close_replays(tree);
                if let Err(e) = self.open_replay(&name, rendering) {
                    self.status = e.clone();
                    self.output.push(OutputLine::Error(e));
                }
            }
            ReplayAction::PlayFromHere => {
                self.leave_replay();
                self.paused = false;
                self.status = "Playing — F5 stops".into();
            }
        }
    }

    /// The game goes on from here, no longer following the recording.
    pub(super) fn leave_replay(&mut self) {
        if let Some(play) = &mut self.play {
            play.take_over();
        }
        self.replay.reset();
    }

    fn replays_dir(&self) -> Result<PathBuf, String> {
        let (game, _) = self.project.as_ref().ok_or("replays need a game folder")?;
        Ok(game.join("replays"))
    }

    /// The names of the game's saved replays.
    pub(super) fn replay_files(&self) -> Vec<String> {
        let Ok(dir) = self.replays_dir() else {
            return Vec::new();
        };
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".ereplay"))
            .collect();
        names.sort();
        names
    }

    /// Save the run, under `name` or the next free `replay-N`.
    pub(super) fn save_replay_as(&mut self, name: Option<&str>) -> Result<String, String> {
        let recording = match (&self.replay.timeline, self.play.as_ref()) {
            (Some(all), _) => all.clone(),
            (None, Some(play)) => play.recording(),
            (None, None) => match &self.backstage {
                Some(play) => play.recording(),
                None => return Err("play the game first: there is no run to save".into()),
            },
        };
        let dir = self.replays_dir()?;
        let name = match name {
            Some(n) => file_name(n)?,
            None => (1..)
                .map(|n| format!("replay-{n}.ereplay"))
                .find(|n| !dir.join(n).exists())
                .unwrap_or_default(),
        };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(&name), recording.to_text()).map_err(|e| e.to_string())?;
        Ok(format!("replays/{name}"))
    }

    fn save_replay(&mut self) {
        match self.save_replay_as(None) {
            Ok(path) => {
                let run = self.play.as_ref().or(self.backstage.as_ref());
                let ended = run.and_then(|p| Some((p.recording_stopped()?, p.seconds())));
                self.status = match ended {
                    Some((why, at)) => format!("Saved {path}, up to {}: {why}", clock(at)),
                    None => format!("Saved {path}"),
                };
                self.output.push(OutputLine::Info(self.status.clone()));
            }
            Err(e) => self.status = e,
        }
    }

    /// A Play of `recording`, held at its start.
    fn replay_session(
        &mut self,
        recording: Recording,
        rendering: &mut dyn RenderingServer,
    ) -> Result<PlaySession, String> {
        let debugging = self.debug.begin();
        let unsaved = self
            .scripts
            .iter()
            .filter(|s| s.is_dirty())
            .map(|s| (s.path.clone(), s.text.clone()))
            .collect();
        let scene = recording.header.scene.clone();
        let opened = match (&self.project, &self.replay.played) {
            // Our own run: the scene as it was played.
            (project, Some(played)) => {
                let assets = match project {
                    Some((dir, _)) => Some(AssetServer::new(dir).map_err(|e| e.to_string())?),
                    None => None,
                };
                let doc = Document::of_scene(
                    &played.scene,
                    played.path.as_deref(),
                    self.doc.shared_classes(),
                    assets,
                );
                Some(doc.map_err(|e| e.to_string())?)
            }
            (Some((dir, _)), None) if !scene.is_empty() && dir.join(&scene).is_file() => {
                let assets = AssetServer::new(dir).map_err(|e| e.to_string())?;
                Some(
                    Document::open_with(dir.join(&scene), self.doc.shared_classes(), assets)
                        .map_err(|e| e.to_string())?,
                )
            }
            (Some(_), None) => {
                return Err(format!("the replay's scene, {scene}, is not in this game"));
            }
            (None, None) => None,
        };
        let doc = opened.as_ref().unwrap_or(&self.doc);
        let mut play = PlaySession::start_replay_debugged(
            doc,
            self.action_map.as_ref(),
            rendering,
            recording,
            unsaved,
            Some(debugging.debugger()),
        )
        .map_err(|e| e.to_string())?;
        play.set_mouse_touch(self.mouse_touch);
        play.set_safe_area(self.phone());
        Ok(play)
    }

    /// Open a saved replay: the game holds at its start.
    pub(super) fn open_replay(
        &mut self,
        name: &str,
        rendering: &mut dyn RenderingServer,
    ) -> Result<(), String> {
        let path = self.replays_dir()?.join(file_name(name)?);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
        let recording = Recording::from_text(&text)?;
        if self.play_window.is_some() {
            return Err("stop the game's window first".into());
        }
        if self.running() {
            self.stop("Stopped to open a replay");
        }
        let played = self.replay.played.take();
        let mut play = match self.replay_session(recording.clone(), rendering) {
            Ok(play) => play,
            Err(e) => {
                self.replay.played = played;
                return Err(e);
            }
        };
        let engine = &recording.header.engine;
        self.begin_play_output(name);
        if *engine != env!("CARGO_PKG_VERSION") {
            self.output.push(OutputLine::Warning(format!(
                "{name} was recorded with engine {engine}: it may go another way"
            )));
        }
        self.output.extend(play.take_output());
        self.play = Some(play);
        self.paused = true;
        self.fps = 0.0;
        self.status = format!("{name}: F7 plays it, F8 steps, drag the time bar");
        self.replay.timeline = Some(recording);
        self.outline_stale = true;
        self.inspector_stale = true;
        Ok(())
    }

    /// Move to `frame` of the run, over the next editor frames.
    pub(super) fn seek_replay(&mut self, frame: usize) {
        let Some(play) = &self.play else { return };
        if self.replay.timeline.is_none() {
            self.replay.told = play.recorded_frames();
        }
        let all = self.replay.timeline.get_or_insert_with(|| play.recording());
        self.replay.target = Some(frame.min(all.frames.len()));
        self.paused = true;
    }

    /// Where the run is, and how long it is, in frames.
    pub(super) fn replay_at(&self) -> Option<(usize, usize)> {
        let play = self.play.as_ref()?;
        match &self.replay.timeline {
            Some(all) => Some((
                play.replay_position().map_or(all.frames.len(), |p| p.0),
                all.frames.len(),
            )),
            None => Some((play.recorded_frames(), play.recorded_frames())),
        }
    }

    /// Run toward the frame sought, for a slice of this editor frame.
    pub(super) fn poll_seek(&mut self, rendering: &mut dyn RenderingServer) {
        let at = self.play.as_ref().and_then(|p| p.replay_position());
        let Some(target) = self.replay.target else {
            // What ran by itself was shown as it ran.
            self.replay.told = self.replay.told.max(at.map_or(0, |(at, _)| at));
            return;
        };
        if self.play.is_none() {
            self.replay.reset();
            return;
        }
        let behind = self
            .play
            .as_ref()
            .and_then(|p| p.replay_position())
            .is_none_or(|(at, _)| at > target);
        // Back in time, or still live: start again and run up to there.
        if behind {
            let Some(all) = self.replay.timeline.clone() else {
                return;
            };
            match self.replay_session(all, rendering) {
                Ok(mut play) => {
                    play.take_output();
                    play.take_requests();
                    self.play = Some(play);
                }
                Err(e) => {
                    self.replay.target = None;
                    self.status = e;
                    return;
                }
            }
            self.replay.said_differs = false;
            self.inspector_stale = true;
            self.outline_stale = true;
        }
        let Some(play) = &mut self.play else { return };
        let start = Instant::now();
        play.set_quiet(true);
        while play.replay_position().is_some_and(|(at, _)| at < target) {
            if start.elapsed().as_millis() >= SLICE_MS
                || play.replay_step(rendering, self.doc.classes()).is_none()
            {
                break;
            }
            // What was shown, saved or copied the first time is not again.
            let lines = play.take_output();
            if play
                .replay_position()
                .is_some_and(|(at, _)| at > self.replay.told)
            {
                self.output.extend(lines);
            } else {
                play.take_requests();
            }
        }
        play.set_quiet(false);
        if play.replay_position().is_some_and(|(at, _)| at >= target) {
            self.replay.target = None;
        } else {
            self.pace.poke();
        }
    }

    /// Say once where a replay went another way.
    pub(super) fn poll_replay_differs(&mut self) {
        if !self.replay.said_differs
            && let Some(at) = self.play.as_ref().and_then(|p| p.replay_differs())
        {
            self.replay.said_differs = true;
            self.output.push(OutputLine::Warning(format!(
                "The replay goes another way than recorded from {at:.0} s"
            )));
        }
    }

    /// The mouse is the time bar's, not the game's.
    pub(super) fn on_time_bar(&self, tree: &NodeTree, mouse: Vec2) -> bool {
        self.replay.dragging
            || self.replay.bar.is_some_and(|bar| {
                tree.get_as::<Panel>(bar.panel)
                    .is_some_and(|p| p.base().visible && p.rect().contains(mouse))
            })
    }

    /// The bar's place, what it says, and a drag along it.
    pub(super) fn time_bar(&mut self, tree: &mut NodeTree, input: Option<&ember_input::Input>) {
        let Some(bar) = self.replay.bar else { return };
        let shown = self.play.is_some() && self.paused && !self.play_script;
        set_visible(tree, bar.panel, shown);
        if !shown {
            self.replay.dragging = false;
            return;
        }
        let view: Rect = self.layout.preview();
        let size = Vec2::new((view.w - space::LG * 2.0).min(620.0), BAR_H);
        let at = Vec2::new(
            view.x + (view.w - size.x) * 0.5,
            view.y + view.h - size.y - space::MD,
        );
        place::<Panel>(tree, bar.panel, at, size);
        // What a narrow view has no room for.
        set_visible(tree, bar.save, size.x >= 430.0);
        set_visible(tree, bar.take, size.x >= 320.0);
        set_visible(tree, bar.words, size.x >= 200.0);
        let Some((now, total)) = self.replay_at() else {
            return;
        };
        if !self.replay.said_ended
            && let Some(play) = &self.play
            && let Some(why) = play.recording_stopped()
        {
            self.replay.said_ended = true;
            let at = clock(play.seconds());
            self.output.push(OutputLine::Info(format!(
                "The time bar ends at {at}: {why}, and that is not recorded"
            )));
        }
        if let Some(track) = node_mut::<molecules::TimeTrack>(tree, bar.progress) {
            track.along = self.replay.target.unwrap_or(now) as f32 / total.max(1) as f32;
        }
        let (at_now, all) = self.play.as_ref().map_or((0.0, 0.0), |play| {
            let all = match &self.replay.timeline {
                Some(all) => all.seconds(),
                None => play.seconds(),
            };
            let now = match &self.replay.timeline {
                Some(recording) => seconds(recording, now),
                None => all,
            };
            (now, all)
        });
        for (label, seconds) in [(bar.now, at_now), (bar.words, all)] {
            if let Some(words) = node_mut::<Label>(tree, label) {
                words.text = clock(seconds);
            }
        }
        let replaying = self
            .play
            .as_ref()
            .is_some_and(|p| p.replay_position().is_some());
        if let Some(take) = node_mut::<Button>(tree, bar.take)
            && take.is_disabled() == replaying
        {
            take.set_disabled(!replaying);
        }
        let Some(input) = input else { return };
        let Some(rect) = node_mut::<molecules::TimeTrack>(tree, bar.progress).map(|t| t.rect())
        else {
            return;
        };
        // A taller strip than the bar drawn, to be easy to grab.
        let grab = Rect::new(rect.x, at.y, rect.w, size.y);
        if input.mouse_left_pressed && grab.contains(input.mouse_pos) {
            self.replay.dragging = true;
        }
        if self.replay.dragging {
            if !input.mouse_left_down && !input.mouse_left_pressed {
                self.replay.dragging = false;
            } else if rect.w > 0.0 {
                let part = ((input.mouse_pos.x - rect.x) / rect.w).clamp(0.0, 1.0);
                let frame = (part * total as f32).round() as usize;
                if frame != self.replay.target.unwrap_or(now) {
                    self.seek_replay(frame);
                }
            }
        }
    }

    /// The run, for a client: where it is and how long it is.
    fn replay_report(&self) -> Reply {
        let play = self
            .play
            .as_ref()
            .ok_or("the game is not playing in the editor")?;
        let (frame, frames) = self.replay_at().unwrap_or_default();
        Ok(json!({
            "step": play.steps(),
            "frame": frame,
            "frames": frames,
            "replaying": play.replay_position().is_some(),
            "held": self.paused,
            "differs_at_seconds": play.replay_differs(),
            "not_recording": play.recording_stopped(),
        }))
    }

    /// `save_replay`.
    pub(super) fn bridge_save_replay(&mut self, args: &Value) -> Reply {
        let path = self.save_replay_as(args["name"].as_str())?;
        Ok(json!({ "saved": path }))
    }

    /// `open_replay`: the game holds at the recording's start. Without a
    /// name, the replays there are.
    pub(super) fn bridge_open_replay(
        &mut self,
        args: &Value,
        rendering: &mut dyn RenderingServer,
    ) -> Reply {
        let Some(name) = args["name"].as_str() else {
            return Ok(json!({ "replays": self.replay_files() }));
        };
        self.open_replay(name, rendering)?;
        self.replay_report()
    }

    /// `seek`: the run held at the first frame that reaches `step`.
    pub(super) fn bridge_seek(
        &mut self,
        args: &Value,
        rendering: &mut dyn RenderingServer,
    ) -> Reply {
        let step = args["step"]
            .as_u64()
            .ok_or("`step` is the physics step to go to, from 0")?;
        let Some(play) = &self.play else {
            return Err("no game or replay is running in the editor".into());
        };
        let all = self
            .replay
            .timeline
            .clone()
            .unwrap_or_else(|| play.recording());
        let mut steps = 0;
        let frame = all
            .frames
            .iter()
            .position(|f| {
                let there = steps >= step;
                steps += u64::from(f.steps);
                there
            })
            .unwrap_or(all.frames.len());
        self.seek_replay(frame);
        while self.replay.target.is_some() {
            self.poll_seek(rendering);
        }
        self.poll_replay_differs();
        self.replay_report()
    }

    fn close_replays(&mut self, tree: &mut NodeTree) {
        if let Some(window) = self.replay.list.take() {
            tree.remove(window);
        }
        self.replay
            .actions
            .retain(|(_, a)| !matches!(a, ReplayAction::Open(_) | ReplayAction::CloseList));
    }

    fn show_replays(&mut self, tree: &mut NodeTree) {
        self.close_replays(tree);
        let Some(panels) = self.panels else { return };
        let p = style::palette();
        let window = self.layout.window;
        let size = LIST.min(window - Vec2::splat(space::XXL * 2.0));
        let scrim = add(tree, panels.ui_root, Panel::scrim(p.overlay));
        place::<Panel>(tree, scrim, Vec2::ZERO, window);
        set_visible(tree, scrim, true);
        let card = add(
            tree,
            scrim,
            Panel::new()
                .with_background(p.card)
                .with_corner_radius(12.0)
                .floating(),
        );
        place::<Panel>(tree, card, (window - size) * 0.5, size);
        let column = add(
            tree,
            card,
            VBox::new()
                .with_spacing(space::SM)
                .with_padding(space::xy(space::LG, space::LG))
                .with_anchors(Anchors::FULL_RECT),
        );
        add(tree, column, super::dialog::title_label("Open Replay"));
        let scroll = add(tree, column, ScrollContainer::new().expanding());
        let list = add(tree, scroll, VBox::new().with_spacing(space::XXS));
        let files = self.replay_files();
        if files.is_empty() {
            add(tree, list, Label::new("No replays yet: Run > Save Replay."));
        }
        for name in files {
            let b = add(tree, list, Button::new(name.clone()).flat());
            self.replay.actions.push((b, ReplayAction::Open(name)));
        }
        let close = add(tree, column, Button::new("Close"));
        self.replay.actions.push((close, ReplayAction::CloseList));
        self.replay.list = Some(scrim);
    }

    pub(super) fn dismiss_replays(&mut self, tree: &mut NodeTree) {
        self.close_replays(tree);
    }
}

/// `name` as a file in `replays/`: no folders, ending in `.ereplay`.
fn file_name(name: &str) -> Result<String, String> {
    let name = name.strip_prefix("replays/").unwrap_or(name);
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return Err(format!("{name:?} is not a replay's name"));
    }
    Ok(if name.ends_with(".ereplay") {
        name.to_string()
    } else {
        format!("{name}.ereplay")
    })
}
