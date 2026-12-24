//! Report preview, full report dialog, and persistent text restore-point UI.
//!
//! These `impl FCompareApp` methods were moved out of `app.rs` without
//! changing their behavior; dialog names and state fields are unchanged.

use cpui::{FileDialog, IconName, Ui};
use fcompare_core::{
    CompareMode, Report, list_text_backup_records, prune_text_backups, restore_text_backup,
    text_backup_prune_candidates,
};

use crate::app::{FCompareApp, Results, hex_report};
use crate::config;
use crate::state::{REPORT_FORMATS, TEXT_RETENTION_OPTIONS, TextEditState, TextHistoryState, Tool};
use crate::theme::{self, Palette};

impl FCompareApp {
    pub(crate) fn report_for(&self, results: &Results) -> Report {
        let left = if self.left_path.trim().is_empty() {
            "Left".to_owned()
        } else {
            self.left_path.trim().to_owned()
        };
        let right = if self.right_path.trim().is_empty() {
            "Right".to_owned()
        } else {
            self.right_path.trim().to_owned()
        };
        match results {
            Results::Text(c) => fcompare_core::report_from_text(&left, &right, c),
            Results::Folder(c) => {
                fcompare_core::report_from_folder(c, self.session.show_only_differences)
            }
            Results::Archive(c) => {
                fcompare_core::report_from_archive(c, self.session.show_only_differences)
            }
            Results::Table(c) => fcompare_core::report_from_table(&left, &right, c),
            Results::Image(c) => fcompare_core::report_from_image(&left, &right, c),
            Results::Hex(c) => hex_report(&left, &right, c),
            Results::Mp3(c) => fcompare_core::report_from_mp3(&left, &right, c),
            Results::Version(c) => {
                fcompare_core::report_from_version(&c.left_text, &c.right_text, c)
            }
            Results::VersionRank(ranking) => fcompare_core::report_from_version_ranking(ranking),
        }
    }

    fn install_report(&mut self, report: Report) {
        self.report.report = Some(report);
        self.report.error = None;
        self.report.message = None;
        self.refresh_report_preview();
    }

    pub fn refresh_report_preview(&mut self) {
        self.report.preview = match &self.report.report {
            Some(report) => match report.render(self.report.format) {
                Ok(text) => {
                    self.report.error = None;
                    text
                }
                Err(error) => {
                    self.report.error = Some(error.to_string());
                    String::new()
                }
            },
            None => String::new(),
        };
    }

    /// Build a report from the stored results (top bar action).
    pub fn open_report(&mut self, ui: &mut Ui<'_>) {
        let Some(results) = self.results.as_ref() else {
            return;
        };
        let report = self.report_for(results);
        self.install_report(report);
        ui.open_dialog("report");
    }

    /// Same as [`open_report`](Self::open_report), but for views that are
    /// rendering a temporarily borrowed comparison while `self.results` is
    /// taken out.
    pub fn open_report_for(&mut self, ui: &mut Ui<'_>, results: &Results) {
        let report = self.report_for(results);
        self.install_report(report);
        ui.open_dialog("report");
    }

    /// Open the persistent text restore-point list. Listing manifests touches
    /// nothing on disk; the selected file is replaced only after confirmation.
    pub fn open_text_history(&mut self, ui: &mut Ui<'_>) {
        self.text_history = TextHistoryState::default();
        self.text_history.records = list_text_backup_records(&config::config_dir().join("backups"));
        ui.open_dialog("text-history");
    }

    fn restore_selected_text_history(&mut self) {
        let Some(index) = self.text_history.selected else {
            return;
        };
        let Some(record) = self.text_history.records.get(index).cloned() else {
            self.text_history.error = Some("所选文本恢复点已不存在。".to_owned());
            return;
        };
        match restore_text_backup(&record.backup) {
            Ok(()) => {
                self.text_history.error = None;
                self.text_history.acknowledged = false;
                // The in-memory stacks describe a timeline that no longer leads
                // to the restored file, so drop them before re-reading disk.
                self.text_edit = TextEditState::default();
                self.run_compare();
                self.text_history.message = Some(format!(
                    "已将 {} 个原始字节恢复到 {}。已重新比较文本文件；本会话内的撤销/重做历史已清除，其他恢复点未更改。",
                    record.backup.original_bytes,
                    record.backup.target_path.display()
                ));
            }
            Err(error) => {
                self.text_history.error = Some(format!("无法恢复文本安全副本：{error}"));
            }
        }
    }

