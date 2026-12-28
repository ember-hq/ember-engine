//! Shaders on wgpu (ADR-140): the built-in and a game's `.eshader`s,
//! each made a program the first time it is drawn with.
//!
//! The engine writes a shader out as WGSL with no GPU (ADR-138), with
//! the layout of its one uniform block. A program is that fragment
//! stage under the renderer's own vertex stage, one for each way it is
//! laid on what is there and each format it is drawn on. What a draw
//! tells it (the box drawn, the clock, its parameters) is one block of
//! bytes.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use ember_servers::shader::{BLOCK_BINDING, UniformBlock, picture_bindings};
use ember_servers::{
    BlendMode, Material, ParamKind, ServerError, ShaderCode, ShaderError, ShaderId, ShaderRef,
    ShaderTarget, ShaderVariant,
};

use crate::gpu::Gpu;

/// How a shader's output is laid down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lay {
    /// Over what is there, in a blend.
    Blend(BlendMode),
    /// In its place (a screen effect), its alpha too.
    Replace,
    /// A light added to the light map by its own alpha; the map's
    /// alpha stays.
    Light,
    /// A light added by the alpha its shadows left in the map, which
    /// it leaves as it is (ADR-101).
    LightThrough,
}

/// What a draw tells the shader besides its parameters.
pub struct Frame {
    /// The box in `UV`: `x0, y0, x1, y1`.
    pub bounds: [f32; 4],
    /// One pixel right and down in `UV`, and the box's size in pixels.
    pub texel: [f32; 4],
    /// Whether the picture is premultiplied by its alpha (a layer).
    pub premultiplied: bool,
}

/// A shader ready to draw one way on one format.
pub struct Program {
    pub pipeline: wgpu::RenderPipeline,
    /// Group 1: the block, then each picture and how it is read.
    pub group: wgpu::BindGroupLayout,
    block: UniformBlock,
}

impl Program {
    /// The block's size as a binding wants it.
    pub fn block_binding_size(&self) -> Option<NonZeroU64> {
        NonZeroU64::new(u64::from(self.block.size))
    }

    /// Append this draw's block to `out`: the engine's three values,
    /// then each parameter where the layout puts it. `sizes` gives a
    /// picture parameter's `[w, h, 1/w, 1/h]`, in order.
    pub fn write_block(
        &self,
        code: &ShaderCode,
        use_: &Material,
        frame: &Frame,
        sizes: &[[f32; 4]],
        out: &mut Vec<u8>,
    ) {
        let start = out.len();
        out.resize(start + self.block.size as usize, 0);
        let block = &mut out[start..];
        let mut put = |index: usize, bytes: &[u8]| {
            let Some(member) = self.block.members.get(index) else {
                return;
            };
            let at = member.offset as usize;
            let n = bytes.len().min(member.size as usize);
            if let Some(slot) = block.get_mut(at..at + n) {
                slot.copy_from_slice(&bytes[..n]);
            }
        };
        let premultiplied = if frame.premultiplied { 1.0f32 } else { 0.0 };
        put(0, bytemuck::cast_slice(&frame.bounds));
        put(1, bytemuck::cast_slice(&frame.texel));
        put(
            2,
            bytemuck::cast_slice(&[use_.time, premultiplied, 0.0, 0.0]),
        );
        let mut picture = 0;
        for (i, (param, v)) in code.params.iter().zip(use_.values).enumerate() {
            match param.kind {
                ParamKind::Float => put(3 + i, bytemuck::cast_slice(&v[..1])),
                ParamKind::Vec2 => put(3 + i, bytemuck::cast_slice(&v[..2])),
                ParamKind::Vec3 => put(3 + i, bytemuck::cast_slice(&v[..3])),
                ParamKind::Vec4 => put(3 + i, bytemuck::cast_slice(&v[..])),
                ParamKind::Int | ParamKind::Bool => {
                    put(3 + i, bytemuck::bytes_of(&(v[0].round() as i32)));
                }
                // Its `<name>_size`; the texture itself is bound.
                ParamKind::Image => {
                    let size = sizes.get(picture).copied().unwrap_or([0.0; 4]);
                    picture += 1;
                    put(3 + i, bytemuck::cast_slice(&size));
                }
            }
        }
    }
}

type Key = (ShaderRef, ShaderTarget, Lay, wgpu::TextureFormat);

/// A sprite's flash and outline (`SpriteFx`), as the OpenGL backend
/// writes them: the paint under the tint, then a line one texture pixel
/// wide where the picture is clear next to where it is not.
const FX: &str = "\
uniform vec4 flash = vec4(1.0, 1.0, 1.0, 0.0); // the paint; its alpha is how much
uniform vec4 outline = vec4(1.0, 1.0, 1.0, 0.0); // the line; clear: none

