# ADR-115: Touch controls press actions, and gestures come from the fingers they leave

Status: proposed 2026-12-21 (engine v0.5, round H1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

v0.5 brings Ember games to phones. Exports for iOS and Android come later
(rounds H4 to H6); safe areas (H2) and the app's life (H3) too. This round
gives a game what it needs on a touch screen whatever the export: gestures
a script can read, and on-screen buttons and sticks. It must be built and
tested without a phone: in tests with made-up fingers, on the desktop with
the mouse, and in a phone-sized browser on the web build.

Ember already has fingers (`Input::touch_points`, `input.touches()`, read
from macroquad, which the web build feeds from the browser's touch events),
an action map (ADR-052) with swipes, and UI controls with anchors under a
`UiRoot` (ADR-034). There was no gesture but the action map's swipe, no
touch control, and no way to try touch with a mouse.

## Decision

1. **Touch controls press actions.** `TouchButton` holds one action while a
   finger is on it; `TouchJoystick` holds four (left, right, up, down) as
   strongly as it leans, and gives its value (`value`, -1 to 1 each way,
   `y` down) to scripts. A held action goes through the action map like a
   stick (`ActionResolver::resolve_with`): down from 0.5, with a strength,
   and pressed and released are edges across every source, so a key and the
   button held together press once. A held name the map does not define is
   an action too; with no map at all an empty one is made. One game code
   (`input.down("jump")`, `input.vector(...)`) runs with keys, a pad and a
   touch screen.
2. **They are UI controls** (`ember-ui`), so they sit under a `UiRoot` and are
   placed by anchors: a stick in the bottom-left corner of any screen shape.
   Their look is drawn (soft circles, the theme's colours) or pictures
   (`texture`, `pressed_texture`, `base_texture`, `knob_texture`).
   `touch_only` hides one until the screen has been touched.
3. **Zones, routed before the frame.** A control **publishes** a zone (its
   rect and what it presses) to the tree's `TouchControls` after each layout.
   Before the next frame's nodes run, the loop **routes** that frame's
   fingers (`route_touch_input`, run by `SceneLoop` and by the editor's
   Play): a finger that lands in a zone belongs to that control until it
   lifts (the zone published last wins, as it is drawn on top); a finger
   that slides onto a control from elsewhere does not press it; a button's
   finger that slides off lets go and presses again when back. The zones
   lag one frame (where the controls were laid out); the fingers never do,
   so a press is never late. A zone not published again (its control hidden
   or removed) is dropped with its finger. Several controls work at once,
   one finger each.
4. **Gestures come from the other fingers.** A `GestureRecognizer` in
   `ember-input` reads the fingers no control holds and fills
   `Input::gestures`: `tap`, `double_tap`, `long_press`, `swipe` (direction
   and speed), `drag` (started, changed, ended; start and delta), `pinch`
   (scale against the start) and `pan` (two fingers, delta). One finger
   taps, drags and swipes; a second finger turns both into a pinch and pan
   pair until they lift; a third is ignored. The second tap of a double tap
   is also a tap (no waiting). Thresholds are in screen units and seconds
   (`GestureConfig`: tap slop 10, long press 0.5 s, double tap 0.3 s and 24
   units, swipe 32 units at 300 a second, two-finger slop 8). Time is real
   time (`TouchControls::advance`), so pause and slow motion do not change a
   gesture. Fixed steps keep a gesture until a step has seen it
   (`StepInput`), like a press.
5. **Scripts read events, not signals.** `input.gestures()` lists the
   frame's gestures as tables, `input.gesture(kind)` gives the first of a
   kind or `nil`, in the style of `input.touches()` and `input.pressed()`.
   `input.touches()` gains `control` (a control holds the finger). A
   control's state is read-only properties: `button.pressed`,
   `stick.value`, `stick.pressed`, not saved and not in the inspector,
   listed in the API reference as "read only".
6. **The mouse can play a finger.** The project's `mouse_touch` (off by
   default; Project Settings › Touch) turns the left button into one finger
   (`MouseTouch`, id `u64::MAX`) on the desktop, in the editor's Play and in
   a desktop browser. A real finger always wins: while one is down the mouse
   adds nothing (a phone's browser also sends a click for the first finger)
   and a mouse finger under way is cancelled. `touch_only` controls show
   while the mouse plays a finger.

## Not decided here

Safe areas (H2), the app's life (H3), the exports (H4 to H6). Gesture
thresholds are fixed per tree (`TouchControls::gesture_config_mut` for a
game in Rust); a project setting for them can come when a game needs it.
A control under a `CanvasLayer` moved or scaled by its `offset`/`scale`
publishes its rect unmoved (the UI's mouse routing has the same limit).

## Consequences

A keyboard game gets phone controls by adding two nodes in the editor, with
no script change. Gestures cost one small pass over the fingers each frame,
and nothing when nobody touches. The editor's own UI publishes no zone and
walks its controls for touch only when its tree's shape changes. The action
map's own swipe (ADR-052) stays as it was, but no longer fires for a
control's finger.
