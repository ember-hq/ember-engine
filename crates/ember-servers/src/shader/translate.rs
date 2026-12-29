//! A shader read with no GPU (ADR-138): naga takes the GLSL 4.50 form
//! ([`ShaderCode::glsl450`]), says what is wrong with it at the file's
//! own line, and writes it out as WGSL with the layout of its uniform
//! block.
//!
//! The same check on every system, in well under a millisecond, with no
//! window: `ember-editor check` runs it, and a backend that draws
//! through wgpu compiles what it gives.
//!
//! It reads GLSL 4.50, which allows a little more than the GLSL ES 1.00
//! a `.eshader` is written in (an int where a float is wanted).

use super::{ShaderCode, ShaderError, ShaderTarget, ShaderVariant};
use naga::valid::{Capabilities, ValidationFlags, Validator};

/// A shader as wgpu takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wgsl {
    /// The fragment stage, entry point `main`.
    pub text: String,
    /// Where each value goes in the uniform block.
    pub block: UniformBlock,
}

/// The uniform block of a shader: binding
/// [`BLOCK_BINDING`](super::BLOCK_BINDING) of group
/// [`GROUP`](super::GROUP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniformBlock {
    /// The block's size, in bytes.
    pub size: u32,
    /// One for each of [`ShaderCode::block_names`], in that order.
    pub members: Vec<BlockMember>,
}

/// One value in a [`UniformBlock`]. A `bool` and an `int` are an `i32`,
/// everything else `f32`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMember {
    /// The engine's name for it: a parameter's, `<picture>_size`, or one
    /// of [`ENGINE_UNIFORMS`](super::ENGINE_UNIFORMS).
    pub name: String,
    /// Where it starts, in bytes. There are gaps: use this, do not pack.
    pub offset: u32,
    /// How many bytes it takes.
    pub size: u32,
}

impl UniformBlock {
    /// The member called `name`.
    pub fn member(&self, name: &str) -> Option<&BlockMember> {
        self.members.iter().find(|m| m.name == name)
    }
}

/// Everything on, and no optional capability: what every GPU can do.
fn validator() -> Validator {
    Validator::new(ValidationFlags::all(), Capabilities::empty())
}

impl ShaderCode {
    /// The shader as WGSL, or what is wrong with it: its first error, at
    /// the file's own line when it has one.
    pub fn wgsl(&self, target: ShaderTarget, variant: ShaderVariant) -> Result<Wgsl, ShaderError> {
        let glsl = self.glsl450(target, variant);
        let first = self.lines_before_450();
        let body_lines = self.body.lines().count() as u32;
        let error = |line: Option<u32>, message: String| ShaderError {
            label: self.label.clone(),
            // A line of the engine's own (a `}` the file never closed
            // shows up in the engine's `main`) is no line of the file.
            line: line
                .filter(|n| *n > first && *n <= first + body_lines)
                .map(|n| n - first),
            message,
        };

        let mut options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
        // What a GLSL ES compiler defines: a file's `#ifdef GL_ES` takes
        // the branch it takes there.
        for name in ["GL_ES", "GL_FRAGMENT_PRECISION_HIGH"] {
            options.defines.insert(name.into(), "1".into());
        }
        let module = naga::front::glsl::Frontend::default()
            .parse(&options, &glsl)
            .map_err(|errors| match errors.errors.first() {
                Some(e) => {
                    let line = e.meta.location(&glsl).line_number;
                    if line > first + body_lines {
                        // Found in the engine's own lines after the file.
                        error(None, LEFT_OPEN.into())
                    } else {
                        error(Some(line), parse_message(&e.kind))
                    }
                }
                None => error(None, "does not compile".into()),
            })?;
        let info = validator().validate(&module).map_err(|e| {
            // The first place is the whole function, the last the
            // expression that is wrong.
            let place = e.spans().last().map(|(span, _)| *span);
            let at = place
                .filter(|_| e.spans().len() > 1)
                .and_then(|s| s.to_range())
                .and_then(|r| glsl.get(r))
                .map(str::trim);
            // The last cause says the most (the first: "function
            // `fragment` is invalid").
            let mut cause: &dyn std::error::Error = e.as_inner();
            while let Some(inner) = cause.source() {
                cause = inner;
            }
            error(
                place.map(|s| s.location(&glsl).line_number),
                type_message(&cause.to_string(), at),
            )
        })?;
        let text =
            naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
                .map_err(|e| error(None, format!("cannot be written as WGSL: {e}")))?;
        let block = self.block_of(&module).ok_or_else(|| {
            error(
                None,
                "its uniform block is not as the engine wrote it".into(),
            )
        })?;
        Ok(Wgsl { text, block })
    }

