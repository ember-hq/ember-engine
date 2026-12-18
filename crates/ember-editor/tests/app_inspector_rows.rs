//! The inspector's rows (v0.4 D7.5), headless: readable names, a
//! checkbox, an enum list, a colour's hex field and picker, degrees for
//! `rotation`, a label scrub and a reset to the class default (one undo
//! step each), and folds kept per class.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{Color, MainLoop, Variant};
use ember_editor::Document;
use ember_editor::app::{EditorApp, Inspector, PropRow, build_app_tree, panel};
use ember_input::{Input, InputSink, Key};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://rows",
    nodes: [
        (name: "Level", class: "Node2D"),
        (
            name: "Back",
            class: "Shape2D",
            parent: ".",
            properties: {"position": Vec2(100.0, 100.0), "radius": Float(30.0)},
        ),
        (name: "Look", class: "Shape2D", parent: "."),
    ],
)"#;

fn editor() -> Editor {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "ember-editor-rows-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("level.escene"), SCENE).unwrap();
    let doc = Document::open_with(
        dir.join("level.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut e = SceneLoop::new(
        build_app_tree(EditorApp::new(doc)),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 1100.0),
    );
    assert!(e.init());
    e.draw();
    idle(&mut e);
    e
}

fn step(e: &mut Editor, input: Input) -> bool {
    e.set_input(input);
    let running = e.process(1.0 / 60.0);
    e.draw();
    running
}

fn idle(e: &mut Editor) -> bool {
    step(e, Input::default())
}

fn app(e: &Editor) -> &EditorApp {
    let root = e.tree.root().unwrap();
    e.tree.get_as::<EditorApp>(root).unwrap()
}

fn select(e: &mut Editor, path: &str) {
    let root = e.tree.root().unwrap();
    let app = e.tree.get_as_mut::<EditorApp>(root).unwrap();
    let id = app.doc.find(path).unwrap();
    app.select(Some(id));
    idle(e);
    idle(e);
}

fn inspector(e: &Editor) -> Inspector {
    panel::<Inspector>(&e.tree).unwrap().clone()
}

fn row(e: &Editor, key: &str) -> PropRow {
    inspector(e)
        .rows
        .iter()
        .find(|r| r.key == key)
        .cloned()
        .unwrap_or_else(|| panic!("no row {key}"))
}

fn prop(e: &Editor, path: &str, key: &str) -> Variant {
    let id = app(e).doc.find(path).unwrap();
    app(e)
        .doc
        .properties(id)
        .unwrap()
        .into_iter()
        .find(|(k, _)| *k == key)
        .unwrap()
        .1
}

fn undo_len(e: &Editor) -> usize {
    app(e).doc.undo_stack().len()
}

fn rect(e: &Editor, id: NodeId) -> Rect {
    let n = e.tree.get(id).unwrap().as_any();
    n.downcast_ref::<Button>()
        .map(|b| b.rect())
        .or_else(|| n.downcast_ref::<Label>().map(|p| p.rect()))
        .or_else(|| n.downcast_ref::<TextInput>().map(|p| p.rect()))
        .or_else(|| n.downcast_ref::<ProgressBar>().map(|p| p.rect()))
        .or_else(|| n.downcast_ref::<HBox>().map(|p| p.rect()))
        .unwrap()
}

