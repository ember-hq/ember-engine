# Spike: the engine's shaders through naga, GLSL ES 1.00 to WGSL

Date: 2026-12-27. Branch `claude/v0.5-wgpu-spikes`. Nothing under `crates/` was changed.

## Verdict

**It goes through.** Every shader the engine has today translates to WGSL
that naga's validator accepts, after a small engine-side rewrite of the
GLSL ES 1.00 parts to GLSL 4.50. Games can keep writing `.eshader`
unchanged for both backends, with the limits listed under "What does not
go through".

One thing naga could not say was settled in a browser afterwards
(headless Chromium 148 with WebGPU enabled, `uniformity-check.html`):

    crt, textureSample (implicit level): ERROR 30: 'textureSample' must only be called from uniform control flow
    crt, textureSampleLevel 0: accepted
    flash, textureSample (implicit level): accepted

So the rewrite must translate `texture2D` to `textureLod(.., 0.0)`: a
browser's WebGPU refuses the implicit-level form after an early return,
and naga alone does not catch it. The engine's textures then have no mip
levels on wgpu, or a shader that wants them asks by another name. See
"Sampling and control flow".

## How to run

```
cd spikes/shader-naga && cargo run --release > report.md
```

It prints the full report (`report.md`, kept beside this file) and leaves
every GLSL 4.50 input and WGSL output in `target/out/`. The whole run
takes under half a second in release.

## Versions

- naga 31.0.1 (pinned `=31.0.1`; the release that pairs with wgpu 31.0.1,
  both current on crates.io on 2026-12-27), features `glsl-in`, `wgsl-in`,
  `wgsl-out`. Its GLSL front end pulls `pp-rs` 0.2.1 (the preprocessor).
- rustc 1.100.1.
- `ember-servers` by path, to build the GLSL through `ShaderCode` as the
  engine does. It does not pull macroquad (checked with `cargo tree`).
- Validation: `ValidationFlags::all()`, `Capabilities::empty()` (the
  strictest setting).

## What each shader goes through

1. The full GLSL ES 1.00 text the engine hands to OpenGL today:
   `ShaderCode::glsl(target)`, with `#define EMBER_MULTIPLY` or
   `EMBER_SCREEN` put in as `ember-render/macroquad/src/shaders.rs` does.
2. The rewrite (`src/rewrite.rs`) to GLSL 4.50.
3. naga: GLSL in, validate, WGSL out.
4. naga again: that WGSL in, validate (what wgpu does with WGSL).
5. A check that the uniform block has the same offsets in the WGSL read
   back as in the GLSL (WGSL has no offsets written in it; its own layout
   rules must agree with std140).

## Results

| set | pass | of |
|---|---|---|
| 13 built-in `.eshader` × 6 variants (picture / screen target × none / `EMBER_MULTIPLY` / `EMBER_SCREEN`) | 78 | 78 |
| 1 game shader found (`crates/ember-player/webcheck/shaders/tint.eshader`) × 6 | 6 | 6 |
| the `.eshader` vertex shader (`shader::VERTEX`) | 1 | 1 |
| the 12 programs `looks.rs` builds from its 16 constants, vertex and fragment each | 24 | 24 |
| feature probes (small shaders written for the spike) | 30 | 34 |

The same counts with `texture2D` written as `texture()` and as
`textureLod(.., 0.0)`.

Only one game shader exists in the repository (no `templates/` folder on
this branch), so the probes stand in for what games may write.

The one failure met on the way, now fixed by step T10: `SPRITE_FX` has
`lowp vec4 at(highp vec2 p)`, and naga does not read a precision
qualifier on a function parameter.

The four probes that fail:

