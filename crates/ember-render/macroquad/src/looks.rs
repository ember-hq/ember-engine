//! Blend modes, sprite effects, off-screen pictures and lights on
//! macroquad (v0.4 L1 to L3, ADR-090).
//!
//! The materials and pictures are made the first time they are used: a
//! game that never asks for one pays nothing.

use ember_servers::{BlendMode, Light, Outlines};
use macroquad::miniquad::{
    BlendFactor, BlendState, BlendValue, Equation, PipelineParams, UniformDesc, UniformType,
};
use macroquad::prelude::*;

const VERTEX: &str = "#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
varying highp vec2 uv;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1);
    color = color0 / 255.0;
    uv = texcoord;
}";

const PLAIN: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    gl_FragColor = color * texture2D(Texture, uv);
}";

/// Clear pixels multiply by one: they leave what is there.
const MULTIPLY: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    lowp vec4 c = color * texture2D(Texture, uv);
    gl_FragColor = vec4(mix(vec3(1.0), c.rgb, c.a), 1.0);
}";

/// A light where shadows may fall (ADR-101): its colour, already times
/// its strength, is added by the alpha the shadows left in the map.
const THROUGH: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    lowp vec4 c = color * texture2D(Texture, uv);
    gl_FragColor = vec4(c.rgb * c.a, 1.0);
}";

/// A picture covers what is under it, whatever its alpha came to.
const OPAQUE: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    gl_FragColor = vec4(texture2D(Texture, uv).rgb * color.rgb, 1.0);
}";

/// `bounds` is the frame drawn (its neighbours in the sheet are not part
/// of the picture), `texel` one texture pixel.
const SPRITE_FX: &str = "#version 100
precision mediump float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform highp vec4 bounds;
uniform highp vec4 texel;
uniform lowp vec4 flash;
uniform lowp vec4 outline;
lowp vec4 at(highp vec2 p) {
    highp vec2 inside = step(bounds.xy, p) * step(p, bounds.zw);
    return texture2D(Texture, p) * inside.x * inside.y;
}
void main() {
    lowp vec4 c = at(uv);
    c.rgb = mix(c.rgb, flash.rgb, flash.a) ;
    c *= color;
    highp vec2 dx = vec2(texel.x, 0.0);
    highp vec2 dy = vec2(0.0, texel.y);
    lowp float near = max(max(at(uv + dx).a, at(uv - dx).a), max(at(uv + dy).a, at(uv - dy).a));
    lowp float line = near * (1.0 - c.a) * outline.a;
    lowp float a = c.a + line;
    gl_FragColor = vec4((c.rgb * c.a + outline.rgb * line) / max(a, 0.001), a);
}";

/// Which material, when it is not macroquad's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Add,
    Multiply,
    Opaque,
    SpriteFx,
    /// The plain blend on a layer (L2): its alpha adds up as "over"
    /// does, so the layer holds the node's real coverage.
    LayerAlpha,
    /// Writes only alpha, as given: shadows (0) in the light map, and
    /// the light again (1) once drawn (ADR-101).
    ShadowMask,
    /// Adds a light by the map's alpha, which it leaves as it is.
    Through,
}

#[derive(Default)]
pub struct Looks {
    materials: [Option<Option<Material>>; 7],
    glow: Option<Texture2D>,
    /// True while drawing on a layer.
    pub layered: bool,
}

impl Looks {
    /// The material, made on its first use; `None` where the shaders do
    /// not compile (said once).
    pub fn material(&mut self, kind: Kind) -> Option<Material> {
        self.materials[kind as usize]
            .get_or_insert_with(|| {
                load(kind)
                    .map_err(|e| ember_core::log_warn!("⚠️  {kind:?} drawing is off: {e}"))
                    .ok()
            })
            .clone()
    }

    /// Draw with `blend` from now on.
    pub fn use_blend(&mut self, blend: BlendMode) {
        let kind = match blend {
            BlendMode::Alpha if self.layered => Some(Kind::LayerAlpha),
            BlendMode::Alpha => None,
            BlendMode::Add => Some(Kind::Add),
            BlendMode::Multiply => Some(Kind::Multiply),
        };
        match kind.and_then(|k| self.material(k)) {
            Some(m) => gl_use_material(&m),
            None => gl_use_default_material(),
        }
    }

