//! Reading and changing `.eanim` files (ADR-155): the one implementation
//! behind `editor.*`, the MCP tools and the timeline panel. Every change is
//! written at once, so there is never an unsaved copy to disagree with.

use ember_core::{Color, Variant};
use ember_scene::animation::{
    ANIMATION_FORMAT, Animation, AnimationFile, AnimationRepeat, KeyData, KeyEase, Track, TrackId,
};
use glam::Vec2;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What `run` takes, by name.
pub type Args = BTreeMap<String, Variant>;

fn path(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    if !rel.ends_with(".eanim") {
        return Err(format!("`{rel}`: an animation file's name ends in .eanim"));
    }
    crate::files::inside_project(rel).map_err(|e| format!("`{rel}`: {e}"))?;
    Ok(dir.join(rel))
}

/// The text of the file at `rel`; `None` when there is none yet.
pub fn text(dir: &Path, rel: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path(dir, rel)?) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{rel}: {e}")),
    }
}

/// Put `text` in the file at `rel`, or take the file away with `None`.
pub fn write_text(dir: &Path, rel: &str, text: Option<&str>) -> Result<(), String> {
    let path = path(dir, rel)?;
    let done = match text {
        Some(text) => path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, text)),
        None => std::fs::remove_file(&path),
    };
    done.map_err(|e| format!("{rel}: {e}"))
}

/// The file at `rel`; an empty one when there is none yet.
pub fn load(dir: &Path, rel: &str) -> Result<AnimationFile, String> {
    match text(dir, rel)? {
        Some(text) => AnimationFile::from_ron(&text).map_err(|e| format!("{rel}: {e}")),
        None => Ok(AnimationFile {
            format: ANIMATION_FORMAT,
            animations: BTreeMap::new(),
        }),
    }
}

/// Write `file`, keeping the comment at the top of what was there.
pub fn save(dir: &Path, rel: &str, file: &AnimationFile) -> Result<(), String> {
    let old = text(dir, rel)?.unwrap_or_default();
    let header: String = old
        .lines()
        .take_while(|l| l.trim_start().starts_with("//") || l.trim().is_empty())
        .map(|l| format!("{l}\n"))
        .collect();
    let body = file.to_ron()?;
    write_text(dir, rel, Some(&format!("{header}{}\n", body.trim_end())))
}

/// One of the operations of `editor.*` and the MCP tools: `read`, `set`,
/// `remove`, `set_key`, `remove_key` or `move_key`.
pub fn run(dir: &Path, op: &str, args: &Args) -> Result<Variant, String> {
    let rel = string(args, "file")?.ok_or("`file` is needed: the .eanim file")?;
    let mut file = load(dir, &rel)?;
    if op == "read" {
        if text(dir, &rel)?.is_none() {
            return Err(format!("{rel}: there is no such file"));
        }
        return Ok(describe(&file));
    }
    let name = string(args, "name")?.ok_or("`name` is needed: the animation")?;
    change(&mut file, op, &name, args)?;
    save(dir, &rel, &file)?;
    Ok(Variant::Nil)
}

/// Apply the operation `op` on the animation `name` to `file`.
pub fn change(file: &mut AnimationFile, op: &str, name: &str, args: &Args) -> Result<(), String> {
    if op == "set" {
        let animation = file
            .animations
            .entry(name.into())
            .or_insert_with(|| Animation {
                length: 1.0,
                ..Animation::default()
            });
        if let Some(length) = number(args, "length")? {
            if !(length >= 0.0 && length.is_finite()) {
                return Err("`length` must be 0 or more seconds".into());
            }
            animation.length = length;
        }
        if let Some(repeat) = string(args, "repeat")? {
            animation.repeat = match repeat.as_str() {
                "Once" => AnimationRepeat::Once,
                "Loop" => AnimationRepeat::Loop,
                "PingPong" => AnimationRepeat::PingPong,
                _ => {
                    return Err(format!(
                        "`repeat` is Once, Loop or PingPong, not {repeat:?}"
                    ));
                }
            };
        }
        return Ok(());
    }
    let missing = || format!("there is no animation {name:?}");
    if op == "remove" {
        return file.animations.remove(name).map(drop).ok_or_else(missing);
    }
    let animation = file.animations.get_mut(name).ok_or_else(missing)?;
    let id = track_id(args)?;
    let time =
        |key: &str| number(args, key)?.ok_or_else(|| format!("`{key}` is needed, in seconds"));
    match op {
        "set_key" => animation.set_key(&id, time("at")?, key_data(&id, args)?),
        "remove_key" => {
            let at = time("at")?;
            animation
                .remove_key(&id, at)
                .then_some(())
                .ok_or_else(|| format!("no key at {at} on that track"))
        }
        "move_key" => {
            let from = time("from")?;
            animation
                .move_key(&id, from, time("to")?)
                .then_some(())
                .ok_or_else(|| format!("no key at {from} on that track"))
        }
        _ => Err(format!("no animation operation {op:?}")),
    }
}

/// The track the arguments mean: a `property` is a value track, else a
/// `node` or `method` a call track, else the sounds.
fn track_id(args: &Args) -> Result<TrackId, String> {
    let node = string(args, "node")?;
    Ok(match string(args, "property")? {
        Some(property) => TrackId::Value {
            node: node.ok_or("`node` is needed with `property`")?,
            property,
        },
        None if node.is_some() || args.contains_key("method") => TrackId::Call {
            node: node.unwrap_or_else(|| ".".into()),
        },
        None => TrackId::Sound,
    })
}

