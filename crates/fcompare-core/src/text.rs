//! Line-oriented text comparison with side-by-side alignment and inline highlights.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};

use crate::error::{Error, IoContext, Result};

/// Explicit decoding choice for a text comparison.
///
/// `Auto` keeps the original BOM-aware behaviour. The other choices decode
/// both sides with the selected character encoding before the line diff runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TextEncodingChoice {
    #[default]
    Auto,
    Utf8,
    Utf16Le,
    Utf16Be,
    Gb18030,
    Big5,
    ShiftJis,
    EucKr,
    Windows1252,
}

impl TextEncodingChoice {
    pub const ALL: [Self; 9] = [
        Self::Auto,
        Self::Utf8,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Gb18030,
        Self::Big5,
        Self::ShiftJis,
        Self::EucKr,
        Self::Windows1252,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动（BOM / UTF-8）",
            Self::Utf8 => "UTF-8",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Gb18030 => "GB18030 / GBK",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift_JIS",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Windows-1252",
        }
    }

    /// Canonical CLI/config spelling used when serializing encoding rules.
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Utf8 => "utf-8",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
            Self::Gb18030 => "gb18030",
            Self::Big5 => "big5",
            Self::ShiftJis => "shift-jis",
            Self::EucKr => "euc-kr",
            Self::Windows1252 => "windows-1252",
        }
    }

    /// Parses a user-supplied encoding name or alias (case/underscore tolerant).
    pub fn from_name(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
        Some(match normalized.as_str() {
            "auto" => Self::Auto,
            "utf-8" | "utf8" => Self::Utf8,
            "utf-16le" | "utf-16-le" | "utf16le" => Self::Utf16Le,
            "utf-16be" | "utf-16-be" | "utf16be" => Self::Utf16Be,
            "gb18030" | "gbk" => Self::Gb18030,
            "big5" => Self::Big5,
            "shift-jis" | "shift_jis" | "sjis" => Self::ShiftJis,
            "euc-kr" | "euckr" => Self::EucKr,
            "windows-1252" | "windows1252" | "cp1252" => Self::Windows1252,
            _ => return None,
        })
    }

    fn encoding_rs(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Self::Auto => None,
            Self::Utf8 => Some(encoding_rs::UTF_8),
            Self::Utf16Le => Some(encoding_rs::UTF_16LE),
            Self::Utf16Be => Some(encoding_rs::UTF_16BE),
            Self::Gb18030 => Some(encoding_rs::GB18030),
            Self::Big5 => Some(encoding_rs::BIG5),
            Self::ShiftJis => Some(encoding_rs::SHIFT_JIS),
            Self::EucKr => Some(encoding_rs::EUC_KR),
            Self::Windows1252 => Some(encoding_rs::WINDOWS_1252),
        }
    }
}

/// How the line ending of a source line was encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Eol {
    #[default]
    None,
    Lf,
    CrLf,
    Cr,
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "no newline",
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }

    pub fn is_newline(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Knobs applied before lines are matched and while inline spans are computed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextCompareOptions {
    /// Compare letters without regard to case.
    pub ignore_case: bool,
    /// Collapse every whitespace run to one space and trim both ends of a line.
    pub ignore_whitespace: bool,
    /// Ignore whitespace at the end of a line (overridden by `ignore_whitespace`).
    pub ignore_trailing_whitespace: bool,
    /// Omit blank lines from both sides before diffing.
    pub ignore_blank_lines: bool,
    /// Treat LF, CRLF and CR as equivalent line endings.
    pub ignore_line_endings: bool,
    /// Omit lines whose normalized text matches any wildcard pattern (`*` and `?`).
    pub ignore_line_patterns: Vec<String>,
    /// Omit lines whose normalized text matches any regular expression.
    pub ignore_line_regexes: Vec<String>,
    /// Character encoding used to decode both text files before comparison.
    pub encoding: TextEncodingChoice,
    /// Forced alignment anchor pairs of 0-based original line indices `(left, right)`.
    /// Each anchor line is paired with the other anchor line on one row, and each
    /// region between consecutive anchors is diffed independently.
    pub alignment_anchors: Vec<(usize, usize)>,
}

impl Default for TextCompareOptions {
    fn default() -> Self {
        Self {
            ignore_case: false,
            ignore_whitespace: false,
            ignore_trailing_whitespace: false,
            ignore_blank_lines: false,
            ignore_line_endings: true,
            ignore_line_patterns: Vec::new(),
            ignore_line_regexes: Vec::new(),
            encoding: TextEncodingChoice::Auto,
            alignment_anchors: Vec::new(),
        }
    }
}

impl TextCompareOptions {
    pub fn with_ignore_case(mut self, value: bool) -> Self {
        self.ignore_case = value;
        self
    }

    pub fn with_ignore_whitespace(mut self, value: bool) -> Self {
        self.ignore_whitespace = value;
        self
    }

    pub fn with_ignore_blank_lines(mut self, value: bool) -> Self {
        self.ignore_blank_lines = value;
        self
    }

    pub fn with_ignore_line_endings(mut self, value: bool) -> Self {
        self.ignore_line_endings = value;
        self
    }

    pub fn with_ignore_trailing_whitespace(mut self, value: bool) -> Self {
        self.ignore_trailing_whitespace = value;
        self
    }

    pub fn with_ignore_line_patterns(mut self, patterns: Vec<String>) -> Self {
        self.ignore_line_patterns = patterns;
        self
    }

    pub fn with_ignore_line_regexes(mut self, regexes: Vec<String>) -> Self {
        self.ignore_line_regexes = regexes;
        self
    }

    pub fn with_encoding(mut self, encoding: TextEncodingChoice) -> Self {
        self.encoding = encoding;
        self
    }

    pub fn with_alignment_anchors(mut self, anchors: Vec<(usize, usize)>) -> Self {
        self.alignment_anchors = anchors;
        self
    }
}

/// Parses 1-based `LEFT:RIGHT` anchor pairs separated by commas, semicolons or
/// whitespace into 0-based original line-index pairs. An empty string yields no anchors.
pub fn parse_alignment_anchors(spec: &str) -> std::result::Result<Vec<(usize, usize)>, String> {
    let mut anchors = Vec::new();
    for token in spec
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|t| !t.is_empty())
    {
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 2 {
            return Err(format!(
                "invalid alignment anchor {token:?}: expected 1-based LEFT:RIGHT line numbers (for example 12:15)"
            ));
        }
        let left = parts[0].trim().parse::<usize>().ok().filter(|&n| n >= 1);
        let right = parts[1].trim().parse::<usize>().ok().filter(|&n| n >= 1);
        match (left, right) {
            (Some(l), Some(r)) => anchors.push((l - 1, r - 1)),
            _ => {
                return Err(format!(
                    "invalid alignment anchor {token:?}: line numbers must be positive integers"
                ));
            }
        }
    }
    Ok(anchors)
}

/// Category of one aligned side-by-side row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowKind {
    Equal,
    Changed,
    LeftOnly,
    RightOnly,
}

impl RowKind {
    pub fn is_difference(self) -> bool {
        !matches!(self, Self::Equal)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Equal => "same",
            Self::Changed => "changed",
            Self::LeftOnly => "left only",
            Self::RightOnly => "right only",
        }
    }
}

/// A highlighted (or unchanged) piece of a displayed line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub text: String,
    pub changed: bool,
}

/// One aligned row; either side may be absent for an insertion or deletion.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextRow {
    pub left_no: Option<usize>,
    pub right_no: Option<usize>,
    pub left: String,
    pub right: String,
    pub left_eol: Eol,
    pub right_eol: Eol,
    pub kind: RowKind,
    pub left_segments: Vec<Segment>,
    pub right_segments: Vec<Segment>,
}

impl TextRow {
    /// True when the row only differs in its line-ending style.
    pub fn is_eol_only(&self) -> bool {
        self.kind == RowKind::Changed
            && !self.left_segments.iter().any(|s| s.changed)
            && !self.right_segments.iter().any(|s| s.changed)
            && self.left_eol != self.right_eol
    }
}

/// Counts for a text comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStats {
    /// Number of equal aligned rows that were displayed.
    pub equal: usize,
    /// Number of modified rows (paired lines).
    pub changed: usize,
    /// Number of lines present on the left only.
    pub deleted: usize,
    /// Number of lines present on the right only.
    pub inserted: usize,
    /// Total lines in the left input (including omitted blank lines).
    pub left_lines: usize,
    /// Total lines in the right input (including omitted blank lines).
    pub right_lines: usize,
    /// Blank lines skipped on the left because `ignore_blank_lines` was set.
    pub ignored_left_blanks: usize,
    /// Blank lines skipped on the right because `ignore_blank_lines` was set.
    pub ignored_right_blanks: usize,
    /// Lines skipped on the left because they matched `ignore_line_patterns`.
    pub ignored_left_pattern_lines: usize,
    /// Lines skipped on the right because they matched `ignore_line_patterns`.
    pub ignored_right_pattern_lines: usize,
}

impl DiffStats {
    pub fn differences(&self) -> usize {
        self.changed + self.deleted + self.inserted
    }

    pub fn is_identical(&self) -> bool {
        self.differences() == 0
    }
}

