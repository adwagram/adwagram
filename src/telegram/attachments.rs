use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader, Rgb, RgbImage};
use libadwaita::glib;

const MAX_PHOTO_BYTES: usize = 10_000_000;
const MAX_DIMENSION_TOTAL: u32 = 9_500;
const MAX_ASPECT_RATIO: u32 = 20;

pub fn photo_output_path(account_id: &str) -> Result<PathBuf, String> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("System clock is invalid: {error}"))?
        .as_nanos();
    Ok(glib::user_cache_dir()
        .join("adwagram")
        .join("outgoing")
        .join(format!(
            "photo-{account_id}-{}-{timestamp}.jpg",
            std::process::id()
        )))
}

pub fn prepare_photo_as_jpeg(source: &Path, destination: &Path) -> Result<(), String> {
    let reader = ImageReader::open(source)
        .map_err(|error| format!("Could not open image: {error}"))?
        .with_guessed_format()
        .map_err(|error| format!("Could not detect image format: {error}"))?;
    let format = reader.format();
    let image = reader
        .decode()
        .map_err(|error| format!("Could not decode image: {error}"))?;

    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err("Image has invalid dimensions".to_owned());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create photo cache directory: {error}"))?;
    }
    if format == Some(ImageFormat::Jpeg)
        && fs::metadata(source)
            .map_err(|error| format!("Could not inspect image file: {error}"))?
            .len()
            <= MAX_PHOTO_BYTES as u64
        && width.saturating_add(height) <= MAX_DIMENSION_TOTAL
        && width <= height.saturating_mul(MAX_ASPECT_RATIO)
        && height <= width.saturating_mul(MAX_ASPECT_RATIO)
    {
        fs::copy(source, destination)
            .map_err(|error| format!("Could not copy image for upload: {error}"))?;
        return Ok(());
    }

    let image = to_opaque_rgb(image);
    let mut image = fit_photo_dimensions(image);
    let mut encoded = None;
    for _ in 0..10 {
        for quality in [85, 75, 65, 55, 45, 35] {
            let mut bytes = Vec::new();
            JpegEncoder::new_with_quality(&mut bytes, quality)
                .encode_image(&image)
                .map_err(|error| format!("Could not encode image as JPEG: {error}"))?;
            if bytes.len() <= MAX_PHOTO_BYTES {
                encoded = Some(bytes);
                break;
            }
        }
        if encoded.is_some() {
            break;
        }
        let (width, height) = image.dimensions();
        if width <= 64 || height <= 64 {
            break;
        }
        image = image::imageops::resize(
            &image,
            (width.saturating_mul(4) / 5).max(1),
            (height.saturating_mul(4) / 5).max(1),
            FilterType::Lanczos3,
        );
    }

    let encoded = encoded.ok_or_else(|| {
        "Image remains larger than the Telegram photo limit of 10 MB after compression".to_owned()
    })?;
    fs::write(destination, encoded)
        .map_err(|error| format!("Could not write converted photo: {error}"))
}

fn to_opaque_rgb(image: DynamicImage) -> RgbImage {
    if image.color().has_alpha() {
        let rgba = image.to_rgba8();
        let mut rgb = RgbImage::from_pixel(rgba.width(), rgba.height(), Rgb([255, 255, 255]));
        for (x, y, pixel) in rgba.enumerate_pixels() {
            let alpha = u16::from(pixel[3]);
            let inverse_alpha = 255 - alpha;
            rgb.put_pixel(
                x,
                y,
                Rgb([
                    composite_channel(pixel[0], alpha, inverse_alpha),
                    composite_channel(pixel[1], alpha, inverse_alpha),
                    composite_channel(pixel[2], alpha, inverse_alpha),
                ]),
            );
        }
        rgb
    } else {
        image.to_rgb8()
    }
}

fn composite_channel(channel: u8, alpha: u16, inverse_alpha: u16) -> u8 {
    ((u16::from(channel) * alpha + 255 * inverse_alpha) / 255) as u8
}

