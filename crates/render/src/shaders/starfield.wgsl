const TAU: f32 = 6.2831853;

fn hash_u32(v: u32) -> u32 {
    var h = v;
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return h;
}

fn hash2(cell: vec2<u32>, seed: u32) -> vec2<f32> {
    let hx = hash_u32(cell.x + cell.y * 4099u + seed * 8191u);
    let hy = hash_u32(cell.x * 2654435761u + cell.y * 40503u + seed * 17u);
    return vec2<f32>(f32(hx & 0xFFFFu) / 65535.0, f32(hy & 0xFFFFu) / 65535.0);
}

fn hash1(cell: vec2<u32>, seed: u32) -> f32 {
    let h = hash_u32((cell.x * 73856093u) ^ (cell.y * 19349663u) ^ (seed * 83492791u));
    return f32(h & 0x00FFFFFFu) / 16777215.0;
}

fn dither(position: vec2<f32>) -> f32 {
    let q = vec2<i32>(i32(floor(position.x)), i32(floor(position.y)));
    let h = hash_u32(
        (bitcast<u32>(q.x) * 73856093u) ^ (bitcast<u32>(q.y) * 19349663u),
    );
    return (f32(h & 0xFFFFu) / 65535.0 - 0.5) * (1.0 / 255.0);
}

fn layer(
    p: vec2<f32>,
    time: f32,
    grid: f32,
    speed: f32,
    seed: u32,
    radius: f32,
    tint: vec3<f32>,
) -> vec3<f32> {
    let q = p * grid + vec2<f32>(time * speed, time * speed * 0.07);
    let cell_i = vec2<i32>(i32(floor(q.x)), i32(floor(q.y)));
    let local = fract(q);
    let cell = vec2<u32>(u32(cell_i.x & 511), u32(cell_i.y & 511));

    var result = vec3<f32>(0.0);
    if (hash1(cell, seed + 101u) < 0.35) {
        let star = vec2<f32>(0.2, 0.2) + hash2(cell, seed) * 0.6;
        let d = length(local - star);
        let core = 1.0 - smoothstep(0.0, radius, d);
        let halo = 1.0 - smoothstep(0.0, radius * 2.4, d);
        let shape = core * core + halo * 0.16;
        let h = hash1(cell, seed + 7u);
        let cycles = 1.0 + floor(hash1(cell, seed + 13u) * 2.0);
        let twinkle = 0.70 + 0.30 * sin(h * TAU + fract(time * 0.07) * TAU * cycles);
        result = tint * shape * (0.45 + 0.55 * h) * twinkle;
    }
    return result;
}

fn background(position: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(u.u_resolution.x, u.u_resolution.y);
    let p = (position - size * 0.5) / min(size.x, size.y);
    let v = position.y / size.y;
    let energy = clamp(u.u_typing_energy, 0.0, 1.0);

    var color = mix(
        vec3<f32>(0.006, 0.009, 0.020),
        vec3<f32>(0.012, 0.020, 0.042),
        smoothstep(0.0, 1.0, v),
    );

    let time = u.u_time;
    let far = layer(p, time, 18.0, 0.006, 11u, 0.030, vec3<f32>(0.55, 0.68, 0.95));
    let mid = layer(p, time, 11.0, 0.013, 23u, 0.038, vec3<f32>(0.72, 0.82, 1.0));
    let near = layer(p, time, 6.5, 0.024, 37u, 0.050, vec3<f32>(0.90, 0.94, 1.0));
    color += far * 0.45 + mid * 0.75 + near;

    color *= 1.0 + 0.24 * energy;
    return clamp(color + vec3<f32>(dither(position)), vec3<f32>(0.0), vec3<f32>(1.0));
}
