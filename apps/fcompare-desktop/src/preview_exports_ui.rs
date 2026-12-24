//! Archive preview, archive export/extract, MP3 cover export, and image export dialogs.
//!
//! These `impl FCompareApp` methods were moved out of `app.rs` without
//! changing their behavior; the dialog names and state fields are unchanged.

use std::path::{Path, PathBuf};

use cpui::{FileDialog, Scrollbar, Ui};
use fcompare_core::{
    ARCHIVE_PREVIEW_LIMIT, ArchiveEntry, extract_archive_all, extract_archive_entry,
    preview_archive_entry,
};

use crate::app::FCompareApp;
use crate::image_state::{ImageExportSide, default_image_export_filename, encode_image_export};
use crate::state::{
    ArchivePreviewState, PendingArchiveExport, PendingArchiveExtractAll, PendingMp3CoverExport,
    TextEditSide,
};
use crate::theme::{self, Palette};

impl FCompareApp {
    pub fn open_archive_preview(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
        entry: &ArchiveEntry,
    ) {
        let preview = if entry.is_dir {
            Err("这是目录条目，没有可预览的文件内容。".into())
        } else {
            preview_archive_entry(archive_path, entry, ARCHIVE_PREVIEW_LIMIT)
                .map_err(|error| error.to_string())
        };
        self.archive_preview = Some(ArchivePreviewState {
            side,
            archive_path: archive_path.to_path_buf(),
            entry_path: entry.path.clone(),
            method: entry.method,
            preview,
        });
        ui.open_dialog("archive-preview");
    }

