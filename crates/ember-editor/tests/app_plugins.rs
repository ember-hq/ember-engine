//! The Plugins dialog (ADR-144) in the editor window, headless: File ›
//! Plugins… lists the game's plugins; a switch turns one on or off and
//! a control sets it, each written to `plugins.ron` at once; the
//! Library page adds a folder of plugins, adds one to the game, updates
//! one and the first page removes one, the old copies going to the
//! trash. Add Node offers the scenes a plugin that is on names.

use ember_assets::AssetServer;
use ember_assets::plugins::{PluginsFile, SettingValue};
use ember_assets::storage::Storage;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{
    AddNodeDialog, EditorApp, EditorCommand, Inspector, MenuBar, PluginChange, PluginsDialog,
    build_app_tree, panel,
};
use ember_editor::prefs::EditorSettings;
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const PROJECT: &str = r#"(
    name: "Tester",
    slug: "tester",
    version: "0.1.0",
    window: (width: 960, height: 540),
    main_scene: "main.escene",
)
"#;

const KIT: &str = r#"(
    name: "Kit",
    version: "1.0.0",
    description: "Helpers every scene can require",
    nodes: [
        (name: "Kit Lantern", scene: "lantern.escene", description: "A light that sways"),
    ],
    settings: [
        (name: "speed", default: 1.0, description: "How fast its timers run", min: 0.25, max: 8.0),
        (name: "shake", default: true, description: "Shake the camera on a hit"),
    ],
)
"#;

const LANTERN: &str =
    r#"(format: 1, uid: "uid://kit_lantern", nodes: [(name: "Lantern", class: "Node2D")])"#;

