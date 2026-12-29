const TAU: f32 = 6.2831853;

fn hash21(p: vec2<f32>) -> f32 {
    let q = vec2<i32>(i32(floor(p.x)), i32(floor(p.y)));
    var h = bitcast<u32>(q.x) * 374761393u + bitcast<u32>(q.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h & 0x00FFFFFFu) / 16777215.0;
}

fn wave_top(x: f32, base: f32, amp: f32, freq: f32, phase: f32) -> f32 {
    return base + amp * sin(x * freq + phase)
        + amp * 0.35 * sin(x * freq * 2.3 - phase * 2.0 + 0.5);
}

fn background(position: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(u.u_resolution.x, u.u_resolution.y);
    let short = min(size.x, size.y);
    let p = (position - size * 0.5) / short;
    let v = position.y / size.y;
    let half_h = 0.5 * size.y / short;
    let energy = clamp(u.u_typing_energy, 0.0, 1.0);

    let sky = mix(
        vec3<f32>(0.012, 0.020, 0.042),
        vec3<f32>(0.020, 0.045, 0.105),
        smoothstep(0.0, 1.0, v),
    );
    let deep = vec3<f32>(0.035, 0.095, 0.24);
    let lavender = vec3<f32>(0.30, 0.25, 0.58);
    var color = sky;

    for (var i: u32 = 0u; i < 5u; i = i + 1u) {
        let k = f32(i) / 4.0;
        let base = half_h * (0.03 + k * 0.88);
        let amp = (0.028 + 0.012 * k) * (1.0 + 0.25 * energy);
        let freq = 4.2 + k * 1.8 + f32(i & 1u) * 0.7;
        let phase = fract(u.u_time * (0.021 + f32(i) * 0.0047)) * TAU + f32(i) * 1.9;
        let top = wave_top(p.x, base, amp, freq, phase);
        let mask = smoothstep(top - 0.005, top + 0.005, p.y);
        let band = mix(deep, lavender, 0.15 + 0.75 * k);
        let alpha = mask * (0.30 + 0.12 * k);
        color = mix(color, band, alpha);
        let crest = exp(-max(p.y - top, 0.0) * 140.0) * mask * 0.35;
        color += vec3<f32>(0.10, 0.16, 0.30) * crest;
    }

    color += vec3<f32>(0.012, 0.022, 0.045) * smoothstep(0.5, 1.0, v);
    color *= 1.0 + 0.20 * energy;

    let dither = (hash21(position) - 0.5) * (1.0 / 255.0);
    return clamp(color + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
}
