//! ADR-147: a plugin's `editor/main.luau` adds commands, panels and
//! inspector sections; loading and drawing change nothing, and what
//! somebody clicks is one undo step.

use ember_assets::plugins::SettingValue;
use ember_core::{ClassDB, Variant};
use ember_editor::scripting::Workspace;
use ember_script::editor::SceneEditor;
use ember_script::editor_plugin::{InspectorInfo, Place, PluginEditor, REGISTER, UI, UiRow};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

const SCENE: &str = "scenes/main.escene";

fn game() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-editor-plugins-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    write(
        &dir,
        "game.eproject",
        "(format: 1, name: \"Test\", slug: \"test\", main_scene: \"scenes/main.escene\")",
    );
    write(
        &dir,
        SCENE,
        "(format: 1, uid: \"uid://main\", nodes: [\n    (name: \"Main\", class: \"Node2D\"),\n    \
         (name: \"Lamp\", class: \"Node2D\", parent: \".\"),\n])",
    );
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The game with its scene open.
fn open(dir: &Path) -> Workspace {
    let mut w = Workspace::new(dir, ClassDB::new()).unwrap();
    w.open(SCENE).unwrap();
    w
}

fn load_with(
    dir: &Path,
    main: &str,
    settings: &BTreeMap<String, SettingValue>,
) -> Result<PluginEditor, String> {
    write(dir, "plugins/kit/editor/main.luau", main);
    let root = dir.to_path_buf();
    PluginEditor::load(
        "kit",
        settings,
        Rc::new(move |p| std::fs::read_to_string(root.join(p)).ok()),
        &mut |_| {},
    )
    .map(|p| p.expect("it has a main.luau"))
    .map_err(|e| e.message)
}

fn load(dir: &Path, main: &str) -> Result<PluginEditor, String> {
    load_with(dir, main, &BTreeMap::new())
}

fn paths(w: &Workspace) -> Vec<String> {
    w.nodes(".").unwrap().into_iter().map(|n| n.path).collect()
}

#[test]
fn a_plugin_without_editor_scripts_adds_nothing() {
    let none = PluginEditor::load("kit", &BTreeMap::new(), Rc::new(|_| None), &mut |_| {});
    assert!(none.unwrap().is_none());
}

#[test]
fn main_adds_commands_panels_and_sections() {
    let dir = game();
    let p = load(
        &dir,
        "editor.command({ title = \"Scatter\", run = function() end })\n\
         editor.panel({ title = \"Kit\", draw = function(ui) end })\n\
         editor.inspector({ class = \"Sprite\", draw = function(ui, node) end })\n",
    )
    .unwrap();
    assert_eq!(p.commands().collect::<Vec<_>>(), ["Scatter"]);
    assert_eq!(p.panels().collect::<Vec<_>>(), ["Kit"]);
    let section = InspectorInfo {
        class: "Sprite".into(),
        title: "kit".into(),
    };
    assert_eq!(p.inspectors().collect::<Vec<_>>(), [&section]);
}

#[test]
fn a_mistake_while_loading_names_its_line() {
    let dir = game();
    let said = |main: &str| load(&dir, main).err().expect("refused");
    for (main, why) in [
        (
            "\neditor.add(\"Sprite\")",
            "plugins/kit/editor/main.luau:2: editor.add works in a command",
        ),
        (
            "editor.command({ run = print })",
            ":1: editor.command: give it a `title`",
        ),
        ("editor.panel({ title = \"A\" })", "`draw` is missing"),
        (
            "editor.panel({ title = \"A\", draw = 3 })",
            "`draw` is a function",
        ),
        (
            "editor.inspector({ draw = print })",
            "`class` says which nodes",
        ),
        ("while true do end", "ran for more than 2 s"),
        ("os.remove(\"game.eproject\")", ":1:"),
    ] {
        let got = said(main);
        assert!(got.contains(why), "{main}: {got}");
    }
}

