//! Plugins from a git address (ADR-148): getting one, the lock file
//! that keeps which commit the game took, and what a newer one changed.
//!
//! - [`Address`]: what somebody pastes: a repository, or the page of
//!   one of its folders as GitHub and GitLab show it.
//! - [`look`]: the plugins an address holds, copied to a temporary
//!   folder: an [`Offer`] each. Nothing of the game's is touched.
//! - [`install`]: put an offer in the game and write `plugins.lock`.
//! - [`check`]: ask each address for a newer version: an [`Update`],
//!   with what changed and what the game changed in its own copy.
//! - [`missing`]: get again the locked commit of a plugin whose folder
//!   is gone.
//!
//! Everything but [`install`] waits for the network, so the editor runs
//! it on a thread. It runs the `git` program of the computer, which
//! has the sign-ins of the person using it. What is read here may come
//! from anybody (a lock file travels with a game), so an address is
//! https, ssh or a file and nothing else, and no hook or prompt runs.

use crate::plugins::{Added, copy_in, newer};
use ember_assets::plugins::{
    PLUGIN_FILE, PLUGINS_DIR, PLUGINS_LOCK, PluginManifest, game_plugins, is_plugin_id,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long one git command may take.
const PATIENCE: Duration = Duration::from_secs(300);

/// How many changes an update lists before "and N more".
pub const CHANGES_SHOWN: usize = 6;

// --- Addresses --------------------------------------------------------------

/// A repository somebody named, and what they want of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Address {
    pub url: String,
    /// The branch, tag or commit to take; empty: the repository's own
    /// main branch.
    pub at: String,
    /// The folder to look in; empty: all of it.
    pub folder: String,
    /// `main/plugins/kit`, from a page's address: a branch or tag and a
    /// folder, told apart once the repository's branches are known.
    tree: String,
}

impl Address {
    /// Whether `text` is meant as an address, not a folder or an id.
    pub fn is_one(text: &str) -> bool {
        text.contains("://") || scp_host(text).is_some()
    }

    /// Read what was pasted.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let mut url = text.trim_end_matches('/').to_string();
        let mut tree = String::new();
        if url.starts_with("https://") {
            // What a page's address has after the repository.
            let end = url.find(['?', '#']).unwrap_or(url.len());
            url.truncate(end);
            if let Some((repo, rest)) = url.split_once("/tree/") {
                tree = rest.trim_matches('/').to_string();
                url = repo.trim_end_matches("/-").to_string();
            }
            url = url.trim_end_matches('/').to_string();
        }
        check_url(&url)?;
        Ok(Self {
            url,
            tree,
            ..Self::default()
        })
    }

    /// Take the branch, tag or commit `at`.
    pub fn at(mut self, at: &str) -> Result<Self, String> {
        check_at(at)?;
        self.at = at.to_string();
        Ok(self)
    }

    /// Look only in the folder `folder` of the repository.
    pub fn folder(mut self, folder: &str) -> Result<Self, String> {
        let folder = folder.trim_matches('/');
        check_folder(folder)?;
        self.folder = folder.to_string();
        Ok(self)
    }
}

/// `git@github.com:me/kit`: the host, for the short form of an ssh
/// address.
fn scp_host(text: &str) -> Option<&str> {
    let (user, rest) = text.split_once('@')?;
    let (host, path) = rest.split_once(':')?;
    let plain = |s: &str| !s.is_empty() && !s.contains(['/', '\\', ' ']);
    (plain(user) && plain(host) && !path.is_empty()).then_some(host)
}

fn check_url(url: &str) -> Result<(), String> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("{url:?} is not an address: it has a space in it"));
    }
    let bad_host = |host: &str| host.is_empty() || host.starts_with('-');
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next().unwrap_or_default();
        let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
        match scheme {
            "file" => return Ok(()),
            "https" | "ssh" => {}
            _ => {
                return Err(format!(
                    "{scheme}:// is not taken: an address starts with https:// or ssh://, or is \
                     like git@github.com:me/kit"
                ));
            }
        }
        // plugins.lock is a file of the game, which others read.
        if user.contains(':') || (scheme == "https" && !user.is_empty()) {
            return Err(
                "leave the sign-in out of the address: it would be written in the game's files. \
                 Git's own sign-in is used"
                    .into(),
            );
        }
        if bad_host(host) || user.starts_with('-') || !rest.contains('/') {
            return Err(format!("{url} names no repository"));
        }
        return Ok(());
    }
    match scp_host(url) {
        Some(host) if !bad_host(host) && !url.starts_with('-') => Ok(()),
        _ => Err(format!(
            "{url:?} is not an address: one starts with https:// or ssh://, or is like \
             git@github.com:me/kit"
        )),
    }
}

