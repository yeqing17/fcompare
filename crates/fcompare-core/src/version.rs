//! Software version comparison (Semantic Versioning precedence and natural sort).

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionScheme {
    #[default]
    Auto,
    /// Semantic Versioning 2.0.0 precedence (major.minor.patch[-pre][+build]).
    SemVer,
    /// Natural ordering: numeric runs compare numerically, text case-insensitively.
    Natural,
}

impl VersionScheme {
    pub fn label(self) -> &'static str {
        match self {
            VersionScheme::Auto => "Auto",
            VersionScheme::SemVer => "SemVer",
            VersionScheme::Natural => "Natural",
        }
    }

    pub fn resolve(self, left: &str, right: &str) -> VersionScheme {
        match self {
            VersionScheme::Auto => {
                if looks_semver(left) && looks_semver(right) {
                    VersionScheme::SemVer
                } else {
                    VersionScheme::Natural
                }
            }
            other => other,
        }
    }
}

fn looks_semver(text: &str) -> bool {
    let text = text.trim();
    let text = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(text);
    let core = text
        .split('+')
        .next()
        .unwrap_or("")
        .split('-')
        .next()
        .unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionOrdering {
    Less,
    Equal,
    Greater,
}

impl VersionOrdering {
    fn from_ordering(ordering: Ordering) -> Self {
        match ordering {
            Ordering::Less => VersionOrdering::Less,
            Ordering::Equal => VersionOrdering::Equal,
            Ordering::Greater => VersionOrdering::Greater,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            VersionOrdering::Less => "<",
            VersionOrdering::Equal => "=",
            VersionOrdering::Greater => ">",
        }
    }
}

impl fmt::Display for VersionOrdering {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionDifference {
    /// Component name such as "major", "prerelease" or "token 2".
    pub component: String,
    pub left: String,
    pub right: String,
}

impl fmt::Display for VersionDifference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} ≠ {}", self.component, self.left, self.right)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionComparison {
    pub left_text: String,
    pub right_text: String,
    pub scheme: VersionScheme,
    pub left_normalized: String,
    pub right_normalized: String,
    pub left_parts: Vec<String>,
    pub right_parts: Vec<String>,
    pub ordering: VersionOrdering,
    pub differences: Vec<VersionDifference>,
    /// For SemVer: whether both versions share the same major version.
    pub compatible: Option<bool>,
}

impl VersionComparison {
    /// True when both versions have the same precedence (SemVer build metadata
    /// and skipped separators are ignored).
    pub fn is_equivalent(&self) -> bool {
        self.ordering == VersionOrdering::Equal
    }

    pub fn is_identical_text(&self) -> bool {
        self.left_text.trim() == self.right_text.trim()
    }
}

fn error(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreId {
    Numeric(u64),
    Alpha(String),
}

impl PreId {
    fn text(&self) -> String {
        match self {
            PreId::Numeric(value) => value.to_string(),
            PreId::Alpha(value) => value.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct SemVersion {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
    build: Option<String>,
}

fn strip_v(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(rest) = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        return rest;
    }
    trimmed
}

fn parse_semver(text: &str) -> Result<SemVersion> {
    let raw = strip_v(text);
    if raw.is_empty() {
        return Err(error("empty version string"));
    }
    let (without_build, build) = match raw.split_once('+') {
        Some((left, right)) => {
            if right.is_empty() {
                return Err(error(format!("empty build metadata in version {text:?}")));
            }
            (left, Some(right.to_owned()))
        }
        None => (raw, None),
    };
    let (core, prerelease) = match without_build.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (without_build, None),
    };
    let core_parts: Vec<&str> = core.split('.').collect();
    if core_parts.is_empty() || core_parts.len() > 3 {
        return Err(error(format!(
            "SemVer requires 1 to 3 numeric components, got {core:?}"
        )));
    }
    let mut numbers = [0_u64; 3];
    for (index, part) in core_parts.iter().enumerate() {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return Err(error(format!(
                "invalid SemVer numeric component {part:?} in {text:?}"
            )));
        }
        numbers[index] = part
            .parse::<u64>()
            .map_err(|_| error(format!("numeric component out of range in {text:?}")))?;
    }
    let mut pre = Vec::new();
    if let Some(prerelease) = prerelease {
        if prerelease.is_empty() {
            return Err(error(format!("empty prerelease in version {text:?}")));
        }
        for identifier in prerelease.split('.') {
            if identifier.is_empty() {
                return Err(error(format!("empty prerelease identifier in {text:?}")));
            }
            if identifier.chars().all(|c| c.is_ascii_digit()) {
                let value = identifier
                    .parse::<u64>()
                    .map_err(|_| error(format!("prerelease number out of range in {text:?}")))?;
                pre.push(PreId::Numeric(value));
            } else if identifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                pre.push(PreId::Alpha(identifier.to_owned()));
            } else {
                return Err(error(format!(
                    "invalid prerelease identifier {identifier:?} in {text:?}"
                )));
            }
        }
    }
    Ok(SemVersion {
        major: numbers[0],
        minor: numbers[1],
        patch: numbers[2],
        pre,
        build,
    })
}

