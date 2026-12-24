//! Plain desktop state containers and small pure state helpers.
//!
//! These types were moved verbatim from `app.rs` so the orchestration shell
//! can stay focused on user intent. `app.rs` re-exports them at their
//! original paths.

use std::path::{Path, PathBuf};

use cpui::Bitmap;
use fcompare_core::{
    ArchiveComparison, ArchiveEntry, ArchiveEntryPreview, ConflictChoice, ImageComparison,
    Mp3Comparison, PatchStats, Report, ReportFormat, SyncBackup, SyncBackupRecord, SyncDirection,
    SyncOutcome, SyncPlan, TextBackupRecord, TextComparison, TextTransferDirection,
    TextWriteBackup, VersionComparison, VersionRanking, apply_sync, apply_sync_with_backups,
    validate_sync_plan_targets,
};

use crate::config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Compare,
    Merge,
}

/// The most recent comparison, typed by engine. Exactly one variant is stored
/// at a time.
#[derive(Clone)]
pub enum Results {
    Text(TextComparison),
    Folder(fcompare_core::FolderComparison),
    Archive(ArchiveComparison),
    Table(fcompare_core::TableComparison),
    Image(ImageComparison),
    Hex(fcompare_core::HexComparison),
    Mp3(Box<Mp3Comparison>),
    Version(VersionComparison),
    VersionRank(VersionRanking),
}

impl Results {
    pub fn is_identical(&self) -> bool {
        match self {
            Results::Text(c) => c.is_identical(),
            Results::Folder(c) => c.is_identical(),
            Results::Archive(c) => c.is_identical(),
            Results::Table(c) => c.is_identical(),
            Results::Image(c) => c.is_identical(),
            Results::Hex(c) => c.is_identical(),
            Results::Mp3(c) => c.is_identical(),
            Results::Version(c) => c.is_equivalent(),
            Results::VersionRank(r) => r.entries.iter().all(|e| !e.tied_with_previous),
        }
    }
}

/// Formats stored 0-based alignment anchors as a 1-based `L:R` list for editing.
pub fn format_alignment_anchors_input(anchors: &[(usize, usize)]) -> String {
    anchors
        .iter()
        .map(|(l, r)| format!("{}:{}", l + 1, r + 1))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Bitmaps decoded from the first embedded ID3 cover on each side. They are
/// rebuilt lazily against the comparison generation, just like image previews.
#[derive(Default)]
pub struct Mp3CoverCache {
    pub generation: u64,
    pub left: Option<Bitmap>,
    pub right: Option<Bitmap>,
}

pub struct ReportState {
    pub report: Option<Report>,
    pub format: ReportFormat,
    pub preview: String,
    pub error: Option<String>,
    pub message: Option<String>,
}

impl Default for ReportState {
    fn default() -> Self {
        Self {
            report: None,
            format: ReportFormat::Markdown,
            preview: String::new(),
            error: None,
            message: None,
        }
    }
}

pub struct SyncState {
    pub direction: SyncDirection,
    pub plan: Option<SyncPlan>,
    pub acknowledged: bool,
    pub outcome: Option<SyncOutcome>,
    /// When set (the default), complete snapshots of the destination (or both
    /// folders for a two-way update) are made before files change so the sync
    /// can be undone from the same dialog.
    pub backup_enabled: bool,
    pub backups: Vec<SyncBackup>,
    pub undo_message: Option<String>,
    pub undo_failed: bool,
}

impl Default for SyncState {
    fn default() -> Self {
        Self {
            direction: SyncDirection::LeftToRight,
            plan: None,
            acknowledged: false,
            outcome: None,
            backup_enabled: true,
            backups: Vec::new(),
            undo_message: None,
            undo_failed: false,
        }
    }
}

/// State for the saved sync restore points dialog.
pub struct SyncHistoryState {
    pub records: Vec<SyncBackupRecord>,
    pub selected: Option<usize>,
    pub restore_group: bool,
    pub acknowledged: bool,
    pub message: Option<String>,
    pub error: Option<String>,
    /// Number of newest sync sets retained by the explicit prune action.
    pub keep_groups: usize,
    pub confirm_prune: bool,
    pub prune_acknowledged: bool,
}

impl Default for SyncHistoryState {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            selected: None,
            restore_group: false,
            acknowledged: false,
            message: None,
            error: None,
            keep_groups: 5,
            confirm_prune: false,
            prune_acknowledged: false,
        }
    }
}

/// State for the persistent text safety-copy dialog. Successive restarts keep
/// these restore points because they are read from manifests under the config
/// folder instead of the in-memory Undo stack.
pub struct TextHistoryState {
    pub records: Vec<TextBackupRecord>,
    pub selected: Option<usize>,
    pub acknowledged: bool,
    pub message: Option<String>,
    pub error: Option<String>,
    /// Number of newest text restore points retained by the explicit prune action.
    pub keep_restore_points: usize,
    pub confirm_prune: bool,
    pub prune_acknowledged: bool,
}

