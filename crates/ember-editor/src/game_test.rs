//! `ember-editor test`: a game's own tests, in Luau (v0.5 E1).
//!
//! ```text
//! ember-editor test [<game folder>] [--filter TEXT] [--frames N] [--json] [--verbose]
//! ```
//!
//! Two kinds, found anywhere in the game folder (not in hidden folders,
//! nor `export/`, `dist/`, `target/`, `tools/`, `node_modules/`):
//!
//! - **test files**, named `*.test.luau`: each `test(name, fn)` is a test,
//!   run on its own in the game's sandboxed VM (`require`, `storage` in
//!   memory, `procgen`, `vec2`…) with no scene: fast, and no display
//!   needed;
//! - **test scenes**, named `*.test.escene`: played frame by frame as
//!   `ember-editor play` plays a scene (no window, the same
//!   renderer), until a script calls `test.pass()` or `test.fail(msg)`.
//!   A script error fails it, and so do `--frames` frames (600) with
//!   neither.
//!
//! The test API is `ember_script::testing`'s. Each file and each scene
//! gets a VM of its own; tests in one file share its top-level locals.
//!
//! stdout has one line per test, `ok   path › name` or
//! `FAIL path › name: path:line: message`, then `N passed, M failed`.
//! Exit code: 0 all passed, 1 a test failed (or none was found), 2 a bad
//! command.

use crate::backend::{Backend, Which};
use crate::pictures::{GameSetup, Hands, InputScript, build_game};
use crate::play::Scratch;
use ember_assets::AssetServer;
use ember_assets::project::{PROJECT_FILE, Project};
use ember_assets::storage::Storage;
use ember_core::main_loop::FIXED_DT;
use ember_core::{ClassDB, FrameStepper, MainLoop};
use ember_input::{ActionMap, InputSink};
use ember_scene::replay::{Given, InputState, Recording};
use ember_scene::{PackedScene, SceneLoop};
use ember_script::LuaHost;
use ember_script::testing::Tests;
use ember_servers::MockAudio;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Frames a test scene may play before it fails: ten seconds.
pub const DEFAULT_FRAMES: u32 = 600;

/// What a test file's name ends with.
pub const FILE_SUFFIX: &str = ".test.luau";
/// What a test scene's name ends with.
pub const SCENE_SUFFIX: &str = ".test.escene";

pub const USAGE: &str =
    "usage: ember-editor test [<game folder>] [--filter TEXT] [--frames N] [--json] [--verbose]";

/// `ember-editor test --help`.
pub const HELP: &str = "\
test runs a game's own tests, written in Luau (docs/guides/testing-games.md).

Test files are named *.test.luau, anywhere in the game folder. Each
test(name, fn) in one is a test; a test passes unless it raises an error:
  local Forest = require(\"scripts/forest/life\")
  test(\"a seed makes the same forest\", function()
    check.equal(Forest.new(7):count(), Forest.new(7):count())
  end)
They run in the game's VM with no scene (require, storage in memory,
procgen, vec2, math.random from seed 1): no window, no display needed.

Test scenes are named *.test.escene. Each is played as `play` plays a scene
(with no window and no display) until a script calls test.pass() or
test.fail(msg). A script error fails it, and so does reaching --frames.

  test(name, fn)               a test of this file
  test.all(t)                  each function of the table t is a test
  test.pass(), test.fail(msg)  a test scene passed, failed
  test.press(name), release(name), tap(name), hold(name, frames),
  click(x, y)                  a test scene's hands, from the next frame
  check(cond, msg?)            fails at this line unless cond
  check.equal(actual, expected, msg?)   the same values (tables key by key)
  check.near(actual, expected, within?, msg?)   numbers or vec2s (1e-6)
  check.fails(fn, part?)       fn raises an error (with part in it)

options:
  --filter TEXT   only the tests whose `path › name` has TEXT
  --frames N      frames a test scene may play (default 600: ten seconds)
  --json          one JSON object instead of lines
  --backend <b>   what draws: wgpu (default; no display needed), or
                  headless (nothing drawn, no GPU needed); else the
                  EMBER_BACKEND variable
  --verbose       what each test printed, failed or not (else failed only)

