//! The v0.5 physics benchmark's scenes (ember-hq physics-bench, ADR-118),
//! rebuilt on `ember_physics::ember` so they run as acceptance tests and
//! as the step timer (`examples/step_times.rs`).
//!
//! Units: metres, kilograms, seconds. Y points up here, as in the bench.

#![allow(dead_code)]

use ember_physics::Vec2;
use ember_physics::ember::{
    BodyKind, BodySettings, Event, Geometry, JointKind, JointSettings, Material, PhysicsWorld,
    Piece,
};

pub const G: f32 = 9.81;
pub const DT: f32 = 1.0 / 60.0;
pub const SUB_STEPS: u32 = 4;
pub const WOOD_DENSITY: f32 = 600.0;

/// A round log seen from the side: its 2D density is `ρ · π d / 4`, so the
/// 2D body weighs what the real log weighs.
pub fn density_2d(diameter: f32) -> f32 {
    WOOD_DENSITY * std::f32::consts::PI * diameter / 4.0
}

pub fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// xorshift64*, the bench's.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        let u = (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32;
        a + (b - a) * u
    }
}

pub fn new_world() -> PhysicsWorld {
    PhysicsWorld::new(v(0.0, -G))
}

pub fn static_box(w: &mut PhysicsWorld, cx: f32, cy: f32, hx: f32, hy: f32, friction: f32) -> u64 {
    let b = w.create_body(&BodySettings {
        position: v(cx, cy),
        ..BodySettings::default()
    });
    let piece = Piece::new(Geometry::Box {
        half_size: v(hx, hy),
        center: v(0.0, 0.0),
        angle: 0.0,
    })
    .with_material(Material {
        density: 1.0,
        friction,
        restitution: 0.0,
    });
    w.add_piece_to(b, &piece);
    b
}

pub fn dynamic(w: &mut PhysicsWorld, x: f32, y: f32, angle: f32, vel: Vec2) -> u64 {
    w.create_body(&BodySettings {
        kind: BodyKind::Dynamic,
        position: v(x, y),
        angle,
        linear_velocity: vel,
        ..BodySettings::default()
    })
}

// ─── Scene A: felling ──────────────────────────────────────────────────────

pub struct Fell {
    pub length: f32,
    pub width: f32,
    pub stump_h: f32,
    pub theta0: f32,
    pub break_factor: f32,
    pub steps: usize,
}

impl Default for Fell {
    fn default() -> Self {
        Self {
            length: 15.0,
            width: 0.4,
            stump_h: 0.5,
            theta0: 2f32.to_radians(),
            break_factor: 1.3,
            steps: 900,
        }
    }
}

impl Fell {
    pub fn density(&self) -> f32 {
        density_2d(self.width)
    }
    pub fn mass(&self) -> f32 {
        self.density() * self.length * self.width
    }
}

pub struct FellResult {
    /// (t, lean) per step while the hinge holds.
    pub trace: Vec<(f32, f32)>,
    /// (lean, hinge force / m g) per step while the hinge holds.
    pub force_trace: Vec<(f32, f32)>,
    pub break_angle_deg: Option<f32>,
    pub break_time: Option<f32>,
    pub final_lean_deg: f32,
    pub step_ms: Vec<f64>,
}

/// A 15 m trunk on a hinge, leaning 2°, that breaks (Ember-side) when the
/// hinge force passes `break_factor · m g`.
pub fn felling(cfg: &Fell, now_ms: fn() -> f64) -> FellResult {
    let mut w = new_world();
    static_box(&mut w, 0.0, -0.5, 30.0, 0.5, 0.6);
    let stump = static_box(
        &mut w,
        0.0,
        cfg.stump_h / 2.0,
        cfg.width / 2.0,
        cfg.stump_h / 2.0,
        0.6,
    );
    let r = cfg.length / 2.0;
    let th = cfg.theta0;
    let trunk = dynamic(
        &mut w,
        r * th.sin(),
        cfg.stump_h + r * th.cos(),
        -th,
        v(0.0, 0.0),
    );
    w.add_piece_to(
        trunk,
        &Piece::new(Geometry::Box {
            half_size: v(cfg.width / 2.0, cfg.length / 2.0),
            center: v(0.0, 0.0),
            angle: 0.0,
        })
        .with_material(Material {
            density: cfg.density(),
            friction: 0.6,
            restitution: 0.1,
        }),
    );
    let mg = cfg.mass() * G;
    let mut joint = w.create_joint(&JointSettings {
        break_force: cfg.break_factor * mg,
        ..JointSettings::new(
            stump,
            trunk,
            v(0.0, cfg.stump_h),
            JointKind::Revolute {
                limits: None,
                motor: None,
            },
        )
    });
    let mut out = FellResult {
        trace: vec![(0.0, th)],
        force_trace: Vec::new(),
        break_angle_deg: None,
        break_time: None,
        final_lean_deg: 0.0,
        step_ms: Vec::new(),
    };
    for step in 1..=cfg.steps {
        let t0 = now_ms();
        w.step(DT, SUB_STEPS);
        out.step_ms.push(now_ms() - t0);
        let t = step as f32 * DT;
        let lean = -w.state(trunk).unwrap().angle;
        if let Some(j) = joint {
            let force = w.joint_force(j);
            let broke = w
                .drain_events()
                .iter()
                .any(|e| matches!(e, Event::JointBroken { joint, .. } if *joint == j));
            if broke {
                out.break_angle_deg = Some(lean.to_degrees());
                out.break_time = Some(t);
                joint = None;
            } else {
                out.trace.push((t, lean));
                out.force_trace.push((lean, force / mg));
            }
        }
    }
    out.final_lean_deg = (-w.state(trunk).unwrap().angle).to_degrees();
    out
}

