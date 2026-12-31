//! Tile edits and the endless `ChunkedTileMap` (v0.5 T1, ADR-120):
//! game edits with autotiles, chunks made and dropped around the camera,
//! sparse edits, collision and shadows over chunk borders, and the
//! origin moving back near a camera that walked far.

use crate::common;

use common::Harness;
use ember_core::Variant;
use ember_core::math::Rect;
use ember_scene::{
    Autotile, Camera2D, ChunkBuffer, ChunkNeeded, ChunkRequest, ChunkedTileMap, CollisionShape2D,
    Decals2D, FrameTarget, KinematicBody2D, Node, Node2D, NodeContext, NodeId, NodeName, NodeTree,
    Snowfall2D, Tile, TileMap, TileSet,
};
use ember_servers::{Light, Outlines};
use glam::{Affine2, Vec2};
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;

fn set() -> Arc<TileSet> {
    Arc::new(
        TileSet::from_ron(
            r#"(tile_size: (16.0, 16.0), tiles: [
                (symbol: '#', name: "stone"),
                (symbol: 's', name: "snow"),
                (symbol: '~', name: "grass", collides: false),
            ])"#,
        )
        .unwrap(),
    )
}

/// A set whose terrain `a`…`p` picks one tile per mask.
fn terrain_set() -> Arc<TileSet> {
    let edges = "abcdefghijklmnop";
    let mut set = TileSet::new();
    for c in edges.chars() {
        set = set.with_tile(Tile::solid(c, &c.to_string(), ember_core::Color::WHITE));
    }
    set.autotile = Autotile::new(edges);
    Arc::new(set)
}

/// Ground from row 10 down, stone under row 12: the same every time.
fn hills(req: &ChunkRequest, out: &mut ChunkBuffer<'_>) {
    let r = req.rect;
    for x in r.x..r.x + r.w {
        // A little hill every 7 columns, from the seed.
        let top = 10 - ((x + req.seed).rem_euclid(7) == 0) as i64;
        out.fill_rect(x, top, 1, 2, Some('s'));
        out.fill_rect(x, top + 2, 1, 1000, Some('#'));
    }
}

fn map() -> ChunkedTileMap {
    let mut m = ChunkedTileMap::new(Vec2::splat(16.0), 8)
        .named("World")
        .with_tile_set(set())
        .with_generator(hills);
    m.load_radius = 1;
    m.unload_radius = 2;
    m.chunks_per_frame = 64;
    // These tests count chunks, so the clock must not cut a frame's
    // making short: on a slow machine (a CI runner) a chunk now and
    // then took over the 2 ms a frame has by default, and one outside
    // the view was left for a later frame.
    m.generate_budget_ms = f32::INFINITY;
    m
}

// --- TileMap game edits ---

#[test]
fn a_tile_map_edit_picks_autotiles_around_it() {
    let mut m = TileMap::new(5, 5, Vec2::splat(10.0)).with_tile_set(terrain_set());
    assert_eq!(m.place(2, 2, Some('a')), vec![(2, 2)]);
    // Alone: mask 0.
    assert_eq!(m.get_cell(2, 2), Some('a'));
    let changed = m.place(3, 2, Some('a'));
    // Left of it: right neighbour (2) → 'c'; it: left neighbour (8) → 'i'.
    assert_eq!(m.get_cell(2, 2), Some('c'));
    assert_eq!(m.get_cell(3, 2), Some('i'));
    assert_eq!(changed.len(), 2);
    m.erase_cell(3, 2);
    assert_eq!(m.get_cell(2, 2), Some('a'));
    assert_eq!(m.get_cell(3, 2), None);
    // Outside: nothing.
    assert!(m.place(-1, 0, Some('a')).is_empty());
    assert_eq!(m.get_cell(-1, 0), None);
}

