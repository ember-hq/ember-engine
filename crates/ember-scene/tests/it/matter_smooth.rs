//! What slides over flat matter slides as over one plain floor: the ground of
//! a `Matter2D` is many pieces, and nothing catches where two of them meet
//! (ADR-153).

use crate::common;

use common::Harness;
use ember_matter::stuff;
use ember_scene::{
    CollisionShape2D, Matter2D, Node, Node2D, NodeId, NodeTree, PhysicsSettings, RigidBody2D,
    StaticBody2D,
};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;
const W: i32 = 640;
/// The row of the ground's top at the left end.
const TOP: i32 = 128;

/// A floor of matter, or of one plain body of the same friction.
struct Floor {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    matter: Option<NodeId>,
}

impl Floor {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 24.0,
            ..PhysicsSettings::default()
        });
        let root = tree.root().unwrap();
        Self {
            tree,
            h: Harness::new(),
            root,
            matter: None,
        }
    }

    /// `name` with its top `rise` pixels higher for each one to the right.
    fn matter(name: &str, rise: f32, mask: u32) -> Self {
        let mut floor = Self::new();
        let mut node = Matter2D::new();
        node.size = Vec2::new(W as f32, 192.0);
        node.collision_mask = mask;
        let world = node.world();
        for x in 1..W - 1 {
            let top = top(rise, x as f32 + 0.5).round() as i32;
            world.fill_rect(x, top, 1, 40, stuff(name).unwrap());
            world.fill_rect(x, top + 40, 1, 192, stuff("stone").unwrap());
        }
        let id = floor.tree.insert(node);
        floor.tree.attach(id, floor.root).unwrap();
        floor.matter = Some(id);
        floor
    }

    fn plain(rise: f32) -> Self {
        let mut floor = Self::new();
        // Its friction is 0.6, as that of matter.
        let body = StaticBody2D::new();
        let points = [(0, 0.0), (W, 0.0), (W, 64.0), (0, 64.0)];
        let points = points.map(|(x, y)| Vec2::new(x as f32, top(rise, x as f32) + y));
        floor.add(body, CollisionShape2D::polygon(points.to_vec()));
        floor
    }

    fn add(&mut self, body: impl Node, shape: CollisionShape2D) -> NodeId {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, id).unwrap();
        id
    }

    fn step(&mut self) {
        self.tree.process(&mut self.h.servers(), DT);
        self.tree.physics_process(&mut self.h.servers(), DT);
    }
}

fn top(rise: f32, x: f32) -> f32 {
    TOP as f32 - rise * x
}

#[derive(Clone, Copy, Debug)]
struct Slide {
    size: Vec2,
    round: bool,
    friction: f32,
    speed: f32,
    rise: f32,
    /// Every how many steps the ground under it is made again; 0: never.
    rebuilt: usize,
}

/// Where it is, over the floor, and how it lies.
type Path = Vec<(f32, f32, f32)>;

/// Pushed to `speed` every half second until it has gone `far` pixels.
fn slide(floor: &mut Floor, s: Slide, far: f32) -> Path {
    let turn = -s.rise.atan();
    let x = 24.0 + s.size.x / 2.0;
    let y = top(s.rise, x) - (s.size.y / 2.0 + 0.1) / turn.cos();
    let mut body = RigidBody2D::new()
        .at(Vec2::new(x, y))
        .with_density(600.0)
        .with_material(s.friction, 0.0);
    body.transform.rotation = turn;
    let shape = if s.round {
        CollisionShape2D::circle(s.size.y / 2.0)
    } else {
        CollisionShape2D::rect(s.size)
    };
    let id = floor.add(body, shape);
    for _ in 0..20 {
        floor.step();
    }
    let along = Vec2::from_angle(turn);
    let mut path = Path::new();
    for n in 0..8000 {
        if n % 30 == 0 {
            let body = floor.tree.get_as_mut::<RigidBody2D>(id).unwrap();
            body.linear_velocity = along * s.speed;
        }
        let at = floor.tree.global_transform(id).translation;
        if let Some(matter) = floor.matter.filter(|_| s.rebuilt > 0 && n % s.rebuilt == 0) {
            // A pit well under it, dug and filled again.
            let world = floor.tree.get_as_mut::<Matter2D>(matter).unwrap().world();
            let name = ["stone", "air"][n / s.rebuilt % 2];
            let (x, y) = (at.x as i32, top(s.rise, at.x) as i32);
            world.fill_rect(x - 6, y + 12, 12, 6, stuff(name).unwrap());
        }
        floor.step();
        let at = floor.tree.global_transform(id).translation;
        let body = floor.tree.get_as::<RigidBody2D>(id).unwrap();
        let over = (top(s.rise, at.x) - at.y) * turn.cos() - s.size.y / 2.0;
        let lean = (body.transform.rotation - turn).to_degrees();
        path.push((at.x, over, lean));
        if at.x - x > far {
            break;
        }
    }
    path
}

