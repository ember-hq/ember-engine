//! `cargo run -p ember-editor -- path/to/scene.escene [--print]`
//!
//! The editor with the built-in node library (ADR-069).
//! A game opens its own scenes through `ember_editor::run` (ADR-039).

fn main() {
    ember_editor::run(ember_editor::EditorConfig::from_args(
        ember_scene::builtin_classes(),
    ));
}
