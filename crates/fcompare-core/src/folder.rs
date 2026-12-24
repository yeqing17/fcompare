//! Recursive folder comparison.
//!
//! Both trees are flattened into a sorted map keyed by their relative path. The
//! union of keys is then classified as identical, different, one-sided, or a
//! type mismatch. Optionally, one-sided files with byte-identical content are
//! paired as renamed entries. Content comparison streams files in 64 KiB chunks
//! and stops at the first differing byte.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::{Error, IoContext, Result};
use crate::text::{TextEncodingChoice, read_text_with_encoding};

/// Copy direction between the two folder roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

impl Direction {
    pub fn label(self) -> &'static str {
        match self {
            Direction::LeftToRight => "Left → Right",
            Direction::RightToLeft => "Right → Left",
        }
    }

    pub fn reversed(self) -> Self {
        match self {
            Direction::LeftToRight => Direction::RightToLeft,
            Direction::RightToLeft => Direction::LeftToRight,
        }
    }
}

/// A per-file text encoding override for folder comparisons.
///
/// Rules are evaluated in order against an entry's relative path (forward
/// slashes). A pattern without `/` also matches the basename in subdirectories
/// (for example `*.txt`), and `Auto` opts that file out of decoded comparison.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEncodingRule {
    pub pattern: String,
    pub encoding: TextEncodingChoice,
}

/// Parses comma/semicolon/newline-separated `PATTERN=ENCODING` rules.
pub fn parse_text_encoding_rules(value: &str) -> Result<Vec<TextEncodingRule>> {
    let mut rules = Vec::new();
    for raw in value.split([',', ';', '\n', '\r']) {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let Some((pattern, encoding_text)) = token.rsplit_once('=') else {
            return Err(Error::Message(format!(
                "invalid text encoding rule {token:?}: expected PATTERN=ENCODING"
            )));
        };
        let pattern = pattern.trim().replace('\\', "/");
        if pattern.is_empty() {
            return Err(Error::Message(format!(
                "text encoding rule {token:?} needs a non-empty glob pattern"
            )));
        }
        let Some(encoding) = TextEncodingChoice::from_name(encoding_text) else {
            return Err(Error::Message(format!(
                "invalid encoding {encoding_text:?} in text encoding rule {token:?}; use auto, utf-8, utf-16le, utf-16be, gb18030, big5, shift-jis, euc-kr or windows-1252"
            )));
        };
        validate_encoding_rule_pattern(&pattern).map_err(Error::Message)?;
        rules.push(TextEncodingRule { pattern, encoding });
    }
    Ok(rules)
}

