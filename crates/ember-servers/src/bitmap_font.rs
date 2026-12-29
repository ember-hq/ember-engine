//! Bitmap pixel fonts (v0.5 E1): a font atlas picture plus a BMFont
//! *text* metrics file (`.fnt`), drawn glyph by glyph as sprites.
//!
//! A bitmap font is registered here and gets a [`FontId`] like a TTF
//! font, from a range the backends never hand out
//! ([`BITMAP_FONT_BASE`] and up). Every place that takes an
//! `Option<FontId>` can then hold one:
//!
//! - [`RenderingServer::measure_line`] measures it (its default method
//!   asks this registry first), so layout, wrap and alignment work as
//!   with a TTF font;
//! - [`draw_text`] draws it: glyph quads cut from the atlas with
//!   [`RenderingServer::draw_sprite`], on whole units. A backend needs
//!   nothing new, and a `MockRenderer` records the sprites.
//!
//! A font is drawn at **pixel scale**: a whole number of screen units
//! per atlas pixel. A `size` that is a whole multiple of the font's
//! native size (`info size`, else `common lineHeight`) scales by that
//! number; any other size takes the nearest whole scale, at least 1
//! ([`BitmapFont::scale_for`]).
//!
//! `set_default_font` and the backend's own `draw_text_with_font` /
//! `measure_text_with_font` do not know bitmap fonts: draw through
//! [`draw_text`] and measure through `measure_line` (or [`measure_text`]).

use crate::{FontId, RenderingServer, TextMetrics, TextureId};
use ember_core::Color;
use ember_core::math::Rect;
use glam::Vec2;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

/// Bitmap fonts get ids from here up; backends count theirs from 1.
pub const BITMAP_FONT_BASE: u64 = 1 << 56;

/// The letters a line's height and baseline are measured on, as
/// `RenderingServer::measure_line` does for a TTF font.
const LINE_SAMPLE: &str = "Mdhlg";

/// One character of the atlas, in atlas pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Glyph {
    /// Where it is cut from in its page.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Where its quad goes from the pen: right of it, below the line's
    /// top.
    pub x_offset: f32,
    pub y_offset: f32,
    /// How far the pen moves after it.
    pub x_advance: f32,
    /// Which page (atlas picture) holds it.
    pub page: usize,
}

/// What a BMFont text file (`.fnt`) says: the metrics and the page
/// files, not the pictures. [`BitmapFontData::parse`] reads it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BitmapFontData {
    /// The face's name (`info face`), for messages.
    pub face: String,
    /// The size it was drawn at, in pixels: `info size` (its absolute
    /// value: tools write a negative size for "match the cell height"),
    /// else `common lineHeight`.
    pub size: f32,
    /// From one line's top to the next's (`common lineHeight`).
    pub line_height: f32,
    /// From a line's top to its baseline (`common base`).
    pub base: f32,
    /// The page files, by id, relative to the `.fnt` file.
    pub pages: Vec<String>,
    pub glyphs: HashMap<u32, Glyph>,
    /// Extra advance between two characters (`kerning first second
    /// amount`).
    pub kerning: HashMap<(u32, u32), f32>,
}

/// Why a `.fnt` file did not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontParseError {
    /// The line it stopped at, from 1 (0: the file as a whole).
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for FontParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}", self.line, self.message)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for FontParseError {}

/// The highest page id a font may use. BMFont counts from 0.
const MAX_PAGE: f32 = 65535.0;

/// The `key=value` pairs of one line: a value may be `"quoted"` (with
/// spaces) or a comma list (`padding=0,0,0,0`), kept as written.
fn pairs(rest: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut s = rest.trim_start();
    while !s.is_empty() {
        let key_end = s.find(['=', ' ', '\t']).unwrap_or(s.len());
        let key = &s[..key_end];
        s = &s[key_end..];
        let value = if let Some(after) = s.strip_prefix('=') {
            if let Some(quoted) = after.strip_prefix('"') {
                let end = quoted.find('"').unwrap_or(quoted.len());
                s = quoted.get(end + 1..).unwrap_or("");
                &quoted[..end]
            } else {
                let end = after.find([' ', '\t']).unwrap_or(after.len());
                s = &after[end..];
                &after[..end]
            }
        } else {
            ""
        };
        if !key.is_empty() {
            out.push((key, value));
        }
        s = s.trim_start();
    }
    out
}

