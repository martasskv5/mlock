//! Built-in background shaders.
//!
//! A shader is WGSL that defines
//!
//! ```wgsl
//! fn background(position: vec2<f32>) -> vec3<f32>
//! ```
//!
//! `position` is the pixel, origin top-left; the result is an sRGB colour. [`PRELUDE`] is put in
//! front of it and provides `u.u_resolution`, `u.u_time` and `u.u_typing_energy`.

pub const PRELUDE: &str = "\
struct Uniforms {
    u_resolution: vec2<f32>,
    u_time: f32,
    u_typing_energy: f32,
    base: vec3<f32>,
    dim: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
";

/// Returns the source of a built-in shader.
pub fn preset(name: &str) -> Option<&'static str> {
    match name {
        "aurora" => Some(include_str!("shaders/aurora.wgsl")),
        "waves" => Some(include_str!("shaders/waves.wgsl")),
        "starfield" => Some(include_str!("shaders/starfield.wgsl")),
        _ => None,
    }
}