#[test]
fn a_tile_map_fills_and_lists_a_rectangle() {
    let mut m = TileMap::new(6, 4, Vec2::splat(10.0)).with_tile_set(set());
    assert_eq!(m.fill_rect(1, 1, 3, 2, Some('#')), 6);
    assert_eq!(
        m.fill_rect(4, 3, 10, 10, Some('~')),
        2,
        "clipped to the map"
    );
    let cells = m.cells_in_rect(0, 0, 4, 2);
    assert_eq!(cells, vec![(1, 1, '#'), (2, 1, '#'), (3, 1, '#')]);
    assert_eq!(m.rows(), vec!["      ", " ###  ", " ###  ", "    ~~"]);
}

#[test]
fn tile_names_and_symbols_both_name_a_tile() {
    let s = set();
    assert_eq!(ember_scene::tile_symbol(Some(&s), "#"), Some('#'));
    assert_eq!(ember_scene::tile_symbol(Some(&s), "snow"), Some('s'));
    assert_eq!(ember_scene::tile_symbol(Some(&s), ""), Some(' '));
    assert_eq!(ember_scene::tile_symbol(Some(&s), "lava"), None);
}

// --- Chunks ---

#[test]
fn chunks_are_made_around_the_view_and_dropped_far_from_it() {
    let mut m = map();
    // 8-cell chunks of 16 px: 128 px each. A view over chunk (0, 0).
    m.update_view(Rect::new(10.0, 10.0, 100.0, 100.0));
    assert_eq!(m.loaded_chunks().len(), 9, "the chunk and one around");
    assert_eq!(m.get_cell(0, 10), Some('s'));
    assert_eq!(m.get_cell(1, 12), Some('#'));
    assert_eq!(m.get_cell(1, 9), None);
    // One chunk right: within the unload radius, nothing goes.
    m.update_view(Rect::new(138.0, 10.0, 100.0, 100.0));
    assert_eq!(m.loaded_chunks().len(), 12);
    // Far right: the first ones go.
    m.update_view(Rect::new(128.0 * 10.0, 10.0, 100.0, 100.0));
    assert!(!m.is_chunk_loaded((0, 0)));
    assert!(m.is_chunk_loaded((10, 0)));
    assert_eq!(m.loaded_chunks().len(), 9);
}

#[test]
fn a_wide_view_makes_no_chunk_it_drops_at_once() {
    let mut m = map();
    m.cell_size = Vec2::splat(8.0);
    // Over chunks 1 to 22 of 64 px: the 24 chunks to make end at 23, the
    // wider range to keep is cut to 24 around another middle.
    let view = Rect::new(70.0, 10.0, 22.0 * 64.0 - 12.0, 40.0);
    for _ in 0..10 {
        m.update_view(view);
    }
    assert!(m.is_chunk_loaded((0, 0)) && m.is_chunk_loaded((23, 0)));
    assert_eq!(m.update_view(view), 0, "settled");
    assert_eq!(m.stats().dropped_total, 0);
}

#[test]
fn chunk_rows_keep_an_endless_map_one_strip_tall() {
    let mut m = map();
    m.chunk_rows = 2;
    m.update_view(Rect::new(0.0, -500.0, 100.0, 2000.0));
    assert!(m.loaded_chunks().iter().all(|k| (0..2).contains(&k.1)));
    assert_eq!(m.loaded_chunks().len(), 6);
}

#[test]
fn margin_chunks_are_spread_over_frames_but_the_view_is_made_at_once() {
    let mut m = map();
    m.chunks_per_frame = 1;
    let made = m.update_view(Rect::new(10.0, 10.0, 300.0, 100.0));
    // The view touches chunks 0..=2 in row 0: three now, plus one more.
    assert_eq!(made, 4);
    assert_eq!(m.update_view(Rect::new(10.0, 10.0, 300.0, 100.0)), 1);
    let mut frames = 2;
    while m.update_view(Rect::new(10.0, 10.0, 300.0, 100.0)) > 0 {
        frames += 1;
    }
    assert_eq!(m.loaded_chunks().len(), 15);
    assert_eq!(frames, 12);
}

