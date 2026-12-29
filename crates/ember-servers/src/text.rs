//! Text, by the engine (ADR-137): fonts read, measured and rasterized
//! here, with no GPU and no backend.
//!
//! A backend used to be asked for all of it, so a line of text was as
//! wide as that backend's font code said. Now [`Fonts`] says how wide it
//! is and where each glyph goes, and keeps the glyphs' pictures in
//! *pages* (plain [`Image`]s). What is left to a backend is what it does
//! for any sprite: put a page in a texture, and draw rectangles of it.
//!
//! - [`Fonts::measure`]: the size of a text, from the font's numbers
//!   alone. Nothing is rasterized.
//! - [`Fonts::layout`]: the same size, and a [`GlyphQuad`] for each
//!   glyph with ink: which rectangle of which page goes where.
//! - [`Fonts::take_dirty`], [`Fonts::page`], [`Fonts::rows`]: what a
//!   backend uploads. A page never moves and never grows, so a texture
//!   made for one stays good; new glyphs only fill rows of it.
//!
//! Sizes are in the caller's units, `scale` is how many pixels one of
//! them covers (2 on a Retina window): glyphs are rasterized at
//! `size × scale` pixels, rounded up, and placed back in the caller's
//! units. Above 2048 pixels the glyphs are made at 2048 and grown.
//! Measuring and placing follow the same steps, kerning included, so a
//! text is as wide as it is drawn.
//!
//! The rasterizer is `fontdue`.

use crate::{FontId, ServerError, TextMetrics};
use ember_core::Image;
use ember_core::math::Rect;
use glam::Vec2;
use std::collections::HashMap;
use std::ops::Range;

/// The font text is drawn with when a game names none: ProggyClean, a
/// small pixel font (MIT, see `assets/ProggyClean-LICENSE.txt`).
pub const BUILTIN_FONT: &[u8] = include_bytes!("../assets/ProggyClean.ttf");

/// A page's side in pixels. A glyph that does not fit gets a page of
/// its own size.
const PAGE: u32 = 512;

/// Clear pixels around each glyph, so that a glyph drawn scaled does
/// not pick up its neighbour's edge.
const GAP: u32 = 2;

/// The largest pixel size glyphs are made at; a larger text is these
/// grown. Their pages are then 4096 pixels wide (a very wide character's
/// more), which about every GPU takes, and a title the camera zooms
/// into does not fill the memory.
const MAX_PIXELS: u16 = 2048;

/// One glyph to draw: `src`, a rectangle of page `page` in pixels, goes
/// to `dst`, in the units the text was laid out in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphQuad {
    pub page: usize,
    pub src: Rect,
    pub dst: Rect,
}

/// Rows of a page that changed since they were last taken: a backend
/// uploads them ([`Fonts::rows`]), or the whole page if it has no
/// texture for it yet ([`Fonts::page`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyRows {
    pub page: usize,
    pub rows: Range<u32>,
}

/// A glyph at one pixel size: the font's numbers, and where its picture
/// is.
#[derive(Debug, Clone, Copy)]
struct Glyph {
    advance: f32,
    xmin: i32,
    ymin: i32,
    page: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

/// One picture of glyphs, filled shelf by shelf from the top.
struct Page {
    image: Image,
    cursor_x: u32,
    cursor_y: u32,
    shelf: u32,
    dirty: Option<Range<u32>>,
}

impl Page {
    fn new(side: u32) -> Self {
        Self {
            image: Image::new(side, side),
            cursor_x: GAP,
            cursor_y: GAP,
            shelf: 0,
            dirty: None,
        }
    }

    /// A free place for `w × h` pixels with its gap, if one is left.
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let side = self.image.width();
        if self.cursor_x + w + GAP > side {
            self.cursor_x = GAP;
            self.cursor_y += self.shelf + GAP;
            self.shelf = 0;
        }
        if self.cursor_x + w + GAP > side || self.cursor_y + h + GAP > side {
            return None;
        }
        let at = (self.cursor_x, self.cursor_y);
        self.cursor_x += w + GAP;
        self.shelf = self.shelf.max(h);
        Some(at)
    }