/// Renders rules back to the editable `PATTERN=ENCODING` text form.
pub fn format_text_encoding_rules(rules: &[TextEncodingRule]) -> String {
    rules
        .iter()
        .map(|rule| format!("{}={}", rule.pattern, rule.encoding.name()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn encoding_rule_glob(
    pattern: &str,
    case_insensitive: bool,
) -> std::result::Result<GlobSet, String> {
    let pattern = pattern.trim().replace('\\', "/");
    let mut candidates = vec![pattern.clone()];
    if !pattern.contains('/') {
        candidates.push(format!("**/{pattern}"));
    }
    let mut builder = GlobSetBuilder::new();
    for candidate in candidates {
        let glob = GlobBuilder::new(&candidate)
            .case_insensitive(case_insensitive)
            .literal_separator(true)
            .build()
            .map_err(|error| format!("invalid text encoding rule pattern {pattern:?}: {error}"))?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|error| format!("invalid text encoding rule pattern {pattern:?}: {error}"))
}

fn validate_encoding_rule_pattern(pattern: &str) -> std::result::Result<(), String> {
    encoding_rule_glob(pattern, false).map(|_| ())
}

struct PreparedEncodingRules {
    rules: Vec<(GlobSet, TextEncodingChoice)>,
}

impl PreparedEncodingRules {
    fn build(options: &FolderOptions) -> Result<Self> {
        let mut rules = Vec::with_capacity(options.text_encoding_rules.len());
        for rule in &options.text_encoding_rules {
            let set =
                encoding_rule_glob(&rule.pattern, options.ignore_case).map_err(Error::Message)?;
            rules.push((set, rule.encoding));
        }
        Ok(Self { rules })
    }

    fn find(&self, relative: &str) -> Option<TextEncodingChoice> {
        self.rules
            .iter()
            .find(|(set, _)| set.is_match(relative))
            .map(|(_, encoding)| *encoding)
    }

    /// Resolves the decoding choice for each side independently. A side without
    /// a matching rule falls back to the folder-wide choice; if only one side
    /// ends up decoded (the other is `Auto`), both use that explicit encoding.
    fn codecs(
        &self,
        default: TextEncodingChoice,
        left_relative: &str,
        right_relative: &str,
    ) -> (TextEncodingChoice, TextEncodingChoice) {
        let mut left = self.find(left_relative).unwrap_or(default);
        let mut right = self.find(right_relative).unwrap_or(default);
        if left == TextEncodingChoice::Auto && right != TextEncodingChoice::Auto {
            left = right;
        } else if right == TextEncodingChoice::Auto && left != TextEncodingChoice::Auto {
            right = left;
        }
        (left, right)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderOptions {
    /// Descend into subdirectories.
    pub recursive: bool,
    /// Include dot-files and dot-directories.
    pub include_hidden: bool,
    /// Merge paths that differ only by ASCII/Unicode case.
    pub ignore_case: bool,
    /// Follow directory symlinks (can loop; off by default).
    pub follow_symlinks: bool,
    /// Compare file contents. When false, size and timestamp are used instead.
    pub compare_contents: bool,
    /// Compare size + modification time instead of reading file contents.
    pub quick_test: bool,
    /// Allowed modification-time difference in seconds for quick test mode.
    pub timestamp_tolerance_seconds: u64,
    /// Glob patterns (relative paths, `/` separators) to exclude.
    pub exclude: Vec<String>,
    /// Glob patterns (relative paths, `/` separators) for files to include.
    /// An empty list includes every file. Directories stay visible as containers.
    #[serde(default)]
    pub include: Vec<String>,
    /// Pair one-sided files with identical content as renamed entries.
    /// `Auto` content comparison is byte-exact; an explicit `text_encoding`
    /// compares decoded text for this pairing and the normal entry comparison.
    /// This is opt-in because renames are a presentation/search aid, not proof
    /// that a file was actually renamed.
    #[serde(default)]
    pub detect_renames: bool,
    /// Decode both files with this text encoding before comparing contents.
    /// `Auto` keeps the byte-exact comparison. Applies only when comparing
    /// contents and not using the quick size + timestamp test.
    #[serde(default)]
    pub text_encoding: TextEncodingChoice,
    /// Ordered per-file encoding overrides (first matching glob wins), applied
    /// to both content comparison and content-based rename detection.
    #[serde(default)]
    pub text_encoding_rules: Vec<TextEncodingRule>,
}

impl Default for FolderOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
            ignore_case: false,
            follow_symlinks: false,
            compare_contents: true,
            quick_test: false,
            timestamp_tolerance_seconds: 2,
            exclude: Vec::new(),
            include: Vec::new(),
            detect_renames: false,
            text_encoding: TextEncodingChoice::Auto,
            text_encoding_rules: Vec::new(),
        }
    }
}

impl FolderOptions {
    pub fn with_recursive(mut self, value: bool) -> Self {
        self.recursive = value;
        self
    }

    pub fn with_hidden(mut self, value: bool) -> Self {
        self.include_hidden = value;
        self
    }

    pub fn with_ignore_case(mut self, value: bool) -> Self {
        self.ignore_case = value;
        self
    }

    pub fn with_quick_test(mut self, value: bool) -> Self {
        self.quick_test = value;
        self
    }

    pub fn with_exclude(mut self, pattern: impl Into<String>) -> Self {
        self.exclude.push(pattern.into());
        self
    }

    pub fn with_include(mut self, pattern: impl Into<String>) -> Self {
        self.include.push(pattern.into());
        self
    }

    pub fn with_detect_renames(mut self, value: bool) -> Self {
        self.detect_renames = value;
        self
    }

    pub fn with_text_encoding(mut self, encoding: TextEncodingChoice) -> Self {
        self.text_encoding = encoding;
        self
    }
}

/// Metadata captured for one side of a folder entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub path: PathBuf,
    /// Path relative to the compared root, always using `/` separators.
    pub relative_path: String,
    pub size: u64,
    /// Modification time as milliseconds since the Unix epoch.
    pub modified: Option<u64>,
    pub is_dir: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    Identical,
    Different,
    LeftOnly,
    RightOnly,
    TypeMismatch,
    Renamed,
}

impl EntryKind {
    pub fn is_difference(self) -> bool {
        !matches!(self, EntryKind::Identical)
    }

    pub fn label(self) -> &'static str {
        match self {
            EntryKind::Identical => "Identical",
            EntryKind::Different => "Different",
            EntryKind::LeftOnly => "Left only",
            EntryKind::RightOnly => "Right only",
            EntryKind::TypeMismatch => "Type mismatch",
            EntryKind::Renamed => "Renamed",
        }
    }

    /// Short marker used in tree/list rows.
    pub fn marker(self) -> &'static str {
        match self {
            EntryKind::Identical => "=",
            EntryKind::Different => "≠",
            EntryKind::LeftOnly => "←",
            EntryKind::RightOnly => "→",
            EntryKind::TypeMismatch => "!",
            EntryKind::Renamed => "↪",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderEntry {
    /// Display path: the left-side spelling when present, otherwise the right.
    pub relative_path: String,
    pub kind: EntryKind,
    pub left: Option<FileInfo>,
    pub right: Option<FileInfo>,
}

impl FolderEntry {
    pub fn left_info(&self) -> Option<&FileInfo> {
        self.left.as_ref()
    }

    pub fn right_info(&self) -> Option<&FileInfo> {
        self.right.as_ref()
    }

    pub fn is_dir(&self) -> bool {
        self.left
            .as_ref()
            .map(|info| info.is_dir)
            .or_else(|| self.right.as_ref().map(|info| info.is_dir))
            .unwrap_or(false)
    }

    pub fn file_name(&self) -> &str {
        self.relative_path
            .rsplit('/')
            .next()
            .unwrap_or(&self.relative_path)
    }

    pub fn left_size(&self) -> u64 {
        self.left.as_ref().map(|info| info.size).unwrap_or(0)
    }

    pub fn right_size(&self) -> u64 {
        self.right.as_ref().map(|info| info.size).unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderStats {
    pub total: usize,
    pub files: usize,
    pub directories: usize,
    pub identical: usize,
    pub different: usize,
    pub left_only: usize,
    pub right_only: usize,
    pub type_mismatches: usize,
    #[serde(default)]
    pub renamed: usize,
}

impl FolderStats {
    pub fn differences(&self) -> usize {
        self.different + self.left_only + self.right_only + self.type_mismatches + self.renamed
    }

    fn count(&mut self, kind: EntryKind, is_dir: bool) {
        self.total += 1;
        if is_dir {
            self.directories += 1;
        } else {
            self.files += 1;
        }
        match kind {
            EntryKind::Identical => self.identical += 1,
            EntryKind::Different => self.different += 1,
            EntryKind::LeftOnly => self.left_only += 1,
            EntryKind::RightOnly => self.right_only += 1,
            EntryKind::TypeMismatch => self.type_mismatches += 1,
            EntryKind::Renamed => self.renamed += 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FolderComparison {
    pub left_root: PathBuf,
    pub right_root: PathBuf,
    pub entries: Vec<FolderEntry>,
    pub stats: FolderStats,
    pub options: FolderOptions,
}

impl FolderComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.differences() == 0
    }

    /// Indexes (into `entries`) of non-identical rows, in display order.
    pub fn difference_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind.is_difference())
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

fn normalize_relative(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn is_hidden(relative: &str) -> bool {
    relative
        .split('/')
        .any(|part| part.starts_with('.') && part != "." && part != "..")
}

fn build_excludes(patterns: &[String], case_insensitive: bool) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let pattern = raw.trim().replace('\\', "/");
        if pattern.is_empty() {
            continue;
        }
        let mut candidates = vec![pattern.clone()];
        if !pattern.contains('/') {
            candidates.push(format!("**/{pattern}"));
        }
        for candidate in candidates {
            let glob = GlobBuilder::new(&candidate)
                .case_insensitive(case_insensitive)
                .literal_separator(true)
                .build()
                .map_err(|error| {
                    Error::Message(format!("invalid exclude pattern {raw:?}: {error}"))
                })?;
            builder.add(glob);
        }
    }
    builder
        .build()
        .map(Some)
        .map_err(|error| Error::Message(format!("invalid exclude patterns: {error}")))
}

fn build_includes(patterns: &[String], case_insensitive: bool) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let pattern = raw.trim().replace('\\', "/");
        if pattern.is_empty() {
            continue;
        }
        let mut candidates = vec![pattern.clone()];
        if !pattern.contains('/') {
            candidates.push(format!("**/{pattern}"));
        }
        for candidate in candidates {
            let glob = GlobBuilder::new(&candidate)
                .case_insensitive(case_insensitive)
                .literal_separator(true)
                .build()
                .map_err(|error| {
                    Error::Message(format!("invalid include pattern {raw:?}: {error}"))
                })?;
            builder.add(glob);
        }
    }
    builder
        .build()
        .map(Some)
        .map_err(|error| Error::Message(format!("invalid include patterns: {error}")))
}

fn epoch_millis(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
}

fn collect_side(
    root: &Path,
    options: &FolderOptions,
    excludes: Option<&GlobSet>,
    includes: Option<&GlobSet>,
) -> Result<BTreeMap<String, FileInfo>> {
    let root_metadata = std::fs::metadata(root).with_path(root)?;
    if !root_metadata.is_dir() {
        return Err(Error::Message(format!(
            "{} is not a directory",
            root.display()
        )));
    }

    let max_depth = if options.recursive { usize::MAX } else { 1 };
    let mut sides: BTreeMap<String, FileInfo> = BTreeMap::new();
    let walker = WalkDir::new(root)
        .min_depth(1)
        .max_depth(max_depth)
        .follow_links(options.follow_symlinks)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let Ok(relative) = entry.path().strip_prefix(root) else {
                return true;
            };
            let relative = normalize_relative(relative);
            if !options.include_hidden && is_hidden(&relative) {
                return false;
            }
            if let Some(set) = excludes
                && set.is_match(&relative)
            {
                return false;
            }
            if entry.file_type().is_symlink() && !options.follow_symlinks && entry.path().is_dir() {
                // Avoid walking through directory symlinks unless requested.
                return false;
            }
            true
        });

    for item in walker {
        let entry =
            item.map_err(|error| Error::Message(format!("walking {}: {error}", root.display())))?;
        let path = entry.path();
        let relative = normalize_relative(entry.path().strip_prefix(root).unwrap_or(path));
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(_) if entry.file_type().is_symlink() => continue, // Broken symlink.
            Err(error) => {
                return Err(Error::Message(format!(
                    "metadata {}: {error}",
                    path.display()
                )));
            }
        };
        let is_dir = metadata.is_dir();
        if !is_dir && !metadata.is_file() {
            continue; // Skip sockets, pipes and device files.
        }
        if !is_dir
            && let Some(set) = includes
            && !set.is_match(&relative)
        {
            continue;
        }
        let key = if options.ignore_case {
            relative.to_lowercase()
        } else {
            relative.clone()
        };
        sides.insert(
            key,
            FileInfo {
                path: path.to_path_buf(),
                relative_path: relative,
                size: if is_dir { 0 } else { metadata.len() },
                modified: metadata.modified().ok().and_then(epoch_millis),
                is_dir,
            },
        );
    }
    Ok(sides)
}

