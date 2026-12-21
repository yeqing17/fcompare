//! Pixel-level image comparison with tolerance and a generated difference map.

use std::path::Path;

use image::{DynamicImage, ImageDecoder as _, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::error::{IoContext, Result};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageCompareOptions {
    /// Per-channel tolerance (0 = exact match, 255 = ignore all colour differences).
    pub tolerance: u8,
    /// Ignore the alpha channel while comparing.
    pub ignore_alpha: bool,
}

impl ImageCompareOptions {
    pub fn with_tolerance(mut self, tolerance: u8) -> Self {
        self.tolerance = tolerance;
        self
    }

    pub fn with_ignore_alpha(mut self, ignore: bool) -> Self {
        self.ignore_alpha = ignore;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawImage {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixels, row-major.
    pub rgba: Vec<u8>,
}

impl RawImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), width as usize * height as usize * 4);
        Self {
            width,
            height,
            rgba,
        }
    }

    pub fn from_rgba8(image: RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        Self {
            width,
            height,
            rgba: image.into_raw(),
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        let rgba = self.rgba.get(index..index + 4)?;
        Some([rgba[0], rgba[1], rgba[2], rgba[3]])
    }

    pub fn to_rgba_image(&self) -> RgbaImage {
        RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .expect("RawImage invariants guarantee a valid RGBA buffer")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageDiffStats {
    pub left_width: u32,
    pub left_height: u32,
    pub right_width: u32,
    pub right_height: u32,
    pub same_dimensions: bool,
    /// Dimensions of the aligned canvas (max of both sides).
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub total_pixels: u64,
    pub equal_pixels: u64,
    pub differing_pixels: u64,
    /// Largest absolute per-channel difference among overlapping pixels.
    pub max_channel_delta: u8,
    /// Mean absolute error across compared channels, in 0..=255.
    pub mean_absolute_error: f64,
    /// Percentage of canvas pixels that differ, in 0..=100.
    pub differing_percent: f64,
}

impl ImageDiffStats {
    pub fn is_identical(&self) -> bool {
        self.same_dimensions && self.differing_pixels == 0
    }
}

#[derive(Clone, Debug)]
pub struct ImageComparison {
    pub options: ImageCompareOptions,
    pub left: RawImage,
    pub right: RawImage,
    /// Aligned overlay: dimmed unchanged pixels, magenta for colour changes,
    /// orange for pixels that exist on only one side.
    pub diff: RawImage,
    pub stats: ImageDiffStats,
    /// File-level facts for the left input, when loaded from disk.
    pub left_metadata: Option<ImageFileMetadata>,
    /// File-level facts for the right input, when loaded from disk.
    pub right_metadata: Option<ImageFileMetadata>,
}

/// File-level details that are shown alongside (but do not change) the pixel comparison.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageFileMetadata {
    /// Short display name for the container format, for example `PNG` or `JPEG`.
    pub format: String,
    /// Colour type of the decoded image, using the image crate's variant name.
    pub decoded_color: String,
    /// Number of bits per decoded pixel, including every channel.
    pub bits_per_pixel: u16,
    /// Size of the original file on disk, before decoding.
    pub file_size: u64,
    /// EXIF orientation code (1 = normal, 6 = rotate 90° clockwise, ...).
    /// Decoded pixels have already been oriented according to this value.
    pub exif_orientation: u8,
}

impl ImageFileMetadata {
    /// Human-readable description of the EXIF orientation applied during decoding.
    pub fn exif_orientation_label(&self) -> &'static str {
        match self.exif_orientation {
            1 => "原始方向",
            2 => "水平翻转",
            3 => "旋转 180°",
            4 => "垂直翻转",
            5 => "顺时针 90° 并水平翻转",
            6 => "顺时针 90°",
            7 => "顺时针 270° 并水平翻转",
            8 => "顺时针 270°",
            _ => "未知方向",
        }
    }
}

