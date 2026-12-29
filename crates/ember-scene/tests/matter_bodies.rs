//! Bodies on a `Matter2D` (ADR-153, M2): they stand on what lies, walk over
//! small steps without shaking, stop at walls, print the snow, and matter
//! with no body near it has no collision.

mod common;

use common::Harness;
use ember_matter::{mats::*, stuff};
use ember_scene::{
    Area2D, CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext, NodeId,
    NodeName, NodeTree, RigidBody2D,
};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;
const R: f32 = 4.0;

/// Moves one body at `speed` each step, and casts one line.
#[derive(ember_macros::Node, Default)]
#[class_name = "Driver"]
struct Driver {
    name: String,
    body: Option<NodeId>,
    speed: f32,
    line: Option<(Vec2, Vec2, u32)>,
    met: Option<(Vec2, Vec2, Option<NodeId>)>,
}

impl Node for Driver {
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        if let Some(id) = self.body {
            if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(id) {
                b.velocity = Vec2::new(self.speed, b.velocity.y + 600.0 * dt);
            }
            ctx.move_and_slide(id);
        }
        self.met = self
            .line
            .and_then(|(from, to, mask)| ctx.ray(from, to, mask))
            .map(|(hit, body)| (hit.point, hit.normal, body));
    }
}

struct Game {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    matter: NodeId,
    driver: NodeId,
}

impl Game {
    /// A 256 x 128 world with soil from row 80 down.
    fn new() -> Self {
        let mut node = Matter2D::new();
        node.size = Vec2::new(256.0, 128.0);
        Self::with(node)
    }
    fn with(node: Matter2D) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let matter = tree.insert(node);
        tree.attach(matter, root).unwrap();
        let driver = tree.insert(Driver::default());
        tree.attach(driver, root).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        let mut g = Self {
            tree,
            h,
            root,
            matter,
            driver,
        };
        g.put("soil", 1, 80, 254, 47);
        g
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    fn put(&mut self, name: &str, x: i32, y: i32, w: i32, h: i32) {
        self.matter()
            .world()
            .fill_rect(x, y, w, h, stuff(name).unwrap());
    }
    fn walker(&mut self, x: f32, y: f32) -> NodeId {
        let id = self.tree.insert(KinematicBody2D::new().at(Vec2::new(x, y)));
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(CollisionShape2D::circle(R));
        self.tree.attach(shape, id).unwrap();
        id
    }
    fn crate_at(&mut self, x: f32, y: f32) -> NodeId {
        let id = self.tree.insert(RigidBody2D::new().at(Vec2::new(x, y)));
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(CollisionShape2D::rect(Vec2::splat(12.0)));
        self.tree.attach(shape, id).unwrap();
        id
    }
    /// One step with the walker going `speed` sideways; whether it is on a
    /// floor after.
    fn walk(&mut self, id: NodeId, speed: f32) -> bool {
        let driver = self.driver();
        (driver.body, driver.speed) = (Some(id), speed);
        self.step(1);
        self.driver().body = None;
        self.body(id).is_on_floor()
    }
    fn driver(&mut self) -> &mut Driver {
        self.tree.get_as_mut::<Driver>(self.driver).unwrap()
    }
    /// What a line meets: where, its side, whose.
    fn ray(&mut self, from: Vec2, to: Vec2, mask: u32) -> Option<(Vec2, Vec2, Option<NodeId>)> {
        self.driver().line = Some((from, to, mask));
        self.step(1);
        self.driver().met
    }
    fn body(&self, id: NodeId) -> &KinematicBody2D {
        self.tree.get_as::<KinematicBody2D>(id).unwrap()
    }
    /// The soles of a walker.
    fn sole(&self, id: NodeId) -> f32 {
        self.body(id).transform.position.y + R
    }
    fn step(&mut self, n: usize) {
        for _ in 0..n {
            self.tree.physics_process(&mut self.h.servers(), DT);
        }
    }
    fn at(&self, id: NodeId) -> Vec2 {
        self.tree.global_transform(id).translation
    }
}

