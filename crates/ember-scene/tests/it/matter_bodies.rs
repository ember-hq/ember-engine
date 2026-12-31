//! Bodies on a `Matter2D` (ADR-153, M2): they stand on what lies, walk over
//! small steps without shaking, stop at walls, print the snow, and matter
//! with no body near it has no collision.

use crate::common;

use common::Harness;
use ember_core::{Color, Image};
use ember_matter::{mats::*, stuff};
use ember_scene::{
    Area2D, CarvableSprite, CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext,
    NodeId, NodeName, NodeTree, RigidBody2D,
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
    /// The walker of radius `R`, grown up: 24 high, felt as a box.
    fn grow(&mut self, id: NodeId) {
        let shape = self.tree.children(id)[0];
        let shape = self.tree.get_as_mut::<CollisionShape2D>(shape).unwrap();
        *shape = CollisionShape2D::capsule(R, 24.0).at(Vec2::new(0.0, R - 12.0));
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
    println!(
        "{}",
        sunk.iter()
            .map(|s| if *s { '#' } else { '.' })
            .collect::<String>()
    );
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

/// Goes at `speed` for `n` steps; how far it rose and went. While it rises
/// it is on the floor, and its soles never go down.
fn wade(g: &mut Game, id: NodeId, speed: f32, n: usize) -> (f32, f32) {
    let slips = if g.matter().world().count(SNOW) > 0 {
        2.0
    } else {
        0.0
    };
    let start = g.at(id);
    let mut sole = g.sole(id);
    let mut top = sole;
    for i in 0..n {
        let on_floor = g.walk(id, speed);
        let now = g.sole(id);
        assert!(on_floor, "in the air at step {i}, {}", g.at(id));
        assert!(sole - now < 2.05, "a pop at step {i}: {sole} to {now}");
        // Up to the edge; past it the ground may go down again.
        if (g.at(id).x - start.x).abs() < 12.0 {
            // Loose snow may slip from under it.
            assert!(now < top + slips + 0.05, "down at step {i}: {top} to {now}");
            top = top.min(now);
        }
        sole = now;
    }
    (start.y - g.at(id).y, (g.at(id).x - start.x).abs())
}

/// A hollow 16 wide with sides `deep` high, of `name`, and a walker in it.
fn hollow(name: &str, deep: i32) -> (Game, NodeId) {
    let mut g = Game::new();
    g.put(name, 1, 80 - deep, 254, deep);
    g.put("air", 92, 80 - deep, 16, deep);
    let id = g.walker(100.0, 75.9);
    for _ in 0..3 {
        g.walk(id, 0.0);
    }
    (g, id)
}

#[test]
fn it_wades_out_of_a_hollow_both_ways() {
    for (name, tall) in [
        ("packed snow", false),
        ("packed snow", true),
        ("snow", false),
        ("snow", true),
        ("stone", false),
        ("stone", true),
    ] {
        for deep in 4..=8 {
            for speed in [45.0, -45.0] {
                let (mut g, id) = hollow(name, deep);
                if tall {
                    g.grow(id);
                }
                let (rose, went) = wade(&mut g, id, speed, 60);
                println!("{name} {deep}: rose {rose}, went {went}");
                assert!(rose > deep as f32 - 1.6, "{name} {deep}: {rose}");
                assert!(went > 20.0, "{name} {deep}: {went}");
            }
        }
    }
}

#[test]
fn a_higher_edge_is_a_wall() {
    for (name, deep) in [
        ("packed snow", 10),
        ("stone", 10),
        ("stone", 14),
        ("stone", 40),
    ] {
        for (speed, tall) in [(45.0, false), (-45.0, false), (45.0, true)] {
            let (mut g, id) = hollow(name, deep);
            if tall {
                g.grow(id);
            }
            let (rose, went) = wade(&mut g, id, speed, 200);
            assert!(rose < 0.1 && went < 5.0, "{name} {deep}: {rose} {went}");
        }
    }
    // As high as it is told to.
    let (mut g, id) = hollow("stone", 10);
    let body = g.tree.get_as_mut::<KinematicBody2D>(id).unwrap();
    body.matter_wade_height = 11.0;
    assert!(wade(&mut g, id, 45.0, 60).0 > 9.0);
    let (mut g, id) = hollow("stone", 5);
    let body = g.tree.get_as_mut::<KinematicBody2D>(id).unwrap();
    body.matter_wade_height = 0.0;
    assert!(wade(&mut g, id, 45.0, 60).0 < 0.1);
}

/// No room over the edge: a beam 6 px above it.
#[test]
fn it_does_not_wade_where_it_has_no_room() {
    let (mut g, id) = hollow("stone", 6);
    g.put("stone", 108, 60, 40, 8);
    let (rose, went) = wade(&mut g, id, 45.0, 120);
    assert!(rose < 0.1 && went < 5.0, "{rose} {went}");
}

/// It wades slower through snow than over stone.
#[test]
fn snow_is_slower_than_stone() {
    let steps = |name| {
        let (mut g, id) = hollow(name, 8);
        let start = g.sole(id);
        (1..200)
            .find(|_| {
                g.walk(id, 45.0);
                start - g.sole(id) > 6.0
            })
            .unwrap()
    };
    let (snow, stone) = (steps("packed snow"), steps("stone"));
    assert!(snow >= stone + 2, "{snow} and {stone} steps");
}

/// Pushing at a side too steep to walk up: still, on the floor, for as long
/// as it pushes.
#[test]
fn it_does_not_tremble_at_a_steep_side() {
    // 55, 58, 60, 62, 65 and 79 degrees.
    let slopes = [1.43f32, 1.6, 1.73, 1.88, 2.14, 5.0];
    for (steep, tall) in slopes.iter().flat_map(|s| [(s, false), (s, true)]) {
        let name = if tall { "a man" } else { "a ball" };
        let mut g = Game::new();
        for x in 80..250 {
            let high = (((x - 79) as f32 * steep) as i32).min(70);
            g.put("stone", x, 80 - high, 1, high);
        }
        let id = g.walker(60.0, 75.9);
        if tall {
            g.grow(id);
        }
        for _ in 0..60 {
            g.walk(id, 60.0);
        }
        let (mut low, mut high) = (g.at(id), g.at(id));
        let mut air = 0;
        for _ in 0..300 {
            air += u32::from(!g.walk(id, 60.0));
            (low, high) = (low.min(g.at(id)), high.max(g.at(id)));
        }
        let moves = high - low;
        let sole = g.sole(id);
        println!("{name} {steep}: sole {sole}, moves {moves}, {air} in the air");
        assert!(
            moves.max_element() < 0.05 && air == 0,
            "{name} {steep}: {moves} {air}"
        );
        assert!(sole > 74.0, "{name} {steep}: climbs to {sole}");
    }
}

/// Down a slope its feet stay on the ground.
#[test]
fn it_walks_down_a_slope_without_hops() {
    let mut g = Game::new();
    for x in 1..180 {
        g.put("stone", x, 30 + x.max(100) - 100, 1, 50);
    }
    let id = g.walker(80.0, 20.0);
    for _ in 0..30 {
        g.walk(id, 0.0);
    }
    for i in 0..80 {
        assert!(g.walk(id, 60.0), "in the air at step {i}, {}", g.at(id));
    }
    assert!(g.sole(id) > 75.0, "{}", g.sole(id));
}

/// A trunk 60 pixels long with twigs 12 long above and below it falls flat:
/// the trunk lies on the ground, the twigs under it broke and left litter,
/// those above are whole.
#[test]
fn a_fallen_trunk_lies_on_the_ground_and_its_twigs_snap() {
    let fell = |ground: &str| {
        let mut g = Game::new();
        g.put(ground, 1, 80, 254, 47);
        let (mut all, mut core) = (Image::new(60, 28), Image::new(60, 28));
        for x in 0..60 {
            for y in 0..28 {
                let trunk = (12..16).contains(&y);
                if trunk || x % 6 == 0 {
                    all.set_pixel(x, y, Color::WHITE);
                }
                if trunk {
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
        let mut body = RigidBody2D::new().at(Vec2::new(120.0, 50.0));
        body.density = 100.0;
        let id = g.tree.insert(body);
        g.tree.attach(id, g.root).unwrap();
        let wood = g.tree.insert(wood);
        g.tree.attach(wood, id).unwrap();
        for _ in 0..240 {
            g.tree.process(&mut g.h.servers(), DT);
            g.step(1);
        }
        let bottom = g.at(id).y + 2.0;
        let left = g.tree.get_as::<CarvableSprite>(wood).unwrap();
        let (above, below) = (
            left.count_solid(0, 0, 60, 12),
            left.count_solid(0, 16, 60, 12),
        );
        let litter = g.matter().world().count(WOOD);
        (bottom, above, below, litter)
    };
    let (bottom, above, below, litter) = fell("soil");
    assert!((78.0..81.0).contains(&bottom), "the trunk lies: {bottom}");
    assert_eq!(above, 120, "the twigs above are whole");
    assert!(below < 25, "the twigs below broke: {below}");
    // Ten twigs straight down: never two pixels of litter on each other.
    assert!((3..=10).contains(&litter), "and left litter: {litter}");
    assert_eq!(
        fell("soil"),
        (bottom, above, below, litter),
        "the same again"
    );
}

/// A heap of dug soil is ground: soil falling on a walker does not lift him,
/// and he walks up the heap it makes and down again.
#[test]
fn a_walker_goes_over_a_heap_of_poured_soil() {
    let mut node = Matter2D::new();
    node.size = Vec2::new(256.0, 128.0);
    node.temperature = 6.0;
    let mut g = Game::with(node);
    for _ in 0..40 {
        let soil = stuff("soil").unwrap();
        g.matter().world().pour_circle(130.0, 40.0, 3.0, soil);
        g.step(8);
    }
    g.step(400);
    let id = g.walker(60.0, 70.0);
    g.grow(id);
    for _ in 0..60 {
        g.walk(id, 0.0);
    }
    let (mut highest, mut air) = (g.sole(id), 0);
    for _ in 0..240 {
        air += u32::from(!g.walk(id, 45.0));
        highest = highest.min(g.sole(id));
    }
    println!("up to {highest}, {air} steps in the air");
    assert!(highest < 72.0, "he went up: {highest}");
    assert!(g.at(id).x > 200.0, "and over: {}", g.at(id).x);
    assert!(air < 10, "{air}");
}