/// A contiguous run of differing rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeHunk {
    /// First differing row (index into `TextComparison::rows`).
    pub start: usize,
    /// One past the final differing row.
    pub end: usize,
    /// Paired modified rows in this hunk.
    pub changed: usize,
    /// Rows present only on the left.
    pub left_only: usize,
    /// Rows present only on the right.
    pub right_only: usize,
}

impl ChangeHunk {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// Result of comparing two text inputs.
#[derive(Clone, Debug)]
pub struct TextComparison {
    pub rows: Vec<TextRow>,
    pub stats: DiffStats,
    pub options: TextCompareOptions,
    pub hunks: Vec<ChangeHunk>,
}

impl TextComparison {
    pub fn is_identical(&self) -> bool {
        self.stats.is_identical()
    }

    /// First row of the next difference hunk after `row` (wrapping around).
    pub fn next_hunk_row(&self, row: Option<usize>) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let from = row.unwrap_or(0);
        self.hunks
            .iter()
            .find(|hunk| hunk.start > from)
            .or_else(|| self.hunks.first())
            .map(|hunk| hunk.start)
    }

    /// First row of the previous difference hunk before `row` (wrapping around).
    pub fn previous_hunk_row(&self, row: Option<usize>) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let from = row.unwrap_or(self.rows.len());
        self.hunks
            .iter()
            .rev()
            .find(|hunk| hunk.start < from)
            .or_else(|| self.hunks.last())
            .map(|hunk| hunk.start)
    }
}

/// Which file should receive a transferred difference hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextTransferDirection {
    /// Make the right side match the left side inside one hunk.
    LeftToRight,
    /// Make the left side match the right side inside one hunk.
    RightToLeft,
}

impl TextTransferDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftToRight => "left → right",
            Self::RightToLeft => "right → left",
        }
    }

    pub fn target_is_right(self) -> bool {
        matches!(self, Self::LeftToRight)
    }
}

fn eol_text(eol: Eol) -> &'static str {
    match eol {
        Eol::None => "",
        Eol::Lf => "\n",
        Eol::CrLf => "\r\n",
        Eol::Cr => "\r",
    }
}

fn push_row_text(output: &mut String, text: &str, eol: Eol) {
    output.push_str(text);
    output.push_str(eol_text(eol));
}

/// Returns the full target-side text after replacing one difference hunk with
/// the other side. Rows outside the hunk keep their original target text and
/// line ending; rows inside it take both text and line ending from the source.
///
/// The result is a new string and is never written to disk by this function.
/// When blank lines were omitted by `ignore_blank_lines`, rebuilding the file
/// from the comparison rows would silently drop those lines, so transferring a
/// hunk is refused in that case.
pub fn transfer_hunk(
    comparison: &TextComparison,
    hunk_index: usize,
    direction: TextTransferDirection,
) -> std::result::Result<String, String> {
    let hunk = comparison
        .hunks
        .get(hunk_index)
        .ok_or_else(|| format!("difference hunk {} does not exist", hunk_index + 1))?;
    if hunk.is_empty() {
        return Err("the chosen difference hunk is empty".to_owned());
    }
    if comparison.stats.ignored_left_blanks > 0 || comparison.stats.ignored_right_blanks > 0 {
        return Err(
            "Hunk transfer is unavailable while Ignore blank lines omits blank lines. Turn that option off and compare again."
                .to_owned(),
        );
    }
    if comparison.stats.ignored_left_pattern_lines > 0
        || comparison.stats.ignored_right_pattern_lines > 0
    {
        return Err(
            "Hunk transfer is unavailable while Ignore line patterns omits lines. Clear those patterns and compare again."
                .to_owned(),
        );
    }

    let mut output = String::new();
    for (row_index, row) in comparison.rows.iter().enumerate() {
        let in_hunk = row_index >= hunk.start && row_index < hunk.end;
        let take_left = match direction {
            TextTransferDirection::LeftToRight => in_hunk,
            TextTransferDirection::RightToLeft => !in_hunk,
        };
        if take_left {
            if row.left_no.is_some() {
                push_row_text(&mut output, &row.left, row.left_eol);
            }
        } else if row.right_no.is_some() {
            push_row_text(&mut output, &row.right, row.right_eol);
        }
    }
    Ok(output)
}

/// Returns the text of one 1-based line without its line ending.
pub fn text_line(text: &str, line_no: usize) -> std::result::Result<String, String> {
    let lines = split_text_lines(text);
    if line_no == 0 || line_no > lines.len() {
        return Err(format!(
            "line {line_no} does not exist (the file has {} lines)",
            lines.len()
        ));
    }
    Ok(lines[line_no - 1].text.clone())
}

/// Returns a new full-file string with exactly one line's text replaced.
///
/// Every other line, every original line ending (mixed LF, CRLF and CR are
/// preserved, including a missing final newline), and the original encoding
/// envelope are left untouched. `replacement` must be one line without `\r`
/// or `\n`. This function never writes to disk.
pub fn replace_text_line(
    text: &str,
    line_no: usize,
    replacement: &str,
) -> std::result::Result<String, String> {
    if replacement.contains('\r') || replacement.contains('\n') {
        return Err("a replacement line cannot contain line breaks".to_owned());
    }
    let mut lines = split_text_lines(text);
    if line_no == 0 || line_no > lines.len() {
        return Err(format!(
            "line {line_no} does not exist (the file has {} lines)",
            lines.len()
        ));
    }
    lines[line_no - 1].text = replacement.to_owned();
    let mut output = String::with_capacity(text.len().saturating_add(replacement.len()));
    for line in &lines {
        push_row_text(&mut output, &line.text, line.eol);
    }
    Ok(output)
}

#[derive(Clone, Debug)]
struct SourceLine {
    text: String,
    eol: Eol,
    number: usize,
}

/// Splits text into lines, recording each line's original ending. A final newline
/// terminates the last line instead of creating an extra empty line.
fn split_text_lines(text: &str) -> Vec<SourceLine> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0_usize;
    let mut number = 0_usize;
    let mut i = 0_usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                number += 1;
                let eol = if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                    Eol::CrLf
                } else {
                    i += 1;
                    Eol::Cr
                };
                lines.push(SourceLine {
                    text: text[start..i - if eol == Eol::CrLf { 2 } else { 1 }].to_string(),
                    eol,
                    number,
                });
                start = i;
            }
            b'\n' => {
                number += 1;
                lines.push(SourceLine {
                    text: text[start..i].to_string(),
                    eol: Eol::Lf,
                    number,
                });
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < bytes.len() {
        number += 1;
        lines.push(SourceLine {
            text: text[start..].to_string(),
            eol: Eol::None,
            number,
        });
    }
    lines
}

fn normalize_line<'a>(text: &'a str, options: &TextCompareOptions) -> Cow<'a, str> {
    let trimmed: Cow<'a, str> = if options.ignore_whitespace {
        Cow::Owned(text.split_whitespace().collect::<Vec<_>>().join(" "))
    } else if options.ignore_trailing_whitespace {
        Cow::Borrowed(text.trim_end())
    } else {
        Cow::Borrowed(text)
    };
    if options.ignore_case {
        Cow::Owned(trimmed.to_lowercase())
    } else {
        trimmed
    }
}

/// A small, allocation-free wildcard matcher (`*` matches any run of
/// characters and `?` matches exactly one character). Matching is against the
/// whole normalized line, so plain patterns match the entire line.
fn wildcard_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star = None;
    let mut retry = 0;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            p += 1;
            retry = t;
        } else if let Some(star_pos) = star {
            p = star_pos + 1;
            retry += 1;
            t = retry;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// Validates regular-expression line filters before a comparison is started.
pub fn validate_ignore_line_regexes(regexes: &[String]) -> std::result::Result<(), String> {
    for pattern in regexes {
        regex::RegexBuilder::new(pattern)
            .build()
            .map_err(|error| format!("invalid ignore line regex {pattern:?}: {error}"))?;
    }
    Ok(())
}

fn compile_ignore_line_regexes(options: &TextCompareOptions) -> Vec<regex::Regex> {
    options
        .ignore_line_regexes
        .iter()
        .filter_map(|pattern| {
            regex::RegexBuilder::new(pattern)
                .case_insensitive(options.ignore_case)
                .build()
                .ok()
        })
        .collect()
}

fn is_ignored_by_pattern(
    text: &str,
    options: &TextCompareOptions,
    regexes: &[regex::Regex],
) -> bool {
    if options.ignore_line_patterns.is_empty() && regexes.is_empty() {
        return false;
    }
    let normalized_text = normalize_line(text, options);
    let wildcard_match = options.ignore_line_patterns.iter().any(|pattern| {
        let normalized_pattern = normalize_line(pattern, options);
        wildcard_matches(normalized_pattern.as_ref(), normalized_text.as_ref())
    });
    wildcard_match
        || regexes
            .iter()
            .any(|regex| regex.is_match(normalized_text.as_ref()))
}

fn line_key<'a>(line: &'a SourceLine, options: &TextCompareOptions) -> Cow<'a, str> {
    let key = normalize_line(&line.text, options);
    if options.ignore_line_endings {
        return key;
    }
    let mut key = key.into_owned();
    key.push('\u{1f}');
    key.push_str(match line.eol {
        Eol::None => "none",
        Eol::Lf => "lf",
        Eol::CrLf => "crlf",
        Eol::Cr => "cr",
    });
    Cow::Owned(key)
}