#[test]
fn edits_are_kept_per_chunk_and_only_where_they_differ() {
    let mut m = map();
    m.update_view(Rect::new(10.0, 10.0, 100.0, 100.0));
    m.place(3, 12, None); // dig
    m.place(4, 12, None);
    m.place(5, 12, None);
    m.place(1, 5, Some('#')); // build
    // Put back as it was: no longer an edit.
    m.place(1, 5, None);
    assert_eq!(m.edited_chunks(), vec![(0, 1)]);
    let Variant::Map(saved) = m.get_property("edits").unwrap() else {
        panic!("a map");
    };
    assert_eq!(
        saved.get("0,1"),
        Some(&Variant::Array(vec![Variant::String("3,4,3=".into())]))
    );
    // Dropped and made again: the hole is still there.
    m.update_view(Rect::new(128.0 * 20.0, 10.0, 100.0, 100.0));
    assert!(!m.is_chunk_loaded((0, 1)));
    assert_eq!(m.get_cell(4, 12), None, "known from the edits");
    m.update_view(Rect::new(10.0, 10.0, 100.0, 100.0));
    assert_eq!(m.get_cell(4, 12), None);
    assert_eq!(m.get_cell(6, 12), Some('#'));
}

#[test]
fn a_far_chunk_edit_saves_and_loads_into_a_new_map() {
    let far = 128.0 * 5000.0;
    let mut m = map();
    m.rebase_distance = 0.0;
    m.update_view(Rect::new(far, 0.0, 100.0, 100.0));
    let x = 5000 * 8 + 2;
    assert_eq!(m.get_cell(x, 12), Some('#'));
    m.place(x, 12, Some('~'));
    m.place(x, 3, Some('s'));
    let saved = m.get_property("edits").unwrap();

    let mut again = map();
    assert!(again.set_property("edits", &saved));
    assert_eq!(again.get_cell(x, 12), Some('~'), "known before it is made");
    again.update_view(Rect::new(far, 0.0, 100.0, 100.0));
    assert_eq!(again.get_cell(x, 12), Some('~'));
    assert_eq!(again.get_cell(x, 3), Some('s'));
    assert_eq!(again.get_cell(x + 1, 12), Some('#'));
    assert_eq!(again.get_property("edits"), Some(saved));
}

#[test]
fn an_edit_on_a_chunk_not_made_yet_waits_for_it() {
    let mut m = map();
    m.place(-100, 12, None);
    assert_eq!(m.edited_chunks(), vec![(-13, 1)]);
    m.update_view(Rect::new(-100.0 * 16.0, 100.0, 50.0, 50.0));
    assert_eq!(m.get_cell(-100, 12), None);
    assert_eq!(m.get_cell(-101, 12), Some('#'));
}

#[test]
fn edits_that_are_not_that_shape_are_refused() {
    let mut m = map();
    let bad = |s: &str| {
        let mut runs = std::collections::BTreeMap::new();
        runs.insert(
            "0,0".to_string(),
            Variant::Array(vec![Variant::String(s.into())]),
        );
        Variant::Map(runs)
    };
    assert!(!m.set_property("edits", &bad("1,2")));
    assert!(!m.set_property("edits", &bad("9,0=#")), "past the chunk");
    assert!(!m.set_property("edits", &bad("6,0,3=#")));
    assert!(m.set_property("edits", &bad("5,0,3=#")));
    assert_eq!(m.get_cell(7, 0), Some('#'));
}

#[test]
fn autotiles_join_over_chunk_borders() {
    let mut m = ChunkedTileMap::new(Vec2::splat(16.0), 4)
        .with_tile_set(terrain_set())
        .with_generator(|req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
            let r = req.rect;
            out.fill_rect(r.x, 0, r.w, 1, Some('a'));
        });
    m.rebase_distance = 0.0;
    while m.update_view(Rect::new(0.0, 0.0, 10.0, 10.0)) > 0 {}
    // Cell 3 is the last of chunk 0, cell 4 the first of chunk 1: both
    // have terrain left and right.
    assert_eq!(m.get_cell(3, 0), Some('k'));
    assert_eq!(m.get_cell(4, 0), Some('k'));
    assert!(m.edited_chunks().is_empty(), "picks are not edits");
    m.place(4, 0, None);
    assert_eq!(m.get_cell(3, 0), Some('i'), "lost its right neighbour");
    assert_eq!(m.edited_chunks(), vec![(0, 0), (1, 0)]);
}