#[test]
fn a_walker_lands_on_what_holds_and_falls_through_the_rest() {
    for (name, sole) in [
        ("soil", 60.0),
        ("stone", 60.0),
        ("dry wood", 60.0),
        ("ice", 60.0),
        ("packed snow", 60.0),
        ("snow", 61.0),
        ("fresh snow", 63.0),
        ("water", 80.0),
        ("smoke", 80.0),
    ] {
        let mut g = Game::new();
        g.put(name, 1, 60, 254, 20);
        let id = g.walker(100.0, 30.0);
        for _ in 0..60 {
            g.walk(id, 0.0);
        }
        assert!(g.body(id).is_on_floor(), "{name}");
        // Fresh snow settles a little meanwhile.
        let near = if name == "fresh snow" { 1.0 } else { 0.1 };
        assert!((g.sole(id) - sole).abs() < near, "{name}: {}", g.sole(id));
    }
}

/// Bumps of a pixel, then a hill of 1 px steps: never off the floor, never
/// a jump of the soles, never slower than half.
#[test]
fn a_walker_does_not_shake_on_small_steps() {
    let mut g = Game::new();
    for x in (30..100).step_by(5) {
        g.put("soil", x, 79, 2, 1);
    }
    for i in 0..20 {
        g.put("soil", 100 + i * 3, 79 - i, 100, 1);
    }
    let id = g.walker(20.0, 74.0);
    for _ in 0..10 {
        g.walk(id, 0.0);
    }
    let (mut sole, mut x) = (g.sole(id), g.at(id).x);
    let mut shakes: f32 = 0.0;
    for i in 0..150 {
        assert!(g.walk(id, 60.0), "in the air at step {i}");
        let (s, at) = (g.sole(id), g.at(id).x);
        assert!((s - sole).abs() < 0.6, "step {i}: {sole} to {s}");
        assert!(at - x > 0.5, "step {i}: {x} to {at}");
        if at < 95.0 {
            shakes = shakes.max((s - sole).abs());
        }
        (sole, x) = (s, at);
    }
    println!("the soles move {shakes} px a step at most on the bumps");
    assert!(shakes < 0.3, "{shakes} on the bumps");
    assert!(sole < 63.0, "up the hill: {sole}");
}

#[test]
fn it_climbs_three_pixels_and_stops_at_a_wall() {
    let mut g = Game::new();
    g.put("stone", 100, 77, 100, 3);
    g.put("stone", 150, 57, 50, 20);
    let id = g.walker(60.0, 74.0);
    for _ in 0..180 {
        g.walk(id, 60.0);
    }
    assert!((g.sole(id) - 77.0).abs() < 0.3, "{}", g.sole(id));
    let x = g.at(id).x;
    assert!((x - (150.0 - R)).abs() < 0.3, "{x}");
    assert!(g.body(id).is_on_wall());
}

#[test]
fn it_leaves_tracks_a_stride_apart() {
    let mut g = Game::new();
    g.put("fresh snow", 1, 68, 254, 12);
    let id = g.walker(40.0, 60.0);
    for _ in 0..240 {
        g.walk(id, if g.body(id).is_on_floor() { 40.0 } else { 0.0 });
    }
    let end = g.at(id).x as i32;
    let world = g.matter().world();
    let top = |x: i32| world.surface(x).unwrap() as i32;
    let sunk: Vec<bool> = (30..end + 10)
        .map(|x| world.look(x, top(x)).unwrap().name == "packed snow")
        .collect();
    let prints = sunk.windows(2).filter(|w| !w[0] && w[1]).count();
    let wide = sunk.iter().filter(|s| **s).count();
    let walked = (end - 40) as usize;
    assert!(walked > 100, "{walked}");
    assert!(
        prints.abs_diff(walked / 14 + 1) <= 1,
        "{prints} prints in {walked}"
    );
    assert!(
        (3 * prints..=6 * prints).contains(&wide),
        "{wide} px in {prints}"
    );
}

