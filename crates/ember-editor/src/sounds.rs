//! Reading and changing `sound.emix` (ADR-157): the one implementation
//! behind `editor.*`, the MCP tools and the Sound tab. Every change is
//! checked and written at once, so there is never an unsaved copy to
//! disagree with.

use crate::animations::Args;
use ember_core::Variant;
use ember_scene::sound_mix::{MIX_FILE, MixDucking, MixEffect, MixFile};
use std::path::Path;

/// The file's text; `None` when there is none yet.
pub fn text(dir: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(dir.join(MIX_FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{MIX_FILE}: {e}")),
    }
}

/// Put `text` in the file, or take the file away with `None`.
pub fn write_text(dir: &Path, text: Option<&str>) -> Result<(), String> {
    let path = dir.join(MIX_FILE);
    let done = match text {
        Some(text) => std::fs::write(&path, text),
        None => std::fs::remove_file(&path),
    };
    done.map_err(|e| format!("{MIX_FILE}: {e}"))
}

/// The file; one that changes nothing when there is none yet.
pub fn load(dir: &Path) -> Result<MixFile, String> {
    match text(dir)? {
        Some(text) => MixFile::from_ron(&text).map_err(|e| format!("{MIX_FILE}: {e}")),
        None => Ok(MixFile::default()),
    }
}

/// Check `file` and write it, keeping the comment at the top of what was
/// there. A wrong mix is not written.
pub fn save(dir: &Path, file: &MixFile) -> Result<(), String> {
    file.to_mix()?;
    let old = text(dir)?.unwrap_or_default();
    let header: String = old
        .lines()
        .take_while(|l| l.trim_start().starts_with("//") || l.trim().is_empty())
        .map(|l| format!("{l}\n"))
        .collect();
    let body = file.to_ron()?;
    write_text(dir, Some(&format!("{header}{}\n", body.trim_end())))
}

/// One of the operations of `editor.*` and the MCP tools: `read`,
/// `set_group`, `remove_group`, `set_ducking`, `remove_ducking`,
/// `set_clip` or `remove_clip`.
pub fn run(dir: &Path, op: &str, args: &Args) -> Result<Variant, String> {
    let mut file = load(dir)?;
    if op == "read" {
        return Ok(describe(&file, text(dir)?.is_some()));
    }
    change(&mut file, op, args)?;
    save(dir, &file)?;
    Ok(Variant::Nil)
}

/// Apply the operation `op` to `file`.
pub fn change(file: &mut MixFile, op: &str, args: &Args) -> Result<(), String> {
    let needed = |key: &str| {
        string(args, key)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("`{key}` is needed"))
    };
    match op {
        "set_group" => {
            only(
                args,
                &["name", "volume", "parent", "near", "reach", "effects"],
            )?;
            let name = needed("name")?;
            let group = file.groups.entry(name).or_default();
            if let Some(v) = number(args, "volume")? {
                group.volume = v;
            }
            if let Some(v) = string(args, "parent")? {
                group.parent = v;
            }
            if let Some(v) = number(args, "near")? {
                group.near = v;
            }
            if let Some(v) = number(args, "reach")? {
                group.reach = v;
            }
            match args.get("effects") {
                None => {}
                Some(Variant::Array(list)) => {
                    group.effects = list.iter().map(effect).collect::<Result<_, _>>()?;
                }
                // An empty Luau table reads as a map.
                Some(Variant::Map(m)) if m.is_empty() => group.effects.clear(),
                Some(_) => return Err("`effects` is a list".into()),
            }
        }
        "remove_group" => {
            let name = needed("name")?;
            if file.groups.remove(&name).is_none() {
                return Err(format!("the file has no group `{name}`"));
            }
        }
        "set_ducking" => {
            only(args, &["lower", "under", "to", "attack", "release"])?;
            let (lower, under) = (needed("lower")?, needed("under")?);
            let at = file
                .ducking
                .iter()
                .position(|r| r.lower == lower && r.under == under);
            let at = at.unwrap_or_else(|| {
                file.ducking.push(MixDucking::new(lower, under));
                file.ducking.len() - 1
            });
            let rule = &mut file.ducking[at];
            if let Some(v) = number(args, "to")? {
                rule.to = v;
            }
            if let Some(v) = number(args, "attack")? {
                rule.attack = v;
            }
            if let Some(v) = number(args, "release")? {
                rule.release = v;
            }
        }
        "remove_ducking" => {
            let (lower, under) = (needed("lower")?, needed("under")?);
            let before = file.ducking.len();
            file.ducking
                .retain(|r| r.lower != lower || r.under != under);
            if file.ducking.len() == before {
                return Err(format!("nothing lowers `{lower}` under `{under}`"));
            }
        }
        "set_clip" => {
            let (path, group) = (needed("path")?, needed("group")?);
            file.clips.insert(path, group);
        }
        "remove_clip" => {
            let path = needed("path")?;
            if file.clips.remove(&path).is_none() {
                return Err(format!("`{path}` is not in the list"));
            }
        }
        _ => return Err(format!("no sound operation {op:?}")),
    }
    Ok(())
}

