//! `SurfaceLayer2D` (v0.5 W2, ADR-127): a thin layer of snow on a tile
//! map's top surface, dug, added and pressed a few pixels at a time,
//! saved as sparse edits, falling to new ground when a tile is dug, and
//! standing bodies up.

use crate::common;

use common::Harness;
use ember_core::Variant;
use ember_core::math::Rect;
use ember_core::procgen::WorldSeed;
use ember_scene::{
    Camera2D, ChunkBuffer, ChunkRequest, ChunkedTileMap, CollisionShape2D, KinematicBody2D, Node,
    Node2D, NodeContext, NodeId, NodeName, NodeTree, SurfaceChanged, SurfaceLayer2D, SurfaceNeeded,
    SurfaceRequest, SurfaceSource, TileMap, TileSet,
};
use glam::Vec2;
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;
const SEED: WorldSeed = WorldSeed(7);

fn set() -> Arc<TileSet> {
    Arc::new(
        TileSet::from_ron(
            r#"(tile_size: (16.0, 16.0), tiles: [
                (symbol: '#', name: "stone"),
                (symbol: 'd', name: "soil"),
                (symbol: '~', name: "grass", collides: false),
            ])"#,
        )
        .unwrap(),
    )
}

/// Flat ground: soil from row 10 (160 px), stone under it.
fn flat(req: &ChunkRequest, out: &mut ChunkBuffer<'_>) {
    let r = req.rect;
    out.fill_rect(r.x, 10, r.w, 2, Some('d'));
    out.fill_rect(r.x, 12, r.w, 1000, Some('#'));
}

/// An endless map of 8-cell chunks, two chunk rows tall, made around
/// x 0..512.
fn map() -> ChunkedTileMap {
    let mut m = ChunkedTileMap::new(Vec2::splat(16.0), 8)
        .named("Ground")
        .with_tile_set(set())
        .with_generator(flat);
    m.chunk_rows = 2;
    m.load_radius = 0;
    m.unload_radius = 1;
    m.chunks_per_frame = 64;
    m.rebase_distance = 0.0;
    m.collision_layer = 1;
    m.update_view(Rect::new(0.0, 0.0, 500.0, 200.0));
    m
}

/// A layer of an even 8 px (no noise), 2 px columns.
fn layer() -> SurfaceLayer2D {
    let mut l = SurfaceLayer2D::new();
    l.depth_noise = 0.0;
    l.base_depth = 8.0;
    l.repose = 0.0;
    l
}

#[test]
fn a_layer_holds_the_chunks_its_map_holds_with_a_seeded_base() {
    let m = map();
    let mut l = SurfaceLayer2D::new();
    assert_eq!(l.follow(&m, SEED), 4);
    assert_eq!(l.loaded_chunks(), vec![0, 1, 2, 3]);
    assert_eq!(l.effective_column_width(), Some(2.0));
    // The base: 8 ± 4 px of noise, the same for the same seed.
    let depths: Vec<f32> = (0..256).map(|c| l.column_depth(c).unwrap()).collect();
    assert!(
        depths.iter().all(|d| (3.9..=12.1).contains(d)),
        "{depths:?}"
    );
    assert!(depths.iter().any(|d| (d - depths[0]).abs() > 0.5), "varies");
    let mut again = SurfaceLayer2D::new();
    again.follow(&m, SEED);
    let same: Vec<f32> = (0..256).map(|c| again.column_depth(c).unwrap()).collect();
    assert_eq!(depths, same);
    let mut other = SurfaceLayer2D::new();
    other.follow(&m, WorldSeed(8));
    assert_ne!(other.column_depth(10), l.column_depth(10));
    // On the soil's top (row 10, 160 px).
    assert_eq!(l.ground_y(5.0), Some(160.0));
    let d = l.depth_at(5.0);
    assert_eq!(l.surface_y(5.0), Some(160.0 - d));
    // Nothing edited yet: nothing saved.
    assert!(l.edited_chunks().is_empty());
    assert_eq!(l.edits_variant(), Variant::Map(Default::default()));
}

