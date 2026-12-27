//! Pictures drawn true (v0.5, ADR-130): the Project card's preview, a
//! picture's own tab and the pictures in a note.
//!
//! A [`Picture`] is a PNG decoded once and drawn at any size: whole
//! times its pixels with nearest sampling (pixel art stays crisp), and
//! smaller from a chain of halved copies sampled smoothly (a 2400 px
//! sheet in a 300 px card does not shimmer). A [`PixelImage`] shows one
//! in a box: fitted (whole times when it fits) and centred, on a
//! checkerboard when it has see-through pixels; in a tab it zooms in
//! whole steps and pans.
//!
//! Textures are made when first drawn and given back by the owner
//! ([`Picture::release`]): a picture swapped out is released at the
//! next draw.

use super::atlas::editor_control;
use super::style;
use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_input::MouseButton;
use ember_servers::{RenderingServer, TextureFilter, TextureId};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::{Arc, Mutex};

/// A PNG's pixels as RGBA (grey, RGB, palette and 16-bit read too).
pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => px
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed PNG that did not expand".into()),
    };
    Image::from_rgba8(info.width, info.height, rgba).ok_or_else(|| "a PNG of a bad size".into())
}

/// `image` halved (each pixel the mean of up to 2 × 2, its colour
/// weighted by alpha so see-through pixels do not darken the edges).
pub fn halve(image: &Image) -> Image {
    let (w, h) = (image.width(), image.height());
    let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let src = image.as_bytes();
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            let mut n = 0;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = (x * 2 + dx, y * 2 + dy);
                if sx >= w || sy >= h {
                    continue;
                }
                let i = ((sy * w + sx) * 4) as usize;
                let a = u32::from(src[i + 3]);
                for c in 0..3 {
                    sum[c] += u32::from(src[i + c]) * a;
                }
                sum[3] += a;
                n += 1;
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..3 {
                if let Some(v) = (sum[c] + sum[3] / 2).checked_div(sum[3]) {
                    out[o + c] = v as u8;
                }
            }
            out[o + 3] = ((sum[3] + n / 2) / n.max(1)) as u8;
        }
    }
    Image::from_rgba8(nw, nh, out).unwrap_or_else(|| Image::new(1, 1))
}

/// Whether any pixel of `image` is not fully opaque.
pub fn has_alpha(image: &Image) -> bool {
    image
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] < 255)
}

/// The scale a picture `size` takes to fit `room`: whole times when it
/// fits once at least, else smaller.
pub fn fit_scale(size: Vec2, room: Vec2) -> f32 {
    if size.x <= 0.0 || size.y <= 0.0 || room.x <= 0.0 || room.y <= 0.0 {
        return 1.0;
    }
    let s = (room.x / size.x).min(room.y / size.y);
    if s >= 1.0 { s.floor() } else { s }
}

/// The zoom a step in (`dir` > 0) or out from `zoom` gives: halves
/// below 1 (1/2, 1/4…), whole steps to 8, then doubles up to 64.
pub fn zoom_step(zoom: f32, dir: i32) -> f32 {
    const LEVELS: [f32; 15] = [
        0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 16.0, 32.0, 64.0,
    ];
    if dir > 0 {
        LEVELS
            .iter()
            .copied()
            .find(|&l| l > zoom + 1e-4)
            .unwrap_or(64.0)
    } else {
        LEVELS
            .iter()
            .rev()
            .copied()
            .find(|&l| l < zoom - 1e-4)
            .unwrap_or(0.0625)
    }
}

/// The zoom as words: `3×`, `1:2` below one.
pub fn zoom_text(zoom: f32) -> String {
    if zoom >= 1.0 && (zoom - zoom.round()).abs() < 1e-3 {
        format!("{}×", zoom.round() as u32)
    } else if zoom < 1.0 && ((1.0 / zoom) - (1.0 / zoom).round()).abs() < 1e-3 {
        format!("1:{}", (1.0 / zoom).round() as u32)
    } else {
        format!("{:.0} %", zoom * 100.0)
    }
}

