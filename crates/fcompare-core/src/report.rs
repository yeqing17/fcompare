//! Self-contained comparison reports rendered as text, Markdown, HTML or JSON.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::archive::ArchiveComparison;
use crate::error::{IoContext, Result};
use crate::folder::{EntryKind, FolderComparison};
use crate::image_compare::{ImageComparison, ImageFileMetadata};
use crate::mp3::Mp3Comparison;
use crate::table::TableComparison;
use crate::text::{RowKind, TextComparison};
use crate::version::{VersionComparison, VersionRanking};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportFormat {
    Text,
    Markdown,
    Html,
    Json,
}

impl ReportFormat {
    pub fn label(self) -> &'static str {
        match self {
            ReportFormat::Text => "Plain text",
            ReportFormat::Markdown => "Markdown",
            ReportFormat::Html => "HTML",
            ReportFormat::Json => "JSON",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ReportFormat::Text => "txt",
            ReportFormat::Markdown => "md",
            ReportFormat::Html => "html",
            ReportFormat::Json => "json",
        }
    }

    pub fn from_extension(path: &Path) -> Option<Self> {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("txt" | "text" | "log") => Some(ReportFormat::Text),
            Some("md" | "markdown") => Some(ReportFormat::Markdown),
            Some("html" | "htm") => Some(ReportFormat::Html),
            Some("json") => Some(ReportFormat::Json),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReportStat {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReportRow {
    pub status: String,
    pub cells: Vec<String>,
}

/// A document that can be rendered into any supported report format.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub title: String,
    pub subtitle: String,
    pub summary: Vec<ReportStat>,
    pub columns: Vec<String>,
    pub rows: Vec<ReportRow>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn push_stat(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.summary.push(ReportStat {
            label: label.into(),
            value: value.into(),
        });
    }

    pub fn set_columns(&mut self, columns: impl IntoIterator<Item = impl Into<String>>) {
        self.columns = columns.into_iter().map(Into::into).collect();
    }

    pub fn push_row(
        &mut self,
        status: impl Into<String>,
        cells: impl IntoIterator<Item = impl Into<String>>,
    ) {
        self.rows.push(ReportRow {
            status: status.into(),
            cells: cells.into_iter().map(Into::into).collect(),
        });
    }

    pub fn push_note(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }

    pub fn render(&self, format: ReportFormat) -> Result<String> {
        match format {
            ReportFormat::Text => Ok(self.render_text()),
            ReportFormat::Markdown => Ok(self.render_markdown()),
            ReportFormat::Html => Ok(self.render_html()),
            ReportFormat::Json => Ok(serde_json::to_string_pretty(self)?),
        }
    }

    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{}", self.title);
        if !self.subtitle.is_empty() {
            let _ = writeln!(out, "{}", self.subtitle);
        }
        let _ = writeln!(out, "{}", "=".repeat(self.title.chars().count().max(8)));
        if !self.summary.is_empty() {
            out.push('\n');
            let width = self
                .summary
                .iter()
                .map(|stat| stat.label.chars().count())
                .max()
                .unwrap_or(0);
            for stat in &self.summary {
                let _ = writeln!(
                    out,
                    "{:<width$} : {}",
                    stat.label,
                    sanitize_single_line(&stat.value),
                    width = width
                );
            }
        }
        if !self.columns.is_empty() {
            let all_rows: Vec<Vec<String>> = std::iter::once(self.columns.clone())
                .chain(self.rows.iter().map(|row| row.cells.clone()))
                .collect();
            let column_count = all_rows.iter().map(Vec::len).max().unwrap_or(0);
            let mut widths = vec![0_usize; column_count];
            for row in &all_rows {
                for (index, cell) in row.iter().enumerate() {
                    widths[index] = widths[index].max(cell.chars().count().min(60));
                }
            }
            out.push('\n');
            for (row_index, row) in all_rows.iter().enumerate() {
                let mut line = String::new();
                for (index, width) in widths.iter().enumerate() {
                    let cell = row.get(index).map(String::as_str).unwrap_or("");
                    let single = sanitize_single_line(cell);
                    let truncated: String = single.chars().take(60).collect();
                    let _ = write!(line, "{:<width$}  ", truncated, width = width);
                }
                let _ = writeln!(out, "{}", line.trim_end());
                if row_index == 0 {
                    let separator = widths
                        .iter()
                        .map(|width| "-".repeat((*width).max(1)))
                        .collect::<Vec<_>>()
                        .join("  ");
                    let _ = writeln!(out, "{separator}");
                }
            }
        }
        if !self.notes.is_empty() {
            out.push('\n');
            for note in &self.notes {
                let _ = writeln!(out, "• {note}");
            }
        }
        out
    }

    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# {}", self.title);
        if !self.subtitle.is_empty() {
            let _ = writeln!(out, "\n_{}_", escape_markdown(&self.subtitle));
        }
        if !self.summary.is_empty() {
            let _ = writeln!(out, "\n## Summary\n");
            let _ = writeln!(out, "| Field | Value |");
            let _ = writeln!(out, "| --- | --- |");
            for stat in &self.summary {
                let _ = writeln!(
                    out,
                    "| {} | {} |",
                    escape_markdown(&stat.label),
                    escape_markdown(&stat.value)
                );
            }
        }
        if !self.columns.is_empty() {
            let _ = writeln!(out, "\n## Details\n");
            let _ = writeln!(
                out,
                "| {} |",
                self.columns
                    .iter()
                    .map(|column| escape_markdown(column))
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
            let _ = writeln!(
                out,
                "| {} |",
                self.columns
                    .iter()
                    .map(|_| "---")
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
            for row in &self.rows {
                let cells: Vec<String> = (0..self.columns.len())
                    .map(|index| {
                        let cell = row.cells.get(index).map(String::as_str).unwrap_or("");
                        escape_markdown(&cell.replace("\r\n", "\n").replace('\n', " / "))
                    })
                    .collect();
                let _ = writeln!(out, "| {} |", cells.join(" | "));
            }
        }
        if !self.notes.is_empty() {
            let _ = writeln!(out, "\n## Notes\n");
            for note in &self.notes {
                let _ = writeln!(out, "- {}", escape_markdown(note));
            }
        }
        out
    }

    pub fn render_html(&self) -> String {
        let mut out = String::new();
        out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
        out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        let _ = writeln!(out, "<title>{}</title>", escape_html(&self.title));
        out.push_str("<style>\n:root{color-scheme:light dark}body{font-family:system-ui,sans-serif;max-width:1100px;margin:2rem auto;padding:0 1rem;line-height:1.45}table{border-collapse:collapse;width:100%;margin-top:.75rem}th,td{border:1px solid #8884;padding:.35rem .55rem;text-align:left;vertical-align:top}th{background:#8881}code{white-space:pre-wrap}.summary{list-style:none;padding:0}.summary li{padding:.2rem 0}footer{margin-top:2rem;color:#888;font-size:.85rem}.report-controls{display:flex;gap:1rem;align-items:center;flex-wrap:wrap;margin:.75rem 0}.report-controls label{display:flex;gap:.4rem;align-items:center}.report-controls input[type=search]{min-width:16rem;padding:.35rem .55rem;border:1px solid #8886;border-radius:4px;background:transparent;color:inherit}#report-count{color:#888;font-size:.9rem}tr[hidden]{display:none}\n</style>\n</head>\n<body>\n");
        let _ = writeln!(out, "<h1>{}</h1>", escape_html(&self.title));
        if !self.subtitle.is_empty() {
            let _ = writeln!(out, "<p><em>{}</em></p>", escape_html(&self.subtitle));
        }
        if !self.summary.is_empty() {
            out.push_str("<h2>Summary</h2>\n<ul class=\"summary\">\n");
            for stat in &self.summary {
                let _ = writeln!(
                    out,
                    "<li><strong>{}:</strong> {}</li>",
                    escape_html(&stat.label),
                    escape_html(&stat.value)
                );
            }
            out.push_str("</ul>\n");
        }
        if !self.columns.is_empty() {
            out.push_str("<h2>Details</h2>\n");
            if !self.rows.is_empty() {
                out.push_str("<div class=\"report-controls\"><label>Filter rows <input id=\"report-filter\" type=\"search\" placeholder=\"Search details…\" aria-label=\"Filter detail rows\"></label><label><input id=\"only-differences\" type=\"checkbox\"> Differences only</label><span id=\"report-count\" aria-live=\"polite\"></span></div>\n");
            }
            out.push_str("<table id=\"report-details\">\n<thead><tr>");
            for column in &self.columns {
                let _ = write!(out, "<th>{}</th>", escape_html(column));
            }
            out.push_str("</tr></thead>\n<tbody>\n");
            for row in &self.rows {
                let _ = write!(out, "<tr data-status=\"{}\">", escape_html(&row.status));
                for index in 0..self.columns.len() {
                    let cell = row.cells.get(index).map(String::as_str).unwrap_or("");
                    let _ = write!(out, "<td>{}</td>", escape_html(cell).replace('\n', "<br>"));
                }
                out.push_str("</tr>\n");
            }
            out.push_str("</tbody>\n</table>\n");
        }
        if !self.notes.is_empty() {
            out.push_str("<h2>Notes</h2>\n<ul>\n");
            for note in &self.notes {
                let _ = writeln!(out, "<li>{}</li>", escape_html(note));
            }
            out.push_str("</ul>\n");
        }
        if !self.columns.is_empty() && !self.rows.is_empty() {
            out.push_str("<script>\n(() => {\n  const table = document.getElementById('report-details');\n  if (!table) return;\n  const rows = Array.from(table.querySelectorAll('tbody tr'));\n  const query = document.getElementById('report-filter');\n  const onlyDifferences = document.getElementById('only-differences');\n  const count = document.getElementById('report-count');\n  const unchanged = new Set(['same', 'equal', 'identical', 'unchanged']);\n  const update = () => {\n    const needle = query.value.trim().toLowerCase();\n    const differencesOnly = onlyDifferences.checked;\n    let visible = 0;\n    for (const row of rows) {\n      const same = unchanged.has((row.dataset.status || '').trim().toLowerCase());\n      const matches = !needle || row.textContent.toLowerCase().includes(needle);\n      const show = matches && (!differencesOnly || !same);\n      row.hidden = !show;\n      if (show) visible += 1;\n    }\n    count.textContent = `${visible} / ${rows.length} rows`;\n  };\n  query.addEventListener('input', update);\n  onlyDifferences.addEventListener('change', update);\n  update();\n})();\n</script>\n");
        }
        let _ = writeln!(
            out,
            "<footer>Generated by Fcompare {}</footer>\n</body>\n</html>",
            escape_html(crate::VERSION)
        );
        out
    }
}

fn sanitize_single_line(value: &str) -> String {
    value
        .replace("\r\n", "⏎")
        .replace(['\n', '\r'], "⏎")
        .replace('\t', "    ")
}

fn escape_markdown(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('*', "\\*")
        .replace('_', "\\_")
        .replace('`', "\\`")
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Writes a report in the chosen format, creating parent directories.
pub fn write_report(path: &Path, report: &Report, format: ReportFormat) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_path(parent)?;
    }
    let rendered = report.render(format)?;
    std::fs::write(path, rendered).with_path(path)
}

