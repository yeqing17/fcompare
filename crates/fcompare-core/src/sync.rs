//! Previewable folder synchronisation.
//!
//! A [`SyncPlan`] is built from a completed [`FolderComparison`] and is a pure
//! description of the file-system changes needed to make one side match the
//! other. Nothing is written until [`apply_sync`] is called explicitly.
//!
//! Safety properties:
//! * only entries from the comparison are touched (excluded or hidden names
//!   are not swept up implicitly);
//! * type mismatches (a directory on one side and a file on the other) are
//!   reported as skipped instead of being replaced destructively;
//! * copies, overwrites and renames run before deletions, and deletions are
//!   skipped entirely when any of those operations fails;
//! * when rename detection is enabled, one-way syncs rename the destination
//!   copy to its matching name instead of deleting and copying the same bytes;
//!   a two-way sync leaves those ambiguous pairs for manual review;
//! * a directory is removed with `remove_dir` rather than `remove_dir_all`, so
//!   an unexpected leftover file makes the delete fail instead of being lost.

use std::cmp::Reverse;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::folder::{EntryKind, FileInfo, FolderComparison, FolderEntry};

/// The direction in which a sync plan makes the two folders match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncDirection {
    /// Make the right folder match the left folder.
    #[default]
    LeftToRight,
    /// Make the left folder match the right folder.
    RightToLeft,
    /// Update both folders in place: copy missing entries to the other side and
    /// copy the newer version over the older one. Differences whose
    /// modification times are equal or unavailable are left for manual review.
    BothWays,
}

impl SyncDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftToRight => "Left → Right",
            Self::RightToLeft => "Left ← Right",
            Self::BothWays => "Left ↔ Right",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::LeftToRight => "Make the right folder match the left folder.",
            Self::RightToLeft => "Make the left folder match the right folder.",
            Self::BothWays => {
                "Copy newer files both ways and fill in missing entries; keep both folders."
            }
        }
    }
}

/// One operation in a sync plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncActionKind {
    /// Create a directory that is missing on the destination side.
    CreateDirectory,
    /// Copy a file that exists only on the source side.
    Copy,
    /// Replace an existing, differing file with the source file.
    Overwrite,
    /// Rename an existing destination file to its content-equal source name.
    Rename,
    /// Remove an entry that exists only on the destination side.
    Delete,
}

impl SyncActionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::CreateDirectory => "Create folder",
            Self::Copy => "Copy",
            Self::Overwrite => "Overwrite",
            Self::Rename => "Rename",
            Self::Delete => "Delete",
        }
    }

    pub fn is_write(self) -> bool {
        matches!(self, Self::Copy | Self::Overwrite)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncAction {
    pub kind: SyncActionKind,
    /// Display path of the entry, using `/` separators.
    pub relative_path: String,
    /// Source file for `Copy` and `Overwrite`; the existing destination file
    /// for `Rename`.
    pub source: Option<PathBuf>,
    /// Destination path for every kind of action.
    pub target: PathBuf,
    /// Source kind for copies/overwrites; destination kind for deletes.
    pub is_dir: bool,
    /// Source file size for copies and overwrites.
    pub bytes: u64,
}

impl SyncAction {
    /// A short human-readable line for previews.
    pub fn display_line(&self) -> String {
        let noun = if self.is_dir { "folder" } else { "file" };
        match self.kind {
            SyncActionKind::CreateDirectory => format!("create folder   {}", self.relative_path),
            SyncActionKind::Copy | SyncActionKind::Overwrite | SyncActionKind::Rename => {
                format!("{} {noun:<9} {}", self.kind.label(), self.relative_path)
            }
            SyncActionKind::Delete => {
                format!("delete {noun:<9} {}", self.relative_path)
            }
        }
    }
}

/// A complete, read-only preview of what a one-way sync would do.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncPlan {
    pub direction: SyncDirection,
    pub actions: Vec<SyncAction>,
    /// Directory/file type mismatches are never modified automatically.
    pub untouched_type_mismatches: Vec<String>,
    /// Differing files whose modification times are missing or equal. A
    /// two-way plan cannot tell which side is newer, so these stay untouched.
    #[serde(default)]
    pub unresolved_differences: Vec<String>,
    /// Content-identical renamed pairs not converted into a one-way rename
    /// action (always the case for two-way plans) and left for manual review.
    #[serde(default)]
    pub renamed_differences: Vec<String>,
}

impl SyncPlan {
    /// Build a plan from an existing folder comparison.
    ///
    /// The plan follows the comparison's filters and recursion setting: hidden
    /// or excluded entries are never copied or deleted implicitly. Callers
    /// should normally require a recursive comparison before applying a plan.
    pub fn from_comparison(comparison: &FolderComparison, direction: SyncDirection) -> Self {
        let ignore_case = comparison.options.ignore_case;
        let normalize = |path: &str| {
            let replaced = path.replace('\\', "/");
            if ignore_case {
                replaced.to_lowercase()
            } else {
                replaced
            }
        };

        let mut untouched_type_mismatches = Vec::new();
        let mut unresolved_differences = Vec::new();
        let mut renamed_differences = Vec::new();
        let mut blocked: Vec<String> = Vec::new();
        for entry in &comparison.entries {
            if entry.kind != EntryKind::TypeMismatch {
                continue;
            }
            untouched_type_mismatches.push(entry.relative_path.clone());
            for info in [entry.left.as_ref(), entry.right.as_ref()]
                .into_iter()
                .flatten()
            {
                blocked.push(normalize(&info.relative_path));
            }
        }
        let blocked_by_mismatch = |entry: &FolderEntry| {
            [entry.left.as_ref(), entry.right.as_ref()]
                .into_iter()
                .flatten()
                .any(|info| {
                    let path = normalize(&info.relative_path);
                    blocked.iter().any(|prefix| under_prefix(&path, prefix))
                })
        };

        let mut actions = Vec::new();
        for entry in &comparison.entries {
            let blocked_entry = blocked_by_mismatch(entry);
            if entry.kind == EntryKind::Renamed {
                let (Some(left_info), Some(right_info)) =
                    (entry.left.as_ref(), entry.right.as_ref())
                else {
                    continue;
                };
                // A rename is only unambiguous for a one-way mirror: the
                // destination copy is moved to the source's path. In two-way
                // mode there is no safe choice between the two names.
                if blocked_entry
                    || direction == SyncDirection::BothWays
                    || left_info.is_dir
                    || right_info.is_dir
                {
                    renamed_differences.push(entry.relative_path.clone());
                    continue;
                }
                let (from, to, destination_root) = match direction {
                    SyncDirection::LeftToRight => (right_info, left_info, &comparison.right_root),
                    SyncDirection::RightToLeft => (left_info, right_info, &comparison.left_root),
                    SyncDirection::BothWays => continue,
                };
                actions.push(SyncAction {
                    kind: SyncActionKind::Rename,
                    relative_path: format!("{} → {}", from.relative_path, to.relative_path),
                    source: Some(from.path.clone()),
                    target: destination_root.join(&to.relative_path),
                    is_dir: false,
                    bytes: 0,
                });
                continue;
            }
            if !matches!(
                entry.kind,
                EntryKind::Different | EntryKind::LeftOnly | EntryKind::RightOnly
            ) || blocked_entry
            {
                continue;
            }
            let left = entry.left.as_ref();
            let right = entry.right.as_ref();
            match (direction, entry.kind) {
                (SyncDirection::LeftToRight, EntryKind::LeftOnly) => {
                    if let Some(info) = left {
                        push_create_or_copy(
                            &mut actions,
                            info,
                            comparison.right_root.join(&info.relative_path),
                        );
                    }
                }
                (SyncDirection::LeftToRight, EntryKind::RightOnly) => {
                    if let Some(info) = right {
                        push_delete(&mut actions, info);
                    }
                }
                (SyncDirection::LeftToRight, EntryKind::Different) => {
                    if let (Some(source), Some(target)) = (left, right)
                        && !source.is_dir
                        && !target.is_dir
                    {
                        actions.push(SyncAction {
                            kind: SyncActionKind::Overwrite,
                            relative_path: source.relative_path.clone(),
                            source: Some(source.path.clone()),
                            target: target.path.clone(),
                            is_dir: false,
                            bytes: source.size,
                        });
                    }
                }
                (SyncDirection::RightToLeft, EntryKind::RightOnly) => {
                    if let Some(info) = right {
                        push_create_or_copy(
                            &mut actions,
                            info,
                            comparison.left_root.join(&info.relative_path),
                        );
                    }
                }
                (SyncDirection::RightToLeft, EntryKind::LeftOnly) => {
                    if let Some(info) = left {
                        push_delete(&mut actions, info);
                    }
                }
                (SyncDirection::RightToLeft, EntryKind::Different) => {
                    if let (Some(source), Some(target)) = (right, left)
                        && !source.is_dir
                        && !target.is_dir
                    {
                        actions.push(SyncAction {
                            kind: SyncActionKind::Overwrite,
                            relative_path: source.relative_path.clone(),
                            source: Some(source.path.clone()),
                            target: target.path.clone(),
                            is_dir: false,
                            bytes: source.size,
                        });
                    }
                }
                (SyncDirection::BothWays, EntryKind::LeftOnly) => {
                    if let Some(info) = left {
                        push_create_or_copy(
                            &mut actions,
                            info,
                            comparison.right_root.join(&info.relative_path),
                        );
                    }
                }
                (SyncDirection::BothWays, EntryKind::RightOnly) => {
                    if let Some(info) = right {
                        push_create_or_copy(
                            &mut actions,
                            info,
                            comparison.left_root.join(&info.relative_path),
                        );
                    }
                }
                (SyncDirection::BothWays, EntryKind::Different) => {
                    let (Some(left_info), Some(right_info)) = (left, right) else {
                        continue;
                    };
                    if left_info.is_dir || right_info.is_dir {
                        continue;
                    }
                    match (left_info.modified, right_info.modified) {
                        (Some(left_time), Some(right_time)) if left_time > right_time => {
                            actions.push(overwrite_action(left_info, right_info));
                        }
                        (Some(left_time), Some(right_time)) if right_time > left_time => {
                            actions.push(overwrite_action(right_info, left_info));
                        }
                        _ => unresolved_differences.push(entry.relative_path.clone()),
                    }
                }
                _ => {}
            }
        }

        Self {
            direction,
            actions,
            untouched_type_mismatches,
            unresolved_differences,
            renamed_differences,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn count(&self, kind: SyncActionKind) -> usize {
        self.actions.iter().filter(|a| a.kind == kind).count()
    }

    pub fn files_to_write(&self) -> usize {
        self.actions.iter().filter(|a| a.kind.is_write()).count()
    }

    pub fn deletions(&self) -> usize {
        self.count(SyncActionKind::Delete)
    }

    pub fn has_destructive_actions(&self) -> bool {
        self.actions.iter().any(|a| {
            matches!(
                a.kind,
                SyncActionKind::Overwrite | SyncActionKind::Rename | SyncActionKind::Delete
            )
        })
    }

    pub fn bytes_to_write(&self) -> u64 {
        self.actions
            .iter()
            .filter(|a| a.kind.is_write())
            .map(|a| a.bytes)
            .sum()
    }
}

fn push_create_or_copy(actions: &mut Vec<SyncAction>, info: &FileInfo, target: PathBuf) {
    actions.push(SyncAction {
        kind: if info.is_dir {
            SyncActionKind::CreateDirectory
        } else {
            SyncActionKind::Copy
        },
        relative_path: info.relative_path.clone(),
        source: (!info.is_dir).then(|| info.path.clone()),
        target,
        is_dir: info.is_dir,
        bytes: if info.is_dir { 0 } else { info.size },
    });
}

fn push_delete(actions: &mut Vec<SyncAction>, info: &FileInfo) {
    actions.push(SyncAction {
        kind: SyncActionKind::Delete,
        relative_path: info.relative_path.clone(),
        source: None,
        target: info.path.clone(),
        is_dir: info.is_dir,
        bytes: if info.is_dir { 0 } else { info.size },
    });
}

fn overwrite_action(source: &FileInfo, target: &FileInfo) -> SyncAction {
    SyncAction {
        kind: SyncActionKind::Overwrite,
        relative_path: source.relative_path.clone(),
        source: Some(source.path.clone()),
        target: target.path.clone(),
        is_dir: false,
        bytes: source.size,
    }
}

fn under_prefix(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Build a sync plan from a folder comparison.
pub fn plan_sync(comparison: &FolderComparison, direction: SyncDirection) -> SyncPlan {
    SyncPlan::from_comparison(comparison, direction)
}

/// Result of applying a plan. Errors are collected rather than short-circuiting
/// so the user can see every operation that failed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOutcome {
    pub copied_files: usize,
    pub overwritten_files: usize,
    #[serde(default)]
    pub renamed_files: usize,
    pub created_directories: usize,
    pub deleted_files: usize,
    pub deleted_directories: usize,
    pub bytes_written: u64,
    /// Entries that were already gone or already correct when reached.
    pub skipped: usize,
    /// No deletions were attempted because a copy or overwrite failed first.
    pub deletions_skipped: bool,
    pub errors: Vec<String>,
}

impl SyncOutcome {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn changed_entries(&self) -> usize {
        self.copied_files
            + self.overwritten_files
            + self.renamed_files
            + self.created_directories
            + self.deleted_files
            + self.deleted_directories
    }
}

/// A complete safety snapshot of the destination folder, taken immediately
/// before a sync was applied. It can be passed to [`restore_sync_backup`] to
/// return the destination to its exact pre-sync contents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBackup {
    /// The destination folder this snapshot belongs to.
    pub target_root: PathBuf,
    /// The folder containing the copied pre-sync tree.
    pub snapshot_dir: PathBuf,
    /// Number of files and folders copied into the snapshot.
    pub entry_count: usize,
}

/// Suffix of the small JSON manifest written beside each safety snapshot.
///
/// The manifest makes saved snapshots discoverable again after the app is
/// restarted. Legacy snapshot folders without a manifest are left alone and
/// are not listed as restore points.
pub const SYNC_BACKUP_METADATA_SUFFIX: &str = ".fcompare-backup.json";

/// Metadata for one saved sync restore point.
///
/// A two-way sync produces one record per target folder; records made by the
/// same sync share a [`group`](Self::group) value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncBackupRecord {
    pub backup: SyncBackup,
    pub created_at_ms: u64,
    pub group: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SyncBackupFile {
    path: PathBuf,
    bytes: u64,
    sha256: String,
}

/// Content digest recorded when a snapshot is created. Restoring re-hashes the
/// snapshot and rejects any added, removed or modified entry before the live
/// target is touched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SyncBackupIntegrity {
    directories: Vec<PathBuf>,
    files: Vec<SyncBackupFile>,
}