impl BitmapFontData {
    /// Read a BMFont text file: `info`, `common`, `page`, `char` and
    /// `kerning` lines (`chars`, `kernings` and unknown lines are
    /// skipped). It needs a `common` line, a page and one character.
    pub fn parse(text: &str) -> Result<Self, FontParseError> {
        let mut font = Self::default();
        let mut info_size = 0.0;
        let mut has_common = false;
        let mut pages: BTreeMap<usize, String> = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            let at = i + 1;
            let line = line.trim();
            let (tag, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
            let fields = pairs(rest);
            let num = |key: &str| -> Result<f32, FontParseError> {
                match fields.iter().find(|(k, _)| *k == key) {
                    None => Ok(0.0),
                    Some((_, v)) => v.trim().parse::<f32>().map_err(|_| FontParseError {
                        line: at,
                        message: format!("{tag} {key}={v} is not a number"),
                    }),
                }
            };
            let text_of = |key: &str| {
                fields
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.to_string())
            };
            match tag {
                "info" => {
                    font.face = text_of("face").unwrap_or_default();
                    info_size = num("size")?.abs();
                }
                "common" => {
                    has_common = true;
                    font.line_height = num("lineHeight")?;
                    font.base = num("base")?;
                }
                "page" => {
                    let id = num("id")?;
                    let file = text_of("file").unwrap_or_default();
                    if id < 0.0 || file.is_empty() {
                        return Err(FontParseError {
                            line: at,
                            message: "a page needs an id and a file".into(),
                        });
                    }
                    // A place is kept for every page up to the last.
                    if id > MAX_PAGE {
                        return Err(FontParseError {
                            line: at,
                            message: format!("page id={id} is too large: at most {MAX_PAGE}"),
                        });
                    }
                    pages.insert(id as usize, file);
                }
                "char" => {
                    let id = num("id")?;
                    if id < 0.0 {
                        continue; // BMFont's "invalid character" glyph
                    }
                    let glyph = Glyph {
                        x: num("x")?,
                        y: num("y")?,
                        width: num("width")?,
                        height: num("height")?,
                        x_offset: num("xoffset")?,
                        y_offset: num("yoffset")?,
                        x_advance: num("xadvance")?,
                        page: num("page")?.max(0.0) as usize,
                    };
                    font.glyphs.insert(id as u32, glyph);
                }
                "kerning" => {
                    let (a, b) = (num("first")?, num("second")?);
                    let amount = num("amount")?;
                    if a >= 0.0 && b >= 0.0 && amount != 0.0 {
                        font.kerning.insert((a as u32, b as u32), amount);
                    }
                }
                _ => {}
            }
        }
        let whole = |message: &str| FontParseError {
            line: 0,
            message: message.into(),
        };
        if !has_common {
            return Err(whole("no common line: is it a BMFont text .fnt file?"));
        }
        if pages.is_empty() {
            return Err(whole("no page line: the font names no picture"));
        }
        if font.glyphs.is_empty() {
            return Err(whole("no char line: the font has no characters"));
        }
        // Pages by id, with no hole: a missing id is an empty name.
        let last = *pages.keys().last().unwrap_or(&0);
        font.pages = (0..=last)
            .map(|id| pages.remove(&id).unwrap_or_default())
            .collect();
        if let Some(g) = font.glyphs.values().find(|g| g.page >= font.pages.len()) {
            return Err(whole(&format!(
                "a character is on page {}, which the file does not name",
                g.page
            )));
        }
        if font.line_height <= 0.0 {
            font.line_height = font
                .glyphs
                .values()
                .map(|g| g.y_offset + g.height)
                .fold(0.0, f32::max);
        }
        font.size = if info_size > 0.0 {
            info_size
        } else {
            font.line_height
        };
        if font.size <= 0.0 {
            return Err(whole("the font has no size and no line height"));
        }
        Ok(font)
    }

    /// The glyph `c` draws with: its own, else `?`'s, else none.
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs
            .get(&(c as u32))
            .or_else(|| self.glyphs.get(&('?' as u32)))
    }
}

