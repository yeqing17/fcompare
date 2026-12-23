//! Pixel-level image comparison with tolerance and a generated difference map.

use std::path::Path;

use image::{DynamicImage, ImageDecoder as _, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::error::{IoContext, Result};

/// Default search radius (pixels) used by automatic image offset alignment.
pub const DEFAULT_OFFSET_SEARCH_RADIUS: u32 = 16;
/// Hard cap on the automatic alignment search radius to bound search work.
pub const MAX_OFFSET_SEARCH_RADIUS: u32 = 128;
/// Hard cap on manual pixel offsets so an extreme value cannot allocate a giant canvas.
pub const MAX_IMAGE_OFFSET: i32 = 2048;

fn default_offset_search_radius() -> u32 {
    DEFAULT_OFFSET_SEARCH_RADIUS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageCompareOptions {
    /// Per-channel tolerance (0 = exact match, 255 = ignore all colour differences).
    pub tolerance: u8,
    /// Ignore the alpha channel while comparing.
    pub ignore_alpha: bool,
    /// Horizontal displacement of the right image relative to the left (positive = right).
    #[serde(default)]
    pub offset_x: i32,
    /// Vertical displacement of the right image relative to the left (positive = down).
    #[serde(default)]
    pub offset_y: i32,
    /// When true, search candidate offsets within ±`offset_search_radius` for the
    /// best overlap match instead of using the manual `offset_x` / `offset_y`.
    #[serde(default)]
    pub auto_align_offset: bool,
    /// Maximum search distance from (0, 0) for `auto_align_offset` (0..=128 pixels).
    #[serde(default = "default_offset_search_radius")]
    pub offset_search_radius: u32,
}

impl Default for ImageCompareOptions {
    fn default() -> Self {
        Self {
            tolerance: 0,
            ignore_alpha: false,
            offset_x: 0,
            offset_y: 0,
            auto_align_offset: false,
            offset_search_radius: DEFAULT_OFFSET_SEARCH_RADIUS,
        }
    }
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

    pub fn with_offset(mut self, offset_x: i32, offset_y: i32) -> Self {
        self.offset_x = offset_x;
        self.offset_y = offset_y;
        self
    }

    pub fn with_auto_align_offset(mut self, enabled: bool, search_radius: u32) -> Self {
        self.auto_align_offset = enabled;
        self.offset_search_radius = search_radius;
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

    /// Encodes the image as PNG bytes for diff-map export or reports.
    pub fn to_png_bytes(&self) -> Result<Vec<u8>> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(self.to_rgba_image())
            .write_to(&mut cursor, image::ImageFormat::Png)?;
        Ok(cursor.into_inner())
    }
}

/// Output container formats supported when exporting aligned or difference images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageExportFormat {
    Png,
    Jpeg,
    Bmp,
    WebP,
}

impl ImageExportFormat {
    pub const ALL: [Self; 4] = [Self::Png, Self::Jpeg, Self::Bmp, Self::WebP];

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Bmp => "BMP",
            Self::WebP => "WebP",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Bmp => "bmp",
            Self::WebP => "webp",
        }
    }

    /// Parses a format name (`png`, `jpg`/`jpeg`, `bmp`, `webp`, case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "bmp" => Some(Self::Bmp),
            "webp" => Some(Self::WebP),
            _ => None,
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(Self::from_name)
    }

    fn image_format(self) -> image::ImageFormat {
        match self {
            Self::Png => image::ImageFormat::Png,
            Self::Jpeg => image::ImageFormat::Jpeg,
            Self::Bmp => image::ImageFormat::Bmp,
            Self::WebP => image::ImageFormat::WebP,
        }
    }

    /// Encodes an RGBA image; JPEG drops alpha by encoding 24-bit RGB pixels.
    pub fn encode(self, image: &RawImage) -> Result<Vec<u8>> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        match self {
            Self::Jpeg => {
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(image.to_rgba_image()).to_rgb8())
                    .write_to(&mut cursor, self.image_format())?
            }
            _ => DynamicImage::ImageRgba8(image.to_rgba_image())
                .write_to(&mut cursor, self.image_format())?,
        }
        Ok(cursor.into_inner())
    }
}