    /// Write `coverage` (one byte a pixel) at `at` as white with that
    /// alpha, and note the rows.
    fn write(&mut self, at: (u32, u32), w: u32, h: u32, coverage: &[u8]) {
        let side = self.image.width() as usize;
        let bytes = self.image.as_bytes_mut();
        for row in 0..h as usize {
            let from = row * w as usize;
            let to = ((at.1 as usize + row) * side + at.0 as usize) * 4;
            for (i, alpha) in coverage[from..from + w as usize].iter().enumerate() {
                bytes[to + i * 4..to + i * 4 + 4].copy_from_slice(&[255, 255, 255, *alpha]);
            }
        }
        let rows = match self.dirty.take() {
            Some(d) => d.start.min(at.1)..d.end.max(at.1 + h),
            None => at.1..at.1 + h,
        };
        self.dirty = Some(rows);
    }
}

/// A font, with the glyphs made from it so far.
struct Face {
    font: fontdue::Font,
    glyphs: HashMap<(char, u16), Glyph>,
    pages: Vec<Page>,
}

impl Face {
    fn read(bytes: &[u8]) -> Result<Self, ServerError> {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            .map_err(|e| ServerError::Backend(format!("font loading failed: {e}")))?;
        Ok(Self {
            font,
            glyphs: HashMap::new(),
            pages: Vec::new(),
        })
    }

    /// `c` at `px` pixels, rasterized the first time it is asked for.
    fn glyph(&mut self, c: char, px: u16) -> Glyph {
        if let Some(g) = self.glyphs.get(&(c, px)) {
            return *g;
        }
        let (metrics, coverage) = self.font.rasterize(c, f32::from(px));
        let (w, h) = (metrics.width as u32, metrics.height as u32);
        let mut glyph = Glyph {
            advance: metrics.advance_width,
            xmin: metrics.xmin,
            ymin: metrics.ymin,
            page: 0,
            x: 0,
            y: 0,
            w,
            h,
        };
        if w > 0 && h > 0 {
            let (page, at) = self.place(w, h);
            self.pages[page].write(at, w, h, &coverage);
            (glyph.page, glyph.x, glyph.y) = (page as u32, at.0, at.1);
        }
        self.glyphs.insert((c, px), glyph);
        glyph
    }

    /// A place for `w × h` pixels: in the last page, else in a new one.
    fn place(&mut self, w: u32, h: u32) -> (usize, (u32, u32)) {
        if let Some(at) = self.pages.last_mut().and_then(|p| p.place(w, h)) {
            return (self.pages.len() - 1, at);
        }
        let side = PAGE.max((w.max(h) + 2 * GAP).next_power_of_two());
        let mut page = Page::new(side);
        let at = page.place(w, h).unwrap_or((GAP, GAP));
        self.pages.push(page);
        (self.pages.len() - 1, at)
    }
}

/// The pixel size glyphs are made at for a text of `size` units where
/// one unit covers `scale` pixels, and how many of the glyphs' pixels
/// one unit covers: `scale`, but for a text over [`MAX_PIXELS`].
fn pixel_size(size: u16, scale: f32) -> (u16, f32) {
    let px = (f32::from(size) * scale).ceil() as u16;
    if px <= MAX_PIXELS {
        return (px, scale);
    }
    (MAX_PIXELS, scale * f32::from(MAX_PIXELS) / f32::from(px))
}

/// What a text adds up to while its glyphs are walked: the same sums
/// for measuring and for placing.
struct Run {
    width: f32,
    min_y: f32,
    max_y: f32,
    last: Option<char>,
}

impl Run {
    fn new() -> Self {
        Self {
            width: 0.0,
            min_y: f32::MAX,
            max_y: f32::MIN,
            last: None,
        }
    }

