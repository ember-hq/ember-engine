//! The Sound tab (ADR-157), driven as a person does: strips and bars,
//! mute and solo, undo, changes made elsewhere and what Play sounds like.

use ember_assets::AssetServer;
use ember_core::MainLoop;
use ember_core::math::Rect;
use ember_editor::Document;
use ember_editor::app::{
    BottomTab, DockPlace, EditorApp, EditorCommand, Knob, SoundCommand, SoundPanel, Strips,
    build_app_tree, panel,
};
use ember_editor::listening::wav;
use ember_input::{Input, InputSink, Key};
use ember_scene::SceneLoop;
use ember_scene::sound_mix::{MixEffect, MixFile};
use ember_servers::{MockAudio, MockRenderer};
use ember_ui::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

type Editor = SceneLoop<MockRenderer, MockAudio>;

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://hum",
    nodes: [
        (name: "Root", class: "Node2D"),
        (name: "Hum", class: "MusicPlayer", parent: ".", properties: {
            "autoplay": Bool(true), "stream": String("hum.wav"),
        }),
    ],
)"#;

fn editor() -> (Editor, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-app-sound-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.escene"), SCENE).unwrap();
    std::fs::write(dir.join("hum.wav"), wav(&vec![[0.2; 2]; 4_800])).unwrap();
    let doc = Document::open_with(
        dir.join("a.escene"),
        ember_scene::builtin_classes(),
        AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let mut editor = EditorApp::new(doc);
    editor.scene_root = Some(dir.clone());
    let mut e = SceneLoop::new(
        build_app_tree(editor),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 1200.0, 800.0),
    );
    assert!(e.init());
    e.draw();
    settle(&mut e);
    command(
        &mut e,
        EditorCommand::OpenDock(DockPlace::Bottom(BottomTab::Sound)),
    );
    (e, dir)
}

fn step(e: &mut Editor, input: Input) {
    e.set_input(input);
    e.process(1.0 / 60.0);
    e.draw();
}

