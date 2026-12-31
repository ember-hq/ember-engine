//! `Skeleton2D` and `Bone2D` (ADR-156): a character's parts stay together
//! in the draw order, and a bone keeps a rest pose.

use crate::common::Harness;
use ember_core::Color;
use ember_scene::prelude::*;
use ember_scene::{
    AnimationPlayer, Bone2D, Mesh2D, MeshFile, Reach2D, Shape2D, Skeleton2D, Spring2D,
};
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

/// An arm of two bones, 50 pixels each, along x.
fn arm(tree: &mut NodeTree, parent: NodeId) -> (NodeId, NodeId) {
    let mut upper = Bone2D::named(Bone2D::default(), "Upper");
    upper.length = 50.0;
    let upper = tree.insert(upper);
    tree.attach(upper, parent).unwrap();
    let mut lower = Bone2D::named(Bone2D::default(), "Lower");
    lower.length = 50.0;
    lower.transform.position = Vec2::new(50.0, 0.0);
    let lower = tree.insert(lower);
    tree.attach(lower, upper).unwrap();
    (upper, lower)
}

fn tip(tree: &NodeTree, bone: NodeId) -> Vec2 {
    let length = tree.get_as::<Bone2D>(bone).unwrap().length;
    tree.global_transform(bone)
        .transform_point2(Vec2::new(length, 0.0))
}

fn run(tree: &mut NodeTree, h: &mut Harness, frames: u32) {
    for _ in 0..frames {
        tree.process(&mut h.servers(), 1.0 / 60.0);
    }
}

#[test]
fn a_reach_puts_the_tip_on_the_target_mirrored_or_not() {
    for mirror in [1.0, -1.0] {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let mut skeleton = Skeleton2D::default();
        skeleton.transform.scale.x = mirror;
        let skeleton = tree.insert(skeleton);
        tree.attach(skeleton, root).unwrap();
        let (upper, lower) = arm(&mut tree, skeleton);
        let mut reach = Reach2D::default();
        reach.bone = "../Upper/Lower".into();
        reach.transform.position = Vec2::new(30.0, 60.0);
        let reach = tree.insert(reach);
        tree.attach(reach, skeleton).unwrap();
        let mut h = Harness::new();
        run(&mut tree, &mut h, 2);
        let target = tree.global_position(reach);
        assert!(tip(&tree, lower).distance(target) < 0.01, "{mirror}");
        // The other bend, the same place.
        let joint = tree.global_position(lower);
        tree.get_as_mut::<Reach2D>(reach).unwrap().flip = true;
        run(&mut tree, &mut h, 1);
        assert!(tip(&tree, lower).distance(target) < 0.01);
        assert!(tree.global_position(lower).distance(joint) > 10.0);
        // Too far: straight towards it.
        tree.get_as_mut::<Reach2D>(reach)
            .unwrap()
            .transform
            .position = Vec2::new(0.0, 500.0);
        run(&mut tree, &mut h, 1);
        assert!(tip(&tree, lower).distance(Vec2::new(0.0, 100.0)) < 0.1);
        // No weight: the pose it was given.
        tree.get_as_mut::<Reach2D>(reach).unwrap().weight = 0.0;
        run(&mut tree, &mut h, 1);
        for bone in [upper, lower] {
            let turn = tree.get_as::<Bone2D>(bone).unwrap().transform.rotation;
            assert!(turn.abs() < 1e-4, "{turn}");
        }
    }
}

