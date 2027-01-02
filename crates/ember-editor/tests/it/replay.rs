//! ADR-161: a run of Play replays to the same places from its file.

use std::path::{Path, PathBuf};

use ember_assets::AssetServer;
use ember_editor::{Document, PlaySession};
use ember_input::{ActionMap, Input, Key};
use ember_scene::SceneLoop;
use ember_scene::replay::{Recording, fingerprint};
use ember_servers::MockRenderer;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The platformer template, in a folder of the test's own.
fn game(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ember-replay-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/platformer"),
        &dir,
    );
    dir
}

fn open(game: &Path) -> (Document, ActionMap) {
    let assets = AssetServer::new(game).unwrap();
    let doc = Document::open_with(
        game.join("scenes/main.escene"),
        ember_scene::builtin_classes(),
        assets,
    )
    .unwrap();
    let actions = std::fs::read_to_string(game.join("actions.ron")).unwrap();
    (doc, ActionMap::from_ron(&actions).unwrap())
}

fn held(key: Key, first: bool) -> Input {
    Input {
        keys_down: vec![key],
        keys_pressed: if first { vec![key] } else { Vec::new() },
        ..Input::default()
    }
}

/// Walk right, jump, walk left: three seconds at an uneven frame rate.
fn play(doc: &Document, map: &ActionMap) -> PlaySession {
    let mut out = MockRenderer::new();
    let mut play = PlaySession::start(doc, Some(map), &mut out).unwrap();
    for i in 0..180 {
        let input = match i {
            0..60 => held(Key::Right, i == 0),
            60..90 => held(Key::Space, i == 60),
            90..140 => held(Key::Left, i == 90),
            _ => Input::default(),
        };
        play.set_input(input);
        let dt = if i % 3 == 0 { 1.0 / 45.0 } else { 1.0 / 60.0 };
        play.frame(dt, &mut out, doc.classes());
    }
    play
}

#[test]
fn a_saved_run_replays_to_the_same_places() {
    let game = game("same");
    let (doc, map) = open(&game);
    let first = play(&doc, &map);
    let end = fingerprint(first.tree());
    let text = first.recording().to_text();
    assert!(text.len() < 20_000, "{} bytes", text.len());
    let recording = Recording::from_text(&text).unwrap();
    assert_eq!(recording, first.recording());
    assert_eq!(recording.header.scene, "scenes/main.escene");
    assert!(recording.frames.iter().any(|f| f.mark.is_some()));
    drop(first);

    let mut out = MockRenderer::new();
    let mut again = PlaySession::start_replay(
        &doc,
        Some(&map),
        &mut out,
        recording.clone(),
        Default::default(),
    )
    .unwrap();
    let mut frames = 0;
    while again.replay_step(&mut out, doc.classes()).is_some() {
        frames += 1;
    }
    assert_eq!(frames, 180);
    assert_eq!(again.replay_differs(), None);
    assert_eq!(fingerprint(again.tree()), end);
    assert_eq!(
        again.recording(),
        recording,
        "what was replayed is recorded"
    );
    // A saved replay is not part of a build of the game.
    std::fs::create_dir_all(game.join("replays")).unwrap();
    std::fs::write(game.join("replays/mine.ereplay"), "").unwrap();
    let shipped = ember_assets::project::shipped_files(&game).unwrap();
    assert!(
        !shipped.iter().any(|f| f.ends_with(".ereplay")),
        "{shipped:?}"
    );
    let _ = std::fs::remove_dir_all(game);
}

/// ADR-165: agents sent about by chance walk the same way in a replay.
#[test]
fn walking_agents_replay_to_the_same_places() {
    let game = game("agents");
    std::fs::write(
        game.join("scenes/main.escene"),
        r#"(format: 1, uid: "uid://agents", nodes: [
            (name: "Main", class: "Node2D", script: "scripts/crowd.luau"),
            (name: "Nav", class: "NavMap2D", parent: ".", properties: {"size": Vec2(400.0, 300.0), "cell_size": Float(8.0)}),
            (name: "Wall", class: "StaticBody2D", parent: ".", properties: {"position": Vec2(200.0, 100.0)}),
            (name: "Shape", class: "CollisionShape2D", parent: "Wall", properties: {"size": Vec2(20.0, 200.0)}),
        ])"#,
    )
    .unwrap();
    std::fs::write(
        game.join("scenes/walker.escene"),
        r#"(format: 1, uid: "uid://walker", nodes: [
            (name: "Walker", class: "Node2D"),
            (name: "Agent", class: "NavAgent2D", parent: "."),
        ])"#,
    )
    .unwrap();
    std::fs::write(
        game.join("scripts/crowd.luau"),
        r#"
        function ready(self)
          for i = 1, 30 do
            local walker = tree.spawn("scenes/walker.escene", self)
            walker.position = vec2(math.random(10, 390), math.random(10, 290))
            walker:get_node("Agent"):go_to(vec2(math.random(10, 390), math.random(10, 290)))
          end
        end
        "#,
    )
    .unwrap();
    let (doc, map) = open(&game);
    let first = play(&doc, &map);
    assert!(first.tree().len() > 60, "{}", first.tree().len());
    let (end, recording) = (fingerprint(first.tree()), first.recording());
    drop(first);
    let mut out = MockRenderer::new();
    let mut again =
        PlaySession::start_replay(&doc, Some(&map), &mut out, recording, Default::default())
            .unwrap();
    while again.replay_step(&mut out, doc.classes()).is_some() {}
    assert_eq!(again.replay_differs(), None);
    assert_eq!(fingerprint(again.tree()), end);
    let _ = std::fs::remove_dir_all(game);
}

