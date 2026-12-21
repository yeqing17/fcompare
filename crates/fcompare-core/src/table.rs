//! Delimited text (CSV/TSV) comparison.
//!
//! Rows can be aligned by position (classic diff) or matched by one or more key
//! columns. Cells are compared with optional case/whitespace normalisation and
//! the differing column indexes are reported for highlighting.

use std::collections::{HashMap, VecDeque};
use std::path::Path;

use csv::ReaderBuilder;
use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};

use crate::error::{Error, IoContext, Result};
use crate::text::{ChangeHunk, DiffStats, RowKind};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableCompareOptions {
    /// Field delimiter byte, e.g. `b','` or `b'\t'`. Zero auto-detects from
    /// the first non-empty lines of both inputs.
    pub delimiter: u8,
    /// Treat the first record as column names and do not diff it as a data row.
    pub has_header: bool,
    /// Case-insensitive cell comparison.
    pub ignore_case: bool,
    /// Trim cells and collapse internal whitespace before comparing.
    pub ignore_whitespace: bool,
    /// Zero-based columns forming the row key. Empty means align by row order.
    pub key_columns: Vec<usize>,
    /// Columns to compare; empty means every column.
    pub compare_columns: Vec<usize>,
    /// Zero-based columns to exclude from the compared columns. Applied after
    /// `compare_columns`; ignored columns are validated against that selection
    /// and at least one compared column must remain. Keys still align rows even
    /// when a key column is also ignored for comparison.
    #[serde(default)]
    pub ignore_columns: Vec<usize>,
    /// Match columns by header name instead of position. Requires a header row.
    /// The left header order is authoritative; unmatched right columns are appended.
    #[serde(default)]
    pub align_columns_by_name: bool,
    /// Optional explicit column-name pairs `LEFT=RIGHT`, comma separated.
    /// Non-empty aliases imply header-name alignment and take precedence over
    /// identical-name matching. Names ignore letter case and surrounding space.
    #[serde(default)]
    pub column_aliases: String,
    /// Skip rows where every cell is empty.
    pub ignore_empty_rows: bool,
    /// Absolute tolerance when both compared cells are finite numbers.
    /// Zero compares numeric text exactly. Key columns remain exact.
    #[serde(default)]
    pub numeric_tolerance: f64,
    /// Relative tolerance: finite numbers compare equal when their absolute
    /// difference is at most this fraction of the larger absolute value.
    #[serde(default)]
    pub relative_numeric_tolerance: f64,
    /// Zero-based compared columns that use the global numeric tolerance thresholds.
    /// Empty applies them to every compared column. Per-column overrides below
    /// apply independently of this list.
    #[serde(default)]
    pub numeric_tolerance_columns: Vec<usize>,
    /// Per-column absolute tolerances as (zero-based column, tolerance) pairs.
    /// A column listed here uses its own absolute tolerance even when it is not
    /// covered by `numeric_tolerance_columns`. Relative tolerance uses the
    /// relative override below when present, otherwise `relative_numeric_tolerance`.
    #[serde(default)]
    pub numeric_tolerance_overrides: Vec<(usize, f64)>,
    /// Per-column relative tolerances as (zero-based column, fraction) pairs.
    /// A column listed here uses its own relative tolerance even when it is not
    /// covered by `numeric_tolerance_columns`.
    #[serde(default)]
    pub relative_numeric_tolerance_overrides: Vec<(usize, f64)>,
    /// Parse ISO-8601-like date/time values and compare their UTC instants.
    /// Date/time-only comparisons are exact when both numeric tolerances are zero;
    /// otherwise numeric tolerances apply to the difference in seconds.
    #[serde(default)]
    pub parse_dates: bool,
    /// XLSX only: worksheet name (case-insensitive) or a one-based position in
    /// workbook order. Empty selects the first worksheet.
    #[serde(default)]
    pub xlsx_sheet: String,
}

impl Default for TableCompareOptions {
    fn default() -> Self {
        Self {
            delimiter: 0,
            has_header: true,
            ignore_case: false,
            ignore_whitespace: false,
            key_columns: Vec::new(),
            compare_columns: Vec::new(),
            ignore_columns: Vec::new(),
            align_columns_by_name: false,
            column_aliases: String::new(),
            ignore_empty_rows: true,
            numeric_tolerance: 0.0,
            relative_numeric_tolerance: 0.0,
            numeric_tolerance_columns: Vec::new(),
            numeric_tolerance_overrides: Vec::new(),
            relative_numeric_tolerance_overrides: Vec::new(),
            parse_dates: false,
            xlsx_sheet: String::new(),
        }
    }
}

impl TableCompareOptions {
    pub fn with_delimiter(mut self, delimiter: u8) -> Self {
        self.delimiter = delimiter;
        self
    }

    pub fn with_header(mut self, has_header: bool) -> Self {
        self.has_header = has_header;
        self
    }

    pub fn with_ignore_case(mut self, value: bool) -> Self {
        self.ignore_case = value;
        self
    }

    pub fn with_key_columns(mut self, columns: impl IntoIterator<Item = usize>) -> Self {
        self.key_columns = columns.into_iter().collect();
        self
    }

    pub fn with_compare_columns(mut self, columns: impl IntoIterator<Item = usize>) -> Self {
        self.compare_columns = columns.into_iter().collect();
        self
    }

    pub fn with_ignore_columns(mut self, columns: impl IntoIterator<Item = usize>) -> Self {
        self.ignore_columns = columns.into_iter().collect();
        self
    }

    pub fn with_align_columns_by_name(mut self, value: bool) -> Self {
        self.align_columns_by_name = value;
        self
    }

    pub fn with_column_aliases(mut self, aliases: impl Into<String>) -> Self {
        self.column_aliases = aliases.into();
        self
    }

    pub fn with_numeric_tolerance(mut self, tolerance: f64) -> Self {
        self.numeric_tolerance = tolerance;
        self
    }

    pub fn with_relative_numeric_tolerance(mut self, tolerance: f64) -> Self {
        self.relative_numeric_tolerance = tolerance;
        self
    }

    pub fn with_numeric_tolerance_columns(
        mut self,
        columns: impl IntoIterator<Item = usize>,
    ) -> Self {
        self.numeric_tolerance_columns = columns.into_iter().collect();
        self
    }

    pub fn with_numeric_tolerance_overrides(
        mut self,
        overrides: impl IntoIterator<Item = (usize, f64)>,
    ) -> Self {
        self.numeric_tolerance_overrides = overrides.into_iter().collect();
        self
    }

    pub fn with_relative_numeric_tolerance_overrides(
        mut self,
        overrides: impl IntoIterator<Item = (usize, f64)>,
    ) -> Self {
        self.relative_numeric_tolerance_overrides = overrides.into_iter().collect();
        self
    }

    pub fn with_parse_dates(mut self, value: bool) -> Self {
        self.parse_dates = value;
        self
    }

    pub fn with_xlsx_sheet(mut self, sheet: impl Into<String>) -> Self {
        self.xlsx_sheet = sheet.into();
        self
    }
}

#[derive(Clone, Debug)]
pub struct TableRow {
    /// 1-based record number in the left source file (header included).
    pub left_no: Option<usize>,
    pub right_no: Option<usize>,
    pub left: Vec<String>,
    pub right: Vec<String>,
    pub kind: RowKind,
    /// Zero-based column indexes whose normalised value differs.
    pub changed_columns: Vec<usize>,
}

impl TableRow {
    pub fn left_cell(&self, column: usize) -> &str {
        self.left.get(column).map(String::as_str).unwrap_or("")
    }

    pub fn right_cell(&self, column: usize) -> &str {
        self.right.get(column).map(String::as_str).unwrap_or("")
    }

    pub fn cell_changed(&self, column: usize) -> bool {
        self.changed_columns.contains(&column)
    }
}

/// Serialise one table record as a single TSV line suitable for the clipboard.
///
/// Cells containing tabs, line breaks or quote characters are wrapped in
/// RFC 4180-style double quotes; embedded quotes are doubled.
pub fn table_row_tsv(cells: &[String]) -> String {
    cells
        .iter()
        .map(|cell| {
            if cell.contains(['\t', '\n', '\r', '"']) {
                format!("\"{}\"", cell.replace('"', "\"\""))
            } else {
                cell.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\t")
}

#[derive(Clone, Debug)]
pub struct TableComparison {
    pub columns: Vec<String>,
    /// Columns whose header label differs between the two sides.
    pub changed_headers: Vec<usize>,
    pub rows: Vec<TableRow>,
    pub stats: DiffStats,
    pub hunks: Vec<ChangeHunk>,
    pub options: TableCompareOptions,
    pub left_record_count: usize,
    pub right_record_count: usize,
}

impl TableComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.differences() == 0 && self.changed_headers.is_empty()
    }

    pub fn difference_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.kind != RowKind::Equal)
            .map(|(index, _)| index)
            .collect()
    }

    pub fn next_difference_row(&self, current: Option<usize>) -> Option<usize> {
        let indices = self.difference_indices();
        if indices.is_empty() {
            return None;
        }
        let from = current.unwrap_or(usize::MAX);
        indices
            .iter()
            .copied()
            .find(|&index| index > from)
            .or_else(|| indices.first().copied())
    }

    pub fn previous_difference_row(&self, current: Option<usize>) -> Option<usize> {
        let indices = self.difference_indices();
        if indices.is_empty() {
            return None;
        }
        let from = current.unwrap_or(usize::MAX);
        indices
            .iter()
            .rev()
            .copied()
            .find(|&index| index < from)
            .or_else(|| indices.last().copied())
    }
}

fn first_record_delimiter_count(text: &str, delimiter: u8) -> usize {
    let text = strip_bom(text);
    let mut start = 0;
    while start < text.len() {
        let end = text[start..]
            .find('\n')
            .map_or(text.len(), |offset| start + offset + 1);
        if !text[start..end].trim().is_empty() {
            break;
        }
        start = end;
    }
    let bytes = &text.as_bytes()[start..];
    let mut count = 0;
    let mut in_quotes = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_quotes {
            if byte == b'"' {
                if bytes.get(index + 1) == Some(&b'"') {
                    index += 2;
                    continue;
                }
                in_quotes = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => in_quotes = true,
            b'\r' | b'\n' => break,
            byte if byte == delimiter => count += 1,
            _ => {}
        }
        index += 1;
    }
    count
}

