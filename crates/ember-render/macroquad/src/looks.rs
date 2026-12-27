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

/// The vertex shader of the lit lights: it also hands over where the
/// vertex is, in the units the light map is drawn in.
const VERTEX_AT: &str = "#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
varying highp vec2 uv;
varying lowp vec4 color;
varying highp vec2 at;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1);
    color = color0 / 255.0;
    uv = texcoord;
    at = position.xy;
}";

/// macroquad's own vertex shader, the model matrix's move taken from
/// each vertex (`normal.xy`) instead of the uniform (Q10, ADR-126):
/// sprites that differ only in where they stand share one draw call.
const VERTEX_PLACED: &str = "#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;
varying lowp vec2 uv;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    mat4 model = Model;
    model[3] = vec4(normal.xy, 0.0, 1.0);
    gl_Position = Projection * model * vec4(position, 1);
    color = color0 / 255.0;
    uv = texcoord;
}";

/// macroquad's own fragment shader.
const DEFAULT_FRAGMENT: &str = "#version 100
varying lowp vec4 color;
varying lowp vec2 uv;
uniform sampler2D Texture;
void main() {
    gl_FragColor = color * texture2D(Texture, uv) ;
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

/// `ambient` over the light map, at most 1: multiplied in before the
/// light map is, it leaves the ambient colour (v0.5 P1, ADR-129).
const UNLIT: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform highp vec4 ambient;
void main() {
    highp vec3 light = max(texture2D(Texture, uv).rgb, vec3(1.0 / 255.0));
    gl_FragColor = vec4(min(ambient.rgb / light, vec3(1.0)), 1.0);
}";

/// Screen, `1 - (1 - src)(1 - dst)`: the colour goes out times its
/// alpha, and the blend adds it to what is there times one minus it.
const SCREEN: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    lowp vec4 c = color * texture2D(Texture, uv);
    gl_FragColor = vec4(c.rgb * c.a, c.a);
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

/// A shadow's soft edge (ADR-105), in the light map's alpha, which it
/// multiplies: uv is (0, 0) at the corner that casts, (0, 1) on the hard
/// edge and (1, 1) out in the light, so `u / v` goes from none of the
/// light to all of it across the wedge, the same at any distance.
const PENUMBRA: &str = "#version 100
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    highp float across = clamp(uv.x / max(uv.y, 0.0001), 0.0, 1.0);
    lowp float light = smoothstep(0.0, 1.0, across);
    gl_FragColor = vec4(0.0, 0.0, 0.0, light * texture2D(Texture, vec2(0.5, 0.5)).a);
}";

/// Writes a normal map into the relief picture (v0.5 A2, ADR-111): the
/// texture's colours are tangent-space normals (green up), turned by the
/// sprite's own turn and flips (`basis`, `flip`) into the screen's, and
/// its alpha says where there is a surface at all. `flip.z` writes the
/// flat normal where the texture is opaque instead: a sprite with no
/// normal map drawn over one that has. `flip.w` says that `Mask`, the
/// sprite's colour picture, cuts the alpha too: a normal map saved fully
/// opaque still only covers where the sprite shows.
const NORMAL_WRITE: &str = "#version 100
precision mediump float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform sampler2D Mask;
uniform highp vec4 basis;
uniform highp vec4 flip;
void main() {
    lowp vec4 t = texture2D(Texture, uv);
    lowp float a = t.a;
    if (flip.w > 0.5) {
        a = min(a, texture2D(Mask, uv).a);
    }
    highp vec3 n = vec3(0.0, 0.0, 1.0);
    if (flip.z < 0.5) {
        n = t.rgb * 2.0 - 1.0;
        n.xy *= flip.xy;
        highp vec2 s = vec2(n.x, -n.y);
        s = vec2(basis.x * s.x + basis.z * s.y, basis.y * s.x + basis.w * s.y);
        n.xy = vec2(s.x, -s.y);
    }
    gl_FragColor = vec4(n * 0.5 + 0.5, a * color.a);
}";

