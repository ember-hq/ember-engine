//! Search (ADR-164) in the editor window, headless: opened with its
//! shortcut, typed in, its results by file, one opened at its line, a
//! replacement over three files with one of them open and unsaved, a
//! match left out, and everything put back at once.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::search_view::{HitList, SearchWindow};
use ember_editor::app::{EditorApp, EditorCommand, ScriptPanel, build_app_tree, panel};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const PROJECT: &str = r#"(format: 1, name: "Seek", slug: "seek", main_scene: "main.escene")"#;
const MAIN: &str = r#"(format: 1, uid: "uid://main", nodes: [(name: "Gold", class: "Node2D")])"#;
const DOOR: &str = "export = { gold = 3 }\n\nfunction ready(self)\n  self.gold = 4\nend\n";
const SHOP: &str = "return { gold = 10 }\n";
const PLAN: &str = "# Plan\n\nMore gold in the shop.\n";

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ember-app-search-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in [
        ("game.eproject", PROJECT),
        ("main.escene", MAIN),
        ("scripts/door.luau", DOOR),
        ("scripts/shop.luau", SHOP),
        ("notes/plan.md", PLAN),
    ] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let doc = Document::open_with(
        dir.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc).with_project(dir.clone(), "Seek".into());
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

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn command(e: &mut Editor, c: EditorCommand) {
    let root = e.tree.root().unwrap();
    e.tree.get_as_mut::<EditorApp>(root).unwrap().request(c);
    settle(e);
}

