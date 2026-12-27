//! Where each word of a Help page goes at a width (ADR-117): runs of
//! text, filled shapes (code backgrounds, table lines, a quote's bar),
//! the boxes of links and the heights of headings. It knows nothing of
//! the renderer: text is measured through a function, so it is tested
//! with made-up widths and drawn by `app::help_view`.

use super::markdown::{Align, Block, Item, Marker, Span, Style, plain_text};
use ember_core::math::Rect;
use glam::Vec2;

/// A face of the editor's fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Body,
    Strong,
    Mono,
}

/// A colour of the theme, picked when drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Text,
    Strong,
    Secondary,
    Link,
    Code,
    /// A callout's title, in its kind's colour.
    Tone(Tone),
}

/// A callout's colour, by its kind (Obsidian's groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    /// note, info, todo
    Note,
    /// tip, hint, important, success, check, done
    Tip,
    /// warning, caution, attention, question, help, faq
    Warning,
    /// danger, error, bug, failure, fail, missing
    Danger,
    /// quote, cite, example, abstract, summary, tldr, and the rest
    Quiet,
}

impl Tone {
    pub fn of(kind: &str) -> Self {
        match kind {
            "note" | "info" | "todo" => Self::Note,
            "tip" | "hint" | "important" | "success" | "check" | "done" => Self::Tip,
            "warning" | "caution" | "attention" | "question" | "help" | "faq" => Self::Warning,
            "danger" | "error" | "bug" | "failure" | "fail" | "missing" => Self::Danger,
            _ => Self::Quiet,
        }
    }
}

/// A filled shape's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// Under inline code and code blocks.
    Code,
    /// A table's head row.
    Head,
    /// A rule, a table's lines, a quote's bar.
    Line,
    /// A note's property block.
    Props,
    /// A callout's ground and its bar.
    Callout(Tone),
    CalloutBar(Tone),
    /// A task's box: empty, or ticked.
    TaskBox,
    TaskDone,
    /// Where a picture that is not found would be.
    Missing,
}

/// The type sizes and the spacing a page is laid out with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub body: f32,
    pub code: f32,
    pub h1: f32,
    pub h2: f32,
    pub h3: f32,
}

impl Metrics {
    /// The editor's scale: 13 px body, 15 px titles, 11 px captions.
    pub fn from_sizes(body: f32, large: f32, small: f32) -> Self {
        Self {
            body,
            code: (small + body) / 2.0,
            h1: large + 3.0,
            h2: large,
            h3: body,
        }
    }

    /// The line height at a type size.
    pub fn line(size: f32) -> f32 {
        (size * 1.5).round()
    }
}

/// One run of text: its top-left, the line's height, its words.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub x: f32,
    pub top: f32,
    pub line_h: f32,
    pub text: String,
    pub font: Font,
    pub size: f32,
    pub ink: Ink,
    /// Its link's index in [`Laid::links`].
    pub link: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub fill: Fill,
    pub radius: f32,
}

/// A page laid out, from its top-left.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Laid {
    pub width: f32,
    pub height: f32,
    pub runs: Vec<Run>,
    pub shapes: Vec<Shape>,
    /// Each link's target, as written.
    pub links: Vec<String>,
    /// Where each link's words are, and its index in `links`.
    pub boxes: Vec<(Rect, usize)>,
    /// Each heading's anchor and its top.
    pub anchors: Vec<(String, f32)>,
    /// Each picture's rect and its target, as written.
    pub images: Vec<(Rect, String)>,
}

impl Laid {
    /// The link under `pos` (from the page's top-left).
    pub fn link_at(&self, pos: Vec2) -> Option<&str> {
        self.boxes
            .iter()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, i)| self.links[*i].as_str())
    }

    /// The top of the heading `anchor`.
    pub fn anchor(&self, anchor: &str) -> Option<f32> {
        self.anchors
            .iter()
            .find(|(a, _)| a == anchor)
            .map(|(_, y)| *y)
    }
}

/// Measures `text` in a font at a size: its width.
pub type Measure<'a> = dyn Fn(Font, f32, &str) -> f32 + 'a;

/// A picture's size in pixels by its target, `None` when not found.
pub type PictureSize<'a> = dyn Fn(&str) -> Option<Vec2> + 'a;

