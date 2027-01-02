//! Luau's type checker and completion (ADR-162), for the editor: the
//! same Luau the games run on, asked about their scripts.
//!
//! Lines and columns count from 0, columns in bytes, as Luau counts them.

use std::ffi::{CStr, CString, c_char, c_uint};

// Links the parser, configuration, compiler and VM.
use mlua_sys as _;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn ela_new() -> *mut Raw;
    fn ela_free(checker: *mut Raw);
    fn ela_define(checker: *mut Raw, source: *const c_char, len: usize) -> *const c_char;
    fn ela_config(checker: *mut Raw, source: *const c_char, len: usize) -> *const c_char;
    fn ela_set(checker: *mut Raw, name: *const c_char, source: *const c_char, len: usize);
    fn ela_check(checker: *mut Raw, name: *const c_char) -> *const c_char;
    fn ela_complete(
        checker: *mut Raw,
        name: *const c_char,
        line: c_uint,
        column: c_uint,
    ) -> *const c_char;
    fn ela_hover(
        checker: *mut Raw,
        name: *const c_char,
        line: c_uint,
        column: c_uint,
    ) -> *const c_char;
}

/// One thing the checker found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The file, as given to [`Checker::set_file`].
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
    /// An error; else a warning.
    pub error: bool,
    /// `SyntaxError`, `TypeError`, or the name of a lint.
    pub code: String,
    pub message: String,
}

/// A name that fits at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub name: String,
    /// Its type, if the checker knows one.
    pub kind: String,
}

/// A checker and the files it has been given.
pub struct Checker(*mut Raw);

// SAFETY: a Frontend owns all it holds and keeps nothing on the thread
// that made it; every method that reaches it takes `&mut self`, so a
// shared `&Checker` reaches nothing.
unsafe impl Send for Checker {}
unsafe impl Sync for Checker {}

impl Checker {
    /// A checker that knows `definitions`, a `.d.luau` file's text.
    pub fn new(definitions: &str) -> Result<Self, String> {
        // SAFETY: no arguments; null is handled.
        let raw = unsafe { ela_new() };
        if raw.is_null() {
            return Err("the Luau checker could not start".into());
        }
        let checker = Self(raw);
        // SAFETY: a live checker, a pointer and its length.
        let said = unsafe {
            text(ela_define(
                raw,
                definitions.as_ptr().cast(),
                definitions.len(),
            ))
        };
        if said.is_empty() {
            Ok(checker)
        } else {
            Err(format!("the engine's definitions: {said}"))
        }
    }

    /// Take the mode and lints of a `.luaurc`.
    pub fn configure(&mut self, luaurc: &str) -> Result<(), String> {
        // SAFETY: a live checker, a pointer and its length.
        let said = unsafe { text(ela_config(self.0, luaurc.as_ptr().cast(), luaurc.len())) };
        if said.is_empty() { Ok(()) } else { Err(said) }
    }

    /// Give or replace a file's text. `name` is its path in the game,
    /// what `require` names.
    pub fn set_file(&mut self, name: &str, source: &str) {
        let Ok(name) = CString::new(name) else { return };
        // SAFETY: a live checker, a C string, a pointer and its length.
        unsafe { ela_set(self.0, name.as_ptr(), source.as_ptr().cast(), source.len()) };
    }

    /// What is wrong in `name` and what it requires.
    pub fn check(&mut self, name: &str) -> Vec<Problem> {
        let Ok(name) = CString::new(name) else {
            return Vec::new();
        };
        // SAFETY: a live checker and a C string.
        let said = unsafe { text(ela_check(self.0, name.as_ptr())) };
        records(&said)
            .filter_map(|f| {
                Some(Problem {
                    file: f.first()?.to_string(),
                    line: f.get(1)?.parse().ok()?,
                    column: f.get(2)?.parse().ok()?,
                    end_line: f.get(3)?.parse().ok()?,
                    end_column: f.get(4)?.parse().ok()?,
                    error: *f.get(5)? == "error",
                    code: f.get(6)?.to_string(),
                    message: f.get(7)?.to_string(),
                })
            })
            .collect()
    }

    /// The names that fit at a place, sorted.
    pub fn complete(&mut self, name: &str, line: u32, column: u32) -> Vec<Completion> {
        let Ok(name) = CString::new(name) else {
            return Vec::new();
        };
        // SAFETY: a live checker and a C string.
        let said = unsafe { text(ela_complete(self.0, name.as_ptr(), line, column)) };
        let mut found: Vec<Completion> = records(&said)
            .filter(|f| f.len() == 2)
            .map(|f| Completion {
                name: f[0].to_string(),
                kind: f[1].to_string(),
            })
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    /// The type of what is at a place.
    pub fn hover(&mut self, name: &str, line: u32, column: u32) -> Option<String> {
        let name = CString::new(name).ok()?;
        // SAFETY: a live checker and a C string.
        let said = unsafe { text(ela_hover(self.0, name.as_ptr(), line, column)) };
        (!said.is_empty() && !said.contains('\x1e')).then_some(said)
    }
}

impl Drop for Checker {
    fn drop(&mut self) {
        // SAFETY: made by `ela_new`, freed once.
        unsafe { ela_free(self.0) };
    }
}

/// # Safety
/// `at` is a C string that lives until the checker's next call.
unsafe fn text(at: *const c_char) -> String {
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned()
}

fn records(said: &str) -> impl Iterator<Item = Vec<&str>> {
    said.split('\x1e')
        .filter(|r| !r.is_empty())
        .map(|r| r.split_terminator('\x1f').collect())
}
