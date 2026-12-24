use cpui::Bitmap;

/// Bitmaps decoded for the image viewer, rebuilt lazily when a new comparison
/// completes (`generation` changes).
pub struct ImageCache {
    pub generation: u64,
    pub left: Option<Bitmap>,
    pub right: Option<Bitmap>,
    pub diff: Option<Bitmap>,
    pub error: Option<String>,
    /// Multiplier on the fitted preview size. A new comparison resets it to 1.
    pub zoom: f32,
    /// Last pointer position while dragging a preview. The three previews pan together.
    pub drag_pointer: Option<(f32, f32)>,
    /// Reset the preview scroll offsets on the next frame (new comparison or zoom change).
    pub reset_pan: bool,
    /// Draft text for the manual X offset field so typing `-` does not snap back to 0.
    pub offset_x_text: String,
    pub offset_y_text: String,
    pub search_radius_text: String,
    pub pending_diff_png: Option<Vec<u8>>,
    pub export_format: fcompare_core::ImageExportFormat,
    pub crop_text: String,
    pub pending_export_label: String,
    pub diff_export_message: Option<String>,
    pub diff_export_error: Option<String>,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self {
            generation: 0,
            left: None,
            right: None,
            diff: None,
            error: None,
            zoom: 1.0,
            drag_pointer: None,
            reset_pan: false,
            offset_x_text: "0".to_owned(),
            offset_y_text: "0".to_owned(),
            search_radius_text: fcompare_core::DEFAULT_OFFSET_SEARCH_RADIUS.to_string(),
            pending_diff_png: None,
            export_format: fcompare_core::ImageExportFormat::Png,
            crop_text: String::new(),
            pending_export_label: "差异图".to_owned(),
            diff_export_message: None,
            diff_export_error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageExportSide {
    Left,
    Right,
    Diff,
}

pub fn default_image_export_filename(
    side: ImageExportSide,
    format: fcompare_core::ImageExportFormat,
) -> String {
    let stem = match side {
        ImageExportSide::Left => "fcompare-image-left",
        ImageExportSide::Right => "fcompare-image-right",
        ImageExportSide::Diff => "fcompare-image-diff",
    };
    format!("{stem}.{}", format.extension())
}

/// Encodes one of the three aligned images (left, right or diff overlay) with an
/// optional crop spec (`X,Y,W,H`, empty = full aligned canvas).
pub fn encode_image_export(
    comparison: &fcompare_core::ImageComparison,
    side: ImageExportSide,
    crop_text: &str,
    format: fcompare_core::ImageExportFormat,
) -> std::result::Result<(Vec<u8>, String), String> {
    let trimmed = crop_text.trim();
    let crop = if trimmed.is_empty() {
        None
    } else {
        Some(fcompare_core::parse_image_crop(trimmed).map_err(|e| e.to_string())?)
    };
    if let Some(crop) = crop {
        crop.validate(
            comparison.stats.canvas_width,
            comparison.stats.canvas_height,
        )
        .map_err(|e| e.to_string())?;
    }
    let (image, label) = match side {
        ImageExportSide::Left => (comparison.aligned(false), "左侧对齐图"),
        ImageExportSide::Right => (comparison.aligned(true), "右侧对齐图"),
        ImageExportSide::Diff => (comparison.diff.clone(), "差异叠加图"),
    };
    fcompare_core::render_export_image(&image, crop, format)
        .map(|bytes| (bytes, label.to_owned()))
        .map_err(|e| e.to_string())
}

/// Parses a manual pixel offset input; empty input means 0 and values must lie in ±MAX_IMAGE_OFFSET.
pub fn parse_image_offset_input(value: &str) -> Option<i32> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    trimmed.parse::<i32>().ok().filter(|offset| {
        (-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET).contains(offset)
    })
}

/// Parses the auto-align search radius (0..=MAX_OFFSET_SEARCH_RADIUS pixels).
pub fn parse_image_radius_input(value: &str) -> Option<u32> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|radius| *radius <= fcompare_core::MAX_OFFSET_SEARCH_RADIUS)
}
