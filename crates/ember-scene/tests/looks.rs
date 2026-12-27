//! v0.4 L1 to L3 and H2: blend modes, sprite effects, light, sharp
//! pixels and how a canvas meets the window.

use ember_assets::project::CanvasFit;
use ember_core::math::Rect;
use ember_core::{Color, MainLoop, Variant};
use ember_scene::{
    AnimatedSprite, CanvasLayer, Darkness2D, DrawContext, Light2D, Node2D, NodeName, NodeTree,
    ParallaxLayer, Particles2D, SceneLoop, Shape2D, Sprite,
};
use ember_servers::{
    BlendMode, MockAudio, MockRenderer, Picture, RecordedCall, RenderFeature, RenderingServer,
    TextureId,
};
use glam::Vec2;

const VIEW: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 270.0,
    h: 480.0,
};

fn draw(tree: &NodeTree) -> Vec<RecordedCall> {
    let mut r = MockRenderer::new();
    r.begin_frame(VIEW);
    tree.draw(&mut DrawContext::new(&mut r));
    assert_eq!(r.blend(), BlendMode::Alpha, "the tree leaves it as it was");
    r.end_frame();
    r.take_calls()
}

type Plant = Box<dyn FnOnce(&mut NodeTree)>;

fn tree_of(nodes: Vec<Plant>) -> NodeTree {
    let mut tree = NodeTree::with_root(Node2D::new());
    for add in nodes {
        add(&mut tree);
    }
    tree
}

fn under_root(node: impl ember_scene::Node) -> Box<dyn FnOnce(&mut NodeTree)> {
    Box::new(move |tree| {
        let root = tree.root().unwrap();
        let id = tree.insert(node);
        tree.attach(id, root).unwrap();
    })
}

#[test]
fn a_plain_scene_says_nothing_new_to_the_backend() {
    let mut sprite = Sprite::default().with_texture(TextureId::new(1), Vec2::splat(8.0));
    sprite.z = 1.0;
    let calls = draw(&tree_of(vec![
        under_root(Shape2D::default()),
        under_root(sprite),
    ]));
    assert!(!calls.iter().any(|c| matches!(
        c,
        RecordedCall::SetBlend(_)
            | RecordedCall::DrawSpriteFx { .. }
            | RecordedCall::DrawLights { .. }
    )));
}

#[test]
fn each_node_is_drawn_in_its_own_blend() {
    let mut glow = Shape2D::circle(4.0, Color::WHITE);
    glow.blend = BlendMode::Add;
    let calls = draw(&tree_of(vec![
        under_root(Shape2D::default()),
        under_root(glow),
        under_root(Shape2D::default()),
    ]));
    let order: Vec<&str> = calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::SetBlend(BlendMode::Add) => Some("add"),
            RecordedCall::SetBlend(BlendMode::Alpha) => Some("alpha"),
            RecordedCall::DrawRect { .. } => Some("rect"),
            RecordedCall::DrawCircle { .. } => Some("circle"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["rect", "add", "circle", "alpha", "rect"]);
}

#[test]
fn a_flash_or_an_outline_goes_through_the_effect_call() {
    let mut sprite = Sprite::default().with_texture(TextureId::new(1), Vec2::splat(8.0));
    sprite.outline = Color::WHITE;
    let calls = draw(&tree_of(vec![under_root(sprite)]));
    assert!(calls.iter().any(|c| matches!(c,
        RecordedCall::DrawSpriteFx { fx, .. } if fx.outline == Color::WHITE && fx.flash.a == 0.0)));
}

