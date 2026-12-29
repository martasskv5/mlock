@group(0) @binding(1) var video_sampler: sampler;
@group(0) @binding(2) var luma: texture_2d<f32>;
@group(0) @binding(3) var blue: texture_2d<f32>;
@group(0) @binding(4) var red: texture_2d<f32>;

@vertex
fn mlock_video_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(positions[index], 0.0, 1.0);
}

@fragment
fn mlock_video_fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    // Covers the output, cropped around the centre like an image.
    let output_size = max(u.u_resolution, vec2<f32>(1.0, 1.0));
    let video_size = vec2<f32>(textureDimensions(luma));
    let scale = max(output_size.x / video_size.x, output_size.y / video_size.y);
    let uv = (position.xy - output_size * 0.5) / scale / video_size + vec2<f32>(0.5, 0.5);
    // Black is 16 and white 235 of 255; colours are 128 plus or minus 112.
    let y = (textureSample(luma, video_sampler, uv).r * 255.0 - 16.0) / 219.0;
    let cb = (textureSample(blue, video_sampler, uv).r * 255.0 - 128.0) / 224.0;
    let cr = (textureSample(red, video_sampler, uv).r * 255.0 - 128.0) / 224.0;
    let colour = vec3<f32>(y + 1.5748 * cr, y - 0.1873 * cb - 0.4681 * cr, y + 1.8556 * cb);
    return vec4<f32>(mix(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0)), u.base, u.dim), 1.0);
}
