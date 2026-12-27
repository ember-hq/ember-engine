//! v0.5 W1 (ADR-125): the winter world. Wind a `WindZone2D` gives the
//! tree, read by particles, shaders and queries.

use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_scene::{
    ClassDbNodes, Node, Node2D, NodeTree, Particles2D, SceneLoop, Sprite, WindZone2D,
    builtin_classes,
};
use ember_servers::{Builtin, MockAudio, MockRenderer, RecordedCall, ShaderRef};
use glam::Vec2;

/// A 640 × 360 game with what `build` adds under the root, set up and
/// run one frame.
fn game(
    build: impl FnOnce(&mut NodeTree, ember_scene::NodeId),
) -> SceneLoop<MockRenderer, MockAudio> {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    build(&mut tree, root);
    let mut g = SceneLoop::new(
        tree,
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 640.0, 360.0),
    );
    g.init();
    g.process(1.0 / 60.0);
    g.draw();
    g
}

fn add(tree: &mut NodeTree, parent: ember_scene::NodeId, node: impl Node) -> ember_scene::NodeId {
    let id = tree.insert(node);
    tree.attach(id, parent).unwrap();
    id
}

fn steady(strength: f32) -> WindZone2D {
    let mut z = WindZone2D::new().blowing(Vec2::X, strength);
    z.gust_strength = 0.0;
    z.turbulence = 0.0;
    z
}

#[test]
fn a_wind_zone_gives_the_tree_its_wind() {
    let mut g = game(|t, root| {
        add(t, root, steady(50.0));
    });
    assert_eq!(g.tree.wind_at(Vec2::new(10.0, 20.0)), Vec2::new(50.0, 0.0));
    // Several add up; one switched off stops.
    let root = g.tree.root().unwrap();
    let second = add(&mut g.tree, root, steady(10.0));
    g.process(1.0 / 60.0);
    assert_eq!(g.tree.wind_at(Vec2::ZERO), Vec2::new(60.0, 0.0));
    g.tree
        .get_mut(second)
        .unwrap()
        .set_property("enabled", &Variant::Bool(false));
    g.process(1.0 / 60.0);
    assert_eq!(g.tree.wind_at(Vec2::ZERO), Vec2::new(50.0, 0.0));
    // Removed: gone.
    let first = g.tree.find_by_class::<WindZone2D>(root).unwrap();
    g.tree.remove(first);
    g.tree.remove(second);
    g.process(1.0 / 60.0);
    assert_eq!(g.tree.wind_at(Vec2::ZERO), Vec2::ZERO);
}

#[test]
fn a_paused_tree_keeps_its_wind() {
    let mut g = game(|t, root| {
        add(t, root, steady(50.0));
    });
    g.tree.set_paused(true);
    g.process(1.0 / 60.0);
    g.process(1.0 / 60.0);
    assert_eq!(g.tree.wind_at(Vec2::ZERO), Vec2::new(50.0, 0.0));
}

#[test]
fn a_zone_with_a_size_blows_only_in_its_box() {
    let g = game(|t, root| {
        let mut z = steady(40.0);
        z.size = Vec2::new(100.0, 100.0);
        z.falloff = 0.0;
        z.transform.position = Vec2::new(500.0, 0.0);
        add(t, root, z);
    });
    assert_eq!(g.tree.wind_at(Vec2::new(500.0, 10.0)), Vec2::new(40.0, 0.0));
    assert_eq!(g.tree.wind_at(Vec2::new(0.0, 0.0)), Vec2::ZERO);
}

#[test]
fn particles_that_opt_in_ride_the_wind() {
    let falling = |factor: f32| {
        let mut p = Particles2D::new().flowing(4, 0.0).one_shot(4);
        p.speed_min = 0.0;
        p.speed_max = 0.0;
        p.lifetime = 10.0;
        p.wind_factor = factor;
        p
    };
    let mut g = game(|t, root| {
        add(t, root, steady(60.0));
        add(t, root, falling(1.0).named("Carried"));
        add(t, root, falling(0.0).named("Still"));
    });
    for _ in 0..60 {
        g.process(1.0 / 60.0);
    }
    let root = g.tree.root().unwrap();
    let x = |name: &str| {
        let id = g.tree.find(root, name).unwrap();
        g.tree.get_as::<Particles2D>(id).unwrap().dots()[0].pos.x
    };
    // About a second at 60 px/s (one frame later: the wind is the last
    // frame's).
    assert!((x("Carried") - 60.0).abs() < 2.0, "{}", x("Carried"));
    assert_eq!(x("Still"), 0.0);
}

