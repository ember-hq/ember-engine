//! `find_path` (ADR-165): the way between two places over a `NavMap2D`, or
//! what closes it, in words and by node. The MCP tool and `editor.find_path`
//! share it.

use crate::animations::Args;
use ember_core::{ClassDB, Variant};
use ember_scene::{NavAgent2D, NavMap2D, NoWay, NodeId, NodeTree};
use glam::Vec2;

/// An end as it was given: a place, or a node.
struct End {
    at: Vec2,
    /// As the answer calls it.
    name: String,
    node: Option<NodeId>,
}

/// What is asked: `from` and `to`, each a place or a node's path, and `map`,
/// a `NavMap2D`'s path. `running`: `tree` is a game's, and what its maps
/// know may be older than where its walls are.
pub fn find_path(
    tree: &NodeTree,
    classes: &ClassDB,
    args: &Args,
    running: bool,
) -> Result<Variant, String> {
    let given = |key: &str| args.get(key).filter(|v| **v != Variant::Nil);
    if let Some(other) = args
        .keys()
        .find(|k| !["from", "to", "map"].contains(&k.as_str()))
    {
        return Err(format!("no option `{other}`"));
    }
    let from = end(tree, "from", given("from"))?;
    let to = end(tree, "to", given("to"))?;
    let id = match given("map") {
        Some(Variant::String(path)) => {
            let id = node_at(tree, path)?;
            if tree.get_as::<NavMap2D>(id).is_none() {
                return Err(format!("`{path}` is no NavMap2D"));
            }
            id
        }
        Some(_) => return Err("`map` is a node's path".into()),
        None => map_for(tree, &from)?,
    };
    let Some(mut map) = tree.nav_map(id) else {
        return Err("the map is gone".into());
    };
    let name = path_of(tree, id);
    let way = map.path_beside(from.at, to.at);
    let mut out = vec![
        ("found", Variant::Bool(way.is_some())),
        ("map", Variant::String(name.clone())),
        ("agent_radius", number(map.agent_radius)),
    ];
    let mut fresh = map.clone();
    fresh.refresh();
    tree.read_nav_map_copy(id, &mut fresh);
    let old = running && fresh.path_beside(from.at, to.at).is_some() != way.is_some();
    if old {
        out.push(("out_of_date", Variant::Bool(true)));
    }
    let late = format!("Something moved since {name} last read the scene: call its `refresh`.");
    if let Some(way) = way {
        let long: f32 = way.windows(2).map(|p| p[0].distance(p[1])).sum();
        let points = way.into_iter().map(Variant::Vec2).collect();
        out.push(("points", Variant::Array(points)));
        out.push(("length", number(long)));
        if old {
            out.push((
                "why",
                Variant::String(format!("It is closed by now. {late}")),
            ));
        }
        return Ok(map_of(out));
    }
    let mut why = if !map.problem().is_empty() {
        format!("{name} finds no way: {}", map.problem())
    } else if old {
        // Nothing stands there any more.
        late
    } else {
        let no = tree.why_no_way(id, &map, from.at, to.at);
        let blockers = no.blockers.iter().map(|(node, at)| {
            let class = tree.get(*node).map(|n| n.as_any().type_id());
            let class = class.and_then(|t| classes.class_of(t)).unwrap_or_default();
            map_of(vec![
                ("path", Variant::String(path_of(tree, *node))),
                ("class", Variant::String(class.into())),
                ("at", Variant::Vec2(*at)),
            ])
        });
        out.push(("blocked_by", Variant::Array(blockers.collect())));
        if let Some((at, fits)) = no.gap {
            let gap = vec![("at", Variant::Vec2(at)), ("agent_radius", number(fits))];
            out.push(("widest_gap", map_of(gap)));
        }
        in_words(tree, &no, &map, &name, [&from, &to])
    };
    if let Some(near) = map
        .path_near(from.at, to.at)
        .and_then(|w| w.last().copied())
    {
        out.push(("nearest", Variant::Vec2(near)));
        why += &format!(" One gets as near as {}.", place(near));
    }
    out.push(("why", Variant::String(why)));
    Ok(map_of(out))
}

