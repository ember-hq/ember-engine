//! `paint`: what a script's `draw(self)` draws with (ADR-166).
//!
//! ```lua
//! function draw(self)
//!   paint.circle(vec2(0, 0), 24, { r = 1, g = 0.8, b = 0.2 }, 2)
//!   paint.text(`{self.hp}`, vec2(0, -40), nil, { align = "Center" })
//! end
//! ```
//!
//! Every call adds to the list the tree draws for the node
//! (`ember_scene::DrawCommand`). Outside `draw` there is no list, and the
//! call is an error.

use crate::bridge::color;
use crate::host::Shared;
use crate::node::located;
use ember_assets::{Font, Handle, Texture};
use ember_core::math::Rect;
use ember_core::{Color, Variant, VariantValue};
use ember_scene::strokes::{LineCap, LineJoint, Stroke, stroke, triangulate};
use ember_scene::{DrawCommand, TextAlign};
use ember_servers::{ColorVertex, TextureFilter};
use glam::{Affine2, Vec2};
use mlua::{Lua, Table, Value, Vector};
use std::collections::HashMap;
use std::rc::Rc;

/// What scripts drew with, kept so it stays loaded.
#[derive(Default)]
pub(crate) struct Loaded {
    pictures: HashMap<String, Handle<Texture>>,
    fonts: HashMap<String, Handle<Font>>,
}

fn vec(v: Vector) -> Vec2 {
    Vec2::new(v.x(), v.y())
}

fn err(lua: &Lua, call: &str, why: impl std::fmt::Display) -> mlua::Error {
    located(lua, format!("`paint.{call}`: {why}"))
}

/// Add to what the running `draw` drew.
fn push(shared: &Shared, lua: &Lua, call: &str, command: DrawCommand) -> mlua::Result<()> {
    let mut list = shared.painting.borrow_mut();
    let Some(list) = list.as_mut() else {
        return Err(located(
            lua,
            format!("`paint.{call}` only works in the script's `draw(self)`"),
        ));
    };
    // Shapes in a row go to the renderer together.
    if let (Some(DrawCommand::Triangles(before)), DrawCommand::Triangles(more)) =
        (list.last_mut(), &command)
    {
        before.extend_from_slice(more);
        return Ok(());
    }
    list.push(command);
    Ok(())
}

/// A colour given to `call`; white for none.
fn paint_color(lua: &Lua, call: &str, value: Option<Value>) -> mlua::Result<Color> {
    let shape = || err(lua, call, "a colour is { r =, g =, b =, a = }");
    match value {
        None | Some(Value::Nil) => Ok(Color::WHITE),
        Some(Value::Table(t)) => color(&t).ok_or_else(shape),
        Some(_) => Err(shape()),
    }
}

/// The points of a list.
fn points(lua: &Lua, call: &str, list: &Table) -> mlua::Result<Vec<Vec2>> {
    (1..=list.raw_len())
        .map(|i| match list.raw_get::<Value>(i)? {
            Value::Vector(v) => Ok(vec(v)),
            other => Err(err(
                lua,
                call,
                format!("point {i} is a {}, not a vector", other.type_name()),
            )),
        })
        .collect()
}

/// One of the names a `T` has.
fn named<T: VariantValue>(
    lua: &Lua,
    call: &str,
    opts: &Table,
    key: &str,
    names: &[&str],
) -> mlua::Result<Option<T>> {
    let Some(name) = opts.get::<Option<String>>(key)? else {
        return Ok(None);
    };
    match T::from_variant(&Variant::String(name.clone())) {
        Some(v) => Ok(Some(v)),
        None => Err(err(
            lua,
            call,
            format!("`{key}` is {}, not {name:?}", names.join(", ")),
        )),
    }
}

fn corners(rect: Rect) -> [Vec2; 4] {
    let (a, b) = (
        Vec2::new(rect.x, rect.y),
        Vec2::new(rect.x + rect.w, rect.y + rect.h),
    );
    [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)]
}

/// The shape between `points`, filled or only its outline.
fn shape(points: &[Vec2], color: Color, outline: Option<f32>) -> DrawCommand {
    let mut out = Vec::new();
    match outline {
        Some(width) => {
            let mut style = Stroke::new(width, color);
            style.closed = true;
            stroke(points, &style, &mut out);
        }
        None => {
            let cut = triangulate(points).into_iter();
            out.extend(cut.map(|p| ColorVertex::new(p, color)));
        }
    }
    DrawCommand::Triangles(out)
}

