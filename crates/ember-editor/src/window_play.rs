//! `ember-editor play <game> --window`: the game in a real window, for
//! a person to play, drawn by the backend `--backend` names.
//!
//! The game is built as the headless `play` builds it, so what is
//! played is what the pictures are taken of. What it prints, its
//! warnings and its errors go to the terminal as they come, and its
//! sound to the system's sound device (ADR-142), with either backend.
//! It saves where the game's own run does, so a person goes on with the
//! save they have.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use ember_assets::storage::Storage;
use ember_core::math::Insets;
use ember_core::{ClassDB, MainLoop, PlatformRequest};
use ember_input::{Input, InputSink};
use ember_servers::{AudioServer, RenderingServer, WindowConfig};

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
    saves: Storage,
}

impl Start {
    /// `plan`'s game, saving in the player's own folder for it, as
    /// `ember-player` and the editor's Play do.
    fn new(plan: Plan, classes: Arc<ClassDB>, seed: u32) -> Self {
        let saves = Storage::for_game(&plan.project.slug);
        Self {
            plan,
            classes,
            seed,
            saves,
        }
    }

    /// The game, drawn by `renderer` and heard through `audio`.
    fn build<R: RenderingServer, A: AudioServer>(
        self,
        renderer: R,
        audio: A,
    ) -> Result<Told<ember_scene::SceneLoop<R, A>>, String> {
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
            saves: Some(self.saves),
            printed: &printed,
        };
        let game = build_game_heard(&setup, renderer, audio, ember_script::LuaHost::with_assets)?;
        Ok(Told { game, printed })
    }
}

impl StartGame for Start {
    type Game<R: RenderingServer + 'static> = Told<ember_scene::SceneLoop<R, WindowAudio>>;

    fn start<R: RenderingServer + 'static>(self, renderer: R) -> Self::Game<R> {
        self.build(renderer, WindowAudio::new())
            .unwrap_or_else(|why| {
                // The window is open and has no game to show: say why
                // and end, as the player does for a game that fails.
                eprintln!("ember-editor: {why}");
                std::process::exit(1);
            })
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
    let start = Start::new(plan, Arc::new(classes), shoot.seed);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::{MockAudio, MockRenderer};
    use std::path::{Path, PathBuf};

    /// A folder of the test's own, gone when it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("ember-window-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A game that counts its runs: one more is saved when it closes.
    fn counting_game(dir: &Path) {
        for (file, text) in [
            (
                "game.eproject",
                r#"(format: 1, name: "Counting", slug: "ember-window-saves-test",
                    main_scene: "main.escene")"#,
            ),
            (
                "main.escene",
                r#"(format: 1, uid: "uid://window_saves_test", nodes: [(name: "Main", class: "Node", script: "main.luau")])"#,
            ),
            (
                "main.luau",
                r#"
local runs = 0
function ready(self)
    runs = storage.get("runs", 0)
end
function app_quit(self)
    storage.set("runs", runs + 1)
end
"#,
            ),
        ] {
            std::fs::write(dir.join(file), text).unwrap();
        }
    }

    fn start(dir: &Path) -> Start {
        let shoot = Shoot::parse(false, &[dir.display().to_string(), "--window".into()]).unwrap();
        let plan = plan(&shoot).map_err(|(_, why)| why).unwrap();
        let mut classes = ClassDB::default();
        ember_scene::register_builtin(&mut classes);
        ember_ui::register_classes(&mut classes);
        Start::new(plan, Arc::new(classes), 1)
    }

    /// One run in a window, opened and closed.
    fn run(dir: &Path, saves: &Storage) {
        let mut start = start(dir);
        start.saves = saves.clone();
        let mut game = start.build(MockRenderer::new(), MockAudio::new()).unwrap();
        game.process(1.0 / 60.0);
        // The close button, as the window tells it.
        let mut closing = Input::default();
        closing.app.quitting = true;
        game.set_input(closing);
        game.process(1.0 / 60.0);
        game.finalize();
    }

    #[test]
    fn a_save_is_there_the_next_time_the_window_opens() {
        let game = Folder::new("game");
        let saves = Folder::new("saves");
        counting_game(&game.0);
        let store = Storage::in_dir("ember-window-saves-test", &saves.0);
        for runs in 1..=3 {
            run(&game.0, &store);
            let saved = std::fs::read_to_string(saves.0.join("runs.ron")).unwrap();
            assert_eq!(saved.trim(), format!("Int({runs})"));
        }
    }

    #[test]
    fn a_person_plays_with_the_saves_they_have() {
        let game = Folder::new("slug");
        counting_game(&game.0);
        let theirs = Storage::for_game("ember-window-saves-test");
        assert_eq!(start(&game.0).saves.dir(), theirs.dir());
    }
}
