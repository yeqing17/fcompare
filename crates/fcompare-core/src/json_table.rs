//! Read-only JSON / JSON Lines data source for the Table engine.
//!
//! A JSON table is an array of objects (or one object per line in a `.jsonl`
//! / `.ndjson` file). Property names become columns and the union of both
//! files' property names is used as the header. Scalar values are compared as
//! text; nested objects and arrays are shown as compact JSON. This is a table
//! projection, not a structural JSON diff.

use std::collections::HashMap;
use std::path::Path;

use serde_json::{Map, Value};

use crate::error::{Error, IoContext, Result};
use crate::table::{TableCompareOptions, TableComparison, compare_delimited};

/// A JSON document projected to a rectangular table. `records` is already
/// aligned to `columns`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonTable {
    pub columns: Vec<String>,
    pub records: Vec<Vec<String>>,
}

/// True for a `.json`, `.jsonl` or `.ndjson` path (case-insensitive extension).
pub fn is_json_table_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("json")
                || extension.eq_ignore_ascii_case("jsonl")
                || extension.eq_ignore_ascii_case("ndjson")
        })
}

fn is_json_lines_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("jsonl") || extension.eq_ignore_ascii_case("ndjson")
        })
}

/// Reads a UTF-8 JSON array of objects, or one object per line for JSON Lines.
///
/// Property order is not significant: columns are the sorted union of all
/// property names, missing properties are empty cells, `null` is an empty
/// cell, and nested values are compact JSON strings. The file is never
/// modified.
pub fn read_json_table(path: &Path) -> Result<JsonTable> {
    let bytes = std::fs::read(path).with_path(path)?;
    let text = String::from_utf8(bytes).map_err(|error| {
        Error::Message(format!(
            "{} is not a readable JSON table: {error}",
            path.display()
        ))
    })?;
    parse_json_table(&text, is_json_lines_path(path)).map_err(|message| {
        Error::Message(format!(
            "{} is not a readable JSON table: {message}",
            path.display()
        ))
    })
}

fn parse_json_table(text: &str, json_lines: bool) -> std::result::Result<JsonTable, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut objects: Vec<Map<String, Value>> = Vec::new();
    if json_lines {
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(line)
                .map_err(|error| format!("JSON Lines line {}: {error}", index + 1))?;
            match value {
                Value::Object(object) => objects.push(object),
                _ => {
                    return Err(format!(
                        "JSON Lines line {} is not an object; each line must be a JSON object",
                        index + 1
                    ));
                }
            }
        }
    } else {
        let value: Value = serde_json::from_str(text).map_err(|error| {
            format!("invalid JSON: {error} (for line-delimited JSON use .jsonl or .ndjson)")
        })?;
        let array = value.as_array().ok_or_else(|| {
            "top-level JSON value must be an array of objects (or use .jsonl/.ndjson for one object per line)"
                .to_owned()
        })?;
        for (index, value) in array.iter().enumerate() {
            match value {
                Value::Object(object) => objects.push(object.clone()),
                _ => {
                    return Err(format!(
                        "array element {} is not an object; every table record must be a JSON object",
                        index + 1
                    ));
                }
            }
        }
    }

    let mut columns: Vec<String> = Vec::new();
    for object in &objects {
        for key in object.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    columns.sort();
    let mut records = Vec::with_capacity(objects.len());
    for object in &objects {
        let mut row = Vec::with_capacity(columns.len());
        for column in &columns {
            let cell = object.get(column).map(table_cell).unwrap_or_default();
            row.push(cell);
        }
        records.push(row);
    }
    Ok(JsonTable { columns, records })
}

fn table_cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(boolean) => boolean.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(string) => string.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| "<unserialisable JSON>".to_owned())
        }
    }
}

fn records_to_tsv(records: &[Vec<String>]) -> String {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b'\t')
        .has_headers(false)
        .flexible(true)
        .from_writer(Vec::new());
    for record in records {
        writer
            .write_record(record)
            .expect("writing to a Vec cannot fail");
    }
    let bytes = writer.into_inner().expect("flushing a Vec cannot fail");
    String::from_utf8(bytes).expect("table cells are valid UTF-8")
}