#[test]
fn a_blob_edit_re_picks_the_corner_cells_over_chunk_borders() {
    let blob = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstu";
    let mut set = TileSet::new();
    for c in blob.chars() {
        set = set.with_tile(Tile::solid(c, &c.to_string(), ember_core::Color::WHITE));
    }
    set.autotile = Autotile::new(blob);
    let mut m = ChunkedTileMap::new(Vec2::splat(16.0), 4)
        .with_tile_set(Arc::new(set))
        .with_generator(|req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
            let r = req.rect;
            out.fill_rect(r.x, 0, r.w, 3, Some('A'));
        });
    m.rebase_distance = 0.0;
    while m.update_view(Rect::new(0.0, 0.0, 10.0, 10.0)) > 0 {}
    let tile = |mask: u8| {
        let i = ember_scene::tiles::BLOB_MASKS
            .iter()
            .position(|x| *x == mask)
            .unwrap();
        blob.chars().nth(i).unwrap()
    };
    assert_eq!(m.get_cell(3, 1), Some(tile(255)), "inside the band");
    // Cell (4, 0) is in the next chunk, up-right of (3, 1).
    let changed = m.place(4, 0, None);
    assert!(changed.contains(&(3, 1)), "{changed:?}");
    assert_eq!(m.get_cell(3, 1), Some(tile(255 - 16)));
}

#[test]
fn a_chunk_without_a_generator_is_asked_for_and_filled_by_a_handler() {
    #[derive(ember_macros::Node, Default)]
    #[class_name = "Filler"]
    struct Filler {
        name: String,
    }
    impl Node for Filler {
        fn ready(&mut self, ctx: &mut NodeContext) {
            let me = ctx.current_id();
            ctx.connect::<ChunkNeeded>(me, |ctx, s| {
                let r = s.request.rect;
                let m = ctx.tree().get_as_mut::<ChunkedTileMap>(s.node).unwrap();
                m.fill_rect(r.x, 6, r.w, 2, Some('#'));
            });
        }
    }
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let mut m = ChunkedTileMap::new(Vec2::splat(16.0), 8).with_tile_set(set());
    m.load_radius = 0;
    m.unload_radius = 0;
    let map = tree.insert(m);
    tree.attach(map, root).unwrap();
    let filler = tree.insert(Filler {
        name: "Filler".into(),
    });
    tree.attach(filler, root).unwrap();
    let mut h = Harness::new();
    tree.flush(&mut h.servers());
    tree.process(&mut h.servers(), DT);
    let m = tree.get_as::<ChunkedTileMap>(map).unwrap();
    // 800 × 600 at 128 px a chunk: 7 × 5.
    assert_eq!(m.loaded_chunks().len(), 35);
    assert_eq!(m.get_cell(3, 6), Some('#'), "filled at the end of the pass");
    // Finished right after its handlers: from now on, changes are edits.
    assert!(!m.is_chunk_generating((0, 0)));
    let m = tree.get_as_mut::<ChunkedTileMap>(map).unwrap();
    assert!(m.edited_chunks().is_empty());
    m.place(3, 6, None);
    assert_eq!(m.edited_chunks(), vec![(0, 0)]);
}

// --- In the tree: collision, shadows, walking far ---

struct World {
    tree: NodeTree,
    h: Harness,
    map: NodeId,
    walker: NodeId,
}

impl World {
    fn new(m: ChunkedTileMap) -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let world = tree.insert(Node2D::default().named("World"));
        tree.attach(world, root).unwrap();
        let mut m = m;
        m.collision_layer = 1;
        let map = tree.insert(m);
        tree.attach(map, world).unwrap();
        let walker = tree.insert(Node2D::new().at(Vec2::new(64.0, 100.0)).named("Walker"));
        tree.attach(walker, world).unwrap();
        let cam = tree.insert(Camera2D::new().following("../Walker"));
        tree.attach(cam, world).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Self {
            tree,
            h,
            map,
            walker,
        }
    }

    fn frame(&mut self) {
        self.tree.process(&mut self.h.servers(), DT);
        self.tree.physics_process(&mut self.h.servers(), DT);
        self.tree.flush(&mut self.h.servers());
    }

    fn map(&self) -> &ChunkedTileMap {
        self.tree.get_as::<ChunkedTileMap>(self.map).unwrap()
    }
}

