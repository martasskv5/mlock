//! Backdrop textures, image shader and validated user background shaders.

use std::collections::HashMap;

use mlock_core::Scene;

use crate::shaders;
use crate::wallpaper::{HEIGHT, WIDTH};
use crate::{Backdrop, RenderError};

const WRAPPER: &str = r#"
struct MlockBackdropVertexOutput {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn mlock_backdrop_vertex(@builtin(vertex_index) vertex_index: u32) -> MlockBackdropVertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var output: MlockBackdropVertexOutput;
    output.position = vec4<f32>(positions[vertex_index], 0.0, 1.0);
    return output;
}

@fragment
fn mlock_backdrop_fragment(input: MlockBackdropVertexOutput) -> @location(0) vec4<f32> {
    let colour = background(input.position.xy);
    return vec4<f32>(mix(colour, u.base, u.dim), 1.0);
}
"#;

const UNIFORM_SIZE: u64 = std::mem::size_of::<Uniforms>() as u64;
const _: () = assert!(UNIFORM_SIZE == 32);

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    resolution: [f32; 2],
    time: f32,
    typing_energy: f32,
    base: [f32; 3],
    dim: f32,
}

impl Uniforms {
    fn new(width: u32, height: u32, scene: &Scene) -> Self {
        fn finite(value: f32) -> f32 {
            if value.is_finite() { value } else { 0.0 }
        }
        fn channel(value: f32) -> f32 {
            finite(value).clamp(0.0, 1.0)
        }
        Self {
            resolution: [width as f32, height as f32],
            time: finite(scene.backdrop.time),
            typing_energy: finite(scene.backdrop.typing_energy).clamp(0.0, 1.0),
            base: [
                channel(scene.background.r),
                channel(scene.background.g),
                channel(scene.background.b),
            ],
            dim: finite(scene.backdrop.dim).clamp(0.0, 1.0),
        }
    }
}

