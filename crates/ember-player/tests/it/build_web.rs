//! `scripts/build-web.sh`: where it finds the wasm, and which output
//! folders it refuses to empty. Run in a small workspace of its own, with
//! stand-ins for cargo, rustup and wasm-bindgen.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Workspace(PathBuf);

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn program(path: &Path, text: &str) {
    put(path, &format!("#!/bin/sh\n{text}\n"));
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Workspace {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("build-web")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        put(
            &root.join("scripts/build-web.sh"),
            include_str!("../../../../scripts/build-web.sh"),
        );
        put(
            &root.join("Cargo.lock"),
            "name = \"wasm-bindgen\"\nversion = \"1.2.3\"\n",
        );
        put(&root.join("game/Cargo.toml"), "");
        put(&root.join("game/web/index.html"), "the page");
        put(&root.join("home/letter.txt"), "mine");
        program(
            &root.join("bin/cargo"),
            "[ \"$1\" = build ] || exit 0\n\
             out=\"${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/web\"\n\
             mkdir -p \"$out\" && echo wasm > \"$out/game.wasm\"",
        );
        program(&root.join("bin/rustup"), "echo wasm32-unknown-unknown");
        program(
            &root.join("target/tools/bin/wasm-bindgen"),
            "[ \"$1\" = --version ] && echo 'wasm-bindgen 1.2.3' && exit\n\
             while [ $# -gt 1 ]; do [ \"$1\" = --out-dir ] && out=\"$2\"; shift; done\n\
             cp \"$1\" \"$out/game_bg.wasm\"",
        );
        Self(root)
    }

    /// Run it with `--out out`; whether it went well, and what it said.
    fn build(&self, out: &str, target_dir: Option<&str>) -> (bool, String) {
        let path = std::env::var("PATH").unwrap();
        let mut run = Command::new("bash");
        run.current_dir(&self.0)
            .args(["scripts/build-web.sh", "game", "--crate-dir", "game"])
            .args(["--out", out])
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("HOME", self.0.join("home"))
            .env_remove("CARGO_TARGET_DIR");
        if let Some(dir) = target_dir {
            run.env("CARGO_TARGET_DIR", dir);
        }
        let done = run.output().unwrap();
        let said = [done.stdout, done.stderr].concat();
        (
            done.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    fn has(&self, path: &str) -> bool {
        self.0.join(path).exists()
    }
}

#[test]
fn a_build_replaces_the_one_before() {
    let w = Workspace::new("again");
    for _ in 0..2 {
        let (went, said) = w.build("dist/web", None);
        assert!(went, "{said}");
        assert!(w.has("dist/web/index.html") && w.has("dist/web/game_bg.wasm"));
        put(&w.0.join("dist/web/old.txt"), "");
    }
    // An empty folder, and one with only hidden files, are free.
    put(&w.0.join("kept/.gitkeep"), "");
    let (went, said) = w.build("kept", None);
    assert!(went, "{said}");
    // A build cut short has no page yet.
    put(&w.0.join("half/game_bg.wasm"), "");
    let (went, said) = w.build("half", None);
    assert!(went && w.has("half/index.html"), "{said}");
    // In cargo's target folder, what a CI cache kept of a build is one.
    put(&w.0.join("target/player-web/game/scripts/coin.luau"), "");
    let (went, said) = w.build("target/player-web/game", None);
    assert!(went && w.has("target/player-web/game/index.html"), "{said}");
    assert!(!w.has("target/player-web/game/scripts"));
}

#[test]
fn a_folder_that_is_no_build_is_not_emptied() {
    let w = Workspace::new("refused");
    put(&w.0.join("photos/cat.png"), "");
    // A page of the game's own does not make its folder a build.
    put(&w.0.join("game/index.html"), "");
    for (out, kept) in [
        ("photos", "photos/cat.png"),
        ("home", "home/letter.txt"),
        ("target", "target/tools/bin/wasm-bindgen"),
        (".", "scripts/build-web.sh"),
        ("game", "game/Cargo.toml"),
        ("game/../game/web/..", "game/Cargo.toml"),
    ] {
        let (went, said) = w.build(out, None);
        assert!(w.has(kept), "{out}: {kept} is gone\n{said}");
        assert!(!went && said.contains("ERROR: --out"), "{out}: {said}");
        assert!(!said.contains("Building"), "told before the build: {said}");
    }
}

#[test]
fn the_wasm_is_found_in_cargos_own_target_folder() {
    let w = Workspace::new("target-dir");
    let elsewhere = w.0.join("elsewhere");
    let (went, said) = w.build("dist/a", Some(elsewhere.to_str().unwrap()));
    assert!(went && w.has("dist/a/game_bg.wasm"), "{said}");
    // Cargo reads one that is not absolute from where it runs.
    let (went, said) = w.build("dist/b", Some("beside"));
    assert!(went && w.has("beside/wasm32-unknown-unknown"), "{said}");
}
