//! Questions to the physics (ADR-165): who is at a place and what a circle
//! or a box meets on its way, for every kind of body.

use crate::common::Harness;
use ember_core::math::Rect;
use ember_matter::stuff;
use ember_scene::{
    Area2D, ChunkedTileMap, CollisionShape2D, KinematicBody2D, Matter2D, Node, Node2D, NodeContext,
    NodeId, NodeName, NodeTree, QueryOptions, RigidBody2D, StaticBody2D, TileMap, TileSet,
};
use ember_servers::physics::RayHit;
use ember_servers::{CollisionMask, PhysicsServer, PhysicsShape};
use glam::Vec2;
use std::sync::{Arc, Mutex};

type Question = Box<dyn FnOnce(&mut NodeContext) + Send + Sync>;

/// Asks once, in `process`: after the physics step.
#[derive(ember_macros::Node, Default)]
#[class_name = "Asker"]
struct Asker {
    name: String,
    ask: Option<Question>,
}

impl Node for Asker {
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        if let Some(ask) = self.ask.take() {
            ask(ctx);
        }
    }
}

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    asker: NodeId,
}

fn all() -> QueryOptions {
    QueryOptions::default()
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

impl World {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let asker = tree.insert(Asker::default());
        tree.attach(asker, root).unwrap();
        Self {
            tree,
            h: Harness::new(),
            root,
            asker,
        }
    }

    fn add(&mut self, parent: NodeId, node: impl Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    /// `node` with a square of `side`.
    fn square(&mut self, node: impl Node, side: f32) -> NodeId {
        let id = self.add(self.root, node);
        self.add(id, CollisionShape2D::rect(Vec2::splat(side)));
        id
    }

    fn step(&mut self) {
        self.tree.physics_process(&mut self.h.servers(), 1.0 / 60.0);
    }

    fn ask<R: Send + 'static>(
        &mut self,
        question: impl FnOnce(&mut NodeContext) -> R + Send + Sync + 'static,
    ) -> R {
        let said = Arc::new(Mutex::new(None));
        let to = said.clone();
        self.tree.get_as_mut::<Asker>(self.asker).unwrap().ask = Some(Box::new(move |ctx| {
            *to.lock().unwrap() = Some(question(ctx))
        }));
        self.tree.process(&mut self.h.servers(), 1.0 / 60.0);
        said.lock().unwrap().take().unwrap()
    }

    fn circle(&mut self, at: Vec2, radius: f32, options: QueryOptions) -> Vec<NodeId> {
        self.ask(move |ctx| ctx.in_circle(at, radius, &options))
    }

    fn cast_rect(
        &mut self,
        from: Vec2,
        to: Vec2,
        size: Vec2,
        options: QueryOptions,
    ) -> Option<(RayHit, Option<NodeId>)> {
        self.ask(move |ctx| ctx.cast_rect(from, to, size, &options))
    }
}

/// A tile of 10 pixels at each `#`.
fn tiles(rows: &[&str]) -> TileMap {
    let set = TileSet::from_ron("(tiles: [(symbol: '#')])").unwrap();
    let mut map = TileMap::from_rows(rows, Vec2::splat(10.0)).with_tile_set(Arc::new(set));
    map.collision_layer = 1;
    map
}