fn compare_pre(left: &[PreId], right: &[PreId]) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater, // Release > prerelease.
        (false, true) => Ordering::Less,
        (false, false) => {
            for (a, b) in left.iter().zip(right.iter()) {
                let ordering = match (a, b) {
                    (PreId::Numeric(x), PreId::Numeric(y)) => x.cmp(y),
                    (PreId::Numeric(_), PreId::Alpha(_)) => Ordering::Less,
                    (PreId::Alpha(_), PreId::Numeric(_)) => Ordering::Greater,
                    (PreId::Alpha(x), PreId::Alpha(y)) => x.cmp(y),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            left.len().cmp(&right.len())
        }
    }
}

fn compare_semver(left: &SemVersion, right: &SemVersion) -> Ordering {
    (left.major, left.minor, left.patch)
        .cmp(&(right.major, right.minor, right.patch))
        .then_with(|| compare_pre(&left.pre, &right.pre))
}

fn semver_parts(version: &SemVersion) -> Vec<String> {
    let mut parts = vec![
        version.major.to_string(),
        version.minor.to_string(),
        version.patch.to_string(),
    ];
    if !version.pre.is_empty() {
        parts.push(format!(
            "-{}",
            version
                .pre
                .iter()
                .map(PreId::text)
                .collect::<Vec<_>>()
                .join(".")
        ));
    }
    if let Some(build) = &version.build {
        parts.push(format!("+{build}"));
    }
    parts
}

fn normalize_semver(version: &SemVersion) -> String {
    let mut out = format!("{}.{}.{}", version.major, version.minor, version.patch);
    if !version.pre.is_empty() {
        out.push('-');
        out.push_str(
            &version
                .pre
                .iter()
                .map(PreId::text)
                .collect::<Vec<_>>()
                .join("."),
        );
    }
    if let Some(build) = &version.build {
        out.push('+');
        out.push_str(build);
    }
    out
}

fn compare_semver_versions(left_text: &str, right_text: &str) -> Result<VersionComparison> {
    let left = parse_semver(left_text)?;
    let right = parse_semver(right_text)?;
    let ordering = compare_semver(&left, &right);
    let mut differences = Vec::new();
    let field = |name: &str, a: String, b: String, differences: &mut Vec<VersionDifference>| {
        if a != b {
            differences.push(VersionDifference {
                component: name.to_owned(),
                left: a,
                right: b,
            });
        }
    };
    field(
        "major",
        left.major.to_string(),
        right.major.to_string(),
        &mut differences,
    );
    field(
        "minor",
        left.minor.to_string(),
        right.minor.to_string(),
        &mut differences,
    );
    field(
        "patch",
        left.patch.to_string(),
        right.patch.to_string(),
        &mut differences,
    );
    let pre_text = |version: &SemVersion| {
        version
            .pre
            .iter()
            .map(PreId::text)
            .collect::<Vec<_>>()
            .join(".")
    };
    field(
        "prerelease",
        pre_text(&left),
        pre_text(&right),
        &mut differences,
    );
    field(
        "build metadata",
        left.build.clone().unwrap_or_default(),
        right.build.clone().unwrap_or_default(),
        &mut differences,
    );
    Ok(VersionComparison {
        left_text: left_text.to_owned(),
        right_text: right_text.to_owned(),
        scheme: VersionScheme::SemVer,
        left_normalized: normalize_semver(&left),
        right_normalized: normalize_semver(&right),
        left_parts: semver_parts(&left),
        right_parts: semver_parts(&right),
        ordering: VersionOrdering::from_ordering(ordering),
        differences,
        compatible: Some(left.major == right.major),
    })
}