fn keys(e: &mut Editor, down: &[Key], pressed: Key) {
    let mut keys_down = down.to_vec();
    keys_down.push(pressed);
    step(
        e,
        Input {
            keys_down,
            keys_pressed: vec![pressed],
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

fn click_at(e: &mut Editor, pos: Vec2) {
    for down in [true, false] {
        step(
            e,
            Input {
                mouse_pos: pos,
                mouse_left_pressed: down,
                mouse_left_down: down,
                mouse_left_released: !down,
                ..Input::default()
            },
        );
    }
    settle(e);
}

fn centre(r: Rect) -> Vec2 {
    Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn window(e: &Editor) -> SearchWindow {
    app(e).search_window().expect("Search is open").clone()
}

fn list(e: &Editor) -> &HitList {
    e.tree.get_as::<HitList>(window(e).list).unwrap()
}

fn button(e: &Editor, id: NodeId) -> &Button {
    e.tree.get_as::<Button>(id).unwrap()
}

fn message(e: &Editor) -> String {
    let label = e.tree.get_as::<Label>(window(e).message).unwrap();
    label.text.clone()
}

/// Frames until the search has answered.
fn found(e: &mut Editor) {
    let begun = Instant::now();
    loop {
        for _ in 0..10 {
            step(e, Input::default());
        }
        if message(e) != "Searching…" {
            return;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "no answer");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn open_search(e: &mut Editor) {
    keys(e, &[Key::LeftSuper, Key::LeftShift], Key::F);
    window(e);
}

/// The list in words: a file's path, or a match's line and its text.
fn rows(e: &Editor) -> Vec<String> {
    let l = list(e);
    (0..l.rows())
        .map(|i| match l.row(i).unwrap() {
            (file, None) => file.path.clone(),
            (_, Some(h)) => format!("{}: {}[{}]{}", h.line + 1, h.before, h.old, h.after),
        })
        .collect()
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn code(e: &Editor) -> &TextEdit {
    let editor = panel::<ScriptPanel>(&e.tree).unwrap().editor;
    e.tree.get_as::<TextEdit>(editor).unwrap()
}

fn rect(e: &Editor, id: NodeId) -> Rect {
    let node = e.tree.get(id).unwrap().as_any();
    None.or_else(|| node.downcast_ref::<Button>().map(|c| c.rect()))
        .or_else(|| node.downcast_ref::<TextInput>().map(|c| c.rect()))
        .or_else(|| node.downcast_ref::<ScrollContainer>().map(|c| c.rect()))
        .or_else(|| node.downcast_ref::<Label>().map(|c| c.rect()))
        .or_else(|| node.downcast_ref::<Panel>().map(|c| c.rect()))
        .unwrap()
}

/// Everything shown lies in the card, in the window, and apart.
fn fits(e: &Editor, with: &[NodeId]) {
    fits_in(e, Vec2::new(1100.0, 700.0), with);
}

fn fits_in(e: &Editor, size: Vec2, with: &[NodeId]) {
    let w = window(e);
    let card = rect(e, w.card);
    assert!(card.x >= 0.0 && card.y >= 0.0, "{card:?}");
    assert!(card.x + card.w <= size.x && card.y + card.h <= size.y);
    let mut all = vec![
        w.find,
        w.match_case,
        w.whole_word,
        w.regex,
        w.replace_with,
        w.message,
        w.replace,
        w.close,
    ];
    all.extend(with);
    let rects: Vec<Rect> = all.iter().map(|&id| rect(e, id)).collect();
    for (i, r) in rects.iter().enumerate() {
        assert!(r.w > 0.0 && r.h > 0.0, "{i}: {r:?}");
        assert!(r.x >= card.x && r.x + r.w <= card.x + card.w, "{i}: {r:?}");
        assert!(r.y >= card.y && r.y + r.h <= card.y + card.h, "{i}: {r:?}");
        for (j, o) in rects.iter().enumerate().skip(i + 1) {
            let apart = r.x + r.w <= o.x + 0.5
                || o.x + o.w <= r.x + 0.5
                || r.y + r.h <= o.y + 0.5
                || o.y + o.h <= r.y + 0.5;
            assert!(apart, "{i} {r:?} over {j} {o:?}");
        }
    }
}

#[test]
fn a_text_is_found_by_file_and_a_click_opens_its_line() {
    let (mut e, _) = editor();
    open_search(&mut e);
    assert_eq!(list(&e).rows(), 0);
    fits(&e, &[]);
    // The field has the keys.
    type_text(&mut e, "gold");
    found(&mut e);
    assert_eq!(
        rows(&e),
        [
            "notes/plan.md",
            "3: More [gold] in the shop.",
            "scripts/door.luau",
            "1: export = { [gold] = 3 }",
            "4:   self.[gold] = 4",
            "scripts/shop.luau",
            "1: return { [gold] = 10 }",
            "main.escene",
            "1: (format: 1, uid: \"uid://main\", nodes: [(name: \"[Gold]\", class: \"Node2D\")])",
        ]
    );
    assert_eq!(message(&e), "5 matches in 4 files");
    fits(&e, &[window(&e).scroll]);

    let case = centre(rect(&e, window(&e).match_case));
    click_at(&mut e, case);
    found(&mut e);
    assert_eq!(message(&e), "4 matches in 3 files");

    let row = list(&e).row_rect(4).unwrap();
    click_at(&mut e, centre(row));
    assert!(app(&e).search_window().is_none());
    assert_eq!(app(&e).scripts[0].path, "scripts/door.luau");
    assert_eq!(code(&e).caret(), (3, 7));

    // A note opens as text; what was asked is still there.
    open_search(&mut e);
    found(&mut e);
    keys(&mut e, &[], Key::Down);
    keys(&mut e, &[], Key::Enter);
    assert_eq!(app(&e).scripts[1].path, "notes/plan.md");
    assert_eq!(code(&e).caret(), (2, 5));
}

#[test]
fn a_replacement_covers_an_unsaved_script_and_is_undone_at_once() {
    let (mut e, dir) = editor();
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/shop.luau".into()),
    );
    type_text(&mut e, "-- gold!");
    let typed = format!("-- gold!{SHOP}");
    assert_eq!(code(&e).text(), typed);

    open_search(&mut e);
    type_text(&mut e, "gold");
    keys(&mut e, &[], Key::Tab);
    for _ in 0..3 {
        keys(&mut e, &[], Key::Tab);
    }
    type_text(&mut e, "coins");
    found(&mut e);
    let w = window(&e);
    assert_eq!(button(&e, w.replace).text, "Replace 5");
    assert_eq!(message(&e), "5 of 6 matches to change in 3 files");
    // Leave out `self.gold = 4`.
    let row = rows(&e).iter().position(|r| r.contains("self.")).unwrap();
    let at = centre(list(&e).box_rect(row).unwrap());
    click_at(&mut e, at);
    assert_eq!(button(&e, w.replace).text, "Replace 4");
    // A scene has no box: it is only listed.
    assert!(list(&e).box_rect(list(&e).rows() - 1).is_none());

    let at = centre(rect(&e, w.replace));
    click_at(&mut e, at);
    found(&mut e);
    let door = DOOR.replace("{ gold", "{ coins");
    assert_eq!(read(&dir, "scripts/door.luau"), door);
    assert_eq!(read(&dir, "notes/plan.md"), PLAN.replace("gold", "coins"));
    assert_eq!(read(&dir, "scripts/shop.luau"), SHOP, "still unsaved");
    assert_eq!(app(&e).scripts[0].text, typed.replace("gold", "coins"));
    assert!(app(&e).scripts[0].is_dirty());
    assert!(
        message(&e).starts_with("Replaced 4 matches in 3 files (1 open, still to save)"),
        "{}",
        message(&e)
    );
    fits(&e, &[w.scroll, w.undo]);

    let at = centre(rect(&e, w.undo));
    click_at(&mut e, at);
    found(&mut e);
    assert_eq!(read(&dir, "scripts/door.luau"), DOOR);
    assert_eq!(read(&dir, "notes/plan.md"), PLAN);
    assert_eq!(app(&e).scripts[0].text, typed);
    // Its own undo goes on as if nothing had been.
    keys(&mut e, &[], Key::Escape);
    assert!(app(&e).search_window().is_none());
    assert_eq!(code(&e).text(), typed);
    keys(&mut e, &[Key::LeftSuper], Key::Z);
    assert_eq!(code(&e).text(), SHOP);
}

#[test]
fn undo_in_the_script_takes_a_replacement_as_one_step() {
    let (mut e, _) = editor();
    command(
        &mut e,
        EditorCommand::OpenScriptFile("scripts/door.luau".into()),
    );
    type_text(&mut e, "-- ");
    let typed = code(&e).text();
    open_search(&mut e);
    type_text(&mut e, "gold");
    for _ in 0..4 {
        keys(&mut e, &[], Key::Tab);
    }
    type_text(&mut e, "coins");
    found(&mut e);
    let at = centre(rect(&e, window(&e).replace));
    click_at(&mut e, at);
    keys(&mut e, &[], Key::Escape);
    let replaced = typed.replace("gold", "coins");
    assert_eq!(code(&e).text(), replaced);
    // Two lines changed.
    keys(&mut e, &[Key::LeftSuper], Key::Z);
    assert_eq!(code(&e).text(), typed);
    keys(&mut e, &[Key::LeftSuper, Key::LeftShift], Key::Z);
    assert_eq!(code(&e).text(), replaced);
    keys(&mut e, &[Key::LeftSuper], Key::Z);
    keys(&mut e, &[Key::LeftSuper], Key::Z);
    assert_eq!(code(&e).text(), DOOR);
}

#[test]
fn undo_replace_names_a_file_changed_since_and_removing_is_asked_twice() {
    let (mut e, dir) = editor();
    open_search(&mut e);
    type_text(&mut e, "gold");
    found(&mut e);
    let w = window(&e);
    let replace = centre(rect(&e, w.replace));
    click_at(&mut e, replace);
    assert!(
        message(&e).starts_with("Remove 4 matches"),
        "{}",
        message(&e)
    );
    assert_eq!(read(&dir, "scripts/shop.luau"), SHOP, "nothing yet");
    assert_eq!(button(&e, w.replace).text, "Remove 4");
    let replace = centre(rect(&e, w.replace));
    click_at(&mut e, replace);
    found(&mut e);
    assert_eq!(read(&dir, "scripts/shop.luau"), "return {  = 10 }\n");

    std::fs::write(dir.join("notes/plan.md"), "mine").unwrap();
    let at = centre(rect(&e, w.undo));
    click_at(&mut e, at);
    found(&mut e);
    assert!(
        message(&e).starts_with("notes/plan.md changed since"),
        "{}",
        message(&e)
    );
    assert_eq!(read(&dir, "scripts/shop.luau"), "return {  = 10 }\n");
    assert_eq!(read(&dir, "notes/plan.md"), "mine");
}

#[test]
fn a_wrong_expression_is_said_and_nothing_found_is_too() {
    let (mut e, _) = editor();
    command(&mut e, EditorCommand::FindInProject);
    type_text(&mut e, "silver");
    found(&mut e);
    assert_eq!(list(&e).rows(), 0);
    assert!(button(&e, window(&e).replace).is_disabled());
    fits(&e, &[]);
    type_text(&mut e, "(");
    let at = centre(rect(&e, window(&e).regex));
    click_at(&mut e, at);
    found(&mut e);
    assert_eq!(message(&e), "Not a regular expression: unclosed group");
    // A click beside the card closes it.
    click_at(&mut e, Vec2::new(4.0, 350.0));
    assert!(app(&e).search_window().is_none());
}

#[test]
fn a_result_inside_a_fold_opens_it() {
    let (mut e, _) = editor();
    let door = EditorCommand::OpenScriptFile("scripts/door.luau".into());
    command(&mut e, door);
    let at = panel::<ScriptPanel>(&e.tree).unwrap().editor;
    let code_box = e.tree.get_as_mut::<TextEdit>(at).unwrap();
    assert!(code_box.fold(2));
    assert_eq!(code(&e).folded().len(), 1);
    open_search(&mut e);
    type_text(&mut e, "self.gold");
    found(&mut e);
    let row = list(&e).row_rect(1).unwrap();
    click_at(&mut e, centre(row));
    assert_eq!(code(&e).caret().0, 3);
    assert!(code(&e).folded().is_empty());
}

/// Search asks for `find` and `replace`, found.
fn asked(e: &mut Editor, find: &str, replace: &str) {
    if app(e).search_window().is_none() {
        open_search(e);
    }
    let w = window(e);
    for (field, text) in [(w.find, find), (w.replace_with, replace)] {
        e.tree
            .get_as_mut::<TextInput>(field)
            .unwrap()
            .set_text(text);
    }
    settle(e);
    found(e);
}

/// Press the box of the row that says `text`.
fn tick(e: &mut Editor, text: &str) {
    let row = rows(e).iter().position(|r| r.contains(text)).unwrap();
    let at = centre(list(e).box_rect(row).unwrap());
    click_at(e, at);
}

fn press(e: &mut Editor, id: NodeId) {
    let at = centre(rect(e, id));
    click_at(e, at);
    found(e);
}

#[test]
fn pressing_replace_again_changes_nothing_more() {
    let (mut e, dir) = editor();
    std::fs::write(dir.join("scripts/two.luau"), "return gold, gold\n").unwrap();
    asked(&mut e, "gold", "coins");
    tick(&mut e, "return gold, [gold]");
    let w = window(&e);
    press(&mut e, w.replace);
    assert_eq!(read(&dir, "scripts/two.luau"), "return coins, gold\n");
    // The match left out moved; it is still left out.
    assert!(button(&e, w.replace).is_disabled());
    press(&mut e, w.replace);
    assert_eq!(read(&dir, "scripts/two.luau"), "return coins, gold\n");
    // Put back, it is left out where it was.
    press(&mut e, w.undo);
    assert_eq!(read(&dir, "scripts/two.luau"), "return gold, gold\n");
    assert_eq!(button(&e, w.replace).text, "Replace 5");
    press(&mut e, w.replace);
    assert_eq!(read(&dir, "scripts/two.luau"), "return coins, gold\n");

    // The new text holds the old: a double click does it once.
    asked(&mut e, "coins", "coins2");
    press(&mut e, w.replace);
    press(&mut e, w.replace);
    assert_eq!(read(&dir, "scripts/two.luau"), "return coins2, gold\n");
    press(&mut e, w.undo);
    assert_eq!(read(&dir, "scripts/two.luau"), "return coins, gold\n");
}

#[test]
fn a_match_left_out_is_not_taken_for_another_when_its_file_changes() {
    let (mut e, dir) = editor();
    let text = "gold(1)\ngold(2)\ngold(3)\n";
    std::fs::write(dir.join("scripts/three.luau"), text).unwrap();
    asked(&mut e, "gold", "coins");
    tick(&mut e, "[gold](2)");
    // Looked at, a line added above it, and back to Search.
    let row = rows(&e).iter().position(|r| r.contains("[gold](2)"));
    let at = centre(list(&e).row_rect(row.unwrap()).unwrap());
    click_at(&mut e, at);
    assert_eq!(app(&e).scripts[0].path, "scripts/three.luau");
    open_search(&mut e);
    found(&mut e);
    assert_eq!(button(&e, window(&e).replace).text, "Replace 6", "the same");
    keys(&mut e, &[], Key::Escape);
    std::fs::write(
        dir.join("scripts/three.luau"),
        text.replace("gold(1)", "gold(0)\ngold(1)"),
    )
    .unwrap();
    for _ in 0..70 {
        step(&mut e, Input::default());
    }
    open_search(&mut e);
    found(&mut e);
    let w = window(&e);
    press(&mut e, w.replace);
    let now = app(&e).scripts[0].text.clone();
    assert!(now.contains("gold(2)"), "{now}");
}

#[test]
fn the_console_replaces_as_the_window_does() {
    let (mut e, dir) = editor();
    let shop = EditorCommand::OpenScriptFile("scripts/shop.luau".into());
    command(&mut e, shop);
    type_text(&mut e, "-- gold!");
    let typed = code(&e).text();
    let line = "editor.replace_in_project(\"gold\", \"coins\", { apply = true })";
    command(&mut e, EditorCommand::ConsoleRun(line.into()));
    assert_eq!(read(&dir, "scripts/shop.luau"), SHOP, "still unsaved");
    assert_eq!(app(&e).scripts[0].text, typed.replace("gold", "coins"));
    assert_eq!(read(&dir, "notes/plan.md"), PLAN.replace("gold", "coins"));
    open_search(&mut e);
    let w = window(&e);
    press(&mut e, w.undo);
    assert_eq!(app(&e).scripts[0].text, typed);
    assert_eq!(read(&dir, "notes/plan.md"), PLAN);
}

#[test]
fn a_sign_typed_with_altgr_is_no_shortcut() {
    let (mut e, _) = editor();
    let shown = app(&e).layout.docks.left_shown;
    let altgr = |typed: &str| Input {
        keys_down: vec![Key::LeftControl, Key::RightAlt, Key::F],
        keys_pressed: vec![Key::F],
        chars_typed: typed.chars().collect(),
        ..Input::default()
    };
    // AltGr+F is `[` on a Hungarian or a Croatian keyboard.
    step(&mut e, altgr("["));
    settle(&mut e);
    assert_eq!(app(&e).layout.docks.left_shown, shown);
    step(&mut e, altgr(""));
    settle(&mut e);
    assert_ne!(app(&e).layout.docks.left_shown, shown);
}

#[test]
fn search_fits_the_smallest_window() {
    let (mut e, _) = editor();
    let (w, h) = ember_editor::app::SMALLEST_WINDOW;
    e.set_viewport(Rect::new(0.0, 0.0, w as f32, h as f32));
    settle(&mut e);
    asked(&mut e, "gold", "coins");
    fits_in(&e, Vec2::new(w as f32, h as f32), &[window(&e).scroll]);
}
