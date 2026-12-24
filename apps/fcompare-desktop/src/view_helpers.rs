//! Pure desktop display and text-formatting helpers.
//!
//! Kept free of application state so they can be unit tested and reused by
//! views without going through the orchestration shell.

use cpui::IconName;
use fcompare_core::{CompareMode, Report, VersionRankEntry, VersionRanking, table_row_tsv};
#[derive(Clone, Copy)]
pub enum MergeText {
    Base,
    Left,
    Right,
}

pub fn mode_icon(mode: CompareMode) -> IconName {
    match mode {
        CompareMode::Text => IconName::FileText,
        CompareMode::Folder => IconName::Folder,
        CompareMode::Archive => IconName::FileArchive,
        CompareMode::Table => IconName::Table,
        CompareMode::Image => IconName::Image,
        CompareMode::Hex => IconName::FileBinary,
        CompareMode::Mp3 => IconName::MusicNote,
        CompareMode::Version => IconName::Tag,
    }
}

pub fn hex_report(
    left_label: &str,
    right_label: &str,
    comparison: &fcompare_core::HexComparison,
) -> Report {
    let mut report =
        Report::new("Hex comparison report").with_subtitle(format!("{left_label} ↔ {right_label}"));
    let stats = &comparison.stats;
    report.push_stat("Left bytes", stats.left_bytes.to_string());
    report.push_stat("Right bytes", stats.right_bytes.to_string());
    report.push_stat("Equal bytes", stats.equal_bytes.to_string());
    report.push_stat("Inserted bytes", stats.inserted_bytes.to_string());
    report.push_stat("Deleted bytes", stats.deleted_bytes.to_string());
    report.push_stat(
        "Replaced (left → right)",
        format!(
            "{} → {}",
            stats.replaced_left_bytes, stats.replaced_right_bytes
        ),
    );
    report.push_stat("Hunks", stats.hunks.to_string());
    report.set_columns([
        "Status",
        "Left offset",
        "Right offset",
        "Left bytes (hex)",
        "Right bytes (hex)",
    ]);
    let mut listed = 0usize;
    for row in &comparison.rows {
        if !row.kind.is_difference() {
            continue;
        }
        if listed >= 500 {
            report.push_note("报告仅列出前 500 个变更行。");
            break;
        }
        report.push_row(
            row.kind.label(),
            [
                format!("0x{:08X}", row.left_offset),
                format!("0x{:08X}", row.right_offset),
                fcompare_core::hex::to_hex(&row.left),
                fcompare_core::hex::to_hex(&row.right),
            ],
        );
        listed += 1;
    }
    if listed == 0 {
        report.push_note("No byte differences.");
    }
    report.push_note("偏移量以十六进制显示。十六进制列每行最多显示 16 个字节。");
    report
}

/// Parses the desktop batch-version textarea: one version per line (blank lines
/// ignored), or a single comma-separated line when pasted onto one row. Spaces
/// inside a version label are preserved for Natural ordering.
pub fn parse_version_list_input(input: &str) -> Vec<String> {
    let lines: Vec<String> = input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if lines.len() == 1 && lines[0].contains(',') {
        return lines[0]
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
    }
    lines
}

/// Returns ranking entries in display order. Descending keeps precedence groups
/// intact (and original input order inside ties) while presenting larger
/// precedence groups first.
pub fn visible_rank_entries(ranking: &VersionRanking, descending: bool) -> Vec<VersionRankEntry> {
    if !descending {
        return ranking.entries.clone();
    }
    let mut groups: Vec<Vec<VersionRankEntry>> = Vec::new();
    for entry in &ranking.entries {
        if let Some(group) = groups.last_mut()
            && group[0].rank == entry.rank
        {
            group.push(entry.clone());
            continue;
        }
        groups.push(vec![entry.clone()]);
    }
    let mut visible = Vec::with_capacity(ranking.entries.len());
    for group in groups.into_iter().rev() {
        for (index, mut entry) in group.into_iter().enumerate() {
            entry.tied_with_previous = index > 0;
            visible.push(entry);
        }
    }
    visible
}

/// Formats a ranking as tab-separated text for clipboard export.
pub fn version_ranking_tsv(ranking: &VersionRanking, descending: bool) -> String {
    let mut lines = vec![table_row_tsv(&[
        "名次".to_owned(),
        "原序号".to_owned(),
        "版本".to_owned(),
        "规范化".to_owned(),
        "与上一项并列".to_owned(),
    ])];
    for entry in visible_rank_entries(ranking, descending) {
        lines.push(table_row_tsv(&[
            entry.rank.to_string(),
            (entry.original_index + 1).to_string(),
            entry.input,
            entry.normalized,
            if entry.tied_with_previous {
                "是"
            } else {
                "否"
            }
            .to_owned(),
        ]));
    }
    lines.join("\n")
}