/// A branch, tag or commit, as git names them.
fn check_at(at: &str) -> Result<(), String> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c);
    if at.starts_with('-') || at.contains("..") || at.contains("@{") || at.contains(odd) {
        return Err(format!("{at:?} is not a branch, a tag or a commit"));
    }
    Ok(())
}

/// A folder inside the repository.
fn check_folder(folder: &str) -> Result<(), String> {
    let bad = |part: &str| part.is_empty() || part.starts_with('.');
    let odd = |c: char| c.is_control() || c == '\\' || c == ':';
    if !folder.is_empty() && (folder.split('/').any(bad) || folder.contains(odd)) {
        return Err(format!("{folder:?} is not a folder of a repository"));
    }
    Ok(())
}

fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// The id of a plugin that is the whole repository: the repository's
/// name, as a plugin's folder may be called.
fn repo_id(url: &str) -> String {
    let name = url.trim_end_matches('/').rsplit(['/', ':']).next();
    let name = name.unwrap_or_default().trim_end_matches(".git");
    name.to_lowercase().replace(['_', '.', ' '], "-")
}

/// An address as people read it: `github.com/me/kit`.
pub fn short(url: &str) -> String {
    let text = url.trim_end_matches(".git");
    if let Some((_, rest)) = text.split_once("://") {
        return rest
            .rsplit_once('@')
            .map_or(rest, |(_, host)| host)
            .to_string();
    }
    match text.split_once('@') {
        Some((_, rest)) => rest.replacen(':', "/", 1),
        None => text.to_string(),
    }
}

// --- The lock file ----------------------------------------------------------

/// Where one plugin of the game came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub address: String,
    /// The branch, tag or commit asked for; empty: the main branch.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// Its folder in the repository; empty: the plugin is all of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// Its version, for people to read.
    pub version: String,
    /// The commit the game has.
    pub commit: String,
}

impl Source {
    /// The commit as people read it.
    pub fn short_commit(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }

    /// "github.com/me/kits, at 1a2b3c4".
    pub fn words(&self) -> String {
        format!("{}, at {}", short(&self.address), self.short_commit())
    }

    fn check(&self) -> Result<(), String> {
        check_url(&self.address)?;
        check_at(&self.at)?;
        check_folder(&self.folder)?;
        if !is_commit(&self.commit) {
            return Err(format!("{:?} is not a commit", self.commit));
        }
        Ok(())
    }
}

/// `plugins.lock`: the plugins of the game that came from an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    #[serde(default = "lock_format")]
    pub format: u32,
    #[serde(default)]
    pub plugins: BTreeMap<String, Source>,
}

/// The newest form of the lock file this build reads.
const LOCK_FORMAT: u32 = 1;

fn lock_format() -> u32 {
    LOCK_FORMAT
}

impl Default for Lock {
    fn default() -> Self {
        Self {
            format: LOCK_FORMAT,
            plugins: BTreeMap::new(),
        }
    }
}

impl Lock {
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let bad = |m: String| format!("{PLUGINS_LOCK}: {m}");
        let lock: Self = ron::from_str(text).map_err(|e| bad(e.to_string()))?;
        if lock.format == 0 || lock.format > LOCK_FORMAT {
            return Err(bad(format!(
                "format {} (this build reads up to {LOCK_FORMAT})",
                lock.format
            )));
        }
        for (id, source) in &lock.plugins {
            if !is_plugin_id(id) {
                return Err(bad(format!(
                    "the plugin id {id:?} must be lowercase letters, digits and `-`"
                )));
            }
            source.check().map_err(|e| bad(format!("`{id}`: {e}")))?;
        }
        Ok(lock)
    }

    pub fn to_ron(&self) -> String {
        let style = ron::ser::PrettyConfig::default().new_line("\n".into());
        let body = ron::ser::to_string_pretty(self, style).expect("plain data serializes");
        format!(
            "// Where the plugins in plugins/ came from, written by the Ember editor.\n\
             // Commit it with them.\n{body}\n"
        )
    }

    /// The lock file of the game in `root`; one that is not there is
    /// empty.
    pub fn load(root: &Path) -> Result<Self, String> {
        let file = root.join(PLUGINS_LOCK);
        match std::fs::read_to_string(&file) {
            Ok(text) => Self::from_ron(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    /// Write it whole, or take it away when it names nothing.
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let file = root.join(PLUGINS_LOCK);
        let bad = |e: std::io::Error| format!("{}: {e}", file.display());
        if self.plugins.is_empty() {
            return match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(bad(e)),
                _ => Ok(()),
            };
        }
        let part = root.join(format!(".{PLUGINS_LOCK}.part"));
        std::fs::write(&part, self.to_ron()).map_err(bad)?;
        std::fs::rename(&part, &file).map_err(bad)
    }

    /// Forget where `id` came from, if that is known: its copy is now
    /// from somewhere else, or gone.
    pub fn forget(mut self, root: &Path, id: &str) -> Result<(), String> {
        match self.plugins.remove(id) {
            Some(_) => self.save(root),
            None => Ok(()),
        }
    }
}

