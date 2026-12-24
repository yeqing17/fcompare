use std::path::Path;

use fcompare_core::{CompareMode, Error, ReportFormat, Result, TextCompareOptions, VersionScheme};

use crate::{Cli, ModeArg};

fn parse_mode(mode: ModeArg) -> Option<CompareMode> {
    match mode {
        ModeArg::Auto => None,
        ModeArg::Text => Some(CompareMode::Text),
        ModeArg::Folder => Some(CompareMode::Folder),
        ModeArg::Archive => Some(CompareMode::Archive),
        ModeArg::Table => Some(CompareMode::Table),
        ModeArg::Image => Some(CompareMode::Image),
        ModeArg::Hex => Some(CompareMode::Hex),
        ModeArg::Mp3 => Some(CompareMode::Mp3),
        ModeArg::Version => Some(CompareMode::Version),
    }
}

fn looks_like_image(extension: &str) -> bool {
    matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
}

fn likely_text(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return true;
    };
    let sample = &bytes[..bytes.len().min(64 * 1024)];
    if sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) {
        return true; // UTF-16 BOM
    }
    if sample.contains(&0) {
        return false;
    }
    std::str::from_utf8(&bytes).is_ok()
}

pub(crate) fn resolve_mode(explicit: ModeArg, left: &str, right: &str) -> CompareMode {
    if let Some(mode) = parse_mode(explicit) {
        return mode;
    }
    let left_path = Path::new(left);
    let right_path = Path::new(right);
    if left_path.is_dir() || right_path.is_dir() {
        return CompareMode::Folder;
    }
    let extension = |path: &Path| {
        path.extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };
    let left_ext = extension(left_path);
    let right_ext = extension(right_path);
    if left_ext == "zip" || right_ext == "zip" {
        return CompareMode::Archive;
    }
    if looks_like_image(&left_ext) || looks_like_image(&right_ext) {
        return CompareMode::Image;
    }
    if left_ext == "mp3" || right_ext == "mp3" {
        return CompareMode::Mp3;
    }
    if matches!(
        left_ext.as_str(),
        "csv" | "tsv" | "tab" | "json" | "jsonl" | "ndjson" | "xlsx"
    ) || matches!(
        right_ext.as_str(),
        "csv" | "tsv" | "tab" | "json" | "jsonl" | "ndjson" | "xlsx"
    ) {
        return CompareMode::Table;
    }
    if likely_text(left_path) && likely_text(right_path) {
        CompareMode::Text
    } else {
        CompareMode::Hex
    }
}

pub(crate) fn parse_columns(value: &str, option: &str) -> Result<Vec<usize>> {
    let mut columns = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        columns.push(
            part.parse::<usize>()
                .map_err(|_| Error::Message(format!("invalid column {part:?} for {option}")))?,
        );
    }
    if columns.is_empty() {
        return Err(Error::Message(format!(
            "{option} needs at least one column"
        )));
    }
    Ok(columns)
}

pub(crate) fn parse_tolerance_overrides(value: &str) -> Result<Vec<(usize, f64)>> {
    parse_tolerance_overrides_for(
        value,
        "--numeric-tolerance-overrides",
        "numeric tolerance override",
    )
}

pub(crate) fn parse_relative_tolerance_overrides(value: &str) -> Result<Vec<(usize, f64)>> {
    parse_tolerance_overrides_for(
        value,
        "--relative-numeric-tolerance-overrides",
        "relative numeric tolerance override",
    )
}

fn parse_tolerance_overrides_for(
    value: &str,
    option: &str,
    label: &str,
) -> Result<Vec<(usize, f64)>> {
    let mut overrides = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((column, tolerance)) = part.split_once('=') else {
            return Err(Error::Message(format!(
                "invalid tolerance override {part:?} for {option}; expected COLUMN=TOLERANCE"
            )));
        };
        let column = column
            .trim()
            .parse::<usize>()
            .map_err(|_| Error::Message(format!("invalid column {column:?} for {option}")))?;
        let tolerance = tolerance.trim().parse::<f64>().map_err(|_| {
            Error::Message(format!(
                "invalid tolerance {tolerance:?} for column {column}"
            ))
        })?;
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Error::Message(format!(
                "{label} for column {column} must be a finite non-negative number"
            )));
        }
        overrides.push((column, tolerance));
    }
    if overrides.is_empty() {
        return Err(Error::Message(format!(
            "{option} needs at least one COLUMN=TOLERANCE pair"
        )));
    }
    Ok(overrides)
}

pub(crate) fn parse_key_columns(value: &str) -> Result<Vec<usize>> {
    parse_columns(value, "--key-columns")
}

pub(crate) fn parse_delimiter(value: &str) -> Result<u8> {
    let lower = value.to_ascii_lowercase();
    let delimiter = match lower.as_str() {
        "," | "comma" => b',',
        ";" | "semicolon" => b';',
        "|" | "pipe" => b'|',
        "tab" | "\\t" => b'\t',
        _ => {
            let bytes = value.as_bytes();
            if bytes.len() == 1 {
                bytes[0]
            } else {
                return Err(Error::Message(format!(
                    "invalid delimiter {value:?}; use a single character, tab, or \\t"
                )));
            }
        }
    };
    Ok(delimiter)
}

pub(crate) fn parse_report_format(cli: &Cli) -> Result<Option<ReportFormat>> {
    let Some(path) = &cli.report else {
        return Ok(None);
    };
    if let Some(spec) = &cli.report_format {
        let format = match spec.trim().to_ascii_lowercase().as_str() {
            "text" | "txt" => ReportFormat::Text,
            "markdown" | "md" => ReportFormat::Markdown,
            "html" | "htm" => ReportFormat::Html,
            "json" => ReportFormat::Json,
            other => {
                return Err(Error::Message(format!(
                    "unknown report format {other:?}; use text, markdown, html or json"
                )));
            }
        };
        return Ok(Some(format));
    }
    match ReportFormat::from_extension(path) {
        Some(format) => Ok(Some(format)),
        None => Err(Error::Message(format!(
            "cannot infer report format from {}; pass --report-format",
            path.display()
        ))),
    }
}

pub(crate) fn text_options(cli: &Cli) -> TextCompareOptions {
    TextCompareOptions {
        ignore_case: cli.ignore_case,
        ignore_whitespace: cli.ignore_whitespace,
        ignore_trailing_whitespace: cli.ignore_trailing_whitespace,
        ignore_blank_lines: cli.ignore_blank_lines,
        ignore_line_patterns: cli.ignore_line_patterns.clone(),
        ignore_line_regexes: cli.ignore_line_regexes.clone(),
        alignment_anchors: fcompare_core::parse_alignment_anchors(&cli.align_anchors.join(","))
            .unwrap_or_default(),
        ..TextCompareOptions::default()
    }
}

pub(crate) fn parse_scheme(value: &str) -> Result<VersionScheme> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(VersionScheme::Auto),
        "semver" | "semantic" => Ok(VersionScheme::SemVer),
        "natural" => Ok(VersionScheme::Natural),
        other => Err(Error::Message(format!(
            "unknown version scheme {other:?}; use auto, semver or natural"
        ))),
    }
}
