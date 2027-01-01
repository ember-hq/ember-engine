//! Tooltips: a short text shown near the pointer once it rests on a
//! control.
//!
//! A control gets one with [`ControlExt::with_tooltip`](crate::ControlExt::with_tooltip)
//! (or by setting [`ControlBase::tooltip`](crate::ControlBase::tooltip)).
//! Its [`UiRoot`](crate::UiRoot) shows the text after the pointer has
//! stayed on the control for [`TOOLTIP_DELAY`] seconds, and hides it when
//! the pointer leaves, a mouse button goes down, the wheel turns or a
//! key is pressed. It shows again only after the pointer leaves and
//! comes back.
//!
//! The box is drawn by the root after every control, so it is on top
//! of the UI. It is no control itself: it never takes the pointer, a
//! click or a key. It sits below and to the right of the pointer, moved
//! to stay inside the window, and wraps its text at
//! [`TOOLTIP_MAX_WIDTH`].

use crate::Theme;
use ember_core::Color;
use ember_core::math::Rect;
use ember_scene::NodeId;
use ember_servers::RenderingServer;
use glam::Vec2;

/// Seconds the pointer rests on a control before its tooltip shows.
pub const TOOLTIP_DELAY: f32 = 0.5;

/// The widest a tooltip's text runs before it wraps, in pixels.
pub const TOOLTIP_MAX_WIDTH: f32 = 300.0;

/// Space between the box's edge and its text.
const PADDING: Vec2 = Vec2::new(8.0, 5.0);
/// Where the box starts from the pointer.
const FROM_POINTER: Vec2 = Vec2::new(12.0, 18.0);
/// The least room kept between the box and the window's edge.
const EDGE: f32 = 4.0;
/// Extra space between two lines of text.
const LINE_GAP: f32 = 3.0;

/// Another look for a [`UiRoot`](crate::UiRoot)'s tooltips (v0.6.4),
/// set with [`UiRoot::set_tooltip_style`](crate::UiRoot::set_tooltip_style).
/// Without one they take the theme's button and panel border colours.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct TooltipStyle {
    pub background: Color,
    pub border: Color,
    /// Seconds the pointer rests before it shows.
    pub delay: f32,
    /// Draw a shortcut at the end of a one-line text, "Move (W)", as a
    /// key cap.
    pub keys: bool,
}

impl TooltipStyle {
    /// These colours, [`TOOLTIP_DELAY`] and no key caps.
    pub fn new(background: Color, border: Color) -> Self {
        Self {
            background,
            border,
            delay: TOOLTIP_DELAY,
            keys: false,
        }
    }

    pub fn with_delay(mut self, seconds: f32) -> Self {
        self.delay = seconds;
        self
    }

    pub fn with_keys(mut self) -> Self {
        self.keys = true;
        self
    }
}

/// A key cap in a tooltip: room at its text's sides, and before it.
const KEY_PAD: f32 = 5.0;
const KEY_GAP: f32 = 8.0;

/// `text` cut before the shortcut it ends with: "Move (W)" is "Move"
/// and "W". A remark in parentheses, "Play (from here)", is none.
fn split_key(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_suffix('.').unwrap_or(text);
    let (name, rest) = text.rsplit_once(" (")?;
    let key = rest.strip_suffix(')')?;
    let last = key.trim_start_matches(['⌘', '⇧', '⌥', '⌃']);
    let last = last.rsplit_once('+').map_or(last, |(_, l)| l);
    let named = [
        "Space",
        "Esc",
        "Tab",
        "Enter",
        "Return",
        "Delete",
        "Backspace",
        "Home",
        "End",
    ];
    let function = last
        .strip_prefix('F')
        .is_some_and(|n| n.parse::<u8>().is_ok());
    let one = last.chars().count() == 1 && !last.chars().all(|c| c.is_lowercase());
    (!name.is_empty() && (one || function || named.contains(&last))).then_some((name, key))
}

/// A tooltip on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Tooltip {
    /// The control it describes.
    pub owner: NodeId,
    /// Its text, as the control gives it.
    pub text: String,
    /// The text, wrapped.
    pub lines: Vec<String>,
    /// The box, in screen pixels.
    pub rect: Rect,
    /// The text's size.
    pub size: f32,
    line_height: f32,
    offset_y: f32,
    /// The shortcut drawn as a key cap after the text: itself, where
    /// its cap starts and how wide it is.
    key: Option<(String, f32, f32)>,
}

/// What a [`UiRoot`](crate::UiRoot) knows about its tooltip between
/// frames.
#[derive(Debug, Default)]
pub(crate) struct TooltipState {
    /// The control under the pointer that has a tooltip.
    over: Option<NodeId>,
    /// How long the pointer has rested on it.
    held: f32,
    /// A press hid it; it stays hidden until the pointer leaves.
    dismissed: bool,
    /// Where the pointer was when it showed.
    at: Vec2,
    shown: Option<Tooltip>,
    pub(crate) style: Option<TooltipStyle>,
}