#[test]
fn lights_shine_where_they_stand_and_only_on_their_own_canvas() {
    let mut tree = NodeTree::new();
    let root = tree.insert(Node2D::new().at(Vec2::new(10.0, 20.0)));
    tree.set_root(root);
    let mut lamp = Light2D::new(30.0, Color::WHITE).at(Vec2::new(5.0, 0.0));
    lamp.transform.rotation = std::f32::consts::FRAC_PI_2;
    lamp.transform.scale = Vec2::splat(2.0);
    lamp.spread = 90.0;
    let mut off = Light2D::new(30.0, Color::WHITE);
    off.visible = false;
    for node in [lamp, off] {
        let id = tree.insert(node);
        tree.attach(id, root).unwrap();
    }
    let hud = tree.insert(CanvasLayer::default());
    tree.attach(hud, root).unwrap();
    let on_hud = tree.insert(Light2D::default());
    tree.attach(on_hud, hud).unwrap();
    let floor = tree.insert(Shape2D::default());
    tree.attach(floor, root).unwrap();
    let dark = tree.insert(Darkness2D::new(Color::BLACK));
    tree.attach(dark, root).unwrap();

    let calls = draw(&tree);
    let lit = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::DrawLights { .. }))
        .expect("the darkness is drawn");
    let floor = calls
        .iter()
        .position(|c| matches!(c, RecordedCall::DrawRect { .. }))
        .unwrap();
    assert!(floor < lit, "what is below its z is darkened");
    let RecordedCall::DrawLights {
        ambient, lights, ..
    } = &calls[lit]
    else {
        unreachable!()
    };
    assert_eq!((*ambient, lights.len()), (Color::BLACK, 1));
    let l = lights[0];
    assert_eq!((l.center, l.radius), (Vec2::new(15.0, 20.0), 60.0));
    assert!((l.direction - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    assert!((l.spread - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
}

/// The order of the drawing calls that matter for lights.
fn light_order(calls: &[RecordedCall]) -> Vec<&'static str> {
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { .. } => Some("rect"),
            RecordedCall::DrawCircle { .. } => Some("circle"),
            RecordedCall::DrawUnlit { .. } => Some("unlit"),
            RecordedCall::DrawLights { .. } => Some("lights"),
            _ => None,
        })
        .collect()
}

/// v0.5 P1 (ADR-129): a far layer with `lit` off is kept from the
/// darkness's lights once it is drawn, before the lit world.
#[test]
fn a_layer_with_lit_off_is_kept_from_the_lights() {
    let scene = |lit: bool| {
        let mut tree = NodeTree::with_root(Node2D::new());
        let root = tree.root().unwrap();
        let mut far = ParallaxLayer::new(Vec2::splat(0.2));
        far.z = -10.0;
        far.lit = lit;
        let far = tree.insert(far);
        tree.attach(far, root).unwrap();
        let hills = tree.insert(Shape2D::circle(40.0, Color::WHITE));
        tree.attach(hills, far).unwrap();
        for node in [
            Box::new(Shape2D::default()) as Box<dyn ember_scene::Node>,
            Box::new(Light2D::new(30.0, Color::WHITE)),
            Box::new(Darkness2D::new(Color::BLACK)),
        ] {
            let id = tree.insert_boxed(node);
            tree.attach(id, root).unwrap();
        }
        tree
    };
    assert_eq!(
        light_order(&draw(&scene(true))),
        ["circle", "rect", "lights"]
    );
    let calls = draw(&scene(false));
    assert_eq!(light_order(&calls), ["circle", "unlit", "rect", "lights"]);
    let (unlit, lit) = calls.iter().fold((None, None), |(u, l), c| match c {
        RecordedCall::DrawUnlit { ambient, lights } => (Some((*ambient, lights.clone())), l),
        RecordedCall::DrawLights {
            ambient, lights, ..
        } => (u, Some((*ambient, lights.clone()))),
        _ => (u, l),
    });
    assert_eq!(unlit, lit, "the same darkness and lights");
}

/// A backdrop canvas layer behind the world can be unlit too; a layer
/// above the darkness changes nothing.
#[test]
fn an_unlit_backdrop_layer_and_a_layer_above_the_dark() {
    let mut tree = NodeTree::with_root(Node2D::new());
    let root = tree.root().unwrap();
    let mut back = CanvasLayer::new(-1);
    back.lit = false;
    let back = tree.insert(back);
    tree.attach(back, root).unwrap();
    let sky = tree.insert(Shape2D::circle(40.0, Color::WHITE));
    tree.attach(sky, back).unwrap();
    let mut near = ParallaxLayer::new(Vec2::splat(1.2));
    near.z = 80.0;
    near.lit = false;
    let near = tree.insert(near);
    tree.attach(near, root).unwrap();
    let front = tree.insert(Shape2D::circle(4.0, Color::WHITE));
    tree.attach(front, near).unwrap();
    for node in [
        Box::new(Shape2D::default()) as Box<dyn ember_scene::Node>,
        Box::new(Light2D::new(30.0, Color::WHITE)),
        Box::new(Darkness2D::new(Color::BLACK)),
    ] {
        let id = tree.insert_boxed(node);
        tree.attach(id, root).unwrap();
    }
    assert_eq!(
        light_order(&draw(&tree)),
        ["circle", "unlit", "rect", "lights", "circle"]
    );
}

