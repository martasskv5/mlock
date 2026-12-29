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

/// Parses and validates a shader without touching the GPU.
pub fn check(source: &str) -> Result<(), String> {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let source = format!("{PRELUDE}\n{source}");
    let module = wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
    Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .map_err(|e| e.emit_to_string(&source))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    use wgpu::naga::{ScalarKind, TypeInner, VectorSize};

    use super::*;

    const PRESETS: [&str; 3] = ["aurora", "waves", "starfield"];

    #[test]
    fn presets_parse_and_validate_with_background_signature() {
        for name in PRESETS {
            let source = preset(name).unwrap_or_else(|| panic!("missing preset {name}"));
            let full = format!("{PRELUDE}{source}");
            let module = wgpu::naga::front::wgsl::parse_str(&full)
                .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(&full)));
            let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
            validator
                .validate(&module)
                .unwrap_or_else(|error| panic!("{name}: {error:?}"));

            let function = module
                .functions
                .iter()
                .map(|(_, function)| function)
                .find(|function| function.name.as_deref() == Some("background"))
                .unwrap_or_else(|| panic!("{name}: background function is missing"));
            assert_eq!(function.arguments.len(), 1, "{name}: argument count");
            let argument = &function.arguments[0];
            assert!(
                matches!(
                    module.types[argument.ty].inner,
                    TypeInner::Vector {
                        size: VectorSize::Bi,
                        scalar,
                    } if scalar.kind == ScalarKind::Float && scalar.width == 4
                ),
                "{name}: background argument must be vec2<f32>"
            );
            let result = function
                .result
                .as_ref()
                .unwrap_or_else(|| panic!("{name}: background has no result"));
            assert!(
                matches!(
                    module.types[result.ty].inner,
                    TypeInner::Vector {
                        size: VectorSize::Tri,
                        scalar,
                    } if scalar.kind == ScalarKind::Float && scalar.width == 4
                ),
                "{name}: background result must be vec3<f32>"
            );
        }
    }

    #[test]
    fn unknown_preset_is_none() {
        assert!(preset("nope").is_none());
    }

    #[test]
    fn check_accepts_presets_and_rejects_errors() {
        assert_eq!(check(preset("waves").unwrap()), Ok(()));
        assert!(check("fn background(").is_err());
        assert!(check("fn background(p: vec2<f32>) -> vec3<f32> { return 1; }").is_err());
    }
}
