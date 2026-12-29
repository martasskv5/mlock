//! Pictures with rounded corners, like covers and avatars.

use std::collections::HashMap;

use mlock_core::{Color, ImageShape};

use crate::{overlay::OverlayRenderer, rects::RectInstance, wallpaper::Picture};

/// More images than that are not drawn.
pub(crate) const MAX_IMAGES: usize = 64;

pub(crate) struct Images {
    pub shader: wgpu::ShaderModule,
    pub pipeline_layout: wgpu::PipelineLayout,
    pub buffer: wgpu::Buffer,
    textures: HashMap<String, wgpu::BindGroup>,
}

impl Images {
    pub(crate) fn new(
        device: &wgpu::Device,
        viewport_layout: &wgpu::BindGroupLayout,
        overlay: &OverlayRenderer,
    ) -> Self {
        Self {
            shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("mlock image shader"),
                source: wgpu::ShaderSource::Wgsl(include_str!("image.wgsl").into()),
            }),
            pipeline_layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mlock image pipeline layout"),
                bind_group_layouts: &[Some(viewport_layout), Some(&overlay.blur_layout)],
                immediate_size: 0,
            }),
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mlock image instances"),
                size: (MAX_IMAGES * size_of::<RectInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            textures: HashMap::new(),
        }
    }

    pub(crate) fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        overlay: &OverlayRenderer,
        name: &str,
        picture: Option<&Picture>,
    ) {
        let Some(picture) = picture else {
            self.textures.remove(name);
            return;
        };
        let view = upload(device, queue, "mlock image", picture);
        let bind_group = overlay.texture_bind_group(device, "mlock image", &view);
        self.textures.insert(name.to_owned(), bind_group);
    }

    /// Uploads the instances and returns the texture of each.
    pub(crate) fn prepare(
        &self,
        queue: &wgpu::Queue,
        shapes: &[ImageShape],
    ) -> Vec<wgpu::BindGroup> {
        let (instances, textures): (Vec<_>, Vec<_>) = shapes
            .iter()
            .filter_map(|shape| Some((instance(shape)?, self.textures.get(&shape.name)?.clone())))
            .take(MAX_IMAGES)
            .unzip();
        if !instances.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&instances));
        }
        textures
    }
}

fn instance(shape: &ImageShape) -> Option<RectInstance> {
    let rect = [shape.x, shape.y, shape.width, shape.height];
    if !rect.iter().all(|v| v.is_finite()) || shape.width <= 0.0 || shape.height <= 0.0 {
        return None;
    }
    let max_radius = shape.width.min(shape.height) / 2.0;
    let Color { r, g, b, a } = shape.border;
    Some(RectInstance {
        rect,
        params: [
            shape.radius.clamp(0.0, max_radius),
            shape.border_width.max(0.0),
            shape.opacity,
            0.0,
        ],
        fill: [0.0; 4],
        border: [r, g, b, a],
    })
}

/// Copies a picture into a texture of its own. Its size must be right.
pub(crate) fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    picture: &Picture,
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: picture.width,
        height: picture.height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &picture.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(picture.width * 4),
            rows_per_image: Some(picture.height),
        },
        size,
    );
    // The view keeps the texture alive.
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
