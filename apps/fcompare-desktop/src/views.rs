//! Compare workspace: the welcome screen, the shared input/config card and the
//! text and folder result views. Other result types live in `detail_views`.

use std::path::Path;

use cpui::{Color, FileDialog, Font, IconName, Key, Painter, Rect, Scrollbar, Sizing, Ui};
use fcompare_core::{
    ArchiveComparison, ArchiveComparisonEntry, ArchiveEntry, ArchiveEntryKind, CompareMode,
    EntryKind, FolderComparison, RowKind, Segment, TextComparison, TextEncodingChoice, TextRow,
    TextTransferDirection, ViewFilter, format_text_encoding_rules, parse_text_encoding_rules,
};

use crate::app::{FCompareApp, Results, TextEditSide, mode_icon};
use crate::detail_views;
use crate::theme::{self, Palette};

/// Compiled result-row query used by all five result views.
///
/// Plain queries are case-insensitive substring matches (the historical
/// behaviour). Regex mode is also case-insensitive, but keeps the expression's
/// anchors and metacharacters intact. An invalid expression matches no rows
/// and is surfaced in the filter bar instead of panicking.
pub(crate) enum FilterQuery {
    Empty,
    Substring(String),
    Regex(regex::Regex),
    Invalid(String),
}

impl FilterQuery {
    pub(crate) fn new(query: &str, use_regex: bool) -> Self {
        let query = query.trim();
        if query.is_empty() {
            return Self::Empty;
        }
        if !use_regex {
            return Self::Substring(query.to_lowercase());
        }
        match regex::RegexBuilder::new(query)
            .case_insensitive(true)
            .build()
        {
            Ok(regex) => Self::Regex(regex),
            Err(error) => Self::Invalid(error.to_string()),
        }
    }

    pub(crate) fn matches<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        match self {
            Self::Empty => true,
            Self::Substring(query) => texts
                .into_iter()
                .any(|text| text.to_lowercase().contains(query)),
            Self::Regex(regex) => texts.into_iter().any(|text| regex.is_match(text)),
            Self::Invalid(_) => false,
        }
    }

    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Invalid(error) => Some(error),
            _ => None,
        }
    }
}

// -------------------------------------------------------------------------- copy

fn tagline(mode: CompareMode) -> &'static str {
    match mode {
        CompareMode::Text => "逐行、逐词对比源代码与文档，左右并排查看差异。",
        CompareMode::Folder => "按文件逐个核对整棵目录树。",
        CompareMode::Archive => "不解压任何文件，直接查看两个 ZIP 压缩包内部。",
        CompareMode::Table => "按关键列和列规则比较 CSV、TSV、JSON 与 XLSX 记录。",
        CompareMode::Image => "揭示两张图片之间逐像素的差异。",
        CompareMode::Hex => "按偏移与 ASCII 并排查看二进制数据的每个字节。",
        CompareMode::Mp3 => "检查 MPEG 音频帧头、比特率与帧数量。",
        CompareMode::Version => "按语义版本或自然排序比较版本号，并说明原因。",
    }
}

/// Chinese mode name shown in the main navigation and title bar.
pub(crate) fn mode_label_zh(mode: CompareMode) -> &'static str {
    match mode {
        CompareMode::Text => "文本比较",
        CompareMode::Folder => "文件夹比较",
        CompareMode::Archive => "压缩包比较",
        CompareMode::Table => "表格比较",
        CompareMode::Image => "图像比较",
        CompareMode::Hex => "十六进制比较",
        CompareMode::Mp3 => "MP3 比较",
        CompareMode::Version => "版本比较",
    }
}

/// Chinese one-line description shown in the compact title bar.
pub(crate) fn mode_description_zh(mode: CompareMode) -> &'static str {
    match mode {
        CompareMode::Text => "逐行、逐词对比源代码与文档",
        CompareMode::Folder => "按内容递归比较两个文件夹",
        CompareMode::Archive => "按路径与 CRC32 比较 ZIP 压缩包条目",
        CompareMode::Table => "比较 CSV、TSV、JSON 和 XLSX 记录",
        CompareMode::Image => "逐像素比较图片并查看差异",
        CompareMode::Hex => "按字节对齐查看二进制内容",
        CompareMode::Mp3 => "比较 MP3 流元数据与时长",
        CompareMode::Version => "按语义版本或自然顺序比较版本号",
    }
}

fn capabilities(mode: CompareMode) -> &'static [&'static str] {
    match mode {
        CompareMode::Text => &["行对齐", "词级高亮", "统一补丁", "报告"],
        CompareMode::Folder => &["递归目录树", "按字节精确比较", "快速比较", "通配排除"],
        CompareMode::Archive => &["ZIP 中央目录", "CRC32 与大小", "隐式文件夹", "只读"],
        CompareMode::Table => &["CSV · TSV · JSON · XLSX", "关键列", "单元格明细", "报告"],
        CompareMode::Image => &["像素容差", "叠加差异图", "对齐参考", "统计"],
        CompareMode::Hex => &["并排字节", "差异字节图", "偏移", "大文件"],
        CompareMode::Mp3 => &["帧扫描", "比特率与 VBR", "ID3 标签", "时长差"],
        CompareMode::Version => &["SemVer 2.0.0", "自然排序", "分词器", "差异说明"],
    }
}

fn file_placeholder(mode: CompareMode, side: &str) -> String {
    let noun = match mode {
        CompareMode::Folder => "文件夹",
        CompareMode::Archive => "ZIP 压缩包",
        CompareMode::Text => "文本或源代码文件",
        CompareMode::Table => "CSV、TSV、JSON 或 XLSX 文件",
        CompareMode::Image => "图像文件",
        CompareMode::Hex => "二进制文件",
        CompareMode::Mp3 => "MP3 文件",
        CompareMode::Version => "版本号",
    };
    let side = if side == "left" { "左侧" } else { "右侧" };
    format!("输入{side}{noun}的路径…")
}

fn parse_patterns(text: &str) -> Vec<String> {
    text.split([',', '\n', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_regexes(text: &str) -> Vec<String> {
    text.split(['\n', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_index_list(text: &str) -> Vec<usize> {
    text.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter_map(|part| part.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .map(|n| n - 1)
        .collect()
}

fn parse_tolerance_overrides(text: &str) -> Vec<(usize, f64)> {
    let mut overrides: Vec<(usize, f64)> = Vec::new();
    for part in text.split([',', ';', '\n']) {
        let Some((column, tolerance)) = part.split_once('=') else {
            continue;
        };
        let Ok(column) = column.trim().parse::<usize>() else {
            continue;
        };
        let Ok(tolerance) = tolerance.trim().parse::<f64>() else {
            continue;
        };
        if column == 0 || !tolerance.is_finite() || tolerance < 0.0 {
            continue;
        }
        let column = column - 1;
        if let Some(existing) = overrides
            .iter_mut()
            .find(|(candidate, _)| *candidate == column)
        {
            existing.1 = tolerance;
        } else {
            overrides.push((column, tolerance));
        }
    }
    overrides.sort_by_key(|(column, _)| *column);
    overrides
}

fn short_modified(seconds: Option<u64>) -> String {
    if seconds.is_none() {
        return "—".to_owned();
    }
    let text = theme::format_modified(seconds);
    text.get(..16).unwrap_or(&text).to_owned()
}

fn chip(ui: &mut Ui<'_>, text: &str, pal: &Palette) {
    ui.column()
        .px(10.0)
        .py(4.0)
        .rounded(999.0)
        .bg(pal.surface_alt)
        .border(1.0, pal.border)
        .children(|ui| {
            ui.text(text).text_sm().text_color(pal.muted).font_medium();
        });
}

pub(crate) fn pill(ui: &mut Ui<'_>, text: &str, fg: Color, bg: Color) {
    ui.column()
        .px(8.0)
        .py(3.0)
        .rounded(999.0)
        .bg(bg)
        .children(|ui| {
            ui.text(text).text_sm().font_semibold().text_color(fg);
        });
}

/// One half of the two path bars at the top of the result workspace. Keeping
/// the left and right inputs visible next to each other mirrors the side-by-side
/// layout of the panes below and makes it obvious what is being compared.
fn path_strip(ui: &mut Ui<'_>, label: &str, path: &str, pal: &Palette) {
    ui.column()
        .w_fill()
        .px(10.0)
        .py(5.0)
        .bg(pal.surface_alt)
        .border(1.0, pal.border)
        .rounded(6.0)
        .children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(label).muted().text_sm().font_semibold();
                ui.text(path).text_sm().w_fill().truncate();
            });
        });
}

// -------------------------------------------------------------------------- welcome

pub fn welcome(ui: &mut Ui<'_>, app: &mut FCompareApp, pal: &Palette) {
    let mode = app.session.mode;
    let accent = theme::mode_accent(mode, pal);
    ui.column()
        .w_fill()
        .p(20.0)
        .gap(12.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .rounded(16.0)
        .children(|ui| {
            ui.row().w_fill().gap(14.0).items_center().children(|ui| {
                ui.column()
                    .w(56.0)
                    .h(56.0)
                    .items_center()
                    .justify_center()
                    .rounded(14.0)
                    .bg(pal.accent_soft)
                    .text_color(accent)
                    .children(|ui| {
                        ui.icon(mode_icon(mode)).size(28.0);
                    });
                ui.column().w_fill().gap(4.0).children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text(mode_label_zh(mode)).font_bold().text_size(28.0);
                        ui.badge("featherweight").primary();
                    });
                    ui.text(tagline(mode)).muted().text_size(15.0);
                });
            });
            ui.flow().w_fill().gap(8.0).children(|ui| {
                for capability in capabilities(mode) {
                    chip(ui, capability, pal);
                }
            });
        });

    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.icon(IconName::Info).size(15.0);
        ui.text("本地优先：比较全部在本机完成，不会上传任何内容。")
            .muted()
            .text_sm();
    });
}

// -------------------------------------------------------------------------- inputs

pub(crate) const VERSION_SORT_SAMPLE: &str =
    "v1.2.0\n1.10.0\n1.2.0\n2.0.0-rc.1\n1.2.0+build\n1.0.0-beta.2\n1.0.0-beta.11";

