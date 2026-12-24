//! Read-only ZIP archive listing and comparison.
//!
//! The desktop app and CLI use the same reader. It understands the central
//! directory, ordinary stored/deflated entries, UTF-8 entry names, and the
//! common ZIP64 size/offset fields. Listing, comparisons and previews never
//! write to disk; only an explicit [`extract_archive_entry`] call does, to a
//! caller-chosen destination after the entry has passed inflate/CRC checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;

/// Default maximum number of ZIP entries (including implicit folders) that
/// [`extract_archive_all`] and [`extract_archive_all_with_limits`] accept.
pub const ARCHIVE_DEFAULT_MAX_ENTRIES: usize = 10_000;
/// Default maximum uncompressed size of one entry read or extracted by the
/// bounded archive helpers (256 MiB).
pub const ARCHIVE_DEFAULT_MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
/// Default maximum total uncompressed size written by a full-archive
/// extraction (1 GiB).
pub const ARCHIVE_DEFAULT_MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// Default maximum expansion ratio for deflated entries (uncompressed bytes
/// per compressed byte). Set an [`ArchiveExtractLimits`] field to `0` to
/// disable only the ratio check while keeping the size limits.
pub const ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO: u64 = 1_000;

fn corrupt(message: impl Into<String>) -> Error {
    Error::Message(format!("invalid ZIP archive: {}", message.into()))
}

fn u16_at(data: &[u8], at: usize) -> Result<u16> {
    let end = at
        .checked_add(2)
        .ok_or_else(|| corrupt("archive offset is too large"))?;
    let bytes = data
        .get(at..end)
        .ok_or_else(|| corrupt("unexpected end of central directory"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let end = at
        .checked_add(4)
        .ok_or_else(|| corrupt("archive offset is too large"))?;
    let bytes = data
        .get(at..end)
        .ok_or_else(|| corrupt("unexpected end of central directory"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn u64_at(data: &[u8], at: usize) -> Result<u64> {
    let end = at
        .checked_add(8)
        .ok_or_else(|| corrupt("archive offset is too large"))?;
    let bytes = data
        .get(at..end)
        .ok_or_else(|| corrupt("unexpected end of ZIP64 field"))?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

/// One ZIP entry as shown by the archive viewer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    /// Forward-slash path. Directory entries end with `/`.
    pub path: String,
    pub is_dir: bool,
    /// ZIP compression method: 0 = stored, 8 = deflated.
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub encrypted: bool,
    /// Offset of the local file header in the archive.
    pub local_header_offset: u64,
}

/// How two archive entries compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveEntryKind {
    Identical,
    Different,
    LeftOnly,
    RightOnly,
}

impl ArchiveEntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Identical => "identical",
            Self::Different => "different",
            Self::LeftOnly => "left only",
            Self::RightOnly => "right only",
        }
    }

    pub fn marker(self) -> &'static str {
        match self {
            Self::Identical => "=",
            Self::Different => "≠",
            Self::LeftOnly => "←",
            Self::RightOnly => "→",
        }
    }

    pub fn is_difference(self) -> bool {
        self != Self::Identical
    }
}

/// One aligned archive path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveComparisonEntry {
    pub path: String,
    pub kind: ArchiveEntryKind,
    pub left: Option<ArchiveEntry>,
    pub right: Option<ArchiveEntry>,
}

/// Aggregate counters for an archive comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveStats {
    pub left_entries: usize,
    pub right_entries: usize,
    pub identical: usize,
    pub different: usize,
    pub left_only: usize,
    pub right_only: usize,
}

impl ArchiveStats {
    pub fn differences(&self) -> usize {
        self.different + self.left_only + self.right_only
    }
}

/// Comparison of two ZIP archives by relative path and entry metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveComparison {
    pub left_archive: PathBuf,
    pub right_archive: PathBuf,
    pub entries: Vec<ArchiveComparisonEntry>,
    pub stats: ArchiveStats,
}

impl ArchiveComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.differences() == 0
    }
}

fn find_eocd(data: &[u8]) -> Option<usize> {
    let minimum = data.len().saturating_sub(22 + u16::MAX as usize);
    let maximum = data.len().checked_sub(22)?;
    for pos in (minimum..=maximum).rev() {
        if data.get(pos..pos + 4) != Some(&EOCD_SIGNATURE.to_le_bytes()) {
            continue;
        }
        let comment = u16::from_le_bytes([data[pos + 20], data[pos + 21]]) as usize;
        if pos + 22 + comment == data.len() {
            return Some(pos);
        }
    }
    None
}

fn decode_name(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(name) => name.to_owned(),
        Err(_) => {
            // The ZIP specification falls back to CP437 for names without the
            // UTF-8 flag. Keep ASCII intact and use U+FFFD for non-ASCII bytes;
            // names are display keys only and are never used as disk paths.
            let mut name = String::with_capacity(bytes.len());
            for &byte in bytes {
                if byte.is_ascii() {
                    name.push(byte as char);
                } else {
                    name.push('\u{fffd}');
                }
            }
            name
        }
    }
}

fn normalize_name(name: &str) -> String {
    let mut name = name.replace('\\', "/");
    while let Some(stripped) = name.strip_prefix("./") {
        name = stripped.to_owned();
    }
    // Keep leading slashes: they make an absolute/UNC path visible to the
    // extraction safety check instead of silently turning it into a relative
    // path inside the destination folder.
    name
}

fn zip64_extra(extra: &[u8], mut values: Zip64Need) -> Result<(u64, u64, u64)> {
    let mut cursor = 0usize;
    while cursor + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[cursor], extra[cursor + 1]]);
        let size = u16::from_le_bytes([extra[cursor + 2], extra[cursor + 3]]) as usize;
        let start = cursor + 4;
        let end = start
            .checked_add(size)
            .filter(|end| *end <= extra.len())
            .ok_or_else(|| corrupt("truncated extra field"))?;
        if id == 0x0001 {
            let block = &extra[start..end];
            let mut at = 0usize;
            if values.uncompressed {
                values.uncompressed_size = Some(u64_at(block, at)?);
                at += 8;
            }
            if values.compressed {
                values.compressed_size = Some(u64_at(block, at)?);
                at += 8;
            }
            if values.offset {
                values.local_header_offset = Some(u64_at(block, at)?);
                at += 8;
            }
            if at > block.len() {
                return Err(corrupt("truncated ZIP64 extra field"));
            }
            return Ok((
                values.uncompressed_size.unwrap_or(0),
                values.compressed_size.unwrap_or(0),
                values.local_header_offset.unwrap_or(0),
            ));
        }
        cursor = end;
    }
    Err(corrupt("ZIP64 entry is missing its size extra field"))
}