fn settle(e: &mut Editor) {
    // Long enough for the file to be looked at again.
    for _ in 0..20 {
        step(e, Input::default());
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

fn command(e: &mut Editor, c: EditorCommand) {
    app_mut(e).request(c);
    settle(e);
}

fn sound(e: &mut Editor, c: SoundCommand) {
    command(e, EditorCommand::Sound(c));
}

fn strips(e: &Editor) -> &Strips {
    let id = panel::<SoundPanel>(&e.tree).unwrap().strips;
    e.tree.get_as::<Strips>(id).unwrap()
}

fn click_at(e: &mut Editor, pos: glam::Vec2) {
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

/// A wheel over the strips, `by` points down.
fn scroll(e: &mut Editor, by: f32) {
    use ember_ui::prelude::Control;
    let r = strips(e).rect();
    step(
        e,
        Input {
            mouse_pos: glam::Vec2::new(r.x + r.w - 4.0, r.y + 30.0),
            mouse_wheel: glam::Vec2::new(0.0, -by),
            ..Input::default()
        },
    );
    settle(e);
}

fn file(dir: &Path) -> MixFile {
    MixFile::from_ron(&std::fs::read_to_string(dir.join("sound.emix")).unwrap()).unwrap()
}

fn strip_of(e: &Editor, name: &str) -> usize {
    let strips = &strips(e).show.strips;
    strips.iter().position(|s| s.name == name).unwrap()
}

#[test]
fn bars_and_switches_write_the_file_and_undo_takes_them_back() {
    let (mut e, dir) = editor();
    let effects = strip_of(&e, "effects");
    assert_eq!(strips(&e).show.strips.len(), 3);
    let name = strips(&e).strip_point(effects, 0);
    click_at(&mut e, name);
    assert_eq!(strips(&e).show.detail.name, "effects");
    assert!(!dir.join("sound.emix").exists(), "nothing changed yet");

    let half = strips(&e).detail_point("Volume", 0.5).unwrap();
    click_at(&mut e, half);
    assert!((file(&dir).groups["effects"].volume - 0.5).abs() < 0.02);

    let echo = strips(&e).detail_point("Echo", 0.05).unwrap();
    click_at(&mut e, echo);
    assert!(matches!(
        file(&dir).groups["effects"].effects[..],
        [MixEffect::Echo { .. }]
    ));
    // Under the other cards in a window this wide.
    scroll(&mut e, 400.0);
    let feedback = strips(&e).detail_point("feedback", 0.99).unwrap();
    click_at(&mut e, feedback);
    assert!(matches!(
        file(&dir).groups["effects"].effects[..],
        [MixEffect::Echo { feedback, .. }] if feedback > 0.85
    ));

    // Under what it ducks: nothing, music, voice.
    scroll(&mut e, -400.0);
    let on = strips(&e).detail_point("Ducks under", 0.9).unwrap();
    click_at(&mut e, on);
    assert_eq!(file(&dir).ducking[0].under, "music");

    sound(&mut e, SoundCommand::Undo);
    assert!(file(&dir).ducking.is_empty());
    sound(&mut e, SoundCommand::Redo);
    assert_eq!(file(&dir).ducking.len(), 1);
    for _ in 0..4 {
        sound(&mut e, SoundCommand::Undo);
    }
    assert!(!dir.join("sound.emix").exists(), "back to no file");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_dashed_strip_asks_for_a_name_and_makes_the_group() {
    let (mut e, dir) = editor();
    // Right after the last strip, past what fits: scrolled to.
    let over = strips(&e).strip_point(0, 0);
    step(
        &mut e,
        Input {
            mouse_pos: over,
            mouse_wheel: glam::Vec2::new(-900.0, 0.0),
            ..Input::default()
        },
    );
    settle(&mut e);
    let last = strips(&e).show.strips.len() - 1;
    let add = strips(&e).strip_point(last, 0) + glam::Vec2::new(36.0 + 6.0 + 22.0, 20.0);
    click_at(&mut e, add);
    assert!(!dir.join("sound.emix").exists(), "nothing made yet");
    step(
        &mut e,
        Input {
            chars_typed: vec!['c', 'a', 'v', 'e'],
            ..Input::default()
        },
    );
    step(
        &mut e,
        Input {
            keys_pressed: [ember_input::Key::Enter].into(),
            ..Input::default()
        },
    );
    settle(&mut e);
    assert!(file(&dir).groups.contains_key("cave"));
    assert_eq!(strips(&e).show.detail.name, "cave");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_change_made_elsewhere_shows_and_can_be_taken_back() {
    let (mut e, dir) = editor();
    let text = "// Mine.\n(format: 1, groups: {\"cave\": (volume: 0.5, parent: \"effects\")})\n";
    std::fs::write(dir.join("sound.emix"), text).unwrap();
    settle(&mut e);
    let cave = strip_of(&e, "cave");
    let strip = &strips(&e).show.strips[cave];
    assert_eq!((strip.depth, strip.volume), (1, 0.5));
    sound(&mut e, SoundCommand::Undo);
    assert!(!dir.join("sound.emix").exists());
    sound(&mut e, SoundCommand::NewGroup("rain".into()));
    assert!(file(&dir).groups.contains_key("rain"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn play_shows_what_sounds_and_mute_keeps_the_file() {
    let (mut e, dir) = editor();
    command(&mut e, EditorCommand::PlayCurrent);
    let music = strip_of(&e, "music");
    assert_eq!(strips(&e).show.strips[music].sounding, "hum");
    assert!(strips(&e).show.strips[music].level > 0.9);

    // The tab stays through Play, and opens during it.
    use ember_ui::prelude::Control;
    assert!(strips(&e).rect().h > 0.0);
    command(
        &mut e,
        EditorCommand::ToggleDock(ember_editor::app::DockSide::Bottom),
    );
    command(
        &mut e,
        EditorCommand::OpenDock(DockPlace::Bottom(BottomTab::Sound)),
    );
    assert!(app(&e).layout.bottom_dock().h > 0.0);
    let mute = strips(&e).strip_point(music, 1);
    click_at(&mut e, mute);
    assert!(strips(&e).show.strips[music].muted);
    assert!(!dir.join("sound.emix").exists(), "mute is the editor's own");

    // The button that tries a group plays the scene's sound of it.
    let tries = strips(&e).strip_point(music, 4);
    click_at(&mut e, tries);
    assert_eq!(app(&e).sound.note, "Playing hum.wav");
    assert_eq!(
        app(&e).sound.preview.as_ref().unwrap().heard()[0].group,
        "music"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The keys were the game's while it played, so the name could be asked for
/// but never typed.
#[test]
fn a_group_is_named_while_the_game_plays() {
    let (mut e, dir) = editor();
    command(&mut e, EditorCommand::PlayCurrent);
    let over = strips(&e).strip_point(0, 0);
    step(
        &mut e,
        Input {
            mouse_pos: over,
            mouse_wheel: glam::Vec2::new(-900.0, 0.0),
            ..Input::default()
        },
    );
    settle(&mut e);
    let last = strips(&e).show.strips.len() - 1;
    let add = strips(&e).strip_point(last, 0) + glam::Vec2::new(36.0 + 6.0 + 22.0, 20.0);
    click_at(&mut e, add);
    settle(&mut e);
    step(
        &mut e,
        Input {
            chars_typed: "rain".chars().collect(),
            ..Input::default()
        },
    );
    step(
        &mut e,
        Input {
            keys_pressed: [ember_input::Key::Enter].into(),
            ..Input::default()
        },
    );
    settle(&mut e);
    assert!(file(&dir).groups.contains_key("rain"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_broken_mix_is_left_alone() {
    let (mut e, dir) = editor();
    let broken = "(format: 1, groups: { \"cave\": (volume: 0.5) ";
    std::fs::write(dir.join("sound.emix"), broken).unwrap();
    sound(&mut e, SoundCommand::Set("music".into(), Knob::Volume, 0.2));
    let text = std::fs::read_to_string(dir.join("sound.emix")).unwrap();
    assert_eq!(text, broken);
}

/// The faders keep their order, and Undo is the mix's after a press on
/// them.
#[test]
fn a_change_moves_no_fader_and_cmd_z_takes_it_back() {
    let (mut e, dir) = editor();
    std::fs::remove_file(dir.join("sound.emix")).ok();
    for _ in 0..40 {
        step(&mut e, Input::default());
    }
    let places = |e: &Editor| ["music", "effects", "voice"].map(|n| strip_of(e, n));
    let before = places(&e);
    assert_eq!(before, [0, 1, 2]);
    sound(&mut e, SoundCommand::Set("voice".into(), Knob::Volume, 0.3));
    assert_eq!(places(&e), before);
    let r = strips(&e).rect();
    click_at(&mut e, glam::Vec2::new(r.x + r.w - 3.0, r.y + r.h - 3.0));
    step(
        &mut e,
        Input {
            keys_down: [Key::LeftControl, Key::Z].into_iter().collect(),
            keys_pressed: [Key::Z].into_iter().collect(),
            ..Input::default()
        },
    );
    settle(&mut e);
    assert!(!dir.join("sound.emix").exists(), "no file, as before");
}

#[test]
fn ducking_passes_over_the_groups_inside_this_one() {
    let (mut e, dir) = editor();
    std::fs::write(
        dir.join("sound.emix"),
        "(format: 1, groups: { \"cave\": (parent: \"music\"), \"music\": () })",
    )
    .unwrap();
    for name in ["effects", "voice", ""] {
        sound(&mut e, SoundCommand::DuckUnder("music".into(), 1));
        let now = file(&dir).ducking.first().map(|d| d.under.clone());
        assert_eq!(now.unwrap_or_default(), name);
    }
}
