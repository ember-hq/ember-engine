//! `Camera2D` and the world view it gives the tree (ADR-069).

use crate::fx::ScreenShake;
use crate::tween::Ease;
use crate::{Node, NodeContext, NodeId};
use ember_core::math::{Rect, Transform2D};
use ember_macros::Node;
use ember_servers::Camera2d;
use glam::Vec2;

/// What the world looks like through a [`Camera2D`]: the world point at
/// the centre of the canvas, the zoom, the area the view keeps to, and a
/// shake offset. [`NodeTree::draw`](crate::NodeTree::draw) turns it into
/// a [`Camera2d`] for the canvas being drawn ([`Self::camera`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldView {
    pub center: Vec2,
    /// Canvas pixels per world unit, `> 0`.
    pub zoom: f32,
    /// The world rect the view stays inside, if any.
    pub limits: Option<Rect>,
    /// Added after the limits, in world units.
    pub shake: Vec2,
    /// Round the camera to whole canvas pixels (`Camera2D.pixel_snap`).
    pub snap: bool,
    /// With `snap`: show the rounded-away part by shifting the picture
    /// (`Camera2D.smooth_scroll`).
    pub smooth: bool,
}

impl WorldView {
    pub fn centered_on(center: Vec2) -> Self {
        Self {
            center,
            zoom: 1.0,
            limits: None,
            shake: Vec2::ZERO,
            snap: false,
            smooth: false,
        }
    }

    /// The camera offset before it is snapped.
    fn raw_offset(&self, canvas: Vec2) -> Vec2 {
        let zoom = self.zoom.max(f32::MIN_POSITIVE);
        self.clamped_center(canvas) + self.shake - canvas / zoom / 2.0
    }

    /// With `snap` on: the part of the camera's place that was rounded
    /// away to reach a whole canvas pixel, in canvas pixels, each axis
    /// within half a pixel (v0.5 A5). Zero without `snap`.
    pub fn pixel_remainder(&self, canvas: Vec2) -> Vec2 {
        if !self.snap {
            return Vec2::ZERO;
        }
        let zoom = self.zoom.max(f32::MIN_POSITIVE);
        let raw = self.raw_offset(canvas);
        (raw - Camera2d::snapped_offset(raw, zoom)) * zoom
    }

    /// The centre after the limits: on each axis, kept far enough inside
    /// them that the view shows nothing beyond, or in their middle when
    /// they are smaller than the view.
    pub fn clamped_center(&self, canvas: Vec2) -> Vec2 {
        let Some(l) = self.limits else {
            return self.center;
        };
        let half = canvas / self.zoom.max(f32::MIN_POSITIVE) / 2.0;
        let axis = |c: f32, min: f32, len: f32, half: f32| {
            if len <= half * 2.0 {
                min + len / 2.0
            } else {
                // Not `clamp`, which panics when rounding puts the highest
                // centre below the lowest.
                c.min(min + len - half).max(min + half)
            }
        };
        Vec2::new(
            axis(self.center.x, l.x, l.w, half.x),
            axis(self.center.y, l.y, l.h, half.y),
        )
    }

    /// The camera that shows this view on a `canvas`-sized canvas.
    pub fn camera(&self, canvas: Vec2) -> Camera2d {
        let zoom = self.zoom.max(f32::MIN_POSITIVE);
        let offset = self.raw_offset(canvas);
        let offset = if self.snap {
            Camera2d::snapped_offset(offset, zoom)
        } else {
            offset
        };
        Camera2d::at(offset).with_zoom(zoom)
    }
}

