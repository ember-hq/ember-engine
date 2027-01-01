//! What bodies that hold matter back cost: run by hand,
//! `cargo test -p ember-scene --release --test matter_touch_speed -- --ignored --nocapture`.
//! `EMBER_TREES` may name a folder of tree pictures, `<name>.png` with
//! `<name>_core.png`; else the trees are drawn here.

mod common;
#[path = "../../ember-matter/tests/yards/mod.rs"]
#[allow(dead_code)]
mod yards;

use common::Harness;
use ember_assets::AssetServer;
use ember_core::{Color, Image};
use ember_matter::stuff;
use ember_scene::{
    CarvableSprite, CollisionShape2D, Matter2D, Node2D, NodeId, NodeTree, PhysicsSettings,
    RigidBody2D, StaticBody2D,
};
use glam::Vec2;
use std::time::Instant;
use yards::{Scene, build};

const DT: f32 = 1.0 / 60.0;

/// A trunk with a limb to each side every 40 pixels, thinner and shorter
/// towards the top, and twigs on the limbs.
fn drawn(w: u32, h: u32) -> (Image, Image) {
    let (mut all, mut core) = (Image::new(w, h), Image::new(w, h));
    let mut dot = |x: i32, y: i32, wood: bool| {
        if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
            all.set_pixel(x as u32, y as u32, Color::WHITE);
            if wood {
                core.set_pixel(x as u32, y as u32, Color::WHITE);
            }
        }
    };
    let mid = w as i32 / 2;
    for y in 0..h as i32 {
        let half = 2 + y * 7 / h as i32;
        (mid - half..mid + half).for_each(|x| dot(x, y, true));
    }
    for y in (30..h as i32 - 90).step_by(40) {
        for x in 0..(mid - 4) * (y + 60) / h as i32 {
            for way in [-1, 1] {
                for t in 0..3 {
                    dot(mid + way * x, y - x / 4 + t, true);
                }
                if x % 3 == 0 {
                    (-9..9).for_each(|t| dot(mid + way * x + t / 3, y - x / 4 + t, false));
                }
            }
        }
    }
    (all, core)
}

fn tree_of(name: &str, size: (u32, u32)) -> (CarvableSprite, Vec2) {
    let (all, core) = match std::env::var("EMBER_TREES") {
        Ok(folder) => {
            let files = AssetServer::new(&folder).unwrap().read_only();
            let read = |end: &str| files.image(&format!("{name}{end}.png")).unwrap();
            (read(""), read("_core"))
        }
        Err(_) => drawn(size.0, size.1),
    };
    let size = Vec2::new(all.width() as f32, all.height() as f32);
    let mut wood = CarvableSprite::new("a.png");
    wood.core_mask = "b.png".into();
    let paths = wood.paths_to_load().unwrap();
    wood.load_images(paths, (Some(all), None, None));
    let path = wood.core_to_load().unwrap();
    wood.set_core_image(path, Some(core));
    (wood, size)
}

struct Game {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
}

