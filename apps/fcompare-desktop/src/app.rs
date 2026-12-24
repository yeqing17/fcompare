//! Application state, orchestration and the desktop shell.
//!
//! The comparison engines in `fcompare-core` are pure and synchronous. This
//! module turns user intent (buttons, dialogs, shortcuts) into engine calls and
//! persists the small pieces of state that make the workbench feel like a
//! desktop application rather than a demo.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cpui::{App, Bitmap, FileDialogOutcome, IconName, Key, Scrollbar, Shortcut, Ui, Window};
use fcompare_core::{
    CompareMode, RecentFiles, Session, SessionLibrary, ViewFilter, read_text_with_encoding,
    write_report,
};

use crate::config::{self, ThemeChoice};
use crate::theme::{self, Palette};
use crate::{detail_views, views};

pub use crate::image_state::{
    ImageCache, ImageExportSide, parse_image_offset_input, parse_image_radius_input,
};

pub use crate::state::*;
pub use crate::view_helpers::*;

pub struct FCompareApp {
    pub session: Session,
    pub tab_list: crate::tabs::TabList,
    pub tool: Tool,
    pub results: Option<Results>,
    pub error: Option<String>,
    pub filter: String,
    pub selected: Option<usize>,
    pub scroll_request: Option<usize>,
    /// A Previous/Next request raised by a keyboard shortcut and consumed by
    /// the active text, folder, or archive view's filter bar in this frame.
    pub(crate) pending_nav: views::NavAction,
    /// Ctrl+F requested keyboard focus for the active result view's filter input.
    /// Consumed by `filter_bar` on the following pass.
    pub(crate) focus_filter: bool,
    pub theme: ThemeChoice,
    pub applied_theme: Option<ThemeChoice>,
    pub recent: RecentFiles,
    pub saved_library: SessionLibrary,
    pub saved_sessions: SavedSessionsState,
    pub logo: Option<Bitmap>,
    pub left_path: String,
    pub right_path: String,
    pub version_left: String,
    pub version_right: String,
    /// Presentation-only direction for the batch version ranking view.
    pub version_rank_descending: bool,
    pub show_input: bool,
    /// Beyond Compare-style focused workspace: the navigation sidebar can be
    /// folded away so the two comparison panes get the whole window.
    pub nav_open: bool,
    pub last_ms: f64,
    pub generation: u64,
    pub merge: MergeState,
    pub report: ReportState,
    pub image: ImageCache,
    pub text_anchor_input: String,
    pub mp3_cover: Mp3CoverCache,
    pub sync: SyncState,
    pub sync_history: SyncHistoryState,
    pub text_edit: TextEditState,
    pub text_history: TextHistoryState,
    /// The archive entry whose read-only content preview dialog is open.
    pub archive_preview: Option<ArchivePreviewState>,
    /// An archive entry waiting for a user-chosen export destination.
    pub archive_export: Option<PendingArchiveExport>,
    /// An archive waiting for a user-chosen empty destination folder.
    pub archive_extract_all: Option<PendingArchiveExtractAll>,
    /// Outcome banner for the most recent archive extraction in this view.
    pub archive_message: Option<String>,
    pub archive_error: Option<String>,
    /// Unified diff waiting for the native Save dialog to choose a destination.
    pub pending_patch: Option<String>,
    /// An embedded MP3 cover waiting for the native Save dialog.
    pub pending_mp3_cover: Option<PendingMp3CoverExport>,
    pub mp3_export_message: Option<String>,
    pub mp3_export_error: Option<String>,
    /// Feedback from the Explorer context-menu install/uninstall buttons.
    pub explorer_message: Option<String>,
}

impl FCompareApp {
    pub fn new() -> Self {
        let session = config::load_session();
        let text_anchor_input = format_alignment_anchors_input(&session.text.alignment_anchors);
        let theme = config::load_theme();
        let recent = config::load_recent();
        let saved_library = config::load_saved_sessions();
        let left_path = session
            .left
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let right_path = session
            .right
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let logo = Bitmap::from_png(include_bytes!("../assets/icon-128.png")).ok();
        let mut app = Self {
            session,
            tab_list: crate::tabs::TabList::new(crate::tabs::ComparisonTab::blank(
                CompareMode::Text,
            )),
            tool: Tool::Compare,
            results: None,
            error: None,
            filter: String::new(),
            selected: None,
            scroll_request: None,
            pending_nav: views::NavAction::None,
            focus_filter: false,
            theme,
            applied_theme: None,
            recent,
            saved_library,
            saved_sessions: SavedSessionsState::default(),
            logo,
            left_path,
            right_path,
            version_left: String::new(),
            version_right: String::new(),
            version_rank_descending: false,
            show_input: true,
            nav_open: true,
            last_ms: 0.0,
            generation: 0,
            merge: MergeState::default(),
            report: ReportState::default(),
            image: ImageCache::default(),
            text_anchor_input,
            mp3_cover: Mp3CoverCache::default(),
            sync: SyncState::default(),
            sync_history: SyncHistoryState::default(),
            text_edit: TextEditState::default(),
            text_history: TextHistoryState::default(),
            archive_preview: None,
            archive_export: None,
            archive_extract_all: None,
            archive_message: None,
            archive_error: None,
            pending_patch: None,
            pending_mp3_cover: None,
            mp3_export_message: None,
            mp3_export_error: None,
            explorer_message: None,
        };
        if let Some(request) = crate::explorer::startup_request() {
            match request {
                crate::explorer::StartupRequest::Compare { left, right } => {
                    let mode = crate::explorer::guess_mode(left, right);
                    app.session = Session {
                        mode,
                        left: Some(left.clone()),
                        right: Some(right.clone()),
                        ..Session::default()
                    };
                    app.left_path = left.display().to_string();
                    app.right_path = right.display().to_string();
                    app.run_compare();
                }
                crate::explorer::StartupRequest::MissingLeft { right } => {
                    app.session = Session::default();
                    app.left_path.clear();
                    app.right_path = right.display().to_string();
                    app.results = None;
                    app.error = Some("尚未选择左侧文件：请先在资源管理器中右键一个文件，选择“选择左侧文件用于 Fcompare 比较”。".into());
                    app.show_input = true;
                }
            }
        }
        app.tab_list = crate::tabs::TabList::new(app.capture_tab_snapshot());
        app
    }

