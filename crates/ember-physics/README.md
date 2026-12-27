# ember-physics

Ember's own 2D rigid-body physics library (ADR-118).

It moves bodies that fall, roll, stack and swing on joints: dynamic,
static and kinematic bodies; boxes, circles, capsules and convex polygons
(up to 8 corners); revolute, weld and other joints; sleeping; continuous
collision for fast bodies; contact events. It works in metres and seconds,
in `f32`, and gives the same result on every machine and on the web.

Ember's scene layer never calls it directly. `ember-servers` wraps it
behind the physics server (`RigidServer`), which turns Ember's pixels into
metres and back.

## Where it comes from

This crate is a fork of [box2d-rust](https://github.com/larsbrubaker/box2d-rust)
1.4.0 by Lars Brubaker, a pure Rust port of
[Box2D](https://github.com/erincatto/box2d) v3.1 by Erin Catto. Thank you
both: Box2D's design, solver and tests are all Erin Catto's work, and the
careful line-for-line port is Lars Brubaker's.

Both are under the MIT licence. The original licence text is kept in
[`LICENSE`](LICENSE) and applies to this crate. The `// SPDX` lines and
"Port of box2d-cpp-reference/..." notes at the top of each file are kept
as they were.

What Ember changed in the fork (see ADR-118 for the plan):

- The crate is renamed `ember_physics` and builds with Ember's edition,
  `cargo fmt` and `clippy -D warnings`.
- The `web-time` dependency is gone: on the web the profiling clock reads
  zero (simulation is not affected). The crate depends on nothing.
- `ember` module: a small Ember-side layer (compound shapes, shape swaps
  that keep the body still, breakable joints checked after each step).
- `tests/`: Ember's acceptance tests (felling hinge, log pile, carving
  swaps, determinism), ported from the v0.5 physics benchmark.
- `benches/` style step timer: `cargo run --release -p ember-physics --example step_times`.

## Plan

- v0.5: own it. Ember's physics runs on this crate.
- v0.6: Box2D C speed (the bench shows 2.4x slower natively, 5x on the
  web), bring Box2D 3.1 forward to 3.3, SIMD contact rows, less resting
  jitter, the softer hull check for thin pieces.
- v0.7: features for Ember's games (wood that splits along the grain,
  fracture).
