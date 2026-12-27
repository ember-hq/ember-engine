//! `NinePatch`: a 9-slice sprite (v0.5 E1). A box of any size from a
//! small picture: its corners stay as drawn, its edges and middle
//! stretch (or tile) to fill.

use super::canvas::{canvas_item, tint};
use crate::{DrawContext, Node, NodeContext};
use ember_assets::{Handle, Texture};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Variant, VariantValue};
use ember_macros::Node;
use ember_servers::{RenderingServer, TextureFilter, TextureId};
use glam::Vec2;

/// How far in from each side of a picture its corners reach, in
/// texture pixels: what a 9-slice keeps as drawn.
///
/// As a value it is a text `"left, top, right, bottom"` (or one number
/// for all four sides); a script may also give a number or a table of
/// four.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SliceMargins {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SliceMargins {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn all(m: f32) -> Self {
        Self::new(m, m, m, m)
    }

    fn from_numbers(n: &[f32]) -> Option<Self> {
        let ok = |v: &f32| v.is_finite() && *v >= 0.0;
        match n {
            [m] if ok(m) => Some(Self::all(*m)),
            [l, t, r, b] if [l, t, r, b].into_iter().all(ok) => Some(Self::new(*l, *t, *r, *b)),
            _ => None,
        }
    }
}

/// An Aseprite slice's nine-patch centre (`Sprite`/`AnimatedSprite`'s
/// `slice_nine_patch`) as margins.
impl From<ember_assets::NinePatch> for SliceMargins {
    fn from(n: ember_assets::NinePatch) -> Self {
        Self::new(n.left as f32, n.top as f32, n.right as f32, n.bottom as f32)
    }
}

impl VariantValue for SliceMargins {
    fn to_variant(&self) -> Variant {
        let n = |v: f32| {
            if v.fract() == 0.0 {
                format!("{}", v as i64)
            } else {
                format!("{v}")
            }
        };
        Variant::String(format!(
            "{}, {}, {}, {}",
            n(self.left),
            n(self.top),
            n(self.right),
            n(self.bottom)
        ))
    }

    fn from_variant(v: &Variant) -> Option<Self> {
        match v {
            Variant::String(s) => {
                let parts: Option<Vec<f32>> =
                    s.split(',').map(|p| p.trim().parse::<f32>().ok()).collect();
                Self::from_numbers(&parts?)
            }
            Variant::Int(i) => Self::from_numbers(&[*i as f32]),
            Variant::Float(f) => Self::from_numbers(&[*f as f32]),
            Variant::Array(items) => {
                let parts: Option<Vec<f32>> = items
                    .iter()
                    .map(|i| match i {
                        Variant::Int(i) => Some(*i as f32),
                        Variant::Float(f) => Some(*f as f32),
                        _ => None,
                    })
                    .collect();
                Self::from_numbers(&parts?)
            }
            _ => None,
        }
    }
}

/// How a 9-slice fills its edges and middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliceFill {
    /// One piece, stretched to the size.
    #[default]
    Stretch,
    /// The piece repeated as drawn; the last copy is cut.
    Tile,
}

impl SliceFill {
    pub const NAMES: [&'static str; 2] = ["Stretch", "Tile"];
}

impl VariantValue for SliceFill {
    fn to_variant(&self) -> Variant {
        Variant::String(Self::NAMES[*self as usize].into())
    }

