//! Normal maps (v0.5 A2, ADR-111): `normal_map` on `Sprite`,
//! `AnimatedSprite` and `TileMap`, saved in scenes and set by name, drawn
//! as the colour picture's twin; `height` on `Light2D`; and a node with
//! no normal map drawing exactly what it did before.

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{ClassDB, Color, Variant};
use ember_input::Input;
use ember_scene::{
    AnimatedSprite, ClassDbNodes, Darkness2D, DrawContext, Light2D, Node2D, NodeTree, PackedScene,
    Servers, Sprite, SpriteFrames, TileMap, TileSet, builtin_classes,
};
use ember_servers::{
    LIGHT_HEIGHT, LinearPhysics, MockAudio, MockRenderer, RecordedCall, TextureId,
};
use glam::Vec2;
use std::sync::Arc;

fn classes() -> ClassDB {
    builtin_classes()
}

fn calls(tree: &NodeTree) -> Vec<RecordedCall> {
    let mut r = MockRenderer::new();
    tree.draw(&mut DrawContext::new(&mut r));
    r.take_calls()
        .into_iter()
        .filter(|c| {
            matches!(
                c,
                RecordedCall::DrawSprite { .. } | RecordedCall::DrawNormalMap { .. }
            )
        })
        .collect()
}

fn colour() -> TextureId {
    TextureId::new(3)
}

fn normal_id() -> TextureId {
    TextureId::new(4)
}

#[test]
fn a_sprite_draws_its_normal_map_right_after_its_picture_with_the_same_rect() {
    let sprite = Sprite::default()
        .with_texture(colour(), Vec2::new(16.0, 16.0))
        .with_normal_texture(normal_id());
    let seen = calls(&NodeTree::with_root(sprite));
    let [
        RecordedCall::DrawSprite { dst, src, .. },
        RecordedCall::DrawNormalMap {
            normal,
            dst: normal_dst,
            src: normal_src,
            ..
        },
    ] = &seen[..]
    else {
        panic!("{seen:?}");
    };
    assert_eq!(*normal, normal_id());
    assert_eq!((dst, src), (normal_dst, normal_src));
}

#[test]
fn a_flipped_sprite_flips_its_normal_map_with_it() {
    let mut sprite = Sprite::default()
        .with_texture(colour(), Vec2::new(16.0, 16.0))
        .with_normal_texture(normal_id());
    sprite.flip_h = true;
    let seen = calls(&NodeTree::with_root(sprite));
    let [
        RecordedCall::DrawSprite { src: Some(a), .. },
        RecordedCall::DrawNormalMap { src: Some(b), .. },
    ] = &seen[..]
    else {
        panic!("{seen:?}");
    };
    assert!(a.w < 0.0, "the picture is mirrored");
    assert_eq!(a, b, "and so is its normal map");
}

#[test]
fn without_a_normal_map_nothing_is_added_to_the_draw() {
    let sprite = Sprite::default().with_texture(colour(), Vec2::new(16.0, 16.0));
    let seen = calls(&NodeTree::with_root(sprite));
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(matches!(seen[0], RecordedCall::DrawSprite { .. }));
    // A normal map with no picture draws nothing either.
    let bare = Sprite::default().with_normal_texture(normal_id());
    assert!(calls(&NodeTree::with_root(bare)).is_empty());
}

const SHEET: &str = r#"(
    frame_size: (16.0, 24.0),
    columns: 2,
    clips: [(name: "idle", frames: [0, 1], fps: 4.0)],
)"#;

#[test]
fn an_animated_sprite_draws_the_same_frame_of_its_normal_sheet() {
    let set = SpriteFrames::from_ron(SHEET)
        .unwrap()
        .with_texture_id(colour());
    let mut sprite = AnimatedSprite::new(Arc::new(set)).with_normal_texture(normal_id());
    sprite.set_frame(1);
    let seen = calls(&NodeTree::with_root(sprite));
    let [
        RecordedCall::DrawSprite { src: Some(a), .. },
        RecordedCall::DrawNormalMap {
            normal,
            src: Some(b),
            ..
        },
    ] = &seen[..]
    else {
        panic!("{seen:?}");
    };
    assert_eq!(*normal, normal_id());
    assert_eq!(a, b);
    assert_eq!(
        *a,
        Rect::new(16.0, 0.0, 16.0, 24.0),
        "frame 1, second column"
    );
}

