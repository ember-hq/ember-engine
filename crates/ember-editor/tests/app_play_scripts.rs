//! E7 (ADR-077) in the editor window, headless: Play runs scripts; what
//! they print and their errors fill the Output panel, cleared on each
//! run; F5 plays the game's main scene, F6 the open one; Play runs the
//! script view's unsaved text.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{EditorApp, EditorCommand, OutputPanel, build_app_tree, panel};
use ember_editor::play::OutputLine;
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_servers::{MockAudio, MockRenderer};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const PROJECT: &str = r#"(
    format: 1,
    name: "Scripted",
    slug: "scripted",
    window: (width: 320, height: 180),
    main_scene: "main.escene",
)"#;

fn scene(name: &str, script: &str) -> String {
    format!(
        r#"(format: 1, uid: "uid://{name}", nodes: [(name: "Root", class: "Node2D", script: "{script}")])"#
    )
}

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-play-scripts-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("game.eproject"), PROJECT).unwrap();
    std::fs::write(dir.join("main.escene"), scene("main", "scripts/main.luau")).unwrap();
    std::fs::write(
        dir.join("level.escene"),
        scene("level", "scripts/level.luau"),
    )
    .unwrap();
    std::fs::write(
        dir.join("scripts/main.luau"),
        "function ready(self)\n  print('main ready', 1)\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scripts/level.luau"),
        "function ready(self)\n  print('level ready')\nend\n\nfunction process(self, dt)\n  error('boom')\nend\n",
    )
    .unwrap();
    // The open scene is the level, not the main scene.
    let doc = Document::open_with(
        dir.join("level.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc).with_project(dir.clone(), "Scripted".into());
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    (e, dir)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn settle(e: &mut Editor) {
    for _ in 0..3 {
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
    settle(e);
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn texts(e: &Editor) -> Vec<String> {
    app(e).output.iter().map(|l| l.text().to_string()).collect()
}

#[test]
fn f6_plays_the_open_scene_with_its_script_and_output() {
    let (mut e, _dir) = editor();
    key(&mut e, Key::F6);
    assert!(app(&e).play_session().is_some(), "{}", app(&e).status);
    assert!(app(&e).play_session().unwrap().runs_scripts());
    let out = app(&e).output.clone();
    assert_eq!(out[0], OutputLine::Print("level ready".into()));
    assert!(
        out.iter()
            .any(|l| matches!(l, OutputLine::Error(m) if m.contains("boom"))),
        "{out:?}"
    );
    // An error opens the panel, which lists the lines.
    assert!(app(&e).show_output);
    let o = panel::<OutputPanel>(&e.tree).unwrap().clone();
    assert!(o.is_open(&e.tree));
    assert_eq!(o.labels.len(), app(&e).output.len());
    // The script stopped after its error: one error, not one a frame.
    let errors = |e: &Editor| {
        app(e)
            .output
            .iter()
            .filter(|l| matches!(l, OutputLine::Error(_)))
            .count()
    };
    settle(&mut e);
    assert_eq!(errors(&e), 1);
    key(&mut e, Key::F6);
    assert!(app(&e).play_session().is_none());
    assert!(!texts(&e).is_empty(), "the output stays after Stop");
    // Clear, then hide.
    app_mut(&mut e).request(EditorCommand::ClearOutput);
    settle(&mut e);
    assert!(app(&e).output.is_empty());
    app_mut(&mut e).request(EditorCommand::ToggleOutput);
    settle(&mut e);
    assert!(!panel::<OutputPanel>(&e.tree).unwrap().is_open(&e.tree));
}

#[test]
fn f5_plays_the_main_scene_and_unsaved_scripts() {
    let (mut e, _dir) = editor();
    key(&mut e, Key::F5);
    assert_eq!(app(&e).playing_scene.as_deref(), Some("main.escene"));
    assert_eq!(texts(&e), ["main ready\t1"]);
    key(&mut e, Key::F5);

    // The script view's unsaved text is what runs; the run clears the
    // output first.
    app_mut(&mut e).request(EditorCommand::OpenScriptFile("scripts/main.luau".into()));
    settle(&mut e);
    {
        let app = app_mut(&mut e);
        app.scripts[0].text = "function ready(self)\n  print('edited')\nend\n".into();
    }
    // Keep the editor's text in step (the view copies it back each frame).
    let editor = panel::<ember_editor::app::ScriptPanel>(&e.tree)
        .unwrap()
        .editor;
    e.tree
        .get_as_mut::<ember_ui::TextEdit>(editor)
        .unwrap()
        .set_text("function ready(self)\n  print('edited')\nend\n");
    app_mut(&mut e).request(EditorCommand::TogglePlay);
    settle(&mut e);
    assert_eq!(texts(&e), ["edited"]);
}
