//! Project Settings and the input map, as files (v0.3 E6, ADR-076).
//!
//! The editor changes `game.eproject` and the action map (`actions.ron`)
//! by writing back the file it read, comments kept:
//!
//! * [`write_project`] edits the changed fields in place, line by line
//!   (a missing one is added), so the file reads as before but for the
//!   values that moved;
//! * [`write_actions`] writes one action per line, each with the
//!   comment lines that stood above it, and keeps the file's head and
//!   tail.
//!
//! Each checks its result reads back as asked, else falls back to the
//! whole value written fresh under the file's first comment lines.

use ember_assets::project::Project;
use ember_input::{Action, ActionMap};
use serde::Serialize;

/// A value as RON on one line.
fn ron<T: Serialize>(v: &T) -> String {
    ron::to_string(v).unwrap_or_default()
}

/// A key's name on a keycap: arrows with their mark ("← Left"), Escape
/// as "Esc", else its name.
fn key_cap(k: &ember_input::Key) -> String {
    let name = ron(k);
    match name.as_str() {
        "Left" => "←  Left".into(),
        "Right" => "→  Right".into(),
        "Up" => "↑  Up".into(),
        "Down" => "↓  Down".into(),
        "Escape" => "Esc".into(),
        "Enter" => "Return".into(),
        _ => name,
    }
}

/// A pad button's name on a keycap ("D-pad ←", "Pad South").
fn pad_cap(b: &ember_input::GamepadButton) -> String {
    let name = ron(b);
    match name.as_str() {
        "DPadLeft" => "D-pad ←".into(),
        "DPadRight" => "D-pad →".into(),
        "DPadUp" => "D-pad ↑".into(),
        "DPadDown" => "D-pad ↓".into(),
        _ => format!("Pad {name}"),
    }
}

/// Each of `a`'s bindings as a keycap shows it, keys first, then pad
/// buttons, pad axes, mouse buttons and swipes (the order [`unbind`]
/// counts in).
pub fn binding_caps(a: &Action) -> Vec<String> {
    let mut caps: Vec<String> = a.keys.iter().map(key_cap).collect();
    caps.extend(a.gamepad.iter().map(pad_cap));
    caps.extend(a.axes.iter().map(|x| format!("Pad {}", ron(x))));
    caps.extend(a.mouse.iter().map(|m| format!("Mouse {}", ron(m))));
    caps.extend(a.swipe.iter().map(|s| format!("Swipe {}", ron(s))));
    caps
}

/// Remove `a`'s binding number `index`, counted as [`binding_caps`]
/// lists them; `false` when there is none.
pub fn unbind(a: &mut Action, index: usize) -> bool {
    let mut i = index;
    macro_rules! take {
        ($v:expr) => {
            if i < $v.len() {
                $v.remove(i);
                return true;
            }
            i -= $v.len();
        };
    }
    take!(a.keys);
    take!(a.gamepad);
    take!(a.axes);
    take!(a.mouse);
    take!(a.swipe);
    let _ = i;
    false
}

/// The comment lines a file starts with (its header).
pub(crate) fn header(text: &str) -> String {
    text.lines()
        .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with("//"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// `line` cut where its `//` comment starts, spaces before it included:
/// the code, then the rest (empty with no comment).
pub(crate) fn split_comment(line: &str) -> (&str, &str) {
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '/' if !quoted && line[i..].starts_with("//") => {
                return line.split_at(line[..i].trim_end().len());
            }
            _ => {}
        }
    }
    (line, "")
}

/// `text` with the field `key: …,` on its own line set to `value`;
/// `in_window` names a field of `window: ( … )`. A missing field is
/// added (in its section). `None` when the file's shape is not one this
/// understands.
pub fn set_field(text: &str, key: &str, value: &str, in_window: bool) -> Option<String> {
    set_section_field(text, key, value, in_window.then_some("window"))
}

/// The blocks `set_section_field` knows: `key: ( … )` at the top level.
const SECTIONS: [&str; 2] = ["window", "physics"];