/// The size a picture is drawn at in a page `room` wide: whole times
/// its pixels when it fits (at most twice: pixel art stays crisp and a
/// small picture still reads), else scaled down to the width. `width`
/// is the one the note asks for (`![[a.png|320]]`).
pub fn picture_size(natural: Vec2, width: Option<u32>, room: f32) -> Vec2 {
    if natural.x <= 0.0 || natural.y <= 0.0 || room <= 0.0 {
        return Vec2::ZERO;
    }
    let want = width.map_or(natural.x * 2.0, |w| w as f32).min(room);
    let s = want / natural.x;
    let scale = if s >= 1.0 { s.floor() } else { s };
    (natural * scale).round().max(Vec2::ONE)
}

/// The room around a property block's and a callout's insides.
const BOX_PAD: f32 = 10.0;

/// Room between blocks, and around code and table cells.
const GAP: f32 = 12.0;
const ITEM_GAP: f32 = 4.0;
const INDENT: f32 = 18.0;
const CODE_PAD_X: f32 = 12.0;
const CODE_PAD_Y: f32 = 8.0;
const CELL_PAD_X: f32 = 8.0;
const CELL_PAD_Y: f32 = 5.0;
const QUOTE_PAD: f32 = 14.0;

/// A word, or a piece of one in another style, with whether a space
/// comes before it.
#[derive(Debug, Clone)]
struct Atom {
    text: String,
    style: Style,
    space: bool,
}

/// The atoms of `spans`; words split at spaces.
fn atoms(spans: &[Span]) -> Vec<Atom> {
    let mut out = Vec::new();
    let mut space = false;
    for s in spans {
        let mut word = String::new();
        for c in s.text.chars() {
            if c.is_whitespace() {
                if !word.is_empty() {
                    out.push(Atom {
                        text: std::mem::take(&mut word),
                        style: s.style.clone(),
                        space,
                    });
                }
                space = true;
            } else {
                word.push(c);
            }
        }
        if !word.is_empty() {
            out.push(Atom {
                text: word,
                style: s.style.clone(),
                space,
            });
            space = false;
        }
    }
    out
}

/// Atoms grouped into words that may not break (a word and the comma
/// after its code, say).
fn groups(atoms: Vec<Atom>) -> Vec<Vec<Atom>> {
    let mut out: Vec<Vec<Atom>> = Vec::new();
    for a in atoms {
        match out.last_mut() {
            Some(g) if !a.space => g.push(a),
            _ => out.push(vec![a]),
        }
    }
    out
}

struct Flow<'a> {
    m: &'a Metrics,
    measure: &'a Measure<'a>,
    laid: &'a mut Laid,
}

/// How text of `style` is drawn on a base of `font` and `ink`.
fn face(style: &Style, font: Font, ink: Ink, size: f32, m: &Metrics) -> (Font, Ink, f32) {
    if style.code {
        let ink = if style.link.is_some() {
            Ink::Link
        } else {
            Ink::Code
        };
        return (Font::Mono, ink, m.code.min(size));
    }
    let font = if style.strong { Font::Strong } else { font };
    let ink = if style.link.is_some() {
        Ink::Link
    } else if style.strong && ink == Ink::Text {
        Ink::Strong
    } else if style.em && ink == Ink::Text {
        Ink::Secondary
    } else {
        ink
    };
    (font, ink, size)
}

