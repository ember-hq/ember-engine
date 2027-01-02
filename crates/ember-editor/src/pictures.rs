//! Pictures without a window (D5, ADR-100): `ember-editor render` and
//! `ember-editor play`.
//!
//! ```text
//! ember-editor render <game folder> [<scene>] [-o shot.png] [--size WxH] [--frames N]
//! ember-editor play <game folder> [<scene>] [--frames N] [--snap A,B,…]
//!                   [--input file] [-o folder] [--size WxH] [--seed N]
//! ```
//!
//! Both play a scene as `ember-player` does (its scripts, the project's
//! canvas, looks and lights, the same `SceneLoop` and renderer), drawn on
//! an off-screen picture, with no window, and save the frames asked for
//! as PNG files. `render` is `play` with one picture, of the
//! last frame.
//!
//! `play` is the same on every run: each frame is one physics step
//! (`FIXED_DT`), `math.random` starts from `--seed` (1 by default),
//! saves go to a fresh folder that is deleted afterwards, and the
//! player's hands are an [input file](InputScript). What the game
//! prints, its errors and the pictures taken go to stdout, each line
//! with its frame: `[12] print: hello`.

use crate::backend::{Backend, MixedTap, Which, buffer_audio};
use crate::listening::{self, Listening, Out, RATE};
use ember_assets::AssetServer;
use ember_assets::project::{DirSource, PROJECT_FILE, Project, ProjectSource};
use ember_assets::storage::Storage;
use ember_core::main_loop::FIXED_DT;
use ember_core::math::Rect;
use ember_core::{ClassDB, FrameStepper, Image, MainLoop, PlatformRequest};
use ember_input::{
    ActionMap, GamepadAxis, GamepadButton, Input, InputSink, Key, MouseButton, TouchPhase,
    TouchPoint,
};
use ember_scene::{NodeTree, PackedScene, SceneLoop, attach_resources};
use ember_servers::{AudioServer, MockAudio, RenderingServer};
use glam::Vec2;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// The largest picture side: big enough for 4K, small enough for any GPU.
pub const MAX_SIDE: u32 = 8192;

/// Frames `play` runs when neither `--frames`, a snap nor the input file
/// says: one second.
pub const DEFAULT_FRAMES: u32 = 60;

/// What `render` or `play` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shoot {
    /// `render` (one picture, `out` a file) or `play` (`out` a folder).
    pub render: bool,
    pub project: String,
    /// A scene of the game; its main scene when `None`.
    pub scene: Option<String>,
    pub frames: Option<u32>,
    pub snaps: Vec<u32>,
    pub input: Option<String>,
    pub out: Option<String>,
    pub size: Option<(u32, u32)>,
    pub seed: u32,
    /// `play --window`: in a real window, for a person to play, with
    /// no frame count and no pictures.
    pub window: bool,
    /// `play --sound`: the file to write what would be heard to.
    pub sound: Option<String>,
    /// What draws (`--backend`, or the `EMBER_BACKEND` variable).
    pub backend: Which,
}

impl Shoot {
    /// From the arguments after `render` or `play`.
    pub fn parse(render: bool, args: &[String]) -> Result<Self, String> {
        let mut shoot = Self {
            render,
            project: String::new(),
            scene: None,
            frames: None,
            snaps: Vec::new(),
            input: None,
            out: None,
            size: None,
            seed: 1,
            window: false,
            sound: None,
            backend: Which::from_env()?,
        };
        let name = if render { "render" } else { "play" };
        let mut words = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') || arg == "-" {
                words.push(arg.clone());
                continue;
            }
            let (flag, inline) = match arg.split_once('=') {
                Some((f, v)) => (f, Some(v.to_string())),
                None => (arg.as_str(), None),
            };
            let mut value = || {
                inline
                    .clone()
                    .or_else(|| args.next().cloned())
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match (flag, render) {
                ("-o" | "--out", _) => shoot.out = Some(value()?),
                ("--scene", _) => shoot.scene = Some(value()?),
                ("--backend", _) => shoot.backend = Which::parse(&value()?)?,
                ("--frames", _) => shoot.frames = Some(frame_number(&value()?, flag)?),
                ("--size", _) => shoot.size = Some(size(&value()?)?),
                ("--seed", _) => {
                    let v = value()?;
                    shoot.seed = v
                        .parse()
                        .map_err(|_| format!("--seed {v}: not a whole number from 0"))?;
                }
                ("--snap", false) => {
                    for part in value()?.split(',').filter(|p| !p.trim().is_empty()) {
                        shoot.snaps.push(frame_number(part.trim(), flag)?);
                    }
                }
                ("--input", false) => shoot.input = Some(value()?),
                ("--sound", false) => shoot.sound = Some(value()?),
                ("--window", false) => shoot.window = true,
                _ => return Err(format!("{name}: unknown option {flag}")),
            }
        }
        // A window is played by a person: nothing counts its frames,
        // pictures them or plays its keys.
        if shoot.window
            && (shoot.frames.is_some()
                || !shoot.snaps.is_empty()
                || shoot.input.is_some()
                || shoot.out.is_some()
                || shoot.sound.is_some()
                || shoot.size.is_some())
        {
            return Err(format!(
                "{name}: --window is played by hand: it takes no --frames, --snap, --input, --sound, -o or --size"
            ));
        }
        let mut words = words.into_iter();
        shoot.project = words
            .next()
            .ok_or_else(|| format!("{name} takes a game folder"))?;
        if let Some(scene) = words.next() {
            if shoot.scene.is_some() {
                return Err(format!("{name}: two scenes ({scene} and --scene)"));
            }
            shoot.scene = Some(scene);
        }
        if let Some(extra) = words.next() {
            return Err(format!(
                "{name}: one game folder and one scene, not {extra}"
            ));
        }
        if let (Some(frames), Some(&last)) = (shoot.frames, shoot.snaps.iter().max())
            && last > frames
        {
            return Err(format!("--snap {last} is after the last frame ({frames})"));
        }
        shoot.snaps.sort_unstable();
        shoot.snaps.dedup();
        Ok(shoot)
    }

    /// Frames to play: `--frames`, else the last snap or input line,
    /// else [`DEFAULT_FRAMES`] (1 for `render`).
    pub fn frame_count(&self, input: &InputScript) -> u32 {
        if let Some(n) = self.frames {
            return n;
        }
        if self.render {
            return 1;
        }
        let last = self.snaps.iter().copied().chain(input.last_frame()).max();
        last.unwrap_or(DEFAULT_FRAMES)
    }
}

/// A frame number: a whole number from 1.
fn frame_number(text: &str, flag: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err(format!(
            "{flag} {text}: frames are whole numbers from 1 (frame 1 is the first one drawn)"
        )),
    }
}