/// The part of the lit lights' fragment shaders that reads the relief
/// picture: `1` for a pixel with no normal (the flat fallback, which is
/// the picture as always), else how much the normal faces the light, as
/// much as a flat surface does at that place or less.
const RELIEF: &str = "
uniform sampler2D Normals;
uniform highp vec4 light;
uniform highp vec4 view;
varying highp vec2 at;
highp float relief() {
    highp vec2 st = vec2(at.x / view.x, 1.0 - at.y / view.y);
    highp vec4 t = texture2D(Normals, st);
    highp vec3 n = normalize(t.rgb * 2.0 - 1.0);
    highp vec2 d = light.xy - at;
    highp vec3 l = normalize(vec3(d.x, -d.y, light.z));
    highp float lit = clamp(dot(n, l) / l.z, 0.0, 1.0);
    return mix(1.0, lit, t.a);
}";

const ADD_LIT: &str = "#version 100
precision mediump float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
RELIEF
void main() {
    lowp vec4 c = color * texture2D(Texture, uv);
    gl_FragColor = vec4(c.rgb, c.a * relief());
}";

const THROUGH_LIT: &str = "#version 100
precision mediump float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
RELIEF
void main() {
    lowp vec4 c = color * texture2D(Texture, uv);
    gl_FragColor = vec4(c.rgb * c.a * relief(), 1.0);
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
    /// Multiplies the map's alpha by a soft shadow edge (ADR-105).
    Penumbra,
    Screen,
    /// Writes normal maps into the relief picture (v0.5 A2).
    NormalWrite,
    /// [`Kind::Add`] for a light, shaded by the relief picture.
    AddLit,
    /// [`Kind::Through`] for a light, shaded by the relief picture.
    ThroughLit,
    /// macroquad's own drawing, each vertex carrying its model matrix's
    /// move (Q10).
    Placed,
    /// Multiplies by `ambient` over the light map: what is drawn before
    /// a `lit: false` layer's end, so the light map later leaves it at
    /// the ambient colour (v0.5 P1, ADR-129).
    Unlit,
}

#[derive(Default)]
pub struct Looks {
    materials: [Option<Option<Material>>; 14],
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
            BlendMode::Screen => Some(Kind::Screen),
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
    let lit = lit_fragment(kind);
    let fragment = match kind {
        Kind::Add | Kind::LayerAlpha | Kind::ShadowMask => PLAIN,
        Kind::AddLit | Kind::ThroughLit => lit.as_str(),
        Kind::NormalWrite => NORMAL_WRITE,
        Kind::Through => THROUGH,
        Kind::Penumbra => PENUMBRA,
        Kind::Multiply => MULTIPLY,
        Kind::Unlit => UNLIT,
        Kind::Screen => SCREEN,
        Kind::Opaque => OPAQUE,
        Kind::SpriteFx => SPRITE_FX,
        Kind::Placed => DEFAULT_FRAGMENT,
    };
    let keep = BlendState::new(Equation::Add, BlendFactor::Zero, BlendFactor::One);
    let source = BlendFactor::Value(BlendValue::SourceAlpha);
    let color = match kind {
        Kind::Add | Kind::AddLit => Some(BlendState::new(Equation::Add, source, BlendFactor::One)),
        Kind::Multiply | Kind::Unlit => Some(BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::DestinationColor),
            BlendFactor::Zero,
        )),
        Kind::SpriteFx | Kind::LayerAlpha | Kind::NormalWrite => Some(BlendState::new(
            Equation::Add,
            source,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )),
        Kind::Screen => Some(BlendState::new(
            Equation::Add,
            BlendFactor::One,
            BlendFactor::OneMinusValue(BlendValue::SourceColor),
        )),
        Kind::Through | Kind::ThroughLit => Some(BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::DestinationAlpha),
            BlendFactor::One,
        )),
        // Colour is not written; the blend must be on for alpha's.
        Kind::Penumbra => Some(keep),
        Kind::Placed => Some(BlendState::new(
            Equation::Add,
            source,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )),
        Kind::Opaque | Kind::ShadowMask => None,
    };
    // Over a layer, alpha adds up as "over" does; on the opaque screen
    // it stays 1 either way.
    let alpha = match kind {
        Kind::SpriteFx | Kind::LayerAlpha | Kind::NormalWrite => Some(BlendState::new(
            Equation::Add,
            BlendFactor::One,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )),
        // The map's alpha times the edge's: a shadow (0) stays one, two
        // soft edges over each other darken it more.
        Kind::Penumbra => Some(BlendState::new(Equation::Add, BlendFactor::Zero, source)),
        // As macroquad's own pipeline: no blend of its own for alpha.
        Kind::Placed => None,
        _ => color.map(|_| keep),
    };
    let names: &[&str] = match kind {
        Kind::SpriteFx => &["bounds", "texel", "flash", "outline"],
        Kind::NormalWrite => &["basis", "flip"],
        Kind::AddLit | Kind::ThroughLit => &["light", "view"],
        Kind::Unlit => &["ambient"],
        _ => &[],
    };
    let uniforms = names
        .iter()
        .map(|n| UniformDesc::new(n, UniformType::Float4))
        .collect();
    let textures = match kind {
        Kind::AddLit | Kind::ThroughLit => vec!["Normals".to_string()],
        Kind::NormalWrite => vec!["Mask".to_string()],
        _ => Vec::new(),
    };
    // The light map's alpha holds the shadows of the light being drawn:
    // only the mask writes it. A clear keeps this mask until another
    // pipeline is used; the map is drawn on the screen right after.
    let color_write = match kind {
        Kind::ShadowMask | Kind::Penumbra => (false, false, false, true),
        Kind::Through | Kind::ThroughLit => (true, true, true, false),
        _ => (true, true, true, true),
    };
    load_material(
        ShaderSource::Glsl {
            vertex: match kind {
                Kind::AddLit | Kind::ThroughLit => VERTEX_AT,
                Kind::Placed => VERTEX_PLACED,
                _ => VERTEX,
            },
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
            textures,
        },
    )
}