fn verdict(is_identical: bool) -> &'static str {
    if is_identical {
        "Identical"
    } else {
        "Differences found"
    }
}

pub fn report_from_text(
    left_label: &str,
    right_label: &str,
    comparison: &TextComparison,
) -> Report {
    let mut report = Report::new("Fcompare · Text comparison")
        .with_subtitle(format!("{left_label} ↔ {right_label}"));
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat("Equal lines", comparison.stats.equal.to_string());
    report.push_stat("Changed lines", comparison.stats.changed.to_string());
    report.push_stat("Left-only lines", comparison.stats.deleted.to_string());
    report.push_stat("Right-only lines", comparison.stats.inserted.to_string());
    report.push_stat("Difference regions", comparison.hunks.len().to_string());
    if !comparison.options.alignment_anchors.is_empty() {
        report.push_stat(
            "Manual alignment anchors",
            comparison.options.alignment_anchors.len().to_string(),
        );
    }
    if comparison.stats.ignored_left_pattern_lines > 0
        || comparison.stats.ignored_right_pattern_lines > 0
    {
        report.push_stat(
            "Left lines ignored by patterns",
            comparison.stats.ignored_left_pattern_lines.to_string(),
        );
        report.push_stat(
            "Right lines ignored by patterns",
            comparison.stats.ignored_right_pattern_lines.to_string(),
        );
    }
    report.set_columns(["Status", "Left #", "Left", "Right #", "Right"]);
    for row in &comparison.rows {
        if row.kind == RowKind::Equal {
            continue;
        }
        report.push_row(
            row.kind.label(),
            [
                row.kind.label().to_owned(),
                row.left_no.map(|n| n.to_string()).unwrap_or_default(),
                row.left.clone(),
                row.right_no.map(|n| n.to_string()).unwrap_or_default(),
                row.right.clone(),
            ],
        );
    }
    if comparison.rows.iter().any(|row| row.is_eol_only()) {
        report.push_note("Some rows differ only by their line-ending bytes.");
    }
    report
}