// --- Running git ------------------------------------------------------------

/// A folder of ours in the system's temporary one, gone when dropped.
#[derive(Debug)]
struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Self, String> {
        static N: AtomicU32 = AtomicU32::new(0);
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "ember-plugins-{}-{}-{since}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        // Private plugins stay private on a computer others use.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        // Not `recursive`: a folder that is there is not ours.
        make.create(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run git with `args` in `dir`; what it printed.
fn git(dir: &Path, index: Option<&Path>, args: &[&OsStr]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    // A git hook that runs the editor has these set, for its own
    // repository.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ] {
        command.env_remove(name);
    }
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let hooks = dir.join("no-hooks");
    let mut hooks_path = std::ffi::OsString::from("core.hooksPath=");
    hooks_path.push(&hooks);
    command
        .current_dir(dir)
        .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
        // It fails with a reason where it would ask and wait.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(hooks_path)
        // A link in the repository is a small text file here: it leads
        // nowhere.
        .args(["-c", "core.symlinks=false"])
        .args(["-c", "core.autocrlf=false"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "gc.auto=0"])
        .args(["-c", "maintenance.auto=false"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // The same for ssh, unless the person has a command of their own.
    let own_ssh = ["GIT_SSH_COMMAND", "GIT_SSH"]
        .iter()
        .any(|v| std::env::var_os(v).is_some());
    if !own_ssh && !has_ssh_command() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    quiet(&mut command);
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            "git is not on this computer: plugins from an address need it (git-scm.com)".into()
        }
        _ => format!("git did not start: {e}"),
    })?;
    // Both pipes are read as they fill, or git would wait on a full one.
    fn drain(
        pipe: Option<impl std::io::Read + Send + 'static>,
    ) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (send, read) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = send.send(bytes);
        });
        read
    }
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "git took more than {} minutes and was stopped",
                    PATIENCE.as_secs() / 60
                ));
            }
            Err(e) => return Err(format!("git: {e}")),
        }
    };
    let read = |pipe: std::sync::mpsc::Receiver<Vec<u8>>| {
        pipe.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "git ended and what it printed did not".to_string())
    };
    let (out, err) = (read(out)?, read(err)?);
    if status.success() {
        Ok(out)
    } else {
        Err(reason(&String::from_utf8_lossy(&err)))
    }
}

/// No console window flashes up on Windows.
fn quiet(command: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Whether git's own settings name an ssh command. Asked once.
fn has_ssh_command() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| {
        let mut command = Command::new("git");
        command
            .args(["config", "--get", "core.sshCommand"])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        quiet(&mut command);
        command
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
    })
}

/// Why git failed, from what it printed.
fn reason(text: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&[
        "terminal prompts disabled",
        "Authentication failed",
        "Permission denied (",
        "could not read Username",
    ]) {
        return "git has no sign-in that opens it. Clone it once in a terminal to sign in, then \
                try again"
            .into();
    }
    if has(&["Host key verification failed"]) {
        return "this computer has never met that ssh host. Clone it once in a terminal, then \
                try again"
            .into();
    }
    if has(&["epository not found", "does not appear to be a git repo"])
        || (has(&["repository '"]) && has(&["not found", "does not exist"]))
    {
        return "there is no repository there, or your sign-in cannot see it".into();
    }
    if has(&["Could not resolve host", "Could not resolve hostname"]) {
        return "the host was not found: is the computer online?".into();
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("warning:") && !l.starts_with("hint:"))
        .map(|l| {
            l.trim_start_matches("fatal: ")
                .trim_start_matches("error: ")
        })
        .take(2)
        .collect();
    if lines.is_empty() {
        "git failed and gave no reason".into()
    } else {
        format!("git: {}", lines.join("; "))
    }
}

fn os(args: &[&str]) -> Vec<std::ffi::OsString> {
    args.iter().map(std::ffi::OsString::from).collect()
}

/// A repository, got without the content of its files: git fetches
/// what is taken out of it. Its folder goes when nothing holds it.
#[derive(Debug)]
struct Repo {
    temp: Temp,
    url: String,
    taken: AtomicU32,
}

impl Repo {
    fn get(url: &str) -> Result<Self, String> {
        check_url(url)?;
        let temp = Temp::new()?;
        let args = os(&[
            "clone",
            "--quiet",
            "--bare",
            "--filter=blob:none",
            "--template=",
            "--",
            url,
            "repo.git",
        ]);
        let args: Vec<&OsStr> = args.iter().map(|a| a.as_os_str()).collect();
        git(&temp.0, None, &args)?;
        Ok(Self {
            temp,
            url: url.to_string(),
            taken: AtomicU32::new(0),
        })
    }