#[test]
fn a_spring_lags_behind_and_settles_on_the_pose() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let mut tail = Bone2D::default();
    tail.length = 40.0;
    let tail = tree.insert(tail);
    tree.attach(tail, root).unwrap();
    let spring = tree.insert(Spring2D::default());
    tree.attach(spring, tail).unwrap();
    let mut h = Harness::new();
    run(&mut tree, &mut h, 2);
    let turn = |tree: &NodeTree| tree.get_as::<Bone2D>(tail).unwrap().transform.rotation;
    assert_eq!(turn(&tree), 0.0);
    // The joint jumps up: the tip stays behind, below.
    tree.get_as_mut::<Bone2D>(tail).unwrap().transform.position = Vec2::new(0.0, -20.0);
    run(&mut tree, &mut h, 1);
    assert!(turn(&tree) > 0.1, "{}", turn(&tree));
    run(&mut tree, &mut h, 300);
    assert!(turn(&tree).abs() < 0.01, "{}", turn(&tree));
    // A new pose is where it goes.
    tree.get_as_mut::<Bone2D>(tail).unwrap().transform.rotation = 1.0;
    run(&mut tree, &mut h, 300);
    assert!((turn(&tree) - 1.0).abs() < 0.01, "{}", turn(&tree));
}

#[test]
fn a_skeleton_puts_its_skin_on_and_takes_it_off() {
    let dir = std::env::temp_dir().join(format!("ember-skins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hero.eskin"),
        r#"(format: 1, skins: { "red": { "Art": { "color": Color(1.0, 0.0, 0.0, 1.0) } } })"#,
    )
    .unwrap();
    let assets = ember_assets::AssetServer::new(&dir).unwrap();
    let mut skeleton = Skeleton2D::default();
    skeleton.skins = "hero.eskin".into();
    skeleton.skin = "red".into();
    let mut tree = NodeTree::with_root(skeleton);
    let root = tree.root().unwrap();
    let art = tree.insert(Shape2D::default().named("Art"));
    tree.attach(art, root).unwrap();
    let mut h = Harness::new();
    let mut step = |tree: &mut NodeTree| {
        let mut servers = h.servers();
        servers.assets = Some(&assets);
        tree.process(&mut servers, 0.016);
    };
    let colour = |tree: &NodeTree| tree.get_as::<Shape2D>(art).unwrap().color;
    let own = colour(&tree);
    step(&mut tree);
    step(&mut tree);
    assert_eq!(colour(&tree), Color::new(1.0, 0.0, 0.0, 1.0));
    tree.get_as_mut::<Skeleton2D>(root).unwrap().skin.clear();
    step(&mut tree);
    assert_eq!(colour(&tree), own);
}

/// A 100×10 strip covered by a grid, on an arm of two bones along it.
fn strip() -> (NodeTree, NodeId, NodeId, NodeId) {
    let mut tree = NodeTree::with_root(Skeleton2D::default());
    let root = tree.root().unwrap();
    let (upper, lower) = arm(&mut tree, root);
    for bone in [upper, lower] {
        tree.get_as_mut::<Bone2D>(bone).unwrap().set_rest();
    }
    let picture = ember_core::Image::from_rgba8(100, 10, vec![255; 4000]).unwrap();
    let mut data = MeshFile::from_picture(&picture, 10.0).unwrap();
    let corners: Vec<Vec2> = data.vertices.iter().map(|&v| v.into()).collect();
    data.weigh(
        &[
            ("Upper".into(), Vec2::ZERO, Vec2::new(50.0, 0.0)),
            (
                "Upper/Lower".into(),
                Vec2::new(50.0, 0.0),
                Vec2::new(100.0, 0.0),
            ),
        ],
        &corners,
    );
    let mut mesh = Mesh2D::default();
    mesh.centered = false;
    mesh.set_data(data);
    let mesh = tree.insert(mesh);
    tree.attach(mesh, root).unwrap();
    (tree, upper, lower, mesh)
}

