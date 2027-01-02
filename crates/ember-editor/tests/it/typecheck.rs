//! ADR-162: the engine's definitions load, and the templates check clean.

use ember_luau_analysis::Checker;
use ember_script::definitions::definitions;

fn checker() -> Checker {
    let text = definitions(&ember_scene::builtin_classes());
    Checker::new(&text).unwrap_or_else(|e| {
        let line: usize = e
            .split(':')
            .find_map(|p| p.trim().parse().ok())
            .unwrap_or(1);
        panic!("{e}\n{:?}", text.lines().nth(line - 1))
    })
}

#[test]
fn a_wrong_call_is_found_and_the_templates_are_clean() {
    let mut check = checker();
    check.set_file(
        "bad.luau",
        "input.axis(\"a\")\ninput.presed(\"x\")\ntree.quit()\n",
    );
    let found = check.check("bad.luau");
    let lines: Vec<u32> = found.iter().map(|p| p.line).collect();
    assert!(lines.contains(&0) && lines.contains(&1), "{found:?}");
    assert!(!lines.contains(&2), "{found:?}");

    let templates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let mut wrong = Vec::new();
    let mut folders = vec![templates];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|x| x == "luau") {
                let name = path.to_string_lossy().into_owned();
                check.set_file(&name, &std::fs::read_to_string(&path).unwrap());
                wrong.extend(check.check(&name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The physics' questions (ADR-165), with options and without.
#[test]
fn the_physics_questions_are_typed() {
    let mut check = checker();
    check.set_file(
        "ask.luau",
        "local at = vector.create(1, 2)
physics.at_point(at)
physics.in_circle(at, 3, { mask = 2 })
physics.in_rect(at, at, { angle = 45, except = tree.find(\"A\") })
for _, n in physics.at_point(at, { areas = true }) do n:free() end
local hit = physics.cast_rect(at, at, at)
if hit then print(hit.node, hit.distance) end
physics.in_circle(at, \"3\")
",
    );
    let lines: Vec<u32> = check.check("ask.luau").iter().map(|p| p.line).collect();
    assert_eq!(lines, [7]);
}

/// The map to walk on (ADR-165).
#[test]
fn the_way_is_typed() {
    let mut check = checker();
    check.set_file(
        "walk.luau",
        "--!strict
local nav = tree.find(\"Nav\") :: NavMap2D
local at = vector.create(1, 2)
local way = nav:path(at, at)
if way then print(way[1].x, #way) end
nav:refresh()
nav:refresh(at, at)
nav:set_cost(at, at, 2)
if nav:can_walk(at) then print(nav:nearest(at)) end
nav:set_cost(at, at, \"mud\")
local agent = tree.find(\"Agent\") :: NavAgent2D
agent:go_to(at)
agent:follow(nav)
agent.speed = 40
if agent:is_walking() then agent:stop() end
print(agent:way()[1].x, agent:problem(), agent:is_blocked())
agent:go_to(\"door\")
",
    );
    let lines: Vec<u32> = check.check("walk.luau").iter().map(|p| p.line).collect();
    assert_eq!(lines, [9, 16]);
}

#[test]
fn a_games_check_editor_call_and_definitions() {
    let dir = std::env::temp_dir().join(format!("ember-editor-types-{}", std::process::id()));
    let game = dir.as_path();
    let write = |name: &str, text: &str| {
        std::fs::create_dir_all(game.join(name).parent().unwrap()).unwrap();
        std::fs::write(game.join(name), text).unwrap();
    };
    write(
        "game.eproject",
        "(name: \"T\", slug: \"t\", main_scene: \"main.escene\")",
    );
    write(
        "main.escene",
        "(format: 1, uid: \"uid://t\", nodes: [(name: \"Main\", class: \"Node2D\")])",
    );
    write(
        "scripts/util.luau",
        "return { double = function(n: number) return n * 2 end }\n",
    );
    write(
        "scripts/main.luau",
        "local util = require(\"scripts/util\")\nreturn {\n ready = function() print(util.double(\"two\")) end,\n}\n",
    );
    let classes = ember_scene::builtin_classes();
    ember_editor::typecheck::write_definitions(game, &classes).unwrap();
    assert!(game.join(".luaurc").is_file());

    // The declarations are not a script of the game.
    let report = ember_editor::check::check(game, ember_scene::builtin_classes()).unwrap();
    let found: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("scripts/main.luau:3: "), "{found:?}");
    let shipped = ember_assets::project::shipped_files(game).unwrap();
    assert!(
        !shipped.iter().any(|f| f.ends_with(".d.luau")),
        "{shipped:?}"
    );
    std::fs::remove_dir_all(game).unwrap();
}