#[test]
fn a_tile_map_draws_a_normal_cell_for_each_atlas_cell() {
    let set = TileSet::from_ron(
        r#"(texture: "t.png", tile_size: (8.0, 8.0),
            tiles: [(symbol: '#', atlas: Some((1, 0))), (symbol: 'x', color: (1.0, 0.0, 0.0, 1.0))])"#,
    )
    .unwrap()
    .with_texture_id(colour());
    let map = TileMap::from_rows(&["#x#"], Vec2::splat(8.0))
        .with_tile_set(Arc::new(set))
        .with_normal_texture(normal_id());
    let seen = calls(&NodeTree::with_root(map));
    // Two atlas tiles, each a picture and its normals; the plain colour
    // tile has no atlas cell, so no normals.
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert!(matches!(seen[0], RecordedCall::DrawSprite { .. }));
    assert!(matches!(seen[1], RecordedCall::DrawNormalMap { .. }));
    let (RecordedCall::DrawSprite { src: a, .. }, RecordedCall::DrawNormalMap { src: b, .. }) =
        (&seen[2], &seen[3])
    else {
        panic!("{seen:?}");
    };
    assert_eq!(a, b);
}

#[test]
fn normal_map_is_a_property_on_all_three_nodes_saved_and_loaded() {
    let classes = classes();
    for (class, extra) in [
        ("Sprite", r#""texture": String("a.png"),"#),
        ("AnimatedSprite", r#""frames": String("a.esprites"),"#),
        ("TileMap", r#""tile_set": String("a.etileset"),"#),
    ] {
        let text = format!(
            r#"(format: 1, uid: "uid://n", nodes: [(name: "N", class: "{class}", properties: {{
                {extra} "normal_map": String("art/a_n.png"),
            }})])"#
        );
        let mut tree = NodeTree::new();
        let root = PackedScene::from_ron(&text)
            .unwrap()
            .instantiate(&classes, &mut tree)
            .unwrap_or_else(|e| panic!("{class}: {e}"));
        let node = tree.get(root).unwrap();
        assert_eq!(
            node.get_property("normal_map"),
            Some(Variant::String("art/a_n.png".into())),
            "{class}"
        );
        // Saved back: the path is in the file, and loads again.
        let saved = PackedScene::from_tree(&tree, root, &classes, "uid://n")
            .unwrap()
            .to_ron();
        assert!(saved.contains("art/a_n.png"), "{class}: {saved}");
        let mut again = NodeTree::new();
        let root = PackedScene::from_ron(&saved)
            .unwrap()
            .instantiate(&classes, &mut again)
            .unwrap();
        assert_eq!(
            again.get(root).unwrap().get_property("normal_map"),
            Some(Variant::String("art/a_n.png".into())),
            "{class}"
        );
        // A node with none writes nothing for it.
        let plain = ClassDbNodes::instantiate_node(&classes, class).unwrap();
        assert_eq!(
            plain.get_property("normal_map"),
            Some(Variant::String(String::new())),
            "{class}"
        );
    }
}

