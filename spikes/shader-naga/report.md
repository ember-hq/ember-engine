# shader-naga spike: report

naga 31.0.1 (pinned in Cargo.toml)

## The `.eshader` vertex shader (`shader::VERTEX`)

ok, steps T1 T2 T3 T4

```
uniform block `EmberUniforms` (group 0 binding 0), 128 bytes:
  offset   0  size 64  Model                  mat4x4<f32>
  offset  64  size 64  Projection             mat4x4<f32>
entry point `main` (Vertex):
  in  position       vec3<f32>  location 0
  in  texcoord       vec2<f32>  location 1
  in  color0         vec4<f32>  location 2
  out ember_uv       vec2<f32>  location 0
  out ember_color    vec4<f32>  location 1
  out gl_Position    vec4<f32>  builtin Position { invariant: false }
```

```wgsl
struct EmberUniforms {
    Model: mat4x4<f32>,
    Projection: mat4x4<f32>,
}

struct VertexOutput {
    @location(0) ember_uv: vec2<f32>,
    @location(1) ember_color: vec4<f32>,
    @builtin(position) gl_Position: vec4<f32>,
}

var<private> position_1: vec3<f32>;
var<private> texcoord_1: vec2<f32>;
var<private> color0_1: vec4<f32>;
var<private> ember_uv: vec2<f32>;
var<private> ember_color: vec4<f32>;
@group(0) @binding(0)
var<uniform> global: EmberUniforms;
var<private> gl_Position: vec4<f32>;

fn main_1() {
    let _e10 = global.Projection;
    let _e11 = global.Model;
    let _e13 = position_1;
    gl_Position = ((_e10 * _e11) * vec4<f32>(_e13.x, _e13.y, _e13.z, 1f));
    let _e21 = color0_1;
    ember_color = (_e21 / vec4(255f));
    let _e25 = texcoord_1;
    ember_uv = _e25;
    return;
}

@vertex
fn main(@location(0) position: vec3<f32>, @location(1) texcoord: vec2<f32>, @location(2) color0_: vec4<f32>) -> VertexOutput {
    position_1 = position;
    texcoord_1 = texcoord;
    color0_1 = color0_;
    main_1();
    let _e21 = ember_uv;
    let _e23 = ember_color;
    let _e25 = gl_Position;
    return VertexOutput(_e21, _e23, _e25);
}
```

## Built-in and game shaders

13 built in, 1 found in the repository: crates/ember-player/webcheck/shaders/tint.eshader

### texture2D as texture() (implicit level): 84 of 84 pass

| shader | result | steps | note |
|---|---|---|---|
| (all) | ok | | |

Whole shaders (all 6 variants pass): 14 of 14

84 translations (rewrite, GLSL in, validate, WGSL out, WGSL in, validate) in 63.2 ms, 0.75 ms each, release build

### texture2D as textureLod(.., 0.0): 84 of 84 pass

| shader | result | steps | note |
|---|---|---|---|
| (all) | ok | | |

Whole shaders (all 6 variants pass): 14 of 14

84 translations (rewrite, GLSL in, validate, WGSL out, WGSL in, validate) in 66.6 ms, 0.79 ms each, release build

Steps per shader (picture variant):

- outline [picture]: T1 T2 T4 T5 T6 T7
- flash [picture]: T1 T2 T4 T5 T6 T7
- dissolve [picture]: T1 T2 T4 T5 T6 T7
- water [picture]: T1 T2 T4 T5 T6 T7
- crt [picture]: T1 T2 T4 T5 T6 T7
- grade [picture]: T1 T2 T4 T5 T6 T7
- dither [picture]: T1 T2 T4 T5 T6 T7
- grain [picture]: T1 T2 T4 T5 T6 T7
- edges [picture]: T1 T2 T4 T5 T6 T7
- palette_swap [picture]: T1 T2 T4 T5 T6 T7
- sway [picture]: T1 T2 T4 T5 T6 T7
- whiteout [picture]: T1 T2 T4 T5 T6 T7
- frost [picture]: T1 T2 T4 T5 T6 T7
- crates/ember-player/webcheck/shaders/tint.eshader [picture]: T1 T2 T4 T5 T6 T7

## The macroquad backend's internal programs (looks.rs)

16 string constants read from looks.rs: VERTEX, VERTEX_AT, VERTEX_PLACED, DEFAULT_FRAGMENT, PLAIN, MULTIPLY, UNLIT, SCREEN, THROUGH, PENUMBRA, NORMAL_WRITE, RELIEF, ADD_LIT, THROUGH_LIT, OPAQUE, SPRITE_FX

### internal programs, texture() (implicit level): 24 of 24 pass

| shader | result | steps | note |
|---|---|---|---|
| (all) | ok | | |

