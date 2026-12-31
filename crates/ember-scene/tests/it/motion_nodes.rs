//! The N3 nodes (ADR-069), headless: `Tween`, `Path2D` /
//! `PathFollow2D` and `Particles2D`, driven through the tree.

use crate::common;

use common::Harness;
use ember_core::{Color, Variant};
use ember_scene::tween::{Ease, Repeat};
use ember_scene::{
    Node2D, NodeId, NodeTree, PackedScene, Particles2D, ParticlesFinished, Path2D, PathEnded,
    PathFollow2D, Shape2D, Tween, TweenFinished, builtin_classes,
};
use ember_servers::RecordedCall;
use glam::Vec2;
use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex};

const DT: f32 = 1.0 / 60.0;

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    said: Arc<Mutex<Vec<(&'static str, NodeId)>>>,
}

impl World {
    fn new() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let said: Arc<Mutex<Vec<(&'static str, NodeId)>>> = Arc::default();
        let s = said.clone();
        tree.connect::<TweenFinished>(root, move |_, e| {
            s.lock().unwrap().push(("tween", e.node));
        });
        let s = said.clone();
        tree.connect::<PathEnded>(root, move |_, e| {
            s.lock().unwrap().push(("path", e.node));
        });
        let s = said.clone();
        tree.connect::<ParticlesFinished>(root, move |_, e| {
            s.lock().unwrap().push(("particles", e.node));
        });
        Self {
            tree,
            h: Harness::new(),
            root,
            said,
        }
    }

    fn add(&mut self, parent: NodeId, node: impl ember_scene::Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    fn frames(&mut self, n: usize) {
        self.tree.flush(&mut self.h.servers());
        for _ in 0..n {
            self.tree.process(&mut self.h.servers(), DT);
        }
    }

    fn said(&self) -> Vec<(&'static str, NodeId)> {
        std::mem::take(&mut *self.said.lock().unwrap())
    }

    fn shape(&self, id: NodeId) -> &Shape2D {
        self.tree.get_as::<Shape2D>(id).unwrap()
    }
}

fn near(a: Vec2, b: Vec2) -> bool {
    a.distance(b) < 1e-3
}

// --- Tween --------------------------------------------------------------

#[test]
fn tweens_move_floats_vectors_and_colours_to_their_end() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::circle(10.0, Color::WHITE));
    let moves = w.add(s, Tween::to("position", Vec2::new(100.0, 50.0), 1.0));
    w.add(s, Tween::to("radius", 40.0_f32, 0.5).eased(Ease::QuadOut));
    w.add(s, Tween::to("color", Color::RED, 0.25));
    w.frames(30);
    let half = w.shape(s);
    assert!(
        near(half.transform.position, Vec2::new(50.0, 25.0)),
        "{:?}",
        half.transform.position
    );
    assert!(w.tree.get_as::<Tween>(moves).unwrap().is_running());
    w.frames(40);
    let done = w.shape(s);
    assert!(near(done.transform.position, Vec2::new(100.0, 50.0)));
    assert_eq!(done.radius, 40.0);
    assert_eq!(done.color, Color::RED);
    assert!(!w.tree.get_as::<Tween>(moves).unwrap().is_running());
}

#[test]
fn a_tween_of_no_length_jumps_to_its_end_and_says_so_once() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::default());
    let jump = w.add(s, Tween::to("radius", 7.0_f32, 0.0));
    w.frames(3);
    assert_eq!(w.shape(s).radius, 7.0);
    assert_eq!(w.said(), [("tween", jump)]);
    // Played again, there and back: it ends where it starts.
    let t = w.tree.get_as_mut::<Tween>(jump).unwrap();
    t.repeat = Repeat::Yoyo;
    t.to = Variant::Float(9.0);
    t.play();
    w.frames(3);
    assert_eq!(w.shape(s).radius, 7.0);
    assert_eq!(w.said(), [("tween", jump)]);
}

#[test]
fn a_tween_finishes_once_and_a_loop_never_does() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::default());
    let once = w.add(s, Tween::to("radius", 1.0_f32, 0.2).repeating(Repeat::Yoyo));
    w.add(s, Tween::to("size", Vec2::ONE, 0.1).repeating(Repeat::Loop));
    w.frames(120);
    assert_eq!(w.said(), [("tween", once)]);
    // Yoyo ends back at `from`, the value the radius had (16).
    assert_eq!(w.shape(s).radius, 16.0);
}