#[derive(Default)]
struct Textures {
    /// The picture whole, sampled nearest (drawn whole times bigger).
    nearest: Option<TextureId>,
    /// The picture and its halves, sampled smoothly (drawn smaller).
    levels: Vec<Option<TextureId>>,
}

/// A decoded picture and the textures it is drawn from.
pub struct Picture {
    pub image: Arc<Image>,
    pub alpha: bool,
    /// The halved copies, made when first needed: `chain[0]` is the
    /// picture itself.
    chain: Mutex<Vec<Arc<Image>>>,
    textures: Mutex<Textures>,
}

impl Picture {
    pub fn new(image: Image) -> Self {
        let alpha = has_alpha(&image);
        let image = Arc::new(image);
        Self {
            chain: Mutex::new(vec![image.clone()]),
            image,
            alpha,
            textures: Mutex::new(Textures::default()),
        }
    }

    /// The picture in the PNG file at `path`.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        decode_png(&bytes).map(Self::new)
    }

    pub fn size(&self) -> Vec2 {
        Vec2::new(self.image.width() as f32, self.image.height() as f32)
    }

    /// Halving `k` times (made now if not yet).
    fn level(&self, k: usize) -> Arc<Image> {
        let mut chain = self.chain.lock().unwrap_or_else(|e| e.into_inner());
        while chain.len() <= k {
            let next = halve(chain.last().map_or(&self.image, |i| i));
            chain.push(Arc::new(next));
        }
        chain[k].clone()
    }

    /// Draw it into `dst` (window units).
    pub fn draw(&self, render: &mut dyn RenderingServer, dst: Rect, tint: Color) {
        let size = self.size();
        if size.x <= 0.0 || dst.w <= 0.0 || dst.h <= 0.0 {
            return;
        }
        // The screen pixels it covers: the halving to draw from is the
        // smallest still as big.
        let shown = dst.w * render.pixel_density();
        let mut t = self.textures.lock().unwrap_or_else(|e| e.into_inner());
        let texture = if shown + 0.5 >= size.x {
            if t.nearest.is_none() {
                t.nearest = render.create_texture(&self.image).ok();
                if let Some(id) = t.nearest {
                    render.set_texture_filter(id, TextureFilter::Nearest);
                }
            }
            t.nearest
        } else {
            let mut k = 0;
            let mut w = size.x;
            while k < 12 && (w / 2.0).floor() >= shown && w > 1.0 {
                w = (w / 2.0).ceil();
                k += 1;
            }
            if t.levels.len() <= k {
                t.levels.resize(k + 1, None);
            }
            if t.levels[k].is_none() {
                let img = self.level(k);
                t.levels[k] = render.create_texture(&img).ok();
                if let Some(id) = t.levels[k] {
                    render.set_texture_filter(id, TextureFilter::Linear);
                }
            }
            t.levels[k]
        };
        if let Some(id) = texture {
            render.draw_sprite(id, dst, None, tint);
        }
    }

    /// Give its textures back (it may be drawn again: they are made
    /// anew).
    pub fn release(&self, render: &mut dyn RenderingServer) {
        let mut t = self.textures.lock().unwrap_or_else(|e| e.into_inner());
        for id in t
            .nearest
            .take()
            .into_iter()
            .chain(t.levels.drain(..).flatten())
        {
            render.destroy_texture(id);
        }
    }
}

fn grey(v: u8) -> Color {
    let v = f32::from(v) / 255.0;
    Color::rgb(v, v, v)
}

/// A shared [`Picture`] that compares by identity (for structs that
/// derive `PartialEq` and `Debug`).
#[derive(Clone)]
pub struct PictureRef(pub Arc<Picture>);

impl PartialEq for PictureRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for PictureRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.0.size();
        write!(f, "Picture({} × {})", s.x, s.y)
    }
}

/// The side of a checkerboard square, and of its texture.
const CHECK: u32 = 8;
const CHECK_TEX: u32 = 32 * CHECK;

