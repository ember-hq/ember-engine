//! Playing the game a known number of steps (ADR-159): the held game's
//! steps, the frames an AI asks for through the bridge, and the game's
//! tests run from the Run menu or for `test_game`.
//!
//! A step is one fixed step, so the same input from the same start does
//! the same thing.

use super::{EditorApp, MenuBar, OutputLine, node_mut};
use crate::bridge::{Call, Reply};
use crate::pictures::{Hands, InputScript};
use ember_core::main_loop::FIXED_DT;
use ember_input::Input;
use ember_scene::{NodeId, NodeTree};
use ember_servers::RenderingServer;
use ember_ui::prelude::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

/// The most frames one call may ask for: ten seconds.
const FRAMES_MAX: u64 = 600;

/// How long a fast drive plays before the editor draws again.
const FAST_SLICE_MS: u128 = 12;

/// The Run menu's entries this module adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlayEntry {
    StepTen,
    RunTests,
}

#[derive(Default)]
pub(super) struct PlayControl {
    /// Steps still to run while held (Step Ten Frames).
    pub(super) steps: u32,
    /// What a client holds down, and the frames its last call ran.
    hands: Hands,
    used: u32,
    drive: Option<Drive>,
    tests: Option<Mutex<Receiver<Result<Value, String>>>>,
    entries: Vec<(NodeId, PlayEntry)>,
}

/// Frames a client asked for.
struct Drive {
    who: String,
    total: u32,
    done: u32,
    fast: bool,
    /// Game time owed at game speed.
    owed: f32,
    printed: Vec<String>,
    errors: Vec<String>,
    reply: Sender<Reply>,
}

impl PlayControl {
    pub(super) fn driving(&self) -> bool {
        self.drive.is_some()
    }

    /// Forget what a client holds: a new Play.
    pub(super) fn reset(&mut self) {
        self.hands = Hands::default();
        self.used = 0;
        self.steps = 0;
    }

    /// Keep what the game said during a client's frames.
    pub(super) fn collect(&mut self, lines: &[OutputLine]) {
        let Some(drive) = &mut self.drive else { return };
        for line in lines {
            match line {
                OutputLine::Error(_) => drive.errors.push(line.text().to_string()),
                _ => drive.printed.push(line.text().to_string()),
            }
        }
    }

    pub(super) fn entry(&self, button: NodeId) -> Option<PlayEntry> {
        self.entries
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, e)| *e)
    }
}

/// Run `exe test <game> --json` and give its report. Its own process, so a
/// test cannot touch the editor or its Play.
pub fn run_tests(
    exe: &Path,
    game: &Path,
    filter: Option<&str>,
    frames: Option<u64>,
) -> Result<Value, String> {
    let mut command = std::process::Command::new(exe);
    command.arg("test").arg(game).arg("--json");
    if let Some(filter) = filter {
        command.arg(format!("--filter={filter}"));
    }
    if let Some(frames) = frames {
        command.arg(format!("--frames={frames}"));
    }
    let out = command
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{}: could not start: {e}", exe.display()))?;
    serde_json::from_slice(&out.stdout).map_err(|_| {
        let said = String::from_utf8_lossy(&out.stderr);
        match said.trim() {
            "" => "the tests gave no report".into(),
            said => said.to_string(),
        }
    })
}

impl EditorApp {
    /// Add Step Ten Frames and Run Tests to the Run menu.
    pub(super) fn add_play_entries(&mut self, tree: &mut NodeTree) {
        let Some(panels) = self.panels else { return };
        let Some(bar) = node_mut::<MenuBar>(tree, panels.menu).cloned() else {
            return;
        };
        let entries = [
            ("Step Ten Frames", "Shift+F8", PlayEntry::StepTen),
            ("Run Tests", "", PlayEntry::RunTests),
        ];
        for (text, hint, entry) in entries {
            if let Some(button) = bar.add_entry(tree, "Run", text, hint) {
                self.control.entries.push((button, entry));
            }
        }
    }