#[test]
fn a_delay_holds_from_and_from_overrides_the_current_value() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::default());
    w.add(
        s,
        Tween::to("radius", 30.0_f32, 0.5)
            .from(Variant::Int(10))
            .delayed(0.5),
    );
    w.frames(20);
    assert_eq!(w.shape(s).radius, 10.0, "an Int `from` counts as a float");
    w.frames(60);
    assert_eq!(w.shape(s).radius, 30.0);
}

#[test]
fn a_paused_tween_waits_for_play_and_stop_keeps_the_value() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::default());
    let t = w.add(
        s,
        Tween::to("radius", 0.0_f32, 1.0).from(100.0_f32).paused(),
    );
    w.frames(10);
    assert_eq!(w.shape(s).radius, 16.0);
    w.tree.get_as_mut::<Tween>(t).unwrap().play();
    w.frames(30);
    assert!((w.shape(s).radius - 50.0).abs() < 0.01);
    w.tree.get_as_mut::<Tween>(t).unwrap().stop();
    w.frames(10);
    assert!((w.shape(s).radius - 50.0).abs() < 0.01);
}

#[test]
fn a_tween_with_nothing_to_move_stops_without_panicking() {
    let mut w = World::new();
    let root = w.root;
    let s = w.add(root, Shape2D::default());
    let lost = w.add(s, Tween::to("radius", 1.0_f32, 1.0).on("../Nobody"));
    let unknown = w.add(s, Tween::to("wobble", 1.0_f32, 1.0));
    let mixed = w.add(s, Tween::to("radius", Vec2::ONE, 1.0).from(2.0_f32));
    w.frames(5);
    for t in [lost, unknown, mixed] {
        assert!(!w.tree.get_as::<Tween>(t).unwrap().is_running());
    }
    assert_eq!(w.shape(s).radius, 16.0);
    assert!(w.said().is_empty());
}

// --- Path2D / PathFollow2D ------------------------------------------------

fn square() -> Vec<Vec2> {
    vec![
        Vec2::ZERO,
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ]
}

#[test]
fn a_path_measures_and_samples_its_segments() {
    let open = Path2D::new(square());
    assert_eq!(open.length(), 30.0);
    assert_eq!(open.sample(5.0), Some((Vec2::new(5.0, 0.0), 0.0)));
    assert_eq!(open.sample(15.0), Some((Vec2::new(10.0, 5.0), FRAC_PI_2)));
    assert_eq!(open.sample(-4.0).unwrap().0, Vec2::ZERO);
    assert_eq!(open.sample(99.0).unwrap().0, Vec2::new(0.0, 10.0));

    let closed = Path2D::new(square()).closed();
    assert_eq!(closed.length(), 40.0);
    assert_eq!(closed.sample(35.0).unwrap().0, Vec2::new(0.0, 5.0));

    assert_eq!(Path2D::new(vec![]).sample(1.0), None);
    assert_eq!(Path2D::new(vec![]).length(), 0.0);
    let dot = Path2D::new(vec![Vec2::new(3.0, 4.0)]);
    assert_eq!(dot.length(), 0.0);
    assert_eq!(dot.sample(2.0), Some((Vec2::new(3.0, 4.0), 0.0)));
}

#[test]
fn a_follower_rides_its_path_and_turns_with_it() {
    let mut w = World::new();
    let root = w.root;
    let path = w.add(
        root,
        Path2D::new(square()).closed().at(Vec2::new(100.0, 0.0)),
    );
    let rider = w.add(path, PathFollow2D::new(60.0));
    let child = w.add(rider, Node2D::default());
    w.frames(15); // 15 px: down the right side
    let f = w.tree.get_as::<PathFollow2D>(rider).unwrap();
    assert!(near(f.transform.position, Vec2::new(10.0, 5.0)));
    assert!((f.transform.rotation - FRAC_PI_2).abs() < 1e-4);
    assert!(near(w.tree.global_position(child), Vec2::new(110.0, 5.0)));
    w.frames(30); // 45 px around a 40 px loop: 5 px in again
    let f = w.tree.get_as::<PathFollow2D>(rider).unwrap();
    assert!((f.progress - 5.0).abs() < 1e-3);
    assert!(near(f.transform.position, Vec2::new(5.0, 0.0)));
    assert!(w.said().is_empty(), "a loop never ends");
}

