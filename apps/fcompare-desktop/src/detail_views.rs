//! Result views for tables, images, binary files, MP3 headers and version
//! strings, plus the three-way merge workspace. The visual language matches
//! `views.rs`: a summary header, one scrollable data surface and explicit
//! controls for every action.

use cpui::{Bitmap, Color, FileDialog, Font, IconName, Painter, Rect, Scrollbar, Sizing, Ui};
use fcompare_core::hex::HexRow;
use fcompare_core::hex::{to_ascii, to_hex};
use fcompare_core::image_compare::RawImage;
use fcompare_core::version::{VersionDifference, VersionOrdering};
use fcompare_core::{
    ConflictChoice, ImageComparison, Mp3Comparison, RowKind, TableComparison, VersionComparison,
    VersionRanking, table_row_tsv,
};

use crate::app::{
    FCompareApp, ImageCache, Results, TextEditSide, version_ranking_tsv, visible_rank_entries,
};
use crate::theme::{self, Palette};
use crate::views::{apply_view_filter, filter_bar, minor_text_key, navigate, pill, result_header};

// -------------------------------------------------------------------------- shared little widgets

fn stat_tile(
    ui: &mut Ui<'_>,
    pal: &Palette,
    width: f32,
    label: &str,
    value: String,
    tone: Option<Color>,
) {
    ui.column()
        .w(width)
        .p(11.0)
        .gap(2.0)
        .rounded(12.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .children(|ui| {
            ui.text(label).muted().text_sm();
            let text = ui
                .text(value)
                .font_bold()
                .text_size(18.0)
                .w_fill()
                .truncate();
            if let Some(color) = tone {
                text.text_color(color);
            }
        });
}

fn row_kind_marker(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Equal => "",
        RowKind::Changed => "≠",
        RowKind::LeftOnly => "←",
        RowKind::RightOnly => "→",
    }
}

fn row_kind_label(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Equal => "相同",
        RowKind::Changed => "已修改",
        RowKind::LeftOnly => "仅左侧",
        RowKind::RightOnly => "仅右侧",
    }
}

fn row_kind_color(kind: RowKind, pal: &Palette) -> Color {
    match kind {
        RowKind::Equal => pal.muted,
        RowKind::Changed => pal.amber,
        RowKind::LeftOnly => pal.rose,
        RowKind::RightOnly => pal.green,
    }
}

fn row_kind_soft(kind: RowKind, pal: &Palette) -> Color {
    match kind {
        RowKind::Equal => pal.surface,
        RowKind::Changed => pal.amber_soft,
        RowKind::LeftOnly => pal.rose_soft,
        RowKind::RightOnly => pal.green_soft,
    }
}

fn display_cell(value: &str) -> String {
    if value.is_empty() {
        "∅".to_owned()
    } else {
        value.replace('\n', "\\n").replace('\t', "\\t")
    }
}

// -------------------------------------------------------------------------- table view

const TABLE_ROW_HEIGHT: f32 = 34.0;

fn visible_table(comp: &TableComparison, app: &FCompareApp) -> Vec<usize> {
    let matcher = crate::views::FilterQuery::new(&app.filter, app.session.filter_regex);
    let indices: Vec<usize> = comp
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let texts = row
                .left
                .iter()
                .chain(row.right.iter())
                .map(String::as_str)
                .chain(std::iter::once(row_kind_label(row.kind)));
            if !matcher.matches(texts) {
                return None;
            }
            Some(index)
        })
        .collect();
    apply_view_filter(
        indices,
        comp.rows.len(),
        app.session.effective_view_filter(),
        |index| !comp.rows[index].kind.is_difference(),
        |index| is_minor_table_row(comp, index),
        app.session.context_lines,
    )
}

fn is_minor_table_row(comp: &TableComparison, index: usize) -> bool {
    let row = &comp.rows[index];
    if row.kind != RowKind::Changed || row.changed_columns.is_empty() {
        return false;
    }
    row.changed_columns.iter().all(|&column| {
        let left = row.left_cell(column);
        let right = row.right_cell(column);
        left != right && minor_text_key(left) == minor_text_key(right)
    })
}

fn table_row_numbers(row: &fcompare_core::table::TableRow) -> String {
    match (row.left_no, row.right_no) {
        (Some(left), Some(right)) => format!("L{left} ↔ R{right}"),
        (Some(left), None) => format!("L{left}"),
        (None, Some(right)) => format!("R{right}"),
        (None, None) => "—".to_owned(),
    }
}

fn table_row_label(comp: &TableComparison, index: usize) -> String {
    let row = &comp.rows[index];
    let column_count = comp.columns.len().max(row.left.len()).max(row.right.len());
    let mut pieces: Vec<String> = Vec::new();
    if row.kind == RowKind::Changed && !row.changed_columns.is_empty() {
        for &column in row.changed_columns.iter().take(3) {
            let name = comp
                .columns
                .get(column)
                .cloned()
                .unwrap_or_else(|| format!("列 {}", column + 1));
            pieces.push(format!(
                "{name}: {} → {}",
                display_cell(row.left_cell(column)),
                display_cell(row.right_cell(column))
            ));
        }
        if row.changed_columns.len() > 3 {
            pieces.push(format!("另外 {} 列有修改", row.changed_columns.len() - 3));
        }
    } else {
        for column in 0..column_count.min(4) {
            let name = comp
                .columns
                .get(column)
                .cloned()
                .unwrap_or_else(|| format!("列 {}", column + 1));
            let value = if row.left.get(column).is_some() {
                row.left_cell(column)
            } else {
                row.right_cell(column)
            };
            pieces.push(format!("{name}={}", display_cell(value)));
        }
        if column_count > 4 {
            pieces.push(format!("另外 {} 列", column_count - 4));
        }
    }
    if pieces.is_empty() {
        "（空记录）".to_owned()
    } else {
        pieces.join("   ·   ")
    }
}

pub fn table_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &TableComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let summary = format!(
        "{} 列 · 左侧 {} 条记录 · 右侧 {} 条记录 · {} 条修改 · {} 条删除 · {} 条插入 · {} 条相同 · {:.1} ms",
        comp.columns.len(),
        comp.left_record_count,
        comp.right_record_count,
        stats.changed,
        stats.deleted,
        stats.inserted,
        stats.equal,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);

    let initial = visible_table(comp, app);
    let action = filter_bar(ui, app, initial.len(), comp.rows.len(), true);
    let visible = visible_table(comp, app);
    if app.selected.is_some_and(|index| index >= visible.len()) {
        app.selected = None;
    }
    let landmarks: Vec<usize> = comp.hunks.iter().map(|hunk| hunk.start).collect();
    if let Some(target) = navigate(&visible, &landmarks, app.selected, action) {
        app.selected = Some(target);
        app.scroll_request = Some(target);
    }
    if visible.is_empty() {
        if comp.rows.is_empty() {
            ui.column()
                .w_fill()
                .h_fill()
                .gap(6.0)
                .items_center()
                .justify_center()
                .children(|ui| {
                    ui.text("没有可比较的记录").font_semibold();
                    ui.text("文件仅包含表头，或所有记录均被跳过。")
                        .muted()
                        .text_sm();
                });
        } else {
            ui.column()
                .w_fill()
                .h_fill()
                .gap(6.0)
                .items_center()
                .justify_center()
                .children(|ui| {
                    ui.text("没有符合当前条件的行").font_semibold();
                    ui.text("请清空搜索，或切换到“全部”视图筛选。")
                        .muted()
                        .text_sm();
                });
        }
        return;
    }

    let selected_now = app.selected;
    let mut clicked: Option<usize> = None;
    let response = ui
        .list(visible.len())
        .row_height(TABLE_ROW_HEIGHT)
        .h_fill()
        .scrollbar(Scrollbar::Auto)
        .show(|ui, visible_index| {
            let row = &comp.rows[visible[visible_index]];
            let selected = selected_now == Some(visible_index);
            let background = if selected {
                pal.selected
            } else {
                row_kind_soft(row.kind, pal)
            };
            let marker_color = row_kind_color(row.kind, pal);
            let ((), hit) = ui
                .row()
                .w_fill()
                .h(TABLE_ROW_HEIGHT)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .bg(background)
                .children_with_response(|ui| {
                    ui.row().w(86.0).children(|ui| {
                        ui.text(table_row_numbers(row)).mono().text_sm().muted();
                    });
                    ui.row().w(20.0).children(|ui| {
                        ui.text(row_kind_marker(row.kind))
                            .font_bold()
                            .text_size(15.0)
                            .text_color(marker_color);
                    });
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        ui.text(table_row_label(comp, visible[visible_index]))
                            .w_fill()
                            .truncate()
                            .font_medium()
                            .text_color(pal.text);
                    });
                    ui.row().w(72.0).justify_end().children(|ui| {
                        let chip_bg = row_kind_soft(row.kind, pal);
                        ui.column()
                            .px(7.0)
                            .py(2.0)
                            .rounded(999.0)
                            .bg(chip_bg)
                            .children(|ui| {
                                ui.text(row_kind_label(row.kind))
                                    .text_sm()
                                    .text_color(marker_color);
                            });
                    });
                });
            if hit.clicked() {
                clicked = Some(visible_index);
            }
        });
    if let Some(index) = clicked {
        app.selected = Some(index);
    }
    if let Some(request) = app
        .scroll_request
        .take()
        .filter(|request| *request < visible.len())
    {
        ui.scroll_to_row(&response, request);
    }

    if let Some(selected) = app.selected.filter(|index| *index < visible.len()) {
        let row = &comp.rows[visible[selected]];
        let column_count = comp.columns.len().max(row.left.len()).max(row.right.len());
        let mut copy_row: Option<bool> = None;
        ui.column()
            .w_fill()
            .h(190.0)
            .p(11.0)
            .gap(6.0)
            .bg(pal.surface)
            .border(1.0, pal.border)
            .rounded(12.0)
            .children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("记录明细").font_semibold().text_sm();
                    ui.text(table_row_numbers(row)).mono().text_sm().muted();
                    let chip_bg = row_kind_soft(row.kind, pal);
                    ui.column()
                        .px(7.0)
                        .py(2.0)
                        .rounded(999.0)
                        .bg(chip_bg)
                        .children(|ui| {
                            ui.text(row_kind_label(row.kind))
                                .text_sm()
                                .text_color(row_kind_color(row.kind, pal));
                        });
                    ui.row().w_fill().justify_end().gap(6.0).children(|ui| {
                        if row.left_no.is_some()
                            && ui
                                .button("复制左侧记录")
                                .icon(IconName::Copy)
                                .ghost()
                                .small()
                                .clicked()
                        {
                            copy_row = Some(true);
                        }
                        if row.right_no.is_some()
                            && ui
                                .button("复制右侧记录")
                                .icon(IconName::Copy)
                                .ghost()
                                .small()
                                .clicked()
                        {
                            copy_row = Some(false);
                        }
                    });
                });
                ui.scroll()
                    .w_fill()
                    .h_fill()
                    .scrollbar(Scrollbar::Auto)
                    .children(|ui| {
                        ui.flow().w_fill().gap(8.0).children(|ui| {
                            for column in 0..column_count {
                                let name = comp
                                    .columns
                                    .get(column)
                                    .cloned()
                                    .unwrap_or_else(|| format!("列 {}", column + 1));
                                let changed = row.cell_changed(column);
                                let left = row.left_cell(column).to_owned();
                                let right = row.right_cell(column).to_owned();
                                let card_bg = if changed {
                                    pal.amber_soft
                                } else {
                                    pal.surface_alt
                                };
                                ui.column()
                                    .w(212.0)
                                    .p(8.0)
                                    .gap(2.0)
                                    .rounded(8.0)
                                    .bg(card_bg)
                                    .children(|ui| {
                                        ui.row().gap(5.0).items_center().children(|ui| {
                                            ui.text(format!("{}", column + 1))
                                                .mono()
                                                .text_sm()
                                                .muted();
                                            ui.text(name)
                                                .font_semibold()
                                                .text_sm()
                                                .truncate()
                                                .w_fill();
                                            if changed {
                                                ui.text("≠").font_bold().text_color(pal.amber);
                                            }
                                        });
                                        ui.text(format!("左侧   {}", display_cell(&left)))
                                            .text_sm()
                                            .selectable();
                                        ui.text(format!("右侧   {}", display_cell(&right)))
                                            .text_sm()
                                            .muted()
                                            .selectable();
                                    });
                            }
                        });
                    });
            });
        if let Some(is_left) = copy_row {
            let cells = if is_left { &row.left } else { &row.right };
            ui.copy_text(table_row_tsv(cells));
            ui.toast(if is_left {
                "左侧记录已复制为 TSV"
            } else {
                "右侧记录已复制为 TSV"
            })
            .success();
        }
    }
}

