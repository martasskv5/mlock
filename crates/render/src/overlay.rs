//! Frosted overlay textures, blur passes and the panel instance.

use std::collections::HashMap;

use mlock_core::Overlay;

const BASE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MAX_CACHED_SIZES: usize = 4;
const MAX_UNUSED_FRAMES: u32 = 8;

/// One rounded panel instance, laid out to match `overlay.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PanelInstance {
    pub rect: [f32; 4],
    pub params: [f32; 4],
    pub fill: [f32; 4],
    pub border: [f32; 4],
}

impl PanelInstance {
    pub(crate) fn from_overlay(overlay: &Overlay) -> Self {
        let shape = &overlay.panel;
        let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
        let width = finite(shape.width).max(0.0);
        let height = finite(shape.height).max(0.0);
        let max_radius = width.min(height) * 0.5;
        let radius = finite(shape.radius).clamp(0.0, max_radius);
        let border_width = finite(shape.border_width).max(0.0);
        let opacity = finite(overlay.opacity).clamp(0.0, 1.0);

        Self {
            rect: [finite(shape.x), finite(shape.y), width, height],
            params: [radius, border_width, opacity, 0.0],
            fill: color_array(shape.fill),
            border: color_array(shape.border),
        }
    }
}

fn color_array(color: mlock_core::Color) -> [f32; 4] {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    [
        finite(color.r),
        finite(color.g),
        finite(color.b),
        finite(color.a),
    ]
}

pub(crate) struct OverlayTargets {
    pub base_view: wgpu::TextureView,
    quarter_a_view: wgpu::TextureView,
    quarter_b_view: wgpu::TextureView,
    pub base_blit_bind: wgpu::BindGroup,
    /// For the shapes of glass text; only if asked for.
    pub mask: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    base_blur_bind: wgpu::BindGroup,
    pub quarter_a_bind: wgpu::BindGroup,
    quarter_b_bind: wgpu::BindGroup,
    _base: wgpu::Texture,
    _quarter_a: wgpu::Texture,
    _quarter_b: wgpu::Texture,
}

pub(crate) struct OverlayRenderer {
    pub blur_layout: wgpu::BindGroupLayout,
    pub blit_layout: wgpu::BindGroupLayout,
    pub panel_shader: wgpu::ShaderModule,
    pub blit_shader: wgpu::ShaderModule,
    downsample_pipeline: wgpu::RenderPipeline,
    horizontal_pipeline: wgpu::RenderPipeline,
    vertical_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl OverlayRenderer {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock blur layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock blit layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock blur shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blur.wgsl").into()),
        });
        let panel_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock overlay shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock blit shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });

        let blur_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mlock blur pipeline layout"),
            bind_group_layouts: &[Some(&blur_layout)],
            immediate_size: 0,
        });

        let downsample_pipeline = blur_pipeline(
            device,
            &blur_shader,
            &blur_pipeline_layout,
            "mlock downsample pipeline",
            "fs_downsample",
        );
        let horizontal_pipeline = blur_pipeline(
            device,
            &blur_shader,
            &blur_pipeline_layout,
            "mlock horizontal blur pipeline",
            "fs_horizontal",
        );
        let vertical_pipeline = blur_pipeline(
            device,
            &blur_shader,
            &blur_pipeline_layout,
            "mlock vertical blur pipeline",
            "fs_vertical",
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mlock blur sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            blur_layout,
            blit_layout,
            panel_shader,
            blit_shader,
            downsample_pipeline,
            horizontal_pipeline,
            vertical_pipeline,
            sampler,
        }
    }
}

impl OverlayRenderer {
    /// Binds a texture with a linear sampler, as `blur_layout` describes.
    pub(crate) fn texture_bind_group(
        &self,
        device: &wgpu::Device,
        label: &str,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        blur_bind_group(device, label, &self.blur_layout, view, &self.sampler)
    }