#[test]
fn a_follower_that_does_not_loop_stops_at_the_end_once() {
    let mut w = World::new();
    let root = w.root;
    let path = w.add(root, Path2D::new(square()));
    let rider = w.add(path, PathFollow2D::new(120.0).once().upright());
    w.frames(30);
    let f = w.tree.get_as::<PathFollow2D>(rider).unwrap();
    assert_eq!(f.progress, 30.0);
    assert_eq!(f.transform.position, Vec2::new(0.0, 10.0));
    assert_eq!(f.transform.rotation, 0.0, "upright");
    assert_eq!(
        f.progress_ratio(w.tree.get_as::<Path2D>(path).unwrap()),
        1.0
    );
    assert_eq!(w.said(), [("path", rider)]);
    // Sent back, it ends again at the start.
    w.tree.get_as_mut::<PathFollow2D>(rider).unwrap().speed = -120.0;
    w.frames(30);
    assert_eq!(w.said(), [("path", rider)]);
}

#[test]
fn a_follower_with_no_path_stays_put() {
    let mut w = World::new();
    let root = w.root;
    let lone = w.add(root, {
        let mut f = PathFollow2D::new(100.0);
        f.transform.position = Vec2::new(7.0, 7.0);
        f
    });
    w.frames(10);
    let f = w.tree.get_as::<PathFollow2D>(lone).unwrap();
    assert_eq!(f.transform.position, Vec2::new(7.0, 7.0));
}

// --- Particles2D ------------------------------------------------------------

#[test]
fn an_emitter_keeps_its_rate_and_never_passes_its_pool() {
    let mut w = World::new();
    let root = w.root;
    let p = w.add(root, {
        let mut p = Particles2D::new().flowing(100, 10.0);
        p.lifetime = 10.0;
        p
    });
    // 10 a second, fractions carried: 10 after 1 s, 15 after 1.5 s.
    w.frames(60);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 10);
    w.frames(30);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 15);

    let capped = w.add(root, {
        let mut p = Particles2D::new().flowing(8, 600.0);
        p.lifetime = 10.0;
        p
    });
    w.frames(60);
    let c = w.tree.get_as::<Particles2D>(capped).unwrap();
    assert_eq!(c.alive(), 8);
}

#[test]
fn a_one_shot_bursts_dies_out_and_says_so() {
    let mut w = World::new();
    let root = w.root;
    let p = w.add(root, {
        let mut p = Particles2D::new().one_shot(12);
        p.lifetime = 0.5;
        p
    });
    w.frames(1);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 12);
    w.frames(40);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 0);
    assert_eq!(w.said(), [("particles", p)]);
    w.frames(40);
    assert!(w.said().is_empty(), "only once");
}

#[test]
fn the_same_seed_gives_the_same_particles() {
    let run = |seed: u32| {
        let mut w = World::new();
        let root = w.root;
        let p = w.add(root, {
            let mut p = Particles2D::new();
            p.seed = seed;
            p.gravity = Vec2::new(0.0, 98.0);
            p
        });
        w.frames(45);
        w.tree.get_as::<Particles2D>(p).unwrap().dots().to_vec()
    };
    assert_eq!(run(7), run(7));
    assert_ne!(run(7), run(8));
}

#[test]
fn particles_stay_in_the_world_unless_local() {
    let trail = |local: bool| {
        let mut w = World::new();
        let root = w.root;
        let p = w.add(root, {
            let mut p = Particles2D::new().one_shot(1);
            p.speed_min = 0.0;
            p.speed_max = 0.0;
            p.local_coords = local;
            p.at(Vec2::new(50.0, 0.0))
        });
        w.frames(1);
        w.tree
            .get_as_mut::<Particles2D>(p)
            .unwrap()
            .transform
            .position = Vec2::new(80.0, 0.0);
        w.frames(1);
        let dot = w.tree.get_as::<Particles2D>(p).unwrap().dots()[0].pos;
        w.h.render.take_calls();
        w.tree
            .draw(&mut ember_scene::DrawContext::new(&mut w.h.render));
        let drawn: Vec<Vec2> =
            w.h.render
                .take_calls()
                .into_iter()
                .flat_map(|c| match c {
                    RecordedCall::DrawCircles { circles, .. } => {
                        circles.into_iter().map(|c| c.center).collect()
                    }
                    _ => Vec::new(),
                })
                .collect();
        (dot, drawn)
    };
    // World: born at x = 50 and left there when the emitter moved.
    let (dot, drawn) = trail(false);
    assert_eq!(dot, Vec2::new(50.0, 0.0));
    assert_eq!(drawn, [Vec2::new(50.0, 0.0)]);
    // Local: at the emitter's origin, so it moved with it.
    let (dot, drawn) = trail(true);
    assert_eq!(dot, Vec2::ZERO);
    assert_eq!(drawn, [Vec2::new(80.0, 0.0)]);
}

