//! Plugins from a git address (ADR-148), against repositories made here
//! and reached by `file://`: `ember-editor plugins` gets one, keeps its
//! commit in `plugins.lock`, says what a newer version changed, does
//! not write over what the game changed, and gets a lost one again.

use ember_assets::plugins::{PLUGINS_LOCK, PluginsFile};
use ember_editor::plugin_git::{Address, Edited, Lock, check, install, look, missing};
use ember_editor::plugins::{Listing, add, remove, set_enabled};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

struct Place(PathBuf);

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Place {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ember-editor-plugin-git-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("game")).unwrap();
        write(
            &dir,
            "game/game.eproject",
            r#"(name: "G", slug: "g", main_scene: "main.escene")"#,
        );
        write(
            &dir,
            "game/main.escene",
            r#"(format: 1, uid: "uid://m", nodes: [(name: "Main", class: "Node2D")])"#,
        );
        Self(dir)
    }
    fn game(&self) -> PathBuf {
        self.0.join("game")
    }
    fn trash(&self) -> PathBuf {
        self.0.join("trash")
    }
    /// The address of the repository in the folder `name`.
    fn url(&self, name: &str) -> String {
        let path = self.0.join(name).display().to_string().replace('\\', "/");
        format!("file:///{}", path.trim_start_matches('/'))
    }
    fn look(&self, name: &str) -> Vec<ember_editor::plugin_git::Offer> {
        look(&Address::parse(&self.url(name)).unwrap()).unwrap()
    }
    /// `ember-editor plugins <game> …`: the exit code and what it said.
    fn cli(&self, words: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_ember-editor"))
            .arg("plugins")
            .arg(self.game())
            .args(words)
            .env("EMBER_TRASH_DIR", self.trash())
            .env("EMBER_EDITOR_HOME", self.0.join("home"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        (
            out.status.code().unwrap(),
            text + &String::from_utf8_lossy(&out.stderr),
        )
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=Tester", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(["-c", "core.hooksPath=none", "-c", "core.autocrlf=false"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {err}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", message]);
    git(repo, &["rev-parse", "HEAD"])
}

fn manifest(name: &str, version: &str) -> String {
    format!("(name: {name:?}, version: {version:?})")
}

/// A repository of two plugins, `lamp` 1.0.0 and `sway` 0.1.0, and a
/// file of its own.
fn kits(place: &Place) -> PathBuf {
    let repo = place.0.join("kits");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo, "readme.md", "Kits");
    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "1.0.0"));
    write(&repo, "plugins/lamp/lamp.luau", "return 1\n");
    write(&repo, "plugins/lamp/tests/plugin.ron", "not one of its own");
    write(&repo, "plugins/sway/plugin.ron", &manifest("Sway", "0.1.0"));
    commit(&repo, "Two plugins");
    repo
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

#[test]
fn an_address_gives_its_plugins_and_the_lock_keeps_the_commit() {
    let place = Place::new("add");
    let (repo, game, trash) = (kits(&place), place.game(), place.trash());
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let offers = place.look("kits");
    let ids: Vec<&str> = offers.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["lamp", "sway"]);
    assert!(!game.join("plugins").exists(), "looking changes nothing");

    let done = install(&game, &offers[0], &trash).unwrap();
    assert_eq!((done.id.as_str(), done.updated), ("lamp", false));
    assert_eq!(read(&game, "plugins/lamp/lamp.luau"), "return 1\n");
    assert!(PluginsFile::load(&game).unwrap().is_enabled("lamp"));
    let lock = Lock::load(&game).unwrap();
    let source = &lock.plugins["lamp"];
    assert_eq!(source.commit, head);
    assert_eq!(source.folder, "plugins/lamp");
    assert_eq!((source.version.as_str(), source.at.as_str()), ("1.0.0", ""));
    let listing = Listing::read(&game, &[]);
    assert_eq!(listing.get("lamp").unwrap().source.as_ref(), Some(source));

    // No build takes the file: it may name a private repository.
    let shipped = ember_assets::project::shipped_files(&game).unwrap();
    assert!(shipped.contains(&"plugins/lamp/lamp.luau".to_string()));
    assert!(!shipped.contains(&PLUGINS_LOCK.to_string()), "{shipped:?}");

    // From a folder again, or gone: where it came from is forgotten.
    install(&game, &offers[1], &trash).unwrap();
    add(&game, &repo.join("plugins/lamp"), &trash).unwrap();
    let lock = Lock::load(&game).unwrap();
    assert_eq!(lock.plugins.keys().collect::<Vec<_>>(), ["sway"]);
    remove(&game, "sway", &trash).unwrap();
    assert!(!game.join(PLUGINS_LOCK).exists(), "it names nothing");
}

