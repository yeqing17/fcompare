//! # fcompare-core
//!
//! Pure-Rust comparison engines behind **fcompare**, the featherweight compare toolbox.
//! The crate contains no UI code and can be used from the desktop app, the CLI, or
//! embedded in other tools.
//!
//! | Engine | Entry point |
//! | --- | --- |
//! | Text | [`text::compare_text_with`] |
//! | Folder | [`folder::compare_folders`] |
//! | Hex / binary | [`hex::compare_bytes`] |
//! | Three-way merge | [`merge::merge_three_way`] |
//! | CSV / delimited tables | [`table::compare_tables`] |
//! | JSON / JSON Lines tables | [`json_table::read_json_table`] |
//! | Excel workbooks | [`xlsx::read_xlsx_sheet`] |
//! | Images | [`image_compare::compare_images`] |
//! | MP3 metadata & audio payload | [`mp3::compare_mp3`] |
//! | Versions | [`version::compare_versions`] |
//! | Reports and sessions | [`report`], [`session`] |
//! | Unified patch application | [`patch::apply_unified_patch`] |

pub mod archive;
pub mod error;
pub mod folder;
pub mod hex;
pub mod image_compare;
pub mod json_table;
pub mod merge;
pub mod mp3;
pub mod patch;
pub mod report;
pub mod session;
pub mod sync;
pub mod syntax;
pub mod table;
pub mod text;
pub mod version;
pub mod xlsx;

pub use archive::{
    ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO, ARCHIVE_DEFAULT_MAX_ENTRIES,
    ARCHIVE_DEFAULT_MAX_ENTRY_BYTES, ARCHIVE_DEFAULT_MAX_TOTAL_BYTES, ARCHIVE_PREVIEW_LIMIT,
    ArchiveComparison, ArchiveComparisonEntry, ArchiveEntry, ArchiveEntryKind, ArchiveEntryPreview,
    ArchiveExtractAllOutcome, ArchiveExtractLimits, ArchivePreviewKind, ArchiveStats,
    compare_archives, extract_archive_all, extract_archive_all_with_limits, extract_archive_entry,
    list_archive, parse_zip, preview_archive_bytes, preview_archive_entry, read_archive_entry,
    read_archive_entry_bytes, read_archive_entry_bytes_with_limit,
};
pub use error::{Error, Result};
pub use folder::{
    Direction, EntryKind, FileInfo, FolderComparison, FolderEntry, FolderOptions, FolderStats,
    TextEncodingRule, compare_folders, compare_folders_default, format_text_encoding_rules,
    parse_text_encoding_rules,
};
pub use hex::{HexComparison, compare_bytes, compare_hex_files};
pub use image_compare::{
    DEFAULT_OFFSET_SEARCH_RADIUS, ImageCompareOptions, ImageComparison, ImageCrop, ImageDiffStats,
    ImageExportFormat, ImageFileMetadata, MAX_IMAGE_OFFSET, MAX_OFFSET_SEARCH_RADIUS, RawImage,
    compare_images, find_best_offset, parse_image_crop, render_export_image,
};
pub use json_table::{JsonTable, compare_json_files, is_json_table_path, read_json_table};
pub use merge::{
    ConflictChoice, MergeConflict, MergeResult, merge_three_way, parse_conflicts, resolve_conflicts,
};
pub use mp3::{Id3Tags, Mp3Comparison, compare_mp3};
pub use patch::{PatchOutcome, PatchStats, apply_unified_patch};
pub use report::{
    Report, ReportFormat, ReportRow, ReportStat, report_from_archive, report_from_folder,
    report_from_image, report_from_mp3, report_from_table, report_from_text, report_from_version,
    report_from_version_ranking, write_report,
};
pub use session::{
    CompareMode, RecentEntry, RecentFiles, SAVED_SESSION_NAME_MAX_CHARS, SESSION_LIBRARY_VERSION,
    SavedSession, Session, SessionLibrary, ViewFilter,
};
pub use sync::{
    SYNC_BACKUP_METADATA_SUFFIX, SyncAction, SyncActionKind, SyncBackup, SyncBackupRecord,
    SyncDirection, SyncOutcome, SyncPlan, SyncPruneOutcome, SyncUndoOutcome, apply_sync,
    apply_sync_with_backup, apply_sync_with_backups, list_sync_backup_records, plan_sync,
    prune_sync_backups, restore_sync_backup, restore_sync_backup_group, restore_sync_backups,
    sync_backup_prune_candidates, validate_sync_plan_targets,
};
pub use syntax::{
    SyntaxLanguage, SyntaxToken, TokenKind, highlight_line, token_color_hex, tokens_in_range,
};
pub use table::{
    TableCompareOptions, TableComparison, compare_delimited, compare_table_files, guess_delimiter,
    guess_pair_delimiter, table_row_tsv,
};
pub use text::{
    ChangeHunk, DiffStats, RowKind, Segment, TEXT_BACKUP_METADATA_SUFFIX, TextBackupRecord,
    TextCompareOptions, TextComparison, TextEncoding, TextEncodingChoice, TextPruneOutcome,
    TextRow, TextTransferDirection, TextWriteBackup, compare_text, compare_text_with, decode_text,
    decode_text_with, detect_text_encoding, encode_text, list_text_backup_records,
    parse_alignment_anchors, prune_text_backups, read_text, read_text_with_encoding,
    replace_text_line, restore_text_backup, text_backup_prune_candidates, text_line, transfer_hunk,
    unified_diff, validate_alignment_anchors, validate_ignore_line_regexes,
    write_text_preserving_encoding, write_text_preserving_encoding_with_backup,
};
pub use version::{
    VersionComparison, VersionRankEntry, VersionRanking, VersionScheme, compare_versions,
    rank_versions,
};
pub use xlsx::{
    XlsxSheet, compare_xlsx_files, is_xlsx_path, read_xlsx_first_sheet, read_xlsx_sheet,
};

/// The human name of this project shown in `--version`, reports and About.
pub const DISPLAY_NAME: &str = "Fcompare";
/// Marketing line reused by the GUI, CLI and README.
pub const SLOGAN: &str = "featherweight compare toolbox";
/// Version of the engine API and session format.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
