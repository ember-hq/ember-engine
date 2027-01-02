//! Where one can walk, over the scene and over the running game (ADR-165):
//! the free places of a selected `NavMap2D` with its corners to drag, and
//! with **Shapes** every map, agent and way of the game.

use super::{EditorApp, gizmo, preview, style};
use crate::Document;
use ember_core::math::Rect;
use ember_core::{Aabb, Color};
use ember_scene::{DrawContext, NavAgent2D, NavMap2D, NavMode, NodeId, NodeTree};
use ember_servers::{Camera2d, RenderingServer};
use glam::Vec2;
use std::time::Instant;

/// Cells smaller than this on screen, in pixels, are drawn together.
const LEAST: f32 = 4.0;
/// Frames between two readings for each millisecond one takes: a slow map
/// follows a drag a little later, and the drag stays smooth.
const REST: f32 = 0.5;

/// The selected maps as the edited scene has them.
#[derive(Default)]
pub(super) struct NavView {
    /// The document's revision and the maps they were read at.
    read: Option<(u64, Vec<NodeId>)>,
    maps: Vec<NavMap2D>,
    rest: u32,
}

impl NavView {
    /// Reads the `selection`'s maps again, if the scene changed.
    pub(super) fn follow(&mut self, doc: &Document, selection: &[NodeId]) {
        let is_map = |id: &NodeId| doc.tree().get_as::<NavMap2D>(*id).is_some();
        let ids: Vec<NodeId> = selection.iter().copied().filter(is_map).collect();
        if ids.is_empty() {
            *self = Self::default();
            return;
        }
        let same = self.read.as_ref().is_some_and(|(_, maps)| *maps == ids);
        if same && self.rest > 0 {
            self.rest -= 1;
            return;
        }
        let now = (doc.revision(), ids);
        if self.read.as_ref() == Some(&now) {
            return;
        }
        let start = Instant::now();
        self.maps = (now.1.iter())
            .filter_map(|id| doc.tree().nav_map(*id))
            .collect();
        self.rest = (start.elapsed().as_secs_f32() * 1000.0 * REST) as u32;
        self.read = Some(now);
    }

    /// Still to read the scene as it is now.
    pub(super) fn waits(&self) -> bool {
        self.rest > 0
    }
}

/// The corners of the `NavMap2D` `id` in the scene: of its rectangle (`true`),
/// or of its outline.
pub(super) fn corners(doc: &Document, id: NodeId) -> Option<(Vec<Vec2>, bool)> {
    let map = doc.tree().get_as::<NavMap2D>(id)?;
    let at = doc.tree().global_position(id);
    if map.mode == NavMode::Mesh && map.outline.len() >= 3 {
        return Some((map.outline.iter().map(|p| at + *p).collect(), false));
    }
    let s = map.size;
    let corners = [Vec2::ZERO, Vec2::new(s.x, 0.0), s, Vec2::new(0.0, s.y)];
    Some((corners.iter().map(|p| at + *p).collect(), true))
}

/// The rectangle with the corner `i` at `to`, the one across from it where
/// it is: its place and its size, in whole pixels.
pub(super) fn resized(corners: &[Vec2], i: usize, to: Vec2) -> Option<(Vec2, Vec2)> {
    let across = *corners.get((i + 2) % 4)?;
    let left = i == 0 || i == 3;
    let up = i < 2;
    let long = |far: f32, back: bool| (if back { -far } else { far }).round().max(1.0);
    let size = Vec2::new(long(to.x - across.x, left), long(to.y - across.y, up));
    let place = Vec2::new(
        if left { across.x - size.x } else { across.x },
        if up { across.y - size.y } else { across.y },
    );
    Some((place, size))
}

