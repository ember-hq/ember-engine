//! A `Matter2D` that scrolls (ADR-153, round M2): where its box is, how it
//! follows a node or the view, and how a script is asked for new ground. The
//! moving itself, what sleeps and what is saved are `ember-matter`'s.

use crate::{Matter2D, NodeContext, NodeId, NodeTree};
use ember_core::Variant;
use ember_core::math::Rect;
use ember_matter::{BLOCK, Edits, World};
use glam::{Affine2, UVec2, Vec2};
use std::collections::BTreeMap;
use std::ops::Range;

/// Emitted (at the end of the pass) for a part of a scrolling `Matter2D`
/// never seen before: fill it now with `put` and `pour`, as it was when the
/// world began. What is put outside the part while its handlers run is
/// dropped. Scripts hear it as `matter_needed(at, size, seed)`.
#[derive(Debug, Clone, PartialEq)]
pub struct MatterNeeded {
    pub node: NodeId,
    /// Its top left corner and its size, in world space.
    pub at: Vec2,
    pub size: Vec2,
    pub seed: u32,
}

/// The sides of a box that scrolls: whole blocks, a sleeping one on the left,
/// right and below.
pub(crate) fn sides(sides: UVec2) -> UVec2 {
    let block = BLOCK as u32;
    UVec2::new(
        sides.x.div_ceil(block).max(3) * block,
        sides.y.div_ceil(block).max(2) * block,
    )
}

/// From world space to the pixels of the box of the `Matter2D` `id`.
pub(crate) fn to_cells(tree: &NodeTree, id: NodeId) -> Affine2 {
    let corner = tree
        .get_as::<Matter2D>(id)
        .map_or(Vec2::ZERO, |m| m.corner());
    to_cells_of(tree, id, corner)
}

/// The same where the box of pixels begins at `corner` of the node `id`.
pub(crate) fn to_cells_of(tree: &NodeTree, id: NodeId, corner: Vec2) -> Affine2 {
    Affine2::from_translation(-corner) * tree.global_transform(id).inverse()
}

/// The boxes of ground of a world, each with a number that is the same
/// wherever the window is.
pub(crate) struct Grid {
    /// How many boxes wide and high.
    pub sides: [usize; 2],
    /// The first one's place in the world.
    first: [i64; 2],
    window: bool,
}

/// How many boxes outside its window ground is kept for a body, at most.
const FAR: f32 = 1.0e6;

impl Grid {
    pub fn of(world: &World, side: usize) -> Grid {
        Grid {
            sides: [world.w.div_ceil(side), world.h.div_ceil(side)],
            first: world.corner().map(|c| c as i64 / side as i64),
            window: world.is_window(),
        }
    }

    /// The boxes from `a` to `b`, of the `n` there are. Ground left behind by
    /// a window counts: a body may lie on it.
    pub fn within(&self, a: f32, b: f32, n: usize) -> Range<i64> {
        let (least, most) = if self.window {
            (-FAR, FAR)
        } else {
            (0.0, n as f32)
        };
        let from = a.floor().clamp(least, most);
        from as i64..(b.floor() + 1.0).clamp(least, most.min(from + 256.0)) as i64
    }

    pub fn key(&self, x: i64, y: i64) -> i64 {
        ((y + self.first[1]) << 32) + x + self.first[0] + (1 << 31)
    }

    /// The first pixel of the box `key`, if it is in the window.
    pub fn pixel(&self, key: i64, side: usize) -> Option<(usize, usize)> {
        let x = (key & 0xffff_ffff) - (1 << 31) - self.first[0];
        let y = (key >> 32) - self.first[1];
        let inside = |v: i64, n: usize| usize::try_from(v).ok().filter(|v| *v < n);
        Some((
            inside(x, self.sides[0])? * side,
            inside(y, self.sides[1])? * side,
        ))
    }
}

impl Matter2D {
    /// Where the box's first pixel is, in this node's space.
    pub fn corner(&self) -> Vec2 {
        let [x, y] = self.world.as_ref().map_or([0; 2], World::corner);
        Vec2::new(x as f32, y as f32)
    }

    /// From the pixels of the box to world space, given the node's own way
    /// there.
    pub fn cells_to_world(&mut self, global: Affine2) -> Affine2 {
        self.world();
        global * Affine2::from_translation(self.corner())
    }

    /// Moves the box after what it follows, and asks for what it comes to.
    pub(crate) fn scroll(&mut self, ctx: &mut NodeContext) {
        if !self.scrolls {
            return;
        }
        let me = ctx.current_id();
        let middle = if self.follow.trim().is_empty() {
            let v = ctx.viewport();
            ctx.to_world(Vec2::new(v.x + v.w / 2.0, v.y + v.h / 2.0))
        } else {
            let Some(id) = ctx.tree().find(me, self.follow.trim()) else {
                self.ask(ctx);
                return;
            };
            ctx.tree().global_transform(id).translation
        };
        let inside = self.place(ctx).inverse();
        let world = self.world();
        let [x, y] = world.corner();
        let at = inside.transform_point2(middle) - Vec2::new(x as f32, y as f32);
        let (dx, dy) = world.off_centre(at.x, at.y);
        world.move_by(dx, dy);
        self.ask(ctx);
    }

