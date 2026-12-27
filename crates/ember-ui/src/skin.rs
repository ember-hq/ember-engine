//! UI skins (v0.5 E1): a control drawn from a picture cut in nine
//! instead of the theme's flat colours, a region of the picture for
//! each state. A skin comes from the theme (`Theme::button_skin`,
//! `panel_skin`, `field_skin`) or from the control's own `skin`
//! properties, which win. With neither, a control looks as it always
//! did.
//!
//! As scene data a control's skin is a few properties:
//!
//! | Property | Value |
//! |---|---|
//! | `skin` | the picture: an image file from the project (empty: none) |
//! | `skin_margins` | how far in its corners reach, in pixels: `"l, t, r, b"` or one number |
//! | `skin_normal` | the region drawn normally, `"x, y, w, h"` (empty: the whole picture) |
//! | `skin_hover`, `skin_pressed`, `skin_disabled` | a button's other states (empty: `skin_normal`) |
//! | `skin_focus` | drawn over the control while it shows focus, in place of the ring (empty: the ring) |

use crate::ButtonState;
use ember_core::math::Rect;
use ember_core::{Color, Variant};
use ember_scene::{SliceFill, SliceMargins};
use ember_servers::{RenderingServer, TextureId};

/// A picture a control is drawn from, cut in nine, with a region for
/// each state.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSkin {
    pub texture: TextureId,
    /// How far in the corners reach, in texture pixels.
    pub margins: SliceMargins,
    /// Edges and middle stretched or tiled.
    pub fill: SliceFill,
    /// The region drawn normally.
    pub normal: Rect,
    /// The regions of the other states; `None`: [`normal`](Self::normal).
    pub hover: Option<Rect>,
    pub pressed: Option<Rect>,
    pub disabled: Option<Rect>,
    /// Drawn over the control while it shows focus, in place of the
    /// theme's ring; `None`: the ring.
    pub focus: Option<Rect>,
}

impl UiSkin {
    /// A skin of `texture`'s region `normal` for every state.
    pub fn new(texture: TextureId, normal: Rect, margins: SliceMargins) -> Self {
        Self {
            texture,
            margins,
            fill: SliceFill::Stretch,
            normal,
            hover: None,
            pressed: None,
            disabled: None,
            focus: None,
        }
    }

    /// Builder: the regions of the hover, pressed and disabled states.
    pub fn with_states(
        mut self,
        hover: Option<Rect>,
        pressed: Option<Rect>,
        disabled: Option<Rect>,
    ) -> Self {
        self.hover = hover;
        self.pressed = pressed;
        self.disabled = disabled;
        self
    }

    /// Builder: the region drawn over a focused control.
    pub fn with_focus(mut self, focus: Rect) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The region drawn for `state`.
    pub fn region(&self, state: ButtonState) -> Rect {
        match state {
            ButtonState::Normal => None,
            ButtonState::Hover => self.hover,
            ButtonState::Pressed => self.pressed.or(self.hover),
            ButtonState::Disabled => self.disabled,
        }
        .unwrap_or(self.normal)
    }

    /// Draw the skin over `rect` in `state`, tinted `tint`.
    pub fn draw(&self, r: &mut dyn RenderingServer, rect: Rect, state: ButtonState, tint: Color) {
        let src = self.region(state);
        ember_scene::draw_nine_slices(r, self.texture, rect, src, self.margins, self.fill, tint);
    }

    /// Draw the focus region over `rect`; false when the skin has none
    /// (draw the theme's ring then).
    pub fn draw_focus(&self, r: &mut dyn RenderingServer, rect: Rect) -> bool {
        let Some(src) = self.focus else {
            return false;
        };
        ember_scene::draw_nine_slices(
            r,
            self.texture,
            rect,
            src,
            self.margins,
            self.fill,
            Color::WHITE,
        );
        true
    }
}

/// The property names of a control's own skin, in order.
pub const SKIN_PROPERTIES: &[&str] = &[
    "skin",
    "skin_margins",
    "skin_normal",
    "skin_hover",
    "skin_pressed",
    "skin_disabled",
    "skin_focus",
];

