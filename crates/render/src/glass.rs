//! Text cut out of frosted glass: a mask of the resting text, filled with the blurred backdrop. The
//! mask is scaled and moved by the shader, so animating it does not draw any glyph anew.

use mlock_core::{Color, GlassText, Shadow};

/// Each text has a colour channel of the mask for itself, so that neighbours do not show up in it.
pub(crate) const CHANNELS: usize = 3;

/// One text, laid out to match `glass.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GlassInstance {
    rect: [f32; 4],
    pivot: [f32; 4],
    tint: [f32; 4],
    params: [f32; 4],
    shadow_color: [f32; 4],
    shadow: [f32; 4],
}

pub(crate) const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4
];

impl GlassInstance {
    /// `left` and the size are those of the shaped text.
    pub(crate) fn new(
        index: usize,
        glass: &GlassText,
        left: f32,
        [width, height]: [f32; 2],
    ) -> Self {
        let text = &glass.text;
        // Glyphs may reach a little beyond their line.
        let margin = text.size * 0.1;
        let Color { r, g, b, a } = text.color;
        let Shadow {
            color: shadow,
            offset: [offset_x, offset_y],
            blur,
        } = glass.shadow;
        Self {
            rect: [
                left - margin,
                text.y - height / 2.0 - margin,
                width + 2.0 * margin,
                height + 2.0 * margin,
            ],
            pivot: [text.x, text.y, glass.offset[0], glass.offset[1]],
            tint: [r, g, b, a],
            params: [
                glass.zoom.max(0.0),
                glass.opacity,
                (index % CHANNELS) as f32,
                0.0,
            ],
            shadow_color: [shadow.r, shadow.g, shadow.b, shadow.a],
            shadow: [offset_x, offset_y, blur.max(0.0), 0.0],
        }
    }
}

/// What to draw the text at `index` with in the mask.
pub(crate) fn channel_color(index: usize) -> Color {
    let channel = |wanted| f32::from(index % CHANNELS == wanted);
    Color {
        r: channel(0),
        g: channel(1),
        b: channel(2),
        a: 1.0,
    }
}