#[test]
fn a_changed_script_makes_the_replay_say_where_it_differs() {
    let game = game("differs");
    let (doc, map) = open(&game);
    let recording = play(&doc, &map).recording();
    let script = game.join("scripts/player.luau");
    let text = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, text.replace("speed = 120.5", "speed = 60.5")).unwrap();

    let mut out = MockRenderer::new();
    let mut again =
        PlaySession::start_replay(&doc, Some(&map), &mut out, recording, Default::default())
            .unwrap();
    while again.replay_step(&mut out, doc.classes()).is_some() {}
    let at = again.replay_differs().expect("it went another way");
    assert!((0.9..1.2).contains(&at), "{at}");
    // Taken over, the game goes on with new input.
    again.take_over();
    again.set_input(held(Key::Right, true));
    again.frame(1.0 / 60.0, &mut out, doc.classes());
    assert_eq!(again.recorded_frames(), 181);
    let _ = std::fs::remove_dir_all(game);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_recording_becomes_a_test_scene() {
    let game = game("scene-test");
    let (doc, map) = open(&game);
    let recording = play(&doc, &map).recording();
    std::fs::create_dir_all(game.join("replays")).unwrap();
    std::fs::write(game.join("replays/walk.ereplay"), recording.to_text()).unwrap();
    std::fs::create_dir_all(game.join("tests")).unwrap();
    std::fs::write(
        game.join("tests/walk.test.escene"),
        r#"(format: 1, uid: "uid://walktest", nodes: [
            (name: "Test", class: "Node2D", script: "tests/walk.luau"),
            (name: "Level", parent: ".", instance: "scenes/main.escene"),
        ])"#,
    )
    .unwrap();
    std::fs::write(
        game.join("tests/walk.luau"),
        r#"
        function ready(self)
          test.replay("replays/walk.ereplay")
        end

        function process(self, dt)
          if test.replayed() then
            local player = self:get_node("Level/Player")
            if player.position.x ~= player.start.x then
              test.pass()
            else
              test.fail("the player did not move")
            end
          end
        end
        "#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ember-editor"))
        .arg("test")
        .arg(&game)
        .arg("--json")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(game);
}

#[test]
fn a_shipped_game_saves_a_replay_the_editor_plays() {
    use ember_core::{MainLoop, PlatformRequest};
    use ember_input::InputSink;
    use ember_servers::MockAudio;

    let game = game("shipped");
    let script = game.join("scripts/player.luau");
    let mut text = std::fs::read_to_string(&script).unwrap();
    text = text.replace(
        "function ready(self)\n",
        "function ready(self)\n  replay.record()\n  self.frames = 0\n",
    );
    text.push_str(
        "\nfunction process(self, dt)\n  self.frames += 1\n  \
         if self.frames == 120 then replay.save(\"stuck\") end\nend\n",
    );
    std::fs::write(&script, text).unwrap();

    // The loop `ember-player` runs, its recorder and script host.
    let (doc, map) = open(&game);
    let mut tree = ember_scene::NodeTree::new();
    let root = doc
        .to_scene()
        .unwrap()
        .instantiate_with(doc.classes(), doc.resource_assets().unwrap(), &mut tree)
        .unwrap();
    tree.set_root(root);
    ember_scene::attach_resources(&mut tree, root, doc.resource_assets().unwrap());
    let recorder = ember_scene::replay::Recorder::new("scenes/main.escene", 7);
    let folder = game.clone();
    let host = ember_script::LuaHost::new(move |p| std::fs::read_to_string(folder.join(p)).ok())
        .unwrap()
        .with_random_seed(7)
        .with_classes(doc.shared_classes());
    let mut run = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        ember_core::math::Rect::new(0.0, 0.0, 960.0, 540.0),
    )
    .with_assets(std::sync::Arc::new(AssetServer::new(&game).unwrap()))
    .with_action_map(map.clone())
    .with_recorder(recorder)
    .with_scripts(Box::new(host));
    assert!(run.init());
    let mut saved = None;
    for i in 0..120 {
        run.set_input(match i {
            0..60 => held(Key::Right, i == 0),
            _ => Input::default(),
        });
        run.physics_process(1.0 / 60.0);
        run.process(1.0 / 60.0);
        for request in run.take_requests() {
            if let PlatformRequest::SaveFile { name, text } = request {
                saved = Some((name, text));
            }
        }
    }
    let end = fingerprint(&run.tree);
    let (name, text) = saved.expect("replay.save asked for a file");
    assert_eq!(name, "stuck.ereplay");
    let recording = Recording::from_text(&text).unwrap();
    assert_eq!(recording.frames.len(), 120);

    let mut out = MockRenderer::new();
    let mut again =
        PlaySession::start_replay(&doc, Some(&map), &mut out, recording, Default::default())
            .unwrap();
    while again.replay_step(&mut out, doc.classes()).is_some() {}
    assert_eq!(again.replay_differs(), None);
    assert_eq!(fingerprint(again.tree()), end);
    let _ = std::fs::remove_dir_all(game);
}