/// The most it is behind, off the floor and askew against the plain floor.
fn against(path: &Path, plain: &Path) -> (f32, f32, f32) {
    let mut worst = (0f32, 0f32, 0f32);
    for (a, b) in path.iter().zip(plain) {
        worst.0 = worst.0.max((a.0 - b.0).abs());
        worst.1 = worst.1.max((a.1 - b.1).abs());
        worst.2 = worst.2.max((a.2 - b.2).abs());
    }
    worst
}

/// Boxes, planks, a trunk that lies, a crate that stands.
const SIZES: [(f32, f32); 5] = [
    (10.0, 10.0),
    (24.0, 8.0),
    (56.0, 10.0),
    (96.0, 14.0),
    (16.0, 24.0),
];
const PUSHES: [(f32, f32); 5] = [
    (0.05, 20.0),
    (0.3, 150.0),
    (0.05, 150.0),
    (0.3, 72.0),
    (0.15, 110.0),
];
const FLOORS: [&str; 3] = ["soil", "packed snow", "ice"];

/// Every size over every floor, over more than four blocks of 64 pixels, with
/// some of the pushes or all of them.
fn all_slide(rise: f32, rebuilt: usize, behind: f32, all: bool) {
    // On one in ten, a tall crate at a crawl leans a little more.
    let most = if rise.abs() > 0.07 { 6.0 } else { 4.0 };
    let mut turn = 0;
    for name in FLOORS {
        for (w, h) in SIZES {
            for more in 0..if all { PUSHES.len() } else { 1 } {
                let (friction, speed) = PUSHES[(turn + more) % PUSHES.len()];
                let s = Slide {
                    size: Vec2::new(w, h),
                    round: false,
                    friction,
                    speed,
                    rise,
                    rebuilt,
                };
                let plain = slide(&mut Floor::plain(rise), s, 270.0);
                assert!(plain.last().unwrap().0 > 280.0);
                for mask in if all { 0..2 } else { 1..2 } {
                    let path = slide(&mut Floor::matter(name, rise, mask), s, 270.0);
                    let (x, up, lean) = against(&path, &plain);
                    assert!(
                        x < behind && up < 0.6 && lean < most,
                        "{name}, mask {mask}, {s:?}: {x} px behind, {up} px off, {lean} degrees"
                    );
                }
            }
            turn += 1;
        }
        // Every size meets three pushes.
        turn += 1;
    }
}

#[test]
fn boxes_slide_over_flat_matter() {
    all_slide(0.0, 0, 0.5, false);
}

#[test]
fn boxes_slide_while_the_ground_under_them_is_made_again() {
    all_slide(0.0, 3, 1.0, false);
}

#[test]
fn boxes_slide_up_a_gentle_slope() {
    all_slide(1.0 / 16.0, 3, 4.0, false);
}

#[test]
fn boxes_slide_down_a_gentle_slope() {
    all_slide(-1.0 / 16.0, 0, 4.0, false);
}

#[test]
#[ignore = "every size with every push takes minutes"]
fn boxes_slide_at_every_speed() {
    for (rise, behind) in [
        (0.0, 1.0),
        (0.0625, 4.0),
        (-0.0625, 4.0),
        (0.1, 12.0),
        (-0.1, 12.0),
    ] {
        for rebuilt in [0, 3] {
            all_slide(rise, rebuilt, behind, true);
        }
    }
}

