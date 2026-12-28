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
//!
//! Relief (ADR-111): a sprite's normal map is noted when it is drawn
//! and written into the relief picture when the lights are, a pixel per
//! pixel of the surface. The lights then read it, and the light map
//! has every pixel too. A sprite or a shape with no normal map drawn
//! over one that has is noted as a flat spot, so it is lit flat.

use ember_servers::mesh::lights::{self, GLOW};
use ember_servers::{Light, Outlines};

use super::*;

/// Corners of shadows sent in one piece: whole triangles, within what
/// a 16-bit index reaches.
const AT_ONCE: usize = 3 * 4096;

/// A surface's size in pixels and whether it is a sharp picture: what
/// the relief picture was drawn for.
type SurfaceKey = (u32, u32, bool);

/// What waits to be written into the relief picture, placed as the
/// colour draw was.
enum Noted {
    /// A normal map, its alpha cut by `mask`'s: the colour picture
    /// drawn just before at the same place.
    Map {
        normal: u64,
        mask: Option<u64>,
        corners: [Vertex; 4],
        basis: [f32; 4],
        flip: [f32; 2],
    },
    /// A sprite with no normal map: flat where it shows.
    Sprite {
        texture: u64,
        /// Where it was asked, to know the normal map that follows it.
        rect: Rect,
        corners: [Vertex; 4],
    },
    /// A shape: flat triangles, these of the relief's corners and
    /// indices.
    Shape {
        corners: std::ops::Range<usize>,
        indices: std::ops::Range<usize>,
    },
}

/// The relief picture: each pixel holds the normal of what was drawn
/// there (its colour) and whether anything was (its alpha).
#[derive(Default)]
pub(super) struct Relief {
    pub(super) target: Option<Canvas>,
    noted: Vec<Noted>,
    /// The flat shapes' corners (white, with their alpha) and indices.
    corners: Vec<Vertex>,
    indices: Vec<u16>,
    /// What `noted` was noted for.
    key: Option<SurfaceKey>,
    /// What the picture was cleared and drawn for this frame.
    filled: Option<SurfaceKey>,
    /// The sprite drawn just before, where it was not noted as a flat
    /// spot (nothing under it to cover): its surface, picture and
    /// place. The normal map that may follow is still cut by it.
    pub(super) before: Option<(SurfaceKey, u64, Rect)>,
}

impl Relief {
    pub(super) fn new_frame(&mut self) {
        self.forget();
        self.key = None;
        self.filled = None;
        self.before = None;
    }

    fn forget(&mut self) {
        self.noted.clear();
        self.corners.clear();
        self.indices.clear();
    }

    /// Start noting for the surface of `key`, if it is another.
    fn follow(&mut self, key: SurfaceKey) {
        if self.key != Some(key) {
            self.forget();
            self.key = Some(key);
        }
    }
}

/// What the engine's own shaders are told of the picture they read:
/// all of it, and nothing they use of its pixels.
const WHOLE: Frame = Frame {
    bounds: [0.0, 0.0, 1.0, 1.0],
    texel: [0.0; 4],
    premultiplied: false,
};

impl WgpuRenderer {
    /// The surface's size as the relief picture keys it.
    fn surface_key(&self) -> SurfaceKey {
        (self.width, self.height, self.inside.is_some())
    }

    /// Whether a draw is noted for the relief at all: not over a layer
    /// or in a blend that is not the plain one, where the light shades
    /// flat.
    fn relief_kept(&self) -> bool {
        self.layers.is_empty() && self.blend == BlendMode::Alpha
    }

    /// Whether anything with a normal map was drawn this frame: only
    /// then is there relief for a flat spot to cover.
    pub(super) fn relief_under(&self) -> bool {
        !self.relief.noted.is_empty() || self.relief.filled.is_some()
    }

    /// Whether a flat spot is to be noted now: over the relief of this
    /// surface, and then it starts being noted for it.
    fn flat_spot(&mut self) -> bool {
        if !self.relief_kept() {
            return false;
        }
        let key = self.surface_key();
        if self.relief.filled != Some(key) && self.relief.noted.is_empty() {
            return false; // nothing under it to cover
        }
        self.relief.follow(key);
        true
    }