// -------------------------------------------------------------------------- image view

fn ensure_image_cache(app: &mut FCompareApp, comp: &ImageComparison) {
    if app.image.generation == app.generation {
        return;
    }
    let offset_x_text = app.image.offset_x_text.clone();
    let offset_y_text = app.image.offset_y_text.clone();
    let search_radius_text = app.image.search_radius_text.clone();
    let mut cache = ImageCache {
        generation: app.generation,
        zoom: 1.0,
        reset_pan: true,
        offset_x_text,
        offset_y_text,
        search_radius_text,
        ..Default::default()
    };
    cache.left = Bitmap::from_rgba(comp.left.width, comp.left.height, comp.left.rgba.clone());
    cache.right = Bitmap::from_rgba(comp.right.width, comp.right.height, comp.right.rgba.clone());
    cache.diff = Bitmap::from_rgba(comp.diff.width, comp.diff.height, comp.diff.rgba.clone());
    if cache.left.is_none() || cache.right.is_none() || cache.diff.is_none() {
        cache.error = Some("无法把图像的一侧解码为预览位图。".into());
    }
    app.image = cache;
}

fn cover_bitmap(bytes: Option<&[u8]>) -> Option<Bitmap> {
    let rgba = image::load_from_memory(bytes?).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Bitmap::from_rgba(width, height, rgba.into_raw())
}

fn ensure_mp3_cover_cache(app: &mut FCompareApp, comp: &Mp3Comparison) {
    if app.mp3_cover.generation == app.generation {
        return;
    }
    app.mp3_cover.generation = app.generation;
    app.mp3_cover.left = cover_bitmap(comp.left.id3.picture_bytes.as_deref());
    app.mp3_cover.right = cover_bitmap(comp.right.id3.picture_bytes.as_deref());
}

fn mp3_cover_panel(
    ui: &mut Ui<'_>,
    pal: &Palette,
    title: &str,
    metadata: Option<&str>,
    bitmap: Option<&Bitmap>,
) -> bool {
    let mut export_requested = false;
    ui.column()
        .w_fill()
        .p(12.0)
        .gap(6.0)
        .rounded(12.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .children(|ui| {
            ui.text(title).font_semibold();
            if let Some(metadata) = metadata {
                ui.text(metadata).mono().text_sm().muted();
            }
            if let Some(bitmap) = bitmap {
                let (width, height) = bitmap.size();
                if width > 0 && height > 0 {
                    let max_width = ui.available_width().clamp(160.0, 420.0);
                    let scale = (max_width / width as f32).min(260.0 / height as f32);
                    ui.image(bitmap)
                        .size(width as f32 * scale, height as f32 * scale)
                        .alt(format!("{title} 内嵌封面预览"));
                } else {
                    ui.text("封面尺寸为空，无法显示预览。").muted().text_sm();
                }
            } else if metadata.is_some() {
                ui.text("这一侧有封面元数据，但图像数据无法解码为预览。")
                    .text_sm()
                    .text_color(pal.rose);
            } else {
                ui.text("这一侧没有内嵌封面。").muted().text_sm();
            }
            if metadata.is_some() && ui.button("导出封面…").small().outline().clicked() {
                export_requested = true;
            }
        });
    export_requested
}

#[allow(clippy::too_many_arguments)]
fn image_panel(
    ui: &mut Ui<'_>,
    pal: &Palette,
    title: &str,
    subtitle: &str,
    bitmap: Option<&Bitmap>,
    max_width: f32,
    zoom: f32,
    drag_pointer: &mut Option<(f32, f32)>,
    reset_pan: bool,
    pan: Option<(f32, f32)>,
) {
    let palette = pal;
    ui.column()
        .w_fill()
        .p(12.0)
        .gap(6.0)
        .bg(palette.surface)
        .border(1.0, palette.border)
        .rounded(14.0)
        .children(|ui| {
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(title).font_semibold();
                    ui.text(subtitle).text_sm().muted().mono();
                });
            if let Some(bitmap) = bitmap {
                let (width, height) = bitmap.size();
                if width > 0 && height > 0 {
                    let w = width as f32;
                    let h = height as f32;
                    let fit = (max_width / w).min(400.0 / h).min(2.0);
                    let view_width = (w * fit).max(24.0);
                    let view_height = (h * fit).max(24.0);
                    let (_, area) = ui
                        .scroll()
                        .both_axes()
                        .w(view_width)
                        .h(view_height)
                        .gap(0.0)
                        .scrollbar(if zoom > 1.0 {
                            Scrollbar::Auto
                        } else {
                            Scrollbar::Hover
                        })
                        .children_with_response(|ui| {
                            ui.image(bitmap)
                                .size(view_width * zoom, view_height * zoom)
                                .alt(format!("{title} 图像预览"));
                        });
                    if reset_pan {
                        ui.set_scroll_offset(&area, 0.0);
                        ui.set_scroll_offset_x(&area, 0.0);
                        *drag_pointer = None;
                    } else if let Some((dx, dy)) = pan {
                        let x = (ui.scroll_offset_x(&area) + dx).max(0.0);
                        let y = (ui.scroll_offset(&area) + dy).max(0.0);
                        ui.set_scroll_offset_x(&area, x);
                        ui.set_scroll_offset(&area, y);
                    }
                    if let Some((mx, my)) = ui.pointer() {
                        if area.pressed() {
                            if let Some((last_x, last_y)) = *drag_pointer {
                                let x = (ui.scroll_offset_x(&area) - (mx - last_x)).max(0.0);
                                let y = (ui.scroll_offset(&area) - (my - last_y)).max(0.0);
                                ui.set_scroll_offset_x(&area, x);
                                ui.set_scroll_offset(&area, y);
                            }
                            *drag_pointer = Some((mx, my));
                        } else {
                            *drag_pointer = None;
                        }
                    } else {
                        *drag_pointer = None;
                    }
                } else {
                    ui.text("这张图像没有像素。").muted();
                }
            } else {
                ui.text("无法预览。").muted();
            }
        });
}

fn luminance_histogram(image: &RawImage) -> ([u64; 256], f64) {
    let mut histogram = [0_u64; 256];
    let mut luminance_sum = 0_u64;
    for pixel in image.rgba.chunks_exact(4) {
        let luminance = ((u32::from(pixel[0]) * 299
            + u32::from(pixel[1]) * 587
            + u32::from(pixel[2]) * 114
            + 500)
            / 1000) as usize;
        histogram[luminance] += 1;
        luminance_sum += luminance as u64;
    }
    let pixels = image.rgba.len() as u64 / 4;
    let mean = if pixels == 0 {
        0.0
    } else {
        luminance_sum as f64 / pixels as f64
    };
    (histogram, mean)
}

