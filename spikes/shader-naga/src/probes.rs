//! Small `.eshader`s that each try one thing: language features, the
//! preprocessor, samplers passed around, mistakes and where naga says
//! they are, and the uniform layout.

use crate::rewrite::{Link, Sampling};
use crate::{eshader_once, flat, raw_glsl, raw_wgsl, reflect_text, save_out};

/// `(name, what it tries, source)`. All are valid GLSL ES 1.00 unless the
/// name says otherwise.
const FEATURES: &[(&str, &str, &str)] = &[
    (
        "bool_int_uniforms",
        "bool and int parameters",
        "uniform bool on = true;
uniform int count = 3;
uniform float amount = 0.5;
vec4 fragment() {
    vec4 c = pick(UV);
    if (on && count > 2) { c.rgb *= amount; }
    return c;
}",
    ),
    (
        "sampler_param",
        "a helper that takes a sampler2D, called with a parameter and with a second helper",
        "uniform sampler2D mask;
uniform sampler2D other;
vec4 read(sampler2D s, vec2 at) { return texture2D(s, at); }
vec4 twice(sampler2D s, vec2 at) { return read(s, at) + read(s, at + PIXEL_SIZE); }
vec4 fragment() {
    return pick(UV) * twice(mask, UV).a * read(other, UV * other_size.zw).r;
}",
    ),
    (
        "sampler_through_macro",
        "a sampler parameter given to a macro of the game's",
        "uniform sampler2D mask;
#define READ(s, at) texture2D(s, at)
vec4 fragment() { return pick(UV) * READ(mask, UV).a; }",
    ),
    (
        "sampler_through_two_macros",
        "a sampler parameter given to a macro that gives it to another macro",
        "uniform sampler2D mask;
#define READ(s, at) texture2D(s, at)
#define ALPHA(s) READ(s, UV).a
vec4 fragment() { return pick(UV) * ALPHA(mask); }",
    ),
    (
        "texture2d_bias",
        "texture2D with a bias",
        "uniform sampler2D mask;
vec4 fragment() { return pick(UV) * texture2D(mask, UV, -1.0).a; }",
    ),
    (
        "macros",
        "#define with arguments, nested macros, #ifdef / #else / #if defined() / #undef",
        "#define SQ(x) ((x) * (x))
#define LERP(a, b, t) mix(a, b, clamp(t, 0.0, 1.0))
#define TWO_PI 6.2831853
#define WAVE(p) sin(SQ(p) * TWO_PI + TIME)
#define FANCY
uniform float amount = 0.5;
vec4 fragment() {
    vec4 c = pick(UV);
#ifdef FANCY
    c.rgb = LERP(c.rgb, vec3(WAVE(LOCAL.x)), amount);
#else
    c.rgb = vec3(0.0);
#endif
#if defined(FANCY) && !defined(PLAIN)
    c.a *= SQ(amount);
#endif
#undef FANCY
#ifndef FANCY
    c.rgb += 0.0;
#endif
    return c;
}",
    ),
    (
        "gl_es_ifdef",
        "#ifdef GL_ES (true on WebGL and phones; what does naga see?)",
        "vec4 fragment() {
#ifdef GL_ES
    return pick(UV);
#else
    return vec4(1.0, 0.0, 1.0, 1.0);
#endif
}",
    ),
    (
        "loops",
        "for with a constant bound, break, continue, nested loops, early return in a loop",
        "uniform float radius = 2.0;
vec4 fragment() {
    vec4 sum = vec4(0.0);
    float n = 0.0;
    for (int y = -2; y <= 2; y++) {
        for (int x = -2; x <= 2; x++) {
            if (abs(float(x)) > radius) { continue; }
            if (float(y) > radius) { break; }
            sum += pick(UV + vec2(float(x), float(y)) * PIXEL_SIZE);
            n += 1.0;
        }
    }
    for (int i = 0; i < 4; i++) {
        if (sum.a > 3.0) { return sum; }
    }
    return sum / max(n, 1.0);
}",
    ),
    (
        "derivatives",
        "dFdx / dFdy / fwidth with the ES 1.00 extension line",
        "#extension GL_OES_standard_derivatives : enable
vec4 fragment() {
    vec4 c = pick(UV);
    float w = fwidth(LOCAL.x) + abs(dFdx(LOCAL.y)) + abs(dFdy(LOCAL.y));
    return vec4(c.rgb, c.a * smoothstep(0.0, w, 0.5));
}",
    ),
    (
        "matrices",
        "mat2 / mat3 built, multiplied, a column written",
        "uniform float angle = 0.5;
vec4 fragment() {
    float s = sin(angle);
    float c = cos(angle);
    mat2 turn = mat2(c, s, -s, c);
    vec2 p = turn * (LOCAL - 0.5) + 0.5;
    mat3 m = mat3(1.0);
    m[2] = vec3(p, 1.0);
    vec3 q = m * vec3(0.0, 0.0, 1.0);
    return pick(uv_at(q.xy));
}",
    ),
    (
        "structs_out_params",
        "a struct, out and inout parameters, a function declared before it is defined",
        "struct Wave { float amp; vec2 dir; };
float height(Wave w, vec2 p);
void split(vec4 c, out vec3 rgb, out float a) { rgb = c.rgb; a = c.a; }
void darken(inout vec3 rgb, float k) { rgb *= k; }
vec4 fragment() {
    Wave w = Wave(0.5, vec2(1.0, 0.0));
    vec3 rgb;
    float a;
    split(pick(UV), rgb, a);
    darken(rgb, height(w, LOCAL));
    return vec4(rgb, a);
}
float height(Wave w, vec2 p) { return 0.5 + w.amp * sin(dot(w.dir, p) * 6.28); }",
    ),
    (
        "ternary_discard",
        "?: and discard",
        "uniform float cut = 0.5;
vec4 fragment() {
    vec4 c = pick(UV);
    if (c.a < cut) { discard; }
    float k = LOCAL.x > 0.5 ? 1.0 : 0.5;
    return c * k;
}",
    ),
    (
        "arrays",
        "a local array filled by hand and read in a loop (ES 1.00 has no array constructor)",
        "vec4 fragment() {
    float w[3];
    w[0] = 0.25; w[1] = 0.5; w[2] = 0.25;
    vec4 sum = vec4(0.0);
    for (int i = 0; i < 3; i++) {
        sum += pick(UV + vec2(float(i - 1), 0.0) * PIXEL_SIZE) * w[i];
    }
    return sum;
}",
    ),
    (
        "builtin_functions",
        "mod, inversesqrt, atan(y, x), pow, exp2, sign, reflect, length, normalize, distance, fract, smoothstep, bvec functions",
        "vec4 fragment() {
    vec2 p = LOCAL - 0.5;
    float a = atan(p.y, p.x) + atan(p.x);
    float r = length(p) * inversesqrt(max(dot(p, p), 0.0001));
    float m = mod(a, 0.5) + mod(TIME, 2.0);
    vec2 n = normalize(p + 0.001);
    vec2 refl = reflect(p, n);
    float d = distance(p, refl) + sign(p.x) + pow(abs(p.y), 1.5) + exp2(r) + fract(m);
    bvec2 b = lessThan(p, vec2(0.0));
    float k = (any(b) && !all(b)) ? 1.0 : 0.5;
    bvec2 nb = not(b);
    vec3 v = mod(vec3(a, r, m), vec3(1.0)) + mod(vec3(d), 2.0);
    return pick(UV) * smoothstep(0.0, 1.0, k * v.x) * (nb.x ? 1.0 : 0.9);
}",
    ),
    (
        "int_math",
        "int and float kept apart, as ES 1.00 wants: int(x), float(i), int division",
        "uniform int steps = 4;
vec4 fragment() {
    int i = int(floor(LOCAL.x * float(steps)));
    int half_ = i / 2;
    float f = float(half_ * 2) / float(steps);
    return pick(UV) * f;
}",
    ),
    (
        "swizzles",
        "swizzle writes and compound assignment",
        "vec4 fragment() {
    vec4 c = pick(UV);
    c.rg = c.gr;
    c.rgb *= 0.5;
    c.a += 0.1;
    c.xy = c.yx * 2.0;
    return c.bgra;
}",
    ),
    (
        "globals_consts",
        "a global const, a global that is written, several names in one declaration",
        "const float PI = 3.14159265;
const vec3 LUMA = vec3(0.299, 0.587, 0.114);
float shade = 1.0;
void dim() { shade *= 0.5; }
vec4 fragment() {
    float a = 1.0, b = 2.0;
    dim();
    vec4 c = pick(UV);
    return vec4(vec3(dot(c.rgb, LUMA)) * shade * sin(PI * a / b), c.a);
}",
    ),
    (
        "frag_coord",
        "gl_FragCoord",
        "vec4 fragment() {
    float checker = mod(floor(gl_FragCoord.x) + floor(gl_FragCoord.y), 2.0);
    return pick(UV) * (0.5 + 0.5 * checker);
}",
    ),
    (
        "overloads",
        "two functions of one name",
        "float lum(vec3 c) { return dot(c, vec3(0.299, 0.587, 0.114)); }
float lum(vec4 c) { return lum(c.rgb) * c.a; }
vec4 fragment() { vec4 c = pick(UV); return vec4(vec3(lum(c) + lum(c.rgb)), c.a); }",
    ),
    (
        "vec3_layout",
        "vec3 and float parameters mixed (the block's padding)",
        "uniform vec3 a = vec3(1.0, 0.0, 0.0);
uniform float b = 1.0;
uniform vec3 c = vec3(0.0, 1.0, 0.0);
uniform vec2 d = vec2(1.0, 1.0);
uniform float e = 1.0;
vec4 fragment() { return pick(UV) * vec4(a * b + c * e, d.x * d.y); }",
    ),
    (
        "wgsl_keyword_names",
        "names that are WGSL keywords or builtins: loop, fn, let, var, type, filter, target, select, override, ptr, f32",
        "float select(float fn, float let) { return fn * let; }
vec4 fragment() {
    float loop = 1.0;
    float var = 2.0;
    float type = 0.5;
    float filter = 1.0;
    float target = 1.0;
    float override = 1.0;
    float ptr = 1.0;
    float f32 = 1.0;
    return pick(UV) * select(loop, var) * type * filter * target * override * ptr * f32;
}",
    ),
    (
        "names_new_in_450: sample",
        "a variable called `sample` (a keyword of GLSL 4.50, free in ES 1.00)",
        "vec4 fragment() { vec4 sample = pick(UV); return sample; }",
    ),
    (
        "names_new_in_450: texture",
        "a variable called `texture` (a function of GLSL 4.50)",
        "vec4 fragment() { vec4 texture = pick(UV); return texture; }",
    ),
    (
        "names_new_in_450: input/output/flat/smooth/patch/uint",
        "variables called input, output, uint (reserved or keywords later, free in ES 1.00)",
        "vec4 fragment() { float input = 1.0; float output = input; return pick(UV) * output; }",
    ),
    (
        "names_new_in_450: flat",
        "a variable called `flat`",
        "vec4 fragment() { float flat = 1.0; return pick(UV) * flat; }",
    ),
    (
        "user_round",
        "the game defines round() itself (ES 1.00 has none; 4.50 has)",
        "float round(float x) { return floor(x + 0.5); }
vec4 fragment() { return pick(UV) * round(LOCAL.x); }",
    ),
    (
        "user_trunc_mat_inverse",
        "the game defines trunc() and transpose() itself",
        "float trunc(float x) { return x < 0.0 ? ceil(x) : floor(x); }
mat2 transpose(mat2 m) { return mat2(m[0][0], m[1][0], m[0][1], m[1][1]); }
vec4 fragment() { mat2 m = transpose(mat2(1.0)); return pick(UV) * trunc(LOCAL.x * 2.0) * m[0][0]; }",
    ),
    (
        "precision_everywhere",
        "precision qualifiers on locals, parameters, return types, and a precision line",
        "precision mediump float;
lowp vec4 tone(highp vec2 p, mediump float k) { lowp vec4 c = pick(p); return c * k; }
vec4 fragment() { highp float k = 0.5; return tone(UV, k); }",
    ),
    (
        "uniform_in_ifdef",
        "a uniform inside #ifdef (the rewrite lifts it out of the #ifdef)",
        "#define EXTRA
#ifdef EXTRA
uniform float extra = 1.0;
#endif
vec4 fragment() { return pick(UV) * extra; }",
    ),
    (
        "not_es100: implicit_int_to_float",
        "NOT valid ES 1.00 (`float x = 1;`): does naga's 4.50 let it through?",
        "vec4 fragment() { float x = 1; return pick(UV) * x; }",
    ),
    (
        "sampling_in_branch",
        "pick() inside an if on a varying (control flow that is not uniform)",
        "vec4 fragment() {
    if (LOCAL.x > 0.5) { return pick(UV); }
    return pick(UV + PIXEL_SIZE);
}",
    ),
    (
        "names_new_in_450: smooth, shared, buffer, layout, sampler, uint, case",
        "variables with those names (keywords or types of 4.50, free in ES 1.00)",
        "vec4 fragment() {
    float smooth = 1.0; float shared = 1.0; float buffer = 1.0; float layout = 1.0;
    float sampler = 1.0; float uint = 1.0; float case = 1.0;
    return pick(UV) * smooth * shared * buffer * layout * sampler * uint * case;
}",
    ),
    (
        "user_varying",
        "the game declares its own varying (the vertex shader does not write it)",
        "varying vec2 extra_uv;
vec4 fragment() { return pick(extra_uv); }",
    ),
    (
        "uniform_array",
        "an array uniform (ShaderCode refuses it before naga sees it)",
        "uniform float weights[3];
vec4 fragment() { return pick(UV) * weights[0]; }",
    ),
];