#[test]
fn walking_a_hundred_chunks_keeps_few_chunks_and_every_frame_in_budget() {
    let mut m = map();
    m.chunks_per_frame = 2;
    m.rebase_distance = 0.0;
    // `map` takes the clock out, which this count needs too: the
    // chunks a slow frame left came due together later, eight in one
    // frame.
    let mut w = World::new(m);
    w.frame();
    let start = w.map().stats().made_total;
    let mut most = 0;
    let mut slowest = 0.0f64;
    // 100 chunks of 128 px at 32 px a frame: 400 frames.
    for _ in 0..400 {
        w.tree
            .get_as_mut::<Node2D>(w.walker)
            .unwrap()
            .transform
            .position
            .x += 32.0;
        w.frame();
        let s = w.map().stats();
        most = most.max(s.loaded);
        slowest = slowest.max(s.generate_ms_last);
        // At most one column of the view's own chunks, plus the budget.
        assert!(s.made_last <= 5 + 2, "made {} in one frame", s.made_last);
    }
    let s = w.map().stats();
    assert!(s.made_total - start >= 100 * 5, "made {}", s.made_total);
    assert!(most <= 11 * 9, "held at most {most}");
    assert!(s.dropped_total > 400);
    println!("slowest frame of making: {slowest:.3} ms; held at most {most} chunks");
}

#[test]
fn far_away_the_origin_moves_and_the_world_stays_where_it_was() {
    let mut m = map();
    m.rebase_distance = 2000.0;
    let mut w = World::new(m);
    w.frame();
    // Walk 50 000 px (2 km at 24 px a metre).
    for _ in 0..1000 {
        w.tree
            .get_as_mut::<Node2D>(w.walker)
            .unwrap()
            .transform
            .position
            .x += 50.0;
        w.frame();
        let p = w.tree.global_position(w.walker);
        assert!(p.x.abs() <= 2000.0 + 128.0 + 50.0, "small: {p}");
    }
    let m = w.map();
    assert!(m.origin().0 > 0);
    // The walker is over the cell 64 + 50 000 px away.
    let p = w
        .tree
        .get_as::<Node2D>(w.walker)
        .unwrap()
        .transform
        .position;
    let cell = m.world_to_cell(p).unwrap();
    assert_eq!(cell, ((64 + 50_000) / 16, 100 / 16));
    assert_eq!(m.get_cell(cell.0, 12), Some('#'));
    // The camera kept up: the view is still centred on the walker.
    let view = w.tree.view().unwrap();
    assert!((view.center - p).length() < 1.0, "{} vs {p}", view.center);
}

