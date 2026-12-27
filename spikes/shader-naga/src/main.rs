//! Spike: the engine's shaders through naga, GLSL ES 1.00 to WGSL.
//! `cargo run` prints the report FINDINGS.md is written from and leaves
//! the WGSL in `target/out/`.

mod probes;
mod rewrite;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ember_servers::shader::{self, Builtin, ShaderCode, ShaderTarget};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use rewrite::{Link, Options, Rewritten, Sampling, Stage, Step, rewrite};

/// Where a translation stopped.
#[derive(Debug, Clone)]
struct Fail {
    phase: &'static str,
    message: String,
    /// The line in the GLSL 450 text given to naga, when it names one.
    line: Option<u32>,
}

struct Translated {
    module: naga::Module,
    wgsl: String,
}

fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !out.contains(&text) {
            let _ = write!(out, ": {text}");
        }
        source = s.source();
    }
    out
}

fn validator() -> Validator {
    // Everything on, and no optional capability: the strictest reading.
    Validator::new(ValidationFlags::all(), Capabilities::empty())
}

/// GLSL 450 in, WGSL out, and the WGSL read back: the round trip.
fn translate(glsl: &str, stage: Stage) -> Result<Translated, Fail> {
    let stage = match stage {
        Stage::Vertex => naga::ShaderStage::Vertex,
        Stage::Fragment => naga::ShaderStage::Fragment,
    };
    let mut frontend = naga::front::glsl::Frontend::default();
    let module = frontend
        .parse(&naga::front::glsl::Options::from(stage), glsl)
        .map_err(|errors| {
            let first = errors.errors.first();
            Fail {
                phase: "glsl parse",
                message: errors
                    .errors
                    .iter()
                    .map(|e| e.kind.to_string())
                    .collect::<Vec<_>>()
                    .join(" | "),
                line: first
                    .and_then(|e| e.location(glsl))
                    .map(|l| l.line_number),
            }
        })?;
    let info = validator().validate(&module).map_err(|e| {
        if std::env::var_os("SPIKE_DEBUG").is_some() {
            eprintln!("{}", e.emit_to_string(glsl));
        }
        // The first span is the function; the last is the expression.
        let last = e.spans().last().map(|(span, _)| *span);
        let snippet = last
            .and_then(|s| s.to_range())
            .and_then(|r| glsl.get(r))
            .filter(|_| e.spans().len() > 1)
            .map(|t| format!(" (at `{}`)", t.trim()))
            .unwrap_or_default();
        Fail {
            phase: "validate",
            message: format!("{}{snippet}", chain(e.as_inner())),
            line: last.map(|s| s.location(glsl).line_number),
        }
    })?;
    let wgsl = naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|e| Fail {
            phase: "wgsl write",
            message: chain(&e),
            line: None,
        })?;
    let back = naga::front::wgsl::parse_str(&wgsl).map_err(|e| Fail {
        phase: "wgsl parse",
        message: e.emit_to_string(&wgsl),
        line: None,
    })?;
    validator().validate(&back).map_err(|e| Fail {
        phase: "wgsl validate",
        message: chain(e.as_inner()),
        line: None,
    })?;
    // The WGSL has no offsets written in it: its own layout rules must
    // give the block the offsets the GLSL (std140) had.
    let (was, is) = (block_layout(&module), block_layout(&back));
    if was != is {
        return Err(Fail {
            phase: "layout",
            message: format!("the uniform block moved: {was:?} in GLSL, {is:?} in WGSL"),
            line: None,
        });
    }
    Ok(Translated { module, wgsl })
}

/// `(name, offset)` of every member of every uniform block, and the
/// blocks' sizes.
fn block_layout(module: &naga::Module) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for (_, var) in module.global_variables.iter() {
        if var.space != naga::AddressSpace::Uniform {
            continue;
        }
        if let naga::TypeInner::Struct { members, span } = &module.types[var.ty].inner {
            for m in members {
                out.push((m.name.clone().unwrap_or_default(), m.offset));
            }
            out.push(("(size)".to_string(), *span));
        }
    }
    out
}

fn steps_text(steps: &BTreeSet<Step>) -> String {
    steps.iter().map(|s| s.code()).collect::<Vec<_>>().join(" ")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/out");
    std::fs::create_dir_all(&dir).expect("target/out");
    dir
}

fn save(name: &str, text: &str) {
    std::fs::write(out_dir().join(name), text).expect("write");
}

