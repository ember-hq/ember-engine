//! `Segmented`: a row of two to a few choices of which one is picked
//! (v0.4 D7.7), drawn as one field with the picked segment raised.
//!
//! ```text
//!   ┌──────────────┬──────────────┐
//!   │▓ In the editor▓│  In a window │
//!   └──────────────┴──────────────┘
//! ```
//!
//! The segments share the width equally. A click on one, or Left /
//! Right while focused, picks it and emits [`SegmentPicked`];
//! [`set_selected`](Segmented::set_selected) picks from outside, with
//! no signal.

use crate::{Control, ControlBase, Measure, UiDrawContext};
use ember_core::math::Rect;
use ember_input::{Key, MouseButton};
use ember_scene::NodeId;
use glam::Vec2;

/// Room around a segment's text: sideways and up and down.
const SEGMENT_PAD: Vec2 = Vec2::new(14.0, 6.0);
/// Room between the field's edge and the segments.
const INSET: f32 = 2.0;

/// The user picked segment `index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentPicked {
    pub control: NodeId,
    pub index: usize,
}

/// See the [module docs](self).
pub struct Segmented {
    name: String,
    base: ControlBase,
    pub options: Vec<String>,
    selected: usize,
    /// `None` = `Theme::font_size`.
    pub size: Option<f32>,
}

impl Segmented {
    pub fn new<S: Into<String>>(options: impl IntoIterator<Item = S>, selected: usize) -> Self {
        let options: Vec<String> = options.into_iter().map(Into::into).collect();
        let selected = selected.min(options.len().saturating_sub(1));
        Self {
            name: "Segmented".into(),
            base: ControlBase::new(),
            options,
            selected,
            size: None,
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Pick from outside, without a signal (out of range: ignored).
    pub fn set_selected(&mut self, index: usize) {
        if index < self.options.len() {
            self.selected = index;
        }
    }

    fn pick(&mut self, index: usize) {
        if index >= self.options.len() || index == self.selected {
            return;
        }
        self.selected = index;
        self.base
            .emit(move |control| SegmentPicked { control, index });
    }

    /// Segment `index`'s rect.
    pub fn segment_rect(&self, index: usize) -> Rect {
        let r = self.rect();
        let n = self.options.len().max(1) as f32;
        let inner_w = (r.w - 2.0 * INSET).max(0.0);
        let w = inner_w / n;
        Rect::new(
            r.x + INSET + w * index as f32,
            r.y + INSET,
            w,
            (r.h - 2.0 * INSET).max(0.0),
        )
    }

    /// The segment under `pos`.
    pub fn segment_at(&self, pos: Vec2) -> Option<usize> {
        (0..self.options.len()).find(|&i| self.segment_rect(i).contains(pos))
    }
}

impl Default for Segmented {
    fn default() -> Self {
        Self::new(Vec::<String>::new(), 0)
    }
}

crate::widgets::ui_object!(Segmented, "Segmented");

impl Control for Segmented {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, m: &Measure) -> Vec2 {
        let size = self.size.unwrap_or(m.theme().font_size);
        let widest = self
            .options
            .iter()
            .map(|o| m.text(o, size))
            .fold(Vec2::ZERO, |a, b| a.max(b));
        let seg = widest + 2.0 * SEGMENT_PAD;
        let n = self.options.len().max(1) as f32;
        Vec2::new(seg.x * n + 2.0 * INSET, seg.y + 2.0 * INSET).max(self.min_size())
    }

    fn focusable(&self) -> bool {
        !self.options.is_empty()
    }

    fn on_mouse_up(&mut self, button: MouseButton, pos: Vec2) {
        if button == MouseButton::Left
            && self.base.pressed
            && let Some(i) = self.segment_at(pos)
        {
            self.pick(i);
        }
    }

    fn on_key_press(&mut self, key: Key) {
        match key {
            Key::Left if self.selected > 0 => self.pick(self.selected - 1),
            Key::Right => self.pick(self.selected + 1),
            _ => {}
        }
    }

    /// The field in `field_bg` with its border; the picked segment in
    /// the hovered button colour with bright text, the others dim.
    fn draw_control(&self, ui: &mut UiDrawContext) {
        let theme = ui.theme().clone();
        let r = self.rect();
        let radius = theme.corner_radius;
        // The field's corners round a little more than the segments'.
        let outer = if radius > 0.0 { radius + INSET } else { 0.0 };
        ui.draw_background_rounded(r, outer, theme.field_bg);
        let border = if ui.is_focused() && theme.button_focus_ring {
            theme.focus_border
        } else {
            theme.field_border
        };
        ui.draw_border_rounded(r, outer, 1.0, border);
        let size = self.size.unwrap_or(theme.font_size);
        for (i, text) in self.options.iter().enumerate() {
            let seg = self.segment_rect(i);
            let picked = i == self.selected;
            if picked {
                ui.draw_background_rounded(seg, radius, theme.button_bg_hover);
            }
            let color = if picked { theme.text } else { theme.text_dim };
            let m = ui.render().measure_line(None, text, size);
            let x = seg.x + (seg.w - m.width) / 2.0;
            let y = seg.y + (seg.h - m.height) / 2.0 + m.offset_y;
            ui.draw_text(text, Vec2::new(x, y), size, color);
        }
    }
}

crate::control_node!(Segmented);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_emits_once_and_ignores_the_same_or_missing_segment() {
        let mut s = Segmented::new(["In the editor", "In a window"], 0);
        s.pick(1);
        assert_eq!(s.selected(), 1);
        assert_eq!(s.base().queued_signals(), 1);
        s.pick(1);
        s.pick(5);
        assert_eq!(s.base().queued_signals(), 1);
        s.set_selected(0);
        assert_eq!(s.selected(), 0);
        assert_eq!(s.base().queued_signals(), 1, "set_selected is silent");
        s.on_key_press(Key::Right);
        assert_eq!(s.selected(), 1);
        s.on_key_press(Key::Right);
        assert_eq!(s.selected(), 1, "no wrap");
    }

    #[test]
    fn segments_share_the_width() {
        let mut s = Segmented::new(["a", "b"], 5);
        assert_eq!(s.selected(), 1, "clamped");
        s.set_rect(Rect::new(0.0, 0.0, 204.0, 30.0));
        assert_eq!(s.segment_rect(0), Rect::new(2.0, 2.0, 100.0, 26.0));
        assert_eq!(s.segment_rect(1), Rect::new(102.0, 2.0, 100.0, 26.0));
        assert_eq!(s.segment_at(Vec2::new(150.0, 10.0)), Some(1));
        assert_eq!(s.segment_at(Vec2::new(300.0, 10.0)), None);
    }
}