/// A checkerboard's texture: squares of `CHECK` pixels in two greys.
fn checker_image(light: Color, dark: Color) -> Image {
    let mut img = Image::new(CHECK_TEX, CHECK_TEX);
    for y in 0..CHECK_TEX {
        for x in 0..CHECK_TEX {
            let c = if (x / CHECK + y / CHECK).is_multiple_of(2) {
                light
            } else {
                dark
            };
            img.set_pixel(x, y, c);
        }
    }
    img
}

/// A checkerboard over `rect`, from the texture `tex`, the squares
/// starting at `rect`'s top-left.
fn draw_checker(render: &mut dyn RenderingServer, tex: TextureId, rect: Rect) {
    let side = CHECK_TEX as f32;
    let mut y = 0.0;
    while y < rect.h {
        let h = (rect.h - y).min(side);
        let mut x = 0.0;
        while x < rect.w {
            let w = (rect.w - x).min(side);
            render.draw_sprite(
                tex,
                Rect::new(rect.x + x, rect.y + y, w, h),
                Some(Rect::new(0.0, 0.0, w, h)),
                Color::WHITE,
            );
            x += side;
        }
        y += side;
    }
}

#[derive(Default)]
struct ViewState {
    checker: Option<(TextureId, bool)>,
    /// Pictures swapped out, released at the next draw.
    retired: Vec<Arc<Picture>>,
    /// Where the picture was drawn last, and at what scale.
    drawn: Option<(Rect, f32)>,
    /// A drag's last pointer.
    drag: Option<Vec2>,
}

/// One picture in a box: fitted, or zoomed and panned (a tab's).
pub struct PixelImage {
    name: String,
    base: ControlBase,
    picture: Option<Arc<Picture>>,
    /// `None`: fitted (whole times when it fits); else the scale.
    pub zoom: Option<f32>,
    /// How far the picture's centre is from the box's, in window units.
    pub pan: Vec2,
    /// Room kept free round a fitted picture.
    pub pad: f32,
    /// The most a fitted picture is scaled up (a 2 px icon is not
    /// drawn as big as the box).
    pub max_scale: f32,
    /// The wheel and a drag zoom and pan it (a tab's view).
    pub interactive: bool,
    /// The pointer, set by the owner each frame (the wheel zooms there).
    pub pointer: Vec2,
    /// Wheel points not yet made a zoom step.
    wheel: f32,
    state: Mutex<ViewState>,
}

impl PixelImage {
    pub fn new() -> Self {
        Self {
            name: "PixelImage".into(),
            base: ControlBase::new(),
            picture: None,
            zoom: None,
            pan: Vec2::ZERO,
            pad: 0.0,
            max_scale: 64.0,
            interactive: false,
            pointer: Vec2::ZERO,
            wheel: 0.0,
            state: Mutex::new(ViewState::default()),
        }
    }

    pub fn with_pad(mut self, pad: f32) -> Self {
        self.pad = pad;
        self
    }

    pub fn with_max_scale(mut self, max: f32) -> Self {
        self.max_scale = max;
        self
    }

    pub fn interactive(mut self) -> Self {
        self.interactive = true;
        self
    }

    pub fn picture(&self) -> Option<&Arc<Picture>> {
        self.picture.as_ref()
    }

    /// Show `picture` (none: an empty box), fitted.
    pub fn set_picture(&mut self, picture: Option<Arc<Picture>>) {
        let same = match (&self.picture, &picture) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(old) = self.picture.take() {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retired
                .push(old);
        }
        self.picture = picture;
        self.zoom = None;
        self.pan = Vec2::ZERO;
    }

    /// The scale it is drawn at now (fitted: as last drawn).
    pub fn scale(&self) -> f32 {
        match self.zoom {
            Some(z) => z,
            None => self
                .state
                .lock()
                .map(|s| s.drawn.map_or(1.0, |d| d.1))
                .unwrap_or(1.0),
        }
    }