#[test]
fn a_branch_a_tag_a_folder_and_a_page_name_what_to_take() {
    let place = Place::new("at");
    let repo = kits(&place);
    let first = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["tag", "-a", "v1", "-m", "One"]);
    git(&repo, &["checkout", "-q", "-b", "wip/next"]);
    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "2.0.0"));
    let next = commit(&repo, "Next");
    git(&repo, &["checkout", "-q", "main"]);
    let url = place.url("kits");
    let take = |at: &str, folder: &str| {
        let address = Address::parse(&url).unwrap().at(at).unwrap();
        look(&address.folder(folder).unwrap())
    };
    let lamp = take("wip/next", "plugins/lamp").unwrap();
    assert_eq!(lamp.len(), 1);
    assert_eq!(lamp[0].source.commit, next);
    assert_eq!(lamp[0].source.version, "2.0.0");
    // A tag with a message is an object of its own: its commit is kept.
    assert_eq!(take("v1", "plugins/sway").unwrap()[0].source.commit, first);
    assert_eq!(take(&next[..10], "plugins").unwrap().len(), 2);
    let e = take("nope", "").unwrap_err();
    assert!(e.contains("no branch, tag or commit `nope`"), "{e}");
    let e = take("", "docs").unwrap_err();
    assert!(e.contains("`docs` holds no plugin"), "{e}");
    let e = look(&Address::parse(&place.url("nothing")).unwrap()).unwrap_err();
    assert!(e.contains("no repository there"), "{e}");

    // A tag stays where it is: nothing newer is offered.
    let game = place.game();
    install(
        &game,
        &take("v1", "plugins/lamp").unwrap()[0],
        &place.trash(),
    )
    .unwrap();
    assert_eq!(check(&game, None).unwrap()[0].result, Ok(None));
}

#[test]
fn a_repository_that_is_one_plugin_is_taken_whole() {
    let place = Place::new("whole");
    let repo = place.0.join("Dev_Tool");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo, "plugin.ron", &manifest("Dev Tool", "1.0"));
    write(&repo, "scripts/menu.luau", "return {}\n");
    write(&repo, ".github/ci.yml", "hidden");
    commit(&repo, "First");
    let offers = place.look("Dev_Tool");
    assert_eq!(offers.len(), 1);
    let game = place.game();
    install(&game, &offers[0], &place.trash()).unwrap();
    assert!(game.join("plugins/dev-tool/scripts/menu.luau").is_file());
    assert!(!game.join("plugins/dev-tool/.github").exists());
    write(&repo, "plugin.ron", &manifest("Dev Tool", "1.1"));
    commit(&repo, "Second");
    let checked = check(&game, None).unwrap();
    let update = checked[0].result.clone().unwrap().unwrap();
    assert_eq!(update.version(), "1.1");
    assert_eq!(update.edited, Edited::No);
}

#[test]
fn an_update_says_what_changed_and_what_the_game_changed() {
    let place = Place::new("update");
    let (repo, game, trash) = (kits(&place), place.game(), place.trash());
    for offer in place.look("kits") {
        install(&game, &offer, &trash).unwrap();
    }
    set_enabled(&game, "lamp", false).unwrap();
    let of = |id: &str| {
        let checked = check(&game, Some(id)).unwrap();
        assert_eq!(checked.len(), 1);
        checked[0].result.clone()
    };
    assert_eq!(of("lamp"), Ok(None));

    // A commit with no new version is not offered.
    write(&repo, "plugins/lamp/lamp.luau", "return 2\n");
    commit(&repo, "Make the lamp warmer");
    assert_eq!(of("lamp"), Ok(None));

    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "1.1.0"));
    commit(&repo, "Release the lamp");
    write(&repo, "readme.md", "Better kits");
    commit(&repo, "Say more in the readme");
    let update = of("lamp").unwrap().unwrap();
    assert_eq!((update.have.as_str(), update.version()), ("1.0.0", "1.1.0"));
    assert_eq!(
        update.change_lines(),
        ["Release the lamp", "Make the lamp warmer"],
        "only what touched it"
    );
    assert_eq!(
        (update.edited.clone(), update.warning()),
        (Edited::No, None)
    );
    assert_eq!(of("sway"), Ok(None));

    // Line ends git turned are not a change; a changed file and a new
    // one are.
    write(&game, "plugins/lamp/lamp.luau", "return 1\r\n");
    assert_eq!(of("lamp").unwrap().unwrap().edited, Edited::No);
    write(&game, "plugins/lamp/lamp.luau", "return 9\n");
    write(&game, "plugins/lamp/mine.luau", "return 0\n");
    let update = of("lamp").unwrap().unwrap();
    let changed = Edited::Files(vec!["lamp.luau".into(), "mine.luau".into()]);
    assert_eq!(update.edited, changed);

    install(&game, &update.offer, &trash).unwrap();
    assert_eq!(read(&game, "plugins/lamp/lamp.luau"), "return 2\n");
    assert_eq!(read(&trash, "lamp/lamp.luau"), "return 9\n");
    assert!(
        !PluginsFile::load(&game).unwrap().is_enabled("lamp"),
        "still off"
    );
    assert_eq!(of("lamp"), Ok(None));

    // A rewritten history: the update is there, what changed is not.
    git(&repo, &["checkout", "-q", "--orphan", "fresh"]);
    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "3.0.0"));
    commit(&repo, "Start again");
    git(&repo, &["branch", "-q", "-M", "main"]);
    git(&repo, &["reflog", "expire", "--expire=now", "--all"]);
    git(&repo, &["gc", "-q", "--prune=now"]);
    let update = of("lamp").unwrap().unwrap();
    assert_eq!((update.changes, update.edited), (None, Edited::Unknown));

    // The plugin's folder is gone from the repository.
    git(&repo, &["rm", "-rq", "plugins/lamp"]);
    commit(&repo, "No more lamp");
    let e = of("lamp").unwrap_err();
    assert!(e.contains("no longer has `plugins/lamp`"), "{e}");
}