/// Mistakes a game makes: `(name, the line the mistake is on, source)`.
const MISTAKES: &[(&str, u32, &str)] = &[
    (
        "unknown identifier",
        6,
        "// A custom material.
uniform vec4 tint = vec4(0.4, 0.8, 1.0, 1.0); // the colour it takes
uniform float speed = 3.0;

vec4 fragment() {
    vec4 c = pick(UVV);
    float k = 0.5 + 0.5 * sin(TIME * speed);
    return vec4(mix(c.rgb, c.rgb * tint.rgb, k), c.a);
}",
    ),
    (
        "unknown function",
        7,
        "// A custom material.
uniform vec4 tint = vec4(0.4, 0.8, 1.0, 1.0);
uniform float speed = 3.0;

vec4 fragment() {
    vec4 c = pick(UV);
    float k = 0.5 + 0.5 * sine(TIME * speed);
    return vec4(mix(c.rgb, c.rgb * tint.rgb, k), c.a);
}",
    ),
    (
        "type mismatch (vec3 = vec4)",
        5,
        "uniform vec4 tint = vec4(0.4, 0.8, 1.0, 1.0);

vec4 fragment() {
    vec4 c = pick(UV);
    vec3 rgb = c * tint;
    return vec4(rgb, c.a);
}",
    ),
    (
        "type mismatch (float + vec2 returned as vec4)",
        4,
        "vec4 fragment() {
    vec4 c = pick(UV);
    float k = 0.5;
    return k + LOCAL;
}",
    ),
    (
        "missing return",
        3,
        "uniform float amount = 0.5;

vec4 fragment() {
    vec4 c = pick(UV);
    c.rgb *= amount;
}",
    ),
    (
        "syntax error (missing semicolon)",
        4,
        "uniform float amount = 0.5;

vec4 fragment() {
    vec4 c = pick(UV)
    c.rgb *= amount;
    return c;
}",
    ),
    (
        "syntax error (missing closing brace)",
        7,
        "uniform float amount = 0.5;

vec4 fragment() {
    vec4 c = pick(UV);
    if (amount > 0.5) {
        c.rgb *= amount;
    return c;
}",
    ),
    (
        "wrong argument count",
        2,
        "vec4 fragment() {
    return pick(UV, 1.0);
}",
    ),
    (
        "int where a float is wanted (an error in ES 1.00)",
        3,
        "vec4 fragment() {
    vec4 c = pick(UV);
    c.rgb *= 2;
    return c;
}",
    ),
    (
        "mistake inside a macro's use",
        4,
        "#define HALF(x) ((x) * 0.5)
vec4 fragment() {
    vec4 c = pick(UV);
    return HALF(cc);
}",
    ),
];

