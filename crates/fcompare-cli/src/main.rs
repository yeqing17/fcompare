use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use fcompare_core::mp3::inspect_mp3_file;
use fcompare_core::{
    ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO, ARCHIVE_DEFAULT_MAX_ENTRIES,
    ARCHIVE_DEFAULT_MAX_ENTRY_BYTES, ARCHIVE_DEFAULT_MAX_TOTAL_BYTES, ArchiveExtractLimits,
    apply_unified_patch, extract_archive_all_with_limits, extract_archive_entry, list_archive,
    write_text_preserving_encoding_with_backup,
};
use fcompare_core::{
    CompareMode, Error, FolderOptions, ImageCompareOptions, Report, ReportFormat, Result,
    TableCompareOptions, TextCompareOptions, TextEncodingChoice, VersionScheme, compare_archives,
    compare_folders, compare_images, compare_mp3, compare_table_files, compare_text_with,
    compare_versions, guess_pair_delimiter, hex, is_json_table_path, is_xlsx_path, merge,
    rank_versions, read_text, read_text_with_encoding, report_from_archive, report_from_folder,
    report_from_image, report_from_mp3, report_from_table, report_from_text, report_from_version,
    report_from_version_ranking, unified_diff, validate_ignore_line_regexes, write_report,
};
use fcompare_core::{
    SyncBackupRecord, SyncDirection, apply_sync_with_backups, list_sync_backup_records, plan_sync,
    restore_sync_backups,
};
use fcompare_core::{
    TextBackupRecord, list_text_backup_records, prune_text_backups, restore_text_backup,
    text_backup_prune_candidates,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ModeArg {
    Auto,
    Text,
    Folder,
    Archive,
    Table,
    Image,
    Hex,
    Mp3,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum SyncDirectionArg {
    #[value(name = "left-to-right")]
    LeftToRight,
    #[value(name = "right-to-left")]
    RightToLeft,
    #[value(name = "both-ways")]
    BothWays,
}

impl From<SyncDirectionArg> for SyncDirection {
    fn from(value: SyncDirectionArg) -> Self {
        match value {
            SyncDirectionArg::LeftToRight => SyncDirection::LeftToRight,
            SyncDirectionArg::RightToLeft => SyncDirection::RightToLeft,
            SyncDirectionArg::BothWays => SyncDirection::BothWays,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Merge three text files against their common ancestor
    #[command(
        long_about = "Perform a three-way text merge of LEFT and RIGHT against their common ancestor BASE.\n\nNon-overlapping edits are combined. Overlapping edits are written with standard conflict markers (<<<<<<< LEFT, ||||||| BASE, =======, >>>>>>> RIGHT) and need to be resolved separately.\n\nThe merged text is printed to stdout unless --output is given. An existing output file is only replaced with --force. Exit codes: 0 = clean merge, 1 = conflict markers remain, 2 = error."
    )]
    Merge {
        /// Common ancestor text file
        base: PathBuf,
        /// Our revision
        left: PathBuf,
        /// Their revision
        right: PathBuf,
        /// Write the merged text to this path instead of printing it
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Allow --output to replace an existing file
        #[arg(long)]
        force: bool,
    },
    /// Strictly apply a unified diff to one text file
    #[command(
        long_about = "Strictly apply a unified diff to one text file.\n\nWith no output option the patched text is printed to stdout after it has been validated. Use --output to write a new file, or --in-place to rewrite TARGET after storing a safety copy (the core preserves the target's original encoding). Patch context and line counts must match exactly; no fuzz is applied."
    )]
    Patch {
        /// Text file to patch
        target: PathBuf,
        /// Unified diff file (.patch or .diff)
        patch: PathBuf,
        /// Write the patched text to this new file instead of printing it
        #[arg(short, long, value_name = "PATH", conflicts_with = "in_place")]
        output: Option<PathBuf>,
        /// Rewrite TARGET in place, keeping its encoding and a safety copy
        #[arg(long)]
        in_place: bool,
        /// Allow --output to replace an existing file
        #[arg(long)]
        force: bool,
    },
    /// Extract one verified entry from a ZIP archive to a chosen output file
    #[command(
        long_about = "Extract one entry from a ZIP archive to a chosen output file.\n\nThe entry is located by its exact central-directory path, inflated in memory and CRC32-checked before the destination is created. Directory entries and encrypted entries are refused. Existing output files are only replaced with --force; the source archive itself is never an allowed destination."
    )]
    Extract {
        /// ZIP archive to read
        archive: PathBuf,
        /// Entry path inside the archive (for example docs/note.txt)
        entry: String,
        /// Destination file for the verified bytes
        output: PathBuf,
        /// Replace OUTPUT when it already exists
        #[arg(long)]
        force: bool,
    },
    /// Extract every file entry of a ZIP archive into a new or empty folder
    #[command(
        long_about = "Extract every file entry of a ZIP archive into a new or empty folder.\n\nAll entry paths, collisions, compression methods and expansion limits are validated before anything is created. Unsafe paths, Windows-reserved device names, case-insensitive collisions and file/folder conflicts are refused, and entry count, per-file size, total uncompressed size and deflated expansion ratio are bounded. Defaults: 10000 entries, 256 MiB per file, 1 GiB total, 1000:1 ratio. The destination must be new or an existing empty directory. Each file is inflated with a bounded reader and CRC32-checked before it is written; a payload corrupted part-way through can leave earlier entries in place."
    )]
    ExtractAll {
        /// ZIP archive to read
        archive: PathBuf,
        /// New or existing empty directory to receive the files
        output_dir: PathBuf,
        /// Maximum number of archive entries including implicit folders
        #[arg(long, default_value_t = ARCHIVE_DEFAULT_MAX_ENTRIES)]
        max_entries: usize,
        /// Maximum uncompressed bytes for any one extracted file
        #[arg(long, default_value_t = ARCHIVE_DEFAULT_MAX_ENTRY_BYTES)]
        max_entry_bytes: u64,
        /// Maximum total uncompressed bytes written by this extraction
        #[arg(long, default_value_t = ARCHIVE_DEFAULT_MAX_TOTAL_BYTES)]
        max_total_bytes: u64,
        /// Maximum uncompressed/compressed ratio for deflated entries; 0 disables the ratio check
        #[arg(long, default_value_t = ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO)]
        max_compression_ratio: u64,
    },
    /// Save the first embedded ID3 APIC/PIC cover from an MP3
    #[command(
        long_about = "Save the first embedded ID3 APIC/PIC cover from an MP3 as its original image bytes.\n\nThe MP3 file is read only; existing OUTPUT files are replaced only with --force, and OUTPUT must not be the source MP3 itself. Metadata parsing runs before anything is written. Exit codes: 0 = cover written, 2 = no embedded cover, unreadable MP3 or invalid destination."
    )]
    ExtractCover {
        /// MP3 file to inspect
        input: PathBuf,
        /// Destination image file (for example cover.png or cover.jpg)
        output: PathBuf,
        /// Replace OUTPUT when it already exists
        #[arg(long)]
        force: bool,
    },
    /// Preview or apply a folder sync, with safety snapshots before writes
    #[command(
        long_about = "Preview or apply a folder synchronization plan.\n\nBy default this is a dry run: it prints the complete plan, including items left for manual review, but writes nothing. With --apply, every destination root is snapshotted under --backup-dir (or fcompare's normal backups folder) before any change. Existing snapshot records can be inspected and restored from the desktop Restore points dialog.\n\nExit codes: 0 = in sync or applied without errors or manual-review items; 1 = plan has changes (dry run), or items remain for manual review/errors occurred; 2 = invalid arguments or I/O error. Folder filters such as --include, --exclude and --no-recursive are the normal top-level options."
    )]
    Sync {
        /// Left folder (the source for the default left-to-right direction)
        left: PathBuf,
        /// Right folder (the destination for the default direction)
        right: PathBuf,
        /// Which side should be updated
        #[arg(long, value_enum, default_value_t = SyncDirectionArg::LeftToRight)]
        direction: SyncDirectionArg,
        /// Execute the plan. Without this flag the command is a read-only preview.
        #[arg(long)]
        apply: bool,
        /// Parent folder for the pre-sync safety snapshot (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
    },
    /// List saved sync restore points from a backup folder
    #[command(
        long_about = "List the saved sync restore points in a backup folder, newest first.\n\nEach entry shows the sync group, target folder, snapshot folder and entry count. Pass a group or snapshot name to `fcompare restore`. Only snapshots with a readable manifest are listed; the default folder is Fcompare's normal backups folder."
    )]
    Backups {
        /// Backup parent folder to inspect (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
    },
    /// Preview or restore a saved sync restore point
    #[command(
        long_about = "Restore target folders from a saved sync restore point.\n\nSELECTOR is a sync group (all snapshots in that group, so a two-way sync restores both folders) or one snapshot folder name, as shown by `fcompare backups`. By default this is a dry run: it prints what would be restored and writes nothing. With --apply the target folders are replaced with the snapshot contents; the snapshots stay available for retry. Exit codes: 0 = preview printed or restore completed, 2 = invalid selector or restore error."
    )]
    Restore {
        /// Sync group or snapshot folder name printed by `fcompare backups`
        selector: String,
        /// Backup parent folder containing the restore point (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
        /// Replace the target folder(s) with the selected snapshot(s)
        #[arg(long)]
        apply: bool,
    },
    /// List saved text restore points from a backup folder
    #[command(
        long_about = "List saved text safety copies that have a valid metadata manifest, newest first.\n\nEach entry shows its 1-based index, backup folder name, creation time, original byte count and target file. Pass an index or backup folder name to `fcompare text-restore`. Legacy backups without metadata are ignored, and the default folder is Fcompare's normal backups folder."
    )]
    TextBackups {
        /// Backup parent folder to inspect (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
    },
    /// Preview or restore exact original bytes from a saved text restore point
    #[command(
        long_about = "Preview or restore one saved text restore point.\n\nSELECTOR is the 1-based index shown by `fcompare text-backups` (1 is newest) or the backup folder name such as text-backup-1797675222767. By default this is a dry run: it prints the target file and byte count without writing anything. With --apply the recorded original bytes replace the target text file; only managed backups with a valid manifest are accepted. Exit codes: 0 = preview printed or restore completed, 2 = invalid selector or restore error."
    )]
    TextRestore {
        /// Text restore point index or backup folder name printed by `fcompare text-backups`
        selector: String,
        /// Backup parent folder containing the restore point (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
        /// Write the recorded original bytes back to the target file
        #[arg(long)]
        apply: bool,
    },
    /// Preview or permanently remove old saved text restore points
    #[command(
        long_about = "Delete old manifest-backed text restore points while keeping the newest N entries.\n\nWithout --apply this is a read-only preview of the folders that would be removed. With --apply the older safety-copy folders and their metadata are permanently deleted; legacy folders and malformed manifests are left untouched. Exit codes: 0 = preview printed or pruning completed, 2 = invalid usage or pruning error."
    )]
    TextPrune {
        /// Number of newest text restore points to keep (at least 1)
        #[arg(long, default_value_t = 5, value_name = "N")]
        keep: usize,
        /// Backup parent folder containing restore points (default: fcompare's backups folder)
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
        /// Permanently delete the older restore points
        #[arg(long)]
        apply: bool,
    },
    /// Sort multiple versions ascending and give equivalent versions a shared rank
    #[command(
        long_about = "Rank VERSION strings in ascending precedence using SemVer 2.0.0 or natural ordering.\n\nAuto (the default) chooses SemVer only when every VERSION looks SemVer-compatible; otherwise the whole list uses natural ordering. Equivalent versions keep their input order and share a competition rank (1, 2, 2, 4). Use --json for a structured report. Exit codes: 0 = ranking printed, 2 = invalid version, empty input, or invalid scheme."
    )]
    VersionSort {
        /// Version strings to rank (quote values containing spaces)
        #[arg(value_name = "VERSION", required = true)]
        versions: Vec<String>,
        /// Scheme: auto, semver or natural
        #[arg(long, value_name = "SCHEME")]
        version_scheme: Option<String>,
        /// Print the ranking as structured JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Parser, Debug)]
#[command(
    name = "fcompare",
    version,
    about = "Fcompare — featherweight compare toolbox",
    long_about = "Fcompare — a fast, native compare toolbox: text, folders, ZIP archives, tables, images, hex, MP3 and versions.\n\nExit codes: 0 = identical, clean merge, or the patch/extraction succeeded; 1 = differences found or conflicts remain in a merge; 2 = error or invalid usage.\n\nText comparisons can write their unified diff to a file with --patch-out <PATH>.\nUse `fcompare merge <BASE> <LEFT> <RIGHT> [--output <PATH>]` for a three-way text merge.\nUse `fcompare patch <TARGET> <PATCH> [--output <PATH> | --in-place]` to preview or strictly apply a unified diff.\nUse `fcompare extract <ARCHIVE> <ENTRY> <OUTPUT> [--force]` to save one verified ZIP entry.\nUse `fcompare extract-all <ARCHIVE> <OUTPUT_DIR> [--max-entries N] [--max-entry-bytes BYTES] [--max-total-bytes BYTES] [--max-compression-ratio N]` to extract every file entry into a new or empty folder with validated paths and bounded expansion.\nUse `fcompare extract-cover <MP3> <OUTPUT> [--force]` to save the first embedded ID3 cover as its original image bytes.\nUse `fcompare sync <LEFT_DIR> <RIGHT_DIR> [--direction left-to-right|right-to-left|both-ways] [--apply]` to preview or safely apply a folder sync.\nUse `fcompare backups [--backup-dir <DIR>]` and `fcompare restore <GROUP_OR_SNAPSHOT> [--backup-dir <DIR>] [--apply]` to list and restore saved sync snapshots.\nUse `fcompare text-backups [--backup-dir <DIR>]` and `fcompare text-restore <INDEX_OR_BACKUP_NAME> [--backup-dir <DIR>] [--apply]` to list and restore saved text safety copies.\nFolder comparisons can label byte-identical one-sided files as renamed with --detect-renames. Repeatable --include and --exclude globs filter folder and sync file entries.\nTable mode also compares JSON arrays of objects, JSON Lines, and XLSX worksheets (first sheet by default; use --xlsx-sheet to select another; read-only). Numeric table cells can ignore differences within --numeric-tolerance, optionally limited to --numeric-tolerance-columns; add --relative-numeric-tolerance for scale-relative comparison. --numeric-tolerance-overrides COLUMN=TOLERANCE,... gives individual columns their own absolute threshold; --relative-numeric-tolerance-overrides COLUMN=TOLERANCE,... sets per-column relative thresholds. When a numeric tolerance is active, grouped thousands (1,234.50) and trailing percentages (12.5%) are understood.\nUse --parse-dates to compare ISO-8601-like date/time table cells by UTC instant; when dates are parsed, numeric tolerances apply to the difference in seconds.\nUse --align-columns-by-name to align right-hand table columns to the left header order; unmatched right columns are appended and missing columns compare as empty.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Left file, directory, or (in version mode) version string
    left: Option<String>,
    /// Right file, directory, or (in version mode) version string
    right: Option<String>,
    /// Comparison mode; auto chooses from the file type
    #[arg(short, long, value_enum, default_value_t = ModeArg::Auto)]
    mode: ModeArg,
    /// Ignore letter case (text, table, folder and sync modes)
    #[arg(long, global = true)]
    ignore_case: bool,
    /// Ignore all whitespace differences (text) or collapse whitespace (table)
    #[arg(long)]
    ignore_whitespace: bool,
    /// Ignore trailing whitespace at line ends (text)
    #[arg(long)]
    ignore_trailing_whitespace: bool,
    /// Ignore blank lines (text)
    #[arg(long)]
    ignore_blank_lines: bool,
    /// Ignore lines matching a whole-line wildcard pattern (text, repeatable), e.g. "*generated*"
    #[arg(long = "ignore-line-pattern", value_name = "GLOB")]
    ignore_line_patterns: Vec<String>,
    /// Ignore lines matching a regular expression (text, repeatable), e.g. "^\d{4}-\d{2}-\d{2}"
    #[arg(long = "ignore-line-regex", value_name = "REGEX")]
    ignore_line_regexes: Vec<String>,
    /// Force-align 1-based LEFT:RIGHT line pairs (text only; repeatable or comma-separated), e.g. "12:15"
    #[arg(long = "align-anchor", value_name = "LEFT:RIGHT")]
    align_anchors: Vec<String>,
    /// Text/folder: encoding for both inputs (auto, utf-8, utf-16le, utf-16be, gb18030, big5, shift-jis, euc-kr, windows-1252)
    #[arg(long, value_name = "ENCODING")]
    text_encoding: Option<String>,
    /// Folder/sync: per-file encoding rule GLOB=ENCODING (repeatable or comma/semicolon separated); first match wins, e.g. "*.gbk=gb18030,*.utf8=utf-8"
    #[arg(long = "text-encoding-rule", value_name = "GLOB=ENCODING")]
    text_encoding_rules: Vec<String>,
    /// Context lines around unchanged regions in the unified diff
    #[arg(long, default_value_t = 3)]
    context: usize,
    /// Folder/sync: compare size and timestamp instead of reading contents
    #[arg(short = 'q', long, global = true)]
    quick: bool,
    /// Folder/sync: only compare the top-level directory
    #[arg(long, global = true)]
    no_recursive: bool,
    /// Folder/sync: include dot-files and dot-directories
    #[arg(long, global = true)]
    include_hidden: bool,
    /// Folder/sync: exclude a glob pattern (repeatable), e.g. "*.log"
    #[arg(long, global = true)]
    exclude: Vec<String>,
    /// Folder/sync: include only files matching this glob (repeatable); directories remain visible
    #[arg(long, global = true)]
    include: Vec<String>,
    /// Folder/sync: pair byte-identical one-sided files and report them as renamed
    #[arg(long, global = true)]
    detect_renames: bool,
    /// Table: zero-based key columns, comma separated (e.g. "0,1")
    #[arg(long)]
    key_columns: Option<String>,
    /// Table: zero-based columns to compare, comma separated; every column when omitted
    #[arg(long)]
    compare_columns: Option<String>,
    /// Table: align columns by header name (case-insensitive, trimmed) in left-to-right order; requires headers
    #[arg(long)]
    align_columns_by_name: bool,
    /// Table: zero-based columns to exclude from comparison, comma separated; applied after --compare-columns
    #[arg(long, value_name = "COLUMNS")]
    ignore_columns: Option<String>,
    /// Table: explicit LEFT=RIGHT column-name pairs, comma separated (e.g. "id=UID, qty=quantity"); implies name alignment
    #[arg(long, value_name = "LEFT=RIGHT,...")]
    column_aliases: Option<String>,
    /// Table: ignore differences between numeric cells within this absolute tolerance (0 = exact)
    #[arg(long, default_value_t = 0.0, value_name = "VALUE")]
    numeric_tolerance: f64,
    /// Table: tolerate a relative difference of this fraction, e.g. 0.01 for 1% (0 = off)
    #[arg(long, default_value_t = 0.0, value_name = "VALUE")]
    relative_numeric_tolerance: f64,
    /// Table: zero-based columns that use --numeric-tolerance, comma separated; every compared column when omitted
    #[arg(long, value_name = "COLUMNS")]
    numeric_tolerance_columns: Option<String>,
    /// Table: zero-based per-column absolute tolerances as COLUMN=TOLERANCE pairs, comma separated (e.g. "1=0.01,3=0.5"); overrides the global absolute tolerance for those columns
    #[arg(long, value_name = "COLUMN=TOLERANCE")]
    numeric_tolerance_overrides: Option<String>,
    /// Table: zero-based per-column relative tolerances as COLUMN=FRACTION pairs, comma separated (e.g. "1=0.01,3=0.005"); overrides the relative tolerance for those columns
    #[arg(long, value_name = "COLUMN=TOLERANCE")]
    relative_numeric_tolerance_overrides: Option<String>,
    /// Table: compare ISO-8601-like date/time cells by UTC instant; numeric tolerance is then in seconds
    #[arg(long)]
    parse_dates: bool,
    /// Table: delimiter for CSV/TSV (",", ";", "|", "tab" or "\\t"); auto-detected by default; ignored for .json/.xlsx
    #[arg(long)]
    delimiter: Option<String>,
    /// Table: XLSX worksheet by name or one-based position (defaults to the first sheet; only valid for .xlsx pairs)
    #[arg(long, value_name = "SHEET")]
    xlsx_sheet: Option<String>,
    /// Table: first record is data, not a header
    #[arg(long)]
    no_header: bool,
    /// Table: keep rows where every cell is empty (ignored by default)
    #[arg(long)]
    keep_empty_rows: bool,
    /// Image: per-channel tolerance 0..=255
    #[arg(long, default_value_t = 0)]
    tolerance: u8,
    /// Image: ignore alpha-channel differences
    #[arg(long)]
    ignore_alpha: bool,
    /// Image: horizontal displacement of the right image relative to the left in pixels (-2048..=2048)
    #[arg(
        long,
        value_name = "PX",
        default_value_t = 0,
        allow_negative_numbers = true
    )]
    image_offset_x: i32,
    /// Image: vertical displacement of the right image relative to the left in pixels (-2048..=2048)
    #[arg(
        long,
        value_name = "PX",
        default_value_t = 0,
        allow_negative_numbers = true
    )]
    image_offset_y: i32,
    /// Image: automatically search for the best overlap offset instead of manual X/Y
    #[arg(long)]
    image_auto_align: bool,
    /// Image: search radius in pixels for --image-auto-align (0..=128)
    #[arg(long, value_name = "PX", default_value_t = fcompare_core::DEFAULT_OFFSET_SEARCH_RADIUS)]
    image_offset_search_radius: u32,
    /// Image: also write the colour-highlighted difference map to this path (PNG unless --image-format or another supported extension overrides it)
    #[arg(long, value_name = "PATH")]
    image_diff_out: Option<PathBuf>,
    /// Image: write the aligned (and optionally cropped) left image to this path
    #[arg(long, value_name = "PATH")]
    image_left_out: Option<PathBuf>,
    /// Image: write the aligned (and optionally cropped) right image to this path
    #[arg(long, value_name = "PATH")]
    image_right_out: Option<PathBuf>,
    /// Image: export format for image outputs (overrides output file extension): png, jpeg, bmp, webp
    #[arg(long, value_name = "FORMAT")]
    image_format: Option<String>,
    /// Image: crop exported images to X,Y,WIDTH,HEIGHT (0-based pixel origin on the aligned canvas)
    #[arg(long, value_name = "X,Y,W,H")]
    image_crop: Option<String>,
    /// Version: auto, semver or natural
    #[arg(long, default_value = "auto")]
    version_scheme: String,
    /// Print a structured JSON report to stdout
    #[arg(long)]
    json: bool,
    /// Folder or archive: list identical entries too
    #[arg(long)]
    all: bool,
    /// Write a report to this path (text, md, html or json)
    #[arg(long)]
    report: Option<PathBuf>,
    /// Report format: text, markdown, html, json (inferred from extension by default)
    #[arg(long)]
    report_format: Option<String>,
    /// Write the unified diff to this path (text mode only; also printed as usual)
    #[arg(long, value_name = "PATH")]
    patch_out: Option<PathBuf>,
}