#[derive(Serialize, Deserialize)]
struct SyncBackupManifest {
    version: u32,
    created_at_ms: u64,
    group: String,
    target_root: PathBuf,
    entry_count: usize,
    /// Absent in manifests written before integrity verification existed.
    #[serde(default)]
    integrity: Option<SyncBackupIntegrity>,
}

/// Summary of a completed restore from a [`SyncBackup`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncUndoOutcome {
    pub restored_entries: usize,
}

/// Apply a sync plan to the file system.
///
/// Execution order is: create folders, copy/overwrite files, rename files,
/// then delete destination-only entries (files before folders, deepest folder
/// first). If any copy, overwrite or rename fails, the deletion phase is
/// skipped. There is no rollback and no automatic backup: the desktop UI asks
/// for explicit confirmation before calling this function.
pub fn apply_sync(plan: &SyncPlan) -> SyncOutcome {
    let mut outcome = SyncOutcome::default();

    let mut creates: Vec<&SyncAction> = plan
        .actions
        .iter()
        .filter(|a| a.kind == SyncActionKind::CreateDirectory)
        .collect();
    creates.sort_by_key(|a| a.target.components().count());
    for action in creates {
        if action.target.is_dir() {
            outcome.skipped += 1;
            continue;
        }
        if action.target.exists() {
            outcome.errors.push(format!(
                "{} exists and is not a directory",
                action.target.display()
            ));
            continue;
        }
        match fs::create_dir_all(&action.target) {
            Ok(()) => outcome.created_directories += 1,
            Err(error) => outcome.errors.push(format!(
                "create folder {}: {error}",
                action.target.display()
            )),
        }
    }

    let mut writes: Vec<&SyncAction> = plan.actions.iter().filter(|a| a.kind.is_write()).collect();
    writes.sort_by_key(|a| a.target.components().count());
    for action in writes {
        let Some(source) = action.source.as_deref() else {
            outcome
                .errors
                .push(format!("{} has no source file", action.relative_path));
            continue;
        };
        if action.is_dir {
            outcome.errors.push(format!(
                "{}: directory copies are not supported",
                action.relative_path
            ));
            continue;
        }
        if let Some(parent) = action.target.parent()
            && !parent.is_dir()
        {
            match fs::create_dir_all(parent) {
                Ok(()) => outcome.created_directories += 1,
                Err(error) => {
                    outcome.errors.push(format!(
                        "create parent folder {}: {error}",
                        parent.display()
                    ));
                    continue;
                }
            }
        }
        match fs::copy(source, &action.target) {
            Ok(bytes) => {
                outcome.bytes_written += bytes;
                match action.kind {
                    SyncActionKind::Copy => outcome.copied_files += 1,
                    SyncActionKind::Overwrite => outcome.overwritten_files += 1,
                    _ => {}
                }
            }
            Err(error) => outcome.errors.push(format!(
                "{} {} → {}: {error}",
                action.kind.label().to_lowercase(),
                source.display(),
                action.target.display()
            )),
        }
    }

    let renames: Vec<&SyncAction> = plan
        .actions
        .iter()
        .filter(|a| a.kind == SyncActionKind::Rename)
        .collect();
    for action in renames {
        let Some(source) = action.source.as_deref() else {
            outcome
                .errors
                .push(format!("{} has no source file", action.relative_path));
            continue;
        };
        if action.is_dir {
            outcome.errors.push(format!(
                "{}: directory renames are not supported",
                action.relative_path
            ));
            continue;
        }
        if action.target.exists() {
            outcome.errors.push(format!(
                "rename {} → {}: destination already exists",
                source.display(),
                action.target.display()
            ));
            continue;
        }
        if let Some(parent) = action.target.parent()
            && !parent.is_dir()
        {
            if let Err(error) = fs::create_dir_all(parent) {
                outcome.errors.push(format!(
                    "create parent folder {}: {error}",
                    parent.display()
                ));
                continue;
            }
            outcome.created_directories += 1;
        }
        match fs::rename(source, &action.target) {
            Ok(()) => outcome.renamed_files += 1,
            Err(error) => outcome.errors.push(format!(
                "rename {} → {}: {error}",
                source.display(),
                action.target.display()
            )),
        }
    }

    let deletes: Vec<&SyncAction> = plan
        .actions
        .iter()
        .filter(|a| a.kind == SyncActionKind::Delete)
        .collect();
    if deletes.is_empty() {
        return outcome;
    }
    if !outcome.errors.is_empty() {
        outcome.deletions_skipped = true;
        outcome.errors.push(
            "Deletion phase skipped because an earlier copy, overwrite or rename failed; no files were deleted."
                .to_owned(),
        );
        return outcome;
    }

    for action in deletes.iter().filter(|a| !a.is_dir) {
        match fs::remove_file(&action.target) {
            Ok(()) => outcome.deleted_files += 1,
            Err(error) if error.kind() == ErrorKind::NotFound => outcome.skipped += 1,
            Err(error) => outcome
                .errors
                .push(format!("delete file {}: {error}", action.target.display())),
        }
    }

    let mut directories: Vec<&SyncAction> = deletes.into_iter().filter(|a| a.is_dir).collect();
    directories.sort_by_key(|a| Reverse(a.target.components().count()));
    for action in directories {
        match fs::remove_dir(&action.target) {
            Ok(()) => outcome.deleted_directories += 1,
            Err(error) if error.kind() == ErrorKind::NotFound => outcome.skipped += 1,
            Err(error) => outcome.errors.push(format!(
                "delete folder {}: {error}",
                action.target.display()
            )),
        }
    }

    outcome
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn backup_metadata_path(snapshot_dir: &Path) -> PathBuf {
    let name = snapshot_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("sync-backup");
    snapshot_dir.with_file_name(format!("{name}{SYNC_BACKUP_METADATA_SUFFIX}"))
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path)
        .map_err(|error| format!("open {} for hashing: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("read {} for hashing: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Walk a snapshot without following links and record every folder and file,
/// including a SHA-256 digest per file. Entries are visited in file-name order
/// so the result is deterministic and directly comparable with a later re-scan.
fn collect_snapshot_integrity(root: &Path) -> Result<SyncBackupIntegrity, String> {
    fn walk(
        root: &Path,
        folder: &Path,
        directories: &mut Vec<PathBuf>,
        files: &mut Vec<SyncBackupFile>,
    ) -> Result<(), String> {
        let entries = fs::read_dir(folder)
            .map_err(|error| format!("read snapshot folder {}: {error}", folder.display()))?;
        let mut entries = entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("read snapshot folder {}: {error}", folder.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("inspect snapshot entry {}: {error}", path.display()))?;
            let relative = path
                .strip_prefix(root)
                .map_err(|error| format!("snapshot path {}: {error}", path.display()))?
                .to_path_buf();
            if file_type.is_dir() {
                directories.push(relative);
                walk(root, &path, directories, files)?;
            } else if file_type.is_file() {
                let bytes = entry
                    .metadata()
                    .map_err(|error| format!("stat snapshot file {}: {error}", path.display()))?
                    .len();
                let sha256 = sha256_file(&path)?;
                files.push(SyncBackupFile {
                    path: relative,
                    bytes,
                    sha256,
                });
            } else {
                return Err(format!(
                    "safety snapshot contains an unsupported entry (not a regular file or folder): {}",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    let mut directories = Vec::new();
    let mut files = Vec::new();
    walk(root, root, &mut directories, &mut files)?;
    Ok(SyncBackupIntegrity { directories, files })
}

/// Verify that a snapshot still matches its manifest before it may be listed as
/// a usable restore point or restored over a live folder.
fn verify_sync_backup_snapshot(backup: &SyncBackup) -> Result<(), String> {
    let snapshot = fs::canonicalize(&backup.snapshot_dir).map_err(|error| {
        format!(
            "locate safety snapshot {}: {error}",
            backup.snapshot_dir.display()
        )
    })?;
    if !snapshot.is_dir() {
        return Err(format!(
            "safety snapshot is not a folder: {}",
            backup.snapshot_dir.display()
        ));
    }
    let metadata_path = backup_metadata_path(&backup.snapshot_dir);
    let raw = fs::read(&metadata_path).map_err(|error| {
        format!(
            "safety snapshot metadata is missing or unreadable at {}: {error}",
            metadata_path.display()
        )
    })?;
    let manifest: SyncBackupManifest = serde_json::from_slice(&raw).map_err(|error| {
        format!(
            "safety snapshot metadata is invalid at {}: {error}",
            metadata_path.display()
        )
    })?;
    if manifest.version != 1 || manifest.group.is_empty() || manifest.created_at_ms == 0 {
        return Err(format!(
            "safety snapshot metadata is invalid or unsupported at {}",
            metadata_path.display()
        ));
    }
    if readable_path(&manifest.target_root) != readable_path(&backup.target_root) {
        return Err(format!(
            "safety snapshot {} does not belong to target folder {}",
            backup.snapshot_dir.display(),
            backup.target_root.display()
        ));
    }
    let actual = collect_snapshot_integrity(&snapshot)?;
    let actual_count = actual.directories.len() + actual.files.len();
    if actual_count != manifest.entry_count || backup.entry_count != manifest.entry_count {
        return Err(format!(
            "safety snapshot is incomplete: metadata records {} entries, current snapshot has {}; refusing to restore",
            manifest.entry_count, actual_count
        ));
    }
    if let Some(expected) = manifest.integrity.as_ref()
        && expected != &actual
    {
        return Err(
            "safety snapshot integrity check failed: backup content changed after it was created; refusing to restore"
                .to_owned(),
        );
    }
    Ok(())
}

fn write_backup_manifest(
    backup: &SyncBackup,
    created_at_ms: u64,
    group: &str,
) -> Result<(), String> {
    let integrity = collect_snapshot_integrity(&backup.snapshot_dir)?;
    let actual_count = integrity.directories.len() + integrity.files.len();
    if actual_count != backup.entry_count {
        return Err(format!(
            "safety snapshot is incomplete: recorded {} entries while copying, found {actual_count}",
            backup.entry_count
        ));
    }
    let manifest = SyncBackupManifest {
        version: 1,
        created_at_ms,
        group: group.to_owned(),
        target_root: backup.target_root.clone(),
        entry_count: backup.entry_count,
        integrity: Some(integrity),
    };
    let bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("encode sync backup metadata: {error}"))?;
    let path = backup_metadata_path(&backup.snapshot_dir);
    fs::write(&path, bytes)
        .map_err(|error| format!("write sync backup metadata {}: {error}", path.display()))
}

fn remove_backup_artifacts(backups: &[SyncBackup]) {
    for backup in backups {
        let _ = fs::remove_dir_all(&backup.snapshot_dir);
        let _ = fs::remove_file(backup_metadata_path(&backup.snapshot_dir));
    }
}

/// List saved sync restore points under `snapshot_parent`, newest first.
///
/// Only complete snapshot folders with a readable manifest are returned.
/// Malformed, partly written, missing and legacy entries are ignored rather
/// than making the whole list unavailable. Listing is read-only.
pub fn list_sync_backup_records(snapshot_parent: &Path) -> Vec<SyncBackupRecord> {
    let Ok(entries) = fs::read_dir(snapshot_parent) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let metadata_path = entry.path();
        if !metadata_path.is_file() {
            continue;
        }
        let Some(file_name) = metadata_path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(snapshot_name) = file_name.strip_suffix(SYNC_BACKUP_METADATA_SUFFIX) else {
            continue;
        };
        if snapshot_name.is_empty() {
            continue;
        }
        let Ok(raw) = fs::read(&metadata_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<SyncBackupManifest>(&raw) else {
            continue;
        };
        if manifest.version != 1 || manifest.group.is_empty() || manifest.created_at_ms == 0 {
            continue;
        }
        let snapshot_dir = metadata_path.with_file_name(snapshot_name);
        if !snapshot_dir.is_dir() {
            continue;
        }
        let backup = SyncBackup {
            target_root: readable_path(&manifest.target_root),
            snapshot_dir: readable_path(&snapshot_dir),
            entry_count: manifest.entry_count,
        };
        if verify_sync_backup_snapshot(&backup).is_err() {
            continue;
        }
        records.push(SyncBackupRecord {
            backup,
            created_at_ms: manifest.created_at_ms,
            group: manifest.group,
        });
    }
    records.sort_by(|left, right| {
        right
            .created_at_ms
            .cmp(&left.created_at_ms)
            .then_with(|| left.backup.snapshot_dir.cmp(&right.backup.snapshot_dir))
    });
    records
}

/// Return the saved restore points that a retention pass would remove.
///
/// Restore points are counted in sync sets (`SyncBackupRecord::group`), the
/// same unit used by undo and paired restore. The newest `keep_groups` sets
/// are kept as a whole; every record in an older set is returned, so a
/// two-way sync is never split between kept and removed folders. This is a
/// pure planning function and never touches the file system.
pub fn sync_backup_prune_candidates(
    records: &[SyncBackupRecord],
    keep_groups: usize,
) -> Vec<SyncBackupRecord> {
    use std::collections::{BTreeMap, BTreeSet};

    let mut groups: BTreeMap<&str, u64> = BTreeMap::new();
    for record in records {
        groups
            .entry(record.group.as_str())
            .and_modify(|created| *created = (*created).max(record.created_at_ms))
            .or_insert(record.created_at_ms);
    }
    let mut ordered: Vec<(&str, u64)> = groups.into_iter().collect();
    ordered.sort_by(|(left_group, left_time), (right_group, right_time)| {
        right_time
            .cmp(left_time)
            .then_with(|| left_group.cmp(right_group))
    });
    let removable: BTreeSet<&str> = ordered
        .into_iter()
        .skip(keep_groups)
        .map(|(group, _)| group)
        .collect();
    records
        .iter()
        .filter(|record| removable.contains(record.group.as_str()))
        .cloned()
        .collect()
}

/// Counts returned after an explicit retention pass removed old snapshots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncPruneOutcome {
    pub removed_groups: usize,
    pub removed_snapshots: usize,
    pub kept_groups: usize,
    pub kept_snapshots: usize,
}

/// Delete old sync restore points while keeping the newest `keep_groups` sync
/// sets, using the same grouping rules as [`sync_backup_prune_candidates`].
///
/// Only records that have a valid manifest and an existing snapshot folder are
/// considered. Legacy snapshot folders and malformed manifests without a
/// readable record are left untouched. Each snapshot is validated to be a
/// direct, non-symlink child of `snapshot_parent` before it is removed. The
/// folder is deleted before its manifest so an interrupted pass never turns a
/// partly deleted folder into a restorable record. There is no transaction:
/// if a later removal fails, the error reports how many were already removed.
pub fn prune_sync_backups(
    snapshot_parent: &Path,
    keep_groups: usize,
) -> Result<SyncPruneOutcome, String> {
    use std::collections::BTreeSet;

    let parent = fs::canonicalize(snapshot_parent).map_err(|error| {
        format!(
            "locate backup folder {}: {error}",
            snapshot_parent.display()
        )
    })?;
    if !parent.is_dir() {
        return Err(format!(
            "backup location is not a folder: {}",
            snapshot_parent.display()
        ));
    }
    let records = list_sync_backup_records(&parent);
    let candidates = sync_backup_prune_candidates(&records, keep_groups);
    let kept_snapshots = records.len().saturating_sub(candidates.len());
    let mut removed_groups: BTreeSet<String> = BTreeSet::new();
    let mut removed_snapshots = 0usize;

    for record in &candidates {
        let snapshot = &record.backup.snapshot_dir;
        let snapshot_parent = snapshot.parent().ok_or_else(|| {
            format!(
                "refusing to prune a restore point without a parent folder: {}",
                snapshot.display()
            )
        })?;
        if fs::canonicalize(snapshot_parent).ok().as_deref() != Some(parent.as_path()) {
            return Err(format!(
                "refusing to prune a restore point outside the backup folder: {}",
                snapshot.display()
            ));
        }
        let metadata = fs::symlink_metadata(snapshot).map_err(|error| {
            format!(
                "inspect snapshot {} before pruning: {error}",
                snapshot.display()
            )
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(format!(
                "refusing to prune a restore point that is not a real folder: {}",
                snapshot.display()
            ));
        }
        let canonical_snapshot = fs::canonicalize(snapshot).map_err(|error| {
            format!(
                "locate snapshot {} before pruning: {error}",
                snapshot.display()
            )
        })?;
        if canonical_snapshot.parent() != Some(parent.as_path()) {
            return Err(format!(
                "refusing to prune a linked restore point: {}",
                snapshot.display()
            ));
        }
        if let Err(error) = fs::remove_dir_all(&canonical_snapshot) {
            return Err(format!(
                "remove snapshot {}: {error}; {removed_snapshots} snapshot(s) from {} sync set(s) were already removed",
                snapshot.display(),
                removed_groups.len()
            ));
        }
        let manifest = backup_metadata_path(&canonical_snapshot);
        match fs::remove_file(&manifest) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "snapshot {} was removed but its metadata could not be deleted: {error}; {removed_snapshots} snapshot(s) from {} sync set(s) were already removed",
                    snapshot.display(),
                    removed_groups.len()
                ));
            }
        }
        removed_snapshots += 1;
        removed_groups.insert(record.group.clone());
    }

    let kept_groups = records
        .iter()
        .filter(|record| !removed_groups.contains(&record.group))
        .map(|record| record.group.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    Ok(SyncPruneOutcome {
        removed_groups: removed_groups.len(),
        removed_snapshots,
        kept_groups,
        kept_snapshots,
    })
}

/// Remove the Windows verbatim prefix (`\\?\`) from an absolute path so it
/// stays readable when shown in the UI or persisted in a backup handle.
fn readable_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix("\\\\?\\") {
        Some(stripped) => PathBuf::from(stripped),
        None => path.to_path_buf(),
    }
}

/// Create a fresh, empty directory with a unique timestamped name under
/// `parent`. The caller must already have created `parent`.
fn fresh_directory(parent: &Path, stem: &str) -> Result<PathBuf, String> {
    let stamp = now_millis();
    for attempt in 0..1000u32 {
        let name = if attempt == 0 {
            format!("{stem}-{stamp}")
        } else {
            format!("{stem}-{stamp}-{attempt}")
        };
        let candidate = parent.join(name);
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "create backup folder {}: {error}",
                    candidate.display()
                ));
            }
        }
    }
    Err(format!(
        "could not allocate a unique backup folder under {}",
        parent.display()
    ))
}

