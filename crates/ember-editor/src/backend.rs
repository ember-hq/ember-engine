//! Which backend the tools play a game with (ADR-135).
//!
//! `play`, `render`, `test` and `perf` are written against
//! [`Backend`], and this is the one place that knows the backends by
//! name: `--backend <name>`, or the `EMBER_BACKEND` variable when the
//! option is not given, pick one of [`Which`], and [`with_backend!`]
//! runs a generic function with it. A new backend is a line in each.

pub use ember_host_winit::Winit;
pub use ember_render_macroquad::Macroquad;
pub use ember_render_wgpu::Wgpu;
pub use ember_servers::{Backend, Headless};

/// The variable that names the backend when `--backend` does not.
pub const ENV: &str = "EMBER_BACKEND";

/// What opens the editor's own window (ADR-136): winit's, drawn with
/// wgpu (ADR-146). It is named here and nowhere else in the editor.
pub type WindowHost = Winit;

/// What draws in that window.
pub type WindowRenderer = <WindowHost as ember_servers::Host>::Renderer;

/// What plays the editor's sounds, and a game's in Play: the system's
/// sound device (ADR-142), silent where there is none.
pub type WindowAudio = ember_audio_cpal::CpalAudio;

/// Open a window and run what `make` builds in it, until it ends.
/// `make` is called once the window can be drawn in. With no window to
/// open, the reason is printed and the program ends with exit code 1.
pub fn open_window<L>(
    config: ember_servers::WindowConfig,
    make: impl FnOnce(WindowRenderer, WindowAudio) -> L + 'static,
) where
    L: ember_core::MainLoop + ember_input::InputSink + 'static,
{
    use ember_servers::Host;
    if let Err(why) = WindowHost::run(config, move |renderer| make(renderer, WindowAudio::new())) {
        eprintln!("ember-editor: {why}");
        std::process::exit(1);
    }
}

/// A game that can be started with whichever renderer its window has.
pub trait StartGame: 'static {
    type Game<R: ember_servers::RenderingServer + 'static>: ember_core::MainLoop
        + ember_input::InputSink
        + 'static;

    /// Called once, when the window is open and can be drawn in.
    fn start<R: ember_servers::RenderingServer + 'static>(self, renderer: R) -> Self::Game<R>;
}

/// Open a window of the backend `which` names and run `game` in it,
/// until it ends: macroquad's window, or a winit window drawn with wgpu
/// (ADR-139). The headless backend has none.
pub fn open_game_window(
    which: Which,
    config: ember_servers::WindowConfig,
    game: impl StartGame,
) -> Result<(), String> {
    use ember_servers::Host;
    match which {
        Which::Macroquad => Macroquad::run(config, move |renderer| game.start(renderer)),
        Which::Wgpu => Winit::run(config, move |renderer| game.start(renderer)),
        Which::Headless => Err("the headless backend opens no window".into()),
    }
}

/// A backend the tools can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Which {
    /// OpenGL through macroquad: what the web still draws with. Its
    /// pictures are kept until the web has moved (ADR-145).
    Macroquad,
    /// The system's own graphics API through wgpu (ADR-139): what a
    /// desktop game and the editor draw with. Its pictures need no
    /// window and no display.
    #[default]
    Wgpu,
    /// No GPU and no pictures: the game and its scripts run, nothing is
    /// drawn. For a machine with no display.
    Headless,
}

impl Which {
    pub const ALL: [Self; 3] = [Self::Macroquad, Self::Wgpu, Self::Headless];

    pub fn name(self) -> &'static str {
        match self {
            Self::Macroquad => Macroquad::NAME,
            Self::Wgpu => Wgpu::NAME,
            Self::Headless => Headless::NAME,
        }
    }

    /// Whether its pictures hold what was drawn.
    pub fn draws(self) -> bool {
        match self {
            Self::Macroquad => Macroquad::DRAWS,
            Self::Wgpu => Wgpu::DRAWS,
            Self::Headless => Headless::DRAWS,
        }
    }

    /// From a name, as `--backend` takes it.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|b| b.name() == name)
            .ok_or_else(|| {
                let known: Vec<_> = Self::ALL.iter().map(|b| b.name()).collect();
                format!(
                    "--backend {name}: not a backend (one of {})",
                    known.join(", ")
                )
            })
    }

    /// What [`ENV`] names; the default when it is not set or empty.
    pub fn from_env() -> Result<Self, String> {
        match std::env::var(ENV) {
            Ok(name) if !name.trim().is_empty() => {
                Self::parse(name.trim()).map_err(|e| format!("{ENV}: {e}"))
            }
            _ => Ok(Self::default()),
        }
    }
}

/// Run `$body` with the type `$b` being the backend `$which` names:
/// `with_backend!(which, B => play::<B>(args))`.
#[macro_export]
macro_rules! with_backend {
    ($which:expr, $b:ident => $body:expr) => {
        match $which {
            $crate::backend::Which::Macroquad => {
                type $b = $crate::backend::Macroquad;
                $body
            }
            $crate::backend::Which::Wgpu => {
                type $b = $crate::backend::Wgpu;
                $body
            }
            $crate::backend::Which::Headless => {
                type $b = $crate::backend::Headless;
                $body
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editors_window_draws_with_wgpu() {
        assert_eq!(<WindowHost as ember_servers::Host>::NAME, "wgpu");
    }

    #[test]
    fn a_backend_is_found_by_its_name() {
        for which in Which::ALL {
            assert_eq!(Which::parse(which.name()), Ok(which));
        }
        assert_eq!(Which::default(), Which::Wgpu);
        assert!(Which::Macroquad.draws());
        assert!(Which::Wgpu.draws());
        assert!(!Which::Headless.draws());
    }

    #[test]
    fn an_unknown_name_says_which_exist() {
        let why = Which::parse("vulkan").unwrap_err();
        assert!(why.contains("vulkan"), "{why}");
        assert!(why.contains("macroquad, wgpu, headless"), "{why}");
    }

    /// Every `.rs` file under `dir`, with its text.
    fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path.display().to_string(), text));
            }
        }
    }

    /// The doors stay shut (ADR-135, ADR-136): this file is the only
    /// one in the editor that names a backend or a host. Its name in
    /// another file is a second editor in the making.
    #[test]
    fn only_this_file_names_a_backend() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&src, &mut files);
        assert!(files.len() > 50, "the editor's sources were not found");
        // Written in pieces, so this file's own test does not match.
        let names = [
            concat!("ember_render_", "macroquad"),
            concat!("ember_audio_", "macroquad"),
            concat!("ember_audio_", "cpal"),
            concat!("Cpal", "Audio"),
            concat!("Macroquad", "Renderer"),
            concat!("Macroquad", "Audio"),
            concat!("macroquad", "::"),
            concat!("ember_render_", "wgpu"),
            concat!("ember_host_", "winit"),
            concat!("winit", "::"),
            concat!("Wgpu", "Renderer"),
            concat!("wgpu", "::"),
        ];
        for (file, text) in &files {
            if file.ends_with("src/backend.rs") || file.ends_with("src\\backend.rs") {
                continue;
            }
            for name in names {
                let found: Vec<_> = text.lines().filter(|l| l.contains(name)).collect();
                assert!(found.is_empty(), "{file} names {name}: {found:?}");
            }
        }
    }

    #[test]
    fn the_macro_gives_the_named_type() {
        fn name<B: Backend>() -> &'static str {
            B::NAME
        }
        for which in Which::ALL {
            assert_eq!(with_backend!(which, B => name::<B>()), which.name());
        }
    }
}