fn parse_mode(mode: ModeArg) -> Option<CompareMode> {
    match mode {
        ModeArg::Auto => None,
        ModeArg::Text => Some(CompareMode::Text),
        ModeArg::Folder => Some(CompareMode::Folder),
        ModeArg::Archive => Some(CompareMode::Archive),
        ModeArg::Table => Some(CompareMode::Table),
        ModeArg::Image => Some(CompareMode::Image),
        ModeArg::Hex => Some(CompareMode::Hex),
        ModeArg::Mp3 => Some(CompareMode::Mp3),
        ModeArg::Version => Some(CompareMode::Version),
    }
}

fn looks_like_image(extension: &str) -> bool {
    matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
}

fn likely_text(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return true;
    };
    let sample = &bytes[..bytes.len().min(64 * 1024)];
    if sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) {
        return true; // UTF-16 BOM
    }
    if sample.contains(&0) {
        return false;
    }
    std::str::from_utf8(&bytes).is_ok()
}

fn resolve_mode(explicit: ModeArg, left: &str, right: &str) -> CompareMode {
    if let Some(mode) = parse_mode(explicit) {
        return mode;
    }
    let left_path = Path::new(left);
    let right_path = Path::new(right);
    if left_path.is_dir() || right_path.is_dir() {
        return CompareMode::Folder;
    }
    let extension = |path: &Path| {
        path.extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };
    let left_ext = extension(left_path);
    let right_ext = extension(right_path);
    if left_ext == "zip" || right_ext == "zip" {
        return CompareMode::Archive;
    }
    if looks_like_image(&left_ext) || looks_like_image(&right_ext) {
        return CompareMode::Image;
    }
    if left_ext == "mp3" || right_ext == "mp3" {
        return CompareMode::Mp3;
    }
    if matches!(
        left_ext.as_str(),
        "csv" | "tsv" | "tab" | "json" | "jsonl" | "ndjson" | "xlsx"
    ) || matches!(
        right_ext.as_str(),
        "csv" | "tsv" | "tab" | "json" | "jsonl" | "ndjson" | "xlsx"
    ) {
        return CompareMode::Table;
    }
    if likely_text(left_path) && likely_text(right_path) {
        CompareMode::Text
    } else {
        CompareMode::Hex
    }
}

fn parse_columns(value: &str, option: &str) -> Result<Vec<usize>> {
    let mut columns = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        columns.push(
            part.parse::<usize>()
                .map_err(|_| Error::Message(format!("invalid column {part:?} for {option}")))?,
        );
    }
    if columns.is_empty() {
        return Err(Error::Message(format!(
            "{option} needs at least one column"
        )));
    }
    Ok(columns)
}

fn parse_tolerance_overrides(value: &str) -> Result<Vec<(usize, f64)>> {
    parse_tolerance_overrides_for(
        value,
        "--numeric-tolerance-overrides",
        "numeric tolerance override",
    )
}

fn parse_relative_tolerance_overrides(value: &str) -> Result<Vec<(usize, f64)>> {
    parse_tolerance_overrides_for(
        value,
        "--relative-numeric-tolerance-overrides",
        "relative numeric tolerance override",
    )
}

fn parse_tolerance_overrides_for(
    value: &str,
    option: &str,
    label: &str,
) -> Result<Vec<(usize, f64)>> {
    let mut overrides = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((column, tolerance)) = part.split_once('=') else {
            return Err(Error::Message(format!(
                "invalid tolerance override {part:?} for {option}; expected COLUMN=TOLERANCE"
            )));
        };
        let column = column
            .trim()
            .parse::<usize>()
            .map_err(|_| Error::Message(format!("invalid column {column:?} for {option}")))?;
        let tolerance = tolerance.trim().parse::<f64>().map_err(|_| {
            Error::Message(format!(
                "invalid tolerance {tolerance:?} for column {column}"
            ))
        })?;
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Error::Message(format!(
                "{label} for column {column} must be a finite non-negative number"
            )));
        }
        overrides.push((column, tolerance));
    }
    if overrides.is_empty() {
        return Err(Error::Message(format!(
            "{option} needs at least one COLUMN=TOLERANCE pair"
        )));
    }
    Ok(overrides)
}

fn parse_key_columns(value: &str) -> Result<Vec<usize>> {
    parse_columns(value, "--key-columns")
}

fn parse_delimiter(value: &str) -> Result<u8> {
    let lower = value.to_ascii_lowercase();
    let delimiter = match lower.as_str() {
        "," | "comma" => b',',
        ";" | "semicolon" => b';',
        "|" | "pipe" => b'|',
        "tab" | "\\t" => b'\t',
        _ => {
            let bytes = value.as_bytes();
            if bytes.len() == 1 {
                bytes[0]
            } else {
                return Err(Error::Message(format!(
                    "invalid delimiter {value:?}; use a single character, tab, or \\t"
                )));
            }
        }
    };
    Ok(delimiter)
}

fn parse_report_format(cli: &Cli) -> Result<Option<ReportFormat>> {
    let Some(path) = &cli.report else {
        return Ok(None);
    };
    if let Some(spec) = &cli.report_format {
        let format = match spec.trim().to_ascii_lowercase().as_str() {
            "text" | "txt" => ReportFormat::Text,
            "markdown" | "md" => ReportFormat::Markdown,
            "html" | "htm" => ReportFormat::Html,
            "json" => ReportFormat::Json,
            other => {
                return Err(Error::Message(format!(
                    "unknown report format {other:?}; use text, markdown, html or json"
                )));
            }
        };
        return Ok(Some(format));
    }
    match ReportFormat::from_extension(path) {
        Some(format) => Ok(Some(format)),
        None => Err(Error::Message(format!(
            "cannot infer report format from {}; pass --report-format",
            path.display()
        ))),
    }
}

