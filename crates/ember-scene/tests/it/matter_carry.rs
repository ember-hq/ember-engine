//! Bodies that hold matter back in a `Matter2D` that scrolls (ADR-153): a log
//! on a pond, a crate in deep snow and the snow on a roof do not notice that
//! the box moves, and are there when it comes back.

use crate::common;

use common::Harness;
use ember_core::Variant;
use ember_matter::{mats::*, stuff};
use ember_scene::{
    CollisionShape2D, Matter2D, MatterNeeded, Node, Node2D, NodeContext, NodeId, NodeName,
    NodeTree, PhysicsSettings, RigidBody2D, StaticBody2D,
};
use glam::{IVec2, Vec2};

const DT: f32 = 1.0 / 60.0;
/// Where the matter's node is, so its space is not the world's.
const NODE: Vec2 = Vec2::new(40.0, -24.0);
/// The ground's top row; the pond's bed and its banks. In the matter's space.
const TOP: i32 = 200;
const BED: i32 = 224;
const POND: std::ops::Range<i32> = 200..320;
const LOG: Vec2 = Vec2::new(260.0, 190.0);
const ROOF: Vec2 = Vec2::new(420.0, 160.0);
const CRATE: Vec2 = Vec2::new(345.0, 150.0);

/// Fills in flat frozen ground with a pond in it.
#[derive(ember_macros::Node, Default)]
#[class_name = "Filler"]
struct Filler {
    name: String,
    matter: Option<NodeId>,
}

impl Node for Filler {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let Some(matter) = self.matter else { return };
        ctx.connect::<MatterNeeded>(matter, move |ctx, s| {
            let at = (s.at - NODE).as_ivec2();
            let Some(m) = ctx.tree().get_as_mut::<Matter2D>(matter) else {
                return;
            };
            let corner = m.corner().as_ivec2();
            let world = m.world();
            for x in at.x..at.x + s.size.x as i32 {
                let (x0, y0) = (x - corner.x, -corner.y);
                let wet = POND.contains(&x);
                let top = if wet { BED } else { TOP };
                world.fill_rect(x0, y0 + top, 1, 400, stuff("soil").unwrap());
                if wet {
                    world.fill_rect(x0, y0 + TOP + 2, 1, BED - TOP - 2, stuff("water").unwrap());
                }
            }
        });
    }
}

/// Saves and loads in its step, once.
#[derive(ember_macros::Node, Default)]
#[class_name = "Loader"]
struct Loader {
    name: String,
    matter: Option<NodeId>,
}

impl Node for Loader {
    fn physics_process(&mut self, _: f32, ctx: &mut NodeContext) {
        let matter = self.matter.take();
        if let Some(m) = matter.and_then(|m| ctx.tree().get_as_mut::<Matter2D>(m)) {
            let saved = m.get_property("edits").unwrap();
            assert!(m.set_property("edits", &saved));
        }
    }
}

struct Yard {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    matter: NodeId,
    hero: NodeId,
    log: NodeId,
    roof: NodeId,
    /// In 12 pixels of snow.
    box_: NodeId,
    /// Run before the matter.
    loader: NodeId,
}