stdout has one line per test: `ok   path › name` or
`FAIL path › name: path:line: message`, then `N passed, M failed`.
Exit code: 0 all passed, 1 a test failed or none was found, 2 a bad command.";

/// `test`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestArgs {
    pub project: String,
    pub filter: Option<String>,
    pub frames: u32,
    pub json: bool,
    pub verbose: bool,
    /// What draws the scenes (`--backend`, or `EMBER_BACKEND`).
    pub backend: Which,
}

impl TestArgs {
    /// From the arguments after `test`.
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut out = Self {
            project: String::new(),
            filter: None,
            frames: DEFAULT_FRAMES,
            json: false,
            verbose: false,
            backend: Which::from_env()?,
        };
        let mut project = None;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') || arg == "-" {
                if project.replace(arg.clone()).is_some() {
                    return Err("test takes one game folder".into());
                }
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
            match flag {
                "--filter" => out.filter = Some(value()?),
                "--frames" => {
                    let v = value()?;
                    out.frames = match v.parse::<u32>() {
                        Ok(n) if n >= 1 => n,
                        _ => return Err(format!("--frames {v}: a whole number from 1")),
                    };
                }
                "--backend" => out.backend = Which::parse(&value()?)?,
                "--json" if inline.is_none() => out.json = true,
                "--verbose" | "-v" if inline.is_none() => out.verbose = true,
                _ => return Err(format!("test: unknown option {flag}")),
            }
        }
        out.project = project.unwrap_or_else(|| ".".into());
        Ok(out)
    }
}

/// One test's outcome.
#[derive(Debug, Clone)]
struct Outcome {
    /// The file or scene, from the game folder.
    path: String,
    /// The test's name; `None` for a scene, or a file that did not load.
    name: Option<String>,
    error: Option<String>,
    /// What it printed and warned.
    output: Vec<String>,
    /// Frames a scene played.
    frames: Option<u32>,
}

impl Outcome {
    fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("{} › {name}", self.path),
            None => self.path.clone(),
        }
    }
}

/// The run's outcomes, printed as they come (unless `--json`).
struct Report {
    json: bool,
    verbose: bool,
    outcomes: Vec<Outcome>,
}

impl Report {
    fn add(&mut self, outcome: Outcome) {
        if !self.json {
            let frames = outcome
                .frames
                .map(|n| format!(" ({n} frame{})", if n == 1 { "" } else { "s" }))
                .unwrap_or_default();
            match &outcome.error {
                None => println!("ok   {}{frames}", outcome.label()),
                Some(e) => {
                    let mut lines = e.lines();
                    println!(
                        "FAIL {}: {}",
                        outcome.label(),
                        lines.next().unwrap_or_default()
                    );
                    for line in lines {
                        println!("       {line}");
                    }
                }
            }
            if self.verbose || outcome.error.is_some() {
                for line in &outcome.output {
                    println!("     {line}");
                }
            }
        }
        self.outcomes.push(outcome);
    }

    fn counts(&self) -> (usize, usize) {
        let failed = self.outcomes.iter().filter(|o| o.error.is_some()).count();
        (self.outcomes.len() - failed, failed)
    }

    fn json_text(&self) -> String {
        use crate::cli::json;
        let (passed, failed) = self.counts();
        let tests: Vec<String> = self
            .outcomes
            .iter()
            .map(|o| {
                let output: Vec<String> = o.output.iter().map(|l| json(l)).collect();
                format!(
                    "    {{ \"path\": {}, \"name\": {}, \"ok\": {}, \"error\": {}, \"frames\": {}, \"output\": [{}] }}",
                    json(&o.path),
                    o.name.as_deref().map_or("null".into(), json),
                    o.error.is_none(),
                    o.error.as_deref().map_or("null".into(), json),
                    o.frames.map_or("null".into(), |n| n.to_string()),
                    output.join(", ")
                )
            })
            .collect();
        format!(
            "{{\n  \"passed\": {passed},\n  \"failed\": {failed},\n  \"tests\": [\n{}\n  ]\n}}",
            tests.join(",\n")
        )
    }
}

