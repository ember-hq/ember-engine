//! Node methods added since v0.4 (round Q2): what every node has, and
//! what only some classes have (`timer:start()`, `camera:shake(3, 0.2)`).
//!
//! They are looked up **last**, after the script's own fields and
//! functions, so a v0.3 script with a field or a function of the same
//! name keeps working (ADR-089). The class ones are there only on a node
//! of that class: `h.start` is `nil` on a `Sprite`.

use crate::host::Shared;
use crate::node::{NodeHandle, located, node_arg};
use ember_core::Variant;
use ember_scene::{
    AnimatedSprite, AnimationPlayer, Area2D, AudioPlayer, Bone2D, Camera2D, CarvableSprite,
    ChunkedTileMap, Decals2D, FrameTarget, Grains2D, HingeJoint2D, Matter2D, MusicPlayer,
    NavAgent2D, NavMap2D, Node, NoiseLayer, PackedScene, Particles2D, PlayOptions, RigidBody2D,
    Scatter2D, Sky2D, StateMachine, SurfaceLayer2D, TileMap, Timer, Tween, WeldJoint2D,
    WorldSeedNode,
};
use glam::Vec2;
use mlua::{AnyUserData, IntoLua, Lua, Table, Value, Vector};
use std::rc::Rc;

/// The methods every node has.
const ANY: &[&str] = &[
    "node_name",
    "parent",
    "children",
    "global_position",
    "groups",
    "is_in_group",
    "add_to_group",
    "remove_from_group",
    "disconnect",
    "has_property",
    "reparent",
    "duplicate",
    "to_local",
    "to_global",
    "global_rotation",
];

/// The methods of a node that draws through a material (v0.4 L2):
/// `Sprite`, `AnimatedSprite`, `Shape2D`, `Label2D`, `Particles2D`,
/// `TileMap`, `ScreenEffect`.
const DRAWN: &[&str] = &["material_param", "set_material_param"];

/// The methods of one class.
/// The options of an `AnimationPlayer`'s `play`, and its `speed`.
fn play_options(opts: Option<&Table>) -> mlua::Result<(PlayOptions, Option<f32>)> {
    let mut play = PlayOptions::default();
    let Some(t) = opts else {
        return Ok((play, None));
    };
    play.layer = t.get::<Option<u32>>("layer")?.unwrap_or(0);
    play.blend = t.get::<Option<f32>>("blend")?.unwrap_or(0.0);
    play.from = t.get::<Option<f32>>("from")?;
    play.weight = t.get::<Option<f32>>("weight")?;
    Ok((play, t.get::<Option<f32>>("speed")?))
}

/// A layer's number, when one was given.
fn layer_of(value: Option<&mlua::Value>) -> Option<u32> {
    match value {
        Some(mlua::Value::Integer(n)) => u32::try_from(*n).ok(),
        Some(mlua::Value::Number(n)) => Some(n.max(0.0) as u32),
        _ => None,
    }
}

const BY_CLASS: &[(&str, &[&str])] = &[
    ("Timer", &["start", "stop", "time_left"]),
    ("Tween", &["play", "stop", "is_playing"]),
    (
        "AnimationPlayer",
        &[
            "play",
            "stop",
            "pause",
            "seek",
            "is_playing",
            "current",
            "time",
            "start_machine",
            "state",
            "set_param",
            "param",
            "trigger",
        ],
    ),
    (
        "StateMachine",
        &["go", "state", "time", "set_param", "param", "trigger"],
    ),
    (
        "AnimatedSprite",
        &[
            "play",
            "restart",
            "stop",
            "is_playing",
            "is_finished",
            "slice",
        ],
    ),
    ("Particles2D", &["restart", "burst"]),
    ("AudioPlayer", &["play", "stop"]),
    ("MusicPlayer", &["play", "stop", "is_playing"]),
    (
        "Camera2D",
        &[
            "shake",
            "zoom_to",
            "frame",
            "release",
            "shown_zoom",
            "shown_center",
        ],
    ),
    ("Decals2D", &["stamp", "clear"]),
    ("Bone2D", &["reset_pose"]),
    ("Sky2D", &["ambient"]),
    ("NoiseLayer", &["sample", "sample2", "noise"]),
    ("Scatter2D", &["points"]),
    ("WorldSeed", &["code", "set_text"]),
    ("TileMap", TILE_EDITS),
    ("ChunkedTileMap", CHUNKED),
    ("SurfaceLayer2D", SURFACE),
    ("Matter2D", MATTER),
    ("Grains2D", GRAINS),
    ("NavMap2D", NAV),
    ("NavAgent2D", AGENT),
    ("Area2D", &["overlapping_areas"]),
    (
        "RigidBody2D",
        &[
            "apply_impulse",
            "apply_force",
            "apply_torque",
            "apply_torque_impulse",
            "is_sleeping",
            "set_pieces",
        ],
    ),
    ("HingeJoint2D", &["force", "torque", "angle", "is_broken"]),
    ("WeldJoint2D", &["force", "torque", "is_broken"]),
    (
        "CarvableSprite",
        &[
            "carve_circle",
            "carve_polygon",
            "carve_line",
            "carve_wedge",
            "bite",
            "pixel_solid",
            "count_solid",
            "area",
            "to_pixel",
        ],
    ),
];

/// What both tile maps take (v0.5 T1, ADR-120).
const TILE_EDITS: &[&str] = &[
    "set_cell",
    "get_cell",
    "erase_cell",
    "fill_rect",
    "cells_in_rect",
    "world_to_cell",
    "cell_to_world",
    "cell_center",
];

/// A `ChunkedTileMap`'s: the tile edits, and its chunks.
const CHUNKED: &[&str] = &[
    "set_cell",
    "get_cell",
    "erase_cell",
    "fill_rect",
    "cells_in_rect",
    "world_to_cell",
    "cell_to_world",
    "cell_center",
    "chunk_of",
    "chunk_rect",
    "is_chunk_loaded",
    "loaded_chunks",
    "edited_chunks",
    "origin_cell",
];

/// A `SurfaceLayer2D`'s (v0.5 W2, ADR-127): its depths, by world x.
const SURFACE: &[&str] = &[
    "dig",
    "add",
    "press",
    "set_depth",
    "fall",
    "depth_at",
    "packed_at",
    "surface_y",
    "ground_y",
    "column_at",
    "column_x",
];

/// A `Matter2D`'s (ADR-153): what a game does to live pixels.
const MATTER: &[&str] = &[
    "put",
    "pour",
    "dig_circle",
    "press_snow",
    "layer_soil",
    "matter_at",
    "top_y",
    "count_matter",
    "lay",
    "room_under",
    "spark",
    "blow",
];

/// A `Grains2D`'s (ADR-154): what a game does to loose grains.
const GRAINS: &[&str] = &[
    "fill_grains",
    "pour_grains",
    "push_grains",
    "blast_grains",
    "remove_grains",
    "count_grains",
];

/// A `NavMap2D`'s (ADR-165): where one can walk, and the way there.
const NAV: &[&str] = &[
    "refresh",
    "set_cost",
    "path",
    "path_near",
    "can_walk",
    "nearest",
];

/// A `NavAgent2D`'s (ADR-165): where it is sent, and how it gets on.
const AGENT: &[&str] = &[
    "go_to",
    "follow",
    "stop",
    "is_walking",
    "is_blocked",
    "way",
    "problem",
];

/// `node`'s class among [`BY_CLASS`].
fn class_of(node: &dyn Node) -> Option<&'static str> {
    let n = node.as_any();
    Some(match () {
        _ if n.is::<Timer>() => "Timer",
        _ if n.is::<Tween>() => "Tween",
        _ if n.is::<AnimationPlayer>() => "AnimationPlayer",
        _ if n.is::<StateMachine>() => "StateMachine",
        _ if n.is::<Bone2D>() => "Bone2D",
        _ if n.is::<AnimatedSprite>() => "AnimatedSprite",
        _ if n.is::<Particles2D>() => "Particles2D",
        _ if n.is::<AudioPlayer>() => "AudioPlayer",
        _ if n.is::<MusicPlayer>() => "MusicPlayer",
        _ if n.is::<Camera2D>() => "Camera2D",
        _ if n.is::<NoiseLayer>() => "NoiseLayer",
        _ if n.is::<Scatter2D>() => "Scatter2D",
        _ if n.is::<WorldSeedNode>() => "WorldSeed",
        _ if n.is::<TileMap>() => "TileMap",
        _ if n.is::<ChunkedTileMap>() => "ChunkedTileMap",
        _ if n.is::<SurfaceLayer2D>() => "SurfaceLayer2D",
        _ if n.is::<Matter2D>() => "Matter2D",
        _ if n.is::<Grains2D>() => "Grains2D",
        _ if n.is::<NavMap2D>() => "NavMap2D",
        _ if n.is::<NavAgent2D>() => "NavAgent2D",
        _ if n.is::<Area2D>() => "Area2D",
        _ if n.is::<RigidBody2D>() => "RigidBody2D",
        _ if n.is::<HingeJoint2D>() => "HingeJoint2D",
        _ if n.is::<WeldJoint2D>() => "WeldJoint2D",
        _ if n.is::<CarvableSprite>() => "CarvableSprite",
        _ if n.is::<Decals2D>() => "Decals2D",
        _ if n.is::<Sky2D>() => "Sky2D",
        _ => return None,
    })
}

/// Whether `node` has the late method `name`.
pub(crate) fn has(node: &dyn Node, name: &str) -> bool {
    ANY.contains(&name)
        || (DRAWN.contains(&name) && node.material().is_some())
        || class_of(node).is_some_and(|class| {
            BY_CLASS
                .iter()
                .any(|(c, names)| *c == class && names.contains(&name))
        })
}