vec4 at(vec2 p) {
    vec2 inside = step(ember_bounds.xy, p) * step(p, ember_bounds.zw);
    return texture2D(Texture, p) * inside.x * inside.y;
}

vec4 fragment() {
    vec4 c = at(UV);
    c.rgb = mix(c.rgb, flash.rgb, flash.a);
    c *= COLOR;
    vec2 dx = vec2(PIXEL_SIZE.x, 0.0);
    vec2 dy = vec2(0.0, PIXEL_SIZE.y);
    float near = max(max(at(UV + dx).a, at(UV - dx).a), max(at(UV + dy).a, at(UV - dy).a));
    float line = near * (1.0 - c.a) * outline.a;
    float a = c.a + line;
    return vec4((c.rgb * c.a + outline.rgb * line) / max(a, 0.001), a);
}
";

/// What keeps the lights off a layer (ADR-129), read from the light
/// map: `ambient` over the light, at most 1. Multiplied in before the
/// light map is, it leaves the ambient colour.
const UNLIT: &str = "\
uniform vec4 ambient = vec4(0.0, 0.0, 0.0, 1.0); // the darkness's colour

vec4 fragment() {
    vec3 light = max(texture2D(Texture, UV).rgb, vec3(1.0 / 255.0));
    return vec4(min(ambient.rgb / light, vec3(1.0)), 1.0);
}
";

/// Writes a normal map into the relief picture (ADR-111): the
/// texture's colours are tangent-space normals (green up), turned by
/// the sprite's own turn (`basis`) and flips (`flip.xy`) into the
/// screen's, and its alpha says where there is a surface at all.
/// `flip.z` writes the flat normal instead: a sprite or a shape with no
/// normal map drawn over one that has. `mask`, the sprite's colour
/// picture, cuts the alpha too: a normal map saved fully opaque still
/// only covers where the sprite shows.
const NORMALS: &str = "\
uniform sampler2D mask; // the sprite's colour picture; none: white
uniform vec4 basis = vec4(1.0, 0.0, 0.0, 1.0); // the sprite's turn
uniform vec4 flip = vec4(1.0, 1.0, 0.0, 0.0); // its flips; z: flat

vec4 fragment() {
    vec4 t = texture2D(Texture, UV);
    float a = min(t.a, texture2D(mask, UV).a);
    vec3 n = vec3(0.0, 0.0, 1.0);
    if (flip.z < 0.5) {
        n = t.rgb * 2.0 - 1.0;
        n.xy *= flip.xy;
        vec2 s = vec2(n.x, -n.y);
        s = vec2(basis.x * s.x + basis.z * s.y, basis.y * s.x + basis.w * s.y);
        n.xy = vec2(s.x, -s.y);
    }
    return vec4(n * 0.5 + 0.5, a * COLOR.a);
}
";

/// A light shaded by the relief picture (ADR-111): 1 for a pixel with
/// no normal (the flat fallback, which is the picture as always), else
/// how much the normal faces the light, as much as a flat surface does
/// at that place or less. Where the pixel is comes from where it reads
/// the fall-off picture: the fan is that picture, twice the light's
/// radius across.
const LIT: &str = "\
uniform sampler2D normals; // the relief picture
uniform vec4 light = vec4(0.0, 0.0, 1.0, 1.0); // where it is, how high, its radius
uniform vec4 view = vec4(1.0, 1.0, 0.0, 0.0); // the surface's size; z: shadows fall

float relief() {
    vec2 d = (0.5 - UV) * 2.0 * light.w;
    vec4 t = texture2D(normals, (light.xy - d) / view.xy);
    vec3 n = normalize(t.rgb * 2.0 - 1.0);
    vec3 l = normalize(vec3(d.x, -d.y, light.z));
    float lit = clamp(dot(n, l) / l.z, 0.0, 1.0);
    return mix(1.0, lit, t.a);
}

vec4 fragment() {
    vec4 c = COLOR * texture2D(Texture, UV);
    float r = relief();
    if (view.z > 0.5) {
        return vec4(c.rgb * c.a * r, 1.0);
    }
    return vec4(c.rgb, c.a * r);
}
";

/// The ids the engine's own shaders are kept under: ones no game is
/// ever given.
const FX_ID: u64 = u64::MAX;
const UNLIT_ID: u64 = u64::MAX - 1;
const NORMALS_ID: u64 = u64::MAX - 2;
const LIT_ID: u64 = u64::MAX - 3;