fn files_equal(left: &Path, right: &Path, left_size: u64, right_size: u64) -> Result<bool> {
    if left_size != right_size {
        return Ok(false);
    }
    let mut left_reader = BufReader::with_capacity(64 * 1024, File::open(left).with_path(left)?);
    let mut right_reader = BufReader::with_capacity(64 * 1024, File::open(right).with_path(right)?);
    let mut left_buffer = [0_u8; 64 * 1024];
    let mut right_buffer = [0_u8; 64 * 1024];
    loop {
        let left_read = left_reader.read(&mut left_buffer).with_path(left)?;
        let right_read = right_reader.read(&mut right_buffer).with_path(right)?;
        if left_read != right_read {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
        if left_buffer[..left_read] != right_buffer[..right_read] {
            return Ok(false);
        }
    }
}

fn quick_test_equal(left: &FileInfo, right: &FileInfo, tolerance_seconds: u64) -> bool {
    if left.size != right.size {
        return false;
    }
    match (left.modified, right.modified) {
        (Some(a), Some(b)) => a.abs_diff(b) <= tolerance_seconds.saturating_mul(1000),
        _ => false,
    }
}

fn classify(
    left: Option<&FileInfo>,
    right: Option<&FileInfo>,
    options: &FolderOptions,
    encoding_rules: &PreparedEncodingRules,
) -> Result<EntryKind> {
    match (left, right) {
        (None, None) => Ok(EntryKind::Identical),
        (Some(_), None) => Ok(EntryKind::LeftOnly),
        (None, Some(_)) => Ok(EntryKind::RightOnly),
        (Some(left), Some(right)) => {
            if left.is_dir != right.is_dir {
                return Ok(EntryKind::TypeMismatch);
            }
            if left.is_dir {
                return Ok(EntryKind::Identical);
            }
            let (left_encoding, right_encoding) = encoding_rules.codecs(
                options.text_encoding,
                &left.relative_path,
                &right.relative_path,
            );
            if options.compare_contents
                && !options.quick_test
                && left_encoding != TextEncodingChoice::Auto
            {
                let left_text = read_text_with_encoding(&left.path, left_encoding)?;
                let right_text = read_text_with_encoding(&right.path, right_encoding)?;
                return Ok(if left_text == right_text {
                    EntryKind::Identical
                } else {
                    EntryKind::Different
                });
            }
            if left.size != right.size {
                return Ok(EntryKind::Different);
            }
            let equal = if options.quick_test || !options.compare_contents {
                quick_test_equal(left, right, options.timestamp_tolerance_seconds)
            } else {
                files_equal(&left.path, &right.path, left.size, right.size)?
            };
            Ok(if equal {
                EntryKind::Identical
            } else {
                EntryKind::Different
            })
        }
    }
}

/// Decide whether two one-sided regular files match closely enough to be paired
/// as a rename. `Auto` preserves byte-exact matching; an explicit text encoding
/// compares the decoded text, just like the normal content comparison.
fn rename_contents_equal(
    left: &FileInfo,
    right: &FileInfo,
    options: &FolderOptions,
    encoding_rules: &PreparedEncodingRules,
) -> Result<bool> {
    let (left_encoding, right_encoding) = encoding_rules.codecs(
        options.text_encoding,
        &left.relative_path,
        &right.relative_path,
    );
    if left_encoding == TextEncodingChoice::Auto {
        return if left.size == right.size {
            files_equal(&left.path, &right.path, left.size, right.size)
        } else {
            Ok(false)
        };
    }
    Ok(read_text_with_encoding(&left.path, left_encoding)?
        == read_text_with_encoding(&right.path, right_encoding)?)
}

/// Pair unmatched left-only and right-only files whose content matches.
///
/// Pairs are chosen deterministically in entry order and greedily: the first
/// unpaired right-side candidate with matching content wins. Files are
/// candidates only when both sides are regular files; directories and type
/// mismatches are never paired. If several files have the same content there
/// is no reliable way to know the original name, so the first deterministic
/// match is reported as the rename.
fn detect_renamed_files(
    entries: Vec<FolderEntry>,
    options: &FolderOptions,
    encoding_rules: &PreparedEncodingRules,
) -> Result<Vec<FolderEntry>> {
    let left_indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            entry.kind == EntryKind::LeftOnly
                && entry.left.as_ref().is_some_and(|info| !info.is_dir)
        })
        .map(|(index, _)| index)
        .collect();
    let right_indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            entry.kind == EntryKind::RightOnly
                && entry.right.as_ref().is_some_and(|info| !info.is_dir)
        })
        .map(|(index, _)| index)
        .collect();
    if left_indices.is_empty() || right_indices.is_empty() {
        return Ok(entries);
    }

    let mut used_right = vec![false; right_indices.len()];
    let mut pairs = Vec::new();
    for &left_index in &left_indices {
        let Some(left) = entries[left_index].left.as_ref() else {
            continue;
        };
        for (slot, &right_index) in right_indices.iter().enumerate() {
            if used_right[slot] {
                continue;
            }
            let Some(right) = entries[right_index].right.as_ref() else {
                continue;
            };
            if rename_contents_equal(left, right, options, encoding_rules)? {
                used_right[slot] = true;
                pairs.push((left_index, right_index));
                break;
            }
        }
    }
    if pairs.is_empty() {
        return Ok(entries);
    }

    let right_infos: BTreeMap<usize, FileInfo> = pairs
        .iter()
        .filter_map(|&(_, right_index)| {
            entries[right_index]
                .right
                .as_ref()
                .map(|info| (right_index, info.clone()))
        })
        .collect();
    let right_pairs: BTreeSet<usize> = pairs.iter().map(|&(_, right_index)| right_index).collect();
    let left_pairs: BTreeMap<usize, usize> =
        pairs.iter().map(|&(left, right)| (left, right)).collect();

    let mut detected = Vec::with_capacity(entries.len() - pairs.len());
    for (index, mut entry) in entries.into_iter().enumerate() {
        if right_pairs.contains(&index) {
            continue;
        }
        if let Some(&right_index) = left_pairs.get(&index)
            && let Some(right_info) = right_infos.get(&right_index).cloned()
        {
            let left_path = entry.relative_path.clone();
            let right_path = right_info.relative_path.clone();
            entry.right = Some(right_info);
            entry.kind = EntryKind::Renamed;
            entry.relative_path = format!("{left_path} → {right_path}");
        }
        detected.push(entry);
    }
    Ok(detected)
}