#[test]
fn chunks_come_and_go_with_the_maps_and_keep_their_edits() {
    let mut m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    l.dig(5.0, 3.0, 4.0);
    assert_eq!(l.depth_at(5.0), 5.0);
    // Far away: the map drops chunk 0, and the layer with it.
    m.update_view(Rect::new(2000.0, 0.0, 400.0, 200.0));
    l.follow(&m, SEED);
    assert!(!l.is_chunk_loaded(0));
    assert_eq!(l.edited_chunks(), vec![0], "kept for later");
    // Back: made again from the base, with the dig laid over it.
    m.update_view(Rect::new(0.0, 0.0, 400.0, 200.0));
    l.follow(&m, SEED);
    assert!(l.is_chunk_loaded(0));
    assert_eq!(l.depth_at(5.0), 5.0);
    assert_eq!(l.depth_at(20.0), 8.0);
}

#[test]
fn dig_add_and_press_change_a_few_pixels_at_a_time() {
    let m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    // Dig 2.5 px off 4 px (2 columns): 2.5 × 4 square pixels.
    assert_eq!(l.dig(10.0, 2.5, 4.0), 10.0);
    assert_eq!(l.depth_at(9.0), 5.5);
    assert_eq!(l.depth_at(11.0), 5.5);
    assert_eq!(l.depth_at(13.0), 8.0, "only those two");
    // Add caps at max_depth (16).
    assert_eq!(l.add(30.0, 20.0, 2.0), 16.0);
    assert_eq!(l.depth_at(30.0), 16.0);
    // A footprint: 4 px pressed, half of it stays packed.
    let pressed = l.press(50.0, 4.0, 2.0);
    assert_eq!(pressed, 4.0, "the surface went down 2 px on one column");
    assert_eq!(l.depth_at(50.0), 6.0);
    assert_eq!(l.packed_at(50.0), 2.0);
    // Digging takes the loose snow first, then the packed.
    assert_eq!(l.dig(50.0, 5.0, 0.0), 10.0);
    assert_eq!(l.depth_at(50.0), 1.0);
    assert_eq!(l.packed_at(50.0), 1.0);
    // set_depth, and nothing below zero.
    l.set_depth(70.0, 3.0, 0.0);
    assert_eq!(l.depth_at(70.0), 3.0);
    l.dig(70.0, 99.0, 0.0);
    assert_eq!(l.depth_at(70.0), 0.0);
    assert_eq!(l.surface_y(70.0), Some(160.0), "on the ground");
}

#[test]
fn repose_lets_a_steep_edge_slide_and_keeps_the_snow() {
    let m = map();
    let mut l = layer();
    l.repose = 2.0;
    l.follow(&m, SEED);
    let total = |l: &SurfaceLayer2D| (0..256).map(|c| l.column_depth(c).unwrap()).sum::<f32>();
    let before = total(&l);
    // A 2-px-wide hole 8 px deep: its edges slide into it.
    l.dig(101.0, 8.0, 2.0);
    let dug = before - 8.0;
    assert!((total(&l) - dug).abs() < 1e-3, "nothing lost while sliding");
    assert!(l.depth_at(101.0) > 0.0, "filled a little");
    let cols: Vec<f32> = (40..62).map(|c| l.column_depth(c).unwrap()).collect();
    for w in cols.windows(2) {
        assert!((w[0] - w[1]).abs() <= 2.0 + 1e-3, "{cols:?}");
    }
    // Snowfall on top of a pile: no column stands above repose.
    l.add(201.0, 10.0, 2.0);
    let cols: Vec<f32> = (90..112).map(|c| l.column_depth(c).unwrap()).collect();
    for w in cols.windows(2) {
        assert!((w[0] - w[1]).abs() <= 2.0 + 1e-3, "{cols:?}");
    }
}

#[test]
fn snow_falls_to_new_ground_when_its_tile_is_dug() {
    let mut m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    // Dig the soil under x 48..64 (column 3), two cells deep.
    m.fill_rect(3, 10, 1, 2, None);
    l.follow(&m, SEED);
    assert_eq!(l.ground_y(56.0), Some(192.0), "on the stone now");
    assert_eq!(l.depth_at(56.0), 8.0, "the snow came down with it");
    assert_eq!(l.surface_y(56.0), Some(184.0));
    // A plank put right on the snow lifts it; a roof with air under it
    // leaves it below.
    m.place(3, 11, Some('d'));
    l.follow(&m, SEED);
    assert_eq!(l.ground_y(56.0), Some(176.0), "on the new cell");
    m.place(3, 6, Some('#'));
    l.follow(&m, SEED);
    assert_eq!(l.ground_y(56.0), Some(176.0), "under the roof");
    // Grass does not hold snow.
    m.fill_rect(5, 10, 1, 2, Some('~'));
    l.follow(&m, SEED);
    assert_eq!(l.ground_y(88.0), Some(192.0));
}

