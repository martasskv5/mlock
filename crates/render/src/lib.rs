//! The one Vulkan renderer shared by every mode and output.

mod backdrop;
mod blocks;
mod glass;
mod icons;
mod images;
mod overlay;
mod rects;
pub mod shaders;
mod text;
mod variable;
mod video;
pub mod wallpaper;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glass::GlassInstance;
use glyphon::{
    Cache, CustomGlyph, FontSystem, Resolution, SwashCache, TextArea, TextAtlas, TextBounds,
    TextRenderer, Viewport,
};
use icons::{ICON_ATTRIBUTES, IconInstance};
use images::Images;
use mlock_core::{GlassText, RectShape, Scene, TextRun, axes::Axes};
use overlay::{OverlayCache, OverlayRenderer, PanelInstance};
use rects::{RECT_ATTRIBUTES, RectInstance};
use text::{CachedText, TextKey};
pub use video::VideoFrame;
pub use wgpu::rwh;
use wgpu::rwh::{RawDisplayHandle, RawWindowHandle};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("cannot create a Vulkan surface: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),
    #[error("no usable Vulkan adapter: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error("cannot open the Vulkan device: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("the surface is not usable: {0}")]
    Surface(String),
    #[error("the background shader is invalid: {0}")]
    Shader(String),
    #[error("the backdrop is invalid: {0}")]
    Backdrop(String),
    #[error("no fonts are installed")]
    NoFonts,
    #[error("text rendering failed: {0}")]
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    Presented,
    /// Nothing was committed to the surface; try again later.
    Skipped,
}

/// More glass texts than that are not drawn.
const MAX_GLASS: usize = 64;

struct FormatResources {
    rect_pipeline: wgpu::RenderPipeline,
    icon_pipeline: wgpu::RenderPipeline,
    panel_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    glass_pipeline: wgpu::RenderPipeline,
    image_pipeline: wgpu::RenderPipeline,
    text_atlas: TextAtlas,
    text_renderer: TextRenderer,
    overlay_text_renderer: TextRenderer,
    glass_text_renderer: TextRenderer,
    viewport: Viewport,
}

struct TextPlacement {
    key: TextKey,
    left: f32,
    top: f32,
    color: mlock_core::Color,
    blocks: Vec<CustomGlyph>,
}

#[derive(Clone, Copy)]
enum TextLayer<'a> {
    Glass,
    Base,
    /// Clipped to the panel.
    Overlay(&'a RectShape),
}

/// Owns the only `wgpu::Instance` and `wgpu::Device`, the pipelines and the glyph atlas.
pub struct Renderer {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    rect_shader: wgpu::ShaderModule,
    icon_shader: wgpu::ShaderModule,
    rect_pipeline_layout: wgpu::PipelineLayout,
    panel_pipeline_layout: wgpu::PipelineLayout,
    blit_pipeline_layout: wgpu::PipelineLayout,
    glass_shader: wgpu::ShaderModule,
    glass_pipeline_layout: wgpu::PipelineLayout,
    viewport_buffer: wgpu::Buffer,
    viewport_bind_group: wgpu::BindGroup,
    backdrop: backdrop::BackdropRenderer,
    overlay_renderer: OverlayRenderer,
    overlay_cache: OverlayCache,
    /// Like `overlay_cache`, for the backdrop below glass text.
    glass_cache: OverlayCache,
    glass_buffer: wgpu::Buffer,
    images: Images,
    formats: HashMap<wgpu::TextureFormat, FormatResources>,
    rect_buffer: wgpu::Buffer,
    rect_buffer_size: u64,
    rect_data: Vec<RectInstance>,
    icon_buffer: wgpu::Buffer,
    icon_buffer_size: u64,
    icon_data: Vec<IconInstance>,
    panel_buffer: wgpu::Buffer,
    glyphon_cache: Cache,
    font_system: FontSystem,
    swash_cache: SwashCache,
    text_cache: HashMap<TextKey, CachedText>,
    text_frame: u64,
}

/// What to draw behind the UI.
pub enum Backdrop {
    /// Only `Scene::background`.
    None,
    /// One for all outputs, or one for each; see `BackdropInputs::image`.
    Images(Vec<wallpaper::Picture>),
    /// The first frame; `Renderer::update_video` brings the others.
    Video(VideoFrame),
    /// WGSL source following the interface described in `shaders`.
    Shader(String),
}

