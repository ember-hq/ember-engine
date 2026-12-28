//! `ember-editor play <game> --window`: the game in a real window, for
//! a person to play, drawn by the backend `--backend` names.
//!
//! The game is built as the headless `play` builds it, so what is
//! played is what the pictures are taken of. What it prints, its
//! warnings and its errors go to the terminal as they come, and its
//! sound to the system's sound device (ADR-142), with either backend.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use ember_core::math::Insets;
use ember_core::{ClassDB, MainLoop, PlatformRequest};
use ember_input::{Input, InputSink};
use ember_servers::{RenderingServer, WindowConfig};

use crate::backend::{StartGame, WindowAudio};
use crate::pictures::{GameSetup, Plan, Shoot, build_game_heard, plan};

/// A game, with what it says sent to the terminal after each frame.
pub struct Told<L> {
    game: L,
    printed: Rc<RefCell<Vec<String>>>,
}

impl<L: MainLoop> Told<L> {
    fn tell(&mut self) {
        for line in self.printed.borrow_mut().drain(..) {
            println!("{line}");
        }
        for warning in self.game.take_warnings() {
            eprintln!("warning: {warning}");
        }
        for error in self.game.take_errors() {
            eprintln!("error: {error}");
        }
    }
}

impl<L: MainLoop> MainLoop for Told<L> {
    fn init(&mut self) -> bool {
        let going = self.game.init();
        self.tell();
        going
    }
    fn process(&mut self, dt: f32) -> bool {
        self.game.process(dt)
    }
    fn physics_process(&mut self, fixed_dt: f32) {
        self.game.physics_process(fixed_dt);
    }
    fn draw(&mut self) {
        self.game.draw();
        self.tell();
    }
    fn finalize(&mut self) {
        self.game.finalize();
        self.tell();
    }
    fn resize(&mut self, width: f32, height: f32) {
        self.game.resize(width, height);
    }
    fn set_safe_insets(&mut self, insets: Insets) {
        self.game.set_safe_insets(insets);
    }
    fn take_requests(&mut self) -> Vec<PlatformRequest> {
        self.game.take_requests()
    }
}

impl<L: InputSink> InputSink for Told<L> {
    fn set_input(&mut self, input: Input) {
        self.game.set_input(input);
    }
}

/// What the window starts: the plan of a game, built once a renderer
/// exists.
struct Start {
    plan: Plan,
    classes: Arc<ClassDB>,
    seed: u32,
}

impl StartGame for Start {
    type Game<R: RenderingServer + 'static> = Told<ember_scene::SceneLoop<R, WindowAudio>>;

    fn start<R: RenderingServer + 'static>(self, renderer: R) -> Self::Game<R> {
        let printed = Rc::new(RefCell::new(Vec::new()));
        let setup = GameSetup {
            dir: &self.plan.dir,
            project: &self.plan.project,
            scene: &self.plan.scene,
            packed: &self.plan.packed,
            actions: self.plan.actions.as_ref(),
            size: (
                self.plan.project.window.width,
                self.plan.project.window.height,
            ),
            classes: &self.classes,
            seed: self.seed,
            // A person's saves go where the game's own do.
            saves: None,
            printed: &printed,
        };
        let audio = WindowAudio::new();
        match build_game_heard(&setup, renderer, audio, ember_script::LuaHost::with_assets) {
            Ok(game) => Told { game, printed },
            Err(why) => {
                // The window is open and has no game to show: say why
                // and end, as the player does for a game that fails.
                eprintln!("ember-editor: {why}");
                std::process::exit(1);
            }
        }
    }
}

/// The window a game asks for in its project file.
fn window_of(plan: &Plan) -> WindowConfig {
    let w = &plan.project.window;
    WindowConfig::new(plan.project.title(), w.width as i32, w.height as i32)
        .resizable(w.resizable)
        .high_dpi(w.high_dpi)
        .fullscreen(w.fullscreen)
}

/// Play `shoot`'s game in a window until it is closed. The exit code:
/// 1 when no window could be opened, so a script that started the game
/// does not take it for one that ran.
pub fn play(shoot: Shoot, classes: ClassDB) -> i32 {
    let plan = match plan(&shoot) {
        Ok(plan) => plan,
        Err((code, why)) => {
            eprintln!("ember-editor: {why}");
            return code;
        }
    };
    let mut classes = classes;
    ember_scene::register_builtin(&mut classes);
    ember_ui::register_classes(&mut classes);
    println!(
        "play: {} of {} ({}), in a {} window",
        plan.scene,
        plan.project.name,
        plan.dir.display(),
        shoot.backend.name()
    );
    let config = window_of(&plan);
    let start = Start {
        plan,
        classes: Arc::new(classes),
        seed: shoot.seed,
    };
    let backend = shoot.backend;
    match crate::backend::open_game_window(backend, config, start) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("ember-editor: {why}");
            // Asking a backend with no window for one is a bad command.
            if backend == crate::backend::Which::Headless {
                2
            } else {
                1
            }
        }
    }
}