impl ImageComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.is_identical()
    }

    /// Left or right image padded (transparent) to the aligned canvas.
    pub fn aligned(&self, right_side: bool) -> RawImage {
        let source = if right_side { &self.right } else { &self.left };
        if source.width == self.stats.canvas_width && source.height == self.stats.canvas_height {
            return source.clone();
        }
        let mut rgba =
            vec![0_u8; self.stats.canvas_width as usize * self.stats.canvas_height as usize * 4];
        let row_bytes = source.width as usize * 4;
        for y in 0..source.height as usize {
            let source_start = y * row_bytes;
            let target_start = (y * self.stats.canvas_width as usize) * 4;
            rgba[target_start..target_start + row_bytes]
                .copy_from_slice(&source.rgba[source_start..source_start + row_bytes]);
        }
        RawImage::new(self.stats.canvas_width, self.stats.canvas_height, rgba)
    }
}

fn image_format_label(format: image::ImageFormat) -> String {
    match format {
        image::ImageFormat::Png => "PNG".to_owned(),
        image::ImageFormat::Jpeg => "JPEG".to_owned(),
        image::ImageFormat::Gif => "GIF".to_owned(),
        image::ImageFormat::WebP => "WebP".to_owned(),
        image::ImageFormat::Bmp => "BMP".to_owned(),
        other => format!("{other:?}"),
    }
}

fn load_raw_image_with_metadata(path: &Path) -> Result<(RawImage, ImageFileMetadata)> {
    let reader = image::ImageReader::open(path)
        .with_path(path)?
        .with_guessed_format()
        .with_path(path)?;
    let format = reader.format().ok_or_else(|| {
        crate::error::Error::Message(format!("unknown image format: {}", path.display()))
    })?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    let color = image.color();
    let file_size = std::fs::metadata(path).with_path(path)?.len();
    let metadata = ImageFileMetadata {
        format: image_format_label(format),
        decoded_color: format!("{color:?}"),
        bits_per_pixel: u16::from(color.bytes_per_pixel()) * 8,
        file_size,
        exif_orientation: orientation.to_exif(),
    };
    image.apply_orientation(orientation);
    Ok((RawImage::from_rgba8(image.to_rgba8()), metadata))
}

/// Loads an image into RGBA8, returning an error for unsupported or corrupt files.
pub fn load_raw_image(path: &Path) -> Result<RawImage> {
    Ok(load_raw_image_with_metadata(path)?.0)
}

fn channel_diff(a: u8, b: u8) -> u32 {
    a.abs_diff(b) as u32
}

fn composite_overlay(base: Option<[u8; 4]>, other: Option<[u8; 4]>, differing: bool) -> [u8; 4] {
    if differing {
        if base.is_none() || other.is_none() {
            return [255, 150, 0, 255]; // Missing on one side.
        }
        return [235, 0, 160, 255]; // Colour difference highlight.
    }
    let Some([r, g, b, a]) = base else {
        return [255, 255, 255, 255];
    };
    let luminance = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32).round() as u8;
    // Fade the unchanged image toward white so highlights stand out.
    let faded = 235_u8.saturating_add(luminance / 12);
    let _ = a;
    [faded, faded, faded, 255]
}