/// Guesses a delimiter from the first non-empty record.
///
/// Delimiters inside quoted fields are ignored, including escaped quotes and
/// embedded line breaks in a quoted header.
pub fn guess_delimiter(text: &str) -> u8 {
    let candidates = [b',', b'\t', b';', b'|'];
    let mut best = b',';
    let mut best_count = 0_usize;
    for candidate in candidates {
        let count = first_record_delimiter_count(text, candidate);
        if count > best_count {
            best_count = count;
            best = candidate;
        }
    }
    best
}

/// Guesses a shared delimiter from the first non-empty lines of both inputs.
///
/// Summing the two samples keeps auto-detection symmetric and lets a short or
/// header-only side borrow evidence from its partner.
pub fn guess_pair_delimiter(left: &str, right: &str) -> u8 {
    let mut best = b',';
    let mut best_count = 0_usize;
    for candidate in [b',', b'\t', b';', b'|'] {
        let count = first_record_delimiter_count(left, candidate)
            + first_record_delimiter_count(right, candidate);
        if count > best_count {
            best_count = count;
            best = candidate;
        }
    }
    best
}

fn read_records(text: &str, delimiter: u8) -> Result<Vec<Vec<String>>> {
    let mut builder = ReaderBuilder::new();
    builder
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::None);
    let mut reader = builder.from_reader(strip_bom(text).as_bytes());
    let mut records = Vec::new();
    for record in reader.records() {
        let record = record?;
        records.push(record.iter().map(|field| field.to_owned()).collect());
    }
    Ok(records)
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn normalize_cell(cell: &str, options: &TableCompareOptions) -> String {
    let mut value = if options.ignore_whitespace {
        cell.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        cell.to_owned()
    };
    if options.ignore_case {
        value = value.to_lowercase();
    }
    value
}

fn normalize_row(row: &[String], options: &TableCompareOptions, width: usize) -> Vec<String> {
    (0..width)
        .map(|column| {
            let cell = row.get(column).map(String::as_str).unwrap_or("");
            normalize_cell(cell, options)
        })
        .collect()
}

fn cell_values_equal(
    left: &str,
    right: &str,
    absolute_tolerance: f64,
    relative_tolerance: f64,
    parse_dates: bool,
) -> bool {
    if left == right {
        return true;
    }
    if parse_dates
        && let (Some(left_date), Some(right_date)) =
            (parse_iso_datetime(left), parse_iso_datetime(right))
    {
        let difference = (left_date - right_date).abs();
        if difference == 0 {
            return true;
        }
        if absolute_tolerance <= 0.0 && relative_tolerance <= 0.0 {
            return false;
        }
        let difference_seconds = difference as f64 / 1_000_000_000.0;
        return difference_seconds <= absolute_tolerance
            || (relative_tolerance > 0.0
                && difference_seconds
                    <= relative_tolerance * left_date.abs().max(right_date.abs()) as f64
                        / 1_000_000_000.0);
    }
    if absolute_tolerance <= 0.0 && relative_tolerance <= 0.0 {
        return false;
    }
    match (parse_tolerance_number(left), parse_tolerance_number(right)) {
        (Some(left), Some(right)) => {
            let difference = (left - right).abs();
            difference <= absolute_tolerance
                || (relative_tolerance > 0.0
                    && difference <= relative_tolerance * left.abs().max(right.abs()))
        }
        _ => false,
    }
}

fn parse_iso_datetime(text: &str) -> Option<i128> {
    fn digits(bytes: &[u8], position: usize, length: usize) -> Option<u32> {
        let part = bytes.get(position..position + length)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(
            part.iter()
                .fold(0u32, |value, digit| value * 10 + u32::from(digit - b'0')),
        )
    }

    let bytes = text.trim().as_bytes();
    let year = digits(bytes, 0, 4)?;
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || year == 0 {
        return None;
    }
    let month = digits(bytes, 5, 2)?;
    let day = digits(bytes, 8, 2)?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ][usize::try_from(month - 1).ok()?];
    if day == 0 || day > days_in_month {
        return None;
    }

    let mut position = 10;
    let mut hour = 0u32;
    let mut minute = 0u32;
    let mut second = 0u32;
    let mut nanoseconds = 0i128;
    let mut offset_seconds = 0i64;
    if position < bytes.len() {
        if !matches!(bytes[position], b'T' | b't' | b' ') {
            return None;
        }
        position += 1;
        hour = digits(bytes, position, 2)?;
        position += 2;
        if bytes.get(position) != Some(&b':') {
            return None;
        }
        position += 1;
        minute = digits(bytes, position, 2)?;
        position += 2;
        if bytes.get(position) == Some(&b':') {
            position += 1;
            second = digits(bytes, position, 2)?;
            position += 2;
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        if bytes.get(position) == Some(&b'.') {
            position += 1;
            let start = position;
            while position < bytes.len() && bytes[position].is_ascii_digit() {
                position += 1;
            }
            let fraction = bytes.get(start..position)?;
            if fraction.is_empty() || fraction.len() > 9 {
                return None;
            }
            let mut value = 0i128;
            for digit in fraction {
                value = value * 10 + i128::from(digit - b'0');
            }
            for _ in fraction.len()..9 {
                value *= 10;
            }
            nanoseconds = value;
        }
        if position < bytes.len() {
            match bytes[position] {
                b'Z' | b'z' => position += 1,
                sign @ (b'+' | b'-') => {
                    position += 1;
                    let offset_hour = digits(bytes, position, 2)?;
                    position += 2;
                    if bytes.get(position) == Some(&b':') {
                        position += 1;
                    }
                    let offset_minute = digits(bytes, position, 2)?;
                    position += 2;
                    if offset_hour > 23 || offset_minute > 59 {
                        return None;
                    }
                    let seconds = i64::from(offset_hour) * 3600 + i64::from(offset_minute) * 60;
                    offset_seconds = if sign == b'+' { seconds } else { -seconds };
                }
                _ => return None,
            }
        }
        if position != bytes.len() {
            return None;
        }
    }

    // Days since 1970-01-01, valid for the full four-digit proleptic Gregorian year range.
    let adjusted_year = i64::from(year) - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = i64::from(month) + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds =
        days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second)
            - offset_seconds;
    Some(i128::from(seconds) * 1_000_000_000 + nanoseconds)
}

fn parse_tolerance_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if let Ok(value) = trimmed.parse::<f64>() {
        return if value.is_finite() { Some(value) } else { None };
    }

    let (number, percent) = match trimmed.strip_suffix('%') {
        Some(number) => (number.trim_end(), true),
        None => (trimmed, false),
    };
    if let Ok(value) = number.parse::<f64>() {
        if value.is_finite() {
            return Some(if percent { value / 100.0 } else { value });
        }
        return None;
    }

    let (integer, fraction) = match number.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (number, None),
    };
    let unsigned = integer
        .strip_prefix('+')
        .or_else(|| integer.strip_prefix('-'))
        .unwrap_or(integer);
    let groups = unsigned.split(',').collect::<Vec<_>>();
    if groups.len() < 2
        || groups[0].is_empty()
        || groups[0].len() > 3
        || !groups[0].bytes().all(|byte| byte.is_ascii_digit())
        || groups
            .iter()
            .skip(1)
            .any(|group| group.len() != 3 || !group.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    if let Some(fraction) = fraction
        && (fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }

    let normalized = number.replace(',', "");
    let value = normalized.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(if percent { value / 100.0 } else { value })
}

fn column_tolerance(options: &TableCompareOptions, column: usize) -> f64 {
    if let Some((_, tolerance)) = options
        .numeric_tolerance_overrides
        .iter()
        .find(|(candidate, _)| *candidate == column)
    {
        return *tolerance;
    }
    if options.numeric_tolerance_columns.is_empty()
        || options.numeric_tolerance_columns.contains(&column)
    {
        options.numeric_tolerance
    } else {
        0.0
    }
}

fn column_relative_tolerance(options: &TableCompareOptions, column: usize) -> f64 {
    if let Some((_, tolerance)) = options
        .relative_numeric_tolerance_overrides
        .iter()
        .find(|(candidate, _)| *candidate == column)
    {
        return *tolerance;
    }
    if options.numeric_tolerance_columns.is_empty()
        || options.numeric_tolerance_columns.contains(&column)
    {
        options.relative_numeric_tolerance
    } else {
        0.0
    }
}

