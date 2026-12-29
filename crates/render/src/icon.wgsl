struct Viewport {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;

struct VertexInput {
    @builtin(vertex_index) vertex_index: u32,
    @location(0) geometry: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) params: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) @interpolate(flat) kind: f32,
    @location(2) @interpolate(flat) half_size: f32,
    @location(3) local: vec2<f32>,
};

@vertex
fn vs_main(v: VertexInput) -> VertexOutput {
    let size = max(viewport.size.xy, vec2<f32>(1.0, 1.0));
    let half_size = max(v.geometry.z * 0.5, 0.0);
    let rotation = v.geometry.w;
    let c = cos(rotation);
    let s = sin(rotation);

    let corner = vec2<f32>(
        f32(v.vertex_index & 1u),
        f32((v.vertex_index >> 1u) & 1u),
    );
    // Expand by one pixel so analytic anti-aliasing has room to fade out.
    let local = (corner * 2.0 - vec2<f32>(1.0, 1.0)) * (half_size + vec2<f32>(1.0, 1.0));
    let pixel = v.geometry.xy + vec2<f32>(
        c * local.x - s * local.y,
        s * local.x + c * local.y,
    );

    let clip = vec2<f32>(
        pixel.x / size.x * 2.0 - 1.0,
        1.0 - pixel.y / size.y * 2.0,
    );

    var result: VertexOutput;
    result.clip_position = vec4<f32>(clip, 0.0, 1.0);
    result.color = v.color;
    result.kind = v.params.x;
    result.half_size = half_size;
    result.local = local;
    return result;
}

fn rounded_box_distance(p: vec2<f32>, half_dims: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half_dims + vec2<f32>(radius);
    return min(max(q.x, q.y), 0.0)
        + length(max(q, vec2<f32>(0.0, 0.0)))
        - radius;
}

fn gear_distance(p: vec2<f32>) -> f32 {
    let radius = length(p);
    let sector = 0.7853981633974483;
    let snapped = round(atan2(p.y, p.x) / sector) * sector;
    let c = cos(snapped);
    let s = sin(snapped);
    let local = vec2<f32>(c * p.x + s * p.y, -s * p.x + c * p.y);

    let tooth = rounded_box_distance(
        local - vec2<f32>(0.74, 0.0),
        vec2<f32>(0.20, 0.15),
        0.06,
    );
    let body = radius - 0.66;
    let outer = min(body, tooth);
    return max(outer, 0.27 - radius);
}

fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

fn check_distance(p: vec2<f32>) -> f32 {
    let a = vec2<f32>(-0.68, 0.02);
    let b = vec2<f32>(-0.20, 0.50);
    let c = vec2<f32>(0.72, -0.50);
    return min(segment_distance(p, a, b), segment_distance(p, b, c)) - 0.145;
}

fn lock_distance(p: vec2<f32>) -> f32 {
    let body = abs(rounded_box_distance(
        p - vec2<f32>(0.0, 0.32),
        vec2<f32>(0.56, 0.46),
        0.18,
    )) - 0.09;
    // The arc and, below its centre, the two legs.
    let q = p - vec2<f32>(0.0, -0.48);
    let arc = length(vec2<f32>(q.x, min(q.y, 0.0))) - 0.34;
    let shackle = max(abs(arc) - 0.09, q.y - 0.34);
    let keyhole = length(p - vec2<f32>(0.0, 0.32)) - 0.13;
    return min(min(body, shackle), keyhole);
}

// Points to the right, from `left` to `tip`, and is twice `half_height` high at the left.
fn triangle_distance(p: vec2<f32>, left: f32, tip: f32, half_height: f32) -> f32 {
    let rounding = 0.08;
    let a = vec2<f32>(left + rounding, half_height - rounding * 1.6);
    let b = vec2<f32>(tip - rounding * 2.0, 0.0);
    let q = vec2<f32>(p.x, abs(p.y));
    let edge = min(
        segment_distance(q, a, b),
        segment_distance(q, a, vec2<f32>(a.x, 0.0)),
    );
    let outward = normalize(vec2<f32>(a.y, b.x - a.x));
    let is_inside = q.x > a.x && dot(q - a, outward) < 0.0;
    return select(edge, -edge, is_inside) - rounding;
}

fn pause_distance(p: vec2<f32>) -> f32 {
    return rounded_box_distance(vec2<f32>(abs(p.x) - 0.36, p.y), vec2<f32>(0.18, 0.7), 0.07);
}

fn next_distance(p: vec2<f32>) -> f32 {
    let bar = rounded_box_distance(p - vec2<f32>(0.6, 0.0), vec2<f32>(0.11, 0.62), 0.07);
    return min(triangle_distance(p, -0.72, 0.5, 0.62), bar);
}

fn note_distance(p: vec2<f32>) -> f32 {
    let heads = min(
        length(p - vec2<f32>(-0.46, 0.6)) - 0.27,
        length(p - vec2<f32>(0.44, 0.44)) - 0.27,
    );
    let stems = min(
        segment_distance(p, vec2<f32>(-0.27, 0.6), vec2<f32>(-0.27, -0.55)),
        segment_distance(p, vec2<f32>(0.63, 0.44), vec2<f32>(0.63, -0.71)),
    ) - 0.08;
    let beam = segment_distance(p, vec2<f32>(-0.23, -0.5), vec2<f32>(0.59, -0.66)) - 0.12;
    return min(heads, min(stems, beam));
}

@fragment
fn fs_main(fragment: VertexOutput) -> @location(0) vec4<f32> {
    if (fragment.half_size <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let p = fragment.local / fragment.half_size;
    var distance = 1.0;
    switch u32(fragment.kind + 0.5) {
        case 0u: { distance = gear_distance(p); }
        case 1u: { distance = check_distance(p); }
        case 2u: { distance = lock_distance(p); }
        case 3u: { distance = next_distance(vec2<f32>(-p.x, p.y)); }
        case 4u: { distance = triangle_distance(p, -0.5, 0.75, 0.7); }
        case 5u: { distance = pause_distance(p); }
        case 6u: { distance = next_distance(p); }
        default: { distance = note_distance(p); }
    }
    let coverage = clamp(0.5 - distance * fragment.half_size, 0.0, 1.0);

    let alpha = clamp(fragment.color.a, 0.0, 1.0) * coverage;
    let rgb = clamp(fragment.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb * alpha, alpha);
}
