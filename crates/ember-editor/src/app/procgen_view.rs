//! The procedural nodes' inspector parts (v0.5 G2, ADR-121).
//!
//! ```text
//!  ▾ WORLD SEED                         (a WorldSeed)
//!    3F7K-Q2M                [Copy] [New seed]
//!    [ A code or any word        ] [Use]
//!
//!  ▾ NOISE                              (a NoiseLayer)
//!    ┌──────────────────────────────┐
//!    │  ▁▂▃▅▆▅▃▂▁▂▃▄▅▆▇▆▅▄▃▂          │   its line (Ground look) or field,
//!    └──────────────────────────────┘   with the scene's seed
//! ```
//!
//! The thumbnail and the code follow every edit in place (a slider
//! dragged repaints them each frame); the section is built once per
//! selection. "New seed" and "Use" are one undo step each.

use super::atlas::editor_control;
use super::inspector::{Action, Inspector};
use super::style::{self, CONTROL_H, ROW_H, space};
use super::{node_mut, set_label};
use crate::Document;
use ember_core::Color;
use ember_core::math::Rect;
use ember_core::procgen::{WorldSeed, splitmix64};
use ember_scene::{NodeContext, NodeId, NodeTree, NoiseLayer, NoiseThumb, WorldSeedNode};
use ember_servers::ColorVertex;
use ember_ui::prelude::*;
use glam::Vec2;

/// The thumbnail's columns and rows (a line uses the columns).
pub const THUMB_COLS: usize = 96;
pub const THUMB_ROWS: usize = 28;
/// The thumbnail's height in points.
const THUMB_H: f32 = 64.0;

/// What the inspector shows for a procedural node.
#[derive(Clone, Debug, PartialEq)]
pub enum ProcgenView {
    /// A `WorldSeed`: its number and shareable code.
    Seed { seed: u32, code: String },
    /// A `NoiseLayer`'s thumbnail, with the scene's seed.
    Noise(NoiseThumb),
}

impl ProcgenView {
    /// What it is, not its values: the inspector rebuilds the section
    /// only when this changes.
    pub fn shape(&self) -> u8 {
        match self {
            Self::Seed { .. } => 0,
            Self::Noise(_) => 1,
        }
    }
}

/// The procedural part of `id`'s inspector, if it has one.
pub fn procgen_view(doc: &Document, id: NodeId) -> Option<ProcgenView> {
    let tree = doc.tree();
    if let Some(w) = tree.get_as::<WorldSeedNode>(id) {
        let seed = w.world_seed();
        return Some(ProcgenView::Seed {
            seed: seed.0,
            code: seed.code(),
        });
    }
    let layer = tree.get_as::<NoiseLayer>(id)?;
    let seed = ember_scene::world_seed(tree);
    Some(ProcgenView::Noise(
        layer.thumbnail(seed, THUMB_COLS, THUMB_ROWS),
    ))
}

/// A seed none would guess after `seed`: the clock mixed with it.
pub fn next_seed(seed: u32) -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let next = splitmix64(nanos ^ (u64::from(seed) << 32)) as u32;
    if next == seed {
        next.wrapping_add(1)
    } else {
        next
    }
}

/// The seed typed into the field: a code, a number or any word.
pub fn seed_from_text(text: &str) -> Option<u32> {
    let text = text.trim();
    (!text.is_empty()).then(|| WorldSeed::from_text(text).0)
}

/// A small picture of a noise layer in the inspector.
pub struct NoiseThumbView {
    name: String,
    base: ControlBase,
    pub thumb: NoiseThumb,
}

impl NoiseThumbView {
    pub fn new(thumb: NoiseThumb) -> Self {
        Self {
            name: "NoiseThumb".into(),
            base: ControlBase::new(),
            thumb,
        }
    }
}

editor_control!(NoiseThumbView, "EditorNoiseThumb");

impl Control for NoiseThumbView {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, THUMB_H).max(self.min_size())
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let render = ui.render();
        render.draw_rect(r, p.field_border);
        let inner = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
        render.draw_rect(inner, p.field);
        let tris = thumb_triangles(&self.thumb, inner, p.text_secondary);
        if !tris.is_empty() {
            render.draw_triangles(&tris);
        }
    }
}

ember_ui::control_node!(NoiseThumbView);

/// The thumbnail's triangles in `area`: grey cells from dark to light
/// for a field; for a line, the ground under it in `ink` (high values
/// lower, as the scene draws them).
pub fn thumb_triangles(thumb: &NoiseThumb, area: Rect, ink: Color) -> Vec<ColorVertex> {
    let mut out = Vec::new();
    let mut quad = |x0: f32, y0: f32, x1: f32, y1: f32, c: Color| {
        let (a, b, cc, d) = (
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        );
        for v in [a, b, cc, a, cc, d] {
            out.push(ColorVertex::new(v, c));
        }
    };
    if thumb.cols == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return out;
    }
    if thumb.field {
        let (cw, ch) = (
            area.w / thumb.cols as f32,
            area.h / thumb.rows.max(1) as f32,
        );
        for (i, v) in thumb.values.iter().enumerate() {
            let (c, row) = ((i % thumb.cols) as f32, (i / thumb.cols) as f32);
            let g = 0.08 + 0.84 * v;
            let x = area.x + c * cw;
            let y = area.y + row * ch;
            quad(x, y, x + cw, y + ch, Color::new(g, g, g, 1.0));
        }
        return out;
    }
    let n = thumb.values.len();
    if n < 2 {
        return out;
    }
    let bottom = area.y + area.h;
    let x_at = |i: usize| area.x + area.w * i as f32 / (n - 1) as f32;
    let y_at = |v: f32| area.y + 4.0 + (area.h - 8.0) * v;
    let fill = Color::new(ink.r, ink.g, ink.b, 0.55);
    for (i, w) in thumb.values.windows(2).enumerate() {
        let (x0, x1) = (x_at(i), x_at(i + 1));
        let (a, b) = (Vec2::new(x0, y_at(w[0])), Vec2::new(x1, y_at(w[1])));
        let (c, d) = (Vec2::new(x1, bottom), Vec2::new(x0, bottom));
        for v in [a, b, c, a, c, d] {
            out.push(ColorVertex::new(v, fill));
        }
        // The line along the top, 1.5 points thick.
        let (a2, b2) = (a + Vec2::new(0.0, 1.5), b + Vec2::new(0.0, 1.5));
        for v in [a, b, b2, a, b2, a2] {
            out.push(ColorVertex::new(v, ink));
        }
    }
    out
}

