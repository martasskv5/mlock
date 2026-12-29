//! Decodes images into small, texture-ready ones.

use std::{
    io::{BufRead, Cursor, Seek},
    path::Path,
};

use image::{
    DynamicImage, ImageDecoder, ImageError, ImageReader, Limits, RgbaImage,
    error::{LimitError, LimitErrorKind},
    imageops,
    metadata::Orientation,
};

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

const MAX_DIMENSION: u32 = 16384;
/// Twice the pixels of an 8K image, so that a corrupt or absurd file cannot exhaust memory.
const MAX_PIXELS: u64 = 64 << 20;
const MAX_ALLOC: u64 = MAX_PIXELS * 8;
const MAX_BLUR: f32 = 200.0;

/// Premultiplied RGBA8 pixels, rows tightly packed.
#[derive(Clone)]
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    pub(crate) fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.rgba.len() as u64 == u64::from(self.width) * u64::from(self.height) * 4
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImageLoadError {
    #[error("cannot read the image: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode the image: {0}")]
    Decode(#[from] image::ImageError),
}

/// Loads an opaque `WIDTH` x `HEIGHT` wallpaper, cropped around its centre and blurred by `blur`
/// pixels. Slow; call it off the UI thread.
pub fn load(path: &Path, blur: f32) -> Result<Picture, ImageLoadError> {
    let image = decode(ImageReader::open(path)?)?;
    Ok(blurred(cover(image, WIDTH, HEIGHT, true), blur))
}

/// Decodes the content of an image file and crops it around its centre to `width` x `height`.
pub fn decode_cover(bytes: &[u8], width: u32, height: u32) -> Result<Picture, ImageLoadError> {
    let image = decode(ImageReader::new(Cursor::new(bytes)))?;
    Ok(blurred(cover(image, width, height, false), 0.0))
}

/// Makes a backdrop of a captured output, opaque and no larger than needed. `None` if the size does
/// not match the pixels.
pub fn from_capture(picture: Picture, blur: f32) -> Option<Picture> {
    if !picture.is_valid() {
        return None;
    }
    let (width, height) = (picture.width, picture.height);
    let mut image = RgbaImage::from_raw(width, height, picture.rgba)?;
    let shrink = f64::from(WIDTH) / f64::from(width.max(height));
    if shrink < 1.0 {
        let scaled = |side| (f64::from(side) * shrink).round().max(1.0) as u32;
        image = imageops::thumbnail(&image, scaled(width), scaled(height));
    }
    Some(blurred(image, blur))
}

fn decode<R: BufRead + Seek>(reader: ImageReader<R>) -> Result<DynamicImage, ImageLoadError> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    let mut reader = reader.with_guessed_format()?;
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    limits.reserve(decoder.total_bytes())?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        let kind = LimitErrorKind::DimensionError;
        return Err(ImageError::Limits(LimitError::from_kind(kind)).into());
    }
    // Reduced to 8 bits first, because rotating needs a second copy.
    let mut image = DynamicImage::ImageRgba8(DynamicImage::from_decoder(decoder)?.into_rgba8());
    image.apply_orientation(orientation);
    Ok(image)
}

fn cover(mut image: DynamicImage, width: u32, height: u32, is_opaque: bool) -> RgbaImage {
    let (sw, sh) = (image.width(), image.height());
    // `resize_to_fill` would allocate an absurdly wide or tall intermediate for extreme ratios.
    let scale = f64::max(
        f64::from(width) / f64::from(sw),
        f64::from(height) / f64::from(sh),
    );
    if f64::from(sw) * scale > f64::from(width) * 4.0
        || f64::from(sh) * scale > f64::from(height) * 4.0
    {
        image = if u64::from(sw) * u64::from(height) > u64::from(sh) * u64::from(width) {
            let crop_w = ((u64::from(sh) * u64::from(width)) / u64::from(height)).max(1) as u32;
            image.crop_imm((sw - crop_w) / 2, 0, crop_w, sh)
        } else {
            let crop_h = ((u64::from(sw) * u64::from(height)) / u64::from(width)).max(1) as u32;
            image.crop_imm(0, (sh - crop_h) / 2, sw, crop_h)
        };
    }

    let mut rgba = image.into_rgba8();
    for pixel in rgba.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
        if is_opaque {
            pixel[3] = 255;
        }
    }

    if (rgba.width(), rgba.height()) != (width, height) {
        let cover = f64::max(
            f64::from(width) / f64::from(rgba.width()),
            f64::from(height) / f64::from(rgba.height()),
        );
        let filter = if cover < 0.5 {
            image::imageops::FilterType::Triangle
        } else {
            image::imageops::FilterType::CatmullRom
        };
        rgba = DynamicImage::ImageRgba8(rgba)
            .resize_to_fill(width, height, filter)
            .into_rgba8();
    }
    rgba
}

