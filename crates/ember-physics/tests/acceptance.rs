//! Acceptance tests (ADR-118): the v0.5 physics benchmark's scenes, with
//! the numbers box2d-rust 1.4 reached there as the bar. A change to the
//! library that makes one of these worse is a regression.

mod common;

use common::*;
use ember_physics::ember::{
    BodyKind, BodySettings, Event, Geometry, JointKind, JointSettings, Material, Motor, Piece,
};

fn no_clock() -> f64 {
    0.0
}

#[test]
fn a_felled_trunk_follows_the_exact_fall_and_breaks_at_85_degrees() {
    let cfg = Fell::default();
    let r = felling(&cfg, no_clock);
    let reference = reference(&cfg, DT as f64, 8.0);
    // Lean error against the exact fall, while the hinge holds (bench:
    // 0.49° for box2d-rust).
    let mut worst: f64 = 0.0;
    for &(t, lean) in &r.trace {
        let i = ((t as f64) / DT as f64).round() as usize;
        let exact = reference[i.min(reference.len() - 1)].1;
        worst = worst.max((lean as f64 - exact).abs().to_degrees());
    }
    assert!(worst < 0.75, "lean error {worst:.3}°");
    // Hinge force readout against the exact reaction, up to 80°.
    let mut force_err: f64 = 0.0;
    for &(lean, f) in &r.force_trace {
        if (lean as f64).to_degrees() > 80.0 {
            continue;
        }
        if let Some(w) = reference.windows(2).find(|w| w[1].1 >= lean as f64) {
            force_err = force_err.max((w[0].2 - f as f64).abs());
        }
    }
    assert!(force_err < 0.05, "force readout error {force_err:.4} mg");
    // The formula breaks it at 85.0°; Ember's own check gets there.
    let angle = r.break_angle_deg.expect("the hinge breaks");
    assert!((84.0..87.0).contains(&angle), "broke at {angle:.2}°");
    // Then the trunk lies on the ground.
    assert!(
        (85.0..95.0).contains(&r.final_lean_deg),
        "{}",
        r.final_lean_deg
    );
}

#[test]
fn the_joint_never_breaks_on_the_first_step() {
    // box2d-rust's own break event fires at step 1 (2°); Ember's check
    // reads the settled reaction instead.
    let cfg = Fell {
        steps: 30,
        ..Fell::default()
    };
    let r = felling(&cfg, no_clock);
    assert_eq!(r.break_angle_deg, None);
}

#[test]
fn a_pile_of_300_logs_sleeps_and_keeps_every_log_in_the_shed() {
    let r = pile(300, 1200, true, no_clock);
    assert_eq!(r.escaped, 0);
    assert_eq!(r.awake_at_end, 0, "the pile went to sleep");
}

#[test]
fn a_pile_with_sleep_off_stays_inside_and_jitters_little() {
    let r = pile(100, 900, false, no_clock);
    assert_eq!(r.escaped, 0);
    // Bench: 0.74 mm max for box2d-rust (Box2D C: 0.03). v0.6 brings it down.
    assert!(r.jitter_max_mm < 5.0, "jitter {} mm", r.jitter_max_mm);
}

#[test]
fn fast_thin_sticks_do_not_tunnel_through_a_thin_floor() {
    assert_eq!(fast_drop(), 0);
}

#[test]
fn the_same_inputs_give_the_same_world_twice() {
    let a = pile(150, 400, true, no_clock);
    let b = pile(150, 400, true, no_clock);
    assert_eq!(a.hash, b.hash);
}

#[test]
fn replace_shapes_while_carving_never_makes_the_body_jump() {
    let mut w = new_world();
    static_box(&mut w, 0.0, -0.5, 10.0, 0.5, 0.6);
    // A 0.4 × 2 m trunk of 5 cm cells, resting on the ground.
    let (rows, cols, cell) = (40, 8, 0.05);
    let trunk = dynamic(&mut w, 0.0, 1.0, 0.0, v(0.0, 0.0));
    assert_eq!(
        w.replace_shapes(trunk, &trunk_pieces(rows, cols, cell, |_, _| false)),
        0
    );
    for _ in 0..120 {
        w.step(DT, SUB_STEPS);
    }
    let rest = w.state(trunk).unwrap().position;
    let full_mass = w.mass(trunk);
    let mut top_speed: f32 = 0.0;
    // Chop a notch in from the right, one cell column a time, at rows
    // 10..14 (a face cut), then a back cut from the left.
    for chop in 0..6 {
        let pieces = trunk_pieces(rows, cols, cell, |r, c| {
            (10..14).contains(&r) && c >= cols - 1 - chop.min(3)
                || chop > 3 && r == 12 && c < chop - 3
        });
        assert_eq!(w.replace_shapes(trunk, &pieces), 0);
        for _ in 0..6 {
            w.step(DT, SUB_STEPS);
            let s = w.state(trunk).unwrap();
            top_speed = top_speed.max(
                (s.linear_velocity.x.powi(2) + s.linear_velocity.y.powi(2)).sqrt()
                    + s.angular_velocity.abs(),
            );
        }
    }
    // Bench: 0.01 m/s in every library.
    assert!(top_speed < 0.05, "moved at {top_speed} m/s while carving");
    let now = w.state(trunk).unwrap().position;
    assert!((now.x - rest.x).abs() < 0.01 && (now.y - rest.y).abs() < 0.01);
    assert!(
        w.mass(trunk) < full_mass,
        "the mass went down with the wood"
    );
}

