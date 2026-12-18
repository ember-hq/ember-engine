//! `ScrollContainer`: a vertically scrolling viewport.

use crate::{ChildLayout, Control, ControlBase, UiDrawContext};
use ember_core::math::Rect;
use ember_input::MouseButton;
use glam::Vec2;

/// Width of the scrollbar, in pixels: what the pointer can grab.
/// Reserved on the right only while the content is taller than the
/// container (never with [`ScrollContainer::overlay_bar`]).
pub const SCROLLBAR_WIDTH: f32 = 10.0;
/// Pixels scrolled per wheel notch (a trackpad scrolls by what it
/// moved, point for point).
pub const SCROLL_STEP: f32 = ember_input::NOTCH_POINTS;
/// Smallest scrollbar thumb, in pixels.
const MIN_THUMB: f32 = 24.0;
/// The thumb's drawn width at rest, under the pointer and held.
const THUMB_REST: f32 = 4.0;
const THUMB_NEAR: f32 = 6.0;
const THUMB_HELD: f32 = 8.0;

/// Children are laid out at the container's width and their desired
/// height, from the top of the content, then shifted by the scroll
/// offset. Their drawing and the pointer are clipped to the container
/// (ADR-035). Usually holds a single `VBox`.
///
/// Vertical only. The wheel or a trackpad scrolls while the pointer is
/// over it; the scrollbar's thumb can be dragged, and a press on its
/// track brings the thumb there and drags it from its middle.
pub struct ScrollContainer {
    name: String,
    base: ControlBase,
    scroll: f32,
    content_height: f32,
    /// While the thumb is held: where on it the pointer took it.
    grab: Option<f32>,
    /// The scrollbar floats over the content's right edge instead of
    /// taking room from it ([`overlay_bar`](Self::overlay_bar)).
    pub overlay: bool,
    /// A band of the content to bring into view at the next layout
    /// ([`reveal`](Self::reveal)): its top and height.
    reveal: Option<(f32, f32)>,
}

impl ScrollContainer {
    pub fn new() -> Self {
        Self {
            name: "ScrollContainer".into(),
            base: ControlBase::new(),
            scroll: 0.0,
            content_height: 0.0,
            grab: None,
            overlay: false,
            reveal: None,
        }
    }

    /// The scrollbar floats over the content's right edge: the content
    /// keeps its width whether it scrolls or not, so a padded column
    /// (a dialog's page) keeps the same margins either way. The content
    /// should leave the bar's width free at its right.
    pub fn overlay_bar(mut self) -> Self {
        self.overlay = true;
        self
    }

    /// Scroll the least that shows the content from `top` to
    /// `top + height` (pixels from the content's top): a row picked from
    /// the keyboard. Done now, and again at the next layout, so it holds
    /// for content that is not laid out yet (a list that just opened).
    pub fn reveal(&mut self, top: f32, height: f32) {
        self.reveal = Some((top, height));
        self.apply_reveal();
    }

    fn apply_reveal(&mut self) {
        let Some((top, height)) = self.reveal else {
            return;
        };
        let view = self.rect().h;
        let mut y = self.scroll;
        if top + height > y + view {
            y = top + height - view;
        }
        if top < y {
            y = top;
        }
        self.set_scroll(y);
    }

    /// The scrollbar's thumb is being dragged.
    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// Scroll so the thumb's top sits at `top` (screen y).
    fn thumb_to(&mut self, top: f32) {
        let Some(thumb) = self.thumb() else { return };
        let r = self.rect();
        let travel = r.h - thumb.h;
        if travel > 0.0 {
            self.set_scroll((top - r.y) / travel * self.max_scroll());
        }
    }

    /// Pixels scrolled from the top.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Scroll to `y` pixels from the top, clamped to the content.
    pub fn set_scroll(&mut self, y: f32) {
        self.scroll = y.clamp(0.0, self.max_scroll());
    }

