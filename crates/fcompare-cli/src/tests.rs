use super::*;
use crate::backup::{run_backups, run_restore, run_text_backups, run_text_prune, run_text_restore};
use crate::commands::{run_extract_all, run_extract_cover, run_merge};
use crate::compare::run;
use crate::dispatch::render_version_sort;
use crate::options::{
    parse_columns, parse_key_columns, parse_relative_tolerance_overrides,
    parse_tolerance_overrides, resolve_mode, text_options,
};
use crate::sync_command::{folder_options, parse_text_encoding, run_sync};
use fcompare_core::ArchiveExtractLimits;
use fcompare_core::list_text_backup_records;
use fcompare_core::validate_ignore_line_regexes;
use fcompare_core::write_text_preserving_encoding_with_backup;
use fcompare_core::{CompareMode, SyncDirection, TextEncodingChoice};
use std::path::Path;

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
                right_rgba[index..index + 4]
                    .copy_from_slice(&left_rgba.rgba[(ly * 12 + lx) * 4..(ly * 12 + lx + 1) * 4]);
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
