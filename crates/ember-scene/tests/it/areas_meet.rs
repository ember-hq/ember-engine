//! Areas meet areas (ADR-165): `AreaEntered`, `AreaExited` and
//! `overlapping_areas`, beside the bodies' own signals.

use crate::common::Harness;
use ember_scene::{
    Area2D, AreaEntered, AreaExited, BodyEntered, BodyExited, CollisionShape2D, Node, Node2D,
    NodeId, NodeTree, StaticBody2D,
};
use glam::Vec2;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    In(NodeId, NodeId),
    Out(NodeId, NodeId),
    BodyIn(NodeId, NodeId),
    BodyOut(NodeId, NodeId),
}
use Said::{BodyIn, BodyOut, In, Out};

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    log: Arc<Mutex<Vec<Said>>>,
}

impl World {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let log: Arc<Mutex<Vec<Said>>> = Arc::default();
        let l = log.clone();
        tree.connect::<AreaEntered>(root, move |_, e| {
            l.lock().unwrap().push(In(e.area, e.other));
        });
        let l = log.clone();
        tree.connect::<AreaExited>(root, move |_, e| {
            l.lock().unwrap().push(Out(e.area, e.other));
        });
        let l = log.clone();
        tree.connect::<BodyEntered>(root, move |_, e| {
            l.lock().unwrap().push(BodyIn(e.area, e.body));
        });
        let l = log.clone();
        tree.connect::<BodyExited>(root, move |_, e| {
            l.lock().unwrap().push(BodyOut(e.area, e.body));
        });
        Self {
            tree,
            h: Harness::new(),
            root,
            log,
        }
    }

    fn add(&mut self, parent: NodeId, node: impl Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    /// An area of 20 by 20 pixels.
    fn area(&mut self, x: f32) -> NodeId {
        let id = self.add(self.root, Area2D::new().at(Vec2::new(x, 0.0)));
        self.add(id, CollisionShape2D::rect(Vec2::splat(20.0)));
        id
    }

    fn get(&mut self, id: NodeId) -> &mut Area2D {
        self.tree.get_as_mut::<Area2D>(id).unwrap()
    }

    fn step(&mut self) -> Vec<Said> {
        self.tree.physics_process(&mut self.h.servers(), 1.0 / 60.0);
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

#[test]
fn two_areas_meet_once_and_part_once() {
    let mut w = World::new();
    let (a, b) = (w.area(0.0), w.area(100.0));
    // A second shape: still met once, and never by itself.
    w.add(a, CollisionShape2D::circle(9.0));
    assert_eq!(w.step(), []);
    w.get(b).transform.position.x = 15.0;
    assert_eq!(w.step(), [In(a, b), In(b, a)]);
    assert_eq!(w.get(a).overlapping_areas(), [b]);
    assert_eq!(w.get(b).overlapping_areas(), [a]);
    assert!(w.get(a).overlapping_bodies().is_empty());
    assert_eq!(w.step(), []);
    // Side by side is not in, as for a body.
    w.get(b).transform.position.x = 20.0;
    assert_eq!(w.step(), [Out(a, b), Out(b, a)]);
    assert!(w.get(a).overlapping_areas().is_empty());
}

#[test]
fn an_area_sees_by_its_mask_and_while_it_monitors() {
    let mut w = World::new();
    let (a, b) = (w.area(0.0), w.area(5.0));
    w.get(b).collision_layer = 2;
    assert_eq!(w.step(), [In(b, a)], "layer 2 is not in mask 1");
    w.get(a).collision_mask = 3;
    assert_eq!(w.step(), [In(a, b)]);
    // It sees nothing more, and is still seen.
    w.get(b).monitoring = false;
    assert_eq!(w.step(), [Out(b, a)]);
    assert!(w.get(b).overlapping_areas().is_empty());
    assert_eq!(w.get(a).overlapping_areas(), [b]);
    w.get(b).monitoring = true;
    assert_eq!(w.step(), [In(b, a)]);
}

#[test]
fn freeing_hiding_moving_and_pausing() {
    let mut w = World::new();
    let (a, b) = (w.area(0.0), w.area(5.0));
    assert_eq!(w.step(), [In(a, b), In(b, a)]);
    // Hidden: it still runs.
    w.get(b).visible = false;
    assert_eq!(w.step(), []);
    // Under another parent, at the same place: nothing came or went.
    let group = w.add(w.root, Node2D::default());
    w.tree.reparent(b, group).unwrap();
    assert_eq!(w.step(), []);
    // Moved with it.
    w.tree
        .get_as_mut::<Node2D>(group)
        .unwrap()
        .transform
        .position
        .x = 200.0;
    assert_eq!(w.step(), [Out(a, b), Out(b, a)]);
    w.tree
        .get_as_mut::<Node2D>(group)
        .unwrap()
        .transform
        .position
        .x = 0.0;
    // Paused: left as it is.
    w.tree.set_paused(true);
    assert_eq!(w.step(), []);
    w.tree.set_paused(false);
    assert_eq!(w.step(), [In(a, b), In(b, a)]);
    // A disabled shape.
    let shape = w.tree.children(b)[0];
    let disable = |w: &mut World, on| {
        w.tree
            .get_as_mut::<CollisionShape2D>(shape)
            .unwrap()
            .disabled = on;
    };
    disable(&mut w, true);
    assert_eq!(w.step(), [Out(a, b), Out(b, a)]);
    disable(&mut w, false);
    assert_eq!(w.step().len(), 2);
    // Freed: the one left says so, the one gone says nothing.
    w.tree.remove(b);
    assert_eq!(w.step(), [Out(a, b)]);
    assert!(w.get(a).overlapping_areas().is_empty());
    assert_eq!(w.step(), []);
}

/// An area that outlives its scene says the old one's areas went.
#[test]
fn a_scene_change_ends_what_was_in_a_kept_area() {
    let mut w = World::new();
    let (kept, old) = (w.area(0.0), w.area(5.0));
    w.tree.make_persistent(kept).unwrap();
    w.step();
    assert_eq!(w.step(), [], "kept, it still holds the other");
    assert_eq!(w.get(kept).overlapping_areas(), [old]);
    let log = w.log.clone();
    w.tree.connect::<AreaExited>(kept, move |_, e| {
        log.lock().unwrap().push(Out(e.area, e.other));
    });
    let next = w.tree.insert(Node2D::default());
    w.tree.remove(w.root);
    w.tree.set_root(next);
    assert_eq!(w.step(), [Out(kept, old)]);
    assert!(w.get(kept).overlapping_areas().is_empty());
}

/// The bodies' signals come as they did, and before the areas'; exits come
/// first, areas in tree order, others by id.
#[test]
fn bodies_first_then_areas_in_order() {
    let mut w = World::new();
    let (a, b, c) = (w.area(0.0), w.area(5.0), w.area(100.0));
    let wall = w.add(w.root, StaticBody2D::new());
    w.add(wall, CollisionShape2D::rect(Vec2::splat(4.0)));
    assert_eq!(
        w.step(),
        [BodyIn(a, wall), BodyIn(b, wall), In(a, b), In(b, a)]
    );
    // `c` and `b` change places.
    w.get(c).transform.position.x = -5.0;
    w.get(b).transform.position.x = 100.0;
    assert_eq!(
        w.step(),
        [
            BodyOut(b, wall),
            BodyIn(c, wall),
            Out(a, b),
            In(a, c),
            Out(b, a),
            In(c, a)
        ]
    );
    assert_eq!(w.get(a).overlapping_bodies(), [wall]);
}

/// The sorted look finds what comparing every two does.
#[test]
fn a_crowd_of_areas_meets_as_each_two_do() {
    let mut w = World::new();
    let places: Vec<Vec2> = (0..80u32)
        .map(|i| {
            let n = i.wrapping_mul(2654435761);
            Vec2::new((n % 197) as f32, (n / 197 % 211) as f32)
        })
        .collect();
    let ids: Vec<NodeId> = (places.iter().enumerate())
        .map(|(i, at)| {
            let id = w.add(w.root, Area2D::new().at(*at));
            w.add(id, CollisionShape2D::rect(Vec2::new(10.0 + i as f32, 12.0)));
            id
        })
        .collect();
    w.step();
    let mut pairs = 0;
    for (i, a) in places.iter().enumerate() {
        let mut want: Vec<NodeId> = (places.iter().enumerate())
            .filter(|(j, b)| {
                let wide = 10.0 + (i + j) as f32 / 2.0;
                i != *j && (a.x - b.x).abs() < wide && (a.y - b.y).abs() < 12.0
            })
            .map(|(j, _)| ids[j])
            .collect();
        want.sort_unstable();
        pairs += want.len();
        assert_eq!(w.get(ids[i]).overlapping_areas(), want, "area {i}");
    }
    assert!(pairs > 50, "{pairs}");
}
