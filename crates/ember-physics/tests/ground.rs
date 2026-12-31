//! Solid ground made of many pieces feels as one unbroken surface (ADR-153).

use ember_physics::ember::*;
use ember_physics::math_functions::Vec2;
use ember_physics::recording::*;
use ember_physics::types::default_chain_def;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

/// Pixels to metres.
const K: f32 = 1.0 / 24.0;

/// The heights of a staircase that rises a pixel every `run`, smoothed.
fn stairs(run: i32, n: i32) -> Vec<Vec2> {
    let top = |x: i32| -(x.div_euclid(run)) as f32;
    let mean = |x: i32| (x - 3..=x + 3).map(top).sum::<f32>() / 7.0;
    (0..n)
        .map(|x| v(x as f32 * K, (mean(x - 1) + mean(x)) / 2.0 * K))
        .collect()
}

fn world() -> PhysicsWorld {
    PhysicsWorld::new(v(0.0, 9.81))
}

fn chain(points: &[Vec2]) -> PhysicsWorld {
    let mut w = world();
    let mut def = default_chain_def();
    def.points = points.to_vec();
    let body =
        ember_physics::body::create_body(w.raw_mut(), &ember_physics::types::default_body_def());
    ember_physics::shape::create_chain(w.raw_mut(), body, &def);
    w
}

fn pieces(points: &[Vec2], joined: bool) -> PhysicsWorld {
    let mut w = world();
    let settings = BodySettings {
        kind: BodyKind::Static,
        ..BodySettings::default()
    };
    let body = w.create_body(&settings);
    let n = points.len();
    for i in 1..n - 2 {
        let (a, b) = (points[i], points[i + 1]);
        let piece = Piece::new(Geometry::Polygon {
            points: vec![a, b, v(b.x, b.y + 1.0), v(a.x, a.y + 1.0)],
            radius: 0.0,
        });
        let edge = GroundEdge {
            ends: [a, b],
            past: [Some(points[i - 1]), Some(points[i + 2])],
            under: [v(a.x, a.y + 1.0), v(b.x, b.y + 1.0)],
        };
        assert!(if joined {
            w.add_ground_to(body, &piece, edge)
        } else {
            w.add_piece_to(body, &piece)
        });
    }
    w
}

fn slide(
    w: &mut PhysicsWorld,
    size: Vec2,
    speed: f32,
    friction: f32,
    y: f32,
) -> Vec<(f32, f32, f32)> {
    let body = w.create_body(&BodySettings {
        kind: BodyKind::Dynamic,
        position: v(40.0 * K, y * K - size.y / 2.0 * K),
        ..BodySettings::default()
    });
    let mut piece = Piece::new(Geometry::Box {
        half_size: v(size.x / 2.0 * K, size.y / 2.0 * K),
        center: v(0.0, 0.0),
        angle: 0.0,
    });
    piece.material = Material {
        density: 600.0,
        friction,
        restitution: 0.0,
    };
    w.add_piece_to(body, &piece);
    let mut out = Vec::new();
    for n in 0..240 {
        if n >= 20 && n % 30 == 20 {
            w.set_velocity(body, v(speed * K, 0.0), 0.0);
        }
        w.step(1.0 / 60.0, 4);
        let s = w.state(body).unwrap();
        out.push((s.position.x / K, s.position.y / K, s.angle.to_degrees()));
    }
    out
}

/// How far it came, how high over the line, and the most it leaned.
fn ends(mut w: PhysicsWorld, line: &[Vec2], size: Vec2, speed: f32, friction: f32) -> [f32; 3] {
    let y = line[20..60]
        .iter()
        .map(|p| p.y / K)
        .fold(f32::MAX, f32::min);
    let path = slide(&mut w, size, speed, friction, y);
    let over = |p: &(f32, f32, f32)| line[p.0 as usize].y / K - p.1 - size.y / 2.0;
    [
        path.last().unwrap().0,
        path.iter().map(over).fold(0.0, f32::max),
        path.iter().map(|p| p.2.abs()).fold(0.0, f32::max),
    ]
}

#[test]
fn pieces_that_know_their_neighbours_are_as_one_chain() {
    // Flat, and up stairs that are smoothed.
    for (run, far, off, lean) in [(1000, 0.2, 0.05, 0.1), (16, 2.0, 0.3, 1.5)] {
        let line = stairs(run, 1200);
        for (size, speed, friction) in [
            (v(24.0, 8.0), 150.0, 0.05),
            (v(56.0, 10.0), 72.0, 0.3),
            (v(10.0, 10.0), 72.0, 0.05),
        ] {
            let a = ends(chain(&line), &line, size, speed, friction);
            let b = ends(pieces(&line, true), &line, size, speed, friction);
            assert!(
                (a[0] - b[0]).abs() < far
                    && (a[1] - b[1]).abs() < off
                    && (a[2] - b[2]).abs() < lean,
                "{run}, {size:?} at {speed}: {b:?}, a chain {a:?}"
            );
            // What this is for.
            let old = ends(pieces(&line, false), &line, size, speed, friction);
            assert!(old[0] < b[0] - 20.0, "{old:?}");
        }
    }
}