/// v0.5 E1: a light without a glow draws nothing of its own, as before.
#[test]
fn a_light_without_glow_adds_nothing_to_the_picture() {
    let calls = draw(&tree_of(vec![
        under_root(Shape2D::default()),
        under_root(Light2D::new(30.0, Color::WHITE)),
    ]));
    assert!(!calls.iter().any(|c| matches!(
        c,
        RecordedCall::SetBlend(_) | RecordedCall::DrawTriangles { .. }
    )));
}

/// v0.5 E1: a light with a glow adds its colour where it shines, with no
/// darkness in the scene, fading to nothing at its radius.
#[test]
fn a_glowing_light_adds_its_colour_with_no_darkness() {
    let mut lamp = Light2D::new(30.0, Color::new(1.0, 0.5, 0.2, 1.0)).at(Vec2::new(5.0, 0.0));
    lamp.glow = 0.8;
    let calls = draw(&tree_of(vec![
        under_root(Shape2D::default()),
        under_root(lamp),
    ]));
    let order: Vec<&str> = calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::SetBlend(BlendMode::Add) => Some("add"),
            RecordedCall::SetBlend(BlendMode::Alpha) => Some("alpha"),
            RecordedCall::DrawTriangles { .. } => Some("glow"),
            RecordedCall::DrawLights { .. } => Some("lights"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["add", "glow", "alpha"]);
    let vertices = calls
        .iter()
        .find_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => Some(vertices.clone()),
            _ => None,
        })
        .unwrap();
    let strongest = vertices.iter().map(|v| v.color.a).fold(0.0, f32::max);
    assert!((strongest - 0.8).abs() < 1e-5, "{strongest}");
    for v in &vertices {
        let d = v.pos.distance(Vec2::new(5.0, 0.0));
        assert!(d <= 30.0 + 1e-3);
        if (d - 30.0).abs() < 1e-3 {
            assert_eq!(v.color.a, 0.0, "nothing at the radius");
        }
        assert_eq!((v.color.r, v.color.g, v.color.b), (1.0, 0.5, 0.2));
    }
}

#[test]
fn a_glowing_beam_stays_inside_its_spread() {
    let mut beam = Light2D::new(40.0, Color::WHITE);
    beam.glow = 1.0;
    beam.spread = 60.0;
    beam.softness = 0.0;
    let tris = beam.glow_triangles();
    assert!(!tris.is_empty());
    for v in tris.iter().filter(|v| v.pos.length() > 1e-3) {
        let angle = v.pos.y.atan2(v.pos.x).to_degrees();
        assert!(angle.abs() <= 30.0 + 1e-3, "{angle}");
    }
    beam.glow = 0.0;
    assert!(beam.glow_triangles().is_empty());
}

/// The sprite draws `(dst, src)` of a tree holding only `sprite`.
fn sprite_draws(sprite: Sprite) -> Vec<(Rect, Rect)> {
    draw(&tree_of(vec![under_root(sprite)]))
        .into_iter()
        .filter_map(|c| match c {
            RecordedCall::DrawSprite { dst, src, .. } => Some((dst, src.unwrap())),
            _ => None,
        })
        .collect()
}

fn eight_by_eight() -> Sprite {
    Sprite::default().with_texture(TextureId::new(1), Vec2::splat(8.0))
}

/// v0.5 E1: a sprite with no bend or wave is one draw, as before.
#[test]
fn a_still_sprite_is_one_draw() {
    let draws = sprite_draws(eight_by_eight());
    assert_eq!(
        draws,
        [(
            Rect::new(-4.0, -4.0, 8.0, 8.0),
            Rect::new(0.0, 0.0, 8.0, 8.0)
        )]
    );
}

