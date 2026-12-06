struct Uniforms {
    resolution: vec2<f32>,
    time: f32,
    intensity: f32,
    rms: f32,
    bass: f32,
    effect_id: u32,
    _pad: u32,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u: Uniforms;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    // Fullscreen triangle covering NDC [-1, 1] x [-1, 1]
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: VertexOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    // Flip Y for texture sampling (NDC +Y is top, UV +Y is bottom)
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn hash11(p: f32) -> f32 {
    var x = fract(p * 0.1031);
    x *= x + 33.33;
    x *= x + x;
    return fract(x);
}

fn sample_clamped(uv: vec2<f32>) -> vec4<f32> {
    return textureSample(src_tex, src_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
}

fn effect_scanlines(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let base = sample_clamped(uv);
    let audio_pulse = 0.75 + 0.55 * u.rms;
    let line_freq = max(u.resolution.y * 0.5, 120.0);
    let scan = 0.5 + 0.5 * sin(uv.y * line_freq * 3.14159265 + u.time * 6.0);
    let dark = 1.0 - strength * 0.55 * audio_pulse * (1.0 - scan);

    // Subtle RGB phosphor mask
    let subpixel = sin(uv.x * u.resolution.x * 3.14159265);
    let mask = vec3<f32>(
        1.0 + 0.06 * strength * subpixel,
        1.0 - 0.04 * strength * subpixel,
        1.0 + 0.06 * strength * (-subpixel),
    );
    let flicker = 1.0 - 0.04 * strength * u.bass * sin(u.time * 37.0);
    return vec4<f32>(clamp(base.rgb * dark * mask * flicker, vec3<f32>(0.0), vec3<f32>(1.0)), base.a);
}

fn effect_glitch(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let energy = strength * (0.4 + 0.95 * u.bass + 0.35 * u.rms);
    let t_step = floor(u.time * 14.0);
    let band_y = floor(uv.y * 24.0);
    let band_noise = hash12(vec2<f32>(band_y, t_step));
    let fine_noise = hash12(vec2<f32>(floor(uv.y * 96.0), t_step + 17.0));

    var displaced_uv = uv;
    let tear_thresh = 1.0 - clamp(energy * 0.48, 0.0, 0.75);
    if band_noise > tear_thresh {
        let shift = (hash11(band_noise * 91.7 + t_step) - 0.5) * 0.14 * energy;
        displaced_uv.x = fract(displaced_uv.x + shift);
    }
    if fine_noise > 0.92 - 0.25 * energy {
        displaced_uv.x = fract(displaced_uv.x + (fine_noise - 0.5) * 0.06 * energy);
    }

    let rgb_split = (0.004 + 0.018 * energy) * (0.5 + 0.5 * sin(u.time * 23.0 + uv.y * 20.0));
    let r = sample_clamped(displaced_uv + vec2<f32>(rgb_split, 0.0)).r;
    let g = sample_clamped(displaced_uv).g;
    let b = sample_clamped(displaced_uv - vec2<f32>(rgb_split, 0.0)).b;
    let a = sample_clamped(displaced_uv).a;

    // Occasional digital block flash
    let block_id = floor(uv * vec2<f32>(18.0, 30.0));
    let block_rnd = hash12(block_id + vec2<f32>(t_step * 0.37, t_step * 0.71));
    var col = vec3<f32>(r, g, b);
    if block_rnd > 0.985 - 0.04 * energy {
        col = mix(col, vec3<f32>(col.b, 1.0 - col.r, col.g), 0.55 * clamp(energy, 0.0, 1.0));
    }
    return vec4<f32>(col, a);
}

fn effect_chromatic_aberration(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let center = vec2<f32>(0.5, 0.5);
    let delta = uv - center;
    let dist = length(delta);
    let audio_scale = 0.5 + 1.1 * u.bass + 0.4 * u.rms;
    let offset = delta * dist * 0.045 * strength * audio_scale;

    let r = sample_clamped(uv + offset).r;
    let g = sample_clamped(uv).g;
    let b = sample_clamped(uv - offset).b;
    let a = sample_clamped(uv).a;
    return vec4<f32>(r, g, b, a);
}

fn effect_bloom(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let base = sample_clamped(uv);
    let texel = 1.0 / max(u.resolution, vec2<f32>(1.0));
    let radius = (2.5 + 4.5 * strength) * (0.8 + 0.6 * u.rms);
    let thresh = mix(0.65, 0.25, clamp(strength * 0.6 + u.rms * 0.4, 0.0, 1.0));

    var glow = vec3<f32>(0.0);
    var total_w = 0.0;
    for (var ox: i32 = -2; ox <= 2; ox = ox + 1) {
        for (var oy: i32 = -2; oy <= 2; oy = oy + 1) {
            let offset = vec2<f32>(f32(ox), f32(oy)) * texel * radius;
            let s = sample_clamped(uv + offset).rgb;
            let lum = dot(s, vec3<f32>(0.2126, 0.7152, 0.0722));
            let bright = max(lum - thresh, 0.0) / max(1.0 - thresh, 0.001);
            let w = 1.0 / (1.0 + f32(ox * ox + oy * oy));
            glow += s * bright * w;
            total_w += w;
        }
    }
    glow /= max(total_w, 0.001);
    let boost = strength * (1.1 + 1.2 * u.rms);
    return vec4<f32>(clamp(base.rgb + glow * boost, vec3<f32>(0.0), vec3<f32>(1.0)), base.a);
}

fn effect_crt_curvature(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let centered = uv * 2.0 - 1.0;
    let k = 0.22 * strength * (0.85 + 0.3 * u.bass);
    let r2 = dot(centered, centered);
    let warped = centered * (1.0 + k * r2);
    let curved_uv = warped * 0.5 + 0.5;

    if curved_uv.x < 0.0 || curved_uv.x > 1.0 || curved_uv.y < 0.0 || curved_uv.y > 1.0 {
        return vec4<f32>(0.02, 0.02, 0.03, 1.0);
    }

    let base = sample_clamped(curved_uv);
    // Subtle scanline + vignette inside CRT
    let scan = 0.92 + 0.08 * sin(curved_uv.y * u.resolution.y * 1.5);
    let vig = clamp(1.0 - 0.35 * strength * r2, 0.15, 1.0);
    return vec4<f32>(base.rgb * scan * vig, base.a);
}

fn effect_pixelate(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let audio_scale = 0.7 + 0.8 * u.bass;
    let block_px = max(1.0, (4.0 + 28.0 * strength) * audio_scale);
    let grid = max(u.resolution / block_px, vec2<f32>(1.0));
    let pix_uv = (floor(uv * grid) + 0.5) / grid;
    return sample_clamped(pix_uv);
}

fn effect_film_grain(uv: vec2<f32>, strength: f32) -> vec4<f32> {
    let base = sample_clamped(uv);
    let t = fract(u.time * 29.3);
    let n = hash12(uv * u.resolution + vec2<f32>(t * 1000.0, t * 573.0)) - 0.5;
    let grain_amt = strength * (0.14 + 0.16 * u.rms);
    let centered = uv - 0.5;
    let vig = 1.0 - 0.28 * strength * dot(centered, centered);
    let col = clamp(base.rgb * vig + vec3<f32>(n * grain_amt), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(col, base.a);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let strength = clamp(u.intensity, 0.0, 1.0);
    if u.effect_id == 0u || strength <= 0.001 {
        return sample_clamped(in.uv);
    }

    switch u.effect_id {
        case 1u: { return effect_scanlines(in.uv, strength); }
        case 2u: { return effect_glitch(in.uv, strength); }
        case 3u: { return effect_chromatic_aberration(in.uv, strength); }
        case 4u: { return effect_bloom(in.uv, strength); }
        case 5u: { return effect_crt_curvature(in.uv, strength); }
        case 6u: { return effect_pixelate(in.uv, strength); }
        case 7u: { return effect_film_grain(in.uv, strength); }
        default: { return sample_clamped(in.uv); }
    }
}