fn same_image_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn export_one_image(
    path: &Path,
    explicit_format: Option<fcompare_core::ImageExportFormat>,
    crop: Option<fcompare_core::ImageCrop>,
    image: &fcompare_core::RawImage,
    left_path: &Path,
    right_path: &Path,
) -> Result<()> {
    if same_image_path(path, left_path) || same_image_path(path, right_path) {
        return Err(Error::Message(
            "image export paths must differ from the left and right input images".to_owned(),
        ));
    }
    let format = match explicit_format.or_else(|| fcompare_core::ImageExportFormat::from_path(path))
    {
        Some(format) => format,
        None => {
            return Err(Error::Message(format!(
                "cannot infer image format from output path \"{}\"; use .png, .jpg, .bmp or .webp extension or pass --image-format",
                path.display()
            )));
        }
    };
    let bytes = fcompare_core::render_export_image(image, crop, format)?;
    std::fs::write(path, &bytes).map_err(|source| Error::Io {
        path: Some(path.to_path_buf()),
        source,
    })?;
    eprintln!(
        "fcompare: image written to {} ({} format, {} bytes)",
        path.display(),
        format.label(),
        bytes.len()
    );
    Ok(())
}

fn export_image_outputs(
    cli: &Cli,
    left_path: &Path,
    right_path: &Path,
    comparison: &fcompare_core::ImageComparison,
    explicit_format: Option<fcompare_core::ImageExportFormat>,
    crop: Option<fcompare_core::ImageCrop>,
) -> Result<()> {
    // Validate all target paths (source overwrite + collisions + format + crop bounds)
    // before writing any file so partial exports never overwrite one output with another.
    let targets: Vec<(&str, &PathBuf)> = [
        ("--image-diff-out", cli.image_diff_out.as_ref()),
        ("--image-left-out", cli.image_left_out.as_ref()),
        ("--image-right-out", cli.image_right_out.as_ref()),
    ]
    .into_iter()
    .filter_map(|(flag, path)| path.map(|p| (flag, p)))
    .collect();
    for (index, (flag_a, path_a)) in targets.iter().enumerate() {
        if same_image_path(path_a, left_path) || same_image_path(path_a, right_path) {
            return Err(Error::Message(format!(
                "{flag_a} must differ from the left and right input images"
            )));
        }
        if explicit_format.is_none()
            && fcompare_core::ImageExportFormat::from_path(path_a).is_none()
        {
            return Err(Error::Message(format!(
                "cannot infer image format from {flag_a} \"{}\"; use .png, .jpg, .bmp or .webp extension or pass --image-format",
                path_a.display()
            )));
        }
        for (flag_b, path_b) in targets.iter().skip(index + 1) {
            if same_image_path(path_a, path_b) {
                return Err(Error::Message(format!(
                    "{flag_a} and {flag_b} must point to different files"
                )));
            }
        }
    }
    if let Some(crop) = crop {
        crop.validate(
            comparison.stats.canvas_width,
            comparison.stats.canvas_height,
        )?;
    }
    if let Some(path) = &cli.image_diff_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.diff,
            left_path,
            right_path,
        )?;
    }
    if let Some(path) = &cli.image_left_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.aligned(false),
            left_path,
            right_path,
        )?;
    }
    if let Some(path) = &cli.image_right_out {
        export_one_image(
            path,
            explicit_format,
            crop,
            &comparison.aligned(true),
            left_path,
            right_path,
        )?;
    }
    Ok(())
}

fn text_options(cli: &Cli) -> TextCompareOptions {
    TextCompareOptions {
        ignore_case: cli.ignore_case,
        ignore_whitespace: cli.ignore_whitespace,
        ignore_trailing_whitespace: cli.ignore_trailing_whitespace,
        ignore_blank_lines: cli.ignore_blank_lines,
        ignore_line_patterns: cli.ignore_line_patterns.clone(),
        ignore_line_regexes: cli.ignore_line_regexes.clone(),
        alignment_anchors: fcompare_core::parse_alignment_anchors(&cli.align_anchors.join(","))
            .unwrap_or_default(),
        ..TextCompareOptions::default()
    }
}

fn parse_text_encoding(value: &str) -> Result<TextEncodingChoice> {
    let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
    match normalized.as_str() {
        "auto" => Ok(TextEncodingChoice::Auto),
        "utf-8" | "utf8" => Ok(TextEncodingChoice::Utf8),
        "utf-16le" | "utf-16-le" | "utf16le" => Ok(TextEncodingChoice::Utf16Le),
        "utf-16be" | "utf-16-be" | "utf16be" => Ok(TextEncodingChoice::Utf16Be),
        "gb18030" | "gbk" => Ok(TextEncodingChoice::Gb18030),
        "big5" => Ok(TextEncodingChoice::Big5),
        "shift-jis" | "shift_jis" | "sjis" => Ok(TextEncodingChoice::ShiftJis),
        "euc-kr" | "euckr" => Ok(TextEncodingChoice::EucKr),
        "windows-1252" | "windows1252" | "cp1252" => Ok(TextEncodingChoice::Windows1252),
        _ => Err(Error::Message(format!(
            "unknown text encoding {value:?}; use auto, utf-8, utf-16le, utf-16be, gb18030, big5, shift-jis, euc-kr or windows-1252"
        ))),
    }
}

fn parse_scheme(value: &str) -> Result<VersionScheme> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(VersionScheme::Auto),
        "semver" | "semantic" => Ok(VersionScheme::SemVer),
        "natural" => Ok(VersionScheme::Natural),
        other => Err(Error::Message(format!(
            "unknown version scheme {other:?}; use auto, semver or natural"
        ))),
    }
}

struct Outcome {
    identical: bool,
    report: Report,
    unified_diff: Option<String>,
}

fn run(cli: &Cli) -> Result<Outcome> {
    if cli.context > 1000 {
        return Err(Error::Message("--context must be at most 1000".to_owned()));
    }
    let left = cli
        .left
        .as_deref()
        .ok_or_else(|| Error::Message("missing LEFT argument".to_owned()))?;
    let right = cli
        .right
        .as_deref()
        .ok_or_else(|| Error::Message("missing RIGHT argument".to_owned()))?;
    let mode = resolve_mode(cli.mode, left, right);
    validate_ignore_line_regexes(&cli.ignore_line_regexes).map_err(Error::Message)?;
    if !(-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET)
        .contains(&cli.image_offset_x)
        || !(-fcompare_core::MAX_IMAGE_OFFSET..=fcompare_core::MAX_IMAGE_OFFSET)
            .contains(&cli.image_offset_y)
    {
        return Err(Error::Message(
            "--image-offset-x and --image-offset-y must be between -2048 and 2048".to_owned(),
        ));
    }
    if cli.image_offset_search_radius > fcompare_core::MAX_OFFSET_SEARCH_RADIUS {
        return Err(Error::Message(
            "--image-offset-search-radius must be between 0 and 128".to_owned(),
        ));
    }
    if cli.image_diff_out.is_some() && mode != CompareMode::Image {
        return Err(Error::Message(
            "--image-diff-out is only available for image comparisons".to_owned(),
        ));
    }
    let has_image_export_extra = cli.image_left_out.is_some()
        || cli.image_right_out.is_some()
        || cli.image_format.is_some()
        || cli.image_crop.is_some();
    if has_image_export_extra && mode != CompareMode::Image {
        return Err(Error::Message(
            "--image-left-out, --image-right-out, --image-format and --image-crop are only available for image comparisons"
                .to_owned(),
        ));
    }
    let explicit_image_format = cli
        .image_format
        .as_deref()
        .map(|name| {
            fcompare_core::ImageExportFormat::from_name(name).ok_or_else(|| {
                Error::Message(format!(
                    "invalid --image-format \"{name}\": expected png, jpeg, bmp or webp"
                ))
            })
        })
        .transpose()?;
    let image_crop = cli
        .image_crop
        .as_deref()
        .map(fcompare_core::parse_image_crop)
        .transpose()
        .map_err(|error| Error::Message(error.to_string()))?;
    if cli.text_encoding.is_some() && !matches!(mode, CompareMode::Text | CompareMode::Folder) {
        return Err(Error::Message(
            "--text-encoding is only valid for text and folder comparisons".to_owned(),
        ));
    }
    if !cli.text_encoding_rules.is_empty() && mode != CompareMode::Folder {
        return Err(Error::Message(
            "--text-encoding-rule is only valid for folder comparisons and sync".to_owned(),
        ));
    }
    if !cli.align_anchors.is_empty() && mode != CompareMode::Text {
        return Err(Error::Message(
            "--align-anchor is only valid for text comparisons".to_owned(),
        ));
    }
    let left_path = Path::new(left);
    let right_path = Path::new(right);

    match mode {
        CompareMode::Text => {
            let encoding = parse_text_encoding(cli.text_encoding.as_deref().unwrap_or("auto"))?;
            let left_text = read_text_with_encoding(left_path, encoding)?;
            let right_text = read_text_with_encoding(right_path, encoding)?;
            let anchors = fcompare_core::parse_alignment_anchors(&cli.align_anchors.join(","))
                .map_err(Error::Message)?;
            let options = text_options(cli)
                .with_encoding(encoding)
                .with_alignment_anchors(anchors);
            fcompare_core::validate_alignment_anchors(&left_text, &right_text, &options)
                .map_err(Error::Message)?;
            let comparison = compare_text_with(&left_text, &right_text, &options);
            let report = report_from_text(left, right, &comparison);
            let diff = unified_diff(&left_text, &right_text, left, right, cli.context);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: Some(diff),
            })
        }
        CompareMode::Folder => {
            let options = folder_options(cli)?;
            let comparison = compare_folders(left_path, right_path, &options)?;
            let report = report_from_folder(&comparison, !cli.all);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Archive => {
            let comparison = compare_archives(left_path, right_path)?;
            let report = report_from_archive(&comparison, !cli.all);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Table => {
            let left_xlsx = is_xlsx_path(left_path);
            let right_xlsx = is_xlsx_path(right_path);
            if left_xlsx != right_xlsx {
                return Err(Error::Message(
                    "XLSX comparison requires both inputs to be .xlsx files".to_owned(),
                ));
            }
            if !left_xlsx && cli.xlsx_sheet.is_some() {
                return Err(Error::Message(
                    "--xlsx-sheet is only valid when both inputs are .xlsx files".to_owned(),
                ));
            }
            let left_json = is_json_table_path(left_path);
            let right_json = is_json_table_path(right_path);
            if left_json != right_json {
                return Err(Error::Message(
                    "JSON comparison requires both inputs to be .json, .jsonl or .ndjson files"
                        .to_owned(),
                ));
            }
            let delimiter = if left_xlsx {
                b'\t'
            } else {
                let left_text = read_text(left_path)?;
                let right_text = read_text(right_path)?;
                match &cli.delimiter {
                    Some(spec) => parse_delimiter(spec)?,
                    None => guess_pair_delimiter(&left_text, &right_text),
                }
            };
            let options = TableCompareOptions {
                delimiter,
                has_header: !cli.no_header,
                ignore_case: cli.ignore_case,
                ignore_whitespace: cli.ignore_whitespace,
                key_columns: match &cli.key_columns {
                    Some(spec) => parse_key_columns(spec)?,
                    None => Vec::new(),
                },
                compare_columns: match &cli.compare_columns {
                    Some(spec) => parse_columns(spec, "--compare-columns")?,
                    None => Vec::new(),
                },
                ignore_columns: match &cli.ignore_columns {
                    Some(spec) => parse_columns(spec, "--ignore-columns")?,
                    None => Vec::new(),
                },
                align_columns_by_name: cli.align_columns_by_name,
                column_aliases: cli.column_aliases.clone().unwrap_or_default(),
                ignore_empty_rows: !cli.keep_empty_rows,
                numeric_tolerance: cli.numeric_tolerance,
                relative_numeric_tolerance: cli.relative_numeric_tolerance,
                numeric_tolerance_columns: match &cli.numeric_tolerance_columns {
                    Some(spec) => parse_columns(spec, "--numeric-tolerance-columns")?,
                    None => Vec::new(),
                },
                numeric_tolerance_overrides: match &cli.numeric_tolerance_overrides {
                    Some(spec) => parse_tolerance_overrides(spec)?,
                    None => Vec::new(),
                },
                relative_numeric_tolerance_overrides: match &cli
                    .relative_numeric_tolerance_overrides
                {
                    Some(spec) => parse_relative_tolerance_overrides(spec)?,
                    None => Vec::new(),
                },
                parse_dates: cli.parse_dates,
                xlsx_sheet: cli.xlsx_sheet.clone().unwrap_or_default(),
            };
            let comparison = compare_table_files(left_path, right_path, &options)?;
            let report = report_from_table(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Image => {
            let options = ImageCompareOptions {
                tolerance: cli.tolerance,
                ignore_alpha: cli.ignore_alpha,
                offset_x: cli.image_offset_x,
                offset_y: cli.image_offset_y,
                auto_align_offset: cli.image_auto_align,
                offset_search_radius: cli.image_offset_search_radius,
            };
            let comparison = compare_images(left_path, right_path, &options)?;
            export_image_outputs(
                cli,
                left_path,
                right_path,
                &comparison,
                explicit_image_format,
                image_crop,
            )?;
            let report = report_from_image(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Hex => {
            let comparison = hex::compare_hex_files(left_path, right_path)?;
            let identical = comparison.is_identical();
            let mut report =
                Report::new("Fcompare · Hex comparison").with_subtitle(format!("{left} ↔ {right}"));
            report.push_stat(
                "Verdict",
                if identical {
                    "Identical"
                } else {
                    "Differences found"
                },
            );
            report.push_stat("Left bytes", comparison.stats.left_bytes.to_string());
            report.push_stat("Right bytes", comparison.stats.right_bytes.to_string());
            report.push_stat("Equal bytes", comparison.stats.equal_bytes.to_string());
            report.push_stat(
                "Inserted bytes",
                comparison.stats.inserted_bytes.to_string(),
            );
            report.push_stat("Deleted bytes", comparison.stats.deleted_bytes.to_string());
            report.push_stat(
                "Replaced bytes",
                format!(
                    "{} → {}",
                    comparison.stats.replaced_left_bytes, comparison.stats.replaced_right_bytes
                ),
            );
            report.push_stat("Difference regions", comparison.hunks.len().to_string());
            report.set_columns([
                "Status",
                "Left offset",
                "Left hex",
                "Right offset",
                "Right hex",
            ]);
            for row in comparison
                .rows
                .iter()
                .filter(|row| row.kind != fcompare_core::RowKind::Equal)
            {
                report.push_row(
                    row.kind.label(),
                    [
                        row.kind.label().to_owned(),
                        format!("{:#010x}", row.left_offset),
                        hex::to_hex(&row.left),
                        format!("{:#010x}", row.right_offset),
                        hex::to_hex(&row.right),
                    ],
                );
            }
            Ok(Outcome {
                identical,
                report,
                unified_diff: None,
            })
        }
        CompareMode::Mp3 => {
            let comparison = compare_mp3(left_path, right_path)?;
            let report = report_from_mp3(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_identical(),
                report,
                unified_diff: None,
            })
        }
        CompareMode::Version => {
            let scheme = parse_scheme(&cli.version_scheme)?;
            let load_version = |argument: &str| -> Result<String> {
                let path = Path::new(argument);
                if path.is_file() {
                    Ok(read_text(path)?.trim().to_owned())
                } else {
                    Ok(argument.to_owned())
                }
            };
            let left_version = load_version(left)?;
            let right_version = load_version(right)?;
            let comparison = compare_versions(&left_version, &right_version, scheme)?;
            let report = report_from_version(left, right, &comparison);
            Ok(Outcome {
                identical: comparison.is_equivalent(),
                report,
                unified_diff: None,
            })
        }
    }
}

fn folder_options(cli: &Cli) -> Result<FolderOptions> {
    let text_encoding_rules =
        fcompare_core::parse_text_encoding_rules(&cli.text_encoding_rules.join(","))?;
    Ok(FolderOptions {
        recursive: !cli.no_recursive,
        include_hidden: cli.include_hidden,
        ignore_case: cli.ignore_case,
        compare_contents: !cli.quick,
        quick_test: cli.quick,
        exclude: cli.exclude.clone(),
        include: cli.include.clone(),
        detect_renames: cli.detect_renames,
        text_encoding: parse_text_encoding(cli.text_encoding.as_deref().unwrap_or("auto"))?,
        text_encoding_rules,
        ..FolderOptions::default()
    })
}

fn backup_parent_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FCOMPARE_CONFIG_DIR") {
        return PathBuf::from(dir).join("backups");
    }
    if let Some(dir) = std::env::var_os("APPDATA") {
        return PathBuf::from(dir).join("fcompare").join("backups");
    }
    if let Some(dir) = std::env::var_os("HOME") {
        return PathBuf::from(dir)
            .join(".config")
            .join("fcompare")
            .join("backups");
    }
    PathBuf::from(".fcompare").join("backups")
}

/// Resolve the path that `create_dir_all` would create, without creating it.
/// Existing ancestors are canonicalized so a link inside a sync target cannot
/// disguise the snapshot destination.
fn path_for_creation(path: &Path) -> std::result::Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("read current folder: {error}"))?
            .join(path)
    };
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut current = absolute;
    loop {
        match std::fs::canonicalize(&current) {
            Ok(mut resolved) => {
                for component in missing.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(_) => {
                let Some(name) = current.file_name().map(std::ffi::OsStr::to_os_string) else {
                    return Err(format!(
                        "could not resolve backup folder {}",
                        path.display()
                    ));
                };
                missing.push(name);
                if !current.pop() {
                    return Err(format!(
                        "could not resolve backup folder {}",
                        path.display()
                    ));
                }
            }
        }
    }
}