pub fn input_card(ui: &mut Ui<'_>, app: &mut FCompareApp, pal: &Palette) {
    let mode = app.session.mode;
    let is_version = mode == CompareMode::Version;
    let left_placeholder = file_placeholder(mode, "left");
    let right_placeholder = file_placeholder(mode, "right");

    let mut changed = false;
    let mut run_now = false;
    let mut swap_now = false;
    let mut pick_left = false;
    let mut pick_right = false;
    let mut load_recent: Option<usize> = None;

    let recent_to_show: Vec<(usize, String)> = if !is_version && app.results.is_none() {
        app.recent
            .entries
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, entry)| {
                let left = entry
                    .left
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| entry.left.display().to_string());
                let right = entry
                    .right
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| entry.right.display().to_string());
                (
                    i,
                    format!("{left}  ↔  {right}  ·  {}", mode_label_zh(entry.mode)),
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    ui.column()
        .w_fill()
        .p(16.0)
        .gap(12.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .rounded(16.0)
        .children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.icon(mode_icon(mode)).size(19.0);
                        ui.text(if is_version { "版本输入" } else { "输入" })
                            .font_semibold()
                            .text_size(16.0);
                        ui.text(mode_label_zh(mode)).muted().text_sm();
                    });
                    if is_version {
                        ui.text("比较两段版本号字符串")
                            .muted()
                            .text_sm();
                    } else {
                        ui.text("输入路径或浏览选择；也可把两个文件拖到窗口")
                            .muted()
                            .text_sm();
                    }
                });

            if is_version && app.session.version_sort_mode {
                ui.column().w_fill().gap(6.0).children(|ui| {
                    ui.row().w_fill().items_center().justify_between().children(|ui| {
                        ui.text("版本列表（每行一个版本号）").text_sm().font_semibold();
                        if ui.button("填入示例").ghost().small().clicked() {
                            app.session.version_list = VERSION_SORT_SAMPLE.to_owned();
                            changed = true;
                        }
                    });
                    changed |= ui
                        .text_input(&mut app.session.version_list)
                        .placeholder("例如：\n1.10.0\nv1.2.0\n1.2.0\n2.0.0-rc.1\n1.2.0+build")
                        .mono()
                        .multiline(5)
                        .w_fill()
                        .changed();
                    ui.text("也可用英文逗号分隔；空行自动忽略。Auto 方案在全部符合 SemVer 时按 SemVer 2.0.0，否则整表回退自然排序。")
                        .muted()
                        .text_sm();
                });
            } else {
            // Two equal path fields with their own browse buttons.
            ui.row()
                .w_fill()
                .gap(10.0)
                .items_end()
                .children(|ui| {
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text(if is_version { "左侧版本" } else { "左侧" })
                            .text_sm()
                            .font_semibold();
                        if is_version {
                            changed |= ui
                                .text_input(&mut app.version_left)
                                .placeholder("例如 1.4.0-rc.1")
                                .icon(IconName::Tag)
                                .mono()
                                .w_fill()
                                .changed();
                        } else {
                            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                                changed |= ui
                                    .text_input(&mut app.left_path)
                                    .placeholder(&left_placeholder)
                                    .icon(IconName::File)
                                    .w_fill()
                                    .changed();
                                if ui
                                    .button("浏览")
                                    .icon(IconName::FolderOpen)
                                    .outline()
                                    .clicked()
                                {
                                    pick_left = true;
                                }
                            });
                        }
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text(if is_version { "右侧版本" } else { "右侧" })
                            .text_sm()
                            .font_semibold();
                        if is_version {
                            changed |= ui
                                .text_input(&mut app.version_right)
                                .placeholder("例如 1.4.0")
                                .icon(IconName::Tag)
                                .mono()
                                .w_fill()
                                .changed();
                        } else {
                            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                                changed |= ui
                                    .text_input(&mut app.right_path)
                                    .placeholder(&right_placeholder)
                                    .icon(IconName::File)
                                    .w_fill()
                                    .changed();
                                if ui
                                    .button("浏览")
                                    .icon(IconName::FolderOpen)
                                    .outline()
                                    .clicked()
                                {
                                    pick_right = true;
                                }
                            });
                        }
                    });
                });
            }

            if !recent_to_show.is_empty() {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("最近").muted().text_sm().font_semibold();
                    for (index, label) in &recent_to_show {
                        if ui
                            .button(label.as_str())
                            .icon(IconName::Clock)
                            .ghost()
                            .small()
                            .clicked()
                        {
                            load_recent = Some(*index);
                        }
                    }
                });
            }

            // Per-mode options.
            match mode {
                CompareMode::Text => {
                    ui.flow().w_fill().gap(14.0).children(|ui| {
                        changed |= ui
                            .checkbox(&mut app.session.text.ignore_case, "忽略大小写")
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.text.ignore_whitespace,
                                "忽略所有空白",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.text.ignore_trailing_whitespace,
                                "忽略行尾空白",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.text.ignore_blank_lines,
                                "忽略空行",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.text.ignore_line_endings,
                                "忽略换行符样式",
                            )
                            .changed();
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("文本编码（两侧相同；仅影响读取，写回仍按 BOM 识别）")
                            .text_sm()
                            .muted();
                        let mut encoding = app.session.text.encoding;
                        let choices =
                            TextEncodingChoice::ALL.map(|choice| (choice, choice.label()));
                        if ui.select(&mut encoding, &choices).changed() {
                            app.session.text.encoding = encoding;
                            changed = true;
                        }
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("忽略行模式（逗号分隔；* 和 ? 为通配符，匹配整行）")
                            .text_sm()
                            .muted();
                        let mut pattern_text =
                            app.session.text.ignore_line_patterns.join(", ");
                        if ui
                            .text_input(&mut pattern_text)
                            .placeholder("例如 *generated*, Timestamp: *, id=?")
                            .w_fill()
                            .changed()
                        {
                            app.session.text.ignore_line_patterns = parse_patterns(&pattern_text);
                            changed = true;
                        }
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("忽略行正则（分号分隔；匹配整行，例如 ^Generated \\d+$）")
                            .text_sm()
                            .muted();
                        let mut regex_text = app.session.text.ignore_line_regexes.join("; ");
                        if ui
                            .text_input(&mut regex_text)
                            .placeholder(r"例如 ^Generated \d+$; timestamp=\d+")
                            .w_fill()
                            .changed()
                        {
                            app.session.text.ignore_line_regexes = parse_regexes(&regex_text);
                            changed = true;
                        }
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("手动对齐锚点（左行:右行，逗号/空格分隔，行号从 1 起）")
                            .text_sm()
                            .muted();
                        if ui
                            .text_input(&mut app.text_anchor_input)
                            .placeholder("例如 12:15, 40:44")
                            .w_fill()
                            .changed()
                            && let Ok(anchors) =
                                fcompare_core::parse_alignment_anchors(&app.text_anchor_input)
                            && app.session.text.alignment_anchors != anchors
                        {
                            app.session.text.alignment_anchors = anchors;
                            changed = true;
                        }
                        let anchors_invalid = fcompare_core::parse_alignment_anchors(
                            &app.text_anchor_input,
                        )
                        .is_err();
                        if anchors_invalid {
                            ui.text("锚点格式应为正整数 左行:右行；上次合法锚点仍在生效。")
                                .text_sm()
                                .text_color(pal.amber);
                        } else if !app.session.text.alignment_anchors.is_empty() {
                            ui.text(
                                "每个锚点行强制与对应侧行对齐（文本不同则记为修改行），锚点之间独立 diff。",
                            )
                            .text_sm()
                            .muted();
                        }
                    });
                }
                CompareMode::Folder => {
                    ui.flow().w_fill().gap(14.0).children(|ui| {
                        changed |= ui
                            .checkbox(&mut app.session.folder.recursive, "递归子文件夹")
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.folder.include_hidden,
                                "包含隐藏文件",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(&mut app.session.folder.compare_contents, "比较文件内容")
                            .changed();
                        changed |= ui
                            .checkbox(&mut app.session.folder.quick_test, "快速比较（大小 + 修改时间）")
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.folder.ignore_case,
                                "忽略路径大小写",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.folder.detect_renames,
                                "检测重命名（内容相同）",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.folder.follow_symlinks,
                                "跟随符号链接",
                            )
                            .changed();
                    });
                    ui.row().w_fill().gap(10.0).items_end().children(|ui| {
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("排除规则（逗号分隔）")
                                .text_sm()
                                .muted();
                            let mut exclude_text = app.session.folder.exclude.join(", ");
                            if ui
                                .text_input(&mut exclude_text)
                                .placeholder("例如 target, *.log, node_modules")
                                .w_fill()
                                .changed()
                            {
                                app.session.folder.exclude = parse_patterns(&exclude_text);
                                changed = true;
                            }
                        });
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("包含规则（仅文件，逗号分隔）")
                                .text_sm()
                                .muted();
                            let mut include_text = app.session.folder.include.join(", ");
                            if ui
                                .text_input(&mut include_text)
                                .placeholder("例如 *.rs, src/**/*.md")
                                .w_fill()
                                .changed()
                            {
                                app.session.folder.include = parse_patterns(&include_text);
                                changed = true;
                            }
                        });
                        ui.column().gap(4.0).children(|ui| {
                            ui.text("时间戳容差（秒）").text_sm().muted();
                            let mut tolerance =
                                app.session.folder.timestamp_tolerance_seconds.min(u32::MAX as u64)
                                    as u32;
                            if ui.slider(&mut tolerance, 0u32..=60u32).w(170.0).changed() {
                                app.session.folder.timestamp_tolerance_seconds = tolerance as u64;
                                changed = true;
                            }
                        });
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("文本编码（仅比较文件内容且非快速比较；两侧相同，按解码后的文本判定相同）")
                            .text_sm()
                            .muted();
                        let mut encoding = app.session.folder.text_encoding;
                        let choices =
                            TextEncodingChoice::ALL.map(|choice| (choice, choice.label()));
                        if ui.select(&mut encoding, &choices).changed() {
                            app.session.folder.text_encoding = encoding;
                            changed = true;
                        }
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("按文件编码规则（glob=编码，逗号/分号/换行分隔；按顺序先匹配先用；未匹配沿用上方文本编码）")
                            .text_sm()
                            .muted();
                        if app.session.folder_encoding_rules_draft.is_empty()
                            && !app.session.folder.text_encoding_rules.is_empty()
                        {
                            app.session.folder_encoding_rules_draft =
                                format_text_encoding_rules(&app.session.folder.text_encoding_rules);
                        }
                        let mut draft = app.session.folder_encoding_rules_draft.clone();
                        if ui
                            .text_input(&mut draft)
                            .placeholder("例如 *.u16=utf-16le, legacy/*.gbk=gb18030, *.utf8=utf-8")
                            .w_fill()
                            .changed()
                        {
                            app.session.folder_encoding_rules_draft = draft.clone();
                            if let Ok(rules) = parse_text_encoding_rules(&draft) {
                                app.session.folder.text_encoding_rules = rules;
                                changed = true;
                            }
                        }
                        match parse_text_encoding_rules(&app.session.folder_encoding_rules_draft) {
                            Ok(rules) if app.session.folder_encoding_rules_draft.trim().is_empty() => {
                                if !app.session.folder.text_encoding_rules.is_empty() {
                                    app.session.folder.text_encoding_rules = rules;
                                    changed = true;
                                }
                            }
                            Ok(_) => {}
                            Err(error) => {
                                ui.text(format!(
                                    "编码规则无效（当前比较仍使用上一次有效的规则）：{error}"
                                ))
                                .text_sm()
                                .text_color(pal.rose);
                            }
                        }
                    });
                }
                CompareMode::Archive => {
                    ui.text("ZIP 条目按路径配对，并按 CRC32 与解压后大小比较。加密或不支持的条目仍会列出，但不会解压。")
                        .muted()
                        .text_sm();
                }
                CompareMode::Table => {
                    ui.flow().w_fill().gap(14.0).children(|ui| {
                        changed |= ui
                            .checkbox(&mut app.session.table.has_header, "首行是表头")
                            .changed();
                        changed |= ui
                            .checkbox(&mut app.session.table.ignore_case, "忽略大小写")
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.table.ignore_whitespace,
                                "忽略空白",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.table.ignore_empty_rows,
                                "忽略空行",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(&mut app.session.table.parse_dates, "识别 ISO 日期时间")
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut app.session.table.align_columns_by_name,
                                "按表头名称对齐列",
                            )
                            .changed();
                    });
                    if app.session.table.align_columns_by_name {
                        ui.text("按表头名称对齐列：不区分大小写并忽略首尾空白，以左侧表头顺序为准；右侧多余列追加在后，左侧缺失的列按空值比较。")
                            .text_sm()
                            .muted();
                    }
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("手动列名映射（左表头=右表头，逗号分隔）")
                            .text_sm()
                            .muted();
                        changed |= ui
                            .text_input(&mut app.session.table.column_aliases)
                            .placeholder("例如 qty=quantity, id=UID")
                            .w_fill()
                            .changed();
                        ui.text("显式映射不区分大小写并忽略首尾空白，优先于同名匹配；填写映射会自动按表头名称对齐列并接受显式别名表头。")
                            .text_sm()
                            .muted();
                    });
                    ui.row().w_fill().gap(10.0).items_end().children(|ui| {
                        ui.column().gap(4.0).children(|ui| {
                            ui.text("分隔符").text_sm().muted();
                            const DELIMITERS: [(u8, &str); 5] = [
                                (0, "自动检测"),
                                (b',', "逗号 (,)"),
                                (b'\t', "制表符"),
                                (b';', "分号 (;)"),
                                (b'|', "竖线 (|)"),
                            ];
                            let mut delimiter = app.session.table.delimiter;
                            if ui.select(&mut delimiter, &DELIMITERS).changed() {
                                app.session.table.delimiter = delimiter;
                                changed = true;
                            }
                        });
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("键列（从 1 开始）").text_sm().muted();
                            let mut key_text = app
                                .session
                                .table
                                .key_columns
                                .iter()
                                .map(|i| (i + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            if ui
                                .text_input(&mut key_text)
                                .placeholder("留空 = 按行顺序对齐")
                                .w_fill()
                                .changed()
                            {
                                app.session.table.key_columns = parse_index_list(&key_text);
                                changed = true;
                            }
                        });
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("比较列（从 1 开始）").text_sm().muted();
                            let mut compare_text = app
                                .session
                                .table
                                .compare_columns
                                .iter()
                                .map(|i| (i + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            if ui
                                .text_input(&mut compare_text)
                                .placeholder("留空 = 比较全部列")
                                .w_fill()
                                .changed()
                            {
                                app.session.table.compare_columns = parse_index_list(&compare_text);
                                changed = true;
                            }
                        });
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("忽略列（从 1 开始）").text_sm().muted();
                        let mut ignore_text = app
                            .session
                            .table
                            .ignore_columns
                            .iter()
                            .map(|i| (i + 1).to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        if ui
                            .text_input(&mut ignore_text)
                            .placeholder("留空 = 不忽略；例如 2, 4")
                            .w_fill()
                            .changed()
                        {
                            app.session.table.ignore_columns = parse_index_list(&ignore_text);
                            changed = true;
                        }
                        ui.text("从比较列中排除这些列；键列仍用于对齐行，且至少保留一个比较列。")
                            .text_sm()
                            .muted();
                    });
                    ui.row().w_fill().gap(12.0).items_end().children(|ui| {
                        ui.column().w(380.0).gap(4.0).children(|ui| {
                            ui.text("XLSX 工作表").text_sm().muted();
                            changed |= ui
                                .text_input(&mut app.session.table.xlsx_sheet)
                                .placeholder("留空 = 第一个工作表 · 名称或从 1 开始的位置")
                                .w_fill()
                                .changed();
                        });
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("数值容差").text_sm().muted();
                            let mut tolerance_text =
                                app.session.table.numeric_tolerance.to_string();
                            if ui
                                .text_input(&mut tolerance_text)
                                .placeholder("0 = 精确；例如 0.01")
                                .w_fill()
                                .changed()
                            {
                                let parsed = if tolerance_text.trim().is_empty() {
                                    Some(0.0)
                                } else {
                                    tolerance_text.trim().parse::<f64>().ok()
                                };
                                if let Some(value) = parsed
                                    && value.is_finite()
                                    && value >= 0.0
                                {
                                    app.session.table.numeric_tolerance = value;
                                    changed = true;
                                }
                            }
                            ui.text("非键数值单元格允许的绝对差值；0 = 精确比较。启用容差时支持千分位逗号与末尾 %（50% = 0.5）。")
                                .text_sm()
                                .muted();
                        });
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text("相对数值容差").text_sm().muted();
                        let mut relative_text =
                            app.session.table.relative_numeric_tolerance.to_string();
                        if ui
                            .text_input(&mut relative_text)
                            .placeholder("0 = 关闭；例如 0.01 表示 1%")
                            .w_fill()
                            .changed()
                        {
                            let parsed = if relative_text.trim().is_empty() {
                                Some(0.0)
                            } else {
                                relative_text.trim().parse::<f64>().ok()
                            };
                            if let Some(value) = parsed
                                && value.is_finite()
                                && value >= 0.0
                            {
                                app.session.table.relative_numeric_tolerance = value;
                                changed = true;
                            }
                        }
                        ui.text(
                            "以两数中较大的绝对值为基准允许相对误差；例如 0.01 = 1%。",
                        )
                        .text_sm()
                        .muted();
                    });
                    ui.row().w_fill().gap(12.0).children(|ui| {
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("容差列（从 1 开始）").text_sm().muted();
                            let mut columns_text = app
                                .session
                                .table
                                .numeric_tolerance_columns
                                .iter()
                                .map(|i| (i + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            if ui
                                .text_input(&mut columns_text)
                                .placeholder("留空 = 所有比较列；例如 2, 4")
                                .w_fill()
                                .changed()
                            {
                                app.session.table.numeric_tolerance_columns =
                                    parse_index_list(&columns_text);
                                changed = true;
                            }
                            ui.text(
                                "只有这些比较列使用数值容差；其他单元格精确比较。",
                            )
                            .text_sm()
                            .muted();
                        });
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("按列绝对容差（列=数值，从 1 开始）")
                                .text_sm()
                                .muted();
                            let mut overrides_text = app
                                .session
                                .table
                                .numeric_tolerance_overrides
                                .iter()
                                .map(|(column, tolerance)| format!("{}={tolerance}", column + 1))
                                .collect::<Vec<_>>()
                                .join(", ");
                            if ui
                                .text_input(&mut overrides_text)
                                .placeholder("例如 2=0.01, 4=0.5")
                                .w_fill()
                                .changed()
                            {
                                app.session.table.numeric_tolerance_overrides =
                                    parse_tolerance_overrides(&overrides_text);
                                changed = true;
                            }
                            ui.text(
                                "这些比较列覆盖全局绝对容差；相对容差由下方按列相对容差或上面的“容差列”决定。",
                            )
                            .text_sm()
                            .muted();
                        });
                    });
                    ui.row().w_fill().gap(12.0).children(|ui| {
                        ui.column().w_fill().gap(4.0).children(|ui| {
                            ui.text("按列相对容差（列=数值，从 1 开始）")
                                .text_sm()
                                .muted();
                            let mut relative_overrides_text = app
                                .session
                                .table
                                .relative_numeric_tolerance_overrides
                                .iter()
                                .map(|(column, tolerance)| format!("{}={tolerance}", column + 1))
                                .collect::<Vec<_>>()
                                .join(", ");
                            if ui
                                .text_input(&mut relative_overrides_text)
                                .placeholder("例如 2=0.01, 4=0.005")
                                .w_fill()
                                .changed()
                            {
                                app.session.table.relative_numeric_tolerance_overrides =
                                    parse_tolerance_overrides(&relative_overrides_text);
                                changed = true;
                            }
                            ui.text(
                                "这些比较列独立于“容差列”使用各自的相对误差阈值；与绝对容差满足任一项即视为相等。",
                            )
                            .text_sm()
                            .muted();
                        });
                    });
                }
                CompareMode::Image => {
                    ui.row().w_fill().gap(18.0).items_center().children(|ui| {
                        ui.text("通道容差").text_sm().muted();
                        let mut tolerance = app.session.image.tolerance as u32;
                        if ui.slider(&mut tolerance, 0u32..=255u32).w(200.0).changed() {
                            app.session.image.tolerance = tolerance.min(255) as u8;
                            changed = true;
                        }
                        ui.text(format!("{}", app.session.image.tolerance))
                            .mono()
                            .text_sm();
                        changed |= ui
                            .checkbox(&mut app.session.image.ignore_alpha, "忽略 Alpha 通道")
                            .changed();
                    });
                    ui.text("0 表示逐通道精确比较；数值越大，越能容忍压缩噪点。")
                        .muted()
                        .text_sm();
                    ui.row().w_fill().gap(12.0).items_center().children(|ui| {
                        ui.text("对齐偏移 X / Y").text_sm().muted();
                        if ui
                            .text_input(&mut app.image.offset_x_text)
                            .placeholder("X")
                            .w(64.0)
                            .changed()
                            && let Some(value) =
                                crate::app::parse_image_offset_input(&app.image.offset_x_text)
                            && app.session.image.offset_x != value
                        {
                            app.session.image.offset_x = value;
                            changed = true;
                        }
                        if ui
                            .text_input(&mut app.image.offset_y_text)
                            .placeholder("Y")
                            .w(64.0)
                            .changed()
                            && let Some(value) =
                                crate::app::parse_image_offset_input(&app.image.offset_y_text)
                            && app.session.image.offset_y != value
                        {
                            app.session.image.offset_y = value;
                            changed = true;
                        }
                        changed |= ui
                            .checkbox(&mut app.session.image.auto_align_offset, "自动对齐偏移")
                            .changed();
                        if app.session.image.auto_align_offset {
                            ui.text("搜索半径").text_sm().muted();
                            if ui
                                .text_input(&mut app.image.search_radius_text)
                                .placeholder("16")
                                .w(56.0)
                                .changed()
                                && let Some(radius) =
                                    crate::app::parse_image_radius_input(&app.image.search_radius_text)
                                && app.session.image.offset_search_radius != radius
                            {
                                app.session.image.offset_search_radius = radius;
                                changed = true;
                            }
                            ui.text("px").text_sm().muted();
                        }
                    });
                    let offset_invalid = crate::app::parse_image_offset_input(&app.image.offset_x_text)
                        .is_none()
                        || crate::app::parse_image_offset_input(&app.image.offset_y_text).is_none();
                    let radius_invalid = app.session.image.auto_align_offset
                        && crate::app::parse_image_radius_input(&app.image.search_radius_text).is_none();
                    if offset_invalid || radius_invalid {
                        ui.text("偏移有效范围 ±2048 像素，搜索半径 0–128 像素（上次合法值仍在生效）。")
                            .text_sm()
                            .text_color(pal.amber);
                    } else if app.session.image.offset_x != 0
                        || app.session.image.offset_y != 0
                        || app.session.image.auto_align_offset
                    {
                        ui.text("正 X 使右图向右、正 Y 使右图向下移动；偏移对齐会展开联合画布并重新比较。")
                            .muted()
                            .text_sm();
                    }
                }
                CompareMode::Hex => {
                    ui.text("字节级比较无需设置：偏移、十六进制与 ASCII 会自动对齐。")
                        .muted()
                        .text_sm();
                }
                CompareMode::Mp3 => {
                    ui.text("自动读取 MPEG 帧头与 ID3 元数据，不会解码或上传音频。")
                        .muted()
                        .text_sm();
                }
                CompareMode::Version => {
                    ui.row().w_fill().gap(12.0).items_center().children(|ui| {
                        ui.text("版本方案").text_sm().font_semibold();
                        const SCHEMES: [(fcompare_core::VersionScheme, &str); 3] = [
                            (fcompare_core::VersionScheme::Auto, "自动"),
                            (fcompare_core::VersionScheme::SemVer, "SemVer 2.0.0"),
                            (fcompare_core::VersionScheme::Natural, "自然排序"),
                        ];
                        changed |= ui
                            .select(&mut app.session.version_scheme, &SCHEMES)
                            .changed();
                    });
                    ui.text("自动识别 SemVer 形式；不符合时回退到自然排序。")
                        .muted()
                        .text_sm();
                    changed |= ui
                        .checkbox(
                            &mut app.session.version_sort_mode,
                            "多版本批量排序（一次对列表中的多个版本排序）",
                        )
                        .changed();
                }
            }

            // Footer: swap + primary action.
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    let batch_version = is_version && app.session.version_sort_mode;
                    if batch_version {
                        if ui.button("清空列表").ghost().small().clicked() {
                            app.session.version_list.clear();
                            changed = true;
                        }
                    } else if ui
                        .button("交换左右")
                        .icon(IconName::ArrowLeftRight)
                        .ghost()
                        .small()
                        .clicked()
                    {
                        swap_now = true;
                    }
                    ui.row().gap(10.0).items_center().children(|ui| {
                        ui.text("F5").mono().text_sm().muted();
                        let label = if batch_version {
                            if app.results.is_some() {
                                "重新排序"
                            } else {
                                "开始排序"
                            }
                        } else if app.results.is_some() {
                            "重新比较"
                        } else {
                            "开始比较"
                        };
                        if ui
                            .button(label)
                            .icon(mode_icon(mode))
                            .primary()
                            .clicked()
                        {
                            run_now = true;
                        }
                    });
                });
        });

    if changed {
        app.persist_session();
    }
    if let Some(entry) = load_recent.and_then(|index| app.recent.entries.get(index).cloned()) {
        app.left_path = entry.left.display().to_string();
        app.right_path = entry.right.display().to_string();
        app.show_input = true;
        app.error = None;
        app.switch_mode(entry.mode);
        app.run_compare();
    }
    if swap_now {
        app.swap_inputs();
    }
    if pick_left {
        let dialog = picker(mode, "Select the left input", &app.left_path);
        ui.show_file_dialog("pick-left", dialog);
    }
    if pick_right {
        let dialog = picker(mode, "Select the right input", &app.right_path);
        ui.show_file_dialog("pick-right", dialog);
    }
    if run_now {
        app.run_compare();
    }
}