fn table_to_grid(table: &JsonTable, columns: &[String]) -> String {
    let indexes: HashMap<&str, usize> = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect();
    let mut records = Vec::with_capacity(table.records.len() + 1);
    records.push(columns.to_vec());
    for record in &table.records {
        let mut row = Vec::with_capacity(columns.len());
        for column in columns {
            row.push(
                indexes
                    .get(column.as_str())
                    .and_then(|&index| record.get(index))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        records.push(row);
    }
    records_to_tsv(&records)
}

/// Compares two JSON / JSON Lines files using the table options.
///
/// Both inputs must be JSON-family files. The union of their property names
/// is the shared header, so property order and the presence of extra
/// properties do not shift other columns. JSON has named columns, therefore
/// `has_header` is always treated as true; `delimiter` and `xlsx_sheet` do
/// not apply. Key columns, compare columns, ignore-case/whitespace and
/// ignore-empty-row options behave as in other table sources.
pub fn compare_json_files(
    left: &Path,
    right: &Path,
    options: &TableCompareOptions,
) -> Result<TableComparison> {
    let left_table = read_json_table(left)?;
    let right_table = read_json_table(right)?;
    let mut columns = left_table.columns.clone();
    for column in &right_table.columns {
        if !columns.contains(column) {
            columns.push(column.clone());
        }
    }
    columns.sort();
    let left_grid = table_to_grid(&left_table, &columns);
    let right_grid = table_to_grid(&right_table, &columns);
    let mut grid_options = options.clone();
    grid_options.delimiter = b'\t';
    grid_options.has_header = true;
    grid_options.xlsx_sheet.clear();
    compare_delimited(&left_grid, &right_grid, &grid_options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects_and_keeps_columns_aligned_when_keys_are_reordered() {
        let table = parse_json_table(
            r#"[{"id":1,"name":"Ada","active":true,"score":90,"note":null},
                {"score":85,"id":2,"active":false,"name":"Grace"}]"#,
            false,
        )
        .unwrap();
        assert_eq!(table.columns, vec!["active", "id", "name", "note", "score"]);
        assert_eq!(table.records[0], vec!["true", "1", "Ada", "", "90"]);
        assert_eq!(table.records[1], vec!["false", "2", "Grace", "", "85"]);
    }

    #[test]
    fn nesting_and_special_characters_survive_the_table_round_trip() {
        let table = parse_json_table(
            r#"[{"meta":{"team":"core"},"tags":["a","b"],"text":"one\ttwo\nthree"}]"#,
            false,
        )
        .unwrap();
        assert_eq!(table.columns, vec!["meta", "tags", "text"]);
        assert_eq!(table.records[0][0], r#"{"team":"core"}"#);
        assert_eq!(table.records[0][1], r#"["a","b"]"#);
        let grid = table_to_grid(&table, &table.columns);
        let parsed = compare_delimited(
            &grid,
            &grid,
            &TableCompareOptions::default().with_delimiter(b'\t'),
        )
        .unwrap();
        assert!(parsed.is_identical());
        assert_eq!(parsed.rows[0].left[2], "one\ttwo\nthree");
    }

    #[test]
    fn json_lines_and_json_arrays_share_a_union_header() {
        let jsonl = parse_json_table("{\"id\":1,\"name\":\"Ada\"}\n\n{\"id\":2}\n", true).unwrap();
        let array = parse_json_table(
            r#"[{"id":1,"name":"Ada","extra":"x"},{"id":2,"extra":null}]"#,
            false,
        )
        .unwrap();
        assert_eq!(jsonl.columns, vec!["id", "name"]);
        assert_eq!(array.columns, vec!["extra", "id", "name"]);
        let columns = vec!["extra".to_owned(), "id".to_owned(), "name".to_owned()];
        let left = table_to_grid(&jsonl, &columns);
        let right = table_to_grid(&array, &columns);
        let comparison = compare_delimited(
            &left,
            &right,
            &TableCompareOptions::default().with_delimiter(b'\t'),
        )
        .unwrap();
        assert!(!comparison.is_identical());
        assert_eq!(comparison.stats.changed, 1);
        assert_eq!(comparison.rows[0].changed_columns, vec![0]);
        assert_eq!(comparison.rows[1].kind, crate::text::RowKind::Equal);
    }

    #[test]
    fn rejects_values_that_are_not_objects_and_explains_json_lines_errors() {
        assert!(
            parse_json_table(r#"{"id":1}"#, false)
                .unwrap_err()
                .contains("array of objects")
        );
        assert!(
            parse_json_table("[{\"id\":1},42]", false)
                .unwrap_err()
                .contains("array element 2 is not an object")
        );
        assert!(
            parse_json_table("{\"id\":1}\nnot json\n", true)
                .unwrap_err()
                .contains("JSON Lines line 2")
        );
        assert!(
            parse_json_table("{\"id\":1}\n", false)
                .unwrap_err()
                .contains(".jsonl")
        );
    }

    #[test]
    fn table_options_apply_to_json_records() {
        let left = parse_json_table(r#"[{"id":1,"name":"Ada","score":90}]"#, false).unwrap();
        let right = parse_json_table(r#"[{"id":1,"name":"ADA","score":91}]"#, false).unwrap();
        let columns = vec!["id".to_owned(), "name".to_owned(), "score".to_owned()];
        let left_grid = table_to_grid(&left, &columns);
        let right_grid = table_to_grid(&right, &columns);
        let options = TableCompareOptions::default()
            .with_delimiter(b'\t')
            .with_ignore_case(true)
            .with_compare_columns([0, 1]);
        let comparison = compare_delimited(&left_grid, &right_grid, &options).unwrap();
        assert!(comparison.is_identical());
    }

    #[test]
    fn compares_json_files_and_unions_missing_columns() {
        let directory =
            std::env::temp_dir().join(format!("fcompare-json-files-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let left = directory.join("left.json");
        let right = directory.join("right.json");
        std::fs::write(&left, r#"[{"id":1,"name":"Ada","meta":{"team":"core"}}]"#).unwrap();
        std::fs::write(
            &right,
            r#"[{"id":1,"name":"Ada","meta":{"team":"new"},"extra":"x"}]"#,
        )
        .unwrap();
        let comparison =
            compare_json_files(&left, &right, &TableCompareOptions::default()).unwrap();
        assert_eq!(comparison.columns, vec!["extra", "id", "meta", "name"]);
        assert_eq!(comparison.stats.changed, 1);
        assert_eq!(comparison.rows[0].kind, crate::text::RowKind::Changed);
        assert_eq!(comparison.rows[0].changed_columns, vec![0, 2]);
        assert!(comparison.changed_headers.is_empty());

        let csv = directory.join("right.csv");
        std::fs::write(&csv, "id,name\n1,Ada\n").unwrap();
        let mixed = crate::table::compare_table_files(&left, &csv, &TableCompareOptions::default())
            .unwrap_err()
            .to_string();
        assert!(mixed.contains("JSON comparison requires both inputs"));
        let not_table = directory.join("not-json.json");
        std::fs::write(&not_table, "{\"id\":1}").unwrap();
        assert!(
            read_json_table(&not_table)
                .unwrap_err()
                .to_string()
                .contains("array of objects")
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
