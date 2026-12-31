//! The pictures of a Spine export: a text atlas (the libGDX format, old
//! and new spellings) and its pages, or a folder of pictures.

use std::collections::HashMap;
use std::path::Path;

use ember_core::Image;

/// A picture cut into a page: where it lies, and how much clear border
/// was trimmed off it.
#[derive(Debug, Clone, Default)]
struct Region {
    page: usize,
    /// Its place in the page and its size the right way up.
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// The size before trimming, and the border left and below.
    full: (u32, u32),
    off: (u32, u32),
    /// Stored turned a quarter counter-clockwise.
    turned: bool,
}

struct Page {
    file: String,
    /// Colours stored multiplied by their alpha.
    premultiplied: bool,
}

/// Where the pictures of an export come from.
pub(super) enum Pictures {
    Atlas(Atlas),
    Folder(std::path::PathBuf),
}

pub(super) struct Atlas {
    pages: Vec<Page>,
    regions: HashMap<String, Region>,
    images: Vec<Image>,
}

fn numbers(value: &str) -> Vec<u32> {
    value
        .split(',')
        .map(|n| n.trim().parse::<i64>().unwrap_or(0).max(0) as u32)
        .collect()
}

impl Atlas {
    /// Read the atlas and its pages, which lie beside it.
    pub(super) fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut atlas = Self::parse(&text)?;
        let beside = path.parent().unwrap_or_else(|| Path::new("."));
        for page in &atlas.pages {
            atlas.images.push(read_png(&beside.join(&page.file))?);
        }
        Ok(atlas)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let mut pages: Vec<Page> = Vec::new();
        let mut regions: HashMap<String, Region> = HashMap::new();
        // The region being read, if the lines belong to one.
        let mut name: Option<String> = None;
        let mut fresh = true;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                fresh = true;
                name = None;
                continue;
            }
            let Some((key, value)) = trimmed.split_once(':') else {
                // A name: a page after a blank line, else a region.
                if fresh {
                    pages.push(Page {
                        file: trimmed.to_string(),
                        premultiplied: false,
                    });
                    fresh = false;
                    name = None;
                } else {
                    let page = pages.len().saturating_sub(1);
                    regions.insert(
                        trimmed.to_string(),
                        Region {
                            page,
                            ..Region::default()
                        },
                    );
                    name = Some(trimmed.to_string());
                }
                continue;
            };
            let value = value.trim();
            let Some(region) = name.as_ref().and_then(|n| regions.get_mut(n)) else {
                if key == "pma"
                    && let Some(page) = pages.last_mut()
                {
                    page.premultiplied = value == "true";
                }
                continue;
            };
            let n = numbers(value);
            let at = |i: usize| n.get(i).copied().unwrap_or(0);
            match key {
                "rotate" => region.turned = value == "true" || value == "90",
                "xy" => (region.x, region.y) = (at(0), at(1)),
                "size" => (region.width, region.height) = (at(0), at(1)),
                "bounds" => {
                    (region.x, region.y) = (at(0), at(1));
                    (region.width, region.height) = (at(2), at(3));
                }
                "orig" => region.full = (at(0), at(1)),
                "offset" => region.off = (at(0), at(1)),
                "offsets" => {
                    region.off = (at(0), at(1));
                    region.full = (at(2), at(3));
                }
                _ => {}
            }
        }
        if pages.is_empty() {
            return Err("the atlas names no page".into());
        }
        Ok(Self {
            pages,
            regions,
            images: Vec::new(),
        })
    }

    /// The region `name` as it was before packing.
    fn cut(&self, name: &str) -> Result<Image, String> {
        let r = self
            .regions
            .get(name)
            .ok_or_else(|| format!("the atlas has no picture {name:?}"))?;
        let page = &self.images[r.page];
        let (w, h) = (r.width, r.height);
        let full = (r.full.0.max(w + r.off.0), r.full.1.max(h + r.off.1));
        let (pw, ph) = if r.turned { (h, w) } else { (w, h) };
        if r.x + pw > page.width() || r.y + ph > page.height() {
            return Err(format!("{name:?} lies outside its page"));
        }
        let mut out = vec![0; (full.0 * full.1 * 4) as usize];
        let bytes = page.as_bytes();
        // The border below is counted from the bottom.
        let top = full.1 - r.off.1 - h;
        for y in 0..h {
            for x in 0..w {
                let (px, py) = match r.turned {
                    true => (r.x + y, r.y + (w - 1 - x)),
                    false => (r.x + x, r.y + y),
                };
                let from = ((py * page.width() + px) * 4) as usize;
                let to = (((top + y) * full.0 + r.off.0 + x) * 4) as usize;
                out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
            }
        }
        if self.pages[r.page].premultiplied {
            for p in out.as_chunks_mut::<4>().0 {
                let a = u32::from(p[3]);
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = (u32::from(*c) * 255 / a).min(255) as u8;
                    }
                }
            }
        }
        Image::from_rgba8(full.0, full.1, out).ok_or_else(|| format!("{name:?} is empty"))
    }
}

impl Pictures {
    pub(super) fn get(&self, name: &str) -> Result<Image, String> {
        match self {
            Self::Atlas(atlas) => atlas.cut(name),
            Self::Folder(folder) => read_png(&folder.join(format!("{name}.png"))),
        }
    }
}

fn read_png(path: &Path) -> Result<Image, String> {
    let why = |e: String| format!("{}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(|e| why(e.to_string()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(|e| why(e.to_string()))?;
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut data)
        .map_err(|e| why(e.to_string()))?;
    data.truncate(info.buffer_size());
    if info.color_type == png::ColorType::GrayscaleAlpha {
        data = data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect();
    }
    Image::from_rgba8(info.width, info.height, data).ok_or_else(|| why("not a picture".into()))
}

pub(super) fn write_png(path: &Path, image: &Image) -> Result<(), String> {
    let why = |e: String| format!("{}: {e}", path.display());
    let file = std::fs::File::create(path).map_err(|e| why(e.to_string()))?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(image.as_bytes()))
        .map_err(|e| why(e.to_string()))
}
