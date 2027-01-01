//! Bodies and a `Matter2D` push each other (ADR-153): snow lies on bodies
//! and slides off, they push it aside, water carries them and thin ice
//! breaks. Water is counted all along.

use crate::common;

use common::Harness;
use ember_core::{Color, Image};
use ember_matter::{mats::*, stuff};
use ember_scene::{
    CarvableSprite, CollisionShape2D, IceBroke, IceCreaked, KinematicBody2D, Matter2D, Node,
    Node2D, NodeContext, NodeId, NodeTree, PhysicsSettings, RigidBody2D, StaticBody2D,
};
use glam::Vec2;
use std::sync::{Arc, Mutex};

const DT: f32 = 1.0 / 60.0;
const W: i32 = 256;

/// Moves one kinematic body at `speed`.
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
    /// Water there was, after what the sky brought and took.
    water: u64,
}

impl Game {
    /// 256 x 128, soil from row 100 down; bodies on layer 1 hold it back,
    /// and stand on it.
    fn new() -> Self {
        let mut node = Matter2D::new();
        node.size = Vec2::new(W as f32, 128.0);
        node.collision_mask = 1;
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
            water: 0,
        };
        g.put("soil", 1, 100, W - 2, 27);
        g
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    fn put(&mut self, name: &str, x: i32, y: i32, w: i32, h: i32) {
        let world = self.matter().world();
        world.fill_rect(x, y, w, h, stuff(name).unwrap());
        self.water = self.counted();
    }
    fn counted(&mut self) -> u64 {
        let w = self.matter().world();
        w.water() + w.steam_out - w.snow_in
    }
    fn add(&mut self, body: impl Node, shape: impl Node) -> NodeId {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, id).unwrap();
        id
    }
    fn crate_at(&mut self, x: f32, y: f32, size: Vec2, density: f32) -> NodeId {
        let body = RigidBody2D::new().at(Vec2::new(x, y)).with_density(density);
        self.add(body, CollisionShape2D::rect(size))
    }
    /// A plank 60 x 4 turned by `degrees`.
    fn plank(&mut self, x: f32, y: f32, degrees: f32) -> NodeId {
        let shape = CollisionShape2D::rect(Vec2::new(60.0, 4.0)).turned(degrees);
        self.add(StaticBody2D::new().at(Vec2::new(x, y)), shape)
    }
    fn body(&self, id: NodeId) -> &RigidBody2D {
        self.tree.get_as::<RigidBody2D>(id).unwrap()
    }
    fn at(&self, id: NodeId) -> Vec2 {
        self.tree.global_transform(id).translation
    }
    /// Steps, with no water lost.
    fn step(&mut self, n: usize) {
        for i in 0..n {
            self.tree.process(&mut self.h.servers(), DT);
            self.tree.physics_process(&mut self.h.servers(), DT);
            if i % 16 == 0 {
                assert_eq!(self.counted(), self.water, "water, at step {i}");
            }
        }
        assert_eq!(self.counted(), self.water);
    }
    /// Pixels of snow in a box.
    fn snow(&mut self, x: i32, y: i32, w: i32, h: i32) -> usize {
        self.count(x, y, w, h, &["snow", "fresh snow", "packed snow", "slush"])
    }
    fn count(&mut self, x: i32, y: i32, w: i32, h: i32, names: &[&str]) -> usize {
        let world = self.matter().world();
        (y..y + h)
            .flat_map(|y| (x..x + w).map(move |x| (x, y)))
            .filter(|&(x, y)| world.look(x, y).is_some_and(|l| names.contains(&l.name)))
            .count()
    }
    /// What is there, for a failed test to show.
    fn show(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let world = self.matter().world();
        for y in y..y + h {
            let row: String = (x..x + w)
                .map(|x| match world.cells[(y * W + x) as usize].mat {
                    AIR => '.',
                    BODY => '#',
                    SNOW => '*',
                    PACKED => 'P',
                    ICE => 'I',
                    WATER => '~',
                    SOIL => 's',
                    _ => '?',
                })
                .collect();
            println!("{y:3} {row}");
        }
    }
}