fn token_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn tokenize(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0_usize;
    let mut current: Option<u8> = None;
    for (index, ch) in text.char_indices() {
        let class = token_class(ch);
        if current.is_some_and(|c| c != class) {
            tokens.push(&text[start..index]);
            start = index;
        }
        current = Some(class);
    }
    if start < text.len() {
        tokens.push(&text[start..]);
    }
    tokens
}

fn token_key(token: &str, options: &TextCompareOptions) -> String {
    let first = token.chars().next();
    match first.map(token_class) {
        Some(0) if options.ignore_whitespace => " ".to_string(),
        _ if options.ignore_case => token.to_lowercase(),
        _ => token.to_string(),
    }
}

fn push_segment(out: &mut Vec<Segment>, text: &str, changed: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.changed == changed
    {
        last.text.push_str(text);
        return;
    }
    out.push(Segment {
        text: text.to_string(),
        changed,
    });
}

/// Computes word-level highlight spans for a modified pair of lines.
pub fn inline_segments(
    left: &str,
    right: &str,
    options: &TextCompareOptions,
) -> (Vec<Segment>, Vec<Segment>) {
    let mut left_out = Vec::new();
    let mut right_out = Vec::new();
    // Extremely long lines are highlighted as a whole to keep interaction snappy.
    if left.len().saturating_add(right.len()) > 6_000 {
        push_segment(&mut left_out, left, true);
        push_segment(&mut right_out, right, true);
        return (left_out, right_out);
    }
    let left_tokens = tokenize(left);
    let right_tokens = tokenize(right);
    let left_keys: Vec<String> = left_tokens
        .iter()
        .map(|token| token_key(token, options))
        .collect();
    let right_keys: Vec<String> = right_tokens
        .iter()
        .map(|token| token_key(token, options))
        .collect();
    let left_refs: Vec<&str> = left_keys.iter().map(String::as_str).collect();
    let right_refs: Vec<&str> = right_keys.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&left_refs, &right_refs);

    let push_left = |out: &mut Vec<Segment>, range: std::ops::Range<usize>, changed: bool| {
        for token in &left_tokens[range] {
            push_segment(out, token, changed);
        }
    };
    let push_right = |out: &mut Vec<Segment>, range: std::ops::Range<usize>, changed: bool| {
        for token in &right_tokens[range] {
            push_segment(out, token, changed);
        }
    };

    for op in diff.ops() {
        match *op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                push_left(&mut left_out, old_index..old_index + len, false);
                push_right(&mut right_out, new_index..new_index + len, false);
            }
            DiffOp::Delete {
                old_index, old_len, ..
            } => push_left(&mut left_out, old_index..old_index + old_len, true),
            DiffOp::Insert {
                new_index, new_len, ..
            } => push_right(&mut right_out, new_index..new_index + new_len, true),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                push_left(&mut left_out, old_index..old_index + old_len, true);
                push_right(&mut right_out, new_index..new_index + new_len, true);
            }
        }
    }
    if left_out.iter().all(|segment| !segment.changed)
        && right_out.iter().all(|segment| !segment.changed)
    {
        // The visible text is identical under the active options; keep both sides readable.
        left_out = vec![Segment {
            text: left.to_string(),
            changed: false,
        }];
        right_out = vec![Segment {
            text: right.to_string(),
            changed: false,
        }];
    }
    (left_out, right_out)
}

fn equal_row(left: &SourceLine, right: &SourceLine) -> TextRow {
    TextRow {
        left_no: Some(left.number),
        right_no: Some(right.number),
        left: left.text.clone(),
        right: right.text.clone(),
        left_eol: left.eol,
        right_eol: right.eol,
        kind: RowKind::Equal,
        left_segments: Vec::new(),
        right_segments: Vec::new(),
    }
}

fn left_only_row(left: &SourceLine) -> TextRow {
    TextRow {
        left_no: Some(left.number),
        right_no: None,
        left: left.text.clone(),
        right: String::new(),
        left_eol: left.eol,
        right_eol: Eol::None,
        kind: RowKind::LeftOnly,
        left_segments: Vec::new(),
        right_segments: Vec::new(),
    }
}

fn right_only_row(right: &SourceLine) -> TextRow {
    TextRow {
        left_no: None,
        right_no: Some(right.number),
        left: String::new(),
        right: right.text.clone(),
        left_eol: Eol::None,
        right_eol: right.eol,
        kind: RowKind::RightOnly,
        left_segments: Vec::new(),
        right_segments: Vec::new(),
    }
}

fn changed_row(left: &SourceLine, right: &SourceLine, options: &TextCompareOptions) -> TextRow {
    let (left_segments, right_segments) = inline_segments(&left.text, &right.text, options);
    TextRow {
        left_no: Some(left.number),
        right_no: Some(right.number),
        left: left.text.clone(),
        right: right.text.clone(),
        left_eol: left.eol,
        right_eol: right.eol,
        kind: RowKind::Changed,
        left_segments,
        right_segments,
    }
}

fn collect_hunks(rows: &[TextRow]) -> Vec<ChangeHunk> {
    let mut hunks = Vec::new();
    let mut index = 0_usize;
    while index < rows.len() {
        if !rows[index].kind.is_difference() {
            index += 1;
            continue;
        }
        let start = index;
        let mut changed = 0_usize;
        let mut left_only = 0_usize;
        let mut right_only = 0_usize;
        while index < rows.len() && rows[index].kind.is_difference() {
            match rows[index].kind {
                RowKind::Changed => changed += 1,
                RowKind::LeftOnly => left_only += 1,
                RowKind::RightOnly => right_only += 1,
                RowKind::Equal => {}
            }
            index += 1;
        }
        hunks.push(ChangeHunk {
            start,
            end: index,
            changed,
            left_only,
            right_only,
        });
    }
    hunks
}

/// Compares two texts with the default options.
pub fn compare_text(left: &str, right: &str) -> TextComparison {
    compare_text_with(left, right, &TextCompareOptions::default())
}

/// Compares two texts. Lines are first normalized according to `options`, then
/// aligned with Myers' algorithm (segmented by any validated `alignment_anchors`);
/// paired lines receive word-level highlights. Invalid or omitted anchor pairs
/// are skipped defensively; call [`validate_alignment_anchors`] first to report them.
pub fn compare_text_with(left: &str, right: &str, options: &TextCompareOptions) -> TextComparison {
    let left_all = split_text_lines(left);
    let right_all = split_text_lines(right);
    let ignore_line_regexes = compile_ignore_line_regexes(options);
    let left_line_count = left_all.len();
    let right_line_count = right_all.len();
    let (left_lines, left_map, ignored_left_blanks, ignored_left_pattern_lines) =
        filter_source_lines(left_all, options, &ignore_line_regexes);
    let (right_lines, right_map, ignored_right_blanks, ignored_right_pattern_lines) =
        filter_source_lines(right_all, options, &ignore_line_regexes);

    let left_keys: Vec<Cow<'_, str>> = left_lines
        .iter()
        .map(|line| line_key(line, options))
        .collect();
    let right_keys: Vec<Cow<'_, str>> = right_lines
        .iter()
        .map(|line| line_key(line, options))
        .collect();
    let left_refs: Vec<&str> = left_keys.iter().map(Cow::as_ref).collect();
    let right_refs: Vec<&str> = right_keys.iter().map(Cow::as_ref).collect();

    let mut rows = Vec::new();
    let mut stats = DiffStats {
        left_lines: left_line_count,
        right_lines: right_line_count,
        ignored_left_blanks,
        ignored_right_blanks,
        ignored_left_pattern_lines,
        ignored_right_pattern_lines,
        ..DiffStats::default()
    };

    let mut anchors = Vec::with_capacity(options.alignment_anchors.len());
    for &(l, r) in &options.alignment_anchors {
        if let (Some(lf), Some(rf)) = (
            left_map.get(l).copied().flatten(),
            right_map.get(r).copied().flatten(),
        ) {
            let increasing = anchors.last().is_none_or(|&(pl, pr)| lf > pl && rf > pr);
            if increasing {
                anchors.push((lf, rf));
            }
        }
    }

    let (mut cursor_l, mut cursor_r) = (0_usize, 0_usize);
    for (anchor_l, anchor_r) in anchors {
        append_segment_rows(
            cursor_l,
            anchor_l,
            cursor_r,
            anchor_r,
            &left_lines,
            &right_lines,
            &left_refs,
            &right_refs,
            options,
            &mut rows,
            &mut stats,
        );
        if left_keys[anchor_l] == right_keys[anchor_r] {
            rows.push(equal_row(&left_lines[anchor_l], &right_lines[anchor_r]));
            stats.equal += 1;
        } else {
            rows.push(changed_row(
                &left_lines[anchor_l],
                &right_lines[anchor_r],
                options,
            ));
            stats.changed += 1;
        }
        cursor_l = anchor_l + 1;
        cursor_r = anchor_r + 1;
    }
    append_segment_rows(
        cursor_l,
        left_lines.len(),
        cursor_r,
        right_lines.len(),
        &left_lines,
        &right_lines,
        &left_refs,
        &right_refs,
        options,
        &mut rows,
        &mut stats,
    );

    let hunks = collect_hunks(&rows);
    TextComparison {
        rows,
        stats,
        options: options.clone(),
        hunks,
    }
}