pub fn report_from_folder(comparison: &FolderComparison, only_differences: bool) -> Report {
    let mut report = Report::new("Fcompare · Folder comparison").with_subtitle(format!(
        "{} ↔ {}",
        comparison.left_root.display(),
        comparison.right_root.display()
    ));
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat("Entries", comparison.stats.total.to_string());
    report.push_stat("Files", comparison.stats.files.to_string());
    report.push_stat("Directories", comparison.stats.directories.to_string());
    report.push_stat("Different", comparison.stats.different.to_string());
    report.push_stat("Left only", comparison.stats.left_only.to_string());
    report.push_stat("Right only", comparison.stats.right_only.to_string());
    report.push_stat("Renamed", comparison.stats.renamed.to_string());
    report.push_stat(
        "Type mismatch",
        comparison.stats.type_mismatches.to_string(),
    );
    report.set_columns([
        "Status",
        "Relative path",
        "Left size",
        "Right size",
        "Left modified (ms)",
        "Right modified (ms)",
    ]);
    for entry in &comparison.entries {
        if only_differences && !entry.kind.is_difference() {
            continue;
        }
        report.push_row(
            entry.kind.label(),
            [
                entry.kind.label().to_owned(),
                entry.relative_path.clone(),
                entry
                    .left
                    .as_ref()
                    .map(|info| info.size.to_string())
                    .unwrap_or_default(),
                entry
                    .right
                    .as_ref()
                    .map(|info| info.size.to_string())
                    .unwrap_or_default(),
                entry
                    .left
                    .as_ref()
                    .and_then(|info| info.modified)
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                entry
                    .right
                    .as_ref()
                    .and_then(|info| info.modified)
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            ],
        );
    }
    report
}

