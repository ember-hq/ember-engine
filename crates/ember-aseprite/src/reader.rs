//! The file reader: header, frames, chunks, then the drawing of each
//! frame.

use crate::model::{
    AseFile, AseFrame, AseLayer, AseSlice, AseTag, BlendMode, ColorDepth, Direction, LayerKind,
    SliceKey,
};
use crate::{AseError, render};

const FILE_MAGIC: u16 = 0xA5E0;
const FRAME_MAGIC: u16 = 0xF1FA;

/// The biggest canvas side, and the most bytes all frames may take.
const MAX_SIDE: u32 = 16384;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Reads little-endian values, failing (not panicking) at the end.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], AseError> {
        let end = self.pos.checked_add(n).ok_or(AseError::Truncated(what))?;
        let out = self
            .data
            .get(self.pos..end)
            .ok_or(AseError::Truncated(what))?;
        self.pos = end;
        Ok(out)
    }

    fn skip(&mut self, n: usize, what: &'static str) -> Result<(), AseError> {
        self.take(n, what).map(|_| ())
    }

    fn u8(&mut self, what: &'static str) -> Result<u8, AseError> {
        Ok(self.take(1, what)?[0])
    }

    fn u16(&mut self, what: &'static str) -> Result<u16, AseError> {
        let b = self.take(2, what)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i16(&mut self, what: &'static str) -> Result<i16, AseError> {
        Ok(self.u16(what)? as i16)
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, AseError> {
        let b = self.take(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self, what: &'static str) -> Result<i32, AseError> {
        Ok(self.u32(what)? as i32)
    }

    /// A string: a word of length, then that many bytes of UTF-8.
    fn string(&mut self, what: &'static str) -> Result<String, AseError> {
        let n = self.u16(what)? as usize;
        Ok(String::from_utf8_lossy(self.take(n, what)?).into_owned())
    }

    fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }
}

/// A cel's pixels as the file stores them.
struct Cel {
    layer: usize,
    x: i32,
    y: i32,
    opacity: u8,
    z: i16,
    kind: CelKind,
}

enum CelKind {
    Pixels {
        w: u32,
        h: u32,
        data: Vec<u8>,
    },
    /// Same pixels as this earlier frame's cel on the same layer.
    Linked(usize),
    /// A tilemap cel: not drawn.
    Skipped,
}

/// Which chunk a following user-data chunk belongs to.
#[derive(Clone, Copy)]
enum Target {
    None,
    Layer(usize),
    Tags { next: usize },
    Slice(usize),
}

pub(crate) fn parse(bytes: &[u8]) -> Result<AseFile, AseError> {
    let mut c = Cursor::new(bytes);
    c.skip(4, "file size")?;
    if c.u16("magic number")? != FILE_MAGIC {
        return Err(AseError::NotAseprite);
    }
    let frame_count = c.u16("frame count")? as usize;
    let width = u32::from(c.u16("width")?);
    let height = u32::from(c.u16("height")?);
    let depth = match c.u16("colour depth")? {
        32 => ColorDepth::Rgba,
        16 => ColorDepth::Grayscale,
        8 => ColorDepth::Indexed,
        other => return Err(AseError::Unsupported(format!("{other} bits per pixel"))),
    };
    let flags = c.u32("flags")?;
    c.skip(2 + 4 + 4, "speed")?;
    let transparent_index = c.u8("transparent index")?;
    c.skip(3, "header")?;
    let colors = c.u16("colour count")?;
    let (pw, ph) = (c.u8("pixel width")?, c.u8("pixel height")?);
    c.skip(2 + 2 + 2 + 2 + 84, "header")?;
    let layer_opacity_valid = flags & 1 != 0;
    let group_opacity_valid = flags & 2 != 0;

    if width == 0 || height == 0 || frame_count == 0 {
        return Err(AseError::Corrupt(
            "the canvas or the frame count is 0".into(),
        ));
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(AseError::TooBig(format!("{width} × {height} pixels")));
    }
    let (sheet_w, sheet_h) = crate::model::sheet_size(width, height, frame_count as u32);
    if sheet_w.max(sheet_h) > u64::from(crate::SHEET_MAX_SIDE) {
        return Err(AseError::TooBig(format!(
            "{frame_count} frames of {width} × {height} pixels make a sheet of {sheet_w} × {sheet_h}, over {} on a side",
            crate::SHEET_MAX_SIDE
        )));
    }
    let frame_bytes = u64::from(width) * u64::from(height) * 4;
    if frame_bytes * frame_count as u64 > MAX_BYTES {
        return Err(AseError::TooBig(format!(
            "{frame_count} frames of {width} × {height} pixels"
        )));
    }

    let mut file = AseFile {
        width,
        height,
        color_depth: depth,
        frames: Vec::with_capacity(frame_count),
        layers: Vec::new(),
        tags: Vec::new(),
        slices: Vec::new(),
        palette: vec![[0, 0, 0, 255]; usize::from(colors.min(256))],
        transparent_index,
        pixel_ratio: if pw == 0 || ph == 0 { (1, 1) } else { (pw, ph) },
    };
    let mut all_cels: Vec<Vec<Cel>> = Vec::with_capacity(frame_count);
    let mut budget = MAX_BYTES;
    // The old palette chunks are only read when the file has no new one.
    let mut new_palette = false;

    for _ in 0..frame_count {
        let frame_size = c.u32("frame size")? as usize;
        // The size counts its own four bytes.
        let frame_start = c.pos - 4;
        if c.u16("frame magic")? != FRAME_MAGIC {
            return Err(AseError::Corrupt(
                "a frame has no frame magic number".into(),
            ));
        }
        let old_chunks = c.u16("chunk count")?;
        let duration = c.u16("frame duration")?;
        c.skip(2, "frame header")?;
        let new_chunks = c.u32("chunk count")?;
        let chunks = if new_chunks == 0 {
            u32::from(old_chunks)
        } else {
            new_chunks
        };
        let frame_end = frame_start
            .checked_add(frame_size)
            .filter(|&e| e <= bytes.len() && frame_size >= 16)
            .ok_or(AseError::Truncated("a frame"))?;

        let mut cels = Vec::new();
        let mut target = Target::None;
        for _ in 0..chunks {
            if c.pos + 6 > frame_end {
                return Err(AseError::Truncated("a chunk header"));
            }
            let size = c.u32("chunk size")? as usize;
            let kind = c.u16("chunk type")?;
            let body_len = size
                .checked_sub(6)
                .filter(|n| c.pos + n <= frame_end)
                .ok_or(AseError::Truncated("a chunk"))?;
            let mut body = Cursor::new(c.take(body_len, "a chunk")?);
            match kind {
                0x2004 => {
                    let layer = read_layer(&mut body, layer_opacity_valid, group_opacity_valid)?;
                    file.layers.push(layer);
                    target = Target::Layer(file.layers.len() - 1);
                }
                0x2005 => {
                    if let Some(cel) = read_cel(&mut body, depth, file.layers.len(), &mut budget)? {
                        cels.push(cel);
                    }
                    target = Target::None;
                }
                0x2018 => {
                    let first = file.tags.len();
                    read_tags(&mut body, &mut file.tags)?;
                    target = Target::Tags { next: first };
                }
                0x2022 => {
                    file.slices.push(read_slice(&mut body)?);
                    target = Target::Slice(file.slices.len() - 1);
                }
                0x2019 => {
                    read_palette(&mut body, &mut file.palette)?;
                    new_palette = true;
                }
                0x0004 if !new_palette => {
                    read_old_palette(&mut body, &mut file.palette, false)?;
                }
                0x0011 if !new_palette => {
                    read_old_palette(&mut body, &mut file.palette, true)?;
                }
                0x2020 => {
                    let text = read_user_text(&mut body)?;
                    apply_user_data(&mut file, &mut target, text);
                }
                // Colour profile, external files, mask, path, tileset
                // and the rest: not needed to draw.
                _ => {}
            }
        }
        c.pos = frame_end;

        let rgba = draw_frame(&file, &cels, &all_cels, width, height)?;
        file.frames.push(AseFrame {
            duration_ms: duration.max(1),
            rgba,
        });
        all_cels.push(cels);
    }
    Ok(file)
}

/// The header says whether the opacity of layers (flag 1) and of groups
/// (flag 2) is to be read; one that is not counts as opaque.
fn read_layer(
    c: &mut Cursor,
    layer_opacity_valid: bool,
    group_opacity_valid: bool,
) -> Result<AseLayer, AseError> {
    let flags = c.u16("layer flags")?;
    let kind = match c.u16("layer type")? {
        0 => LayerKind::Image,
        1 => LayerKind::Group,
        2 => LayerKind::Tilemap,
        other => return Err(AseError::Corrupt(format!("layer type {other}"))),
    };
    let child_level = c.u16("layer level")?;
    c.skip(4, "layer size")?;
    let blend = BlendMode::from_code(c.u16("layer blend mode")?);
    let opacity = c.u8("layer opacity")?;
    c.skip(3, "layer")?;
    let name = c.string("layer name")?;
    Ok(AseLayer {
        name,
        kind,
        visible: flags & 1 != 0,
        reference: flags & 64 != 0,
        background: flags & 8 != 0,
        child_level,
        blend,
        opacity: match kind {
            LayerKind::Group if group_opacity_valid => opacity,
            LayerKind::Group => 255,
            _ if layer_opacity_valid => opacity,
            _ => 255,
        },
        user_data: None,
    })
}

fn bytes_per_pixel(depth: ColorDepth) -> usize {
    match depth {
        ColorDepth::Rgba => 4,
        ColorDepth::Grayscale => 2,
        ColorDepth::Indexed => 1,
    }
}

/// `budget` is what is left of [`MAX_BYTES`] for the pixels of every cel
/// read so far: a small file cannot unpack into gigabytes.
fn read_cel(
    c: &mut Cursor,
    depth: ColorDepth,
    layers: usize,
    budget: &mut u64,
) -> Result<Option<Cel>, AseError> {
    let layer = usize::from(c.u16("cel layer")?);
    let x = i32::from(c.i16("cel x")?);
    let y = i32::from(c.i16("cel y")?);
    let opacity = c.u8("cel opacity")?;
    let kind = c.u16("cel type")?;
    let z = c.i16("cel z-index")?;
    c.skip(5, "cel")?;
    if layer >= layers {
        return Err(AseError::Corrupt(format!(
            "a cel is on layer {layer}, which does not exist"
        )));
    }
    let bpp = bytes_per_pixel(depth);
    let kind = match kind {
        0 | 2 => {
            let (w, h) = (
                u32::from(c.u16("cel width")?),
                u32::from(c.u16("cel height")?),
            );
            if w > MAX_SIDE || h > MAX_SIDE {
                return Err(AseError::TooBig(format!("a cel of {w} × {h} pixels")));
            }
            let want = w as usize * h as usize * bpp;
            *budget = budget.checked_sub(want as u64).ok_or_else(|| {
                AseError::TooBig("the cels hold more pixels than a sprite may".into())
            })?;
            let data = if kind == 0 {
                c.take(want, "cel pixels")?.to_vec()
            } else {
                let out = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(c.rest(), want)
                    .map_err(|e| {
                    AseError::Corrupt(format!("cel pixels do not unpack: {e:?}"))
                })?;
                if out.len() != want {
                    return Err(AseError::Corrupt(format!(
                        "a cel of {w} × {h} has {} bytes of pixels, not {want}",
                        out.len()
                    )));
                }
                out
            };
            CelKind::Pixels { w, h, data }
        }
        1 => CelKind::Linked(usize::from(c.u16("cel link")?)),
        3 => CelKind::Skipped,
        other => return Err(AseError::Corrupt(format!("cel type {other}"))),
    };
    Ok(Some(Cel {
        layer,
        x,
        y,
        opacity,
        z,
        kind,
    }))
}

fn read_tags(c: &mut Cursor, tags: &mut Vec<AseTag>) -> Result<(), AseError> {
    let n = c.u16("tag count")?;
    c.skip(8, "tags")?;
    for _ in 0..n {
        let from = c.u16("tag from")?;
        let to = c.u16("tag to")?;
        let direction = match c.u8("tag direction")? {
            1 => Direction::Reverse,
            2 => Direction::PingPong,
            3 => Direction::PingPongReverse,
            _ => Direction::Forward,
        };
        let repeat = c.u16("tag repeat")?;
        c.skip(6, "tag")?;
        let rgb = c.take(3, "tag colour")?;
        let color = [rgb[0], rgb[1], rgb[2]];
        c.skip(1, "tag")?;
        let name = c.string("tag name")?;
        tags.push(AseTag {
            name,
            from,
            to,
            direction,
            repeat,
            color,
            user_data: None,
        });
    }
    Ok(())
}

fn read_slice(c: &mut Cursor) -> Result<AseSlice, AseError> {
    let n = c.u32("slice key count")?;
    let flags = c.u32("slice flags")?;
    c.skip(4, "slice")?;
    let name = c.string("slice name")?;
    let mut keys = Vec::new();
    for _ in 0..n {
        let frame = c.u32("slice frame")?;
        let (x, y) = (c.i32("slice x")?, c.i32("slice y")?);
        let (w, h) = (c.u32("slice width")?, c.u32("slice height")?);
        let center = if flags & 1 != 0 {
            Some((
                c.i32("nine-patch x")?,
                c.i32("nine-patch y")?,
                c.u32("nine-patch width")?,
                c.u32("nine-patch height")?,
            ))
        } else {
            None
        };
        let pivot = if flags & 2 != 0 {
            Some((c.i32("pivot x")?, c.i32("pivot y")?))
        } else {
            None
        };
        keys.push(SliceKey {
            frame,
            x,
            y,
            w,
            h,
            center,
            pivot,
        });
    }
    if keys.is_empty() {
        return Err(AseError::Corrupt(format!("slice `{name}` has no key")));
    }
    Ok(AseSlice {
        name,
        keys,
        user_data: None,
    })
}

/// New palette chunk: first and last entry, then each as RGBA and an
/// optional name.
fn read_palette(c: &mut Cursor, palette: &mut Vec<[u8; 4]>) -> Result<(), AseError> {
    let size = c.u32("palette size")? as usize;
    let first = c.u32("palette first")? as usize;
    let last = c.u32("palette last")? as usize;
    c.skip(8, "palette")?;
    if size > 65536 || last < first || last >= 65536 {
        return Err(AseError::Corrupt("palette range".into()));
    }
    if palette.len() < size {
        palette.resize(size, [0, 0, 0, 255]);
    }
    for i in first..=last {
        let flags = c.u16("palette entry")?;
        let rgba = c.take(4, "palette colour")?;
        if flags & 1 != 0 {
            c.string("palette colour name")?;
        }
        if i >= palette.len() {
            palette.resize(i + 1, [0, 0, 0, 255]);
        }
        palette[i] = [rgba[0], rgba[1], rgba[2], rgba[3]];
    }
    Ok(())
}

/// The two old palette chunks: packets of "skip n, then n colours of
/// RGB" (0 colours is 256). `six_bit` colours go 0..=63. Colours past
/// the 256th are left out: an index is one byte.
fn read_old_palette(
    c: &mut Cursor,
    palette: &mut Vec<[u8; 4]>,
    six_bit: bool,
) -> Result<(), AseError> {
    let packets = c.u16("palette packets")?;
    let mut at = 0usize;
    for _ in 0..packets {
        at += usize::from(c.u8("palette skip")?);
        let n = match c.u8("palette count")? {
            0 => 256,
            n => usize::from(n),
        };
        for _ in 0..n {
            let rgb = c.take(3, "palette colour")?;
            if at >= 256 {
                continue;
            }
            let up = |v: u8| if six_bit { (v << 2) | (v >> 4) } else { v };
            if at >= palette.len() {
                palette.resize(at + 1, [0, 0, 0, 255]);
            }
            palette[at] = [up(rgb[0]), up(rgb[1]), up(rgb[2]), 255];
            at += 1;
        }
    }
    Ok(())
}

/// The text of a user-data chunk (its colour and properties are not
/// kept).
fn read_user_text(c: &mut Cursor) -> Result<Option<String>, AseError> {
    let flags = c.u32("user data flags")?;
    if flags & 1 != 0 {
        Ok(Some(c.string("user data text")?))
    } else {
        Ok(None)
    }
}

fn apply_user_data(file: &mut AseFile, target: &mut Target, text: Option<String>) {
    match target {
        Target::Layer(i) => file.layers[*i].user_data = text,
        Target::Slice(i) => file.slices[*i].user_data = text,
        Target::Tags { next } => {
            if let Some(tag) = file.tags.get_mut(*next) {
                tag.user_data = text;
                *next += 1;
            }
        }
        Target::None => {}
    }
}

/// Pixel `i` of a cel as RGBA, where the file's colour depth is read
/// with the palette as it stands.
fn cel_pixel(
    data: &[u8],
    i: usize,
    depth: ColorDepth,
    palette: &[[u8; 4]],
    transparent: Option<u8>,
) -> [u8; 4] {
    match depth {
        ColorDepth::Rgba => [
            data[i * 4],
            data[i * 4 + 1],
            data[i * 4 + 2],
            data[i * 4 + 3],
        ],
        ColorDepth::Grayscale => {
            let (v, a) = (data[i * 2], data[i * 2 + 1]);
            [v, v, v, a]
        }
        ColorDepth::Indexed => {
            let index = data[i];
            if Some(index) == transparent {
                [0, 0, 0, 0]
            } else {
                palette
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or([0, 0, 0, 0])
            }
        }
    }
}

/// The group `index` sits in, if any: the nearest layer above it in the
/// list with a smaller child level.
fn parent_of(file: &AseFile, index: usize) -> Option<usize> {
    let level = file.layers[index].child_level;
    (0..index)
        .rev()
        .find(|&i| file.layers[i].child_level < level)
}

/// A group drawn on its own picture first, then laid at its opacity, as
/// Aseprite does: two overlapping children of a half-clear group show
/// half clear, not three quarters. An opaque group needs no picture.
fn isolated(file: &AseFile, index: usize) -> bool {
    let layer = &file.layers[index];
    layer.kind == LayerKind::Group && layer.opacity < 255
}

/// The isolated group closest to `scope` on the way up from `layer`
/// (`scope` itself left out): the cel is drawn inside that group's
/// picture.
fn isolated_under(file: &AseFile, layer: usize, scope: Option<usize>) -> Option<usize> {
    let mut found = None;
    let mut at = parent_of(file, layer);
    while let Some(g) = at {
        if Some(g) == scope {
            break;
        }
        if isolated(file, g) {
            found = Some(g);
        }
        at = parent_of(file, g);
    }
    found
}

/// A cel to draw, with its pixels found (linked cels followed).
struct Placed<'a> {
    layer: usize,
    x: i32,
    y: i32,
    opacity: u8,
    w: u32,
    h: u32,
    data: &'a [u8],
}