#[test]
fn an_old_scene_loads_flat_and_saves_an_empty_normal_map() {
    let classes = classes();
    let text = r#"(format: 1, uid: "uid://p", nodes: [(name: "S", class: "Sprite", properties: {"texture": String("a.png")}), (name: "L", class: "Light2D", parent: ".")])"#;
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(text)
        .unwrap()
        .instantiate(&classes, &mut tree)
        .unwrap();
    assert_eq!(tree.get_as::<Sprite>(root).unwrap().normal_map, "");
    let lamp = tree.find(root, "L").unwrap();
    assert_eq!(tree.get_as::<Light2D>(lamp).unwrap().height, LIGHT_HEIGHT);
    let saved = PackedScene::from_tree(&tree, root, &classes, "uid://p")
        .unwrap()
        .to_ron();
    assert!(saved.contains(r#""normal_map": String("")"#), "{saved}");
}

#[test]
fn a_light_has_a_height_that_reaches_the_renderer() {
    let mut light = Light2D::default();
    assert_eq!(light.height, LIGHT_HEIGHT);
    light.height = 40.0;
    light.transform.scale = Vec2::splat(2.0);
    let tree = NodeTree::with_root(light);
    let mut r = MockRenderer::new();
    tree.draw(&mut DrawContext::new(&mut r));
    // Only a Darkness2D asks for lights to be drawn: a scene with both.
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let mut lamp = Light2D::default();
    lamp.height = 40.0;
    lamp.transform.scale = Vec2::splat(2.0);
    for node in [
        Box::new(lamp) as Box<dyn ember_scene::Node>,
        Box::new(Darkness2D::new(Color::BLACK)),
    ] {
        let id = tree.insert_boxed(node);
        tree.attach(id, root).unwrap();
    }
    let mut r = MockRenderer::new();
    tree.draw(&mut DrawContext::new(&mut r));
    let lights = r
        .take_calls()
        .into_iter()
        .find_map(|c| match c {
            RecordedCall::DrawLights { lights, .. } => Some(lights),
            _ => None,
        })
        .expect("the darkness draws its lights");
    assert_eq!(
        lights[0].height, 80.0,
        "scaled with the node, as the radius is"
    );
}

// --- Loading and hot reload ---

const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");

fn project() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-normal-maps-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    for name in ["c.png", "n.png", "m.png"] {
        std::fs::write(dir.join("art").join(name), PIXEL).unwrap();
    }
    dir
}

fn step(tree: &mut NodeTree, r: &mut MockRenderer, assets: &AssetServer, dt: f32) {
    let mut audio = MockAudio::new();
    let mut physics = LinearPhysics::new();
    let input = Input::default();
    let mut servers = Servers {
        rendering: r,
        audio: &mut audio,
        physics: &mut physics,
        input: &input,
        assets: Some(assets),
        scripts: None,
    };
    tree.flush(&mut servers);
    if dt > 0.0 {
        tree.process(&mut servers, dt);
    }
}

fn normal_drawn(tree: &NodeTree, r: &mut MockRenderer) -> Option<TextureId> {
    tree.draw(&mut DrawContext::new(r));
    r.take_calls().into_iter().find_map(|c| match c {
        RecordedCall::DrawNormalMap { normal, .. } => Some(normal),
        _ => None,
    })
}

#[test]
fn the_normal_map_loads_changes_with_its_path_and_follows_its_file() {
    let dir = project();
    let assets = AssetServer::new(&dir).unwrap();
    let mut sprite = Sprite::new("art/c.png");
    sprite.normal_map = "art/n.png".into();
    let mut tree = NodeTree::with_root(sprite);
    let root = tree.root().unwrap();
    let mut r = MockRenderer::new();
    step(&mut tree, &mut r, &assets, 0.0);
    let first = normal_drawn(&tree, &mut r).expect("loaded in ready");

    // Another path while the game runs (a script, the inspector).
    tree.get_as_mut::<Sprite>(root).unwrap().normal_map = "art/m.png".into();
    step(&mut tree, &mut r, &assets, 0.016);
    let second = normal_drawn(&tree, &mut r).expect("loaded again");
    assert_ne!(first, second, "its own texture");

    // The file changes on disk: the same node draws the new texture.
    std::fs::write(dir.join("art/m.png"), PIXEL).unwrap();
    std::fs::File::options()
        .write(true)
        .open(dir.join("art/m.png"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10))
        .unwrap();
    let reloaded = assets.reload_changed(Some(&mut r), None);
    assert_eq!(reloaded.len(), 1, "{reloaded:?}");
    let third = normal_drawn(&tree, &mut r).expect("still drawn");
    assert_ne!(second, third, "the reloaded texture, no restart");

    // Emptied: the sprite is flat again.
    tree.get_as_mut::<Sprite>(root).unwrap().normal_map.clear();
    step(&mut tree, &mut r, &assets, 0.016);
    assert_eq!(normal_drawn(&tree, &mut r), None);
}

#[test]
fn a_missing_normal_map_leaves_the_sprite_flat() {
    let dir = project();
    let assets = AssetServer::new(&dir).unwrap();
    let mut sprite = Sprite::new("art/c.png");
    sprite.normal_map = "art/nope.png".into();
    let mut tree = NodeTree::with_root(sprite);
    let mut r = MockRenderer::new();
    step(&mut tree, &mut r, &assets, 0.0);
    step(&mut tree, &mut r, &assets, 0.016);
    r.take_calls();
    tree.draw(&mut DrawContext::new(&mut r));
    let calls = r.take_calls();
    assert!(
        calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawSprite { .. }))
    );
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawNormalMap { .. }))
    );
}

#[test]
fn a_reloaded_normal_map_is_made_sharp_again() {
    let dir = project();
    let assets = AssetServer::new(&dir).unwrap();
    let mut sprite = Sprite::new("art/c.png");
    sprite.filter = ember_servers::TextureFilter::Nearest;
    sprite.normal_map = "art/n.png".into();
    let mut tree = NodeTree::with_root(sprite);
    let mut r = MockRenderer::new();
    step(&mut tree, &mut r, &assets, 0.0);
    let first = normal_drawn(&tree, &mut r).expect("loaded in ready");

    std::fs::File::options()
        .write(true)
        .open(dir.join("art/n.png"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(assets.reload_changed(Some(&mut r), None).len(), 1);
    r.take_calls();
    step(&mut tree, &mut r, &assets, 0.016);
    let after_reload = r.take_calls();
    let now = normal_drawn(&tree, &mut r).expect("still drawn");
    assert_ne!(first, now);
    let sharp = |c: &RecordedCall| matches!(c, RecordedCall::SetTextureFilter(id, ember_servers::TextureFilter::Nearest) if *id == now);
    assert!(
        after_reload.iter().any(sharp),
        "sharp again: {after_reload:?}"
    );
    // Once is enough: the next step does not set it again.
    step(&mut tree, &mut r, &assets, 0.016);
    let calls = r.take_calls();
    assert!(!calls.iter().any(sharp), "only once: {calls:?}");
}
