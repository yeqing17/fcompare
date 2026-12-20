//! Binary / hex comparison with edit-aware alignment.
//!
//! Unlike a plain `memcmp`, bytes are aligned with Myers' diff algorithm, so an
//! insertion in the middle of a file only highlights the inserted bytes instead of
//! painting the rest of the file as changed.

use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffOp, capture_diff_slices};

use crate::error::{IoContext, Result};
use crate::text::RowKind;

/// Bytes displayed per side in one hex row.
pub const HEX_ROW_BYTES: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteDiffStats {
    pub left_bytes: usize,
    pub right_bytes: usize,
    pub equal_bytes: usize,
    pub inserted_bytes: usize,
    pub deleted_bytes: usize,
    pub replaced_left_bytes: usize,
    pub replaced_right_bytes: usize,
    /// Number of contiguous differing regions.
    pub hunks: usize,
}

impl ByteDiffStats {
    pub fn is_identical(&self) -> bool {
        self.inserted_bytes == 0
            && self.deleted_bytes == 0
            && self.replaced_left_bytes == 0
            && self.replaced_right_bytes == 0
    }

    pub fn differences(&self) -> usize {
        self.hunks
    }
}

/// One aligned pair of 16-byte windows.
#[derive(Clone, Debug)]
pub struct HexRow {
    /// Byte offset of `left[0]` in the left input (or the current offset if empty).
    pub left_offset: usize,
    /// Byte offset of `right[0]` in the right input.
    pub right_offset: usize,
    pub left: Vec<u8>,
    pub right: Vec<u8>,
    pub kind: RowKind,
    /// One flag per byte of `left`: true when the byte differs or is missing on the right.
    pub left_changed: Vec<bool>,
    /// One flag per byte of `right`: true when the byte differs or is missing on the left.
    pub right_changed: Vec<bool>,
}

impl HexRow {
    pub fn left_mask(&self) -> u16 {
        mask_of(&self.left_changed)
    }

    pub fn right_mask(&self) -> u16 {
        mask_of(&self.right_changed)
    }
}

fn mask_of(flags: &[bool]) -> u16 {
    flags
        .iter()
        .enumerate()
        .fold(0_u16, |mask, (index, &flag)| {
            if flag && index < 16 {
                mask | (1_u16 << index)
            } else {
                mask
            }
        })
}

/// A contiguous run of differing rows, used for next/previous navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexHunk {
    pub start: usize,
    pub end: usize,
    pub left_offset: usize,
    pub right_offset: usize,
}

impl HexHunk {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// Result of comparing two byte sequences.
#[derive(Clone, Debug)]
pub struct HexComparison {
    pub rows: Vec<HexRow>,
    pub hunks: Vec<HexHunk>,
    pub stats: ByteDiffStats,
}

impl HexComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.is_identical()
    }

    pub fn next_hunk_row(&self, row: Option<usize>) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let from = row.unwrap_or(0);
        self.hunks
            .iter()
            .find(|hunk| hunk.start > from)
            .or_else(|| self.hunks.first())
            .map(|hunk| hunk.start)
    }

    pub fn previous_hunk_row(&self, row: Option<usize>) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let from = row.unwrap_or(self.rows.len());
        self.hunks
            .iter()
            .rev()
            .find(|hunk| hunk.start < from)
            .or_else(|| self.hunks.last())
            .map(|hunk| hunk.start)
    }
}

fn equal_rows(
    rows: &mut Vec<HexRow>,
    left: &[u8],
    right: &[u8],
    old_index: usize,
    new_index: usize,
    len: usize,
) {
    let mut offset = 0_usize;
    while offset < len {
        let count = (len - offset).min(HEX_ROW_BYTES);
        rows.push(HexRow {
            left_offset: old_index + offset,
            right_offset: new_index + offset,
            left: left[old_index + offset..old_index + offset + count].to_vec(),
            right: right[new_index + offset..new_index + offset + count].to_vec(),
            kind: RowKind::Equal,
            left_changed: vec![false; count],
            right_changed: vec![false; count],
        });
        offset += count;
    }
}