    fn sync_theme(&mut self, ui: &mut Ui<'_>) {
        if self.applied_theme != Some(self.theme) {
            ui.set_appearance(self.theme.appearance());
            self.applied_theme = Some(self.theme);
        }
    }

    pub fn persist_session(&self) {
        let _ = self.session.save(&config::session_path());
    }

    pub fn capture_tab_snapshot(&self) -> crate::tabs::ComparisonTab {
        crate::tabs::ComparisonTab {
            session: self.session.clone(),
            left_path: self.left_path.clone(),
            right_path: self.right_path.clone(),
            version_left: self.version_left.clone(),
            version_right: self.version_right.clone(),
            text_anchor_input: self.text_anchor_input.clone(),
            version_rank_descending: self.version_rank_descending,
            filter: self.filter.clone(),
            selected: self.selected,
            show_input: self.show_input,
            last_ms: self.last_ms,
            results: self.results.clone(),
            error: self.error.clone(),
        }
    }

    pub fn apply_tab_snapshot(&mut self, tab: crate::tabs::ComparisonTab) {
        self.session = tab.session;
        self.left_path = tab.left_path;
        self.right_path = tab.right_path;
        self.version_left = tab.version_left;
        self.version_right = tab.version_right;
        self.text_anchor_input = tab.text_anchor_input;
        self.version_rank_descending = tab.version_rank_descending;
        self.filter = tab.filter;
        self.selected = tab.selected;
        self.show_input = tab.show_input;
        self.last_ms = tab.last_ms;
        self.results = tab.results;
        self.error = tab.error;
        self.tool = Tool::Compare;
        // Per-tab view state / safety caches must never leak across tabs.
        self.scroll_request = None;
        self.pending_nav = views::NavAction::None;
        self.focus_filter = false;
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_extract_all = None;
        self.archive_message = None;
        self.archive_error = None;
        // Force image preview bitmaps to rebuild for the newly active tab while
        // keeping the shared offset text fields aligned with its session.
        self.generation = self.generation.wrapping_add(1);
        self.image.generation = 0;
        self.image.offset_x_text = self.session.image.offset_x.to_string();
        self.image.offset_y_text = self.session.image.offset_y.to_string();
        self.image.search_radius_text = self.session.image.offset_search_radius.to_string();
    }

    pub fn add_comparison_tab(&mut self) -> bool {
        self.tool = Tool::Compare;
        let current = self.capture_tab_snapshot();
        let mode = current.session.mode;
        let blank = crate::tabs::ComparisonTab::blank(mode);
        if let Some(next) = self.tab_list.insert_new(current, blank) {
            self.apply_tab_snapshot(next);
            self.persist_session();
            true
        } else {
            self.error = Some(format!(
                "最多同时打开 {} 个比较标签；可先关闭不用的标签。",
                crate::tabs::MAX_COMPARISON_TABS
            ));
            false
        }
    }

    pub fn switch_comparison_tab(&mut self, index: usize) {
        let current = self.capture_tab_snapshot();
        if let Some(next) = self.tab_list.switch_to(current, index) {
            self.apply_tab_snapshot(next);
            self.persist_session();
        }
    }

    pub fn close_comparison_tab(&mut self, index: usize) {
        let current = self.capture_tab_snapshot();
        let mode = current.session.mode;
        let next = self
            .tab_list
            .close(current, index, crate::tabs::ComparisonTab::blank(mode));
        self.apply_tab_snapshot(next);
        self.persist_session();
    }

    pub fn switch_mode(&mut self, mode: CompareMode) {
        self.tool = Tool::Compare;
        if self.session.mode != mode {
            self.session.mode = mode;
            self.results = None;
            self.error = None;
            self.sync = SyncState::default();
            self.sync_history = SyncHistoryState::default();
            self.text_edit = TextEditState::default();
            self.text_history = TextHistoryState::default();
            self.text_history = TextHistoryState::default();
            self.archive_preview = None;
            self.archive_export = None;
            self.archive_extract_all = None;
            self.archive_message = None;
            self.archive_error = None;
            self.pending_mp3_cover = None;
            self.mp3_export_message = None;
            self.mp3_export_error = None;
            self.filter.clear();
            self.selected = None;
            self.scroll_request = None;
            self.show_input = true;
            self.persist_session();
        } else if self.results.is_none() {
            self.show_input = true;
        }
    }

    pub fn activate_merge(&mut self) {
        self.tool = Tool::Merge;
        self.nav_open = false;
        self.error = None;
        self.sync = SyncState::default();
        self.sync_history = SyncHistoryState::default();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
    }

    /// Swap the two sides of the current editor. Does not re-run the compare;
    /// callers that are viewing results follow this with `run_compare`.
    pub fn swap_inputs(&mut self) {
        if self.tool == Tool::Merge {
            std::mem::swap(&mut self.merge.left, &mut self.merge.right);
            self.merge.clear_result();
            self.merge.message = Some("已交换左右输入。请运行合并以刷新结果。".into());
        } else if self.session.mode == CompareMode::Version {
            std::mem::swap(&mut self.version_left, &mut self.version_right);
        } else {
            std::mem::swap(&mut self.left_path, &mut self.right_path);
        }
        self.selected = None;
        self.scroll_request = None;
        self.filter.clear();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
    }

