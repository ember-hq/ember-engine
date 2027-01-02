//! E5 (ADR-075) in the editor window, headless: a script opened from
//! the inspector and the Project tab, typed into with auto-indent, its
//! compile error shown on its line, saved with Ctrl+S, find, a change
//! made outside taken in, tabs, and the guard on unsaved scripts.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::script_view::ProblemRow;
use ember_editor::app::{
    Action, EditorApp, EditorCommand, FileOp, Inspector, ScriptPanel, build_app_tree, panel,
};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const LEVEL: &str = r#"(
    format: 1,
    uid: "uid://level",
    nodes: [
        (name: "Level", class: "Node2D"),
        (name: "Door", class: "Area2D", parent: ".", script: "scripts/door.luau"),
    ],
)"#;

const DOOR: &str = "export = { speed = 2 }\n\nfunction ready(self)\nend\n";

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-script-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("level.escene"), LEVEL).unwrap();
    std::fs::write(dir.join("scripts/door.luau"), DOOR).unwrap();
    std::fs::write(dir.join("scripts/util.luau"), "local M = {}\nreturn M\n").unwrap();
    let doc = Document::open_with(
        dir.join("level.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut app = EditorApp::new(doc);
    app.scene_root = Some(dir.clone());
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    idle(&mut e);
    (e, dir)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn idle(e: &mut Editor) {
    step(e, Input::default());
}

fn settle(e: &mut Editor) {
    for _ in 0..3 {
        idle(e);
    }
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap()
}

fn view(e: &Editor) -> ScriptPanel {
    panel::<ScriptPanel>(&e.tree).unwrap().clone()
}

fn code(e: &Editor) -> &TextEdit {
    let id = view(e).editor;
    e.tree.get_as::<TextEdit>(id).unwrap()
}

fn command(e: &mut Editor, c: EditorCommand) {
    app_mut(e).request(c);
    settle(e);
}

#[track_caller]
fn click(e: &mut Editor, id: NodeId) {
    let r = e.tree.get_as::<Button>(id).unwrap().rect();
    assert!(r.w > 0.0, "laid out");
    click_at(e, Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0));
}

fn click_at(e: &mut Editor, pos: Vec2) {
    for (pressed, down, released) in [(true, true, false), (false, false, true)] {
        step(
            e,
            Input {
                mouse_pos: pos,
                mouse_left_pressed: pressed,
                mouse_left_down: down,
                mouse_left_released: released,
                ..Input::default()
            },
        );
    }
    settle(e);
}

fn keys(e: &mut Editor, down: &[Key], pressed: &[Key]) {
    let mut keys_down = down.to_vec();
    keys_down.extend_from_slice(pressed);
    step(
        e,
        Input {
            keys_down,
            keys_pressed: pressed.to_vec(),
            ..Input::default()
        },
    );
    settle(e);
}

fn type_text(e: &mut Editor, text: &str) {
    step(
        e,
        Input {
            chars_typed: text.chars().collect(),
            ..Input::default()
        },
    );
    settle(e);
}

#[test]
fn edit_check_save_and_find() {
    let (mut e, dir) = editor();
    // The inspector's Open on a scripted node.
    let root = e.tree.root().unwrap();
    {
        let app = e.tree.get_as_mut::<EditorApp>(root).unwrap();
        let door = app.doc.find("Door").unwrap();
        app.select(Some(door));
    }
    settle(&mut e);
    let open = panel::<Inspector>(&e.tree)
        .unwrap()
        .action_button(&Action::Open)
        .unwrap();
    click(&mut e, open);
    assert!(app(&e).script_view);
    assert!(view(&e).is_open(&e.tree));
    assert_eq!(code(&e).text(), DOOR);
    assert_eq!(
        view(&e).shown.files,
        [("scripts/door.luau".to_string(), false)]
    );

    // Typed at the end of `function ready(self)`: Enter indents.
    let editor = view(&e).editor;
    e.tree
        .get_as_mut::<TextEdit>(editor)
        .unwrap()
        .set_caret(2, 99);
    keys(&mut e, &[], &[Key::Enter]);
    type_text(&mut e, "print(");
    assert!(
        code(&e)
            .text()
            .contains("function ready(self)\n  print(\nend")
    );
    assert!(app(&e).scripts[0].is_dirty());
    assert!(view(&e).shown.files[0].1, "the tab says unsaved");
    // The compile error is on its line.
    assert!(!app(&e).script_error.is_empty(), "an open call is an error");
    assert!(!code(&e).errors.is_empty());
    // The strip under it says so, and a click on it shows that line.
    let strip = view(&e).error;
    let row = e.tree.get_as::<ProblemRow>(strip).unwrap();
    assert!(!row.text().is_empty() && row.base().visible);
    let line = row.line().unwrap();
    let r = row.rect();
    let here = code(&e).caret();
    let at = e.tree.get_as_mut::<TextEdit>(editor).unwrap();
    at.set_caret(0, 0);
    click_at(&mut e, Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0));
    assert_eq!(code(&e).caret().0 + 1, line);
    let at = e.tree.get_as_mut::<TextEdit>(editor).unwrap();
    at.set_caret(here.0, here.1);
    // Typing into the code does not reach the editor's shortcuts.
    type_text(&mut e, "1)");
    assert!(app(&e).script_error.is_empty(), "{}", app(&e).script_error);
    assert!(code(&e).errors.is_empty());

    // Ctrl+S writes the script, not the scene.
    keys(&mut e, &[Key::LeftControl], &[Key::S]);
    let saved = std::fs::read_to_string(dir.join("scripts/door.luau")).unwrap();
    assert!(saved.contains("  print(1)"));
    assert!(!app(&e).scripts[0].is_dirty());
    // Ctrl+Z undoes the typing in the code.
    keys(&mut e, &[Key::LeftControl], &[Key::Z]);
    assert!(!code(&e).text().contains("print(1)"));

    // Find.
    command(&mut e, EditorCommand::FindInScript("speed".into()));
    assert_eq!(code(&e).caret(), (0, 16), "after the match");

    // Back to the scene: the preview is in front again.
    command(&mut e, EditorCommand::ViewScene);
    assert!(!view(&e).is_open(&e.tree));
    command(&mut e, EditorCommand::ViewScript);
    assert!(view(&e).is_open(&e.tree));
}

