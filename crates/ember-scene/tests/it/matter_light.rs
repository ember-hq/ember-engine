//! How a `Matter2D` lights the dark, is tinted by the sky and tells what
//! happened (ADR-153).

use crate::common;

use common::Harness;
use ember_core::Color;
use ember_matter::{Happening, stuff};
use ember_scene::{
    Darkness2D, DrawContext, Matter2D, MatterEvent, Node2D, NodeId, NodeName, NodeTree,
};
use ember_servers::{Light, RecordedCall};
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;

struct Night {
    tree: NodeTree,
    h: Harness,
    matter: NodeId,
}

impl Night {
    fn new(fire: bool) -> Self {
        let mut tree = NodeTree::new();
        let mut m = Matter2D::new();
        m.size = Vec2::new(256.0, 96.0);
        m.world().fill_rect(1, 80, 254, 15, stuff("stone").unwrap());
        m.world().fill_rect(150, 70, 60, 10, stuff("snow").unwrap());
        if fire {
            m.world().fill_rect(40, 76, 24, 4, stuff("ember").unwrap());
        }
        let root = tree.insert(Darkness2D::new(Color::rgb(0.1, 0.1, 0.2)));
        tree.set_root(root);
        let place = tree.insert(Node2D::new().at(Vec2::new(1000.0, 0.0)));
        tree.attach(place, root).unwrap();
        let matter = tree.insert(m);
        tree.attach(matter, place).unwrap();
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Self { tree, h, matter }
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.matter).unwrap()
    }
    /// Plays `frames`, draws one, and gives what the last frame asked for.
    fn play(&mut self, frames: u32) -> Vec<RecordedCall> {
        let mut before = 0;
        for _ in 0..frames {
            before = self.h.render.calls().len();
            self.tree.physics_process(&mut self.h.servers(), DT);
            self.tree.process(&mut self.h.servers(), DT);
            self.tree.flush(&mut self.h.servers());
        }
        self.tree.draw(&mut DrawContext::new(&mut self.h.render));
        self.h.render.calls()[before..].to_vec()
    }
    fn lights(&mut self, frames: u32) -> Vec<Light> {
        self.play(frames)
            .into_iter()
            .find_map(|c| match c {
                RecordedCall::DrawLights { lights, .. } => Some(lights),
                _ => None,
            })
            .expect("the darkness draws its lights")
    }
}

#[test]
fn a_fire_lights_the_dark_and_its_embers_stay_bright() {
    let mut night = Night::new(true);
    let lights = night.lights(60);
    assert_eq!(lights.len(), 2, "a wide light, and one for the embers");
    let (wide, near) = (&lights[0], &lights[1]);
    for l in &lights {
        assert!((l.center - Vec2::new(1052.0, 76.0)).length() < 8.0, "{l:?}");
    }
    assert!(wide.radius > 60.0 && near.radius < wide.radius / 2.0);
    // The end of the ember bed is at least as bright as it is painted.
    let t: f32 = 12.0 / near.radius;
    let fall = (1.0 - t * t) * (1.0 - t * t);
    let red = 0.1 + fall * near.energy * near.color.r + wide.energy * wide.color.r * 0.8;
    assert!(red >= 1.0, "{red}");
}

#[test]
fn the_light_flickers_gently_and_follows_its_settings() {
    let mut night = Night::new(true);
    night.play(120);
    let energies: Vec<f32> = (0..60).map(|_| night.lights(2)[0].energy).collect();
    let (low, high) = energies
        .iter()
        .fold((f32::MAX, 0.0f32), |(a, b), &e| (a.min(e), b.max(e)));
    assert!(high > low * 1.02 && high < low * 1.4, "{low} to {high}");

    night.matter().glow_color = Color::rgb(0.2, 1.0, 0.2);
    assert_eq!(night.lights(1)[0].color, Color::rgb(0.2, 1.0, 0.2));
    night.matter().glow_energy = 0.0;
    assert!(night.lights(1).is_empty());
}

