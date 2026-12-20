//! Three-way text merging built on `similar`'s line-oriented merge engine.

use serde::{Deserialize, Serialize};
use similar::TextMerge;

/// Result of a three-way merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeResult {
    /// Merged text. Unresolved regions contain standard conflict markers.
    pub text: String,
    /// Number of unresolved conflict regions.
    pub conflicts: usize,
    /// Number of lines in the common ancestor.
    pub base_lines: usize,
    /// Number of lines in the left ("ours") input.
    pub left_lines: usize,
    /// Number of lines in the right ("theirs") input.
    pub right_lines: usize,
}

impl MergeResult {
    pub fn is_clean(&self) -> bool {
        self.conflicts == 0
    }
}

/// Merges `left` and `right` against their common ancestor `base`.
///
/// Changes that touch only one side are applied automatically. Overlapping edits
/// become a conflict region delimited with `<<<<<<< LEFT`, `||||||| BASE`,
/// `=======` and `>>>>>>> RIGHT` so the result can be reviewed and edited by hand.
pub fn merge_three_way(base: &str, left: &str, right: &str) -> MergeResult {
    let merge = TextMerge::from_lines(base, left, right);
    // `labels` mutates, so bind the builder before rendering.
    let mut merge = merge;
    merge
        .labels("BASE", "LEFT", "RIGHT")
        .conflict_style(similar::ConflictStyle::Diff3);
    let conflicts = merge.conflict_count();
    let text = merge.to_string();
    MergeResult {
        text,
        conflicts,
        base_lines: line_count(base),
        left_lines: line_count(left),
        right_lines: line_count(right),
    }
}

fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count() + usize::from(!text.ends_with('\n'))
    }
}

/// Counts the conflict markers in text, which is useful after the user manually
/// edits a conflicted merge output.
pub fn count_conflict_markers(text: &str) -> usize {
    text.lines()
        .filter(|line| line.starts_with("<<<<<<< "))
        .count()
}

/// One conflict region emitted by [`merge_three_way`] in diff3 style.
///
/// `start_line` and `end_line` are zero-based line positions in the merged
/// text and include the opening `<<<<<<<` and closing `>>>>>>>` marker lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeConflict {
    pub index: usize,
    pub start_line: usize,
    pub end_line: usize,
    /// The complete "ours" replacement, without the conflict markers.
    pub left: String,
    /// The original common-ancestor text for this region.
    pub base: String,
    /// The complete "theirs" replacement, without the conflict markers.
    pub right: String,
}

impl MergeConflict {
    /// Number of lines occupied by this conflict including its markers.
    pub fn line_count(&self) -> usize {
        self.end_line.saturating_sub(self.start_line) + 1
    }
}

/// How the user wants one conflict region resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictChoice {
    Left,
    Right,
    Both,
    Base,
}

impl ConflictChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Use left",
            Self::Right => "Use right",
            Self::Both => "Use both (left then right)",
            Self::Base => "Keep base",
        }
    }
}

/// Parses diff3-style conflicts from a merged result.
///
/// Markers written inside ordinary user text are intentionally not treated as
/// structure unless a complete `<<<<<<<` … `>>>>>>>` region can be found.
pub fn parse_conflicts(merged: &str) -> Vec<MergeConflict> {
    let lines: Vec<&str> = merged.split('\n').collect();
    let mut conflicts: Vec<MergeConflict> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].starts_with("<<<<<<<") {
            i += 1;
            continue;
        }
        let start = i;
        let left_start = i + 1;
        let mut p = left_start;
        while p < lines.len()
            && !lines[p].starts_with("|||||||")
            && !lines[p].starts_with("=======")
        {
            p += 1;
        }
        if p >= lines.len() {
            break;
        }
        let left = lines[left_start..p].join("\n");
        let mut base = String::new();
        if lines[p].starts_with("|||||||") {
            p += 1;
            let base_start = p;
            while p < lines.len() && !lines[p].starts_with("=======") {
                p += 1;
            }
            if p >= lines.len() {
                break;
            }
            base = lines[base_start..p].join("\n");
        }
        p += 1;
        let right_start = p;
        while p < lines.len() && !lines[p].starts_with(">>>>>>>") {
            p += 1;
        }
        if p >= lines.len() {
            break;
        }
        let right = lines[right_start..p].join("\n");
        conflicts.push(MergeConflict {
            index: conflicts.len(),
            start_line: start,
            end_line: p,
            left,
            base,
            right,
        });
        i = p + 1;
    }
    conflicts
}