pub fn report_from_table(
    left_label: &str,
    right_label: &str,
    comparison: &TableComparison,
) -> Report {
    let mut report = Report::new("Fcompare · Table comparison")
        .with_subtitle(format!("{left_label} ↔ {right_label}"));
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat("Rows", comparison.stats.left_lines.to_string());
    report.push_stat("Changed rows", comparison.stats.changed.to_string());
    report.push_stat("Left-only rows", comparison.stats.deleted.to_string());
    report.push_stat("Right-only rows", comparison.stats.inserted.to_string());
    if !comparison.changed_headers.is_empty() {
        let names: Vec<&str> = comparison
            .changed_headers
            .iter()
            .filter_map(|&index| comparison.columns.get(index).map(String::as_str))
            .collect();
        report.push_stat("Changed headers", names.join(", "));
    }
    let mut columns = vec!["Status", "Left #", "Right #"];
    columns.extend(comparison.columns.iter().map(String::as_str));
    report.set_columns(columns);
    for row in &comparison.rows {
        if row.kind == RowKind::Equal {
            continue;
        }
        let mut cells = vec![
            row.kind.label().to_owned(),
            row.left_no.map(|n| n.to_string()).unwrap_or_default(),
            row.right_no.map(|n| n.to_string()).unwrap_or_default(),
        ];
        for column in 0..comparison.columns.len() {
            let marker = if row.cell_changed(column) {
                " [≠]"
            } else {
                ""
            };
            cells.push(format!("{}{}", row.left_cell(column), marker));
        }
        report.push_row(row.kind.label(), cells);
    }
    report
}