/// A bitmap font ready to draw: its metrics and its pages' textures.
#[derive(Debug, Clone, PartialEq)]
pub struct BitmapFont {
    pub data: BitmapFontData,
    /// The texture of each page, in `data.pages` order.
    pub pages: Vec<TextureId>,
    /// The ink of a full line, in atlas pixels below the line's top:
    /// from the highest top to the lowest bottom of [`LINE_SAMPLE`].
    ink: (f32, f32),
}

impl BitmapFont {
    pub fn new(data: BitmapFontData, pages: Vec<TextureId>) -> Self {
        let ink = ink_of(&data, LINE_SAMPLE)
            .or_else(|| {
                let all: String = data
                    .glyphs
                    .keys()
                    .filter_map(|&c| char::from_u32(c))
                    .collect();
                ink_of(&data, &all)
            })
            .unwrap_or((0.0, data.line_height));
        Self { data, pages, ink }
    }

    /// Screen units per atlas pixel at `size`: `size / native` when that
    /// is whole, else the nearest whole number, at least 1.
    pub fn scale_for(&self, size: f32) -> f32 {
        let ratio = size / self.data.size;
        if ratio.is_finite() {
            ratio.round().max(1.0)
        } else {
            1.0
        }
    }

    /// The size the font really draws at for `size`: its native size
    /// times [`Self::scale_for`].
    pub fn drawn_size(&self, size: f32) -> f32 {
        self.data.size * self.scale_for(size)
    }

    /// How far the pen moves over `text`, in atlas pixels (advances and
    /// kerning).
    fn advance(&self, text: &str) -> f32 {
        let mut x = 0.0;
        let mut prev: Option<u32> = None;
        for c in text.chars() {
            let id = c as u32;
            if let Some(p) = prev {
                x += self.data.kerning.get(&(p, id)).copied().unwrap_or(0.0);
            }
            if let Some(g) = self.data.glyph(c) {
                x += g.x_advance;
            }
            prev = Some(id);
        }
        x
    }

    /// `text`'s width with the height and baseline of a full line, as
    /// `RenderingServer::measure_line`: all 0 for an empty text.
    pub fn measure_line(&self, text: &str, size: f32) -> TextMetrics {
        if text.is_empty() {
            return TextMetrics::default();
        }
        let s = self.scale_for(size);
        let (top, bottom) = self.ink;
        TextMetrics {
            width: self.advance(text) * s,
            height: (bottom - top) * s,
            offset_y: (self.data.base - top) * s,
        }
    }

    /// `text`'s width with the ink of its own letters, as
    /// `RenderingServer::measure_text`.
    pub fn measure_text(&self, text: &str, size: f32) -> TextMetrics {
        if text.is_empty() {
            return TextMetrics::default();
        }
        let s = self.scale_for(size);
        let (top, bottom) = ink_of(&self.data, text).unwrap_or(self.ink);
        TextMetrics {
            width: self.advance(text) * s,
            height: (bottom - top) * s,
            offset_y: (self.data.base - top) * s,
        }
    }

    /// The glyph quads of `text` with its baseline's left end at `pos`:
    /// (page texture, where it goes, where in the page). From a `pos` on
    /// whole units, every atlas pixel lands on whole units.
    pub fn quads(&self, text: &str, pos: Vec2, size: f32) -> Vec<(TextureId, Rect, Rect)> {
        let s = self.scale_for(size);
        let origin = pos;
        let top = origin.y - self.data.base * s;
        let mut out = Vec::with_capacity(text.len());
        let mut pen = 0.0;
        let mut prev: Option<u32> = None;
        for c in text.chars() {
            let id = c as u32;
            if let Some(p) = prev {
                pen += self.data.kerning.get(&(p, id)).copied().unwrap_or(0.0);
            }
            prev = Some(id);
            let Some(g) = self.data.glyph(c) else {
                continue;
            };
            if g.width > 0.0
                && g.height > 0.0
                && let Some(&page) = self.pages.get(g.page)
            {
                let dst = Rect::new(
                    origin.x + (pen + g.x_offset) * s,
                    top + g.y_offset * s,
                    g.width * s,
                    g.height * s,
                );
                out.push((page, dst, Rect::new(g.x, g.y, g.width, g.height)));
            }
            pen += g.x_advance;
        }
        out
    }

