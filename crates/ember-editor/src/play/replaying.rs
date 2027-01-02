//! Replaying a recording in a [`PlaySession`] (ADR-161).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ember_core::ClassDB;
use ember_input::ActionMap;
use ember_scene::replay::{Given, InputState, Recording, fingerprint};
use ember_servers::{Canvas, RenderingServer};

use super::{PlaySession, PlayStep};
use crate::{Document, EditorError};

/// Where a replaying session is.
pub(super) struct Replaying {
    recording: Recording,
    next: usize,
    seconds: f32,
    /// The input the last frame with a new one had.
    last: Option<InputState>,
    canvas: (f32, f32, f32, f32),
    /// Time given and not replayed yet.
    owed: f32,
    /// When the nodes were first somewhere else than recorded.
    differs: Option<f32>,
}

/// The copy of a recording's saves: removed with the session.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    pub(crate) fn holding(recording: &Recording) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ember-replay-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let store = ember_assets::storage::Storage::in_dir("replay", &dir);
        for (key, value) in &recording.header.saves {
            if let Some(value) = value {
                store.set(key, value);
            }
        }
        Ok(Self(dir))
    }
}

impl PlaySession {
    /// A Play that runs `recording`, a frame at each
    /// [`replay_step`](Self::replay_step). `doc` is the recording's first
    /// scene. It reads and writes a copy of the recorded saves.
    pub fn start_replay(
        doc: &Document,
        action_map: Option<&ActionMap>,
        rendering: &mut dyn RenderingServer,
        recording: Recording,
        unsaved: HashMap<String, String>,
    ) -> Result<Self, EditorError> {
        Self::start_replay_debugged(doc, action_map, rendering, recording, unsaved, None)
    }

    /// [`start_replay`](Self::start_replay), stopping at `debugger`'s
    /// breakpoints as the run plays.
    pub(crate) fn start_replay_debugged(
        doc: &Document,
        action_map: Option<&ActionMap>,
        rendering: &mut dyn RenderingServer,
        recording: Recording,
        unsaved: HashMap<String, String>,
        debugger: Option<&ember_script::debug::Debugger>,
    ) -> Result<Self, EditorError> {
        let scratch = Scratch::holding(&recording).map_err(|e| EditorError::Io(e.to_string()))?;
        let first = recording.frames.first().and_then(|f| f.canvas);
        let canvas = first.unwrap_or_else(|| {
            let v = rendering.viewport();
            (v.x, v.y, v.w, v.h)
        });
        let mut play = Self::start_seeded(
            doc,
            action_map,
            unsaved,
            recording.header.seed,
            Some(scratch),
            debugger,
        )?;
        // `ready` first, as in a run: `start_seeded` leaves it to us.
        play.ready_or_err(&mut Canvas::new(rendering, rect(canvas)), doc.classes())?;
        play.replaying = Some(Replaying {
            recording,
            next: 0,
            seconds: 0.0,
            last: None,
            canvas,
            owed: 0.0,
            differs: None,
        });
        Ok(play)
    }

    /// Run the recording's next frame; `None` at its end.
    pub fn replay_step(
        &mut self,
        rendering: &mut dyn RenderingServer,
        classes: &ClassDB,
    ) -> Option<PlayStep> {
        let replay = self.replaying.as_mut()?;
        let frame = replay.recording.frames.get(replay.next)?.clone();
        replay.next += 1;
        replay.seconds += frame.dt;
        replay.canvas = frame.canvas.unwrap_or(replay.canvas);
        let canvas = rect(replay.canvas);
        let input = match frame.input {
            Given::Nothing => None,
            Given::Same => replay.last.clone(),
            Given::New(state) => {
                replay.last = Some((*state).clone());
                Some(*state)
            }
        };
        if let Some(input) = input {
            self.apply_input(input.to_input());
        }
        let mut rendering = Canvas::new(rendering, canvas);
        let step = self.run_frame(frame.dt, Some(frame.steps), &mut rendering, classes);
        if let Some(mark) = frame.mark
            && mark != fingerprint(&self.tree)
            && let Some(replay) = self.replaying.as_mut()
        {
            replay.differs.get_or_insert(replay.seconds);
        }
        Some(step)
    }

    /// The recorded frames due after `dt` more seconds: a replay goes
    /// at the speed it was played.
    pub(super) fn replay_for(
        &mut self,
        dt: f32,
        rendering: &mut dyn RenderingServer,
        classes: &ClassDB,
    ) -> PlayStep {
        if let Some(replay) = &mut self.replaying {
            replay.owed += dt.clamp(0.0, 0.1);
        }
        while let Some(replay) = &mut self.replaying {
            let next = replay.recording.frames.get(replay.next).map(|f| f.dt);
            let Some(next) = next.filter(|&next| next <= replay.owed + 1e-4) else {
                break;
            };
            replay.owed -= next;
            match self.replay_step(rendering, classes) {
                Some(PlayStep::Running) => {}
                Some(step) => return step,
                None => break,
            }
        }
        PlayStep::Running
    }

    /// Seconds of the run so far.
    pub fn seconds(&self) -> f32 {
        self.recorder.seconds()
    }

    /// No sound while frames run faster than they were played.
    pub(crate) fn set_quiet(&mut self, quiet: bool) {
        use ember_servers::AudioServer;
        let audio = &mut self.backends.audio;
        if quiet {
            self.volume = Some(audio.master_volume());
            audio.set_master_volume(0.0);
        } else if let Some(volume) = self.volume.take() {
            audio.stop_all();
            audio.set_master_volume(volume);
        }
    }

    /// The frame a replay is at, and how many it holds.
    pub fn replay_position(&self) -> Option<(usize, usize)> {
        self.replaying
            .as_ref()
            .map(|r| (r.next, r.recording.frames.len()))
    }

    /// The second the replay first went another way than recorded.
    pub fn replay_differs(&self) -> Option<f32> {
        self.replaying.as_ref().and_then(|r| r.differs)
    }

    /// Stop following the recording: the next frames take new input. What
    /// was replayed stays recorded, so it can be saved with what follows.
    pub fn take_over(&mut self) {
        self.replaying = None;
        self.accumulator = 0.0;
    }

    /// The run so far.
    pub fn recording(&self) -> Recording {
        self.recorder.recording()
    }

    /// Why nothing more is recorded, if so.
    pub fn recording_stopped(&self) -> Option<&'static str> {
        self.recorder.stopped()
    }

    /// Frames run so far.
    pub fn recorded_frames(&self) -> usize {
        self.recorder.len()
    }
}

fn rect((x, y, w, h): (f32, f32, f32, f32)) -> ember_core::math::Rect {
    ember_core::math::Rect::new(x, y, w, h)
}
