<div align="center">

<img src="apps/fcompare-desktop/assets/icon-128.png" width="104" alt="Fcompare icon">

# Fcompare

**Fcompare — featherweight compare toolbox** — 轻量、本地优先的对照与合并工作台

Rust 1.90.0 · [CPUI](https://cpui.io/) 0.4 · Windows 10+ · MIT OR Apache-2.0

</div>

---

Fcompare 用 Rust + [CPUI](https://cpui.io/) 把常用对照工具收进一个纯原生窗口：八种比较模式、三路文本合并、文本编辑与补丁、文件夹同步、报告和命名会话。所有比较都在本机完成。**f** 是 **featherweight**，与同系列的 [Fadb](https://github.com/yeqing17/fadb)、[Fhdc](https://github.com/yeqing17/fhdc) 一样，尽量用轻依赖把常用的事做顺手。

![Fcompare 文本比较](docs/screenshots/text-actions-zh.png)

> Fcompare 目前是 Beyond Compare 风格的可运行 MVP，**不是完整替代品**。详细功能、限制和后续路线见 [能力对照与路线图](docs/FEATURE_MATRIX.md)，CPUI 调研见 [CPUI 调研](docs/CPUI_RESEARCH.md)。

## 功能

| 模式 | 主要能力 |
| --- | --- |
| 文本比较 | 行/词级差异、EOL 提示；忽略大小写、空白、空行、换行风格及自定义通配/正则行；手动对齐锚点（强制指定左行与右行同行配对，锚点之间独立 diff，CLI 支持 `--align-anchor LEFT:RIGHT`）；行内筛选、`.*` 正则筛选；全量/差异/相同/上下文/次要五种视图；16 种语言语法高亮（Rust/Python/JS/TS/C/C++/C#/Java/Go/TOML/JSON/XML-HTML/CSS/SQL/Shell/YAML/INI，自动按扩展名识别或手动指定，可与词级差异背景叠加，随会话持久化）；逐 hunk 写回、撤销/重做、单行与全文编辑、补丁生成与严格应用、安全副本和跨重启恢复点（可显式保留最新 1/5/10/20 份并清理旧记录）；支持 UTF-8、UTF-16、GBK、Big5、Shift_JIS 等编码 |
| 文件夹比较 | 递归、隐藏文件、按内容或快速比较、包含/排除 glob、时间容差、按文本编码比较并按文件 glob 指定逐文件编码（左右两侧可分别按扩展名解码）；可选探测重命名；单向镜像和双向较新覆盖同步（确认后执行，写前快照、Undo、恢复点管理） |
| ZIP 归档 | 只读比较目录条目；条目预览、校验单个导出、整包安全提取（默认最多 10000 条目 / 单文件 256 MiB / 总量 1 GiB / 压缩比 1000:1；拒绝 Zip Slip、保留设备名、大小写冲突及文件/目录冲突） |
| 表格比较 | CSV / TSV / JSON / JSON Lines / XLSX（可选工作表）；按 CSV 引号语义自动检测分隔符（忽略带引号字段内的分隔符，支持双引号转义与表头内换行）；表头、键列、比较列、忽略列、记录明细；可按表头名称对齐列并支持手动列名映射（如 `qty=quantity, id=UID`）；数值绝对/相对容差、按列阈值和覆盖；启用容差时识别千分位与 `%`；可选把 ISO 日期时间按 UTC 瞬间比较（容差按秒计）；XLSX 日期样式序列在开启时按 ISO 瞬间比较 |
| 三路合并 | 自动合并非冲突区；逐冲突选左/右/两者/基线，或直接编辑完整结果并保存 |
| 图像比较 | 像素差异、通道容差、忽略 alpha、缩放 50%–200%、平移与适配；手动或自动像素对齐偏移（画布并集扩展，搜索半径可调）与对齐后左图/右图/差异叠加图导出（支持 PNG、JPEG、BMP、WebP 格式互转与可选 `X,Y,宽,高` 矩形裁剪）；按 EXIF 方向自动校正，显示亮度直方图、格式、解码色彩、位深、方向和文件大小 |
| 十六进制 / MP3 / 版本号 | 字节级变更与 hunk；MP3 帧和 ID3 字段（含 APIC/PIC 封面元数据、内嵌封面预览与导出）；SemVer 与逐段版本差异；多版本升序排名（稳定保留并列输入顺序，竞争排名如 1、2、2、4；桌面批量排序支持多行/逗号分隔列表、升降序切换与 TSV 复制；CLI 支持自动/显式方案与 JSON 输出） |
| 桌面与 CLI | 中文界面、五个视图切换、多标签比较（顶部“会话标签”栏最多同时打开 8 个标签，每个标签独立保存输入、选项、结果与筛选，支持新建、点击切换、单个关闭、关闭最后标签后重置为空白标签，快捷键 `Ctrl+T` 新建 / `Ctrl+W` 关闭当前标签，多标签本身仅驻留当前进程内存，活动标签的会话照常持久化；跨标签文本撤销缓存与未确认草稿在切换时清理以防串文件）、快捷键导航、可复制路径/行/全文/记录/报告/结果；四种报告格式（text/Markdown/HTML/JSON；HTML 报告可在浏览器里离线筛选明细行）；本机会话库与最近记录 |

![三方合并](docs/screenshots/merge-zh.png)

### 视图与快捷键

- **全部 / 差别 / 相同 / 上下文 / 次要**：对应 `Ctrl+1`–`Ctrl+5`；上下文模式下可在结果条调整上下文行数。
- `F5` 比较或重新合并，`Ctrl+R` 重新比较，`Ctrl+F` 聚焦结果筛选；`Esc` 清空筛选并离开筛选框（筛选为空时直接离开）。
- `F8` / `Shift+F8` 下一处/上一处差异；`↑` / `↓` 逐可见行移动；`Home` / `End` 首尾；`PageUp` / `PageDown` 翻 10 行。
- 结果页顶部“编辑输入”可展开设置；侧栏可通过“菜单”重新打开。

## 使用

需要 **Rust 1.90.0**（由 `rust-toolchain.toml` 固定）。在仓库根目录：

```bash
# 桌面端
cargo run --release -p fcompare

# CLI
cargo run -q -p fcompare-cli -- --help
```

已构建的分发文件位于 `dist\fcompare.exe` 与 `dist\fcompare-cli.exe`。两个包的二进制都叫 `fcompare.exe`，普通 `cargo build` 会互相覆盖；请用 `-p` 指定包，分发时使用 `dist` 下的文件。

`FCOMPARE_CONFIG_DIR=<目录>` 可以把会话、最近记录、主题和备份放到自定义目录，方便便携使用。程序不上传数据；只有确认执行写回、同步、补丁、恢复或提取时才会改文件。

## CLI 示例

以下用 `fcompare-cli` 表示 `dist\fcompare-cli.exe`。退出码：`0` 相同/成功，`1` 有差异/仍有冲突，`2` 用法或 I/O 错误。

```bash
# 文本差异、Markdown 报告、统一 diff
fcompare-cli --mode text old.txt new.txt --report diff.md --report-format markdown
fcompare-cli --mode text --patch-out changes.patch old.txt new.txt
fcompare-cli patch old.txt changes.patch --output preview.txt
fcompare-cli merge base.txt left.txt right.txt --output merged.txt

# 表格：结构化输出、工作表、数值容差
fcompare-cli --mode table --json left.csv right.csv
fcompare-cli --xlsx-sheet Data left.xlsx right.xlsx
fcompare-cli --mode table --numeric-tolerance 0.01 left.csv right.csv
fcompare-cli --mode table --parse-dates --numeric-tolerance 1 left.csv right.csv

# 文件夹：包含/排除 glob、重命名探测、文本编码
fcompare-cli --mode folder --include "*.md" --include "src/**/*.rs" --exclude "src/skip.rs" --detect-renames left_dir right_dir
fcompare-cli --mode folder --text-encoding utf-16le left_dir right_dir
fcompare-cli --mode folder --detect-renames --text-encoding-rule "legacy/*.txt=utf-16le" --text-encoding-rule "*.gbk=gb18030,*.utf8=utf-8" left_dir right_dir

# 同步与恢复点（同步默认只预览；--apply 才写入）
fcompare-cli sync left_dir right_dir --apply --backup-dir backups
fcompare-cli backups --backup-dir backups
fcompare-cli restore <GROUP_OR_SNAPSHOT> --backup-dir backups --apply
fcompare-cli text-backups --backup-dir backups
fcompare-cli text-restore <INDEX_OR_BACKUP_NAME> --backup-dir backups --apply
fcompare-cli text-prune --keep 5 --backup-dir backups
fcompare-cli text-prune --keep 5 --backup-dir backups --apply

# 图像、归档提取
fcompare-cli --mode image --tolerance 12 --ignore-alpha --image-diff-out diff.png a.png b.png
fcompare-cli --mode image --image-auto-align --image-crop 4,3,120,80 --image-diff-out diff.webp --image-left-out left.jpg --image-right-out right.bmp a.png b.png
fcompare-cli --mode image --image-auto-align --image-offset-search-radius 24 shifted-left.png shifted-right.png
fcompare-cli --mode image --image-offset-x 12 --image-offset-y -4 --image-diff-out diff.png shifted-left.png shifted-right.png
fcompare-cli --mode archive left.zip right.zip
fcompare-cli extract-all left.zip out/expanded --max-entries 10000 --max-entry-bytes 268435456 --max-total-bytes 1073741824 --max-compression-ratio 1000
fcompare-cli extract-cover left.mp3 out/cover.png

# 多版本升序排名（默认自动识别 SemVer / 自然排序）
fcompare-cli version-sort v1.2.0 1.10.0 1.2.0 2.0.0-rc.1 1.2.0+build
fcompare-cli version-sort --version-scheme natural item10 Item2 file1

# 文本手动对齐锚点（1 起行号；可重复或逗号分隔，仅比较对齐与报告生效）
fcompare-cli --mode text --align-anchor 2:1 --align-anchor 12:15 a.txt b.txt
fcompare-cli --json version-sort v1.2.0 1.10.0 2.0.0-rc.1
# 全局开关也可放在子命令之前；子命令自己的 --version-scheme/--json 优先
fcompare-cli --version-scheme natural version-sort item10 item2
```

所有参数（比较列、键列为 0-based，容差按列覆盖格式、报告格式等）以 `fcompare-cli --help` 为准。

## 架构

```text
crates/fcompare-core       比较/同步/恢复点/报告核心（纯逻辑，可单测）
crates/fcompare-cli        CLI 入口，复用核心
apps/fcompare-desktop      CPUI 原生桌面端（界面、对话框、状态与文件对话框）
docs                       功能矩阵、CPUI 调研、截图
.github/workflows          CI 与标签触发的 Windows 发布
```

核心比较逻辑在 `fcompare-core`，桌面端与 CLI 共用它。界面设置和会话保存在本机；文本与同步写入前生成安全副本/快照。

## 构建验证与发布

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --quiet
```

当前共 **301 个测试**：核心 240、CLI 41、桌面 20。`push` 到 `main` 或 PR 时，[ci.yml](.github/workflows/ci.yml) 在 `windows-latest` 上执行以上检查并分别构建桌面端与 CLI；推送 `v*` 标签时，[release.yml](.github/workflows/release.yml) 校验版本、测试、构建并发布桌面端/CLI exe、ZIP 与 `SHA256SUMS`。示例：

性能回归基线（7 个确定性 CLI 场景与时长/峰值内存/CPU 口径）见 [docs/PERF_BASELINE.md](docs/PERF_BASELINE.md)，原始样本在 [docs/perf_baseline.json](docs/perf_baseline.json)；[FEATURE_MATRIX](docs/FEATURE_MATRIX.md) 记录 Round115 十六进制与 Round116 大文本优化的前后对照。用 `tools/generate_perf_datasets.py` 和 `tools/perf-baseline.ps1` 在同一环境复现。

```bash
git tag v0.1.0
git push origin v0.1.0
```

## 许可

[MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE)。截图与文档位于 [docs](docs/)。
