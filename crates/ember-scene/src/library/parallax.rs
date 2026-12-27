//! `ParallaxLayer`: a depth layer that scrolls slower or faster than the
//! camera, and can be misty (v0.5 A6, ADR-114).

use crate::Node;
use ember_core::Color;
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use glam::{Affine2, Vec2};

/// The most copies of a repeated layer drawn along one axis: a strip far
/// smaller than the view stops there instead of drawing thousands.
pub const MAX_COPIES: i32 = 32;

/// Draws its children as a layer of depth: when a `Camera2D` moves, they
/// move `scroll_factor` times as fast as the world. 0 keeps them fixed
/// to the screen (a sky), 0.5 makes them glide at half speed (far hills),
/// 1 moves them with the world, above 1 faster (leaves in front).
///
/// - `scroll_offset` moves the layer more, in pixels (a script can turn it
///   to make clouds drift).
/// - `repeat_size` tiles the layer: lay a strip out from 0 to its width
///   and it repeats endlessly along x (the same for y). 0 on an axis does
///   not repeat it.
/// - `fog_amount` (0 to 1) tints everything in the layer toward
///   `fog_color`: far layers look misty.
///
/// The layer draws as one block at its `z`: its children sort by their own
/// `z` among themselves, not with the rest of the world. It is shifted by
/// how far the camera's top-left corner is from the world's (0, 0): a
/// camera that shows the world from there, and no camera at all (in the
/// editor too), leave it where it is placed, so it can be laid out. Under
/// a `CanvasLayer` it moves in screen pixels instead.
#[derive(Node, Debug, Clone)]
#[class_name = "ParallaxLayer"]
pub struct ParallaxLayer {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// How fast the layer moves when the camera moves: 0 stays fixed on the
    /// screen (a sky), 0.5 is half as fast as the world (far hills), 1 moves
    /// with the world, more than 1 is faster (things in front).
    #[export]
    pub scroll_factor: Vec2,
    /// Moves the layer more, in pixels. Change it from a script to make
    /// clouds drift.
    #[export]
    pub scroll_offset: Vec2,
    /// The size of one strip of the layer, laid out from 0: the strip
    /// repeats endlessly every that many pixels. 0 on an axis does not
    /// repeat on that axis.
    #[export]
    pub repeat_size: Vec2,
    /// The colour the layer fades toward with fog_amount: the colour of the
    /// mist or of the sky behind.
    #[export]
    pub fog_color: Color,
    /// How misty the layer looks, from 0 (as painted) to 1 (all fog colour).
    /// Far layers want more.
    #[export]
    pub fog_amount: f32,
    #[export]
    pub visible: bool,
    /// Where the whole layer draws among the world: lower is behind. Its
    /// children's own z only sort them inside the layer.
    #[export]
    pub z: f32,
    /// Off: the lights of a Darkness2D do not reach the layer (a far
    /// background); it and everything behind it are darkened flat.
    #[export]
    pub lit: bool,
}

impl Default for ParallaxLayer {
    fn default() -> Self {
        Self {
            name: "ParallaxLayer".into(),
            transform: Transform2D::IDENTITY,
            scroll_factor: Vec2::splat(0.5),
            scroll_offset: Vec2::ZERO,
            repeat_size: Vec2::ZERO,
            fog_color: Color::rgb(0.75, 0.8125, 0.875),
            fog_amount: 0.0,
            visible: true,
            z: 0.0,
            lit: true,
        }
    }
}

