//! Loose grains (ADR-154), headless: they rest on what the scene has,
//! turn a wheel, carry a crate, and are drawn in one batch.

use crate::common;

use common::Harness;
use ember_core::math::Rect;
use ember_scene::{
    CollisionShape2D, Grains2D, HingeJoint2D, KinematicBody2D, Node2D, NodeId, NodeTree,
    RigidBody2D, StaticBody2D,
};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    sand: NodeId,
}

impl World {
    /// A box of 400 × 300 at (100, 0) for grains 4 wide, on a floor whose
    /// top is at y = 280 between two walls.
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let mut grains = Grains2D::new();
        grains.transform.position = Vec2::new(100.0, 0.0);
        grains.size = Vec2::new(400.0, 300.0);
        grains.grain_size = 4.0;
        let sand = tree.insert(grains);
        tree.attach(sand, root).unwrap();
        let mut w = Self {
            tree,
            h: Harness::new(),
            root,
            sand,
        };
        for (at, size) in [
            ((300.0, 300.0), (500.0, 40.0)),
            ((90.0, 150.0), (40.0, 400.0)),
            ((510.0, 150.0), (40.0, 400.0)),
        ] {
            let id = w.add(root, StaticBody2D::new().at(at.into()));
            w.add(id, CollisionShape2D::rect(size.into()));
        }
        w
    }

    fn add(&mut self, parent: NodeId, node: impl ember_scene::Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    fn sand(&mut self) -> &mut Grains2D {
        self.tree.get_as_mut::<Grains2D>(self.sand).unwrap()
    }

    fn steps(&mut self, n: usize) {
        self.tree.flush(&mut self.h.servers());
        for _ in 0..n {
            self.tree.physics_process(&mut self.h.servers(), DT);
        }
    }
}

#[test]
fn grains_rest_on_a_static_body_with_no_rigid_one_about() {
    let mut w = World::new();
    let n = w.sand().fill(Rect::new(100.0, 100.0, 100.0, 100.0), None);
    assert!(n > 500, "{n}");
    w.steps(300);
    assert_eq!(w.sand().count(), n);
    for p in w.sand().places().collect::<Vec<_>>() {
        assert!(p.y < 280.0 && p.x > 9.0 && p.x < 391.0, "{p}");
    }
}

#[test]
fn a_crate_rides_on_sand_and_a_heavy_one_sinks() {
    let depth = |density: f32| {
        let mut w = World::new();
        w.sand().fill(Rect::new(0.0, 180.0, 400.0, 100.0), None);
        let mut body = RigidBody2D::new().at(Vec2::new(300.0, 150.0));
        body.density = density;
        let id = w.add(w.root, body);
        w.add(id, CollisionShape2D::rect(Vec2::splat(32.0)));
        w.steps(240);
        w.tree.global_transform(id).translation.y
    };
    let (light, heavy) = (depth(0.5), depth(12.0));
    assert!(light < 200.0, "a light crate sank to {light}");
    assert!(heavy > light + 15.0, "heavy {heavy}, light {light}");
}

#[test]
fn a_stream_turns_a_wheel() {
    let mut w = World::new();
    let at = Vec2::new(300.0, 160.0);
    let mut wheel = RigidBody2D::new().named("Wheel").at(at);
    wheel.density = 0.5;
    let wheel = w.add(w.root, wheel);
    w.add(wheel, CollisionShape2D::rect(Vec2::new(120.0, 8.0)));
    w.add(wheel, CollisionShape2D::rect(Vec2::new(8.0, 120.0)));
    let mut axle = HingeJoint2D::new();
    axle.transform.position = at;
    axle.node_b = "../Wheel".into();
    w.add(w.root, axle);
    let mut turned = 0.0;
    for _ in 0..120 {
        w.sand()
            .pour(Vec2::new(240.0, 10.0), 8.0, 6, Vec2::new(0.0, 200.0), None);
        w.steps(1);
        turned += (w.tree.get_as::<RigidBody2D>(wheel).unwrap()).angular_velocity * DT;
    }
    // The sand falls right of the axle: clockwise.
    assert!(turned > 45.0, "{turned} degrees");
}

#[test]
fn a_body_of_another_layer_is_not_there_and_a_moving_one_pushes() {
    let left_of = |layer: u32| {
        let mut w = World::new();
        w.sand().fill(Rect::new(150.0, 240.0, 60.0, 40.0), None);
        let mut pusher = KinematicBody2D::new();
        pusher.transform.position = Vec2::new(200.0, 200.0);
        pusher.collision_layer = layer;
        let pusher = w.add(w.root, pusher);
        w.add(pusher, CollisionShape2D::rect(Vec2::new(20.0, 180.0)));
        w.steps(1);
        for _ in 0..90 {
            let node = w.tree.get_as_mut::<KinematicBody2D>(pusher).unwrap();
            node.transform.position.x += 2.0;
            w.steps(1);
        }
        let all = w.sand().count();
        // Behind where the pusher now stands (x = 380, 280 in the box).
        (w.sand().count_in(Rect::new(0.0, 0.0, 278.0, 300.0)), all)
    };
    let (behind, all) = left_of(1);
    assert!(behind * 5 < all, "{behind} of {all} were left behind");
    let (behind, all) = left_of(2);
    assert_eq!(behind, all);
}