fn temp(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-plugins-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// One trash folder for every test of this binary, set once: the
/// variable is process-wide, so two values would race.
fn trash() -> PathBuf {
    static TRASH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    TRASH
        .get_or_init(|| {
            let dir = temp("trash");
            // SAFETY: set once, before any test of this binary reads it.
            unsafe { std::env::set_var("EMBER_TRASH_DIR", &dir) };
            dir
        })
        .clone()
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A game with the plugin `kit` (on), a library folder with a newer
/// `kit`, a `shake` and a `future` that needs an engine not made yet,
/// and the editor open on the game with an empty settings folder.
fn editor() -> (Editor, PathBuf, PathBuf, PathBuf) {
    trash();
    let base = temp("game");
    let (game, library, config) = (base.join("game"), base.join("library"), base.join("config"));
    std::fs::create_dir_all(&config).unwrap();
    write(game.join("game.eproject"), PROJECT);
    let scene = r#"(format: 1, uid: "uid://main", nodes: [(name: "Main", class: "Node2D")])"#;
    write(game.join("main.escene"), scene);
    write(game.join("plugins/kit/plugin.ron"), KIT);
    write(game.join("plugins/kit/lantern.escene"), LANTERN);
    write(
        game.join("plugins.ron"),
        r#"(format: 1, plugins: {"kit": (enabled: true)})"#,
    );
    write(
        library.join("kit/plugin.ron"),
        &KIT.replace("1.0.0", "1.1.0"),
    );
    write(library.join("kit/lantern.escene"), LANTERN);
    write(
        library.join("shake/plugin.ron"),
        r#"(name: "Screen Shake", version: "0.3.0", description: "A camera shake")"#,
    );
    write(
        library.join("future/plugin.ron"),
        r#"(name: "Future", version: "1.0.0", needs: "99.0")"#,
    );
    let doc = Document::open_with(
        game.join("main.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&game).unwrap(),
    )
    .unwrap();
    let app = EditorApp::new(doc)
        .with_project(game.clone(), "Tester".into())
        .with_storage(Storage::in_dir("ember-editor", config.clone()));
    let mut e = SceneLoop::new(
        build_app_tree(app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 900.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    (e, game, library, config)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn settle(e: &mut Editor) {
    for _ in 0..4 {
        step(e, Input::default());
    }
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn request(e: &mut Editor, command: EditorCommand) {
    let root = e.tree.root().unwrap();
    e.tree
        .get_as_mut::<EditorApp>(root)
        .unwrap()
        .request(command);
    settle(e);
}

fn dialog(e: &Editor) -> PluginsDialog {
    panel::<PluginsDialog>(&e.tree).unwrap().clone()
}

fn rect_of(e: &Editor, id: NodeId) -> Rect {
    if let Some(b) = e.tree.get_as::<Button>(id) {
        return b.rect();
    }
    if let Some(s) = e.tree.get_as::<Switch>(id) {
        return s.track_rect();
    }
    e.tree.get_as::<TextInput>(id).unwrap().rect()
}

#[track_caller]
fn click(e: &mut Editor, id: NodeId) {
    let r = rect_of(e, id);
    assert!(r.w > 0.0, "laid out");
    let pos = Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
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

/// Click in the field `id`, select what it holds and type `text` over
/// it.
fn type_in(e: &mut Editor, id: NodeId, text: &str) {
    click(e, id);
    e.tree.get_as_mut::<TextInput>(id).unwrap().select_all();
    step(
        e,
        Input {
            chars_typed: text.chars().collect(),
            ..Input::default()
        },
    );
    settle(e);
}

fn press(e: &mut Editor, key: Key) {
    step(
        e,
        Input {
            keys_pressed: vec![key],
            keys_down: vec![key],
            ..Input::default()
        },
    );
    settle(e);
}

fn open_plugins(e: &mut Editor) {
    let m = panel::<MenuBar>(&e.tree).unwrap().clone();
    let file = m.menus.iter().find(|m| m.title == "File").unwrap().clone();
    click(e, file.button);
    let item = file
        .items
        .iter()
        .map(|(b, _)| *b)
        .find(|&b| e.tree.get_as::<Button>(b).unwrap().text == "Plugins…")
        .unwrap();
    click(e, item);
    assert!(dialog(e).is_open(&e.tree));
}

fn file(game: &Path) -> PluginsFile {
    PluginsFile::load(game).unwrap()
}

fn version_in(game: &Path, id: &str) -> String {
    let text = std::fs::read_to_string(game.join("plugins").join(id).join("plugin.ron")).unwrap();
    let at = text.find("version: \"").unwrap() + 10;
    text[at..].split('"').next().unwrap().to_string()
}

#[test]
fn the_dialog_turns_a_plugin_on_and_off_and_sets_it() {
    let (mut e, game, _, _) = editor();
    open_plugins(&mut e);
    let d = dialog(&e);
    assert_eq!(d.rows.len(), 1);
    let kit = d.rows[0].clone();
    assert_eq!(kit.id, "kit");
    assert!(e.tree.get_as::<Switch>(kit.switch).unwrap().is_on());
    assert_eq!(kit.update, None, "no library yet: nothing to update from");
    let names: Vec<&str> = kit.settings.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["speed", "shake"]);

    // A switch setting is written when flipped.
    click(&mut e, kit.settings[1].control);
    assert_eq!(
        file(&game).plugins["kit"].settings.get("shake"),
        Some(&SettingValue::Bool(false))
    );
    assert_eq!(app(&e).plugins.note, "shake is false");

    // A number is not written at each key: Return keeps it, and the
    // dialog stays open.
    let speed = kit.settings[0].control;
    let kept = |game: &Path| file(game).plugins["kit"].settings.get("speed").cloned();
    let shown = |e: &Editor| {
        e.tree
            .get_as::<TextInput>(speed)
            .unwrap()
            .text()
            .to_string()
    };
    type_in(&mut e, speed, "3");
    assert_eq!(kept(&game), None, "half typed, nothing is written");
    press(&mut e, Key::Enter);
    assert_eq!(kept(&game), Some(SettingValue::Float(3.0)));
    assert!(dialog(&e).is_open(&e.tree));
    assert_eq!(
        dialog(&e).rows[0].settings[0].control,
        speed,
        "the field is not made again under the keyboard"
    );
    // One out of range is refused: the file keeps the last good one,
    // and the field shows it again.
    type_in(&mut e, speed, "30");
    assert_eq!(shown(&e), "30");
    press(&mut e, Key::Enter);
    let note = app(&e).plugins.note.clone();
    assert!(
        note.starts_with("Not done:") && note.contains("0.25"),
        "{note}"
    );
    assert_eq!(kept(&game), Some(SettingValue::Float(3.0)));
    assert_eq!(shown(&e), "3");
    // Anything else done in the dialog keeps what was typed first.
    type_in(&mut e, speed, "2");
    click(&mut e, kit.settings[1].control);
    assert_eq!(kept(&game), Some(SettingValue::Float(2.0)));
    assert_eq!(
        file(&game).plugins["kit"].settings.get("shake"),
        None,
        "flipped back to its default, which the file does not repeat"
    );
    // Escape closes and drops what is half typed; Done keeps it.
    type_in(&mut e, speed, "7");
    press(&mut e, Key::Escape);
    assert!(!dialog(&e).is_open(&e.tree));
    assert_eq!(kept(&game), Some(SettingValue::Float(2.0)));
    open_plugins(&mut e);
    let kit = dialog(&e).rows[0].clone();
    type_in(&mut e, kit.settings[0].control, "3");
    let done = dialog(&e).shell.primary;
    click(&mut e, done);
    assert!(!dialog(&e).is_open(&e.tree));
    assert_eq!(kept(&game), Some(SettingValue::Float(3.0)));
    open_plugins(&mut e);
    let kit = dialog(&e).rows[0].clone();

    // Off: its settings fold away, and the game keeps what it set.
    click(&mut e, kit.switch);
    assert!(!file(&game).is_enabled("kit"));
    assert_eq!(app(&e).plugins.note, "Kit is off");
    let d = dialog(&e);
    assert!(d.rows[0].settings.is_empty());
    assert!(!e.tree.get_as::<Switch>(d.rows[0].switch).unwrap().is_on());
    assert_eq!(
        file(&game).plugins["kit"].settings.get("speed"),
        Some(&SettingValue::Float(3.0))
    );
    click(&mut e, d.rows[0].switch);
    assert!(file(&game).is_enabled("kit"));
    assert_eq!(dialog(&e).rows[0].settings.len(), 2);

    // Done closes; there is nothing to save or cancel.
    let done = dialog(&e).shell.primary;
    click(&mut e, done);
    assert!(!dialog(&e).is_open(&e.tree));
    assert!(!app(&e).plugins.open);
}

#[test]
fn the_library_adds_updates_and_the_game_removes() {
    let (mut e, game, library, config) = editor();
    let trash = trash();
    open_plugins(&mut e);
    let d = dialog(&e);
    click(&mut e, d.shell.nav[1]);
    assert!(dialog(&e).available.is_empty(), "no library folder yet");

    // A folder of plugins, typed: kept in the editor's settings.
    e.tree
        .get_as_mut::<TextInput>(d.folder_field)
        .unwrap()
        .set_text(library.display().to_string());
    click(&mut e, d.add_folder);
    assert_eq!(app(&e).plugins.note, "Added the folder: 3 plugins");
    assert_eq!(
        EditorSettings::load(&config).plugin_libraries(),
        vec![library.clone()]
    );
    let d = dialog(&e);
    let ids: Vec<&str> = d.available.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["kit", "future", "shake"], "the game's first");
    let button = |d: &PluginsDialog, id: &str| {
        d.available
            .iter()
            .find(|(i, _)| i == id)
            .unwrap()
            .1
            .unwrap()
    };
    assert_eq!(
        e.tree.get_as::<Button>(button(&d, "kit")).unwrap().text,
        "Update"
    );
    assert!(
        e.tree
            .get_as::<Button>(button(&d, "future"))
            .unwrap()
            .is_disabled(),
        "it needs an engine this one is not"
    );

    // Add copies it into the game and turns it on.
    click(&mut e, button(&d, "shake"));
    assert!(game.join("plugins/shake/plugin.ron").is_file());
    assert!(file(&game).is_enabled("shake"));
    assert_eq!(app(&e).plugins.note, "Added Screen Shake, and turned it on");
    let d = dialog(&e);
    let shake = d.available.iter().find(|(id, _)| id == "shake").unwrap();
    assert_eq!(shake.1, None, "it is in the game now");

    // A plugin that cannot run here is not copied.
    click(&mut e, button(&d, "future"));
    assert!(!game.join("plugins/future").exists());

    // Update takes the library's copy; the game's goes to the trash.
    assert_eq!(version_in(&game, "kit"), "1.0.0");
    click(&mut e, button(&d, "kit"));
    assert_eq!(version_in(&game, "kit"), "1.1.0");
    assert!(file(&game).is_enabled("kit"));
    assert!(trash.join("kit/plugin.ron").is_file());
    let note = app(&e).plugins.note.clone();
    assert!(note.starts_with("Updated Kit"), "{note}");

    // The first page lists both; Remove takes one out of the game.
    let d = dialog(&e);
    click(&mut e, d.shell.nav[0]);
    let d = dialog(&e);
    let ids: Vec<&str> = d.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["kit", "shake"]);
    click(&mut e, d.rows[1].remove);
    assert!(!game.join("plugins/shake").exists());
    assert!(trash.join("shake/plugin.ron").is_file());
    assert!(!file(&game).plugins.contains_key("shake"));
    assert_eq!(dialog(&e).rows.len(), 1);

    // Forget: the editor stops looking in the folder, which stays.
    let d = dialog(&e);
    click(&mut e, d.shell.nav[1]);
    let d = dialog(&e);
    click(&mut e, d.folders[0]);
    assert!(EditorSettings::load(&config).plugin_libraries().is_empty());
    assert!(library.join("kit/plugin.ron").is_file());
    assert!(dialog(&e).available.is_empty());
}

#[test]
fn escape_closes_the_dialog() {
    let (mut e, _, _, _) = editor();
    open_plugins(&mut e);
    step(
        &mut e,
        Input {
            keys_pressed: vec![Key::Escape],
            keys_down: vec![Key::Escape],
            ..Input::default()
        },
    );
    settle(&mut e);
    assert!(!dialog(&e).is_open(&e.tree));
}

#[test]
fn add_node_offers_the_scenes_of_a_plugin_that_is_on() {
    let (mut e, game, _, _) = editor();
    let add = |e: &Editor| panel::<AddNodeDialog>(&e.tree).unwrap().clone();
    let search = |e: &mut Editor, text: &str| {
        request(e, EditorCommand::OpenAddNode);
        step(
            e,
            Input {
                chars_typed: text.chars().collect(),
                ..Input::default()
            },
        );
        settle(e);
    };
    search(&mut e, "lantern");
    assert_eq!(add(&e).highlighted(), Some("Kit Lantern"));
    step(
        &mut e,
        Input {
            keys_pressed: vec![Key::Enter],
            keys_down: vec![Key::Enter],
            ..Input::default()
        },
    );
    settle(&mut e);
    assert!(!add(&e).is_open(&e.tree));
    let rows = app(&e).doc.outline();
    let lantern = rows.iter().find(|r| r.name == "Lantern").expect("added");
    assert_eq!(
        lantern.instance.as_deref(),
        Some("plugins/kit/lantern.escene"),
        "an instance of the plugin's scene"
    );

    // Off, the plugin offers nothing.
    std::fs::write(
        game.join("plugins.ron"),
        r#"(format: 1, plugins: {"kit": (enabled: false)})"#,
    )
    .unwrap();
    search(&mut e, "lantern");
    assert_eq!(add(&e).highlighted(), None);
}

#[test]
fn a_plugin_whose_scene_is_open_is_not_removed_or_updated() {
    let (mut e, game, library, _) = editor();
    request(
        &mut e,
        EditorCommand::Plugin(PluginChange::AddLibrary(library.display().to_string())),
    );
    let scene = game.join("plugins/kit/lantern.escene");
    request(
        &mut e,
        EditorCommand::OpenScene("plugins/kit/lantern.escene".into()),
    );
    assert_eq!(app(&e).doc.path(), Some(scene.as_path()));
    open_plugins(&mut e);
    let kit = dialog(&e).rows[0].clone();
    click(&mut e, kit.remove);
    let note = app(&e).plugins.note.clone();
    assert!(note.contains("lantern.escene is open"), "{note}");
    assert!(scene.is_file());
    click(&mut e, kit.update.expect("the library has a newer kit"));
    let note = app(&e).plugins.note.clone();
    assert!(note.contains("lantern.escene is open"), "{note}");
    assert_eq!(version_in(&game, "kit"), "1.0.0");
}

#[test]
fn a_plugin_that_does_not_read_or_is_not_there_can_be_turned_off() {
    let (mut e, game, _, _) = editor();
    write(game.join("plugins/kit/plugin.ron"), "(name: )");
    write(
        game.join("plugins.ron"),
        r#"(format: 1, plugins: {"kit": (), "lost": ()})"#,
    );
    open_plugins(&mut e);
    let d = dialog(&e);
    let ids: Vec<&str> = d.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["kit", "lost"]);
    // The rows are made again after each change.
    for i in 0..2 {
        let row = dialog(&e).rows[i].clone();
        click(&mut e, row.switch);
        assert!(!file(&game).is_enabled(&row.id), "{} is off", row.id);
    }
    // Off, a plugin that does not read cannot be turned back on.
    let d = dialog(&e);
    click(&mut e, d.rows[0].switch);
    assert!(!file(&game).is_enabled("kit"));
    // The line with no folder is removed from the file.
    click(&mut e, d.rows[1].remove);
    assert!(!file(&game).plugins.contains_key("lost"));
    assert_eq!(app(&e).plugins.note, "Removed lost from plugins.ron");
}

const TOOLS: &str = r#"
local count = 2
editor.command({ title = "Plant a Row", run = function()
    for i = 1, count do editor.add("Node2D", { name = "Tree" .. i }) end
    editor.select("Tree1")
    print("planted")
end })
editor.command({ title = "Break", run = function()
    editor.add("Node2D", { name = "Half" })
    error("no luck")
end })
editor.panel({ title = "Forest", draw = function(ui)
    ui.number("How many", count, function(n) count = n end, { min = 1, max = 5, whole = true })
    ui.button("Plant", function()
        for i = 1, count do editor.add("Node2D", { name = "Pine" .. i }) end
    end)
end })
editor.inspector({ class = "Node2D", title = "Forest", draw = function(ui, node)
    ui.toggle("Seen", editor.get(node, "visible"), function(on)
        editor.set(node, "visible", on)
    end)
end })
"#;

/// Frames enough for the editor to look at the plugins' files again.
fn wait_for_files(e: &mut Editor) {
    for _ in 0..70 {
        step(e, Input::default());
    }
}

fn plugins_menu(e: &Editor) -> Option<Vec<(NodeId, String)>> {
    let m = panel::<MenuBar>(&e.tree).unwrap().clone();
    let menu = m.menus.iter().find(|m| m.title == "Plugins").unwrap();
    e.tree
        .get_as::<Button>(menu.button)
        .unwrap()
        .base()
        .visible
        .then(|| {
            let text = |b: NodeId| e.tree.get_as::<Button>(b).unwrap().text.clone();
            menu.items.iter().map(|(b, _)| (*b, text(*b))).collect()
        })
}

fn pick_command(e: &mut Editor, title: &str) {
    let m = panel::<MenuBar>(&e.tree).unwrap().clone();
    let button = m
        .menus
        .iter()
        .find(|m| m.title == "Plugins")
        .unwrap()
        .button;
    click(e, button);
    let items = plugins_menu(e).unwrap();
    click(e, items.iter().find(|(_, t)| t == title).unwrap().0);
}

fn children(e: &Editor) -> Vec<String> {
    let doc = &app(e).doc;
    let tree = doc.tree();
    let names = tree.children(doc.root()).iter();
    names
        .map(|&c| tree.get(c).unwrap().name().to_string())
        .collect()
}

fn said(e: &Editor, text: &str) -> bool {
    let lines = app(e).output.iter();
    lines.map(|l| format!("{l:?}")).any(|l| l.contains(text))
}

fn inspector(e: &Editor) -> Inspector {
    panel::<Inspector>(&e.tree).unwrap().clone()
}

/// ADR-147: what `editor/main.luau` adds, used with the mouse and the
/// keys, in the window.
#[test]
fn a_plugins_commands_panel_and_section_work_in_the_window() {
    let (mut e, game, _, _) = editor();
    assert_eq!(plugins_menu(&e), None, "no command, no menu");
    let main = game.join("plugins/kit/editor/main.luau");
    write(main.clone(), TOOLS);
    wait_for_files(&mut e);
    let titles = |e: &Editor| -> Vec<String> {
        plugins_menu(e)
            .unwrap()
            .into_iter()
            .map(|(_, t)| t)
            .collect()
    };
    assert_eq!(titles(&e), ["Plant a Row", "Break"]);
    assert!(
        children(&e).is_empty() && !app(&e).doc.is_dirty(),
        "loading changes nothing"
    );

    // A command: one undo step, its selection, its words in the Output.
    pick_command(&mut e, "Plant a Row");
    assert_eq!(children(&e), ["Tree1", "Tree2"]);
    let tree1 = app(&e).doc.find("Tree1");
    assert!(tree1.is_some() && app(&e).selected == tree1);
    assert!(said(&e, "planted"));

    // The section on the selected node, and the scene it changes.
    let i = inspector(&e);
    assert_eq!(i.plugin_rows.len(), 1);
    click(&mut e, i.plugin_rows[0].button().unwrap());
    let visible = |e: &Editor| {
        let doc = &app(e).doc;
        doc.tree()
            .get(tree1.unwrap())
            .unwrap()
            .get_property("visible")
            .unwrap()
    };
    assert_eq!(visible(&e).as_bool(), Some(false));
    assert_eq!(inspector(&e).plugin_rows[0].value.as_bool(), Some(false));
    request(&mut e, EditorCommand::Undo);
    assert_eq!(visible(&e).as_bool(), Some(true));
    request(&mut e, EditorCommand::Undo);
    assert!(children(&e).is_empty(), "one undo takes the whole row back");

    // One that fails leaves nothing, and says where.
    pick_command(&mut e, "Break");
    assert!(children(&e).is_empty());
    assert!(said(&e, "plugins/kit/editor/main.luau:10: no luck"));

    // The panel: a number kept to its range, the same field after, and
    // a button that uses it.
    let tab = inspector(&e).plugins_tab;
    click(&mut e, tab);
    let i = inspector(&e);
    assert_eq!(i.panel_rows.len(), 1);
    let label = e.tree.get_as::<Label>(i.panel_rows[0].label).unwrap();
    assert_eq!(label.text, "How many", "the plugin's own words");
    let field = i.panel_rows[0].fields()[0];
    type_in(&mut e, field, "9");
    press(&mut e, Key::Enter);
    let i = inspector(&e);
    assert_eq!(
        i.panel_rows[0].fields()[0],
        field,
        "not made again under the keys"
    );
    assert_eq!(e.tree.get_as::<TextInput>(field).unwrap().text(), "5");
    click(&mut e, i.panel_actions[0].0);
    assert_eq!(children(&e).len(), 5);
    request(&mut e, EditorCommand::Undo);
    assert!(children(&e).is_empty());

    // The script saved again is taken in, a broken one says why.
    write(
        main.clone(),
        "editor.command({ title = \"Only\", run = function() end })",
    );
    wait_for_files(&mut e);
    assert_eq!(titles(&e), ["Only"]);
    let i = inspector(&e);
    let tab = e.tree.get_as::<Button>(i.plugins_tab).unwrap();
    assert!(!tab.base().visible, "no panel, no tab");
    assert_eq!(i.page, ember_editor::app::inspector::Page::Properties);
    write(main.clone(), "editor.command({ title = 3 })");
    wait_for_files(&mut e);
    assert_eq!(plugins_menu(&e), None);
    assert!(said(&e, "`title` is a text"));

    // Turned off in the dialog: gone at once.
    write(main, TOOLS);
    wait_for_files(&mut e);
    assert!(plugins_menu(&e).is_some());
    request(
        &mut e,
        EditorCommand::Plugin(PluginChange::Enable("kit".into(), false)),
    );
    assert_eq!(plugins_menu(&e), None);
}

fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=Tester", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=none"])
        .args(["-c", "init.defaultBranch=main", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

/// Frames until git's thread has answered.
fn wait_for_git(e: &mut Editor) {
    let start = std::time::Instant::now();
    while !app(e).plugins.busy.is_empty() {
        assert!(start.elapsed().as_secs() < 60, "git did not answer");
        std::thread::sleep(std::time::Duration::from_millis(5));
        step(e, Input::default());
    }
    settle(e);
}

/// ADR-148: an address typed in the Library page, a newer version shown
/// with what changed before it is taken, and a lost folder got again.
#[test]
fn a_git_address_adds_a_plugin_and_shows_what_an_update_changes() {
    let (mut e, game, _, config) = editor();
    let trash = trash();
    let repo = config.parent().unwrap().join("kits");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let ron = |name: &str, version: &str| format!("(name: {name:?}, version: {version:?})");
    let commit = |message: &str| {
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", message]);
    };
    write(repo.join("glow/plugin.ron"), &ron("Glow", "1.0.0"));
    write(repo.join("glow/glow.luau"), "return 1\n");
    commit("Glow");
    let path = repo.display().to_string().replace('\\', "/");
    let url = format!("file:///{}", path.trim_start_matches('/'));

    open_plugins(&mut e);
    assert!(dialog(&e).check.is_none(), "no plugin came from an address");
    let d = dialog(&e);
    click(&mut e, d.shell.nav[1]);
    let add = |e: &mut Editor, text: &str| {
        let d = dialog(e);
        e.tree
            .get_as_mut::<TextInput>(d.address_field)
            .unwrap()
            .set_text(text);
        click(e, d.add_address);
    };
    add(&mut e, "kits");
    let note = &app(&e).plugins.note;
    assert!(note.contains("is not an address"), "{note}");

    // One plugin, new to the game: added at once.
    add(&mut e, &url);
    assert!(app(&e).plugins.busy.starts_with("Getting "));
    step(&mut e, Input::default());
    let button = dialog(&e).add_address;
    assert!(e.tree.get_as::<Button>(button).unwrap().is_disabled());
    wait_for_git(&mut e);
    assert_eq!(app(&e).plugins.note, "Added Glow 1.0.0, and turned it on");
    assert!(file(&game).is_enabled("glow"));
    assert!(game.join("plugins.lock").is_file());
    assert!(!e.tree.get_as::<Button>(button).unwrap().is_disabled());

    // A choice, and one the game has from elsewhere: listed, not taken.
    write(repo.join("glow/plugin.ron"), &ron("Glow", "1.1.0"));
    write(repo.join("kit/plugin.ron"), &ron("Kit", "7.0.0"));
    commit("Glow warmer, and a kit");
    add(&mut e, &url);
    wait_for_git(&mut e);
    let d = dialog(&e);
    let ids: Vec<&str> = d.offers.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["glow", "kit"]);
    assert_eq!(version_in(&game, "kit"), "1.0.0");
    click(&mut e, d.offers[1].1.unwrap());
    assert_eq!(version_in(&game, "kit"), "7.0.0");
    assert_eq!(dialog(&e).offers[1].1, None, "it is in the game now");

    // What changed is shown first, and what the game changed itself.
    write(game.join("plugins/glow/glow.luau"), "return 9\n");
    let d = dialog(&e);
    click(&mut e, d.shell.nav[0]);
    let check = dialog(&e).check.unwrap();
    click(&mut e, check);
    wait_for_git(&mut e);
    assert_eq!(app(&e).plugins.note, "1 newer version: see what changed");
    assert_eq!(version_in(&game, "glow"), "1.0.0", "not taken yet");
    let words: Vec<String> = e
        .tree
        .iter()
        .filter_map(|(id, _)| Some(e.tree.get_as::<Label>(id)?.text.clone()))
        .collect();
    assert!(words.iter().any(|w| w == "•  Glow warmer, and a kit"));
    let update = &app(&e).plugins.updates["glow"];
    assert!(update.warning().unwrap().contains("glow.luau"));
    let d = dialog(&e);
    assert_eq!(d.updates.len(), 1);
    click(&mut e, d.updates[0].1);
    assert_eq!(version_in(&game, "glow"), "1.1.0");
    let old = std::fs::read_to_string(trash.join("glow/glow.luau")).unwrap();
    assert_eq!(old, "return 9\n");
    assert!(app(&e).plugins.updates.is_empty());

    // A folder that is gone.
    let d = dialog(&e);
    click(&mut e, d.shell.primary);
    std::fs::remove_dir_all(game.join("plugins/glow")).unwrap();
    open_plugins(&mut e);
    let d = dialog(&e);
    let row = d.rows.iter().find(|r| r.id == "glow").unwrap();
    click(&mut e, row.restore.unwrap());
    wait_for_git(&mut e);
    assert_eq!(app(&e).plugins.note, "Glow is back, as it was");
    assert_eq!(version_in(&game, "glow"), "1.1.0");

    // An update shown goes with the plugin it is for.
    write(repo.join("glow/plugin.ron"), &ron("Glow", "1.2.0"));
    commit("Glow once more");
    let d = dialog(&e);
    click(&mut e, d.check.unwrap());
    wait_for_git(&mut e);
    let d = dialog(&e);
    assert_eq!(d.updates.len(), 1);
    let row = d.rows.iter().find(|r| r.id == "glow").unwrap();
    click(&mut e, row.remove);
    assert!(app(&e).plugins.updates.is_empty() && dialog(&e).updates.is_empty());

    // Closing drops what git was asked.
    let d = dialog(&e);
    click(&mut e, d.check.unwrap());
    press(&mut e, Key::Escape);
    assert!(app(&e).plugins.busy.is_empty() && !dialog(&e).is_open(&e.tree));
}

/// ADR-164: what a command replaced in the files goes back when it fails,
/// as its work on the scene does.
#[test]
fn a_command_that_fails_puts_back_the_text_it_replaced() {
    let (mut e, game, _, _) = editor();
    write(game.join("notes/plan.md"), "gold\n");
    let code = "editor.command({ title = \"Rename\", run = function()\n\
                    editor.replace_in_project(\"gold\", \"coins\", { apply = true })\n\
                    if fails ~= false then error(\"no luck\") end\n\
                end })\n";
    let main = game.join("plugins/kit/editor/main.luau");
    write(main.clone(), code);
    wait_for_files(&mut e);
    pick_command(&mut e, "Rename");
    assert!(said(&e, "no luck"));
    let read = || std::fs::read_to_string(game.join("notes/plan.md")).unwrap();
    assert_eq!(read(), "gold\n");
    write(main, &format!("local fails = false\n{code}"));
    wait_for_files(&mut e);
    pick_command(&mut e, "Rename");
    assert_eq!(read(), "coins\n");
}
