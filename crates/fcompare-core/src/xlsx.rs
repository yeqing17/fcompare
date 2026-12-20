//! Reading a worksheet of an Excel `.xlsx` workbook.
//!
//! This is deliberately a small, read-only reader for the cell grid rather
//! than a spreadsheet engine. It reads the workbook relationships, shared
//! strings and cached cell values; it does not evaluate formulas or apply
//! number/date formats. Rich inline and shared text is concatenated.

use std::path::Path;

use roxmltree::Node;

use crate::archive::{ArchiveEntry, list_archive, read_archive_entry};
use crate::error::{Error, Result};
use crate::table::{TableCompareOptions, TableComparison, compare_delimited};

/// A worksheet from an `.xlsx` package as a table grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XlsxSheet {
    pub name: String,
    pub records: Vec<Vec<String>>,
}

type XmlResult<T> = std::result::Result<T, String>;

/// True for a `.xlsx` path (case-insensitive extension).
pub fn is_xlsx_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
}

/// Reads the first worksheet in an `.xlsx` workbook.
///
/// The first `<sheet>` in workbook order is used. Missing cells become empty
/// strings. A formula cell uses its cached `<v>` value, falling back to the
/// formula text prefixed with `=` when no cached value was saved.
pub fn read_xlsx_first_sheet(path: &Path) -> Result<XlsxSheet> {
    read_xlsx_sheet(path, "")
}

/// Reads a worksheet selected by name (case-insensitive) or one-based position
/// in workbook order. An empty selector means the first worksheet. Missing
/// cells become empty strings. A formula cell uses its cached `<v>` value,
/// falling back to the formula text prefixed with `=` when no cached value was
/// saved.
pub fn read_xlsx_sheet(path: &Path, selector: &str) -> Result<XlsxSheet> {
    let entries = list_archive(path)?;
    let workbook = read_part(path, &entries, "xl/workbook.xml")?;
    let relationships = read_part(path, &entries, "xl/_rels/workbook.xml.rels")?;
    let sheets = workbook_sheet_targets(&workbook, &relationships)
        .map_err(|error| xlsx_error(path, error))?;
    let sheet_index =
        worksheet_selection_index(&sheets, selector).map_err(|error| xlsx_error(path, error))?;
    let (name, worksheet_path) = sheets[sheet_index].clone();
    let worksheet = read_part(path, &entries, &worksheet_path)?;
    let shared = match find_part(&entries, "xl/sharedStrings.xml") {
        Some(entry) => {
            let bytes = read_archive_entry(path, entry)?;
            let xml = String::from_utf8_lossy(&bytes);
            parse_shared_strings(&xml).map_err(|error| xlsx_error(path, error))?
        }
        None => Vec::new(),
    };
    let records = parse_sheet_xml(&worksheet, &shared).map_err(|error| xlsx_error(path, error))?;
    Ok(XlsxSheet { name, records })
}

/// Compares the selected worksheet of two `.xlsx` files using table options.
/// `options.xlsx_sheet` chooses a worksheet by name (case-insensitive) or by a
/// one-based position in workbook order; an empty value selects the first one.
///
/// Sheet data is converted to a tab-separated in-memory grid so key columns,
/// selected compare columns, header handling and whitespace rules behave the
/// same as for delimited-text tables. The returned options reflect that
/// internal tab separator.
pub fn compare_xlsx_files(
    left: &Path,
    right: &Path,
    options: &TableCompareOptions,
) -> Result<TableComparison> {
    let left_sheet = read_xlsx_sheet(left, &options.xlsx_sheet)?;
    let right_sheet = read_xlsx_sheet(right, &options.xlsx_sheet)?;
    let mut grid_options = options.clone();
    grid_options.delimiter = b'\t';
    let left_grid = records_to_tsv(&left_sheet.records);
    let right_grid = records_to_tsv(&right_sheet.records);
    compare_delimited(&left_grid, &right_grid, &grid_options)
}

fn xlsx_error(path: &Path, error: impl std::fmt::Display) -> Error {
    Error::Message(format!(
        "{} is not a readable XLSX workbook: {error}",
        path.display()
    ))
}

fn find_part<'a>(entries: &'a [ArchiveEntry], name: &str) -> Option<&'a ArchiveEntry> {
    entries
        .iter()
        .find(|entry| !entry.is_dir && entry.path.eq_ignore_ascii_case(name))
}

