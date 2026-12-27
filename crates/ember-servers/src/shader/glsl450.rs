//! The second form of a shader (ADR-138): the same `.eshader`, written
//! out as GLSL 4.50 for a backend that takes its shaders through naga
//! (wgpu).
//!
//! The game's code is GLSL ES 1.00 and stays so. Most of the difference
//! is in the lines the engine writes itself: the parameters gathered in
//! one uniform block, each picture as a texture and a sampler, the
//! colour as a declared output. Four things touch the game's own lines,
//! all of them one word for another, so every line stays where it was:
//!
//! - `texture2D(` becomes a call of the engine's `ember_tex2D`, which
//!   always reads the first mip level (a browser's WebGPU refuses the
//!   other kind after an early `return`);
//! - a function's `sampler2D s` parameter becomes a texture and a
//!   sampler, and `s` inside that function a macro for both of them;
//! - `lowp`, `mediump` and `highp` go, but in a `precision` line;
//! - a name that GLSL ES 1.00 leaves free and 4.50 does not (`sample`,
//!   `buffer`, `uint`, `mat2x3`...) gets `_ember` after it.

use super::{ParamKind, ShaderCode, ShaderTarget, ShaderVariant, VARIANT_END};
use std::borrow::Cow;
use std::fmt::Write as _;

/// The bind group (`set`) of everything a shader's fragment stage reads.
/// Group 0 is the backend's own (the view, the vertex stage).
pub const GROUP: u32 = 1;

/// The binding of the uniform block, in [`GROUP`].
pub const BLOCK_BINDING: u32 = 0;

/// The bindings `(texture, sampler)` of a picture, in [`GROUP`]: 0 is
/// the picture being drawn (or the screen), 1 the shader's first
/// `sampler2D` parameter, and so on.
pub fn picture_bindings(index: usize) -> (u32, u32) {
    let at = index as u32 * 2;
    (at + 1, at + 2)
}

impl ShaderCode {
    /// The names in the uniform block, in order: the engine's three,
    /// then each parameter (a picture gives its `<name>_size`). All are
    /// there whether the code reads them or not.
    pub fn block_names(&self) -> Vec<String> {
        let mut names: Vec<String> = super::ENGINE_UNIFORMS
            .iter()
            .map(|n| n.to_string())
            .collect();
        names.extend(self.params.iter().map(|p| match p.kind {
            ParamKind::Image => format!("{}_size", p.name),
            _ => p.name.clone(),
        }));
        names
    }

