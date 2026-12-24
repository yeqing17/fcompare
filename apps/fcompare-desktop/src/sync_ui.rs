//! Sync preview, undo, and restore-point dialog UI.
//!
//! These `impl FCompareApp` methods were moved out of `app.rs` without
//! changing their behavior; the dialog names and state fields are unchanged.

use cpui::Ui;
use fcompare_core::{
    CompareMode, SyncActionKind, SyncDirection, SyncPlan, list_sync_backup_records,
    prune_sync_backups, restore_sync_backup, restore_sync_backup_group, restore_sync_backups,
    sync_backup_prune_candidates,
};

use crate::app::FCompareApp;
use crate::config;
use crate::state::{
    Results, SYNC_DIRECTIONS, SYNC_RETENTION_OPTIONS, SyncHistoryState, SyncState, Tool,
    apply_folder_sync,
};
use crate::theme::{self, Palette};

impl FCompareApp {
    /// Start a folder sync preview. Planning is read-only; no file is touched
    /// until the user acknowledges the warning and presses Apply sync.
    pub fn open_sync_preview(
        &mut self,
        ui: &mut Ui<'_>,
        comparison: &fcompare_core::FolderComparison,
    ) {
        // Keep the applied result and its snapshot reachable after a refresh:
        // reopening the dialog in that state offers Undo instead of starting a
        // new preview. Switching tools clears the state in `switch_mode` and
        // `activate_merge`, and opening a fresh preview also resets it.
        if self.sync.backups.is_empty() || self.sync.outcome.is_none() {
            self.sync = SyncState::default();
            self.sync.plan = Some(SyncPlan::from_comparison(comparison, self.sync.direction));
        }
        ui.open_dialog("sync");
    }

    /// Undo the most recently applied sync from its safety snapshot.
    ///
    /// On success the applied outcome is cleared and the dialog can refresh the
    /// comparison to show the restored folders. On failure the snapshot handle
    /// is kept so the user can retry.
    pub fn undo_last_sync(&mut self) {
        let backups = std::mem::take(&mut self.sync.backups);
        if backups.is_empty() {
            return;
        }
        match restore_sync_backups(&backups) {
            Ok(undo) => {
                self.sync.outcome = None;
                self.sync.acknowledged = false;
                self.sync.undo_failed = false;
                self.sync.undo_message = Some(format!(
                    "已撤销同步：从安全快照恢复了 {} 个条目。",
                    undo.restored_entries
                ));
            }
            Err(error) => {
                self.sync.backups = backups;
                self.sync.undo_failed = true;
                self.sync.undo_message = Some(format!("无法撤销上次同步：{error}"));
            }
        }
    }

    /// Open the list of saved sync restore points. Listing the snapshot folder
    /// is read-only; a snapshot is only restored after an explicit confirmation
    /// in the dialog.
    pub fn open_sync_history(&mut self, ui: &mut Ui<'_>) {
        self.sync_history = SyncHistoryState::default();
        self.sync_history.records = list_sync_backup_records(&config::config_dir().join("backups"));
        ui.open_dialog("sync-history");
    }

    pub(crate) fn restore_selected_sync_history(&mut self) {
        let Some(index) = self.sync_history.selected else {
            return;
        };
        let Some(record) = self.sync_history.records.get(index).cloned() else {
            self.sync_history.error = Some("所选恢复点已不存在。".to_owned());
            return;
        };
        let group_count = self
            .sync_history
            .records
            .iter()
            .filter(|other| other.group == record.group)
            .count();
        let restore_group = self.sync_history.restore_group && group_count > 1;
        let outcome = if restore_group {
            restore_sync_backup_group(&self.sync_history.records, &record.group)
        } else {
            restore_sync_backup(&record.backup)
        };
        match outcome {
            Ok(outcome) => {
                self.sync_history.error = None;
                self.sync_history.acknowledged = false;
                self.sync_history.restore_group = false;
                self.sync_history.message = Some(if restore_group {
                    format!(
                        "已恢复 {} 个条目（来自本次同步的 {} 个快照）。其他恢复点未更改。",
                        outcome.restored_entries, group_count
                    )
                } else {
                    format!(
                        "已恢复 {} 个条目到 {}。其他文件夹和恢复点未更改。",
                        outcome.restored_entries,
                        record.backup.target_root.display()
                    )
                });
                // The old in-dialog Undo handles describe the state before this
                // restore. Drop them and re-read the current files.
                self.sync = SyncState::default();
                self.selected = None;
                self.filter.clear();
                self.run_compare();
            }
            Err(error) => {
                self.sync_history.error = Some(format!("无法恢复快照：{error}"));
            }
        }
    }

