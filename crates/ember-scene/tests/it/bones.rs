//! `Skeleton2D` and `Bone2D` (ADR-156): a character's parts stay together
//! in the draw order, and a bone keeps a rest pose.

use crate::common::Harness;
use ember_core::Color;
use ember_scene::prelude::*;
use ember_scene::{Bone2D, Shape2D, Skeleton2D};
use ember_servers::RecordedCall;
use glam::Vec2;

fn part(tree: &mut NodeTree, parent: NodeId, red: f32, z: f32) {
    let mut shape = Shape2D::default();
    shape.color = Color::new(red, 0.0, 0.0, 1.0);
    shape.z = z;
    let id = tree.insert(shape);
    tree.attach(id, parent).unwrap();
}

/// The red of each rect drawn, in order, as tenths.
fn drawn(tree: &mut NodeTree) -> Vec<i32> {
    let mut h = Harness::new();
    tree.flush(&mut h.servers());
    tree.draw(&mut DrawContext::new(&mut h.render));
    h.render
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { color, .. } => Some((color.r * 10.0).round() as i32),
            _ => None,
        })
        .collect()
}

#[test]
fn a_skeletons_parts_are_ordered_among_themselves() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    // Two characters, each with a far arm behind and a near arm in front.
    let mut skeletons = Vec::new();
    for first in [0.1, 0.4] {
        let skeleton = tree.insert(Skeleton2D::default());
        tree.attach(skeleton, root).unwrap();
        let hip = tree.insert(Bone2D::default());
        tree.attach(hip, skeleton).unwrap();
        part(&mut tree, hip, first + 0.1, 0.0);
        part(&mut tree, hip, first + 0.2, 1.0);
        part(&mut tree, hip, first, -1.0);
        skeletons.push(skeleton);
    }
    assert_eq!(drawn(&mut tree), [1, 2, 3, 4, 5, 6]);
    // The skeleton's z places the whole character.
    tree.get_as_mut::<Skeleton2D>(skeletons[0]).unwrap().z = 1.0;
    assert_eq!(drawn(&mut tree), [4, 5, 6, 1, 2, 3]);
}

#[test]
fn a_bone_goes_back_to_its_rest_pose() {
    let mut bone = Bone2D::default();
    bone.transform.rotation = 1.0;
    assert!(bone.rest().is_none());
    bone.reset_pose();
    assert_eq!(bone.transform.rotation, 1.0, "nothing to go back to");
    bone.set_rest();
    bone.transform.rotation = 2.0;
    bone.transform.position = Vec2::new(3.0, 4.0);
    bone.reset_pose();
    assert_eq!(bone.transform.rotation, 1.0);
    assert_eq!(bone.transform.position, Vec2::ZERO);
}
