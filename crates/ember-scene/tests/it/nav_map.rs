//! `NavMap2D` in a tree (ADR-165): what blocks it, when it reads the scene
//! again, and the ways it gives. How ways are found is tested where that is
//! done, in `src/nav`.

use crate::common::Harness;
use ember_core::math::Rect;
use ember_core::rng::Rng;
use ember_matter::stuff;
use ember_scene::{
    Area2D, ChunkedTileMap, CollisionShape2D, Diagonals, KinematicBody2D, Matter2D, NavMap2D,
    NavMode, Node, Node2D, NodeContext, NodeId, NodeName, NodeTree, QueryOptions, RigidBody2D,
    StaticBody2D, TileMap, TileSet,
};
use glam::Vec2;
use std::sync::{Arc, Mutex};

type Question = Box<dyn FnOnce(&mut NodeContext) + Send + Sync>;

/// Asks once, in `ready` or in `process`.
#[derive(ember_macros::Node, Default)]
#[class_name = "Asker"]
struct Asker {
    name: String,
    ask: Option<Question>,
}

impl Node for Asker {
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.process(0.0, ctx);
    }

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
    map: NodeId,
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn grid(size: Vec2, cell: f32, radius: f32) -> NavMap2D {
    let mut map = NavMap2D::new();
    (map.size, map.cell_size, map.agent_radius) = (size, cell, radius);
    map
}

fn mesh(size: Vec2, radius: f32) -> NavMap2D {
    let mut map = grid(size, 0.0, radius);
    map.mode = NavMode::Mesh;
    map
}

fn length(way: &[Vec2]) -> f32 {
    way.windows(2).map(|w| w[0].distance(w[1])).sum()
}

impl World {
    fn new(map: NavMap2D) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let map = tree.insert(map);
        tree.attach(map, root).unwrap();
        Self {
            tree,
            h: Harness::new(),
            root,
            map,
        }
    }

    fn add(&mut self, parent: NodeId, node: impl Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    /// A wall of `size` round `at`.
    fn wall(&mut self, at: Vec2, size: Vec2) -> NodeId {
        let id = self.add(self.root, StaticBody2D::new().at(at));
        self.add(id, CollisionShape2D::rect(size));
        id
    }

    fn step(&mut self) {
        self.tree.physics_process(&mut self.h.servers(), 1.0 / 60.0);
    }

    fn map(&mut self) -> &mut NavMap2D {
        self.tree.get_as_mut(self.map).unwrap()
    }

    fn ask<R: Send + 'static>(
        &mut self,
        question: impl FnOnce(&mut NodeContext) -> R + Send + Sync + 'static,
    ) -> R {
        let said = Arc::new(Mutex::new(None));
        let to = said.clone();
        let asker = Asker {
            ask: Some(Box::new(move |ctx| {
                *to.lock().unwrap() = Some(question(ctx))
            })),
            ..Asker::default()
        };
        self.add(self.root, asker);
        self.tree.flush(&mut self.h.servers());
        said.lock().unwrap().take().unwrap()
    }
}

fn tiles(rows: &[&str]) -> TileMap {
    let set = TileSet::from_ron("(tiles: [(symbol: '#')])").unwrap();
    let mut map = TileMap::from_rows(rows, Vec2::splat(10.0)).with_tile_set(Arc::new(set));
    map.collision_layer = 1;
    map
}