fn paint_luminance_histogram(painter: &mut Painter<'_>, histogram: &[u64; 256], pal: &Palette) {
    let (width, height) = painter.size();
    if width < 2.0 || height < 2.0 {
        return;
    }
    painter.rect(Rect::new(0.0, 0.0, width, height), pal.surface_alt);
    let peak = histogram.iter().copied().max().unwrap_or(0).max(1) as f32;
    let bar_width = (width / 256.0).max(1.0);
    let baseline = height - 1.0;
    let usable = (height - 6.0).max(1.0);
    for (index, count) in histogram.iter().enumerate() {
        if *count == 0 {
            continue;
        }
        let bar_height = ((*count as f32 / peak) * usable).max(1.0);
        let x = (index as f32 * width / 256.0).min((width - bar_width).max(0.0));
        painter.rect(
            Rect::new(x, baseline - bar_height, bar_width, bar_height),
            pal.accent,
        );
    }
}

fn histogram_panel(ui: &mut Ui<'_>, pal: &Palette, title: &str, histogram: &[u64; 256], mean: f64) {
    ui.column()
        .w_fill()
        .p(10.0)
        .gap(5.0)
        .rounded(12.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(title).font_semibold();
                    ui.text(format!("平均亮度 {mean:.1}")).muted().text_sm();
                });
            ui.canvas(Sizing::FILL, 86.0)
                .aria_label(format!("{title} 亮度直方图"))
                .paint(|painter| paint_luminance_histogram(painter, histogram, pal));
            ui.text("0 暗 → 255 亮 · 统计全部像素，不改变差异判定")
                .muted()
                .text_sm();
        });
}

pub fn image_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &ImageComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let summary = format!(
        "{}×{} 左侧 · {}×{} 右侧 · {:.2}% 像素不同 · 最大 Δ {} · 平均绝对误差 {:.2} · {:.1} ms",
        stats.left_width,
        stats.left_height,
        stats.right_width,
        stats.right_height,
        stats.differing_percent,
        stats.max_channel_delta,
        stats.mean_absolute_error,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);
    ensure_image_cache(app, comp);

    let max_width = (ui.available_width() - 64.0).clamp(220.0, 620.0);
    let zoom = app.image.zoom.clamp(0.5, 2.0);
    let mut pending_zoom = None;
    let mut pending_pan: Option<(f32, f32)> = None;
    let mut pending_export: Option<crate::app::ImageExportSide> = None;
    let mut export_format = app.image.export_format;
    let mut export_crop_text = app.image.crop_text.clone();
    let diff_export_message = app.image.diff_export_message.clone();
    let diff_export_error = app.image.diff_export_error.clone();
    let left_bitmap = app.image.left.clone();
    let right_bitmap = app.image.right.clone();
    let diff_bitmap = app.image.diff.clone();
    let error = app.image.error.clone();
    let mut drag_pointer = app.image.drag_pointer;
    let reset_pan = app.image.reset_pan;
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(10.0)
        .scrollbar(Scrollbar::Auto)
        .children(|ui| {
            ui.flow().w_fill().gap(8.0).children(|ui| {
                stat_tile(
                    ui,
                    pal,
                    132.0,
                    "左侧尺寸",
                    format!("{} × {}", stats.left_width, stats.left_height),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    132.0,
                    "右侧尺寸",
                    format!("{} × {}", stats.right_width, stats.right_height),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    146.0,
                    "不同像素",
                    format!("{}", stats.differing_pixels),
                    Some(if stats.differing_pixels == 0 {
                        pal.green
                    } else {
                        pal.amber
                    }),
                );
                stat_tile(
                    ui,
                    pal,
                    132.0,
                    "像素差异率",
                    format!("{:.3}%", stats.differing_percent),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    132.0,
                    "最大通道差 Δ",
                    format!("{}", stats.max_channel_delta),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    132.0,
                    "平均绝对误差",
                    format!("{:.3}", stats.mean_absolute_error),
                    None,
                );
            });
            if let (Some(left), Some(right)) = (&comp.left_metadata, &comp.right_metadata) {
                let show_orientation = left.exif_orientation != 1 || right.exif_orientation != 1;
                let orientation = |metadata: &fcompare_core::ImageFileMetadata| {
                    if show_orientation {
                        format!(
                            " · EXIF 方向 {}（{}，已自动应用）",
                            metadata.exif_orientation,
                            metadata.exif_orientation_label()
                        )
                    } else {
                        String::new()
                    }
                };
                ui.text(format!(
                    "左侧文件：{} · {} · {} 位/像素 · {}{}",
                    left.format,
                    left.decoded_color,
                    left.bits_per_pixel,
                    theme::human_bytes(left.file_size),
                    orientation(left)
                ))
                .muted()
                .text_sm();
                ui.text(format!(
                    "右侧文件：{} · {} · {} 位/像素 · {}{}",
                    right.format,
                    right.decoded_color,
                    right.bits_per_pixel,
                    theme::human_bytes(right.file_size),
                    orientation(right)
                ))
                .muted()
                .text_sm();
                if left != right {
                    ui.text(
                        "文件格式、解码色彩、EXIF 方向或文件大小不同（仅供参考，不改变像素判定）。",
                    )
                    .text_sm()
                    .text_color(pal.amber);
                }
            }
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                ui.text("图像缩放").font_semibold();
                if zoom > 0.5 && ui.button("-").small().outline().clicked() {
                    pending_zoom = Some((zoom * 0.8).max(0.5));
                }
                ui.text(format!("{:.0}%", zoom * 100.0))
                    .mono()
                    .font_semibold();
                if zoom < 2.0 && ui.button("+").small().outline().clicked() {
                    pending_zoom = Some((zoom * 1.25).min(2.0));
                }
                if zoom != 1.0 && ui.button("适合窗口").small().outline().clicked() {
                    pending_zoom = Some(1.0);
                }
                if zoom > 1.0 {
                    for (label, dx, dy) in [
                        ("← 左移", -80.0, 0.0),
                        ("右移 →", 80.0, 0.0),
                        ("↑ 上移", 0.0, -60.0),
                        ("下移 ↓", 0.0, 60.0),
                    ] {
                        if ui.button(label).small().outline().clicked() {
                            pending_pan = Some((dx, dy));
                        }
                    }
                }
                ui.text("适合窗口 = 100% · 缩放范围 50%–200%")
                    .muted()
                    .text_sm();
            });
            ui.column().w_fill().gap(6.0).children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("导出图像").font_semibold();
                    let formats =
                        fcompare_core::ImageExportFormat::ALL.map(|f| (f, f.label()));
                    ui.select(&mut export_format, &formats);
                    for (label, side) in [
                        ("导出左图…", crate::app::ImageExportSide::Left),
                        ("导出右图…", crate::app::ImageExportSide::Right),
                        ("导出差异图…", crate::app::ImageExportSide::Diff),
                    ] {
                        if ui.button(label).small().outline().clicked() {
                            pending_export = Some(side);
                        }
                    }
                });
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("裁剪 (X,Y,宽,高 · 0 起，留空全图)").muted().text_sm();
                    ui.text_input(&mut export_crop_text)
                        .placeholder("例如 0,0,100,80")
                        .w_fill();
                });
                let crop_trimmed = export_crop_text.trim();
                let crop_check = if crop_trimmed.is_empty() {
                    Ok(None)
                } else {
                    fcompare_core::parse_image_crop(crop_trimmed).map(Some)
                };
                match crop_check {
                    Ok(Some(crop)) => match crop.validate(stats.canvas_width, stats.canvas_height) {
                        Ok(()) => {
                            ui.text(format!(
                                "导出区域：({},{}) {}×{} · 左/右导出使用对齐后画布 {}×{} · JPEG 不保留透明通道",
                                crop.x, crop.y, crop.width, crop.height, stats.canvas_width, stats.canvas_height
                            ))
                            .muted()
                            .text_sm();
                        }
                        Err(e) => {
                            ui.text(format!("裁剪超出对齐画布：{e}")).text_sm().text_color(pal.amber);
                        }
                    },
                    Ok(None) => {
                        ui.text(format!(
                            "整幅对齐画布 {}×{} · 偏移对齐后左/右图取同一坐标系 · JPEG 不保留透明通道",
                            stats.canvas_width, stats.canvas_height
                        ))
                        .muted()
                        .text_sm();
                    }
                    Err(e) => {
                        ui.text(format!("裁剪格式错误：{e}")).text_sm().text_color(pal.amber);
                    }
                }
            });
            if !stats.same_dimensions {
                ui.row()
                    .w_fill()
                    .p(10.0)
                    .gap(8.0)
                    .rounded(10.0)
                    .bg(pal.amber_soft)
                    .children(|ui| {
                        ui.text("!").font_bold().text_color(pal.amber);
                        ui.text(format!(
                            "尺寸不同：比较画布为 {} × {}。仅在一侧存在的像素按不同处理。",
                            stats.canvas_width, stats.canvas_height
                        ))
                        .text_sm()
                        .text_color(pal.text);
                    });
            }
            if let Some(error) = &error {
                ui.text(error).text_color(pal.rose);
            }
            if comp.options.tolerance > 0 || comp.options.ignore_alpha {
                ui.text(format!(
                    "每通道容差 ±{}{}",
                    comp.options.tolerance,
                    if comp.options.ignore_alpha {
                        " · 忽略 alpha"
                    } else {
                        ""
                    }
                ))
                .muted()
                .text_sm();
            }
            if stats.applied_offset_x != 0
                || stats.applied_offset_y != 0
                || comp.options.auto_align_offset
            {
                ui.text(format!(
                    "对齐偏移：右图相对左图 ({}, {}){}",
                    stats.applied_offset_x,
                    stats.applied_offset_y,
                    if comp.options.auto_align_offset {
                        format!("（自动搜索 ±{} px）", comp.options.offset_search_radius)
                    } else {
                        "（手动）".to_owned()
                    }
                ))
                .text_sm()
                .muted();
            }
            if let Some(message) = &diff_export_message {
                ui.text(message.clone()).text_sm().text_color(pal.green);
            }
            if let Some(error) = &diff_export_error {
                ui.text(error.clone()).text_sm().text_color(pal.rose);
            }
            image_panel(
                ui,
                pal,
                "左侧",
                &format!("{} × {} 像素", stats.left_width, stats.left_height),
                left_bitmap.as_ref(),
                max_width,
                zoom,
                &mut drag_pointer,
                reset_pan,
                pending_pan,
            );
            image_panel(
                ui,
                pal,
                "右侧",
                &format!("{} × {} 像素", stats.right_width, stats.right_height),
                right_bitmap.as_ref(),
                max_width,
                zoom,
                &mut drag_pointer,
                reset_pan,
                pending_pan,
            );
            image_panel(
                ui,
                pal,
                "差异叠加图",
                &format!(
                    "{} × {} 像素 · 高亮显示有变化的像素",
                    stats.canvas_width, stats.canvas_height
                ),
                diff_bitmap.as_ref(),
                max_width,
                zoom,
                &mut drag_pointer,
                reset_pan,
                pending_pan,
            );
            let (left_histogram, left_mean) = luminance_histogram(&comp.left);
            let (right_histogram, right_mean) = luminance_histogram(&comp.right);
            ui.row().w_fill().gap(10.0).children(|ui| {
                histogram_panel(ui, pal, "左侧亮度直方图", &left_histogram, left_mean);
                histogram_panel(ui, pal, "右侧亮度直方图", &right_histogram, right_mean);
            });
            ui.text("叠加图在本地根据两张图像生成，像素不会离开本机。")
                .muted()
                .text_sm();
        });
    if let Some(zoom) = pending_zoom {
        app.image.zoom = zoom;
        app.image.reset_pan = true;
        app.image.drag_pointer = None;
    }
    app.image.export_format = export_format;
    app.image.crop_text = export_crop_text;
    if let Some(side) = pending_export {
        app.start_image_export(ui, side, comp);
    }
    app.image.drag_pointer = drag_pointer;
    app.image.reset_pan = false;
}

