//! A control's script draws from the control's top left (ADR-166).

use ember_core::math::Rect;
use ember_input::Input;
use ember_scene::{DrawContext, NodeTree, ScriptRef, Servers};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer, RecordedCall, RenderingServer};
use ember_ui::prelude::*;
use glam::Vec2;

#[test]
fn a_control_draws_from_its_top_left_and_knows_its_size() {
    let host = LuaHost::from_sources([(
        "gauge.luau",
        "function draw(self) paint.circle(paint.size() / 2, 4) end",
    )])
    .unwrap();
    let mut tree = NodeTree::with_root(UiRoot::new(Theme::default()));
    let root = tree.root().unwrap();
    let id = tree.insert(Panel::new().with_anchors(Anchors::FULL_RECT));
    tree.attach(id, root).unwrap();
    tree.set_script(id, ScriptRef::new("gauge.luau"));

    let mut render = MockRenderer::new();
    render.begin_frame(Rect::new(20.0, 30.0, 400.0, 300.0));
    render.end_frame();
    let (mut audio, mut physics) = (MockAudio::new(), LinearPhysics::new());
    let input = Input::default();
    let mut servers = Servers {
        rendering: &mut render,
        audio: &mut audio,
        physics: &mut physics,
        input: &input,
        assets: None,
        scripts: Some(&host),
    };
    tree.flush(&mut servers);
    tree.process(&mut servers, 0.25);
    assert!(tree.take_script_errors().is_empty());
    let rect = tree.get(id).unwrap().local_bounds().unwrap();
    render.clear_calls();
    render.begin_frame(Rect::new(0.0, 0.0, 400.0, 300.0));
    tree.draw(&mut DrawContext::new(&mut render));
    render.end_frame();
    let middle = render.calls().iter().find_map(|c| match c {
        RecordedCall::DrawCircle { center, .. } => Some(*center),
        _ => None,
    });
    let wanted = Vec2::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    assert_eq!(middle, Some(wanted));
}