/// Compares two directories with the supplied options.
pub fn compare_folders(
    left_root: &Path,
    right_root: &Path,
    options: &FolderOptions,
) -> Result<FolderComparison> {
    let excludes = build_excludes(&options.exclude, options.ignore_case)?;
    let includes = build_includes(&options.include, options.ignore_case)?;
    let encoding_rules = PreparedEncodingRules::build(options)?;
    let left = collect_side(left_root, options, excludes.as_ref(), includes.as_ref())?;
    let right = collect_side(right_root, options, excludes.as_ref(), includes.as_ref())?;
    let mut keys: BTreeSet<&String> = BTreeSet::new();
    keys.extend(left.keys());
    keys.extend(right.keys());

    let mut entries = Vec::with_capacity(keys.len());
    let mut stats = FolderStats::default();
    for key in keys {
        let left_info = left.get(key);
        let right_info = right.get(key);
        let kind = classify(left_info, right_info, options, &encoding_rules)?;
        let relative_path = left_info
            .map(|info| info.relative_path.clone())
            .or_else(|| right_info.map(|info| info.relative_path.clone()))
            .unwrap_or_else(|| key.clone());
        let is_dir = left_info
            .map(|info| info.is_dir)
            .or_else(|| right_info.map(|info| info.is_dir))
            .unwrap_or(false);
        stats.count(kind, is_dir);
        entries.push(FolderEntry {
            relative_path,
            kind,
            left: left_info.cloned(),
            right: right_info.cloned(),
        });
    }
    if options.detect_renames {
        entries = detect_renamed_files(entries, options, &encoding_rules)?;
        stats = FolderStats::default();
        for entry in &entries {
            stats.count(entry.kind, entry.is_dir());
        }
    }

    Ok(FolderComparison {
        left_root: left_root.to_path_buf(),
        right_root: right_root.to_path_buf(),
        entries,
        stats,
        options: options.clone(),
    })
}

