//! `Matter2D` (ADR-153): the node around `ember-matter`'s world.

use crate::common;

use common::Harness;
use ember_matter::{mats::*, stuff};
use ember_scene::{Matter2D, NodeId, NodeTree};
use ember_servers::RecordedCall;
use glam::Vec2;

const DT: f32 = 1.0 / 60.0;

struct Game {
    tree: NodeTree,
    h: Harness,
    id: NodeId,
}

impl Game {
    fn new(node: Matter2D) -> Self {
        let mut tree = NodeTree::new();
        let id = tree.insert(node);
        tree.set_root(id);
        let mut h = Harness::new();
        tree.flush(&mut h.servers());
        Self { tree, h, id }
    }
    fn matter(&mut self) -> &mut Matter2D {
        self.tree.get_as_mut::<Matter2D>(self.id).unwrap()
    }
    /// One frame; the parts of the picture it sent.
    fn frame(&mut self, dt: f32) -> Vec<[u32; 4]> {
        let before = self.h.render.calls().len();
        self.tree.physics_process(&mut self.h.servers(), dt);
        self.tree.process(&mut self.h.servers(), dt);
        self.h.render.calls()[before..]
            .iter()
            .filter_map(|c| match c {
                &RecordedCall::UpdateTexture(_, part) => Some(part),
                _ => None,
            })
            .collect()
    }
}

fn node() -> Matter2D {
    let mut m = Matter2D::new();
    m.size = Vec2::new(128.0, 96.0);
    m
}

#[test]
fn it_steps_sixty_times_a_second_at_any_rate() {
    for (dt, frames) in [(DT, 120), (1.0 / 30.0, 60), (1.0 / 120.0, 240)] {
        let mut g = Game::new(node());
        for _ in 0..frames {
            g.frame(dt);
        }
        let ticks = g.matter().world().tick;
        assert!((119..=120).contains(&ticks), "{ticks} at {dt}");
    }
}

#[test]
fn it_sends_only_what_changed() {
    let mut g = Game::new(node());
    let snow = stuff("snow").unwrap();
    assert!(g.frame(DT).is_empty(), "nothing changed since the start");
    g.matter().world().fill_rect(60, 20, 2, 2, snow);
    let parts = g.frame(DT);
    assert_eq!(parts.len(), 1);
    assert!(parts[0][2] < 20 && parts[0][3] < 20, "{parts:?}");
    for _ in 0..600 {
        g.frame(DT);
    }
    assert!(g.frame(DT).is_empty(), "at rest it sends nothing");
}

#[test]
fn a_new_size_or_seed_starts_an_empty_world() {
    let mut g = Game::new(node());
    let stone = stuff("stone").unwrap();
    g.matter().world().fill_rect(10, 10, 5, 5, stone);
    let filled = g.matter().world().count(STONE);
    g.matter().seed = 9;
    let frame = g.matter().world().count(STONE);
    assert_eq!(filled - frame, 25);
    g.matter().size = Vec2::new(64.0, 64.0);
    assert_eq!(g.matter().world().w, 64);
    g.frame(DT);
    // A size no world can have is held to one it can.
    g.matter().size = Vec2::new(-4.0, 1.0e9);
    let w = g.matter().world();
    assert_eq!((w.w, w.h), (16, 2048));
}

/// Settings reach the matter, and the same settings give the same world.
#[test]
fn it_snows_the_same_way_twice() {
    let run = |seed| {
        let mut m = node();
        (m.seed, m.snowfall, m.wind) = (seed, 0.8, 0.3);
        let mut g = Game::new(m);
        for _ in 0..400 {
            g.frame(DT);
        }
        assert!(g.matter().world().count(SNOW) > 100);
        (g.matter().temperature, g.matter().sun) = (12.0, 400.0);
        g.matter().snowfall = 0.0;
        for _ in 0..3600 {
            g.frame(DT);
        }
        assert!(g.matter().world().count(WATER) > 0, "it thaws");
        g.matter().world().hash()
    };
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
}

/// By itself the ground is frozen on top and warm below; the settings say how
/// warm and how deep.
#[test]
fn the_ground_is_warm_below_its_frost() {
    let frozen = |change: &dyn Fn(&mut Matter2D)| {
        let mut m = node();
        change(&mut m);
        let mut g = Game::new(m);
        let world = g.matter().world();
        world.fill_rect(1, 30, 126, 65, stuff("soil").unwrap());
        (30..95)
            .filter(|&y| world.look(60, y).unwrap().name == "frozen soil")
            .count()
    };
    assert!((9..=14).contains(&frozen(&|_| ())), "{}", frozen(&|_| ()));
    assert!((26..=34).contains(&frozen(&|m| m.frost_depth = 30.0)));
    assert_eq!(frozen(&|m| m.ground_temperature = -2.0), 65);
    assert_eq!(frozen(&|m| m.temperature = 5.0), 0);
}
