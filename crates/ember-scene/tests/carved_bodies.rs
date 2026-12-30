//! Wave 3: carving meets rigid bodies. A `RigidBody2D` with a
//! `CarvableSprite` child collides with the sprite's convex pieces (not
//! its `CollisionShape2D`), again after every cut; static bodies with a
//! carvable child give rigid bodies its turned pieces; and a sprite that
//! splits under a rigid body gives each piece its own body.

use ember_core::math::Rect;
use ember_core::{Color, Image, MainLoop};
use ember_scene::{
    CarvableSprite, CollisionShape2D, Node2D, NodeId, NodeName, NodeTree, PhysicsSettings,
    RigidBody2D, SceneLoop, StaticBody2D,
};
use ember_servers::{MockAudio, MockRenderer};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;

type Game = SceneLoop<MockRenderer, MockAudio>;

/// A `w × h` picture, every pixel opaque.
fn wood(w: u32, h: u32) -> Image {
    let mut img = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            img.set_pixel(x, y, Color::new(0.5, 0.3, 0.1, 1.0));
        }
    }
    img
}

/// A game at 24 pixels a metre with a floor whose top is at y = 200.
fn game(build: impl FnOnce(&mut NodeTree, NodeId)) -> Game {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let floor = tree.insert(StaticBody2D::new().at(Vec2::new(0.0, 216.0)));
    tree.attach(floor, root).unwrap();
    let shape = tree.insert(CollisionShape2D::rect(Vec2::new(4000.0, 32.0)));
    tree.attach(shape, floor).unwrap();
    build(&mut tree, root);
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 800.0, 600.0),
    )
    .with_physics_settings(PhysicsSettings {
        pixels_per_metre: 24.0,
        ..PhysicsSettings::default()
    });
    g.init();
    g
}

fn run(g: &mut Game, frames: usize) {
    for _ in 0..frames {
        g.process(DT);
        g.physics_process(DT);
    }
}