    /// The lines the engine writes before the code in
    /// [`glsl450`](Self::glsl450).
    /// `pairs` are the names of the code's own `sampler2D` function
    /// parameters (see [`body450`]).
    fn prelude450(&self, target: ShaderTarget, variant: ShaderVariant, pairs: &[String]) -> String {
        let mut out = String::from("#version 450\n");
        out.push_str(variant.line());
        out.push_str(
            "
layout(location = 0) in vec2 ember_uv;
layout(location = 1) in vec4 ember_color;
layout(location = 0) out vec4 ember_frag_color;
",
        );
        let _ = write!(
            out,
            "layout(set = {GROUP}, binding = {BLOCK_BINDING}) uniform EmberUniforms {{ \
             vec4 ember_bounds; vec4 ember_texel; vec4 ember_info;"
        );
        for p in &self.params {
            let name = name450(&p.name);
            let _ = match p.kind {
                ParamKind::Image => write!(out, " vec4 {name}_size;"),
                // A bool cannot sit in a uniform block: it is an int.
                ParamKind::Bool => write!(out, " int ember_bool_{name};"),
                kind => write!(out, " {} {name};", kind.glsl()),
            };
        }
        out.push_str(" };\n");
        let picture = |out: &mut String, index: usize, name: &str| {
            let (t, s) = picture_bindings(index);
            let _ = writeln!(
                out,
                "layout(set = {GROUP}, binding = {t}) uniform texture2D {name}_t; \
                 layout(set = {GROUP}, binding = {s}) uniform sampler {name}_s;"
            );
        };
        picture(&mut out, 0, "ember_picture");
        // The name the older form gives the drawn picture.
        let drawn = match target {
            ShaderTarget::Picture => "Texture",
            ShaderTarget::Screen => "_ScreenTexture",
        };
        let _ = writeln!(out, "#define {drawn} ember_picture_t, ember_picture_s");
        let mut index = 0;
        for p in &self.params {
            let name = name450(&p.name);
            match p.kind {
                ParamKind::Image => {
                    index += 1;
                    picture(&mut out, index, &name);
                    // The code writes the picture's name; the two halves
                    // travel together.
                    let _ = writeln!(out, "#define {name} {name}_t, {name}_s");
                }
                ParamKind::Bool => {
                    let _ = writeln!(out, "#define {name} (ember_bool_{name} != 0)");
                }
                _ => {}
            }
        }
        for name in pairs {
            let _ = writeln!(out, "#define ember_pair_{name} {name}_t, {name}_s");
        }
        // The screen is opaque (see `ShaderCode::prelude`).
        let opaque = match target {
            ShaderTarget::Picture => "",
            ShaderTarget::Screen => " c.a = inside.x * inside.y;",
        };
        let _ = write!(
            out,
            "vec4 ember_tex2D(texture2D t, sampler s, vec2 at) {{ return textureLod(sampler2D(t, s), at, 0.0); }}
vec4 ember_tex2D(texture2D t, sampler s, vec2 at, float bias) {{ return textureLod(sampler2D(t, s), at, 0.0); }}
#define UV ember_uv
#define COLOR ember_color
#define TIME ember_info.x
#define PIXEL_SIZE ember_texel.xy
#define SIZE ember_texel.zw
vec2 LOCAL;
vec4 pick(vec2 at) {{
    vec2 lo = min(ember_bounds.xy, ember_bounds.zw);
    vec2 hi = max(ember_bounds.xy, ember_bounds.zw);
    vec2 inside = step(lo, at) * step(at, hi);
    vec4 c = ember_tex2D(ember_picture_t, ember_picture_s, at) * (inside.x * inside.y);{opaque}
    if (ember_info.y > 0.5) {{ c.rgb /= max(c.a, 0.0001); }}
    return c * COLOR;
}}
vec2 uv_at(vec2 local) {{ return mix(ember_bounds.xy, ember_bounds.zw, local); }}
"
        );
        out
    }

    /// How many lines the engine writes before the file's first in
    /// [`glsl450`](Self::glsl450). It depends on the code, not on the
    /// target or the variant.
    pub fn lines_before_450(&self) -> u32 {
        let (_, pairs) = body450(&self.body, &self.param_lines);
        self.prelude450(ShaderTarget::Picture, ShaderVariant::Plain, &pairs)
            .lines()
            .count() as u32
    }

    /// The whole fragment shader as GLSL 4.50, for naga. It draws what
    /// [`glsl_for`](Self::glsl_for) draws; the file's lines are in the
    /// same order, [`lines_before_450`](Self::lines_before_450) further
    /// down.
    pub fn glsl450(&self, target: ShaderTarget, variant: ShaderVariant) -> String {
        let (body, pairs) = body450(&self.body, &self.param_lines);
        let mut out = self.prelude450(target, variant, &pairs);
        out.push_str(&body);
        out.push_str(
            "void main() {
    LOCAL = (ember_uv - ember_bounds.xy) / (ember_bounds.zw - ember_bounds.xy);
    vec4 c = fragment();
",
        );
        out.push_str(VARIANT_END);
        out.push_str("    ember_frag_color = c;\n}\n");
        out
    }
}

/// `name` as GLSL 4.50 can take it.
fn name450(name: &str) -> Cow<'_, str> {
    if newer_word(name) {
        Cow::Owned(format!("{name}_ember"))
    } else {
        Cow::Borrowed(name)
    }
}

/// A word of the second form as the file wrote it: the reverse of the
/// word changes, for a message.
#[cfg(feature = "naga")]
pub(super) fn written(word: &str) -> &str {
    if word == "ember_tex2D" {
        return "texture2D";
    }
    let word = word.strip_prefix("ember_pair_").unwrap_or(word);
    match word.strip_suffix("_ember") {
        Some(name) if newer_word(name) => name,
        _ => word,
    }
}