#[test]
fn a_round_trunk_rolls_over_matter() {
    for name in FLOORS {
        for (size, speed) in [(8.0, 150.0), (14.0, 72.0), (30.0, 110.0)] {
            let s = Slide {
                size: Vec2::splat(size),
                round: true,
                friction: 0.3,
                speed,
                rise: 0.0,
                rebuilt: 3,
            };
            let plain = slide(&mut Floor::plain(0.0), s, 270.0);
            let path = slide(&mut Floor::matter(name, 0.0, 1), s, 270.0);
            let (x, up, _) = against(&path, &plain);
            assert!(x < 1.0 && up < 0.2, "{name}, {s:?}: {x} behind, {up} off");
        }
    }
}

/// How far right a box gets that is pushed for four seconds toward `high`
/// pixels more of soil at 200.
fn meets(high: i32, speed: f32, size: Vec2) -> f32 {
    let mut floor = Floor::matter("soil", 0.0, 1);
    let world = floor.tree.get_as_mut::<Matter2D>(floor.matter.unwrap());
    let world = world.unwrap().world();
    world.fill_rect(200, TOP - high, 200, high, stuff("soil").unwrap());
    let s = Slide {
        size,
        round: false,
        friction: 0.1,
        speed,
        rise: 0.0,
        rebuilt: 0,
    };
    let path = slide(&mut floor, s, 220.0);
    let right = path.iter().take(240).map(|p| p.0).fold(0.0, f32::max);
    right + size.x / 2.0
}

#[test]
fn walls_and_steps_still_stop_a_box() {
    for speed in [20.0, 72.0, 150.0] {
        for high in [12, 60] {
            let to = meets(high, speed, Vec2::new(24.0, 8.0));
            assert!(to < 201.0, "{high} px high at {speed}: it is at {to}");
        }
        let to = meets(6, speed, Vec2::new(56.0, 10.0));
        assert!(to < 202.0, "a step at {speed}: it is at {to}");
    }
    // Not where the ground is flat.
    assert!(meets(0, 72.0, Vec2::new(24.0, 8.0)) > 215.0);
}

/// Pressed to a wall, it falls along it: how far down at each step.
fn falls(floor: &mut Floor, friction: f32) -> Vec<(f32, f32)> {
    let mut body = RigidBody2D::new()
        .at(Vec2::new(305.9, 30.0))
        .with_density(600.0)
        .with_material(friction, 0.0);
    body.can_sleep = false;
    let id = floor.add(body, CollisionShape2D::rect(Vec2::new(12.0, 20.0)));
    let mut path = Vec::new();
    for _ in 0..50 {
        let body = floor.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        body.linear_velocity.x = 12.0;
        floor.step();
        let body = floor.tree.get_as::<RigidBody2D>(id).unwrap();
        path.push((
            body.transform.position.y,
            body.transform.rotation.to_degrees(),
        ));
    }
    path
}

#[test]
fn a_box_falls_along_a_wall_of_many_pieces() {
    let mut floor = Floor::matter("soil", 0.0, 1);
    let world = floor.tree.get_as_mut::<Matter2D>(floor.matter.unwrap());
    let world = world.unwrap().world();
    world.fill_rect(312, 8, 100, 184, stuff("soil").unwrap());
    let path = falls(&mut floor, 0.05);
    let mut plain = Floor::plain(0.0);
    let points = [(312.0, 8.0), (412.0, 8.0), (412.0, 192.0), (312.0, 192.0)];
    let points = points.map(|(x, y)| Vec2::new(x, y)).to_vec();
    plain.add(StaticBody2D::new(), CollisionShape2D::polygon(points));
    let mut before = 0.0;
    for (a, b) in path.iter().zip(falls(&mut plain, 0.05)) {
        assert!(a.0 > before, "stopped at {before}");
        assert!((a.0 - b.0).abs() < 3.0 && a.1.abs() < 1.0, "{a:?} {b:?}");
        before = a.0;
    }
    assert!(before > 64.0, "over the border of two blocks: {before}");
}