#[derive(Default)]
pub struct Shaders {
    /// A game's own, by the id it was given.
    custom: HashMap<ShaderId, ShaderCode>,
    next: u64,
    /// `None`: it could not be made, said once.
    compiled: HashMap<Key, Option<Arc<Program>>>,
    /// Programs wgpu has not judged yet, with their label.
    unjudged: Vec<(Key, String, Verdict)>,
}

/// What wgpu says of a program: an error, or none. wgpu's own backends
/// have said it by the time they are asked; a browser's WebGPU says it
/// some frames later, and nothing in a page can wait for it.
type Verdict = Pin<Box<dyn Future<Output = Option<wgpu::Error>>>>;

/// The verdict, if it is there.
fn judged(verdict: &mut Verdict) -> Option<Option<wgpu::Error>> {
    match verdict
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(said) => Some(said),
        Poll::Pending => None,
    }
}

impl Shaders {
    /// Take a game's shader. What is wrong with it is told now, at the
    /// file's line: the engine's own check (ADR-138), which says the
    /// same on every system. Its programs are made when it is drawn.
    pub fn create(&mut self, code: &ShaderCode) -> Result<ShaderId, ServerError> {
        code.wgsl(ShaderTarget::Picture, ShaderVariant::Plain)
            .map_err(ServerError::from)?;
        self.next += 1;
        let id = ShaderId::new(self.next);
        self.custom.insert(id, code.clone());
        Ok(id)
    }

    /// The sprite effect (a flash, an outline) as a shader: its values
    /// are the flash, then the outline. `None` if it cannot be read,
    /// which the tests rule out.
    pub fn fx(&mut self) -> Option<ShaderRef> {
        self.own(FX_ID, "sprite effect", FX)
    }

    /// What keeps the lights off a layer, as a shader drawn with the
    /// light map in a multiply blend: its one value is the ambient
    /// colour.
    pub fn unlit(&mut self) -> Option<ShaderRef> {
        self.own(UNLIT_ID, "unlit layer", UNLIT)
    }

    /// What writes a normal map, or a flat spot, into the relief
    /// picture: its values are the mask, the basis and the flips.
    pub fn normals(&mut self) -> Option<ShaderRef> {
        self.own(NORMALS_ID, "relief", NORMALS)
    }

    /// A light shaded by the relief picture: its values are that
    /// picture, the light and the view.
    pub fn lit(&mut self) -> Option<ShaderRef> {
        self.own(LIT_ID, "lit light", LIT)
    }

    /// One of the engine's own shaders, read the first time it is asked
    /// for.
    fn own(&mut self, id: u64, label: &str, text: &str) -> Option<ShaderRef> {
        let id = ShaderId::new(id);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.custom.entry(id) {
            slot.insert(ShaderCode::parse(label, text).ok()?);
        }
        Some(ShaderRef::Custom(id))
    }

    /// Forget `id`. Draws already in the frame keep their program.
    pub fn destroy(&mut self, id: ShaderId) {
        self.custom.remove(&id);
        self.compiled
            .retain(|key, _| key.0 != ShaderRef::Custom(id));
    }

    /// The code of `shader`, if it is still there.
    pub fn code(&self, shader: ShaderRef) -> Option<&ShaderCode> {
        match shader {
            ShaderRef::Builtin(b) => Some(b.code()),
            ShaderRef::Custom(id) => self.custom.get(&id),
        }
    }

    /// The program for `shader` read as `target`, laid as `lay` on a
    /// target of `format`. `None` when it cannot be drawn: then draw
    /// plainly.
    pub fn program(
        &mut self,
        gpu: &Gpu,
        shader: ShaderRef,
        target: ShaderTarget,
        lay: Lay,
        format: wgpu::TextureFormat,
    ) -> Option<Arc<Program>> {
        let key = (shader, target, lay, format);
        if let Some(made) = self.compiled.get(&key) {
            return made.clone();
        }
        let code = self.code(shader)?;
        let made = match make(gpu, code, target, lay, format) {
            Ok((program, verdict)) => {
                if let Some(verdict) = verdict {
                    self.unjudged.push((key, code.label.clone(), verdict));
                }
                Some(Arc::new(program))
            }
            Err(e) => {
                ember_core::log_warn!("⚠️  shader {e}: drawn plainly");
                None
            }
        };
        self.compiled.insert(key, made.clone());
        made
    }