/// Ground of 1 × 1 m boxes from x = -4 to 4, its top at 0; the one at 3 is
/// `low` metres lower, and the ones in `without` are gone.
fn blocks(low: f32, without: &[i32]) -> Vec<Piece> {
    (-4..=4)
        .filter(|x| !without.contains(x))
        .map(|x| {
            Piece::new(Geometry::Box {
                half_size: v(0.5, 0.5),
                center: v(x as f32, -0.5 - if x == 3 { low } else { 0.0 }),
                angle: 0.0,
            })
        })
        .collect()
}

#[test]
fn ground_that_changes_beside_a_body_lets_it_sleep() {
    let mut w = new_world();
    let ground = w.create_body(&BodySettings::default());
    assert_eq!(w.replace_shapes(ground, &blocks(0.0, &[])), 0);
    // A plank over the three middle blocks.
    let plank = dynamic(&mut w, 0.0, 0.11, 0.0, v(0.0, 0.0));
    let form = Geometry::Box {
        half_size: v(1.4, 0.1),
        center: v(0.0, 0.0),
        angle: 0.0,
    };
    assert!(w.add_piece_to(plank, &Piece::new(form)));
    for i in 0..180 {
        let low = if i % 2 == 0 { 0.0 } else { 0.05 };
        assert_eq!(w.replace_shapes(ground, &blocks(low, &[])), 0);
        w.step(DT, SUB_STEPS);
    }
    assert!(!w.state(plank).unwrap().awake, "it lies still, and sleeps");
    // What it lies on goes: it falls.
    assert_eq!(
        w.replace_shapes(ground, &blocks(0.0, &[-2, -1, 0, 1, 2])),
        0
    );
    for _ in 0..60 {
        w.step(DT, SUB_STEPS);
    }
    assert!(w.state(plank).unwrap().position.y < -1.0);
}

#[test]
fn replace_shapes_counts_refused_pieces_and_keeps_the_rest() {
    let mut w = new_world();
    let b = dynamic(&mut w, 0.0, 0.0, 0.0, v(0.0, 0.0));
    let good = Piece::new(Geometry::Box {
        half_size: v(0.5, 0.5),
        center: v(0.0, 0.0),
        angle: 0.0,
    });
    let sliver = Piece::new(Geometry::Polygon {
        points: vec![v(0.0, 0.0), v(1.0, 0.0), v(0.5, 0.0001)],
        radius: 0.0,
    });
    let nine = Piece::new(Geometry::Polygon {
        points: (0..9)
            .map(|i| {
                let a = i as f32 / 9.0 * std::f32::consts::TAU;
                v(a.cos(), a.sin())
            })
            .collect(),
        radius: 0.0,
    });
    assert_eq!(w.replace_shapes(b, &[good.clone(), sliver, nine]), 2);
    assert!((w.mass(b) - 1.0).abs() < 1e-4, "{}", w.mass(b));
}

#[test]
fn a_compound_body_balances_on_its_pieces_centre() {
    let mut w = new_world();
    let b = dynamic(&mut w, 0.0, 0.0, 0.0, v(0.0, 0.0));
    let square = |x: f32| {
        Piece::new(Geometry::Box {
            half_size: v(0.5, 0.5),
            center: v(x, 0.0),
            angle: 0.0,
        })
    };
    w.replace_shapes(
        b,
        &[
            square(0.0),
            square(2.0),
            Piece::new(Geometry::Circle {
                center: v(0.0, 2.0),
                radius: 0.3,
            }),
            Piece::new(Geometry::Capsule {
                a: v(-1.0, -1.0),
                b: v(1.0, -1.0),
                radius: 0.1,
            }),
        ],
    );
    let c = w.center_of_mass(b).unwrap();
    assert!(c.x > 0.5 && c.x < 1.0, "{c:?}");
    w.set_mass(b, 10.0);
    assert!((w.mass(b) - 10.0).abs() < 1e-3);
}

