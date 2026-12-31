//! In a cave and at the foot of a wall. The ground of a `Matter2D` is many
//! pieces, and a piece that is over a body, or beside it under a roof, is not
//! one that the body is buried in: nothing goes up through it (ADR-153).

use crate::common;

use common::Harness;
use ember_matter::stuff;
use ember_scene::{
    CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext, NodeId, NodeTree,
    PhysicsSettings, RigidBody2D,
};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;
const W: i32 = 384;
/// Rows on, over and under the border of two boxes of ground.
const ROWS: [i32; 6] = [96, 100, 112, 124, 128, 131];

/// Pushes a body each step: a walker walks, with gravity.
#[derive(ember_macros::Node, Default)]
#[class_name = "Pusher"]
struct Pusher {
    name: String,
    body: Option<NodeId>,
    speed: Vec2,
}

impl Node for Pusher {
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let Some(id) = self.body else { return };
        let speed = self.speed;
        let tree = ctx.tree();
        if let Some(b) = tree.get_as_mut::<RigidBody2D>(id) {
            let v = &mut b.linear_velocity;
            v.x = if speed.x != 0.0 { speed.x } else { v.x };
            v.y = if speed.y != 0.0 { speed.y } else { v.y };
        }
        if let Some(b) = tree.get_as_mut::<KinematicBody2D>(id) {
            let fall = b.velocity.y + 600.0 * dt;
            b.velocity = Vec2::new(speed.x, if speed.y != 0.0 { speed.y } else { fall });
            ctx.move_and_slide(id);
        }
    }
}

struct Room {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    /// Its left, top, right and bottom.
    sides: [f32; 4],
}

impl Room {
    /// Of 160 pixels from row `y` to row `end`, in ground from row 40 down.
    fn new(y: i32, end: i32) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 24.0,
            ..PhysicsSettings::default()
        });
        let root = tree.root().unwrap();
        let mut node = Matter2D::new();
        node.size = Vec2::new(W as f32, 256.0);
        node.collision_mask = 0;
        let world = node.world();
        world.fill_rect(1, 40, W - 2, 215, stuff("stone").unwrap());
        world.fill_rect(100, y, 160, end - y, stuff("air").unwrap());
        let id = tree.insert(node);
        tree.attach(id, root).unwrap();
        Self {
            tree,
            h: Harness::new(),
            root,
            sides: [100.0, y as f32, 260.0, end as f32],
        }
    }

    /// How far out of the room a body gets that is pushed for `n` steps: its
    /// box of half `half`.
    fn push(
        &mut self,
        body: impl Node,
        shape: CollisionShape2D,
        half: Vec2,
        speed: Vec2,
        n: usize,
    ) -> f32 {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, id).unwrap();
        let pusher = Pusher {
            body: Some(id),
            speed,
            ..Pusher::default()
        };
        let pusher = self.tree.insert(pusher);
        self.tree.attach(pusher, self.root).unwrap();
        let [l, t, r, b] = self.sides;
        let mut worst = f32::MIN;
        for _ in 0..n {
            self.tree.process(&mut self.h.servers(), DT);
            self.tree.physics_process(&mut self.h.servers(), DT);
            let at = self.tree.global_transform(id).translation;
            let (from, to) = (at - half, at + half);
            let out = [l - from.x, t - from.y, to.x - r, to.y - b];
            worst = out.into_iter().fold(worst, f32::max);
        }
        worst
    }
}

/// What is not a walker, and half its smallest side.
fn shapes() -> [(CollisionShape2D, f32); 3] {
    [
        (CollisionShape2D::rect(Vec2::new(24.0, 12.0)), 6.0),
        (CollisionShape2D::circle(6.0), 6.0),
        (CollisionShape2D::capsule(5.0, 20.0), 5.0),
    ]
}

#[test]
fn what_is_pushed_against_a_roof_stays_under_it() {
    for y in ROWS {
        for (shape, half) in shapes() {
            // Straight, and leaning: that was what went through.
            for turn in [0.0, 0.02, 0.1, 0.4] {
                let at = Vec2::new(170.0, y as f32 + 16.0);
                let mut body = RigidBody2D::new().at(at).with_density(600.0);
                body.transform.rotation = turn;
                let up = Vec2::new(0.0, -60.0);
                let out =
                    Room::new(y, y + 40).push(body, shape.clone(), Vec2::splat(half), up, 120);
                assert!(out < 1.5, "roof at {y}, {shape:?}, {turn}: {out} px out");
            }
        }
    }
}

#[test]
fn what_is_pushed_against_the_wall_of_a_cave_stays_in_it() {
    for y in ROWS {
        for (shape, half) in shapes() {
            for speed in [-60.0, 60.0, 150.0] {
                let at = Vec2::new(180.0, y as f32 + 29.8);
                let body = RigidBody2D::new().at(at).with_density(600.0);
                let along = Vec2::new(speed, 0.0);
                let out =
                    Room::new(y, y + 40).push(body, shape.clone(), Vec2::splat(half), along, 180);
                assert!(out < 1.5, "roof at {y}, {shape:?} at {speed}: {out} px out");
            }
        }
    }
}

/// A walker in a room, at each of these speeds.
fn walks(y: i32, end: i32, speeds: &[(f32, f32)]) {
    let half = Vec2::new(4.0, 12.0);
    let shapes = [
        CollisionShape2D::capsule(4.0, 24.0),
        CollisionShape2D::rect(half * 2.0),
    ];
    for shape in shapes {
        for &(x, up) in speeds {
            let body = KinematicBody2D::new().at(Vec2::new(180.0, end as f32 - 13.0));
            let out = Room::new(y, end).push(body, shape.clone(), half, Vec2::new(x, up), 240);
            assert!(
                out < 1.5,
                "rows {y} to {end}, {shape:?} at {x}, {up}: {out} px out"
            );
        }
    }
}

#[test]
fn a_walker_stays_in_a_cave() {
    for y in ROWS {
        let speeds = [
            (60.0, 0.0),
            (-60.0, 0.0),
            (0.0, -80.0),
            (60.0, -80.0),
            (-150.0, -200.0),
        ];
        walks(y, y + 40, &speeds);
    }
}

/// The foot of a high wall is at every height of a box of ground.
#[test]
fn a_walker_does_not_climb_a_wall() {
    for foot in (120..160).step_by(3) {
        walks(36, foot, &[(60.0, 0.0), (-60.0, 0.0), (150.0, 0.0)]);
    }
}