    /// Where the picture goes in `rect`, and its scale.
    pub fn placement(&self, rect: Rect) -> Option<(Rect, f32)> {
        let size = self.picture.as_ref()?.size();
        let room = Vec2::new(rect.w - 2.0 * self.pad, rect.h - 2.0 * self.pad);
        let scale = self
            .zoom
            .unwrap_or_else(|| fit_scale(size, room).min(self.max_scale));
        let drawn = (size * scale).round().max(Vec2::ONE);
        let centre = Vec2::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0) + self.pan;
        let at = (centre - drawn / 2.0).round();
        Some((Rect::new(at.x, at.y, drawn.x, drawn.y), scale))
    }

    /// Zoom to `zoom` keeping the picture's point under `at` (screen)
    /// still.
    pub fn zoom_at(&mut self, zoom: f32, at: Vec2) {
        let r = self.rect();
        let old = self.scale();
        let centre = Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        // The picture's centre moves so the point under `at` stays.
        let from_centre = at - (centre + self.pan);
        let k = if old > 0.0 { zoom / old } else { 1.0 };
        self.pan = (at - from_centre * k - centre).round();
        self.zoom = Some(zoom);
    }

    /// Zoom a step in or out round the box's centre.
    pub fn step(&mut self, dir: i32) {
        let r = self.rect();
        let z = zoom_step(self.scale(), dir);
        self.zoom_at(z, Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0));
    }

    /// Fitted again.
    pub fn fit(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
    }
}

impl Default for PixelImage {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(PixelImage, "EditorPixelImage");

impl Control for PixelImage {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    /// Never the picture's size: the box decides.
    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        self.min_size()
    }

    fn wants_mouse(&self) -> bool {
        self.interactive
    }

    fn cursor(&self) -> ember_core::CursorIcon {
        if self.interactive && self.picture.is_some() {
            ember_core::CursorIcon::Move
        } else {
            ember_core::CursorIcon::Default
        }
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if self.interactive && button == MouseButton::Left {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).drag = Some(pos);
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        if !self.interactive {
            return;
        }
        let last = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.drag.replace(pos)
        };
        if let Some(last) = last {
            if self.zoom.is_none() {
                self.zoom = Some(self.scale());
            }
            self.pan += pos - last;
        }
    }

    fn on_mouse_up(&mut self, _button: MouseButton, _pos: Vec2) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).drag = None;
    }

    fn on_double_click(&mut self, pos: Vec2) {
        if !self.interactive {
            return;
        }
        // Its true size ↔ fitted, round the pointer.
        if self.zoom.is_some() && (self.scale() - 1.0).abs() < 1e-3 {
            self.fit();
        } else {
            self.zoom_at(1.0, pos);
        }
    }

    fn on_mouse_wheel(&mut self, delta: f32) {
        if !self.interactive || self.picture.is_none() {
            return;
        }
        // A notch (or as much trackpad travel) is one step.
        self.wheel += delta;
        let notch = ember_input::NOTCH_POINTS;
        while self.wheel.abs() >= notch {
            let dir = if self.wheel > 0.0 { 1 } else { -1 };
            self.wheel -= notch * dir as f32;
            let z = zoom_step(self.scale(), dir);
            let at = if self.rect().contains(self.pointer) {
                self.pointer
            } else {
                let r = self.rect();
                Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
            };
            self.zoom_at(z, at);
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let rect = self.rect();
        let p = style::palette();
        let retired = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut s.retired)
        };
        for old in retired {
            if Arc::strong_count(&old) == 1 {
                old.release(ui.render());
            }
        }
        let Some(picture) = &self.picture else {
            return;
        };
        let Some((dst, scale)) = self.placement(rect) else {
            return;
        };
        ui.push_clip(rect);
        if picture.alpha {
            // The squares in the theme's greys, made again on a theme
            // change.
            let dark = p.scene_view.r + p.scene_view.g + p.scene_view.b < 1.5;
            let checker = {
                let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                match s.checker {
                    Some((id, d)) if d == dark => Some(id),
                    old => {
                        if let Some((id, _)) = old {
                            ui.render().destroy_texture(id);
                        }
                        let (a, b) = if dark {
                            (grey(0x2A), grey(0x21))
                        } else {
                            (grey(0xFA), grey(0xE4))
                        };
                        let id = ui.render().create_texture(&checker_image(a, b)).ok();
                        if let Some(id) = id {
                            ui.render().set_texture_filter(id, TextureFilter::Nearest);
                        }
                        s.checker = id.map(|id| (id, dark));
                        id
                    }
                }
            };
            if let Some(tex) = checker {
                // Only the part that shows.
                let x0 = dst.x.max(rect.x);
                let y0 = dst.y.max(rect.y);
                let x1 = (dst.x + dst.w).min(rect.x + rect.w);
                let y1 = (dst.y + dst.h).min(rect.y + rect.h);
                if x1 > x0 && y1 > y0 {
                    draw_checker(ui.render(), tex, Rect::new(x0, y0, x1 - x0, y1 - y0));
                }
            }
        }
        picture.draw(ui.render(), dst, Color::WHITE);
        ui.pop_clip();
        if let Ok(mut s) = self.state.lock() {
            s.drawn = Some((dst, scale));
        }
    }
}

