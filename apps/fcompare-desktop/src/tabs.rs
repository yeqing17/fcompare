//! In-memory multi-tab comparison state for the desktop Compare workspace.
//!
//! The active tab's live fields stay on `FCompareApp` (so existing views need no
//! signature changes); `TabList` keeps one snapshot per tab and exposes
//! transactional insert / switch / close operations that always persist the
//! outgoing tab snapshot before returning the incoming one.

use crate::app::Results;
use fcompare_core::{CompareMode, Session};

pub const MAX_COMPARISON_TABS: usize = 8;
const TAB_TITLE_MAX_CHARS: usize = 30;

#[derive(Clone)]
pub struct ComparisonTab {
    pub session: Session,
    pub left_path: String,
    pub right_path: String,
    pub version_left: String,
    pub version_right: String,
    pub text_anchor_input: String,
    pub version_rank_descending: bool,
    pub filter: String,
    pub selected: Option<usize>,
    pub show_input: bool,
    pub last_ms: f64,
    pub results: Option<Results>,
    pub error: Option<String>,
}

impl ComparisonTab {
    pub fn blank(mode: CompareMode) -> Self {
        Self {
            session: Session {
                mode,
                ..Session::default()
            },
            left_path: String::new(),
            right_path: String::new(),
            version_left: String::new(),
            version_right: String::new(),
            text_anchor_input: String::new(),
            version_rank_descending: false,
            filter: String::new(),
            selected: None,
            show_input: true,
            last_ms: 0.0,
            results: None,
            error: None,
        }
    }

    pub fn title(&self, index: usize) -> String {
        let mode_name = mode_short_zh(self.session.mode);
        if self.session.mode == CompareMode::Version {
            if self.session.version_sort_mode {
                return format!("版本排序 #{}", index + 1);
            }
            if !self.version_left.trim().is_empty() || !self.version_right.trim().is_empty() {
                return shorten_chars(
                    &format!(
                        "版本 {}↔{}",
                        self.version_left.trim(),
                        self.version_right.trim()
                    ),
                    TAB_TITLE_MAX_CHARS,
                );
            }
        }
        let left_name = file_stem_or_name(&self.left_path);
        let right_name = file_stem_or_name(&self.right_path);
        if !left_name.is_empty() || !right_name.is_empty() {
            shorten_chars(
                &format!("{mode_name} {left_name}↔{right_name}"),
                TAB_TITLE_MAX_CHARS,
            )
        } else {
            format!("{mode_name} #{}", index + 1)
        }
    }
}

fn mode_short_zh(mode: CompareMode) -> &'static str {
    match mode {
        CompareMode::Text => "文本",
        CompareMode::Folder => "文件夹",
        CompareMode::Archive => "归档",
        CompareMode::Table => "表格",
        CompareMode::Image => "图像",
        CompareMode::Hex => "十六进制",
        CompareMode::Mp3 => "MP3",
        CompareMode::Version => "版本",
    }
}

fn file_stem_or_name(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let name = base.strip_prefix('.').map(|_| base).unwrap_or(base);
    if name.is_empty() {
        return String::new();
    }
    // Shorten `very-long-name.txt` to `very-long-name` (without extension) for compact tabs.
    name.rsplit_once('.')
        .filter(|(stem, ext)| !stem.is_empty() && ext.len() <= 5)
        .map(|(stem, _)| stem.to_owned())
        .unwrap_or_else(|| name.to_owned())
}

fn shorten_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

pub struct TabList {
    pub tabs: Vec<ComparisonTab>,
    pub active: usize,
}