/// Compares two byte slices.
pub fn compare_bytes(left: &[u8], right: &[u8]) -> HexComparison {
    let ops = capture_diff_slices(Algorithm::Myers, left, right);
    let mut rows: Vec<HexRow> = Vec::new();
    let mut hunks: Vec<HexHunk> = Vec::new();
    let mut stats = ByteDiffStats {
        left_bytes: left.len(),
        right_bytes: right.len(),
        ..ByteDiffStats::default()
    };

    for op in ops {
        match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                stats.equal_bytes += len;
                equal_rows(&mut rows, left, right, old_index, new_index, len);
            }
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                stats.deleted_bytes += old_len;
                let start = rows.len();
                let mut offset = 0_usize;
                while offset < old_len {
                    let count = (old_len - offset).min(HEX_ROW_BYTES);
                    rows.push(HexRow {
                        left_offset: old_index + offset,
                        right_offset: new_index,
                        left: left[old_index + offset..old_index + offset + count].to_vec(),
                        right: Vec::new(),
                        kind: RowKind::LeftOnly,
                        left_changed: vec![true; count],
                        right_changed: Vec::new(),
                    });
                    offset += count;
                }
                note_hunk(&mut hunks, &rows, start, old_index, new_index);
            }
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                stats.inserted_bytes += new_len;
                let start = rows.len();
                let mut offset = 0_usize;
                while offset < new_len {
                    let count = (new_len - offset).min(HEX_ROW_BYTES);
                    rows.push(HexRow {
                        left_offset: old_index,
                        right_offset: new_index + offset,
                        left: Vec::new(),
                        right: right[new_index + offset..new_index + offset + count].to_vec(),
                        kind: RowKind::RightOnly,
                        left_changed: Vec::new(),
                        right_changed: vec![true; count],
                    });
                    offset += count;
                }
                note_hunk(&mut hunks, &rows, start, old_index, new_index);
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                stats.replaced_left_bytes += old_len;
                stats.replaced_right_bytes += new_len;
                let start = rows.len();
                let max_len = old_len.max(new_len);
                let mut offset = 0_usize;
                while offset < max_len {
                    let left_count = old_len.saturating_sub(offset).min(HEX_ROW_BYTES);
                    let right_count = new_len.saturating_sub(offset).min(HEX_ROW_BYTES);
                    rows.push(HexRow {
                        left_offset: old_index + offset,
                        right_offset: new_index + offset,
                        left: left[old_index + offset..old_index + offset + left_count].to_vec(),
                        right: right[new_index + offset..new_index + offset + right_count].to_vec(),
                        kind: RowKind::Changed,
                        left_changed: vec![true; left_count],
                        right_changed: vec![true; right_count],
                    });
                    let remaining = max_len - offset;
                    offset += if remaining < HEX_ROW_BYTES {
                        remaining
                    } else {
                        HEX_ROW_BYTES
                    };
                }
                note_hunk(&mut hunks, &rows, start, old_index, new_index);
            }
        }
    }

    stats.hunks = hunks.len();
    HexComparison { rows, hunks, stats }
}

fn note_hunk(
    hunks: &mut Vec<HexHunk>,
    rows: &[HexRow],
    start: usize,
    left_offset: usize,
    right_offset: usize,
) {
    let end = rows.len();
    if end == start {
        return;
    }
    if let Some(last) = hunks.last_mut()
        && last.end == start
    {
        last.end = end;
        return;
    }
    hunks.push(HexHunk {
        start,
        end,
        left_offset,
        right_offset,
    });
}

/// Compares two files as raw bytes.
pub fn compare_hex_files(left: &std::path::Path, right: &std::path::Path) -> Result<HexComparison> {
    let left_bytes = std::fs::read(left).with_path(left)?;
    let right_bytes = std::fs::read(right).with_path(right)?;
    Ok(compare_bytes(&left_bytes, &right_bytes))
}

/// Formats bytes as lowercase hexadecimal separated by single spaces.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Formats bytes as a printable ASCII column; other bytes become a middle dot.
pub fn to_ascii(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| {
            if (0x20..=0x7e).contains(&byte) {
                byte as char
            } else {
                '·'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_bytes_are_one_equal_run() {
        let result = compare_bytes(b"hello world", b"hello world");
        assert!(result.is_identical());
        assert_eq!(result.stats.equal_bytes, 11);
        assert_eq!(result.rows.len(), 1);
        assert!(result.hunks.is_empty());
        assert_eq!(result.rows[0].kind, RowKind::Equal);
    }

    #[test]
    fn insertion_only_marks_inserted_bytes() {
        let result = compare_bytes(b"hello world", b"hello brave world");
        assert!(!result.is_identical());
        assert_eq!(result.stats.inserted_bytes, 6);
        assert_eq!(result.stats.deleted_bytes, 0);
        assert_eq!(result.hunks.len(), 1);
        let inserted = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::RightOnly)
            .unwrap();
        assert_eq!(inserted.right, b"brave ");
        assert_eq!(inserted.right_changed, vec![true; 6]);
        assert!(inserted.left.is_empty());
    }

    #[test]
    fn replacement_tracks_offsets_and_masks() {
        let result = compare_bytes(b"abcdef", b"abXYef");
        assert_eq!(result.stats.replaced_left_bytes, 2);
        assert_eq!(result.stats.replaced_right_bytes, 2);
        let changed = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .unwrap();
        assert_eq!(changed.left_offset, 2);
        assert_eq!(changed.right_offset, 2);
        assert_eq!(changed.left, b"cd");
        assert_eq!(changed.right, b"XY");
        assert_eq!(changed.left_mask(), 0b11);
        assert_eq!(changed.right_mask(), 0b11);
    }

    #[test]
    fn rows_are_split_at_sixteen_bytes() {
        let left: Vec<u8> = (0..40).collect();
        let right = left.clone();
        let result = compare_bytes(&left, &right);
        assert_eq!(result.rows.len(), 3);
        assert_eq!(result.rows[0].left.len(), 16);
        assert_eq!(result.rows[2].left.len(), 8);
        assert_eq!(result.rows[2].left_offset, 32);
        assert_eq!(result.rows[1].right_offset, 16);
    }

    #[test]
    fn deletion_and_append_align() {
        let result = compare_bytes(b"abcdef", b"abefZZ");
        assert_eq!(result.stats.deleted_bytes, 2);
        assert_eq!(result.stats.inserted_bytes, 2);
        assert!(!result.hunks.is_empty());
        assert_eq!(result.next_hunk_row(None), Some(result.hunks[0].start));
    }

    #[test]
    fn hex_and_ascii_helpers() {
        assert_eq!(to_hex(&[0, 0xab, 0xff]), "00 ab ff");
        assert_eq!(to_ascii(b"A\x00z"), "A·z");
    }
}