#[test]
fn no_more_fires_light_than_allowed() {
    let mut night = Night::new(true);
    let ember = stuff("ember").unwrap();
    night.matter().world().fill_rect(220, 76, 8, 4, ember);
    assert_eq!(night.lights(30).len(), 4);
    night.matter().glow_lights = 1;
    let lights = night.lights(30);
    assert_eq!(lights.len(), 2);
    assert!(lights[0].center.x < 1100.0, "the brightest stays");
}

#[test]
fn no_fire_no_light_and_a_dead_one_fades() {
    assert!(Night::new(false).lights(30).is_empty());
    let mut night = Night::new(true);
    let before = night.lights(60)[0].energy;
    night.matter().world().dig_circle(52.0, 76.0, 20.0, true);
    let fading = night.lights(20);
    assert!(!fading.is_empty() && fading[0].energy < before);
    let after = night.lights(600);
    let left = night.matter().world().count(ember_matter::mats::EMBER);
    assert!(after.is_empty(), "{left} embers, {after:?}");
}

/// The tint is a setting of the draw: a new one sends no pixel.
#[test]
fn the_sky_tints_the_snow_without_a_new_picture() {
    let mut night = Night::new(false);
    // Snow lands and settles.
    night.play(900);
    let plain = night.play(1);
    assert!(
        plain
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawSprite { .. }))
    );
    assert!(
        !plain
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawSpriteMaterial { .. }))
    );

    let mut made = 0;
    for hour in 0..30 {
        let pink = hour as f32 / 60.0;
        let m = night.matter();
        m.snow_light = Color::rgb(1.0, 1.0 - pink, 1.0 - pink);
        m.snow_shade = Color::rgb(0.8, 0.8, 1.0);
        let calls = night.play(1);
        let values = calls.iter().find_map(|c| match c {
            RecordedCall::DrawSpriteMaterial { values, .. } => Some(values.clone()),
            _ => None,
        });
        assert_eq!(
            values.expect("drawn with the shader"),
            [[1.0, 1.0 - pink, 1.0 - pink, 1.0], [0.8, 0.8, 1.0, 1.0]]
        );
        assert!(!calls.iter().any(|c| matches!(
            c,
            RecordedCall::UpdateTexture(..) | RecordedCall::CreateTexture(_)
        )));
        made += calls
            .iter()
            .filter(|c| matches!(c, RecordedCall::CreateShader { .. }))
            .count();
    }
    assert_eq!(made, 1, "one shader for the node");

    // It goes with the node.
    night.tree.remove(night.matter);
    let calls = night.play(1);
    let gone = |c: &RecordedCall| matches!(c, RecordedCall::DestroyShader(_));
    assert!(calls.iter().any(gone));
}

/// The signal comes with the place in the world, and only to who listens.
#[test]
fn it_tells_what_happened_and_where() {
    use std::sync::{Arc, Mutex};
    let mut night = Night::new(false);
    let own = night.matter().transform_mut().unwrap();
    own.position = Vec2::new(0.0, 50.0);
    let water = stuff("water").unwrap();
    night.matter().world().fill_rect(100, 30, 8, 4, water);
    // Nobody listens: this splash is lost, not kept for later.
    night.play(90);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&heard);
    let id = night.matter;
    night
        .tree
        .connect::<MatterEvent>(id, move |_, e| sink.lock().unwrap().push(*e));
    night.play(30);
    assert!(heard.lock().unwrap().is_empty());

    night.matter().world().fill_rect(60, 30, 8, 4, water);
    night.play(120);
    let heard = heard.lock().unwrap();
    let splash = heard.iter().find(|e| e.kind == Happening::Splashed);
    let splash = splash.expect("it was told");
    assert_eq!(splash.node, id);
    assert!(
        (splash.at - Vec2::new(1064.0, 129.0)).length() < 6.0,
        "{splash:?}"
    );
    assert!(splash.amount > 0);
}