fn join_key(cells: &[String], columns: Option<&[usize]>) -> String {
    match columns {
        Some(columns) if !columns.is_empty() => columns
            .iter()
            .map(|&column| cells.get(column).map(String::as_str).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\u{1f}"),
        _ => cells.join("\u{1f}"),
    }
}

fn is_empty_row(row: &[String]) -> bool {
    row.iter().all(|cell| cell.trim().is_empty())
}

fn padded_header(records: &[Vec<String>], has_header: bool, width: usize) -> Vec<String> {
    if !has_header {
        return Vec::new();
    }
    let Some(first) = records.first() else {
        return vec![String::new(); width];
    };
    (0..width)
        .map(|column| first.get(column).cloned().unwrap_or_default())
        .collect()
}

fn table_hunks(rows: &[TableRow]) -> Vec<ChangeHunk> {
    let mut hunks: Vec<ChangeHunk> = Vec::new();
    let mut index = 0_usize;
    while index < rows.len() {
        if rows[index].kind == RowKind::Equal {
            index += 1;
            continue;
        }
        let start = index;
        let mut changed = 0_usize;
        let mut left_only = 0_usize;
        let mut right_only = 0_usize;
        while index < rows.len() && rows[index].kind != RowKind::Equal {
            match rows[index].kind {
                RowKind::Changed => changed += 1,
                RowKind::LeftOnly => left_only += 1,
                RowKind::RightOnly => right_only += 1,
                RowKind::Equal => {}
            }
            index += 1;
        }
        hunks.push(ChangeHunk {
            start,
            end: index,
            changed,
            left_only,
            right_only,
        });
    }
    hunks
}

fn make_changed_columns(
    left: &[String],
    right: &[String],
    width: usize,
    options: &TableCompareOptions,
    compare_columns: &[usize],
) -> Vec<usize> {
    let left = normalize_row(left, options, width);
    let right = normalize_row(right, options, width);
    compare_columns
        .iter()
        .copied()
        .filter(|&column| {
            !cell_values_equal(
                left.get(column).map(String::as_str).unwrap_or(""),
                right.get(column).map(String::as_str).unwrap_or(""),
                column_tolerance(options, column),
                column_relative_tolerance(options, column),
                options.parse_dates,
            )
        })
        .collect()
}

fn compare_columns(width: usize, options: &TableCompareOptions) -> Result<Vec<usize>> {
    let mut columns = Vec::new();
    if options.compare_columns.is_empty() {
        columns.extend(0..width);
    } else {
        for &column in &options.compare_columns {
            if column >= width {
                return Err(Error::message(format!(
                    "compare column index {column} is out of range for a table with {width} column(s)"
                )));
            }
            if !columns.contains(&column) {
                columns.push(column);
            }
        }
    }
    let mut ignored = Vec::new();
    for &column in &options.ignore_columns {
        if column >= width {
            return Err(Error::message(format!(
                "ignore column index {column} is out of range for a table with {width} column(s)"
            )));
        }
        if !columns.contains(&column) {
            return Err(Error::message(format!(
                "ignore column {column} is not in the compared columns"
            )));
        }
        if !ignored.contains(&column) {
            ignored.push(column);
        }
    }
    if !ignored.is_empty() {
        columns.retain(|column| !ignored.contains(column));
    }
    if columns.is_empty() && !ignored.is_empty() {
        return Err(Error::message(format!(
            "ignoring columns cannot remove every compared column from a table with {width} column(s)"
        )));
    }
    Ok(columns)
}

fn numeric_tolerance_columns(
    width: usize,
    options: &TableCompareOptions,
    compared: &[usize],
) -> Result<Vec<usize>> {
    let mut columns = Vec::new();
    for &column in &options.numeric_tolerance_columns {
        if column >= width {
            return Err(Error::message(format!(
                "numeric tolerance column index {column} is out of range for a table with {width} column(s)"
            )));
        }
        if !compared.contains(&column) {
            return Err(Error::message(format!(
                "numeric tolerance column {column} is not in the compared columns"
            )));
        }
        if !columns.contains(&column) {
            columns.push(column);
        }
    }
    Ok(columns)
}

fn numeric_tolerance_overrides(
    width: usize,
    options: &TableCompareOptions,
    compared: &[usize],
) -> Result<Vec<(usize, f64)>> {
    let mut overrides: Vec<(usize, f64)> = Vec::new();
    for &(column, tolerance) in &options.numeric_tolerance_overrides {
        if column >= width {
            return Err(Error::message(format!(
                "numeric tolerance override column index {column} is out of range for a table with {width} column(s)"
            )));
        }
        if !compared.contains(&column) {
            return Err(Error::message(format!(
                "numeric tolerance override column {column} is not in the compared columns"
            )));
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Error::message(format!(
                "numeric tolerance override for column {column} must be a finite non-negative number"
            )));
        }
        if let Some(existing) = overrides
            .iter_mut()
            .find(|(candidate, _)| *candidate == column)
        {
            existing.1 = tolerance;
        } else {
            overrides.push((column, tolerance));
        }
    }
    overrides.sort_by_key(|(column, _)| *column);
    Ok(overrides)
}

fn relative_numeric_tolerance_overrides(
    width: usize,
    options: &TableCompareOptions,
    compared: &[usize],
) -> Result<Vec<(usize, f64)>> {
    let mut overrides: Vec<(usize, f64)> = Vec::new();
    for &(column, tolerance) in &options.relative_numeric_tolerance_overrides {
        if column >= width {
            return Err(Error::message(format!(
                "relative numeric tolerance override column index {column} is out of range for a table with {width} column(s)"
            )));
        }
        if !compared.contains(&column) {
            return Err(Error::message(format!(
                "relative numeric tolerance override column {column} is not in the compared columns"
            )));
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Error::message(format!(
                "relative numeric tolerance override for column {column} must be a finite non-negative number"
            )));
        }
        if let Some(existing) = overrides
            .iter_mut()
            .find(|(candidate, _)| *candidate == column)
        {
            existing.1 = tolerance;
        } else {
            overrides.push((column, tolerance));
        }
    }
    overrides.sort_by_key(|(column, _)| *column);
    Ok(overrides)
}

fn equal_in_columns(
    left: &[String],
    right: &[String],
    columns: &[usize],
    options: &TableCompareOptions,
) -> bool {
    columns.iter().all(|&column| {
        cell_values_equal(
            left.get(column).map(String::as_str).unwrap_or(""),
            right.get(column).map(String::as_str).unwrap_or(""),
            column_tolerance(options, column),
            column_relative_tolerance(options, column),
            options.parse_dates,
        )
    })
}

/// Compares two delimited-text documents.
pub fn compare_delimited(
    left_text: &str,
    right_text: &str,
    options: &TableCompareOptions,
) -> Result<TableComparison> {
    if !options.numeric_tolerance.is_finite() || options.numeric_tolerance < 0.0 {
        return Err(Error::message(
            "numeric tolerance must be a finite non-negative number",
        ));
    }
    if !options.relative_numeric_tolerance.is_finite() || options.relative_numeric_tolerance < 0.0 {
        return Err(Error::message(
            "relative numeric tolerance must be a finite non-negative number",
        ));
    }
    let delimiter = if options.delimiter == 0 {
        guess_pair_delimiter(left_text, right_text)
    } else {
        options.delimiter
    };
    let left_records = read_records(left_text, delimiter)?;
    let mut right_records = read_records(right_text, delimiter)?;
    let column_aliases = parse_column_aliases(&options.column_aliases)?;
    let mut aliased_columns = Vec::new();
    if options.align_columns_by_name || !column_aliases.is_empty() {
        if !options.has_header {
            return Err(Error::message(
                "align columns by name requires a header row",
            ));
        }
        aliased_columns =
            align_right_records_by_header(&left_records, &mut right_records, &column_aliases)?;
    }
    let left_header = padded_header(
        &left_records,
        options.has_header,
        left_records.first().map_or(0, Vec::len),
    );
    let right_header = padded_header(
        &right_records,
        options.has_header,
        right_records.first().map_or(0, Vec::len),
    );

    let width = left_records
        .iter()
        .chain(right_records.iter())
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let compare_columns = compare_columns(width, options)?;
    let tolerance_columns = numeric_tolerance_columns(width, options, &compare_columns)?;
    let tolerance_overrides = numeric_tolerance_overrides(width, options, &compare_columns)?;
    let relative_tolerance_overrides =
        relative_numeric_tolerance_overrides(width, options, &compare_columns)?;
    let mut options = options.clone();
    if options.delimiter == 0 {
        options.delimiter = delimiter;
    }
    options.numeric_tolerance_columns = tolerance_columns;
    options.numeric_tolerance_overrides = tolerance_overrides;
    options.relative_numeric_tolerance_overrides = relative_tolerance_overrides;
    let options = &options;
    let columns: Vec<String> = (0..width)
        .map(|column| {
            let left = left_header.get(column).map(String::as_str).unwrap_or("");
            let right = right_header.get(column).map(String::as_str).unwrap_or("");
            if options.has_header {
                if !left.is_empty() {
                    left.to_owned()
                } else if !right.is_empty() {
                    right.to_owned()
                } else {
                    format!("Column {}", column + 1)
                }
            } else {
                format!("Column {}", column + 1)
            }
        })
        .collect();

    let mut changed_headers = Vec::new();
    if options.has_header {
        for &column in &compare_columns {
            // An explicit alias is the user's declaration that these two
            // differently named columns correspond.
            if aliased_columns.contains(&column) {
                continue;
            }
            let left = normalize_cell(
                left_header.get(column).map(String::as_str).unwrap_or(""),
                options,
            );
            let right = normalize_cell(
                right_header.get(column).map(String::as_str).unwrap_or(""),
                options,
            );
            if left != right {
                changed_headers.push(column);
            }
        }
    }

    let left_body_start = usize::from(options.has_header);
    let left_indices: Vec<usize> = (left_body_start..left_records.len())
        .filter(|&index| !(options.ignore_empty_rows && is_empty_row(&left_records[index])))
        .collect();
    let right_body_start = usize::from(options.has_header);
    let right_indices: Vec<usize> = (right_body_start..right_records.len())
        .filter(|&index| !(options.ignore_empty_rows && is_empty_row(&right_records[index])))
        .collect();

    let left_normalized: Vec<Vec<String>> = left_indices
        .iter()
        .map(|&index| normalize_row(&left_records[index], options, width))
        .collect();
    let right_normalized: Vec<Vec<String>> = right_indices
        .iter()
        .map(|&index| normalize_row(&right_records[index], options, width))
        .collect();

    let left_keys: Vec<String> = left_normalized
        .iter()
        .map(|row| join_key(row, Some(&compare_columns)))
        .collect();
    let right_keys: Vec<String> = right_normalized
        .iter()
        .map(|row| join_key(row, Some(&compare_columns)))
        .collect();

    let mut rows: Vec<TableRow> = Vec::new();

    if options.key_columns.is_empty() {
        let left_refs: Vec<&str> = left_keys.iter().map(String::as_str).collect();
        let right_refs: Vec<&str> = right_keys.iter().map(String::as_str).collect();
        let diff = TextDiff::from_slices(&left_refs, &right_refs);
        for op in diff.ops() {
            match *op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    for offset in 0..len {
                        let li = old_index + offset;
                        let ri = new_index + offset;
                        rows.push(TableRow {
                            left_no: Some(left_indices[li] + 1),
                            right_no: Some(right_indices[ri] + 1),
                            left: left_records[left_indices[li]].clone(),
                            right: right_records[right_indices[ri]].clone(),
                            kind: RowKind::Equal,
                            changed_columns: Vec::new(),
                        });
                    }
                }
                DiffOp::Delete {
                    old_index, old_len, ..
                } => {
                    for offset in 0..old_len {
                        let li = old_index + offset;
                        rows.push(TableRow {
                            left_no: Some(left_indices[li] + 1),
                            right_no: None,
                            left: left_records[left_indices[li]].clone(),
                            right: Vec::new(),
                            kind: RowKind::LeftOnly,
                            changed_columns: Vec::new(),
                        });
                    }
                }
                DiffOp::Insert {
                    new_index, new_len, ..
                } => {
                    for offset in 0..new_len {
                        let ri = new_index + offset;
                        rows.push(TableRow {
                            left_no: None,
                            right_no: Some(right_indices[ri] + 1),
                            left: Vec::new(),
                            right: right_records[right_indices[ri]].clone(),
                            kind: RowKind::RightOnly,
                            changed_columns: Vec::new(),
                        });
                    }
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    let paired = old_len.min(new_len);
                    for offset in 0..paired {
                        let li = old_index + offset;
                        let ri = new_index + offset;
                        let changed_columns = make_changed_columns(
                            &left_records[left_indices[li]],
                            &right_records[right_indices[ri]],
                            width,
                            options,
                            &compare_columns,
                        );
                        // Row alignment uses exact keys so rows whose numeric
                        // values are within tolerance can land in a Replace
                        // operation. Reclassify those pairs as equal.
                        let kind = if changed_columns.is_empty() {
                            RowKind::Equal
                        } else {
                            RowKind::Changed
                        };
                        rows.push(TableRow {
                            left_no: Some(left_indices[li] + 1),
                            right_no: Some(right_indices[ri] + 1),
                            left: left_records[left_indices[li]].clone(),
                            right: right_records[right_indices[ri]].clone(),
                            kind,
                            changed_columns,
                        });
                    }
                    for offset in paired..old_len {
                        let li = old_index + offset;
                        rows.push(TableRow {
                            left_no: Some(left_indices[li] + 1),
                            right_no: None,
                            left: left_records[left_indices[li]].clone(),
                            right: Vec::new(),
                            kind: RowKind::LeftOnly,
                            changed_columns: Vec::new(),
                        });
                    }
                    for offset in paired..new_len {
                        let ri = new_index + offset;
                        rows.push(TableRow {
                            left_no: None,
                            right_no: Some(right_indices[ri] + 1),
                            left: Vec::new(),
                            right: right_records[right_indices[ri]].clone(),
                            kind: RowKind::RightOnly,
                            changed_columns: Vec::new(),
                        });
                    }
                }
            }
        }
    } else {
        let mut right_by_key: HashMap<String, VecDeque<usize>> = HashMap::new();
        for (index, row) in right_normalized.iter().enumerate() {
            let key = join_key(row, Some(&options.key_columns));
            right_by_key.entry(key).or_default().push_back(index);
        }
        let mut matched_right = vec![false; right_normalized.len()];
        for (left_pos, left_row) in left_normalized.iter().enumerate() {
            let key = join_key(left_row, Some(&options.key_columns));
            if let Some(queue) = right_by_key.get_mut(&key)
                && let Some(right_pos) = queue.pop_front()
            {
                matched_right[right_pos] = true;
                let li = left_indices[left_pos];
                let ri = right_indices[right_pos];
                let equal = equal_in_columns(
                    left_row,
                    &right_normalized[right_pos],
                    &compare_columns,
                    options,
                );
                let changed_columns = if equal {
                    Vec::new()
                } else {
                    make_changed_columns(
                        &left_records[li],
                        &right_records[ri],
                        width,
                        options,
                        &compare_columns,
                    )
                };
                rows.push(TableRow {
                    left_no: Some(li + 1),
                    right_no: Some(ri + 1),
                    left: left_records[li].clone(),
                    right: right_records[ri].clone(),
                    kind: if equal {
                        RowKind::Equal
                    } else {
                        RowKind::Changed
                    },
                    changed_columns,
                });
            } else {
                let li = left_indices[left_pos];
                rows.push(TableRow {
                    left_no: Some(li + 1),
                    right_no: None,
                    left: left_records[li].clone(),
                    right: Vec::new(),
                    kind: RowKind::LeftOnly,
                    changed_columns: Vec::new(),
                });
            }
        }
        for (right_pos, _right_row) in right_normalized.iter().enumerate() {
            if matched_right[right_pos] {
                continue;
            }
            let ri = right_indices[right_pos];
            rows.push(TableRow {
                left_no: None,
                right_no: Some(ri + 1),
                left: Vec::new(),
                right: right_records[ri].clone(),
                kind: RowKind::RightOnly,
                changed_columns: Vec::new(),
            });
        }
    }

    let mut stats = DiffStats {
        left_lines: left_indices.len(),
        right_lines: right_indices.len(),
        ..DiffStats::default()
    };
    for row in &rows {
        match row.kind {
            RowKind::Equal => stats.equal += 1,
            RowKind::Changed => stats.changed += 1,
            RowKind::LeftOnly => stats.deleted += 1,
            RowKind::RightOnly => stats.inserted += 1,
        }
    }
    let hunks = table_hunks(&rows);
    Ok(TableComparison {
        columns,
        changed_headers,
        rows,
        stats,
        hunks,
        options: options.clone(),
        left_record_count: left_records.len(),
        right_record_count: right_records.len(),
    })
}