    fn dir(&self) -> PathBuf {
        self.temp.0.join("repo.git")
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        git(&self.dir(), None, &args).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    fn commit_of(&self, name: &str) -> Option<String> {
        let name = format!("{name}^{{commit}}");
        self.run(&["rev-parse", "--verify", "--quiet", &name])
            .ok()
            .map(|out| out.trim().to_string())
            .filter(|c| is_commit(c))
    }

    /// The commit the branch, tag or commit `at` is.
    fn resolve(&self, at: &str) -> Result<String, String> {
        if at.is_empty() {
            return self
                .commit_of("HEAD")
                .ok_or_else(|| "the repository is empty".into());
        }
        check_at(at)?;
        self.commit_of(&format!("refs/heads/{at}"))
            .or_else(|| self.commit_of(&format!("refs/tags/{at}")))
            .or_else(|| {
                let hex = at.len() >= 7 && at.chars().all(|c| c.is_ascii_hexdigit());
                hex.then(|| self.commit_of(at)).flatten()
            })
            .ok_or_else(|| format!("it has no branch, tag or commit `{at}`"))
    }

    /// `main/plugins/kit` as a branch or tag and a folder. A branch may
    /// have a `/` in its name.
    fn split_tree(&self, tree: &str) -> Result<(String, String), String> {
        split(tree, |at| self.resolve(at).is_ok())
    }

    /// The commit is here, got now if the clone did not bring it.
    fn has(&self, commit: &str) -> bool {
        self.commit_of(commit).is_some()
            || (self
                .run(&["fetch", "--quiet", "--filter=blob:none", "origin", commit])
                .is_ok()
                && self.commit_of(commit).is_some())
    }

    /// The plugins in `commit`, in or under `folder`: each one's id and
    /// folder, sorted by id.
    fn plugins(&self, commit: &str, folder: &str) -> Result<Vec<(String, String)>, String> {
        let list = self.run(&["ls-tree", "-r", "-z", "--name-only", "--full-tree", commit])?;
        let mut folders: Vec<&str> = list
            .split('\0')
            .filter_map(|file| match file.strip_suffix(PLUGIN_FILE)? {
                "" => Some(""),
                dir => dir.strip_suffix('/'),
            })
            .filter(|dir| {
                let under = |of: &str| {
                    of.is_empty() || dir.strip_prefix(of).is_some_and(|r| r.starts_with('/'))
                };
                (*dir == folder || under(folder)) && check_folder(dir).is_ok()
            })
            .collect();
        // The nearest first; a plugin inside another is its business,
        // and a second one of the same id is a copy.
        folders.sort_by_key(|d| (d.matches('/').count() + usize::from(!d.is_empty()), *d));
        let mut found: Vec<(String, String)> = Vec::new();
        for dir in folders {
            let id = match dir.rsplit('/').next() {
                Some("") | None => repo_id(&self.url),
                Some(name) => name.to_string(),
            };
            let inside = found
                .iter()
                .any(|(_, f)| f.is_empty() || dir.starts_with(&format!("{f}/")));
            if !inside && !found.iter().any(|(i, _)| *i == id) {
                found.push((id, dir.to_string()));
            }
        }
        found.sort();
        Ok(found)
    }

    /// Copy `folder` as it is in `commit` to a folder named `id`.
    fn take(&self, commit: &str, folder: &str, id: &str) -> Result<PathBuf, String> {
        let n = self.taken.fetch_add(1, Ordering::Relaxed);
        let base = self.temp.0.join(format!("take-{n}"));
        let index = self.temp.0.join(format!("index-{n}"));
        // A plugin that is the whole repository has no folder with its
        // name there.
        let (tree, dir, what) = if folder.is_empty() {
            (base.join(id), base.join(id), ".")
        } else {
            (base.clone(), base.join(folder), folder)
        };
        std::fs::create_dir_all(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
        let mut git_dir = std::ffi::OsString::from("--git-dir=");
        git_dir.push(self.dir());
        let mut work_tree = std::ffi::OsString::from("--work-tree=");
        work_tree.push(&tree);
        let rest = os(&["checkout", "--quiet", commit, "--", what]);
        let mut args = vec![git_dir.as_os_str(), work_tree.as_os_str()];
        args.extend(rest.iter().map(|a| a.as_os_str()));
        // Run in the folder the files go in: `.` is then all of it.
        git(&tree, Some(&index), &args)?;
        Ok(dir)
    }

    /// What people wrote about the commits from `old` to `new` that
    /// touch `folder`, the newest first, and how many there are.
    fn changes(&self, old: &str, new: &str, folder: &str) -> Option<(Vec<String>, usize)> {
        if !self.has(old)
            || self
                .run(&["merge-base", "--is-ancestor", old, new])
                .is_err()
        {
            return None;
        }
        let range = format!("{old}..{new}");
        let mut args = vec!["log", "--no-merges", "--format=%s", &range];
        if !folder.is_empty() {
            args.extend(["--", folder]);
        }
        let text = self.run(&args).ok()?;
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let shown = lines.iter().take(CHANGES_SHOWN).map(|l| tidy(l)).collect();
        Some((shown, lines.len()))
    }
}

/// Cut `tree` after the first part of it that `is_ref` knows.
fn split(tree: &str, is_ref: impl Fn(&str) -> bool) -> Result<(String, String), String> {
    let cuts = tree.match_indices('/').map(|(i, _)| i);
    for cut in cuts.chain([tree.len()]) {
        let (at, folder) = (&tree[..cut], tree[cut..].trim_matches('/'));
        if is_ref(at) {
            check_folder(folder)?;
            return Ok((at.to_string(), folder.to_string()));
        }
    }
    Err(format!("it has no branch or tag for `{tree}`"))
}

/// A commit's first line, fit for a row of the window or a terminal.
fn tidy(line: &str) -> String {
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    if line.chars().count() > 90 {
        let cut: String = line.chars().take(89).collect();
        format!("{}…", cut.trim_end())
    } else {
        line
    }
}

// --- Offers, updates --------------------------------------------------------

/// A plugin an address holds, copied beside the game: nothing of it is
/// in the game yet.
#[derive(Debug, Clone)]
pub struct Offer {
    pub id: String,
    pub manifest: Result<PluginManifest, String>,
    /// What the lock file keeps once it is in the game.
    pub source: Source,
    /// Its folder, there as long as the offer is.
    dir: PathBuf,
    _repo: Arc<Repo>,
}

impl PartialEq for Offer {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, &self.manifest, &self.source) == (&other.id, &other.manifest, &other.source)
    }
}