impl Flow<'_> {
    fn width(&self, a: &Atom, font: Font, ink: Ink, size: f32) -> f32 {
        let (f, _, s) = face(&a.style, font, ink, size, self.m);
        (self.measure)(f, s, &a.text)
    }

    fn link_index(&mut self, target: &str) -> usize {
        match self.laid.links.iter().position(|l| l == target) {
            Some(i) => i,
            None => {
                self.laid.links.push(target.to_string());
                self.laid.links.len() - 1
            }
        }
    }

    /// Put `text` at (`x`, `top`) in `atom`'s style.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, a: &Atom, text: &str, x: f32, top: f32, line_h: f32, base: (Font, Ink, f32)) {
        let (font, ink, size) = face(&a.style, base.0, base.1, base.2, self.m);
        let w = (self.measure)(font, size, text);
        let link = a.style.link.clone().map(|t| self.link_index(&t));
        if a.style.code {
            self.laid.shapes.push(Shape {
                rect: Rect::new(x - 3.0, top + 2.0, w + 6.0, line_h - 4.0),
                fill: Fill::Code,
                radius: 4.0,
            });
        }
        if let Some(l) = link {
            // One box for the words of a link on one line.
            match self.laid.boxes.last_mut() {
                Some((r, at)) if *at == l && r.y == top && x - (r.x + r.w) < 8.0 && x >= r.x => {
                    r.w = x + w - r.x;
                }
                _ => self.laid.boxes.push((Rect::new(x, top, w, line_h), l)),
            }
        }
        // Joined to the run before when it is the same style, on the
        // same line, right after it.
        if let Some(last) = self.laid.runs.last_mut()
            && last.top == top
            && last.font == font
            && last.ink == ink
            && last.size == size
            && last.link == link
            && !a.style.code
        {
            let end = last.x + (self.measure)(font, size, &last.text);
            let gap = x - end;
            let space = (self.measure)(font, size, " ");
            if (gap - space).abs() < 0.5 {
                last.text.push(' ');
                last.text.push_str(text);
                return;
            }
            if gap.abs() < 0.5 {
                last.text.push_str(text);
                return;
            }
        }
        self.laid.runs.push(Run {
            x,
            top,
            line_h,
            text: text.to_string(),
            font,
            size,
            ink,
            link,
        });
    }

    /// Lay `spans` out from `left` to `right`, the first line at `top`,
    /// in `base` (font, ink, size). Returns the bottom.
    fn text(
        &mut self,
        spans: &[Span],
        left: f32,
        right: f32,
        top: f32,
        base: (Font, Ink, f32),
    ) -> f32 {
        let (font, ink, size) = base;
        let line_h = Metrics::line(size);
        let space = (self.measure)(font, size, " ");
        let mut x = left;
        let mut y = top;
        let mut empty = true;
        for g in groups(atoms(spans)) {
            let widths: Vec<f32> = g.iter().map(|a| self.width(a, font, ink, size)).collect();
            let total: f32 = widths.iter().sum();
            let lead = if empty { 0.0 } else { space };
            // A hair of slack: widths summed in parts round differently.
            if !empty && x + lead + total > right + 0.5 {
                x = left;
                y += line_h;
                empty = true;
            }
            if !empty {
                x += space;
            }
            if total <= right - x + 0.5 || empty && total <= right - left + 0.5 {
                for (a, w) in g.iter().zip(&widths) {
                    self.put(a, &a.text, x, y, line_h, base);
                    x += w;
                }
            } else {
                // Wider than a line: cut it where the line ends.
                for a in &g {
                    let (f, _, s) = face(&a.style, font, ink, size, self.m);
                    let mut rest: &str = &a.text;
                    while !rest.is_empty() {
                        let room = right - x;
                        let mut cut = 0;
                        for (i, c) in rest.char_indices() {
                            let end = i + c.len_utf8();
                            if (self.measure)(f, s, &rest[..end]) > room && cut > 0 {
                                break;
                            }
                            cut = end;
                        }
                        if cut == 0 || ((self.measure)(f, s, &rest[..cut]) > room && x > left) {
                            x = left;
                            y += line_h;
                            continue;
                        }
                        self.put(a, &rest[..cut], x, y, line_h, base);
                        x += (self.measure)(f, s, &rest[..cut]);
                        rest = &rest[cut..];
                        if !rest.is_empty() {
                            x = left;
                            y += line_h;
                        }
                    }
                }
            }
            empty = false;
        }
        if empty && x == left && y == top {
            return top;
        }
        y + line_h
    }
}

/// The widths a table's columns take in `room`: their natural widths
/// when they fit (the last one stretched to fill), else at least their
/// longest word, the rest shared by how much more each wants.
pub fn column_widths(natural: &[f32], least: &[f32], room: f32) -> Vec<f32> {
    let total: f32 = natural.iter().sum();
    if total <= room {
        let mut w = natural.to_vec();
        if let Some(last) = w.last_mut() {
            *last += room - total;
        }
        return w;
    }
    let least_total: f32 = least.iter().sum();
    if least_total >= room {
        let k = if least_total > 0.0 {
            room / least_total
        } else {
            0.0
        };
        return least.iter().map(|w| w * k).collect();
    }
    let want: f32 = natural.iter().zip(least).map(|(n, l)| n - l).sum();
    natural
        .iter()
        .zip(least)
        .map(|(n, l)| {
            let share = if want > 0.0 { (n - l) / want } else { 0.0 };
            l + share * (room - least_total)
        })
        .collect()
}

