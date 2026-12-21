//! Aseprite files in the editor (v0.5 A1), headless: the Project tab lists
//! one with its size, a drag onto the preview makes an `AnimatedSprite`
//! that plays it, and the inspector lists its clips and slices.

use ember_core::math::Rect;
use ember_core::{ClassDB, MainLoop};
use ember_editor::app::{
    DockTab, EditorApp, EditorLayout, Outline, ProjectTab, build_app_tree, panel,
};
use ember_editor::project::{NewGame, TEMPLATES, open_project};
use ember_input::{Input, InputSink};
use ember_scene::{NodeId, SceneLoop};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

fn temp(what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-ase-{what}-{}-{}",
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

/// A Platformer game in a temp folder, open in the editor, `more` adding
/// files to it before it opens.
fn editor_with(more: impl FnOnce(&Path)) -> (Editor, PathBuf, PathBuf) {
    let home = temp("game");
    let trash = trash();
    let mut g = NewGame::new(&home);
    g.name = "Dock".into();
    g.slug = "dock".into();
    g.template = TEMPLATES.iter().position(|t| t.id == "platformer").unwrap();
    let dir = g.create().unwrap();
    more(&dir);
    let mut classes = ClassDB::new();
    ember_scene::register_builtin(&mut classes);
    let opened = open_project(&dir, Arc::new(classes)).unwrap();
    let mut e = SceneLoop::new(
        build_app_tree(opened.app),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1100.0, 700.0),
    );
    assert!(e.init());
    e.draw();
    idle(&mut e);
    idle(&mut e);
    (e, dir, trash)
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
    e.tree.get(root).unwrap().as_any().downcast_ref().unwrap()
}

fn tab(e: &Editor) -> ProjectTab {
    panel::<Outline>(&e.tree).unwrap().project.clone()
}

fn mouse(pos: Vec2, pressed: bool, down: bool, released: bool) -> Input {
    Input {
        mouse_pos: pos,
        mouse_left_pressed: pressed,
        mouse_left_down: down,
        mouse_left_released: released,
        ..Input::default()
    }
}

