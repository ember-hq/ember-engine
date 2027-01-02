//! Help's pages for the open game (ADR-162): one for each script that
//! says what it offers, in `---` comments.
//!
//! ```luau
//! --- Numbers the whole game uses.
//!
//! local M = {}
//!
//! --- Twice `n`.
//! function M.double(n: number)
//! ```

use super::{Bundle, Page, Section};
use std::fmt::Write;
use std::path::Path;

/// A script's `---` words: its own, then each function's.
#[derive(Debug, Default, PartialEq)]
pub struct Module {
    pub about: String,
    /// `(signature, words)`.
    pub functions: Vec<(String, String)>,
}

/// The words of `source`, none if it has no `---` comment.
pub fn read(source: &str) -> Option<Module> {
    let mut module = Module::default();
    let mut words: Vec<&str> = Vec::new();
    let mut said = false;
    let mut about = |words: &mut Vec<&str>| {
        if !words.is_empty() {
            if !module.about.is_empty() {
                module.about.push_str("\n\n");
            }
            module.about.push_str(&words.join("\n"));
            words.clear();
        }
    };
    let mut functions = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("---") {
            // A rule of dashes is no comment.
            if !text.starts_with('-') {
                words.push(text.strip_prefix(' ').unwrap_or(text));
                said = true;
            }
        } else if let Some(signature) = function(line) {
            if !words.is_empty() {
                functions.push((signature, words.join("\n")));
                words.clear();
            }
        } else {
            // Words over no function are about the script.
            about(&mut words);
        }
    }
    about(&mut words);
    module.functions = functions;
    said.then_some(module)
}

/// `function M.double(n: number)` as `M.double(n: number)`.
fn function(line: &str) -> Option<String> {
    let line = line.strip_prefix("local ").unwrap_or(line);
    let named = line.strip_prefix("function ").or_else(|| {
        // `M.double = function(n)`
        line.contains("= function").then_some(line)
    })?;
    let end = named.rfind(')')?;
    Some(named[..=end].replace(" = function", ""))
}

impl Bundle {
    /// The pages of the game in `dir`, in place of any other game's.
    pub fn set_game(&mut self, dir: &Path) {
        self.pages.retain(|p| !p.id.starts_with("game/"));
        let mut pages = Vec::new();
        for file in &crate::typecheck::scripts(dir) {
            if file.starts_with("tools/") || file.ends_with(crate::game_test::FILE_SUFFIX) {
                continue;
            }
            let Some(module) = std::fs::read_to_string(dir.join(file))
                .ok()
                .and_then(|source| read(&source))
            else {
                continue;
            };
            let title = file.trim_end_matches(".luau");
            let mut text = format!("# {title}\n\n{}\n", module.about);
            for (signature, words) in &module.functions {
                let _ = write!(text, "\n## `{signature}`\n\n{words}\n");
            }
            let id = format!("game/{}", super::markdown::slug(title));
            pages.push(Page::new(id, title, "This game", Section::Api).with_markdown(text));
        }
        // Before the engine's own API pages.
        let at = self
            .pages
            .iter()
            .position(|p| p.section == Section::Api)
            .unwrap_or(self.pages.len());
        self.pages.splice(at..at, pages);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scripts_words_are_read() {
        let source = "--- Numbers.\n\nlocal M = {}\n--------\n--- Twice `n`.\nfunction M.double(n: number)\n  return n * 2\nend\n-- plain\nM.half = function(n) end\nreturn M\n";
        let module = read(source).unwrap();
        assert_eq!(module.about, "Numbers.");
        assert_eq!(
            module.functions,
            [("M.double(n: number)".to_string(), "Twice `n`.".to_string())]
        );
        assert!(read("-- nothing\nlocal x = 1\n").is_none());
    }
}