#[test]
fn snow_slides_into_a_dug_pit_with_repose() {
    let mut m = map();
    let mut l = layer();
    l.repose = 3.0;
    l.follow(&m, SEED);
    m.fill_rect(4, 10, 1, 1, None);
    l.follow(&m, SEED);
    // The pit's own snow fell 16 px; the snow beside it slid in after.
    assert!(
        l.depth_at(65.0) > 8.0,
        "the pit filled: {}",
        l.depth_at(65.0)
    );
    assert_eq!(l.depth_at(72.0), 8.0, "its middle kept its own");
    assert!(l.depth_at(62.0) < 8.0, "its rim gave: {}", l.depth_at(62.0));
}

#[test]
fn edits_save_and_load_into_a_new_layer() {
    let m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    l.dig(10.0, 3.0, 8.0);
    l.press(300.0, 4.0, 2.0);
    let saved = l.get_property("edits").unwrap();
    let Variant::Map(chunks) = &saved else {
        panic!("{saved:?}")
    };
    // Chunk 0: columns 3..7 lost 24 ticks; chunk 2: one column pressed.
    assert_eq!(
        chunks.get("0"),
        Some(&Variant::Array(vec![Variant::String("3,4=-24".into())]))
    );
    assert_eq!(
        chunks.get("2"),
        Some(&Variant::Array(vec![Variant::String("22=-32/16".into())]))
    );
    let mut again = layer();
    assert!(again.set_property("edits", &saved));
    again.follow(&m, SEED);
    for x in [9.0, 10.0, 300.0, 302.0, 400.0] {
        assert_eq!(again.depth_at(x), l.depth_at(x), "at {x}");
        assert_eq!(again.packed_at(x), l.packed_at(x), "at {x}");
    }
    assert_eq!(again.get_property("edits"), Some(saved));
    // Putting it back is no edit.
    l.add(10.0, 3.0, 8.0);
    assert_eq!(l.edited_chunks(), vec![2]);
    // Not that shape: refused.
    for bad in [
        Variant::Int(3),
        Variant::Map([("x".to_string(), Variant::Array(vec![]))].into()),
        Variant::Map(
            [(
                "0".to_string(),
                Variant::Array(vec![Variant::String("3=a".into())]),
            )]
            .into(),
        ),
        Variant::Map(
            [(
                "0".to_string(),
                Variant::Array(vec![Variant::String("3".into())]),
            )]
            .into(),
        ),
    ] {
        assert!(!again.set_property("edits", &bad), "{bad:?}");
    }
}

#[test]
fn snowfall_carries_what_is_under_a_tick() {
    let m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    l.dig(10.0, 8.0, 2.0);
    // 0.05 px a call: a tick (0.125) every 2.5 calls.
    let mut changed = 0;
    for _ in 0..20 {
        changed += usize::from(l.fall(0.05));
    }
    assert_eq!(changed, 8);
    assert_eq!(l.depth_at(10.0), 1.0);
    assert_eq!(l.depth_at(100.0), 9.0);
}

#[test]
fn a_plain_tile_map_holds_a_layer_too() {
    let mut m = TileMap::from_rows(
        &["        ", "        ", "        ", "  ##    ", "########"],
        Vec2::splat(16.0),
    )
    .with_tile_set(set());
    m.collision_layer = 1;
    let mut l = layer();
    l.follow(&m, SEED);
    assert_eq!(l.loaded_chunks(), vec![0]);
    assert_eq!(l.ground_y(40.0), Some(48.0), "on the step");
    assert_eq!(l.ground_y(8.0), Some(64.0));
    assert_eq!(l.surface_y(8.0), Some(56.0));
    assert_eq!(l.ground_y(200.0), None, "past the map");
}

