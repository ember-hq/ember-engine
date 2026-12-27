//! `procgen`: seeds, noise, random streams and scatters from Luau (v0.5
//! G1, ADR-121), on [`ember_core::procgen`]. Pure: the calls need no
//! node, so they work anywhere (a chunk generator's top level too), and
//! the same seed gives the same numbers native and web.
//!
//! | Call | |
//! |---|---|
//! | `procgen.code(seed)` / `procgen.seed(text)` | a seed's short code; a seed from a code, a number or any text |
//! | `procgen.noise(seed, stream, opts?)` | a noise field: `n:sample(x)`, `n:sample2(x, y)`, `n:slope(x)`, `n:fill(x0, step, count)` |
//! | `procgen.random(seed, stream, x?, y?)` | a generator: `r:next()`, `r:range(a, b)`, `r:int(a, b)`, `r:chance(p)`, `r:pick(weights)` |
//! | `procgen.hash(seed, stream, x, y?)` | one number in `[0, 1)` for whole coordinates or text keys (`"tree:12"`) |
//! | `procgen.scatter(seed, stream, opts)` | kinds placed by rules: `s:points(x0, x1, y0?, y1?)` |
//! | `procgen.cover(ground, x, depth, max_slope, wind?)` | snow or sand depth by slope and wind |
//! | `procgen.flattest(ground, x0, x1, width, step?)` | where the flattest stretch starts |

use crate::node::located;
use ember_core::procgen::{
    Flat, KindRule, Noise, NoiseKind, NoiseParams, Pcg32, Point, Scatter, ScatterMode, Span,
    Stream, WorldSeed,
};
use ember_scene::LayerNoise;
use mlua::{AnyUserData, Lua, Table, UserData, UserDataMethods, Value, Vector};

/// A noise field from Luau: a `NoiseLayer`'s (`layer:noise()`) or
/// `procgen.noise`'s.
#[derive(Debug, Clone)]
pub(crate) struct NoiseUd(pub LayerNoise);

impl UserData for NoiseUd {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("sample", |_, this, x: f64| Ok(this.0.sample1(x)));
        methods.add_method("sample2", |_, this, (x, y): (f64, f64)| {
            Ok(this.0.sample2(x, y))
        });
        methods.add_method("slope", |_, this, (x, h): (f64, Option<f64>)| {
            let h = h.unwrap_or(1.0).max(1e-6);
            Ok((this.0.sample1(x + h) - this.0.sample1(x - h)) / (2.0 * h))
        });
        methods.add_method("fill", |lua, this, (x0, step, count): (f64, f64, usize)| {
            if count > 1 << 16 {
                return Err(located(lua, format!("`fill`: {count} values is too many")));
            }
            let t = lua.create_table_with_capacity(count, 0)?;
            for i in 0..count {
                t.raw_set(i + 1, this.0.sample1(x0 + step * i as f64))?;
            }
            Ok(t)
        });
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, this, ()| {
            Ok(format!(
                "Noise({}, scale {})",
                this.0.noise.params.kind.name(),
                this.0.noise.params.scale
            ))
        });
    }
}

/// A generator from `procgen.random`.
pub(crate) struct RngUd(Pcg32);

impl UserData for RngUd {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("next", |_, this, ()| Ok(this.0.next_f64()));
        methods.add_method_mut("range", |_, this, (a, b): (f64, f64)| {
            Ok(this.0.range(a, b))
        });
        methods.add_method_mut("int", |lua, this, (a, b): (f64, f64)| {
            let (a, b) = (whole(lua, a, "int")?, whole(lua, b, "int")?);
            Ok(this.0.range_int(a, b))
        });
        methods.add_method_mut("chance", |_, this, p: f64| Ok(this.0.chance(p)));
        methods.add_method_mut("pick", |_, this, weights: Vec<f64>| {
            Ok(this.0.pick_weighted(&weights).map(|i| i + 1))
        });
    }
}