fn centre(e: &Editor, id: NodeId) -> Vec2 {
    let r = rect(e, id);
    Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn mouse(pos: Vec2, pressed: bool, down: bool, released: bool, held: &[Key]) -> Input {
    Input {
        mouse_pos: pos,
        mouse_left_pressed: pressed,
        mouse_left_down: down,
        mouse_left_released: released,
        keys_down: held.to_vec(),
        ..Input::default()
    }
}

fn click(e: &mut Editor, id: NodeId) {
    let at = centre(e, id);
    step(e, mouse(at, true, true, false, &[]));
    step(e, mouse(at, false, false, true, &[]));
    idle(e);
}

/// Drag from `from` by `dx`, in a few moves, with `held` keys down.
fn drag(e: &mut Editor, from: Vec2, dx: f32, held: &[Key]) {
    step(e, mouse(from, true, true, false, held));
    for i in 1..=4 {
        let at = from + Vec2::new(dx * i as f32 / 4.0, 0.0);
        step(e, mouse(at, false, true, false, held));
    }
    step(
        e,
        mouse(from + Vec2::new(dx, 0.0), false, false, true, held),
    );
    idle(e);
}

fn type_enter(e: &mut Editor, field: NodeId, text: &str) {
    click(e, field);
    e.tree
        .get_as_mut::<TextInput>(field)
        .unwrap()
        .set_text(text);
    step(
        e,
        Input {
            keys_pressed: vec![Key::Enter],
            keys_down: vec![Key::Enter],
            ..Input::default()
        },
    );
    idle(e);
    idle(e);
}

fn field_text(e: &Editor, id: NodeId) -> String {
    e.tree.get_as::<TextInput>(id).unwrap().text().to_string()
}

#[test]
fn rows_read_as_words_with_a_checkbox_a_list_and_a_hex_colour() {
    let mut e = editor();
    select(&mut e, "Back");
    let shadow_label = e
        .tree
        .get_as::<Label>(row(&e, "casts_shadow").label)
        .unwrap();
    assert_eq!(shadow_label.text, "Casts shadow");
    assert!(shadow_label.base().tooltip.starts_with("casts_shadow: "));
    // A bool is a checkbox with no words: a tick when on.
    let filled = inspector(&e).button("filled").unwrap();
    assert_eq!(e.tree.get_as::<Button>(filled).unwrap().text, "✓");
    let shadow = inspector(&e).button("casts_shadow").unwrap();
    assert_eq!(e.tree.get_as::<Button>(shadow).unwrap().text, "");
    // An enum shows its name with a list arrow.
    let shape = inspector(&e).button("shape").unwrap();
    let b = e.tree.get_as::<Button>(shape).unwrap();
    assert_eq!((b.text.as_str(), b.hint.as_str()), ("Rect", "▼"));
    // A colour is a swatch and one hex field.
    assert_eq!(inspector(&e).fields("color").len(), 1);
    assert_eq!(field_text(&e, inspector(&e).fields("color")[0]), "#FFFFFF");
    assert!(inspector(&e).swatch("color").is_some());
    // A vector has X and Y letters; numbers drop trailing zeros.
    assert_eq!(row(&e, "position").axes.len(), 2);
    assert_eq!(field_text(&e, inspector(&e).fields("radius")[0]), "30");
    // A click on the checkbox flips the bool, one undo step.
    let before = undo_len(&e);
    click(&mut e, filled);
    assert_eq!(prop(&e, "Back", "filled"), Variant::Bool(false));
    assert_eq!(undo_len(&e), before + 1);
    let filled = inspector(&e).button("filled").unwrap();
    assert_eq!(e.tree.get_as::<Button>(filled).unwrap().text, "");
}

#[test]
fn a_list_opens_under_its_button_and_a_pick_is_one_undo_step() {
    let mut e = editor();
    select(&mut e, "Back");
    let shape = inspector(&e).button("shape").unwrap();
    click(&mut e, shape);
    let list = inspector(&e).ui.list;
    let names: Vec<&str> = list.items.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names, ["Rect", "Circle", "Polygon"]);
    let circle = list.items[1].0;
    let before = undo_len(&e);
    click(&mut e, circle);
    assert_eq!(prop(&e, "Back", "shape"), Variant::String("Circle".into()));
    assert_eq!(undo_len(&e), before + 1);
    assert!(!inspector(&e).ui.list.is_open(), "a pick closes it");
    // Escape closes an open list, and does not quit.
    let shape = inspector(&e).button("shape").unwrap();
    click(&mut e, shape);
    assert!(inspector(&e).ui.list.is_open());
    let running = step(
        &mut e,
        Input {
            keys_pressed: vec![Key::Escape],
            keys_down: vec![Key::Escape],
            ..Input::default()
        },
    );
    assert!(running && idle(&mut e));
    assert!(!inspector(&e).ui.list.is_open());
}

#[test]
fn a_hex_colour_sets_the_colour_and_a_picker_bar_drag_is_one_undo_step() {
    let mut e = editor();
    select(&mut e, "Back");
    let before = undo_len(&e);
    let f = inspector(&e).fields("color")[0];
    type_enter(&mut e, f, "#FF0000");
    assert_eq!(
        prop(&e, "Back", "color"),
        Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0))
    );
    assert_eq!(undo_len(&e), before + 1);
    // The swatch opens the picker; dragging its green bar is one step.
    let swatch = inspector(&e).swatch("color").unwrap();
    click(&mut e, swatch);
    let picker = inspector(&e).ui.color;
    assert!(picker.is_open());
    assert_eq!(field_text(&e, picker.hex), "#FF0000");
    let bar = rect(&e, picker.bars[1]);
    let from = Vec2::new(bar.x + 1.0, bar.y + bar.h / 2.0);
    drag(&mut e, from, bar.w - 2.0, &[]);
    let Variant::Color(c) = prop(&e, "Back", "color") else {
        panic!()
    };
    assert!(c.g > 0.95 && c.r > 0.95, "{c:?}");
    assert_eq!(undo_len(&e), before + 2, "the whole drag is one step");
}