### internal programs, textureLod(.., 0.0): 24 of 24 pass

| shader | result | steps | note |
|---|---|---|---|
| Add / LayerAlpha / ShadowMask: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Add / LayerAlpha / ShadowMask: fragment (Add / LayerAlpha / ShadowMask) | ok | T1 T2 T5 T6 T7 |  |
| Multiply: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Multiply: fragment (Multiply) | ok | T1 T2 T5 T6 T7 T10 |  |
| Unlit: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Unlit: fragment (Unlit) | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| Screen: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Screen: fragment (Screen) | ok | T1 T2 T5 T6 T7 T10 |  |
| Through: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Through: fragment (Through) | ok | T1 T2 T5 T6 T7 T10 |  |
| Penumbra: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Penumbra: fragment (Penumbra) | ok | T1 T2 T5 T6 T7 T10 |  |
| NormalWrite: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| NormalWrite: fragment (NormalWrite) | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| AddLit: vertex (VERTEX_AT) | ok | T1 T2 T3 T4 |  |
| AddLit: fragment (AddLit) | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| ThroughLit: vertex (VERTEX_AT) | ok | T1 T2 T3 T4 |  |
| ThroughLit: fragment (ThroughLit) | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| Opaque: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| Opaque: fragment (Opaque) | ok | T1 T2 T5 T6 T7 |  |
| SpriteFx: vertex (VERTEX) | ok | T1 T2 T3 T4 |  |
| SpriteFx: fragment (SpriteFx) | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| Placed: vertex (VERTEX_PLACED) | ok | T1 T2 T3 T4 |  |
| Placed: fragment (Placed) | ok | T1 T2 T5 T6 T7 |  |

## Feature probes

Each is a small `.eshader` through the same path (picture variant).

| probe | tries | texture() | textureLod | steps | note |
|---|---|---|---|---|---|
| bool_int_uniforms | bool and int parameters | ok | ok | T1 T2 T4 T5 T6 T7 T8 |  |
| sampler_param | a helper that takes a sampler2D, called with a parameter and with a second helper | ok | ok | T1 T2 T4 T5 T6 T7 T9 |  |
| sampler_through_macro | a sampler parameter given to a macro of the game's | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| sampler_through_two_macros | a sampler parameter given to a macro that gives it to another macro | FAIL | FAIL | T1 T2 T4 T5 T6 T7 | glsl parse, file line 3: TooManyDefineArguments \| Expected LeftParen, integer literal, float literal or bool literal, found Dot |
| texture2d_bias | texture2D with a bias | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| macros | #define with arguments, nested macros, #ifdef / #else / #if defined() / #undef | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| gl_es_ifdef | #ifdef GL_ES (true on WebGL and phones; what does naga see?) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| loops | for with a constant bound, break, continue, nested loops, early return in a loop | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| derivatives | dFdx / dFdy / fwidth with the ES 1.00 extension line | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| matrices | mat2 / mat3 built, multiplied, a column written | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| structs_out_params | a struct, out and inout parameters, a function declared before it is defined | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| ternary_discard | ?: and discard | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| arrays | a local array filled by hand and read in a loop (ES 1.00 has no array constructor) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| builtin_functions | mod, inversesqrt, atan(y, x), pow, exp2, sign, reflect, length, normalize, distance, fract, smoothstep, bvec functions | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| int_math | int and float kept apart, as ES 1.00 wants: int(x), float(i), int division | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| swizzles | swizzle writes and compound assignment | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| globals_consts | a global const, a global that is written, several names in one declaration | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| frag_coord | gl_FragCoord | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| overloads | two functions of one name | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| vec3_layout | vec3 and float parameters mixed (the block's padding) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| wgsl_keyword_names | names that are WGSL keywords or builtins: loop, fn, let, var, type, filter, target, select, override, ptr, f32 | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| names_new_in_450: sample | a variable called `sample` (a keyword of GLSL 4.50, free in ES 1.00) | ok | ok | T1 T2 T4 T5 T6 T7 T11 |  |
| names_new_in_450: texture | a variable called `texture` (a function of GLSL 4.50) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| names_new_in_450: input/output/flat/smooth/patch/uint | variables called input, output, uint (reserved or keywords later, free in ES 1.00) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| names_new_in_450: flat | a variable called `flat` | FAIL | FAIL | T1 T2 T4 T5 T6 T7 | glsl parse, file line 1: Expected identifier or Semicolon, found Interpolation(Flat) |
| user_round | the game defines round() itself (ES 1.00 has none; 4.50 has) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| user_trunc_mat_inverse | the game defines trunc() and transpose() itself | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| precision_everywhere | precision qualifiers on locals, parameters, return types, and a precision line | ok | ok | T1 T2 T4 T5 T6 T7 T10 |  |
| uniform_in_ifdef | a uniform inside #ifdef (the rewrite lifts it out of the #ifdef) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| not_es100: implicit_int_to_float | NOT valid ES 1.00 (`float x = 1;`): does naga's 4.50 let it through? | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| sampling_in_branch | pick() inside an if on a varying (control flow that is not uniform) | ok | ok | T1 T2 T4 T5 T6 T7 |  |
| names_new_in_450: smooth, shared, buffer, layout, sampler, uint, case | variables with those names (keywords or types of 4.50, free in ES 1.00) | ok | ok | T1 T2 T4 T5 T6 T7 T11 |  |
| user_varying | the game declares its own varying (the vertex shader does not write it) | FAIL | FAIL | T1 T2 T4 T5 T6 T7 | varying `extra_uv` is not written by the vertex shader; glsl parse, file line 2: Unknown variable: extra_uv |
| uniform_array | an array uniform (ShaderCode refuses it before naga sees it) | refused | refused |  | ShaderCode::parse: uniform_array:1: `weights[3]` is not a name a parameter can have |