#[test]
fn a_command_is_one_undo_step_and_a_failed_one_leaves_nothing() {
    let dir = game();
    let mut w = open(&dir);
    // A table kept from the start keeps working.
    let p = load(
        &dir,
        "local ed = editor\n\
         ed.command({ title = \"Row\", run = function()\n\
             for i = 1, 3 do ed.add(\"Node2D\", { name = \"P\" .. i }) end\n\
             ed.select({ \"P1\", \"P2\" })\n\
             print(\"three\")\n\
         end })\n\
         ed.command({ title = \"Half\", run = function()\n\
             ed.add(\"Node2D\", { name = \"Left\" })\n\
             error(\"no more\")\n\
         end })\n",
    )
    .unwrap();
    let r = p.run_command(0, &mut w);
    assert_eq!((r.error, r.printed), (None, vec!["three".to_string()]));
    assert_eq!(paths(&w), [".", "Lamp", "P1", "P2", "P3"]);
    assert_eq!(w.selection(), ["P1", "P2"]);
    assert!(w.undo().unwrap());
    assert_eq!(paths(&w), [".", "Lamp"], "one undo takes the whole command");
    assert!(w.selection().is_empty(), "the selected nodes are gone");

    let r = p.run_command(1, &mut w);
    assert!(r.error.unwrap().contains("main.luau:9: no more"));
    assert_eq!(paths(&w), [".", "Lamp"], "nothing left of it");
    assert!(!w.undo().unwrap(), "and nothing to undo");
    assert!(p.run_command(7, &mut w).error.is_some());
}

#[test]
fn a_panel_draws_rows_and_a_used_row_calls_back() {
    let dir = game();
    let mut w = open(&dir);
    let mut p = load(
        &dir,
        "local n, shape, on = 2, \"round\", false\n\
         editor.panel({ title = \"Kit\", draw = function(ui)\n\
             ui.heading(\"Make\")\n\
             ui.label(#editor.nodes() .. \" nodes\")\n\
             ui.number(\"Count\", n, function(v) n = v end, { min = 1, max = 9, whole = true })\n\
             ui.choice(\"Shape\", shape, { \"round\", \"square\" }, function(v) shape = v end)\n\
             ui.toggle(\"Lit\", on, function(v) on = v end)\n\
             ui.color(\"Tint\", { r = 1, g = 0, b = 0, a = 1 }, function() end)\n\
             ui.button(\"Add\", function()\n\
                 for i = 1, n do editor.add(\"Node2D\", { name = shape .. i }) end\n\
             end)\n\
         end })\n",
    )
    .unwrap();
    let place = Place::Panel(0);
    let rows = p.draw(place, None, &mut w).1.unwrap();
    assert_eq!(rows[0], UiRow::Heading("Make".into()));
    assert_eq!(rows[1], UiRow::Label("2 nodes".into()));
    assert_eq!(
        rows[2],
        UiRow::Field {
            label: "Count".into(),
            value: Variant::Int(2),
            choices: None,
            range: Some([1.0, 9.0]),
            act: 0,
        }
    );
    assert_eq!(
        rows[6],
        UiRow::Button {
            text: "Add".into(),
            act: 4
        }
    );

    assert_eq!(p.act(place, 0, Some(&Variant::Int(3)), &mut w).error, None);
    let square = Variant::String("square".into());
    assert_eq!(p.act(place, 1, Some(&square), &mut w).error, None);
    let rows = p.draw(place, None, &mut w).1.unwrap();
    assert!(matches!(
        &rows[2],
        UiRow::Field {
            value: Variant::Int(3),
            ..
        }
    ));
    assert_eq!(p.act(place, 4, None, &mut w).error, None);
    assert_eq!(paths(&w), [".", "Lamp", "square1", "square2", "square3"]);
    assert!(w.undo().unwrap());
    assert_eq!(paths(&w), [".", "Lamp"], "a button is one undo step");
    assert!(p.act(place, 9, None, &mut w).error.is_some());
}