#[derive(Clone, Debug)]
enum NaturalToken {
    Numeric(u64),
    Alpha(String),
    NumberTooLarge(String),
}

fn natural_tokens(text: &str) -> Vec<NaturalToken> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = text.trim().chars().collect();
    let mut index = 0_usize;
    while index < chars.len() {
        if chars[index].is_ascii_digit() {
            let start = index;
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            let raw: String = chars[start..index].iter().collect();
            let trimmed = raw.trim_start_matches('0');
            let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
            tokens.push(match trimmed.parse::<u64>() {
                Ok(value) => NaturalToken::Numeric(value),
                Err(_) => NaturalToken::NumberTooLarge(trimmed.to_owned()),
            });
        } else if chars[index].is_ascii_alphabetic() {
            let start = index;
            while index < chars.len() && chars[index].is_ascii_alphabetic() {
                index += 1;
            }
            let raw: String = chars[start..index].iter().collect();
            tokens.push(NaturalToken::Alpha(raw));
        } else {
            index += 1;
        }
    }
    tokens
}

fn natural_token_text(token: &NaturalToken) -> String {
    match token {
        NaturalToken::Numeric(value) => value.to_string(),
        NaturalToken::Alpha(value) => value.clone(),
        NaturalToken::NumberTooLarge(value) => value.clone(),
    }
}