pub fn report_from_image(
    left_label: &str,
    right_label: &str,
    comparison: &ImageComparison,
) -> Report {
    let mut report = Report::new("Fcompare · Image comparison")
        .with_subtitle(format!("{left_label} ↔ {right_label}"));
    let stats = &comparison.stats;
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat(
        "Left dimensions",
        format!("{} × {}", stats.left_width, stats.left_height),
    );
    report.push_stat(
        "Right dimensions",
        format!("{} × {}", stats.right_width, stats.right_height),
    );
    report.push_stat(
        "Diff canvas",
        format!("{} × {}", stats.canvas_width, stats.canvas_height),
    );
    report.push_stat(
        "Offset alignment",
        if comparison.options.auto_align_offset {
            format!("auto (±{} px)", comparison.options.offset_search_radius)
        } else {
            "manual".to_owned()
        },
    );
    report.push_stat(
        "Applied offset",
        format!("({}, {})", stats.applied_offset_x, stats.applied_offset_y),
    );
    let image_file = |metadata: &ImageFileMetadata| {
        let mut text = format!(
            "{} · {} · {} bits/pixel · {} bytes",
            metadata.format, metadata.decoded_color, metadata.bits_per_pixel, metadata.file_size
        );
        if metadata.exif_orientation != 1 {
            text.push_str(&format!(
                " · EXIF orientation {} ({})",
                metadata.exif_orientation,
                metadata.exif_orientation_label()
            ));
        }
        text
    };
    if let Some(left) = &comparison.left_metadata {
        report.push_stat("Left file metadata", image_file(left));
    }
    if let Some(right) = &comparison.right_metadata {
        report.push_stat("Right file metadata", image_file(right));
    }
    report.push_stat(
        "Different pixels",
        format!("{} / {}", stats.differing_pixels, stats.total_pixels),
    );
    report.push_stat("Difference", format!("{:.3}%", stats.differing_percent));
    report.push_stat("Max channel delta", stats.max_channel_delta.to_string());
    report.push_stat(
        "Mean absolute error",
        format!("{:.3}", stats.mean_absolute_error),
    );
    report.push_stat("Tolerance", comparison.options.tolerance.to_string());
    report.push_stat(
        "Alpha compared",
        if comparison.options.ignore_alpha {
            "No"
        } else {
            "Yes"
        },
    );
    report.push_note(
        "The verdict is pixel-based after EXIF orientation is applied during decoding. File \
         format, decoded colour type, orientation and file size are shown for information only \
         and do not affect the verdict.",
    );
    report
}

pub fn report_from_mp3(left_label: &str, right_label: &str, comparison: &Mp3Comparison) -> Report {
    let mut report = Report::new("Fcompare · MP3 comparison")
        .with_subtitle(format!("{left_label} ↔ {right_label}"));
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat("Differences", comparison.differences.len().to_string());
    report.set_columns(["Property", "Left", "Right", "Match"]);
    let left = &comparison.left;
    let right = &comparison.right;
    let mut field = |property: &str, a: String, b: String| {
        let same = a == b;
        report.push_row(
            if same { "Equal" } else { "Different" },
            [
                property.to_owned(),
                a,
                b,
                if same { "yes" } else { "no" }.to_owned(),
            ],
        );
    };
    field("MPEG version", left.version.clone(), right.version.clone());
    field("Layer", left.layer.clone(), right.layer.clone());
    field(
        "Sample rate",
        format!("{} Hz", left.sample_rate),
        format!("{} Hz", right.sample_rate),
    );
    field(
        "Channels",
        left.channels.to_string(),
        right.channels.to_string(),
    );
    field(
        "Duration",
        format!("{:.3} s", left.duration_seconds),
        format!("{:.3} s", right.duration_seconds),
    );
    field(
        "Average bitrate",
        format!("{:.1} kbps", left.average_bitrate_kbps),
        format!("{:.1} kbps", right.average_bitrate_kbps),
    );
    field(
        "Bitrate mode",
        left.bitrate_mode().to_owned(),
        right.bitrate_mode().to_owned(),
    );
    field("Frames", left.frames.to_string(), right.frames.to_string());
    for ((label, left_value), (_, right_value)) in
        left.id3.fields().into_iter().zip(right.id3.fields())
    {
        if left_value.is_none() && right_value.is_none() {
            continue;
        }
        field(
            label,
            left_value.unwrap_or("—").to_owned(),
            right_value.unwrap_or("—").to_owned(),
        );
    }
    field(
        "ID3v2 bytes",
        left.id3v2_bytes.to_string(),
        right.id3v2_bytes.to_string(),
    );
    field(
        "ID3v1 tag",
        if left.has_id3v1 { "yes" } else { "no" }.to_owned(),
        if right.has_id3v1 { "yes" } else { "no" }.to_owned(),
    );
    field(
        "File size (bytes)",
        left.file_size.to_string(),
        right.file_size.to_string(),
    );
    for difference in &comparison.differences {
        report.push_note(difference.clone());
    }
    report
}

