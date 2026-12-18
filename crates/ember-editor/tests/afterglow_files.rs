//! E2 (ADR-072): the proof game, file by file. Every file Afterglow
//! ships is listed by the Project tab, and every file kind the editor
//! has an editor for opens and saves back what it says (Afterglow's
//! files come from Python scripts: their layout is not the editor's, so
//! the test compares meaning, then that a second save is stable). A kind
//! with no editor yet would be an `#[ignore]`d test that fails, the list
//! of what is left; every kind has one now (F2 tile sets were the last).
//! Read from `games/afterglow` (the starter kit), else from
//! `../ember-workspace` next to the engine, else skipped;
//! `AFTERGLOW_DIR` points it at another copy (a worktree).

use ember_assets::AssetServer;
use ember_editor::Document;
use ember_editor::files::{FileKind, ProjectFiles, all_folders};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn afterglow() -> Option<PathBuf> {
    let dir = std::env::var_os("AFTERGLOW_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let in_kit = repo.join("games/afterglow");
            if in_kit.is_dir() {
                in_kit
            } else {
                repo.join("../ember-workspace/games/afterglow")
            }
        })
        .canonicalize()
        .ok()?;
    if dir.join("game.eproject").is_file() {
        Some(dir)
    } else {
        eprintln!("skipped: no ember-workspace next to the engine");
        None
    }
}

/// The classes the editor opens a project with: the library's and the
/// UI's (Afterglow's overlay is UI since M2).
fn classes() -> ember_core::ClassDB {
    let mut classes = ember_scene::builtin_classes();
    ember_ui::register_classes(&mut classes);
    classes
}