/// A cell is blocked where a question to the physics finds something, for
/// every kind of body, and a mesh ends where the grid does.
#[test]
fn what_the_physics_meets_blocks() {
    type Make = fn(&mut World);
    let kinds: [(&str, Make); 8] = [
        ("static", |w| {
            w.wall(v(61.0, 52.0), v(33.0, 20.0));
        }),
        ("circle", |w| {
            let id = w.add(w.root, StaticBody2D::new().at(v(61.0, 52.0)));
            w.add(id, CollisionShape2D::circle(21.0));
        }),
        ("rigid", |w| {
            let mut body = RigidBody2D::new().at(v(61.0, 52.0));
            body.gravity_scale = 0.0;
            body.transform.rotation = 0.5;
            let id = w.add(w.root, body);
            w.add(id, CollisionShape2D::rect(v(50.0, 10.0)));
        }),
        ("tiles", |w| {
            let mut map = tiles(&["##.#", "...#", "#..#"]);
            map.transform.position = v(33.0, 27.0);
            w.add(w.root, map);
        }),
        ("chunks", |w| {
            let set = TileSet::from_ron("(tiles: [(symbol: '#')])").unwrap();
            let mut map = ChunkedTileMap::new(Vec2::splat(10.0), 4).with_tile_set(Arc::new(set));
            map.collision_layer = 1;
            map.update_view(Rect::new(0.0, 0.0, 120.0, 120.0));
            map.finish_generating();
            map.fill_rect(3, 4, 5, 2, Some('#'));
            w.add(w.root, map);
        }),
        ("matter", |w| heap(w, 0.0)),
        ("turned matter", |w| heap(w, 0.3)),
        ("nothing", |_| {}),
    ];
    for (kind, make) in kinds {
        for radius in [1.0f32, 7.0] {
            let mut w = World::new(grid(Vec2::splat(120.0), 6.0, radius));
            make(&mut w);
            w.step();
            let map = w.map;
            let (mut wrong, blocked) = w.ask(move |ctx| {
                let (mut wrong, mut blocked) = (Vec::new(), 0);
                for i in 0..400 {
                    let at = v((i % 20) as f32, (i / 20) as f32) * 6.0 + 3.0;
                    let met = ctx.in_circle(at, radius - 0.01, &QueryOptions::default());
                    let free = ctx.nav_map(map).unwrap().can_walk(at);
                    blocked += usize::from(!free);
                    if free != met.is_empty() {
                        wrong.push(at);
                    }
                }
                (wrong, blocked)
            });
            assert_eq!(wrong, [], "{kind} {radius}");
            assert_eq!(blocked > 5, kind != "nothing", "{kind} {radius}: {blocked}");
            // The mesh: free places keep clear of it, and the rest is not
            // free but near.
            w.map().mode = NavMode::Mesh;
            w.map().refresh();
            let matter = kind.contains("matter");
            wrong = w.ask(move |ctx| {
                let mut wrong = Vec::new();
                for i in 0..3600 {
                    let at = v((i % 60) as f32, (i / 60) as f32) * 2.0 + 0.7;
                    let free = ctx.nav_map(map).unwrap().can_walk(at);
                    let met = |r: f32| !ctx.in_circle(at, r, &QueryOptions::default()).is_empty();
                    // Round corners are cut a tenth further out, and matter
                    // comes in squares of 8.
                    let more = if matter { 12.0 } else { 2.5 };
                    if free && met(radius - 0.05) || !free && !met(radius * 1.1 + more) {
                        wrong.push(at);
                    }
                }
                wrong
            });
            assert_eq!(wrong, [], "{kind} {radius}, mesh");
        }
    }
}

/// A box of matter with a heap of stone in it, turned by `turn`.
fn heap(w: &mut World, turn: f32) {
    let mut node = Matter2D::new();
    node.size = v(128.0, 128.0);
    node.transform_mut().unwrap().rotation = turn;
    let id = w.add(w.root, node);
    let world = w.tree.get_as_mut::<Matter2D>(id).unwrap().world();
    let stone = stuff("stone").unwrap();
    for x in 30..75 {
        let high = 10 + (x - 30) / 2;
        world.fill_rect(x, 90 - high, 1, high, stone);
    }
}

/// Areas, bodies that walk, disabled shapes and other layers do not block.
#[test]
fn what_does_not_block() {
    let mut w = World::new(grid(Vec2::splat(64.0), 16.0, 8.0));
    let at = Vec2::splat(32.0);
    let root = w.root;
    for body in 0..4 {
        let id = match body {
            0 => w.add(root, Area2D::new().at(at)),
            1 => w.add(root, KinematicBody2D::new().at(at)),
            2 => w.add(root, StaticBody2D::new().at(at)),
            _ => {
                let mut wall = StaticBody2D::new().at(at);
                wall.collision_layer = 2;
                w.add(root, wall)
            }
        };
        let mut shape = CollisionShape2D::rect(Vec2::splat(20.0));
        shape.disabled = body == 2;
        w.add(id, shape);
    }
    w.step();
    assert!(w.map().can_walk(at));
    // The mask says which layers do; the map learns it from `refresh`.
    w.map().collision_mask = 2;
    w.step();
    assert!(w.map().can_walk(at));
    w.map().refresh();
    w.step();
    assert!(!w.map().can_walk(at));
}

