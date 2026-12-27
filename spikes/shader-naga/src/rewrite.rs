//! The rewrite under test: the engine's GLSL ES 1.00 to the GLSL 450
//! naga's front end reads. Token level, and line for line after a header
//! (so a line in the output maps back by subtracting `added_lines`).
//!
//! Every transformation has a [`Step`]; the list with the reasons is in
//! FINDINGS.md.

use std::collections::BTreeSet;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Fragment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// T1: `#version 100` becomes `#version 450`.
    Version,
    /// T2: `varying T x;` becomes `layout(location = n) in/out T x;`.
    Varying,
    /// T3: `attribute T x;` becomes `layout(location = n) in T x;`.
    Attribute,
    /// T4: loose `uniform T x;` are gathered into one uniform block.
    UniformBlock,
    /// T5: `uniform sampler2D x;` becomes a texture and a sampler, and
    /// `x` a macro for the pair.
    SamplerSplit,
    /// T6: `texture2D(` becomes a call of a helper the header defines.
    Texture2D,
    /// T7: `gl_FragColor` becomes a declared output.
    FragColor,
    /// T8: a `bool` uniform is an `int` in the block, read through a macro.
    BoolUniform,
    /// T9: a function's `sampler2D x` parameter becomes two parameters.
    SamplerParam,
    /// T10: `lowp` / `mediump` / `highp` are taken out.
    Precision,
    /// T11: a name that is a keyword of GLSL 4.50 but free in ES 1.00
    /// is renamed.
    Keyword,
}

impl Step {
    pub fn code(self) -> &'static str {
        match self {
            Step::Version => "T1",
            Step::Varying => "T2",
            Step::Attribute => "T3",
            Step::UniformBlock => "T4",
            Step::SamplerSplit => "T5",
            Step::Texture2D => "T6",
            Step::FragColor => "T7",
            Step::BoolUniform => "T8",
            Step::SamplerParam => "T9",
            Step::Precision => "T10",
            Step::Keyword => "T11",
        }
    }
}

/// How `texture2D` is written out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampling {
    /// `texture(...)`: the mip level from the derivatives, as GL does.
    Implicit,
    /// `textureLod(..., 0.0)`: always the first level.
    Level0,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub sampling: Sampling,
    /// The bind group (`set`) of this stage's uniforms and textures.
    pub set: u32,
}

/// What the vertex stage gives the fragment stage: `(name, type)`, the
/// index is the location. One per program, filled by the vertex stage.
#[derive(Debug, Default, Clone)]
pub struct Link {
    pub varyings: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Rewritten {
    pub text: String,
    /// Lines the header adds: output line minus this is the input's line.
    pub added_lines: u32,
    pub steps: BTreeSet<Step>,
    /// The block's members, in order: `(name, glsl type as written)`.
    pub uniforms: Vec<(String, String)>,
    /// The `sampler2D` uniforms, in order (binding 1 + 2i, 2 + 2i).
    pub samplers: Vec<String>,
    /// The vertex inputs, in order (the index is the location).
    pub attributes: Vec<(String, String)>,
    /// Things the rewrite saw and could not do.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ident,
    /// One character of punctuation, or a number.
    Other,
    Space,
    Comment,
    /// A `#...` line, without its newline.
    Directive,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    text: String,
}

fn tokens(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let kind = if c == b'\n' || c == b' ' || c == b'\t' || c == b'\r' {
            while i < b.len() && matches!(b[i], b'\n' | b' ' | b'\t' | b'\r') {
                if b[i] == b'\n' {
                    line_start = true;
                }
                i += 1;
            }
            out.push(Token {
                kind: Kind::Space,
                text: src[start..i].to_string(),
            });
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
            Kind::Ident
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            Kind::Other
        } else {
            // One char (a multi-byte one whole).
            i += 1;
            while i < b.len() && !src.is_char_boundary(i) {
                i += 1;
            }
            Kind::Other
        };
        line_start = false;
        out.push(Token {
            kind,
            text: src[start..i].to_string(),
        });
    }
    out
}

fn is_precision(word: &str) -> bool {
    matches!(word, "lowp" | "mediump" | "highp")
}

/// Words naga's GLSL lexer reads as keywords or type names (its
/// `lex.rs` and `types.rs`) that GLSL ES 1.00 neither uses nor reserves:
/// a game may have called a variable so.
fn new_keyword(word: &str) -> bool {
    matches!(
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
            | "uvec2"
            | "uvec3"
            | "uvec4"
            | "sampler"
            | "samplerShadow"
    )
}

/// `text` with the whole word `from` written `to`.
fn rename_word(text: &str, from: &str, to: &str) -> String {
    tokens(text)
        .into_iter()
        .map(|t| match t.kind {
            Kind::Ident if t.text == from => to.to_string(),
            // `tokens` reads a line that starts with `#` as one piece.
            Kind::Directive => {
                let (hash, rest) = t.text.split_at(1);
                format!("{hash}{}", rename_word(rest, from, to))
            }
            _ => t.text,
        })
        .collect()
}