    fn from_variant(v: &Variant) -> Option<Self> {
        match v.as_str()? {
            "Stretch" | "stretch" => Some(Self::Stretch),
            "Tile" | "tile" => Some(Self::Tile),
            _ => None,
        }
    }
}

/// The pieces of a 9-slice: `src` (a picture's region) cut by `margins`
/// and laid over `dst`, as (where it goes, where in the picture). The
/// corners keep their size; when `dst` is smaller than two corners they
/// shrink, in proportion, to meet. Edges and the middle `fill`. Empty
/// pieces are left out, and `center` off leaves out the middle.
pub fn nine_slices(
    dst: Rect,
    src: Rect,
    margins: SliceMargins,
    fill: SliceFill,
    center: bool,
) -> Vec<(Rect, Rect)> {
    let mut out = Vec::with_capacity(9);
    if dst.w <= 0.0 || dst.h <= 0.0 || src.w <= 0.0 || src.h <= 0.0 {
        return out;
    }
    // Margins no wider than the picture, and drawn no wider than the box.
    let fit = |a: f32, b: f32, room: f32| {
        let (a, b) = (a.max(0.0), b.max(0.0));
        if a + b > room && a + b > 0.0 {
            let k = room / (a + b);
            (a * k, b * k)
        } else {
            (a, b)
        }
    };
    let (sl, sr) = fit(margins.left, margins.right, src.w);
    let (st, sb) = fit(margins.top, margins.bottom, src.h);
    let (dl, dr) = fit(sl, sr, dst.w);
    let (dt, db) = fit(st, sb, dst.h);
    let src_x = [src.x, src.x + sl, src.x + src.w - sr, src.x + src.w];
    let src_y = [src.y, src.y + st, src.y + src.h - sb, src.y + src.h];
    let dst_x = [dst.x, dst.x + dl, dst.x + dst.w - dr, dst.x + dst.w];
    let dst_y = [dst.y, dst.y + dt, dst.y + dst.h - db, dst.y + dst.h];
    for row in 0..3 {
        for col in 0..3 {
            if row == 1 && col == 1 && !center {
                continue;
            }
            let d = Rect::new(
                dst_x[col],
                dst_y[row],
                dst_x[col + 1] - dst_x[col],
                dst_y[row + 1] - dst_y[row],
            );
            let s = Rect::new(
                src_x[col],
                src_y[row],
                src_x[col + 1] - src_x[col],
                src_y[row + 1] - src_y[row],
            );
            if d.w <= 0.0 || d.h <= 0.0 || s.w <= 0.0 || s.h <= 0.0 {
                continue;
            }
            // Corners are never tiled; a corner squeezed smaller is.
            let tile_x = fill == SliceFill::Tile && col == 1;
            let tile_y = fill == SliceFill::Tile && row == 1;
            if !tile_x && !tile_y {
                out.push((d, s));
                continue;
            }
            tile(&mut out, d, s, tile_x, tile_y);
        }
    }
    out
}

/// `s` repeated over `d` along x and/or y, at its own size; the last
/// copy is cut in `d` and in `s` alike.
fn tile(out: &mut Vec<(Rect, Rect)>, d: Rect, s: Rect, along_x: bool, along_y: bool) {
    let step_w = if along_x { s.w } else { d.w };
    let step_h = if along_y { s.h } else { d.h };
    let mut y = 0.0;
    while y < d.h - 1e-4 {
        let h = step_h.min(d.h - y);
        let sh = if along_y { h } else { s.h };
        let mut x = 0.0;
        while x < d.w - 1e-4 {
            let w = step_w.min(d.w - x);
            let sw = if along_x { w } else { s.w };
            out.push((
                Rect::new(d.x + x, d.y + y, w, h),
                Rect::new(s.x, s.y, sw, sh),
            ));
            x += step_w;
        }
        y += step_h;
    }
}

/// Draw the 9-slice of `texture`'s region `src` over `dst`.
pub fn draw_nine_slices(
    r: &mut dyn RenderingServer,
    texture: TextureId,
    dst: Rect,
    src: Rect,
    margins: SliceMargins,
    fill: SliceFill,
    tint: Color,
) {
    for (d, s) in nine_slices(dst, src, margins, fill, true) {
        r.draw_sprite(texture, d, Some(s), tint);
    }
}

/// A box of any size drawn from a picture cut in nine (a 9-slice): its
/// four corners stay as drawn, its edges and middle stretch, or tile, to
/// fill `size`. A panel, a speech bubble, a frame, a health bar's back.
///
/// - `texture`: the picture, loaded in `ready` through the loop's
///   `AssetServer`; a game without one calls [`Self::set_texture`].
/// - `region_position` / `region_size`: the part of the picture used
///   (one frame of a sheet); a zero size uses the whole picture.
/// - `margins`: how far in from each side the corners reach, in texture
///   pixels (`"left, top, right, bottom"`).
/// - `size`: the box drawn, in pixels; `centered` puts its middle on the
///   node (else its top-left).
/// - `fill`: `Stretch` or `Tile` the edges and the middle;
///   `draw_center` off draws only the frame.
/// - `modulate` tints it; `filter` `Nearest` keeps pixel art sharp.
#[derive(Node, Debug, Clone)]
#[class_name = "NinePatch"]
pub struct NinePatch {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The picture it is cut from: an image file from the project.
    #[export]
    pub texture: String,
    /// The top-left of the part of the picture to use, in texture pixels.
    #[export]
    pub region_position: Vec2,
    /// How much of the picture to use, in texture pixels. (0, 0) uses all of
    /// it.
    #[export]
    pub region_size: Vec2,
    /// How far in from each side the corners reach, in texture pixels: left,
    /// top, right, bottom. The corners stay as drawn; the rest fills.
    #[export]
    pub margins: SliceMargins,
    /// The size of the box it draws, in pixels.
    #[export]
    pub size: Vec2,
    /// On: the box is centred on the node. Off: its top-left corner is there.
    #[export]
    pub centered: bool,
    /// Stretch: the edges and the middle are stretched to fill. Tile: they
    /// repeat as drawn.
    #[export(enum = "Stretch,Tile")]
    pub fill: SliceFill,
    /// Off: the middle is left empty, only the frame is drawn.
    #[export]
    pub draw_center: bool,
    /// Tints the picture: white keeps its colours, and its alpha fades it.
    #[export]
    pub modulate: Color,
    /// Nearest keeps pixel art sharp when it grows. Linear smooths it.
    #[export(enum = "Linear,Nearest")]
    pub filter: TextureFilter,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    loaded: Option<(TextureId, Vec2)>,
    handle: Option<Handle<Texture>>,
    /// The `texture` path `loaded` came from (empty after `set_texture`).
    loaded_path: String,
}

impl Default for NinePatch {
    fn default() -> Self {
        Self {
            name: "NinePatch".into(),
            transform: Transform2D::IDENTITY,
            texture: String::new(),
            region_position: Vec2::ZERO,
            region_size: Vec2::ZERO,
            margins: SliceMargins::all(4.0),
            size: Vec2::new(64.0, 32.0),
            centered: true,
            fill: SliceFill::Stretch,
            draw_center: true,
            modulate: Color::WHITE,
            filter: TextureFilter::Nearest,
            visible: true,
            z: 0.0,
            loaded: None,
            handle: None,
            loaded_path: String::new(),
        }
    }
}

impl NinePatch {
    /// A 9-slice of the picture at `path` (loaded in `ready`).
    pub fn new(path: &str) -> Self {
        Self {
            texture: path.into(),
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

    pub fn sized(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    pub fn with_margins(mut self, margins: SliceMargins) -> Self {
        self.margins = margins;
        self
    }

    /// Builder: [`Self::set_texture`].
    pub fn with_texture(mut self, id: TextureId, size: Vec2) -> Self {
        self.set_texture(id, size);
        self
    }

    /// Use a loaded texture of `size` pixels.
    pub fn set_texture(&mut self, id: TextureId, size: Vec2) {
        self.loaded = Some((id, size));
    }

    /// The loaded texture and its size, if any.
    pub fn loaded_texture(&self) -> Option<(TextureId, Vec2)> {
        self.loaded
    }

    /// The texture pixels it is cut from: the region, or the whole
    /// texture.
    pub fn source(&self) -> Option<Rect> {
        let (_, size) = self.loaded?;
        if self.region_size.x > 0.0 && self.region_size.y > 0.0 {
            let (p, s) = (self.region_position, self.region_size);
            Some(Rect::new(p.x, p.y, s.x, s.y))
        } else {
            Some(Rect::new(0.0, 0.0, size.x, size.y))
        }
    }

    /// The box drawn, in the node's own space.
    pub fn local_rect(&self) -> Rect {
        let size = self.size.max(Vec2::ZERO);
        let corner = if self.centered {
            -size / 2.0
        } else {
            Vec2::ZERO
        };
        Rect::new(corner.x, corner.y, size.x, size.y)
    }

    /// The pieces drawn: (where, where in the texture). None without a
    /// texture.
    pub fn pieces(&self) -> Vec<(Rect, Rect)> {
        let Some(src) = self.source() else {
            return Vec::new();
        };
        nine_slices(
            self.local_rect(),
            src,
            self.margins,
            self.fill,
            self.draw_center,
        )
    }

    /// The file was saved again and reloaded: the texture is a new one.
    pub fn follow_texture_reload(&mut self, render: &mut dyn RenderingServer) {
        if let (Some(handle), Some((id, _))) = (&self.handle, self.loaded)
            && let Some(now) = super::reloaded_texture(render, handle, id, self.filter)
        {
            self.loaded = Some(now);
        }
    }
}

impl Node for NinePatch {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn local_bounds(&self) -> Option<Rect> {
        Some(self.local_rect())
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        let set_by_game = self.loaded.is_some() && self.loaded_path.is_empty();
        if set_by_game || self.texture == self.loaded_path {
            return;
        }
        let path = self.texture.clone();
        self.loaded_path = path.clone();
        self.loaded = None;
        self.handle = None;
        if path.is_empty() {
            return;
        }
        if let Some(handle) = super::load_texture(ctx, &self.name, &path, self.filter) {
            let t = handle.get().clone();
            self.loaded = Some((t.id, Vec2::new(t.width as f32, t.height as f32)));
            self.handle = Some(handle);
        }
    }

    /// A `texture` changed while the game runs is loaded here.
    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        if self.texture != self.loaded_path {
            self.ready(ctx);
        }
        self.follow_texture_reload(ctx.render());
    }

    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.process(0.0, ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let Some((texture, _)) = self.loaded else {
            return;
        };
        let color = tint(Color::WHITE, self.modulate);
        let r = ctx.render();
        for (dst, src) in self.pieces() {
            r.draw_sprite(texture, dst, Some(src), color);
        }
    }
}

canvas_item!(NinePatch, modulate);

#[cfg(test)]
mod tests {
    use super::*;

    const M: SliceMargins = SliceMargins::all(4.0);

    #[test]
    fn nine_pieces_keep_their_corners_and_stretch_the_rest() {
        let p = nine_slices(
            Rect::new(0.0, 0.0, 40.0, 20.0),
            Rect::new(0.0, 0.0, 12.0, 12.0),
            M,
            SliceFill::Stretch,
            true,
        );
        assert_eq!(p.len(), 9);
        assert_eq!(
            p[0],
            (Rect::new(0.0, 0.0, 4.0, 4.0), Rect::new(0.0, 0.0, 4.0, 4.0))
        );
        // The top edge: 32 wide from 4 texture pixels.
        assert_eq!(
            p[1],
            (
                Rect::new(4.0, 0.0, 32.0, 4.0),
                Rect::new(4.0, 0.0, 4.0, 4.0)
            )
        );
        assert_eq!(
            p[4],
            (
                Rect::new(4.0, 4.0, 32.0, 12.0),
                Rect::new(4.0, 4.0, 4.0, 4.0)
            )
        );
        assert_eq!(
            p[8],
            (
                Rect::new(36.0, 16.0, 4.0, 4.0),
                Rect::new(8.0, 8.0, 4.0, 4.0)
            )
        );
        let frame = nine_slices(
            Rect::new(0.0, 0.0, 40.0, 20.0),
            Rect::new(0.0, 0.0, 12.0, 12.0),
            M,
            SliceFill::Stretch,
            false,
        );
        assert_eq!(frame.len(), 8, "no middle");
    }

    #[test]
    fn a_box_smaller_than_its_corners_shrinks_them_to_meet() {
        let p = nine_slices(
            Rect::new(0.0, 0.0, 6.0, 20.0),
            Rect::new(0.0, 0.0, 12.0, 12.0),
            M,
            SliceFill::Stretch,
            true,
        );
        // Left and right corners 3 wide each, no middle column.
        assert_eq!(p.len(), 6);
        assert_eq!(p[0].0, Rect::new(0.0, 0.0, 3.0, 4.0));
        assert_eq!(p[1].0, Rect::new(3.0, 0.0, 3.0, 4.0));
    }

    #[test]
    fn tiles_repeat_and_cut_the_last_copy() {
        let p = nine_slices(
            Rect::new(0.0, 0.0, 18.0, 8.0),
            Rect::new(0.0, 0.0, 12.0, 8.0),
            M,
            SliceFill::Tile,
            true,
        );
        // Top row: corner, the 4 px edge 2.5 times (4, 4, 2), corner.
        let top: Vec<_> = p.iter().filter(|(d, _)| d.y == 0.0).collect();
        assert_eq!(top.len(), 5);
        assert_eq!(top[3].0, Rect::new(12.0, 0.0, 2.0, 4.0));
        assert_eq!(top[3].1, Rect::new(4.0, 0.0, 2.0, 4.0));
    }

    #[test]
    fn margins_read_as_text_numbers_or_tables() {
        let m = SliceMargins::new(1.0, 2.0, 3.5, 4.0);
        assert_eq!(m.to_variant(), Variant::String("1, 2, 3.5, 4".into()));
        assert_eq!(SliceMargins::from_variant(&m.to_variant()), Some(m));
        assert_eq!(
            SliceMargins::from_variant(&Variant::String("6".into())),
            Some(SliceMargins::all(6.0))
        );
        assert_eq!(
            SliceMargins::from_variant(&Variant::Int(3)),
            Some(SliceMargins::all(3.0))
        );
        let table = Variant::Array(vec![
            Variant::Int(1),
            Variant::Float(2.0),
            Variant::Int(3),
            Variant::Int(4),
        ]);
        assert_eq!(
            SliceMargins::from_variant(&table),
            Some(SliceMargins::new(1.0, 2.0, 3.0, 4.0))
        );
        assert_eq!(
            SliceMargins::from_variant(&Variant::String("1, 2".into())),
            None
        );
        assert_eq!(
            SliceMargins::from_variant(&Variant::String("-1".into())),
            None
        );
    }
}
