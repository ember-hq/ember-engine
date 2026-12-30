//! A `Matter2D` that scrolls (ADR-153): the box follows a walker over ground
//! a handler fills in, and nothing in the world moves with it.

mod common;
#[path = "../../ember-matter/tests/valley/mod.rs"]
mod valley;

use common::Harness;
use ember_core::{Color, Image, Variant};
use ember_matter::{BLOCK, Happening, mats::*, stuff};
use ember_scene::{
    CarvableSprite, CollisionShape2D, KinematicBody2D, Matter2D, MatterEvent, MatterNeeded, Node,
    Node2D, NodeContext, NodeId, NodeName, NodeTree, RigidBody2D, StaticBody2D,
};
use ember_servers::RecordedCall;
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;
/// Where the matter's node is, so its space is not the world's.
const NODE: Vec2 = Vec2::new(40.0, -24.0);

/// Fills the valley's ground, moves the walker and casts a line.
#[derive(ember_macros::Node, Default)]
#[class_name = "Game"]
struct Game {
    name: String,
    matter: Option<NodeId>,
    hero: Option<NodeId>,
    speed: f32,
    /// A line down at this world x: the row it met.
    line: Option<f32>,
    met: f32,
    /// Milliseconds spent in the handler that fills.
    filling: f64,
    /// What it heard, and where in the world.
    heard: Vec<(Happening, Vec2)>,
}

impl Node for Game {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let Some(matter) = self.matter else { return };
        let me = ctx.current_id();
        ctx.connect::<MatterEvent>(matter, move |ctx, s| {
            let heard = (s.kind, s.at);
            if let Some(game) = ctx.tree().get_as_mut::<Game>(me) {
                game.heard.push(heard);
            }
        });
        ctx.connect::<MatterNeeded>(matter, move |ctx, s| {
            let start = std::time::Instant::now();
            let (from, size) = ((s.at - NODE).as_ivec2(), s.size.as_ivec2());
            let Some(m) = ctx.tree().get_as_mut::<Matter2D>(matter) else {
                return;
            };
            let corner = m.corner().as_ivec2();
            let world = m.world();
            for x in from.x..from.x + size.x {
                // Whole columns: only the part asked for takes them.
                for y in corner.y..corner.y + world.h as i32 {
                    if let Some((mat, mass)) = valley::at(x, y) {
                        let cell = world.cell_of(ember_matter::Stuff {
                            mat,
                            mass,
                            degrees: None,
                            life: 0,
                        });
                        world.put((x - corner.x) as usize, (y - corner.y) as usize, cell);
                    }
                }
            }
            if let Some(game) = ctx.tree().get_as_mut::<Game>(me) {
                game.filling += start.elapsed().as_secs_f64() * 1e3;
            }
        });
    }
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        if let Some(id) = self.hero {
            if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(id) {
                b.velocity = Vec2::new(self.speed, b.velocity.y + 520.0 * dt);
            }
            ctx.move_and_slide(id);
        }
        if let Some(x) = self.line {
            let hit = ctx.ray(Vec2::new(x, -2000.0), Vec2::new(x, 2000.0), 1);
            self.met = hit.map_or(f32::NAN, |(h, _)| h.point.y);
        }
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

struct Play {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    game: NodeId,
    matter: NodeId,
    hero: NodeId,
    /// One that is run before the matter, and one after it.
    loaders: [NodeId; 2],
}