/// `WxH`, each side 1 to [`MAX_SIDE`].
fn size(text: &str) -> Result<(u32, u32), String> {
    let bad = || format!("--size {text}: write it as width x height in pixels, like 640x360");
    let (w, h) = text.split_once(['x', 'X', '×']).ok_or_else(bad)?;
    let side = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=MAX_SIDE).contains(n))
    };
    match (side(w), side(h)) {
        (Some(w), Some(h)) => Ok((w, h)),
        _ => Err(format!("{}; each side 1 to {MAX_SIDE}", bad())),
    }
}

/// An input file: what the player's hands do, frame by frame.
///
/// ```text
/// # frame  what            (a # starts a comment)
/// 10  press jump          # hold an action (or a key) down from frame 10
/// 20  release jump
/// 30  tap Space           # down on frame 30 only
/// 40  hold right 25       # down for 25 frames: frames 40 to 64
/// 50  mouse 160 90        # move the mouse to x 160, y 90 (picture pixels)
/// 60  click 200 120       # move there and click the left button
/// 70  type Mila           # type text (the rest of the line)
/// 80  snap                # take a picture of this frame
/// 90  touch down 100 50   # finger 1 touches x 100, y 50
/// 92  touch drag 140 50 8 # slides there over 8 frames (92 to 99)
/// 100 touch up            # lifts it
/// ```
///
/// `touch` moves fingers, as a phone's screen reports them:
/// `touch down|move [id] x y`, `touch drag [id] x y frames`,
/// `touch up|cancel [id]`, `touch tap [id] x y` (down for one frame) and
/// `touch hold [id] x y frames`. The id tells fingers apart (1 when left
/// out), so two can pinch. The mouse does not follow a finger.
///
/// A name is one of the game's actions (from its action map; the
/// action's first binding is held), else a key (`Space`, `Left`, `A`,
/// `Enter`… as in the action map). `key:Space`, `pad:South`,
/// `mouse:Right` and `axis:LeftStickLeft` name a control directly.
/// Lines may come in any order; on one frame, they apply in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputScript {
    pub lines: Vec<InputLine>,
}

/// One line of an input file.
#[derive(Debug, Clone, PartialEq)]
pub struct InputLine {
    /// Its line number in the file, from 1.
    pub line: usize,
    pub frame: u32,
    pub what: InputEvent,
}

/// What an input line does.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    Press(String),
    Release(String),
    /// Down on this frame, up on the next.
    Tap(String),
    /// Down for this many frames.
    Hold(String, u32),
    /// Move the mouse to this point, in picture pixels.
    Mouse(Vec2),
    /// Move the mouse there and tap its left button.
    Click(Vec2),
    /// Type this text.
    Type(String),
    /// Take a picture of this frame.
    Snap,
    /// Move finger `id` ([`TouchStep`]).
    Touch(u64, TouchStep),
}

/// What a `touch` line does to its finger. Points are in picture pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchStep {
    /// The finger touches the screen here.
    Down(Vec2),
    /// It moves here, still down.
    Move(Vec2),
    /// It slides here in a straight line over this many frames, arriving
    /// on the last.
    Drag(Vec2, u32),
    /// It lifts where it is.
    Up,
    /// The system stops following it (as for an incoming call).
    Cancel,
    /// Down here on this frame, up on the next.
    Tap(Vec2),
    /// Down here for this many frames.
    Hold(Vec2, u32),
}

impl InputScript {
    /// Read an input file's text; an error names its line.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.split('#').next().unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            let what = Self::parse_line(content).map_err(|e| format!("line {line}: {e}"))?;
            lines.push(InputLine {
                line,
                frame: what.0,
                what: what.1,
            });
        }
        Ok(Self { lines })
    }

    fn parse_line(text: &str) -> Result<(u32, InputEvent), String> {
        let mut parts = text.split_whitespace();
        let frame = parts.next().unwrap_or_default();
        let frame = match frame.parse::<u32>() {
            Ok(n) if n >= 1 => n,
            _ => {
                return Err(format!(
                    "`{frame}`: a line starts with its frame, a whole number from 1 \
                     (`10 press jump`)"
                ));
            }
        };
        let verb = parts.next().ok_or(
            "what happens on that frame? (press, release, tap, hold, mouse, click, type, snap, \
             touch)",
        )?;
        let args: Vec<&str> = parts.collect();
        let one_name = |verb: &str| match args[..] {
            [name] => Ok(name.to_string()),
            _ => Err(format!(
                "`{verb}` takes one name: an action or a key (`{verb} jump`)"
            )),
        };
        let point = |verb: &str| -> Result<Vec2, String> {
            let numbers: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
            match numbers[..] {
                [x, y] if args.len() == 2 => Ok(Vec2::new(x, y)),
                _ => Err(format!(
                    "`{verb}` takes x and y in pixels (`{verb} 160 90`)"
                )),
            }
        };
        let what = match verb {
            "press" => InputEvent::Press(one_name(verb)?),
            "release" => InputEvent::Release(one_name(verb)?),
            "tap" => InputEvent::Tap(one_name(verb)?),
            "hold" => match args[..] {
                [name, n] => match n.parse::<u32>() {
                    Ok(n) if n >= 1 => InputEvent::Hold(name.to_string(), n),
                    _ => return Err(format!("`hold {name} {n}`: hold for 1 frame or more")),
                },
                _ => {
                    return Err(
                        "`hold` takes a name and a number of frames (`hold right 30`)".into(),
                    );
                }
            },
            "mouse" => InputEvent::Mouse(point(verb)?),
            "click" => InputEvent::Click(point(verb)?),
            "type" => {
                let typed = text
                    .split_once("type")
                    .map(|(_, rest)| rest.trim().to_string())
                    .unwrap_or_default();
                if typed.is_empty() {
                    return Err("`type` takes the text to type (`type Mila`)".into());
                }
                InputEvent::Type(typed)
            }
            "snap" if args.is_empty() => InputEvent::Snap,
            "snap" => return Err("`snap` takes nothing: it pictures its frame".into()),
            "touch" => {
                let (id, step) = parse_touch(&args)?;
                InputEvent::Touch(id, step)
            }
            other => {
                let verbs = [
                    "press", "release", "tap", "hold", "mouse", "click", "type", "snap", "touch",
                ];
                let hint = crate::scripting::nearest(other, verbs)
                    .map(|v| format!(" (did you mean `{v}`?)"))
                    .unwrap_or_default();
                return Err(format!(
                    "unknown `{other}`{hint}: press, release, tap, hold, mouse, click, type, snap \
                     or touch"
                ));
            }
        };
        Ok((frame, what))
    }

    /// The last frame a line acts on (a tap or hold lets go after it).
    pub fn last_frame(&self) -> Option<u32> {
        self.lines.iter().map(|l| l.frame).max()
    }

    /// The frames `snap` lines picture.
    pub fn snaps(&self) -> Vec<u32> {
        self.lines
            .iter()
            .filter(|l| l.what == InputEvent::Snap)
            .map(|l| l.frame)
            .collect()
    }
}

