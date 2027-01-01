//! A recording of a run (ADR-161): the input of each frame, the random
//! seed and the saves the game read, as a `.ereplay` text file. Replaying
//! runs the game again on them; once a second a fingerprint of where the
//! nodes are says whether it still goes the same way.
//!
//! Typed and pasted text, and dropped files, are not recorded.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ember_core::math::Rect;
use ember_input::{AppState, GamepadButton, Input, Key, TouchPhase, TouchPoint};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::NodeTree;

/// The format this build writes.
const FORMAT: u32 = 1;
/// The longest a recording grows: an hour at 60 frames a second.
pub const MAX_FRAMES: usize = 216_000;
/// Physics steps between two fingerprints: one second.
const MARK_EVERY: u64 = 60;

/// The value each save key had when the game first touched it (`None`:
/// there was none). A replay starts from these.
pub type SaveLog = Arc<Mutex<BTreeMap<String, Option<String>>>>;

/// Keep `key`'s value from before the game first touched it.
pub fn note_save(log: &SaveLog, key: &str, value: impl FnOnce() -> Option<String>) {
    if let Ok(mut log) = log.lock()
        && !log.contains_key(key)
    {
        log.insert(key.to_string(), value());
    }
}

/// What a game can read of one frame's input.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputState {
    mouse: (f32, f32),
    /// Left, right and middle, each pressed, down, released.
    buttons: u16,
    keys_pressed: Vec<Key>,
    keys_down: Vec<Key>,
    keys_released: Vec<Key>,
    pad_pressed: Vec<GamepadButton>,
    pad_down: Vec<GamepadButton>,
    pad_released: Vec<GamepadButton>,
    sticks: (f32, f32, f32, f32),
    triggers: (f32, f32),
    pads: Vec<String>,
    touches: Vec<(u64, f32, f32, u8)>,
    wheel: (f32, f32),
    close: bool,
    fullscreen: bool,
    touch_screen: bool,
    hidden: bool,
    unfocused: bool,
    quitting: bool,
}

impl InputState {
    pub fn of(input: &Input) -> Self {
        let bits = [
            input.mouse_left_pressed,
            input.mouse_left_down,
            input.mouse_left_released,
            input.mouse_right_pressed,
            input.mouse_right_down,
            input.mouse_right_released,
            input.mouse_middle_pressed,
            input.mouse_middle_down,
            input.mouse_middle_released,
        ];
        Self {
            mouse: input.mouse_pos.into(),
            buttons: bits
                .iter()
                .enumerate()
                .fold(0, |all, (i, on)| all | (u16::from(*on) << i)),
            keys_pressed: input.keys_pressed.clone(),
            keys_down: input.keys_down.clone(),
            keys_released: input.keys_released.clone(),
            pad_pressed: input.gamepad_pressed.clone(),
            pad_down: input.gamepad_down.clone(),
            pad_released: input.gamepad_released.clone(),
            sticks: (
                input.gamepad_left_stick.x,
                input.gamepad_left_stick.y,
                input.gamepad_right_stick.x,
                input.gamepad_right_stick.y,
            ),
            triggers: (input.gamepad_left_trigger, input.gamepad_right_trigger),
            pads: input.gamepads.clone(),
            touches: input
                .touch_points
                .iter()
                .map(|t| (t.id, t.position.x, t.position.y, phase_code(t.phase)))
                .collect(),
            wheel: input.mouse_wheel.into(),
            close: input.close_requested,
            fullscreen: input.fullscreen,
            touch_screen: input.touch_screen,
            hidden: input.app.hidden,
            unfocused: !input.app.focused,
            quitting: input.app.quitting,
        }
    }

    pub fn to_input(&self) -> Input {
        let bit = |i: u16| self.buttons & (1 << i) != 0;
        let app = AppState {
            hidden: self.hidden,
            focused: !self.unfocused,
            quitting: self.quitting,
        };
        Input {
            mouse_pos: self.mouse.into(),
            mouse_left_pressed: bit(0),
            mouse_left_down: bit(1),
            mouse_left_released: bit(2),
            mouse_right_pressed: bit(3),
            mouse_right_down: bit(4),
            mouse_right_released: bit(5),
            mouse_middle_pressed: bit(6),
            mouse_middle_down: bit(7),
            mouse_middle_released: bit(8),
            keys_pressed: self.keys_pressed.clone(),
            keys_down: self.keys_down.clone(),
            keys_released: self.keys_released.clone(),
            gamepad_pressed: self.pad_pressed.clone(),
            gamepad_down: self.pad_down.clone(),
            gamepad_released: self.pad_released.clone(),
            gamepad_left_stick: Vec2::new(self.sticks.0, self.sticks.1),
            gamepad_right_stick: Vec2::new(self.sticks.2, self.sticks.3),
            gamepad_left_trigger: self.triggers.0,
            gamepad_right_trigger: self.triggers.1,
            gamepads: self.pads.clone(),
            touch_points: self
                .touches
                .iter()
                .map(|&(id, x, y, phase)| TouchPoint::new(id, Vec2::new(x, y), phase_of(phase)))
                .collect(),
            mouse_wheel: self.wheel.into(),
            close_requested: self.close,
            fullscreen: self.fullscreen,
            touch_screen: self.touch_screen,
            app,
            ..Input::default()
        }
    }
}

fn phase_code(phase: TouchPhase) -> u8 {
    match phase {
        TouchPhase::Started => 0,
        TouchPhase::Moved => 1,
        TouchPhase::Stationary => 2,
        TouchPhase::Ended => 3,
        _ => 4,
    }
}