    pub(crate) fn archive_preview_dialog(&mut self, ui: &mut Ui<'_>, pal: &Palette) {
        if !ui.is_dialog_open("archive-preview") {
            self.archive_preview = None;
            return;
        }
        let Some(state) = self.archive_preview.take() else {
            ui.close_dialog("archive-preview");
            return;
        };
        let archive_display = state.archive_path.display().to_string();
        let method_label = match state.method {
            0 => "Stored".to_owned(),
            8 => "Deflated".to_owned(),
            other => format!("method {other}"),
        };
        let side_label = state.side.label();
        let entry_path = state.entry_path.clone();
        let mut close = false;

        ui.dialog("archive-preview")
            .title("压缩包条目预览")
            .children(|ui| {
                ui.text(
                    "只读内容预览。完整条目在显示前会被解压并校验 CRC32；只有预览部分会被截断。",
                )
                .muted();
                ui.text(format!("{side_label}压缩包 · {archive_display}"))
                    .mono()
                    .text_sm()
                    .selectable();
                ui.text(format!("条目 · {entry_path} · {method_label}"))
                    .mono()
                    .text_sm()
                    .selectable();
                match &state.preview {
                    Ok(preview) => {
                        ui.text(if preview.truncated {
                            format!(
                                "{}预览 · 前 {} 字节（共 {} 字节）",
                                preview.kind.label(),
                                preview.shown_bytes,
                                preview.total_bytes
                            )
                        } else {
                            format!(
                                "{}预览 · {} 字节",
                                preview.kind.label(),
                                preview.total_bytes
                            )
                        })
                        .muted()
                        .text_sm();
                        ui.column()
                            .w_fill()
                            .h(360.0)
                            .p(8.0)
                            .gap(0.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .rounded(8.0)
                            .children(|ui| {
                                ui.scroll()
                                    .w_fill()
                                    .h_fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .children(|ui| {
                                        if preview.body.is_empty() {
                                            ui.text("(empty entry)").mono().text_sm().muted();
                                        } else {
                                            ui.text(&preview.body).mono().text_sm().selectable();
                                        }
                                    });
                            });
                    }
                    Err(error) => {
                        ui.text("预览不可用").font_semibold().text_color(pal.rose);
                        ui.text(error).selectable().text_sm().text_color(pal.rose);
                        ui.text("不会解压加密条目或不支持的压缩方式。")
                            .muted()
                            .text_sm();
                    }
                }
                ui.row().w_fill().justify_end().children(|ui| {
                    if ui.button("关闭").primary().clicked() {
                        close = true;
                    }
                });
            });

        if close {
            ui.close_dialog("archive-preview");
            self.archive_preview = None;
        } else {
            self.archive_preview = Some(state);
        }
    }

    /// Ask the native Save dialog where to write the original bytes of the
    /// first embedded MP3 cover. Nothing is written until the user chooses.
    pub fn open_mp3_cover_export(&mut self, ui: &mut Ui<'_>, side: TextEditSide, bytes: &[u8]) {
        self.mp3_export_message = None;
        self.mp3_export_error = None;
        if bytes.is_empty() {
            self.mp3_export_error = Some("内嵌封面没有可导出的图像字节。".into());
            return;
        }
        let source_mp3 = if side == TextEditSide::Left {
            PathBuf::from(self.left_path.trim())
        } else {
            PathBuf::from(self.right_path.trim())
        };
        let extension = image::guess_format(bytes)
            .ok()
            .and_then(|format| format.extensions_str().first().copied())
            .unwrap_or("bin");
        let side_key = if side == TextEditSide::Left {
            "left"
        } else {
            "right"
        };
        let default_name = format!("fcompare-{side_key}-cover.{extension}");
        self.pending_mp3_cover = Some(PendingMp3CoverExport {
            side,
            source_mp3,
            bytes: bytes.to_vec(),
        });
        let dialog = FileDialog::save_file()
            .title(format!("导出{}封面", side.label()))
            .file_name(default_name)
            .filter("内嵌封面图像", &[extension]);
        ui.show_file_dialog("mp3-cover-save", dialog);
    }

    pub(crate) fn finish_mp3_cover_export(&mut self, destination: &Path) {
        let Some(pending) = self.pending_mp3_cover.take() else {
            return;
        };
        let overwrites_source = destination == pending.source_mp3
            || match (
                std::fs::canonicalize(destination),
                std::fs::canonicalize(&pending.source_mp3),
            ) {
                (Ok(destination), Ok(source)) => destination == source,
                _ => false,
            };
        if overwrites_source {
            self.mp3_export_message = None;
            self.mp3_export_error = Some("拒绝覆盖源 MP3；请选择其他目标位置。".into());
            return;
        }
        match std::fs::write(destination, &pending.bytes) {
            Ok(()) => {
                self.mp3_export_error = None;
                self.mp3_export_message = Some(format!(
                    "已导出{}内嵌封面 · {} → {}",
                    pending.side.label(),
                    theme::human_bytes(pending.bytes.len() as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.mp3_export_message = None;
                self.mp3_export_error = Some(format!(
                    "无法导出{}内嵌封面到 {}：{error}",
                    pending.side.label(),
                    destination.display()
                ));
            }
        }
    }

    pub fn sync_image_offset_drafts(&mut self) {
        self.image.offset_x_text = self.session.image.offset_x.to_string();
        self.image.offset_y_text = self.session.image.offset_y.to_string();
        self.image.search_radius_text = self.session.image.offset_search_radius.to_string();
    }

    pub fn start_image_export(
        &mut self,
        ui: &mut Ui<'_>,
        side: ImageExportSide,
        comparison: &fcompare_core::ImageComparison,
    ) {
        self.image.diff_export_message = None;
        self.image.diff_export_error = None;
        let format = self.image.export_format;
        match encode_image_export(comparison, side, &self.image.crop_text, format) {
            Ok((bytes, label)) => {
                self.image.pending_diff_png = Some(bytes);
                self.image.pending_export_label = label.clone();
                let dialog = FileDialog::save_file()
                    .title(format!("导出{label}"))
                    .file_name(default_image_export_filename(side, format))
                    .filter(format!("{} 图像", format.label()), &[format.extension()]);
                ui.show_file_dialog("image-diff-save", dialog);
            }
            Err(error) => {
                self.image.diff_export_error = Some(format!("无法导出图像：{error}"));
            }
        }
    }

    pub(crate) fn finish_diff_map_export(&mut self, destination: &Path) {
        let Some(bytes) = self.image.pending_diff_png.take() else {
            return;
        };
        for source in [&self.left_path, &self.right_path] {
            if source.trim().is_empty() {
                continue;
            }
            let source_path = Path::new(source);
            let same = destination == source_path
                || match (
                    std::fs::canonicalize(destination),
                    std::fs::canonicalize(source_path),
                ) {
                    (Ok(dest), Ok(src)) => dest == src,
                    _ => false,
                };
            if same {
                self.image.diff_export_error =
                    Some("拒绝覆盖源图像；请选择其他目标位置。".to_owned());
                return;
            }
        }
        match std::fs::write(destination, &bytes) {
            Ok(()) => {
                self.image.diff_export_error = None;
                self.image.diff_export_message = Some(format!(
                    "已导出{} · {} → {}",
                    self.image.pending_export_label,
                    theme::human_bytes(bytes.len() as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.image.diff_export_message = None;
                self.image.diff_export_error = Some(format!(
                    "无法导出{}到 {}：{error}",
                    self.image.pending_export_label,
                    destination.display()
                ));
            }
        }
    }

    /// Ask the native Save dialog where to extract one verified archive entry.
    /// Nothing is written until the dialog returns a user-chosen path.
    pub fn open_archive_export(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
        entry: &ArchiveEntry,
    ) {
        self.archive_error = None;
        self.archive_message = None;
        if entry.is_dir {
            self.archive_error = Some("目录条目不能作为文件解压。".into());
            return;
        }
        let default_name = entry
            .path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("archive-entry.bin");
        self.archive_export = Some(PendingArchiveExport {
            side,
            archive_path: archive_path.to_path_buf(),
            entry: entry.clone(),
        });
        let dialog = FileDialog::save_file()
            .title(format!("解压{}压缩包条目", side.label()))
            .file_name(default_name);
        ui.show_file_dialog("archive-extract", dialog);
    }

    pub(crate) fn finish_archive_export(&mut self, destination: &Path) {
        let Some(pending) = self.archive_export.take() else {
            return;
        };
        let overwrites_source = destination == pending.archive_path
            || match (
                std::fs::canonicalize(destination),
                std::fs::canonicalize(&pending.archive_path),
            ) {
                (Ok(destination), Ok(source)) => destination == source,
                _ => false,
            };
        if overwrites_source {
            self.archive_message = None;
            self.archive_error = Some("拒绝覆盖源压缩包；请选择其他目标位置。".into());
            return;
        }
        match extract_archive_entry(&pending.archive_path, &pending.entry, destination) {
            Ok(bytes) => {
                self.archive_error = None;
                self.archive_message = Some(format!(
                    "已解压{}压缩包条目 · {} · {} → {}",
                    pending.side.label(),
                    pending.entry.path,
                    theme::human_bytes(bytes as u64),
                    destination.display()
                ));
            }
            Err(error) => {
                self.archive_message = None;
                self.archive_error = Some(format!("无法解压 {}：{error}", pending.entry.path));
            }
        }
    }

    /// Ask the native folder picker for an empty destination and then extract
    /// every verified file entry of one archive into it.
    pub fn open_archive_extract_all(
        &mut self,
        ui: &mut Ui<'_>,
        side: TextEditSide,
        archive_path: &Path,
    ) {
        self.archive_message = None;
        self.archive_error = None;
        self.archive_extract_all = Some(PendingArchiveExtractAll {
            side,
            archive_path: archive_path.to_path_buf(),
        });
        let dialog =
            FileDialog::open_folder().title(format!("解压{}的全部压缩包条目", side.label()));
        ui.show_file_dialog("archive-extract-all", dialog);
    }

    pub(crate) fn finish_archive_extract_all(&mut self, destination: &Path) {
        let Some(pending) = self.archive_extract_all.take() else {
            return;
        };
        match extract_archive_all(&pending.archive_path, destination) {
            Ok(outcome) => {
                self.archive_error = None;
                self.archive_message = Some(format!(
                    "已解压{}的全部 {} 个压缩包条目 · {} → {}",
                    pending.side.label(),
                    outcome.files,
                    theme::human_bytes(outcome.bytes),
                    destination.display()
                ));
            }
            Err(error) => {
                self.archive_message = None;
                self.archive_error = Some(format!("无法解压全部条目：{error}"));
            }
        }
    }
}