/// The exact fall of a thick rod on a pin: `(t, lean, |reaction| / m g)`
/// every `dt_out`, RK4 in f64 (the bench's reference).
pub fn reference(cfg: &Fell, dt_out: f64, t_end: f64) -> Vec<(f64, f64, f64)> {
    let l = cfg.length as f64;
    let wd = cfg.width as f64;
    let g = G as f64;
    let r = l / 2.0;
    let k = g * r / (l * l / 3.0 + wd * wd / 12.0);
    let sub = 200;
    let h = dt_out / sub as f64;
    let (mut th, mut om) = (cfg.theta0 as f64, 0.0f64);
    let mut t = 0.0;
    let mut out = Vec::new();
    let force = |th: f64, om: f64| {
        let al = k * th.sin();
        let (rx, ry) = (th.sin(), th.cos());
        let (tx, ty) = (th.cos(), -th.sin());
        let ax = r * (al * tx - om * om * rx);
        let ay = r * (al * ty - om * om * ry) + g;
        (ax * ax + ay * ay).sqrt() / g
    };
    while t <= t_end + 1e-9 {
        out.push((t, th, force(th, om)));
        for _ in 0..sub {
            let f = |th: f64, om: f64| (om, k * th.sin());
            let (k1a, k1b) = f(th, om);
            let (k2a, k2b) = f(th + 0.5 * h * k1a, om + 0.5 * h * k1b);
            let (k3a, k3b) = f(th + 0.5 * h * k2a, om + 0.5 * h * k2b);
            let (k4a, k4b) = f(th + h * k3a, om + h * k3b);
            th += h / 6.0 * (k1a + 2.0 * k2a + 2.0 * k3a + k4a);
            om += h / 6.0 * (k1b + 2.0 * k2b + 2.0 * k3b + k4b);
        }
        t += dt_out;
    }
    out
}

// ─── Scene B: log pile ─────────────────────────────────────────────────────

pub const SHED_HALF_W: f32 = 1.9;
pub const SHED_WALL_H: f32 = 14.0;

/// One 33 cm log piece, 10–15 cm thick, chamfered: 8 corners.
pub fn log_polygon(rng: &mut Rng) -> (Vec<Vec2>, f32) {
    let hl = 0.33 / 2.0;
    let t = rng.range(0.10, 0.15);
    let ht = t / 2.0;
    let c = rng.range(0.015, 0.03);
    let mut j = || rng.range(-0.004, 0.004);
    let pts = vec![
        v(-hl + c, -ht + j()),
        v(hl - c, -ht + j()),
        v(hl, -ht + c),
        v(hl, ht - c),
        v(hl - c, ht + j()),
        v(-hl + c, ht + j()),
        v(-hl, ht - c),
        v(-hl, -ht + c),
    ];
    (pts, t)
}

pub struct PileResult {
    pub escaped: usize,
    pub awake_at_end: usize,
    pub jitter_max_mm: f32,
    pub hash: u64,
    /// Step times of the first 600 steps (busy) and the last 300 (rest).
    pub busy_ms: Vec<f64>,
    pub rest_ms: Vec<f64>,
}