    /// The layout naga gives the uniform block, under the engine's names.
    fn block_of(&self, module: &naga::Module) -> Option<UniformBlock> {
        let names = self.block_names();
        let (members, size) = module
            .global_variables
            .iter()
            .filter(|(_, var)| var.space == naga::AddressSpace::Uniform)
            .find_map(|(_, var)| match &module.types[var.ty].inner {
                naga::TypeInner::Struct { members, span } => Some((members, *span)),
                _ => None,
            })?;
        if members.len() != names.len() {
            return None;
        }
        let members = names
            .into_iter()
            .zip(members)
            .map(|(name, m)| BlockMember {
                name,
                offset: m.offset,
                size: module.types[m.ty].inner.size(module.to_ctx()),
            })
            .collect();
        Some(UniformBlock { size, members })
    }
}

/// What is said when the mistake is only found after the file's last
/// line.
const LEFT_OPEN: &str = "something is still open at the end of the file: \
                         a `{`, a `(`, or a line without its `;`";

/// What naga's GLSL reader found, in the engine's words.
fn parse_message(kind: &naga::front::glsl::ErrorKind) -> String {
    use naga::front::glsl::ErrorKind as E;
    match kind {
        E::UnknownVariable(name) => format!("`{}` is not declared", plain(name)),
        E::UnknownType(name) => format!("`{}` is not a type", plain(name)),
        E::UnknownField(name) => format!("there is no `.{name}` on this value"),
        E::VariableAlreadyDeclared(name) => format!("`{}` is declared twice", plain(name)),
        E::EndOfFile => LEFT_OPEN.into(),
        E::InvalidToken(found, expected) => {
            let found = token(&format!("{found:?}"));
            if found == "`varying`" || found == "`attribute`" {
                return format!(
                    "a shader cannot declare {found}: it reads `UV`, `LOCAL` and `COLOR`"
                );
            }
            let expected: Vec<String> = expected.iter().map(|t| token(&t.to_string())).collect();
            format!(
                "{found} is not expected here (expected {})",
                expected.join(" or ")
            )
        }
        E::PreprocessorError(e) => match format!("{e:?}").as_str() {
            "TooManyDefineArguments" => "a macro is given more values than it takes \
                (a picture cannot go through a macro that hands it to another macro)"
                .into(),
            "TooFewDefineArguments" => "a macro is given fewer values than it takes".into(),
            "UnfinishedBlock" => "an `#if` or `#ifdef` has no `#endif`".into(),
            "ErrorDirective" => "an `#error` line was reached".into(),
            other => format!("a `#` line is wrong: {}", spaced(other)),
        },
        E::SemanticError(text) => match text.strip_prefix("Unknown function '") {
            Some(name) => format!(
                "no function `{}` takes these values",
                plain(name.trim_end_matches('\''))
            ),
            None => plain(text),
        },
        other => plain(&other.to_string()),
    }
}

/// What naga's validator found (the types do not fit), in the engine's
/// words, with the piece of code `at` that is wrong.
fn type_message(cause: &str, at: Option<&str>) -> String {
    let returned = cause.contains("`return` expression");
    match at {
        Some(at) if returned => format!("`{at}` is not of the type the function returns"),
        None if returned => "a function ends without a `return` for its value".into(),
        Some(at) if cause.contains("doesn't match the type stored") => {
            format!("`{at}` is not of the type it is stored in")
        }
        Some(at) => format!("`{at}`: {}", plain(cause)),
        None => plain(cause),
    }
}

