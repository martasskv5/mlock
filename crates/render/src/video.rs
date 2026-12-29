//! Frames of a background video, converted to RGB on the GPU.

use crate::{RenderError, shaders};

/// One picture in planar YUV 4:2:0, BT.709 with the limited range that videos
/// use: 16 to 235, and 16 to 240 around 128 for the colours. Rows are tightly packed.
pub struct VideoFrame {
    pub planes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl VideoFrame {
    /// The bytes of such a frame. Colour planes of odd sizes are rounded up.
    pub fn len(width: u32, height: u32) -> usize {
        plane_sizes(width, height)
            .map(|(w, h)| w as usize * h as usize)
            .iter()
            .sum()
    }

    fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.planes.len() == Self::len(self.width, self.height)
    }
}

fn plane_sizes(width: u32, height: u32) -> [(u32, u32); 3] {
    let chroma = (width.div_ceil(2), height.div_ceil(2));
    [(width, height), chroma, chroma]
}

pub(crate) struct Video {
    pub(crate) module: wgpu::ShaderModule,
    pub(crate) pipeline_layout: wgpu::PipelineLayout,
    pub(crate) bind_group: wgpu::BindGroup,
    planes: [wgpu::Texture; 3],
    size: (u32, u32),
}

impl Video {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uniforms: &wgpu::Buffer,
        frame: &VideoFrame,
    ) -> Result<Self, RenderError> {
        let max = device.limits().max_texture_dimension_2d;
        if !frame.is_valid() || frame.width > max || frame.height > max {
            return Err(RenderError::Backdrop(
                "a video frame does not have the size it claims".into(),
            ));
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock video shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{}", shaders::PRELUDE, include_str!("video.wgsl")).into(),
            ),
        });
        let planes = plane_sizes(frame.width, frame.height).map(|(width, height)| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mlock video plane"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let views = planes
            .each_ref()
            .map(|plane| plane.create_view(&wgpu::TextureViewDescriptor::default()));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mlock video sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock video layout"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(uniforms.size()),
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(2, texture),
                entry(3, texture),
                entry(4, texture),
            ],
        });
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mlock video bind group"),
            layout: &layout,
            entries: &[
                bind(0, uniforms.as_entire_binding()),
                bind(1, wgpu::BindingResource::Sampler(&sampler)),
                bind(2, wgpu::BindingResource::TextureView(&views[0])),
                bind(3, wgpu::BindingResource::TextureView(&views[1])),
                bind(4, wgpu::BindingResource::TextureView(&views[2])),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mlock video pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let video = Self {
            module,
            pipeline_layout,
            bind_group,
            planes,
            size: (frame.width, frame.height),
        };
        video.update(queue, frame);
        Ok(video)
    }

    /// Ignores a frame of another size than the first.
    pub(crate) fn update(&self, queue: &wgpu::Queue, frame: &VideoFrame) {
        if !frame.is_valid() || (frame.width, frame.height) != self.size {
            log::error!("a video frame has the wrong size");
            return;
        }
        let mut rest = frame.planes.as_slice();
        for (texture, (width, height)) in self
            .planes
            .iter()
            .zip(plane_sizes(frame.width, frame.height))
        {
            let (plane, after) = rest.split_at(width as usize * height as usize);
            rest = after;
            queue.write_texture(
                texture.as_image_copy(),
                plane,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width),
                    rows_per_image: Some(height),
                },
                texture.size(),
            );
        }
        // Copies pile up in memory until something is submitted, and the next draw may be skipped.
        queue.submit(None);
    }
}