/// The test files and test scenes under `dir`, sorted, as paths from it
/// with `/`.
pub fn find_tests(dir: &Path) -> (Vec<String>, Vec<String>) {
    fn walk(dir: &Path, rel: &str, files: &mut Vec<String>, scenes: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let skipped = ember_assets::project::NOT_SHIPPED
                    .iter()
                    .any(|d| d.trim_end_matches('/') == name);
                if !(rel.is_empty() && skipped) {
                    walk(&entry.path(), &path, files, scenes);
                }
            } else if name.ends_with(FILE_SUFFIX) {
                files.push(path);
            } else if name.ends_with(SCENE_SUFFIX) {
                scenes.push(path);
            }
        }
    }
    let (mut files, mut scenes) = (Vec::new(), Vec::new());
    walk(dir, "", &mut files, &mut scenes);
    // A plugin that is off is not part of the game: its own files
    // could not even `require` one another.
    let on = crate::plugins::for_scripts(dir);
    let in_game = |path: &String| {
        ember_assets::plugins::plugin_of(path).is_none_or(|(id, _)| on.is_enabled(id))
    };
    files.retain(in_game);
    scenes.retain(in_game);
    files.sort();
    scenes.sort();
    (files, scenes)
}

/// `ember-editor test`: returns the exit code.
pub fn run(args: TestArgs, classes: ClassDB) -> i32 {
    let Some(dir) = crate::project::project_dir(Path::new(&args.project)) else {
        eprintln!(
            "ember-editor: {}: not a game folder (no {PROJECT_FILE})",
            args.project
        );
        return 2;
    };
    let project = match std::fs::read_to_string(dir.join(PROJECT_FILE))
        .map_err(|e| e.to_string())
        .and_then(|t| Project::from_ron(&t).map_err(|e| e.to_string()))
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ember-editor: {}: {e}", dir.join(PROJECT_FILE).display());
            return 2;
        }
    };
    let (files, scenes) = find_tests(&dir);
    let matches = |label: &str| args.filter.as_deref().is_none_or(|f| label.contains(f));
    let scenes: Vec<String> = scenes.into_iter().filter(|s| matches(s)).collect();
    if !args.json {
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        println!(
            "test: {} ({}), {}, {}",
            project.name,
            dir.display(),
            plural(files.len(), "test file"),
            plural(scenes.len(), "test scene")
        );
    }
    let mut report = Report {
        json: args.json,
        verbose: args.verbose,
        outcomes: Vec::new(),
    };
    for file in &files {
        run_file(&dir, file, &args, &mut report);
    }
    if !scenes.is_empty() {
        crate::with_backend!(args.backend, B => {
            run_scenes::<B>(&dir, &project, scenes, &args, classes, &mut report)
        });
    }
    let (passed, failed) = report.counts();
    if args.json {
        println!("{}", report.json_text());
    } else {
        println!("{passed} passed, {failed} failed");
    }
    if passed + failed == 0 {
        eprintln!(
            "ember-editor: no tests found{} (files named *{FILE_SUFFIX}, scenes named *{SCENE_SUFFIX})",
            args.filter
                .as_deref()
                .map(|f| format!(" matching `{f}`"))
                .unwrap_or_default()
        );
        return 1;
    }
    i32::from(failed > 0)
}

