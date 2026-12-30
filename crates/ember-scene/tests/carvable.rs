//! v0.5 C1 (ADR-119): `CarvableSprite`, a sprite cut pixel by pixel.
//! Only the changed part of its texture goes to the GPU again, its
//! collision follows the cuts, and a cut that goes through splits it.

use ember_core::math::Rect;
use ember_core::{Color, Image, MainLoop, Variant};
use ember_scene::{
    CarvableSprite, ConvexShapeSource, Node2D, NodeId, NodeName, NodeTree, SceneLoop, SpriteCarved,
    SpriteSplit, StaticBody2D,
};
use ember_servers::physics::{PhysicsServer, Shape};
use ember_servers::{CollisionMask, MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;
use std::sync::{Arc, Mutex};

/// A `w × h` picture, every pixel opaque brown.
fn log_image(w: u32, h: u32) -> Image {
    let mut img = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            img.set_pixel(x, y, Color::new(0.5, 0.3, 0.1, 1.0));
        }
    }
    img
}

type Game = SceneLoop<MockRenderer, MockAudio>;

/// A game with `sprite` under the root (or under a static body), run
/// one frame.
fn game(sprite: CarvableSprite, body: bool) -> (Game, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let parent = if body {
        let b = tree.insert(StaticBody2D::new().at(Vec2::new(100.0, 100.0)));
        tree.attach(b, root).unwrap();
        b
    } else {
        root
    };
    let id = tree.insert(sprite.named("Log"));
    tree.attach(id, parent).unwrap();
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 800.0, 600.0),
    );
    g.init();
    g.process(0.016);
    (g, id)
}

fn log(g: &mut Game, id: NodeId) -> &mut CarvableSprite {
    g.tree.get_as_mut::<CarvableSprite>(id).unwrap()
}

fn uploads(g: &mut Game) -> Vec<RecordedCall> {
    g.rendering_mut()
        .take_calls()
        .into_iter()
        .filter(|c| {
            matches!(
                c,
                RecordedCall::CreateTexture(_)
                    | RecordedCall::UpdateTexture(..)
                    | RecordedCall::DestroyTexture(_)
            )
        })
        .collect()
}

#[test]
fn a_cut_sends_only_the_changed_pixels() {
    let (mut g, id) = game(CarvableSprite::from_image(log_image(40, 100)), false);
    let made = uploads(&mut g);
    let tex = log(&mut g, id).texture_id().expect("a texture of its own");
    assert_eq!(made, [RecordedCall::CreateTexture(tex)]);

    // Node space: centred, so the picture runs from (-20, -50).
    let n = log(&mut g, id).carve_circle(Vec2::new(0.0, 0.0), 3.0);
    assert!(n > 0);
    assert!(!log(&mut g, id).pixel_solid(20, 50));
    assert_eq!(
        log(&mut g, id).image().unwrap().as_bytes()[(50 * 40 + 20) * 4 + 3],
        0
    );
    g.process(0.016);
    let sent = uploads(&mut g);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let RecordedCall::UpdateTexture(t, [x, y, w, h]) = sent[0] else {
        panic!("{sent:?}");
    };
    assert_eq!(t, tex);
    assert!(w <= 6 && h <= 6 && (x, y) == (17, 47), "{x},{y} {w}×{h}");

    // Nothing cut: nothing sent.
    g.process(0.016);
    assert!(uploads(&mut g).is_empty());
}

#[test]
fn a_cut_through_splits_the_log_in_two_nodes() {
    let (mut g, id) = game(
        CarvableSprite::from_image(log_image(100, 20)).at(Vec2::new(300.0, 200.0)),
        false,
    );
    let seen: Arc<Mutex<Vec<(u32, usize)>>> = Arc::default();
    let s = seen.clone();
    g.tree.connect::<SpriteCarved>(id, move |_, e| {
        s.lock().unwrap().push((e.removed, 0));
    });
    let s = seen.clone();
    g.tree.connect::<SpriteSplit>(id, move |_, e| {
        s.lock().unwrap().push((0, e.pieces.len()));
    });
    // A saw cut 2 px wide at x = 30 in the picture (node x = -20).
    log(&mut g, id).carve_line(Vec2::new(-20.0, -20.0), Vec2::new(-20.0, 20.0), 2.0);
    g.process(0.016);
    assert_eq!(*seen.lock().unwrap(), [(40, 0), (0, 1)]);

    let root = g.tree.root().unwrap();
    let logs: Vec<NodeId> = g
        .tree
        .children(root)
        .iter()
        .copied()
        .filter(|c| g.tree.get_as::<CarvableSprite>(*c).is_some())
        .collect();
    assert_eq!(logs.len(), 2);
    let kept = g.tree.get_as::<CarvableSprite>(id).unwrap();
    assert_eq!(kept.area(), 69 * 20, "the right part, the bigger one");
    let piece = g.tree.get_as::<CarvableSprite>(logs[1]).unwrap();
    assert_eq!(piece.area(), 29 * 20);
    assert_eq!(piece.size(), Vec2::new(29.0, 20.0));
    assert_eq!(piece.name(), "Log_1");
    // The piece stays where it was: picture x 0..29 is world 250..279.
    assert_eq!(piece.transform.position, Vec2::new(264.5, 200.0));
    assert!(piece.texture_id().is_some());
}