/// A body just as wide as a gap fits through it.
#[test]
fn a_gap_as_wide_as_the_body_is_a_way() {
    for map in [grid(v(96.0, 48.0), 16.0, 8.0), mesh(v(96.0, 48.0), 8.0)] {
        let mut w = World::new(map);
        w.wall(v(40.0, 8.0), Vec2::splat(16.0));
        let other = w.wall(v(40.0, 40.0), Vec2::splat(16.0));
        w.step();
        let (a, b) = (v(8.0, 24.0), v(88.0, 24.0));
        assert_eq!(w.map().path(a, b), Some(vec![a, b]));
        w.tree
            .get_as_mut::<StaticBody2D>(other)
            .unwrap()
            .transform
            .position
            .y = 39.0;
        w.map().refresh();
        w.step();
        assert_eq!(w.map().path(a, b), None);
    }
}

/// In `ready`, before any physics step, the map knows the scene; a wall put
/// up counts after `refresh`, and only then; what a callback moves counts in
/// it at once.
#[test]
fn it_reads_the_scene_when_it_is_first_asked_and_when_told() {
    for map in [grid(v(200.0, 100.0), 10.0, 5.0), mesh(v(200.0, 100.0), 5.0)] {
        let mut w = World::new(map);
        w.wall(v(100.0, 40.0), v(10.0, 80.0));
        let (id, root) = (w.map, w.root);
        let (a, b) = (v(15.0, 15.0), v(185.0, 15.0));
        assert!(w.map().path(a, b).is_none() && w.map().revision() == 0);
        let way = w.ask(move |ctx| ctx.nav_map(id).unwrap().path(a, b));
        let way = way.expect("round the lower end");
        assert!(way.len() > 2 && way.iter().any(|p| p.y > 80.0), "{way:?}");
        let revision = w.map().revision();
        w.step();
        w.step();
        assert_eq!(w.map().revision(), revision, "nothing is new");

        let gap = w.wall(v(100.0, 90.0), v(10.0, 20.0));
        w.step();
        assert!(w.map().path(a, b).is_some(), "not told");
        w.map().refresh_at(v(100.0, 90.0), v(10.0, 20.0));
        w.step();
        assert_eq!(w.map().path(a, b), None);
        assert!(w.map().revision() > revision);

        let open = w.ask(move |ctx| {
            let wall = ctx.tree().get_as_mut::<StaticBody2D>(gap).unwrap();
            wall.transform.position.x = 400.0;
            let map = ctx.nav_map(id).unwrap();
            let before = map.path(a, b).is_some();
            map.refresh();
            (before, ctx.nav_map(id).unwrap().path(a, b).is_some())
        });
        assert_eq!(open, (false, true));
        w.tree.remove(gap);
        let revision = w.map().revision();
        w.map().refresh();
        w.step();
        assert_eq!(w.map().revision(), revision, "it was out of the map");
        w.tree.detach(id).unwrap();
        w.tree.attach(id, root).unwrap();
        w.step();
        assert!(w.map().path(a, b).is_some());
    }
}

/// Walls that come, go and move: a refresh of the places they left and came
/// to gives the map a new one gives.
#[test]
fn a_part_read_again_is_as_all_of_it() {
    let mut rng = Rng::new(21);
    for make in [grid as fn(Vec2, f32, f32) -> NavMap2D, |s, _, r| mesh(s, r)] {
        let size = Vec2::splat(300.0);
        let mut w = World::new(make(size, 10.0, 6.0));
        let mut walls = Vec::new();
        for _ in 0..12 {
            walls.push(w.wall(v(50.0, 50.0), v(40.0, 16.0)));
        }
        heap(&mut w, 0.0);
        w.step();
        for round in 0..30 {
            let wall = walls[round % walls.len()];
            let to = v(
                rng.next_f32_range(-20.0, 320.0),
                rng.next_f32_range(-20.0, 320.0),
            );
            let body = w.tree.get_as_mut::<StaticBody2D>(wall).unwrap();
            let from = std::mem::replace(&mut body.transform.position, to);
            w.map().refresh_at(from, v(40.0, 16.0));
            w.map().refresh_at(to, v(40.0, 16.0));
            w.step();
            let root = w.root;
            let other = w.add(root, make(size, 10.0, 6.0));
            w.step();
            let mut other = w.tree.remove(other).unwrap();
            let fresh = other.as_any_mut().downcast_mut::<NavMap2D>().unwrap();
            for i in 0..900 {
                let p = v((i % 30) as f32, (i / 30) as f32) * 10.0 + 4.0;
                assert_eq!(w.map().can_walk(p), fresh.can_walk(p), "{round} {p}");
            }
            for i in 0..20 {
                let (a, b) = (v(5.0, 15.0 * i as f32), v(295.0, 290.0 - 14.0 * i as f32));
                assert_eq!(w.map().path(a, b), fresh.path(a, b), "{round} {a} {b}");
            }
        }
    }
}