#[derive(Default)]
struct Zip64Need {
    uncompressed: bool,
    compressed: bool,
    offset: bool,
    uncompressed_size: Option<u64>,
    compressed_size: Option<u64>,
    local_header_offset: Option<u64>,
}

/// Parse the central directory of a ZIP archive.
pub fn parse_zip(data: &[u8]) -> Result<Vec<ArchiveEntry>> {
    let eocd = find_eocd(data).ok_or_else(|| corrupt("end of central directory not found"))?;
    if u16_at(data, eocd + 4)? != 0 || u16_at(data, eocd + 6)? != 0 {
        return Err(corrupt("multi-disk archives are not supported"));
    }
    let entries_on_disk = u16_at(data, eocd + 8)? as u64;
    let mut total_entries = u16_at(data, eocd + 10)? as u64;
    let mut central_size = u32_at(data, eocd + 12)? as u64;
    let mut central_offset = u32_at(data, eocd + 16)? as u64;
    if entries_on_disk != total_entries {
        return Err(corrupt("multi-disk archives are not supported"));
    }
    if total_entries == 0xffff || central_size == 0xffff_ffff || central_offset == 0xffff_ffff {
        let locator = eocd
            .checked_sub(20)
            .ok_or_else(|| corrupt("missing ZIP64 locator"))?;
        if u32_at(data, locator)? != ZIP64_LOCATOR_SIGNATURE {
            return Err(corrupt("missing ZIP64 locator"));
        }
        let zip64_offset = usize::try_from(u64_at(data, locator + 8)?)
            .map_err(|_| corrupt("ZIP64 offset is too large"))?;
        if u32_at(data, zip64_offset)? != ZIP64_EOCD_SIGNATURE {
            return Err(corrupt("missing ZIP64 end of central directory"));
        }
        total_entries = u64_at(data, zip64_offset + 32)?;
        central_size = u64_at(data, zip64_offset + 40)?;
        central_offset = u64_at(data, zip64_offset + 48)?;
    }
    let central_start = usize::try_from(central_offset)
        .map_err(|_| corrupt("central directory offset is too large"))?;
    let central_len =
        usize::try_from(central_size).map_err(|_| corrupt("central directory is too large"))?;
    let central_end = central_start
        .checked_add(central_len)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| corrupt("central directory is outside the file"))?;
    let mut entries = BTreeMap::new();
    let mut at = central_start;
    for _ in 0..total_entries {
        if at + 46 > central_end {
            return Err(corrupt("truncated central directory entry"));
        }
        if u32_at(data, at)? != CENTRAL_SIGNATURE {
            return Err(corrupt(format!(
                "bad central directory signature at {at:#x}"
            )));
        }
        let flags = u16_at(data, at + 8)?;
        let method = u16_at(data, at + 10)?;
        let crc32 = u32_at(data, at + 16)?;
        let mut compressed_size = u32_at(data, at + 20)? as u64;
        let mut uncompressed_size = u32_at(data, at + 24)? as u64;
        let name_len = u16_at(data, at + 28)? as usize;
        let extra_len = u16_at(data, at + 30)? as usize;
        let comment_len = u16_at(data, at + 32)? as usize;
        if u16_at(data, at + 34)? != 0 {
            return Err(corrupt("multi-disk disks are not supported"));
        }
        let mut local_header_offset = u32_at(data, at + 42)? as u64;
        let name_start = at + 46;
        let name_end = name_start
            .checked_add(name_len)
            .filter(|end| *end <= central_end)
            .ok_or_else(|| corrupt("entry name is outside the central directory"))?;
        let extra_end = name_end
            .checked_add(extra_len)
            .filter(|end| *end <= central_end)
            .ok_or_else(|| corrupt("entry extra field is outside the central directory"))?;
        let next = extra_end
            .checked_add(comment_len)
            .filter(|end| *end <= central_end)
            .ok_or_else(|| corrupt("entry comment is outside the central directory"))?;
        if uncompressed_size == 0xffff_ffff
            || compressed_size == 0xffff_ffff
            || local_header_offset == 0xffff_ffff
        {
            let need = Zip64Need {
                uncompressed: uncompressed_size == 0xffff_ffff,
                compressed: compressed_size == 0xffff_ffff,
                offset: local_header_offset == 0xffff_ffff,
                ..Zip64Need::default()
            };
            let (size, packed, offset) = zip64_extra(&data[name_end..extra_end], need)?;
            if uncompressed_size == 0xffff_ffff {
                uncompressed_size = size;
            }
            if compressed_size == 0xffff_ffff {
                compressed_size = packed;
            }
            if local_header_offset == 0xffff_ffff {
                local_header_offset = offset;
            }
        }
        let decoded = decode_name(&data[name_start..name_end]);
        let path = normalize_name(&decoded);
        if path.is_empty() {
            return Err(corrupt("entry with an empty name"));
        }
        let is_dir = path.ends_with('/');
        let entry = ArchiveEntry {
            path: path.clone(),
            is_dir,
            method,
            crc32,
            compressed_size,
            uncompressed_size,
            encrypted: flags & 0x0001 != 0,
            local_header_offset,
        };
        if entries.insert(path.clone(), entry).is_some() {
            return Err(corrupt(format!("duplicate entry name {path:?}")));
        }
        at = next;
    }

    let mut implicit = BTreeSet::new();
    for path in entries.keys() {
        let mut cursor = path.trim_end_matches('/');
        while let Some(slash) = cursor.rfind('/') {
            cursor = &cursor[..slash];
            if cursor.is_empty() {
                break;
            }
            implicit.insert(format!("{cursor}/"));
        }
    }
    for directory in implicit {
        entries.entry(directory.clone()).or_insert(ArchiveEntry {
            path: directory,
            is_dir: true,
            method: METHOD_STORED,
            crc32: 0,
            compressed_size: 0,
            uncompressed_size: 0,
            encrypted: false,
            local_header_offset: 0,
        });
    }
    Ok(entries.into_values().collect())
}

/// List every file and directory in a ZIP archive, read from disk.
pub fn list_archive(path: &Path) -> Result<Vec<ArchiveEntry>> {
    let data = fs::read(path).with_path(path)?;
    parse_zip(&data).map_err(|error| Error::Message(format!("{}: {error}", path.display())))
}