| probe | why | fixable in the rewrite? |
|---|---|---|
| a variable called `flat` | a keyword of 4.50. But ES 1.00 reserves `flat` too, so a WebGL driver refuses it as well | not needed |
| a sampler parameter passed through two nested macros of the game | the rewrite makes the sampler's name a macro for two names (`mask_t, mask_s`); a macro that hands it to another macro then has one argument too many | not with macros; see T5 |
| the game declares its own `varying` | the engine's vertex shader does not write it. A link error in GL too | no (and not wanted) |
| `uniform float weights[3];` | `ShaderCode::parse` refuses it before naga sees it | not a naga matter |

## The rewrite: every transformation

Token level, about 490 lines with comments, in `src/rewrite.rs`. It adds a
header after the version line and otherwise keeps every line where it
was, so line numbers map back by a subtraction.

The "naga says" column is what naga answers when given the construct as
it is (run by the spike, section "Why each step" of `report.md`).

| step | what | why (naga says) | needed by |
|---|---|---|---|
| T1 | `#version 100` becomes `#version 450` | `Invalid version: 100` (only 440, 450, 460) | all |
| T2 | `varying T x;` becomes `layout(location = n) in T x;` (fragment) or `out` (vertex). The location is the place in the vertex shader's list; the fragment side looks the name up there, as GL's linker does | `Expected end of file, found Identifier("varying")` | all |
| T3 | `attribute T x;` becomes `layout(location = n) in T x;`, in the order declared (position 0, texcoord 1, color0 2, normal 3) | `Expected end of file, found Identifier("attribute")` | all vertex |
| T4 | every loose `uniform T x;` (not a sampler) is taken out and gathered into one block: `layout(set, binding = 0) uniform EmberUniforms { ... };` with no instance name, so the code still writes `x` | `uniform/buffer blocks require layout(binding=X)`. A binding per loose uniform is accepted, but is one buffer binding per parameter | all with uniforms |
| T5 | `uniform sampler2D x;` becomes `uniform texture2D x_t;` and `uniform sampler x_s;` (bindings 1 + 2i and 2 + 2i), and `#define x x_t, x_s` | naga has no combined `sampler2D` variable (`Not implemented: variable qualifier`), only the `sampler2D(texture, sampler)` constructor | all fragment |
| T6 | the word `texture2D` before `(` becomes `ember_tex2D`, a helper the header defines: `vec4 ember_tex2D(texture2D t, sampler s, vec2 at)` and one with a bias. Also inside `#define` lines | `texture2D` is a type name in 4.50 (`Constructor: Too many arguments`) | all fragment |
| T7 | `gl_FragColor`: the header declares `layout(location = 0) out vec4 ember_frag_color;` and `#define gl_FragColor ember_frag_color` | `Unknown variable: gl_FragColor` | all fragment |
| T8 | a `bool` uniform is `int ember_bool_x;` in the block, with `#define x (ember_bool_x != 0)` | `The type is not host-shareable` (validation) | probe only |
| T9 | a function parameter `sampler2D s` becomes `texture2D s_t, sampler s_s`, and `s` in that function's body becomes `s_t, s_s` | `Expected RightParen, found Identifier("sampler2D")` | probe only |
| T10 | `lowp`, `mediump`, `highp` are taken out (but in a `precision ... ;` line, which naga reads) | on a parameter: `Expected RightParen, found PrecisionQualifier(High)`. Elsewhere naga accepts them | `SPRITE_FX` |
| T11 | a name that naga's lexer reads as a keyword or type of 4.50 but ES 1.00 leaves free (`sample`, `smooth`, `shared`, `buffer`, `layout`, `sampler`, `uint`, `case`, ...) gets `_ember` added | `Expected identifier or Semicolon, found Sampling(Sample)` | probe only |

Every built-in and game shader needs exactly T1, T2, T4, T5, T6, T7.

**Where this belongs in the engine.** The spike rewrites the finished
ES 1.00 text because it may not touch `ember-servers`. In the engine,
T1, T2, T4, T5, T7 and T8 are not a rewrite at all: `ShaderCode` already
knows the parameters and writes the prelude, so a `glsl450(target)`
beside `glsl(target)` would write the 4.50 prelude directly. Only T6, T9,
T10 and T11 touch the game's own lines, and all four are word
replacements. The 16 `looks.rs` strings can go through the same rewrite
or be written by hand in WGSL; both work.