/// Moves the world view. Each frame it looks at its target — the node at
/// `follow` (a path from the camera, such as `"../Player"`), or its own
/// place when `follow` is empty — gliding there at `smoothing` (per
/// second; `0` snaps), and shows it at the centre of the canvas,
/// `zoom` times bigger, moved by `offset`. With `limits` on, the view
/// stays inside `limit_min`..`limit_max`. [`Self::shake`] shakes it.
///
/// `offset` moves what the camera looks at, so the limits keep it in;
/// the shake and `nudge` (v0.5 E1) move the view after the limits, so a
/// game's own shake or kick is never eaten by them. [`Self::shown_zoom`]
/// (Luau `camera:shown_zoom()`) is the zoom the view shows, framing and
/// `whole_zoom` included.
///
/// Only a camera with `current` on moves the view (the last one to run
/// wins). The UI is not moved: `UiRoot` draws in screen space. Without a
/// current camera the world is drawn as before, unmoved.
#[derive(Node, Debug, Clone)]
#[class_name = "Camera2D"]
pub struct Camera2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// On: this camera moves the view. Only one camera should be current.
    #[export]
    pub current: bool,
    /// How much bigger the world looks: 1 is normal, 2 is twice as big.
    #[export]
    pub zoom: f32,
    /// Moves the view from what it follows, in world pixels. The limits keep
    /// it in; use nudge for a push they must not stop.
    #[export]
    pub offset: Vec2,
    /// Moves the view after the limits, in world pixels, like the shake: a
    /// kick or a game's own shake that the limits do not eat. (0, 0): none.
    #[export]
    pub nudge: Vec2,
    /// On: the view is rounded to whole canvas pixels, so no pixel swims or
    /// shimmers when the camera moves in small steps. Use a whole zoom (1, 2,
    /// 3) with it. Off: the view can sit between pixels, as before.
    #[export]
    pub pixel_snap: bool,
    /// With pixel_snap on and sharp pixels in the project: the part of a
    /// pixel the snap took away is shown by moving the picture a whole window
    /// pixel at a time, so slow scrolling stays smooth. The HUD is then drawn
    /// over the world at window resolution. Off: the classic pixel-snapped
    /// look, the world moves a whole canvas pixel at a time.
    #[export]
    pub smooth_scroll: bool,
    /// The node to keep in the middle, as a path from the camera (../Player).
    /// Empty: the camera's own place.
    #[export]
    pub follow: String,
    /// How fast the view glides to its target, per second. 0 snaps at once;
    /// around 5 is a soft follow.
    #[export]
    pub smoothing: f32,
    /// On: the view stays inside limit_min and limit_max.
    #[export]
    pub limits: bool,
    /// The top-left corner the view may show, in world pixels, when limits is
    /// on.
    #[export]
    pub limit_min: Vec2,
    /// The bottom-right corner the view may show, in world pixels, when limits
    /// is on.
    #[export]
    pub limit_max: Vec2,
    /// On: the zoom the view shows is a whole number (2, 3, 8) or a whole
    /// share (1/2, 1/3), so every art pixel stays the same size while a zoom
    /// moves or a framing fits. Use it with pixel_snap.
    #[export]
    pub whole_zoom: bool,
    center: Option<Vec2>,
    shake: ScreenShake,
    /// A zoom on its way ([`Self::zoom_to`]).
    zooming: Option<ZoomMove>,
    /// Targets kept in view ([`Self::frame`]).
    framing: Option<Framing>,
    /// What the framing shows this frame: centre, zoom, and how far it
    /// has taken over (0 the camera's own view, 1 the framing).
    framed: Option<(Vec2, f32, f32)>,
}

/// A zoom moving from one factor to another.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ZoomMove {
    from: f32,
    to: f32,
    elapsed: f32,
    seconds: f32,
    ease: Ease,
}

/// What [`Camera2D::frame`] keeps in view: a world point, or a node
/// (followed as it moves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FrameTarget {
    Point(Vec2),
    Node(NodeId),
}

#[derive(Debug, Clone, PartialEq)]
struct Framing {
    targets: Vec<FrameTarget>,
    /// Pixels of room around them, in canvas pixels.
    margin: f32,
    /// Seconds to blend in (and out, when released).
    seconds: f32,
    /// How far it has taken over, 0 to 1.
    weight: f32,
    /// Released: blending back out.
    leaving: bool,
}

/// The zoom the view shows for `zoom` with whole zooms on: a whole number
/// from 1 up, a whole share (1/2, 1/3) below; rounded down, so what is
/// framed still fits.
pub fn whole_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom <= 0.0 {
        return 1.0;
    }
    if zoom >= 1.0 {
        // A hair of slack: 2.9999 from a tween is 3.
        (zoom + 1e-3).floor()
    } else {
        1.0 / (1.0 / zoom - 1e-3).ceil()
    }
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            name: "Camera2D".into(),
            transform: Transform2D::IDENTITY,
            current: true,
            zoom: 1.0,
            offset: Vec2::ZERO,
            nudge: Vec2::ZERO,
            pixel_snap: false,
            smooth_scroll: true,
            follow: String::new(),
            smoothing: 0.0,
            limits: false,
            limit_min: Vec2::ZERO,
            limit_max: Vec2::new(1024.0, 1024.0),
            whole_zoom: false,
            center: None,
            shake: ScreenShake::new(),
            zooming: None,
            framing: None,
            framed: None,
        }
    }
}