/// Refuse a name that would be dropped without a word.
fn only(args: &Args, names: &[&str]) -> Result<(), String> {
    match args
        .keys()
        .find(|k| !names.contains(&k.as_str()) && k.as_str() != "op")
    {
        Some(key) => Err(format!(
            "there is no `{key}` (there are {})",
            names.join(", ")
        )),
        None => Ok(()),
    }
}

fn string(args: &Args, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Variant::Nil) => Ok(None),
        Some(Variant::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("`{key}` is a text")),
    }
}

fn number(args: &Args, key: &str) -> Result<Option<f32>, String> {
    match args.get(key) {
        None | Some(Variant::Nil) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|n| Some(n as f32))
            .ok_or_else(|| format!("`{key}` is a number")),
    }
}

/// `{ type = "Echo", seconds, feedback, mix }` and its like.
fn effect(given: &Variant) -> Result<MixEffect, String> {
    let Variant::Map(m) = given else {
        return Err("an effect is { type = ..., ... }".into());
    };
    let value = |key: &str| {
        m.get(key)
            .and_then(Variant::as_f64)
            .map(|n| n as f32)
            .ok_or_else(|| format!("the effect needs the number `{key}`"))
    };
    let kind = match m.get("type") {
        Some(Variant::String(s)) => s.as_str(),
        _ => "",
    };
    Ok(match kind {
        "Echo" => MixEffect::Echo {
            seconds: value("seconds")?,
            feedback: value("feedback")?,
            mix: value("mix")?,
        },
        "LowPass" => MixEffect::LowPass {
            hertz: value("hertz")?,
        },
        "HighPass" => MixEffect::HighPass {
            hertz: value("hertz")?,
        },
        _ => return Err("an effect's `type` is Echo, LowPass or HighPass".into()),
    })
}

/// A number as written: 0.35, not 0.3499999940395355.
fn float(v: f32) -> Variant {
    Variant::Float(v.to_string().parse().unwrap_or_else(|_| v.into()))
}

fn map<const N: usize>(entries: [(&str, Variant); N]) -> Variant {
    Variant::Map(
        entries
            .map(|(k, v)| (k.to_string(), v))
            .into_iter()
            .collect(),
    )
}

/// The mix as `read` gives it: the groups every mix has are there too.
fn describe(file: &MixFile, exists: bool) -> Variant {
    let mut groups = file.groups.clone();
    for name in ["music", "effects", "voice"] {
        groups.entry(name.into()).or_default();
    }
    let effect = |e: &MixEffect| {
        let text = |s: &str| Variant::String(s.into());
        match *e {
            MixEffect::Echo {
                seconds,
                feedback,
                mix,
            } => map([
                ("type", text("Echo")),
                ("seconds", float(seconds)),
                ("feedback", float(feedback)),
                ("mix", float(mix)),
            ]),
            MixEffect::LowPass { hertz } => {
                map([("type", text("LowPass")), ("hertz", float(hertz))])
            }
            MixEffect::HighPass { hertz } => {
                map([("type", text("HighPass")), ("hertz", float(hertz))])
            }
        }
    };
    let groups = groups
        .iter()
        .map(|(name, g)| {
            let group = map([
                ("volume", float(g.volume)),
                ("parent", Variant::String(g.parent.clone())),
                ("near", float(g.near)),
                ("reach", float(g.reach)),
                (
                    "effects",
                    Variant::Array(g.effects.iter().map(effect).collect()),
                ),
            ]);
            (name.clone(), group)
        })
        .collect();
    let ducking = file
        .ducking
        .iter()
        .map(|r| {
            map([
                ("lower", Variant::String(r.lower.clone())),
                ("under", Variant::String(r.under.clone())),
                ("to", float(r.to)),
                ("attack", float(r.attack)),
                ("release", float(r.release)),
            ])
        })
        .collect();
    let clips = file
        .clips
        .iter()
        .map(|(path, group)| (path.clone(), Variant::String(group.clone())))
        .collect();
    map([
        ("file", Variant::String(MIX_FILE.into())),
        ("exists", Variant::Bool(exists)),
        ("groups", Variant::Map(groups)),
        ("ducking", Variant::Array(ducking)),
        ("clips", Variant::Map(clips)),
    ])
}
