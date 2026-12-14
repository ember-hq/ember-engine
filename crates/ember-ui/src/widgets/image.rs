//! `Image`: a texture drawn in the control's rect.

use crate::{Control, ControlBase, Measure, UiDrawContext};
use ember_core::Color;
use ember_core::math::Rect;
use ember_servers::TextureId;
use glam::Vec2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageMode {
    /// Stretch to the rect; may distort.
    Fill,
    /// Largest size that fits, aspect kept, centred (letterbox).
    #[default]
    AspectFit,
    /// Cover the whole rect, aspect kept, overflow cropped.
    AspectFill,
}

/// Takes a backend `TextureId` and the texture's pixel size, e.g. from
/// an `ember_assets::Texture` (ADR-034: `ember-ui` does not depend on
/// `ember-assets`). Its desired size is the texture size.
pub struct Image {
    name: String,
    base: ControlBase,
    pub texture: TextureId,
    pub texture_size: Vec2,
    pub mode: ImageMode,
    pub tint: Color,
    /// The texture's asset path (U4): loaded in `ready`, and then
    /// `texture` and `texture_size` come from it. Empty: the
    /// `texture` the game set.
    pub path: String,
    /// What `path` loaded, kept loaded.
    loaded: Option<(String, ember_scene::LoadedTexture)>,
}

impl Image {
    pub fn new(texture: TextureId, texture_size: Vec2) -> Self {
        Self {
            name: "Image".into(),
            base: ControlBase::new(),
            texture,
            texture_size,
            mode: ImageMode::AspectFit,
            tint: Color::WHITE,
            path: String::new(),
            loaded: None,
        }
    }

    /// An image of the texture at `path`, loaded when it enters the tree.
    pub fn from_path(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    pub fn with_mode(mut self, mode: ImageMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_tint(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }

    /// Destination rect on screen and source rect in the texture (in
    /// pixels; `None` = whole texture) for drawing into `rect`.
    pub fn placement(&self, rect: Rect) -> (Rect, Option<Rect>) {
        let (tw, th) = (self.texture_size.x, self.texture_size.y);
        if tw <= 0.0 || th <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return (rect, None);
        }
        match self.mode {
            ImageMode::Fill => (rect, None),
            ImageMode::AspectFit => {
                let scale = (rect.w / tw).min(rect.h / th);
                let (w, h) = (tw * scale, th * scale);
                let dst = Rect::new(
                    rect.x + (rect.w - w) / 2.0,
                    rect.y + (rect.h - h) / 2.0,
                    w,
                    h,
                );
                (dst, None)
            }
            ImageMode::AspectFill => {
                let scale = (rect.w / tw).max(rect.h / th);
                let (vw, vh) = (rect.w / scale, rect.h / scale);
                let src = Rect::new((tw - vw) / 2.0, (th - vh) / 2.0, vw, vh);
                (rect, Some(src))
            }
        }
    }
}

impl Default for Image {
    fn default() -> Self {
        Self::new(TextureId::new(0), Vec2::ZERO)
    }
}

crate::widgets::ui_object!(Image, "Image", ["texture", "mode", "tint"]);

const MODES: &[(&str, ImageMode)] = &[
    ("fill", ImageMode::Fill),
    ("aspect_fit", ImageMode::AspectFit),
    ("aspect_fill", ImageMode::AspectFill),
];

impl Image {
    fn own_property(&self, key: &str) -> Option<ember_core::Variant> {
        use crate::props::*;
        Some(match key {
            "texture" => ember_core::Variant::String(self.path.clone()),
            "mode" => named(self.mode, MODES),
            "tint" => ember_core::Variant::Color(self.tint),
            _ => return None,
        })
    }
    fn set_own_property(&mut self, key: &str, v: &ember_core::Variant) -> bool {
        use crate::props::*;
        match (key, v) {
            ("texture", _) => put_string(&mut self.path, v),
            ("mode", _) => put_named(&mut self.mode, v, MODES),
            ("tint", ember_core::Variant::Color(c)) => {
                self.tint = *c;
                true
            }
            _ => false,
        }
    }
    fn own_hint(&self, key: &str) -> ember_scene::PropertyHint {
        match key {
            "mode" => ember_scene::PropertyHint::Enum(&["fill", "aspect_fit", "aspect_fill"]),
            _ => ember_scene::PropertyHint::None,
        }
    }
}

impl Control for Image {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        self.texture_size.max(self.min_size())
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        if !self.path.is_empty() && self.loaded.is_none() {
            return; // not loaded (yet, or it failed): nothing to draw
        }
        let (dst, src) = self.placement(self.rect());
        ui.render().draw_sprite(self.texture, dst, src, self.tint);
    }

    /// Load `path` (again when it changed since).
    fn control_ready(&mut self, ctx: &mut ember_scene::NodeContext) {
        if self.path.is_empty() || self.loaded.as_ref().is_some_and(|(p, _)| *p == self.path) {
            return;
        }
        let path = self.path.clone();
        self.loaded = ember_scene::load_texture_by_path(ctx, &self.name, &path).map(|t| {
            self.texture = t.id;
            self.texture_size = t.size;
            (path, t)
        });
    }
}

crate::control_node!(Image);

#[cfg(test)]
mod tests {
    use super::*;

    fn img(mode: ImageMode) -> Image {
        Image::new(TextureId::new(1), Vec2::new(200.0, 100.0)).with_mode(mode)
    }

    const BOX: Rect = Rect::new(0.0, 0.0, 100.0, 100.0);

    #[test]
    fn fill_uses_the_whole_rect() {
        assert_eq!(img(ImageMode::Fill).placement(BOX), (BOX, None));
    }

    #[test]
    fn aspect_fit_letterboxes() {
        let (dst, src) = img(ImageMode::AspectFit).placement(BOX);
        assert_eq!(dst, Rect::new(0.0, 25.0, 100.0, 50.0));
        assert_eq!(src, None);
    }

    #[test]
    fn aspect_fill_crops_the_centre() {
        let (dst, src) = img(ImageMode::AspectFill).placement(BOX);
        assert_eq!(dst, BOX);
        assert_eq!(src, Some(Rect::new(50.0, 0.0, 100.0, 100.0)));
    }

    #[test]
    fn empty_texture_draws_in_the_rect() {
        let i = Image::new(TextureId::new(1), Vec2::ZERO);
        assert_eq!(i.placement(BOX), (BOX, None));
    }
}
