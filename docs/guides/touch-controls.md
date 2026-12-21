# Touch controls and gestures

A phone has no keys. Ember gives a game two things for a touch screen:

- **On-screen controls**: a `TouchButton` and a `TouchJoystick` that press
  your **actions**. A game that reads `input.down("jump")` and
  `input.vector("left", "right", "up", "down")` plays on a phone with no
  change to its scripts.
- **Gestures**: taps, double taps, long presses, swipes, drags, pinches and
  two-finger pans, read from Luau.

You can build and try all of it without a phone: with the mouse on your
computer, and in a phone-sized browser window.

## Add a stick and a button

1. Your scene needs a `CanvasLayer` with a `UiRoot` under it (the HUD). Add
   one if it has none.
2. Add a **TouchJoystick** under the `UiRoot`. In the inspector:
   - **Anchors** `bottom_left`, **Offset** `(16, -236)`, **Min size**
     `(220, 220)`: a box in the bottom-left corner.
   - **Left**, **Right**, **Up**, **Down**: the names of your actions, as the
     Input map has them (`left`, `right`, `up`, `down`).
3. Add a **TouchButton** under the `UiRoot`:
   - **Anchors** `bottom_right`, **Offset** `(-112, -112)`.
   - **Action**: `jump`. **Text**: `A`.

That is all. The stick holds `left` … `down` as it leans, the button holds
`jump` while a finger is on it, and your script reads them as it reads the
keys:

```lua
function process(self, dt)
  local move = input.vector("left", "right", "up", "down")
  self.position = self.position + move * 120 * dt
  if input.pressed("jump") then
    print("jump!")
  end
end
```

A stick pushed a little gives a small value: `input.vector` and
`input.strength("right")` follow the thumb, like a pad's stick. An action
counts as **down** from halfway.

A button and a stick work **at the same time**, one finger each. A finger
that lands on a control belongs to it until it lifts: it makes no gesture,
and sliding it elsewhere does not press anything else. A finger that slides
off a button lets go of it; back on, it presses again.

### Their settings

**TouchButton**

| Setting | Does |
|---|---|
| `action` | The action it holds. |
| `text` | Written in its middle. |
| `round` | A circle (on) or a rounded square (off). |
| `texture`, `pressed_texture` | Pictures instead of the drawn circle. Without a pressed picture, the picture is darkened while pressed. |
| `touch_only` | Hidden until the screen is touched: shows on a phone, not on a desktop. |

**TouchJoystick**

| Setting | Does |
|---|---|
| `left`, `right`, `up`, `down` | The actions it holds as it leans. Leave one empty for none. |
| `floating` | Off: the stick's middle is the middle of its box. On: the middle is where the thumb lands, anywhere in the box. Make the box big (the left half of the screen) and the stick comes to the thumb. |
| `radius` | How far the knob goes, in pixels (60). |
| `dead_zone` | The part of the radius that reads as no push (0.25), so a resting thumb does not drift. |
| `base_texture`, `knob_texture` | Pictures for the ring and the knob. |
| `touch_only` | As for the button. |

The size of the box comes from **Min size** (or the anchors). The box is
where a thumb can start; the drawn stick is `radius` big inside it.

A script can read a control too:

```lua
local stick = self:get_node("Hud/Ui/Stick")
print(stick.value)      -- vec2(-1..1, -1..1), y down, zero in the dead zone
print(stick.pressed)    -- a thumb holds it
print(self:get_node("Hud/Ui/Jump").pressed)
```

These are read only. Use the stick's value when you want the direction
without actions: leave its four actions empty.

## Gestures

`input.gestures()` lists this frame's gestures; `input.gesture(kind)` gives
the first one of a kind, or `nil`.

```lua
function process(self, dt)
  if input.gesture("double_tap") then
    zoom = 1
  end
  for _, g in ipairs(input.gestures()) do
    if g.kind == "swipe" then
      print("swipe", g.direction, g.speed)
    elseif g.kind == "pinch" then
      zoom = zoom_at_start * g.scale
    end
  end
end
```

| `kind` | When | Read |
|---|---|---|
| `tap` | A finger touched and lifted quickly without moving. | `position` |
| `double_tap` | A second tap soon after the first and near it. The second tap is also a `tap`. | `position` |
| `long_press` | A finger held still for half a second. It then does not tap. | `position` |
| `swipe` | A finger moved far and fast, then lifted. | `direction` (`left`, `right`, `up`, `down`), `speed`, `velocity`, `delta` (the whole move), `start` |
| `drag` | One finger moving. | `phase`, `start`, `delta` (this frame's move), `position` |
| `pinch` | Two fingers moving apart or together. | `phase`, `scale` (1 at the start, 2 when twice as far apart), `position` (their middle) |
| `pan` | Two fingers moving the same way. | `phase`, `delta`, `position` |

A `drag`, `pinch` or `pan` has a **phase**: `started` on its first frame,
`changed` on each frame it moves, `ended` when a finger lifts. The others
come once, with phase `ended`. A pinch and a pan can come together (a map
that zooms and moves). Once two fingers are down, neither taps or drags
until both have lifted.

Positions are in **screen units**, like `input.touches()`. For the world,
use `input.to_world(g.position)`.

Fingers held by a stick or a button make **no** gestures, so a thumb on the
stick never pinches with a finger on the screen. `input.touches()` still
lists every finger; its `control` is true for those a control holds.

The thresholds: a tap moves less than 10 units and lasts under half a
second; a double tap's taps are under 0.3 s and 24 units apart; a swipe
travels 32 units or more at 300 units a second or more; two fingers must
move 8 units to pinch or pan.

## Try it without a phone

**With the mouse.** Turn on **Project Settings › Touch › Mouse plays a
finger** (`mouse_touch: true` in `game.eproject`). The left button is then one
finger: in the editor's Play, in the desktop player and in a desktop
browser. Press the button, drag the stick, tap, swipe. A pinch needs two
fingers, so it needs a touch screen (or a browser's device mode, below). A
real finger always wins over the mouse.

**In a phone-sized browser.** Build the game for the web
(`make player-web PROJECT=<game folder>`) and serve it
(`make player-serve PROJECT=<game folder> PORT=8000`), then open it in Chrome or
Firefox and turn on the device toolbar (Chrome: F12, then the phone icon).
Pick a phone: the page gets real touch events. Chrome's device mode makes a
pinch with Shift and a drag.

**On a phone.** Serve the build as above, with the phone on the same
network, and open `http://<your computer's address>:8000` on the phone; or
put the build on itch.io as a private draft.

The **touch check** game, `crates/ember-player/touchcheck`, has a stick, a
button and every gesture written at the top of the screen. Play it with
`ember-player crates/ember-player/touchcheck`, or build it for the web.

## Questions

**My button does nothing.** It must be under a `UiRoot` and shown. Its
`action` must be the exact action name. Check the Input map: an action the
map does not have still works with `input.down`, but a typo does not.

**The button is hidden on my computer.** It is `touch_only`: it shows once
the screen is touched, or when the mouse plays a finger.

**Can I put a control in a box (`VBox`, `HBox`)?** Yes, as any control.