/// `Ok(true)` means the requested sync finished cleanly with no manual-review
/// items and no errors. `Ok(false)` maps to exit code 1 (differences remain).
fn run_sync(
    cli: &Cli,
    left: &Path,
    right: &Path,
    direction: SyncDirection,
    apply: bool,
    backup_dir: Option<&Path>,
) -> std::result::Result<bool, String> {
    let comparison = compare_folders(
        left,
        right,
        &folder_options(cli).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("could not compare folders: {error}"))?;
    let plan = plan_sync(&comparison, direction);
    let mut creates = 0usize;
    let mut copies = 0usize;
    let mut overwrites = 0usize;
    let mut renames = 0usize;
    let mut deletes = 0usize;
    let mut bytes = 0u64;
    for action in &plan.actions {
        match action.kind {
            fcompare_core::SyncActionKind::CreateDirectory => creates += 1,
            fcompare_core::SyncActionKind::Copy => copies += 1,
            fcompare_core::SyncActionKind::Overwrite => overwrites += 1,
            fcompare_core::SyncActionKind::Rename => renames += 1,
            fcompare_core::SyncActionKind::Delete => deletes += 1,
        }
        if matches!(
            action.kind,
            fcompare_core::SyncActionKind::Copy | fcompare_core::SyncActionKind::Overwrite
        ) {
            bytes = bytes.saturating_add(action.bytes);
        }
    }
    let manual = plan.untouched_type_mismatches.len()
        + plan.unresolved_differences.len()
        + plan.renamed_differences.len();

    println!(
        "Fcompare folder sync — {}",
        if apply { "apply" } else { "dry run" }
    );
    println!("Left:  {}", left.display());
    println!("Right: {}", right.display());
    println!(
        "Direction: {} — {}",
        direction.label(),
        direction.explanation()
    );
    println!(
        "Plan: {copies} copy · {creates} create folder · {overwrites} overwrite · {renames} rename · {deletes} delete · {bytes} B to write"
    );
    for action in &plan.actions {
        println!("  {}", action.display_line());
    }
    if !plan.untouched_type_mismatches.is_empty() {
        println!(
            "Type mismatches left untouched ({}):",
            plan.untouched_type_mismatches.len()
        );
        for path in &plan.untouched_type_mismatches {
            println!("  {path}");
        }
    }
    if !plan.unresolved_differences.is_empty() {
        println!(
            "Equal or unknown timestamps left untouched ({}):",
            plan.unresolved_differences.len()
        );
        for path in &plan.unresolved_differences {
            println!("  {path}");
        }
    }
    if !plan.renamed_differences.is_empty() {
        println!(
            "Renamed pairs left for manual review ({}):",
            plan.renamed_differences.len()
        );
        for pair in &plan.renamed_differences {
            println!("  {pair}");
        }
    }

    if !apply {
        if plan.actions.is_empty() {
            println!("Already in sync: the plan has no write actions.");
        } else {
            println!(
                "Dry run only: nothing was written. Re-run with --apply to execute this plan and take a safety snapshot first."
            );
        }
        if manual > 0 {
            println!(
                "{manual} item(s) need manual review; they are not part of this plan and are never changed automatically."
            );
        }
        return Ok(plan.actions.is_empty() && manual == 0);
    }

    if plan.actions.is_empty() {
        println!("Nothing to apply: no write actions were planned.");
        if manual > 0 {
            println!("{manual} item(s) still need manual review.");
        }
        return Ok(manual == 0);
    }

    let targets: Vec<&Path> = match direction {
        SyncDirection::LeftToRight => vec![right],
        SyncDirection::RightToLeft => vec![left],
        SyncDirection::BothWays => vec![left, right],
    };
    let snapshot_parent = backup_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(backup_parent_dir);
    let resolved_parent = path_for_creation(&snapshot_parent)
        .map_err(|error| format!("sync was not applied: {error}"))?;
    for target in &targets {
        let canonical_target = std::fs::canonicalize(target)
            .map_err(|error| format!("locate sync target {}: {error}", target.display()))?;
        if resolved_parent.starts_with(&canonical_target) {
            return Err(format!(
                "sync was not applied: backup folder {} must be outside the target folder {}",
                snapshot_parent.display(),
                target.display()
            ));
        }
    }
    if let Err(error) = std::fs::create_dir_all(&snapshot_parent) {
        return Err(format!(
            "could not create backup folder {}: {error}",
            snapshot_parent.display()
        ));
    }
    let (outcome, backups) = apply_sync_with_backups(&plan, &targets, &snapshot_parent)
        .map_err(|error| format!("sync was not applied: {error}"))?;
    println!(
        "Sync outcome: {} copied, {} overwritten, {} renamed, {} folders created, {} files and {} folders deleted, {} B written.",
        outcome.copied_files,
        outcome.overwritten_files,
        outcome.renamed_files,
        outcome.created_directories,
        outcome.deleted_files,
        outcome.deleted_directories,
        outcome.bytes_written,
    );
    if outcome.skipped > 0 {
        println!(
            "  {} already-gone or already-correct item(s) skipped.",
            outcome.skipped
        );
    }
    if !outcome.errors.is_empty() {
        eprintln!("Sync failed with {} error(s):", outcome.errors.len());
        for error in &outcome.errors {
            eprintln!("  {error}");
        }
    }
    if outcome.deletions_skipped {
        println!("Deletions were skipped after an earlier operation failed.");
    }
    for backup in &backups {
        println!(
            "Safety snapshot: {} entries in {} (target: {})",
            backup.entry_count,
            backup.snapshot_dir.display(),
            backup.target_root.display(),
        );
    }
    if !backups.is_empty() {
        println!(
            "Restore with `fcompare backups` and `fcompare restore <group> [--apply]` (or the desktop Restore points dialog)."
        );
    }
    if manual > 0 {
        println!("{manual} item(s) still need manual review and were left untouched.");
    }
    let complete = outcome.is_ok() && !outcome.deletions_skipped && manual == 0;
    if complete {
        println!("Sync complete.");
    }
    Ok(complete)
}

fn backup_parent_for_cli(backup_dir: Option<&Path>) -> PathBuf {
    backup_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(backup_parent_dir)
}

fn run_backups(backup_dir: Option<&Path>) -> std::result::Result<(), String> {
    let parent = backup_parent_for_cli(backup_dir);
    let records = list_sync_backup_records(&parent);
    println!("Backup folder: {}", parent.display());
    if records.is_empty() {
        println!("No saved sync restore points.");
        return Ok(());
    }
    println!(
        "Saved sync restore points: {} (newest first)",
        records.len()
    );
    for (index, record) in records.iter().enumerate() {
        let snapshot_name = record
            .backup
            .snapshot_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("(snapshot)");
        println!("[{}]", index + 1);
        println!("  Group:    {}", record.group);
        println!("  Created:  {} ms since Unix epoch", record.created_at_ms);
        println!("  Target:   {}", record.backup.target_root.display());
        println!(
            "  Snapshot: {} ({} entries)",
            snapshot_name, record.backup.entry_count
        );
        println!("  Path:     {}", record.backup.snapshot_dir.display());
    }
    Ok(())
}

fn resolve_restore_records(
    records: &[SyncBackupRecord],
    selector: &str,
) -> std::result::Result<Vec<SyncBackupRecord>, String> {
    let by_group: Vec<SyncBackupRecord> = records
        .iter()
        .filter(|record| record.group == selector)
        .cloned()
        .collect();
    if !by_group.is_empty() {
        return Ok(by_group);
    }
    let by_snapshot: Vec<SyncBackupRecord> = records
        .iter()
        .filter(|record| {
            record
                .backup
                .snapshot_dir
                .file_name()
                .and_then(|name| name.to_str())
                == Some(selector)
        })
        .cloned()
        .collect();
    if !by_snapshot.is_empty() {
        return Ok(by_snapshot);
    }
    Err(format!(
        "no saved restore point matches {selector:?}; run `fcompare backups` to list sync groups and snapshot names"
    ))
}

fn run_restore(
    selector: &str,
    backup_dir: Option<&Path>,
    apply: bool,
) -> std::result::Result<(), String> {
    let parent = backup_parent_for_cli(backup_dir);
    let records = list_sync_backup_records(&parent);
    let selected = resolve_restore_records(&records, selector)?;
    println!(
        "Fcompare restore — {}",
        if apply { "apply" } else { "dry run" }
    );
    println!("Backup folder: {}", parent.display());
    println!("Selected snapshots: {}", selected.len());
    for record in &selected {
        println!(
            "  {} -> {} ({} entries)  [group {}]",
            record.backup.snapshot_dir.display(),
            record.backup.target_root.display(),
            record.backup.entry_count,
            record.group
        );
    }
    if !apply {
        println!(
            "Dry run only: nothing was written. Re-run with --apply to replace the target folder(s) with these snapshot(s)."
        );
        return Ok(());
    }
    let backups: Vec<fcompare_core::SyncBackup> = selected
        .iter()
        .map(|record| record.backup.clone())
        .collect();
    let outcome =
        restore_sync_backups(&backups).map_err(|error| format!("restore failed: {error}"))?;
    println!(
        "Restore complete: restored {} entries from {} snapshot(s).",
        outcome.restored_entries,
        backups.len()
    );
    Ok(())
}

fn text_backup_name(record: &TextBackupRecord) -> String {
    record
        .backup
        .backup_path
        .parent()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("(text-backup)")
        .to_owned()
}

fn run_text_backups(backup_dir: Option<&Path>) -> std::result::Result<(), String> {
    let parent = backup_parent_for_cli(backup_dir);
    let records = list_text_backup_records(&parent);
    println!("Backup folder: {}", parent.display());
    if records.is_empty() {
        println!("No saved text restore points.");
        return Ok(());
    }
    println!(
        "Saved text restore points: {} (newest first)",
        records.len()
    );
    for (index, record) in records.iter().enumerate() {
        println!("[{}]", index + 1);
        println!(
            "  Backup:      {} ({} bytes)",
            text_backup_name(record),
            record.backup.original_bytes
        );
        println!(
            "  Created:     {} ms since Unix epoch",
            record.created_at_ms
        );
        println!("  Target:      {}", record.backup.target_path.display());
        println!("  Safety copy: {}", record.backup.backup_path.display());
    }
    Ok(())
}

fn resolve_text_restore_record(
    records: &[TextBackupRecord],
    selector: &str,
) -> std::result::Result<TextBackupRecord, String> {
    if let Ok(index) = selector.parse::<usize>() {
        if index >= 1 && index <= records.len() {
            return Ok(records[index - 1].clone());
        }
        if records.is_empty() {
            return Err(
                "no saved text restore points were found; run `fcompare text-backups` first"
                    .to_owned(),
            );
        }
        return Err(format!(
            "text restore point index {index} is out of range (1..={}); run `fcompare text-backups` to list indexes",
            records.len()
        ));
    }
    records
        .iter()
        .find(|record| text_backup_name(record) == selector)
        .cloned()
        .ok_or_else(|| {
            format!(
                "no saved text restore point matches {selector:?}; run `fcompare text-backups` to list indexes and backup names"
            )
        })
}

fn run_text_restore(
    selector: &str,
    backup_dir: Option<&Path>,
    apply: bool,
) -> std::result::Result<(), String> {
    let parent = backup_parent_for_cli(backup_dir);
    let records = list_text_backup_records(&parent);
    let selected = resolve_text_restore_record(&records, selector)?;
    println!(
        "Fcompare text-restore — {}",
        if apply { "apply" } else { "dry run" }
    );
    println!("Backup folder: {}", parent.display());
    println!(
        "Selected text restore point: {}",
        text_backup_name(&selected)
    );
    println!(
        "  Created:     {} ms since Unix epoch",
        selected.created_at_ms
    );
    println!("  Target:      {}", selected.backup.target_path.display());
    println!(
        "  Safety copy: {} ({} bytes)",
        selected.backup.backup_path.display(),
        selected.backup.original_bytes
    );
    if !apply {
        println!(
            "Dry run only: nothing was written. Re-run with --apply to restore these exact original bytes to the target file."
        );
        return Ok(());
    }
    restore_text_backup(&selected.backup).map_err(|error| format!("restore failed: {error}"))?;
    println!(
        "Restore complete: restored {} original byte(s) to {}.",
        selected.backup.original_bytes,
        selected.backup.target_path.display()
    );
    Ok(())
}

