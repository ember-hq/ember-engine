//! `Aseprite`: a `.ase` or `.aseprite` file loaded as a sprite sheet and
//! its clips (v0.5 A1, ADR-104). The file is read by `ember-aseprite`;
//! here the frames are laid in one picture, given to the renderer as a
//! texture, and what the artist tagged and sliced is kept as data.

use crate::{Asset, AssetError, AssetLoadContext};
use ember_aseprite::{AseClip, AseFile, AseSlice};
use ember_core::Image;
use ember_servers::{TextureFilter, TextureId};

/// An Aseprite file, loaded. The CPU pixels are not kept.
///
/// The sheet is a grid of `frame_width × frame_height` frames, `columns`
/// to a row, no gap, drawn sharp (`Nearest`). Reloading the file
/// replaces everything and adds one to [`Self::generation`], so a node
/// can tell its copy is old.
#[derive(Debug, Clone, PartialEq)]
pub struct Aseprite {
    /// The sheet in the renderer.
    pub texture: TextureId,
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub columns: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    /// How long each frame shows, in milliseconds.
    pub durations_ms: Vec<u16>,
    /// The tags, ready to play ([`AseFile::clips`]).
    pub clips: Vec<AseClip>,
    /// The slices: hit boxes, nine-patch margins, pivots.
    pub slices: Vec<AseSlice>,
    /// 0 when first loaded, one more after each reload.
    pub generation: u32,
}

impl Aseprite {
    pub fn frame_count(&self) -> usize {
        self.durations_ms.len()
    }

    /// The clip called `name`.
    pub fn clip(&self, name: &str) -> Option<&AseClip> {
        self.clips.iter().find(|c| c.name == name)
    }

    /// The slice called `name`.
    pub fn slice(&self, name: &str) -> Option<&AseSlice> {
        self.slices.iter().find(|s| s.name == name)
    }
}

impl Asset for Aseprite {
    fn extensions() -> &'static [&'static str] {
        &["ase", "aseprite"]
    }

    fn load(bytes: &[u8], ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let path = ctx.path.display().to_string();
        let file = AseFile::parse(bytes).map_err(|e| AssetError::Parse(format!("{path}: {e}")))?;
        let sheet = file.sheet();
        let rendering = ctx
            .rendering
            .as_deref_mut()
            .ok_or(AssetError::NeedsRenderer(path.clone()))?;
        let image = Image::from_rgba8(sheet.width, sheet.height, sheet.rgba)
            .ok_or_else(|| AssetError::Parse(format!("{path}: sheet size mismatch")))?;
        let texture = rendering
            .create_texture(&image)
            .map_err(|e| AssetError::Server(e.to_string()))?;
        rendering.set_texture_filter(texture, TextureFilter::Nearest);
        Ok(Self {
            texture,
            sheet_width: sheet.width,
            sheet_height: sheet.height,
            columns: sheet.columns,
            frame_width: sheet.frame_width,
            frame_height: sheet.frame_height,
            durations_ms: file.frames.iter().map(|f| f.duration_ms).collect(),
            clips: file.clips(),
            slices: file.slices,
            generation: 0,
        })
    }

    fn reload(
        current: &mut Self,
        bytes: &[u8],
        ctx: &mut AssetLoadContext,
    ) -> Result<(), AssetError> {
        let mut fresh = Self::load(bytes, ctx)?;
        fresh.generation = current.generation.wrapping_add(1);
        if let Some(r) = ctx.rendering.as_deref_mut() {
            r.destroy_texture(current.texture);
        }
        *current = fresh;
        Ok(())
    }
}
