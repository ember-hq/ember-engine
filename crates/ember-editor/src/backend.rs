//! Which backend the tools play a game with (ADR-135).
//!
//! `play`, `render`, `test` and `perf` are written against
//! [`Backend`], and this is the one place that knows the backends by
//! name: `--backend <name>`, or the `EMBER_BACKEND` variable when the
//! option is not given, pick one of [`Which`], and [`with_backend!`]
//! runs a generic function with it. A new backend is a line in each.

pub use ember_render_macroquad::Macroquad;
pub use ember_servers::{Backend, Headless};

/// The variable that names the backend when `--backend` does not.
pub const ENV: &str = "EMBER_BACKEND";

/// A backend the tools can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Which {
    /// OpenGL through macroquad: what a player's window draws with.
    #[default]
    Macroquad,
    /// No GPU and no pictures: the game and its scripts run, nothing is
    /// drawn. For a machine with no display.
    Headless,
}

impl Which {
    pub const ALL: [Self; 2] = [Self::Macroquad, Self::Headless];

    pub fn name(self) -> &'static str {
        match self {
            Self::Macroquad => Macroquad::NAME,
            Self::Headless => Headless::NAME,
        }
    }

    /// Whether its pictures hold what was drawn.
    pub fn draws(self) -> bool {
        match self {
            Self::Macroquad => Macroquad::DRAWS,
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
    fn a_backend_is_found_by_its_name() {
        for which in Which::ALL {
            assert_eq!(Which::parse(which.name()), Ok(which));
        }
        assert_eq!(Which::default(), Which::Macroquad);
        assert!(Which::Macroquad.draws());
        assert!(!Which::Headless.draws());
    }

    #[test]
    fn an_unknown_name_says_which_exist() {
        let why = Which::parse("vulkan").unwrap_err();
        assert!(why.contains("vulkan"), "{why}");
        assert!(why.contains("macroquad, headless"), "{why}");
    }

    /// The door stays shut: the tools that play a game with no window
    /// name no backend, only [`Backend`]. A backend's name in one of
    /// them is a second set of tools in the making.
    #[test]
    fn the_tools_name_no_backend() {
        for (file, source) in [
            ("pictures.rs", include_str!("pictures.rs")),
            ("perf.rs", include_str!("perf.rs")),
            ("game_test.rs", include_str!("game_test.rs")),
        ] {
            for name in ["ember_render_macroquad", "MacroquadRenderer", "run_hidden("] {
                let found: Vec<_> = source
                    .lines()
                    .filter(|l| l.contains(name) && !l.contains("B::run_hidden("))
                    .collect();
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