/// The index of the next token that is code, from `from`.
fn next_code(toks: &[Token], from: usize) -> Option<usize> {
    (from..toks.len()).find(|&i| !matches!(toks[i].kind, Kind::Space | Kind::Comment))
}

pub fn rewrite(src: &str, stage: Stage, link: &mut Link, options: Options) -> Rewritten {
    let mut steps = BTreeSet::new();
    let mut notes = Vec::new();
    let mut toks = tokens(src);

    let mut uniforms: Vec<(String, String)> = Vec::new();
    let mut bools: Vec<String> = Vec::new();
    let mut samplers: Vec<String> = Vec::new();
    let mut varyings: Vec<(String, String)> = Vec::new();
    let mut attributes: Vec<(String, String)> = Vec::new();
    let mut uses_texture2d = false;
    let mut uses_frag_color = false;

    // T1: the version line goes; the header writes its own.
    match toks.first() {
        Some(t) if t.kind == Kind::Directive && t.text.trim() == "#version 100" => {
            toks[0].text.clear();
            steps.insert(Step::Version);
        }
        _ => notes.push("the first line is not `#version 100`".to_string()),
    }

    let mut depth = 0i32;
    let mut parens = 0i32;
    // Sampler parameters of the function being read: T9.
    let mut pending_params: Vec<String> = Vec::new();
    let mut body_params: Vec<String> = Vec::new();
    let mut i = 0;
    // The code token before this one.
    let mut prev_code = String::new();
    while i < toks.len() {
        let (kind, text) = (toks[i].kind, toks[i].text.clone());
        let last_code = prev_code.clone();
        if matches!(kind, Kind::Ident | Kind::Other) {
            prev_code = text.clone();
        }
        match kind {
            Kind::Other => match text.as_str() {
                "{" => {
                    if depth == 0 {
                        body_params = std::mem::take(&mut pending_params);
                    }
                    depth += 1;
                }
                "}" => {
                    depth -= 1;
                    if depth == 0 {
                        body_params.clear();
                    }
                }
                "(" => parens += 1,
                ")" => parens -= 1,
                ";" if depth == 0 => pending_params.clear(),
                _ => {}
            },
            Kind::Ident => {
                let word = text.as_str();
                if depth == 0
                    && parens == 0
                    && matches!(word, "uniform" | "varying" | "attribute")
                {
                    // [keyword, precision?, type, name, ;]
                    let mut at = Vec::new();
                    let mut j = i;
                    while at.len() < 5 {
                        match next_code(&toks, j) {
                            Some(k) => {
                                at.push(k);
                                if toks[k].text == ";" {
                                    break;
                                }
                                j = k + 1;
                            }
                            None => break,
                        }
                    }
                    let mut words: Vec<usize> = at.clone();
                    if words.len() > 1 && is_precision(&toks[words[1]].text) {
                        words.remove(1);
                    }
                    let ok = words.len() == 4
                        && toks[words[1]].kind == Kind::Ident
                        && toks[words[2]].kind == Kind::Ident
                        && toks[words[3]].text == ";";
                    if ok {
                        let ty = toks[words[1]].text.clone();
                        let name = toks[words[2]].text.clone();
                        match word {
                            "uniform" if ty == "sampler2D" => {
                                samplers.push(name);
                                steps.insert(Step::SamplerSplit);
                            }
                            "uniform" if ty == "bool" => {
                                bools.push(name.clone());
                                uniforms.push((name, ty));
                                steps.insert(Step::UniformBlock);
                                steps.insert(Step::BoolUniform);
                            }
                            "uniform" => {
                                uniforms.push((name, ty));
                                steps.insert(Step::UniformBlock);
                            }
                            "varying" => {
                                varyings.push((name, ty));
                                steps.insert(Step::Varying);
                            }
                            _ => {
                                attributes.push((name, ty));
                                steps.insert(Step::Attribute);
                            }
                        }
                        for k in at {
                            toks[k].text.clear();
                        }
                        i += 1;
                        continue;
                    }
                    notes.push(format!(
                        "a `{word}` declaration the rewrite does not know (arrays, several names, a layout): left as it is"
                    ));
                } else if is_precision(word) {
                    // T10, but in `precision mediump float;`, which naga reads.
                    if last_code != "precision" {
                        toks[i].text.clear();
                        steps.insert(Step::Precision);
                    }
                } else if new_keyword(word) {
                    // T11
                    toks[i].text = format!("{word}_ember");
                    steps.insert(Step::Keyword);
                } else if word == "texture2D"
                    && next_code(&toks, i + 1).is_some_and(|k| toks[k].text == "(")
                {
                    // T6
                    toks[i].text = "ember_tex2D".to_string();
                    uses_texture2d = true;
                    steps.insert(Step::Texture2D);
                } else if matches!(
                    word,
                    "texture2DProj" | "texture2DLod" | "textureCube" | "texture2DProjLod"
                ) {
                    notes.push(format!("`{word}` is not rewritten"));
                } else if word == "sampler2D" && depth == 0 && parens > 0 {
                    // T9: a parameter.
                    if let Some(k) = next_code(&toks, i + 1).filter(|&k| toks[k].kind == Kind::Ident)
                    {
                        let name = toks[k].text.clone();
                        toks[i].text = format!("texture2D {name}_t, sampler {name}_s");
                        toks[k].text.clear();
                        pending_params.push(name);
                        steps.insert(Step::SamplerParam);
                    }
                } else if depth > 0 && body_params.iter().any(|p| p == word) {
                    toks[i].text = format!("{word}_t, {word}_s");
                } else if word == "gl_FragColor" {
                    uses_frag_color = true;
                    steps.insert(Step::FragColor);
                }
            }
            // T6 in a macro's body: `#define READ(s, at) texture2D(s, at)`.
            Kind::Directive if text.trim_start_matches('#').trim_start().starts_with("define") => {
                let renamed = rename_word(&text, "texture2D", "ember_tex2D");
                if renamed != text {
                    toks[i].text = renamed;
                    uses_texture2d = true;
                    steps.insert(Step::Texture2D);
                }
            }
            _ => {}
        }
        i += 1;
    }

    // The header.
    let mut head = String::from("#version 450\n");
    match stage {
        Stage::Vertex => {
            for (n, (name, ty)) in attributes.iter().enumerate() {
                let _ = writeln!(head, "layout(location = {n}) in {ty} {name};");
            }
            link.varyings = varyings.clone();
            for (n, (name, ty)) in varyings.iter().enumerate() {
                let _ = writeln!(head, "layout(location = {n}) out {ty} {name};");
            }
        }
        Stage::Fragment => {
            for (name, ty) in &varyings {
                match link.varyings.iter().position(|(n, _)| n == name) {
                    Some(n) => {
                        if link.varyings[n].1 != *ty {
                            notes.push(format!(
                                "varying `{name}` is {ty} here and {} in the vertex shader",
                                link.varyings[n].1
                            ));
                        }
                        let _ = writeln!(head, "layout(location = {n}) in {ty} {name};");
                    }
                    None => notes.push(format!(
                        "varying `{name}` is not written by the vertex shader"
                    )),
                }
            }
            if uses_frag_color {
                head.push_str("layout(location = 0) out vec4 ember_frag_color;\n");
                head.push_str("#define gl_FragColor ember_frag_color\n");
            }
        }
    }
    let set = options.set;
    if !uniforms.is_empty() {
        let _ = write!(head, "layout(set = {set}, binding = 0) uniform EmberUniforms {{");
        for (name, ty) in &uniforms {
            if ty == "bool" {
                let _ = write!(head, " int ember_bool_{name};");
            } else {
                let _ = write!(head, " {ty} {name};");
            }
        }
        head.push_str(" };\n");
    }
    for name in &bools {
        let _ = writeln!(head, "#define {name} (ember_bool_{name} != 0)");
    }
    for (n, name) in samplers.iter().enumerate() {
        let (t, s) = (1 + 2 * n, 2 + 2 * n);
        let _ = writeln!(
            head,
            "layout(set = {set}, binding = {t}) uniform texture2D {name}_t; layout(set = {set}, binding = {s}) uniform sampler {name}_s;"
        );
        let _ = writeln!(head, "#define {name} {name}_t, {name}_s");
    }
    if uses_texture2d {
        match options.sampling {
            Sampling::Implicit => {
                head.push_str("vec4 ember_tex2D(texture2D t, sampler s, vec2 at) { return texture(sampler2D(t, s), at); }\n");
                head.push_str("vec4 ember_tex2D(texture2D t, sampler s, vec2 at, float bias) { return texture(sampler2D(t, s), at, bias); }\n");
            }
            Sampling::Level0 => {
                head.push_str("vec4 ember_tex2D(texture2D t, sampler s, vec2 at) { return textureLod(sampler2D(t, s), at, 0.0); }\n");
                head.push_str("vec4 ember_tex2D(texture2D t, sampler s, vec2 at, float bias) { return textureLod(sampler2D(t, s), at, 0.0); }\n");
            }
        }
    }

    let added_lines = head.lines().count() as u32 - 1;
    let mut text = head;
    // The version line's own newline is the header's last.
    let body: String = toks.iter().map(|t| t.text.as_str()).collect();
    text.push_str(body.strip_prefix('\n').unwrap_or(&body));

    Rewritten {
        text,
        added_lines,
        steps,
        uniforms,
        samplers,
        attributes,
        notes,
    }
}
