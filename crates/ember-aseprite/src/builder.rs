//! A small writer for Aseprite files, so tests (and tools) can make
//! files they fully control without the Aseprite program.
//!
//! ```
//! use ember_aseprite::{AseFile, builder::AseBuilder};
//!
//! let mut b = AseBuilder::rgba(2, 1);
//! let layer = b.layer("body");
//! let frame = b.frame(120);
//! b.cel(frame, layer, 0, 0, 2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]);
//! b.tag("idle", 0, 0);
//! let file = AseFile::parse(&b.build()).unwrap();
//! assert_eq!(file.frames[0].rgba[..4], [255, 0, 0, 255]);
//! assert_eq!(file.clips()[0].name, "idle");
//! ```

use crate::{BlendMode, ColorDepth, Direction, SliceKey};

struct LayerSpec {
    name: String,
    group: bool,
    visible: bool,
    background: bool,
    level: u16,
    blend: u16,
    opacity: u8,
    user_data: Option<String>,
}

enum CelData {
    Raw,
    Compressed,
    Linked(u16),
}

struct CelSpec {
    layer: u16,
    x: i16,
    y: i16,
    opacity: u8,
    w: u16,
    h: u16,
    pixels: Vec<u8>,
    data: CelData,
}

struct TagSpec {
    name: String,
    from: u16,
    to: u16,
    direction: u8,
    repeat: u16,
    user_data: Option<String>,
}

struct SliceSpec {
    name: String,
    keys: Vec<SliceKey>,
    user_data: Option<String>,
}

/// Where a cel goes: its frame, layer and place.
#[derive(Debug, Clone, Copy)]
pub struct CelAt {
    pub frame: u16,
    pub layer: u16,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
}

/// Builds the bytes of a file, frame by frame.
pub struct AseBuilder {
    width: u16,
    height: u16,
    depth: ColorDepth,
    palette: Vec<[u8; 4]>,
    old_palette: bool,
    transparent_index: u8,
    layers: Vec<LayerSpec>,
    frames: Vec<(u16, Vec<CelSpec>)>,
    tags: Vec<TagSpec>,
    slices: Vec<SliceSpec>,
}

impl AseBuilder {
    /// A file of 32-bit colour, `width × height` pixels.
    pub fn rgba(width: u16, height: u16) -> Self {
        Self::new(width, height, ColorDepth::Rgba)
    }

    /// A file of 16-bit grayscale (a value and an alpha per pixel).
    pub fn grayscale(width: u16, height: u16) -> Self {
        Self::new(width, height, ColorDepth::Grayscale)
    }

    /// An indexed file with this palette; `transparent` is the index
    /// that is clear.
    pub fn indexed(width: u16, height: u16, palette: &[[u8; 4]], transparent: u8) -> Self {
        let mut b = Self::new(width, height, ColorDepth::Indexed);
        b.palette = palette.to_vec();
        b.transparent_index = transparent;
        b
    }

    fn new(width: u16, height: u16, depth: ColorDepth) -> Self {
        Self {
            width,
            height,
            depth,
            palette: Vec::new(),
            old_palette: false,
            transparent_index: 0,
            layers: Vec::new(),
            frames: Vec::new(),
            tags: Vec::new(),
            slices: Vec::new(),
        }
    }

    /// Write the palette with the old chunk (0x0004), as old versions
    /// of the program did.
    pub fn old_palette_chunk(&mut self) -> &mut Self {
        self.old_palette = true;
        self
    }

    /// A normal visible layer at the top; returns its number.
    pub fn layer(&mut self, name: &str) -> u16 {
        self.push_layer(name, false, 0)
    }

    /// A group: the layers added after it with `layer_in_group` are in it.
    pub fn group(&mut self, name: &str) -> u16 {
        self.push_layer(name, true, 0)
    }

    /// A layer inside `group` (one level deeper than it).
    pub fn layer_in_group(&mut self, name: &str, group: u16) -> u16 {
        let level = self.layers[usize::from(group)].level + 1;
        self.push_layer(name, false, level)
    }