#[test]
fn marks_framed_points_and_snow_stay_where_they_were_on_screen() {
    let mut m = map();
    m.rebase_distance = 0.0;
    let mut w = World::new(m);
    let world = w.tree.parent(w.map).unwrap();
    let mut decals = Decals2D::new();
    for x in [40.0, 250.0, 260.0, 900.0] {
        decals.stamp("", Vec2::new(x, 50.0), 0.0);
    }
    let decals = w.tree.insert(decals);
    w.tree.attach(decals, world).unwrap();
    let mut snow = Snowfall2D::new();
    snow.intensity = 1.0;
    let snow = w.tree.insert(snow);
    w.tree.attach(snow, world).unwrap();
    let cam = w.tree.insert({
        let mut c = Camera2D::new().at(Vec2::new(300.0, 300.0));
        let ends = [Vec2::new(500.0, 100.0), Vec2::new(700.0, 200.0)];
        c.frame(ends.map(FrameTarget::Point).to_vec(), 10.0, 0.0);
        c
    });
    w.tree.attach(cam, world).unwrap();
    w.frame();

    // What the canvas shows, from its top-left corner.
    let seen = |w: &World| {
        let canvas = Vec2::new(800.0, 600.0);
        let corner = w.tree.view().unwrap().camera(canvas).offset;
        let shown = Rect::new(corner.x, corner.y, canvas.x, canvas.y);
        let marks: Vec<Vec2> = w
            .tree
            .get_as::<Decals2D>(decals)
            .unwrap()
            .stamps_in(Rect::new(-1e5, -1e5, 2e5, 2e5))
            .map(|s| s.pos - corner)
            .collect();
        let mut flakes = Vec::new();
        w.tree
            .get_as::<Snowfall2D>(snow)
            .unwrap()
            .flakes(shown, 0.0, &mut flakes);
        let mut flakes: Vec<(i32, i32)> = flakes
            .iter()
            .map(|(p, ..)| *p - corner)
            .map(|p| (p.x.round() as i32, p.y.round() as i32))
            .collect();
        flakes.sort_unstable();
        (marks, flakes)
    };
    let before = seen(&w);
    let center = w.tree.view().unwrap().center;
    assert_eq!(center, Vec2::new(600.0, 150.0), "between the two points");
    assert!(before.0.len() == 4 && before.1.len() > 20);

    // 24 cells of 16 px: not a whole number of the marks' own chunks.
    let mut map = w.map().clone();
    let moved = map.shift_origin(&mut w.tree, w.map, (24, 0));
    *w.tree.get_as_mut::<ChunkedTileMap>(w.map).unwrap() = map;
    assert_eq!(moved, Vec2::new(-384.0, 0.0));
    let after = seen(&w);
    assert_eq!(after, before);
    // Marks are found where they are now, and the oldest still goes first.
    let d = w.tree.get_as_mut::<Decals2D>(decals).unwrap();
    assert_eq!(d.stamps_in(Rect::new(500.0, 0.0, 50.0, 60.0)).count(), 1);
    d.max_stamps = 4;
    d.stamp("", Vec2::ZERO, 0.0);
    let left: Vec<f32> = d
        .stamps_in(Rect::new(-1e5, -1e5, 2e5, 2e5))
        .map(|s| s.pos.x)
        .collect();
    assert!(!left.contains(&(40.0 - 384.0)), "{left:?}");

    // And the camera goes on framing the same two places.
    w.frame();
    assert_eq!(w.tree.view().unwrap().center, center + moved);
}

#[derive(ember_macros::Node, Default)]
#[class_name = "Push"]
struct Push {
    name: String,
    body: NodeId,
}

impl Node for Push {
    fn physics_process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        if let Some(b) = ctx.tree().get_as_mut::<KinematicBody2D>(self.body) {
            b.velocity = Vec2::new(120.0, 400.0);
        }
        ctx.move_and_slide(self.body);
    }
}

#[test]
fn a_body_walks_over_chunk_borders_without_catching() {
    let mut m = map().with_generator(|req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
        let r = req.rect;
        out.fill_rect(r.x, 10, r.w, 1000, Some('#'));
    });
    m.rebase_distance = 0.0;
    let mut w = World::new(m);
    let root = w.tree.root().unwrap();
    let body = w
        .tree
        .insert(KinematicBody2D::new().at(Vec2::new(20.0, 140.0)));
    w.tree.attach(body, root).unwrap();
    let shape = w.tree.insert(CollisionShape2D::rect(Vec2::splat(12.0)));
    w.tree.attach(shape, body).unwrap();
    // The walker (and the camera) go first, so chunks are there.
    w.frame();
    let push = w.tree.insert(Push {
        name: "Push".into(),
        body,
    });
    w.tree.attach(push, root).unwrap();
    for _ in 0..240 {
        let x = w.tree.global_position(body).x;
        w.tree
            .get_as_mut::<Node2D>(w.walker)
            .unwrap()
            .transform
            .position
            .x = x;
        w.frame();
    }
    let b = w.tree.get_as::<KinematicBody2D>(body).unwrap();
    // Ground top at row 10 (160 px); it walked on past three chunk
    // borders (128 px each).
    assert!(b.transform.position.x > 400.0, "{:?}", b.transform.position);
    assert!(b.transform.position.y <= 160.0 - 6.0 + 0.01);
}

