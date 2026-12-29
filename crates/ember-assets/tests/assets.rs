use ember_assets::{AssetError, AssetServer, RonAsset, Texture, Uid};
use ember_core::Color;
use ember_core::math::Rect;
use ember_servers::{MockRenderer, RecordedCall, RenderingServer};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const PIXEL: &[u8] = include_bytes!("../../../assets/test_fixtures/pixel.png");

/// A fresh asset root with a copy of the PNG fixture and a RON file.
fn root() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-assets-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    // Process ids come back: an older run may have left this very folder,
    // with its `uid_registry.ron`. Start empty.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sprites")).unwrap();
    std::fs::write(dir.join("sprites/pixel.png"), PIXEL).unwrap();
    std::fs::write(dir.join("data.ron"), "(speed: 4.5)").unwrap();
    dir
}

#[derive(Deserialize, Debug, PartialEq)]
struct Stats {
    speed: f32,
}

#[test]
fn png_loads_into_a_texture_the_renderer_accepts() {
    let server = AssetServer::new(root()).unwrap();
    let mut r = MockRenderer::new();
    let tex = server.texture("sprites/pixel.png", &mut r).unwrap();
    let (id, w, h) = {
        let t = tex.get();
        (t.id, t.width, t.height)
    };
    assert_eq!((w, h), (2, 2));

    r.begin_frame(Rect::new(0.0, 0.0, 100.0, 100.0));
    r.draw_sprite(id, Rect::new(0.0, 0.0, 2.0, 2.0), None, Color::WHITE);
    r.end_frame();
    assert!(r.calls().contains(&RecordedCall::CreateTexture(id)));
}

#[test]
fn image_reads_the_pixels_without_a_renderer_or_the_cache() {
    let server = AssetServer::new(root()).unwrap();
    let mut r = MockRenderer::new();
    // A texture of the same file is cached; the image is apart from it.
    let _tex = server.texture("sprites/pixel.png", &mut r).unwrap();
    let image = server.image("sprites/pixel.png").unwrap();
    assert_eq!((image.width(), image.height()), (2, 2));
    assert_eq!(image.as_bytes().len(), 16);
    assert!(matches!(
        server.image("data.ron"),
        Err(AssetError::WrongType { .. })
    ));
    assert!(server.image("sprites/missing.png").is_err());
}

#[test]
fn loads_are_cached_and_type_checked() {
    let server = AssetServer::new(root()).unwrap();
    let mut r = MockRenderer::new();
    let a = server.texture("sprites/pixel.png", &mut r).unwrap();
    let b = server.texture("sprites/pixel.png", &mut r).unwrap();
    assert_eq!(a, b);
    let creates = r
        .calls()
        .iter()
        .filter(|c| matches!(c, RecordedCall::CreateTexture(_)))
        .count();
    assert_eq!(creates, 1);

    assert!(matches!(
        server.load::<RonAsset<Stats>>("sprites/pixel.png"),
        Err(AssetError::WrongType { .. })
    ));
}

#[test]
fn textures_need_a_renderer() {
    let server = AssetServer::new(root()).unwrap();
    assert_eq!(
        server.load::<Texture>("sprites/pixel.png").err(),
        Some(AssetError::NeedsRenderer("sprites/pixel.png".into()))
    );
}

#[test]
fn bad_paths_are_rejected() {
    let server = AssetServer::new(root()).unwrap();
    for p in ["../x.ron", "/etc/x.ron", "./data.ron", ""] {
        assert!(
            matches!(
                server.load::<RonAsset<Stats>>(p),
                Err(AssetError::InvalidPath(_))
            ),
            "{p}"
        );
    }
    assert!(matches!(
        server.load::<RonAsset<Stats>>("missing.ron"),
        Err(AssetError::NotFound(_))
    ));
}

#[test]
fn ron_loads_and_reloads_in_place() {
    let dir = root();
    let server = AssetServer::new(&dir).unwrap();
    let h = server.load::<RonAsset<Stats>>("data.ron").unwrap();
    assert_eq!(h.get().0, Stats { speed: 4.5 });

    std::fs::write(dir.join("data.ron"), "(speed: 9.0)").unwrap();
    server.reload::<RonAsset<Stats>>("data.ron", None).unwrap();
    assert_eq!(h.get().0, Stats { speed: 9.0 });
}

#[test]
fn uid_registry_survives_a_restart() {
    let dir = root();
    let uid: Uid;
    {
        let server = AssetServer::new(&dir).unwrap();
        server.load::<RonAsset<Stats>>("data.ron").unwrap();
        uid = server.uid_of("data.ron").unwrap();
        assert!(uid.as_str().starts_with("uid://data_"));
    }
    assert!(dir.join("uid_registry.ron").exists());

    let server = AssetServer::new(&dir).unwrap();
    assert_eq!(server.uid_of("data.ron"), Some(uid.clone()));
    // Content edits never change the UID.
    std::fs::write(dir.join("data.ron"), "(speed: 1.0)").unwrap();
    let h = server.load_by_uid::<RonAsset<Stats>>(&uid).unwrap();
    assert_eq!(h.uid(), &uid);
    assert_eq!(h.get().0, Stats { speed: 1.0 });

    assert!(matches!(
        server.load_by_uid::<RonAsset<Stats>>(&Uid::parse("uid://nope").unwrap()),
        Err(AssetError::UnknownUid(_))
    ));
    assert!(Uid::parse("nope").is_err());
}

