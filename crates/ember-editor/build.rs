//! Help's guides (ADR-117): every `docs/guides/*.md` of the repository,
//! embedded in the editor. Writes `$OUT_DIR/guides.rs`, a list of
//! `(name, include_str!(path))` sorted by name, so a new guide needs no
//! code.

use std::path::PathBuf;

fn main() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    println!(
        "cargo:rustc-env=EMBER_SHOWN_VERSION={}",
        version.replace('+', ".")
    );
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let guides = manifest.join("../../docs/guides");
    println!("cargo:rerun-if-changed={}", guides.display());
    let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(&guides)
        .map(|dir| {
            dir.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "md"))
                .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut out = String::from(
        "/// Every guide of `docs/guides`: its file name without `.md`, and its text.\n\
         pub const GUIDES: &[(&str, &str)] = &[\n",
    );
    for (name, path) in &names {
        println!("cargo:rerun-if-changed={}", path.display());
        let path = path.canonicalize().unwrap_or_else(|_| path.clone());
        out += &format!(
            "    ({name:?}, include_str!({:?})),\n",
            path.display().to_string()
        );
    }
    out += "];\n";
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("guides.rs");
    std::fs::write(dest, out).expect("write guides.rs");
}