#[test]
fn tabs_outside_changes_and_unsaved_guard() {
    let (mut e, dir) = editor();
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/door.luau".into()),
    );
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/util.luau".into()),
    );
    assert_eq!(view(&e).tabs.len(), 2);
    assert_eq!(app(&e).script_current, 1);
    assert!(code(&e).text().starts_with("local M"));
    // A tab click shows the other file.
    let first = view(&e).tabs[0].0;
    click(&mut e, first);
    assert_eq!(code(&e).text(), DOOR);

    // Changed outside while unchanged here: taken in.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(dir.join("scripts/door.luau"), "export = { speed = 5 }\n").unwrap();
    for _ in 0..70 {
        idle(&mut e);
    }
    assert_eq!(code(&e).text(), "export = { speed = 5 }\n");
    assert!(app(&e).status.contains("reloaded"), "{}", app(&e).status);

    // Unsaved: × asks once, then closes.
    type_text(&mut e, "x");
    let close = view(&e).tabs[0].1;
    click(&mut e, close);
    assert_eq!(view(&e).tabs.len(), 2, "kept: {}", app(&e).status);
    let close = view(&e).tabs[0].1;
    click(&mut e, close);
    assert_eq!(view(&e).tabs.len(), 1);
    assert!(code(&e).text().starts_with("local M"));
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts/door.luau")).unwrap(),
        "export = { speed = 5 }\n",
        "closing without saving leaves the file"
    );
}

/// ADR-130: a note opens rendered, its wikilink opens the other note,
/// Edit shows its text; a picture opens in its tab.
#[test]
fn a_note_reads_rendered_follows_its_links_and_a_picture_opens() {
    use ember_editor::app::help_view::PageView;
    use ember_editor::app::image_view::PixelImage;
    use ember_editor::help::markdown::Block;
    let (mut e, dir) = editor();
    std::fs::create_dir_all(dir.join("notes/deep")).unwrap();
    std::fs::write(
        dir.join("notes/Home.md"),
        "---\ntitle: Home\n---\n# Home\n\nSee [[Plan#Steps]].\n\n![[pixel.png]]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("notes/deep/Plan.md"),
        "# Plan\n\n## Steps\n\n- [ ] one\n",
    )
    .unwrap();
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test_fixtures/pixel.png"),
        dir.join("notes/pixel.png"),
    )
    .unwrap();

    command(
        &mut e,
        EditorCommand::OpenScriptFile("notes/Home.md".into()),
    );
    let v = view(&e);
    assert!(e.tree.get(v.note_scroll).unwrap().visible(), "rendered");
    assert!(!e.tree.get(v.editor).unwrap().visible(), "no code editor");
    let page = e.tree.get_as::<PageView>(v.note).unwrap();
    assert!(matches!(page.blocks()[0], Block::Properties(_)));
    assert!(
        page.blocks()
            .iter()
            .any(|b| matches!(b, Block::Image { .. })),
        "{:?}",
        page.blocks()
    );

    // The wikilink finds the note in another folder.
    command(
        &mut e,
        EditorCommand::FollowNoteLink("[[Plan#Steps]]".into()),
    );
    assert_eq!(view(&e).tabs.len(), 2);
    assert_eq!(
        app(&e).scripts[app(&e).script_current].path,
        "notes/deep/Plan.md"
    );

    // Edit: the text, in the code editor, not checked as Luau.
    command(&mut e, EditorCommand::ToggleNoteText);
    let v = view(&e);
    assert!(e.tree.get(v.editor).unwrap().visible());
    assert!(!e.tree.get(v.note_scroll).unwrap().visible());
    assert!(code(&e).text().starts_with("# Plan"));
    assert!(code(&e).errors.is_empty());
    command(&mut e, EditorCommand::ToggleNoteText);
    assert!(e.tree.get(view(&e).note_scroll).unwrap().visible());

    // A link that leads nowhere says so.
    command(&mut e, EditorCommand::FollowNoteLink("[[Nowhere]]".into()));
    assert_eq!(view(&e).tabs.len(), 2);

    // A picture: its own tab, drawn true.
    command(
        &mut e,
        EditorCommand::OpenScriptFile("notes/pixel.png".into()),
    );
    let v = view(&e);
    assert_eq!(v.tabs.len(), 3);
    assert!(e.tree.get(v.picture_box).unwrap().visible());
    let img = e.tree.get_as::<PixelImage>(v.picture).unwrap();
    assert!(img.picture().is_some());
}