#[test]
fn only_the_changed_chunk_is_drawn_and_collided_again() {
    let m = map();
    let mut l = layer();
    l.follow(&m, SEED);
    let revs: Vec<u64> = (0..4).map(|k| l.chunk_revision(k).unwrap()).collect();
    l.dig(300.0, 2.0, 6.0);
    assert_eq!(l.chunk_revision(0), Some(revs[0]));
    assert_eq!(l.chunk_revision(1), Some(revs[1]));
    assert!(l.chunk_revision(2) > Some(revs[2]));
    assert_eq!(l.chunk_revision(3), Some(revs[3]));
}

#[test]
fn a_script_layer_asks_for_each_chunk_and_its_handler_sets_the_base() {
    #[derive(ember_macros::Node, Default)]
    #[class_name = "Snower"]
    struct Snower {
        name: String,
    }
    impl Node for Snower {
        fn ready(&mut self, ctx: &mut NodeContext) {
            let me = ctx.current_id();
            ctx.connect::<SurfaceNeeded>(me, |ctx, s| {
                let r: SurfaceRequest = s.request;
                let l = ctx.tree().get_as_mut::<SurfaceLayer2D>(s.node).unwrap();
                for i in 0..r.columns {
                    let col = r.first_column + i as i64;
                    l.set_columns((col, col + 1), (col.rem_euclid(4)) as f32);
                }
            });
        }
    }
    let mut w = World::new();
    let l = w.layer_mut();
    l.source = SurfaceSource::Script;
    let snower = w.tree.insert(Snower {
        name: "Snower".into(),
    });
    let root = w.tree.root().unwrap();
    w.tree.attach(snower, root).unwrap();
    w.tree.flush(&mut w.h.servers());
    w.frame();
    let l = w.layer();
    assert_eq!(l.column_depth(5), Some(1.0));
    assert_eq!(l.column_depth(7), Some(3.0));
    assert!(l.edited_chunks().is_empty(), "the base, not edits");
    let l = w.layer_mut();
    l.set_columns((5, 6), 2.0);
    assert_eq!(l.edited_chunks(), vec![0]);
}

// --- In the tree ---

struct World {
    tree: NodeTree,
    h: Harness,
    map: NodeId,
    layer: NodeId,
    walker: NodeId,
}

impl World {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let world = tree.insert(Node2D::default().named("World"));
        tree.attach(world, root).unwrap();
        let map = tree.insert(map());
        tree.attach(map, world).unwrap();
        let layer = tree.insert(layer().named("Snow"));
        tree.attach(layer, world).unwrap();
        let walker = tree.insert(Node2D::new().at(Vec2::new(200.0, 100.0)).named("Walker"));
        tree.attach(walker, world).unwrap();
        let cam = tree.insert(Camera2D::new().following("../Walker"));
        tree.attach(cam, world).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Self {
            tree,
            h,
            map,
            layer,
            walker,
        }
    }

    fn frame(&mut self) {
        self.tree.process(&mut self.h.servers(), DT);
        self.tree.physics_process(&mut self.h.servers(), DT);
        self.tree.flush(&mut self.h.servers());
    }

    fn layer(&self) -> &SurfaceLayer2D {
        self.tree.get_as::<SurfaceLayer2D>(self.layer).unwrap()
    }

    fn layer_mut(&mut self) -> &mut SurfaceLayer2D {
        self.tree.get_as_mut::<SurfaceLayer2D>(self.layer).unwrap()
    }

    fn body(&mut self, at: Vec2, rigid: bool) -> NodeId {
        self.body_with(at, rigid, CollisionShape2D::rect(Vec2::splat(12.0)))
    }

    fn body_with(&mut self, at: Vec2, rigid: bool, shape: CollisionShape2D) -> NodeId {
        let world = self.tree.parent(self.map).unwrap();
        let body = if rigid {
            self.tree.insert(ember_scene::RigidBody2D::new().at(at))
        } else {
            self.tree.insert(KinematicBody2D::new().at(at))
        };
        self.tree.attach(body, world).unwrap();
        let shape = self.tree.insert(shape);
        self.tree.attach(shape, body).unwrap();
        body
    }
}

#[derive(ember_macros::Node, Default)]
#[class_name = "Walk"]
struct Walk {
    name: String,
    body: NodeId,
    speed: f32,
}

impl Node for Walk {
    /// A platformer's walk: gravity builds up, the floor takes it away.
    fn physics_process(&mut self, dt: f32, ctx: &mut NodeContext) {
        if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(self.body) {
            b.velocity.x = self.speed;
            b.velocity.y += 600.0 * dt;
        }
        ctx.move_and_slide(self.body);
    }
}

