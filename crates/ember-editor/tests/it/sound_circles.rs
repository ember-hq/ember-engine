//! The two circles of a sound with a distance (ADR-157): where they are
//! and what dragging their dots does.

use ember_editor::Document;
use ember_editor::app::gizmo::{self, Drag, Handle, Mode};
use ember_scene::builtin_classes;
use ember_servers::Camera2d;
use glam::Vec2;

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://circles",
    nodes: [
        (name: "World", class: "Node2D"),
        (name: "Fire", class: "Node2D", parent: ".", properties: {
            "position": Vec2(100.0, 50.0),
        }),
        (name: "Crackle", class: "AudioPlayer", parent: "Fire", properties: {
            "sound_near": Float(20.0),
            "sound_reach": Float(80.0),
        }),
        (name: "Plain", class: "AudioPlayer", parent: "Fire"),
    ],
)"#;

#[test]
fn a_sound_with_a_reach_has_two_dots_and_dragging_one_sets_it() {
    let dir = std::env::temp_dir().join(format!("ember-circles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.escene"), SCENE).unwrap();
    let mut doc = Document::open(dir.join("a.escene"), builtin_classes()).unwrap();
    let camera = Camera2d::IDENTITY;
    let id = doc.find("Fire/Crackle").unwrap();
    assert_eq!(
        gizmo::hearing_of(&doc, id),
        Some((Vec2::new(100.0, 50.0), 20.0, 80.0))
    );
    assert_eq!(
        gizmo::hearing_of(&doc, doc.find("Fire/Plain").unwrap()),
        None
    );
    let near = Vec2::new(120.0, 50.0);
    let reach = Vec2::new(180.0, 50.0);
    assert_eq!(
        gizmo::hit(&doc, id, Mode::Move, &camera, near),
        Some(Handle::Point(0))
    );
    assert_eq!(
        gizmo::hit(&doc, id, Mode::Move, &camera, reach),
        Some(Handle::Point(1))
    );
    let drag = |doc: &mut Document, dot, from: Vec2, to: Vec2| {
        let mut drag = Drag::new(doc, dot, Mode::Move, &[id], &camera, from);
        drag.update(doc, &camera, to, false, 0.0);
        doc.end_gesture();
        drag.readout.map(|r| r.text)
    };
    let said = drag(&mut doc, Handle::Point(1), reach, Vec2::new(100.0, 170.0));
    assert_eq!(said.as_deref(), Some("Heard to 120 px"));
    // The near one stays inside the far one.
    let said = drag(&mut doc, Handle::Point(0), near, Vec2::new(400.0, 50.0));
    assert_eq!(said.as_deref(), Some("Full within 119 px"));
    assert_eq!(
        gizmo::hearing_of(&doc, id),
        Some((Vec2::new(100.0, 50.0), 119.0, 120.0))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