/// A `touch` line's words after `touch`: its finger and what it does.
fn parse_touch(args: &[&str]) -> Result<(u64, TouchStep), String> {
    const FORMS: &str = "touch down|move [id] x y, touch drag [id] x y frames, touch up|cancel \
                         [id], touch tap [id] x y or touch hold [id] x y frames";
    let Some((&what, rest)) = args.split_first() else {
        return Err(format!("`touch` takes what the finger does: {FORMS}"));
    };
    let numbers: Vec<f32> = rest
        .iter()
        .map(|a| a.parse::<f32>().ok().filter(|n| n.is_finite()))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("`touch {what}` takes numbers: {FORMS}"))?;
    let id = |n: f32| -> Result<u64, String> {
        if n >= 1.0 && n.fract() == 0.0 && n <= 1e6 {
            Ok(n as u64)
        } else {
            Err(format!("`{n}`: a finger's id is a whole number from 1"))
        }
    };
    let frames = |n: f32| -> Result<u32, String> {
        if n >= 1.0 && n.fract() == 0.0 && n <= u32::MAX as f32 {
            Ok(n as u32)
        } else {
            Err(format!("`touch {what}`: {n} frames? 1 frame or more"))
        }
    };
    // (id, x, y) with the id left out or given.
    let at = |nums: &[f32]| -> Result<Option<(u64, Vec2)>, String> {
        match *nums {
            [x, y] => Ok(Some((1, Vec2::new(x, y)))),
            [i, x, y] => Ok(Some((id(i)?, Vec2::new(x, y)))),
            _ => Ok(None),
        }
    };
    let wrong = |form: &str| {
        format!(
            "`touch {what}` takes {form} (`touch {what} {}`)",
            match what {
                "drag" | "hold" => "160 90 10",
                "up" | "cancel" => "2",
                _ => "160 90",
            }
        )
    };
    let (finger, step) = match what {
        "down" | "move" | "tap" => {
            let (finger, point) = at(&numbers)?.ok_or_else(|| wrong("[id] x y"))?;
            let step = match what {
                "down" => TouchStep::Down(point),
                "move" => TouchStep::Move(point),
                _ => TouchStep::Tap(point),
            };
            (finger, step)
        }
        "drag" | "hold" => {
            let Some((&last, head)) = numbers.split_last() else {
                return Err(wrong("[id] x y frames"));
            };
            let (finger, point) = at(head)?.ok_or_else(|| wrong("[id] x y frames"))?;
            let n = frames(last)?;
            let step = if what == "drag" {
                TouchStep::Drag(point, n)
            } else {
                TouchStep::Hold(point, n)
            };
            (finger, step)
        }
        "up" | "cancel" => {
            let finger = match *numbers {
                [] => 1,
                [i] => id(i)?,
                _ => return Err(wrong("at most a finger's id")),
            };
            let step = if what == "up" {
                TouchStep::Up
            } else {
                TouchStep::Cancel
            };
            (finger, step)
        }
        other => {
            let words = ["down", "move", "drag", "up", "cancel", "tap", "hold"];
            let hint = crate::scripting::nearest(other, words)
                .map(|v| format!(" (did you mean `{v}`?)"))
                .unwrap_or_default();
            return Err(format!("`touch {other}`{hint}: {FORMS}"));
        }
    };
    Ok((finger, step))
}

/// A control the player holds: what an input line's name comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    Key(Key),
    Pad(GamepadButton),
    Mouse(MouseButton),
    /// A stick half pushed, or a trigger pulled, all the way.
    Axis(GamepadAxis),
}

impl Control {
    /// What an input line's `name` holds, with the game's action map.
    pub fn named(name: &str, map: Option<&ActionMap>) -> Result<Self, String> {
        if let Some((kind, rest)) = name.split_once(':') {
            let found = match kind {
                "key" => enum_named::<Key>(rest).map(Self::Key),
                "pad" => enum_named::<GamepadButton>(rest).map(Self::Pad),
                "mouse" => enum_named::<MouseButton>(rest).map(Self::Mouse),
                "axis" => enum_named::<GamepadAxis>(rest).map(Self::Axis),
                _ => {
                    return Err(format!(
                        "`{name}`: write key:, pad:, mouse: or axis: before a control's name"
                    ));
                }
            };
            return found.ok_or_else(|| format!("`{name}`: no {kind} is called `{rest}`"));
        }
        if let Some(action) = map.and_then(|m| m.get(name)) {
            return action
                .keys
                .first()
                .map(|k| Self::Key(*k))
                .or_else(|| action.gamepad.first().map(|b| Self::Pad(*b)))
                .or_else(|| action.mouse.first().map(|b| Self::Mouse(*b)))
                .or_else(|| action.axes.first().map(|a| Self::Axis(*a)))
                .ok_or_else(|| {
                    format!(
                        "`{name}` is bound to swipes only: swipe with a finger instead \
                         (`touch down 100 50`, `touch drag 160 50 6`, `touch up`)"
                    )
                });
        }
        if let Some(key) = enum_named::<Key>(name) {
            return Ok(Self::Key(key));
        }
        let actions: Vec<&str> = map
            .map(|m| m.actions.iter().map(|a| a.name.as_str()).collect())
            .unwrap_or_default();
        let hint = crate::scripting::nearest(name, actions.iter().copied())
            .map(|a| format!(" (did you mean `{a}`?)"))
            .unwrap_or_default();
        let known = if actions.is_empty() {
            "this game has no actions".to_string()
        } else {
            format!("its actions: {}", actions.join(", "))
        };
        Err(format!(
            "`{name}` is not an action of this game nor a key{hint}; {known}"
        ))
    }
}

/// An `ember_input` enum value by its name as the action map writes it
/// (`Space`, `South`), or with its first letter in capitals (`space`).
fn enum_named<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let simple = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
    if !simple {
        return None;
    }
    ron::from_str(name).ok().or_else(|| {
        let mut chars = name.chars();
        let first = chars.next()?.to_ascii_uppercase();
        ron::from_str(&format!("{first}{}", chars.as_str())).ok()
    })
}

/// A change on one frame, in file order.
#[derive(Debug, Clone, PartialEq)]
enum Change {
    Down(Control),
    Up(Control),
    /// Down until as many [`Change::Lapse`]: a tap or a hold.
    Hold(Control),
    Lapse(Control),
    MouseTo(Vec2),
    Type(String),
    Finger(u64, FingerChange),
}

/// What happens to one finger on a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FingerChange {
    Down(Vec2),
    To(Vec2),
    /// Slide to here over this many frames, from where it is then.
    Glide(Vec2, u32),
    Up,
    Cancel,
}

/// A finger on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Finger {
    id: u64,
    at: Vec2,
}

/// An input file with its names found: each frame's [`Input`].
#[derive(Debug, Clone, Default)]
pub struct Hands {
    changes: BTreeMap<u32, Vec<Change>>,
    /// Held now, oldest first.
    held: Vec<Control>,
    /// The holds on it that have not ended, one entry each.
    holds: Vec<Control>,
    mouse: Vec2,
    /// Fingers down now, first down first.
    fingers: Vec<Finger>,
}