/// A word naga's GLSL reader takes for a keyword or a type, and that
/// GLSL ES 1.00 neither uses nor reserves: a game may have called a
/// variable or a function so. (`flat`, `double`, `switch` and the like
/// are reserved in ES 1.00 too: a GL driver refuses them already.)
fn newer_word(word: &str) -> bool {
    if matches!(
        word,
        "layout"
            | "buffer"
            | "shared"
            | "noperspective"
            | "smooth"
            | "centroid"
            | "sample"
            | "restrict"
            | "readonly"
            | "writeonly"
            | "case"
            | "uint"
            | "float16_t"
            | "sampler"
            | "samplerShadow"
    ) {
        return true;
    }
    let size = |s: &str| matches!(s, "2" | "3" | "4");
    // uvec3, f16vec2 (vec, bvec and ivec are ES 1.00's own).
    for kind in ["u", "f16"] {
        if let Some(n) = word.strip_prefix(kind).and_then(|w| w.strip_prefix("vec")) {
            return size(n);
        }
    }
    // mat2x3, f16mat3 (mat2, mat3 and mat4 are ES 1.00's own).
    if let Some((kind, shape)) = word.split_once("mat") {
        let not_square = shape
            .split_once('x')
            .is_some_and(|(c, r)| size(c) && size(r));
        match kind {
            "" => return not_square,
            "f16" => return not_square || size(shape),
            _ => {}
        }
    }
    // texture2DArray, itexture3D, image2D. `texture2D` is ES 1.00's own
    // and has its own step; `textureCube` too, and no shader has a cube.
    if matches!(word, "texture2D" | "textureCube") {
        return false;
    }
    let shaped = |w: &str| {
        w.strip_prefix("texture")
            .or_else(|| w.strip_prefix("image"))
            .is_some_and(|shape| {
                matches!(
                    shape,
                    "1D" | "1DArray"
                        | "2D"
                        | "2DArray"
                        | "2DMS"
                        | "2DMSArray"
                        | "3D"
                        | "Cube"
                        | "CubeArray"
                )
            })
    };
    shaped(word) || word.strip_prefix(['i', 'u']).is_some_and(shaped)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    /// One character of punctuation, or a number.
    Other,
    Space,
    Comment,
    /// A `#...` line, without its newline.
    Directive,
}

/// `src` cut into pieces that put together give `src` again.
fn pieces(src: &str) -> Vec<(Kind, &str)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let start = i;
        let c = b[i];
        let kind = if c.is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                line_start |= b[i] == b'\n';
                i += 1;
            }
            out.push((Kind::Space, &src[start..i]));
            continue;
        } else if c == b'#' && line_start {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            Kind::Directive
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            Kind::Comment
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(b.len());
            Kind::Comment
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            Kind::Word
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            Kind::Other
        } else {
            i += 1;
            while !src.is_char_boundary(i) {
                i += 1;
            }
            Kind::Other
        };
        line_start = false;
        out.push((kind, &src[start..i]));
    }
    out
}