/// Compares two decoded RGBA images.
pub fn compare_raw_images(
    left: &RawImage,
    right: &RawImage,
    options: &ImageCompareOptions,
) -> ImageComparison {
    let canvas_width = left.width.max(right.width);
    let canvas_height = left.height.max(right.height);
    let total_pixels = canvas_width as u64 * canvas_height as u64;
    let mut diff_rgba = vec![255_u8; canvas_width as usize * canvas_height as usize * 4];
    let mut equal_pixels = 0_u64;
    let mut differing_pixels = 0_u64;
    let mut max_channel_delta = 0_u8;
    let mut absolute_sum = 0_u128;
    let mut compared_channels = 0_u64;
    let tolerance = options.tolerance as u32;
    let channel_count = if options.ignore_alpha { 3 } else { 4 };

    for y in 0..canvas_height {
        for x in 0..canvas_width {
            let left_pixel = left.pixel(x, y);
            let right_pixel = right.pixel(x, y);
            let mut differing = left_pixel.is_none() != right_pixel.is_none();
            let mut counted = true;
            match (left_pixel, right_pixel) {
                (Some(a), Some(b)) => {
                    for (left_value, right_value) in a.iter().zip(b.iter()).take(channel_count) {
                        let delta = channel_diff(*left_value, *right_value);
                        absolute_sum += u128::from(delta);
                        compared_channels += 1;
                        if delta > max_channel_delta as u32 {
                            max_channel_delta = delta.min(255) as u8;
                        }
                        if delta > tolerance {
                            differing = true;
                        }
                    }
                }
                (Some(a), None) | (None, Some(a)) => {
                    for value in a.iter().take(channel_count) {
                        absolute_sum += u128::from((*value).abs_diff(0));
                        compared_channels += 1;
                    }
                    differing = true;
                    if 255 > max_channel_delta {
                        max_channel_delta = 255;
                    }
                }
                (None, None) => counted = false, // Padding beyond both images.
            }
            if counted {
                if differing {
                    differing_pixels += 1;
                } else {
                    equal_pixels += 1;
                }
            }
            let overlay = composite_overlay(left_pixel, right_pixel, differing);
            let index = (y as usize * canvas_width as usize + x as usize) * 4;
            diff_rgba[index..index + 4].copy_from_slice(&overlay);
        }
    }

    let mean_absolute_error = if compared_channels == 0 {
        0.0
    } else {
        absolute_sum as f64 / compared_channels as f64
    };
    let differing_percent = if total_pixels == 0 {
        0.0
    } else {
        differing_pixels as f64 / total_pixels as f64 * 100.0
    };
    let stats = ImageDiffStats {
        left_width: left.width,
        left_height: left.height,
        right_width: right.width,
        right_height: right.height,
        same_dimensions: left.width == right.width && left.height == right.height,
        canvas_width,
        canvas_height,
        total_pixels,
        equal_pixels,
        differing_pixels,
        max_channel_delta,
        mean_absolute_error,
        differing_percent,
    };
    ImageComparison {
        options: options.clone(),
        left: left.clone(),
        right: right.clone(),
        diff: RawImage::new(canvas_width, canvas_height, diff_rgba),
        stats,
        left_metadata: None,
        right_metadata: None,
    }
}

