//! Binary / hex comparison with edit-aware alignment.
//!
//! Unlike a plain `memcmp`, bytes are aligned with Myers' diff algorithm, so an
//! insertion in the middle of a file only highlights the inserted bytes instead of
//! painting the rest of the file as changed.

use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffOp, capture_diff_slices};
use std::ops::Deref;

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

/// Up to 16 bytes stored inline in a [`HexRow`], avoiding one heap allocation per window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexBytes {
    bytes: [u8; HEX_ROW_BYTES],
    len: u8,
}

impl Default for HexBytes {
    fn default() -> Self {
        Self::new()
    }
}

impl HexBytes {
    pub const fn new() -> Self {
        Self {
            bytes: [0; HEX_ROW_BYTES],
            len: 0,
        }
    }

    /// Copies up to [`HEX_ROW_BYTES`] bytes into inline storage.
    pub fn from_slice(slice: &[u8]) -> Self {
        let mut bytes = [0; HEX_ROW_BYTES];
        let len = slice.len().min(HEX_ROW_BYTES);
        bytes[..len].copy_from_slice(&slice[..len]);
        Self {
            bytes,
            len: len as u8,
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Deref for HexBytes {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl AsRef<[u8]> for HexBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

/// One aligned pair of 16-byte windows.
///
/// Bytes and changed-bit masks are stored inline: a 16 MiB comparison keeps
/// roughly a million rows without millions of small heap allocations.
#[derive(Clone, Debug)]
pub struct HexRow {
    /// Byte offset of `left[0]` in the left input (or the current offset if empty).
    pub left_offset: usize,
    /// Byte offset of `right[0]` in the right input.
    pub right_offset: usize,
    pub left: HexBytes,
    pub right: HexBytes,
    pub kind: RowKind,
    left_changed: u16,
    right_changed: u16,
}

impl HexRow {
    pub fn left_mask(&self) -> u16 {
        self.left_changed
    }

    pub fn right_mask(&self) -> u16 {
        self.right_changed
    }

    /// Whether byte `index` of the left window is highlighted as changed.
    pub fn left_byte_changed(&self, index: usize) -> bool {
        index < self.left.len() && (self.left_changed & (1_u16 << index)) != 0
    }

    /// Whether byte `index` of the right window is highlighted as changed.
    pub fn right_byte_changed(&self, index: usize) -> bool {
        index < self.right.len() && (self.right_changed & (1_u16 << index)) != 0
    }
}

fn low_mask(count: usize) -> u16 {
    if count >= HEX_ROW_BYTES {
        u16::MAX
    } else {
        (1_u16 << count) - 1
    }
}

fn push_row(
    rows: &mut Vec<HexRow>,
    left_offset: usize,
    right_offset: usize,
    left: &[u8],
    right: &[u8],
    kind: RowKind,
) {
    let (left_changed, right_changed) = if kind == RowKind::Equal {
        (0, 0)
    } else {
        (low_mask(left.len()), low_mask(right.len()))
    };
    rows.push(HexRow {
        left_offset,
        right_offset,
        left: HexBytes::from_slice(left),
        right: HexBytes::from_slice(right),
        kind,
        left_changed,
        right_changed,
    });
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
        push_row(
            rows,
            old_index + offset,
            new_index + offset,
            &left[old_index + offset..old_index + offset + count],
            &right[new_index + offset..new_index + offset + count],
            RowKind::Equal,
        );
        offset += count;
    }
}

/// Inputs at least this large may avoid the general-purpose Myers preflight
/// index, which is memory-hungry for large byte slices.
const SPARSE_MYERS_MIN_TOTAL: usize = 64 * 1024;
/// Maximum edit distance handled by the compact trace. Dense or heavily
/// divergent inputs beyond this threshold fall back to the previous algorithm.
const SPARSE_MYERS_MAX_D: usize = 1024;

enum RawEdit {
    Equal {
        old_index: usize,
        new_index: usize,
        len: usize,
    },
    Delete {
        old_index: usize,
        new_index: usize,
    },
    Insert {
        old_index: usize,
        new_index: usize,
    },
}

/// Myers shortest-edit-script search with a bounded diagonal trace.
///
/// The trace keeps one full `2 * max_d + 1` diagonal row per edit depth, so
/// memory is `O(max_d^2)` instead of keeping large prefix/suffix tables and
/// hash maps proportional to file size. Sparse edits (as in large firmware or
/// archive payload comparisons) finish at small `d`; if `d` exceeds `max_d`
/// the caller falls back to `similar`'s regular Myers implementation.
fn sparse_myers_ops(old: &[u8], new: &[u8], max_d: usize) -> Option<Vec<DiffOp>> {
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let old_tail = &old[prefix..];
    let new_tail = &new[prefix..];
    let suffix = old_tail
        .iter()
        .rev()
        .zip(new_tail.iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let left = &old_tail[..old_tail.len() - suffix];
    let right = &new_tail[..new_tail.len() - suffix];

    let mut ops = Vec::new();
    if prefix > 0 {
        ops.push(DiffOp::Equal {
            old_index: 0,
            new_index: 0,
            len: prefix,
        });
    }
    if !left.is_empty() || !right.is_empty() {
        let middle = if left.is_empty() {
            vec![DiffOp::Insert {
                old_index: prefix,
                new_index: prefix,
                new_len: right.len(),
            }]
        } else if right.is_empty() {
            vec![DiffOp::Delete {
                old_index: prefix,
                old_len: left.len(),
                new_index: prefix,
            }]
        } else {
            let raw = sparse_myers_middle(left, right, max_d)?;
            raw.into_iter()
                .map(|edit| match edit {
                    RawEdit::Equal {
                        old_index,
                        new_index,
                        len,
                    } => DiffOp::Equal {
                        old_index: prefix + old_index,
                        new_index: prefix + new_index,
                        len,
                    },
                    RawEdit::Delete {
                        old_index,
                        new_index,
                    } => DiffOp::Delete {
                        old_index: prefix + old_index,
                        old_len: 1,
                        new_index: prefix + new_index,
                    },
                    RawEdit::Insert {
                        old_index,
                        new_index,
                    } => DiffOp::Insert {
                        old_index: prefix + old_index,
                        new_index: prefix + new_index,
                        new_len: 1,
                    },
                })
                .collect::<Vec<_>>()
        };
        ops.extend(middle);
    }
    if suffix > 0 {
        ops.push(DiffOp::Equal {
            old_index: old.len() - suffix,
            new_index: new.len() - suffix,
            len: suffix,
        });
    }
    if ops.is_empty() {
        ops.push(DiffOp::Equal {
            old_index: 0,
            new_index: 0,
            len: old.len(),
        });
    }
    Some(compact_raw_ops(ops))
}

fn sparse_myers_middle(old: &[u8], new: &[u8], max_d: usize) -> Option<Vec<RawEdit>> {
    let n = old.len();
    let m = new.len();
    let width = max_d * 2 + 1;
    let offset = max_d as isize;
    let mut v = vec![0_isize; width];
    let mut trace: Vec<Vec<isize>> = Vec::with_capacity(max_d.min(n + m) + 1);

    for d in 0..=max_d {
        trace.push(v.clone());
        let depth = d as isize;
        let mut k = -depth;
        while k <= depth {
            let index = (k + offset) as usize;
            let mut x = if k == -depth || (k != depth && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut y = x - k;
            while x >= 0
                && y >= 0
                && (x as usize) < n
                && (y as usize) < m
                && old[x as usize] == new[y as usize]
            {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x as usize >= n && y as usize >= m {
                return Some(backtrack_sparse(old, new, &trace, d, max_d));
            }
            k += 2;
        }
    }
    None
}

fn backtrack_sparse(
    old: &[u8],
    new: &[u8],
    trace: &[Vec<isize>],
    found_d: usize,
    max_d: usize,
) -> Vec<RawEdit> {
    let offset = max_d as isize;
    let mut x = old.len() as isize;
    let mut y = new.len() as isize;
    let mut reversed = Vec::new();
    for d in (0..=found_d).rev() {
        let depth = d as isize;
        let v = &trace[d];
        let (prev_x, prev_y) = if d == 0 {
            (0, 0)
        } else {
            let k = x - y;
            let prev_k = if k == -depth
                || (k != depth && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize])
            {
                k + 1
            } else {
                k - 1
            };
            let prev_x = v[(prev_k + offset) as usize];
            (prev_x, prev_x - prev_k)
        };
        let snake_end_x = x;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
        }
        debug_assert!(x >= prev_x && y >= prev_y);
        let snake_len = (snake_end_x - x) as usize;
        if snake_len > 0 {
            reversed.push(RawEdit::Equal {
                old_index: x as usize,
                new_index: y as usize,
                len: snake_len,
            });
        }
        if d > 0 {
            if x == prev_x {
                debug_assert_eq!(y, prev_y + 1);
                reversed.push(RawEdit::Insert {
                    old_index: x as usize,
                    new_index: (y - 1) as usize,
                });
                y -= 1;
            } else {
                debug_assert_eq!(x, prev_x + 1);
                debug_assert_eq!(y, prev_y);
                reversed.push(RawEdit::Delete {
                    old_index: (x - 1) as usize,
                    new_index: y as usize,
                });
                x -= 1;
            }
        }
        debug_assert_eq!((x, y), (prev_x, prev_y));
        debug_assert!(x >= 0 && y >= 0);
    }
    debug_assert_eq!((x, y), (0, 0));
    reversed.reverse();
    reversed
}

/// Compacts adjacent single-byte edits into the same `Equal`/`Delete`/`Insert`/
/// `Replace` shape produced by `similar`, so row construction stays identical.
fn compact_raw_ops(raw: Vec<DiffOp>) -> Vec<DiffOp> {
    let mut out: Vec<DiffOp> = Vec::new();
    let mut old_start: Option<usize> = None;
    let mut new_start: Option<usize> = None;
    let mut old_len = 0_usize;
    let mut new_len = 0_usize;
    for op in raw {
        match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                if old_len > 0 || new_len > 0 {
                    out.push(replace_or_edit(
                        old_start.take().unwrap_or(old_index),
                        old_len,
                        new_start.take().unwrap_or(new_index),
                        new_len,
                    ));
                    old_len = 0;
                    new_len = 0;
                }
                out.push(DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                });
            }
            DiffOp::Delete {
                old_index,
                old_len: len,
                new_index,
            } => {
                if old_start.is_none() {
                    old_start = Some(old_index);
                }
                if new_start.is_none() {
                    new_start = Some(new_index);
                }
                old_len += len;
            }
            DiffOp::Insert {
                old_index,
                new_index,
                new_len: len,
            } => {
                if old_start.is_none() {
                    old_start = Some(old_index);
                }
                if new_start.is_none() {
                    new_start = Some(new_index);
                }
                new_len += len;
            }
            DiffOp::Replace {
                old_index,
                old_len: deleted,
                new_index,
                new_len: inserted,
            } => {
                if old_start.is_none() {
                    old_start = Some(old_index);
                }
                if new_start.is_none() {
                    new_start = Some(new_index);
                }
                old_len += deleted;
                new_len += inserted;
            }
        }
    }
    if old_len > 0 || new_len > 0 {
        out.push(replace_or_edit(
            old_start.unwrap_or(0),
            old_len,
            new_start.unwrap_or(0),
            new_len,
        ));
    }
    out
}

fn replace_or_edit(old_index: usize, old_len: usize, new_index: usize, new_len: usize) -> DiffOp {
    if old_len > 0 && new_len > 0 {
        DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        }
    } else if old_len > 0 {
        DiffOp::Delete {
            old_index,
            old_len,
            new_index,
        }
    } else {
        DiffOp::Insert {
            old_index,
            new_index,
            new_len,
        }
    }
}