/// A control's own skin as scene data: the picture's path and regions,
/// and the texture loaded from it (see the [module](self)).
#[derive(Debug, Clone, Default)]
pub struct SkinSlot {
    pub path: String,
    pub margins: SliceMargins,
    /// Zero size: the whole picture.
    pub normal: Rect,
    pub hover: Option<Rect>,
    pub pressed: Option<Rect>,
    pub disabled: Option<Rect>,
    pub focus: Option<Rect>,
    loaded: Option<(String, ember_scene::LoadedTexture)>,
}

/// `"x, y, w, h"`: four numbers, the size not negative.
pub fn rect_from(v: &Variant) -> Option<Rect> {
    let s = v.as_str()?;
    let n: Vec<f32> = s
        .split(',')
        .map(|p| p.trim().parse::<f32>().ok())
        .collect::<Option<_>>()?;
    match n[..] {
        [x, y, w, h] if w >= 0.0 && h >= 0.0 => Some(Rect::new(x, y, w, h)),
        _ => None,
    }
}

/// A rect as `"x, y, w, h"`.
pub fn rect_value(r: Rect) -> Variant {
    Variant::String(format!("{}, {}, {}, {}", r.x, r.y, r.w, r.h))
}

fn opt_rect_value(r: Option<Rect>) -> Variant {
    r.map_or(Variant::String(String::new()), rect_value)
}

/// Empty text clears it; else it must read as a rect.
fn put_opt_rect(slot: &mut Option<Rect>, v: &Variant) -> bool {
    match v {
        Variant::Nil => {
            *slot = None;
            true
        }
        Variant::String(s) if s.trim().is_empty() => {
            *slot = None;
            true
        }
        _ => rect_from(v).map(|r| *slot = Some(r)).is_some(),
    }
}

impl SkinSlot {
    /// The value of skin property `key`, if it is one.
    pub fn property(&self, key: &str) -> Option<Variant> {
        use ember_core::VariantValue;
        Some(match key {
            "skin" => Variant::String(self.path.clone()),
            "skin_margins" => self.margins.to_variant(),
            "skin_normal" => {
                if self.normal.w > 0.0 && self.normal.h > 0.0 {
                    rect_value(self.normal)
                } else {
                    Variant::String(String::new())
                }
            }
            "skin_hover" => opt_rect_value(self.hover),
            "skin_pressed" => opt_rect_value(self.pressed),
            "skin_disabled" => opt_rect_value(self.disabled),
            "skin_focus" => opt_rect_value(self.focus),
            _ => return None,
        })
    }

    /// Set skin property `key`; false when it is not one or `v` does
    /// not fit.
    pub fn set_property(&mut self, key: &str, v: &Variant) -> bool {
        use ember_core::VariantValue;
        match key {
            "skin" => crate::props::put_string(&mut self.path, v),
            "skin_margins" => SliceMargins::from_variant(v)
                .map(|m| self.margins = m)
                .is_some(),
            "skin_normal" => {
                let mut r = None;
                put_opt_rect(&mut r, v) && {
                    self.normal = r.unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
                    true
                }
            }
            "skin_hover" => put_opt_rect(&mut self.hover, v),
            "skin_pressed" => put_opt_rect(&mut self.pressed, v),
            "skin_disabled" => put_opt_rect(&mut self.disabled, v),
            "skin_focus" => put_opt_rect(&mut self.focus, v),
            _ => false,
        }
    }

    /// The tooltip of skin property `key` (`""`: not one).
    pub fn doc(key: &str) -> &'static str {
        match key {
            "skin" => {
                "A picture the control is drawn from instead of the theme's colours, cut in \
                 nine: an image file from the project. Empty: the theme's look."
            }
            "skin_margins" => {
                "How far in from each side the skin's corners reach, in pixels: left, top, \
                 right, bottom. The corners stay as drawn; the rest stretches."
            }
            "skin_normal" => {
                "The part of the skin drawn normally: x, y, width, height, in pixels. Empty: \
                 the whole picture."
            }
            "skin_hover" => "The part of the skin drawn under the pointer. Empty: the normal one.",
            "skin_pressed" => "The part of the skin drawn while pressed. Empty: the hover one.",
            "skin_disabled" => "The part of the skin drawn while disabled. Empty: the normal one.",
            "skin_focus" => {
                "A part of the skin drawn over the control while it has the keyboard's focus. \
                 Empty: the theme's focus ring."
            }
            _ => "",
        }
    }

    /// Load the picture `path` names (again when it changed).
    pub fn ready(&mut self, ctx: &mut ember_scene::NodeContext, node: &str) {
        if self.path.is_empty() {
            self.loaded = None;
            return;
        }
        if self.loaded.as_ref().is_some_and(|(p, _)| *p == self.path) {
            return;
        }
        let path = self.path.clone();
        self.loaded = ember_scene::load_texture_by_path(ctx, node, &path).map(|t| (path, t));
    }

    /// The skin to draw with: this one when its picture is loaded.
    pub fn skin(&self, render: &mut dyn RenderingServer) -> Option<UiSkin> {
        let (_, t) = self.loaded.as_ref()?;
        let texture = t.current(render);
        let normal = if self.normal.w > 0.0 && self.normal.h > 0.0 {
            self.normal
        } else {
            Rect::new(0.0, 0.0, t.size.x, t.size.y)
        };
        Some(UiSkin {
            texture,
            margins: self.margins,
            fill: SliceFill::Stretch,
            normal,
            hover: self.hover,
            pressed: self.pressed,
            disabled: self.disabled,
            focus: self.focus,
        })
    }

    /// Whether it names a picture (loaded or not).
    pub fn is_set(&self) -> bool {
        !self.path.is_empty()
    }
}