/// Every kind answers, all five ways, on its own layer only.
#[test]
fn every_kind_of_body_answers() {
    type Make = fn(&mut World) -> NodeId;
    // Each fills (-10, -10) to (10, 10).
    let kinds: [(&str, Make); 6] = [
        ("static", |w| w.square(StaticBody2D::new(), 20.0)),
        ("kinematic", |w| w.square(KinematicBody2D::new(), 20.0)),
        ("rigid", |w| {
            let mut body = RigidBody2D::new();
            body.gravity_scale = 0.0;
            w.square(body, 20.0)
        }),
        ("tiles", |w| {
            let mut map = tiles(&["##", "##"]);
            map.transform.position = Vec2::splat(-10.0);
            w.add(w.root, map)
        }),
        ("chunks", |w| {
            let set = TileSet::from_ron("(tiles: [(symbol: '#')])").unwrap();
            let mut map = ChunkedTileMap::new(Vec2::splat(10.0), 4).with_tile_set(Arc::new(set));
            map.collision_layer = 1;
            map.update_view(Rect::new(-40.0, -40.0, 80.0, 80.0));
            map.finish_generating();
            map.fill_rect(-1, -1, 2, 2, Some('#'));
            w.add(w.root, map)
        }),
        ("matter", |w| {
            let mut node = Matter2D::new();
            node.size = v(128.0, 128.0);
            node.transform_mut().unwrap().position = Vec2::splat(-64.0);
            let id = w.add(w.root, node);
            let matter = w.tree.get_as_mut::<Matter2D>(id).unwrap();
            matter
                .world()
                .fill_rect(54, 54, 20, 20, stuff("stone").unwrap());
            id
        }),
    ];
    for (name, make) in kinds {
        let mut w = World::new();
        let id = make(&mut w);
        w.step();
        let found = w.ask(move |ctx| {
            let (o, turned) = (all(), all().turned(45.0));
            let size = v(20.0, 2.0);
            [
                ctx.at_point(v(-3.0, 4.0), &o),
                ctx.in_circle(v(0.0, 14.0), 5.0, &o),
                ctx.in_rect(v(0.0, 14.0), Vec2::splat(10.0), &o),
                // It points at the corner, and turned away from it does not.
                ctx.in_rect(v(16.0, 16.0), size, &turned),
                ctx.at_point(v(-3.0, 12.0), &o),
                ctx.in_circle(v(0.0, 16.0), 5.0, &o),
                ctx.in_rect(v(0.0, 16.0), Vec2::splat(10.0), &o),
                ctx.in_rect(v(16.0, 16.0), size, &all().turned(-45.0)),
                ctx.in_circle(Vec2::ZERO, 5.0, &all().with_mask(2)),
                ctx.in_circle(Vec2::ZERO, 5.0, &all().without(id)),
            ]
        });
        let here = [id];
        for (i, list) in found.iter().enumerate() {
            let want = if i < 4 { &here[..] } else { &[] };
            assert_eq!(list, want, "{name}: question {i}");
        }
        let (round, flat, slanted, ray, others) = w.ask(move |ctx| {
            let (from, to) = (v(-30.0, 2.0), v(30.0, 2.0));
            let size = Vec2::splat(8.0);
            (
                ctx.cast_circle(from, to, 4.0, &all()),
                ctx.cast_rect(from, to, size, &all()),
                ctx.cast_rect(from, to, size, &all().turned(45.0)),
                ctx.ray(from, to, u32::MAX),
                [
                    ctx.cast_circle(from, to, 4.0, &all().with_mask(2)),
                    ctx.cast_circle(from, to, 4.0, &all().without(id)),
                    // Short of it, and past it.
                    ctx.cast_circle(from, v(-14.1, 2.0), 4.0, &all()),
                    ctx.cast_rect(v(-30.0, 14.1), v(30.0, 14.1), size, &all()),
                ],
            )
        });
        let reach = 4.0 * 2f32.sqrt();
        for (hit, far) in [
            (round, 16.0),
            (flat, 16.0),
            (slanted, 20.0 - reach),
            (ray, 20.0),
        ] {
            let (hit, node) = hit.unwrap_or_else(|| panic!("{name}: nothing at {far}"));
            assert_eq!(node, Some(id), "{name}");
            assert!((hit.distance - far).abs() < 1e-2, "{name}: {far}: {hit:?}");
            assert!(
                (hit.normal - Vec2::NEG_X).length() < 1e-3,
                "{name}: {hit:?}"
            );
            assert!((hit.point.x + 10.0).abs() < 1e-2, "{name}: {hit:?}");
            assert!((hit.point.y - 2.0).abs() <= 4.0, "{name}: {hit:?}");
        }
        for (i, hit) in others.iter().enumerate() {
            assert!(hit.is_none(), "{name}: cast {i}: {hit:?}");
        }
    }
}

#[test]
fn each_node_is_listed_once_in_tree_order() {
    let mut w = World::new();
    // Made in one order, in the tree in another.
    let late = w.tree.insert(StaticBody2D::new());
    let map = w.add(w.root, tiles(&["#.#", "###"]));
    let body = w.square(KinematicBody2D::new().at(v(15.0, 5.0)), 10.0);
    w.add(body, CollisionShape2D::circle(6.0));
    let area = w.square(Area2D::new().at(v(15.0, 5.0)), 10.0);
    w.tree.attach(late, w.root).unwrap();
    w.add(late, CollisionShape2D::circle(30.0));
    w.step();
    let at = v(15.0, 8.0);
    assert_eq!(w.circle(at, 20.0, all()), [map, body, late]);
    let with = w.circle(at, 20.0, all().with_areas());
    assert_eq!(with, [map, body, area, late]);
    assert_eq!(w.circle(at, 20.0, all().with_areas()), with);
}