#[test]
fn particles_fade_from_start_to_end() {
    let p = Particles2D::default();
    assert_eq!(p.color_at(0.0), p.color_start);
    assert_eq!(p.color_at(p.lifetime), p.color_end);
    assert!((p.color_at(p.lifetime / 2.0).a - 0.5).abs() < 1e-4);
}

// --- Particles2D, v0.5 E1 -------------------------------------------------------

/// Where `n` still particles of a one-shot of `shape` are born.
fn born_in(shape: ember_scene::EmissionShape, extents: Vec2) -> Vec<Vec2> {
    let mut p = Particles2D::new().one_shot(64);
    p.speed_min = 0.0;
    p.speed_max = 0.0;
    p.emission_shape = shape;
    p.emission_extents = extents;
    p.advance(0.0, glam::Affine2::from_translation(Vec2::new(100.0, 50.0)));
    p.dots().iter().map(|d| d.pos).collect()
}

#[test]
fn particles_come_out_of_a_point_a_line_a_box_or_a_circle() {
    use ember_scene::EmissionShape as S;
    let o = Vec2::new(100.0, 50.0);
    assert!(born_in(S::Point, Vec2::splat(9.0)).iter().all(|p| *p == o));
    let line = born_in(S::Line, Vec2::new(10.0, 0.0));
    assert!(
        line.iter()
            .all(|p| p.y == 50.0 && (p.x - 100.0).abs() <= 10.0)
    );
    assert!(line.iter().any(|p| p.x < 95.0) && line.iter().any(|p| p.x > 105.0));
    let rect = born_in(S::Rect, Vec2::new(10.0, 4.0));
    assert!(
        rect.iter()
            .all(|p| (p.x - 100.0).abs() <= 10.0 && (p.y - 50.0).abs() <= 4.0)
    );
    assert!(rect.iter().any(|p| (p.y - 50.0).abs() > 2.0));
    let circle = born_in(S::Circle, Vec2::splat(8.0));
    assert!(circle.iter().all(|p| p.distance(o) <= 8.0 + 1e-3));
    assert!(circle.iter().any(|p| p.distance(o) > 4.0));
}

#[test]
fn a_middle_colour_stop_shapes_the_ramp() {
    let mut p = Particles2D::default();
    p.lifetime = 1.0;
    p.color_start = Color::new(1.0, 0.0, 0.0, 1.0);
    p.color_mid = Color::new(0.0, 1.0, 0.0, 1.0);
    p.color_end = Color::new(0.0, 0.0, 1.0, 0.0);
    let straight = p.color_at(0.25);
    p.color_mid_at = 0.5;
    assert_eq!(p.color_at(0.0), p.color_start);
    assert_eq!(p.color_at(0.5), p.color_mid);
    assert_eq!(p.color_at(1.0), p.color_end);
    let quarter = p.color_at(0.25);
    assert!((quarter.r - 0.5).abs() < 1e-5 && (quarter.g - 0.5).abs() < 1e-5);
    assert_ne!(quarter, straight);
}