/// Why there is no way, in a sentence or two.
fn in_words(tree: &NodeTree, no: &NoWay, map: &NavMap2D, name: &str, ends: [&End; 2]) -> String {
    let paths: Vec<String> = no.blockers.iter().map(|b| path_of(tree, b.0)).collect();
    if let Some(at) = no.end {
        let [from, to] = ends;
        let end = if from.at == at { from } else { to };
        return if paths == [end.name.clone()] {
            format!(
                "{} is in the way itself: ask for a place beside it.",
                end.name
            )
        } else if paths.is_empty() {
            format!("{} is off {name}, or where walking costs 0.", end.name)
        } else {
            format!("{} is in {}.", end.name, all(&paths))
        };
    }
    let mut why = match (paths.as_slice(), no.alone) {
        ([], _) => format!("Cells of {name} that cost 0, or its edges, close the way."),
        ([one], true) => format!("{one} closes the way at {}.", place(no.blockers[0].1)),
        ([one, rest @ ..], true) => format!(
            "{one} closes the way at {}. Without {} it would be open too.",
            place(no.blockers[0].1),
            any(rest)
        ),
        (several, false) => format!("{} close the way together.", all(several)),
    };
    if let Some((at, fits)) = no.gap {
        why += &format!(
            " The widest gap, at {}, lets an agent_radius of {} through, and {name} has {}.",
            place(at),
            round(fits),
            round(map.agent_radius)
        );
    }
    why
}

fn all(names: &[String]) -> String {
    listed(names, "and")
}

fn any(names: &[String]) -> String {
    listed(names, "or")
}

fn listed(names: &[String], word: &str) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} {word} {last}", first.join(", ")),
    }
}

/// To a tenth, downwards: a radius of it still fits.
fn round(v: f32) -> f32 {
    (v * 10.0).floor() / 10.0
}

fn place(p: Vec2) -> String {
    format!("({}, {})", p.x.round(), p.y.round())
}

/// To a hundredth: more is noise to read.
fn number(v: f32) -> Variant {
    Variant::Float((f64::from(v) * 100.0).round() / 100.0)
}

fn map_of(entries: Vec<(&str, Variant)>) -> Variant {
    let own = |(k, v): (&str, Variant)| (k.to_string(), v);
    Variant::Map(entries.into_iter().map(own).collect())
}

fn end(tree: &NodeTree, key: &str, value: Option<&Variant>) -> Result<End, String> {
    let at = match value {
        Some(Variant::String(path)) => {
            let node = node_at(tree, path)?;
            return Ok(End {
                at: tree.global_position(node),
                name: path_of(tree, node),
                node: Some(node),
            });
        }
        Some(Variant::Vec2(at)) => Some(*at),
        Some(Variant::Array(list)) => match list.as_slice() {
            [x, y] => x
                .as_f64()
                .zip(y.as_f64())
                .map(|(x, y)| Vec2::new(x as f32, y as f32)),
            _ => None,
        },
        _ => None,
    };
    let at = at.filter(|at| at.is_finite());
    let at = at.ok_or_else(|| format!("`{key}` is a place, [x, y], or a node's path"))?;
    Ok(End {
        at,
        name: format!("`{key}` {}", place(at)),
        node: None,
    })
}

fn node_at(tree: &NodeTree, path: &str) -> Result<NodeId, String> {
    let root = tree.root().ok_or("the scene is empty")?;
    let inner = path.trim().trim_start_matches("./");
    if inner.is_empty() || inner == "." {
        return Ok(root);
    }
    tree.find(root, inner)
        .ok_or_else(|| format!("no node at `{path}` (paths are from the root)"))
}

/// The map what walks from `from` takes: that of the agent there, or the one
/// it is on.
fn map_for(tree: &NodeTree, from: &End) -> Result<NodeId, String> {
    let below = from.node.into_iter().flat_map(|n| tree.descendants(n));
    let mut agents = from.node.into_iter().chain(below);
    let agent = agents.find(|id| tree.get_as::<NavAgent2D>(*id).is_some());
    if let Some(agent) = agent
        && let Some(path) = tree.get_as::<NavAgent2D>(agent).map(|a| a.map.clone())
        && !path.is_empty()
    {
        return tree.nav_map_of(agent).ok_or_else(|| {
            let name = path_of(tree, agent);
            format!("`map` of {name} is `{path}`, and no NavMap2D is there")
        });
    }
    let radius = agent.and_then(|a| tree.get_as::<NavAgent2D>(a));
    let radius = radius.map_or(0.0, |a| a.radius);
    tree.nav_map_at(from.at, radius)
        .ok_or_else(|| "there is no NavMap2D: add one over the place to walk in".into())
}

fn path_of(tree: &NodeTree, id: NodeId) -> String {
    let up = std::iter::successors(Some(id), |id| tree.parent(*id));
    let mut names: Vec<&str> = up
        .filter(|id| tree.parent(*id).is_some())
        .filter_map(|id| tree.get(id).map(|n| n.name()))
        .collect();
    names.reverse();
    if names.is_empty() {
        ".".into()
    } else {
        names.join("/")
    }
}