fn blurred(mut image: RgbaImage, blur: f32) -> Picture {
    if blur.is_finite() && blur > 0.0 {
        image = imageops::fast_blur(&image, blur.min(MAX_BLUR) / 2.0);
        for pixel in image.pixels_mut() {
            pixel[3] = 255;
        }
    }
    Picture {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempPath(PathBuf);

    impl TempPath {
        fn new(test: &str, extension: &str) -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let name = format!(
                "mlock-render-{}-{}-{}.{}",
                std::process::id(),
                test,
                id,
                extension
            );
            Self(std::env::temp_dir().join(name))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn save(image: &RgbaImage, path: &Path, format: ImageFormat) {
        image.save_with_format(path, format).unwrap();
    }

    fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 4] {
        let index = ((y * WIDTH + x) * 4) as usize;
        [
            image[index],
            image[index + 1],
            image[index + 2],
            image[index + 3],
        ]
    }

    fn assert_output_shape(wallpaper: &Picture) {
        assert_eq!(wallpaper.rgba.len(), (WIDTH * HEIGHT * 4) as usize);
        assert!(
            wallpaper
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }

    #[test]
    fn output_is_opaque_rgba_of_exact_size() {
        let temp = TempPath::new("opaque", "png");
        let image = RgbaImage::from_pixel(64, 64, Rgba([20, 40, 60, 255]));
        save(&image, temp.path(), ImageFormat::Png);

        let wallpaper = load(temp.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2),
            [20, 40, 60, 255]
        );
    }

    #[test]
    fn wide_image_center_crop_keeps_center() {
        let temp = TempPath::new("wide", "png");
        let mut image = RgbaImage::from_pixel(2300, HEIGHT, Rgba([0, 255, 0, 255]));
        for y in 0..HEIGHT {
            for x in 0..100 {
                image.put_pixel(x, y, Rgba([255, 0, 0, 255]));
                image.put_pixel(2300 - 1 - x, y, Rgba([0, 0, 255, 255]));
            }
        }
        save(&image, temp.path(), ImageFormat::Png);

        let wallpaper = load(temp.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        assert_eq!(pixel(&wallpaper.rgba, 0, HEIGHT / 2), [0, 255, 0, 255]);
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH - 1, HEIGHT / 2),
            [0, 255, 0, 255]
        );
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2),
            [0, 255, 0, 255]
        );
    }

    #[test]
    fn tall_image_center_crop_keeps_center() {
        let temp = TempPath::new("tall", "png");
        let mut image = RgbaImage::from_pixel(WIDTH, 2300, Rgba([0, 255, 0, 255]));
        for y in 0..100 {
            for x in 0..WIDTH {
                image.put_pixel(x, y, Rgba([255, 0, 0, 255]));
                image.put_pixel(x, 2300 - 1 - y, Rgba([0, 0, 255, 255]));
            }
        }
        save(&image, temp.path(), ImageFormat::Png);

        let wallpaper = load(temp.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        assert_eq!(pixel(&wallpaper.rgba, WIDTH / 2, 0), [0, 255, 0, 255]);
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT - 1),
            [0, 255, 0, 255]
        );
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2),
            [0, 255, 0, 255]
        );
    }

    #[test]
    fn transparent_image_composites_over_black() {
        let temp = TempPath::new("transparent", "png");
        let image = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 0]));
        save(&image, temp.path(), ImageFormat::Png);

        let wallpaper = load(temp.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2),
            [0, 0, 0, 255]
        );
        assert_eq!(pixel(&wallpaper.rgba, 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn content_format_wins_over_extension() {
        let temp = TempPath::new("png-as-jpg", "jpg");
        let image = RgbaImage::from_pixel(32, 32, Rgba([10, 200, 30, 255]));
        save(&image, temp.path(), ImageFormat::Png);

        let wallpaper = load(temp.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        assert_eq!(
            pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2),
            [10, 200, 30, 255]
        );
    }

    #[test]
    fn blur_smooths_hard_edge_and_keeps_uniform_image_uniform() {
        let edge_path = TempPath::new("edge", "png");
        let mut edge = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([0, 0, 0, 255]));
        for y in 0..HEIGHT {
            for x in 0..WIDTH / 2 {
                edge.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        save(&edge, edge_path.path(), ImageFormat::Png);

        let blurred = load(edge_path.path(), 40.0).unwrap();
        assert_output_shape(&blurred);
        let left = pixel(&blurred.rgba, 4, HEIGHT / 2)[0];
        let mid = pixel(&blurred.rgba, WIDTH / 2, HEIGHT / 2)[0];
        let right = pixel(&blurred.rgba, WIDTH - 5, HEIGHT / 2)[0];
        assert!(left > 240, "far left should stay bright, got {left}");
        assert!(right < 15, "far right should stay dark, got {right}");
        assert!((30..=225).contains(&mid), "edge should be grey, got {mid}");

        let uniform_path = TempPath::new("uniform", "png");
        let uniform = RgbaImage::from_pixel(128, 128, Rgba([40, 80, 120, 255]));
        save(&uniform, uniform_path.path(), ImageFormat::Png);

        let blurred = load(uniform_path.path(), 40.0).unwrap();
        assert_output_shape(&blurred);
        assert!(
            blurred
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [40, 80, 120]),
            "a uniform image must stay uniform after blur"
        );
    }

    #[test]
    fn extreme_sizes_work() {
        let tiny_path = TempPath::new("tiny", "png");
        let tiny = RgbaImage::from_pixel(1, 1, Rgba([12, 34, 56, 255]));
        save(&tiny, tiny_path.path(), ImageFormat::Png);
        let wallpaper = load(tiny_path.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);

        let wide_path = TempPath::new("strip", "png");
        let mut strip = RgbaImage::from_pixel(5000, 3, Rgba([0, 0, 0, 255]));
        for y in 0..3 {
            for x in 2000..3000 {
                strip.put_pixel(x, y, Rgba([200, 100, 50, 255]));
            }
        }
        save(&strip, wide_path.path(), ImageFormat::Png);
        let wallpaper = load(wide_path.path(), 0.0).unwrap();
        assert_output_shape(&wallpaper);
        let centre = pixel(&wallpaper.rgba, WIDTH / 2, HEIGHT / 2);
        assert!(
            centre[0] > 150 && centre[1] > 60 && centre[2] > 20,
            "centre of the strip should be visible, got {centre:?}"
        );
    }

    #[test]
    fn missing_and_garbage_files_report_expected_errors() {
        let missing = TempPath::new("missing", "png");
        assert!(matches!(
            load(missing.path(), 0.0),
            Err(ImageLoadError::Io(_))
        ));

        let garbage = TempPath::new("garbage", "png");
        std::fs::write(garbage.path(), b"this is not an image").unwrap();
        assert!(matches!(
            load(garbage.path(), 0.0),
            Err(ImageLoadError::Decode(_))
        ));
    }

    #[test]
    fn covers_are_cropped_and_stay_transparent() {
        let mut image = RgbaImage::from_pixel(30, 10, Rgba([200, 0, 0, 128]));
        image.put_pixel(0, 0, Rgba([0, 255, 0, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        let picture = decode_cover(&bytes, 10, 10).unwrap();
        assert!(picture.is_valid() && (picture.width, picture.height) == (10, 10));
        assert_eq!(picture.rgba[..4], [100, 0, 0, 128]);
        assert!(decode_cover(b"no image", 10, 10).is_err());
    }

    #[test]
    fn captures_keep_their_shape() {
        let capture = |width: u32, height: u32| Picture {
            rgba: vec![255; (width * height * 4) as usize],
            width,
            height,
        };
        let picture = from_capture(capture(1440, 2560), 0.0).unwrap();
        assert_eq!((picture.width, picture.height), (1080, 1920));
        let picture = from_capture(capture(800, 600), 5.0).unwrap();
        assert!(picture.is_valid() && picture.width == 800);
        let broken = Picture {
            height: 601,
            ..capture(800, 600)
        };
        assert!(from_capture(broken, 0.0).is_none());
    }
}
