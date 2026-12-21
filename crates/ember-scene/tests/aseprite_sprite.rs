//! An `AnimatedSprite` whose `frames` is an Aseprite file (v0.5 A1):
//! tags as clips with their frame times, slices as hit boxes, and the
//! file reloaded while the game runs.

use ember_aseprite::builder::AseBuilder;
use ember_aseprite::{Direction, SliceKey};
use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_scene::ase_sprites::{clip_from, is_aseprite_path};
use ember_scene::prelude::*;
use ember_servers::{MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

fn dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-scene-ase-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, bytes: &[u8], minutes: u64) {
    std::fs::write(path, bytes).unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(60 * minutes))
        .unwrap();
}

/// 4 × 2 pixels, three frames of 100, 100 and 200 ms; the tag `walk` is
/// all of them, `hit` is the last two, played once.
fn hero(extra_tag: &str) -> Vec<u8> {
    let mut b = AseBuilder::rgba(4, 2);
    let layer = b.layer("art");
    for ms in [100u16, 100, 200] {
        let f = b.frame(ms);
        b.cel(f, layer, 0, 0, 4, 2, &[200, 0, 0, 255].repeat(8));
    }
    b.tag(extra_tag, 0, 2);
    b.tag_with("hit", 1, 2, Direction::Forward, 1);
    b.slice("body", 1, 0, 2, 2);
    b.slice_nine("panel", (0, 0, 4, 2), (1, 1, 2, 1));
    b.slice_keys(
        "fist",
        &[
            SliceKey {
                frame: 0,
                x: 0,
                y: 0,
                w: 1,
                h: 1,
                center: None,
                pivot: None,
            },
            SliceKey {
                frame: 2,
                x: 3,
                y: 1,
                w: 1,
                h: 1,
                center: None,
                pivot: None,
            },
        ],
    );
    b.build()
}

struct Game {
    l: SceneLoop<MockRenderer, MockAudio>,
    assets: Arc<AssetServer>,
    file: PathBuf,
}

fn game() -> Game {
    let dir = dir();
    let file = dir.join("hero.aseprite");
    std::fs::write(&file, hero("walk")).unwrap();
    let assets = Arc::new(AssetServer::new(&dir).unwrap());
    let mut sprite = AnimatedSprite::default();
    assert!(sprite.set_property("frames", &Variant::String("hero.aseprite".into())));
    let tree = NodeTree::with_root(sprite);
    let mut l = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    )
    .with_assets(Arc::clone(&assets));
    assert!(l.init());
    Game { l, assets, file }
}

fn sprite(g: &Game) -> &AnimatedSprite {
    g.l.tree
        .get_as::<AnimatedSprite>(g.l.tree.root().unwrap())
        .unwrap()
}

fn sprite_mut(g: &mut Game) -> &mut AnimatedSprite {
    let id = g.l.tree.root().unwrap();
    g.l.tree.get_as_mut::<AnimatedSprite>(id).unwrap()
}

#[test]
fn paths_are_told_by_their_extension() {
    assert!(is_aseprite_path("a/hero.aseprite"));
    assert!(is_aseprite_path("hero.ASE"));
    assert!(!is_aseprite_path("hero.png"));
    assert!(!is_aseprite_path("hero"));
}

#[test]
fn a_frame_time_that_differs_becomes_a_frame_that_stays() {
    let ase = ember_aseprite::AseClip {
        name: "x".into(),
        direction: Direction::Forward,
        looping: true,
        frames: vec![0, 1, 2],
        durations_ms: vec![100, 100, 200],
        user_data: None,
    };
    let clip = clip_from(&ase);
    assert_eq!(clip.frames, [0, 1, 2, 2]);
    assert_eq!(clip.fps, 10.0);
    assert!(clip.looping);
    // Times with no common step are rounded to 10 ms.
    let odd = ember_aseprite::AseClip {
        durations_ms: vec![101, 99, 5],
        looping: false,
        ..ase
    };
    let clip = clip_from(&odd);
    assert_eq!(clip.fps, 100.0);
    assert_eq!(clip.frames.len(), 10 + 10 + 1);
    assert!(!clip.looping);
}

#[test]
fn the_file_gives_the_sprite_its_sheet_and_its_clips() {
    let g = game();
    let s = sprite(&g);
    let frames = s.frames().expect("loaded in ready");
    assert_eq!(frames.frame_size, Vec2::new(4.0, 2.0));
    assert_eq!(frames.columns, 3);
    assert!(frames.texture_id.is_some());
    let walk = frames.clip("walk").unwrap();
    assert_eq!(walk.frames, [0, 1, 2, 2]);
    assert_eq!(walk.fps, 10.0);
    assert!(walk.looping);
    let hit = frames.clip("hit").unwrap();
    assert_eq!(hit.frames, [1, 2, 2]);
    assert!(!hit.looping, "repeat 1 plays once");
    assert!(s.aseprite().is_some());
}

