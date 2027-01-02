//! What a tool sees of a `NavMap2D` (ADR-165): its free places, and what
//! closes the way.

use ember_core::math::Rect;
use ember_core::rng::Rng;
use ember_scene::{
    CollisionShape2D, NavAgent2D, NavMap2D, NavMode, Node, Node2D, NodeId, NodeTree, StaticBody2D,
};
use glam::Vec2;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn add(tree: &mut NodeTree, parent: NodeId, node: impl Node) -> NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

fn wall(tree: &mut NodeTree, at: Vec2, size: Vec2) -> NodeId {
    let root = tree.root().unwrap();
    let id = add(tree, root, StaticBody2D::new().at(at));
    add(tree, id, CollisionShape2D::rect(size));
    id
}

fn world(size: Vec2, mode: NavMode) -> (NodeTree, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let mut map = NavMap2D::new();
    (map.size, map.cell_size, map.mode) = (size, 8.0, mode);
    let root = tree.root().unwrap();
    let map = add(&mut tree, root, map);
    (tree, map)
}

const MODES: [NavMode; 2] = [NavMode::Grid, NavMode::Mesh];

/// A door in a wall is named and the wall after it; with a second door
/// beside it closed as well, either; behind two doors, both.
#[test]
fn what_closes_the_way_is_named() {
    for mode in MODES {
        let (mut tree, map) = world(v(400.0, 200.0), mode);
        let (from, to) = (v(40.0, 100.0), v(360.0, 100.0));
        let wide = wall(&mut tree, v(120.0, 60.0), v(16.0, 120.0));
        let low = wall(&mut tree, v(120.0, 180.0), v(16.0, 40.0));
        let why = |tree: &NodeTree| {
            let mut now = tree.nav_map(map).unwrap();
            assert_eq!(now.path(from, to), None, "{mode:?}");
            tree.why_no_way(map, &now, from, to)
        };
        assert!(tree.nav_map(map).unwrap().path(from, to).is_some());
        let door = wall(&mut tree, v(120.0, 140.0), v(8.0, 40.0));
        let one = why(&tree);
        let nodes: Vec<NodeId> = one.blockers.iter().map(|b| b.0).collect();
        assert!(one.alone && one.end.is_none(), "{mode:?}: {one:?}");
        assert_eq!(nodes[0], door, "{mode:?}: {one:?}");
        assert!(!nodes.contains(&wide) || nodes.len() > 1);
        let at = one.blockers[0].1;
        assert!(
            (at.x - 120.0).abs() < 16.0 && (at.y - 140.0).abs() < 24.0,
            "{at}"
        );
        assert_eq!(one.gap, None, "{mode:?}");

        wall(&mut tree, v(240.0, 60.0), v(16.0, 120.0));
        wall(&mut tree, v(240.0, 180.0), v(16.0, 40.0));
        let second = wall(&mut tree, v(240.0, 140.0), v(8.0, 40.0));
        let two = why(&tree);
        let nodes: Vec<NodeId> = two.blockers.iter().map(|b| b.0).collect();
        assert!(!two.alone && nodes.len() >= 2, "{mode:?}: {two:?}");
        let first = [door, wide, low].iter().any(|n| nodes.contains(n));
        assert!(first, "{mode:?}: {two:?}");
        assert!(nodes.iter().any(|n| *n >= second || *n > door));
    }
}

/// A gap that is there, but not for one so wide.
#[test]
fn a_gap_too_narrow_is_measured() {
    for mode in MODES {
        let (mut tree, map) = world(v(200.0, 200.0), mode);
        let up = wall(&mut tree, v(100.0, 47.0), v(16.0, 94.0));
        let down = wall(&mut tree, v(100.0, 152.0), v(16.0, 96.0));
        let (from, to) = (v(40.0, 100.0), v(160.0, 100.0));
        let now = tree.nav_map(map).unwrap();
        let why = tree.why_no_way(map, &now, from, to);
        let (at, fits) = why.gap.expect("there is one");
        assert!(fits > 2.0 && fits <= 5.0, "{mode:?}: {fits}");
        assert!(at.distance(v(100.0, 99.0)) < 16.0, "{mode:?}: {at}");
        assert!(why.blockers.iter().all(|(n, _)| [up, down].contains(n)));
        // And so it is.
        tree.get_as_mut::<NavMap2D>(map).unwrap().agent_radius = fits - 0.1;
        assert!(
            tree.nav_map(map).unwrap().path(from, to).is_some(),
            "{mode:?}"
        );
    }
}