#[test]
fn areas_answer_when_asked_by_their_layer() {
    let mut w = World::new();
    let mut area = Area2D::new().at(v(40.0, 0.0));
    area.collision_layer = 4;
    // Asked about, whether it monitors or not.
    area.monitoring = false;
    let area = w.square(area, 20.0);
    let wall = w.square(StaticBody2D::new().at(v(80.0, 0.0)), 20.0);
    w.step();
    let at = v(40.0, 0.0);
    assert!(w.circle(at, 3.0, all()).is_empty());
    assert_eq!(w.circle(at, 3.0, all().with_areas()), [area]);
    assert!(
        w.circle(at, 3.0, all().with_areas().with_mask(1))
            .is_empty()
    );
    let (size, to) = (Vec2::splat(10.0), v(100.0, 0.0));
    let (hit, node) = w.cast_rect(Vec2::ZERO, to, size, all()).unwrap();
    assert_eq!((hit.distance, node), (65.0, Some(wall)));
    let options = all().with_areas();
    let (hit, node) = w.cast_rect(Vec2::ZERO, to, size, options).unwrap();
    assert_eq!((hit.distance, node), (25.0, Some(area)));
}

/// A cast that starts in something meets it there, and one that starts
/// against it only when it goes into it: on tiles and on matter too.
#[test]
fn a_cast_from_inside_and_one_from_the_floor() {
    for matter in [false, true] {
        let mut w = World::new();
        let floor = if matter {
            let mut node = Matter2D::new();
            node.size = v(128.0, 64.0);
            let id = w.add(w.root, node);
            let world = w.tree.get_as_mut::<Matter2D>(id).unwrap().world();
            world.fill_rect(1, 20, 126, 42, stuff("stone").unwrap());
            id
        } else {
            let row = "#".repeat(12);
            let air = ".".repeat(12);
            w.add(w.root, tiles(&[&air, &air, &row, &row, &row]))
        };
        w.step();
        let size = Vec2::splat(10.0);
        // Deep in it, where no edge is near.
        let (hit, node) = w
            .cast_rect(v(50.0, 40.0), v(90.0, 40.0), size, all())
            .unwrap();
        assert_eq!((hit.distance, node), (0.0, Some(floor)));
        assert_eq!((hit.point, hit.normal), (v(50.0, 40.0), Vec2::NEG_X));
        // Going nowhere: whether there is room.
        let here = v(50.0, 40.0);
        assert!(w.cast_rect(here, here, size, all()).is_some());
        // Along the floor, a hair in it as what fell on it is.
        let on = v(20.0, 15.0005);
        assert!(w.cast_rect(on, v(100.0, 15.0005), size, all()).is_none());
        assert!(w.cast_rect(on, on, size, all()).is_none());
        assert!(w.cast_rect(on, v(20.0, 2.0), size, all()).is_none());
        let (hit, _) = w.cast_rect(on, v(23.0, 40.0), size, all()).unwrap();
        assert!(hit.distance < 1e-3 && hit.normal == Vec2::NEG_Y, "{hit:?}");
        // Down a shaft as wide as it, dug in the floor.
        if matter {
            let world = w.tree.get_as_mut::<Matter2D>(floor).unwrap().world();
            world.fill_rect(60, 20, 10, 20, stuff("air").unwrap());
        } else {
            let map = w.tree.get_as_mut::<TileMap>(floor).unwrap();
            map.place(6, 2, None);
            map.place(6, 3, None);
        }
        w.step();
        let (hit, _) = w
            .cast_rect(v(65.0, 5.0), v(65.0, 60.0), size, all())
            .unwrap();
        assert!((hit.distance - 30.0).abs() < 1e-3, "{matter}: {hit:?}");
        let wide = v(10.5, 10.0);
        let (hit, _) = w
            .cast_rect(v(65.0, 5.0), v(65.0, 60.0), wide, all())
            .unwrap();
        assert!((hit.distance - 10.0).abs() < 1e-3, "{matter}: {hit:?}");
    }
}

/// A cast over matter, looked at part by part, finds what one look at all
/// of it does; the node is turned and scaled.
#[test]
fn a_long_cast_over_matter_finds_the_first_pixel() {
    let mut w = World::new();
    let mut node = Matter2D::new();
    node.size = v(320.0, 128.0);
    let t = node.transform_mut().unwrap();
    (t.position, t.rotation, t.scale) = (v(30.0, -20.0), 0.5, v(2.0, 1.5));
    let id = w.add(w.root, node);
    let world = w.tree.get_as_mut::<Matter2D>(id).unwrap().world();
    world.fill_rect(300, 60, 4, 4, stuff("stone").unwrap());
    w.step();
    let global = w.tree.global_transform(id);
    // From inside, and from far outside to the wall round the box.
    for (start, met) in [(6.0, 300.0), (-500.0, 0.0)] {
        let [from, to, edge] = [start, 900.0, met].map(|x| global.transform_point2(v(x, 62.0)));
        let (hit, _) = w
            .ask(move |ctx| ctx.cast_circle(from, to, 3.0, &all()))
            .unwrap();
        assert!((hit.point - edge).length() < 0.1, "{hit:?}, not {edge}");
        assert!((hit.distance - (edge.distance(from) - 3.0)).abs() < 0.1);
    }
}