fn add(tree: &mut NodeTree, parent: NodeId, node: impl ember_scene::Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

fn rigid_bodies(g: &Game) -> Vec<NodeId> {
    let root = g.tree.root().unwrap();
    g.tree
        .children(root)
        .iter()
        .copied()
        .filter(|c| g.tree.get_as::<RigidBody2D>(*c).is_some())
        .collect()
}

#[test]
fn a_rigid_body_collides_with_its_carvable_sprite_and_follows_cuts() {
    let mut body = NodeId::default();
    let mut sprite = NodeId::default();
    let mut g = game(|tree, root| {
        body = add(tree, root, RigidBody2D::new().at(Vec2::new(0.0, 100.0)));
        // A CollisionShape2D far too small: the sprite's pieces win.
        add(tree, body, CollisionShape2D::rect(Vec2::splat(4.0)));
        sprite = add(
            tree,
            body,
            CarvableSprite::from_image(wood(40, 40)).named("Block"),
        );
    });
    run(&mut g, 180);
    let y = |g: &Game| {
        g.tree
            .get_as::<RigidBody2D>(body)
            .unwrap()
            .transform
            .position
            .y
    };
    assert!(
        (y(&g) - 180.0).abs() < 0.6,
        "rests on its 40 px picture: {}",
        y(&g)
    );

    // Cut away the bottom half: the body sinks by 20 px onto what is left.
    g.tree
        .get_as_mut::<CarvableSprite>(sprite)
        .unwrap()
        .carve_polygon(&[
            Vec2::new(-30.0, 0.0),
            Vec2::new(30.0, 0.0),
            Vec2::new(30.0, 30.0),
            Vec2::new(-30.0, 30.0),
        ]);
    run(&mut g, 180);
    assert!(
        (y(&g) - 200.0).abs() < 0.6,
        "the half left rests: {}",
        y(&g)
    );
}

#[test]
fn a_turned_static_carvable_holds_rigid_bodies_with_its_turned_pieces() {
    let mut crate_id = NodeId::default();
    let mut g = game(|tree, root| {
        // A 200 × 10 plank stood on end: a wall from y = 0 to 200.
        let mut w = StaticBody2D::new().at(Vec2::new(0.0, 100.0));
        w.transform.rotation = 90f32.to_radians();
        let wall = add(tree, root, w);
        add(tree, wall, CarvableSprite::from_image(wood(200, 10)));
        crate_id = add(tree, root, RigidBody2D::new().at(Vec2::new(0.0, -100.0)));
        add(tree, crate_id, CollisionShape2D::rect(Vec2::splat(8.0)));
    });
    run(&mut g, 180);
    let y = g
        .tree
        .get_as::<RigidBody2D>(crate_id)
        .unwrap()
        .transform
        .position
        .y;
    // On the wall's top (y = 0), not on an unturned plank (y = 95).
    assert!((y + 4.0).abs() < 0.6, "on top of the wall: {y}");
}

#[test]
fn a_split_under_a_rigid_body_gives_each_piece_a_body() {
    let mut body = NodeId::default();
    let mut sprite = NodeId::default();
    let mut g = game(|tree, root| {
        let mut b = RigidBody2D::new().at(Vec2::new(0.0, 190.0)).named("Log");
        b.mass = 12.0;
        b.friction = 0.9;
        body = add(tree, root, b);
        tree.add_to_group(body, "logs");
        sprite = add(
            tree,
            body,
            CarvableSprite::from_image(wood(120, 20)).named("Wood"),
        );
    });
    run(&mut g, 60);
    assert_eq!(rigid_bodies(&g).len(), 1);
    // A saw cut at picture x = 40 (node x = -20), right through.
    g.tree
        .get_as_mut::<CarvableSprite>(sprite)
        .unwrap()
        .carve_line(Vec2::new(-20.0, -15.0), Vec2::new(-20.0, 15.0), 2.0);
    {
        let b = g.tree.get_as_mut::<RigidBody2D>(body).unwrap();
        b.linear_velocity = Vec2::new(30.0, 0.0);
    }
    run(&mut g, 1);
    let bodies = rigid_bodies(&g);
    assert_eq!(bodies.len(), 2, "one body per piece");
    let new = bodies[1];
    let nb = g.tree.get_as::<RigidBody2D>(new).unwrap();
    assert_eq!(nb.name(), "Log_1");
    assert_eq!(nb.friction, 0.9, "the body's settings");
    assert_eq!(g.tree.groups_of(new), ["logs"], "and its groups");
    let ob = g.tree.get_as::<RigidBody2D>(body).unwrap();
    // The mass is shared by area: 79 × 20 kept, 39 × 20 moved.
    assert!((ob.mass + nb.mass - 12.0).abs() < 1e-4);
    assert!((nb.mass - 12.0 * 39.0 / 118.0).abs() < 1e-3, "{}", nb.mass);
    let piece = g.tree.children(new).to_vec();
    assert_eq!(piece.len(), 1);
    assert!(g.tree.get_as::<CarvableSprite>(piece[0]).is_some());
    assert_eq!(
        g.tree
            .children(body)
            .iter()
            .filter(|c| g.tree.get_as::<CarvableSprite>(**c).is_some())
            .count(),
        1
    );
    // Both keep sliding the same way, then settle on the floor apart.
    assert!(g.tree.get_as::<RigidBody2D>(new).unwrap().linear_velocity.x > 5.0);
    run(&mut g, 240);
    for id in [body, new] {
        let b = g.tree.get_as::<RigidBody2D>(id).unwrap();
        assert!(
            (b.transform.position.y - 190.0).abs() < 1.0,
            "{}",
            b.transform.position.y
        );
    }
    let left = g.tree.global_transform(piece[0]).translation.x;
    let right = g.tree.global_transform(sprite).translation.x;
    // The piece's centre was 40.5 px left of the kept sprite's origin
    // (picture x 19.5 against 60): still about so, both slid right.
    assert!(
        (right - left - 40.5).abs() < 2.0 && left > -40.5,
        "the pieces stay side by side: {left} {right}"
    );
}

/// A twig of single pixels, corner to corner, weighs what its pixels weigh.
#[test]
fn a_twig_one_pixel_thin_has_weight() {
    for (name, slope) in [("diagonal", 1), ("steep", 3), ("flat", 0)] {
        let mut twig = Image::new(45, 45);
        for i in 0..45 {
            let (x, y) = match slope {
                0 => (i, 20),
                s => (i / s, i),
            };
            twig.set_pixel(x, y, Color::WHITE);
        }
        let mut ids = None;
        let mut g = game(|tree, root| {
            let mut body = RigidBody2D::new().at(Vec2::new(100.0, 100.0));
            body.density = 60.0;
            let body = tree.insert(body);
            tree.attach(body, root).unwrap();
            let mut sprite = CarvableSprite::new("a.png");
            sprite.connectivity = ember_core::carve::Connectivity::Eight;
            let paths = sprite.paths_to_load().unwrap();
            sprite.load_images(paths, [Some(twig), None, None, None, None]);
            let sprite = tree.insert(sprite);
            tree.attach(sprite, body).unwrap();
            ids = Some(body);
        });
        run(&mut g, 2);
        let body = |g: &mut Game| {
            g.tree
                .get_as_mut::<RigidBody2D>(ids.unwrap())
                .unwrap()
                .linear_velocity
        };
        let before = body(&mut g);
        (g.tree.get_as_mut::<RigidBody2D>(ids.unwrap()).unwrap())
            .apply_impulse(Vec2::new(100.0, 0.0), None);
        run(&mut g, 1);
        let mass = 100.0 / (body(&mut g).x - before.x);
        let pixels = 45.0 * 60.0 / (24.0 * 24.0);
        assert!(
            (mass - pixels).abs() < 0.01,
            "{name}: {mass} kg of {pixels}"
        );
    }
}