fn read_part(path: &Path, entries: &[ArchiveEntry], name: &str) -> Result<String> {
    let entry = find_part(entries, name)
        .ok_or_else(|| Error::Message(format!("{} is missing {name}", path.display())))?;
    let bytes = read_archive_entry(path, entry)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn workbook_sheet_targets(
    workbook_xml: &str,
    relationships_xml: &str,
) -> XmlResult<Vec<(String, String)>> {
    let workbook = roxmltree::Document::parse(workbook_xml)
        .map_err(|error| format!("invalid workbook.xml: {error}"))?;
    let relationships = roxmltree::Document::parse(relationships_xml)
        .map_err(|error| format!("invalid workbook.xml.rels: {error}"))?;
    let mut sheets = Vec::new();
    for sheet in workbook
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sheet")
    {
        let name = sheet.attribute("name").unwrap_or("Sheet1").to_owned();
        let relationship_id = sheet
            .attributes()
            .find(|attribute| attribute.name() == "id")
            .map(|attribute| attribute.value().to_owned())
            .ok_or_else(|| format!("worksheet {name:?} has no relationship id"))?;
        let relationship = relationships
            .descendants()
            .find(|node| {
                node.is_element()
                    && node.tag_name().name() == "Relationship"
                    && node.attribute("Id") == Some(relationship_id.as_str())
            })
            .ok_or_else(|| {
                format!("worksheet {name:?} relationship {relationship_id:?} is missing")
            })?;
        let target = relationship
            .attribute("Target")
            .ok_or_else(|| format!("worksheet {name:?} relationship has no target"))?;
        if target.starts_with("http://") || target.starts_with("https://") {
            return Err(format!(
                "worksheet {name:?} relationship points outside the workbook"
            ));
        }
        sheets.push((name, normalize_part_path(target)));
    }
    if sheets.is_empty() {
        return Err("workbook.xml has no sheets".to_owned());
    }
    Ok(sheets)
}

fn worksheet_selection_index(sheets: &[(String, String)], selector: &str) -> XmlResult<usize> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Ok(0);
    }
    if let Some((index, _)) = sheets
        .iter()
        .enumerate()
        .find(|(_, (name, _))| name.eq_ignore_ascii_case(selector))
    {
        return Ok(index);
    }
    if let Ok(position) = selector.parse::<usize>() {
        if position == 0 {
            return Err("worksheet position is one-based and must be at least 1".to_owned());
        }
        if position <= sheets.len() {
            return Ok(position - 1);
        }
        return Err(format!(
            "worksheet position {position} is out of range; available sheets: {}",
            sheet_names(sheets)
        ));
    }
    Err(format!(
        "no worksheet named {selector:?}; available sheets: {}",
        sheet_names(sheets)
    ))
}

fn sheet_names(sheets: &[(String, String)]) -> String {
    sheets
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn normalize_part_path(target: &str) -> String {
    let target = target.replace('\\', "/");
    let joined = if let Some(stripped) = target.strip_prefix('/') {
        stripped.to_owned()
    } else if target.starts_with("xl/") {
        target
    } else {
        format!("xl/{target}")
    };
    let mut segments = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

fn parse_shared_strings(xml: &str) -> XmlResult<Vec<String>> {
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| format!("invalid sharedStrings.xml: {error}"))?;
    let root = document.root_element();
    if root.tag_name().name() != "sst" {
        return Err("sharedStrings.xml is not an sst document".to_owned());
    }
    Ok(root
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "si")
        .map(collect_plain_text)
        .collect())
}

fn collect_plain_text(node: Node<'_, '_>) -> String {
    let mut text = String::new();
    for descendant in node.descendants() {
        if !descendant.is_text() {
            continue;
        }
        let in_phonetic_run = descendant
            .ancestors()
            .any(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "rPh");
        if !in_phonetic_run {
            text.push_str(descendant.text().unwrap_or(""));
        }
    }
    text
}