/// Snow of 40 x 6 dropped on a plank: what lies on it after 10 s.
fn on_a_plank(degrees: f32) -> (usize, Game) {
    let mut g = Game::new();
    g.plank(128.0, 60.0, degrees);
    g.step(1);
    g.put("fresh snow", 108, 10, 40, 6);
    g.step(600);
    // All that is higher than the drifts on the ground.
    let lies = g.snow(90, 0, 80, 85);
    (lies, g)
}

#[test]
fn snow_lies_on_a_slanted_roof_and_slides_off_a_steep_one() {
    let (flat, _) = on_a_plank(0.0);
    let (slanted, mut g) = on_a_plank(25.0);
    g.show(90, 30, 80, 72);
    let (steep, mut g) = on_a_plank(50.0);
    g.show(90, 30, 80, 72);
    println!("{flat} on a flat roof, {slanted} at 25 degrees, {steep} at 50");
    assert!(flat > 150, "{flat}");
    assert!(slanted > 100, "{slanted}");
    assert!(steep < 12, "{steep}");
}

#[test]
fn a_roof_that_goes_lets_its_snow_fall() {
    let (lies, mut g) = on_a_plank(0.0);
    let roof = *g.tree.children(g.root).last().unwrap();
    g.tree.remove(roof);
    g.step(240);
    assert!(lies > 150 && g.snow(90, 0, 80, 85) == 0);
    assert_eq!(g.matter().world().count(BODY), 0);
}

#[test]
fn nothing_lies_on_a_body_that_is_left_out() {
    let mut g = Game::new();
    g.matter().collision_mask = 2;
    g.plank(128.0, 60.0, 0.0);
    g.put("fresh snow", 108, 10, 40, 6);
    g.step(300);
    assert_eq!(g.snow(90, 0, 80, 85), 0);
    assert_eq!(g.matter().world().bodies(), 0);
}

/// A sprite: a trunk 6 wide with a branch 3 thick and 40 long, and twigs on
/// it that carry nothing.
fn tree_sprite() -> CarvableSprite {
    let (mut all, mut core) = (Image::new(60, 60), Image::new(60, 60));
    for y in 0..60 {
        for x in 0..60 {
            let wood = x < 6 || (20..23).contains(&y) && x < 46;
            if wood || y == 30 && x < 30 {
                all.set_pixel(x, y, Color::WHITE);
            }
            if wood {
                core.set_pixel(x, y, Color::WHITE);
            }
        }
    }
    let mut wood = CarvableSprite::new("a.png");
    wood.core_mask = "b.png".into();
    let paths = wood.paths_to_load().unwrap();
    wood.load_images(paths, (Some(all), None, None));
    let path = wood.core_to_load().unwrap();
    wood.set_core_image(path, Some(core));
    wood
}

#[test]
fn snow_lies_on_a_branch_until_it_is_sawn_off() {
    let mut g = Game::new();
    let body = StaticBody2D::new().at(Vec2::new(130.0, 71.0));
    let tree = g.add(body, tree_sprite());
    let wood = g.tree.children(tree)[0];
    g.step(1);
    g.put("fresh snow", 108, 20, 36, 5);
    g.step(400);
    g.show(95, 40, 60, 62);
    // The branch is rows 61 to 63, from x 106 to 146.
    let on = g.snow(106, 45, 40, 16);
    assert!(on > 90, "{on} on the branch");
    let sprite = g.tree.get_as_mut::<CarvableSprite>(wood).unwrap();
    sprite.splits = false;
    assert!(sprite.carve_circle(Vec2::new(4.0, -8.0), 25.0) > 90);
    g.step(200);
    let on = g.snow(115, 40, 30, 21);
    assert!(on < 8, "{on} in the air");
}