    fn push_layer(&mut self, name: &str, group: bool, level: u16) -> u16 {
        self.layers.push(LayerSpec {
            name: name.into(),
            group,
            visible: true,
            background: false,
            level,
            blend: 0,
            opacity: 255,
            user_data: None,
        });
        (self.layers.len() - 1) as u16
    }

    /// Close the eye of `layer`.
    pub fn hide(&mut self, layer: u16) -> &mut Self {
        self.layers[usize::from(layer)].visible = false;
        self
    }

    pub fn background(&mut self, layer: u16) -> &mut Self {
        self.layers[usize::from(layer)].background = true;
        self
    }

    pub fn blend(&mut self, layer: u16, mode: BlendMode) -> &mut Self {
        self.layers[usize::from(layer)].blend = mode as u16;
        self
    }

    pub fn opacity(&mut self, layer: u16, opacity: u8) -> &mut Self {
        self.layers[usize::from(layer)].opacity = opacity;
        self
    }

    pub fn layer_user_data(&mut self, layer: u16, text: &str) -> &mut Self {
        self.layers[usize::from(layer)].user_data = Some(text.into());
        self
    }

    /// A frame that shows `duration_ms`; returns its number.
    pub fn frame(&mut self, duration_ms: u16) -> u16 {
        self.frames.push((duration_ms, Vec::new()));
        (self.frames.len() - 1) as u16
    }

    /// A cel of zlib-packed `pixels` (in the file's colour depth).
    pub fn cel_at(&mut self, at: CelAt, pixels: &[u8]) {
        self.push_cel(at, pixels, CelData::Compressed);
    }

    /// The same, stored without packing.
    pub fn cel_raw_at(&mut self, at: CelAt, pixels: &[u8]) {
        self.push_cel(at, pixels, CelData::Raw);
    }

    /// Shorthand for [`Self::cel_at`].
    #[allow(clippy::too_many_arguments)]
    pub fn cel(&mut self, frame: u16, layer: u16, x: i16, y: i16, w: u16, h: u16, pixels: &[u8]) {
        self.cel_at(
            CelAt {
                frame,
                layer,
                x,
                y,
                w,
                h,
            },
            pixels,
        );
    }