pub fn run(link: &Link) {
    println!("\n## Feature probes\n");
    println!("Each is a small `.eshader` through the same path (picture variant).\n");
    println!("| probe | tries | texture() | textureLod | steps | note |");
    println!("|---|---|---|---|---|---|");
    let mut passed = [0usize; 2];
    for (name, what, source) in FEATURES {
        let mut cells = Vec::new();
        let mut steps = String::new();
        let mut note = String::new();
        for (n, sampling) in [Sampling::Implicit, Sampling::Level0].into_iter().enumerate() {
            match eshader_once(name, source, sampling, link) {
                Err(e) => {
                    cells.push("refused".to_string());
                    note = format!("ShaderCode::parse: {e}");
                }
                Ok((rw, result)) => {
                    steps = rw
                        .steps
                        .iter()
                        .map(|s| s.code())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let mut notes = rw.notes.clone();
                    match result {
                        Ok((_, wgsl)) => {
                            passed[n] += 1;
                            cells.push("ok".to_string());
                            if sampling == Sampling::Level0 {
                                let stem: String = name
                                    .chars()
                                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                                    .collect();
                                save_out(&format!("probe_{stem}.glsl"), &rw.text);
                                save_out(&format!("probe_{stem}.wgsl"), &wgsl);
                            }
                        }
                        Err((message, line, phase)) => {
                            cells.push("FAIL".to_string());
                            notes.push(format!(
                                "{phase}{}: {}",
                                line.map(|l| format!(", file line {l}")).unwrap_or_default(),
                                flat(&message)
                            ));
                        }
                    }
                    let joined = notes.join("; ");
                    if !note.contains(&joined) {
                        if !note.is_empty() {
                            note.push_str(" // ");
                        }
                        note.push_str(&joined);
                    }
                }
            }
        }
        println!(
            "| {name} | {what} | {} | {} | {steps} | {} |",
            cells[0],
            cells[1],
            note.replace('|', "\\|")
        );
    }
    println!(
        "\n{} of {} pass with texture(), {} with textureLod.",
        passed[0],
        FEATURES.len(),
        passed[1]
    );

    println!("\n## Mistakes and where naga says they are\n");
    println!("| mistake | on line | naga says (mapped to the file) | phase | line right? |");
    println!("|---|---|---|---|---|");
    for (name, expected, source) in MISTAKES {
        let label = "shaders/tint.eshader";
        match eshader_once(label, source, Sampling::Level0, link) {
            Err(e) => println!("| {name} | {expected} | ShaderCode::parse: {e} | parse | - |"),
            Ok((_, Ok(_))) => println!("| {name} | {expected} | (no error: it translated) | - | NO |"),
            Ok((_, Err((message, line, phase)))) => {
                let at = line.map(|l| format!("{label}:{l}: ")).unwrap_or_else(|| format!("{label}: "));
                println!(
                    "| {name} | {expected} | `{at}{}` | {phase} | {} |",
                    flat(&message).replace('|', "\\|"),
                    match line {
                        Some(l) if l == *expected => "yes".to_string(),
                        Some(l) => format!("no ({l})"),
                        None => "no line".to_string(),
                    }
                );
            }
        }
    }

    println!("\n## Uniform layout and reflection\n");
    for (name, source) in [
        ("grade (built in)", ember_servers::shader::Builtin::Grade.source()),
        (
            "probe: every kind of parameter",
            "uniform float amount = 0.5;
uniform vec3 tint = vec3(1.0, 0.5, 0.2);
uniform bool on = true;
uniform sampler2D mask;
uniform int count = 3;
uniform vec2 offset = vec2(1.0, 2.0);
uniform vec4 edge = vec4(1.0);
vec4 fragment() {
    vec4 c = pick(UV + offset * PIXEL_SIZE);
    if (on && count > 2) { c.rgb = mix(c.rgb, tint, amount); }
    return c * edge * texture2D(mask, LOCAL * mask_size.xy * mask_size.zw).a;
}",
        ),
    ] {
        println!("### {name}\n");
        match eshader_once(name, source, Sampling::Level0, link) {
            Ok((rw, Ok((module, wgsl)))) => {
                println!("The rewrite's header (GLSL 450):\n\n```glsl");
                for line in rw.text.lines().take(rw.added_lines as usize + 1) {
                    println!("{line}");
                }
                println!("```\n\nWhat naga's module says (read from `naga::Module`, no GPU):\n\n```\n{}```", reflect_text(&module));
                println!("\nThe WGSL's declarations:\n\n```wgsl");
                for line in wgsl.lines() {
                    if line.starts_with("fn ") {
                        break;
                    }
                    println!("{line}");
                }
                println!("```\n");
            }
            Ok((_, Err((message, _, phase)))) => println!("FAIL {phase}: {message}\n"),
            Err(e) => println!("refused: {e}\n"),
        }
    }
}

