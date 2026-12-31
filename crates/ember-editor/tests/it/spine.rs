//! Spine import (ADR-156), on a small export written by hand: an arm of
//! two bones with a weighted sleeve, a swapped hand, IK and an animation.

use ember_core::Variant;
use ember_editor::Document;
use ember_editor::spine::import;
use ember_scene::animation::{AnimationFile, Track, sample};
use ember_scene::{MeshFile, SkinFile};
use glam::Vec2;
use std::path::PathBuf;

const ATLAS: &str = "page.png
size: 64,32
filter: Linear,Linear
pma: false
sleeve
bounds: 0, 0, 40, 10
hand
bounds: 40, 0, 6, 10
rotate: 90
fist
bounds: 0, 12, 8, 8
";

const SKELETON: &str = r##"{
 "skeleton": { "spine": "4.1.0" },
 "bones": [
  { "name": "root" },
  { "name": "upper", "parent": "root", "x": 10, "y": 20, "rotation": 90, "length": 50 },
  { "name": "lower", "parent": "upper", "x": 50, "rotation": -90, "length": 40 },
  { "name": "goal", "parent": "root", "x": 60, "y": 70 }
 ],
 "slots": [
  { "name": "sleeve", "bone": "upper", "attachment": "sleeve" },
  { "name": "hand", "bone": "lower", "attachment": "hand" }
 ],
 "ik": [ { "name": "arm", "bones": ["upper", "lower"], "target": "goal", "mix": 0.5 } ],
 "skins": [
  { "name": "default", "attachments": {
    "sleeve": { "sleeve": { "type": "mesh",
      "uvs": [0, 0, 1, 0, 1, 1],
      "triangles": [0, 1, 2],
      "vertices": [ 1, 1, 0, 5, 1,   1, 2, 40, 5, 1,   2, 1, 50, -5, 0.5, 2, 0, -5, 0.5 ] } },
    "hand": { "hand": { "x": 5, "y": 2, "rotation": 30, "width": 10, "height": 6 },
              "fist": { "width": 8, "height": 8 } }
  } },
  { "name": "gold", "attachments": { "hand": { "hand": { "path": "fist" } } } }
 ],
 "events": { "wave": {} },
 "animations": {
  "idle": {
   "bones": {
    "upper": { "rotate": [ { "value": 0, "curve": [0.25, 0, 0.75, 30] }, { "time": 1, "value": 30 } ] },
    "lower": { "translate": [ {}, { "time": 1, "x": 4, "y": 6 } ] }
   },
   "slots": { "hand": { "attachment": [ { "time": 0.5, "name": "fist" } ] } },
   "drawOrder": [ { "time": 0.5, "offsets": [ { "slot": "sleeve", "offset": 1 } ] } ],
   "attachments": { "default": { "sleeve": { "sleeve": { "deform": [
     {}, { "time": 1, "offset": 0, "vertices": [0, 3] } ] } } } },
   "events": [ { "time": 0.25, "name": "wave" } ]
  }
 }
}"##;

