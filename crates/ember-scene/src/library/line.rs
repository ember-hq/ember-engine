//! `Line2D` and `Polygon2D`: a line and a filled shape through points
//! (ADR-166).

use super::canvas::canvas_item;
use crate::material::{MaterialParams, MaterialRef, MaterialSlot, Shading};
use crate::strokes::{LineCap, LineJoint, Stroke, stroke, triangulate};
use crate::{DrawContext, Node, NodeContext};
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::{BlendMode, ColorVertex, Light, Outlines};
use glam::{Affine2, Vec2};
use std::sync::{Arc, Mutex, PoisonError};

/// The box around `points`, `margin` bigger on each side.
fn bounds(points: &[Vec2], margin: f32) -> Option<Rect> {
    let first = *points.first()?;
    let (lo, hi) = points
        .iter()
        .fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let (lo, size) = (lo - margin, hi - lo + 2.0 * margin);
    Some(Rect::new(lo.x, lo.y, size.x, size.y))
}

/// Triangles worked out from `K`, kept until it changes: `draw` has only
/// `&self`.
#[derive(Debug)]
struct Kept<K>(Mutex<Option<(K, Arc<[ColorVertex]>)>>);

impl<K> Default for Kept<K> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

/// A copy works them out again.
impl<K> Clone for Kept<K> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<K: PartialEq> Kept<K> {
    fn get(&self, key: K, make: impl FnOnce(&K) -> Vec<ColorVertex>) -> Arc<[ColorVertex]> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &*kept {
            Some((k, made)) if *k == key => made.clone(),
            _ => {
                let made: Arc<[ColorVertex]> = make(&key).into();
                *kept = Some((key, made.clone()));
                made
            }
        }
    }
}

/// A line through `points`, in its own space: a rope, a trail, a road, a
/// graph. Its width and colour go evenly to `end_width` and `end_color`.
#[derive(Node, Debug, Clone)]
#[class_name = "Line2D"]
pub struct Line2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The points it goes through, in the node's own space.
    #[export]
    pub points: Vec<Vec2>,
    /// On: it goes from the last point back to the first.
    #[export]
    pub closed: bool,
    /// How wide it is, in pixels.
    #[export]
    pub width: f32,
    /// How wide it is at its end. Below 0: as at its start.
    #[export]
    pub end_width: f32,
    /// The line's colour.
    #[export]
    pub color: Color,
    /// On: the colour goes to end_color along the line.
    #[export]
    pub gradient: bool,
    /// The colour at its end, when gradient is on.
    #[export]
    pub end_color: Color,
    /// How it turns a corner: pointed, cut flat or round.
    #[export(enum = "Sharp,Bevel,Round")]
    pub joint: LineJoint,
    /// How it ends: at the point, half its width past it, or round.
    #[export(enum = "Flat,Square,Round")]
    pub cap: LineCap,
    /// How long each dash is, in pixels. 0: a whole line.
    #[export]
    pub dash: f32,
    /// How long the space between two dashes is, in pixels.
    #[export]
    pub gap: f32,
    /// Moves the dashes along the line: change it over time for marching
    /// ants.
    #[export]
    pub dash_offset: f32,
    #[export(enum = "Alpha,Add,Multiply,Screen")]
    pub blend: BlendMode,
    /// The shader it is drawn through: a built-in (outline, flash, dissolve,
    /// water, crt, palette_swap) or a project .eshader file. Empty: none.
    #[export]
    pub material: String,
    /// The values the scene gives the shader's parameters, by name. The others
    /// keep the shader's defaults.
    #[export]
    pub material_params: MaterialParams,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    material_slot: MaterialSlot,
    kept: Kept<(Vec<Vec2>, Stroke)>,
}

impl Default for Line2D {
    fn default() -> Self {
        Self {
            name: "Line2D".into(),
            transform: Transform2D::IDENTITY,
            points: vec![Vec2::new(-32.0, 0.0), Vec2::new(32.0, 0.0)],
            closed: false,
            width: 4.0,
            end_width: -1.0,
            color: Color::WHITE,
            gradient: false,
            end_color: Color::WHITE,
            joint: LineJoint::Sharp,
            cap: LineCap::Flat,
            dash: 0.0,
            gap: 8.0,
            dash_offset: 0.0,
            blend: BlendMode::Alpha,
            material: String::new(),
            material_params: MaterialParams::default(),
            visible: true,
            z: 0.0,
            material_slot: MaterialSlot::default(),
            kept: Kept::default(),
        }
    }
}