/// `count` logs dropped into a 3.8 m woodshed, `steps` steps.
pub fn pile(count: usize, steps: usize, sleep: bool, now_ms: fn() -> f64) -> PileResult {
    let mut w = new_world();
    let mut rng = Rng::new(7);
    static_box(&mut w, 0.0, -0.1, SHED_HALF_W + 0.2, 0.1, 0.6);
    for side in [-1.0, 1.0] {
        static_box(
            &mut w,
            side * (SHED_HALF_W + 0.1),
            SHED_WALL_H / 2.0,
            0.1,
            SHED_WALL_H / 2.0,
            0.6,
        );
    }
    let mut logs = Vec::with_capacity(count);
    for i in 0..count {
        let (pts, thick) = log_polygon(&mut rng);
        let col = i % 10;
        let row = i / 10;
        let x = -1.71 + col as f32 * 0.38 + rng.range(-0.01, 0.01);
        let y = 1.0 + row as f32 * 0.32;
        let a = rng.range(-0.3, 0.3);
        let b = w.create_body(&BodySettings {
            kind: BodyKind::Dynamic,
            position: v(x, y),
            angle: a,
            linear_velocity: v(0.0, -2.0),
            can_sleep: sleep,
            ..BodySettings::default()
        });
        let ok = w.add_piece_to(
            b,
            &Piece::new(Geometry::Polygon {
                points: pts,
                radius: 0.0,
            })
            .with_material(Material {
                density: density_2d(thick),
                friction: 0.6,
                restitution: 0.05,
            }),
        );
        assert!(ok, "log {i} refused");
        logs.push(b);
    }
    let mut times = Vec::with_capacity(steps);
    let mut snap = Vec::new();
    let mut drift = vec![0.0f32; count];
    for step in 0..steps {
        let t0 = now_ms();
        w.step(DT, SUB_STEPS);
        times.push(now_ms() - t0);
        w.drain_events();
        if step + 121 == steps {
            snap = logs.iter().map(|b| w.state(*b).unwrap().position).collect();
        }
        if step + 120 >= steps && !snap.is_empty() {
            for (k, b) in logs.iter().enumerate() {
                let p = w.state(*b).unwrap().position;
                let d = ((p.x - snap[k].x).powi(2) + (p.y - snap[k].y).powi(2)).sqrt();
                drift[k] = drift[k].max(d);
            }
        }
    }
    let mut escaped = 0;
    let mut awake = 0;
    for b in &logs {
        let s = w.state(*b).unwrap();
        if s.position.y < 0.0 || s.position.x.abs() > SHED_HALF_W + 0.05 {
            escaped += 1;
        }
        if s.awake {
            awake += 1;
        }
    }
    PileResult {
        escaped,
        awake_at_end: awake,
        jitter_max_mm: drift.iter().copied().fold(0.0, f32::max) * 1000.0,
        hash: w.state_hash(),
        busy_ms: times[..600.min(times.len())].to_vec(),
        rest_ms: times[times.len().saturating_sub(300)..].to_vec(),
    }
}

// ─── Scene B2: fast drop ───────────────────────────────────────────────────

/// 20 thin sticks (33 × 2 cm) shot at 60 m/s onto a 2 cm floor; how many
/// end up under it.
pub fn fast_drop() -> usize {
    let mut w = new_world();
    static_box(&mut w, 0.0, -0.01, 10.0, 0.01, 0.6);
    let mut sticks = Vec::new();
    for i in 0..20 {
        let b = dynamic(
            &mut w,
            -5.0 + i as f32 * 0.5,
            2.0 + (i % 3) as f32 * 0.37,
            0.0,
            v(0.0, -60.0),
        );
        w.add_piece_to(
            b,
            &Piece::new(Geometry::Box {
                half_size: v(0.165, 0.01),
                center: v(0.0, 0.0),
                angle: 0.0,
            })
            .with_material(Material {
                density: density_2d(0.02),
                ..Material::default()
            }),
        );
        sticks.push(b);
    }
    for _ in 0..60 {
        w.step(DT, SUB_STEPS);
    }
    sticks
        .iter()
        .filter(|b| w.state(**b).unwrap().position.y < -0.01)
        .count()
}

/// A trunk made of `rows × cols` square pieces (body-local), minus the
/// ones `cut` says are chopped out: what carving hands to
/// `replace_shapes`.
pub fn trunk_pieces(
    rows: usize,
    cols: usize,
    cell: f32,
    cut: impl Fn(usize, usize) -> bool,
) -> Vec<Piece> {
    let mut out = Vec::new();
    let w = cols as f32 * cell;
    let h = rows as f32 * cell;
    for r in 0..rows {
        for c in 0..cols {
            if cut(r, c) {
                continue;
            }
            out.push(
                Piece::new(Geometry::Box {
                    half_size: v(cell / 2.0, cell / 2.0),
                    center: v(
                        -w / 2.0 + (c as f32 + 0.5) * cell,
                        -h / 2.0 + (r as f32 + 0.5) * cell,
                    ),
                    angle: 0.0,
                })
                .with_material(Material {
                    density: density_2d(0.4),
                    ..Material::default()
                }),
            );
        }
    }
    out
}