impl Offer {
    fn new(
        repo: &Arc<Repo>,
        id: &str,
        at: &str,
        folder: &str,
        commit: &str,
    ) -> Result<Self, String> {
        let dir = repo.take(commit, folder, id)?;
        let manifest = if is_plugin_id(id) {
            std::fs::read_to_string(dir.join(PLUGIN_FILE))
                .map_err(|e| format!("{PLUGIN_FILE}: {e}"))
                .and_then(|text| PluginManifest::from_ron(id, &text).map_err(|e| e.to_string()))
        } else {
            Err(format!(
                "its folder's name {id:?} must be lowercase letters, digits and `-`"
            ))
        };
        let version = manifest
            .as_ref()
            .map_or_else(|_| String::new(), |m| m.version.clone());
        Ok(Self {
            id: id.to_string(),
            manifest,
            source: Source {
                address: repo.url.clone(),
                at: at.to_string(),
                folder: folder.to_string(),
                version,
                commit: commit.to_string(),
            },
            dir,
            _repo: repo.clone(),
        })
    }

    /// The name to show: the plugin's, or its id while its file does
    /// not read.
    pub fn name(&self) -> &str {
        self.manifest
            .as_ref()
            .map_or(self.id.as_str(), |m| m.name.as_str())
    }
}

/// The plugins `address` holds. Waits for the network.
pub fn look(address: &Address) -> Result<Vec<Offer>, String> {
    let repo = Arc::new(Repo::get(&address.url)?);
    let (mut at, mut folder) = (address.at.clone(), address.folder.clone());
    if !address.tree.is_empty() {
        let (tree_at, tree_folder) = repo.split_tree(&address.tree)?;
        if at.is_empty() {
            at = tree_at;
        }
        if folder.is_empty() {
            folder = tree_folder;
        }
    }
    let commit = repo.resolve(&at)?;
    let found = repo.plugins(&commit, &folder)?;
    if found.is_empty() {
        let place = if folder.is_empty() {
            "the repository".to_string()
        } else {
            format!("`{folder}`")
        };
        return Err(format!(
            "{place} holds no plugin (no folder has a plugin.ron)"
        ));
    }
    found
        .iter()
        .map(|(id, folder)| Offer::new(&repo, id, &at, folder, &commit))
        .collect()
}

/// Put `offer` in the game in `root`, as [`crate::plugins::add`] does,
/// and write where it came from in `plugins.lock`.
pub fn install(root: &Path, offer: &Offer, trash: &Path) -> Result<Added, String> {
    put(root, offer, trash, true)
}

/// Put back a plugin whose folder is gone ([`missing`]): it is on or
/// off as `plugins.ron` says.
pub fn put_back(root: &Path, offer: &Offer, trash: &Path) -> Result<Added, String> {
    put(root, offer, trash, false)
}

