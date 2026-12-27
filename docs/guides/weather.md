# Weather: wind, snow, frost, tracks, a zooming camera and a night sky

Ember has the pieces for a winter world: wind with gusts that bends trees and
carries snow and smoke, snow falling in layers of depth from light snow to a
blizzard, a whiteout and frost on the screen, footprints that fill in, a camera
that comes close and pulls back with sharp pixels, and a sky that turns from day
to a starry night. None of it is tied to snow: the wind works for leaves and
sparks, the marks for tyre tracks and scorch, the sky for any outdoor game.

The decisions behind it are in ADR-125. A small game shows it all:
`crates/ember-player/wintercheck` (C cycles light snow, a blizzard and a clear
night; Z zooms close up and back; X frames the tall pine; F adds frost; Left
and Right walk and leave footprints).

## A first scene

```text
Clearing (Node2D)                       a script runs the weather
├── Wind (WindZone2D)                   strength 22, gusts 1.2
├── Sky (Sky2D)                         z -100, darkness ../Dark
├── FarForest (ParallaxLayer)           scroll 0.5, fog
├── Ground (ParallaxLayer)              snowbank, repeated
├── Pines (ParallaxLayer)
│   └── Pine (Sprite)                   material sway
├── Tracks (Decals2D)                   z 1, texture art/footprint.png
├── Walker (Node2D)
│   ├── Breath (Particles2D)            the breath preset, wind_factor 0.6
│   └── Lantern (Light2D)
├── Cam (Camera2D)                      follow ../Walker, pixel_snap, whole_zoom
├── Snow (Snowfall2D)                   z 10, fog ../Whiteout
├── Whiteout (ScreenEffect)             material whiteout, z 45
├── Dark (Darkness2D)                   z 50
└── Frost (ScreenEffect)                material frost, z 70
```

## Wind

Add **Add Node › Node2D › WindZone2D**. It blows along `direction` at
`strength` pixels a second. Every `gust_interval` seconds or so a gust adds up to
`gust_strength` times more, and the gust **rolls** across the world at
`gust_speed`, so trees further down the wind bend a moment later. `turbulence`
adds swirls of `turbulence_size`. With `size` at zero it blows everywhere;
otherwise in a box of that size around the node (a gap between hills), fading in
over `falloff`. Several zones add up. The same `seed` blows the same way every
run.

Who follows it:

- **Particles** with `wind_factor` above 0 (1 moves them with the air): smoke,
  sparks, falling leaves, breath.
- **`Snowfall2D`**, by its own `wind_factor`: the flakes, and the snow it
  settles on a `SurfaceLayer2D` (more on the lee side of rises).
- **Shaders**: a material parameter that is a `vec2` named `wind`, which the
  scene leaves unset, gets the wind where the node is. The built-in **`sway`**
  material bends a sprite's top with it: put it on a tree or tall grass.

  | `sway` parameter | Default | What it does |
  |---|---|---|
  | `bend` | 3 | How far the top moves, in pixels, in a wind of 100 pixels a second (at most 4). |
  | `flutter` | 0.5 | A quick shiver of the top, stronger in strong wind. |
  | `stiffness` | 2 | How low the bend starts: 1 bends the whole height, more keeps the trunk still. |
  | `pixel` | 1 | 1 moves each row by whole pixels (crisp pixel art), 0 smoothly. |

