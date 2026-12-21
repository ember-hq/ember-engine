//! Help (v0.5 D13), headless: F1 with and without a node selected, the
//! Help menu, the list, links, Back, closing, and What's new once per
//! version.

use ember_assets::AssetServer;
use ember_assets::storage::Storage;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{
    EditorApp, EditorCommand, HelpTarget, HelpWindow, MenuBar, Outline, PageView, build_app_tree,
    panel,
};
use ember_editor::prefs::EditorSettings;
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-help-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An editor on a scene with a Sprite and a Timer, its settings in
/// `config` (written first when `settings` is given).
fn editor_with(settings: Option<&str>) -> (Editor, PathBuf) {
    let dir = scratch();
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    if let Some(s) = settings {
        std::fs::write(config.join("settings.json"), s).unwrap();
    }
    let scene = r#"(format: 1, uid: "uid://main", nodes: [
        (name: "Main", class: "Node2D"),
        (name: "Hero", class: "Sprite", parent: "."),
        (name: "Clock", class: "Timer", parent: "."),
    ])"#;
    std::fs::write(dir.join("main.escene"), scene).unwrap();
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    let doc = Document::open_with(
        dir.join("main.escene"),
        classes,
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc).with_storage(Storage::in_dir("ember-editor", config.clone()));
    let e = start(app);
    (e, config)
}

fn start(app: EditorApp) -> Editor {
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    idle(&mut e);
    e
}

fn editor() -> Editor {
    editor_with(None).0
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn idle(e: &mut Editor) {
    step(e, Input::default());
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn app_mut(e: &mut Editor) -> &mut EditorApp {
    let root = e.tree.root().unwrap();
    e.tree
        .get_mut(root)
        .unwrap()
        .as_any_mut()
        .downcast_mut()
        .unwrap()
}

fn help(e: &Editor) -> HelpWindow {
    panel::<HelpWindow>(&e.tree).unwrap().clone()
}

fn is_open(e: &Editor) -> bool {
    help(e).is_open(&e.tree)
}

/// The id of the page shown.
fn shown(e: &Editor) -> String {
    let h = help(e);
    let b = h.bundle.as_ref().unwrap();
    b.pages[h.current.unwrap()].id.clone()
}

fn press(e: &mut Editor, held: &[Key], key: Key) {
    let mut down = held.to_vec();
    down.push(key);
    step(
        e,
        Input {
            keys_pressed: vec![key],
            keys_down: down,
            ..Input::default()
        },
    );
    idle(e);
}

fn click_at(e: &mut Editor, pos: Vec2) {
    step(
        e,
        Input {
            mouse_pos: pos,
            mouse_left_pressed: true,
            mouse_left_down: true,
            ..Input::default()
        },
    );
    step(
        e,
        Input {
            mouse_pos: pos,
            mouse_left_released: true,
            ..Input::default()
        },
    );
    idle(e);
}

fn click_button(e: &mut Editor, id: NodeId) {
    let r = e
        .tree
        .get(id)
        .unwrap()
        .as_any()
        .downcast_ref::<Button>()
        .unwrap()
        .rect();
    click_at(e, Vec2::new(r.x + r.w * 0.5, r.y + r.h * 0.5));
}

fn select(e: &mut Editor, name: &str) {
    let rows = app(e).doc.outline();
    let i = rows.iter().position(|r| r.name == name).unwrap();
    let button = panel::<Outline>(&e.tree).unwrap().rows[i].0;
    click_button(e, button);
    assert_eq!(app(e).selected, Some(rows[i].id));
}

#[test]
fn f1_with_a_node_selected_opens_its_page_and_f1_closes() {
    let mut e = editor();
    select(&mut e, "Hero");
    press(&mut e, &[], Key::F1);
    assert!(is_open(&e));
    assert_eq!(shown(&e), "nodes/Sprite");
    let h = help(&e);
    let title = e
        .tree
        .get(h.title)
        .unwrap()
        .as_any()
        .downcast_ref::<Label>()
        .unwrap();
    assert_eq!(title.text, "Sprite");
    press(&mut e, &[], Key::F1);
    assert!(!is_open(&e));
    select(&mut e, "Clock");
    press(&mut e, &[], Key::F1);
    assert_eq!(shown(&e), "nodes/Timer");
    press(&mut e, &[], Key::Escape);
    assert!(!is_open(&e));
}

#[test]
fn f1_with_nothing_selected_opens_the_start_page() {
    let mut e = editor();
    app_mut(&mut e).selected = None;
    press(&mut e, &[], Key::F1);
    assert!(is_open(&e));
    assert_eq!(shown(&e), "index");
}

#[test]
fn the_help_menu_opens_help_and_the_changes() {
    let mut e = editor();
    let menu = panel::<MenuBar>(&e.tree).unwrap().clone();
    let help_menu = menu.menus.iter().find(|m| m.title == "Help").unwrap();
    let commands: Vec<EditorCommand> = help_menu.items.iter().map(|(_, c)| c.clone()).collect();
    assert_eq!(commands[0], EditorCommand::OpenHelp(HelpTarget::Context));
    assert_eq!(commands[1], EditorCommand::OpenHelp(HelpTarget::WhatsNew));
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, EditorCommand::PlayDemo(_)))
    );
    app_mut(&mut e).request(EditorCommand::OpenHelp(HelpTarget::Page(
        "changes/index".into(),
    )));
    idle(&mut e);
    assert_eq!(shown(&e), "changes/index");
}

