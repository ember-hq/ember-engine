//! ADR-163: Play stops at a breakpoint and goes on, with the renderer
//! and the editor's thread free in between.

use ember_assets::AssetServer;
use ember_editor::debugging::{Debugging, Stop, Turn};
use ember_editor::{Document, PlaySession};
use ember_input::Input;
use ember_script::debug::{Breakpoint, Reason, Resume};
use ember_servers::{MockRenderer, RenderingServer};
use std::path::PathBuf;

const MAIN: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/main.luau"),
])"#;

/// `on_hit` is a signal handler, called on the frame after `process`.
const SCRIPT: &str = r#"signals = { "hit" }

function ready(self)
  self.count = 0
  self:connect(self, "hit", "on_hit")
end

function on_hit(self, by)
  local total = self.count + by
  self.count = total
end

function process(self, dt)
  self:emit("hit", 2)
end
"#;

fn document(name: &str) -> Document {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("ember-debug-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("game.eproject"),
        format!(
            r#"(format: 1, name: "Debug", slug: "{name}", window: (width: 320, height: 180), main_scene: "main.escene")"#
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.escene"), MAIN).unwrap();
    std::fs::write(dir.join("scripts/main.luau"), SCRIPT).unwrap();
    Document::open_with(
        dir.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap()
}

fn breakpoint(debugging: &Debugging, line: u32) {
    debugging.debugger().set_breakpoints(
        "scripts/main.luau",
        vec![Breakpoint {
            line,
            condition: None,
        }],
    );
}

fn start(
    debugging: &Debugging,
    rendering: &mut dyn RenderingServer,
    name: &str,
) -> Turn<PlaySession> {
    let doc = document(name);
    let debugger = debugging.debugger().clone();
    debugging
        .run(rendering, move |rendering| {
            PlaySession::start_debugged(&doc, None, rendering, Default::default(), Some(&debugger))
                .expect("starts")
        })
        .unwrap()
}

fn done<T>(turn: Turn<T>) -> T {
    match turn {
        Turn::Done(done) => done,
        Turn::Stopped(run) => panic!("stopped at {:?}", run.stop()),
    }
}

fn place(stop: &Stop) -> (u32, &str) {
    (stop.frames[0].line, stop.frames[0].function.as_str())
}

/// One frame of `play`, moved in and handed back.
fn frame(
    debugging: &Debugging,
    rendering: &mut dyn RenderingServer,
    mut play: PlaySession,
) -> Turn<PlaySession> {
    let classes = ember_scene::builtin_classes();
    debugging
        .run(rendering, move |rendering| {
            play.set_input(Input::default());
            play.frame(1.0 / 60.0, rendering, &classes);
            play
        })
        .unwrap()
}

#[test]
fn a_frame_stops_in_a_signal_handler_and_goes_on() {
    let debugging = Debugging::default();
    let mut rendering = MockRenderer::new();
    breakpoint(&debugging, 10);
    let mut play = done(start(&debugging, &mut rendering, "signal"));

    for frame_number in 0..3 {
        let mut run = match frame(&debugging, &mut rendering, play) {
            Turn::Stopped(run) => run,
            Turn::Done(_) => panic!("ran past the breakpoint"),
        };
        let stop = run.stop();
        assert_eq!(stop.reason, Reason::Breakpoint);
        assert_eq!(place(&stop).0, 10);
        assert!(
            stop.frames[0].locals.iter().any(|v| v.name == "total"),
            "{stop:?}"
        );

        // The editor's turn: it draws, and asks.
        rendering.begin_frame(rendering.viewport());
        rendering.end_frame();
        let count = run.eval(&mut rendering, 0, "self.count").unwrap();
        assert_eq!(count.value.value, (frame_number * 2).to_string());
        assert!(run.eval(&mut rendering, 0, "nothing.here").is_err());

        let run = match run.go(&mut rendering, Resume::Over) {
            Turn::Stopped(run) => run,
            Turn::Done(_) => panic!("a step ran to the end"),
        };
        assert_eq!(run.stop().reason, Reason::Step);
        assert_eq!(place(&run.stop()).0, 11);
        play = done(run.go(&mut rendering, Resume::Continue));
    }
}

#[test]
fn ready_stops_too_and_a_dropped_run_ends_the_script() {
    let debugging = Debugging::default();
    let mut rendering = MockRenderer::new();
    breakpoint(&debugging, 4);
    let run = match start(&debugging, &mut rendering, "ready") {
        Turn::Stopped(run) => run,
        Turn::Done(_) => panic!("ran past the breakpoint"),
    };
    assert_eq!(place(&run.stop()), (4, "ready"));
    // A second game starts and stops being while this one is stopped.
    let other = Debugging::default();
    drop(done(start(&other, &mut rendering, "other")));
    drop(run);
}