#[test]
fn a_shader_with_a_wind_parameter_gets_the_wind_where_it_is() {
    let tex = ember_servers::TextureId::new(1);
    let mut g = game(|t, root| {
        add(t, root, steady(80.0));
        let mut s = Sprite::default().with_texture(tex, Vec2::new(16.0, 32.0));
        s.material = "sway".into();
        add(t, root, s);
    });
    g.process(1.0 / 60.0);
    g.rendering_mut().take_calls();
    g.draw();
    let wind = Builtin::Sway
        .code()
        .params
        .iter()
        .position(|p| p.name == "wind")
        .unwrap();
    let values: Vec<_> = g
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawSpriteMaterial { shader, values, .. }
                if *shader == ShaderRef::Builtin(Builtin::Sway) =>
            {
                Some(values.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(values.len(), 1, "{:?}", g.rendering().calls());
    assert_eq!(values[0][wind], [80.0, 0.0, 0.0, 0.0]);
}

#[test]
fn the_wind_zone_is_a_built_in_class() {
    let db = builtin_classes();
    let node = db.instantiate_node("WindZone2D").unwrap();
    assert_eq!(node.get_property("strength"), Some(Variant::Float(30.0)));
}

#[test]
fn snowfall_draws_one_batch_and_drives_its_whiteout() {
    use ember_scene::{ScreenEffect, Snowfall2D};
    let mut g = game(|t, root| {
        let mut snow = Snowfall2D::new();
        snow.intensity = 1.0;
        snow.fog = "../Whiteout".into();
        add(t, root, snow);
        add(t, root, ScreenEffect::new("whiteout").named("Whiteout"));
    });
    g.rendering_mut().take_calls();
    g.process(1.0 / 60.0);
    g.draw();
    let batches: Vec<usize> = g
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.len()),
            _ => None,
        })
        .collect();
    assert_eq!(batches.len(), 1);
    assert!(batches[0] > 6 * 300, "{batches:?}");
    let root = g.tree.root().unwrap();
    let fog = g.tree.find(root, "Whiteout").unwrap();
    let amount = ember_scene::material::material_param(g.tree.get(fog).unwrap(), "amount").unwrap();
    assert_eq!(amount, Variant::Float(0.7f32 as f64));
}

#[test]
fn snowfall_falls_the_same_on_every_run() {
    use ember_scene::Snowfall2D;
    let run = || {
        let mut g = game(|t, root| {
            let mut z = WindZone2D::new();
            z.seed = 4;
            add(t, root, z);
            add(t, root, Snowfall2D::new());
        });
        for _ in 0..120 {
            g.process(1.0 / 60.0);
        }
        g.rendering_mut().take_calls();
        g.draw();
        g.rendering().calls().to_vec()
    };
    assert_eq!(run(), run());
}

#[test]
fn the_breath_preset_puffs_once_per_restart_and_rises() {
    let mut breath = Particles2D::breath();
    assert!(!breath.emitting);
    breath.advance(1.0 / 60.0, glam::Affine2::IDENTITY);
    assert_eq!(breath.alive(), 0, "nothing until a breath out");
    breath.restart();
    breath.advance(1.0 / 60.0, glam::Affine2::IDENTITY);
    assert_eq!(breath.alive(), 6);
    for _ in 0..50 {
        breath.advance(1.0 / 60.0, glam::Affine2::IDENTITY);
    }
    assert!(breath.dots().iter().all(|d| d.pos.x > 0.0 && d.pos.y < 0.0));
    let mut puff = Particles2D::snow_puff();
    puff.restart();
    for _ in 0..30 {
        puff.advance(1.0 / 60.0, glam::Affine2::IDENTITY);
    }
    assert!(puff.dots().iter().all(|d| d.pos.y > 0.0), "it falls");
}

#[test]
fn decals_draw_only_what_the_camera_sees() {
    use ember_scene::{Camera2D, Decals2D};
    let mut g = game(|t, root| {
        add(t, root, Camera2D::new().at(Vec2::new(320.0, 180.0)));
        add(t, root, Decals2D::new().named("Tracks"));
    });
    let root = g.tree.root().unwrap();
    let id = g.tree.find(root, "Tracks").unwrap();
    {
        let d = g.tree.get_as_mut::<Decals2D>(id).unwrap();
        d.stamp("", Vec2::new(100.5, 300.0), 0.0);
        d.stamp("", Vec2::new(200.0, 300.0), 0.5);
        d.stamp("", Vec2::new(5000.0, 300.0), 0.0);
    }
    g.process(1.0 / 60.0);
    g.rendering_mut().take_calls();
    g.draw();
    let rects = g
        .rendering()
        .calls()
        .iter()
        .filter(|c| matches!(c, RecordedCall::DrawRect { .. }))
        .count();
    assert_eq!(rects, 2, "the far mark is not drawn");
}