/// Compare two ZIP archives by entry name, directory/file shape, CRC32, and
/// uncompressed size. No archive is extracted and no data is written.
pub fn compare_archives(left: &Path, right: &Path) -> Result<ArchiveComparison> {
    let left_entries = list_archive(left)?;
    let right_entries = list_archive(right)?;
    Ok(compare_archive_entries(
        left,
        right,
        &left_entries,
        &right_entries,
    ))
}

fn compare_archive_entries(
    left_archive: &Path,
    right_archive: &Path,
    left_entries: &[ArchiveEntry],
    right_entries: &[ArchiveEntry],
) -> ArchiveComparison {
    let left_map: BTreeMap<&str, &ArchiveEntry> = left_entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let right_map: BTreeMap<&str, &ArchiveEntry> = right_entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut paths: BTreeSet<&str> = BTreeSet::new();
    paths.extend(left_map.keys().copied());
    paths.extend(right_map.keys().copied());
    let mut entries = Vec::with_capacity(paths.len());
    let mut stats = ArchiveStats {
        left_entries: left_entries.len(),
        right_entries: right_entries.len(),
        ..ArchiveStats::default()
    };
    for path in paths {
        let left = left_map.get(path).map(|entry| (*entry).clone());
        let right = right_map.get(path).map(|entry| (*entry).clone());
        let kind = match (&left, &right) {
            (Some(a), Some(b)) if a.is_dir && b.is_dir => ArchiveEntryKind::Identical,
            (Some(a), Some(b))
                if !a.is_dir
                    && !b.is_dir
                    && a.encrypted == b.encrypted
                    && a.crc32 == b.crc32
                    && a.uncompressed_size == b.uncompressed_size =>
            {
                ArchiveEntryKind::Identical
            }
            (Some(_), Some(_)) => ArchiveEntryKind::Different,
            (Some(_), None) => ArchiveEntryKind::LeftOnly,
            (None, Some(_)) => ArchiveEntryKind::RightOnly,
            (None, None) => unreachable!("the path came from one of the two maps"),
        };
        match kind {
            ArchiveEntryKind::Identical => stats.identical += 1,
            ArchiveEntryKind::Different => stats.different += 1,
            ArchiveEntryKind::LeftOnly => stats.left_only += 1,
            ArchiveEntryKind::RightOnly => stats.right_only += 1,
        }
        entries.push(ArchiveComparisonEntry {
            path: path.to_owned(),
            kind,
            left,
            right,
        });
    }
    ArchiveComparison {
        left_archive: left_archive.to_path_buf(),
        right_archive: right_archive.to_path_buf(),
        entries,
        stats,
    }
}

/// Read and verify one entry's bytes without extracting it to disk.
pub fn read_archive_entry(path: &Path, entry: &ArchiveEntry) -> Result<Vec<u8>> {
    read_archive_entry_with_limit(path, entry, ARCHIVE_DEFAULT_MAX_ENTRY_BYTES)
}

fn read_archive_entry_with_limit(
    path: &Path,
    entry: &ArchiveEntry,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let data = fs::read(path).with_path(path)?;
    read_archive_entry_bytes_with_limit(&data, entry, max_bytes)
        .map_err(|error| Error::Message(format!("{}: {error}", path.display())))
}

/// Write one verified archive entry to a caller-chosen destination file.
///
/// This is the only archive helper that writes to disk. Directories are
/// rejected and the complete entry is inflated and CRC32-checked by
/// [`read_archive_entry`] before the destination is touched, so a damaged
/// entry leaves no partial output behind. The caller is responsible for
/// asking the user where to save and for confirming any overwrite (the
/// desktop app uses the native Save dialog for that).
pub fn extract_archive_entry(
    path: &Path,
    entry: &ArchiveEntry,
    destination: &Path,
) -> Result<usize> {
    extract_archive_entry_with_limit(path, entry, destination, ARCHIVE_DEFAULT_MAX_ENTRY_BYTES)
}

fn extract_archive_entry_with_limit(
    path: &Path,
    entry: &ArchiveEntry,
    destination: &Path,
    max_entry_bytes: u64,
) -> Result<usize> {
    if entry.is_dir {
        return Err(Error::Message(format!(
            "archive entry {:?} is a directory and has no file content to extract",
            entry.path
        )));
    }
    let bytes = read_archive_entry_with_limit(path, entry, max_entry_bytes)?;
    if let Some(parent) = destination.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_path(parent)?;
    }
    fs::write(destination, &bytes).with_path(destination)?;
    Ok(bytes.len())
}

/// Counts returned after extracting every entry of one ZIP archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArchiveExtractAllOutcome {
    /// Number of regular-file entries written.
    pub files: usize,
    /// Number of directory entries (implicit parent directories included).
    pub directories: usize,
    /// Total uncompressed bytes written.
    pub bytes: u64,
}

/// Safety limits enforced before an archive can write any file during
/// [`extract_archive_all_with_limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveExtractLimits {
    /// Maximum number of entries including explicit and implicit folders.
    pub max_entries: usize,
    /// Maximum uncompressed size of any one extracted file.
    pub max_entry_bytes: u64,
    /// Maximum total uncompressed size of all extracted files.
    pub max_total_bytes: u64,
    /// Maximum `uncompressed_size / compressed_size` for deflated entries.
    /// Set to `0` to disable only this ratio check.
    pub max_compression_ratio: u64,
}

impl Default for ArchiveExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: ARCHIVE_DEFAULT_MAX_ENTRIES,
            max_entry_bytes: ARCHIVE_DEFAULT_MAX_ENTRY_BYTES,
            max_total_bytes: ARCHIVE_DEFAULT_MAX_TOTAL_BYTES,
            max_compression_ratio: ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO,
        }
    }
}

fn reserved_windows_device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end_matches([' ', '.']);
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let Some(number) = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
    else {
        return false;
    };
    matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
}

fn archive_relative_path(entry_path: &str) -> Option<PathBuf> {
    let trimmed = entry_path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let mut relative = PathBuf::new();
    for component in trimmed.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.contains(':')
            || component.ends_with('.')
            || component.ends_with(' ')
            || component
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '"' | '|' | '?' | '*'))
            || reserved_windows_device_name(component)
        {
            return None;
        }
        relative.push(component);
    }
    Some(relative)
}