    /// Draw `text` with its baseline's left end at `pos`, tinted
    /// `color` (white keeps the atlas colours). The baseline is moved to
    /// the nearest whole unit of the space drawn in (through the
    /// renderer's pushed transforms), so the glyphs land on whole units.
    pub fn draw(
        &self,
        r: &mut dyn RenderingServer,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        let t = r.transform();
        let pos = if t.matrix2.determinant().abs() > f32::EPSILON {
            t.inverse()
                .transform_point2(t.transform_point2(pos).round())
        } else {
            pos.round()
        };
        for (page, dst, src) in self.quads(text, pos, size) {
            r.draw_sprite(page, dst, Some(src), color);
        }
    }
}

/// The highest top and lowest bottom of `text`'s glyphs with ink, in
/// atlas pixels below the line's top.
fn ink_of(data: &BitmapFontData, text: &str) -> Option<(f32, f32)> {
    text.chars()
        .filter_map(|c| data.glyphs.get(&(c as u32)))
        .filter(|g| g.width > 0.0 && g.height > 0.0)
        .map(|g| (g.y_offset, g.y_offset + g.height))
        .reduce(|(t, b), (t2, b2)| (t.min(t2), b.max(b2)))
}

// --- The registry ---

static NEXT_ID: AtomicU64 = AtomicU64::new(BITMAP_FONT_BASE);
static FONTS: RwLock<BTreeMap<u64, Arc<BitmapFont>>> = RwLock::new(BTreeMap::new());

/// Whether `font` is a bitmap font's id (registered or not).
pub fn is_bitmap(font: FontId) -> bool {
    font.raw() >= BITMAP_FONT_BASE
}

/// Register `font`: its id, used wherever a `FontId` goes.
pub fn register(font: BitmapFont) -> FontId {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    FONTS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id, Arc::new(font));
    FontId::new(id)
}

/// Put `font` in the place of the one registered as `id` (a hot
/// reload: the id stays). The one before, if there was one.
pub fn replace(id: FontId, font: BitmapFont) -> Option<Arc<BitmapFont>> {
    FONTS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id.raw(), Arc::new(font))
}

/// Forget the font registered as `id`; the caller frees its pages.
pub fn unregister(id: FontId) -> Option<Arc<BitmapFont>> {
    FONTS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id.raw())
}

/// The bitmap font registered as `id`. `None` for a TTF font's id.
pub fn get(id: FontId) -> Option<Arc<BitmapFont>> {
    if !is_bitmap(id) {
        return None;
    }
    FONTS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id.raw())
        .cloned()
}

/// The size `font` really draws at for `size`: a bitmap font's
/// [`BitmapFont::drawn_size`]; `size` for any other font.
pub fn drawn_size(font: Option<FontId>, size: f32) -> f32 {
    match font.and_then(get) {
        Some(f) => f.drawn_size(size),
        None => size,
    }
}

/// Draw `text` in `font` (`None`: the default font) with its baseline's
/// left end at `pos`: a bitmap font as sprites, any other through the
/// renderer's `draw_text_with_font` / `draw_text`.
pub fn draw_text(
    r: &mut dyn RenderingServer,
    font: Option<FontId>,
    text: &str,
    pos: Vec2,
    size: f32,
    color: Color,
) {
    match font {
        Some(id) => match get(id) {
            Some(f) => f.draw(r, text, pos, size, color),
            None => r.draw_text_with_font(id, text, pos, size, color),
        },
        None => r.draw_text(text, pos, size, color),
    }
}