/// Every late method and the class it is on (`None`: every node), for
/// the API reference's check.
pub(crate) fn all() -> impl Iterator<Item = (Option<&'static str>, &'static str)> {
    let any = ANY.iter().chain(DRAWN).map(|n| (None, *n));
    let classes = BY_CLASS
        .iter()
        .flat_map(|(c, names)| names.iter().map(move |n| (Some(*c), *n)));
    any.chain(classes)
}

/// Run `f` on the node of `ud`, or say what `method` is for.
fn on<R>(
    lua: &Lua,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut dyn Node) -> Option<R>,
) -> mlua::Result<R> {
    let h = ud
        .borrow::<NodeHandle>()
        .map_err(|_| located(lua, format!("`{method}` takes a node (call it with `:`)")))?;
    h.with_node(f)?
        .ok_or_else(|| located(lua, format!("that node has no `{method}`")))
}

/// `node` as a `T`, to change it.
fn cast<T: 'static>(node: &mut dyn Node) -> Option<&mut T> {
    node.as_any_mut().downcast_mut::<T>()
}

/// One shared table, name → function.
pub(crate) fn table(shared: &Rc<Shared>) -> mlua::Result<Table> {
    let lua = &shared.lua;
    let t = lua.create_table()?;

    t.raw_set(
        "start",
        lua.create_function(|lua, (ud, seconds): (AnyUserData, Option<f32>)| {
            on(lua, &ud, "start", |n| {
                let timer = cast::<Timer>(n)?;
                if let Some(seconds) = seconds {
                    timer.wait_time = seconds;
                }
                timer.start();
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "time_left",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "time_left", |n| {
                cast::<Timer>(n).map(|t| t.time_left())
            })
        })?,
    )?;
    t.raw_set(
        "play",
        lua.create_function(
            |lua, (ud, clip, opts): (AnyUserData, Option<String>, Option<Table>)| {
                let (play, speed) = play_options(opts.as_ref())?;
                let known = on(lua, &ud, "play", |n| {
                    if let Some(s) = cast::<AnimatedSprite>(n) {
                        let clip = clip.clone().unwrap_or_else(|| s.clip().to_string());
                        if clip.is_empty() {
                            s.restart();
                            return Some(true);
                        }
                        return Some(s.play(&clip));
                    }
                    if let Some(x) = cast::<AnimationPlayer>(n) {
                        let name = clip.clone().unwrap_or_default();
                        let name = if name.is_empty() {
                            x.current_on(play.layer).to_string()
                        } else {
                            name
                        };
                        if name.is_empty() || !x.play_with(&name, play) {
                            return Some(false);
                        }
                        if let Some(speed) = speed {
                            x.speed = speed;
                        }
                    } else if let Some(x) = cast::<Tween>(n) {
                        x.play();
                    } else if let Some(x) = cast::<AudioPlayer>(n) {
                        x.play();
                    } else {
                        cast::<MusicPlayer>(n)?.play();
                    }
                    Some(true)
                })?;
                if known {
                    Ok(())
                } else {
                    Err(located(
                        lua,
                        format!("`play`: no clip {:?}", clip.unwrap_or_default()),
                    ))
                }
            },
        )?,
    )?;
    t.raw_set(
        "stop",
        lua.create_function(|lua, (ud, opts): (AnyUserData, Option<mlua::Value>)| {
            let stop = match &opts {
                Some(mlua::Value::Table(t)) => (
                    t.get::<Option<u32>>("layer")?,
                    t.get::<Option<f32>>("blend")?,
                ),
                _ => (None, None),
            };
            on(lua, &ud, "stop", |n| {
                if let Some(x) = cast::<Timer>(n) {
                    x.stop();
                } else if let Some(x) = cast::<Tween>(n) {
                    x.stop();
                } else if let Some(x) = cast::<AnimationPlayer>(n) {
                    match stop {
                        (None, None) => x.stop(),
                        (Some(layer), blend) => x.stop_layer(layer, blend.unwrap_or(0.0)),
                        // Every layer above the base, over `blend`.
                        (None, Some(blend)) => x.stop_all(blend),
                    }
                } else if let Some(x) = cast::<AnimatedSprite>(n) {
                    x.stop();
                } else if let Some(x) = cast::<AudioPlayer>(n) {
                    x.stop();
                } else if let Some(x) = cast::<NavAgent2D>(n) {
                    x.stop();
                } else {
                    cast::<MusicPlayer>(n)?.stop();
                }
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "restart",
        lua.create_function(|lua, (ud, keep): (AnyUserData, Option<bool>)| {
            on(lua, &ud, "restart", |n| {
                if let Some(x) = cast::<AnimatedSprite>(n) {
                    x.restart();
                } else if keep == Some(true) {
                    cast::<Particles2D>(n)?.restart_keeping();
                } else {
                    cast::<Particles2D>(n)?.restart();
                }
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "burst",
        lua.create_function(|lua, (ud, count, at): (AnyUserData, u32, Option<Vector>)| {
            on(lua, &ud, "burst", |n| {
                let at = at.map(|p| Vec2::new(p.x(), p.y()));
                cast::<Particles2D>(n)?.burst(count, at);
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "is_playing",
        lua.create_function(|lua, (ud, layer): (AnyUserData, Option<mlua::Value>)| {
            let layer = layer_of(layer.as_ref());
            on(lua, &ud, "is_playing", |n| {
                if let Some(x) = cast::<AnimationPlayer>(n) {
                    return Some(match layer {
                        Some(layer) => x.is_playing_on(layer),
                        None => x.is_playing(),
                    });
                }
                if let Some(x) = cast::<Tween>(n) {
                    return Some(x.is_running());
                }
                if let Some(x) = cast::<AnimatedSprite>(n) {
                    return Some(x.is_playing());
                }
                cast::<MusicPlayer>(n).map(|x| x.is_playing())
            })
        })?,
    )?;
    t.raw_set(
        "pause",
        lua.create_function(|lua, (ud, layer): (AnyUserData, Option<mlua::Value>)| {
            let layer = layer_of(layer.as_ref());
            on(lua, &ud, "pause", |n| {
                cast::<AnimationPlayer>(n).map(|x| match layer {
                    Some(layer) => x.pause_layer(layer),
                    None => x.pause(),
                })
            })
        })?,
    )?;
    t.raw_set(
        "seek",
        lua.create_function(
            |lua, (ud, seconds, layer): (AnyUserData, f32, Option<u32>)| {
                on(lua, &ud, "seek", |n| {
                    cast::<AnimationPlayer>(n).map(|x| x.seek_layer(layer.unwrap_or(0), seconds))
                })
            },
        )?,
    )?;
    t.raw_set(
        "current",
        lua.create_function(|lua, (ud, layer): (AnyUserData, Option<mlua::Value>)| {
            let layer = layer_of(layer.as_ref());
            on(lua, &ud, "current", |n| {
                cast::<AnimationPlayer>(n).map(|x| x.current_on(layer.unwrap_or(0)).to_string())
            })
        })?,
    )?;
    t.raw_set(
        "time",
        lua.create_function(|lua, (ud, layer): (AnyUserData, Option<mlua::Value>)| {
            let layer = layer_of(layer.as_ref());
            on(lua, &ud, "time", |n| {
                if let Some(x) = cast::<StateMachine>(n) {
                    return Some(x.time());
                }
                cast::<AnimationPlayer>(n).map(|x| x.time_on(layer.unwrap_or(0)))
            })
        })?,
    )?;
    t.raw_set(
        "start_machine",
        lua.create_function(
            |lua, (ud, name, opts): (AnyUserData, String, Option<Table>)| {
                let (options, _) = play_options(opts.as_ref())?;
                let known = on(lua, &ud, "start_machine", |n| {
                    cast::<AnimationPlayer>(n).map(|x| x.start_machine(&name, options))
                })?;
                if known {
                    Ok(())
                } else {
                    Err(located(
                        lua,
                        format!("`start_machine`: no machine {name:?}"),
                    ))
                }
            },
        )?,
    )?;
    t.raw_set(
        "state",
        lua.create_function(|lua, (ud, layer): (AnyUserData, Option<mlua::Value>)| {
            let layer = layer_of(layer.as_ref());
            on(lua, &ud, "state", |n| {
                if let Some(x) = cast::<StateMachine>(n) {
                    return Some(x.state().to_string());
                }
                cast::<AnimationPlayer>(n).map(|x| x.state_on(layer.unwrap_or(0)).to_string())
            })
        })?,
    )?;
    t.raw_set(
        "set_param",
        lua.create_function(
            |lua, (ud, name, value): (AnyUserData, String, mlua::Value)| {
                let value = crate::bridge::from_lua(&value).map_err(|m| located(lua, m))?;
                on(lua, &ud, "set_param", |n| {
                    if let Some(x) = cast::<StateMachine>(n) {
                        x.set_param(&name, value.clone());
                        return Some(());
                    }
                    cast::<AnimationPlayer>(n).map(|x| x.set_param(&name, value.clone()))
                })
            },
        )?,
    )?;
    t.raw_set(
        "param",
        lua.create_function(|lua, (ud, name): (AnyUserData, String)| {
            let value = on(lua, &ud, "param", |n| {
                if let Some(x) = cast::<StateMachine>(n) {
                    return Some(x.param(&name).cloned());
                }
                cast::<AnimationPlayer>(n).map(|x| x.param(&name).cloned())
            })?;
            crate::bridge::to_lua(lua, &value.unwrap_or(Variant::Nil))
        })?,
    )?;
    t.raw_set(
        "trigger",
        lua.create_function(|lua, (ud, name): (AnyUserData, String)| {
            on(lua, &ud, "trigger", |n| {
                if let Some(x) = cast::<StateMachine>(n) {
                    x.trigger(&name);
                    return Some(());
                }
                cast::<AnimationPlayer>(n).map(|x| x.trigger(&name))
            })
        })?,
    )?;
    t.raw_set(
        "go",
        lua.create_function(|lua, (ud, state): (AnyUserData, String)| {
            let known = on(lua, &ud, "go", |n| {
                cast::<StateMachine>(n).map(|x| x.go(&state))
            })?;
            if known {
                Ok(())
            } else {
                Err(located(lua, format!("`go`: no state {state:?}")))
            }
        })?,
    )?;
    t.raw_set(
        "reset_pose",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "reset_pose", |n| {
                cast::<Bone2D>(n).map(|x| x.reset_pose())
            })
        })?,
    )?;
    t.raw_set(
        "is_finished",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "is_finished", |n| {
                cast::<AnimatedSprite>(n).map(|x| x.is_finished())
            })
        })?,
    )?;
    t.raw_set(
        "slice",
        lua.create_function(|lua, (ud, name): (AnyUserData, String)| {
            // `Some(None)`: a sprite, with no slice of that name.
            let found = on(lua, &ud, "slice", |n| {
                let s = cast::<AnimatedSprite>(n)?;
                Some(
                    s.slice_rect(&name)
                        .map(|rect| (rect, s.slice_nine_patch(&name))),
                )
            })?;
            let Some((rect, nine)) = found else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table_with_capacity(0, 8)?;
            t.raw_set("x", rect.x)?;
            t.raw_set("y", rect.y)?;
            t.raw_set("w", rect.w)?;
            t.raw_set("h", rect.h)?;
            if let Some(nine) = nine {
                t.raw_set("left", nine.left)?;
                t.raw_set("top", nine.top)?;
                t.raw_set("right", nine.right)?;
                t.raw_set("bottom", nine.bottom)?;
            }
            Ok(Value::Table(t))
        })?,
    )?;
    // The areas in an `Area2D` (ADR-165), without those freed since.
    let s = shared.clone();
    t.raw_set(
        "overlapping_areas",
        lua.create_function(move |lua, ud: AnyUserData| {
            let mut ids = on(lua, &ud, "overlapping_areas", |n| {
                cast::<Area2D>(n).map(|a| a.overlapping_areas().to_vec())
            })?;
            s.with_ctx(|ctx, _| ids.retain(|id| ctx.tree().contains(*id)))?;
            crate::api::nodes(lua, &s, ids)
        })?,
    )?;

    // A `RigidBody2D`'s pushes (v0.5 P1), applied at the next step.
    type Push = fn(&mut RigidBody2D, Vec2, Option<Vec2>);
    let pushes: [(&str, Push); 2] = [
        ("apply_impulse", RigidBody2D::apply_impulse),
        ("apply_force", RigidBody2D::apply_force),
    ];
    for (name, push) in pushes {
        t.raw_set(
            name,
            lua.create_function(
                move |lua, (ud, by, at): (AnyUserData, Vector, Option<Vector>)| {
                    on(lua, &ud, name, |n| {
                        let body = cast::<RigidBody2D>(n)?;
                        let at = at.map(|v| Vec2::new(v.x(), v.y()));
                        push(body, Vec2::new(by.x(), by.y()), at);
                        Some(())
                    })
                },
            )?,
        )?;
    }
    type Turn = fn(&mut RigidBody2D, f32);
    let turns: [(&str, Turn); 2] = [
        ("apply_torque", RigidBody2D::apply_torque),
        ("apply_torque_impulse", RigidBody2D::apply_torque_impulse),
    ];
    for (name, turn) in turns {
        t.raw_set(
            name,
            lua.create_function(move |lua, (ud, amount): (AnyUserData, f32)| {
                on(lua, &ud, name, |n| {
                    turn(cast::<RigidBody2D>(n)?, amount);
                    Some(())
                })
            })?,
        )?;
    }
    t.raw_set(
        "is_sleeping",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "is_sleeping", |n| {
                cast::<RigidBody2D>(n).map(|b| b.is_sleeping())
            })
        })?,
    )?;
    // Pieces from code (wave 3): convex polygons, body-local pixels.
    t.raw_set(
        "set_pieces",
        lua.create_function(|lua, (ud, pieces): (AnyUserData, Vec<Vec<Vector>>)| {
            let pieces: Vec<Vec<Vec2>> = pieces
                .iter()
                .map(|p| p.iter().map(|v| Vec2::new(v.x(), v.y())).collect())
                .collect();
            on(lua, &ud, "set_pieces", |n| {
                cast::<RigidBody2D>(n)?.set_pieces(pieces);
                Some(())
            })
        })?,
    )?;
    // A joint's readings (v0.5 P1).
    type Reading = (fn(&HingeJoint2D) -> f32, Option<fn(&WeldJoint2D) -> f32>);
    let readings: [(&str, Reading); 3] = [
        ("force", (HingeJoint2D::force, Some(WeldJoint2D::force))),
        ("torque", (HingeJoint2D::torque, Some(WeldJoint2D::torque))),
        ("angle", (HingeJoint2D::angle, None)),
    ];
    for (name, (hinge, weld)) in readings {
        t.raw_set(
            name,
            lua.create_function(move |lua, ud: AnyUserData| {
                on(lua, &ud, name, |n| {
                    let any = n.as_any();
                    if let Some(j) = any.downcast_ref::<HingeJoint2D>() {
                        return Some(hinge(j));
                    }
                    Some(weld?(any.downcast_ref::<WeldJoint2D>()?))
                })
            })?,
        )?;
    }
    t.raw_set(
        "is_broken",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "is_broken", |n| {
                let any = n.as_any();
                any.downcast_ref::<HingeJoint2D>()
                    .map(HingeJoint2D::is_broken)
                    .or_else(|| {
                        any.downcast_ref::<WeldJoint2D>()
                            .map(WeldJoint2D::is_broken)
                    })
            })
        })?,
    )?;
    t.raw_set(
        "shake",
        lua.create_function(|lua, (ud, intensity, duration): (AnyUserData, f32, f32)| {
            on(lua, &ud, "shake", |n| {
                cast::<Camera2D>(n)?.shake(intensity, duration);
                Some(())
            })
        })?,
    )?;

    // --- Procedural generation (v0.5 G1, ADR-121) ---

    let s = shared.clone();
    let layer = move |lua: &Lua, ud: &AnyUserData, method: &str| {
        let node = on(lua, ud, method, |n| {
            cast::<NoiseLayer>(n).map(|l| l.clone())
        })?;
        let seed = s.with_ctx(|ctx, _| ember_scene::world_seed(ctx.tree()))?;
        Ok::<_, mlua::Error>(node.layer(seed))
    };
    let l = layer.clone();
    t.raw_set(
        "sample",
        lua.create_function(move |lua, (ud, x): (AnyUserData, f64)| {
            Ok(l(lua, &ud, "sample")?.sample1(x))
        })?,
    )?;
    let l = layer.clone();
    t.raw_set(
        "sample2",
        lua.create_function(move |lua, (ud, x, y): (AnyUserData, f64, f64)| {
            Ok(l(lua, &ud, "sample2")?.sample2(x, y))
        })?,
    )?;
    t.raw_set(
        "noise",
        lua.create_function(move |lua, ud: AnyUserData| {
            Ok(crate::procgen::NoiseUd(layer(lua, &ud, "noise")?))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "points",
        lua.create_function(
            move |lua, (ud, x0, x1, y0, y1): (AnyUserData, f64, f64, Option<f64>, Option<f64>)| {
                let id = id_of(lua, &ud, "points")?;
                let node = on(lua, &ud, "points", |n| {
                    cast::<Scatter2D>(n).map(|s| s.clone())
                })?;
                let setup = s
                    .with_ctx(|ctx, _| node.setup(ctx.tree(), id))?
                    .ok_or_else(|| located(lua, "`points`: that node is not a Scatter2D".into()))?;
                let pts = setup.points((x0, y0.unwrap_or(0.0)), (x1, y1.unwrap_or(0.0)));
                let names: Vec<&str> = setup
                    .scatter
                    .kinds
                    .iter()
                    .map(|k| k.name.as_str())
                    .collect();
                crate::procgen::points_table(lua, &pts, &names)
            },
        )?,
    )?;
    t.raw_set(
        "code",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "code", |n| {
                cast::<WorldSeedNode>(n).map(|w| w.world_seed().code())
            })
        })?,
    )?;
    t.raw_set(
        "set_text",
        lua.create_function(|lua, (ud, text): (AnyUserData, String)| {
            on(lua, &ud, "set_text", |n| {
                let w = cast::<WorldSeedNode>(n)?;
                w.seed = ember_core::procgen::WorldSeed::from_text(&text).value();
                Some(w.seed)
            })
        })?,
    )?;
    tiles(lua, &t)?;
    surface(lua, &t)?;
    matter(shared, &t)?;
    firewood(shared, &t)?;
    grains(shared, &t)?;
    nav(shared, &t)?;
    agent(shared, &t)?;

    // --- CarvableSprite (v0.5 C1): world positions in, a frame's catch-up out ---

    let s = shared.clone();
    t.raw_set(
        "carve_circle",
        lua.create_function(move |lua, (ud, c, r): (AnyUserData, Vector, f32)| {
            carve(lua, &s, &ud, "carve_circle", |n, w| {
                n.carve_circle(w.point(c), r)
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "carve_polygon",
        lua.create_function(move |lua, (ud, pts): (AnyUserData, Vec<Vector>)| {
            carve(lua, &s, &ud, "carve_polygon", |n, w| {
                let pts: Vec<Vec2> = pts.iter().map(|p| w.point(*p)).collect();
                n.carve_polygon(&pts)
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "carve_line",
        lua.create_function(
            move |lua, (ud, a, b, width): (AnyUserData, Vector, Vector, f32)| {
                carve(lua, &s, &ud, "carve_line", |n, w| {
                    n.carve_line(w.point(a), w.point(b), width)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "carve_wedge",
        lua.create_function(
            move |lua, (ud, apex, da, db): (AnyUserData, Vector, Vector, Vector)| {
                carve(lua, &s, &ud, "carve_wedge", |n, w| {
                    n.carve_wedge(w.point(apex), w.dir(da), w.dir(db))
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "bite",
        lua.create_function(
            move |lua, (ud, p, d, depth, width): (AnyUserData, Vector, Vector, f32, f32)| {
                carve(lua, &s, &ud, "bite", |n, w| {
                    n.bite(w.point(p), w.dir(d), depth, width)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pixel_solid",
        lua.create_function(move |lua, (ud, x, y): (AnyUserData, f32, f32)| {
            pixels_now(lua, &s, &ud, "pixel_solid")?;
            on(lua, &ud, "pixel_solid", |n| {
                cast::<CarvableSprite>(n).map(|c| c.pixel_solid(x.floor() as i32, y.floor() as i32))
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "count_solid",
        lua.create_function(
            move |lua, (ud, x, y, w, h): (AnyUserData, f32, f32, f32, f32)| {
                pixels_now(lua, &s, &ud, "count_solid")?;
                on(lua, &ud, "count_solid", |n| {
                    let c = cast::<CarvableSprite>(n)?;
                    let at = |v: f32| v.max(0.0) as u32;
                    Some(c.count_solid(at(x), at(y), at(w), at(h)))
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "to_pixel",
        lua.create_function(move |lua, (ud, at): (AnyUserData, Vector)| {
            let mut p = Vec2::ZERO;
            carve(lua, &s, &ud, "to_pixel", |n, w| {
                p = n.to_pixel(w.point(at));
                0
            })?;
            Ok(Vector::new(p.x, p.y, 0.0))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "area",
        lua.create_function(move |lua, ud: AnyUserData| {
            pixels_now(lua, &s, &ud, "area")?;
            on(lua, &ud, "area", |n| {
                cast::<CarvableSprite>(n).map(|c| c.area())
            })
        })?,
    )?;
    // --- The winter world (v0.5 W1, ADR-125) ---

    t.raw_set(
        "zoom_to",
        lua.create_function(
            |lua, (ud, factor, seconds, ease): (AnyUserData, f32, Option<f32>, Option<String>)| {
                let ease = match ease {
                    None => ember_scene::tween::Ease::QuadInOut,
                    Some(name) => {
                        let v = ember_core::Variant::String(name.clone());
                        <ember_scene::tween::Ease as ember_core::VariantValue>::from_variant(&v)
                            .ok_or_else(|| {
                                located(lua, format!("`zoom_to`: no ease called {name:?}"))
                            })?
                    }
                };
                on(lua, &ud, "zoom_to", |n| {
                    cast::<Camera2D>(n)?.zoom_to(factor, seconds.unwrap_or(0.5), ease);
                    Some(())
                })
            },
        )?,
    )?;
    t.raw_set(
        "frame",
        lua.create_function(
            |lua, (ud, list, margin, seconds): (AnyUserData, Table, Option<f32>, Option<f32>)| {
                let mut targets = Vec::new();
                for v in list.sequence_values::<Value>() {
                    match v? {
                        Value::Vector(p) => {
                            targets.push(FrameTarget::Point(glam::Vec2::new(p.x(), p.y())))
                        }
                        Value::UserData(h) => match h.borrow::<NodeHandle>() {
                            Ok(h) => targets.push(FrameTarget::Node(h.id)),
                            Err(_) => {
                                return Err(located(
                                    lua,
                                    "`frame`: a target is a vec2 or a node".into(),
                                ));
                            }
                        },
                        _ => {
                            return Err(located(
                                lua,
                                "`frame`: a target is a vec2 or a node".into(),
                            ));
                        }
                    }
                }
                on(lua, &ud, "frame", |n| {
                    cast::<Camera2D>(n)?.frame(
                        targets,
                        margin.unwrap_or(16.0),
                        seconds.unwrap_or(0.5),
                    );
                    Some(())
                })
            },
        )?,
    )?;
    t.raw_set(
        "release",
        lua.create_function(|lua, (ud, seconds): (AnyUserData, Option<f32>)| {
            on(lua, &ud, "release", |n| {
                cast::<Camera2D>(n)?.release(seconds.unwrap_or(0.5));
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "shown_zoom",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "shown_zoom", |n| {
                cast::<Camera2D>(n).map(|c| c.shown_zoom())
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "shown_center",
        lua.create_function(move |lua, ud: AnyUserData| {
            let r = s.with_ctx(|ctx, _| ctx.viewport())?;
            on(lua, &ud, "shown_center", |n| {
                let camera = cast::<Camera2D>(n)?;
                Some(
                    camera
                        .shown_center(Vec2::new(r.w, r.h))
                        .map(|c| Vector::new(c.x, c.y, 0.0)),
                )
            })
        })?,
    )?;
    t.raw_set(
        "stamp",
        lua.create_function(
            |lua,
             (ud, texture, pos, rotation, scale): (
                AnyUserData,
                Option<String>,
                Vector,
                Option<f32>,
                Value,
            )| {
                let scale = match scale {
                    Value::Nil => Vec2::ONE,
                    Value::Vector(v) => Vec2::new(v.x(), v.y()),
                    Value::Number(k) => Vec2::splat(k as f32),
                    Value::Integer(k) => Vec2::splat(k as f32),
                    _ => {
                        return Err(located(
                            lua,
                            "`stamp`: the scale is a number or a vec2".into(),
                        ));
                    }
                };
                let done = on(lua, &ud, "stamp", |n| {
                    Some(cast::<Decals2D>(n)?.stamp_scaled(
                        texture.as_deref().unwrap_or(""),
                        glam::Vec2::new(pos.x(), pos.y()),
                        rotation.unwrap_or(0.0),
                        scale,
                    ))
                })?;
                if done {
                    Ok(())
                } else {
                    Err(located(
                        lua,
                        format!(
                            "`stamp`: a decal layer stamps with {} pictures at most",
                            ember_scene::MAX_DECAL_PICTURES
                        ),
                    ))
                }
            },
        )?,
    )?;
    t.raw_set(
        "clear",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "clear", |n| {
                cast::<Decals2D>(n)?.clear();
                Some(())
            })
        })?,
    )?;
    t.raw_set(
        "ambient",
        lua.create_function(|lua, ud: AnyUserData| {
            let c = on(lua, &ud, "ambient", |n| {
                cast::<Sky2D>(n).map(|s| s.ambient())
            })?;
            crate::bridge::to_lua(lua, &ember_core::Variant::Color(c))
        })?,
    )?;

    // --- Every drawable node: its material (v0.4 L2) ---

    t.raw_set(
        "material_param",
        lua.create_function(|lua, (ud, name): (AnyUserData, String)| {
            let got = on(lua, &ud, "material_param", |n| {
                n.material()?;
                Some(ember_scene::material::material_param(n, &name))
            })?;
            match got {
                Ok(v) => crate::bridge::to_lua(lua, &v),
                Err(e) => Err(located(lua, format!("`material_param`: {e}"))),
            }
        })?,
    )?;
    t.raw_set(
        "set_material_param",
        lua.create_function(|lua, (ud, name, value): (AnyUserData, String, Value)| {
            let value = crate::bridge::from_lua(&value)
                .map_err(|e| located(lua, format!("`set_material_param`: {e}")))?;
            let done = on(lua, &ud, "set_material_param", |n| {
                n.material()?;
                Some(ember_scene::material::set_material_param(n, &name, &value))
            })?;
            done.map_err(|e| located(lua, format!("`set_material_param`: {e}")))
        })?,
    )?;

    // --- Every node ---

    t.raw_set(
        "node_name",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "node_name", |n| Some(n.name().to_string()))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "parent",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "parent")?;
            match s.with_ctx(|ctx, _| ctx.tree().parent(id))? {
                Some(p) => NodeHandle::new(&s, p).into_lua(lua),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "children",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "children")?;
            let ids = s.with_ctx(|ctx, _| ctx.tree().children(id).to_vec())?;
            let list = lua.create_table_with_capacity(ids.len(), 0)?;
            for id in ids {
                list.raw_push(NodeHandle::new(&s, id))?;
            }
            Ok(list)
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "global_position",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "global_position")?;
            let p = s.with_ctx(|ctx, frame| {
                // SAFETY: the running frame's node, lent by `LuaHost::run`
                // for as long as the frame is set; only read, here.
                let place = unsafe { &*frame.node }.transform().copied();
                ctx.tree().note_place(frame.id, place);
                ctx.tree().global_position(id)
            })?;
            Ok(Vector::new(p.x, p.y, 0.0))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "groups",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "groups")?;
            s.with_ctx(|ctx, _| ctx.tree().groups_of(id).to_vec())
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "is_in_group",
        lua.create_function(move |lua, (ud, group): (AnyUserData, String)| {
            let id = id_of(lua, &ud, "is_in_group")?;
            s.with_ctx(|ctx, _| ctx.tree().groups_of(id).contains(&group))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "add_to_group",
        lua.create_function(move |lua, (ud, group): (AnyUserData, String)| {
            let id = id_of(lua, &ud, "add_to_group")?;
            s.with_ctx(|ctx, _| ctx.tree().add_to_group(id, &group))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "remove_from_group",
        lua.create_function(move |lua, (ud, group): (AnyUserData, String)| {
            let id = id_of(lua, &ud, "remove_from_group")?;
            s.with_ctx(|ctx, _| ctx.tree().remove_from_group(id, &group))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "to_global",
        lua.create_function(move |lua, (ud, p): (AnyUserData, Vector)| {
            let id = id_of(lua, &ud, "to_global")?;
            let at = place_of(&s, id)?.transform_point2(Vec2::new(p.x(), p.y()));
            Ok(Vector::new(at.x, at.y, 0.0))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "to_local",
        lua.create_function(move |lua, (ud, p): (AnyUserData, Vector)| {
            let id = id_of(lua, &ud, "to_local")?;
            let at = place_of(&s, id)?
                .inverse()
                .transform_point2(Vec2::new(p.x(), p.y()));
            Ok(Vector::new(at.x, at.y, 0.0))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "global_rotation",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "global_rotation")?;
            let x = place_of(&s, id)?.matrix2.x_axis;
            Ok(x.y.atan2(x.x))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "reparent",
        lua.create_function(move |lua, (ud, parent): (AnyUserData, AnyUserData)| {
            let h = ud
                .borrow::<NodeHandle>()
                .map_err(|_| located(lua, "`reparent` takes a node (call it with `:`)".into()))?;
            let id = h.id;
            let parent = id_of(lua, &parent, "reparent")?;
            let was = place_of(&s, id)?;
            let done = s.with_ctx(|ctx, _| {
                let tree = ctx.tree();
                if tree.parent(id).is_some() {
                    tree.reparent(id, parent)
                } else {
                    tree.attach(id, parent)
                }
            })?;
            done.map_err(|e| located(lua, format!("`reparent`: {e}")))?;
            // Where it was, told from its new parent.
            let local = s
                .with_ctx(|ctx, _| ctx.tree().global_transform(parent))?
                .inverse()
                * was;
            let (scale, angle, at) = local.to_scale_angle_translation();
            h.with_node(|node| {
                if node.transform().is_some() {
                    node.set_property("position", &Variant::Vec2(at));
                    node.set_property("rotation", &Variant::Float(f64::from(angle)));
                    node.set_property("scale", &Variant::Vec2(scale));
                }
            })?;
            s.with_ctx(|ctx, _| ctx.tree().touch(id))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "duplicate",
        lua.create_function(move |lua, ud: AnyUserData| {
            let id = id_of(lua, &ud, "duplicate")?;
            let classes = s.classes.borrow().clone().ok_or_else(|| {
                located(
                    lua,
                    "`duplicate`: this game has no classes to build with".into(),
                )
            })?;
            let made = s.with_ctx(|ctx, _| {
                let tree = ctx.tree();
                let packed = PackedScene::from_tree(tree, id, &classes, "uid://duplicate")?;
                packed.instantiate(&classes, tree)
            })?;
            match made {
                Ok(copy) => Ok(Value::UserData(
                    lua.create_userdata(NodeHandle::new(&s, copy))?,
                )),
                Err(e) => Err(located(
                    lua,
                    format!(
                        "`duplicate`: {e} (a node cannot copy itself, or what holds it, \
                         from its own callback)"
                    ),
                )),
            }
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "disconnect",
        lua.create_function(
            move |lua, (ud, source, signal, method): (AnyUserData, Value, String, String)| {
                let id = id_of(lua, &ud, "disconnect")?;
                let source = node_arg(&s, lua, id, &source)?;
                s.with_ctx(|ctx, _| {
                    ctx.tree()
                        .disconnect_script(id, Some(source), &signal, &method)
                })
            },
        )?,
    )?;
    t.raw_set(
        "has_property",
        lua.create_function(|lua, (ud, name): (AnyUserData, String)| {
            let h = ud.borrow::<NodeHandle>().map_err(|_| {
                located(lua, "`has_property` takes a node (call it with `:`)".into())
            })?;
            if h.with_node(|node| node.get_property(&name).is_some())? {
                return Ok(true);
            }
            Ok(h.script()?
                .is_some_and(|own| own.loaded.exports.contains_key(&name)))
        })?,
    )?;
    Ok(t)
}

/// World space to a node's own space.
struct ToLocal(glam::Affine2);

impl ToLocal {
    fn point(&self, v: Vector) -> Vec2 {
        self.0.transform_point2(Vec2::new(v.x(), v.y()))
    }
    fn dir(&self, v: Vector) -> Vec2 {
        self.0.transform_vector2(Vec2::new(v.x(), v.y()))
    }
}

/// Cut the `CarvableSprite` of `ud` with `f`, given the map from world
/// space to its own; it catches up (texture, shapes, split, signals)
/// before the frame is drawn. The pixels cut.
/// Load a carvable sprite's pictures now if its paths changed (a node
/// made or given a texture this frame): its pixels are there for the
/// call that follows, not a frame later (v0.5 P1).
fn pixels_now(lua: &Lua, shared: &Rc<Shared>, ud: &AnyUserData, method: &str) -> mlua::Result<()> {
    let wanted = on(lua, ud, method, |n| {
        cast::<CarvableSprite>(n).map(|c| {
            (
                c.paths_to_load(),
                ember_scene::NodeName::name(c).to_string(),
            )
        })
    })?;
    let (paths, name) = wanted;
    let Some(paths) = paths else {
        core_now(lua, shared, ud, method, &name)?;
        return inner_now(lua, shared, ud, method, &name);
    };
    let images = shared.with_ctx(|ctx, _| {
        ctx.assets()
            .map(|a| ember_scene::read_images(a, &name, &paths))
    })?;
    if let Some(images) = images {
        on(lua, ud, method, |n| {
            cast::<CarvableSprite>(n).map(|c| c.load_images(paths, images))
        })?;
    }
    core_now(lua, shared, ud, method, &name)?;
    inner_now(lua, shared, ud, method, &name)
}

/// The same for its `core_mask`, so it collides as it should at once.
fn core_now(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    name: &str,
) -> mlua::Result<()> {
    let wanted = on(lua, ud, method, |n| {
        cast::<CarvableSprite>(n).map(|c| c.core_to_load())
    })?;
    let Some(path) = wanted else {
        return Ok(());
    };
    let paths = (path.clone(), String::new(), String::new());
    let images = shared.with_ctx(|ctx, _| {
        ctx.assets()
            .map(|a| ember_scene::read_images(a, name, &paths))
    })?;
    if let Some((core, _, _)) = images {
        on(lua, ud, method, |n| {
            cast::<CarvableSprite>(n).map(|c| c.set_core_image(path, core))
        })?;
    }
    Ok(())
}

/// The same for its `inner_texture`, so a cut made this frame shows it.
fn inner_now(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    name: &str,
) -> mlua::Result<()> {
    let wanted = on(lua, ud, method, |n| {
        cast::<CarvableSprite>(n).map(|c| c.inner_to_load())
    })?;
    let Some(path) = wanted else {
        return Ok(());
    };
    let paths = (path.clone(), String::new(), String::new());
    let images = shared.with_ctx(|ctx, _| {
        ctx.assets()
            .map(|a| ember_scene::read_images(a, name, &paths))
    })?;
    if let Some((inner, _, _)) = images {
        on(lua, ud, method, |n| {
            cast::<CarvableSprite>(n).map(|c| c.set_inner_image(path, inner))
        })?;
    }
    Ok(())
}

fn carve(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut CarvableSprite, &ToLocal) -> u32,
) -> mlua::Result<u32> {
    pixels_now(lua, shared, ud, method)?;
    let id = id_of(lua, ud, method)?;
    let to_local = shared.with_ctx(|ctx, frame| {
        // SAFETY: the running frame's node, lent by `LuaHost::run` for as
        // long as the frame is set; only read, here.
        let place = unsafe { &*frame.node }.transform().copied();
        ctx.tree().note_place(frame.id, place);
        ctx.tree().global_transform(id).inverse()
    })?;
    let w = ToLocal(to_local);
    let n = on(lua, ud, method, |n| {
        cast::<CarvableSprite>(n).map(|c| f(c, &w))
    })?;
    shared.with_ctx(|ctx, _| ctx.tree().touch(id))?;
    Ok(n)
}

/// Where node `id` is in the world, the running node's latest move too.
fn place_of(shared: &Shared, id: ember_scene::NodeId) -> mlua::Result<glam::Affine2> {
    shared.with_ctx(|ctx, frame| {
        // SAFETY: the running frame's node, lent by `LuaHost::run` for as
        // long as the frame is set; only read, here.
        let place = unsafe { &*frame.node }.transform().copied();
        ctx.tree().note_place(frame.id, place);
        ctx.tree().global_transform(id)
    })
}

fn id_of(lua: &Lua, ud: &AnyUserData, method: &str) -> mlua::Result<ember_scene::NodeId> {
    ud.borrow::<NodeHandle>()
        .map(|h| h.id)
        .map_err(|_| located(lua, format!("`{method}` takes a node (call it with `:`)")))
}

// --- Tile maps (v0.5 T1, ADR-120) ---

/// A tile map, either kind.
enum Map<'a> {
    Grid(&'a mut TileMap),
    Endless(&'a mut ChunkedTileMap),
}

fn map_of(node: &mut dyn Node) -> Option<Map<'_>> {
    if node.as_any().is::<TileMap>() {
        return cast::<TileMap>(node).map(Map::Grid);
    }
    cast::<ChunkedTileMap>(node).map(Map::Endless)
}

impl Map<'_> {
    fn set(&self) -> Option<&ember_scene::TileSet> {
        match self {
            Map::Grid(m) => m.tile_set(),
            Map::Endless(m) => m.tile_set(),
        }
    }

    fn get(&self, x: i64, y: i64) -> Option<char> {
        match self {
            Map::Grid(m) => m.get_cell(x, y),
            Map::Endless(m) => m.get_cell(x, y),
        }
    }
}

/// A tile argument: a symbol (`"#"`), a tile's name (`"stone"`), or
/// `nil` / `""` for none.
fn tile_arg(lua: &Lua, map: &Map, method: &str, tile: &Option<String>) -> mlua::Result<char> {
    let name = tile.as_deref().unwrap_or("");
    ember_scene::tile_symbol(map.set(), name).ok_or_else(|| {
        located(
            lua,
            format!("`{method}`: no tile {name:?} in the map's tile set"),
        )
    })
}

/// A cell coordinate from Lua: a whole number.
fn cell(lua: &Lua, method: &str, v: f64) -> mlua::Result<i64> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15 {
        Ok(v as i64)
    } else {
        Err(located(
            lua,
            format!("`{method}`: {v} is not a whole cell number"),
        ))
    }
}

/// Run `f` on the tile map of `ud`.
fn on_map<R>(
    lua: &Lua,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(Map<'_>) -> mlua::Result<R>,
) -> mlua::Result<R> {
    let h = ud
        .borrow::<NodeHandle>()
        .map_err(|_| located(lua, format!("`{method}` takes a node (call it with `:`)")))?;
    let mut f = Some(f);
    let got = h.with_node(|n| map_of(n).map(|m| (f.take().expect("once"))(m)))?;
    got.unwrap_or_else(|| Err(located(lua, format!("that node has no `{method}`"))))
}

fn chunked<R>(
    lua: &Lua,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut ChunkedTileMap) -> R,
) -> mlua::Result<R> {
    on(lua, ud, method, |n| cast::<ChunkedTileMap>(n).map(f))
}

fn tiles(lua: &Lua, t: &Table) -> mlua::Result<()> {
    t.raw_set(
        "set_cell",
        lua.create_function(
            |lua, (ud, x, y, tile): (AnyUserData, f64, f64, Option<String>)| {
                let (x, y) = (cell(lua, "set_cell", x)?, cell(lua, "set_cell", y)?);
                on_map(lua, &ud, "set_cell", |map| {
                    let s = tile_arg(lua, &map, "set_cell", &tile)?;
                    Ok(!match map {
                        Map::Grid(m) => m.place(x, y, Some(s)),
                        Map::Endless(m) => m.place(x, y, Some(s)),
                    }
                    .is_empty())
                })
            },
        )?,
    )?;
    t.raw_set(
        "erase_cell",
        lua.create_function(|lua, (ud, x, y): (AnyUserData, f64, f64)| {
            let (x, y) = (cell(lua, "erase_cell", x)?, cell(lua, "erase_cell", y)?);
            on_map(lua, &ud, "erase_cell", |map| {
                Ok(!match map {
                    Map::Grid(m) => m.erase_cell(x, y),
                    Map::Endless(m) => m.erase_cell(x, y),
                }
                .is_empty())
            })
        })?,
    )?;
    t.raw_set(
        "get_cell",
        lua.create_function(|lua, (ud, x, y): (AnyUserData, f64, f64)| {
            let (x, y) = (cell(lua, "get_cell", x)?, cell(lua, "get_cell", y)?);
            on_map(lua, &ud, "get_cell", |map| {
                Ok(map.get(x, y).map(|c| c.to_string()))
            })
        })?,
    )?;
    t.raw_set(
        "fill_rect",
        lua.create_function(
            |lua, (ud, x, y, w, h, tile): (AnyUserData, f64, f64, f64, f64, Option<String>)| {
                let m = "fill_rect";
                let (x, y) = (cell(lua, m, x)?, cell(lua, m, y)?);
                let (w, h) = (cell(lua, m, w)?, cell(lua, m, h)?);
                on_map(lua, &ud, m, |map| {
                    let s = tile_arg(lua, &map, m, &tile)?;
                    Ok(match map {
                        Map::Grid(g) => g.fill_rect(x, y, w, h, Some(s)),
                        Map::Endless(e) => e.fill_rect(x, y, w, h, Some(s)),
                    })
                })
            },
        )?,
    )?;
    t.raw_set(
        "cells_in_rect",
        lua.create_function(|lua, (ud, x, y, w, h): (AnyUserData, f64, f64, f64, f64)| {
            let m = "cells_in_rect";
            let (x, y) = (cell(lua, m, x)?, cell(lua, m, y)?);
            let (w, h) = (cell(lua, m, w)?, cell(lua, m, h)?);
            let cells = on_map(lua, &ud, m, |map| {
                Ok(match map {
                    Map::Grid(g) => g.cells_in_rect(x, y, w, h),
                    Map::Endless(e) => e.cells_in_rect(x, y, w, h),
                })
            })?;
            let list = lua.create_table_with_capacity(cells.len(), 0)?;
            for (cx, cy, s) in cells {
                let c = lua.create_table_with_capacity(0, 3)?;
                c.raw_set("x", cx)?;
                c.raw_set("y", cy)?;
                c.raw_set("tile", s.to_string())?;
                list.raw_push(c)?;
            }
            Ok(list)
        })?,
    )?;
    t.raw_set(
        "world_to_cell",
        lua.create_function(|lua, (ud, at): (AnyUserData, Vector)| {
            let p = glam::Vec2::new(at.x(), at.y());
            let got = on_map(lua, &ud, "world_to_cell", |map| {
                Ok(match map {
                    Map::Grid(g) => g.world_to_cell(p).map(|(x, y)| (x as i64, y as i64)),
                    Map::Endless(e) => e.world_to_cell(p),
                })
            })?;
            Ok(match got {
                Some((x, y)) => (Some(x), Some(y)),
                None => (None, None),
            })
        })?,
    )?;
    for (name, center) in [("cell_to_world", false), ("cell_center", true)] {
        t.raw_set(
            name,
            lua.create_function(move |lua, (ud, x, y): (AnyUserData, f64, f64)| {
                let (x, y) = (cell(lua, name, x)?, cell(lua, name, y)?);
                let p = on_map(lua, &ud, name, |map| {
                    Ok(match map {
                        Map::Grid(g) => {
                            let local = (glam::Vec2::new(x as f32, y as f32)
                                + if center { 0.5 } else { 0.0 })
                                * g.cell_size;
                            g.transform.apply(local)
                        }
                        Map::Endless(e) if center => e.cell_center(x, y),
                        Map::Endless(e) => e.cell_to_world(x, y),
                    })
                })?;
                Ok(Vector::new(p.x, p.y, 0.0))
            })?,
        )?;
    }
    t.raw_set(
        "chunk_of",
        lua.create_function(|lua, (ud, x, y): (AnyUserData, f64, f64)| {
            let (x, y) = (cell(lua, "chunk_of", x)?, cell(lua, "chunk_of", y)?);
            chunked(lua, &ud, "chunk_of", |m| m.chunk_of(x, y))
        })?,
    )?;
    t.raw_set(
        "chunk_rect",
        lua.create_function(|lua, (ud, cx, cy): (AnyUserData, i32, i32)| {
            let r = chunked(lua, &ud, "chunk_rect", |m| m.chunk_rect((cx, cy)))?;
            Ok((r.x, r.y, r.w, r.h))
        })?,
    )?;
    t.raw_set(
        "is_chunk_loaded",
        lua.create_function(|lua, (ud, cx, cy): (AnyUserData, i32, i32)| {
            chunked(lua, &ud, "is_chunk_loaded", |m| m.is_chunk_loaded((cx, cy)))
        })?,
    )?;
    for (name, edited) in [("loaded_chunks", false), ("edited_chunks", true)] {
        t.raw_set(
            name,
            lua.create_function(move |lua, ud: AnyUserData| {
                let keys = chunked(lua, &ud, name, |m| {
                    if edited {
                        m.edited_chunks()
                    } else {
                        m.loaded_chunks()
                    }
                })?;
                let list = lua.create_table_with_capacity(keys.len(), 0)?;
                for (x, y) in keys {
                    list.raw_push(Vector::new(x as f32, y as f32, 0.0))?;
                }
                Ok(list)
            })?,
        )?;
    }
    t.raw_set(
        "origin_cell",
        lua.create_function(|lua, ud: AnyUserData| {
            chunked(lua, &ud, "origin_cell", |m| m.origin())
        })?,
    )?;
    Ok(())
}

// --- Grains (ADR-154) ---

/// Runs `f` on the `Grains2D` of `ud`, given the way from world space to
/// its pixels.
fn on_grains<R>(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut Grains2D, ToLocal) -> R,
) -> mlua::Result<R> {
    let id = id_of(lua, ud, method)?;
    let to_world = shared.with_ctx(|ctx, frame| {
        // SAFETY: the running frame's node, lent by `LuaHost::run` for as
        // long as the frame is set; only read, here.
        let place = unsafe { &*frame.node }.transform().copied();
        ctx.tree().note_place(frame.id, place);
        ctx.tree().global_transform(id)
    })?;
    on(lua, ud, method, |n| {
        cast::<Grains2D>(n).map(|g| f(g, ToLocal(to_world.inverse())))
    })
}

/// The box from `at`, `size` wide, in a node's own pixels.
fn local_box(to: &ToLocal, at: Vector, size: Vector) -> ember_core::math::Rect {
    let (a, b) = (to.point(at), to.dir(size));
    let (a, b) = (a.min(a + b), a.max(a + b));
    ember_core::math::Rect::new(a.x, a.y, b.x - a.x, b.y - a.y)
}

fn grains(shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    let lua = &shared.lua;
    let s = shared.clone();
    t.raw_set(
        "fill_grains",
        lua.create_function(
            move |lua, (ud, at, size, color): (AnyUserData, Vector, Vector, Option<Table>)| {
                on_grains(lua, &s, &ud, "fill_grains", |g, to| {
                    g.fill(
                        local_box(&to, at, size),
                        color.as_ref().and_then(crate::bridge::color),
                    )
                })
            },
        )?,
    )?;
    let s = shared.clone();
    type Pour = (
        AnyUserData,
        Vector,
        f32,
        usize,
        Option<Vector>,
        Option<Table>,
    );
    t.raw_set(
        "pour_grains",
        lua.create_function(move |lua, (ud, at, radius, count, speed, color): Pour| {
            on_grains(lua, &s, &ud, "pour_grains", |g, to| {
                let speed = speed.map_or(Vec2::ZERO, |v| to.dir(v));
                g.pour(
                    to.point(at),
                    radius,
                    count,
                    speed,
                    color.as_ref().and_then(crate::bridge::color),
                )
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "push_grains",
        lua.create_function(
            move |lua, (ud, at, radius, speed): (AnyUserData, Vector, f32, Vector)| {
                on_grains(lua, &s, &ud, "push_grains", |g, to| {
                    g.push(to.point(at), radius, to.dir(speed), 0.0)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "blast_grains",
        lua.create_function(
            move |lua, (ud, at, radius, speed): (AnyUserData, Vector, f32, f32)| {
                on_grains(lua, &s, &ud, "blast_grains", |g, to| {
                    g.push(to.point(at), radius, Vec2::ZERO, speed)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "remove_grains",
        lua.create_function(
            move |lua, (ud, at, radius): (AnyUserData, Option<Vector>, Option<f32>)| {
                on_grains(lua, &s, &ud, "remove_grains", |g, to| {
                    g.remove(at.map(|at| (to.point(at), radius.unwrap_or(0.0))))
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "count_grains",
        lua.create_function(
            move |lua, (ud, at, size): (AnyUserData, Option<Vector>, Option<Vector>)| {
                on_grains(lua, &s, &ud, "count_grains", |g, to| match (at, size) {
                    (Some(at), Some(size)) => g.count_in(local_box(&to, at, size)),
                    _ => g.count(),
                })
            },
        )?,
    )?;
    Ok(())
}

// --- Matter (ADR-153) ---

/// The row of the matter that is at world y `from` (none: the first).
fn row_of(to: &glam::Affine2, x: f32, from: Option<f32>) -> i32 {
    from.map_or(0, |y| {
        to.transform_point2(glam::Vec2::new(x, y)).y.floor() as i32
    })
}

/// Runs `f` on the `Matter2D` of `ud`, given the way from world space to
/// its pixels.
fn on_matter<R>(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut ember_matter::World, &glam::Affine2) -> R,
) -> mlua::Result<R> {
    let id = id_of(lua, ud, method)?;
    let to_world = shared.with_ctx(|ctx, frame| {
        // SAFETY: the running frame's node, lent by `LuaHost::run` for as
        // long as the frame is set; only read, here.
        let place = unsafe { &*frame.node }.transform().copied();
        ctx.tree().note_place(frame.id, place);
        ctx.tree().global_transform(id)
    })?;
    on(lua, ud, method, |n| {
        cast::<Matter2D>(n).map(|m| {
            let to_world = m.cells_to_world(to_world);
            f(m.world(), &to_world)
        })
    })
}

/// The matter called `name`, or an error that lists the names.
fn stuff(lua: &Lua, name: &str) -> mlua::Result<ember_matter::Stuff> {
    ember_matter::stuff(name).ok_or_else(|| {
        let known = ember_matter::NAMES.join(", ");
        located(
            lua,
            format!("no matter is called \"{name}\" (known: {known})"),
        )
    })
}

fn matter(shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    let lua = &shared.lua;
    let s = shared.clone();
    t.raw_set(
        "put",
        lua.create_function(
            move |lua, (ud, name, at, size): (AnyUserData, String, Vector, Vector)| {
                let what = stuff(lua, &name)?;
                on_matter(lua, &s, &ud, "put", |w, place| {
                    let to = ToLocal(place.inverse());
                    let (a, b) = (to.point(at), to.dir(size));
                    let (a, b) = (a.min(a + b).round(), a.max(a + b).round());
                    let size = (b - a).as_ivec2();
                    w.fill_rect(a.x as i32, a.y as i32, size.x, size.y, what)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "pour",
        lua.create_function(
            move |lua, (ud, name, at, radius): (AnyUserData, String, Vector, f32)| {
                let what = stuff(lua, &name)?;
                on_matter(lua, &s, &ud, "pour", |w, place| {
                    let p = ToLocal(place.inverse()).point(at);
                    w.pour_circle(p.x, p.y, radius, what)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "dig_circle",
        lua.create_function(
            move |lua, (ud, at, radius, hard): (AnyUserData, Vector, f32, Option<bool>)| {
                let out = on_matter(lua, &s, &ud, "dig_circle", |w, place| {
                    let p = ToLocal(place.inverse()).point(at);
                    w.dig_circle(p.x, p.y, radius, hard.unwrap_or(false))
                })?;
                let dug = lua.create_table()?;
                for (mat, n) in ember_matter::mats::MATS.iter().zip(out) {
                    if n > 0 {
                        dug.raw_set(mat.name, n)?;
                    }
                }
                Ok(dug)
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "press_snow",
        lua.create_function(
            move |lua, (ud, x, width, from): (AnyUserData, f32, f32, Option<f32>)| {
                on_matter(lua, &s, &ud, "press_snow", |w, place| {
                    let to = place.inverse();
                    let middle = to.transform_point2(glam::Vec2::new(x, 0.0)).x;
                    let wide = to.transform_vector2(glam::Vec2::new(width, 0.0)).x.abs();
                    w.press_down_from(
                        (middle - wide / 2.0).round() as i32,
                        wide.round().max(1.0) as i32,
                        row_of(&to, x, from),
                    )
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "layer_soil",
        lua.create_function(
            move |lua, (ud, x, width): (AnyUserData, Option<f32>, Option<f32>)| {
                on_matter(lua, &s, &ud, "layer_soil", |w, place| {
                    let (Some(x), Some(width)) = (x, width) else {
                        return w.layer_soil(0, w.w as i32);
                    };
                    let to = place.inverse();
                    let [a, b] =
                        [x, x + width].map(|x| to.transform_point2(glam::Vec2::new(x, 0.0)).x);
                    let (from, end) = (a.min(b).round() as i32, a.max(b).round() as i32);
                    w.layer_soil(from, end - from)
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "matter_at",
        lua.create_function(move |lua, (ud, at): (AnyUserData, Vector)| {
            let look = on_matter(lua, &s, &ud, "matter_at", |w, place| {
                let p = ToLocal(place.inverse()).point(at).floor();
                w.look(p.x as i32, p.y as i32)
            })?;
            let Some(look) = look else {
                return Ok(None);
            };
            let found = lua.create_table()?;
            found.raw_set("name", look.name)?;
            found.raw_set("water", look.water)?;
            found.raw_set("degrees", look.degrees)?;
            found.raw_set("melted", look.melted)?;
            found.raw_set("layer", look.layer)?;
            Ok(Some(found))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "top_y",
        lua.create_function(move |lua, (ud, x, from): (AnyUserData, f32, Option<f32>)| {
            on_matter(lua, &s, &ud, "top_y", |w, place| {
                let to = place.inverse();
                let px = to.transform_point2(glam::Vec2::new(x, 0.0)).x;
                let y = w.surface_from(px.floor() as i32, row_of(&to, x, from))?;
                Some(place.transform_point2(glam::Vec2::new(px, y as f32)).y)
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "count_matter",
        lua.create_function(
            move |lua,
                  (ud, name, at, size): (
                AnyUserData,
                String,
                Option<Vector>,
                Option<Vector>,
            )| {
                if let (Some(at), Some(size)) = (at, size) {
                    return on_matter(lua, &s, &ud, "count_matter", |w, place| {
                        let to = ToLocal(place.inverse());
                        let (a, b) = (to.point(at), to.dir(size));
                        let (a, b) = (a.min(a + b).round(), a.max(a + b).round());
                        let size = (b - a).as_ivec2();
                        w.count_in(a.x as i32, a.y as i32, size.x, size.y, &name)
                    });
                }
                let what = stuff(lua, &name)?;
                on_matter(lua, &s, &ud, "count_matter", |w, _| {
                    w.count(what.mat) as u32
                })
            },
        )?,
    )?;
    Ok(())
}

/// What the matter has under a `CarvableSprite`, as it is placed now.
fn on_covered<R>(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    sprite: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut ember_matter::World, Vec<([i32; 2], [u8; 3])>) -> R,
) -> mlua::Result<R> {
    pixels_now(lua, shared, sprite, method)?;
    let id = id_of(lua, sprite, method)?;
    let to_picture = shared.with_ctx(|ctx, _| ctx.tree().global_transform(id).inverse())?;
    // The matter first: it notes where the script's own node is now.
    let to_world = on_matter(lua, shared, ud, method, |_, place| *place)?;
    let covered = on(lua, sprite, method, |n| {
        cast::<CarvableSprite>(n).map(|c| Matter2D::covered(c, to_picture * to_world))
    })?;
    on_matter(lua, shared, ud, method, |w, _| f(w, covered))
}

fn firewood(shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    let lua = &shared.lua;
    let s = shared.clone();
    t.raw_set(
        "lay",
        lua.create_function(
            move |lua,
                  (ud, sprite, water, fuel): (
                AnyUserData,
                AnyUserData,
                Option<f32>,
                Option<f32>,
            )| {
                on_covered(lua, &s, &ud, &sprite, "lay", |w, covered| {
                    let (water, fuel) = (water.unwrap_or(0.0), fuel.unwrap_or(0.7));
                    let laid = covered.into_iter().filter(|&([x, y], colour)| {
                        w.lay_wood(
                            x,
                            y,
                            ember_matter::Log {
                                colour,
                                water,
                                fuel,
                            },
                        )
                    });
                    laid.count() as u32
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "room_under",
        lua.create_function(move |lua, (ud, sprite): (AnyUserData, AnyUserData)| {
            on_covered(lua, &s, &ud, &sprite, "room_under", |w, covered| {
                w.room_under(covered.iter().map(|c| c.0))
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "spark",
        lua.create_function(
            move |lua, (ud, at, radius): (AnyUserData, Vector, Option<f32>)| {
                on_matter(lua, &s, &ud, "spark", |w, place| {
                    let p = ToLocal(place.inverse()).point(at);
                    w.spark(p.x, p.y, radius.unwrap_or(1.0)) > 0
                })
            },
        )?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "blow",
        lua.create_function(
            move |lua, (ud, at, radius, hard): (AnyUserData, Vector, f32, Option<f32>)| {
                on_matter(lua, &s, &ud, "blow", |w, place| {
                    let p = ToLocal(place.inverse()).point(at);
                    w.blow(p.x, p.y, radius, hard.unwrap_or(1.0));
                })
            },
        )?,
    )?;
    Ok(())
}

// --- Surface layers (v0.5 W2, ADR-127) ---

fn layer<R>(
    lua: &Lua,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut SurfaceLayer2D) -> R,
) -> mlua::Result<R> {
    on(lua, ud, method, |n| cast::<SurfaceLayer2D>(n).map(f))
}

fn surface(lua: &Lua, t: &Table) -> mlua::Result<()> {
    type Edit = fn(&mut SurfaceLayer2D, f32, f32, f32) -> f32;
    let edits: [(&str, Edit); 3] = [
        ("dig", SurfaceLayer2D::dig),
        ("add", SurfaceLayer2D::add),
        ("press", SurfaceLayer2D::press),
    ];
    for (name, edit) in edits {
        t.raw_set(
            name,
            lua.create_function(
                move |lua, (ud, x, amount, width): (AnyUserData, f32, f32, Option<f32>)| {
                    layer(lua, &ud, name, |l| edit(l, x, amount, width.unwrap_or(0.0)))
                },
            )?,
        )?;
    }
    t.raw_set(
        "set_depth",
        lua.create_function(
            |lua, (ud, x, depth, width): (AnyUserData, f32, f32, Option<f32>)| {
                layer(lua, &ud, "set_depth", |l| {
                    l.set_depth(x, depth, width.unwrap_or(0.0))
                })
            },
        )?,
    )?;
    t.raw_set(
        "fall",
        lua.create_function(|lua, (ud, amount): (AnyUserData, f32)| {
            layer(lua, &ud, "fall", |l| l.fall(amount))
        })?,
    )?;
    type Read = fn(&SurfaceLayer2D, f32) -> f32;
    let reads: [(&str, Read); 2] = [
        ("depth_at", SurfaceLayer2D::depth_at),
        ("packed_at", SurfaceLayer2D::packed_at),
    ];
    for (name, read) in reads {
        t.raw_set(
            name,
            lua.create_function(move |lua, (ud, x): (AnyUserData, f32)| {
                layer(lua, &ud, name, |l| read(l, x))
            })?,
        )?;
    }
    type Find = fn(&SurfaceLayer2D, f32) -> Option<f32>;
    let finds: [(&str, Find); 2] = [
        ("surface_y", SurfaceLayer2D::surface_y),
        ("ground_y", SurfaceLayer2D::ground_y),
    ];
    for (name, find) in finds {
        t.raw_set(
            name,
            lua.create_function(move |lua, (ud, x): (AnyUserData, f32)| {
                layer(lua, &ud, name, |l| find(l, x))
            })?,
        )?;
    }
    t.raw_set(
        "column_at",
        lua.create_function(|lua, (ud, x): (AnyUserData, f32)| {
            layer(lua, &ud, "column_at", |l| l.column_at(x))
        })?,
    )?;
    t.raw_set(
        "column_x",
        lua.create_function(|lua, (ud, col): (AnyUserData, f64)| {
            let col = cell(lua, "column_x", col)?;
            layer(lua, &ud, "column_x", |l| l.column_x(col))
        })?,
    )?;
    Ok(())
}

// --- Ways (ADR-165) ---

/// Runs `f` on the `NavMap2D` of `ud`, up to date with the scene.
fn on_nav<R>(
    lua: &Lua,
    shared: &Rc<Shared>,
    ud: &AnyUserData,
    method: &str,
    f: impl FnOnce(&mut NavMap2D) -> R,
) -> mlua::Result<R> {
    let id = id_of(lua, ud, method)?;
    shared.with_ctx(|ctx, frame| {
        // SAFETY: the running frame's node, lent by `LuaHost::run` for as
        // long as the frame is set; the borrow ends with the call, which
        // runs no Lua.
        ctx.read_nav_map(id, unsafe { &mut *frame.node });
    })?;
    on(lua, ud, method, |n| cast::<NavMap2D>(n).map(f))
}

fn agent(shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    let lua = &shared.lua;
    t.raw_set(
        "go_to",
        lua.create_function(|lua, (ud, at): (AnyUserData, Vector)| {
            on(lua, &ud, "go_to", |n| {
                cast::<NavAgent2D>(n).map(|a| a.go_to(Vec2::new(at.x(), at.y())))
            })
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "follow",
        lua.create_function(move |lua, (ud, node): (AnyUserData, Value)| {
            let id = id_of(lua, &ud, "follow")?;
            let node = node_arg(&s, lua, id, &node)?;
            on(lua, &ud, "follow", |n| {
                cast::<NavAgent2D>(n).map(|a| a.follow(node))
            })
        })?,
    )?;
    type Asks = fn(&NavAgent2D) -> bool;
    let asks: [(&str, Asks); 2] = [
        ("is_walking", NavAgent2D::is_walking),
        ("is_blocked", NavAgent2D::is_blocked),
    ];
    for (name, ask) in asks {
        t.raw_set(
            name,
            lua.create_function(move |lua, ud: AnyUserData| {
                on(lua, &ud, name, |n| cast::<NavAgent2D>(n).map(|a| ask(a)))
            })?,
        )?;
    }
    t.raw_set(
        "way",
        lua.create_function(|lua, ud: AnyUserData| {
            let way = on(lua, &ud, "way", |n| {
                cast::<NavAgent2D>(n).map(|a| a.way().to_vec())
            })?;
            lua.create_sequence_from(way.into_iter().map(|p| Vector::new(p.x, p.y, 0.0)))
        })?,
    )?;
    t.raw_set(
        "problem",
        lua.create_function(|lua, ud: AnyUserData| {
            on(lua, &ud, "problem", |n| {
                cast::<NavAgent2D>(n).map(|a| a.problem().to_string())
            })
        })?,
    )?;
    Ok(())
}

fn nav(shared: &Rc<Shared>, t: &Table) -> mlua::Result<()> {
    let lua = &shared.lua;
    let place = |v: Vector| Vec2::new(v.x(), v.y());
    let vector = |p: Vec2| Vector::new(p.x, p.y, 0.0);
    t.raw_set(
        "refresh",
        lua.create_function(
            move |lua, (ud, center, size): (AnyUserData, Option<Vector>, Option<Vector>)| {
                on(lua, &ud, "refresh", |n| {
                    let map = cast::<NavMap2D>(n)?;
                    match center {
                        Some(at) => map.refresh_at(place(at), size.map_or(Vec2::ZERO, place)),
                        None => map.refresh(),
                    }
                    Some(())
                })
            },
        )?,
    )?;
    t.raw_set(
        "set_cost",
        lua.create_function(
            move |lua, (ud, center, size, cost): (AnyUserData, Vector, Vector, f32)| {
                on(lua, &ud, "set_cost", |n| {
                    cast::<NavMap2D>(n).map(|m| m.set_cost(place(center), place(size), cost))
                })?
                .map_err(|e| located(lua, format!("`set_cost`: {e}")))
            },
        )?,
    )?;
    type Find = fn(&mut NavMap2D, Vec2, Vec2) -> Option<Vec<Vec2>>;
    let finds: [(&str, Find); 2] = [("path", NavMap2D::path), ("path_near", NavMap2D::path_near)];
    for (name, find) in finds {
        let s = shared.clone();
        t.raw_set(
            name,
            lua.create_function(move |lua, (ud, from, to): (AnyUserData, Vector, Vector)| {
                let way = on_nav(lua, &s, &ud, name, |m| find(m, place(from), place(to)))?;
                way.map(|way| lua.create_sequence_from(way.into_iter().map(vector)))
                    .transpose()
            })?,
        )?;
    }
    let s = shared.clone();
    t.raw_set(
        "can_walk",
        lua.create_function(move |lua, (ud, at): (AnyUserData, Vector)| {
            on_nav(lua, &s, &ud, "can_walk", |m| m.can_walk(place(at)))
        })?,
    )?;
    let s = shared.clone();
    t.raw_set(
        "nearest",
        lua.create_function(move |lua, (ud, at): (AnyUserData, Vector)| {
            let found = on_nav(lua, &s, &ud, "nearest", |m| m.nearest(place(at)))?;
            Ok(found.map(vector))
        })?,
    )?;
    Ok(())
}
