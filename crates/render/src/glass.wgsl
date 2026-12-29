struct Viewport {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(1) @binding(0) var blur_texture: texture_2d<f32>;
@group(1) @binding(1) var blur_sampler: sampler;
@group(2) @binding(0) var mask_texture: texture_2d<f32>;
@group(2) @binding(1) var mask_sampler: sampler;

const GAIN: f32 = 2.0;
const SATURATION: f32 = 2.0;
const SHADOW_SAMPLES: i32 = 48;

struct VertexInput {
    @builtin(vertex_index) vertex_index: u32,
    // Where the text is in the mask.
    @location(0) rect: vec4<f32>,
    // The point it scales around, and how far it is moved.
    @location(1) pivot: vec4<f32>,
    @location(2) tint: vec4<f32>,
    // Scale, opacity and channel of the mask.
    @location(3) params: vec4<f32>,
    @location(4) shadow_color: vec4<f32>,
    // Its offset, and how far it spreads.
    @location(5) shadow: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) mask_uv: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) tint: vec4<f32>,
    @location(3) @interpolate(flat) params: vec4<f32>,
    @location(4) @interpolate(flat) shadow_color: vec4<f32>,
    @location(5) @interpolate(flat) shadow: vec4<f32>,
    // Left, top, right and bottom of the text in the mask.
    @location(6) @interpolate(flat) bounds: vec4<f32>,
};

@vertex
fn vs_main(v: VertexInput) -> VertexOutput {
    let size = max(viewport.size.xy, vec2<f32>(1.0));
    let corner = vec2<f32>(f32(v.vertex_index & 1u), f32((v.vertex_index >> 1u) & 1u));
    // Room for the shadow on all sides.
    var room = vec2<f32>(0.0);
    if (v.shadow_color.a > 0.0) {
        room = abs(v.shadow.xy) + v.shadow.z * 1.5;
    }
    let source = v.rect.xy - room + corner * (v.rect.zw + 2.0 * room);
    let pixel = v.pivot.xy + v.pivot.zw + (source - v.pivot.xy) * v.params.x;
    let uv = pixel / size;

    var result: VertexOutput;
    result.clip_position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    result.mask_uv = source / size;
    result.uv = uv;
    result.tint = clamp(v.tint, vec4<f32>(0.0), vec4<f32>(1.0));
    result.params = v.params;
    result.shadow_color = v.shadow_color;
    result.shadow = v.shadow;
    result.bounds = vec4<f32>(v.rect.xy, v.rect.xy + v.rect.zw) / size.xyxy;
    return result;
}

fn coverage(uv: vec2<f32>, bounds: vec4<f32>, channel: f32) -> f32 {
    // Another text may have the same channel.
    if (any(uv < bounds.xy) || any(uv > bounds.zw)) {
        return 0.0;
    }
    let mask = textureSampleLevel(mask_texture, mask_sampler, uv, 0.0);
    return mask[u32(channel)];
}

// Blurs the mask with samples on a spiral, as dense as a Gaussian.
fn shadow_at(fragment: VertexOutput, size: vec2<f32>) -> f32 {
    let center = fragment.mask_uv - fragment.shadow.xy / size;
    var sum = 0.0;
    for (var i = 0; i < SHADOW_SAMPLES; i = i + 1) {
        let rank = (f32(i) + 0.5) / f32(SHADOW_SAMPLES);
        let distance = fragment.shadow.z / 2.0 * sqrt(-2.0 * log(1.0 - rank));
        // The golden angle.
        let angle = f32(i) * 2.399963;
        let offset = vec2<f32>(cos(angle), sin(angle)) * distance;
        sum += coverage(center + offset / size, fragment.bounds, fragment.params.z);
    }
    return sum / f32(SHADOW_SAMPLES);
}

@fragment
fn fs_main(fragment: VertexOutput) -> @location(0) vec4<f32> {
    let channel = fragment.params.z;
    let size = vec2<f32>(textureDimensions(mask_texture));
    var covered = 0.0;
    if (fragment.params.x >= 0.99) {
        covered = coverage(fragment.mask_uv, fragment.bounds, channel);
    } else {
        // Shrunk text needs all mask pixels below this one, or its edges flicker.
        let footprint = 1.0 / max(fragment.params.x, 0.02) / size;
        for (var y = 0; y < 4; y = y + 1) {
            for (var x = 0; x < 4; x = x + 1) {
                let offset = (vec2<f32>(f32(x), f32(y)) - 1.5) / 4.0;
                covered += coverage(fragment.mask_uv + offset * footprint, fragment.bounds, channel) / 16.0;
            }
        }
    }
    let blurred = textureSampleLevel(blur_texture, blur_sampler, fragment.uv, 0.0).rgb;
    // Glass gathers light, and colours show up more on it than grey does.
    let grey = dot(blurred, vec3<f32>(0.2126, 0.7152, 0.0722));
    let bright = max(mix(vec3<f32>(grey), blurred, SATURATION) * GAIN, vec3<f32>(0.0));
    // Levels off towards white.
    let light = bright / pow(1.0 + pow(bright, vec3<f32>(4.0)), vec3<f32>(0.25));
    let body = mix(light, fragment.tint.rgb, fragment.tint.a);
    var color = vec4<f32>(body, 1.0) * covered;
    if (fragment.shadow_color.a > 0.0 && covered < 1.0) {
        let shadow = shadow_at(fragment, size) * fragment.shadow_color.a * (1.0 - covered);
        color += vec4<f32>(fragment.shadow_color.rgb, 1.0) * shadow;
    }
    return color * clamp(fragment.params.y, 0.0, 1.0);
}
