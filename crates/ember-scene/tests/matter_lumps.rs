//! Lumps of frozen ground that are cut free (ADR-153), and bodies: under one,
//! on one, and beside it.

mod common;

use common::Harness;
use ember_matter::stuff;
use ember_scene::{
    CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext, NodeId, NodeTree,
    PhysicsSettings, RigidBody2D,
};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;
const W: i32 = 256;

/// Moves a walker at `speed`.
#[derive(ember_macros::Node, Default)]
#[class_name = "Driver"]
struct Driver {
    name: String,
    body: Option<NodeId>,
    speed: f32,
}

impl Node for Driver {
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let Some(id) = self.body else { return };
        if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(id) {
            b.velocity = Vec2::new(self.speed, b.velocity.y + 600.0 * dt);
        }
        ctx.move_and_slide(id);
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
    /// A pit with its floor at row 140 in frozen ground from row 60, and a
    /// lump of clay, 80 x 30, that hangs over it by its left side.
    fn new() -> Self {
        let mut node = Matter2D::new();
        node.size = Vec2::new(W as f32, 192.0);
        node.collision_mask = 1;
        node.temperature = -8.0;
        node.ground_temperature = -8.0;
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 24.0,
            ..PhysicsSettings::default()
        });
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
        g.put("soil", 1, 60, W - 2, 131);
        g.put("air", 60, 60, 110, 80);
        g.put("clay", 60, 60, 80, 30);
        g
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    fn put(&mut self, name: &str, x: i32, y: i32, w: i32, h: i32) {
        let world = self.matter().world();
        world.fill_rect(x, y, w, h, stuff(name).unwrap());
    }
    /// Cuts the side the lump hangs on.
    fn cut(&mut self) {
        self.put("air", 57, 60, 3, 80);
    }
    /// The first row of the lump, and how many pixels it has.
    fn lump(&mut self) -> (i32, usize) {
        let world = self.matter().world();
        let clay = |p: &i32| {
            let look = world.look(p % W, p / W);
            look.is_some_and(|l| l.layer == Some("clay"))
        };
        let all: Vec<i32> = (0..W * 192).filter(clay).collect();
        (all[0] / W, all.len())
    }
    fn add(&mut self, body: impl Node, shape: impl Node) -> NodeId {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, id).unwrap();
        id
    }
    fn crate_at(&mut self, x: f32, y: f32, size: Vec2) -> NodeId {
        let body = RigidBody2D::new().at(Vec2::new(x, y)).with_density(600.0);
        self.add(body, CollisionShape2D::rect(size))
    }
    /// One that the matter does not see, as the hero of a game.
    fn walker(&mut self, x: f32, y: f32) -> NodeId {
        let mut body = KinematicBody2D::new().at(Vec2::new(x, y));
        body.collision_layer = 2;
        let id = self.add(body, CollisionShape2D::capsule(4.0, 24.0));
        let driver = self.tree.get_as_mut::<Driver>(self.driver).unwrap();
        driver.body = Some(id);
        id
    }
    fn at(&self, id: NodeId) -> Vec2 {
        self.tree.global_transform(id).translation
    }
    fn step(&mut self, n: usize) {
        for _ in 0..n {
            self.tree.process(&mut self.h.servers(), DT);
            self.tree.physics_process(&mut self.h.servers(), DT);
        }
    }
}

/// It comes down on who stands under it: they come out on top, a little a
/// step, and are not thrown.
#[test]
fn a_lump_that_falls_on_a_walker_does_not_keep_them() {
    let mut g = Game::new();
    let id = g.walker(100.0, 125.0);
    g.step(30);
    let mut was = g.at(id);
    assert!((was.y - 128.0).abs() < 1.5, "{was}");
    g.cut();
    for i in 0..180 {
        g.step(1);
        let at = g.at(id);
        assert!((at - was).length() < 4.5, "step {i}: {was} to {at}");
        was = at;
    }
    assert_eq!(g.lump(), (110, 2400));
    assert!(
        (was.x - 100.0).abs() < 1.0 && (was.y - 98.0).abs() < 1.5,
        "{was}"
    );
}

/// Who stands on it goes down with it, and walks off.
#[test]
fn a_walker_goes_down_with_the_lump_they_stand_on() {
    let mut g = Game::new();
    let id = g.walker(100.0, 45.0);
    g.step(30);
    g.cut();
    for i in 0..180 {
        g.step(1);
        let sole = g.at(id).y + 12.0;
        let top = g.lump().0 as f32;
        assert!((sole - top).abs() < 5.0, "step {i}: {sole} on {top}");
    }
    assert_eq!(g.lump(), (110, 2400));
}

#[test]
fn a_lump_on_a_crate_does_not_throw_it() {
    let mut g = Game::new();
    let id = g.crate_at(100.0, 133.0, Vec2::new(24.0, 12.0));
    g.step(60);
    let start = g.at(id);
    g.cut();
    for i in 0..300 {
        g.step(1);
        let at = g.at(id);
        assert!((at - start).length() < 1.5, "step {i}: {start} to {at}");
    }
    let (top, n) = g.lump();
    assert_eq!(n, 2400);
    assert!((97..=99).contains(&top), "on the crate: {top}");
    assert!(g.tree.get_as::<RigidBody2D>(id).unwrap().is_sleeping());
    // It is taken away.
    g.tree.remove(id);
    g.step(180);
    assert_eq!(g.lump(), (110, 2400));
}