fn picker(mode: CompareMode, title: &str, current: &str) -> FileDialog {
    let mut dialog = if mode == CompareMode::Folder {
        FileDialog::open_folder()
    } else {
        FileDialog::open_file()
    }
    .title(title);
    let filters = mode.file_filters();
    if !filters.is_empty() {
        dialog = dialog.filter(format!("{}文件", mode_label_zh(mode)), filters);
    }
    let current = current.trim();
    if !current.is_empty() {
        let path = Path::new(current);
        let directory = if path.is_dir() {
            Some(path)
        } else {
            path.parent()
        };
        if let Some(directory) = directory.filter(|directory| !directory.as_os_str().is_empty()) {
            dialog = dialog.directory(directory);
        }
    }
    dialog
}

// -------------------------------------------------------------------------- shared results chrome

pub(crate) fn result_header(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    pal: &Palette,
    summary: &str,
) {
    let identical = results.is_identical();
    let (status, status_fg, status_bg) = if identical {
        ("完全相同", pal.green, pal.green_soft)
    } else {
        ("存在差异", pal.amber, pal.amber_soft)
    };
    let (left_value, right_value) = if app.session.mode == CompareMode::Version {
        (
            app.version_left.trim().to_owned(),
            app.version_right.trim().to_owned(),
        )
    } else {
        (
            app.left_path.trim().to_owned(),
            app.right_path.trim().to_owned(),
        )
    };
    let left_value = if left_value.is_empty() {
        "—".to_owned()
    } else {
        left_value
    };
    let right_value = if right_value.is_empty() {
        "—".to_owned()
    } else {
        right_value
    };
    let mut open_report = false;
    let mut swap = false;
    let mut copy_paths = false;
    ui.column()
        .w_fill()
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .rounded(8.0)
        .children(|ui| {
            ui.row().w_fill().gap(6.0).children(|ui| {
                path_strip(ui, "左侧", &left_value, pal);
                path_strip(ui, "右侧", &right_value, pal);
            });
            ui.row()
                .w_fill()
                .gap(10.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(10.0).items_center().children(|ui| {
                        pill(ui, status, status_fg, status_bg);
                        ui.text(summary).muted().text_sm();
                    });
                    ui.row().gap(6.0).items_center().children(|ui| {
                        if ui
                            .button("交换左右")
                            .icon(IconName::ArrowLeftRight)
                            .ghost()
                            .small()
                            .clicked()
                        {
                            swap = true;
                        }
                        if ui
                            .button("复制路径")
                            .icon(IconName::Copy)
                            .ghost()
                            .small()
                            .clicked()
                        {
                            copy_paths = true;
                        }
                        if ui
                            .button("报告")
                            .icon(IconName::FileText)
                            .outline()
                            .small()
                            .clicked()
                        {
                            open_report = true;
                        }
                    });
                });
        });
    if swap {
        app.swap_inputs();
        app.run_compare();
    }
    if copy_paths {
        ui.copy_text(format!("{left_value}\n{right_value}"));
        ui.toast("两侧路径已复制到剪贴板").success();
    }
    if open_report {
        app.open_report_for(ui, results);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavAction {
    None,
    Previous,
    Next,
    RowPrevious,
    RowNext,
    RowFirst,
    RowLast,
    RowPagePrevious,
    RowPageNext,
}

/// Number of visible result rows crossed by PageUp / PageDown.
pub(crate) const ROW_PAGE_STEP: usize = 10;

/// Maximum value for the adjustable "上下文" filter radius.
pub(crate) const MAX_VIEW_CONTEXT_RADIUS: usize = 10;

/// Applies the presentation-only result filter to already query-filtered rows.
///
/// `same` and `minor` both take an original row index. `Context` examines the
/// query-filtered list so a search and the context filter compose naturally.
pub(crate) fn apply_view_filter(
    indices: Vec<usize>,
    total: usize,
    filter: ViewFilter,
    same: impl Fn(usize) -> bool,
    minor: impl Fn(usize) -> bool,
    context_radius: usize,
) -> Vec<usize> {
    match filter {
        ViewFilter::All => indices,
        ViewFilter::Differences => indices.into_iter().filter(|i| !same(*i)).collect(),
        ViewFilter::Same => indices.into_iter().filter(|i| same(*i)).collect(),
        ViewFilter::Context => {
            let mut in_context = vec![false; total];
            for index in indices.iter().copied().filter(|i| !same(*i)) {
                let start = index.saturating_sub(context_radius);
                let end = index
                    .saturating_add(context_radius)
                    .min(total.saturating_sub(1));
                if start <= end && end < total {
                    in_context[start..=end].fill(true);
                }
            }
            indices
                .into_iter()
                .filter(|i| in_context.get(*i).copied().unwrap_or(false))
                .collect()
        }
        ViewFilter::Minor => indices.into_iter().filter(|i| minor(*i)).collect(),
    }
}

/// Normal form used for the heuristic "minor" text comparison: case,
/// whitespace and punctuation are ignored while letters, digits and `_` stay.
pub(crate) fn minor_text_key(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric() || *ch == '_')
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_minor_text_row(row: &TextRow) -> bool {
    row.kind == RowKind::Changed
        && row.left != row.right
        && minor_text_key(&row.left) == minor_text_key(&row.right)
}

pub(crate) fn filter_bar(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    visible: usize,
    total: usize,
    show_nav: bool,
) -> NavAction {
    let mut action = std::mem::replace(&mut app.pending_nav, NavAction::None);
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        let filter_response = ui
            .text_input(&mut app.filter)
            .placeholder("筛选行…")
            .icon(IconName::Search)
            .clearable()
            .small()
            .w(230.0)
            .response();
        let mut changed = filter_response.changed();
        if app.focus_filter {
            ui.focus(&filter_response);
            app.focus_filter = false;
        }
        let escape_pressed = ui.take_key(Key::Escape);
        if escape_pressed && (filter_response.focused() || filter_response.lost_focus()) {
            if app.filter.is_empty() {
                ui.clear_focus();
            } else {
                app.filter.clear();
                changed = true;
            }
        }
        let regex_enabled = app.session.filter_regex;
        let regex_button = ui
            .button(".*")
            .small()
            .tooltip("将筛选查询按正则表达式解释（不区分大小写）");
        let regex_clicked = if regex_enabled {
            regex_button.primary().clicked()
        } else {
            regex_button.ghost().clicked()
        };
        if regex_clicked {
            app.session.filter_regex = !regex_enabled;
            changed = true;
        }
        let current_filter = app.session.effective_view_filter();
        let mut chosen_filter = None;
        for filter in ViewFilter::ALL {
            let label = filter.label_zh();
            let button = ui.button(label).small().tooltip(filter.tooltip_zh());
            let clicked = if filter == current_filter {
                button.primary().clicked()
            } else {
                button.ghost().clicked()
            };
            if clicked {
                chosen_filter = Some(filter);
            }
        }
        if let Some(filter) = chosen_filter {
            let previous = app.session.effective_view_filter();
            app.session.view_filter = filter;
            app.session.show_only_differences = filter.is_differences_only();
            changed |= previous != filter;
        }
        if app.session.effective_view_filter() == ViewFilter::Context {
            ui.text("上下文行数").muted().text_sm();
            if ui
                .button("-")
                .small()
                .ghost()
                .tooltip("减少上下各保留的上下文行数")
                .clicked()
                && app.session.context_lines > 1
            {
                app.session.context_lines -= 1;
                changed = true;
            }
            ui.text(app.session.context_lines.to_string())
                .muted()
                .text_sm()
                .mono();
            if ui
                .button("+")
                .small()
                .ghost()
                .tooltip("增加上下各保留的上下文行数（最多 10 行）")
                .clicked()
                && app.session.context_lines < MAX_VIEW_CONTEXT_RADIUS
            {
                app.session.context_lines += 1;
                changed = true;
            }
            ui.text("行").muted().text_sm();
        }
        if changed {
            app.selected = None;
            app.scroll_request = None;
            app.persist_session();
        }
        ui.text(format!("{visible} / {total}"))
            .muted()
            .text_sm()
            .mono();
        if let Some(error) = FilterQuery::new(&app.filter, app.session.filter_regex).error() {
            ui.text(format!("正则错误：{}", error.replace('\n', " ")))
                .text_sm()
                .font_semibold();
        }
        ui.column().w_fill().children(|_| {});
        if show_nav {
            if ui
                .button("上一处")
                .icon(IconName::ChevronLeft)
                .ghost()
                .small()
                .tooltip("上一处差异（Shift+F8）")
                .clicked()
            {
                action = NavAction::Previous;
            }
            if ui
                .button("下一处")
                .icon(IconName::ChevronRight)
                .ghost()
                .small()
                .tooltip("下一处差异（F8）")
                .clicked()
            {
                action = NavAction::Next;
            }
        }
    });
    action
}

