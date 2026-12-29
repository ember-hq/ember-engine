//! What bodies on matter cost, on a 780 x 360 yard: run by hand,
//! `cargo test -p ember-scene --release --test matter_speed -- --ignored --nocapture`.

mod common;
#[path = "../../ember-matter/tests/yards/mod.rs"]
#[allow(dead_code)]
mod yards;

use common::Harness;
use ember_scene::{
    CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext, NodeId, NodeTree,
    RigidBody2D,
};
use glam::Vec2;
use std::time::Instant;
use yards::*;

const DT: f32 = 1.0 / 60.0;

/// Walks a body to and fro.
#[derive(ember_macros::Node, Default)]
#[class_name = "Driver"]
struct Driver {
    name: String,
    body: Option<NodeId>,
    steps: u32,
}

impl Node for Driver {
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let Some(id) = self.body else { return };
        self.steps += 1;
        let way = if self.steps % 480 < 240 { 1.0 } else { -1.0 };
        if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(id) {
            b.velocity = Vec2::new(45.0 * way, b.velocity.y + 520.0 * dt);
        }
        ctx.move_and_slide(id);
    }
}

/// Milliseconds a step: the mean, and the slowest in 100.
fn measure(scene: Scene, walker: bool, crates: usize) -> (f64, f64) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let mut node = Matter2D::new();
    node.size = Vec2::new(780.0, 360.0);
    let world = node.world();
    *world = build(scene, 780, 360);
    world.set_heat_every(4);
    world.set_water_speed(4.0);
    world.set_fire_speed(3.0);
    let (sun, flakes, wind) = (world.sky, world.flakes, world.wind);
    node.temperature = world.ambient;
    node.sun = sun;
    node.snowfall = flakes as f32 * 80.0 / 780.0;
    node.wind = wind as f32 / 256.0;
    let matter = tree.insert(node);
    tree.attach(matter, root).unwrap();
    let mut driver = Driver::default();
    if walker {
        let id = tree.insert(KinematicBody2D::new().at(Vec2::new(400.0, 240.0)));
        tree.attach(id, root).unwrap();
        let shape = tree.insert(CollisionShape2D::capsule(4.0, 24.0));
        tree.attach(shape, id).unwrap();
        driver.body = Some(id);
    }
    for i in 0..crates {
        let at = Vec2::new(300.0 + 40.0 * i as f32, 230.0);
        let id = tree.insert(RigidBody2D::new().at(at));
        tree.attach(id, root).unwrap();
        let shape = tree.insert(CollisionShape2D::rect(Vec2::splat(12.0)));
        tree.attach(shape, id).unwrap();
    }
    let driver = tree.insert(driver);
    tree.attach(driver, root).unwrap();
    let mut h = Harness::new();
    tree.flush(&mut h.servers());
    let mut step = |tree: &mut NodeTree| tree.physics_process(&mut h.servers(), DT);
    for _ in 0..120 {
        step(&mut tree);
    }
    let mut times: Vec<f64> = (0..900)
        .map(|_| {
            let t = Instant::now();
            step(&mut tree);
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times.iter().sum::<f64>() / 900.0, times[891])
}

#[test]
#[ignore = "a measure, not a check"]
fn what_a_walker_costs() {
    for (scene, name) in SCENES {
        // Turn about, three times, and the quietest of each: the machine
        // does other things too.
        let mut best = [(f64::MAX, f64::MAX); 3];
        for _ in 0..3 {
            for (b, (walker, crates)) in best.iter_mut().zip([(false, 0), (true, 0), (true, 8)]) {
                let (mean, slow) = measure(scene, walker, crates);
                *b = (b.0.min(mean), b.1.min(slow));
            }
        }
        let [none, one, more] = best;
        println!(
            "{name:22} no body {:.3} ms ({:.2}), a walker {:.3} ({:.2}), and 8 crates {:.3} ({:.2})",
            none.0, none.1, one.0, one.1, more.0, more.1
        );
    }
}