fn diff_ops_for_hex(left: &[u8], right: &[u8]) -> Vec<DiffOp> {
    if left.len() + right.len() < SPARSE_MYERS_MIN_TOTAL {
        return capture_diff_slices(Algorithm::Myers, left, right);
    }
    sparse_myers_ops(left, right, SPARSE_MYERS_MAX_D)
        .unwrap_or_else(|| capture_diff_slices(Algorithm::Myers, left, right))
}

/// Compares two byte slices.
pub fn compare_bytes(left: &[u8], right: &[u8]) -> HexComparison {
    let ops = diff_ops_for_hex(left, right);
    let estimated_rows: usize = ops
        .iter()
        .map(|op| match op {
            DiffOp::Equal { len, .. } => len.div_ceil(HEX_ROW_BYTES),
            DiffOp::Delete { old_len, .. } => old_len.div_ceil(HEX_ROW_BYTES),
            DiffOp::Insert { new_len, .. } => new_len.div_ceil(HEX_ROW_BYTES),
            DiffOp::Replace {
                old_len, new_len, ..
            } => old_len.max(new_len).div_ceil(HEX_ROW_BYTES),
        })
        .sum();
    let mut rows: Vec<HexRow> = Vec::with_capacity(estimated_rows.max(1));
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
                    push_row(
                        &mut rows,
                        old_index + offset,
                        new_index,
                        &left[old_index + offset..old_index + offset + count],
                        &[],
                        RowKind::LeftOnly,
                    );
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
                    push_row(
                        &mut rows,
                        old_index,
                        new_index + offset,
                        &[],
                        &right[new_index + offset..new_index + offset + count],
                        RowKind::RightOnly,
                    );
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
                    push_row(
                        &mut rows,
                        old_index + offset,
                        new_index + offset,
                        &left[old_index + offset..old_index + offset + left_count],
                        &right[new_index + offset..new_index + offset + right_count],
                        RowKind::Changed,
                    );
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
        assert_eq!(inserted.right.as_slice(), b"brave ");
        assert_eq!(inserted.right_mask(), 0b11_1111);
        assert!(inserted.right_byte_changed(5));
        assert!(!inserted.right_byte_changed(6));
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
        assert_eq!(changed.left.as_slice(), b"cd");
        assert_eq!(changed.right.as_slice(), b"XY");
        assert_eq!(changed.left_mask(), 0b11);
        assert_eq!(changed.right_mask(), 0b11);
        assert!(changed.left_byte_changed(0));
        assert!(changed.right_byte_changed(1));
        assert!(!changed.left_byte_changed(2));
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
    fn compact_row_masks_follow_window_lengths() {
        let result = compare_bytes(&[0_u8; 16], &[1_u8; 16]);
        assert_eq!(result.rows.len(), 1);
        let changed = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .expect("full differing window");
        assert_eq!(changed.left.len(), 16);
        assert_eq!(changed.right.len(), 16);
        assert_eq!(changed.left_mask(), u16::MAX);
        assert_eq!(changed.right_mask(), u16::MAX);
        assert!(changed.left_byte_changed(15));
        assert!(changed.right_byte_changed(15));

        let inserted = compare_bytes(&[], b"x");
        let inserted = inserted
            .rows
            .iter()
            .find(|row| row.kind == RowKind::RightOnly)
            .expect("single inserted byte");
        assert_eq!(inserted.right_mask(), 0b1);
        assert!(inserted.right_byte_changed(0));
        assert!(!inserted.right_byte_changed(1));
        assert!(!inserted.left_byte_changed(0));

        let equal = compare_bytes(&[0_u8; 20], &[0_u8; 20]);
        assert_eq!(equal.rows.len(), 2);
        assert_eq!(equal.rows[0].left.len(), 16);
        assert_eq!(equal.rows[0].left_mask(), 0);
        assert_eq!(equal.rows[1].left.len(), 4);
        assert_eq!(equal.rows[1].right_mask(), 0);
        assert!(std::mem::size_of::<HexRow>() <= 64);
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

    fn deterministic_bytes(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn large_sparse_inputs_keep_complete_alignment() {
        let left = deterministic_bytes(140_000, 0x9e37_79b9);
        let mut right = left.clone();
        for (offset, value) in [(4_000, 0x11), (61_000, 0x22), (139_000, 0x33)] {
            right[offset] = value;
        }
        right.splice(70_000..70_000, [0xaa_u8; 19]);
        right.drain(25_000..25_007);

        let result = compare_bytes(&left, &right);
        let rebuilt_left: Vec<u8> = result
            .rows
            .iter()
            .flat_map(|row| row.left.iter().copied())
            .collect();
        let rebuilt_right: Vec<u8> = result
            .rows
            .iter()
            .flat_map(|row| row.right.iter().copied())
            .collect();
        assert_eq!(rebuilt_left, left);
        assert_eq!(rebuilt_right, right);
        assert_eq!(result.stats.left_bytes, left.len());
        assert_eq!(result.stats.right_bytes, right.len());
        assert_eq!(result.stats.inserted_bytes, 19);
        assert_eq!(result.stats.deleted_bytes, 7);
        assert_eq!(result.stats.replaced_left_bytes, 3);
        assert_eq!(result.stats.replaced_right_bytes, 3);
        assert!(result.stats.hunks >= 5);
        for row in &result.rows {
            if row.kind == RowKind::Equal {
                assert_eq!(row.left.as_slice(), row.right.as_slice());
                assert_eq!(row.left_mask(), 0);
                assert_eq!(row.right_mask(), 0);
            } else {
                assert_eq!(row.left_mask(), low_mask(row.left.len()));
                assert_eq!(row.right_mask(), low_mask(row.right.len()));
            }
        }
    }

    #[test]
    fn large_identical_inputs_stay_a_single_equal_run() {
        let left = deterministic_bytes(100_000, 7);
        let result = compare_bytes(&left, &left);
        assert!(result.is_identical());
        assert_eq!(result.stats.equal_bytes, left.len());
        assert_eq!(result.hunks.len(), 0);
        assert_eq!(result.rows.len(), left.len().div_ceil(HEX_ROW_BYTES));
        assert!(result.rows.iter().all(|row| row.kind == RowKind::Equal));
    }

    #[test]
    fn sparse_myers_reports_none_beyond_depth_bound() {
        let left = vec![0_u8; 32];
        let right = vec![1_u8; 32];
        assert!(sparse_myers_ops(&left, &right, 2).is_none());
    }

    fn assert_sparse_coverage(left: &[u8], right: &[u8]) {
        let ops = sparse_myers_ops(left, right, 128).expect("small inputs fit the trace bound");
        let mut old_pos = 0_usize;
        let mut new_pos = 0_usize;
        for op in ops {
            match op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    assert_eq!((old_index, new_index), (old_pos, new_pos));
                    assert_eq!(
                        &left[old_index..old_index + len],
                        &right[new_index..new_index + len]
                    );
                    old_pos += len;
                    new_pos += len;
                }
                DiffOp::Delete {
                    old_index,
                    old_len,
                    new_index,
                } => {
                    assert_eq!((old_index, new_index), (old_pos, new_pos));
                    old_pos += old_len;
                }
                DiffOp::Insert {
                    old_index,
                    new_index,
                    new_len,
                } => {
                    assert_eq!((old_index, new_index), (old_pos, new_pos));
                    new_pos += new_len;
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    assert_eq!((old_index, new_index), (old_pos, new_pos));
                    old_pos += old_len;
                    new_pos += new_len;
                }
            }
            assert!(old_pos <= left.len());
            assert!(new_pos <= right.len());
        }
        assert_eq!((old_pos, new_pos), (left.len(), right.len()));
    }

    #[test]
    fn sparse_myers_covers_random_insert_delete_replace_paths() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..64 {
            let len = (next() as usize) % 48;
            let left: Vec<u8> = (0..len).map(|_| (next() as u8) % 8).collect();
            let mut right = left.clone();
            for _ in 0..4 {
                let action = next() % 3;
                let index = if right.is_empty() {
                    0
                } else {
                    (next() as usize) % right.len()
                };
                match action {
                    0 if !right.is_empty() => right[index] = (next() as u8) % 8,
                    1 => right.insert(index, (next() as u8) % 8),
                    _ if !right.is_empty() => {
                        right.remove(index);
                    }
                    _ => {}
                }
            }
            assert_sparse_coverage(&left, &right);
        }
        assert_sparse_coverage(&[], &[]);
        assert_sparse_coverage(&[1], &[]);
        assert_sparse_coverage(&[], &[1]);
    }
}