/// It falls on its flat side, 60 long and 8 thick, into 14 pixels of snow.
#[test]
fn a_falling_trunk_throws_snow_to_its_sides() {
    let mut g = Game::new();
    g.put("snow", 1, 86, W - 2, 14);
    let id = g.crate_at(128.0, 12.0, Vec2::new(40.0, 8.0), 650.0);
    let mut last = g.at(id);
    let mut highest = f32::MAX;
    for i in 0..400 {
        g.step(1);
        let now = g.at(id);
        if i > 60 {
            highest = highest.min(now.y);
        }
        last = now;
    }
    g.show(80, 60, 96, 42);
    let deep = last.y + 4.0 - 86.0;
    println!("it lies {deep} px deep, highest after the fall {highest}");
    assert!(deep > 5.0, "{deep}");
    assert!(g.body(id).is_sleeping());
    // Never thrown up again.
    assert!(highest > last.y - 6.0, "{highest} {last}");
    let banks = [g.snow(60, 70, 48, 16), g.snow(148, 70, 48, 16)];
    println!("banks {banks:?}");
    assert!(banks[0] > 12 && banks[1] > 12, "{banks:?}");
    let packed = g.count(108, 86, 40, 14, &["packed snow"]);
    assert!(packed > 30, "{packed}");
}

/// A sled of 160 kg with a raised nose, pulled over fresh snow at up to
/// 72 px/s, 3 m/s: snow goes up at its nose, and it goes on.
#[test]
fn a_sled_pushes_a_heap_at_its_nose() {
    let mut g = Game::new();
    g.put("fresh snow", 1, 92, W - 2, 8);
    let sled = [(-15, -4), (15, -4), (15, 0), (11, 4), (-15, 4)];
    let sled = sled.map(|(x, y)| Vec2::new(x as f32, y as f32)).to_vec();
    let body = RigidBody2D::new()
        .at(Vec2::new(50.0, 87.9))
        .with_density(400.0)
        .with_material(0.05, 0.0);
    let id = g.add(body, CollisionShape2D::polygon(sled));
    g.step(60);
    let start = g.at(id);
    let (mut turned, mut up): (f32, f32) = (0.0, 0.0);
    for _ in 0..150 {
        let body = g.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        let pull = (72.0 - body.linear_velocity.x).clamp(0.0, 24.0) * 20.0;
        // The rope goes from the nose up to a hand.
        let nose = body.transform.position + Vec2::new(14.0, -2.0);
        body.apply_force(Vec2::new(pull * 160.0, pull * -40.0), Some(nose));
        g.step(1);
        let body = g.body(id);
        turned = turned.max(body.transform.rotation.to_degrees().abs());
        up = up.min(body.linear_velocity.y);
    }
    g.show(60, 76, 190, 26);
    let nose = g.at(id).x + 15.0;
    println!("went {}, turned {turned}, up at {up}", g.at(id).x - start.x);
    assert!(g.at(id).x - start.x > 120.0);
    assert!(turned < 20.0, "{turned}");
    assert!(up > -48.0, "thrown up at {up}");
    let heap = g.snow(nose as i32 - 4, 76, 16, 16);
    assert!(heap > 8, "{heap}");
}

#[test]
fn a_crate_with_snow_on_it_rests_and_sleeps() {
    let mut g = Game::new();
    g.put("snow", 1, 90, W - 2, 10);
    let id = g.crate_at(128.0, 80.0, Vec2::splat(12.0), 600.0);
    // It does not rock in its print.
    g.step(40);
    let print = g.at(id);
    g.step(80);
    assert!((g.at(id) - print).length() < 0.05 && g.body(id).is_sleeping());
    g.put("snow", 124, 40, 8, 8);
    g.step(300);
    g.show(110, 60, 40, 42);
    let on = g.snow(122, 60, 12, (g.at(id).y - 6.0) as i32 - 60);
    assert!(on > 8, "{on} on it");
    assert!(g.body(id).is_sleeping());
    let was = g.at(id);
    g.step(120);
    assert_eq!(g.at(id), was);
    let moving = g.matter().world().stats.moved;
    assert_eq!(moving, 0, "nothing moves at rest");
}

/// A pond 100 wide and 20 deep.
fn pond() -> Game {
    let mut g = Game::new();
    g.matter().temperature = 5.0;
    g.put("stone", 77, 100, 102, 26);
    g.put("water", 78, 100, 100, 20);
    g
}

/// How high the water stands: pixels of it over the pond's width.
fn surface(g: &mut Game, x: i32) -> i32 {
    (60..125)
        .find(|&y| g.count(x, y, 1, 1, &["water"]) == 1)
        .unwrap()
}