    /// The kerning before `c`, in pixels.
    fn kern(&mut self, font: &fontdue::Font, c: char, px: f32) -> f32 {
        let kern = self
            .last
            .and_then(|left| font.horizontal_kern(left, c, px))
            .unwrap_or(0.0);
        self.last = Some(c);
        kern
    }

    /// A glyph `h` pixels high whose bottom is `ymin` above the
    /// baseline, `advance` wide after `kern`.
    fn add(&mut self, advance: f32, kern: f32, ymin: i32, h: u32) {
        let ymin = ymin as f32;
        self.min_y = self.min_y.min(ymin);
        self.max_y = self.max_y.max(h as f32 + ymin);
        self.width += advance + kern;
    }

    fn metrics(&self, scale: f32) -> TextMetrics {
        TextMetrics {
            width: self.width / scale,
            height: (self.max_y - self.min_y) / scale,
            offset_y: self.max_y / scale,
        }
    }
}

/// Every font the engine draws text with: the built-in one, and those
/// a game loads.
pub struct Fonts {
    builtin: Face,
    faces: HashMap<FontId, Face>,
    next: u64,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    pub fn new() -> Self {
        Self {
            builtin: Face::read(BUILTIN_FONT).expect("the built-in font reads"),
            faces: HashMap::new(),
            next: 0,
        }
    }

    /// Read a TrueType or OpenType font. Nothing is rasterized yet.
    pub fn add(&mut self, bytes: &[u8]) -> Result<FontId, ServerError> {
        let face = Face::read(bytes)?;
        self.next += 1;
        let id = FontId::new(self.next);
        self.faces.insert(id, face);
        Ok(id)
    }

    /// Forget `id` and its pages. `false` if it was not there.
    pub fn remove(&mut self, id: FontId) -> bool {
        self.faces.remove(&id).is_some()
    }

    pub fn has(&self, id: FontId) -> bool {
        self.faces.contains_key(&id)
    }

    /// Whether `font` has a shape of its own for `c`. One it has not is
    /// drawn as the font's "no such character" shape, often a box. The
    /// built-in font (`None`) has Latin-1 and the euro sign: no `…`,
    /// no `›`, no arrows.
    pub fn draws(&self, font: Option<FontId>, c: char) -> bool {
        self.face(font).font.lookup_glyph_index(c) != 0
    }

    /// `font`'s face: the built-in one for `None`, and for an id that
    /// is not (or no longer) a font.
    fn face(&self, font: Option<FontId>) -> &Face {
        font.and_then(|id| self.faces.get(&id))
            .unwrap_or(&self.builtin)
    }

    fn face_mut(&mut self, font: Option<FontId>) -> &mut Face {
        match font {
            Some(id) if self.faces.contains_key(&id) => self.faces.get_mut(&id).expect("just seen"),
            _ => &mut self.builtin,
        }
    }

    /// The size of `text` at `size` units, one unit covering `scale`
    /// pixels: its width, the height of its ink, and how far the ink
    /// rises above the baseline. All 0 for an empty text. Nothing is
    /// rasterized.
    pub fn measure(&self, font: Option<FontId>, text: &str, size: u16, scale: f32) -> TextMetrics {
        let (px, scale) = pixel_size(size, scale);
        if text.is_empty() || px == 0 {
            return TextMetrics::default();
        }
        let face = self.face(font);
        let mut run = Run::new();
        for c in text.chars() {
            let kern = run.kern(&face.font, c, f32::from(px));
            match face.glyphs.get(&(c, px)) {
                Some(g) => run.add(g.advance, kern, g.ymin, g.h),
                None => {
                    let m = face.font.metrics(c, f32::from(px));
                    run.add(m.advance_width, kern, m.ymin, m.height as u32);
                }
            }
        }
        run.metrics(scale)
    }