/// Compares two directories using default options.
pub fn compare_folders_default(left_root: &Path, right_root: &Path) -> Result<FolderComparison> {
    compare_folders(left_root, right_root, &FolderOptions::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("fcompare-{tag}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn write(&self, relative: &str, contents: &[u8]) {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, contents).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup() -> (TempDir, TempDir) {
        let left = TempDir::new("left");
        let right = TempDir::new("right");
        left.write("same.txt", b"same");
        right.write("same.txt", b"same");
        left.write("changed.txt", b"left");
        right.write("changed.txt", b"rght");
        left.write("only-left.txt", b"left");
        right.write("only-right.txt", b"right");
        left.write("nested/deep/same.bin", &[1, 2, 3]);
        right.write("nested/deep/same.bin", &[1, 2, 3]);
        left.write("nested/only-left.txt", b"x");
        right.write("nested/deep/right-only.txt", b"y");
        (left, right)
    }

    #[test]
    fn filters_and_counts() {
        let (left, right) = setup();
        let comparison = compare_folders_default(&left.path, &right.path).unwrap();
        assert!(!comparison.is_identical());
        let find = |name: &str| {
            comparison
                .entries
                .iter()
                .find(|entry| entry.relative_path == name)
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        assert_eq!(find("same.txt").kind, EntryKind::Identical);
        assert_eq!(find("changed.txt").kind, EntryKind::Different);
        assert_eq!(find("only-left.txt").kind, EntryKind::LeftOnly);
        assert_eq!(find("only-right.txt").kind, EntryKind::RightOnly);
        assert_eq!(find("nested/only-left.txt").kind, EntryKind::LeftOnly);
        assert_eq!(
            find("nested/deep/right-only.txt").kind,
            EntryKind::RightOnly
        );
        assert_eq!(comparison.stats.different, 1);
        assert_eq!(comparison.stats.left_only, 2);
        assert_eq!(comparison.stats.right_only, 2);
        assert_eq!(comparison.stats.files, 4 + 3);
        let first = comparison.next_difference_row(None).unwrap();
        assert!(comparison.entries[first].kind.is_difference());
        assert_eq!(
            comparison.previous_difference_row(Some(0)),
            comparison.difference_indices().last().copied()
        );
    }

    #[test]
    fn non_recursive_only_sees_top_level() {
        let (left, right) = setup();
        let options = FolderOptions::default().with_recursive(false);
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        assert!(
            comparison
                .entries
                .iter()
                .all(|entry| !entry.relative_path.contains('/'))
        );
        assert!(
            comparison
                .entries
                .iter()
                .any(|entry| entry.relative_path == "nested" && entry.kind == EntryKind::Identical)
        );
    }

    #[test]
    fn hidden_and_excludes_are_skipped() {
        let (left, right) = setup();
        left.write(".hidden", b"x");
        right.write(".hidden", b"x");
        left.write("skip.log", b"x");
        right.write("skip.log", b"y");
        let options = FolderOptions::default().with_exclude("*.log");
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        assert!(
            comparison
                .entries
                .iter()
                .all(|entry| entry.relative_path != ".hidden")
        );
        assert!(
            comparison
                .entries
                .iter()
                .all(|entry| entry.relative_path != "skip.log")
        );
    }

    #[test]
    fn ignores_case_when_asked() {
        let left = TempDir::new("case-left");
        let right = TempDir::new("case-right");
        left.write("Readme.md", b"same");
        right.write("readme.md", b"same");
        let sensitive = compare_folders_default(&left.path, &right.path).unwrap();
        assert_eq!(sensitive.stats.left_only, 1);
        assert_eq!(sensitive.stats.right_only, 1);
        let options = FolderOptions::default().with_ignore_case(true);
        let insensitive = compare_folders(&left.path, &right.path, &options).unwrap();
        assert_eq!(insensitive.stats.identical, 1);
        assert_eq!(insensitive.entries[0].kind, EntryKind::Identical);
    }

    #[test]
    fn detects_type_mismatch() {
        let left = TempDir::new("type-left");
        let right = TempDir::new("type-right");
        left.write("thing", b"file");
        std::fs::create_dir_all(right.path.join("thing")).unwrap();
        let comparison = compare_folders_default(&left.path, &right.path).unwrap();
        let entry = comparison
            .entries
            .iter()
            .find(|e| e.relative_path == "thing")
            .unwrap();
        assert_eq!(entry.kind, EntryKind::TypeMismatch);
    }

    #[test]
    fn rejects_non_directory() {
        let left = TempDir::new("bad-left");
        left.write("file.txt", b"x");
        let right = TempDir::new("bad-right");
        let outcome = compare_folders_default(&left.path.join("file.txt"), &right.path);
        assert!(outcome.is_err());
    }

    #[test]
    fn identical_trees_are_identical() {
        let left = TempDir::new("same-left");
        let right = TempDir::new("same-right");
        left.write("a/b.txt", b"hello");
        right.write("a/b.txt", b"hello");
        let comparison = compare_folders_default(&left.path, &right.path).unwrap();
        assert!(comparison.is_identical());
        assert_eq!(comparison.next_difference_row(None), None);
    }

    #[test]
    fn rename_detection_is_opt_in_and_pairs_only_identical_files() {
        let left = TempDir::new("rename-left");
        let right = TempDir::new("rename-right");
        left.write("old/name.txt", b"identical bytes");
        right.write("new/name.txt", b"identical bytes");
        left.write("different-left.txt", b"same size");
        right.write("different-right.txt", b"same SIZE");

        let plain = compare_folders_default(&left.path, &right.path).unwrap();
        assert_eq!(plain.stats.left_only, 3);
        assert_eq!(plain.stats.right_only, 3);
        assert_eq!(plain.stats.renamed, 0);
        assert!(
            plain
                .entries
                .iter()
                .all(|entry| entry.kind != EntryKind::Renamed)
        );

        let options = FolderOptions::default().with_detect_renames(true);
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        assert_eq!(comparison.stats.total, 5);
        assert_eq!(comparison.stats.files, 3);
        assert_eq!(comparison.stats.directories, 2);
        assert_eq!(comparison.stats.renamed, 1);
        assert_eq!(comparison.stats.left_only, 2);
        assert_eq!(comparison.stats.right_only, 2);
        assert_eq!(comparison.stats.differences(), 5);
        let renamed = comparison
            .entries
            .iter()
            .find(|entry| entry.kind == EntryKind::Renamed)
            .unwrap();
        assert_eq!(renamed.relative_path, "old/name.txt → new/name.txt");
        assert_eq!(renamed.kind.label(), "Renamed");
        assert_eq!(renamed.kind.marker(), "↪");
        assert_eq!(renamed.left.as_ref().unwrap().relative_path, "old/name.txt");
        assert_eq!(
            renamed.right.as_ref().unwrap().relative_path,
            "new/name.txt"
        );
        assert_eq!(renamed.left.as_ref().unwrap().size, 15);
        assert!(!comparison.is_identical());
        assert_eq!(comparison.difference_indices().len(), 5);
    }

    #[test]
    fn rename_detection_pairs_each_file_at_most_once_deterministically() {
        let left = TempDir::new("rename-many-left");
        let right = TempDir::new("rename-many-right");
        left.write("a.txt", b"duplicate");
        left.write("b.txt", b"duplicate");
        left.write("c.txt", b"feline");
        right.write("y.txt", b"feline");
        right.write("x.txt", b"duplicate");
        right.write("w.txt", b"unique payload");

        let options = FolderOptions::default().with_detect_renames(true);
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        assert_eq!(comparison.stats.renamed, 2);
        assert_eq!(comparison.stats.left_only, 1);
        assert_eq!(comparison.stats.right_only, 1);
        let pairs: Vec<(&str, &str)> = comparison
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Renamed)
            .map(|entry| {
                (
                    entry.left.as_ref().unwrap().relative_path.as_str(),
                    entry.right.as_ref().unwrap().relative_path.as_str(),
                )
            })
            .collect();
        assert_eq!(pairs, vec![("a.txt", "x.txt"), ("c.txt", "y.txt")]);
        let remaining_left = comparison
            .entries
            .iter()
            .find(|entry| entry.kind == EntryKind::LeftOnly)
            .unwrap();
        assert_eq!(remaining_left.relative_path, "b.txt");
        let remaining_right = comparison
            .entries
            .iter()
            .find(|entry| entry.kind == EntryKind::RightOnly)
            .unwrap();
        assert_eq!(remaining_right.relative_path, "w.txt");
    }

    #[test]
    fn include_globs_filter_files_but_keep_directories_and_combine_with_excludes() {
        let left = TempDir::new("include-left");
        let right = TempDir::new("include-right");
        left.write("src/main.rs", b"fn main() {}");
        right.write("src/main.rs", b"fn main() {}");
        left.write("src/skip.rs", b"left");
        right.write("src/skip.rs", b"right");
        left.write("README.md", b"hello");
        right.write("README.md", b"HELLO");
        left.write("notes.txt", b"left only");
        right.write("notes.txt", b"right only");
        left.write("assets/logo.bin", b"not selected");
        right.write("assets/logo.bin", b"not selected");

        let options = FolderOptions::default()
            .with_include("*.md")
            .with_include("src/**/*.rs");
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        let paths: Vec<&str> = comparison
            .entries
            .iter()
            .map(|entry| entry.relative_path.as_str())
            .collect();
        assert!(paths.contains(&"README.md"));
        assert!(paths.contains(&"src/main.rs"));
        assert!(paths.contains(&"src/skip.rs"));
        assert!(paths.contains(&"src"));
        assert!(paths.contains(&"assets"));
        assert!(!paths.contains(&"notes.txt"));
        assert!(!paths.contains(&"assets/logo.bin"));
        assert_eq!(comparison.stats.files, 3);
        assert_eq!(comparison.stats.different, 2);

        let options = options.with_exclude("src/skip.rs");
        let comparison = compare_folders(&left.path, &right.path, &options).unwrap();
        let paths: Vec<&str> = comparison
            .entries
            .iter()
            .map(|entry| entry.relative_path.as_str())
            .collect();
        assert!(!paths.contains(&"src/skip.rs"));
        assert!(paths.contains(&"src/main.rs"));
        assert_eq!(comparison.stats.files, 2);
    }

    #[test]
    fn include_globs_respect_case_and_report_invalid_patterns() {
        let left = TempDir::new("include-case-left");
        let right = TempDir::new("include-case-right");
        left.write("README.MD", b"same");
        right.write("README.MD", b"same");

        let sensitive = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions::default().with_include("*.md"),
        )
        .unwrap();
        assert_eq!(sensitive.stats.files, 0);

        let insensitive = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions::default()
                .with_include("*.md")
                .with_ignore_case(true),
        )
        .unwrap();
        assert_eq!(insensitive.stats.identical, 1);
        assert_eq!(insensitive.entries[0].relative_path, "README.MD");

        let error = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions::default().with_include("["),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("invalid include pattern"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn explicit_text_encoding_compares_decoded_text_across_byte_encodings() {
        let left = TempDir::new("encoding-left");
        let right = TempDir::new("encoding-right");
        // Same UTF-16LE text, with a BOM on the right only. The byte sizes
        // differ, but decoding as UTF-16LE removes the BOM and matches.
        let mut text = Vec::new();
        for unit in "AB".encode_utf16() {
            text.extend_from_slice(&unit.to_le_bytes());
        }
        left.write("greeting.txt", &text);
        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend_from_slice(&text);
        right.write("greeting.txt", &with_bom);

        let bytes = compare_folders_default(&left.path, &right.path).unwrap();
        assert_eq!(bytes.stats.different, 1);

        let decoded = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions::default().with_text_encoding(TextEncodingChoice::Utf16Le),
        )
        .unwrap();
        assert_eq!(decoded.stats.identical, 1);
        assert_eq!(decoded.entries[0].kind, EntryKind::Identical);

        let mut different_text = Vec::new();
        for unit in "CD".encode_utf16() {
            different_text.extend_from_slice(&unit.to_le_bytes());
        }
        right.write("greeting.txt", &different_text);
        let different = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions::default().with_text_encoding(TextEncodingChoice::Utf16Le),
        )
        .unwrap();
        assert_eq!(different.stats.different, 1);
    }

    #[test]
    fn rename_detection_uses_explicit_text_encoding() {
        let left = TempDir::new("encoding-rename-left");
        let right = TempDir::new("encoding-rename-right");
        let mut text = Vec::new();
        for unit in "AB".encode_utf16() {
            text.extend_from_slice(&unit.to_le_bytes());
        }
        left.write("old.txt", &text);
        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend_from_slice(&text);
        right.write("new.txt", &with_bom);

        let plain = FolderOptions::default().with_detect_renames(true);
        let before = compare_folders(&left.path, &right.path, &plain).unwrap();
        assert_eq!(before.stats.renamed, 0);
        assert_eq!(before.stats.left_only, 1);
        assert_eq!(before.stats.right_only, 1);
        assert!(
            before
                .entries
                .iter()
                .all(|entry| entry.kind != EntryKind::Renamed)
        );

        let options = plain.with_text_encoding(TextEncodingChoice::Utf16Le);
        let after = compare_folders(&left.path, &right.path, &options).unwrap();
        assert_eq!(after.stats.renamed, 1);
        assert_eq!(after.stats.left_only, 0);
        assert_eq!(after.stats.right_only, 0);
        assert_eq!(after.stats.identical, 0);
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].relative_path, "old.txt → new.txt");
        assert_eq!(after.entries[0].kind, EntryKind::Renamed);
        assert_eq!(after.entries[0].left.as_ref().unwrap().size, 4);
        assert_eq!(after.entries[0].right.as_ref().unwrap().size, 6);
    }

    #[test]
    fn text_encoding_rules_parse_format_and_reject_invalid_entries() {
        let parsed =
            parse_text_encoding_rules("*.TXT = gbk, legacy/*.log=Shift_JIS;\n*.md=auto,, ")
                .unwrap();
        assert_eq!(
            parsed,
            vec![
                TextEncodingRule {
                    pattern: "*.TXT".into(),
                    encoding: TextEncodingChoice::Gb18030,
                },
                TextEncodingRule {
                    pattern: "legacy/*.log".into(),
                    encoding: TextEncodingChoice::ShiftJis,
                },
                TextEncodingRule {
                    pattern: "*.md".into(),
                    encoding: TextEncodingChoice::Auto,
                },
            ]
        );
        assert_eq!(
            format_text_encoding_rules(&parsed),
            "*.TXT=gb18030, legacy/*.log=shift-jis, *.md=auto"
        );
        assert!(parse_text_encoding_rules("  , ; \n").unwrap().is_empty());
        assert_eq!(
            TextEncodingChoice::from_name("GBK"),
            Some(TextEncodingChoice::Gb18030)
        );
        assert_eq!(
            TextEncodingChoice::from_name("windows1252"),
            Some(TextEncodingChoice::Windows1252)
        );
        assert_eq!(TextEncodingChoice::from_name("latin-9"), None);

        for (input, expected) in [
            ("*.txt", "expected PATTERN=ENCODING"),
            ("=gbk", "non-empty glob pattern"),
            ("*.txt=latin-9", "invalid encoding"),
            ("[=gbk", "invalid text encoding rule pattern"),
        ] {
            let error = parse_text_encoding_rules(input).unwrap_err().to_string();
            assert!(error.contains(expected), "input {input:?}: {error}");
        }
    }

    #[test]
    fn per_file_encoding_rules_choose_codecs_by_path_and_first_match() {
        let left = TempDir::new("encoding-rules-left");
        let right = TempDir::new("encoding-rules-right");
        let plain = [b'A', 0, b'B', 0];
        let with_bom = [0xFF, 0xFE, b'A', 0, b'B', 0];
        left.write("legacy/note.txt", &plain);
        right.write("legacy/note.txt", &with_bom);
        left.write("plain/note.txt", &plain);
        right.write("plain/note.txt", &with_bom);

        let bytes = compare_folders_default(&left.path, &right.path).unwrap();
        // Two shared directories count as identical; both files differ by bytes.
        assert_eq!(bytes.stats.identical, 2);
        assert_eq!(bytes.stats.different, 2);

        let rules = parse_text_encoding_rules("legacy/*.txt=utf-16le, *.txt=gb18030").unwrap();
        let by_rule = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions {
                text_encoding_rules: rules.clone(),
                ..FolderOptions::default()
            },
        )
        .unwrap();
        let kind_of = |comparison: &FolderComparison, path: &str| {
            comparison
                .entries
                .iter()
                .find(|entry| entry.relative_path == path)
                .unwrap()
                .kind
        };
        assert_eq!(kind_of(&by_rule, "legacy/note.txt"), EntryKind::Identical);
        assert_eq!(kind_of(&by_rule, "plain/note.txt"), EntryKind::Different);

        // First matching rule wins: generic *.txt before the specific path rule
        // makes the legacy file decode as GB18030 and differ.
        let reversed = parse_text_encoding_rules("*.txt=gb18030, legacy/*.txt=utf-16le").unwrap();
        let reversed_comparison = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions {
                text_encoding_rules: reversed,
                ..FolderOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            kind_of(&reversed_comparison, "legacy/note.txt"),
            EntryKind::Different
        );

        // A per-file `auto` rule opts that file out of the folder-wide UTF-16
        // decoding and returns to byte-exact comparison.
        let optout = parse_text_encoding_rules("plain/*.txt=auto").unwrap();
        let optout_comparison = compare_folders(
            &left.path,
            &right.path,
            &FolderOptions {
                text_encoding: TextEncodingChoice::Utf16Le,
                text_encoding_rules: optout,
                ..FolderOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            kind_of(&optout_comparison, "legacy/note.txt"),
            EntryKind::Identical
        );
        assert_eq!(
            kind_of(&optout_comparison, "plain/note.txt"),
            EntryKind::Different
        );
    }

    #[test]
    fn rename_detection_decodes_each_side_with_its_matching_rule() {
        let left = TempDir::new("encoding-rules-rename-left");
        let right = TempDir::new("encoding-rules-rename-right");
        let gbk_chinese = [0xD6, 0xD0, 0xCE, 0xC4];
        let utf8_chinese = "中文".as_bytes();
        left.write("old.gbk", &gbk_chinese);
        right.write("new.utf8", utf8_chinese);

        let plain = FolderOptions::default().with_detect_renames(true);
        let before = compare_folders(&left.path, &right.path, &plain).unwrap();
        assert_eq!(before.stats.renamed, 0);
        assert_eq!(before.stats.left_only, 1);
        assert_eq!(before.stats.right_only, 1);

        let options = FolderOptions {
            detect_renames: true,
            text_encoding_rules: parse_text_encoding_rules("*.gbk=gb18030, *.utf8=utf-8").unwrap(),
            ..FolderOptions::default()
        };
        let after = compare_folders(&left.path, &right.path, &options).unwrap();
        assert_eq!(after.stats.renamed, 1);
        assert_eq!(after.stats.left_only, 0);
        assert_eq!(after.stats.right_only, 0);
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].relative_path, "old.gbk → new.utf8");
        assert_eq!(after.entries[0].kind, EntryKind::Renamed);
    }
}