/// One test file: load it, run its tests.
fn run_file(dir: &Path, file: &str, args: &TestArgs, report: &mut Report) {
    let printed: Rc<RefCell<Vec<String>>> = Rc::default();
    let root = dir.to_path_buf();
    let made = LuaHost::for_tests(move |path| std::fs::read_to_string(root.join(path)).ok())
        .map(|(host, tests)| (host.with_plugins(crate::plugins::for_scripts(dir)), tests));
    let (host, tests) = match made {
        Ok(made) => made,
        Err(e) => {
            report.add(Outcome {
                path: file.to_string(),
                name: None,
                error: Some(format!("scripts cannot run: {e}")),
                output: Vec::new(),
                frames: None,
            });
            return;
        }
    };
    let sink = printed.clone();
    let _host = host
        .with_time_limit(crate::play::SCRIPT_LIMIT)
        .with_random_seed(1)
        .with_print(move |line| sink.borrow_mut().push(format!("print: {line}")));
    let matches = |label: &str| args.filter.as_deref().is_none_or(|f| label.contains(f));
    let drain = || -> Vec<String> { printed.borrow_mut().drain(..).collect() };
    let names = match tests.load_file(file) {
        Ok(names) if !names.is_empty() => names,
        loaded => {
            if matches(file) {
                report.add(Outcome {
                    path: file.to_string(),
                    name: None,
                    error: Some(loaded.err().unwrap_or_else(|| {
                        "no tests in it: register them with test(name, fn) or test.all(t)".into()
                    })),
                    output: drain(),
                    frames: None,
                });
            }
            return;
        }
    };
    // What the file's top level printed goes with its first test.
    let mut top: Vec<String> = drain()
        .into_iter()
        .map(|l| format!("top level: {l}"))
        .collect();
    for name in names {
        if !matches(&format!("{file} › {name}")) {
            continue;
        }
        let error = tests.run_test(&name).err();
        let mut output = std::mem::take(&mut top);
        output.extend(drain());
        report.add(Outcome {
            path: file.to_string(),
            name: Some(name),
            error,
            output,
            frames: None,
        });
    }
}

/// Test scenes play in one off-screen run of the backend `B`, one after
/// another.
fn run_scenes<B: Backend>(
    dir: &Path,
    project: &Project,
    scenes: Vec<String>,
    args: &TestArgs,
    classes: ClassDB,
    report: &mut Report,
) {
    if let Err(why) = B::ready() {
        for scene in scenes {
            report.add(Outcome {
                path: scene,
                name: None,
                error: Some(why.clone()),
                output: Vec::new(),
                frames: None,
            });
        }
        return;
    }
    let actions = match &project.actions {
        Some(path) => match std::fs::read_to_string(dir.join(path))
            .map_err(|e| e.to_string())
            .and_then(|t| ActionMap::from_ron(&t).map_err(|e| e.to_string()))
        {
            Ok(map) => Some(map),
            Err(e) => {
                for scene in scenes {
                    report.add(Outcome {
                        path: scene,
                        name: None,
                        error: Some(format!("{path}: {e}")),
                        output: Vec::new(),
                        frames: None,
                    });
                }
                return;
            }
        },
        None => None,
    };
    let mut classes = classes;
    ember_scene::register_builtin(&mut classes);
    ember_ui::register_classes(&mut classes);
    let player = Rc::new(RefCell::new(ScenePlayer::<B> {
        dir: dir.to_path_buf(),
        project: project.clone(),
        actions,
        classes: Arc::new(classes),
        frames: args.frames,
        queue: scenes.into(),
        current: None,
        done: Vec::new(),
    }));
    let inner = player.clone();
    B::run_hidden("Ember", move || inner.borrow_mut().step());
    let done = std::mem::take(&mut player.borrow_mut().done);
    for outcome in done {
        report.add(outcome);
    }
}

type Game<B> = SceneLoop<<B as Backend>::Renderer, MockAudio>;

/// The scene playing now.
struct Playing<B: Backend> {
    path: String,
    game: Game<B>,
    tests: Tests,
    stepper: FrameStepper,
    frame: u32,
    printed: Rc<RefCell<Vec<String>>>,
    output: Vec<String>,
    /// What the scene's scripts press (`test.press` and its like).
    hands: Option<Hands>,
    /// The recording the scene plays, and its saves.
    replay: Option<Replay>,
    _saves: Option<Scratch>,
}

/// A test scene's place in a recording.
struct Replay {
    recording: Recording,
    next: usize,
    last: Option<InputState>,
}