impl Hands {
    /// The input file's lines, their names looked up in `map`; an error
    /// names the line.
    pub fn new(script: &InputScript, map: Option<&ActionMap>) -> Result<Self, String> {
        let mut changes: BTreeMap<u32, Vec<Change>> = BTreeMap::new();
        let mut add = |frame: u32, change: Change| changes.entry(frame).or_default().push(change);
        // (frame, order, line, finger, change): to check the fingers.
        let mut fingers: Vec<(u32, usize, usize, u64, FingerChange)> = Vec::new();
        let named = |line: &InputLine, name: &str| {
            Control::named(name, map).map_err(|e| format!("line {}: {e}", line.line))
        };
        for line in &script.lines {
            let f = line.frame;
            match &line.what {
                InputEvent::Press(n) => add(f, Change::Down(named(line, n)?)),
                InputEvent::Release(n) => add(f, Change::Up(named(line, n)?)),
                InputEvent::Tap(n) => {
                    let c = named(line, n)?;
                    add(f, Change::Hold(c));
                    add(f + 1, Change::Lapse(c));
                }
                InputEvent::Hold(n, frames) => {
                    let c = named(line, n)?;
                    add(f, Change::Hold(c));
                    add(f.saturating_add(*frames), Change::Lapse(c));
                }
                InputEvent::Mouse(at) => add(f, Change::MouseTo(*at)),
                InputEvent::Click(at) => {
                    let c = Control::Mouse(MouseButton::Left);
                    add(f, Change::MouseTo(*at));
                    add(f, Change::Down(c));
                    add(f + 1, Change::Up(c));
                }
                InputEvent::Type(text) => add(f, Change::Type(text.clone())),
                InputEvent::Snap => {}
                InputEvent::Touch(id, step) => {
                    let id = *id;
                    let mut finger = |frame: u32, change: FingerChange| {
                        add(frame, Change::Finger(id, change));
                        fingers.push((frame, fingers.len(), line.line, id, change));
                    };
                    match *step {
                        TouchStep::Down(at) => finger(f, FingerChange::Down(at)),
                        TouchStep::Move(at) => finger(f, FingerChange::To(at)),
                        TouchStep::Drag(at, n) => finger(f, FingerChange::Glide(at, n)),
                        TouchStep::Up => finger(f, FingerChange::Up),
                        TouchStep::Cancel => finger(f, FingerChange::Cancel),
                        TouchStep::Tap(at) => {
                            finger(f, FingerChange::Down(at));
                            finger(f + 1, FingerChange::Up);
                        }
                        TouchStep::Hold(at, n) => {
                            finger(f, FingerChange::Down(at));
                            finger(f.saturating_add(n), FingerChange::Up);
                        }
                    }
                }
            }
        }
        check_fingers(fingers)?;
        Ok(Self {
            changes,
            ..Self::default()
        })
    }

    /// Take in `more`'s lines, its frames counted after frame `at` here.
    pub fn add_at(&mut self, at: u32, more: Hands) {
        for (frame, changes) in more.changes {
            self.changes
                .entry(at.saturating_add(frame))
                .or_default()
                .extend(changes);
        }
    }

    /// Start counting frames again from 1, after `played` frames. What is
    /// held stays held; a tap or hold that had not let go yet lets go on
    /// the first frame.
    pub fn restart(&mut self, played: u32) {
        let later = std::mem::take(&mut self.changes);
        let ups: Vec<Change> = later
            .into_iter()
            .filter(|(frame, _)| *frame > played)
            .flat_map(|(_, changes)| changes)
            .filter_map(|c| match c {
                Change::Up(c) | Change::Lapse(c) => Some(Change::Up(c)),
                _ => None,
            })
            .collect();
        if !ups.is_empty() {
            self.changes.insert(1, ups);
        }
    }

    /// Frame `frame`'s input (call once per frame, in order): what is
    /// held, and what was pressed or let go on this frame.
    pub fn input(&mut self, frame: u32) -> Input {
        let mut input = Input::default();
        let mut pressed = Vec::new();
        let mut released = Vec::new();
        let mut touched: Vec<u64> = Vec::new();
        let mut moved: Vec<u64> = Vec::new();
        let mut lifted: Vec<TouchPoint> = Vec::new();
        let now = self.changes.get(&frame).cloned().unwrap_or_default();
        for change in &now {
            match change {
                Change::Finger(id, step) => {
                    let id = *id;
                    let index = self.fingers.iter().position(|f| f.id == id);
                    match (*step, index) {
                        (FingerChange::Down(at), None) => {
                            self.fingers.push(Finger { id, at });
                            touched.push(id);
                        }
                        (FingerChange::To(at), Some(i)) => {
                            if self.fingers[i].at != at {
                                self.fingers[i].at = at;
                                moved.push(id);
                            }
                        }
                        (FingerChange::Glide(to, n), Some(i)) => {
                            let from = self.fingers[i].at;
                            let step = |k: u32| from + (to - from) * (k as f32 / n as f32);
                            for k in 2..=n {
                                // Ahead of that frame's own lines, so a
                                // finger lifted on the last one lands first.
                                self.changes
                                    .entry(frame + k - 1)
                                    .or_default()
                                    .insert(0, Change::Finger(id, FingerChange::To(step(k))));
                            }
                            if self.fingers[i].at != step(1) {
                                self.fingers[i].at = step(1);
                                moved.push(id);
                            }
                        }
                        (FingerChange::Up | FingerChange::Cancel, Some(i)) => {
                            let gone = self.fingers.remove(i);
                            let phase = if *step == FingerChange::Up {
                                TouchPhase::Ended
                            } else {
                                TouchPhase::Cancelled
                            };
                            lifted.push(TouchPoint::new(id, gone.at, phase));
                        }
                        // `Hands::new` checked the lines: none is left.
                        _ => {}
                    }
                }
                Change::Down(c) | Change::Hold(c) => {
                    if matches!(change, Change::Hold(_)) {
                        self.holds.push(*c);
                    }
                    if !self.held.contains(c) {
                        self.held.push(*c);
                        pressed.push(*c);
                    }
                }
                Change::Up(c) | Change::Lapse(c) => {
                    if *change == Change::Up(*c) {
                        self.holds.retain(|h| h != c);
                    } else {
                        // Let go since, or another hold goes on.
                        let Some(i) = self.holds.iter().position(|h| h == c) else {
                            continue;
                        };
                        self.holds.remove(i);
                        if self.holds.contains(c) {
                            continue;
                        }
                    }
                    if let Some(i) = self.held.iter().position(|h| h == c) {
                        self.held.remove(i);
                        released.push(*c);
                    }
                }
                Change::MouseTo(at) => self.mouse = *at,
                Change::Type(text) => input.chars_typed.extend(text.chars()),
            }
        }
        input.mouse_pos = self.mouse;
        input.touch_points = self
            .fingers
            .iter()
            .map(|f| {
                let phase = if touched.contains(&f.id) {
                    TouchPhase::Started
                } else if moved.contains(&f.id) {
                    TouchPhase::Moved
                } else {
                    TouchPhase::Stationary
                };
                TouchPoint::new(f.id, f.at, phase)
            })
            .chain(lifted)
            .collect();
        for c in &self.held {
            match c {
                Control::Key(k) => input.keys_down.push(*k),
                Control::Pad(b) => input.gamepad_down.push(*b),
                Control::Mouse(b) => set_mouse(&mut input, *b, 1),
                Control::Axis(a) => push_axis(&mut input, *a),
            }
        }
        for c in pressed {
            match c {
                Control::Key(k) => input.keys_pressed.push(k),
                Control::Pad(b) => input.gamepad_pressed.push(b),
                Control::Mouse(b) => set_mouse(&mut input, b, 0),
                Control::Axis(_) => {}
            }
        }
        for c in released {
            match c {
                Control::Key(k) => input.keys_released.push(k),
                Control::Pad(b) => input.gamepad_released.push(b),
                Control::Mouse(b) => set_mouse(&mut input, b, 2),
                Control::Axis(_) => {}
            }
        }
        input
    }
}

