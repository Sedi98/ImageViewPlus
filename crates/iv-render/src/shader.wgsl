struct Params {
    target_size: vec2<f32>,
    pad: vec2<f32>,
    dest: vec4<f32>, // x, y, w, h in target pixels
    uv: vec4<f32>,   // u0, v0, u1, v1
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[i];
    let px = p.dest.xy + c * p.dest.zw;
    let ndc = vec2<f32>(px.x / p.target_size.x * 2.0 - 1.0, 1.0 - px.y / p.target_size.y * 2.0);
    var o: VsOut;
    o.pos = vec4<f32>(ndc, 0.0, 1.0);
    o.uv = mix(p.uv.xy, p.uv.zw, c);
    return o;
}

// HDR tone mapping: the shader side of `iv_hdr::ToneMapper::apply`. Keep the two in step; the
// GPU tests compare them. `a` is (gain, p0, p1, p2), `b` is (saturation, compression, curve,
// wide primaries). Curve: 0 not a float picture, 1 clip, 3 Reinhard, 4 filmic fit.
struct Tone {
    a: vec4<f32>,
    b: vec4<f32>,
}

@group(1) @binding(0) var<uniform> tone: Tone;

const SAMPLE_LIMIT: f32 = 65504.0;
// NaN becomes 0. Tested on the bits: comparisons with NaN may be optimised away.
fn finite(v: f32) -> f32 {
    let bits = bitcast<u32>(v);
    let magnitude = bits & 0x7fffffffu;
    if magnitude > 0x7f800000u {
        return 0.0;
    }
    if magnitude == 0x7f800000u {
        return select(SAMPLE_LIMIT, -SAMPLE_LIMIT, (bits >> 31u) == 1u);
    }
    return clamp(v, -SAMPLE_LIMIT, SAMPLE_LIMIT);
}

fn srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn tone_map(px: vec4<f32>) -> vec4<f32> {
    var c = vec3<f32>(finite(px.r), finite(px.g), finite(px.b));
    if tone.b.w > 0.5 {
        // BT.2020 to BT.709, row by row
        c = vec3<f32>(
            dot(vec3<f32>(1.6605, -0.5876, -0.0728), c),
            dot(vec3<f32>(-0.1246, 1.1329, -0.0083), c),
            dot(vec3<f32>(-0.0182, -0.1006, 1.1187), c),
        );
    }
    c = max(c, vec3<f32>(0.0)) * tone.a.x;
    let one = vec3<f32>(1.0);
    let compression = tone.b.y;
    if tone.b.z > 3.5 {
        let fit = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14);
        c = mix(min(fit, one), c / (1.0 + c), compression);
    } else if tone.b.z > 2.5 {
        let k = 1.0 - 0.5 * compression;
        c = min(c * (k + c / tone.a.y) / (1.0 + k * c), one);
    }
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = clamp(mix(vec3<f32>(luma), c, tone.b.x), vec3<f32>(0.0), one);
    return vec4<f32>(srgb(c.r), srgb(c.g), srgb(c.b), clamp(finite(px.a), 0.0, 1.0));
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let px = textureSample(tex, samp, in.uv);
    if tone.b.z < 0.5 {
        return px;
    }
    return tone_map(px);
}