## Uniforms

The header the rewrite writes for `grade` (three parameters and a
`sampler2D`):

```glsl
#version 450
layout(location = 0) in vec2 ember_uv;
layout(location = 1) in vec4 ember_color;
layout(location = 0) out vec4 ember_frag_color;
#define gl_FragColor ember_frag_color
layout(set = 1, binding = 0) uniform EmberUniforms { vec4 ember_bounds; vec4 ember_texel; vec4 ember_info; vec4 lut_size; float strength; float saturation; vec3 tint; };
layout(set = 1, binding = 1) uniform texture2D Texture_t; layout(set = 1, binding = 2) uniform sampler Texture_s;
#define Texture Texture_t, Texture_s
layout(set = 1, binding = 3) uniform texture2D lut_t; layout(set = 1, binding = 4) uniform sampler lut_s;
#define lut lut_t, lut_s
vec4 ember_tex2D(texture2D t, sampler s, vec2 at) { return textureLod(sampler2D(t, s), at, 0.0); }
vec4 ember_tex2D(texture2D t, sampler s, vec2 at, float bias) { return textureLod(sampler2D(t, s), at, 0.0); }
```

What naga's module gives, read on the CPU with no GPU (`reflect()` in
`src/main.rs`: about 40 lines over `module.global_variables` and
`module.types`):

```
uniform block `EmberUniforms` (group 1 binding 0), 96 bytes:
  offset   0  size 16  ember_bounds           vec4<f32>
  offset  16  size 16  ember_texel            vec4<f32>
  offset  32  size 16  ember_info             vec4<f32>
  offset  48  size 16  lut_size               vec4<f32>
  offset  64  size  4  strength               f32
  offset  68  size  4  saturation             f32
  offset  80  size 12  tint                   vec3<f32>
texture `Texture_t` (group 1 binding 1)
sampler `Texture_s` (group 1 binding 2)
texture `lut_t` (group 1 binding 3)
sampler `lut_s` (group 1 binding 4)
```

And a probe with every kind of parameter (float, vec3, bool, sampler2D,
int, vec2, vec4), 128 bytes: `amount` 48, `tint` 64, `ember_bool_on` 76
(i32), `mask_size` 80, `count` 96 (i32), `offset` 104, `edge` 112.

So: **yes, reflection gives enough.** Name, offset, size and type of each
member, the block's size, and the group and binding of the block, each
texture and each sampler. A backend fills one byte buffer from the
engine's name → value list. Notes:

- The padding is real (a `vec3` starts on a multiple of 16, a `vec2` of
  8): the backend must use the offsets, not pack the values.
- The offsets are the same in the WGSL read back, for every shader
  (step 5 above). WGSL's rules and std140 agree for floats, ints and
  vectors, which is all a parameter can be.
- A bool parameter is the member `ember_bool_<name>`, an `i32`; an int is
  an `i32`. The macroquad backend already sends both as `i32`.
- `<name>_size` of a picture is an ordinary `vec4` in the block.
- All parameters stay in the block when unused (GL drops unused
  uniforms; here the layout never changes with the code).
- The vertex shader's `Model` and `Projection` are a block of their own
  (128 bytes). The spike put it in group 0 and the fragment's things in
  group 1; that choice is the backend's.

## Combined samplers

`uniform sampler2D x` comes out as two WGSL bindings:

```wgsl
@group(1) @binding(3) var lut_t: texture_2d<f32>;
@group(1) @binding(4) var lut_s: sampler;
```

- The engine's `pick()` and the built-ins' helpers that read a parameter
  (`lut_at` in `grade`, `colour_at` in `palette_swap`) work: they name the
  sampler as a global.