/// v0.5 E1: a bent sprite is drawn in strips moved by whole pixels, the
/// top the most and the bottom row hardly at all.
#[test]
fn a_bent_sprite_is_drawn_in_shifted_strips() {
    let mut s = eight_by_eight();
    s.bend = 6.0;
    s.strip_height = 2.0;
    let draws = sprite_draws(s.clone());
    assert_eq!(draws.len(), 4);
    for (i, (dst, src)) in draws.iter().enumerate() {
        let row = i as f32 * 2.0;
        assert_eq!(*src, Rect::new(0.0, row, 8.0, 2.0));
        assert_eq!((dst.y, dst.w, dst.h), (-4.0 + row, 8.0, 2.0));
        assert_eq!(dst.x, -4.0 + s.sway_at(row + 1.0, 8.0, 0.0, 0.0));
        assert_eq!(dst.x, dst.x.round());
    }
    let shifts: Vec<f32> = draws.iter().map(|(d, _)| d.x + 4.0).collect();
    assert!(shifts.windows(2).all(|w| w[0] >= w[1]), "{shifts:?}");
    assert_eq!(shifts[0], 5.0, "6 × 7/8, rounded");
    assert_eq!(shifts[3], 1.0, "6 × 1/8, rounded");

    // Turned upside down, the top of the drawn picture still bends most.
    s.flip_v = true;
    let flipped = sprite_draws(s);
    let (top, src) = flipped
        .iter()
        .min_by(|a, b| a.0.y.total_cmp(&b.0.y))
        .unwrap();
    assert_eq!(top.x + 4.0, 5.0);
    assert_eq!(
        *src,
        Rect::new(0.0, 8.0, 8.0, -2.0),
        "the last rows, flipped"
    );
}

#[test]
fn a_wave_runs_up_the_rows_and_the_wind_bends() {
    let mut s = eight_by_eight();
    s.wave_amplitude = 2.0;
    s.wave_length = 8.0;
    s.wave_speed = 1.0;
    assert_eq!(s.sway_at(2.0, 8.0, 0.0, 0.0), 2.0, "a quarter wave in");
    assert_eq!(s.sway_at(2.0, 8.0, 0.25, 0.0), 0.0, "a quarter second on");
    assert_eq!(s.sway_at(6.0, 8.0, 0.0, 0.0), -2.0);
    let mut w = eight_by_eight();
    w.wind_bend = 0.1;
    w.bend_curve = 2.0;
    assert_eq!(w.sway_at(0.0, 8.0, 0.0, 40.0), 4.0);
    assert_eq!(w.sway_at(4.0, 8.0, 0.0, 40.0), 1.0, "4 × (1/2)²");
    assert_eq!(w.sway_at(8.0, 8.0, 0.0, 40.0), 0.0);
}

#[test]
fn the_new_properties_read_and_write_by_name() {
    let mut a = AnimatedSprite::default();
    let mut b = Particles2D::default();
    let add = Variant::String("Add".into());
    assert!(a.set_property("blend", &add) && b.set_property("blend", &add));
    assert_eq!(a.get_property("blend"), Some(add.clone()));
    assert_eq!(b.blend, BlendMode::Add);
    assert!(!a.set_property("blend", &Variant::String("Sideways".into())));
    assert!(a.set_property("flash", &Variant::Color(Color::WHITE)));
    assert_eq!(a.flash, Color::WHITE);
}

fn game(pictures: bool) -> SceneLoop<MockRenderer, MockAudio> {
    let mut r = MockRenderer::new();
    if pictures {
        r.grant(RenderFeature::Pictures);
    }
    let tree = NodeTree::with_root(Shape2D::default());
    SceneLoop::new(tree, r, MockAudio::new(), VIEW)
        .with_virtual_resolution(270.0, 480.0)
        .with_sharp_pixels(true)
}

