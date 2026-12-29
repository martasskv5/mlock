struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var source_texture: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vertex_index];
    var output: VertexOutput;
    output.position = vec4<f32>(p, 0.0, 1.0);
    output.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return output;
}

@fragment
fn fs_downsample(input: VertexOutput) -> @location(0) vec4<f32> {
    let dims = max(vec2<f32>(textureDimensions(source_texture)), vec2<f32>(1.0));
    let texel = 1.0 / dims;
    let uv = input.uv;
    let sum = textureSampleLevel(source_texture, source_sampler, uv + vec2<f32>(-1.0, -1.0) * texel, 0.0)
        + textureSampleLevel(source_texture, source_sampler, uv + vec2<f32>(1.0, -1.0) * texel, 0.0)
        + textureSampleLevel(source_texture, source_sampler, uv + vec2<f32>(-1.0, 1.0) * texel, 0.0)
        + textureSampleLevel(source_texture, source_sampler, uv + vec2<f32>(1.0, 1.0) * texel, 0.0);
    return sum * 0.25;
}

fn gaussian(uv: vec2<f32>, direction: vec2<f32>) -> vec4<f32> {
    let dims = max(vec2<f32>(textureDimensions(source_texture)), vec2<f32>(1.0));
    let radius = clamp(round(dims.y / 45.0), 1.0, 64.0);
    let sigma = max(radius * 0.5, 0.5);
    let step = direction / dims;
    let r = i32(radius);

    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -r; i <= r; i = i + 1) {
        let fi = f32(i);
        let weight = exp(-0.5 * fi * fi / (sigma * sigma));
        sum += textureSampleLevel(source_texture, source_sampler, uv + step * fi, 0.0) * weight;
        total += weight;
    }
    return sum / total;
}

@fragment
fn fs_horizontal(input: VertexOutput) -> @location(0) vec4<f32> {
    return gaussian(input.uv, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_vertical(input: VertexOutput) -> @location(0) vec4<f32> {
    return gaussian(input.uv, vec2<f32>(0.0, 1.0));
}