/// Pick the next/previous visible landmark relative to the selected row. The
/// landmark list must be sorted ascending and the visible list contains
/// original row indices in ascending order.
///
/// Row actions move the selection through the visible rows instead, without
/// jumping between difference landmarks: Up / Down step one row, Home / End
/// jump to an end, and PageUp / PageDown move [`ROW_PAGE_STEP`] rows.
pub(crate) fn navigate(
    visible: &[usize],
    landmarks: &[usize],
    selected: Option<usize>,
    action: NavAction,
) -> Option<usize> {
    match action {
        NavAction::RowNext | NavAction::RowPrevious => {
            return step_row(
                visible.len(),
                selected,
                matches!(action, NavAction::RowNext),
            );
        }
        NavAction::RowFirst
        | NavAction::RowLast
        | NavAction::RowPagePrevious
        | NavAction::RowPageNext => {
            return jump_row(visible.len(), selected, action);
        }
        _ => {}
    }
    let forward = match action {
        NavAction::Next => true,
        NavAction::Previous => false,
        NavAction::None
        | NavAction::RowPrevious
        | NavAction::RowNext
        | NavAction::RowFirst
        | NavAction::RowLast
        | NavAction::RowPagePrevious
        | NavAction::RowPageNext => return None,
    };
    if landmarks.is_empty() {
        return None;
    }
    let current_original = selected
        .filter(|index| *index < visible.len())
        .map(|index| visible[index]);
    let candidates: Vec<usize> = visible
        .iter()
        .enumerate()
        .filter_map(|(visible_index, original)| {
            landmarks
                .binary_search(original)
                .ok()
                .map(|_| visible_index)
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    match (forward, current_original) {
        (true, None) => Some(candidates[0]),
        (true, Some(current)) => candidates
            .iter()
            .copied()
            .find(|index| visible[*index] > current)
            .or(Some(candidates[0])),
        (false, None) => candidates.last().copied(),
        (false, Some(current)) => candidates
            .iter()
            .rev()
            .copied()
            .find(|index| visible[*index] < current)
            .or_else(|| candidates.last().copied()),
    }
}

/// Move the visible-row selection one row in `forward` direction.
///
/// From no selection, Down starts at the first row and Up starts at the last
/// row. At either end the selection stays where it is.
pub(crate) fn step_row(
    visible_len: usize,
    selected: Option<usize>,
    forward: bool,
) -> Option<usize> {
    if visible_len == 0 {
        return None;
    }
    match (selected.filter(|index| *index < visible_len), forward) {
        (None, true) => Some(0),
        (None, false) => Some(visible_len - 1),
        (Some(index), true) => (index + 1 < visible_len).then_some(index + 1),
        (Some(index), false) => index.checked_sub(1),
    }
}

/// Jump within the visible rows for Home / End / PageUp / PageDown.
///
/// Home / End land on the first / last visible row. PageDown / PageUp move
/// [`ROW_PAGE_STEP`] rows and clamp to the last / first row. With no current
/// selection, PageDown starts at the first row and PageUp at the last row.
/// Returns `None` when already at the boundary (the selection stays put).
pub(crate) fn jump_row(
    visible_len: usize,
    selected: Option<usize>,
    action: NavAction,
) -> Option<usize> {
    if visible_len == 0 {
        return None;
    }
    let current = selected.filter(|index| *index < visible_len);
    match action {
        NavAction::RowFirst => Some(0),
        NavAction::RowLast => Some(visible_len - 1),
        NavAction::RowPageNext => {
            let target = current
                .map(|index| index.saturating_add(ROW_PAGE_STEP).min(visible_len - 1))
                .unwrap_or(0);
            (current != Some(target)).then_some(target)
        }
        NavAction::RowPagePrevious => {
            let target = current
                .map(|index| index.saturating_sub(ROW_PAGE_STEP))
                .unwrap_or(visible_len - 1);
            (current != Some(target)).then_some(target)
        }
        _ => None,
    }
}

fn empty_state(ui: &mut Ui<'_>, title: &str, subtitle: &str) {
    ui.column()
        .w_fill()
        .h_fill()
        .gap(6.0)
        .items_center()
        .justify_center()
        .children(|ui| {
            ui.text(title).font_semibold();
            ui.text(subtitle).muted().text_sm();
        });
}

fn no_rows_message(ui: &mut Ui<'_>, empty_input: bool) {
    if empty_input {
        empty_state(
            ui,
            "没有可比较的内容",
            "两个输入为空，或所有行都被当前选项跳过。",
        );
    } else {
        empty_state(
            ui,
            "没有符合当前条件的行",
            "请清空搜索，或切换到“全部”视图筛选。",
        );
    }
}

// -------------------------------------------------------------------------- results dispatch

pub fn results_view(ui: &mut Ui<'_>, app: &mut FCompareApp, results: &Results, pal: &Palette) {
    ui.column()
        .w_fill()
        .h_fill()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .children(|ui| match results {
            Results::Text(comparison) => text_view(ui, app, results, comparison, pal),
            Results::Folder(comparison) => folder_view(ui, app, results, comparison, pal),
            Results::Archive(comparison) => archive_view(ui, app, results, comparison, pal),
            Results::Table(comparison) => {
                detail_views::table_view(ui, app, results, comparison, pal)
            }
            Results::Image(comparison) => {
                detail_views::image_view(ui, app, results, comparison, pal)
            }
            Results::Hex(comparison) => detail_views::hex_view(ui, app, results, comparison, pal),
            Results::Mp3(comparison) => detail_views::mp3_view(ui, app, results, comparison, pal),
            Results::Version(comparison) => {
                detail_views::version_view(ui, app, results, comparison, pal)
            }
            Results::VersionRank(ranking) => {
                detail_views::version_rank_view(ui, app, results, ranking, pal)
            }
        });
}

// -------------------------------------------------------------------------- text view

const TEXT_ROW_HEIGHT: f32 = 28.0;

fn visible_text(comp: &TextComparison, app: &FCompareApp) -> Vec<usize> {
    let matcher = FilterQuery::new(&app.filter, app.session.filter_regex);
    let indices: Vec<usize> = comp
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            if !matcher.matches([row.left.as_str(), row.right.as_str()]) {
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
        |index| is_minor_text_row(&comp.rows[index]),
        app.session.context_lines,
    )
}

pub(crate) fn text_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &TextComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let mut summary = format!(
        "左侧 {} 行 · 右侧 {} 行 · {} 行修改 · {} 行删除 · {} 行插入 · {} 行相同 · {:.1} ms",
        stats.left_lines,
        stats.right_lines,
        stats.changed,
        stats.deleted,
        stats.inserted,
        stats.equal,
        app.last_ms
    );
    if stats.ignored_left_pattern_lines > 0 || stats.ignored_right_pattern_lines > 0 {
        summary.push_str(&format!(
            " · 行模式忽略了左侧 {} 行 / 右侧 {} 行",
            stats.ignored_left_pattern_lines, stats.ignored_right_pattern_lines
        ));
    }
    result_header(ui, app, results, pal, &summary);
    let undo_count = app.text_edit.undo.len();
    let redo_count = app.text_edit.redo.len();
    let text_banner = app
        .text_edit
        .message
        .clone()
        .or_else(|| match undo_count {
            0 => None,
            1 => Some("最近一次文本写入仍可从安全副本撤销。".to_owned()),
            count => Some(format!("{count} 次文本写入仍可从各自的安全副本撤销。")),
        })
        .or_else(|| {
            if redo_count == 0 {
                None
            } else if redo_count == 1 {
                Some("最近一次撤销的文本写入可以重做。".to_owned())
            } else {
                Some(format!("{redo_count} 次撤销的文本写入可以重做。"))
            }
        });
    if let Some(message) = text_banner {
        let undo_path = app
            .text_edit
            .undo
            .last()
            .map(|backup| backup.backup_path.display().to_string());
        let undo_label = if undo_count > 1 {
            format!("撤销写入（{undo_count}）")
        } else {
            "撤销写入".to_owned()
        };
        let redo_label = if redo_count > 1 {
            format!("重做写入（{redo_count}）")
        } else {
            "重做写入".to_owned()
        };
        let mut undo_clicked = false;
        let mut redo_clicked = false;
        ui.row()
            .w_fill()
            .rounded(8.0)
            .bg(pal.green_soft)
            .p(8.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.column().gap(1.0).children(|ui| {
                    ui.text(&message).text_color(pal.green).text_sm();
                    if let Some(path) = &undo_path {
                        ui.text(format!("安全副本：{path}"))
                            .text_color(pal.green)
                            .text_sm()
                            .mono();
                    }
                });
                if undo_path.is_some() && ui.button(undo_label).small().outline().clicked() {
                    undo_clicked = true;
                }
                if redo_count > 0 && ui.button(redo_label).small().outline().clicked() {
                    redo_clicked = true;
                }
            });
        if undo_clicked {
            app.undo_last_text_write();
        } else if redo_clicked {
            app.redo_last_text_write();
        }
    }
    if let Some(error) = app.text_edit.error.clone() {
        ui.row()
            .w_fill()
            .rounded(8.0)
            .bg(pal.rose_soft)
            .p(8.0)
            .children(|ui| {
                ui.text(error).text_color(pal.rose).text_sm();
            });
    }

    let initial = visible_text(comp, app);
    let action = filter_bar(ui, app, initial.len(), comp.rows.len(), true);
    let mut edit_side: Option<TextEditSide> = None;
    let mut export_patch = false;
    let mut import_patch = false;
    let mut open_text_history = false;
    let mut copy_full_text: Option<TextEditSide> = None;
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text("编辑完整文本：").muted().text_sm();
        if ui.button("编辑左侧…").small().outline().clicked() {
            edit_side = Some(TextEditSide::Left);
        }
        if ui.button("编辑右侧…").small().outline().clicked() {
            edit_side = Some(TextEditSide::Right);
        }
        if ui.button("复制左侧全文").small().outline().clicked() {
            copy_full_text = Some(TextEditSide::Left);
        }
        if ui.button("复制右侧全文").small().outline().clicked() {
            copy_full_text = Some(TextEditSide::Right);
        }
        ui.text("保存前请预览并确认；系统会保留安全副本以便撤销。")
            .muted()
            .text_sm();
        if ui.button("保存补丁…").small().outline().clicked() {
            export_patch = true;
        }
        if ui.button("应用补丁…").small().outline().clicked() {
            import_patch = true;
        }
        if ui.button("文本恢复点…").small().outline().clicked() {
            open_text_history = true;
        }
    });
    let mut syntax_enabled = app.session.syntax_highlight;
    let mut syntax_spec = app.session.syntax_language.clone();
    let mut syntax_pref_changed = false;
    ui.row().w_fill().gap(10.0).items_center().children(|ui| {
        if ui.checkbox(&mut syntax_enabled, "语法高亮").changed() {
            syntax_pref_changed = true;
        }
        if syntax_enabled {
            ui.text("语言").muted().text_sm();
            let mut options: Vec<(String, &'static str)> =
                vec![("auto".to_owned(), "自动（按扩展名）")];
            for l in fcompare_core::SyntaxLanguage::ALL {
                options.push((l.name().to_owned(), l.label()));
            }
            if ui.select(&mut syntax_spec, &options).changed() {
                syntax_pref_changed = true;
            }
            let resolved = fcompare_core::SyntaxLanguage::resolve_setting(
                &syntax_spec,
                &app.left_path,
                &app.right_path,
            );
            ui.text(format!("当前：{}", resolved.label()))
                .muted()
                .text_sm();
        }
    });
    if syntax_pref_changed {
        app.session.syntax_highlight = syntax_enabled;
        app.session.syntax_language = syntax_spec;
        app.persist_session();
    }
    if let Some(side) = edit_side {
        app.open_text_draft(ui, side);
    }
    if export_patch {
        app.open_patch_export(ui);
    }
    if import_patch {
        app.open_patch_import(ui);
    }
    if open_text_history {
        app.open_text_history(ui);
    }
    if let Some(side) = copy_full_text {
        let path = match side {
            TextEditSide::Left => &app.left_path,
            TextEditSide::Right => &app.right_path,
        };
        match fcompare_core::read_text(std::path::Path::new(path)) {
            Ok(text) => {
                ui.copy_text(&text);
                ui.toast(format!("{}全文已复制到剪贴板", side.label()))
                    .success();
            }
            Err(error) => {
                app.text_edit.error = Some(format!("无法读取{}全文：{error}", side.label()));
            }
        }
    }
    let visible = visible_text(comp, app);
    if app.selected.is_some_and(|index| index >= visible.len()) {
        app.selected = None;
    }
    let landmarks: Vec<usize> = comp.hunks.iter().map(|hunk| hunk.start).collect();
    if let Some(target) = navigate(&visible, &landmarks, app.selected, action) {
        app.selected = Some(target);
        app.scroll_request = Some(target);
    }
    if visible.is_empty() {
        no_rows_message(ui, comp.rows.is_empty());
        return;
    }

    let selected_hunk = app
        .selected
        .and_then(|index| visible.get(index).copied())
        .and_then(|row_index| {
            comp.hunks
                .iter()
                .position(|hunk| row_index >= hunk.start && row_index < hunk.end)
        });
    let selected_row = app
        .selected
        .and_then(|index| visible.get(index).copied())
        .map(|row_index| &comp.rows[row_index]);
    if let Some(hunk_index) = selected_hunk {
        let hunk = comp.hunks[hunk_index];
        let mut chosen: Option<TextTransferDirection> = None;
        let mut copy_line: Option<bool> = None;
        let mut edit_line: Option<(TextEditSide, usize)> = None;
        ui.row()
            .w_fill()
            .gap(10.0)
            .items_center()
            .justify_between()
            .p(8.0)
            .bg(pal.accent_soft)
            .rounded(8.0)
            .children(|ui| {
                ui.column().gap(1.0).children(|ui| {
                    ui.text(format!(
                        "第 {} / {} 个差异块 · {} 行修改 · {} 行仅左侧 · {} 行仅右侧",
                        hunk_index + 1,
                        comp.hunks.len(),
                        hunk.changed,
                        hunk.left_only,
                        hunk.right_only
                    ))
                    .font_semibold()
                    .text_sm();
                    ui.text("把此差异块应用到其中一个文件；写入前会先预览完整结果。")
                        .muted()
                        .text_sm();
                });
                ui.row().gap(8.0).children(|ui| {
                    if let Some(row) = selected_row {
                        if ui
                            .button("复制左侧行")
                            .icon(IconName::Copy)
                            .small()
                            .outline()
                            .disabled(row.left_no.is_none())
                            .clicked()
                        {
                            copy_line = Some(true);
                        }
                        if ui
                            .button("复制右侧行")
                            .icon(IconName::Copy)
                            .small()
                            .outline()
                            .disabled(row.right_no.is_none())
                            .clicked()
                        {
                            copy_line = Some(false);
                        }
                        if ui
                            .button("编辑左侧行…")
                            .small()
                            .outline()
                            .disabled(row.left_no.is_none())
                            .clicked()
                            && let Some(line_no) = row.left_no
                        {
                            edit_line = Some((TextEditSide::Left, line_no));
                        }
                        if ui
                            .button("编辑右侧行…")
                            .small()
                            .outline()
                            .disabled(row.right_no.is_none())
                            .clicked()
                            && let Some(line_no) = row.right_no
                        {
                            edit_line = Some((TextEditSide::Right, line_no));
                        }
                    }
                    if ui.button("应用到右侧 →").small().outline().clicked() {
                        chosen = Some(TextTransferDirection::LeftToRight);
                    }
                    if ui.button("← 应用到左侧").small().outline().clicked() {
                        chosen = Some(TextTransferDirection::RightToLeft);
                    }
                });
            });
        if let (Some(left), Some(row)) = (copy_line, selected_row) {
            if left {
                ui.copy_text(&row.left);
                ui.toast("左侧行已复制到剪贴板").success();
            } else {
                ui.copy_text(&row.right);
                ui.toast("右侧行已复制到剪贴板").success();
            }
        }
        if let Some((side, line_no)) = edit_line {
            app.open_line_draft(ui, side, line_no);
        }
        if let Some(direction) = chosen {
            app.open_hunk_transfer_preview(ui, comp, hunk_index, direction);
        }
    }

    let dark = ui.theme().is_dark();
    let syntax_lang = app.session.syntax_highlight.then(|| {
        fcompare_core::SyntaxLanguage::resolve_setting(
            &app.session.syntax_language,
            &app.left_path,
            &app.right_path,
        )
    });
    let selected_now = app.selected;
    let mut clicked: Option<usize> = None;
    let response = ui
        .list(visible.len())
        .row_height(TEXT_ROW_HEIGHT)
        .h_fill()
        .scrollbar(Scrollbar::Auto)
        .show(|ui, visible_index| {
            let original = visible[visible_index];
            let row = &comp.rows[original];
            let selected = selected_now == Some(visible_index);
            let label = match (row.left_no, row.right_no) {
                (Some(left), Some(right)) => format!("Line {left} left and {right} right"),
                (Some(left), None) => format!("Left-only line {left}"),
                (None, Some(right)) => format!("Right-only line {right}"),
                (None, None) => "Empty row".to_owned(),
            };
            let hit = ui
                .canvas(Sizing::FILL, TEXT_ROW_HEIGHT)
                .focusable()
                .aria_label(label)
                .paint(|painter| paint_text_row(painter, row, selected, dark, pal, syntax_lang));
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

fn expand_tabs(text: &str) -> String {
    if text.contains('\t') {
        text.replace('\t', "    ")
    } else {
        text.to_owned()
    }
}

fn lane_background(
    kind: RowKind,
    left_lane: bool,
    selected: bool,
    hover: bool,
    pal: &Palette,
) -> Color {
    if selected {
        return pal.selected;
    }
    if hover {
        return pal.hover;
    }
    match (kind, left_lane) {
        (RowKind::Equal, _) => pal.surface,
        (RowKind::Changed, _) => pal.amber_soft,
        (RowKind::LeftOnly, true) => pal.rose_soft,
        (RowKind::LeftOnly, false) => pal.surface_alt,
        (RowKind::RightOnly, false) => pal.green_soft,
        (RowKind::RightOnly, true) => pal.surface_alt,
    }
}

fn base_text_color(kind: RowKind, left_lane: bool, pal: &Palette) -> Color {
    match (kind, left_lane) {
        (RowKind::LeftOnly, true) => pal.rose,
        (RowKind::RightOnly, false) => pal.green,
        _ => pal.text,
    }
}

fn kind_marker(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Equal => "",
        RowKind::Changed => "≠",
        RowKind::LeftOnly => "←",
        RowKind::RightOnly => "→",
    }
}

fn kind_color(kind: RowKind, pal: &Palette) -> Color {
    match kind {
        RowKind::Equal => pal.muted,
        RowKind::Changed => pal.amber,
        RowKind::LeftOnly => pal.rose,
        RowKind::RightOnly => pal.green,
    }
}

fn text_row_height() -> f32 {
    TEXT_ROW_HEIGHT
}

fn paint_text_row(
    painter: &mut Painter<'_>,
    row: &TextRow,
    selected: bool,
    dark: bool,
    pal: &Palette,
    syntax_lang: Option<fcompare_core::SyntaxLanguage>,
) {
    let (width, height) = painter.size();
    if width < 80.0 || height <= 1.0 {
        return;
    }
    let hover = painter.response().hovered();
    let kind = row.kind;
    let gutter = if width > 420.0 { 28.0 } else { 20.0 };
    let lane_width = ((width - gutter) / 2.0).max(1.0);

    painter.rect(Rect::new(0.0, 0.0, width, height), pal.surface);
    let left_bg = lane_background(kind, true, selected, hover, pal);
    let right_bg = lane_background(kind, false, selected, hover, pal);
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

    let marker = if row.is_eol_only() {
        "↵"
    } else {
        kind_marker(kind)
    };
    let marker_font = Font::ui(12.0).bold();
    let marker_color = if row.is_eol_only() {
        pal.amber
    } else {
        kind_color(kind, pal)
    };
    if !marker.is_empty() {
        let measured = painter.measure(marker_font, marker);
        painter.text(
            marker_font,
            (
                lane_width + (gutter - measured) / 2.0,
                (height - 16.0) / 2.0,
            ),
            marker,
            marker_color,
        );
    }

    let text_font = Font::ui(12.5);
    let number_font = Font::mono(11.0);
    let text_y = (height - 17.0) / 2.0;
    let number_y = (height - 15.0) / 2.0;
    let number_width = 38.0_f32.min(lane_width * 0.2).max(22.0);
    let band_y = (height - 19.0) / 2.0;

    for (left_lane, no, text, segments) in [
        (
            true,
            row.left_no,
            row.left.as_str(),
            row.left_segments.as_slice(),
        ),
        (
            false,
            row.right_no,
            row.right.as_str(),
            row.right_segments.as_slice(),
        ),
    ] {
        let lane_x = if left_lane { 0.0 } else { lane_width + gutter };
        if let Some(no) = no {
            let number = no.to_string();
            let number_w = painter.measure(number_font, &number);
            let number_x = lane_x + 5.0 + (number_width - 5.0 - number_w).max(0.0);
            painter.text(
                number_font,
                (number_x, number_y),
                &number,
                if selected { pal.text } else { pal.muted },
            );
        }
        let text_x = lane_x + number_width + 4.0;
        let max_width = (lane_width - number_width - 10.0).max(0.0);
        let color = base_text_color(kind, left_lane, pal);
        let has_segments = kind == RowKind::Changed && !segments.is_empty();
        let line_tokens = syntax_lang
            .filter(|l| *l != fcompare_core::SyntaxLanguage::PlainText)
            .map(|l| fcompare_core::highlight_line(text, l));
        if let Some(tokens) = line_tokens.as_deref().filter(|_| !selected) {
            draw_highlighted_line(
                painter,
                text_font,
                text,
                tokens,
                segments,
                kind,
                text_x,
                text_y,
                max_width,
                color,
                pal.changed_segment_text,
                pal.changed_segment,
                band_y,
                height,
                dark,
            );
        } else if has_segments {
            draw_segments(
                painter,
                text_font,
                segments,
                text_x,
                text_y,
                max_width,
                color,
                if selected {
                    pal.text
                } else {
                    pal.changed_segment_text
                },
                if selected {
                    Color::hex(0xffffff)
                } else {
                    pal.changed_segment
                },
                band_y,
                height,
                selected,
            );
        } else if !text.is_empty() {
            let expanded = expand_tabs(text);
            draw_clipped_text(
                painter, text_font, &expanded, text_x, text_y, max_width, color,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_highlighted_line(
    painter: &mut Painter<'_>,
    font: Font,
    line: &str,
    tokens: &[fcompare_core::SyntaxToken],
    segments: &[Segment],
    kind: RowKind,
    start_x: f32,
    y: f32,
    max_width: f32,
    base_color: Color,
    changed_color: Color,
    band_color: Color,
    band_y: f32,
    row_height: f32,
    dark: bool,
) {
    if max_width <= 4.0 || line.is_empty() {
        return;
    }
    let mut ranges: Vec<(usize, usize, bool)> = Vec::new();
    if kind == RowKind::Changed && !segments.is_empty() {
        let mut offset = 0_usize;
        for seg in segments {
            let next = offset + seg.text.len();
            if !seg.text.is_empty() {
                ranges.push((offset, next, seg.changed));
            }
            offset = next;
        }
    }
    if ranges.is_empty() {
        ranges.push((0, line.len(), false));
    }

    let band_height = (row_height - 7.0).max(8.0);
    let right_edge = start_x + max_width;
    let mut spans: Vec<(f32, f32, usize, usize, bool)> = Vec::with_capacity(ranges.len());
    let mut x = start_x;
    for (s, e, changed) in ranges {
        let Some(piece) = line.get(s..e) else {
            continue;
        };
        let expanded = expand_tabs(piece);
        let width = painter.measure(font, &expanded);
        if changed && x < right_edge {
            let band_w = (width + 2.0).min((right_edge - x).max(0.0));
            painter.rounded(
                Rect::new(x - 1.0, band_y, band_w, band_height),
                3.0,
                band_color,
            );
        }
        spans.push((x, width, s, e, changed));
        x += width;
        if x >= right_edge {
            break;
        }
    }

    for (span_x, _span_w, s, e, changed) in spans {
        let mut piece_x = span_x;
        for (a, b, token_kind) in fcompare_core::tokens_in_range(line, tokens, s, e) {
            if piece_x >= right_edge {
                return;
            }
            let remaining = right_edge - piece_x;
            if remaining <= 4.0 {
                return;
            }
            let Some(slice) = line.get(a..b) else {
                continue;
            };
            if slice.is_empty() {
                continue;
            }
            let expanded = expand_tabs(slice);
            let color = fcompare_core::token_color_hex(token_kind, dark)
                .map(Color::hex)
                .unwrap_or(if changed { changed_color } else { base_color });
            draw_clipped_text(painter, font, &expanded, piece_x, y, remaining, color);
            piece_x += painter.measure(font, &expanded);
        }
    }
}
fn draw_clipped_text(
    painter: &mut Painter<'_>,
    font: Font,
    text: &str,
    x: f32,
    y: f32,
    max_width: f32,
    color: Color,
) -> f32 {
    if max_width <= 4.0 || text.is_empty() {
        return 0.0;
    }
    let full_width = painter.measure(font, text);
    if full_width <= max_width {
        painter.text(font, (x, y), text, color);
        return full_width;
    }
    let ellipsis = "…";
    let ellipsis_width = painter.measure(font, ellipsis);
    let mut shown = String::new();
    let mut used = 0.0;
    for ch in text.chars() {
        let mut buffer = [0u8; 4];
        let piece = ch.encode_utf8(&mut buffer);
        let width = painter.measure(font, piece);
        if used + width + ellipsis_width > max_width {
            break;
        }
        shown.push(ch);
        used += width;
    }
    shown.push('…');
    painter.text(font, (x, y), &shown, color);
    used + ellipsis_width
}

#[allow(clippy::too_many_arguments)]
fn draw_segments(
    painter: &mut Painter<'_>,
    font: Font,
    segments: &[Segment],
    start_x: f32,
    y: f32,
    max_width: f32,
    base_color: Color,
    changed_color: Color,
    band_color: Color,
    band_y: f32,
    row_height: f32,
    _selected: bool,
) {
    if max_width <= 4.0 {
        return;
    }
    let ellipsis_width = painter.measure(font, "…");
    let mut x = start_x;
    let mut remaining = max_width;
    let band_height = (row_height - 7.0).max(8.0);
    for segment in segments {
        if remaining <= 4.0 {
            break;
        }
        let text = expand_tabs(&segment.text);
        if text.is_empty() {
            continue;
        }
        let width = painter.measure(font, &text);
        if width <= remaining {
            if segment.changed {
                painter.rounded(
                    Rect::new(x - 1.0, band_y, width + 2.0, band_height),
                    3.0,
                    band_color,
                );
            }
            painter.text(
                font,
                (x, y),
                &text,
                if segment.changed {
                    changed_color
                } else {
                    base_color
                },
            );
            x += width;
            remaining -= width;
        } else {
            let mut shown = String::new();
            let mut used = 0.0;
            for ch in text.chars() {
                let mut buffer = [0u8; 4];
                let piece = ch.encode_utf8(&mut buffer);
                let piece_width = painter.measure(font, piece);
                if used + piece_width + ellipsis_width > remaining {
                    break;
                }
                shown.push(ch);
                used += piece_width;
            }
            shown.push('…');
            if segment.changed {
                painter.rounded(
                    Rect::new(x - 1.0, band_y, used + ellipsis_width + 2.0, band_height),
                    3.0,
                    band_color,
                );
            }
            painter.text(
                font,
                (x, y),
                &shown,
                if segment.changed {
                    changed_color
                } else {
                    base_color
                },
            );
            break;
        }
    }
}

// -------------------------------------------------------------------------- folder view

const FOLDER_ROW_HEIGHT: f32 = 30.0;
const FOLDER_MARKER_WIDTH: f32 = 22.0;
const FOLDER_SIZE_WIDTH: f32 = 76.0;
const FOLDER_DATE_WIDTH: f32 = 124.0;
const FOLDER_GAP: f32 = 8.0;

fn folder_colors(kind: EntryKind, pal: &Palette) -> (Color, Color) {
    match kind {
        EntryKind::Identical => (pal.muted, pal.surface),
        EntryKind::Different => (pal.amber, pal.amber_soft),
        EntryKind::LeftOnly => (pal.rose, pal.rose_soft),
        EntryKind::RightOnly => (pal.green, pal.green_soft),
        EntryKind::TypeMismatch => (pal.violet, pal.violet_soft),
        EntryKind::Renamed => (pal.blue, pal.blue_soft),
    }
}

fn visible_folder(comp: &FolderComparison, app: &FCompareApp) -> Vec<usize> {
    let matcher = FilterQuery::new(&app.filter, app.session.filter_regex);
    let indices: Vec<usize> = comp
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if !matcher.matches([entry.relative_path.as_str(), entry.kind.label()]) {
                return None;
            }
            Some(index)
        })
        .collect();
    apply_view_filter(
        indices,
        comp.entries.len(),
        app.session.effective_view_filter(),
        |index| !comp.entries[index].kind.is_difference(),
        |_| false,
        app.session.context_lines,
    )
}

fn folder_cell_text(ui: &mut Ui<'_>, width: f32, text: String, align_right: bool, muted: bool) {
    let row = ui.row().w(width).gap(0.0).items_center();
    if align_right {
        row.justify_end().children(|ui| {
            let label = ui.text(text).text_sm().mono();
            if muted {
                label.muted();
            }
        });
    } else {
        row.children(|ui| {
            let label = ui.text(text).text_sm().mono();
            if muted {
                label.muted();
            }
        });
    }
}

pub(crate) fn folder_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &FolderComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let renamed_suffix = if stats.renamed > 0 {
        format!(" · {} 个重命名", stats.renamed)
    } else {
        String::new()
    };
    let summary = format!(
        "{} 个条目 · {} 相同 · {} 不同 · {} 仅左侧 · {} 仅右侧 · {} 类型不匹配{} · {:.1} ms",
        stats.total,
        stats.identical,
        stats.different,
        stats.left_only,
        stats.right_only,
        stats.type_mismatches,
        renamed_suffix,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);

    let mut sync_requested = false;
    let mut history_requested = false;
    ui.row()
        .w_fill()
        .items_center()
        .justify_between()
        .children(|ui| {
            let backup_available = !app.sync.backups.is_empty() && app.sync.outcome.is_some();
            let note = if backup_available {
                "上次同步的安全快照仍可用 — 打开“同步预览”可撤销。"
            } else if comp.options.recursive {
                "先预览同步方案，再决定是否改动文件。"
            } else {
                "请先在“编辑输入”中启用“递归子文件夹”，再预览文件夹同步。"
            };
            ui.text(note).muted().text_sm();
            ui.row().gap(6.0).children(|ui| {
                if comp.options.recursive && ui.button("同步预览…").small().outline().clicked()
                {
                    sync_requested = true;
                }
                if ui.button("恢复点…").small().outline().clicked() {
                    history_requested = true;
                }
            });
        });
    if sync_requested {
        app.open_sync_preview(ui, comp);
    }
    if history_requested {
        app.open_sync_history(ui);
    }

    let initial = visible_folder(comp, app);
    let action = filter_bar(ui, app, initial.len(), comp.entries.len(), true);
    let visible = visible_folder(comp, app);
    if app.selected.is_some_and(|index| index >= visible.len()) {
        app.selected = None;
    }
    let mut landmarks = comp.difference_indices();
    landmarks.sort_unstable();
    if let Some(target) = navigate(&visible, &landmarks, app.selected, action) {
        app.selected = Some(target);
        app.scroll_request = Some(target);
    }
    if visible.is_empty() {
        if comp.entries.is_empty() {
            empty_state(ui, "两个文件夹都为空", "两侧都没有找到文件或文件夹。");
        } else {
            no_rows_message(ui, false);
        }
        return;
    }

    // Column heading.
    ui.row()
        .w_fill()
        .px(8.0)
        .gap(FOLDER_GAP)
        .items_center()
        .children(|ui| {
            ui.row().w(FOLDER_MARKER_WIDTH).children(|_| {});
            ui.text("相对路径")
                .w_fill()
                .text_sm()
                .muted()
                .font_semibold();
            folder_cell_text(ui, FOLDER_SIZE_WIDTH, "左侧大小".to_owned(), true, true);
            folder_cell_text(ui, FOLDER_SIZE_WIDTH, "右侧大小".to_owned(), true, true);
            folder_cell_text(ui, FOLDER_DATE_WIDTH, "左侧修改时间".to_owned(), true, true);
            folder_cell_text(ui, FOLDER_DATE_WIDTH, "右侧修改时间".to_owned(), true, true);
        });

    let selected_now = app.selected;
    let mut clicked: Option<usize> = None;
    let response = ui
        .list(visible.len())
        .row_height(FOLDER_ROW_HEIGHT)
        .h_fill()
        .scrollbar(Scrollbar::Auto)
        .show(|ui, visible_index| {
            let entry = &comp.entries[visible[visible_index]];
            let selected = selected_now == Some(visible_index);
            let (fg, status_bg) = folder_colors(entry.kind, pal);
            let background = if selected { pal.selected } else { status_bg };
            let text_color = pal.text;
            let ((), hit) = ui
                .row()
                .w_fill()
                .h(FOLDER_ROW_HEIGHT)
                .px(8.0)
                .gap(FOLDER_GAP)
                .items_center()
                .bg(background)
                .children_with_response(|ui| {
                    ui.row().w(FOLDER_MARKER_WIDTH).children(|ui| {
                        ui.text(entry.kind.marker())
                            .font_bold()
                            .text_size(15.0)
                            .text_color(fg);
                    });
                    let mut name = entry.relative_path.clone();
                    if entry.is_dir() && !name.ends_with('/') {
                        name.push('/');
                    }
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        ui.text(name)
                            .w_fill()
                            .truncate()
                            .font_medium()
                            .text_color(text_color);
                    });
                    let left_size = entry.left.as_ref().map(|info| info.size);
                    let right_size = entry.right.as_ref().map(|info| info.size);
                    folder_cell_text(
                        ui,
                        FOLDER_SIZE_WIDTH,
                        theme::optional_size(left_size),
                        true,
                        true,
                    );
                    folder_cell_text(
                        ui,
                        FOLDER_SIZE_WIDTH,
                        theme::optional_size(right_size),
                        true,
                        true,
                    );
                    folder_cell_text(
                        ui,
                        FOLDER_DATE_WIDTH,
                        short_modified(entry.left.as_ref().and_then(|info| info.modified)),
                        true,
                        true,
                    );
                    folder_cell_text(
                        ui,
                        FOLDER_DATE_WIDTH,
                        short_modified(entry.right.as_ref().and_then(|info| info.modified)),
                        true,
                        true,
                    );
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
}

// -------------------------------------------------------------------------- archive view

const ARCHIVE_ROW_HEIGHT: f32 = 30.0;
const ARCHIVE_MARKER_WIDTH: f32 = 22.0;
const ARCHIVE_SIZE_WIDTH: f32 = 86.0;
const ARCHIVE_CRC_WIDTH: f32 = 92.0;
const ARCHIVE_GAP: f32 = 8.0;

fn archive_colors(kind: ArchiveEntryKind, pal: &Palette) -> (Color, Color) {
    match kind {
        ArchiveEntryKind::Identical => (pal.muted, pal.surface),
        ArchiveEntryKind::Different => (pal.amber, pal.amber_soft),
        ArchiveEntryKind::LeftOnly => (pal.rose, pal.rose_soft),
        ArchiveEntryKind::RightOnly => (pal.green, pal.green_soft),
    }
}

fn visible_archive(comp: &ArchiveComparison, app: &FCompareApp) -> Vec<usize> {
    let matcher = FilterQuery::new(&app.filter, app.session.filter_regex);
    let indices: Vec<usize> = comp
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if !matcher.matches([entry.path.as_str(), entry.kind.label()]) {
                return None;
            }
            Some(index)
        })
        .collect();
    apply_view_filter(
        indices,
        comp.entries.len(),
        app.session.effective_view_filter(),
        |index| !comp.entries[index].kind.is_difference(),
        |_| false,
        app.session.context_lines,
    )
}

fn archive_size(entry: &Option<ArchiveEntry>) -> String {
    match entry {
        Some(entry) if !entry.is_dir => theme::human_bytes(entry.uncompressed_size),
        _ => "—".to_owned(),
    }
}

fn archive_crc(entry: &Option<ArchiveEntry>) -> String {
    match entry {
        Some(entry) if !entry.is_dir => format!("{:08X}", entry.crc32),
        _ => "—".to_owned(),
    }
}

pub(crate) fn archive_view(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    results: &Results,
    comp: &ArchiveComparison,
    pal: &Palette,
) {
    let stats = &comp.stats;
    let summary = format!(
        "左侧 {} 个条目 · 右侧 {} 个条目 · {} 相同 · {} 不同 · {} 仅左侧 · {} 仅右侧 · {:.1} ms",
        stats.left_entries,
        stats.right_entries,
        stats.identical,
        stats.different,
        stats.left_only,
        stats.right_only,
        app.last_ms
    );
    result_header(ui, app, results, pal, &summary);
    if let Some(message) = app.archive_message.clone() {
        ui.row()
            .w_fill()
            .rounded(8.0)
            .bg(pal.green_soft)
            .p(8.0)
            .children(|ui| {
                ui.text(message).text_color(pal.green).text_sm();
            });
    }
    if let Some(error) = app.archive_error.clone() {
        ui.row()
            .w_fill()
            .rounded(8.0)
            .bg(pal.rose_soft)
            .p(8.0)
            .children(|ui| {
                ui.text(error).text_color(pal.rose).text_sm();
            });
    }
    ui.text("只读比较 ZIP 中央目录 · 条目按路径、CRC32 和解压后大小配对 · “预览”和“解压”只在你确认后执行。")
        .muted()
        .text_sm();

    let mut requested_extract_all: Option<TextEditSide> = None;
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        if ui.button("全部解压左侧…").small().outline().clicked() {
            requested_extract_all = Some(TextEditSide::Left);
        }
        if ui.button("全部解压右侧…").small().outline().clicked() {
            requested_extract_all = Some(TextEditSide::Right);
        }
        ui.text("把所有通过校验的文件解压到新的或空文件夹中，并按需创建子文件夹。")
            .muted()
            .text_sm();
    });
    if let Some(side) = requested_extract_all {
        let archive_path = match side {
            TextEditSide::Left => comp.left_archive.as_path(),
            TextEditSide::Right => comp.right_archive.as_path(),
        };
        app.open_archive_extract_all(ui, side, archive_path);
    }

    let initial = visible_archive(comp, app);
    let action = filter_bar(ui, app, initial.len(), comp.entries.len(), true);
    let visible = visible_archive(comp, app);
    if app.selected.is_some_and(|index| index >= visible.len()) {
        app.selected = None;
    }
    let landmarks: Vec<usize> = comp
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| entry.kind.is_difference().then_some(index))
        .collect();
    if let Some(target) = navigate(&visible, &landmarks, app.selected, action) {
        app.selected = Some(target);
        app.scroll_request = Some(target);
    }
    if visible.is_empty() {
        if comp.entries.is_empty() {
            empty_state(
                ui,
                "两个压缩包都为空",
                "两个 ZIP 中央目录中都没有列出文件或文件夹。",
            );
        } else {
            no_rows_message(ui, false);
        }
        return;
    }

    ui.row()
        .w_fill()
        .px(8.0)
        .gap(ARCHIVE_GAP)
        .items_center()
        .children(|ui| {
            ui.row().w(ARCHIVE_MARKER_WIDTH).children(|_| {});
            ui.text("条目").w_fill().text_sm().muted().font_semibold();
            folder_cell_text(ui, ARCHIVE_SIZE_WIDTH, "左侧大小".to_owned(), true, true);
            folder_cell_text(ui, ARCHIVE_SIZE_WIDTH, "右侧大小".to_owned(), true, true);
            folder_cell_text(ui, ARCHIVE_CRC_WIDTH, "左侧 CRC32".to_owned(), true, true);
            folder_cell_text(ui, ARCHIVE_CRC_WIDTH, "右侧 CRC32".to_owned(), true, true);
        });

    let selected_now = app.selected;
    let mut clicked: Option<usize> = None;
    let response = ui
        .list(visible.len())
        .row_height(ARCHIVE_ROW_HEIGHT)
        .h_fill()
        .scrollbar(Scrollbar::Auto)
        .show(|ui, visible_index| {
            let entry = &comp.entries[visible[visible_index]];
            let selected = selected_now == Some(visible_index);
            let (fg, status_bg) = archive_colors(entry.kind, pal);
            let background = if selected { pal.selected } else { status_bg };
            let ((), hit) = ui
                .row()
                .w_fill()
                .h(ARCHIVE_ROW_HEIGHT)
                .px(8.0)
                .gap(ARCHIVE_GAP)
                .items_center()
                .bg(background)
                .children_with_response(|ui| {
                    ui.row().w(ARCHIVE_MARKER_WIDTH).children(|ui| {
                        ui.text(entry.kind.marker())
                            .font_bold()
                            .text_size(15.0)
                            .text_color(fg);
                    });
                    let is_dir = entry.left.as_ref().is_some_and(|entry| entry.is_dir)
                        || entry.right.as_ref().is_some_and(|entry| entry.is_dir);
                    let mut name = entry.path.clone();
                    if is_dir && !name.ends_with('/') {
                        name.push('/');
                    }
                    ui.text(name)
                        .w_fill()
                        .truncate()
                        .font_medium()
                        .text_color(pal.text);
                    folder_cell_text(
                        ui,
                        ARCHIVE_SIZE_WIDTH,
                        archive_size(&entry.left),
                        true,
                        true,
                    );
                    folder_cell_text(
                        ui,
                        ARCHIVE_SIZE_WIDTH,
                        archive_size(&entry.right),
                        true,
                        true,
                    );
                    folder_cell_text(ui, ARCHIVE_CRC_WIDTH, archive_crc(&entry.left), true, true);
                    folder_cell_text(ui, ARCHIVE_CRC_WIDTH, archive_crc(&entry.right), true, true);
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

    if let Some(index) = app.selected.filter(|index| *index < visible.len()) {
        archive_detail(ui, app, comp, &comp.entries[visible[index]], pal);
    }
}

fn archive_detail(
    ui: &mut Ui<'_>,
    app: &mut FCompareApp,
    comp: &ArchiveComparison,
    entry: &ArchiveComparisonEntry,
    pal: &Palette,
) {
    let mut requested: Option<TextEditSide> = None;
    let mut requested_export: Option<TextEditSide> = None;
    ui.column()
        .w_fill()
        .h(164.0)
        .p(11.0)
        .gap(6.0)
        .bg(pal.surface)
        .border(1.0, pal.border)
        .rounded(12.0)
        .children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text("条目详情").font_semibold().text_sm();
                ui.text(&entry.path)
                    .mono()
                    .text_sm()
                    .selectable()
                    .w_fill()
                    .truncate();
                let (foreground, background) = archive_colors(entry.kind, pal);
                ui.column()
                    .px(7.0)
                    .py(2.0)
                    .rounded(999.0)
                    .bg(background)
                    .children(|ui| {
                        ui.text(entry.kind.label()).text_sm().text_color(foreground);
                    });
            });
            ui.flow().w_fill().gap(8.0).children(|ui| {
                for (side, title, archive_path, side_entry) in [
                    (
                        TextEditSide::Left,
                        "Left",
                        comp.left_archive.as_path(),
                        entry.left.as_ref(),
                    ),
                    (
                        TextEditSide::Right,
                        "Right",
                        comp.right_archive.as_path(),
                        entry.right.as_ref(),
                    ),
                ] {
                    ui.column()
                        .w(420.0)
                        .p(8.0)
                        .gap(3.0)
                        .rounded(8.0)
                        .bg(pal.surface_alt)
                        .children(|ui| {
                            let archive_name = archive_path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| archive_path.display().to_string());
                            ui.text(format!("{title} · {archive_name}"))
                                .font_semibold()
                                .text_sm()
                                .truncate();
                            if let Some(side_entry) = side_entry {
                                ui.text(format!(
                                    "{} 解压后 · {} 压缩后 · CRC32 {:08X} · {}",
                                    theme::human_bytes(side_entry.uncompressed_size),
                                    theme::human_bytes(side_entry.compressed_size),
                                    side_entry.crc32,
                                    method_name(side_entry.method),
                                ))
                                .mono()
                                .text_sm()
                                .muted()
                                .selectable();
                                if side_entry.is_dir {
                                    ui.text("目录条目 — 没有可预览的文件内容。")
                                        .muted()
                                        .text_sm();
                                } else if side_entry.encrypted {
                                    ui.text("加密条目 — 无法预览。")
                                        .text_sm()
                                        .text_color(pal.amber);
                                } else if !matches!(side_entry.method, 0 | 8) {
                                    ui.text(format!("压缩方法 {} 不支持预览。", side_entry.method))
                                        .text_sm()
                                        .text_color(pal.amber);
                                } else {
                                    ui.row().gap(6.0).children(|ui| {
                                        if ui
                                            .button(format!("Preview {}", side.label()))
                                            .small()
                                            .outline()
                                            .clicked()
                                        {
                                            requested = Some(side);
                                        }
                                        if ui
                                            .button(format!("Extract {}…", side.label()))
                                            .small()
                                            .outline()
                                            .clicked()
                                        {
                                            requested_export = Some(side);
                                        }
                                    });
                                }
                            } else {
                                ui.text("此侧没有该条目。").muted().text_sm();
                            }
                        });
                }
            });
        });

    if let Some(side) = requested {
        let (archive_path, side_entry) = match side {
            TextEditSide::Left => (&comp.left_archive, entry.left.as_ref()),
            TextEditSide::Right => (&comp.right_archive, entry.right.as_ref()),
        };
        if let Some(side_entry) = side_entry {
            app.open_archive_preview(ui, side, archive_path, side_entry);
        }
    } else if let Some(side) = requested_export {
        let (archive_path, side_entry) = match side {
            TextEditSide::Left => (&comp.left_archive, entry.left.as_ref()),
            TextEditSide::Right => (&comp.right_archive, entry.right.as_ref()),
        };
        if let Some(side_entry) = side_entry {
            app.open_archive_export(ui, side, archive_path, side_entry);
        }
    }
}