/// A script renamed in the Project tab is saved under its new name: the
/// open tab follows it, by its own rename or its folder's.
#[test]
fn an_open_script_follows_its_rename() {
    let (mut e, dir) = editor();
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/door.luau".into()),
    );
    let rename = |from: &str, to: &str| {
        EditorCommand::File(FileOp::Rename {
            from: from.into(),
            to: to.into(),
        })
    };
    command(&mut e, rename("scripts/door.luau", "scripts/gate.luau"));
    assert_eq!(app(&e).scripts[0].path, "scripts/gate.luau");
    command(&mut e, rename("scripts", "code"));
    assert_eq!(app(&e).scripts[0].path, "code/gate.luau");
    app_mut(&mut e).scripts[0].text = "-- new\n".into();
    command(&mut e, EditorCommand::ViewScript);
    let i = app(&e).script_current;
    command(&mut e, EditorCommand::ScriptTab(i));
    type_text(&mut e, "x");
    command(&mut e, EditorCommand::SaveScript);
    assert!(
        app(&e).status.contains("code/gate.luau"),
        "{}",
        app(&e).status
    );
    assert!(
        std::fs::read_to_string(dir.join("code/gate.luau"))
            .unwrap()
            .contains('x')
    );
    assert!(!dir.join("scripts").exists(), "the old file is not back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn typing_offers_names_and_underlines_mistakes() {
    let (mut e, _dir) = editor();
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/util.luau".into()),
    );
    let id = view(&e).editor;
    {
        let edit = e.tree.get_as_mut::<TextEdit>(id).unwrap();
        edit.set_text("");
    }
    let pos = {
        let r = code(&e).rect();
        Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    for (pressed, down, released) in [(true, true, false), (false, false, true)] {
        step(
            &mut e,
            Input {
                mouse_pos: pos,
                mouse_left_pressed: pressed,
                mouse_left_down: down,
                mouse_left_released: released,
                ..Input::default()
            },
        );
    }
    settle(&mut e);
    for ch in "input.ax".chars() {
        type_text(&mut e, &ch.to_string());
    }
    let offered: Vec<&str> = code(&e)
        .completions()
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(offered, ["axis"]);
    assert!(code(&e).completions()[0].detail.starts_with("input.axis("));
    keys(&mut e, &[], &[Key::Tab]);
    assert_eq!(code(&e).text(), "input.axis");
    type_text(&mut e, "(");
    assert!(
        code(&e).tip().is_some_and(|t| t.contains("negative")),
        "{:?}",
        code(&e).tip()
    );
    type_text(&mut e, "1)");
    for _ in 0..60 {
        idle(&mut e);
    }
    assert!(
        code(&e).marks().iter().any(|m| m.error),
        "a number for a name"
    );
}

const CTRL: &[Key] = &[Key::LeftSuper];

fn open(e: &mut Editor, path: &str) {
    command(e, EditorCommand::OpenScriptFile(path.into()));
}

fn code_mut(e: &mut Editor) -> &mut TextEdit {
    let id = view(e).editor;
    e.tree.get_as_mut::<TextEdit>(id).unwrap()
}

