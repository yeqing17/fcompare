//! Application state, orchestration and the desktop shell.
//!
//! The comparison engines in `fcompare-core` are pure and synchronous. This
//! module turns user intent (buttons, dialogs, shortcuts) into engine calls and
//! persists the small pieces of state that make the workbench feel like a
//! desktop application rather than a demo.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cpui::{
    App, Bitmap, FileDialog, FileDialogOutcome, IconName, Key, Scrollbar, Shortcut, Ui, Window,
};
use fcompare_core::{
    ARCHIVE_PREVIEW_LIMIT, ArchiveComparison, ArchiveEntry, ArchiveEntryPreview, CompareMode,
    ConflictChoice, ImageComparison, Mp3Comparison, PatchStats, RecentFiles, Report, ReportFormat,
    SavedSession, Session, SessionLibrary, SyncActionKind, SyncBackup, SyncBackupRecord,
    SyncDirection, SyncOutcome, SyncPlan, TextBackupRecord, TextComparison, TextTransferDirection,
    TextWriteBackup, VersionComparison, VersionRankEntry, VersionRanking, ViewFilter, apply_sync,
    apply_sync_with_backups, apply_unified_patch, extract_archive_all, extract_archive_entry,
    list_sync_backup_records, list_text_backup_records, preview_archive_entry, prune_sync_backups,
    prune_text_backups, read_text_with_encoding, restore_sync_backup, restore_sync_backup_group,
    restore_sync_backups, restore_text_backup, sync_backup_prune_candidates, table_row_tsv,
    text_backup_prune_candidates, transfer_hunk, validate_sync_plan_targets, write_report,
    write_text_preserving_encoding_with_backup,
};

use crate::config::{self, ThemeChoice};
use crate::theme::{self, Palette};
use crate::{detail_views, views};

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