/// [`set_field`] for any section: `section` names the block (`window`,
/// `physics`) the field lives in, `None` the top level (outside every
/// block). A block written on one line of plain numbers
/// (`physics: (pixels_per_metre: 24.0),`) is opened onto lines first.
pub fn set_section_field(
    text: &str,
    key: &str,
    value: &str,
    section: Option<&str>,
) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if let Some(name) = section {
        open_block(&mut lines, name);
    }
    let block = |lines: &[String], name: &str| -> Option<(usize, Option<usize>)> {
        let start = lines
            .iter()
            .position(|l| l.trim_start().starts_with(&format!("{name}:")))?;
        let indent = indent_of(&lines[start]);
        let end = (start + 1..lines.len()).find(|&i| {
            let l = &lines[i];
            l.trim_start().starts_with(')') && indent_of(l) == indent
        });
        Some((start, end))
    };
    let blocks: Vec<(&str, usize, Option<usize>)> = SECTIONS
        .iter()
        .filter_map(|n| block(&lines, n).map(|(s, e)| (*n, s, e)))
        .collect();
    let inside = |i: usize, (_, s, e): &(&str, usize, Option<usize>)| match e {
        Some(e) => i > *s && i < *e,
        None => false,
    };
    let own = section.and_then(|n| blocks.iter().find(|b| b.0 == n).copied());
    let in_range = |i: usize| match (section, own) {
        (Some(_), Some(b)) => inside(i, &b),
        (Some(_), None) => false,
        (None, _) => !blocks.iter().any(|b| inside(i, b)),
    };
    let found = (0..lines.len()).find(|&i| {
        let t = lines[i].trim_start();
        in_range(i)
            && t.starts_with(&format!("{key}:"))
            && split_comment(t).0.trim_end().ends_with(',')
    });
    match found {
        Some(i) => {
            let pad = &lines[i][..indent_of(&lines[i])];
            let comment = split_comment(&lines[i]).1;
            lines[i] = format!("{pad}{key}: {value},{comment}");
        }
        None => match (section, own) {
            (Some(_), Some((_, s, Some(_)))) => {
                let pad = " ".repeat(indent_of(&lines[s]) + 4);
                lines.insert(s + 1, format!("{pad}{key}: {value},"));
            }
            (Some(_), Some((_, _, None))) => return None,
            (Some(name), None) => {
                let end = lines.iter().rposition(|l| l.trim() == ")")?;
                lines.insert(
                    end,
                    format!("    {name}: (\n        {key}: {value},\n    ),"),
                );
            }
            (None, _) => {
                let end = lines.iter().rposition(|l| l.trim() == ")")?;
                lines.insert(end, format!("    {key}: {value},"));
            }
        },
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// Open `name: (a: 1, b: 2),` written on one line onto a line per field,
/// when its fields hold no brackets of their own.
fn open_block(lines: &mut Vec<String>, name: &str) {
    let Some(i) = lines
        .iter()
        .position(|l| l.trim_start().starts_with(&format!("{name}:")))
    else {
        return;
    };
    let (line, comment) = split_comment(&lines[i]);
    let (line, comment) = (line.trim().to_string(), comment.to_string());
    let Some(inner) = line
        .strip_prefix(&format!("{name}:"))
        .map(str::trim)
        .and_then(|r| r.strip_prefix('('))
        .and_then(|r| r.strip_suffix("),").or_else(|| r.strip_suffix(')')))
    else {
        return;
    };
    if inner.contains(['(', ')', '[', ']', '"']) {
        return;
    }
    let pad = " ".repeat(indent_of(&lines[i]));
    let mut block = vec![format!("{pad}{name}: ({comment}")];
    block.extend(
        inner
            .split(',')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(|f| format!("{pad}    {f},")),
    );
    block.push(format!("{pad}),"));
    lines.splice(i..=i, block);
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// `game.eproject`'s text after the edits from `before` to `after`,
/// comments and layout kept.
pub fn write_project(original: &str, before: &Project, after: &Project) -> String {
    let edited = edit_project(original, before, after);
    match edited {
        Some(text) if Project::from_ron(&text).ok().as_ref() == Some(after) => text,
        _ => {
            let text = format!("{}{}\n", header(original), after.to_ron().trim_end());
            keep_picture_scale(original, text)
        }
    }
}

/// `text`, written from a [`Project`], with the `picture_scale` of
/// `original`: a project does not hold it.
fn keep_picture_scale(original: &str, text: String) -> String {
    match Project::picture_scale(original) {
        Ok(scale) if scale > 1 => text.replacen(
            "sharp_pixels: true,",
            &format!("sharp_pixels: true,\n        picture_scale: {scale},"),
            1,
        ),
        _ => text,
    }
}

fn edit_project(original: &str, b: &Project, a: &Project) -> Option<String> {
    let mut text = original.to_string();
    let fields: [(&str, String, String, bool); 17] = [
        ("name", ron(&b.name), ron(&a.name), false),
        ("slug", ron(&b.slug), ron(&a.slug), false),
        ("version", ron(&b.version), ron(&a.version), false),
        ("main_scene", ron(&b.main_scene), ron(&a.main_scene), false),
        ("actions", ron(&b.actions), ron(&a.actions), false),
        ("icon", ron(&b.icon), ron(&a.icon), false),
        ("title", ron(&b.window.title), ron(&a.window.title), true),
        ("width", ron(&b.window.width), ron(&a.window.width), true),
        ("height", ron(&b.window.height), ron(&a.window.height), true),
        (
            "virtual_resolution",
            ron(&b.window.virtual_resolution),
            ron(&a.window.virtual_resolution),
            true,
        ),
        (
            "resizable",
            ron(&b.window.resizable),
            ron(&a.window.resizable),
            true,
        ),
        (
            "fullscreen",
            ron(&b.window.fullscreen),
            ron(&a.window.fullscreen),
            true,
        ),
        (
            "sharp_pixels",
            ron(&b.window.sharp_pixels),
            ron(&a.window.sharp_pixels),
            true,
        ),
        ("fit", ron(&b.window.fit), ron(&a.window.fit), true),
        ("scale", ron(&b.window.scale), ron(&a.window.scale), true),
        (
            "max_canvas",
            ron(&b.window.max_canvas),
            ron(&a.window.max_canvas),
            true,
        ),
        (
            "backdrop",
            ron(&b.window.backdrop),
            ron(&a.window.backdrop),
            true,
        ),
    ];
    for (key, before, after, window) in fields {
        if before != after {
            text = set_field(&text, key, &after, window)?;
        }
    }
    if b.mouse_touch != a.mouse_touch {
        text = set_field(&text, "mouse_touch", &ron(&a.mouse_touch), false)?;
    }
    if b.window.high_dpi != a.window.high_dpi {
        text = set_field(&text, "high_dpi", &ron(&a.window.high_dpi), true)?;
    }
    // The rigid-body numbers (wave 3: Project Settings › Physics).
    let (pb, pa) = (&b.physics, &a.physics);
    let physics: [(&str, String, String); 3] = [
        (
            "pixels_per_metre",
            ron(&pb.pixels_per_metre),
            ron(&pa.pixels_per_metre),
        ),
        ("gravity", ron(&pb.gravity), ron(&pa.gravity)),
        ("sub_steps", ron(&pb.sub_steps), ron(&pa.sub_steps)),
    ];
    for (key, before, after) in physics {
        if before != after {
            text = set_section_field(&text, key, &after, Some("physics"))?;
        }
    }
    // The phone rows (v0.5 H2).
    if b.window.orientation != a.window.orientation {
        text = set_field(&text, "orientation", &ron(&a.window.orientation), true)?;
    }
    if b.window.safe_area_preview != a.window.safe_area_preview {
        let value = ron(&a.window.safe_area_preview);
        text = set_field(&text, "safe_area_preview", &value, true)?;
    }
    Some(text)
}

/// One action on one line: `(name: "jump", keys: [Space], gamepad: [South])`.
pub fn action_line(a: &Action) -> String {
    let mut parts = vec![format!("name: {}", ron(&a.name))];
    let list = |items: Vec<String>| format!("[{}]", items.join(", "));
    if !a.keys.is_empty() {
        parts.push(format!("keys: {}", list(a.keys.iter().map(ron).collect())));
    }
    if !a.gamepad.is_empty() {
        parts.push(format!(
            "gamepad: {}",
            list(a.gamepad.iter().map(ron).collect())
        ));
    }
    if !a.axes.is_empty() {
        parts.push(format!("axes: {}", list(a.axes.iter().map(ron).collect())));
    }
    if !a.mouse.is_empty() {
        parts.push(format!(
            "mouse: {}",
            list(a.mouse.iter().map(ron).collect())
        ));
    }
    if !a.swipe.is_empty() {
        parts.push(format!(
            "swipe: {}",
            list(a.swipe.iter().map(ron).collect())
        ));
    }
    format!("({})", parts.join(", "))
}

/// What triggers `a`, for people: `Left, A · DPadLeft`.
pub fn binding_text(a: &Action) -> String {
    let mut groups = Vec::new();
    let join = |items: Vec<String>| items.join(", ");
    if !a.keys.is_empty() {
        groups.push(join(a.keys.iter().map(ron).collect()));
    }
    if !a.gamepad.is_empty() {
        groups.push(join(
            a.gamepad
                .iter()
                .map(|g| format!("pad {}", ron(g)))
                .collect(),
        ));
    }
    if !a.axes.is_empty() {
        groups.push(join(
            a.axes.iter().map(|g| format!("pad {}", ron(g))).collect(),
        ));
    }
    if !a.mouse.is_empty() {
        groups.push(join(
            a.mouse
                .iter()
                .map(|m| format!("mouse {}", ron(m)))
                .collect(),
        ));
    }
    if !a.swipe.is_empty() {
        groups.push(join(
            a.swipe
                .iter()
                .map(|s| format!("swipe {}", ron(s)))
                .collect(),
        ));
    }
    if groups.is_empty() {
        "nothing yet".into()
    } else {
        groups.join(" · ")
    }
}

/// The action map file's text for `map`, from the `original` file:
/// its head (up to `actions: [`) and tail kept, each action's comment
/// lines kept above it.
pub fn write_actions(original: &str, map: &ActionMap) -> String {
    let edited = edit_actions(original, map);
    match edited {
        Some(text) if ActionMap::from_ron(&text).ok().as_ref() == Some(map) => text,
        _ => format!("{}{}\n", header(original), map.to_ron().trim_end()),
    }
}

fn edit_actions(original: &str, map: &ActionMap) -> Option<String> {
    let entries: Vec<(String, String)> = map
        .actions
        .iter()
        .map(|a| (a.name.clone(), action_line(a)))
        .collect();
    write_list(original, "actions", &entries)
}

/// `original` with the list `key: [ … ]` rewritten as `entries`, one
/// `(name, line)` per line: each under the comment lines that stood
/// above the entry of that name, the file's head and tail kept, comment
/// lines after the last entry kept at the end. `None` when the file has
/// no such list.
pub fn write_list(original: &str, key: &str, entries: &[(String, String)]) -> Option<String> {
    let lines: Vec<&str> = original.lines().collect();
    let open = lines.iter().position(|l| {
        l.trim_start().starts_with(&format!("{key}:")) && l.trim_end().ends_with('[')
    })?;
    let close = (open + 1..lines.len()).find(|&i| lines[i].trim_start().starts_with(']'))?;
    let pad = (open + 1..close)
        .map(|i| lines[i])
        .find(|l| l.trim_start().starts_with('('))
        .map_or_else(
            || " ".repeat(indent_of(lines[open]) + 4),
            |l| l[..indent_of(l)].to_string(),
        );
    let mut comments: std::collections::HashMap<String, Vec<&str>> = Default::default();
    let mut waiting: Vec<&str> = Vec::new();
    for &line in &lines[open + 1..close] {
        let t = line.trim_start();
        if t.starts_with("//") {
            waiting.push(line);
        } else if let Some(name) = name_in(t) {
            comments.insert(name, std::mem::take(&mut waiting));
        } else if t.is_empty() && !waiting.is_empty() {
            waiting.push(line);
        }
    }
    let mut out: Vec<String> = lines[..=open].iter().map(|l| l.to_string()).collect();
    for (name, line) in entries {
        for c in comments.get(name).into_iter().flatten() {
            out.push(c.to_string());
        }
        out.push(format!("{pad}{line},"));
    }
    out.extend(waiting.iter().map(|l| l.to_string()));
    out.extend(lines[close..].iter().map(|l| l.to_string()));
    let mut text = out.join("\n");
    if original.ends_with('\n') {
        text.push('\n');
    }
    Some(text)
}

/// The `name: "…"` on an action's line.
/// [`set_field`], adding a missing `key` on the line before the
/// `anchor:` one (`clips:`, `tiles:`), with its indent.
pub fn set_before(text: &str, key: &str, value: &str, anchor: &str) -> Option<String> {
    let has = text
        .lines()
        .any(|l| l.trim_start().starts_with(&format!("{key}:")));
    if has {
        return set_field(text, key, value, false);
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with(&format!("{anchor}:")))?;
    let pad = lines[at][..indent_of(&lines[at])].to_string();
    lines.insert(at, format!("{pad}{key}: {value},"));
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// `text` without the one-line field `key: …,`; `None` when it is not
/// on one line.
pub fn remove_field(text: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with(&format!("{key}:")))?;
    if !lines[at].trim_end().ends_with(',') {
        return None;
    }
    let mut out: Vec<&str> = lines[..at].to_vec();
    out.extend_from_slice(&lines[at + 1..]);
    let mut out = out.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// The entries of the list `key: [ … ]` as written, one per line, by
/// their `name: "…"`: the line without its indent and trailing comma.
pub fn entry_lines(text: &str, key: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if !inside {
            inside = t.starts_with(&format!("{key}:")) && t.ends_with('[');
            continue;
        }
        if t.starts_with(']') {
            break;
        }
        if t.starts_with('(')
            && t.ends_with("),")
            && let Some(name) = name_in(t)
        {
            out.insert(name, t.trim_end_matches(',').to_string());
        }
    }
    out
}

fn name_in(line: &str) -> Option<String> {
    let at = line.find("name:")?;
    let rest = line[at + 5..].trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_input::{GamepadButton, Key};

    #[test]
    fn bindings_show_as_keycaps_and_unbind_one_by_one() {
        let mut a = Action {
            name: "left".into(),
            keys: vec![Key::Left, Key::A],
            gamepad: vec![GamepadButton::DPadLeft, GamepadButton::South],
            ..Action::default()
        };
        assert_eq!(binding_caps(&a), ["←  Left", "A", "D-pad ←", "Pad South"]);
        assert!(unbind(&mut a, 2), "the third: the D-pad");
        assert_eq!(binding_caps(&a), ["←  Left", "A", "Pad South"]);
        assert!(unbind(&mut a, 0));
        assert!(!unbind(&mut a, 2), "only two left");
        assert_eq!(binding_caps(&a), ["A", "Pad South"]);
    }

    const PROJECT: &str = r#"// A game.
// Two lines.
(
    format: 1,
    name: "Afterglow",
    slug: "afterglow",
    version: "0.1.0",
    window: (
        width: 960,
        height: 540,
        virtual_resolution: Some((320, 180)),
    ),
    main_scene: "scenes/title.escene",
    actions: Some("actions.ron"),
)
"#;

    #[test]
    fn project_fields_change_in_place() {
        let before = Project::from_ron(PROJECT).unwrap();
        let mut after = before.clone();
        after.name = "Afterglow II".into();
        after.window.width = 1280;
        after.window.virtual_resolution = None;
        after.window.resizable = false;
        after.window.fullscreen = true;
        let text = write_project(PROJECT, &before, &after);
        assert!(text.starts_with("// A game.\n// Two lines.\n(\n"));
        assert!(text.contains("    name: \"Afterglow II\",\n"));
        assert!(text.contains("        width: 1280,\n        height: 540,\n"));
        assert!(text.contains("        virtual_resolution: None,\n"));
        assert!(text.contains("        resizable: false,\n"), "{text}");
        assert!(text.contains("        fullscreen: true,\n"), "{text}");
        assert_eq!(Project::from_ron(&text).unwrap(), after);
        // Nothing changed: the same bytes.
        assert_eq!(write_project(PROJECT, &before, &before), PROJECT);
    }

    #[test]
    fn mouse_touch_is_written_at_the_top_level() {
        let before = Project::from_ron(PROJECT).unwrap();
        let mut after = before.clone();
        after.mouse_touch = true;
        let text = write_project(PROJECT, &before, &after);
        assert!(text.contains("\n    mouse_touch: true,\n)"), "{text}");
        assert!(text.starts_with("// A game.\n"));
        assert_eq!(Project::from_ron(&text).unwrap(), after);
    }

    #[test]
    fn physics_numbers_change_in_place_with_comments_kept() {
        let before = Project::from_ron(PROJECT).unwrap();
        // No physics block yet: one is added.
        let mut after = before.clone();
        after.physics.pixels_per_metre = 24.0;
        let text = write_project(PROJECT, &before, &after);
        assert!(text.starts_with("// A game.\n// Two lines.\n"));
        assert!(
            text.contains("\n    physics: (\n        pixels_per_metre: 24.0,\n    ),\n)"),
            "{text}"
        );
        assert_eq!(Project::from_ron(&text).unwrap(), after);
        // Then gravity and sub-steps beside it, the comment kept.
        let commented = text.replace(
            "        pixels_per_metre: 24.0,\n",
            "        // The firewood scale.\n        pixels_per_metre: 24.0,\n",
        );
        let mut again = after.clone();
        again.physics.gravity = 12.5;
        again.physics.sub_steps = 8;
        let text = write_project(&commented, &after, &again);
        assert!(text.contains("        // The firewood scale.\n"), "{text}");
        assert!(text.contains("        gravity: 12.5,\n"), "{text}");
        assert!(text.contains("        sub_steps: 8,\n"), "{text}");
        assert_eq!(Project::from_ron(&text).unwrap(), again);
        // Another setting leaves the physics block as written.
        let mut renamed = again.clone();
        renamed.name = "Fell".into();
        let text2 = write_project(&text, &again, &renamed);
        assert!(
            text2.contains("        // The firewood scale.\n"),
            "{text2}"
        );
        assert!(text2.contains("    name: \"Fell\",\n"));
    }

    #[test]
    fn a_physics_block_on_one_line_is_opened_to_edit_it() {
        let one = PROJECT.replace(
            "    actions: Some(\"actions.ron\"),\n",
            "    actions: Some(\"actions.ron\"),\n    physics: (pixels_per_metre: 24.0, sub_steps: 2),\n",
        );
        let before = Project::from_ron(&one).unwrap();
        let mut after = before.clone();
        after.physics.gravity = 20.0;
        let text = write_project(&one, &before, &after);
        assert!(text.contains("    physics: (\n"), "{text}");
        assert!(text.contains("        sub_steps: 2,\n"), "{text}");
        assert!(text.contains("        gravity: 20.0,\n"), "{text}");
        assert!(text.starts_with("// A game.\n"));
        assert_eq!(Project::from_ron(&text).unwrap(), after);
    }

    #[test]
    fn the_phone_rows_are_written_in_the_window() {
        use ember_assets::project::{Orientation, SafeAreaPreview};
        let before = Project::from_ron(PROJECT).unwrap();
        let mut after = before.clone();
        after.window.orientation = Orientation::Portrait;
        after.window.safe_area_preview = SafeAreaPreview::Phone;
        let text = write_project(PROJECT, &before, &after);
        assert!(text.contains("        orientation: Portrait,\n"), "{text}");
        assert!(
            text.contains("        safe_area_preview: Phone,\n"),
            "{text}"
        );
        assert_eq!(Project::from_ron(&text).unwrap(), after);
    }

    const ACTIONS: &str = r#"// Inputs.
(
    actions: [
        (name: "left", keys: [Left, A], gamepad: [DPadLeft]),
        // Jumping.
        (name: "jump", keys: [Space]),
        // Dev only.
    ],
)
"#;

    #[test]
    fn actions_keep_their_comments() {
        let mut map = ActionMap::from_ron(ACTIONS).unwrap();
        assert_eq!(
            write_actions(ACTIONS, &map),
            ACTIONS,
            "unchanged: same bytes"
        );
        map.actions[1].gamepad.push(GamepadButton::South);
        map.actions.push(Action {
            name: "dash".into(),
            keys: vec![Key::X],
            ..Action::default()
        });
        map.actions.remove(0);
        let text = write_actions(ACTIONS, &map);
        assert_eq!(
            text,
            "// Inputs.\n(\n    actions: [\n        // Jumping.\n        (name: \"jump\", keys: [Space], gamepad: [South]),\n        (name: \"dash\", keys: [X]),\n        // Dev only.\n    ],\n)\n"
        );
        assert_eq!(binding_text(&map.actions[0]), "Space · pad South");
    }

    #[test]
    fn a_stick_binding_is_written_on_its_line_and_read_back() {
        let mut map = ActionMap::from_ron(ACTIONS).unwrap();
        map.actions[0]
            .axes
            .push(ember_input::GamepadAxis::LeftStickLeft);
        let text = write_actions(ACTIONS, &map);
        assert!(
            text.contains(
                "(name: \"left\", keys: [Left, A], gamepad: [DPadLeft], axes: [LeftStickLeft]),"
            ),
            "{text}"
        );
        assert!(text.contains("        // Jumping.\n"));
        assert_eq!(ActionMap::from_ron(&text).unwrap(), map);
        assert_eq!(
            binding_text(&map.actions[0]),
            "Left, A · pad DPadLeft · pad LeftStickLeft"
        );
    }

    /// A comment after a field, on its line, stays there and does not
    /// cost the file its other comments.
    #[test]
    fn a_comment_after_a_field_is_kept() {
        let original = r#"// A game.
(
    format: 1,
    name: "Notes // and more", // the title
    slug: "notes",
    window: ( // how it opens
        // As wide as a phone is tall.
        width: 960, // the window
        height: 540,
    ),
    physics: (gravity: 9.81), // the Earth
    main_scene: "main.escene",
)
"#;
        let before = Project::from_ron(original).unwrap();
        let mut after = before.clone();
        after.name = "Notes".into();
        after.window.width = 1280;
        after.physics.gravity = 1.5;
        let text = write_project(original, &before, &after);
        assert_eq!(Project::from_ron(&text).unwrap(), after);
        for line in [
            "    name: \"Notes\", // the title\n",
            "    window: ( // how it opens\n",
            "        // As wide as a phone is tall.\n",
            "        width: 1280, // the window\n",
            "    physics: ( // the Earth\n        gravity: 1.5,\n    ),\n",
        ] {
            assert!(text.contains(line), "{line:?} in\n{text}");
        }
    }
    #[test]
    fn saving_settings_keeps_the_picture_scale() {
        let original = r#"(format: 1, name: "A", slug: "a", main_scene: "main.escene",
    window: (virtual_resolution: Some((640, 360)), sharp_pixels: true, picture_scale: 2, fit: Wider),
)"#;
        let before = Project::from_ron(original).unwrap();
        let mut after = before.clone();
        after.window.width = 1280;
        after.physics.gravity = 1.5;
        after.export.leave_out = vec!["notes".into()];
        let text = write_project(original, &before, &after);
        assert_eq!(Project::from_ron(&text).unwrap(), after);
        assert_eq!(Project::picture_scale(&text).unwrap(), 2, "{text}");
    }
}