impl Camera2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Builder: follow the node at `path` (from the camera).
    pub fn following(mut self, path: &str) -> Self {
        self.follow = path.into();
        self
    }

    /// Builder: keep the view inside `min`..`max`.
    pub fn limited(mut self, min: Vec2, max: Vec2) -> Self {
        self.limits = true;
        self.limit_min = min;
        self.limit_max = max;
        self
    }

    /// Shake the view up to `intensity` world units, fading over
    /// `duration` seconds, unless a stronger shake is running.
    pub fn shake(&mut self, intensity: f32, duration: f32) {
        self.shake.trigger(intensity, duration);
    }

    pub fn is_shaking(&self) -> bool {
        self.shake.is_active()
    }

    /// Glide `zoom` to `factor` over `seconds`, along `ease` (v0.5 W1).
    /// 0 seconds: at once. A zoom on its way is replaced, from where it
    /// is. With `whole_zoom` the view steps through whole zooms on the
    /// way, so pixels stay sharp.
    pub fn zoom_to(&mut self, factor: f32, seconds: f32, ease: Ease) {
        let factor = factor.max(1.0 / 64.0);
        if seconds <= 0.0 {
            self.zoom = factor;
            self.zooming = None;
            return;
        }
        self.zooming = Some(ZoomMove {
            from: self.zoom,
            to: factor,
            elapsed: 0.0,
            seconds,
            ease,
        });
    }

    /// Whether a [`Self::zoom_to`] is on its way.
    pub fn is_zooming(&self) -> bool {
        self.zooming.is_some()
    }

    /// Keep every target in view (v0.5 W1): the view moves to their
    /// middle and zooms out as far as needed for all of them to fit, with
    /// `margin` canvas pixels of room, but never in further than `zoom`.
    /// It blends there over `seconds`, and keeps following moving nodes
    /// (a falling tree's top and its stump) until [`Self::release`].
    pub fn frame(&mut self, targets: Vec<FrameTarget>, margin: f32, seconds: f32) {
        let weight = match &self.framing {
            Some(f) => f.weight,
            None => 0.0,
        };
        self.framing = Some(Framing {
            targets,
            margin: margin.max(0.0),
            seconds: seconds.max(0.0),
            weight: if seconds <= 0.0 { 1.0 } else { weight },
            leaving: false,
        });
    }

    /// Stop framing: blend back to the camera's own view over `seconds`.
    pub fn release(&mut self, seconds: f32) {
        if let Some(f) = &mut self.framing {
            f.leaving = true;
            f.seconds = seconds.max(0.0);
            if seconds <= 0.0 {
                self.framing = None;
                self.framed = None;
            }
        }
    }

    /// Whether a framing holds the view (or is blending out).
    pub fn is_framing(&self) -> bool {
        self.framing.is_some()
    }

    /// The zoom the view shows: the camera's, or the framing's, made whole
    /// with `whole_zoom`: what the tree's world view gets from this
    /// camera this frame. Luau: `camera:shown_zoom()`.
    pub fn shown_zoom(&self) -> f32 {
        let zoom = match self.framed {
            Some((_, z, w)) => self.zoom + (z - self.zoom) * w,
            None => self.zoom,
        };
        if self.whole_zoom {
            whole_zoom(zoom)
        } else {
            zoom
        }
    }

    /// The world point in the middle of the view on a `canvas`-sized
    /// canvas: following, smoothing, `offset`, framing, the limits and
    /// `nudge` included, a shake left out. `None` before the camera has
    /// run. Luau: `camera:shown_center()`.
    pub fn shown_center(&self, canvas: Vec2) -> Option<Vec2> {
        self.view().map(|v| v.clamped_center(canvas) + v.shake)
    }

    fn tick_zoom(&mut self, dt: f32) {
        if let Some(m) = &mut self.zooming {
            m.elapsed += dt.max(0.0);
            let t = m.ease.apply(m.elapsed / m.seconds);
            self.zoom = m.from + (m.to - m.from) * t;
            if m.elapsed >= m.seconds {
                self.zoom = m.to;
                self.zooming = None;
            }
        }
    }

    fn tick_framing(&mut self, dt: f32, ctx: &mut NodeContext) {
        let Some(f) = &mut self.framing else {
            self.framed = None;
            return;
        };
        let step = if f.seconds <= 0.0 {
            1.0
        } else {
            dt.max(0.0) / f.seconds
        };
        f.weight = if f.leaving {
            (f.weight - step).max(0.0)
        } else {
            (f.weight + step).min(1.0)
        };
        if f.leaving && f.weight <= 0.0 {
            self.framing = None;
            self.framed = None;
            return;
        }
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for t in &f.targets {
            let p = match *t {
                FrameTarget::Point(p) => Some(p),
                FrameTarget::Node(id) => ctx
                    .tree()
                    .contains(id)
                    .then(|| ctx.tree().global_position(id)),
            };
            if let Some(p) = p {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if !lo.is_finite() {
            // Nothing left to frame: hold the last view.
            return;
        }
        let v = ctx.viewport();
        let room = (Vec2::new(v.w, v.h) - Vec2::splat(f.margin * 2.0)).max(Vec2::ONE);
        let span = (hi - lo).max(Vec2::splat(1e-3));
        let fit = (room.x / span.x).min(room.y / span.y);
        let zoom = fit.min(self.zoom).max(1.0 / 64.0);
        // Smoothstep, so it starts and lands softly.
        let w = f.weight * f.weight * (3.0 - 2.0 * f.weight);
        self.framed = Some(((lo + hi) / 2.0, zoom, w));
    }

    /// The world point the camera looks at (before limits and shake),
    /// once it has run.
    pub fn center(&self) -> Option<Vec2> {
        self.center
    }

    /// The view this camera gives, before limits and shake are applied
    /// by the canvas size. Its `shake` holds the `nudge`; the shake's own
    /// offset is added when the camera publishes it.
    pub fn view(&self) -> Option<WorldView> {
        let own = self.center? + self.offset;
        let center = match self.framed {
            Some((c, _, w)) => own + (c - own) * w,
            None => own,
        };
        let limits = self.limits.then(|| {
            let (a, b) = (self.limit_min, self.limit_max);
            Rect::new(a.x, a.y, (b.x - a.x).max(0.0), (b.y - a.y).max(0.0))
        });
        Some(WorldView {
            center,
            zoom: self.shown_zoom(),
            limits,
            shake: self.nudge,
            snap: self.pixel_snap,
            smooth: self.smooth_scroll,
        })
    }

    /// The world point the camera aims at this frame.
    fn target(&self, ctx: &mut NodeContext) -> Vec2 {
        if !self.follow.is_empty()
            && let Some(id) = ctx.find(&self.follow)
        {
            return ctx.tree().global_position(id);
        }
        // The camera is checked out of the tree while it runs: its own
        // transform is added to its parent's by hand.
        let me = ctx.current_id();
        ctx.tree()
            .parent_transform(me)
            .transform_point2(self.transform.position)
    }

    fn publish(&mut self, ctx: &mut NodeContext) {
        if !self.current {
            return;
        }
        let shake = self.shake.offset();
        if let Some(mut view) = self.view() {
            view.shake += shake;
            ctx.tree().set_view(Some(view));
        }
    }
}

impl Node for Camera2D {
    fn wants_physics_process(&self) -> bool {
        false
    }
    /// Its glide goes on from the same place on screen, and it frames the
    /// same places (ADR-120).
    fn origin_shifted(&mut self, moved: Vec2) {
        if let Some(c) = &mut self.center {
            *c += moved;
        }
        if let Some((c, ..)) = &mut self.framed {
            *c += moved;
        }
        for t in self.framing.iter_mut().flat_map(|f| &mut f.targets) {
            if let FrameTarget::Point(p) = t {
                *p += moved;
            }
        }
    }
    fn ready(&mut self, ctx: &mut NodeContext) {
        self.center = Some(self.target(ctx));
        self.publish(ctx);
    }

    fn process(&mut self, dt: f32, ctx: &mut NodeContext) {
        let target = self.target(ctx);
        let center = match self.center {
            Some(c) if self.smoothing > 0.0 => {
                c + (target - c) * (1.0 - (-self.smoothing * dt).exp())
            }
            _ => target,
        };
        self.center = Some(center);
        self.shake.tick(dt);
        self.tick_zoom(dt);
        self.tick_framing(dt, ctx);
        self.publish(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_a_hair_wider_than_the_view_hold_it() {
        // Rounded, the last centre they allow is left of the first.
        let mut view = WorldView::centered_on(Vec2::ZERO);
        view.zoom = 1.5;
        view.limits = Some(Rect::new(-4095.8, 0.0, 853.333_4, 1000.0));
        let center = view.clamped_center(Vec2::new(1280.0, 720.0));
        assert!((center.x - -3669.133).abs() < 0.001, "{center}");
        assert_eq!(center.y, 240.0);
    }
}
