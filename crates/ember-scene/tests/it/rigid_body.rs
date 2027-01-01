//! Rigid bodies and joints (v0.5 P1, ADR-118), headless: bodies fall in
//! pixels at the project's scale, land on static bodies and tiles, stack,
//! turn, sleep, take pushes, swap their pieces without jumping, and
//! joints hold, limit, and break with a signal.

use crate::common;

use common::Harness;
use ember_scene::{
    Area2D, BodyEntered, CollisionShape2D, HingeJoint2D, JointBroken, KinematicBody2D, Node2D,
    NodeId, NodeTree, PhysicsSettings, RigidBody2D, StaticBody2D, TileMap, TileSet, WeldJoint2D,
};
use glam::Vec2;
use std::sync::{Arc, Mutex};

const DT: f32 = 1.0 / 60.0;

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
}

impl World {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 32.0,
            ..PhysicsSettings::default()
        });
        let root = tree.root().unwrap();
        Self {
            tree,
            h: Harness::new(),
            root,
        }
    }

    fn add(&mut self, parent: NodeId, node: impl ember_scene::Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    /// A floor whose top is at y = `top`.
    fn floor(&mut self, top: f32) -> NodeId {
        let root = self.root;
        let id = self.add(root, StaticBody2D::new().at(Vec2::new(0.0, top + 16.0)));
        self.add(id, CollisionShape2D::rect(Vec2::new(2000.0, 32.0)));
        id
    }

    fn crate_at(&mut self, at: Vec2, size: f32) -> NodeId {
        let root = self.root;
        let id = self.add(root, RigidBody2D::new().at(at));
        self.add(id, CollisionShape2D::rect(Vec2::splat(size)));
        id
    }

    fn steps(&mut self, n: usize) {
        self.tree.flush(&mut self.h.servers());
        for _ in 0..n {
            self.tree.physics_process(&mut self.h.servers(), DT);
        }
    }

    fn rb(&self, id: NodeId) -> &RigidBody2D {
        self.tree.get_as::<RigidBody2D>(id).unwrap()
    }
}

#[test]
fn a_crate_falls_with_gravity_in_pixels() {
    let mut w = World::new();
    let id = w.crate_at(Vec2::ZERO, 32.0);
    w.steps(30);
    // Half a second of free fall: ½·9.81·0.25 m = 1.23 m = 39 px at 32 px/m.
    let y = w.rb(id).transform.position.y;
    assert!((y - 39.2).abs() < 1.5, "{y}");
    assert!(w.rb(id).linear_velocity.y > 140.0);
}

#[test]
fn a_crate_lands_on_a_static_floor_and_falls_asleep() {
    let mut w = World::new();
    w.floor(100.0);
    let id = w.crate_at(Vec2::ZERO, 32.0);
    w.steps(240);
    let b = w.rb(id);
    assert!(
        (b.transform.position.y - 84.0).abs() < 0.5,
        "{}",
        b.transform.position.y
    );
    assert!(b.is_sleeping());
}