/// Lay `blocks` out `width` wide.
pub fn lay_out(blocks: &[Block], width: f32, m: &Metrics, measure: &Measure) -> Laid {
    lay_out_with(blocks, width, m, measure, &|_| None)
}

/// Put `child` (laid out on its own) into `laid` at (`dx`, `dy`).
fn merge_in(laid: &mut Laid, child: Laid, dx: f32, dy: f32) {
    let at = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
    let mut link_map = Vec::with_capacity(child.links.len());
    for l in child.links {
        let i = match laid.links.iter().position(|x| *x == l) {
            Some(i) => i,
            None => {
                laid.links.push(l);
                laid.links.len() - 1
            }
        };
        link_map.push(i);
    }
    laid.runs.extend(child.runs.into_iter().map(|mut r| {
        r.x += dx;
        r.top += dy;
        r.link = r.link.map(|i| link_map[i]);
        r
    }));
    laid.shapes.extend(child.shapes.into_iter().map(|mut s| {
        s.rect = at(s.rect);
        s
    }));
    laid.boxes
        .extend(child.boxes.into_iter().map(|(r, i)| (at(r), link_map[i])));
    laid.anchors
        .extend(child.anchors.into_iter().map(|(a, y)| (a, y + dy)));
    laid.images
        .extend(child.images.into_iter().map(|(r, t)| (at(r), t)));
}

/// A list item's mark: a bullet, a number or a task's box. Returns the
/// x its words start at.
fn item_mark(f: &mut Flow, item: &Item, left: f32, y: f32) -> f32 {
    let m = f.m;
    let line_h = Metrics::line(m.body);
    if let Some(done) = item.task {
        let side = (m.body + 1.0).round();
        let top = (y + (line_h - side) / 2.0).round();
        f.laid.shapes.push(Shape {
            rect: Rect::new(left + 2.0, top, side, side),
            fill: if done { Fill::TaskDone } else { Fill::TaskBox },
            radius: 3.0,
        });
        return left + INDENT.max(side + 8.0);
    }
    let mark = match item.marker {
        Marker::Bullet if item.depth == 0 => "•".to_string(),
        Marker::Bullet if item.depth == 1 => "◦".to_string(),
        Marker::Bullet => "▪".to_string(),
        Marker::Number(n) => format!("{n}."),
    };
    let mark_w = (f.measure)(Font::Body, m.body, &mark);
    let text_x = left + INDENT.max(mark_w + 6.0);
    f.laid.runs.push(Run {
        x: left + 2.0,
        top: y,
        line_h,
        text: mark,
        font: Font::Body,
        size: m.body,
        ink: Ink::Secondary,
        link: None,
    });
    text_x
}