/// Mud is walked round when that is cheaper, a road is taken, 0 blocks, and
/// all of it stays through `refresh` and a new size.
#[test]
fn costs_lead_the_way() {
    let mut w = World::new(grid(v(200.0, 200.0), 10.0, 5.0));
    let (a, b) = (v(5.0, 95.0), v(195.0, 95.0));
    let mud = (v(100.0, 100.0), v(60.0, 120.0));
    // Before there is a map.
    w.map().set_cost(mud.0, mud.1, 1.05).unwrap();
    w.step();
    assert_eq!(w.map().path(a, b), Some(vec![a, b]), "shorter through it");
    let revision = w.map().revision();
    w.map().set_cost(mud.0, mud.1, 10.0).unwrap();
    assert!(w.map().revision() > revision);
    let round = w.map().path(a, b).unwrap();
    assert!(
        round.iter().any(|p| (p.y - 100.0).abs() > 60.0),
        "{round:?}"
    );
    assert!(w.map().can_walk(mud.0));
    w.map().refresh();
    w.step();
    assert_eq!(w.map().path(a, b), Some(round.clone()));
    w.map().size.x = 210.0;
    w.map().refresh();
    w.step();
    assert_eq!(w.map().path(a, b), Some(round));
    w.map().set_cost(mud.0, mud.1, 0.0).unwrap();
    assert!(!w.map().can_walk(mud.0));
    // A road along it, and plain ground between.
    w.map().set_cost(mud.0, mud.1, 1.0).unwrap();
    w.map()
        .set_cost(v(105.0, 55.0), v(210.0, 10.0), 0.1)
        .unwrap();
    let road = w.map().path(a, b).unwrap();
    assert!(road.iter().any(|p| p.y < 60.0), "{road:?}");

    for wrong in [-1.0, f32::NAN, f32::INFINITY, 1e9] {
        assert!(w.map().set_cost(mud.0, mud.1, wrong).is_err());
    }
    assert!(w.map().set_cost(Vec2::NAN, mud.1, 1.0).is_err());
    w.map().mode = NavMode::Mesh;
    let why = w.map().set_cost(mud.0, mud.1, 2.0).unwrap_err();
    assert!(why.contains("Grid"), "{why}");
}

/// Never keeps to rows and columns, Always slips between two blocks, and
/// WhenFree goes round.
#[test]
fn the_three_kinds_of_diagonals() {
    let (a, b) = (v(5.0, 5.0), v(35.0, 35.0));
    let mut ways = Vec::new();
    for diagonals in [Diagonals::Never, Diagonals::Always, Diagonals::WhenFree] {
        let mut map = grid(v(40.0, 40.0), 10.0, 4.0);
        map.diagonals = diagonals;
        let mut w = World::new(map);
        let root = w.root;
        w.add(root, tiles(&["....", "..#.", ".#..", "...."]));
        w.step();
        ways.push(w.map().path(a, b).unwrap());
    }
    assert!(
        ways[0]
            .windows(2)
            .all(|w| w[0].x == w[1].x || w[0].y == w[1].y)
    );
    assert!((length(&ways[0]) - 60.0).abs() < 1e-3);
    assert_eq!(ways[1], [a, b]);
    assert!((length(&ways[2]) - 60.0).abs() < 1e-3, "{ways:?}");
}

