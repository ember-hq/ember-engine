//! `UiDrawContext`: a `DrawContext` plus the theme and focus state.

use crate::Theme;
use ember_core::Color;
use ember_core::math::Rect;
use ember_scene::DrawContext;
use ember_servers::RenderingServer;
use glam::Vec2;

/// Passed to [`crate::Control::draw_control`]. Clips pushed through it
/// are popped automatically when it is dropped, so an early return in a
/// control cannot leak a clip into the rest of the frame.
pub struct UiDrawContext<'a, 'b> {
    inner: &'a mut DrawContext<'b>,
    theme: &'a Theme,
    focused: bool,
    hovered: bool,
    clips: usize,
}

impl<'a, 'b> UiDrawContext<'a, 'b> {
    pub fn new(
        inner: &'a mut DrawContext<'b>,
        theme: &'a Theme,
        focused: bool,
        hovered: bool,
    ) -> Self {
        Self {
            inner,
            theme,
            focused,
            hovered,
            clips: 0,
        }
    }

    pub fn render(&mut self) -> &mut dyn RenderingServer {
        self.inner.render()
    }

    pub fn theme(&self) -> &Theme {
        self.theme
    }

    /// True if the control being drawn has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// True if the mouse is over the control being drawn.
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// Clip further drawing to `rect` (screen pixels, ADR-031).
    pub fn push_clip(&mut self, rect: Rect) {
        self.inner.render().push_clip_rect(rect);
        self.clips += 1;
    }

    /// Undo the last [`push_clip`](Self::push_clip) of this context.
    /// Ignored when this context pushed nothing.
    pub fn pop_clip(&mut self) {
        if self.clips > 0 {
            self.inner.render().pop_clip_rect();
            self.clips -= 1;
        }
    }

    pub fn draw_background(&mut self, rect: Rect, color: Color) {
        self.inner.render().draw_rect(rect, color);
    }

    pub fn draw_border(&mut self, rect: Rect, thickness: f32, color: Color) {
        self.inner
            .render()
            .draw_rect_outline(rect, thickness, color);
    }

    /// [`draw_background`](Self::draw_background) with corners rounded
    /// to `radius`; square at 0.
    pub fn draw_background_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        if radius > 0.0 {
            self.inner.render().draw_rect_rounded(rect, radius, color);
        } else {
            self.draw_background(rect, color);
        }
    }

    /// [`draw_border`](Self::draw_border) with corners rounded to
    /// `radius`; square at 0.
    pub fn draw_border_rounded(&mut self, rect: Rect, radius: f32, thickness: f32, color: Color) {
        if radius > 0.0 {
            self.inner
                .render()
                .draw_rect_rounded_outline(rect, radius, thickness, color);
        } else {
            self.draw_border(rect, thickness, color);
        }
    }

    /// The theme's soft shadow under `rect` ([`draw_shadow`]).
    pub fn draw_shadow(&mut self, rect: Rect, radius: f32) {
        let color = self.theme.shadow;
        draw_shadow(self.inner.render(), rect, radius, color);
    }

    pub fn draw_text(&mut self, text: &str, pos: Vec2, size: f32, color: Color) {
        self.inner.render().draw_text(text, pos, size, color);
    }

    /// [`draw_text`](Self::draw_text) in `font` (`None`: the default).
    pub fn draw_text_in(
        &mut self,
        font: Option<ember_servers::FontId>,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        match font {
            Some(font) => self
                .inner
                .render()
                .draw_text_with_font(font, text, pos, size, color),
            None => self.inner.render().draw_text(text, pos, size, color),
        }
    }
}

/// How far a shadow falls below what casts it, in pixels.
pub const SHADOW_DROP: f32 = 4.0;
/// How far a shadow spreads past its edge, in pixels.
pub const SHADOW_SPREAD: f32 = 10.0;

/// A soft shadow of `color` under `rect` (corners of `radius`): it falls
/// [`SHADOW_DROP`] pixels down and fades out over [`SHADOW_SPREAD`]
/// pixels past the edge, in one draw. Draw it before the box it is
/// under. Nothing when `color` is clear.
pub fn draw_shadow(render: &mut dyn RenderingServer, rect: Rect, radius: f32, color: Color) {
    if color.a <= 0.0 || !(rect.w > 0.0 && rect.h > 0.0) {
        return;
    }
    // The fade runs half inside the rect given and half outside: grown
    // by half the spread, it starts at the box's edge.
    let grow = SHADOW_SPREAD / 2.0;
    let r = Rect::new(
        rect.x - grow,
        rect.y - grow + SHADOW_DROP,
        rect.w + 2.0 * grow,
        rect.h + 2.0 * grow,
    );
    render.draw_rect_soft(r, radius.max(0.0) + grow, SHADOW_SPREAD, color);
}

impl Drop for UiDrawContext<'_, '_> {
    fn drop(&mut self) {
        while self.clips > 0 {
            self.pop_clip();
        }
    }
}