#[test]
fn collision_runs_join_over_chunk_borders() {
    let mut m = map();
    m.rebase_distance = 0.0;
    let mut w = World::new(m);
    w.frame();
    w.frame();
    // Row 12 is stone all along the chunks held: one run each row from
    // 12 down; rows 10 and 11 are snow (colliding) with hills above.
    let before = w.h.physics.len();
    let m = w.tree.get_as_mut::<ChunkedTileMap>(w.map).unwrap();
    m.place(20, 13, None);
    w.frame();
    // One run split in two: one more shape, nothing else rebuilt.
    assert_eq!(w.h.physics.len(), before + 1);
}

#[test]
fn shadows_run_on_over_chunk_borders() {
    let mut m = ChunkedTileMap::new(Vec2::splat(10.0), 4)
        .with_tile_set(set())
        .with_generator(|req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
            let r = req.rect;
            out.fill_rect(r.x, 5, r.w, 1, Some('#'));
        });
    m.collision_layer = 1;
    m.rebase_distance = 0.0;
    m.update_view(Rect::new(0.0, 0.0, 80.0, 80.0));
    let light = Light {
        center: Vec2::new(40.0, 20.0),
        radius: 25.0,
        color: ember_core::Color::WHITE,
        energy: 1.0,
        direction: 0.0,
        spread: std::f32::consts::TAU,
        softness: 0.0,
        shadows: true,
        blur: 0.0,
        height: ember_servers::LIGHT_HEIGHT,
    };
    let mut out = Outlines::new();
    m.occluders(Affine2::IDENTITY, &light, &mut out);
    // The top face of the wall under the light is one edge, though it
    // crosses the border between chunk 0 and chunk 1 at x = 40.
    let top: Vec<&[Vec2]> = out
        .iter()
        .filter(|e| e.len() == 2 && e[0].y == 50.0 && e[1].y == 50.0)
        .collect();
    assert_eq!(top.len(), 1, "{top:?}");
    let (a, b) = (top[0][0].x, top[0][1].x);
    assert!(a.min(b) < 40.0 && a.max(b) > 40.0, "{a} {b}");
}

/// Wave 3: an endless map holds rigid bodies too (P1's rigid world reads
/// its held chunks through T1's tile collider), and a dig under a
/// resting crate lets it fall into the hole.
#[test]
fn a_rigid_crate_rests_on_an_endless_map_and_falls_into_a_dig() {
    let mut w = World::new(map());
    // Ground top at row 10 (160 px), a hill every 7 columns: stand on
    // column 3 (x 48..64), well away from the hills at 0 and 7.
    let body = w
        .tree
        .insert(ember_scene::RigidBody2D::new().at(Vec2::new(56.0, 100.0)));
    let world = w.tree.parent(w.map).unwrap();
    w.tree.attach(body, world).unwrap();
    let shape = w
        .tree
        .insert(ember_scene::CollisionShape2D::rect(Vec2::splat(12.0)));
    w.tree.attach(shape, body).unwrap();
    for _ in 0..180 {
        w.frame();
    }
    let y = |w: &World| {
        w.tree
            .get_as::<ember_scene::RigidBody2D>(body)
            .unwrap()
            .transform
            .position
            .y
    };
    assert!((y(&w) - 154.0).abs() < 1.0, "rests on the snow: {}", y(&w));
    // Dig a 3-wide, 4-deep pit under it: only that changes, and the
    // crate falls in.
    let m = w.tree.get_as_mut::<ChunkedTileMap>(w.map).unwrap();
    m.fill_rect(2, 10, 3, 4, None);
    for _ in 0..180 {
        w.frame();
    }
    assert!((y(&w) - 218.0).abs() < 1.5, "fell into the pit: {}", y(&w));
}