/// The free places of `map` that `camera` shows in `area`, in the camera's
/// world.
fn draw_places(r: &mut dyn RenderingServer, map: &NavMap2D, seen: Rect, unit: f32, c: Color) {
    for q in map.free_places(seen, LEAST * unit) {
        let (low, high) = (q[0], q[2]);
        if map.mode == NavMode::Grid {
            r.draw_rect(Rect::from_min_size(low, high - low), c);
            // Its cells, where they are large enough to see.
            let cell = map.cell_size;
            if cell >= 2.0 * LEAST * unit {
                let between = |from: f32, to: f32| {
                    (1..((to - from) / cell).round() as usize).map(move |i| from + i as f32 * cell)
                };
                for x in between(low.x, high.x) {
                    r.draw_line(Vec2::new(x, low.y), Vec2::new(x, high.y), unit, c);
                }
                for y in between(low.y, high.y) {
                    r.draw_line(Vec2::new(low.x, y), Vec2::new(high.x, y), unit, c);
                }
            }
            continue;
        }
        r.draw_triangle(q[0], q[1], q[2], c);
        r.draw_triangle(q[0], q[2], q[3], c);
        for i in 0..4 {
            r.draw_line(q[i], q[(i + 1) % 4], unit, c);
        }
    }
}

/// What `camera` shows of its world in `area` of the window.
fn seen(camera: Camera2d, area: Rect) -> Rect {
    let a = camera.screen_to_world(Vec2::new(area.x, area.y));
    let b = camera.screen_to_world(Vec2::new(area.x + area.w, area.y + area.h));
    Rect::from_min_size(a.min(b), (b - a).abs())
}

/// How strongly the free places are tinted.
fn tint() -> Color {
    style::palette().accent_alpha(0.16)
}

/// Every map, agent and way of the running game: `r` is in its world,
/// `picture` is what it shows of it, `unit` a screen pixel.
pub(super) fn draw_game(r: &mut dyn RenderingServer, tree: &NodeTree, picture: Rect, unit: f32) {
    let p = style::palette();
    let view = Aabb {
        min: Vec2::new(picture.x, picture.y),
        max: Vec2::new(picture.x + picture.w, picture.y + picture.h),
    };
    for (_, node) in tree.iter() {
        if let Some(map) = node.as_any().downcast_ref::<NavMap2D>() {
            draw_places(r, map, picture, unit, tint());
        }
    }
    for (id, node) in tree.iter() {
        let Some(agent) = node.as_any().downcast_ref::<NavAgent2D>() else {
            continue;
        };
        let at = tree.global_position(id);
        let colour = if agent.is_blocked() {
            p.error
        } else {
            p.gizmo_point
        };
        let mut from = at;
        for &to in agent.way() {
            let line = Aabb {
                min: from.min(to),
                max: from.max(to),
            };
            if line.overlaps(&view) {
                r.draw_line(from, to, 1.5 * unit, colour);
            }
            from = to;
        }
        if agent.is_walking() && from != at {
            r.draw_circle(from, 3.0 * unit, colour);
        }
        r.draw_circle_outline(at, agent.radius.max(3.0 * unit), 1.5 * unit, colour);
    }
}

impl EditorApp {
    /// The free places of the selected maps, under the gizmo.
    pub(super) fn draw_selected_maps(&self, ctx: &mut DrawContext) {
        if self.nav.maps.is_empty() {
            return;
        }
        let area = self.layout.preview();
        let camera = preview::preview_camera(self.viewport, &self.layout);
        let r = ctx.render();
        let before = r.camera();
        r.push_clip_rect(area);
        r.set_camera(camera);
        let unit = preview::screen_unit(camera, glam::Affine2::IDENTITY);
        for map in &self.nav.maps {
            draw_places(r, map, seen(camera, area), unit, tint());
        }
        r.set_camera(before);
        r.pop_clip_rect();
    }
}

/// The mouse's shape over the corner `i` of a rectangle.
pub(super) fn corner_cursor(i: usize) -> ember_core::CursorIcon {
    gizmo::resize_cursor(if i.is_multiple_of(2) {
        Vec2::ONE
    } else {
        Vec2::new(1.0, -1.0)
    })
}