#[test]
fn a_mesh_covers_the_picture_and_bends_with_the_bones() {
    let (mut tree, _, lower, mesh) = strip();
    let data = tree.get_as::<Mesh2D>(mesh).unwrap().data().unwrap().clone();
    assert_eq!((data.vertices.len(), data.triangles.len()), (22, 20));
    for held in &data.weights {
        assert!((held.iter().map(|w| w.1).sum::<f32>() - 1.0).abs() < 1e-5);
    }
    // At rest nothing moves.
    Mesh2D::pose(&mut tree, mesh, None);
    let rest = tree.get_as::<Mesh2D>(mesh).unwrap().corners();
    for (now, &(x, y)) in rest.iter().zip(&data.vertices) {
        assert!(now.distance(Vec2::new(x, y)) < 1e-4);
    }
    // The elbow turns a quarter: the far end goes with it, the near stays.
    tree.get_as_mut::<Bone2D>(lower).unwrap().transform.rotation = std::f32::consts::FRAC_PI_2;
    Mesh2D::pose(&mut tree, mesh, None);
    let bent = tree.get_as::<Mesh2D>(mesh).unwrap().corners();
    let at = |x: f32| data.vertices.iter().position(|&v| v == (x, 0.0)).unwrap();
    assert!(bent[at(0.0)].distance(Vec2::ZERO) < 0.1);
    assert!(
        bent[at(100.0)].distance(Vec2::new(50.0, 50.0)) < 0.5,
        "{}",
        bent[at(100.0)]
    );
}

#[test]
fn painting_moves_a_corner_from_one_bone_to_another() {
    let mut data = MeshFile::default();
    data.bones = vec!["A".into(), "B".into()];
    data.vertices = vec![(0.0, 0.0)];
    data.weights = vec![vec![(0, 1.0)]];
    data.paint(0, 0, -0.5);
    assert_eq!(data.weight(0, 0), 1.0, "nothing else would hold it");
    data.paint(0, 1, 0.25);
    assert_eq!((data.weight(0, 0), data.weight(0, 1)), (0.75, 0.25));
    data.paint(0, 1, 1.0);
    assert_eq!((data.weight(0, 0), data.weight(0, 1)), (0.0, 1.0));
    assert!(MeshFile::from_ron(&data.to_ron().unwrap()).unwrap() == data);
}

#[test]
fn a_timeline_sets_another_player_running() {
    let dir = std::env::temp_dir().join(format!("ember-nested-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, node: &str, property: &str, keys: &str| {
        std::fs::write(
            dir.join(name),
            format!(
                r#"(format: 1, animations: {{ "go": (length: 1.0, tracks: [
                    Value(node: "{node}", property: "{property}", keys: [{keys}]) ]) }})"#
            ),
        )
        .unwrap();
    };
    file(
        "outer.eanim",
        "Face",
        "animation",
        r#"(at: 0.0, value: String("")), (at: 0.5, value: String("go"))"#,
    );
    file(
        "inner.eanim",
        ".",
        "rotation",
        "(at: 0.0, value: Float(0.0)), (at: 1.0, value: Float(1.0))",
    );
    let assets = ember_assets::AssetServer::new(&dir).unwrap();
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let player = |file: &str, autoplay: &str, name: &str| {
        let mut p = AnimationPlayer::default();
        p.file = file.into();
        p.autoplay = autoplay.into();
        p.set_name(name.into());
        p
    };
    let face = tree.insert(player("inner.eanim", "", "Face"));
    let outer = tree.insert(player("outer.eanim", "go", "Outer"));
    tree.attach(outer, root).unwrap();
    tree.attach(face, root).unwrap();
    let mut h = Harness::new();
    let mut run = |tree: &mut NodeTree, frames: u32| {
        for _ in 0..frames {
            let mut servers = h.servers();
            servers.assets = Some(&assets);
            tree.process(&mut servers, 0.1);
        }
    };
    run(&mut tree, 3);
    let turn = |tree: &NodeTree| tree.get_as::<Node2D>(root).unwrap().transform.rotation;
    assert_eq!(turn(&tree), 0.0, "not yet");
    run(&mut tree, 8);
    assert!(turn(&tree) > 0.3, "{}", turn(&tree));
}