#[test]
fn pixel_particles_are_whole_pixel_squares() {
    let mut w = World::new();
    let root = w.root;
    w.add(root, {
        let mut p = Particles2D::new().one_shot(3);
        p.speed_min = 0.0;
        p.speed_max = 0.0;
        p.pixel = true;
        p.size = 0.5;
        p.at(Vec2::new(10.7, 4.2))
    });
    w.frames(1);
    w.h.render.take_calls();
    w.tree
        .draw(&mut ember_scene::DrawContext::new(&mut w.h.render));
    let calls = w.h.render.take_calls();
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawCircles { .. }))
    );
    let corners: Vec<Vec2> = calls
        .into_iter()
        .flat_map(|c| match c {
            RecordedCall::DrawTriangles { vertices, .. } => {
                vertices.into_iter().map(|v| v.pos).collect()
            }
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(corners.len(), 3 * 6);
    assert!(corners.iter().all(|p| *p == p.round()), "{corners:?}");
    let (lo, hi) = corners
        .iter()
        .fold((corners[0], corners[0]), |(a, b), p| (a.min(*p), b.max(*p)));
    assert_eq!((lo, hi), (Vec2::new(10.0, 4.0), Vec2::new(11.0, 5.0)));
}

/// A still emitter at (0, 0) dropping particles on `ground` under it.
fn dropping(collide: ember_scene::GroundHit) -> Particles2D {
    let mut p = Particles2D::new().one_shot(8);
    p.speed_min = 0.0;
    p.speed_max = 0.0;
    p.gravity = Vec2::new(0.0, 200.0);
    p.lifetime = 5.0;
    p.collide = collide;
    p.ground_y = 20.0;
    p
}

#[test]
fn particles_stop_bounce_or_die_on_a_flat_ground() {
    use ember_scene::GroundHit;
    let run = |hit: GroundHit, frames: usize| {
        let mut w = World::new();
        let root = w.root;
        let p = w.add(root, dropping(hit));
        w.frames(frames);
        w.tree.get_as::<Particles2D>(p).unwrap().dots().to_vec()
    };
    // Without collide they fall through.
    assert!(run(GroundHit::None, 60).iter().all(|d| d.pos.y > 20.0));
    let stopped = run(GroundHit::Stop, 60);
    assert_eq!(stopped.len(), 8);
    assert!(
        stopped
            .iter()
            .all(|d| d.rest && d.pos.y <= 20.0 && d.pos.y > 19.5),
        "{stopped:?}"
    );
    assert!(run(GroundHit::Die, 60).is_empty());
    // A bounce goes back up a little, then it lies down.
    let mut w = World::new();
    let root = w.root;
    let p = w.add(root, {
        let mut p = dropping(GroundHit::Bounce);
        p.bounce = 0.5;
        p
    });
    let mut went_up = false;
    for _ in 0..240 {
        w.frames(1);
        let d = w.tree.get_as::<Particles2D>(p).unwrap().dots()[0];
        went_up |= d.vel.y < 0.0;
        assert!(d.pos.y <= 20.0);
    }
    assert!(went_up);
    assert!(w.tree.get_as::<Particles2D>(p).unwrap().dots()[0].rest);
}

#[test]
fn particles_land_on_a_tile_map_found_by_path() {
    let mut w = World::new();
    let root = w.root;
    // Row 3 (y 24..32) is solid; the map sits 100 px right.
    let mut map =
        ember_scene::TileMap::from_rows(&["    ", "    ", "    ", "####"], Vec2::splat(8.0))
            .named("Floor");
    map.transform.position = Vec2::new(100.0, 0.0);
    w.add(root, map);
    let p = w.add(root, {
        let mut p = dropping(ember_scene::GroundHit::Stop);
        p.ground = "../Floor".into();
        p.at(Vec2::new(110.0, 0.0))
    });
    // One more beside the map falls on past it.
    let off = w.add(root, {
        let mut p = dropping(ember_scene::GroundHit::Stop);
        p.ground = "../Floor".into();
        p.at(Vec2::new(10.0, 0.0))
    });
    w.frames(60);
    let dots = w.tree.get_as::<Particles2D>(p).unwrap().dots().to_vec();
    assert!(
        dots.iter()
            .all(|d| d.rest && d.pos.y <= 24.0 && d.pos.y > 23.5),
        "{dots:?}"
    );
    let off = w.tree.get_as::<Particles2D>(off).unwrap().dots().to_vec();
    assert!(off.iter().all(|d| !d.rest && d.pos.y > 24.0));
}

#[test]
fn a_burst_keeps_the_particles_alive_and_can_come_from_elsewhere() {
    let mut w = World::new();
    let root = w.root;
    let p = w.add(root, {
        let mut p = Particles2D::new().one_shot(20);
        p.amount = 20;
        p.emitting = false;
        p.lifetime = 2.0;
        p.speed_min = 0.0;
        p.speed_max = 0.0;
        p
    });
    w.frames(1);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 0);
    w.tree.get_as_mut::<Particles2D>(p).unwrap().burst(5, None);
    w.frames(1);
    w.tree
        .get_as_mut::<Particles2D>(p)
        .unwrap()
        .burst(4, Some(Vec2::new(30.0, 40.0)));
    w.frames(1);
    let e = w.tree.get_as::<Particles2D>(p).unwrap();
    assert_eq!(e.alive(), 9, "the first five are still there");
    assert_eq!(
        e.dots()
            .iter()
            .filter(|d| d.pos == Vec2::new(30.0, 40.0))
            .count(),
        4
    );
    // More than the pool has free: only what fits.
    w.tree.get_as_mut::<Particles2D>(p).unwrap().burst(50, None);
    w.frames(1);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 20);
    // A one-shot says it finished once they all died.
    w.frames(150);
    assert_eq!(w.said(), [("particles", p)]);
}