/// The middle of a button, a field or a row.
#[track_caller]
fn centre(e: &Editor, id: NodeId) -> Vec2 {
    let r = if let Some(b) = e.tree.get_as::<Button>(id) {
        b.rect()
    } else if let Some(f) = e.tree.get_as::<TextInput>(id) {
        f.rect()
    } else {
        e.tree
            .get_as::<Panel>(id)
            .expect("a button or a row")
            .rect()
    };
    assert!(r.w > 0.0 && r.h > 0.0, "laid out");
    Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[track_caller]
fn click(e: &mut Editor, id: NodeId) {
    let pos = centre(e, id);
    step(e, mouse(pos, true, true, false));
    step(e, mouse(pos, false, false, true));
    idle(e);
    idle(e);
}

#[track_caller]
fn row(e: &Editor, rel: &str) -> NodeId {
    tab(e).row(rel).unwrap_or_else(|| panic!("no row {rel}"))
}

fn rels(e: &Editor) -> Vec<String> {
    tab(e).rels()
}
fn show_project(e: &mut Editor) {
    let b = panel::<Outline>(&e.tree).unwrap().project_tab;
    click(e, b);
    assert_eq!(panel::<Outline>(&e.tree).unwrap().tab, DockTab::Project);
}

/// Press on `from`, move to `to` with the button held, release there.
fn drag(e: &mut Editor, from: Vec2, to: Vec2) {
    step(e, mouse(from, true, true, false));
    step(e, mouse((from + to) / 2.0, false, true, false));
    step(e, mouse(to, false, true, false));
    step(e, mouse(to, false, false, true));
    idle(e);
    idle(e);
}

use ember_aseprite::Direction;
use ember_aseprite::builder::AseBuilder;

/// 4 × 2 pixels, three frames; `walk` loops, `hit` goes there and back
/// once (a ping-pong with repeat 2: each way is one repeat).
fn hero() -> Vec<u8> {
    let mut b = AseBuilder::rgba(4, 2);
    let layer = b.layer("art");
    for ms in [100u16, 100, 200] {
        let f = b.frame(ms);
        b.cel(f, layer, 0, 0, 4, 2, &[200, 0, 0, 255].repeat(8));
    }
    b.tag("walk", 0, 2);
    b.tag_with("hit", 0, 2, Direction::PingPong, 2);
    b.slice("body", 1, 0, 2, 2);
    b.slice_nine("panel", (0, 0, 4, 2), (1, 1, 2, 1));
    b.build()
}

/// Every label's text in the window.
fn labels(e: &Editor) -> Vec<String> {
    e.tree
        .iter()
        .filter_map(|(_, n)| n.as_any().downcast_ref::<Label>().map(|l| l.text.clone()))
        .collect()
}

#[test]
fn an_aseprite_file_drops_as_an_animated_sprite_with_its_clips_listed() {
    let (mut e, dir, _) =
        editor_with(|dir| std::fs::write(dir.join("hero.aseprite"), hero()).unwrap());
    show_project(&mut e);
    assert!(rels(&e).contains(&"hero.aseprite".to_string()));
    // Its size and frames are the row's detail.
    let t = tab(&e);
    assert_eq!(
        t.row_texts(&e.tree, "hero.aseprite"),
        ["hero", ".aseprite", "4 × 2, 3 frames"]
    );
    let r = row(&e, "hero.aseprite");
    click(&mut e, r);
    assert_eq!(
        app(&e).status,
        "hero.aseprite: drag it onto the scene view to add an AnimatedSprite"
    );

    // Drag it onto the preview: an AnimatedSprite that plays at once.
    let layout = EditorLayout::new(Vec2::new(1100.0, 700.0));
    let p = layout.preview();
    let at = Vec2::new(p.x + p.w * 0.5, p.y + p.h * 0.5);
    let before = app(&e).doc.outline().len();
    let from = centre(&e, row(&e, "hero.aseprite"));
    drag(&mut e, from, at);
    let doc = &app(&e).doc;
    assert_eq!(doc.outline().len(), before + 1);
    let node = app(&e).selected.unwrap();
    assert_eq!(doc.class_of(node), Some("AnimatedSprite"));
    assert_eq!(doc.tree().get(node).unwrap().name(), "Hero");
    assert_eq!(doc.property_text(node, "frames").unwrap(), "hero.aseprite");
    assert_eq!(doc.property_text(node, "playing").unwrap(), "true");
    assert_eq!(app(&e).status, "Added hero.aseprite (Ctrl+Z to undo)");

    // The sheet loaded, and the inspector lists what the file holds.
    idle(&mut e);
    idle(&mut e);
    idle(&mut e);
    let sprite = app(&e)
        .doc
        .tree()
        .get_as::<ember_scene::AnimatedSprite>(node)
        .unwrap();
    assert!(sprite.aseprite().is_some(), "loaded in the edit view");
    let text = labels(&e);
    assert!(
        text.contains(&"walk · 3 frames · 0.40 s · loops".to_string()),
        "{text:?}"
    );
    assert!(
        text.contains(&"hit · 5 frames · 0.60 s · ping-pong · plays once".to_string()),
        "{text:?}"
    );
    assert!(text.contains(&"slice body · 2 × 2".to_string()), "{text:?}");
    assert!(
        text.contains(&"slice panel · 4 × 2 · nine-patch".to_string()),
        "{text:?}"
    );

    // The artist saves the file again: the edit view shows it, no Play.
    let mut b = AseBuilder::rgba(4, 2);
    let layer = b.layer("art");
    for _ in 0..2 {
        let f = b.frame(50);
        b.cel(f, layer, 0, 0, 4, 2, &[0, 200, 0, 255].repeat(8));
    }
    b.tag("run", 0, 1);
    let path = dir.join("hero.aseprite");
    std::fs::write(&path, b.build()).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(300))
        .unwrap();
    for _ in 0..60 {
        idle(&mut e);
    }
    let text = labels(&e);
    assert!(
        text.contains(&"run · 2 frames · 0.10 s · loops".to_string()),
        "{text:?}"
    );
    assert!(!text.iter().any(|t| t.starts_with("walk")), "{text:?}");
}

#[test]
fn a_png_saved_again_shows_in_the_scene_view() {
    let png = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test_fixtures/pixel.png");
    let (mut e, dir, _) = editor_with(|dir| {
        std::fs::copy(&png, dir.join("pixel.png")).unwrap();
    });
    show_project(&mut e);
    let layout = EditorLayout::new(Vec2::new(1100.0, 700.0));
    let p = layout.preview();
    let at = Vec2::new(p.x + p.w * 0.5, p.y + p.h * 0.5);
    let from = centre(&e, row(&e, "pixel.png"));
    drag(&mut e, from, at);
    idle(&mut e);
    idle(&mut e);
    let node = app(&e).selected.unwrap();
    let texture = |e: &Editor| {
        app(e)
            .doc
            .tree()
            .get_as::<ember_scene::Sprite>(node)
            .unwrap()
            .loaded_texture()
            .unwrap()
            .0
    };
    let before = texture(&e);

    std::fs::copy(&png, dir.join("pixel.png")).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(dir.join("pixel.png"))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(300))
        .unwrap();
    for _ in 0..60 {
        idle(&mut e);
    }
    assert_ne!(texture(&e), before, "the sprite takes the reloaded texture");
}