fn entry_size_limit_error(entry: &ArchiveEntry, max_entry_bytes: u64) -> Error {
    Error::Message(format!(
        "archive entry {:?} needs {} uncompressed bytes, exceeding the per-entry limit of {} bytes",
        entry.path, entry.uncompressed_size, max_entry_bytes
    ))
}

/// Extract every file entry of a ZIP archive into an empty or new folder.
///
/// This uses [`ArchiveExtractLimits::default`]. All entry names, destination
/// collisions and expansion limits are validated before the destination is
/// created: absolute paths, drive prefixes, empty components, `..` components,
/// Windows-reserved device names and case-insensitive collisions are rejected.
/// The destination must be new, or an existing empty directory. Files are
/// individually inflated and CRC32-checked before their own destination is
/// written; directory entries are created as needed. A corrupted payload found
/// part-way through can still leave entries written before it in place, so
/// review the reported error before retrying.
pub fn extract_archive_all(path: &Path, destination: &Path) -> Result<ArchiveExtractAllOutcome> {
    extract_archive_all_with_limits(path, destination, ArchiveExtractLimits::default())
}

/// Extract every file entry of a ZIP archive with explicit safety limits.
///
/// Entry count, path safety, case-insensitive collisions, file-versus-folder
/// conflicts, encryption, compression method, per-entry size, total size and
/// deflated expansion ratio are all checked before anything is written. Each
/// entry read is also bounded to `limits.max_entry_bytes`, limiting memory use
/// when an archive lies about its declared size. The destination must be new
/// or an existing empty directory.
pub fn extract_archive_all_with_limits(
    path: &Path,
    destination: &Path,
    limits: ArchiveExtractLimits,
) -> Result<ArchiveExtractAllOutcome> {
    let entries = list_archive(path)?;
    if entries.len() > limits.max_entries {
        return Err(Error::Message(format!(
            "archive {} contains {} entries (including folders), exceeding the extraction limit of {} entries",
            path.display(),
            entries.len(),
            limits.max_entries
        )));
    }
    let mut planned = Vec::with_capacity(entries.len());
    for entry in &entries {
        let relative = archive_relative_path(&entry.path).ok_or_else(|| {
            Error::Message(format!(
                "refusing to extract archive entry {:?}: unsafe path",
                entry.path
            ))
        })?;
        planned.push((entry, relative));
    }
    let path_key = |relative: &Path| relative.to_string_lossy().replace('\\', "/").to_lowercase();
    let mut kinds: BTreeMap<String, (bool, &str)> = BTreeMap::new();
    for (entry, relative) in &planned {
        let key = path_key(relative);
        if let Some((_, other)) = kinds.get(&key) {
            return Err(Error::Message(format!(
                "archive entries {:?} and {:?} would collide at the same destination path on a case-insensitive filesystem",
                other, entry.path
            )));
        }
        kinds.insert(key, (entry.is_dir, entry.path.as_str()));
    }
    let file_keys: BTreeSet<String> = planned
        .iter()
        .filter(|(entry, _)| !entry.is_dir)
        .map(|(_, relative)| path_key(relative))
        .collect();
    for (entry, relative) in &planned {
        let key = path_key(relative);
        let components: Vec<&str> = key.split('/').collect();
        for depth in 1..components.len() {
            let parent = components[..depth].join("/");
            if file_keys.contains(&parent) {
                return Err(Error::Message(format!(
                    "archive entry {:?} would be extracted below {:?}, which is a file",
                    entry.path, parent
                )));
            }
        }
    }
    let mut total_bytes = 0_u64;
    for (entry, _) in &planned {
        if entry.is_dir {
            continue;
        }
        if entry.encrypted {
            return Err(Error::Message(format!(
                "archive entry {:?} is encrypted and cannot be extracted",
                entry.path
            )));
        }
        if !matches!(entry.method, METHOD_STORED | METHOD_DEFLATED) {
            return Err(Error::Message(format!(
                "archive entry {:?} uses unsupported compression method {}",
                entry.path, entry.method
            )));
        }
        if entry.uncompressed_size > limits.max_entry_bytes {
            return Err(entry_size_limit_error(entry, limits.max_entry_bytes));
        }
        if entry.method == METHOD_DEFLATED
            && entry.uncompressed_size > 0
            && limits.max_compression_ratio > 0
        {
            if entry.compressed_size == 0 {
                return Err(corrupt(format!(
                    "entry {:?} has a zero compressed size for {} uncompressed bytes",
                    entry.path, entry.uncompressed_size
                )));
            }
            if entry.uncompressed_size
                > entry
                    .compressed_size
                    .saturating_mul(limits.max_compression_ratio)
            {
                return Err(Error::Message(format!(
                    "archive entry {:?} expands {} compressed bytes to {} bytes, exceeding the compression ratio limit of {}:1",
                    entry.path,
                    entry.compressed_size,
                    entry.uncompressed_size,
                    limits.max_compression_ratio
                )));
            }
        }
        total_bytes = total_bytes
            .checked_add(entry.uncompressed_size)
            .filter(|total| *total <= limits.max_total_bytes)
            .ok_or_else(|| {
                Error::Message(format!(
                    "archive entries expand beyond the total extraction limit of {} bytes (reached at {:?})",
                    limits.max_total_bytes, entry.path
                ))
            })?;
    }
    if destination.exists() {
        if !destination.is_dir() {
            return Err(Error::Message(format!(
                "extraction destination {} is not a directory",
                destination.display()
            )));
        }
        let mut existing = fs::read_dir(destination).with_path(destination)?;
        if existing.next().is_some() {
            return Err(Error::Message(format!(
                "extraction destination {} is not empty; choose a new or empty folder",
                destination.display()
            )));
        }
    } else {
        fs::create_dir_all(destination).with_path(destination)?;
    }
    let mut outcome = ArchiveExtractAllOutcome::default();
    for (entry, relative) in planned {
        let target = destination.join(&relative);
        if entry.is_dir {
            fs::create_dir_all(&target).with_path(&target)?;
            outcome.directories += 1;
        } else {
            let written =
                extract_archive_entry_with_limit(path, entry, &target, limits.max_entry_bytes)?;
            outcome.files += 1;
            outcome.bytes = outcome.bytes.saturating_add(written as u64);
        }
    }
    Ok(outcome)
}

