use std::path::Path;
use std::process::ExitCode;

use fcompare_core::{
    ArchiveExtractLimits, ReportFormat, Result, rank_versions, report_from_version_ranking,
    write_report,
};

use crate::backup::{run_backups, run_restore, run_text_backups, run_text_prune, run_text_restore};
use crate::commands::{run_extract, run_extract_all, run_extract_cover, run_merge, run_patch};
use crate::compare::run;
use crate::options::{parse_report_format, parse_scheme};
use crate::sync_command::run_sync;
use crate::{Cli, Command};

pub(crate) fn run_cli(cli: Cli) -> ExitCode {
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

pub(crate) fn render_version_sort(
    versions: &[String],
    version_scheme: &str,
    json: bool,
) -> Result<String> {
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