/// Filters lines omitted by blank/pattern options, returning the kept lines, a
/// map from original 0-based index to filtered index (`None` when omitted), and
/// the per-reason skip counts.
fn filter_source_lines(
    all: Vec<SourceLine>,
    options: &TextCompareOptions,
    regexes: &[regex::Regex],
) -> (Vec<SourceLine>, Vec<Option<usize>>, usize, usize) {
    let mut kept = Vec::with_capacity(all.len());
    let mut map = Vec::with_capacity(all.len());
    let (mut ignored_blanks, mut ignored_patterns) = (0_usize, 0_usize);
    for line in all {
        if options.ignore_blank_lines && line.text.trim().is_empty() {
            ignored_blanks += 1;
            map.push(None);
        } else if is_ignored_by_pattern(&line.text, options, regexes) {
            ignored_patterns += 1;
            map.push(None);
        } else {
            map.push(Some(kept.len()));
            kept.push(line);
        }
    }
    (kept, map, ignored_blanks, ignored_patterns)
}

/// Validates manual alignment anchors against the original inputs and the
/// active ignore filters. Error messages refer to 1-based line numbers.
pub fn validate_alignment_anchors(
    left: &str,
    right: &str,
    options: &TextCompareOptions,
) -> std::result::Result<(), String> {
    if options.alignment_anchors.is_empty() {
        return Ok(());
    }
    let left_all = split_text_lines(left);
    let right_all = split_text_lines(right);
    let regexes = compile_ignore_line_regexes(options);
    let (_, left_map, _, _) = filter_source_lines(left_all, options, &regexes);
    let (_, right_map, _, _) = filter_source_lines(right_all, options, &regexes);

    let mut previous: Option<(usize, usize)> = None;
    for &(l, r) in &options.alignment_anchors {
        if l >= left_map.len() {
            return Err(format!(
                "alignment anchor left line {} is out of range for a left input with {} line(s)",
                l + 1,
                left_map.len()
            ));
        }
        if r >= right_map.len() {
            return Err(format!(
                "alignment anchor right line {} is out of range for a right input with {} line(s)",
                r + 1,
                right_map.len()
            ));
        }
        if let Some((pl, pr)) = previous
            && (l <= pl || r <= pr)
        {
            return Err(format!(
                "alignment anchors must be strictly increasing on both sides: 1-based {}:{} follows 1-based {}:{}",
                l + 1,
                r + 1,
                pl + 1,
                pr + 1
            ));
        }
        if left_map[l].is_none() {
            return Err(format!(
                "alignment anchor left line {} is omitted by ignore blank-line or ignore-pattern filters",
                l + 1
            ));
        }
        if right_map[r].is_none() {
            return Err(format!(
                "alignment anchor right line {} is omitted by ignore blank-line or ignore-pattern filters",
                r + 1
            ));
        }
        previous = Some((l, r));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn append_segment_rows(
    l_start: usize,
    l_end: usize,
    r_start: usize,
    r_end: usize,
    left_lines: &[SourceLine],
    right_lines: &[SourceLine],
    left_refs: &[&str],
    right_refs: &[&str],
    options: &TextCompareOptions,
    rows: &mut Vec<TextRow>,
    stats: &mut DiffStats,
) {
    if l_start == l_end && r_start == r_end {
        return;
    }
    let diff = TextDiff::from_slices(&left_refs[l_start..l_end], &right_refs[r_start..r_end]);
    for op in diff.ops() {
        match *op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for offset in 0..len {
                    rows.push(equal_row(
                        &left_lines[l_start + old_index + offset],
                        &right_lines[r_start + new_index + offset],
                    ));
                    stats.equal += 1;
                }
            }
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                for offset in 0..old_len {
                    rows.push(left_only_row(&left_lines[l_start + old_index + offset]));
                    stats.deleted += 1;
                }
            }
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                for offset in 0..new_len {
                    rows.push(right_only_row(&right_lines[r_start + new_index + offset]));
                    stats.inserted += 1;
                }
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                let paired = old_len.min(new_len);
                for offset in 0..paired {
                    rows.push(changed_row(
                        &left_lines[l_start + old_index + offset],
                        &right_lines[r_start + new_index + offset],
                        options,
                    ));
                    stats.changed += 1;
                }
                for offset in paired..old_len {
                    rows.push(left_only_row(&left_lines[l_start + old_index + offset]));
                    stats.deleted += 1;
                }
                for offset in paired..new_len {
                    rows.push(right_only_row(&right_lines[r_start + new_index + offset]));
                    stats.inserted += 1;
                }
            }
        }
    }
}

/// Decodes a byte slice into text, respecting UTF-8/UTF-16 byte-order marks and
/// falling back to lossy UTF-8 for unknown data.
pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let little_endian = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|chunk| {
                if little_endian {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else {
                    u16::from_be_bytes([chunk[0], chunk[1]])
                }
            })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Reads a text file and decodes it with [`decode_text`].
pub fn read_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_path(path)?;
    Ok(decode_text(&bytes))
}

/// Decodes text using the selected comparison encoding.
///
/// `Auto` preserves the existing BOM-aware, lossy-UTF-8 fallback behaviour.
/// Explicit encodings use WHATWG-compatible decoders (replacement characters
/// are shown for malformed byte sequences) and remove a decoded BOM.
pub fn decode_text_with(bytes: &[u8], choice: TextEncodingChoice) -> String {
    let Some(encoding) = choice.encoding_rs() else {
        return decode_text(bytes);
    };
    let (decoded, _, _) = encoding.decode(bytes);
    strip_bom(&decoded).to_owned()
}

/// Reads a text file using the selected comparison encoding.
pub fn read_text_with_encoding(path: &Path, choice: TextEncodingChoice) -> Result<String> {
    let bytes = std::fs::read(path).with_path(path)?;
    Ok(decode_text_with(&bytes, choice))
}

/// Text encodings that fcompare can decode and write back without guessing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl TextEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }
}

/// Detects the byte-order marks that [`decode_text`] understands. Files without
/// a BOM are treated as UTF-8.
pub fn detect_text_encoding(bytes: &[u8]) -> TextEncoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        TextEncoding::Utf8Bom
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        TextEncoding::Utf16Le
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        TextEncoding::Utf16Be
    } else {
        TextEncoding::Utf8
    }
}

fn units_from_bytes(bytes: &[u8], little_endian: bool) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect()
}

fn was_decoded_losslessly(bytes: &[u8], encoding: TextEncoding) -> bool {
    match encoding {
        TextEncoding::Utf8 => std::str::from_utf8(bytes).is_ok(),
        TextEncoding::Utf8Bom => std::str::from_utf8(&bytes[3..]).is_ok(),
        TextEncoding::Utf16Le => {
            (bytes.len() - 2).is_multiple_of(2)
                && std::char::decode_utf16(units_from_bytes(&bytes[2..], true))
                    .all(|character| character.is_ok())
        }
        TextEncoding::Utf16Be => {
            (bytes.len() - 2).is_multiple_of(2)
                && std::char::decode_utf16(units_from_bytes(&bytes[2..], false))
                    .all(|character| character.is_ok())
        }
    }
}

/// Encodes text into one of the supported formats, restoring the BOM when needed.
pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut output = Vec::with_capacity(text.len() + 3);
            output.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            output.extend_from_slice(text.as_bytes());
            output
        }
        TextEncoding::Utf16Le => {
            let mut output = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                output.extend_from_slice(&unit.to_le_bytes());
            }
            output
        }
        TextEncoding::Utf16Be => {
            let mut output = vec![0xFE, 0xFF];
            for unit in text.encode_utf16() {
                output.extend_from_slice(&unit.to_be_bytes());
            }
            output
        }
    }
}

/// Rewrites an existing text file in its original encoding and BOM style.
///
/// Files that were only readable through lossy decoding (for example, invalid
/// UTF-8 or an unterminated UTF-16 surrogate) are refused, because writing the
/// displayed text back would silently replace undecodable bytes.
pub fn write_text_preserving_encoding(path: &Path, text: &str) -> Result<()> {
    let original = std::fs::read(path).with_path(path)?;
    let encoding = detect_text_encoding(&original);
    if !was_decoded_losslessly(&original, encoding) {
        return Err(crate::Error::message(format!(
            "{} is not valid {} text; refusing to rewrite it from a decoded preview",
            path.display(),
            encoding.label()
        )));
    }
    let encoded = encode_text(text, encoding);
    std::fs::write(path, encoded).with_path(path)?;
    Ok(())
}

/// Handle to the exact bytes of a text file as they were before a hunk write.
///
/// The backup is a plain copy under fcompare's config directory. It stays on
/// disk for manual recovery even after the in-session Undo action is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextWriteBackup {
    pub target_path: PathBuf,
    pub backup_path: PathBuf,
    pub original_bytes: u64,
}

/// Suffix of the small JSON manifest written beside every text safety copy.
///
/// The manifest makes the exact original bytes discoverable after fcompare is
/// restarted. Older backup folders without a manifest are left untouched and
/// are not offered as restore points.
pub const TEXT_BACKUP_METADATA_SUFFIX: &str = ".fcompare-text-backup.json";