// -------------------------------------------------------------------------- hex view

const HEX_ROW_HEIGHT: f32 = 42.0;
const HEX_GUTTER: f32 = 24.0;
const HEX_CELL_WIDTH: f32 = 18.0;

fn visible_hex(comp: &fcompare_core::HexComparison, app: &FCompareApp) -> Vec<usize> {
    let matcher = crate::views::FilterQuery::new(&app.filter, app.session.filter_regex);
    let indices: Vec<usize> = comp
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let left_hex = to_hex(&row.left);
            let right_hex = to_hex(&row.right);
            let left_ascii = to_ascii(&row.left);
            let right_ascii = to_ascii(&row.right);
            if !matcher.matches([
                left_hex.as_str(),
                right_hex.as_str(),
                left_ascii.as_str(),
                right_ascii.as_str(),
            ]) {
                return None;
            }
            Some(index)
        })
        .collect();
    apply_view_filter(
        indices,
        comp.rows.len(),
        app.session.effective_view_filter(),
        |index| !comp.rows[index].kind.is_difference(),
        |_| false,
        app.session.context_lines,
    )
}

fn paint_hex_row(painter: &mut Painter<'_>, row: &HexRow, selected: bool, pal: &Palette) {
    let (width, height) = painter.size();
    if width < 90.0 || height <= 1.0 {
        return;
    }
    let hover = painter.response().hovered();
    let gutter = HEX_GUTTER.min(width * 0.12);
    let lane_width = ((width - gutter) / 2.0).max(1.0);
    painter.rect(Rect::new(0.0, 0.0, width, height), pal.surface);

    let left_bg = if selected {
        pal.selected
    } else if hover {
        pal.hover
    } else {
        match row.kind {
            RowKind::Equal => pal.surface,
            RowKind::Changed => pal.amber_soft,
            RowKind::LeftOnly => pal.rose_soft,
            RowKind::RightOnly => pal.surface_alt,
        }
    };
    let right_bg = if selected {
        pal.selected
    } else if hover {
        pal.hover
    } else {
        match row.kind {
            RowKind::Equal => pal.surface,
            RowKind::Changed => pal.amber_soft,
            RowKind::LeftOnly => pal.surface_alt,
            RowKind::RightOnly => pal.green_soft,
        }
    };
    painter.rect(Rect::new(0.0, 0.0, lane_width, height), left_bg);
    painter.rect(
        Rect::new(lane_width + gutter, 0.0, lane_width, height),
        right_bg,
    );
    painter.rect(
        Rect::new(lane_width, 0.0, gutter, height),
        if selected {
            pal.selected
        } else {
            pal.surface_alt
        },
    );
    painter.line((lane_width, 0.0), (lane_width, height), 1.0, pal.border);
    painter.line(
        (lane_width + gutter, 0.0),
        (lane_width + gutter, height),
        1.0,
        pal.border,
    );
    painter.line((0.0, height - 0.5), (width, height - 0.5), 1.0, pal.border);

    let marker = row_kind_marker(row.kind);
    if !marker.is_empty() {
        let marker_font = Font::ui(12.0).bold();
        let marker_width = painter.measure(marker_font, marker);
        painter.text(
            marker_font,
            (
                lane_width + (gutter - marker_width) / 2.0,
                (height - 16.0) / 2.0,
            ),
            marker,
            row_kind_color(row.kind, pal),
        );
    }

    let font = Font::mono(10.5);
    let label_font = Font::mono(10.0);
    let cell_w = HEX_CELL_WIDTH;
    let hex_y = 21.0;
    let ascii_y = 5.0;
    let offset_w = painter.measure(label_font, "00000000");
    let ascii_offset = 8.0 + offset_w + 10.0;

    for (left_lane, bytes, changed, offset) in [
        (
            true,
            row.left.as_slice(),
            row.left_changed.as_slice(),
            row.left_offset,
        ),
        (
            false,
            row.right.as_slice(),
            row.right_changed.as_slice(),
            row.right_offset,
        ),
    ] {
        let lane_x = if left_lane { 0.0 } else { lane_width + gutter };
        let text_x = lane_x + 8.0;

        let offset_text = if bytes.is_empty() {
            "—".to_owned()
        } else {
            format!("{offset:08X}")
        };
        painter.text(
            label_font,
            (text_x, ascii_y),
            &offset_text,
            if selected { pal.text } else { pal.muted },
        );

        let mut ascii_x = text_x + ascii_offset;
        let ascii_limit = lane_x + lane_width - 4.0;
        for (i, &byte) in bytes.iter().enumerate() {
            let glyph = if (0x20..=0x7e).contains(&byte) {
                (byte as char).to_string()
            } else {
                "·".to_owned()
            };
            let width_glyph = painter.measure(label_font, &glyph);
            if ascii_x + width_glyph > ascii_limit {
                break;
            }
            let changed_byte = changed.get(i).copied().unwrap_or(false);
            let color = if changed_byte {
                if selected {
                    pal.changed_segment_text
                } else {
                    pal.amber
                }
            } else if selected {
                pal.text
            } else {
                pal.muted
            };
            painter.text(label_font, (ascii_x, ascii_y), &glyph, color);
            ascii_x += width_glyph;
        }

        let hex_limit = lane_x + lane_width - 4.0;
        for (i, &byte) in bytes.iter().enumerate() {
            let cell_x = text_x + i as f32 * cell_w;
            if cell_x + cell_w > hex_limit {
                break;
            }
            let changed_byte = changed.get(i).copied().unwrap_or(false);
            if changed_byte {
                let band = pal.changed_segment;
                painter.rounded(
                    Rect::new(cell_x - 1.0, hex_y - 2.0, cell_w - 1.0, 17.0),
                    3.0,
                    band,
                );
            }
            let text = format!("{byte:02X}");
            let text_width = painter.measure(font, &text);
            let color = if changed_byte {
                if selected {
                    pal.changed_segment_text
                } else {
                    pal.amber
                }
            } else {
                pal.text
            };
            painter.text(
                font,
                (cell_x + (cell_w - 2.0 - text_width) / 2.0, hex_y),
                &text,
                color,
            );
        }
        if bytes.is_empty() {
            painter.text(
                font,
                (text_x, hex_y),
                "（此侧没有字节）",
                if selected { pal.text } else { pal.muted },
            );
        }
    }
}