fn run_text_prune(
    keep: usize,
    backup_dir: Option<&Path>,
    apply: bool,
) -> std::result::Result<(), String> {
    if keep == 0 {
        return Err(
            "--keep must be at least 1; refusing to remove every text restore point".to_owned(),
        );
    }
    let parent = backup_parent_for_cli(backup_dir);
    let records = list_text_backup_records(&parent);
    let candidates = text_backup_prune_candidates(&records, keep);
    let kept = records.len().saturating_sub(candidates.len());
    println!(
        "Fcompare text-prune — {}",
        if apply { "apply" } else { "dry run" }
    );
    println!("Backup folder: {}", parent.display());
    println!(
        "Saved text restore points: {}; keep newest {}; remove {}; retain {}.",
        records.len(),
        keep,
        candidates.len(),
        kept
    );
    for record in &candidates {
        println!(
            "  Remove: {} ({} bytes, target {})",
            text_backup_name(record),
            record.backup.original_bytes,
            record.backup.target_path.display()
        );
    }
    if candidates.is_empty() {
        println!("Nothing to prune.");
        return Ok(());
    }
    if !apply {
        println!(
            "Dry run only: nothing was deleted. Re-run with --apply to permanently remove these restore points."
        );
        return Ok(());
    }
    let outcome = prune_text_backups(&parent, keep)?;
    println!(
        "Prune complete: removed {} old text restore point(s); kept {} text restore point(s). Unmanaged legacy folders were not touched.",
        outcome.removed_restore_points, outcome.kept_restore_points
    );
    Ok(())
}

fn run_extract(
    archive: &Path,
    wanted: &str,
    output: &Path,
    force: bool,
) -> std::result::Result<(), String> {
    let entries = list_archive(archive)
        .map_err(|error| format!("could not read {}: {error}", archive.display()))?;
    let normalized = wanted.replace('\\', "/");
    let wanted_normalized = normalized
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
    let entry = entries
        .iter()
        .find(|entry| entry.path.trim_end_matches('/') == wanted_normalized)
        .ok_or_else(|| format!("entry {wanted:?} was not found in {}", archive.display()))?;
    if entry.is_dir {
        return Err(format!(
            "{:?} is a directory entry; only file entries can be extracted",
            entry.path
        ));
    }
    let same_source = output == archive
        || (output.exists()
            && std::fs::canonicalize(output).ok() == std::fs::canonicalize(archive).ok());
    if same_source {
        return Err(
            "OUTPUT must differ from ARCHIVE; refusing to overwrite the source archive".to_owned(),
        );
    }
    if output.exists() && !force {
        return Err(format!(
            "{} already exists; pass --force to overwrite it",
            output.display()
        ));
    }
    let written = extract_archive_entry(archive, entry, output)
        .map_err(|error| format!("could not extract {:?}: {error}", entry.path))?;
    eprintln!(
        "fcompare: extracted {:?} → {} ({} bytes)",
        entry.path,
        output.display(),
        written
    );
    Ok(())
}

fn run_extract_all(
    archive: &Path,
    output_dir: &Path,
    limits: ArchiveExtractLimits,
) -> std::result::Result<(), String> {
    let outcome =
        extract_archive_all_with_limits(archive, output_dir, limits).map_err(|error| {
            format!(
                "could not extract all entries of {} into {}: {error}",
                archive.display(),
                output_dir.display()
            )
        })?;
    eprintln!(
        "fcompare: extracted {} files and {} folders ({} bytes) → {}",
        outcome.files,
        outcome.directories,
        outcome.bytes,
        output_dir.display()
    );
    Ok(())
}

fn run_extract_cover(input: &Path, output: &Path, force: bool) -> std::result::Result<(), String> {
    let info = inspect_mp3_file(input)
        .map_err(|error| format!("could not read {}: {error}", input.display()))?;
    let Some(bytes) = info.id3.picture_bytes.as_deref() else {
        return Err(format!(
            "{} has no embedded ID3 APIC/PIC cover",
            input.display()
        ));
    };
    if bytes.is_empty() {
        return Err(format!(
            "{} has an empty embedded ID3 cover",
            input.display()
        ));
    }
    let same_source = output == input
        || (output.exists()
            && std::fs::canonicalize(output).ok() == std::fs::canonicalize(input).ok());
    if same_source {
        return Err(
            "OUTPUT must differ from INPUT; refusing to overwrite the source MP3".to_owned(),
        );
    }
    if output.exists() && !force {
        return Err(format!(
            "{} already exists; pass --force to overwrite it",
            output.display()
        ));
    }
    std::fs::write(output, bytes)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    eprintln!(
        "fcompare: wrote embedded cover ({} bytes) → {}",
        bytes.len(),
        output.display()
    );
    Ok(())
}

fn run_patch(
    target: &Path,
    patch_path: &Path,
    output: Option<&Path>,
    in_place: bool,
    force: bool,
) -> std::result::Result<(), String> {
    let original = read_text(target)
        .map_err(|error| format!("could not read {}: {error}", target.display()))?;
    let patch = std::fs::read_to_string(patch_path)
        .map_err(|error| format!("could not read {}: {error}", patch_path.display()))?;
    let outcome = apply_unified_patch(&original, &patch).map_err(|error| {
        format!(
            "could not apply {} to {}: {error}",
            patch_path.display(),
            target.display()
        )
    })?;
    let stats = outcome.stats;
    let totals = format!(
        "{} hunk{}, +{} added, -{} removed, {} context line{}",
        stats.hunks,
        if stats.hunks == 1 { "" } else { "s" },
        stats.added_lines,
        stats.removed_lines,
        stats.context_lines,
        if stats.context_lines == 1 { "" } else { "s" }
    );

    if in_place {
        let backup =
            write_text_preserving_encoding_with_backup(target, &outcome.text, &backup_parent_dir())
                .map_err(|error| format!("could not patch {}: {error}", target.display()))?;
        eprintln!(
            "fcompare: patched {} in place ({totals}); safety copy: {}",
            target.display(),
            backup.backup_path.display()
        );
    } else if let Some(output) = output {
        if output == target {
            return Err(
                "--output must differ from TARGET; use --in-place to update the target".to_owned(),
            );
        }
        if output.exists() && !force {
            return Err(format!(
                "{} already exists; pass --force to overwrite it",
                output.display()
            ));
        }
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        std::fs::write(output, outcome.text.as_bytes())
            .map_err(|error| format!("could not write {}: {error}", output.display()))?;
        eprintln!(
            "fcompare: patched {} → {} ({totals})",
            target.display(),
            output.display()
        );
    } else {
        print!("{}", outcome.text);
        eprintln!("fcompare: patch applies cleanly ({totals}); patched text printed to stdout");
    }
    Ok(())
}

