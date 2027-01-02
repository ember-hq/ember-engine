//! What agents on a map cost: run by hand,
//! `cargo test -p ember-scene --release --test it nav_speed -- --ignored --nocapture`.

use crate::common::Harness;
use ember_core::rng::Rng;
use ember_scene::{
    CollisionShape2D, KinematicBody2D, NavAgent2D, NavMap2D, Node, Node2D, NodeId, NodeTree,
    StaticBody2D,
};
use glam::Vec2;
use std::time::Instant;

const DT: f32 = 1.0 / 60.0;

fn add(tree: &mut NodeTree, parent: NodeId, node: impl Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

/// A hundred agents cross a map of `cells` squared past each other, round
/// walls that change twice a second.
fn cross(cells: f32, bodies: bool) {
    let side = cells * 16.0;
    let mut tree = NodeTree::with_root(Node2D::default());
    let mut h = Harness::new();
    let root = tree.root().unwrap();
    let mut map = NavMap2D::new();
    map.size = Vec2::splat(side);
    let map = add(&mut tree, root, map);
    let mut rng = Rng::new(3);
    let mut walls = Vec::new();
    for _ in 0..200 {
        let inner = |rng: &mut Rng| rng.next_f32_range(0.1, 0.9) * side;
        let at = Vec2::new(inner(&mut rng), inner(&mut rng));
        let wall = add(&mut tree, root, StaticBody2D::new().at(at));
        let size = Vec2::new(
            rng.next_f32_range(16.0, side / 12.0),
            rng.next_f32_range(16.0, 64.0),
        );
        add(&mut tree, wall, CollisionShape2D::rect(size));
        walls.push((wall, at, size));
    }
    let mut agents = Vec::new();
    for i in 0..100 {
        let along = (i / 2) as f32 / 50.0 * side * 0.96 + 20.0;
        let (near, far) = (20.0, side - 20.0);
        let (from, to) = match i % 4 {
            0 => (Vec2::new(near, along), Vec2::new(far, side - along)),
            1 => (Vec2::new(far, along), Vec2::new(near, side - along)),
            2 => (Vec2::new(along, near), Vec2::new(side - along, far)),
            _ => (Vec2::new(along, far), Vec2::new(side - along, near)),
        };
        let walker = if bodies {
            let mut body = KinematicBody2D::new().at(from);
            body.collision_layer = 2;
            let body = add(&mut tree, root, body);
            add(&mut tree, body, CollisionShape2D::circle(8.0));
            body
        } else {
            add(&mut tree, root, Node2D::default().at(from))
        };
        let mut agent = NavAgent2D::new();
        agent.speed = side / 12.0;
        agent.go_to(to);
        agents.push(add(&mut tree, walker, agent));
    }
    let mut times = Vec::new();
    for step in 0..1800 {
        if step % 30 == 29 {
            // A wall moves, and the map is told where.
            let (wall, at, size) = walls[step / 30];
            let to = at + Vec2::new(0.0, 60.0);
            tree.get_as_mut::<StaticBody2D>(wall)
                .unwrap()
                .transform
                .position = to;
            let map = tree.get_as_mut::<NavMap2D>(map).unwrap();
            map.refresh_at(at, size);
            map.refresh_at(to, size);
        }
        let start = Instant::now();
        tree.physics_process(&mut h.servers(), DT);
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let walking = |id: &&NodeId| tree.get_as::<NavAgent2D>(**id).unwrap().is_walking();
    println!(
        "{} of 100 still on their way",
        agents.iter().filter(walking).count()
    );
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    println!(
        "{cells} cells squared, bodies {bodies}: mean {mean:.3} ms a step, 99 of 100 under {:.3} ms, the worst {:.3} ms",
        times[times.len() * 99 / 100],
        times[times.len() - 1],
    );
}

#[test]
#[ignore = "a measurement: run it by hand in a release build"]
fn a_hundred_agents() {
    for cells in [128.0, 512.0] {
        for bodies in [false, true] {
            cross(cells, bodies);
        }
    }
}

/// All of a step of a tree without a map or an agent: more than what it
/// pays for the question whether there is one.
#[test]
#[ignore = "a measurement: run it by hand in a release build"]
fn a_game_without_them() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let mut h = Harness::new();
    tree.physics_process(&mut h.servers(), DT);
    let start = Instant::now();
    for _ in 0..100_000 {
        tree.physics_process(&mut h.servers(), DT);
    }
    let each = start.elapsed().as_secs_f64() * 1e9 / 1e5;
    println!("a whole step of an empty game: {each:.0} ns");
}
