# ADR-118: Ember owns its rigid-body physics library, forked from box2d-rust

Status: proposed 2026-12-27 (engine v0.5, round P1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

v0.5's showcase needs real rigid bodies: a felled tree that pivots on its
hinge and breaks when the notch closes, logs that pile up and fall asleep,
pieces cut off a carved sprite. Ember had only kinematic bodies,
`move_and_slide` and areas.

The physics benchmark (`worktrees/physics-bench`, 2026-12) compared
Rapier, Box2D C (through bindings) and box2d-rust 1.4.0 (a pure-Rust
port of Box2D v3.1 by Lars Brubaker, MIT) on the firewood scenes:
felling accuracy against an RK4 reference, the force read at the hinge,
a 300- and a 1000-log pile, tunnelling and determinism. All three passed
accuracy. Box2D C was fastest; box2d-rust was about 2.4x slower on the
1000-log pile but builds for the web with no C toolchain and no
`unsafe` bindings.

The user asked for a library Ember owns for the long term, not only one
that is good enough today.

## Decision

1. **Fork box2d-rust 1.4.0 into `crates/ember-physics`.** Its source is
   now Ember's: MIT licence and credits kept (`LICENSE`, `README.md`:
   Lars Brubaker for the port, Erin Catto for Box2D). No dependency, no
   build script, `f32`, builds for wasm32. It sits in the lowest layer
   (no Ember crate below it); `ember-servers` is its only user.
2. **One Ember-shaped layer on top (`ember_physics::ember`).** A
   `PhysicsWorld` with plain handles, settings structs, one event list
   and a state hash. Two rules the rest of Ember depends on:
   * `replace_shapes` swaps a body's shapes with **no jump**: position,
     velocity and spin are kept, the mass is recomputed from the new
     shapes (round C1 carves sprites with it). Too-thin or too-many-
     cornered pieces are refused and counted, never a panic.
   * **Breakable joints are Ember's own**: after each step the joint's
     force and torque are read; past `break_force` / `break_torque` the
     joint is removed and a `JointBroken` event says why. The library's
     own break hooks are not used, so the rule stays one line of Ember
     code whatever library sits below.
3. **Behind `PhysicsServer`.** `ember-servers` adds a `RigidServer`
   trait (glam types, metres) reached through `PhysicsServer::rigid()`;
   the scene never sees the library. A second backend (Box2D C, a GPU
   solver) can replace it without touching nodes or games.
4. **Metres inside, pixels outside.** The project's
   `physics.pixels_per_metre` (default 32; the firewood game uses 24)
   converts at the scene layer. Node positions and speeds stay in
   pixels, angles in degrees, mass in kg, density in kg/m², joint break
   limits in newtons and newton metres. Gravity defaults to 9.81 m/s².
5. **Deterministic fixed step.** One rigid step per physics step, four
   sub-steps by default (`physics.sub_steps`), bodies and joints in
   node order (`BTreeMap`). Same scene, same inputs: the same bits.
6. **The benchmark is the acceptance test.** Its scenes live in
   `crates/ember-physics/tests/acceptance.rs`: fall accuracy within
   0.75° of RK4, hinge force within 5% of m·g, break at the notch
   angle, the 300-log pile asleep with nothing escaped, no tunnelling,
   the same state hash twice, carving with no jump. A change to the
   library that fails one of them does not land.
   `cargo run --release -p ember-physics --example step_times` prints
   the step times to compare with the benchmark's.

## Plan

* **v0.5 — own it.** The fork builds clean under Ember's lints and
  edition, the Ember layer and nodes ship, the acceptance tests pass.
  No algorithm changes.
* **v0.6 — speed and catch-up.** Close the gap with Box2D C (2.4x on the
  1000-log pile, see below): port Box2D 3.1 → 3.3 (solver and sleeping
  fixes), the wide SIMD contact solver, cheaper profiling clocks. Drop
  what Ember does not use (double precision, the recorder) if it costs.
* **v0.7 — Ember's own features.** What games need that Box2D has no
  reason to own: wood and grain-aware breaking, carving helpers, soft
  ropes, a kinematic body that pushes rigid ones (`move_and_slide`
  today does not), debug drawing in the editor.

## Numbers (native release, Apple M2 Pro, mean / p95 / max ms per step)

| Scene | ember-physics | box2d-rust (bench) | Box2D C (bench) |
|---|---|---|---|
| Felling (one trunk on a hinge) | 0.002 / 0.004 / 0.043 | — | — |
| 300 logs, busy | 0.097 / 0.344 / 0.448 | — | — |
| 300 logs, at rest | 0.018 / 0.020 / 0.047 | — | — |
| 1000 logs, busy | 0.729 / 1.778 / 2.091 | 0.78 / 2.20 / 2.48 | 0.32 / 1.10 / 1.42 |

Every pile ended with 0 escaped and 0 awake, state hash
`cdc861b029c931a2` on every run.

## Consequences

* Ember carries ~46k lines of physics code it must maintain. In return
  no upstream can break or abandon it, and it can grow features no
  general library would take.
* Bug fixes from upstream Box2D are ported by hand (the v0.6 catch-up).
* Kinematic and static bodies, and tile maps, are mirrored into the
  rigid world only while a scene has a `RigidBody2D`: games without
  one run exactly as before.
