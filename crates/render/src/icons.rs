use mlock_core::{Color, Icon, IconKind};

/// One icon instance, laid out to match `icon.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct IconInstance {
    pub geometry: [f32; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
}

pub(crate) const ICON_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
];

impl IconInstance {
    pub(crate) fn from_icon(icon: &Icon) -> Option<Self> {
        if !(icon.x.is_finite()
            && icon.y.is_finite()
            && icon.size.is_finite()
            && icon.size > 0.0
            && icon.rotation.is_finite())
        {
            return None;
        }
        let kind = match icon.kind {
            IconKind::Gear => 0.0,
            IconKind::Check => 1.0,
            IconKind::Lock => 2.0,
            IconKind::Previous => 3.0,
            IconKind::Play => 4.0,
            IconKind::Pause => 5.0,
            IconKind::Next => 6.0,
            IconKind::Note => 7.0,
        };
        Some(Self {
            geometry: [icon.x, icon.y, icon.size, icon.rotation],
            color: color_array(icon.color),
            params: [kind, 0.0, 0.0, 0.0],
        })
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
