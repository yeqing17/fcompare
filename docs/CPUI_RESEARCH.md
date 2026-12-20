# CPUI 调研报告

> 调研对象：[CPUI](https://cpui.io/) · 实际集成版本 **0.4.0** · 调研日期 2026-12-19
>
> 结论先行：CPUI 是一个**用 Rust 编写、完全在 CPU 上绘制的即时模式 GUI 框架**。它不创建 GPU 上下文，空闲时不重绘，内存占用接近一个裸系统窗口；配合 `ui.list` 虚拟化列表、轻量画布和原生文件对话框，很适合做本地优先的对照工具。fcompare 的桌面端因此选择 `cpui 0.4.0`，而不是 egui/iced 这类 GPU 或更重的方案。

## 1. 项目速览

| 项目 | 信息 |
| --- | --- |
| 官网 / 文档 | <https://cpui.io/> |
| 源码仓库 | <https://github.com/DEEIX-AI/cpui> |
| crates.io / 本地 Cargo 版本 | `cpui 0.4.0`（`cargo search cpui` 与 Cargo registry 源码均确认） |
| 许可证 | Apache-2.0（`cpui-0.4.0/Cargo.toml`） |
| 最低 Rust 版本 | 1.89（`rust-version = "1.89"`，edition 2024） |
| 桌面平台 | Windows 10 已验证、macOS 13 已验证、Linux glibc 2.28 已验证 |
| 移动平台 | iOS 16 / Android 8：官方标注为实验性 |
| 渲染方式 | CPU 光栅化；不创建 GPU context，窗口由 `winit`，可访问性由 AccessKit |
| 同仓库相关 crate | `cpui`、`cpui-render`、`cpui-test`、`cpui-icons`、`cpui-desktop`（本地 registry 均为 0.4.0） |
| 同步官方定位 | "An immediate-mode UI framework rendered on the CPU: small, light on memory and independent of the GPU." |

### 它解决什么问题

CPUI 的目标是**轻量桌面工具**：设置面板、列表/表格工具、小型编辑器和查看器。官方在 [Design 文档](https://cpui.io/guides/design/) 中把目标按优先级列为：

1. **低占用**——不占用 GPU；空闲时不绘制；内存接近一个空系统窗口。
2. **速度快**——只重绘变化区域，大面积重绘会分摊到多线程。
3. **符合直觉的 API**——即时模式：每一帧描述整个界面，控件在调用处直接返回交互结果，样式可以链式调用。
4. **多平台**——桌面优先，之后移动端。
5. **现代外观**——过渡动画、明暗主题、统一的颜色/尺寸/间距 token。

官方也明确非目标：GPU 渲染后端（视频/3D 计划以子层嵌入）、托管状态管理或响应式框架、不支持浏览器作为正式目标平台。

## 2. 工作原理

### 2.1 即时模式，状态归应用所有

应用实现一个 `ui(&mut self, ui: &mut Ui<'_>)` 方法（fcompare 的实际签名是 `fn ui(&mut self, ui: &mut Ui<'_>)`，另实现 `paint`、`close_requested`、`update` 等 `App` 方法）。每次窗口事件触发时，应用用当前状态重新描述整个界面。CPUI **不持有业务状态**：文本、选中项、当前页签通过 `&mut` 绑定给控件，展开/滚动/焦点等纯界面状态由 CPUI 自己记录。

```rust
ui.column().gap(8).p(16).children(|ui| {
    ui.text_input(&mut name).placeholder("Name");
    if ui.button("Add").primary().disabled(name.is_empty()).clicked() {
        count += 1;
    }
    ui.text(format_args!("{count} added")).muted();
});
```

- 交互结果（`clicked()`、`changed()`、`submitted()` 等）在写下的位置立即返回。
- 布局在整帧描述完之后计算；状态改变后同一帧内会再次构建直到稳定。
- 没有事件时**什么都不做**，不调用 `ui`、不绘制。
- 每个节点与上一帧的输出比较，只重画变化区域。
- 稳定帧中 builder 只存在于栈上，文本写入复用缓冲；官方称稳定后一帧几乎零分配。
- 控件身份来自结构中的位置；会增删的列表项用 `ui.key` 给出稳定 key。

### 2.2 分层

| crate | 职责 |
| --- | --- |
| `cpui` | 框架本体：帧模型、布局、控件、输入、主题、窗口、可访问性 |
| `cpui-render` | 渲染器：字形光栅化、CPU 合成；Apple 平台通过 IOSurface，Android 通过 ANativeWindow，其余平台通过 softbuffer 呈送；源自 [Winc](https://github.com/DEEIX-AI/Winc) |
| `cpui-test` | 无窗口测试：驱动界面并检查事件、布局、帧 |
| `cpui-icons` | 图标集（`IconName`）及图标绘制 |
| `cpui-desktop` | 桌面集成扩展（文档提到单实例、全局快捷键、托盘等；0.4.0 已发布） |

fcompare 直接依赖 `cpui`；未使用 `cpui-test` 做正式测试（当前测试重点是核心引擎），UI 通过 Windows UIA + 截图人工/脚本冒烟验证。

## 3. 性能与资源数据（官方基准）

> 数据来自 <https://cpui.io/guides/performance/>。**均为官方在同一台 Apple M4 Pro / 24 GB / macOS 27 / 2× 缩放下测得**，并非 fcompare 或 Windows 上的结果；窗口相关数据仅 macOS 有效。官方提醒：对比只测简单程序，且不包含呈送时间。

- 空闲 800×600 窗口内存 **约 28 MB**（裸 AppKit 空窗口约 19 MB；其中约 7.5 MB 是一个 800×600@2× 的呈现缓冲）。
- 空闲 5 秒绘制帧数 **0**；CPU 时间 0–10 ms（预算 ≤30 ms）。
- `hello` 示例可执行文件 **2.97 MB**（预算 ≤3.0 MB）。
- 800×600 整帧绘制 **p95 典型 0.093 ms、最差 0.105 ms**（预算 0.25 ms）。
- 800×600 输入文字 **典型 0.071 ms**；100,000 行列表滚动 **0.202 ms**；10,000 项树滚动 1.128 ms。
- 官方基准对比（仅其机器）：CPUI 空闲 28 MB；同程序 iced tiny-skia 52 MB、Slint 52–76 MB、egui wgpu 70 MB、GPUI 52–53 MB。**这类横向比较不可直接外推为本项目结论。**

### 对 fcompare 的启发

CPUI 官方明确：`ui` 每帧会访问你在代码里声明的所有控件，所以**大界面必须用 `ui.list` / `ui.table` / `ui.tree` 虚拟化**；`ui.scroll()` 只适合几十个子项。对应到 fcompare：

- 文本/目录/十六进制/表格等长结果都用 `ui.list`（只构建可见行），并用 `row_height` 固定行高。
- 图像只在结果变化时解码为 `Bitmap` 并缓存，绘制帧只引用缓存。
- 过滤与比较在用户操作时一次完成，不在 `ui` 每帧里重复做；当前实现中 `visible_*` 向量按帧从已有行/条目的简单筛选构建，比较与解码本身不在每帧执行。
- 不在空闲时调用 `request_repaint`；CPUI 因而空闲时保持零绘制。
- 自定义密集绘制（文本行、十六进制行、三路合并结果）用 `ui.canvas` + `Painter`，一帧只画当前可见的行。

## 4. API 能力与 fcompare 的实际用法

### 4.1 窗口与启动

```rust
let options = Options::new("fcompare — featherweight compare toolbox")
    .size(1320.0, 860.0)
    .min_size(1000.0, 680.0)
    .centered()
    .app_id("fcompare")
    .themes(light, dark)
    .font(FontSpec::Name("Segoe UI".into()))
    .mono_font(FontSpec::Name("Cascadia Mono".into()))
    .icon(icon);
cpui::run(options, FCompareApp::new())?;
```

- `Options` 支持尺寸、最小/最大尺寸、居中、主题（亮/暗）、字体（名称/路径/内嵌字节/通用族）、图标（`Bitmap::from_png`，需 `png` feature）、app id 等。
- fcompare 开启 `cpui = { version = "0.4.0", features = ["png", "jpeg"] }`，启动时读资源中的 PNG 图标。

### 4.2 控件与布局

fcompare 用到的 CPUI 能力（均经实际源码/文档核对，并在 Windows 上冒烟测试）：

- 容器：`column` / `row` / `scroll` / `flow`，链式 `w` / `h` / `w_fill` / `p` / `px` / `py` / `gap` / `items_center` / `justify_between` / `bg` / `border` / `rounded`。`children_with_response` 可拿到一个区域整体的 `Response`。
- 输入：`text_input`（`placeholder`、`icon`、`mono`、`w`/`w_fill`、`multiline`、`clearable`、`changed()`）、`checkbox`、`slider`、`select`。
- 按钮：`ui.button(...)`，可 `.primary()`、`.outline()`、`.ghost()`、`.small()`、`.icon(...)`、`.disabled(...)`；`clicked()` 返回本帧结果。
- 展示：`text`（`font_bold`、`text_size`、`muted`、`mono`、`text_sm`、`font_semibold`、`truncate` 等）、`badge`、`icon`、`image`、`separator`。
- 虚拟列表：`ui.list(count).row_height(h).h_fill().scrollbar(Scrollbar::Auto).show(|ui, index| {...})`。配合 `ui.scroll_to_row(&response, row)` 实现“上一处/下一处”跳转；普通文本视图用 `canvas` 自定义绘制每一行，目录视图用普通行容器 + `.truncate()`。
- 覆盖层：`ui.dialog("report").title(...).children(|ui| {...})`；`ui.open_dialog("report")`、`ui.close_dialog("report")`。fcompare 用其做报告导出与关于对话框。
- 文件对话框：`FileDialog::open_file()` / `open_folder()` / `save_file()`，可 `.title(...)`、`.directory(...)`、`.filter(name, &["ext"])`；`ui.show_file_dialog(key, dialog)` 之后用 `ui.file_dialog_result(key) -> Option<&[PathBuf]>` 取结果。它是非阻塞的：同帧只发起请求，结果在之后某帧返回。fcompare 用其做左右输入选择、合并文件载入、报告保存、合并结果保存。
- 拖放：`ui.dropped_files() -> &[PathBuf]`。拖入两个文件会自动填入左右并比较；拖入一个会填入左侧。
- 快捷键：`Shortcut::new(Key::F5)`、`Shortcut::command('r')` + `ui.shortcut_pressed(...)`。fcompare：F5 比较/合并，Ctrl+R 重新比较。
- 主题：`Theme::light()` / `Theme::dark()`，`ui.theme().is_dark()`；fcompare 在 `Options::themes` 传入亮/暗主题，并允许顶栏在 System → Light → Dark 间切换（偏好持久化，System 跟随 `Appearance::System`）。颜色用 `Color::hex(0x0f766e)` 等常量。
- 可访问性：Windows UIA 树实际能读取所有普通控件（Button、Edit、CheckBox、ComboBox、Dialog 等）的名称和状态；自定义画布行加 `.focusable().aria_label(...)` 后，UIA 中显示为带标签的 Image（例如 “Line 1 left and 1 right”“Hex row at left offset 0, right offset 0”），便于辅助工具定位当前可见行。

### 4.3 自定义画布（绘制密集比较结果）

`ui.canvas(Sizing::FILL, row_height).focusable().aria_label(...).paint(|p| {...})` 返回 `Response`，`p` 是 `Painter`。fcompare 的文本行、十六进制行、三路合并输出和文本报告预览都直接用 `Painter` 绘制：

- `p.rect(Rect::new(x, y, w, h), color)`、`p.rounded(rect, radius, color)`、`p.line((x1,y1),(x2,y2), width, color)`。
- `p.text(font, (x, y), text, color)`；`p.measure(font, text) -> f32` 用于右对齐/截断。
- `Font::ui(size)` / `Font::mono(size)`（可 `.bold()`）。
- `p.size()` 给出当前画布像素尺寸（用 `Sizing::FILL` 时由布局决定），`p.response()` 提供 hovered 等状态。

这带来完全可控的差异配色（新增、删除、变更的底色和标记）、行号槽、按片段着色、截断省略号。代价是画布文本**不是原生可选择文本控件**：没有内建的划选复制、无障碍文本流或富文本自动换行；需要自己实现这些交互。fcompare 当前没有在画布行里做划选复制。这是选择“高性能自绘 + 自定义细节”的明确权衡。

### 4.4 主题与视觉

fcompare 没有直接用 CPUI 默认主题色，而是继承其 `Theme` 的字体/圆角基础，再覆盖自己的青绿主色（light `0x0f766e`、dark `0x2dd4bf`，与 fhdc 的蓝色形成系列区分）和完整 Palette：surface / surface_alt / border / text / muted / accent / accent_soft / amber / rose / green / blue / violet 及各自的 soft 色。`theme.rs` 另有每模式强调色、差异四态配色（changed=琥珀、left-only=玫红、right-only=绿、equal=中性）、字节数与 UTC 时间格式化。

视觉规格：上手指引页使用左侧 226 px 导航栏（Logo + 品牌名 + 模式列表 + TOOLS 三路合并 + 底部标语卡片）；进入结果后按 Beyond Compare 的工作区布局自动收起导航：顶栏收紧为 `Tools` + 品牌小图标 + 模式名，工作区顶部并排 LEFT/RIGHT 路径条，下面是紧凑摘要条、过滤/上一处/下一处工具条与铺满宽度的左右差异栏。`Tools` 按钮可随时展开/收起导航；浅色与深色均通过截图验证；顶部按钮可切换 System/Light/Dark。

## 5. 取舍：CPUI vs. 其他选择

| 维度 | CPUI 0.4.0 | 对 fcompare 的意义 |
| --- | --- | --- |
| 渲染 | 纯 CPU，无 GPU 上下文 | 远程桌面/虚拟机/无独显也能跑；内存低；截图自带像素结果 |
| 依赖面 | winit + CPU 光栅化 + AccessKit | 构建依赖轻；fcompare release 二进制体积见 README |
| 控件成熟度 | 0.4.0，40+ 组件，仍在快速迭代（0.x） | 常见按钮/输入/列表/对话框足够；复杂表格/富文本编辑器要自绘或自己管理 |
| 大列表 | `ui.list` 虚拟化，100k 行滚动预算 0.2 ms（官方基准） | 适合差异行清单；fcompare 已用 |
| 文本编辑 | 原生多行输入有，但不适合数千行带语法着色/差异片段的“编辑器” | 差异结果用 canvas 自绘；已支持点选 hunk、完整结果预览、写前自动安全副本、写回目标文件与 Undo write；又用 CPUI `text_input(...).multiline(16).mono()` 对话框实现了左右全文自由编辑（实时字符状态、Save text 写前安全副本、写后自动重比较与 Undo write）；仍没有差异内行内编辑或带语法着色的编辑器 |
| 主题/国际化 | light/dark/system、CJK、RTL shaping、i18n 基础 | fcompare 界面目前为英文；中文文档；CJK 文本能正常显示（截图中的英文为主） |
| 平台 | Windows/macOS/Linux 桌面；本项目仅在 Windows 10+ 实测 | 代码基本可移植，但未在其他平台验证 |
| 成熟度风险 | 年轻框架；API 可能变动；文档细节以源码为准 | 固定 0.4.0 版本；封装 `theme`/布局函数降低升级影响；UI 细节通过源码确认 |

**不选 egui/iced 的原因**：它们一般需要 GPU（wgpu/glow）或有更重的运行栈；对于“featherweight”定位（与 fadb/fhdc 的纯 Rust、轻量工具一脉相承），CPUI 的 CPU 渲染、低内存、小二进制和即时模式 API 更匹配。**代价**是生态较新、复杂文本控件能力有限，所以 fcompare 把核心比较逻辑放在独立 `fcompare-core` 中，UI 只是薄层，必要时可替换界面框架而不动引擎。

## 6. 本项目的实测与验证（2026-12-19）

以下数据是 **fcompare 内置计时器在 Windows 本机 debug 构建** 的快照冒烟结果（不是严格基准，也不是 CPUI 官方数据）：

| 场景 | 夹具 | App 显示的引擎耗时 |
| --- | --- | --- |
| 文本比较 | 5 行 × 6 行，3 changed / 1 inserted | 0.6 ms |
| 目录比较 | 6 条目（2 identical / 2 different / 1 left-only / 1 right-only） | 1.0–1.3 ms |
| 表格比较 | 4 列 × 4 条记录 | 0.7 ms |
| 图片比较 | 360×220 PNG，两个 | 16.1 ms |
| 十六进制 | 52 B × 69 B | 0.3 ms |
| MP3 | 2 帧 × 3 帧（合成帧） | 0.2 ms |
| 版本 | `1.4.0-rc.1` vs `1.4.0` | 0.1 ms |

验证方式：

- `cargo check -p fcompare`、`cargo build`、`cargo test --workspace` 通过；CLI 67+ 项单元测试（见 README 的最终测试计数）。
- 用 CUA 启动 Windows 桌面 app，通过 UIA `Value.SetValue` 填路径/版本、`Invoke` 按钮，真实走完：文本比较 → 报告对话框预览 → 三路合并（Try a sample → Merge now，逐冲突选择与保存）→ 版本比较 → 目录比较与可撤销文件夹同步 → 表格比较（点击行查看单元格明细）→ 图片比较 → 十六进制 → MP3 → 主题切换 System/Light/Dark → About 对话框 → 重启恢复会话路径/选项/主题；另验证了文本逐 hunk 写回预览/写入/安全副本/Undo write 与 F5 后持久。
- 测试中发现并修复：CLI 与桌面端同时输出同名 `fcompare.exe` 导致重建时文件被占用（关闭 GUI 后重建）；目录修改时间显示为 58935 年（`FileInfo.modified` 是毫秒，之前按秒解释）；`text.rs`/`version.rs`/`image_compare.rs` 的早期测试断言错误；若干编译警告。
- 未做：Windows 高 DPI 多显示器/缩放矩阵、其他平台、release 包性能基准、长时间内存测试、大规模文件（GB 级）实测。

## 7. 参考链接

- 官网：<https://cpui.io/>
- 指南：<https://cpui.io/guides/guide/>
- 设计：<https://cpui.io/guides/design/>
- 性能：<https://cpui.io/guides/performance/>
- 路线图：<https://cpui.io/guides/roadmap/>
- 仓库：<https://github.com/DEEIX-AI/cpui>
- 本地 Cargo 源码：`cpui-0.4.0`（`Cargo.toml`）、`cpui-desktop-0.4.0`、`cpui-icons-0.4.0`、`cpui-render-0.4.0`、`cpui-test-0.4.0`

> 注：网站性能数字为官方单机测量；本报告只将其作为选型背景，不将其表述为 fcompare 的实测性能。