    /// Note a sprite drawn with no normal map over `rect`, placed at
    /// `corners`: it shows the flat normal where its picture does.
    pub(super) fn note_sprite(&mut self, texture: TextureId, rect: Rect, corners: &[Vertex; 4]) {
        self.relief.before = None;
        if !self.relief_kept() {
            return;
        }
        if !self.flat_spot() {
            // Nothing under it to cover, so no flat spot; its picture is
            // kept for the normal map that may follow.
            self.relief.before = Some((self.surface_key(), texture.raw(), rect));
            return;
        }
        // Its tint does not thin the spot; its picture's alpha does.
        let corners = corners.map(|c| Vertex {
            color: [255; 4],
            ..c
        });
        self.relief.noted.push(Noted::Sprite {
            texture: texture.raw(),
            rect,
            corners,
        });
    }

    /// Note a shape's triangles, placed, each corner with its alpha: a
    /// flat spot over the relief.
    pub(super) fn note_flat(&mut self, corners: &[(Vec2, u8)], indices: &[u16]) {
        if indices.is_empty() || !self.flat_spot() {
            return;
        }
        let relief = &mut self.relief;
        let (first, first_index) = (relief.corners.len(), relief.indices.len());
        relief
            .corners
            .extend(corners.iter().map(|(p, alpha)| Vertex {
                position: [p.x, p.y],
                uv: [0.0, 0.0],
                color: [255, 255, 255, *alpha],
            }));
        relief.indices.extend_from_slice(indices);
        relief.noted.push(Noted::Shape {
            corners: first..relief.corners.len(),
            indices: first_index..relief.indices.len(),
        });
    }

    /// Note the normal map `normal` for the sprite drawn just before
    /// over `dst`, under the same transform.
    pub(super) fn note_normal(&mut self, normal: TextureId, dst: Rect, src: Option<Rect>) {
        if !self.relief_kept() {
            return;
        }
        let Some((picture, _)) = self.textures.get(&normal.raw()) else {
            return;
        };
        let size = (picture.width as f32, picture.height as f32);
        let key = self.surface_key();
        let before = self.relief.before.take();
        self.relief.follow(key);
        let rect = self.draw_cam.rect_to_screen(dst);
        // The colour draw just before this one, for the same place: its
        // picture is the mask. Where it was noted as a flat spot, this
        // replaces the spot.
        let noted = match self.relief.noted.last() {
            Some(Noted::Sprite {
                texture, rect: r, ..
            }) if *r == rect => Some(*texture),
            _ => None,
        };
        let mask = match noted {
            Some(texture) => {
                self.relief.noted.pop();
                Some(texture)
            }
            None => before
                .filter(|(k, _, r)| *k == key && *r == rect)
                .map(|(_, texture, _)| texture),
        };
        let corners = circles::sprite_corners(
            size,
            (rect.x, rect.y, rect.w, rect.h),
            src.map(|r| (r.x, r.y, r.w, r.h)),
        );
        let corners = self.quad(corners, [255; 4]);
        let turn = self.transforms.current().matrix2;
        let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
        self.relief.noted.push(Noted::Map {
            normal: normal.raw(),
            mask,
            corners,
            basis: lights::normal_basis(turn.x_axis, turn.y_axis),
            flip: src.map_or([1.0, 1.0], |r| [sign(r.w), sign(r.h)]),
        });
    }

