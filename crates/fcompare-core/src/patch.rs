//! Safe, strict application of single-file unified diffs.
//!
//! This is the counterpart to [`crate::unified_diff`]. It deliberately accepts
//! only patches whose context matches the target exactly: no fuzzy matching or
//! line offsets are guessed. The result is returned as text; callers decide
//! whether and how to write it (the desktop app previews it and keeps a safety
//! copy before replacing a file).

use crate::{Error, Result};

/// Line counts for one successfully applied patch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchStats {
    pub hunks: usize,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub context_lines: usize,
}

/// The patched text plus a small summary of what was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchOutcome {
    pub text: String,
    pub stats: PatchStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HunkLineKind {
    Context,
    Remove,
    Add,
}

#[derive(Clone, Debug)]
struct HunkLine {
    kind: HunkLineKind,
    content: String,
    eol: String,
    no_newline: bool,
}

#[derive(Clone, Debug)]
struct Hunk {
    old_start: usize,
    old_len: usize,
    _new_start: usize,
    new_len: usize,
    lines: Vec<HunkLine>,
}

#[derive(Clone, Debug)]
struct TextLine {
    content: String,
    eol: String,
}

fn split_ending(raw: &str) -> (&str, &str) {
    if let Some(content) = raw.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = raw.strip_suffix('\n') {
        (content, "\n")
    } else {
        (raw, "")
    }
}

fn target_lines(text: &str) -> Vec<TextLine> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(position) = rest.find('\n') {
        let raw = &rest[..=position];
        rest = &rest[position + 1..];
        let (content, eol) = split_ending(raw);
        lines.push(TextLine {
            content: content.to_owned(),
            eol: eol.to_owned(),
        });
    }
    if !rest.is_empty() {
        lines.push(TextLine {
            content: rest.to_owned(),
            eol: String::new(),
        });
    }
    lines
}

fn parse_range(value: &str) -> Result<(usize, usize)> {
    let (start, length) = match value.split_once(',') {
        Some((start, length)) => (start, length),
        None => (value, "1"),
    };
    let start = start
        .parse::<usize>()
        .map_err(|_| Error::message(format!("invalid hunk range start {start:?}")))?;
    let length = length
        .parse::<usize>()
        .map_err(|_| Error::message(format!("invalid hunk range length {length:?}")))?;
    Ok((start, length))
}

fn parse_header(raw: &str) -> Result<(usize, usize, usize, usize)> {
    let header = raw.trim_end_matches(['\r', '\n']);
    let rest = header.strip_prefix("@@ -").ok_or_else(|| {
        Error::message(format!(
            "expected a unified diff hunk header, got {header:?}"
        ))
    })?;
    let (ranges, _) = rest
        .split_once(" @@")
        .ok_or_else(|| Error::message(format!("unterminated hunk header {header:?}")))?;
    let (old, new) = ranges.split_once(' ').ok_or_else(|| {
        Error::message(format!("hunk header is missing the new range {header:?}"))
    })?;
    let (old_start, old_len) = parse_range(old)?;
    let new = new
        .strip_prefix('+')
        .ok_or_else(|| Error::message(format!("new hunk range must start with '+': {header:?}")))?;
    let (new_start, new_len) = parse_range(new)?;
    Ok((old_start, old_len, new_start, new_len))
}

fn parse_hunks(patch: &str) -> Result<Vec<Hunk>> {
    let lines: Vec<&str> = patch.split_inclusive('\n').collect();
    let mut hunks = Vec::new();
    let mut index = 0usize;

    while index < lines.len() {
        let raw = lines[index];
        if !raw.starts_with("@@ -") {
            index += 1;
            continue;
        }
        let (old_start, old_len, new_start, new_len) = parse_header(raw)?;
        index += 1;
        let mut body = Vec::new();
        while index < lines.len() && !lines[index].starts_with("@@ -") {
            let line = lines[index];
            index += 1;
            if line.starts_with('\\') {
                let previous = body.last_mut().ok_or_else(|| {
                    Error::message("a 'No newline at end of file' marker has no preceding line")
                })?;
                let previous: &mut HunkLine = previous;
                previous.no_newline = true;
                continue;
            }
            let Some(prefix) = line.as_bytes().first().copied() else {
                return Err(Error::message("empty line inside a unified diff hunk"));
            };
            let kind = match prefix {
                b' ' => HunkLineKind::Context,
                b'-' => HunkLineKind::Remove,
                b'+' => HunkLineKind::Add,
                _ => {
                    return Err(Error::message(format!(
                        "invalid unified diff line inside hunk: {:?}",
                        line.trim_end_matches(['\r', '\n'])
                    )));
                }
            };
            let (content, eol) = split_ending(&line[1..]);
            body.push(HunkLine {
                kind,
                content: content.to_owned(),
                eol: eol.to_owned(),
                no_newline: false,
            });
        }
        hunks.push(Hunk {
            old_start,
            old_len,
            _new_start: new_start,
            new_len,
            lines: body,
        });
    }
    Ok(hunks)
}