/// A rectangular crop on the aligned canvas using 0-based pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Parses `X,Y,WIDTH,HEIGHT` (comma, semicolon or whitespace separated, 0-based origin).
pub fn parse_image_crop(spec: &str) -> Result<ImageCrop> {
    let parts: Vec<&str> = spec
        .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    let numbers: Option<Vec<u32>> = parts.iter().map(|part| part.parse::<u32>().ok()).collect();
    match numbers {
        Some(values) if values.len() == 4 => Ok(ImageCrop {
            x: values[0],
            y: values[1],
            width: values[2],
            height: values[3],
        }),
        _ => Err(crate::Error::message(format!(
            "invalid image crop \"{spec}\": expected X,Y,WIDTH,HEIGHT as four non-negative integers"
        ))),
    }
}

impl ImageCrop {
    pub fn validate(self, canvas_width: u32, canvas_height: u32) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(crate::Error::message(
                "image crop width and height must be at least 1",
            ));
        }
        let right = u64::from(self.x) + u64::from(self.width);
        let bottom = u64::from(self.y) + u64::from(self.height);
        if right > u64::from(canvas_width) || bottom > u64::from(canvas_height) {
            return Err(crate::Error::message(format!(
                "image crop {}x{} at ({}, {}) exceeds the aligned canvas {}x{}",
                self.width, self.height, self.x, self.y, canvas_width, canvas_height
            )));
        }
        Ok(())
    }

    pub fn apply(self, image: &RawImage) -> Result<RawImage> {
        self.validate(image.width, image.height)?;
        let mut rgba = vec![0_u8; self.width as usize * self.height as usize * 4];
        let row_bytes = self.width as usize * 4;
        for y in 0..self.height as usize {
            let src = ((self.y as usize + y) * image.width as usize + self.x as usize) * 4;
            let dst = y * row_bytes;
            rgba[dst..dst + row_bytes].copy_from_slice(&image.rgba[src..src + row_bytes]);
        }
        Ok(RawImage::new(self.width, self.height, rgba))
    }
}