#[test]
fn a_kept_restart_fires_a_one_shot_again_over_the_last_one() {
    let mut w = World::new();
    let root = w.root;
    let p = w.add(root, {
        let mut p = Particles2D::new().one_shot(10);
        p.amount = 30;
        p.lifetime = 2.0;
        p
    });
    w.frames(1);
    assert_eq!(w.tree.get_as::<Particles2D>(p).unwrap().alive(), 30);
    // The pool was full: reuse a smaller one to see two bursts add up.
    {
        let e = w.tree.get_as_mut::<Particles2D>(p).unwrap();
        e.restart();
        e.amount = 12;
    }
    w.frames(1);
    let first: Vec<_> = w.tree.get_as::<Particles2D>(p).unwrap().dots().to_vec();
    assert_eq!(first.len(), 12);
    {
        let e = w.tree.get_as_mut::<Particles2D>(p).unwrap();
        e.amount = 24;
        e.restart_keeping();
    }
    w.frames(1);
    let e = w.tree.get_as::<Particles2D>(p).unwrap();
    assert_eq!(e.alive(), 24, "the first burst stayed");
    assert_ne!(e.dots()[12].vel, first[0].vel, "the random pattern went on");
}

// --- Scene files --------------------------------------------------------------

const SCENE: &str = r#"(
    format: 1,
    uid: "uid://motion_nodes",
    nodes: [
        (name: "Root", class: "Node2D"),
        (
            name: "Rail",
            class: "Path2D",
            parent: ".",
            properties: {
                "points": Array([Vec2(0.0, 0.0), Vec2(40.0, 0.0)]),
            },
        ),
        (
            name: "Cart",
            class: "PathFollow2D",
            parent: "Rail",
            properties: { "speed": Float(60.0), "looping": Bool(false) },
        ),
        (
            name: "Lamp",
            class: "Shape2D",
            parent: ".",
            properties: { "radius": Float(4.0) },
        ),
        (
            name: "Glow",
            class: "Tween",
            parent: "Lamp",
            properties: {
                "property": String("radius"),
                "to": Float(8.0),
                "duration": Float(0.5),
                "ease": String("SineInOut"),
                "repeat": String("PingPong"),
            },
        ),
        (
            name: "Smoke",
            class: "Particles2D",
            parent: "Lamp",
            properties: { "amount": Int(5), "rate": Float(30.0) },
        ),
    ],
)"#;

#[test]
fn a_scene_file_builds_the_motion_nodes_with_no_code() {
    let classes = builtin_classes();
    let mut tree = NodeTree::new();
    let root = PackedScene::from_ron(SCENE)
        .unwrap()
        .instantiate(&classes, &mut tree)
        .unwrap();
    tree.set_root(root);
    let mut h = Harness::new();
    tree.flush(&mut h.servers());
    for _ in 0..30 {
        tree.process(&mut h.servers(), DT);
    }
    let cart = tree.find(root, "Rail/Cart").unwrap();
    assert_eq!(
        tree.get_as::<PathFollow2D>(cart)
            .unwrap()
            .transform
            .position,
        Vec2::new(30.0, 0.0)
    );
    let glow = tree
        .get_as::<Tween>(tree.find(root, "Lamp/Glow").unwrap())
        .unwrap();
    assert_eq!(
        (glow.ease, glow.repeat),
        (Ease::SineInOut, Repeat::PingPong)
    );
    let lamp = tree
        .get_as::<Shape2D>(tree.find(root, "Lamp").unwrap())
        .unwrap();
    // Half a second in: the top of the pulse.
    assert!((lamp.radius - 8.0).abs() < 0.01, "{}", lamp.radius);
    let smoke = tree.find(root, "Lamp/Smoke").unwrap();
    assert_eq!(tree.get_as::<Particles2D>(smoke).unwrap().alive(), 5);

    let saved = PackedScene::from_tree(&tree, root, &classes, "uid://motion_nodes")
        .unwrap()
        .to_ron();
    let mut again = NodeTree::new();
    let root2 = PackedScene::from_ron(&saved)
        .unwrap()
        .instantiate(&classes, &mut again)
        .unwrap();
    let resaved = PackedScene::from_tree(&again, root2, &classes, "uid://motion_nodes")
        .unwrap()
        .to_ron();
    assert_eq!(saved, resaved);
    let rail = again
        .get_as::<Path2D>(again.find(root2, "Rail").unwrap())
        .unwrap();
    assert_eq!(rail.points, [Vec2::ZERO, Vec2::new(40.0, 0.0)]);
}