fn run_merge(
    base_path: &Path,
    left_path: &Path,
    right_path: &Path,
    output: Option<&Path>,
    force: bool,
) -> std::result::Result<bool, String> {
    let base = read_text(base_path)
        .map_err(|error| format!("could not read {}: {error}", base_path.display()))?;
    let left = read_text(left_path)
        .map_err(|error| format!("could not read {}: {error}", left_path.display()))?;
    let right = read_text(right_path)
        .map_err(|error| format!("could not read {}: {error}", right_path.display()))?;
    let result = merge::merge_three_way(&base, &left, &right);
    let clean = result.is_clean();
    let summary = if clean {
        "clean three-way merge".to_owned()
    } else if result.conflicts == 1 {
        "1 conflict remains".to_owned()
    } else {
        format!("{} conflicts remain", result.conflicts)
    };

    if let Some(output) = output {
        if output.exists() && !force {
            return Err(format!(
                "{} already exists; pass --force to overwrite it",
                output.display()
            ));
        }
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        std::fs::write(output, result.text.as_bytes())
            .map_err(|error| format!("could not write {}: {error}", output.display()))?;
        eprintln!(
            "fcompare: merged {} + {} against {} → {} ({summary})",
            left_path.display(),
            right_path.display(),
            base_path.display(),
            output.display()
        );
    } else {
        print!("{}", result.text);
        eprintln!("fcompare: {summary}; merged text printed to stdout");
    }
    Ok(clean)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Some(Command::VersionSort {
        versions,
        version_scheme,
        json,
    }) = &cli.command
    {
        let scheme = version_scheme.as_deref().unwrap_or(&cli.version_scheme);
        return match run_version_sort(versions, scheme, *json || cli.json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Merge {
        base,
        left,
        right,
        output,
        force,
    }) = &cli.command
    {
        return match run_merge(base, left, right, output.as_deref(), *force) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Patch {
        target,
        patch,
        output,
        in_place,
        force,
    }) = &cli.command
    {
        return match run_patch(target, patch, output.as_deref(), *in_place, *force) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Extract {
        archive,
        entry,
        output,
        force,
    }) = &cli.command
    {
        return match run_extract(archive, entry, output, *force) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::ExtractAll {
        archive,
        output_dir,
        max_entries,
        max_entry_bytes,
        max_total_bytes,
        max_compression_ratio,
    }) = &cli.command
    {
        let limits = ArchiveExtractLimits {
            max_entries: *max_entries,
            max_entry_bytes: *max_entry_bytes,
            max_total_bytes: *max_total_bytes,
            max_compression_ratio: *max_compression_ratio,
        };
        return match run_extract_all(archive, output_dir, limits) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::ExtractCover {
        input,
        output,
        force,
    }) = &cli.command
    {
        return match run_extract_cover(input, output, *force) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Sync {
        left,
        right,
        direction,
        apply,
        backup_dir,
    }) = &cli.command
    {
        return match run_sync(
            &cli,
            left,
            right,
            (*direction).into(),
            *apply,
            backup_dir.as_deref(),
        ) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Backups { backup_dir }) = &cli.command {
        return match run_backups(backup_dir.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::Restore {
        selector,
        backup_dir,
        apply,
    }) = &cli.command
    {
        return match run_restore(selector, backup_dir.as_deref(), *apply) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::TextBackups { backup_dir }) = &cli.command {
        return match run_text_backups(backup_dir.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::TextRestore {
        selector,
        backup_dir,
        apply,
    }) = &cli.command
    {
        return match run_text_restore(selector, backup_dir.as_deref(), *apply) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(Command::TextPrune {
        keep,
        backup_dir,
        apply,
    }) = &cli.command
    {
        return match run_text_prune(*keep, backup_dir.as_deref(), *apply) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fcompare: {message}");
                ExitCode::from(2)
            }
        };
    }
    match run(&cli) {
        Ok(outcome) => {
            if let Some(report_path) = &cli.report {
                let format = match parse_report_format(&cli) {
                    Ok(Some(format)) => format,
                    Ok(None) => ReportFormat::Text,
                    Err(error) => {
                        eprintln!("fcompare: {error}");
                        return ExitCode::from(2);
                    }
                };
                if let Err(error) = write_report(report_path, &outcome.report, format) {
                    eprintln!("fcompare: {error}");
                    return ExitCode::from(2);
                }
            }
            if let Some(patch_path) = &cli.patch_out {
                match &outcome.unified_diff {
                    Some(diff) => {
                        if let Err(error) = std::fs::write(patch_path, diff) {
                            eprintln!(
                                "fcompare: could not write {}: {error}",
                                patch_path.display()
                            );
                            return ExitCode::from(2);
                        }
                        eprintln!("fcompare: unified diff written to {}", patch_path.display());
                    }
                    None => {
                        eprintln!("fcompare: --patch-out is only available for text comparisons");
                        return ExitCode::from(2);
                    }
                }
            }
            if cli.json {
                match outcome.report.render(ReportFormat::Json) {
                    Ok(json) => println!("{json}"),
                    Err(error) => {
                        eprintln!("fcompare: {error}");
                        return ExitCode::from(2);
                    }
                }
            } else if let Some(diff) = outcome.unified_diff {
                if outcome.identical {
                    println!(
                        "Files are identical: {} and {}",
                        cli.left.as_deref().unwrap_or_default(),
                        cli.right.as_deref().unwrap_or_default()
                    );
                } else {
                    print!("{diff}");
                }
            } else {
                print!("{}", outcome.report.render_text());
                if cli.report.is_some() {
                    println!(
                        "\nReport written to {}",
                        cli.report.as_deref().unwrap_or(Path::new("")).display()
                    );
                }
            }
            if outcome.identical {
                ExitCode::from(0)
            } else {
                ExitCode::from(1)
            }
        }
        Err(error) => {
            eprintln!("fcompare: {error}");
            ExitCode::from(2)
        }
    }
}

#[allow(dead_code)]
fn unused_imports_guard() {
    let _ = compare_table_files;
    let _ = report_from_table;
    let _ = merge::merge_three_way;
}

fn render_version_sort(versions: &[String], version_scheme: &str, json: bool) -> Result<String> {
    let scheme = parse_scheme(version_scheme)?;
    let ranking = rank_versions(versions, scheme)?;
    let report = report_from_version_ranking(&ranking);
    report.render(if json {
        ReportFormat::Json
    } else {
        ReportFormat::Text
    })
}

fn run_version_sort(versions: &[String], version_scheme: &str, json: bool) -> Result<()> {
    let rendered = render_version_sort(versions, version_scheme, json)?;
    print!("{rendered}");
    if !rendered.ends_with('\n') {
        println!();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_lists_accept_spaces_and_reject_junk() {
        assert_eq!(parse_key_columns(" 0 , 2 ").unwrap(), vec![0, 2]);
        assert_eq!(
            parse_columns("0, 2,3", "--compare-columns").unwrap(),
            vec![0, 2, 3]
        );
        assert!(parse_columns("0,x", "--compare-columns").is_err());
        assert!(parse_columns(" , ", "--compare-columns").is_err());
    }

    #[test]
    fn version_sort_command_accepts_local_or_global_scheme_and_json() {
        let local = Cli::try_parse_from([
            "fcompare",
            "version-sort",
            "--version-scheme",
            "natural",
            "--json",
            "item10",
            "Item2",
            "item2",
        ])
        .expect("version-sort flags should parse");
        assert!(!local.json);
        assert_eq!(local.version_scheme, "auto");
        let Some(Command::VersionSort {
            versions,
            version_scheme,
            json,
        }) = local.command
        else {
            panic!("version-sort should parse into its command");
        };
        assert_eq!(versions, ["item10", "Item2", "item2"]);
        assert_eq!(version_scheme.as_deref(), Some("natural"));
        assert!(json);

        let global = Cli::try_parse_from([
            "fcompare",
            "--version-scheme",
            "semver",
            "--json",
            "version-sort",
            "1.0.0",
            "1.0.0-rc.1",
        ])
        .expect("global flags before version-sort should parse");
        assert_eq!(global.version_scheme, "semver");
        assert!(global.json);
        let Some(Command::VersionSort {
            versions,
            version_scheme,
            json,
        }) = global.command
        else {
            panic!("version-sort should parse into its command");
        };
        let effective_scheme = version_scheme.as_deref().unwrap_or(&global.version_scheme);
        assert_eq!(effective_scheme, "semver");
        assert!(json || global.json);
        assert_eq!(versions, ["1.0.0", "1.0.0-rc.1"]);
        assert!(Cli::try_parse_from(["fcompare", "version-sort"]).is_err());
    }

    #[test]
    fn image_offset_flags_parse_and_validate_bounds() {
        let default_cli = Cli::try_parse_from(["fcompare", "a.png", "b.png"]).unwrap();
        assert_eq!(default_cli.image_offset_x, 0);
        assert_eq!(default_cli.image_offset_y, 0);
        assert!(!default_cli.image_auto_align);
        assert_eq!(
            default_cli.image_offset_search_radius,
            fcompare_core::DEFAULT_OFFSET_SEARCH_RADIUS
        );
        assert!(default_cli.image_diff_out.is_none());
        assert!(run(&default_cli).is_err());
        let mut bad_offset = default_cli;
        bad_offset.image_offset_x = 3000;
        let err = run(&bad_offset)
            .map(|_| ())
            .expect_err("out of range offset should fail");
        assert!(err.to_string().contains("--image-offset-x"), "{err}");
        bad_offset.image_offset_x = 0;
        bad_offset.image_offset_search_radius = 200;
        let err = run(&bad_offset)
            .map(|_| ())
            .expect_err("out of range radius should fail");
        assert!(
            err.to_string().contains("--image-offset-search-radius"),
            "{err}"
        );
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "image",
            "--image-offset-x",
            "12",
            "--image-offset-y",
            "-5",
            "--image-auto-align",
            "--image-offset-search-radius",
            "40",
            "--image-diff-out",
            "out.png",
            "a.png",
            "b.png",
        ])
        .expect("image offset flags should parse, including negative values");
        assert_eq!((cli.image_offset_x, cli.image_offset_y), (12, -5));
        assert!(cli.image_auto_align);
        assert_eq!(cli.image_offset_search_radius, 40);
        assert_eq!(cli.image_diff_out.as_deref(), Some(Path::new("out.png")));
        assert!(cli.image_left_out.is_none() && cli.image_right_out.is_none());
        assert!(cli.image_format.is_none() && cli.image_crop.is_none());
    }

    #[test]
    fn image_export_left_right_crop_and_formats_work_end_to_end() {
        let dir = scratch_dir("image-export");
        let left_path = dir.join("left.png");
        let right_path = dir.join("right.png");
        let left_img = fcompare_core::RawImage::new(6, 4, vec![255; 6 * 4 * 4]);
        let mut right_bytes = vec![120_u8; 6 * 4 * 4];
        for i in (3..right_bytes.len()).step_by(4) {
            right_bytes[i] = 255;
        }
        std::fs::write(&left_path, left_img.to_png_bytes().unwrap()).unwrap();
        std::fs::write(
            &right_path,
            fcompare_core::RawImage::new(6, 4, right_bytes)
                .to_png_bytes()
                .unwrap(),
        )
        .unwrap();

        let jpg = dir.join("left.jpg");
        let bmp = dir.join("right.bmp");
        let webp = dir.join("diff.webp");
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "image",
            "--image-offset-x",
            "2",
            "--image-crop",
            "1,1,3,2",
            "--image-left-out",
            jpg.to_str().unwrap(),
            "--image-right-out",
            bmp.to_str().unwrap(),
            "--image-diff-out",
            webp.to_str().unwrap(),
            left_path.to_str().unwrap(),
            right_path.to_str().unwrap(),
        ])
        .unwrap();
        let outcome = run(&cli).expect("left/right/diff exports run");
        assert!(!outcome.identical);
        for (path, is_jpeg) in [(&jpg, true), (&bmp, false)] {
            let bytes = std::fs::read(path).unwrap();
            if is_jpeg {
                assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF], "JPEG magic");
                assert!(bytes.len() > 100);
            } else {
                assert_eq!(&bytes[..2], b"BM", "BMP magic");
                assert_eq!(
                    u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]),
                    3
                );
                assert_eq!(
                    u32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]),
                    2
                );
            }
        }
        let webp_bytes = std::fs::read(&webp).unwrap();
        assert_eq!(&webp_bytes[..4], b"RIFF", "WebP RIFF header");
        assert_eq!(&webp_bytes[8..12], b"WEBP", "WebP signature");

        // Unknown extension without --image-format fails cleanly and writes nothing partial.
        let unknown = dir.join("out.unknownext");
        let collided = dir.join("same.png");
        let mut bad = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "image",
            "--image-left-out",
            collided.to_str().unwrap(),
            "--image-diff-out",
            unknown.to_str().unwrap(),
            left_path.to_str().unwrap(),
            right_path.to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(&bad).is_err());
        assert!(!collided.exists(), "partial output must not be written");

        // Same target path collision and out-of-canvas crop also fail without overwriting inputs.
        bad.image_diff_out = Some(collided.clone());
        let err = run(&bad).map(|_| ()).unwrap_err().to_string();
        assert!(err.contains("different files"), "{err}");
        bad.image_diff_out = None;
        bad.image_crop = Some("4,0,5,2".to_owned());
        let err = run(&bad).map(|_| ()).unwrap_err().to_string();
        assert!(err.contains("exceeds the aligned canvas"), "{err}");
        bad.image_crop = None;
        bad.image_left_out = Some(left_path.clone());
        assert!(run(&bad).is_err());

        // Explicit --image-format webp works even with .bin extension; non-image mode rejects flags.
        let forced = dir.join("forced.bin");
        bad.image_left_out = Some(forced.clone());
        bad.image_format = Some("webp".to_owned());
        assert!(run(&bad).is_ok());
        assert_eq!(&std::fs::read(&forced).unwrap()[..4], b"RIFF");

        let t1 = dir.join("a.txt");
        let t2 = dir.join("b.txt");
        std::fs::write(&t1, "a\n").unwrap();
        std::fs::write(&t2, "b\n").unwrap();
        let text_cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "text",
            "--image-left-out",
            forced.to_str().unwrap(),
            t1.to_str().unwrap(),
            t2.to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(&text_cli).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn image_offset_alignment_and_diff_export_work_end_to_end() {
        let dir = scratch_dir("image-offset");
        let left_path = dir.join("left.png");
        let right_path = dir.join("right.png");
        let diff_path = dir.join("diff.png");
        let mut left_rgba = fcompare_core::RawImage::new(12, 12, vec![0; 12 * 12 * 4]);
        let mut right_rgba = vec![255_u8; 12 * 12 * 4];
        for i in (0..right_rgba.len()).step_by(4) {
            right_rgba[i] = 13;
            right_rgba[i + 1] = 201;
            right_rgba[i + 2] = 77;
        }
        for y in 0..12_u32 {
            for x in 0..12_u32 {
                let pixel = [
                    ((x * 19 + y * 23) % 250) as u8,
                    ((x * 41 + y * 11) % 250) as u8,
                    ((x * 7 + y * 53) % 250) as u8,
                    255,
                ];
                let index = ((y * 12 + x) * 4) as usize;
                left_rgba.rgba[index..index + 4].copy_from_slice(&pixel);
                let left_x = x as i32 + 3;
                let left_y = y as i32 - 2;
                if left_x >= 0 && left_y >= 0 && left_x < 12 && left_y < 12 {
                    let lx = left_x as usize;
                    let ly = left_y as usize;
                    right_rgba[index..index + 4].copy_from_slice(
                        &left_rgba.rgba[(ly * 12 + lx) * 4..(ly * 12 + lx + 1) * 4],
                    );
                }
            }
        }
        std::fs::write(&left_path, left_rgba.to_png_bytes().unwrap()).unwrap();
        std::fs::write(
            &right_path,
            fcompare_core::RawImage::new(12, 12, right_rgba)
                .to_png_bytes()
                .unwrap(),
        )
        .unwrap();
        let mut cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "image",
            "--image-diff-out",
            diff_path.to_str().unwrap(),
            left_path.to_str().unwrap(),
            right_path.to_str().unwrap(),
        ])
        .unwrap();
        let plain = run(&cli).expect("unshifted comparison runs");
        assert!(!plain.identical);
        assert!(
            plain
                .report
                .summary
                .iter()
                .any(|s| s.label == "Applied offset" && s.value == "(0, 0)")
        );
        cli.image_auto_align = true;
        cli.image_offset_search_radius = 6;
        let aligned = run(&cli).expect("auto-aligned comparison runs");
        assert!(
            aligned
                .report
                .summary
                .iter()
                .any(|s| s.label == "Applied offset" && s.value == "(3, -2)"),
            "{:?}",
            aligned.report.summary
        );
        assert!(
            aligned
                .report
                .summary
                .iter()
                .any(|s| s.label == "Offset alignment" && s.value == "auto (±6 px)")
        );
        cli.image_auto_align = false;
        cli.image_offset_x = 3;
        cli.image_offset_y = -2;
        let manual = run(&cli).expect("manual aligned comparison runs");
        assert!(
            manual
                .report
                .summary
                .iter()
                .any(|s| s.label == "Applied offset" && s.value == "(3, -2)")
        );
        let png = std::fs::read(&diff_path).expect("diff PNG exported");
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), 15);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), 14);
        for source in [&left_path, &right_path] {
            let original = std::fs::read(source).unwrap();
            cli.image_diff_out = Some(source.clone());
            assert!(run(&cli).is_err());
            assert_eq!(std::fs::read(source).unwrap(), original);
        }
        let t1 = dir.join("a.txt");
        let t2 = dir.join("b.txt");
        std::fs::write(&t1, "a\n").unwrap();
        std::fs::write(&t2, "b\n").unwrap();
        let mut text_cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "text",
            "--image-diff-out",
            diff_path.to_str().unwrap(),
            t1.to_str().unwrap(),
            t2.to_str().unwrap(),
        ])
        .unwrap();
        let err = run(&text_cli)
            .map(|_| ())
            .expect_err("text mode with --image-diff-out must fail");
        assert!(err.to_string().contains("--image-diff-out"), "{err}");
        text_cli.image_diff_out = None;
        assert!(!run(&text_cli).unwrap().identical);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn version_sort_render_is_stable_and_exposes_json_and_text_forms() {
        let versions = ["1.10.0", "1.2.0", "v1.2.0", "2.0.0-rc.1"]
            .map(String::from)
            .to_vec();
        let text = render_version_sort(&versions, "auto", false).unwrap();
        assert!(text.contains("Fcompare · Version ranking"));
        assert!(text.contains("1.2.0"));
        assert!(text.contains("1.10.0"));
        assert!(text.contains("2.0.0-rc.1"));
        assert!(text.find("1.2.0").unwrap() < text.find("1.10.0").unwrap());

        let json = render_version_sort(&versions, "auto", true).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "Fcompare · Version ranking");
        assert_eq!(value["summary"][0]["value"], "SemVer");
        assert_eq!(value["summary"][2]["value"], "3");
        assert_eq!(value["summary"][3]["value"], "1");
        let rows = value["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["cells"][0], "1");
        assert_eq!(rows[0]["cells"][1], "2");
        assert_eq!(rows[0]["cells"][2], "1.2.0");
        assert_eq!(rows[0]["cells"][4], "no");
        assert_eq!(rows[1]["cells"][0], "1");
        assert_eq!(rows[1]["cells"][1], "3");
        assert_eq!(rows[1]["cells"][2], "v1.2.0");
        assert_eq!(rows[1]["cells"][4], "yes");
        assert_eq!(rows[2]["cells"][0], "3");
        assert_eq!(rows[2]["cells"][2], "1.10.0");
        assert_eq!(rows[3]["cells"][0], "4");
        assert_eq!(rows[3]["cells"][2], "2.0.0-rc.1");

        let natural_versions = ["item10", "Item2", "file1", "FILE1", "item2"].map(String::from);
        let natural = render_version_sort(&natural_versions, "natural", false).unwrap();
        assert!(natural.contains("Natural"));
        assert!(natural.find("FILE1") < natural.find("item10"));
        let error = render_version_sort(&["1.0.0".into(), "1.0.0-".into()], "semver", false)
            .expect_err("invalid SemVer should fail")
            .to_string();
        assert!(error.contains("empty prerelease"), "{error}");
    }

    #[test]
    fn table_flags_parse_into_compare_columns_and_keep_empty_rows() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--compare-columns",
            "0,2",
            "--keep-empty-rows",
            "left.csv",
            "right.csv",
        ])
        .expect("table flags should parse");
        assert_eq!(cli.compare_columns.as_deref(), Some("0,2"));
        assert!(cli.keep_empty_rows);
    }

    #[test]
    fn ignore_columns_table_flag_parses_and_validates_column_syntax() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--compare-columns",
            "0,1,2",
            "--ignore-columns",
            "2, 1",
            "left.csv",
            "right.csv",
        ])
        .expect("ignore columns flag should parse");
        assert_eq!(cli.compare_columns.as_deref(), Some("0,1,2"));
        assert_eq!(cli.ignore_columns.as_deref(), Some("2, 1"));
        assert_eq!(
            parse_columns(cli.ignore_columns.as_deref().unwrap(), "--ignore-columns").unwrap(),
            vec![2, 1]
        );
        assert!(parse_columns("1,x", "--ignore-columns").is_err());
    }

    #[test]
    fn text_encoding_option_parses_known_names_and_rejects_unknown() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--text-encoding",
            "gbk",
            "left.txt",
            "right.txt",
        ])
        .expect("text encoding flag should parse");
        assert_eq!(cli.text_encoding.as_deref(), Some("gbk"));
        assert_eq!(
            parse_text_encoding("gbk").unwrap(),
            TextEncodingChoice::Gb18030
        );
        assert_eq!(
            parse_text_encoding("Shift_JIS").unwrap(),
            TextEncodingChoice::ShiftJis
        );
        assert!(parse_text_encoding("latin-9").is_err());
    }

    #[test]
    fn table_flags_default_to_all_columns_and_skip_empty_rows() {
        let cli = Cli::try_parse_from(["fcompare", "--mode", "table", "left.csv", "right.csv"])
            .expect("table defaults should parse");
        assert!(cli.compare_columns.is_none());
        assert!(cli.ignore_columns.is_none());
        assert!(!cli.keep_empty_rows);
        assert_eq!(cli.numeric_tolerance, 0.0);
        assert_eq!(cli.relative_numeric_tolerance, 0.0);
        assert!(!cli.parse_dates);
    }

    #[test]
    fn numeric_tolerance_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--numeric-tolerance",
            "0.005",
            "left.csv",
            "right.csv",
        ])
        .expect("numeric tolerance should parse");
        assert_eq!(cli.numeric_tolerance, 0.005);
    }

    #[test]
    fn numeric_tolerance_columns_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--numeric-tolerance",
            "0.01",
            "--numeric-tolerance-columns",
            "1,3",
            "left.csv",
            "right.csv",
        ])
        .expect("numeric tolerance columns should parse");
        assert_eq!(cli.numeric_tolerance_columns.as_deref(), Some("1,3"));
        assert_eq!(
            parse_columns(
                cli.numeric_tolerance_columns.as_deref().unwrap(),
                "--numeric-tolerance-columns"
            )
            .unwrap(),
            vec![1, 3]
        );
    }

    #[test]
    fn relative_numeric_tolerance_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--relative-numeric-tolerance",
            "0.01",
            "left.csv",
            "right.csv",
        ])
        .expect("relative numeric tolerance should parse");
        assert_eq!(cli.relative_numeric_tolerance, 0.01);
    }

    #[test]
    fn parse_dates_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--parse-dates",
            "left.csv",
            "right.csv",
        ])
        .expect("parse-dates should parse");
        assert!(cli.parse_dates);
    }

    #[test]
    fn align_columns_by_name_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--align-columns-by-name",
            "left.csv",
            "right.csv",
        ])
        .expect("align-columns-by-name should parse");
        assert!(cli.align_columns_by_name);
    }

    #[test]
    fn column_aliases_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--column-aliases",
            "id=UID, qty=quantity",
            "left.csv",
            "right.csv",
        ])
        .expect("column-aliases should parse");
        assert_eq!(cli.column_aliases.as_deref(), Some("id=UID, qty=quantity"));
    }

    #[test]
    fn numeric_tolerance_overrides_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--numeric-tolerance-overrides",
            "1=0.01, 3=0.5",
            "left.csv",
            "right.csv",
        ])
        .expect("numeric tolerance overrides should parse");
        assert_eq!(
            cli.numeric_tolerance_overrides.as_deref(),
            Some("1=0.01, 3=0.5")
        );
        assert_eq!(
            parse_tolerance_overrides(cli.numeric_tolerance_overrides.as_deref().unwrap()).unwrap(),
            vec![(1, 0.01), (3, 0.5)]
        );
    }

    #[test]
    fn numeric_tolerance_overrides_reject_invalid_specs() {
        for bad in [
            "1", "x=0.1", "1=nope", "1=-0.5", "1=NaN", "1=inf", "", " , ",
        ] {
            assert!(
                parse_tolerance_overrides(bad).is_err(),
                "expected {bad:?} to fail"
            );
        }
    }

    #[test]
    fn relative_numeric_tolerance_overrides_table_flag_parses() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "table",
            "--relative-numeric-tolerance-overrides",
            "1=0.01, 3=0.005",
            "left.csv",
            "right.csv",
        ])
        .expect("relative numeric tolerance overrides should parse");
        assert_eq!(
            cli.relative_numeric_tolerance_overrides.as_deref(),
            Some("1=0.01, 3=0.005")
        );
        assert_eq!(
            parse_relative_tolerance_overrides(
                cli.relative_numeric_tolerance_overrides.as_deref().unwrap()
            )
            .unwrap(),
            vec![(1, 0.01), (3, 0.005)]
        );
    }

    #[test]
    fn relative_numeric_tolerance_overrides_reject_invalid_specs() {
        for bad in [
            "1", "x=0.1", "1=nope", "1=-0.5", "1=NaN", "1=inf", "", " , ",
        ] {
            assert!(
                parse_relative_tolerance_overrides(bad).is_err(),
                "expected {bad:?} to fail"
            );
        }
    }

    #[test]
    fn auto_mode_recognizes_json_table_extensions() {
        for extension in ["json", "jsonl", "ndjson"] {
            assert!(matches!(
                resolve_mode(
                    ModeArg::Auto,
                    &format!("left.{extension}"),
                    &format!("right.{extension}")
                ),
                CompareMode::Table
            ));
        }
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fcompare-cli-{name}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("scratch folder should be created");
        dir
    }

    #[test]
    fn merge_command_parses_three_inputs_and_output() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "merge",
            "base.txt",
            "left.txt",
            "right.txt",
            "--output",
            "merged.txt",
            "--force",
        ])
        .expect("merge command should parse");
        match cli.command {
            Some(Command::Merge {
                base,
                left,
                right,
                output,
                force,
            }) => {
                assert_eq!(base, PathBuf::from("base.txt"));
                assert_eq!(left, PathBuf::from("left.txt"));
                assert_eq!(right, PathBuf::from("right.txt"));
                assert_eq!(output, Some(PathBuf::from("merged.txt")));
                assert!(force);
            }
            other => panic!("expected Merge command, got {other:?}"),
        }
    }

    #[test]
    fn merge_command_needs_all_three_files() {
        assert!(Cli::try_parse_from(["fcompare", "merge", "base.txt", "left.txt"]).is_err());
    }

    #[test]
    fn merge_cli_reports_clean_and_conflicted_results_and_guards_overwrite() {
        let dir = scratch_dir("merge");
        let base = dir.join("base.txt");
        let left = dir.join("left.txt");
        let right = dir.join("right.txt");
        let output = dir.join("out").join("merged.txt");
        std::fs::write(&base, "theme=light\nfont=Inter\n").unwrap();
        std::fs::write(&left, "theme=dark\nfont=Inter\n").unwrap();
        std::fs::write(&right, "theme=light\nfont=Inter\nshortcuts=true\n").unwrap();

        assert!(run_merge(&base, &left, &right, Some(&output), false).unwrap());
        let merged = std::fs::read_to_string(&output).unwrap();
        assert_eq!(merged, "theme=dark\nfont=Inter\nshortcuts=true\n");

        let error = run_merge(&base, &left, &right, Some(&output), false).unwrap_err();
        assert!(error.contains("already exists"), "{error}");
        assert!(run_merge(&base, &left, &right, Some(&output), true).unwrap());

        std::fs::write(&right, "theme=dim\nfont=Inter\n").unwrap();
        let conflict_output = dir.join("conflicted.txt");
        assert!(!run_merge(&base, &left, &right, Some(&conflict_output), false).unwrap());
        let conflicted = std::fs::read_to_string(&conflict_output).unwrap();
        assert!(conflicted.contains("<<<<<<< LEFT"), "{conflicted}");
        assert!(conflicted.contains(">>>>>>> RIGHT"), "{conflicted}");
    }

    #[test]
    fn sync_command_parses_direction_apply_backup_and_global_filters() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            "left",
            "right",
            "--direction",
            "both-ways",
            "--apply",
            "--backup-dir",
            "snapshots",
            "--exclude",
            "*.tmp",
            "--include",
            "*.rs",
            "--no-recursive",
        ])
        .expect("sync command and global folder filters should parse");
        assert_eq!(cli.exclude, ["*.tmp"]);
        assert_eq!(cli.include, ["*.rs"]);
        assert!(cli.no_recursive);
        match cli.command {
            Some(Command::Sync {
                left,
                right,
                direction,
                apply,
                backup_dir,
            }) => {
                assert_eq!(left, PathBuf::from("left"));
                assert_eq!(right, PathBuf::from("right"));
                assert_eq!(direction, SyncDirectionArg::BothWays);
                assert!(apply);
                assert_eq!(backup_dir, Some(PathBuf::from("snapshots")));
            }
            other => panic!("expected Sync command, got {other:?}"),
        }
    }

    #[test]
    fn sync_cli_dry_run_apply_backup_and_second_run() {
        let dir = scratch_dir("sync");
        let left = dir.join("left");
        let right = dir.join("right");
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(left.join("same.txt"), "same\n").unwrap();
        std::fs::write(right.join("same.txt"), "same\n").unwrap();
        std::fs::write(left.join("new.txt"), "new payload\n").unwrap();
        std::fs::write(right.join("obsolete.txt"), "old payload\n").unwrap();

        let cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
        ])
        .expect("sync command should parse");
        let direction = match &cli.command {
            Some(Command::Sync { direction, .. }) => (*direction).into(),
            other => panic!("expected Sync command, got {other:?}"),
        };
        assert_eq!(direction, SyncDirection::LeftToRight);
        let dry_ok = run_sync(&cli, &left, &right, direction, false, None).unwrap();
        assert!(
            !dry_ok,
            "a dry run with pending actions reports exit code 1"
        );
        assert!(right.join("obsolete.txt").is_file());
        assert!(!right.join("new.txt").exists());
        assert!(!backup_dir.exists());

        let apply_cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
            "--apply",
            "--backup-dir",
            backup_dir.to_str().unwrap(),
        ])
        .expect("sync apply command should parse");
        let direction = match &apply_cli.command {
            Some(Command::Sync { direction, .. }) => (*direction).into(),
            other => panic!("expected Sync command, got {other:?}"),
        };
        assert!(
            run_sync(
                &apply_cli,
                &left,
                &right,
                direction,
                true,
                Some(&backup_dir)
            )
            .unwrap()
        );
        assert_eq!(
            std::fs::read_to_string(right.join("new.txt")).unwrap(),
            "new payload\n"
        );
        assert_eq!(
            std::fs::read_to_string(right.join("same.txt")).unwrap(),
            "same\n"
        );
        assert!(!right.join("obsolete.txt").exists());
        let records = fcompare_core::list_sync_backup_records(&backup_dir);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].backup.entry_count, 2);
        assert_eq!(
            std::fs::read_to_string(records[0].backup.snapshot_dir.join("obsolete.txt")).unwrap(),
            "old payload\n"
        );
        assert!(records[0].backup.snapshot_dir.is_dir());

        let second = run_sync(
            &apply_cli,
            &left,
            &right,
            direction,
            true,
            Some(&backup_dir),
        );
        assert!(second.unwrap());
        assert_eq!(
            fcompare_core::list_sync_backup_records(&backup_dir).len(),
            1,
            "an already-synchronized pair takes no new snapshot"
        );
    }

    #[test]
    fn sync_cli_refuses_a_backup_folder_inside_the_target() {
        let dir = scratch_dir("sync-backup-inside");
        let left = dir.join("left");
        let right = dir.join("right");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(left.join("new.txt"), "payload").unwrap();
        let unsafe_backup = right.join("snapshots");
        let cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
            "--apply",
            "--backup-dir",
            unsafe_backup.to_str().unwrap(),
        ])
        .unwrap();
        let error = run_sync(
            &cli,
            &left,
            &right,
            SyncDirection::LeftToRight,
            true,
            Some(&unsafe_backup),
        )
        .unwrap_err();
        assert!(error.contains("must be outside"), "{error}");
        assert!(
            !unsafe_backup.exists(),
            "the invalid backup dir must not be created"
        );
        assert!(
            !right.join("new.txt").exists(),
            "no target write may happen"
        );
    }

    #[test]
    fn backups_and_restore_commands_parse_backup_dir_selector_and_apply() {
        let list = Cli::try_parse_from(["fcompare", "backups", "--backup-dir", "snapshots"])
            .expect("backups command should parse");
        match list.command {
            Some(Command::Backups { backup_dir }) => {
                assert_eq!(backup_dir.as_deref(), Some(Path::new("snapshots")));
            }
            other => panic!("expected Backups command, got {other:?}"),
        }
        let restore = Cli::try_parse_from([
            "fcompare",
            "restore",
            "group-123",
            "--backup-dir",
            "snapshots",
            "--apply",
        ])
        .expect("restore command should parse");
        match restore.command {
            Some(Command::Restore {
                selector,
                backup_dir,
                apply,
            }) => {
                assert_eq!(selector, "group-123");
                assert_eq!(backup_dir.as_deref(), Some(Path::new("snapshots")));
                assert!(apply);
            }
            other => panic!("expected Restore command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["fcompare", "restore"]).is_err());
    }

    #[test]
    fn restore_cli_previews_and_restores_by_group_and_snapshot_name() {
        let dir = scratch_dir("restore-cli");
        let left = dir.join("left");
        let right = dir.join("right");
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(left.join("new.txt"), "new payload\n").unwrap();
        std::fs::write(right.join("old.txt"), "old payload\n").unwrap();

        let cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
            "--apply",
            "--backup-dir",
            backup_dir.to_str().unwrap(),
        ])
        .expect("sync command should parse");
        let direction = match &cli.command {
            Some(Command::Sync { direction, .. }) => (*direction).into(),
            other => panic!("expected Sync command, got {other:?}"),
        };
        assert!(run_sync(&cli, &left, &right, direction, true, Some(&backup_dir)).unwrap());
        let records = fcompare_core::list_sync_backup_records(&backup_dir);
        assert_eq!(records.len(), 1);
        let group = records[0].group.clone();
        let snapshot_name = records[0]
            .backup
            .snapshot_dir
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            std::fs::read_to_string(right.join("new.txt")).unwrap(),
            "new payload\n"
        );
        assert!(!right.join("old.txt").exists());

        run_backups(Some(&backup_dir)).unwrap();
        run_restore(&group, Some(&backup_dir), false).unwrap();
        assert!(
            right.join("new.txt").exists() && !right.join("old.txt").exists(),
            "dry-run restore must not touch the target"
        );

        run_restore(&group, Some(&backup_dir), true).unwrap();
        assert!(!right.join("new.txt").exists());
        assert_eq!(
            std::fs::read_to_string(right.join("old.txt")).unwrap(),
            "old payload\n"
        );
        assert_eq!(
            fcompare_core::list_sync_backup_records(&backup_dir).len(),
            1
        );

        run_restore(&snapshot_name, Some(&backup_dir), true).unwrap();
        assert!(!right.join("new.txt").exists());
        assert_eq!(
            std::fs::read_to_string(right.join("old.txt")).unwrap(),
            "old payload\n"
        );
        let error = run_restore("no-such-restore-group", Some(&backup_dir), true).unwrap_err();
        assert!(error.contains("no saved restore point matches"), "{error}");
    }

    #[test]
    fn restore_cli_group_restores_both_snapshots_of_a_two_way_sync() {
        let dir = scratch_dir("restore-cli-both");
        let left = dir.join("left");
        let right = dir.join("right");
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(left.join("lonly.txt"), "left only\n").unwrap();
        std::fs::write(right.join("ronly.txt"), "right only\n").unwrap();

        let cli = Cli::try_parse_from([
            "fcompare",
            "sync",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
            "--direction",
            "both-ways",
            "--apply",
            "--backup-dir",
            backup_dir.to_str().unwrap(),
        ])
        .unwrap();
        let direction = match &cli.command {
            Some(Command::Sync { direction, .. }) => (*direction).into(),
            other => panic!("expected Sync command, got {other:?}"),
        };
        assert!(run_sync(&cli, &left, &right, direction, true, Some(&backup_dir)).unwrap());
        let records = fcompare_core::list_sync_backup_records(&backup_dir);
        assert_eq!(
            records.len(),
            2,
            "a two-way sync makes one snapshot per root"
        );
        assert_eq!(records[0].group, records[1].group);
        let group = records[0].group.clone();
        assert!(left.join("ronly.txt").exists() && right.join("lonly.txt").exists());

        run_restore(&group, Some(&backup_dir), true).unwrap();
        assert!(left.join("lonly.txt").exists());
        assert!(!left.join("ronly.txt").exists());
        assert!(right.join("ronly.txt").exists());
        assert!(!right.join("lonly.txt").exists());
        assert_eq!(
            fcompare_core::list_sync_backup_records(&backup_dir).len(),
            2
        );
    }

    #[test]
    fn text_backup_commands_parse_backup_dir_selector_and_apply() {
        let list = Cli::try_parse_from(["fcompare", "text-backups", "--backup-dir", "snapshots"])
            .expect("text-backups command should parse");
        match list.command {
            Some(Command::TextBackups { backup_dir }) => {
                assert_eq!(backup_dir.as_deref(), Some(Path::new("snapshots")));
            }
            other => panic!("expected TextBackups command, got {other:?}"),
        }
        let restore = Cli::try_parse_from([
            "fcompare",
            "text-restore",
            "2",
            "--backup-dir",
            "snapshots",
            "--apply",
        ])
        .expect("text-restore command should parse");
        match restore.command {
            Some(Command::TextRestore {
                selector,
                backup_dir,
                apply,
            }) => {
                assert_eq!(selector, "2");
                assert_eq!(backup_dir.as_deref(), Some(Path::new("snapshots")));
                assert!(apply);
            }
            other => panic!("expected TextRestore command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["fcompare", "text-restore"]).is_err());
    }

    #[test]
    fn text_restore_cli_previews_and_restores_by_index_and_backup_name() {
        let dir = scratch_dir("text-restore-cli");
        let backup_dir = dir.join("backups");
        let target = dir.join("note.txt");
        std::fs::write(&target, "original\n").unwrap();
        let backup =
            write_text_preserving_encoding_with_backup(&target, "edited\n", &backup_dir).unwrap();
        let backup_name = backup
            .backup_path
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "edited\n");

        run_text_backups(Some(&backup_dir)).unwrap();
        run_text_restore("1", Some(&backup_dir), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "edited\n",
            "dry-run text restore must not touch the target"
        );

        run_text_restore(&backup_name, Some(&backup_dir), true).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original\n");
        assert_eq!(list_text_backup_records(&backup_dir).len(), 1);

        let error = run_text_restore("no-such-text-backup", Some(&backup_dir), true).unwrap_err();
        assert!(
            error.contains("no saved text restore point matches"),
            "{error}"
        );
        let error = run_text_restore("99", Some(&backup_dir), true).unwrap_err();
        assert!(error.contains("out of range"), "{error}");
    }

    #[test]
    fn text_prune_cli_keeps_newest_dry_run_is_read_only_and_rejects_zero() {
        let dir = scratch_dir("text-prune-cli");
        let backup_dir = dir.join("backups");
        let target = dir.join("note.txt");
        std::fs::write(&target, "original\n").unwrap();
        for next in ["first edit\n", "second edit\n", "third edit\n"] {
            std::thread::sleep(std::time::Duration::from_millis(5));
            write_text_preserving_encoding_with_backup(&target, next, &backup_dir).unwrap();
        }
        assert_eq!(list_text_backup_records(&backup_dir).len(), 3);

        let expected_backup_dir = backup_dir.clone();
        let cli = Cli::try_parse_from([
            "fcompare",
            "text-prune",
            "--keep",
            "1",
            "--backup-dir",
            backup_dir.to_str().unwrap(),
            "--apply",
        ])
        .expect("text-prune command should parse");
        match cli.command {
            Some(Command::TextPrune {
                keep,
                backup_dir,
                apply,
            }) => {
                assert_eq!(keep, 1);
                assert_eq!(backup_dir.as_deref(), Some(expected_backup_dir.as_path()));
                assert!(apply);
            }
            other => panic!("expected TextPrune command, got {other:?}"),
        }

        run_text_prune(1, Some(&backup_dir), false).unwrap();
        assert_eq!(
            list_text_backup_records(&backup_dir).len(),
            3,
            "dry-run text prune must not delete anything"
        );
        assert!(
            run_text_prune(0, Some(&backup_dir), true)
                .unwrap_err()
                .contains("--keep must be at least 1")
        );
        run_text_prune(1, Some(&backup_dir), true).unwrap();
        assert_eq!(list_text_backup_records(&backup_dir).len(), 1);
    }

    #[test]
    fn ignore_line_regex_option_is_repeatable_and_validated() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--ignore-line-regex",
            r"^Generated \d+$",
            "--ignore-line-regex",
            r"timestamp=\d+",
            "left.txt",
            "right.txt",
        ])
        .expect("ignore-line-regex should be repeatable");
        assert_eq!(cli.ignore_line_regexes.len(), 2);
        assert_eq!(
            text_options(&cli).ignore_line_regexes,
            cli.ignore_line_regexes
        );
        let error = validate_ignore_line_regexes(&["(".to_owned()]).unwrap_err();
        assert!(error.contains("invalid ignore line regex"), "{error}");
    }

    #[test]
    fn align_anchor_flag_parses_repeated_and_comma_separated_values() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "text",
            "--align-anchor",
            "10:12",
            "--align-anchor",
            "25:30,40:45",
            "left.txt",
            "right.txt",
        ])
        .expect("align-anchor should be repeatable");
        assert_eq!(cli.align_anchors.len(), 2);
        assert_eq!(
            text_options(&cli).alignment_anchors,
            vec![(9, 11), (24, 29), (39, 44)]
        );
    }

    #[test]
    fn folder_text_encoding_option_is_forwarded_to_folder_options() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "folder",
            "--text-encoding",
            "utf-16le",
            "left",
            "right",
        ])
        .expect("folder text encoding should parse");
        let options = folder_options(&cli).unwrap();
        assert_eq!(options.text_encoding, TextEncodingChoice::Utf16Le);
    }

    #[test]
    fn folder_text_encoding_rules_are_parsed_and_forwarded() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "folder",
            "--text-encoding-rule",
            "legacy/*.txt=utf-16le",
            "--text-encoding-rule",
            "*.gbk=gb18030;*.utf8=utf-8",
            "left",
            "right",
        ])
        .expect("folder text encoding rules should parse");
        let options = folder_options(&cli).unwrap();
        assert_eq!(options.text_encoding_rules.len(), 3);
        assert_eq!(options.text_encoding_rules[0].pattern, "legacy/*.txt");
        assert_eq!(
            options.text_encoding_rules[0].encoding,
            TextEncodingChoice::Utf16Le
        );
        assert_eq!(
            options.text_encoding_rules[1].encoding,
            TextEncodingChoice::Gb18030
        );
        assert_eq!(
            options.text_encoding_rules[2].encoding,
            TextEncodingChoice::Utf8
        );
    }

    #[test]
    fn folder_encoding_rule_is_rejected_outside_folder_mode() {
        let cli = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "text",
            "--text-encoding-rule",
            "*.txt=gb18030",
            "left.txt",
            "right.txt",
        ])
        .unwrap();
        let error = match run(&cli) {
            Ok(_) => panic!("encoding rule outside folder mode should be rejected"),
            Err(error) => error.to_string(),
        };
        assert!(
            error.contains("--text-encoding-rule is only valid for folder comparisons and sync"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn folder_encoding_rule_changes_cli_comparison_result() {
        let dir = scratch_dir("encoding-rule-cli");
        let left = dir.join("left");
        let right = dir.join("right");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(left.join("note.u16"), [b'A', 0, b'B', 0]).unwrap();
        std::fs::write(right.join("note.u16"), [0xFF, 0xFE, b'A', 0, b'B', 0]).unwrap();

        let plain = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "folder",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
        ])
        .unwrap();
        assert!(!run(&plain).unwrap().identical);

        let with_rule = Cli::try_parse_from([
            "fcompare",
            "--mode",
            "folder",
            "--text-encoding-rule",
            "*.u16=utf-16le",
            left.to_str().unwrap(),
            right.to_str().unwrap(),
        ])
        .unwrap();
        let outcome = run(&with_rule).unwrap();
        assert!(outcome.identical);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_cover_writes_exact_raw_bytes_and_respects_force_and_source_guard() {
        let dir = scratch_dir("extract-cover");
        let input = dir.join("cover.mp3");
        let output = dir.join("cover.png");
        let cover = b"\x89PNG\r\n\x1a\nraw-cover-bytes";

        let mut payload = vec![3_u8];
        payload.extend_from_slice(b"image/png\x00");
        payload.push(3);
        payload.extend_from_slice(b"front\x00");
        payload.extend_from_slice(cover);
        let mut body = b"APIC".to_vec();
        body.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        body.extend_from_slice(&[0, 0]);
        body.extend_from_slice(&payload);
        let mut file = vec![b'I', b'D', b'3', 3, 0, 0];
        file.extend_from_slice(&[
            ((body.len() >> 21) & 0x7F) as u8,
            ((body.len() >> 14) & 0x7F) as u8,
            ((body.len() >> 7) & 0x7F) as u8,
            (body.len() & 0x7F) as u8,
        ]);
        file.extend_from_slice(&body);
        let mut audio_frame = vec![0_u8; 417];
        audio_frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        file.extend_from_slice(&audio_frame);
        std::fs::write(&input, &file).unwrap();

        let cli = Cli::try_parse_from([
            "fcompare",
            "extract-cover",
            input.to_str().unwrap(),
            output.to_str().unwrap(),
            "--force",
        ])
        .expect("extract-cover should parse");
        match cli.command {
            Some(Command::ExtractCover {
                input: parsed_input,
                output: parsed_output,
                force,
            }) => {
                assert_eq!(parsed_input, input);
                assert_eq!(parsed_output, output);
                assert!(force);
            }
            other => panic!("expected ExtractCover command, got {other:?}"),
        }

        run_extract_cover(&input, &output, false).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), cover);
        assert!(
            run_extract_cover(&input, &output, false)
                .unwrap_err()
                .contains("already exists")
        );
        std::fs::write(&output, b"old").unwrap();
        run_extract_cover(&input, &output, true).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), cover);
        assert!(
            run_extract_cover(&input, &input, true)
                .unwrap_err()
                .contains("OUTPUT must differ from INPUT")
        );

        let audio_only = dir.join("audio-only.mp3");
        std::fs::write(&audio_only, &audio_frame).unwrap();
        let error = run_extract_cover(&audio_only, &dir.join("none.png"), false).unwrap_err();
        assert!(
            error.contains("has no embedded ID3 APIC/PIC cover"),
            "{error}"
        );
    }

    fn test_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFF_u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        crc ^ 0xFFFF_FFFF
    }

    /// Builds a minimal stored (uncompressed) ZIP archive for CLI extraction tests.
    fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            let name = name.as_bytes();
            let crc = test_crc32(data);
            out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
            out.extend_from_slice(&20_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(data);

            central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let central_offset = out.len() as u32;
        let central_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&central_size.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out
    }

    #[test]
    fn extract_all_command_forwards_limits_and_refuses_unsafe_archives() {
        let dir = scratch_dir("extract-all-limits");
        let archive = dir.join("ok.zip");
        std::fs::write(
            &archive,
            stored_zip(&[("a.txt", b"hello"), ("b.txt", b"world")]),
        )
        .unwrap();
        let archive_text = archive.to_str().unwrap();
        let output = dir.join("out");
        let output_text = output.to_str().unwrap();

        let cli = Cli::try_parse_from(["fcompare", "extract-all", archive_text, output_text])
            .expect("extract-all with defaults should parse");
        match cli.command {
            Some(Command::ExtractAll {
                max_entries,
                max_entry_bytes,
                max_total_bytes,
                max_compression_ratio,
                ..
            }) => {
                assert_eq!(max_entries, ARCHIVE_DEFAULT_MAX_ENTRIES);
                assert_eq!(max_entry_bytes, ARCHIVE_DEFAULT_MAX_ENTRY_BYTES);
                assert_eq!(max_total_bytes, ARCHIVE_DEFAULT_MAX_TOTAL_BYTES);
                assert_eq!(max_compression_ratio, ARCHIVE_DEFAULT_MAX_COMPRESSION_RATIO);
            }
            other => panic!("expected ExtractAll command, got {other:?}"),
        }
        run_extract_all(&archive, &output, ArchiveExtractLimits::default()).unwrap();
        assert_eq!(std::fs::read(output.join("a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(output.join("b.txt")).unwrap(), b"world");
        std::fs::remove_dir_all(&output).unwrap();

        let cli = Cli::try_parse_from([
            "fcompare",
            "extract-all",
            archive_text,
            output_text,
            "--max-entries",
            "1",
            "--max-entry-bytes",
            "8",
            "--max-total-bytes",
            "12",
            "--max-compression-ratio",
            "0",
        ])
        .expect("custom limits should parse");
        let limits = match cli.command {
            Some(Command::ExtractAll {
                max_entries,
                max_entry_bytes,
                max_total_bytes,
                max_compression_ratio,
                ..
            }) => {
                assert_eq!(max_entries, 1);
                assert_eq!(max_entry_bytes, 8);
                assert_eq!(max_total_bytes, 12);
                assert_eq!(max_compression_ratio, 0);
                ArchiveExtractLimits {
                    max_entries,
                    max_entry_bytes,
                    max_total_bytes,
                    max_compression_ratio,
                }
            }
            other => panic!("expected ExtractAll command, got {other:?}"),
        };
        let error = run_extract_all(&archive, &output, limits).unwrap_err();
        assert!(error.contains("extraction limit of 1 entries"), "{error}");
        assert!(!output.exists());

        let entry_limits = ArchiveExtractLimits {
            max_entry_bytes: 4,
            ..ArchiveExtractLimits::default()
        };
        let error = run_extract_all(&archive, &output, entry_limits).unwrap_err();
        assert!(error.contains("per-entry limit of 4 bytes"), "{error}");
        assert!(!output.exists());

        let unsafe_archive = dir.join("unsafe.zip");
        std::fs::write(&unsafe_archive, stored_zip(&[("../escape.txt", b"no")])).unwrap();
        let error =
            run_extract_all(&unsafe_archive, &output, ArchiveExtractLimits::default()).unwrap_err();
        assert!(error.contains("unsafe path"), "{error}");
        assert!(!output.exists());
        assert!(!dir.join("escape.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