/// Every `.eshader` under `dir`, but the built-in ones and build output.
fn game_shaders(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name == "target" || name == ".git" || name == "spikes" || name == "node_modules" {
                continue;
            }
            if path.ends_with("ember-servers/src/shaders") {
                continue;
            }
            game_shaders(&path, out);
        } else if name.ends_with(".eshader") {
            out.push(path);
        }
    }
}

/// The string constants of `looks.rs`, read as text.
fn looks_constants() -> Vec<(String, String)> {
    let path = root().join("crates/ember-render/macroquad/src/looks.rs");
    let text = std::fs::read_to_string(path).expect("looks.rs");
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("\nconst ") {
        rest = &rest[at + 7..];
        let Some((name, after)) = rest.split_once(": &str = \"") else {
            continue;
        };
        if name.contains('\n') {
            continue;
        }
        let Some((value, after)) = after.split_once("\";") else {
            continue;
        };
        assert!(!value.contains('\\'), "an escape in {name}");
        out.push((name.to_string(), value.to_string()));
        rest = after;
    }
    out
}

const DEFINES: [Option<&str>; 3] = [None, Some("EMBER_MULTIPLY"), Some("EMBER_SCREEN")];
const TARGETS: [(ShaderTarget, &str); 2] = [
    (ShaderTarget::Picture, "picture"),
    (ShaderTarget::Screen, "screen"),
];

/// The fragment shader the engine hands to GL today, as
/// `ember-render/macroquad/src/shaders.rs` builds it.
fn engine_glsl(code: &ShaderCode, target: ShaderTarget, define: Option<&str>) -> String {
    let mut fragment = code.glsl(target);
    if let Some(name) = define {
        fragment = fragment.replacen(
            "#version 100\n",
            &format!("#version 100\n#define {name}\n"),
            1,
        );
    }
    fragment
}

/// A line of the GLSL 450 text as a line of the `.eshader` file.
fn file_line(
    line: u32,
    rw: &Rewritten,
    target: ShaderTarget,
    define: Option<&str>,
    file_lines: u32,
) -> Option<u32> {
    let before = rw.added_lines + ShaderCode::lines_before(target) + u32::from(define.is_some());
    (line > before && line <= before + file_lines).then(|| line - before)
}

struct Row {
    name: String,
    ok: bool,
    steps: String,
    note: String,
}

fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.len() > 300 {
        let mut cut = 300;
        while !flat.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}…", &flat[..cut])
    } else {
        flat
    }
}

/// One `.eshader`, in every variant: the rows, and how many passed.
fn run_eshader(
    label: &str,
    text: &str,
    sampling: Sampling,
    vertex_link: &Link,
    save_as: Option<&str>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let code = match ShaderCode::parse(label, text) {
        Ok(code) => code,
        Err(e) => {
            rows.push(Row {
                name: label.to_string(),
                ok: false,
                steps: String::new(),
                note: format!("ShaderCode::parse: {e}"),
            });
            return rows;
        }
    };
    let file_lines = text.lines().count() as u32;
    for (target, target_name) in TARGETS {
        for define in DEFINES {
            let glsl = engine_glsl(&code, target, define);
            let mut link = vertex_link.clone();
            let rw = rewrite(&glsl, Stage::Fragment, &mut link, Options { sampling, set: 1 });
            let name = format!(
                "{label} [{target_name}{}]",
                define.map(|d| format!(", {d}")).unwrap_or_default()
            );
            match translate(&rw.text, Stage::Fragment) {
                Ok(t) => {
                    if let (Some(stem), ShaderTarget::Picture, None) = (save_as, target, define) {
                        save(&format!("{stem}.frag.glsl"), &rw.text);
                        save(&format!("{stem}.frag.wgsl"), &t.wgsl);
                    }
                    rows.push(Row {
                        name,
                        ok: true,
                        steps: steps_text(&rw.steps),
                        note: rw.notes.join("; "),
                    });
                }
                Err(f) => {
                    let at = f
                        .line
                        .and_then(|l| file_line(l, &rw, target, define, file_lines))
                        .map(|l| format!("{label}:{l}: "))
                        .unwrap_or_default();
                    rows.push(Row {
                        name,
                        ok: false,
                        steps: steps_text(&rw.steps),
                        note: format!("{}: {at}{}", f.phase, one_line(&f.message)),
                    });
                }
            }
        }
    }
    rows
}