/// Replaces each diff3 conflict region with the selected side.
///
/// `choices` has one entry per parsed conflict and must stay in the same order
/// as [`parse_conflicts`]. A missing choice is an error; the result is never
/// written back automatically. `Both` keeps the left text first, then the right
/// text, which is useful for append-style edits.
pub fn resolve_conflicts(
    merged: &str,
    choices: &[Option<ConflictChoice>],
) -> Result<String, String> {
    let conflicts = parse_conflicts(merged);
    if conflicts.len() != choices.len() {
        return Err(format!(
            "expected {} conflict choice(s), received {}",
            conflicts.len(),
            choices.len()
        ));
    }
    if conflicts.is_empty() {
        return Ok(merged.to_owned());
    }
    let lines: Vec<&str> = merged.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut cursor = 0;
    for (conflict, choice) in conflicts.iter().zip(choices) {
        out.extend(
            lines[cursor..conflict.start_line]
                .iter()
                .map(|line| (*line).to_owned()),
        );
        let Some(choice) = choice else {
            return Err(format!("conflict {} has no choice", conflict.index + 1));
        };
        let replacement = match choice {
            ConflictChoice::Left => conflict.left.clone(),
            ConflictChoice::Right => conflict.right.clone(),
            ConflictChoice::Base => conflict.base.clone(),
            ConflictChoice::Both => match (conflict.left.is_empty(), conflict.right.is_empty()) {
                (true, _) => conflict.right.clone(),
                (_, true) => conflict.left.clone(),
                _ => format!("{}\n{}", conflict.left, conflict.right),
            },
        };
        if !replacement.is_empty() {
            out.extend(replacement.split('\n').map(str::to_owned));
        }
        cursor = conflict.end_line + 1;
    }
    out.extend(lines[cursor..].iter().map(|line| (*line).to_owned()));
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_overlapping_changes_merge_cleanly() {
        let base = "one\ntwo\nthree\nfour\n";
        let left = "ONE\ntwo\nthree\nfour\n";
        let right = "one\ntwo\nthree\nFOUR\n";
        let result = merge_three_way(base, left, right);
        assert_eq!(result.conflicts, 0);
        assert!(result.is_clean());
        assert_eq!(result.text, "ONE\ntwo\nthree\nFOUR\n");
    }

    #[test]
    fn identical_changes_do_not_conflict() {
        let base = "alpha\nbeta\n";
        let changed = "alpha\nBETA\n";
        let result = merge_three_way(base, changed, changed);
        assert_eq!(result.conflicts, 0);
        assert_eq!(result.text, changed);
    }

    #[test]
    fn overlapping_changes_produce_markers() {
        let base = "alpha\nbeta\ngamma\n";
        let left = "alpha\nLEFT\ngamma\n";
        let right = "alpha\nRIGHT\ngamma\n";
        let result = merge_three_way(base, left, right);
        assert_eq!(result.conflicts, 1);
        assert!(result.text.contains("<<<<<<< LEFT"));
        assert!(result.text.contains("||||||| BASE"));
        assert!(result.text.contains("======="));
        assert!(result.text.contains(">>>>>>> RIGHT"));
        assert!(result.text.contains("LEFT"));
        assert!(result.text.contains("RIGHT"));
        assert_eq!(count_conflict_markers(&result.text), 1);
    }

    #[test]
    fn one_sided_insertions_are_kept() {
        let base = "a\nb\n";
        let left = "a\ninserted\nb\n";
        let right = "a\nb\n";
        let result = merge_three_way(base, left, right);
        assert_eq!(result.conflicts, 0);
        assert_eq!(result.text, "a\ninserted\nb\n");
    }

    #[test]
    fn both_sides_insert_same_line_cleanly() {
        let base = "a\nb\n";
        let left = "a\nnew\nb\n";
        let right = "a\nnew\nb\n";
        let result = merge_three_way(base, left, right);
        assert_eq!(result.conflicts, 0);
        assert_eq!(result.text, "a\nnew\nb\n");
    }

    #[test]
    fn diff3_conflicts_parse_and_resolve_every_choice() {
        let base = "alpha\nbeta\ngamma\n";
        let left = "alpha\nLEFT\ngamma\n";
        let right = "alpha\nRIGHT\ngamma\n";
        let result = merge_three_way(base, left, right);
        let conflicts = parse_conflicts(&result.text);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].index, 0);
        assert_eq!(conflicts[0].left, "LEFT");
        assert_eq!(conflicts[0].base, "beta");
        assert_eq!(conflicts[0].right, "RIGHT");
        assert_eq!(conflicts[0].start_line, 1);
        assert_eq!(conflicts[0].end_line, 7);
        assert_eq!(conflicts[0].line_count(), 7);

        let resolved = |choice| {
            resolve_conflicts(&result.text, &[Some(choice)]).expect("resolution should succeed")
        };
        assert_eq!(resolved(ConflictChoice::Left), left);
        assert_eq!(resolved(ConflictChoice::Right), right);
        assert_eq!(resolved(ConflictChoice::Base), base);
        assert_eq!(
            resolved(ConflictChoice::Both),
            "alpha\nLEFT\nRIGHT\ngamma\n"
        );
        assert!(
            resolve_conflicts(&result.text, &[None])
                .unwrap_err()
                .contains("conflict 1 has no choice")
        );
        assert!(
            resolve_conflicts(&result.text, &[])
                .unwrap_err()
                .contains("expected 1 conflict choice")
        );
    }

    #[test]
    fn multiple_conflicts_resolve_independently_in_order() {
        let base = "one\ntwo\nthree\nfour\nfive\n";
        let left = "ONE\ntwo\nthree\nfour\nFIVE\n";
        let right = "UNO\ntwo\nthree\nfour\nCINCO\n";
        let result = merge_three_way(base, left, right);
        let conflicts = parse_conflicts(&result.text);
        assert_eq!(conflicts.len(), 2);
        assert!(conflicts[0].end_line < conflicts[1].start_line);
        let resolved = resolve_conflicts(
            &result.text,
            &[Some(ConflictChoice::Left), Some(ConflictChoice::Right)],
        )
        .unwrap();
        assert_eq!(resolved, "ONE\ntwo\nthree\nfour\nCINCO\n");
        let text_without_markers = result
            .text
            .replace("<<<<<<< LEFT", "left:")
            .replace("||||||| BASE", "base:")
            .replace("=======", "equal:")
            .replace(">>>>>>> RIGHT", "right:");
        assert_eq!(conflicts.len(), 2);
        assert!(text_without_markers.contains("left:"));
    }

    #[test]
    fn clean_merge_needs_no_choices_and_is_returned_unchanged() {
        let result = merge_three_way("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n");
        assert_eq!(result.conflicts, 0);
        assert_eq!(result.text, "A\nb\nC\n");
        assert!(parse_conflicts(&result.text).is_empty());
        assert_eq!(resolve_conflicts(&result.text, &[]).unwrap(), result.text);
    }
}