/// Plays the test scenes, frame by frame, inside the off-screen run.
struct ScenePlayer<B: Backend> {
    dir: PathBuf,
    project: Project,
    actions: Option<ActionMap>,
    classes: Arc<ClassDB>,
    frames: u32,
    queue: VecDeque<String>,
    current: Option<Playing<B>>,
    done: Vec<Outcome>,
}

impl<B: Backend> ScenePlayer<B> {
    /// One step: start the next scene, or play a frame of this one.
    /// `false` when every scene is done.
    fn step(&mut self) -> bool {
        let Some(mut playing) = self.current.take() else {
            let Some(path) = self.queue.pop_front() else {
                return false;
            };
            match self.start(&path) {
                Ok(mut playing) => {
                    if let Some(end) = playing.check(false) {
                        self.finish(playing, end);
                    } else {
                        self.current = Some(playing);
                    }
                }
                Err((e, output)) => self.done.push(Outcome {
                    path,
                    name: None,
                    error: Some(e),
                    output,
                    frames: Some(0),
                }),
            }
            return true;
        };
        playing.frame += 1;
        let replayed = playing.replay_frame();
        if let Err(e) = playing.press(self.actions.as_ref()) {
            self.finish(playing, Err(e));
            return true;
        }
        let going = match replayed {
            // The steps each frame had, not those its time would give.
            Some((dt, steps)) => {
                for _ in 0..steps {
                    playing.game.physics_process(FIXED_DT);
                }
                let going = playing.game.process(dt);
                if going {
                    playing.game.draw();
                }
                going
            }
            None => playing.stepper.frame(&mut playing.game, FIXED_DT),
        };
        let mut end = playing.check(!going);
        if end.is_none() && playing.frame >= self.frames {
            end = Some(Err(format!(
                "neither test.pass() nor test.fail() within {} frames (--frames)",
                self.frames
            )));
        }
        match end {
            Some(end) => self.finish(playing, end),
            None => self.current = Some(playing),
        }
        true
    }

    /// Build and ready the scene at `path`, its scripts with the test API.
    fn start(&self, path: &str) -> Result<Playing<B>, (String, Vec<String>)> {
        let printed: Rc<RefCell<Vec<String>>> = Rc::default();
        let fail = |e: String| (e, Vec::new());
        let text = std::fs::read_to_string(self.dir.join(path)).map_err(|e| fail(e.to_string()))?;
        let packed = PackedScene::from_ron(&text).map_err(|e| fail(e.to_string()))?;
        let window = &self.project.window;
        let setup = GameSetup {
            dir: &self.dir,
            project: &self.project,
            scene: path,
            packed: &packed,
            actions: self.actions.as_ref(),
            size: (window.width.max(1), window.height.max(1)),
            classes: &self.classes,
            seed: 1,
            saves: None,
            printed: &printed,
        };
        let mut setup = setup;
        let (mut built, mut tests) =
            Self::build::<B>(&setup).map_err(|e| (e, printed.borrow_mut().drain(..).collect()))?;
        // `test.replay`: again, from the recording's seed and saves.
        let mut replay = None;
        let mut saves = None;
        if let Some(file) = tests.take_replay() {
            let text = std::fs::read_to_string(self.dir.join(&file))
                .map_err(|e| fail(format!("{file}: {e}")))?;
            let recording =
                Recording::from_text(&text).map_err(|e| fail(format!("{file}: {e}")))?;
            let scratch = Scratch::holding(&recording).map_err(|e| fail(e.to_string()))?;
            setup.seed = recording.header.seed;
            setup.saves = Some(Storage::in_dir("replay", &scratch.0));
            drop(built);
            printed.borrow_mut().clear();
            (built, tests) = Self::build::<B>(&setup)
                .map_err(|e| (e, printed.borrow_mut().drain(..).collect()))?;
            tests.take_replay();
            saves = Some(scratch);
            replay = Some(Replay {
                recording,
                next: 0,
                last: None,
            });
        }
        Ok(Playing {
            path: path.to_string(),
            game: built,
            tests,
            stepper: FrameStepper::new(),
            frame: 0,
            printed,
            output: Vec::new(),
            hands: None,
            replay,
            _saves: saves,
        })
    }