    /// Height of the content at the last layout.
    pub fn content_height(&self) -> f32 {
        self.content_height
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height - self.rect().h).max(0.0)
    }

    fn overflows(&self) -> bool {
        self.content_height > self.rect().h
    }

    /// The visible area, without the scrollbar.
    fn viewport(&self) -> Rect {
        let r = self.rect();
        let bar = if self.overflows() && !self.overlay {
            SCROLLBAR_WIDTH
        } else {
            0.0
        };
        Rect::new(r.x, r.y, (r.w - bar).max(0.0), r.h)
    }

    /// Scrollbar thumb, if the content overflows.
    pub fn thumb(&self) -> Option<Rect> {
        if !self.overflows() {
            return None;
        }
        let r = self.rect();
        let h = (r.h * r.h / self.content_height).max(MIN_THUMB).min(r.h);
        let travel = r.h - h;
        let t = if self.max_scroll() > 0.0 {
            self.scroll / self.max_scroll()
        } else {
            0.0
        };
        Some(Rect::new(
            r.x + r.w - SCROLLBAR_WIDTH,
            r.y + travel * t,
            SCROLLBAR_WIDTH,
            h,
        ))
    }
}

impl Default for ScrollContainer {
    fn default() -> Self {
        Self::new()
    }
}

crate::widgets::ui_object!(ScrollContainer, "ScrollContainer");

impl Control for ScrollContainer {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    /// The viewport moved up by the scroll offset.
    fn content_rect(&self) -> Rect {
        let v = self.viewport();
        Rect::new(v.x, v.y - self.scroll, v.w, v.h)
    }

    /// Wants only its `min_size`: a scroll area takes the room it is given
    /// instead of growing to its content.
    fn measure_children(&self, own: glam::Vec2, _children: &[Vec2]) -> Vec2 {
        own
    }

    fn arrange_children(&self, content: Rect, children: &[ChildLayout]) -> Option<Vec<Rect>> {
        Some(
            children
                .iter()
                .map(|c| {
                    let h = c.desired.y.max(c.min_size.y);
                    Rect::new(content.x + c.offset.x, content.y + c.offset.y, content.w, h)
                })
                .collect(),
        )
    }

    fn children_arranged(&mut self, rects: &[Rect]) {
        let top = self.content_rect().y;
        self.content_height = rects.iter().map(|r| r.y + r.h - top).fold(0.0, f32::max);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        self.apply_reveal();
        self.reveal = None;
    }

    fn clip_children(&self) -> Option<Rect> {
        Some(self.viewport())
    }

    /// Wheel up (positive y, in points) scrolls towards the top.
    fn on_mouse_wheel(&mut self, delta: f32) {
        self.set_scroll(self.scroll - delta);
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        let Some(thumb) = self.thumb() else { return };
        if pos.x < thumb.x {
            return;
        }
        if (thumb.y..thumb.y + thumb.h).contains(&pos.y) {
            self.grab = Some(pos.y - thumb.y);
        } else {
            let grab = thumb.h * 0.5;
            self.grab = Some(grab);
            self.thumb_to(pos.y - grab);
        }
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        if let Some(grab) = self.grab {
            self.thumb_to(pos.y - grab);
        }
    }

    fn on_mouse_up(&mut self, _button: MouseButton, _pos: Vec2) {
        self.grab = None;
    }

    fn draw_control(&self, _ui: &mut UiDrawContext) {}

    /// A slim pill at rest that widens under the pointer and while held,
    /// over a faint track while it can be grabbed.
    fn draw_overlay(&self, ui: &mut UiDrawContext) {
        let Some(thumb) = self.thumb() else { return };
        let color = ui.theme().scrollbar;
        let (near, held) = (self.base.hovered, self.grab.is_some());
        let r = self.rect();
        if near || held {
            let track = Rect::new(thumb.x + 1.0, r.y + 1.0, thumb.w - 2.0, r.h - 2.0);
            ui.draw_background_rounded(track, track.w * 0.5, color.with_alpha(0.12));
        }
        let (w, alpha) = match (held, near) {
            (true, _) => (THUMB_HELD, 1.0),
            (false, true) => (THUMB_NEAR, 0.85),
            (false, false) => (THUMB_REST, 0.6),
        };
        let pill = Rect::new(
            thumb.x + (thumb.w - w) * 0.5,
            thumb.y + 2.0,
            w,
            (thumb.h - 4.0).max(w),
        );
        ui.draw_background_rounded(pill, w * 0.5, color.with_alpha(color.a * alpha));
    }
}