fn put(root: &Path, offer: &Offer, trash: &Path, turn_on: bool) -> Result<Added, String> {
    // A lock file that does not read stops this before anything moves.
    let mut lock = Lock::load(root)?;
    offer.manifest.as_ref().map_err(Clone::clone)?;
    let done = copy_in(root, &offer.dir, trash, turn_on)?;
    lock.plugins.insert(done.id.clone(), offer.source.clone());
    lock.save(root)
        .map_err(|e| format!("{} is in the game, but {e}", offer.name()))?;
    Ok(done)
}

/// What the game changed in its own copy since it took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edited {
    No,
    /// The files that are not as they came, by path in the plugin.
    Files(Vec<String>),
    /// The commit the game took is gone from the address.
    Unknown,
}

/// A newer version of one of the game's plugins.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// The version the game has.
    pub have: String,
    pub offer: Offer,
    /// What changed: the newest commits' first lines, and how many
    /// there are in all. `None`: the address's history was rewritten.
    pub changes: Option<(Vec<String>, usize)>,
    pub edited: Edited,
}

impl Update {
    pub fn version(&self) -> &str {
        &self.offer.source.version
    }

    /// What changed, a line each, with how many more there are.
    pub fn change_lines(&self) -> Vec<String> {
        match &self.changes {
            None => vec!["The history was rewritten, so what changed is not known".into()],
            Some((lines, _)) if lines.is_empty() => vec!["No change is described".into()],
            Some((lines, all)) => {
                let mut out = lines.clone();
                if *all > lines.len() {
                    out.push(format!("and {} more", all - lines.len()));
                }
                out
            }
        }
    }

    /// What updating would replace, when the game changed its copy.
    pub fn warning(&self) -> Option<String> {
        match &self.edited {
            Edited::No => None,
            Edited::Files(files) => {
                let shown = files.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                let more = files.len().saturating_sub(3);
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                Some(format!("This game changed its copy: {shown}{more}."))
            }
            Edited::Unknown => Some("Whether this game changed its copy cannot be told.".into()),
        }
    }
}

/// What asking for one plugin's newer version gave: `None`, it is up to
/// date.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub id: String,
    pub result: Result<Option<Update>, String>,
}

/// Ask the address of each plugin of the game in `root` that has one
/// (or of `only` that one) for a newer version. Waits for the network;
/// changes nothing.
pub fn check(root: &Path, only: Option<&str>) -> Result<Vec<Checked>, String> {
    let lock = Lock::load(root)?;
    let game = game_plugins(root);
    let mut repos: BTreeMap<String, Result<Arc<Repo>, String>> = BTreeMap::new();
    let mut heads: BTreeMap<(String, String), Result<String, String>> = BTreeMap::new();
    let mut out = Vec::new();
    for (id, source) in &lock.plugins {
        // A folder that is gone is got again, not updated.
        let Some(found) = game.iter().find(|f| &f.id == id) else {
            continue;
        };
        if only.is_some_and(|o| o != id) {
            continue;
        }
        // The version that is in the folder; the lock's if it does not
        // read.
        let have = found
            .manifest
            .as_ref()
            .map_or(source.version.as_str(), |m| m.version.as_str());
        let head = heads
            .entry((source.address.clone(), source.at.clone()))
            .or_insert_with(|| head_of(source))
            .clone();
        let result = head.and_then(|head| {
            if head == source.commit {
                return Ok(None);
            }
            let repo = repos
                .entry(source.address.clone())
                .or_insert_with(|| Repo::get(&source.address).map(Arc::new))
                .clone()?;
            update_of(&repo, id, source, have, &head, &found.dir)
        });
        out.push(Checked {
            id: id.clone(),
            result,
        });
    }
    Ok(out)
}

/// The commit `source`'s branch or tag is at now, asked without getting
/// the repository. One pinned to a commit stays there.
fn head_of(source: &Source) -> Result<String, String> {
    let at = &source.at;
    if !at.is_empty() && source.commit.starts_with(at.as_str()) {
        return Ok(source.commit.clone());
    }
    let temp = Temp::new()?;
    let heads = format!("refs/heads/{at}");
    let tags = format!("refs/tags/{at}");
    let peeled = format!("{tags}^{{}}");
    let wanted: Vec<&str> = if at.is_empty() {
        vec!["HEAD"]
    } else {
        // A tag with a message is an object of its own; `^{}` is the
        // commit it names.
        vec![&heads, &peeled, &tags]
    };
    let mut args = vec!["ls-remote", "--quiet", "--", source.address.as_str()];
    args.extend(&wanted);
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let out = git(&temp.0, None, &args)?;
    let out = String::from_utf8_lossy(&out);
    let found = wanted.iter().find_map(|name| {
        out.lines()
            .filter_map(|l| l.split_once('\t'))
            .find(|(commit, n)| n == name && is_commit(commit))
            .map(|(commit, _)| commit.to_string())
    });
    found.ok_or_else(|| {
        if at.is_empty() {
            "the repository is empty".into()
        } else {
            format!("it has no branch or tag `{at}` any more")
        }
    })
}

