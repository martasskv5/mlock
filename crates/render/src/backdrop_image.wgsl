@group(0) @binding(1) var wallpaper_texture: texture_2d<f32>;
@group(0) @binding(2) var wallpaper_sampler: sampler;

struct MlockImageVertexOutput {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn mlock_image_vertex(@builtin(vertex_index) vertex_index: u32) -> MlockImageVertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var output: MlockImageVertexOutput;
    output.position = vec4<f32>(positions[vertex_index], 0.0, 1.0);
    return output;
}

@fragment
fn mlock_image_fragment(input: MlockImageVertexOutput) -> @location(0) vec4<f32> {
    let output_size = max(u.u_resolution, vec2<f32>(1.0, 1.0));
    let texture_size = vec2<f32>(textureDimensions(wallpaper_texture));
    let scale = max(output_size.x / texture_size.x, output_size.y / texture_size.y);
    let centred = (input.position.xy - output_size * 0.5) / scale;
    let uv = centred / texture_size + vec2<f32>(0.5, 0.5);
    let colour = textureSample(wallpaper_texture, wallpaper_sampler, uv).rgb;
    return vec4<f32>(mix(colour, u.base, u.dim), 1.0);
}
