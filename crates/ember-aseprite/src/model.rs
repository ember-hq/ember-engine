//! The data a parsed file holds.

use crate::AseError;

/// The most frames a clip lists once its repeats are written out.
const MAX_CLIP_FRAMES: usize = 65536;

/// How pixels are stored in the file. The frames [`AseFile`] hands out
/// are always RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorDepth {
    Rgba,
    Grayscale,
    Indexed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    /// Holds cels.
    Image,
    /// Holds other layers (those after it with a deeper level).
    Group,
    /// A tilemap: not drawn by this reader.
    Tilemap,
}

/// A layer's blend mode (the file's numbers 0 to 18). The four
/// non-separable ones (hue, saturation, colour, luminosity) are drawn
/// as `Normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    Addition,
    Subtract,
    Divide,
}

impl BlendMode {
    pub(crate) fn from_code(code: u16) -> Self {
        use BlendMode::*;
        [
            Normal, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight,
            SoftLight, Difference, Exclusion, Hue, Saturation, Color, Luminosity, Addition,
            Subtract, Divide,
        ]
        .get(code as usize)
        .copied()
        .unwrap_or(Normal)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AseLayer {
    pub name: String,
    pub kind: LayerKind,
    /// The layer's own eye. A layer in a hidden group is hidden too:
    /// see [`AseLayer::visible`] on [`AseFile::layer_visible`].
    pub visible: bool,
    /// A reference layer: guide pictures, never drawn.
    pub reference: bool,
    /// The background layer (cannot be moved, has no transparency in the
    /// program).
    pub background: bool,
    /// How deep it is in groups: 0 is at the top.
    pub child_level: u16,
    pub blend: BlendMode,
    pub opacity: u8,
    pub user_data: Option<String>,
}

/// One frame: its time on screen, and the finished picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AseFrame {
    /// How long it shows, in milliseconds (at least 1).
    pub duration_ms: u16,
    /// `width × height` RGBA pixels, straight (not premultiplied) alpha.
    pub rgba: Vec<u8>,
}

/// The way a tag plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
    /// Forward, then back.
    PingPong,
    /// Back, then forward.
    PingPongReverse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AseTag {
    pub name: String,
    /// First and last frame, both inclusive, counted from 0.
    pub from: u16,
    pub to: u16,
    pub direction: Direction,
    /// How many times it plays; 0 is for ever.
    pub repeat: u16,
    pub color: [u8; 3],
    pub user_data: Option<String>,
}

/// A slice's rectangle from one frame on, in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceKey {
    /// It holds from this frame until the next key.
    pub frame: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// The nine-patch centre, as `(x, y, w, h)` inside the slice.
    pub center: Option<(i32, i32, u32, u32)>,
    /// The pivot, inside the slice.
    pub pivot: Option<(i32, i32)>,
}