impl Inspector {
    /// The World seed or Noise section of a procedural node.
    pub(super) fn spawn_procgen(&mut self, ctx: &mut NodeContext, view: &ProcgenView) {
        let p = style::palette();
        match view {
            ProcgenView::Seed { code, .. } => {
                let list = self.spawn_section(ctx, "World seed", false);
                let row = ctx.spawn_child(
                    list,
                    HBox::new()
                        .with_spacing(space::INLINE_GAP)
                        .with_min_size(Vec2::new(0.0, ROW_H)),
                );
                let label = ctx.spawn_child(
                    row,
                    Label::new(code.clone())
                        .with_color(p.text_strong)
                        .with_tooltip("The seed's code: type it back in to make the same world")
                        .with_min_size(Vec2::new(0.0, ROW_H))
                        .expanding(),
                );
                self.seed_label = Some(label);
                let copy = ctx.spawn_child(
                    row,
                    Button::new("Copy")
                        .with_tooltip("Copy the code, to share this world")
                        .with_min_size(Vec2::new(0.0, CONTROL_H)),
                );
                self.extra_actions.push((copy, Action::CopySeed));
                let new = ctx.spawn_child(
                    row,
                    Button::new("New seed")
                        .with_tooltip("A new random world (Ctrl+Z brings this one back)")
                        .with_min_size(Vec2::new(0.0, CONTROL_H)),
                );
                self.extra_actions.push((new, Action::NewSeed));
                let row = ctx.spawn_child(
                    list,
                    HBox::new()
                        .with_spacing(space::INLINE_GAP)
                        .with_min_size(Vec2::new(0.0, ROW_H)),
                );
                let field = ctx.spawn_child(
                    row,
                    TextInput::new()
                        .with_placeholder("A code or any word")
                        .with_min_size(Vec2::new(0.0, CONTROL_H))
                        .expanding(),
                );
                self.seed_field = Some(field);
                let b = ctx.spawn_child(
                    row,
                    Button::new("Use")
                        .with_tooltip("Make the world of this code or word")
                        .with_min_size(Vec2::new(0.0, CONTROL_H)),
                );
                self.extra_actions.push((b, Action::UseSeedText));
            }
            ProcgenView::Noise(thumb) => {
                let list = self.spawn_section(ctx, "Noise", false);
                let id = ctx.spawn_child(
                    list,
                    NoiseThumbView::new(thumb.clone())
                        .with_tooltip("The layer with the scene's seed, over its preview size")
                        .with_min_size(Vec2::new(0.0, THUMB_H)),
                );
                self.thumb = Some(id);
            }
        }
    }

    /// Show `view`'s new values in place.
    pub(super) fn refresh_procgen(&self, tree: &mut NodeTree, view: &ProcgenView) {
        match view {
            ProcgenView::Seed { code, .. } => {
                if let Some(label) = self.seed_label {
                    set_label(tree, label, code.clone());
                }
            }
            ProcgenView::Noise(thumb) => {
                if let Some(t) = self
                    .thumb
                    .and_then(|id| node_mut::<NoiseThumbView>(tree, id))
                {
                    t.thumb = thumb.clone();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_from_text_and_new_ones() {
        assert_eq!(seed_from_text("  "), None);
        let code = WorldSeed(123_456).code();
        assert_eq!(seed_from_text(&code), Some(123_456));
        assert_eq!(
            seed_from_text("forest"),
            Some(WorldSeed::from_text("forest").0)
        );
        assert_ne!(next_seed(7), 7);
    }

    #[test]
    fn a_line_thumbnail_draws_its_ground_and_a_field_its_cells() {
        let area = Rect::new(0.0, 0.0, 100.0, 40.0);
        let line = NoiseThumb {
            field: false,
            cols: 3,
            rows: 1,
            values: vec![0.0, 1.0, 0.5],
        };
        let v = thumb_triangles(&line, area, Color::WHITE);
        // Two segments: a fill and a line each.
        assert_eq!(v.len(), 2 * 12);
        assert_eq!(v[0].pos, Vec2::new(0.0, 4.0));
        assert_eq!(v[1].pos, Vec2::new(50.0, 36.0));
        let field = NoiseThumb {
            field: true,
            cols: 2,
            rows: 2,
            values: vec![0.0, 1.0, 0.5, 0.25],
        };
        let v = thumb_triangles(&field, area, Color::WHITE);
        assert_eq!(v.len(), 4 * 6);
        assert!(v[0].color.r < v[6].color.r);
    }
}