/// Lay `blocks` out `width` wide, pictures at the sizes `pictures`
/// gives (a note's, ADR-130).
pub fn lay_out_with(
    blocks: &[Block],
    width: f32,
    m: &Metrics,
    measure: &Measure,
    pictures: &PictureSize,
) -> Laid {
    let mut laid = Laid {
        width,
        ..Laid::default()
    };
    let mut y = 0.0;
    let body = (Font::Body, Ink::Text, m.body);
    for (i, block) in blocks.iter().enumerate() {
        let mut f = Flow {
            m,
            measure,
            laid: &mut laid,
        };
        match block {
            Block::Heading { level, spans, slug } => {
                let size = match level {
                    1 => m.h1,
                    2 => m.h2,
                    _ => m.h3,
                };
                if i > 0 {
                    y += match level {
                        1 | 2 => GAP * 1.5,
                        _ => GAP / 2.0,
                    };
                }
                f.laid.anchors.push((slug.clone(), y));
                y = f.text(spans, 0.0, width, y, (Font::Strong, Ink::Strong, size));
                y += ITEM_GAP;
            }
            Block::Paragraph(spans) => {
                y = f.text(spans, 0.0, width, y, body) + GAP;
            }
            Block::Quote(spans) => {
                let top = y;
                y = f.text(
                    spans,
                    QUOTE_PAD,
                    width,
                    y,
                    (Font::Body, Ink::Secondary, m.body),
                );
                f.laid.shapes.push(Shape {
                    rect: Rect::new(0.0, top, 3.0, y - top),
                    fill: Fill::Line,
                    radius: 1.5,
                });
                y += GAP;
            }
            Block::Rule => {
                f.laid.shapes.push(Shape {
                    rect: Rect::new(0.0, y + GAP / 2.0, width, 1.0),
                    fill: Fill::Line,
                    radius: 0.0,
                });
                y += GAP * 1.5;
            }
            Block::List(items) => {
                for item in items {
                    let left = f32::from(item.depth) * INDENT;
                    let text_x = item_mark(&mut f, item, left, y);
                    let ink = if item.task == Some(true) {
                        Ink::Secondary
                    } else {
                        Ink::Text
                    };
                    let bottom = f.text(&item.spans, text_x, width, y, (Font::Body, ink, m.body));
                    y = bottom.max(y + Metrics::line(m.body)) + ITEM_GAP;
                }
                y += GAP - ITEM_GAP;
            }
            Block::Code { text, .. } => {
                let line_h = Metrics::line(m.code);
                let top = y;
                let mut ly = y + CODE_PAD_Y;
                let right = width - CODE_PAD_X;
                for line in text.lines() {
                    let spans = [Span {
                        text: line.to_string(),
                        style: Style::default(),
                    }];
                    let indent: String = line.chars().take_while(|c| *c == ' ').collect();
                    let indent_w = measure(Font::Mono, m.code, &indent);
                    let bottom = f.text(
                        &spans,
                        CODE_PAD_X + indent_w,
                        right,
                        ly,
                        (Font::Mono, Ink::Code, m.code),
                    );
                    ly = bottom.max(ly + line_h);
                }
                let h = ly + CODE_PAD_Y - top;
                f.laid.shapes.insert(
                    0,
                    Shape {
                        rect: Rect::new(0.0, top, width, h),
                        fill: Fill::Code,
                        radius: 6.0,
                    },
                );
                y = top + h + GAP;
            }
            Block::Table {
                header,
                align,
                rows,
            } => {
                let cols = header
                    .len()
                    .max(rows.iter().map(Vec::len).max().unwrap_or(0));
                if cols == 0 {
                    continue;
                }
                let span_w = |spans: &[Span], font: Font, ink: Ink| -> (f32, f32) {
                    let space = measure(font, m.body, " ");
                    let mut total = 0.0;
                    let mut longest: f32 = 0.0;
                    for g in groups(atoms(spans)) {
                        let w: f32 = g
                            .iter()
                            .map(|a| {
                                let (f, _, s) = face(&a.style, font, ink, m.body, m);
                                measure(f, s, &a.text)
                            })
                            .sum();
                        longest = longest.max(w);
                        total += w + space;
                    }
                    ((total - space).max(0.0), longest)
                };
                let mut natural = vec![0.0f32; cols];
                let mut least = vec![0.0f32; cols];
                // A head of empty cells (`| | |`, a key–value table)
                // takes no row.
                let show_head = header.iter().any(|c| !plain_text(c).trim().is_empty());
                let all = std::iter::once((header, true))
                    .filter(|_| show_head)
                    .chain(rows.iter().map(|r| (r, false)));
                for (row, head) in all {
                    for (c, cell) in row.iter().enumerate().take(cols) {
                        let font = if head { Font::Strong } else { Font::Body };
                        let (n, l) = span_w(cell, font, Ink::Text);
                        natural[c] = natural[c].max(n + 2.0 * CELL_PAD_X);
                        least[c] = least[c].max(l.min(160.0) + 2.0 * CELL_PAD_X + 1.0);
                    }
                }
                let widths = column_widths(&natural, &least, width);
                let lefts: Vec<f32> = widths
                    .iter()
                    .scan(0.0, |x, w| {
                        let at = *x;
                        *x += w;
                        Some(at)
                    })
                    .collect();
                let top = y;
                let all = std::iter::once((header, true))
                    .filter(|_| show_head)
                    .chain(rows.iter().map(|r| (r, false)));
                let last = rows.len().saturating_sub(usize::from(!show_head));
                for (r, (row, head)) in all.enumerate() {
                    let row_top = y;
                    let mut bottom = y + Metrics::line(m.body);
                    let base = if head {
                        (Font::Strong, Ink::Strong, m.body)
                    } else {
                        body
                    };
                    let head_at = f.laid.shapes.len();
                    for (c, cell) in row.iter().enumerate().take(cols) {
                        let left = lefts[c] + CELL_PAD_X;
                        let right = lefts[c] + widths[c] - CELL_PAD_X;
                        let runs_before = f.laid.runs.len();
                        let b = f.text(cell, left, right, y + CELL_PAD_Y, base);
                        bottom = bottom.max(b);
                        // Right or centre: move the cell's one line.
                        let a = align.get(c).copied().unwrap_or_default();
                        if a != Align::Left && !plain_text(cell).is_empty() {
                            let runs = &mut f.laid.runs[runs_before..];
                            if runs.iter().all(|r| r.top == runs[0].top) {
                                let end = runs
                                    .last()
                                    .map(|r| r.x + measure(r.font, r.size, &r.text))
                                    .unwrap_or(left);
                                let slack = right - end;
                                let by = if a == Align::Right {
                                    slack
                                } else {
                                    slack / 2.0
                                };
                                for run in runs {
                                    run.x += by;
                                }
                            }
                        }
                    }
                    let h = bottom + CELL_PAD_Y - row_top;
                    if head {
                        f.laid.shapes.insert(
                            head_at.min(f.laid.shapes.len()),
                            Shape {
                                rect: Rect::new(0.0, row_top, width, h),
                                fill: Fill::Head,
                                radius: 0.0,
                            },
                        );
                    }
                    y = row_top + h;
                    if r < last {
                        f.laid.shapes.push(Shape {
                            rect: Rect::new(0.0, y, width, 1.0),
                            fill: Fill::Line,
                            radius: 0.0,
                        });
                    }
                }
                let _ = top;
                y += GAP;
            }
            Block::Image {
                target,
                alt,
                width: asked,
            } => match pictures(target).map(|n| picture_size(n, *asked, width)) {
                Some(size) if size.x > 0.0 => {
                    let rect = Rect::new(0.0, y, size.x, size.y);
                    f.laid.images.push((rect, target.clone()));
                    let l = f.link_index(target);
                    f.laid.boxes.push((rect, l));
                    y += size.y + GAP;
                }
                _ => {
                    let h = Metrics::line(m.body) + 2.0 * CODE_PAD_Y;
                    let words = if alt.is_empty() {
                        format!("Picture not found: {target}")
                    } else {
                        format!("Picture not found: {target} ({alt})")
                    };
                    let top = y;
                    let spans = [Span::plain(words)];
                    let bottom = f.text(
                        &spans,
                        CODE_PAD_X,
                        width - CODE_PAD_X,
                        y + CODE_PAD_Y,
                        (Font::Body, Ink::Secondary, m.body),
                    );
                    let h = h.max(bottom + CODE_PAD_Y - top);
                    f.laid.shapes.push(Shape {
                        rect: Rect::new(0.0, top, width, h),
                        fill: Fill::Missing,
                        radius: 6.0,
                    });
                    y = top + h + GAP;
                }
            },
            Block::Properties(props) => {
                if props.is_empty() {
                    continue;
                }
                let size = m.code;
                let line_h = Metrics::line(size);
                let key_w = props
                    .iter()
                    .map(|(k, _)| measure(Font::Body, size, k))
                    .fold(0.0f32, f32::max)
                    .min(width * 0.4);
                let value_x = BOX_PAD + key_w + GAP * 1.5;
                let top = y;
                let at = f.laid.shapes.len();
                let mut ly = y + BOX_PAD - 2.0;
                for (k, v) in props {
                    let key = [Span::plain(k.clone())];
                    f.text(
                        &key,
                        BOX_PAD,
                        BOX_PAD + key_w,
                        ly,
                        (Font::Body, Ink::Secondary, size),
                    );
                    let value = if v.is_empty() {
                        vec![Span::plain("—")]
                    } else {
                        vec![Span::plain(v.clone())]
                    };
                    let bottom = f.text(
                        &value,
                        value_x,
                        width - BOX_PAD,
                        ly,
                        (Font::Body, Ink::Text, size),
                    );
                    ly = bottom.max(ly + line_h);
                }
                let h = ly + BOX_PAD - 2.0 - top;
                f.laid.shapes.insert(
                    at,
                    Shape {
                        rect: Rect::new(0.0, top, width, h),
                        fill: Fill::Props,
                        radius: 6.0,
                    },
                );
                y = top + h + GAP * 1.5;
            }
            Block::Callout {
                kind,
                title,
                body: inner,
            } => {
                let tone = Tone::of(kind);
                let top = y;
                let at = f.laid.shapes.len();
                let left = BOX_PAD + 4.0;
                let right = width - BOX_PAD;
                let mut ly = f.text(
                    title,
                    left,
                    right,
                    y + BOX_PAD - 2.0,
                    (Font::Strong, Ink::Tone(tone), m.body),
                );
                if !inner.is_empty() {
                    ly += ITEM_GAP;
                    let child = lay_out_with(inner, (right - left).max(1.0), m, measure, pictures);
                    let h = child.height;
                    merge_in(f.laid, child, left, ly);
                    ly += h;
                }
                let h = ly + BOX_PAD - 2.0 - top;
                f.laid.shapes.insert(
                    at,
                    Shape {
                        rect: Rect::new(0.0, top, width, h),
                        fill: Fill::Callout(tone),
                        radius: 6.0,
                    },
                );
                f.laid.shapes.insert(
                    at + 1,
                    Shape {
                        rect: Rect::new(0.0, top, 3.0, h),
                        fill: Fill::CalloutBar(tone),
                        radius: 1.5,
                    },
                );
                y = top + h + GAP;
            }
        }
    }
    laid.height = (y - GAP).max(0.0);
    laid
}

