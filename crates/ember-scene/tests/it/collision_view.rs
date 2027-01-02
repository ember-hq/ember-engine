//! The collision shapes a tool draws over a running game (ADR-164).

use crate::common::Harness;
use ember_core::math::Rect;
use ember_scene::{
    Area2D, CollisionShape2D, HingeJoint2D, Node, Node2D, NodeId, NodeTree, OutlineKind,
    RigidBody2D, StaticBody2D, TileMap, TileSet, WorldView,
};
use ember_servers::Camera2d;
use glam::Vec2;
use std::sync::Arc;

fn add(tree: &mut NodeTree, parent: NodeId, node: impl Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

fn bounds(points: &[Vec2]) -> Rect {
    let low = points.iter().fold(Vec2::MAX, |a, &b| a.min(b));
    let high = points.iter().fold(Vec2::MIN, |a, &b| a.max(b));
    Rect::new(low.x, low.y, high.x - low.x, high.y - low.y)
}

#[test]
fn outlines_sit_where_things_collide() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let floor = add(
        &mut tree,
        root,
        StaticBody2D::new().at(Vec2::new(0.0, 100.0)),
    );
    let floor_shape = add(
        &mut tree,
        floor,
        CollisionShape2D::rect(Vec2::new(200.0, 20.0)),
    );
    // At rest on the floor: no overlap, yet it touches.
    let body = add(&mut tree, root, RigidBody2D::new().at(Vec2::new(0.0, 80.0)));
    let body_shape = add(&mut tree, body, CollisionShape2D::rect(Vec2::splat(20.0)));
    let area = add(&mut tree, root, Area2D::new().at(Vec2::new(500.0, 0.0)));
    let area_shape = add(&mut tree, area, CollisionShape2D::rect(Vec2::splat(30.0)));
    // Disabled, on top of the floor: it touches nothing.
    let mut off = CollisionShape2D::rect(Vec2::splat(20.0));
    off.disabled = true;
    let off = add(&mut tree, floor, off);
    let joint = add(&mut tree, root, HingeJoint2D::new());

    let seen = tree.collision_outlines();
    let of = |id: NodeId| seen.iter().find(|o| o.node == id).unwrap();
    assert_eq!(seen.len(), 5);
    assert_eq!(
        bounds(&of(floor_shape).points),
        Rect::new(-100.0, 90.0, 200.0, 20.0)
    );
    assert_eq!(
        bounds(&of(area_shape).points),
        Rect::new(485.0, -15.0, 30.0, 30.0)
    );
    let what = |id| (of(id).kind, of(id).touching);
    assert_eq!(what(floor_shape), (OutlineKind::Body, true));
    assert_eq!(what(body_shape), (OutlineKind::Body, true));
    assert_eq!(what(area_shape), (OutlineKind::Area, false));
    assert_eq!(what(off), (OutlineKind::Disabled, false));
    assert_eq!(what(joint), (OutlineKind::Joint, false));
}

#[test]
fn a_tile_maps_solid_tiles_are_outlined_where_it_stands() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let set =
        TileSet::from_ron(r#"(tile_size: (16.0, 16.0), tiles: [(symbol: '#', name: "ground")])"#)
            .unwrap();
    let mut map = TileMap::new(0, 0, Vec2::splat(16.0));
    map.set_rows(&["   ", "###"]);
    map.set_tile_set(Arc::new(set));
    map.collision_layer = 1;
    map.transform.position = Vec2::new(40.0, 100.0);
    let map = add(&mut tree, root, map);
    let seen = tree.collision_outlines();
    assert!(!seen.is_empty());
    assert!(
        seen.iter()
            .all(|o| o.node == map && o.kind == OutlineKind::Tile)
    );
    let all: Vec<Vec2> = seen.iter().flat_map(|o| o.points.clone()).collect();
    assert_eq!(bounds(&all), Rect::new(40.0, 116.0, 48.0, 16.0));
    // No collision layer: nothing bumps into it, nothing is drawn.
    tree.get_as_mut::<TileMap>(map).unwrap().collision_layer = 0;
    assert!(tree.collision_outlines().is_empty());
}

#[test]
fn a_tools_camera_changes_the_picture_and_not_the_games_view() {
    let mut h = Harness::new();
    let mut tree = NodeTree::with_root(Node2D::default());
    tree.flush(&mut h.servers());
    let size = Vec2::new(320.0, 180.0);
    assert_eq!(tree.world_camera(size), None);
    let view = WorldView::centered_on(Vec2::new(200.0, 90.0));
    tree.set_view(Some(view));
    let games = tree.world_camera(size).unwrap();
    assert_eq!(games, view.camera(size));
    let away = Camera2d {
        offset: Vec2::new(900.0, 0.0),
        zoom: 2.0,
    };
    tree.set_seen_from(Some(away));
    assert_eq!(tree.world_camera(size), Some(away));
    assert_eq!(tree.view(), Some(view));
    tree.set_seen_from(None);
    assert_eq!(tree.world_camera(size), Some(games));
}
