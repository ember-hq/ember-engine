//! `NodeTree::draw` keeps its list of draws from one frame to the next
//! and sorts it only when the walk left it out of order (v0.5 Q13,
//! ADR-133): a frame must not see what the frame before drew, and the
//! order must be the stable one, by z and then tree order.

use crate::common;
use common::*;
use ember_scene::prelude::*;
use ember_servers::MockRenderer;

fn draws(tree: &NodeTree, log: &Log) -> Vec<String> {
    log.lock().unwrap().clear();
    let mut render = MockRenderer::new();
    tree.draw(&mut DrawContext::new(&mut render));
    entries(log)
        .into_iter()
        .filter(|e| e.ends_with(":draw"))
        .collect()
}

#[test]
fn a_frame_draws_the_tree_as_it_is_now_not_as_it_was() {
    let log = new_log();
    let (mut tree, [_, a, _, _, b]) = sample_tree(&log);
    let mut h = Harness::new();
    tree.process(&mut h.servers(), 0.016);
    let all = ["root:draw", "a:draw", "a1:draw", "a2:draw", "b:draw"];
    assert_eq!(draws(&tree, &log), all);
    // The same again: nothing is left over from the frame before.
    assert_eq!(draws(&tree, &log), all);

    // A subtree gone: the list shrinks with the tree.
    tree.remove(a);
    assert_eq!(draws(&tree, &log), ["root:draw", "b:draw"]);

    // And grows again.
    let c = tree.insert(Recorder::new("c", &log));
    tree.attach(c, b).unwrap();
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(draws(&tree, &log), ["root:draw", "b:draw", "c:draw"]);
}

#[test]
fn z_orders_the_draws_and_tree_order_breaks_ties() {
    let log = new_log();
    let mut tree = NodeTree::new();
    let root = tree.insert(Recorder::new("root", &log));
    tree.set_root(root);
    // Tree order: front (z 5), then four at z 0, then back (z -5).
    let mut add = |name: &str, z: f32| {
        let mut node = Recorder::new(name, &log);
        node.z = z;
        let id = tree.insert(node);
        tree.attach(id, root).unwrap();
    };
    add("front", 5.0);
    for name in ["m1", "m2", "m3", "m4"] {
        add(name, 0.0);
    }
    add("back", -5.0);
    let mut h = Harness::new();
    tree.process(&mut h.servers(), 0.016);
    let sorted = [
        "back:draw",
        "root:draw",
        "m1:draw",
        "m2:draw",
        "m3:draw",
        "m4:draw",
        "front:draw",
    ];
    assert_eq!(draws(&tree, &log), sorted);
    assert_eq!(draws(&tree, &log), sorted, "the same on the kept list");
}