    /// Permanently remove old manifest-backed text restore points after the
    /// explicit confirmation in the Text restore points dialog. Legacy folders
    /// without valid metadata are never touched.
    fn prune_old_text_history(&mut self) {
        let backup_parent = config::config_dir().join("backups");
        let keep_restore_points = self.text_history.keep_restore_points;
        match prune_text_backups(&backup_parent, keep_restore_points) {
            Ok(outcome) => {
                self.text_history.records = list_text_backup_records(&backup_parent);
                self.text_history.selected = None;
                self.text_history.acknowledged = false;
                self.text_history.confirm_prune = false;
                self.text_history.prune_acknowledged = false;
                self.text_history.error = None;
                self.text_history.message = Some(format!(
                    "已清理 {} 个旧文本恢复点，保留了 {} 个文本恢复点。",
                    outcome.removed_restore_points, outcome.kept_restore_points
                ));
            }
            Err(error) => {
                self.text_history.records = list_text_backup_records(&backup_parent);
                self.text_history.selected = None;
                self.text_history.acknowledged = false;
                self.text_history.confirm_prune = false;
                self.text_history.prune_acknowledged = false;
                self.text_history.message = None;
                self.text_history.error = Some(format!("无法清理旧文本恢复点：{error}"));
            }
        }
    }

