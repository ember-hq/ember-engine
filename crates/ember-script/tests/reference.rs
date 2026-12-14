//! The API reference (v0.3 U2) matches the VM, and `API.md` is current.
//! `EMBER_BLESS=1` (or `make script-api`) writes `API.md` again.

use ember_script::LuaHost;
use ember_script::reference::{ENTRIES, Scope, TABLES, markdown};

#[test]
fn every_function_the_engine_registers_is_documented_and_no_other() {
    let host = LuaHost::new(|_| None).unwrap();
    let registered = host.registered();
    let mut missing = Vec::new();
    for (scope, name) in &registered {
        if let Scope::Table(t) = scope
            && !TABLES.iter().any(|(n, _)| n == t)
        {
            missing.push(format!("table `{t}` is not in TABLES"));
            continue;
        }
        if !ENTRIES.iter().any(|e| e.scope == *scope && e.name == name) {
            missing.push(format!("{scope:?} `{name}` has no entry"));
        }
    }
    for e in ENTRIES {
        if !registered.iter().any(|(s, n)| *s == e.scope && n == e.name) {
            missing.push(format!(
                "{:?} `{}` is documented but not registered",
                e.scope, e.name
            ));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn api_md_is_current() {
    let page = markdown(&ember_scene::builtin_classes());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("API.md");
    if std::env::var_os("EMBER_BLESS").is_some() {
        std::fs::write(&file, &page).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        committed == page,
        "crates/ember-script/API.md is stale: run `make script-api`"
    );
}