/// Read and verify one entry from archive bytes already in memory.
///
/// The decompressed output is bounded to
/// [`ARCHIVE_DEFAULT_MAX_ENTRY_BYTES`]. Use
/// [`read_archive_entry_bytes_with_limit`] to choose a different ceiling.
pub fn read_archive_entry_bytes(data: &[u8], entry: &ArchiveEntry) -> Result<Vec<u8>> {
    read_archive_entry_bytes_with_limit(data, entry, ARCHIVE_DEFAULT_MAX_ENTRY_BYTES)
}

/// Read and verify one entry from archive bytes with an explicit uncompressed
/// byte ceiling.
///
/// The declared size is rejected before inflation when it exceeds `max_bytes`,
/// and the deflate stream is read through a bounded reader so a lying small
/// declaration cannot inflate an unbounded amount of data into memory.
pub fn read_archive_entry_bytes_with_limit(
    data: &[u8],
    entry: &ArchiveEntry,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    if entry.is_dir {
        return Ok(Vec::new());
    }
    if entry.encrypted {
        return Err(Error::Message(format!(
            "archive entry {:?} is encrypted and cannot be read",
            entry.path
        )));
    }
    if entry.uncompressed_size > max_bytes {
        return Err(entry_size_limit_error(entry, max_bytes));
    }
    let local = usize::try_from(entry.local_header_offset)
        .map_err(|_| corrupt(format!("entry {:?} has an invalid offset", entry.path)))?;
    if u32_at(data, local)? != LOCAL_SIGNATURE {
        return Err(corrupt(format!(
            "entry {:?} has a bad local header signature",
            entry.path
        )));
    }
    let name_len_at = local
        .checked_add(26)
        .ok_or_else(|| corrupt("local header offset is too large"))?;
    let extra_len_at = local
        .checked_add(28)
        .ok_or_else(|| corrupt("local header offset is too large"))?;
    let name_len = u16_at(data, name_len_at)? as usize;
    let extra_len = u16_at(data, extra_len_at)? as usize;
    let start = local
        .checked_add(30)
        .and_then(|at| at.checked_add(name_len))
        .and_then(|at| at.checked_add(extra_len))
        .ok_or_else(|| corrupt("local header offset is too large"))?;
    let compressed_len = usize::try_from(entry.compressed_size)
        .map_err(|_| corrupt("compressed entry size is too large"))?;
    let end = start
        .checked_add(compressed_len)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| corrupt(format!("entry {:?} data is outside the file", entry.path)))?;
    let compressed = &data[start..end];
    let output = match entry.method {
        METHOD_STORED => {
            if compressed.len() as u64 > max_bytes {
                return Err(Error::Message(format!(
                    "archive entry {:?} has a {} byte stored payload, exceeding the {} byte limit",
                    entry.path,
                    compressed.len(),
                    max_bytes
                )));
            }
            compressed.to_vec()
        }
        METHOD_DEFLATED => {
            let mut output = Vec::new();
            let read_limit = entry.uncompressed_size.saturating_add(1);
            DeflateDecoder::new(compressed)
                .take(read_limit)
                .read_to_end(&mut output)
                .map_err(|error| corrupt(format!("cannot inflate {:?}: {error}", entry.path)))?;
            output
        }
        other => {
            return Err(Error::Message(format!(
                "archive entry {:?} uses unsupported compression method {other}",
                entry.path
            )));
        }
    };
    if output.len() as u64 != entry.uncompressed_size {
        return Err(corrupt(format!(
            "entry {:?} inflated to {} bytes, expected {}",
            entry.path,
            output.len(),
            entry.uncompressed_size
        )));
    }
    let crc = crc32fast::hash(&output);
    if crc != entry.crc32 {
        return Err(corrupt(format!(
            "entry {:?} failed its CRC32 check",
            entry.path
        )));
    }
    Ok(output)
}

/// Maximum number of decoded bytes included in one archive-entry preview.
pub const ARCHIVE_PREVIEW_LIMIT: usize = 64 * 1024;

/// How an archive-entry preview body is rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchivePreviewKind {
    /// Valid UTF-8 (or a BOM-marked UTF-16) text.
    Text,
    /// Binary data rendered as a 16-byte-per-row hexadecimal dump.
    Hex,
}

impl ArchivePreviewKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Hex => "Hex",
        }
    }
}

/// A bounded, display-ready preview of one archive entry.
///
/// The complete entry is still inflated and checked against its CRC32 before
/// this value is returned; only the displayed body is truncated to respect
/// the caller's byte budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntryPreview {
    pub kind: ArchivePreviewKind,
    pub body: String,
    pub total_bytes: usize,
    pub shown_bytes: usize,
    pub truncated: bool,
}

/// Read, verify and preview one archive entry without writing it to disk.
pub fn preview_archive_entry(
    path: &Path,
    entry: &ArchiveEntry,
    byte_limit: usize,
) -> Result<ArchiveEntryPreview> {
    let bytes = read_archive_entry(path, entry)?;
    Ok(preview_archive_bytes(&bytes, byte_limit))
}

/// Render validated entry bytes as text or as a hex dump.
pub fn preview_archive_bytes(bytes: &[u8], byte_limit: usize) -> ArchiveEntryPreview {
    let shown_bytes = byte_limit.min(bytes.len());
    let shown = &bytes[..shown_bytes];
    let kind = if archive_preview_is_text(bytes) {
        ArchivePreviewKind::Text
    } else {
        ArchivePreviewKind::Hex
    };
    let body = match kind {
        ArchivePreviewKind::Text => crate::text::decode_text(shown),
        ArchivePreviewKind::Hex => archive_hex_preview(shown),
    };
    ArchiveEntryPreview {
        kind,
        body,
        total_bytes: bytes.len(),
        shown_bytes,
        truncated: shown_bytes < bytes.len(),
    }
}