    /// Place `text` with its baseline starting at `origin`: a quad is
    /// added to `quads` for each glyph with ink, and the text's size is
    /// returned, the one [`measure`](Self::measure) gives. Glyphs seen
    /// for the first time are rasterized into the font's pages.
    ///
    /// `on_pixels`: `origin` is on a whole pixel and the text is drawn
    /// as it is laid out, not turned or stretched after. A
    /// [sharp](Self::sharp) font's glyphs are then each placed on a
    /// whole pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        &mut self,
        font: Option<FontId>,
        text: &str,
        size: u16,
        scale: f32,
        origin: Vec2,
        on_pixels: bool,
        quads: &mut Vec<GlyphQuad>,
    ) -> TextMetrics {
        let (px, scale) = pixel_size(size, scale);
        if text.is_empty() || px == 0 {
            return TextMetrics::default();
        }
        let sharp = on_pixels && self.sharp(font);
        let face = self.face_mut(font);
        let mut run = Run::new();
        for c in text.chars() {
            let g = face.glyph(c, px);
            let kern = run.kern(&face.font, c, f32::from(px));
            if g.w > 0 && g.h > 0 {
                let (w, h) = (g.w as f32, g.h as f32);
                let x = g.xmin as f32 + run.width;
                // On the pixel grid, a sharp font's glyph starts on a
                // whole pixel. Left between two, which column of the
                // glyph a pixel shows is the GPU's to round, and at
                // exactly half a pixel (every other letter at size 8)
                // it goes either way with the last bit of a texture
                // coordinate. The nearest pixel, and the left one at
                // exactly half: what a GPU that rounds exactly shows.
                let x = if sharp { (x - 0.5).ceil() } else { x };
                let y = -h - g.ymin as f32;
                quads.push(GlyphQuad {
                    page: g.page as usize,
                    src: Rect::new(g.x as f32, g.y as f32, w, h),
                    dst: Rect::new(
                        x / scale + origin.x + kern / scale,
                        y / scale + origin.y,
                        w / scale,
                        h / scale,
                    ),
                });
            }
            run.add(g.advance, kern, g.ymin, g.h);
        }
        run.metrics(scale)
    }

    /// Whether `font` is a pixel font, drawn sharp: its pages are read
    /// to the nearest pixel, never smoothed, and its glyphs are placed
    /// on whole pixels. The built-in font is; a loaded font is not.
    pub fn sharp(&self, font: Option<FontId>) -> bool {
        !font.is_some_and(|id| self.faces.contains_key(&id))
    }

    /// How many pages `font` has.
    pub fn page_count(&self, font: Option<FontId>) -> usize {
        self.face(font).pages.len()
    }

    /// A page of `font`, whole.
    pub fn page(&self, font: Option<FontId>, page: usize) -> Option<&Image> {
        self.face(font).pages.get(page).map(|p| &p.image)
    }

    /// The pages of `font` that changed since this was last asked, each
    /// with the rows that did. Empty most frames: glyphs are made once.
    pub fn take_dirty(&mut self, font: Option<FontId>) -> Vec<DirtyRows> {
        let face = self.face_mut(font);
        let mut out = Vec::new();
        for (page, p) in face.pages.iter_mut().enumerate() {
            if let Some(rows) = p.dirty.take() {
                out.push(DirtyRows { page, rows });
            }
        }
        out
    }

    /// A copy of `rows` of a page, full width: what goes to the texture
    /// at `(0, rows.start)`.
    pub fn rows(&self, font: Option<FontId>, page: usize, rows: Range<u32>) -> Option<Image> {
        let image = self.page(font, page)?;
        let (w, h) = (image.width(), image.height());
        if rows.start >= rows.end || rows.end > h {
            return None;
        }
        let row = w as usize * 4;
        let bytes = image.as_bytes()[rows.start as usize * row..rows.end as usize * row].to_vec();
        Image::from_rgba8(w, rows.end - rows.start, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid(fonts: &mut Fonts, text: &str, size: u16, scale: f32) -> (TextMetrics, Vec<GlyphQuad>) {
        let mut quads = Vec::new();
        let m = fonts.layout(None, text, size, scale, Vec2::ZERO, false, &mut quads);
        (m, quads)
    }

    #[test]
    fn the_built_in_font_measures_with_nothing_rasterized() {
        let fonts = Fonts::new();
        let m = fonts.measure(None, "Ember", 16, 1.0);
        assert!(m.width > 20.0 && m.width < 60.0, "{m:?}");
        assert!(m.height > 5.0 && m.offset_y > 5.0, "{m:?}");
        assert_eq!(fonts.page_count(None), 0, "measuring makes no page");
        assert_eq!(fonts.measure(None, "", 16, 1.0), TextMetrics::default());
        assert_eq!(fonts.measure(None, "Ember", 0, 1.0), TextMetrics::default());
        // A monospaced font: twice the letters, twice the width.
        let twice = fonts.measure(None, "EmberEmber", 16, 1.0);
        assert_eq!(twice.width, m.width * 2.0);
    }

    #[test]
    fn a_text_is_as_wide_as_it_is_drawn() {
        let mut fonts = Fonts::new();
        for (text, size, scale) in [
            ("Hello, world", 16, 1.0),
            ("gjpqy ÀÉ", 22, 2.0),
            ("x", 13, 1.0),
            ("a b  c", 40, 1.5),
        ] {
            let before = fonts.measure(None, text, size, scale);
            let (m, quads) = laid(&mut fonts, text, size, scale);
            assert_eq!(m, before, "{text}: measured before any glyph was made");
            assert_eq!(
                m,
                fonts.measure(None, text, size, scale),
                "{text}: and after"
            );
            let inked = text.chars().filter(|c| !c.is_whitespace()).count();
            assert_eq!(quads.len(), inked, "{text}: a quad for each glyph with ink");
            let right = quads.iter().map(|q| q.dst.x + q.dst.w).fold(0.0, f32::max);
            assert!(
                right <= m.width + 1.0,
                "{text}: ink ends at {right}, width {}",
                m.width
            );
        }
    }

    #[test]
    fn glyphs_sit_on_the_baseline_from_the_origin() {
        let mut fonts = Fonts::new();
        let mut quads = Vec::new();
        let origin = Vec2::new(100.0, 50.0);
        let m = fonts.layout(None, "Mg", 16, 1.0, origin, false, &mut quads);
        let (cap, descender) = (quads[0].dst, quads[1].dst);
        assert_eq!(cap.y + cap.h, 50.0, "M stands on the baseline");
        assert!(descender.y + descender.h > 50.0, "g hangs below it");
        assert!(cap.x >= 100.0 && descender.x > cap.x);
        assert_eq!(m.offset_y, 50.0 - cap.y.min(descender.y), "the highest ink");
        // The same text elsewhere: the same quads, moved.
        let mut moved = Vec::new();
        fonts.layout(None, "Mg", 16, 1.0, Vec2::ZERO, false, &mut moved);
        assert_eq!(moved[0].src, quads[0].src);
        assert_eq!(moved[0].dst.x + 100.0, quads[0].dst.x);
    }

    #[test]
    fn a_sharp_font_places_glyphs_on_whole_pixels_and_a_smooth_one_does_not() {
        let mut fonts = Fonts::new();
        let smooth = fonts.add(BUILTIN_FONT).unwrap();
        assert!(fonts.sharp(None) && !fonts.sharp(Some(smooth)));
        let text = "arrows walk, space jumps";
        for scale in [1.0, 2.0] {
            let (mut sharp, mut loose) = (Vec::new(), Vec::new());
            // An origin on a whole pixel, as a backend snaps it.
            let origin = Vec2::new(17.0, 40.0);
            let a = fonts.layout(None, text, 21, scale, origin, true, &mut sharp);
            let b = fonts.layout(Some(smooth), text, 21, scale, origin, true, &mut loose);
            assert_eq!(a, b, "the text is as wide either way");
            for q in &sharp {
                let x = q.dst.x * scale;
                assert_eq!(x, x.round(), "{q:?} at scale {scale}");
            }
            assert!(loose.iter().any(|q| (q.dst.x * scale).fract() != 0.0));
            // Never more than half a pixel from where the font says.
            for (s, l) in sharp.iter().zip(&loose) {
                assert!((s.dst.x - l.dst.x).abs() * scale <= 0.5, "{s:?} {l:?}");
            }
            // Turned or stretched after: left where the font says.
            let mut turned = Vec::new();
            fonts.layout(None, text, 21, scale, origin, false, &mut turned);
            let at = |quads: &[GlyphQuad]| quads.iter().map(|q| q.dst.x).collect::<Vec<_>>();
            assert_eq!(at(&turned), at(&loose));
        }
    }

    #[test]
    fn a_scale_makes_sharper_glyphs_of_the_same_size() {
        let mut fonts = Fonts::new();
        let (one, q1) = laid(&mut fonts, "Ember", 16, 1.0);
        let (two, q2) = laid(&mut fonts, "Ember", 16, 2.0);
        assert!((one.width - two.width).abs() < 1.0, "{one:?} {two:?}");
        assert!(q2[0].src.w > q1[0].src.w * 1.5, "twice the pixels");
        assert!(
            (q2[0].dst.w - q1[0].dst.w).abs() <= 1.0,
            "in the same place"
        );
    }

    #[test]
    fn glyphs_are_made_once_and_keep_clear_of_each_other() {
        let mut fonts = Fonts::new();
        let text = "The quick brown fox jumps over the lazy dog 0123456789";
        let (_, quads) = laid(&mut fonts, text, 24, 1.0);
        let dirty = fonts.take_dirty(None);
        assert_eq!(dirty.len(), 1);
        assert!(fonts.take_dirty(None).is_empty(), "taken once");
        // Again: the same places, and nothing new to upload.
        let (_, again) = laid(&mut fonts, text, 24, 1.0);
        assert_eq!(again, quads);
        assert!(fonts.take_dirty(None).is_empty());

        let mut seen: Vec<Rect> = Vec::new();
        for q in &quads {
            if seen.contains(&q.src) {
                continue;
            }
            for other in &seen {
                let apart = q.src.x >= other.x + other.w + GAP as f32
                    || other.x >= q.src.x + q.src.w + GAP as f32
                    || q.src.y >= other.y + other.h + GAP as f32
                    || other.y >= q.src.y + q.src.h + GAP as f32;
                assert!(apart, "{:?} and {other:?} touch", q.src);
            }
            assert!(q.src.x >= GAP as f32 && q.src.y >= GAP as f32);
            seen.push(q.src);
        }

        // The page holds the ink where the quads say, and none between.
        let page = fonts.page(None, 0).unwrap();
        let alpha = |x: u32, y: u32| page.as_bytes()[((y * page.width() + x) * 4 + 3) as usize];
        let t = quads[0].src;
        let ink: u32 = (0..t.h as u32)
            .flat_map(|j| (0..t.w as u32).map(move |i| (i, j)))
            .map(|(i, j)| u32::from(alpha(t.x as u32 + i, t.y as u32 + j)))
            .sum();
        assert!(ink > 0, "T has ink");
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(t.x as u32 - 1, t.y as u32), 0, "the gap is clear");
    }

    #[test]
    fn dirty_rows_are_what_a_texture_needs() {
        let mut fonts = Fonts::new();
        laid(&mut fonts, "A", 20, 1.0);
        let first = fonts.take_dirty(None).remove(0);
        assert_eq!(first.page, 0);
        let rows = fonts.rows(None, 0, first.rows.clone()).unwrap();
        assert_eq!(rows.width(), PAGE);
        assert_eq!(rows.height(), first.rows.end - first.rows.start);
        assert!(rows.as_bytes().iter().skip(3).step_by(4).any(|a| *a > 0));
        assert!(fonts.rows(None, 0, 0..PAGE + 1).is_none());
        assert!(fonts.rows(None, 3, 0..1).is_none());
    }

    #[test]
    fn a_full_page_is_followed_by_another_and_a_big_glyph_has_its_own() {
        let mut fonts = Fonts::new();
        let text: String = ('!'..='~').collect();
        for size in 30..60 {
            laid(&mut fonts, &text, size, 1.0);
        }
        assert!(
            fonts.page_count(None) > 1,
            "{} pages",
            fonts.page_count(None)
        );
        let before = fonts.page_count(None);
        let first = fonts.page(None, 0).unwrap().as_bytes().to_vec();
        let (_, quads) = laid(&mut fonts, "W", 900, 1.0);
        let big = fonts.page(None, quads[0].page).unwrap();
        assert!(quads[0].page >= before && big.width() >= quads[0].src.w as u32 + 2 * GAP);
        assert!(big.width().is_power_of_two());
        assert_eq!(
            fonts.page(None, 0).unwrap().as_bytes(),
            &first[..],
            "pages never move"
        );
    }

    #[test]
    fn a_very_large_text_is_made_of_glyphs_of_the_largest_size() {
        let mut fonts = Fonts::new();
        let smooth = fonts.add(BUILTIN_FONT).unwrap();
        for font in [None, Some(smooth)] {
            for (size, scale) in [(3000, 1.0), (40000, 1.0), (u16::MAX, 3.0), (16, 1000.0)] {
                let text = "Ag. V";
                let before = fonts.measure(font, text, size, scale);
                let mut quads = Vec::new();
                let m = fonts.layout(font, text, size, scale, Vec2::ZERO, true, &mut quads);
                assert_eq!(m, before, "{size} × {scale}: as wide as measured");
                // As large as the font says: 1000 pixels' worth, grown.
                let whole = (f32::from(size) * scale).ceil().min(f32::from(u16::MAX));
                let grown = whole / 1000.0 / scale;
                let one = fonts.measure(font, text, 1000, 1.0);
                for (big, small) in [
                    (m.width, one.width),
                    (m.height, one.height),
                    (m.offset_y, one.offset_y),
                ] {
                    let off = (big / (small * grown) - 1.0).abs();
                    assert!(off < 0.01, "{size} × {scale}: {big}, {small} × {grown}");
                }
                for q in &quads {
                    let page = fonts.page(font, q.page).unwrap();
                    assert!(page.width() <= 4096, "a page of {}", page.width());
                }
            }
        }
    }

    #[test]
    fn up_to_the_largest_size_no_glyph_is_stretched() {
        let mut fonts = Fonts::new();
        let (_, quads) = laid(&mut fonts, "Ag", MAX_PIXELS, 1.0);
        for q in &quads {
            assert_eq!((q.src.w, q.src.h), (q.dst.w, q.dst.h));
        }
        let (_, quads) = laid(&mut fonts, "Ag", MAX_PIXELS + 1, 1.0);
        for q in &quads {
            assert!(q.dst.w > q.src.w && q.dst.h > q.src.h);
        }
    }

    #[test]
    fn a_loaded_font_has_its_own_pages_and_an_unknown_one_is_the_built_in() {
        let mut fonts = Fonts::new();
        let id = fonts.add(BUILTIN_FONT).unwrap();
        assert!(fonts.has(id));
        let mut quads = Vec::new();
        fonts.layout(Some(id), "abc", 16, 1.0, Vec2::ZERO, false, &mut quads);
        assert_eq!((fonts.page_count(Some(id)), fonts.page_count(None)), (1, 0));
        assert!(fonts.remove(id) && !fonts.remove(id) && !fonts.has(id));
        // Gone: its id now reads as the built-in font, which has no page.
        assert_eq!(fonts.page_count(Some(id)), 0);
        assert_eq!(
            fonts.measure(Some(id), "abc", 16, 1.0),
            fonts.measure(None, "abc", 16, 1.0)
        );
        assert!(fonts.add(b"not a font").is_err());
    }
}