/// Crops (when requested) and encodes an aligned or difference image.
pub fn render_export_image(
    image: &RawImage,
    crop: Option<ImageCrop>,
    format: ImageExportFormat,
) -> Result<Vec<u8>> {
    match crop {
        Some(crop) => format.encode(&crop.apply(image)?),
        None => format.encode(image),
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
    /// Actual horizontal shift of the right image relative to the left that was applied.
    #[serde(default)]
    pub applied_offset_x: i32,
    /// Actual vertical shift of the right image relative to the left that was applied.
    #[serde(default)]
    pub applied_offset_y: i32,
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

    /// Left or right image padded (transparent) and positioned on the aligned canvas.
    pub fn aligned(&self, right_side: bool) -> RawImage {
        let source = if right_side { &self.right } else { &self.left };
        let ox = self.stats.applied_offset_x as i64;
        let oy = self.stats.applied_offset_y as i64;
        let (min_x, min_y, canvas_width, canvas_height) =
            canvas_geometry(&self.left, &self.right, ox, oy);
        let place_x = if right_side { ox - min_x } else { -min_x } as u32;
        let place_y = if right_side { oy - min_y } else { -min_y } as u32;
        if place_x == 0
            && place_y == 0
            && source.width == canvas_width
            && source.height == canvas_height
        {
            return source.clone();
        }
        let mut rgba = vec![0_u8; canvas_width as usize * canvas_height as usize * 4];
        let row_bytes = source.width as usize * 4;
        for y in 0..source.height as usize {
            let source_start = y * row_bytes;
            let target_start =
                ((place_y as usize + y) * canvas_width as usize + place_x as usize) * 4;
            if target_start + row_bytes <= rgba.len() {
                rgba[target_start..target_start + row_bytes]
                    .copy_from_slice(&source.rgba[source_start..source_start + row_bytes]);
            }
        }
        RawImage::new(canvas_width, canvas_height, rgba)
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

fn pixel_i64(image: &RawImage, x: i64, y: i64) -> Option<[u8; 4]> {
    if x < 0 || y < 0 {
        return None;
    }
    image.pixel(x as u32, y as u32)
}

/// Returns `(min_x, min_y, canvas_width, canvas_height)` for a right image placed at
/// virtual position `(ox, oy)` while the left image sits at `(0, 0)`.
fn canvas_geometry(left: &RawImage, right: &RawImage, ox: i64, oy: i64) -> (i64, i64, u32, u32) {
    let min_x = ox.min(0);
    let min_y = oy.min(0);
    let max_x = (left.width as i64).max(ox + right.width as i64);
    let max_y = (left.height as i64).max(oy + right.height as i64);
    (
        min_x,
        min_y,
        (max_x - min_x).max(0) as u32,
        (max_y - min_y).max(0) as u32,
    )
}

/// Finds the `(offset_x, offset_y)` displacement of the right image relative to the
/// left that minimises mean absolute channel difference over the overlapping area.
/// Ties prefer smaller offsets (and `(0, 0)` first); candidates need at least 25% of
/// the smaller image's area to overlap so tiny corner touches cannot win spuriously.
pub fn find_best_offset(
    left: &RawImage,
    right: &RawImage,
    options: &ImageCompareOptions,
) -> (i32, i32) {
    let radius = i64::from(
        options
            .offset_search_radius
            .min(MAX_OFFSET_SEARCH_RADIUS)
            .min(MAX_IMAGE_OFFSET as u32),
    );
    let min_area =
        i64::from(left.width.min(right.width)) * i64::from(left.height.min(right.height));
    let min_overlap = (min_area / 4).max(1);
    let channels = if options.ignore_alpha { 3 } else { 4 } as u64;

    let score_candidate = |dx: i64, dy: i64| -> Option<(u64, i64, i64, i64, i64, i64)> {
        let ov_x0 = dx.max(0);
        let ov_y0 = dy.max(0);
        let ov_x1 = i64::from(left.width).min(dx + i64::from(right.width));
        let ov_y1 = i64::from(left.height).min(dy + i64::from(right.height));
        if ov_x1 <= ov_x0 || ov_y1 <= ov_y0 || (ov_x1 - ov_x0) * (ov_y1 - ov_y0) < min_overlap {
            return None;
        }
        let area = (ov_x1 - ov_x0) * (ov_y1 - ov_y0);
        let step = ((area as f64 / 1024.0).sqrt().ceil() as i64).max(1);
        let mut delta_sum = 0_u64;
        let mut samples = 0_u64;
        for vy in (ov_y0..ov_y1).step_by(step as usize) {
            for vx in (ov_x0..ov_x1).step_by(step as usize) {
                let Some(a) = pixel_i64(left, vx, vy) else {
                    continue;
                };
                let Some(b) = pixel_i64(right, vx - dx, vy - dy) else {
                    continue;
                };
                for c in 0..channels as usize {
                    delta_sum += u64::from(a[c].abs_diff(b[c]));
                }
                samples += 1;
            }
        }
        if samples == 0 {
            return None;
        }
        let mae_ppm = delta_sum.saturating_mul(1_000_000) / (samples * channels);
        Some((mae_ppm, dx.abs() + dy.abs(), dx.abs(), dy.abs(), dx, dy))
    };

    type CandidateScore = (u64, i64, i64, i64, i64, i64);
    let consider = |best: &mut Option<CandidateScore>, dx: i64, dy: i64| {
        if let Some(candidate) = score_candidate(dx, dy)
            && best.as_ref().is_none_or(|current| candidate < *current)
        {
            *best = Some(candidate);
        }
    };
    let mut best: Option<CandidateScore> = score_candidate(0, 0);

    let coarse_step = (radius / 16).max(1);
    let mut d = -radius;
    while d <= radius {
        let mut e = -radius;
        while e <= radius {
            consider(&mut best, e, d);
            e += coarse_step;
        }
        d += coarse_step;
    }
    consider(&mut best, radius, radius);
    consider(&mut best, -radius, radius);
    consider(&mut best, radius, -radius);
    consider(&mut best, -radius, -radius);

    if coarse_step > 1 {
        let (best_x, best_y) = best.map_or((0, 0), |c| (c.4, c.5));
        for dy in (best_y - coarse_step).max(-radius)..=(best_y + coarse_step).min(radius) {
            for dx in (best_x - coarse_step).max(-radius)..=(best_x + coarse_step).min(radius) {
                consider(&mut best, dx, dy);
            }
        }
    }

    best.map_or((0, 0), |c| (c.4 as i32, c.5 as i32))
}

/// Compares two decoded RGBA images.
pub fn compare_raw_images(
    left: &RawImage,
    right: &RawImage,
    options: &ImageCompareOptions,
) -> ImageComparison {
    let (ox, oy): (i64, i64) = if options.auto_align_offset {
        let (x, y) = find_best_offset(left, right, options);
        (i64::from(x), i64::from(y))
    } else {
        (
            options.offset_x.clamp(-MAX_IMAGE_OFFSET, MAX_IMAGE_OFFSET) as i64,
            options.offset_y.clamp(-MAX_IMAGE_OFFSET, MAX_IMAGE_OFFSET) as i64,
        )
    };
    let (min_x, min_y, canvas_width, canvas_height) = canvas_geometry(left, right, ox, oy);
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
            let vx = min_x + i64::from(x);
            let vy = min_y + i64::from(y);
            let left_pixel = pixel_i64(left, vx, vy);
            let right_pixel = pixel_i64(right, vx - ox, vy - oy);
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
        applied_offset_x: ox as i32,
        applied_offset_y: oy as i32,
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

    fn patterned(width: u32, height: u32) -> RawImage {
        let mut image = solid(width, height, [0, 0, 0, 255]);
        for y in 0..height {
            for x in 0..width {
                let r = ((x * 17 + y * 31) % 251) as u8;
                let g = ((x * 43 + y * 13) % 251) as u8;
                let b = ((x * 7 + y * 59) % 251) as u8;
                set_pixel(&mut image, x, y, [r, g, b, 255]);
            }
        }
        image
    }

    /// Builds the right image for which placing it at displacement `(ox, oy)` relative
    /// to `left` makes its overlapping pixels match `left` exactly.
    fn right_for_offset(left: &RawImage, ox: i32, oy: i32, width: u32, height: u32) -> RawImage {
        let mut background = solid(width, height, [0, 0, 0, 255]);
        // Use a different pattern for the fill so unaligned background never matches by chance.
        for y in 0..height {
            for x in 0..width {
                let v = ((x * 101 + y * 67 + 17) % 251) as u8;
                let fill = [v, v.wrapping_add(37), v.wrapping_add(91), 255];
                let vx = i64::from(x) + i64::from(ox);
                let vy = i64::from(y) + i64::from(oy);
                if vx >= 0 && vy >= 0 && vx < i64::from(left.width) && vy < i64::from(left.height) {
                    set_pixel(
                        &mut background,
                        x,
                        y,
                        left.pixel(vx as u32, vy as u32).unwrap(),
                    );
                } else {
                    set_pixel(&mut background, x, y, fill);
                }
            }
        }
        background
    }

    #[test]
    fn manual_offset_aligns_shifted_images_and_expands_canvas() {
        let left = patterned(8, 6);
        let right = right_for_offset(&left, 2, 1, 8, 6);
        let unshifted = compare_raw_images(&left, &right, &ImageCompareOptions::default());
        assert_eq!(
            (
                unshifted.stats.applied_offset_x,
                unshifted.stats.applied_offset_y
            ),
            (0, 0)
        );

        let options = ImageCompareOptions::default().with_offset(2, 1);
        let shifted = compare_raw_images(&left, &right, &options);
        assert_eq!(
            (
                shifted.stats.applied_offset_x,
                shifted.stats.applied_offset_y
            ),
            (2, 1)
        );
        assert_eq!(
            (shifted.stats.canvas_width, shifted.stats.canvas_height),
            (10, 7)
        );
        assert_eq!(shifted.stats.equal_pixels, 30);
        assert_eq!(shifted.stats.max_channel_delta, 255);

        let aligned_left = shifted.aligned(false);
        let aligned_right = shifted.aligned(true);
        assert_eq!((aligned_left.width, aligned_left.height), (10, 7));
        for y in 1..6 {
            for x in 2..8 {
                assert_eq!(aligned_left.pixel(x, y), aligned_right.pixel(x, y));
            }
        }

        // Negative offset places the right image to the upper-left of the origin.
        let right_neg = right_for_offset(&left, -2, -1, 8, 6);
        let neg = compare_raw_images(
            &left,
            &right_neg,
            &ImageCompareOptions::default().with_offset(-2, -1),
        );
        assert_eq!(
            (neg.stats.applied_offset_x, neg.stats.applied_offset_y),
            (-2, -1)
        );
        assert_eq!(neg.stats.equal_pixels, 30);
        let neg_left = neg.aligned(false);
        let neg_right = neg.aligned(true);
        for y in 0..5 {
            for x in 0..6 {
                assert_eq!(neg_left.pixel(x + 2, y + 1), neg_right.pixel(x + 2, y + 1));
            }
        }
    }

    #[test]
    fn auto_align_finds_shift_and_prefers_zero_on_ties() {
        let left = patterned(12, 10);
        let right = right_for_offset(&left, 3, -2, 12, 12);
        let options = ImageCompareOptions::default().with_auto_align_offset(true, 6);
        assert_eq!(find_best_offset(&left, &right, &options), (3, -2));
        let comparison = compare_raw_images(&left, &right, &options);
        assert_eq!(
            (
                comparison.stats.applied_offset_x,
                comparison.stats.applied_offset_y
            ),
            (3, -2)
        );
        assert_eq!(comparison.stats.equal_pixels, 90);

        let same = patterned(12, 10);
        let zero = compare_raw_images(&same, &same, &options);
        assert_eq!(
            (zero.stats.applied_offset_x, zero.stats.applied_offset_y),
            (0, 0)
        );
        assert!(zero.is_identical());
    }

    #[test]
    fn offset_options_serde_defaults_clamps_and_png_roundtrip() {
        let legacy: ImageCompareOptions =
            serde_json::from_str(r#"{"tolerance":5,"ignore_alpha":true}"#).unwrap();
        assert_eq!(
            legacy,
            ImageCompareOptions::default()
                .with_tolerance(5)
                .with_ignore_alpha(true)
        );
        assert_eq!(legacy.offset_search_radius, DEFAULT_OFFSET_SEARCH_RADIUS);
        assert_eq!(ImageCompareOptions::default().offset_search_radius, 16);

        let tiny = solid(2, 1, [10, 20, 30, 255]);
        let huge = compare_raw_images(
            &tiny,
            &tiny,
            &ImageCompareOptions::default().with_offset(i32::MAX, i32::MIN),
        );
        assert_eq!(
            (huge.stats.applied_offset_x, huge.stats.applied_offset_y),
            (MAX_IMAGE_OFFSET, -MAX_IMAGE_OFFSET)
        );

        let diff = compare_raw_images(
            &patterned(3, 2),
            &patterned(3, 2),
            &ImageCompareOptions::default().with_offset(1, 0),
        )
        .diff;
        let png = diff.to_png_bytes().expect("encode diff PNG");
        let decoded = image::load_from_memory(&png)
            .expect("decode diff PNG")
            .to_rgba8();
        assert_eq!(RawImage::from_rgba8(decoded), diff);
    }

    #[test]
    fn image_crop_parses_validates_and_slices_expected_pixels() {
        let crop = parse_image_crop(" 1, 2, 3 ; 2 ").unwrap();
        assert_eq!(
            crop,
            ImageCrop {
                x: 1,
                y: 2,
                width: 3,
                height: 2
            }
        );
        assert_eq!(
            parse_image_crop("1 2 3 4").unwrap(),
            crop_for_test(1, 2, 3, 4)
        );
        for bad in ["", "1,2,3", "a,b,c,d", "1,-2,3,4", "1,2,3,4,5"] {
            assert!(parse_image_crop(bad).is_err(), "{bad} should fail");
        }

        let image = patterned(6, 5);
        assert!(crop.validate(6, 5).is_ok());
        assert!(
            ImageCrop {
                x: 0,
                y: 0,
                width: 0,
                height: 2
            }
            .validate(6, 5)
            .is_err()
        );
        assert!(
            ImageCrop {
                x: 4,
                y: 0,
                width: 3,
                height: 1
            }
            .validate(6, 5)
            .is_err()
        );
        assert!(
            ImageCrop {
                x: u32::MAX - 1,
                y: 0,
                width: 10,
                height: 1
            }
            .validate(6, 5)
            .is_err()
        );

        let cropped = crop.apply(&image).unwrap();
        assert_eq!((cropped.width, cropped.height), (3, 2));
        for y in 0..2 {
            for x in 0..3 {
                assert_eq!(
                    cropped.pixel(x, y),
                    image.pixel(x + 1, y + 2),
                    "cropped pixel ({x},{y})"
                );
            }
        }
        assert!(crop.apply(&image).is_ok());
        assert!(crop.apply(&patterned(3, 4)).is_err());
    }

    fn crop_for_test(x: u32, y: u32, width: u32, height: u32) -> ImageCrop {
        ImageCrop {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn image_export_formats_roundtrip_and_jpeg_drops_alpha() {
        assert_eq!(
            ImageExportFormat::from_name("JPG"),
            Some(ImageExportFormat::Jpeg)
        );
        assert_eq!(
            ImageExportFormat::from_name("webp"),
            Some(ImageExportFormat::WebP)
        );
        assert_eq!(ImageExportFormat::from_name("tiff"), None);
        assert_eq!(
            ImageExportFormat::from_path(Path::new("OUT.BMP")),
            Some(ImageExportFormat::Bmp)
        );

        let mut rgba = patterned(5, 4);
        rgba.rgba[3] = 120;
        rgba.rgba[7] = 0;

        // PNG, 32-bit BMP and lossless WebP preserve exact pixels including alpha.
        for format in [
            ImageExportFormat::Png,
            ImageExportFormat::Bmp,
            ImageExportFormat::WebP,
        ] {
            let bytes = render_export_image(&rgba, None, format).unwrap();
            let decoded = image::load_from_memory_with_format(&bytes, format.image_format())
                .unwrap()
                .to_rgba8();
            assert_eq!(RawImage::from_rgba8(decoded), rgba, "{format:?}");
        }

        // JPEG drops alpha and encodes 24-bit RGB (lossy).
        let jpg_bytes = render_export_image(&rgba, None, ImageExportFormat::Jpeg).unwrap();
        let jpg_decoded = image::load_from_memory_with_format(&jpg_bytes, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgba8();
        assert_eq!((jpg_decoded.width(), jpg_decoded.height()), (5, 4));
        assert_eq!(jpg_decoded.get_pixel(1, 0).0[3], 255);

        let cropped_bytes = render_export_image(
            &rgba,
            Some(crop_for_test(1, 1, 3, 2)),
            ImageExportFormat::Png,
        )
        .unwrap();
        let cropped = image::load_from_memory_with_format(&cropped_bytes, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!((cropped.width(), cropped.height()), (3, 2));
        assert_eq!(cropped.get_pixel(0, 0).0, rgba.pixel(1, 1).unwrap());
        assert!(
            render_export_image(
                &rgba,
                Some(crop_for_test(0, 0, 6, 2)),
                ImageExportFormat::Png
            )
            .is_err()
        );
    }
}