    /// This node's place, while its own callback runs.
    fn place(&self, ctx: &mut NodeContext) -> Affine2 {
        let me = ctx.current_id();
        let own = crate::NodeName::transform(self).map_or(Affine2::IDENTITY, |t| t.to_affine());
        ctx.tree().parent_transform(me) * own
    }

    /// Asks for the parts of the box never seen before.
    pub(crate) fn ask(&mut self, ctx: &mut NodeContext) {
        if !self.scrolls {
            return;
        }
        let me = ctx.current_id();
        let seed = self.seed;
        let parts = self.world().wanted();
        if parts.is_empty() {
            return;
        }
        for part in parts {
            // All at once at the end of the pass, from where the node is then:
            // a script may place it in its own `ready`.
            ctx.tree().queue_emit(Box::new(move |ctx| {
                let place = ctx.tree().global_transform(me);
                let Some(m) = ctx.tree().get_as_mut::<Matter2D>(me) else {
                    return;
                };
                m.world().begin_fill(part);
                let [x, y, w, h] = part.map(|v| v as f32);
                ctx.emit(MatterNeeded {
                    node: me,
                    at: place.transform_point2(Vec2::new(x, y)),
                    size: place.transform_vector2(Vec2::new(w, h)),
                    seed,
                });
                if let Some(m) = ctx.tree().get_as_mut::<Matter2D>(me) {
                    m.world().end_fill(part);
                }
            }));
        }
    }

    /// Where each part of the picture goes, and which it is. A block keeps
    /// its place in the picture when the box moves, so what is on its left in
    /// the world may be on its right there.
    pub(crate) fn picture_parts(&self) -> Vec<(Rect, Rect)> {
        let all = self.local_rect();
        let [x, y] = self.world.as_ref().map_or([0; 2], World::seam);
        let split = |seam: usize, long: f32| {
            let seam = seam as f32;
            // Where it starts in the box and in the picture, and how long.
            [(0.0, seam, long - seam), (long - seam, 0.0, seam)]
        };
        let mut out = Vec::new();
        for (dy, sy, h) in split(y, all.h) {
            for (dx, sx, w) in split(x, all.w) {
                if w > 0.0 && h > 0.0 {
                    out.push((
                        Rect::new(all.x + dx, all.y + dy, w, h),
                        Rect::new(sx, sy, w, h),
                    ));
                }
            }
        }
        out
    }

    /// A part of the picture for the shader that looks up into the rows above
    /// a pixel: a shader sees what it draws only, so it is given all rows,
    /// and which of them to show (`matter.eshader`). The parts still lie end
    /// to end; what sticks out of the box is not shown.
    pub(crate) fn whole_rows(&self, dst: Rect, src: Rect) -> (Rect, Rect, f32) {
        let all = self.local_rect().h;
        let rows = if src.y + src.h == all {
            2.0 + src.y / all
        } else {
            -src.h / all
        };
        (
            Rect::new(dst.x, dst.y - src.y, dst.w, all),
            Rect::new(src.x, 0.0, src.w, all),
            rows,
        )
    }

    /// The `edits` property, read: `{ clock = "…", ["x,y"] = "…" }`, one text
    /// for each block that differs.
    pub(crate) fn saved_edits(&self) -> Variant {
        let made;
        let edits = match &self.world {
            Some(world) => {
                made = world.edits();
                &made
            }
            None => &self.edits,
        };
        let text = |t: &String| Variant::String(t.clone());
        let mut map: BTreeMap<String, Variant> = edits
            .blocks
            .iter()
            .map(|(place, block)| (place.clone(), text(block)))
            .collect();
        if !edits.clock.is_empty() {
            map.insert("clock".into(), text(&edits.clock));
        }
        Variant::Map(map)
    }

    /// The `edits` property, written: the world is made again from them.
    pub(crate) fn set_saved_edits(&mut self, value: &Variant) -> bool {
        let mut edits = Edits::default();
        match value {
            Variant::Map(map) => {
                for (key, value) in map {
                    let Variant::String(text) = value else {
                        return false;
                    };
                    if key == "clock" {
                        edits.clock = text.clone();
                    } else {
                        edits.blocks.insert(key.clone(), text.clone());
                    }
                }
            }
            // An empty table of a script.
            Variant::Array(list) if list.is_empty() => {}
            _ => return false,
        }
        if !edits.is_sound() {
            return false;
        }
        self.edits = edits;
        self.world = None;
        true
    }
}
