//! The `Asset` trait, its load context and the built-in asset types.

use crate::{AssetError, Uid};
use ember_core::Image;
use ember_servers::{
    AudioClipId, AudioServer, FontId, RenderingServer, ServerError, ShaderCode, ShaderId, TextureId,
};
use serde::de::DeserializeOwned;
use std::path::Path;

pub struct AssetLoadContext<'a> {
    pub path: &'a Path,
    pub uid: &'a Uid,
    /// `Some` only when loaded through `load_with` (ADR-026).
    pub rendering: Option<&'a mut dyn RenderingServer>,
    /// `Some` only when loaded through `load_audio` (ADR-038).
    pub audio: Option<&'a mut dyn AudioServer>,
    /// Reads another file of the project, by its path from the project's
    /// root: an asset made of several files (a bitmap font's pages, v0.5
    /// E1). `Some` when loaded through an `AssetServer`.
    pub read_file: Option<&'a ReadFile<'a>>,
}

/// How an [`AssetLoadContext`] reads another file of the project.
pub type ReadFile<'a> = dyn Fn(&str) -> Result<Vec<u8>, AssetError> + 'a;

/// `file` named from inside `from` (a file's path from the root): in
/// the same folder, `..` going up. `None` past the root.
pub(crate) fn sibling(from: &Path, file: &str) -> Option<String> {
    let mut parts: Vec<String> = from
        .parent()
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    for part in file.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p.to_string()),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub trait Asset: Send + Sync + Sized + 'static {
    /// Lowercase file extensions this type loads from.
    fn extensions() -> &'static [&'static str];

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError>;

    /// Hot-reload hook. The default replaces the value.
    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        *current = Self::load(bytes, ctx)?;
        Ok(())
    }
}

/// A GPU texture. The CPU pixels are not kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    pub id: TextureId,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn decode_png(bytes: &[u8]) -> Result<Image, AssetError> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| AssetError::Parse(e.to_string()))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| AssetError::Parse(e.to_string()))?;
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => {
            return Err(AssetError::Parse("unexpanded indexed png".into()));
        }
    };
    Image::from_rgba8(info.width, info.height, rgba)
        .ok_or_else(|| AssetError::Parse("png size mismatch".into()))
}

impl Asset for Texture {
    fn extensions() -> &'static [&'static str] {
        &["png"]
    }

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let image = decode_png(bytes)?;
        let path = ctx.path.display().to_string();
        let rendering = ctx
            .rendering
            .as_deref_mut()
            .ok_or(AssetError::NeedsRenderer(path))?;
        let id = rendering
            .create_texture(&image)
            .map_err(|e| AssetError::Server(e.to_string()))?;
        Ok(Self {
            id,
            width: image.width(),
            height: image.height(),
        })
    }

    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        let fresh = Self::load(bytes, ctx)?;
        if let Some(r) = ctx.rendering.as_deref_mut() {
            r.destroy_texture(current.id);
        }
        *current = fresh;
        Ok(())
    }
}

/// A font registered with the renderer (`.ttf`, `.otf`), or a bitmap
/// pixel font (`.fnt`, BMFont text format, v0.5 E1): its atlas pages
/// are loaded beside it as textures drawn sharp, and it is registered
/// in [`ember_servers::bitmap_font`], so its `id` goes wherever a TTF
/// font's does. Load it with `AssetServer::font` (ADR-038).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Font {
    pub id: FontId,
}

fn is_fnt(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("fnt"))
}

/// Read the `.fnt` at `ctx.path` and load its pages as textures.
fn load_bitmap_font(
    bytes: &[u8],
    ctx: &mut AssetLoadContext,
) -> Result<ember_servers::BitmapFont, AssetError> {
    let path = ctx.path.display().to_string();
    let text = std::str::from_utf8(bytes)
        .map_err(|_| AssetError::Parse(format!("{path}: not a BMFont text file (not UTF-8)")))?;
    let data = ember_servers::BitmapFontData::parse(text)
        .map_err(|e| AssetError::Parse(format!("{path}: {e}")))?;
    let read = ctx
        .read_file
        .ok_or_else(|| AssetError::Io(format!("{path}: its pages cannot be read here")))?;
    let mut images = Vec::with_capacity(data.pages.len());
    for page in &data.pages {
        let file = sibling(ctx.path, page)
            .ok_or_else(|| AssetError::InvalidPath(format!("{path}: page `{page}`")))?;
        let png = read(&file).map_err(|e| match e {
            AssetError::NotFound(_) => AssetError::NotFound(format!("{file} (a page of {path})")),
            other => other,
        })?;
        images.push(decode_png(&png)?);
    }
    let rendering = ctx
        .rendering
        .as_deref_mut()
        .ok_or(AssetError::NeedsRenderer(path))?;
    let mut pages = Vec::with_capacity(images.len());
    for image in &images {
        match rendering.create_texture(image) {
            Ok(id) => {
                rendering.set_texture_filter(id, ember_servers::TextureFilter::Nearest);
                pages.push(id);
            }
            Err(e) => {
                for id in pages {
                    rendering.destroy_texture(id);
                }
                return Err(AssetError::Server(e.to_string()));
            }
        }
    }
    Ok(ember_servers::BitmapFont::new(data, pages))
}