impl Yard {
    fn new(edits: Option<Variant>, log: Vec2, crate_at: Vec2) -> Yard {
        let mut tree = NodeTree::with_root(Node2D::default());
        tree.set_physics_settings(PhysicsSettings {
            pixels_per_metre: 24.0,
            ..PhysicsSettings::default()
        });
        let root = tree.root().unwrap();
        let mut node = Matter2D::new();
        node.size = Vec2::new(640.0, 384.0);
        node.scrolls = true;
        node.follow = "../Hero".into();
        node.collision_mask = 1;
        node.temperature = -1.0;
        node.frost_depth = 400.0;
        // The pond stays open for the length of a test.
        node.water_speed = 0.01;
        node.transform_mut().unwrap().position = NODE;
        if let Some(edits) = edits {
            assert!(node.set_property("edits", &edits));
        }
        let loader = tree.insert(Loader::default());
        tree.attach(loader, root).unwrap();
        let matter = tree.insert(node);
        tree.attach(matter, root).unwrap();
        let mut hero = Node2D::default();
        hero.set_name("Hero".into());
        hero.transform.position = Vec2::new(340.0, 190.0) + NODE;
        let hero = tree.insert(hero);
        tree.attach(hero, root).unwrap();
        let filler = tree.insert(Filler {
            matter: Some(matter),
            ..Filler::default()
        });
        tree.attach(filler, root).unwrap();
        let mut y = Yard {
            tree,
            h: Harness::new(),
            root,
            matter,
            hero,
            log: NodeId::default(),
            roof: NodeId::default(),
            box_: NodeId::default(),
            loader,
        };
        let log = RigidBody2D::new().at(log + NODE).with_density(600.0);
        y.log = y.add(log, Vec2::new(40.0, 8.0));
        y.roof = y.add(StaticBody2D::new().at(ROOF + NODE), Vec2::new(60.0, 6.0));
        let lies = RigidBody2D::new().at(crate_at + NODE).with_density(500.0);
        y.box_ = y.add(lies, Vec2::new(16.0, 16.0));
        y.tree.flush(&mut y.h.servers());
        y
    }
    /// With 40 x 6 of snow on the roof, and all of it at rest.
    fn settled() -> Yard {
        let mut y = Yard::new(None, LOG, CRATE);
        y.step(2);
        y.put("snow", IVec2::new(400, 140), IVec2::new(40, 6));
        y.put("snow", IVec2::new(325, TOP - 12), IVec2::new(40, 12));
        y.step(900);
        assert!(y.asleep(), "the log floats and the crate lies");
        assert!(y.roof_snow() > 200, "{}", y.roof_snow());
        y
    }
    fn add(&mut self, body: impl Node, size: Vec2) -> NodeId {
        let id = self.tree.insert(body);
        self.tree.attach(id, self.root).unwrap();
        let shape = self.tree.insert(CollisionShape2D::rect(size));
        self.tree.attach(shape, id).unwrap();
        id
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    fn put(&mut self, name: &str, at: IVec2, size: IVec2) {
        let p = at - self.matter().corner().as_ivec2();
        let world = self.matter().world();
        world.fill_rect(p.x, p.y, size.x, size.y, stuff(name).unwrap());
    }
    /// All the water and snow over the ground.
    fn water(&mut self) -> u32 {
        let corner = self.matter().corner().as_ivec2();
        let w = self.matter().world();
        (100..BED - 1)
            .flat_map(|y| (POND.start - 20..500).map(move |x| IVec2::new(x, y) - corner))
            .map(|p| w.cells[p.y as usize * w.w + p.x as usize])
            .filter(|c| c.mat >= SNOW)
            .map(|c| c.mass as u32)
            .sum()
    }
    fn at(&self) -> Vec2 {
        self.tree.global_transform(self.log).translation - NODE
    }
    fn crate_at(&self) -> Vec2 {
        self.tree.global_transform(self.box_).translation - NODE
    }
    fn asleep(&self) -> bool {
        let sleeps = |id| self.tree.get_as::<RigidBody2D>(id).unwrap().sleeping;
        sleeps(self.log) && sleeps(self.box_)
    }
    fn step(&mut self, n: usize) {
        for _ in 0..n {
            self.tree.physics_process(&mut self.h.servers(), DT);
        }
    }
    /// Takes the box somewhere at once: by `by` pixels.
    fn go(&mut self, by: Vec2) {
        let hero = self.tree.get_as_mut::<Node2D>(self.hero).unwrap();
        hero.transform.position += by;
    }
    /// What is at a place of the world; `None` outside the box.
    fn mat(&mut self, x: i32, y: i32) -> Option<u8> {
        let p = IVec2::new(x, y) - self.matter().corner().as_ivec2();
        let w = self.matter().world();
        let inside = p.cmpge(IVec2::ZERO).all() && p.x < w.w as i32 && p.y < w.h as i32;
        inside.then(|| w.cells[p.y as usize * w.w + p.x as usize].mat)
    }
    /// The materials round the log and on the roof.
    fn picture(&mut self) -> Vec<Option<u8>> {
        let part = |x: std::ops::Range<i32>, y: std::ops::Range<i32>| {
            y.flat_map(move |y| x.clone().map(move |x| (x, y)))
        };
        part(198..370, 180..230)
            .chain(part(370..470, 135..TOP))
            .map(|(x, y)| self.mat(x, y))
            .collect()
    }
    fn snow_in(&mut self, x: std::ops::Range<i32>, y: std::ops::Range<i32>) -> usize {
        y.flat_map(|y| x.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| matches!(self.mat(x, y), Some(SNOW | PACKED)))
            .count()
    }
    fn roof_snow(&mut self) -> usize {
        self.snow_in(388..452, 120..157)
    }
    /// The cells that are a body are those the bodies say they are on.
    fn bodies_are_where_they_say(&mut self) {
        let keys = [self.log, self.roof, self.box_].map(slotmap_key);
        let w = self.matter().world();
        for y in 0..w.h {
            for x in 0..w.w {
                let on = |k: &u64| w.covers(*k).is_some_and(|c| c.has(x as i32, y as i32));
                let is = w.cells[y * w.w + x].mat == BODY;
                assert_eq!(is, keys.iter().any(on), "at {x}, {y}");
            }
        }
    }
}

fn slotmap_key(id: NodeId) -> u64 {
    use slotmap::Key;
    id.data().as_ffi()
}

#[test]
fn a_log_on_a_pond_and_snow_on_a_roof_do_not_notice_a_move() {
    let mut y = Yard::settled();
    let (at, was, water) = ([y.at(), y.crate_at()], y.picture(), y.water());
    let mut moves = 0;
    for by in [
        Vec2::new(70.0, 0.0),
        Vec2::new(0.0, -70.0),
        Vec2::new(-140.0, 0.0),
        Vec2::new(0.0, 70.0),
        Vec2::new(70.0, 0.0),
    ] {
        let corner = y.matter().corner();
        y.go(by);
        for _ in 0..40 {
            y.step(1);
            assert_eq!([y.at(), y.crate_at()], at);
            assert!(y.asleep(), "it woke, going {by}");
        }
        moves += (y.matter().corner() != corner) as u32;
        y.bodies_are_where_they_say();
        assert!(y.picture() == was, "other matter, going {by}");
        assert_eq!(y.water(), water);
    }
    assert_eq!(moves, 5);
    // The counts moved too: nothing is left of bodies that go.
    for id in [y.log, y.roof, y.box_] {
        y.tree.remove(id);
    }
    y.step(300);
    assert_eq!(y.matter().world().count(BODY), 0);
    assert_eq!(y.matter().world().bodies(), 0);
    assert_eq!(y.roof_snow(), 0);
    assert_eq!(y.water(), water);
}

#[test]
fn bodies_left_behind_are_there_when_the_box_is_back() {
    let mut y = Yard::settled();
    let (at, was, water) = ([y.at(), y.crate_at()], y.picture(), y.water());
    // Out by steps, so the edge of the box passes over both.
    for _ in 0..12 {
        y.go(Vec2::new(70.0, 0.0));
        y.step(30);
        y.bodies_are_where_they_say();
        assert!(y.asleep());
    }
    assert_eq!(y.matter().world().count(BODY), 0, "all are out of it");
    y.step(300);
    for _ in 0..12 {
        y.go(Vec2::new(-70.0, 0.0));
        y.step(30);
        y.bodies_are_where_they_say();
    }
    y.step(200);
    // The snow round the crate settled a little: it may turn in its sleep.
    assert_eq!(y.at(), at[0]);
    assert!((y.crate_at() - at[1]).length() < 0.01);
    assert!(y.asleep());
    let now = y.picture();
    let other = now.iter().zip(&was).filter(|(a, b)| a != b).count();
    println!("{other} of {} pixels are another matter", was.len());
    assert!(other < 60, "{other}");
    assert_eq!(y.water(), water);
}

#[test]
fn a_log_floats_on_where_the_box_left_it() {
    let still = Yard::settled().at();
    // It has just come to the water, and moves.
    let mut y = Yard::new(None, LOG, CRATE);
    y.step(60);
    assert!(!y.asleep());
    y.go(Vec2::new(3000.0, 0.0));
    y.step(900);
    let away = y.at();
    println!("{still} beside the box, {away} out of it");
    // The pond was still in waves when it was last seen.
    assert!((away.y - still.y).abs() < 3.0);
    assert!(y.asleep());
    y.go(Vec2::new(-3000.0, 0.0));
    y.step(1500);
    y.bodies_are_where_they_say();
    assert!((y.at().y - still.y).abs() < 1.0, "{}", y.at());
    assert!(y.asleep());
}

#[test]
fn a_roof_taken_away_meanwhile_leaves_no_snow_in_the_air() {
    // Back at once, too, when what left is not packed yet.
    for away in [1, 100] {
        let mut y = Yard::settled();
        y.go(Vec2::new(3000.0, 0.0));
        y.step(away);
        let roof = y.roof;
        y.tree.remove(roof);
        y.go(Vec2::new(-3000.0, 0.0));
        y.step(400);
        assert_eq!(y.roof_snow(), 0);
        assert!(y.snow_in(370..470, 180..TOP) > 100);
        let log = slotmap_key(y.log);
        let w = y.matter().world();
        let drawn = w.covers(log).unwrap().soles().len();
        assert!(drawn >= 40 && w.count(BODY) < 41 * 10 + 17 * 17, "no roof");
    }
}

#[test]
fn snow_that_fell_meanwhile_lies_on_the_roof() {
    let snowed = |away: f32| {
        let mut y = Yard::settled();
        y.go(Vec2::new(away, 0.0));
        y.step(10);
        y.matter().snowfall = 0.5;
        y.step(1000);
        y.matter().snowfall = 0.0;
        y.go(Vec2::new(-away, 0.0));
        y.step(200);
        (y.roof_snow(), y.snow_in(395..445, 164..TOP))
    };
    let (there, away) = (snowed(0.0), snowed(3000.0));
    println!("on the roof and under it: {there:?} beside it, {away:?} away");
    assert!(away.0 > 240 + 60, "{}", away.0);
    assert!(away.1 <= there.1 + 20, "{}", away.1);
}

/// A save has no bodies in it: they draw themselves again, and the snow is
/// still on the roof and the log on the water.
#[test]
fn a_loaded_yard_is_the_one_that_was_saved() {
    let mut y = Yard::settled();
    let (at, lay, was) = (y.at(), y.crate_at(), y.picture());
    let edits = y.matter().get_property("edits").unwrap();
    let mut y = Yard::new(Some(edits), at, lay);
    y.step(3);
    y.bodies_are_where_they_say();
    let now = y.picture();
    let other = now.iter().zip(&was).filter(|(a, b)| a != b).count();
    println!("{other} of {} pixels are another matter", was.len());
    assert!(other < 60, "{other}");
    y.step(1500);
    assert!((y.at() - at).length() < 1.0, "{} {at}", y.at());
    assert!((y.crate_at() - lay).length() < 1.0);
    assert!(y.asleep());
    assert!(y.roof_snow() > 200, "{}", y.roof_snow());
}

/// A script loads in its step, just before the matter's own.
#[test]
fn snow_does_not_fall_through_the_roof_of_a_box_loaded_in_mid_step() {
    let mut y = Yard::new(None, LOG, CRATE);
    y.matter().scrolls = false;
    y.step(2);
    y.put("snow", IVec2::new(400, 140), IVec2::new(40, 6));
    y.step(600);
    let roof = |y: &mut Yard| -> Vec<Option<u8>> {
        let row = |y| (385..455).map(move |x| (x, y));
        let cells: Vec<(i32, i32)> = (130..163).flat_map(row).collect();
        cells.into_iter().map(|(x, at)| y.mat(x, at)).collect()
    };
    let was = roof(&mut y);
    let matter = Some(y.matter);
    y.tree.get_as_mut::<Loader>(y.loader).unwrap().matter = matter;
    y.step(2);
    assert!(y.tree.get_as::<Loader>(y.loader).unwrap().matter.is_none());
    assert!(y.roof_snow() > 200);
    assert!(roof(&mut y) == was);
}

/// A wood of standing trees is no change to save; a sled's track is.
#[test]
fn only_a_body_that_moves_makes_a_change() {
    let blocks = |y: &mut Yard| match y.matter().get_property("edits").unwrap() {
        Variant::Map(m) => m.len() - 1,
        _ => 0,
    };
    let mut y = Yard::new(None, LOG, CRATE);
    y.step(2);
    let first = blocks(&mut y);
    // Half in the pond, half in the bank.
    for x in [210.0, 300.0] {
        let post = StaticBody2D::new().at(Vec2::new(x, 210.0) + NODE);
        y.add(post, Vec2::new(4.0, 40.0));
    }
    y.step(2);
    assert_eq!(blocks(&mut y), first);
    y.step(600);
    assert!(blocks(&mut y) > first, "the log pushed water");
}