/// Each construct the rewrite changes, given to naga as it is: what naga
/// says is why the step exists. `(step, vertex stage, GLSL)`.
const WHY: &[(&str, bool, &str)] = &[
    ("T1 `#version 100`", false, "#version 100\nvoid main() {}"),
    (
        "T2 `varying`",
        false,
        "#version 450\nvarying vec2 uv;\nlayout(location = 0) out vec4 o;\nvoid main() { o = vec4(uv, 0.0, 1.0); }",
    ),
    (
        "T3 `attribute`",
        true,
        "#version 450\nattribute vec3 position;\nvoid main() { gl_Position = vec4(position, 1.0); }",
    ),
    (
        "T4 a loose `uniform vec4`",
        false,
        "#version 450\nuniform vec4 tint;\nlayout(location = 0) out vec4 o;\nvoid main() { o = tint; }",
    ),
    (
        "T4 a loose `uniform vec4` given a binding (one binding per uniform)",
        false,
        "#version 450\nlayout(set = 0, binding = 0) uniform vec4 tint;\nlayout(location = 0) out vec4 o;\nvoid main() { o = tint; }",
    ),
    (
        "T5 `uniform sampler2D` (with a binding)",
        false,
        "#version 450\nlayout(set = 0, binding = 0) uniform sampler2D tex;\nlayout(location = 0) in vec2 uv;\nlayout(location = 0) out vec4 o;\nvoid main() { o = texture(tex, uv); }",
    ),
    (
        "T6 `texture2D()`",
        false,
        "#version 450\nlayout(set = 0, binding = 0) uniform texture2D t;\nlayout(set = 0, binding = 1) uniform sampler s;\nlayout(location = 0) in vec2 uv;\nlayout(location = 0) out vec4 o;\nvoid main() { o = texture2D(sampler2D(t, s), uv); }",
    ),
    (
        "T7 `gl_FragColor`",
        false,
        "#version 450\nvoid main() { gl_FragColor = vec4(1.0); }",
    ),
    (
        "T8 a `bool` in the uniform block",
        false,
        "#version 450\nlayout(set = 0, binding = 0) uniform Block { bool on; };\nlayout(location = 0) out vec4 o;\nvoid main() { o = on ? vec4(1.0) : vec4(0.0); }",
    ),
    (
        "T9 a `sampler2D` parameter",
        false,
        "#version 450\nlayout(location = 0) out vec4 o;\nvec4 read(sampler2D s, vec2 at) { return texture(s, at); }\nvoid main() { o = vec4(1.0); }",
    ),
    (
        "T10 a precision qualifier on a parameter",
        false,
        "#version 450\nlayout(location = 0) out vec4 o;\nfloat half_of(highp float x) { return x * 0.5; }\nvoid main() { o = vec4(half_of(1.0)); }",
    ),
    (
        "T10 precision qualifiers elsewhere (a line, a local, a return type): no step needed",
        false,
        "#version 450\nprecision mediump float;\nlayout(location = 0) out vec4 o;\nlowp float half_of(float x) { highp float y = x * 0.5; return y; }\nvoid main() { o = vec4(half_of(1.0)); }",
    ),
    (
        "T11 a variable called `sample`",
        false,
        "#version 450\nlayout(location = 0) out vec4 o;\nvoid main() { float sample = 1.0; o = vec4(sample); }",
    ),
];