/// Report for a read-only ZIP archive comparison.
///
/// With `only_differences` set, identical entries are omitted from the detail
/// table; summary counters always describe the whole archive.
pub fn report_from_archive(comparison: &ArchiveComparison, only_differences: bool) -> Report {
    let mut report = Report::new("Fcompare · ZIP archive comparison").with_subtitle(format!(
        "{} ↔ {}",
        comparison.left_archive.display(),
        comparison.right_archive.display()
    ));
    report.push_stat("Verdict", verdict(comparison.is_identical()));
    report.push_stat("Differences", comparison.stats.differences().to_string());
    report.push_stat("Left entries", comparison.stats.left_entries.to_string());
    report.push_stat("Right entries", comparison.stats.right_entries.to_string());
    report.push_stat("Identical", comparison.stats.identical.to_string());
    report.push_stat("Different", comparison.stats.different.to_string());
    report.push_stat("Left only", comparison.stats.left_only.to_string());
    report.push_stat("Right only", comparison.stats.right_only.to_string());
    report.set_columns([
        "Status",
        "Path",
        "Left size",
        "Right size",
        "Left packed",
        "Right packed",
    ]);
    let size = |entry: &Option<crate::archive::ArchiveEntry>| {
        entry
            .as_ref()
            .map(|entry| format!("{} B", entry.uncompressed_size))
            .unwrap_or_else(|| "—".to_owned())
    };
    let packed = |entry: &Option<crate::archive::ArchiveEntry>| {
        entry
            .as_ref()
            .map(|entry| format!("{} B", entry.compressed_size))
            .unwrap_or_else(|| "—".to_owned())
    };
    for entry in &comparison.entries {
        if only_differences && !entry.kind.is_difference() {
            continue;
        }
        report.push_row(
            entry.kind.label(),
            [
                entry.kind.label().to_owned(),
                entry.path.clone(),
                size(&entry.left),
                size(&entry.right),
                packed(&entry.left),
                packed(&entry.right),
            ],
        );
    }
    report.push_note(
        "Archive entries are compared by path, CRC32 and uncompressed size from the central directory. Nothing is extracted.",
    );
    report
}

pub fn report_from_version(
    left_label: &str,
    right_label: &str,
    comparison: &VersionComparison,
) -> Report {
    let mut report = Report::new("Fcompare · Version comparison")
        .with_subtitle(format!("{left_label} ↔ {right_label}"));
    report.push_stat("Scheme", comparison.scheme.label().to_string());
    report.push_stat(
        "Ordering",
        format!(
            "{left_label} {} {right_label}",
            comparison.ordering.symbol()
        ),
    );
    report.push_stat(
        "Equivalent precedence",
        if comparison.is_equivalent() {
            "Yes"
        } else {
            "No"
        }
        .to_string(),
    );
    if let Some(compatible) = comparison.compatible {
        report.push_stat("Same major version", if compatible { "Yes" } else { "No" });
    }
    report.set_columns(["Component", "Left", "Right", "Different"]);
    let common = comparison
        .left_parts
        .len()
        .max(comparison.right_parts.len());
    for index in 0..common {
        let a = comparison
            .left_parts
            .get(index)
            .cloned()
            .unwrap_or_default();
        let b = comparison
            .right_parts
            .get(index)
            .cloned()
            .unwrap_or_default();
        report.push_row(
            if a == b { "Equal" } else { "Different" },
            [
                format!("Part {}", index + 1),
                a.clone(),
                b.clone(),
                if a == b { "no" } else { "yes" }.to_owned(),
            ],
        );
    }
    report.push_stat("Left normalized", comparison.left_normalized.clone());
    report.push_stat("Right normalized", comparison.right_normalized.clone());
    for difference in &comparison.differences {
        report.push_note(difference.to_string());
    }
    let _ = EntryKind::Identical;
    report
}