#[test]
fn a_split_off_piece_keeps_the_texture_name_and_groups() {
    // As if loaded from `art/log.png` (v0.5 P1): the piece names the same
    // picture, so a game can tell what wood it is, and is in the same
    // groups. It keeps its own cut pixels (it does not load the whole
    // picture again).
    let mut s = CarvableSprite::new("art/log.png");
    s.load_images(
        [
            "art/log.png".into(),
            "".into(),
            "".into(),
            "".into(),
            "".into(),
        ],
        [Some(log_image(100, 20)), None, None, None, None],
    );
    let (mut g, id) = game(s.at(Vec2::new(300.0, 200.0)), false);
    g.tree.add_to_group(id, "wood");
    g.tree.add_to_group(id, "birch");
    log(&mut g, id).carve_line(Vec2::new(-20.0, -20.0), Vec2::new(-20.0, 20.0), 2.0);
    g.process(0.016);
    let piece = g.tree.nodes_in_group("wood");
    assert_eq!(piece.len(), 2, "{piece:?}");
    let piece = piece[1];
    assert_eq!(g.tree.groups_of(piece), ["wood", "birch"]);
    let p = g.tree.get_as::<CarvableSprite>(piece).unwrap();
    assert_eq!(p.texture, "art/log.png");
    assert_eq!(p.area(), 29 * 20);
    g.process(0.016);
    let p = g.tree.get_as::<CarvableSprite>(piece).unwrap();
    assert_eq!(p.area(), 29 * 20, "still its own pixels a frame later");
    assert_eq!(p.size(), Vec2::new(29.0, 20.0));
}

#[test]
fn crumbs_are_cleared_not_split_off() {
    let (mut g, id) = game(CarvableSprite::from_image(log_image(30, 30)), false);
    // Cut off a 2×2 bit in the top-left corner: 4 pixels, under 6.
    let s = log(&mut g, id);
    let taken = s.carve_line(Vec2::new(-12.5, -16.0), Vec2::new(-12.5, -12.5), 1.0)
        + s.carve_line(Vec2::new(-16.0, -12.5), Vec2::new(-12.5, -12.5), 1.0);
    assert_eq!(taken, 5);
    g.process(0.016);
    let root = g.tree.root().unwrap();
    assert_eq!(g.tree.children(root).len(), 1, "no piece made");
    assert_eq!(log(&mut g, id).area(), 900 - 5 - 4);
}

#[test]
fn splits_off_keeps_one_node() {
    let mut s = CarvableSprite::from_image(log_image(60, 10));
    s.splits = false;
    let (mut g, id) = game(s, false);
    log(&mut g, id).carve_line(Vec2::new(0.0, -9.0), Vec2::new(0.0, 9.0), 2.0);
    g.process(0.016);
    let root = g.tree.root().unwrap();
    assert_eq!(g.tree.children(root).len(), 1);
    assert_eq!(log(&mut g, id).area(), 58 * 10);
}

#[test]
fn under_a_static_body_its_pixels_collide() {
    let (mut g, id) = game(CarvableSprite::from_image(log_image(40, 40)), true);
    g.physics_process(1.0 / 60.0);
    let hits = |g: &mut Game, at: Vec2| {
        g.physics_mut()
            .query_overlaps(&Shape::Circle { radius: 1.0 }, at, CollisionMask::ALL)
            .len()
    };
    // The body is at (100, 100), the sprite centred on it.
    assert_eq!(hits(&mut g, Vec2::new(100.0, 100.0)), 1);
    assert_eq!(hits(&mut g, Vec2::new(130.0, 100.0)), 0);
    // A hole in the middle: nothing there any more.
    log(&mut g, id).carve_circle(Vec2::ZERO, 6.0);
    g.process(0.016);
    g.physics_process(1.0 / 60.0);
    assert_eq!(hits(&mut g, Vec2::new(100.0, 100.0)), 0);
    assert_eq!(hits(&mut g, Vec2::new(85.0, 100.0)), 1);
}

