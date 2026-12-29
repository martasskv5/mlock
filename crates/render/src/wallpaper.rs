//! Decodes wallpapers into one small texture-ready image.

use std::path::Path;

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

/// Opaque `WIDTH` x `HEIGHT` RGBA8 pixels, rows tightly packed.
pub struct Wallpaper {
    pub rgba: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum WallpaperError {
    #[error("cannot read the wallpaper: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode the wallpaper: {0}")]
    Decode(#[from] image::ImageError),
}

/// Loads `path`, scales and centre-crops it to cover `WIDTH` x `HEIGHT`, and blurs it by `blur`
/// pixels. Slow; call it off the UI thread.
pub fn load(_path: &Path, _blur: f32) -> Result<Wallpaper, WallpaperError> {
    todo!()
}
