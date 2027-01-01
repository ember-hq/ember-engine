//! `ember.d.luau` (ADR-162): the engine's API as a type checker reads it,
//! made from the reference's signatures and the classes in the `ClassDB`.
//!
//! A node handle is `any`: a script keeps fields of its own on its nodes,
//! which no declaration knows. The classes are declared all the same, for
//! a script that says what it holds (`local t: Timer = …`) and for the
//! editor's completion.

use std::fmt::Write;

use ember_core::{ClassDB, Variant};
use ember_scene::class_db::ClassDbNodes;

use crate::reference::{ENTRIES, Entry, READ_ONLY, Scope};

/// Globals other hosts add (test files, editor and demo scripts).
const HOSTED: &[&str] = &["test", "check", "editor", "demo", "plugin"];

/// `input.axis(negative: string) → number` as `(negative: string)` and
/// `number`.
fn parts(signature: &str) -> Option<(Vec<String>, String)> {
    let open = signature.find('(')?;
    let mut depth = 0;
    let mut params = vec![String::new()];
    let mut close = None;
    for (i, c) in signature.char_indices().skip_while(|&(i, _)| i < open) {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            close = Some(i);
            break;
        }
        match c {
            '(' if depth == 1 && i == open => {}
            ',' if depth == 1 => params.push(String::new()),
            c => params.last_mut()?.push(c),
        }
    }
    let rest = &signature[close? + 1..];
    let returns = rest.split_once('→').map_or("()", |(_, r)| r.trim());
    let params = params
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    Some((params, returns.to_string()))
}

/// `Node` is `any` (see the module's words), and `any?` only `any`: a
/// script that says `tree.find("HUD").text` knows its scene.
fn loose(text: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        out.push_str(if word == "Node" { "any" } else { &word });
        word.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out.replace("any?", "any")
}

fn params(entry: &Entry) -> Option<(String, String)> {
    let (params, returns) = parts(entry.signature)?;
    let params: Vec<String> = params
        .iter()
        .map(|p| {
            if p == "…" {
                "...any".to_string()
            } else {
                loose(p)
            }
        })
        .collect();
    Some((params.join(", "), loose(&returns)))
}

fn identifier(name: &str) -> bool {
    !crate::complete::KEYWORDS.contains(&name)
        && name
            .chars()
            .enumerate()
            .all(|(i, c)| c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()))
        && !name.is_empty()
}

fn type_of(value: Option<Variant>) -> &'static str {
    match value {
        Some(Variant::Bool(_)) => "boolean",
        Some(Variant::Int(_) | Variant::Float(_)) => "number",
        Some(Variant::String(_) | Variant::ObjectRef(_)) => "string",
        Some(Variant::Vec2(_)) => "vector",
        _ => "any",
    }
}

fn method(out: &mut String, entry: &Entry) {
    let Some((params, returns)) = params(entry) else {
        return;
    };
    // A method's rest is written `...: any`.
    let params = params.replace("...any", "...: any");
    let comma = if params.is_empty() { "" } else { ", " };
    let returns = match returns.as_str() {
        "()" => String::new(),
        r => format!(": {r}"),
    };
    let _ = writeln!(
        out,
        "    function {}(self{comma}{params}){returns}",
        entry.name
    );
}

/// The declarations for the engine and the classes of `classes`.
pub fn definitions(classes: &ClassDB) -> String {
    let mut out = String::from(
        "-- Made by Ember from its API reference. Do not edit: it is written again.\n\n",
    );
    for entry in ENTRIES {
        // `print` and `require` are Luau's own.
        if entry.scope == Scope::Global
            && !matches!(entry.name, "print" | "require")
            && let Some((params, returns)) = params(entry)
        {
            let _ = writeln!(out, "declare function {}({params}): {returns}", entry.name);
        }
    }
    let mut tables: Vec<&str> = ENTRIES
        .iter()
        .filter_map(|e| match e.scope {
            Scope::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    tables.sort_unstable();
    tables.dedup();
    for table in tables {
        let _ = writeln!(out, "\ndeclare {table}: {{");
        for entry in ENTRIES.iter().filter(|e| e.scope == Scope::Table(table)) {
            if let Some((params, returns)) = params(entry) {
                let _ = writeln!(out, "    {}: ({params}) -> {returns},", entry.name);
            }
        }
        out.push_str("}\n");
    }
    out.push('\n');
    for name in HOSTED {
        let _ = writeln!(out, "declare {name}: any");
    }
    out.push_str("\ndeclare extern type Node with\n    [string]: any\n");
    for entry in ENTRIES.iter().filter(|e| e.scope == Scope::Node) {
        method(&mut out, entry);
    }
    out.push_str("end\n");
    let mut names = classes.names();
    names.sort_unstable();
    for class in names {
        if class == "Node" || !identifier(class) {
            continue;
        }
        let Some(node) = classes.instantiate_node(class) else {
            continue;
        };
        let _ = writeln!(out, "\ndeclare extern type {class} extends Node with");
        let read_only = READ_ONLY
            .iter()
            .filter(|(of, ..)| *of == class)
            .map(|(_, p, _)| *p);
        for property in node.property_list().iter().copied().chain(read_only) {
            if identifier(property) {
                let kind = type_of(node.get_property(property));
                let _ = writeln!(out, "    {property}: {kind}");
            }
        }
        for entry in ENTRIES.iter().filter(|e| e.scope == Scope::Class(class)) {
            method(&mut out, entry);
        }
        out.push_str("end\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_has_types() {
        // `require` is Luau's own; its argument is an example.
        for entry in ENTRIES.iter().filter(|e| e.name != "require") {
            let (params, _) = parts(entry.signature)
                .unwrap_or_else(|| panic!("{}: no arguments", entry.signature));
            for p in params {
                assert!(
                    p == "…" || p.contains(':'),
                    "{}: `{p}` has no type",
                    entry.signature
                );
            }
        }
    }
}