    pub(super) fn play_entry(&mut self, entry: PlayEntry, tree: &mut NodeTree) {
        if let Some(panels) = self.panels
            && let Some(mut bar) = node_mut::<MenuBar>(tree, panels.menu).cloned()
        {
            bar.close(tree);
            if let Some(slot) = node_mut::<MenuBar>(tree, panels.menu) {
                slot.open = bar.open;
            }
        }
        match entry {
            PlayEntry::StepTen => {
                if self.paused {
                    self.control.steps = 10;
                }
            }
            PlayEntry::RunTests => self.start_tests(),
        }
    }

    /// Enable the entries for what is going on, and take a finished test
    /// run's report.
    pub(super) fn poll_play_control(&mut self, tree: &mut NodeTree) {
        let held = self.paused && self.play.is_some();
        let idle = self.project.is_some() && self.control.tests.is_none();
        for &(button, entry) in &self.control.entries {
            let enabled = match entry {
                PlayEntry::StepTen => held,
                PlayEntry::RunTests => idle,
            };
            if let Some(b) = node_mut::<Button>(tree, button)
                && b.is_disabled() == enabled
            {
                b.set_disabled(!enabled);
            }
        }
        // The user left the game's picture: the frames cannot run.
        if self.control.driving() {
            if self.debug.paused() {
                self.finish_drive(Some("stopped at a breakpoint: see debug_state"));
            } else if self.play.is_none() {
                self.finish_drive(Some("the user left the running game"));
            }
            self.pace.poke();
        }
        if let Some(wait) = &self.control.tests {
            self.pace.poke();
            let result = wait.lock().ok().and_then(|w| w.try_recv().ok());
            if let Some(result) = result {
                self.control.tests = None;
                self.report_tests(result);
            }
        }
    }

