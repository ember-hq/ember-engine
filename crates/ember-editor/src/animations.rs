//! Reading and changing `.eanim` files (ADR-155): the one implementation
//! behind `editor.*`, the MCP tools and the timeline panel. Every change is
//! written at once, so there is never an unsaved copy to disagree with.

use ember_core::{Color, Variant};
use ember_scene::animation::{
    ANIMATION_FORMAT, Animation, AnimationFile, AnimationRepeat, Condition, KeyData, KeyEase,
    Machine, MachineState, Track, TrackId, Transition,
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
            machines: BTreeMap::new(),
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
/// `remove`, `set_key`, `remove_key`, `move_key`, `machines`,
/// `set_machine` or `remove_machine`.
pub fn run(dir: &Path, op: &str, args: &Args) -> Result<Variant, String> {
    let rel = string(args, "file")?.ok_or("`file` is needed: the .eanim file")?;
    let mut file = load(dir, &rel)?;
    if op == "read" || op == "machines" {
        if text(dir, &rel)?.is_none() {
            return Err(format!("{rel}: there is no such file"));
        }
        return Ok(if op == "read" {
            describe(&file)
        } else {
            describe_machines(&file)
        });
    }
    let name = string(args, "name")?.ok_or("`name` is needed")?;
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
    if op == "set_machine" {
        let mut machine = machine(args)?;
        machine.check(file)?;
        // Where a person put the states in the editor stays.
        if let Some(old) = file.machines.get(name) {
            for (state, s) in &mut machine.states {
                s.at = old.states.get(state).and_then(|o| o.at);
            }
        }
        file.machines.insert(name.into(), machine);
        return Ok(());
    }
    if op == "remove_machine" {
        return file
            .machines
            .remove(name)
            .map(drop)
            .ok_or_else(|| format!("there is no machine {name:?}"));
    }
    let missing = || format!("there is no animation {name:?}");
    if op == "rename" {
        let to = string(args, "to")?.ok_or("`to` is needed: the new name")?;
        if to.is_empty() || file.animations.contains_key(&to) {
            return Err(format!("`to` is a name no animation has, not {to:?}"));
        }
        let animation = file.animations.remove(name).ok_or_else(missing)?;
        file.animations.insert(to.clone(), animation);
        // The states that play it follow.
        for machine in file.machines.values_mut() {
            for state in machine.states.values_mut() {
                if state.animation == name {
                    state.animation.clone_from(&to);
                }
            }
        }
        return Ok(());
    }
    if op == "remove" {
        let plays = |m: &Machine| m.states.values().any(|s| s.animation == name);
        if let Some((machine, _)) = file.machines.iter().find(|(_, m)| plays(m)) {
            return Err(format!(
                "a state of the machine {machine:?} plays {name:?}: change it first"
            ));
        }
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

/// Named entries; an empty list is no entries too.
fn entries<'a>(
    v: Option<&'a Variant>,
    what: &str,
) -> Result<Vec<(&'a String, &'a Variant)>, String> {
    match v {
        Some(Variant::Map(m)) => Ok(m.iter().collect()),
        Some(Variant::Array(a)) if a.is_empty() => Ok(Vec::new()),
        None | Some(Variant::Nil) => Ok(Vec::new()),
        Some(_) => Err(format!("{what} is a table of names")),
    }
}

fn list<'a>(v: Option<&'a Variant>, what: &str) -> Result<&'a [Variant], String> {
    match v {
        Some(Variant::Array(a)) => Ok(a),
        Some(Variant::Map(m)) if m.is_empty() => Ok(&[]),
        None | Some(Variant::Nil) => Ok(&[]),
        Some(_) => Err(format!("{what} is a list")),
    }
}

fn fields(v: &Variant, what: &str) -> Result<Args, String> {
    match v {
        Variant::Map(m) => Ok(m.clone()),
        _ => Err(format!("{what} is a table")),
    }
}

