//! Saved-session library and About dialogs for the desktop shell.
//!
//! Kept in a focused module; the inherent methods are still part of
//! `FCompareApp` and app.rs calls them through `pub(crate)` visibility.

use std::path::PathBuf;

use cpui::Ui;
use fcompare_core::{CompareMode, SavedSession};

use crate::app::{FCompareApp, Tool};
use crate::config;
use crate::state::{
    SyncHistoryState, SyncState, TextEditState, TextHistoryState, format_alignment_anchors_input,
};
use crate::theme::Palette;

impl FCompareApp {
    /// A detached snapshot of the current inputs and compare options, ready to
    /// be written into the local saved-session library.
    pub(crate) fn saved_session_snapshot(&self) -> SavedSession {
        let mut session = self.session.clone();
        let left = self.left_path.trim();
        let right = self.right_path.trim();
        session.left = (!left.is_empty()).then(|| PathBuf::from(left));
        session.right = (!right.is_empty()).then(|| PathBuf::from(right));
        SavedSession {
            name: String::new(),
            session,
            version_left: self.version_left.trim().to_owned(),
            version_right: self.version_right.trim().to_owned(),
        }
    }

    pub(crate) fn save_current_saved_session(&mut self) {
        let mut snapshot = self.saved_session_snapshot();
        snapshot.name = self.saved_sessions.name.clone();
        let mut next = self.saved_library.clone();
        match next.upsert_entry(snapshot) {
            Ok(replaced) => match next.save(&config::saved_sessions_path()) {
                Ok(()) => {
                    let name = next.entries[0].name.clone();
                    self.saved_library = next;
                    self.saved_sessions.name = name.clone();
                    self.saved_sessions.selected = Some(0);
                    self.saved_sessions.confirm_delete = None;
                    self.saved_sessions.error = None;
                    self.saved_sessions.message = Some(if replaced {
                        format!("已更新已保存的会话“{name}”。")
                    } else {
                        format!("已保存会话“{name}”。")
                    });
                }
                Err(error) => {
                    self.saved_sessions.message = None;
                    self.saved_sessions.error = Some(format!("无法保存会话库：{error}"));
                }
            },
            Err(error) => {
                self.saved_sessions.message = None;
                self.saved_sessions.error = Some(format!("无法保存会话：{error}"));
            }
        }
    }

    pub(crate) fn delete_selected_saved_session(&mut self) {
        let Some(index) = self.saved_sessions.selected else {
            return;
        };
        if self.saved_sessions.confirm_delete != Some(index) {
            return;
        }
        let mut next = self.saved_library.clone();
        let Some(removed) = next.remove(index) else {
            self.saved_sessions.selected = None;
            self.saved_sessions.confirm_delete = None;
            return;
        };
        match next.save(&config::saved_sessions_path()) {
            Ok(()) => {
                self.saved_library = next;
                self.saved_sessions.selected = None;
                self.saved_sessions.confirm_delete = None;
                self.saved_sessions.error = None;
                self.saved_sessions.message =
                    Some(format!("已删除已保存的会话“{}”。", removed.name));
            }
            Err(error) => {
                self.saved_sessions.message = None;
                self.saved_sessions.error =
                    Some(format!("Could not update the session library: {error}"));
            }
        }
    }

    pub(crate) fn load_saved_session(&mut self, index: usize) {
        let Some(saved) = self.saved_library.entries.get(index).cloned() else {
            self.saved_sessions.error = Some("该已保存的会话已不存在。".to_owned());
            return;
        };
        self.tool = Tool::Compare;
        self.session = saved.session;
        self.sync_image_offset_drafts();
        self.text_anchor_input =
            format_alignment_anchors_input(&self.session.text.alignment_anchors);
        self.left_path = self
            .session
            .left
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.right_path = self
            .session
            .right
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.version_left = saved.version_left;
        self.version_right = saved.version_right;
        self.results = None;
        self.error = None;
        self.filter.clear();
        self.selected = None;
        self.scroll_request = None;
        self.show_input = true;
        self.sync = SyncState::default();
        self.sync_history = SyncHistoryState::default();
        self.text_edit = TextEditState::default();
        self.text_history = TextHistoryState::default();
        self.archive_preview = None;
        self.archive_export = None;
        self.archive_extract_all = None;
        self.archive_message = None;
        self.archive_error = None;
        self.pending_patch = None;
        self.saved_sessions.selected = Some(index);
        self.saved_sessions.confirm_delete = None;
        self.saved_sessions.message = None;
        self.saved_sessions.error = None;
        self.persist_session();
        self.run_compare();
    }