/// A persisted, cross-restart handle to the exact bytes saved before a text write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBackupRecord {
    pub backup: TextWriteBackup,
    pub created_at_ms: u64,
}

#[derive(Serialize, Deserialize)]
struct TextBackupManifest {
    version: u32,
    created_at_ms: u64,
    target_path: PathBuf,
    backup_path: PathBuf,
    original_bytes: u64,
}

fn text_backup_metadata_path(backup_dir: &Path) -> PathBuf {
    let name = backup_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("text-backup");
    backup_dir.with_file_name(format!("{name}{TEXT_BACKUP_METADATA_SUFFIX}"))
}

fn readable_text_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix("\\\\?\\") {
        Some(stripped) => PathBuf::from(stripped),
        None => path.to_path_buf(),
    }
}

fn absolute_text_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    readable_text_path(&absolute)
}

fn create_text_backup_dir(parent: &Path) -> Result<(PathBuf, u64)> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let stamp = u64::try_from(stamp).unwrap_or(u64::MAX);
    for attempt in 0..1000u32 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let candidate = parent.join(format!("text-backup-{stamp}{suffix}"));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok((candidate, stamp)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(Error::Io {
                    path: Some(candidate),
                    source,
                });
            }
        }
    }
    Err(Error::message(format!(
        "could not allocate a text backup folder under {}",
        parent.display()
    )))
}

/// Writes a validated hunk preview in the original encoding, first saving the
/// target file's exact original bytes under `backup_parent`.
///
/// Validation happens before any backup or target file is created: files that
/// decoded lossily are refused and the backup folder is left untouched.
pub fn write_text_preserving_encoding_with_backup(
    path: &Path,
    text: &str,
    backup_parent: &Path,
) -> Result<TextWriteBackup> {
    let original = std::fs::read(path).with_path(path)?;
    let encoding = detect_text_encoding(&original);
    if !was_decoded_losslessly(&original, encoding) {
        return Err(Error::message(format!(
            "{} is not valid {} text; refusing to rewrite it from a decoded preview",
            path.display(),
            encoding.label()
        )));
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::message(format!("{} has no file name to back up", path.display())))?;
    std::fs::create_dir_all(backup_parent).with_path(backup_parent)?;
    let (backup_dir, created_at_ms) = create_text_backup_dir(backup_parent)?;
    let backup_path = backup_dir.join(file_name);
    std::fs::write(&backup_path, &original).with_path(&backup_path)?;
    let metadata_path = text_backup_metadata_path(&backup_dir);
    let manifest = TextBackupManifest {
        version: 1,
        created_at_ms,
        target_path: absolute_text_path(path),
        backup_path: absolute_text_path(&backup_path),
        original_bytes: original.len() as u64,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| Error::message(format!("encode text backup metadata: {error}")))?;
    if let Err(error) = std::fs::write(&metadata_path, manifest_bytes) {
        let _ = std::fs::remove_dir_all(&backup_dir);
        return Err(error).with_path(&metadata_path);
    }

    let encoded = encode_text(text, encoding);
    if let Err(error) = std::fs::write(path, encoded) {
        let _ = std::fs::remove_file(&metadata_path);
        let _ = std::fs::remove_dir_all(&backup_dir);
        return Err(error).with_path(path);
    }
    Ok(TextWriteBackup {
        target_path: path.to_path_buf(),
        backup_path,
        original_bytes: original.len() as u64,
    })
}

/// List saved text restore points under `backup_parent`, newest first.
///
/// Only entries with a valid manifest, an existing backup file and a matching
/// recorded byte count are returned. Malformed, incomplete or legacy backup
/// folders are ignored; listing never changes anything on disk.
pub fn list_text_backup_records(backup_parent: &Path) -> Vec<TextBackupRecord> {
    let Ok(entries) = std::fs::read_dir(backup_parent) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let metadata_path = entry.path();
        if !metadata_path.is_file() {
            continue;
        }
        let Some(file_name) = metadata_path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(backup_name) = file_name.strip_suffix(TEXT_BACKUP_METADATA_SUFFIX) else {
            continue;
        };
        if backup_name.is_empty() || !metadata_path.with_file_name(backup_name).is_dir() {
            continue;
        }
        let Ok(raw) = std::fs::read(&metadata_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<TextBackupManifest>(&raw) else {
            continue;
        };
        if manifest.version != 1
            || manifest.created_at_ms == 0
            || manifest.target_path.as_os_str().is_empty()
            || manifest.backup_path.as_os_str().is_empty()
        {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&manifest.backup_path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() != manifest.original_bytes {
            continue;
        }
        records.push(TextBackupRecord {
            backup: TextWriteBackup {
                target_path: readable_text_path(&manifest.target_path),
                backup_path: readable_text_path(&manifest.backup_path),
                original_bytes: manifest.original_bytes,
            },
            created_at_ms: manifest.created_at_ms,
        });
    }
    records.sort_by(|left, right| {
        right
            .created_at_ms
            .cmp(&left.created_at_ms)
            .then_with(|| left.backup.backup_path.cmp(&right.backup.backup_path))
    });
    records
}

/// Return the managed text restore points that an explicit retention pass would
/// remove. Restore points are individual safety copies, newest first; the
/// newest `keep_restore_points` entries are retained. This is a pure planning
/// function and never touches the file system.
pub fn text_backup_prune_candidates(
    records: &[TextBackupRecord],
    keep_restore_points: usize,
) -> Vec<TextBackupRecord> {
    let mut ordered = records.to_vec();
    ordered.sort_by(|left, right| {
        right
            .created_at_ms
            .cmp(&left.created_at_ms)
            .then_with(|| left.backup.backup_path.cmp(&right.backup.backup_path))
    });
    ordered.into_iter().skip(keep_restore_points).collect()
}

/// Counts returned after an explicit text restore-point retention pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextPruneOutcome {
    pub removed_restore_points: usize,
    pub kept_restore_points: usize,
}

/// Permanently delete old, manifest-backed text restore points, retaining the
/// newest `keep_restore_points` entries as defined by
/// [`text_backup_prune_candidates`].
///
/// Only records with a valid manifest and an existing safety copy are
/// considered. Legacy folders and malformed manifests are left untouched.
/// Each safety-copy folder is verified to be a direct, non-symlink child of
/// `backup_parent` before removal. The folder is deleted before its manifest,
/// so an interrupted removal cannot leave a partial folder that looks
/// restorable. There is no transaction: if a later removal fails, the error
/// reports how many restore points were already removed.
pub fn prune_text_backups(
    backup_parent: &Path,
    keep_restore_points: usize,
) -> std::result::Result<TextPruneOutcome, String> {
    let parent = std::fs::canonicalize(backup_parent)
        .map_err(|error| format!("locate backup folder {}: {error}", backup_parent.display()))?;
    if !parent.is_dir() {
        return Err(format!(
            "backup location is not a folder: {}",
            backup_parent.display()
        ));
    }
    let records = list_text_backup_records(&parent);
    let candidates = text_backup_prune_candidates(&records, keep_restore_points);
    let kept_restore_points = records.len().saturating_sub(candidates.len());
    let mut removed_restore_points = 0usize;

    for record in &candidates {
        let backup_path = &record.backup.backup_path;
        let backup_folder = backup_path.parent().ok_or_else(|| {
            format!(
                "refusing to prune a text restore point without a backup folder: {}",
                backup_path.display()
            )
        })?;
        let metadata = std::fs::symlink_metadata(backup_folder).map_err(|error| {
            format!(
                "inspect text restore point {} before pruning: {error}",
                backup_folder.display()
            )
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(format!(
                "refusing to prune a text restore point that is not a real folder: {}",
                backup_folder.display()
            ));
        }
        let canonical_folder = std::fs::canonicalize(backup_folder).map_err(|error| {
            format!(
                "locate text restore point {} before pruning: {error}",
                backup_folder.display()
            )
        })?;
        if canonical_folder.parent() != Some(parent.as_path()) {
            return Err(format!(
                "refusing to prune a text restore point outside the backup folder: {}",
                backup_folder.display()
            ));
        }
        if let Err(error) = std::fs::remove_dir_all(&canonical_folder) {
            return Err(format!(
                "remove text restore point {}: {error}; {removed_restore_points} text restore point(s) were already removed",
                backup_folder.display()
            ));
        }
        let manifest_path = text_backup_metadata_path(&canonical_folder);
        match std::fs::remove_file(&manifest_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "text restore point {} was removed but its metadata could not be deleted: {error}; {removed_restore_points} text restore point(s) were already removed",
                    backup_folder.display()
                ));
            }
        }
        removed_restore_points += 1;
    }

    Ok(TextPruneOutcome {
        removed_restore_points,
        kept_restore_points,
    })
}

/// Restores the exact original bytes saved by
/// [`write_text_preserving_encoding_with_backup`].
pub fn restore_text_backup(backup: &TextWriteBackup) -> Result<()> {
    let bytes = std::fs::read(&backup.backup_path).with_path(&backup.backup_path)?;
    std::fs::write(&backup.target_path, bytes).with_path(&backup.target_path)?;
    Ok(())
}