#[test]
fn crates_stack_and_a_tile_floor_holds_them() {
    let mut w = World::new();
    let set =
        TileSet::from_ron(r#"(tile_size: (16.0, 16.0), tiles: [(symbol: '#', name: "ground")])"#)
            .unwrap();
    let mut map = TileMap::new(0, 0, Vec2::splat(16.0));
    map.set_rows(&["##########", "##########"]);
    map.set_tile_set(Arc::new(set));
    map.collision_layer = 1;
    let root = w.root;
    let m = w.add(root, map);
    w.tree.get_as_mut::<TileMap>(m).unwrap().transform.position = Vec2::new(-80.0, 100.0);
    let low = w.crate_at(Vec2::new(0.0, 40.0), 32.0);
    let high = w.crate_at(Vec2::new(4.0, 0.0), 32.0);
    w.steps(300);
    assert!((w.rb(low).transform.position.y - 84.0).abs() < 1.0);
    assert!((w.rb(high).transform.position.y - 52.0).abs() < 1.5);
}

#[test]
fn a_box_dropped_on_its_corner_tips_over() {
    let mut w = World::new();
    w.floor(100.0);
    let root = w.root;
    let id = w.add(
        root,
        RigidBody2D::new().at(Vec2::new(0.0, 40.0)).turned(30.0),
    );
    w.add(id, CollisionShape2D::rect(Vec2::splat(32.0)));
    w.steps(240);
    let r = w.rb(id).transform.rotation.to_degrees().rem_euclid(90.0);
    assert!(!(5.0..85.0).contains(&r), "rests flat, not at {r}°");
}

#[test]
fn every_collision_shape_kind_makes_a_body_that_lands() {
    for shape in [
        CollisionShape2D::rect(Vec2::new(40.0, 20.0)),
        CollisionShape2D::circle(10.0),
        CollisionShape2D::capsule(8.0, 40.0),
        CollisionShape2D::polygon(vec![
            Vec2::new(-16.0, 10.0),
            Vec2::new(16.0, 10.0),
            Vec2::new(0.0, -10.0),
        ]),
    ] {
        let mut w = World::new();
        w.floor(100.0);
        let root = w.root;
        let id = w.add(root, RigidBody2D::new().with_material(0.8, 0.0));
        let kind = shape.shape;
        w.add(id, shape);
        w.steps(300);
        let b = w.rb(id);
        assert!(
            b.transform.position.y > 60.0 && b.transform.position.y < 100.0,
            "{kind:?} at {}",
            b.transform.position.y
        );
    }
}

#[test]
fn a_compound_body_of_two_shapes_moves_as_one() {
    let mut w = World::new();
    w.floor(200.0);
    let root = w.root;
    let id = w.add(root, RigidBody2D::new());
    w.add(id, CollisionShape2D::rect(Vec2::new(64.0, 16.0)));
    w.add(
        id,
        CollisionShape2D::rect(Vec2::new(16.0, 48.0)).at(Vec2::new(0.0, 32.0)),
    );
    w.steps(300);
    let b = w.rb(id);
    assert!(b.transform.position.y < 200.0 && b.transform.position.y > 120.0);
}

#[test]
fn an_impulse_from_code_throws_the_body_in_pixel_units() {
    let mut w = World::new();
    let id = w.add(w.root, RigidBody2D::new());
    let _ = w.add(id, CollisionShape2D::rect(Vec2::splat(32.0)));
    w.tree.get_as_mut::<RigidBody2D>(id).unwrap().gravity_scale = 0.0;
    w.steps(1);
    // 1 m² at density 1: 1 kg. An impulse of 100 adds 100 px/s.
    w.tree
        .get_as_mut::<RigidBody2D>(id)
        .unwrap()
        .apply_impulse(Vec2::new(100.0, 0.0), None);
    w.steps(1);
    let vx = w.rb(id).linear_velocity.x;
    assert!((vx - 100.0).abs() < 0.5, "{vx}");
}

#[test]
fn setting_the_place_or_speed_from_code_teleports_or_throws_it() {
    let mut w = World::new();
    let id = w.crate_at(Vec2::ZERO, 32.0);
    w.steps(10);
    {
        let b = w.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        b.transform.position = Vec2::new(500.0, -300.0);
        b.linear_velocity = Vec2::new(64.0, 0.0);
        b.gravity_scale = 0.0;
    }
    w.steps(60);
    let b = w.rb(id);
    assert!(
        (b.transform.position.x - 564.0).abs() < 1.0,
        "{}",
        b.transform.position.x
    );
    assert!((b.transform.position.y + 300.0).abs() < 1.0);
}

#[test]
fn set_pieces_swaps_the_shape_without_a_jump() {
    let mut w = World::new();
    w.floor(100.0);
    let root = w.root;
    let id = w.add(root, RigidBody2D::new().at(Vec2::new(0.0, 68.0)));
    let square = |x0: f32, x1: f32| {
        vec![
            Vec2::new(x0, -32.0),
            Vec2::new(x1, -32.0),
            Vec2::new(x1, 32.0),
            Vec2::new(x0, 32.0),
        ]
    };
    w.tree
        .get_as_mut::<RigidBody2D>(id)
        .unwrap()
        .set_pieces(vec![square(-32.0, 0.0), square(0.0, 32.0)]);
    w.steps(120);
    let before = w.rb(id).transform.position;
    // Carve the right half's top corner away.
    w.tree
        .get_as_mut::<RigidBody2D>(id)
        .unwrap()
        .set_pieces(vec![
            square(-32.0, 0.0),
            vec![
                Vec2::new(0.0, -32.0),
                Vec2::new(16.0, -32.0),
                Vec2::new(32.0, -16.0),
                Vec2::new(32.0, 32.0),
                Vec2::new(0.0, 32.0),
            ],
        ]);
    let mut top: f32 = 0.0;
    for _ in 0..30 {
        w.steps(1);
        top = top.max(w.rb(id).linear_velocity.length());
    }
    assert!(top < 2.0, "moved at {top} px/s");
    assert!((w.rb(id).transform.position - before).length() < 1.0);
}

#[test]
fn a_seesaw_tips_towards_the_heavier_side() {
    let mut w = World::new();
    let root = w.root;
    let plank = w.add(root, RigidBody2D::new().named("Plank"));
    w.add(plank, CollisionShape2D::rect(Vec2::new(256.0, 8.0)));
    let pivot = w.add(
        root,
        HingeJoint2D::new()
            .between("", "../Plank")
            .with_limits(-20.0, 20.0),
    );
    let heavy = w.add(
        root,
        RigidBody2D::new()
            .at(Vec2::new(100.0, -40.0))
            .with_density(10.0),
    );
    w.add(heavy, CollisionShape2D::rect(Vec2::splat(24.0)));
    w.steps(240);
    let angle = w.tree.get_as::<HingeJoint2D>(pivot).unwrap().angle();
    assert!(
        (angle - 20.0).abs() < 1.0,
        "clockwise to its limit: {angle}"
    );
    assert!((w.rb(plank).transform.position).length() < 0.5, "pinned");
}

#[test]
fn a_felled_tree_breaks_its_hinge_when_the_notch_closes() {
    // The study's model (8.3) at 24 px/m: a 15 m pine on a hinge that bends
    // (a brake of 1.2 kN·m) until the 70° notch closes, then breaks.
    let mut w = World::new();
    w.tree.set_physics_settings(PhysicsSettings {
        pixels_per_metre: 24.0,
        ..PhysicsSettings::default()
    });
    let root = w.root;
    let stump = w.add(
        root,
        StaticBody2D::new().named("Stump").at(Vec2::new(0.0, -6.0)),
    );
    w.add(stump, CollisionShape2D::rect(Vec2::new(7.2, 12.0)));
    let tree_node = w.add(
        root,
        RigidBody2D::new()
            .named("Trunk")
            .at(Vec2::new(0.0, -12.0 - 180.0))
            .with_density(800.0 * std::f32::consts::PI * 0.3 / 4.0),
    );
    w.add(tree_node, CollisionShape2D::rect(Vec2::new(7.2, 360.0)));
    let hinge = w.add(
        root,
        HingeJoint2D::new()
            .at(Vec2::new(0.0, -12.0))
            .between("../Stump", "../Trunk")
            .with_limits(0.0, 70.0)
            .with_motor(0.0, 1200.0)
            .breaking_at(35_000.0, 4000.0),
    );
    let broke = Arc::new(Mutex::new(Vec::new()));
    let seen = broke.clone();
    w.tree.connect::<JointBroken>(root, move |ctx, s| {
        let angle = ctx.tree().get_as::<HingeJoint2D>(s.joint).unwrap().angle();
        seen.lock().unwrap().push((s.joint, angle));
    });
    // A wedge's push to start it leaning.
    w.steps(1);
    w.tree
        .get_as_mut::<RigidBody2D>(tree_node)
        .unwrap()
        .apply_torque_impulse(4.0e6);
    w.steps(600);
    let broke = broke.lock().unwrap().clone();
    assert_eq!(broke.len(), 1, "{broke:?}");
    assert_eq!(broke[0].0, hinge);
    assert!((broke[0].1 - 70.0).abs() < 3.0, "broke at {}°", broke[0].1);
    assert!(w.tree.get_as::<HingeJoint2D>(hinge).unwrap().is_broken());
}

#[test]
fn a_hinge_motor_and_limits_change_in_place() {
    // A plank pinned at its middle, turned by a motor at 90°/s. A new
    // speed or new limits from code keep the angle (the joint is not
    // made again, which would count it from 0 again, v0.5 P1).
    let mut w = World::new();
    let root = w.root;
    let plank = w.add(root, RigidBody2D::new().named("Plank"));
    w.add(plank, CollisionShape2D::rect(Vec2::new(128.0, 8.0)));
    let hinge = w.add(
        root,
        HingeJoint2D::new()
            .between("", "../Plank")
            .with_motor(90.0, 50.0),
    );
    let angle = |w: &World| w.tree.get_as::<HingeJoint2D>(hinge).unwrap().angle();
    w.steps(30);
    let turned = angle(&w);
    assert!(
        (turned - 45.0).abs() < 3.0,
        "half a second at 90°/s: {turned}"
    );
    w.tree
        .get_as_mut::<HingeJoint2D>(hinge)
        .unwrap()
        .motor_speed = -90.0;
    w.steps(1);
    let after = angle(&w);
    assert!(
        (after - turned).abs() < 3.0,
        "kept its angle: {turned} then {after}"
    );
    w.steps(20);
    assert!(angle(&w) < after - 20.0, "and turns back: {}", angle(&w));
    // Limits that take effect from the same zero.
    let now = angle(&w);
    {
        let h = w.tree.get_as_mut::<HingeJoint2D>(hinge).unwrap();
        h.limit_enabled = true;
        h.lower_angle = now - 5.0;
        h.upper_angle = now + 30.0;
    }
    w.steps(60);
    let stopped = angle(&w);
    assert!(
        (stopped - (now - 5.0)).abs() < 2.0,
        "stopped at its new lower limit {}: {stopped}",
        now - 5.0
    );
}

#[test]
fn a_weld_holds_until_it_is_pulled_too_hard() {
    let mut w = World::new();
    let root = w.root;
    let wall = w.add(root, StaticBody2D::new().named("Wall"));
    w.add(wall, CollisionShape2D::rect(Vec2::new(8.0, 64.0)));
    let beam = w.add(
        root,
        RigidBody2D::new().named("Beam").at(Vec2::new(36.0, 0.0)),
    );
    w.add(beam, CollisionShape2D::rect(Vec2::new(64.0, 8.0)));
    let weld = w.add(
        root,
        WeldJoint2D::new()
            .at(Vec2::new(4.0, 0.0))
            .between("../Wall", "../Beam")
            .breaking_at(0.0, 50.0),
    );
    w.steps(60);
    assert!(!w.tree.get_as::<WeldJoint2D>(weld).unwrap().is_broken());
    assert!(w.rb(beam).transform.position.y.abs() < 1.0, "held");
    // A heavy load on its end.
    w.tree.get_as_mut::<RigidBody2D>(beam).unwrap().density = 200.0;
    w.steps(60);
    assert!(w.tree.get_as::<WeldJoint2D>(weld).unwrap().is_broken());
    assert!(w.rb(beam).transform.position.y > 20.0, "fell once broken");
}

#[test]
fn a_rigid_body_says_what_it_touches_and_areas_see_it() {
    let mut w = World::new();
    let floor = w.floor(100.0);
    let root = w.root;
    let area = w.add(root, Area2D::new().at(Vec2::new(0.0, 84.0)));
    w.add(area, CollisionShape2D::rect(Vec2::splat(8.0)));
    let id = w.crate_at(Vec2::ZERO, 32.0);
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    w.tree
        .connect::<BodyEntered>(root, move |_, s| l.lock().unwrap().push(*s));
    w.steps(120);
    let log = log.lock().unwrap().clone();
    assert!(log.contains(&BodyEntered {
        area: id,
        body: floor
    }));
    assert!(log.contains(&BodyEntered { area, body: id }));
    assert_eq!(log.iter().filter(|e| e.area == id).count(), 1);
}

#[test]
fn a_kinematic_body_still_slides_and_rigid_ones_rest_on_it() {
    let mut w = World::new();
    let root = w.root;
    let lift = w.add(root, KinematicBody2D::new().at(Vec2::new(0.0, 100.0)));
    w.add(lift, CollisionShape2D::rect(Vec2::new(200.0, 16.0)));
    let id = w.crate_at(Vec2::new(0.0, 0.0), 32.0);
    w.steps(180);
    assert!(
        (w.rb(id).transform.position.y - 76.0).abs() < 1.0,
        "{}",
        w.rb(id).transform.position.y
    );
}

#[test]
fn the_same_scene_gives_the_same_result() {
    let run = || {
        let mut w = World::new();
        w.floor(200.0);
        let ids: Vec<NodeId> = (0..20)
            .map(|i| w.crate_at(Vec2::new((i % 5) as f32 * 20.0, -(i as f32) * 40.0), 24.0))
            .collect();
        w.steps(240);
        ids.iter()
            .map(|id| {
                let b = w.rb(*id);
                (
                    b.transform.position.x.to_bits(),
                    b.transform.position.y.to_bits(),
                    b.transform.rotation.to_bits(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_freed_body_leaves_the_world() {
    let mut w = World::new();
    w.floor(100.0);
    let a = w.crate_at(Vec2::new(0.0, 0.0), 32.0);
    let b = w.crate_at(Vec2::new(0.0, -40.0), 32.0);
    w.steps(10);
    w.tree.remove(a);
    w.steps(240);
    assert!((w.rb(b).transform.position.y - 84.0).abs() < 1.0);
}

/// v0.5 W1 (ADR-125): a body with `wind_drag` is pushed by a
/// `WindZone2D`'s wind (newtons per metre a second); one without it
/// (the default) is not.
#[test]
fn a_body_with_wind_drag_feels_the_wind() {
    let mut w = World::new();
    w.tree.set_physics_settings(PhysicsSettings {
        pixels_per_metre: 32.0,
        gravity: 0.0,
        ..PhysicsSettings::default()
    });
    let root = w.root;
    // 64 px/s is 2 m/s at 32 px/m.
    let mut zone = ember_scene::WindZone2D::new().blowing(Vec2::X, 64.0);
    zone.gust_strength = 0.0;
    zone.turbulence = 0.0;
    w.add(root, zone);
    let still = w.crate_at(Vec2::new(0.0, -200.0), 32.0);
    let blown = w.crate_at(Vec2::new(0.0, 200.0), 32.0);
    w.tree.get_as_mut::<RigidBody2D>(blown).unwrap().wind_drag = 1.0;
    w.tree.flush(&mut w.h.servers());
    w.tree.process(&mut w.h.servers(), DT);
    w.steps(30);
    assert_eq!(w.rb(still).transform.position.x, 0.0);
    // A 1 m square of density 1 weighs 1 kg: 2 N gives 2 m/s², so half a
    // second goes ½·2·0.25 m = 0.25 m = 8 px, at 1 m/s = 32 px/s.
    let x = w.rb(blown).transform.position.x;
    assert!((x - 8.0).abs() < 1.0, "{x}");
    let vx = w.rb(blown).linear_velocity.x;
    assert!((vx - 32.0).abs() < 2.0, "{vx}");
}

#[test]
fn a_body_that_left_another_can_be_put_to_sleep() {
    let mut w = World::new();
    w.floor(100.0);
    let left = w.crate_at(Vec2::new(0.0, 84.0), 32.0);
    let right = w.crate_at(Vec2::new(31.8, 84.0), 32.0);
    w.steps(5);
    // They touched, and now they part.
    w.tree
        .get_as_mut::<RigidBody2D>(right)
        .unwrap()
        .linear_velocity = Vec2::new(200.0, 0.0);
    w.steps(5);
    for _ in 0..30 {
        let body = w.tree.get_as_mut::<RigidBody2D>(left).unwrap();
        body.linear_velocity = Vec2::ZERO;
        body.angular_velocity = 0.0;
        body.sleeping = true;
        w.steps(1);
        assert!(w.rb(left).is_sleeping());
    }
    w.tree.get_as_mut::<RigidBody2D>(left).unwrap().sleeping = false;
    w.steps(1);
    assert!(!w.rb(left).is_sleeping());
}

/// A force pushed in a step of no time (a hit-stop) does nothing; it is
/// not kept for the step after.
#[test]
fn a_hit_stop_piles_up_no_force() {
    let play = |stop: usize| {
        let mut w = World::new();
        w.floor(200.0);
        let id = w.crate_at(Vec2::new(0.0, 100.0), 32.0);
        w.steps(120);
        for _ in 0..stop {
            let body = w.tree.get_as_mut::<RigidBody2D>(id).unwrap();
            body.apply_force(Vec2::new(9e5, 0.0), None);
            w.tree.physics_process(&mut w.h.servers(), 0.0);
        }
        w.steps(1);
        (w.rb(id).transform.position, w.rb(id).linear_velocity)
    };
    let (at, speed) = play(6);
    let (was, before) = play(0);
    assert!(at.distance(was) < 0.05, "{at}, not {was}");
    assert!(speed.distance(before) < 2.0, "{speed}, not {before}");
}
