//! D9 (ADR-113) in the editor window, headless: unsaved work is copied
//! in the editor's own folder; after a crash the next start asks to
//! restore it, as unsaved changes; the game's files are never written
//! by an autosave.

use ember_assets::storage::Storage;
use ember_core::math::Rect;
use ember_core::{ClassDB, MainLoop};
use ember_editor::app::{EditorApp, OpenScript, UnsavedAlert, build_app_tree, panel};
use ember_editor::project::{NewGame, TEMPLATES, open_project};
use ember_editor::recovery::RecoveryStore;
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

/// The editor that wrote a copy is gone.
fn gone(_: u32, _: &Path) -> bool {
    false
}

/// The editor that wrote a copy still runs (a second window).
fn running(_: u32, _: &Path) -> bool {
    true
}

struct Rig {
    /// The game's folder.
    game: PathBuf,
    /// The editor's own settings folder.
    config: PathBuf,
}

fn rig(what: &str) -> Rig {
    static N: AtomicU32 = AtomicU32::new(0);
    let home = std::env::temp_dir().join(format!(
        "ember-editor-autosave-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut g = NewGame::new(&home);
    g.name = "Autosaved".into();
    g.slug = "autosaved".into();
    g.template = TEMPLATES.iter().position(|t| t.id == "empty").unwrap();
    let game = g.create().unwrap();
    std::fs::write(game.join("hello.luau"), "print(\"on disk\")\n").unwrap();
    let config = home.join("config");
    std::fs::create_dir_all(&config).unwrap();
    Rig { game, config }
}

impl Rig {
    /// An editor on the game; `alive` tells whether other editors run.
    fn start(&self, alive: fn(u32, &Path) -> bool) -> Editor {
        let mut classes = ClassDB::new();
        ember_scene::register_builtin(&mut classes);
        let opened = open_project(&self.game, Arc::new(classes)).unwrap();
        let app = opened
            .app
            .with_storage(Storage::in_dir("ember-editor", self.config.clone()))
            .with_recovery(RecoveryStore::in_dir(&self.config).with_liveness(alive));
        let mut e = SceneLoop::new(
            build_app_tree(app),
            MockRenderer::new(),
            MockAudio::new(),
            Rect::new(0.0, 0.0, 1100.0, 700.0),
        );
        assert!(e.init());
        e.draw();
        for _ in 0..3 {
            step(&mut e, Input::default(), 1.0 / 60.0);
        }
        e
    }

    fn scene(&self) -> PathBuf {
        self.game.join("scenes/main.escene")
    }

    /// The recovery copies on disk.
    fn copies(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            let Ok(read) = std::fs::read_dir(dir) else {
                return;
            };
            for e in read.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "copy") {
                    out.push(p);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.config.join("recovery"), &mut out);
        out
    }
}

fn step(e: &mut Editor, input: Input, dt: f32) -> bool {
    e.set_input(input);
    let running = e.process(dt);
    e.draw();
    running
}

/// `seconds` of editor time, a second a frame.
fn wait(e: &mut Editor, seconds: u32) {
    for _ in 0..seconds {
        step(e, Input::default(), 1.0);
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

/// Edit the scene: its root is renamed.
fn edit(e: &mut Editor, name: &str) {
    let a = app_mut(e);
    let root = a.doc.root();
    a.doc.rename_node(root, name).unwrap();
}

fn alert_open(e: &Editor) -> bool {
    panel::<UnsavedAlert>(&e.tree).unwrap().is_open(&e.tree)
}

fn alert_text(e: &Editor) -> String {
    let a = panel::<UnsavedAlert>(&e.tree).unwrap().alert.clone();
    std::iter::once(a.title)
        .chain(a.lines.iter().copied())
        .map(|l| e.tree.get_as::<Label>(l).unwrap().text.clone())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn click(e: &mut Editor, id: ember_scene::NodeId) {
    let r = e.tree.get_as::<Button>(id).unwrap().rect();
    let pos = Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
    for input in [
        Input {
            mouse_pos: pos,
            mouse_left_pressed: true,
            mouse_left_down: true,
            ..Input::default()
        },
        Input {
            mouse_pos: pos,
            mouse_left_released: true,
            ..Input::default()
        },
        Input::default(),
    ] {
        step(e, input, 1.0 / 60.0);
    }
}

fn answer(e: &mut Editor, which: fn(&ember_editor::app::Alert) -> ember_scene::NodeId) {
    let a = panel::<UnsavedAlert>(&e.tree).unwrap().alert.clone();
    click(e, which(&a));
}

fn restore(e: &mut Editor) {
    answer(e, |a| a.primary);
}
fn discard(e: &mut Editor) {
    answer(e, |a| a.danger);
}
fn later(e: &mut Editor) {
    answer(e, |a| a.cancel);
}

fn root_name(e: &Editor) -> String {
    let d = &app(e).doc;
    d.tree().get(d.root()).unwrap().name().to_string()
}

/// A crashed editor: edited, copied, then gone (nothing cleaned up).
fn crash(r: &Rig) {
    let mut e = r.start(gone);
    assert!(!alert_open(&e));
    edit(&mut e, "Crashed");
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 1, "a copy a moment after the change");
    drop(e);
}

#[test]
fn a_crash_is_restored_as_unsaved_work_and_the_real_file_is_left_alone() {
    let r = rig("crash");
    let before = std::fs::read(r.scene()).unwrap();
    crash(&r);
    assert_eq!(
        std::fs::read(r.scene()).unwrap(),
        before,
        "an autosave never writes the game's files"
    );
    let mut e = r.start(gone);
    assert!(alert_open(&e), "the question is shown at start");
    let text = alert_text(&e);
    assert!(text.contains("Restore your unsaved work?"), "{text}");
    assert!(text.contains("main.escene"), "{text}");
    let home = r.game.parent().unwrap().to_string_lossy().into_owned();
    assert!(!text.contains(&home), "no path in the question: {text}");
    restore(&mut e);
    assert!(!alert_open(&e));
    assert_eq!(root_name(&e), "Crashed");
    assert!(app(&e).doc.is_dirty(), "restored work is unsaved");
    assert!(
        app(&e).status.contains("Restored 1 file"),
        "{}",
        app(&e).status
    );
    assert!(!app(&e).status.contains(&home));
    assert_eq!(std::fs::read(r.scene()).unwrap(), before, "still unsaved");
    // The user decides: Save writes the file, and the copy goes.
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 1, "the restored work is copied again");
    step(
        &mut e,
        Input {
            keys_pressed: vec![Key::S, Key::LeftControl],
            keys_down: vec![Key::S, Key::LeftControl],
            ..Input::default()
        },
        1.0 / 60.0,
    );
    assert!(!app(&e).doc.is_dirty());
    assert!(
        std::fs::read_to_string(r.scene())
            .unwrap()
            .contains("Crashed")
    );
    wait(&mut e, 3);
    assert!(r.copies().is_empty(), "saved work needs no copy");
}

#[test]
fn discard_deletes_the_copies_and_later_keeps_them() {
    let r = rig("answers");
    crash(&r);
    let mut e = r.start(gone);
    assert!(alert_open(&e));
    later(&mut e);
    assert!(!alert_open(&e));
    assert_eq!(root_name(&e), "Main", "nothing was restored");
    assert!(!app(&e).doc.is_dirty());
    wait(&mut e, 40);
    assert_eq!(r.copies().len(), 1, "Later keeps the copy");
    drop(e);
    let mut e = r.start(gone);
    assert!(alert_open(&e), "asked again at the next start");
    discard(&mut e);
    assert!(r.copies().is_empty());
    assert!(app(&e).status.contains("Discarded"));
    drop(e);
    assert!(!alert_open(&r.start(gone)));
}

#[test]
fn work_waiting_for_the_answer_is_not_overwritten_by_new_work() {
    let r = rig("later");
    crash(&r);
    let mut e = r.start(gone);
    later(&mut e);
    edit(&mut e, "Second");
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 2, "the old copy and the new one");
    drop(e);
    // Both are offered; the newest is restored.
    let mut e = r.start(gone);
    restore(&mut e);
    assert_eq!(root_name(&e), "Second");
}

#[test]
fn a_copy_of_an_editor_that_still_runs_is_not_offered() {
    let r = rig("window");
    let mut first = r.start(gone);
    edit(&mut first, "InWindowOne");
    wait(&mut first, 3);
    assert_eq!(r.copies().len(), 1);
    // A second window opens the same game while the first runs.
    let second = r.start(running);
    assert!(!alert_open(&second));
    assert_eq!(root_name(&second), "Main");
    assert_eq!(r.copies().len(), 1, "and it leaves the first's copy alone");
}

#[test]
fn a_corrupt_copy_is_skipped_with_a_message() {
    let r = rig("corrupt");
    crash(&r);
    let manifest = r
        .copies()
        .pop()
        .unwrap()
        .parent()
        .unwrap()
        .join("manifest.json");
    std::fs::write(manifest, "{ broken").unwrap();
    let e = r.start(gone);
    assert!(!alert_open(&e), "nothing usable to offer");
    assert!(
        app(&e).status.contains("could not be read"),
        "{}",
        app(&e).status
    );
    assert!(!app(&e).doc.is_dirty());
}

#[test]
fn a_damaged_scene_copy_is_skipped_when_restoring() {
    let r = rig("damaged");
    crash(&r);
    std::fs::write(r.copies().pop().unwrap(), "(this is not a scene").unwrap();
    let mut e = r.start(gone);
    assert!(alert_open(&e));
    restore(&mut e);
    assert!(!app(&e).doc.is_dirty());
    assert!(
        app(&e).status.contains("Nothing could be restored"),
        "{}",
        app(&e).status
    );
    assert_eq!(r.copies().len(), 1, "what did not open is not thrown away");
}

fn typed(path: &str, text: &str) -> OpenScript {
    OpenScript {
        path: path.into(),
        text: text.into(),
        saved: "print(\"on disk\")\n".into(),
        ..Default::default()
    }
}

/// "Quit again to drop them" is about the text that was there then.
#[test]
fn quitting_asks_again_about_a_script_changed_since() {
    use ember_editor::app::EditorCommand::Quit;
    let r = rig("rearm");
    let mut e = r.start(gone);
    // The one in front takes the text box's text, empty here: so the
    // scripts typed in are behind it.
    let front = OpenScript {
        path: "front.luau".into(),
        ..Default::default()
    };
    app_mut(&mut e).scripts = vec![front, typed("hello.luau", "one")];
    let quit = |e: &mut Editor| {
        app_mut(e).request(Quit);
        !step(e, Input::default(), 1.0 / 60.0)
    };
    assert!(!quit(&mut e), "asked about");
    assert!(app(&e).status.contains("hello.luau has unsaved changes"));
    let s = &mut app_mut(&mut e).scripts[1];
    s.saved = s.text.clone();
    s.text = "two".into();
    assert!(!quit(&mut e), "saved, then typed on: asked about again");
    app_mut(&mut e).scripts.push(typed("other.luau", "three"));
    assert!(!quit(&mut e), "another script: asked about too");
    assert!(app(&e).status.contains("other.luau"), "{}", app(&e).status);
    assert!(quit(&mut e), "the same again drops them");
}

#[test]
fn the_cross_of_one_script_does_not_close_another() {
    use ember_editor::app::EditorCommand::CloseScript;
    let r = rig("cross");
    let mut e = r.start(gone);
    app_mut(&mut e).scripts = vec![typed("a.luau", "one"), typed("b.luau", "two")];
    let close = |e: &mut Editor, i| {
        app_mut(e).request(CloseScript(i));
        step(e, Input::default(), 1.0 / 60.0);
        app(e).scripts.len()
    };
    assert_eq!(close(&mut e, 0), 2, "asked about a");
    assert_eq!(close(&mut e, 1), 2, "asked about b, not closed");
    assert_eq!(close(&mut e, 1), 1, "b's cross again");
    assert_eq!(app(&e).scripts[0].path, "a.luau");
}

#[test]
fn the_question_says_when_the_file_changed_on_disk() {
    let r = rig("disk");
    crash(&r);
    let mut text = std::fs::read_to_string(r.scene()).unwrap();
    text.push_str("\n// edited elsewhere\n");
    std::fs::write(r.scene(), text).unwrap();
    let e = r.start(gone);
    assert!(alert_open(&e));
    assert!(
        alert_text(&e).contains("changed on disk"),
        "{}",
        alert_text(&e)
    );
}

#[test]
fn an_unsaved_script_comes_back_unsaved_too() {
    let r = rig("script");
    let mut e = r.start(gone);
    app_mut(&mut e).scripts.push(OpenScript {
        path: "hello.luau".into(),
        text: "print(\"typed, not saved\")\n".into(),
        saved: "print(\"on disk\")\n".into(),
        stamp: None,
        ..Default::default()
    });
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 1);
    drop(e);
    let mut e = r.start(gone);
    assert!(alert_open(&e), "{}", app(&e).status);
    assert!(alert_text(&e).contains("hello.luau"));
    restore(&mut e);
    let s = &app(&e).scripts[0];
    assert!(s.is_dirty());
    assert!(s.text.contains("typed, not saved"));
    // Not opened yet, so the text box holds another text: quitting (or
    // playing) must not put that one in its place.
    app_mut(&mut e).request(ember_editor::app::EditorCommand::Quit);
    step(&mut e, Input::default(), 1.0 / 60.0);
    let text = &app(&e).scripts[0].text;
    assert!(text.contains("typed, not saved"), "{text:?}");
    assert_eq!(
        std::fs::read_to_string(r.game.join("hello.luau")).unwrap(),
        "print(\"on disk\")\n"
    );
}