    /// A round light's fall-off: white, brightest in the middle.
    pub fn glow(&mut self) -> Texture2D {
        self.glow
            .get_or_insert_with(|| {
                let t = Texture2D::from_rgba8(GLOW as u16, GLOW as u16, &glow_pixels());
                t.set_filter(FilterMode::Linear);
                t
            })
            .clone()
    }
}

const GLOW: usize = 128;

fn glow_pixels() -> Vec<u8> {
    let half = GLOW as f32 / 2.0;
    let mut out = Vec::with_capacity(GLOW * GLOW * 4);
    for y in 0..GLOW {
        for x in 0..GLOW {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let d2 = ((dx * dx + dy * dy) / (half * half)).min(1.0);
            let v = ((1.0 - d2) * (1.0 - d2) * 255.0) as u8;
            out.extend([v, v, v, 255]);
        }
    }
    out
}

fn load(kind: Kind) -> Result<Material, macroquad::Error> {
    let fragment = match kind {
        Kind::Add | Kind::LayerAlpha | Kind::ShadowMask => PLAIN,
        Kind::Through => THROUGH,
        Kind::Multiply => MULTIPLY,
        Kind::Opaque => OPAQUE,
        Kind::SpriteFx => SPRITE_FX,
    };
    let keep = BlendState::new(Equation::Add, BlendFactor::Zero, BlendFactor::One);
    let source = BlendFactor::Value(BlendValue::SourceAlpha);
    let color = match kind {
        Kind::Add => Some(BlendState::new(Equation::Add, source, BlendFactor::One)),
        Kind::Multiply => Some(BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::DestinationColor),
            BlendFactor::Zero,
        )),
        Kind::SpriteFx | Kind::LayerAlpha => Some(BlendState::new(
            Equation::Add,
            source,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )),
        Kind::Through => Some(BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::DestinationAlpha),
            BlendFactor::One,
        )),
        Kind::Opaque | Kind::ShadowMask => None,
    };
    // Over a layer, alpha adds up as "over" does; on the opaque screen
    // it stays 1 either way.
    let alpha = match kind {
        Kind::SpriteFx | Kind::LayerAlpha => Some(BlendState::new(
            Equation::Add,
            BlendFactor::One,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )),
        _ => color.map(|_| keep),
    };
    let uniforms = if kind == Kind::SpriteFx {
        ["bounds", "texel", "flash", "outline"]
            .map(|n| UniformDesc::new(n, UniformType::Float4))
            .to_vec()
    } else {
        Vec::new()
    };
    // The light map's alpha holds the shadows of the light being drawn:
    // only the mask writes it. A clear keeps this mask until another
    // pipeline is used; the map is drawn on the screen right after.
    let color_write = match kind {
        Kind::ShadowMask => (false, false, false, true),
        Kind::Through => (true, true, true, false),
        _ => (true, true, true, true),
    };
    load_material(
        ShaderSource::Glsl {
            vertex: VERTEX,
            fragment,
        },
        MaterialParams {
            pipeline_params: PipelineParams {
                color_blend: color,
                alpha_blend: alpha,
                color_write,
                ..Default::default()
            },
            uniforms,
            textures: Vec::new(),
        },
    )
}

/// An off-screen picture, made again when its size changes.
#[derive(Default)]
pub struct Target {
    inner: Option<(u32, u32, RenderTarget)>,
}

impl Target {
    pub fn sized(&mut self, width: u32, height: u32, filter: FilterMode) -> RenderTarget {
        if !matches!(&self.inner, Some((w, h, _)) if (*w, *h) == (width, height)) {
            let target = render_target(width, height);
            target.texture.set_filter(filter);
            self.inner = Some((width, height, target));
        }
        self.inner.as_ref().expect("just made").2.clone()
    }

    pub fn get(&self) -> Option<&(u32, u32, RenderTarget)> {
        self.inner.as_ref()
    }
}