- **Sprites** with `wind_bend` above 0 (v0.5 E1): see *Swaying sprites* below.
- **Rigid bodies** with `wind_drag` above 0 (0 by default): before each
  physics step the wind at the body pushes it through its middle with
  `wind_drag` newtons per metre a second of wind (the wind in pixels a
  second over the project's `pixels_per_metre`). About 0.5 nudges a light
  crate in a strong gust; a sheet or a leaf takes a few times more. A body
  in the wind never falls asleep. See `physics.md`.
- **Scripts**: `physics.wind_at(position)` gives the wind (a `vec2`, pixels a
  second) and `physics.gust_at(position)` how strong the gust is, 0 to 1: a
  rustle's volume, a "gust coming" warning, a falling tree pushed sideways.
- **Rust**: `tree.wind_at(pos)`, `ctx.wind_at(pos)`, `tree.wind_field()`.

### Swaying sprites

A `Sprite` can bend and wave by itself, without a shader (v0.5 E1): it is then
drawn as horizontal strips `strip_height` texture pixels tall (1 by default),
each moved sideways by whole pixels, so no pixel is rotated or blurred. One
sprite replaces a stack of band sprites.

| Property | Default | What it does |
|---|---|---|
| `bend` | 0 | How far the top row moves, in pixels; the bottom row stays put. Drive it from a script: a spring after an axe stroke |
| `bend_curve` | 1 | 1 is a straight slant; more keeps the trunk stiff and bends the crown (1.6 for a tree) |
| `wind_bend` | 0 | Adds to `bend` with the wind where the sprite stands: pixels per pixel a second of wind (0.05 bends it 2 px in a 40 px/s wind) |
| `wave_amplitude` | 0 | A sine running up the rows, in pixels: a flag, heat haze, a reflection in water |
| `wave_length`, `wave_speed`, `wave_phase` | 32, 1, 0 | Rows per wave, waves a second, and where it starts (give neighbours different phases) |
| `strip_height` | 1 | Texture pixels per strip: more draws fewer strips, in coarser steps |

With all three of `bend`, `wind_bend` and `wave_amplitude` at 0 the sprite is
one draw, as before. Each strip is a draw of the same texture, so a 64-pixel
tree at `strip_height` 1 is 64 draws; raise `strip_height` for a forest. A
sprite's `outline` is drawn around each strip, so leave it off on a swaying
sprite. The `sway` material above bends each pixel row on the GPU instead,
with the wind only; the sprite properties take a script's own bend and work
with any material.

```lua
-- an axe stroke: the crown swings back and forth
tree.vel += 40
-- every frame: a spring pulled back to straight
tree.vel += (-tree.bend_now * 18 - tree.vel * 3.2) * dt
tree.bend_now += tree.vel * dt
sprite.bend = tree.bend_now
```

## Snow

**Add Node › CanvasItem › Snowfall2D** snows everywhere the camera looks; it
needs no size and follows the camera without end. It has `layers` of depth (3 by
default): far flakes are 1 pixel, faint (`far_color`), slow and scroll slower
than the world (`far_scroll`); near ones are `flake_size`, bright (`color`), fast
(`fall_speed`) and rush past (`near_scroll` above 1). `wobble` sways each flake as
it falls; `density` is flakes per 100 × 100 pixels per layer at full intensity.

`intensity` is how hard it snows: **0** none, about **0.3** light snow, **1** a
blizzard (faster too, by `storm_speed`). Change it and the snow follows over
`blend_seconds`, adding or taking flakes one by one. With `fog` naming a
`ScreenEffect` with the `whiteout` material, its `amount` rises from 0 at
`fog_from` to `fog_max` at intensity 1:

```lua
-- A blizzard comes in over three seconds; the whiteout follows by itself.
snow.blend_seconds = 3
snow.intensity = 1
```

Put it above the world (`z` 10) and below a `Darkness2D` if the night should
darken it.

### Snow that settles

With `surface` naming a `SurfaceLayer2D` (a path, `"../Snow"`), the snow
also builds up on the ground: `surface_rate` (0.5) × intensity² pixels a
second, so light snow (0.3) settles at a tenth of a blizzard's pace. The
wind drifts it by `drift` (0.8; 0 lays it evenly): deeper on the lee side of
rises, thinner on slopes facing the wind. See `snow-layer.md`.

```lua
snow.surface = "../Ground/Snow"
snow.intensity = 1          -- about half a pixel a second, drifting downwind
```

### The whiteout pass

| `whiteout` parameter | Default | What it does |
|---|---|---|
| `amount` | 0.5 | How thick the fog is. 0 clear, 1 the world nearly gone. |
| `color` | pale blue-white | The fog's colour. |
| `billow` | 0.4 | 0 an even veil, 1 thick and thin patches. |
| `scale` | 72 | A patch's size, in pixels. |
| `drift` | 48, 6 | How fast the patches move, in pixels a second. |
| `ground` | 0.3 | How much thicker it is low in the view. |

## Frost and breath

The **`frost`** material on a `ScreenEffect` (above the darkness, below the
HUD) grows ice in from the edges and the corners; the middle stays clear. Drive
its `amount` (0 to 1) from your hero's cold:

```lua
self:get_node("Frost"):set_material_param("amount", 1 - warmth)
```

`color`, `size` (of the crystals) and `opacity` set its look.

**Breath** is a `Particles2D`: from Rust `Particles2D::breath()`; in a scene,
these values, then `breath:restart()` on each breath out (flip `direction.x`
when the hero turns):

| Property | Value |
|---|---|
| `emitting`, `one_shot` | false, true |
| `amount`, `lifetime` | 6, 1.2 |
| `direction`, `spread` | (1, -0.3), 25 |
| `speed_min`, `speed_max` | 8, 18 |
| `gravity`, `drag` | (0, -6), 1.5 |
| `size` | 1.5 (1 for 320 × 180) |
| `color_start` → `color_end` | white at 0.55 → white at 0 |
| `wind_factor` | 0.6 |

### Snow off branches, icicles

No new node: a `Particles2D`. **Snow shaken off a branch** is
`Particles2D::snow_puff()` (a one-shot of 24 white 1-pixel flakes falling with
`gravity` (0, 60), `spread` 70, `drag` 0.8, `wind_factor` 0.8, fading over 1.6
seconds): put one in each crown and `restart()` it at each axe stroke; a felled
tree's powder cloud is the same with `amount` 80 and `spread` 180. **A dripping
icicle** is a `Particles2D` with `rate` 0.5, `speed_min` and `speed_max` 0, `gravity` (0, 200), a
pale blue `size` 1 and `lifetime` 0.6; an icicle that falls is a sprite your
script drops (or a rigid body).

## Tracks: Decals2D

**Add Node › CanvasItem › Decals2D**, just above the ground (`z` 1). A script
leaves marks:

```lua
-- A footprint each stride, the feet a little apart.
tracks:stamp(nil, feet + vec2(0, if left then 0 else 2))
tracks:stamp("art/drag.png", log_end, angle)   -- another picture, turned
tracks:stamp("art/chip.png", at, 0, 1 / 8)      -- an eighth of its size
tracks:stamp("art/chip.png", at, 0, vec2(-1, 1)) -- mirrored left to right
```

The fourth argument, `scale` (v0.5 E1), is a number or a `vec2`: a chip drawn
for an 8× close-up is stamped at `1 / 8` to lie at the size it had in the
world. A negative axis mirrors the mark. From Rust: `stamp_scaled(texture, pos,
rotation, scale)`.

`nil` or `""` uses the layer's own `texture` (none: a `size` square of
`color`). Marks are kept in squares of `chunk_size` pixels and only the squares
the camera sees are drawn, so an endless world costs what is on screen. At most
`max_stamps` stay (the oldest goes first); `decals:clear()` forgets them all and,
from Rust, `clear_rect(rect)` forgets a chunk the world dropped.