/// A scatter from `procgen.scatter`.
pub(crate) struct ScatterUd {
    scatter: Scatter,
    ground: Option<LayerNoise>,
}

impl UserData for ScatterUd {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "points",
            |lua, this, (x0, x1, y0, y1): (f64, f64, Option<f64>, Option<f64>)| {
                let from = (x0, y0.unwrap_or(0.0));
                let to = (x1, y1.unwrap_or(0.0));
                let pts = match &this.ground {
                    Some(g) => this.scatter.points(from, to, Some(&|x| g.sample1(x))),
                    None => this.scatter.points(from, to, None),
                };
                let names: Vec<&str> = this.scatter.kinds.iter().map(|k| k.name.as_str()).collect();
                points_table(lua, &pts, &names)
            },
        );
    }
}

/// `pts` as a Luau list of `{ x, y, kind, name, age, radius, roll, id }`,
/// `kind` counted from 1.
pub(crate) fn points_table(lua: &Lua, pts: &[Point], names: &[&str]) -> mlua::Result<Table> {
    let out = lua.create_table_with_capacity(pts.len(), 0)?;
    for (i, p) in pts.iter().enumerate() {
        let t = lua.create_table_with_capacity(0, 8)?;
        t.raw_set("x", p.x)?;
        t.raw_set("y", p.y)?;
        t.raw_set("kind", p.kind + 1)?;
        t.raw_set("name", names.get(p.kind).copied().unwrap_or(""))?;
        t.raw_set("age", p.age)?;
        t.raw_set("radius", p.radius)?;
        t.raw_set("roll", p.roll)?;
        t.raw_set("id", format!("{:016x}", p.id))?;
        out.raw_set(i + 1, t)?;
    }
    Ok(out)
}

fn whole(lua: &Lua, x: f64, what: &str) -> mlua::Result<i64> {
    if x.fract() != 0.0 || !x.is_finite() {
        return Err(located(lua, format!("`{what}`: {x} is not a whole number")));
    }
    Ok(x as i64)
}

/// A coordinate or key: a whole number, or any text (v0.5 E1), turned
/// into one by [`text_key`].
fn key(lua: &Lua, v: &Value, what: &str) -> mlua::Result<i64> {
    match v {
        // `mlua::Integer` is `i32` on the web, `i64` natively.
        #[allow(clippy::useless_conversion)]
        Value::Integer(i) => Ok(i64::from(*i)),
        Value::Number(x) => whole(lua, *x, what),
        Value::String(t) => Ok(text_key(&t.as_bytes())),
        other => Err(located(
            lua,
            format!(
                "`{what}`: a key is a whole number or text, not {}",
                other.type_name()
            ),
        )),
    }
}

/// Text as a whole number, the same on every machine: FNV-1a (64 bits),
/// kept to 53 bits so it stays exact as a Luau number.
pub(crate) fn text_key(bytes: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (h & ((1 << 53) - 1)) as i64
}

/// A seed argument: a whole number from 0 to 4294967295.
fn seed_arg(lua: &Lua, x: f64, what: &str) -> mlua::Result<WorldSeed> {
    if x.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&x) {
        return Err(located(
            lua,
            format!("`procgen.{what}`: a seed is a whole number from 0 to 4294967295, not {x}"),
        ));
    }
    Ok(WorldSeed(x as u32))
}

fn stream(lua: &Lua, seed: f64, name: &str, what: &str) -> mlua::Result<Stream> {
    Ok(seed_arg(lua, seed, what)?.stream(name))
}

fn num(t: &Table, key: &str, default: f64) -> mlua::Result<f64> {
    Ok(t.raw_get::<Option<f64>>(key)?.unwrap_or(default))
}