/// The swapchain of one Wayland surface.
pub struct OutputSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Renderer {
    /// Opens the GPU without needing a surface, so failure is known before anything is locked.
    pub fn new() -> Result<Self, RenderError> {
        // cosmic-text panics when it has no font to fall back to.
        let font_system = FontSystem::new();
        if font_system.db().is_empty() {
            return Err(RenderError::NoFonts);
        }

        let mut instance_descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_descriptor.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(instance_descriptor);

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))?;

        let device_descriptor = wgpu::DeviceDescriptor {
            label: Some("mlock-render"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::defaults(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&device_descriptor))?;

        device.on_uncaptured_error(Arc::new(|error| {
            log::error!("wgpu uncaptured error: {error}");
            #[cfg(test)]
            eprintln!("wgpu uncaptured error: {error}");
        }));

        let rect_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock rect shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rect.wgsl").into()),
        });
        let icon_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock icon shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("icon.wgsl").into()),
        });

        let viewport_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mlock viewport layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(16),
                },
                count: None,
            }],
        });

        let rect_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mlock rect pipeline layout"),
            bind_group_layouts: &[Some(&viewport_layout)],
            immediate_size: 0,
        });

        let overlay_renderer = OverlayRenderer::new(&device);
        let panel_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mlock panel pipeline layout"),
                bind_group_layouts: &[Some(&viewport_layout), Some(&overlay_renderer.blur_layout)],
                immediate_size: 0,
            });
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mlock glass shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glass.wgsl").into()),
        });
        let glass_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mlock glass pipeline layout"),
                bind_group_layouts: &[
                    Some(&viewport_layout),
                    Some(&overlay_renderer.blur_layout),
                    Some(&overlay_renderer.blur_layout),
                ],
                immediate_size: 0,
            });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mlock blit pipeline layout"),
            bind_group_layouts: &[Some(&overlay_renderer.blit_layout)],
            immediate_size: 0,
        });

        let viewport_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock viewport"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let viewport_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mlock viewport bind group"),
            layout: &viewport_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &viewport_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(16),
                }),
            }],
        });

        let rect_buffer_size = 4096;
        let rect_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock rect instances"),
            size: rect_buffer_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let icon_buffer_size = 4096;
        let icon_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock icon instances"),
            size: icon_buffer_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let panel_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock panel instance"),
            size: std::mem::size_of::<PanelInstance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let glass_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock glass instances"),
            size: (MAX_GLASS * std::mem::size_of::<GlassInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let images = Images::new(&device, &viewport_layout, &overlay_renderer);
        let glyphon_cache = Cache::new(&device);
        let backdrop = backdrop::BackdropRenderer::new(&device);

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            rect_shader,
            icon_shader,
            rect_pipeline_layout,
            panel_pipeline_layout,
            blit_pipeline_layout,
            glass_shader,
            glass_pipeline_layout,
            viewport_buffer,
            viewport_bind_group,
            backdrop,
            overlay_renderer,
            overlay_cache: OverlayCache::new(false),
            glass_cache: OverlayCache::new(true),
            glass_buffer,
            images,
            formats: HashMap::new(),
            rect_buffer,
            rect_buffer_size,
            rect_data: Vec::new(),
            icon_buffer,
            icon_buffer_size,
            icon_data: Vec::new(),
            panel_buffer,
            glyphon_cache,
            font_system,
            swash_cache: SwashCache::new(),
            text_cache: HashMap::new(),
            text_frame: 0,
        })
    }

    /// # Safety
    /// Both handles must be valid and outlive the returned surface.
    pub unsafe fn create_surface(
        &mut self,
        display: RawDisplayHandle,
        window: RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<OutputSurface, RenderError> {
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(display),
                    raw_window_handle: window,
                })
        }?;

        let capabilities = surface.get_capabilities(&self.adapter);
        if capabilities.formats.is_empty() || capabilities.present_modes.is_empty() {
            return Err(RenderError::Surface(
                "the adapter does not support the surface".into(),
            ));
        }

        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| *format == wgpu::TextureFormat::Bgra8Unorm)
            .or_else(|| {
                capabilities
                    .formats
                    .iter()
                    .copied()
                    .find(|format| *format == wgpu::TextureFormat::Rgba8Unorm)
            })
            .ok_or_else(|| {
                RenderError::Surface("the surface has neither Bgra8Unorm nor Rgba8Unorm".into())
            })?;

        let alpha_mode = if capabilities
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::Opaque)
        {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            capabilities
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
        };

        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.clamp(1, max_dim),
            height: height.clamp(1, max_dim),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: Vec::new(),
        };
        surface.configure(&self.device, &config);

        Ok(OutputSurface { surface, config })
    }

    /// Returns why text in `family` will not look as wanted, if so.
    pub fn font_problem(&self, family: &str, axes: &Axes) -> Option<String> {
        let db = self.font_system.db();
        let Some(found) = text::find_family(db, family) else {
            return Some(format!("The font \"{family}\" is not installed"));
        };
        let missing = axes
            .iter()
            .find(|(tag, _)| !variable::has_axis(db, found, *tag))?;
        let tag = String::from_utf8_lossy(&missing.0).into_owned();
        Some(format!("The font \"{found}\" has no axis {tag}"))
    }

    /// Replaces the backdrop on every output. On error nothing is drawn behind the UI but
    /// `Scene::background`.
    pub fn set_backdrop(&mut self, backdrop: Backdrop) -> Result<(), RenderError> {
        self.backdrop.set(&self.device, &self.queue, backdrop)
    }

    /// Shows the next frame of the video from the next draw on. Does nothing for other backdrops.
    pub fn update_video(&self, frame: &VideoFrame) {
        self.backdrop.update_video(&self.queue, frame);
    }

    /// Sets or removes the picture that image shapes with this name show.
    pub fn set_image(&mut self, name: &str, picture: Option<&wallpaper::Picture>) {
        let max = self.device.limits().max_texture_dimension_2d;
        let picture = picture.filter(|p| p.is_valid() && p.width.max(p.height) <= max);
        self.images.set(
            &self.device,
            &self.queue,
            &self.overlay_renderer,
            name,
            picture,
        );
    }

    /// Reconfigures the swapchain if the size changed. Zero dimensions are treated as one.
    pub fn resize(&mut self, surface: &mut OutputSurface, width: u32, height: u32) {
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let width = width.clamp(1, max_dim);
        let height = height.clamp(1, max_dim);
        if surface.config.width == width && surface.config.height == height {
            return;
        }
        surface.config.width = width;
        surface.config.height = height;
        surface.surface.configure(&self.device, &surface.config);
    }

    /// Draws `scene` and presents it.
    pub fn render(
        &mut self,
        surface: &mut OutputSurface,
        scene: &Scene,
    ) -> Result<FrameOutcome, RenderError> {
        let texture = {
            let mut attempts = 0u8;
            loop {
                match surface.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture) => break texture,
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => {
                        return Ok(FrameOutcome::Skipped);
                    }
                    wgpu::CurrentSurfaceTexture::Validation => {
                        return Err(RenderError::Surface(
                            "surface texture validation error".into(),
                        ));
                    }
                    wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                        drop(texture);
                        if attempts >= 1 {
                            return Ok(FrameOutcome::Skipped);
                        }
                    }
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        if attempts >= 1 {
                            return Ok(FrameOutcome::Skipped);
                        }
                    }
                    wgpu::CurrentSurfaceTexture::Lost => {
                        if attempts >= 1 {
                            return Err(RenderError::Surface(
                                "the surface was lost again after reconfiguring".into(),
                            ));
                        }
                    }
                }
                attempts += 1;
                surface.surface.configure(&self.device, &surface.config);
            }
        };

        let width = surface.config.width;
        let height = surface.config.height;
        let format = surface.config.format;
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.draw_scene(&view, format, width, height, scene)?;
        self.queue.present(texture);
        Ok(FrameOutcome::Presented)
    }

    /// Draws `scene` into an offscreen texture and returns tightly packed RGBA8 rows.
    pub fn render_to_image(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return Err(RenderError::Surface(format!(
                "offscreen size {width}x{height} is outside 1..={max_dim}"
            )));
        }

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mlock offscreen target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.draw_scene(&view, format, width, height, scene)?;

        let unpadded_bytes_per_row = width.saturating_mul(4);
        let padded_bytes_per_row = unpadded_bytes_per_row
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .saturating_mul(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer_size = u64::from(padded_bytes_per_row) * u64::from(height);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mlock readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mlock readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let map_result = receiver
            .recv()
            .map_err(|_| RenderError::Surface("readback mapping was cancelled".into()))?;
        map_result.map_err(|_| RenderError::Surface("cannot map readback buffer".into()))?;

        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|_| RenderError::Surface("cannot read mapped buffer".into()))?;
        let row_bytes = unpadded_bytes_per_row as usize;
        let padded = padded_bytes_per_row as usize;
        let mut pixels = Vec::with_capacity(row_bytes.saturating_mul(height as usize));
        for row in mapped.chunks_exact(padded).take(height as usize) {
            pixels.extend_from_slice(&row[..row_bytes]);
        }
        drop(mapped);
        readback.unmap();
        Ok(pixels)
    }

    fn ensure_format_resources(&mut self, format: wgpu::TextureFormat) {
        if !self.formats.contains_key(&format) {
            let resources = self.build_format_resources(format);
            self.formats.insert(format, resources);
        }
    }

    fn build_format_resources(&self, format: wgpu::TextureFormat) -> FormatResources {
        let rect_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock rect pipeline"),
                layout: Some(&self.rect_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.rect_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<RectInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &RECT_ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.rect_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            });

        let icon_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock icon pipeline"),
                layout: Some(&self.rect_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.icon_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<IconInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &ICON_ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.icon_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            });

        let panel_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock panel pipeline"),
                layout: Some(&self.panel_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.overlay_renderer.panel_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<PanelInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &RECT_ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.overlay_renderer.panel_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            });

        let glass_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock glass pipeline"),
                layout: Some(&self.glass_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.glass_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GlassInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &glass::ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.glass_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            });

        let image_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock image pipeline"),
                layout: Some(&self.images.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.images.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<RectInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &RECT_ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.images.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            });

        let blit_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mlock blit pipeline"),
                layout: Some(&self.blit_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.overlay_renderer.blit_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.overlay_renderer.blit_shader,
                    entry_point: Some("fs_main"),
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
            });

        let mut text_atlas = TextAtlas::with_color_mode(
            &self.device,
            &self.queue,
            &self.glyphon_cache,
            format,
            glyphon::ColorMode::Web,
        );
        let text_renderer = TextRenderer::new(
            &mut text_atlas,
            &self.device,
            wgpu::MultisampleState {
                count: 1,
                ..Default::default()
            },
            None,
        );
        let overlay_text_renderer = TextRenderer::new(
            &mut text_atlas,
            &self.device,
            wgpu::MultisampleState {
                count: 1,
                ..Default::default()
            },
            None,
        );
        let glass_text_renderer = TextRenderer::new(
            &mut text_atlas,
            &self.device,
            wgpu::MultisampleState {
                count: 1,
                ..Default::default()
            },
            None,
        );
        let viewport = Viewport::new(&self.device, &self.glyphon_cache);

        FormatResources {
            rect_pipeline,
            icon_pipeline,
            panel_pipeline,
            blit_pipeline,
            glass_pipeline,
            image_pipeline,
            text_atlas,
            text_renderer,
            overlay_text_renderer,
            glass_text_renderer,
            viewport,
        }
    }

    fn prepare_text(
        &mut self,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        texts: &[TextRun],
        frame: u64,
        layer: TextLayer,
    ) -> Result<(), RenderError> {
        let mut placements = Vec::with_capacity(texts.len());
        {
            let font_system = &mut self.font_system;
            let cache = &mut self.text_cache;
            for run in texts {
                if !(run.size.is_finite()
                    && run.size > 0.0
                    && run.x.is_finite()
                    && run.y.is_finite())
                {
                    continue;
                }
                let key = TextKey::new(run);
                let entry = match cache.entry(key.clone()) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(vacant) => {
                        vacant.insert(CachedText::shape(font_system, run))
                    }
                };
                entry.last_used = frame;
                let left = run.align.left(run.x, entry.width);
                let top = run.y - entry.height / 2.0;
                let color = glyphon_color(run.color);
                let blocks = entry.blocks.as_ref();
                let blocks = blocks.map_or_else(Vec::new, |b| b.glyphs([left, top], color));
                placements.push(TextPlacement {
                    key,
                    left,
                    top,
                    color: run.color,
                    blocks,
                });
            }
        }

        let Self {
            device,
            queue,
            formats,
            text_cache,
            font_system,
            swash_cache,
            ..
        } = self;
        let resources = formats
            .get_mut(&format)
            .ok_or_else(|| RenderError::Surface("format resources are missing".into()))?;
        resources
            .viewport
            .update(queue, Resolution { width, height });

        let mut bounds = TextBounds {
            left: 0,
            top: 0,
            right: i32::try_from(width).unwrap_or(i32::MAX),
            bottom: i32::try_from(height).unwrap_or(i32::MAX),
        };
        if let TextLayer::Overlay(panel) = layer {
            bounds.left = bounds.left.max(panel.x as i32);
            bounds.top = bounds.top.max(panel.y as i32);
            bounds.right = bounds.right.min((panel.x + panel.width) as i32);
            bounds.bottom = bounds.bottom.min((panel.y + panel.height) as i32);
        }
        let areas = placements.iter().filter_map(|placement| {
            let cached = text_cache.get(&placement.key)?;
            Some(TextArea {
                buffer: &cached.buffer,
                left: placement.left,
                top: placement.top,
                scale: 1.0,
                bounds,
                default_color: glyphon_color(placement.color),
                custom_glyphs: &placement.blocks,
            })
        });
        let renderer = match layer {
            TextLayer::Glass => &mut resources.glass_text_renderer,
            TextLayer::Base => &mut resources.text_renderer,
            TextLayer::Overlay(_) => &mut resources.overlay_text_renderer,
        };
        renderer
            .prepare_with_custom(
                device,
                queue,
                font_system,
                &mut resources.text_atlas,
                &resources.viewport,
                areas,
                swash_cache,
                blocks::rasterize,
            )
            .map_err(|error| RenderError::Text(error.to_string()))?;
        Ok(())
    }

    /// Returns the number of texts to draw.
    fn prepare_glass(
        &mut self,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        glass: &[GlassText],
        frame: u64,
    ) -> Result<u32, RenderError> {
        let glass = &glass[..glass.len().min(MAX_GLASS)];
        if glass.is_empty() {
            return Ok(0);
        }
        let texts: Vec<_> = glass
            .iter()
            .enumerate()
            .map(|(index, glass)| TextRun {
                color: glass::channel_color(index),
                ..glass.text.clone()
            })
            .collect();
        self.prepare_text(format, width, height, &texts, frame, TextLayer::Glass)?;
        let instances: Vec<_> = glass
            .iter()
            .enumerate()
            .map(|(index, glass)| {
                let text = &glass.text;
                let cached = self.text_cache.get(&TextKey::new(text));
                let [width, height] = cached.map_or([0.0; 2], |c| [c.width, c.height]);
                let left = text.align.left(text.x, width);
                GlassInstance::new(index, glass, left, [width, height])
            })
            .collect();
        self.queue
            .write_buffer(&self.glass_buffer, 0, bytemuck::cast_slice(&instances));
        Ok(instances.len() as u32)
    }

    fn draw_scene(
        &mut self,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        scene: &Scene,
    ) -> Result<(), RenderError> {
        self.ensure_format_resources(format);
        let scene_overlay = scene.overlay.as_ref();
        self.overlay_cache.note_frame(scene_overlay.is_some());
        self.glass_cache.note_frame(!scene.glass.is_empty());

        self.rect_data.clear();
        self.rect_data
            .extend(scene.shapes.iter().map(RectInstance::from_shape));
        let shape_count = self.rect_data.len();
        self.rect_data
            .extend(scene.rects.iter().map(RectInstance::from_shape));
        let base_rect_count = self.rect_data.len();
        if let Some(overlay) = scene_overlay {
            self.rect_data
                .extend(overlay.rects.iter().map(RectInstance::from_shape));
        }
        let rect_bytes = (self.rect_data.len() as u64)
            .saturating_mul(std::mem::size_of::<RectInstance>() as u64);
        if rect_bytes > self.rect_buffer_size {
            let new_size = rect_bytes.next_power_of_two().max(4096);
            self.rect_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mlock rect instances"),
                size: new_size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.rect_buffer_size = new_size;
        }
        if !self.rect_data.is_empty() {
            self.queue
                .write_buffer(&self.rect_buffer, 0, bytemuck::cast_slice(&self.rect_data));
        }

        self.icon_data.clear();
        self.icon_data
            .extend(scene.icons.iter().filter_map(IconInstance::from_icon));
        let base_icon_count = self.icon_data.len();
        if let Some(overlay) = scene_overlay {
            self.icon_data
                .extend(overlay.icons.iter().filter_map(IconInstance::from_icon));
        }
        let icon_bytes = (self.icon_data.len() as u64)
            .saturating_mul(std::mem::size_of::<IconInstance>() as u64);
        if icon_bytes > self.icon_buffer_size {
            let new_size = icon_bytes.next_power_of_two().max(4096);
            self.icon_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mlock icon instances"),
                size: new_size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.icon_buffer_size = new_size;
        }
        if !self.icon_data.is_empty() {
            self.queue
                .write_buffer(&self.icon_buffer, 0, bytemuck::cast_slice(&self.icon_data));
        }

        if let Some(overlay) = scene_overlay {
            let panel = PanelInstance::from_overlay(overlay);
            self.queue
                .write_buffer(&self.panel_buffer, 0, bytemuck::bytes_of(&panel));
        }

        let viewport = [width as f32, height as f32, 0.0, 0.0];
        self.queue
            .write_buffer(&self.viewport_buffer, 0, bytemuck::bytes_of(&viewport));

        let frame = self.text_frame;
        self.text_frame = self.text_frame.wrapping_add(1);
        self.prepare_text(format, width, height, &scene.texts, frame, TextLayer::Base)?;
        if let Some(overlay) = scene_overlay {
            self.prepare_text(
                format,
                width,
                height,
                &overlay.texts,
                frame,
                TextLayer::Overlay(&overlay.panel),
            )?;
        }
        let glass_count = self.prepare_glass(format, width, height, &scene.glass, frame)?;
        let images = self.images.prepare(&self.queue, &scene.images);
        self.backdrop
            .prepare(&self.device, &self.queue, format, width, height, scene);

        let Self {
            device,
            queue,
            formats,
            rect_buffer,
            icon_buffer,
            panel_buffer,
            viewport_bind_group,
            backdrop,
            overlay_renderer,
            overlay_cache,
            glass_cache,
            glass_buffer,
            images: Images {
                buffer: image_buffer,
                ..
            },
            ..
        } = self;
        let viewport_bind_group = &*viewport_bind_group;
        let resources = formats
            .get_mut(&format)
            .ok_or_else(|| RenderError::Surface("format resources are missing".into()))?;
        // The overlay blurs what is below it, which therefore goes into a texture first.
        let targets = scene_overlay
            .map(|_| overlay_cache.targets(device, overlay_renderer, format, width, height));
        let draw_shapes =
            |pass: &mut wgpu::RenderPass, rects: Range<usize>, icons: Range<usize>| {
                pass.set_bind_group(0, Some(viewport_bind_group), &[]);
                if !rects.is_empty() {
                    pass.set_pipeline(&resources.rect_pipeline);
                    pass.set_vertex_buffer(0, rect_buffer.slice(..));
                    pass.draw(0..4, rects.start as u32..rects.end as u32);
                }
                if !icons.is_empty() {
                    pass.set_pipeline(&resources.icon_pipeline);
                    pass.set_vertex_buffer(0, icon_buffer.slice(..));
                    pass.draw(0..4, icons.start as u32..icons.end as u32);
                }
            };
        let text_error = |error: glyphon::RenderError| RenderError::Text(error.to_string());

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mlock-render"),
        });
        let clear = clear_color(scene.background);
        let glass = (glass_count > 0)
            .then(|| glass_cache.targets(device, overlay_renderer, format, width, height));
        if let Some(glass) = glass {
            let view = &glass.base_view;
            let mut pass = begin_pass(&mut encoder, "mlock backdrop pass", view, clear);
            backdrop.draw(&mut pass, format, scene.backdrop.image);
            drop(pass);
            overlay_renderer.blur(&mut encoder, glass);
        }
        let mask = glass.and_then(|glass| glass.mask.as_ref());
        if let Some((view, _)) = mask {
            let clear = wgpu::Color::TRANSPARENT;
            let mut pass = begin_pass(&mut encoder, "mlock glass mask pass", view, clear);
            resources
                .glass_text_renderer
                .render(&resources.text_atlas, &resources.viewport, &mut pass)
                .map_err(text_error)?;
        }
        {
            let view = targets.map_or(target, |targets| &targets.base_view);
            let mut pass = begin_pass(&mut encoder, "mlock base pass", view, clear);
            if let (Some(glass), Some((_, mask))) = (glass, mask) {
                pass.set_pipeline(&resources.blit_pipeline);
                pass.set_bind_group(0, Some(&glass.base_blit_bind), &[]);
                pass.draw(0..3, 0..1);
                draw_shapes(&mut pass, 0..shape_count, 0..0);
                pass.set_pipeline(&resources.glass_pipeline);
                pass.set_bind_group(0, Some(viewport_bind_group), &[]);
                pass.set_bind_group(1, Some(&glass.quarter_a_bind), &[]);
                pass.set_bind_group(2, Some(mask), &[]);
                pass.set_vertex_buffer(0, glass_buffer.slice(..));
                pass.draw(0..4, 0..glass_count);
            } else {
                backdrop.draw(&mut pass, format, scene.backdrop.image);
                draw_shapes(&mut pass, 0..shape_count, 0..0);
            }
            draw_shapes(&mut pass, shape_count..base_rect_count, 0..0);
            pass.set_pipeline(&resources.image_pipeline);
            pass.set_vertex_buffer(0, image_buffer.slice(..));
            for (index, texture) in (0..).zip(&images) {
                pass.set_bind_group(1, Some(texture), &[]);
                pass.draw(0..4, index..index + 1);
            }
            draw_shapes(&mut pass, 0..0, 0..base_icon_count);
            resources
                .text_renderer
                .render(&resources.text_atlas, &resources.viewport, &mut pass)
                .map_err(text_error)?;
        }
        if let Some(targets) = targets {
            overlay_renderer.blur(&mut encoder, targets);
            let clear = wgpu::Color::TRANSPARENT;
            let mut pass = begin_pass(&mut encoder, "mlock overlay pass", target, clear);
            pass.set_pipeline(&resources.blit_pipeline);
            pass.set_bind_group(0, Some(&targets.base_blit_bind), &[]);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&resources.panel_pipeline);
            pass.set_bind_group(0, Some(viewport_bind_group), &[]);
            pass.set_bind_group(1, Some(&targets.quarter_a_bind), &[]);
            pass.set_vertex_buffer(0, panel_buffer.slice(..));
            pass.draw(0..4, 0..1);
            draw_shapes(
                &mut pass,
                base_rect_count..self.rect_data.len(),
                base_icon_count..self.icon_data.len(),
            );
            resources
                .overlay_text_renderer
                .render(&resources.text_atlas, &resources.viewport, &mut pass)
                .map_err(text_error)?;
        }
        queue.submit(Some(encoder.finish()));
        resources.text_atlas.trim();

        self.evict_text_cache(frame);
        Ok(())
    }

    fn evict_text_cache(&mut self, frame: u64) {
        self.text_cache
            .retain(|_, entry| frame.saturating_sub(entry.last_used) < 8);
    }
}

fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn clear_color(color: mlock_core::Color) -> wgpu::Color {
    let channel = |value: f32| {
        if value.is_finite() {
            f64::from(value.clamp(0.0, 1.0))
        } else {
            0.0
        }
    };
    let alpha = channel(color.a);
    wgpu::Color {
        r: channel(color.r) * alpha,
        g: channel(color.g) * alpha,
        b: channel(color.b) * alpha,
        a: alpha,
    }
}

fn glyphon_color(color: mlock_core::Color) -> glyphon::Color {
    let channel = |value: f32| {
        if value.is_finite() {
            (value.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    glyphon::Color::rgba(
        channel(color.r),
        channel(color.g),
        channel(color.b),
        channel(color.a),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, OnceLock};

    use mlock_core::{
        BackdropInputs, Color, Icon, IconKind, Overlay, RectShape, Scene, TextAlign, TextRun,
    };

    use mlock_core::{Shadow, scene::TextLayout};

    use super::*;

    static RENDERER: OnceLock<Mutex<Renderer>> = OnceLock::new();

    fn renderer() -> MutexGuard<'static, Renderer> {
        let cell = RENDERER.get_or_init(|| {
            Mutex::new(Renderer::new().expect("Vulkan renderer must be available for tests"))
        });
        match cell.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn render(scene: &Scene, width: u32, height: u32) -> Vec<u8> {
        renderer()
            .render_to_image(scene, width, height)
            .expect("offscreen render")
    }

    fn pixel(image: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let index = ((y * width + x) * 4) as usize;
        [
            image[index],
            image[index + 1],
            image[index + 2],
            image[index + 3],
        ]
    }

    fn solid_rect(x: f32, y: f32, width: f32, height: f32, fill: Color) -> RectShape {
        RectShape {
            x,
            y,
            width,
            height,
            radius: 0.0,
            fill,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        }
    }

    fn scene(background: Color, rects: Vec<RectShape>, texts: Vec<TextRun>) -> Scene {
        Scene {
            background,
            backdrop: Default::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            icons: Vec::new(),
            overlay: None,
            rects,
            texts,
        }
    }

    fn icon_scene(background: Color, icons: Vec<Icon>) -> Scene {
        Scene {
            background,
            backdrop: Default::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            icons,
            overlay: None,
            rects: Vec::new(),
            texts: Vec::new(),
        }
    }

    struct BackdropGuard(MutexGuard<'static, Renderer>);

    impl BackdropGuard {
        fn new() -> Self {
            Self(renderer())
        }
    }

    impl std::ops::Deref for BackdropGuard {
        type Target = Renderer;

        fn deref(&self) -> &Renderer {
            &self.0
        }
    }

    impl std::ops::DerefMut for BackdropGuard {
        fn deref_mut(&mut self) -> &mut Renderer {
            &mut self.0
        }
    }

    impl Drop for BackdropGuard {
        fn drop(&mut self) {
            let _ = self.0.set_backdrop(Backdrop::None);
        }
    }

    fn backdrop_scene(background: Color, inputs: BackdropInputs) -> Scene {
        Scene {
            background,
            backdrop: inputs,
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            icons: Vec::new(),
            overlay: None,
            rects: Vec::new(),
            texts: Vec::new(),
        }
    }

    fn wallpaper_from_colors(colours: impl Fn(u32, u32) -> [u8; 4]) -> wallpaper::Picture {
        let mut rgba =
            Vec::with_capacity((wallpaper::WIDTH as usize) * (wallpaper::HEIGHT as usize) * 4);
        for y in 0..wallpaper::HEIGHT {
            for x in 0..wallpaper::WIDTH {
                rgba.extend_from_slice(&colours(x, y));
            }
        }
        wallpaper::Picture {
            rgba,
            width: wallpaper::WIDTH,
            height: wallpaper::HEIGHT,
        }
    }

    fn assert_pixel_near(got: [u8; 4], expected: [u8; 4], tolerance: u8) {
        for channel in 0..4 {
            assert!(
                got[channel].abs_diff(expected[channel]) <= tolerance,
                "pixel {got:?} differs from {expected:?} by more than {tolerance}"
            );
        }
    }

    #[test]
    fn background_corner_is_exact() {
        let background = Color::rgb8(18, 52, 86);
        let image = render(&scene(background, Vec::new(), Vec::new()), 64, 48);
        assert_eq!(image.len(), 64 * 48 * 4);
        for (x, y) in [(0, 0), (63, 0), (0, 47), (63, 47), (32, 24)] {
            assert_eq!(
                pixel(&image, 64, x, y),
                [18, 52, 86, 255],
                "pixel at ({x}, {y})"
            );
        }
    }

    #[test]
    fn filled_rect_centre_and_outside() {
        let background = Color::rgb8(0, 0, 0);
        let fill = Color::rgb8(255, 0, 0);
        let rect = solid_rect(20.0, 20.0, 60.0, 40.0, fill);
        let image = render(&scene(background, vec![rect], Vec::new()), 100, 80);
        assert_eq!(pixel(&image, 100, 50, 40), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 100, 22, 40), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 100, 5, 5), [0, 0, 0, 255]);
        assert_eq!(pixel(&image, 100, 90, 70), [0, 0, 0, 255]);
        assert_eq!(pixel(&image, 100, 50, 10), [0, 0, 0, 255]);
    }

    #[test]
    fn rounded_corner_is_background_and_edge_middle_is_fill() {
        let background = Color::rgb8(0, 0, 0);
        let fill = Color::rgb8(255, 255, 255);
        let rect = RectShape {
            x: 20.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
            radius: 40.0,
            fill,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        };
        let image = render(&scene(background, vec![rect], Vec::new()), 140, 140);
        // Inside the bounding box corner, but outside the rounded shape.
        assert_eq!(pixel(&image, 140, 21, 21), [0, 0, 0, 255]);
        assert_eq!(pixel(&image, 140, 118, 118), [0, 0, 0, 255]);
        // Middle of the straight top edge is filled.
        assert_eq!(pixel(&image, 140, 70, 25), [255, 255, 255, 255]);
        assert_eq!(pixel(&image, 140, 70, 70), [255, 255, 255, 255]);
    }

    #[test]
    fn border_is_drawn_inside_the_edge() {
        let background = Color::rgb8(0, 0, 0);
        let fill = Color::rgb8(255, 255, 255);
        let border = Color::rgb8(255, 0, 0);
        let rect = RectShape {
            x: 20.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
            radius: 0.0,
            fill,
            border_width: 8.0,
            border,
        };
        let image = render(&scene(background, vec![rect], Vec::new()), 140, 140);
        // A few pixels inside the left and right edges are border.
        assert_eq!(pixel(&image, 140, 23, 70), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 140, 117, 70), [255, 0, 0, 255]);
        // The centre is fill, and pixels outside the edge are background.
        assert_eq!(pixel(&image, 140, 70, 70), [255, 255, 255, 255]);
        assert_eq!(pixel(&image, 140, 17, 70), [0, 0, 0, 255]);
    }

    fn bright_bounds(image: &[u8], width: u32, height: u32) -> Option<(u32, u32, u32, u32, usize)> {
        let mut bounds: Option<(u32, u32, u32, u32, usize)> = None;
        for y in 0..height {
            for x in 0..width {
                if pixel(image, width, x, y)[0] > 16 {
                    bounds = Some(match bounds {
                        Some((min_x, min_y, max_x, max_y, count)) => (
                            min_x.min(x),
                            min_y.min(y),
                            max_x.max(x),
                            max_y.max(y),
                            count + 1,
                        ),
                        None => (x, y, x, y, 1),
                    });
                }
            }
        }
        bounds
    }

    fn centered_run(text: &str, x: f32, y: f32) -> TextRun {
        TextRun {
            max_width: None,
            text: text.into(),
            x,
            y,
            size: 32.0,
            family: "sans-serif".into(),
            axes: Axes::default(),
            weight: 400,
            color: Color::rgb8(255, 255, 255),
            align: TextAlign::Center,
            layout: TextLayout::default(),
        }
    }

    #[test]
    fn block_characters_join_without_gaps() {
        let mut run = centered_run("█▀█\n███\n▄▄▄", 60.3, 50.7);
        run.family = "monospace".into();
        run.size = 21.3;
        run.color = run.color.fade(0.5);
        run.layout.is_grid = true;
        for line_height in [0.84, 1.17, 1.5] {
            run.layout.line_height = line_height;
            let image = render(
                &scene(Color::rgb8(0, 0, 0), Vec::new(), vec![run.clone()]),
                120,
                120,
            );
            let (left, top, right, bottom, _) = bright_bounds(&image, 120, 120).unwrap();
            let cell = run.size * line_height;
            assert!(((bottom - top + 1) as f32 - 3.0 * cell).abs() <= 1.0);
            // The middle line is solid, without darker or lighter seams.
            let fill = pixel(&image, 120, left, top);
            let y = (50.7_f32).round() as u32;
            assert!((left..=right).all(|x| pixel(&image, 120, x, y) == fill));
            assert!(
                (top..top + (2.0 * cell) as u32 - 1).all(|y| pixel(&image, 120, left, y) == fill)
            );
        }
    }

    #[test]
    fn lines_are_stacked_around_the_middle() {
        let render_text = |text: &str, lines| {
            let mut run = centered_run(text, 200.0, 100.0);
            run.layout.lines = lines;
            let scene = scene(Color::rgb8(0, 0, 0), Vec::new(), vec![run]);
            let image = render(&scene, 400, 200);
            bright_bounds(&image, 400, 200).unwrap()
        };
        let one = render_text("HHHH", TextAlign::Center);
        let two = render_text("HHHH\nHHHH", TextAlign::Center);
        assert_eq!((one.0, one.2), (two.0, two.2));
        let height = |bounds: (u32, u32, u32, u32, usize)| bounds.3 - bounds.1;
        assert!((height(two) - height(one)).abs_diff(38) <= 1);
        assert!((one.1 + one.3).abs_diff(two.1 + two.3) <= 2);
        // Only the lines move, within the same width.
        let ink = |lines| render_text("HHHHHH\nH", lines);
        let (left, right) = (ink(TextAlign::Left), ink(TextAlign::Right));
        assert_eq!((left.0, left.2), (right.0, right.2));
    }

    #[test]
    fn text_changes_pixels_near_anchor() {
        let background = Color::rgb8(0, 0, 0);
        let width = 320;
        let height = 120;
        let run = TextRun {
            align: TextAlign::Left,
            x: 40.0,
            y: 60.0,
            ..centered_run("Hello", 40.0, 60.0)
        };

        let without = render(&scene(background, Vec::new(), Vec::new()), width, height);
        let with = render(&scene(background, Vec::new(), vec![run]), width, height);
        assert_ne!(with, without);

        let (min_x, min_y, max_x, max_y, count) =
            bright_bounds(&with, width, height).expect("text should draw pixels");
        assert!(count > 50, "expected many glyph pixels, got {count}");
        assert!((38..=50).contains(&min_x), "left edge at {min_x}");
        assert!((40..=80).contains(&min_y), "top edge at {min_y}");
        assert!(max_x < 200, "text extends too far right to {max_x}");
        assert!(max_y < 90, "text extends too far down to {max_y}");
        assert_eq!(pixel(&with, width, 0, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(&with, width, width - 1, height - 1), [0, 0, 0, 255]);
    }

    #[test]
    fn centered_text_is_symmetric_around_anchor() {
        let background = Color::rgb8(0, 0, 0);
        let width = 400;
        let height = 120;
        let run = centered_run("Hamburgefonstiv", 200.0, 60.0);
        let image = render(&scene(background, Vec::new(), vec![run]), width, height);
        let (min_x, _min_y, max_x, _max_y, count) =
            bright_bounds(&image, width, height).expect("text should draw pixels");
        assert!(count > 100, "expected many glyph pixels, got {count}");
        let centre = (min_x as f32 + max_x as f32 + 1.0) * 0.5;
        assert!(
            (centre - 200.0).abs() <= 4.0,
            "ink extent {min_x}..={max_x} has centre {centre}, expected 200"
        );
    }

    #[test]
    fn offscreen_333x77_rows_are_tightly_packed() {
        let background = Color::rgb8(10, 20, 30);
        let fill = Color::rgb8(200, 100, 50);
        let rect = solid_rect(290.0, 72.0, 50.0, 10.0, fill);
        let image = render(&scene(background, vec![rect], Vec::new()), 333, 77);
        assert_eq!(image.len(), 333 * 77 * 4);
        assert_eq!(pixel(&image, 333, 0, 0), [10, 20, 30, 255]);
        assert_eq!(pixel(&image, 333, 332, 76), [200, 100, 50, 255]);
        assert_eq!(pixel(&image, 333, 0, 76), [10, 20, 30, 255]);
        assert_eq!(pixel(&image, 333, 332, 0), [10, 20, 30, 255]);
        assert_eq!(pixel(&image, 333, 332, 71), [10, 20, 30, 255]);
        assert_eq!(pixel(&image, 333, 332, 72), [200, 100, 50, 255]);
        assert_eq!(pixel(&image, 333, 289, 76), [10, 20, 30, 255]);
        assert_eq!(pixel(&image, 333, 290, 76), [200, 100, 50, 255]);
    }

    #[test]
    fn no_backdrop_keeps_plain_background() {
        let mut renderer = BackdropGuard::new();
        renderer
            .set_backdrop(Backdrop::None)
            .expect("selecting no backdrop");
        let image = renderer
            .render_to_image(
                &backdrop_scene(Color::rgb8(12, 34, 56), BackdropInputs::default()),
                64,
                48,
            )
            .expect("offscreen render");
        assert_eq!(pixel(&image, 64, 0, 0), [12, 34, 56, 255]);
        assert_eq!(pixel(&image, 64, 63, 47), [12, 34, 56, 255]);
    }

    #[test]
    fn image_quadrants_appear_in_the_corners() {
        let mut renderer = BackdropGuard::new();
        let wallpaper = wallpaper_from_colors(|x, y| {
            match (x < wallpaper::WIDTH / 2, y < wallpaper::HEIGHT / 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 0, 255],
            }
        });
        renderer
            .set_backdrop(Backdrop::Images(vec![wallpaper]))
            .expect("valid image");
        let scene = backdrop_scene(Color::rgb8(0, 0, 0), BackdropInputs::default());
        let image = renderer
            .render_to_image(&scene, 1920, 1080)
            .expect("offscreen render");
        assert_eq!(pixel(&image, 1920, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 1920, 1919, 0), [0, 255, 0, 255]);
        assert_eq!(pixel(&image, 1920, 0, 1079), [0, 0, 255, 255]);
        assert_eq!(pixel(&image, 1920, 1919, 1079), [255, 255, 0, 255]);
    }

    /// Left and right half have the given Y, Cb and Cr.
    fn video_frame(width: u32, height: u32, left: [u8; 3], right: [u8; 3]) -> VideoFrame {
        let mut planes = Vec::new();
        for (channel, width, height) in [
            (0, width, height),
            (1, width.div_ceil(2), height.div_ceil(2)),
            (2, width.div_ceil(2), height.div_ceil(2)),
        ] {
            for x in (0..height).flat_map(|_| 0..width) {
                let colour = if x < width / 2 { left } else { right };
                planes.push(colour[channel]);
            }
        }
        VideoFrame {
            planes,
            width,
            height,
        }
    }

    #[test]
    fn video_shows_the_right_colours_and_its_latest_frame() {
        const ORANGE: [u8; 3] = [92, 101, 185];
        const WHITE: [u8; 3] = [235, 128, 128];
        let mut renderer = BackdropGuard::new();
        let scene = backdrop_scene(Color::rgb8(0, 0, 0), BackdropInputs::default());
        // Wider than the output, so cropped on both sides.
        renderer
            .set_backdrop(Backdrop::Video(video_frame(401, 101, ORANGE, WHITE)))
            .expect("valid frame");
        let image = renderer.render_to_image(&scene, 192, 108).expect("render");
        for (actual, expected) in pixel(&image, 192, 10, 50)
            .into_iter()
            .zip([192, 64, 32, 255])
        {
            assert!(actual.abs_diff(expected) <= 5, "{actual} {expected}");
        }
        assert_eq!(pixel(&image, 192, 180, 50), [255; 4]);

        renderer.update_video(&video_frame(401, 101, WHITE, WHITE));
        // Ignored: of another size, and incomplete.
        renderer.update_video(&video_frame(20, 10, ORANGE, ORANGE));
        let mut broken = video_frame(401, 101, ORANGE, ORANGE);
        broken.planes.pop();
        renderer.update_video(&broken);
        let image = renderer.render_to_image(&scene, 192, 108).expect("render");
        assert_eq!(pixel(&image, 192, 10, 50), [255; 4]);

        assert!(renderer.set_backdrop(Backdrop::Video(broken)).is_err());
        // Without a video there is nothing to update.
        renderer.update_video(&video_frame(401, 101, WHITE, WHITE));
        let image = renderer.render_to_image(&scene, 192, 108).expect("render");
        assert_eq!(pixel(&image, 192, 10, 50), [0, 0, 0, 255]);
    }

    #[test]
    fn image_is_centre_cropped_in_portrait() {
        let mut renderer = BackdropGuard::new();
        let third = wallpaper::WIDTH / 3;
        let wallpaper = wallpaper_from_colors(|x, _y| {
            if x < third {
                [255, 0, 0, 255]
            } else if x < third * 2 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        renderer
            .set_backdrop(Backdrop::Images(vec![wallpaper]))
            .expect("valid image");
        let scene = backdrop_scene(Color::rgb8(0, 0, 0), BackdropInputs::default());
        let image = renderer
            .render_to_image(&scene, 540, 960)
            .expect("offscreen render");
        // Covering 540x960 from 1920x1080 shows only the centre 607.5 texture columns.
        for (x, y) in [(0, 0), (539, 0), (0, 959), (539, 959), (270, 480)] {
            assert_eq!(
                pixel(&image, 540, x, y),
                [0, 255, 0, 255],
                "portrait pixel ({x}, {y})"
            );
        }
    }

    #[test]
    fn dim_mixes_backdrop_towards_background() {
        let mut renderer = BackdropGuard::new();
        let shader =
            "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(1.0, 0.0, 0.0); }";
        renderer
            .set_backdrop(Backdrop::Shader(shader.into()))
            .expect("valid shader");
        for (dim, expected) in [
            (0.0, [255, 0, 0, 255]),
            (0.5, [128, 0, 128, 255]),
            (1.0, [0, 0, 255, 255]),
        ] {
            let scene = backdrop_scene(
                Color::rgb8(0, 0, 255),
                BackdropInputs {
                    image: 0,
                    time: 0.0,
                    typing_energy: 0.0,
                    dim,
                },
            );
            let image = renderer
                .render_to_image(&scene, 16, 16)
                .expect("offscreen render");
            assert_pixel_near(pixel(&image, 16, 8, 8), expected, 1);
        }

        let scene = backdrop_scene(
            Color::rgb8(0, 0, 255),
            BackdropInputs {
                image: 0,
                time: f32::NAN,
                typing_energy: f32::NAN,
                dim: f32::NAN,
            },
        );
        let image = renderer
            .render_to_image(&scene, 16, 16)
            .expect("offscreen render");
        assert_pixel_near(pixel(&image, 16, 8, 8), [255, 0, 0, 255], 1);
    }

    #[test]
    fn shader_gradient_and_typing_energy() {
        let mut renderer = BackdropGuard::new();
        let shader = "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(position / u.u_resolution, u.u_typing_energy); }";
        renderer
            .set_backdrop(Backdrop::Shader(shader.into()))
            .expect("valid shader");
        let scene = backdrop_scene(
            Color::rgb8(0, 0, 0),
            BackdropInputs {
                image: 0,
                time: 0.0,
                typing_energy: 0.75,
                dim: 0.0,
            },
        );
        let image = renderer
            .render_to_image(&scene, 64, 48)
            .expect("offscreen render");
        assert_pixel_near(pixel(&image, 64, 16, 12), [66, 66, 191, 255], 2);
        assert_pixel_near(pixel(&image, 64, 48, 36), [193, 194, 191, 255], 2);

        for (energy, blue) in [(-1.0, 0), (2.0, 255), (f32::NAN, 0)] {
            let scene = backdrop_scene(
                Color::rgb8(0, 0, 0),
                BackdropInputs {
                    image: 0,
                    time: 0.0,
                    typing_energy: energy,
                    dim: 0.0,
                },
            );
            let image = renderer
                .render_to_image(&scene, 32, 24)
                .expect("offscreen render");
            assert_pixel_near(pixel(&image, 32, 16, 12), [131, 133, blue, 255], 2);
        }
    }

    #[test]
    fn shader_time_changes_output() {
        let mut renderer = BackdropGuard::new();
        let shader = "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(u.u_time, 0.0, 0.0); }";
        renderer
            .set_backdrop(Backdrop::Shader(shader.into()))
            .expect("valid shader");
        let mut render_time = |time: f32| {
            let scene = backdrop_scene(
                Color::rgb8(0, 0, 0),
                BackdropInputs {
                    image: 0,
                    time,
                    typing_energy: 0.0,
                    dim: 0.0,
                },
            );
            renderer
                .render_to_image(&scene, 16, 16)
                .expect("offscreen render")
        };
        let early = render_time(0.25);
        let late = render_time(0.75);
        assert_pixel_near(pixel(&early, 16, 8, 8), [64, 0, 0, 255], 1);
        assert_pixel_near(pixel(&late, 16, 8, 8), [191, 0, 0, 255], 1);
        assert_ne!(early, late);
    }

    #[test]
    fn invalid_shaders_are_rejected_and_leave_renderer_usable() {
        let mut renderer = BackdropGuard::new();
        let red =
            "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(1.0, 0.0, 0.0); }";
        renderer
            .set_backdrop(Backdrop::Shader(red.into()))
            .expect("valid shader");
        let plain = backdrop_scene(Color::rgb8(7, 8, 9), BackdropInputs::default());
        let image = renderer
            .render_to_image(&plain, 16, 16)
            .expect("offscreen render");
        assert_eq!(pixel(&image, 16, 8, 8), [255, 0, 0, 255]);

        for source in [
            "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(1.0, 0.0, 0.0);",
            "fn not_background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(1.0); }",
            "fn background(position: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0); }",
            "fn background() -> vec3<f32> { return vec3<f32>(1.0); }",
        ] {
            let result = renderer.set_backdrop(Backdrop::Shader(source.into()));
            assert!(
                matches!(result, Err(RenderError::Shader(_))),
                "expected shader error for: {source}"
            );
            let image = renderer
                .render_to_image(&plain, 32, 24)
                .expect("normal frame after invalid shader");
            assert_eq!(
                pixel(&image, 32, 16, 12),
                [7, 8, 9, 255],
                "invalid shader must not leave a backdrop: {source}"
            );
        }
    }

    #[test]
    fn rects_draw_on_top_of_backdrop() {
        let mut renderer = BackdropGuard::new();
        let shader =
            "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(1.0, 0.0, 0.0); }";
        renderer
            .set_backdrop(Backdrop::Shader(shader.into()))
            .expect("valid shader");
        let rect = solid_rect(10.0, 10.0, 20.0, 20.0, Color::rgb8(0, 255, 0));
        let scene = Scene {
            background: Color::rgb8(0, 0, 0),
            backdrop: BackdropInputs::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            icons: Vec::new(),
            overlay: None,
            rects: vec![rect],
            texts: Vec::new(),
        };
        let image = renderer
            .render_to_image(&scene, 64, 48)
            .expect("offscreen render");
        assert_eq!(pixel(&image, 64, 2, 2), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 64, 20, 20), [0, 255, 0, 255]);
    }

    #[test]
    fn wrong_sized_image_is_an_error() {
        let mut renderer = BackdropGuard::new();
        let result = renderer.set_backdrop(Backdrop::Images(vec![wallpaper::Picture {
            rgba: vec![0; 16],
            width: 1920,
            height: 1080,
        }]));
        assert!(result.is_err());
        let scene = backdrop_scene(Color::rgb8(1, 2, 3), BackdropInputs::default());
        let image = renderer
            .render_to_image(&scene, 16, 16)
            .expect("normal frame after bad image");
        assert_eq!(pixel(&image, 16, 8, 8), [1, 2, 3, 255]);
    }

    fn gear_icon(size: f32, rotation: f32) -> Icon {
        Icon {
            kind: IconKind::Gear,
            x: 64.0,
            y: 64.0,
            size,
            rotation,
            color: Color::rgb8(255, 255, 255),
        }
    }

    fn image_differs_beyond(a: &[u8], b: &[u8], tolerance: u8) -> bool {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .any(|(left, right)| {
                left.iter()
                    .zip(right)
                    .any(|(&l, &r)| l.abs_diff(r) > tolerance)
            })
    }

    #[test]
    fn gear_icon_has_hole_ring_and_eight_fold_symmetry() {
        let background = Color::rgb8(0, 0, 0);
        let upright = render(
            &icon_scene(background, vec![gear_icon(96.0, 0.0)]),
            128,
            128,
        );
        assert_eq!(pixel(&upright, 128, 64, 64), [0, 0, 0, 255]);
        assert_eq!(pixel(&upright, 128, 84, 64), [255, 255, 255, 255]);

        let rotated = render(
            &icon_scene(
                background,
                vec![gear_icon(96.0, std::f32::consts::FRAC_PI_4)],
            ),
            128,
            128,
        );
        assert!(
            !image_differs_beyond(&upright, &rotated, 4),
            "a 45 degree rotation should keep the 8-tooth gear within tolerance"
        );

        let half_tooth = render(
            &icon_scene(
                background,
                vec![gear_icon(96.0, std::f32::consts::FRAC_PI_8)],
            ),
            128,
            128,
        );
        let changed = upright
            .as_chunks::<4>()
            .0
            .iter()
            .zip(half_tooth.as_chunks::<4>().0.iter())
            .filter(|(left, right)| {
                left.iter()
                    .zip(right.iter())
                    .any(|(&l, &r)| l.abs_diff(r) > 8)
            })
            .count();
        assert!(
            changed > 100,
            "a 22.5 degree rotation should move the teeth, changed {changed} pixels"
        );
    }

    #[test]
    fn check_icon_draws_and_invalid_icons_draw_nothing() {
        let background = Color::rgb8(0, 0, 0);
        let check = Icon {
            kind: IconKind::Check,
            x: 64.0,
            y: 64.0,
            size: 96.0,
            rotation: 0.0,
            color: Color::rgb8(255, 255, 255),
        };
        let image = render(&icon_scene(background, vec![check]), 128, 128);
        let bright = image
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] > 128)
            .count();
        assert!(bright > 100, "check icon drew {bright} bright pixels");

        let degenerate = [
            Icon { size: 0.0, ..check },
            Icon {
                size: -12.0,
                ..check
            },
            Icon {
                size: f32::NAN,
                ..check
            },
            Icon {
                x: f32::NAN,
                ..check
            },
            Icon {
                rotation: f32::NAN,
                ..check
            },
        ];
        for icon in degenerate {
            let image = render(&icon_scene(background, vec![icon]), 64, 64);
            assert!(
                image
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| *pixel == [0, 0, 0, 255]),
                "degenerate icon {icon:?} drew something"
            );
        }
    }

    fn overlay_panel(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        fill: Color,
    ) -> RectShape {
        RectShape {
            x,
            y,
            width,
            height,
            radius,
            fill,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        }
    }

    #[test]
    fn overlay_blurs_edge_inside_panel_and_keeps_outside_exact() {
        let background = Color::rgb8(0, 0, 0);
        let right_half = solid_rect(100.0, 0.0, 100.0, 200.0, Color::rgb8(255, 255, 255));
        let base_scene = scene(background, vec![right_half], Vec::new());
        let base_image = render(&base_scene, 200, 200);

        let tint = Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        let overlay = Overlay {
            panel: overlay_panel(50.0, 50.0, 100.0, 100.0, 16.0, tint),
            opacity: 1.0,
            rects: Vec::new(),
            icons: Vec::new(),
            texts: Vec::new(),
        };
        let image = render(
            &Scene {
                background,
                backdrop: Default::default(),
                shapes: Vec::new(),
                glass: Vec::new(),
                images: Vec::new(),
                rects: vec![right_half],
                icons: Vec::new(),
                texts: Vec::new(),
                overlay: Some(overlay),
            },
            200,
            200,
        );

        let centre = pixel(&image, 200, 100, 100);
        assert!(
            centre[0] > 40 && centre[0] < 215,
            "blurred edge should be grey, got {centre:?}"
        );
        assert_eq!(centre[1], centre[0]);
        assert_eq!(centre[2], centre[0]);
        let row: Vec<u8> = (90..110).map(|x| pixel(&image, 200, x, 100)[0]).collect();
        assert!(
            row.iter().any(|&value| value > 20 && value < 235),
            "row across the blurred edge is not smooth: {row:?}"
        );
        assert!(
            row.windows(2)
                .all(|pair| pair[0] <= pair[1].saturating_add(2)),
            "row across the blurred edge is not smooth: {row:?}"
        );

        for y in 0..200 {
            for x in 0..200 {
                if !(50..150).contains(&x) || !(50..150).contains(&y) {
                    assert_eq!(
                        pixel(&image, 200, x, y),
                        pixel(&base_image, 200, x, y),
                        "outside panel pixel ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn overlay_full_tint_gives_exact_fill_colour() {
        let fill = Color::rgb8(10, 120, 230);
        let overlay = Overlay {
            panel: overlay_panel(20.0, 20.0, 120.0, 120.0, 16.0, fill),
            opacity: 1.0,
            rects: Vec::new(),
            icons: Vec::new(),
            texts: Vec::new(),
        };
        let scene = Scene {
            background: Color::rgb8(0, 0, 0),
            backdrop: Default::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            rects: Vec::new(),
            icons: Vec::new(),
            texts: Vec::new(),
            overlay: Some(overlay),
        };
        let image = render(&scene, 160, 160);
        assert_eq!(pixel(&image, 160, 80, 80), [10, 120, 230, 255]);
    }

    #[test]
    fn overlay_opacity_zero_matches_base_and_half_is_between() {
        let background = Color::rgb8(0, 0, 0);
        let white = solid_rect(0.0, 0.0, 120.0, 120.0, Color::rgb8(255, 255, 255));
        let base_scene = scene(background, vec![white], Vec::new());
        let base_image = render(&base_scene, 120, 120);

        let panel = overlay_panel(20.0, 20.0, 80.0, 80.0, 12.0, Color::rgb8(200, 50, 10));
        let with_opacity = |opacity: f32| {
            let scene = Scene {
                background,
                backdrop: Default::default(),
                shapes: Vec::new(),
                glass: Vec::new(),
                images: Vec::new(),
                rects: vec![white],
                icons: Vec::new(),
                texts: Vec::new(),
                overlay: Some(Overlay {
                    panel,
                    opacity,
                    rects: Vec::new(),
                    icons: Vec::new(),
                    texts: Vec::new(),
                }),
            };
            render(&scene, 120, 120)
        };

        let zero = with_opacity(0.0);
        assert_eq!(zero, base_image);

        let full = with_opacity(1.0);
        assert_eq!(pixel(&full, 120, 60, 60), [200, 50, 10, 255]);
        let half = with_opacity(0.5);
        let half_pixel = pixel(&half, 120, 60, 60);
        assert_pixel_near(half_pixel, [228, 153, 133, 255], 2);
        for channel in 0..3 {
            assert!(
                half_pixel[channel] < 255
                    && half_pixel[channel] > pixel(&full, 120, 60, 60)[channel],
                "half opacity channel {channel} is not between base and full: {half_pixel:?}"
            );
        }
    }

    #[test]
    fn overlay_text_is_visible_while_base_text_is_hidden() {
        let background = Color::rgb8(0, 0, 0);
        let base_text = TextRun {
            x: 80.0,
            y: 100.0,
            ..centered_run("BASE", 80.0, 100.0)
        };
        let top_text = TextRun {
            x: 240.0,
            y: 100.0,
            ..centered_run("TOP", 240.0, 100.0)
        };
        let overlay = Overlay {
            panel: overlay_panel(10.0, 10.0, 300.0, 180.0, 0.0, Color::rgb8(0, 0, 0)),
            opacity: 1.0,
            rects: Vec::new(),
            icons: Vec::new(),
            texts: vec![top_text],
        };
        let scene = Scene {
            background,
            backdrop: Default::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            rects: Vec::new(),
            icons: Vec::new(),
            texts: vec![base_text],
            overlay: Some(overlay),
        };
        let image = render(&scene, 320, 200);

        for y in 0..200 {
            for x in 0..160 {
                assert!(
                    pixel(&image, 320, x, y)[0] < 16,
                    "base text should be hidden under the opaque panel at ({x}, {y})"
                );
            }
        }
        let mut bright = 0;
        for y in 0..200 {
            for x in 160..320 {
                if pixel(&image, 320, x, y)[0] > 128 {
                    bright += 1;
                }
            }
        }
        assert!(
            bright > 20,
            "overlay text should be visible, got {bright} bright pixels"
        );
    }

    #[test]
    fn overlay_icons_draw_above_panel_without_overwriting_base_icons() {
        let background = Color::rgb8(0, 0, 0);
        let base_icon = Icon {
            kind: IconKind::Check,
            x: 48.0,
            y: 64.0,
            size: 64.0,
            rotation: 0.0,
            color: Color::rgb8(0, 255, 0),
        };
        let top_icon = Icon {
            kind: IconKind::Gear,
            x: 160.0,
            y: 64.0,
            size: 64.0,
            rotation: 0.0,
            color: Color::rgb8(255, 0, 0),
        };
        let overlay = Overlay {
            panel: overlay_panel(96.0, 16.0, 128.0, 96.0, 0.0, Color::rgb8(0, 0, 0)),
            opacity: 1.0,
            rects: Vec::new(),
            icons: vec![top_icon],
            texts: Vec::new(),
        };
        let image = render(
            &Scene {
                background,
                backdrop: Default::default(),
                shapes: Vec::new(),
                glass: Vec::new(),
                images: Vec::new(),
                rects: Vec::new(),
                icons: vec![base_icon],
                texts: Vec::new(),
                overlay: Some(overlay),
            },
            256,
            128,
        );
        let mut green = 0;
        let mut red = 0;
        for y in 0..128 {
            for x in 0..256 {
                let pixel = pixel(&image, 256, x, y);
                if pixel[0] == 0 && pixel[1] > 128 && pixel[2] == 0 {
                    green += 1;
                }
                if pixel[0] > 128 && pixel[1] == 0 && pixel[2] == 0 {
                    red += 1;
                }
            }
        }
        assert!(green > 100, "base icon drew {green} green pixels");
        assert!(red > 100, "overlay icon drew {red} red pixels");
    }

    #[test]
    fn overlay_alternating_sizes_give_identical_pictures() {
        let scene = Scene {
            background: Color::rgb8(30, 60, 90),
            backdrop: Default::default(),
            shapes: Vec::new(),
            glass: Vec::new(),
            images: Vec::new(),
            rects: vec![solid_rect(
                0.0,
                0.0,
                200.0,
                100.0,
                Color::rgb8(255, 255, 255),
            )],
            icons: Vec::new(),
            texts: Vec::new(),
            overlay: Some(Overlay {
                panel: overlay_panel(10.0, 10.0, 80.0, 40.0, 8.0, Color::rgb8(200, 100, 50)),
                opacity: 0.75,
                rects: vec![solid_rect(20.0, 20.0, 20.0, 20.0, Color::rgb8(255, 0, 0))],
                icons: Vec::new(),
                texts: Vec::new(),
            }),
        };
        let first = render(&scene, 200, 100);
        let second = render(&scene, 100, 200);
        assert_eq!(second.len(), 100 * 200 * 4);
        let third = render(&scene, 200, 100);
        assert_eq!(first.len(), 200 * 100 * 4);
        assert_eq!(first, third);
    }

    #[test]
    fn glass_text_shows_the_blurred_backdrop_and_its_tint() {
        let (width, height) = (640, 360);
        let mut renderer = BackdropGuard::new();
        // Stripes that the blur mixes to an even grey, which the glass brightens.
        renderer
            .set_backdrop(Backdrop::Shader(
                "fn background(position: vec2<f32>) -> vec3<f32> { return vec3<f32>(step(4.0, position.x % 8.0)); }"
                    .into(),
            ))
            .unwrap();
        let mut render = |tint: f32, offset: [f32; 2], zoom: f32, shadow: f32| {
            let mut scene = backdrop_scene(Color::rgb8(0, 0, 0), BackdropInputs::default());
            scene.glass.push(GlassText {
                text: TextRun {
                    // A full block, so that its middle is certainly covered.
                    text: "\u{2588}".into(),
                    size: 200.0,
                    color: Color::rgb8(255, 0, 0).fade(tint),
                    ..centered_run("", 320.0, 180.0)
                },
                opacity: 1.0,
                offset,
                zoom,
                shadow: Shadow {
                    color: Color::rgb8(0, 0, 255).fade(shadow),
                    offset: [0.0, 40.0],
                    blur: 20.0,
                },
            });
            renderer.render_to_image(&scene, width, height).unwrap()
        };
        let rest = [0.0; 2];
        let clear = render(0.0, rest, 1.0, 0.0);
        for x in 316..324 {
            assert_pixel_near(pixel(&clear, width, x, 180), [215, 215, 215, 255], 6);
        }
        let outside = [
            pixel(&clear, width, 9, 180)[0],
            pixel(&clear, width, 13, 180)[0],
        ];
        assert_eq!(outside, [0, 255]);
        let tinted = render(1.0, rest, 1.0, 0.0);
        assert_pixel_near(pixel(&tinted, width, 320, 180), [255, 0, 0, 255], 1);
        let moved = render(1.0, [200.0, 0.0], 0.2, 0.0);
        assert_pixel_near(pixel(&moved, width, 520, 180), [255, 0, 0, 255], 1);
        let is_red = |x| pixel(&moved, width, x, 180)[..2] == [255, 0];
        assert!(!(270..370).any(is_red) && !(550..640).any(is_red));
        // The block ends somewhere above the lower edge, and the shadow 40 pixels further down.
        let column = |image: &[u8]| -> Vec<[u8; 4]> {
            (180..360).map(|y| pixel(image, width, 320, y)).collect()
        };
        let plain = column(&render(1.0, rest, 0.5, 0.0));
        let shaded = column(&render(1.0, rest, 0.5, 1.0));
        assert_eq!(plain[0], shaded[0], "none below the glass");
        let end = plain.iter().position(|p| p[..3] != [255, 0, 0]).unwrap();
        assert!(shaded[end + 5][2] > 200 && shaded[end + 5][0] < 60);
        assert_eq!(plain[end + 60], shaded[end + 60]);
    }

    #[test]
    fn pictures_have_rounded_corners_and_a_border() {
        let mut renderer = renderer();
        let picture = wallpaper::Picture {
            rgba: [[255, 0, 0, 255], [0, 0, 255, 255]].concat(),
            width: 2,
            height: 1,
        };
        renderer.set_image("a", Some(&picture));
        let shape = |name: &str, x| mlock_core::ImageShape {
            name: name.into(),
            x,
            y: 0.0,
            width: 40.0,
            height: 40.0,
            radius: 20.0,
            border_width: 4.0,
            border: Color::rgb8(0, 255, 0),
            opacity: 1.0,
        };
        let mut scene = backdrop_scene(Color::rgb8(0, 0, 0), BackdropInputs::default());
        let mut half = shape("a", 50.0);
        half.opacity = 0.5;
        scene.images = vec![shape("a", 0.0), shape("unknown", 0.0), half];
        let image = renderer.render_to_image(&scene, 100, 40).unwrap();
        let at = |x| pixel(&image, 100, x, 20);
        assert_eq!(pixel(&image, 100, 1, 1), [0, 0, 0, 255]);
        assert_eq!(
            [at(2), at(8), at(32)],
            [[0, 255, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255],]
        );
        assert_pixel_near(at(58), [128, 0, 0, 255], 1);

        renderer.set_image("a", None);
        let image = renderer.render_to_image(&scene, 100, 40).unwrap();
        assert_eq!(pixel(&image, 100, 8, 20), [0, 0, 0, 255]);
    }

    #[test]
    fn every_output_can_have_its_own_backdrop() {
        let mut renderer = BackdropGuard::new();
        let plain = |r, g| wallpaper::Picture {
            rgba: vec![r, g, 0, 255],
            width: 1,
            height: 1,
        };
        renderer
            .set_backdrop(Backdrop::Images(vec![plain(255, 0), plain(0, 255)]))
            .unwrap();
        for (image, expected) in [
            (0, [255, 0, 0, 255]),
            (1, [0, 255, 0, 255]),
            (9, [255, 0, 0, 255]),
        ] {
            let inputs = BackdropInputs {
                image,
                ..BackdropInputs::default()
            };
            let scene = backdrop_scene(Color::rgb8(0, 0, 0), inputs);
            let pixels = renderer.render_to_image(&scene, 30, 50).unwrap();
            assert_eq!(pixel(&pixels, 30, 15, 25), expected);
        }
        assert!(renderer.set_backdrop(Backdrop::Images(Vec::new())).is_err());
    }

    #[test]
    fn long_text_ends_within_its_room() {
        let text = TextRun {
            max_width: Some(100.0),
            align: TextAlign::Left,
            ..centered_run("A very long title that does not fit", 10.0, 20.0)
        };
        let image = render(
            &scene(Color::rgb8(0, 0, 0), Vec::new(), vec![text]),
            400,
            40,
        );
        let columns: Vec<_> = (0..400)
            .filter(|x| (0..40).any(|y| pixel(&image, 400, *x, y)[..3] != [0; 3]))
            .collect();
        let (first, last) = (columns[0], columns[columns.len() - 1]);
        assert!(first < 20 && (70..112).contains(&last), "{first}..{last}");
    }
}