impl Play {
    fn new(x: f32, edits: Option<Variant>) -> Play {
        Self::sized(x, edits, Vec2::new(512.0, 384.0))
    }
    fn sized(x: f32, edits: Option<Variant>, size: Vec2) -> Play {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let mut node = Matter2D::new();
        node.size = size;
        node.scrolls = true;
        node.follow = "../Hero".into();
        node.transform_mut().unwrap().position = NODE;
        if let Some(edits) = edits {
            assert!(node.set_property("edits", &edits));
        }
        let loaders = [(); 2].map(|()| tree.insert(Loader::default()));
        tree.attach(loaders[0], root).unwrap();
        let matter = tree.insert(node);
        tree.attach(matter, root).unwrap();
        tree.attach(loaders[1], root).unwrap();
        let mut body = KinematicBody2D::new().at(Vec2::new(x, Self::surface(x) - 14.0));
        body.set_name("Hero".into());
        let hero = tree.insert(body);
        tree.attach(hero, root).unwrap();
        let shape = tree.insert(CollisionShape2D::capsule(4.0, 24.0));
        tree.attach(shape, hero).unwrap();
        let game = tree.insert(Game {
            matter: Some(matter),
            hero: Some(hero),
            ..Game::default()
        });
        tree.attach(game, root).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Play {
            tree,
            h,
            root,
            game,
            matter,
            hero,
            loaders,
        }
    }
    /// A trunk with a limb every 12 pixels, 26,000 pixels in all, that holds
    /// matter back but not the walker.
    fn tree_at(&mut self, x: f32) {
        let mut picture = Image::new(160, 440);
        for y in 0..440 {
            for x in 0..160u32 {
                if y % 12 < 4 && y < 380 || x.abs_diff(80) < 6 {
                    picture.set_pixel(x, y, Color::WHITE);
                }
            }
        }
        let mut wood = CarvableSprite::new("a.png");
        let paths = wood.paths_to_load().unwrap();
        wood.load_images(paths, [Some(picture), None, None, None, None]);
        let mut body = StaticBody2D::new().at(Vec2::new(x, Self::surface(x) - 200.0));
        body.collision_layer = 2;
        let body = self.tree.insert(body);
        self.tree.attach(body, self.root).unwrap();
        let wood = self.tree.insert(wood);
        self.tree.attach(wood, body).unwrap();
        self.matter().collision_mask = 2;
    }
    /// The world y of the snow where nobody was.
    fn surface(x: f32) -> f32 {
        let x = (x - NODE.x) as i32;
        let top = (0..).find(|&y| valley::at(x, y).is_some()).unwrap();
        top as f32 + NODE.y
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    fn game(&mut self) -> &mut Game {
        self.tree.get_as_mut::<Game>(self.game).unwrap()
    }
    fn hero(&self) -> Vec2 {
        self.tree.global_transform(self.hero).translation
    }
    fn step(&mut self) {
        self.tree.physics_process(&mut self.h.servers(), DT);
    }
    /// Carries the walker somewhere, as fast as a sled goes downhill.
    fn carry(&mut self, to: f32) {
        let mut x = self.hero().x;
        while x != to {
            x += (to - x).clamp(-6.0, 6.0);
            let hero = self.tree.get_as_mut::<KinematicBody2D>(self.hero).unwrap();
            hero.transform.position = Vec2::new(x, Self::surface(x) - 14.0);
            hero.velocity = Vec2::ZERO;
            self.step();
        }
    }
    /// Digs at a world place.
    fn dig(&mut self, at: Vec2, r: f32) {
        let p = at - NODE - self.matter().corner();
        self.matter().world().dig_circle(p.x, p.y, r, true);
    }
    /// How many pixels of the disc are open.
    fn open(&mut self, at: Vec2, r: i32) -> usize {
        let p = (at - NODE - self.matter().corner()).as_ivec2();
        let w = self.matter().world();
        (-r..=r)
            .flat_map(|dx| (-r..=r).map(move |dy| (dx, dy)))
            .filter(|(dx, dy)| dx * dx + dy * dy < r * r)
            .filter(|(dx, dy)| {
                let i = (p.y + dy) as usize * w.w + (p.x + dx) as usize;
                open(w.cells[i].mat)
            })
            .count()
    }
}

/// Ten moves of the box under a walker, and it is as if nothing moved: its
/// height goes on smoothly, it stays on the floor, and has ground from the
/// first step on.
#[test]
fn a_walker_crosses_ten_moves_without_a_jump() {
    let mut p = Play::new(150.0, None);
    p.step();
    let at = p.hero();
    for _ in 0..30 {
        p.step();
    }
    assert!((p.hero().y - at.y).abs() < 8.0, "{at} {}", p.hero());
    p.game().speed = 45.0;
    let (mut moves, mut was, mut corner) = (0, p.hero(), p.matter().corner());
    let mut most: f32 = 0.0;
    let mut steps = 0;
    while moves < 10 {
        p.step();
        let (now, to) = (p.hero(), p.matter().corner());
        let floor = p.tree.get_as::<KinematicBody2D>(p.hero).unwrap();
        assert!(floor.is_on_floor(), "in the air at {now}");
        // The step of a move, and the one after it: no more than others.
        let rise = (now.y - was.y).abs();
        assert!(rise < 1.6, "{rise} pixels at {now}, box at {to}");
        assert!((now.x - was.x - 0.75).abs() < 0.6, "{was} {now}");
        if to != corner {
            moves += 1;
            most = most.max(rise);
        }
        (was, corner) = (now, to);
        steps += 1;
        assert!(steps < 3000, "{moves} moves");
    }
    println!("at most {most} pixels up or down in the step of a move");
    // It stands where the ground is, far from where the box began.
    assert!((p.hero().y + 12.0 - Play::surface(p.hero().x)).abs() < 8.0);
}

#[test]
fn a_hole_at_500_is_there_after_3000_pixels_and_after_a_save() {
    let mut p = Play::new(500.0, None);
    for _ in 0..20 {
        p.step();
    }
    let hole = Vec2::new(560.0, Play::surface(560.0) + 14.0);
    p.dig(hole, 12.0);
    // Snow slides in, and lies.
    for _ in 0..400 {
        p.step();
    }
    let was = p.open(hole, 12);
    assert!(was > 100, "{was}");
    p.carry(3500.0);
    assert!(p.matter().corner().x > 3000.0);
    let saved = p.matter().get_property("edits").unwrap();
    p.carry(500.0);
    p.step();
    let back = p.open(hole, 12);
    assert!(was.abs_diff(back) < 20, "{was}, then {back}");
    // The line of a ray goes down into it, box moved or not.
    p.game().line = Some(560.0);
    p.step();
    let met = p.game().met;
    assert!(met > hole.y - 8.0, "{met} in the hole at {hole}");

    // Another run of the game, given the save.
    let Variant::Map(blocks) = &saved else {
        panic!("{saved:?}")
    };
    assert!(blocks.len() < 80, "only what was changed: {}", blocks.len());
    let mut p = Play::new(3500.0, Some(saved));
    p.step();
    assert!(p.matter().corner().x > 3000.0);
    p.carry(500.0);
    p.step();
    let loaded = p.open(hole, 12);
    assert!(
        was.abs_diff(loaded) < 20,
        "{was}, then {loaded} from a save"
    );
    let nonsense = Variant::Map([("clock".to_string(), Variant::Int(3))].into());
    assert!(!p.matter().set_property("edits", &nonsense));
    assert!(was.abs_diff(p.open(hole, 12)) < 20, "and is still there");
}

/// A crate left behind lies where it was, on the ground it had.
#[test]
fn a_crate_out_of_the_box_does_not_fall() {
    let mut p = Play::new(300.0, None);
    let at = Vec2::new(262.0, Play::surface(262.0) - 10.0);
    let id = p.tree.insert(RigidBody2D::new().at(at));
    p.tree.attach(id, p.root).unwrap();
    let shape = p.tree.insert(CollisionShape2D::rect(Vec2::splat(12.0)));
    p.tree.attach(shape, id).unwrap();
    for _ in 0..200 {
        p.step();
    }
    let lies = p.tree.global_transform(id).translation;
    assert!((lies - at).length() < 14.0, "{at} {lies}");
    p.carry(2000.0);
    for _ in 0..200 {
        p.step();
    }
    let now = p.tree.global_transform(id).translation;
    assert!((lies - now).length() < 0.5, "{lies} {now}");
    p.carry(300.0);
    for _ in 0..60 {
        p.step();
    }
    let now = p.tree.global_transform(id).translation;
    assert!((lies - now).length() < 1.5, "{lies} {now}");
}

/// The picture: a move sends the new blocks only, and every pixel is drawn
/// where it was.
#[test]
fn the_picture_stays_and_little_of_it_is_sent() {
    let mut p = Play::new(700.0, None);
    p.tree.process(&mut p.h.servers(), DT);
    let mut moved = 0;
    for _ in 0..20 {
        let (x, corner) = (p.hero().x + 40.0, p.matter().corner());
        p.carry(x);
        let blocks = (p.matter().corner() - corner).abs() / BLOCK as f32;
        let before = p.h.render.calls().len();
        p.tree.process(&mut p.h.servers(), DT);
        let sent: u32 = p.h.render.calls()[before..]
            .iter()
            .map(|c| match c {
                RecordedCall::UpdateTexture(_, [_, _, w, h]) => w * h,
                RecordedCall::CreateTexture(_) => panic!("a new texture"),
                _ => 0,
            })
            .sum();
        if blocks == Vec2::new(1.0, 0.0) {
            moved += 1;
            assert!(sent < 512 * 384 / 2, "{sent} pixels sent");
        }
    }
    assert!(moved > 5, "{moved}");
    p.h.render.clear_calls();
    p.tree
        .draw(&mut ember_scene::DrawContext::new(&mut p.h.render));
    let corner = p.matter().corner() + NODE;
    let mut area = 0.0;
    let mut parts = 0;
    for call in p.h.render.calls() {
        if let RecordedCall::DrawSprite { dst, src, .. } = call {
            let src = src.unwrap();
            assert_eq!((dst.w, dst.h), (src.w, src.h));
            // Texture column = world column, round the ring.
            assert_eq!((dst.x - NODE.x).rem_euclid(512.0), src.x);
            assert_eq!((dst.y - NODE.y).rem_euclid(384.0), src.y);
            assert!(dst.x >= corner.x && dst.x + dst.w <= corner.x + 512.0);
            area += dst.w * dst.h;
            parts += 1;
        }
    }
    assert_eq!(area, 512.0 * 384.0);
    assert!((1..=4).contains(&parts));
}

/// A fire's lights and what happens to it are told at its own place in the
/// world, however often the box has moved; filling and catching up is told
/// to nobody.
#[test]
fn a_fire_shines_and_hisses_where_it_burns() {
    let mut p = Play::new(700.0, None);
    p.step();
    let fire = Vec2::new(760.0, Play::surface(760.0) - 24.0);
    let put = |p: &mut Play, off: Vec2, w: i32, h: i32, name: &str| {
        let at = (fire + off - NODE - p.matter().corner()).as_ivec2();
        let what = stuff(name).unwrap();
        p.matter().world().fill_rect(at.x, at.y, w, h, what)
    };
    // A stone dish of embers.
    put(&mut p, Vec2::new(-14.0, 3.0), 28, 3, "stone");
    put(&mut p, Vec2::new(-14.0, -3.0), 3, 6, "stone");
    put(&mut p, Vec2::new(11.0, -3.0), 3, 6, "stone");
    assert_eq!(put(&mut p, Vec2::new(-11.0, -3.0), 22, 6, "ember"), 132);
    let play = |p: &mut Play, n: u32| {
        for _ in 0..n {
            p.step();
            p.tree.process(&mut p.h.servers(), DT);
        }
    };
    let lights = |p: &mut Play| {
        let to = p.tree.global_transform(p.matter);
        let mut out = Vec::new();
        Node::lights(p.matter(), to, &mut out);
        out
    };
    play(&mut p, 60);
    let mut before = lights(&mut p);
    let bright = before[0].energy;

    // The box moves on each way under it: the light does not even start.
    let (mut moves, mut corner) = (0, p.matter().corner());
    for x in [900.0, 640.0, 860.0] {
        while p.hero().x != x {
            let step = p.hero().x + (x - p.hero().x).clamp(-6.0, 6.0);
            p.carry(step);
            p.tree.process(&mut p.h.servers(), DT);
            let now = lights(&mut p);
            assert_eq!(now.len(), 2, "a wide one and a small one");
            for (l, was) in now.iter().zip(&before) {
                // Over it, with the flames; a move of the box is 64 pixels.
                let off = l.center - fire;
                assert!(off.x.abs() < 6.0 && off.y.abs() < 14.0, "{off}");
                assert!((l.center - was.center).length() < 3.0, "{l:?} {was:?}");
            }
            before = now.clone();
            assert!(now[0].energy > bright * 0.6, "{now:?}, was {bright}");
            moves += (p.matter().corner() != corner) as u32;
            corner = p.matter().corner();
        }
    }
    assert!(moves >= 6, "{moves}");

    p.game().heard.clear();
    assert!(put(&mut p, Vec2::new(-6.0, -12.0), 12, 6, "water") > 60);
    play(&mut p, 40);
    let hissed: Vec<Vec2> = p.game().heard.iter().map(|h| h.1).collect();
    assert!(p.game().heard.iter().any(|h| h.0 == Happening::Hissed));
    for at in hissed {
        assert!((at - fire).length() < 30.0, "{at} for {fire}");
    }

    // Out of the box it lights nothing.
    p.carry(2600.0);
    play(&mut p, 90);
    assert!(lights(&mut p).is_empty());

    // New ground and slept ground, there and back: not a word of either.
    let mut p = Play::new(700.0, None);
    play(&mut p, 300);
    p.game().heard.clear();
    p.carry(3000.0);
    p.carry(700.0);
    let heard = &p.game().heard;
    assert!(heard.is_empty(), "{:?}", &heard[..heard.len().min(5)]);
}

/// A game that loads in its own step, before the matter's or after it: nothing
/// falls into ground that is asked for but not there yet.
#[test]
fn a_load_in_the_middle_of_a_step_leaves_no_gap() {
    let mut p = Play::new(700.0, None);
    p.game().speed = 60.0;
    for _ in 0..600 {
        p.step();
    }
    let look = |p: &mut Play| {
        let w = p.matter().world();
        let solid = |i: usize| !open(w.cells[i].mat);
        let hanging = (w.w..w.cells.len() - w.w)
            .filter(|&i| solid(i) && !solid(i + w.w))
            .count();
        let lies: Vec<Option<usize>> = (0..w.w as i32).map(|x| w.surface(x)).collect();
        (hanging, lies)
    };
    p.game().speed = 0.0;
    for _ in 0..60 {
        p.step();
    }
    let (hanging, lies) = look(&mut p);
    for loader in p.loaders {
        let matter = p.matter;
        p.tree.get_as_mut::<Loader>(loader).unwrap().matter = Some(matter);
        for steps in [2, 5, 60] {
            for _ in 0..steps {
                p.step();
            }
            assert!(!p.matter().world().waits());
            let now = look(&mut p);
            assert!(now.0 <= hanging, "{} hang, {hanging} before", now.0);
            let sunk = lies.iter().zip(&now.1).filter(|(a, b)| a != b).count();
            assert!(sunk < 30, "{sunk} columns moved after {steps}");
        }
    }
}

/// With tinted snow the shader looks up over the seam of the picture: each
/// row of the box is shown once, from a part that has the rows above it.
#[test]
fn tinted_snow_has_no_line_at_the_seam() {
    let mut p = Play::new(700.0, None);
    p.matter().snow_shade = ember_core::Color::rgb(0.8, 0.8, 1.0);
    let mut split = 0;
    for x in [900.0, 1500.0, 2100.0, 2700.0] {
        p.carry(x);
        p.tree.process(&mut p.h.servers(), DT);
        p.h.render.clear_calls();
        p.tree
            .draw(&mut ember_scene::DrawContext::new(&mut p.h.render));
        let corner = p.matter().corner() + NODE;
        let mut shown = vec![0; 512 * 384];
        let mut parts = Vec::new();
        for call in p.h.render.calls() {
            let RecordedCall::DrawSpriteMaterial {
                dst, src, values, ..
            } = call
            else {
                continue;
            };
            let src = src.unwrap();
            assert_eq!((src.y, src.h, dst.h), (0.0, 384.0, 384.0));
            let rows = values[1][3];
            let seen = |v: f32| {
                if rows >= 2.0 {
                    v >= rows - 2.0
                } else {
                    rows <= 0.0 && v < -rows
                }
            };
            for row in (0..384).filter(|r| seen((*r as f32 + 0.5) / 384.0)) {
                let y = dst.y + row as f32 - corner.y;
                assert!((0.0..384.0).contains(&y), "row {row} out of the box");
                // The texture's row is the world's, round the ring.
                assert_eq!((y + corner.y - NODE.y).rem_euclid(384.0), row as f32);
                for i in 0..dst.w as usize {
                    shown[y as usize * 512 + (dst.x - corner.x) as usize + i] += 1;
                }
            }
            parts.push(rows);
        }
        assert!(shown.iter().all(|n| *n == 1), "{parts:?}");
        split += parts.iter().any(|r| *r <= 0.0) as u32;
    }
    assert!(split > 0, "the seam was in the box");
}

/// While a part is filled nothing else can be changed, and a box with walls
/// asks for nothing.
#[test]
fn filling_a_part_changes_no_other() {
    let mut p = Play::new(700.0, None);
    p.step();
    let snow = p.matter().world().count(SNOW);
    p.matter().world().begin_fill([0; 4]);
    let put = p
        .matter()
        .world()
        .fill_rect(0, 0, 512, 384, stuff("stone").unwrap());
    p.matter().world().end_fill([0; 4]);
    assert_eq!(put, 0);
    assert_eq!(p.matter().world().count(SNOW), snow);
    p.matter().scrolls = false;
    assert!(p.matter().world().wanted().is_empty());
    assert_eq!(p.matter().corner(), Vec2::ZERO);
}

/// What a step and the picture cost while the walker walks and the box moves.
/// `cargo test -p ember-scene --release --test matter_window -- --ignored --nocapture`
#[test]
#[ignore = "a measure, not a check"]
fn how_long_a_scrolling_yard_takes() {
    for (name, snow, speed, trees) in [
        ("settled, stands", 0.0, 0.0, 0),
        ("settled, runs", 0.0, 170.0, 0),
        ("in a wood, runs", 0.0, 170.0, 60),
        ("blizzard, stands", 1.0, 0.0, 0),
        ("blizzard, runs", 1.0, 170.0, 0),
    ] {
        let mut p = Play::sized(150.0, None, Vec2::new(1024.0, 512.0));
        for i in 0..trees {
            p.tree_at(-600.0 + 90.0 * i as f32);
        }
        p.matter().snowfall = snow;
        p.matter().wind = snow * 0.5;
        for _ in 0..600 {
            p.step();
            p.tree.process(&mut p.h.servers(), DT);
        }
        p.game().speed = speed;
        let (mut still, mut moves) = (Vec::new(), Vec::new());
        for _ in 0..1200 {
            let corner = p.matter().corner();
            p.game().filling = 0.0;
            let start = std::time::Instant::now();
            p.step();
            p.tree.process(&mut p.h.servers(), DT);
            // Without the game's own filling.
            let took = start.elapsed().as_secs_f64() * 1e3 - p.game().filling;
            p.h.render.clear_calls();
            if p.matter().corner() == corner {
                still.push(took);
            } else {
                moves.push(took);
            }
        }
        for (what, mut times) in [("a frame", still), ("a frame with a move", moves)] {
            times.sort_by(f64::total_cmp);
            if let Some(most) = times.last() {
                let mean = times.iter().sum::<f64>() / times.len() as f64;
                println!(
                    "{name:18} {what:20} mean {mean:.2} ms, most {most:.2} ({})",
                    times.len()
                );
            }
        }
    }
}
