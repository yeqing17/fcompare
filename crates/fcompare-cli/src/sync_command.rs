use std::path::Path;

use fcompare_core::{
    Error, FolderOptions, Result, SyncDirection, TextEncodingChoice, apply_sync_with_backups,
    compare_folders, plan_sync,
};

use crate::Cli;
use crate::backup::{backup_parent_dir, path_for_creation};

pub(crate) fn parse_text_encoding(value: &str) -> Result<TextEncodingChoice> {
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

pub(crate) fn folder_options(cli: &Cli) -> Result<FolderOptions> {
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

/// `Ok(true)` means the requested sync finished cleanly with no manual-review
/// items and no errors. `Ok(false)` maps to exit code 1 (differences remain).
pub(crate) fn run_sync(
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