/// Loads two image files and compares them pixel by pixel.
pub fn compare_images(
    left: &Path,
    right: &Path,
    options: &ImageCompareOptions,
) -> Result<ImageComparison> {
    let (left_image, left_metadata) = load_raw_image_with_metadata(left)?;
    let (right_image, right_metadata) = load_raw_image_with_metadata(right)?;
    let mut comparison = compare_raw_images(&left_image, &right_image, options);
    comparison.left_metadata = Some(left_metadata);
    comparison.right_metadata = Some(right_metadata);
    Ok(comparison)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, pixel: [u8; 4]) -> RawImage {
        let mut rgba = Vec::new();
        for _ in 0..width * height {
            rgba.extend_from_slice(&pixel);
        }
        RawImage::new(width, height, rgba)
    }

    fn set_pixel(image: &mut RawImage, x: u32, y: u32, pixel: [u8; 4]) {
        let index = (y as usize * image.width as usize + x as usize) * 4;
        image.rgba[index..index + 4].copy_from_slice(&pixel);
    }

    #[test]
    fn identical_images_are_identical() {
        let left = solid(4, 3, [10, 20, 30, 255]);
        let right = left.clone();
        let result = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert!(result.is_identical());
        assert_eq!(result.stats.total_pixels, 12);
        assert_eq!(result.stats.differing_pixels, 0);
        assert_eq!(result.stats.max_channel_delta, 0);
    }

    #[test]
    fn one_changed_pixel_is_counted() {
        let left = solid(4, 3, [10, 20, 30, 255]);
        let mut right = left.clone();
        set_pixel(&mut right, 2, 1, [10, 20, 40, 255]);
        let result = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert!(!result.is_identical());
        assert_eq!(result.stats.differing_pixels, 1);
        assert_eq!(result.stats.max_channel_delta, 10);
        let index = ((4 + 2) * 4) as usize;
        assert_eq!(&result.diff.rgba[index..index + 4], &[235, 0, 160, 255]);
    }

    #[test]
    fn tolerance_absorbs_small_differences() {
        let left = solid(2, 2, [100, 100, 100, 255]);
        let mut right = left.clone();
        set_pixel(&mut right, 0, 0, [110, 100, 100, 255]);
        let strict = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert!(!strict.is_identical());
        let options = ImageCompareOptions::default().with_tolerance(10);
        let tolerant = compare_raw_images(&left, &right, &options);
        assert!(tolerant.is_identical());
        assert_eq!(tolerant.stats.max_channel_delta, 10);
    }

    #[test]
    fn alpha_can_be_ignored() {
        let left = solid(2, 1, [50, 60, 70, 255]);
        let mut right = left.clone();
        set_pixel(&mut right, 1, 0, [50, 60, 70, 10]);
        let strict = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert!(!strict.is_identical());
        let options = ImageCompareOptions::default().with_ignore_alpha(true);
        let result = compare_raw_images(&left, &right, &options);
        assert!(result.is_identical());
    }

    #[test]
    fn different_dimensions_are_padded_and_reported() {
        let left = solid(3, 2, [1, 2, 3, 255]);
        let right = solid(2, 3, [1, 2, 3, 255]);
        let result = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert!(!result.is_identical());
        assert!(!result.stats.same_dimensions);
        assert_eq!(result.stats.canvas_width, 3);
        assert_eq!(result.stats.canvas_height, 3);
        assert_eq!(result.stats.total_pixels, 9);
        // Common 2x2 area is equal; 4 pixels exist on only one side.
        // The bottom-right (2, 2) corner is padding beyond both images.
        assert_eq!(result.stats.equal_pixels, 4);
        assert_eq!(result.stats.differing_pixels, 4);
        let aligned = result.aligned(false);
        assert_eq!((aligned.width, aligned.height), (3, 3));
        assert_eq!(result.diff.width, 3);
    }

    #[test]
    fn overlay_marks_missing_side_in_orange() {
        let left = solid(2, 1, [0, 0, 0, 255]);
        let right = solid(1, 1, [0, 0, 0, 255]);
        let result = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        let index = 4;
        assert_eq!(&result.diff.rgba[index..index + 4], &[255, 150, 0, 255]);
    }

    #[test]
    fn image_comparison_exposes_file_metadata_without_changing_pixel_verdict() {
        let path = std::env::temp_dir().join(format!(
            "fcompare-image-metadata-{}.png",
            std::process::id()
        ));
        let mut pixels = RgbaImage::new(3, 2);
        for pixel in pixels.pixels_mut() {
            *pixel = image::Rgba([4, 80, 160, 255]);
        }
        pixels.save(&path).expect("write temporary PNG");
        let expected_size = std::fs::metadata(&path).expect("metadata").len();
        let comparison = compare_images(&path, &path, &ImageCompareOptions::default())
            .expect("compare generated PNG");
        let left = comparison
            .left_metadata
            .as_ref()
            .expect("left metadata present");
        let right = comparison
            .right_metadata
            .as_ref()
            .expect("right metadata present");
        assert_eq!(left, right);
        assert_eq!(left.format, "PNG");
        assert_eq!(left.decoded_color, "Rgba8");
        assert_eq!(left.bits_per_pixel, 32);
        assert_eq!(left.file_size, expected_size);
        assert_eq!(left.exif_orientation, 1);
        assert!(comparison.is_identical());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn image_decoding_applies_exif_orientation_before_compare() {
        let bytes = include_bytes!("../tests/fixtures/exif-orientation-6.jpg");
        let path = std::env::temp_dir().join(format!(
            "fcompare-image-orientation-{}.jpg",
            std::process::id()
        ));
        std::fs::write(&path, bytes).expect("write orientation JPEG");
        let comparison = compare_images(&path, &path, &ImageCompareOptions::default())
            .expect("compare oriented JPEG");
        let metadata = comparison
            .left_metadata
            .as_ref()
            .expect("metadata for oriented JPEG");
        assert_eq!(metadata.format, "JPEG");
        assert_eq!(metadata.exif_orientation, 6);
        assert_eq!(metadata.exif_orientation_label(), "顺时针 90°");
        // The stored JPEG is 2x1; EXIF orientation 6 turns it into a 1x2 preview.
        assert_eq!((comparison.left.width, comparison.left.height), (1, 2));
        assert_eq!(comparison.left, comparison.right);
        assert!(comparison.is_identical());
        let _ = std::fs::remove_file(path);
    }
}