impl ParallaxLayer {
    /// A layer moving `factor` times as fast as the world.
    pub fn new(factor: Vec2) -> Self {
        Self {
            scroll_factor: factor,
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: repeat every `size` pixels (0 on an axis: no repeat).
    pub fn repeating(mut self, size: Vec2) -> Self {
        self.repeat_size = size;
        self
    }

    /// Builder: tint toward `color` by `amount` (0 to 1).
    pub fn foggy(mut self, color: Color, amount: f32) -> Self {
        self.fog_color = color;
        self.fog_amount = amount;
        self
    }

    /// Builder: draw the whole layer at `z`.
    pub fn at_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// What the tree needs to draw it.
    pub fn parallax(&self) -> Parallax {
        Parallax {
            factor: self.scroll_factor,
            offset: self.scroll_offset,
            repeat: self.repeat_size,
            fog_color: self.fog_color,
            fog_amount: self.fog_amount,
        }
    }
}

impl Node for ParallaxLayer {
    fn wants_process(&self) -> bool {
        false
    }
    fn wants_physics_process(&self) -> bool {
        false
    }
    fn z(&self) -> f32 {
        self.z
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn parallax(&self) -> Option<Parallax> {
        Some(ParallaxLayer::parallax(self))
    }
    fn unlit(&self) -> bool {
        !self.lit
    }
}

/// Where the camera is, for the layers' shift ([`Parallax::shift`]):
/// the world point at the canvas's top-left corner (the camera's
/// offset, after the limits, the shake and the snap), and the zoom.
///
/// The corner, not the centre: a camera showing the world from (0, 0)
/// leaves every layer where it is placed, so the first frame of a game
/// whose camera starts there looks as the scene was laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParallaxView {
    pub origin: Vec2,
    /// Canvas pixels per world unit, `> 0`.
    pub zoom: f32,
    /// The camera snaps to whole canvas pixels (`Camera2D.pixel_snap`):
    /// the shift does too, so the layer never sits between pixels.
    pub snap: bool,
}

/// A [`ParallaxLayer`]'s settings, as the tree draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parallax {
    pub factor: Vec2,
    pub offset: Vec2,
    pub repeat: Vec2,
    pub fog_color: Color,
    pub fog_amount: f32,
}

impl Parallax {
    /// How far the layer is moved from where it is placed, in its
    /// parent's top space: world units, or screen pixels when `screen`
    /// (under a `CanvasLayer`).
    ///
    /// In the world, the world itself moves by the camera, so a layer
    /// moving at `factor` is pushed back by `(1 - factor) * origin`. On
    /// the screen nothing moves by the camera, so the layer is moved by
    /// `-factor * origin * zoom`, in screen pixels. `offset` is added.
    /// With the view snapping, the shift is rounded to whole canvas
    /// pixels. Without a view only `offset` moves it.
    pub fn shift(&self, view: Option<&ParallaxView>, screen: bool) -> Vec2 {
        let Some(view) = view else {
            return self.offset;
        };
        let zoom = view.zoom.max(f32::MIN_POSITIVE);
        if screen {
            let shift = -self.factor * view.origin * zoom + self.offset;
            if view.snap { shift.round() } else { shift }
        } else {
            let shift = (Vec2::ONE - self.factor) * view.origin + self.offset;
            if view.snap {
                (shift * zoom).round() / zoom
            } else {
                shift
            }
        }
    }

    /// The copies of a repeated layer that cover `visible` (a rect in the
    /// layer's own space): along each axis, the first and last copy
    /// index, copy `k` drawn `k * repeat` from the layer's place. One
    /// more copy on each side covers children that reach a little out
    /// of the strip. An axis that does not repeat has only copy 0; at
    /// most [`MAX_COPIES`] per axis.
    pub fn copies(&self, visible: Rect) -> ((i32, i32), (i32, i32)) {
        fn axis(repeat: f32, lo: f32, len: f32) -> (i32, i32) {
            if repeat.is_nan() || repeat <= 0.0 || !lo.is_finite() || !len.is_finite() {
                return (0, 0);
            }
            let first = (lo / repeat).floor() - 1.0;
            let last = ((lo + len) / repeat).floor() + 1.0;
            let first = first.clamp(-1e6, 1e6) as i32;
            let last = (last.clamp(-1e6, 1e6) as i32).max(first);
            (first, last.min(first + MAX_COPIES - 1))
        }
        (
            axis(self.repeat.x, visible.x, visible.w),
            axis(self.repeat.y, visible.y, visible.h),
        )
    }