#[test]
fn a_log_floats_level_and_a_stone_sinks() {
    let mut g = pond();
    let log = g.crate_at(128.0, 80.0, Vec2::new(40.0, 10.0), 600.0);
    let tree = g.tree.get_as_mut::<RigidBody2D>(log).unwrap();
    tree.transform.rotation = 0.3;
    let mut path = Vec::new();
    for _ in 0..900 {
        g.step(1);
        path.push(g.at(log).y);
    }
    g.show(76, 84, 104, 42);
    let (at, body) = (g.at(log), g.body(log));
    let turn = body.transform.rotation.to_degrees();
    println!(
        "the log is at {at}, turned {turn}, asleep {}",
        body.sleeping
    );
    assert!(turn.abs() < 3.0, "{turn}");
    assert!(body.is_sleeping());
    // 6 of its 10 pixels are under water, whose level went up 240 / 100.
    let level = surface(&mut g, 90) as f32;
    let deep = at.y + 5.0 - level;
    println!("{deep} deep in water that stands at {level}");
    assert!((deep - 6.0).abs() < 1.6, "{deep}");
    assert!(level <= 98.0, "{level}");
    // It bobbed: down past its place, and up again.
    let lowest = path.iter().copied().fold(0.0, f32::max);
    assert!(lowest > at.y + 1.0, "{lowest}");
    let end = &path[500..];
    let (a, b) = (end.iter()).fold((f32::MAX, 0f32), |(a, b), y| (a.min(*y), b.max(*y)));
    assert!(b - a < 0.6, "still by then: {a} to {b}");

    let mut g = pond();
    let stone = g.crate_at(128.0, 80.0, Vec2::splat(10.0), 2600.0);
    g.step(400);
    g.show(76, 84, 104, 42);
    assert!((g.at(stone).y - 115.0).abs() < 1.0, "{}", g.at(stone));
    assert!(g.body(stone).is_sleeping());
    assert!(surface(&mut g, 90) <= 99);
}

/// The lightest and the usual: none is thrown out of the water.
#[test]
fn nothing_is_thrown_out_of_the_water() {
    for density in [1.0, 30.0, 600.0, 990.0] {
        let mut g = pond();
        let id = g.crate_at(128.0, 90.0, Vec2::splat(12.0), density);
        let mut top = f32::MAX;
        for i in 0..600 {
            g.step(1);
            if i > 30 {
                top = top.min(g.at(id).y);
            }
        }
        let at = g.at(id);
        println!(
            "{density}: {at}, highest {top}, asleep {}",
            g.body(id).sleeping
        );
        assert!(top > 80.0, "{density}: {top}");
        assert!((80.0..112.0).contains(&at.y), "{density}: {at}");
    }
}

/// A hit-stop (steps of no time) while a log floats and the wind blows: it
/// goes on after as if nothing had been.
#[test]
fn a_hit_stop_pushes_nothing() {
    let play = |stop: usize| {
        let mut g = pond();
        let log = g.crate_at(128.0, 80.0, Vec2::new(40.0, 8.0), 600.0);
        g.step(60);
        for _ in 0..stop {
            let body = g.tree.get_as_mut::<RigidBody2D>(log).unwrap();
            body.apply_force(Vec2::new(9e5, 0.0), None);
            g.tree.physics_process(&mut g.h.servers(), 0.0);
        }
        g.step(1);
        (g.at(log), g.body(log).linear_velocity)
    };
    let (at, speed) = play(6);
    assert!(at.is_finite() && speed.is_finite(), "{at} {speed}");
    let (was, before) = play(0);
    assert!(at.distance(was) < 0.05, "{at}, not {was}");
    assert!(speed.distance(before) < 2.0, "{speed}, not {before}");
}