/// One of naga's tokens as it is written: `Semicolon` is `;`,
/// `Identifier("x")` is `x`.
fn token(debug: &str) -> String {
    let written = match debug {
        "Semicolon" => ";",
        "Comma" => ",",
        "Colon" => ":",
        "Dot" => ".",
        "LeftBrace" => "{",
        "RightBrace" => "}",
        "LeftParen" => "(",
        "RightParen" => ")",
        "LeftBracket" => "[",
        "RightBracket" => "]",
        "Assign" => "=",
        "end of file" => return "the end of the file".into(),
        "identifier" => return "a name".into(),
        "integer literal" | "float literal" => return "a number".into(),
        "bool literal" => return "true or false".into(),
        "a type" => return "a type".into(),
        other => match other
            .strip_prefix("Identifier(\"")
            .and_then(|r| r.strip_suffix("\")"))
        {
            Some(name) => return format!("`{}`", plain(name)),
            // `Return`, `If`, `TypeName(..)`: the word itself.
            None => {
                let word = other.split('(').next().unwrap_or(other);
                return format!("`{}`", spaced(word).replace(' ', ""));
            }
        },
    };
    format!("`{written}`")
}

/// `TooManyThings` as "too many things".
fn spaced(camel: &str) -> String {
    let mut out = String::with_capacity(camel.len() + 4);
    for c in camel.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// A message of naga's without its inner numbers (`[19]`, `Some([1])`),
/// which mean nothing to who wrote the shader, and with the file's own
/// names put back.
fn plain(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = rest.find('[') {
        let (before, after) = rest.split_at(at);
        let digits = after[1..].chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[1 + digits..].starts_with(']') {
            // "the type of [19] doesn't" -> "the type of it doesn't"
            out.push_str(before);
            out.push_str("it");
            rest = &after[digits + 2..];
        } else {
            out.push_str(before);
            out.push('[');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    let message = out.replace("Some(it)", "it");
    // Word by word: only the names the engine wrote itself.
    let mut out = String::with_capacity(message.len());
    let mut word = String::new();
    for c in message.chars().chain([' ']) {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        out.push_str(super::glsl450::written(&word));
        word.clear();
        out.push(c);
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::{BLOCK_BINDING, Builtin, GROUP, picture_bindings};

    const ALL: [(ShaderTarget, ShaderVariant); 6] = [
        (ShaderTarget::Picture, ShaderVariant::Plain),
        (ShaderTarget::Picture, ShaderVariant::Multiply),
        (ShaderTarget::Picture, ShaderVariant::Screen),
        (ShaderTarget::Screen, ShaderVariant::Plain),
        (ShaderTarget::Screen, ShaderVariant::Multiply),
        (ShaderTarget::Screen, ShaderVariant::Screen),
    ];

    fn code(text: &str) -> ShaderCode {
        ShaderCode::parse("test.eshader", text).unwrap()
    }

    fn wgsl(text: &str) -> Result<Wgsl, ShaderError> {
        code(text).wgsl(ShaderTarget::Picture, ShaderVariant::Plain)
    }

    fn error(text: &str) -> ShaderError {
        wgsl(text).expect_err("this shader is wrong")
    }

    /// The WGSL read back and validated, as wgpu does: the module.
    fn read_back(wgsl: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(wgsl)
            .unwrap_or_else(|e| panic!("{}\n{wgsl}", e.emit_to_string(wgsl)));
        validator()
            .validate(&module)
            .unwrap_or_else(|e| panic!("{e:?}\n{wgsl}"));
        module
    }

    #[test]
    fn every_built_in_becomes_wgsl_that_reads_back() {
        for builtin in Builtin::ALL {
            let code = builtin.code();
            for (target, variant) in ALL {
                let out = code
                    .wgsl(target, variant)
                    .unwrap_or_else(|e| panic!("{}: {e}", builtin.name()));
                let back = read_back(&out.text);
                // WGSL has no offsets written in it: its own rules give
                // the block the layout the GLSL had.
                assert_eq!(code.block_of(&back), Some(out.block), "{}", builtin.name());
                assert_eq!(back.entry_points.len(), 1);
                assert_eq!(back.entry_points[0].name, "main");
            }
        }
    }

    #[test]
    fn the_block_has_gaps_and_the_engines_names() {
        let out = wgsl(
            "uniform float amount = 1.0;\n\
             uniform vec3 tint = vec3(1.0, 1.0, 1.0);\n\
             uniform bool on = true;\n\
             uniform sampler2D mask;\n\
             uniform int count = 3;\n\
             uniform vec2 offset = vec2(0.0, 0.0);\n\
             uniform vec4 edge = vec4(1.0, 1.0, 1.0, 1.0);\n\
             vec4 fragment() {\n\
             \x20   vec4 c = on ? texture2D(mask, UV + offset) : edge;\n\
             \x20   return c * vec4(tint, amount) * float(count) * mask_size.x;\n\
             }\n",
        )
        .unwrap();
        let places: Vec<(&str, u32, u32)> = out
            .block
            .members
            .iter()
            .map(|m| (m.name.as_str(), m.offset, m.size))
            .collect();
        assert_eq!(
            places,
            [
                ("ember_bounds", 0, 16),
                ("ember_texel", 16, 16),
                ("ember_info", 32, 16),
                ("amount", 48, 4),
                // A vec3 starts on a multiple of 16.
                ("tint", 64, 12),
                ("on", 76, 4),
                ("mask_size", 80, 16),
                ("count", 96, 4),
                // A vec2 on a multiple of 8.
                ("offset", 104, 8),
                ("edge", 112, 16),
            ]
        );
        assert_eq!(out.block.size, 128);
        assert_eq!(out.block.member("tint").map(|m| m.offset), Some(64));
    }

    #[test]
    fn pictures_are_bound_where_the_engine_says() {
        let out = wgsl(
            "uniform sampler2D mask;\n\
             uniform sampler2D ramp;\n\
             vec4 fragment() { return pick(UV) * texture2D(mask, UV) * texture2D(ramp, UV); }\n",
        )
        .unwrap();
        let module = read_back(&out.text);
        let binding = |name: &str| {
            let (_, var) = module
                .global_variables
                .iter()
                .find(|(_, v)| v.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no `{name}` in\n{}", out.text));
            let b = var.binding.as_ref().unwrap();
            assert_eq!(b.group, GROUP);
            b.binding
        };
        assert_eq!(
            (binding("ember_picture_t"), binding("ember_picture_s")),
            picture_bindings(0)
        );
        assert_eq!((binding("mask_t"), binding("mask_s")), picture_bindings(1));
        assert_eq!((binding("ramp_t"), binding("ramp_s")), picture_bindings(2));
        assert_eq!(picture_bindings(2), (5, 6));
        let block = module
            .global_variables
            .iter()
            .find(|(_, v)| v.space == naga::AddressSpace::Uniform)
            .map(|(_, v)| v.binding.unwrap())
            .unwrap();
        assert_eq!((block.group, block.binding), (GROUP, BLOCK_BINDING));
    }

    #[test]
    fn a_picture_is_always_read_at_its_first_level() {
        // A browser's WebGPU refuses the other kind after an early
        // return, which `crt` has.
        for builtin in Builtin::ALL {
            let out = builtin
                .code()
                .wgsl(ShaderTarget::Picture, ShaderVariant::Plain)
                .unwrap();
            assert!(
                out.text.contains("textureSampleLevel("),
                "{}",
                builtin.name()
            );
            assert!(!out.text.contains("textureSample("), "{}", builtin.name());
        }
    }

    #[test]
    fn a_mistake_is_told_at_the_files_line() {
        let e = error(
            "uniform float speed = 2.0;\n\
             vec4 fragment() {\n\
             \x20   vec4 c = pick(UVV);\n\
             \x20   return c * speed;\n\
             }\n",
        );
        assert_eq!(e.line, Some(3));
        assert_eq!(e.label, "test.eshader");
        assert_eq!(e.message, "`UVV` is not declared");

        let e = error("vec4 fragment() {\n    return pick(UV) * sine(TIME);\n}\n");
        assert_eq!(e.line, Some(2));
        assert_eq!(e.message, "no function `sine` takes these values");
    }

    #[test]
    fn a_wrong_type_is_told_with_the_words_that_are_wrong() {
        let e = error(
            "uniform vec4 tint = vec4(1.0, 1.0, 1.0, 1.0);\n\
             vec4 fragment() {\n\
             \x20   vec4 c = pick(UV);\n\
             \x20   vec3 rgb = c * tint;\n\
             \x20   return vec4(rgb, c.a);\n\
             }\n",
        );
        assert_eq!(e.line, Some(4));
        assert_eq!(e.message, "`c * tint` is not of the type it is stored in");

        let e = error("vec4 fragment() {\n    float k = 1.0;\n    return k + LOCAL;\n}\n");
        assert_eq!(e.line, Some(3));
        assert_eq!(
            e.message,
            "`k + LOCAL` is not of the type the function returns"
        );

        let e = error("vec4 fragment() {\n    vec4 c = pick(UV);\n}\n");
        assert_eq!(e.line, Some(1));
        assert_eq!(
            e.message,
            "a function ends without a `return` for its value"
        );
    }

    #[test]
    fn a_mistake_past_the_file_has_no_line() {
        // The `{` is never closed: it is found in the engine's own lines.
        let e = error("vec4 fragment() {\n    return pick(UV);\n");
        assert_eq!(e.line, None);
        assert_eq!(e.message, LEFT_OPEN);
    }

    #[test]
    fn a_mistake_is_at_the_same_line_for_every_variant() {
        let code = code("vec4 fragment() {\n    return pick(UV) * nothing;\n}\n");
        for (target, variant) in ALL {
            assert_eq!(code.wgsl(target, variant).unwrap_err().line, Some(2));
        }
    }

    #[test]
    fn what_games_write_goes_through() {
        // A sampler handed to a helper and to a macro, precision words,
        // a name that 4.50 took, `#ifdef GL_ES`, a loop, a struct.
        let out = wgsl(
            "#ifdef GL_ES\n\
             precision mediump float;\n\
             #else\n\
             this is not read on GLSL ES\n\
             #endif\n\
             #define READ(s, at) texture2D(s, at)\n\
             uniform sampler2D mask;\n\
             uniform float sample = 1.0;\n\
             struct Wave { float size; float speed; };\n\
             lowp vec4 read(sampler2D s, highp vec2 at) { return texture2D(s, at); }\n\
             vec4 twice(sampler2D s, vec2 at) { return read(s, at) + READ(s, at); }\n\
             vec4 fragment() {\n\
             \x20   Wave w = Wave(2.0, 3.0);\n\
             \x20   mediump float buffer = 0.0;\n\
             \x20   for (int i = 0; i < 4; i++) { buffer += float(i) * w.size; }\n\
             \x20   if (LOCAL.x > 0.5) { return vec4(0.0); }\n\
             \x20   return twice(mask, UV) * sample * buffer * pick(UV + PIXEL_SIZE);\n\
             }\n",
        )
        .unwrap();
        read_back(&out.text);
    }

    #[test]
    fn a_parameter_may_have_a_name_the_engine_uses_inside() {
        // Its own functions' arguments and variables.
        for name in ["t", "s", "at", "bias", "c", "lo", "hi", "inside", "local"] {
            let picture = code(&format!(
                "uniform sampler2D {name};\n\
                 vec4 fragment() {{ return texture2D({name}, uv_at(LOCAL)) * pick(UV); }}\n"
            ));
            let switch = code(&format!(
                "uniform bool {name};\n\
                 vec4 fragment() {{ return {name} ? pick(UV) : vec4(uv_at(LOCAL), 0.0, 1.0); }}\n"
            ));
            for (target, variant) in ALL {
                for shader in [&picture, &switch] {
                    let out = shader
                        .wgsl(target, variant)
                        .unwrap_or_else(|e| panic!("{name}: {e}"));
                    read_back(&out.text);
                }
            }
        }
    }

    #[test]
    fn a_newer_name_can_be_read_in_a_macro() {
        let out = wgsl(
            "uniform float sample = 1.0;\n\
             uniform sampler2D buffer;\n\
             #define TWICE (sample * 2.0)\n\
             #define READ(at) texture2D(buffer, at)\n\
             vec4 fragment() { return READ(UV) * TWICE; }\n",
        )
        .unwrap();
        read_back(&out.text);
    }

    #[test]
    fn a_picture_with_a_newer_name_has_its_size() {
        let out = wgsl(
            "uniform sampler2D buffer;\n\
             vec4 fragment() { return texture2D(buffer, UV) * buffer_size.x; }\n",
        )
        .unwrap();
        read_back(&out.text);
    }

    #[test]
    fn a_shader_with_block_comments_goes_through() {
        let out = wgsl(
            "/* {\n\
             uniform float old = 1.0;\n\
             */\n\
             uniform float speed = 2.0; /* { */\n\
             vec4 fragment() { return pick(UV) * speed; }\n",
        )
        .unwrap();
        read_back(&out.text);
        assert!(out.block.member("old").is_none());
    }

    #[test]
    fn mistakes_are_said_in_plain_words() {
        let e = error("vec4 fragment() {\n    vec4 c = pick(UV)\n    return c;\n}\n");
        assert_eq!(e.line, Some(3));
        assert_eq!(
            e.message,
            "`return` is not expected here (expected `,` or `;`)"
        );

        let e = error("varying vec2 mine;\nvec4 fragment() { return pick(mine); }\n");
        assert_eq!(e.line, Some(1));
        assert!(
            e.message.starts_with("a shader cannot declare `varying`"),
            "{}",
            e.message
        );

        // The file's own names, not the ones the engine wrote for them.
        let e =
            error("uniform sampler2D mask;\nvec4 fragment() {\n    return texture2D(mask);\n}\n");
        assert_eq!(e.line, Some(3));
        assert_eq!(e.message, "no function `texture2D` takes these values");
        let e = error("vec4 fragment() {\n    return pick(UV) * buffer;\n}\n");
        assert_eq!(e.line, Some(2));
        assert_eq!(e.message, "`buffer` is not declared");
    }

    #[test]
    fn a_picture_through_two_macros_is_refused_with_the_reason() {
        let e = error(
            "uniform sampler2D mask;\n\
             #define A(s, at) B(s, at)\n\
             #define B(s, at) texture2D(s, at)\n\
             vec4 fragment() {\n    return A(mask, UV);\n}\n",
        );
        // At the macro that hands it on.
        assert_eq!(e.line, Some(2));
        assert!(
            e.message.contains("cannot go through a macro"),
            "{}",
            e.message
        );
    }

    #[test]
    fn the_drawn_picture_can_be_read_by_its_name() {
        // What `pick` reads, untouched: `Texture` on a node, and
        // `_ScreenTexture` in a screen effect.
        let node = code("vec4 fragment() { return texture2D(Texture, UV); }\n");
        read_back(
            &node
                .wgsl(ShaderTarget::Picture, ShaderVariant::Plain)
                .unwrap()
                .text,
        );
        let screen = code("vec4 fragment() { return texture2D(_ScreenTexture, UV); }\n");
        read_back(
            &screen
                .wgsl(ShaderTarget::Screen, ShaderVariant::Plain)
                .unwrap()
                .text,
        );
    }

    #[test]
    fn messages_lose_nagas_inner_numbers() {
        assert_eq!(
            plain("The type of [19] doesn't match the type stored in [20]"),
            "The type of it doesn't match the type stored in it"
        );
        assert_eq!(
            plain("The `return` expression Some([20]) does not match"),
            "The `return` expression it does not match"
        );
        assert_eq!(plain("an array a[i] stays"), "an array a[i] stays");
        assert_eq!(
            plain("Unknown function 'ember_tex2D'"),
            "Unknown function 'texture2D'"
        );
        assert_eq!(
            plain("Unknown variable: sample_ember"),
            "Unknown variable: sample"
        );
        assert_eq!(plain("no `ember_pair_mask` here"), "no `mask` here");
        // A name of the game's own stays whole.
        assert_eq!(
            plain("no hot_ember or glow_ember_size"),
            "no hot_ember or glow_ember_size"
        );
        assert_eq!(plain("`ember_bounds`"), "`ember_bounds`");
    }
}
