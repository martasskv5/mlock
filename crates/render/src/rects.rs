use mlock_core::{Color, RectShape};

/// One rounded rectangle instance, laid out to match `rect.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct RectInstance {
    pub rect: [f32; 4],
    pub params: [f32; 4],
    pub fill: [f32; 4],
    pub border: [f32; 4],
}

pub(crate) const RECT_ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Float32x4,
];

impl RectInstance {
    pub(crate) fn from_shape(shape: &RectShape) -> Self {
        let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
        let width = finite(shape.width).max(0.0);
        let height = finite(shape.height).max(0.0);
        let max_radius = width.min(height) * 0.5;
        let radius = finite(shape.radius).clamp(0.0, max_radius);
        let border_width = finite(shape.border_width).max(0.0);

        Self {
            rect: [finite(shape.x), finite(shape.y), width, height],
            params: [radius, border_width, 0.0, 0.0],
            fill: color_array(shape.fill),
            border: color_array(shape.border),
        }
    }
}

fn color_array(color: Color) -> [f32; 4] {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    [
        finite(color.r),
        finite(color.g),
        finite(color.b),
        finite(color.a),
    ]
}