fn fresh_sibling_path(target: &Path, tag: &str) -> Result<PathBuf, String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", target.display()))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("target");
    let stamp = now_millis();
    for attempt in 0..1000u32 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let candidate = parent.join(format!(".{name}.fcompare-{tag}-{stamp}{suffix}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "could not allocate a temporary folder beside {}",
        target.display()
    ))
}

/// Copy the *contents* of a directory tree into an already-existing empty
/// directory. Returns the number of files and folders copied.
fn copy_tree_entries(source: &Path, destination: &Path) -> Result<usize, String> {
    let entries = fs::read_dir(source)
        .map_err(|error| format!("read folder {}: {error}", source.display()))?;
    let mut copied = 0usize;
    for entry in entries {
        let entry = entry.map_err(|error| format!("read folder {}: {error}", source.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("inspect {}: {error}", entry.path().display()))?;
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            fs::create_dir(&target)
                .map_err(|error| format!("create folder {}: {error}", target.display()))?;
            copied += 1;
            copied += copy_tree_entries(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target).map_err(|error| {
                format!(
                    "copy {} to {}: {error}",
                    entry.path().display(),
                    target.display()
                )
            })?;
            copied += 1;
        } else {
            return Err(format!(
                "cannot back up {}: only regular files and folders are supported",
                entry.path().display()
            ));
        }
    }
    Ok(copied)
}

