use std::path::Path;

use fcompare_core::{
    CompareMode, Error, ImageCompareOptions, Report, Result, TableCompareOptions, compare_archives,
    compare_folders, compare_images, compare_mp3, compare_table_files, compare_text_with,
    compare_versions, guess_pair_delimiter, hex, is_json_table_path, is_xlsx_path, read_text,
    read_text_with_encoding, report_from_archive, report_from_folder, report_from_image,
    report_from_mp3, report_from_table, report_from_text, report_from_version, unified_diff,
    validate_ignore_line_regexes,
};

use crate::Cli;
use crate::image_export::export_image_outputs;
use crate::options::{
    parse_columns, parse_delimiter, parse_key_columns, parse_relative_tolerance_overrides,
    parse_scheme, parse_tolerance_overrides, resolve_mode, text_options,
};
use crate::sync_command::{folder_options, parse_text_encoding};

pub(crate) struct Outcome {
    pub(crate) identical: bool,
    pub(crate) report: Report,
    pub(crate) unified_diff: Option<String>,
}

pub(crate) fn run(cli: &Cli) -> Result<Outcome> {
    if cli.context > 1000 {
        return Err(Error::Message("--context must be at most 1000".to_owned()));
    }
    let left = cli
        .left
        .as_deref()
        .ok_or_else(|| Error::Message("missing LEFT argument".to_owned()))?;
    let right = cli
        .right
        .as_deref()
        .ok_or_else(|| Error::Message("missing RIGHT argument".to_owned()))?;
    let mode = resolve_mode(cli.mode, left, right);
    validate_ignore_line_regexes(&cli.ignore_line_regexes).map_err(Error::Message)?;
    if !(-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET)
        .contains(&cli.image_offset_x)
        || !(-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET)
            .contains(&cli.image_offset_y)
    {
        return Err(Error::Message(
            "--image-offset-x and --image-offset-y must be between -2048 and 2048".to_owned(),
        ));
    }
    if cli.image_offset_search_radius > fcompare_core::MAX_OFFSET_SEARCH_RADIUS {
        return Err(Error::Message(
            "--image-offset-search-radius must be between 0 and 128".to_owned(),
        ));
    }
    if cli.image_diff_out.is_some() && mode != CompareMode::Image {
        return Err(Error::Message(
            "--image-diff-out is only available for image comparisons".to_owned(),
        ));
    }
    let has_image_export_extra = cli.image_left_out.is_some()
        || cli.image_right_out.is_some()
        || cli.image_format.is_some()
        || cli.image_crop.is_some();
    if has_image_export_extra && mode != CompareMode::Image {
        return Err(Error::Message(
            "--image-left-out, --image-right-out, --image-format and --image-crop are only available for image comparisons"
                .to_owned(),
        ));
    }
    let explicit_image_format = cli
        .image_format
        .as_deref()
        .map(|name| {
            fcompare_core::ImageExportFormat::from_name(name).ok_or_else(|| {
                Error::Message(format!(
                    "invalid --image-format \"{name}\": expected png, jpeg, bmp or webp"
                ))
            })
        })
        .transpose()?;
    let image_crop = cli
        .image_crop
        .as_deref()
        .map(fcompare_core::parse_image_crop)
        .transpose()
        .map_err(|error| Error::Message(error.to_string()))?;
    if cli.text_encoding.is_some() && !matches!(mode, CompareMode::Text | CompareMode::Folder) {
        return Err(Error::Message(
            "--text-encoding is only valid for text and folder comparisons".to_owned(),
        ));
    }
    if !cli.text_encoding_rules.is_empty() && mode != CompareMode::Folder {
        return Err(Error::Message(
            "--text-encoding-rule is only valid for folder comparisons and sync".to_owned(),
        ));
    }
    if !cli.align_anchors.is_empty() && mode != CompareMode::Text {
        return Err(Error::Message(
            "--align-anchor is only valid for text comparisons".to_owned(),
        ));
    }
    let left_path = Path::new(left);
    let right_path = Path::new(right);

    match mode {
        CompareMode::Text => {
            let encoding = parse_text_encoding(cli.text_encoding.as_deref().unwrap_or("auto"))?;
            let left_text = read_text_with_encoding(left_path, encoding)?;
            let right_text = read_text_with_encoding(right_path, encoding)?;
            let anchors = fcompare_core::parse_alignment_anchors(&cli.align_anchors.join(","))
                .map_err(Error::Message)?;
            let options = text_options(cli)
                .with_encoding(encoding)
                .with_alignment_anchors(anchors);
            fcompare_core::validate_alignment_anchors(&left_text, &right_text, &options)
                .map_err(Error::Message)?;
            let comparison = compare_text_with(&left_text, &right_text, &options);
            let report = report_from_text(left, right, &comparison);
            let diff = unified_diff(&left_text, &right_text, left, right, cli.context);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: Some(diff),
            })
        }
        CompareMode::Folder => {
            let options = folder_options(cli)?;
            let comparison = compare_folders(left_path, right_path, &options)?;
            let report = report_from_folder(&comparison, !cli.all);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Archive => {
            let comparison = compare_archives(left_path, right_path)?;
            let report = report_from_archive(&comparison, !cli.all);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Table => {
            let left_xlsx = is_xlsx_path(left_path);
            let right_xlsx = is_xlsx_path(right_path);
            if left_xlsx != right_xlsx {
                return Err(Error::Message(
                    "XLSX comparison requires both inputs to be .xlsx files".to_owned(),
                ));
            }
            if !left_xlsx && cli.xlsx_sheet.is_some() {
                return Err(Error::Message(
                    "--xlsx-sheet is only valid when both inputs are .xlsx files".to_owned(),
                ));
            }
            let left_json = is_json_table_path(left_path);
            let right_json = is_json_table_path(right_path);
            if left_json != right_json {
                return Err(Error::Message(
                    "JSON comparison requires both inputs to be .json, .jsonl or .ndjson files"
                        .to_owned(),
                ));
            }
            let delimiter = if left_xlsx {
                b'\t'
            } else {
                let left_text = read_text(left_path)?;
                let right_text = read_text(right_path)?;
                match &cli.delimiter {
                    Some(spec) => parse_delimiter(spec)?,
                    None => guess_pair_delimiter(&left_text, &right_text),
                }
            };
            let options = TableCompareOptions {
                delimiter,
                has_header: !cli.no_header,
                ignore_case: cli.ignore_case,
                ignore_whitespace: cli.ignore_whitespace,
                key_columns: match &cli.key_columns {
                    Some(spec) => parse_key_columns(spec)?,
                    None => Vec::new(),
                },
                compare_columns: match &cli.compare_columns {
                    Some(spec) => parse_columns(spec, "--compare-columns")?,
                    None => Vec::new(),
                },
                ignore_columns: match &cli.ignore_columns {
                    Some(spec) => parse_columns(spec, "--ignore-columns")?,
                    None => Vec::new(),
                },
                align_columns_by_name: cli.align_columns_by_name,
                column_aliases: cli.column_aliases.clone().unwrap_or_default(),
                ignore_empty_rows: !cli.keep_empty_rows,
                numeric_tolerance: cli.numeric_tolerance,
                relative_numeric_tolerance: cli.relative_numeric_tolerance,
                numeric_tolerance_columns: match &cli.numeric_tolerance_columns {
                    Some(spec) => parse_columns(spec, "--numeric-tolerance-columns")?,
                    None => Vec::new(),
                },
                numeric_tolerance_overrides: match &cli.numeric_tolerance_overrides {
                    Some(spec) => parse_tolerance_overrides(spec)?,
                    None => Vec::new(),
                },
                relative_numeric_tolerance_overrides: match &cli
                    .relative_numeric_tolerance_overrides
                {
                    Some(spec) => parse_relative_tolerance_overrides(spec)?,
                    None => Vec::new(),
                },
                parse_dates: cli.parse_dates,
                xlsx_sheet: cli.xlsx_sheet.clone().unwrap_or_default(),
            };
            let comparison = compare_table_files(left_path, right_path, &options)?;
            let report = report_from_table(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Image => {
            let options = ImageCompareOptions {
                tolerance: cli.tolerance,
                ignore_alpha: cli.ignore_alpha,
                offset_x: cli.image_offset_x,
                offset_y: cli.image_offset_y,
                auto_align_offset: cli.image_auto_align,
                offset_search_radius: cli.image_offset_search_radius,
            };
            let comparison = compare_images(left_path, right_path, &options)?;
            export_image_outputs(
                cli,
                left_path,
                right_path,
                &comparison,
                explicit_image_format,
                image_crop,
            )?;
            let report = report_from_image(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Hex => {
            let comparison = hex::compare_hex_files(left_path, right_path)?;
            let identical = comparison.is_identical();
            let mut report =
                Report::new("Fcompare · Hex comparison").with_subtitle(format!("{left} ↔ {right}"));
            report.push_stat(
                "Verdict",
                if identical {
                    "Identical"
                } else {
                    "Differences found"
                },
            );
            report.push_stat("Left bytes", comparison.stats.left_bytes.to_string());
            report.push_stat("Right bytes", comparison.stats.right_bytes.to_string());
            report.push_stat("Equal bytes", comparison.stats.equal_bytes.to_string());
            report.push_stat(
                "Inserted bytes",
                comparison.stats.inserted_bytes.to_string(),
            );
            report.push_stat("Deleted bytes", comparison.stats.deleted_bytes.to_string());
            report.push_stat(
                "Replaced bytes",
                format!(
                    "{} → {}",
                    comparison.stats.replaced_left_bytes, comparison.stats.replaced_right_bytes
                ),
            );
            report.push_stat("Difference regions", comparison.hunks.len().to_string());
            report.set_columns([
                "Status",
                "Left offset",
                "Left hex",
                "Right offset",
                "Right hex",
            ]);
            for row in comparison
                .rows
                .iter()
                .filter(|row| row.kind != fcompare_core::RowKind::Equal)
            {
                report.push_row(
                    row.kind.label(),
                    [
                        row.kind.label().to_owned(),
                        format!("{:#010x}", row.left_offset),
                        hex::to_hex(&row.left),
                        format!("{:#010x}", row.right_offset),
                        hex::to_hex(&row.right),
                    ],
                );
            }
            Ok(Outcome {
                identical,
                report,
                unified_diff: None,
            })
        }
        CompareMode::Mp3 => {
            let comparison = compare_mp3(left_path, right_path)?;
            let report = report_from_mp3(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Version => {
            let scheme = parse_scheme(&cli.version_scheme)?;
            let load_version = |argument: &str| -> Result<String> {
                let path = Path::new(argument);
                if path.is_file() {
                    Ok(read_text(path)?.trim().to_owned())
                } else {
                    Ok(argument.to_owned())
                }
            };
            let left_version = load_version(left)?;
            let right_version = load_version(right)?;
            let comparison = compare_versions(&left_version, &right_version, scheme)?;
            let report = report_from_version(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_equivalent(),
                report,
                unified_diff: None,
            })
        }
    }
}