#[test]
fn a_crate_on_a_lump_goes_down_with_it() {
    let mut g = Game::new();
    let id = g.crate_at(100.0, 53.0, Vec2::splat(12.0));
    g.step(60);
    g.cut();
    g.step(300);
    assert_eq!(g.lump(), (110, 2400));
    let at = g.at(id);
    assert!((at - Vec2::new(100.0, 104.0)).length() < 1.5, "{at}");
}

/// The usual dig in thin frost: a crust with soft earth under it comes down on
/// a crate and beside a walker. Neither is thrown, and all of it comes down.
#[test]
fn a_crust_with_soft_earth_falls_on_a_crate() {
    let mut g = Game::new();
    let mut soft = stuff("soil").unwrap();
    soft.degrees = Some(4.0);
    g.matter().world().fill_rect(60, 72, 80, 18, soft);
    let id = g.crate_at(100.0, 133.0, Vec2::new(24.0, 12.0));
    let walker = g.walker(150.0, 125.0);
    g.step(20);
    let (start, stood) = (g.at(id), g.at(walker));
    g.cut();
    for i in 0..600 {
        g.step(1);
        let at = g.at(id);
        assert!((at - start).length() < 2.0, "step {i}: {start} to {at}");
        let at = g.at(walker);
        assert!((at - stood).length() < 16.0, "step {i}: {stood} to {at}");
    }
    let (top, n) = g.lump();
    assert_eq!(n, 960);
    assert!(top > 90 && top < 128, "the crust is down: {top}");
    g.tree.remove(id);
    g.step(600);
    let (now, n) = g.lump();
    assert!(n == 960 && now > top, "and goes on down: {top} to {now}");
}

/// Its soft earth lands on them. They get out on top, a little each step, and
/// walk off.
#[test]
fn a_walker_under_soft_earth_gets_out() {
    // One that holds the matter up, and one it falls through.
    for layer in [1, 2] {
        let mut g = Game::new();
        let mut soft = stuff("soil").unwrap();
        soft.degrees = Some(4.0);
        g.matter().world().fill_rect(60, 72, 80, 18, soft);
        let id = g.walker(100.0, 125.0);
        let walker = g.tree.get_as_mut::<KinematicBody2D>(id).unwrap();
        walker.collision_layer = layer;
        g.step(20);
        g.cut();
        let mut was = g.at(id);
        for i in 0..900 {
            g.step(1);
            let at = g.at(id);
            assert!(
                (at - was).length() < 6.0,
                "layer {layer}, step {i}: {was} to {at}"
            );
            was = at;
        }
        let (top, n) = g.lump();
        assert_eq!(n, 960);
        assert!(was.y + 12.0 < top as f32 + 2.0, "{was} is on {top}");
        let driver = g.tree.get_as_mut::<Driver>(g.driver).unwrap();
        driver.speed = 40.0;
        g.step(300);
        let at = g.at(id);
        assert!(at.x > 160.0 && at.y > 120.0, "walked off: {at}");
    }
}

/// No lump: a heap of loose soil on a crate, and round it.
#[test]
fn a_crate_under_loose_soil_stays() {
    let mut g = Game::new();
    g.put("air", 57, 60, 113, 30);
    let id = g.crate_at(100.0, 133.0, Vec2::new(24.0, 12.0));
    g.step(20);
    let start = g.at(id);
    for x in [90.0, 105.0, 120.0] {
        for y in [70.0, 85.0, 100.0] {
            let world = g.matter().world();
            world.pour_circle(x, y, 9.0, stuff("soil").unwrap());
        }
    }
    for i in 0..600 {
        g.step(1);
        let at = g.at(id);
        assert!((at - start).length() < 2.0, "step {i}: {start} to {at}");
    }
    let over = g.matter().world().look(100, 124).unwrap();
    assert_eq!(over.name, "soil", "it is under it");
}

/// The steps after a lump of 5,000 pixels is cut free, with a walker and
/// crates round it.
#[test]
#[ignore = "a measure, not a check"]
fn what_a_lump_costs() {
    let mut best = vec![f64::MAX; 90];
    for _ in 0..5 {
        let mut g = Game::new();
        g.put("clay", 60, 60, 100, 50);
        g.walker(120.0, 45.0);
        g.crate_at(80.0, 53.0, Vec2::splat(12.0));
        g.crate_at(166.0, 133.0, Vec2::splat(8.0));
        g.step(600);
        g.cut();
        for best in &mut best {
            let t = std::time::Instant::now();
            g.step(1);
            *best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let worst = best.iter().copied().fold(0.0, f64::max);
    let mean = best.iter().sum::<f64>() / best.len() as f64;
    println!("worst step {worst:.3} ms, mean {mean:.3}, {best:.2?}");
}