/// v0.5 E1: a mark stamped with a scale is drawn that much bigger.
#[test]
fn a_scaled_stamp_is_drawn_to_its_scale() {
    use ember_scene::{Camera2D, Decals2D};
    let mut g = game(|t, root| {
        add(t, root, Camera2D::new().at(Vec2::new(320.0, 180.0)));
        add(t, root, Decals2D::new().named("Tracks"));
    });
    let root = g.tree.root().unwrap();
    let id = g.tree.find(root, "Tracks").unwrap();
    {
        let d = g.tree.get_as_mut::<Decals2D>(id).unwrap();
        d.size = Vec2::new(4.0, 2.0);
        d.stamp("", Vec2::new(100.0, 300.0), 0.0);
        d.stamp_scaled("", Vec2::new(200.0, 300.0), 0.0, Vec2::new(2.0, 3.0));
    }
    g.process(1.0 / 60.0);
    g.rendering_mut().take_calls();
    g.draw();
    let sizes: Vec<Vec2> = g
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { rect, .. } => Some(Vec2::new(rect.w, rect.h)),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, vec![Vec2::new(4.0, 2.0), Vec2::new(8.0, 6.0)]);
}

fn camera_game(cam: ember_scene::Camera2D) -> SceneLoop<MockRenderer, MockAudio> {
    game(|t, root| {
        add(t, root, cam.named("Cam"));
    })
}

fn cam(g: &mut SceneLoop<MockRenderer, MockAudio>) -> &mut ember_scene::Camera2D {
    let root = g.tree.root().unwrap();
    let id = g.tree.find(root, "Cam").unwrap();
    g.tree.get_as_mut::<ember_scene::Camera2D>(id).unwrap()
}

#[test]
fn a_camera_zooms_smoothly_and_lands_on_its_factor() {
    use ember_scene::tween::Ease;
    let mut g = camera_game(ember_scene::Camera2D::new());
    cam(&mut g).zoom_to(8.0, 1.0, Ease::QuadInOut);
    for _ in 0..30 {
        g.process(1.0 / 60.0);
    }
    let half = g.tree.view().unwrap().zoom;
    assert!(half > 1.0 && half < 8.0, "{half}");
    assert!(cam(&mut g).is_zooming());
    for _ in 0..40 {
        g.process(1.0 / 60.0);
    }
    assert_eq!(g.tree.view().unwrap().zoom, 8.0);
    assert!(!cam(&mut g).is_zooming());
}