/// Bitmaps decoded for the image viewer, rebuilt lazily when a new comparison
/// completes (`generation` changes).
pub struct ImageCache {
    pub generation: u64,
    pub left: Option<Bitmap>,
    pub right: Option<Bitmap>,
    pub diff: Option<Bitmap>,
    pub error: Option<String>,
    /// Multiplier on the fitted preview size. A new comparison resets it to 1.
    pub zoom: f32,
    /// Last pointer position while dragging a preview. The three previews pan together.
    pub drag_pointer: Option<(f32, f32)>,
    /// Reset the preview scroll offsets on the next frame (new comparison or zoom change).
    pub reset_pan: bool,
    /// Draft text for the manual X offset field so typing `-` does not snap back to 0.
    pub offset_x_text: String,
    pub offset_y_text: String,
    pub search_radius_text: String,
    pub pending_diff_png: Option<Vec<u8>>,
    pub export_format: fcompare_core::ImageExportFormat,
    pub crop_text: String,
    pub pending_export_label: String,
    pub diff_export_message: Option<String>,
    pub diff_export_error: Option<String>,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self {
            generation: 0,
            left: None,
            right: None,
            diff: None,
            error: None,
            zoom: 1.0,
            drag_pointer: None,
            reset_pan: false,
            offset_x_text: "0".to_owned(),
            offset_y_text: "0".to_owned(),
            search_radius_text: fcompare_core::DEFAULT_OFFSET_SEARCH_RADIUS.to_string(),
            pending_diff_png: None,
            export_format: fcompare_core::ImageExportFormat::Png,
            crop_text: String::new(),
            pending_export_label: "差异图".to_owned(),
            diff_export_message: None,
            diff_export_error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageExportSide {
    Left,
    Right,
    Diff,
}

pub fn default_image_export_filename(
    side: ImageExportSide,
    format: fcompare_core::ImageExportFormat,
) -> String {
    let stem = match side {
        ImageExportSide::Left => "fcompare-image-left",
        ImageExportSide::Right => "fcompare-image-right",
        ImageExportSide::Diff => "fcompare-image-diff",
    };
    format!("{stem}.{}", format.extension())
}

/// Encodes one of the three aligned images (left, right or diff overlay) with an
/// optional crop spec (`X,Y,W,H`, empty = full aligned canvas).
pub fn encode_image_export(
    comparison: &fcompare_core::ImageComparison,
    side: ImageExportSide,
    crop_text: &str,
    format: fcompare_core::ImageExportFormat,
) -> std::result::Result<(Vec<u8>, String), String> {
    let trimmed = crop_text.trim();
    let crop = if trimmed.is_empty() {
        None
    } else {
        Some(fcompare_core::parse_image_crop(trimmed).map_err(|e| e.to_string())?)
    };
    if let Some(crop) = crop {
        crop.validate(
            comparison.stats.canvas_width,
            comparison.stats.canvas_height,
        )
        .map_err(|e| e.to_string())?;
    }
    let (image, label) = match side {
        ImageExportSide::Left => (comparison.aligned(false), "左侧对齐图"),
        ImageExportSide::Right => (comparison.aligned(true), "右侧对齐图"),
        ImageExportSide::Diff => (comparison.diff.clone(), "差异叠加图"),
    };
    fcompare_core::render_export_image(&image, crop, format)
        .map(|bytes| (bytes, label.to_owned()))
        .map_err(|e| e.to_string())
}

/// Parses a manual pixel offset input; empty input means 0 and values must lie in ±MAX_IMAGE_OFFSET.
pub fn parse_image_offset_input(value: &str) -> Option<i32> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    trimmed.parse::<i32>().ok().filter(|offset| {
        (-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET).contains(offset)
    })
}

/// Parses the auto-align search radius (0..=MAX_OFFSET_SEARCH_RADIUS pixels).
pub fn parse_image_radius_input(value: &str) -> Option<u32> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|radius| *radius <= fcompare_core::MAX_OFFSET_SEARCH_RADIUS)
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
fn apply_folder_sync(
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

pub struct FCompareApp {
    pub session: Session,
    pub tab_list: crate::tabs::TabList,
    pub tool: Tool,
    pub results: Option<Results>,
    pub error: Option<String>,
    pub filter: String,
    pub selected: Option<usize>,
    pub scroll_request: Option<usize>,
    /// A Previous/Next request raised by a keyboard shortcut and consumed by
    /// the active text, folder, or archive view's filter bar in this frame.
    pub(crate) pending_nav: views::NavAction,
    /// Ctrl+F requested keyboard focus for the active result view's filter input.
    /// Consumed by `filter_bar` on the following pass.
    pub(crate) focus_filter: bool,
    pub theme: ThemeChoice,
    pub applied_theme: Option<ThemeChoice>,
    pub recent: RecentFiles,
    pub saved_library: SessionLibrary,
    pub saved_sessions: SavedSessionsState,
    pub logo: Option<Bitmap>,
    pub left_path: String,
    pub right_path: String,
    pub version_left: String,
    pub version_right: String,
    /// Presentation-only direction for the batch version ranking view.
    pub version_rank_descending: bool,
    pub show_input: bool,
    /// Beyond Compare-style focused workspace: the navigation sidebar can be
    /// folded away so the two comparison panes get the whole window.
    pub nav_open: bool,
    pub last_ms: f64,
    pub generation: u64,
    pub merge: MergeState,
    pub report: ReportState,
    pub image: ImageCache,
    pub text_anchor_input: String,
    pub mp3_cover: Mp3CoverCache,
    pub sync: SyncState,
    pub sync_history: SyncHistoryState,
    pub text_edit: TextEditState,
    pub text_history: TextHistoryState,
    /// The archive entry whose read-only content preview dialog is open.
    pub archive_preview: Option<ArchivePreviewState>,
    /// An archive entry waiting for a user-chosen export destination.
    pub archive_export: Option<PendingArchiveExport>,
    /// An archive waiting for a user-chosen empty destination folder.
    pub archive_extract_all: Option<PendingArchiveExtractAll>,
    /// Outcome banner for the most recent archive extraction in this view.
    pub archive_message: Option<String>,
    pub archive_error: Option<String>,
    /// Unified diff waiting for the native Save dialog to choose a destination.
    pub pending_patch: Option<String>,
    /// An embedded MP3 cover waiting for the native Save dialog.
    pub pending_mp3_cover: Option<PendingMp3CoverExport>,
    pub mp3_export_message: Option<String>,
    pub mp3_export_error: Option<String>,
    /// Feedback from the Explorer context-menu install/uninstall buttons.
    pub explorer_message: Option<String>,
}

impl FCompareApp {
    pub fn new() -> Self {
        let session = config::load_session();
        let text_anchor_input = format_alignment_anchors_input(&session.text.alignment_anchors);
        let theme = config::load_theme();
        let recent = config::load_recent();
        let saved_library = config::load_saved_sessions();
        let left_path = session
            .left
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let right_path = session
            .right
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let logo = Bitmap::from_png(include_bytes!("../assets/icon-128.png")).ok();
        let mut app = Self {
            session,
            tab_list: crate::tabs::TabList::new(crate::tabs::ComparisonTab::blank(
                CompareMode::Text,
            )),
            tool: Tool::Compare,
            results: None,
            error: None,
            filter: String::new(),
            selected: None,
            scroll_request: None,
            pending_nav: views::NavAction::None,
            focus_filter: false,
            theme,
            applied_theme: None,
            recent,
            saved_library,
            saved_sessions: SavedSessionsState::default(),
            logo,
            left_path,
            right_path,
            version_left: String::new(),
            version_right: String::new(),
            version_rank_descending: false,
            show_input: true,
            nav_open: true,
            last_ms: 0.0,
            generation: 0,
            merge: MergeState::default(),
            report: ReportState::default(),
            image: ImageCache::default(),
            text_anchor_input,
            mp3_cover: Mp3CoverCache::default(),
            sync: SyncState::default(),
            sync_history: SyncHistoryState::default(),
            text_edit: TextEditState::default(),
            text_history: TextHistoryState::default(),
            archive_preview: None,
            archive_export: None,
            archive_extract_all: None,
            archive_message: None,
            archive_error: None,
            pending_patch: None,
            pending_mp3_cover: None,
            mp3_export_message: None,
            mp3_export_error: None,
            explorer_message: None,
        };
        if let Some(request) = crate::explorer::startup_request() {
            match request {
                crate::explorer::StartupRequest::Compare { left, right } => {
                    let mode = crate::explorer::guess_mode(left, right);
                    app.session = Session {
                        mode,
                        left: Some(left.clone()),
                        right: Some(right.clone()),
                        ..Session::default()
                    };
                    app.left_path = left.display().to_string();
                    app.right_path = right.display().to_string();
                    app.run_compare();
                }
                crate::explorer::StartupRequest::MissingLeft { right } => {
                    app.session = Session::default();
                    app.left_path.clear();
                    app.right_path = right.display().to_string();
                    app.results = None;
                    app.error = Some("尚未选择左侧文件：请先在资源管理器中右键一个文件，选择“选择左侧文件用于 fcompare 比较”。".into());
                    app.show_input = true;
                }
            }
        }
        app.tab_list = crate::tabs::TabList::new(app.capture_tab_snapshot());
        app
    }

    fn sync_theme(&mut self, ui: &mut Ui<'_>) {
        if self.applied_theme != Some(self.theme) {
            ui.set_appearance(self.theme.appearance());
            self.applied_theme = Some(self.theme);
        }
    }

    pub fn persist_session(&self) {
        let _ = self.session.save(&config::session_path());
    }

    pub fn capture_tab_snapshot(&self) -> crate::tabs::ComparisonTab {
        crate::tabs::ComparisonTab {
            session: self.session.clone(),
            left_path: self.left_path.clone(),
            right_path: self.right_path.clone(),
            version_left: self.version_left.clone(),
            version_right: self.version_right.clone(),
            text_anchor_input: self.text_anchor_input.clone(),
            version_rank_descending: self.version_rank_descending,
            filter: self.filter.clone(),
            selected: self.selected,
            show_input: self.show_input,
            last_ms: self.last_ms,
            results: self.results.clone(),
            error: self.error.clone(),
        }
    }

    pub fn apply_tab_snapshot(&mut self, tab: crate::tabs::ComparisonTab) {
        self.session = tab.session;
        self.left_path = tab.left_path;
        self.right_path = tab.right_path;
        self.version_left = tab.version_left;
        self.version_right = tab.version_right;
        self.text_anchor_input = tab.text_anchor_input;
        self.version_rank_descending = tab.version_rank_descending;
        self.filter = tab.filter;
        self.selected = tab.selected;
        self.show_input = tab.show_input;
        self.last_ms = tab.last_ms;
        self.results = tab.results;
        self.error = tab.error;
        self.tool = Tool::Compare;
        // Per-tab view state / safety caches must never leak across tabs.
        self.scroll_request = None;
        self.pending_nav = views::NavAction::None;
        self.focus_filter = false;
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_extract_all = None;
        self.archive_message = None;
        self.archive_error = None;
        // Force image preview bitmaps to rebuild for the newly active tab while
        // keeping the shared offset text fields aligned with its session.
        self.generation = self.generation.wrapping_add(1);
        self.image.generation = 0;
        self.image.offset_x_text = self.session.image.offset_x.to_string();
        self.image.offset_y_text = self.session.image.offset_y.to_string();
        self.image.search_radius_text = self.session.image.offset_search_radius.to_string();
    }

    pub fn add_comparison_tab(&mut self) -> bool {
        self.tool = Tool::Compare;
        let current = self.capture_tab_snapshot();
        let mode = current.session.mode;
        let blank = crate::tabs::ComparisonTab::blank(mode);
        if let Some(next) = self.tab_list.insert_new(current, blank) {
            self.apply_tab_snapshot(next);
            self.persist_session();
            true
        } else {
            self.error = Some(format!(
                "最多同时打开 {} 个比较标签；可先关闭不用的标签。",
                crate::tabs::MAX_COMPARISON_TABS
            ));
            false
        }
    }

    pub fn switch_comparison_tab(&mut self, index: usize) {
        let current = self.capture_tab_snapshot();
        if let Some(next) = self.tab_list.switch_to(current, index) {
            self.apply_tab_snapshot(next);
            self.persist_session();
        }
    }

    pub fn close_comparison_tab(&mut self, index: usize) {
        let current = self.capture_tab_snapshot();
        let mode = current.session.mode;
        let next = self
            .tab_list
            .close(current, index, crate::tabs::ComparisonTab::blank(mode));
        self.apply_tab_snapshot(next);
        self.persist_session();
    }

    pub fn switch_mode(&mut self, mode: CompareMode) {
        self.tool = Tool::Compare;
        if self.session.mode != mode {
            self.session.mode = mode;
            self.results = None;
            self.error = None;
            self.sync = SyncState::default();
            self.sync_history = SyncHistoryState::default();
            self.text_edit = TextEditState::default();
            self.text_history = TextHistoryState::default();
            self.text_history = TextHistoryState::default();
            self.archive_preview = None;
            self.archive_export = None;
            self.archive_extract_all = None;
            self.archive_message = None;
            self.archive_error = None;
            self.pending_mp3_cover = None;
            self.mp3_export_message = None;
            self.mp3_export_error = None;
            self.filter.clear();
            self.selected = None;
            self.scroll_request = None;
            self.show_input = true;
            self.persist_session();
        } else if self.results.is_none() {
            self.show_input = true;
        }
    }

    pub fn activate_merge(&mut self) {
        self.tool = Tool::Merge;
        self.nav_open = false;
        self.error = None;
        self.sync = SyncState::default();
        self.sync_history = SyncHistoryState::default();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
    }

    /// Swap the two sides of the current editor. Does not re-run the compare;
    /// callers that are viewing results follow this with `run_compare`.
    pub fn swap_inputs(&mut self) {
        if self.tool == Tool::Merge {
            std::mem::swap(&mut self.merge.left, &mut self.merge.right);
            self.merge.clear_result();
            self.merge.message = Some("已交换左右输入。请运行合并以刷新结果。".into());
        } else if self.session.mode == CompareMode::Version {
            std::mem::swap(&mut self.version_left, &mut self.version_right);
        } else {
            std::mem::swap(&mut self.left_path, &mut self.right_path);
        }
        self.selected = None;
        self.scroll_request = None;
        self.filter.clear();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
    }

    fn path_pair(&self) -> Result<(PathBuf, PathBuf), String> {
        let left = self.left_path.trim();
        let right = self.right_path.trim();
        if left.is_empty() || right.is_empty() {
            return Err("比较前请先选择左侧和右侧的输入。".into());
        }
        Ok((PathBuf::from(left), PathBuf::from(right)))
    }

    fn perform_compare(&self) -> Result<Results, String> {
        let mode = self.session.mode;
        if mode == CompareMode::Version {
            if self.session.version_sort_mode {
                let items = parse_version_list_input(&self.session.version_list);
                let ranking = fcompare_core::rank_versions(&items, self.session.version_scheme)
                    .map_err(|e| e.to_string())?;
                return Ok(Results::VersionRank(ranking));
            }
            let comparison = fcompare_core::compare_versions(
                &self.version_left,
                &self.version_right,
                self.session.version_scheme,
            )
            .map_err(|e| e.to_string())?;
            return Ok(Results::Version(comparison));
        }
        let (left, right) = self.path_pair()?;
        match mode {
            CompareMode::Text => {
                fcompare_core::validate_ignore_line_regexes(
                    &self.session.text.ignore_line_regexes,
                )?;
                let encoding = self.session.text.encoding;
                let left_text =
                    read_text_with_encoding(&left, encoding).map_err(|e| e.to_string())?;
                let right_text =
                    read_text_with_encoding(&right, encoding).map_err(|e| e.to_string())?;
                fcompare_core::validate_alignment_anchors(
                    &left_text,
                    &right_text,
                    &self.session.text,
                )?;
                let comparison =
                    fcompare_core::compare_text_with(&left_text, &right_text, &self.session.text);
                Ok(Results::Text(comparison))
            }
            CompareMode::Folder => {
                let comparison =
                    fcompare_core::compare_folders(&left, &right, &self.session.folder)
                        .map_err(|e| e.to_string())?;
                Ok(Results::Folder(comparison))
            }
            CompareMode::Archive => {
                let comparison =
                    fcompare_core::compare_archives(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Archive(comparison))
            }
            CompareMode::Table => {
                let comparison =
                    fcompare_core::compare_table_files(&left, &right, &self.session.table)
                        .map_err(|e| e.to_string())?;
                Ok(Results::Table(comparison))
            }
            CompareMode::Image => {
                let comparison = fcompare_core::compare_images(&left, &right, &self.session.image)
                    .map_err(|e| e.to_string())?;
                Ok(Results::Image(comparison))
            }
            CompareMode::Hex => {
                let comparison =
                    fcompare_core::compare_hex_files(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Hex(comparison))
            }
            CompareMode::Mp3 => {
                let comparison =
                    fcompare_core::compare_mp3(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Mp3(Box::new(comparison)))
            }
            CompareMode::Version => unreachable!("handled above"),
        }
    }

    /// Run the current comparison synchronously. The inputs are small enough in
    /// the common case for this to feel instant; the status says how long it
    /// took for the cases that are not.
    pub fn run_compare(&mut self) {
        self.error = None;
        self.text_edit.message = None;
        self.text_edit.error = None;
        self.text_edit.pending = None;
        self.text_edit.line_draft = None;
        self.text_edit.pending_patch_apply = None;
        self.text_edit.patch_error = None;
        self.pending_patch = None;
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
        let mode = self.session.mode;
        let started = Instant::now();
        match self.perform_compare() {
            Ok(results) => {
                self.last_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.version_rank_descending = false;
                let had_results = self.results.is_some();
                if mode != CompareMode::Version {
                    let left = PathBuf::from(self.left_path.trim());
                    let right = PathBuf::from(self.right_path.trim());
                    self.session.left = Some(left.clone());
                    self.session.right = Some(right.clone());
                    self.recent.add(left, right, mode);
                    config::save_recent(&self.recent);
                }
                self.results = Some(results);
                self.error = None;
                self.show_input = false;
                self.selected = None;
                self.scroll_request = None;
                self.filter.clear();
                self.generation = self.generation.wrapping_add(1);
                // Drop the mode sidebar on the first result so the panes get
                // the full width. "Tools" in the title bar brings it back.
                if !had_results {
                    self.nav_open = false;
                }
                self.persist_session();
            }
            Err(message) => {
                self.last_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.results = None;
                self.error = Some(message);
                self.show_input = true;
                self.selected = None;
                self.scroll_request = None;
            }
        }
    }

    pub fn run_merge(&mut self) {
        if self.merge.base.trim().is_empty()
            && self.merge.left.trim().is_empty()
            && self.merge.right.trim().is_empty()
        {
            self.merge.clear_result();
            self.merge.message = Some("合并前请输入或加载基准、左侧和右侧文本。".into());
            return;
        }
        let outcome =
            fcompare_core::merge_three_way(&self.merge.base, &self.merge.left, &self.merge.right);
        self.merge.output = outcome.text.clone();
        self.merge.conflicts = outcome.conflicts;
        self.merge.ran = true;
        self.merge.choices = vec![None; outcome.conflicts];
        self.merge.resolved = None;
        self.merge.manual_result = None;
        self.merge.edit_draft = None;
        self.merge.message = Some(format!(
            "{} 处冲突 · 结果共 {} 行",
            outcome.conflicts,
            outcome.text.lines().count(),
        ));
    }

    fn load_merge_file(&mut self, which: MergeText, path: &Path) {
        match fcompare_core::read_text(path) {
            Ok(text) => {
                match which {
                    MergeText::Base => self.merge.base = text,
                    MergeText::Left => self.merge.left = text,
                    MergeText::Right => self.merge.right = text,
                }
                self.merge.clear_result();
                self.merge.message = Some(format!("Loaded {}", path.display()));
            }
            Err(error) => {
                self.merge.message = Some(error.to_string());
            }
        }
    }

    fn report_for(&self, results: &Results) -> Report {
        let left = if self.left_path.trim().is_empty() {
            "Left".to_owned()
        } else {
            self.left_path.trim().to_owned()
        };
        let right = if self.right_path.trim().is_empty() {
            "Right".to_owned()
        } else {
            self.right_path.trim().to_owned()
        };
        match results {
            Results::Text(c) => fcompare_core::report_from_text(&left, &right, c),
            Results::Folder(c) => {
                fcompare_core::report_from_folder(c, self.session.show_only_differences)
            }
            Results::Archive(c) => {
                fcompare_core::report_from_archive(c, self.session.show_only_differences)
            }
            Results::Table(c) => fcompare_core::report_from_table(&left, &right, c),
            Results::Image(c) => fcompare_core::report_from_image(&left, &right, c),
            Results::Hex(c) => hex_report(&left, &right, c),
            Results::Mp3(c) => fcompare_core::report_from_mp3(&left, &right, c),
            Results::Version(c) => {
                fcompare_core::report_from_version(&c.left_text, &c.right_text, c)
            }
            Results::VersionRank(ranking) => fcompare_core::report_from_version_ranking(ranking),
        }
    }

    fn install_report(&mut self, report: Report) {
        self.report.report = Some(report);
        self.report.error = None;
        self.report.message = None;
        self.refresh_report_preview();
    }

    pub fn refresh_report_preview(&mut self) {
        self.report.preview = match &self.report.report {
            Some(report) => match report.render(self.report.format) {
                Ok(text) => {
                    self.report.error = None;
                    text
                }
                Err(error) => {
                    self.report.error = Some(error.to_string());
                    String::new()
                }
            },
            None => String::new(),
        };
    }

    /// Build a report from the stored results (top bar action).
    pub fn open_report(&mut self, ui: &mut Ui<'_>) {
        let Some(results) = self.results.as_ref() else {
            return;
        };
        let report = self.report_for(results);
        self.install_report(report);
        ui.open_dialog("report");
    }

    /// Same as [`open_report`](Self::open_report), but for views that are
    /// rendering a temporarily borrowed comparison while `self.results` is
    /// taken out.
    pub fn open_report_for(&mut self, ui: &mut Ui<'_>, results: &Results) {
        let report = self.report_for(results);
        self.install_report(report);
        ui.open_dialog("report");
    }

    /// Start a folder sync preview. Planning is read-only; no file is touched
    /// until the user acknowledges the warning and presses Apply sync.
    pub fn open_sync_preview(
        &mut self,
        ui: &mut Ui<'_>,
        comparison: &fcompare_core::FolderComparison,
    ) {
        // Keep the applied result and its snapshot reachable after a refresh:
        // reopening the dialog in that state offers Undo instead of starting a
        // new preview. Switching tools clears the state in `switch_mode` and
        // `activate_merge`, and opening a fresh preview also resets it.
        if self.sync.backups.is_empty() || self.sync.outcome.is_none() {
            self.sync = SyncState::default();
            self.sync.plan = Some(SyncPlan::from_comparison(comparison, self.sync.direction));
        }
        ui.open_dialog("sync");
    }

    /// Undo the most recently applied sync from its safety snapshot.
    ///
    /// On success the applied outcome is cleared and the dialog can refresh the
    /// comparison to show the restored folders. On failure the snapshot handle
    /// is kept so the user can retry.
    pub fn undo_last_sync(&mut self) {
        let backups = std::mem::take(&mut self.sync.backups);
        if backups.is_empty() {
            return;
        }
        match restore_sync_backups(&backups) {
            Ok(undo) => {
                self.sync.outcome = None;
                self.sync.acknowledged = false;
                self.sync.undo_failed = false;
                self.sync.undo_message = Some(format!(
                    "已撤销同步：从安全快照恢复了 {} 个条目。",
                    undo.restored_entries
                ));
            }
            Err(error) => {
                self.sync.backups = backups;
                self.sync.undo_failed = true;
                self.sync.undo_message = Some(format!("无法撤销上次同步：{error}"));
            }
        }
    }

    /// Open the list of saved sync restore points. Listing the snapshot folder
    /// is read-only; a snapshot is only restored after an explicit confirmation
    /// in the dialog.
    pub fn open_sync_history(&mut self, ui: &mut Ui<'_>) {
        self.sync_history = SyncHistoryState::default();
        self.sync_history.records = list_sync_backup_records(&config::config_dir().join("backups"));
        ui.open_dialog("sync-history");
    }

    fn restore_selected_sync_history(&mut self) {
        let Some(index) = self.sync_history.selected else {
            return;
        };
        let Some(record) = self.sync_history.records.get(index).cloned() else {
            self.sync_history.error = Some("所选恢复点已不存在。".to_owned());
            return;
        };
        let group_count = self
            .sync_history
            .records
            .iter()
            .filter(|other| other.group == record.group)
            .count();
        let restore_group = self.sync_history.restore_group && group_count > 1;
        let outcome = if restore_group {
            restore_sync_backup_group(&self.sync_history.records, &record.group)
        } else {
            restore_sync_backup(&record.backup)
        };
        match outcome {
            Ok(outcome) => {
                self.sync_history.error = None;
                self.sync_history.acknowledged = false;
                self.sync_history.restore_group = false;
                self.sync_history.message = Some(if restore_group {
                    format!(
                        "已恢复 {} 个条目（来自本次同步的 {} 个快照）。其他恢复点未更改。",
                        outcome.restored_entries, group_count
                    )
                } else {
                    format!(
                        "已恢复 {} 个条目到 {}。其他文件夹和恢复点未更改。",
                        outcome.restored_entries,
                        record.backup.target_root.display()
                    )
                });
                // The old in-dialog Undo handles describe the state before this
                // restore. Drop them and re-read the current files.
                self.sync = SyncState::default();
                self.selected = None;
                self.filter.clear();
                self.run_compare();
            }
            Err(error) => {
                self.sync_history.error = Some(format!("无法恢复快照：{error}"));
            }
        }
    }

    /// Open the persistent text restore-point list. Listing manifests touches
    /// nothing on disk; the selected file is replaced only after confirmation.
    pub fn open_text_history(&mut self, ui: &mut Ui<'_>) {
        self.text_history = TextHistoryState::default();
        self.text_history.records = list_text_backup_records(&config::config_dir().join("backups"));
        ui.open_dialog("text-history");
    }

    fn restore_selected_text_history(&mut self) {
        let Some(index) = self.text_history.selected else {
            return;
        };
        let Some(record) = self.text_history.records.get(index).cloned() else {
            self.text_history.error = Some("所选文本恢复点已不存在。".to_owned());
            return;
        };
        match restore_text_backup(&record.backup) {
            Ok(()) => {
                self.text_history.error = None;
                self.text_history.acknowledged = false;
                // The in-memory stacks describe a timeline that no longer leads
                // to the restored file, so drop them before re-reading disk.
                self.text_edit = TextEditState::default();
                self.run_compare();
                self.text_history.message = Some(format!(
                    "已将 {} 个原始字节恢复到 {}。已重新比较文本文件；本会话内的撤销/重做历史已清除，其他恢复点未更改。",
                    record.backup.original_bytes,
                    record.backup.target_path.display()
                ));
            }
            Err(error) => {
                self.text_history.error = Some(format!("无法恢复文本安全副本：{error}"));
            }
        }
    }

    /// Remove the oldest saved sync sets after the explicit confirmation in
    /// the restore-points dialog. Only manifest-backed snapshots are touched.
    fn prune_old_sync_history(&mut self) {
        let backup_parent = config::config_dir().join("backups");
        let keep_groups = self.sync_history.keep_groups;
        match prune_sync_backups(&backup_parent, keep_groups) {
            Ok(outcome) => {
                self.sync_history.records = list_sync_backup_records(&backup_parent);
                self.sync_history.selected = None;
                self.sync_history.restore_group = false;
                self.sync_history.acknowledged = false;
                self.sync_history.confirm_prune = false;
                self.sync_history.prune_acknowledged = false;
                self.sync_history.error = None;
                self.sync_history.message = Some(format!(
                    "已清理 {} 个旧快照（来自 {} 个同步组）。保留了 {} 个快照（位于 {} 个同步组）。",
                    outcome.removed_snapshots,
                    outcome.removed_groups,
                    outcome.kept_snapshots,
                    outcome.kept_groups
                ));
            }
            Err(error) => {
                self.sync_history.records = list_sync_backup_records(&backup_parent);
                self.sync_history.selected = None;
                self.sync_history.restore_group = false;
                self.sync_history.acknowledged = false;
                self.sync_history.confirm_prune = false;
                self.sync_history.prune_acknowledged = false;
                self.sync_history.message = None;
                self.sync_history.error = Some(format!("无法清理旧恢复点：{error}"));
            }
        }
    }

    /// Permanently remove old manifest-backed text restore points after the
    /// explicit confirmation in the Text restore points dialog. Legacy folders
    /// without valid metadata are never touched.
    fn prune_old_text_history(&mut self) {
        let backup_parent = config::config_dir().join("backups");
        let keep_restore_points = self.text_history.keep_restore_points;
        match prune_text_backups(&backup_parent, keep_restore_points) {
            Ok(outcome) => {
                self.text_history.records = list_text_backup_records(&backup_parent);
                self.text_history.selected = None;
                self.text_history.acknowledged = false;
                self.text_history.confirm_prune = false;
                self.text_history.prune_acknowledged = false;
                self.text_history.error = None;
                self.text_history.message = Some(format!(
                    "已清理 {} 个旧文本恢复点，保留了 {} 个文本恢复点。",
                    outcome.removed_restore_points, outcome.kept_restore_points
                ));
            }
            Err(error) => {
                self.text_history.records = list_text_backup_records(&backup_parent);
                self.text_history.selected = None;
                self.text_history.acknowledged = false;
                self.text_history.confirm_prune = false;
                self.text_history.prune_acknowledged = false;
                self.text_history.message = None;
                self.text_history.error = Some(format!("无法清理旧文本恢复点：{error}"));
            }
        }
    }

    /// Build a reviewable replacement for one hunk. Nothing is written until the
    /// user confirms in the `text-transfer` dialog.
    pub fn open_hunk_transfer_preview(
        &mut self,
        ui: &mut Ui<'_>,
        comparison: &TextComparison,
        hunk_index: usize,
        direction: TextTransferDirection,
    ) {
        self.text_edit.error = None;
        let target_text = if direction.target_is_right() {
            &self.right_path
        } else {
            &self.left_path
        };
        let target_path = PathBuf::from(target_text.trim());
        if target_path.as_os_str().is_empty() {
            self.text_edit.error = Some("目标文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match transfer_hunk(comparison, hunk_index, direction) {
            Ok(preview) => {
                self.text_edit.pending = Some(PendingHunkTransfer {
                    hunk_index,
                    direction,
                    target_path,
                    preview,
                });
                ui.open_dialog("text-transfer");
            }
            Err(error) => self.text_edit.error = Some(error),
        }
    }

    /// Open a full-file editor for one side of the current text comparison.
    /// Nothing is written until the draft is confirmed in the `text-edit` dialog.
    pub fn open_text_draft(&mut self, ui: &mut Ui<'_>, side: TextEditSide) {
        self.text_edit.error = None;
        let raw_path = if side == TextEditSide::Left {
            &self.left_path
        } else {
            &self.right_path
        };
        let path = PathBuf::from(raw_path.trim());
        if path.as_os_str().is_empty() {
            self.text_edit.error = Some("文本文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match fcompare_core::read_text(&path) {
            Ok(original) => {
                let encoding = std::fs::read(&path)
                    .map(|bytes| {
                        fcompare_core::detect_text_encoding(&bytes)
                            .label()
                            .to_owned()
                    })
                    .unwrap_or_else(|_| "UTF-8".to_owned());
                self.text_edit.draft = Some(TextDraft {
                    side,
                    path,
                    buffer: original.clone(),
                    original,
                    encoding,
                });
                ui.open_dialog("text-edit");
            }
            Err(error) => {
                self.text_edit.error = Some(format!("无法打开 {}：{error}", path.display()));
            }
        }
    }

    /// Open a one-line editor for the selected text difference row. The line is
    /// read again from disk so that the draft reflects the real file before save.
    pub fn open_line_draft(&mut self, ui: &mut Ui<'_>, side: TextEditSide, line_no: usize) {
        self.text_edit.error = None;
        let raw_path = if side == TextEditSide::Left {
            &self.left_path
        } else {
            &self.right_path
        };
        let path = PathBuf::from(raw_path.trim());
        if path.as_os_str().is_empty() {
            self.text_edit.error = Some("文本文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match fcompare_core::read_text(&path) {
            Ok(original) => match fcompare_core::text_line(&original, line_no) {
                Ok(line) => {
                    let encoding = std::fs::read(&path)
                        .map(|bytes| {
                            fcompare_core::detect_text_encoding(&bytes)
                                .label()
                                .to_owned()
                        })
                        .unwrap_or_else(|_| "UTF-8".to_owned());
                    self.text_edit.line_draft = Some(LineDraft {
                        side,
                        path,
                        line_no,
                        original,
                        original_line: line.clone(),
                        buffer: line,
                        encoding,
                    });
                    ui.open_dialog("line-edit");
                }
                Err(error) => {
                    self.text_edit.error = Some(format!(
                        "无法打开 {} 的第 {line_no} 行：{error}",
                        path.display()
                    ));
                }
            },
            Err(error) => {
                self.text_edit.error = Some(format!("无法打开 {}：{error}", path.display()));
            }
        }
    }

    /// Build a unified diff from the two current text inputs and ask the user
    /// where to save it. The patch is written by `handle_file_dialogs` only
    /// after the native Save dialog returns a path.
    pub fn open_patch_export(&mut self, ui: &mut Ui<'_>) {
        self.text_edit.error = None;
        let left_label = self.left_path.trim();
        let right_label = self.right_path.trim();
        let left = fcompare_core::read_text(Path::new(left_label));
        let right = fcompare_core::read_text(Path::new(right_label));
        match (left, right) {
            (Ok(left), Ok(right)) => {
                self.pending_patch = Some(fcompare_core::unified_diff(
                    &left,
                    &right,
                    left_label,
                    right_label,
                    3,
                ));
                let dialog = FileDialog::save_file()
                    .title("保存统一补丁")
                    .file_name("fcompare.patch")
                    .filter("统一补丁", &["patch", "diff"]);
                ui.show_file_dialog("patch-save", dialog);
            }
            (Err(error), _) | (_, Err(error)) => {
                self.text_edit.error = Some(format!("无法生成统一补丁：{error}"));
            }
        }
    }

    fn write_pending_patch(&mut self, path: &Path) {
        let Some(patch) = self.pending_patch.take() else {
            return;
        };
        match std::fs::write(path, patch) {
            Ok(()) => {
                self.text_edit.error = None;
                self.text_edit.message = Some(format!("统一补丁已保存到 {}", path.display()));
            }
            Err(error) => {
                self.text_edit.error = Some(format!("无法写入 {}：{error}", path.display()));
            }
        }
    }

    /// Ask the user for a unified diff to apply to the current text pair.
    pub fn open_patch_import(&mut self, ui: &mut Ui<'_>) {
        self.text_edit.error = None;
        self.text_edit.patch_error = None;
        let dialog = FileDialog::open_file()
            .title("打开统一补丁")
            .filter("统一补丁", &["patch", "diff"]);
        ui.show_file_dialog("patch-open", dialog);
    }

    /// Read a patch from disk, try it against both sides, and show a preview
    /// of the first file it applies to. Nothing is written until confirmation.
    fn prepare_patch_apply(&mut self, ui: &mut Ui<'_>, patch_path: &Path) {
        self.text_edit.error = None;
        self.text_edit.patch_error = None;
        self.text_edit.pending_patch_apply = None;
        let patch = match std::fs::read_to_string(patch_path) {
            Ok(patch) => patch,
            Err(error) => {
                self.text_edit.error =
                    Some(format!("无法读取补丁 {}：{error}", patch_path.display()));
                return;
            }
        };
        let left_path = PathBuf::from(self.left_path.trim());
        let right_path = PathBuf::from(self.right_path.trim());
        let mut matches = Vec::new();
        let mut problems = Vec::new();
        for (side, path) in [
            (TextEditSide::Left, &left_path),
            (TextEditSide::Right, &right_path),
        ] {
            match fcompare_core::read_text(path).and_then(|text| apply_unified_patch(&text, &patch))
            {
                Ok(outcome) => matches.push((side, path.clone(), outcome)),
                Err(error) => problems.push(format!("{}: {error}", side.label())),
            }
        }
        let both_sides_match = matches.len() > 1;
        let Some((side, target_path, outcome)) = matches.into_iter().next() else {
            self.text_edit.error = Some(format!(
                "Could not apply {} to either text file — {}",
                patch_path.display(),
                problems.join(" · ")
            ));
            return;
        };
        self.text_edit.pending_patch_apply = Some(PendingPatchApply {
            side,
            target_path,
            preview: outcome.text,
            stats: outcome.stats,
            both_sides_match,
        });
        ui.open_dialog("patch-apply");
    }

    fn text_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-edit") {
            return;
        }
        let Some(mut draft) = self.text_edit.draft.take() else {
            ui.close_dialog("text-edit");
            return;
        };
        let error = self.text_edit.error.clone();
        let original = draft.original.clone();
        let title = format!("编辑{}文本", draft.side.label());
        let path_label = draft.path.display().to_string();
        let encoding = draft.encoding.clone();
        let mut save = false;
        let mut cancel = false;

        ui.dialog("text-edit").title(title).children(|ui| {
            ui.text("编辑完整文件文本。按下“保存文本”前不会写入磁盘。")
                .muted();
            ui.text(format!("文件 · {path_label}"))
                .mono()
                .text_sm()
                .selectable();
            ui.text_input(&mut draft.buffer)
                .multiline(16)
                .mono()
                .w_fill();
            let changed = draft.buffer != original;
            ui.text(format!(
                "{} · {} 行 · {} 个字符{}",
                encoding,
                draft.buffer.lines().count(),
                draft.buffer.chars().count(),
                if changed {
                    " · 已修改"
                } else {
                    " · 未修改"
                }
            ))
            .muted()
            .text_sm();
            if let Some(error) = &error {
                ui.text(error).text_color(pal.rose).text_sm();
            }
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text("保存时会按原始编码写入整个文件，并先保存一份安全副本。")
                        .muted()
                        .text_sm();
                    ui.row().gap(8.0).children(|ui| {
                        if ui
                            .button("保存文本")
                            .icon(IconName::Save)
                            .primary()
                            .disabled(!changed)
                            .clicked()
                        {
                            save = true;
                        }
                        if ui.button("取消").ghost().clicked() {
                            cancel = true;
                        }
                    });
                });
        });

        if save {
            let backup_parent = config::config_dir().join("backups");
            match write_text_preserving_encoding_with_backup(
                &draft.path,
                &draft.buffer,
                &backup_parent,
            ) {
                Ok(backup) => {
                    ui.close_dialog("text-edit");
                    self.text_edit.error = None;
                    let side_label = draft.side.label();
                    self.run_compare();
                    self.record_text_write(backup);
                    self.text_edit.message = Some(format!(
                        "已保存编辑后的{side_label}文本，并重新比较了文本文件。"
                    ));
                }
                Err(error) => {
                    self.text_edit.error =
                        Some(format!("无法保存 {}：{error}", draft.path.display()));
                    self.text_edit.draft = Some(draft);
                }
            }
        } else if cancel {
            self.text_edit.error = None;
            self.text_edit.draft = None;
            ui.close_dialog("text-edit");
        } else {
            self.text_edit.draft = Some(draft);
        }
    }

    fn line_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("line-edit") {
            return;
        }
        let Some(mut draft) = self.text_edit.line_draft.take() else {
            ui.close_dialog("line-edit");
            return;
        };
        let error = self.text_edit.error.clone();
        let line_no = draft.line_no;
        let original_line = draft.original_line.clone();
        let original_text = draft.original.clone();
        let path_label = draft.path.display().to_string();
        let encoding = draft.encoding.clone();
        let side_label = draft.side.label();
        let mut save = false;
        let mut cancel = false;
        ui.dialog("line-edit")
            .title(format!("编辑{side_label}第 {line_no} 行"))
            .children(|ui| {
                ui.text(format!(
                    "只编辑{side_label}第 {line_no} 行；其他行、换行符和文件编码均保持不变。"
                ))
                .muted();
                ui.text(format!("文件 · {path_label} · {encoding}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text_input(&mut draft.buffer).w_fill().mono();
                let changed = draft.buffer != original_line;
                ui.text(format!(
                    "第 {line_no} 行 · {} 个字符{}",
                    draft.buffer.chars().count(),
                    if changed {
                        " · 已修改"
                    } else {
                        " · 未修改"
                    }
                ))
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("会先保存安全副本；替换该行后会重新比较两个文件。")
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("保存行")
                                .icon(IconName::Save)
                                .primary()
                                .disabled(!changed)
                                .clicked()
                            {
                                save = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if save {
            match fcompare_core::replace_text_line(&original_text, line_no, &draft.buffer) {
                Ok(new_text) => {
                    let backup_parent = config::config_dir().join("backups");
                    match write_text_preserving_encoding_with_backup(
                        &draft.path,
                        &new_text,
                        &backup_parent,
                    ) {
                        Ok(backup) => {
                            ui.close_dialog("line-edit");
                            self.text_edit.error = None;
                            self.text_edit.line_draft = None;
                            self.run_compare();
                            self.record_text_write(backup);
                            self.text_edit.message = Some(format!(
                                "已保存编辑后的{side_label}第 {line_no} 行，并重新比较了文本文件。"
                            ));
                        }
                        Err(error) => {
                            self.text_edit.error = Some(format!(
                                "无法保存 {} 的第 {line_no} 行：{error}",
                                draft.path.display()
                            ));
                            self.text_edit.line_draft = Some(draft);
                        }
                    }
                }
                Err(error) => {
                    self.text_edit.error =
                        Some(format!("无法编辑{side_label}第 {line_no} 行：{error}"));
                    self.text_edit.line_draft = Some(draft);
                }
            }
        } else if cancel {
            self.text_edit.error = None;
            self.text_edit.line_draft = None;
            ui.close_dialog("line-edit");
        } else {
            self.text_edit.line_draft = Some(draft);
        }
    }

    fn patch_apply_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("patch-apply") {
            return;
        }
        let Some(pending) = self.text_edit.pending_patch_apply.take() else {
            ui.close_dialog("patch-apply");
            return;
        };
        let error = self.text_edit.patch_error.clone();
        let mut confirm = false;
        let mut cancel = false;
        let side_label = pending.side.label();
        let target_path = pending.target_path.display().to_string();
        let stats = pending.stats;
        let mut preview_lines: Vec<String> = pending
            .preview
            .split('\n')
            .enumerate()
            .map(|(index, line)| {
                let line = line.trim_end_matches('\r').replace('\t', "    ");
                format!("{:>4}  {}", index + 1, line)
            })
            .collect();
        if pending.preview.ends_with('\n') {
            preview_lines.pop();
        }
        let preview_bytes = pending.preview.len();
        let both_sides_match = pending.both_sides_match;

        ui.dialog("patch-apply")
            .title("应用统一补丁")
            .children(|ui| {
                ui.text(
                    "请查看下方完整的结果文件。确认前不会写入磁盘。",
                )
                .muted();
                ui.text(format!("目标文件 · {target_path}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!(
                    "{} hunk{} · +{} added · -{} removed · {} context line{} · {} text",
                    stats.hunks,
                    if stats.hunks == 1 { "" } else { "s" },
                    stats.added_lines,
                    stats.removed_lines,
                    stats.context_lines,
                    if stats.context_lines == 1 { "" } else { "s" },
                    side_label
                ))
                .muted()
                .text_sm();
                if both_sides_match {
                    ui.text(
                        "此补丁也匹配另一个文件。当前选中左侧文件；可交换左右后重新打开补丁以应用到另一侧。",
                    )
                    .text_sm()
                    .text_color(pal.amber);
                }
                ui.column()
                    .w_fill()
                    .h(300.0)
                    .p(8.0)
                    .gap(0.0)
                    .bg(pal.surface_alt)
                    .border(1.0, pal.border)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.scroll().w_fill().h_fill().children(|ui| {
                            if preview_lines.is_empty() {
                                ui.text("（空文件）")
                                    .mono()
                                    .text_sm()
                                    .muted();
                            }
                            for line in &preview_lines {
                                ui.text(line).mono().text_sm().selectable();
                            }
                        });
                    });
                ui.text(
                    "仅当上下文和行数完全匹配时才应用补丁。会先保存用于撤销的安全副本，再按原始编码写入整个文件。",
                )
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(format!("{side_label}文本 · {preview_bytes} 字节"))
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("写入补丁结果")
                                .icon(IconName::Save)
                                .primary()
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if confirm {
            let backup_parent = config::config_dir().join("backups");
            match write_text_preserving_encoding_with_backup(
                &pending.target_path,
                &pending.preview,
                &backup_parent,
            ) {
                Ok(backup) => {
                    ui.close_dialog("patch-apply");
                    self.text_edit.patch_error = None;
                    self.text_edit.error = None;
                    let side = pending.side;
                    self.run_compare();
                    self.record_text_write(backup);
                    self.text_edit.message = Some(format!(
                        "已对{}文本应用统一补丁，并重新比较了文本文件。",
                        side.label()
                    ));
                }
                Err(error) => {
                    self.text_edit.patch_error = Some(format!(
                        "无法写入 {}：{error}",
                        pending.target_path.display()
                    ));
                    self.text_edit.pending_patch_apply = Some(pending);
                }
            }
        } else if cancel {
            self.text_edit.pending_patch_apply = None;
            self.text_edit.patch_error = None;
            ui.close_dialog("patch-apply");
        } else {
            self.text_edit.pending_patch_apply = Some(pending);
        }
    }

    fn apply_pending_hunk(&mut self, ui: &mut Ui<'_>) {
        let Some(pending) = self.text_edit.pending.take() else {
            return;
        };
        let backup_parent = config::config_dir().join("backups");
        match write_text_preserving_encoding_with_backup(
            &pending.target_path,
            &pending.preview,
            &backup_parent,
        ) {
            Ok(backup) => {
                ui.close_dialog("text-transfer");
                self.text_edit.error = None;
                self.run_compare();
                self.record_text_write(backup);
                self.text_edit.message = Some(format!(
                    "已将差异块 {} 应用到{}。已重新比较文本文件。",
                    pending.hunk_index + 1,
                    pending.direction.label()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法写入 {}：{error}",
                    pending.target_path.display()
                ));
                self.text_edit.pending = Some(pending);
            }
        }
    }

    /// Restore the exact bytes saved before the most recent text write and
    /// compare again. Earlier writes remain on the stack for repeated Undo.
    /// The backup directories themselves are kept for manual recovery.
    fn record_text_write(&mut self, backup: TextWriteBackup) {
        self.text_edit.undo.push(backup);
        self.text_edit.redo.clear();
    }

    pub fn undo_last_text_write(&mut self) {
        let Some(backup) = self.text_edit.undo.pop() else {
            return;
        };
        let redo_bytes = match std::fs::read(&backup.target_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "Could not read {} before undoing: {error}",
                    backup.target_path.display()
                ));
                self.text_edit.undo.push(backup);
                return;
            }
        };
        match restore_text_backup(&backup) {
            Ok(()) => {
                self.text_edit.redo.push(TextRedoRecord {
                    target_path: backup.target_path.clone(),
                    bytes: redo_bytes,
                    undo: backup.clone(),
                });
                let remaining = self.text_edit.undo.len();
                self.run_compare();
                self.text_edit.error = None;
                let remaining_note = if remaining == 0 {
                    String::new()
                } else if remaining == 1 {
                    " 还有 1 次更早的写入可撤销。".to_owned()
                } else {
                    format!(" 还有 {remaining} 次更早的写入可撤销。")
                };
                self.text_edit.message = Some(format!(
                    "已撤销上次文本写入，恢复了 {}。{remaining_note}",
                    backup.target_path.display()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法恢复 {}：{error}",
                    backup.target_path.display()
                ));
                self.text_edit.undo.push(backup);
            }
        }
    }

    /// Reapply the most recently undone text write. Its exact pre-undo bytes
    /// (the state after that write) are written back, and the matching safety
    /// backup returns to the Undo stack so the action can be undone again.
    pub fn redo_last_text_write(&mut self) {
        let Some(record) = self.text_edit.redo.pop() else {
            return;
        };
        match std::fs::write(&record.target_path, &record.bytes) {
            Ok(()) => {
                self.text_edit.undo.push(record.undo);
                self.run_compare();
                self.text_edit.error = None;
                self.text_edit.message = Some(format!(
                    "已重做上次文本写入，重新应用了 {}。",
                    record.target_path.display()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法重做对 {} 的文本写入：{error}",
                    record.target_path.display()
                ));
                self.text_edit.redo.push(record);
            }
        }
    }

    fn text_transfer_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-transfer") {
            return;
        }
        let Some(pending) = self.text_edit.pending.clone() else {
            ui.close_dialog("text-transfer");
            return;
        };
        let error = self.text_edit.error.clone();
        let mut confirm = false;
        let mut cancel = false;

        let mut preview_lines: Vec<String> = pending
            .preview
            .split('\n')
            .enumerate()
            .map(|(index, line)| {
                let line = line.trim_end_matches('\r').replace('\t', "    ");
                format!("{:>4}  {}", index + 1, line)
            })
            .collect();
        if pending.preview.ends_with('\n') {
            preview_lines.pop();
        }
        let result_lines = pending.preview.lines().count();
        let direction = pending.direction;
        let target_path = pending.target_path.display().to_string();
        let preview_bytes = pending.preview.len();

        ui.dialog("text-transfer")
            .title("应用差异块")
            .children(|ui| {
                ui.text(
                    "请查看下方完整的结果文件。此时还没有写入磁盘。",
                )
                .muted();
                ui.text(format!("目标文件 · {target_path}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!(
                    "差异块 {} · {} · 结果共 {} 行",
                    pending.hunk_index + 1,
                    direction.label(),
                    result_lines
                ))
                .text_sm()
                .muted();
                ui.column()
                    .w_fill()
                    .h(300.0)
                    .p(8.0)
                    .gap(0.0)
                    .bg(pal.surface_alt)
                    .border(1.0, pal.border)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.scroll().w_fill().h_fill().children(|ui| {
                            if preview_lines.is_empty() {
                                ui.text("（空文件）")
                                    .mono()
                                    .text_sm()
                                    .muted();
                            }
                            for line in &preview_lines {
                                ui.text(line).mono().text_sm().selectable();
                            }
                        });
                    });
                ui.text(
                    "只修改此差异块；其他行保留原有文本与换行符。文件按原始编码写入；无效或有损解码的文件会被拒绝。",
                )
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(format!("{} · {preview_bytes} 字节", direction.label()))
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("写入差异块")
                                .icon(IconName::Save)
                                .primary()
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if confirm {
            self.apply_pending_hunk(ui);
        }
        if cancel {
            self.text_edit.pending = None;
            self.text_edit.error = None;
            ui.close_dialog("text-transfer");
        }
    }

    // ------------------------------------------------------------------ layout

    fn sidebar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let mut chosen_mode = None;
        let mut chosen_merge = false;
        ui.scroll()
            .w_fill()
            .h_fill()
            .p(14.0)
            .gap(8.0)
            .scrollbar(Scrollbar::Auto)
            .children(|ui| {
                ui.row().gap(10.0).items_center().children(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.image(logo).size(36.0, 36.0).alt("fcompare app icon");
                    }
                    ui.column().gap(0.0).children(|ui| {
                        ui.text("fcompare").font_bold().text_size(18.0);
                        ui.text("featherweight compare").muted().text_sm();
                    });
                });

                ui.column().w_fill().h(6.0).children(|_| {});

                ui.text("比较模式").muted().text_sm().font_semibold();

                for mode in CompareMode::ALL {
                    let active = self.tool == Tool::Compare && self.session.mode == mode;
                    let element = ui
                        .button(views::mode_label_zh(mode))
                        .icon(mode_icon(mode))
                        .w_fill();
                    let clicked = if active {
                        element.primary().clicked()
                    } else {
                        element.ghost().clicked()
                    };
                    if clicked {
                        chosen_mode = Some(mode);
                    }
                }

                ui.column().w_fill().h(4.0).children(|_| {});
                ui.text("工具").muted().text_sm().font_semibold();

                let active = self.tool == Tool::Merge;
                let element = ui.button("三方合并").icon(IconName::GitMerge).w_fill();
                let clicked = if active {
                    element.primary().clicked()
                } else {
                    element.ghost().clicked()
                };
                if clicked {
                    chosen_merge = true;
                }

                ui.separator();

                ui.column()
                    .w_fill()
                    .p(10.0)
                    .gap(4.0)
                    .bg(pal.accent_soft)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.text("轻量级比较工作台")
                            .text_sm()
                            .font_semibold()
                            .text_color(pal.accent);
                        ui.text("八种比较引擎、三方合并，本地原生运行，快速可靠。")
                            .text_sm()
                            .muted();
                    });
            });

        if let Some(mode) = chosen_mode {
            self.switch_mode(mode);
        }
        if chosen_merge {
            self.activate_merge();
        }
    }

    fn topbar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let title = if self.tool == Tool::Merge {
            "三方合并"
        } else {
            views::mode_label_zh(self.session.mode)
        };
        let description = if self.tool == Tool::Merge {
            "以共同祖先为基准合并左右两方；冲突会明确标记，等待处理。"
        } else {
            views::mode_description_zh(self.session.mode)
        };
        let compact = !self.nav_open;
        let mut toggle_nav = false;
        ui.row()
            .w_fill()
            .px(if compact { 14.0 } else { 22.0 })
            .py(if compact { 7.0 } else { 12.0 })
            .gap(10.0)
            .items_center()
            .justify_between()
            .bg(pal.surface)
            .children(|ui| {
                ui.row().gap(10.0).items_center().children(|ui| {
                    if ui
                        .button("菜单")
                        .icon(IconName::Menu)
                        .outline()
                        .small()
                        .clicked()
                    {
                        toggle_nav = true;
                    }
                    if compact && let Some(logo) = &self.logo {
                        ui.image(logo).size(26.0, 26.0).alt("fcompare app icon");
                    }
                    ui.column()
                        .gap(if compact { 0.0 } else { 2.0 })
                        .children(|ui| {
                            ui.text(title)
                                .font_bold()
                                .text_size(if compact { 17.0 } else { 20.0 });
                            if !compact {
                                ui.text(description).muted().text_sm();
                            }
                        });
                });
                ui.row().gap(6.0).items_center().children(|ui| {
                    if self.tool == Tool::Compare
                        && ui
                            .button("会话…")
                            .icon(IconName::Clock)
                            .ghost()
                            .small()
                            .clicked()
                    {
                        self.saved_sessions.confirm_delete = None;
                        self.saved_sessions.message = None;
                        self.saved_sessions.error = None;
                        ui.open_dialog("saved-sessions");
                    }
                    if self.tool == Tool::Compare && self.results.is_some() {
                        if ui
                            .button(if self.show_input {
                                "隐藏输入"
                            } else {
                                "编辑输入"
                            })
                            .icon(IconName::Edit)
                            .ghost()
                            .small()
                            .clicked()
                        {
                            self.show_input = !self.show_input;
                        }
                        if ui
                            .button("报告")
                            .icon(IconName::FileText)
                            .outline()
                            .small()
                            .clicked()
                        {
                            self.open_report(ui);
                        }
                    }
                    let icon = match self.theme {
                        ThemeChoice::System => IconName::Settings,
                        ThemeChoice::Light => IconName::Sun,
                        ThemeChoice::Dark => IconName::Moon,
                    };
                    if ui
                        .button(self.theme.label_zh())
                        .icon(icon)
                        .ghost()
                        .small()
                        .clicked()
                    {
                        self.theme = self.theme.next();
                        self.applied_theme = None;
                        config::save_theme(self.theme);
                    }
                    if ui
                        .button("关于")
                        .icon(IconName::Info)
                        .ghost()
                        .small()
                        .clicked()
                    {
                        ui.open_dialog("about");
                    }
                });
            });
        ui.column().w_fill().h(1.0).bg(pal.border).children(|_| {});
        if toggle_nav {
            self.nav_open = !self.nav_open;
        }
    }

    fn workspace(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if self.tool == Tool::Compare {
            self.comparison_tab_bar(ui, pal);
        }
        self.workspace_body(ui, pal);
    }

    fn comparison_tab_bar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let mut switch_to: Option<usize> = None;
        let mut close_idx: Option<usize> = None;
        let mut want_new = false;
        let active = self
            .tab_list
            .active
            .min(self.tab_list.len().saturating_sub(1));
        let tab_count = self.tab_list.len();
        ui.row()
            .w_fill()
            .gap(6.0)
            .p(6.0)
            .items_center()
            .bg(pal.surface_alt)
            .children(|ui| {
                ui.text("会话标签").muted().text_sm();
                for (i, tab) in self.tab_list.tabs.iter().enumerate() {
                    let title = tab.title(i);
                    let label = if i == active {
                        format!("● {title}")
                    } else {
                        title
                    };
                    let button = ui
                        .button(label)
                        .small()
                        .tooltip("切换到该比较标签；每个标签独立保存输入、选项、结果和筛选");
                    let clicked = if i == active {
                        button.primary().clicked()
                    } else {
                        button.outline().clicked()
                    };
                    if clicked {
                        switch_to = Some(i);
                    }
                    if ui
                        .button("×")
                        .small()
                        .ghost()
                        .tooltip("关闭此比较标签（Ctrl+W）")
                        .clicked()
                    {
                        close_idx = Some(i);
                    }
                }
                if tab_count < crate::tabs::MAX_COMPARISON_TABS
                    && ui
                        .button("＋ 新标签")
                        .small()
                        .outline()
                        .tooltip("新建一个比较标签（Ctrl+T），快捷键同浏览器/编辑器习惯")
                        .clicked()
                {
                    want_new = true;
                }
                ui.text(format!("{tab_count}/{}", crate::tabs::MAX_COMPARISON_TABS))
                    .muted()
                    .text_sm();
            });
        if let Some(idx) = switch_to {
            self.switch_comparison_tab(idx);
        } else if let Some(idx) = close_idx {
            self.close_comparison_tab(idx);
        } else if want_new {
            self.add_comparison_tab();
        }
    }

    fn workspace_body(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if self.tool == Tool::Merge {
            detail_views::merge_view(ui, self, pal);
            return;
        }
        if self.results.is_none() {
            ui.scroll()
                .w_fill()
                .h_fill()
                .p(22.0)
                .gap(16.0)
                .scrollbar(Scrollbar::Auto)
                .children(|ui| {
                    views::welcome(ui, self, pal);
                    views::input_card(ui, self, pal);
                    if let Some(error) = self.error.clone() {
                        ui.column()
                            .w_fill()
                            .p(12.0)
                            .rounded(12.0)
                            .bg(pal.rose_soft)
                            .children(|ui| {
                                ui.text(error).text_color(pal.rose).text_sm();
                            });
                    }
                });
            return;
        }

        if self.show_input {
            ui.column()
                .w_fill()
                .children(|ui| views::input_card(ui, self, pal));
        }

        let old = self.results.take();
        if let Some(results) = old.as_ref() {
            ui.column()
                .w_fill()
                .h_fill()
                .children(|ui| views::results_view(ui, self, results, pal));
        }
        // A button inside the results may have run a new comparison (swap,
        // re-compare, retry). Keep that fresh result; otherwise put the old
        // comparison back so the next frame can keep showing it.
        if self.results.is_none() {
            self.results = old;
        }
    }

    // ------------------------------------------------------------------ dialogs

    fn report_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("report") {
            return;
        }
        let rows = self
            .report
            .report
            .as_ref()
            .map(|r| r.rows.len())
            .unwrap_or(0);
        ui.dialog("report").title("导出比较报告").children(|ui| {
            ui.text("选择格式，查看预览，然后导出一份可分享的报告。")
                .muted();
            let mut changed = false;
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text("格式").font_semibold();
                changed |= ui
                    .select(&mut self.report.format, &REPORT_FORMATS)
                    .changed();
            });
            if changed {
                self.refresh_report_preview();
            }
            if let Some(error) = &self.report.error {
                ui.text(error).text_color(pal.rose).text_sm();
            }
            if let Some(message) = &self.report.message {
                ui.text(message).text_color(pal.green).text_sm();
            }
            ui.column()
                .w_fill()
                .h(280.0)
                .p(8.0)
                .gap(0.0)
                .bg(pal.surface_alt)
                .border(1.0, pal.border)
                .rounded(8.0)
                .children(|ui| {
                    ui.scroll().w_fill().h_fill().children(|ui| {
                        ui.text(&self.report.preview).mono().text_sm().selectable();
                    });
                });
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(format!("{rows} 行报告 · {}", self.report.format.label()))
                        .muted()
                        .text_sm();
                    ui.row().gap(8.0).children(|ui| {
                        if ui
                            .button("复制报告")
                            .icon(IconName::Copy)
                            .outline()
                            .clicked()
                        {
                            let preview = self.report.preview.clone();
                            ui.copy_text(preview);
                            self.report.message = Some("报告已复制到剪贴板。".to_owned());
                            ui.toast("报告已复制到剪贴板").success();
                        }
                        if ui.button("导出…").icon(IconName::Save).primary().clicked() {
                            let extension = self.report.format.extension();
                            let dialog = FileDialog::save_file()
                                .title("导出比较报告")
                                .file_name(format!("fcompare-report.{extension}"))
                                .filter(self.report.format.label(), &[extension]);
                            ui.show_file_dialog("report-save", dialog);
                        }
                        if ui.button("关闭").ghost().clicked() {
                            ui.close_dialog("report");
                        }
                    });
                });
        });
    }

    fn sync_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("sync") {
            return;
        }
        let mut refresh_after = false;
        let mut undo_requested = false;
        {
            let Some(Results::Folder(comp)) = self.results.as_ref() else {
                ui.close_dialog("sync");
                return;
            };
            let sync = &mut self.sync;
            ui.dialog("sync")
                .title("同步预览")
                .children(|ui| {
                    let two_way = sync.direction == SyncDirection::BothWays;
                    ui.text(if two_way {
                        "根据当前比较生成双向更新：较新的文件覆盖较旧副本，两侧缺失的条目互相补齐。不会删除任何内容，确认前不会写入。"
                    } else {
                        "根据当前比较生成单向镜像。确认前不会写入任何内容。"
                    })
                    .muted();
                    let mut direction_changed = false;
                    let direction_locked = sync.outcome.is_some();
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text("方向").font_semibold();
                        direction_changed = ui
                            .select(&mut sync.direction, &SYNC_DIRECTIONS)
                            .disabled(direction_locked)
                            .changed();
                    });
                    if direction_changed {
                        sync.plan = Some(SyncPlan::from_comparison(comp, sync.direction));
                        sync.acknowledged = false;
                        sync.outcome = None;
                        sync.backups.clear();
                        sync.undo_message = None;
                        sync.undo_failed = false;
                    }
                    let plan = sync
                        .plan
                        .clone()
                        .unwrap_or_else(|| SyncPlan::from_comparison(comp, sync.direction));
                    ui.text(sync.direction.explanation()).text_sm();
                    let summary = format!(
                        "{} 个复制 · {} 个新建文件夹 · {} 个覆盖 · {} 个重命名 · {} 个删除 · 待写入 {}",
                        plan.count(SyncActionKind::Copy),
                        plan.count(SyncActionKind::CreateDirectory),
                        plan.count(SyncActionKind::Overwrite),
                        plan.count(SyncActionKind::Rename),
                        plan.count(SyncActionKind::Delete),
                        theme::human_bytes(plan.bytes_to_write())
                    );
                    ui.text(summary).font_semibold();
                    if sync.outcome.is_none() && plan.has_destructive_actions() {
                        let warning = if sync.backup_enabled {
                            "重命名、覆盖和删除会立即修改文件。安全快照可在离开此文件夹视图或关闭 fcompare 前撤销整个同步。"
                        } else {
                            "当前同步未启用安全快照：此处的重命名、覆盖和删除无法恢复。"
                        };
                        ui.text(warning).text_color(pal.rose).text_sm();
                    }
                    if sync.outcome.is_none() && !plan.untouched_type_mismatches.is_empty() {
                        let examples = plan
                            .untouched_type_mismatches
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} type mismatch(es) will be left untouched for manual review: {}",
                            plan.untouched_type_mismatches.len(),
                            examples
                        ))
                        .text_color(pal.amber)
                        .text_sm();
                    }
                    if sync.outcome.is_none() && !plan.unresolved_differences.is_empty() {
                        let examples = plan
                            .unresolved_differences
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} 处差异的修改时间相同或未知，将保留供人工检查：{}",
                            plan.unresolved_differences.len(),
                            examples
                        ))
                        .text_color(pal.amber)
                        .text_sm();
                    }
                    if sync.outcome.is_none() && !plan.renamed_differences.is_empty() {
                        let examples = plan
                            .renamed_differences
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} renamed file pair(s) are left untouched for manual review: {}",
                            plan.renamed_differences.len(),
                            examples
                        ))
                        .text_color(pal.blue)
                        .text_sm();
                    }
                    ui.column()
                        .w_fill()
                        .h(218.0)
                        .p(8.0)
                        .gap(2.0)
                        .bg(pal.surface_alt)
                        .border(1.0, pal.border)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.scroll().w_fill().h_fill().children(|ui| {
                                if plan.actions.is_empty() {
                                    ui.text("此方向没有计划中的自动文件操作。")
                                        .muted()
                                        .text_sm();
                                    return;
                                }
                                let preview_count = plan.actions.len().min(80);
                                for action in plan.actions.iter().take(preview_count) {
                                    let color = match action.kind {
                                        SyncActionKind::Delete => pal.rose,
                                        SyncActionKind::Overwrite => pal.amber,
                                        SyncActionKind::Rename => pal.blue,
                                        SyncActionKind::Copy => pal.accent,
                                        SyncActionKind::CreateDirectory => pal.text,
                                    };
                                    ui.text(action.display_line())
                                        .mono()
                                        .text_sm()
                                        .text_color(color);
                                }
                                if plan.actions.len() > preview_count {
                                    ui.text(format!(
                                        "… 以及另外 {} 个计划操作（都会执行）",
                                        plan.actions.len() - preview_count
                                    ))
                                    .muted()
                                    .text_sm();
                                }
                            });
                        });
                    ui.text(
                        "此计划依据当前文件夹比较，包括递归范围、筛选和大小写选项。",
                    )
                    .muted()
                    .text_sm();
                    ui.checkbox(
                        &mut sync.backup_enabled,
                        "应用前创建安全快照（启用撤销）",
                    )
                    .disabled(sync.outcome.is_some());
                    ui.checkbox(
                        &mut sync.acknowledged,
                        if two_way {
                            "我了解这些操作可能覆盖两个文件夹中的旧文件。"
                        } else {
                            "我了解这些操作会修改或删除目标文件夹中的文件。"
                        },
                    );
                    if let Some(outcome) = &sync.outcome {
                        if outcome.is_ok() {
                            ui.text(format!(
                                "同步完成：复制 {} 个，覆盖 {} 个，重命名 {} 个，新建文件夹 {} 个，删除文件 {} 个、文件夹 {} 个，写入 {}。",
                                outcome.copied_files,
                                outcome.overwritten_files,
                                outcome.renamed_files,
                                outcome.created_directories,
                                outcome.deleted_files,
                                outcome.deleted_directories,
                                theme::human_bytes(outcome.bytes_written)
                            ))
                            .text_color(pal.green)
                            .text_sm();
                        } else {
                            ui.text(format!(
                                "同步结束，出现 {} 个错误{}",
                                outcome.errors.len(),
                                if outcome.deletions_skipped {
                                    "；已跳过删除阶段"
                                } else {
                                    ""
                                }
                            ))
                            .text_color(pal.rose)
                            .text_sm();
                            for error in outcome.errors.iter().take(5) {
                                ui.text(error)
                                    .text_color(pal.rose)
                                    .text_sm()
                                    .selectable();
                            }
                            if outcome.errors.len() > 5 {
                                ui.text(format!(
                                    "… 以及另外 {} 个已报告错误",
                                    outcome.errors.len() - 5
                                ))
                                .text_color(pal.rose)
                                .text_sm();
                            }
                        }
                    }
                    if !sync.backups.is_empty() {
                        let entries: usize =
                            sync.backups.iter().map(|backup| backup.entry_count).sum();
                        if sync.backups.len() == 1 {
                            let backup = &sync.backups[0];
                            ui.text(format!(
                                "安全快照：保留 {} 个条目，位于 {}",
                                backup.entry_count,
                                backup.snapshot_dir.display()
                            ))
                            .muted()
                            .text_sm()
                            .selectable();
                        } else {
                            ui.text(format!(
                                "安全快照：两个文件夹共保留 {} 个条目",
                                entries
                            ))
                            .muted()
                            .text_sm()
                            .selectable();
                            if let Some(parent) =
                                sync.backups.first().and_then(|backup| backup.snapshot_dir.parent())
                            {
                                ui.text(format!("快照保存在 {} 下", parent.display()))
                                    .muted()
                                    .text_sm()
                                    .selectable();
                            }
                        }
                    }
                    if let Some(message) = &sync.undo_message {
                        ui.text(message)
                            .text_color(if sync.undo_failed {
                                pal.rose
                            } else {
                                pal.green
                            })
                            .text_sm()
                            .selectable();
                    }
                    let can_apply =
                        sync.acknowledged && !plan.is_empty() && sync.outcome.is_none();
                    let undo_ready = sync.outcome.is_some() && !sync.backups.is_empty();
                    let undo_ok = sync.undo_message.is_some() && !sync.undo_failed;
                    let show_refresh = sync.outcome.is_some() || undo_ok;
                    let status = if sync
                        .outcome
                        .as_ref()
                        .is_some_and(|outcome| outcome.is_ok())
                    {
                        "同步已应用。"
                    } else if sync.outcome.is_some() {
                        "同步完成，但有错误。"
                    } else if undo_ok {
                        "已撤销同步。"
                    } else {
                        "在按下“应用同步”前仅为预览。"
                    };
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text(status).muted().text_sm();
                            ui.row().gap(8.0).children(|ui| {
                                if undo_ready
                                    && ui.button("撤销上次同步").outline().clicked()
                                {
                                    undo_requested = true;
                                }
                                if sync.outcome.is_none()
                                    && ui
                                        .button("应用同步")
                                        .danger()
                                        .disabled(!can_apply)
                                        .clicked()
                                {
                                    let (outcome, backups) = apply_folder_sync(
                                        &plan,
                                        comp,
                                        sync.direction,
                                        sync.backup_enabled,
                                    );
                                    sync.outcome = Some(outcome);
                                    sync.backups = backups;
                                    sync.acknowledged = false;
                                    sync.undo_message = None;
                                    sync.undo_failed = false;
                                }
                                if show_refresh
                                    && ui.button("刷新比较").primary().clicked()
                                {
                                    ui.close_dialog("sync");
                                    refresh_after = true;
                                }
                                if ui.button("关闭").ghost().clicked() {
                                    let changed = sync.outcome.as_ref().is_some_and(|outcome| {
                                        outcome.changed_entries() > 0
                                    });
                                    if changed || undo_ok {
                                        refresh_after = true;
                                    }
                                    ui.close_dialog("sync");
                                }
                            });
                        });
                });
        }
        if undo_requested {
            self.undo_last_sync();
        }
        if refresh_after {
            self.sync.acknowledged = false;
            self.run_compare();
        }
    }

    fn sync_history_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("sync-history") {
            return;
        }
        let mut restore_requested = false;
        let mut prune_requested = false;
        let mut close_requested = false;
        {
            if self.tool != Tool::Compare
                || self.session.mode != CompareMode::Folder
                || !matches!(self.results.as_ref(), Some(Results::Folder(_)))
            {
                ui.close_dialog("sync-history");
                return;
            }
            let history = &mut self.sync_history;
            ui.dialog("sync-history")
                .title("恢复点")
                .children(|ui| {
                    ui.text("此处列出文件夹同步保存的安全快照，最新在前。恢复会把所选目标文件夹替换为快照内容；其他文件夹和恢复点不会改变。")
                        .muted();
                    if history.records.is_empty() {
                        ui.text("没有找到已保存的同步恢复点。")
                            .muted()
                            .text_sm();
                    } else {
                        ui.text(format!(
                            "{} 个已保存的恢复点。",
                            history.records.len()
                        ))
                        .muted()
                        .text_sm();
                        ui.column()
                            .w_fill()
                            .h(180.0)
                            .p(8.0)
                            .gap(4.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.scroll().w_fill().h_fill().children(|ui| {
                                    let records = history.records.clone();
                                    for (index, record) in records.iter().enumerate() {
                                        let selected = history.selected == Some(index);
                                        let label = format!(
                                            "{} 恢复点 {:02}  ·  {}  ·  {} 个条目",
                                            if selected { "✓" } else { "○" },
                                            index + 1,
                                            theme::format_modified(Some(record.created_at_ms)),
                                            record.backup.entry_count
                                        );
                                        if ui.button(label).w_fill().outline().clicked() {
                                            history.selected = Some(index);
                                            history.restore_group = false;
                                            history.acknowledged = false;
                                            history.message = None;
                                            history.error = None;
                                        }
                                    }
                                });
                            });
                    }
            if let Some(record) =
                history.selected.and_then(|index| history.records.get(index))
            {
                let group_count = history
                    .records
                    .iter()
                    .filter(|other| other.group == record.group)
                    .count();
                ui.text("已选恢复点")
                            .font_semibold()
                            .text_sm();
                        ui.text(format!(
                            "目标文件夹 · {}",
                            record.backup.target_root.display()
                        ))
                        .mono()
                        .text_sm()
                        .selectable();
                        ui.text(format!(
                            "快照 · {}",
                            record.backup.snapshot_dir.display()
                        ))
                        .muted()
                        .text_sm()
                        .selectable();
                        ui.text(if history.restore_group && group_count > 1 {
                            "恢复此同步会用快照替换两个目标文件夹，其他恢复点仍会保留。"
                        } else {
                            "恢复会用此快照替换目标文件夹的当前内容，恢复点之后仍会保留。"
                        })
                            .text_color(pal.amber)
                            .text_sm();
                        if group_count > 1 {
                            let label = if group_count == 2 {
                                "同时恢复本次同步中的另一个文件夹（配对快照）。"
                            } else {
                                "同时恢复本次同步中的其他快照。"
                            };
                            if ui.checkbox(&mut history.restore_group, label).changed() {
                                history.acknowledged = false;
                                history.message = None;
                                history.error = None;
                            }
                        }
                    } else {
                        ui.text("选择恢复点以查看它将恢复的文件夹。")
                            .muted()
                            .text_sm();
                    }
                    ui.checkbox(
                        &mut history.acknowledged,
                        if history.restore_group {
                            "我了解这会替换两个目标文件夹的当前内容。"
                        } else {
                            "我了解这会替换所选目标文件夹的当前内容。"
                        },
                    )
                    .disabled(history.selected.is_none());
                    if let Some(message) = &history.message {
                        ui.text(message)
                            .text_color(pal.green)
                            .text_sm()
                            .selectable();
                    }
                    if let Some(error) = &history.error {
                        ui.text(error)
                            .text_color(pal.rose)
                            .text_sm()
                            .selectable();
                    }
                    let prune_candidates = sync_backup_prune_candidates(
                        &history.records,
                        history.keep_groups,
                    );
                    let prune_groups = prune_candidates
                        .iter()
                        .map(|record| record.group.as_str())
                        .collect::<std::collections::BTreeSet<_>>()
                        .len();
                    if !history.records.is_empty() {
                        ui.text("保留数量").font_semibold().text_sm();
                        ui.row()
                            .w_fill()
                            .gap(8.0)
                            .children(|ui| {
                                if ui
                                    .select(&mut history.keep_groups, &SYNC_RETENTION_OPTIONS)
                                    .changed()
                                {
                                    history.confirm_prune = false;
                                    history.prune_acknowledged = false;
                                    history.message = None;
                                    history.error = None;
                                }
                                if prune_candidates.is_empty() {
                                    ui.text("没有早于此保留数量的快照。")
                                        .muted()
                                        .text_sm();
                                }
                            });
                        if !prune_candidates.is_empty() {
                            if history.confirm_prune {
                                ui.text(format!(
                                    "清理 {} 个快照（来自 {} 个较旧的同步组）吗？其文件夹和元数据将被永久删除，较新的恢复点会保留。",
                                    prune_candidates.len(),
                                    prune_groups
                                ))
                                .text_color(pal.amber)
                                .text_sm();
                                ui.checkbox(
                                    &mut history.prune_acknowledged,
                                    "我了解被清理的快照会被永久删除。",
                                );
                                ui.row().gap(8.0).children(|ui| {
                                    if ui
                                        .button("删除旧快照")
                                        .danger()
                                        .disabled(!history.prune_acknowledged)
                                        .clicked()
                                    {
                                        prune_requested = true;
                                    }
                                    if ui.button("取消清理").ghost().clicked() {
                                        history.confirm_prune = false;
                                        history.prune_acknowledged = false;
                                    }
                                });
                            } else if ui
                                .button(format!(
                                    "清理 {} 个旧快照…",
                                    prune_candidates.len()
                                ))
                                .outline()
                                .clicked()
                            {
                                history.confirm_prune = true;
                                history.prune_acknowledged = false;
                                history.message = None;
                                history.error = None;
                            }
                        }
                    }
                    let can_restore = history.selected.is_some() && history.acknowledged;
                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8.0)
                        .children(|ui| {
                            if ui
                                .button("恢复快照")
                                .danger()
                                .disabled(!can_restore)
                                .clicked()
                            {
                                restore_requested = true;
                            }
                            if ui.button("关闭").ghost().clicked() {
                                close_requested = true;
                            }
                        });
                });
        }
        if restore_requested {
            self.restore_selected_sync_history();
        }
        if prune_requested {
            self.prune_old_sync_history();
        }
        if close_requested {
            ui.close_dialog("sync-history");
        }
    }

    fn text_history_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-history") {
            return;
        }
        let mut restore_requested = false;
        let mut prune_requested = false;
        let mut close_requested = false;
        {
            if self.tool != Tool::Compare
                || self.session.mode != CompareMode::Text
                || !matches!(self.results.as_ref(), Some(Results::Text(_)))
            {
                ui.close_dialog("text-history");
                return;
            }
            let history = &mut self.text_history;
            ui.dialog("text-history").title("文本恢复点").children(|ui| {
                ui.text(
                    "此处列出文本编辑和写入前保存的安全副本，最新在前。恢复会用该安全副本的精确字节替换所选文件，即使重启 fcompare 后也可恢复。其他文件和恢复点不会改变。",
                )
                .muted();
                if history.records.is_empty() {
                    ui.text("没有找到已保存的文本恢复点。")
                        .muted()
                        .text_sm();
                } else {
                    ui.text(format!("{} 个已保存的恢复点。", history.records.len()))
                        .muted()
                        .text_sm();
                    ui.column()
                        .w_fill()
                        .h(180.0)
                        .p(8.0)
                        .gap(4.0)
                        .bg(pal.surface_alt)
                        .border(1.0, pal.border)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.scroll().w_fill().h_fill().children(|ui| {
                                let records = history.records.clone();
                                for (index, record) in records.iter().enumerate() {
                                    let selected = history.selected == Some(index);
                                    let name = record
                                        .backup
                                        .target_path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| {
                                            record.backup.target_path.display().to_string()
                                        });
                                    let label = format!(
                                        "{} 文本恢复点 {:02}  ·  {}  ·  {} 字节  ·  {}",
                                        if selected { "✓" } else { "○" },
                                        index + 1,
                                        theme::format_modified(Some(record.created_at_ms)),
                                        record.backup.original_bytes,
                                        name
                                    );
                                    if ui.button(label).w_fill().outline().clicked() {
                                        history.selected = Some(index);
                                        history.acknowledged = false;
                                        history.message = None;
                                        history.error = None;
                                    }
                                }
                            });
                        });
                }
                if let Some(record) =
                    history.selected.and_then(|index| history.records.get(index))
                {
                    ui.text("已选恢复点")
                        .font_semibold()
                        .text_sm();
                    ui.text(format!(
                        "原始文件 · {}",
                        record.backup.target_path.display()
                    ))
                    .mono()
                    .text_sm()
                    .selectable();
                    ui.text(format!(
                        "安全副本 · {}",
                        record.backup.backup_path.display()
                    ))
                    .muted()
                    .text_sm()
                    .selectable();
                    ui.text(format!(
                        "恢复会写回 {} 个原始字节。恢复点之后仍会保留；本会话内文本写入的撤销/重做历史会被清除。",
                        record.backup.original_bytes
                    ))
                    .text_color(pal.amber)
                    .text_sm();
                } else {
                    ui.text(
                        "选择恢复点以查看其对应的文件和目标副本。",
                    )
                    .muted()
                    .text_sm();
                }
                ui.checkbox(
                    &mut history.acknowledged,
                    "我了解这会替换所选文件的当前内容。",
                )
                .disabled(history.selected.is_none());
                if let Some(message) = &history.message {
                    ui.text(message)
                        .text_color(pal.green)
                        .text_sm()
                        .selectable();
                }
                if let Some(error) = &history.error {
                    ui.text(error)
                        .text_color(pal.rose)
                        .text_sm()
                        .selectable();
                }
                if !history.records.is_empty() {
                    let prune_candidates = text_backup_prune_candidates(
                        &history.records,
                        history.keep_restore_points,
                    );
                    ui.text("保留数量").font_semibold().text_sm();
                    ui.row().w_fill().gap(8.0).children(|ui| {
                        if ui
                            .select(&mut history.keep_restore_points, &TEXT_RETENTION_OPTIONS)
                            .changed()
                        {
                            history.confirm_prune = false;
                            history.prune_acknowledged = false;
                            history.message = None;
                            history.error = None;
                        }
                        if prune_candidates.is_empty() {
                            ui.text("没有早于此保留数量的文本恢复点。")
                                .muted()
                                .text_sm();
                        }
                    });
                    if !prune_candidates.is_empty() {
                        if history.confirm_prune {
                            ui.text(format!(
                                "清理 {} 个旧文本恢复点吗？其安全副本文件夹和元数据将被永久删除，较新的恢复点会保留。",
                                prune_candidates.len()
                            ))
                            .text_color(pal.amber)
                            .text_sm();
                            ui.checkbox(
                                &mut history.prune_acknowledged,
                                "我了解被清理的文本恢复点会被永久删除。",
                            );
                            ui.row().gap(8.0).children(|ui| {
                                if ui
                                    .button("删除旧恢复点")
                                    .danger()
                                    .disabled(!history.prune_acknowledged)
                                    .clicked()
                                {
                                    prune_requested = true;
                                }
                                if ui.button("取消清理").ghost().clicked() {
                                    history.confirm_prune = false;
                                    history.prune_acknowledged = false;
                                }
                            });
                        } else if ui
                            .button(format!(
                                "清理 {} 个旧文本恢复点…",
                                prune_candidates.len()
                            ))
                            .outline()
                            .clicked()
                        {
                            history.confirm_prune = true;
                            history.prune_acknowledged = false;
                            history.message = None;
                            history.error = None;
                        }
                    }
                }
                let can_restore = history.selected.is_some() && history.acknowledged;
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui
                        .button("恢复文本文件")
                        .danger()
                        .disabled(!can_restore)
                        .clicked()
                    {
                        restore_requested = true;
                    }
                    if ui.button("关闭").ghost().clicked() {
                        close_requested = true;
                    }
                });
            });
        }
        if restore_requested {
            self.restore_selected_text_history();
        }
        if prune_requested {
            self.prune_old_text_history();
        }
        if close_requested {
            ui.close_dialog("text-history");
        }
    }

    pub fn open_archive_preview(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
        entry: &ArchiveEntry,
    ) {
        let preview = if entry.is_dir {
            Err("这是目录条目，没有可预览的文件内容。".into())
        } else {
            preview_archive_entry(archive_path, entry, ARCHIVE_PREVIEW_LIMIT)
                .map_err(|error| error.to_string())
        };
        self.archive_preview = Some(ArchivePreviewState {
            side,
            archive_path: archive_path.to_path_buf(),
            entry_path: entry.path.clone(),
            method: entry.method,
            preview,
        });
        ui.open_dialog("archive-preview");
    }

    fn archive_preview_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("archive-preview") {
            self.archive_preview = None;
            return;
        }
        let Some(state) = self.archive_preview.take() else {
            ui.close_dialog("archive-preview");
            return;
        };
        let archive_display = state.archive_path.display().to_string();
        let method_label = match state.method {
            0 => "Stored".to_owned(),
            8 => "Deflated".to_owned(),
            other => format!("method {other}"),
        };
        let side_label = state.side.label();
        let entry_path = state.entry_path.clone();
        let mut close = false;

        ui.dialog("archive-preview")
            .title("压缩包条目预览")
            .children(|ui| {
                ui.text(
                    "只读内容预览。完整条目在显示前会被解压并校验 CRC32；只有预览部分会被截断。",
                )
                .muted();
                ui.text(format!("{side_label}压缩包 · {archive_display}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!("条目 · {entry_path} · {method_label}"))
                    .mono()
                    .text_sm()
                    .selectable();
                match &state.preview {
                    Ok(preview) => {
                        ui.text(if preview.truncated {
                            format!(
                                "{}预览 · 前 {} 字节（共 {} 字节）",
                                preview.kind.label(),
                                preview.shown_bytes,
                                preview.total_bytes
                            )
                        } else {
                            format!(
                                "{}预览 · {} 字节",
                                preview.kind.label(),
                                preview.total_bytes
                            )
                        })
                        .muted()
                        .text_sm();
                        ui.column()
                            .w_fill()
                            .h(360.0)
                            .p(8.0)
                            .gap(0.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.scroll()
                                    .w_fill()
                                    .h_fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .children(|ui| {
                                        if preview.body.is_empty() {
                                            ui.text("(empty entry)").mono().text_sm().muted();
                                        } else {
                                            ui.text(&preview.body).mono().text_sm().selectable();
                                        }
                                    });
                            });
                    }
                    Err(error) => {
                        ui.text("预览不可用").font_semibold().text_color(pal.rose);
                        ui.text(error).selectable().text_sm().text_color(pal.rose);
                        ui.text("不会解压加密条目或不支持的压缩方式。")
                            .muted()
                            .text_sm();
                    }
                }
                ui.row().w_fill().justify_end().children(|ui| {
                    if ui.button("关闭").primary().clicked() {
                        close = true;
                    }
                });
            });

        if close {
            ui.close_dialog("archive-preview");
            self.archive_preview = None;
        } else {
            self.archive_preview = Some(state);
        }
    }

    /// Ask the native Save dialog where to write the original bytes of the
    /// first embedded MP3 cover. Nothing is written until the user chooses.
    pub fn open_mp3_cover_export(&mut self, ui: &mut Ui<'_>, side: TextEditSide, bytes: &[u8]) {
        self.mp3_export_message = None;
        self.mp3_export_error = None;
        if bytes.is_empty() {
            self.mp3_export_error = Some("内嵌封面没有可导出的图像字节。".into());
            return;
        }
        let source_mp3 = if side == TextEditSide::Left {
            PathBuf::from(self.left_path.trim())
        } else {
            PathBuf::from(self.right_path.trim())
        };
        let extension = image::guess_format(bytes)
            .ok()
            .and_then(|format| format.extensions_str().first().copied())
            .unwrap_or("bin");
        let side_key = if side == TextEditSide::Left {
            "left"
        } else {
            "right"
        };
        let default_name = format!("fcompare-{side_key}-cover.{extension}");
        self.pending_mp3_cover = Some(PendingMp3CoverExport {
            side,
            source_mp3,
            bytes: bytes.to_vec(),
        });
        let dialog = FileDialog::save_file()
            .title(format!("导出{}封面", side.label()))
            .file_name(default_name)
            .filter("内嵌封面图像", &[extension]);
        ui.show_file_dialog("mp3-cover-save", dialog);
    }

    fn finish_mp3_cover_export(&mut self, destination: &Path) {
        let Some(pending) = self.pending_mp3_cover.take() else {
            return;
        };
        let overwrites_source = destination == pending.source_mp3
            || match (
                std::fs::canonicalize(destination),
                std::fs::canonicalize(&pending.source_mp3),
            ) {
                (Ok(destination), Ok(source)) => destination == source,
                _ => false,
            };
        if overwrites_source {
            self.mp3_export_message = None;
            self.mp3_export_error = Some("拒绝覆盖源 MP3；请选择其他目标位置。".into());
            return;
        }
        match std::fs::write(destination, &pending.bytes) {
            Ok(()) => {
                self.mp3_export_error = None;
                self.mp3_export_message = Some(format!(
                    "已导出{}内嵌封面 · {} → {}",
                    pending.side.label(),
                    theme::human_bytes(pending.bytes.len() as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.mp3_export_message = None;
                self.mp3_export_error = Some(format!(
                    "无法导出{}内嵌封面到 {}：{error}",
                    pending.side.label(),
                    destination.display()
                ));
            }
        }
    }

    pub fn sync_image_offset_drafts(&mut self) {
        self.image.offset_x_text = self.session.image.offset_x.to_string();
        self.image.offset_y_text = self.session.image.offset_y.to_string();
        self.image.search_radius_text = self.session.image.offset_search_radius.to_string();
    }

    pub fn start_image_export(
        &mut self,
        ui: &mut Ui<'_>,
        side: ImageExportSide,
        comparison: &fcompare_core::ImageComparison,
    ) {
        self.image.diff_export_message = None;
        self.image.diff_export_error = None;
        let format = self.image.export_format;
        match encode_image_export(comparison, side, &self.image.crop_text, format) {
            Ok((bytes, label)) => {
                self.image.pending_diff_png = Some(bytes);
                self.image.pending_export_label = label.clone();
                let dialog = FileDialog::save_file()
                    .title(format!("导出{label}"))
                    .file_name(default_image_export_filename(side, format))
                    .filter(format!("{} 图像", format.label()), &[format.extension()]);
                ui.show_file_dialog("image-diff-save", dialog);
            }
            Err(error) => {
                self.image.diff_export_error = Some(format!("无法导出图像：{error}"));
            }
        }
    }

    fn finish_diff_map_export(&mut self, destination: &Path) {
        let Some(bytes) = self.image.pending_diff_png.take() else {
            return;
        };
        for source in [&self.left_path, &self.right_path] {
            if source.trim().is_empty() {
                continue;
            }
            let source_path = Path::new(source);
            let same = destination == source_path
                || match (
                    std::fs::canonicalize(destination),
                    std::fs::canonicalize(source_path),
                ) {
                    (Ok(dest), Ok(src)) => dest == src,
                    _ => false,
                };
            if same {
                self.image.diff_export_error =
                    Some("拒绝覆盖源图像；请选择其他目标位置。".to_owned());
                return;
            }
        }
        match std::fs::write(destination, &bytes) {
            Ok(()) => {
                self.image.diff_export_error = None;
                self.image.diff_export_message = Some(format!(
                    "已导出{} · {} → {}",
                    self.image.pending_export_label,
                    theme::human_bytes(bytes.len() as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.image.diff_export_message = None;
                self.image.diff_export_error = Some(format!(
                    "无法导出{}到 {}：{error}",
                    self.image.pending_export_label,
                    destination.display()
                ));
            }
        }
    }

    /// Ask the native Save dialog where to extract one verified archive entry.
    /// Nothing is written until the dialog returns a user-chosen path.
    pub fn open_archive_export(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
        entry: &ArchiveEntry,
    ) {
        self.archive_error = None;
        self.archive_message = None;
        if entry.is_dir {
            self.archive_error = Some("目录条目不能作为文件解压。".into());
            return;
        }
        let default_name = entry
            .path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("archive-entry.bin");
        self.archive_export = Some(PendingArchiveExport {
            side,
            archive_path: archive_path.to_path_buf(),
            entry: entry.clone(),
        });
        let dialog = FileDialog::save_file()
            .title(format!("解压{}压缩包条目", side.label()))
            .file_name(default_name);
        ui.show_file_dialog("archive-extract", dialog);
    }

    fn finish_archive_export(&mut self, destination: &Path) {
        let Some(pending) = self.archive_export.take() else {
            return;
        };
        let overwrites_source = destination == pending.archive_path
            || match (
                std::fs::canonicalize(destination),
                std::fs::canonicalize(&pending.archive_path),
            ) {
                (Ok(destination), Ok(source)) => destination == source,
                _ => false,
            };
        if overwrites_source {
            self.archive_message = None;
            self.archive_error = Some("拒绝覆盖源压缩包；请选择其他目标位置。".into());
            return;
        }
        match extract_archive_entry(&pending.archive_path, &pending.entry, destination) {
            Ok(bytes) => {
                self.archive_error = None;
                self.archive_message = Some(format!(
                    "已解压{}压缩包条目 · {} · {} → {}",
                    pending.side.label(),
                    pending.entry.path,
                    theme::human_bytes(bytes as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.archive_message = None;
                self.archive_error = Some(format!("无法解压 {}：{error}", pending.entry.path));
            }
        }
    }

    /// Ask the native folder picker for an empty destination and then extract
    /// every verified file entry of one archive into it.
    pub fn open_archive_extract_all(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
    ) {
        self.archive_message = None;
        self.archive_error = None;
        self.archive_extract_all = Some(PendingArchiveExtractAll {
            side,
            archive_path: archive_path.to_path_buf(),
        });
        let dialog =
            FileDialog::open_folder().title(format!("解压{}的全部压缩包条目", side.label()));
        ui.show_file_dialog("archive-extract-all", dialog);
    }

    fn finish_archive_extract_all(&mut self, destination: &Path) {
        let Some(pending) = self.archive_extract_all.take() else {
            return;
        };
        match extract_archive_all(&pending.archive_path, destination) {
            Ok(outcome) => {
                self.archive_error = None;
                self.archive_message = Some(format!(
                    "已解压{}的全部 {} 个压缩包条目 · {} → {}",
                    pending.side.label(),
                    outcome.files,
                    theme::human_bytes(outcome.bytes),
                    destination.display()
                ));
            }
            Err(error) => {
                self.archive_message = None;
                self.archive_error = Some(format!("无法解压全部条目：{error}"));
            }
        }
    }

    /// A detached snapshot of the current inputs and compare options, ready to
    /// be written into the local saved-session library.
    fn saved_session_snapshot(&self) -> SavedSession {
        let mut session = self.session.clone();
        let left = self.left_path.trim();
        let right = self.right_path.trim();
        session.left = (!left.is_empty()).then(|| PathBuf::from(left));
        session.right = (!right.is_empty()).then(|| PathBuf::from(right));
        SavedSession {
            name: String::new(),
            session,
            version_left: self.version_left.trim().to_owned(),
            version_right: self.version_right.trim().to_owned(),
        }
    }

    fn save_current_saved_session(&mut self) {
        let mut snapshot = self.saved_session_snapshot();
        snapshot.name = self.saved_sessions.name.clone();
        let mut next = self.saved_library.clone();
        match next.upsert_entry(snapshot) {
            Ok(replaced) => match next.save(&config::saved_sessions_path()) {
                Ok(()) => {
                    let name = next.entries[0].name.clone();
                    self.saved_library = next;
                    self.saved_sessions.name = name.clone();
                    self.saved_sessions.selected = Some(0);
                    self.saved_sessions.confirm_delete = None;
                    self.saved_sessions.error = None;
                    self.saved_sessions.message = Some(if replaced {
                        format!("已更新已保存的会话“{name}”。")
                    } else {
                        format!("已保存会话“{name}”。")
                    });
                }
                Err(error) => {
                    self.saved_sessions.message = None;
                    self.saved_sessions.error = Some(format!("无法保存会话库：{error}"));
                }
            },
            Err(error) => {
                self.saved_sessions.message = None;
                self.saved_sessions.error = Some(format!("无法保存会话：{error}"));
            }
        }
    }

    fn delete_selected_saved_session(&mut self) {
        let Some(index) = self.saved_sessions.selected else {
            return;
        };
        if self.saved_sessions.confirm_delete != Some(index) {
            return;
        }
        let mut next = self.saved_library.clone();
        let Some(removed) = next.remove(index) else {
            self.saved_sessions.selected = None;
            self.saved_sessions.confirm_delete = None;
            return;
        };
        match next.save(&config::saved_sessions_path()) {
            Ok(()) => {
                self.saved_library = next;
                self.saved_sessions.selected = None;
                self.saved_sessions.confirm_delete = None;
                self.saved_sessions.error = None;
                self.saved_sessions.message =
                    Some(format!("已删除已保存的会话“{}”。", removed.name));
            }
            Err(error) => {
                self.saved_sessions.message = None;
                self.saved_sessions.error =
                    Some(format!("Could not update the session library: {error}"));
            }
        }
    }

    fn load_saved_session(&mut self, index: usize) {
        let Some(saved) = self.saved_library.entries.get(index).cloned() else {
            self.saved_sessions.error = Some("该已保存的会话已不存在。".to_owned());
            return;
        };
        self.tool = Tool::Compare;
        self.session = saved.session;
        self.sync_image_offset_drafts();
        self.text_anchor_input =
            format_alignment_anchors_input(&self.session.text.alignment_anchors);
        self.left_path = self
            .session
            .left
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.right_path = self
            .session
            .right
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.version_left = saved.version_left;
        self.version_right = saved.version_right;
        self.results = None;
        self.error = None;
        self.filter.clear();
        self.selected = None;
        self.scroll_request = None;
        self.show_input = true;
        self.sync = SyncState::default();
        self.sync_history = SyncHistoryState::default();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_extract_all = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_patch = None;
        self.saved_sessions.selected = Some(index);
        self.saved_sessions.confirm_delete = None;
        self.saved_sessions.message = None;
        self.saved_sessions.error = None;
        self.persist_session();
        self.run_compare();
    }

    fn saved_sessions_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("saved-sessions") {
            return;
        }
        if self.tool != Tool::Compare {
            ui.close_dialog("saved-sessions");
            return;
        }
        let mut save_requested = false;
        let mut load_requested = false;
        let mut delete_requested = false;
        let mut close_requested = false;
        let entries = self.saved_library.entries.clone();
        let name_key = self.saved_sessions.name.trim().to_lowercase();
        let replacing = !name_key.is_empty()
            && entries
                .iter()
                .any(|entry| entry.name.to_lowercase() == name_key);
        {
            let state = &mut self.saved_sessions;
            ui.dialog("saved-sessions")
                .title("已保存的会话")
                .children(|ui| {
                    ui.text("将当前比较设置按名称保存，或加载已保存的设置。会话仅保存在本机，只记录输入和选项，不保存文件内容或结果。")
                        .muted();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .items_center()
                        .children(|ui| {
                            ui.text_input(&mut state.name)
                                .placeholder("为此设置命名（例如：发布检查）")
                                .w_fill();
                            if ui
                                .button(if replacing {
                                    "更新已保存"
                                } else {
                                    "保存当前"
                                })
                                .primary()
                                .disabled(state.name.trim().is_empty())
                                .clicked()
                            {
                                save_requested = true;
                            }
                        });
                    if let Some(message) = &state.message {
                        ui.text(message)
                            .text_color(pal.green)
                            .text_sm()
                            .selectable();
                    }
                    if let Some(error) = &state.error {
                        ui.text(error)
                            .text_color(pal.rose)
                            .text_sm()
                            .selectable();
                    }
                    if entries.is_empty() {
                        ui.text("还没有已保存的会话。请在上方命名并选择“保存当前”。")
                            .muted()
                            .text_sm();
                    } else {
                        ui.text(format!("{} 个已保存的会话。", entries.len()))
                            .muted()
                            .text_sm();
                        ui.column()
                            .w_fill()
                            .h(150.0)
                            .p(8.0)
                            .gap(4.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.scroll().w_fill().h_fill().children(|ui| {
                                    for (index, entry) in entries.iter().enumerate() {
                                        let selected = state.selected == Some(index);
                                        let label = format!(
                                            "{} {}  ·  {}",
                                            if selected { "✓" } else { "○" },
                                            entry.name,
                                            entry.session.mode.label()
                                        );
                                        if ui.button(label).w_fill().outline().clicked() {
                                            state.selected = Some(index);
                                            state.confirm_delete = None;
                                            state.message = None;
                                            state.error = None;
                                        }
                                    }
                                });
                            });
                    }
                    if let Some(index) = state.selected
                        && let Some(entry) = entries.get(index)
                    {
                        ui.column()
                            .w_fill()
                            .p(10.0)
                            .gap(3.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.text(format!(
                                    "已保存的会话 · {} · {}",
                                    entry.name,
                                    entry.session.mode.label()
                                ))
                                .font_semibold()
                                .text_sm();
                                if entry.session.mode == CompareMode::Version {
                                    ui.text(format!(
                                        "版本值 · {} ↔ {}  ·  {}",
                                        if entry.version_left.is_empty() {
                                            "—"
                                        } else {
                                            &entry.version_left
                                        },
                                        if entry.version_right.is_empty() {
                                            "—"
                                        } else {
                                            &entry.version_right
                                        },
                                        entry.session.version_scheme.label()
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                } else {
                                    ui.text(format!(
                                        "Left · {}",
                                        entry
                                            .session
                                            .left
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "—".to_owned())
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                    ui.text(format!(
                                        "Right · {}",
                                        entry
                                            .session
                                            .right
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "—".to_owned())
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                }
                                ui.text("加载时会恢复该方案保存的全部比较选项。")
                                    .muted()
                                    .text_sm();
                            });
                        if state.confirm_delete == Some(index) {
                            ui.text(format!(
                                "删除已保存的会话“{}”吗？只删除保存的设置；被比较的文件永远不会被改动。",
                                entry.name
                            ))
                            .text_color(pal.amber)
                            .text_sm();
                            ui.row().gap(8.0).children(|ui| {
                                if ui.button("删除已保存会话").danger().clicked() {
                                    delete_requested = true;
                                }
                                if ui.button("取消删除").ghost().clicked() {
                                    state.confirm_delete = None;
                                }
                            });
                        } else {
                            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                                if ui.button("加载会话").primary().clicked() {
                                    load_requested = true;
                                }
                                if ui.button("删除已保存会话…").ghost().clicked() {
                                    state.confirm_delete = Some(index);
                                    state.message = None;
                                    state.error = None;
                                }
                            });
                        }
                    } else {
                        state.selected = None;
                        ui.text("选择已保存会话来加载或删除。")
                            .muted()
                            .text_sm();
                    }
                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui.button("关闭").ghost().clicked() {
                            close_requested = true;
                        }
                    });
                });
        }
        if save_requested {
            self.save_current_saved_session();
        }
        if load_requested && let Some(index) = self.saved_sessions.selected {
            self.load_saved_session(index);
            ui.close_dialog("saved-sessions");
        }
        if delete_requested {
            self.delete_selected_saved_session();
        }
        if close_requested {
            ui.close_dialog("saved-sessions");
        }
    }

    fn about_dialog(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open("about") {
            return;
        }
        let explorer_installed = crate::explorer::is_installed();
        let mut explorer_action: Option<bool> = None;
        ui.dialog("about").title("关于 fcompare").children(|ui| {
            ui.row().gap(14.0).items_center().children(|ui| {
                if let Some(logo) = &self.logo {
                    ui.image(logo).size(56.0, 56.0).alt("fcompare app icon");
                }
                ui.column().gap(2.0).children(|ui| {
                    ui.text(format!("fcompare {}", env!("CARGO_PKG_VERSION")))
                        .font_bold()
                        .text_size(20.0);
                    ui.text(fcompare_core::SLOGAN).muted();
                });
            });
            ui.text("使用 Rust 与 CPUI 构建的轻量级原生比较工作台。")
                .selectable();
            ui.text(
                "引擎：文本 · 文件夹 · 压缩包 · 表格 · 图像 · 十六进制 · MP3 · 版本 · 三方合并",
            )
            .muted()
            .text_sm();
            ui.text("桌面端、CLI 和比较核心属于同一个 Cargo 工作区。")
                .muted()
                .text_sm();
            ui.text("键盘：F5 比较 / 重新合并 · Ctrl+R 重新比较 · Ctrl+F 筛选当前结果")
                .muted()
                .text_sm();
            ui.text("结果导航：F8 / Shift+F8 下一处 / 上一处差异 · ↑ / ↓ 上一行 / 下一行")
                .muted()
                .text_sm();
            ui.text(
                "视图筛选：Ctrl+1 全部 · Ctrl+2 差别 · Ctrl+3 相同 · Ctrl+4 上下文 · Ctrl+5 次要",
            )
            .muted()
            .text_sm();
            ui.text("PageUp / PageDown 翻 10 个可见行 · Home / End 跳到首行 / 尾行")
                .muted()
                .text_sm();
            ui.text("文本结果：Esc 清空筛选并离开筛选框；对话框打开时结果快捷键不生效。")
                .muted()
                .text_sm();
            ui.text(if explorer_installed {
                "资源管理器右键整合：已安装（当前用户）。"
            } else {
                "资源管理器右键整合：未安装。"
            })
            .muted()
            .text_sm();
            ui.row().gap(8.0).children(|ui| {
                if ui.button("安装右键菜单").small().outline().clicked() {
                    explorer_action = Some(true);
                }
                if ui.button("移除右键菜单").small().outline().clicked() {
                    explorer_action = Some(false);
                }
            });
            if let Some(message) = &self.explorer_message {
                ui.text(message).muted().text_sm();
            }
            ui.text("License: MIT OR Apache-2.0").muted().text_sm();
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("关闭").primary().clicked() {
                    ui.close_dialog("about");
                }
            });
        });
        if let Some(install) = explorer_action {
            self.explorer_message = Some(if install {
                match crate::explorer::install() {
                    Ok(()) => "已安装当前用户的资源管理器右键菜单。".into(),
                    Err(error) => format!("安装失败：{error}"),
                }
            } else {
                crate::explorer::uninstall();
                "已移除当前用户的资源管理器右键菜单。".into()
            });
        }
    }

    fn merge_result_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("merge-edit") {
            return;
        }
        let Some(mut draft) = self.merge.edit_draft.take() else {
            ui.close_dialog("merge-edit");
            return;
        };
        let original = self.merge.preview_text().to_owned();
        let mut apply = false;
        let mut cancel = false;
        ui.dialog("merge-edit")
            .title("编辑合并结果")
            .children(|ui| {
                ui.text("编辑完整的结果文本。应用更改只会更新预览；要写入文件请使用“保存结果…”。")
                    .muted();
                ui.text_input(&mut draft).multiline(18).mono().w_fill();
                let markers = fcompare_core::merge::count_conflict_markers(&draft);
                let changed = draft != original;
                ui.text(format!(
                    "{} 行 · {} 个字符 · {} · {}",
                    draft.lines().count(),
                    draft.chars().count(),
                    if markers == 0 {
                        "无冲突标记".to_owned()
                    } else if markers == 1 {
                        "剩余 1 个冲突标记".to_owned()
                    } else {
                        format!("剩余 {markers} 个冲突标记")
                    },
                    if changed { "已修改" } else { "未修改" }
                ))
                .muted()
                .text_sm();
                if markers > 0 {
                    ui.text("编辑后的结果仍包含冲突标记；保存时会将其作为普通文本保留。")
                        .text_sm()
                        .text_color(pal.amber);
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("应用后将替换生成的预览。更改冲突选择或重置输入会丢弃手动编辑。")
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("应用编辑")
                                .icon(IconName::Save)
                                .primary()
                                .disabled(!changed)
                                .clicked()
                            {
                                apply = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });
        if apply {
            self.merge.manual_result = Some(draft);
            self.merge.message =
                Some("已将手动编辑应用到合并结果。准备好后请保存或丢弃编辑。".into());
            ui.close_dialog("merge-edit");
        } else if cancel {
            self.merge.edit_draft = None;
            ui.close_dialog("merge-edit");
        } else {
            self.merge.edit_draft = Some(draft);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        self.report_dialog(ui, pal);
        self.sync_dialog(ui, pal);
        self.sync_history_dialog(ui, pal);
        self.text_history_dialog(ui, pal);
        self.text_transfer_dialog(ui, pal);
        self.text_edit_dialog(ui, pal);
        self.line_edit_dialog(ui, pal);
        self.merge_result_edit_dialog(ui, pal);
        self.patch_apply_dialog(ui, pal);
        self.archive_preview_dialog(ui, pal);
        self.saved_sessions_dialog(ui, pal);
        self.about_dialog(ui);
    }

    fn handle_file_dialogs(&mut self, ui: &mut Ui<'_>) {
        // Dropping files on the window is a shortcut to filling both inputs.
        let dropped = ui.dropped_files().to_vec();
        if !dropped.is_empty()
            && self.tool == Tool::Compare
            && self.session.mode != CompareMode::Version
        {
            if dropped.len() >= 2 {
                self.left_path = dropped[0].display().to_string();
                self.right_path = dropped[1].display().to_string();
                self.show_input = false;
                self.run_compare();
            } else {
                self.left_path = dropped[0].display().to_string();
                self.show_input = true;
                self.results = None;
                self.error = None;
            }
        }

        let picked_left = ui
            .file_dialog_result("pick-left")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = picked_left {
            self.left_path = path.display().to_string();
            self.error = None;
            self.results = None;
            self.show_input = true;
            self.selected = None;
            self.filter.clear();
            if !self.right_path.trim().is_empty() && self.session.mode != CompareMode::Version {
                self.run_compare();
            }
        }
        let picked_right = ui
            .file_dialog_result("pick-right")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = picked_right {
            self.right_path = path.display().to_string();
            self.error = None;
            self.results = None;
            self.show_input = true;
            self.selected = None;
            self.filter.clear();
            if !self.left_path.trim().is_empty() && self.session.mode != CompareMode::Version {
                self.run_compare();
            }
        }

        let merge_pick = [
            ("merge-base", MergeText::Base),
            ("merge-left", MergeText::Left),
            ("merge-right", MergeText::Right),
        ];
        for (key, which) in merge_pick {
            let path = ui
                .file_dialog_result(key)
                .and_then(|paths| paths.first().cloned());
            if let Some(path) = path {
                self.load_merge_file(which, &path);
            }
        }

        let report_path = ui
            .file_dialog_result("report-save")
            .and_then(|paths| paths.first().cloned());
        if let (Some(path), Some(report)) = (report_path, self.report.report.as_ref()) {
            match write_report(&path, report, self.report.format) {
                Ok(()) => {
                    self.report.error = None;
                    self.report.message = Some(format!("Report exported to {}", path.display()));
                    ui.close_dialog("report");
                }
                Err(error) => {
                    self.report.error = Some(error.to_string());
                }
            }
        }

        match ui.file_dialog_outcome("patch-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.write_pending_patch(&path);
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.pending_patch = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.pending_patch = None;
                self.text_edit.error =
                    Some("Could not open the system Save dialog for the patch.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("patch-open") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.prepare_patch_apply(ui, &path);
                }
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.text_edit.error =
                    Some("Could not open the system Open dialog for the patch.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("archive-extract") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_archive_export(&path);
                } else {
                    self.archive_export = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.archive_export = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.archive_export = None;
                self.archive_error = Some(
                    "Could not open the system Save dialog to extract the archive entry.".into(),
                );
            }
            _ => {}
        }

        match ui.file_dialog_outcome("archive-extract-all") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_archive_extract_all(&path);
                } else {
                    self.archive_extract_all = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.archive_extract_all = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.archive_extract_all = None;
                self.archive_error =
                    Some("Could not open the system folder picker to extract the archive.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("image-diff-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_diff_map_export(&path);
                } else {
                    self.image.pending_diff_png = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.image.pending_diff_png = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.image.pending_diff_png = None;
                self.image.diff_export_error = Some(format!(
                    "无法打开系统保存对话框来导出{}。",
                    self.image.pending_export_label
                ));
            }
            _ => {}
        }

        match ui.file_dialog_outcome("mp3-cover-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_mp3_cover_export(&path);
                } else {
                    self.pending_mp3_cover = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.pending_mp3_cover = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.pending_mp3_cover = None;
                self.mp3_export_error = Some("无法打开系统保存对话框来导出内嵌封面。".into());
            }
            _ => {}
        }

        let merge_save = ui
            .file_dialog_result("merge-save")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = merge_save {
            let write_result = std::fs::write(&path, self.merge.save_text());
            match write_result {
                Ok(()) => {
                    self.merge.message = Some(if self.merge.manual_result.is_some() {
                        format!("Edited merge result written to {}", path.display())
                    } else if self.merge.resolved.is_some() {
                        format!("Resolved merge written to {}", path.display())
                    } else {
                        format!("Merged output written to {}", path.display())
                    });
                }
                Err(error) => {
                    self.merge.message = Some(format!("无法写入 {}：{error}", path.display()));
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ui: &mut Ui<'_>) {
        self.pending_nav = views::NavAction::None;
        self.focus_filter = false;
        if ui.is_dialog_open("report")
            || ui.is_dialog_open("sync")
            || ui.is_dialog_open("sync-history")
            || ui.is_dialog_open("text-transfer")
            || ui.is_dialog_open("text-edit")
            || ui.is_dialog_open("line-edit")
            || ui.is_dialog_open("text-history")
            || ui.is_dialog_open("merge-edit")
            || ui.is_dialog_open("patch-apply")
            || ui.is_dialog_open("archive-preview")
            || ui.is_dialog_open("saved-sessions")
            || ui.is_dialog_open("about")
        {
            return;
        }
        if ui.shortcut_pressed(Shortcut::new(Key::F5)) {
            if self.tool == Tool::Merge {
                self.run_merge();
            } else {
                self.run_compare();
            }
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('r')) {
            self.run_compare();
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('t')) {
            self.add_comparison_tab();
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('w')) {
            self.close_comparison_tab(self.tab_list.active);
        } else if self.tool == Tool::Compare
            && matches!(
                self.results,
                Some(
                    Results::Text(_)
                        | Results::Folder(_)
                        | Results::Archive(_)
                        | Results::Table(_)
                        | Results::Hex(_)
                )
            )
        {
            let filter_shortcut = if ui.shortcut_pressed(Shortcut::command('1')) {
                Some(ViewFilter::All)
            } else if ui.shortcut_pressed(Shortcut::command('2')) {
                Some(ViewFilter::Differences)
            } else if ui.shortcut_pressed(Shortcut::command('3')) {
                Some(ViewFilter::Same)
            } else if ui.shortcut_pressed(Shortcut::command('4')) {
                Some(ViewFilter::Context)
            } else if ui.shortcut_pressed(Shortcut::command('5')) {
                Some(ViewFilter::Minor)
            } else {
                None
            };
            if let Some(filter) = filter_shortcut
                && self.session.view_filter != filter
            {
                self.session.view_filter = filter;
                self.session.show_only_differences = filter.is_differences_only();
                self.selected = None;
                self.scroll_request = None;
                self.persist_session();
            }
            if ui.shortcut_pressed(Shortcut::command('f')) {
                self.focus_filter = true;
            } else if ui.shortcut_pressed(Shortcut::new(Key::F8)) {
                self.pending_nav = views::NavAction::Next;
            } else if ui.shortcut_pressed(Shortcut::new(Key::F8).shift()) {
                self.pending_nav = views::NavAction::Previous;
            } else if ui.key_pressed(Key::Down) {
                self.pending_nav = views::NavAction::RowNext;
            } else if ui.key_pressed(Key::Up) {
                self.pending_nav = views::NavAction::RowPrevious;
            } else if ui.key_pressed(Key::Home) {
                self.pending_nav = views::NavAction::RowFirst;
            } else if ui.key_pressed(Key::End) {
                self.pending_nav = views::NavAction::RowLast;
            } else if ui.key_pressed(Key::PageDown) {
                self.pending_nav = views::NavAction::RowPageNext;
            } else if ui.key_pressed(Key::PageUp) {
                self.pending_nav = views::NavAction::RowPagePrevious;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum MergeText {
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

fn hex_report(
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

impl Default for FCompareApp {
    fn default() -> Self {
        Self::new()
    }
}

impl App for FCompareApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.sync_theme(ui);
        let pal = theme::palette(ui.theme().is_dark());
        ui.row().w_fill().h_fill().children(|ui| {
            if self.nav_open {
                ui.column()
                    .w(226.0)
                    .h_fill()
                    .bg(pal.surface)
                    .children(|ui| self.sidebar(ui, &pal));
            }
            ui.column()
                .w_fill()
                .h_fill()
                .bg(pal.background)
                .children(|ui| {
                    self.topbar(ui, &pal);
                    self.workspace(ui, &pal);
                });
        });
        self.dialogs(ui, &pal);
        self.handle_file_dialogs(ui);
        self.handle_shortcuts(ui);
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        self.persist_session();
        true
    }
}

/// Parses the desktop batch-version textarea: one version per line (blank lines
/// ignored), or a single comma-separated line when pasted onto one row. Spaces
/// inside a version label are preserved for Natural ordering.
pub(crate) fn parse_version_list_input(input: &str) -> Vec<String> {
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
pub(crate) fn visible_rank_entries(
    ranking: &VersionRanking,
    descending: bool,
) -> Vec<VersionRankEntry> {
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
pub(crate) fn version_ranking_tsv(ranking: &VersionRanking, descending: bool) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alignment_anchor_draft_formats_one_based_and_validates_pairs() {
        let pairs = vec![(0_usize, 4_usize), (11, 13)];
        let formatted = format_alignment_anchors_input(&pairs);
        assert_eq!(formatted, "1:5, 12:14");
        assert_eq!(
            fcompare_core::parse_alignment_anchors(&formatted).unwrap(),
            pairs
        );
        assert!(fcompare_core::parse_alignment_anchors("5:0").is_err());
        assert!(fcompare_core::parse_alignment_anchors("5").is_err());
    }

    #[test]
    fn image_offset_and_radius_inputs_validate_bounds_and_empty_values() {
        assert_eq!(parse_image_offset_input(""), Some(0));
        assert_eq!(parse_image_offset_input(" -12 "), Some(-12));
        assert_eq!(parse_image_offset_input("0"), Some(0));
        assert_eq!(
            parse_image_offset_input("2048"),
            Some(fcompare_core::MAX_IMAGE_OFFSET)
        );
        assert_eq!(parse_image_offset_input("-2049"), None);
        assert_eq!(parse_image_offset_input("abc"), None);
        assert_eq!(parse_image_offset_input("-"), None);

        assert_eq!(parse_image_radius_input("16"), Some(16));
        assert_eq!(parse_image_radius_input("0"), Some(0));
        assert_eq!(
            parse_image_radius_input("128"),
            Some(fcompare_core::MAX_OFFSET_SEARCH_RADIUS)
        );
        assert_eq!(parse_image_radius_input("129"), None);
        assert_eq!(parse_image_radius_input(""), None);

        let cache = ImageCache::default();
        assert_eq!(cache.offset_x_text, "0");
        assert_eq!(cache.search_radius_text, "16");
    }
    #[test]
    fn version_list_input_accepts_lines_and_comma_separated_single_row() {
        assert_eq!(
            parse_version_list_input(" 1.10.0 \r\n\n v1.2.0\napp 2.1 \n"),
            vec!["1.10.0", "v1.2.0", "app 2.1"]
        );
        assert_eq!(
            parse_version_list_input("1.10.0, 1.2.0 ,2.0.0-rc.1,,"),
            vec!["1.10.0", "1.2.0", "2.0.0-rc.1"]
        );
        assert!(parse_version_list_input("\n  \n").is_empty());
    }

    #[test]
    fn image_export_left_right_diff_crop_and_formats_encode_expected_outputs() {
        use fcompare_core::{ImageCompareOptions, ImageExportFormat};
        let left = fcompare_core::RawImage::new(6, 4, vec![255; 6 * 4 * 4]);
        let right = fcompare_core::RawImage::new(6, 4, vec![128; 6 * 4 * 4]);
        let comp = fcompare_core::image_compare::compare_raw_images(
            &left,
            &right,
            &ImageCompareOptions::default().with_offset(2, 0),
        );
        assert_eq!((comp.stats.canvas_width, comp.stats.canvas_height), (8, 4));

        for (side, expected_name_part) in [
            (ImageExportSide::Left, "image-left"),
            (ImageExportSide::Right, "image-right"),
            (ImageExportSide::Diff, "image-diff"),
        ] {
            let (bytes, label) =
                encode_image_export(&comp, side, " 2,1,3,2 ", ImageExportFormat::Png)
                    .expect("cropped PNG export succeeds");
            assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
            assert_eq!(
                u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
                3
            );
            assert_eq!(
                u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
                2
            );
            assert!(!label.is_empty());
            let name = default_image_export_filename(side, ImageExportFormat::Jpeg);
            assert!(name.contains(expected_name_part), "{name}");
            assert!(name.ends_with(".jpg"), "{name}");
        }

        let (webp, _) =
            encode_image_export(&comp, ImageExportSide::Diff, "", ImageExportFormat::WebP).unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        let (jpg, _) =
            encode_image_export(&comp, ImageExportSide::Left, "", ImageExportFormat::Jpeg).unwrap();
        assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF]);

        for bad_crop in ["bad", "0,0,0,2", "6,0,4,2", "0,3,2,2"] {
            assert!(
                encode_image_export(
                    &comp,
                    ImageExportSide::Left,
                    bad_crop,
                    ImageExportFormat::Png
                )
                .is_err(),
                "crop {bad_crop} should fail"
            );
        }
    }

    #[test]
    fn visible_rank_entries_keeps_tie_groups_intact_when_descending() {
        let versions = ["v1.2.0", "1.10.0", "1.2.0", "2.0.0-rc.1", "1.2.0+build"];
        let ranking =
            fcompare_core::rank_versions(&versions, fcompare_core::VersionScheme::SemVer).unwrap();
        let ascending = visible_rank_entries(&ranking, false);
        assert_eq!(ascending[0].input, "v1.2.0");
        assert_eq!(ascending[4].rank, 5);

        let descending = visible_rank_entries(&ranking, true);
        let order: Vec<&str> = descending.iter().map(|e| e.input.as_str()).collect();
        assert_eq!(
            order,
            vec!["2.0.0-rc.1", "1.10.0", "v1.2.0", "1.2.0", "1.2.0+build"]
        );
        let tied: Vec<bool> = descending.iter().map(|e| e.tied_with_previous).collect();
        assert_eq!(tied, vec![false, false, false, true, true]);
        let ranks: Vec<usize> = descending.iter().map(|e| e.rank).collect();
        assert_eq!(ranks, vec![5, 4, 1, 1, 1]);

        let tsv = version_ranking_tsv(&ranking, true);
        let tsv_lines: Vec<&str> = tsv.lines().collect();
        assert_eq!(tsv_lines.len(), 6);
        assert!(tsv_lines[0].starts_with("名次\t原序号\t版本"));
        assert!(tsv_lines[1].starts_with("5\t4\t2.0.0-rc.1\t"));
        assert!(tsv_lines[4].ends_with("\t是"));
    }

    #[test]
    fn merge_state_requires_a_choice_for_every_conflict() {
        let outcome = fcompare_core::merge_three_way(
            "alpha\nbeta\ngamma\n",
            "alpha\nLEFT\ngamma\n",
            "alpha\nRIGHT\ngamma\n",
        );
        let mut state = MergeState {
            output: outcome.text.clone(),
            conflicts: outcome.conflicts,
            ran: true,
            choices: vec![None; outcome.conflicts],
            ..MergeState::default()
        };
        assert_eq!(state.conflicts, 1);
        state.rebuild_resolution();
        assert!(state.resolved.is_none());
        assert_eq!(state.save_text(), outcome.text);

        state.choices[0] = Some(ConflictChoice::Left);
        state.rebuild_resolution();
        assert_eq!(state.resolved.as_deref(), Some("alpha\nLEFT\ngamma\n"));
        assert_eq!(state.save_text(), "alpha\nLEFT\ngamma\n");

        state.choices[0] = Some(ConflictChoice::Both);
        state.rebuild_resolution();
        assert_eq!(state.save_text(), "alpha\nLEFT\nRIGHT\ngamma\n");

        state.choices[0] = None;
        state.rebuild_resolution();
        assert!(state.resolved.is_none());
        assert_eq!(state.save_text(), outcome.text);

        state.clear_result();
        assert!(!state.ran);
        assert!(state.output.is_empty());
        assert!(state.choices.is_empty());
        assert!(state.resolved.is_none());
    }

    #[test]
    fn merge_manual_result_wins_until_choices_or_inputs_change() {
        let outcome = fcompare_core::merge_three_way(
            "alpha\nbeta\ngamma\n",
            "alpha\nLEFT\ngamma\n",
            "alpha\nRIGHT\ngamma\n",
        );
        let mut state = MergeState {
            output: outcome.text.clone(),
            conflicts: outcome.conflicts,
            ran: true,
            choices: vec![None; outcome.conflicts],
            ..MergeState::default()
        };
        // Manual edits also work while conflicts are undecided: this is how a
        // user can hand-write a resolution instead of picking a side.
        state.manual_result = Some("hand-edited\n".into());
        assert_eq!(state.preview_text(), "hand-edited\n");
        assert_eq!(state.save_text(), "hand-edited\n");

        // Choosing a conflict regenerates the result and must drop stale edits.
        state.choices[0] = Some(ConflictChoice::Left);
        state.rebuild_resolution();
        assert!(state.manual_result.is_none());
        assert_eq!(state.preview_text(), "alpha\nLEFT\ngamma\n");

        state.manual_result = Some("revised by hand\n".into());
        state.choices[0] = None;
        state.rebuild_resolution();
        assert!(state.manual_result.is_none());
        assert!(state.resolved.is_none());
        assert_eq!(state.preview_text(), outcome.text);

        state.manual_result = Some("draft\n".into());
        state.clear_result();
        assert!(state.manual_result.is_none());
        assert_eq!(state.preview_text(), "");
    }
}