    fn start_tests(&mut self) {
        if self.control.tests.is_some() {
            return;
        }
        let Some((game, _)) = self.project.clone() else {
            self.status = "Run Tests needs a game folder".into();
            return;
        };
        let exe: PathBuf = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(e) => {
                self.status = format!("The editor cannot find itself: {e}");
                return;
            }
        };
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(run_tests(&exe, &game, None, None));
        });
        self.control.tests = Some(Mutex::new(receive));
        self.status = "Running the tests (the saved files)".into();
    }

    fn report_tests(&mut self, result: Result<Value, String>) {
        let report = match result {
            Ok(report) => report,
            Err(e) => {
                self.status = format!("The tests did not run: {e}");
                self.output.push(OutputLine::Error(e));
                return;
            }
        };
        for test in report["tests"].as_array().into_iter().flatten() {
            let path = test["path"].as_str().unwrap_or("?");
            let name = match test["name"].as_str() {
                Some(name) => format!("{path} › {name}"),
                None => path.to_string(),
            };
            self.output.push(match test["error"].as_str() {
                None => OutputLine::Print(format!("ok   {name}")),
                // The place comes first, so a click opens it.
                Some(error) => OutputLine::Error(format!("{error}  ({name})")),
            });
        }
        let summary = if report["passed"] == 0 && report["failed"] == 0 {
            "no tests found (*.test.luau, *.test.escene)".to_string()
        } else {
            format!("{} passed, {} failed", report["passed"], report["failed"])
        };
        self.status = format!("Tests: {summary}");
        self.output
            .push(OutputLine::Info(format!("Tests: {summary}")));
    }

    /// `pause_game`.
    pub(super) fn bridge_pause(&mut self, args: &Value, who: &str) -> Reply {
        if self.play.is_none() && self.backstage.is_none() {
            return Err("the game is not playing in the editor: call play_game first".into());
        }
        let paused = args["paused"].as_bool().unwrap_or(true);
        self.finish_drive(Some("pause_game was called"));
        self.paused = paused;
        self.status = if paused {
            format!("{who} holds the game: F7 goes on, F8 steps one frame")
        } else {
            format!("{who} let the game go on — F5 stops")
        };
        Ok(self.bridge_status())
    }

    /// `play_frames`: `None` when the reply comes later, after the frames.
    pub(super) fn bridge_frames(&mut self, call: &Call) -> Option<Reply> {
        match self.start_drive(call) {
            Ok(()) => None,
            Err(e) => Some(Err(e)),
        }
    }

    fn start_drive(&mut self, call: &Call) -> Result<(), String> {
        if self.control.driving() {
            return Err("frames are already playing: wait for them".into());
        }
        let args = &call.args;
        let total = match args["frames"].as_u64() {
            Some(n) if (1..=FRAMES_MAX).contains(&n) => n as u32,
            _ => return Err(format!("`frames` is a number from 1 to {FRAMES_MAX}")),
        };
        if self.debug.paused() {
            return Err("the game is stopped in a script: debug_step goes on".into());
        }
        if self.play.is_none() {
            return Err(if self.backstage.is_some() {
                "the user is on the Scene tab: the game's picture is not in front".into()
            } else {
                "the game is not playing in the editor: call play_game first".to_string()
            });
        }
        // The AI's input takes the game over from a replay.
        self.leave_replay();
        let Some(play) = &self.play else {
            return Err("the game is not playing in the editor".into());
        };
        let text = args["input"].as_str().unwrap_or("");
        let script = InputScript::parse(text)?;
        let more = Hands::new(&script, play.action_map())?;
        self.control.hands.restart(self.control.used);
        self.control.hands.add_at(0, more);
        self.control.used = 0;
        self.control.drive = Some(Drive {
            who: call.client.clone(),
            total,
            done: 0,
            fast: args["fast"].as_bool().unwrap_or(false),
            owed: 0.0,
            printed: Vec::new(),
            errors: Vec::new(),
            reply: call.reply.clone(),
        });
        self.paused = true;
        self.control.steps = 0;
        let sent: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let with = if sent.is_empty() {
            String::new()
        } else {
            format!(": {}", sent.join(" / "))
        };
        self.output.push(OutputLine::Info(format!(
            "Bridge · {}: Play {total} frames{with}",
            call.client
        )));
        Ok(())
    }

    /// One editor frame of a client's frames.
    pub(super) fn drive_play(&mut self, dt: f32, rendering: &mut dyn RenderingServer) {
        let Some(drive) = &mut self.control.drive else {
            return;
        };
        let fast = drive.fast;
        drive.owed += dt.clamp(0.0, 0.1);
        let start = Instant::now();
        loop {
            let Some(drive) = &mut self.control.drive else {
                return;
            };
            // A breakpoint or the user's leaving took the game away: the
            // caller is told why where the buttons are kept.
            if drive.done >= drive.total || self.play.is_none() {
                break;
            }
            if fast {
                if start.elapsed().as_millis() >= FAST_SLICE_MS {
                    break;
                }
            } else if drive.owed < FIXED_DT {
                break;
            } else {
                drive.owed -= FIXED_DT;
            }
            drive.done += 1;
            let frame = drive.done;
            self.control.used = drive.done;
            let input: Input = self.control.hands.input(frame);
            // May stop the game, which ends the drive.
            self.step_play(FIXED_DT, Some(input), rendering);
        }
        if let Some(drive) = &self.control.drive {
            self.status = format!("{} is playing: {}/{}", drive.who, drive.done, drive.total);
            if drive.done >= drive.total {
                self.finish_drive(None);
            }
        }
    }

    /// Answer a client's frames, all run or cut short.
    pub(super) fn finish_drive(&mut self, interrupted: Option<&str>) {
        let Some(drive) = self.control.drive.take() else {
            return;
        };
        let step = self
            .play
            .as_ref()
            .or(self.backstage.as_ref())
            .map(|p| p.steps());
        let _ = drive.reply.send(Ok(json!({
            "ran": drive.done,
            "step": step,
            "held": step.is_some() && self.paused,
            "interrupted": interrupted,
            "printed": drive.printed,
            "errors": drive.errors,
        })));
        self.status = match interrupted {
            Some(why) => format!("{} stopped playing: {why}", drive.who),
            None => format!(
                "{} played {} frames: the game holds, F7 goes on",
                drive.who, drive.done
            ),
        };
    }
}