#[test]
fn a_furrow_with_no_stride_and_nothing_in_the_air() {
    let mut g = Game::new();
    g.matter().stride = 0.0;
    g.put("fresh snow", 1, 68, 254, 12);
    let id = g.walker(40.0, 40.0);
    for _ in 0..10 {
        g.walk(id, 0.0);
    }
    assert_eq!(g.matter().world().count(PACKED), 0);
    for _ in 0..120 {
        g.walk(id, 60.0);
    }
    let end = g.at(id).x as i32;
    let world = g.matter().world();
    let packed = (60..end)
        .filter(|&x| {
            let y = world.surface(x).unwrap() as i32;
            world.look(x, y).unwrap().name == "packed snow"
        })
        .count() as i32;
    // A grain or two rolls back into it.
    assert!(packed > (end - 60) * 9 / 10, "{packed} of {}", end - 60);
}

#[test]
fn a_hole_dug_under_it_lets_it_fall() {
    let mut g = Game::new();
    let id = g.walker(100.0, 74.0);
    for _ in 0..10 {
        g.walk(id, 0.0);
    }
    g.matter().world().dig_circle(100.0, 85.0, 14.0, true);
    for _ in 0..60 {
        g.walk(id, 0.0);
    }
    assert!((g.sole(id) - 99.0).abs() < 1.0, "{}", g.sole(id));
}

#[test]
fn a_crate_rests_sleeps_and_falls_when_its_ground_goes() {
    let mut g = Game::new();
    g.put("snow", 1, 70, 254, 10);
    let id = g.crate_at(100.0, 40.0);
    g.step(240);
    let y = g.at(id).y + 6.0;
    assert!((y - 71.0).abs() < 0.5, "{y}");
    assert!(g.tree.get_as::<RigidBody2D>(id).unwrap().is_sleeping());
    // Snow falling far away does not wake it.
    g.put("snow", 200, 20, 8, 8);
    g.step(60);
    assert!(g.tree.get_as::<RigidBody2D>(id).unwrap().is_sleeping());
    g.matter().world().dig_circle(100.0, 90.0, 20.0, true);
    g.step(240);
    let y = g.at(id).y + 6.0;
    assert!(y > 95.0, "{y}");
}

#[test]
fn it_has_ground_only_near_bodies() {
    let mut g = Game::new();
    g.step(2);
    let count = |g: &Game| g.h.physics.len();
    assert_eq!(count(&g), 0, "no body, no ground");
    let id = g.walker(100.0, 74.0);
    for _ in 0..10 {
        g.walk(id, 0.0);
    }
    let near = count(&g);
    assert!((2..40).contains(&near), "{near}");
    // On another layer, or with none.
    g.matter().collision_layer = 2;
    g.step(1);
    assert_eq!(count(&g), 1, "its own shape");
    g.matter().collision_layer = 0;
    g.step(1);
    assert_eq!(count(&g), 1);
}

#[test]
fn a_ray_meets_matter_anywhere() {
    let mut g = Game::new();
    g.put("fresh snow", 1, 70, 254, 10);
    let id = g.walker(100.0, 60.0);
    for _ in 0..30 {
        g.walk(id, 0.0);
    }
    let matter = g.matter;
    let mut down = |x: f32, mask| g.ray(Vec2::new(x, 10.0), Vec2::new(x, 120.0), mask);
    // Far from the walker and near it, the same pixel row.
    for x in [30.0, 110.0, 220.0] {
        let (point, normal, body) = down(x, 1).unwrap();
        assert!((point.y - 70.0).abs() < 1e-2, "{x}: {point}");
        assert_eq!(normal, Vec2::NEG_Y);
        assert_eq!(body, Some(matter));
    }
    assert_eq!(down(100.0, 1).unwrap().2, Some(id), "the walker is nearer");
    assert!(down(30.0, 2).is_none());
}