#[test]
fn a_clip_plays_with_the_frame_times_of_the_file() {
    let mut g = game();
    sprite_mut(&mut g).play("walk");
    // 0.0 – 0.1 s is file frame 0, then 1, then 2 for 0.2 s.
    let shown = |g: &mut Game, dt: f32| {
        g.l.process(dt);
        sprite(g).sheet_frame().unwrap()
    };
    assert_eq!(shown(&mut g, 0.05), 0);
    assert_eq!(shown(&mut g, 0.1), 1);
    assert_eq!(shown(&mut g, 0.1), 2);
    assert_eq!(shown(&mut g, 0.1), 2, "the long frame, 0.35 s in");
    assert_eq!(shown(&mut g, 0.1), 0, "and round again");
    g.l.draw();
    let tex = sprite(&g).aseprite().unwrap().get().texture;
    assert!(g.l.rendering().calls().iter().any(|c| matches!(
        c,
        RecordedCall::DrawSprite { texture, src: Some(src), .. }
            if *texture == tex && *src == Rect::new(0.0, 0.0, 4.0, 2.0)
    )));
}

#[test]
fn slices_are_hit_boxes_in_the_sprites_own_space() {
    let mut g = game();
    let s = sprite(&g);
    assert_eq!(s.slice_rect("body"), Some(Rect::new(1.0, 0.0, 2.0, 2.0)));
    assert_eq!(s.slice_rect("nope"), None);
    let nine = s.slice_nine_patch("panel").unwrap();
    assert_eq!((nine.left, nine.top, nine.right, nine.bottom), (1, 1, 1, 0));
    assert_eq!(s.slice_nine_patch("body"), None);
    // A slice that moves with the frame.
    assert_eq!(s.slice_rect("fist"), Some(Rect::new(0.0, 0.0, 1.0, 1.0)));
    {
        let s = sprite_mut(&mut g);
        s.play("walk");
        s.set_frame(3); // the second showing of file frame 2
    }
    assert_eq!(
        sprite(&g).slice_rect("fist"),
        Some(Rect::new(3.0, 1.0, 1.0, 1.0))
    );
    // Mirrored, and moved with `centered`.
    {
        let s = sprite_mut(&mut g);
        s.flip_h = true;
        s.centered = true;
    }
    assert_eq!(
        sprite(&g).slice_rect("body"),
        Some(Rect::new(-2.0 + 1.0, -1.0, 2.0, 2.0))
    );
    // A collision shape takes the box.
    let mut shape = ember_scene::CollisionShape2D::default();
    assert!(sprite(&g).fit_collision_shape("body", &mut shape));
    assert_eq!(shape.size, Vec2::new(2.0, 2.0));
    assert_eq!(shape.transform.position, Vec2::new(0.0, 0.0));
    assert!(!sprite(&g).fit_collision_shape("nope", &mut shape));
}

#[test]
fn changing_the_file_while_it_plays_updates_the_sprite() {
    let mut g = game();
    sprite_mut(&mut g).play("walk");
    g.l.process(0.25); // inside the file's frame 2
    let old_tex = sprite(&g).aseprite().unwrap().get().texture;
    assert_eq!(
        sprite(&g)
            .frames()
            .unwrap()
            .clip("walk")
            .unwrap()
            .frames
            .len(),
        4
    );

    // The artist renames the tag and the clip the sprite plays is gone.
    write(&g.file, &hero("run"), 5);
    let reloaded = g.assets.reload_changed(Some(g.l.rendering_mut()), None);
    assert_eq!(reloaded.len(), 1);
    assert!(reloaded[0].1.is_ok());
    g.l.process(0.0);
    let s = sprite(&g);
    assert!(s.frames().unwrap().clip("run").is_some());
    assert!(s.frames().unwrap().clip("walk").is_none());
    assert_eq!(s.clip(), "", "a clip the file lost falls back to the first");
    assert_eq!(s.current_clip().unwrap().name, "run");
    // It draws with the new sheet, not the destroyed one.
    let new_tex = s.aseprite().unwrap().get().texture;
    assert_ne!(new_tex, old_tex);
    g.l.rendering_mut().clear_calls();
    g.l.draw();
    assert!(g.l.rendering().calls().iter().any(|c| matches!(
        c,
        RecordedCall::DrawSprite { texture, .. } if *texture == new_tex
    )));

    // A file that stays valid with the clip keeps the clip and place.
    sprite_mut(&mut g).play("hit");
    g.l.process(0.1);
    write(&g.file, &hero("run"), 10);
    g.assets.reload_changed(Some(g.l.rendering_mut()), None);
    g.l.process(0.0);
    assert_eq!(sprite(&g).clip(), "hit");
    assert!(sprite(&g).is_playing());
}

#[test]
fn a_bad_file_is_a_warning_and_a_missing_one_draws_nothing() {
    let dir = dir();
    std::fs::write(dir.join("bad.aseprite"), b"nope").unwrap();
    let assets = Arc::new(AssetServer::new(&dir).unwrap());
    for path in ["bad.aseprite", "missing.aseprite"] {
        let mut sprite = AnimatedSprite::default();
        sprite.set_property("frames", &Variant::String(path.into()));
        let mut l = SceneLoop::new(
            NodeTree::with_root(sprite),
            MockRenderer::new(),
            MockAudio::new(),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        )
        .with_assets(Arc::clone(&assets));
        assert!(l.init());
        l.process(0.1);
        l.draw();
        let id = l.tree.root().unwrap();
        assert!(
            l.tree
                .get_as::<AnimatedSprite>(id)
                .unwrap()
                .frames()
                .is_none()
        );
        assert!(
            !l.rendering()
                .calls()
                .iter()
                .any(|c| matches!(c, RecordedCall::DrawSprite { .. }))
        );
    }
}