/// Every `touch` line makes sense in frame order: a finger touches
/// before it moves or lifts, is not put down twice, and does not lift on
/// the frame it touched (no frame would see it down). An error names the
/// line.
fn check_fingers(mut lines: Vec<(u32, usize, usize, u64, FingerChange)>) -> Result<(), String> {
    lines.sort_by_key(|&(frame, order, ..)| (frame, order));
    // Finger id → the frame it touched.
    let mut down: BTreeMap<u64, u32> = BTreeMap::new();
    for (frame, _, line, id, change) in lines {
        let fail = |what: String| Err(format!("line {line}: finger {id} {what}"));
        match (change, down.get(&id).copied()) {
            (FingerChange::Down(_), None) => {
                down.insert(id, frame);
            }
            (FingerChange::Down(_), Some(since)) => {
                return fail(format!(
                    "is already down (since frame {since}): lift it first (`touch up {id}`), or \
                     use another id for a second finger"
                ));
            }
            (_, None) => {
                return fail(format!(
                    "is not down on frame {frame}: touch first (`touch down {id} x y`)"
                ));
            }
            (FingerChange::Up | FingerChange::Cancel, Some(since)) if since == frame => {
                return fail(format!(
                    "lifts on frame {frame}, the frame it touched: lift it a frame later, or use \
                     `touch tap`"
                ));
            }
            (FingerChange::Up | FingerChange::Cancel, Some(_)) => {
                down.remove(&id);
            }
            (FingerChange::To(_) | FingerChange::Glide(..), Some(_)) => {}
        }
    }
    Ok(())
}

/// `which`: 0 pressed, 1 down, 2 released.
fn set_mouse(input: &mut Input, button: MouseButton, which: u8) {
    let flags = match button {
        MouseButton::Right => [
            &mut input.mouse_right_pressed,
            &mut input.mouse_right_down,
            &mut input.mouse_right_released,
        ],
        MouseButton::Middle => [
            &mut input.mouse_middle_pressed,
            &mut input.mouse_middle_down,
            &mut input.mouse_middle_released,
        ],
        _ => [
            &mut input.mouse_left_pressed,
            &mut input.mouse_left_down,
            &mut input.mouse_left_released,
        ],
    };
    let [pressed, down, released] = flags;
    match which {
        0 => *pressed = true,
        1 => *down = true,
        _ => *released = true,
    }
}

/// A stick half pushed all the way, or a trigger pulled all the way.
fn push_axis(input: &mut Input, axis: GamepadAxis) {
    let (l, r) = (
        &mut input.gamepad_left_stick,
        &mut input.gamepad_right_stick,
    );
    match axis {
        GamepadAxis::LeftStickLeft => l.x = -1.0,
        GamepadAxis::LeftStickRight => l.x = 1.0,
        GamepadAxis::LeftStickUp => l.y = -1.0,
        GamepadAxis::LeftStickDown => l.y = 1.0,
        GamepadAxis::RightStickLeft => r.x = -1.0,
        GamepadAxis::RightStickRight => r.x = 1.0,
        GamepadAxis::RightStickUp => r.y = -1.0,
        GamepadAxis::RightStickDown => r.y = 1.0,
        GamepadAxis::LeftTrigger => input.gamepad_left_trigger = 1.0,
        GamepadAxis::RightTrigger => input.gamepad_right_trigger = 1.0,
        _ => {}
    }
}