fn compare_natural_tokens(left: &NaturalToken, right: &NaturalToken) -> Ordering {
    use NaturalToken::*;
    match (left, right) {
        (Numeric(a), Numeric(b)) => a.cmp(b),
        (NumberTooLarge(a), NumberTooLarge(b)) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
        (NumberTooLarge(a), Numeric(b)) => a
            .len()
            .cmp(&b.to_string().len())
            .then_with(|| a.as_str().cmp(b.to_string().as_str())),
        (Numeric(a), NumberTooLarge(b)) => a
            .to_string()
            .len()
            .cmp(&b.len())
            .then_with(|| a.to_string().as_str().cmp(b.as_str())),
        (Alpha(a), Alpha(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Numeric(_), Alpha(_)) => Ordering::Less,
        (Alpha(_), Numeric(_)) => Ordering::Greater,
        (NumberTooLarge(_), Alpha(_)) => Ordering::Less,
        (Alpha(_), NumberTooLarge(_)) => Ordering::Greater,
    }
}

fn compare_natural_versions(left_text: &str, right_text: &str) -> Result<VersionComparison> {
    let left_tokens = natural_tokens(left_text);
    let right_tokens = natural_tokens(right_text);
    if left_tokens.is_empty() || right_tokens.is_empty() {
        return Err(error("cannot compare empty version strings"));
    }
    let mut ordering = Ordering::Equal;
    for (a, b) in left_tokens.iter().zip(right_tokens.iter()) {
        ordering = compare_natural_tokens(a, b);
        if ordering != Ordering::Equal {
            break;
        }
    }
    if ordering == Ordering::Equal {
        ordering = left_tokens.len().cmp(&right_tokens.len());
    }
    let left_parts: Vec<String> = left_tokens.iter().map(natural_token_text).collect();
    let right_parts: Vec<String> = right_tokens.iter().map(natural_token_text).collect();
    let mut differences = Vec::new();
    let common = left_parts.len().max(right_parts.len());
    for index in 0..common {
        let a = left_parts.get(index).cloned().unwrap_or_default();
        let b = right_parts.get(index).cloned().unwrap_or_default();
        if a != b {
            differences.push(VersionDifference {
                component: format!("token {}", index + 1),
                left: a,
                right: b,
            });
        }
    }
    Ok(VersionComparison {
        left_text: left_text.to_owned(),
        right_text: right_text.to_owned(),
        scheme: VersionScheme::Natural,
        left_normalized: left_parts.join("."),
        right_normalized: right_parts.join("."),
        left_parts,
        right_parts,
        ordering: VersionOrdering::from_ordering(ordering),
        differences,
        compatible: None,
    })
}

/// Compares two version strings with the chosen scheme (Auto guesses SemVer).
pub fn compare_versions(
    left_text: &str,
    right_text: &str,
    scheme: VersionScheme,
) -> Result<VersionComparison> {
    if left_text.trim().is_empty() || right_text.trim().is_empty() {
        return Err(error("version strings must not be empty"));
    }
    let scheme = scheme.resolve(left_text, right_text);
    match scheme {
        VersionScheme::SemVer => compare_semver_versions(left_text, right_text),
        VersionScheme::Natural => compare_natural_versions(left_text, right_text),
        VersionScheme::Auto => unreachable!("resolve never returns Auto"),
    }
}

/// Compares two version strings, guessing SemVer when both sides look like it.
pub fn compare_versions_auto(left_text: &str, right_text: &str) -> Result<VersionComparison> {
    compare_versions(left_text, right_text, VersionScheme::Auto)
}

/// Natural comparison helper that never fails (empty strings sort first).
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let left_tokens = natural_tokens(left);
    let right_tokens = natural_tokens(right);
    for (a, b) in left_tokens.iter().zip(right_tokens.iter()) {
        let ordering = compare_natural_tokens(a, b);
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left_tokens.len().cmp(&right_tokens.len())
}

/// One entry in an ascending version ranking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRankEntry {
    /// 1-based competition rank: equivalent versions share a rank and the next
    /// distinct version skips the occupied positions (1, 2, 2, 4).
    pub rank: usize,
    /// 0-based position in the input list.
    pub original_index: usize,
    /// The input text as provided by the caller.
    pub input: String,
    /// The normalized form used for display and diagnostics.
    pub normalized: String,
    /// Whether this entry has the same precedence as the preceding ranked entry.
    pub tied_with_previous: bool,
}

/// Ascending ranking built from the same SemVer or natural-order rules used by
/// [`compare_versions`]. Auto uses SemVer only when every input looks like
/// SemVer; otherwise it ranks the whole list with natural ordering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRanking {
    /// The concrete scheme chosen for the whole list (never Auto).
    pub scheme: VersionScheme,
    pub entries: Vec<VersionRankEntry>,
}

