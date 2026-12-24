use std::path::Path;

use fcompare_core::mp3::inspect_mp3_file;
use fcompare_core::{
    ArchiveExtractLimits, apply_unified_patch, extract_archive_all_with_limits,
    extract_archive_entry, list_archive, merge, read_text,
    write_text_preserving_encoding_with_backup,
};

use crate::backup::backup_parent_dir;

pub(crate) fn run_extract(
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

pub(crate) fn run_extract_all(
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

pub(crate) fn run_extract_cover(
    input: &Path,
    output: &Path,
    force: bool,
) -> std::result::Result<(), String> {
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

pub(crate) fn run_patch(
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

pub(crate) fn run_merge(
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