fn verify_line(actual: &TextLine, expected: &HunkLine, hunk: usize, line: usize) -> Result<()> {
    if actual.content != expected.content {
        return Err(Error::message(format!(
            "patch hunk {hunk}: context mismatch at old line {line}; expected {:?}, found {:?}",
            expected.content, actual.content
        )));
    }
    if actual.eol.is_empty() != expected.no_newline {
        return Err(Error::message(format!(
            "patch hunk {hunk}: end-of-file newline mismatch at old line {line}"
        )));
    }
    Ok(())
}

/// Apply a single-file unified diff to `target` text.
///
/// The function verifies the hunk headers, the exact context and the expected
/// line counts before returning the complete result. It performs no fuzzy
/// matching and never for itself writes to disk. An empty patch returns the
/// original text unchanged.
pub fn apply_unified_patch(target: &str, patch: &str) -> Result<PatchOutcome> {
    let hunks = parse_hunks(patch)?;
    if hunks.is_empty() {
        if patch.trim().is_empty() {
            return Ok(PatchOutcome {
                text: target.to_owned(),
                stats: PatchStats::default(),
            });
        }
        return Err(Error::message(
            "the patch contains no unified diff hunks (file headers alone are not enough)",
        ));
    }

    let original = target_lines(target);
    let mut result: Vec<TextLine> = Vec::with_capacity(original.len());
    let mut cursor = 0usize;
    let mut stats = PatchStats {
        hunks: hunks.len(),
        ..PatchStats::default()
    };

    for (hunk_index, hunk) in hunks.iter().enumerate() {
        let label = hunk_index + 1;
        let old_count = hunk
            .lines
            .iter()
            .filter(|line| line.kind != HunkLineKind::Add)
            .count();
        let new_count = hunk
            .lines
            .iter()
            .filter(|line| line.kind != HunkLineKind::Remove)
            .count();
        if old_count != hunk.old_len || new_count != hunk.new_len {
            return Err(Error::message(format!(
                "patch hunk {label}: header declares -{}, +{} lines but the body has -{old_count}, +{new_count}",
                hunk.old_len, hunk.new_len
            )));
        }

        let old_index = if hunk.old_len == 0 {
            hunk.old_start
        } else {
            hunk.old_start.saturating_sub(1)
        };
        if old_index < cursor {
            return Err(Error::message(format!(
                "patch hunk {label}: hunks overlap or are out of order (old line {old_index} is before {})",
                cursor + 1
            )));
        }
        if old_index > original.len() {
            return Err(Error::message(format!(
                "patch hunk {label}: old line {old_index} is past the end of the target ({} lines)",
                original.len()
            )));
        }
        result.extend(original[cursor..old_index].iter().cloned());
        cursor = old_index;

        for line in &hunk.lines {
            match line.kind {
                HunkLineKind::Context => {
                    let actual = original.get(cursor).ok_or_else(|| {
                        Error::message(format!(
                            "patch hunk {label}: context runs past the end of the target"
                        ))
                    })?;
                    verify_line(actual, line, label, cursor + 1)?;
                    result.push(actual.clone());
                    cursor += 1;
                    stats.context_lines += 1;
                }
                HunkLineKind::Remove => {
                    let actual = original.get(cursor).ok_or_else(|| {
                        Error::message(format!(
                            "patch hunk {label}: removed line runs past the end of the target"
                        ))
                    })?;
                    verify_line(actual, line, label, cursor + 1)?;
                    cursor += 1;
                    stats.removed_lines += 1;
                }
                HunkLineKind::Add => {
                    let eol = if line.no_newline {
                        ""
                    } else {
                        line.eol.as_str()
                    };
                    result.push(TextLine {
                        content: line.content.clone(),
                        eol: eol.to_owned(),
                    });
                    stats.added_lines += 1;
                }
            }
        }

        if cursor != old_index + hunk.old_len {
            return Err(Error::message(format!(
                "patch hunk {label}: consumed the wrong number of old lines"
            )));
        }
    }

    result.extend(original[cursor..].iter().cloned());
    let text: String = result
        .iter()
        .map(|line| format!("{}{}", line.content, line.eol))
        .collect();
    Ok(PatchOutcome { text, stats })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::unified_diff;

    #[test]
    fn exported_patch_round_trips_a_replacement() {
        let old = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
        let new = "alpha\nBETA\ngamma\ndelta\nEPSILON\n";
        let patch = unified_diff(old, new, "old.txt", "new.txt", 3);
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
        assert_eq!(
            outcome.stats,
            PatchStats {
                hunks: 1,
                added_lines: 2,
                removed_lines: 2,
                context_lines: 3
            }
        );
    }

    #[test]
    fn exported_patch_applies_additions_and_deletions() {
        let old = "keep one\nremove me\nkeep two\nkeep three\n";
        let new = "keep one\nkeep two\ninserted\nkeep three\n";
        let patch = unified_diff(old, new, "old", "new", 3);
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
        assert_eq!(outcome.stats.added_lines, 1);
        assert_eq!(outcome.stats.removed_lines, 1);
    }

    #[test]
    fn multiple_hunks_apply_in_order_with_context_radius_one() {
        let old = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";
        let new = "one\nTWO\nthree\nfour\nfive\nsix\nseven\nEIGHT\nnine\n";
        let patch = unified_diff(old, new, "old", "new", 1);
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
        assert_eq!(outcome.stats.hunks, 2);
        assert_eq!(outcome.stats.added_lines, 2);
        assert_eq!(outcome.stats.removed_lines, 2);
    }

    #[test]
    fn missing_final_newline_is_applied_and_preserved() {
        let old = "one\ntwo\nthree";
        let new = "one\nTWO\nthree";
        let patch = unified_diff(old, new, "old", "new", 3);
        assert!(patch.contains("\\ No newline at end of file"));
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
    }

    #[test]
    fn adding_a_final_newline_to_the_last_line_round_trips() {
        let old = "one\ntwo";
        let new = "one\ntwo\n";
        let patch = unified_diff(old, new, "old", "new", 3);
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
    }

    #[test]
    fn crlf_text_round_trips_through_a_unified_diff() {
        let old = "one\r\ntwo\r\nthree\r\n";
        let new = "one\r\nTWO\r\nthree\r\n";
        let patch = unified_diff(old, new, "old", "new", 3);
        let outcome = apply_unified_patch(old, &patch).expect("patch should apply");
        assert_eq!(outcome.text, new);
    }

    #[test]
    fn applying_to_the_wrong_text_reports_a_context_mismatch() {
        let old = "alpha\nbeta\ngamma\n";
        let new = "alpha\nBETA\ngamma\n";
        let patch = unified_diff(old, new, "old", "new", 3);
        let error = apply_unified_patch("alpha\nBET\n gamma\n", &patch)
            .expect_err("the wrong target must be rejected");
        assert!(error.to_string().contains("context mismatch"));
        assert!(error.to_string().contains("hunk 1"));
    }

    #[test]
    fn malformed_count_or_truncated_hunk_is_rejected() {
        let patch = "--- a\n+++ b\n@@ -1,3 +1,3 @@\n one\n-two\n";
        let error = apply_unified_patch("one\ntwo\nthree\n", patch)
            .expect_err("count mismatch must be rejected");
        assert!(error.to_string().contains("header declares"));

        let empty = apply_unified_patch("hello\n", "--- a\n+++ b\n")
            .expect_err("a headers-only patch has no hunks");
        assert!(empty.to_string().contains("no unified diff hunks"));
    }

    #[test]
    fn empty_patch_is_an_identity_and_out_of_order_hunks_are_rejected() {
        let identity = apply_unified_patch("hello\n", "").expect("empty patch is a no-op");
        assert_eq!(identity.text, "hello\n");
        assert_eq!(identity.stats, PatchStats::default());

        let patch = "--- a\n+++ b\n@@ -4,1 +4,1 @@\n-four\n+FOUR\n@@ -1,1 +1,1 @@\n-one\n+ONE\n";
        let error = apply_unified_patch("one\ntwo\nthree\nfour\n", patch)
            .expect_err("hunks must be in ascending order");
        assert!(error.to_string().contains("out of order"));
    }
}