    fn path_pair(&self) -> Result<(PathBuf, PathBuf), String> {
        let left = self.left_path.trim();
        let right = self.right_path.trim();
        if left.is_empty() || right.is_empty() {
            return Err("比较前请先选择左侧和右侧的输入。".into());
        }
        Ok((PathBuf::from(left), PathBuf::from(right)))
    }

    fn perform_compare(&self) -> Result<Results, String> {
        let mode = self.session.mode;
        if mode == CompareMode::Version {
            if self.session.version_sort_mode {
                let items = parse_version_list_input(&self.session.version_list);
                let ranking = fcompare_core::rank_versions(&items, self.session.version_scheme)
                    .map_err(|e| e.to_string())?;
                return Ok(Results::VersionRank(ranking));
            }
            let comparison = fcompare_core::compare_versions(
                &self.version_left,
                &self.version_right,
                self.session.version_scheme,
            )
            .map_err(|e| e.to_string())?;
            return Ok(Results::Version(comparison));
        }
        let (left, right) = self.path_pair()?;
        match mode {
            CompareMode::Text => {
                fcompare_core::validate_ignore_line_regexes(
                    &self.session.text.ignore_line_regexes,
                )?;
                let encoding = self.session.text.encoding;
                let left_text =
                    read_text_with_encoding(&left, encoding).map_err(|e| e.to_string())?;
                let right_text =
                    read_text_with_encoding(&right, encoding).map_err(|e| e.to_string())?;
                fcompare_core::validate_alignment_anchors(
                    &left_text,
                    &right_text,
                    &self.session.text,
                )?;
                let comparison =
                    fcompare_core::compare_text_with(&left_text, &right_text, &self.session.text);
                Ok(Results::Text(comparison))
            }
            CompareMode::Folder => {
                let comparison =
                    fcompare_core::compare_folders(&left, &right, &self.session.folder)
                        .map_err(|e| e.to_string())?;
                Ok(Results::Folder(comparison))
            }
            CompareMode::Archive => {
                let comparison =
                    fcompare_core::compare_archives(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Archive(comparison))
            }
            CompareMode::Table => {
                let comparison =
                    fcompare_core::compare_table_files(&left, &right, &self.session.table)
                        .map_err(|e| e.to_string())?;
                Ok(Results::Table(comparison))
            }
            CompareMode::Image => {
                let comparison = fcompare_core::compare_images(&left, &right, &self.session.image)
                    .map_err(|e| e.to_string())?;
                Ok(Results::Image(comparison))
            }
            CompareMode::Hex => {
                let comparison =
                    fcompare_core::compare_hex_files(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Hex(comparison))
            }
            CompareMode::Mp3 => {
                let comparison =
                    fcompare_core::compare_mp3(&left, &right).map_err(|e| e.to_string())?;
                Ok(Results::Mp3(Box::new(comparison)))
            }
            CompareMode::Version => unreachable!("handled above"),
        }
    }

    /// Run the current comparison synchronously. The inputs are small enough in
    /// the common case for this to feel instant; the status says how long it
    /// took for the cases that are not.
    pub fn run_compare(&mut self) {
        self.error = None;
        self.text_edit.message = None;
        self.text_edit.error = None;
        self.text_edit.pending = None;
        self.text_edit.line_draft = None;
        self.text_edit.pending_patch_apply = None;
        self.text_edit.patch_error = None;
        self.pending_patch = None;
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_mp3_cover = None;
        self.mp3_export_message = None;
        self.mp3_export_error = None;
        let mode = self.session.mode;
        let started = Instant::now();
        match self.perform_compare() {
            Ok(results) => {
                self.last_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.version_rank_descending = false;
                let had_results = self.results.is_some();
                if mode != CompareMode::Version {
                    let left = PathBuf::from(self.left_path.trim());
                    let right = PathBuf::from(self.right_path.trim());
                    self.session.left = Some(left.clone());
                    self.session.right = Some(right.clone());
                    self.recent.add(left, right, mode);
                    config::save_recent(&self.recent);
                }
                self.results = Some(results);
                self.error = None;
                self.show_input = false;
                self.selected = None;
                self.scroll_request = None;
                self.filter.clear();
                self.generation = self.generation.wrapping_add(1);
                // Drop the mode sidebar on the first result so the panes get
                // the full width. "Tools" in the title bar brings it back.
                if !had_results {
                    self.nav_open = false;
                }
                self.persist_session();
            }
            Err(message) => {
                self.last_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.results = None;
                self.error = Some(message);
                self.show_input = true;
                self.selected = None;
                self.scroll_request = None;
            }
        }
    }

    pub fn run_merge(&mut self) {
        if self.merge.base.trim().is_empty()
            && self.merge.left.trim().is_empty()
            && self.merge.right.trim().is_empty()
        {
            self.merge.clear_result();
            self.merge.message = Some("合并前请输入或加载基准、左侧和右侧文本。".into());
            return;
        }
        let outcome =
            fcompare_core::merge_three_way(&self.merge.base, &self.merge.left, &self.merge.right);
        self.merge.output = outcome.text.clone();
        self.merge.conflicts = outcome.conflicts;
        self.merge.ran = true;
        self.merge.choices = vec![None; outcome.conflicts];
        self.merge.resolved = None;
        self.merge.manual_result = None;
        self.merge.edit_draft = None;
        self.merge.message = Some(format!(
            "{} 处冲突 · 结果共 {} 行",
            outcome.conflicts,
            outcome.text.lines().count(),
        ));
    }