fn print_rows(title: &str, rows: &[Row], all: bool) {
    let passed = rows.iter().filter(|r| r.ok).count();
    println!("\n### {title}: {passed} of {} pass\n", rows.len());
    println!("| shader | result | steps | note |");
    println!("|---|---|---|---|");
    for r in rows {
        if all || !r.ok {
            println!(
                "| {} | {} | {} | {} |",
                r.name,
                if r.ok { "ok" } else { "FAIL" },
                r.steps,
                r.note.replace('|', "\\|")
            );
        }
    }
    if !all && passed == rows.len() {
        println!("| (all) | ok | | |");
    }
}

/// The uniform block and the bindings of a module, as a backend would
/// read them to fill the block from names and values.
fn reflect(module: &naga::Module) -> String {
    let mut out = String::new();
    for (_, var) in module.global_variables.iter() {
        let name = var.name.as_deref().unwrap_or("?");
        let ty = &module.types[var.ty];
        let binding = var
            .binding
            .as_ref()
            .map(|b| format!("group {} binding {}", b.group, b.binding))
            .unwrap_or_else(|| "no binding".into());
        match (&var.space, &ty.inner) {
            (naga::AddressSpace::Uniform, naga::TypeInner::Struct { members, span }) => {
                let _ = writeln!(
                    out,
                    "uniform block `{}` ({binding}), {span} bytes:",
                    ty.name.as_deref().unwrap_or(name)
                );
                for m in members {
                    let inner = &module.types[m.ty].inner;
                    let _ = writeln!(
                        out,
                        "  offset {:>3}  size {:>2}  {:<22} {}",
                        m.offset,
                        inner.size(module.to_ctx()),
                        m.name.as_deref().unwrap_or("?"),
                        type_text(inner),
                    );
                }
            }
            (naga::AddressSpace::Handle, naga::TypeInner::Image { .. }) => {
                let _ = writeln!(out, "texture `{name}` ({binding})");
            }
            (naga::AddressSpace::Handle, naga::TypeInner::Sampler { .. }) => {
                let _ = writeln!(out, "sampler `{name}` ({binding})");
            }
            _ => {}
        }
    }
    for ep in &module.entry_points {
        let _ = writeln!(out, "entry point `{}` ({:?}):", ep.name, ep.stage);
        for arg in &ep.function.arguments {
            let _ = writeln!(
                out,
                "  in  {:<14} {:<10} {}",
                arg.name.as_deref().unwrap_or("?"),
                type_text(&module.types[arg.ty].inner),
                binding_text(arg.binding.as_ref())
            );
        }
        if let Some(result) = &ep.function.result {
            match &module.types[result.ty].inner {
                naga::TypeInner::Struct { members, .. } => {
                    for m in members {
                        let _ = writeln!(
                            out,
                            "  out {:<14} {:<10} {}",
                            m.name.as_deref().unwrap_or("?"),
                            type_text(&module.types[m.ty].inner),
                            binding_text(m.binding.as_ref())
                        );
                    }
                }
                inner => {
                    let _ = writeln!(
                        out,
                        "  out {:<14} {:<10} {}",
                        "(result)",
                        type_text(inner),
                        binding_text(result.binding.as_ref())
                    );
                }
            }
        }
    }
    out
}

fn binding_text(b: Option<&naga::Binding>) -> String {
    match b {
        Some(naga::Binding::Location { location, .. }) => format!("location {location}"),
        Some(naga::Binding::BuiltIn(b)) => format!("builtin {b:?}"),
        None => "-".into(),
    }
}

fn type_text(inner: &naga::TypeInner) -> String {
    use naga::{ScalarKind, TypeInner};
    let scalar = |s: &naga::Scalar| match s.kind {
        ScalarKind::Float => "f32",
        ScalarKind::Sint => "i32",
        ScalarKind::Uint => "u32",
        ScalarKind::Bool => "bool",
        _ => "?",
    };
    match inner {
        TypeInner::Scalar(s) => scalar(s).to_string(),
        TypeInner::Vector { size, scalar: s } => format!("vec{}<{}>", *size as u8, scalar(s)),
        TypeInner::Matrix { columns, rows, .. } => {
            format!("mat{}x{}<f32>", *columns as u8, *rows as u8)
        }
        other => format!("{other:?}"),
    }
}

