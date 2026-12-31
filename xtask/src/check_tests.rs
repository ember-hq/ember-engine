//! Keeps the large crates' integration tests in one program each. Every
//! file in `tests/` is linked and started on its own, so a new test goes in
//! `tests/it/` and is named in `tests/it/main.rs`. The files listed here
//! need a program to themselves.

use std::path::Path;

/// The crates that keep their tests in `tests/it`, and the files that
/// cannot share a program.
const CRATES: &[(&str, &[&str])] = &[
    (
        "ember-editor",
        &[
            // Set an environment variable for the whole process.
            "app_aseprite",
            "app_plugins",
            "app_project",
            "quiet_play",
            // Changes the theme of the whole process.
            "app_prefs",
            // Measure time.
            "demo",
            "perf_budget",
            // Named by the Makefile and CI.
            "game_test",
            "picture_approval",
            "pictures",
        ],
    ),
    ("ember-matter", &["lumps", "speed"]),
    (
        "ember-player",
        &[
            // Take the process's log.
            "appcheck",
            "carvecheck",
            "fellcheck",
            "physicscheck",
            "touchcheck",
            "webcheck",
            // Sets an environment variable.
            "saves",
            // Measure time.
            "chunkcheck",
            "profiler",
            "snowcheck",
            "wintercheck",
        ],
    ),
    (
        "ember-scene",
        &[
            // Measure time.
            "matter_lumps",
            "matter_speed",
            "matter_touch_speed",
            "matter_window",
        ],
    ),
    ("ember-script", &[]),
    ("ember-ui", &[]),
];

pub fn run() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates");
    let mut wrong = Vec::new();
    for (krate, apart) in CRATES {
        let tests = root.join(krate).join("tests");
        let main = std::fs::read_to_string(tests.join("it/main.rs"))
            .map_err(|e| format!("{krate}: tests/it/main.rs: {e}"))?;
        for name in rust_files(&tests)? {
            if !apart.contains(&name.as_str()) {
                wrong.push(format!(
                    "{krate}: move tests/{name}.rs into tests/it/ (or list it in check_tests.rs)"
                ));
            }
        }
        // A file nobody names is a test nobody runs.
        for name in rust_files(&tests.join("it"))? {
            if name != "main" && !main.lines().any(|l| l == format!("mod {name};")) {
                wrong.push(format!(
                    "{krate}: add `mod {name};` to tests/it/main.rs, or it never runs"
                ));
            }
        }
    }
    if wrong.is_empty() {
        println!("check-tests: OK");
        Ok(())
    } else {
        Err(format!("check-tests:\n  {}", wrong.join("\n  ")))
    }
}

/// The names of the `.rs` files right in `dir`, without the extension.
fn rust_files(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| {
            let path = e.ok()?.path();
            let rust = path.extension().is_some_and(|x| x == "rs");
            rust.then(|| path.file_stem()?.to_str().map(String::from))?
        })
        .collect();
    names.sort();
    Ok(names)
}