fn phase_of(code: u8) -> TouchPhase {
    match code {
        0 => TouchPhase::Started,
        1 => TouchPhase::Moved,
        2 => TouchPhase::Stationary,
        3 => TouchPhase::Ended,
        _ => TouchPhase::Cancelled,
    }
}

/// The input the game was given before a frame.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Given {
    /// None new: the last one still stands.
    #[default]
    Nothing,
    /// A new one, the same as the last.
    Same,
    New(Box<InputState>),
}

/// One frame of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub dt: f32,
    /// Physics steps run in it.
    pub steps: u32,
    #[serde(default)]
    pub input: Given,
    /// The game's canvas, when it changed: x, y, width, height.
    #[serde(default)]
    pub canvas: Option<(f32, f32, f32, f32)>,
    /// Where the nodes are after it, once a second.
    #[serde(default)]
    pub mark: Option<u64>,
}

/// What a recording starts from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub format: u32,
    /// The engine version that recorded it.
    pub engine: String,
    /// The first scene, relative to the game's folder.
    pub scene: String,
    pub seed: u32,
    #[serde(default)]
    pub saves: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub header: Header,
    pub frames: Vec<Frame>,
}

impl Recording {
    pub fn new(scene: &str, seed: u32) -> Self {
        Self {
            header: Header {
                format: FORMAT,
                engine: env!("CARGO_PKG_VERSION").to_string(),
                scene: scene.to_string(),
                seed,
                saves: BTreeMap::new(),
            },
            frames: Vec::new(),
        }
    }

    /// Seconds of game time it holds.
    pub fn seconds(&self) -> f32 {
        self.frames.iter().map(|f| f.dt).sum()
    }

    /// The header on the first line, then a line a frame.
    pub fn to_text(&self) -> String {
        let mut text = ron::to_string(&self.header).unwrap_or_default();
        text.push('\n');
        for frame in &self.frames {
            text.push_str(&ron::to_string(frame).unwrap_or_default());
            text.push('\n');
        }
        text
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut lines = text.lines().enumerate();
        let (_, first) = lines.next().ok_or("the replay is empty")?;
        let header: Header = ron::from_str(first).map_err(|e| format!("not a replay: {e}"))?;
        if header.format > FORMAT {
            return Err("the replay was made by a newer engine".into());
        }
        let frames = lines
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(n, line)| ron::from_str(line).map_err(|e| format!("line {}: {e}", n + 1)))
            .collect::<Result<_, _>>()?;
        Ok(Self { header, frames })
    }
}

/// Builds a [`Recording`] as a game runs.
#[derive(Debug)]
pub struct Recorder {
    recording: Recording,
    saves: SaveLog,
    /// Given since the last frame.
    waiting: Option<InputState>,
    last: Option<InputState>,
    canvas: Option<(f32, f32, f32, f32)>,
    steps: u64,
    stopped: Option<&'static str>,
}

impl Recorder {
    pub fn new(scene: &str, seed: u32) -> Self {
        Self {
            recording: Recording::new(scene, seed),
            saves: SaveLog::default(),
            waiting: None,
            last: None,
            canvas: None,
            steps: 0,
            stopped: None,
        }
    }

    /// Where the game's saves are noted as it reads them.
    pub fn save_log(&self) -> SaveLog {
        self.saves.clone()
    }

    pub fn input(&mut self, input: &Input) {
        if self.stopped.is_none() {
            self.waiting = Some(InputState::of(input));
        }
    }

    pub fn frame(&mut self, dt: f32, steps: u32, canvas: Rect, tree: &NodeTree) {
        if self.stopped.is_some() {
            return;
        }
        if self.recording.frames.len() >= MAX_FRAMES {
            self.stop("it is an hour long");
            return;
        }
        let input = match self.waiting.take() {
            None => Given::Nothing,
            Some(state) if self.last.as_ref() == Some(&state) => Given::Same,
            Some(state) => {
                self.last = Some(state.clone());
                Given::New(Box::new(state))
            }
        };
        let canvas = (canvas.x, canvas.y, canvas.w, canvas.h);
        let changed = (self.canvas != Some(canvas)).then_some(canvas);
        self.canvas = Some(canvas);
        let before = self.steps / MARK_EVERY;
        self.steps += u64::from(steps);
        let mark = (self.steps / MARK_EVERY != before).then(|| fingerprint(tree));
        self.recording.frames.push(Frame {
            dt,
            steps,
            input,
            canvas: changed,
            mark,
        });
    }

    /// Record no further, and say why.
    pub fn stop(&mut self, why: &'static str) {
        self.stopped.get_or_insert(why);
    }

    pub fn stopped(&self) -> Option<&'static str> {
        self.stopped
    }

    pub fn len(&self) -> usize {
        self.recording.frames.len()
    }

    /// Seconds of game time recorded.
    pub fn seconds(&self) -> f32 {
        self.recording.seconds()
    }

    pub fn is_empty(&self) -> bool {
        self.recording.frames.is_empty()
    }

    /// The run so far.
    pub fn recording(&self) -> Recording {
        let mut out = self.recording.clone();
        if let Ok(saves) = self.saves.lock() {
            out.header.saves = saves.clone();
        }
        out
    }
}

/// A number that differs when a node is somewhere else, to a hundredth
/// of a pixel, or when there are more or fewer nodes.
pub fn fingerprint(tree: &NodeTree) -> u64 {
    // FNV-1a.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |n: i64| {
        for byte in n.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (id, _) in tree.iter() {
        let at = tree.global_position(id);
        add((at.x * 100.0).round() as i64);
        add((at.y * 100.0).round() as i64);
    }
    hash
}