- A game helper that **takes** a sampler (`vec4 read(sampler2D s, vec2 at)`),
  called with a parameter and from a second helper: works, with T9. In
  WGSL it is `fn read_(s_t: texture_2d<f32>, s_s: sampler, at: vec2<f32>)`.
- A sampler given to a macro of the game's: works. Given to a macro that
  gives it to another macro: does not (the limit above).
- `texture2D(s, at, bias)`: works.
- Not rewritten (the rewrite notes them): `texture2DProj`, `texture2DLod`,
  `textureCube`. `ShaderCode` already refuses any sampler but `sampler2D`.
- A pair per picture is two bindings each. One shared sampler for all
  pictures would halve that; a backend choice.

## Error lines

Mistakes put into a copy of `tint.eshader`; the message is naga's, the
line mapped back to the file (rewritten line, minus the header's lines,
minus `ShaderCode::lines_before`, minus one when a `#define` was put in):

| mistake | on line | mapped message | right line? |
|---|---|---|---|
| unknown identifier | 6 | `shaders/tint.eshader:6: Unknown variable: UVV` | yes |
| unknown function | 7 | `shaders/tint.eshader:7: Unknown function 'sine'` | yes |
| `vec3 rgb = c * tint;` (a vec4) | 5 | `shaders/tint.eshader:5: Function [4] 'fragment' is invalid: The type of [19] doesn't match the type stored in [20] (at `c * tint`)` | yes |
| `return k + LOCAL;` from a vec4 function | 4 | `shaders/tint.eshader:4: Function [4] 'fragment' is invalid: The `return` expression Some([20]) does not match the declared return type Some([1]) (at `k + LOCAL`)` | yes |
| missing return | 3 | `shaders/tint.eshader:3: ... The `return` expression None does not match the declared return type Some([1])` | yes (the function's line) |
| missing `;` | 4 | `shaders/tint.eshader:5: Expected Comma or Semicolon, found Identifier("c")` | the next line, as GL drivers say too |
| missing `}` | 7 | `shaders/tint.eshader: Expected Semicolon, found LeftBrace` | no line (it is found in the engine's `main()`) |
| `pick(UV, 1.0)` | 2 | `shaders/tint.eshader:2: Unknown function 'pick'` | yes, a misleading message |
| mistake in a macro's argument | 4 | `shaders/tint.eshader:4: Unknown variable: cc` | yes |
| `c.rgb *= 2;` (an error in ES 1.00) | 3 | none: it translated | **not caught** |

So: **the location works**, on every platform, with no GPU, in under a
millisecond a shader. Three things to know:

- Parse errors carry one span: the right line.
- Type errors come from the validator. They carry several spans: the
  first is the whole function, the **last** is the expression. Take the
  last. Their words are about naga's inner numbers (`[19]`, `Some([1])`):
  the engine would say its own sentence and quote the source text of the
  span, as the spike does with "(at `c * tint`)".
- naga reads GLSL 4.50, which allows what ES 1.00 refuses (an int where a
  float is wanted, `float x = 1;`). A shader that passes naga can still
  fail in WebGL on the macroquad backend. As a check before the GL
  driver's it is a gain; it cannot replace the driver's check for the GL
  backend.

## Preprocessor

naga's preprocessor (`pp-rs`) handled all of this, verified by probes:
`#define` with arguments, macros that use macros, `#ifdef`, `#else`,
`#ifndef`, `#if defined(A) && !defined(B)`, `#undef`, the prelude's
macros (`UV`, `COLOR`, `TIME`, `PIXEL_SIZE`, `SIZE`), the engine's
`#ifdef EMBER_MULTIPLY` / `EMBER_SCREEN`, the rewrite's own macros, and
`#extension GL_OES_standard_derivatives : enable` (accepted).

- `GL_ES` and `GL_FRAGMENT_PRECISION_HIGH` are **not defined**: a shader
  with `#ifdef GL_ES` takes the other branch than it does on WebGL. Giving
  `GL_ES` in naga's `Options::defines` makes it take the ES branch
  (verified). The backend should pass it.
- A `uniform` inside `#ifdef` is lifted out of it into the block (works
  when the `#ifdef` is true; the block has the member either way).
- Not tried: `#line`, `#pragma`, `#error`, `__LINE__`, `__VERSION__`
  (it would say 450), `##`.

## Language features

Tried and **working** with no step of their own: `for` with constant
bounds, `break`, `continue`, nested loops, return inside a loop; local
arrays written and read by a loop index; structs and their constructors;
`out` and `inout` parameters; a function declared before it is defined;
two functions of one name; `mat2` / `mat3` built, multiplied, a column
written (`m[2] = ...`, also `model[3] = ...` in `VERTEX_PLACED`); `?:`;
`discard`; `mod` (written out as `x - y * floor(x / y)`, GLSL's meaning),
`inversesqrt`, `atan(y, x)`, `pow`, `exp2`, `sign`, `reflect`,
`distance`, `fract`, `smoothstep`, `lessThan` / `any` / `all` / `not`;
`dFdx` / `dFdy` / `fwidth`; `gl_FragCoord`; `int(x)` / `float(i)` / int
division; swizzle writes (`c.rg = c.gr`); global `const`, a global that
is written (`LOCAL` is one), several names in one declaration; a
`vec4(position, 1)` with an int; precision qualifiers on locals and
return types and the `precision` line.

Names that are WGSL keywords (`loop`, `fn`, `let`, `var`, `type`,
`filter`, `target`, `select`, `override`, `ptr`, `f32`): naga's WGSL
writer renames them itself (`loop_`, `var_`, ...). A game's own `round()`,
`trunc()`, `transpose()` (missing from ES 1.00, present in 4.50): the
game's is used. A variable called `texture`, `input`, `output`: fine.

**What does not go through**, the exact list hit:

| what | fixable in the rewrite? |
|---|---|
| a precision qualifier on a function parameter | yes: T10 (done) |
| a `sampler2D` uniform or parameter | yes: T5, T9 (done) |
| a `bool` uniform | yes: T8 (done) |
| a name that is a keyword of 4.50 (`sample`, `smooth`, ...) | yes: T11 (done for the words in naga's lexer; type words such as `mat2x3`, `texture1D`, `image2D` are not in the spike's list) |
| a sampler passed through two nested macros | no, with the macro approach |
| `texture2DProj`, `texture2DLod`, `textureCube` | yes, more helpers like T6; not done |
| a sampler in a struct, an array of samplers, a sampler copied to a local | not tried; ES 1.00 forbids most of it |
| matrix parameters | `ShaderCode` has none. naga's source has an error for `matCx2` in a uniform block (its text names wgpu issue 4375; not run here), so `mat2` parameters would need care if ever added |
| the game's own `varying` | no |

## Sampling and control flow (check this in a browser)

WGSL makes it an error to take an implicit-level sample (`textureSample`,
and `dFdx` / `fwidth`) where control flow depends on a value that differs
from pixel to pixel. `crt` does exactly that: it returns early on
`LOCAL`, then calls `pick()`.

What the spike ran:

- naga's validator, all flags on, **accepts** every shader with
  `texture()`, `crt` included.
- It also accepts a hand-written WGSL `textureSample` inside
  `if (uv.x > 0.5)` on a fragment input. As I remember the WGSL
  specification, that is the textbook case of the error. So naga's check
  is weaker than the specification's, and its "ok" says nothing about
  Chrome here.

What was **not** run: Chrome's compiler (Tint), which wgpu's WebGPU
backend hands the WGSL to. I expect it to refuse `crt` with `texture()`.

`uniformity-check.html` (beside this file) is ready for that check: it
compiles three of the spike's WGSL outputs with `createShaderModule` and
prints each one's errors: `crt` with `textureSample`, `crt` with
`textureSampleLevel`, `flash` with `textureSample`. It needs a browser
with WebGPU and a secure origin (localhost). I tried it in the desktop
app's preview pane: that pane has no `navigator.gpu`, so there is no
answer yet. The Chromium set-up of `spikes/web-wgpu-luau` could open it.

The way round it is in the rewrite and costs nothing: write `texture2D`
as `textureLod(.., 0.0)` (WGSL `textureSampleLevel`), which has no such
rule. That is right as long as the engine's textures have no mip levels.
The spike runs both ways; both pass naga. The `target/out/` files are the
`textureLod` ones. A game that uses `dFdx` / `fwidth` inside an `if` on a
varying would still meet the rule on the web; WGSL's
`diagnostic(off, derivative_uniformity);` line exists in naga's source,
not tried here.

## Vertex side

All three vertex shaders translate. `shader::VERTEX` becomes:

```wgsl
@vertex
fn main(@location(0) position: vec3<f32>, @location(1) texcoord: vec2<f32>, @location(2) color0_: vec4<f32>) -> VertexOutput
```

with `ember_color = color0 / vec4(255f)` kept. What the wgpu side must
decide (not designed here, and not run against wgpu):

- **The colour.** The shader wants a `vec4<f32>` holding 0 to 255. As I
  remember wgpu, a `Uint8x4` attribute must be a `vec4<u32>` in the
  shader and a `Unorm8x4` one arrives as 0 to 1. So either the buffer is
  `Unorm8x4` and the `/ 255.0` goes (the vertex shader then differs from
  GL's), or the input becomes `uvec4` and is converted (one more rewrite
  step), or the colour is sent as four floats (16 bytes, not 4). The
  vertex shaders are the engine's own, never a game's, so writing them
  for wgpu by hand is also cheap.
- **Locations** are the order of declaration: position 0, texcoord 1,
  color0 2, and `normal` 3 in `VERTEX_PLACED` (which carries each
  sprite's move). The vertex buffer layout must match.
- **Varyings** are matched by name between the two stages, then given
  numbers. `DEFAULT_FRAGMENT` declares `color` before `uv` and its vertex
  shader the other way round: matching by order would cross them.
- `Model` and `Projection` are one 128-byte block.

## Conventions the translation touches

- `gl_FragCoord` translates to WGSL's `@builtin(position)`, whose y runs
  down from the top; GL's runs up from the bottom. A shader that reads
  `gl_FragCoord.y` sees the other direction (and `dFdy` the other sign).
  No engine shader reads it; the engine's `UV` and `LOCAL` are not
  touched by the translation.
- Nothing else: UV direction in layers and premultiplied alpha are
  values the backend sends, as now.

## Surprises

- It passed at the first run but for one shader; the GLSL front end
  covers more than its "440 (partial), 450, 460" note suggests.
- naga keeps `lowp` / `highp` on locals and the `precision` line, so most
  ES 1.00 text needs no clean-up; only a parameter's qualifier breaks.
- Validation errors carry the expression's span, but last in the list.
- naga's uniformity check lets through what the specification forbids.

## Not verified

- No GPU and no wgpu in this spike: the WGSL was accepted by naga, not
  drawn. Whether the pictures match GL's is for the wgpu spike.
- Chrome / Firefox WGSL compilers (the control-flow rule above).
- wgpu's vertex format rules (from memory).
- Whether wgpu can take the GLSL 4.50 directly (it has had a `glsl`
  feature); if so the WGSL step is only needed where wgpu wants WGSL.
- Phones: nothing here depends on the platform, but nothing was run on
  one.

## Files

- `src/rewrite.rs`: the rewrite (T1 to T11).
- `src/main.rs`: the pipeline, the shader sets, reflection.
- `src/probes.rs`: the feature probes, the mistakes, the extra checks.
- `report.md`: the program's full output for this run.
- `uniformity-check.html`: the browser check that is still to run.
- `target/out/` (not in git): every GLSL 4.50 input and WGSL output.