/// Parse comma-separated `LEFT=RIGHT` column aliases into normalized name keys.
fn parse_column_aliases(spec: &str) -> Result<Vec<(String, String)>> {
    let mut aliases: Vec<(String, String)> = Vec::new();
    for raw in spec
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let Some((left, right)) = raw.split_once('=') else {
            return Err(Error::message(format!(
                "column alias \"{raw}\" must have the form LEFT=RIGHT"
            )));
        };
        let left_key = column_name_key(left);
        let right_key = column_name_key(right);
        if left_key.is_empty() || right_key.is_empty() {
            return Err(Error::message(format!(
                "column alias \"{raw}\" must name both a left and a right header"
            )));
        }
        if aliases.iter().any(|(existing_left, existing_right)| {
            existing_left == &left_key || existing_right == &right_key
        }) {
            return Err(Error::message(format!(
                "column alias \"{raw}\" reuses a left or right header already named in column aliases"
            )));
        }
        aliases.push((left_key, right_key));
    }
    Ok(aliases)
}

/// Reorder the right-hand columns into the left header order. Explicit aliases
/// take precedence over identical-name matching. Both kinds of name matching
/// ignore surrounding whitespace and letter case. Repeated unaliased names are
/// paired in occurrence order; unmatched right columns are appended in source
/// order. Returns the left column indexes that were accepted through an alias.
fn align_right_records_by_header(
    left_records: &[Vec<String>],
    right_records: &mut [Vec<String>],
    aliases: &[(String, String)],
) -> Result<Vec<usize>> {
    let left_header = left_records.first().map(Vec::as_slice).unwrap_or(&[]);
    let right_header = right_records.first().cloned().unwrap_or_default();
    let right_width = right_records.iter().map(Vec::len).max().unwrap_or(0);
    for (left_key, right_key) in aliases {
        let left_count = left_header
            .iter()
            .filter(|name| column_name_key(name) == *left_key)
            .count();
        let right_count = right_header
            .iter()
            .filter(|name| column_name_key(name) == *right_key)
            .count();
        if left_count != 1 || right_count != 1 {
            let side = if left_count == 0 {
                format!("left header \"{left_key}\" was not found")
            } else if right_count == 0 {
                format!("right header \"{right_key}\" was not found")
            } else if left_count > 1 {
                format!("left header \"{left_key}\" is ambiguous")
            } else {
                format!("right header \"{right_key}\" is ambiguous")
            };
            return Err(Error::message(format!(
                "column alias \"{left_key}={right_key}\": {side}"
            )));
        }
    }
    let mut used = vec![false; right_width];
    let mut order: Vec<Option<usize>> = Vec::with_capacity(right_width);
    let mut aliased_columns = Vec::new();
    for (left_column, name) in left_header.iter().enumerate() {
        let key = column_name_key(name);
        if key.is_empty() {
            order.push(None);
            continue;
        }
        let alias = aliases.iter().find(|(left_key, _)| left_key == &key);
        let target_key = alias.map_or(key.as_str(), |(_, right_key)| right_key.as_str());
        let found = (0..right_width).find(|&column| {
            !used[column]
                && column_name_key(right_header.get(column).map_or("", String::as_str))
                    == target_key
        });
        match found {
            Some(column) => {
                used[column] = true;
                order.push(Some(column));
                if alias.is_some() {
                    aliased_columns.push(left_column);
                }
            }
            None => order.push(None),
        }
    }
    for (column, already_used) in used.iter().enumerate() {
        if !already_used {
            order.push(Some(column));
        }
    }
    for record in right_records.iter_mut() {
        let original = record.clone();
        let mut aligned = vec![String::new(); order.len()];
        for (target, source) in order.iter().enumerate() {
            if let Some(value) = source.and_then(|column| original.get(column)) {
                aligned[target] = value.clone();
            }
        }
        *record = aligned;
    }
    Ok(aliased_columns)
}