/// How far the edges of a nine-patch are from its sides, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NinePatch {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl SliceKey {
    /// The nine-patch margins, if the slice has a centre. A centre that
    /// reaches outside the slice is cut to it.
    pub fn nine_patch(&self) -> Option<NinePatch> {
        let (cx, cy, cw, ch) = self.center?;
        let left = i64::from(cx).clamp(0, i64::from(self.w)) as u32;
        let top = i64::from(cy).clamp(0, i64::from(self.h)) as u32;
        let right = (self.w as i64 - (cx as i64 + cw as i64)).clamp(0, self.w as i64) as u32;
        let bottom = (self.h as i64 - (cy as i64 + ch as i64)).clamp(0, self.h as i64) as u32;
        Some(NinePatch {
            left,
            top,
            right,
            bottom,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AseSlice {
    pub name: String,
    /// In frame order; at least one.
    pub keys: Vec<SliceKey>,
    pub user_data: Option<String>,
}

impl AseSlice {
    /// The rectangle that holds at `frame`: the last key at or before
    /// it. `None` before the first key.
    pub fn key_at(&self, frame: u32) -> Option<&SliceKey> {
        self.keys.iter().rev().find(|k| k.frame <= frame)
    }
}

/// A tag made ready to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AseClip {
    /// The tag's name, made unique and not empty.
    pub name: String,
    pub direction: Direction,
    /// Plays for ever.
    pub looping: bool,
    /// Frame numbers in play order (a frame may come again).
    pub frames: Vec<u32>,
    /// The time each of `frames` shows, in milliseconds.
    pub durations_ms: Vec<u32>,
    pub user_data: Option<String>,
}

impl AseClip {
    /// How long the clip lasts once through, in milliseconds.
    pub fn total_ms(&self) -> u32 {
        self.durations_ms.iter().sum()
    }
}

/// How many columns the sheet of `n` frames of `w × h` has: all in one
/// row when that is at most [`crate::SHEET_MAX_WIDTH`] wide, else the
/// count that makes its longest side shortest.
pub fn sheet_columns(w: u32, h: u32, n: u32) -> u32 {
    let (w, h, n) = (
        u64::from(w.max(1)),
        u64::from(h.max(1)),
        u64::from(n.max(1)),
    );
    if n * w <= u64::from(crate::SHEET_MAX_WIDTH) {
        return n as u32;
    }
    let side = |c: u64| (c * w).max(n.div_ceil(c) * h);
    (1..=n).min_by_key(|&c| side(c)).unwrap_or(1) as u32
}

/// The sheet's width and height for `n` frames of `w × h`.
pub fn sheet_size(w: u32, h: u32, n: u32) -> (u64, u64) {
    let columns = sheet_columns(w, h, n);
    let rows = n.max(1).div_ceil(columns);
    (
        u64::from(columns) * u64::from(w),
        u64::from(rows) * u64::from(h),
    )
}

/// All frames in one picture: frame `n` is at column `n % columns`,
/// row `n / columns`, each `frame_width × frame_height`, no gaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub rgba: Vec<u8>,
}

/// A parsed Aseprite file.
#[derive(Debug, Clone, PartialEq)]
pub struct AseFile {
    pub width: u32,
    pub height: u32,
    pub color_depth: ColorDepth,
    pub frames: Vec<AseFrame>,
    pub layers: Vec<AseLayer>,
    pub tags: Vec<AseTag>,
    pub slices: Vec<AseSlice>,
    /// The palette as it ends the file (RGBA); empty when the file has
    /// none.
    pub palette: Vec<[u8; 4]>,
    /// The palette entry that is clear in an indexed file.
    pub transparent_index: u8,
    /// Shape of one pixel: `(1, 1)` is square.
    pub pixel_ratio: (u8, u8),
}

impl AseFile {
    /// Read `bytes` as an Aseprite file and draw its frames.
    pub fn parse(bytes: &[u8]) -> Result<Self, AseError> {
        crate::reader::parse(bytes)
    }

    /// Whether layer `index` is drawn: its own eye and all the groups
    /// around it are open.
    pub fn layer_visible(&self, index: usize) -> bool {
        let Some(layer) = self.layers.get(index) else {
            return false;
        };
        let mut level = layer.child_level;
        if !layer.visible {
            return false;
        }
        for above in self.layers[..index].iter().rev() {
            if level == 0 {
                break;
            }
            if above.child_level < level {
                if !above.visible {
                    return false;
                }
                level = above.child_level;
            }
        }
        true
    }

    /// The slice called `name`.
    pub fn slice(&self, name: &str) -> Option<&AseSlice> {
        self.slices.iter().find(|s| s.name == name)
    }

    /// The tags as clips. A file with no tag has one clip, `default`,
    /// of all its frames. Names are made unique (`run`, `run_2`) and a
    /// nameless tag is called `tag_<n>` so every clip can be played by
    /// name.
    pub fn clips(&self) -> Vec<AseClip> {
        let frame_count = self.frames.len() as u32;
        if self.tags.is_empty() {
            let frames: Vec<u32> = (0..frame_count).collect();
            return vec![AseClip {
                name: "default".into(),
                direction: Direction::Forward,
                looping: true,
                durations_ms: frames.iter().map(|&f| self.duration(f)).collect(),
                frames,
                user_data: None,
            }];
        }
        let mut out: Vec<AseClip> = Vec::new();
        for (i, tag) in self.tags.iter().enumerate() {
            let last = frame_count.saturating_sub(1);
            let (a, b) = (
                u32::from(tag.from.min(tag.to)).min(last),
                u32::from(tag.from.max(tag.to)).min(last),
            );
            let forward: Vec<u32> = (a..=b).collect();
            let backward: Vec<u32> = (a..=b).rev().collect();
            let looping = tag.repeat == 0;
            let ping_pong = matches!(
                tag.direction,
                Direction::PingPong | Direction::PingPongReverse
            );
            let (there, back) = match tag.direction {
                Direction::Forward | Direction::PingPong => (forward, backward),
                Direction::Reverse | Direction::PingPongReverse => (backward, forward),
            };
            let frames: Vec<u32> = if looping && ping_pong {
                // For ever: there and back, without the end frames that
                // would show twice in a row when it comes round again.
                let mut v = there.clone();
                if back.len() > 2 {
                    v.extend(&back[1..back.len() - 1]);
                }
                v
            } else if looping {
                there
            } else if ping_pong {
                // As Aseprite plays it, each way is one repeat and the
                // frame it turns on shows once: repeat 1 is 0 1 2 3,
                // repeat 2 is 0 1 2 3 2 1 0, repeat 3 goes on to 1 2 3.
                let passes =
                    usize::from(tag.repeat).min((MAX_CLIP_FRAMES / there.len().max(1)).max(1));
                let mut v = there.clone();
                for pass in 1..passes {
                    let run = if pass % 2 == 1 { &back } else { &there };
                    v.extend(&run[1.min(run.len())..]);
                }
                v
            } else {
                // A hostile repeat count cannot make a list of billions.
                let times =
                    usize::from(tag.repeat).min((MAX_CLIP_FRAMES / there.len().max(1)).max(1));
                there
                    .iter()
                    .copied()
                    .cycle()
                    .take(there.len() * times)
                    .collect()
            };
            let mut name = if tag.name.is_empty() {
                format!("tag_{}", i + 1)
            } else {
                tag.name.clone()
            };
            let base = name.clone();
            let mut n = 2;
            while out.iter().any(|c| c.name == name) {
                name = format!("{base}_{n}");
                n += 1;
            }
            out.push(AseClip {
                name,
                direction: tag.direction,
                looping,
                durations_ms: frames.iter().map(|&f| self.duration(f)).collect(),
                frames,
                user_data: tag.user_data.clone(),
            });
        }
        out
    }

    fn duration(&self, frame: u32) -> u32 {
        self.frames
            .get(frame as usize)
            .map_or(100, |f| u32::from(f.duration_ms))
    }

    /// All frames in one picture: one row when they fit in
    /// [`crate::SHEET_MAX_WIDTH`], else a near-square grid (see
    /// [`sheet_columns`]).
    pub fn sheet(&self) -> Sheet {
        let (w, h) = (self.width, self.height);
        let n = self.frames.len() as u32;
        let columns = sheet_columns(w, h, n);
        let rows = n.max(1).div_ceil(columns);
        let (sw, sh) = (columns * w, rows * h);
        let mut rgba = vec![0u8; sw as usize * sh as usize * 4];
        for (i, frame) in self.frames.iter().enumerate() {
            let (col, row) = (i as u32 % columns, i as u32 / columns);
            for y in 0..h as usize {
                let src = y * w as usize * 4;
                let dst = ((row * h) as usize + y) * sw as usize * 4 + (col * w) as usize * 4;
                rgba[dst..dst + w as usize * 4]
                    .copy_from_slice(&frame.rgba[src..src + w as usize * 4]);
            }
        }
        Sheet {
            width: sw,
            height: sh,
            columns,
            frame_width: w,
            frame_height: h,
            rgba,
        }
    }
}