30 of 34 pass with texture(), 30 with textureLod.

## Mistakes and where naga says they are

| mistake | on line | naga says (mapped to the file) | phase | line right? |
|---|---|---|---|---|
| unknown identifier | 6 | `shaders/tint.eshader:6: Unknown variable: UVV` | glsl parse | yes |
| unknown function | 7 | `shaders/tint.eshader:7: Unknown function 'sine'` | glsl parse | yes |
| type mismatch (vec3 = vec4) | 5 | `shaders/tint.eshader:5: Function [4] 'fragment' is invalid: The type of [19] doesn't match the type stored in [20] (at `c * tint`)` | validate | yes |
| type mismatch (float + vec2 returned as vec4) | 4 | `shaders/tint.eshader:4: Function [4] 'fragment' is invalid: The `return` expression Some([20]) does not match the declared return type Some([1]) (at `k + LOCAL`)` | validate | yes |
| missing return | 3 | `shaders/tint.eshader:3: Function [4] 'fragment' is invalid: The `return` expression None does not match the declared return type Some([1])` | validate | yes |
| syntax error (missing semicolon) | 4 | `shaders/tint.eshader:5: Expected Comma or Semicolon, found Identifier("c")` | glsl parse | no (5) |
| syntax error (missing closing brace) | 7 | `shaders/tint.eshader: Expected Semicolon, found LeftBrace` | glsl parse | no line |
| wrong argument count | 2 | `shaders/tint.eshader:2: Unknown function 'pick'` | glsl parse | yes |
| int where a float is wanted (an error in ES 1.00) | 3 | (no error: it translated) | - | NO |
| mistake inside a macro's use | 4 | `shaders/tint.eshader:4: Unknown variable: cc` | glsl parse | yes |

## Uniform layout and reflection

### grade (built in)

The rewrite's header (GLSL 450):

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

What naga's module says (read from `naga::Module`, no GPU):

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
entry point `main` (Fragment):
  in  ember_uv       vec2<f32>  location 0
  in  ember_color    vec4<f32>  location 1
  out ember_frag_color vec4<f32>  location 0
```

The WGSL's declarations:

```wgsl
struct EmberUniforms {
    ember_bounds: vec4<f32>,
    ember_texel: vec4<f32>,
    ember_info: vec4<f32>,
    lut_size: vec4<f32>,
    strength: f32,
    saturation: f32,
    tint: vec3<f32>,
}

struct FragmentOutput {
    @location(0) ember_frag_color: vec4<f32>,
}

var<private> ember_uv_1: vec2<f32>;
var<private> ember_color_1: vec4<f32>;
var<private> ember_frag_color: vec4<f32>;
@group(1) @binding(0)
var<uniform> global: EmberUniforms;
@group(1) @binding(1)
var Texture_t: texture_2d<f32>;
@group(1) @binding(2)
var Texture_s: sampler;
@group(1) @binding(3)
var lut_t: texture_2d<f32>;
@group(1) @binding(4)
var lut_s: sampler;
var<private> LOCAL: vec2<f32>;