#[test]
fn rotation_shows_degrees_and_takes_them() {
    let mut e = editor();
    select(&mut e, "Back");
    let f = inspector(&e).fields("rotation")[0];
    type_enter(&mut e, f, "90");
    let Variant::Float(r) = prop(&e, "Back", "rotation") else {
        panic!()
    };
    assert!((r - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "{r}");
    assert_eq!(field_text(&e, inspector(&e).fields("rotation")[0]), "90");
}

#[test]
fn dragging_a_label_scrubs_the_number_as_one_undo_step() {
    let mut e = editor();
    select(&mut e, "Back");
    let before = undo_len(&e);
    let label = row(&e, "radius").label;
    let at = centre(&e, label);
    drag(&mut e, at, 40.0, &[]);
    assert_eq!(prop(&e, "Back", "radius"), Variant::Float(34.0));
    assert_eq!(undo_len(&e), before + 1);
    // Shift is ten times finer.
    let label = row(&e, "radius").label;
    let at = centre(&e, label);
    drag(&mut e, at, 40.0, &[Key::LeftShift]);
    let Variant::Float(r) = prop(&e, "Back", "radius") else {
        panic!()
    };
    assert!((r - 34.4).abs() < 1e-4, "{r}");
    // A vector's Y letter scrubs y only.
    let y = row(&e, "position").axes[1];
    let at = centre(&e, y);
    drag(&mut e, at, -20.0, &[]);
    assert_eq!(
        prop(&e, "Back", "position"),
        Variant::Vec2(Vec2::new(100.0, 98.0))
    );
    assert_eq!(undo_len(&e), before + 3);
    // Undo takes the whole last scrub back.
    let root = e.tree.root().unwrap();
    e.tree
        .get_as_mut::<EditorApp>(root)
        .unwrap()
        .doc
        .undo()
        .unwrap();
    assert_eq!(
        prop(&e, "Back", "position"),
        Variant::Vec2(Vec2::new(100.0, 100.0))
    );
}

#[test]
fn the_reset_button_shows_on_hover_and_puts_the_default_back() {
    let mut e = editor();
    select(&mut e, "Back");
    let r = row(&e, "radius");
    let reset = r.reset.unwrap();
    assert!(r.differs(), "30 is not Shape2D's 16");
    assert!(!row(&e, "sides").differs());
    // Shown only while the pointer is on the row.
    let at = centre(&e, r.row);
    step(&mut e, mouse(at, false, false, false, &[]));
    step(&mut e, mouse(at, false, false, false, &[]));
    let tint = e.tree.get_as::<Button>(reset).unwrap();
    let shown = |b: &Button| {
        b.icon
            .and_then(|i| i.tint)
            .map(|c| c.a)
            .or(b.text_color.map(|c| c.a))
            .unwrap_or(0.0)
    };
    assert!(shown(tint) > 0.5, "shown on hover");
    assert!(
        inspector(&e)
            .ui
            .hovered
            .as_ref()
            .is_some_and(|(_, k)| k == "radius")
    );
    let before = undo_len(&e);
    click(&mut e, reset);
    assert_eq!(prop(&e, "Back", "radius"), Variant::Float(16.0));
    assert_eq!(undo_len(&e), before + 1);
    assert!(!row(&e, "radius").differs());
    idle(&mut e);
    let sides = row(&e, "sides").reset.unwrap();
    assert!(
        shown(e.tree.get_as::<Button>(sides).unwrap()) < 0.01,
        "clear away from the pointer"
    );
}

#[test]
fn a_folded_section_is_kept_for_its_class() {
    let mut e = editor();
    select(&mut e, "Back");
    let i = inspector(&e);
    let titles: Vec<String> = i
        .captions
        .iter()
        .map(|&c| e.tree.get_as::<Button>(c).unwrap().text.clone())
        .collect();
    assert!(titles[0].contains("TRANSFORM"), "{titles:?}");
    assert!(titles[1].contains("SHAPE 2D"), "{titles:?}");
    click(&mut e, i.captions[1]);
    assert!(inspector(&e).fields("radius").is_empty(), "folded");
    assert!(!inspector(&e).fields("position").is_empty());
    // Another node of the class shows it folded too; the root's class
    // has its own.
    select(&mut e, "");
    assert_eq!(inspector(&e).captions.len(), 1, "Node2D: Transform only");
    assert!(!inspector(&e).fields("position").is_empty());
    select(&mut e, "Look");
    assert!(inspector(&e).fields("radius").is_empty());
    let header = inspector(&e).captions[1];
    click(&mut e, header);
    assert!(!inspector(&e).fields("radius").is_empty(), "unfolded");
}
