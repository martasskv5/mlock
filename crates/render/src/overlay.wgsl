struct Viewport {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(1) @binding(0) var blur_texture: texture_2d<f32>;
@group(1) @binding(1) var blur_sampler: sampler;

struct VertexInput {
    @builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4<f32>,
    @location(1) params: vec4<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) border: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) @interpolate(flat) fill: vec4<f32>,
    @location(1) @interpolate(flat) border: vec4<f32>,
    @location(2) @interpolate(flat) params: vec4<f32>,
    @location(3) @interpolate(flat) opacity: f32,
    @location(4) local: vec2<f32>,
    @location(5) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VertexInput) -> VertexOutput {
    let size = max(viewport.size.xy, vec2<f32>(1.0, 1.0));
    let dims = max(v.rect.zw, vec2<f32>(0.0, 0.0));
    let half_dims = dims * 0.5;
    let center = v.rect.xy + half_dims;

    let corner = vec2<f32>(
        f32(v.vertex_index & 1u),
        f32((v.vertex_index >> 1u) & 1u),
    );
    let expanded = half_dims + vec2<f32>(1.0, 1.0);
    let pixel = center + (corner * 2.0 - vec2<f32>(1.0, 1.0)) * expanded;

    let clip = vec2<f32>(
        pixel.x / size.x * 2.0 - 1.0,
        1.0 - pixel.y / size.y * 2.0,
    );

    let max_radius = min(half_dims.x, half_dims.y);
    var result: VertexOutput;
    result.clip_position = vec4<f32>(clip, 0.0, 1.0);
    result.fill = v.fill;
    result.border = v.border;
    result.params = vec4<f32>(
        half_dims.x,
        half_dims.y,
        clamp(v.params.x, 0.0, max_radius),
        max(v.params.y, 0.0),
    );
    result.opacity = clamp(v.params.z, 0.0, 1.0);
    result.local = pixel - center;
    result.uv = pixel / size;
    return result;
}

fn rounded_box_distance(p: vec2<f32>, half_dims: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half_dims + vec2<f32>(radius);
    return min(max(q.x, q.y), 0.0)
        + length(max(q, vec2<f32>(0.0, 0.0)))
        - radius;
}

@fragment
fn fs_main(fragment: VertexOutput) -> @location(0) vec4<f32> {
    let half_dims = fragment.params.xy;
    let opacity = fragment.opacity;
    if (half_dims.x <= 0.0 || half_dims.y <= 0.0 || opacity <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let radius = fragment.params.z;
    let border_width = fragment.params.w;
    let d = rounded_box_distance(fragment.local, half_dims, radius);

    let outer_coverage = clamp(0.5 - d, 0.0, 1.0);
    var inner_coverage = outer_coverage;
    var border_coverage = 0.0;
    if (border_width > 0.0) {
        let inner_distance = d + border_width;
        inner_coverage = clamp(0.5 - inner_distance, 0.0, 1.0);
        border_coverage = max(outer_coverage - inner_coverage, 0.0);
    }

    let blurred = clamp(
        textureSampleLevel(blur_texture, blur_sampler, fragment.uv, 0.0).rgb,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let fill_rgb = clamp(fragment.fill.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let tint = clamp(fragment.fill.a, 0.0, 1.0);
    let panel_rgb = mix(blurred, fill_rgb, tint);
    let border_rgb = clamp(fragment.border.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let border_alpha = clamp(fragment.border.a, 0.0, 1.0);

    // The border is translucent, so the panel continues below it.
    let border_share = border_coverage / max(outer_coverage, 0.0001) * border_alpha;
    let alpha = outer_coverage * opacity;
    return vec4<f32>(mix(panel_rgb, border_rgb, border_share) * alpha, alpha);
}