/// What `head` has for the plugin `id`, whose copy in the game is in
/// `mine` and says it is `have`.
fn update_of(
    repo: &Arc<Repo>,
    id: &str,
    source: &Source,
    have: &str,
    head: &str,
    mine: &Path,
) -> Result<Option<Update>, String> {
    let folder = source.folder.as_str();
    if !repo.plugins(head, folder)?.iter().any(|(_, f)| f == folder) {
        return Err(if folder.is_empty() {
            "the repository is no longer a plugin".into()
        } else {
            format!("the repository no longer has `{folder}`")
        });
    }
    let offer = Offer::new(repo, id, &source.at, folder, head)?;
    let manifest = offer
        .manifest
        .as_ref()
        .map_err(|e| format!("the newest one does not read: {e}"))?;
    if !newer(&manifest.version, have) {
        return Ok(None);
    }
    let edited = if repo.has(&source.commit)
        && let Ok(came) = repo.take(&source.commit, folder, id)
    {
        let files = differences(&came, mine);
        if files.is_empty() {
            Edited::No
        } else {
            Edited::Files(files)
        }
    } else {
        Edited::Unknown
    };
    Ok(Some(Update {
        have: have.to_string(),
        changes: repo.changes(&source.commit, head, folder),
        offer,
        edited,
    }))
}

/// The files that are not the same in the folders `a` and `b`, by path.
/// Hidden files and links are not a plugin's, and a line end is not a
/// change: git on Windows may have turned the game's.
fn differences(a: &Path, b: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = format!("{rel}{name}");
            if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out);
            } else {
                out.insert(path, entry.path());
            }
        }
    }
    let (mut left, mut right) = (BTreeMap::new(), BTreeMap::new());
    walk(a, "", &mut left);
    walk(b, "", &mut right);
    let read = |path: &Path| {
        let bytes = std::fs::read(path).unwrap_or_default();
        let mut out = Vec::with_capacity(bytes.len());
        for (i, &b) in bytes.iter().enumerate() {
            if b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
                out.push(b);
            }
        }
        out
    };
    let same = |path: &String| match (left.get(path), right.get(path)) {
        (Some(a), Some(b)) => read(a) == read(b),
        _ => false,
    };
    let mut paths: Vec<&String> = left.keys().chain(right.keys()).collect();
    paths.sort();
    paths.dedup();
    paths.into_iter().filter(|p| !same(p)).cloned().collect()
}