    pub(crate) fn saved_sessions_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("saved-sessions") {
            return;
        }
        if self.tool != Tool::Compare {
            ui.close_dialog("saved-sessions");
            return;
        }
        let mut save_requested = false;
        let mut load_requested = false;
        let mut delete_requested = false;
        let mut close_requested = false;
        let entries = self.saved_library.entries.clone();
        let name_key = self.saved_sessions.name.trim().to_lowercase();
        let replacing = !name_key.is_empty()
            && entries
                .iter()
                .any(|entry| entry.name.to_lowercase() == name_key);
        {
            let state = &mut self.saved_sessions;
            ui.dialog("saved-sessions")
                .title("已保存的会话")
                .children(|ui| {
                    ui.text("将当前比较设置按名称保存，或加载已保存的设置。会话仅保存在本机，只记录输入和选项，不保存文件内容或结果。")
                        .muted();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .items_center()
                        .children(|ui| {
                            ui.text_input(&mut state.name)
                                .placeholder("为此设置命名（例如：发布检查）")
                                .w_fill();
                            if ui
                                .button(if replacing {
                                    "更新已保存"
                                } else {
                                    "保存当前"
                                })
                                .primary()
                                .disabled(state.name.trim().is_empty())
                                .clicked()
                            {
                                save_requested = true;
                            }
                        });
                    if let Some(message) = &state.message {
                        ui.text(message)
                            .text_color(pal.green)
                            .text_sm()
                            .selectable();
                    }
                    if let Some(error) = &state.error {
                        ui.text(error)
                            .text_color(pal.rose)
                            .text_sm()
                            .selectable();
                    }
                    if entries.is_empty() {
                        ui.text("还没有已保存的会话。请在上方命名并选择“保存当前”。")
                            .muted()
                            .text_sm();
                    } else {
                        ui.text(format!("{} 个已保存的会话。", entries.len()))
                            .muted()
                            .text_sm();
                        ui.column()
                            .w_fill()
                            .h(150.0)
                            .p(8.0)
                            .gap(4.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.scroll().w_fill().h_fill().children(|ui| {
                                    for (index, entry) in entries.iter().enumerate() {
                                        let selected = state.selected == Some(index);
                                        let label = format!(
                                            "{} {}  ·  {}",
                                            if selected { "✓" } else { "○" },
                                            entry.name,
                                            entry.session.mode.label()
                                        );
                                        if ui.button(label).w_fill().outline().clicked() {
                                            state.selected = Some(index);
                                            state.confirm_delete = None;
                                            state.message = None;
                                            state.error = None;
                                        }
                                    }
                                });
                            });
                    }
                    if let Some(index) = state.selected
                        && let Some(entry) = entries.get(index)
                    {
                        ui.column()
                            .w_fill()
                            .p(10.0)
                            .gap(3.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.text(format!(
                                    "已保存的会话 · {} · {}",
                                    entry.name,
                                    entry.session.mode.label()
                                ))
                                .font_semibold()
                                .text_sm();
                                if entry.session.mode == CompareMode::Version {
                                    ui.text(format!(
                                        "版本值 · {} ↔ {}  ·  {}",
                                        if entry.version_left.is_empty() {
                                            "—"
                                        } else {
                                            &entry.version_left
                                        },
                                        if entry.version_right.is_empty() {
                                            "—"
                                        } else {
                                            &entry.version_right
                                        },
                                        entry.session.version_scheme.label()
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                } else {
                                    ui.text(format!(
                                        "Left · {}",
                                        entry
                                            .session
                                            .left
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "—".to_owned())
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                    ui.text(format!(
                                        "Right · {}",
                                        entry
                                            .session
                                            .right
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "—".to_owned())
                                    ))
                                    .mono()
                                    .text_sm()
                                    .selectable();
                                }
                                ui.text("加载时会恢复该方案保存的全部比较选项。")
                                    .muted()
                                    .text_sm();
                            });
                        if state.confirm_delete == Some(index) {
                            ui.text(format!(
                                "删除已保存的会话“{}”吗？只删除保存的设置；被比较的文件永远不会被改动。",
                                entry.name
                            ))
                            .text_color(pal.amber)
                            .text_sm();
                            ui.row().gap(8.0).children(|ui| {
                                if ui.button("删除已保存会话").danger().clicked() {
                                    delete_requested = true;
                                }
                                if ui.button("取消删除").ghost().clicked() {
                                    state.confirm_delete = None;
                                }
                            });
                        } else {
                            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                                if ui.button("加载会话").primary().clicked() {
                                    load_requested = true;
                                }
                                if ui.button("删除已保存会话…").ghost().clicked() {
                                    state.confirm_delete = Some(index);
                                    state.message = None;
                                    state.error = None;
                                }
                            });
                        }
                    } else {
                        state.selected = None;
                        ui.text("选择已保存会话来加载或删除。")
                            .muted()
                            .text_sm();
                    }
                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui.button("关闭").ghost().clicked() {
                            close_requested = true;
                        }
                    });
                });
        }
        if save_requested {
            self.save_current_saved_session();
        }
        if load_requested && let Some(index) = self.saved_sessions.selected {
            self.load_saved_session(index);
            ui.close_dialog("saved-sessions");
        }
        if delete_requested {
            self.delete_selected_saved_session();
        }
        if close_requested {
            ui.close_dialog("saved-sessions");
        }
    }

    pub(crate) fn about_dialog(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open("about") {
            return;
        }
        let explorer_installed = crate::explorer::is_installed();
        let mut explorer_action: Option<bool> = None;
        ui.dialog("about").title("关于 Fcompare").children(|ui| {
            ui.row().gap(14.0).items_center().children(|ui| {
                if let Some(logo) = &self.logo {
                    ui.image(logo).size(56.0, 56.0).alt("Fcompare app icon");
                }
                ui.column().gap(2.0).children(|ui| {
                    ui.text(format!("Fcompare {}", env!("CARGO_PKG_VERSION")))
                        .font_bold()
                        .text_size(20.0);
                    ui.text(fcompare_core::SLOGAN).muted();
                });
            });
            ui.text("使用 Rust 与 CPUI 构建的轻量级原生比较工作台。")
                .selectable();
            ui.text(
                "引擎：文本 · 文件夹 · 压缩包 · 表格 · 图像 · 十六进制 · MP3 · 版本 · 三方合并",
            )
            .muted()
            .text_sm();
            ui.text("桌面端、CLI 和比较核心属于同一个 Cargo 工作区。")
                .muted()
                .text_sm();
            ui.text("键盘：F5 比较 / 重新合并 · Ctrl+R 重新比较 · Ctrl+F 筛选当前结果")
                .muted()
                .text_sm();
            ui.text("结果导航：F8 / Shift+F8 下一处 / 上一处差异 · ↑ / ↓ 上一行 / 下一行")
                .muted()
                .text_sm();
            ui.text(
                "视图筛选：Ctrl+1 全部 · Ctrl+2 差别 · Ctrl+3 相同 · Ctrl+4 上下文 · Ctrl+5 次要",
            )
            .muted()
            .text_sm();
            ui.text("PageUp / PageDown 翻 10 个可见行 · Home / End 跳到首行 / 尾行")
                .muted()
                .text_sm();
            ui.text("文本结果：Esc 清空筛选并离开筛选框；对话框打开时结果快捷键不生效。")
                .muted()
                .text_sm();
            ui.text(if explorer_installed {
                "资源管理器右键整合：已安装（当前用户）。"
            } else {
                "资源管理器右键整合：未安装。"
            })
            .muted()
            .text_sm();
            ui.row().gap(8.0).children(|ui| {
                if ui.button("安装右键菜单").small().outline().clicked() {
                    explorer_action = Some(true);
                }
                if ui.button("移除右键菜单").small().outline().clicked() {
                    explorer_action = Some(false);
                }
            });
            if let Some(message) = &self.explorer_message {
                ui.text(message).muted().text_sm();
            }
            ui.text("License: MIT OR Apache-2.0").muted().text_sm();
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("关闭").primary().clicked() {
                    ui.close_dialog("about");
                }
            });
        });
        if let Some(install) = explorer_action {
            self.explorer_message = Some(if install {
                match crate::explorer::install() {
                    Ok(()) => "已安装当前用户的资源管理器右键菜单。".into(),
                    Err(error) => format!("安装失败：{error}"),
                }
            } else {
                crate::explorer::uninstall();
                "已移除当前用户的资源管理器右键菜单。".into()
            });
        }
    }
}