struct ActiveBackdrop {
    kind: ActiveKind,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

enum ActiveKind {
    Image {
        bind_group: wgpu::BindGroup,
        _texture: wgpu::Texture,
    },
    Shader {
        module: wgpu::ShaderModule,
        bind_group: wgpu::BindGroup,
    },
}

pub(crate) struct BackdropRenderer {
    image_shader: wgpu::ShaderModule,
    image_layout: wgpu::BindGroupLayout,
    shader_pipeline_layout: wgpu::PipelineLayout,
    image_pipeline_layout: wgpu::PipelineLayout,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    active: Option<ActiveBackdrop>,
}

impl BackdropRenderer {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let image_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock backdrop image shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    shaders::PRELUDE,
                    include_str!("backdrop_image.wgsl")
                )
                .into(),
            ),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock backdrop uniform layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                },
                count: None,
            }],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock backdrop image layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shader_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mlock backdrop shader layout"),
                bind_group_layouts: &[Some(&uniform_layout)],
                immediate_size: 0,
            });
        let image_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mlock backdrop image pipeline layout"),
                bind_group_layouts: &[Some(&image_layout)],
                immediate_size: 0,
            });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock backdrop uniforms"),
            size: UNIFORM_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mlock backdrop uniform bind group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniform_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(UNIFORM_SIZE),
                }),
            }],
        });

        Self {
            image_shader,
            image_layout,
            shader_pipeline_layout,
            image_pipeline_layout,
            uniform_buffer,
            uniform_bind_group,
            active: None,
        }
    }

    pub(crate) fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        backdrop: Backdrop,
    ) -> Result<(), RenderError> {
        self.active = None;
        match backdrop {
            Backdrop::None => Ok(()),
            Backdrop::Image(wallpaper) => {
                let active = self.create_image(device, queue, wallpaper)?;
                self.active = Some(active);
                Ok(())
            }
            Backdrop::Shader(source) => {
                let active = self.create_shader(device, &source)?;
                self.active = Some(active);
                Ok(())
            }
        }
    }

    fn create_shader(
        &self,
        device: &wgpu::Device,
        source: &str,
    ) -> Result<ActiveBackdrop, RenderError> {
        let combined = format!("{}\n{}\n{}", shaders::PRELUDE, source, WRAPPER);
        let module = catch_errors(device, || {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("mlock backdrop shader"),
                source: wgpu::ShaderSource::Wgsl(combined.into()),
            })
        })
        .map_err(RenderError::Shader)?;

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline = build_pipeline(
            device,
            &module,
            &self.shader_pipeline_layout,
            format,
            "mlock backdrop shader pipeline",
            "mlock_backdrop_vertex",
            "mlock_backdrop_fragment",
        )
        .map_err(RenderError::Shader)?;
        let mut pipelines = HashMap::new();
        pipelines.insert(format, pipeline);
        Ok(ActiveBackdrop {
            kind: ActiveKind::Shader {
                module,
                bind_group: self.uniform_bind_group.clone(),
            },
            pipelines,
        })
    }

    fn create_image(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        wallpaper: crate::wallpaper::Wallpaper,
    ) -> Result<ActiveBackdrop, RenderError> {
        let crate::wallpaper::Wallpaper { rgba } = wallpaper;
        let expected = (WIDTH as usize) * (HEIGHT as usize) * 4;
        if rgba.len() != expected {
            return Err(RenderError::Backdrop(format!(
                "wallpaper must be {WIDTH}x{HEIGHT} RGBA ({expected} bytes), got {} bytes",
                rgba.len()
            )));
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mlock backdrop image"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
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
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
            wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        drop(rgba);

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mlock backdrop sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mlock backdrop image bind group"),
            layout: &self.image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.uniform_buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline = build_pipeline(
            device,
            &self.image_shader,
            &self.image_pipeline_layout,
            format,
            "mlock backdrop image pipeline",
            "mlock_image_vertex",
            "mlock_image_fragment",
        )
        .map_err(RenderError::Backdrop)?;
        let mut pipelines = HashMap::new();
        pipelines.insert(format, pipeline);
        Ok(ActiveBackdrop {
            kind: ActiveKind::Image {
                bind_group,
                _texture: texture,
            },
            pipelines,
        })
    }

    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        scene: &Scene,
    ) {
        let uniforms = Uniforms::new(width, height, scene);
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let needs_pipeline = match &self.active {
            Some(active) => !active.pipelines.contains_key(&format),
            None => false,
        };
        if !needs_pipeline {
            return;
        }
        let result = match self.active.as_ref() {
            Some(active) => match &active.kind {
                ActiveKind::Image { .. } => build_pipeline(
                    device,
                    &self.image_shader,
                    &self.image_pipeline_layout,
                    format,
                    "mlock backdrop image pipeline",
                    "mlock_image_vertex",
                    "mlock_image_fragment",
                ),
                ActiveKind::Shader { module, .. } => build_pipeline(
                    device,
                    module,
                    &self.shader_pipeline_layout,
                    format,
                    "mlock backdrop shader pipeline",
                    "mlock_backdrop_vertex",
                    "mlock_backdrop_fragment",
                ),
            },
            None => return,
        };
        match result {
            Ok(pipeline) => {
                if let Some(active) = self.active.as_mut() {
                    active.pipelines.insert(format, pipeline);
                }
            }
            Err(message) => {
                log::error!("cannot use the backdrop on {format:?}: {message}");
                self.active = None;
            }
        }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, format: wgpu::TextureFormat) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        let Some(pipeline) = active.pipelines.get(&format) else {
            return;
        };
        let bind_group = match &active.kind {
            ActiveKind::Image { bind_group, .. } | ActiveKind::Shader { bind_group, .. } => {
                bind_group
            }
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, Some(bind_group), &[]);
        pass.draw(0..3, 0..1);
    }
}

fn build_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    label: &str,
    vertex_entry: &str,
    fragment_entry: &str,
) -> Result<wgpu::RenderPipeline, String> {
    catch_errors(device, || {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(vertex_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fragment_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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
    })
}

/// Runs `create` and reports any error instead of returning an unusable object. Drivers report
/// failed compilations as internal errors.
fn catch_errors<T>(device: &wgpu::Device, create: impl FnOnce() -> T) -> Result<T, String> {
    let scopes = [
        wgpu::ErrorFilter::OutOfMemory,
        wgpu::ErrorFilter::Internal,
        wgpu::ErrorFilter::Validation,
    ]
    .map(|filter| device.push_error_scope(filter));
    let created = create();
    // Scopes form a stack: the last one pushed must be popped first.
    let mut errors = scopes
        .into_iter()
        .rev()
        .filter_map(|scope| pollster::block_on(scope.pop()))
        .collect::<Vec<_>>();
    match errors.pop() {
        Some(error) => Err(error.to_string()),
        None => Ok(created),
    }
}