impl Game {
    fn new(node: Matter2D) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 24.0,
            ..PhysicsSettings::default()
        });
        let root = tree.root().unwrap();
        let matter = tree.insert(node);
        tree.attach(matter, root).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Self { tree, h, root }
    }
    fn add(&mut self, body: impl ember_scene::Node, shape: impl ember_scene::Node) -> NodeId {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, id).unwrap();
        id
    }
    /// Milliseconds a step over `n` steps: the mean, one in 100, the most.
    fn measure(&mut self, n: usize) -> [f64; 3] {
        let mut times: Vec<f64> = (0..n)
            .map(|_| {
                let t = Instant::now();
                self.tree.physics_process(&mut self.h.servers(), DT);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / n as f64;
        [mean, times[n - 1 - n / 100], times[n - 1]]
    }
}

fn least(best: &mut [f64; 3], new: [f64; 3]) {
    for (b, n) in best.iter_mut().zip(new) {
        *b = b.min(n);
    }
}

fn blizzard(trees: usize, mask: u32) -> [f64; 3] {
    let mut node = Matter2D::new();
    node.size = Vec2::new(1024.0, 512.0);
    node.collision_mask = mask;
    let world = node.world();
    *world = build(Scene::Blizzard, 1024, 512);
    world.set_heat_every(4);
    world.set_water_speed(4.0);
    world.set_fire_speed(3.0);
    let (sun, flakes, wind) = (world.sky, world.flakes, world.wind);
    node.temperature = world.ambient;
    node.sun = sun;
    node.snowfall = flakes as f32 * 80.0 / 1024.0;
    node.wind = wind as f32 / 256.0;
    let mut g = Game::new(node);
    let kinds = [
        ("pine_mature", (146, 539)),
        ("oak_mature", (311, 443)),
        ("birch_mature", (166, 465)),
        ("oak_old", (424, 522)),
    ];
    for i in 0..trees {
        let (name, size) = kinds[i % 4];
        let (wood, size) = tree_of(name, size);
        let at = Vec2::new(60.0 + 82.0 * i as f32, 420.0 - size.y / 2.0);
        g.add(StaticBody2D::new().at(at), wood);
    }
    g.measure(120);
    g.measure(600)
}

/// An oak tips over into 14 pixels of snow.
fn falls(mask: u32) -> ([f64; 3], [f64; 3]) {
    let mut node = Matter2D::new();
    node.size = Vec2::new(1024.0, 512.0);
    node.collision_mask = mask;
    let world = node.world();
    world.fill_rect(1, 450, 1022, 61, stuff("soil").unwrap());
    world.fill_rect(1, 436, 1022, 14, stuff("snow").unwrap());
    let mut g = Game::new(node);
    let (wood, size) = tree_of("oak_mature", (311, 443));
    let mut body = RigidBody2D::new()
        .at(Vec2::new(420.0, 445.0 - size.y / 2.0))
        .with_density(30.0);
    body.transform.rotation = 0.2;
    body.angular_velocity = 12.0;
    let id = g.add(body, wood);
    let fall = g.measure(400);
    let body = g.tree.get_as::<RigidBody2D>(id).unwrap();
    assert!(body.transform.rotation.abs() > 1.0, "it fell");
    g.measure(600);
    (fall, g.measure(200))
}

fn pond(crates: usize, mask: u32) -> [f64; 3] {
    let mut node = Matter2D::new();
    node.size = Vec2::new(512.0, 256.0);
    node.temperature = 5.0;
    node.collision_mask = mask;
    let world = node.world();
    world.fill_rect(1, 150, 510, 105, stuff("stone").unwrap());
    world.fill_rect(56, 150, 400, 50, stuff("water").unwrap());
    let mut g = Game::new(node);
    for i in 0..crates {
        let at = Vec2::new(100.0 + 40.0 * i as f32, 130.0);
        let body = RigidBody2D::new().at(at).with_density(600.0);
        g.add(body, CollisionShape2D::rect(Vec2::splat(12.0)));
    }
    g.measure(300)
}

#[test]
#[ignore = "a measure, not a check"]
fn what_bodies_that_hold_matter_back_cost() {
    let row = |name: &str, f: &dyn Fn() -> [f64; 3]| {
        let mut best = [f64::MAX; 3];
        (0..3).for_each(|_| least(&mut best, f()));
        let [mean, slow, most] = best;
        println!("{name:44} {mean:.3} ms, 1 in 100 {slow:.2}, the most {most:.2}");
    };
    row("blizzard 1024 x 512, no tree", &|| blizzard(0, 0));
    row("  12 trees that let snow through", &|| blizzard(12, 0));
    row("  12 trees that hold it back", &|| blizzard(12, 1));
    row("an oak falls through the snow", &|| falls(0).0);
    row("  and lies there", &|| falls(0).1);
    row("  and pushes it", &|| falls(1).0);
    row("  and lies there", &|| falls(1).1);
    row("a pond", &|| pond(0, 1));
    row("  8 crates sink in it", &|| pond(8, 0));
    row("  8 crates float", &|| pond(8, 1));
}