#[test]
fn a_hinge_with_limits_and_a_motor_turns_and_stops_at_its_limit() {
    let mut w = new_world();
    w.set_gravity(v(0.0, 0.0));
    let ground = static_box(&mut w, 0.0, -5.0, 1.0, 0.1, 0.6);
    let arm = dynamic(&mut w, 1.0, 0.0, 0.0, v(0.0, 0.0));
    w.add_piece_to(
        arm,
        &Piece::new(Geometry::Box {
            half_size: v(1.0, 0.1),
            center: v(0.0, 0.0),
            angle: 0.0,
        }),
    );
    let j = w
        .create_joint(&JointSettings::new(
            ground,
            arm,
            v(0.0, 0.0),
            JointKind::Revolute {
                limits: Some((0.0, 1.0)),
                motor: Some(Motor {
                    speed: 2.0,
                    max_torque: 100.0,
                }),
            },
        ))
        .unwrap();
    for _ in 0..120 {
        w.step(DT, SUB_STEPS);
    }
    let angle = w.joint_angle(j);
    assert!((angle - 1.0).abs() < 0.02, "{angle}");
    // The limit holds the motor back: the arm stays still.
    assert!(w.state(arm).unwrap().angular_velocity.abs() < 0.01);
}

#[test]
fn a_weld_breaks_by_torque_and_says_so_once() {
    let mut w = new_world();
    let wall = static_box(&mut w, 0.0, 0.0, 0.1, 1.0, 0.6);
    let beam = dynamic(&mut w, 1.1, 0.0, 0.0, v(0.0, 0.0));
    w.add_piece_to(
        beam,
        &Piece::new(Geometry::Box {
            half_size: v(1.0, 0.05),
            center: v(0.0, 0.0),
            angle: 0.0,
        })
        .with_material(Material {
            density: 100.0,
            ..Material::default()
        }),
    );
    // Beam mass 10 kg, its weight acts 1 m out: about 98 N·m.
    let joint = w
        .create_joint(&JointSettings {
            break_torque: 50.0,
            ..JointSettings::new(
                wall,
                beam,
                v(0.1, 0.0),
                JointKind::Weld {
                    stiffness: 0.0,
                    damping: 0.0,
                },
            )
        })
        .unwrap();
    let mut broken = Vec::new();
    for _ in 0..30 {
        w.step(DT, SUB_STEPS);
        for e in w.drain_events() {
            if let Event::JointBroken {
                joint: j, torque, ..
            } = e
            {
                broken.push((j, torque));
            }
        }
    }
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].0, joint);
    assert!(broken[0].1 > 50.0);
    assert!(!w.has_joint(joint));
}

#[test]
fn contacts_begin_and_end_once_per_pair_even_across_a_shape_swap() {
    let mut w = new_world();
    let floor = static_box(&mut w, 0.0, -0.5, 5.0, 0.5, 0.6);
    let b = dynamic(&mut w, 0.0, 0.6, 0.0, v(0.0, 0.0));
    let square = Piece::new(Geometry::Box {
        half_size: v(0.5, 0.5),
        center: v(0.0, 0.0),
        angle: 0.0,
    });
    w.add_piece_to(b, &square);
    let mut began = 0;
    let mut ended = 0;
    let mut count = |events: Vec<Event>| {
        for e in events {
            match e {
                Event::ContactBegan { a, b: other } => {
                    assert_eq!((a.min(other), a.max(other)), (a, other));
                    began += 1;
                }
                Event::ContactEnded { .. } => ended += 1,
                _ => {}
            }
        }
    };
    for _ in 0..60 {
        w.step(DT, SUB_STEPS);
        count(w.drain_events());
    }
    assert_eq!(w.touching(b), vec![floor]);
    w.replace_shapes(b, std::slice::from_ref(&square));
    for _ in 0..10 {
        w.step(DT, SUB_STEPS);
        count(w.drain_events());
    }
    w.destroy_body(b);
    count(w.drain_events());
    assert_eq!((began, ended), (1, 1));
}

#[test]
fn a_kinematic_body_pushes_a_dynamic_one() {
    let mut w = new_world();
    w.set_gravity(v(0.0, 0.0));
    let pusher = w.create_body(&BodySettings {
        kind: BodyKind::Kinematic,
        position: v(-2.0, 0.0),
        ..BodySettings::default()
    });
    let square = Piece::new(Geometry::Box {
        half_size: v(0.5, 0.5),
        center: v(0.0, 0.0),
        angle: 0.0,
    });
    w.add_piece_to(pusher, &square);
    let crate_ = dynamic(&mut w, 0.0, 0.0, 0.0, v(0.0, 0.0));
    w.add_piece_to(crate_, &square);
    for i in 1..=60 {
        w.move_kinematic(pusher, v(-2.0 + i as f32 * 0.05, 0.0), 0.0, DT);
        w.step(DT, SUB_STEPS);
    }
    assert!(w.state(crate_).unwrap().position.x > 0.5);
}

#[test]
fn stale_handles_are_ignored() {
    let mut w = new_world();
    let b = dynamic(&mut w, 0.0, 0.0, 0.0, v(0.0, 0.0));
    w.destroy_body(b);
    assert!(!w.has_body(b));
    assert_eq!(w.state(b), None);
    w.apply_impulse(b, v(1.0, 0.0), None);
    assert_eq!(w.replace_shapes(b, &[]), 0);
    let again = dynamic(&mut w, 0.0, 0.0, 0.0, v(0.0, 0.0));
    assert_ne!(again, b, "a reused slot gets a new handle");
}
