# The safe area: keep your UI clear of notches, corners and home bars

Phones cover parts of their screen: a notch or a camera island at the
top (or at the side, held sideways), rounded corners, and a home bar at
the bottom. The **safe area** is the part nothing covers. Ember finds it
for you and keeps your UI inside it (ADR-122).

## What you get for free

A `UiRoot` lays its controls out in the safe area. A score anchored
`top_left`, a pause button `top_right`, a `TouchJoystick` `bottom_left`:
on a phone they all move in from the notch and the home bar, with no
change to your scene. On a desktop the safe area is the whole window, so
nothing moves.

Your game's world, and anything outside a `UiRoot`, still draws under
the notch: a sky or a level should reach the screen's edges.

## A backdrop that reaches under the notch

Turn the `UiRoot`'s **Safe area** off in the inspector (`safe_area:
false`) for UI that should fill the whole screen, like a title screen's
picture. Keep the buttons under another `UiRoot` with it on:

```
Hud (CanvasLayer)
├── Back (UiRoot, safe_area off)
│   └── Picture (Panel, full_rect)
└── Ui (UiRoot)
    ├── Score (Label, top_left)
    └── Pause (Button, top_right)
```

## Reading it in a script

For a HUD drawn without a `UiRoot` (a `Label2D` in a `CanvasLayer`):

```lua
function process(self)
  local area = window.safe_area()
  -- area.position and area.size are vectors, in screen units;
  -- area.top, area.right, area.bottom and area.left say how far in
  -- each side is.
  self.position = area.position + vec2(8, 8)
  if window.orientation() == "portrait" then
    -- taller than wide
  end
end
```

Screen units are those of `tree.view_size()` and of a `CanvasLayer`: with
a virtual resolution, the canvas's.

## Try it without a phone

Project Settings › General › Touch › **Phone preview**: *Upright* or
*Sideways*. Play then draws a phone's notch, corners and home bar over
the game and keeps the safe area clear of them. The same preview shows in
a run from the folder (`ember-player <folder>`) and in `ember-editor
play` / `render` pictures. It never shows in an export: a real phone gives
its own safe area.

In `game.eproject` it is `safe_area_preview` in `window`: `Phone`,
`PhoneSideways`, or your own `Insets(top, right, bottom, left)`, measured
on the project's window size and grown with the window.

In a desktop browser, add `?ember_insets=47,0,34,0` to the page's address
(top, right, bottom, left, in CSS pixels) to pretend the browser reports
those insets. With the browser's phone-sized view this is as close as a
desktop gets to a phone.

## Which way up

Project Settings › Touch › **Which way up**: *Either*, *Upright* or
*Sideways* (`orientation: Any`, `Portrait` or `Landscape`). A web page asks
the phone to stay that way when the game goes fullscreen (Android's
browsers do; an iPhone's browser never locks). Phone exports will keep to
it. How the canvas fills a screen of another shape is the Canvas card's
*window shape* (`fit`).

## Try the check game

`crates/ember-player/safecheck` is a phone held sideways: a sky under the
notch, a HUD and touch controls clear of it, and the safe area written in
the middle of the screen.

```bash
cargo run -p ember-player -- crates/ember-player/safecheck
scripts/build-player-web.sh crates/ember-player/safecheck   # then serve it
```

Its approved picture is `safecheck-phone` (see `picture-tests.md`).