/// Get again the plugins of the game in `root` whose folder is gone and
/// whose address and commit `plugins.lock` keeps (or of `only` that
/// one): exactly the commit the game had. Waits for the network;
/// [`put_back`] puts one in the game.
pub fn missing(root: &Path, only: Option<&str>) -> Result<Vec<Offer>, String> {
    let lock = Lock::load(root)?;
    let gone = lock.plugins.iter().filter(|(id, _)| {
        only.is_none_or(|o| o == id.as_str())
            && !root.join(PLUGINS_DIR).join(id).join(PLUGIN_FILE).is_file()
    });
    let mut repos: BTreeMap<&str, Arc<Repo>> = BTreeMap::new();
    let mut out = Vec::new();
    for (id, source) in gone {
        let failed = |e: String| format!("{id}: {e}");
        let repo = match repos.get(source.address.as_str()) {
            Some(repo) => repo.clone(),
            None => {
                let repo = Arc::new(Repo::get(&source.address).map_err(failed)?);
                repos.insert(&source.address, repo.clone());
                repo
            }
        };
        if !repo.has(&source.commit) {
            return Err(failed(format!(
                "{} no longer has the commit the game took ({})",
                short(&source.address),
                source.short_commit()
            )));
        }
        let offer = Offer::new(&repo, id, &source.at, &source.folder, &source.commit);
        out.push(offer.map_err(failed)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_as_people_paste_it() {
        let read = |text: &str| Address::parse(text).unwrap();
        let plain = read("https://github.com/me/kits/");
        assert_eq!(plain.url, "https://github.com/me/kits");
        assert_eq!((plain.tree.as_str(), plain.at.as_str()), ("", ""));
        let page = read(" https://github.com/me/kits/tree/main/plugins/dev-tool?tab=readme#top ");
        assert_eq!(page.url, "https://github.com/me/kits");
        assert_eq!(page.tree, "main/plugins/dev-tool");
        let page = read("https://gitlab.com/me/kits/-/tree/v1/dev-tool");
        assert_eq!(page.url, "https://gitlab.com/me/kits");
        assert_eq!(page.tree, "v1/dev-tool");
        assert_eq!(
            read("git@github.com:me/kit.git").url,
            "git@github.com:me/kit.git"
        );
        assert_eq!(
            read("ssh://git@host.example:22/me/kit").url,
            "ssh://git@host.example:22/me/kit"
        );
        for folder in [
            "kits/dev-tool",
            "dev-tool",
            "/home/me/kits",
            "C:\\kits",
            "a@b",
        ] {
            assert!(!Address::is_one(folder), "{folder}");
        }
        assert!(Address::is_one("git@github.com:me/kit"));
    }

    #[test]
    fn a_pages_address_is_a_branch_and_a_folder() {
        let split = |tree: &str| split(tree, |at| ["main", "wip/next"].contains(&at));
        let pair = |a: &str, b: &str| Ok((a.to_string(), b.to_string()));
        assert_eq!(split("main"), pair("main", ""));
        assert_eq!(split("main/plugins/kit"), pair("main", "plugins/kit"));
        assert_eq!(split("wip/next/kit"), pair("wip/next", "kit"));
        assert!(split("gone/kit").is_err());
        assert!(split("main/../kit").is_err());
    }

    #[test]
    fn an_address_that_could_do_more_than_fetch_is_refused() {
        for (text, why) in [
            ("ext::sh -c evil", "space"),
            ("ext::sh", "not an address"),
            ("http://example.com/kit", "http:// is not taken"),
            ("git://example.com/kit", "git:// is not taken"),
            ("--upload-pack=evil", "not an address"),
            ("ssh://-oProxyCommand=evil/kit", "names no repository"),
            ("-x@host:kit", "not an address"),
            ("git@-host:kit", "not an address"),
            ("https://me:secret@example.com/kit", "leave the sign-in out"),
            ("https://token@example.com/kit", "leave the sign-in out"),
            ("https://example.com", "names no repository"),
            ("", "not an address"),
        ] {
            let e = Address::parse(text).unwrap_err();
            assert!(e.contains(why), "{text}: {e}");
        }
        let address = Address::parse("https://example.com/me/kit").unwrap();
        for at in ["-x", "a..b", "a b", "x^{tree}", "a:b", "@{1}"] {
            assert!(address.clone().at(at).is_err(), "{at}");
        }
        for folder in ["../x", "a/../b", ".git", "a//b", "a\\b"] {
            assert!(address.clone().folder(folder).is_err(), "{folder}");
        }
        assert_eq!(
            address.folder("/plugins/kit/").unwrap().folder,
            "plugins/kit"
        );
    }

    #[test]
    fn a_lock_file_from_someone_else_is_held_to_the_same_rules() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let lock = |id: &str, address: &str, folder: &str, commit: &str| {
            Lock::from_ron(&format!(
                "(plugins: {{{id:?}: (address: {address:?}, folder: {folder:?}, version: \"1.0\", \
                 commit: {commit:?})}})"
            ))
        };
        let good = lock("kit", "https://example.com/me/kits", "kit", commit).unwrap();
        assert_eq!(Lock::from_ron(&good.to_ron()).unwrap(), good);
        assert_eq!(
            good.plugins["kit"].words(),
            "example.com/me/kits, at 0123456"
        );
        for (bad, why) in [
            (lock("../x", "https://e.com/k", "", commit), "plugin id"),
            (lock("kit", "ext::sh", "", commit), "not an address"),
            (
                lock("kit", "https://e.com/k", "../..", commit),
                "not a folder",
            ),
            (lock("kit", "https://e.com/k", "", "--help"), "not a commit"),
            (Lock::from_ron("(format: 9)"), "format 9"),
        ] {
            let e = bad.unwrap_err();
            assert!(e.starts_with("plugins.lock: ") && e.contains(why), "{e}");
        }
    }

    #[test]
    fn a_repository_that_is_a_plugin_gives_it_its_name() {
        assert_eq!(repo_id("https://github.com/me/Dev_Tool.git"), "dev-tool");
        assert_eq!(repo_id("git@github.com:kit"), "kit");
        assert_eq!(short("git@github.com:me/kit.git"), "github.com/me/kit");
        assert_eq!(short("ssh://git@host/me/kit"), "host/me/kit");
    }

    #[test]
    fn a_failure_says_what_to_do_about_it() {
        for (text, why) in [
            (
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
                "no sign-in",
            ),
            (
                "remote: Repository not found.\nfatal: repository 'x' not found",
                "no repository",
            ),
            (
                "fatal: unable to access 'x': Could not resolve host: x",
                "online",
            ),
            ("warning: a\nfatal: odd\n", "git: odd"),
            ("", "no reason"),
        ] {
            assert!(reason(text).contains(why), "{text}: {}", reason(text));
        }
    }
}