#[test]
fn a_plugin_whose_folder_is_gone_is_got_again_as_it_was() {
    let place = Place::new("restore");
    let (repo, game, trash) = (kits(&place), place.game(), place.trash());
    install(&game, &place.look("kits")[0], &trash).unwrap();
    set_enabled(&game, "lamp", false).unwrap();
    assert!(missing(&game, None).unwrap().is_empty());
    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "1.1.0"));
    write(&repo, "plugins/lamp/lamp.luau", "return 2\n");
    commit(&repo, "Newer");
    std::fs::remove_dir_all(game.join("plugins/lamp")).unwrap();
    let before = read(&game, PLUGINS_LOCK);

    let (code, said) = place.cli(&["restore"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("restored lamp from "), "{said}");
    assert_eq!(read(&game, "plugins/lamp/lamp.luau"), "return 1\n");
    assert_eq!(read(&game, PLUGINS_LOCK), before);
    assert!(!PluginsFile::load(&game).unwrap().is_enabled("lamp"));
    let (code, said) = place.cli(&["restore"]);
    assert!(code == 0 && said.contains("nothing to restore"), "{said}");
}

#[test]
fn the_command_adds_reports_and_updates() {
    let place = Place::new("cli");
    let (repo, game) = (kits(&place), place.game());
    let url = place.url("kits");
    let (code, said) = place.cli(&["add", &url]);
    assert_eq!(code, 1);
    assert!(said.contains("holds 2 plugins"), "{said}");
    assert!(said.contains("plugins/lamp, plugins/sway"), "{said}");
    let (code, said) = place.cli(&["add", &url, "--folder", "plugins/lamp"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("added lamp 1.0.0 from "), "{said}");
    let (code, said) = place.cli(&["updates"]);
    assert_eq!((code, said.trim()), (0, "lamp: up to date"));

    write(&repo, "plugins/lamp/plugin.ron", &manifest("Lamp", "1.1.0"));
    commit(&repo, "Brighter");
    let (code, said) = place.cli(&["updates"]);
    assert_eq!(
        (code, said.as_str()),
        (0, "lamp: 1.0.0 -> 1.1.0\n  - Brighter\n")
    );

    // Over what the game changed only when told to.
    write(&game, "plugins/lamp/lamp.luau", "return 9\n");
    let (code, said) = place.cli(&["update", "lamp"]);
    assert_eq!(code, 1);
    assert!(
        said.contains("changed its copy: lamp.luau. --replace"),
        "{said}"
    );
    assert_eq!(read(&game, "plugins/lamp/lamp.luau"), "return 9\n");
    let (code, said) = place.cli(&["update", "lamp", "--replace"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(read(&game, "plugins/lamp/lamp.luau"), "return 1\n");
    assert_eq!(read(&place.trash(), "lamp/lamp.luau"), "return 9\n");
    let (code, said) = place.cli(&["update", "lamp"]);
    assert_eq!((code, said.trim()), (0, "lamp is up to date"));
    let (_, said) = place.cli(&[]);
    assert!(
        said.contains("Lamp 1.1.0") && said.contains(", at "),
        "{said}"
    );

    // A lock file that does not read: said, and nothing is moved.
    write(&game, PLUGINS_LOCK, "<<<<<<< ours");
    let (code, said) = place.cli(&["remove", "lamp"]);
    assert!(code == 1 && said.contains("plugins.lock"), "{said}");
    assert!(game.join("plugins/lamp/plugin.ron").is_file());
    let report = ember_editor::check::check(&game, ember_core::ClassDB::new()).unwrap();
    let said: Vec<String> = report.problems.iter().map(|p| p.to_string()).collect();
    assert!(
        said.iter().any(|p| p.starts_with("plugins.lock")),
        "{said:?}"
    );
}
