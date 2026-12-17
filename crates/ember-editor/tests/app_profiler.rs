//! D3 (ADR-099) in the editor window, headless: the Profiler tab times
//! the playing game and names its slowest script; closing it stops the
//! timing it started.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{EditorApp, EditorCommand, ProfilerPanel, build_app_tree, panel};
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_servers::{MockAudio, MockRenderer};
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const PROJECT: &str =
    r#"(format: 1, name: "Profiled", slug: "profiled", main_scene: "main.escene")"#;
const MAIN: &str = r#"(format: 1, uid: "uid://main", nodes: [
    (name: "Root", class: "Node2D", script: "scripts/fast.luau"),
    (name: "Crowd", class: "Node2D", parent: ".", script: "scripts/slow.luau"),
])"#;
const FAST: &str = "function process(self, dt) self.n = (self.n or 0) + 1 end\n";
const SLOW: &str = "function process(self, dt)\n  local x = 0\n  for i = 1, 100000 do x += i % 7 end\n  self.x = x\nend\n";

fn editor() -> Editor {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-profiler-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("game.eproject"), PROJECT).unwrap();
    std::fs::write(dir.join("main.escene"), MAIN).unwrap();
    std::fs::write(dir.join("scripts/fast.luau"), FAST).unwrap();
    std::fs::write(dir.join("scripts/slow.luau"), SLOW).unwrap();
    let doc = Document::open_with(
        dir.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc).with_project(dir, "Profiled".into());
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    frames(&mut e, 3);
    e
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn frames(e: &mut Editor, n: usize) {
    for _ in 0..n {
        step(e, Input::default());
    }
}

fn key(e: &mut Editor, k: Key) {
    step(
        e,
        Input {
            keys_pressed: vec![k],
            keys_down: vec![k],
            ..Input::default()
        },
    );
    frames(e, 3);
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn label(e: &Editor, id: ember_scene::NodeId) -> String {
    e.tree
        .get_as::<ember_ui::Label>(id)
        .map(|l| l.text.clone())
        .unwrap_or_default()
}

#[test]
fn the_profiler_tab_names_the_playing_games_slowest_script() {
    let mut e = editor();
    app_mut(&mut e).request(EditorCommand::ToggleProfiler);
    frames(&mut e, 2);
    assert!(app(&e).profiler_shown());
    let p = panel::<ProfilerPanel>(&e.tree).unwrap().clone();
    assert!(e.tree.get(p.panel).unwrap().visible());
    assert!(label(&e, p.summary).contains("Play the game"));

    key(&mut e, Key::F5);
    assert!(app(&e).is_playing(), "{}", app(&e).status);
    frames(&mut e, 20);
    let play = app(&e).play_session().unwrap();
    assert!(play.tree().profiling());
    let f = play.profile().clone();
    assert_eq!(
        f.slowest().unwrap().path,
        "scripts/slow.luau",
        "{}",
        f.summary()
    );
    assert!(f.draw_ms >= 0.0 && f.nodes == 2, "{f:?}");
    assert!(
        label(&e, p.summary).contains("fps"),
        "{}",
        label(&e, p.summary)
    );
    assert!(
        label(&e, p.scripts[0]).starts_with("scripts/slow.luau"),
        "{}",
        label(&e, p.scripts[0])
    );
    assert!(label(&e, p.values[0]).ends_with(" ms"));

    // Hiding the tab stops the timing it started.
    app_mut(&mut e).request(EditorCommand::ToggleProfiler);
    frames(&mut e, 2);
    assert!(!app(&e).profiler_shown());
    assert!(!app(&e).play_session().unwrap().tree().profiling());
    // The tab is heard while playing, and the other tabs take its place.
    app_mut(&mut e).request(EditorCommand::ToggleProfiler);
    frames(&mut e, 2);
    assert!(app(&e).profiler_shown());
    app_mut(&mut e).request(EditorCommand::ToggleConsole);
    frames(&mut e, 2);
    assert!(app(&e).console_shown() && !app(&e).profiler_shown());
}