    fn load_merge_file(&mut self, which: MergeText, path: &Path) {
        match fcompare_core::read_text(path) {
            Ok(text) => {
                match which {
                    MergeText::Base => self.merge.base = text,
                    MergeText::Left => self.merge.left = text,
                    MergeText::Right => self.merge.right = text,
                }
                self.merge.clear_result();
                self.merge.message = Some(format!("Loaded {}", path.display()));
            }
            Err(error) => {
                self.merge.message = Some(error.to_string());
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let mut chosen_mode = None;
        let mut chosen_merge = false;
        ui.scroll()
            .w_fill()
            .h_fill()
            .p(14.0)
            .gap(8.0)
            .scrollbar(Scrollbar::Auto)
            .children(|ui| {
                ui.row().gap(10.0).items_center().children(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.image(logo).size(36.0, 36.0).alt("Fcompare app icon");
                    }
                    ui.column().gap(0.0).children(|ui| {
                        ui.text("Fcompare").font_bold().text_size(18.0);
                        ui.text("featherweight compare").muted().text_sm();
                    });
                });

                ui.column().w_fill().h(6.0).children(|_| {});

                ui.text("比较模式").muted().text_sm().font_semibold();

                for mode in CompareMode::ALL {
                    let active = self.tool == Tool::Compare && self.session.mode == mode;
                    let element = ui
                        .button(views::mode_label_zh(mode))
                        .icon(mode_icon(mode))
                        .w_fill();
                    let clicked = if active {
                        element.primary().clicked()
                    } else {
                        element.ghost().clicked()
                    };
                    if clicked {
                        chosen_mode = Some(mode);
                    }
                }

                ui.column().w_fill().h(4.0).children(|_| {});
                ui.text("工具").muted().text_sm().font_semibold();

                let active = self.tool == Tool::Merge;
                let element = ui.button("三方合并").icon(IconName::GitMerge).w_fill();
                let clicked = if active {
                    element.primary().clicked()
                } else {
                    element.ghost().clicked()
                };
                if clicked {
                    chosen_merge = true;
                }

                ui.separator();

                ui.column()
                    .w_fill()
                    .p(10.0)
                    .gap(4.0)
                    .bg(pal.accent_soft)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.text("轻量级比较工作台")
                            .text_sm()
                            .font_semibold()
                            .text_color(pal.accent);
                        ui.text("八种比较引擎、三方合并，本地原生运行，快速可靠。")
                            .text_sm()
                            .muted();
                    });
            });

        if let Some(mode) = chosen_mode {
            self.switch_mode(mode);
        }
        if chosen_merge {
            self.activate_merge();
        }
    }

    fn topbar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let title = if self.tool == Tool::Merge {
            "三方合并"
        } else {
            views::mode_label_zh(self.session.mode)
        };
        let description = if self.tool == Tool::Merge {
            "以共同祖先为基准合并左右两方；冲突会明确标记，等待处理。"
        } else {
            views::mode_description_zh(self.session.mode)
        };
        let compact = !self.nav_open;
        let mut toggle_nav = false;
        ui.row()
            .w_fill()
            .px(if compact { 14.0 } else { 22.0 })
            .py(if compact { 7.0 } else { 12.0 })
            .gap(10.0)
            .items_center()
            .justify_between()
            .bg(pal.surface)
            .children(|ui| {
                ui.row().gap(10.0).items_center().children(|ui| {
                    if ui
                        .button("菜单")
                        .icon(IconName::Menu)
                        .outline()
                        .small()
                        .clicked()
                    {
                        toggle_nav = true;
                    }
                    if compact && let Some(logo) = &self.logo {
                        ui.image(logo).size(26.0, 26.0).alt("Fcompare app icon");
                    }
                    ui.column()
                        .gap(if compact { 0.0 } else { 2.0 })
                        .children(|ui| {
                            ui.text(title)
                                .font_bold()
                                .text_size(if compact { 17.0 } else { 20.0 });
                            if !compact {
                                ui.text(description).muted().text_sm();
                            }
                        });
                });
                ui.row().gap(6.0).items_center().children(|ui| {
                    if self.tool == Tool::Compare
                        && ui
                            .button("会话…")
                            .icon(IconName::Clock)
                            .ghost()
                            .small()
                            .clicked()
                    {
                        self.saved_sessions.confirm_delete = None;
                        self.saved_sessions.message = None;
                        self.saved_sessions.error = None;
                        ui.open_dialog("saved-sessions");
                    }
                    if self.tool == Tool::Compare && self.results.is_some() {
                        if ui
                            .button(if self.show_input {
                                "隐藏输入"
                            } else {
                                "编辑输入"
                            })
                            .icon(IconName::Edit)
                            .ghost()
                            .small()
                            .clicked()
                        {
                            self.show_input = !self.show_input;
                        }
                        if ui
                            .button("报告")
                            .icon(IconName::FileText)
                            .outline()
                            .small()
                            .clicked()
                        {
                            self.open_report(ui);
                        }
                    }
                    let icon = match self.theme {
                        ThemeChoice::System => IconName::Settings,
                        ThemeChoice::Light => IconName::Sun,
                        ThemeChoice::Dark => IconName::Moon,
                    };
                    if ui
                        .button(self.theme.label_zh())
                        .icon(icon)
                        .ghost()
                        .small()
                        .clicked()
                    {
                        self.theme = self.theme.next();
                        self.applied_theme = None;
                        config::save_theme(self.theme);
                    }
                    if ui
                        .button("关于")
                        .icon(IconName::Info)
                        .ghost()
                        .small()
                        .clicked()
                    {
                        ui.open_dialog("about");
                    }
                });
            });
        ui.column().w_fill().h(1.0).bg(pal.border).children(|_| {});
        if toggle_nav {
            self.nav_open = !self.nav_open;
        }
    }

    fn workspace(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if self.tool == Tool::Compare {
            self.comparison_tab_bar(ui, pal);
        }
        self.workspace_body(ui, pal);
    }

    fn comparison_tab_bar(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        let mut switch_to: Option<usize> = None;
        let mut close_idx: Option<usize> = None;
        let mut want_new = false;
        let active = self
            .tab_list
            .active
            .min(self.tab_list.len().saturating_sub(1));
        let tab_count = self.tab_list.len();
        ui.row()
            .w_fill()
            .gap(6.0)
            .p(6.0)
            .items_center()
            .bg(pal.surface_alt)
            .children(|ui| {
                ui.text("会话标签").muted().text_sm();
                for (i, tab) in self.tab_list.tabs.iter().enumerate() {
                    let title = tab.title(i);
                    let label = if i == active {
                        format!("● {title}")
                    } else {
                        title
                    };
                    let button = ui
                        .button(label)
                        .small()
                        .tooltip("切换到该比较标签；每个标签独立保存输入、选项、结果和筛选");
                    let clicked = if i == active {
                        button.primary().clicked()
                    } else {
                        button.outline().clicked()
                    };
                    if clicked {
                        switch_to = Some(i);
                    }
                    if ui
                        .button("×")
                        .small()
                        .ghost()
                        .tooltip("关闭此比较标签（Ctrl+W）")
                        .clicked()
                    {
                        close_idx = Some(i);
                    }
                }
                if tab_count < crate::tabs::MAX_COMPARISON_TABS
                    && ui
                        .button("＋ 新标签")
                        .small()
                        .outline()
                        .tooltip("新建一个比较标签（Ctrl+T），快捷键同浏览器/编辑器习惯")
                        .clicked()
                {
                    want_new = true;
                }
                ui.text(format!("{tab_count}/{}", crate::tabs::MAX_COMPARISON_TABS))
                    .muted()
                    .text_sm();
            });
        if let Some(idx) = switch_to {
            self.switch_comparison_tab(idx);
        } else if let Some(idx) = close_idx {
            self.close_comparison_tab(idx);
        } else if want_new {
            self.add_comparison_tab();
        }
    }

    fn workspace_body(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if self.tool == Tool::Merge {
            detail_views::merge_view(ui, self, pal);
            return;
        }
        if self.results.is_none() {
            ui.scroll()
                .w_fill()
                .h_fill()
                .p(22.0)
                .gap(16.0)
                .scrollbar(Scrollbar::Auto)
                .children(|ui| {
                    views::welcome(ui, self, pal);
                    views::input_card(ui, self, pal);
                    if let Some(error) = self.error.clone() {
                        ui.column()
                            .w_fill()
                            .p(12.0)
                            .rounded(12.0)
                            .bg(pal.rose_soft)
                            .children(|ui| {
                                ui.text(error).text_color(pal.rose).text_sm();
                            });
                    }
                });
            return;
        }

        if self.show_input {
            ui.column()
                .w_fill()
                .children(|ui| views::input_card(ui, self, pal));
        }

        let old = self.results.take();
        if let Some(results) = old.as_ref() {
            ui.column()
                .w_fill()
                .h_fill()
                .children(|ui| views::results_view(ui, self, results, pal));
        }
        // A button inside the results may have run a new comparison (swap,
        // re-compare, retry). Keep that fresh result; otherwise put the old
        // comparison back so the next frame can keep showing it.
        if self.results.is_none() {
            self.results = old;
        }
    }

    // ------------------------------------------------------------------ dialogs

    fn merge_result_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("merge-edit") {
            return;
        }
        let Some(mut draft) = self.merge.edit_draft.take() else {
            ui.close_dialog("merge-edit");
            return;
        };
        let original = self.merge.preview_text().to_owned();
        let mut apply = false;
        let mut cancel = false;
        ui.dialog("merge-edit")
            .title("编辑合并结果")
            .children(|ui| {
                ui.text("编辑完整的结果文本。应用更改只会更新预览；要写入文件请使用“保存结果…”。")
                    .muted();
                ui.text_input(&mut draft).multiline(18).mono().w_fill();
                let markers = fcompare_core::merge::count_conflict_markers(&draft);
                let changed = draft != original;
                ui.text(format!(
                    "{} 行 · {} 个字符 · {} · {}",
                    draft.lines().count(),
                    draft.chars().count(),
                    if markers == 0 {
                        "无冲突标记".to_owned()
                    } else if markers == 1 {
                        "剩余 1 个冲突标记".to_owned()
                    } else {
                        format!("剩余 {markers} 个冲突标记")
                    },
                    if changed { "已修改" } else { "未修改" }
                ))
                .muted()
                .text_sm();
                if markers > 0 {
                    ui.text("编辑后的结果仍包含冲突标记；保存时会将其作为普通文本保留。")
                        .text_sm()
                        .text_color(pal.amber);
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("应用后将替换生成的预览。更改冲突选择或重置输入会丢弃手动编辑。")
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("应用编辑")
                                .icon(IconName::Save)
                                .primary()
                                .disabled(!changed)
                                .clicked()
                            {
                                apply = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });
        if apply {
            self.merge.manual_result = Some(draft);
            self.merge.message =
                Some("已将手动编辑应用到合并结果。准备好后请保存或丢弃编辑。".into());
            ui.close_dialog("merge-edit");
        } else if cancel {
            self.merge.edit_draft = None;
            ui.close_dialog("merge-edit");
        } else {
            self.merge.edit_draft = Some(draft);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        self.report_dialog(ui, pal);
        self.sync_dialog(ui, pal);
        self.sync_history_dialog(ui, pal);
        self.text_history_dialog(ui, pal);
        self.text_transfer_dialog(ui, pal);
        self.text_edit_dialog(ui, pal);
        self.line_edit_dialog(ui, pal);
        self.merge_result_edit_dialog(ui, pal);
        self.patch_apply_dialog(ui, pal);
        self.archive_preview_dialog(ui, pal);
        self.saved_sessions_dialog(ui, pal);
        self.about_dialog(ui);
    }

    fn handle_file_dialogs(&mut self, ui: &mut Ui<'_>) {
        // Dropping files on the window is a shortcut to filling both inputs.
        let dropped = ui.dropped_files().to_vec();
        if !dropped.is_empty()
            && self.tool == Tool::Compare
            && self.session.mode != CompareMode::Version
        {
            if dropped.len() >= 2 {
                self.left_path = dropped[0].display().to_string();
                self.right_path = dropped[1].display().to_string();
                self.show_input = false;
                self.run_compare();
            } else {
                self.left_path = dropped[0].display().to_string();
                self.show_input = true;
                self.results = None;
                self.error = None;
            }
        }

        let picked_left = ui
            .file_dialog_result("pick-left")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = picked_left {
            self.left_path = path.display().to_string();
            self.error = None;
            self.results = None;
            self.show_input = true;
            self.selected = None;
            self.filter.clear();
            if !self.right_path.trim().is_empty() && self.session.mode != CompareMode::Version {
                self.run_compare();
            }
        }
        let picked_right = ui
            .file_dialog_result("pick-right")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = picked_right {
            self.right_path = path.display().to_string();
            self.error = None;
            self.results = None;
            self.show_input = true;
            self.selected = None;
            self.filter.clear();
            if !self.left_path.trim().is_empty() && self.session.mode != CompareMode::Version {
                self.run_compare();
            }
        }

        let merge_pick = [
            ("merge-base", MergeText::Base),
            ("merge-left", MergeText::Left),
            ("merge-right", MergeText::Right),
        ];
        for (key, which) in merge_pick {
            let path = ui
                .file_dialog_result(key)
                .and_then(|paths| paths.first().cloned());
            if let Some(path) = path {
                self.load_merge_file(which, &path);
            }
        }

        let report_path = ui
            .file_dialog_result("report-save")
            .and_then(|paths| paths.first().cloned());
        if let (Some(path), Some(report)) = (report_path, self.report.report.as_ref()) {
            match write_report(&path, report, self.report.format) {
                Ok(()) => {
                    self.report.error = None;
                    self.report.message = Some(format!("Report exported to {}", path.display()));
                    ui.close_dialog("report");
                }
                Err(error) => {
                    self.report.error = Some(error.to_string());
                }
            }
        }

        match ui.file_dialog_outcome("patch-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.write_pending_patch(&path);
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.pending_patch = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.pending_patch = None;
                self.text_edit.error =
                    Some("Could not open the system Save dialog for the patch.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("patch-open") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.prepare_patch_apply(ui, &path);
                }
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.text_edit.error =
                    Some("Could not open the system Open dialog for the patch.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("archive-extract") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_archive_export(&path);
                } else {
                    self.archive_export = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.archive_export = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.archive_export = None;
                self.archive_error = Some(
                    "Could not open the system Save dialog to extract the archive entry.".into(),
                );
            }
            _ => {}
        }

        match ui.file_dialog_outcome("archive-extract-all") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_archive_extract_all(&path);
                } else {
                    self.archive_extract_all = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.archive_extract_all = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.archive_extract_all = None;
                self.archive_error =
                    Some("Could not open the system folder picker to extract the archive.".into());
            }
            _ => {}
        }

        match ui.file_dialog_outcome("image-diff-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_diff_map_export(&path);
                } else {
                    self.image.pending_diff_png = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.image.pending_diff_png = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.image.pending_diff_png = None;
                self.image.diff_export_error = Some(format!(
                    "无法打开系统保存对话框来导出{}。",
                    self.image.pending_export_label
                ));
            }
            _ => {}
        }

        match ui.file_dialog_outcome("mp3-cover-save") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first().cloned() {
                    self.finish_mp3_cover_export(&path);
                } else {
                    self.pending_mp3_cover = None;
                }
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.pending_mp3_cover = None;
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.pending_mp3_cover = None;
                self.mp3_export_error = Some("无法打开系统保存对话框来导出内嵌封面。".into());
            }
            _ => {}
        }

        let merge_save = ui
            .file_dialog_result("merge-save")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = merge_save {
            let write_result = std::fs::write(&path, self.merge.save_text());
            match write_result {
                Ok(()) => {
                    self.merge.message = Some(if self.merge.manual_result.is_some() {
                        format!("Edited merge result written to {}", path.display())
                    } else if self.merge.resolved.is_some() {
                        format!("Resolved merge written to {}", path.display())
                    } else {
                        format!("Merged output written to {}", path.display())
                    });
                }
                Err(error) => {
                    self.merge.message = Some(format!("无法写入 {}：{error}", path.display()));
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ui: &mut Ui<'_>) {
        self.pending_nav = views::NavAction::None;
        self.focus_filter = false;
        if ui.is_dialog_open("report")
            || ui.is_dialog_open("sync")
            || ui.is_dialog_open("sync-history")
            || ui.is_dialog_open("text-transfer")
            || ui.is_dialog_open("text-edit")
            || ui.is_dialog_open("line-edit")
            || ui.is_dialog_open("text-history")
            || ui.is_dialog_open("merge-edit")
            || ui.is_dialog_open("patch-apply")
            || ui.is_dialog_open("archive-preview")
            || ui.is_dialog_open("saved-sessions")
            || ui.is_dialog_open("about")
        {
            return;
        }
        if ui.shortcut_pressed(Shortcut::new(Key::F5)) {
            if self.tool == Tool::Merge {
                self.run_merge();
            } else {
                self.run_compare();
            }
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('r')) {
            self.run_compare();
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('t')) {
            self.add_comparison_tab();
        } else if self.tool == Tool::Compare && ui.shortcut_pressed(Shortcut::command('w')) {
            self.close_comparison_tab(self.tab_list.active);
        } else if self.tool == Tool::Compare
            && matches!(
                self.results,
                Some(
                    Results::Text(_)
                        | Results::Folder(_)
                        | Results::Archive(_)
                        | Results::Table(_)
                        | Results::Hex(_)
                )
            )
        {
            let filter_shortcut = if ui.shortcut_pressed(Shortcut::command('1')) {
                Some(ViewFilter::All)
            } else if ui.shortcut_pressed(Shortcut::command('2')) {
                Some(ViewFilter::Differences)
            } else if ui.shortcut_pressed(Shortcut::command('3')) {
                Some(ViewFilter::Same)
            } else if ui.shortcut_pressed(Shortcut::command('4')) {
                Some(ViewFilter::Context)
            } else if ui.shortcut_pressed(Shortcut::command('5')) {
                Some(ViewFilter::Minor)
            } else {
                None
            };
            if let Some(filter) = filter_shortcut
                && self.session.view_filter != filter
            {
                self.session.view_filter = filter;
                self.session.show_only_differences = filter.is_differences_only();
                self.selected = None;
                self.scroll_request = None;
                self.persist_session();
            }
            if ui.shortcut_pressed(Shortcut::command('f')) {
                self.focus_filter = true;
            } else if ui.shortcut_pressed(Shortcut::new(Key::F8)) {
                self.pending_nav = views::NavAction::Next;
            } else if ui.shortcut_pressed(Shortcut::new(Key::F8).shift()) {
                self.pending_nav = views::NavAction::Previous;
            } else if ui.key_pressed(Key::Down) {
                self.pending_nav = views::NavAction::RowNext;
            } else if ui.key_pressed(Key::Up) {
                self.pending_nav = views::NavAction::RowPrevious;
            } else if ui.key_pressed(Key::Home) {
                self.pending_nav = views::NavAction::RowFirst;
            } else if ui.key_pressed(Key::End) {
                self.pending_nav = views::NavAction::RowLast;
            } else if ui.key_pressed(Key::PageDown) {
                self.pending_nav = views::NavAction::RowPageNext;
            } else if ui.key_pressed(Key::PageUp) {
                self.pending_nav = views::NavAction::RowPagePrevious;
            }
        }
    }
}

impl Default for FCompareApp {
    fn default() -> Self {
        Self::new()
    }
}

impl App for FCompareApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.sync_theme(ui);
        let pal = theme::palette(ui.theme().is_dark());
        ui.row().w_fill().h_fill().children(|ui| {
            if self.nav_open {
                ui.column()
                    .w(226.0)
                    .h_fill()
                    .bg(pal.surface)
                    .children(|ui| self.sidebar(ui, &pal));
            }
            ui.column()
                .w_fill()
                .h_fill()
                .bg(pal.background)
                .children(|ui| {
                    self.topbar(ui, &pal);
                    self.workspace(ui, &pal);
                });
        });
        self.dialogs(ui, &pal);
        self.handle_file_dialogs(ui);
        self.handle_shortcuts(ui);
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        self.persist_session();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_state::{default_image_export_filename, encode_image_export};
    use fcompare_core::ConflictChoice;

    #[test]
    fn alignment_anchor_draft_formats_one_based_and_validates_pairs() {
        let pairs = vec![(0_usize, 4_usize), (11, 13)];
        let formatted = format_alignment_anchors_input(&pairs);
        assert_eq!(formatted, "1:5, 12:14");
        assert_eq!(
            fcompare_core::parse_alignment_anchors(&formatted).unwrap(),
            pairs
        );
        assert!(fcompare_core::parse_alignment_anchors("5:0").is_err());
        assert!(fcompare_core::parse_alignment_anchors("5").is_err());
    }

    #[test]
    fn image_offset_and_radius_inputs_validate_bounds_and_empty_values() {
        assert_eq!(parse_image_offset_input(""), Some(0));
        assert_eq!(parse_image_offset_input(" -12 "), Some(-12));
        assert_eq!(parse_image_offset_input("0"), Some(0));
        assert_eq!(
            parse_image_offset_input("2048"),
            Some(fcompare_core::MAX_IMAGE_OFFSET)
        );
        assert_eq!(parse_image_offset_input("-2049"), None);
        assert_eq!(parse_image_offset_input("abc"), None);
        assert_eq!(parse_image_offset_input("-"), None);

        assert_eq!(parse_image_radius_input("16"), Some(16));
        assert_eq!(parse_image_radius_input("0"), Some(0));
        assert_eq!(
            parse_image_radius_input("128"),
            Some(fcompare_core::MAX_OFFSET_SEARCH_RADIUS)
        );
        assert_eq!(parse_image_radius_input("129"), None);
        assert_eq!(parse_image_radius_input(""), None);

        let cache = ImageCache::default();
        assert_eq!(cache.offset_x_text, "0");
        assert_eq!(cache.search_radius_text, "16");
    }
    #[test]
    fn version_list_input_accepts_lines_and_comma_separated_single_row() {
        assert_eq!(
            parse_version_list_input(" 1.10.0 \r\n\n v1.2.0\napp 2.1 \n"),
            vec!["1.10.0", "v1.2.0", "app 2.1"]
        );
        assert_eq!(
            parse_version_list_input("1.10.0, 1.2.0 ,2.0.0-rc.1,,"),
            vec!["1.10.0", "1.2.0", "2.0.0-rc.1"]
        );
        assert!(parse_version_list_input("\n  \n").is_empty());
    }

    #[test]
    fn image_export_left_right_diff_crop_and_formats_encode_expected_outputs() {
        use fcompare_core::{ImageCompareOptions, ImageExportFormat};
        let left = fcompare_core::RawImage::new(6, 4, vec![255; 6 * 4 * 4]);
        let right = fcompare_core::RawImage::new(6, 4, vec![128; 6 * 4 * 4]);
        let comp = fcompare_core::image_compare::compare_raw_images(
            &left,
            &right,
            &ImageCompareOptions::default().with_offset(2, 0),
        );
        assert_eq!((comp.stats.canvas_width, comp.stats.canvas_height), (8, 4));

        for (side, expected_name_part) in [
            (ImageExportSide::Left, "image-left"),
            (ImageExportSide::Right, "image-right"),
            (ImageExportSide::Diff, "image-diff"),
        ] {
            let (bytes, label) =
                encode_image_export(&comp, side, " 2,1,3,2 ", ImageExportFormat::Png)
                    .expect("cropped PNG export succeeds");
            assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
            assert_eq!(
                u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
                3
            );
            assert_eq!(
                u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
                2
            );
            assert!(!label.is_empty());
            let name = default_image_export_filename(side, ImageExportFormat::Jpeg);
            assert!(name.contains(expected_name_part), "{name}");
            assert!(name.ends_with(".jpg"), "{name}");
        }

        let (webp, _) =
            encode_image_export(&comp, ImageExportSide::Diff, "", ImageExportFormat::WebP).unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        let (jpg, _) =
            encode_image_export(&comp, ImageExportSide::Left, "", ImageExportFormat::Jpeg).unwrap();
        assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF]);

        for bad_crop in ["bad", "0,0,0,2", "6,0,4,2", "0,3,2,2"] {
            assert!(
                encode_image_export(
                    &comp,
                    ImageExportSide::Left,
                    bad_crop,
                    ImageExportFormat::Png
                )
                .is_err(),
                "crop {bad_crop} should fail"
            );
        }
    }

    #[test]
    fn visible_rank_entries_keeps_tie_groups_intact_when_descending() {
        let versions = ["v1.2.0", "1.10.0", "1.2.0", "2.0.0-rc.1", "1.2.0+build"];
        let ranking =
            fcompare_core::rank_versions(&versions, fcompare_core::VersionScheme::SemVer).unwrap();
        let ascending = visible_rank_entries(&ranking, false);
        assert_eq!(ascending[0].input, "v1.2.0");
        assert_eq!(ascending[4].rank, 5);

        let descending = visible_rank_entries(&ranking, true);
        let order: Vec<&str> = descending.iter().map(|e| e.input.as_str()).collect();
        assert_eq!(
            order,
            vec!["2.0.0-rc.1", "1.10.0", "v1.2.0", "1.2.0", "1.2.0+build"]
        );
        let tied: Vec<bool> = descending.iter().map(|e| e.tied_with_previous).collect();
        assert_eq!(tied, vec![false, false, false, true, true]);
        let ranks: Vec<usize> = descending.iter().map(|e| e.rank).collect();
        assert_eq!(ranks, vec![5, 4, 1, 1, 1]);

        let tsv = version_ranking_tsv(&ranking, true);
        let tsv_lines: Vec<&str> = tsv.lines().collect();
        assert_eq!(tsv_lines.len(), 6);
        assert!(tsv_lines[0].starts_with("名次\t原序号\t版本"));
        assert!(tsv_lines[1].starts_with("5\t4\t2.0.0-rc.1\t"));
        assert!(tsv_lines[4].ends_with("\t是"));
    }

    #[test]
    fn merge_state_requires_a_choice_for_every_conflict() {
        let outcome = fcompare_core::merge_three_way(
            "alpha\nbeta\ngamma\n",
            "alpha\nLEFT\ngamma\n",
            "alpha\nRIGHT\ngamma\n",
        );
        let mut state = MergeState {
            output: outcome.text.clone(),
            conflicts: outcome.conflicts,
            ran: true,
            choices: vec![None; outcome.conflicts],
            ..MergeState::default()
        };
        assert_eq!(state.conflicts, 1);
        state.rebuild_resolution();
        assert!(state.resolved.is_none());
        assert_eq!(state.save_text(), outcome.text);

        state.choices[0] = Some(ConflictChoice::Left);
        state.rebuild_resolution();
        assert_eq!(state.resolved.as_deref(), Some("alpha\nLEFT\ngamma\n"));
        assert_eq!(state.save_text(), "alpha\nLEFT\ngamma\n");

        state.choices[0] = Some(ConflictChoice::Both);
        state.rebuild_resolution();
        assert_eq!(state.save_text(), "alpha\nLEFT\nRIGHT\ngamma\n");

        state.choices[0] = None;
        state.rebuild_resolution();
        assert!(state.resolved.is_none());
        assert_eq!(state.save_text(), outcome.text);

        state.clear_result();
        assert!(!state.ran);
        assert!(state.output.is_empty());
        assert!(state.choices.is_empty());
        assert!(state.resolved.is_none());
    }

    #[test]
    fn merge_manual_result_wins_until_choices_or_inputs_change() {
        let outcome = fcompare_core::merge_three_way(
            "alpha\nbeta\ngamma\n",
            "alpha\nLEFT\ngamma\n",
            "alpha\nRIGHT\ngamma\n",
        );
        let mut state = MergeState {
            output: outcome.text.clone(),
            conflicts: outcome.conflicts,
            ran: true,
            choices: vec![None; outcome.conflicts],
            ..MergeState::default()
        };
        // Manual edits also work while conflicts are undecided: this is how a
        // user can hand-write a resolution instead of picking a side.
        state.manual_result = Some("hand-edited\n".into());
        assert_eq!(state.preview_text(), "hand-edited\n");
        assert_eq!(state.save_text(), "hand-edited\n");

        // Choosing a conflict regenerates the result and must drop stale edits.
        state.choices[0] = Some(ConflictChoice::Left);
        state.rebuild_resolution();
        assert!(state.manual_result.is_none());
        assert_eq!(state.preview_text(), "alpha\nLEFT\ngamma\n");

        state.manual_result = Some("revised by hand\n".into());
        state.choices[0] = None;
        state.rebuild_resolution();
        assert!(state.manual_result.is_none());
        assert!(state.resolved.is_none());
        assert_eq!(state.preview_text(), outcome.text);

        state.manual_result = Some("draft\n".into());
        state.clear_result();
        assert!(state.manual_result.is_none());
        assert_eq!(state.preview_text(), "");
    }
}