fn listen(g: &mut Game) -> Arc<Mutex<Vec<(&'static str, NodeId)>>> {
    let heard: Arc<Mutex<Vec<(&'static str, NodeId)>>> = Arc::default();
    let log = heard.clone();
    g.tree.connect::<IceCreaked>(g.root, move |_, s| {
        log.lock().unwrap().push(("creak", s.body))
    });
    let log = heard.clone();
    g.tree.connect::<IceBroke>(g.root, move |_, s| {
        log.lock().unwrap().push(("break", s.body))
    });
    heard
}

/// The pond with `thick` pixels of ice on it.
fn frozen(thick: i32) -> Game {
    let mut g = pond();
    g.matter().temperature = -8.0;
    g.put("ice", 78, 100, 100, thick);
    g
}

/// A crate of 150 kg: 1 px of ice carries 87 kg, 2 px four times that.
#[test]
fn a_crate_breaks_thin_ice_and_stands_on_thick_ice() {
    for (thick, breaks) in [(1, true), (2, false), (4, false)] {
        let mut g = frozen(thick);
        let heard = listen(&mut g);
        let id = g.crate_at(128.0, 93.0, Vec2::splat(12.0), 600.0);
        g.step(400);
        g.show(100, 84, 56, 24);
        let at = g.at(id);
        let heard = heard.lock().unwrap().clone();
        println!("{thick} px: {at}, {heard:?}");
        if breaks {
            assert_eq!(heard.first(), Some(&("creak", id)));
            assert!(heard.contains(&("break", id)));
            assert!(at.y > 96.0, "in the water: {at}");
        } else {
            assert!(heard.is_empty(), "{heard:?}");
            assert!((at.y - 94.0).abs() < 0.5, "{at}");
        }
    }
}

/// The water carries it, whatever freezes under it.
#[test]
fn a_floating_log_does_not_break_the_ice_that_touches_it() {
    let mut g = pond();
    let heard = listen(&mut g);
    let log = g.crate_at(128.0, 90.0, Vec2::new(40.0, 10.0), 600.0);
    g.step(600);
    g.matter().temperature = -8.0;
    let sole = (g.at(log).y + 5.0).round() as i32;
    g.put("ice", 110, sole, 36, 1);
    g.step(400);
    g.show(76, 84, 104, 42);
    assert!(g.count(110, sole, 36, 1, &["ice"]) > 30);
    assert!(heard.lock().unwrap().is_empty(), "{heard:?}");
}

/// The hero has no snow on him and yet he is too heavy for thin ice.
#[test]
fn a_walker_of_80_kilograms_on_ice() {
    for (mass, breaks) in [(0.0, false), (80.0, false), (110.0, true)] {
        let mut g = frozen(1);
        g.matter().collision_mask = 2;
        let heard = listen(&mut g);
        let mut body = KinematicBody2D::new().at(Vec2::new(128.0, 80.0));
        body.matter_mass = mass;
        let id = g.add(body, CollisionShape2D::capsule(4.0, 30.0));
        let driver = g.driver;
        g.tree.get_as_mut::<Driver>(driver).unwrap().body = Some(id);
        g.step(240);
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard.iter().any(|h| h.0 == "break"), breaks, "{mass} kg");
        assert_eq!(heard.iter().any(|h| h.0 == "creak"), mass > 60.0);
        assert_eq!(g.at(id).y > 90.0, breaks, "{mass} kg: {}", g.at(id));
    }
}

#[test]
fn the_same_fall_gives_the_same_world() {
    let run = || {
        let mut g = pond();
        g.matter().snowfall = 0.8;
        g.put("snow", 1, 90, 70, 10);
        let ids = [
            g.crate_at(60.0, 40.0, Vec2::new(30.0, 8.0), 650.0),
            g.crate_at(100.0, 60.0, Vec2::splat(12.0), 500.0),
            g.crate_at(140.0, 60.0, Vec2::splat(12.0), 700.0),
        ];
        g.step(300);
        let at = ids.map(|id| (g.at(id).x.to_bits(), g.at(id).y.to_bits()));
        (g.matter().world().hash(), at)
    };
    assert_eq!(run(), run());
}

// ---- on the living ground -------------------------------------------------

/// The bit of a grain of soil (`ground.rs`).
const LOOSE: u8 = 1 << 4;

/// Thawed ground, with a heap of soil just dug on it, 60 wide.
fn dug() -> Game {
    let mut g = Game::new();
    g.matter().temperature = 6.0;
    g.matter().ground_temperature = 6.0;
    let world = g.matter().world();
    for x in (108..=148).step_by(8) {
        world.pour_circle(x as f32, 84.0, 9.0, stuff("clay").unwrap());
    }
    g.water = g.counted();
    g.step(400);
    g
}
/// Pixels of clay: of the heap, wherever they are now.
fn clay(g: &mut Game) -> usize {
    let world = g.matter().world();
    (0..W * 128)
        .filter(|p| {
            world
                .look(p % W, p / W)
                .is_some_and(|l| l.layer == Some("clay"))
        })
        .count()
}