#[test]
fn arrows_open_the_next_page_links_open_pages_and_back_returns() {
    let mut e = editor();
    app_mut(&mut e).request(EditorCommand::OpenHelp(HelpTarget::Page("index".into())));
    idle(&mut e);
    press(&mut e, &[], Key::Down);
    let second = shown(&e);
    assert_ne!(second, "index");
    press(&mut e, &[], Key::Up);
    assert_eq!(shown(&e), "index");
    // A link: the page view says where it goes, the window follows it.
    let mut h = help(&e);
    assert_eq!(h.follow(&mut e.tree, "nodes/index.md"), None);
    assert_eq!(h.history.len(), 3, "index, the page below, index again");
    h.go_back(&mut e.tree);
    assert_eq!(
        h.bundle.as_ref().unwrap().pages[h.current.unwrap()].id,
        "index"
    );
    assert!(h.follow(&mut e.tree, "nowhere.md").is_some());
}

#[test]
fn a_link_drawn_on_the_page_is_clicked() {
    let mut e = editor();
    app_mut(&mut e).request(EditorCommand::OpenHelp(HelpTarget::Page("index".into())));
    idle(&mut e);
    idle(&mut e);
    let h = help(&e);
    let view = e
        .tree
        .get(h.page)
        .unwrap()
        .as_any()
        .downcast_ref::<PageView>()
        .unwrap();
    let laid = view.laid().expect("laid out when measured");
    let r = view.rect();
    let (b, i) = laid.boxes[0];
    let target = laid.links[i].clone();
    let at = Vec2::new(r.x + b.x + 2.0, r.y + b.y + b.h / 2.0);
    assert_eq!(view.link_at(at).as_deref(), Some(target.as_str()));
    click_at(&mut e, at);
    assert!(is_open(&e));
    assert_ne!(shown(&e), "index", "{target} opened");
}

#[test]
fn typing_searches_the_pages() {
    let mut e = editor();
    app_mut(&mut e).request(EditorCommand::OpenHelp(HelpTarget::Search("timer".into())));
    idle(&mut e);
    let h = help(&e);
    let first = h.rows[0].page().unwrap();
    assert_eq!(h.bundle.as_ref().unwrap().pages[first].id, "nodes/Timer");
}

#[test]
fn whats_new_shows_once_after_an_update_and_never_on_a_first_start() {
    // A first start: nothing to show, the version is saved.
    let (mut e, config) = editor_with(None);
    app_mut(&mut e).offer_whats_new();
    idle(&mut e);
    assert!(!is_open(&e));
    let s = EditorSettings::load(&config);
    assert_eq!(
        s.help_last_seen_version(),
        Some(ember_editor::help::VERSION)
    );
    // An update from an editor that had settings but no version.
    let (mut e, config) = editor_with(Some(r#"{"appearance": {"theme": "ember-light"}}"#));
    app_mut(&mut e).offer_whats_new();
    idle(&mut e);
    assert!(is_open(&e));
    let id = shown(&e);
    assert!(id.starts_with("changes/"), "{id}");
    // Once only.
    press(&mut e, &[], Key::Escape);
    app_mut(&mut e).offer_whats_new();
    idle(&mut e);
    assert!(!is_open(&e));
    let s = EditorSettings::load(&config);
    assert_eq!(
        s.get("appearance", "theme").and_then(|v| v.as_str()),
        Some("ember-light")
    );
}