/// A `(min, max)` from a `vec2`, or everything.
fn span(t: &Table, key: &str, default: Span) -> mlua::Result<Span> {
    Ok(match t.raw_get::<Value>(key)? {
        Value::Vector(v) => Span::new(f64::from(v.x()), f64::from(v.y())),
        Value::Nil => default,
        other => {
            return Err(mlua::Error::runtime(format!(
                "`{key}` is a vec2(min, max), not a {}",
                other.type_name()
            )));
        }
    })
}

fn noise_ud(v: &Value) -> Option<LayerNoise> {
    match v {
        Value::UserData(ud) => ud.borrow::<NoiseUd>().ok().map(|n| n.0.clone()),
        _ => None,
    }
}

fn params(lua: &Lua, opts: Option<&Table>) -> mlua::Result<(NoiseParams, Vec<Flat>, f64)> {
    let mut p = NoiseParams::default();
    let (mut flats, mut blend) = (Vec::new(), 48.0);
    let Some(t) = opts else {
        return Ok((p, flats, blend));
    };
    if let Some(kind) = t.raw_get::<Option<String>>("kind")? {
        p.kind = NoiseKind::from_name(&kind).ok_or_else(|| {
            located(
                lua,
                format!("`procgen.noise`: kind is Value or Gradient, not {kind:?}"),
            )
        })?;
    }
    p.scale = num(t, "scale", p.scale)?.max(0.001);
    p.octaves = (num(t, "octaves", f64::from(p.octaves))? as u32).clamp(1, 12);
    p.lacunarity = num(t, "lacunarity", p.lacunarity)?;
    p.gain = num(t, "gain", p.gain)?;
    p.ridged = t.raw_get::<Option<bool>>("ridged")?.unwrap_or(false);
    p.warp = num(t, "warp", 0.0)?;
    p.amplitude = num(t, "amplitude", 1.0)?;
    p.offset = num(t, "offset", 0.0)?;
    if let Some(list) = t.raw_get::<Option<Vec<Vector>>>("flats")? {
        flats = list
            .iter()
            .map(|v| Flat {
                x: f64::from(v.x()),
                half_width: f64::from(v.y()),
            })
            .collect();
    }
    blend = num(t, "flat_blend", blend)?;
    Ok((p, flats, blend))
}