#[test]
fn convex_shapes_are_in_metres_and_follow_the_cuts() {
    let mut s = CarvableSprite::from_image(log_image(100, 20));
    s.pixels_per_metre = 100.0;
    let (mut g, id) = game(s, false);
    let first = log(&mut g, id).shapes_version();
    let area = log(&mut g, id).convex_shapes().area();
    assert!((area - 0.2).abs() < 1e-5, "{area}");
    log(&mut g, id).bite(Vec2::new(-80.0, 0.0), Vec2::X, 8.0, 10.0);
    g.process(0.016);
    let s = log(&mut g, id);
    assert!(s.shapes_version() > first);
    let shapes = s.convex_shapes();
    assert!(shapes.pieces.len() > 1);
    assert!(shapes.pieces.iter().all(|p| p.len() >= 3 && p.len() <= 8));
    assert!(shapes.area() < 0.2);
    // Centred: the shapes sit round the origin, ±0.5 m by ±0.1 m.
    let min = shapes
        .pieces
        .iter()
        .flatten()
        .copied()
        .reduce(Vec2::min)
        .unwrap();
    assert!((min - Vec2::new(-0.5, -0.1)).length() < 1e-5, "{min}");
}

#[test]
fn the_normal_map_is_cut_with_the_picture() {
    let normal = log_image(20, 20);
    let s = CarvableSprite::from_image(log_image(20, 20)).with_normal_image(normal);
    let (mut g, id) = game(s, false);
    let made = uploads(&mut g);
    assert_eq!(made.len(), 2, "colour and normal: {made:?}");
    log(&mut g, id).carve_circle(Vec2::ZERO, 2.0);
    g.process(0.016);
    let sent = uploads(&mut g);
    assert_eq!(sent.len(), 2, "both get the same part: {sent:?}");
    g.draw();
    let normals = g
        .rendering()
        .calls()
        .iter()
        .filter(|c| matches!(c, RecordedCall::DrawNormalMap { .. }))
        .count();
    assert_eq!(normals, 1);
}

#[test]
fn a_removed_sprite_frees_its_texture_and_a_copy_makes_its_own() {
    let (mut g, id) = game(CarvableSprite::from_image(log_image(8, 8)), false);
    let tex = log(&mut g, id).texture_id().unwrap();
    let copy = log(&mut g, id).clone();
    assert_eq!(copy.texture_id(), None);
    uploads(&mut g);
    g.tree.remove(id);
    g.process(0.016);
    assert_eq!(uploads(&mut g), [RecordedCall::DestroyTexture(tex)]);
}

#[test]
fn properties_save_and_load() {
    let mut s = CarvableSprite::new("art/log.png");
    for (k, v) in [
        ("normal_map", Variant::String("art/log_n.png".into())),
        ("carved_mask", Variant::String("art/log_cut.png".into())),
        ("connectivity", Variant::String("Eight".into())),
        ("min_piece_area", Variant::Float(12.0)),
        ("simplify", Variant::Float(0.0)),
        ("splits", Variant::Bool(false)),
    ] {
        assert!(s.set_property(k, &v), "{k}");
        assert_eq!(s.get_property(k), Some(v), "{k}");
    }
    assert!(!s.set_property("connectivity", &Variant::String("Six".into())));
    assert_eq!(
        s.get_property("texture"),
        Some(Variant::String("art/log.png".into()))
    );
    assert!(s.property_list().contains(&"alpha_threshold"));
    assert!(!s.property_doc("carved_mask").is_empty());
}

#[test]
fn transparent_pixels_start_empty() {
    let mut img = log_image(10, 10);
    for y in 0..10 {
        img.set_pixel(0, y, Color::new(0.0, 0.0, 0.0, 0.2));
    }
    let s = CarvableSprite::from_image(img);
    assert_eq!(s.area(), 90);
    assert!(!s.pixel_solid(0, 3) && s.pixel_solid(1, 3));
}

#[test]
fn a_texture_path_loads_its_own_copy() {
    const PIXEL: &[u8] = include_bytes!("../../../assets/test_fixtures/pixel.png");
    let dir = std::env::temp_dir().join(format!("ember-carvable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.png"), PIXEL).unwrap();
    let assets = Arc::new(ember_assets::AssetServer::new(&dir).unwrap().read_only());

    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let mut s = CarvableSprite::new("p.png");
    s.normal_map = "p.png".into();
    s.carved_mask = "missing.png".into();
    let id = tree.insert(s);
    tree.attach(id, root).unwrap();
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    )
    .with_assets(assets);
    g.init();
    g.process(0.016);
    let s = log(&mut g, id);
    assert_eq!(s.size(), Vec2::new(2.0, 2.0));
    let solid = s.area();
    assert_eq!(solid, 4);
    assert!(s.texture_id().is_some());
    let made = uploads(&mut g);
    assert_eq!(made.len(), 2, "colour and normal, its own: {made:?}");

    // The same picture as a carved mask changes nothing.
    log(&mut g, id).carved_mask = "p.png".into();
    g.process(0.016);
    assert_eq!(log(&mut g, id).area(), solid);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A 40 × 20 log whose rows 6 to 9 carry weight.
