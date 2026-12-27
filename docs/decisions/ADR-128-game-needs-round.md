# ADR-128: What the demo game needed (round E1)

Status: proposed 2026-12-27 (engine v0.5, round E1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

Building the v0.5 demo, "Let's Make Some Firewood", in Luau showed five
bugs and fourteen gaps. Each had a game-side workaround (a scene file per
spawned chip, a Rust patch for a debug key, timers broken by hit-stops).
The round fixes them in the engine, in general ways, without deep
renderer changes and without changing an approved picture.

## Decision

1. **Screen space nests.** `DrawContext` counts `enter_screen_space`
   calls; `leave_screen_space` restores the world camera only at depth 0.
   A `UiRoot` inside a `CanvasLayer` used to restore the world camera on
   leaving, so every layer after it was drawn through the `Camera2D`.
   (The report blamed the notch's safe area; the camera was the cause.)
2. **Sharp text.** In a `sharp_pixels` game with a virtual resolution
   (`DrawContext::sharp_pixels`), `Label2D` rounds each line's baseline.
3. **Two reported bugs did not reproduce on main**: a node spawned and
   moved in one frame keeps its place, and a huge sprite at a negative
   place draws (Ember culls nothing). Regression tests keep them so.
4. **One profiler frame per draw.** A two-pass draw (snapped, smooth
   camera) now closes one profiler frame, so `perf.frame()` is right in
   headless play too.
5. **Raw controls are lookups by name**, parsed with the action map's own
   RON names (`"f"` → `F`, `"1"` → `Num1`, `"start"` → `Start`). They
   sit beside actions, which stay the way to write controls.
6. **Per-scene actions are a sibling file**, `<scene>.actions.ron`,
   merged over the project's map (`ActionMap::merged`: same name
   replaces, new names append) when the scene starts, dropped when it
   leaves. The tree records its scene's path (`NodeTree::scene_path`) so
   the loop can find the file. No new scene-file field: old scenes and
   the editor are untouched.
7. **Focus from a script goes through the tree** (`request_ui_focus`):
   the `UiRoot` that holds the control takes it on its next frame; a
   `nil` request is taken by any root.
8. **`tree.new` uses the `ClassDB`** and the same Lua-to-`Variant`
   conversion as property writes, so a node made in Luau is checked like
   one written in a scene. A node without a parent floats (not in the
   draw or process order) until `add_child`.
9. **Real time is kept by the tree** (`real_delta`, `real_time`), set
   before the time scale applies, for `NodeContext::real_delta`,
   `time.real_delta()` and `time.real_now()`.
10. **Rumble is a `PlatformRequest`**, like `app.vibrate`: gilrs force
    feedback natively (already in gilrs, no new dependency), the
    Gamepad API's `vibrationActuator` on the web (plugin version 5).
    `PlatformRequest` lost `Eq` (it now holds an `f32`).
11. **`app.platform()` is decided at build time**; `app.is_touch()`
    joins what the platform knows (`Input::touch_screen`: a phone, or a
    browser reporting touch points or a coarse pointer) with fingers seen
    and the project's mouse-as-finger.
12. **The sandbox opens `bit32`, `buffer` and `utf8`** (all pure Luau
    libraries, nothing reaches the system). `procgen.hash` takes text
    keys, hashed with FNV-1a to 53 bits, so the same on every platform.
13. **Node additions are opt-in properties** (Particles2D shapes and
    ground, Light2D `glow`, Sprite strips, Camera2D `nudge`, decal
    scale, `NinePatch`, BMFont fonts, UI skins): each defaults to the
    old drawing, so `make pictures` stays at 0 px. They draw through
    the existing `RenderingServer` calls (sprites, triangles), so they
    follow ADR-126's sprite queue with no renderer change.
14. **Game tests are Luau** (`ember-editor test`): `*.test.luau` files
    on a host with `test` and `check` globals (`LuaHost::for_tests`,
    plain hosts unchanged), and `*.test.escene` scenes played hidden
    until `test.pass()` or `test.fail()`.

## Left for later

- Particles: a random colour between two, size over life.
- Sprite strips: a choice of bend anchor (bottom only now).
- Fonts: `TextInput`'s own font property; UI drawn at the virtual pixel
  scale already, except with a snapped *and* smooth camera, which needs
  a second picture test.
- Rumble on macOS natively (gilrs has no force feedback there) and in
  Firefox and WebKit (no `vibrationActuator`).

## Consequences

- Games drop their workarounds; the demo's scripts get shorter.
- `PlatformRequest` is no longer `Eq`; code comparing requests uses
  `PartialEq`, which still works.
- The web plugin is version 5: a web build must ship the new
  `ember_platform.js` (the build script copies it).