    fn build<B2: Backend>(setup: &GameSetup) -> Result<(Game<B2>, Tests), String> {
        let tests: Rc<RefCell<Option<Tests>>> = Rc::default();
        let kept = tests.clone();
        let game = build_game(
            setup,
            B2::offscreen(setup.size.0, setup.size.1),
            move |assets| {
                let (host, tests) = LuaHost::for_tests(move |path| scene_source(&assets, path))?;
                tests.start_scene();
                *kept.borrow_mut() = Some(tests);
                Ok(host)
            },
        )?;
        let tests = tests.borrow_mut().take().ok_or("scripts cannot run")?;
        Ok((game, tests))
    }

    fn finish(&mut self, playing: Playing<B>, end: Result<(), String>) {
        let Playing {
            path,
            game,
            output,
            frame,
            ..
        } = playing;
        drop(game);
        self.done.push(Outcome {
            path,
            name: None,
            error: end.err(),
            output,
            frames: Some(frame),
        });
    }
}

impl<B: Backend> Playing<B> {
    /// Give the game the recording's next input; the frame's time.
    fn replay_frame(&mut self) -> Option<(f32, u32)> {
        let replay = self.replay.as_mut()?;
        let Some(frame) = replay.recording.frames.get(replay.next) else {
            self.tests.set_replayed();
            return None;
        };
        replay.next += 1;
        let ran = (frame.dt, frame.steps);
        if let Some((x, y, w, h)) = frame.canvas {
            self.game
                .set_viewport(ember_core::math::Rect::new(x, y, w, h));
        }
        let input = match &frame.input {
            Given::Nothing => None,
            Given::Same => replay.last.clone(),
            Given::New(state) => {
                replay.last = Some((**state).clone());
                Some((**state).clone())
            }
        };
        if replay.next == replay.recording.frames.len() {
            self.tests.set_replayed();
        }
        if let Some(input) = input {
            self.game.set_input(input.to_input());
        }
        Some(ran)
    }

    /// Before a frame: take what the scripts asked to press, and give
    /// the game this frame's input. Nothing until a script asks.
    fn press(&mut self, actions: Option<&ActionMap>) -> Result<(), String> {
        let lines = self.tests.take_input();
        if !lines.is_empty() {
            let text: String = lines.iter().map(|l| format!("1 {l}\n")).collect();
            let more = InputScript::parse(&text).and_then(|s| Hands::new(&s, actions));
            let more = more.map_err(|e| format!("frame {}: {e}", self.frame))?;
            self.hands
                .get_or_insert_with(Hands::default)
                .add_at(self.frame - 1, more);
        }
        if let Some(hands) = &mut self.hands {
            let input = hands.input(self.frame);
            self.game.set_input(input);
        }
        Ok(())
    }

    /// After a frame (or the start): log what happened, and say whether
    /// the scene is over and how.
    fn check(&mut self, quit: bool) -> Option<Result<(), String>> {
        let frame = self.frame;
        let mut lines: Vec<String> = self.printed.borrow_mut().drain(..).collect();
        lines.extend(
            self.game
                .take_warnings()
                .into_iter()
                .map(|w| format!("warning: {w}")),
        );
        let mut errors = self.game.take_errors();
        if let Some(e) = self.game.take_scene_error() {
            errors.push(format!("scene change: {e}"));
        }
        lines.extend(errors.iter().map(|e| format!("error: {e}")));
        self.output
            .extend(lines.into_iter().map(|l| format!("[{frame}] {l}")));
        if let Some(outcome) = self.tests.scene_outcome() {
            return Some(outcome);
        }
        if let Some(first) = errors.into_iter().next() {
            return Some(Err(format!("frame {frame}: {first}")));
        }
        quit.then(|| {
            Err(format!(
                "the game quit at frame {frame}, before test.pass()"
            ))
        })
    }
}

/// A script's text, read through the game's assets as `play` reads it.
fn scene_source(assets: &AssetServer, path: &str) -> Option<String> {
    let handle = assets.load::<ember_script::LuauSource>(path).ok()?;
    Some(handle.get().0.clone())
}