ember_ui::control_node!(PixelImage);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_whole_times_up_and_smoothly_down() {
        // 640 × 360 in a 300 × 200 card: smaller, the whole picture.
        let s = fit_scale(Vec2::new(640.0, 360.0), Vec2::new(300.0, 200.0));
        assert!((s - 300.0 / 640.0).abs() < 1e-5);
        // 16 × 16 in 100 × 60: 3 times, never 3.75.
        assert_eq!(
            fit_scale(Vec2::new(16.0, 16.0), Vec2::new(100.0, 60.0)),
            3.0
        );
        // Exactly once.
        assert_eq!(fit_scale(Vec2::new(64.0, 32.0), Vec2::new(64.0, 40.0)), 1.0);
    }

    #[test]
    fn the_placement_never_leaves_the_box() {
        let mut v = PixelImage::new();
        v.set_picture(Some(Arc::new(Picture::new(Image::new(2400, 1460)))));
        let r = Rect::new(10.0, 20.0, 280.0, 160.0);
        let (dst, _) = v.placement(r).unwrap();
        assert!(dst.x >= r.x && dst.y >= r.y);
        assert!(dst.x + dst.w <= r.x + r.w + 0.5 && dst.y + dst.h <= r.y + r.h + 0.5);
        // Centred.
        let mid = |a: f32, b: f32| (a - b).abs() <= 1.0;
        assert!(mid(dst.x - r.x, r.x + r.w - (dst.x + dst.w)));
    }

    #[test]
    fn zoom_goes_in_halves_then_whole_steps() {
        assert_eq!(zoom_step(0.3, 1), 0.5);
        assert_eq!(zoom_step(0.5, 1), 1.0);
        assert_eq!(zoom_step(1.0, 1), 2.0);
        assert_eq!(zoom_step(8.0, 1), 16.0);
        assert_eq!(zoom_step(3.0, -1), 2.0);
        assert_eq!(zoom_step(1.0, -1), 0.5);
        assert_eq!(zoom_text(3.0), "3×");
        assert_eq!(zoom_text(0.25), "1:4");
    }

    #[test]
    fn halving_averages_and_keeps_clear_pixels_from_darkening() {
        // 2 × 2: one white opaque, three clear black: white at 1/4 alpha.
        let mut img = Image::new(2, 2);
        img.set_pixel(0, 0, Color::WHITE);
        let half = halve(&img);
        assert_eq!((half.width(), half.height()), (1, 1));
        assert_eq!(&half.as_bytes()[..3], &[255, 255, 255]);
        assert_eq!(half.as_bytes()[3], 64);
        // An odd size rounds up.
        let h = halve(&Image::new(5, 3));
        assert_eq!((h.width(), h.height()), (3, 2));
    }

    #[test]
    fn a_png_of_rgb_reads_as_opaque_rgba() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
        }
        let img = decode_png(&bytes).unwrap();
        assert_eq!(img.as_bytes(), &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert!(!has_alpha(&img));
    }
}