    /// Remove the oldest saved sync sets after the explicit confirmation in
    /// the restore-points dialog. Only manifest-backed snapshots are touched.
    pub(crate) fn prune_old_sync_history(&mut self) {
        let backup_parent = config::config_dir().join("backups");
        let keep_groups = self.sync_history.keep_groups;
        match prune_sync_backups(&backup_parent, keep_groups) {
            Ok(outcome) => {
                self.sync_history.records = list_sync_backup_records(&backup_parent);
                self.sync_history.selected = None;
                self.sync_history.restore_group = false;
                self.sync_history.acknowledged = false;
                self.sync_history.confirm_prune = false;
                self.sync_history.prune_acknowledged = false;
                self.sync_history.error = None;
                self.sync_history.message = Some(format!(
                    "已清理 {} 个旧快照（来自 {} 个同步组）。保留了 {} 个快照（位于 {} 个同步组）。",
                    outcome.removed_snapshots,
                    outcome.removed_groups,
                    outcome.kept_snapshots,
                    outcome.kept_groups
                ));
            }
            Err(error) => {
                self.sync_history.records = list_sync_backup_records(&backup_parent);
                self.sync_history.selected = None;
                self.sync_history.restore_group = false;
                self.sync_history.acknowledged = false;
                self.sync_history.confirm_prune = false;
                self.sync_history.prune_acknowledged = false;
                self.sync_history.message = None;
                self.sync_history.error = Some(format!("无法清理旧恢复点：{error}"));
            }
        }
    }