#[test]
fn an_open_side_is_a_wall() {
    let line: Vec<Vec2> = (0..200).map(|x| v(x as f32 * K, 0.0)).collect();
    let mut w = pieces(&line, true);
    let settings = BodySettings {
        kind: BodyKind::Static,
        ..BodySettings::default()
    };
    let wall = w.create_body(&settings);
    let ends = [v(120.0 * K, -1.0), v(200.0 * K, -1.0)];
    let piece = Piece::new(Geometry::Polygon {
        points: vec![ends[0], ends[1], v(ends[1].x, 1.0), v(ends[0].x, 1.0)],
        radius: 0.0,
    });
    let edge = GroundEdge {
        ends,
        past: [None, Some(v(201.0 * K, -1.0))],
        under: [v(ends[0].x, 1.0), v(ends[1].x, 1.0)],
    };
    assert!(w.add_ground_to(wall, &piece, edge));
    let path = slide(&mut w, v(24.0, 8.0), 150.0, 0.05, 0.0);
    let right = path.iter().map(|p| p.0 + 12.0).fold(0.0, f32::max);
    assert!((118.0..120.5).contains(&right), "{right}");
}

#[test]
fn a_picture_of_the_world_keeps_its_ground() {
    let line = stairs(16, 400);
    let mut w = pieces(&line, true);
    let _ = slide(&mut w, v(10.0, 10.0), 20.0, 0.05, -1.0);
    let image = world_snapshot(w.raw());
    let mut other = create_world_from_snapshot(&image).unwrap();
    assert_eq!(world_snapshot(&other), image);
    for _ in 0..60 {
        ember_physics::world::world_step(w.raw_mut(), 1.0 / 60.0, 4);
        ember_physics::world::world_step(&mut other, 1.0 / 60.0, 4);
    }
    assert_eq!(
        hash_world_state_deep(w.raw()),
        hash_world_state_deep(&other)
    );
}

/// A roof of many pieces, 40 pixels thick, that a box is pushed up against.
#[test]
fn what_leans_on_a_roof_does_not_go_through_it() {
    for turn in [0.0f32, 0.05, 0.3] {
        let mut w = world();
        let settings = BodySettings {
            kind: BodyKind::Static,
            ..BodySettings::default()
        };
        let roof = w.create_body(&settings);
        for x in 0..80 {
            let (a, b) = (v(x as f32 * K, 0.0), v((x + 1) as f32 * K, 0.0));
            let low = 40.0 * K;
            let piece = Piece::new(Geometry::Polygon {
                points: vec![a, b, v(b.x, low), v(a.x, low)],
                radius: 0.0,
            });
            let edge = GroundEdge {
                ends: [a, b],
                past: [Some(v(a.x - K, 0.0)), Some(v(b.x + K, 0.0))],
                under: [v(a.x, low), v(b.x, low)],
            };
            assert!(w.add_ground_to(roof, &piece, edge));
        }
        let body = w.create_body(&BodySettings {
            kind: BodyKind::Dynamic,
            position: v(40.0 * K, 52.0 * K),
            angle: turn,
            ..BodySettings::default()
        });
        let half_size = v(12.0 * K, 6.0 * K);
        w.add_piece_to(
            body,
            &Piece::new(Geometry::Box {
                half_size,
                center: v(0.0, 0.0),
                angle: 0.0,
            }),
        );
        for n in 0..120 {
            w.set_velocity(body, v(0.0, -60.0 * K), 0.0);
            w.step(1.0 / 60.0, 4);
            let y = w.state(body).unwrap().position.y / K;
            assert!(y > 45.0, "{turn}, step {n}: at {y}, under a roof at 40");
        }
    }
}

/// Ground comes and goes in pieces, and a body made later takes the place of
/// one that went. It is a trunk, not that piece of ground: taken for one, it
/// went first in its contacts, by the sides of a top far away, and fell
/// through what it lay on.
#[test]
fn a_body_in_the_place_of_old_ground_still_lands() {
    let mut w = world();
    let piece = |half: Vec2, center: Vec2| {
        Piece::new(Geometry::Box {
            half_size: half,
            center,
            angle: 0.0,
        })
    };
    let still = BodySettings {
        kind: BodyKind::Static,
        ..BodySettings::default()
    };
    let floor = w.create_body(&still);
    assert!(w.add_piece_to(floor, &piece(v(20.0, 0.25), v(0.0, 0.25))));

    // Ground far below, that goes again.
    let old = w.create_body(&still);
    for i in 0..6 {
        let (a, b) = (v(i as f32 * K, 40.0), v((i + 1) as f32 * K, 40.0));
        let under = [v(a.x, 41.0), v(b.x, 41.0)];
        let ground = Piece::new(Geometry::Polygon {
            points: vec![a, b, under[1], under[0]],
            radius: 0.0,
        });
        let edge = GroundEdge {
            ends: [a, b],
            past: [Some(v(a.x - K, 40.0)), Some(v(b.x + K, 40.0))],
            under,
        };
        assert!(w.add_ground_to(old, &ground, edge));
    }
    w.destroy_body(old);

    let trunks: Vec<u64> = (0..6)
        .map(|i| {
            let body = w.create_body(&BodySettings {
                kind: BodyKind::Dynamic,
                position: v(i as f32 * 3.0 - 9.0, -0.5),
                angle: std::f32::consts::FRAC_PI_2, // it lies on its side
                ..BodySettings::default()
            });
            assert!(w.add_piece_to(body, &piece(v(0.1, 0.4), v(0.0, 0.0))));
            body
        })
        .collect();
    for _ in 0..120 {
        w.step(1.0 / 60.0, 4);
    }
    let at: Vec<f32> = trunks
        .iter()
        .map(|&t| w.state(t).unwrap().position.y)
        .collect();
    assert!(
        at.iter().all(|y| (y + 0.1).abs() < 0.02),
        "fell through the floor: {at:?}"
    );
}
