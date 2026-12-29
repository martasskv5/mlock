struct Viewport {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(1) @binding(0) var blur_texture: texture_2d<f32>;
@group(1) @binding(1) var blur_sampler: sampler;
@group(2) @binding(0) var mask_texture: texture_2d<f32>;
@group(2) @binding(1) var mask_sampler: sampler;

const GAIN: f32 = 3.0;
// Width of the shining edge, as a part of the screen's height.
const RIM: f32 = 0.0015;

struct VertexInput {
    @builtin(vertex_index) vertex_index: u32,
    // Where the text is in the mask.
    @location(0) rect: vec4<f32>,
    // The point it scales around, and how far it is moved.
    @location(1) pivot: vec4<f32>,
    @location(2) tint: vec4<f32>,
    // Scale, opacity and channel of the mask.
    @location(3) params: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) mask_uv: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) tint: vec4<f32>,
    @location(3) @interpolate(flat) params: vec4<f32>,
};

@vertex
fn vs_main(v: VertexInput) -> VertexOutput {
    let size = max(viewport.size.xy, vec2<f32>(1.0));
    let corner = vec2<f32>(f32(v.vertex_index & 1u), f32((v.vertex_index >> 1u) & 1u));
    let source = v.rect.xy + corner * v.rect.zw;
    let pixel = v.pivot.xy + v.pivot.zw + (source - v.pivot.xy) * v.params.x;
    let uv = pixel / size;

    var result: VertexOutput;
    result.clip_position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    result.mask_uv = source / size;
    result.uv = uv;
    result.tint = clamp(v.tint, vec4<f32>(0.0), vec4<f32>(1.0));
    result.params = v.params;
    return result;
}

fn coverage(uv: vec2<f32>, channel: f32) -> f32 {
    let mask = textureSampleLevel(mask_texture, mask_sampler, uv, 0.0);
    return mask[u32(channel)];
}

@fragment
fn fs_main(fragment: VertexOutput) -> @location(0) vec4<f32> {
    let channel = fragment.params.z;
    let size = vec2<f32>(textureDimensions(mask_texture));
    var covered = 0.0;
    if (fragment.params.x >= 0.99) {
        covered = coverage(fragment.mask_uv, channel);
    } else {
        // Shrunk text needs all mask pixels below this one, or its edges flicker.
        let footprint = 1.0 / max(fragment.params.x, 0.02) / size;
        for (var y = 0; y < 4; y = y + 1) {
            for (var x = 0; x < 4; x = x + 1) {
                let offset = (vec2<f32>(f32(x), f32(y)) - 1.5) / 4.0;
                covered += coverage(fragment.mask_uv + offset * footprint, channel) / 16.0;
            }
        }
    }
    let blurred = textureSampleLevel(blur_texture, blur_sampler, fragment.uv, 0.0).rgb;
    // Glass gathers light: this lifts dark colours, and the differences between them, the most.
    let light = 1.0 - pow(1.0 - clamp(blurred, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(GAIN));
    let body = mix(light, fragment.tint.rgb, fragment.tint.a);
    // The edges that face the light, at the top left, shine.
    let toward_light = vec2<f32>(-0.7, -1.0) * RIM * size.y / max(fragment.params.x, 0.02);
    let beyond = coverage(fragment.mask_uv + toward_light / size, channel);
    let rim = (1.0 - beyond) * (1.0 - fragment.tint.a);
    let alpha = covered * clamp(fragment.params.y, 0.0, 1.0);
    return vec4<f32>(mix(body, vec3<f32>(1.0), rim) * alpha, alpha);
}
