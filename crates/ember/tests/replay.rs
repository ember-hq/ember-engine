//! ADR-161: a game that asks for it saves its run from the player.
#![cfg(feature = "script")]

use ember::project::LoadedProject;
use ember_assets::AssetServer;
use ember_assets::project::DirSource;
use ember_assets::storage::Storage;
use ember_core::{MainLoop, PlatformRequest};
use ember_scene::replay::Recording;
use ember_servers::{MockAudio, MockRenderer};

#[test]
fn a_script_records_from_ready_and_saves_the_run() {
    let game = std::env::temp_dir().join(format!("ember-player-replay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(&game).unwrap();
    let write = |name: &str, text: &str| std::fs::write(game.join(name), text).unwrap();
    write(
        "game.eproject",
        r#"(name: "R", slug: "r", main_scene: "main.escene")"#,
    );
    write(
        "main.escene",
        r#"(format: 1, uid: "uid://r", nodes: [(name: "Main", class: "Node2D", script: "main.luau")])"#,
    );
    write(
        "main.luau",
        r#"
        function ready(self)
          self.frames = 0
          storage.set("coins", (storage.get("coins") or 0) + 1)
          assert(replay.record())
        end
        function process(self, dt)
          self.frames += 1
          if self.frames == 3 then assert(replay.save("stuck")) end
        end
        "#,
    );
    let saves = Storage::in_dir("r", game.join("saves"));
    saves.set("coins", "Int(4)");

    let assets = AssetServer::new(&game).unwrap();
    let mut run = LoadedProject::load_from(&DirSource::new(&game), Some(&assets), |_| {}, None)
        .unwrap()
        .with_storage(saves)
        .playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(run.init());
    let mut saved = None;
    for _ in 0..3 {
        run.physics_process(1.0 / 60.0);
        run.process(1.0 / 60.0);
        for request in run.take_requests() {
            if let PlatformRequest::SaveFile { name, text } = request {
                saved = Some((name, text));
            }
        }
    }
    let (name, text) = saved.expect("replay.save asked for a file");
    assert_eq!(name, "stuck.ereplay");
    let recording = Recording::from_text(&text).unwrap();
    assert_eq!(recording.header.scene, "main.escene");
    assert_eq!(recording.frames.len(), 3);
    assert!(recording.frames.iter().all(|f| f.steps == 1));
    // The save as it was before the game touched it.
    assert_eq!(
        recording.header.saves.get("coins"),
        Some(&Some("Int(4)".to_string()))
    );
    let _ = std::fs::remove_dir_all(game);
}