#[test]
fn an_end_in_a_wall_or_off_the_map_is_said() {
    for mode in MODES {
        let (mut tree, map) = world(v(200.0, 200.0), mode);
        let rock = wall(&mut tree, v(150.0, 100.0), v(90.0, 90.0));
        let now = tree.nav_map(map).unwrap();
        let (from, rocks) = (v(20.0, 20.0), v(150.0, 100.0));
        let why = tree.why_no_way(map, &now, from, rocks);
        assert_eq!((why.end, why.blockers), (Some(rocks), vec![(rock, rocks)]));
        let why = tree.why_no_way(map, &now, v(900.0, 0.0), from);
        assert_eq!((why.end, why.blockers), (Some(v(900.0, 0.0)), vec![]));
        // Too dear to walk: nobody is to blame.
        if mode == NavMode::Grid {
            let now = tree.get_as_mut::<NavMap2D>(map).unwrap();
            now.set_cost(v(60.0, 100.0), v(16.0, 400.0), 0.0).unwrap();
            let now = tree.nav_map(map).unwrap();
            let why = tree.why_no_way(map, &now, v(20.0, 20.0), v(90.0, 20.0));
            assert_eq!((why.end, why.blockers, why.alone), (None, vec![], false));
        }
    }
}

/// The pieces to draw are the places where one can walk, near and far, and
/// few of them for a part of a large map.
#[test]
fn the_free_places_are_where_one_can_walk() {
    let mut rng = Rng::new(9);
    for mode in MODES {
        let (mut tree, map) = world(v(400.0, 400.0), mode);
        let mut some = || v(rng.next_f32() * 400.0, rng.next_f32() * 400.0);
        for _ in 0..12 {
            wall(&mut tree, some(), some() / 5.0 + 4.0);
        }
        let now = tree.nav_map(map).unwrap();
        assert!(tree.get_as::<NavMap2D>(map).unwrap().revision() == 0);
        let seen = Rect::new(100.0, 50.0, 150.0, 120.0);
        let pieces = now.free_places(seen, 0.0);
        let inside = |p: Vec2| {
            pieces
                .iter()
                .any(|q| (0..4).all(|i| (q[(i + 1) % 4] - q[i]).perp_dot(p - q[i]) >= -0.02))
        };
        for _ in 0..3000 {
            let p = some();
            if seen.contains(p) {
                assert_eq!(inside(p), now.can_walk(p), "{mode:?}: {p}");
            }
        }
    }
    let (tree, map) = world(v(8192.0, 8192.0), NavMode::Grid);
    let now = tree.nav_map(map).unwrap();
    assert_eq!(
        now.free_places(Rect::new(0.0, 0.0, 8192.0, 8192.0), 64.0)
            .len(),
        1
    );
    let (mut tree, map) = world(v(1600.0, 1600.0), NavMode::Grid);
    for i in 0..400 {
        let at = v((i % 20) as f32, (i / 20) as f32) * 80.0 + 40.0;
        wall(&mut tree, at, v(20.0, 20.0));
    }
    let now = tree.nav_map(map).unwrap();
    let all = Rect::new(0.0, 0.0, 1600.0, 1600.0);
    let (near, far) = (
        now.free_places(all, 0.0).len(),
        now.free_places(all, 64.0).len(),
    );
    assert!(near > 300 && far < 320, "{near} {far}");
}

#[test]
fn a_tool_finds_the_map_an_agent_takes() {
    let (mut tree, map) = world(v(200.0, 200.0), NavMode::Grid);
    let root = tree.root().unwrap();
    let mut agent = NavAgent2D::new().at(v(50.0, 50.0));
    let named = {
        agent.map = "../Other".into();
        add(&mut tree, root, agent.clone())
    };
    agent.map.clear();
    let free = add(&mut tree, root, agent);
    assert_eq!(tree.nav_map_of(free), Some(map));
    assert_eq!(tree.nav_map_of(named), None);
    assert_eq!(tree.nav_map_of(map), None);
    assert_eq!(tree.nav_map_at(v(999.0, 0.0), 8.0), Some(map));
}