const WGSL_HEAD: &str = "@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
";

pub fn extra() {
    println!("\n## Why each step: the construct given to naga as it is\n");
    println!("| construct | naga says |");
    println!("|---|---|");
    for (name, vertex, glsl) in WHY {
        let said = match raw_glsl(glsl, *vertex, &[]) {
            Ok(_) => "accepted".to_string(),
            Err(e) => flat(&e),
        };
        println!("| {name} | {} |", said.replace('|', "\\|"));
    }

    println!("\n## `GL_ES` and naga's preprocessor\n");
    let glsl = "#version 450
layout(location = 0) out vec4 o;
void main() {
#ifdef GL_ES
    o = vec4(0.25);
#else
    o = vec4(0.75);
#endif
}";
    for (what, defines) in [
        ("no defines given", &[][..]),
        ("`GL_ES` given in `Options::defines`", &[("GL_ES", "1")][..]),
    ] {
        let branch = match raw_glsl(glsl, false, defines) {
            Ok(wgsl) if wgsl.contains("0.25") => "the `#ifdef GL_ES` branch".to_string(),
            Ok(wgsl) if wgsl.contains("0.75") => "the `#else` branch".to_string(),
            Ok(_) => "?".to_string(),
            Err(e) => e,
        };
        println!("- {what}: {branch}");
    }

    println!("\n## Sampling where control flow is not uniform (naga's own check)\n");
    let cases = [
        (
            "textureSample inside `if` on a fragment input",
            format!("{WGSL_HEAD}@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {{
    if (uv.x > 0.5) {{ return textureSample(t, s, uv); }}
    return vec4(0.0);
}}"),
        ),
        (
            "the same, the input first copied to a `var<private>` (what naga writes for GLSL)",
            format!("{WGSL_HEAD}var<private> uv_1: vec2<f32>;
fn main_1() -> vec4<f32> {{
    let u = uv_1;
    if (u.x > 0.5) {{ return textureSample(t, s, u); }}
    return vec4(0.0);
}}
@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {{
    uv_1 = uv;
    return main_1();
}}"),
        ),
        (
            "textureSampleLevel(.., 0.0) inside `if` on a fragment input",
            format!("{WGSL_HEAD}@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {{
    if (uv.x > 0.5) {{ return textureSampleLevel(t, s, uv, 0.0); }}
    return vec4(0.0);
}}"),
        ),
    ];
    println!("| WGSL | naga's validator (all flags) |");
    println!("|---|---|");
    for (name, wgsl) in cases {
        let said = match raw_wgsl(&wgsl) {
            Ok(()) => "accepted".to_string(),
            Err(e) => flat(&e),
        };
        println!("| {name} | {} |", said.replace('|', "\\|"));
    }
}
