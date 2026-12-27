//! Bitmap pixel fonts (`.fnt` + its pages) load as a `Font` (v0.5 E1).

use ember_assets::{AssetError, AssetServer};
use ember_servers::{MockRenderer, RecordedCall, RenderingServer, TextureFilter, bitmap_font};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

const FNT: &str = include_str!("../../../assets/test_fixtures/ember_pixel.fnt");
const PNG: &[u8] = include_bytes!("../../../assets/test_fixtures/ember_pixel.png");

fn root() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-assets-fnt-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::write(dir.join("fonts/pixel.fnt"), FNT).unwrap();
    std::fs::write(dir.join("fonts/ember_pixel.png"), PNG).unwrap();
    dir
}

#[test]
fn a_fnt_file_loads_its_page_sharp_and_registers_a_bitmap_font() {
    let server = AssetServer::new(root()).unwrap();
    let mut r = MockRenderer::new();
    let font = server.font("fonts/pixel.fnt", &mut r).unwrap();
    let id = font.get().id;
    assert!(bitmap_font::is_bitmap(id));
    let bitmap = bitmap_font::get(id).expect("registered");
    assert_eq!(bitmap.data.face, "Ember Pixel");
    assert_eq!(bitmap.pages.len(), 1);
    let calls = r.take_calls();
    assert!(calls.contains(&RecordedCall::SetTextureFilter(
        bitmap.pages[0],
        TextureFilter::Nearest
    )));
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, RecordedCall::CreateFont(_)))
    );
    // Measured like any font: "Hi" is H (5 + 1) and i (1 + 1).
    assert_eq!(r.measure_line(Some(id), "Hi", 9.0).width, 8.0);
    assert_eq!(r.measure_line(Some(id), "Hi", 18.0).width, 16.0);
}

#[test]
fn a_missing_page_says_which_file() {
    let dir = root();
    std::fs::remove_file(dir.join("fonts/ember_pixel.png")).unwrap();
    let server = AssetServer::new(dir).unwrap();
    let mut r = MockRenderer::new();
    let err = server.font("fonts/pixel.fnt", &mut r).unwrap_err();
    assert_eq!(
        err,
        AssetError::NotFound("fonts/ember_pixel.png (a page of fonts/pixel.fnt)".into())
    );
}

#[test]
fn a_broken_fnt_says_where() {
    let dir = root();
    std::fs::write(dir.join("fonts/bad.fnt"), "common lineHeight=oops base=7\n").unwrap();
    let server = AssetServer::new(dir).unwrap();
    let mut r = MockRenderer::new();
    let err = server
        .font("fonts/bad.fnt", &mut r)
        .unwrap_err()
        .to_string();
    assert!(err.contains("fonts/bad.fnt: line 1"), "{err}");
}

#[test]
fn a_hot_reload_keeps_the_id_and_frees_the_old_page() {
    let dir = root();
    let server = AssetServer::new(&dir).unwrap();
    let mut r = MockRenderer::new();
    let font = server.font("fonts/pixel.fnt", &mut r).unwrap();
    let id = font.get().id;
    let old_page = bitmap_font::get(id).unwrap().pages[0];
    // The space gets wider.
    let edited = FNT.replace(
        "char id=32 x=0 y=0 width=0 height=0 xoffset=0 yoffset=7 xadvance=3",
        "char id=32 x=0 y=0 width=0 height=0 xoffset=0 yoffset=7 xadvance=9",
    );
    let path = dir.join("fonts/pixel.fnt");
    std::fs::write(&path, edited).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(600))
        .unwrap();
    r.take_calls();
    assert_eq!(server.reload_changed(Some(&mut r), None).len(), 1);
    assert_eq!(font.get().id, id, "the same id");
    assert_eq!(r.measure_line(Some(id), " ", 9.0).width, 9.0);
    assert!(r.calls().contains(&RecordedCall::DestroyTexture(old_page)));
}