crate::control_node!(ScrollContainer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_scrolls_the_least_to_show_a_band() {
        let mut s = sc(100.0, 400.0);
        s.reveal(150.0, 28.0);
        assert_eq!(s.scroll(), 78.0, "down until its bottom shows");
        s.reveal(160.0, 28.0);
        assert_eq!(s.scroll(), 88.0);
        s.reveal(120.0, 28.0);
        assert_eq!(s.scroll(), 88.0, "already shown: it stays");
        s.reveal(20.0, 28.0);
        assert_eq!(s.scroll(), 20.0, "up until its top shows");
        // Asked before the content is laid out: done at the layout.
        let mut s = sc(100.0, 0.0);
        s.reveal(300.0, 28.0);
        assert_eq!(s.scroll(), 0.0);
        let top = s.content_rect().y;
        s.children_arranged(&[Rect::new(0.0, top, 100.0, 400.0)]);
        assert_eq!(s.scroll(), 228.0);
    }

    fn sc(h: f32, content: f32) -> ScrollContainer {
        let mut s = ScrollContainer::new();
        s.base.rect = Rect::new(0.0, 0.0, 100.0, h);
        s.content_height = content;
        s
    }

    #[test]
    fn scroll_is_clamped_to_the_content() {
        let mut s = sc(100.0, 250.0);
        s.set_scroll(1000.0);
        assert_eq!(s.scroll(), 150.0);
        s.set_scroll(-5.0);
        assert_eq!(s.scroll(), 0.0);
        assert_eq!(sc(100.0, 50.0).max_scroll(), 0.0);
    }

    #[test]
    fn the_wheel_scrolls_point_for_point_up_towards_the_top() {
        let mut s = sc(100.0, 400.0);
        s.on_mouse_wheel(-SCROLL_STEP);
        assert_eq!(s.scroll(), SCROLL_STEP);
        s.on_mouse_wheel(3.0);
        assert_eq!(s.scroll(), SCROLL_STEP - 3.0, "a trackpad's few points");
        s.on_mouse_wheel(100.0);
        assert_eq!(s.scroll(), 0.0);
    }

    #[test]
    fn thumb_only_when_overflowing_and_tracks_the_scroll() {
        assert_eq!(sc(100.0, 100.0).thumb(), None);
        let mut s = sc(100.0, 400.0);
        assert_eq!(s.thumb(), Some(Rect::new(90.0, 0.0, 10.0, 25.0)));
        s.set_scroll(300.0);
        assert_eq!(s.thumb(), Some(Rect::new(90.0, 75.0, 10.0, 25.0)));
    }

    #[test]
    fn an_overlay_bar_leaves_the_content_its_width() {
        let mut s = sc(100.0, 400.0);
        assert_eq!(s.content_rect().w, 100.0 - SCROLLBAR_WIDTH);
        s.overlay = true;
        assert_eq!(s.content_rect().w, 100.0, "the same as without a bar");
        assert_eq!(sc(100.0, 50.0).content_rect().w, 100.0);
        assert_eq!(s.thumb(), Some(Rect::new(90.0, 0.0, 10.0, 25.0)));
    }

    #[test]
    fn dragging_the_thumb_scrolls_with_it() {
        let mut s = sc(100.0, 400.0);
        // Taken 5 points into the thumb, moved down half its travel.
        s.on_mouse_down(MouseButton::Left, Vec2::new(95.0, 5.0));
        assert!(s.dragging());
        s.on_mouse_drag(Vec2::new(95.0, 5.0 + 37.5));
        assert_eq!(s.scroll(), 150.0);
        s.on_mouse_drag(Vec2::new(95.0, 500.0));
        assert_eq!(s.scroll(), 300.0, "held at the end");
        s.on_mouse_up(MouseButton::Left, Vec2::new(95.0, 500.0));
        assert!(!s.dragging());
        s.on_mouse_drag(Vec2::new(95.0, 0.0));
        assert_eq!(s.scroll(), 300.0, "let go");
    }

    #[test]
    fn a_press_on_the_track_brings_the_thumb_and_a_press_on_the_list_does_not() {
        let mut s = sc(100.0, 400.0);
        s.on_mouse_down(MouseButton::Left, Vec2::new(40.0, 80.0));
        assert!(!s.dragging());
        assert_eq!(s.scroll(), 0.0);
        // The thumb (25 high) centred on y 50: its top at 37.5, half way.
        s.on_mouse_down(MouseButton::Left, Vec2::new(95.0, 50.0));
        assert_eq!(s.scroll(), 150.0);
        assert!(s.dragging());
    }
}