impl TabList {
    pub fn new(initial: ComparisonTab) -> Self {
        Self {
            tabs: vec![initial],
            active: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn sync_active(&mut self, current: ComparisonTab) {
        let idx = self.active.min(self.tabs.len().saturating_sub(1));
        if self.tabs.is_empty() {
            self.tabs.push(current);
            self.active = 0;
        } else {
            self.tabs[idx] = current;
            self.active = idx;
        }
    }

    /// Saves `current`, appends `blank` and returns the snapshot to apply.
    pub fn insert_new(
        &mut self,
        current: ComparisonTab,
        blank: ComparisonTab,
    ) -> Option<ComparisonTab> {
        self.sync_active(current);
        if self.tabs.len() >= MAX_COMPARISON_TABS {
            return None;
        }
        self.tabs.push(blank);
        self.active = self.tabs.len() - 1;
        Some(self.tabs[self.active].clone())
    }

    /// Saves `current` and switches to `index`, returning its snapshot to apply.
    pub fn switch_to(&mut self, current: ComparisonTab, index: usize) -> Option<ComparisonTab> {
        self.sync_active(current);
        if index >= self.tabs.len() {
            return None;
        }
        self.active = index;
        Some(self.tabs[self.active].clone())
    }

    /// Saves `current`, closes tab `index` and returns the resulting active
    /// snapshot to apply. Closing the only tab resets it to `blank_last`.
    pub fn close(
        &mut self,
        current: ComparisonTab,
        index: usize,
        blank_last: ComparisonTab,
    ) -> ComparisonTab {
        if self.tabs.is_empty() || index >= self.tabs.len() {
            self.sync_active(current);
            return self.tabs[self.active].clone();
        }
        if self.tabs.len() == 1 {
            self.tabs[0] = blank_last;
            self.active = 0;
            return self.tabs[0].clone();
        }
        self.sync_active(current);
        self.tabs.remove(index);
        let new_active = if index < self.active {
            self.active - 1
        } else if index == self.active {
            index.min(self.tabs.len() - 1)
        } else {
            self.active
        };
        self.active = new_active.min(self.tabs.len() - 1);
        self.tabs[self.active].clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fcompare_core::{VersionScheme, compare_versions};

    fn sample_version_result(a: &str, b: &str) -> Option<Results> {
        Some(Results::Version(
            compare_versions(a, b, VersionScheme::SemVer).unwrap(),
        ))
    }

    #[test]
    fn tab_titles_reflect_mode_paths_versions_and_truncation() {
        let mut t = ComparisonTab::blank(CompareMode::Text);
        assert_eq!(t.title(0), "文本 #1");
        t.left_path = r"F:\src\alpha_module.rs".into();
        t.right_path = r"F:\src\beta_module.rs".into();
        assert_eq!(t.title(2), "文本 alpha_module↔beta_module");

        let long_path = format!("{}.txt", "超长文件名".repeat(12));
        t.left_path = long_path;
        assert!(t.title(0).chars().count() <= TAB_TITLE_MAX_CHARS);
        assert!(t.title(0).ends_with('…'));

        let mut v = ComparisonTab::blank(CompareMode::Version);
        v.version_left = "1.2.0".into();
        v.version_right = "1.10.0".into();
        assert_eq!(v.title(0), "版本 1.2.0↔1.10.0");
        v.session.version_sort_mode = true;
        assert_eq!(v.title(3), "版本排序 #4");
    }

    #[test]
    fn insert_and_switch_preserve_independent_tab_state() {
        let mut first = ComparisonTab::blank(CompareMode::Text);
        first.left_path = "a.txt".into();
        first.right_path = "b.txt".into();
        first.filter = "needle".into();
        first.selected = Some(3);
        first.results = sample_version_result("1.0.0", "1.1.0");

        let mut list = TabList::new(first.clone());
        let mut edited_live = first.clone();
        edited_live.filter = "updated".into();
        edited_live.session.left = Some("a.txt".into());

        let blank = ComparisonTab::blank(CompareMode::Folder);
        let second_live = list
            .insert_new(edited_live, blank)
            .expect("insert succeeds");
        assert_eq!(list.len(), 2);
        assert_eq!(list.active, 1);
        assert!(second_live.results.is_none());
        assert_eq!(list.tabs[0].filter, "updated", "outgoing tab state saved");

        // Mutate second tab without syncing and switch back to 0; first tab must
        // still keep its results and filter, and second keeps its new live edit.
        let mut second_edited = second_live;
        second_edited.filter = "second-filter".into();
        second_edited.right_path = "other".into();
        let restored_first = list.switch_to(second_edited, 0).unwrap();
        assert_eq!(restored_first.filter, "updated");
        assert!(restored_first.results.is_some());
        assert_eq!(list.active, 0);

        let restored_second = list.switch_to(restored_first, 1).unwrap();
        assert_eq!(restored_second.filter, "second-filter");
        assert_eq!(restored_second.right_path, "other");

        assert!(
            list.switch_to(restored_second, 99).is_none(),
            "out-of-range ignored"
        );
        assert_eq!(list.active, 1);
    }

    #[test]
    fn close_handles_middle_active_and_last_tab_rules() {
        let mut list = TabList::new(ComparisonTab::blank(CompareMode::Text));
        for _ in 0..3 {
            let cur = list.tabs[list.active].clone();
            list.insert_new(cur, ComparisonTab::blank(CompareMode::Hex));
        }
        assert_eq!(list.len(), 4);
        // Give each tab a distinct marker filter.
        for i in 0..4 {
            list.tabs[i].filter = format!("tab-{i}");
        }
        list.active = 2;
        let cur = list.tabs[2].clone();

        // Close tab 0 (< active): active tab 2 becomes index 1 and keeps its payload.
        let after_first = list.close(cur, 0, ComparisonTab::blank(CompareMode::Text));
        assert_eq!(list.len(), 3);
        assert_eq!(list.active, 1);
        assert_eq!(after_first.filter, "tab-2");
        assert_eq!(list.tabs[list.active].filter, "tab-2");

        // Close a tab AFTER active (index 2): active tab 2 stays unchanged at index 1.
        let after_right = list.close(after_first, 2, ComparisonTab::blank(CompareMode::Text));
        assert_eq!(list.len(), 2);
        assert_eq!(list.active, 1);
        assert_eq!(after_right.filter, "tab-2");

        // Fresh 3-tab list [m0, m1, m2] with active index 1: close active middle tab
        // selects its right neighbour (now at index 1); closing tail falls back to new tail.
        let mut middle = TabList::new(ComparisonTab::blank(CompareMode::Text));
        for _ in 0..2 {
            middle.insert_new(
                middle.tabs[middle.active].clone(),
                ComparisonTab::blank(CompareMode::Text),
            );
        }
        for i in 0..3 {
            middle.tabs[i].filter = format!("m{i}");
        }
        let active_mid = middle.switch_to(middle.tabs[2].clone(), 1).unwrap();
        let after_mid = middle.close(active_mid, 1, ComparisonTab::blank(CompareMode::Text));
        assert_eq!(middle.len(), 2);
        assert_eq!(after_mid.filter, "m2");
        assert_eq!(middle.active, 1);

        let after_tail = middle.close(after_mid, 1, ComparisonTab::blank(CompareMode::Text));
        assert_eq!(middle.len(), 1);
        assert_eq!(after_tail.filter, "m0");
        assert_eq!(middle.active, 0);

        // Closing the last remaining tab resets it to a blank tab.
        let blank = ComparisonTab::blank(CompareMode::Table);
        let reset = middle.close(after_tail, 0, blank);
        assert_eq!(middle.len(), 1);
        assert_eq!(middle.active, 0);
        assert!(reset.results.is_none());
        assert_eq!(reset.session.mode, CompareMode::Table);
        assert_eq!(middle.tabs[0].filter, "");
    }

    #[test]
    fn tab_count_cap_is_enforced() {
        let mut list = TabList::new(ComparisonTab::blank(CompareMode::Text));
        while list.len() < MAX_COMPARISON_TABS {
            let cur = list.tabs[list.active].clone();
            assert!(
                list.insert_new(cur, ComparisonTab::blank(CompareMode::Text))
                    .is_some()
            );
        }
        let cur = list.tabs[list.active].clone();
        assert!(
            list.insert_new(cur, ComparisonTab::blank(CompareMode::Text))
                .is_none()
        );
        assert_eq!(list.len(), MAX_COMPARISON_TABS);
    }
}