/// The ink of `text` in `font`, as `measure_text` /
/// `measure_text_with_font`: a bitmap font measured here.
pub fn measure_text(
    r: &dyn RenderingServer,
    font: Option<FontId>,
    text: &str,
    size: f32,
) -> TextMetrics {
    match font {
        Some(id) => match get(id) {
            Some(f) => f.measure_text(text, size),
            None => r.measure_text_with_font(id, text, size),
        },
        None => r.measure_text(text, size),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MockRenderer, RecordedCall};

    /// An 8 px font: "A" 5×7, "g" with a descender, a space, a kerning.
    pub(crate) const FNT: &str = r#"info face="Tiny Pixel" size=-8 bold=0 italic=0 charset="" unicode=1 stretchH=100 smooth=0 aa=1 padding=0,0,0,0 spacing=1,1
common lineHeight=10 base=8 scaleW=64 scaleH=64 pages=1 packed=0
page id=0 file="tiny_0.png"
chars count=5
char id=32   x=0     y=0     width=0     height=0     xoffset=0     yoffset=8     xadvance=4     page=0  chnl=15
char id=65   x=1     y=1     width=5     height=7     xoffset=0     yoffset=1     xadvance=6     page=0  chnl=15
char id=103  x=7     y=1     width=4     height=7     xoffset=0     yoffset=3     xadvance=5     page=0  chnl=15
char id=77   x=12    y=1     width=5     height=7     xoffset=0     yoffset=1     xadvance=6     page=0  chnl=15
char id=63   x=18    y=1     width=4     height=7     xoffset=0     yoffset=1     xadvance=5     page=0  chnl=15
kernings count=1
kerning first=65 second=103 amount=-1
"#;

    fn font() -> BitmapFont {
        BitmapFont::new(BitmapFontData::parse(FNT).unwrap(), vec![TextureId::new(7)])
    }

    #[test]
    fn it_reads_a_bmfont_text_file() {
        let d = BitmapFontData::parse(FNT).unwrap();
        assert_eq!(d.face, "Tiny Pixel");
        assert_eq!(d.size, 8.0, "a negative info size is its absolute value");
        assert_eq!((d.line_height, d.base), (10.0, 8.0));
        assert_eq!(d.pages, vec!["tiny_0.png".to_string()]);
        assert_eq!(d.glyphs.len(), 5);
        let a = d.glyphs[&65];
        assert_eq!((a.x, a.y, a.width, a.height), (1.0, 1.0, 5.0, 7.0));
        assert_eq!((a.y_offset, a.x_advance), (1.0, 6.0));
        assert_eq!(d.kerning[&(65, 103)], -1.0);
    }

    #[test]
    fn a_file_that_is_not_a_font_says_why() {
        let e = BitmapFontData::parse("hello").unwrap_err();
        assert!(e.message.contains("common"), "{e}");
        let e = BitmapFontData::parse("common lineHeight=x base=1").unwrap_err();
        assert_eq!(e.line, 1);
        let no_page = "common lineHeight=8 base=6\nchar id=65 width=1 height=1";
        assert!(
            BitmapFontData::parse(no_page)
                .unwrap_err()
                .message
                .contains("page")
        );
        let bad_page = "common lineHeight=8 base=6\npage id=0 file=\"a.png\"\nchar id=65 page=2";
        assert!(
            BitmapFontData::parse(bad_page)
                .unwrap_err()
                .message
                .contains("page 2")
        );
    }

    #[test]
    fn a_page_number_no_font_has_is_an_error() {
        let with_page = |id: &str| {
            BitmapFontData::parse(&format!(
                "common lineHeight=8 base=6\npage id={id} file=a.png\nchar id=65 width=1 height=1"
            ))
        };
        for id in ["65536", "1e18", "inf"] {
            let e = with_page(id).unwrap_err();
            assert_eq!(e.line, 2, "{id}");
            assert!(e.message.contains("page"), "{e}");
        }
        assert_eq!(with_page("3").unwrap().pages.len(), 4);
    }

    #[test]
    fn without_an_info_size_the_line_height_is_the_size() {
        let d = BitmapFontData::parse("common lineHeight=12 base=9\npage id=0 file=a.png\nchar id=65 width=3 height=3 xadvance=4").unwrap();
        assert_eq!(d.size, 12.0);
        assert_eq!(d.pages, vec!["a.png".to_string()], "an unquoted file");
    }

    #[test]
    fn sizes_scale_by_whole_numbers() {
        let f = font();
        assert_eq!(f.scale_for(8.0), 1.0);
        assert_eq!(f.scale_for(16.0), 2.0);
        assert_eq!(f.scale_for(24.0), 3.0);
        assert_eq!(f.scale_for(20.0), 3.0, "2.5 rounds to 3");
        assert_eq!(f.scale_for(19.0), 2.0);
        assert_eq!(f.scale_for(3.0), 1.0, "never below 1");
        assert_eq!(f.drawn_size(19.0), 16.0);
    }

    #[test]
    fn a_line_measures_its_advances_and_the_full_line_ink() {
        let f = font();
        // A(6) - kerning 1 + g(5) = 10.
        let m = f.measure_line("Ag", 8.0);
        assert_eq!(m.width, 10.0);
        // The sample's ink: M's top at 1, g's bottom at 10.
        assert_eq!((m.height, m.offset_y), (9.0, 7.0));
        let m2 = f.measure_line("Ag", 16.0);
        assert_eq!((m2.width, m2.height, m2.offset_y), (20.0, 18.0, 14.0));
        assert_eq!(f.measure_line("", 8.0), TextMetrics::default());
        // A line with no descender keeps the full line's height.
        assert_eq!(f.measure_line("A", 8.0).height, 9.0);
        // Its own ink does not.
        assert_eq!(f.measure_text("A", 8.0).height, 7.0);
        // An unknown letter draws as `?`.
        assert_eq!(f.measure_line("Z", 8.0).width, 5.0);
    }

    #[test]
    fn glyphs_are_cut_from_the_atlas_on_whole_units() {
        let f = font();
        let q = f.quads("A g", Vec2::new(10.0, 21.0), 16.0);
        assert_eq!(q.len(), 2, "the space draws nothing");
        // Baseline at (10, 21), the line's top 16 above it.
        assert_eq!(q[0].1, Rect::new(10.0, 7.0, 10.0, 14.0));
        assert_eq!(q[0].2, Rect::new(1.0, 1.0, 5.0, 7.0));
        // A(6) + space(4), no kerning between A and space: pen at 10.
        assert_eq!(q[1].1, Rect::new(30.0, 11.0, 8.0, 14.0));
        assert_eq!(q[1].0, TextureId::new(7));
    }

    #[test]
    fn registered_fonts_measure_and_draw_through_the_renderer() {
        let id = register(font());
        assert!(is_bitmap(id) && get(id).is_some());
        assert!(get(FontId::new(3)).is_none(), "a backend's font");
        let mut r = MockRenderer::new();
        let m = r.measure_line(Some(id), "Ag", 8.0);
        assert_eq!(m.width, 10.0, "measure_line knows bitmap fonts");
        draw_text(&mut r, Some(id), "Ag", Vec2::new(0.0, 8.0), 8.0, Color::RED);
        let sprites: Vec<_> = r
            .take_calls()
            .into_iter()
            .filter_map(|c| match c {
                RecordedCall::DrawSprite {
                    texture, src, tint, ..
                } => Some((texture, src, tint)),
                _ => None,
            })
            .collect();
        assert_eq!(sprites.len(), 2);
        assert_eq!(
            sprites[0],
            (
                TextureId::new(7),
                Some(Rect::new(1.0, 1.0, 5.0, 7.0)),
                Color::RED
            )
        );
        assert_eq!(drawn_size(Some(id), 17.0), 16.0);
        assert_eq!(drawn_size(None, 17.0), 17.0);
        // A TTF font draws as it always did.
        draw_text(
            &mut r,
            Some(FontId::new(3)),
            "Ag",
            Vec2::ZERO,
            8.0,
            Color::RED,
        );
        assert!(matches!(
            r.take_calls()[..],
            [RecordedCall::DrawTextWithFont { .. }]
        ));
        // Under a pushed transform the baseline lands on whole units of
        // the space drawn in.
        r.push_transform(glam::Affine2::from_translation(Vec2::new(0.3, 0.6)));
        draw_text(&mut r, Some(id), "A", Vec2::new(10.0, 8.0), 8.0, Color::RED);
        let dst = r.take_calls().into_iter().find_map(|c| match c {
            RecordedCall::DrawSprite { dst, .. } => Some(dst),
            _ => None,
        });
        let dst = dst.expect("a glyph");
        assert!(
            (dst.x - 10.0).abs() < 1e-4 && (dst.y - 2.0).abs() < 1e-4,
            "{dst:?}"
        );
        assert!(unregister(id).is_some());
        assert!(get(id).is_none());
    }
}