fn parse_sheet_xml(xml: &str, shared: &[String]) -> XmlResult<Vec<Vec<String>>> {
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| format!("invalid worksheet XML: {error}"))?;
    let root = document.root_element();
    if root.tag_name().name() != "worksheet" {
        return Err("worksheet part is not a worksheet document".to_owned());
    }
    let sheet_data = root
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "sheetData")
        .ok_or_else(|| "worksheet has no sheetData".to_owned())?;
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut last_row = 0usize;
    for row in sheet_data
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "row")
    {
        let row_number = match row.attribute("r") {
            Some(value) => value
                .parse::<usize>()
                .map_err(|_| "invalid row number".to_owned())?,
            None => last_row + 1,
        };
        if row_number == 0 {
            return Err("row number must be at least 1".to_owned());
        }
        let row_index = row_number - 1;
        if records.len() <= row_index {
            records.resize(row_index + 1, Vec::new());
        }
        last_row = row_number;
        let mut next_column = 0usize;
        for cell in row
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "c")
        {
            let column = match cell.attribute("r") {
                Some(reference) => column_index(reference)?,
                None => next_column,
            };
            next_column = column + 1;
            let value = cell_value(cell, shared)?;
            let record = &mut records[row_index];
            if record.len() <= column {
                record.resize(column + 1, String::new());
            }
            record[column] = value;
        }
    }
    Ok(records)
}