/// Apply a sync plan after first creating a complete safety snapshot of the
/// destination folder.
///
/// `snapshot_parent` must be an existing directory outside the target folder;
/// the snapshot is created in a fresh timestamped child directory. The snapshot
/// is finished before any target file is changed. If creating the snapshot
/// fails, the error is returned and [`apply_sync`] is never called.
///
/// The returned [`SyncBackup`] is a plain handle that the UI keeps for an
/// explicit "Undo last sync" action. The snapshot itself remains on disk until
/// the caller removes it.
pub fn apply_sync_with_backup(
    plan: &SyncPlan,
    target_root: &Path,
    snapshot_parent: &Path,
) -> Result<(SyncOutcome, SyncBackup), String> {
    let (outcome, mut backups) = apply_sync_with_backups(plan, &[target_root], snapshot_parent)?;
    let backup = backups
        .pop()
        .ok_or_else(|| "no safety snapshot was created".to_owned())?;
    Ok((outcome, backup))
}

/// Resolve a target path for the sync containment check, including paths whose
/// final file does not exist yet. Existing prefixes are canonicalised so a
/// symlink or junction cannot point outside a declared target root.
fn resolve_sync_path_for_validation(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("resolve {}: {error}", path.display()))?
            .join(path)
    };
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(part) => {
                resolved.push(part);
                if let Ok(canonical) = fs::canonicalize(&resolved) {
                    resolved = canonical;
                }
            }
        }
    }
    if resolved.as_os_str().is_empty() {
        return Err(format!("could not resolve {}", path.display()));
    }
    Ok(resolved)
}

/// Check that a plan only writes below the roots the caller is about to back
/// up. Target roots must exist and be disjoint: synchronising a folder with a
/// parent or child of itself could make the planned operations self-referential.
///
/// Every plan target must be a strict child of one of `target_roots`. Existing
/// prefixes are canonicalised, so a symlink or junction that escapes a root is
/// rejected before a snapshot is created or any file is changed.
pub fn validate_sync_plan_targets(plan: &SyncPlan, target_roots: &[&Path]) -> Result<(), String> {
    if target_roots.is_empty() {
        return Err("no sync target folders were supplied".to_owned());
    }
    let mut roots: Vec<(PathBuf, &Path)> = Vec::with_capacity(target_roots.len());
    for target_root in target_roots {
        let canonical = fs::canonicalize(target_root)
            .map_err(|error| format!("locate sync target {}: {error}", target_root.display()))?;
        if !canonical.is_dir() {
            return Err(format!(
                "sync target is not a folder: {}",
                target_root.display()
            ));
        }
        if roots.iter().any(|(seen, _)| seen == &canonical) {
            return Err(format!(
                "sync target {} was listed more than once",
                target_root.display()
            ));
        }
        if let Some((_, other)) = roots
            .iter()
            .find(|(seen, _)| canonical.starts_with(seen) || seen.starts_with(&canonical))
        {
            return Err(format!(
                "sync target folders must not overlap: {} and {}",
                other.display(),
                target_root.display()
            ));
        }
        roots.push((canonical, *target_root));
    }
    for action in &plan.actions {
        let target = resolve_sync_path_for_validation(&action.target)
            .map_err(|error| format!("check sync target: {error}"))?;
        let inside = roots
            .iter()
            .any(|(root, _)| target.starts_with(root) && target != *root);
        if !inside {
            return Err(format!(
                "plan target {} must be a child of a supplied sync target folder",
                action.target.display()
            ));
        }
        if action.kind == SyncActionKind::Rename {
            let Some(source) = action.source.as_deref() else {
                return Err(format!(
                    "plan rename {} has no source file",
                    action.relative_path
                ));
            };
            let source = resolve_sync_path_for_validation(source)
                .map_err(|error| format!("check sync rename source: {error}"))?;
            let inside = roots
                .iter()
                .any(|(root, _)| source.starts_with(root) && source != *root);
            if !inside {
                return Err(format!(
                    "plan rename source {} must be a child of a supplied sync target folder",
                    action.source.as_deref().unwrap_or(Path::new("")).display()
                ));
            }
        }
    }
    Ok(())
}

/// Apply a sync plan after taking a complete safety snapshot of one or more
/// target folders.
///
/// This is the multi-root counterpart of [`apply_sync_with_backup`], used by a
/// two-way plan that writes to both compared folders. Every snapshot is
/// finished before any file is changed; if one cannot be completed, the
/// snapshots already taken are removed and the plan is not applied.
pub fn apply_sync_with_backups(
    plan: &SyncPlan,
    target_roots: &[&Path],
    snapshot_parent: &Path,
) -> Result<(SyncOutcome, Vec<SyncBackup>), String> {
    if target_roots.is_empty() {
        return Err("no sync target folders were supplied".to_owned());
    }
    validate_sync_plan_targets(plan, target_roots)?;
    let parent = fs::canonicalize(snapshot_parent).map_err(|error| {
        format!(
            "locate backup folder {}: {error}",
            snapshot_parent.display()
        )
    })?;
    if !parent.is_dir() {
        return Err(format!(
            "backup location is not a folder: {}",
            snapshot_parent.display()
        ));
    }
    let mut targets = Vec::with_capacity(target_roots.len());
    for target_root in target_roots {
        let target = fs::canonicalize(target_root)
            .map_err(|error| format!("locate sync target {}: {error}", target_root.display()))?;
        if !target.is_dir() {
            return Err(format!(
                "sync target is not a folder: {}",
                target_root.display()
            ));
        }
        if parent.starts_with(&target) {
            return Err(format!(
                "backup folder {} must be outside the target folder {}",
                snapshot_parent.display(),
                target_root.display()
            ));
        }
        if targets.iter().any(|seen: &PathBuf| seen == &target) {
            return Err(format!(
                "sync target {} was listed more than once",
                target_root.display()
            ));
        }
        targets.push(target);
    }

    let created_at_ms = now_millis() as u64;
    let group = format!("sync-{created_at_ms}");
    let mut backups: Vec<SyncBackup> = Vec::with_capacity(targets.len());
    for target in &targets {
        let snapshot_dir = match fresh_directory(&parent, "sync-backup") {
            Ok(directory) => directory,
            Err(error) => {
                remove_backup_artifacts(&backups);
                return Err(error);
            }
        };
        match copy_tree_entries(target, &snapshot_dir) {
            Ok(entry_count) => {
                let backup = SyncBackup {
                    target_root: readable_path(target),
                    snapshot_dir: readable_path(&snapshot_dir),
                    entry_count,
                };
                if let Err(error) = write_backup_manifest(&backup, created_at_ms, &group) {
                    let _ = fs::remove_dir_all(&backup.snapshot_dir);
                    let _ = fs::remove_file(backup_metadata_path(&backup.snapshot_dir));
                    remove_backup_artifacts(&backups);
                    return Err(error);
                }
                backups.push(backup);
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&snapshot_dir);
                remove_backup_artifacts(&backups);
                return Err(format!("create safety snapshot: {error}"));
            }
        }
    }
    // Only now, with every complete snapshot on disk, do we touch the targets.
    let outcome = apply_sync(plan);
    Ok((outcome, backups))
}

fn validate_restore_backup(backup: &SyncBackup) -> Result<(PathBuf, PathBuf), String> {
    let snapshot = fs::canonicalize(&backup.snapshot_dir).map_err(|error| {
        format!(
            "locate safety snapshot {}: {error}",
            backup.snapshot_dir.display()
        )
    })?;
    if !snapshot.is_dir() {
        return Err(format!(
            "safety snapshot is not a folder: {}",
            backup.snapshot_dir.display()
        ));
    }
    let target = fs::canonicalize(&backup.target_root).map_err(|error| {
        format!(
            "locate the sync target {}: {error}",
            backup.target_root.display()
        )
    })?;
    if !target.is_dir() {
        return Err(format!(
            "sync target is not a folder: {}",
            backup.target_root.display()
        ));
    }
    if snapshot.starts_with(&target) {
        return Err("the safety snapshot must be outside the target folder".to_owned());
    }
    if target.starts_with(&snapshot) {
        return Err("the sync target must not be inside the safety snapshot".to_owned());
    }
    verify_sync_backup_snapshot(backup)?;
    Ok((snapshot, target))
}

/// Restore the destination folder from a backup made by
/// [`apply_sync_with_backup`].
///
/// The snapshot and its manifest are re-verified first; a modified, missing or
/// incomplete backup is rejected before the live target is touched. The
/// snapshot is then copied into a sibling staging directory and swapped with
/// the live target by renames, so the destination is never edited in place. On
/// success the previous target contents are removed. On failure the snapshot
/// and as much of the original target as possible are preserved, and the error
/// explains where any recovery copies remain.
pub fn restore_sync_backup(backup: &SyncBackup) -> Result<SyncUndoOutcome, String> {
    let (snapshot, target) = validate_restore_backup(backup)?;
    let parent = target
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", target.display()))?;
    let staging = fresh_directory(parent, "fcompare-restore")?;
    let restored_entries = match copy_tree_entries(&snapshot, &staging) {
        Ok(count) => count,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("copy safety snapshot: {error}"));
        }
    };
    let retired = fresh_sibling_path(&target, "retired")?;
    if let Err(error) = fs::rename(&target, &retired) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("move current target aside before restore: {error}"));
    }
    if let Err(error) = fs::rename(&staging, &target) {
        let rollback_error = fs::rename(&retired, &target).err();
        let message = match rollback_error {
            None => {
                let _ = fs::remove_dir_all(&staging);
                format!("install restored folder: {error}")
            }
            Some(rollback) => format!(
                "install restored folder: {error}; pruning back the old target also failed: {rollback}. Recovery copies remain at {} and {}",
                retired.display(),
                staging.display()
            ),
        };
        return Err(message);
    }
    // The restored tree is live. Removing the retired copy is best-effort:
    // a leftover hidden sibling is harmless and is never reported as a failed
    // restore.
    let _ = fs::remove_dir_all(&retired);
    Ok(SyncUndoOutcome { restored_entries })
}

/// Restore every target snapshot created by [`apply_sync_with_backups`].
///
/// Every snapshot is verified before any target is changed. Snapshots are then
/// restored in order; if a later restore fails, the error says how many were
/// already restored and the snapshot handles remain valid for a retry.
pub fn restore_sync_backups(backups: &[SyncBackup]) -> Result<SyncUndoOutcome, String> {
    if backups.is_empty() {
        return Err("no safety snapshots were supplied".to_owned());
    }
    // Pre-flight every snapshot before restoring any of them. In a two-way
    // undo this prevents a corrupted second snapshot from leaving just the
    // first folder rolled back.
    for backup in backups {
        if let Err(error) = validate_restore_backup(backup) {
            return Err(format!(
                "restored 0 of {} safety snapshots before failure: {error}",
                backups.len()
            ));
        }
    }
    let mut restored_entries = 0usize;
    for (index, backup) in backups.iter().enumerate() {
        match restore_sync_backup(backup) {
            Ok(outcome) => restored_entries += outcome.restored_entries,
            Err(error) => {
                return Err(format!(
                    "restored {index} of {} safety snapshots before failure: {error}",
                    backups.len()
                ));
            }
        }
    }
    Ok(SyncUndoOutcome { restored_entries })
}

