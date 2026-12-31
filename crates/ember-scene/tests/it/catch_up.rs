//! A node whose property a script wrote catches up once, at the end of
//! the pass (`NodeTree::touch`, `Node::catch_up`; v0.5 Q12, ADR-132).

use crate::common;
use common::*;
use ember_core::Object;
use ember_scene::prelude::*;
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Counts its `catch_up`s; `again` of them touch the node once more.
struct Late {
    name: String,
    caught: Arc<AtomicUsize>,
    again: usize,
}

impl Late {
    fn new(caught: &Arc<AtomicUsize>, again: usize) -> Self {
        Self {
            name: "late".into(),
            caught: caught.clone(),
            again,
        }
    }
}

impl Object for Late {
    fn class_name() -> &'static str {
        "Late"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl NodeName for Late {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Node for Late {
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.caught.fetch_add(1, Ordering::Relaxed);
        if self.again > 0 {
            self.again -= 1;
            let me = ctx.current_id();
            ctx.tree().touch(me);
        }
    }
}

#[test]
fn a_node_touched_many_times_catches_up_once() {
    let caught = Arc::new(AtomicUsize::new(0));
    let mut tree = NodeTree::new();
    let id = tree.insert(Late::new(&caught, 0));
    tree.set_root(id);
    let mut h = Harness::new();
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 0, "nothing wrote to it");

    for _ in 0..3 {
        tree.touch(id);
    }
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 1);

    // The pass is over: the node is not owed another.
    tree.process(&mut h.servers(), 0.016);
    tree.physics_process(&mut h.servers(), 1.0 / 60.0);
    assert_eq!(caught.load(Ordering::Relaxed), 1);

    // And it can be touched again.
    tree.touch(id);
    tree.physics_process(&mut h.servers(), 1.0 / 60.0);
    assert_eq!(caught.load(Ordering::Relaxed), 2);
}

#[test]
fn a_node_touched_while_it_catches_up_is_owed_the_next_pass() {
    let caught = Arc::new(AtomicUsize::new(0));
    let mut tree = NodeTree::new();
    let id = tree.insert(Late::new(&caught, 1));
    tree.set_root(id);
    let mut h = Harness::new();
    tree.touch(id);
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 1, "once a pass");
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 2, "what it asked for");
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 2);
}

#[test]
fn a_node_that_is_gone_is_not_touched() {
    let caught = Arc::new(AtomicUsize::new(0));
    let mut tree = NodeTree::new();
    let root = tree.insert(Late::new(&caught, 0));
    tree.set_root(root);
    let child = tree.insert(Late::new(&caught, 0));
    tree.attach(child, root).unwrap();
    let mut h = Harness::new();
    tree.process(&mut h.servers(), 0.016);

    tree.touch(child);
    tree.remove(child);
    tree.touch(child);
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), 0);
}

/// Every node of a big tree written twice in one pass: each catches up
/// once. The size is also a guard on the cost: when `touch` looked
/// through its list, the work here grew with the square of `N`.
#[test]
fn many_nodes_touched_in_one_pass_each_catch_up_once() {
    const N: usize = 60_000;
    let caught = Arc::new(AtomicUsize::new(0));
    let mut tree = NodeTree::new();
    let root = tree.insert(Late::new(&caught, 0));
    tree.set_root(root);
    let ids: Vec<NodeId> = (0..N)
        .map(|_| {
            let id = tree.insert(Late::new(&caught, 0));
            tree.attach(id, root).unwrap();
            id
        })
        .collect();
    let mut h = Harness::new();
    tree.process(&mut h.servers(), 0.016);

    for _ in 0..2 {
        for &id in &ids {
            tree.touch(id);
        }
    }
    tree.process(&mut h.servers(), 0.016);
    assert_eq!(caught.load(Ordering::Relaxed), N);
}