fn archive_preview_is_text(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
    {
        return true;
    }
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn archive_hex_preview(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    const BYTES_PER_ROW: usize = 16;
    let mut output = String::new();
    for (row, chunk) in bytes.chunks(BYTES_PER_ROW).enumerate() {
        let _ = write!(&mut output, "{:08X}  ", row * BYTES_PER_ROW);
        for index in 0..BYTES_PER_ROW {
            if let Some(byte) = chunk.get(index) {
                let _ = write!(&mut output, "{byte:02X} ");
            } else {
                output.push_str("   ");
            }
        }
        output.push(' ');
        for byte in chunk {
            output.push(if (0x20..=0x7E).contains(byte) {
                char::from(*byte)
            } else {
                '.'
            });
        }
        output.push('\n');
    }
    output
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::*;

    pub(crate) fn make_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut local = Vec::new();
        let mut central = Vec::new();
        let mut positions = Vec::new();
        for (name, data, deflate) in entries {
            let name_bytes = name.as_bytes();
            let crc = crc32fast::hash(data);
            let payload = if *deflate {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method = if *deflate { 8u16 } else { 0u16 };
            let offset = local.len() as u32;
            positions.push(offset);
            local.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            local.extend_from_slice(&20u16.to_le_bytes());
            local.extend_from_slice(&0x0800u16.to_le_bytes());
            local.extend_from_slice(&method.to_le_bytes());
            local.extend_from_slice(&0u16.to_le_bytes());
            local.extend_from_slice(&0u16.to_le_bytes());
            local.extend_from_slice(&crc.to_le_bytes());
            local.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            local.extend_from_slice(&0u16.to_le_bytes());
            local.extend_from_slice(name_bytes);
            local.extend_from_slice(&payload);
        }
        let central_offset = local.len() as u32;
        for ((name, data, deflate), offset) in entries.iter().zip(positions) {
            let name_bytes = name.as_bytes();
            let crc = crc32fast::hash(data);
            let payload_len = if *deflate {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap().len()
            } else {
                data.len()
            };
            central.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x0800u16.to_le_bytes());
            central.extend_from_slice(&(if *deflate { 8u16 } else { 0u16 }).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(payload_len as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let mut archive = local;
        archive.extend_from_slice(&central);
        archive.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        archive.extend_from_slice(&(central.len() as u32).to_le_bytes());
        archive.extend_from_slice(&central_offset.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive
    }

    fn temporary_directory(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn first_central_entry_offset(archive: &[u8]) -> usize {
        let eocd = find_eocd(archive).unwrap();
        u32_at(archive, eocd + 16).unwrap() as usize
    }

    #[test]
    fn lists_implicit_directories_and_sizes() {
        let archive = make_zip(&[
            ("docs/readme.txt", b"hello", true),
            ("docs/sub/data.bin", b"binary", false),
            ("empty/", b"", false),
        ]);
        let entries = parse_zip(&archive).unwrap();
        let paths: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "docs/",
                "docs/readme.txt",
                "docs/sub/",
                "docs/sub/data.bin",
                "empty/"
            ]
        );
        let readme = entries
            .iter()
            .find(|e| e.path == "docs/readme.txt")
            .unwrap();
        assert!(!readme.is_dir);
        assert_eq!(readme.method, 8);
        assert_eq!(readme.uncompressed_size, 5);
        assert!(entries.iter().find(|e| e.path == "docs/").unwrap().is_dir);
    }

    #[test]
    fn reads_stored_and_deflated_entries_with_checksum() {
        let text = b"the quick brown fox\n".repeat(30);
        let archive = make_zip(&[("plain.bin", b"abc", false), ("text.txt", &text, true)]);
        let entries = parse_zip(&archive).unwrap();
        let plain = entries.iter().find(|e| e.path == "plain.bin").unwrap();
        assert_eq!(read_archive_entry_bytes(&archive, plain).unwrap(), b"abc");
        let packed = entries.iter().find(|e| e.path == "text.txt").unwrap();
        assert!(packed.compressed_size < packed.uncompressed_size);
        assert_eq!(read_archive_entry_bytes(&archive, packed).unwrap(), text);
        let mut corrupt = archive.clone();
        let start = packed.local_header_offset as usize + 30 + "text.txt".len();
        corrupt[start] ^= 0x40;
        assert!(read_archive_entry_bytes(&corrupt, packed).is_err());
    }

    #[test]
    fn compares_archives_by_path_metadata() {
        let left = make_zip(&[
            ("docs/readme.txt", b"same", true),
            ("docs/changed.txt", b"v1", false),
            ("only-left.txt", b"L", false),
            ("empty/", b"", false),
        ]);
        let right = make_zip(&[
            ("docs/readme.txt", b"same", false),
            ("docs/changed.txt", b"v2", false),
            ("docs/extra.txt", b"E", true),
            ("only-right.txt", b"R", false),
        ]);
        let l = parse_zip(&left).unwrap();
        let r = parse_zip(&right).unwrap();
        let comparison =
            compare_archive_entries(Path::new("left.zip"), Path::new("right.zip"), &l, &r);
        let kind = |path: &str| {
            comparison
                .entries
                .iter()
                .find(|entry| entry.path == path)
                .unwrap()
                .kind
        };
        assert_eq!(kind("docs/"), ArchiveEntryKind::Identical);
        assert_eq!(kind("docs/readme.txt"), ArchiveEntryKind::Identical);
        assert_eq!(kind("docs/changed.txt"), ArchiveEntryKind::Different);
        assert_eq!(kind("docs/extra.txt"), ArchiveEntryKind::RightOnly);
        assert_eq!(kind("only-left.txt"), ArchiveEntryKind::LeftOnly);
        assert_eq!(kind("only-right.txt"), ArchiveEntryKind::RightOnly);
        assert_eq!(kind("empty/"), ArchiveEntryKind::LeftOnly);
        assert_eq!(comparison.stats.different, 1);
        assert_eq!(comparison.stats.left_only, 2);
        assert_eq!(comparison.stats.right_only, 2);
        assert!(!comparison.is_identical());
        assert_eq!(comparison.stats.differences(), 5);
    }

    #[test]
    fn equal_archives_are_identical_even_with_different_methods() {
        let left = make_zip(&[("a.txt", b"same bytes", true), ("dir/", b"", false)]);
        let right = make_zip(&[("a.txt", b"same bytes", false), ("dir/", b"", false)]);
        let l = parse_zip(&left).unwrap();
        let r = parse_zip(&right).unwrap();
        let comparison = compare_archive_entries(Path::new("a.zip"), Path::new("b.zip"), &l, &r);
        assert!(comparison.is_identical());
        assert_eq!(comparison.stats.identical, 2);
    }

    #[test]
    fn reads_a_zip_from_disk_and_compares_paths() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let left = dir.join("left.zip");
        let right = dir.join("right.zip");
        fs::write(&left, make_zip(&[("a.txt", b"one", true)])).unwrap();
        fs::write(&right, make_zip(&[("a.txt", b"two", false)])).unwrap();
        let listed = list_archive(&left).unwrap();
        let entry = listed.iter().find(|e| e.path == "a.txt").unwrap();
        assert_eq!(read_archive_entry(&left, entry).unwrap(), b"one");
        let comparison = compare_archives(&left, &right).unwrap();
        assert_eq!(comparison.stats.different, 1);
        assert_eq!(comparison.entries[0].kind, ArchiveEntryKind::Different);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_non_zip_and_truncated_data() {
        assert!(parse_zip(b"not a zip file").is_err());
        let archive = make_zip(&[("a.txt", b"hello", true)]);
        assert!(parse_zip(&archive[..archive.len() - 4]).is_err());
    }

    #[test]
    fn previews_text_and_respects_the_byte_budget() {
        let bytes = b"alpha\nbeta\n";
        let short = preview_archive_bytes(bytes, 6);
        assert_eq!(short.kind, ArchivePreviewKind::Text);
        assert_eq!(short.body, "alpha\n");
        assert_eq!(short.total_bytes, bytes.len());
        assert_eq!(short.shown_bytes, 6);
        assert!(short.truncated);

        let full = preview_archive_bytes(bytes, 64);
        assert_eq!(full.kind, ArchivePreviewKind::Text);
        assert_eq!(full.body, "alpha\nbeta\n");
        assert!(!full.truncated);
        assert_eq!(full.shown_bytes, bytes.len());
    }

    #[test]
    fn previews_binary_bytes_as_a_hex_dump() {
        let preview = preview_archive_bytes(&[0x00, 0x01, 0x41, 0xFF], 64);
        assert_eq!(preview.kind, ArchivePreviewKind::Hex);
        assert!(preview.body.starts_with("00000000  00 01 41 FF "));
        assert!(preview.body.contains("..A."));
        assert!(!preview.truncated);
    }

    #[test]
    fn previews_a_deflated_archive_entry_after_validation() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preview.zip");
        fs::write(
            &path,
            make_zip(&[("note.txt", b"hello archive preview", true)]),
        )
        .unwrap();
        let entries = list_archive(&path).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.path == "note.txt")
            .unwrap();
        let preview = preview_archive_entry(&path, entry, 11).unwrap();
        assert_eq!(preview.kind, ArchivePreviewKind::Text);
        assert_eq!(preview.body, "hello archi");
        assert_eq!(preview.total_bytes, 21);
        assert_eq!(preview.shown_bytes, 11);
        assert!(preview.truncated);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracts_only_a_verified_file_to_a_chosen_destination() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-extract-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("extract.zip");
        fs::write(
            &path,
            make_zip(&[("docs/note.txt", b"hello extracted", true)]),
        )
        .unwrap();
        let entries = list_archive(&path).unwrap();
        let file = entries
            .iter()
            .find(|entry| entry.path == "docs/note.txt")
            .unwrap();
        let destination = dir.join("chosen").join("renamed.txt");
        let written = extract_archive_entry(&path, file, &destination).unwrap();
        assert_eq!(written, 15);
        assert_eq!(fs::read(&destination).unwrap(), b"hello extracted");

        // A bad checksum is rejected before the destination file is created.
        let mut damaged = file.clone();
        damaged.crc32 ^= 0xFFFF_FFFF;
        let blocked = dir.join("damaged.txt");
        assert!(extract_archive_entry(&path, &damaged, &blocked).is_err());
        assert!(!blocked.exists());

        // Directory entries never become output files.
        let directory = entries.iter().find(|entry| entry.is_dir).unwrap();
        let blocked = dir.join("docs-output");
        assert!(extract_archive_entry(&path, directory, &blocked).is_err());
        assert!(!blocked.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracts_every_entry_into_a_new_empty_folder() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-extract-all-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let archive_path = dir.join("all.zip");
        fs::write(
            &archive_path,
            make_zip(&[
                ("docs/readme.txt", b"hello archive", true),
                ("empty/", b"", false),
                ("top.bin", b"\x00\x01\x02", false),
            ]),
        )
        .unwrap();
        let destination = dir.join("extracted");
        let outcome = extract_archive_all(&archive_path, &destination).unwrap();
        assert_eq!(outcome.files, 2);
        assert_eq!(outcome.directories, 2);
        assert_eq!(outcome.bytes, 16);
        assert_eq!(
            fs::read(destination.join("docs/readme.txt")).unwrap(),
            b"hello archive"
        );
        assert_eq!(
            fs::read(destination.join("top.bin")).unwrap(),
            b"\x00\x01\x02"
        );
        assert!(destination.join("empty").is_dir());
        assert!(destination.join("docs").is_dir());

        // A second extraction never mixes with files already in the folder.
        let blocked = extract_archive_all(&archive_path, &destination).unwrap_err();
        assert!(blocked.to_string().contains("not empty"));
        assert_eq!(
            fs::read(destination.join("docs/readme.txt")).unwrap(),
            b"hello archive"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_unsafe_archive_paths_without_creating_a_destination() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-archive-unsafe-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let archive_path = dir.join("unsafe.zip");
        for name in [
            "../escape.txt",
            "safe/../../escape.txt",
            "..\\escape.txt",
            "C:/escape.txt",
            "/absolute.txt",
            "\\absolute.txt",
            "//server/share.txt",
            "trailing./escape.txt",
        ] {
            fs::write(&archive_path, make_zip(&[(name, b"blocked", false)])).unwrap();
            let destination = dir.join("target");
            assert!(extract_archive_all(&archive_path, &destination).is_err());
            assert!(
                !destination.exists(),
                "unsafe entry {name:?} created a destination"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extract_limits_reject_count_size_total_and_ratio_before_creating_destination() {
        let dir = temporary_directory("limits");
        let count_archive = dir.join("count.zip");
        fs::write(
            &count_archive,
            make_zip(&[
                ("a.txt", b"a", false),
                ("b.txt", b"b", false),
                ("c.txt", b"c", false),
            ]),
        )
        .unwrap();
        let too_many = dir.join("too-many");
        let error = extract_archive_all_with_limits(
            &count_archive,
            &too_many,
            ArchiveExtractLimits {
                max_entries: 2,
                ..ArchiveExtractLimits::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("extraction limit of 2 entries"), "{error}");
        assert!(!too_many.exists());

        let entry_archive = dir.join("entry.zip");
        fs::write(
            &entry_archive,
            make_zip(&[("big.bin", b"12345678", false), ("small.txt", b"hi", false)]),
        )
        .unwrap();
        let too_large = dir.join("too-large");
        let error = extract_archive_all_with_limits(
            &entry_archive,
            &too_large,
            ArchiveExtractLimits {
                max_entry_bytes: 4,
                max_total_bytes: 100,
                max_compression_ratio: 0,
                ..ArchiveExtractLimits::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("per-entry limit of 4 bytes"), "{error}");
        assert!(!too_large.exists());

        let total_archive = dir.join("total.zip");
        fs::write(
            &total_archive,
            make_zip(&[("a.bin", b"1234", false), ("b.bin", b"12345", false)]),
        )
        .unwrap();
        let too_big = dir.join("too-big");
        let error = extract_archive_all_with_limits(
            &total_archive,
            &too_big,
            ArchiveExtractLimits {
                max_entry_bytes: 10,
                max_total_bytes: 8,
                max_compression_ratio: 0,
                ..ArchiveExtractLimits::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("total extraction limit of 8 bytes"),
            "{error}"
        );
        assert!(!too_big.exists());

        let compressible = vec![b'A'; 20_000];
        let ratio_archive = dir.join("ratio.zip");
        fs::write(
            &ratio_archive,
            make_zip(&[("bomb.txt", compressible.as_slice(), true)]),
        )
        .unwrap();
        let too_dense = dir.join("too-dense");
        let error = extract_archive_all_with_limits(
            &ratio_archive,
            &too_dense,
            ArchiveExtractLimits {
                max_entry_bytes: 100_000,
                max_total_bytes: 100_000,
                max_compression_ratio: 5,
                ..ArchiveExtractLimits::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("compression ratio limit of 5:1"), "{error}");
        assert!(!too_dense.exists());

        // Explicit custom limits can still admit a small archive and override defaults.
        let accepted = dir.join("accepted");
        let outcome = extract_archive_all_with_limits(
            &entry_archive,
            &accepted,
            ArchiveExtractLimits {
                max_entry_bytes: 8,
                max_total_bytes: 10,
                max_compression_ratio: 0,
                ..ArchiveExtractLimits::default()
            },
        )
        .unwrap();
        assert_eq!(outcome.files, 2);
        assert_eq!(outcome.bytes, 10);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bounded_reads_stop_at_declared_size_and_reject_unsafe_declarations() {
        let payload = vec![b'A'; 100_000];
        let mut archive = make_zip(&[("bomb.txt", payload.as_slice(), true)]);
        let central = first_central_entry_offset(&archive);
        // Lie about the uncompressed size: the deflate stream still expands to 100000 bytes.
        archive[central + 24..central + 28].copy_from_slice(&16u32.to_le_bytes());
        let entries = parse_zip(&archive).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].uncompressed_size, 16);
        let error = read_archive_entry_bytes(&archive, &entries[0])
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("inflated to 17 bytes, expected 16"),
            "bounded reader must stop after one byte past the declared size: {error}"
        );

        let mut oversized = make_zip(&[("huge.txt", b"small", false)]);
        let central = first_central_entry_offset(&oversized);
        let declared = ARCHIVE_DEFAULT_MAX_ENTRY_BYTES + 1;
        assert!(u64::from(u32::MAX) >= declared);
        oversized[central + 24..central + 28].copy_from_slice(&(declared as u32).to_le_bytes());
        let entries = parse_zip(&oversized).unwrap();
        let error = read_archive_entry_bytes(&oversized, &entries[0])
            .unwrap_err()
            .to_string();
        assert!(error.contains("per-entry limit"), "{error}");

        let valid = make_zip(&[("a.txt", b"a", false)]);
        let mut entry = parse_zip(&valid).unwrap().remove(0);
        entry.local_header_offset = u64::MAX;
        let error = read_archive_entry_bytes(&valid, &entry)
            .unwrap_err()
            .to_string();
        assert!(error.contains("offset"), "{error}");
    }

    #[test]
    fn extract_rejects_case_collisions_and_file_directory_conflicts_before_writing() {
        let dir = temporary_directory("collisions");
        for (name, archive) in [
            (
                "ascii-case.zip",
                make_zip(&[("Readme.txt", b"one", false), ("README.TXT", b"two", false)]),
            ),
            (
                "unicode-case.zip",
                make_zip(&[("É.txt", b"one", false), ("é.txt", b"two", false)]),
            ),
            (
                "file-folder.zip",
                make_zip(&[
                    ("folder", b"file", false),
                    ("folder/inside.txt", b"child", false),
                ]),
            ),
        ] {
            let archive_path = dir.join(name);
            fs::write(&archive_path, archive).unwrap();
            let destination = dir.join(format!("{name}-out"));
            let error = extract_archive_all(&archive_path, &destination)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("collide") || error.contains("below"),
                "{name}: {error}"
            );
            assert!(
                !destination.exists(),
                "{name} created a destination before conflict validation"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extract_rejects_windows_reserved_names_but_allows_unicode_paths() {
        let dir = temporary_directory("names");
        for name in ["CON", "nul.txt", "sub/COM1.log", "aux"] {
            let archive_path = dir.join("reserved.zip");
            fs::write(&archive_path, make_zip(&[(name, b"blocked", false)])).unwrap();
            let destination = dir.join("blocked");
            let error = extract_archive_all(&archive_path, &destination)
                .unwrap_err()
                .to_string();
            assert!(error.contains("unsafe path"), "{name}: {error}");
            assert!(!destination.exists(), "{name} created a destination");
        }

        let unicode_archive = dir.join("unicode.zip");
        fs::write(
            &unicode_archive,
            make_zip(&[
                ("资料/报告.txt", "中文".as_bytes(), true),
                ("é.txt", b"accent", false),
            ]),
        )
        .unwrap();
        let destination = dir.join("unicode-out");
        let outcome = extract_archive_all(&unicode_archive, &destination).unwrap();
        assert_eq!(outcome.files, 2);
        assert_eq!(outcome.directories, 1);
        assert_eq!(
            fs::read(destination.join("资料").join("报告.txt")).unwrap(),
            "中文".as_bytes()
        );
        assert_eq!(fs::read(destination.join("é.txt")).unwrap(), b"accent");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_zip_rejects_duplicate_names_after_path_normalization() {
        let archive = make_zip(&[
            ("docs/note.txt", b"one", false),
            (".\\docs\\note.txt", b"two", false),
        ]);
        let error = parse_zip(&archive).unwrap_err().to_string();
        assert!(error.contains("duplicate entry name"), "{error}");
    }
}