#[test]
fn answers_are_where_the_last_step_left_them() {
    let mut w = World::new();
    let body = w.square(StaticBody2D::new(), 10.0);
    let area = w.square(Area2D::new(), 10.0);
    w.step();
    let both = all().with_areas();
    w.tree
        .get_as_mut::<StaticBody2D>(body)
        .unwrap()
        .transform
        .position = v(100.0, 0.0);
    w.tree
        .get_as_mut::<Area2D>(area)
        .unwrap()
        .transform
        .position = v(100.0, 0.0);
    assert_eq!(w.circle(Vec2::ZERO, 1.0, both), [body, area]);
    w.step();
    assert!(w.circle(Vec2::ZERO, 1.0, both).is_empty());
    assert_eq!(w.circle(v(100.0, 0.0), 1.0, both), [body, area]);
    // Freed since: no answer, though no step ran.
    w.tree.remove(body);
    w.tree.remove(area);
    assert!(w.circle(v(100.0, 0.0), 1.0, both).is_empty());
    assert!(
        w.cast_rect(Vec2::ZERO, v(200.0, 0.0), Vec2::ONE, both)
            .is_none()
    );
}

/// A game's own shape is no node: a cast meets it as a ray does, and no list
/// has it.
#[test]
fn a_shape_the_game_registered_stops_a_cast() {
    let mut w = World::new();
    let wall = PhysicsShape::Circle { radius: 5.0 };
    w.h.physics.register(wall, v(50.0, 0.0), CollisionMask::ALL);
    w.step();
    assert!(w.circle(v(50.0, 0.0), 10.0, all()).is_empty());
    let hit = w.cast_rect(Vec2::ZERO, v(100.0, 0.0), Vec2::splat(2.0), all());
    let (hit, node) = hit.unwrap();
    assert!(
        (hit.distance - 44.0).abs() < 1e-3 && node.is_none(),
        "{hit:?}"
    );
}

#[test]
fn odd_sizes_and_places_neither_panic_nor_hang() {
    let mut w = World::new();
    let body = w.square(StaticBody2D::new().at(v(20.0, 20.0)), 10.0);
    let area = w.square(Area2D::new().at(v(20.0, 20.0)), 10.0);
    let map = w.add(w.root, tiles(&["###", "###"]));
    let mut node = Matter2D::new();
    node.size = v(64.0, 64.0);
    let matter = w.add(w.root, node);
    let world = w.tree.get_as_mut::<Matter2D>(matter).unwrap().world();
    world.fill_rect(1, 20, 62, 43, stuff("stone").unwrap());
    w.step();
    let at = v(20.0, 20.0);
    let odd = [
        0.0,
        -5.0,
        1e-20,
        1e20,
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    w.ask(move |ctx| {
        for a in odd {
            for b in odd {
                let o = all().with_areas().turned(b);
                let p = v(a, b);
                let _ = ctx.at_point(p, &o);
                let _ = ctx.in_circle(at, a, &o);
                let _ = ctx.in_circle(p, b, &o);
                let _ = ctx.in_rect(at, p, &o);
                let _ = ctx.in_rect(p, p, &o);
                for (from, to) in [(at, p), (p, at), (p, v(b, a))] {
                    let _ = ctx.cast_circle(from, to, a, &o);
                    let _ = ctx.cast_rect(from, to, p, &o);
                }
            }
        }
    });
    let everyone = [body, area, map, matter];
    let with = all().with_areas();
    for far in [1e20, f32::INFINITY] {
        assert_eq!(w.circle(at, far, with), everyone, "{far}");
    }
    assert_eq!(w.circle(at, -5.0, with), w.circle(at, 5.0, with));
    // The map's edge counts for a point, as for a circle.
    assert_eq!(w.circle(at, 0.0, all()), [body, map, matter]);
    assert!(w.circle(at, f32::NAN, with).is_empty());
    // A point that goes is a ray.
    let (hit, node) = w.cast_rect(v(20.0, -50.0), at, Vec2::ZERO, all()).unwrap();
    assert!(
        (hit.distance - 50.0).abs() < 1e-3 && node == Some(map),
        "{hit:?}"
    );
    // To the end of the numbers.
    let (hit, node) = w
        .cast_rect(v(50.0, -50.0), v(50.0, 1e30), Vec2::ONE, all())
        .unwrap();
    assert!(
        (hit.distance - 69.5).abs() < 0.1 && node == Some(matter),
        "{hit:?}"
    );
}