/// A copy of the game, so saving never touches the real one.
fn copy() -> Option<PathBuf> {
    let src = afterglow()?;
    let dst = std::env::temp_dir().join(format!("ember-editor-afterglow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    copy_dir(&src, &dst);
    Some(dst)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// Every listed file of `kind`, project-relative.
fn files_of(root: &Path, kind: FileKind) -> Vec<String> {
    ProjectFiles::new(root)
        .list(&all_folders(root))
        .into_iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.rel)
        .collect()
}

#[test]
fn the_project_tab_lists_every_file_the_game_ships() {
    let Some(root) = afterglow() else { return };
    let listed = ProjectFiles::new(&root).list(&all_folders(&root));
    let count = |k| listed.iter().filter(|e| e.kind == k).count();
    let on_disk = |ext: &str| {
        fn walk(dir: &Path, ext: &str, n: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if p.is_dir() {
                    if !name.starts_with('.') && name != "tools" && name != "export" {
                        walk(&p, ext, n);
                    }
                } else if p.extension().is_some_and(|x| x == ext) {
                    *n += 1;
                }
            }
        }
        let mut n = 0;
        walk(&root, ext, &mut n);
        n
    };
    assert_eq!(count(FileKind::Scene), on_disk("escene"));
    assert_eq!(count(FileKind::Script), on_disk("luau"));
    assert_eq!(count(FileKind::Image), on_disk("png"));
    // OGG since M3 (F3 converts them).
    assert_eq!(count(FileKind::Sound), on_disk("wav") + on_disk("ogg"));
    assert_eq!(count(FileKind::TileSet), on_disk("etileset"));
    assert_eq!(count(FileKind::Sprites), on_disk("esprites"));
    assert_eq!(count(FileKind::Project), 1);
    assert!(count(FileKind::Scene) >= 20, "the game is all there");
}

/// A scene file as what it says: each node keyed by its path, its
/// fields and properties in a sorted map, numbers as `f32` (what the
/// engine holds). The file's layout, node order and key order drop out.
fn meaning(text: &str) -> BTreeMap<String, String> {
    use ron::Value;
    fn norm(v: &Value) -> String {
        match v {
            Value::Number(n) => format!("{}", n.into_f64() as f32),
            Value::Seq(items) => {
                let items: Vec<_> = items.iter().map(norm).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Map(map) => {
                let sorted: BTreeMap<_, _> = map.iter().map(|(k, v)| (norm(k), norm(v))).collect();
                format!("{sorted:?}")
            }
            Value::Option(Some(v)) => norm(v),
            other => format!("{other:?}"),
        }
    }
    let file: Value = ron::from_str(text).expect("parses");
    let Value::Map(file) = file else {
        panic!("a scene is a map")
    };
    let mut out = BTreeMap::new();
    for (k, v) in file.iter() {
        let key = norm(k);
        if key.contains("nodes") {
            let Value::Seq(nodes) = v else {
                panic!("nodes")
            };
            for node in nodes {
                let Value::Map(fields) = node else {
                    panic!("node")
                };
                let get = |name: &str| {
                    fields
                        .iter()
                        .find(|(k, _)| norm(k).contains(name))
                        .map(|(_, v)| norm(v))
                        .unwrap_or_default()
                };
                out.insert(
                    format!("node {} / {}", get("parent"), get("name")),
                    norm(node),
                );
            }
        } else {
            out.insert(key, norm(v));
        }
    }
    out
}

#[test]
fn every_scene_opens_and_saves_what_it_says() {
    let Some(root) = copy() else { return };
    let scenes = files_of(&root, FileKind::Scene);
    let mut failed = Vec::new();
    for rel in &scenes {
        let path = root.join(rel);
        let before = std::fs::read_to_string(&path).unwrap();
        let open = || {
            let assets = AssetServer::new(&root).unwrap();
            Document::open_with(path.clone(), classes(), assets)
        };
        let result = open().and_then(|mut doc| doc.save());
        if let Err(e) = result {
            failed.push(format!("{rel}: {e}"));
            continue;
        }
        let saved = std::fs::read_to_string(&path).unwrap();
        let (was, is) = (meaning(&before), meaning(&saved));
        if was != is {
            let diff: Vec<_> = was
                .iter()
                .filter(|(k, v)| is.get(*k) != Some(v))
                .map(|(k, v)| format!("  {k}\n    was {v}\n    now {:?}", is.get(k)))
                .chain(
                    is.keys()
                        .filter(|k| !was.contains_key(*k))
                        .map(|k| format!("  new {k}")),
                )
                .take(3)
                .collect();
            failed.push(format!("{rel}: says something else\n{}", diff.join("\n")));
            continue;
        }
        // The editor's form is stable: a second save writes the same bytes.
        open().and_then(|mut doc| doc.save()).unwrap();
        if std::fs::read_to_string(&path).unwrap() != saved {
            failed.push(format!("{rel}: a second save changes it"));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        failed.is_empty(),
        "{} of {}:\n{}",
        failed.len(),
        scenes.len(),
        failed.join("\n")
    );
}

#[test]
fn every_script_opens_in_the_editor() {
    // E5: the code editor holds each script byte for byte, and the
    // check the script view runs finds no error in any of them.
    let Some(dir) = afterglow() else { return };
    let files = ProjectFiles::new(&dir);
    let scripts: Vec<String> = files
        .list(&all_folders(&dir))
        .into_iter()
        .filter(|e| e.kind == FileKind::Script)
        .map(|e| e.rel)
        .collect();
    assert!(scripts.len() > 10, "{scripts:?}");
    let root = dir.clone();
    let host =
        ember_script::LuaHost::new(move |p| std::fs::read_to_string(root.join(p)).ok()).unwrap();
    for rel in &scripts {
        let text = std::fs::read_to_string(dir.join(rel)).unwrap();
        let edit = ember_ui::TextEdit::new().with_text(&text);
        assert_eq!(edit.text(), text, "{rel} changed in the editor");
        if let Err(e) = host.describe(rel) {
            panic!("{rel}: {e}");
        }
    }
}

#[test]
fn every_tile_set_opens_in_the_editor() {
    // F2: each set reads, its atlas is cut into a grid that holds every
    // tile's cell, it writes back byte for byte when nothing changed,
    // and every comment line stays when every tile changes.
    let Some(dir) = afterglow() else { return };
    let sets = files_of(&dir, FileKind::TileSet);
    // At least the sets Afterglow shipped with: the game may gain more.
    assert!(sets.len() >= 7, "{sets:?}");
    for rel in sets {
        let text = std::fs::read_to_string(dir.join(&rel)).unwrap();
        let set = ember_scene::TileSet::from_ron(&text).unwrap();
        let png = std::fs::read(dir.join(&set.texture)).unwrap();
        let header = png::Decoder::new(png.as_slice()).read_info().unwrap();
        let size = (header.info().width, header.info().height);
        let (cols, rows) = ember_editor::tilesets::grid(&set, size);
        assert!(cols > 0 && rows > 0, "{rel}: no cells in {size:?}");
        for t in &set.tiles {
            if let Some((c, r)) = t.atlas {
                assert!(
                    c < cols && r < rows,
                    "{rel}: tile {} is on cell {c}, {r} of a {cols} x {rows} atlas",
                    t.name
                );
            }
        }
        let same = ember_editor::tilesets::write_tileset(&text, &set, &set);
        assert_eq!(same, text, "{rel} unchanged");
        let mut changed = set.clone();
        for t in &mut changed.tiles {
            t.collides = !t.collides;
        }
        let written = ember_editor::tilesets::write_tileset(&text, &set, &changed);
        assert_eq!(
            ember_scene::TileSet::from_ron(&written).unwrap(),
            changed,
            "{rel}"
        );
        let comments = |t: &str| -> Vec<String> {
            t.lines()
                .filter(|l| l.trim_start().starts_with("//"))
                .map(str::to_string)
                .collect()
        };
        assert_eq!(
            comments(&written),
            comments(&text),
            "{rel} keeps its comments"
        );
    }
}

#[test]
fn every_sprite_sheet_opens_in_the_editor() {
    // F1: each sheet reads, its texture is cut into frames that hold
    // every clip's frames, it writes back byte for byte when nothing
    // changed, and every comment line stays when every clip changes.
    let Some(dir) = afterglow() else { return };
    let sheets = files_of(&dir, FileKind::Sprites);
    // At least the sheets Afterglow shipped with: the title screen
    // added more since.
    assert!(sheets.len() >= 6, "{sheets:?}");
    for rel in sheets {
        let text = std::fs::read_to_string(dir.join(&rel)).unwrap();
        let frames = ember_scene::SpriteFrames::from_ron(&text).unwrap();
        let png = std::fs::read(dir.join(&frames.texture)).unwrap();
        let header = png::Decoder::new(png.as_slice()).read_info().unwrap();
        let size = (header.info().width, header.info().height);
        let count = ember_editor::sprites::frame_count(&frames, size);
        for c in &frames.clips {
            assert!(
                c.frames.iter().all(|f| *f < count),
                "{rel}: clip {} goes past the sheet's {count} frames",
                c.name
            );
        }
        let same = ember_editor::sprites::write_sprites(&text, &frames, &frames);
        assert_eq!(same, text, "{rel} unchanged");
        let mut changed = frames.clone();
        for c in &mut changed.clips {
            c.fps *= 2.0;
        }
        let written = ember_editor::sprites::write_sprites(&text, &frames, &changed);
        assert_eq!(
            ember_scene::SpriteFrames::from_ron(&written).unwrap(),
            changed,
            "{rel}"
        );
        let comments = |t: &str| -> Vec<String> {
            t.lines()
                .filter(|l| l.trim_start().starts_with("//"))
                .map(str::to_string)
                .collect()
        };
        assert_eq!(
            comments(&written),
            comments(&text),
            "{rel} keeps its comments"
        );
    }
}

#[test]
fn the_game_settings_and_actions_open_in_the_editor() {
    // E6: Project Settings reads game.eproject and actions.ron, writes
    // them back byte for byte when nothing changed, and keeps every
    // comment line when every action changes.
    let Some(dir) = afterglow() else { return };
    let mut draft = ember_editor::app::read_settings(&dir).unwrap();
    assert_eq!(draft.project.name, "Afterglow");
    let same = ember_editor::settings::write_project(&draft.text, &draft.original, &draft.project);
    assert_eq!(same, draft.text);
    let text = draft.actions_text.clone().unwrap();
    let map = draft.actions.as_mut().unwrap();
    assert_eq!(ember_editor::settings::write_actions(&text, map), text);
    for a in &mut map.actions {
        a.keys.push(ember_input::Key::F12);
    }
    let written = ember_editor::settings::write_actions(&text, map);
    assert_eq!(&ember_input::ActionMap::from_ron(&written).unwrap(), &*map);
    let comments = |t: &str| {
        t.lines()
            .filter(|l| l.trim_start().starts_with("//"))
            .count()
    };
    assert_eq!(comments(&written), comments(&text));
}

#[test]
fn the_game_plays_in_the_editor_with_its_scripts() {
    // E7: Play runs Afterglow's main scene with its scripts and action
    // map for three seconds, with no script error.
    let Some(dir) = afterglow() else { return };
    let opened = ember_editor::project::open_project(&dir, classes().into()).unwrap();
    let app = opened.app;
    let mut rendering = ember_servers::MockRenderer::new();
    let mut play =
        ember_editor::PlaySession::start(&app.doc, app.action_map.as_ref(), &mut rendering)
            .unwrap();
    assert!(play.runs_scripts());
    let mut out = play.take_output();
    for _ in 0..180 {
        let step = play.frame(1.0 / 60.0, &mut rendering, app.doc.classes());
        assert_eq!(step, ember_editor::PlayStep::Running);
        out.extend(play.take_output());
    }
    let errors: Vec<_> = out
        .iter()
        .filter(|l| !matches!(l, ember_editor::play::OutputLine::Print(_)))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn every_sprite_sheet_opens_in_the_editor_window() {
    // F1: in the window, each sheet opens in the Sprites tab with its
    // texture loaded and its first clip previewing; nothing is written.
    use ember_core::MainLoop;
    let Some(dir) = afterglow() else { return };
    let opened = ember_editor::project::open_project(&dir, classes().into()).unwrap();
    let mut e = ember_scene::SceneLoop::new(
        ember_editor::app::build_app_tree(opened.app),
        ember_servers::MockRenderer::new(),
        ember_servers::MockAudio::new(),
        ember_core::math::Rect::new(0.0, 0.0, 1280.0, 800.0),
    );
    assert!(e.init());
    for rel in files_of(&dir, FileKind::Sprites) {
        let before = std::fs::read_to_string(dir.join(&rel)).unwrap();
        let root = e.tree.root().unwrap();
        e.tree
            .get_as_mut::<ember_editor::app::EditorApp>(root)
            .unwrap()
            .request(ember_editor::app::EditorCommand::OpenSpritesFile(
                rel.clone(),
            ));
        for _ in 0..12 {
            e.process(1.0 / 60.0);
            e.draw();
        }
        let app = e.tree.get_as::<ember_editor::app::EditorApp>(root).unwrap();
        let d = app.sprites.as_ref().unwrap();
        assert_eq!(d.path, rel, "{}", app.status);
        assert!(d.texture.is_some(), "{rel}: {}", d.note);
        assert!(d.count() > 0, "{rel}");
        assert!(d.preview_frame().is_some(), "{rel}");
        assert!(!d.is_dirty(), "{rel}");
        assert_eq!(std::fs::read_to_string(dir.join(&rel)).unwrap(), before);
    }
}