#[test]
fn drawing_reads_the_scene_and_never_changes_it() {
    let dir = game();
    let before = std::fs::read_to_string(dir.join(SCENE)).unwrap();
    let mut w = open(&dir);
    let mut p = load(
        &dir,
        "for _, f in {\n\
             function() editor.add(\"Node2D\") end,\n\
             function() editor.set(\"Lamp\", \"visible\", false) end,\n\
             function() editor.remove(\"Lamp\") end,\n\
             function() editor.new(\"scenes/b.escene\") end,\n\
             function() editor.select(\"Lamp\") end,\n\
             function() editor.save() end,\n\
             function() editor.undo() end,\n\
             function() while true do end end,\n\
             function(ui) for i = 1, 500 do ui.label(\"x\") end end,\n\
         } do editor.panel({ title = \"P\", draw = f }) end\n\
         editor.inspector({ class = \"*\", draw = function(ui, node)\n\
             ui.label(node .. \" \" .. tostring(editor.get(node, \"visible\")))\n\
         end })\n",
    )
    .unwrap();
    for i in 0..7 {
        let why = p.draw(Place::Panel(i), None, &mut w).1.unwrap_err();
        assert!(
            why.contains("a draw function only shows things"),
            "{i}: {why}"
        );
    }
    let why = p.draw(Place::Panel(7), None, &mut w).1.unwrap_err();
    assert!(why.contains("ran for more than 250 ms"), "{why}");
    let why = p.draw(Place::Panel(8), None, &mut w).1.unwrap_err();
    assert!(why.contains("may add 200 rows"), "{why}");
    let rows = p.draw(Place::Inspector(0), Some("Lamp"), &mut w).1.unwrap();
    assert_eq!(rows, [UiRow::Label("Lamp true".into())]);

    assert_eq!(paths(&w), [".", "Lamp"]);
    assert!(w.unsaved().is_none() && !w.undo().unwrap());
    assert_eq!(std::fs::read_to_string(dir.join(SCENE)).unwrap(), before);
    assert!(!dir.join("scenes/b.escene").exists());
}

#[test]
fn it_loads_its_own_files_and_no_other_plugins() {
    let dir = game();
    write(
        &dir,
        "plugins/kit/editor/names.luau",
        "return { \"A\", \"B\" }",
    );
    write(
        &dir,
        "plugins/kit/editor/a.luau",
        "return require(\"plugins/kit/editor/b\")",
    );
    write(
        &dir,
        "plugins/kit/editor/b.luau",
        "return require(\"plugins/kit/editor/a\")",
    );
    write(&dir, "plugins/other/x.luau", "return 1");
    let p = load(
        &dir,
        "for _, n in require(\"plugins/kit/editor/names\") do\n\
             editor.command({ title = n, run = function() end })\n\
         end\n",
    )
    .unwrap();
    assert_eq!(p.commands().collect::<Vec<_>>(), ["A", "B"]);
    for (name, why) in [
        ("plugins/other/x", "files of its own plugin"),
        ("scripts/x", "files of its own plugin"),
        ("plugins/kit/../other/x", "files of its own plugin"),
        ("plugins/kit/nope", "not found"),
        ("plugins/kit/editor/a", "loads itself"),
    ] {
        let got = load(&dir, &format!("require(\"{name}\")")).err().unwrap();
        assert!(got.contains(why), "{name}: {got}");
    }
}

#[test]
fn it_reads_the_games_settings_of_the_plugin() {
    let dir = game();
    let settings = BTreeMap::from([
        ("size".to_string(), SettingValue::Int(4)),
        ("name".to_string(), SettingValue::Text("Pine".into())),
    ]);
    let p = load_with(
        &dir,
        "local s = editor.settings()\ns.size = 9\n\
         editor.command({ title = editor.settings().name .. editor.settings().size, \
         run = function() end })",
        &settings,
    )
    .unwrap();
    assert_eq!(p.commands().collect::<Vec<_>>(), ["Pine4"]);
}

/// What the reference lists is what a script finds.
#[test]
fn every_documented_function_is_there() {
    let dir = game();
    let mut w = open(&dir);
    let names = |list: &[(&str, &str, &str)]| {
        let quoted: Vec<String> = list.iter().map(|e| format!("\"{}\"", e.0)).collect();
        format!("{{ {} }}", quoted.join(", "))
    };
    let main = format!(
        "for _, n in {} do assert(type(editor[n]) == \"function\", n) end\n\
         editor.panel({{ title = \"P\", draw = function(ui)\n\
             local n = 0\n\
             for _ in ui do n += 1 end\n\
             for _, k in {} do assert(type(ui[k]) == \"function\", k) end\n\
             assert(n == {})\n\
         end }})",
        names(REGISTER),
        names(UI),
        UI.len()
    );
    let mut p = load(&dir, &main).unwrap();
    assert_eq!(p.draw(Place::Panel(0), None, &mut w).1, Ok(Vec::new()));
}