/// Restore every saved snapshot that belongs to one sync group.
///
/// A two-way sync creates one snapshot per target folder and gives them a
/// shared [`SyncBackupRecord::group`]. Restoring the group returns both sides
/// to their state before that sync. Snapshots are restored in record order;
/// as with [`restore_sync_backups`], a failure reports how many were already
/// restored and leaves the snapshot records intact so a retry is possible.
pub fn restore_sync_backup_group(
    records: &[SyncBackupRecord],
    group: &str,
) -> Result<SyncUndoOutcome, String> {
    let backups: Vec<SyncBackup> = records
        .iter()
        .filter(|record| record.group == group)
        .map(|record| record.backup.clone())
        .collect();
    if backups.is_empty() {
        return Err("no saved safety snapshots belong to this sync group".to_owned());
    }
    restore_sync_backups(&backups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::{FolderOptions, compare_folders_default};
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Sandbox {
        root: PathBuf,
        left: PathBuf,
        right: PathBuf,
    }

    impl Sandbox {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "fcompare-sync-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let left = root.join("left");
            let right = root.join("right");
            fs::create_dir_all(&left).unwrap();
            fs::create_dir_all(&right).unwrap();
            Self { root, left, right }
        }

        fn put(&self, root: &Path, relative: &str, contents: &[u8]) {
            let path = root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, contents).unwrap();
        }

        fn put_left(&self, relative: &str, contents: &str) {
            self.put(&self.left, relative, contents.as_bytes());
        }

        fn put_right(&self, relative: &str, contents: &str) {
            self.put(&self.right, relative, contents.as_bytes());
        }

        fn read_right(&self, relative: &str) -> String {
            fs::read_to_string(self.right.join(relative)).unwrap()
        }

        fn read_left(&self, relative: &str) -> String {
            fs::read_to_string(self.left.join(relative)).unwrap()
        }

        fn compare(&self) -> FolderComparison {
            compare_folders_default(&self.left, &self.right).unwrap()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn tree_fingerprint(root: &Path) -> Vec<(String, bool, Vec<u8>)> {
        fn walk(root: &Path, folder: &Path, out: &mut Vec<(String, bool, Vec<u8>)>) {
            let mut entries: Vec<_> = fs::read_dir(folder)
                .unwrap()
                .map(|entry| entry.unwrap())
                .collect();
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let relative = entry
                    .path()
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if entry.file_type().unwrap().is_dir() {
                    out.push((relative, true, Vec::new()));
                    walk(root, &entry.path(), out);
                } else {
                    out.push((relative, false, fs::read(entry.path()).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out
    }

    fn set_modified(path: &Path, seconds: u64) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn plan_is_read_only_and_covers_files_and_folders() {
        let sandbox = Sandbox::new("plan");
        sandbox.put_left("same.txt", "same");
        sandbox.put_right("same.txt", "same");
        sandbox.put_left("change.txt", "new");
        sandbox.put_right("change.txt", "old");
        sandbox.put_left("only-left.txt", "hello");
        sandbox.put_left("left-dir/nested.txt", "nested");
        fs::create_dir_all(sandbox.left.join("empty")).unwrap();
        sandbox.put_right("only-right.txt", "bye");
        sandbox.put_right("right-dir/inner.txt", "inner");

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(plan.count(SyncActionKind::Copy), 2);
        assert_eq!(plan.count(SyncActionKind::CreateDirectory), 2);
        assert_eq!(plan.count(SyncActionKind::Overwrite), 1);
        assert_eq!(plan.count(SyncActionKind::Delete), 3);
        assert_eq!(plan.deletions(), 3);
        assert!(plan.has_destructive_actions());
        assert_eq!(plan.bytes_to_write(), 5 + 6 + 3);
        assert!(plan.untouched_type_mismatches.is_empty());
        assert!(plan.actions.iter().all(
            |a| a.kind != SyncActionKind::CreateDirectory || !a.relative_path.ends_with(".txt")
        ));

        // Planning never touches either side.
        assert_eq!(sandbox.read_right("change.txt"), "old");
        assert_eq!(sandbox.read_right("only-right.txt"), "bye");
        assert!(!sandbox.right.join("left-dir").exists());
        assert!(!sandbox.left.join("right-dir").exists());

        let reverse = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        assert_eq!(reverse.count(SyncActionKind::Copy), 2);
        assert_eq!(reverse.count(SyncActionKind::CreateDirectory), 1);
        assert_eq!(reverse.count(SyncActionKind::Overwrite), 1);
        assert_eq!(reverse.count(SyncActionKind::Delete), 4);
        assert_eq!(reverse.bytes_to_write(), 3 + 5 + 3);
    }

    #[test]
    fn apply_left_to_right_makes_folders_identical() {
        let sandbox = Sandbox::new("apply-ltr");
        sandbox.put_left("same.txt", "same");
        sandbox.put_right("same.txt", "same");
        sandbox.put_left("change.txt", "new");
        sandbox.put_right("change.txt", "old");
        sandbox.put_left("only-left.txt", "hello");
        sandbox.put_left("left-dir/nested.txt", "nested");
        fs::create_dir_all(sandbox.left.join("empty")).unwrap();
        sandbox.put_right("only-right.txt", "bye");
        sandbox.put_right("right-dir/inner.txt", "inner");

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.copied_files, 2);
        assert_eq!(outcome.overwritten_files, 1);
        assert_eq!(outcome.created_directories, 2);
        assert_eq!(outcome.deleted_files, 2);
        assert_eq!(outcome.deleted_directories, 1);
        assert!(!outcome.deletions_skipped);
        assert!(outcome.changed_entries() >= 7);

        assert_eq!(sandbox.read_right("change.txt"), "new");
        assert_eq!(sandbox.read_right("only-left.txt"), "hello");
        assert_eq!(sandbox.read_right("left-dir/nested.txt"), "nested");
        assert!(sandbox.right.join("empty").is_dir());
        assert!(!sandbox.right.join("only-right.txt").exists());
        assert!(!sandbox.right.join("right-dir").exists());
        let after = sandbox.compare();
        assert!(after.is_identical(), "{:?}", after.stats.differences());
        let next = SyncPlan::from_comparison(&after, SyncDirection::LeftToRight);
        assert!(next.is_empty());
        assert!(!next.has_destructive_actions());
    }

    #[test]
    fn apply_right_to_left_makes_left_identical() {
        let sandbox = Sandbox::new("apply-rtl");
        sandbox.put_left("change.txt", "old");
        sandbox.put_right("change.txt", "new");
        sandbox.put_left("only-left.txt", "remove me");
        sandbox.put_right("only-right.txt", "keep me");
        sandbox.put_right("right-dir/child.txt", "child");
        fs::create_dir_all(sandbox.left.join("left-dir")).unwrap();

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.copied_files, 2);
        assert_eq!(outcome.overwritten_files, 1);
        assert_eq!(outcome.created_directories, 1);
        assert_eq!(outcome.deleted_files, 1);
        assert_eq!(outcome.deleted_directories, 1);
        assert_eq!(sandbox.read_left("change.txt"), "new");
        assert_eq!(sandbox.read_left("only-right.txt"), "keep me");
        assert_eq!(sandbox.read_left("right-dir/child.txt"), "child");
        assert!(!sandbox.left.join("only-left.txt").exists());
        assert!(!sandbox.left.join("left-dir").exists());
        assert!(sandbox.compare().is_identical());
    }

    #[test]
    fn type_mismatches_and_their_children_are_left_alone() {
        let sandbox = Sandbox::new("mismatch");
        sandbox.put_left("thing/a.txt", "inside");
        sandbox.put_right("thing", "i am a file");

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert!(plan.actions.is_empty(), "{:?}", plan.actions);
        assert_eq!(plan.untouched_type_mismatches, vec!["thing".to_owned()]);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok());
        assert_eq!(outcome.changed_entries(), 0);
        assert_eq!(sandbox.read_right("thing"), "i am a file");
        assert!(!sandbox.right.join("thing/a.txt").exists());

        let reverse = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        assert!(reverse.actions.is_empty(), "{:?}", reverse.actions);
        assert!(apply_sync(&reverse).is_ok());
        assert!(sandbox.left.join("thing/a.txt").exists());
    }

    #[test]
    fn deletion_phase_is_skipped_when_a_copy_fails() {
        let sandbox = Sandbox::new("failure");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("extra.txt", "keep me");

        let comparison = sandbox.compare();
        let mut plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let missing = sandbox.root.join("does-not-exist.txt");
        for action in &mut plan.actions {
            if action.kind == SyncActionKind::Copy {
                action.source = Some(missing.clone());
            }
        }
        let outcome = apply_sync(&plan);
        assert!(!outcome.is_ok());
        assert!(outcome.deletions_skipped);
        assert_eq!(outcome.deleted_files, 0);
        assert_eq!(sandbox.read_right("extra.txt"), "keep me");
        assert!(!sandbox.right.join("new.txt").exists());
        assert!(
            outcome
                .errors
                .iter()
                .any(|error| error.contains("no files were deleted"))
        );
    }

    #[test]
    fn non_recursive_plans_only_touch_visible_entries() {
        let sandbox = Sandbox::new("nonrecursive");
        sandbox.put_left("dir/child.txt", "child");
        let comparison = crate::folder::compare_folders(
            &sandbox.left,
            &sandbox.right,
            &FolderOptions {
                recursive: false,
                ..FolderOptions::default()
            },
        )
        .unwrap();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(plan.actions.len(), 1);
        assert_eq!(plan.actions[0].kind, SyncActionKind::CreateDirectory);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok());
        assert!(sandbox.right.join("dir").is_dir());
        assert!(!sandbox.right.join("dir/child.txt").exists());
    }

    #[test]
    fn safety_backup_can_restore_the_whole_target_after_sync() {
        let sandbox = Sandbox::new("backup-undo");
        sandbox.put_left("same.txt", "same");
        sandbox.put_left("change.txt", "new content");
        sandbox.put_right("change.txt", "old content");
        sandbox.put_left("only-left.txt", "hello");
        sandbox.put_right("only-right.txt", "bye");
        sandbox.put_left("left-dir/nested.txt", "nested new");
        sandbox.put_right("left-dir/nested.txt", "nested old");
        sandbox.put_right("right-dir/inner.txt", "inner");
        fs::create_dir_all(sandbox.left.join("empty-left")).unwrap();
        fs::create_dir_all(sandbox.right.join("empty-right")).unwrap();
        fs::create_dir_all(sandbox.right.join("empty-right/nested-empty")).unwrap();

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let before = tree_fingerprint(&sandbox.right);

        let (outcome, backup) =
            apply_sync_with_backup(&plan, &sandbox.right, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert!(sandbox.compare().is_identical());
        assert!(backup.snapshot_dir.is_dir());
        assert_eq!(backup.entry_count, before.len());
        assert_ne!(tree_fingerprint(&sandbox.right), before);
        assert_eq!(
            backup.target_root,
            readable_path(&fs::canonicalize(&sandbox.right).unwrap())
        );

        let undo = restore_sync_backup(&backup).unwrap();
        assert_eq!(undo.restored_entries, before.len());
        assert_eq!(tree_fingerprint(&sandbox.right), before);
        assert!(backup.snapshot_dir.is_dir(), "undo keeps the snapshot");
        assert!(!sandbox.compare().is_identical());
    }

    #[test]
    fn backup_location_inside_the_target_is_rejected_before_any_write() {
        let sandbox = Sandbox::new("backup-inside");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("old.txt", "old");
        let backup_parent = sandbox.right.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let before = tree_fingerprint(&sandbox.right);
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);

        let error = apply_sync_with_backup(&plan, &sandbox.right, &backup_parent).unwrap_err();
        assert!(error.contains("outside"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.right), before);
        assert_eq!(fs::read_dir(&backup_parent).unwrap().count(), 0);
        assert!(!sandbox.right.join("new.txt").exists());
    }

    #[test]
    fn missing_backup_parent_fails_without_applying_the_plan() {
        let sandbox = Sandbox::new("backup-missing-parent");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("old.txt", "old");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let before = tree_fingerprint(&sandbox.right);
        let error = apply_sync_with_backup(
            &plan,
            &sandbox.right,
            &sandbox.root.join("no-such-backup-parent"),
        )
        .unwrap_err();
        assert!(error.contains("backup folder"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.right), before);
        assert!(!sandbox.right.join("new.txt").exists());
    }

    #[test]
    fn overlapping_sync_target_roots_are_rejected_before_any_snapshot_or_write() {
        let sandbox = Sandbox::new("overlap-roots");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("old.txt", "old");
        let nested = sandbox.right.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let before_left = tree_fingerprint(&sandbox.left);
        let before_right = tree_fingerprint(&sandbox.right);

        let error =
            apply_sync_with_backups(&plan, &[&sandbox.right, &nested], &backup_parent).unwrap_err();
        assert!(error.contains("must not overlap"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.left), before_left);
        assert_eq!(tree_fingerprint(&sandbox.right), before_right);
        assert_eq!(fs::read_dir(&backup_parent).unwrap().count(), 0);
    }

    #[test]
    fn plan_targets_outside_declared_roots_are_rejected_before_any_snapshot_or_write() {
        let sandbox = Sandbox::new("outside-roots");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("old.txt", "old");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let before_left = tree_fingerprint(&sandbox.left);
        let before_right = tree_fingerprint(&sandbox.right);

        // The plan writes to/right but only the left root was declared.
        let error = apply_sync_with_backups(&plan, &[&sandbox.left], &backup_parent).unwrap_err();
        assert!(error.contains("must be a child"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.left), before_left);
        assert_eq!(tree_fingerprint(&sandbox.right), before_right);
        assert_eq!(fs::read_dir(&backup_parent).unwrap().count(), 0);

        // Supplying the actual target root makes the same plan valid.
        validate_sync_plan_targets(&plan, &[&sandbox.right]).unwrap();
    }

    #[test]
    fn two_way_plan_copies_newer_files_and_fills_missing_entries_without_deletes() {
        let sandbox = Sandbox::new("both-ways-plan");
        sandbox.put_left("left-newer.txt", "left-newer");
        sandbox.put_right("left-newer.txt", "right-older");
        sandbox.put_left("right-newer.txt", "left-older");
        sandbox.put_right("right-newer.txt", "right-newer");
        sandbox.put_left("tie.txt", "left-tie");
        sandbox.put_right("tie.txt", "right-tie");
        sandbox.put_left("only-left.txt", "hello");
        sandbox.put_right("only-right.txt", "bye");
        fs::create_dir_all(sandbox.left.join("left-empty")).unwrap();
        sandbox.put_right("right-dir/inner.txt", "inner");

        set_modified(&sandbox.left.join("left-newer.txt"), 2_000_000);
        set_modified(&sandbox.right.join("left-newer.txt"), 1_000_000);
        set_modified(&sandbox.left.join("right-newer.txt"), 1_000_000);
        set_modified(&sandbox.right.join("right-newer.txt"), 2_000_000);
        set_modified(&sandbox.left.join("tie.txt"), 1_500_000);
        set_modified(&sandbox.right.join("tie.txt"), 1_500_000);

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        assert_eq!(plan.direction, SyncDirection::BothWays);
        assert_eq!(plan.count(SyncActionKind::Copy), 3);
        assert_eq!(plan.count(SyncActionKind::CreateDirectory), 2);
        assert_eq!(plan.count(SyncActionKind::Overwrite), 2);
        assert_eq!(plan.count(SyncActionKind::Delete), 0);
        assert_eq!(plan.unresolved_differences, vec!["tie.txt".to_owned()]);
        assert!(plan.has_destructive_actions());

        let left_newer = plan
            .actions
            .iter()
            .find(|action| action.relative_path == "left-newer.txt")
            .unwrap();
        assert_eq!(
            left_newer.source.as_deref(),
            Some(sandbox.left.join("left-newer.txt").as_path())
        );
        assert_eq!(left_newer.target, sandbox.right.join("left-newer.txt"));
        let right_newer = plan
            .actions
            .iter()
            .find(|action| action.relative_path == "right-newer.txt")
            .unwrap();
        assert_eq!(
            right_newer.source.as_deref(),
            Some(sandbox.right.join("right-newer.txt").as_path())
        );
        assert_eq!(right_newer.target, sandbox.left.join("right-newer.txt"));

        // Planning is read-only; applying it updates both folders and leaves ties alone.
        assert_eq!(sandbox.read_right("left-newer.txt"), "right-older");
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(sandbox.read_right("left-newer.txt"), "left-newer");
        assert_eq!(sandbox.read_left("right-newer.txt"), "right-newer");
        assert_eq!(sandbox.read_right("only-left.txt"), "hello");
        assert_eq!(sandbox.read_left("only-right.txt"), "bye");
        assert_eq!(sandbox.read_left("right-dir/inner.txt"), "inner");
        assert!(sandbox.right.join("left-empty").is_dir());
        assert_eq!(sandbox.read_left("tie.txt"), "left-tie");
        assert_eq!(sandbox.read_right("tie.txt"), "right-tie");
        let after = sandbox.compare();
        let remaining: Vec<_> = after
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Different)
            .map(|entry| entry.relative_path.as_str())
            .collect();
        assert_eq!(remaining, vec!["tie.txt"]);
    }

    #[test]
    fn two_way_backup_restores_both_folders_exactly() {
        let sandbox = Sandbox::new("both-ways-backup");
        sandbox.put_left("only-left.txt", "hello");
        sandbox.put_right("only-right.txt", "bye");
        sandbox.put_left("shared.txt", "left-newer");
        sandbox.put_right("shared.txt", "right-older");
        set_modified(&sandbox.left.join("shared.txt"), 2_000_000);
        set_modified(&sandbox.right.join("shared.txt"), 1_000_000);

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let left_before = tree_fingerprint(&sandbox.left);
        let right_before = tree_fingerprint(&sandbox.right);

        let (outcome, backups) =
            apply_sync_with_backups(&plan, &[&sandbox.left, &sandbox.right], &backup_parent)
                .unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(backups.len(), 2);
        assert_eq!(backups[0].entry_count, left_before.len());
        assert_eq!(backups[1].entry_count, right_before.len());
        assert_eq!(
            backups[0].target_root,
            readable_path(&fs::canonicalize(&sandbox.left).unwrap())
        );
        assert_eq!(
            backups[1].target_root,
            readable_path(&fs::canonicalize(&sandbox.right).unwrap())
        );
        assert_eq!(sandbox.read_right("only-left.txt"), "hello");
        assert_eq!(sandbox.read_left("only-right.txt"), "bye");
        assert_eq!(sandbox.read_right("shared.txt"), "left-newer");
        assert_ne!(tree_fingerprint(&sandbox.left), left_before);
        assert_ne!(tree_fingerprint(&sandbox.right), right_before);

        let undo = restore_sync_backups(&backups).unwrap();
        assert_eq!(
            undo.restored_entries,
            left_before.len() + right_before.len()
        );
        assert_eq!(tree_fingerprint(&sandbox.left), left_before);
        assert_eq!(tree_fingerprint(&sandbox.right), right_before);
        assert!(backups.iter().all(|backup| backup.snapshot_dir.is_dir()));
    }

    #[test]
    fn saved_backup_records_can_be_listed_and_restored_after_a_restart_simulation() {
        let sandbox = Sandbox::new("backup-records");
        sandbox.put_left("keep.txt", "left value");
        sandbox.put_right("keep.txt", "old right value");
        sandbox.put_left("new.txt", "new file");
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let right_before = tree_fingerprint(&sandbox.right);

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let (outcome, backups) =
            apply_sync_with_backups(&plan, &[&sandbox.right], &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_ne!(tree_fingerprint(&sandbox.right), right_before);

        // Re-list from disk instead of relying on the in-memory handle. This is
        // the path a restarted app uses to find saved restore points.
        let records = list_sync_backup_records(&backup_parent);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].backup.entry_count, backups[0].entry_count);
        assert_eq!(records[0].backup.target_root, backups[0].target_root);
        assert_eq!(
            fs::canonicalize(&records[0].backup.snapshot_dir).unwrap(),
            fs::canonicalize(&backups[0].snapshot_dir).unwrap()
        );
        assert!(records[0].created_at_ms > 0);
        assert_eq!(
            records[0].group,
            format!("sync-{}", records[0].created_at_ms)
        );

        let restored = restore_sync_backup(&records[0].backup).unwrap();
        assert_eq!(restored.restored_entries, right_before.len());
        assert_eq!(tree_fingerprint(&sandbox.right), right_before);
        // Restoring does not consume the saved restore point.
        assert_eq!(list_sync_backup_records(&backup_parent).len(), 1);
    }

    #[test]
    fn two_way_backup_records_share_a_group_and_newest_sorts_first() {
        let sandbox = Sandbox::new("backup-records-group");
        sandbox.put_left("a.txt", "left");
        sandbox.put_right("a.txt", "right");
        set_modified(&sandbox.left.join("a.txt"), 2_000_000);
        set_modified(&sandbox.right.join("a.txt"), 1_000_000);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        let targets: [&Path; 2] = [&sandbox.left, &sandbox.right];
        let (first_outcome, first_backups) =
            apply_sync_with_backups(&plan, &targets, &backup_parent).unwrap();
        assert!(first_outcome.is_ok(), "{:?}", first_outcome.errors);
        assert_eq!(first_backups.len(), 2);
        let first_records = list_sync_backup_records(&backup_parent);
        assert_eq!(first_records.len(), 2);
        assert_eq!(first_records[0].group, first_records[1].group);

        std::thread::sleep(Duration::from_millis(5));
        let (second_outcome, _) = apply_sync_with_backups(&plan, &targets, &backup_parent).unwrap();
        assert!(second_outcome.is_ok(), "{:?}", second_outcome.errors);
        let records = list_sync_backup_records(&backup_parent);
        assert_eq!(records.len(), 4);
        assert_eq!(records[0].created_at_ms, records[1].created_at_ms);
        assert_eq!(records[2].created_at_ms, records[3].created_at_ms);
        assert_ne!(records[0].group, records[2].group);
        assert!(records[0].created_at_ms >= records[2].created_at_ms);
    }

    #[test]
    fn backup_listing_skips_malformed_manifests_and_missing_snapshots() {
        let sandbox = Sandbox::new("backup-records-invalid");
        sandbox.put_left("a.txt", "new");
        sandbox.put_right("a.txt", "old");
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let (_, backups) =
            apply_sync_with_backups(&plan, &[&sandbox.right], &backup_parent).unwrap();
        assert_eq!(list_sync_backup_records(&backup_parent).len(), 1);

        fs::write(
            backup_parent.join(format!("sync-backup-bad{SYNC_BACKUP_METADATA_SUFFIX}")),
            b"{not json",
        )
        .unwrap();
        let missing = serde_json::json!({
            "version": 1,
            "created_at_ms": 1,
            "group": "sync-1",
            "target_root": "C:\\\\missing-folder",
            "entry_count": 3,
        });
        fs::write(
            backup_parent.join(format!("sync-backup-missing{SYNC_BACKUP_METADATA_SUFFIX}")),
            serde_json::to_vec(&missing).unwrap(),
        )
        .unwrap();
        fs::create_dir_all(backup_parent.join("sync-backup-legacy-without-manifest")).unwrap();

        let records = list_sync_backup_records(&backup_parent);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].backup.entry_count, backups[0].entry_count);
        assert_eq!(records[0].backup.target_root, backups[0].target_root);
        assert_eq!(
            fs::canonicalize(&records[0].backup.snapshot_dir).unwrap(),
            fs::canonicalize(&backups[0].snapshot_dir).unwrap()
        );
        // A manifest without a snapshot directory is never interpreted as a
        // restorable point, even when its JSON is well formed.
        assert!(
            records
                .iter()
                .all(|record| record.backup.snapshot_dir.is_dir())
        );
    }

    #[test]
    fn restore_group_returns_both_sides_to_the_state_before_one_sync() {
        let sandbox = Sandbox::new("backup-records-restore-group");
        sandbox.put_left("keep.txt", "left");
        sandbox.put_left("left-only.txt", "only left");
        sandbox.put_right("keep.txt", "right");
        sandbox.put_right("right-only.txt", "only right");
        set_modified(&sandbox.left.join("keep.txt"), 2_000_000);
        set_modified(&sandbox.right.join("keep.txt"), 1_000_000);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let left_before = tree_fingerprint(&sandbox.left);
        let right_before = tree_fingerprint(&sandbox.right);

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        let targets: [&Path; 2] = [&sandbox.left, &sandbox.right];
        let (outcome, _) = apply_sync_with_backups(&plan, &targets, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_ne!(tree_fingerprint(&sandbox.left), left_before);
        assert_ne!(tree_fingerprint(&sandbox.right), right_before);

        let records = list_sync_backup_records(&backup_parent);
        assert_eq!(records.len(), 2);
        let group = records[0].group.clone();
        assert_eq!(records[1].group, group);
        let restored = restore_sync_backup_group(&records, &group).unwrap();
        assert_eq!(
            restored.restored_entries,
            left_before.len() + right_before.len()
        );
        assert_eq!(tree_fingerprint(&sandbox.left), left_before);
        assert_eq!(tree_fingerprint(&sandbox.right), right_before);
        // Restoring is repeatable: the references stay listed on disk.
        assert_eq!(list_sync_backup_records(&backup_parent).len(), 2);
        assert!(restore_sync_backup_group(&records, "missing-group").is_err());
    }

    #[test]
    fn retention_prunes_only_the_oldest_complete_sync_groups() {
        let sandbox = Sandbox::new("backup-records-retention");
        sandbox.put_left("keep.txt", "left");
        sandbox.put_right("keep.txt", "right");
        sandbox.put_left("left-only.txt", "left only");
        sandbox.put_right("right-only.txt", "right only");
        set_modified(&sandbox.left.join("keep.txt"), 2_000_000);
        set_modified(&sandbox.right.join("keep.txt"), 1_000_000);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        let targets: [&Path; 2] = [&sandbox.left, &sandbox.right];

        // Four two-way syncs = four groups, each containing a pair of snapshots.
        for _ in 0..4 {
            let (outcome, backups) =
                apply_sync_with_backups(&plan, &targets, &backup_parent).unwrap();
            assert!(outcome.is_ok(), "{:?}", outcome.errors);
            assert_eq!(backups.len(), 2);
            std::thread::sleep(Duration::from_millis(5));
        }
        let records = list_sync_backup_records(&backup_parent);
        assert_eq!(records.len(), 8);
        let mut groups: Vec<String> = Vec::new();
        for record in &records {
            if !groups.contains(&record.group) {
                groups.push(record.group.clone());
            }
        }
        assert_eq!(groups.len(), 4);

        let candidates = sync_backup_prune_candidates(&records, 2);
        assert_eq!(candidates.len(), 4);
        assert!(
            candidates
                .iter()
                .all(|record| record.group == groups[2] || record.group == groups[3])
        );
        let outcome = prune_sync_backups(&backup_parent, 2).unwrap();
        assert_eq!(
            outcome,
            SyncPruneOutcome {
                removed_groups: 2,
                removed_snapshots: 4,
                kept_groups: 2,
                kept_snapshots: 4,
            }
        );
        for record in &candidates {
            assert!(!record.backup.snapshot_dir.exists());
            assert!(!backup_metadata_path(&record.backup.snapshot_dir).exists());
        }
        let kept = list_sync_backup_records(&backup_parent);
        assert_eq!(kept.len(), 4);
        assert!(
            kept.iter()
                .all(|record| groups[..2].contains(&record.group))
        );
        assert!(sync_backup_prune_candidates(&kept, 2).is_empty());
        assert_eq!(
            prune_sync_backups(&backup_parent, 2).unwrap(),
            SyncPruneOutcome {
                removed_groups: 0,
                removed_snapshots: 0,
                kept_groups: 2,
                kept_snapshots: 4,
            }
        );
        // A retained paired restore point is still complete and usable.
        assert!(
            restore_sync_backup_group(&kept, &groups[0])
                .unwrap()
                .restored_entries
                > 0
        );
        assert_eq!(list_sync_backup_records(&backup_parent).len(), 4);
    }

    #[test]
    fn retention_leaves_unmanaged_artifacts_alone_and_allows_keeping_zero_groups() {
        let sandbox = Sandbox::new("backup-records-prune-unmanaged");
        sandbox.put_left("a.txt", "new");
        sandbox.put_right("a.txt", "old");
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let (_, _) = apply_sync_with_backups(&plan, &[&sandbox.right], &backup_parent).unwrap();
        assert_eq!(list_sync_backup_records(&backup_parent).len(), 1);

        let legacy = backup_parent.join("sync-backup-legacy-without-manifest");
        fs::create_dir_all(&legacy).unwrap();
        let malformed = backup_parent.join(format!("sync-backup-bad{SYNC_BACKUP_METADATA_SUFFIX}"));
        fs::write(&malformed, b"{not json").unwrap();
        let notes = backup_parent.join("notes.txt");
        fs::write(&notes, b"keep me").unwrap();

        let outcome = prune_sync_backups(&backup_parent, 0).unwrap();
        assert_eq!(
            outcome,
            SyncPruneOutcome {
                removed_groups: 1,
                removed_snapshots: 1,
                kept_groups: 0,
                kept_snapshots: 0,
            }
        );
        assert!(list_sync_backup_records(&backup_parent).is_empty());
        assert!(legacy.is_dir());
        assert!(malformed.is_file());
        assert!(notes.is_file());
        assert!(prune_sync_backups(&sandbox.root.join("missing-backups"), 1).is_err());
    }

    #[test]
    fn detected_renames_become_one_way_rename_actions_only() {
        let sandbox = Sandbox::new("sync-renamed-plan");
        sandbox.put_left("old-name.txt", "same content");
        sandbox.put_right("new-name.txt", "same content");
        let options = FolderOptions::default().with_detect_renames(true);
        let comparison =
            crate::folder::compare_folders(&sandbox.left, &sandbox.right, &options).unwrap();
        assert_eq!(comparison.stats.renamed, 1);

        let forward = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(forward.actions.len(), 1);
        assert_eq!(forward.actions[0].kind, SyncActionKind::Rename);
        assert_eq!(
            forward.actions[0].source.as_deref(),
            Some(sandbox.right.join("new-name.txt").as_path())
        );
        assert_eq!(
            forward.actions[0].target,
            sandbox.right.join("old-name.txt")
        );
        assert_eq!(
            forward.actions[0].relative_path,
            "new-name.txt → old-name.txt"
        );
        assert!(
            forward.actions[0]
                .display_line()
                .contains("new-name.txt → old-name.txt")
        );
        assert!(forward.renamed_differences.is_empty());
        assert!(forward.has_destructive_actions());
        assert_eq!(forward.files_to_write(), 0);
        assert_eq!(forward.bytes_to_write(), 0);

        let reverse = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        assert_eq!(reverse.actions.len(), 1);
        assert_eq!(reverse.actions[0].kind, SyncActionKind::Rename);
        assert_eq!(
            reverse.actions[0].source.as_deref(),
            Some(sandbox.left.join("old-name.txt").as_path())
        );
        assert_eq!(reverse.actions[0].target, sandbox.left.join("new-name.txt"));
        assert_eq!(
            reverse.actions[0].relative_path,
            "old-name.txt → new-name.txt"
        );
        assert!(reverse.renamed_differences.is_empty());

        let both_ways = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        assert!(both_ways.actions.is_empty());
        assert!(both_ways.unresolved_differences.is_empty());
        assert_eq!(
            both_ways.renamed_differences,
            vec!["old-name.txt → new-name.txt".to_owned()]
        );
        assert!(!both_ways.has_destructive_actions());

        // Planning never moves or deletes either file.
        assert_eq!(sandbox.read_left("old-name.txt"), "same content");
        assert_eq!(sandbox.read_right("new-name.txt"), "same content");
    }

    #[test]
    fn one_way_rename_preserves_content_in_both_directions() {
        let sandbox = Sandbox::new("sync-renamed-forward");
        sandbox.put_left("old-name.txt", "same content");
        sandbox.put_right("new-name.txt", "same content");
        let options = FolderOptions::default().with_detect_renames(true);
        let comparison =
            crate::folder::compare_folders(&sandbox.left, &sandbox.right, &options).unwrap();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.renamed_files, 1);
        assert_eq!(outcome.changed_entries(), 1);
        assert_eq!(outcome.copied_files, 0);
        assert_eq!(outcome.bytes_written, 0);
        assert_eq!(sandbox.read_right("old-name.txt"), "same content");
        assert!(!sandbox.right.join("new-name.txt").exists());
        assert_eq!(sandbox.read_left("old-name.txt"), "same content");

        let reverse = Sandbox::new("sync-renamed-reverse");
        reverse.put_left("old-name.txt", "same content");
        reverse.put_right("new-name.txt", "same content");
        let comparison =
            crate::folder::compare_folders(&reverse.left, &reverse.right, &options).unwrap();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.renamed_files, 1);
        assert_eq!(reverse.read_left("new-name.txt"), "same content");
        assert!(!reverse.left.join("old-name.txt").exists());
        assert_eq!(reverse.read_right("new-name.txt"), "same content");
    }

    #[test]
    fn renamed_file_is_moved_before_the_now_empty_destination_folder_is_deleted() {
        let sandbox = Sandbox::new("sync-renamed-nested");
        sandbox.put_left("old/name.txt", "same content");
        sandbox.put_right("new/name.txt", "same content");
        let options = FolderOptions::default().with_detect_renames(true);
        let comparison =
            crate::folder::compare_folders(&sandbox.left, &sandbox.right, &options).unwrap();
        assert_eq!(comparison.stats.renamed, 1);

        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(plan.count(SyncActionKind::Rename), 1);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.renamed_files, 1);
        assert_eq!(sandbox.read_right("old/name.txt"), "same content");
        assert!(!sandbox.right.join("new").exists());
        assert!(sandbox.right.join("old").is_dir());

        let reverse = Sandbox::new("sync-renamed-nested-reverse");
        reverse.put_left("old/name.txt", "same content");
        reverse.put_right("new/name.txt", "same content");
        let comparison =
            crate::folder::compare_folders(&reverse.left, &reverse.right, &options).unwrap();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::RightToLeft);
        let outcome = apply_sync(&plan);
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(outcome.renamed_files, 1);
        assert_eq!(reverse.read_left("new/name.txt"), "same content");
        assert!(!reverse.left.join("old").exists());
        assert!(reverse.left.join("new").is_dir());
    }

    #[test]
    fn a_blocked_rename_never_overwrites_and_blocks_the_delete_phase() {
        let sandbox = Sandbox::new("sync-renamed-blocked");
        sandbox.put_left("old-name.txt", "same content");
        sandbox.put_right("new-name.txt", "same content");
        sandbox.put_right("right-only-extra.txt", "keep this file");
        let options = FolderOptions::default().with_detect_renames(true);
        let comparison =
            crate::folder::compare_folders(&sandbox.left, &sandbox.right, &options).unwrap();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(plan.count(SyncActionKind::Rename), 1);
        assert_eq!(plan.count(SyncActionKind::Delete), 1);

        // A file appeared at the rename destination after the preview.
        sandbox.put_right("old-name.txt", "existing target");
        let outcome = apply_sync(&plan);
        assert!(!outcome.is_ok());
        assert_eq!(outcome.renamed_files, 0);
        assert_eq!(outcome.deleted_files, 0);
        assert!(outcome.deletions_skipped);
        assert!(
            outcome
                .errors
                .iter()
                .any(|error| error.contains("destination already exists"))
        );
        assert_eq!(sandbox.read_right("old-name.txt"), "existing target");
        assert_eq!(sandbox.read_right("new-name.txt"), "same content");
        assert_eq!(sandbox.read_right("right-only-extra.txt"), "keep this file");
    }

    #[test]
    fn restore_rejects_tampered_snapshot_payload_before_touching_target() {
        let sandbox = Sandbox::new("backup-tampered");
        sandbox.put_left("change.txt", "new content");
        sandbox.put_right("change.txt", "old content");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();

        let (outcome, backup) =
            apply_sync_with_backup(&plan, &sandbox.right, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        let target_after_sync = tree_fingerprint(&sandbox.right);
        assert_eq!(sandbox.read_right("change.txt"), "new content");

        fs::write(backup.snapshot_dir.join("change.txt"), b"tampered backup").unwrap();
        let error = restore_sync_backup(&backup).unwrap_err();
        assert!(error.contains("integrity check failed"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.right), target_after_sync);
        assert_eq!(sandbox.read_right("change.txt"), "new content");
        assert!(
            list_sync_backup_records(&backup_parent).is_empty(),
            "a tampered snapshot must not be offered as a restore point"
        );
    }

    #[test]
    fn restore_rejects_incomplete_snapshot_and_missing_metadata() {
        let sandbox = Sandbox::new("backup-missing-entry");
        sandbox.put_left("change.txt", "new content");
        sandbox.put_right("change.txt", "old content");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();

        let (outcome, backup) =
            apply_sync_with_backup(&plan, &sandbox.right, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        let target_after_sync = tree_fingerprint(&sandbox.right);

        fs::remove_file(backup.snapshot_dir.join("change.txt")).unwrap();
        let error = restore_sync_backup(&backup).unwrap_err();
        assert!(error.contains("incomplete"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.right), target_after_sync);
        assert!(list_sync_backup_records(&backup_parent).is_empty());

        let second = Sandbox::new("backup-missing-manifest");
        second.put_left("change.txt", "new content");
        second.put_right("change.txt", "old content");
        let comparison = second.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = second.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let (outcome, backup) =
            apply_sync_with_backup(&plan, &second.right, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        let target_after_sync = tree_fingerprint(&second.right);

        let manifest = backup_metadata_path(&backup.snapshot_dir);
        assert!(manifest.is_file());
        fs::remove_file(&manifest).unwrap();
        let error = restore_sync_backup(&backup).unwrap_err();
        assert!(error.contains("metadata"), "{error}");
        assert_eq!(tree_fingerprint(&second.right), target_after_sync);
        assert!(list_sync_backup_records(&backup_parent).is_empty());
    }

    #[test]
    fn two_way_restore_preflights_every_snapshot_before_changing_either_target() {
        let sandbox = Sandbox::new("two-way-preflight");
        sandbox.put_left("left-only.txt", "from left");
        sandbox.put_right("right-only.txt", "from right");
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let left_before = tree_fingerprint(&sandbox.left);
        let right_before = tree_fingerprint(&sandbox.right);

        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::BothWays);
        let targets: [&Path; 2] = [&sandbox.left, &sandbox.right];
        let (outcome, backups) = apply_sync_with_backups(&plan, &targets, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        assert_eq!(backups.len(), 2);
        let left_after_sync = tree_fingerprint(&sandbox.left);
        let right_after_sync = tree_fingerprint(&sandbox.right);
        assert_ne!(left_after_sync, left_before);
        assert_ne!(right_after_sync, right_before);

        // The second snapshot belongs to the right target. Corrupt only that
        // copy; a safe undo must notice before rolling back the first target.
        assert_eq!(sandbox.read_right("right-only.txt"), "from right");
        fs::write(backups[1].snapshot_dir.join("right-only.txt"), b"bad copy").unwrap();
        let error = restore_sync_backups(&backups).unwrap_err();
        assert!(error.contains("restored 0 of 2"), "{error}");
        assert!(error.contains("integrity check failed"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.left), left_after_sync);
        assert_eq!(tree_fingerprint(&sandbox.right), right_after_sync);
    }

    #[test]
    fn restore_rejects_a_target_folder_nested_inside_the_snapshot() {
        let sandbox = Sandbox::new("restore-nested-target");
        sandbox.put_left("change.txt", "new content");
        sandbox.put_right("change.txt", "old content");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();
        let (outcome, backup) =
            apply_sync_with_backup(&plan, &sandbox.right, &backup_parent).unwrap();
        assert!(outcome.is_ok(), "{:?}", outcome.errors);
        let target_after_sync = tree_fingerprint(&sandbox.right);

        let nested = backup.snapshot_dir.join("nested-target");
        fs::create_dir_all(&nested).unwrap();
        let crafted = SyncBackup {
            target_root: nested,
            snapshot_dir: backup.snapshot_dir.clone(),
            entry_count: backup.entry_count,
        };
        let error = restore_sync_backup(&crafted).unwrap_err();
        assert!(
            error.contains("must not be inside the safety snapshot"),
            "{error}"
        );
        assert_eq!(tree_fingerprint(&sandbox.right), target_after_sync);
    }

    #[test]
    fn destination_replaced_by_folder_after_preview_fails_overwrite_and_keeps_deletions_skipped() {
        let sandbox = Sandbox::new("destination-type-swap");
        sandbox.put_left("replace.txt", "new content");
        sandbox.put_right("replace.txt", "old content");
        sandbox.put_right("obsolete.txt", "keep until write succeeds");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        assert_eq!(plan.count(SyncActionKind::Overwrite), 1);
        assert_eq!(plan.count(SyncActionKind::Delete), 1);

        // After preview, the destination file is swapped for a folder holding
        // unrelated data. The planned overwrite must fail without destroying it,
        // and the delete phase must not run after the failed write.
        fs::remove_file(sandbox.right.join("replace.txt")).unwrap();
        fs::create_dir_all(sandbox.right.join("replace.txt")).unwrap();
        sandbox.put_right("replace.txt/intruder.txt", "keep this folder");

        let outcome = apply_sync(&plan);
        assert!(!outcome.is_ok());
        assert_eq!(outcome.overwritten_files, 0);
        assert_eq!(outcome.deleted_files, 0);
        assert!(outcome.deletions_skipped);
        assert_eq!(
            sandbox.read_right("obsolete.txt"),
            "keep until write succeeds"
        );
        assert_eq!(
            sandbox.read_right("replace.txt/intruder.txt"),
            "keep this folder"
        );
    }

    #[test]
    fn empty_and_duplicate_sync_roots_are_rejected_before_snapshot_or_write() {
        let sandbox = Sandbox::new("empty-duplicate-roots");
        sandbox.put_left("new.txt", "new");
        sandbox.put_right("old.txt", "old");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let backup_parent = sandbox.root.join("backups");
        fs::create_dir_all(&backup_parent).unwrap();

        let error = validate_sync_plan_targets(&plan, &[]).unwrap_err();
        assert!(error.contains("no sync target folders"), "{error}");
        let error = apply_sync_with_backups(&plan, &[], &backup_parent).unwrap_err();
        assert!(error.contains("no sync target folders"), "{error}");
        assert_eq!(fs::read_dir(&backup_parent).unwrap().count(), 0);
        assert_eq!(sandbox.read_right("old.txt"), "old");

        // A second spelling which canonicalises to the same folder must not
        // let a two-way plan create two snapshots of one target.
        fs::create_dir_all(sandbox.right.join("placeholder")).unwrap();
        let alias = sandbox.right.join("placeholder").join("..");
        let right_before = tree_fingerprint(&sandbox.right);
        let error =
            apply_sync_with_backups(&plan, &[&sandbox.right, &alias], &backup_parent).unwrap_err();
        assert!(error.contains("listed more than once"), "{error}");
        assert_eq!(tree_fingerprint(&sandbox.right), right_before);
        assert!(!sandbox.right.join("new.txt").exists());
        assert_eq!(fs::read_dir(&backup_parent).unwrap().count(), 0);
    }

    #[test]
    fn unicode_tree_sync_is_idempotent_and_matches_source_sha256_digests() {
        let sandbox = Sandbox::new("unicode-idempotent");
        sandbox.put_left("资料/报告 2026.txt", "版本一\n第二行\n");
        sandbox.put_left("子目录/emoji-✅.md", "# 标题\n内容\n");
        sandbox.put_right("资料/报告 2026.txt", "旧内容\n");
        let comparison = sandbox.compare();
        let plan = SyncPlan::from_comparison(&comparison, SyncDirection::LeftToRight);
        let first = apply_sync(&plan);
        assert!(first.is_ok(), "{:?}", first.errors);
        assert_eq!(first.copied_files, 1);
        assert_eq!(first.overwritten_files, 1);

        for relative in ["资料/报告 2026.txt", "子目录/emoji-✅.md"] {
            let left = sandbox.left.join(relative);
            let right = sandbox.right.join(relative);
            assert_eq!(fs::read(&left).unwrap(), fs::read(&right).unwrap());
            assert_eq!(sha256_file(&left).unwrap(), sha256_file(&right).unwrap());
        }
        let after_first = tree_fingerprint(&sandbox.right);
        assert!(sandbox.compare().is_identical());
        let next = SyncPlan::from_comparison(&sandbox.compare(), SyncDirection::LeftToRight);
        assert!(next.is_empty());
        let second = apply_sync(&next);
        assert!(second.is_ok());
        assert_eq!(second.changed_entries(), 0);
        assert_eq!(tree_fingerprint(&sandbox.right), after_first);
    }
}
