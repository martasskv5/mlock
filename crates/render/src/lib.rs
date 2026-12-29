//! The one Vulkan renderer shared by every mode and output.

use mlock_core::Scene;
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
    #[error("text rendering failed: {0}")]
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    Presented,
    /// Nothing was committed to the surface; try again later.
    Skipped,
}

/// Owns the only `wgpu::Instance` and `wgpu::Device`, the pipelines and the glyph atlas.
pub struct Renderer {}

/// The swapchain of one Wayland surface.
pub struct OutputSurface {}

impl Renderer {
    /// Opens the GPU without needing a surface, so failure is known before anything is locked.
    pub fn new() -> Result<Self, RenderError> {
        todo!()
    }

    /// # Safety
    /// Both handles must be valid and outlive the returned surface.
    pub unsafe fn create_surface(
        &mut self,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
        _width: u32,
        _height: u32,
    ) -> Result<OutputSurface, RenderError> {
        todo!()
    }

    /// Reconfigures the swapchain if the size changed. Zero dimensions are treated as one.
    pub fn resize(&mut self, _surface: &mut OutputSurface, _width: u32, _height: u32) {
        todo!()
    }

    /// Draws `scene` and presents it.
    pub fn render(
        &mut self,
        _surface: &mut OutputSurface,
        _scene: &Scene,
    ) -> Result<FrameOutcome, RenderError> {
        todo!()
    }

    /// Draws `scene` into an offscreen texture and returns tightly packed RGBA8 rows.
    pub fn render_to_image(
        &mut self,
        _scene: &Scene,
        _width: u32,
        _height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        todo!()
    }
}