/// `image` as a PNG file at `path` (its folder made if missing).
pub fn save_png(image: &Image, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(image.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// A scene named on the command line, as a path from the game folder:
/// a file that exists (from here, or absolute) inside it, else the name
/// as it is.
fn scene_in(dir: &Path, scene: &str) -> String {
    let given = Path::new(scene);
    if given.is_file()
        && let (Ok(file), Ok(root)) = (given.canonicalize(), dir.canonicalize())
        && let Some(rel) = crate::run::scene_rel_path(&root, &file)
    {
        return rel;
    }
    scene.trim_start_matches("./").replace('\\', "/")
}

/// Where frame `frame`'s picture goes.
fn picture_path(shoot: &Shoot, scene: &str, frame: u32) -> PathBuf {
    let stem = Path::new(scene)
        .file_stem()
        .map_or_else(|| "scene".into(), |s| s.to_string_lossy().into_owned());
    match (&shoot.out, shoot.render) {
        (Some(file), true) => PathBuf::from(file),
        (None, true) => PathBuf::from(format!("{stem}.png")),
        (dir, false) => {
            Path::new(dir.as_deref().unwrap_or(".")).join(format!("{stem}-{frame:04}.png"))
        }
    }
}

/// The game, ready to play: what [`run`] builds once the backend `B`
/// can draw.
type Game<B> = SceneLoop<<B as Backend>::Renderer, Listening>;

/// What `play --sound` gathers as the game plays.
struct Recording {
    tap: MixedTap,
    frames: Vec<[f32; 2]>,
    /// For each second, each group's loudest sample and then the whole's.
    levels: Vec<Vec<f32>>,
}

impl Recording {
    /// The sound of one frame of the game.
    fn take(&mut self, frame: u32) {
        let taken = self.tap.render((RATE / 60) as usize);
        let mut now = self.tap.peaks();
        now.push(taken.iter().flatten().fold(0.0, |m, s| m.max(s.abs())));
        self.frames.extend(taken);
        if (frame - 1).is_multiple_of(60) {
            self.levels.push(now);
        } else if let Some(second) = self.levels.last_mut() {
            for (most, now) in second.iter_mut().zip(now) {
                *most = most.max(now);
            }
        }
    }
}

/// Everything read before the window opens.
pub(crate) struct Plan {
    pub(crate) dir: PathBuf,
    pub(crate) project: Project,
    pub(crate) scene: String,
    pub(crate) packed: PackedScene,
    pub(crate) actions: Option<ActionMap>,
    hands: Hands,
    frames: u32,
    snaps: BTreeSet<u32>,
    size: (u32, u32),
}

/// Read the project, the scene and the input file. `Err((code, why))`.
pub(crate) fn plan(shoot: &Shoot) -> Result<Plan, (i32, String)> {
    let fail = |e: String| (1, e);
    let dir = crate::project::project_dir(Path::new(&shoot.project)).ok_or_else(|| {
        fail(format!(
            "{}: not a game folder (no {PROJECT_FILE})",
            shoot.project
        ))
    })?;
    let source = DirSource::new(&dir);
    let project = source
        .read_text(PROJECT_FILE)
        .and_then(|t| Project::from_ron(&t))
        .map_err(|e| fail(format!("{}: {e}", dir.join(PROJECT_FILE).display())))?;
    let scene = shoot
        .scene
        .as_deref()
        .map_or_else(|| project.main_scene.clone(), |s| scene_in(&dir, s));
    let scene_text = source.read_text(&scene).map_err(|e| {
        let scenes = crate::run::list_scenes(&dir);
        let hint = crate::scripting::nearest(&scene, scenes.iter().map(String::as_str))
            .map(|s| format!(" (did you mean {s}?)"))
            .unwrap_or_default();
        fail(format!("{scene}: {e}{hint}"))
    })?;
    let packed = PackedScene::from_ron(&scene_text).map_err(|e| fail(format!("{scene}: {e}")))?;
    let actions = match &project.actions {
        Some(path) => Some(
            source
                .read_text(path)
                .map_err(|e| e.to_string())
                .and_then(|t| ActionMap::from_ron(&t).map_err(|e| e.to_string()))
                .map_err(|e| fail(format!("{path}: {e}")))?,
        ),
        None => None,
    };
    let script = match &shoot.input {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| (2, format!("{path}: {e}")))?;
            InputScript::parse(&text).map_err(|e| (2, format!("{path}: {e}")))?
        }
        None => InputScript::default(),
    };
    let hands = Hands::new(&script, actions.as_ref()).map_err(|e| {
        (
            2,
            format!("{}: {e}", shoot.input.as_deref().unwrap_or("input")),
        )
    })?;
    let frames = shoot.frame_count(&script);
    let mut snaps: BTreeSet<u32> = shoot.snaps.iter().copied().collect();
    snaps.extend(script.snaps());
    if shoot.render {
        snaps.insert(frames);
    }
    if let Some(&late) = snaps.iter().find(|&&s| s > frames) {
        return Err((2, format!("snap {late} is after the last frame ({frames})")));
    }
    let size = shoot
        .size
        .unwrap_or((project.window.width.max(1), project.window.height.max(1)));
    Ok(Plan {
        dir,
        project,
        scene,
        packed,
        actions,
        hands,
        frames,
        snaps,
        size,
    })
}

/// `ember-editor render` and `play`: returns the exit code.
pub fn run(shoot: Shoot, classes: ClassDB) -> i32 {
    play_scene(shoot, classes, None).0
}

/// What a timed run measured (`ember-editor perf`, ADR-124).
#[derive(Debug, Clone, Default)]
pub struct Timed {
    /// Milliseconds to build and ready the scene, before frame 1.
    pub load_ms: f64,
    /// Each frame: (its work on the CPU, the whole frame with the GPU
    /// done), in milliseconds.
    pub frames: Vec<(f64, f64)>,
    /// Nodes in the tree after the last frame.
    pub nodes: usize,
    /// Nodes in the tree after each frame: a ramp's steps are read from
    /// it (ADR-131).
    pub nodes_at: Vec<usize>,
    /// Each frame's allocations during its work: (how many, the bytes
    /// asked for). Empty when the program does not count them
    /// ([`crate::alloc_count`]).
    pub allocs: Vec<(u64, u64)>,
    /// The bytes the program held after each frame
    /// ([`crate::alloc_count::live`]). Empty when it does not count.
    pub heap_at: Vec<u64>,
    /// The profiler's frames (ADR-099): the last `profile_frames` of the
    /// run, played with the profiler on and not timed.
    pub profiles: Vec<ember_scene::FrameProfile>,
    /// How many frames at the end are played with the profiler on, on
    /// top of the frames asked for. Set before the run.
    pub profile_frames: u32,
    /// Frames to look into, by their number from the start of the game
    /// (1 is the first). Not empty, the whole run is played with the
    /// profiler on, for [`Self::looked`]. Set before the run.
    pub look: Vec<u32>,
    /// The profiler's word on each frame of `look` that was played.
    pub looked: Vec<(u32, ember_scene::FrameProfile)>,
    /// What the game's scripts printed starting with `perf: `, without
    /// it: a game's own numbers (ADR-131).
    pub notes: Vec<String>,
    /// What the renderer sent the GPU in the last whole frame (Q10).
    pub render: ember_servers::RenderStats,
}

/// What a script prints for `ember-editor perf` to keep ([`Timed::notes`]).
pub const PERF_NOTE: &str = "perf: ";

/// [`run`], timing each frame: the exit code and the times. After the
/// shoot's frames, `profile_frames` more are played with the profiler
/// on ([`Timed::profiles`]). `look` names frames to look into
/// ([`Timed::look`]).
pub fn run_timed(
    shoot: Shoot,
    classes: ClassDB,
    profile_frames: u32,
    look: &[u32],
) -> (i32, Timed) {
    let (code, timed) = play_scene(
        shoot,
        classes,
        Some(Timed {
            profile_frames,
            look: look.to_vec(),
            ..Timed::default()
        }),
    );
    (code, timed.unwrap_or_default())
}

fn play_scene(shoot: Shoot, classes: ClassDB, timed: Option<Timed>) -> (i32, Option<Timed>) {
    if shoot.window {
        return (crate::window_play::play(shoot, classes), None);
    }
    crate::with_backend!(shoot.backend, B => play_scene_with::<B>(shoot, classes, timed))
}

/// [`play_scene`], drawn by the backend `B`.
fn play_scene_with<B: Backend>(
    shoot: Shoot,
    classes: ClassDB,
    timed: Option<Timed>,
) -> (i32, Option<Timed>) {
    let plan = match plan(&shoot) {
        Ok(p) => p,
        Err((code, why)) => {
            eprintln!("ember-editor: {why}");
            return (code, None);
        }
    };
    if !B::DRAWS && !plan.snaps.is_empty() {
        eprintln!(
            "ember-editor: the {} backend draws no pictures: play without --snap, or use \
             another --backend",
            B::NAME
        );
        return (2, None);
    }
    if let Err(why) = B::ready() {
        eprintln!("ember-editor: {why}");
        return (1, None);
    }
    let mut classes = classes;
    ember_scene::register_builtin(&mut classes);
    ember_ui::register_classes(&mut classes);
    let classes = Arc::new(classes);
    let saves = std::env::temp_dir().join(format!(
        "ember-play-{}-{}",
        std::process::id(),
        plan.project.slug
    ));
    let (w, h) = plan.size;
    println!(
        "{}: {} of {} ({}), {w}×{h}, {} frame{}, seed {}",
        if shoot.render { "render" } else { "play" },
        plan.scene,
        plan.project.name,
        plan.dir.display(),
        plan.frames,
        if plan.frames == 1 { "" } else { "s" },
        shoot.seed
    );
    let code = Rc::new(Cell::new(0));
    let session = Rc::new(RefCell::new(Session::<B> {
        shoot,
        plan,
        classes,
        saves: saves.clone(),
        game: None,
        recording: None,
        stepper: FrameStepper::new(),
        frame: 0,
        printed: Rc::new(RefCell::new(Vec::new())),
        errors: 0,
        pictures: 0,
        timed,
    }));
    let (outcome, inner) = (code.clone(), session.clone());
    B::run_hidden("Ember", move || {
        let going = inner.borrow_mut().step();
        if let Some(done) = going {
            outcome.set(done);
            return false;
        }
        true
    });
    // The window is gone: free the game before the saves' folder.
    let timed = {
        let mut session = session.borrow_mut();
        session.game = None;
        session.timed.take()
    };
    let _ = std::fs::remove_dir_all(&saves);
    (code.get(), timed)
}