impl Asset for Font {
    fn extensions() -> &'static [&'static str] {
        &["ttf", "otf", "fnt"]
    }

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        if is_fnt(ctx.path) {
            let font = load_bitmap_font(bytes, ctx)?;
            return Ok(Self {
                id: ember_servers::bitmap_font::register(font),
            });
        }
        let path = ctx.path.display().to_string();
        let rendering = ctx
            .rendering
            .as_deref_mut()
            .ok_or(AssetError::NeedsRenderer(path))?;
        let id = rendering
            .create_font(bytes)
            .map_err(|e| AssetError::Server(e.to_string()))?;
        Ok(Self { id })
    }

    /// A bitmap font keeps its id: what drew with it draws the new one.
    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        if is_fnt(ctx.path) && ember_servers::bitmap_font::is_bitmap(current.id) {
            let font = load_bitmap_font(bytes, ctx)?;
            let old = ember_servers::bitmap_font::replace(current.id, font);
            if let (Some(old), Some(r)) = (old, ctx.rendering.as_deref_mut()) {
                for &page in &old.pages {
                    r.destroy_texture(page);
                }
            }
            return Ok(());
        }
        let fresh = Self::load(bytes, ctx)?;
        if let Some(r) = ctx.rendering.as_deref_mut() {
            r.destroy_font(current.id);
        }
        *current = fresh;
        Ok(())
    }
}

/// A sound loaded into the audio backend (`.wav`, `.ogg`, `.mp3`). Load
/// it with `AssetServer::audio_clip` and play `clip.id` with
/// `AudioServer::play` (ADR-038).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioClip {
    pub id: AudioClipId,
}

impl Asset for AudioClip {
    fn extensions() -> &'static [&'static str] {
        &["wav", "ogg", "mp3"]
    }

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let path = ctx.path.display().to_string();
        let audio = ctx
            .audio
            .as_deref_mut()
            .ok_or(AssetError::NeedsAudio(path))?;
        let id = audio
            .load_clip(bytes)
            .map_err(|e| AssetError::Server(e.to_string()))?;
        Ok(Self { id })
    }

    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        let fresh = Self::load(bytes, ctx)?;
        if let Some(a) = ctx.audio.as_deref_mut() {
            a.destroy_clip(current.id);
        }
        *current = fresh;
        Ok(())
    }
}

/// A custom shader (`.eshader`, v0.4 L2, ADR-097): its parameters, and
/// the renderer's compiled program. A file that does not parse or
/// compile fails with [`AssetError::Shader`], `path:line: message`; a
/// hot reload that fails keeps the shader before it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shader {
    pub id: ShaderId,
    pub code: ShaderCode,
}

impl Asset for Shader {
    fn extensions() -> &'static [&'static str] {
        &["eshader"]
    }

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let path = ctx.path.display().to_string();
        let text = std::str::from_utf8(bytes)
            .map_err(|_| AssetError::Shader(format!("{path}: not UTF-8 text")))?;
        let code = ShaderCode::parse(&path, text).map_err(|e| AssetError::Shader(e.to_string()))?;
        let rendering = ctx
            .rendering
            .as_deref_mut()
            .ok_or(AssetError::NeedsRenderer(path.clone()))?;
        let id = rendering.create_shader(&code).map_err(|e| match e {
            ServerError::Backend(m) => AssetError::Shader(m),
            ServerError::NotSupported => {
                AssetError::Shader(format!("{path}: this renderer draws no custom shader"))
            }
            other => AssetError::Shader(format!("{path}: {other}")),
        })?;
        Ok(Self { id, code })
    }

    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        let fresh = Self::load(bytes, ctx)?;
        if let Some(r) = ctx.rendering.as_deref_mut() {
            r.destroy_shader(current.id);
        }
        *current = fresh;
        Ok(())
    }
}

/// Any RON-deserializable value loaded from a `.ron` file.
#[derive(Debug, Clone, PartialEq)]
pub struct RonAsset<T>(pub T);

impl<T: DeserializeOwned + Send + Sync + 'static> Asset for RonAsset<T> {
    fn extensions() -> &'static [&'static str] {
        &["ron"]
    }

    fn load(bytes: &[u8], _ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let v = ron::de::from_bytes(bytes).map_err(|e| AssetError::Parse(e.to_string()))?;
        Ok(Self(v))
    }
}