    pub(crate) fn report_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("report") {
            return;
        }
        let rows = self
            .report
            .report
            .as_ref()
            .map(|r| r.rows.len())
            .unwrap_or(0);
        ui.dialog("report").title("导出比较报告").children(|ui| {
            ui.text("选择格式，查看预览，然后导出一份可分享的报告。")
                .muted();
            let mut changed = false;
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text("格式").font_semibold();
                changed |= ui
                    .select(&mut self.report.format, &REPORT_FORMATS)
                    .changed();
            });
            if changed {
                self.refresh_report_preview();
            }
            if let Some(error) = &self.report.error {
                ui.text(error).text_color(pal.rose).text_sm();
            }
            if let Some(message) = &self.report.message {
                ui.text(message).text_color(pal.green).text_sm();
            }
            ui.column()
                .w_fill()
                .h(280.0)
                .p(8.0)
                .gap(0.0)
                .bg(pal.surface_alt)
                .border(1.0, pal.border)
                .rounded(8.0)
                .children(|ui| {
                    ui.scroll().w_fill().h_fill().children(|ui| {
                        ui.text(&self.report.preview).mono().text_sm().selectable();
                    });
                });
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(format!("{rows} 行报告 · {}", self.report.format.label()))
                        .muted()
                        .text_sm();
                    ui.row().gap(8.0).children(|ui| {
                        if ui
                            .button("复制报告")
                            .icon(IconName::Copy)
                            .outline()
                            .clicked()
                        {
                            let preview = self.report.preview.clone();
                            ui.copy_text(preview);
                            self.report.message = Some("报告已复制到剪贴板。".to_owned());
                            ui.toast("报告已复制到剪贴板").success();
                        }
                        if ui.button("导出…").icon(IconName::Save).primary().clicked() {
                            let extension = self.report.format.extension();
                            let dialog = FileDialog::save_file()
                                .title("导出比较报告")
                                .file_name(format!("fcompare-report.{extension}"))
                                .filter(self.report.format.label(), &[extension]);
                            ui.show_file_dialog("report-save", dialog);
                        }
                        if ui.button("关闭").ghost().clicked() {
                            ui.close_dialog("report");
                        }
                    });
                });
        });
    }

    pub(crate) fn text_history_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-history") {
            return;
        }
        let mut restore_requested = false;
        let mut prune_requested = false;
        let mut close_requested = false;
        {
            if self.tool != Tool::Compare
                || self.session.mode != CompareMode::Text
                || !matches!(self.results.as_ref(), Some(Results::Text(_)))
            {
                ui.close_dialog("text-history");
                return;
            }
            let history = &mut self.text_history;
            ui.dialog("text-history").title("文本恢复点").children(|ui| {
                ui.text(
                    "此处列出文本编辑和写入前保存的安全副本，最新在前。恢复会用该安全副本的精确字节替换所选文件，即使重启 Fcompare 后也可恢复。其他文件和恢复点不会改变。",
                )
                .muted();
                if history.records.is_empty() {
                    ui.text("没有找到已保存的文本恢复点。")
                        .muted()
                        .text_sm();
                } else {
                    ui.text(format!("{} 个已保存的恢复点。", history.records.len()))
                        .muted()
                        .text_sm();
                    ui.column()
                        .w_fill()
                        .h(180.0)
                        .p(8.0)
                        .gap(4.0)
                        .bg(pal.surface_alt)
                        .border(1.0, pal.border)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.scroll().w_fill().h_fill().children(|ui| {
                                let records = history.records.clone();
                                for (index, record) in records.iter().enumerate() {
                                    let selected = history.selected == Some(index);
                                    let name = record
                                        .backup
                                        .target_path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| {
                                            record.backup.target_path.display().to_string()
                                        });
                                    let label = format!(
                                        "{} 文本恢复点 {:02}  ·  {}  ·  {} 字节  ·  {}",
                                        if selected { "✓" } else { "○" },
                                        index + 1,
                                        theme::format_modified(Some(record.created_at_ms)),
                                        record.backup.original_bytes,
                                        name
                                    );
                                    if ui.button(label).w_fill().outline().clicked() {
                                        history.selected = Some(index);
                                        history.acknowledged = false;
                                        history.message = None;
                                        history.error = None;
                                    }
                                }
                            });
                        });
                }
                if let Some(record) =
                    history.selected.and_then(|index| history.records.get(index))
                {
                    ui.text("已选恢复点")
                        .font_semibold()
                        .text_sm();
                    ui.text(format!(
                        "原始文件 · {}",
                        record.backup.target_path.display()
                    ))
                    .mono()
                    .text_sm()
                    .selectable();
                    ui.text(format!(
                        "安全副本 · {}",
                        record.backup.backup_path.display()
                    ))
                    .muted()
                    .text_sm()
                    .selectable();
                    ui.text(format!(
                        "恢复会写回 {} 个原始字节。恢复点之后仍会保留；本会话内文本写入的撤销/重做历史会被清除。",
                        record.backup.original_bytes
                    ))
                    .text_color(pal.amber)
                    .text_sm();
                } else {
                    ui.text(
                        "选择恢复点以查看其对应的文件和目标副本。",
                    )
                    .muted()
                    .text_sm();
                }
                ui.checkbox(
                    &mut history.acknowledged,
                    "我了解这会替换所选文件的当前内容。",
                )
                .disabled(history.selected.is_none());
                if let Some(message) = &history.message {
                    ui.text(message)
                        .text_color(pal.green)
                        .text_sm()
                        .selectable();
                }
                if let Some(error) = &history.error {
                    ui.text(error)
                        .text_color(pal.rose)
                        .text_sm()
                        .selectable();
                }
                if !history.records.is_empty() {
                    let prune_candidates = text_backup_prune_candidates(
                        &history.records,
                        history.keep_restore_points,
                    );
                    ui.text("保留数量").font_semibold().text_sm();
                    ui.row().w_fill().gap(8.0).children(|ui| {
                        if ui
                            .select(&mut history.keep_restore_points, &TEXT_RETENTION_OPTIONS)
                            .changed()
                        {
                            history.confirm_prune = false;
                            history.prune_acknowledged = false;
                            history.message = None;
                            history.error = None;
                        }
                        if prune_candidates.is_empty() {
                            ui.text("没有早于此保留数量的文本恢复点。")
                                .muted()
                                .text_sm();
                        }
                    });
                    if !prune_candidates.is_empty() {
                        if history.confirm_prune {
                            ui.text(format!(
                                "清理 {} 个旧文本恢复点吗？其安全副本文件夹和元数据将被永久删除，较新的恢复点会保留。",
                                prune_candidates.len()
                            ))
                            .text_color(pal.amber)
                            .text_sm();
                            ui.checkbox(
                                &mut history.prune_acknowledged,
                                "我了解被清理的文本恢复点会被永久删除。",
                            );
                            ui.row().gap(8.0).children(|ui| {
                                if ui
                                    .button("删除旧恢复点")
                                    .danger()
                                    .disabled(!history.prune_acknowledged)
                                    .clicked()
                                {
                                    prune_requested = true;
                                }
                                if ui.button("取消清理").ghost().clicked() {
                                    history.confirm_prune = false;
                                    history.prune_acknowledged = false;
                                }
                            });
                        } else if ui
                            .button(format!(
                                "清理 {} 个旧文本恢复点…",
                                prune_candidates.len()
                            ))
                            .outline()
                            .clicked()
                        {
                            history.confirm_prune = true;
                            history.prune_acknowledged = false;
                            history.message = None;
                            history.error = None;
                        }
                    }
                }
                let can_restore = history.selected.is_some() && history.acknowledged;
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui
                        .button("恢复文本文件")
                        .danger()
                        .disabled(!can_restore)
                        .clicked()
                    {
                        restore_requested = true;
                    }
                    if ui.button("关闭").ghost().clicked() {
                        close_requested = true;
                    }
                });
            });
        }
        if restore_requested {
            self.restore_selected_text_history();
        }
        if prune_requested {
            self.prune_old_text_history();
        }
        if close_requested {
            ui.close_dialog("text-history");
        }
    }
}
