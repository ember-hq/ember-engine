//! The node pages (ADR-117), made from the class database the editor
//! runs with: what `make classes` prints, the Add Node descriptions and
//! the Luau reference's signals and class methods. Nothing is listed by
//! hand, so a class registered on another branch gets its page.

use crate::app::add_node::{GAME_CLASS, class_info};
use crate::cli::{group, node_classes, properties};
use ember_core::ClassDB;
use ember_script::reference::{self, Scope};
use std::fmt::Write;

/// One node class's page: its class, Add Node group, summary and text.
pub struct NodePage {
    pub class: &'static str,
    pub group: &'static str,
    pub summary: &'static str,
    pub markdown: String,
}

/// `text` safe in a table cell: one line, `|` escaped.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// `text` as inline code, safe in a table cell.
fn code(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let ticks = if text.contains('`') { "``" } else { "`" };
    let pad = if text.contains('`') { " " } else { "" };
    format!("{ticks}{pad}{}{pad}{ticks}", cell(text))
}

/// `text` with the first mention of each class of `classes` (not
/// `own`) made a link to its page.
pub fn link_classes(text: &str, classes: &[&str], own: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut linked: Vec<&str> = Vec::new();
    let mut word = String::new();
    let mut flush = |word: &mut String, out: &mut String| {
        match classes.iter().find(|c| **c == word.as_str()) {
            Some(&c) if c != own && !linked.contains(&c) => {
                linked.push(c);
                let _ = write!(out, "[{c}]({c}.md)");
            }
            _ => out.push_str(word),
        }
        word.clear();
    };
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Every node class's page, sorted by name.
pub fn pages(classes: &ClassDB) -> Vec<NodePage> {
    let names = node_classes(classes);
    names
        .iter()
        .map(|&class| {
            let info = class_info(class);
            let group = group(classes, class);
            let mut md = String::new();
            let _ = writeln!(md, "# {class}\n");
            let _ = writeln!(md, "{}\n", link_classes(info.doc, &names, class));
            let based = match info.based_on {
                Some(b) => format!("Based on {b}"),
                None if info == GAME_CLASS => "From your game".to_string(),
                None if class == "Node" => "What every node is built on".to_string(),
                None => "Based on [Node](Node.md)".to_string(),
            };
            let _ = writeln!(md, "*{based}. In the Add Node list under {group}.*\n");
            let props = properties(classes, class);
            if !props.is_empty() {
                md += "## Properties\n\n| Name | Kind | Default | What it does |\n|---|---|---|---|\n";
                for p in props {
                    let mut what = cell(p.doc);
                    if !p.options.is_empty() {
                        if !what.is_empty() {
                            what.push(' ');
                        }
                        let _ = write!(what, "One of: {}.", p.options.join(", "));
                    }
                    let _ = writeln!(
                        md,
                        "| {} | {} | {} | {} |",
                        code(p.name),
                        cell(p.kind),
                        code(&p.default),
                        what
                    );
                }
                md.push('\n');
            }
            let signals: Vec<_> = reference::SIGNALS
                .iter()
                .filter(|(_, of, _)| *of == class)
                .collect();
            if !signals.is_empty() {
                md += "## Signals\n\n| Signal | The handler gets |\n|---|---|\n";
                for (name, _, gets) in signals {
                    let _ = writeln!(md, "| {} | {} |", code(name), cell(gets));
                }
                md += "\nConnect one in the inspector's Signals page, or from a script \
                       ([signals in Luau](../api/engine-signals.md)).\n\n";
            }
            let methods: Vec<_> = reference::ENTRIES
                .iter()
                .filter(|e| e.scope == Scope::Class(class))
                .collect();
            if !methods.is_empty() {
                md += "## Methods\n\n| Call | |\n|---|---|\n";
                for e in methods {
                    let _ = writeln!(md, "| {} | {} |", code(e.signature), cell(e.doc));
                }
                md.push('\n');
            }
            md += "Every node also has the [methods all nodes share](../api/nodes.md).\n";
            NodePage {
                class,
                group,
                summary: info.summary,
                markdown: md,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_link_once_and_never_to_their_own_page() {
        let names = ["Area2D", "CollisionShape2D", "Node"];
        assert_eq!(
            link_classes(
                "An Area2D needs a CollisionShape2D; one CollisionShape2D.",
                &names,
                "Area2D"
            ),
            "An Area2D needs a [CollisionShape2D](CollisionShape2D.md); one CollisionShape2D."
        );
        assert_eq!(link_classes("Nodes, node.", &names, ""), "Nodes, node.");
    }

    #[test]
    fn cells_stay_on_one_line() {
        assert_eq!(cell("a|b\nc"), "a\\|b c");
        assert_eq!(code("x`y"), "`` x`y ``");
        assert_eq!(code(""), "");
    }
}