/// The game's code for GLSL 4.50: the parameters' lines empty (they are
/// in the block), and the four word changes of this module. Line for
/// line. Also the names of its functions' `sampler2D` parameters: inside
/// such a function the name is written `ember_pair_<name>`, a macro the
/// prelude defines for the texture and the sampler, so the pair is still
/// one argument when the code hands it to a macro of its own.
fn body450(body: &str, param_lines: &[u32]) -> (String, Vec<String>) {
    let mut code = String::with_capacity(body.len());
    for (i, line) in body.lines().enumerate() {
        if !param_lines.contains(&(i as u32)) {
            code.push_str(line);
        }
        code.push('\n');
    }
    let toks = pieces(&code);
    let is_code = |k: Kind| !matches!(k, Kind::Space | Kind::Comment);
    let next_code = |from: usize| (from..toks.len()).find(|&i| is_code(toks[i].0));
    let mut out = String::with_capacity(code.len() + 64);
    let (mut depth, mut parens) = (0i32, 0i32);
    // The sampler parameters of the function being read, and of the one
    // whose body we are in.
    let mut coming: Vec<&str> = Vec::new();
    let mut here: Vec<&str> = Vec::new();
    let mut pairs: Vec<String> = Vec::new();
    let mut last_code = "";
    let mut skip = None;
    for (i, &(kind, text)) in toks.iter().enumerate() {
        if skip == Some(i) {
            skip = None;
            continue;
        }
        let before = last_code;
        if is_code(kind) {
            last_code = text;
        }
        match kind {
            Kind::Other => {
                match text {
                    "{" => {
                        if depth == 0 {
                            here = std::mem::take(&mut coming);
                        }
                        depth += 1;
                    }
                    "}" => {
                        depth -= 1;
                        if depth == 0 {
                            here.clear();
                        }
                    }
                    "(" => parens += 1,
                    ")" => parens -= 1,
                    // A declaration with no body.
                    ";" if depth == 0 => coming.clear(),
                    _ => {}
                }
                out.push_str(text);
            }
            Kind::Word => {
                let next = next_code(i + 1);
                if matches!(text, "lowp" | "mediump" | "highp") {
                    if before == "precision" {
                        out.push_str(text);
                    }
                } else if text == "texture2D" && next.is_some_and(|k| toks[k].1 == "(") {
                    out.push_str("ember_tex2D");
                } else if text == "sampler2D" && depth == 0 && parens > 0 {
                    match next.filter(|&k| toks[k].0 == Kind::Word) {
                        Some(k) => {
                            let name = name450(toks[k].1);
                            let _ = write!(out, "texture2D {name}_t, sampler {name}_s");
                            coming.push(toks[k].1);
                            if !pairs.iter().any(|p| *p == name) {
                                pairs.push(name.into_owned());
                            }
                            skip = Some(k);
                        }
                        None => out.push_str(text),
                    }
                } else if depth > 0 && here.contains(&text) {
                    let _ = write!(out, "ember_pair_{}", name450(text));
                } else {
                    out.push_str(&name450(text));
                }
            }
            // A macro's body may read a picture: `#define READ(s, at)
            // texture2D(s, at)`.
            Kind::Directive if text[1..].trim_start().starts_with("define") => {
                out.push('#');
                for (kind, piece) in pieces(&text[1..]) {
                    if kind == Kind::Word && piece == "texture2D" {
                        out.push_str("ember_tex2D");
                    } else {
                        out.push_str(piece);
                    }
                }
            }
            _ => out.push_str(text),
        }
    }
    (out, pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::Builtin;

    fn code(text: &str) -> ShaderCode {
        ShaderCode::parse("test.eshader", text).unwrap()
    }

    #[test]
    fn the_files_lines_stay_in_order_after_the_engines() {
        let text = "uniform float speed = 2.0;\n\
                    uniform sampler2D mask;\n\
                    vec4 fragment() {\n    return pick(UV) * speed;\n}\n";
        let code = code(text);
        let out = code.glsl450(ShaderTarget::Picture, ShaderVariant::Plain);
        let lines: Vec<&str> = out.lines().collect();
        let first = code.lines_before_450() as usize;
        // The parameters are in the block, their lines empty.
        assert_eq!(lines[first], "");
        assert_eq!(lines[first + 1], "");
        assert_eq!(lines[first + 2], "vec4 fragment() {");
        assert_eq!(lines[first + 3], "    return pick(UV) * speed;");
        for variant in ShaderVariant::ALL {
            for target in [ShaderTarget::Picture, ShaderTarget::Screen] {
                let out = code.glsl450(target, variant);
                assert_eq!(out.lines().nth(first + 2), Some("vec4 fragment() {"));
            }
        }
    }

    #[test]
    fn the_older_form_keeps_its_lines_for_every_variant() {
        let code = code("vec4 fragment() {\n    return pick(UV);\n}\n");
        for target in [ShaderTarget::Picture, ShaderTarget::Screen] {
            let first = ShaderCode::lines_before(target) as usize;
            for variant in ShaderVariant::ALL {
                let out = code.glsl_for(target, variant);
                assert_eq!(out.lines().nth(first), Some("vec4 fragment() {"));
                assert!(out.starts_with("#version 100\n"));
            }
        }
        let multiply = code.glsl_for(ShaderTarget::Picture, ShaderVariant::Multiply);
        assert_eq!(multiply.lines().nth(1), Some("#define EMBER_MULTIPLY"));
    }

    #[test]
    fn parameters_are_in_one_block_in_their_order() {
        let code = code(
            "uniform vec3 tint = vec3(1.0, 1.0, 1.0);\n\
             uniform bool on = true;\n\
             uniform sampler2D mask;\n\
             uniform float amount = 1.0;\n\
             vec4 fragment() { return on ? texture2D(mask, UV) * amount : vec4(tint, 1.0); }\n",
        );
        assert_eq!(
            code.block_names(),
            [
                "ember_bounds",
                "ember_texel",
                "ember_info",
                "tint",
                "on",
                "mask_size",
                "amount"
            ]
        );
        let out = code.glsl450(ShaderTarget::Picture, ShaderVariant::Plain);
        assert!(out.contains(
            "vec4 ember_info; vec3 tint; int ember_bool_on; vec4 mask_size; float amount; };"
        ));
        assert!(out.contains("#define on (ember_bool_on != 0)"));
        assert!(out.contains("binding = 3) uniform texture2D mask_t;"));
        assert!(out.contains("binding = 4) uniform sampler mask_s;"));
        assert!(out.contains("#define mask mask_t, mask_s"));
        assert!(out.contains("ember_tex2D(mask, UV)"));
        assert!(!out.contains("uniform float amount"));
    }

    #[test]
    fn the_words_of_the_games_lines_change_in_place() {
        let body = "#define READ(s, at) texture2D(s, at)\n\
                    lowp vec4 read(sampler2D s, highp vec2 at) {\n\
                    \x20   return texture2D(s, at); // texture2D(s) stays in a comment\n\
                    }\n\
                    precision mediump float;\n\
                    float sample = 1.0; mat2x3 texture2D;\n";
        let (out, pairs) = body450(body, &[]);
        assert_eq!(pairs, ["s"]);
        assert_eq!(
            out,
            "#define READ(s, at) ember_tex2D(s, at)\n\
             \x20vec4 read(texture2D s_t, sampler s_s ,  vec2 at) {\n\
             \x20   return ember_tex2D(ember_pair_s, at); // texture2D(s) stays in a comment\n\
             }\n\
             precision mediump float;\n\
             float sample_ember = 1.0; mat2x3_ember texture2D;\n"
        );
        assert_eq!(out.lines().count(), body.lines().count());
    }

    #[test]
    fn newer_words_are_the_ones_es_leaves_free() {
        for word in [
            "sample",
            "buffer",
            "uint",
            "uvec3",
            "f16vec2",
            "mat2x3",
            "f16mat4",
            "texture3D",
            "itexture2D",
            "image2D",
            "sampler",
        ] {
            assert!(newer_word(word), "{word}");
        }
        for word in [
            "vec3",
            "ivec2",
            "bvec4",
            "mat3",
            "sampler2D",
            "texture2D",
            "textureCube",
            "texture",
            "image",
            "format",
            "matter",
            "uvec",
        ] {
            assert!(!newer_word(word), "{word}");
        }
    }

    #[test]
    fn a_parameter_with_a_newer_name_is_renamed_everywhere() {
        let code = code(
            "uniform float sample = 1.0;\n\
             vec4 fragment() { return pick(UV) * sample; }\n",
        );
        // The engine's name for it stays the game's.
        assert_eq!(code.block_names()[3], "sample");
        let out = code.glsl450(ShaderTarget::Picture, ShaderVariant::Plain);
        assert!(out.contains("float sample_ember; };"));
        assert!(out.contains("pick(UV) * sample_ember;"));
    }

    #[test]
    fn every_built_in_has_both_forms() {
        for builtin in Builtin::ALL {
            let code = builtin.code();
            for target in [ShaderTarget::Picture, ShaderTarget::Screen] {
                for variant in ShaderVariant::ALL {
                    let new = code.glsl450(target, variant);
                    let old = code.glsl_for(target, variant);
                    assert!(new.starts_with("#version 450\n"));
                    // Nothing of the older form is left in the newer.
                    for gone in ["gl_FragColor", "varying", "texture2D(", "highp", "lowp"] {
                        assert!(!new.contains(gone), "{}: {gone}", builtin.name());
                    }
                    assert_eq!(
                        new.lines().count() as u32 - code.lines_before_450(),
                        old.lines().count() as u32 - ShaderCode::lines_before(target),
                        "{}",
                        builtin.name()
                    );
                }
            }
        }
    }
}