```

### probe: every kind of parameter

The rewrite's header (GLSL 450):

```glsl
#version 450
layout(location = 0) in vec2 ember_uv;
layout(location = 1) in vec4 ember_color;
layout(location = 0) out vec4 ember_frag_color;
#define gl_FragColor ember_frag_color
layout(set = 1, binding = 0) uniform EmberUniforms { vec4 ember_bounds; vec4 ember_texel; vec4 ember_info; float amount; vec3 tint; int ember_bool_on; vec4 mask_size; int count; vec2 offset; vec4 edge; };
#define on (ember_bool_on != 0)
layout(set = 1, binding = 1) uniform texture2D Texture_t; layout(set = 1, binding = 2) uniform sampler Texture_s;
#define Texture Texture_t, Texture_s
layout(set = 1, binding = 3) uniform texture2D mask_t; layout(set = 1, binding = 4) uniform sampler mask_s;
#define mask mask_t, mask_s
vec4 ember_tex2D(texture2D t, sampler s, vec2 at) { return textureLod(sampler2D(t, s), at, 0.0); }
vec4 ember_tex2D(texture2D t, sampler s, vec2 at, float bias) { return textureLod(sampler2D(t, s), at, 0.0); }
```

What naga's module says (read from `naga::Module`, no GPU):

```
uniform block `EmberUniforms` (group 1 binding 0), 128 bytes:
  offset   0  size 16  ember_bounds           vec4<f32>
  offset  16  size 16  ember_texel            vec4<f32>
  offset  32  size 16  ember_info             vec4<f32>
  offset  48  size  4  amount                 f32
  offset  64  size 12  tint                   vec3<f32>
  offset  76  size  4  ember_bool_on          i32
  offset  80  size 16  mask_size              vec4<f32>
  offset  96  size  4  count                  i32
  offset 104  size  8  offset                 vec2<f32>
  offset 112  size 16  edge                   vec4<f32>
texture `Texture_t` (group 1 binding 1)
sampler `Texture_s` (group 1 binding 2)
texture `mask_t` (group 1 binding 3)
sampler `mask_s` (group 1 binding 4)
entry point `main` (Fragment):
  in  ember_uv       vec2<f32>  location 0
  in  ember_color    vec4<f32>  location 1
  out ember_frag_color vec4<f32>  location 0
```

The WGSL's declarations:

```wgsl
struct EmberUniforms {
    ember_bounds: vec4<f32>,
    ember_texel: vec4<f32>,
    ember_info: vec4<f32>,
    amount: f32,
    tint: vec3<f32>,
    ember_bool_on: i32,
    mask_size: vec4<f32>,
    count: i32,
    offset: vec2<f32>,
    edge: vec4<f32>,
}

struct FragmentOutput {
    @location(0) ember_frag_color: vec4<f32>,
}

var<private> ember_uv_1: vec2<f32>;
var<private> ember_color_1: vec4<f32>;
var<private> ember_frag_color: vec4<f32>;
@group(1) @binding(0)
var<uniform> global: EmberUniforms;
@group(1) @binding(1)
var Texture_t: texture_2d<f32>;
@group(1) @binding(2)
var Texture_s: sampler;
@group(1) @binding(3)
var mask_t: texture_2d<f32>;
@group(1) @binding(4)
var mask_s: sampler;
var<private> LOCAL: vec2<f32>;

```


## Why each step: the construct given to naga as it is

| construct | naga says |
|---|---|
| T1 `#version 100` | glsl parse: Invalid version: 100 |
| T2 `varying` | glsl parse: Expected end of file, found Identifier("varying") |
| T3 `attribute` | glsl parse: Expected end of file, found Identifier("attribute") |
| T4 a loose `uniform vec4` | glsl parse: uniform/buffer blocks require layout(binding=X) |
| T4 a loose `uniform vec4` given a binding (one binding per uniform) | accepted |
| T5 `uniform sampler2D` (with a binding) | glsl parse: Not implemented: variable qualifier |
| T6 `texture2D()` | glsl parse: Constructor: Too many arguments |
| T7 `gl_FragColor` | glsl parse: Unknown variable: gl_FragColor |
| T8 a `bool` in the uniform block | validate: Global variable [0] '' is invalid: Alignment requirements for address space Uniform are not met by [0]: The type is not host-shareable |
| T9 a `sampler2D` parameter | glsl parse: Expected RightParen, found Identifier("sampler2D") |
| T10 a precision qualifier on a parameter | glsl parse: Expected RightParen, found PrecisionQualifier(High) |
| T10 precision qualifiers elsewhere (a line, a local, a return type): no step needed | accepted |
| T11 a variable called `sample` | glsl parse: Expected identifier or Semicolon, found Sampling(Sample) |

## `GL_ES` and naga's preprocessor

- no defines given: the `#else` branch
- `GL_ES` given in `Options::defines`: the `#ifdef GL_ES` branch

## Sampling where control flow is not uniform (naga's own check)

| WGSL | naga's validator (all flags) |
|---|---|
| textureSample inside `if` on a fragment input | accepted |
| the same, the input first copied to a `var<private>` (what naga writes for GLSL) | accepted |
| textureSampleLevel(.., 0.0) inside `if` on a fragment input | accepted |
