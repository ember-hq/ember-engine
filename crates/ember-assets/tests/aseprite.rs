//! `.aseprite` files as assets (v0.5 A1): loaded through the renderer,
//! clips and slices kept, and hot reload through `reload_changed`.

use ember_aseprite::builder::AseBuilder;
use ember_assets::{Aseprite, AssetError, AssetServer};
use ember_servers::{MockRenderer, RecordedCall, TextureFilter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

fn root() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-assets-ase-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 2 × 2 sprite of `frames` frames; `walk` tag over all of them.
fn sprite(frames: u16, tag: &str) -> Vec<u8> {
    let mut b = AseBuilder::rgba(2, 2);
    let layer = b.layer("art");
    for i in 0..frames {
        let f = b.frame(100 + i * 50);
        b.cel(f, layer, 0, 0, 2, 2, &[10 * i as u8, 0, 0, 255].repeat(4));
    }
    b.tag(tag, 0, frames - 1);
    b.slice("hurt", 0, 0, 1, 2);
    b.build()
}

/// Write the file and move its mtime `minutes` ahead, so the change is
/// seen on any file system.
fn write(path: &Path, bytes: &[u8], minutes: u64) {
    std::fs::write(path, bytes).unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(60 * minutes))
        .unwrap();
}

#[test]
fn a_file_loads_as_a_sheet_with_its_clips_and_slices() {
    let dir = root();
    std::fs::write(dir.join("hero.aseprite"), sprite(3, "walk")).unwrap();
    let server = AssetServer::new(&dir).unwrap();
    let mut r = MockRenderer::new();
    let hero = server.aseprite("hero.aseprite", &mut r).unwrap();
    let a = hero.get();
    assert_eq!((a.sheet_width, a.sheet_height, a.columns), (6, 2, 3));
    assert_eq!((a.frame_width, a.frame_height), (2, 2));
    assert_eq!(a.durations_ms, [100, 150, 200]);
    assert_eq!(a.frame_count(), 3);
    assert_eq!(a.clip("walk").unwrap().frames, [0, 1, 2]);
    assert_eq!(a.slice("hurt").unwrap().keys[0].w, 1);
    assert_eq!(a.generation, 0);
    assert!(r.calls().contains(&RecordedCall::CreateTexture(a.texture)));
    assert!(
        r.calls().contains(&RecordedCall::SetTextureFilter(
            a.texture,
            TextureFilter::Nearest
        )),
        "pixel art is drawn sharp"
    );
    // `.ase` is the same.
    std::fs::write(dir.join("old.ase"), sprite(1, "x")).unwrap();
    assert!(server.aseprite("old.ase", &mut r).is_ok());
}

#[test]
fn it_needs_a_renderer_and_a_real_file() {
    let dir = root();
    std::fs::write(dir.join("hero.aseprite"), sprite(1, "x")).unwrap();
    std::fs::write(dir.join("bad.aseprite"), b"not a sprite at all, sorry").unwrap();
    let server = AssetServer::new(&dir).unwrap();
    assert_eq!(
        server.load::<Aseprite>("hero.aseprite").err(),
        Some(AssetError::NeedsRenderer("hero.aseprite".into()))
    );
    let mut r = MockRenderer::new();
    match server.aseprite("bad.aseprite", &mut r) {
        Err(AssetError::Parse(m)) => assert!(m.contains("bad.aseprite"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn changing_the_file_reloads_it_in_place() {
    let dir = root();
    let file = dir.join("hero.aseprite");
    std::fs::write(&file, sprite(2, "walk")).unwrap();
    let server = AssetServer::new(&dir).unwrap();
    let mut r = MockRenderer::new();
    let hero = server.aseprite("hero.aseprite", &mut r).unwrap();
    let before = hero.get().texture;
    assert!(server.reload_changed(Some(&mut r), None).is_empty());

    write(&file, &sprite(4, "run"), 5);
    let done = server.reload_changed(Some(&mut r), None);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].0, "hero.aseprite");
    assert!(done[0].1.is_ok());
    let a = hero.get();
    assert_eq!(a.frame_count(), 4);
    assert_eq!(a.generation, 1);
    assert!(a.clip("run").is_some() && a.clip("walk").is_none());
    assert_ne!(a.texture, before);
    assert!(r.calls().contains(&RecordedCall::DestroyTexture(before)));
    drop(a);

    // A broken file keeps the sprite as it was, and is not retried.
    write(&file, b"oops", 10);
    let done = server.reload_changed(Some(&mut r), None);
    assert!(matches!(done[0].1, Err(AssetError::Parse(_))));
    assert_eq!(hero.get().frame_count(), 4);
    assert_eq!(hero.get().generation, 1);
    assert!(server.reload_changed(Some(&mut r), None).is_empty());
}

#[test]
fn a_file_made_by_the_real_program_loads() {
    let dir = root();
    let real = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ember-aseprite/tests/data/aseprite-test-data/complex.aseprite");
    std::fs::copy(real, dir.join("complex.aseprite")).unwrap();
    let server = AssetServer::new(&dir).unwrap();
    let mut r = MockRenderer::new();
    let a = server.aseprite("complex.aseprite", &mut r).unwrap();
    let a = a.get();
    assert_eq!((a.sheet_width, a.sheet_height, a.columns), (72, 8, 9));
    assert_eq!(a.frame_count(), 9);
    let names: Vec<&str> = a.clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["start", "forward", "ping-pong", "reverse", "end", "red"]
    );
    assert_eq!(a.slices.len(), 3);
}