fn walk(w: &mut World, body: NodeId, speed: f32) {
    let root = w.tree.root().unwrap();
    let walk = w.tree.insert(Walk {
        name: "Walk".into(),
        body,
        speed,
    });
    w.tree.attach(walk, root).unwrap();
}

#[test]
fn a_body_stands_on_the_snow_and_in_a_dug_hole() {
    let mut w = World::new();
    w.frame();
    let body = w.body(Vec2::new(200.0, 120.0), false);
    walk(&mut w, body, 0.0);
    for _ in 0..60 {
        w.frame();
    }
    let y = |w: &World| {
        w.tree
            .get_as::<KinematicBody2D>(body)
            .unwrap()
            .transform
            .position
            .y
    };
    // Snow 8 px on the soil at 160: its feet at 152, its middle at 146.
    assert!((y(&w) - 146.0).abs() < 0.05, "on the snow: {}", y(&w));
    // Dig the snow away under it: it comes down onto the soil.
    w.layer_mut().dig(200.0, 8.0, 24.0);
    for _ in 0..30 {
        w.frame();
    }
    assert!((y(&w) - 154.0).abs() < 0.05, "on the soil: {}", y(&w));
    // Soft snow: with sink 0.5 a body stands halfway down the snow.
    w.layer_mut().add(200.0, 8.0, 24.0);
    w.layer_mut().sink = 0.5;
    w.layer_mut().collision_slope = 0.0;
    for _ in 0..30 {
        w.frame();
    }
    assert!((y(&w) - 150.0).abs() < 0.05, "sunk in: {}", y(&w));
}

#[test]
fn a_walker_climbs_out_of_its_own_footprint() {
    let mut w = World::new();
    w.frame();
    // Round feet: a circle rides over the ramp's one-pixel steps at any
    // speed (a box needs more than a pixel a frame).
    let body = w.body_with(
        Vec2::new(150.0, 120.0),
        false,
        CollisionShape2D::circle(6.0),
    );
    walk(&mut w, body, 0.0);
    for _ in 0..30 {
        w.frame();
    }
    // A footprint 6 px deep under it, then walk on at a slow 40 px/s.
    w.layer_mut().press(150.0, 8.0, 12.0);
    for _ in 0..10 {
        w.frame();
    }
    let sunk = w
        .tree
        .get_as::<KinematicBody2D>(body)
        .unwrap()
        .transform
        .position
        .y;
    assert!(sunk > 147.0, "in the footprint: {sunk}");
    let walker = w
        .tree
        .iter()
        .find(|(_, n)| n.as_any().is::<Walk>())
        .map(|(id, _)| id)
        .unwrap();
    w.tree.get_as_mut::<Walk>(walker).unwrap().speed = 40.0;
    for _ in 0..120 {
        w.frame();
    }
    let p = w
        .tree
        .get_as::<KinematicBody2D>(body)
        .unwrap()
        .transform
        .position;
    assert!(p.x > 200.0, "walked out: {p}");
    assert!((p.y - 146.0).abs() < 0.6, "back on top: {p}");
}

/// The walker driving `body` (the one `walk` added).
fn walker_of(w: &World) -> NodeId {
    w.tree
        .iter()
        .find(|(_, n)| n.as_any().is::<Walk>())
        .map(|(id, _)| id)
        .unwrap()
}

fn place(w: &World, body: NodeId) -> Vec2 {
    w.tree
        .get_as::<KinematicBody2D>(body)
        .unwrap()
        .transform
        .position
}

/// Random footprints and dug dents, a few pixels deep, over x 120..420.
fn trample(w: &mut World, seed: u32) {
    let mut rng = ember_core::rng::Rng::new(seed);
    for _ in 0..40 {
        let x = rng.next_f32_range(120.0, 420.0);
        let width = rng.next_f32_range(2.0, 10.0);
        let depth = rng.next_f32_range(0.5, 4.0);
        if rng.next_f32_range(0.0, 1.0) < 0.6 {
            w.layer_mut().press(x, depth * 2.0, width);
        } else {
            w.layer_mut().dig(x, depth, width);
        }
    }
}