/// The fragment shader of a lit light: `kind`'s own with the relief
/// picture's part put in.
fn lit_fragment(kind: Kind) -> String {
    match kind {
        Kind::AddLit => ADD_LIT.replace("RELIEF", RELIEF),
        Kind::ThroughLit => THROUGH_LIT.replace("RELIEF", RELIEF),
        _ => String::new(),
    }
}

/// How a sprite's turn and flips change its normals, for the
/// `NormalWrite` shader: `basis` is the columns of its linear part, made
/// unit length (a flip stays), and `flip` the signs of its source's
/// width and height (a flipped picture), with the third value 1 for the
/// flat normal.
pub fn normal_basis(x_axis: Vec2, y_axis: Vec2) -> [f32; 4] {
    let (x, y) = (x_axis.normalize_or_zero(), y_axis.normalize_or_zero());
    if x == Vec2::ZERO || y == Vec2::ZERO {
        return [1.0, 0.0, 0.0, 1.0];
    }
    [x.x, x.y, y.x, y.y]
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

/// Soft shadow edges as triangles in pixels (ADR-105), `place` mapping
/// the world to them, each `[corner, hard side, soft side]` with the uv
/// the penumbra shader reads: (0, 0), (0, 1), (1, 1).
pub fn penumbra_vertices(wedges: &[[Vec2; 3]], place: impl Fn(Vec2) -> Vec2) -> Vec<Vertex> {
    const UV: [(f32, f32); 3] = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    wedges
        .iter()
        .flat_map(|w| w.iter().zip(UV))
        .map(|(p, (u, v))| {
            let p = place(*p);
            Vertex::new(p.x, p.y, 0.0, u, v, WHITE)
        })
        .collect()
}

/// Draw soft edges made by [`penumbra_vertices`], a few at a time: with
/// the penumbra pipeline they soften the shadow, with the mask one they
/// put the light back (alpha 1, the vertices' colour).
pub fn draw_penumbrae(vertices: &[Vertex]) {
    // SAFETY: as in the renderer's `apply_scissor`.
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.texture(None);
    gl.quad_gl.draw_mode(DrawMode::Triangles);
    const AT_ONCE: usize = 64 * 3;
    for chunk in vertices.chunks(AT_ONCE) {
        let indices: Vec<u16> = (0..chunk.len() as u16).collect();
        gl.quad_gl.geometry(chunk, &indices);
    }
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
    fn a_plain_sprite_keeps_its_normals_and_a_turned_one_gets_them_turned() {
        assert_eq!(
            normal_basis(vec2(2.0, 0.0), vec2(0.0, 3.0)),
            [1.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(
            normal_basis(vec2(-1.0, 0.0), vec2(0.0, 1.0)),
            [-1.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(normal_basis(Vec2::ZERO, Vec2::ZERO), [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn the_lit_shaders_take_the_relief_part_once() {
        for kind in [Kind::AddLit, Kind::ThroughLit] {
            let source = lit_fragment(kind);
            assert!(source.contains("highp float relief()"), "{kind:?}");
            assert!(!source.contains("RELIEF"), "{kind:?}");
            assert!(source.starts_with("#version 100"));
        }
    }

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