    pub(crate) fn sync_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("sync") {
            return;
        }
        let mut refresh_after = false;
        let mut undo_requested = false;
        {
            let Some(Results::Folder(comp)) = self.results.as_ref() else {
                ui.close_dialog("sync");
                return;
            };
            let sync = &mut self.sync;
            ui.dialog("sync")
                .title("同步预览")
                .children(|ui| {
                    let two_way = sync.direction == SyncDirection::BothWays;
                    ui.text(if two_way {
                        "根据当前比较生成双向更新：较新的文件覆盖较旧副本，两侧缺失的条目互相补齐。不会删除任何内容，确认前不会写入。"
                    } else {
                        "根据当前比较生成单向镜像。确认前不会写入任何内容。"
                    })
                    .muted();
                    let mut direction_changed = false;
                    let direction_locked = sync.outcome.is_some();
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text("方向").font_semibold();
                        direction_changed = ui
                            .select(&mut sync.direction, &SYNC_DIRECTIONS)
                            .disabled(direction_locked)
                            .changed();
                    });
                    if direction_changed {
                        sync.plan = Some(SyncPlan::from_comparison(comp, sync.direction));
                        sync.acknowledged = false;
                        sync.outcome = None;
                        sync.backups.clear();
                        sync.undo_message = None;
                        sync.undo_failed = false;
                    }
                    let plan = sync
                        .plan
                        .clone()
                        .unwrap_or_else(|| SyncPlan::from_comparison(comp, sync.direction));
                    ui.text(sync.direction.explanation()).text_sm();
                    let summary = format!(
                        "{} 个复制 · {} 个新建文件夹 · {} 个覆盖 · {} 个重命名 · {} 个删除 · 待写入 {}",
                        plan.count(SyncActionKind::Copy),
                        plan.count(SyncActionKind::CreateDirectory),
                        plan.count(SyncActionKind::Overwrite),
                        plan.count(SyncActionKind::Rename),
                        plan.count(SyncActionKind::Delete),
                        theme::human_bytes(plan.bytes_to_write())
                    );
                    ui.text(summary).font_semibold();
                    if sync.outcome.is_none() && plan.has_destructive_actions() {
                        let warning = if sync.backup_enabled {
                            "重命名、覆盖和删除会立即修改文件。安全快照可在离开此文件夹视图或关闭 Fcompare 前撤销整个同步。"
                        } else {
                            "当前同步未启用安全快照：此处的重命名、覆盖和删除无法恢复。"
                        };
                        ui.text(warning).text_color(pal.rose).text_sm();
                    }
                    if sync.outcome.is_none() && !plan.untouched_type_mismatches.is_empty() {
                        let examples = plan
                            .untouched_type_mismatches
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} type mismatch(es) will be left untouched for manual review: {}",
                            plan.untouched_type_mismatches.len(),
                            examples
                        ))
                        .text_color(pal.amber)
                        .text_sm();
                    }
                    if sync.outcome.is_none() && !plan.unresolved_differences.is_empty() {
                        let examples = plan
                            .unresolved_differences
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} 处差异的修改时间相同或未知，将保留供人工检查：{}",
                            plan.unresolved_differences.len(),
                            examples
                        ))
                        .text_color(pal.amber)
                        .text_sm();
                    }
                    if sync.outcome.is_none() && !plan.renamed_differences.is_empty() {
                        let examples = plan
                            .renamed_differences
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.text(format!(
                            "{} renamed file pair(s) are left untouched for manual review: {}",
                            plan.renamed_differences.len(),
                            examples
                        ))
                        .text_color(pal.blue)
                        .text_sm();
                    }
                    ui.column()
                        .w_fill()
                        .h(218.0)
                        .p(8.0)
                        .gap(2.0)
                        .bg(pal.surface_alt)
                        .border(1.0, pal.border)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.scroll().w_fill().h_fill().children(|ui| {
                                if plan.actions.is_empty() {
                                    ui.text("此方向没有计划中的自动文件操作。")
                                        .muted()
                                        .text_sm();
                                    return;
                                }
                                let preview_count = plan.actions.len().min(80);
                                for action in plan.actions.iter().take(preview_count) {
                                    let color = match action.kind {
                                        SyncActionKind::Delete => pal.rose,
                                        SyncActionKind::Overwrite => pal.amber,
                                        SyncActionKind::Rename => pal.blue,
                                        SyncActionKind::Copy => pal.accent,
                                        SyncActionKind::CreateDirectory => pal.text,
                                    };
                                    ui.text(action.display_line())
                                        .mono()
                                        .text_sm()
                                        .text_color(color);
                                }
                                if plan.actions.len() > preview_count {
                                    ui.text(format!(
                                        "… 以及另外 {} 个计划操作（都会执行）",
                                        plan.actions.len() - preview_count
                                    ))
                                    .muted()
                                    .text_sm();
                                }
                            });
                        });
                    ui.text(
                        "此计划依据当前文件夹比较，包括递归范围、筛选和大小写选项。",
                    )
                    .muted()
                    .text_sm();
                    ui.checkbox(
                        &mut sync.backup_enabled,
                        "应用前创建安全快照（启用撤销）",
                    )
                    .disabled(sync.outcome.is_some());
                    ui.checkbox(
                        &mut sync.acknowledged,
                        if two_way {
                            "我了解这些操作可能覆盖两个文件夹中的旧文件。"
                        } else {
                            "我了解这些操作会修改或删除目标文件夹中的文件。"
                        },
                    );
                    if let Some(outcome) = &sync.outcome {
                        if outcome.is_ok() {
                            ui.text(format!(
                                "同步完成：复制 {} 个，覆盖 {} 个，重命名 {} 个，新建文件夹 {} 个，删除文件 {} 个、文件夹 {} 个，写入 {}。",
                                outcome.copied_files,
                                outcome.overwritten_files,
                                outcome.renamed_files,
                                outcome.created_directories,
                                outcome.deleted_files,
                                outcome.deleted_directories,
                                theme::human_bytes(outcome.bytes_written)
                            ))
                            .text_color(pal.green)
                            .text_sm();
                        } else {
                            ui.text(format!(
                                "同步结束，出现 {} 个错误{}",
                                outcome.errors.len(),
                                if outcome.deletions_skipped {
                                    "；已跳过删除阶段"
                                } else {
                                    ""
                                }
                            ))
                            .text_color(pal.rose)
                            .text_sm();
                            for error in outcome.errors.iter().take(5) {
                                ui.text(error)
                                    .text_color(pal.rose)
                                    .text_sm()
                                    .selectable();
                            }
                            if outcome.errors.len() > 5 {
                                ui.text(format!(
                                    "… 以及另外 {} 个已报告错误",
                                    outcome.errors.len() - 5
                                ))
                                .text_color(pal.rose)
                                .text_sm();
                            }
                        }
                    }
                    if !sync.backups.is_empty() {
                        let entries: usize =
                            sync.backups.iter().map(|backup| backup.entry_count).sum();
                        if sync.backups.len() == 1 {
                            let backup = &sync.backups[0];
                            ui.text(format!(
                                "安全快照：保留 {} 个条目，位于 {}",
                                backup.entry_count,
                                backup.snapshot_dir.display()
                            ))
                            .muted()
                            .text_sm()
                            .selectable();
                        } else {
                            ui.text(format!(
                                "安全快照：两个文件夹共保留 {} 个条目",
                                entries
                            ))
                            .muted()
                            .text_sm()
                            .selectable();
                            if let Some(parent) =
                                sync.backups.first().and_then(|backup| backup.snapshot_dir.parent())
                            {
                                ui.text(format!("快照保存在 {} 下", parent.display()))
                                    .muted()
                                    .text_sm()
                                    .selectable();
                            }
                        }
                    }
                    if let Some(message) = &sync.undo_message {
                        ui.text(message)
                            .text_color(if sync.undo_failed {
                                pal.rose
                            } else {
                                pal.green
                            })
                            .text_sm()
                            .selectable();
                    }
                    let can_apply =
                        sync.acknowledged && !plan.is_empty() && sync.outcome.is_none();
                    let undo_ready = sync.outcome.is_some() && !sync.backups.is_empty();
                    let undo_ok = sync.undo_message.is_some() && !sync.undo_failed;
                    let show_refresh = sync.outcome.is_some() || undo_ok;
                    let status = if sync
                        .outcome
                        .as_ref()
                        .is_some_and(|outcome| outcome.is_ok())
                    {
                        "同步已应用。"
                    } else if sync.outcome.is_some() {
                        "同步完成，但有错误。"
                    } else if undo_ok {
                        "已撤销同步。"
                    } else {
                        "在按下“应用同步”前仅为预览。"
                    };
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text(status).muted().text_sm();
                            ui.row().gap(8.0).children(|ui| {
                                if undo_ready
                                    && ui.button("撤销上次同步").outline().clicked()
                                {
                                    undo_requested = true;
                                }
                                if sync.outcome.is_none()
                                    && ui
                                        .button("应用同步")
                                        .danger()
                                        .disabled(!can_apply)
                                        .clicked()
                                {
                                    let (outcome, backups) = apply_folder_sync(
                                        &plan,
                                        comp,
                                        sync.direction,
                                        sync.backup_enabled,
                                    );
                                    sync.outcome = Some(outcome);
                                    sync.backups = backups;
                                    sync.acknowledged = false;
                                    sync.undo_message = None;
                                    sync.undo_failed = false;
                                }
                                if show_refresh
                                    && ui.button("刷新比较").primary().clicked()
                                {
                                    ui.close_dialog("sync");
                                    refresh_after = true;
                                }
                                if ui.button("关闭").ghost().clicked() {
                                    let changed = sync.outcome.as_ref().is_some_and(|outcome| {
                                        outcome.changed_entries() > 0
                                    });
                                    if changed || undo_ok {
                                        refresh_after = true;
                                    }
                                    ui.close_dialog("sync");
                                }
                            });
                        });
                });
        }
        if undo_requested {
            self.undo_last_sync();
        }
        if refresh_after {
            self.sync.acknowledged = false;
            self.run_compare();
        }
    }

    pub(crate) fn sync_history_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("sync-history") {
            return;
        }
        let mut restore_requested = false;
        let mut prune_requested = false;
        let mut close_requested = false;
        {
            if self.tool != Tool::Compare
                || self.session.mode != CompareMode::Folder
                || !matches!(self.results.as_ref(), Some(Results::Folder(_)))
            {
                ui.close_dialog("sync-history");
                return;
            }
            let history = &mut self.sync_history;
            ui.dialog("sync-history")
                .title("恢复点")
                .children(|ui| {
                    ui.text("此处列出文件夹同步保存的安全快照，最新在前。恢复会把所选目标文件夹替换为快照内容；其他文件夹和恢复点不会改变。")
                        .muted();
                    if history.records.is_empty() {
                        ui.text("没有找到已保存的同步恢复点。")
                            .muted()
                            .text_sm();
                    } else {
                        ui.text(format!(
                            "{} 个已保存的恢复点。",
                            history.records.len()
                        ))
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
                                        let label = format!(
                                            "{} 恢复点 {:02}  ·  {}  ·  {} 个条目",
                                            if selected { "✓" } else { "○" },
                                            index + 1,
                                            theme::format_modified(Some(record.created_at_ms)),
                                            record.backup.entry_count
                                        );
                                        if ui.button(label).w_fill().outline().clicked() {
                                            history.selected = Some(index);
                                            history.restore_group = false;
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
                let group_count = history
                    .records
                    .iter()
                    .filter(|other| other.group == record.group)
                    .count();
                ui.text("已选恢复点")
                            .font_semibold()
                            .text_sm();
                        ui.text(format!(
                            "目标文件夹 · {}",
                            record.backup.target_root.display()
                        ))
                        .mono()
                        .text_sm()
                        .selectable();
                        ui.text(format!(
                            "快照 · {}",
                            record.backup.snapshot_dir.display()
                        ))
                        .muted()
                        .text_sm()
                        .selectable();
                        ui.text(if history.restore_group && group_count > 1 {
                            "恢复此同步会用快照替换两个目标文件夹，其他恢复点仍会保留。"
                        } else {
                            "恢复会用此快照替换目标文件夹的当前内容，恢复点之后仍会保留。"
                        })
                            .text_color(pal.amber)
                            .text_sm();
                        if group_count > 1 {
                            let label = if group_count == 2 {
                                "同时恢复本次同步中的另一个文件夹（配对快照）。"
                            } else {
                                "同时恢复本次同步中的其他快照。"
                            };
                            if ui.checkbox(&mut history.restore_group, label).changed() {
                                history.acknowledged = false;
                                history.message = None;
                                history.error = None;
                            }
                        }
                    } else {
                        ui.text("选择恢复点以查看它将恢复的文件夹。")
                            .muted()
                            .text_sm();
                    }
                    ui.checkbox(
                        &mut history.acknowledged,
                        if history.restore_group {
                            "我了解这会替换两个目标文件夹的当前内容。"
                        } else {
                            "我了解这会替换所选目标文件夹的当前内容。"
                        },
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
                    let prune_candidates = sync_backup_prune_candidates(
                        &history.records,
                        history.keep_groups,
                    );
                    let prune_groups = prune_candidates
                        .iter()
                        .map(|record| record.group.as_str())
                        .collect::<std::collections::BTreeSet<_>>()
                        .len();
                    if !history.records.is_empty() {
                        ui.text("保留数量").font_semibold().text_sm();
                        ui.row()
                            .w_fill()
                            .gap(8.0)
                            .children(|ui| {
                                if ui
                                    .select(&mut history.keep_groups, &SYNC_RETENTION_OPTIONS)
                                    .changed()
                                {
                                    history.confirm_prune = false;
                                    history.prune_acknowledged = false;
                                    history.message = None;
                                    history.error = None;
                                }
                                if prune_candidates.is_empty() {
                                    ui.text("没有早于此保留数量的快照。")
                                        .muted()
                                        .text_sm();
                                }
                            });
                        if !prune_candidates.is_empty() {
                            if history.confirm_prune {
                                ui.text(format!(
                                    "清理 {} 个快照（来自 {} 个较旧的同步组）吗？其文件夹和元数据将被永久删除，较新的恢复点会保留。",
                                    prune_candidates.len(),
                                    prune_groups
                                ))
                                .text_color(pal.amber)
                                .text_sm();
                                ui.checkbox(
                                    &mut history.prune_acknowledged,
                                    "我了解被清理的快照会被永久删除。",
                                );
                                ui.row().gap(8.0).children(|ui| {
                                    if ui
                                        .button("删除旧快照")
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
                                    "清理 {} 个旧快照…",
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
                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8.0)
                        .children(|ui| {
                            if ui
                                .button("恢复快照")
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
            self.restore_selected_sync_history();
        }
        if prune_requested {
            self.prune_old_sync_history();
        }
        if close_requested {
            ui.close_dialog("sync-history");
        }
    }
}