/// A capsule walker (its box, in the kinematic world) or a round one
/// at a slow walk
/// over random footprints: with `smooth_collision` it glides over every
/// small step, at each speed and seed (ADR-129).
#[test]
fn a_capsule_walker_glides_over_footprints_on_a_smooth_surface() {
    let shapes = [
        (CollisionShape2D::capsule(5.0, 20.0), 10.0),
        (CollisionShape2D::circle(5.0), 5.0),
    ];
    for (seed, (shape, half)) in [1, 2, 3, 4].into_iter().zip(shapes.iter().cycle()) {
        for speed in [20.0, 35.0, 60.0] {
            let mut w = World::new();
            w.layer_mut().smooth_collision = true;
            w.layer_mut().repose = 0.0;
            w.frame();
            let body = w.body_with(Vec2::new(130.0, 130.0), false, shape.clone());
            walk(&mut w, body, 0.0);
            for _ in 0..30 {
                w.frame();
            }
            trample(&mut w, seed);
            let walker = walker_of(&w);
            w.tree.get_as_mut::<Walk>(walker).unwrap().speed = speed;
            let start = place(&w, body).x;
            // Long enough to cover 220 px at this speed, and a bit.
            let frames = (220.0 / speed * 60.0) as usize + 30;
            let mut stuck = 0;
            let mut last = start;
            for _ in 0..frames {
                w.frame();
                let x = place(&w, body).x;
                if x - last < speed * DT * 0.25 {
                    stuck += 1;
                }
                last = x;
            }
            let p = place(&w, body);
            assert!(
                p.x - start > 215.0,
                "seed {seed} at {speed} px/s stopped at {p} (from {start})"
            );
            assert!(
                stuck <= 2,
                "seed {seed} at {speed} px/s: {stuck} slow frames"
            );
            // On the snow, not sunk into the soil at 160.
            assert!(p.y + half < 159.0, "seed {seed}: {p}");
        }
    }
}

/// Smooth or not, a tall wall of snow still stops a walker.
#[test]
fn a_tall_snow_wall_still_stops_a_walker() {
    let mut w = World::new();
    {
        let l = w.layer_mut();
        l.smooth_collision = true;
        l.collision_slope = 0.0;
        l.repose = 0.0;
        l.max_depth = 64.0;
    }
    w.frame();
    // Columns from x 300 on: 40 px of snow, 32 above the rest.
    let cols = (150, 200);
    w.layer_mut().set_columns(cols, 40.0);
    let body = w.body_with(
        Vec2::new(250.0, 130.0),
        false,
        CollisionShape2D::capsule(5.0, 20.0),
    );
    walk(&mut w, body, 0.0);
    for _ in 0..30 {
        w.frame();
    }
    let walker = walker_of(&w);
    w.tree.get_as_mut::<Walk>(walker).unwrap().speed = 60.0;
    for _ in 0..120 {
        w.frame();
    }
    let p = place(&w, body);
    assert!(p.x < 300.0 && p.x > 290.0, "stopped at the wall: {p}");
    assert!(w.tree.get_as::<KinematicBody2D>(body).unwrap().is_on_wall());
}

/// The smooth surface's pieces meet without gaps, chunk to chunk.
#[test]
fn a_rigid_crate_rests_on_a_smooth_surface() {
    let mut w = World::new();
    w.layer_mut().smooth_collision = true;
    w.frame();
    trample(&mut w, 9);
    let body = w.body(Vec2::new(250.0, 100.0), true);
    for _ in 0..180 {
        w.frame();
    }
    let y = w
        .tree
        .get_as::<ember_scene::RigidBody2D>(body)
        .unwrap()
        .transform
        .position
        .y;
    assert!(y > 140.0 && y < 155.0, "rests on the snow: {y}");
}

#[test]
fn a_rigid_crate_rests_on_the_snow() {
    let mut w = World::new();
    w.frame();
    let body = w.body(Vec2::new(250.0, 100.0), true);
    for _ in 0..180 {
        w.frame();
    }
    let y = w
        .tree
        .get_as::<ember_scene::RigidBody2D>(body)
        .unwrap()
        .transform
        .position
        .y;
    assert!((y - 146.0).abs() < 1.0, "rests on the snow: {y}");
}