/// The `procgen` table.
pub(crate) fn table(lua: &Lua) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set(
        "code",
        lua.create_function(|lua, seed: f64| Ok(seed_arg(lua, seed, "code")?.code()))?,
    )?;
    t.raw_set(
        "seed",
        lua.create_function(|_, text: String| Ok(WorldSeed::from_text(&text).value()))?,
    )?;
    t.raw_set(
        "noise",
        lua.create_function(|lua, (seed, name, opts): (f64, String, Option<Table>)| {
            let s = stream(lua, seed, &name, "noise")?;
            let (p, flats, flat_blend) = params(lua, opts.as_ref())?;
            Ok(NoiseUd(LayerNoise {
                noise: Noise::new(s, p),
                flats,
                flat_blend,
            }))
        })?,
    )?;
    t.raw_set(
        "random",
        lua.create_function(
            |lua, (seed, name, x, y): (f64, String, Option<f64>, Option<f64>)| {
                let s = stream(lua, seed, &name, "random")?;
                let g = match (x, y) {
                    (None, _) => s.rng(),
                    (Some(x), None) => s.rng_at(whole(lua, x, "procgen.random")?),
                    (Some(x), Some(y)) => s.rng_at2(
                        whole(lua, x, "procgen.random")?,
                        whole(lua, y, "procgen.random")?,
                    ),
                };
                Ok(RngUd(g))
            },
        )?,
    )?;
    t.raw_set(
        "hash",
        lua.create_function(
            |lua, (seed, name, x, y): (f64, String, Value, Option<Value>)| {
                let s = stream(lua, seed, &name, "hash")?;
                let x = key(lua, &x, "procgen.hash")?;
                Ok(match y {
                    Some(y) => s.unit2(x, key(lua, &y, "procgen.hash")?),
                    None => s.unit(x),
                })
            },
        )?,
    )?;
    t.raw_set(
        "scatter",
        lua.create_function(|lua, (seed, name, opts): (f64, String, Table)| {
            let s = stream(lua, seed, &name, "scatter")?;
            let at = |e: mlua::Error| located(lua, format!("`procgen.scatter`: {e}"));
            let mut kinds = Vec::new();
            let list: Table = opts
                .raw_get::<Option<Table>>("kinds")?
                .ok_or_else(|| located(lua, "`procgen.scatter`: opts.kinds is missing".into()))?;
            for k in list.sequence_values::<Table>() {
                let k = k?;
                let mut rule = KindRule::new(
                    &k.raw_get::<Option<String>>("name")?.unwrap_or_default(),
                    num(&k, "radius", 32.0)?,
                );
                rule.weight = num(&k, "weight", 1.0)?;
                rule.height = span(&k, "height", Span::ANY).map_err(at)?;
                rule.slope = span(&k, "slope", Span::ANY).map_err(at)?;
                rule.relief = span(&k, "relief", Span::ANY).map_err(at)?;
                rule.depth = span(&k, "depth", Span::ANY).map_err(at)?;
                rule.age = span(&k, "age", Span::new(0.0, 0.0)).map_err(at)?;
                rule.age_bias = num(&k, "age_bias", 1.0)?;
                if let Some(mask) = noise_ud(&k.raw_get::<Value>("mask")?) {
                    let range = span(&k, "mask_range", Span::ANY).map_err(at)?;
                    rule.mask = Some((mask.noise, range));
                }
                kinds.push(rule);
            }
            let mut scatter = Scatter::new(s, kinds);
            if let Some(mode) = opts.raw_get::<Option<String>>("mode")? {
                scatter.mode = ScatterMode::from_name(&mode).ok_or_else(|| {
                    located(
                        lua,
                        format!("`procgen.scatter`: mode is Line or Area, not {mode:?}"),
                    )
                })?;
            }
            scatter.tries = (num(&opts, "tries", 4.0)? as u32).clamp(1, 16);
            scatter.cell = num(&opts, "cell", 0.0)?.max(0.0);
            scatter.relief_reach = num(&opts, "relief_reach", 96.0)?.max(0.0);
            scatter.slope_step = num(&opts, "slope_step", 4.0)?.max(0.01);
            if let Some(list) = opts.raw_get::<Option<Vec<Vector>>>("keep_out")? {
                scatter.keep_out = list
                    .iter()
                    .map(|v| (f64::from(v.x()), -1.0e12, f64::from(v.y()), 1.0e12))
                    .collect();
            }
            let ground = noise_ud(&opts.raw_get::<Value>("ground")?);
            Ok(ScatterUd { scatter, ground })
        })?,
    )?;
    t.raw_set(
        "cover",
        lua.create_function(
            |lua,
             (ground, x, depth, max_slope, wind): (
                AnyUserData,
                f64,
                f64,
                f64,
                Option<f64>,
            )| {
                let g = ground
                    .borrow::<NoiseUd>()
                    .map_err(|_| located(lua, "`procgen.cover` takes a noise first".into()))?;
                Ok(ember_core::procgen::cover_depth(
                    &|x| g.0.sample1(x),
                    x,
                    depth,
                    max_slope,
                    wind.unwrap_or(0.0),
                    2.0,
                ))
            },
        )?,
    )?;
    t.raw_set(
        "flattest",
        lua.create_function(
            |lua, (ground, x0, x1, width, step): (AnyUserData, f64, f64, f64, Option<f64>)| {
                let g = ground
                    .borrow::<NoiseUd>()
                    .map_err(|_| located(lua, "`procgen.flattest` takes a noise first".into()))?;
                Ok(ember_core::procgen::flattest(
                    &|x| g.0.sample1(x),
                    x0,
                    x1,
                    width,
                    step.unwrap_or(8.0),
                ))
            },
        )?,
    )?;
    Ok(t)
}
