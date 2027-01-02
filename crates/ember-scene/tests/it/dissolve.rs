//! `Dissolve2D` (ADR-158): one look at either end, both on layers in
//! between, each as one block.

use ember_core::math::Rect;
use ember_core::{Color, MainLoop, Variant};
use ember_scene::{Dissolve2D, Node2D, NodeName, NodeTree, SceneLoop, Shape2D};
use ember_servers::{MockAudio, MockRenderer, RecordedCall};
use glam::Vec2;

const DAY: Color = Color::new(1.0, 1.0, 0.0, 1.0);
const NIGHT: Color = Color::new(0.0, 0.0, 1.0, 1.0);
const OVER: Color = Color::new(0.0, 1.0, 0.0, 1.0);

fn rect(color: Color, z: f32) -> Shape2D {
    let mut s = Shape2D::rect(Vec2::splat(10.0), color);
    s.z = z;
    s
}

/// A dissolve at `progress` between a day and a night look, each with a
/// child drawn higher up, and a shape over them all.
fn game(progress: f32, nested: bool) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let add = |tree: &mut NodeTree, parent, node: Shape2D| {
        let id = tree.insert(node);
        tree.attach(id, parent).unwrap();
        id
    };
    let mut parent = root;
    if nested {
        let outer = tree.insert(Dissolve2D::default().at(0.5));
        tree.attach(outer, root).unwrap();
        parent = outer;
    }
    let both = tree.insert(Dissolve2D::default().at(progress));
    tree.attach(both, parent).unwrap();
    // The night's child is drawn under the day's by z: blocks keep them
    // apart all the same.
    let day = add(&mut tree, both, rect(DAY, 0.0));
    add(&mut tree, day, rect(DAY, 5.0));
    let night = add(&mut tree, both, rect(NIGHT, 0.0));
    add(&mut tree, night, rect(NIGHT, 1.0));
    add(&mut tree, root, rect(OVER, 2.0));
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 200.0, 100.0),
    );
    g.init();
    g.process(0.016);
    g.draw();
    g
}

/// The frame as words: `[` a layer, `]p,i` its end with the shader's
/// progress and inverse, and each rect's colour.
fn frame(g: &SceneLoop<MockRenderer, MockAudio>) -> String {
    let word = |c: &RecordedCall| match c {
        RecordedCall::BeginLayer { .. } => Some("[".to_string()),
        // `inverse` is the last of the built-in's parameters.
        RecordedCall::EndLayer { values, .. } => {
            Some(format!("]{},{}", values[0][0], values[values.len() - 1][0]))
        }
        RecordedCall::DrawRect { color, .. } => Some(
            match *color {
                DAY => "day",
                NIGHT => "night",
                OVER => "over",
                _ => return None,
            }
            .to_string(),
        ),
        _ => None,
    };
    let words: Vec<String> = g.rendering().calls().iter().filter_map(word).collect();
    words.join(" ")
}

#[test]
fn one_look_at_either_end_and_no_layer() {
    assert_eq!(frame(&game(0.0, false)), "day over day");
    assert_eq!(frame(&game(1.0, false)), "night night over");
}

#[test]
fn both_looks_in_between_each_as_one_block() {
    assert_eq!(
        frame(&game(0.25, false)),
        "[ day day ]0.25,0 [ night night ]0.25,1 over"
    );
}

#[test]
fn a_dissolve_inside_a_look_shows_its_nearer_one() {
    // The outer one's first look is the inner dissolve; it has no second.
    assert_eq!(frame(&game(0.7, true)), "[ night night ]0.5,0 over");
}

#[test]
fn progress_is_a_property_to_key() {
    let mut d = Dissolve2D::default();
    assert!(d.set_property("progress", &Variant::Float(0.5)));
    assert_eq!(
        d.get_property("progress"),
        Some(Variant::Float(f64::from(0.5_f32)))
    );
}

#[test]
fn an_animation_key_sets_a_whole_number_shader_setting() {
    use ember_scene::animation::{read_property, write_property};
    let mut node = Dissolve2D::default();
    // Between two whole numbers an animation has a fraction to write.
    for (value, want) in [(Variant::Float(2.0), 2), (Variant::Int(1), 1)] {
        assert!(write_property(&mut node, "material_params/pattern", &value));
        assert_eq!(
            read_property(&node, "material_params/pattern"),
            Some(Variant::Int(want))
        );
    }
}
