//! Lights and shadows (stage 3 of ADR-134, ADR-141).
//!
//! The light map is a picture of its own, as large as the surface in
//! units and with fewer pixels (light is soft). It is drawn in one
//! pass: cleared to the ambient colour with alpha 1, then each light
//! added. A light that casts shadows uses the map's alpha (ADR-101):
//! its shadows write 0 there, their soft edges multiply it (ADR-105),
//! the light is added by that alpha, and the alpha is put back to 1 for
//! the next light. The map is then multiplied over what was drawn.
//!
//! The triangles are the engine's (`ember_servers::mesh::lights`), the
//! same the OpenGL backend draws; the blends are its own, one for one.

use ember_servers::mesh::lights::{self, GLOW};
use ember_servers::{Light, Outlines};

use super::*;

/// Corners of shadows sent in one piece: whole triangles, within what
/// a 16-bit index reaches.
const AT_ONCE: usize = 3 * 4096;

impl WgpuRenderer {
    /// Draw the light map of `lights` over `ambient`, then lay it over
    /// the surface: multiplied (the darkness), or as what keeps the
    /// lights off what is there (`unlit`, ADR-129).
    pub(super) fn lights_over(
        &mut self,
        ambient: Color,
        lights: &[Light],
        shadows: &[Outlines],
        unlit: bool,
    ) {
        self.begin_draw();
        // What waits is under the light, and may still read the map as
        // the lights before these left it: sent first.
        self.flush_between();
        let (w, h) = self.surface();
        let per = lights::map_pixels(self.inside.is_some(), self.scale, false);
        let pixels = (lights::map_side(w, per), lights::map_side(h, per));
        let filter = TextureFilter::Linear;
        sized(
            &self.gpu,
            &mut self.light_map,
            pixels.0,
            pixels.1,
            filter,
            FORMAT,
        );
        let Some(view) = self.light_map.as_ref().map(|m| m.view.clone()) else {
            return;
        };
        if self.glow.is_none() {
            let side = GLOW as u32;
            let glow = picture(&self.gpu, side, side, &lights::glow_pixels(), filter);
            self.glow = Some(glow);
        }
        // Lights are placed by the camera alone, not by a node's
        // transform, and no clip cuts the map.
        let camera = self.camera;
        let place = |p: Vec2| camera.world_to_screen(p);
        let surface = Rect::new(0.0, 0.0, w, h);
        for (i, light) in lights.iter().enumerate() {
            if !surface.intersects(&camera.rect_to_screen(light.bounds())) {
                continue;
            }
            // What stops it: convex pieces, and soft edges outside the
            // hard ones.
            let casters = shadows.get(i).filter(|c| light.shadows && !c.is_empty());
            let pieces = casters.map_or_else(Vec::new, |c| {
                lights::shadow_pieces(&c.shadows(light.center, light.radius), place)
            });
            let shaded = !pieces.is_empty();
            let soft = match casters {
                Some(c) if shaded && light.blur > 0.0 => lights::penumbra_points(
                    &c.penumbrae(light.center, light.radius, light.blur),
                    place,
                ),
                _ => Vec::new(),
            };
            if shaded {
                self.map_pieces(&pieces, 0);
                self.map_soft(&soft, Look::Penumbra);
            }
            let look = if shaded {
                Look::Through
            } else {
                Look::Blend(BlendMode::Add)
            };
            let (center, radius) = (place(light.center), camera.length(light.radius));
            let (points, indices) = lights::light_mesh(light, center, radius);
            let mut corners = std::mem::take(&mut self.corners);
            // A colour holds up to 1: a stronger light is drawn again.
            for energy in lights::passes(light.energy) {
                let c = light.color;
                corners.clear();
                corners.extend(points.iter().map(|(p, uv, strength)| Vertex {
                    position: [p.x, p.y],
                    uv: [uv.x, uv.y],
                    color: bytes(Color::new(c.r, c.g, c.b, energy * strength)),
                }));
                self.emit_clipped(Source::Glow, look, None, &corners, &indices);
            }
            self.corners = corners;
            if shaded {
                // The light again where the shadows were, for the next.
                self.map_pieces(&pieces, 255);
                self.map_soft(&soft, Look::ShadowMask);
            }
        }
        // Alpha 1 everywhere: no shadow yet.
        let clear = wgpu::LoadOp::Clear(wgpu::Color {
            r: f64::from(ambient.r),
            g: f64::from(ambient.g),
            b: f64::from(ambient.b),
            a: 1.0,
        });
        self.pass(&view, FORMAT, pixels, (w, h), clear);

        if !unlit {
            return self.emit_same_place(
                Source::LightMap,
                Look::Blend(BlendMode::Multiply),
                surface,
            );
        }
        // `ambient` over the light, at most 1: multiplied in before the
        // light map is, it leaves the ambient colour.
        let Some(shader) = self.shaders.unlit() else {
            return;
        };
        let values = [[ambient.r, ambient.g, ambient.b, 1.0]];
        let material = Material {
            shader,
            values: &values,
            time: 0.0,
        };
        let frame = Frame {
            bounds: [0.0, 0.0, 1.0, 1.0],
            texel: [1.0 / w, 1.0 / h, w, h],
            premultiplied: false,
        };
        let lay = Lay::Blend(BlendMode::Multiply);
        let source = Source::LightMap;
        if let Some(number) = self.material(&material, ShaderTarget::Picture, lay, &frame, source) {
            self.emit_same_place(source, Look::Material(number), surface);
        }
    }

    /// Shadow pieces into the map's alpha, which they set to `alpha`.
    fn map_pieces(&mut self, pieces: &[(Vec<Vec2>, Vec<u16>)], alpha: u8) {
        let mut corners = std::mem::take(&mut self.corners);
        for (points, indices) in pieces {
            corners.clear();
            corners.extend(points.iter().map(|p| Vertex {
                position: [p.x, p.y],
                uv: [0.0, 0.0],
                color: [0, 0, 0, alpha],
            }));
            self.emit_clipped(Source::White, Look::ShadowMask, None, &corners, indices);
        }
        self.corners = corners;
    }

    /// Soft edges into the map's alpha: with [`Look::Penumbra`] they
    /// soften the shadow, with [`Look::ShadowMask`] they put the light
    /// back (alpha 1, the corners' colour).
    fn map_soft(&mut self, soft: &[(Vec2, Vec2)], look: Look) {
        let mut corners = std::mem::take(&mut self.corners);
        for chunk in soft.chunks(AT_ONCE) {
            corners.clear();
            corners.extend(chunk.iter().map(|(p, uv)| Vertex {
                position: [p.x, p.y],
                uv: [uv.x, uv.y],
                color: [255; 4],
            }));
            let indices: Vec<u16> = (0..chunk.len() as u16).collect();
            self.emit_clipped(Source::White, look, None, &corners, &indices);
        }
        self.corners = corners;
    }
}