#[test]
fn with_whole_zoom_the_view_steps_through_whole_zooms() {
    use ember_scene::tween::Ease;
    let mut c = ember_scene::Camera2D::new();
    c.whole_zoom = true;
    c.pixel_snap = true;
    let mut g = camera_game(c);
    cam(&mut g).zoom_to(8.0, 1.0, Ease::Linear);
    let mut seen = Vec::new();
    for _ in 0..70 {
        g.process(1.0 / 60.0);
        let z = g.tree.view().unwrap().zoom;
        assert_eq!(z, z.round(), "a whole zoom");
        if seen.last() != Some(&z) {
            seen.push(z);
        }
    }
    assert_eq!(seen, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
    assert_eq!(ember_scene::whole_zoom(0.4), 1.0 / 3.0);
    assert_eq!(ember_scene::whole_zoom(0.5), 0.5);
}

#[test]
fn framing_zooms_out_to_fit_its_targets_and_lets_go() {
    use ember_scene::FrameTarget;
    let mut c = ember_scene::Camera2D::new().at(Vec2::new(320.0, 180.0));
    c.zoom = 2.0;
    let mut g = camera_game(c);
    // A tall tree: its stump and its top 900 px apart.
    let (stump, top) = (Vec2::new(300.0, 340.0), Vec2::new(300.0, -560.0));
    cam(&mut g).frame(
        vec![FrameTarget::Point(stump), FrameTarget::Point(top)],
        20.0,
        0.5,
    );
    for _ in 0..60 {
        g.process(1.0 / 60.0);
    }
    let view = g.tree.view().unwrap();
    // 360 - 2 × 20 pixels of room for 900 px: zoom 320 / 900.
    assert!((view.zoom - 320.0 / 900.0).abs() < 1e-4, "{}", view.zoom);
    assert!((view.center - (stump + top) / 2.0).length() < 1e-3);
    cam(&mut g).release(0.5);
    for _ in 0..60 {
        g.process(1.0 / 60.0);
    }
    let view = g.tree.view().unwrap();
    assert_eq!(view.zoom, 2.0);
    assert_eq!(view.center, Vec2::new(320.0, 180.0));
    assert!(!cam(&mut g).is_framing());
}

#[test]
fn framing_never_zooms_in_past_the_camera() {
    use ember_scene::FrameTarget;
    let mut g = camera_game(ember_scene::Camera2D::new());
    cam(&mut g).frame(vec![FrameTarget::Point(Vec2::new(10.0, 10.0))], 0.0, 0.0);
    g.process(1.0 / 60.0);
    assert_eq!(g.tree.view().unwrap().zoom, 1.0);
}

/// v0.5 E1: the zoom a camera says it shows is the tree's, framing and
/// whole zooms included.
#[test]
fn a_camera_says_the_zoom_it_shows_while_framing() {
    use ember_scene::FrameTarget;
    let mut c = ember_scene::Camera2D::new().at(Vec2::new(320.0, 180.0));
    c.zoom = 2.0;
    c.whole_zoom = true;
    let mut g = camera_game(c);
    assert_eq!(cam(&mut g).shown_zoom(), 2.0);
    cam(&mut g).frame(
        vec![
            FrameTarget::Point(Vec2::new(300.0, 340.0)),
            FrameTarget::Point(Vec2::new(300.0, -560.0)),
        ],
        20.0,
        0.5,
    );
    let mut seen = Vec::new();
    for _ in 0..60 {
        g.process(1.0 / 60.0);
        let shown = cam(&mut g).shown_zoom();
        assert_eq!(shown, g.tree.view().unwrap().zoom);
        seen.push(shown);
    }
    // 320 / 900 fits; the whole share under it is a third.
    assert_eq!(*seen.last().unwrap(), 1.0 / 3.0);
    assert_eq!(cam(&mut g).zoom, 2.0, "zoom itself never moved");
}

/// v0.5 E1: `offset` is kept inside the limits; `nudge` and the shake
/// move the view past them.
#[test]
fn a_nudge_moves_the_view_past_the_limits_and_offset_does_not() {
    let canvas = Vec2::new(640.0, 360.0);
    let shown = |offset: Vec2, nudge: Vec2| {
        let mut c = ember_scene::Camera2D::new()
            .at(Vec2::new(320.0, 180.0))
            .limited(Vec2::ZERO, canvas);
        c.offset = offset;
        c.nudge = nudge;
        let g = camera_game(c);
        g.tree.view().unwrap().camera(canvas).offset
    };
    let still = shown(Vec2::ZERO, Vec2::ZERO);
    assert_eq!(still, Vec2::ZERO);
    assert_eq!(shown(Vec2::new(12.0, -5.0), Vec2::ZERO), still, "eaten");
    assert_eq!(
        shown(Vec2::ZERO, Vec2::new(12.0, -5.0)),
        Vec2::new(12.0, -5.0)
    );
}

#[test]
fn the_sky_sets_its_darkness_to_the_light_of_the_hour() {
    use ember_scene::{Darkness2D, Sky2D};
    let mut g = game(|t, root| {
        let mut sky = Sky2D::new().at_hour(12.0);
        sky.darkness = "../Dark".into();
        add(t, root, sky.named("Sky"));
        let mut d = Darkness2D::default();
        ember_scene::NodeName::set_name(&mut d, "Dark".into());
        add(t, root, d);
    });
    let root = g.tree.root().unwrap();
    let dark = g.tree.find(root, "Dark").unwrap();
    let color =
        |g: &SceneLoop<MockRenderer, MockAudio>| g.tree.get(dark).unwrap().darkness().unwrap();
    assert_eq!(color(&g), ember_core::Color::new(1.0, 1.0, 1.0, 1.0));
    let sky = g.tree.find(root, "Sky").unwrap();
    g.tree
        .get_mut(sky)
        .unwrap()
        .set_property("time_of_day", &Variant::Float(1.0));
    g.process(1.0 / 60.0);
    assert_eq!(color(&g), Sky2D::new().night_ambient);
    // It draws a gradient and, at night, stars: one batch.
    g.rendering_mut().take_calls();
    g.draw();
    let tris: Vec<usize> = g
        .rendering()
        .calls()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.len()),
            _ => None,
        })
        .collect();
    assert_eq!(tris.len(), 1);
    assert!(tris[0] > 6 * 50);
}