impl Default for TextHistoryState {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            selected: None,
            acknowledged: false,
            message: None,
            error: None,
            keep_restore_points: 5,
            confirm_prune: false,
            prune_acknowledged: false,
        }
    }
}

/// Input state for the named saved-session library dialog.
#[derive(Default)]
pub struct SavedSessionsState {
    pub name: String,
    pub selected: Option<usize>,
    pub confirm_delete: Option<usize>,
    pub message: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PendingHunkTransfer {
    pub hunk_index: usize,
    pub direction: TextTransferDirection,
    pub target_path: PathBuf,
    pub preview: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditSide {
    Left,
    Right,
}

impl TextEditSide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "左侧",
            Self::Right => "右侧",
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextDraft {
    pub side: TextEditSide,
    pub path: PathBuf,
    pub buffer: String,
    pub original: String,
    pub encoding: String,
}

/// One-line editor draft opened from a selected text difference hunk.
#[derive(Clone, Debug)]
pub struct LineDraft {
    pub side: TextEditSide,
    pub path: PathBuf,
    pub line_no: usize,
    pub original: String,
    pub original_line: String,
    pub buffer: String,
    pub encoding: String,
}

/// A unified diff that matched a text file, waiting for preview confirmation.
#[derive(Clone, Debug)]
pub struct PendingPatchApply {
    pub side: TextEditSide,
    pub target_path: PathBuf,
    pub preview: String,
    pub stats: PatchStats,
    pub both_sides_match: bool,
}

/// Transient feedback and the pending confirmation for hunk-level text edits.
#[derive(Default)]
pub struct TextEditState {
    pub pending: Option<PendingHunkTransfer>,
    /// A full-file editor draft, or `None` when the `text-edit` dialog is closed.
    pub draft: Option<TextDraft>,
    /// A one-line editor draft for the selected text difference row.
    pub line_draft: Option<LineDraft>,
    pub message: Option<String>,
    pub error: Option<String>,
    /// A unified diff application waiting for `patch-apply` confirmation.
    pub pending_patch_apply: Option<PendingPatchApply>,
    pub patch_error: Option<String>,
    /// Exact original bytes for each text write in this text session, oldest
    /// first. Successive writes stack here; Undo restores the newest one first.
    /// Every backup stays in the config folder, but the stack is cleared when
    /// the user switches tools or reloads the comparison inputs.
    pub undo: Vec<TextWriteBackup>,
    /// Text writes removed from the Undo stack, newest last. A redo rewrites
    /// these exact post-write bytes and puts the matching backup back on the
    /// Undo stack; any new write invalidates this branch.
    pub redo: Vec<TextRedoRecord>,
}

/// The exact bytes that were on disk after a text write and the undo handle
/// which restores the bytes from before that write.
#[derive(Clone)]
pub struct TextRedoRecord {
    pub target_path: PathBuf,
    pub bytes: Vec<u8>,
    pub undo: TextWriteBackup,
}

/// A read-only preview of one archive entry, opened from the archive detail
/// panel or by pressing Enter on the selected row. The bytes were already
/// inflated and CRC-checked by the core; only a bounded body is retained here.
#[derive(Clone)]
pub struct ArchivePreviewState {
    pub side: TextEditSide,
    pub archive_path: PathBuf,
    pub entry_path: String,
    pub method: u16,
    pub preview: std::result::Result<ArchiveEntryPreview, String>,
}

/// An archive entry waiting for the system Save dialog to choose its output
/// file. It is kept until the dialog reports a chosen path, a cancellation, or
/// an unavailable dialog.
#[derive(Clone)]
pub struct PendingArchiveExport {
    pub side: TextEditSide,
    pub archive_path: PathBuf,
    pub entry: ArchiveEntry,
}

/// A whole archive waiting for the user to choose an empty destination folder.
#[derive(Clone)]
pub struct PendingArchiveExtractAll {
    pub side: TextEditSide,
    pub archive_path: PathBuf,
}

/// The first embedded MP3 cover waiting for a destination from the Save dialog.
#[derive(Clone)]
pub struct PendingMp3CoverExport {
    pub side: TextEditSide,
    pub source_mp3: PathBuf,
    pub bytes: Vec<u8>,
}

/// Apply a sync plan, optionally taking a complete safety snapshot of the
/// destination root first. The snapshot lives under fcompare's config folder so
/// it never becomes a visible entry in the compared folders.
pub fn apply_folder_sync(
    plan: &SyncPlan,
    comparison: &fcompare_core::FolderComparison,
    direction: SyncDirection,
    backup_enabled: bool,
) -> (SyncOutcome, Vec<SyncBackup>) {
    let targets: Vec<&Path> = match direction {
        SyncDirection::LeftToRight => vec![comparison.right_root.as_path()],
        SyncDirection::RightToLeft => vec![comparison.left_root.as_path()],
        SyncDirection::BothWays => {
            vec![
                comparison.left_root.as_path(),
                comparison.right_root.as_path(),
            ]
        }
    };
    let compared_roots = [
        comparison.left_root.as_path(),
        comparison.right_root.as_path(),
    ];
    // Every compared root must be disjoint (a folder nested inside the other
    // makes a sync self-referential), and every planned write must fall below
    // the root(s) this direction will actually back up and modify.
    for roots in [compared_roots.as_slice(), targets.as_slice()] {
        if let Err(error) = validate_sync_plan_targets(plan, roots) {
            return (
                SyncOutcome {
                    errors: vec![format!("同步未应用：{error}")],
                    ..SyncOutcome::default()
                },
                Vec::new(),
            );
        }
    }
    if !backup_enabled {
        return (apply_sync(plan), Vec::new());
    }
    let backup_parent = config::config_dir().join("backups");
    if let Err(error) = std::fs::create_dir_all(&backup_parent) {
        return (
            SyncOutcome {
                errors: vec![format!(
                    "无法准备安全备份文件夹 {}：{error}",
                    backup_parent.display()
                )],
                ..SyncOutcome::default()
            },
            Vec::new(),
        );
    }
    match apply_sync_with_backups(plan, &targets, &backup_parent) {
        Ok((outcome, backups)) => (outcome, backups),
        Err(error) => (
            SyncOutcome {
                errors: vec![format!("同步未应用：{error}")],
                ..SyncOutcome::default()
            },
            Vec::new(),
        ),
    }
}

#[derive(Default)]
pub struct MergeState {
    pub base: String,
    pub left: String,
    pub right: String,
    pub output: String,
    pub ran: bool,
    pub conflicts: usize,
    pub message: Option<String>,
    /// One optional choice per conflict in `output`, in document order.
    pub choices: Vec<Option<ConflictChoice>>,
    /// The final text after every conflict has a choice; `None` while some are
    /// still undecided or when the merge is clean.
    pub resolved: Option<String>,
    /// A result the user edited by hand. It takes precedence over `resolved`
    /// and is cleared when the inputs, a conflict choice, or the merge change.
    pub manual_result: Option<String>,
    /// Draft text while the `merge-edit` dialog is open.
    pub edit_draft: Option<String>,
}

impl MergeState {
    /// Forget the previous result while keeping the three input editors.
    pub fn clear_result(&mut self) {
        self.output.clear();
        self.conflicts = 0;
        self.ran = false;
        self.choices.clear();
        self.resolved = None;
        self.manual_result = None;
        self.edit_draft = None;
    }

    /// Rebuild the marker-free text once every conflict has a choice.
    pub fn rebuild_resolution(&mut self) {
        self.manual_result = None;
        if !self.ran || self.conflicts == 0 {
            self.resolved = None;
            return;
        }
        let all_decided =
            self.choices.len() == self.conflicts && self.choices.iter().all(Option::is_some);
        if !all_decided {
            self.resolved = None;
            return;
        }
        match fcompare_core::resolve_conflicts(&self.output, &self.choices) {
            Ok(text) => self.resolved = Some(text),
            Err(error) => {
                self.resolved = None;
                self.message = Some(format!("无法解决冲突：{error}"));
            }
        }
    }

    /// The text a save action should write: resolved output when available,
    /// otherwise the raw merge result (which may still contain markers).
    pub fn save_text(&self) -> &str {
        self.manual_result
            .as_deref()
            .or(self.resolved.as_deref())
            .unwrap_or(&self.output)
    }

    /// Text currently shown in the result preview.
    pub fn preview_text(&self) -> &str {
        self.save_text()
    }
}

pub const REPORT_FORMATS: [(ReportFormat, &str); 4] = [
    (ReportFormat::Text, "Plain text"),
    (ReportFormat::Markdown, "Markdown"),
    (ReportFormat::Html, "HTML"),
    (ReportFormat::Json, "JSON"),
];

pub const SYNC_DIRECTIONS: [(SyncDirection, &str); 3] = [
    (SyncDirection::LeftToRight, "左 → 右（使右侧与左侧一致）"),
    (SyncDirection::RightToLeft, "左 ← 右（使左侧与右侧一致）"),
    (SyncDirection::BothWays, "左 ↔ 右（较新者优先，补齐缺失项）"),
];

pub const SYNC_RETENTION_OPTIONS: [(usize, &str); 4] = [
    (1, "保留最新 1 组同步"),
    (5, "保留最新 5 组同步"),
    (10, "保留最新 10 组同步"),
    (20, "保留最新 20 组同步"),
];

pub const TEXT_RETENTION_OPTIONS: [(usize, &str); 4] = [
    (1, "保留最新 1 个文本恢复点"),
    (5, "保留最新 5 个文本恢复点"),
    (10, "保留最新 10 个文本恢复点"),
    (20, "保留最新 20 个文本恢复点"),
];