fn main() {
    let root = root();
    println!("# shader-naga spike: report\n");
    println!("naga 31.0.1 (pinned in Cargo.toml)");

    // The vertex shader every `.eshader` draws with.
    let mut eshader_link = Link::default();
    let vertex = rewrite(
        shader::VERTEX,
        Stage::Vertex,
        &mut eshader_link,
        Options {
            sampling: Sampling::Implicit,
            set: 0,
        },
    );
    println!("\n## The `.eshader` vertex shader (`shader::VERTEX`)\n");
    match translate(&vertex.text, Stage::Vertex) {
        Ok(t) => {
            save("eshader.vert.glsl", &vertex.text);
            save("eshader.vert.wgsl", &t.wgsl);
            println!("ok, steps {}\n", steps_text(&vertex.steps));
            println!("```\n{}```", reflect(&t.module));
            println!("\n```wgsl\n{}```", t.wgsl);
        }
        Err(f) => println!("FAIL {}: {}", f.phase, f.message),
    }

    // The built-in shaders and the games'.
    let mut games = Vec::new();
    game_shaders(&root, &mut games);
    games.sort();
    let mut sources: Vec<(String, String, bool)> = Builtin::ALL
        .iter()
        .map(|b| (b.name().to_string(), b.source().to_string(), true))
        .collect();
    for path in &games {
        let label = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        sources.push((label, std::fs::read_to_string(path).expect("read"), false));
    }
    println!("\n## Built-in and game shaders\n");
    println!(
        "{} built in, {} found in the repository: {}",
        Builtin::ALL.len(),
        games.len(),
        sources
            .iter()
            .filter(|s| !s.2)
            .map(|s| s.0.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    for (sampling, title) in [
        (Sampling::Implicit, "texture2D as texture() (implicit level)"),
        (Sampling::Level0, "texture2D as textureLod(.., 0.0)"),
    ] {
        let mut rows = Vec::new();
        let started = std::time::Instant::now();
        for (label, text, _) in &sources {
            let stem = label.replace(['/', '.'], "_");
            let save_as = (sampling == Sampling::Level0).then_some(stem.as_str());
            rows.extend(run_eshader(label, text, sampling, &eshader_link, save_as));
        }
        let took = started.elapsed();
        let shaders_ok = sources
            .iter()
            .filter(|(label, _, _)| {
                rows.iter()
                    .filter(|r| r.name.starts_with(&format!("{label} [")))
                    .all(|r| r.ok)
            })
            .count();
        print_rows(title, &rows, false);
        println!(
            "\nWhole shaders (all 6 variants pass): {shaders_ok} of {}",
            sources.len()
        );
        println!(
            "\n{} translations (rewrite, GLSL in, validate, WGSL out, WGSL in, validate) in {:.1} ms, {:.2} ms each, {} build",
            rows.len(),
            took.as_secs_f64() * 1000.0,
            took.as_secs_f64() * 1000.0 / rows.len() as f64,
            if cfg!(debug_assertions) { "debug" } else { "release" }
        );
        if sampling == Sampling::Level0 {
            println!("\nSteps per shader (picture variant):\n");
            for r in rows.iter().filter(|r| r.name.ends_with("[picture]")) {
                println!("- {}: {}", r.name, r.steps);
            }
        }
    }

    // The macroquad backend's own programs.
    println!("\n## The macroquad backend's internal programs (looks.rs)\n");
    let constants = looks_constants();
    println!(
        "{} string constants read from looks.rs: {}",
        constants.len(),
        constants
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let get = |name: &str| -> String {
        constants
            .iter()
            .find(|c| c.0 == name)
            .unwrap_or_else(|| panic!("no {name} in looks.rs"))
            .1
            .clone()
    };
    // As `looks::load` pairs them.
    let relief = get("RELIEF");
    let programs: Vec<(&str, &str, String)> = vec![
        ("Add / LayerAlpha / ShadowMask", "VERTEX", get("PLAIN")),
        ("Multiply", "VERTEX", get("MULTIPLY")),
        ("Unlit", "VERTEX", get("UNLIT")),
        ("Screen", "VERTEX", get("SCREEN")),
        ("Through", "VERTEX", get("THROUGH")),
        ("Penumbra", "VERTEX", get("PENUMBRA")),
        ("NormalWrite", "VERTEX", get("NORMAL_WRITE")),
        ("AddLit", "VERTEX_AT", get("ADD_LIT").replace("RELIEF", &relief)),
        (
            "ThroughLit",
            "VERTEX_AT",
            get("THROUGH_LIT").replace("RELIEF", &relief),
        ),
        ("Opaque", "VERTEX", get("OPAQUE")),
        ("SpriteFx", "VERTEX", get("SPRITE_FX")),
        ("Placed", "VERTEX_PLACED", get("DEFAULT_FRAGMENT")),
    ];
    for sampling in [Sampling::Implicit, Sampling::Level0] {
        let mut rows = Vec::new();
        for (kind, vertex_name, fragment) in &programs {
            let mut link = Link::default();
            let v = rewrite(
                &get(vertex_name),
                Stage::Vertex,
                &mut link,
                Options { sampling, set: 0 },
            );
            let f = rewrite(fragment, Stage::Fragment, &mut link, Options { sampling, set: 1 });
            let stem = kind.split(' ').next().unwrap_or(kind).to_lowercase();
            for (stage, rw, what) in [(Stage::Vertex, &v, vertex_name), (Stage::Fragment, &f, kind)]
            {
                let name = format!(
                    "{kind}: {} ({what})",
                    if stage == Stage::Vertex { "vertex" } else { "fragment" }
                );
                match translate(&rw.text, stage) {
                    Ok(t) => {
                        if sampling == Sampling::Level0 {
                            let ext = if stage == Stage::Vertex { "vert" } else { "frag" };
                            save(&format!("looks_{stem}.{ext}.glsl"), &rw.text);
                            save(&format!("looks_{stem}.{ext}.wgsl"), &t.wgsl);
                        }
                        rows.push(Row {
                            name,
                            ok: true,
                            steps: steps_text(&rw.steps),
                            note: rw.notes.join("; "),
                        });
                    }
                    Err(e) => rows.push(Row {
                        name,
                        ok: false,
                        steps: steps_text(&rw.steps),
                        note: format!(
                            "{}: line {:?}: {} {}",
                            e.phase,
                            e.line,
                            one_line(&e.message),
                            rw.notes.join("; ")
                        ),
                    }),
                }
            }
        }
        print_rows(
            match sampling {
                Sampling::Implicit => "internal programs, texture() (implicit level)",
                Sampling::Level0 => "internal programs, textureLod(.., 0.0)",
            },
            &rows,
            sampling == Sampling::Level0,
        );
    }

    probes::run(&eshader_link);
    probes::extra();
}

/// Shared with `probes`: translate one `.eshader` text (picture, no
/// define), the rewrite's output with it.
pub fn eshader_once(
    label: &str,
    text: &str,
    sampling: Sampling,
    link: &Link,
) -> Result<(Rewritten, Result<(naga::Module, String), (String, Option<u32>, &'static str)>), String>
{
    let code = ShaderCode::parse(label, text).map_err(|e| e.to_string())?;
    let glsl = engine_glsl(&code, ShaderTarget::Picture, None);
    let mut link = link.clone();
    let rw = rewrite(&glsl, Stage::Fragment, &mut link, Options { sampling, set: 1 });
    let file_lines = text.lines().count() as u32;
    let result = match translate(&rw.text, Stage::Fragment) {
        Ok(t) => Ok((t.module, t.wgsl)),
        Err(f) => Err((
            f.message,
            f.line
                .and_then(|l| file_line(l, &rw, ShaderTarget::Picture, None, file_lines)),
            f.phase,
        )),
    };
    Ok((rw, result))
}

pub fn reflect_text(module: &naga::Module) -> String {
    reflect(module)
}

pub fn flat(text: &str) -> String {
    one_line(text)
}

pub fn save_out(name: &str, text: &str) {
    save(name, text)
}

/// GLSL straight to naga, no rewrite: the WGSL, or what naga says.
pub fn raw_glsl(glsl: &str, vertex: bool, defines: &[(&str, &str)]) -> Result<String, String> {
    let stage = if vertex {
        naga::ShaderStage::Vertex
    } else {
        naga::ShaderStage::Fragment
    };
    let mut options = naga::front::glsl::Options::from(stage);
    for (k, v) in defines {
        options.defines.insert(k.to_string(), v.to_string());
    }
    let mut frontend = naga::front::glsl::Frontend::default();
    let module = frontend.parse(&options, glsl).map_err(|errors| {
        let text = errors
            .errors
            .iter()
            .map(|e| e.kind.to_string())
            .collect::<Vec<_>>()
            .join(" | ");
        format!("glsl parse: {text}")
    })?;
    let info = validator()
        .validate(&module)
        .map_err(|e| format!("validate: {}", chain(e.as_inner())))?;
    naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|e| format!("wgsl write: {}", chain(&e)))
}

/// WGSL through naga's WGSL front end and validator.
pub fn raw_wgsl(wgsl: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(wgsl)
        .map_err(|e| format!("wgsl parse: {}", one_line(&e.emit_to_string(wgsl))))?;
    validator()
        .validate(&module)
        .map(|_| ())
        .map_err(|e| format!("validate: {}", chain(e.as_inner())))
}