#[test]
fn changes_are_announced_once_a_frame_per_chunk() {
    let mut w = World::new();
    w.frame();
    type Seen = Arc<std::sync::Mutex<Vec<(i32, f32, f32)>>>;
    #[derive(ember_macros::Node, Default)]
    #[class_name = "Listen"]
    struct Listen {
        name: String,
        seen: Seen,
    }
    impl Node for Listen {
        fn ready(&mut self, ctx: &mut NodeContext) {
            let me = ctx.current_id();
            let s = self.seen.clone();
            ctx.connect::<SurfaceChanged>(me, move |_, c| {
                s.lock().unwrap().push((c.chunk, c.from_x, c.to_x));
            });
        }
    }
    let seen = Seen::default();
    let listen = w.tree.insert(Listen {
        name: "Listen".into(),
        seen: seen.clone(),
    });
    let root = w.tree.root().unwrap();
    w.tree.attach(listen, root).unwrap();
    w.tree.flush(&mut w.h.servers());
    w.layer_mut().dig(20.0, 2.0, 4.0);
    w.layer_mut().dig(30.0, 2.0, 2.0);
    w.frame();
    assert_eq!(*seen.lock().unwrap(), vec![(0, 18.0, 32.0)]);
    w.frame();
    assert_eq!(seen.lock().unwrap().len(), 1, "nothing new");
    // Snowfall changes every chunk with ground.
    w.layer_mut().fall_rate = 60.0;
    w.frame();
    assert!(seen.lock().unwrap().len() > 2);
}

#[test]
fn the_same_edits_make_the_same_snow() {
    let run = || {
        let mut w = World::new();
        for i in 0..60 {
            let l = w.layer_mut();
            l.repose = 2.0;
            l.dig(40.0 + i as f32 * 3.0, 1.5, 6.0);
            l.press(300.0 - i as f32 * 2.0, 2.0, 4.0);
            l.add(150.0, 0.7, 10.0);
            w.frame();
        }
        let l = w.layer();
        let depths: Vec<f32> = (0..256).map(|c| l.column_depth(c).unwrap()).collect();
        (depths, l.get_property("edits"))
    };
    assert_eq!(run(), run());
}

#[test]
fn the_layer_follows_an_origin_shift() {
    let mut w = World::new();
    w.frame();
    let x = 200.0;
    w.layer_mut().dig(x, 3.0, 2.0);
    let before = (w.layer().depth_at(x), w.layer().surface_y(x));
    // Move the origin by one chunk: everything beside the map, the layer
    // too, moves 128 px left.
    let map = w.map;
    let mut node = w.tree.get_as::<ChunkedTileMap>(map).unwrap().clone();
    let moved = node.shift_origin(&mut w.tree, map, (8, 0));
    *w.tree.get_as_mut::<ChunkedTileMap>(map).unwrap() = node;
    assert_eq!(moved, Vec2::new(-128.0, 0.0));
    w.frame();
    let at = x - 128.0;
    assert_eq!((w.layer().depth_at(at), w.layer().surface_y(at)), before);
    let _ = w.walker;
}

// --- Snowfall and wind (W2 wiring) ---

/// A 512 px plain map, ground on row 3 (48 px) with a block one cell
/// high on cells 10..16 (x 160..256), and a bare layer on it.
fn rise() -> (TileMap, SurfaceLayer2D) {
    let mut m = TileMap::from_rows(
        &[
            "                                ",
            "                                ",
            "          ######                ",
            "################################",
        ],
        Vec2::splat(16.0),
    )
    .with_tile_set(set());
    m.collision_layer = 1;
    let mut l = layer();
    l.base_depth = 0.0;
    l.max_depth = 64.0;
    l.follow(&m, SEED);
    (m, l)
}

#[test]
fn drifted_snowfall_without_wind_is_plain_snowfall() {
    let (_, mut plain) = rise();
    let (_, mut drifted) = rise();
    for _ in 0..30 {
        plain.fall(0.07);
        drifted.fall_drifted(0.07, &[], 1.0);
        drifted.fall_drifted(0.0, &[(0, 50.0)], 1.0);
    }
    let a: Vec<_> = (0..256).map(|c| plain.column_depth(c)).collect();
    let b: Vec<_> = (0..256).map(|c| drifted.column_depth(c)).collect();
    assert_eq!(a, b);
    assert_eq!(drifted.depth_at(40.0), 2.0);
    // No drift: even, whatever the wind.
    let (_, mut calm) = rise();
    for _ in 0..30 {
        calm.fall_drifted(0.07, &[(0, 80.0)], 0.0);
    }
    assert_eq!(calm.depth_at(258.0), calm.depth_at(156.0));
}