fn machine(args: &Args) -> Result<Machine, String> {
    let mut states = BTreeMap::new();
    for (name, v) in entries(args.get("states"), "`states`")? {
        let state = match v {
            Variant::String(animation) => MachineState {
                animation: animation.clone(),
                speed: 1.0,
                at: None,
            },
            v => {
                let f = fields(v, "a state")?;
                MachineState {
                    animation: string(&f, "animation")?.ok_or("a state needs `animation`")?,
                    speed: number(&f, "speed")?.unwrap_or(1.0),
                    at: None,
                }
            }
        };
        states.insert(name.clone(), state);
    }
    let mut transitions = Vec::new();
    for v in list(args.get("transitions"), "`transitions`")? {
        let f = fields(v, "a transition")?;
        transitions.push(Transition {
            from: string(&f, "from")?.ok_or("a transition needs `from`")?,
            to: string(&f, "to")?.ok_or("a transition needs `to`")?,
            blend: number(&f, "blend")?.unwrap_or(0.0),
            at_end: f.get("at_end") == Some(&Variant::Bool(true)),
            when: list(f.get("when"), "`when`")?
                .iter()
                .map(condition)
                .collect::<Result<_, _>>()?,
        });
    }
    Ok(Machine {
        start: string(args, "start")?.ok_or("`start` is needed: the first state")?,
        states,
        transitions,
    })
}

/// `{ param }` is a trigger, else `{ param, op, value }`.
fn condition(v: &Variant) -> Result<Condition, String> {
    let shape = "a condition is { param } or { param, \"is\"|\"not\"|\"above\"|\"below\", value }";
    let Variant::Array(items) = v else {
        return Err(shape.into());
    };
    match items.as_slice() {
        [Variant::String(p)] => Ok(Condition::Trigger(p.clone())),
        [Variant::String(p), Variant::String(op), v] => {
            let limit = || as_number(v).map(f64::from).ok_or_else(|| shape.to_string());
            match op.as_str() {
                "is" => Ok(Condition::Is(p.clone(), value(v))),
                "not" => Ok(Condition::Not(p.clone(), value(v))),
                "above" => Ok(Condition::Above(p.clone(), limit()?)),
                "below" => Ok(Condition::Below(p.clone(), limit()?)),
                _ => Err(shape.into()),
            }
        }
        _ => Err(shape.into()),
    }
}

/// The machines as plain values, in the shape `set_machine` takes.
fn describe_machines(file: &AnimationFile) -> Variant {
    let text = |s: &str| Variant::String(s.into());
    let condition = |c: &Condition| {
        let items = match c {
            Condition::Trigger(p) => vec![text(p)],
            Condition::Is(p, v) => vec![text(p), text("is"), v.clone()],
            Condition::Not(p, v) => vec![text(p), text("not"), v.clone()],
            Condition::Above(p, n) => vec![text(p), text("above"), Variant::Float(*n)],
            Condition::Below(p, n) => vec![text(p), text("below"), Variant::Float(*n)],
        };
        Variant::Array(items)
    };
    let machine = |m: &Machine| {
        let states = m.states.iter().map(|(name, s)| {
            let state = map([
                ("animation", text(&s.animation)),
                ("speed", seconds(s.speed)),
            ]);
            (name.clone(), state)
        });
        let transitions = m.transitions.iter().map(|t| {
            map([
                ("from", text(&t.from)),
                ("to", text(&t.to)),
                ("blend", seconds(t.blend)),
                ("at_end", Variant::Bool(t.at_end)),
                (
                    "when",
                    Variant::Array(t.when.iter().map(condition).collect()),
                ),
            ])
        });
        map([
            ("start", text(&m.start)),
            ("states", Variant::Map(states.collect())),
            ("transitions", Variant::Array(transitions.collect())),
        ])
    };
    Variant::Map(
        file.machines
            .iter()
            .map(|(name, m)| (name.clone(), machine(m)))
            .collect(),
    )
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
