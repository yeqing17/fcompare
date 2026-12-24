use std::path::{Path, PathBuf};

use fcompare_core::{
    SyncBackupRecord, TextBackupRecord, list_sync_backup_records, list_text_backup_records,
    prune_text_backups, restore_sync_backups, restore_text_backup, text_backup_prune_candidates,
};

pub(crate) fn backup_parent_dir() -> PathBuf {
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
pub(crate) fn path_for_creation(path: &Path) -> std::result::Result<PathBuf, String> {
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

fn backup_parent_for_cli(backup_dir: Option<&Path>) -> PathBuf {
    backup_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(backup_parent_dir)
}

pub(crate) fn run_backups(backup_dir: Option<&Path>) -> std::result::Result<(), String> {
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

pub(crate) fn run_restore(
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

pub(crate) fn run_text_backups(backup_dir: Option<&Path>) -> std::result::Result<(), String> {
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

pub(crate) fn run_text_restore(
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

pub(crate) fn run_text_prune(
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
