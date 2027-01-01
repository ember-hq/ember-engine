//! Type checking and completion for a game's scripts (ADR-162): Luau's
//! checker, told the engine's API and the game's classes.

use ember_core::{ClassDB, Variant};
use ember_luau_analysis::{Checker, Completion, Problem};
use ember_script::definitions::definitions;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What `ember-editor types` writes the declarations to.
pub const DEFINITIONS_FILE: &str = "ember.d.luau";

/// A game's scripts, loaded in a checker.
pub struct Types {
    checker: Checker,
    files: Vec<String>,
    /// What is wrong in the game's `.luaurc`.
    config: Option<String>,
}

impl Types {
    /// The scripts of the game in `dir`, whose nodes are of `classes`.
    pub fn new(dir: &Path, classes: &ClassDB) -> Result<Self, String> {
        let mut checker = Checker::new(&definitions(classes))?;
        let config = std::fs::read_to_string(dir.join(".luaurc"))
            .ok()
            .and_then(|text| checker.configure(&text).err());
        let files = scripts(dir);
        for file in &files {
            if let Ok(source) = std::fs::read_to_string(dir.join(file)) {
                checker.set_file(file, &source);
            }
        }
        Ok(Self {
            checker,
            files,
            config,
        })
    }

    /// The scripts, by their paths in the game.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// `file` is `source` now (an unsaved edit).
    pub fn set(&mut self, file: &str, source: &str) {
        if !self.files.iter().any(|f| f == file) {
            self.files.push(file.to_string());
        }
        self.checker.set_file(file, source);
    }

    /// What is wrong in `file`.
    pub fn check(&mut self, file: &str) -> Vec<Problem> {
        let mut found = self.checker.check(file);
        found.retain(|p| p.file == file);
        found.sort_by_key(|p| (p.line, p.column));
        found
    }

    /// What is wrong in every script, or in `only`.
    pub fn report(&mut self, only: Option<&str>) -> Result<Vec<Problem>, String> {
        let files = match only {
            Some(file) if self.files.iter().any(|f| f == file) => vec![file.to_string()],
            Some(file) => return Err(format!("{file}: no such script in the game")),
            None => self.files.clone(),
        };
        let mut found: Vec<Problem> = self
            .config
            .iter()
            .map(|message| Problem {
                file: ".luaurc".into(),
                line: 0,
                column: 0,
                end_line: 0,
                end_column: 0,
                error: true,
                code: "Config".into(),
                message: message.clone(),
            })
            .collect();
        for file in files {
            found.extend(self.check(&file));
        }
        Ok(found)
    }

    /// The names that fit at a line and byte column, both from 0.
    pub fn complete(&mut self, file: &str, line: u32, column: u32) -> Vec<Completion> {
        self.checker.complete(file, line, column)
    }

    /// The type of what is at a line and byte column.
    pub fn hover(&mut self, file: &str, line: u32, column: u32) -> Option<String> {
        self.checker.hover(file, line, column)
    }
}

/// [`Types::report`] as the bridge and editor scripts give it: lines and
/// columns from 1.
pub fn report(dir: &Path, classes: &ClassDB, only: Option<&str>) -> Result<Vec<Variant>, String> {
    let found = Types::new(dir, classes)?.report(only)?;
    Ok(found
        .into_iter()
        .map(|p| {
            let severity = if p.error { "error" } else { "warning" };
            Variant::Map(BTreeMap::from([
                ("file".to_string(), Variant::String(p.file)),
                ("line".to_string(), Variant::Int(i64::from(p.line) + 1)),
                ("column".to_string(), Variant::Int(i64::from(p.column) + 1)),
                ("severity".to_string(), Variant::String(severity.into())),
                ("message".to_string(), Variant::String(p.message)),
            ]))
        })
        .collect())
}

/// The game's `.luau` files, sorted: not build output or exports, and
/// not declaration files.
pub(crate) fn scripts(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders: Vec<(PathBuf, String)> = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || crate::check::skipped_dir(&prefix, &name) {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            // A linked folder could lead back here.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push((entry.path(), rel));
            } else if name.ends_with(".luau") && !name.ends_with(".d.luau") {
                found.push(rel);
            }
        }
    }
    found.sort();
    found
}

/// `ember-editor types <game>`: the declarations, for other editors, and
/// a `.luaurc` if the game has none.
pub fn write_definitions(dir: &Path, classes: &ClassDB) -> Result<(), String> {
    let write = |name: &str, text: &str| {
        std::fs::write(dir.join(name), text).map_err(|e| format!("{name}: {e}"))
    };
    write(DEFINITIONS_FILE, &definitions(classes))?;
    if !dir.join(".luaurc").exists() {
        write(".luaurc", "{ \"languageMode\": \"nonstrict\" }\n")?;
    }
    Ok(())
}
