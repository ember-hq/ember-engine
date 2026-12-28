// What the renderer draws with no material: coloured, textured
// triangles, already placed in surface units by the engine (ADR-139). A
// shape reads a white picture.

struct View {
    // Surface units to clip space: `position * scale + offset`.
    scale: vec2<f32>,
    offset: vec2<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vertex(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> Corner {
    var out: Corner;
    out.position = vec4<f32>(position * view.scale + view.offset, 0.0, 1.0);
    out.uv = uv;
    out.color = color;
    return out;
}

// Alpha and Add: the blend does the rest.
@fragment
fn plain(in: Corner) -> @location(0) vec4<f32> {
    return in.color * textureSample(picture, picture_sampler, in.uv);
}

// Clear pixels multiply by one: they leave what is there.
@fragment
fn multiply(in: Corner) -> @location(0) vec4<f32> {
    let c = in.color * textureSample(picture, picture_sampler, in.uv);
    return vec4<f32>(mix(vec3<f32>(1.0), c.rgb, c.a), 1.0);
}

// Screen, `1 - (1 - src)(1 - dst)`: the colour goes out times its alpha.
@fragment
fn screen(in: Corner) -> @location(0) vec4<f32> {
    let c = in.color * textureSample(picture, picture_sampler, in.uv);
    return vec4<f32>(c.rgb * c.a, c.a);
}

// A picture shown whole (ADR-140): its colour as it is, alpha 1, with no
// blend.
@fragment
fn opaque(in: Corner) -> @location(0) vec4<f32> {
    let c = textureSample(picture, picture_sampler, in.uv);
    return vec4<f32>(c.rgb * in.color.rgb, 1.0);
}

// A light where shadows may fall (ADR-101): its colour, already times
// its strength, is added by the alpha the shadows left in the map.
@fragment
fn through(in: Corner) -> @location(0) vec4<f32> {
    let c = in.color * textureSample(picture, picture_sampler, in.uv);
    return vec4<f32>(c.rgb * c.a, 1.0);
}

// A shadow's soft edge (ADR-105), in the light map's alpha, which it
// multiplies: uv is (0, 0) at the corner that casts, (0, 1) on the hard
// edge and (1, 1) out in the light, so `u / v` goes from none of the
// light to all of it across the wedge, the same at any distance.
@fragment
fn penumbra(in: Corner) -> @location(0) vec4<f32> {
    let across = clamp(in.uv.x / max(in.uv.y, 0.0001), 0.0, 1.0);
    return vec4<f32>(0.0, 0.0, 0.0, smoothstep(0.0, 1.0, across));
}