fn key_data(id: &TrackId, args: &Args) -> Result<KeyData, String> {
    Ok(match id {
        TrackId::Value { .. } => KeyData::Value {
            value: value(args.get("value").ok_or("`value` is needed")?),
            ease: args.get("ease").map(ease).transpose()?,
        },
        TrackId::Call { .. } => KeyData::Call {
            method: string(args, "method")?.ok_or("`method` is needed")?,
            args: match args.get("args") {
                None => Vec::new(),
                Some(Variant::Array(a)) => a.clone(),
                Some(Variant::Vec2(v)) => [v.x, v.y].map(|n| Variant::Float(n.into())).to_vec(),
                Some(_) => return Err("`args` is a list".into()),
            },
        },
        _ => KeyData::Sound {
            clip: string(args, "clip")?.ok_or("give `property`, `method` or `clip`")?,
            volume: number(args, "volume")?.unwrap_or(1.0),
            pitch: number(args, "pitch")?.unwrap_or(1.0),
        },
    })
}

fn numbers(v: &Variant) -> Option<Vec<f32>> {
    let Variant::Array(items) = v else {
        return None;
    };
    items.iter().map(as_number).collect()
}

fn as_number(v: &Variant) -> Option<f32> {
    match v {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

/// A key's value: two numbers are a `Vec2`, three or four a colour.
fn value(v: &Variant) -> Variant {
    match numbers(v).as_deref() {
        Some(&[x, y]) => Variant::Vec2(Vec2::new(x, y)),
        Some(&[r, g, b]) => Variant::Color(Color::new(r, g, b, 1.0)),
        Some(&[r, g, b, a]) => Variant::Color(Color::new(r, g, b, a)),
        _ => v.clone(),
    }
}

/// An ease from its name, or a curve from its four numbers.
pub fn ease(v: &Variant) -> Result<KeyEase, String> {
    if let Some(&[x1, y1, x2, y2]) = numbers(v).as_deref() {
        return Ok(KeyEase::Curve(x1, y1, x2, y2));
    }
    let Variant::String(name) = v else {
        return Err("`ease` is a name or the four numbers of a curve".into());
    };
    ron::from_str(name).map_err(|_| format!("there is no ease {name:?}"))
}

/// The name of `ease`, or `Curve` with its numbers.
pub fn ease_name(ease: KeyEase) -> String {
    ron::to_string(&ease).unwrap_or_default()
}

fn string(args: &Args, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Variant::Nil) => Ok(None),
        Some(Variant::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("`{key}` is text")),
    }
}

fn number(args: &Args, key: &str) -> Result<Option<f32>, String> {
    match args.get(key) {
        None | Some(Variant::Nil) => Ok(None),
        Some(v) => as_number(v)
            .map(Some)
            .ok_or_else(|| format!("`{key}` is a number")),
    }
}

fn map<const N: usize>(entries: [(&str, Variant); N]) -> Variant {
    Variant::Map(entries.map(|(k, v)| (k.to_string(), v)).into())
}

/// Seconds as they were written, not as the nearest `f64` of an `f32`.
fn seconds(t: f32) -> Variant {
    Variant::Float(t.to_string().parse().unwrap_or_default())
}

/// The whole file as plain values.
fn describe(file: &AnimationFile) -> Variant {
    let text = |s: &str| Variant::String(s.into());
    let track = |t: &Track| match t {
        Track::Value {
            node,
            property,
            keys,
        } => map([
            ("node", text(node)),
            ("property", text(property)),
            (
                "keys",
                Variant::Array(
                    keys.iter()
                        .map(|k| {
                            let ease = match k.ease {
                                KeyEase::Curve(a, b, c, d) => {
                                    Variant::Array([a, b, c, d].map(seconds).to_vec())
                                }
                                e => Variant::String(ease_name(e)),
                            };
                            map([
                                ("at", seconds(k.at)),
                                ("value", k.value.clone()),
                                ("ease", ease),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
        Track::Call { node, keys } => map([
            ("node", text(node)),
            (
                "keys",
                Variant::Array(
                    keys.iter()
                        .map(|k| {
                            map([
                                ("at", seconds(k.at)),
                                ("method", text(&k.method)),
                                ("args", Variant::Array(k.args.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
        Track::Sound { keys } => map([(
            "keys",
            Variant::Array(
                keys.iter()
                    .map(|k| {
                        map([
                            ("at", seconds(k.at)),
                            ("clip", text(&k.clip)),
                            ("volume", seconds(k.volume)),
                            ("pitch", seconds(k.pitch)),
                        ])
                    })
                    .collect(),
            ),
        )]),
    };
    Variant::Map(
        file.animations
            .iter()
            .map(|(name, a)| {
                let repeat = format!("{:?}", a.repeat);
                let entry = map([
                    ("length", seconds(a.length)),
                    ("repeat", text(&repeat)),
                    (
                        "tracks",
                        Variant::Array(a.tracks.iter().map(track).collect()),
                    ),
                ]);
                (name.clone(), entry)
            })
            .collect(),
    )
}