#[test]
fn the_wind_piles_snow_on_the_lee_side_of_a_rise() {
    let (_, mut l) = rise();
    let samples = l.drift_samples();
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].0, 0);
    // Blowing right: the block's left face meets the wind, its right
    // side is the lee. 0.25 px a call, 40 calls: 10 px on average.
    for _ in 0..40 {
        l.fall_drifted(0.25, &[(0, 60.0)], 1.0);
    }
    let (flat, top, windward, lee) = (
        l.depth_at(40.0),
        l.depth_at(208.0),
        l.depth_at(156.0),
        l.depth_at(258.0),
    );
    assert_eq!(flat, 10.0, "flat ground: the plain amount");
    assert_eq!(top, 10.0);
    assert!(windward < 5.0, "windward {windward}");
    assert!(lee > 14.0, "lee {lee}");
    // The other way round, the sides swap.
    let (_, mut back) = rise();
    for _ in 0..40 {
        back.fall_drifted(0.25, &[(0, -60.0)], 1.0);
    }
    assert!(back.depth_at(156.0) > 14.0 && back.depth_at(258.0) < 5.0);
    // The same calls drift the same way.
    let (_, mut again) = rise();
    for _ in 0..40 {
        again.fall_drifted(0.25, &[(0, 60.0)], 1.0);
    }
    let a: Vec<_> = (0..256).map(|c| l.column_depth(c)).collect();
    let b: Vec<_> = (0..256).map(|c| again.column_depth(c)).collect();
    assert_eq!(a, b);
    // A footprint still presses into drifted snow, and falling snow
    // fills it again.
    let before = l.depth_at(300.0);
    l.press(300.0, 4.0, 4.0);
    assert!(l.depth_at(300.0) < before);
    assert!(l.packed_at(300.0) > 0.0);
}

#[test]
fn a_snowfall_node_settles_snow_on_its_layer_in_the_wind() {
    use ember_scene::{Snowfall2D, WindZone2D};
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let (m, _) = rise();
    let map = tree.insert(m.named("Ground"));
    tree.attach(map, root).unwrap();
    let mut l = layer();
    l.base_depth = 0.0;
    l.max_depth = 64.0;
    let snow = tree.insert(l.named("Snow"));
    tree.attach(snow, root).unwrap();
    let mut wind = WindZone2D::new().blowing(Vec2::X, 60.0);
    wind.gust_strength = 0.0;
    wind.turbulence = 0.0;
    let wind = tree.insert(wind);
    tree.attach(wind, root).unwrap();
    let mut fall = Snowfall2D::new();
    fall.surface = "../Snow".into();
    fall.intensity = 1.0;
    fall.blend_seconds = 0.0;
    fall.surface_rate = 6.0;
    fall.drift = 1.0;
    let fall = tree.insert(fall);
    tree.attach(fall, root).unwrap();
    let mut h = Harness::new();
    tree.flush(&mut h.servers());
    for _ in 0..120 {
        tree.process(&mut h.servers(), DT);
        tree.flush(&mut h.servers());
    }
    let l = tree.get_as::<SurfaceLayer2D>(snow).unwrap();
    // 6 px a second at intensity 1 for two seconds: about 12 px.
    let flat = l.depth_at(40.0);
    assert!((11.0..=12.5).contains(&flat), "flat {flat}");
    assert!(l.depth_at(258.0) > flat + 2.0, "lee {}", l.depth_at(258.0));
    assert!(
        l.depth_at(156.0) < flat - 2.0,
        "windward {}",
        l.depth_at(156.0)
    );
    // Light snow is much slower than a blizzard.
    let mut s = Snowfall2D::new();
    s.blend_seconds = 0.0;
    s.intensity = 0.3;
    s.advance(0.0, Vec2::ZERO);
    let light = s.settle_amount(1.0);
    s.intensity = 1.0;
    s.advance(0.0, Vec2::ZERO);
    let blizzard = s.settle_amount(1.0);
    assert!((light - 0.045).abs() < 1e-4 && (blizzard - 0.5).abs() < 1e-6);
}