#[cfg(test)]
mod tests {
    use super::super::markdown::{parse, parse_note};
    use super::*;

    /// Every char 1 wide, at any size (`Mono` too).
    fn chars(_: Font, _: f32, t: &str) -> f32 {
        t.chars().count() as f32
    }

    fn metrics() -> Metrics {
        Metrics {
            body: 10.0,
            code: 10.0,
            h1: 10.0,
            h2: 10.0,
            h3: 10.0,
        }
    }

    fn lines(laid: &Laid) -> Vec<String> {
        let mut tops: Vec<f32> = laid.runs.iter().map(|r| r.top).collect();
        tops.dedup();
        tops.iter()
            .map(|&t| {
                laid.runs
                    .iter()
                    .filter(|r| r.top == t)
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    }

    #[test]
    fn words_wrap_at_the_width_and_styles_keep_their_runs() {
        let laid = lay_out(&parse("aaa bb **cc** dd eeee"), 9.0, &metrics(), &chars);
        assert_eq!(lines(&laid), ["aaa bb|cc", "dd eeee"]);
        let line = Metrics::line(10.0);
        assert_eq!(laid.height, 2.0 * line);
        assert_eq!(laid.runs[1].font, Font::Strong);
        assert_eq!(laid.runs[1].x, 7.0);
    }

    #[test]
    fn a_word_wider_than_the_line_is_cut() {
        let laid = lay_out(&parse("abcdefghij"), 4.0, &metrics(), &chars);
        assert_eq!(lines(&laid), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn punctuation_stays_with_its_code() {
        let laid = lay_out(&parse("aa `bbb`, cc"), 6.0, &metrics(), &chars);
        // `bbb`, does not fit after aa: both go down together.
        assert_eq!(lines(&laid), ["aa", "bbb|,", "cc"]);
        assert!(laid.shapes.iter().any(|s| s.fill == Fill::Code));
    }

    #[test]
    fn links_have_boxes_and_headings_anchors() {
        let laid = lay_out(
            &parse("# Top\n\nsee [the page](p.md#x) now"),
            40.0,
            &metrics(),
            &chars,
        );
        assert_eq!(laid.links, ["p.md#x"]);
        assert_eq!(laid.anchor("top"), Some(0.0));
        let (rect, _) = laid.boxes[0];
        assert_eq!(rect.w, 8.0);
        assert_eq!(
            laid.link_at(Vec2::new(rect.x + 1.0, rect.y + 1.0)),
            Some("p.md#x")
        );
        assert_eq!(laid.link_at(Vec2::new(0.5, rect.y + 1.0)), None);
    }

    #[test]
    fn lists_indent_their_words_past_the_mark() {
        let laid = lay_out(&parse("- one\n  - two"), 40.0, &metrics(), &chars);
        let one = laid.runs.iter().find(|r| r.text == "one").unwrap();
        let two = laid.runs.iter().find(|r| r.text == "two").unwrap();
        assert_eq!(one.x, INDENT);
        assert_eq!(two.x, 2.0 * INDENT);
        assert!(laid.runs.iter().any(|r| r.text == "•"));
    }

    #[test]
    fn code_blocks_keep_indents_on_a_background() {
        let laid = lay_out(&parse("```\nif x\n    y\n```"), 40.0, &metrics(), &chars);
        let y = laid.runs.iter().find(|r| r.text == "y").unwrap();
        assert_eq!(y.x, CODE_PAD_X + 4.0);
        assert_eq!(y.font, Font::Mono);
        assert_eq!(laid.shapes[0].fill, Fill::Code);
        assert_eq!(laid.shapes[0].rect.w, 40.0);
    }

    #[test]
    fn table_columns_fit_or_share_the_room() {
        assert_eq!(
            column_widths(&[10.0, 20.0], &[5.0, 5.0], 40.0),
            [10.0, 30.0]
        );
        assert_eq!(
            column_widths(&[10.0, 30.0], &[10.0, 10.0], 30.0),
            [10.0, 20.0]
        );
        assert_eq!(
            column_widths(&[50.0, 50.0], &[20.0, 20.0], 20.0),
            [10.0, 10.0]
        );
        let laid = lay_out(
            &parse("| Call | What |\n|---|---|\n| `a` | one two three four five |"),
            50.0,
            &metrics(),
            &chars,
        );
        assert!(laid.shapes.iter().any(|s| s.fill == Fill::Head));
        let three = laid.runs.iter().find(|r| r.text.contains("three")).unwrap();
        assert!(three.x + three.text.chars().count() as f32 <= 50.0);
    }

    #[test]
    fn an_empty_page_has_no_height() {
        assert_eq!(lay_out(&[], 100.0, &metrics(), &chars).height, 0.0);
    }

    #[test]
    fn a_picture_is_drawn_whole_times_or_smaller_never_wider() {
        // Twice when there is room, once when only that fits.
        assert_eq!(
            picture_size(Vec2::new(64.0, 32.0), None, 500.0),
            Vec2::new(128.0, 64.0)
        );
        assert_eq!(
            picture_size(Vec2::new(640.0, 360.0), None, 800.0),
            Vec2::new(640.0, 360.0)
        );
        // Wider than the page: scaled to it.
        assert_eq!(
            picture_size(Vec2::new(2400.0, 1460.0), None, 600.0),
            Vec2::new(600.0, 365.0)
        );
        // The width the note asks for, at most the page's.
        assert_eq!(
            picture_size(Vec2::new(2400.0, 1460.0), Some(480), 600.0).x,
            480.0
        );
        assert_eq!(
            picture_size(Vec2::new(100.0, 50.0), Some(1000), 600.0).x,
            600.0
        );
    }

    #[test]
    fn a_notes_pictures_callouts_and_properties_take_their_room() {
        let blocks = parse_note(
            "---\ntitle: T\n---\n![[a.png]]\n\n![[gone.png]]\n\n> [!tip] Hi\n> [[Other]]",
        );
        let size = |t: &str| (t == "a.png").then_some(Vec2::new(40.0, 20.0));
        let laid = lay_out_with(&blocks, 100.0, &metrics(), &chars, &size);
        // The properties' ground, the missing picture's frame, the
        // callout's ground and bar.
        let fills: Vec<Fill> = laid.shapes.iter().map(|s| s.fill).collect();
        assert!(fills.contains(&Fill::Props));
        assert!(fills.contains(&Fill::Missing));
        assert!(fills.contains(&Fill::Callout(Tone::Tip)));
        assert!(fills.contains(&Fill::CalloutBar(Tone::Tip)));
        // The picture at twice its size, a link to itself.
        assert_eq!(laid.images.len(), 1);
        let (r, t) = &laid.images[0];
        assert_eq!((r.w, r.h, t.as_str()), (80.0, 40.0, "a.png"));
        assert_eq!(laid.link_at(Vec2::new(r.x + 1.0, r.y + 1.0)), Some("a.png"));
        // The callout's link, merged into the page's links.
        assert!(laid.links.iter().any(|l| l == "[[Other]]"));
        assert!(
            lines(&laid)
                .iter()
                .any(|l| l.contains("Picture not found: gone.png"))
        );
    }

    #[test]
    fn a_task_has_a_box_and_a_table_without_a_head_no_head_row() {
        let laid = lay_out(&parse("- [x] done\n- [ ] not"), 100.0, &metrics(), &chars);
        let boxes: Vec<Fill> = laid
            .shapes
            .iter()
            .map(|s| s.fill)
            .filter(|f| matches!(f, Fill::TaskBox | Fill::TaskDone))
            .collect();
        assert_eq!(boxes, [Fill::TaskDone, Fill::TaskBox]);
        let laid = lay_out(
            &parse("| | |\n|---|---|\n| a | b |"),
            100.0,
            &metrics(),
            &chars,
        );
        assert!(!laid.shapes.iter().any(|s| s.fill == Fill::Head));
    }
}