    /// Write what was noted into the relief picture, `per` pixels to a
    /// unit, and say whether the picture holds anything for this
    /// surface. The frame's list is empty when this is called.
    fn flush_relief(&mut self, per: f32) -> bool {
        let key = self.surface_key();
        let noted = std::mem::take(&mut self.relief.noted);
        let drawn = self.relief.filled == Some(key);
        if noted.is_empty() || self.relief.key != Some(key) {
            self.relief.forget();
            return drawn && self.relief.target.is_some();
        }
        let Some(shader) = self.shaders.normals() else {
            self.relief.forget();
            return false;
        };
        let (w, h) = self.surface();
        let pixels = (lights::map_side(w, per), lights::map_side(h, per));
        let filter = TextureFilter::Nearest;
        sized(
            &self.gpu,
            &mut self.relief.target,
            pixels.0,
            pixels.1,
            filter,
            FORMAT,
        );
        let Some(view) = self.relief.target.as_ref().map(|t| t.view.clone()) else {
            return false;
        };
        let shapes = (
            std::mem::take(&mut self.relief.corners),
            std::mem::take(&mut self.relief.indices),
        );
        // Spots that need the same values and pictures share a draw.
        let mut last = None;
        for note in &noted {
            let (source, mask, basis, flip) = match note {
                Noted::Map {
                    normal,
                    mask,
                    basis,
                    flip,
                    ..
                } => (
                    Source::Texture(*normal),
                    mask.map_or(Source::White, Source::Texture),
                    *basis,
                    [flip[0], flip[1], 0.0, 0.0],
                ),
                Noted::Sprite { texture, .. } => (
                    Source::Texture(*texture),
                    Source::White,
                    [1.0, 0.0, 0.0, 1.0],
                    [1.0, 1.0, 1.0, 0.0],
                ),
                Noted::Shape { .. } => (
                    Source::White,
                    Source::White,
                    [1.0, 0.0, 0.0, 1.0],
                    [1.0, 1.0, 1.0, 0.0],
                ),
            };
            let spot = (
                source,
                mask,
                basis.map(f32::to_bits),
                flip.map(f32::to_bits),
            );
            let number = match last {
                Some((same, number)) if same == spot => Some(number),
                _ => {
                    let values = [[0.0; 4], basis, flip];
                    let material = Material {
                        shader,
                        values: &values,
                        time: 0.0,
                    };
                    let lay = Lay::Blend(BlendMode::Alpha);
                    let target = ShaderTarget::Picture;
                    self.material_on(&material, target, lay, &WHOLE, source, FORMAT, &[mask])
                }
            };
            let Some(number) = number else {
                continue;
            };
            last = Some((spot, number));
            let look = Look::Material(number);
            match note {
                Noted::Map { corners, .. } | Noted::Sprite { corners, .. } => {
                    self.emit_clipped(source, look, None, corners, &QUAD_INDICES);
                }
                Noted::Shape { corners, indices } => {
                    let (corners, indices) =
                        (&shapes.0[corners.clone()], &shapes.1[indices.clone()]);
                    self.emit_clipped(source, look, None, corners, indices);
                }
            }
        }
        // Alpha 0: nothing here has a normal, the light shades it flat.
        let load = if drawn {
            wgpu::LoadOp::Load
        } else {
            wgpu::LoadOp::Clear(wgpu::Color {
                r: 0.5,
                g: 0.5,
                b: 1.0,
                a: 0.0,
            })
        };
        self.pass(&view, FORMAT, pixels, (w, h), load);
        (self.relief.corners, self.relief.indices) = shapes;
        self.relief.forget();
        self.relief.filled = Some(key);
        true
    }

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
        // With normal maps in the scene the light map has the pixels of
        // the surface, as the relief picture does.
        let sharp = self.inside.is_some();
        let relief = self.flush_relief(lights::map_pixels(sharp, self.scale, true));
        let lit = relief.then(|| self.shaders.lit()).flatten();
        let per = lights::map_pixels(sharp, self.scale, lit.is_some());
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
            let (center, radius) = (place(light.center), camera.length(light.radius));
            let shaped = lit.and_then(|shader| {
                let height = camera.length(light.height).max(0.001);
                let through = if shaded { 1.0 } else { 0.0 };
                let values = [
                    [0.0; 4],
                    [center.x, center.y, height, radius],
                    [w, h, through, 0.0],
                ];
                let material = Material {
                    shader,
                    values: &values,
                    time: 0.0,
                };
                let lay = if shaded {
                    Lay::LightThrough
                } else {
                    Lay::Light
                };
                let (glow, relief) = (Source::Glow, [Source::Relief]);
                let target = ShaderTarget::Picture;
                self.material_on(&material, target, lay, &WHOLE, glow, FORMAT, &relief)
            });
            let look = match shaped {
                Some(number) => Look::Material(number),
                None if shaded => Look::Through,
                None => Look::Blend(BlendMode::Add),
            };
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
        let lay = Lay::Blend(BlendMode::Multiply);
        let source = Source::LightMap;
        if let Some(number) = self.material(&material, ShaderTarget::Picture, lay, &WHOLE, source) {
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
