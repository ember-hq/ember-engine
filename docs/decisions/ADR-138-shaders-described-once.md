# ADR-138: Shaders described once

Status: proposed 2026-12-27 (engine v0.4.x; the last door of ADR-134,
its step 0d).
Move this page to the design notes' decisions page when it is accepted.

## Context

A game's shader is a `.eshader`: GLSL ES 1.00 with a `fragment()`
function, its parameters as `uniform`s. The engine wrote the lines
around it and handed the whole to the OpenGL driver through macroquad.
Three things followed:

- **Only a GPU's driver knew whether a shader was right.** A mistake
  showed when the game drew, in that driver's words (Apple, Mesa, ANGLE
  and NVIDIA each have their own), and `ember-editor check`, which has
  no window, could only read the parameters.
- **A second backend could not take it.** wgpu takes WGSL, or what naga
  can read. GLSL ES 1.00 is neither.
- **The blend's variant was the backend's doing.** The macroquad
  backend put a `#define` after the version line by replacing text,
  which moved the file's lines down by one: a mistake in a shader drawn
  in a Multiply or Screen blend was told one line too far.

The spike of 2026-12-27 (ADR-134) showed that naga reads every shader
the engine has, after a small rewrite, and gives the uniform layout and
the error's line with no GPU.

## Decision

**`.eshader` stays the one language a game writes. The engine writes it
out in two forms from the same parsed file, and checks it itself.**

`ember_servers::shader`:

- `ShaderVariant` (`Plain`, `Multiply`, `Screen`) is the engine's: what
  the colour becomes at the end, for the blend it is drawn in. Both
  forms take it, and its line is always there (empty for `Plain`), so
  the file's lines are at the same place for every variant.
- `ShaderCode::glsl_for(target, variant)` is the form of before, GLSL
  ES 1.00, for an OpenGL or WebGL driver.
- `ShaderCode::glsl450(target, variant)` is the second form, GLSL 4.50.
  It draws the same thing. The file's lines stay in order,
  `lines_before_450()` further down.
- With the `naga` feature, `ShaderCode::wgsl(target, variant)` reads
  the second form with naga and gives either the WGSL with the layout
  of the uniform block (`Wgsl`, `UniformBlock`), or the first mistake
  as a `ShaderError` at the file's own line.

**What differs between the forms is mostly the engine's own lines.**
In the second form:

- the engine's three uniforms and every parameter are one uniform
  block, in the order of `ShaderCode::block_names()`: binding
  `BLOCK_BINDING` (0) of group `GROUP` (1). A picture gives its
  `<name>_size`; a `bool` is an `int` there, read through a macro of
  the parameter's name. All are in the block whether the code reads
  them or not, so the layout never changes with the code;
- a picture is a texture and a sampler, at `picture_bindings(i)`: 0 is
  the picture drawn (or the screen), then the parameters in order. Its
  name is a macro for the pair, so `texture2D(mask, at)` still reads;
- the colour is a declared output.

**Four things touch the file's own lines**, each one word for another,
so no line moves:

1. `texture2D(` is a call of the engine's `ember_tex2D`, which always
   reads the first mip level (`textureLod(.., 0.0)`). A browser's
   WebGPU refuses the other kind after an early `return`, which the
   built-in `crt` has, and naga does not catch it. So a picture drawn
   through a shader has no mip levels on wgpu.
2. A function's `sampler2D s` parameter is a texture and a sampler, and
   `s` inside that function is `ember_pair_s`, a macro for both: the
   pair is still one value when the code hands it to a macro.
3. `lowp`, `mediump` and `highp` go, but in a `precision` line.
4. A name GLSL ES 1.00 leaves free and 4.50 took (`sample`, `buffer`,
   `uint`, `mat2x3`, `texture3D`...) gets `_ember` after it. Messages
   give the file's own name back.

`GL_ES` is defined for the check, so a file's `#ifdef GL_ES` takes the
branch it takes on WebGL.

**Who runs the check:**

- `ember-editor check` compiles every shader of a game (one target and
  variant: the others differ only in the engine's lines) and tells a
  mistake as it tells any other.
- The macroquad backend still lets the GL driver decide whether a
  shader draws. When the driver refuses, the message is the engine's
  own if its check refuses too, and the driver's if not.
- The web build does not carry naga, for its size: there the driver's
  message stays. A wgpu backend will compile what `wgsl` gives.

`naga` belongs to `ember-servers` alone (`make gates` checks it), with
only its GLSL reader and its WGSL writer.

**The messages are the engine's.** naga's are about its own inner
numbers (`The type of [19] doesn't match the type stored in [20]`) and
its tokens (`Expected Semicolon, found LeftBrace`). The engine says
`` `c * tint` is not of the type it is stored in ``,
`` `UVV` is not declared ``, and for what is only found after the
file's end, that something is still open.

## What this narrows

Two things a shader can no longer count on, because the second form
cannot give them:

- a picture handed to a macro that hands it to another macro (the pair
  becomes two values on the way). `check` says so, with the reason;
- a `varying` of the file's own, which the engine's vertex stage never
  wrote (a link error on most drivers already).

Both still draw on the macroquad backend where the driver accepts them;
`check` is the stricter of the two, as it holds a shader to what every
backend will take. No shader in the repository or in a game we know
uses either.

## What the check does not see

It reads GLSL 4.50, which allows what GLSL ES 1.00 forbids: an int
where a float is wanted (`float k = 1;`). Such a shader passes the
check and is refused by a GL driver, which says so as before, at the
right line. While a GL backend draws, the driver has the last word.

## Not in this step

- **The vertex stage.** A game never writes one. The wgpu backend's is
  its own, with its own choices (the colour as four bytes, the view's
  block in group 0), in stage 1.
- **The backend's own programs** (lights, shadows, sprite effects: the
  twelve in the macroquad crate). They are one backend's way of
  drawing, not a description of a game's shader. The spike showed they
  go through naga too; the wgpu backend writes or translates its own in
  stages 1 to 3.
- **More of GLSL ES**: `texture2DProj`, `texture2DLod`. No shader uses
  them; a helper each, like `texture2D`'s, when one does.
- **A stricter check** that also refuses what only GLSL ES forbids.

## Checked

- All 13 built-in shaders, for both targets and the three variants (78
  programs), become WGSL that naga validates, and validates again when
  read back as wgpu reads it, with the uniform block at the same
  offsets.
- Every project in the repository passes `check` with the shader check
  on (25, one with a shader of its own).
- The approved pictures are the same to the pixel: the first form
  changed by one empty line.
- On a real driver (macOS): a wrong name in a shader drawn in a
  Multiply blend is told by the engine's message at the right line;
  `float k = 1;` by the driver's, at the right line.

## Consequences

- The four doors of ADR-134 are open: the tools take any backend
  (ADR-135), the window belongs to no backend (ADR-136), text is the
  engine's (ADR-137), and a shader has a form each backend can take.
  What is left of ADR-134 is the wgpu backend itself.
- A game's shader mistakes can be found in CI, with no display.
- One more dependency for the desktop tools and the desktop player:
  naga 31 and the few crates it brings. The web build is unchanged.