pub fn hex_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &fcompare_core::HexComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let summary = format!(
        "左侧 {} 字节 · 右侧 {} 字节 · {} 字节插入 · {} 字节删除 · {} 字节替换（左→右） · {} 个差异块 · {:.1} ms",
        stats.left_bytes,
        stats.right_bytes,
        stats.inserted_bytes,
        stats.deleted_bytes,
        stats.replaced_left_bytes,
        stats.hunks,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);

    let initial = visible_hex(comp, app);
    let action = filter_bar(ui, app, initial.len(), comp.rows.len(), true);
    let visible = visible_hex(comp, app);
    if app.selected.is_some_and(|index| index >= visible.len()) {
        app.selected = None;
    }
    let landmarks: Vec<usize> = comp.hunks.iter().map(|hunk| hunk.start).collect();
    if let Some(target) = navigate(&visible, &landmarks, app.selected, action) {
        app.selected = Some(target);
        app.scroll_request = Some(target);
    }
    if visible.is_empty() {
        ui.column()
            .w_fill()
            .h_fill()
            .gap(6.0)
            .items_center()
            .justify_center()
            .children(|ui| {
                if comp.rows.is_empty() {
                    ui.text("两个文件均为空").font_semibold();
                    ui.text("没有可显示的字节。").muted().text_sm();
                } else {
                    ui.text("没有符合当前条件的行").font_semibold();
                    ui.text("请清空搜索，或切换到“全部”视图筛选。")
                        .muted()
                        .text_sm();
                }
            });
        return;
    }

    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text(format!("{:08X}", comp.rows[0].left_offset))
            .mono()
            .text_sm()
            .muted();
        ui.column().w_fill().children(|_| {});
        ui.text(format!(
            "{} 字节变更 · {} 字节插入 · {} 字节删除",
            stats.replaced_left_bytes, stats.inserted_bytes, stats.deleted_bytes
        ))
        .muted()
        .text_sm();
    });

    let selected_now = app.selected;
    let mut clicked: Option<usize> = None;
    let response = ui
        .list(visible.len())
        .row_height(HEX_ROW_HEIGHT)
        .h_fill()
        .scrollbar(Scrollbar::Auto)
        .show(|ui, visible_index| {
            let row = &comp.rows[visible[visible_index]];
            let selected = selected_now == Some(visible_index);
            let label = format!(
                "十六进制行：左侧偏移 {}，右侧偏移 {}",
                row.left_offset, row.right_offset
            );
            let hit = ui
                .canvas(Sizing::FILL, HEX_ROW_HEIGHT)
                .focusable()
                .aria_label(label)
                .paint(|painter| paint_hex_row(painter, row, selected, pal));
            if hit.clicked() {
                clicked = Some(visible_index);
            }
        });
    if let Some(index) = clicked {
        app.selected = Some(index);
    }
    if let Some(request) = app
        .scroll_request
        .take()
        .filter(|request| *request < visible.len())
    {
        ui.scroll_to_row(&response, request);
    }
}

// -------------------------------------------------------------------------- mp3 view

fn mp3_property_rows(comparison: &Mp3Comparison) -> Vec<(&'static str, String, String)> {
    let left = &comparison.left;
    let right = &comparison.right;
    let mut rows = vec![
        ("MPEG 版本", left.version.clone(), right.version.clone()),
        ("层", left.layer.clone(), right.layer.clone()),
        (
            "采样率",
            format!("{} Hz", left.sample_rate),
            format!("{} Hz", right.sample_rate),
        ),
        (
            "声道",
            left.channels.to_string(),
            right.channels.to_string(),
        ),
        (
            "帧比特率",
            format!("{} kbps", left.bitrate_kbps),
            format!("{} kbps", right.bitrate_kbps),
        ),
        (
            "平均比特率",
            format!("{:.1} kbps", left.average_bitrate_kbps),
            format!("{:.1} kbps", right.average_bitrate_kbps),
        ),
        ("帧数", left.frames.to_string(), right.frames.to_string()),
        (
            "采样数",
            left.samples.to_string(),
            right.samples.to_string(),
        ),
        (
            "时长",
            format!("{:.3} s", left.duration_seconds),
            format!("{:.3} s", right.duration_seconds),
        ),
        (
            "比特率模式",
            left.bitrate_mode().to_owned(),
            right.bitrate_mode().to_owned(),
        ),
        (
            "VBR 头",
            left.vbr_header.clone().unwrap_or_else(|| "—".to_owned()),
            right.vbr_header.clone().unwrap_or_else(|| "—".to_owned()),
        ),
        (
            "声明帧数",
            left.declared_frames
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".to_owned()),
            right
                .declared_frames
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".to_owned()),
        ),
        (
            "文件大小",
            theme::human_bytes(left.file_size as u64),
            theme::human_bytes(right.file_size as u64),
        ),
    ];
    for ((label, left_value), (_, right_value)) in
        left.id3.fields().into_iter().zip(right.id3.fields())
    {
        if left_value.is_some() || right_value.is_some() {
            rows.push((
                label,
                left_value.unwrap_or("—").to_owned(),
                right_value.unwrap_or("—").to_owned(),
            ));
        }
    }
    rows
}

pub fn mp3_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &Mp3Comparison,
    pal: &Palette,
) {
    let summary = format!(
        "左侧 {} 帧 · 右侧 {} 帧 · {} 项差异 · 时长差 {:+.3} 秒 · {:.1} ms",
        comp.left.frames,
        comp.right.frames,
        comp.differences.len(),
        comp.duration_delta_seconds,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);
    if comp.left.id3.picture.is_some() || comp.right.id3.picture.is_some() {
        ensure_mp3_cover_cache(app, comp);
    }
    let left_cover = app.mp3_cover.left.clone();
    let right_cover = app.mp3_cover.right.clone();
    let mut export_request: Option<TextEditSide> = None;

    let identical = comp.is_identical();
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(10.0)
        .scrollbar(Scrollbar::Auto)
        .children(|ui| {
            ui.flow().w_fill().gap(8.0).children(|ui| {
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "左侧时长",
                    format!("{:.3} s", comp.left.duration_seconds),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "右侧时长",
                    format!("{:.3} s", comp.right.duration_seconds),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "时长差",
                    format!("{:+.3} s", comp.duration_delta_seconds),
                    Some(if comp.duration_delta_seconds.abs() < 1e-9 {
                        pal.green
                    } else {
                        pal.amber
                    }),
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "差异数",
                    comp.differences.len().to_string(),
                    Some(if comp.differences.is_empty() {
                        pal.green
                    } else {
                        pal.amber
                    }),
                );
            });

            if identical {
                ui.row()
                    .w_fill()
                    .p(10.0)
                    .gap(8.0)
                    .rounded(10.0)
                    .bg(pal.green_soft)
                    .children(|ui| {
                        ui.text("✓").font_bold().text_color(pal.green);
                        ui.text("未检测到音频属性或 ID3 标签差异。")
                            .font_medium()
                            .text_color(pal.green);
                    });
            } else if !comp.differences.is_empty() {
                ui.column()
                    .w_fill()
                    .p(11.0)
                    .gap(4.0)
                    .rounded(10.0)
                    .bg(pal.amber_soft)
                    .children(|ui| {
                        ui.text("差异项目").font_semibold().text_color(pal.amber);
                        for difference in &comp.differences {
                            ui.text(format!("• {difference}")).text_sm();
                        }
                    });
            }

            if comp.left.id3.picture.is_some() || comp.right.id3.picture.is_some() {
                ui.text("内嵌封面预览").font_semibold();
                ui.row().w_fill().gap(10.0).children(|ui| {
                    if mp3_cover_panel(
                        ui,
                        pal,
                        "左侧封面",
                        comp.left.id3.picture.as_deref(),
                        left_cover.as_ref(),
                    ) {
                        export_request = Some(TextEditSide::Left);
                    }
                    if mp3_cover_panel(
                        ui,
                        pal,
                        "右侧封面",
                        comp.right.id3.picture.as_deref(),
                        right_cover.as_ref(),
                    ) {
                        export_request = Some(TextEditSide::Right);
                    }
                });
                ui.text("预览来自 ID3 标签中首个内嵌封面；完整封面字段仍逐项参与比较与报告。")
                    .muted()
                    .text_sm();
                if let Some(message) = app.mp3_export_message.clone() {
                    ui.row()
                        .w_fill()
                        .p(10.0)
                        .gap(8.0)
                        .rounded(10.0)
                        .bg(pal.green_soft)
                        .children(|ui| {
                            ui.text("✓").font_bold().text_color(pal.green);
                            ui.text(message).font_medium().text_color(pal.green);
                        });
                }
                if let Some(error) = app.mp3_export_error.clone() {
                    ui.row()
                        .w_fill()
                        .p(10.0)
                        .gap(8.0)
                        .rounded(10.0)
                        .bg(pal.rose_soft)
                        .children(|ui| {
                            ui.text("!").font_bold().text_color(pal.rose);
                            ui.text(error).font_medium().text_color(pal.rose);
                        });
                }
            }

            ui.column().w_fill().gap(4.0).children(|ui| {
                ui.row()
                    .w_fill()
                    .gap(8.0)
                    .px(8.0)
                    .items_center()
                    .children(|ui| {
                        ui.row().w(156.0).children(|ui| {
                            ui.text("属性").text_sm().muted().font_semibold();
                        });
                        ui.row().w_fill().children(|ui| {
                            ui.text("左侧").text_sm().muted().font_semibold();
                        });
                        ui.row().w_fill().children(|ui| {
                            ui.text("右侧").text_sm().muted().font_semibold();
                        });
                    });
                for (label, left_value, right_value) in mp3_property_rows(comp) {
                    let changed = left_value != right_value;
                    let background = if changed { pal.amber_soft } else { pal.surface };
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .px(8.0)
                        .py(7.0)
                        .items_center()
                        .rounded(8.0)
                        .bg(background)
                        .children(|ui| {
                            ui.row().w(156.0).children(|ui| {
                                ui.text(label).text_sm().font_medium();
                            });
                            ui.row().w_fill().children(|ui| {
                                ui.text(left_value).mono().text_sm().text_color(if changed {
                                    pal.amber
                                } else {
                                    pal.text
                                });
                            });
                            ui.row().w_fill().children(|ui| {
                                ui.text(right_value)
                                    .mono()
                                    .text_sm()
                                    .text_color(if changed { pal.amber } else { pal.text });
                            });
                        });
                }
            });

            ui.text("MP3 分析只读取帧头和 ID3 标签，不进行音频解码，也不会上传。")
                .muted()
                .text_sm();
        });

    if let Some(side) = export_request {
        let bytes = match side {
            TextEditSide::Left => comp.left.id3.picture_bytes.as_deref(),
            TextEditSide::Right => comp.right.id3.picture_bytes.as_deref(),
        };
        if let Some(bytes) = bytes {
            app.open_mp3_cover_export(ui, side, bytes);
        }
    }
}

// -------------------------------------------------------------------------- version view