#[test]
fn a_clean_quit_removes_the_copies() {
    let r = rig("quit");
    let mut e = r.start(gone);
    edit(&mut e, "Quitting");
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 1);
    app_mut(&mut e).request(ember_editor::app::EditorCommand::Quit);
    step(&mut e, Input::default(), 1.0 / 60.0);
    assert!(alert_open(&e), "asks about the unsaved scene");
    app_mut(&mut e).request(ember_editor::app::EditorCommand::QuitWithoutSaving);
    let still_running = step(&mut e, Input::default(), 1.0 / 60.0);
    assert!(!still_running, "the editor quit");
    assert!(r.copies().is_empty(), "dropped on purpose, so no copy");
    assert!(!alert_open(&r.start(gone)));
}

#[test]
fn autosave_can_be_turned_off_in_the_settings() {
    let r = rig("off");
    std::fs::write(
        r.config.join("settings.json"),
        r#"{ "general": { "autosave": false } }"#,
    )
    .unwrap();
    let mut e = r.start(gone);
    edit(&mut e, "NoCopy");
    wait(&mut e, 90);
    assert!(r.copies().is_empty());
}

/// With no recovery copy, closing the game would lose a script for good.
#[test]
fn closing_the_game_asks_about_a_script_that_has_no_copy() {
    use ember_editor::app::{EditorCommand::Leave, start::StartMode};
    for autosave in [false, true] {
        let r = rig("leave");
        std::fs::write(
            r.config.join("settings.json"),
            format!(r#"{{ "general": {{ "autosave": {autosave} }} }}"#),
        )
        .unwrap();
        let mut e = r.start(gone);
        app_mut(&mut e).scripts.push(typed("hello.luau", "one"));
        app_mut(&mut e).request(Leave(StartMode::Home));
        step(&mut e, Input::default(), 1.0 / 60.0);
        let stays = panel::<UnsavedAlert>(&e.tree).is_some();
        assert_eq!(stays, !autosave, "autosave {autosave}");
        if autosave {
            assert_eq!(r.copies().len(), 1, "offered when it opens again");
        } else {
            assert!(app(&e).status.contains("close the game again"));
        }
    }
}

#[test]
fn the_interval_is_the_setting() {
    let r = rig("interval");
    std::fs::write(
        r.config.join("settings.json"),
        r#"{ "general": { "autosave_seconds": 60 } }"#,
    )
    .unwrap();
    let mut e = r.start(gone);
    edit(&mut e, "Slow");
    // The change itself is copied after a moment; later edits wait for
    // the interval or their own moment.
    wait(&mut e, 3);
    assert_eq!(r.copies().len(), 1);
}

#[test]
fn nothing_is_written_while_nothing_is_unsaved() {
    let r = rig("idle");
    let mut e = r.start(gone);
    wait(&mut e, 200);
    assert!(
        !r.config.join("recovery").exists(),
        "no folder, no copy, no write"
    );
}