#[test]
fn sharp_pixels_draw_the_canvas_on_a_picture_of_its_size() {
    let mut g = game(true);
    g.resize(540.0, 1000.0);
    g.init();
    g.draw();
    let calls = g.rendering().calls();
    let at = |want: &dyn Fn(&RecordedCall) -> bool| calls.iter().position(want).unwrap();
    let begin = at(&|c| {
        matches!(
            c,
            RecordedCall::BeginPicture {
                width: 270,
                height: 480,
                ..
            }
        )
    });
    let rect = at(&|c| matches!(c, RecordedCall::DrawRect { .. }));
    let end = at(&|c| *c == RecordedCall::EndPicture);
    let shown = at(&|c| {
        *c == RecordedCall::DrawPicture {
            picture: Picture::Canvas,
            dst: Rect::new(0.0, 20.0, 540.0, 960.0),
        }
    });
    assert!(begin < rect && rect < end && end < shown);
}

#[test]
fn a_backend_without_pictures_draws_as_before() {
    let mut g = game(false);
    g.resize(540.0, 960.0);
    g.init();
    g.draw();
    let calls = g.rendering().calls();
    assert!(
        calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawRect { .. }))
    );
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawPicture { .. }))
    );
}

#[test]
fn a_taller_fit_gives_the_game_a_taller_viewport_and_the_pointer_follows() {
    use ember_input::{Input, InputSink};
    let mut g = game(false).with_canvas_fit(CanvasFit::Taller);
    g.resize(540.0, 1200.0);
    assert_eq!(
        g.screen_camera().world_to_screen(Vec2::new(270.0, 600.0)),
        Vec2::new(540.0, 1200.0)
    );
    g.set_input(Input {
        mouse_pos: Vec2::new(540.0, 1200.0),
        ..Default::default()
    });
    assert_eq!(g.input_mut().mouse_pos, Vec2::new(270.0, 600.0));
    g.init();
    g.draw();
    assert_eq!(g.rendering().viewport(), Rect::new(0.0, 0.0, 270.0, 600.0));
    g.resize(1000.0, 500.0);
    g.draw();
    assert_eq!(g.rendering().viewport(), Rect::new(0.0, 0.0, 270.0, 480.0));
}

#[test]
fn a_max_canvas_stops_the_growth_and_bars_the_rest() {
    use ember_input::{Input, InputSink};
    let mut g = game(false)
        .with_canvas_fit(CanvasFit::Both)
        .with_max_canvas(Some((400.0, 600.0)));
    g.resize(1600.0, 480.0);
    g.init();
    g.draw();
    assert_eq!(g.rendering().viewport(), Rect::new(0.0, 0.0, 400.0, 480.0));
    assert_eq!(
        g.screen_camera().world_to_screen(Vec2::ZERO),
        Vec2::new(600.0, 0.0),
        "the canvas sits in the middle, bars at its sides"
    );
    g.set_input(Input {
        mouse_pos: Vec2::new(600.0, 0.0),
        ..Default::default()
    });
    assert_eq!(g.input_mut().mouse_pos, Vec2::ZERO);
    g.resize(540.0, 960.0);
    g.draw();
    assert_eq!(
        g.rendering().viewport(),
        Rect::new(0.0, 0.0, 270.0, 480.0),
        "under the max, as before"
    );
}

#[test]
fn typed_keys_name_shortcuts_by_their_letter_and_keep_the_physical_ones() {
    use ember_input::{Input, InputSink, Key};
    let mut g = game(false).with_typed_keys();
    // AZERTY: Cmd + the key right of Tab types `z`.
    g.set_input(Input {
        keys_pressed: vec![Key::W],
        keys_down: vec![Key::LeftSuper, Key::W],
        chars_typed: vec!['z'],
        ..Default::default()
    });
    assert!(g.input_mut().is_key_pressed(Key::Z));
    assert!(!g.input_mut().is_key_pressed(Key::W));
    let game_view = g.input_mut().clone().with_physical_keys();
    assert!(
        game_view.is_key_pressed(Key::W),
        "a game reads where it sits"
    );
    // A plain loop leaves keys as they are.
    let mut plain = game(false);
    plain.set_input(Input {
        keys_pressed: vec![Key::W],
        chars_typed: vec!['z'],
        ..Default::default()
    });
    assert!(plain.input_mut().is_key_pressed(Key::W));
}