fn column_index(reference: &str) -> XmlResult<usize> {
    let letters: String = reference
        .chars()
        .take_while(|character| character.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() {
        return Err(format!("invalid cell reference {reference:?}"));
    }
    let mut index = 0usize;
    for letter in letters.bytes() {
        index = index * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1;
    }
    Ok(index - 1)
}

fn cell_value(cell: Node<'_, '_>, shared: &[String]) -> XmlResult<String> {
    let kind = cell.attribute("t").unwrap_or("n");
    if kind == "inlineStr" {
        let inline = cell
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "is")
            .ok_or_else(|| "inline string cell has no is element".to_owned())?;
        return Ok(collect_plain_text(inline));
    }
    let value = cell
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "v")
        .and_then(|node| node.text());
    let formula = cell
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "f")
        .and_then(|node| node.text());
    match kind {
        "s" => {
            let index = value
                .ok_or_else(|| "shared string cell has no value".to_owned())?
                .trim()
                .parse::<usize>()
                .map_err(|_| "invalid shared string index".to_owned())?;
            shared
                .get(index)
                .cloned()
                .ok_or_else(|| format!("shared string index {index} is out of range"))
        }
        "b" => Ok(match value {
            Some("1") => "TRUE".to_owned(),
            Some("0") => "FALSE".to_owned(),
            Some(other) => other.to_owned(),
            None => String::new(),
        }),
        _ => Ok(if let Some(value) = value {
            value.to_owned()
        } else if let Some(formula) = formula {
            format!("={formula}")
        } else {
            String::new()
        }),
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
    String::from_utf8(bytes).expect("grid cells are valid UTF-8")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::archive::tests::make_zip;

    const WORKBOOK: &str = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    const RELATIONSHIPS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    const SHARED: &str = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2"><si><t>Name</t></si><si><r><t>Gr</t></r><r><t>ace</t></r></si></sst>"#;
    const SHEET: &str = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>id</t></is></c><c r="B1" t="s"><v>0</v></c></row><row r="2"><c r="A2"><v>42</v></c><c r="D2" t="s"><v>1</v></c></row><row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" t="str"><f>1+1</f><v>two</v></c></row></sheetData></worksheet>"#;

    fn make_xlsx(sheet: &str, shared: Option<&str>) -> Vec<u8> {
        let mut parts = vec![
            ("xl/workbook.xml", WORKBOOK.as_bytes(), false),
            (
                "xl/_rels/workbook.xml.rels",
                RELATIONSHIPS.as_bytes(),
                false,
            ),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes(), true),
        ];
        if let Some(shared) = shared {
            parts.push(("xl/sharedStrings.xml", shared.as_bytes(), true));
        }
        make_zip(&parts)
    }

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("fcompare-xlsx-{}-{name}", std::process::id()))
    }

    #[test]
    fn reads_shared_inline_boolean_and_formula_values() {
        let records = parse_sheet_xml(SHEET, &parse_shared_strings(SHARED).unwrap()).unwrap();
        assert_eq!(
            records,
            vec![
                vec!["id".to_owned(), "Name".to_owned()],
                vec![
                    "42".to_owned(),
                    String::new(),
                    String::new(),
                    "Grace".to_owned()
                ],
                vec!["TRUE".to_owned(), "two".to_owned()],
            ]
        );
    }

    #[test]
    fn resolves_first_sheet_and_normalizes_relationship_targets() {
        assert_eq!(
            workbook_sheet_targets(WORKBOOK, RELATIONSHIPS).unwrap(),
            vec![("Data".to_owned(), "xl/worksheets/sheet1.xml".to_owned())]
        );
        assert_eq!(
            normalize_part_path("/xl/worksheets/sheet2.xml"),
            "xl/worksheets/sheet2.xml"
        );
        assert_eq!(
            normalize_part_path("../xl/worksheets/sheet2.xml"),
            "xl/worksheets/sheet2.xml"
        );
    }

    #[test]
    fn selects_worksheet_by_name_or_one_based_position() {
        let workbook = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="First" sheetId="1" r:id="rId1"/><sheet name="Second" sheetId="2" r:id="rId2"/><sheet name="Third" sheetId="3" r:id="rId3"/></sheets></workbook>"#;
        let relationships = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/></Relationships>"#;
        let sheet_xml = |value: &str| {
            format!(
                r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{value}</t></is></c></row></sheetData></worksheet>"#
            )
        };
        let first = sheet_xml("first");
        let second = sheet_xml("second");
        let third = sheet_xml("third");
        let path = temp_path("selector.xlsx");
        std::fs::write(
            &path,
            make_zip(&[
                ("xl/workbook.xml", workbook.as_bytes(), false),
                (
                    "xl/_rels/workbook.xml.rels",
                    relationships.as_bytes(),
                    false,
                ),
                ("xl/worksheets/sheet1.xml", first.as_bytes(), true),
                ("xl/worksheets/sheet2.xml", second.as_bytes(), true),
                ("xl/worksheets/sheet3.xml", third.as_bytes(), true),
            ]),
        )
        .unwrap();

        assert_eq!(read_xlsx_first_sheet(&path).unwrap().name, "First");
        let by_name = read_xlsx_sheet(&path, " SECOND ").unwrap();
        assert_eq!(by_name.name, "Second");
        assert_eq!(by_name.records, vec![vec!["second".to_owned()]]);
        let by_position = read_xlsx_sheet(&path, "3").unwrap();
        assert_eq!(by_position.name, "Third");
        assert_eq!(by_position.records, vec![vec!["third".to_owned()]]);
        let missing = read_xlsx_sheet(&path, "Missing").unwrap_err().to_string();
        assert!(missing.contains("no worksheet named \"Missing\""));
        assert!(missing.contains("available sheets: First, Second, Third"));
        let out_of_range = read_xlsx_sheet(&path, "9").unwrap_err().to_string();
        assert!(out_of_range.contains("worksheet position 9 is out of range"));
        assert!(
            read_xlsx_sheet(&path, "0")
                .unwrap_err()
                .to_string()
                .contains("one-based")
        );

        let selected = TableCompareOptions {
            xlsx_sheet: "Second".to_owned(),
            ..TableCompareOptions::default()
        };
        let comparison = compare_xlsx_files(&path, &path, &selected).unwrap();
        assert!(comparison.is_identical());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn compares_xlsx_grids_with_selected_columns() {
        let left_xml = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>id</t></is></c><c r="B1" t="inlineStr"><is><t>score</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>90</v></c></row></sheetData></worksheet>"#;
        let right_xml = left_xml.replace("<v>90</v>", "<v>92</v>");
        let left = temp_path("left.xlsx");
        let right = temp_path("right.xlsx");
        std::fs::write(&left, make_xlsx(left_xml, None)).unwrap();
        std::fs::write(&right, make_xlsx(&right_xml, None)).unwrap();
        let all_columns = TableCompareOptions::default();
        let result = compare_xlsx_files(&left, &right, &all_columns).unwrap();
        assert!(!result.is_identical());
        assert_eq!(result.rows[0].changed_columns, vec![1]);
        let id_only = TableCompareOptions {
            compare_columns: vec![0],
            ..TableCompareOptions::default()
        };
        assert!(
            compare_xlsx_files(&left, &right, &id_only)
                .unwrap()
                .is_identical()
        );
        let _ = std::fs::remove_file(left);
        let _ = std::fs::remove_file(right);
    }
}