#[test]
fn each_script_keeps_its_caret_and_its_undo_steps() {
    let (mut e, dir) = editor();
    open(&mut e, "scripts/door.luau");
    code_mut(&mut e).set_caret(1, 0);
    type_text(&mut e, "x");
    open(&mut e, "scripts/util.luau");
    type_text(&mut e, "y");
    // To the first tab and back, and a click on the tab already shown.
    command(&mut e, EditorCommand::ScriptTab(0));
    command(&mut e, EditorCommand::ScriptTab(0));
    assert_eq!(code(&e).caret(), (1, 1));
    keys(&mut e, CTRL, &[Key::Z]);
    assert_eq!(code(&e).text(), DOOR);
    command(&mut e, EditorCommand::ScriptTab(1));
    assert!(code(&e).text().starts_with('y'));
    keys(&mut e, CTRL, &[Key::Z]);
    assert!(code(&e).text().starts_with("local"));
    // Closed without saving, then opened: what is on disk.
    type_text(&mut e, "z");
    command(&mut e, EditorCommand::CloseScript(1));
    command(&mut e, EditorCommand::CloseScript(1));
    assert_eq!(app(&e).scripts.len(), 1);
    open(&mut e, "scripts/util.luau");
    assert!(code(&e).text().starts_with("local"));
    assert!(!code(&e).can_undo());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn enter_in_find_goes_on_to_the_next_and_leaves_the_code_alone() {
    let (mut e, dir) = editor();
    open(&mut e, "scripts/door.luau");
    type_text(&mut e, "-- ");
    let typed = code(&e).text();
    keys(&mut e, CTRL, &[Key::F]);
    type_text(&mut e, "e");
    keys(&mut e, &[], &[Key::Enter]);
    let first = code(&e).caret();
    keys(&mut e, &[], &[Key::Enter]);
    assert_ne!(code(&e).caret(), first, "the next one");
    assert_eq!(code(&e).text(), typed);
    // Cmd+Z there is not the code's.
    keys(&mut e, CTRL, &[Key::Z]);
    assert_eq!(code(&e).text(), typed);
    // Escape goes to the code.
    keys(&mut e, &[], &[Key::Escape]);
    keys(&mut e, CTRL, &[Key::Z]);
    assert_eq!(code(&e).text(), DOOR);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_with_windows_line_ends_keeps_them() {
    let (mut e, dir) = editor();
    let file = dir.join("scripts/win.luau");
    std::fs::write(&file, "local a = 1\r\nlocal b = 2\r\n").unwrap();
    open(&mut e, "scripts/win.luau");
    assert!(!code(&e).text().contains('\r'));
    assert!(!app(&e).scripts[0].is_dirty());
    keys(&mut e, &[], &[Key::End]);
    type_text(&mut e, "0");
    command(&mut e, EditorCommand::SaveScript);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert_eq!(saved, "local a = 10\r\nlocal b = 2\r\n");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn breakpoints_follow_their_lines_and_their_file() {
    use ember_script::debug::Breakpoint;
    let (mut e, dir) = editor();
    open(&mut e, "scripts/door.luau");
    let at = |line| Breakpoint {
        line,
        condition: None,
    };
    app_mut(&mut e).set_breakpoints("scripts/door.luau", vec![at(1), at(3)]);
    settle(&mut e);
    // A line more above the second one only.
    code_mut(&mut e).set_caret(1, 0);
    keys(&mut e, &[], &[Key::Enter]);
    let list = |e: &Editor, path: &str| {
        let all = app(e).breakpoints();
        let list = all.get(path).cloned().unwrap_or_default();
        list.iter().map(|b| b.line).collect::<Vec<_>>()
    };
    assert_eq!(list(&e, "scripts/door.luau"), [1, 4]);
    keys(&mut e, CTRL, &[Key::Z]);
    assert_eq!(list(&e, "scripts/door.luau"), [1, 3]);
    let (from, to) = ("scripts/door.luau".into(), "scripts/gate.luau".into());
    command(&mut e, EditorCommand::File(FileOp::Rename { from, to }));
    assert_eq!(list(&e, "scripts/gate.luau"), [1, 3]);
    assert!(list(&e, "scripts/door.luau").is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_error_in_a_required_script_is_shown_as_that_scripts() {
    let (mut e, dir) = editor();
    std::fs::write(dir.join("scripts/bad.luau"), "local M = {}\n\nlocal = 3\n").unwrap();
    std::fs::write(
        dir.join("scripts/uses.luau"),
        "local bad = require(\"scripts/bad\")\nlocal a = 1\nlocal b = 2\n",
    )
    .unwrap();
    open(&mut e, "scripts/uses.luau");
    assert!(
        app(&e).script_error.contains("scripts/bad.luau:3"),
        "{}",
        app(&e).script_error
    );
    assert!(code(&e).errors.is_empty(), "{:?}", code(&e).errors);
    let row = view(&e).error;
    let asked = view(&e).on_click(&e.tree, row);
    assert_eq!(
        asked,
        Some(EditorCommand::OpenScriptAt("scripts/bad.luau".into(), 3))
    );
    let _ = std::fs::remove_dir_all(dir);
}
