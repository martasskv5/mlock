struct Viewport {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(1) @binding(0) var image_texture: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct VertexInput {
    @builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4<f32>,
    // Radius, border width and opacity.
    @location(1) params: vec4<f32>,
    @location(2) unused: vec4<f32>,
    @location(3) border: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) @interpolate(flat) border: vec4<f32>,
    @location(1) @interpolate(flat) params: vec4<f32>,
    @location(2) @interpolate(flat) half_dims: vec2<f32>,
    @location(3) local: vec2<f32>,
};

@vertex
fn vs_main(v: VertexInput) -> VertexOutput {
    let size = max(viewport.size.xy, vec2<f32>(1.0));
    let half_dims = v.rect.zw * 0.5;
    let corner = vec2<f32>(f32(v.vertex_index & 1u), f32((v.vertex_index >> 1u) & 1u));
    // Expanded by one pixel so analytic anti-aliasing has room to fade out.
    let local = (corner * 2.0 - 1.0) * (half_dims + 1.0);
    let uv = (v.rect.xy + half_dims + local) / size;

    var result: VertexOutput;
    result.clip_position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    result.border = clamp(v.border, vec4<f32>(0.0), vec4<f32>(1.0));
    result.params = v.params;
    result.half_dims = half_dims;
    result.local = local;
    return result;
}

@fragment
fn fs_main(fragment: VertexOutput) -> @location(0) vec4<f32> {
    let half_dims = fragment.half_dims;
    // Has no mipmaps, so nothing depends on the derivatives. The image is premultiplied.
    let uv = fragment.local / max(half_dims, vec2<f32>(0.001)) * 0.5 + 0.5;
    let image = textureSampleLevel(image_texture, image_sampler, uv, 0.0);

    let radius = fragment.params.x;
    let q = abs(fragment.local) - half_dims + radius;
    let d = min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0))) - radius;
    let outer = clamp(0.5 - d, 0.0, 1.0);
    let inner = clamp(0.5 - d - fragment.params.y, 0.0, 1.0);
    let border = vec4<f32>(fragment.border.rgb, 1.0) * fragment.border.a;
    let color = image * inner + border * (outer - inner);
    return color * clamp(fragment.params.z, 0.0, 1.0);
}
