//! The engine's script VM (`ember-script`: mlua + Luau) behind wasm-bindgen.

use std::cell::RefCell;

use ember_script::mlua::{self, MultiValue, Value};
use ember_script::{ScriptError, ScriptVm};
use wasm_bindgen::prelude::*;

unsafe extern "C" {
    /// The C/C++ static constructors (wasm-ld). Exported and called here
    /// once: otherwise wasm-ld wraps EVERY export with a call to it.
    fn __wasm_call_ctors();
}

/// The script the renderer calls every frame (`colour(t)`, t in seconds).
const COLOUR_SCRIPT: &str = "\
function colour(t)
    return math.sin(t) * 0.5 + 0.5, 0.2, 0.4
end
";

thread_local! {
    static VM: RefCell<Option<ScriptVm>> = const { RefCell::new(None) };
    static COLOUR: RefCell<Option<mlua::Function>> = const { RefCell::new(None) };
}

pub fn init() {
    unsafe { __wasm_call_ctors() };
    let mut vm = ScriptVm::new().expect("Luau VM");
    // A host function that fails: a Rust `Err` raised as a Luau error.
    let fail = vm
        .lua()
        .create_function(|_, msg: String| -> mlua::Result<()> {
            Err(mlua::Error::runtime(format!("host says: {msg}")))
        })
        .expect("host function");
    vm.set_global("host_fail", fail).expect("global");
    vm.seal().expect("sandbox");
    VM.with(|cell| *cell.borrow_mut() = Some(vm));
    set_colour_script(COLOUR_SCRIPT).expect("colour script");
}

/// Loads `source` as a script file (its own environment, as the engine
/// does) and keeps its `colour` function for the renderer.
pub fn set_colour_script(source: &str) -> Result<(), ScriptError> {
    VM.with(|cell| {
        let mut guard = cell.borrow_mut();
        let vm = guard.as_mut().expect("VM not started");
        let script = vm.load("scripts/colour.luau", source)?;
        let function = script.function("colour").ok_or(ScriptError {
            message: "scripts/colour.luau: no `colour` function".to_string(),
        })?;
        COLOUR.with(|c| *c.borrow_mut() = Some(function));
        Ok(())
    })
}

/// Calls the script's `colour(t)`: three numbers, clamped to 0..1.
#[cfg_attr(not(feature = "gfx"), allow(dead_code))]
pub fn colour(t: f32) -> Result<[f32; 3], ScriptError> {
    COLOUR.with(|c| {
        let guard = c.borrow();
        let function = guard.as_ref().expect("no colour script");
        let (r, g, b): (f32, f32, f32) = function.call(t)?;
        Ok([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
    })
}

/// For the page: replaces the colour script; `ok` or `err: <message>`.
#[wasm_bindgen]
pub fn luau_set_colour_script(source: &str) -> String {
    match set_colour_script(source) {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("err: {e}"),
    }
}

fn show(values: MultiValue) -> String {
    values
        .iter()
        .map(|v| match v {
            Value::String(s) => s.to_string_lossy(),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Runs a chunk in the sandboxed VM. `Ok` is its results as text; `Err` is
/// the engine's `ScriptError` message (the module must not trap).
pub fn run(source: &str) -> Result<String, ScriptError> {
    VM.with(|cell| {
        let guard = cell.borrow();
        let vm = guard.as_ref().expect("VM not started");
        let values: MultiValue = vm.lua().load(source).set_name("=page").eval()?;
        Ok(show(values))
    })
}

/// For the page: `ok: <results>` or `err: <message>`.
#[wasm_bindgen]
pub fn luau_run(source: &str) -> String {
    match run(source) {
        Ok(text) => format!("ok: {text}"),
        Err(e) => format!("err: {e}"),
    }
}