/// What happened this frame that matters to a tooltip.
pub(crate) struct TooltipFrame<'a> {
    /// The deepest hovered control with a tooltip, and its text.
    pub target: Option<(NodeId, &'a str)>,
    pub pointer: Vec2,
    /// A mouse button went down, the wheel turned or a key was pressed.
    pub pressed: bool,
    pub dt: f32,
    pub viewport: Rect,
}

impl TooltipState {
    pub fn shown(&self) -> Option<&Tooltip> {
        self.shown.as_ref()
    }

    pub fn update(&mut self, frame: TooltipFrame, render: &dyn RenderingServer, theme: &Theme) {
        let owner = frame.target.map(|(id, _)| id);
        if owner != self.over {
            self.over = owner;
            self.held = 0.0;
            self.dismissed = false;
            self.shown = None;
        }
        let Some((owner, text)) = frame.target else {
            return;
        };
        if frame.pressed {
            self.dismissed = true;
            self.shown = None;
        }
        if self.dismissed {
            return;
        }
        self.held += frame.dt;
        if self.held < self.style.map_or(TOOLTIP_DELAY, |s| s.delay) {
            return;
        }
        // Placed once, where the pointer was when it showed; laid out
        // again only if the control changes its text.
        match &self.shown {
            Some(t) if t.text == text => return,
            Some(_) => {}
            None => self.at = frame.pointer,
        }
        let keys = self.style.is_some_and(|s| s.keys);
        let key = split_key(text).filter(|_| keys && !text.contains('\n'));
        self.shown = Some(layout(
            owner,
            text,
            key,
            self.at,
            frame.viewport,
            render,
            theme,
        ));
    }

    pub fn draw(&self, render: &mut dyn RenderingServer, theme: &Theme) {
        let Some(t) = &self.shown else { return };
        let r = t.rect;
        let radius = theme.tooltip_radius;
        let (fill, border) = self
            .style
            .map_or((theme.button_bg_normal, theme.panel_border), |s| {
                (s.background, s.border)
            });
        if radius > 0.0 {
            crate::draw_shadow(render, r, radius, theme.shadow);
            render.draw_rect_rounded(r, radius, fill);
            render.draw_rect_rounded_outline(r, radius, 1.0, border);
        } else {
            render.draw_rect(
                Rect::new(r.x + 2.0, r.y + 2.0, r.w, r.h),
                Color::new(0.0, 0.0, 0.0, 0.35),
            );
            render.draw_rect(r, fill);
            render.draw_rect_outline(r, 1.0, border);
        }
        for (i, line) in t.lines.iter().enumerate() {
            let y = r.y + PADDING.y + i as f32 * t.line_height + t.offset_y;
            render.draw_text(line, Vec2::new(r.x + PADDING.x, y), t.size, theme.text);
        }
        if let Some((key, x, w)) = &t.key {
            let h = t.line_height - LINE_GAP + 2.0;
            let cap = Rect::new(r.x + x, r.y + (r.h - h) / 2.0, *w, h);
            render.draw_rect_rounded(cap, 4.0, theme.keycap_bg);
            render.draw_rect_rounded_outline(cap, 4.0, 1.0, theme.keycap_border);
            let y = r.y + PADDING.y + t.offset_y;
            render.draw_text(key, Vec2::new(cap.x + KEY_PAD, y), t.size, theme.text);
        }
    }
}

/// The text size a tooltip uses under `theme`: a step under the body
/// text, never under the captions'.
pub fn tooltip_text_size(theme: &Theme) -> f32 {
    (theme.font_size - 1.0).max(theme.font_size_small)
}

fn layout(
    owner: NodeId,
    text: &str,
    key: Option<(&str, &str)>,
    pointer: Vec2,
    viewport: Rect,
    render: &dyn RenderingServer,
    theme: &Theme,
) -> Tooltip {
    let size = tooltip_text_size(theme);
    let max_w = TOOLTIP_MAX_WIDTH.min(viewport.w - 2.0 * (EDGE + PADDING.x));
    let width = |s: &str| render.measure_line(None, s, size).width;
    let lines = wrap(key.map_or(text, |k| k.0), max_w, width);
    let sample = render.measure_line(None, "Ag", size);
    let line_height = sample.height + LINE_GAP;
    let text_w = lines.iter().map(|l| width(l)).fold(0.0, f32::max);
    // The cap goes after the last line's text.
    let key = key.map(|(_, key)| {
        let x = PADDING.x + lines.last().map_or(0.0, |l| width(l)) + KEY_GAP;
        (key.to_string(), x, width(key) + 2.0 * KEY_PAD)
    });
    let key = key.filter(|_| lines.len() == 1);
    let end = key.as_ref().map_or(0.0, |(_, x, w)| x + w - PADDING.x);
    let w = text_w.max(end) + 2.0 * PADDING.x;
    let h = lines.len() as f32 * line_height - LINE_GAP + 2.0 * PADDING.y;
    let right = viewport.x + viewport.w - EDGE;
    let bottom = viewport.y + viewport.h - EDGE;
    let mut x = pointer.x + FROM_POINTER.x;
    let mut y = pointer.y + FROM_POINTER.y;
    if x + w > right {
        x = right - w;
    }
    if y + h > bottom {
        // Above the pointer instead, so it does not cover what it names.
        y = pointer.y - h - EDGE;
    }
    x = x.max(viewport.x + EDGE);
    y = y.max(viewport.y + EDGE);
    Tooltip {
        owner,
        text: text.to_string(),
        lines,
        rect: Rect::new(x, y, w, h),
        size,
        line_height,
        offset_y: sample.offset_y,
        key,
    }
}