impl Line2D {
    /// A line through `points`, `width` wide.
    pub fn new(points: impl Into<Vec<Vec2>>, width: f32, color: Color) -> Self {
        Self {
            points: points.into(),
            width,
            color,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    fn style(&self) -> Stroke {
        let mut s = Stroke::new(self.width, self.color);
        if self.end_width >= 0.0 {
            s.end_width = self.end_width;
        }
        if self.gradient {
            s.end_color = self.end_color;
        }
        s.joint = self.joint;
        s.cap = self.cap;
        s.closed = self.closed;
        s.dash = self.dash;
        s.gap = self.gap;
        s.dash_offset = self.dash_offset;
        s
    }

    /// Its box in its own space; `None` without points.
    pub fn local_rect(&self) -> Option<Rect> {
        bounds(&self.points, self.width.max(self.end_width).max(0.0) / 2.0)
    }
}

impl Node for Line2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            shading: Shading::Layer(self.local_rect()),
        })
    }

    fn material_params_mut(&mut self) -> Option<&mut MaterialParams> {
        Some(&mut self.material_params)
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn local_bounds(&self) -> Option<Rect> {
        self.local_rect()
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let key = (self.points.clone(), self.style());
        let triangles = self.kept.get(key, |(points, style)| {
            let mut out = Vec::new();
            stroke(points, style, &mut out);
            out
        });
        if !triangles.is_empty() {
            ctx.render().draw_triangles(&triangles);
        }
    }
}

canvas_item!(Line2D, color);

/// What a `Polygon2D`'s triangles are made from: its points, colour,
/// outline colour and outline width.
type Filled = (Vec<Vec2>, Color, Color, f32);

/// The shape between `points`, in its own space, filled with `color` and
/// with an outline `outline_width` wide. It may bend inwards, but not
/// cross itself.
#[derive(Node, Debug, Clone)]
#[class_name = "Polygon2D"]
pub struct Polygon2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// Its corners in order, in the node's own space.
    #[export]
    pub points: Vec<Vec2>,
    /// What it is filled with. Clear: only the outline.
    #[export]
    pub color: Color,
    /// How wide the outline is, in pixels, half of it outside. 0: none.
    #[export]
    pub outline_width: f32,
    /// The outline's colour.
    #[export]
    pub outline_color: Color,
    #[export(enum = "Alpha,Add,Multiply,Screen")]
    pub blend: BlendMode,
    /// The shader it is drawn through: a built-in (outline, flash, dissolve,
    /// water, crt, palette_swap) or a project .eshader file. Empty: none.
    #[export]
    pub material: String,
    /// The values the scene gives the shader's parameters, by name. The others
    /// keep the shader's defaults.
    #[export]
    pub material_params: MaterialParams,
    /// On: it stops the light of a Light2D whose shadows are on.
    #[export]
    pub casts_shadow: bool,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    material_slot: MaterialSlot,
    kept: Kept<Filled>,
}

impl Default for Polygon2D {
    fn default() -> Self {
        Self {
            name: "Polygon2D".into(),
            transform: Transform2D::IDENTITY,
            points: vec![
                Vec2::new(0.0, -24.0),
                Vec2::new(28.0, 20.0),
                Vec2::new(-28.0, 20.0),
            ],
            color: Color::WHITE,
            outline_width: 0.0,
            outline_color: Color::BLACK,
            blend: BlendMode::Alpha,
            material: String::new(),
            material_params: MaterialParams::default(),
            casts_shadow: false,
            visible: true,
            z: 0.0,
            material_slot: MaterialSlot::default(),
            kept: Kept::default(),
        }
    }
}

impl Polygon2D {
    /// The shape between `points`, filled.
    pub fn new(points: impl Into<Vec<Vec2>>, color: Color) -> Self {
        Self {
            points: points.into(),
            color,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Its box in its own space; `None` without points.
    pub fn local_rect(&self) -> Option<Rect> {
        bounds(&self.points, self.outline_width.max(0.0) / 2.0)
    }
}

impl Node for Polygon2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            shading: Shading::Layer(self.local_rect()),
        })
    }

    fn material_params_mut(&mut self) -> Option<&mut MaterialParams> {
        Some(&mut self.material_params)
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
    }

    fn blend(&self) -> BlendMode {
        self.blend
    }

    fn casts_shadow(&self) -> bool {
        self.casts_shadow && self.points.len() >= 3
    }

    fn occluders(&self, space: Affine2, light: &Light, out: &mut Outlines) {
        let corners: Vec<Vec2> = self
            .points
            .iter()
            .map(|p| space.transform_point2(*p))
            .collect();
        super::light::push_within(&corners, light.bounds(), out);
    }

    fn local_bounds(&self) -> Option<Rect> {
        self.local_rect()
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let key = (
            self.points.clone(),
            self.color,
            self.outline_color,
            self.outline_width,
        );
        let triangles = self.kept.get(key, |(points, color, line, width)| {
            let mut out = Vec::new();
            if color.a > 0.0 {
                let cut = triangulate(points).into_iter();
                out.extend(cut.map(|p| ColorVertex::new(p, *color)));
            }
            if *width > 0.0 && points.len() > 2 {
                let mut style = Stroke::new(*width, *line);
                style.closed = true;
                stroke(points, &style, &mut out);
            }
            out
        });
        if !triangles.is_empty() {
            ctx.render().draw_triangles(&triangles);
        }
    }
}

canvas_item!(Polygon2D, color);