    /// A cel that shows the picture `layer` has in `from_frame`.
    pub fn cel_linked(&mut self, frame: u16, layer: u16, from_frame: u16) {
        let at = CelAt {
            frame,
            layer,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        self.push_cel(at, &[], CelData::Linked(from_frame));
    }

    fn push_cel(&mut self, at: CelAt, pixels: &[u8], data: CelData) {
        self.frames[usize::from(at.frame)].1.push(CelSpec {
            layer: at.layer,
            x: at.x,
            y: at.y,
            opacity: 255,
            w: at.w,
            h: at.h,
            pixels: pixels.to_vec(),
            data,
        });
    }

    /// Set the opacity of the cel put last in `frame`.
    pub fn last_cel_opacity(&mut self, frame: u16, opacity: u8) -> &mut Self {
        if let Some(c) = self.frames[usize::from(frame)].1.last_mut() {
            c.opacity = opacity;
        }
        self
    }

    /// A forward tag that plays for ever.
    pub fn tag(&mut self, name: &str, from: u16, to: u16) {
        self.tag_with(name, from, to, Direction::Forward, 0);
    }

    pub fn tag_with(&mut self, name: &str, from: u16, to: u16, direction: Direction, repeat: u16) {
        self.tags.push(TagSpec {
            name: name.into(),
            from,
            to,
            direction: direction as u8,
            repeat,
            user_data: None,
        });
    }

    /// Give the tag made last a user-data text.
    pub fn tag_user_data(&mut self, text: &str) -> &mut Self {
        if let Some(t) = self.tags.last_mut() {
            t.user_data = Some(text.into());
        }
        self
    }

    /// A slice with one key from frame 0.
    pub fn slice(&mut self, name: &str, x: i32, y: i32, w: u32, h: u32) {
        self.slice_keys(
            name,
            &[SliceKey {
                frame: 0,
                x,
                y,
                w,
                h,
                center: None,
                pivot: None,
            }],
        );
    }

    /// A slice with a nine-patch centre `(x, y, w, h)` inside it.
    pub fn slice_nine(
        &mut self,
        name: &str,
        rect: (i32, i32, u32, u32),
        center: (i32, i32, u32, u32),
    ) {
        self.slice_keys(
            name,
            &[SliceKey {
                frame: 0,
                x: rect.0,
                y: rect.1,
                w: rect.2,
                h: rect.3,
                center: Some(center),
                pivot: None,
            }],
        );
    }

    /// A slice that changes with its keys (all with a centre, or none,
    /// and all with a pivot, or none).
    pub fn slice_keys(&mut self, name: &str, keys: &[SliceKey]) {
        self.slices.push(SliceSpec {
            name: name.into(),
            keys: keys.to_vec(),
            user_data: None,
        });
    }

    pub fn slice_user_data(&mut self, text: &str) -> &mut Self {
        if let Some(s) = self.slices.last_mut() {
            s.user_data = Some(text.into());
        }
        self
    }

    /// The bytes of the file.
    pub fn build(&self) -> Vec<u8> {
        let mut frames: Vec<Vec<u8>> = Vec::new();
        for (i, (duration, cels)) in self.frames.iter().enumerate() {
            let mut chunks: Vec<Vec<u8>> = Vec::new();
            if i == 0 {
                // sRGB colour profile.
                chunks.push(chunk(0x2007, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
                if !self.palette.is_empty() {
                    chunks.push(self.palette_chunk());
                }
                for l in &self.layers {
                    chunks.push(layer_chunk(l));
                    if let Some(text) = &l.user_data {
                        chunks.push(user_data_chunk(text));
                    }
                }
                if !self.tags.is_empty() {
                    chunks.push(self.tags_chunk());
                    // One user-data chunk per tag, in order, when any has text.
                    if self.tags.iter().any(|t| t.user_data.is_some()) {
                        for t in &self.tags {
                            chunks.push(user_data_chunk(t.user_data.as_deref().unwrap_or("")));
                        }
                    }
                }
                for s in &self.slices {
                    chunks.push(slice_chunk(s));
                    if let Some(text) = &s.user_data {
                        chunks.push(user_data_chunk(text));
                    }
                }
            }
            for c in cels {
                chunks.push(cel_chunk(c));
            }
            let mut f = Vec::new();
            let bytes: usize = chunks.iter().map(Vec::len).sum::<usize>() + 16;
            put32(&mut f, bytes as u32);
            put16(&mut f, 0xF1FA);
            put16(&mut f, chunks.len().min(0xFFFE) as u16);
            put16(&mut f, *duration);
            f.extend([0; 2]);
            put32(&mut f, chunks.len() as u32);
            for c in chunks {
                f.extend(c);
            }
            frames.push(f);
        }

        let mut out = Vec::new();
        put32(&mut out, 0); // file size, patched below
        put16(&mut out, 0xA5E0);
        put16(&mut out, self.frames.len() as u16);
        put16(&mut out, self.width);
        put16(&mut out, self.height);
        put16(
            &mut out,
            match self.depth {
                ColorDepth::Rgba => 32,
                ColorDepth::Grayscale => 16,
                ColorDepth::Indexed => 8,
            },
        );
        put32(&mut out, 1 | 2); // layer and group opacity are valid
        put16(&mut out, 100);
        out.extend([0; 8]);
        out.push(self.transparent_index);
        out.extend([0; 3]);
        put16(&mut out, self.palette.len().min(256) as u16);
        out.extend([1, 1]);
        out.extend([0; 8]); // grid
        out.extend([0; 84]);
        for f in frames {
            out.extend(f);
        }
        let n = out.len() as u32;
        out[..4].copy_from_slice(&n.to_le_bytes());
        out
    }

    fn palette_chunk(&self) -> Vec<u8> {
        if self.old_palette {
            let mut b = Vec::new();
            put16(&mut b, 1);
            b.push(0);
            b.push(self.palette.len() as u8); // 256 wraps to 0, which means 256
            for c in &self.palette {
                b.extend(&c[..3]);
            }
            return chunk(0x0004, &b);
        }
        let mut b = Vec::new();
        put32(&mut b, self.palette.len() as u32);
        put32(&mut b, 0);
        put32(&mut b, self.palette.len() as u32 - 1);
        b.extend([0; 8]);
        for c in &self.palette {
            put16(&mut b, 0);
            b.extend(c);
        }
        chunk(0x2019, &b)
    }

    fn tags_chunk(&self) -> Vec<u8> {
        let mut b = Vec::new();
        put16(&mut b, self.tags.len() as u16);
        b.extend([0; 8]);
        for t in &self.tags {
            put16(&mut b, t.from);
            put16(&mut b, t.to);
            b.push(t.direction);
            put16(&mut b, t.repeat);
            b.extend([0; 6]);
            b.extend([0x20, 0x80, 0xE0, 0]);
            string(&mut b, &t.name);
        }
        chunk(0x2018, &b)
    }
}

fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend(v.to_le_bytes());
}

fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend(v.to_le_bytes());
}

fn string(b: &mut Vec<u8>, s: &str) {
    put16(b, s.len() as u16);
    b.extend(s.as_bytes());
}

fn chunk(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    put32(&mut b, body.len() as u32 + 6);
    put16(&mut b, kind);
    b.extend(body);
    b
}

fn user_data_chunk(text: &str) -> Vec<u8> {
    let mut b = Vec::new();
    put32(&mut b, 1);
    string(&mut b, text);
    chunk(0x2020, &b)
}

fn layer_chunk(l: &LayerSpec) -> Vec<u8> {
    let mut b = Vec::new();
    let mut flags = 2u16; // editable
    if l.visible {
        flags |= 1;
    }
    if l.background {
        flags |= 8;
    }
    put16(&mut b, flags);
    put16(&mut b, u16::from(l.group));
    put16(&mut b, l.level);
    put16(&mut b, 0);
    put16(&mut b, 0);
    put16(&mut b, l.blend);
    b.push(l.opacity);
    b.extend([0; 3]);
    string(&mut b, &l.name);
    chunk(0x2004, &b)
}

fn cel_chunk(c: &CelSpec) -> Vec<u8> {
    let mut b = Vec::new();
    put16(&mut b, c.layer);
    put16(&mut b, c.x as u16);
    put16(&mut b, c.y as u16);
    b.push(c.opacity);
    put16(
        &mut b,
        match c.data {
            CelData::Raw => 0,
            CelData::Linked(_) => 1,
            CelData::Compressed => 2,
        },
    );
    put16(&mut b, 0); // z-index
    b.extend([0; 5]);
    match c.data {
        CelData::Linked(frame) => put16(&mut b, frame),
        CelData::Raw => {
            put16(&mut b, c.w);
            put16(&mut b, c.h);
            b.extend(&c.pixels);
        }
        CelData::Compressed => {
            put16(&mut b, c.w);
            put16(&mut b, c.h);
            b.extend(miniz_oxide::deflate::compress_to_vec_zlib(&c.pixels, 6));
        }
    }
    chunk(0x2005, &b)
}

fn slice_chunk(s: &SliceSpec) -> Vec<u8> {
    let mut b = Vec::new();
    let first = s.keys[0];
    let flags = u32::from(first.center.is_some()) | (u32::from(first.pivot.is_some()) << 1);
    put32(&mut b, s.keys.len() as u32);
    put32(&mut b, flags);
    put32(&mut b, 0);
    string(&mut b, &s.name);
    for k in &s.keys {
        put32(&mut b, k.frame);
        put32(&mut b, k.x as u32);
        put32(&mut b, k.y as u32);
        put32(&mut b, k.w);
        put32(&mut b, k.h);
        if let Some((x, y, w, h)) = k.center {
            put32(&mut b, x as u32);
            put32(&mut b, y as u32);
            put32(&mut b, w);
            put32(&mut b, h);
        }
        if let Some((x, y)) = k.pivot {
            put32(&mut b, x as u32);
            put32(&mut b, y as u32);
        }
    }
    chunk(0x2022, &b)
}