/// It goes into the heap, throws soil to its sides and lies still.
#[test]
fn a_trunk_sinks_into_a_freshly_dug_heap() {
    let mut g = dug();
    let (was, top) = (clay(&mut g), g.matter().world().surface(128).unwrap());
    let beside = |g: &mut Game| g.count(80, 60, 24, 40, &["soil", "loose soil"]);
    let sides = beside(&mut g);
    let id = g.crate_at(128.0, 10.0, Vec2::new(40.0, 8.0), 650.0);
    let mut highest = f32::MAX;
    for i in 0..500 {
        g.step(1);
        if i > 60 {
            highest = highest.min(g.at(id).y);
        }
    }
    g.show(76, 70, 104, 34);
    let at = g.at(id);
    let deep = at.y + 4.0 - top as f32;
    println!(
        "{deep} px into a heap whose top was at {top}, beside {sides} then {}",
        beside(&mut g)
    );
    assert_eq!(clay(&mut g), was, "no soil lost");
    assert!(deep > 2.0, "{deep}");
    assert!(highest > at.y - 6.0, "thrown up to {highest}");
    assert!(g.body(id).is_sleeping());
    assert!(beside(&mut g) > sides, "pushed aside");
    g.step(120);
    assert_eq!(g.at(id), at);
    assert_eq!(g.matter().world().stats.moved, 0, "nothing moves at rest");
}

/// Its low end comes first: the soil it is about to hit is still loose, so it
/// goes in and lies flat, and is not thrown back.
#[test]
fn a_trunk_that_falls_askew_goes_into_the_heap_too() {
    for turn in [2.0f32, 6.0, 15.0] {
        let mut g = dug();
        let top = g.matter().world().surface(128).unwrap() as f32;
        let id = g.crate_at(128.0, 10.0, Vec2::new(40.0, 8.0), 650.0);
        let body = g.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        body.transform.rotation = turn.to_radians();
        let (mut lowest, mut back) = (0f32, 0f32);
        for _ in 0..300 {
            g.step(1);
            let y = g.at(id).y;
            lowest = lowest.max(y);
            back = back.max(lowest - y);
        }
        let deep = g.at(id).y + 4.0 - top;
        let lies = g.body(id).transform.rotation.to_degrees();
        println!("{turn}: {deep} px deep, {back} px back up, lies at {lies}");
        assert!(deep > 1.5 && back < 1.5 && lies.abs() < 6.0, "{turn}");
    }
}

/// What it throws up at its ends rolls down: no thin column as high as a
/// child stands there.
#[test]
fn thrown_soil_makes_no_spike() {
    for (x, turn, speed) in [(124.0, 10f32, 0.0), (124.0, 0.0, 60.0), (128.0, 0.0, 120.0)] {
        let mut g = Game::new();
        g.matter().temperature = 6.0;
        g.matter().ground_temperature = 6.0;
        for i in 0..8 {
            let soil = stuff(["soil", "clay"][i % 2]).unwrap();
            let world = g.matter().world();
            world.pour_circle(96.0 + i as f32 * 9.0, 80.0, 9.0, soil);
        }
        g.water = g.counted();
        g.step(235);
        let id = g.crate_at(x, 14.0, Vec2::new(56.0, 10.0), 650.0);
        let body = g.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        body.transform.rotation = turn.to_radians();
        body.linear_velocity.y = speed;
        let mut thin = 0;
        for _ in 0..120 {
            g.step(1);
            let world = g.matter().world();
            let soil = |x: i32, y: i32| world.cells[(y * W + x) as usize].mat == SOIL;
            // At most two wide, and without a gap.
            for x in 70..190 {
                let mut high = 0;
                for y in 10..100 {
                    let alone = soil(x, y) && !soil(x - 2, y) && !soil(x + 2, y);
                    high = if alone { high + 1 } else { 0 };
                    thin = thin.max(high);
                }
            }
        }
        println!("{x} {turn} {speed}: {thin} px");
        assert!(thin < 10, "a column of {thin} pixels");
    }
}