/// A body that leans on a wall gets away from it; one deep in it does not,
/// but `path_near` leads out. What cannot be reached is gone to as near as
/// can be.
#[test]
fn from_a_wall_and_to_one() {
    for map in [grid(v(200.0, 100.0), 10.0, 5.0), mesh(v(200.0, 100.0), 5.0)] {
        let mut w = World::new(map);
        w.wall(v(98.0, 50.0), v(60.0, 100.0));
        w.step();
        let map = w.map();
        let (leans, free) = (v(63.5, 52.0), v(15.0, 15.0));
        assert!(!map.can_walk(leans));
        let way = map.path(leans, free).unwrap();
        assert_eq!((way[0], way[way.len() - 1]), (leans, free));
        assert!(
            map.can_walk(way[1]) && way[1].distance(leans) < 10.0,
            "{way:?}"
        );
        assert_eq!(map.path(v(100.0, 50.0), free), None);
        assert!(map.path_near(v(99.0, 50.0), free).is_some());
        assert_eq!(map.path(free, leans), None);
        // The other side, the wall itself, and far off the map.
        for to in [v(180.0, 50.0), v(100.0, 50.0), v(1e7, 50.0)] {
            assert_eq!(map.path(free, to), None);
            let way = map.path_near(free, to).unwrap();
            let end = way[way.len() - 1];
            assert!(map.can_walk(end) && end.x > 55.0 && end.x < 70.0, "{way:?}");
            assert!((end.y - 50.0).abs() < 6.0, "{way:?}");
        }
        let near = map.nearest(v(90.0, 50.0)).unwrap();
        assert!(map.can_walk(near) && near.x < 70.0);
        assert_eq!(map.nearest(free), Some(free));
    }
}

/// A slanted outline with a shape in it: the way keeps to both, and is as
/// short as it can be.
#[test]
fn a_mesh_keeps_to_its_outline() {
    let mut map = mesh(Vec2::ZERO, 10.0).at(v(1000.0, -500.0));
    // A corner to go round, and slanted sides.
    map.outline = [
        (0, 0),
        (300, 100),
        (300, 400),
        (200, 400),
        (200, 200),
        (0, 130),
    ]
    .map(|(x, y)| v(x as f32, y as f32))
    .to_vec();
    let mut w = World::new(map);
    w.step();
    let at = |x: f32, y: f32| v(1000.0 + x, -500.0 + y);
    let (a, b) = (at(5.0, 100.0), at(210.0, 390.0));
    let way = w.map().path(a, b).unwrap();
    assert_eq!(way, [a, at(200.0, 200.0), b]);
    assert!(!w.map().can_walk(at(100.0, 20.0)) && w.map().can_walk(at(100.0, 60.0)));
    w.wall(at(200.0, 200.0), v(40.0, 40.0));
    w.map().refresh();
    w.step();
    let round = w.map().path(a, b).unwrap();
    assert!(length(&round) > length(&way) + 1.0, "{round:?}");
    assert!(
        round.contains(&at(229.99023, 224.14453)) || round.len() > 3,
        "{round:?}"
    );
}