fn conflict_choice_label(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Left => "采用左侧",
        ConflictChoice::Right => "采用右侧",
        ConflictChoice::Both => "两侧都采用（先左后右）",
        ConflictChoice::Base => "保留基准",
    }
}

fn version_scheme_label(label: &str) -> &str {
    match label {
        "Auto" => "自动",
        "Natural" => "自然排序",
        other => other,
    }
}

fn version_difference_row(ui: &mut Ui<'_>, pal: &Palette, difference: &VersionDifference) {
    ui.row()
        .w_fill()
        .gap(8.0)
        .p(9.0)
        .items_center()
        .rounded(9.0)
        .bg(pal.surface_alt)
        .children(|ui| {
            ui.row().w(128.0).children(|ui| {
                ui.text(&difference.component)
                    .font_semibold()
                    .text_sm()
                    .text_color(pal.text);
            });
            ui.column().w_fill().gap(2.0).children(|ui| {
                ui.text("左侧").text_sm().muted();
                ui.text(&difference.left).mono().selectable();
            });
            ui.column().w_fill().gap(2.0).children(|ui| {
                ui.text("右侧").text_sm().muted();
                ui.text(&difference.right).mono().selectable();
            });
        });
}

fn version_tokens(ui: &mut Ui<'_>, pal: &Palette, title: &str, parts: &[String]) {
    ui.column()
        .w_fill()
        .gap(5.0)
        .p(10.0)
        .rounded(10.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .children(|ui| {
            ui.text(title).font_semibold().text_sm();
            if parts.is_empty() {
                ui.text("—").muted();
            } else {
                ui.flow().w_fill().gap(5.0).children(|ui| {
                    for (index, part) in parts.iter().enumerate() {
                        ui.column()
                            .px(7.0)
                            .py(3.0)
                            .rounded(6.0)
                            .bg(pal.surface_alt)
                            .border(1.0, pal.border)
                            .children(|ui| {
                                ui.text(format!("{}: {}", index + 1, part))
                                    .mono()
                                    .text_sm()
                                    .text_color(pal.text);
                            });
                    }
                });
            }
        });
}

pub fn version_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &VersionComparison,
    pal: &Palette,
) {
    let summary = format!(
        "{}  对比  {}  ·  {}  ·  {:.1} ms",
        comp.left_text.trim(),
        comp.right_text.trim(),
        version_scheme_label(comp.scheme.label()),
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);

    let (verdict, detail, foreground, background) = match comp.ordering {
        VersionOrdering::Less => ("<", "左侧版本排序在前", pal.blue, pal.blue_soft),
        VersionOrdering::Equal => ("=", "两个版本的优先级相同", pal.green, pal.green_soft),
        VersionOrdering::Greater => (">", "左侧版本排序在后", pal.violet, pal.violet_soft),
    };

    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(12.0)
        .scrollbar(Scrollbar::Auto)
        .children(|ui| {
            ui.column()
                .w_fill()
                .p(16.0)
                .gap(6.0)
                .rounded(14.0)
                .bg(background)
                .border(1.0, pal.border)
                .children(|ui| {
                    ui.row().gap(14.0).items_center().children(|ui| {
                        ui.text(verdict)
                            .font_bold()
                            .text_size(46.0)
                            .text_color(foreground);
                        ui.column().gap(4.0).children(|ui| {
                            ui.text(detail).font_semibold().text_size(19.0).text_color(pal.text);
                            ui.text(format!(
                                "{}  {}  {}",
                                comp.left_text.trim(),
                                comp.ordering.symbol(),
                                comp.right_text.trim()
                            ))
                            .mono()
                            .text_color(pal.text);
                            ui.text(format!(
                                "比较方案：{}  ·  {}",
                                version_scheme_label(comp.scheme.label()),
                                match comp.compatible {
                                    Some(true) => "主版本相同 — 兼容 SemVer",
                                    Some(false) => "主版本不同 — 存在破坏性变更",
                                    None => "优先级比较",
                                }
                            ))
                            .muted()
                            .text_sm();
                        });
                    });
                    if comp.is_equivalent() && !comp.is_identical_text() {
                        ui.text("原始字符串不同，但构建元数据和被忽略的分隔符不影响优先级判断。")
                            .text_sm()
                            .text_color(pal.text);
                    }
                });

            ui.row().w_fill().gap(10.0).children(|ui| {
                ui.column()
                    .w_fill()
                    .p(11.0)
                    .gap(4.0)
                    .rounded(10.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.text("左侧（规范化）").text_sm().muted();
                        ui.text(if comp.left_normalized.is_empty() {
                            "—"
                        } else {
                            &comp.left_normalized
                        })
                        .mono()
                        .selectable();
                    });
                ui.column()
                    .w_fill()
                    .p(11.0)
                    .gap(4.0)
                    .rounded(10.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.text("右侧（规范化）").text_sm().muted();
                        ui.text(if comp.right_normalized.is_empty() {
                            "—"
                        } else {
                            &comp.right_normalized
                        })
                        .mono()
                        .selectable();
                    });
            });

            ui.row().w_fill().gap(10.0).children(|ui| {
                version_tokens(ui, pal, "左侧标记", &comp.left_parts);
                version_tokens(ui, pal, "右侧标记", &comp.right_parts);
            });

            ui.text("组成部分差异").font_semibold();
            if comp.differences.is_empty() {
                ui.column()
                    .w_fill()
                    .p(10.0)
                    .gap(4.0)
                    .rounded(10.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.text(if comp.is_equivalent() {
                            "没有优先级差异 — 两个版本比较为相等。"
                        } else {
                            "未报告组成部分差异。"
                        })
                        .muted();
                    });
            } else {
                ui.column().w_fill().gap(6.0).children(|ui| {
                    for difference in &comp.differences {
                        version_difference_row(ui, pal, difference);
                    }
                });
            }
            ui.text("检测到 SemVer 时按 SemVer 2.0.0 比较，否则按自然数字排序；构建元数据不影响优先级。")
                .muted()
                .text_sm();
        });
}

fn version_rank_header_row(ui: &mut Ui<'_>, pal: &Palette) {
    ui.row().w_fill().px(10.0).gap(10.0).children(|ui| {
        ui.row().w(58.0).children(|ui| {
            ui.text("名次")
                .text_sm()
                .font_semibold()
                .text_color(pal.muted);
        });
        ui.row().w(70.0).children(|ui| {
            ui.text("原序号")
                .text_sm()
                .font_semibold()
                .text_color(pal.muted);
        });
        ui.column().w_fill().children(|ui| {
            ui.text("版本（输入）")
                .text_sm()
                .font_semibold()
                .text_color(pal.muted);
        });
        ui.column().w_fill().children(|ui| {
            ui.text("规范化")
                .text_sm()
                .font_semibold()
                .text_color(pal.muted);
        });
        ui.row().w(52.0).children(|ui| {
            ui.text("并列")
                .text_sm()
                .font_semibold()
                .text_color(pal.muted);
        });
    });
}

pub fn version_rank_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    ranking: &VersionRanking,
    pal: &Palette,
) {
    let distinct_levels = ranking
        .entries
        .iter()
        .filter(|entry| !entry.tied_with_previous)
        .count();
    let tied_count = ranking
        .entries
        .iter()
        .filter(|entry| entry.tied_with_previous)
        .count();
    let scheme_label = version_scheme_label(ranking.scheme.label());

    let mut descending = app.version_rank_descending;
    let mut open_report = false;
    let mut copy_tsv = false;
    let summary = format!(
        "{} 个版本 · {} · 方案：{} · {:.1} ms",
        ranking.len(),
        if descending {
            "降序查看"
        } else {
            "升序查看"
        },
        scheme_label,
        app.last_ms
    );

    ui.column()
        .w_fill()
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .rounded(8.0)
        .children(|ui| {
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(10.0).items_center().children(|ui| {
                        pill(ui, "批量排序", pal.blue, pal.blue_soft);
                        ui.text(&summary).muted().text_sm();
                    });
                    ui.row().gap(6.0).items_center().children(|ui| {
                        if ui
                            .button(if descending {
                                "切换为升序"
                            } else {
                                "切换为降序"
                            })
                            .outline()
                            .small()
                            .clicked()
                        {
                            descending = !descending;
                        }
                        if ui.button("复制排名").ghost().small().clicked() {
                            copy_tsv = true;
                        }
                        if ui.button("报告").outline().small().clicked() {
                            open_report = true;
                        }
                    });
                });
        });

    let visible = visible_rank_entries(ranking, descending);
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(10.0)
        .scrollbar(Scrollbar::Auto)
        .children(|ui| {
            ui.flow().w_fill().gap(8.0).children(|ui| {
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "版本总数",
                    ranking.len().to_string(),
                    None,
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "优先级层级",
                    distinct_levels.to_string(),
                    Some(pal.blue),
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "并列项",
                    tied_count.to_string(),
                    if tied_count > 0 {
                        Some(pal.amber)
                    } else {
                        None
                    },
                );
                stat_tile(
                    ui,
                    pal,
                    160.0,
                    "比较方案",
                    scheme_label.to_owned(),
                    Some(pal.green),
                );
            });

            ui.column()
                .w_fill()
                .py(4.0)
                .gap(5.0)
                .rounded(10.0)
                .bg(pal.surface)
                .border(1.0, pal.border)
                .children(|ui| {
                    version_rank_header_row(ui, pal);
                    for (index, entry) in visible.iter().enumerate() {
                        let in_tie = (index > 0 && visible[index - 1].rank == entry.rank)
                            || (index + 1 < visible.len() && visible[index + 1].rank == entry.rank);
                        ui.row()
                            .w_fill()
                            .px(10.0)
                            .py(8.0)
                            .gap(10.0)
                            .items_center()
                            .rounded(7.0)
                            .bg(if in_tie { pal.blue_soft } else { pal.surface })
                            .children(|ui| {
                                ui.row().w(58.0).children(|ui| {
                                    ui.text(entry.rank.to_string())
                                        .font_bold()
                                        .mono()
                                        .text_color(pal.text);
                                });
                                ui.row().w(70.0).children(|ui| {
                                    ui.text(format!("#{}", entry.original_index + 1))
                                        .mono()
                                        .text_sm()
                                        .text_color(pal.muted);
                                });
                                ui.column().w_fill().children(|ui| {
                                    ui.text(&entry.input).mono().selectable().text_color(pal.text);
                                });
                                ui.column().w_fill().children(|ui| {
                                    ui.text(if entry.normalized.is_empty() {
                                        "—"
                                    } else {
                                        &entry.normalized
                                    })
                                    .mono()
                                    .text_sm()
                                    .text_color(pal.muted)
                                    .selectable();
                                });
                                ui.row().w(52.0).children(|ui| {
                                    if in_tie {
                                        ui.text("是").text_sm().font_semibold().text_color(pal.blue);
                                    } else {
                                        ui.text("—").text_sm().text_color(pal.muted);
                                    }
                                });
                            });
                    }
                });

            ui.text("按版本优先级排列；同优先级的版本保持原始输入先后顺序，采用竞争排名（如 1、2、2、4）。蓝色行表示存在并列；原序号为输入列表中的 1 起始位置。")
                .muted()
                .text_sm();
        });

    if descending != app.version_rank_descending {
        app.version_rank_descending = descending;
    }
    if copy_tsv {
        ui.copy_text(version_ranking_tsv(ranking, descending));
        ui.toast("排名结果已复制到剪贴板（制表符分隔）").success();
    }
    if open_report {
        app.open_report_for(ui, results);
    }
}