#[test]
fn areas_do_not_see_matter() {
    let mut g = Game::new();
    let id = g.walker(100.0, 74.0);
    let area = g.tree.insert(Area2D::new().at(Vec2::new(100.0, 78.0)));
    g.tree.attach(area, g.root).unwrap();
    let shape = g.tree.insert(CollisionShape2D::rect(Vec2::splat(20.0)));
    g.tree.attach(shape, area).unwrap();
    g.step(3);
    let seen = g.tree.get_as::<Area2D>(area).unwrap();
    assert_eq!(seen.overlapping_bodies(), [id]);
}

/// It moves and scales with its node.
#[test]
fn moved_and_scaled_matter_holds_where_it_is_drawn() {
    let mut node = Matter2D::new();
    node.size = Vec2::new(256.0, 128.0);
    let t = node.transform_mut().unwrap();
    (t.position, t.scale) = (Vec2::new(-50.0, 20.0), Vec2::splat(2.0));
    let mut g = Game::with(node);
    let id = g.walker(100.0, 100.0);
    for _ in 0..90 {
        g.walk(id, 0.0);
    }
    assert!((g.sole(id) - 180.0).abs() < 0.3, "{}", g.sole(id));
}

#[test]
fn the_same_walk_gives_the_same_world() {
    let run = || {
        let mut g = Game::new();
        g.matter().snowfall = 0.6;
        g.put("fresh snow", 1, 68, 254, 12);
        let id = g.walker(40.0, 60.0);
        for i in 0..600 {
            g.walk(id, if i / 150 % 2 == 0 { 50.0 } else { -50.0 });
        }
        let at = g.at(id);
        (g.matter().world().hash(), at.x.to_bits(), at.y.to_bits())
    };
    assert_eq!(run(), run());
}

/// A heap at 45 degrees is a floor; at 56 it is a wall, whatever its steps.
#[test]
fn it_walks_up_a_heap_but_not_up_a_cliff() {
    for (run, rise, up) in [(1, 1, true), (2, 3, false), (1, 2, false)] {
        let mut g = Game::new();
        for i in 0..40 / rise {
            let (x, y) = (80 + i * run, 80 - (i + 1) * rise);
            g.put("stone", x, y, 250 - x, rise);
        }
        let id = g.walker(60.0, 75.9);
        for _ in 0..150 {
            g.walk(id, 60.0);
        }
        let sole = g.sole(id);
        let right = if up { sole < 41.0 } else { sole > 76.0 };
        assert!(right, "{rise} up for {run}: {sole}");
    }
}

#[test]
fn it_stands_still_on_a_slope() {
    let mut g = Game::new();
    for i in 0..40 {
        g.put("stone", 80 + i * 5 / 4, 79 - i, 170 - i * 5 / 4, 1);
    }
    let id = g.walker(100.0, 40.0);
    for _ in 0..60 {
        g.walk(id, 0.0);
    }
    let was = g.at(id);
    for _ in 0..120 {
        assert!(g.walk(id, 0.0));
    }
    let slid = (g.at(id) - was).length();
    assert!(slid < 0.05, "{slid}");
}

/// Snow that falls on a body does not throw it: it climbs out.
#[test]
fn a_buried_walker_climbs_out() {
    let mut g = Game::new();
    let id = g.walker(100.0, 75.9);
    for _ in 0..10 {
        g.walk(id, 0.0);
    }
    g.put("snow", 60, 60, 80, 20);
    let mut sole = g.sole(id);
    for _ in 0..30 {
        g.walk(id, 0.0);
        assert!(sole - g.sole(id) < 4.5, "{sole} to {}", g.sole(id));
        sole = g.sole(id);
    }
    assert!((sole - 61.0).abs() < 1.0, "{sole}");
    assert!((g.at(id).x - 100.0).abs() < 1.0);
}