fn fit_photo_dimensions(image: RgbImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let dimension_sum = width.saturating_add(height);
    let scale = (MAX_DIMENSION_TOTAL as f64 / f64::from(dimension_sum)).min(1.0);
    let width = ((f64::from(width) * scale).round() as u32).max(1);
    let height = ((f64::from(height) * scale).round() as u32).max(1);
    let mut image = if scale < 1.0 {
        image::imageops::resize(&image, width, height, FilterType::Lanczos3)
    } else {
        image
    };

    let (width, height) = image.dimensions();
    if width > height.saturating_mul(MAX_ASPECT_RATIO) {
        let target_height = width.div_ceil(MAX_ASPECT_RATIO);
        let offset = (target_height - height) / 2;
        let mut canvas = RgbImage::from_pixel(width, target_height, Rgb([255, 255, 255]));
        image::imageops::replace(&mut canvas, &image, 0, i64::from(offset));
        image = canvas;
    } else if height > width.saturating_mul(MAX_ASPECT_RATIO) {
        let target_width = height.div_ceil(MAX_ASPECT_RATIO);
        let offset = (target_width - width) / 2;
        let mut canvas = RgbImage::from_pixel(target_width, height, Rgb([255, 255, 255]));
        image::imageops::replace(&mut canvas, &image, i64::from(offset), 0);
        image = canvas;
    }
    image
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use image::{GenericImageView, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

    use super::{fit_photo_dimensions, prepare_photo_as_jpeg};

    #[test]
    fn converts_png_to_a_jpeg_photo_input() {
        let directory = temp_test_directory();
        fs::create_dir_all(&directory).expect("create test directory");
        let source = directory.join("transparent.png");
        let destination = directory.join("photo.jpg");
        let image = RgbaImage::from_pixel(32, 24, Rgba([255, 0, 0, 128]));
        image
            .save_with_format(&source, ImageFormat::Png)
            .expect("write PNG fixture");

        prepare_photo_as_jpeg(&source, &destination).expect("convert PNG to JPEG");

        let bytes = fs::read(&destination).expect("read converted photo");
        assert!(bytes.starts_with(&[0xff, 0xd8]));
        let decoded = image::ImageReader::open(&destination)
            .expect("open converted photo")
            .with_guessed_format()
            .expect("detect JPEG")
            .decode()
            .expect("decode converted JPEG");
        assert_eq!(decoded.dimensions(), (32, 24));

        fs::remove_dir_all(directory).expect("remove test directory");
    }

    #[test]
    fn normalizes_common_raster_formats_to_jpeg() {
        let directory = temp_test_directory();
        fs::create_dir_all(&directory).expect("create test directory");
        let image = RgbImage::from_pixel(16, 16, Rgb([40, 80, 120]));
        for (index, format) in [
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Bmp,
            ImageFormat::Tiff,
        ]
        .into_iter()
        .enumerate()
        {
            let source = directory.join(format!("source-{index}"));
            let destination = directory.join(format!("photo-{index}.jpg"));
            image
                .save_with_format(&source, format)
                .expect("write source image");

            prepare_photo_as_jpeg(&source, &destination).expect("normalize image to JPEG");

            let bytes = fs::read(destination).expect("read normalized JPEG");
            assert!(bytes.starts_with(&[0xff, 0xd8]));
        }

        fs::remove_dir_all(directory).expect("remove test directory");
    }

    #[test]
    fn limits_photo_dimensions_and_extreme_aspect_ratios() {
        let image = RgbImage::from_pixel(10_000, 100, Rgb([10, 20, 30]));
        let fitted = fit_photo_dimensions(image);
        let (width, height) = fitted.dimensions();

        assert!(width + height <= 10_000);
        assert!(width <= height * 20);
        assert!(height <= width * 20);
    }

    fn temp_test_directory() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "adwagram-photo-test-{}-{timestamp}",
            std::process::id()
        ))
    }
}