/// Set down on it, a crate lies on loose soil, presses it firm and sleeps.
#[test]
fn a_crate_lies_on_loose_soil() {
    let mut g = dug();
    let was = clay(&mut g);
    let top = g.matter().world().surface(128).unwrap() as f32;
    let id = g.crate_at(128.0, top - 7.0, Vec2::splat(12.0), 300.0);
    g.step(400);
    g.show(100, 70, 56, 34);
    let at = g.at(id);
    assert!(g.body(id).is_sleeping());
    assert!(
        (at.y + 6.0 - top).abs() < 3.0,
        "{at}, the heap's top is at {top}"
    );
    assert_eq!(clay(&mut g), was);
    // Pressed firm where it stands.
    let sole = (at.y + 6.5) as usize * W as usize;
    let world = g.matter().world();
    let under = &world.cells[sole + 122..sole + 134];
    let soil = under.iter().filter(|c| c.mat == SOIL);
    assert!(soil.clone().count() > 5 && soil.clone().all(|c| c.life & LOOSE == 0));
}

/// At 6 m/s into the foot of a heap: it digs itself in and stops there.
#[test]
fn a_sled_runs_into_loose_soil() {
    let mut g = dug();
    let was = clay(&mut g);
    let body = RigidBody2D::new()
        .at(Vec2::new(72.0, 95.9))
        .with_density(600.0)
        .with_material(0.3, 0.0);
    let sled = [(-12, -4), (12, -4), (12, 1), (9, 4), (-12, 4)];
    let sled = sled.map(|(x, y)| Vec2::new(x as f32, y as f32)).to_vec();
    let id = g.add(body, CollisionShape2D::polygon(sled));
    g.step(30);
    g.tree
        .get_as_mut::<RigidBody2D>(id)
        .unwrap()
        .linear_velocity
        .x = 150.0;
    let heap = g.matter().world().cells.clone();
    let mut furthest = 0f32;
    for _ in 0..400 {
        g.step(1);
        furthest = furthest.max(g.at(id).x);
    }
    g.show(60, 70, 104, 34);
    let at = g.at(id);
    let on = |x: i32, y: i32| heap[(y * W + x) as usize].mat == SOIL;
    let (x, y) = (at.x as i32, at.y as i32);
    let through = (x - 12..x + 12).filter(|&x| on(x, y)).count();
    println!(
        "{at}: {through} px into it, furthest {furthest}, {}",
        g.body(id).is_sleeping()
    );
    assert!((5..24).contains(&through) && g.body(id).is_sleeping());
    assert!((at.y - 96.0).abs() < 3.0, "{at}");
    assert!(furthest - at.x < 1.0, "pushed back from {furthest}");
    assert_eq!(clay(&mut g), was);
}

/// The thawed edge a crate stands on is dug away: it slumps, and the crate
/// comes down with it, also when it slept.
#[test]
fn a_crate_comes_down_with_the_edge_it_stands_on() {
    let mut g = Game::new();
    g.matter().temperature = 6.0;
    g.matter().ground_temperature = 6.0;
    g.put("soil", 100, 70, 60, 30);
    let id = g.crate_at(152.0, 63.0, Vec2::splat(12.0), 600.0);
    g.step(200);
    assert!(g.body(id).is_sleeping());
    assert!((g.at(id).y - 64.0).abs() < 1.0, "{}", g.at(id));
    let soil = |g: &mut Game| {
        (g.matter().world().cells.iter())
            .filter(|c| c.mat == SOIL)
            .count()
    };
    // A spade takes the lower part of the edge from the right.
    let world = g.matter().world();
    world.dig_circle(160.0, 84.0, 12.0, false);
    g.water = g.counted();
    let was = soil(&mut g);
    g.step(3000);
    g.show(96, 60, 80, 42);
    let at = g.at(id);
    println!(
        "{at}, turned {}",
        g.body(id).transform.rotation.to_degrees()
    );
    assert!(at.y > 72.0, "it hangs: {at}");
    assert_eq!(soil(&mut g), was);
    assert!(g.body(id).is_sleeping());
}