fn cored() -> CarvableSprite {
    let mut core = Image::new(40, 20);
    for y in 6..10 {
        for x in 0..40 {
            core.set_pixel(x, y, Color::WHITE);
        }
    }
    let mut s = CarvableSprite::new("art/log.png");
    s.core_mask = "art/log_core.png".into();
    s.load_images(
        [
            "art/log.png".into(),
            "".into(),
            "".into(),
            "art/log_core.png".into(),
            String::new(),
        ],
        [Some(log_image(40, 20)), None, None, Some(core), None],
    );
    s.rebuild_shapes();
    s
}

fn covered(s: &CarvableSprite) -> u32 {
    s.collision_rects().iter().map(|r| r.area()).sum()
}

#[test]
fn only_the_core_collides_and_the_rest_snaps() {
    let mut s = cored();
    assert_eq!(s.area(), 800, "every pixel is drawn");
    assert_eq!(covered(&s), 160, "the core collides");
    let was = s.shapes_version();
    // Something hard below the middle of the picture, across the core too.
    let gone = s.snap_twigs(|p| p.y > -2.0);
    assert_eq!(gone, 400, "rows 8 to 19 less the core's two");
    s.rebuild_shapes();
    assert_eq!((s.area(), covered(&s)), (400, 160));
    assert_eq!(s.shapes_version(), was, "what collides is as it was");
    // Without a core nothing snaps.
    let mut plain = CarvableSprite::from_image(log_image(40, 20));
    plain.rebuild_shapes();
    assert_eq!(plain.snap_twigs(|_| true), 0);
}

#[test]
fn pieces_keep_their_part_of_the_core() {
    let (mut g, id) = game(cored(), false);
    // Sawn across, then a slab with no core cut off the bigger piece.
    log(&mut g, id).carve_line(Vec2::new(-10.0, -20.0), Vec2::new(-10.0, 20.0), 2.0);
    g.process(0.016);
    let root = g.tree.root().unwrap();
    let find = |g: &Game, name: &str| {
        let all = g.tree.children(root).to_vec();
        let named = |n: &&NodeId| g.tree.get(**n).unwrap().name() == name;
        *all.iter().find(named).unwrap()
    };
    let end = find(&g, "Log_1");
    let end = log(&mut g, end);
    assert_eq!((end.area(), covered(end)), (9 * 20, 9 * 4));
    log(&mut g, id).carve_line(Vec2::new(-30.0, 4.0), Vec2::new(30.0, 4.0), 2.0);
    g.process(0.016);
    let slab = find(&g, "Log_2");
    let slab = log(&mut g, slab);
    assert_eq!(covered(slab), slab.area(), "no core in it: all collides");
}

/// Bark with pale wood in it: a cut shows the wood on the pixels beside it
/// and nowhere else, and a piece cut off keeps it.
#[test]
fn a_cut_lays_bare_what_is_inside() {
    let pale = Color::new(0.9, 0.8, 0.6, 1.0);
    let mut wood = Image::new(40, 20);
    for y in 0..20 {
        for x in 0..40 {
            wood.set_pixel(x, y, pale);
        }
    }
    let mut s = CarvableSprite::new("art/log.png");
    s.inner_texture = "art/log_wood.png".into();
    let paths = s.paths_to_load().unwrap();
    s.load_images(
        paths,
        [Some(log_image(40, 20)), None, None, None, Some(wood)],
    );
    let is_pale = |s: &CarvableSprite, x: u32, y: u32| {
        let image = s.image().unwrap();
        image.as_bytes()[((y * image.width() + x) * 4) as usize] > 200
    };
    assert!((0..40).all(|x| !is_pale(&s, x, 10)), "whole: only bark");
    // A saw cut, 2 px wide, right across at x = 9 and 10.
    s.carve_line(Vec2::new(-10.0, -12.0), Vec2::new(-10.0, 12.0), 2.0);
    for y in 0..20 {
        let bare: Vec<u32> = (0..40).filter(|x| is_pale(&s, *x, y)).collect();
        let cut: Vec<u32> = (0..40)
            .filter(|x| !s.pixel_solid(*x as i32, y as i32))
            .collect();
        assert_eq!(bare, [cut[0] - 1, cut[cut.len() - 1] + 1], "row {y}");
    }
    let (mut g, id) = game(s, false);
    g.process(0.016);
    let pieces: Vec<NodeId> = (g.tree.children(g.tree.root().unwrap()).iter().copied())
        .filter(|n| *n != id)
        .collect();
    assert_eq!(pieces.len(), 1);
    let small = log(&mut g, pieces[0]);
    let w = small.size().x as u32;
    assert!(is_pale(small, w - 1, 10), "the end that was sawn");
    assert!(!is_pale(small, 0, 10), "the old end");
}