fn column_name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Reads two table files and compares them.
///
/// `.xlsx` pairs use the worksheet named (or positioned) by `xlsx_sheet`,
/// defaulting to the first worksheet of each workbook. `.json` pairs are
/// arrays of objects; `.jsonl` / `.ndjson` pairs hold one object per line.
/// Other files are read as UTF-8 text (lossy when needed) and parsed with the
/// configured delimiter. Supplying a workbook and a non-workbook, or JSON and
/// a non-JSON file, is an error.
pub fn compare_table_files(
    left: &Path,
    right: &Path,
    options: &TableCompareOptions,
) -> Result<TableComparison> {
    if crate::xlsx::is_xlsx_path(left) || crate::xlsx::is_xlsx_path(right) {
        if !crate::xlsx::is_xlsx_path(left) || !crate::xlsx::is_xlsx_path(right) {
            return Err(Error::Message(
                "XLSX comparison requires both inputs to be .xlsx files".to_owned(),
            ));
        }
        return crate::xlsx::compare_xlsx_files(left, right, options);
    }
    let left_json = crate::json_table::is_json_table_path(left);
    let right_json = crate::json_table::is_json_table_path(right);
    if left_json || right_json {
        if !left_json || !right_json {
            return Err(Error::Message(
                "JSON comparison requires both inputs to be .json, .jsonl or .ndjson files"
                    .to_owned(),
            ));
        }
        return crate::json_table::compare_json_files(left, right, options);
    }
    let left_bytes = std::fs::read(left).with_path(left)?;
    let right_bytes = std::fs::read(right).with_path(right)?;
    let left_text = crate::text::decode_text(&left_bytes);
    let right_text = crate::text::decode_text(&right_bytes);
    compare_delimited(&left_text, &right_text, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> TableCompareOptions {
        TableCompareOptions::default()
    }

    #[test]
    fn detects_changed_cell_and_alignment() {
        let left = "id,name,role\n1,Ada,admin\n2,Grace,user\n3,Linus,user\n";
        let right = "id,name,role\n1,Ada,admin\n2,Grace,maintainer\n3,Linus,user\n";
        let result = compare_delimited(left, right, &options()).unwrap();
        assert!(!result.is_identical());
        assert_eq!(result.rows.len(), 3);
        let changed = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .unwrap();
        assert_eq!(changed.left_no, Some(3));
        assert_eq!(changed.right_no, Some(3));
        assert_eq!(changed.changed_columns, vec![2]);
        assert!(!changed.cell_changed(1));
        assert_eq!(result.stats.changed, 1);
        assert_eq!(result.hunks.len(), 1);
    }

    #[test]
    fn detects_insertions_and_deletions() {
        let left = "id,value\n1,a\n2,b\n3,c\n";
        let right = "id,value\n1,a\n3,c\n4,d\n";
        let result = compare_delimited(left, right, &options()).unwrap();
        assert!(
            result
                .rows
                .iter()
                .any(|row| row.kind == RowKind::LeftOnly && row.left_cell(0) == "2")
        );
        assert!(
            result
                .rows
                .iter()
                .any(|row| row.kind == RowKind::RightOnly && row.right_cell(0) == "4")
        );
    }

    #[test]
    fn key_mode_matches_reordered_rows() {
        let left = "id,name\n1,Ada\n2,Grace\n3,Linus\n";
        let right = "id,name\n3,Linus\n1,Ada\n2,Grace\n";
        let positional = compare_delimited(left, right, &options()).unwrap();
        assert!(!positional.is_identical());
        let keyed = TableCompareOptions::default().with_key_columns([0]);
        let result = compare_delimited(left, right, &keyed).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert_eq!(result.stats.equal, 3);
        assert_eq!(result.rows.len(), 3);
    }

    #[test]
    fn key_mode_finds_value_change_and_unmatched_rows() {
        let left = "id,name\n1,Ada\n2,Grace\n4,Ken\n4,Dennis\n";
        let right = "id,name\n1,Ada\n2,Grace Lovelace\n3,Linus\n4,Ken\n";
        let keyed = TableCompareOptions::default().with_key_columns([0]);
        let result = compare_delimited(left, right, &keyed).unwrap();
        let changed = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .unwrap();
        assert_eq!(changed.changed_columns, vec![1]);
        assert_eq!(result.stats.deleted, 1);
        assert_eq!(result.stats.inserted, 1);
    }

    #[test]
    fn identifies_header_difference() {
        let left = "id,name\n1,Ada\n";
        let right = "id,full_name\n1,Ada\n";
        let result = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(result.changed_headers, vec![1]);
        assert!(!result.is_identical());
    }

    #[test]
    fn no_header_mode_generates_columns() {
        let left = "a,b\n1,2\n";
        let right = "a,b\n1,3\n";
        let opts = TableCompareOptions::default().with_header(false);
        let result = compare_delimited(left, right, &opts).unwrap();
        assert_eq!(result.columns, vec!["Column 1", "Column 2"]);
        assert_eq!(result.rows.len(), 2);
    }

    #[test]
    fn honours_case_and_whitespace_flags() {
        let left = "a,b\nHello   World,1\n";
        let right = "a,b\nhello world,1\n";
        let strict = compare_delimited(left, right, &options()).unwrap();
        assert!(!strict.is_identical());
        let loose = TableCompareOptions {
            ignore_case: true,
            ignore_whitespace: true,
            ..TableCompareOptions::default()
        };
        let result = compare_delimited(left, right, &loose).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
    }

    #[test]
    fn guess_delimiter_prefers_tsv() {
        assert_eq!(guess_delimiter("a\tb\tc\n1\t2\t3\n"), b'\t');
        assert_eq!(guess_delimiter("a;b;c\n1;2;3\n"), b';');
        assert_eq!(guess_delimiter("plain"), b',');
    }

    #[test]
    fn guess_delimiter_ignores_separators_inside_quoted_fields() {
        let tsv = "\u{feff}\"name, preferred\"\t\"notes, with commas\"\n\
                   \"Ada, A.\"\t\"one, two, three\"\n";
        assert_eq!(guess_delimiter(tsv), b'\t');

        let semicolon = "\"id;legacy\";\"title;book\"\n1;A\n";
        assert_eq!(guess_delimiter(semicolon), b';');
        assert_eq!(
            guess_pair_delimiter("\"a,b,c,d\"|value\n", "\"a,b\"|other\n"),
            b'|'
        );
    }

    #[test]
    fn guess_delimiter_handles_escaped_quotes_and_multiline_quoted_headers() {
        let multiline_header = "\"first \"\"quoted\"\"\nheader\"\tsecond\tthird\n1\t2\t3\n";
        assert_eq!(guess_delimiter(multiline_header), b'\t');
        assert_eq!(
            guess_pair_delimiter(multiline_header, "a\tb\tc\n1\t2\t3\n"),
            b'\t'
        );
    }

    #[test]
    fn auto_detection_keeps_quoted_columns_whole() {
        let left = "\"id, legacy\"\tname\t\"score;raw\"\n1\tAda\t90\n2\tGrace\t85\n";
        let right = "\"id, legacy\"\tname\t\"score;raw\"\n1\tAda\t90\n2\tGrace\t88\n";
        let result = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(result.options.delimiter, b'\t');
        assert_eq!(result.columns, vec!["id, legacy", "name", "score;raw"]);
        assert_eq!(result.stats.changed, 1);
        assert_eq!(result.rows[1].changed_columns, vec![2]);
    }

    #[test]
    fn default_options_auto_detect_semicolon_and_tab_delimited_tables() {
        let semicolon_left = "id;name;score\n1;Ada;90\n2;Grace;85\n";
        let semicolon_right = "id;name;score\n1;Ada;90\n2;Grace;88\n";
        let result = compare_delimited(semicolon_left, semicolon_right, &options()).unwrap();
        assert_eq!(result.options.delimiter, b';');
        assert_eq!(result.columns, vec!["id", "name", "score"]);
        assert_eq!(result.stats.changed, 1);
        assert_eq!(result.rows[1].changed_columns, vec![2]);

        let tab_left = "id\tname\n1\tAda\n";
        let tab_right = "id\tname\n1\tAda\n";
        let result = compare_delimited(tab_left, tab_right, &options()).unwrap();
        assert_eq!(result.options.delimiter, b'\t');
        assert_eq!(result.columns, vec!["id", "name"]);
        assert!(result.is_identical());
    }

    #[test]
    fn explicit_delimiter_overrides_auto_detection() {
        let left = "id;name\n1;Ada\n";
        let right = "id;name\n1;Ada\n";
        let explicit = TableCompareOptions::default().with_delimiter(b';');
        let result = compare_delimited(left, right, &explicit).unwrap();
        assert_eq!(result.options.delimiter, b';');
        assert_eq!(result.columns, vec!["id", "name"]);
        assert!(result.is_identical());

        let forced_comma = TableCompareOptions::default().with_delimiter(b',');
        let result = compare_delimited(left, "id;name\n1;Bob\n", &forced_comma).unwrap();
        assert_eq!(result.columns, vec!["id;name"]);
        assert_eq!(result.stats.changed, 1);

        assert_eq!(
            guess_pair_delimiter("id|name\n1|Ada\n", "id|name\n1|Ada\n"),
            b'|'
        );
    }

    #[test]
    fn quoted_fields_with_commas_survive() {
        let left = "name,note\n\"Doe, John\",x\n";
        let right = "name,note\n\"Doe, John\",y\n";
        let result = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].left_cell(0), "Doe, John");
        assert_eq!(result.rows[0].changed_columns, vec![1]);
    }

    #[test]
    fn compare_columns_ignore_unselected_cell_differences() {
        let left = "id,name,score\n1,Alice,90\n2,Bob,85\n";
        let right = "id,name,score\n1,Alice,92\n2,Bob,85\n";
        let all = compare_delimited(left, right, &options()).unwrap();
        assert!(!all.is_identical());
        assert_eq!(all.stats.changed, 1);

        let selected = TableCompareOptions {
            compare_columns: vec![0, 1],
            ..TableCompareOptions::default()
        };
        let result = compare_delimited(left, right, &selected).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert_eq!(result.stats.equal, 2);
        assert_eq!(result.stats.changed, 0);
        assert_eq!(result.hunks.len(), 0);
    }

    #[test]
    fn compare_columns_ignore_unselected_header_labels() {
        let left = "id,internal\n1,x\n";
        let right = "id,external\n1,y\n";
        let all = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(all.changed_headers, vec![1]);

        let selected = TableCompareOptions {
            compare_columns: vec![0],
            ..TableCompareOptions::default()
        };
        let result = compare_delimited(left, right, &selected).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert!(result.changed_headers.is_empty());
    }

    #[test]
    fn compare_columns_apply_to_keyed_rows() {
        let left = "id,score\n1,90\n2,85\n";
        let right = "id,score\n2,85\n1,92\n";
        let keyed = TableCompareOptions::default().with_key_columns([0]);
        assert!(
            !compare_delimited(left, right, &keyed)
                .unwrap()
                .is_identical()
        );

        let selected = TableCompareOptions {
            key_columns: vec![0],
            compare_columns: vec![0],
            ..TableCompareOptions::default()
        };
        let result = compare_delimited(left, right, &selected).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert_eq!(result.stats.equal, 2);
    }

    #[test]
    fn ignore_columns_exclude_selected_data_and_header_differences() {
        let left = "id,name,score\n1,Alice,90\n2,Bob,85\n";
        let right = "id,label,score\n1,Alice,92\n2,Bobby,85\n";
        let all = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(all.stats.changed, 2);
        assert_eq!(all.changed_headers, vec![1]);
        assert_eq!(all.rows[0].changed_columns, vec![2]);
        assert_eq!(all.rows[1].changed_columns, vec![1]);

        let score_ignored =
            compare_delimited(left, right, &options().with_ignore_columns([2])).unwrap();
        assert_eq!(score_ignored.stats.equal, 1);
        assert_eq!(score_ignored.stats.changed, 1);
        assert_eq!(score_ignored.rows[0].kind, RowKind::Equal);
        assert_eq!(score_ignored.rows[1].changed_columns, vec![1]);
        assert_eq!(score_ignored.changed_headers, vec![1]);

        let name_ignored =
            compare_delimited(left, right, &options().with_ignore_columns([1])).unwrap();
        assert_eq!(name_ignored.stats.equal, 1);
        assert_eq!(name_ignored.stats.changed, 1);
        assert_eq!(name_ignored.rows[0].changed_columns, vec![2]);
        assert_eq!(name_ignored.rows[1].kind, RowKind::Equal);
        assert!(name_ignored.changed_headers.is_empty());
    }

    #[test]
    fn ignore_columns_apply_after_compare_columns_and_header_alignment() {
        let left = "id,qty,note\n1,2,old\n2,3,keep\n";
        let right = "NOTE,qty,id\nchanged,2,1\nkeep,3,2\n";
        let aligned = options()
            .with_align_columns_by_name(true)
            .with_ignore_columns([2, 2]);
        assert!(
            compare_delimited(left, right, &aligned)
                .unwrap()
                .is_identical()
        );

        let selected = options()
            .with_compare_columns([0, 1, 2])
            .with_ignore_columns([2]);
        let left = "id,qty,note\n1,2,old\n";
        let right = "id,qty,note\n1,2,new\n";
        assert!(
            !compare_delimited(left, right, &options())
                .unwrap()
                .is_identical()
        );
        let result = compare_delimited(left, right, &selected).unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert!(result.changed_headers.is_empty());
    }

    #[test]
    fn ignore_columns_validate_range_selection_and_remaining_columns() {
        let left = "id,name,score\n1,Ada,90\n";
        let right = "id,name,score\n1,Ada,92\n";
        let out_of_range =
            compare_delimited(left, right, &options().with_ignore_columns([3])).unwrap_err();
        assert_eq!(
            out_of_range.to_string(),
            "ignore column index 3 is out of range for a table with 3 column(s)"
        );

        let outside_selection = compare_delimited(
            left,
            right,
            &options()
                .with_compare_columns([0, 1])
                .with_ignore_columns([2]),
        )
        .unwrap_err();
        assert_eq!(
            outside_selection.to_string(),
            "ignore column 2 is not in the compared columns"
        );

        for ignored in [
            options().with_ignore_columns([0, 1, 2]),
            options()
                .with_compare_columns([0, 1])
                .with_ignore_columns([0, 1]),
        ] {
            let all_ignored = compare_delimited(left, right, &ignored).unwrap_err();
            assert_eq!(
                all_ignored.to_string(),
                "ignoring columns cannot remove every compared column from a table with 3 column(s)"
            );
        }

        let tolerance_on_ignored = compare_delimited(
            left,
            right,
            &options()
                .with_ignore_columns([2])
                .with_numeric_tolerance(0.1)
                .with_numeric_tolerance_columns([2]),
        )
        .unwrap_err();
        assert_eq!(
            tolerance_on_ignored.to_string(),
            "numeric tolerance column 2 is not in the compared columns"
        );
    }

    #[test]
    fn out_of_range_compare_column_is_rejected() {
        let error = compare_delimited(
            "id,name\n1,Ada\n",
            "id,name\n1,Ada\n",
            &TableCompareOptions {
                compare_columns: vec![2],
                ..TableCompareOptions::default()
            },
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "compare column index 2 is out of range for a table with 2 column(s)"
        );
    }

    #[test]
    fn table_row_tsv_escapes_tabs_newlines_and_quotes() {
        let cells = vec![
            "plain".to_owned(),
            "with\ttab".to_owned(),
            "line\nbreak".to_owned(),
            "say \"hi\"".to_owned(),
            " padded ".to_owned(),
        ];
        assert_eq!(
            table_row_tsv(&cells),
            "plain\t\"with\ttab\"\t\"line\nbreak\"\t\"say \"\"hi\"\"\"\t padded "
        );
        assert_eq!(table_row_tsv(&[]), "");
    }

    #[test]
    fn numeric_tolerance_compares_close_numbers_as_equal() {
        let left = "id,score,note\n1,1.000,a\n2,10.0,b\n3,abc,x\n";
        let right = "id,score,note\n1,1.004,a\n2,10.2,b\n3,abc,y\n";

        let exact = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(exact.stats.changed, 3);
        assert_eq!(exact.rows[0].changed_columns, vec![1]);

        let tolerant =
            compare_delimited(left, right, &options().with_numeric_tolerance(0.01)).unwrap();
        assert_eq!(tolerant.stats.equal, 1);
        assert_eq!(tolerant.stats.changed, 2);
        assert_eq!(tolerant.rows[0].kind, RowKind::Equal);
        assert!(tolerant.rows[0].changed_columns.is_empty());
        assert_eq!(tolerant.rows[1].kind, RowKind::Changed);
        assert_eq!(tolerant.rows[1].changed_columns, vec![1]);
        assert_eq!(tolerant.rows[2].changed_columns, vec![2]);
        assert_eq!(tolerant.hunks.len(), 1);
        assert_eq!(tolerant.hunks[0].changed, 2);
    }

    #[test]
    fn numeric_tolerance_columns_limit_tolerance_to_compared_columns() {
        let left = "id,price,amount\n1,10.000,1.000\n2,10.000,2.000\n3,5.000,3.000\n";
        let right = "id,price,amount\n1,10.000,1.004\n2,10.004,2.000\n3,5.000,3.004\n";

        let global =
            compare_delimited(left, right, &options().with_numeric_tolerance(0.05)).unwrap();
        assert_eq!(global.stats.equal, 3);
        assert_eq!(global.stats.changed, 0);

        let amount_only = compare_delimited(
            left,
            right,
            &options()
                .with_numeric_tolerance(0.05)
                .with_numeric_tolerance_columns([2]),
        )
        .unwrap();
        assert_eq!(amount_only.stats.equal, 2);
        assert_eq!(amount_only.stats.changed, 1);
        assert_eq!(amount_only.rows[0].kind, RowKind::Equal);
        assert_eq!(amount_only.rows[1].kind, RowKind::Changed);
        assert_eq!(amount_only.rows[1].changed_columns, vec![1]);
        assert_eq!(amount_only.rows[2].kind, RowKind::Equal);

        let price_only = compare_delimited(
            left,
            right,
            &options()
                .with_numeric_tolerance(0.05)
                .with_numeric_tolerance_columns([1]),
        )
        .unwrap();
        assert_eq!(price_only.stats.equal, 1);
        assert_eq!(price_only.stats.changed, 2);
        assert_eq!(price_only.rows[0].changed_columns, vec![2]);
        assert_eq!(price_only.rows[1].kind, RowKind::Equal);
        assert_eq!(price_only.rows[2].changed_columns, vec![2]);

        let keyed = compare_delimited(
            left,
            right,
            &options()
                .with_key_columns([0])
                .with_numeric_tolerance(0.05)
                .with_numeric_tolerance_columns([2]),
        )
        .unwrap();
        assert_eq!(keyed.stats.equal, 2);
        assert_eq!(keyed.stats.changed, 1);
        assert_eq!(keyed.rows[1].changed_columns, vec![1]);
    }

    #[test]
    fn numeric_tolerance_columns_are_validated_and_deduplicated() {
        let duplicates = compare_delimited(
            "id,amount\n1,1.000\n",
            "id,amount\n1,1.004\n",
            &options()
                .with_numeric_tolerance(0.01)
                .with_numeric_tolerance_columns([1, 1]),
        )
        .unwrap();
        assert_eq!(duplicates.options.numeric_tolerance_columns, vec![1]);
        assert_eq!(duplicates.stats.equal, 1);

        let error = compare_delimited(
            "id,amount\n1,1.0\n",
            "id,amount\n1,1.0\n",
            &options()
                .with_numeric_tolerance(0.01)
                .with_numeric_tolerance_columns([2]),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "numeric tolerance column index 2 is out of range for a table with 2 column(s)"
        );

        let error = compare_delimited(
            "id,amount\n1,1.0\n",
            "id,amount\n1,1.0\n",
            &options()
                .with_compare_columns([1])
                .with_numeric_tolerance(0.01)
                .with_numeric_tolerance_columns([0]),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "numeric tolerance column 0 is not in the compared columns"
        );
    }

    #[test]
    fn numeric_tolerance_works_with_keys_but_keeps_keys_exact() {
        let keyed = TableCompareOptions::default()
            .with_key_columns([0])
            .with_numeric_tolerance(0.01);
        let result = compare_delimited(
            "id,score\n1,1.000\n2,10.0\n",
            "id,score\n2,10.2\n1,1.004\n",
            &keyed,
        )
        .unwrap();
        assert_eq!(result.stats.equal, 1);
        assert_eq!(result.stats.changed, 1);
        assert_eq!(result.rows[0].kind, RowKind::Equal);
        assert_eq!(result.rows[1].kind, RowKind::Changed);
        assert_eq!(result.rows[1].changed_columns, vec![1]);

        let exact_keys =
            compare_delimited("id,score\n1.0,100\n", "id,score\n1.00,100\n", &keyed).unwrap();
        assert_eq!(exact_keys.rows.len(), 2);
        assert_eq!(exact_keys.rows[0].kind, RowKind::LeftOnly);
        assert_eq!(exact_keys.rows[1].kind, RowKind::RightOnly);
    }

    #[test]
    fn numeric_tolerance_must_be_finite_and_non_negative() {
        for bad in [-0.1, f64::NAN, f64::INFINITY] {
            let error = compare_delimited(
                "id,score\n1,1.0\n",
                "id,score\n1,1.0\n",
                &options().with_numeric_tolerance(bad),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "numeric tolerance must be a finite non-negative number"
            );
        }
    }

    #[test]
    fn relative_numeric_tolerance_compares_by_magnitude() {
        let left = "value\n100\n100\n1000\n0\n-100\n";
        let right = "value\n100.5\n101.5\n1005\n0.05\n-100.5\n";

        let exact = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(exact.stats.changed, 5);

        let relative = compare_delimited(
            left,
            right,
            &options().with_relative_numeric_tolerance(0.01),
        )
        .unwrap();
        assert_eq!(relative.stats.equal, 3);
        assert_eq!(relative.stats.changed, 2);
        assert_eq!(relative.rows[0].kind, RowKind::Equal);
        assert_eq!(relative.rows[1].kind, RowKind::Changed);
        assert_eq!(relative.rows[2].kind, RowKind::Equal);
        assert_eq!(relative.rows[3].kind, RowKind::Changed);
        assert_eq!(relative.rows[4].kind, RowKind::Equal);

        let combined = compare_delimited(
            left,
            right,
            &options()
                .with_numeric_tolerance(0.1)
                .with_relative_numeric_tolerance(0.01),
        )
        .unwrap();
        assert_eq!(combined.stats.equal, 4);
        assert_eq!(combined.stats.changed, 1);
        assert_eq!(combined.rows[3].kind, RowKind::Equal);

        let restricted = compare_delimited(
            "id,value\n1,100\n",
            "id,value\n1,101\n",
            &options()
                .with_relative_numeric_tolerance(0.01)
                .with_numeric_tolerance_columns([0]),
        )
        .unwrap();
        assert_eq!(restricted.stats.changed, 1);
        let allowed = compare_delimited(
            "id,value\n1,100\n",
            "id,value\n1,101\n",
            &options()
                .with_relative_numeric_tolerance(0.01)
                .with_numeric_tolerance_columns([1]),
        )
        .unwrap();
        assert_eq!(allowed.stats.equal, 1);
    }

    #[test]
    fn relative_numeric_tolerance_must_be_finite_and_non_negative() {
        for bad in [-0.1, f64::NAN, f64::INFINITY] {
            let error = compare_delimited(
                "id,score\n1,1.0\n",
                "id,score\n1,1.0\n",
                &options().with_relative_numeric_tolerance(bad),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "relative numeric tolerance must be a finite non-negative number"
            );
        }
    }

    #[test]
    fn numeric_tolerance_overrides_use_distinct_thresholds_per_column() {
        let left = "id,a,b\n1,10,100\n2,10,100\n";
        let right = "id,a,b\n1,10.05,100.4\n2,10.5,100.1\n";

        let exact = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(exact.stats.changed, 2);

        let tolerant = compare_delimited(
            left,
            right,
            &options().with_numeric_tolerance_overrides([(1, 0.01), (1, 0.1), (2, 0.5)]),
        )
        .unwrap();
        assert_eq!(
            tolerant.options.numeric_tolerance_overrides,
            vec![(1, 0.1), (2, 0.5)]
        );
        assert_eq!(tolerant.rows[0].kind, RowKind::Equal);
        assert_eq!(tolerant.rows[1].kind, RowKind::Changed);
        assert_eq!(tolerant.rows[1].changed_columns, vec![1]);
        assert_eq!(tolerant.stats.equal, 1);
        assert_eq!(tolerant.stats.changed, 1);
    }

    #[test]
    fn numeric_tolerance_overrides_are_independent_of_tolerance_columns() {
        let left = "id,a,b\n1,10,100\n";
        let right = "id,a,b\n1,10.05,100.4\n";
        let scoped = options()
            .with_numeric_tolerance(0.1)
            .with_numeric_tolerance_columns([0])
            .with_numeric_tolerance_overrides([(1, 0.1)]);
        let first = compare_delimited(left, right, &scoped).unwrap();
        assert_eq!(first.rows[0].kind, RowKind::Changed);
        assert_eq!(first.rows[0].changed_columns, vec![2]);

        let both = scoped.with_numeric_tolerance_overrides([(1, 0.1), (2, 0.5)]);
        let second = compare_delimited(left, right, &both).unwrap();
        assert_eq!(second.rows[0].kind, RowKind::Equal);
        assert_eq!(second.stats.equal, 1);
    }

    #[test]
    fn numeric_tolerance_overrides_validate_columns_and_values() {
        let out_of_range = compare_delimited(
            "id,a\n1,10\n",
            "id,a\n1,10.1\n",
            &options().with_numeric_tolerance_overrides([(2, 0.1)]),
        )
        .unwrap_err();
        assert_eq!(
            out_of_range.to_string(),
            "numeric tolerance override column index 2 is out of range for a table with 2 column(s)"
        );

        let excluded = compare_delimited(
            "id,a,b\n1,10,100\n",
            "id,a,b\n1,10,100.1\n",
            &options()
                .with_compare_columns([0, 1])
                .with_numeric_tolerance_overrides([(2, 0.1)]),
        )
        .unwrap_err();
        assert_eq!(
            excluded.to_string(),
            "numeric tolerance override column 2 is not in the compared columns"
        );

        for bad in [-0.1, f64::NAN, f64::INFINITY] {
            let error = compare_delimited(
                "id,a\n1,10\n",
                "id,a\n1,10.1\n",
                &options().with_numeric_tolerance_overrides([(1, bad)]),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "numeric tolerance override for column 1 must be a finite non-negative number"
            );
        }
    }

    #[test]
    fn relative_numeric_tolerance_overrides_use_distinct_thresholds_per_column() {
        let left = "id,a,b\n1,100,1000\n2,100,1000\n";
        let right = "id,a,b\n1,102,1003\n2,102,1002\n";

        let tolerant = compare_delimited(
            left,
            right,
            &options().with_relative_numeric_tolerance_overrides([
                (1, 0.02),
                (1, 0.03),
                (2, 0.005),
            ]),
        )
        .unwrap();
        assert_eq!(
            tolerant.options.relative_numeric_tolerance_overrides,
            vec![(1, 0.03), (2, 0.005)]
        );
        assert_eq!(tolerant.rows[0].kind, RowKind::Equal);
        assert_eq!(tolerant.rows[1].kind, RowKind::Equal);
        assert_eq!(tolerant.stats.equal, 2);

        let stricter = compare_delimited(
            left,
            right,
            &options().with_relative_numeric_tolerance_overrides([(1, 0.01), (2, 0.005)]),
        )
        .unwrap();
        assert_eq!(stricter.rows[0].kind, RowKind::Changed);
        assert_eq!(stricter.rows[1].kind, RowKind::Changed);
        assert_eq!(stricter.rows[0].changed_columns, vec![1]);
        assert_eq!(stricter.rows[1].changed_columns, vec![1]);
        assert_eq!(stricter.stats.changed, 2);
    }

    #[test]
    fn relative_numeric_tolerance_overrides_are_independent_of_tolerance_columns() {
        let left = "id,a,b\n1,100,1000\n";
        let right = "id,a,b\n1,102,1005\n";
        let scoped = options()
            .with_relative_numeric_tolerance(0.05)
            .with_numeric_tolerance_columns([0])
            .with_relative_numeric_tolerance_overrides([(1, 0.01)]);
        let first = compare_delimited(left, right, &scoped).unwrap();
        assert_eq!(first.rows[0].kind, RowKind::Changed);
        assert_eq!(first.rows[0].changed_columns, vec![1, 2]);

        let both = scoped.with_relative_numeric_tolerance_overrides([(1, 0.02), (2, 0.01)]);
        let second = compare_delimited(left, right, &both).unwrap();
        assert_eq!(second.rows[0].kind, RowKind::Equal);
        assert_eq!(second.stats.equal, 1);
    }

    #[test]
    fn relative_numeric_tolerance_overrides_validate_columns_and_values() {
        let out_of_range = compare_delimited(
            "id,a\n1,10\n",
            "id,a\n1,10.1\n",
            &options().with_relative_numeric_tolerance_overrides([(2, 0.1)]),
        )
        .unwrap_err();
        assert_eq!(
            out_of_range.to_string(),
            "relative numeric tolerance override column index 2 is out of range for a table with 2 column(s)"
        );

        let excluded = compare_delimited(
            "id,a,b\n1,10,100\n",
            "id,a,b\n1,10,100.1\n",
            &options()
                .with_compare_columns([0, 1])
                .with_relative_numeric_tolerance_overrides([(2, 0.1)]),
        )
        .unwrap_err();
        assert_eq!(
            excluded.to_string(),
            "relative numeric tolerance override column 2 is not in the compared columns"
        );

        for bad in [-0.1, f64::NAN, f64::INFINITY] {
            let error = compare_delimited(
                "id,a\n1,10\n",
                "id,a\n1,10.1\n",
                &options().with_relative_numeric_tolerance_overrides([(1, bad)]),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "relative numeric tolerance override for column 1 must be a finite non-negative number"
            );
        }
    }

    #[test]
    fn numeric_tolerance_accepts_grouped_thousands_and_percentages() {
        let left = "id,amount,rate\n1,\"1,000.00\",50%\n2,\"1,000.00\",12.5%\n";
        let right = "id,amount,rate\n1,1000.01,0.5\n2,\"1,001.00\",0.125\n";

        let exact = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(exact.stats.changed, 2);
        assert_eq!(exact.stats.equal, 0);

        let absolute =
            compare_delimited(left, right, &options().with_numeric_tolerance(0.02)).unwrap();
        assert_eq!(absolute.stats.equal, 1);
        assert_eq!(absolute.stats.changed, 1);
        assert_eq!(absolute.rows[0].kind, RowKind::Equal);
        assert_eq!(absolute.rows[1].changed_columns, vec![1]);

        let relative = compare_delimited(
            left,
            right,
            &options()
                .with_numeric_tolerance(0.02)
                .with_relative_numeric_tolerance(0.002),
        )
        .unwrap();
        assert_eq!(relative.stats.equal, 2);
        assert_eq!(relative.stats.changed, 0);

        let malformed = compare_delimited(
            "id,amount\n1,\"1,00\"\n",
            "id,amount\n1,100\n",
            &options().with_numeric_tolerance(0.01),
        )
        .unwrap();
        assert_eq!(malformed.rows[0].kind, RowKind::Changed);
        assert_eq!(malformed.rows[0].changed_columns, vec![1]);

        let no_tolerance = compare_delimited(
            "id,amount\n1,\"1,000\"\n",
            "id,amount\n1,1000\n",
            &options(),
        )
        .unwrap();
        assert_eq!(no_tolerance.rows[0].kind, RowKind::Changed);
        assert_eq!(no_tolerance.rows[0].changed_columns, vec![1]);
    }

    #[test]
    fn parse_dates_compares_equivalent_iso_instants_and_uses_seconds_for_tolerance() {
        assert_eq!(parse_iso_datetime("1970-01-01"), Some(0));
        assert_eq!(parse_iso_datetime("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso_datetime("1970-01-01T00:00:01.250Z"),
            Some(1_250_000_000)
        );
        assert_eq!(parse_iso_datetime("1969-12-31T19:00:00-05:00"), Some(0));
        assert!(parse_iso_datetime("2024-02-29T23:59:59+02:30").is_some());
        for invalid in [
            "2023-02-29",
            "2024-13-01",
            "2024-01-01T24:00:00Z",
            "2024-01-01T00:00:00+24:00",
            "2024-01-01T00:00:00.Z",
            "not-a-date",
        ] {
            assert_eq!(parse_iso_datetime(invalid), None, "{invalid}");
        }

        let left = "id,when,note\n1,2024-01-02T03:04:05Z,same\n2,2024-01-02 05:04:05.500+02:00,equal\n3,2024-02-30T00:00:00Z,bad\n4,2024-01-01,day\n";
        let right = "id,when,note\n1,2024-01-01T22:04:05-05:00,same\n2,2024-01-02T03:04:05.500Z,equal\n3,2024-03-01T00:00:00Z,bad\n4,2024-01-01T00:00:00Z,day\n";
        let exact = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(exact.stats.changed, 4);
        let parsed = compare_delimited(left, right, &options().with_parse_dates(true)).unwrap();
        assert_eq!(parsed.stats.equal, 3);
        assert_eq!(parsed.stats.changed, 1);
        let invalid = parsed
            .rows
            .iter()
            .find(|row| row.left_no == Some(4))
            .unwrap();
        assert_eq!(invalid.kind, RowKind::Changed);
        assert_eq!(invalid.changed_columns, vec![1]);
        let keyed = compare_delimited(
            left,
            right,
            &options().with_parse_dates(true).with_key_columns([0]),
        )
        .unwrap();
        assert_eq!(keyed.stats.equal, 3);
        assert_eq!(keyed.stats.changed, 1);
        assert_eq!(
            keyed
                .rows
                .iter()
                .find(|row| row.left_no == Some(4))
                .unwrap()
                .changed_columns,
            vec![1]
        );

        let near_left = "id,when\n1,2024-01-01T00:00:00Z\n2,2024-01-01T00:00:02Z\n";
        let near_right = "id,when\n1,2024-01-01T00:00:01Z\n2,2024-01-01T00:00:04Z\n";
        let exact_dates =
            compare_delimited(near_left, near_right, &options().with_parse_dates(true)).unwrap();
        assert_eq!(exact_dates.stats.changed, 2);
        let within_one_second = compare_delimited(
            near_left,
            near_right,
            &options().with_parse_dates(true).with_numeric_tolerance(1.0),
        )
        .unwrap();
        assert_eq!(within_one_second.stats.equal, 1);
        assert_eq!(within_one_second.stats.changed, 1);
        assert_eq!(within_one_second.rows[0].kind, RowKind::Equal);
        assert_eq!(within_one_second.rows[1].changed_columns, vec![1]);
    }

    #[test]
    fn align_columns_by_name_uses_left_order_and_matches_data() {
        let left = "id,name,score\n1,Ada,90\n2,Linus,88\n";
        let right = "id,score,name\n1,90,Ada\n2,88,Linus\n";
        let positional = compare_delimited(left, right, &options()).unwrap();
        assert_eq!(positional.stats.changed, 2);
        assert!(!positional.is_identical());

        let aligned =
            compare_delimited(left, right, &options().with_align_columns_by_name(true)).unwrap();
        assert!(aligned.is_identical(), "{:?}", aligned.rows);
        assert_eq!(aligned.columns, vec!["id", "name", "score"]);
        assert!(aligned.changed_headers.is_empty());
        assert_eq!(aligned.stats.equal, 2);
        assert_eq!(aligned.rows[0].right, vec!["1", "Ada", "90"]);

        let edited = "id,score,name\n1,90,Ada\n2,88,LINUS\n";
        let changed =
            compare_delimited(left, edited, &options().with_align_columns_by_name(true)).unwrap();
        assert_eq!(changed.stats.changed, 1);
        assert_eq!(changed.rows[1].kind, RowKind::Changed);
        assert_eq!(changed.rows[1].changed_columns, vec![1]);
        assert_eq!(changed.rows[1].right_cell(1), "LINUS");
    }

    #[test]
    fn align_columns_by_name_appends_extra_columns_and_blanks_missing_ones() {
        let left = "id,name,legacy\n1,Ada,x\n";
        let right = "id,name,note,score\n1,Ada,hello,10\n";
        let aligned =
            compare_delimited(left, right, &options().with_align_columns_by_name(true)).unwrap();
        assert_eq!(
            aligned.columns,
            vec!["id", "name", "legacy", "note", "score"]
        );
        assert_eq!(aligned.stats.changed, 1);
        assert_eq!(aligned.rows[0].changed_columns, vec![2, 3, 4]);
        assert_eq!(aligned.rows[0].right, vec!["1", "Ada", "", "hello", "10"]);
    }

    #[test]
    fn align_columns_by_name_pairs_repeated_names_and_requires_headers() {
        let left = "name,name,id\nAda,Admin,1\n";
        let right = "Name,ID,name\nAda,1,Admin\n";
        let with_options = TableCompareOptions {
            ignore_case: true,
            ..options()
        };
        // Header matching always ignores case, while header equality follows the
        // ordinary ignore-case setting. The data values here are already exact.
        let aligned =
            compare_delimited(left, right, &with_options.with_align_columns_by_name(true)).unwrap();
        assert!(aligned.is_identical(), "{:?}", aligned.rows);
        assert_eq!(aligned.columns, vec!["name", "name", "id"]);

        let no_header_error = compare_delimited(
            "1,Ada\n",
            "1,Ada\n",
            &options()
                .with_header(false)
                .with_align_columns_by_name(true),
        )
        .unwrap_err()
        .to_string();
        assert!(no_header_error.contains("requires a header row"));

        // Case-only header differences are still reported unless ignore-case is on.
        let case_diff =
            compare_delimited(left, right, &options().with_align_columns_by_name(true)).unwrap();
        assert_eq!(case_diff.rows[0].kind, RowKind::Equal);
        assert_eq!(case_diff.changed_headers, vec![0, 2]);
        assert!(!case_diff.is_identical());
    }

    #[test]
    fn column_aliases_pair_renamed_headers_and_fall_back_to_same_names() {
        let left = "id,name,qty\n1,Ada,3\n2,Linus,4\n";
        let right = "quantity, UID ,name\n4,2,Linus\n3,1,Ada\n";
        let result = compare_delimited(
            left,
            right,
            &options()
                .with_column_aliases("id=UID, qty= quantity")
                .with_key_columns([0]),
        )
        .unwrap();
        assert!(result.is_identical(), "{:?}", result.rows);
        assert_eq!(result.columns, vec!["id", "name", "qty"]);
        assert!(result.changed_headers.is_empty());
        assert_eq!(result.rows[0].right, vec!["1", "Ada", "3"]);
        assert_eq!(result.rows[1].right, vec!["2", "Linus", "4"]);
        assert_eq!(result.stats.equal, 2);
    }

    #[test]
    fn column_aliases_take_precedence_over_identical_header_names() {
        let left = "id,qty\n1,3\n2,4\n";
        let right = "id,qty\n3,1\n4,2\n";
        let by_name =
            compare_delimited(left, right, &options().with_align_columns_by_name(true)).unwrap();
        assert_eq!(by_name.stats.changed, 2);
        assert!(!by_name.is_identical());

        // Aliases imply alignment even when the boolean flag is off, and they
        // override the otherwise identical id/qty header names.
        let swapped = compare_delimited(
            left,
            right,
            &options().with_column_aliases("id=qty, qty=id"),
        )
        .unwrap();
        assert!(swapped.is_identical(), "{:?}", swapped.rows);
        assert_eq!(swapped.rows[0].right, vec!["1", "3"]);
        assert!(swapped.changed_headers.is_empty());
    }

    #[test]
    fn column_aliases_reject_bad_syntax_duplicates_and_missing_headers() {
        let syntax = parse_column_aliases("id").unwrap_err().to_string();
        assert!(syntax.contains("LEFT=RIGHT"), "{syntax}");
        let empty = parse_column_aliases("id=").unwrap_err().to_string();
        assert!(empty.contains("both a left and a right header"), "{empty}");
        let duplicate = parse_column_aliases("id=UID, ID=Other")
            .unwrap_err()
            .to_string();
        assert!(duplicate.contains("reuses"), "{duplicate}");
        let shared_target = parse_column_aliases("id=UID, qty=UID")
            .unwrap_err()
            .to_string();
        assert!(shared_target.contains("reuses"), "{shared_target}");

        let missing_left = compare_delimited(
            "id,qty\n1,2\n",
            "UID,qty\n1,2\n",
            &options().with_column_aliases("ghost=UID"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            missing_left.contains("left header \"ghost\" was not found"),
            "{missing_left}"
        );
        let missing_right = compare_delimited(
            "id,qty\n1,2\n",
            "id,quantity\n1,2\n",
            &options().with_column_aliases("qty=amount"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            missing_right.contains("right header \"amount\" was not found"),
            "{missing_right}"
        );
        let ambiguous = compare_delimited(
            "name,id\nAda,1\n",
            "name,name,id\nAda,Admin,1\n",
            &options().with_column_aliases("name=id, id=name"),
        )
        .unwrap_err()
        .to_string();
        assert!(ambiguous.contains("is ambiguous"), "{ambiguous}");
        let no_header = compare_delimited(
            "1,Ada\n",
            "1,Ada\n",
            &options().with_header(false).with_column_aliases("id=UID"),
        )
        .unwrap_err()
        .to_string();
        assert!(no_header.contains("requires a header row"), "{no_header}");
    }
}
