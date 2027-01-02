//! `draw(self)` and the `paint` table (ADR-166).

use ember_core::Color;
use ember_core::math::Rect;
use ember_input::Input;
use ember_scene::{DrawContext, Node2D, NodeId, NodeTree, ScriptRef, Servers, Shape2D};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer, RecordedCall, RenderingServer};
use glam::Vec2;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    a: NodeId,
    render: MockRenderer,
}

impl Game {
    /// A white square `A` at (100, 50) with the script, and a red one
    /// under it.
    fn new(script: &str) -> Self {
        let host = LuaHost::from_sources([("a.luau", script)]).unwrap();
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let shape = Shape2D::rect(Vec2::splat(8.0), Color::WHITE);
        let a = tree.insert(shape.named("A").at(Vec2::new(100.0, 50.0)));
        tree.attach(a, root).unwrap();
        let child = tree.insert(Shape2D::rect(Vec2::splat(2.0), Color::RED).named("Child"));
        tree.attach(child, a).unwrap();
        tree.set_script(a, ScriptRef::new("a.luau"));
        Self {
            tree,
            host,
            a,
            render: MockRenderer::new(),
        }
    }

    fn frame(&mut self) -> Vec<RecordedCall> {
        let (mut audio, mut physics) = (MockAudio::new(), LinearPhysics::new());
        let input = Input::default();
        let mut servers = Servers {
            rendering: &mut self.render,
            audio: &mut audio,
            physics: &mut physics,
            input: &input,
            assets: None,
            scripts: Some(&self.host),
        };
        self.tree.flush(&mut servers);
        self.tree.process(&mut servers, 0.25);
        self.draw()
    }

    fn draw(&mut self) -> Vec<RecordedCall> {
        self.render.clear_calls();
        self.render.begin_frame(Rect::new(0.0, 0.0, 400.0, 300.0));
        self.tree.draw(&mut DrawContext::new(&mut self.render));
        self.render.end_frame();
        self.render.take_calls()
    }

    fn errors(&mut self) -> String {
        format!("{:?}", self.tree.take_script_errors())
    }
}

/// What was drawn, in order: the colour and a letter for the kind.
fn kinds(calls: &[RecordedCall]) -> Vec<&'static str> {
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawRect { color, .. } if *color == Color::RED => Some("child"),
            RecordedCall::DrawRect { .. } => Some("node"),
            RecordedCall::DrawCircle { .. } => Some("circle"),
            RecordedCall::DrawText { .. } => Some("text"),
            RecordedCall::DrawTriangles { .. } => Some("triangles"),
            _ => None,
        })
        .collect()
}

#[test]
fn it_draws_over_its_node_and_under_its_children() {
    let mut g = Game::new(
        r#"
        function draw(self)
            paint.circle(vec2(3, 0), 5, { r = 0, g = 1, b = 0 })
            paint.rect(vec2(0, 0), vec2(4, 2))
            paint.line(vec2(0, 0), vec2(9, 0), nil, 2)
            paint.text("hi", vec2(0, 0))
        end
        "#,
    );
    let calls = g.frame();
    assert_eq!(g.errors(), "[]");
    // The rectangle and the line in a row are one drawing.
    assert_eq!(
        kinds(&calls),
        ["node", "circle", "triangles", "text", "child"]
    );
    let at = calls.iter().find_map(|c| match c {
        RecordedCall::DrawCircle {
            center,
            radius,
            color,
            ..
        } => Some((*center, *radius, *color)),
        _ => None,
    });
    let green = Color::new(0.0, 1.0, 0.0, 1.0);
    assert_eq!(at, Some((Vec2::new(103.0, 50.0), 5.0, green)));
}

#[test]
fn it_stays_until_the_next_draw_and_goes_with_the_script() {
    let mut g = Game::new(
        r#"
        self_times = 0
        function draw(self)
            self_times += 1
            for i = 1, self_times do paint.circle(vec2(i, 0), 1) end
        end
        "#,
    );
    let circles = |calls: &[RecordedCall]| kinds(calls).iter().filter(|k| **k == "circle").count();
    assert_eq!(circles(&g.frame()), 1);
    assert_eq!(circles(&g.draw()), 1);
    assert_eq!(circles(&g.frame()), 2);
    // Hidden: not asked. A paused game: what was drawn last.
    g.tree.get_as_mut::<Shape2D>(g.a).unwrap().visible = false;
    assert_eq!(circles(&g.frame()), 0);
    g.tree.get_as_mut::<Shape2D>(g.a).unwrap().visible = true;
    assert_eq!(circles(&g.frame()), 3);
    g.tree.set_paused(true);
    assert_eq!(circles(&g.frame()), 3);
    g.tree.set_paused(false);
    g.tree.clear_script(g.a);
    assert_eq!(circles(&g.frame()), 0);
}

#[test]
fn a_place_moves_what_comes_after_it() {
    let mut g = Game::new(
        r#"
        function draw(self)
            paint.place(vec2(10, 0), 0, 2)
            paint.circle(vec2(1, 0), 3)
            paint.place()
            paint.circle(vec2(1, 0), 3)
        end
        "#,
    );
    let circles: Vec<_> = g
        .frame()
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawCircle { center, radius, .. } => Some((center.x, *radius)),
            _ => None,
        })
        .collect();
    assert_eq!(circles, [(112.0, 6.0), (101.0, 3.0)]);
}

#[test]
fn paint_says_what_is_wrong() {
    for (script, expected) in [
        (
            "function process(self, dt) paint.circle(vec2(0, 0), 1) end",
            "only works in the script's `draw(self)`",
        ),
        (
            "function draw(self) paint.circle(vec2(0, 0), 1, 'red') end",
            "a colour is { r =, g =, b =, a = }",
        ),
        (
            "function draw(self) paint.polyline({ vec2(0, 0), 3 }) end",
            "point 2 is a",
        ),
        (
            "function draw(self) paint.polyline({}, nil, { joint = 'Soft' }) end",
            "`joint` is Sharp, Bevel, Round, not",
        ),
    ] {
        let mut g = Game::new(script);
        let calls = g.frame();
        let errors = g.errors();
        assert!(errors.contains(expected), "{script}: {errors}");
        assert_eq!(kinds(&calls), ["node", "child"]);
    }
}