/// A camera that draws `width` × `height` units over the whole `target`.
pub fn over(target: &RenderTarget, width: f32, height: f32) -> Camera2D {
    Camera2D {
        render_target: Some(target.clone()),
        ..Camera2D::from_display_rect(Rect::new(0.0, 0.0, width, height))
    }
}

/// Draw a picture over `dst`. Its rows are stored bottom first.
pub fn draw_target(texture: &Texture2D, dst: Rect) {
    draw_texture_ex(
        texture,
        dst.x,
        dst.y,
        WHITE,
        DrawTextureParams {
            dest_size: Some(dst.size()),
            flip_y: true,
            ..Default::default()
        },
    );
}

/// The whole number a `size`-pixel picture is grown by, sharp, before it
/// is brought down to `shown` pixels: `None` when it can be drawn at that
/// size directly (a whole number already, or smaller than the picture).
pub fn grow_by(size: u32, shown: f32) -> Option<u32> {
    let scale = shown / size as f32;
    if scale <= 1.0 || (scale - scale.round()).abs() * (size as f32) < 0.5 {
        return None;
    }
    let most = (4096 / size.max(1)).max(1);
    Some((scale.ceil() as u32).min(most))
}

/// One light as triangles of the glow picture, in pixels: `place` maps
/// the world to them and `scale` is how many a unit covers.
pub fn light_mesh(light: &Light, center: Vec2, radius: f32) -> (Vec<(Vec2, Vec2, f32)>, Vec<u16>) {
    let fan = light.fan();
    let mut points = vec![(center, vec2(0.5, 0.5), 1.0)];
    for (angle, strength) in &fan {
        let d = Vec2::from_angle(*angle);
        // The glow reaches the corners of its picture's circle: the fan
        // is cut a little outside, where it is black already.
        points.push((center + d * radius * 1.02, d * 0.51 + 0.5, *strength));
    }
    let indices = (1..fan.len() as u16).flat_map(|i| [0, i, i + 1]).collect();
    (points, indices)
}

/// Shadow pieces as triangles in pixels, `place` mapping the world to
/// them: one fan per piece, each small enough for one draw call.
pub fn shadow_pieces(
    pieces: &Outlines,
    place: impl Fn(Vec2) -> Vec2,
) -> Vec<(Vec<Vec2>, Vec<u16>)> {
    pieces
        .iter()
        .map(|piece| {
            let points = piece.iter().map(|p| place(*p)).collect();
            let indices = (1..piece.len() as u16 - 1)
                .flat_map(|i| [0, i, i + 1])
                .collect();
            (points, indices)
        })
        .collect()
}

/// Draw shadow pieces with `alpha`, on the white texture: the mask
/// pipeline writes only that.
pub fn draw_pieces(pieces: &[(Vec<Vec2>, Vec<u16>)], alpha: f32) {
    // SAFETY: as in the renderer's `apply_scissor`.
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.texture(None);
    gl.quad_gl.draw_mode(DrawMode::Triangles);
    let color = macroquad::color::Color::new(0.0, 0.0, 0.0, alpha);
    let mut vertices = Vec::new();
    for (points, indices) in pieces {
        vertices.clear();
        vertices.extend(
            points
                .iter()
                .map(|p| Vertex::new(p.x, p.y, 0.0, 0.0, 0.0, color)),
        );
        gl.quad_gl.geometry(&vertices, indices);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_grown_to_the_next_whole_number() {
        assert_eq!(grow_by(270, 540.0), None, "twice: sharp as it is");
        assert_eq!(grow_by(270, 700.0), Some(3));
        assert_eq!(grow_by(270, 200.0), None);
        assert_eq!(grow_by(1920, 5000.0), Some(2), "never over 4096 pixels");
    }

    #[test]
    fn the_glow_is_bright_in_the_middle_and_black_at_its_edge() {
        let p = glow_pixels();
        let at = |x: usize, y: usize| p[(y * GLOW + x) * 4];
        assert!(at(GLOW / 2, GLOW / 2) > 250);
        assert_eq!(at(0, GLOW / 2), 0);
        assert_eq!(at(0, 0), 0);
    }
}
