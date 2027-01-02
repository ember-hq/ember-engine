//! What a script draws (ADR-166): its `draw(self)` runs once a frame,
//! after everything has moved, and leaves a list of these for its node.
//! The tree draws the list in the node's own space, over what the node
//! draws itself and under its children, until the next one.

use crate::{DrawContext, Node, TextAlign};
use ember_core::Color;
use ember_core::math::Rect;
use ember_servers::{ColorVertex, FontId, TextureId};
use glam::{Affine2, Vec2};

/// One thing a script drew.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DrawCommand {
    /// Every command after it goes through this, until the next.
    Place(Affine2),
    /// Three corners each.
    Triangles(Vec<ColorVertex>),
    Circle {
        center: Vec2,
        radius: f32,
        color: Color,
        /// How wide its outline is; `None`: filled.
        outline: Option<f32>,
    },
    /// Angles in radians.
    Arc {
        center: Vec2,
        radius: f32,
        start: f32,
        sweep: f32,
        width: f32,
        color: Color,
    },
    /// One line of text, its top at `pos`.
    Text {
        text: String,
        pos: Vec2,
        size: f32,
        align: TextAlign,
        font: Option<FontId>,
        color: Color,
    },
    /// `region` is in texture pixels; a negative size of it mirrors.
    Picture {
        texture: TextureId,
        rect: Rect,
        region: Option<Rect>,
        color: Color,
    },
}

/// Draw `commands` for `node`, in whose space the renderer is.
pub(crate) fn draw(commands: &[DrawCommand], node: &dyn Node, ctx: &mut DrawContext) {
    // A control draws in the window's space: from its own top left here.
    let corner = match node.is_ui() {
        true => node
            .local_bounds()
            .map_or(Vec2::ZERO, |r| Vec2::new(r.x, r.y)),
        false => Vec2::ZERO,
    };
    let sharp = ctx.sharp_pixels();
    let r = ctx.render();
    let moved = corner != Vec2::ZERO;
    if moved {
        r.push_transform(Affine2::from_translation(corner));
    }
    let mut placed = false;
    for command in commands {
        match command {
            DrawCommand::Place(place) => {
                if placed {
                    r.pop_transform();
                }
                placed = *place != Affine2::IDENTITY;
                if placed {
                    r.push_transform(*place);
                }
            }
            DrawCommand::Triangles(corners) => r.draw_triangles(corners),
            DrawCommand::Circle {
                center,
                radius,
                color,
                outline,
            } => match outline {
                Some(width) => r.draw_circle_outline(*center, *radius, *width, *color),
                None => r.draw_circle(*center, *radius, *color),
            },
            DrawCommand::Arc {
                center,
                radius,
                start,
                sweep,
                width,
                color,
            } => r.draw_arc(*center, *radius, *start, *sweep, *width, 48, *color),
            DrawCommand::Text {
                text,
                pos,
                size,
                align,
                font,
                color,
            } => {
                let line = r.measure_line(*font, text, *size);
                let left = match align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center => line.width / 2.0,
                    TextAlign::Right => line.width,
                };
                let mut at = *pos + Vec2::new(-left, line.offset_y);
                if sharp {
                    at = at.round();
                }
                ember_servers::bitmap_font::draw_text(r, *font, text, at, *size, *color);
            }
            DrawCommand::Picture {
                texture,
                rect,
                region,
                color,
            } => r.draw_sprite(*texture, *rect, *region, *color),
        }
    }
    if placed {
        r.pop_transform();
    }
    if moved {
        r.pop_transform();
    }
}