fn draw_frame(
    file: &AseFile,
    cels: &[Cel],
    earlier: &[Vec<Cel>],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, AseError> {
    // Bottom to top: layer number plus z-index, then z-index.
    let mut order: Vec<&Cel> = cels.iter().collect();
    order.sort_by_key(|c| (c.layer as i32 + i32::from(c.z), c.z));
    let mut placed = Vec::new();
    for cel in order {
        let layer = &file.layers[cel.layer];
        if layer.kind != LayerKind::Image || layer.reference || !file.layer_visible(cel.layer) {
            continue;
        }
        let (w, h, data) = match &cel.kind {
            CelKind::Pixels { w, h, data } => (*w, *h, data.as_slice()),
            CelKind::Linked(frame) => earlier
                .get(*frame)
                .and_then(|f| f.iter().find(|c| c.layer == cel.layer))
                .and_then(|c| match &c.kind {
                    CelKind::Pixels { w, h, data } => Some((*w, *h, data.as_slice())),
                    _ => None,
                })
                .ok_or_else(|| {
                    AseError::Corrupt(format!(
                        "a cel links to frame {frame}, which has no picture on its layer"
                    ))
                })?,
            CelKind::Skipped => continue,
        };
        placed.push(Placed {
            layer: cel.layer,
            x: cel.x,
            y: cel.y,
            opacity: cel.opacity,
            w,
            h,
            data,
        });
    }
    let mut out = vec![0u8; width as usize * height as usize * 4];
    let all: Vec<&Placed> = placed.iter().collect();
    draw_scope(file, &all, None, &mut out, width, height);
    Ok(out)
}

/// Draw `cels` (bottom to top) into `out`, the picture of the group
/// `scope` (the canvas for `None`). An isolated group inside is drawn
/// on its own picture where its first cel comes, then laid on `out`.
fn draw_scope(
    file: &AseFile,
    cels: &[&Placed],
    scope: Option<usize>,
    out: &mut [u8],
    width: u32,
    height: u32,
) {
    let mut done = vec![false; cels.len()];
    for i in 0..cels.len() {
        if done[i] {
            continue;
        }
        let cel = cels[i];
        if let Some(group) = isolated_under(file, cel.layer, scope) {
            let inside: Vec<usize> = (i..cels.len())
                .filter(|&j| !done[j] && isolated_under(file, cels[j].layer, scope) == Some(group))
                .collect();
            let members: Vec<&Placed> = inside.iter().map(|&j| cels[j]).collect();
            for j in inside {
                done[j] = true;
            }
            let mut picture = vec![0u8; out.len()];
            draw_scope(file, &members, Some(group), &mut picture, width, height);
            let opacity = file.layers[group].opacity;
            let (out_px, _) = out.as_chunks_mut::<4>();
            for (back, src) in out_px.iter_mut().zip(picture.as_chunks::<4>().0) {
                if src[3] != 0 {
                    *back = render::over(*back, *src, BlendMode::Normal, opacity);
                }
            }
            continue;
        }
        done[i] = true;
        draw_cel(file, cel, out, width, height);
    }
}

fn draw_cel(file: &AseFile, cel: &Placed, out: &mut [u8], width: u32, height: u32) {
    let layer = &file.layers[cel.layer];
    // The index that is clear counts on every layer but the background.
    let transparent = (!layer.background).then_some(file.transparent_index);
    let opacity = ((u32::from(cel.opacity) * u32::from(layer.opacity) + 127) / 255) as u8;
    // Only the part of the cel on the canvas is read: a huge cel linked
    // into many frames costs what it shows.
    let rows = (-cel.y).max(0)..(height as i32 - cel.y).min(cel.h as i32);
    let cols = (-cel.x).max(0)..(width as i32 - cel.x).min(cel.w as i32);
    for row in rows {
        let y = cel.y + row;
        for col in cols.clone() {
            let x = cel.x + col;
            let i = (row as usize) * cel.w as usize + col as usize;
            let src = cel_pixel(cel.data, i, file.color_depth, &file.palette, transparent);
            if src[3] == 0 {
                continue;
            }
            let at = (y as usize * width as usize + x as usize) * 4;
            let back = [out[at], out[at + 1], out[at + 2], out[at + 3]];
            out[at..at + 4].copy_from_slice(&render::over(back, src, layer.blend, opacity));
        }
    }
}