/// The `paint` table.
pub(crate) fn table(shared: &Rc<Shared>) -> mlua::Result<Table> {
    let lua = &shared.lua;
    let t = lua.create_table()?;

    type LineArgs = (Vector, Vector, Option<Value>, Option<f32>);
    let s = shared.clone();
    t.raw_set(
        "line",
        lua.create_function(move |lua, (from, to, color, width): LineArgs| {
            let color = paint_color(lua, "line", color)?;
            let mut out = Vec::new();
            let style = Stroke::new(width.unwrap_or(1.0), color);
            stroke(&[vec(from), vec(to)], &style, &mut out);
            push(&s, lua, "line", DrawCommand::Triangles(out))
        })?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "polyline",
        lua.create_function(
            move |lua, (list, color, opts): (Table, Option<Value>, Option<Table>)| {
                let call = "polyline";
                let list = points(lua, call, &list)?;
                let mut style = Stroke::new(1.0, paint_color(lua, call, color)?);
                if let Some(o) = opts {
                    let number = |key: &str| o.get::<Option<f32>>(key);
                    style.width = number("width")?.unwrap_or(1.0);
                    style.end_width = number("end_width")?.unwrap_or(style.width);
                    if let end @ Some(_) = o.get::<Option<Value>>("end_color")? {
                        style.end_color = paint_color(lua, call, end)?;
                    }
                    style.closed = o.get::<Option<bool>>("closed")?.unwrap_or(false);
                    style.joint =
                        named(lua, call, &o, "joint", &LineJoint::NAMES)?.unwrap_or_default();
                    style.cap = named(lua, call, &o, "cap", &LineCap::NAMES)?.unwrap_or_default();
                    style.dash = number("dash")?.unwrap_or(0.0);
                    style.gap = number("gap")?.unwrap_or(style.dash);
                    style.dash_offset = number("dash_offset")?.unwrap_or(0.0);
                }
                let mut out = Vec::new();
                stroke(&list, &style, &mut out);
                push(&s, lua, call, DrawCommand::Triangles(out))
            },
        )?,
    )?;

    type RectArgs = (Vector, Vector, Option<Value>, Option<f32>);
    let s = shared.clone();
    t.raw_set(
        "rect",
        lua.create_function(move |lua, (center, size, color, outline): RectArgs| {
            let color = paint_color(lua, "rect", color)?;
            let (center, size) = (vec(center), vec(size).abs());
            let corner = center - size / 2.0;
            let rect = Rect::new(corner.x, corner.y, size.x, size.y);
            push(&s, lua, "rect", shape(&corners(rect), color, outline))
        })?,
    )?;

    type CircleArgs = (Vector, f32, Option<Value>, Option<f32>);
    let s = shared.clone();
    t.raw_set(
        "circle",
        lua.create_function(move |lua, (center, radius, color, outline): CircleArgs| {
            let command = DrawCommand::Circle {
                center: vec(center),
                radius,
                color: paint_color(lua, "circle", color)?,
                outline,
            };
            push(&s, lua, "circle", command)
        })?,
    )?;

    type ArcArgs = (Vector, f32, f32, f32, Option<Value>, Option<f32>);
    let s = shared.clone();
    t.raw_set(
        "arc",
        lua.create_function(
            move |lua, (center, radius, from, to, color, width): ArcArgs| {
                let command = DrawCommand::Arc {
                    center: vec(center),
                    radius,
                    start: from,
                    sweep: to - from,
                    width: width.unwrap_or(1.0),
                    color: paint_color(lua, "arc", color)?,
                };
                push(&s, lua, "arc", command)
            },
        )?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "polygon",
        lua.create_function(
            move |lua, (list, color, outline): (Table, Option<Value>, Option<f32>)| {
                let list = points(lua, "polygon", &list)?;
                let color = paint_color(lua, "polygon", color)?;
                push(&s, lua, "polygon", shape(&list, color, outline))
            },
        )?,
    )?;

    type TextArgs = (Value, Vector, Option<Value>, Option<Table>);
    let s = shared.clone();
    t.raw_set(
        "text",
        lua.create_function(move |lua, (text, pos, color, opts): TextArgs| {
            let text = match &text {
                Value::String(t) => t.to_string_lossy(),
                Value::Integer(n) => n.to_string(),
                Value::Number(n) => n.to_string(),
                other => {
                    let why = format!("the text is a {}", other.type_name());
                    return Err(err(lua, "text", why));
                }
            };
            let (mut size, mut align, mut font) = (16.0, TextAlign::Left, None);
            if let Some(o) = opts {
                size = o.get::<Option<f32>>("size")?.unwrap_or(size);
                align = named(lua, "text", &o, "align", &TextAlign::NAMES)?.unwrap_or_default();
                if let Some(path) = o.get::<Option<String>>("font")?
                    && !path.is_empty()
                {
                    font = Some(load_font(&s, lua, &path)?);
                }
            }
            let color = paint_color(lua, "text", color)?;
            let mut pos = vec(pos);
            let step = ember_servers::bitmap_font::drawn_size(font, size) * 1.25;
            for line in text.split('\n') {
                let command = DrawCommand::Text {
                    text: line.to_string(),
                    pos,
                    size,
                    align,
                    font,
                    color,
                };
                push(&s, lua, "text", command)?;
                pos.y += step;
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "picture",
        lua.create_function(
            move |lua, (path, center, opts): (String, Vector, Option<Table>)| {
                picture(&s, lua, &path, vec(center), opts)
            },
        )?,
    )?;

    type PlaceArgs = (Option<Vector>, Option<f32>, Option<Value>);
    let s = shared.clone();
    t.raw_set(
        "place",
        lua.create_function(move |lua, (pos, rotation, scale): PlaceArgs| {
            let scale = match scale {
                None | Some(Value::Nil) => Vec2::ONE,
                Some(Value::Vector(v)) => vec(v),
                Some(Value::Number(n)) => Vec2::splat(n as f32),
                Some(Value::Integer(n)) => Vec2::splat(n as f32),
                Some(_) => return Err(err(lua, "place", "the scale is a number or a vector")),
            };
            let place = Affine2::from_scale_angle_translation(
                scale,
                rotation.unwrap_or(0.0),
                pos.map_or(Vec2::ZERO, vec),
            );
            push(&s, lua, "place", DrawCommand::Place(place))
        })?,
    )?;

    let s = shared.clone();
    t.raw_set(
        "size",
        lua.create_function(move |_, ()| {
            s.with_ctx(|_, frame| {
                // SAFETY: the running frame's node, lent by `LuaHost::run`;
                // the borrow ends here.
                let bounds = unsafe { &*frame.node }.local_bounds();
                bounds.map_or(Vector::zero(), |r| Vector::new(r.w, r.h, 0.0))
            })
        })?,
    )?;
    Ok(t)
}

fn load_font(shared: &Shared, lua: &Lua, path: &str) -> mlua::Result<ember_servers::FontId> {
    if let Some(font) = shared.painted.borrow().fonts.get(path) {
        return Ok(font.get().id);
    }
    let font = shared.with_ctx(|ctx, _| {
        let assets = ctx.assets().ok_or("the game has no files")?;
        assets.font(path, ctx.render()).map_err(|e| e.to_string())
    })?;
    let font = font.map_err(|e| err(lua, "text", format!("{path}: {e}")))?;
    let id = font.get().id;
    let mut painted = shared.painted.borrow_mut();
    painted.fonts.insert(path.to_string(), font);
    Ok(id)
}

fn load_picture(shared: &Shared, lua: &Lua, path: &str) -> mlua::Result<Texture> {
    if let Some(picture) = shared.painted.borrow().pictures.get(path) {
        return Ok(picture.get().clone());
    }
    let picture = shared.with_ctx(|ctx, _| {
        let assets = ctx.assets().ok_or("the game has no files")?;
        assets
            .texture(path, ctx.render())
            .map_err(|e| e.to_string())
    })?;
    let picture = picture.map_err(|e| err(lua, "picture", format!("{path}: {e}")))?;
    let texture = picture.get().clone();
    let mut painted = shared.painted.borrow_mut();
    painted.pictures.insert(path.to_string(), picture);
    Ok(texture)
}

fn picture(
    shared: &Shared,
    lua: &Lua,
    path: &str,
    center: Vec2,
    opts: Option<Table>,
) -> mlua::Result<()> {
    let call = "picture";
    let texture = load_picture(shared, lua, path)?;
    let whole = Vec2::new(texture.width as f32, texture.height as f32);
    let (mut from, mut part) = (Vec2::ZERO, whole);
    let (mut size, mut color) = (None, Color::WHITE);
    let (mut flip_h, mut flip_v) = (false, false);
    if let Some(o) = opts {
        let vector = |key: &str| Ok::<_, mlua::Error>(o.get::<Option<Vector>>(key)?.map(vec));
        from = vector("region_position")?.unwrap_or(from);
        part = vector("region_size")?.unwrap_or(part);
        size = vector("size")?;
        color = paint_color(lua, call, o.get("color")?)?;
        flip_h = o.get::<Option<bool>>("flip_h")?.unwrap_or(false);
        flip_v = o.get::<Option<bool>>("flip_v")?.unwrap_or(false);
        let names = ["Linear", "Nearest"];
        if let Some(filter) = named::<TextureFilter>(lua, call, &o, "filter", &names)? {
            shared.with_ctx(|ctx, _| ctx.render().set_texture_filter(texture.id, filter))?;
        }
    }
    let size = size.unwrap_or(part);
    let corner = center - size / 2.0;
    let mut region = Rect::new(from.x, from.y, part.x, part.y);
    if flip_h {
        region.x += region.w;
        region.w = -region.w;
    }
    if flip_v {
        region.y += region.h;
        region.h = -region.h;
    }
    let command = DrawCommand::Picture {
        texture: texture.id,
        rect: Rect::new(corner.x, corner.y, size.x, size.y),
        region: Some(region),
        color,
    };
    push(shared, lua, call, command)
}
