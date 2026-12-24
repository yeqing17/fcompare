use std::path::{Path, PathBuf};

use fcompare_core::{Error, Result};

use crate::Cli;

fn same_image_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn export_one_image(
    path: &Path,
    explicit_format: Option<fcompare_core::ImageExportFormat>,
    crop: Option<fcompare_core::ImageCrop>,
    image: &fcompare_core::RawImage,
    left_path: &Path,
    right_path: &Path,
) -> Result<()> {
    if same_image_path(path, left_path) || same_image_path(path, right_path) {
        return Err(Error::Message(
            "image export paths must differ from the left and right input images".to_owned(),
        ));
    }
    let format = match explicit_format.or_else(|| fcompare_core::ImageExportFormat::from_path(path))
    {
        Some(format) => format,
        None => {
            return Err(Error::Message(format!(
                "cannot infer image format from output path \"{}\"; use .png, .jpg, .bmp or .webp extension or pass --image-format",
                path.display()
            )));
        }
    };
    let bytes = fcompare_core::render_export_image(image, crop, format)?;
    std::fs::write(path, &bytes).map_err(|source| Error::Io {
        path: Some(path.to_path_buf()),
        source,
    })?;
    eprintln!(
        "fcompare: image written to {} ({} format, {} bytes)",
        path.display(),
        format.label(),
        bytes.len()
    );
    Ok(())
}

pub(crate) fn export_image_outputs(
    cli: &Cli,
    left_path: &Path,
    right_path: &Path,
    comparison: &fcompare_core::ImageComparison,
    explicit_format: Option<fcompare_core::ImageExportFormat>,
    crop: Option<fcompare_core::ImageCrop>,
) -> Result<()> {
    // Validate all target paths (source overwrite + collisions + format + crop bounds)
    // before writing any file so partial exports never overwrite one output with another.
    let targets: Vec<(&str, &PathBuf)> = [
        ("--image-diff-out", cli.image_diff_out.as_ref()),
        ("--image-left-out", cli.image_left_out.as_ref()),
        ("--image-right-out", cli.image_right_out.as_ref()),
    ]
    .into_iter()
    .filter_map(|(flag, path)| path.map(|p| (flag, p)))
    .collect();
    for (index, (flag_a, path_a)) in targets.iter().enumerate() {
        if same_image_path(path_a, left_path) || same_image_path(path_a, right_path) {
            return Err(Error::Message(format!(
                "{flag_a} must differ from the left and right input images"
            )));
        }
        if explicit_format.is_none()
            && fcompare_core::ImageExportFormat::from_path(path_a).is_none()
        {
            return Err(Error::Message(format!(
                "cannot infer image format from {flag_a} \"{}\"; use .png, .jpg, .bmp or .webp extension or pass --image-format",
                path_a.display()
            )));
        }
        for (flag_b, path_b) in targets.iter().skip(index + 1) {
            if same_image_path(path_a, path_b) {
                return Err(Error::Message(format!(
                    "{flag_a} and {flag_b} must point to different files"
                )));
            }
        }
    }
    if let Some(crop) = crop {
        crop.validate(
            comparison.stats.canvas_width,
            comparison.stats.canvas_height,
        )?;
    }
    if let Some(path) = &cli.image_diff_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.diff,
            left_path,
            right_path,
        )?;
    }
    if let Some(path) = &cli.image_left_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.aligned(false),
            left_path,
            right_path,
        )?;
    }
    if let Some(path) = &cli.image_right_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.aligned(true),
            left_path,
            right_path,
        )?;
    }
    Ok(())
}