/// Removes a UTF-8 byte-order mark if present.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Produces a standard unified diff (zero context by default is *not* used here;
/// pass the number of surrounding lines explicitly).
pub fn unified_diff(
    left: &str,
    right: &str,
    left_label: &str,
    right_label: &str,
    context: usize,
) -> String {
    let diff = TextDiff::from_lines(left, right);
    diff.unified_diff()
        .context_radius(context)
        .header(left_label, right_label)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_text_has_no_hunks() {
        let result = compare_text("alpha\nbeta\n", "alpha\nbeta\n");
        assert!(result.is_identical());
        assert!(result.hunks.is_empty());
        assert_eq!(result.stats.equal, 2);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[0].left_no, Some(1));
    }

    #[test]
    fn alignment_anchors_force_pairs_with_original_line_numbers() {
        let left = "a1\n---\na2\n---\n";
        let right = "b1\nb2\n---\nb3\n";
        let plain = compare_text(left, right);
        assert!(plain.rows.iter().any(|r| {
            r.kind == RowKind::Changed
                && r.left_no == Some(2)
                && r.right_no == Some(2)
                && r.left == "---"
                && r.right == "b2"
        }));

        let options = TextCompareOptions::default().with_alignment_anchors(vec![(1, 0)]);
        let forced = compare_text_with(left, right, &options);
        let anchor_row = forced
            .rows
            .iter()
            .find(|r| r.left == "---" && r.right == "b1")
            .expect("anchor pair present on one row");
        assert_eq!(anchor_row.kind, RowKind::Changed);
        assert_eq!(
            (anchor_row.left_no, anchor_row.right_no),
            (Some(2), Some(1))
        );
        assert!(
            !forced
                .rows
                .iter()
                .any(|r| r.left_no == Some(2) && r.right_no != Some(1))
        );
    }

    #[test]
    fn alignment_anchors_pair_matching_text_as_equal_and_skip_omitted_safely() {
        let left = "top\n\nmatch\nmid1\n";
        let right = "top\nother\nmatch\n\nmid2\n";
        // Left line 3 ("match") is 0-based index 2; right line 3 ("match") is index 2.
        let options = TextCompareOptions::default()
            .with_ignore_blank_lines(true)
            .with_alignment_anchors(vec![(2, 2), (0, 0), (99, 0)]);
        // Non-monotonic (0,0) after (2,2) and out-of-range (99,0) are skipped defensively.
        let result = compare_text_with(left, right, &options);
        let anchor = result
            .rows
            .iter()
            .find(|r| r.left == "match")
            .expect("anchor row present");
        assert_eq!(anchor.kind, RowKind::Equal);
        assert_eq!((anchor.left_no, anchor.right_no), (Some(3), Some(3)));
    }

    #[test]
    fn parse_alignment_anchors_handles_separators_and_bad_tokens() {
        assert_eq!(
            parse_alignment_anchors("").unwrap(),
            Vec::<(usize, usize)>::new()
        );
        assert_eq!(
            parse_alignment_anchors("10:12, 25:30; 4:2").unwrap(),
            vec![(9, 11), (24, 29), (3, 1)]
        );
        assert_eq!(
            parse_alignment_anchors("3:4 8:9").unwrap(),
            vec![(2, 3), (7, 8)]
        );
        for bad in ["10", "0:5", "5:0", "a:2", "2:3:4", "-1:2"] {
            assert!(
                parse_alignment_anchors(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn validate_alignment_anchors_checks_bounds_order_and_omitted_lines() {
        let left = "one\n\ntwo\nthree\n";
        let right = "a\nb\nc\n";
        let plain = TextCompareOptions::default();
        assert!(validate_alignment_anchors(left, right, &plain).is_ok());
        let valid = plain.clone().with_alignment_anchors(vec![(0, 0), (2, 2)]);
        assert!(validate_alignment_anchors(left, right, &valid).is_ok());

        let oor = plain.clone().with_alignment_anchors(vec![(4, 0)]);
        assert!(
            validate_alignment_anchors(left, right, &oor)
                .unwrap_err()
                .contains("out of range")
        );
        let non_mono = plain.clone().with_alignment_anchors(vec![(2, 0), (1, 1)]);
        assert!(
            validate_alignment_anchors(left, right, &non_mono)
                .unwrap_err()
                .contains("strictly increasing")
        );
        let dup = plain.clone().with_alignment_anchors(vec![(1, 0), (1, 1)]);
        assert!(
            validate_alignment_anchors(left, right, &dup)
                .unwrap_err()
                .contains("strictly increasing")
        );

        // Left line 2 is blank and omitted when ignore_blank_lines is enabled.
        let ignoring_blanks = TextCompareOptions::default()
            .with_ignore_blank_lines(true)
            .with_alignment_anchors(vec![(1, 1)]);
        assert!(
            validate_alignment_anchors(left, right, &ignoring_blanks)
                .unwrap_err()
                .contains("omitted")
        );

        // Serde default keeps older sessions loading cleanly.
        let decoded: TextCompareOptions = serde_json::from_str("{}").unwrap();
        assert!(decoded.alignment_anchors.is_empty());
    }

    #[test]
    fn insert_delete_and_replace_are_aligned() {
        let old = "one\ntwo\nthree\nfour\n";
        let new = "one\nTWO\nthree\nfive\nsix\n";
        let result = compare_text(old, new);
        assert_eq!(result.stats.changed, 2);
        assert_eq!(result.stats.deleted, 0);
        assert_eq!(result.stats.inserted, 1);
        assert!(!result.is_identical());
        let changed = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .unwrap();
        assert_eq!(changed.left, "two");
        assert_eq!(changed.right, "TWO");
        assert!(
            changed
                .right_segments
                .iter()
                .any(|segment| segment.changed && segment.text == "TWO")
        );
        let only_right = result
            .rows
            .iter()
            .find(|row| row.kind == RowKind::RightOnly)
            .unwrap();
        assert_eq!(only_right.right, "six");
        assert_eq!(only_right.right_no, Some(5));
    }

    #[test]
    fn blank_lines_can_be_ignored() {
        let old = "a\n\nb\n";
        let new = "a\nb\n\n\n";
        let plain = compare_text(old, new);
        assert!(!plain.is_identical());
        let options = TextCompareOptions::default().with_ignore_blank_lines(true);
        let result = compare_text_with(old, new, &options);
        assert!(result.is_identical());
        assert_eq!(result.stats.left_lines, 3);
        assert_eq!(result.stats.right_lines, 4);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[1].left_no, Some(3));
    }

    #[test]
    fn case_and_whitespace_options_work() {
        let old = "  Hello   World  \n";
        let new = "hello world\n";
        let result = compare_text_with(
            old,
            new,
            &TextCompareOptions::default()
                .with_ignore_case(true)
                .with_ignore_whitespace(true),
        );
        assert!(result.is_identical());
        assert_eq!(result.stats.equal, 1);
    }

    #[test]
    fn inline_highlights_only_changed_words() {
        let (left, right) =
            inline_segments("let value = 10;", "let value = 42;", &Default::default());
        let left_changed: String = left
            .iter()
            .filter(|s| s.changed)
            .map(|s| s.text.as_str())
            .collect();
        let right_changed: String = right
            .iter()
            .filter(|s| s.changed)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(left_changed, "10");
        assert_eq!(right_changed, "42");
    }

    #[test]
    fn eol_differences_are_optional() {
        let old = "a\r\nb\r\n";
        let new = "a\nb\n";
        assert!(compare_text(old, new).is_identical());
        let options = TextCompareOptions::default().with_ignore_line_endings(false);
        let result = compare_text_with(old, new, &options);
        assert!(!result.is_identical());
        assert_eq!(result.stats.changed, 2);
        assert!(result.rows.iter().all(TextRow::is_eol_only));
    }

    #[test]
    fn final_newline_participates_when_enabled() {
        let options = TextCompareOptions::default().with_ignore_line_endings(false);
        let result = compare_text_with("a\n", "a", &options);
        assert_eq!(result.stats.changed, 1);
        assert!(result.rows[0].is_eol_only());
    }

    #[test]
    fn hunk_navigation_wraps() {
        let result = compare_text("a\nb\nc\nd\ne\n", "a\nB\nc\nD\ne\n");
        assert_eq!(result.hunks.len(), 2);
        assert_eq!(result.next_hunk_row(None), Some(1));
        let second = result.next_hunk_row(Some(1)).unwrap();
        assert_eq!(second, 3);
        assert_eq!(result.next_hunk_row(Some(second)), Some(1));
        assert_eq!(result.previous_hunk_row(Some(1)), Some(3));
    }

    #[test]
    fn decode_utf16_and_bom() {
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("héllo".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode_text(&utf16), "héllo");
        assert_eq!(decode_text(b"\xEF\xBB\xBFabc"), "abc");
        assert_eq!(decode_text(b"plain"), "plain");
    }

    #[test]
    fn unified_diff_contains_headers() {
        let patch = unified_diff("a\nb\n", "a\nc\n", "left.txt", "right.txt", 1);
        assert!(patch.contains("--- left.txt"));
        assert!(patch.contains("+++ right.txt"));
        assert!(patch.contains("-b"));
        assert!(patch.contains("+c"));
        assert_eq!(unified_diff("same", "same", "a", "b", 3), "");
    }

    #[test]
    fn split_handles_all_line_endings() {
        let lines = split_text_lines("a\r\nb\rc\nd");
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].eol, Eol::CrLf);
        assert_eq!(lines[1].eol, Eol::Cr);
        assert_eq!(lines[2].eol, Eol::Lf);
        assert_eq!(lines[3].eol, Eol::None);
        assert_eq!(lines[3].text, "d");
        assert!(split_text_lines("").is_empty());
    }

    #[test]
    fn hunk_transfer_matches_each_side_across_multiple_hunks() {
        let left = "a\nb\nc\nd\ne\nf\ng\n";
        let right = "a\nB\nc\nd\nE\nf\ng\n";
        let original = compare_text(left, right);
        assert_eq!(original.hunks.len(), 2);

        let mut target = right.to_owned();
        for _ in 0..original.hunks.len() {
            let current = compare_text(left, &target);
            target = transfer_hunk(&current, 0, TextTransferDirection::LeftToRight).unwrap();
        }
        assert_eq!(target, left);
        assert!(compare_text(left, &target).is_identical());

        let mut target = left.to_owned();
        for _ in 0..original.hunks.len() {
            let current = compare_text(&target, right);
            target = transfer_hunk(&current, 0, TextTransferDirection::RightToLeft).unwrap();
        }
        assert_eq!(target, right);
        assert!(compare_text(&target, right).is_identical());
    }

    #[test]
    fn hunk_transfer_handles_pure_insertions_and_deletions() {
        let comp = compare_text("a\nnew\nb\n", "a\nb\n");
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::LeftToRight).unwrap(),
            "a\nnew\nb\n"
        );
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::RightToLeft).unwrap(),
            "a\nb\n"
        );

        let comp = compare_text("a\nb\n", "a\nnew\nb\n");
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::RightToLeft).unwrap(),
            "a\nnew\nb\n"
        );
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::LeftToRight).unwrap(),
            "a\nb\n"
        );
        assert!(transfer_hunk(&comp, 99, TextTransferDirection::LeftToRight).is_err());
    }

    #[test]
    fn hunk_transfer_preserves_eols_and_missing_final_newline() {
        let options = TextCompareOptions {
            ignore_line_endings: false,
            ..TextCompareOptions::default()
        };
        let left = "a\nb\r\nc";
        let right = "a\nB\nc";
        let comp = compare_text_with(left, right, &options);
        assert_eq!(comp.hunks.len(), 1);
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::LeftToRight).unwrap(),
            left
        );
        assert_eq!(
            transfer_hunk(&comp, 0, TextTransferDirection::RightToLeft).unwrap(),
            right
        );
    }

    #[test]
    fn hunk_transfer_refuses_lossy_ignored_blank_line_view() {
        let options = TextCompareOptions::default().with_ignore_blank_lines(true);
        let comp = compare_text_with("a\n\nb\nB\n", "a\nb\nX\n", &options);
        assert!(comp.stats.ignored_left_blanks > 0);
        assert!(!comp.hunks.is_empty());
        let error = transfer_hunk(&comp, 0, TextTransferDirection::LeftToRight).unwrap_err();
        assert!(error.contains("Ignore blank lines"));
    }

    #[test]
    fn line_replacement_preserves_other_text_and_mixed_line_endings() {
        let text = "alpha\r\nbeta\ngamma\rdelta";
        assert_eq!(text_line(text, 2).unwrap(), "beta");
        let updated = replace_text_line(text, 2, "BETA ✓").unwrap();
        assert_eq!(updated, "alpha\r\nBETA ✓\ngamma\rdelta");
        let updated = replace_text_line(text, 4, "DELTA").unwrap();
        assert_eq!(updated, "alpha\r\nbeta\ngamma\rDELTA");
        let updated = replace_text_line("one\n", 1, "").unwrap();
        assert_eq!(updated, "\n");
    }

    #[test]
    fn line_replacement_rejects_line_breaks_and_invalid_numbers() {
        let error = replace_text_line("a\nb\n", 1, "x\ny").unwrap_err();
        assert!(error.contains("line breaks"));
        assert!(replace_text_line("a\nb\n", 1, "x\ry").is_err());
        assert!(replace_text_line("a\nb\n", 0, "x").is_err());
        assert!(replace_text_line("a\nb\n", 3, "x").is_err());
        assert!(text_line("a\nb\n", 0).is_err());
        assert!(text_line("a\nb\n", 3).is_err());
        assert_eq!(replace_text_line("a\nb\n", 1, "x").unwrap(), "x\nb\n");
    }

    #[test]
    fn encodings_roundtrip_and_rewrites_keep_bom_style() {
        let sample = "héllo ✓\n";
        for encoding in [
            TextEncoding::Utf8,
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16Le,
            TextEncoding::Utf16Be,
        ] {
            let bytes = encode_text(sample, encoding);
            assert_eq!(detect_text_encoding(&bytes), encoding);
            assert_eq!(decode_text(&bytes), sample);
        }

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "fcompare-encoding-{}-{stamp}.txt",
            std::process::id()
        ));
        std::fs::write(&path, encode_text("old\r\n", TextEncoding::Utf16Le)).unwrap();
        write_text_preserving_encoding(&path, "new ✓\r\n").unwrap();
        let written = std::fs::read(&path).unwrap();
        assert!(written.starts_with(&[0xFF, 0xFE]));
        assert_eq!(decode_text(&written), "new ✓\r\n");

        let invalid = [0x61, 0xFF, 0x62];
        std::fs::write(&path, invalid).unwrap();
        assert!(write_text_preserving_encoding(&path, "x").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), invalid);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn text_write_backup_roundtrips_exact_bytes_and_restores() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fcompare-text-backup-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample.txt");
        let backup_parent = root.join("backups");
        let original = encode_text("old ✓\r\n", TextEncoding::Utf8Bom);
        std::fs::write(&target, &original).unwrap();

        let backup =
            write_text_preserving_encoding_with_backup(&target, "new ✓\r\n", &backup_parent)
                .unwrap();
        assert_eq!(
            std::fs::read(&target).unwrap(),
            encode_text("new ✓\r\n", TextEncoding::Utf8Bom)
        );
        assert_eq!(std::fs::read(&backup.backup_path).unwrap(), original);
        assert_eq!(backup.original_bytes, original.len() as u64);
        assert_eq!(backup.target_path, target);

        restore_text_backup(&backup).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), original);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn text_write_backup_refuses_lossy_input_without_creating_backup() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fcompare-text-backup-refuse-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("invalid.txt");
        let backup_parent = root.join("backups");
        let invalid = [0x61, 0xFF, 0x62];
        std::fs::write(&target, invalid).unwrap();

        let error =
            write_text_preserving_encoding_with_backup(&target, "x", &backup_parent).unwrap_err();
        assert!(error.to_string().contains("refusing to rewrite"));
        assert!(!backup_parent.exists());
        assert_eq!(std::fs::read(&target).unwrap(), invalid);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignore_line_patterns_omit_matching_lines_from_both_sides() {
        let options = TextCompareOptions::default()
            .with_ignore_line_patterns(vec!["Generated:*".to_owned(), "*timestamp=*".to_owned()]);
        let left = "keep\nGenerated: alpha\ntimestamp=10\nchange old\nkeep2\n";
        let right = "keep\nGenerated: beta\ntimestamp=10\nchange new\nkeep2\n";
        let comp = compare_text_with(left, right, &options);
        assert_eq!(comp.stats.changed, 1);
        assert_eq!(comp.stats.deleted, 0);
        assert_eq!(comp.stats.inserted, 0);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 2);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 2);
        assert_eq!(comp.stats.left_lines, 5);
        assert_eq!(comp.stats.right_lines, 5);
        assert_eq!(comp.rows.len(), 3);
        assert!(
            comp.rows
                .iter()
                .all(|row| !row.left.contains("Generated") && !row.left.contains("timestamp"))
        );
        let error = transfer_hunk(&comp, 0, TextTransferDirection::LeftToRight).unwrap_err();
        assert!(error.contains("Ignore line patterns"));
    }

    #[test]
    fn ignore_line_patterns_match_whole_normalized_lines() {
        let left = "identical\nid=1\nleft value\n";
        let right = "identical\nid=2\nright value\n";
        let sensitive =
            TextCompareOptions::default().with_ignore_line_patterns(vec!["ID=?".to_owned()]);
        let comp = compare_text_with(left, right, &sensitive);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 0);
        assert_eq!(comp.stats.changed, 2);

        let insensitive = sensitive.with_ignore_case(true);
        let comp = compare_text_with(left, right, &insensitive);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 1);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 1);
        assert_eq!(comp.stats.changed, 1);

        let substring =
            TextCompareOptions::default().with_ignore_line_patterns(vec!["value".to_owned()]);
        let comp = compare_text_with(left, right, &substring);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 0);
        assert_eq!(comp.stats.changed, 2);
    }

    #[test]
    fn text_backup_records_survive_listing_and_restore() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fcompare-text-backup-records-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample.txt");
        let backup_parent = root.join("backups");
        let original = encode_text("old ✓\r\n", TextEncoding::Utf8Bom);
        std::fs::write(&target, &original).unwrap();

        let first =
            write_text_preserving_encoding_with_backup(&target, "middle ✓\r\n", &backup_parent)
                .unwrap();
        let listed = list_text_backup_records(&backup_parent);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].backup, first);
        assert!(listed[0].created_at_ms > 0);

        let second =
            write_text_preserving_encoding_with_backup(&target, "new ✓\r\n", &backup_parent)
                .unwrap();
        let listed = list_text_backup_records(&backup_parent);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].backup, second);
        assert_eq!(listed[1].backup, first);
        assert!(listed[0].created_at_ms >= listed[1].created_at_ms);

        restore_text_backup(&listed[0].backup).unwrap();
        assert_eq!(
            std::fs::read(&target).unwrap(),
            encode_text("middle ✓\r\n", TextEncoding::Utf8Bom)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn text_backup_listing_ignores_malformed_and_incomplete_records() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fcompare-text-backup-listing-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample.txt");
        let backup_parent = root.join("backups");
        std::fs::write(&target, b"old\n").unwrap();
        let valid =
            write_text_preserving_encoding_with_backup(&target, "new\n", &backup_parent).unwrap();

        std::fs::write(
            backup_parent.join("text-backup-broken.fcompare-text-backup.json"),
            b"not json",
        )
        .unwrap();
        std::fs::create_dir_all(backup_parent.join("text-backup-missing")).unwrap();
        std::fs::write(
            backup_parent.join("text-backup-missing.fcompare-text-backup.json"),
            br#"{"version":1,"created_at_ms":7,"target_path":"missing-target.txt","backup_path":"missing.txt","original_bytes":3}"#,
        )
        .unwrap();
        assert_eq!(list_text_backup_records(&backup_parent).len(), 1);

        std::fs::remove_file(&valid.backup_path).unwrap();
        assert!(list_text_backup_records(&backup_parent).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn text_backup_pruning_keeps_newest_and_preserves_unmanaged_folders() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fcompare-text-backup-prune-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample.txt");
        let backup_parent = root.join("backups");
        std::fs::write(&target, "original\n").unwrap();

        for next in ["first edit\n", "second edit\n", "third edit\n"] {
            std::thread::sleep(std::time::Duration::from_millis(5));
            write_text_preserving_encoding_with_backup(&target, next, &backup_parent).unwrap();
        }
        let legacy = backup_parent.join("legacy-text-backup");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("sample.txt"), b"legacy bytes").unwrap();
        let malformed = backup_parent.join("text-backup-broken.fcompare-text-backup.json");
        std::fs::write(&malformed, b"not json").unwrap();

        let records = list_text_backup_records(&backup_parent);
        assert_eq!(records.len(), 3);
        assert!(records[0].created_at_ms > records[1].created_at_ms);
        assert!(records[1].created_at_ms > records[2].created_at_ms);
        let candidates = text_backup_prune_candidates(&records, 1);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0], records[1]);
        assert_eq!(candidates[1], records[2]);
        assert!(text_backup_prune_candidates(&records, 99).is_empty());
        assert_eq!(list_text_backup_records(&backup_parent).len(), 3);

        let outcome = prune_text_backups(&backup_parent, 1).unwrap();
        assert_eq!(outcome.removed_restore_points, 2);
        assert_eq!(outcome.kept_restore_points, 1);
        let remaining = list_text_backup_records(&backup_parent);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0], records[0]);
        assert!(remaining[0].backup.backup_path.is_file());
        for removed in &candidates {
            assert!(!removed.backup.backup_path.exists());
            assert!(
                !removed
                    .backup
                    .backup_path
                    .parent()
                    .unwrap()
                    .with_file_name(format!(
                        "{}{}",
                        removed
                            .backup
                            .backup_path
                            .parent()
                            .unwrap()
                            .file_name()
                            .unwrap()
                            .to_string_lossy(),
                        TEXT_BACKUP_METADATA_SUFFIX
                    ))
                    .exists()
            );
        }
        assert!(legacy.exists());
        assert!(malformed.exists());

        let outcome = prune_text_backups(&backup_parent, 99).unwrap();
        assert_eq!(outcome.removed_restore_points, 0);
        assert_eq!(outcome.kept_restore_points, 1);
        let outcome = prune_text_backups(&backup_parent, 0).unwrap();
        assert_eq!(outcome.removed_restore_points, 1);
        assert_eq!(outcome.kept_restore_points, 0);
        assert!(list_text_backup_records(&backup_parent).is_empty());
        assert!(legacy.exists());
        assert!(malformed.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn explicit_text_encoding_decodes_gbk_comparison_input() {
        let text = "姓名,城市\n张三,北京\n";
        let (bytes, _, had_errors) = encoding_rs::GB18030.encode(text);
        assert!(!had_errors);
        assert_eq!(decode_text_with(&bytes, TextEncodingChoice::Gb18030), text);
        assert_ne!(decode_text(&bytes), text);
        let options = TextCompareOptions::default().with_encoding(TextEncodingChoice::Gb18030);
        let round_trip: TextCompareOptions =
            serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();
        assert_eq!(round_trip.encoding, TextEncodingChoice::Gb18030);
        assert_eq!(
            TextCompareOptions::default().encoding,
            TextEncodingChoice::Auto
        );
    }

    #[test]
    fn ignore_line_regexes_omit_matching_lines_from_both_sides() {
        let options = TextCompareOptions::default().with_ignore_line_regexes(vec![
            r"^Generated \d+$".to_owned(),
            r"timestamp=\d+".to_owned(),
        ]);
        let left = "keep\nGenerated 12\ntimestamp=10\nchange old\nkeep2\n";
        let right = "keep\nGenerated 99\ntimestamp=11\nchange new\nkeep2\n";
        let comp = compare_text_with(left, right, &options);
        assert_eq!(comp.stats.changed, 1);
        assert_eq!(comp.stats.deleted, 0);
        assert_eq!(comp.stats.inserted, 0);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 2);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 2);
        assert_eq!(comp.stats.left_lines, 5);
        assert_eq!(comp.stats.right_lines, 5);
        assert_eq!(comp.rows.len(), 3);
        assert!(
            comp.rows
                .iter()
                .all(|row| !row.left.contains("Generated") && !row.left.contains("timestamp"))
        );
    }

    #[test]
    fn ignore_line_regexes_respect_ignore_case_and_combine_with_wildcards() {
        let sensitive = TextCompareOptions::default()
            .with_ignore_line_regexes(vec![r"^generated:\d+$".to_owned()]);
        let left = "keep\nGENERATED:12\nold\n";
        let right = "keep\ngenerated:99\nnew\n";
        let comp = compare_text_with(left, right, &sensitive);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 0);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 1);
        assert_eq!(comp.stats.changed, 1);
        assert_eq!(comp.stats.deleted, 1);

        let insensitive = sensitive.clone().with_ignore_case(true);
        let comp = compare_text_with(left, right, &insensitive);
        assert_eq!(comp.stats.ignored_left_pattern_lines, 1);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 1);
        assert_eq!(comp.stats.changed, 1);
        assert_eq!(comp.stats.deleted, 0);

        let combined = insensitive.with_ignore_line_patterns(vec!["*noise*".to_owned()]);
        let comp = compare_text_with(
            "keep\nnoise one\nGENERATED:12\nsame\n",
            "keep\nnoise two\ngenerated:99\nsame\n",
            &combined,
        );
        assert_eq!(comp.stats.ignored_left_pattern_lines, 2);
        assert_eq!(comp.stats.ignored_right_pattern_lines, 2);
        assert_eq!(comp.stats.equal, 2);
        assert_eq!(comp.stats.changed, 0);
    }

    #[test]
    fn invalid_ignore_line_regex_is_reported_and_round_trips_in_options() {
        assert!(validate_ignore_line_regexes(&[r"^\d+$".to_owned()]).is_ok());
        let error = validate_ignore_line_regexes(&["(".to_owned()]).unwrap_err();
        assert!(error.contains("invalid ignore line regex"));
        assert!(error.contains("("));

        let options = TextCompareOptions::default()
            .with_ignore_line_regexes(vec![r"^generated:\d+$".to_owned()]);
        let round_trip: TextCompareOptions =
            serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();
        assert_eq!(round_trip.ignore_line_regexes, options.ignore_line_regexes);
        let old: TextCompareOptions = serde_json::from_str("{}").unwrap();
        assert!(old.ignore_line_regexes.is_empty());
    }

    #[test]
    fn only_changed_rows_allocate_highlight_segments() {
        let comp = compare_text(
            "keep\nold\nleft-only\nanchor\nend\n",
            "keep\nnew\nanchor\nright-only\nend\n",
        );
        assert_eq!(comp.rows[0].kind, RowKind::Equal);
        assert!(comp.rows[0].left_segments.is_empty());
        assert!(comp.rows[0].right_segments.is_empty());
        assert!(comp.rows.iter().any(|row| row.kind == RowKind::LeftOnly));
        assert!(comp.rows.iter().any(|row| row.kind == RowKind::RightOnly));

        let changed = comp
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Changed)
            .expect("changed row");
        assert!(!changed.left_segments.is_empty());
        assert!(!changed.right_segments.is_empty());
        assert!(changed.left_segments.iter().any(|segment| segment.changed));
        assert!(changed.right_segments.iter().any(|segment| segment.changed));
        let left_text: String = changed
            .left_segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert_eq!(left_text, "old");

        for row in comp.rows.iter().filter(|row| row.kind != RowKind::Changed) {
            assert!(row.left_segments.is_empty());
            assert!(row.right_segments.is_empty());
        }
    }
}