    /// Blurs `base_view` into `quarter_a_view`.
    pub(crate) fn blur(&self, encoder: &mut wgpu::CommandEncoder, targets: &OverlayTargets) {
        let (a, b) = (&targets.quarter_a_view, &targets.quarter_b_view);
        for (label, pipeline, source, view) in [
            (
                "mlock blur downsample pass",
                &self.downsample_pipeline,
                &targets.base_blur_bind,
                a,
            ),
            (
                "mlock blur horizontal pass",
                &self.horizontal_pipeline,
                &targets.quarter_a_bind,
                b,
            ),
            (
                "mlock blur vertical pass",
                &self.vertical_pipeline,
                &targets.quarter_b_bind,
                a,
            ),
        ] {
            let mut pass = crate::begin_pass(encoder, label, view, wgpu::Color::TRANSPARENT);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, Some(source), &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn blur_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    fragment_entry: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: BASE_FORMAT,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) struct OverlayCache {
    entries: HashMap<(u32, u32, wgpu::TextureFormat), OverlayTargets>,
    has_mask: bool,
    /// Consecutive frames without an overlay.
    unused_frames: u32,
}

impl OverlayCache {
    pub(crate) fn new(has_mask: bool) -> Self {
        Self {
            entries: HashMap::new(),
            has_mask,
            unused_frames: 0,
        }
    }

    /// Frees the textures once the overlay is gone. Not right away, because outputs without the
    /// overlay are drawn in between.
    pub(crate) fn note_frame(&mut self, has_overlay: bool) {
        self.unused_frames = if has_overlay {
            0
        } else {
            self.unused_frames.saturating_add(1)
        };
        if self.unused_frames >= MAX_UNUSED_FRAMES {
            self.entries.clear();
        }
    }

    pub(crate) fn targets(
        &mut self,
        device: &wgpu::Device,
        renderer: &OverlayRenderer,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> &OverlayTargets {
        let key = (width, height, format);
        if self.entries.len() >= MAX_CACHED_SIZES && !self.entries.contains_key(&key) {
            self.entries.clear();
        }
        let has_mask = self.has_mask;
        self.entries.entry(key).or_insert_with(|| {
            let mut targets = create_targets(device, renderer, format, width, height);
            if has_mask {
                let mask = create_texture(device, "mlock glass mask", width, height, format);
                let view = mask.create_view(&wgpu::TextureViewDescriptor::default());
                let layout = &renderer.blur_layout;
                let bind =
                    blur_bind_group(device, "mlock glass mask", layout, &view, &renderer.sampler);
                targets.mask = Some((view, bind));
            }
            targets
        })
    }
}

fn create_targets(
    device: &wgpu::Device,
    renderer: &OverlayRenderer,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> OverlayTargets {
    let base = create_texture(device, "mlock overlay base", width, height, format);
    let quarter_width = width.div_ceil(4).max(1);
    let quarter_height = height.div_ceil(4).max(1);
    let quarter_a = create_texture(
        device,
        "mlock overlay quarter a",
        quarter_width,
        quarter_height,
        BASE_FORMAT,
    );
    let quarter_b = create_texture(
        device,
        "mlock overlay quarter b",
        quarter_width,
        quarter_height,
        BASE_FORMAT,
    );

    let base_view = base.create_view(&wgpu::TextureViewDescriptor::default());
    let quarter_a_view = quarter_a.create_view(&wgpu::TextureViewDescriptor::default());
    let quarter_b_view = quarter_b.create_view(&wgpu::TextureViewDescriptor::default());

    let base_blit_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mlock base blit bind group"),
        layout: &renderer.blit_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&base_view),
        }],
    });
    let base_blur_bind = blur_bind_group(
        device,
        "mlock base blur bind group",
        &renderer.blur_layout,
        &base_view,
        &renderer.sampler,
    );
    let quarter_a_bind = blur_bind_group(
        device,
        "mlock quarter a blur bind group",
        &renderer.blur_layout,
        &quarter_a_view,
        &renderer.sampler,
    );
    let quarter_b_bind = blur_bind_group(
        device,
        "mlock quarter b blur bind group",
        &renderer.blur_layout,
        &quarter_b_view,
        &renderer.sampler,
    );

    OverlayTargets {
        base_view,
        quarter_a_view,
        quarter_b_view,
        base_blit_bind,
        mask: None,
        base_blur_bind,
        quarter_a_bind,
        quarter_b_bind,
        _base: base,
        _quarter_a: quarter_a,
        _quarter_b: quarter_b,
    }
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn blur_bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