/// What a headless run builds its game from (`play`, `render`, `test`).
pub(crate) struct GameSetup<'a> {
    pub dir: &'a Path,
    pub project: &'a Project,
    /// The scene's path in the game, for messages.
    pub scene: &'a str,
    pub packed: &'a PackedScene,
    pub actions: Option<&'a ActionMap>,
    /// The picture's size in pixels.
    pub size: (u32, u32),
    pub classes: &'a Arc<ClassDB>,
    /// Where `math.random` starts.
    pub seed: u32,
    /// Where `storage` and `saves` keep things; `None`: in memory, gone
    /// with the run.
    pub saves: Option<Storage>,
    /// What scripts print and the scene's warnings, as log lines.
    pub printed: &'a Rc<RefCell<Vec<String>>>,
}

/// The scene of `setup`, built and readied as `ember-player` does it,
/// drawn by `renderer`, its scripts run by the host `host` makes from
/// the game's files (then given the classes, saves, time limit, seed and
/// print of a headless run). It plays no sound.
pub(crate) fn build_game<R: ember_servers::RenderingServer>(
    setup: &GameSetup,
    renderer: R,
    host: impl FnOnce(Arc<AssetServer>) -> ember_script::Result<ember_script::LuaHost>,
) -> Result<SceneLoop<R, MockAudio>, String> {
    build_game_heard(setup, renderer, MockAudio::new(), host)
}

/// [`build_game`], its sound played by `audio`.
pub(crate) fn build_game_heard<R, A>(
    setup: &GameSetup,
    renderer: R,
    audio: A,
    host: impl FnOnce(Arc<AssetServer>) -> ember_script::Result<ember_script::LuaHost>,
) -> Result<SceneLoop<R, A>, String>
where
    R: ember_servers::RenderingServer,
    A: ember_servers::AudioServer,
{
    // Pictures only read the project: a new uid stays in memory.
    let assets = AssetServer::new(setup.dir)
        .map_err(|e| e.to_string())?
        .read_only();
    let mut tree = NodeTree::new();
    let root = setup
        .packed
        .instantiate_with(setup.classes, &assets, &mut tree)
        .map_err(|e| format!("{}: {e}", setup.scene))?;
    for failed in attach_resources(&mut tree, root, &assets) {
        setup
            .printed
            .borrow_mut()
            .push(format!("warning: {}: {failed}", setup.scene));
    }
    tree.set_root(root);
    tree.set_scene_path(Some(setup.scene.to_string()));
    // The game's plugins (ADR-144), as `ember-player` starts them.
    let (plugins, warnings) =
        crate::plugins::start(setup.dir, &mut tree, setup.classes, Some(&assets))?;
    setup
        .printed
        .borrow_mut()
        .extend(warnings.into_iter().map(|w| format!("warning: {w}")));
    let window = &setup.project.window;
    let (vw, vh) = window
        .virtual_resolution
        .map_or((window.width as f32, window.height as f32), |(x, y)| {
            (x as f32, y as f32)
        });
    let (w, h) = setup.size;
    let mut game = SceneLoop::new(tree, renderer, audio, Rect::new(0.0, 0.0, vw, vh))
        .with_class_db(setup.classes.clone())
        .with_project(setup.project);
    let file = std::fs::read_to_string(setup.dir.join(PROJECT_FILE)).map_err(|e| e.to_string())?;
    game = game.with_picture_scale(Project::picture_scale(&file).map_err(|e| e.to_string())?);
    if let Some(map) = setup.actions.cloned() {
        game = game.with_action_map(map);
    }
    // The pretend phone (v0.5 H2), as in a run from the folder.
    game = game.with_safe_area_preview(
        window.safe_area_preview,
        (window.width as f32, window.height as f32),
    );
    let assets = Arc::new(assets);
    game = game.with_assets(assets.clone());
    ember_ui::register_script_signals();
    let sink = setup.printed.clone();
    let mut host = host(assets)
        .map_err(|e| format!("scripts cannot run: {e}"))?
        .with_classes(setup.classes.clone())
        .with_plugins(plugins);
    if let Some(saves) = &setup.saves {
        host = host.with_storage(saves.clone());
        // When it was last played, kept beside the saves (ADR-123).
        game = game.with_app_storage(saves.clone());
    }
    let host = host
        .with_time_limit(crate::play::SCRIPT_LIMIT)
        .with_random_seed(setup.seed)
        .with_print(move |line| sink.borrow_mut().push(format!("print: {line}")));
    game = game.with_scripts(Box::new(host));
    if !game.init() {
        return Err("the game did not start".into());
    }
    game.resize(w as f32, h as f32);
    Ok(game)
}

/// A run in progress, frame by frame, inside the backend's off-screen run.
struct Session<B: Backend> {
    shoot: Shoot,
    plan: Plan,
    classes: Arc<ClassDB>,
    saves: PathBuf,
    game: Option<Game<B>>,
    recording: Option<Recording>,
    stepper: FrameStepper,
    /// The last frame played (0: the scene is ready, nothing played).
    frame: u32,
    /// What scripts printed since the last frame was logged.
    printed: Rc<RefCell<Vec<String>>>,
    errors: usize,
    pictures: usize,
    /// Frame times, when the run is timed (`perf`).
    timed: Option<Timed>,
}