/// A control's own `font` as scene data: a font file's path (`.ttf`,
/// `.otf`, or a bitmap `.fnt`) and the font loaded from it. Empty: the
/// theme's font for the control's role.
#[derive(Debug, Clone, Default)]
pub struct FontSlot {
    pub path: String,
    loaded: Option<(String, ember_scene::LoadedFont)>,
    /// A font the game set itself; wins over the path.
    set: Option<ember_servers::FontId>,
}

impl FontSlot {
    /// Load the font `path` names (again when it changed).
    pub fn ready(&mut self, ctx: &mut ember_scene::NodeContext, node: &str) {
        if self.path.is_empty() {
            self.loaded = None;
            return;
        }
        if self.loaded.as_ref().is_some_and(|(p, _)| *p == self.path) {
            return;
        }
        let path = self.path.clone();
        self.loaded = ember_scene::load_font_by_path(ctx, node, &path).map(|f| (path, f));
    }

    /// Use a font already loaded (a game without an `AssetServer`).
    pub fn set(&mut self, font: Option<ember_servers::FontId>) {
        self.set = font;
    }

    /// The font to draw with, if this slot has one.
    pub fn id(&self) -> Option<ember_servers::FontId> {
        self.set
            .or_else(|| self.loaded.as_ref().map(|(_, f)| f.id()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_without_a_region_draws_the_normal_one() {
        let n = Rect::new(0.0, 0.0, 8.0, 8.0);
        let h = Rect::new(8.0, 0.0, 8.0, 8.0);
        let skin = UiSkin::new(TextureId::new(1), n, SliceMargins::all(2.0)).with_states(
            Some(h),
            None,
            None,
        );
        assert_eq!(skin.region(ButtonState::Normal), n);
        assert_eq!(skin.region(ButtonState::Hover), h);
        assert_eq!(
            skin.region(ButtonState::Pressed),
            h,
            "pressed falls back on hover"
        );
        assert_eq!(skin.region(ButtonState::Disabled), n);
    }

    #[test]
    fn skin_properties_read_and_write() {
        let mut s = SkinSlot::default();
        assert!(s.set_property("skin", &Variant::String("ui/button.png".into())));
        assert!(s.set_property("skin_margins", &Variant::String("3".into())));
        assert!(s.set_property("skin_normal", &Variant::String("0, 0, 16, 16".into())));
        assert!(s.set_property("skin_hover", &Variant::String("16, 0, 16, 16".into())));
        assert!(!s.set_property("skin_hover", &Variant::String("16, 0".into())));
        assert_eq!(s.margins, SliceMargins::all(3.0));
        assert_eq!(s.hover, Some(Rect::new(16.0, 0.0, 16.0, 16.0)));
        assert_eq!(
            s.property("skin_hover"),
            Some(Variant::String("16, 0, 16, 16".into()))
        );
        assert!(s.set_property("skin_hover", &Variant::String(String::new())));
        assert_eq!(s.hover, None);
        assert_eq!(
            s.property("skin_pressed"),
            Some(Variant::String(String::new()))
        );
        for key in SKIN_PROPERTIES {
            assert!(s.property(key).is_some(), "{key}");
            assert!(!SkinSlot::doc(key).is_empty(), "{key}");
        }
    }
}