pub fn report_from_version_ranking(ranking: &VersionRanking) -> Report {
    let tied = ranking
        .entries
        .iter()
        .filter(|entry| entry.tied_with_previous)
        .count();
    let mut report = Report::new("Fcompare · Version ranking").with_subtitle(format!(
        "{} versions · ascending precedence · {}",
        ranking.len(),
        ranking.scheme.label()
    ));
    report.push_stat("Scheme", ranking.scheme.label().to_string());
    report.push_stat("Inputs", ranking.len().to_string());
    report.push_stat(
        "Distinct precedence levels",
        (ranking.len() - tied).to_string(),
    );
    report.push_stat("Tied with previous", tied.to_string());
    report.set_columns([
        "Rank",
        "Original #",
        "Input",
        "Normalized",
        "Tied with previous",
    ]);
    for entry in &ranking.entries {
        report.push_row(
            "same",
            [
                entry.rank.to_string(),
                (entry.original_index + 1).to_string(),
                entry.input.clone(),
                entry.normalized.clone(),
                if entry.tied_with_previous {
                    "yes"
                } else {
                    "no"
                }
                .to_owned(),
            ],
        );
    }
    report.push_note(
        "Versions are sorted ascending by precedence. Equivalent versions keep their input order and share a rank; the next distinct version skips the occupied positions (1, 2, 2, 4).",
    );
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_report_contains_core_sections() {
        let comparison = crate::text::compare_text("a\nb\n", "a\nc\n");
        let report = report_from_text("left.txt", "right.txt", &comparison);
        let text = report.render(ReportFormat::Text).unwrap();
        assert!(text.contains("Fcompare · Text comparison"));
        assert!(text.contains("left.txt ↔ right.txt"));
        assert!(text.contains("Verdict"));
        assert!(text.contains("Changed"));
        let markdown = report.render(ReportFormat::Markdown).unwrap();
        assert!(markdown.contains("# Fcompare"));
        assert!(markdown.contains("| Field | Value |"));
        let html = report.render(ReportFormat::Html).unwrap();
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<table id=\"report-details\">"));
        let json = report.render(ReportFormat::Json).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "Fcompare · Text comparison");
    }

    #[test]
    fn html_escapes_untrusted_content() {
        let mut report = Report::new("<script>alert(1)</script>");
        report.push_row("x", ["<b>", "a & b"]);
        report.set_columns(["<c>", "d"]);
        let html = report.render_html();
        assert!(!html.contains("<script>alert(1)"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&lt;b&gt;"));
        assert!(html.contains("a &amp; b"));
    }

    #[test]
    fn html_report_includes_client_side_detail_filters() {
        let mut report = Report::new("Filterable report");
        report.set_columns(["Status", "Name"]);
        report.push_row("same", ["Ada"]);
        report.push_row("changed", ["Grace"]);
        report.push_row("Equal", ["Linus"]);
        let html = report.render_html();
        assert!(html.contains("id=\"report-filter\""));
        assert!(html.contains("id=\"only-differences\""));
        assert!(html.contains("id=\"report-count\""));
        assert!(html.contains("<tr data-status=\"same\">"));
        assert!(html.contains("<tr data-status=\"changed\">"));
        assert!(html.contains("<tr data-status=\"Equal\">"));
        assert!(html.contains("row.hidden = !show;"));
    }

    #[test]
    fn markdown_escapes_pipes() {
        let mut report = Report::new("t");
        report.set_columns(["A"]);
        report.push_row("x", ["a | b"]);
        let markdown = report.render_markdown();
        assert!(markdown.contains("a \\| b"));
    }

    #[test]
    fn format_from_extension() {
        assert_eq!(
            ReportFormat::from_extension(Path::new("out.HTML")),
            Some(ReportFormat::Html)
        );
        assert_eq!(
            ReportFormat::from_extension(Path::new("out.md")),
            Some(ReportFormat::Markdown)
        );
        assert_eq!(ReportFormat::from_extension(Path::new("out.bin")), None);
    }

    #[test]
    fn mp3_report_includes_id3_tag_rows() {
        use crate::mp3::{Id3Tags, Mp3Comparison, Mp3Info};

        let info = |title: Option<&str>, composer: Option<&str>| Mp3Info {
            version: "MPEG-1".to_owned(),
            layer: "Layer III".to_owned(),
            sample_rate: 44_100,
            channels: 2,
            bitrate_kbps: 128,
            average_bitrate_kbps: 128.0,
            frames: 1,
            samples: 1152,
            duration_seconds: 0.026,
            is_vbr: false,
            vbr_header: None,
            declared_frames: None,
            id3v2_bytes: 0,
            has_id3v1: false,
            id3: Id3Tags {
                title: title.map(str::to_owned),
                composer: composer.map(str::to_owned),
                ..Default::default()
            },
            file_size: 128,
        };
        let comparison = Mp3Comparison {
            left: info(Some("Featherlight"), Some("Ada Lovelace")),
            right: info(Some("Featherlight (Live)"), None),
            differences: vec![
                "ID3 title: Featherlight ≠ Featherlight (Live)".to_owned(),
                "ID3 composer: Ada Lovelace ≠ —".to_owned(),
            ],
            duration_delta_seconds: 0.0,
        };

        let report = report_from_mp3("left.mp3", "right.mp3", &comparison);
        let title = report
            .rows
            .iter()
            .find(|row| row.cells.first().map(String::as_str) == Some("ID3 title"))
            .expect("ID3 title row");
        assert_eq!(title.status, "Different");
        assert_eq!(title.cells[1], "Featherlight");
        assert_eq!(title.cells[2], "Featherlight (Live)");
        let composer = report
            .rows
            .iter()
            .find(|row| row.cells.first().map(String::as_str) == Some("ID3 composer"))
            .expect("ID3 composer row");
        assert_eq!(composer.status, "Different");
        assert_eq!(composer.cells[2], "—");
        assert!(
            !report
                .rows
                .iter()
                .any(|row| row.cells.first().map(String::as_str) == Some("ID3 genre"))
        );
    }

    #[test]
    fn archive_report_counts_and_detail_rows() {
        use crate::archive::{
            ArchiveComparisonEntry, ArchiveEntry, ArchiveEntryKind, ArchiveStats,
        };

        let entry = |path: &str, size: u64| ArchiveEntry {
            path: path.to_owned(),
            is_dir: false,
            method: 8,
            crc32: 0,
            compressed_size: size / 2,
            uncompressed_size: size,
            encrypted: false,
            local_header_offset: 0,
        };
        let comparison = ArchiveComparison {
            left_archive: "left.zip".into(),
            right_archive: "right.zip".into(),
            entries: vec![
                ArchiveComparisonEntry {
                    path: "same.txt".to_owned(),
                    kind: ArchiveEntryKind::Identical,
                    left: Some(entry("same.txt", 10)),
                    right: Some(entry("same.txt", 10)),
                },
                ArchiveComparisonEntry {
                    path: "changed.txt".to_owned(),
                    kind: ArchiveEntryKind::Different,
                    left: Some(entry("changed.txt", 10)),
                    right: Some(entry("changed.txt", 12)),
                },
                ArchiveComparisonEntry {
                    path: "only.txt".to_owned(),
                    kind: ArchiveEntryKind::RightOnly,
                    left: None,
                    right: Some(entry("only.txt", 12)),
                },
            ],
            stats: ArchiveStats {
                left_entries: 3,
                right_entries: 3,
                identical: 1,
                different: 1,
                left_only: 0,
                right_only: 1,
            },
        };
        let all = report_from_archive(&comparison, false);
        assert_eq!(all.rows.len(), 3);
        assert!(all.rows.iter().any(|row| row.cells[0] == "right only"));
        assert!(all.rows.iter().any(|row| row.cells[2] == "—"));
        let only_diffs = report_from_archive(&comparison, true);
        assert_eq!(only_diffs.rows.len(), 2);
        assert!(only_diffs.rows.iter().all(|row| row.cells[1] != "same.txt"));
        let markdown = all.render_markdown();
        assert!(markdown.contains("ZIP archive comparison"));
        assert!(markdown.contains("only.txt"));
    }

    #[test]
    fn version_ranking_report_preserves_ties_stability_and_columns() {
        let ranking = crate::version::rank_versions(
            &["1.10.0", "1.2.0", "v1.2.0", "2.0.0-rc.1"],
            crate::version::VersionScheme::Auto,
        )
        .unwrap();
        let report = report_from_version_ranking(&ranking);
        assert_eq!(report.title, "Fcompare · Version ranking");
        assert_eq!(
            report.subtitle,
            "4 versions · ascending precedence · SemVer"
        );
        let stats = |label: &str| {
            report
                .summary
                .iter()
                .find(|stat| stat.label == label)
                .map(|stat| stat.value.as_str())
        };
        assert_eq!(stats("Scheme"), Some("SemVer"));
        assert_eq!(stats("Inputs"), Some("4"));
        assert_eq!(stats("Distinct precedence levels"), Some("3"));
        assert_eq!(stats("Tied with previous"), Some("1"));
        assert_eq!(
            report.columns,
            [
                "Rank",
                "Original #",
                "Input",
                "Normalized",
                "Tied with previous"
            ]
        );
        let rows: Vec<Vec<&str>> = report
            .rows
            .iter()
            .map(|row| row.cells.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(
            rows,
            [
                ["1", "2", "1.2.0", "1.2.0", "no"],
                ["1", "3", "v1.2.0", "1.2.0", "yes"],
                ["3", "1", "1.10.0", "1.10.0", "no"],
                ["4", "4", "2.0.0-rc.1", "2.0.0-rc.1", "no"],
            ]
        );
        assert!(report.rows.iter().all(|row| row.status == "same"));
        assert!(report.notes.join(" ").contains("(1, 2, 2, 4)"));
        let markdown = report.render(ReportFormat::Markdown).unwrap();
        assert!(markdown.contains("Fcompare · Version ranking"));
        assert!(markdown.contains("Tied with previous"));
        assert!(markdown.contains("v1.2.0"));
        let json: serde_json::Value =
            serde_json::from_str(&report.render(ReportFormat::Json).unwrap()).unwrap();
        assert_eq!(json["rows"][1]["cells"][4], "yes");
    }
}