impl<B: Backend> Session<B> {
    /// One step: build the game on the first call, then play one frame.
    /// `Some(code)` when the run is over.
    fn step(&mut self) -> Option<i32> {
        if self.game.is_none() {
            let start = std::time::Instant::now();
            match self.build() {
                Ok(game) => {
                    self.game = Some(game);
                    if let Some(t) = self.timed.as_mut() {
                        t.load_ms = start.elapsed().as_secs_f64() * 1000.0;
                    }
                }
                Err(e) => {
                    println!("[0] error: {e}");
                    println!("done: the scene did not start");
                    return Some(1);
                }
            }
            self.log();
            return None;
        }
        self.frame += 1;
        let frame = self.frame;
        let input = self.plan.hands.input(frame);
        let game = self.game.as_mut()?;
        game.set_input(input);
        // The frames past the ones asked for: the profiler's, not timed.
        let asked = self.plan.frames;
        let profiled = self.timed.is_some() && frame > asked;
        let looking = self.timed.as_ref().is_some_and(|t| !t.look.is_empty());
        if self.timed.is_some() && frame == if looking { 1 } else { asked + 1 } {
            game.tree.set_profiling(true);
        }
        let allocs = crate::alloc_count::counts();
        let start = std::time::Instant::now();
        let going = self.stepper.frame(game, FIXED_DT);
        if let Some(t) = self.timed.as_mut() {
            let work = start.elapsed().as_secs_f64() * 1000.0;
            let allocs = allocs.zip(crate::alloc_count::counts());
            game.rendering_mut().wait_for_gpu();
            if profiled {
                t.profiles.push(game.tree.profile().clone());
            } else {
                t.frames
                    .push((work, start.elapsed().as_secs_f64() * 1000.0));
                t.nodes = game.tree.len();
                t.nodes_at.push(t.nodes);
                if let Some(((n0, b0), (n1, b1))) = allocs {
                    t.allocs.push((n1 - n0, b1 - b0));
                }
                t.heap_at.extend(crate::alloc_count::live());
                t.render = game.rendering().frame_stats();
                if t.look.contains(&frame) {
                    t.looked.push((frame, game.tree.profile().clone()));
                }
            }
        }
        if let Some(recording) = self.recording.as_mut() {
            recording.take(frame);
            game.audio_mut().tick(frame);
        }
        self.log();
        if !going {
            println!("[{frame}] the game quit");
            return Some(self.finish());
        }
        if self.plan.snaps.contains(&frame) {
            self.snap(frame);
        }
        let profiled = self.timed.as_ref().map_or(0, |t| t.profile_frames);
        (frame >= self.plan.frames + profiled).then(|| self.finish())
    }

    /// The scene, built and readied as `ember-player` does it.
    fn build(&mut self) -> Result<Game<B>, String> {
        let plan = &self.plan;
        let (w, h) = plan.size;
        let setup = GameSetup {
            dir: &plan.dir,
            project: &plan.project,
            scene: &plan.scene,
            packed: &plan.packed,
            actions: plan.actions.as_ref(),
            size: plan.size,
            classes: &self.classes,
            seed: self.shoot.seed,
            saves: Some(Storage::in_dir(&plan.project.slug, &self.saves)),
            printed: &self.printed,
        };
        let audio = match &self.shoot.sound {
            None => Listening::muted(),
            Some(_) => {
                let (audio, tap) = buffer_audio(RATE);
                self.recording = Some(Recording {
                    tap,
                    frames: Vec::new(),
                    levels: Vec::new(),
                });
                Listening::new(Out::Mixed(Box::new(audio))).keeping()
            }
        };
        build_game_heard(
            &setup,
            B::offscreen(w, h),
            audio,
            ember_script::LuaHost::with_assets,
        )
    }

    /// Print what happened on this frame: prints, warnings, errors and
    /// what the game asked of its window.
    fn log(&mut self) {
        let frame = self.frame;
        let Some(game) = self.game.as_mut() else {
            return;
        };
        let mut lines: Vec<String> = self.printed.borrow_mut().drain(..).collect();
        if let Some(t) = self.timed.as_mut() {
            t.notes.extend(lines.iter().filter_map(|line| {
                let note = line.strip_prefix("print: ")?.strip_prefix(PERF_NOTE)?;
                Some(note.to_string())
            }));
        }
        lines.extend(
            game.take_warnings()
                .into_iter()
                .map(|w| format!("warning: {w}")),
        );
        let mut errors: Vec<String> = game.take_errors();
        if let Some(e) = game.take_scene_error() {
            errors.push(format!("scene change: {e}"));
        }
        self.errors += errors.len();
        lines.extend(errors.into_iter().map(|e| format!("error: {e}")));
        lines.extend(game.take_requests().into_iter().map(|r| request_text(&r)));
        for line in lines {
            for (i, part) in line.lines().enumerate() {
                if i == 0 {
                    println!("[{frame}] {part}");
                } else {
                    println!("[{frame}]   {part}");
                }
            }
        }
    }

    fn snap(&mut self, frame: u32) {
        let path = picture_path(&self.shoot, &self.plan.scene, frame);
        let (w, h) = self.plan.size;
        let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
        let saved = self
            .game
            .as_mut()
            .and_then(|g| g.rendering_mut().read_back(whole))
            .ok_or_else(|| "nothing was drawn".to_string())
            .and_then(|image| save_png(&image, &path));
        match saved {
            Ok(()) => {
                self.pictures += 1;
                println!("[{frame}] snap: {}", path.display());
            }
            Err(e) => {
                self.errors += 1;
                println!("[{frame}] error: picture not saved: {e}");
            }
        }
    }

    /// The last line, and the exit code: 1 after an error.
    /// `--sound`: the file, then the report.
    fn write_sound(&mut self) {
        let (Some(recording), Some(game), Some(path)) =
            (&self.recording, &self.game, &self.shoot.sound)
        else {
            return;
        };
        let audio = game.audio();
        let groups: Vec<String> = audio
            .mix()
            .map(|m| m.groups().iter().map(|g| g.name.clone()).collect())
            .unwrap_or_default();
        for line in listening::report(audio.heard(), &groups, &recording.levels, self.frame) {
            println!("sound: {line}");
        }
        match std::fs::write(path, listening::wav(&recording.frames)) {
            Ok(()) => println!(
                "sound: written to {path} ({:.2} s)",
                recording.frames.len() as f64 / f64::from(RATE)
            ),
            Err(e) => {
                println!("error: {path}: {e}");
                self.errors += 1;
            }
        }
    }

    fn finish(&mut self) -> i32 {
        let missed: Vec<String> = self
            .plan
            .snaps
            .iter()
            .filter(|&&s| s > self.frame)
            .map(u32::to_string)
            .collect();
        if !missed.is_empty() {
            println!("not taken (the game ended first): {}", missed.join(", "));
        }
        self.write_sound();
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        println!(
            "done: {}, {}, {}",
            plural(self.frame as usize, "frame"),
            plural(self.pictures, "picture"),
            plural(self.errors, "error")
        );
        i32::from(self.errors > 0)
    }
}

/// A window request as a log line: a headless run carries none out.
fn request_text(request: &PlatformRequest) -> String {
    match request {
        PlatformRequest::Fullscreen(on) => format!("asked: fullscreen {on}"),
        PlatformRequest::CopyText(text) => {
            format!("asked: copy {} characters", text.chars().count())
        }
        PlatformRequest::SaveFile { name, text } => {
            format!("asked: save {name} ({} bytes)", text.len())
        }
        PlatformRequest::PickFile { .. } => "asked: pick a file".to_string(),
        #[allow(unreachable_patterns)]
        other => format!("asked: {other:?}"),
    }
}