/// 40 x 6 of `name` dropped on a plank: what lies on it after a while.
fn poured_on_a_plank(name: &str, degrees: f32) -> usize {
    let mut g = Game::new();
    g.matter().temperature = 6.0;
    g.matter().ground_temperature = 6.0;
    g.plank(128.0, 60.0, degrees);
    g.step(1);
    let world = g.matter().world();
    let mut poured = 0;
    for x in (112..=144).step_by(4) {
        poured += world.pour_circle(x as f32, 24.0, 4.0, stuff(name).unwrap());
    }
    g.water = g.counted();
    g.step(1500);
    g.show(90, 30, 76, 70);
    let kinds: &[&str] = if name == "ash" {
        &["ash", "wet ash"]
    } else {
        &["soil", "loose soil"]
    };
    assert!(g.count(1, 1, W - 2, 98, kinds) as u32 <= poured);
    // Over the heap on the ground under it.
    let on = g.count(98, 30, 60, 54, kinds);
    println!("{name} at {degrees}: {on} of {poured}");
    assert_eq!(g.matter().world().stats.moved, 0, "it comes to rest");
    on
}

#[test]
fn soil_and_ash_lie_on_a_roof_and_slide_off_a_steep_one() {
    for name in ["loose soil", "ash"] {
        let (flat, slanted, steep) = (
            poured_on_a_plank(name, 0.0),
            poured_on_a_plank(name, 20.0),
            poured_on_a_plank(name, 55.0),
        );
        assert!(flat > 150, "{name}: {flat}");
        assert!(slanted > 100, "{name}: {slanted}");
        assert!(steep < 12, "{name}: {steep}");
    }
}

/// A lump of frozen soil falls on a crate, does not hold it down when it is
/// pushed away from under it, and falls to the ground then.
#[test]
fn a_frozen_lump_falls_on_a_crate() {
    let mut g = Game::new();
    g.matter().temperature = -6.0;
    g.matter().ground_temperature = -6.0;
    let id = g.crate_at(128.0, 93.0, Vec2::new(24.0, 12.0), 600.0);
    g.step(60);
    g.put("clay", 124, 60, 7, 5);
    let lump = |g: &mut Game| {
        let world = g.matter().world();
        let at = (0..W * 128).filter(|p| {
            world
                .look(p % W, p / W)
                .is_some_and(|l| l.layer == Some("clay"))
        });
        let rows: Vec<i32> = at.map(|p| p / W).collect();
        (rows.len(), rows.iter().copied().max().unwrap())
    };
    g.step(500);
    g.show(108, 76, 40, 28);
    assert_eq!(lump(&mut g), (35, 87), "on the crate");
    let at = g.at(id);
    assert!(
        (at.y - 94.0).abs() < 0.5 && g.body(id).is_sleeping(),
        "{at}"
    );
    for _ in 0..60 {
        let body = g.tree.get_as_mut::<RigidBody2D>(id).unwrap();
        body.sleeping = false;
        body.linear_velocity.x = 60.0;
        g.step(1);
    }
    g.step(600);
    g.show(108, 76, 80, 28);
    assert!(g.at(id).x > 170.0, "{}", g.at(id));
    assert_eq!(lump(&mut g), (35, 99), "on the ground");
}

/// What falls on ice lies on it, and through it a body still loads the ice.
#[test]
fn a_lump_and_a_loaded_crate_on_ice() {
    let mut g = frozen(1);
    g.matter().ground_temperature = -8.0;
    let heard = listen(&mut g);
    g.put("clay", 90, 70, 6, 4);
    g.step(500);
    assert_eq!(g.count(90, 96, 6, 4, &["frozen soil"]), 24, "on the ice");
    assert_eq!(g.count(78, 100, 100, 1, &["ice"]), 100);
    assert!(heard.lock().unwrap().is_empty());
    // 150 kg on two pixels of soil on the ice.
    g.put("soil", 118, 98, 20, 2);
    let id = g.crate_at(128.0, 91.0, Vec2::splat(12.0), 600.0);
    g.step(400);
    g.show(76, 84, 104, 24);
    let heard = heard.lock().unwrap().clone();
    assert!(heard.contains(&("break", id)), "{heard:?}");
}