fn game(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ember-spine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("export")).unwrap();
    std::fs::write(
        dir.join("game.eproject"),
        r#"(format: 1, name: "S", slug: "s", main_scene: "", logical_size: (320.0, 180.0))"#,
    )
    .unwrap();
    // A page whose turned region has one red pixel where the picture's
    // top left goes.
    let mut page = vec![255; 64 * 32 * 4];
    let red = (5 * 64 + 40) * 4;
    page[red..red + 4].copy_from_slice(&[255, 0, 0, 255]);
    let file = std::fs::File::create(dir.join("export/page.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 64, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&page)
        .unwrap();
    std::fs::write(dir.join("export/hero.atlas"), ATLAS).unwrap();
    std::fs::write(dir.join("export/hero.json"), SKELETON).unwrap();
    dir
}

#[test]
fn an_export_becomes_a_scene_with_its_poses_and_animation() {
    let dir = game("whole");
    let made = import(&dir, &dir.join("export/hero.json"), "").unwrap();
    assert_eq!(made.scene, "spine/hero/hero.escene");
    assert_eq!(
        (made.bones, made.pictures, made.animations),
        (4, 3, 1),
        "{made:?}"
    );
    let doc = Document::open_with(
        dir.join(&made.scene),
        ember_scene::builtin_classes(),
        ember_assets::AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let find = |path: &str| doc.find(path).unwrap_or_else(|| panic!("no {path}"));
    let tree = doc.tree();
    // Spine's y goes up: the arm from (10, 20) points up, the forearm
    // then points right.
    let tip = |path: &str, length: f32| {
        tree.global_transform(find(path))
            .transform_point2(Vec2::new(length, 0.0))
    };
    assert!(tip("root/upper", 50.0).distance(Vec2::new(10.0, -70.0)) < 1e-3);
    assert!(tip("root/upper/lower", 40.0).distance(Vec2::new(50.0, -70.0)) < 1e-3);

    let get = |path: &str, key: &str| tree.get(find(path)).unwrap().get_property(key);
    let text = |path: &str, key: &str| match get(path, key) {
        Some(Variant::String(s)) => s,
        other => panic!("{path}.{key}: {other:?}"),
    };
    assert_eq!(text("sleeve", "texture"), "spine/hero/images/sleeve.png");
    let mesh = text("sleeve", "mesh");
    let mesh = MeshFile::from_ron(&std::fs::read_to_string(dir.join(mesh)).unwrap()).unwrap();
    assert_eq!(mesh.bones, ["root/upper", "root/upper/lower"]);
    assert_eq!(mesh.vertices, [(0.0, 0.0), (40.0, 0.0), (40.0, 10.0)]);
    // 5 to the side of the upper bone's joint, which points up.
    assert!(Vec2::from(mesh.points[0]).distance(Vec2::new(5.0, -20.0)) < 1e-3);
    assert_eq!(mesh.weights[2].len(), 2);
    assert_eq!(text("arm", "bone"), "../root/upper/lower");
    assert_eq!(get("arm", "flip"), Some(Variant::Bool(true)));
    let hand = "root/upper/lower/hand_hand";
    assert_eq!(get(hand, "visible"), Some(Variant::Bool(true)));
    assert_eq!(
        get("root/upper/lower/hand_fist", "visible"),
        Some(Variant::Bool(false))
    );
    assert_eq!(
        get(hand, "position"),
        Some(Variant::Vec2(Vec2::new(5.0, -2.0)))
    );

    // The turned region comes out the right way up.
    let skins =
        SkinFile::from_ron(&std::fs::read_to_string(dir.join("spine/hero/hero.eskin")).unwrap())
            .unwrap();
    assert_eq!(
        skins.skins["gold"][hand]["texture"],
        Variant::String("spine/hero/images/fist.png".into())
    );

    let file = std::fs::read_to_string(dir.join("spine/hero/hero.eanim")).unwrap();
    let file = AnimationFile::from_ron(&file).unwrap();
    let idle = &file.animations["idle"];
    assert_eq!(idle.length, 1.0);
    let at = |node: &str, property: &str, time: f32| {
        idle.tracks
            .iter()
            .find_map(|t| match t {
                Track::Value {
                    node: n,
                    property: p,
                    keys,
                } if n == node && p == property => sample(keys, time),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no track {node} {property}"))
    };
    let number = |v: Variant| match v {
        Variant::Float(f) => f as f32,
        other => panic!("{other:?}"),
    };
    let end = number(at("root/upper", "rotation", 1.0));
    assert!((end - (-120f32).to_radians()).abs() < 1e-5);
    assert_eq!(
        at("root/upper/lower", "position", 1.0),
        Variant::Vec2(Vec2::new(54.0, -6.0))
    );
    assert_eq!(at(hand, "visible", 0.2), Variant::Bool(true));
    assert_eq!(at(hand, "visible", 0.6), Variant::Bool(false));
    assert_eq!(number(at("sleeve", "z", 0.6)), 1.0);
    assert_eq!(number(at(hand, "z", 0.6)), 0.0);
    // The first corner is held by the upper bone, which points up: Spine's
    // +y in its space is to the left in ours.
    let Variant::Array(deform) = at("sleeve", "deform", 1.0) else {
        panic!("no deform");
    };
    let Variant::Vec2(first) = deform[0] else {
        panic!("{deform:?}");
    };
    assert!(first.distance(Vec2::new(-3.0, 0.0)) < 1e-4, "{first}");
    assert!(idle.tracks.iter().any(|t| matches!(
        t,
        Track::Call { keys, .. } if keys[0].method == "wave"
    )));
}

/// Played in the game: the mesh bends, and the IK bends the way Spine's
/// `bendPositive` does.
#[test]
fn an_imported_character_plays() {
    let dir = game("plays");
    let made = import(&dir, &dir.join("export/hero.json"), "who").unwrap();
    assert_eq!(made.scene, "who/hero.escene");
    let assets = ember_assets::AssetServer::new(&dir).unwrap();
    let classes = ember_scene::builtin_classes();
    let doc = Document::open_with(
        dir.join(&made.scene),
        classes,
        ember_assets::AssetServer::new(&dir).unwrap(),
    )
    .unwrap();
    let scene = doc.to_scene().unwrap();
    let mut tree = ember_scene::NodeTree::new();
    let root = scene
        .instantiate(&ember_scene::builtin_classes(), &mut tree)
        .unwrap();
    tree.set_root(root);
    // All the way, to see where the bend and the tip land.
    let reach = tree.find(root, "arm").unwrap();
    tree.get_as_mut::<ember_scene::Reach2D>(reach)
        .unwrap()
        .weight = 1.0;
    let mut render = ember_servers::MockRenderer::new();
    let mut audio = ember_servers::MockAudio::new();
    let mut physics = ember_servers::LinearPhysics::new();
    let input = ember_input::Input::default();
    for _ in 0..30 {
        let mut servers = ember_scene::Servers {
            rendering: &mut render,
            audio: &mut audio,
            physics: &mut physics,
            input: &input,
            assets: Some(&assets),
            scripts: None,
        };
        tree.process(&mut servers, 1.0 / 60.0);
    }
    render.take_calls();
    tree.draw(&mut ember_scene::DrawContext::new(&mut render));
    assert_eq!(render.meshes().len(), 1);
    let lower = tree.find(root, "root/upper/lower").unwrap();
    let turn = tree
        .get_as::<ember_scene::Bone2D>(lower)
        .unwrap()
        .transform
        .rotation;
    // Spine's positive bend turns the lower bone counter-clockwise there:
    // a negative turn here.
    assert!(turn < 0.0, "{turn}");
    let tip = tree
        .global_transform(lower)
        .transform_point2(Vec2::new(40.0, 0.0));
    assert!(tip.distance(Vec2::new(60.0, -70.0)) < 0.5, "{tip}");
}

#[test]
fn a_failed_import_leaves_nothing() {
    let dir = game("nothing");
    std::fs::write(dir.join("export/hero.atlas"), "page.png\nsize: 64,32\n").unwrap();
    let why = import(&dir, &dir.join("export/hero.json"), "").unwrap_err();
    assert!(why.contains("no picture"), "{why}");
    assert!(!dir.join("spine/hero").exists());
}

#[test]
fn what_cannot_be_kept_is_named_and_nothing_is_made() {
    let dir = game("refused");
    let json = SKELETON.replace(r#""ik": ["#, r#""path": [ { "name": "rope" } ], "ik": ["#);
    std::fs::write(dir.join("export/hero.json"), json).unwrap();
    let why = import(&dir, &dir.join("export/hero.json"), "").unwrap_err();
    assert!(why.contains("path constraints"), "{why}");
    assert!(!dir.join("spine").exists());
}
