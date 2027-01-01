//! Builds Luau's `Analysis` library and our C interface to it. The rest of
//! Luau comes from `mlua-sys`: the versions must match (`vendor/`).

use std::path::PathBuf;

fn main() {
    let vendor = PathBuf::from("vendor");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=cpp");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        // Third-party code, and far too slow to use unoptimized.
        .opt_level(2)
        .warnings(false)
        // MSVC: C++ exceptions, and room for Analysis's large objects.
        .flag_if_supported("/EHsc")
        .flag_if_supported("/bigobj")
        .flag_if_supported("/utf-8")
        // As mlua builds the libraries this one calls.
        .define("LUA_API", "extern \"C\"")
        .define("LUA_VECTOR_SIZE", "3")
        .define("LUAI_MAXCSTACK", "1000000");
    for part in [
        "Analysis", "Ast", "Common", "Config", "Compiler", "VM", "Bytecode",
    ] {
        build.include(vendor.join(part).join("include"));
    }
    let sources = std::fs::read_dir(vendor.join("Analysis/src")).expect("vendored sources");
    let mut sources: Vec<PathBuf> = sources
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    sources.sort();
    build.files(sources).file("cpp/shim.cpp");
    build.compile("emberluauanalysis");
}
