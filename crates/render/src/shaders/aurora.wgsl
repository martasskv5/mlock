const TAU: f32 = 6.2831853;

fn hash21(p: vec2<f32>) -> f32 {
    let q = vec2<i32>(i32(floor(p.x)), i32(floor(p.y)));
    var h = bitcast<u32>(q.x) * 374761393u + bitcast<u32>(q.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h & 0x00FFFFFFu) / 16777215.0;
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    let a = vnoise(p);
    let b = vnoise(p * 2.03 + vec2<f32>(1.7, 9.2));
    let c = vnoise(p * 4.11 + vec2<f32>(8.3, 2.8));
    return (a + 0.5 * b + 0.25 * c) / 1.75;
}

fn curtain(p: vec2<f32>, t: f32, orbit: f32, seed: vec2<f32>) -> f32 {
    let warp = fbm(p * vec2<f32>(1.5, 1.2) + seed + vec2<f32>(t, t * 0.25)) - 0.5;
    let x = p.x + warp * 0.55;
    let fold = sin(x * 6.5 + seed.x + orbit);
    let sheet = smoothstep(0.05, 0.95, fold * 0.5 + 0.5);
    let fine = vnoise(vec2<f32>(x * 4.2 + t * 0.5 + seed.y, p.y * 0.7 - t * 0.4));
    return sheet * (0.35 + 0.65 * fine);
}

fn background(position: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(u.u_resolution.x, u.u_resolution.y);
    let short = min(size.x, size.y);
    let p = (position - size * 0.5) / short;
    let v = position.y / size.y;
    let t = u.u_time * 0.008;
    let orbit = fract(u.u_time * 0.013) * TAU;

    let sky = mix(
        vec3<f32>(0.008, 0.014, 0.040),
        vec3<f32>(0.016, 0.030, 0.068),
        smoothstep(0.0, 1.0, v),
    );
    let haze = fbm(p * vec2<f32>(1.2, 2.4) + vec2<f32>(t * 0.5, t * 0.2));
    let fade = 1.0 - smoothstep(0.15, 0.92, v);

    let c1 = curtain(p + vec2<f32>(-0.18, -0.04), t, orbit, vec2<f32>(0.0, 1.3));
    let c2 = curtain(
        p + vec2<f32>(0.12, -0.11),
        t * 1.15,
        orbit * 2.0,
        vec2<f32>(5.7, 2.1),
    );
    let c3 = curtain(
        p + vec2<f32>(0.02, 0.07),
        t * 0.85,
        orbit * 3.0,
        vec2<f32>(11.3, 7.9),
    );

    var color = sky;
    color += vec3<f32>(0.06, 0.48, 0.44) * c1 * fade * 0.95;
    color += vec3<f32>(0.12, 0.52, 0.22) * c2 * fade * 0.65;
    color += vec3<f32>(0.34, 0.16, 0.56) * c3 * fade * 0.70;
    color += vec3<f32>(0.015, 0.035, 0.045) * haze;

    let energy = clamp(u.u_typing_energy, 0.0, 1.0);
    color *= 1.0 + 0.24 * energy;

    let dither = (hash21(position) - 0.5) * (1.0 / 255.0);
    return clamp(color + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
}