    /// Hear what wgpu says by now of programs it was slow to judge: one
    /// it refuses is drawn plainly from here on. Once a frame.
    pub fn settle(&mut self) {
        let compiled = &mut self.compiled;
        self.unjudged.retain_mut(|(key, label, verdict)| {
            let Some(said) = judged(verdict) else {
                return true;
            };
            // Forgotten since then: nothing to correct.
            if let (Some(error), Some(made)) = (said, compiled.get_mut(key)) {
                ember_core::log_warn!("⚠️  shader {label}: {error}: drawn plainly");
                *made = None;
            }
            false
        });
    }
}

/// The program, and wgpu's verdict on it when that is still to come.
fn make(
    gpu: &Gpu,
    code: &ShaderCode,
    target: ShaderTarget,
    lay: Lay,
    format: wgpu::TextureFormat,
) -> Result<(Program, Option<Verdict>), ShaderError> {
    let variant = match lay {
        Lay::Blend(blend) => ShaderVariant::of(blend),
        Lay::Replace | Lay::Light | Lay::LightThrough => ShaderVariant::Plain,
    };
    let wgsl = code.wgsl(target, variant)?;
    // The picture drawn, then each picture parameter.
    let pictures = 1 + code
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Image)
        .count();
    let mut entries = vec![wgpu::BindGroupLayoutEntry {
        binding: BLOCK_BINDING,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            // Every draw's block is in one buffer, at its own place.
            has_dynamic_offset: true,
            min_binding_size: NonZeroU64::new(u64::from(wgsl.block.size)),
        },
        count: None,
    }];
    for i in 0..pictures {
        let (texture, sampler) = picture_bindings(i);
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: texture,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: sampler,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
    }
    // wgpu's own word on what the engine's check let through: told, not
    // a panic.
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let group = gpu
        .device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(&code.label),
            entries: &entries,
        });
    let fragment = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(&code.label),
            source: wgpu::ShaderSource::Wgsl(wgsl.text.as_str().into()),
        });
    let pipeline = gpu.material_pipeline(&code.label, &fragment, &group, lay, format);
    let mut verdict: Verdict = Box::pin(scope.pop());
    let verdict = match judged(&mut verdict) {
        Some(Some(error)) => {
            return Err(ShaderError {
                label: code.label.clone(),
                line: None,
                message: error.to_string(),
            });
        }
        Some(None) => None,
        None => Some(verdict),
    };
    let program = Program {
        pipeline,
        group,
        block: wgsl.block,
    };
    Ok((program, verdict))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_servers::Builtin;

    /// Every built-in shader becomes a program, read each way and laid
    /// each way: the engine's WGSL is what wgpu takes, on this system.
    #[test]
    fn every_built_in_shader_is_made_each_way() {
        let gpu = match crate::gpu::gpu() {
            Ok(gpu) => gpu,
            Err(why) => {
                let required = std::env::var("EMBER_WGPU_REQUIRED").is_ok_and(|v| v == "1");
                assert!(!required, "EMBER_WGPU_REQUIRED is set, and: {why}");
                eprintln!("skipped: {why}");
                return;
            }
        };
        let lays = [
            Lay::Blend(BlendMode::Alpha),
            Lay::Blend(BlendMode::Add),
            Lay::Blend(BlendMode::Multiply),
            Lay::Blend(BlendMode::Screen),
            Lay::Replace,
        ];
        let fx = ShaderCode::parse("sprite effect", FX).expect("the sprite effect is read");
        let made = make(
            &gpu,
            &fx,
            ShaderTarget::Picture,
            lays[0],
            crate::gpu::FORMAT,
        );
        if let Err(e) = made {
            panic!("the sprite effect: {e}");
        }
        let own = [
            ("unlit layer", UNLIT, Lay::Blend(BlendMode::Multiply)),
            ("relief", NORMALS, Lay::Blend(BlendMode::Alpha)),
            ("lit light", LIT, Lay::Light),
            ("lit light", LIT, Lay::LightThrough),
        ];
        for (label, text, lay) in own {
            let code = ShaderCode::parse(label, text).unwrap_or_else(|e| panic!("{label}: {e}"));
            if let Err(e) = make(&gpu, &code, ShaderTarget::Picture, lay, crate::gpu::FORMAT) {
                panic!("{label}, {lay:?}: {e}");
            }
        }
        for shader in Builtin::ALL {
            for target in [ShaderTarget::Picture, ShaderTarget::Screen] {
                for lay in lays {
                    let made = make(&gpu, shader.code(), target, lay, crate::gpu::FORMAT);
                    if let Err(e) = made {
                        panic!("{} as {target:?}, {lay:?}: {e}", shader.name());
                    }
                }
            }
        }
    }
}