impl VersionRanking {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn ordering_from_version(ordering: VersionOrdering) -> Ordering {
    match ordering {
        VersionOrdering::Less => Ordering::Less,
        VersionOrdering::Equal => Ordering::Equal,
        VersionOrdering::Greater => Ordering::Greater,
    }
}

/// Sorts versions ascending and assigns competition ranks. Equivalent versions
/// keep their relative input order and share a rank. Empty lists, empty entries
/// and versions invalid for an explicitly selected scheme are rejected.
pub fn rank_versions<S: AsRef<str>>(
    versions: &[S],
    scheme: VersionScheme,
) -> Result<VersionRanking> {
    if versions.is_empty() {
        return Err(error("at least one version string is required"));
    }
    for (position, version) in versions.iter().enumerate() {
        if version.as_ref().trim().is_empty() {
            return Err(error(format!(
                "version at position {} is empty",
                position + 1
            )));
        }
    }

    let resolved = match scheme {
        VersionScheme::Auto => {
            if versions
                .iter()
                .all(|version| looks_semver(version.as_ref()))
            {
                VersionScheme::SemVer
            } else {
                VersionScheme::Natural
            }
        }
        other => other,
    };

    // Validate every entry and collect its canonical representation before
    // sorting so the comparator itself cannot fail midway through the list.
    let mut normalized = Vec::with_capacity(versions.len());
    for version in versions {
        normalized
            .push(compare_versions(version.as_ref(), version.as_ref(), resolved)?.left_normalized);
    }

    let mut order: Vec<usize> = (0..versions.len()).collect();
    order.sort_by(|&left, &right| {
        compare_versions(versions[left].as_ref(), versions[right].as_ref(), resolved)
            .map(|comparison| ordering_from_version(comparison.ordering))
            .unwrap_or(Ordering::Equal)
    });

    let mut entries = Vec::with_capacity(versions.len());
    let mut current_rank = 0_usize;
    for (position, &index) in order.iter().enumerate() {
        let tied_with_previous = if position == 0 {
            false
        } else {
            let previous = order[position - 1];
            compare_versions(
                versions[previous].as_ref(),
                versions[index].as_ref(),
                resolved,
            )?
            .is_equivalent()
        };
        if position == 0 || !tied_with_previous {
            current_rank = position + 1;
        }
        entries.push(VersionRankEntry {
            rank: current_rank,
            original_index: index,
            input: versions[index].as_ref().to_owned(),
            normalized: normalized[index].clone(),
            tied_with_previous,
        });
    }
    Ok(VersionRanking {
        scheme: resolved,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordering(left: &str, right: &str) -> VersionOrdering {
        compare_versions_auto(left, right).unwrap().ordering
    }

    #[test]
    fn semver_precedence_chain() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert_eq!(
                ordering(pair[0], pair[1]),
                VersionOrdering::Less,
                "{} < {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn numeric_components_compare_numerically() {
        assert_eq!(ordering("1.10.0", "1.2.0"), VersionOrdering::Greater);
        assert_eq!(ordering("2.0.0", "10.0.0"), VersionOrdering::Less);
        assert_eq!(ordering("1.2.3", "1.2.3"), VersionOrdering::Equal);
    }

    #[test]
    fn build_metadata_is_ignored_for_precedence() {
        let result = compare_versions("1.0.0+abc", "1.0.0+def", VersionScheme::Auto).unwrap();
        assert_eq!(result.ordering, VersionOrdering::Equal);
        assert!(result.is_equivalent());
        assert_eq!(result.scheme, VersionScheme::SemVer);
        assert_eq!(result.differences.len(), 1);
        assert_eq!(result.differences[0].component, "build metadata");
    }

    #[test]
    fn compatibility_uses_major_version() {
        let same = compare_versions("1.2.3", "1.9.0", VersionScheme::SemVer).unwrap();
        assert_eq!(same.compatible, Some(true));
        let different = compare_versions("1.9.0", "2.0.0", VersionScheme::SemVer).unwrap();
        assert_eq!(different.compatible, Some(false));
        assert_eq!(different.ordering, VersionOrdering::Less);
    }

    #[test]
    fn missing_patch_and_v_prefix_are_accepted() {
        let result = compare_versions("v1.2", "1.2.0", VersionScheme::Auto).unwrap();
        assert_eq!(result.scheme, VersionScheme::SemVer);
        assert_eq!(result.ordering, VersionOrdering::Equal);
        assert_eq!(result.left_normalized, "1.2.0");
    }

    #[test]
    fn natural_ordering_handles_numbers_in_text() {
        assert_eq!(ordering("file9.txt", "file10.txt"), VersionOrdering::Less);
        assert_eq!(
            ordering("release-1.10", "release-1.2"),
            VersionOrdering::Greater
        );
        assert_eq!(ordering("v1.0", "v1.0.1"), VersionOrdering::Less);
        let result = compare_versions("build 2", "build 10", VersionScheme::Natural).unwrap();
        assert_eq!(result.scheme, VersionScheme::Natural);
        assert_eq!(result.ordering, VersionOrdering::Less);
        assert_eq!(result.compatible, None);
        assert!(!result.differences.is_empty());
    }

    #[test]
    fn natural_sort_ordering_helper() {
        let mut items = ["v1.10", "v1.2", "v1.2.1", "v1.2a"];
        items.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(items[0], "v1.2");
        assert_eq!(items[1], "v1.2.1");
        assert_eq!(items[2], "v1.2a");
        assert_eq!(items[3], "v1.10");
    }

    #[test]
    fn invalid_semver_is_rejected() {
        assert!(compare_versions("1.x.0", "1.2.0", VersionScheme::SemVer).is_err());
        assert!(compare_versions("", "1.0.0", VersionScheme::Auto).is_err());
        assert!(compare_versions("1.0.0-", "1.0.0", VersionScheme::SemVer).is_err());
    }

    #[test]
    fn full_comparison_exposes_parts() {
        let result = compare_versions(
            "3.2.1-beta.2+sha",
            "3.2.4-beta.11+sha",
            VersionScheme::SemVer,
        )
        .unwrap();
        assert_eq!(result.ordering, VersionOrdering::Less);
        assert_eq!(result.left_parts[0], "3");
        assert!(result.right_parts[3].starts_with('-'));
        assert_eq!(
            result
                .differences
                .iter()
                .map(|d| d.component.as_str())
                .collect::<Vec<_>>(),
            vec!["patch", "prerelease"]
        );
        assert_eq!(result.differences[0].to_string(), "patch: 1 ≠ 4");
    }

    #[test]
    fn version_ranking_sorts_semver_and_groups_ties_stably() {
        let ranking = rank_versions(
            &["1.10.0", "v1.2.0", "1.2.0", "1.2.0+build", "2.0.0-rc.1"],
            VersionScheme::Auto,
        )
        .unwrap();
        assert_eq!(ranking.scheme, VersionScheme::SemVer);
        assert_eq!(ranking.len(), 5);
        assert!(!ranking.is_empty());
        let summary: Vec<_> = ranking
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.rank,
                    entry.original_index,
                    entry.input.as_str(),
                    entry.normalized.as_str(),
                    entry.tied_with_previous,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (1, 1, "v1.2.0", "1.2.0", false),
                (1, 2, "1.2.0", "1.2.0", true),
                (1, 3, "1.2.0+build", "1.2.0+build", true),
                (4, 0, "1.10.0", "1.10.0", false),
                (5, 4, "2.0.0-rc.1", "2.0.0-rc.1", false),
            ]
        );
    }

    #[test]
    fn version_ranking_falls_back_to_natural_order_for_a_mixed_list() {
        let ranking = rank_versions(
            &["item10", "Item2", "file1", "FILE1", "item2"],
            VersionScheme::Auto,
        )
        .unwrap();
        assert_eq!(ranking.scheme, VersionScheme::Natural);
        let order: Vec<_> = ranking
            .entries
            .iter()
            .map(|entry| (entry.rank, entry.original_index, entry.tied_with_previous))
            .collect();
        assert_eq!(
            order,
            vec![
                (1, 2, false),
                (1, 3, true),
                (3, 1, false),
                (3, 4, true),
                (5, 0, false),
            ]
        );
        assert_eq!(ranking.entries[0].normalized, "file.1");
        assert_eq!(ranking.entries[1].normalized, "FILE.1");
        assert_eq!(ranking.entries[2].input, "Item2");
    }

    #[test]
    fn version_ranking_rejects_empty_lists_and_invalid_entries() {
        let empty: [&str; 0] = [];
        assert_eq!(
            rank_versions(&empty, VersionScheme::Auto)
                .unwrap_err()
                .to_string(),
            "at least one version string is required"
        );
        assert_eq!(
            rank_versions(&["1.0.0", "  "], VersionScheme::Auto)
                .unwrap_err()
                .to_string(),
            "version at position 2 is empty"
        );
        assert!(rank_versions(&["1.0.0", "1.x.0"], VersionScheme::SemVer).is_err());
        assert!(rank_versions(&["1.0.0", "1.0.0-"], VersionScheme::SemVer).is_err());
    }
}
