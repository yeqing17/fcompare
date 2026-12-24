//! Text editing, hunk transfer, patch apply, and undo/redo dialogs.
//!
//! These `impl FCompareApp` methods were moved out of `app.rs` without
//! changing their behavior; the dialog names and state fields are unchanged.

use std::path::{Path, PathBuf};

use cpui::{FileDialog, IconName, Ui};
use fcompare_core::{
    TextComparison, TextTransferDirection, TextWriteBackup, apply_unified_patch,
    restore_text_backup, transfer_hunk, write_text_preserving_encoding_with_backup,
};

use crate::app::FCompareApp;
use crate::config;
use crate::state::*;
use crate::theme::Palette;

impl FCompareApp {
    /// Build a reviewable replacement for one hunk. Nothing is written until the
    /// user confirms in the `text-transfer` dialog.
    pub fn open_hunk_transfer_preview(
        &mut self,
        ui: &mut Ui<'_>,
        comparison: &TextComparison,
        hunk_index: usize,
        direction: TextTransferDirection,
    ) {
        self.text_edit.error = None;
        let target_text = if direction.target_is_right() {
            &self.right_path
        } else {
            &self.left_path
        };
        let target_path = PathBuf::from(target_text.trim());
        if target_path.as_os_str().is_empty() {
            self.text_edit.error = Some("目标文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match transfer_hunk(comparison, hunk_index, direction) {
            Ok(preview) => {
                self.text_edit.pending = Some(PendingHunkTransfer {
                    hunk_index,
                    direction,
                    target_path,
                    preview,
                });
                ui.open_dialog("text-transfer");
            }
            Err(error) => self.text_edit.error = Some(error),
        }
    }

    /// Open a full-file editor for one side of the current text comparison.
    /// Nothing is written until the draft is confirmed in the `text-edit` dialog.
    pub fn open_text_draft(&mut self, ui: &mut Ui<'_>, side: TextEditSide) {
        self.text_edit.error = None;
        let raw_path = if side == TextEditSide::Left {
            &self.left_path
        } else {
            &self.right_path
        };
        let path = PathBuf::from(raw_path.trim());
        if path.as_os_str().is_empty() {
            self.text_edit.error = Some("文本文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match fcompare_core::read_text(&path) {
            Ok(original) => {
                let encoding = std::fs::read(&path)
                    .map(|bytes| {
                        fcompare_core::detect_text_encoding(&bytes)
                            .label()
                            .to_owned()
                    })
                    .unwrap_or_else(|_| "UTF-8".to_owned());
                self.text_edit.draft = Some(TextDraft {
                    side,
                    path,
                    buffer: original.clone(),
                    original,
                    encoding,
                });
                ui.open_dialog("text-edit");
            }
            Err(error) => {
                self.text_edit.error = Some(format!("无法打开 {}：{error}", path.display()));
            }
        }
    }

    /// Open a one-line editor for the selected text difference row. The line is
    /// read again from disk so that the draft reflects the real file before save.
    pub fn open_line_draft(&mut self, ui: &mut Ui<'_>, side: TextEditSide, line_no: usize) {
        self.text_edit.error = None;
        let raw_path = if side == TextEditSide::Left {
            &self.left_path
        } else {
            &self.right_path
        };
        let path = PathBuf::from(raw_path.trim());
        if path.as_os_str().is_empty() {
            self.text_edit.error = Some("文本文件路径为空。请先选择两个文本文件。".into());
            return;
        }
        match fcompare_core::read_text(&path) {
            Ok(original) => match fcompare_core::text_line(&original, line_no) {
                Ok(line) => {
                    let encoding = std::fs::read(&path)
                        .map(|bytes| {
                            fcompare_core::detect_text_encoding(&bytes)
                                .label()
                                .to_owned()
                        })
                        .unwrap_or_else(|_| "UTF-8".to_owned());
                    self.text_edit.line_draft = Some(LineDraft {
                        side,
                        path,
                        line_no,
                        original,
                        original_line: line.clone(),
                        buffer: line,
                        encoding,
                    });
                    ui.open_dialog("line-edit");
                }
                Err(error) => {
                    self.text_edit.error = Some(format!(
                        "无法打开 {} 的第 {line_no} 行：{error}",
                        path.display()
                    ));
                }
            },
            Err(error) => {
                self.text_edit.error = Some(format!("无法打开 {}：{error}", path.display()));
            }
        }
    }

    /// Build a unified diff from the two current text inputs and ask the user
    /// where to save it. The patch is written by `handle_file_dialogs` only
    /// after the native Save dialog returns a path.
    pub fn open_patch_export(&mut self, ui: &mut Ui<'_>) {
        self.text_edit.error = None;
        let left_label = self.left_path.trim();
        let right_label = self.right_path.trim();
        let left = fcompare_core::read_text(Path::new(left_label));
        let right = fcompare_core::read_text(Path::new(right_label));
        match (left, right) {
            (Ok(left), Ok(right)) => {
                self.pending_patch = Some(fcompare_core::unified_diff(
                    &left,
                    &right,
                    left_label,
                    right_label,
                    3,
                ));
                let dialog = FileDialog::save_file()
                    .title("保存统一补丁")
                    .file_name("fcompare.patch")
                    .filter("统一补丁", &["patch", "diff"]);
                ui.show_file_dialog("patch-save", dialog);
            }
            (Err(error), _) | (_, Err(error)) => {
                self.text_edit.error = Some(format!("无法生成统一补丁：{error}"));
            }
        }
    }

    pub(crate) fn write_pending_patch(&mut self, path: &Path) {
        let Some(patch) = self.pending_patch.take() else {
            return;
        };
        match std::fs::write(path, patch) {
            Ok(()) => {
                self.text_edit.error = None;
                self.text_edit.message = Some(format!("统一补丁已保存到 {}", path.display()));
            }
            Err(error) => {
                self.text_edit.error = Some(format!("无法写入 {}：{error}", path.display()));
            }
        }
    }

    /// Ask the user for a unified diff to apply to the current text pair.
    pub fn open_patch_import(&mut self, ui: &mut Ui<'_>) {
        self.text_edit.error = None;
        self.text_edit.patch_error = None;
        let dialog = FileDialog::open_file()
            .title("打开统一补丁")
            .filter("统一补丁", &["patch", "diff"]);
        ui.show_file_dialog("patch-open", dialog);
    }

    /// Read a patch from disk, try it against both sides, and show a preview
    /// of the first file it applies to. Nothing is written until confirmation.
    pub(crate) fn prepare_patch_apply(&mut self, ui: &mut Ui<'_>, patch_path: &Path) {
        self.text_edit.error = None;
        self.text_edit.patch_error = None;
        self.text_edit.pending_patch_apply = None;
        let patch = match std::fs::read_to_string(patch_path) {
            Ok(patch) => patch,
            Err(error) => {
                self.text_edit.error =
                    Some(format!("无法读取补丁 {}：{error}", patch_path.display()));
                return;
            }
        };
        let left_path = PathBuf::from(self.left_path.trim());
        let right_path = PathBuf::from(self.right_path.trim());
        let mut matches = Vec::new();
        let mut problems = Vec::new();
        for (side, path) in [
            (TextEditSide::Left, &left_path),
            (TextEditSide::Right, &right_path),
        ] {
            match fcompare_core::read_text(path).and_then(|text| apply_unified_patch(&text, &patch))
            {
                Ok(outcome) => matches.push((side, path.clone(), outcome)),
                Err(error) => problems.push(format!("{}: {error}", side.label())),
            }
        }
        let both_sides_match = matches.len() > 1;
        let Some((side, target_path, outcome)) = matches.into_iter().next() else {
            self.text_edit.error = Some(format!(
                "Could not apply {} to either text file — {}",
                patch_path.display(),
                problems.join(" · ")
            ));
            return;
        };
        self.text_edit.pending_patch_apply = Some(PendingPatchApply {
            side,
            target_path,
            preview: outcome.text,
            stats: outcome.stats,
            both_sides_match,
        });
        ui.open_dialog("patch-apply");
    }

    pub(crate) fn text_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-edit") {
            return;
        }
        let Some(mut draft) = self.text_edit.draft.take() else {
            ui.close_dialog("text-edit");
            return;
        };
        let error = self.text_edit.error.clone();
        let original = draft.original.clone();
        let title = format!("编辑{}文本", draft.side.label());
        let path_label = draft.path.display().to_string();
        let encoding = draft.encoding.clone();
        let mut save = false;
        let mut cancel = false;

        ui.dialog("text-edit").title(title).children(|ui| {
            ui.text("编辑完整文件文本。按下“保存文本”前不会写入磁盘。")
                .muted();
            ui.text(format!("文件 · {path_label}"))
                .mono()
                .text_sm()
                .selectable();
            ui.text_input(&mut draft.buffer)
                .multiline(16)
                .mono()
                .w_fill();
            let changed = draft.buffer != original;
            ui.text(format!(
                "{} · {} 行 · {} 个字符{}",
                encoding,
                draft.buffer.lines().count(),
                draft.buffer.chars().count(),
                if changed {
                    " · 已修改"
                } else {
                    " · 未修改"
                }
            ))
            .muted()
            .text_sm();
            if let Some(error) = &error {
                ui.text(error).text_color(pal.rose).text_sm();
            }
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text("保存时会按原始编码写入整个文件，并先保存一份安全副本。")
                        .muted()
                        .text_sm();
                    ui.row().gap(8.0).children(|ui| {
                        if ui
                            .button("保存文本")
                            .icon(IconName::Save)
                            .primary()
                            .disabled(!changed)
                            .clicked()
                        {
                            save = true;
                        }
                        if ui.button("取消").ghost().clicked() {
                            cancel = true;
                        }
                    });
                });
        });

        if save {
            let backup_parent = config::config_dir().join("backups");
            match write_text_preserving_encoding_with_backup(
                &draft.path,
                &draft.buffer,
                &backup_parent,
            ) {
                Ok(backup) => {
                    ui.close_dialog("text-edit");
                    self.text_edit.error = None;
                    let side_label = draft.side.label();
                    self.run_compare();
                    self.record_text_write(backup);
                    self.text_edit.message = Some(format!(
                        "已保存编辑后的{side_label}文本，并重新比较了文本文件。"
                    ));
                }
                Err(error) => {
                    self.text_edit.error =
                        Some(format!("无法保存 {}：{error}", draft.path.display()));
                    self.text_edit.draft = Some(draft);
                }
            }
        } else if cancel {
            self.text_edit.error = None;
            self.text_edit.draft = None;
            ui.close_dialog("text-edit");
        } else {
            self.text_edit.draft = Some(draft);
        }
    }

    pub(crate) fn line_edit_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("line-edit") {
            return;
        }
        let Some(mut draft) = self.text_edit.line_draft.take() else {
            ui.close_dialog("line-edit");
            return;
        };
        let error = self.text_edit.error.clone();
        let line_no = draft.line_no;
        let original_line = draft.original_line.clone();
        let original_text = draft.original.clone();
        let path_label = draft.path.display().to_string();
        let encoding = draft.encoding.clone();
        let side_label = draft.side.label();
        let mut save = false;
        let mut cancel = false;
        ui.dialog("line-edit")
            .title(format!("编辑{side_label}第 {line_no} 行"))
            .children(|ui| {
                ui.text(format!(
                    "只编辑{side_label}第 {line_no} 行；其他行、换行符和文件编码均保持不变。"
                ))
                .muted();
                ui.text(format!("文件 · {path_label} · {encoding}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text_input(&mut draft.buffer).w_fill().mono();
                let changed = draft.buffer != original_line;
                ui.text(format!(
                    "第 {line_no} 行 · {} 个字符{}",
                    draft.buffer.chars().count(),
                    if changed {
                        " · 已修改"
                    } else {
                        " · 未修改"
                    }
                ))
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("会先保存安全副本；替换该行后会重新比较两个文件。")
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("保存行")
                                .icon(IconName::Save)
                                .primary()
                                .disabled(!changed)
                                .clicked()
                            {
                                save = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if save {
            match fcompare_core::replace_text_line(&original_text, line_no, &draft.buffer) {
                Ok(new_text) => {
                    let backup_parent = config::config_dir().join("backups");
                    match write_text_preserving_encoding_with_backup(
                        &draft.path,
                        &new_text,
                        &backup_parent,
                    ) {
                        Ok(backup) => {
                            ui.close_dialog("line-edit");
                            self.text_edit.error = None;
                            self.text_edit.line_draft = None;
                            self.run_compare();
                            self.record_text_write(backup);
                            self.text_edit.message = Some(format!(
                                "已保存编辑后的{side_label}第 {line_no} 行，并重新比较了文本文件。"
                            ));
                        }
                        Err(error) => {
                            self.text_edit.error = Some(format!(
                                "无法保存 {} 的第 {line_no} 行：{error}",
                                draft.path.display()
                            ));
                            self.text_edit.line_draft = Some(draft);
                        }
                    }
                }
                Err(error) => {
                    self.text_edit.error =
                        Some(format!("无法编辑{side_label}第 {line_no} 行：{error}"));
                    self.text_edit.line_draft = Some(draft);
                }
            }
        } else if cancel {
            self.text_edit.error = None;
            self.text_edit.line_draft = None;
            ui.close_dialog("line-edit");
        } else {
            self.text_edit.line_draft = Some(draft);
        }
    }

    pub(crate) fn patch_apply_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("patch-apply") {
            return;
        }
        let Some(pending) = self.text_edit.pending_patch_apply.take() else {
            ui.close_dialog("patch-apply");
            return;
        };
        let error = self.text_edit.patch_error.clone();
        let mut confirm = false;
        let mut cancel = false;
        let side_label = pending.side.label();
        let target_path = pending.target_path.display().to_string();
        let stats = pending.stats;
        let mut preview_lines: Vec<String> = pending
            .preview
            .split('\n')
            .enumerate()
            .map(|(index, line)| {
                let line = line.trim_end_matches('\r').replace('\t', "    ");
                format!("{:>4}  {}", index + 1, line)
            })
            .collect();
        if pending.preview.ends_with('\n') {
            preview_lines.pop();
        }
        let preview_bytes = pending.preview.len();
        let both_sides_match = pending.both_sides_match;

        ui.dialog("patch-apply")
            .title("应用统一补丁")
            .children(|ui| {
                ui.text(
                    "请查看下方完整的结果文件。确认前不会写入磁盘。",
                )
                .muted();
                ui.text(format!("目标文件 · {target_path}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!(
                    "{} hunk{} · +{} added · -{} removed · {} context line{} · {} text",
                    stats.hunks,
                    if stats.hunks == 1 { "" } else { "s" },
                    stats.added_lines,
                    stats.removed_lines,
                    stats.context_lines,
                    if stats.context_lines == 1 { "" } else { "s" },
                    side_label
                ))
                .muted()
                .text_sm();
                if both_sides_match {
                    ui.text(
                        "此补丁也匹配另一个文件。当前选中左侧文件；可交换左右后重新打开补丁以应用到另一侧。",
                    )
                    .text_sm()
                    .text_color(pal.amber);
                }
                ui.column()
                    .w_fill()
                    .h(300.0)
                    .p(8.0)
                    .gap(0.0)
                    .bg(pal.surface_alt)
                    .border(1.0, pal.border)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.scroll().w_fill().h_fill().children(|ui| {
                            if preview_lines.is_empty() {
                                ui.text("（空文件）")
                                    .mono()
                                    .text_sm()
                                    .muted();
                            }
                            for line in &preview_lines {
                                ui.text(line).mono().text_sm().selectable();
                            }
                        });
                    });
                ui.text(
                    "仅当上下文和行数完全匹配时才应用补丁。会先保存用于撤销的安全副本，再按原始编码写入整个文件。",
                )
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(format!("{side_label}文本 · {preview_bytes} 字节"))
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("写入补丁结果")
                                .icon(IconName::Save)
                                .primary()
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if confirm {
            let backup_parent = config::config_dir().join("backups");
            match write_text_preserving_encoding_with_backup(
                &pending.target_path,
                &pending.preview,
                &backup_parent,
            ) {
                Ok(backup) => {
                    ui.close_dialog("patch-apply");
                    self.text_edit.patch_error = None;
                    self.text_edit.error = None;
                    let side = pending.side;
                    self.run_compare();
                    self.record_text_write(backup);
                    self.text_edit.message = Some(format!(
                        "已对{}文本应用统一补丁，并重新比较了文本文件。",
                        side.label()
                    ));
                }
                Err(error) => {
                    self.text_edit.patch_error = Some(format!(
                        "无法写入 {}：{error}",
                        pending.target_path.display()
                    ));
                    self.text_edit.pending_patch_apply = Some(pending);
                }
            }
        } else if cancel {
            self.text_edit.pending_patch_apply = None;
            self.text_edit.patch_error = None;
            ui.close_dialog("patch-apply");
        } else {
            self.text_edit.pending_patch_apply = Some(pending);
        }
    }

    fn apply_pending_hunk(&mut self, ui: &mut Ui<'_>) {
        let Some(pending) = self.text_edit.pending.take() else {
            return;
        };
        let backup_parent = config::config_dir().join("backups");
        match write_text_preserving_encoding_with_backup(
            &pending.target_path,
            &pending.preview,
            &backup_parent,
        ) {
            Ok(backup) => {
                ui.close_dialog("text-transfer");
                self.text_edit.error = None;
                self.run_compare();
                self.record_text_write(backup);
                self.text_edit.message = Some(format!(
                    "已将差异块 {} 应用到{}。已重新比较文本文件。",
                    pending.hunk_index + 1,
                    pending.direction.label()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法写入 {}：{error}",
                    pending.target_path.display()
                ));
                self.text_edit.pending = Some(pending);
            }
        }
    }

    /// Restore the exact bytes saved before the most recent text write and
    /// compare again. Earlier writes remain on the stack for repeated Undo.
    /// The backup directories themselves are kept for manual recovery.
    fn record_text_write(&mut self, backup: TextWriteBackup) {
        self.text_edit.undo.push(backup);
        self.text_edit.redo.clear();
    }

    pub fn undo_last_text_write(&mut self) {
        let Some(backup) = self.text_edit.undo.pop() else {
            return;
        };
        let redo_bytes = match std::fs::read(&backup.target_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "Could not read {} before undoing: {error}",
                    backup.target_path.display()
                ));
                self.text_edit.undo.push(backup);
                return;
            }
        };
        match restore_text_backup(&backup) {
            Ok(()) => {
                self.text_edit.redo.push(TextRedoRecord {
                    target_path: backup.target_path.clone(),
                    bytes: redo_bytes,
                    undo: backup.clone(),
                });
                let remaining = self.text_edit.undo.len();
                self.run_compare();
                self.text_edit.error = None;
                let remaining_note = if remaining == 0 {
                    String::new()
                } else if remaining == 1 {
                    " 还有 1 次更早的写入可撤销。".to_owned()
                } else {
                    format!(" 还有 {remaining} 次更早的写入可撤销。")
                };
                self.text_edit.message = Some(format!(
                    "已撤销上次文本写入，恢复了 {}。{remaining_note}",
                    backup.target_path.display()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法恢复 {}：{error}",
                    backup.target_path.display()
                ));
                self.text_edit.undo.push(backup);
            }
        }
    }

    /// Reapply the most recently undone text write. Its exact pre-undo bytes
    /// (the state after that write) are written back, and the matching safety
    /// backup returns to the Undo stack so the action can be undone again.
    pub fn redo_last_text_write(&mut self) {
        let Some(record) = self.text_edit.redo.pop() else {
            return;
        };
        match std::fs::write(&record.target_path, &record.bytes) {
            Ok(()) => {
                self.text_edit.undo.push(record.undo);
                self.run_compare();
                self.text_edit.error = None;
                self.text_edit.message = Some(format!(
                    "已重做上次文本写入，重新应用了 {}。",
                    record.target_path.display()
                ));
            }
            Err(error) => {
                self.text_edit.error = Some(format!(
                    "无法重做对 {} 的文本写入：{error}",
                    record.target_path.display()
                ));
                self.text_edit.redo.push(record);
            }
        }
    }

    pub(crate) fn text_transfer_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("text-transfer") {
            return;
        }
        let Some(pending) = self.text_edit.pending.clone() else {
            ui.close_dialog("text-transfer");
            return;
        };
        let error = self.text_edit.error.clone();
        let mut confirm = false;
        let mut cancel = false;

        let mut preview_lines: Vec<String> = pending
            .preview
            .split('\n')
            .enumerate()
            .map(|(index, line)| {
                let line = line.trim_end_matches('\r').replace('\t', "    ");
                format!("{:>4}  {}", index + 1, line)
            })
            .collect();
        if pending.preview.ends_with('\n') {
            preview_lines.pop();
        }
        let result_lines = pending.preview.lines().count();
        let direction = pending.direction;
        let target_path = pending.target_path.display().to_string();
        let preview_bytes = pending.preview.len();

        ui.dialog("text-transfer")
            .title("应用差异块")
            .children(|ui| {
                ui.text(
                    "请查看下方完整的结果文件。此时还没有写入磁盘。",
                )
                .muted();
                ui.text(format!("目标文件 · {target_path}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!(
                    "差异块 {} · {} · 结果共 {} 行",
                    pending.hunk_index + 1,
                    direction.label(),
                    result_lines
                ))
                .text_sm()
                .muted();
                ui.column()
                    .w_fill()
                    .h(300.0)
                    .p(8.0)
                    .gap(0.0)
                    .bg(pal.surface_alt)
                    .border(1.0, pal.border)
                    .rounded(8.0)
                    .children(|ui| {
                        ui.scroll().w_fill().h_fill().children(|ui| {
                            if preview_lines.is_empty() {
                                ui.text("（空文件）")
                                    .mono()
                                    .text_sm()
                                    .muted();
                            }
                            for line in &preview_lines {
                                ui.text(line).mono().text_sm().selectable();
                            }
                        });
                    });
                ui.text(
                    "只修改此差异块；其他行保留原有文本与换行符。文件按原始编码写入；无效或有损解码的文件会被拒绝。",
                )
                .muted()
                .text_sm();
                if let Some(error) = &error {
                    ui.text(error).text_color(pal.rose).text_sm();
                }
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(format!("{} · {preview_bytes} 字节", direction.label()))
                            .muted()
                            .text_sm();
                        ui.row().gap(8.0).children(|ui| {
                            if ui
                                .button("写入差异块")
                                .icon(IconName::Save)
                                .primary()
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("取消").ghost().clicked() {
                                cancel = true;
                            }
                        });
                    });
            });

        if confirm {
            self.apply_pending_hunk(ui);
        }
        if cancel {
            self.text_edit.pending = None;
            self.text_edit.error = None;
            ui.close_dialog("text-transfer");
        }
    }

    // ------------------------------------------------------------------ layout
}