    /// The fog to lay over the layer: its colour and amount, `None` when
    /// it has none.
    pub fn fog(&self) -> Option<(Color, f32)> {
        let amount = self.fog_amount.clamp(0.0, 1.0);
        (amount > 0.0).then_some((self.fog_color, amount))
    }
}

/// The box around `rect` mapped through the inverse of `space`: what a
/// rect of the top space covers in a node's own space. `None` when
/// `space` cannot be inverted.
pub(crate) fn rect_in_space(rect: Rect, space: Affine2) -> Option<Rect> {
    if space.matrix2.determinant().abs() <= f32::EPSILON {
        return None;
    }
    let inv = space.inverse();
    let corners = [
        Vec2::new(rect.x, rect.y),
        Vec2::new(rect.x + rect.w, rect.y),
        Vec2::new(rect.x, rect.y + rect.h),
        Vec2::new(rect.x + rect.w, rect.y + rect.h),
    ]
    .map(|p| inv.transform_point2(p));
    let (mut lo, mut hi) = (corners[0], corners[0]);
    for c in &corners[1..] {
        lo = lo.min(*c);
        hi = hi.max(*c);
    }
    Some(Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(factor: f32) -> Parallax {
        ParallaxLayer::new(Vec2::splat(factor)).parallax()
    }

    fn view(origin: Vec2, zoom: f32, snap: bool) -> ParallaxView {
        ParallaxView { origin, zoom, snap }
    }

    #[test]
    fn the_factor_sets_how_far_the_layer_follows_the_camera() {
        let v = view(Vec2::new(100.0, 40.0), 1.0, false);
        // 1 moves with the world: no shift.
        assert_eq!(layer(1.0).shift(Some(&v), false), Vec2::ZERO);
        // 0 is pinned to the screen: pushed by the whole camera.
        assert_eq!(layer(0.0).shift(Some(&v), false), Vec2::new(100.0, 40.0));
        // Half speed: pushed by half of it.
        assert_eq!(layer(0.5).shift(Some(&v), false), Vec2::new(50.0, 20.0));
        // Faster than the world: pulled the other way.
        assert_eq!(layer(1.5).shift(Some(&v), false), Vec2::new(-50.0, -20.0));
    }

    #[test]
    fn a_layer_moves_on_screen_at_its_factor_of_the_world_speed() {
        let p = layer(0.25);
        let a = view(Vec2::new(0.0, 0.0), 2.0, false);
        let b = view(Vec2::new(40.0, 0.0), 2.0, false);
        // A world point at x = 10, in the layer, seen through both views.
        let on_screen = |v: &ParallaxView| (10.0 + p.shift(Some(v), false).x - v.origin.x) * v.zoom;
        // The world moved 40 units * zoom 2 = 80 pixels; the layer a quarter.
        assert_eq!(on_screen(&a) - on_screen(&b), 20.0);
        // Under a CanvasLayer the same speed, in screen pixels.
        let s = |v: &ParallaxView| 10.0 + p.shift(Some(v), true).x;
        assert_eq!(s(&a) - s(&b), 20.0);
    }

    #[test]
    fn the_offset_adds_and_no_view_leaves_only_the_offset() {
        let mut p = layer(0.5);
        p.offset = Vec2::new(3.0, -2.0);
        let v = view(Vec2::new(10.0, 10.0), 1.0, false);
        assert_eq!(p.shift(Some(&v), false), Vec2::new(8.0, 3.0));
        assert_eq!(p.shift(None, false), Vec2::new(3.0, -2.0));
        assert_eq!(p.shift(None, true), Vec2::new(3.0, -2.0));
    }

    #[test]
    fn a_snapping_camera_keeps_the_layer_on_whole_canvas_pixels() {
        let p = layer(0.3);
        // 0.7 * 10.3 = 7.21 world units; at zoom 2 that is 14.42 pixels.
        let v = view(Vec2::new(10.3, 0.0), 2.0, true);
        let shift = p.shift(Some(&v), false);
        assert_eq!(shift.x * 2.0, 14.0);
        assert_eq!((shift.x * 2.0).fract(), 0.0);
        // Without the snap it keeps the fraction.
        let free = p.shift(Some(&view(Vec2::new(10.3, 0.0), 2.0, false)), false);
        assert!((free.x - 7.21).abs() < 1e-4);
        // Under a CanvasLayer: whole screen pixels.
        let s = p.shift(Some(&v), true);
        assert_eq!(s.x, (-0.3f32 * 10.3 * 2.0).round());
    }

    #[test]
    fn repeats_cover_the_view_with_one_spare_copy_each_side() {
        let mut p = layer(0.5);
        p.repeat = Vec2::new(100.0, 0.0);
        // The view shows x 250..570 of the layer: copies 2 to 5 cover it,
        // 1 and 6 spare.
        let ((x0, x1), (y0, y1)) = p.copies(Rect::new(250.0, -50.0, 320.0, 180.0));
        assert_eq!((x0, x1), (1, 6));
        // y does not repeat.
        assert_eq!((y0, y1), (0, 0));
        // To the left of the strip too.
        let ((x0, x1), _) = p.copies(Rect::new(-130.0, 0.0, 50.0, 10.0));
        assert_eq!((x0, x1), (-3, 0));
    }

    #[test]
    fn a_tiny_strip_stops_at_the_copy_limit() {
        let mut p = layer(0.5);
        p.repeat = Vec2::new(1.0, 0.5);
        let ((x0, x1), (y0, y1)) = p.copies(Rect::new(0.0, 0.0, 10_000.0, 10_000.0));
        assert_eq!(x1 - x0 + 1, MAX_COPIES);
        assert_eq!(y1 - y0 + 1, MAX_COPIES);
        // A negative or broken size does not repeat.
        p.repeat = Vec2::new(-5.0, f32::NAN);
        assert_eq!(p.copies(Rect::new(0.0, 0.0, 10.0, 10.0)), ((0, 0), (0, 0)));
    }

    #[test]
    fn fog_is_clamped_and_none_at_zero() {
        let mut p = layer(0.5);
        assert_eq!(p.fog(), None);
        p.fog_amount = 3.0;
        assert_eq!(p.fog().map(|f| f.1), Some(1.0));
        p.fog_amount = -1.0;
        assert_eq!(p.fog(), None);
    }

    #[test]
    fn a_view_rect_is_found_in_a_layer_space() {
        let space =
            Affine2::from_scale_angle_translation(Vec2::splat(2.0), 0.0, Vec2::new(10.0, 0.0));
        let r = rect_in_space(Rect::new(10.0, 0.0, 200.0, 100.0), space).unwrap();
        assert_eq!(r, Rect::new(0.0, 0.0, 100.0, 50.0));
        assert!(rect_in_space(r, Affine2::from_scale(Vec2::ZERO)).is_none());
    }
}