With `fade_seconds` above 0 each mark fades away over that long: **snow
filling a footprint**. The fading runs at `fade_rate`: raise it while it
snows hard, set it to 0 when it stops and the tracks keep:

```lua
tracks.fade_rate = snow.intensity * 3
```

Marks are not saved with the scene.

## The camera: close-ups and pull-backs

```lua
cam:zoom_to(8, 0.6)              -- close up on a chop, over 0.6 s (QuadInOut)
cam:zoom_to(1, 0.6, "SineOut")   -- and back
cam:frame({ stump, top_of_tree }, 16, 0.8)  -- keep a falling tree in view
cam:release(0.8)                 -- back to following
```

`frame` takes points and nodes (followed as they move): it moves the view to
their middle and zooms out as far as they need, with `margin` canvas pixels of
room, never in further than `zoom`.

**Sharp pixels while zooming.** With the whole-number window scale and
`pixel_snap` (see `pixel-perfect-camera.md`), turn on **`whole_zoom`**: the view
only shows whole zooms (1, 2, …, 8) and whole shares below 1 (1/2, 1/3), so
every art pixel stays one size. An animated zoom then steps through each whole
zoom: a crisp, deliberate pixel-art zoom. A close-up of 8 shows each art pixel
as 8 × 8 canvas pixels. A pull-back to 1/2 shows every other art pixel: still
sharp, but thin lines can drop out, so keep pull-backs short (a tree's fall)
or at 1/2 at most. Without `whole_zoom` the zoom glides smoothly and art pixels
are uneven while it moves.

**The zoom on screen.** While `frame` pulls back, or with `whole_zoom` on, the
zoom the view shows is not the `zoom` property. `cam:shown_zoom()` gives it
(v0.5 E1): what to size a hint or a hit-stop effect by, in canvas pixels.

**A kick past the limits.** `offset` moves what the camera looks at, so with
`limits` on it is kept inside them: at a wall, a shake through `offset` is
eaten. `cam:shake(intensity, seconds)` and the **`nudge`** property (world
pixels, v0.5 E1) move the view after the limits instead, so a game's own shake,
recoil or kick always shows:

```lua
cam.nudge = vec2(math.random(-2, 2), math.random(-2, 2)) * trauma
```

## Sky and night

**Add Node › CanvasItem › Sky2D**, at the back (`z` -100). It fills the view
with a gradient from `*_top` to `*_bottom` that turns through night, dawn, day
and dusk as `time_of_day` (hours, 0 to 24) goes round: dawn at `sunrise`, dusk
at `sunset`. Drive it from your day clock:

```lua
sky.time_of_day = (sky.time_of_day + dt * 24 / DAY_SECONDS) % 24
```

On clear nights `stars` (0 to 1) shows `star_count` seeded stars that twinkle
(`twinkle`); set it to 0 on cloudy nights. `bands` above 1 draws the gradient in
flat bands, as pixel art often does.

**The light of the hour.** Set `darkness` to a `Darkness2D` (`../Dark`): its
colour follows the sky's ambient (`*_ambient`, white by day), so the world
darkens at night and lanterns show. The sky is under the darkness too; it makes
up for it, so it shows its own colours. A star can only be as bright as the
night's ambient lets it: snowy nights, bright from the snow, want a fairly light
`night_ambient` (the default is). `sky:ambient()` reads the light from a script
(a colour grade for the night, the cold).

## Cost

On the winter check (320 × 180, Apple silicon) a blizzard with whiteout and
frost costs about 0.006 ms of CPU a frame natively and 0.06 ms on the web, and
one draw batch for the snow. The wind costs nothing without a zone. `cargo test
--release -p ember-player --test wintercheck -- --ignored --nocapture` times it
again.
