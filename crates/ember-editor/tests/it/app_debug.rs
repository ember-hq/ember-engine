//! ADR-163 in the editor window, headless: F5 stops at a breakpoint, the
//! panel says where and what, F10 steps and F5 goes on.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::molecules::ListRow;
use ember_editor::app::{EditorApp, EditorCommand, FileOp, build_app_tree};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_script::debug::{Breakpoint, Reason};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use std::path::PathBuf;

type Editor = SceneLoop<MockRenderer, MockAudio>;

const SCRIPT: &str = r#"export = { speed = 3 }
function ready(self)
  self.total = 0
end
function process(self, dt)
  local gain = self.speed * 2
  self.total += gain
  print(self.total)
end
"#;

fn editor(name: &str) -> Editor {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("ember-app-debug-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("game.eproject"),
        format!(
            r#"(format: 1, name: "Debug", slug: "{name}", window: (width: 320, height: 180), main_scene: "main.escene")"#
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("main.escene"),
        r#"(format: 1, uid: "uid://main", nodes: [(name: "Root", class: "Node2D", script: "scripts/main.luau")])"#,
    )
    .unwrap();
    std::fs::write(dir.join("scripts/main.luau"), SCRIPT).unwrap();
    let doc = Document::open_with(
        dir.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc).with_project(dir, "Debug".into());
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    for _ in 0..3 {
        frame(&mut e, None);
    }
    e
}

fn frame(e: &mut Editor, key: Option<Key>) {
    let mut input = Input::default();
    if let Some(key) = key {
        input.keys_pressed.push(key);
        input.keys_down.push(key);
    }
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn shift_f5(e: &mut Editor) {
    let input = Input {
        keys_pressed: vec![Key::F5],
        keys_down: vec![Key::F5, Key::LeftShift],
        ..Input::default()
    };
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn app(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    let id = find::<EditorApp>(e, root).expect("the app");
    e.tree
        .get_mut(id)
        .unwrap()
        .as_any_mut()
        .downcast_mut()
        .unwrap()
}

fn find<T: ember_scene::Node>(e: &mut Editor, at: NodeId) -> Option<NodeId> {
    if e.tree.get_as::<T>(at).is_some() {
        return Some(at);
    }
    let children = e.tree.children(at).to_vec();
    children.into_iter().find_map(|c| find::<T>(e, c))
}

/// Every label, button and row under the root.
fn words(e: &Editor, at: NodeId, out: &mut Vec<String>) {
    if let Some(l) = e.tree.get_as::<Label>(at) {
        out.push(l.text.clone());
    }
    if let Some(b) = e.tree.get_as::<Button>(at) {
        out.push(b.text.clone());
    }
    if let Some(r) = e.tree.get_as::<ListRow>(at) {
        out.push(format!("{} = {}", r.text, r.value));
    }
    for &c in e.tree.children(at) {
        words(e, c, out);
    }
}

fn shown(e: &Editor) -> Vec<String> {
    let mut out = Vec::new();
    words(e, e.tree.root().unwrap(), &mut out);
    out
}

/// The Script view's code is on screen.
fn shows_script(e: &Editor) -> bool {
    fn code(e: &Editor, at: NodeId) -> bool {
        let shown = e
            .tree
            .get_as::<TextEdit>(at)
            .is_some_and(|t| t.text().contains("function process"));
        shown && visible(e, at) || e.tree.children(at).iter().any(|&c| code(e, c))
    }
    code(e, e.tree.root().unwrap())
}

/// Neither the node nor anything above it is hidden.
fn visible(e: &Editor, at: NodeId) -> bool {
    e.tree.get(at).is_some_and(|n| n.visible()) && e.tree.parent(at).is_none_or(|p| visible(e, p))
}

/// Click the button that says `text`.
fn click(e: &mut Editor, text: &str) {
    fn button(e: &Editor, at: NodeId, text: &str) -> Option<NodeId> {
        let named = e.tree.get_as::<Button>(at).is_some_and(|b| b.text == text);
        if named && visible(e, at) {
            return Some(at);
        }
        e.tree.children(at).iter().find_map(|&c| button(e, c, text))
    }
    let id = button(e, e.tree.root().unwrap(), text).expect(text);
    let root = e.tree.root().unwrap();
    let ui = find::<UiRoot>(e, root).expect("the UI root");
    let ui = e.tree.get_as::<UiRoot>(ui).unwrap();
    let rect = ui.registry().cast(e.tree.get(id).unwrap()).unwrap().rect();
    for (pressed, down, released) in [(true, true, false), (false, false, true)] {
        e.set_input(Input {
            mouse_pos: glam::Vec2::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0),
            mouse_left_pressed: pressed,
            mouse_left_down: down,
            mouse_left_released: released,
            ..Input::default()
        });
        e.process(1.0 / 60.0);
        e.draw();
    }
    frame(e, None);
}

fn line(e: &mut Editor) -> Option<u32> {
    app(e).debug_stop().map(|s| s.frames[0].line)
}

fn at(line: u32) -> Vec<Breakpoint> {
    vec![Breakpoint {
        line,
        condition: None,
    }]
}

#[test]
fn f5_stops_f10_steps_f5_goes_on_and_f5_stops_play() {
    let mut e = editor("keys");
    app(&mut e).set_breakpoints("scripts/main.luau", at(7));
    app(&mut e).add_watch("self.total + gain");
    frame(&mut e, Some(Key::F5));
    frame(&mut e, None);
    frame(&mut e, None);
    assert_eq!(line(&mut e), Some(7));
    assert!(app(&mut e).is_playing());
    let words = shown(&e);
    for wanted in [
        "Breakpoint",
        "Variables",
        "process = main:7",
        "gain = 6",
        "self.total + gain = 6",
    ] {
        assert!(
            words.iter().any(|w| w.trim().ends_with(wanted)),
            "{wanted} in {words:?}"
        );
    }
    // Nothing runs while stopped.
    for _ in 0..5 {
        frame(&mut e, None);
    }
    assert_eq!(line(&mut e), Some(7));

    frame(&mut e, Some(Key::F10));
    assert_eq!(line(&mut e), Some(8));
    let stop = app(&mut e).debug_stop().unwrap();
    assert_eq!(stop.reason, Reason::Step);

    frame(&mut e, Some(Key::F5));
    // The next frame stops again, one turn further.
    frame(&mut e, None);
    assert_eq!(line(&mut e), Some(7));
    let mut rendering = MockRenderer::new();
    let total = app(&mut e)
        .debug_eval(0, "self.total", &mut rendering)
        .unwrap();
    assert_eq!(total.value.value, "6");

    app(&mut e).set_breakpoints("scripts/main.luau", Vec::new());
    frame(&mut e, Some(Key::F5));
    for _ in 0..3 {
        frame(&mut e, None);
    }
    assert_eq!(line(&mut e), None);
    assert!(app(&mut e).is_playing());
    assert!(!shown(&e).iter().any(|w| w == "Variables"));
    assert!(!shows_script(&e), "the game has its view back");
    frame(&mut e, Some(Key::F5));
    assert!(!app(&mut e).is_playing());
}

#[test]
fn stopping_play_in_the_middle_of_a_frame() {
    let mut e = editor("stop");
    app(&mut e).set_breakpoints("scripts/main.luau", at(3));
    frame(&mut e, Some(Key::F5));
    frame(&mut e, None);
    assert_eq!(line(&mut e), Some(3), "ready stops");
    // The stopped line is in front, over the game.
    assert!(shows_script(&e), "{:?}", shown(&e));
    // Shift+F5 stops, as while playing.
    shift_f5(&mut e);
    frame(&mut e, None);
    assert!(!app(&mut e).is_playing());
    // Halting it is nobody's mistake, and nothing says it is stopped.
    let words = shown(&e);
    assert!(
        !words
            .iter()
            .any(|w| w.contains("stopped by the debugger") || w.starts_with("Stopped at")),
        "{words:?}"
    );
    // And again: the breakpoint is kept.
    frame(&mut e, Some(Key::F5));
    frame(&mut e, None);
    assert_eq!(line(&mut e), Some(3));
}

#[test]
fn the_panels_buttons_work_with_the_script_in_front() {
    let mut e = editor("buttons");
    app(&mut e).set_breakpoints("scripts/main.luau", at(7));
    frame(&mut e, Some(Key::F5));
    frame(&mut e, None);
    frame(&mut e, None);
    assert!(shows_script(&e));
    click(&mut e, "Over");
    assert_eq!(line(&mut e), Some(8));
    app(&mut e).set_breakpoints("scripts/main.luau", Vec::new());
    click(&mut e, "Continue");
    frame(&mut e, None);
    assert_eq!(line(&mut e), None);
    assert!(!shows_script(&e), "the game has its view back");
}

#[test]
fn a_deleted_script_takes_its_breakpoints_with_it() {
    let mut e = editor("deleted");
    app(&mut e).set_breakpoints("scripts/main.luau", at(6));
    app(&mut e).set_breakpoints("scripts_old.luau", at(1));
    app(&mut e).request(EditorCommand::File(FileOp::Delete("scripts".into())));
    frame(&mut e, None);
    let left: Vec<String> = app(&mut e).breakpoints().into_keys().collect();
    assert_eq!(left, ["scripts_old.luau"]);
}

#[test]
fn a_folded_function_opens_when_a_breakpoint_stops_in_it() {
    let mut e = editor("folded");
    app(&mut e).request(EditorCommand::OpenScriptFile("scripts/main.luau".into()));
    frame(&mut e, None);
    frame(&mut e, None);
    let root = e.tree.root().unwrap();
    let code = find::<TextEdit>(&mut e, root).unwrap();
    let folded = |e: &Editor| e.tree.get_as::<TextEdit>(code).unwrap().folded();
    for line in [2, 5] {
        assert!(e.tree.get_as_mut::<TextEdit>(code).unwrap().fold(line));
    }
    assert_eq!(folded(&e), [1, 4]);
    app(&mut e).set_breakpoints("scripts/main.luau", at(7));
    frame(&mut e, Some(Key::F5));
    for _ in 0..3 {
        frame(&mut e, None);
    }
    assert_eq!(line(&mut e), Some(7));
    assert_eq!(folded(&e), [1], "the other stays folded");
}

#[test]
fn escape_with_several_cursors_stays_in_the_script() {
    let mut e = editor("cursors");
    frame(&mut e, Some(Key::F5));
    app(&mut e).request(EditorCommand::OpenScriptFile("scripts/main.luau".into()));
    for _ in 0..3 {
        frame(&mut e, None);
    }
    let root = e.tree.root().unwrap();
    let code = find::<TextEdit>(&mut e, root).unwrap();
    let edit = |e: &mut Editor| e.tree.get_as_mut::<TextEdit>(code).unwrap().carets().len();
    assert!(shows_script(&e));
    e.tree
        .get_as_mut::<TextEdit>(code)
        .unwrap()
        .add_cursor(false);
    frame(&mut e, Some(Key::Escape));
    assert_eq!((edit(&mut e), shows_script(&e)), (1, true));
    frame(&mut e, Some(Key::Escape));
    assert!(!shows_script(&e), "then back to the game");
}