/// The same numbers to the last bit, on every machine and in every build.
#[test]
fn the_same_map_gives_the_same_way() {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for make in [grid as fn(Vec2, f32, f32) -> NavMap2D, |s, _, r| mesh(s, r)] {
        let mut rng = Rng::new(77);
        let mut w = World::new(make(Vec2::splat(400.0), 8.0, 5.0));
        for _ in 0..40 {
            let at = v(
                rng.next_f32_range(0.0, 400.0),
                rng.next_f32_range(0.0, 400.0),
            );
            let id = w.add(w.root, StaticBody2D::new().at(at));
            let side = rng.next_f32_range(8.0, 50.0);
            let shape = match rng.next_u32() % 2 {
                0 => CollisionShape2D::rect(v(side, 20.0)),
                _ => CollisionShape2D::circle(side / 2.0),
            };
            w.add(id, shape);
        }
        w.step();
        for i in 0..50 {
            let (a, b) = (v(8.0 * i as f32, 3.0), v(397.0 - 7.0 * i as f32, 396.0));
            for p in w.map().path_near(a, b).unwrap() {
                for bits in [p.x.to_bits(), p.y.to_bits()] {
                    hash = (hash ^ u64::from(bits)).wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
    }
    assert_eq!(hash, 0x443a_9748_a516_db7b);
}

/// Nothing anybody may type panics, hangs or takes the memory, and a map
/// that cannot be says why.
#[test]
fn odd_numbers_are_told_of_and_never_panic() {
    let odd = [
        0.0,
        -5.0,
        1e-30,
        0.01,
        300.0,
        1e9,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ];
    let mut w = World::new(grid(v(100.0, 100.0), 10.0, 5.0));
    w.wall(v(50.0, 50.0), v(20.0, 20.0));
    let wall = w.wall(v(50.0, 50.0), v(20.0, 20.0));
    for mode in [NavMode::Grid, NavMode::Mesh] {
        w.map().mode = mode;
        for (i, a) in odd.into_iter().enumerate() {
            for b in odd {
                let map = w.map();
                map.size = if i % 2 == 0 { v(a, 100.0) } else { v(100.0, b) };
                (map.cell_size, map.agent_radius) = (b, a);
                map.outline = vec![Vec2::ZERO, v(a, b), v(50.0, 80.0), v(b, 3.0)];
                map.refresh_at(v(a, b), v(b, a));
                let body = w.tree.get_as_mut::<StaticBody2D>(wall).unwrap();
                body.transform.position = v(a, b);
                body.transform.scale = v(b, a);
                w.step();
                let map = w.map();
                let _ = map.set_cost(v(a, b), v(b, a), 2.0);
                for p in [v(a, b), v(5.0, 5.0)] {
                    let free = map.can_walk(p);
                    assert!(!free || map.problem().is_empty());
                    let _ = (
                        map.nearest(p),
                        map.path(p, v(b, a)),
                        map.path_near(v(b, 1.0), p),
                    );
                }
            }
        }
    }
    let mut says = |change: fn(&mut NavMap2D), what: &str| {
        let mut map = grid(v(100.0, 100.0), 10.0, 5.0);
        change(&mut map);
        let new = w.add(w.root, map);
        w.step();
        let map = w.tree.get_as_mut::<NavMap2D>(new).unwrap();
        assert!(map.problem().contains(what), "{:?}: {what}", map.problem());
        assert_eq!(map.path(v(5.0, 5.0), v(6.0, 6.0)), None);
        assert!(!map.can_walk(v(5.0, 5.0)));
        // Put right, it works.
        *map = grid(v(100.0, 100.0), 10.0, 5.0);
        w.step();
        let map = w.tree.get_as_mut::<NavMap2D>(new).unwrap();
        assert!(map.problem().is_empty() && map.can_walk(v(5.0, 5.0)));
    };
    says(|m| m.cell_size = 0.001, "make cell_size larger");
    says(|m| m.cell_size = f32::NAN, "cell_size is NaN");
    says(|m| m.size = Vec2::ZERO, "size is");
    says(|m| m.agent_radius = -1.0, "agent_radius is -1");
    says(
        |m| (m.mode, m.size) = (NavMode::Mesh, Vec2::ZERO),
        "no inside",
    );
    says(
        |m| (m.mode, m.size) = (NavMode::Mesh, Vec2::splat(1e8)),
        "further than",
    );
}

/// Thousands of shapes: a mesh says that it is too much instead of taking
/// for ever.
#[test]
fn a_mesh_of_too_many_shapes_says_so() {
    let mut w = World::new(mesh(Vec2::splat(20_000.0), 5.0));
    let row = "#.".repeat(70);
    let air = ".".repeat(140);
    let rows: Vec<&str> = (0..140)
        .map(|i| if i % 2 == 0 { row.as_str() } else { &air })
        .collect();
    w.add(w.root, tiles(&rows));
    w.step();
    assert!(w.map().problem().contains("use the Grid mode"));
}

/// The properties are kept in a scene file, and what the map found is not.
#[test]
fn its_properties_are_saved() {
    let map = NavMap2D::new();
    for key in [
        "size",
        "mode",
        "cell_size",
        "agent_radius",
        "collision_mask",
        "diagonals",
        "outline",
    ] {
        let value = map.get_property(key).unwrap();
        let mut other = NavMap2D::new();
        assert!(other.set_property(key, &value), "{key}");
        assert!(!map.property_doc(key).is_empty(), "{key}");
    }
    assert!(!NavMap2D::new().set_property("mode", &ember_core::Variant::String("Hexes".into())));
    assert_eq!(map.property_list().len(), 10, "{:?}", map.property_list());
}