// -------------------------------------------------------------------------- three-way merge

const MERGE_SAMPLE_BASE: &str = "theme = light\nfont = Inter\ntoolbar = true\n";
const MERGE_SAMPLE_LEFT: &str = "theme = dark\nfont = Inter\ntoolbar = true\ngrid = true\n";
const MERGE_SAMPLE_RIGHT: &str = "theme = light\nfont = Inter\ntoolbar = false\nshortcuts = true\n";

fn merge_picker(title: &str, file_name: &str) -> FileDialog {
    FileDialog::open_file()
        .title(title)
        .filter(
            "文本文件",
            &["txt", "md", "rs", "toml", "json", "csv", "log"],
        )
        .file_name(file_name)
}

/// Keep each conflict panel compact while still showing where it differs.
fn merge_excerpt(text: &str) -> String {
    const MAX_LINES: usize = 6;
    if text.is_empty() {
        return "（空）".to_owned();
    }
    let mut lines = text.lines();
    let shown: Vec<&str> = lines.by_ref().take(MAX_LINES).collect();
    let mut result = shown.join("\n");
    if lines.next().is_some() {
        result.push_str("\n…");
    }
    result
}

pub fn merge_view(ui: &mut Ui<'_>, app: &mut FCompareApp, pal: &Palette) {
    let mut run_now = false;
    let mut swap_now = false;
    let mut pick_base = false;
    let mut pick_left = false;
    let mut pick_right = false;
    let mut save_now = false;
    let mut load_sample = false;
    let mut edited = false;
    let mut reset_choices = false;
    let mut edit_result_now = false;
    let mut discard_edits = false;
    let mut copy_result = false;

    ui.scroll()
        .w_fill()
        .h_fill()
        .p(22.0)
        .gap(14.0)
        .scrollbar(Scrollbar::Auto)
        .children(|ui| {
            ui.row().w_fill().gap(12.0).items_center().children(|ui| {
                ui.column()
                    .w(48.0)
                    .h(48.0)
                    .items_center()
                    .justify_center()
                    .rounded(12.0)
                    .bg(pal.accent_soft)
                    .children(|ui| {
                        ui.icon(IconName::GitMerge)
                            .size(24.0)
                            .text_color(pal.accent);
                    });
                ui.column().w_fill().gap(2.0).children(|ui| {
                    ui.text("三方合并").font_bold().text_size(24.0);
                    ui.text("以共同祖先为基准合并两个修订。冲突会以标准标记写入结果。")
                        .muted();
                });
            });

            let card_width = ((ui.available_width() - 28.0) / 3.0).max(210.0);
            ui.flow().w_fill().gap(12.0).children(|ui| {
                // Base editor.
                ui.column()
                    .w(card_width)
                    .p(12.0)
                    .gap(8.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .rounded(14.0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.text("基准").font_semibold().text_size(16.0);
                                ui.badge("共同祖先");
                            });
                        ui.text("两个修订共同的起点。")
                            .muted()
                            .text_sm();
                        edited |= ui
                            .text_input(&mut app.merge.base)
                            .placeholder("在此粘贴祖先文本…")
                            .multiline(5)
                            .mono()
                            .w_fill()
                            .changed();
                        if ui
                            .button("载入基准文件…")
                            .icon(IconName::File)
                            .outline()
                            .small()
                            .clicked()
                        {
                            pick_base = true;
                        }
                    });
                // Left editor.
                ui.column()
                    .w(card_width)
                    .p(12.0)
                    .gap(8.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .rounded(14.0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.text("左侧").font_semibold().text_size(16.0);
                                ui.badge("我方修改").success();
                            });
                        ui.text("希望保留其修改的修订。")
                            .muted()
                            .text_sm();
                        edited |= ui
                            .text_input(&mut app.merge.left)
                            .placeholder("在此粘贴左侧修订…")
                            .multiline(5)
                            .mono()
                            .w_fill()
                            .changed();
                        if ui
                            .button("载入左侧文件…")
                            .icon(IconName::File)
                            .outline()
                            .small()
                            .clicked()
                        {
                            pick_left = true;
                        }
                    });
                // Right editor.
                ui.column()
                    .w(card_width)
                    .p(12.0)
                    .gap(8.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .rounded(14.0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.text("右侧").font_semibold().text_size(16.0);
                                ui.badge("对方修改").warning();
                            });
                        ui.text("希望引入的修订。")
                            .muted()
                            .text_sm();
                        edited |= ui
                            .text_input(&mut app.merge.right)
                            .placeholder("在此粘贴右侧修订…")
                            .multiline(5)
                            .mono()
                            .w_fill()
                            .changed();
                        if ui
                            .button("载入右侧文件…")
                            .icon(IconName::File)
                            .outline()
                            .small()
                            .clicked()
                        {
                            pick_right = true;
                        }
                    });
            });

            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .button("立即合并")
                    .icon(IconName::GitMerge)
                    .primary()
                    .clicked()
                {
                    run_now = true;
                }
                if ui
                    .button("左右交换")
                    .icon(IconName::ArrowLeftRight)
                    .ghost()
                    .small()
                    .clicked()
                {
                    swap_now = true;
                }
                if ui
                    .button("载入示例")
                    .icon(IconName::Sparkle)
                    .ghost()
                    .small()
                    .clicked()
                {
                    load_sample = true;
                }
                ui.column().w_fill().children(|_| {});
                ui.text("F5").mono().text_sm().muted();
            });

            if let Some(message) = &app.merge.message {
                ui.row()
                    .w_fill()
                    .p(10.0)
                    .gap(8.0)
                    .items_center()
                    .rounded(10.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.icon(IconName::Info).size(16.0).text_color(pal.muted);
                        ui.text(message).text_sm().muted();
                    });
            }

            if app.merge.ran && app.merge.conflicts > 0 {
                let conflicts = fcompare_core::parse_conflicts(&app.merge.output);
                let decided = app.merge
                    .choices
                    .iter()
                    .filter(|choice| choice.is_some())
                    .count();
                ui.column()
                    .w_fill()
                    .p(12.0)
                    .gap(10.0)
                    .rounded(12.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.column().gap(2.0).children(|ui| {
                                    ui.text("解决冲突")
                                        .font_semibold()
                                        .text_size(16.0);
                                    ui.text("为每个冲突区域选择左侧、右侧、两侧或基准。所有冲突决定后，预览将切换为已解决的文本。")
                                        .muted()
                                        .text_sm();
                                });
                                ui.row().gap(8.0).items_center().children(|ui| {
                                    ui.badge(format!("已决定 {decided} / {}", conflicts.len()))
                                        .warning();
                                    if decided > 0
                                        && ui
                                            .button("重置选择")
                                            .ghost()
                                            .small()
                                            .clicked()
                                    {
                                        reset_choices = true;
                                    }
                                });
                            });

                        for (index, conflict) in conflicts.iter().enumerate() {
                            let chosen = app.merge.choices.get(index).copied().flatten();
                            let mut new_choice: Option<Option<ConflictChoice>> = None;
                            ui.column()
                                .w_fill()
                                .p(10.0)
                                .gap(8.0)
                                .rounded(10.0)
                                .bg(pal.surface_alt)
                                .border(1.0, pal.border)
                                .children(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .items_center()
                                        .justify_between()
                                        .children(|ui| {
                                            ui.row().gap(8.0).items_center().children(|ui| {
                                                ui.text(format!("冲突 {}", index + 1))
                                                    .font_semibold();
                                                ui.text(format!(
                                                    "结果第 {}–{} 行",
                                                    conflict.start_line + 1,
                                                    conflict.end_line + 1
                                                ))
                                                .muted()
                                                .text_sm();
                                            });
                                            let (label, color) = match chosen {
                                                Some(choice) => (
                                                    format!("已选：{}", conflict_choice_label(choice)),
                                                    pal.accent,
                                                ),
                                                None => ("未决定".to_owned(), pal.amber),
                                            };
                                            ui.text(label).text_sm().text_color(color);
                                        });

                                    let col_width =
                                        ((ui.available_width() - 16.0) / 3.0).max(130.0);
                                    ui.flow().w_fill().gap(8.0).children(|ui| {
                                        for (title, value, color) in [
                                            ("左侧 · 我方", conflict.left.as_str(), pal.green),
                                            ("基准 · 祖先", conflict.base.as_str(), pal.muted),
                                            ("右侧 · 对方", conflict.right.as_str(), pal.rose),
                                        ] {
                                            ui.column()
                                                .w(col_width)
                                                .p(8.0)
                                                .gap(3.0)
                                                .rounded(8.0)
                                                .bg(pal.surface)
                                                .children(|ui| {
                                                    ui.text(title)
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(color);
                                                    ui.text(merge_excerpt(value))
                                                        .mono()
                                                        .text_sm()
                                                        .selectable();
                                                });
                                        }
                                    });

                                    ui.row()
                                        .w_fill()
                                        .gap(6.0)
                                        .items_center()
                                        .children(|ui| {
                                            for choice in [
                                                ConflictChoice::Left,
                                                ConflictChoice::Right,
                                                ConflictChoice::Both,
                                                ConflictChoice::Base,
                                            ] {
                                                let mut button = ui.button(conflict_choice_label(choice)).small();
                                                button = if chosen == Some(choice) {
                                                    button.primary()
                                                } else {
                                                    button.outline()
                                                };
                                                if button.clicked() {
                                                    new_choice = Some(Some(choice));
                                                }
                                            }
                                            ui.column().w_fill().children(|_| {});
                                            if chosen.is_some()
                                                && ui
                                                    .button("清除选择")
                                                    .ghost()
                                                    .small()
                                                    .clicked()
                                            {
                                                new_choice = Some(None);
                                            }
                                        });
                                });
                            if let Some(value) = new_choice {
                                if let Some(slot) = app.merge.choices.get_mut(index) {
                                    *slot = value;
                                }
                                app.merge.rebuild_resolution();
                            }
                        }
                    });
            }

            if app.merge.ran {
                let clean = app.merge.conflicts == 0;
                let resolved = app.merge.resolved.is_some();
                let edited_result = app.merge.manual_result.is_some();
                let preview_text = app.merge.preview_text().to_owned();
                let remaining_markers = if edited_result {
                    fcompare_core::merge::count_conflict_markers(&preview_text)
                } else {
                    0
                };
                let (status, fg, bg) = if edited_result && remaining_markers == 0 {
                    ("已手动编辑", pal.green, pal.green_soft)
                } else if edited_result {
                    (
                        "已手动编辑 · 仍含冲突标记",
                        pal.amber,
                        pal.amber_soft,
                    )
                } else if clean {
                    ("无冲突合并", pal.green, pal.green_soft)
                } else if resolved {
                    ("所有冲突已解决", pal.green, pal.green_soft)
                } else {
                    ("冲突待处理", pal.rose, pal.rose_soft)
                };
                ui.column()
                    .w_fill()
                    .gap(8.0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.row().gap(8.0).items_center().children(|ui| {
                                    ui.column()
                                        .px(9.0)
                                        .py(4.0)
                                        .rounded(999.0)
                                        .bg(bg)
                                        .children(|ui| {
                                            ui.text(status)
                                                .font_semibold()
                                                .text_sm()
                                                .text_color(fg);
                                        });
                                    ui.text(if edited_result {
                                        format!("已编辑的结果 · {} 行 · 剩余 {} 个冲突标记", preview_text.lines().count(), remaining_markers)
                                    } else if resolved {
                                        format!("{} 处冲突已解决 · 结果共 {} 行", app.merge.conflicts, preview_text.lines().count())
                                    } else {
                                        format!("{} 处冲突 · 结果共 {} 行", app.merge.conflicts, preview_text.lines().count())
                                    })
                                    .muted()
                                    .text_sm();
                                });
                                ui.row().gap(8.0).items_center().children(|ui| {
                                    if edited_result
                                        && ui
                                            .button("丢弃编辑")
                                            .ghost()
                                            .small()
                                            .clicked()
                                    {
                                        discard_edits = true;
                                    }
                                    if ui.button("编辑结果…").outline().small().clicked() {
                                        edit_result_now = true;
                                    }
                                    if ui
                                        .button("复制结果")
                                        .icon(IconName::Copy)
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        copy_result = true;
                                    }
                                    if ui
                                        .button(if edited_result {
                                            "保存编辑结果…"
                                        } else if resolved {
                                            "保存已解决结果…"
                                        } else {
                                            "保存合并结果…"
                                        })
                                        .icon(IconName::Save)
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        save_now = true;
                                    }
                                });
                            });
                        ui.column()
                            .w_fill()
                            .h(300.0)
                            .p(10.0)
                            .gap(0.0)
                            .bg(pal.surface)
                            .border(1.0, pal.border)
                            .rounded(12.0)
                            .children(|ui| {
                                ui.scroll()
                                    .w_fill()
                                    .h_fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .children(|ui| {
                                        ui.column().w_fill().gap(1.0).children(|ui| {
                                            let lines: Vec<&str> = preview_text.split('\n').collect();
                                            for (index, line) in lines.iter().enumerate() {
                                                let is_marker = line.starts_with("<<<<<<<")
                                                    || line.starts_with("=======")
                                                    || line.starts_with(">>>>>>>");
                                                let row_bg = if is_marker {
                                                    pal.amber_soft
                                                } else if index % 2 == 0 {
                                                    pal.surface
                                                } else {
                                                    pal.surface_alt
                                                };
                                                ui.row()
                                                    .w_fill()
                                                    .px(8.0)
                                                    .py(2.0)
                                                    .bg(row_bg)
                                                    .children(|ui| {
                                                        ui.text(format!("{:>4}", index + 1))
                                                            .mono()
                                                            .text_sm()
                                                            .text_color(pal.muted);
                                                        ui.text(if line.is_empty() {
                                                            " "
                                                        } else {
                                                            line
                                                        })
                                                        .mono()
                                                        .text_sm()
                                                        .text_color(if is_marker {
                                                            pal.amber
                                                        } else {
                                                            pal.text
                                                        })
                                                        .selectable();
                                                    });
                                            }
                                        });
                                    });
                            });
                    });
            } else {
                ui.column()
                    .w_fill()
                    .p(14.0)
                    .gap(4.0)
                    .rounded(12.0)
                    .bg(pal.surface)
                    .border(1.0, pal.border)
                    .children(|ui| {
                        ui.text("使用说明").font_semibold();
                        ui.text("1  在“基准”中载入或粘贴共同祖先。")
                            .muted()
                            .text_sm();
                        ui.text("2  在“左侧”填入你的版本，在“右侧”填入另一版本。")
                            .muted()
                            .text_sm();
                        ui.text("3  按 F5 或点击“立即合并”。不重叠的修改会自动合并；重叠的修改会在结果中写成冲突标记。")
                            .muted()
                            .text_sm();
                    });
            }
        });

    if edited {
        app.merge.clear_result();
        app.merge.message = Some("输入已更改，请重新运行合并以刷新结果。".into());
    }
    if reset_choices {
        for choice in &mut app.merge.choices {
            *choice = None;
        }
        app.merge.rebuild_resolution();
    }
    if load_sample {
        app.merge.base = MERGE_SAMPLE_BASE.to_owned();
        app.merge.left = MERGE_SAMPLE_LEFT.to_owned();
        app.merge.right = MERGE_SAMPLE_RIGHT.to_owned();
        app.merge.clear_result();
        app.merge.message = Some("示例已载入。按 F5 或点击“立即合并”合并这三个输入。".into());
    }
    if swap_now {
        app.swap_inputs();
    }
    if pick_base {
        ui.show_file_dialog(
            "merge-base",
            merge_picker("选择基准（祖先）文件", "base.txt"),
        );
    }
    if pick_left {
        ui.show_file_dialog("merge-left", merge_picker("选择左侧文件", "left.txt"));
    }
    if pick_right {
        ui.show_file_dialog("merge-right", merge_picker("选择右侧文件", "right.txt"));
    }
    if save_now {
        ui.show_file_dialog(
            "merge-save",
            FileDialog::save_file()
                .title("保存合并结果")
                .file_name("merged.txt")
                .filter("文本文件", &["txt", "md", "rs", "toml", "csv", "json"]),
        );
    }
    if run_now {
        app.run_merge();
    }
    if copy_result {
        ui.copy_text(app.merge.preview_text().to_owned());
        ui.toast("合并结果已复制到剪贴板").success();
    }
    if edit_result_now {
        app.merge.edit_draft = Some(app.merge.preview_text().to_owned());
        ui.open_dialog("merge-edit");
    }
    if discard_edits {
        app.merge.manual_result = None;
        app.merge.edit_draft = None;
        app.merge.message = Some("已丢弃手动编辑，显示自动生成的合并结果。".into());
    }
}

#[cfg(test)]
mod tests {
    use super::{cover_bitmap, luminance_histogram};
    use fcompare_core::image_compare::RawImage;

    #[test]
    fn cover_bitmap_decodes_supported_images_and_rejects_invalid_bytes() {
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            1,
            image::Rgba([10, 20, 30, 255]),
        ))
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
        let bitmap = cover_bitmap(Some(cursor.get_ref())).expect("valid PNG preview");
        assert_eq!(bitmap.size(), (2, 1));
        assert!(cover_bitmap(Some(b"not-an-image")).is_none());
        assert!(cover_bitmap(None).is_none());
    }

    #[test]
    fn luminance_histogram_counts_pixels_and_mean_brightness() {
        let image = RawImage::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]);
        let (histogram, mean) = luminance_histogram(&image);
        assert_eq!(histogram[0], 1);
        assert_eq!(histogram[255], 1);
        assert_eq!(histogram.iter().sum::<u64>(), 2);
        assert!((mean - 127.5).abs() < 0.001);
    }
}