/// `text` cut into lines no wider than `max` (a word wider than that
/// keeps a line of its own). A line break in the text starts a new line.
fn wrap(text: &str, max: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if line.is_empty() {
                line.push_str(word);
                continue;
            }
            let longer = format!("{line} {word}");
            if width(&longer) > max {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::{MockRenderer, RecordedCall};

    fn drawn(theme: &Theme) -> Vec<RecordedCall> {
        let rect = Rect::new(10.0, 10.0, 80.0, 24.0);
        let state = TooltipState {
            shown: Some(Tooltip {
                owner: NodeId::default(),
                text: "Hi".into(),
                lines: vec!["Hi".into()],
                rect,
                size: 12.0,
                line_height: 14.0,
                offset_y: 10.0,
                key: None,
            }),
            ..TooltipState::default()
        };
        let mut r = MockRenderer::new();
        r.begin_frame(Rect::new(0.0, 0.0, 200.0, 200.0));
        state.draw(&mut r, theme);
        r.take_calls()
    }

    #[test]
    fn a_square_theme_draws_the_tooltip_as_before_and_a_rounded_one_softly() {
        let square = drawn(&Theme::dark());
        assert!(matches!(square[0], RecordedCall::DrawRect { .. }));
        assert!(matches!(square[1], RecordedCall::DrawRect { .. }));
        assert!(matches!(square[2], RecordedCall::DrawRectOutline { .. }));
        let mut t = Theme::dark();
        t.tooltip_radius = 8.0;
        let round = drawn(&t);
        assert!(matches!(round[0], RecordedCall::DrawRectSoft { .. }));
        assert!(matches!(round[1], RecordedCall::DrawRectSoft { .. }));
        assert!(matches!(
            round[2],
            RecordedCall::DrawRectRounded {
                radius: 8.0,
                thickness: None,
                ..
            }
        ));
        assert!(matches!(
            round[3],
            RecordedCall::DrawRectRounded {
                radius: 8.0,
                thickness: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn a_shortcut_at_the_end_is_told_from_a_remark() {
        assert_eq!(split_key("Move (W)"), Some(("Move", "W")));
        assert_eq!(split_key("Undo (⌘Z)"), Some(("Undo", "⌘Z")));
        assert_eq!(split_key("Save it (⌘S)."), Some(("Save it", "⌘S")));
        assert_eq!(split_key("Back (Alt+←)"), Some(("Back", "Alt+←")));
        assert_eq!(split_key("Step over (F10)"), Some(("Step over", "F10")));
        assert_eq!(split_key("Play (Space)"), Some(("Play", "Space")));
        for plain in [
            "Move",
            "Play (from here)",
            "Show it (double-click: big)",
            "f (x)",
        ] {
            assert_eq!(split_key(plain), None, "{plain}");
        }
    }

    #[test]
    fn a_style_recolours_the_tooltip_and_draws_its_key() {
        let r = MockRenderer::new();
        let screen = Rect::new(0.0, 0.0, 400.0, 200.0);
        let theme = Theme::dark();
        let make = |key| {
            layout(
                NodeId::default(),
                "Move (W)",
                key,
                Vec2::ZERO,
                screen,
                &r,
                &theme,
            )
        };
        assert_eq!(make(None).key, None);
        let t = make(split_key("Move (W)"));
        assert_eq!(t.lines, ["Move"]);
        assert_eq!(t.text, "Move (W)", "what the control says");
        let (key, x, w) = t.key.clone().unwrap();
        assert_eq!(key, "W");
        assert!(
            (x + w + PADDING.x - t.rect.w).abs() < 1e-3,
            "inside the box"
        );
        let style = TooltipStyle::new(Color::RED, Color::GREEN).with_keys();
        assert_eq!(style.delay, TOOLTIP_DELAY);
    }

    #[test]
    fn text_wraps_at_the_width_and_at_line_breaks() {
        let width = |s: &str| s.chars().count() as f32 * 10.0;
        let lines = wrap("one two three four\nfive", 100.0, width);
        assert_eq!(lines, ["one two", "three four", "five"]);
        let lines = wrap("unbreakablewordhere ok", 100.0, width);
        assert_eq!(lines, ["unbreakablewordhere", "ok"]);
        assert_eq!(wrap("", 100.0, width), [""]);
    }
}