#[test]
fn a_file_mended_after_a_failed_load_gets_its_uid_written() {
    let dir = root();
    std::fs::write(dir.join("data.ron"), "(speed: ").unwrap();
    let uid = {
        let server = AssetServer::new(&dir).unwrap();
        assert!(server.load::<RonAsset<Stats>>("data.ron").is_err());
        std::fs::write(dir.join("data.ron"), "(speed: 2.0)").unwrap();
        server
            .load::<RonAsset<Stats>>("data.ron")
            .unwrap()
            .uid()
            .clone()
    };
    let server = AssetServer::new(&dir).unwrap();
    assert_eq!(server.uid_of("data.ron"), Some(uid));
}

#[test]
fn a_dropped_asset_loads_again_as_another_type() {
    #[derive(Deserialize)]
    struct Speed {
        speed: f64,
    }
    let server = AssetServer::new(root()).unwrap();
    let stats = server.load::<RonAsset<Stats>>("data.ron").unwrap();
    assert!(matches!(
        server.load::<RonAsset<Speed>>("data.ron"),
        Err(AssetError::WrongType { .. })
    ));
    // Nothing holds the first one any more, so nothing is in the way.
    drop(stats);
    let speed = server.load::<RonAsset<Speed>>("data.ron").unwrap();
    assert_eq!(speed.get().0.speed, 4.5);
}

/// A second name (a hard link) for a file stays on the old text when the
/// file is replaced whole, and follows it when it is written in place,
/// where a crash half way leaves it cut.
#[cfg(unix)]
#[test]
fn the_uid_registry_and_records_are_replaced_whole() {
    let dir = root();
    let twin = |file: &str| {
        let twin = dir.join(format!("{file}.twin"));
        std::fs::hard_link(dir.join(file), &twin).unwrap();
        move || std::fs::read_to_string(&twin).unwrap()
    };

    let server = AssetServer::new(&dir).unwrap();
    server.load::<RonAsset<Stats>>("data.ron").unwrap();
    let before = std::fs::read_to_string(dir.join("uid_registry.ron")).unwrap();
    let old = twin("uid_registry.ron");
    let mut r = MockRenderer::new();
    server.texture("sprites/pixel.png", &mut r).unwrap();
    assert_eq!(old(), before);

    std::fs::write(dir.join("other.ron"), "old").unwrap();
    let old = twin("other.ron");
    ember_assets::UidRegistry::default()
        .save(&dir.join("other.ron"))
        .unwrap();
    assert_eq!(old(), "old");

    let best = ember_assets::persistence::Persistence::<u32>::new(dir.join("best.ron"));
    assert!(best.save(&1));
    let old = twin("best.ron");
    assert!(best.save(&2));
    assert_eq!((old().as_str(), best.load()), ("1", Some(2)));
    // No file is left beside them.
    let left = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension() == Some("tmp".as_ref()))
        .count();
    assert_eq!(left, 0);
}

#[test]
fn a_read_only_server_keeps_new_uids_in_memory() {
    let dir = root();
    let server = AssetServer::new(&dir).unwrap().read_only();
    assert!(server.is_read_only());
    let mut r = MockRenderer::new();
    let h = server.load::<RonAsset<Stats>>("data.ron").unwrap();
    server.texture("sprites/pixel.png", &mut r).unwrap();
    assert_eq!(server.uid_of("data.ron").as_ref(), Some(h.uid()));
    assert_eq!(
        server
            .load_by_uid::<RonAsset<Stats>>(h.uid())
            .unwrap()
            .uid(),
        h.uid()
    );
    assert!(!dir.join("uid_registry.ron").exists());
    // A uid already written is read as before, and the file stays.
    let writer = AssetServer::new(&dir).unwrap();
    let known = writer
        .load::<RonAsset<Stats>>("data.ron")
        .unwrap()
        .uid()
        .clone();
    let before = std::fs::read(dir.join("uid_registry.ron")).unwrap();
    let server = AssetServer::new(&dir).unwrap().read_only();
    assert_eq!(server.uid_of("data.ron"), Some(known));
    server.texture("sprites/pixel.png", &mut r).unwrap();
    assert!(server.uid_of("sprites/pixel.png").is_some());
    assert_eq!(std::fs::read(dir.join("uid_registry.ron")).unwrap(), before);
}

#[test]
fn poll_drops_unreferenced_assets() {
    let server = AssetServer::new(root()).unwrap();
    let h = server.load::<RonAsset<Stats>>("data.ron").unwrap();
    let weak = h.downgrade();
    assert_eq!(server.poll(), 0);
    drop(h);
    assert!(weak.upgrade().is_none());
    assert_eq!(server.poll(), 1);
    assert_eq!(server.cached(), 0);
}