fn method_name(method: u16) -> &'static str {
    match method {
        0 => "未压缩",
        8 => "Deflate 压缩",
        _ => "未知",
    }
}

#[allow(dead_code)]
fn _keep_text_row_height_referenced(painter: &mut Painter<'_>, text: &str) -> f32 {
    painter.measure(Font::ui(12.0), text) + text_row_height() * 0.0
}

#[cfg(test)]
mod tests {
    use super::{
        FilterQuery, NavAction, ROW_PAGE_STEP, apply_view_filter, jump_row, minor_text_key,
        navigate, step_row,
    };
    use fcompare_core::ViewFilter;

    #[test]
    fn view_filters_cover_all_differences_same_context_and_minor() {
        let all = vec![0, 1, 2, 3, 4, 5, 6, 7];
        let is_same = |index: usize| index != 2;
        let is_minor = |index: usize| index == 2;
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::All, is_same, is_minor, 2),
            all
        );
        assert_eq!(
            apply_view_filter(
                all.clone(),
                8,
                ViewFilter::Differences,
                is_same,
                is_minor,
                2
            ),
            vec![2]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Same, is_same, is_minor, 2),
            vec![0, 1, 3, 4, 5, 6, 7]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Context, is_same, is_minor, 2),
            vec![0, 1, 2, 3, 4]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Minor, is_same, is_minor, 2),
            vec![2]
        );
        // The context radius is adjustable from 0 (differences only) to 10.
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Context, is_same, is_minor, 0),
            vec![2]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Context, is_same, is_minor, 1),
            vec![1, 2, 3]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Context, is_same, is_minor, 3),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert_eq!(
            apply_view_filter(all.clone(), 8, ViewFilter::Context, is_same, is_minor, 10),
            vec![0, 1, 2, 3, 4, 5, 6, 7]
        );
        // Context is applied to the query-filtered list and clamps at both ends.
        assert_eq!(
            apply_view_filter(vec![0, 7], 8, ViewFilter::Context, is_same, is_minor, 2),
            Vec::<usize>::new()
        );
        assert_eq!(minor_text_key("  Hello, WORLD! "), "helloworld");
        assert_eq!(minor_text_key("hello_world"), "hello_world");
        assert_ne!(minor_text_key("value 1"), minor_text_key("value 2"));
    }

    #[test]
    fn arrow_row_navigation_moves_one_visible_row() {
        assert_eq!(step_row(0, None, true), None);
        assert_eq!(step_row(0, Some(0), false), None);
        assert_eq!(step_row(5, None, true), Some(0));
        assert_eq!(step_row(5, None, false), Some(4));
        assert_eq!(step_row(5, Some(0), true), Some(1));
        assert_eq!(step_row(5, Some(4), false), Some(3));
        assert_eq!(step_row(5, Some(4), true), None);
        assert_eq!(step_row(5, Some(0), false), None);
        assert_eq!(step_row(5, Some(99), true), Some(0));

        // Row movement is independent of the difference landmarks, while the
        // existing F8 / Previous / Next landmark navigation is unchanged.
        let visible = [10, 20, 30];
        let landmarks = [10, 30];
        assert_eq!(
            navigate(&visible, &landmarks, Some(0), NavAction::RowNext),
            Some(1)
        );
        assert_eq!(
            navigate(&visible, &landmarks, Some(1), NavAction::RowPrevious),
            Some(0)
        );
        assert_eq!(
            navigate(&visible, &landmarks, Some(1), NavAction::Next),
            Some(2)
        );
        assert_eq!(
            navigate(&visible, &landmarks, Some(2), NavAction::Next),
            Some(0)
        );
    }

    #[test]
    fn home_end_and_page_keys_jump_with_row_clamping() {
        assert_eq!(jump_row(0, None, NavAction::RowFirst), None);
        assert_eq!(jump_row(0, None, NavAction::RowLast), None);
        assert_eq!(jump_row(25, Some(3), NavAction::RowFirst), Some(0));
        assert_eq!(jump_row(25, None, NavAction::RowLast), Some(24));
        assert_eq!(jump_row(25, None, NavAction::RowPageNext), Some(0));
        assert_eq!(
            jump_row(25, Some(0), NavAction::RowPageNext),
            Some(ROW_PAGE_STEP)
        );
        assert_eq!(jump_row(25, Some(20), NavAction::RowPageNext), Some(24));
        assert_eq!(jump_row(25, Some(24), NavAction::RowPageNext), None);
        assert_eq!(jump_row(25, None, NavAction::RowPagePrevious), Some(24));
        assert_eq!(
            jump_row(25, Some(24), NavAction::RowPagePrevious),
            Some(24 - ROW_PAGE_STEP)
        );
        assert_eq!(jump_row(25, Some(3), NavAction::RowPagePrevious), Some(0));
        assert_eq!(jump_row(25, Some(0), NavAction::RowPagePrevious), None);

        let visible = [10, 20, 30, 40];
        let landmarks = [20];
        assert_eq!(
            navigate(&visible, &landmarks, None, NavAction::RowFirst),
            Some(0)
        );
        assert_eq!(
            navigate(&visible, &landmarks, Some(1), NavAction::RowLast),
            Some(3)
        );
        // Difference navigation is no longer tied to the row jumps.
        assert_eq!(
            navigate(&visible, &landmarks, Some(3), NavAction::Next),
            Some(1)
        );
    }

    #[test]
    fn regex_result_filter_is_case_insensitive_and_reports_invalid_patterns() {
        let plain = FilterQuery::new("  ALP ", false);
        assert!(plain.matches(["alpha", "beta"]));
        assert!(!plain.matches(["beta", "gamma"]));

        let anchored = FilterQuery::new("^generated[ :]\\d+$", true);
        assert!(anchored.matches(["GENERATED:42"]));
        assert!(anchored.matches(["generated 7"]));
        assert!(!anchored.matches(["xgenerated 7"]));
        assert!(!FilterQuery::new("^generated[ :]\\d+$", false).matches(["GENERATED:42"]));

        let invalid = FilterQuery::new("(", true);
        assert!(invalid.error().is_some());
        assert!(!invalid.matches(["anything"]));
        assert!(FilterQuery::new("   ", true).matches(["anything"]));
    }
}
