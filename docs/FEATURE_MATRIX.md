# fcompare 能力对照与路线图

> 目标产品：Scooter Software 的 Beyond Compare（Windows 文件/文件夹/文本/数据/图片等对照工具）。
>
> 本文诚实记录 fcompare 0.1.0 目前覆盖到哪里。图例：✅ 已实现并验证；◐ 部分实现；— 尚未实现（路线图）。

## 一、总览

fcompare 已有 **8 个比较引擎（其中 ZIP 归档为只读比较并支持单条目内容预览、单条目校验导出与整包安全导出，MP3 支持 ID3 标签字段级对照、APIC/PIC 封面元数据摘要、桌面内嵌封面预览与导出） + 1 个三路文本合并工具（桌面 + CLI，含逐冲突手动解决与合并结果手工编辑） + 带确认、安全快照/Undo、可选历史恢复点（含可选配对整组恢复）与显式保留/清理（同步和文本恢复点均支持）与目标根安全预检并带可选同内容重命名检测及单向实际重命名同步的单向与双向文件夹同步 + 带写前自动快照/Undo 的文本逐 hunk 写回与全文编辑 + 统一 diff 导出 + 本地命名会话库 + 桌面/CLI 双入口（含 `fcompare sync` 同步 CLI） + 多格式报告**，能作为日常轻量对照工具使用；但**不是 Beyond Compare 的完整功能等价替代品**。BC 的三向合并同步、通用文件版本库与后台/定时保留策略、归档写入与其他归档格式、规则/格式系统等高级能力仍有明显差距，下面逐项列出。

| 能力 | fcompare 0.1.0 | 说明 |
| --- | --- | --- |
| 文本对照（Text Compare） | ✅ | 逐行对齐、词级差异、忽略规则、上一处/下一处、过滤、报告、逐 hunk 预览写回、左右全文自由编辑、差异行单行编辑、写前自动安全快照与 Undo |
| 文件夹对照（Folder Compare） | ✅ | 递归、隐藏文件、内容/快速判定、glob 包含/排除、时间容差、可选同内容重命名检测 |
| 表格/数据对照（Table Compare） | ✅ | CSV/TSV/JSON/JSONL、XLSX（可选工作表）、分隔符、表头、键列、比较列、忽略列、按表头名称对齐列、手动列名映射（如 `qty=quantity, id=UID`）、数值绝对/相对容差、按列容差、单元格明细 |
| 图片对照（Picture Compare） | ✅ | 逐像素容差、Alpha 开关、左右图 + 差异叠加图 |
| 十六进制对照（Hex Compare） | ✅ | 字节对齐、十六进制 + ASCII、变更高亮、hunk 统计 |
| MP3 对照 | ✅ | MPEG 帧头、ID3 标签字段级对照（Title/Artist/Album/Album artist/Track/Disc/Year/Genre/Composer + APIC/PIC 封面摘要、桌面内嵌封面预览与原始封面导出）、VBR 头、码率、帧数、时长对照 |
| 版本号对照 | ✅ | SemVer 2.0.0、自然排序、逐 token 差异 |
| ZIP 归档对照（Archive Compare） | ✅ | 只读解析 ZIP 中央目录；按路径匹配并比较 CRC32 与未压缩大小，列出隐式目录；选中条目可查看详情并只读预览单个条目内容（文本或 Hex，最多 64 KiB），可显式提取单个已校验条目到指定路径，或把整包安全导出到新的/空文件夹（先校验全部路径与空目录，再逐条解压校验 CRC32）；归档本身不修改 |
| 三路文本合并（Text Merge） | ✅ 桌面 + CLI | 自动合并非冲突区 + 标准冲突标记 + 逐冲突选 Left/Right/Both/Base + 无标记结果预览与保存 + 手工编辑整个合并结果；CLI `merge` 见下文 |
| 命令行与报告 | ✅ | 全部模式、统一 diff、JSON/文本/Markdown/HTML 报告、退出码；文件夹同步 CLI `fcompare sync`（默认 dry-run、`--apply`、三种方向、自动安全快照与 `--backup-dir`）以及 `fcompare backups` / `fcompare restore` 与 `fcompare text-backups` / `fcompare text-restore` / `fcompare text-prune` 恢复点列表、恢复与保留清理见下文 |
| 其他 BC 比较类型（注册表、剪贴板、可执行、云等） | — | 未规划在 0.1.0 |
| 文件夹单向同步（计划预览 + 确认执行 + 安全快照/Undo） | ✅ | 桌面结果页可切换左→右/右→左，预览 copy/create/overwrite/delete；勾选确认后执行；默认先快照目标目录，可在同一对话框 Undo 并刷新复查 |
| 文件夹双向智能同步（Left ↔ Right：较新覆盖、缺失补齐、不删除） | ✅ | 结果页 Sync preview… 的第三方向；按修改时间（毫秒）选较新文件覆盖较旧文件；单侧缺失项互相补齐；时间相同/未知的不同文件不写入并在预览以琥珀色列出；双向时左右两个根目录各有安全快照，可一起 Undo |
| 文件夹同步 CLI（`fcompare sync`） | ✅ 桌面 + CLI | `fcompare sync <LEFT_DIR> <RIGHT_DIR> [--direction left-to-right\|right-to-left\|both-ways] [--apply] [--backup-dir DIR]`：默认 dry-run 只读打印计划与 manual review 项，有改动 exit 1；`--apply` 显式写入，先用核心相同预检，再为要写入目标根创建安全快照（`--backup-dir` 须在目标外，否则 exit 2 且不写），随后调用 `apply_sync_with_backups`；支持全局 `--exclude/--no-recursive/--ignore-case/--quick/--include-hidden/--detect-renames`。CLI 另提供 `fcompare backups [--backup-dir DIR]` 与 `fcompare restore <GROUP_OR_SNAPSHOT> [--backup-dir DIR] [--apply]`（默认 dry-run，`--apply` 才调用核心 `restore_sync_backups`；按组选择会恢复同组全部快照，双向两侧一起恢复），详见文末补记。 |
| 三向合并同步、定时任务、后台保留策略、双向重命名同步 | — | 双向仅实现二路 newer-wins（无三向目录合并）；同步安全快照可列历史并选择性恢复单个目标目录，并可在恢复点对话框按保留 1/5/10/20 个最新同步集合显式确认清理旧快照；没有后台自动/定时清理；单向镜像可把显式检测的同内容重命名作为可确认的 Rename 动作执行（并纳入快照/Undo），双向 newer-wins 仍只列出、不自动同步改名 |

## 二、逐模块

### 1. 文本比较（`fcompare-core::text`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 左右文本逐行对齐（insert/delete/replace） | ✅ | 基于 `similar` 的行级对齐，再对替换对做词级高亮 |
| 行号与 EOL 差异（CRLF/LF/CR） | ✅ | 行尾单独标记 `↵` |
| 词级/片段级高亮 | ✅ | `left_segments` / `right_segments`，自绘底色 |
| 忽略大小写 | ✅ | `ignore_case` |
| 忽略所有空白 / 仅尾随空白 | ✅ | 两种独立选项，可叠加 |
| 忽略空行 | ✅ | `ignore_blank_lines` |
| 忽略换行风格 | ✅ | `ignore_line_endings` |
| 自定义忽略行通配（整行 glob） | ✅ | `TextCompareOptions::ignore_line_patterns`（`with_ignore_line_patterns`）：逗号分隔（CLI 可重复 `--ignore-line-pattern <GLOB>`）；`*` 任意字符序列、`?` 单个字符，模式匹配整行，文本和模式都按当前忽略大小写/全部空白规则规范化；命中的左右行在差异算法前移除，统计 `ignored_left_pattern_lines` / `ignored_right_pattern_lines`，报告增加 ignored 行数，摘要显示 `N left / M right lines ignored by patterns`；开启后 hunk 写回被拒绝。2 项 core 测试覆盖两侧剔除/守卫与整行模式/规范化 |
| 自定义忽略行正则（整行 regex） | ✅ | `TextCompareOptions::ignore_line_regexes`（`with_ignore_line_regexes`）：分号分隔（CLI 可重复 `--ignore-line-regex <REGEX>`）；`regex` 引擎按整行匹配 `normalize_line` 后的文本，跟随 `ignore_case`；与整行通配共同生效并沿用 ignored pattern 行数统计；非法表达式返回 `invalid ignore line regex …`，CLI exit 2、桌面红色错误条；3 项 core + 1 项 CLI 测试覆盖剔行、大小写/通配组合、非法表达式/序列化与可重复参数 |
| 过滤行文本 + “仅显示差异” | ✅ | 桌面结果页；过滤后仍保留原行号，上一处/下一处跳到可见差异 |
| 上一处 / 下一处差异并滚动 | ✅ | 根据 hunks 起点与选中行导航、自动滚到可见 |
| 报告导出 | ✅ | 桌面对话框（预览 + 格式选择 + 保存）、CLI `--report` / `--json`；HTML 报告是单文件、无外部依赖的交互文档：明细表带 `data-status` 行标记，内置 **Filter rows** 跨列即时搜索、**Differences only** 过滤（相等状态 `same` / `equal` / `identical` / `unchanged` 不当作差异）和可见/总行数计数。真实 Edge 无头渲染验证初始计数 `3 / 3 rows`，Node DOM 测试验证搜索、清空及仅差异切换（[html-report-filter.png](screenshots/html-report-filter.png)）。 |
| 统一 diff 补丁 | ✅ 桌面 + CLI（生成/导出与应用） | 核心 `unified_diff` 生成标准 unified diff（`--context N`，桌面固定 3 行上下文）。CLI `--mode text` 输出到 stdout，`--patch-out <PATH>` 同时写入 `.patch/.diff`（非文本模式退出码 2）；桌面文本结果页 **Save patch…** 经系统保存对话框导出，内容与 CLI 输出逐字节一致。核心 `apply_unified_patch` 现支持严格应用：上下文与行数必须精确匹配（不做 fuzz），支持多处 hunk、CRLF/LF、`\ No newline at end of file`；header-only、错误行数或不匹配返回错误且不改目标。桌面文本结果页 **Apply patch…** 经系统打开对话框，自动尝试左右两侧（仅一侧匹配选该侧，均匹配优先左并提示 Swap），显示目标、增删统计与完整预览，**Write patched file** 才写盘并生成原字节安全副本与 **Undo write**；Cancel 不写盘。CLI 另提供 `fcompare patch <TARGET> <PATCH>`：默认把校验后的结果打印到 stdout；`--output` 写新文件（已存在需 `--force`），`--in-place` 保留原编码写回并先生成原字节安全副本（`FCOMPARE_CONFIG_DIR` 可指定根目录）；不匹配/header-only 返回退出码 2 且不改目标 |
| 逐 hunk 写回目标文本文件 | ✅ | 点选差异行 → **Hunk n of N** 操作条 → **Apply to right →** / **← Apply to left** → 完整结果预览（逐行编号）→ **Write hunk** 才写盘；只替换该差异区，未改行保留原文与 EOL，保持目标原编码（UTF-8/UTF-8 BOM/UTF-16 LE/UTF-16 BE），有损解码会拒绝写回；**Ignore blank lines** 行视图有省略时也拒绝。写前自动把目标原字节备份到 `config_dir()/backups/text-backup-<timestamp>/<filename>`；写后自动重比较并显示确认条、**Safety copy** 路径与 **Undo write** 按钮；F5 后仍可撤销，Undo 后目标 SHA-256 与备份一致；真实窗口已双向验证（含 Cancel 不写盘） |
| 直接自由编辑两侧文本文件 | ✅ | 文本结果页 **Edit full text:** 提供 **Edit left…** / **Edit right…**：等宽多行文本框直接编辑完整文件，实时显示编码/行数/字符数/修改状态；**Save text** 按编辑框全文写回并保持原编码/BOM，写前自动备份原字节、写后自动重比较并可用 **Undo write** 按原字节恢复；**Cancel** 不写盘；有损解码拒绝保存。限制：编辑框换行样式成为新内容换行（不再保留原逐行混合 EOL）；不是差异内逐字就地编辑器；写入与 hunk、单行和补丁写入共享同一多步 Undo 栈（切换工具、载入保存会话或重启后清空，旧备份不自动清理） |
| 选中差异行的单行编辑 | ✅ | 文本结果选中差异 hunk 行后，**Edit left line…** / **Edit right line…**（缺侧禁用）打开带真实 1-based 行号的单行等宽输入对话框：显示字符数与 modified 状态，**Save line** 未改禁用、**Cancel** 不写盘；保存只替换该原始行，其余行与混合 EOL、文件编码保持，输入 CR/LF 被核心拒绝；写前自动备份，写后自动重比较，可用 **Safety copy** / **Undo write** 按原字节恢复。真实窗口已实测左右两侧行编辑与 Undo，并与 hunk、全文、补丁写回共享同一多步 Undo 栈。 |
| 同一文本会话的多步 Undo write / Redo write | ✅ | hunk、全文、单行和补丁写入共用一个有序 Undo 栈：每次写入压栈，按钮 `Undo write (N)`（N>1 时显示计数）；每次 Undo 弹出并恢复最新一份原字节、自动重比较并提示剩余步数，栈空后按钮消失。Undo 之后绿色确认条显示 **Redo write** / **Redo write (N)**：重做最新撤销的写入并恢复对应的 Undo 能力；F5 / Re-compare 后 Redo 仍可用；任何新写入会清空 Redo 分支。切换工具、载入保存会话、交换输入或重启后栈清空，旧备份目录仍留盘不自动清理；重启后可通过 **Text restore points…** 查看并恢复带 sidecar 元数据的文本备份（见下一行）。真实窗口验证连续两次写回（左第 2 行 / 右第 5 行）→ **Undo write (2)** → 第一次只恢复右侧且按钮回 **Undo write** → 第二次恢复左侧、按钮消失、两侧 SHA-256 回到基线。 |
| 跨重启的文本恢复点（只读检索、选择性恢复） | ✅ | 文本写回的安全副本旁生成 `*.fcompare-text-backup.json`（version 1、created_at_ms、target_path、backup_path、original_bytes）；文本结果页 **Text restore points…** 调用 `list_text_backup_records` 列出带元数据的记录（最新优先，无/坏 sidecar 的旧备份忽略但不删除）。选择记录后显示 `Original file` / `Safety copy` 绝对路径、UTC 时间、原始字节数；未勾选确认时 **Restore text file** 禁用。**Restore text file** 调用 `restore_text_backup` 按原始字节写回该记录的目标文件，保留恢复点供重复使用，自动重比较，并清空当前会话的 Undo/Redo 栈；其他恢复点与其他文件不变。真实窗口在重启后恢复 `text-transfer\left.txt` 回 32 字节，截图 [text-restore-points.png](screenshots/text-restore-points.png)。CLI 另有 `fcompare text-backups [--backup-dir <DIR>]` 列出记录，`fcompare text-restore <序号或备份目录名> [--backup-dir <DIR>] [--apply]` 默认 dry-run、`--apply` 才调用同一 `restore_text_backup` 按原始字节恢复并保留记录（见文末补记）。文本恢复点现可手动按保留最新 1/5/10/20 份清理旧记录；限制仍是无自动/定时清理、无版本差异预览或批量恢复。 |
| 手动对齐 / 同步滚动 / 字内就地编辑 | — | 固定按行锁步，无同步滚动切换、对齐锚点或字符级就地编辑；差异行可用上一行所述对话框整行修改，但不是字内直接编辑。 |
| 语法高亮 / 语言感知规则 | — | 纯文本显示；按文件类型配置规则未做 |
| 文件夹/文本的编码选择（如 GBK、Shift-JIS） | ◐ | 文本与文件夹比较均有“文本编码”选择：自动（BOM/UTF-8）、UTF-8、UTF-16 LE/BE、GB18030/GBK、Big5、Shift_JIS、EUC-KR、Windows-1252；CLI 的 `--text-encoding` 同时适用于 `--mode text` 与 `--mode folder`（文件夹模式用于按文本内容比较与内容型重命名检测）；显式选择只影响读取，写回仍按 BOM 识别的 UTF-8/UTF-16 并拒绝有损文本；尚未按文件扩展名分别指定编码 |
| 忽略“不重要差异”的完整规则体系 | ◐ | 五个内建忽略开关 + 自定义整行通配 `ignore_line_patterns` + 整行正则 `ignore_line_regexes`（见上，已实测）；仍无按文件类型配置的语法高亮、字段规则和重要性分级规则系统 |

### 2. 文件夹比较（`fcompare-core::folder`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 递归比较、包含隐藏文件 | ✅ | `recursive`、`include_hidden` |
| 仅比较顶层 | ✅ | 取消 Recursive 或 CLI `--no-recursive` |
| 内容比较（64 KB 分块逐字节） | ✅ | `compare_contents`，不依赖哈希；不是 BC 的“二进制快速规则”可配置系统 |
| 快速判定（大小 + 修改时间容差） | ✅ | `quick_test` / CLI `-q`；默认时间容差 0 秒，可调 |
| 时间容差 | ✅ | 桌面滑杆 0–60 秒 |
| 大小写不敏感路径名 | ✅ | `ignore_case` 用于匹配；不改写实际路径 |
| 跟随符号链接 | ✅ | `follow_symlinks`；不做重解析点（Windows junction）专门处理 |
| 通配排除 | ✅ | `exclude`（globset）；桌面用逗号/分号/换行分隔，CLI `--exclude` 可重复 |
| 通配包含（只比较匹配文件） | ✅ | `include`（globset）；桌面 **Include globs (files, comma separated)**，CLI `--include` 可重复且为 folder/sync 全局参数；相对路径 `/` 分隔，`*.md` 跨目录匹配，含 `/` 的模式匹配完整相对路径；空=全部；exclude 优先；目录始终保留为容器；非法模式报错 `invalid include pattern ...`；重命名检测与 sync 计划只基于筛选后的文件 |
| 条目状态：相同 / 不同 / 仅左 / 仅右 / 类型不匹配 / 重命名 | ✅ | UI 用不同颜色、标记、统计条展示；Renamed 仅在检测开关开启时产生 |
| 可选同内容重命名检测（Detect renames）与单向重命名动作 | ✅ | `FolderOptions.detect_renames` 默认关闭，CLI `--detect-renames`；仅把两侧各一个、字节相同的普通文件按路径顺序贪心配对一次，目录不配对；显示 `旧相对路径 → 新相对路径`，统计与报告计入 `renamed`；Left → Right / Left ← Right 将检测到的 Renamed 转为 `SyncActionKind::Rename`（目标端 `新相对路径 → 旧相对路径`），确认 Apply sync 才在目标端执行重命名并计入 `SyncOutcome.renamed_files`，`bytes_to_write` 不计重命名；双向 Left ↔ Right 仍列入 `renamed_differences` 留待人工审阅；重命名目标冲突（存在且非源文件）时报错且不覆盖 |
| 目录统计、过滤、上一处/下一处、报告 | ✅ | 目录过滤只匹配相对路径和状态文字 |
| 文件夹单向同步：复制左→右/右→左、删除、镜像 | ✅ | 结果页 **Sync preview…**；见下方“同步安全边界” |
| 文件夹双向智能同步：较新覆盖、缺失补齐、不删除 | ✅ | 第三方向 Left ↔ Right (newer wins, fill missing)；按毫秒时间戳选源；相等/未知差异保留并警告（如 tie.txt）；两侧根目录各有安全快照并一起 Undo |
| 将归档当作真实文件夹浏览/解压/编辑，以及 7z/RAR 等非 ZIP 格式 | — | 0.1.0 对 ZIP 归档只读比较、预览并导出单个已校验条目，或把整包安全导出到新的/空文件夹；仍不支持把归档挂载为目录、编辑、归档写入或其他归档格式 |
| 回收站/后台保留策略、三向合并同步、双向重命名同步 | — | 整目录安全快照有 Undo、可选择性恢复的恢复点与按保留最新集合的显式确认清理；无回收站或后台自动/定时清理；单向镜像可执行经确认的已检测同内容重命名并纳入快照/Undo，双向仍把 Renamed 留待人工审阅，不自动改名 |
| 版本控制集成、规则系统 | — | 未做 |
| 名称大小写仅 Windows 语义的完整仿真 | ◐ | 仅路径匹配不区分大小写；无 Unicode 归一化等处理 |

> **同步安全边界（0.1.0）**：对当前文件夹对照结果生成计划：Left → Right（让右侧匹配左侧）或 Right → Left 两个**单向镜像**，以及第三个双向智能方向 Left ↔ Right（newer wins, fill missing），可切换方向并逐项预览 create folder / copy file / overwrite file / rename file / delete file / delete folder 及待写字节数。只有勾选风险确认（单向为 “I understand that this overwrites or deletes files in the target folder.”，双向为 “I understand that this overwrites older files in both folders.”）后 **Apply sync** 才可用；取消勾选或关闭对话框不会写入。计划不改动 TypeMismatch 条目及其子项；无差异的条目不写入。确认区默认勾选 “Create a safety snapshot before applying (enables Undo)”。
>
> **安全快照与 Undo**：启用快照时，单向调用 `apply_sync_with_backup`，双向调用 `apply_sync_with_backups` 先把会被写入的每个根目录（双向为左右两侧）的完整目录树复制到 `config_dir()/backups/sync-backup-<timestamp>/`（全部快照成功后才调用 `apply_sync`；快照目录若位于目标内、父目录不存在或复制失败则不会写入）。快照计数包含文件与目录；`std::fs::copy` 复制内容并保留可保留的基本属性，不保证恢复所有修改时间等元数据。同步完成后对话框显示快照条目数与路径并提供 **Undo last sync**：`restore_sync_backup` 先复制快照到目标旁的 staging 目录，再把当前目标改名移开、将 staging 改名为目标、清理 retired 目录，任何改名失败都会尝试回滚。撤销成功清空 outcome、保留 “Sync undone” 摘要并提示 **Refresh comparison**；执行过 **Refresh comparison** 后从目录结果页再打开 Sync preview 仍可 Undo（已执行状态被保留）。切换工具或重启不再提供 **Undo last sync**，但快照仍留在配置目录并出现在文件夹结果页 **Restore points…** 列表中；旧快照默认不会自动清理（见 Restore points 的 Retention 显式清理）。安全快照覆盖本次写入涉及的全部根目录（单向一个、双向两个），双向通过 `restore_sync_backups` 一起恢复。

> **历史同步恢复点（Restore points）**：每次成功创建安全快照后，会在快照目录旁写入 `.fcompare-backup.json` sidecar 元数据（`created_at_ms`、`group`、`target_root`、`entry_count`、version）。`list_sync_backup_records` 从 `config_dir()/backups` 扫描这些文件，跳过损坏 JSON、缺失快照、错误版本或零时间戳，按时间倒序（同时间按快照路径）列出。桌面文件夹结果页 **Restore points…** 打开列表；选中一条后显示目标文件夹与快照路径，确认 checkbox 在未选中时禁用、**Restore snapshot** 在未勾选时禁用；确认后通过 `restore_sync_backup` 恢复该条快照的目标目录，自动重新比较，并保留快照在列表中。默认只恢复所选记录对应的目标文件夹；若所选记录来自双向同步且存在同 `group` 的配对快照，对话框显示 **Also restore the other folder from this sync (paired snapshot).** 复选框（默认不勾选）。勾选后 `restore_sync_backup_group(records, group)` 一并恢复该组全部快照（调用 `restore_sync_backups`），确认文案与提示同步切换为 both target folders；保持不勾选仍走单侧 `restore_sync_backup`。默认不自动清理；Restore points 对话框提供 **Retention** 区域，可选择保留 1/5/10/20 个最新同步集合，列出将随旧集合一起清理的快照数（整组，不拆双向配对），勾选永久删除确认并点 **Delete old snapshots** 才清理，随后重新加载记录；升级前没有元数据的旧快照不会出现在列表中且不会被清理。真实窗口已重启后验证列表、恢复及恢复后仍保留。
>
> 执行顺序为：可选安全快照 → 创建目录 → 复制/覆盖文件（按目标深度，必要时补建父目录）→ 重命名文件 → 删除多余文件 → 从深到浅删除空目录（`remove_dir`，不递归强删）。任一复制或覆盖失败会跳过**全部删除**并在对话框列出错误；删除时已不存在计为跳过而非失败。除可选的整目录安全快照/Undo 与可选择性恢复的同步恢复点外，只有用户主动确认的按最新集合保留清理，没有事务性回滚、回收站或自动/定时后台清理；单向 LTR/RTL 会把已检测的 Renamed 作为可确认的 Rename 动作执行（失败时结果报错，目标冲突不会覆盖）；双向仍只列入 `renamed_differences` 留待人工审阅。成功后可点 **Refresh comparison**，已同步两侧应显示 IDENTICAL。桌面端与 CLI 均提供同步入口：桌面端有确认对话框和 Undo；CLI `fcompare sync` 默认 dry-run，`--apply` 显式提交并复用同一预检与安全快照核心（CLI 现可用 `fcompare backups` / `fcompare restore` 查看与恢复托管快照；恢复默认 dry-run，`--apply` 才写入）。
>
> **双向智能同步（Left ↔ Right）**：只针对当前比较结果规划——仅左/仅右条目互相 Copy 补齐（缺失目录只 CreateDirectory，不递归复制）；两侧都有的 Different 文件按 `FileInfo.modified` 的毫秒时间戳让较新一方覆盖较旧一方；不生成任何 Delete。修改时间相等、未知或缺少时间戳的差异进入 `unresolved_differences` 并完全不写，预览以琥珀色列出。每次 Apply 前 `apply_sync_with_backups` 为左右两个根目录分别建立安全快照（任一快照失败则全部不写），完成后 `Undo last sync` 通过 `restore_sync_backups` 一起恢复，真实窗口已验证左右目录完整 SHA-256 指纹与同步前一致。后续还可经 **Restore points…** 选择任一已记录快照恢复其目标目录（默认单侧，可勾选配对恢复同组两侧；详见上）。
> **同步根安全预检（目标包含关系）**：`validate_sync_plan_targets(plan, roots)` 把已存在的路径解析为真实位置后再比较，要求左右根已存在、为目录、互不重复且一个根不是另一个的祖先；每个计划目标必须落在实际写入目录的严格子树内。桌面 `apply_folder_sync` 在决定是否备份前调用预检，校验失败只会返回错误，不创建快照、不写任何文件；关闭安全快照同样会被拒绝。

### 3. 表格比较（`fcompare-core::table`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 自动识别逗号/制表符/分号/竖线 | ✅ | core `guess_pair_delimiter` 按 CSV 引号规则扫描左右首条非空记录的分隔符计数：忽略带引号字段内的候选分隔符，支持 `""` 转义和表头内换行；桌面分隔符默认“自动检测”（值 0）、CLI 默认 auto，CLI 也接受 `tab`/`\t`；显式选择仍覆盖自动检测。截图 [table-auto-delimiter.png](screenshots/table-auto-delimiter.png) |
| 首行作表头 | ✅ | `has_header`；CLI `--no-header` |
| 按行序对齐（无键） | ✅ | |
| 指定键列对齐（复合键） | ✅ | 桌面 1-based 输入 `1, 3`；CLI 0-based `--key-columns 0,2` |
| 仅比较指定列 | ✅ | 桌面 Compare columns（1-based）与 CLI `--compare-columns 0,1`（0-based）。所选列参与表头比较、无键行对齐、键控行相等判定与差异高亮；未选列的差异不再使结果变 Changed/不相同；空选择=所有列，越界列号报错。4 项新 core 测试覆盖未选单元格/表头忽略、键控行和越界拒绝 |
| 忽略指定列（列掩码） | ✅ | `TableCompareOptions.ignore_columns: Vec<usize>`（serde 默认空，builder `with_ignore_columns`）、CLI `--ignore-columns 0,1`（0-based）与桌面“忽略列（从 1 开始）”。在 `--compare-columns` 选择之后排除列，表头与数据都不再参与相等判定；键列仍可用于对齐行。忽略越界列、未参与比较的列、或移除全部比较列会返回明确错误；容差列/覆盖若落在忽略列上仍按“not in the compared columns”拒绝。`target\column-mask-smoke` 四列夹具：默认 1 changed；桌面填 `2, 3, 4` 或 CLI `--ignore-columns 1,2,3` 后 IDENTICAL；`--compare-columns 0,1,2 --ignore-columns 1,2` 仅剩 id 比较也 IDENTICAL。新增 3 core 与 1 CLI 测试；截图 [table-ignore-columns.png](screenshots/table-ignore-columns.png) |
| 忽略大小写 / 空白 | ✅ | 空白按列规范化后比较 |
| 忽略空行 | ✅ | `ignore_empty_rows` |
| 数字绝对容差 | ✅ | `numeric_tolerance: f64`（默认 `0.0` 精确）。比较列两侧都为有限数字且绝对差 `<= tolerance` 时视为相等；键列仍精确；非数字/空值不受影响；负数、NaN、Infinity 报错。无键 `Replace` 行若容差比较后无差异列会重新归为 `Equal`。桌面 **Numeric tolerance** 与 **Tolerance columns (1-based)**、CLI `--numeric-tolerance <VALUE>` 与 `--numeric-tolerance-columns <COLUMNS>`；`target\numeric-tolerance-smoke`、`target\tolerance-columns-smoke` 和单测覆盖（详见文末补记；容差可按比较列选择） |
| 数字相对容差 | ✅ | `relative_numeric_tolerance: f64`（默认 `0.0` = 关闭），`with_relative_numeric_tolerance(...)`。有限数字两侧满足 `|左-右| <= 相对容差 × max(|左|, |右|)` 时视为相等；绝对容差与相对容差取 OR。`numeric_tolerance_columns` 同样限制两类容差适用列。桌面 **Relative numeric tolerance** 字段、CLI `--relative-numeric-tolerance <VALUE>`；`target\relative-tolerance-smoke` 单测/CLI/桌面实测，见文末 2026-12-19 相对数值容差补记。负数/NaN/Infinity 报 `relative numeric tolerance must be a finite non-negative number` |
| 单元格级差异明细 | ✅ | 点击结果行后下方卡片逐列显示 Left / Right，差异列高亮 |
| 过滤、仅差异、hunk 导航、报告 | ✅ | |
| Excel `.xlsx` 指定工作表（只读） | ✅ | 桌面 Table 模式、CLI `--mode table` 与 CLI auto 均支持；解析 workbook/关系/sharedStrings/worksheet，支持共享字符串、内联字符串、布尔、数值与公式缓存值，缺失单元格补空后交给原有表格引擎做表头/键列/比较列/行对齐。**工作表选择**：默认第一张；桌面 **XLSX worksheet** / CLI `--xlsx-sheet`，名称不区分大小写、数字为从 1 开始的位置；未知名称列出可用工作表。`target\xlsx-smoke`：默认 5 columns / 4 left rows / 4 right rows / 1 changed（`score: 85 → 88`）；桌面 Compare columns `1,2` 后 IDENTICAL；CLI 默认 exit 1，`--compare-columns 0,1` exit 0。`target\xlsx-sheets-smoke`：默认 Summary 与 Notes IDENTICAL；Data 或位置 2 得到 3 columns、3 records、1 changed（`score: 85 → 88`）；Missing/0/越界 exit 2。混用 xlsx+csv 时 exit 2 并提示 `XLSX comparison requires both inputs to be .xlsx files`。截图 [xlsx-compare.png](screenshots/xlsx-compare.png)、[xlsx-sheet-select.png](screenshots/xlsx-sheet-select.png)；新增 4 core XLSX tests。限制：只读、默认不解析样式/日期序列；开启 `--parse-dates` 时可识别日期样式序列（见文末 2026-12-22 补记）；不写回；`.xls`、SQL 等仍未做（JSON/JSONL 见下表） |
| JSON / JSON Lines 只读表格数据源 | ✅ | 桌面 Table、CLI `--mode table` 与 CLI auto（`.json` 要求对象数组；`.jsonl`/`.ndjson` 每行一个对象）都直接比较映射后的表格。列名是全部记录键名的排序并集；缺失属性或 `null` 为空单元格，布尔/数字/字符串按表格文本，嵌套对象/数组为紧凑 JSON 文本；对齐后复用键列、比较列、忽略大小写/空白与空行规则。`target\json-table-smoke`：3 条对象记录默认 `6 columns · 4 left records · 4 right records · 1 changed`，仅 `score: 85 → 88`（[json-table-compare.png](screenshots/json-table-compare.png)）；桌面键列 `2`、比较列 `1,2,3,4,6` 后 IDENTICAL（3 equal），CLI `--compare-columns 0,1,2,3,5` exit 0；`.jsonl` 夹具键顺序不同、`null` 与缺失/空值等价，桌面与 CLI 均 IDENTICAL（4 columns、3 records、2 equal）。默认 JSON 差异 exit 1；JSON 与 CSV 混用 / 非法顶层形状 / 对 JSON 使用 `--xlsx-sheet` 均 exit 2。新增 6 项 core JSON 测试 + 1 项 CLI auto 识别测试。限制：只读、不是 JSON 语法树比较，不比较原始缩进/键顺序，不写回；SQL 与数组展开/结构差异仍未做 |
| 列掩码/字段规则/类型（数字、日期） | ◐ | 已支持显式忽略列（列掩码，见上）、有限数字的绝对容差、相对容差、按比较列选择作用范围，以及按列独立的绝对/相对阈值覆盖（桌面相应字段及 `--numeric-tolerance-overrides` / `--relative-numeric-tolerance-overrides`）；启用容差时识别千分位与 `%`。可选 `--parse-dates` / 桌面“识别 ISO 日期时间”将可比日期时间按 UTC 瞬间比较，数值容差此时以秒计；开启时 XLSX 日期样式序列自动按 ISO UTC 参与（内置/自定义日期样式与 1904 工作簿）；样式外观、公式求值仍未做（详见表末补记） |
| 表格编辑/写回 | — | 只读 |
| CLI 表格选项 `--compare-columns` / `--keep-empty-rows` | ✅ | `--compare-columns 0,1` 接受零基逗号列表，语法错误退出码 2；`--keep-empty-rows` 保留全空记录（默认跳过）。`target\table-cli-smoke` 实测：默认 exit 1；仅比较 id/name 时 exit 0（IDENTICAL，Rows 2）；加保留空行后 exit 1（Rows 3）；越界列与非法语法 exit 2。3 项 CLI 参数测试 |

### 4. 图片比较（`fcompare-core::image_compare`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| PNG / JPEG / GIF / WebP / BMP 解码 | ✅ | `image 0.25` 开启 png/jpeg/gif/webp/bmp；依赖默认解码器能力，透明/色彩空间按解码后 RGB 处理 |
| 尺寸不同时对齐/补齐并统计 | ✅ | 以较大宽高对区域比较，缺失侧计入差异；详情见核心测试 |
| 逐像素/逐通道容差 0..=255 | ✅ | `tolerance`；Alpha 可忽略 |
| 差异像素数、占比、最大通道差、平均绝对误差 | ✅ | 结果页统计卡片 |
| 左右预览 + 差异叠加图 | ✅ | 差异叠加按容差输出高亮图；解码为 `Bitmap` 缓存，仅变化时重绘 |
| 图片预览缩放 | ✅ | 结果页 **Image zoom** 工具条：− / 百分比 / + / Fit；50%–200%，1.25 倍步长并夹取，Fit 回到 100%，F5 重新比较恢复 100%，不改变统计与差异叠加计算。实测 100%→125%→156%→200%，Fit→100%，− 可到 50% 后隐藏 |
| 放大后的滚动与平移 | ✅ | 放大超过 Fit 视口后进入固定大小双向滚动区（左右/差异叠加三预览各自带双向滚动条）；**Pan ← → ↑ ↓** 按钮与滚轮已验证可移动视口，指针拖动使用同一滚动偏移逻辑（CUA 后台消息无法保持按住，未获端到端自动化验证）；Fit / F5 重置到 100% 并清除滚动，三个预览同步；仍未做滚轮缩放或逐像素坐标联动。图片结果仍不支持行过滤 |
| 基础文件元数据与 EXIF 方向 | ✅ | 解码时读取 `ImageDecoder::orientation`，在像素比较前调用 `DynamicImage::apply_orientation` 自动校正；结果页显示格式、解码色彩、位深、EXIF 方向与文件大小，方向非 1 时同时列出两侧（例如 `EXIF 方向 6（顺时针 90°，已自动应用）`）；CLI 的 text/Markdown/HTML/JSON 报告增加 `Left file metadata` / `Right file metadata` 与 EXIF 方向。截图 [image-metadata.png](screenshots/image-metadata.png)、[image-exif-orientation.png](screenshots/image-exif-orientation.png) |
| 亮度直方图 | ✅ | 结果页在图像预览下显示左右亮度直方图（256 桶；整数加权 `0.299R + 0.587G + 0.114B`），并显示每侧平均亮度；按可见像素数量归一化，仅作信息展示、不参与差异判定。截图 [image-histogram.png](screenshots/image-histogram.png) |
| 图片格式转换、裁剪/定位偏差 | ◐ | 定位偏差已支持：桌面 **图像** 输入卡可填手动“对齐偏移 X/Y”（`-2048..=2048`）或开启“自动对齐偏移”并设“搜索半径”（`0..=128`），右图按 `(ox, oy)` 相对左图平移后取画布并集（左图偏移 `max(0, ox), max(0, oy)`、右图偏移 `max(0, -ox), max(0, -oy)`），自动搜索最小化重叠区平均绝对误差且同分优先 0 偏移与更靠近 0 的偏移；结果页显示实际应用偏移并可点 **导出差异图…** 保存对齐后的差异叠加图 PNG（拒绝覆盖左右源图，保存对话框可取消）。CLI 对应 `--image-offset-x PX` / `--image-offset-y PX`、`--image-auto-align`、`--image-offset-search-radius PX`（开启自动则忽略手动偏移，搜索半径 0 时不移动）与 `--image-diff-out PATH`（导出对齐后的差异叠加图 PNG 并输出普通报告；拒绝写到左右源图路径，否则退出码 2；非重叠边距仍按单侧缺失像素计入差异）。核心 `ImageCompareOptions` 新增 `offset_x`/`offset_y`/`auto_align_offset`/`offset_search_radius`（serde 默认值兼容旧会话）及 `find_best_offset`。图片格式互转与任意矩形裁剪仍未做。截图 [image-offset-align.png](screenshots/image-offset-align.png) |
| 大图按需缩放/分块 | ◐ | 直接解码整图并显示；超大图内存与首次渲染开销未优化 |

### 5. 十六进制比较（`fcompare-core::hex`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 按字节对齐、16 字节一行显示 | ✅ | |
| Hex + ASCII 双栏 | ✅ | 按偏移分块显示；变更字节/范围内高亮 |
| 替换、插入、删除计数与 hunks | ✅ | 统计例如 `10 replaced · 17 inserted · 0 deleted · 2 hunks` |
| 过滤行、仅差异、上一处/下一处 | ✅ | 按分行后的块索引导航；标签有 left/right offset |
| 虚拟列表行自绘 | ✅ | 每行 canvas，仅画可见 |
| 二进制编辑/保存补丁 | — | 只读 |
| 文件末尾不足 16 字节的处理与不同步偏移的精细对齐 | ◐ | 对齐算法按块进行；复杂编辑脚本式对齐未实现 |

### 6. MP3 比较（`fcompare-core::mp3`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 校验 MPEG 帧头并遍历帧 | ✅ | MPEG-1/2/2.5、Layer I/II/III；非 MP3/损坏文件返回错误 |
| ID3v2 / ID3v1 标签读取 | ✅ | 解析 ID3v2.2/v2.3/v2.4 文本帧（UTF-8、UTF-16 BOM/LE/BE、ISO-8859-1，跳过 unsynchronisation）并支持 ID3v1 回退；同时记录 ID3v2 字节长度/ID3v1 存在；解析首个 APIC/PIC 封面元数据（类型、MIME、尺寸、字节数、CRC32、描述）；桌面端从原始封面字节解码并显示左右内嵌封面预览（[mp3-cover-preview.png](screenshots/mp3-cover-preview.png)），可通过结果页“导出封面…”经系统保存对话框导出原始图像字节，CLI 提供 `extract-cover <MP3> <OUTPUT> [--force]`（[mp3-cover-preview-export.png](screenshots/mp3-cover-preview-export.png)）；其余字段仍按元数据比较与报告 |
| 码率、采样率、声道、帧数、采样数、时长 | ✅ | 平均码率、首帧码率、CBR/ABR vs VBR、Xing/Info/VBRI 头声明帧数 |
| 音频内容波形/听感对照 | — | 不解码音频；只比较元数据与容器统计 |
| 标签差异（标题/歌手/专辑等）逐项比较 | ✅ | 比较 10 个字段：Title、Artist、Album、Album artist、Track、Disc、Year、Genre、Composer、Picture；不同字段进入 “What differs” 摘要并高亮属性行；缺失值显示 “—” |
| 批量/目录 MP3 对照 | — | 仅单对文件 |

### 7. ZIP 归档比较（`fcompare-core::archive` + `views::archive_view`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| 只读解析 ZIP 中央目录 | ✅ | EOCD、常见 ZIP64 大小/偏移字段、UTF-8 条目名；损坏或越界结构返回错误；不依赖 `zip` crate（flate2/crc32fast） |
| 条目路径匹配与比较 | ✅ | 按 forward-slash 路径配对；`identical / different / left only / right only`；比较 CRC32（含 encrypted 标记）与未压缩大小；目录对目录视为相同 |
| 隐式文件夹补全 | ✅ | 由文件路径推导缺少的中间目录条目（如 `onlydir/extra.txt` 补 `onlydir/`）；archive 自己的目录条目保持 `/` 结尾 |
| 条目数据读取与校验 | ✅ | core `read_archive_entry` 支持 Stored(0)/Deflate(8)，解密/未知方法返回错误，绝不落盘；结果页的 Preview left/right 调用它进行只读预览（先完整解压并校验 CRC32） |
| 桌面结果页 | ✅ | 8 个侧栏模式之一；Entry / Left size / Right size / Left CRC32 / Right CRC32 列；颜色与 `= ≠ ← →` 标记；过滤、仅差异、Previous/Next（真实窗口 `archive-smoke` 验证：5 vs 7 条目、3 identical / 1 different / 1 left only / 3 right only）；选中条目后底部显示 **Entry detail**（左右 unpacked/packed 大小、CRC32、方法） |
| 条目内容只读预览 | ✅ | 选中条目 → **Entry detail** → **Preview left** / **Preview right** → `Archive entry preview` 对话框；文本按 UTF-8/带 BOM 的 UTF-16 解码，二进制显示 16 字节 Hex dump；最多 64 KiB 并标注截断；目录、加密或未知压缩方法不提供预览。core `preview_archive_entry` / `preview_archive_bytes`，3 个新单测 |
| 单条目导出（Extract） | ✅ | 选中文件条目 → **Extract left…** / **Extract right…** → 系统保存对话框 → 完整解压并通过 CRC32 校验后写到选定路径；取消不写盘；桌面端和 CLI 均拒绝把源归档作为输出。CLI `fcompare extract <ARCHIVE> <ENTRY> <OUTPUT> [--force]`；core `extract_archive_entry` + 1 个测试（成功写出、损坏 CRC 不写文件、目录拒绝） |
| 整包导出（Extract all） | ✅ | 归档结果页顶部 **Extract all left…** / **Extract all right…** → 系统文件夹选择器 → 仅接受新目录或空目录；写入前先校验全部条目路径（拒绝绝对路径、盘符/冒号、`..`、空组件与尾随点/空格，防 Zip Slip），再逐条解压并校验 CRC32 后写入对应相对路径，隐式目录按需创建。非空目的目录被拒；失败条目不留半写文件，但已写条目不回滚。core `extract_archive_all` + 2 个新测试；CLI `fcompare extract-all <ARCHIVE> <OUTPUT_DIR>` |
| 报告与 CLI | ✅ | Text/Markdown/HTML/JSON；CLI `--mode archive` 与 `.zip` 自动识别；JSON 已 smoke（5 项 Differences、8 行详情、packed size） |
| 归档写入、7z/RAR、自解压、归档同步 | — | 不修改归档，不做归档同步；可把单条目或整包安全导出到指定路径/新的空文件夹，但仍不支持创建或修改归档、自解压以及 7z/RAR 等其他归档格式 |

### 8. 版本号比较（`fcompare-core::version`）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| SemVer 2.0.0 解析与优先级 | ✅ | 支持 `v` 前缀、缺省 patch；构建元数据不参与优先级 |
| 自然数字排序（file9 < file10） | ✅ | token 化字母/数字段 |
| 自动识别方案（Auto） | ✅ | 形似 SemVer 则 SemVer，否则 Natural |
| 归一体/标准化显示、token 列表、组件差异 | ✅ | 结果页展示 Normalized、Tokens、Component differences |
| 兼容性判断（同主版本） | ✅ | 结果页提示 same major version — SemVer compatible |
| 非版本字符串的错误提示 | ✅ | 返回错误并在输入区显示 |
| 多版本排序 / 排名（API + CLI + 桌面） | ✅ | `rank_versions` 返回排序条目（名次、原序号、输入、规范化文本、是否与上一项并列）及采用的方案；等值版本共享名次，下一名按竞争排名跳过（1、2、2、4），稳定排序保留并列项的输入顺序；空列表、空项和非法 SemVer 返回清晰错误。CLI：`fcompare-cli version-sort <VERSION>... [--version-scheme auto|semver|natural] [--json]`，支持词序在子命令前后的方案/JSON开关；text 或 JSON 输出，成功退出 0、用法/版本错误退出 2。桌面 Version 模式勾选“多版本批量排序（一次对列表中的多个版本排序）”即可输入多行或逗号分隔的版本列表并点击“开始排序”，结果页显示“名次 / 原序号 / 版本（输入） / 规范化 / 并列”与总数、层级、并列项和方案统计，可“切换为降序/升序”（并列组内部仍保持原输入顺序）、“复制排名”（TSV）和导出四种格式报告，并随会话持久化。参考：SemVer 输入 `v1.2.0 1.10.0 1.2.0 2.0.0-rc.1 1.2.0+build` 得名次 1、4、1、5、1；natural 输入 `item10 Item2 file1 FILE1 item2` 得 5、3、1、1、3 |
| 多列版本矩阵（逐项两两差异明细） | 部分 | 桌面支持单对版本逐段对照和任意长度版本列表的批量排序；列表排序视图聚焦优先级名次与规范化文本，不提供 N×N 两两组件差异矩阵 |

### 9. 三路合并（`fcompare-core::merge` + 桌面合并视图）

| 功能 | 状态 | 备注 |
| --- | --- | --- |
| Base / Left / Right 三路文本（粘贴或加载文件） | ✅ | 桌面三栏 `multiline` 输入 + Load file 按钮 |
| 自动合并非重叠修改 | ✅ | 使用 `similar` 3.3 merge；样例测试通过（1 conflict · 11 lines） |
| 冲突标准标记输出 | ✅ | `<<<<<<< LEFT` / `||||||| BASE` / `=======` / `>>>>>>> RIGHT` |
| 冲突/结果行数摘要、结果预览 | ✅ | 琥珀冲突标记；合并结果自绘显示 |
| 保存合并结果到文件 | ✅ | 原生文件保存对话框；CUA 实际填路径并保存后核对磁盘内容一致，`std::fs::write` 错误会显示 |
| CLI 三路文本合并 | ✅ | `fcompare merge <BASE> <LEFT> <RIGHT> [--output <PATH>] [--force]`：默认 stdout；干净合并退出 0、有冲突标记退出 1、读取/写入错误退出 2；`--output` 已存在默认拒绝、`--force` 覆盖并自动创建父目录；与桌面共用 diff3 冲突标记。`target\merge-cli-smoke` 实测干净/冲突/覆盖保护/缺失输入，stdout 与文件一致；新增 3 项 CLI 测试 |
| 手动逐冲突选择 Left/Right/Both/Base | ✅ | 每个冲突区展示 Left/Base/Right 摘要与四个选择按钮；支持 Clear choice / Reset choices、`n / m decided` 进度与无标记解析预览（`parse_conflicts` / `resolve_conflicts` 单测，真实窗口验证） |
| 手工编辑合并结果（含冲突标记） | ✅ | 结果区 **Edit result…** 打开 `merge-edit` 多行编辑器；实时显示行/字符/冲突标记计数与 modified，仍有标记时琥珀提醒但允许保存为字面文本；**Apply edits** 后预览切换为绿色 **Edited result**，可用 **Discard edits** 还原生成结果，并用 **Save edited…** 经原生保存对话框落盘。选择冲突、Reset choices、修改输入或重新 Merge 会清除手工覆盖；已用窗口实测保存字节一致，并由桌面单测 `merge_manual_result_wins_until_choices_or_inputs_change` 覆盖 |
| 两路合并、撤销/重做 | — | 未做（手工结果编辑不等于重新合并） |
| 与文件树/目录合并集成 | — | 仅文本三路 |

### 10. 桌面端体验

| 能力 | 状态 | 备注 |
| --- | --- | --- |
| 8 个比较模式的左侧导航 + 三路合并工具 | ✅ | 切换模式保留上次路径/选项；`Edit inputs` / `Hide inputs` 展开/收起 |
| Beyond Compare 式全宽双栏结果工作区 | ✅ | 比较成功后自动收起导航；顶部并排 LEFT/RIGHT 路径条（版本模式显示两侧版本号），紧凑摘要条与操作条，下方两栏用满窗口宽度；`Tools` 可随时展开/收起导航，三路合并进入时自动收起 |
| 输入路径或 Browse 选文件/文件夹 | ✅ | 原生 `FileDialog`；另一侧已有路径时，选择后自动比较 |
| 拖放：两个文件自动载入并比较；单个填左侧 | ✅ | 使用 `ui.dropped_files()` |
| 交换左右 | ✅ | 结果页/输入区均可 Swap；会重新比较并清掉选中行/过滤 |
| 会话持久化 | ✅ | `%APPDATA%\fcompare\`（可用 `FCOMPARE_CONFIG_DIR` 覆盖）里的 `session.json`、`recent.json`、`prefs.json`：保存模式、路径、文本/表格/图片/目录选项、版本方案、显示过滤状态、最近文件与主题偏好。重启后恢复 |
| 最近文件按钮 | ✅ | 最多 3 个显示在输入区（内部上限以 session.rs 为准），点击恢复模式和两侧路径并比较；目录的最近项在后续截图中可能不显示文件路径（按 `file_name` 取到的是目录名） |
| 主题 System / Light / Dark | ✅ | 顶栏切换、立即应用并保存；截图验证亮/暗 |
| 报告：格式选择、实时预览、保存 | ✅ | Text / Markdown / HTML / JSON；预览是纯文本/HTML 源；保存用原生 Save 文件对话框 |
| 文件夹单向同步预览、确认与 Undo | ✅ | 仅目录结果页且开启 Recursive 时可用：Sync preview… → 方向下拉 → 预览计划与警告 → 默认勾选安全快照 → 勾选确认 → Apply sync → 成功/错误摘要与快照路径 → Refresh comparison（IDENTICAL）→ 重新打开 Sync preview 仍可 Undo last sync → 刷新回到同步前差异。真实窗口已用临时目录对验证同步后左右文件哈希一致，撤销后目标目录 4 个文件 SHA-256 指纹与同步前完全一致（内容恢复；修改时间等元数据不保证） |
| 文件夹双向智能同步、安全快照与双侧 Undo | ✅ | 真实窗口：8 entries（3 different、2 left only、3 right only）→ 方向选择 Left ↔ Right (newer wins, fill missing) → 预览 3 copy · 2 create folder · 2 overwrite · 0 delete · 57 B，琥珀警告 tie.txt → 勾选确认 → Apply sync 摘要 3 copied / 2 overwritten / 2 folders created / 0 deleted / 57 B written、11 entries snapshots、备份根目录与 Undo last sync 按钮完整可见（修复了先前底部溢出）→ 磁盘核对较新方向/缺失补齐且 tie.txt 未改、仅剩 1 个 different → Undo last sync 后两个目录所有文件 SHA-256 与 before.txt 完全一致、8 entries 原差异恢复；core 测试合计 102 项（总 104） |
| 文本 hunk 预览、确认、写回与 Undo | ✅ | 文本结果中选中差异行后出现 **Hunk n of N** 操作条（差异数/仅左/仅右统计）；**Apply to right →** / **← Apply to left** 打开完整结果预览，**Write hunk** 写目标文件前自动把原字节备份到 `config_dir()/backups/text-backup-<timestamp>/<filename>`；写后自动重比较并给出绿色确认条、**Safety copy** 路径与 **Undo write** 按钮；**F5 / Re-compare 后仍可撤销**，Undo 恢复原字节并重新比较；**Cancel** 不写盘；有损解码/被 Ignore blank lines 省略的视图拒绝写回。同一文本会话的 hunk、全文、单行和补丁写入共享一个有序 Undo 栈（按钮显示 `Undo write (N)`）；切换工具、载入保存会话、交换输入或重启后栈清空，旧快照不自动清理 |
| 文本全文编辑、确认与 Undo write | ✅ | 文本结果页 **Edit full text:** 行提供 **Edit left…** / **Edit right…**，打开等宽多行文本框编辑完整文件；底栏实时显示 `UTF-8 · 5 lines · 38 characters · modified` 等状态；未改动时 **Save text** 禁用，**Cancel** 不写盘。保存时按编辑框全文重写目标、保持原编码/BOM，写前自动备份到 `config_dir()/backups/text-backup-<timestamp>/<filename>`，写后自动重比较并显示确认条、**Safety copy** 路径与 **Undo write**；F5 后仍可撤销，Undo 按原字节恢复并重新比较。真实窗口已验证：UIA 填入 `epsilon EDITED` → 保存（目标 38 字节）→ Undo（恢复 32 字节，SHA-256 与备份一致）→ 再次打开并 Cancel（磁盘哈希不变） |
| 文本统一 diff 严格应用、预览与 Undo | ✅ | 核心 `apply_unified_patch` 新增 9 项测试：上下文/行数不匹配与 header-only 均拒绝，支持多 hunk、无尾换行标记与 CRLF/LF。桌面 **Apply patch…** 在真实窗口验证：导出 patch → 系统打开对话框 → 预览 `1 hunk · +2 added · -2 removed · 3 context lines · left text` → Cancel 不写盘 → **Write patched file** 后两侧 IDENTICAL、显示原字节安全副本与 **Undo write** → Undo 恢复；Swap 后同一 patch 自动改为目标 right text 并同样可应用/撤销，撤销后左右哈希恢复原值；CLI `patch` 的 stdout 校验输出、`--output`/`--force` 守卫、`--in-place` 原字节安全副本，以及不匹配时退出码 2 且目标哈希不变，也均实测通过 |
| MP3 ID3 标签字段级比较 | ✅ | 核心解析 ID3v2.2/v2.3/v2.4 文本帧并支持 ID3v1 回退，比较 Title / Artist / Album / Album artist / Track / Disc / Year / Genre / Composer 共 9 个字段；真实窗口用 `id3-smoke` 夹具（两文件原始音频头相同）验证 4 项差异：Title（Featherlight vs Featherlight (Live)）、Album（Light Works vs Night Works）、Track（1 vs 2）、Composer（Ada Lovelace vs —），摘要与属性行同步显示；Text / Markdown / HTML / JSON 报告包含相同 ID3 字段行（report integration test 覆盖）。新增 5 项核心测试，合计 102 项 core 测试（总 104） |
| 同步恢复点（Restore points，历史快照选择性恢复） | ✅ | 每次带快照的同步在快照目录旁写入 `.fcompare-backup.json` 元数据；文件夹结果页 **Restore points…** 列出可读取记录（最新在前），选中后显示目标目录与快照路径；只有选中并勾选确认后 **Restore snapshot** 才可用，恢复该目标目录并自动重新比较，快照仍在列表中可重复使用；无元数据的旧快照不列出。新增 3 项 core 测试覆盖持久列表/重启后恢复、双向同组快照排序、损坏元数据被忽略。真实窗口重启后验证：恢复 `twoway-smoke\right` 到快照（6 entries），结果由 5 identical 回到 8 entries（3 different、2 left only、3 right only）。`cargo test --workspace` 共 **120** 项通过（core 118 + desktop 2；配对组恢复后为 121） |
| 恢复点配对组恢复（Restore points · paired snapshots） | ✅ | 新增 `restore_sync_backup_group(records, group)`：把同一次双向同步共享 `group` 的快照一起恢复（内部调用 `restore_sync_backups` 汇总条目数）；无匹配记录返回错误。新 core 测试验证同组两侧文件树指纹回到同步前、快照仍保留、恢复可重复、空组拒绝。真实窗口：3 条恢复点中选中双向组 `Restore point 01` → 出现 **Also restore the other folder from this sync (paired snapshot).** → 勾选后警告/确认文案切换为 both target folders → 确认后提示 “Restored 11 entries across 2 snapshots from this sync.”，比较回到 8 entries（3 different、2 left only、3 right only），左右哈希指纹均与同步前基线一致；之后另选 `Restore point 02` 不勾选配对项，仍单侧恢复右侧（Restored 6 entries to …right）。`cargo test --workspace` 共 **121** 项通过（core 119 + desktop 2），clippy/fmt 通过 |
| 恢复点保留/清理（Retention / Prune，显式确认） | ✅ | **Restore points…** 对话框新增 **Retention** 选择器：Keep 1/5/10/20 newest sync sets（默认 5）。`sync_backup_prune_candidates` 只挑出超出保留数量的旧同步集合（按 `group` 整组，双向配对快照不会被拆开）；`prune_sync_backups` 校验候选都位于备份根内且不是符号链接，先删快照目录再删 sidecar，并报告删除了几组/几条、保留了几组/几条；无 sidecar 的旧快照、坏 manifest 与非托管文件保持不动。UI 显示将清理的快照数与旧同步集合数，永久删除复选框未勾选时 **Delete old snapshots** 禁用，Cancel prune 不执行；确认后重载记录并显示 `Pruned 1 old snapshot(s) from 1 sync set(s). Kept 2 snapshot(s) in 1 sync set(s).`。新增 2 项 core 测试（4 次双向同步共 8 条/4 组，保留 2 组时只删最旧 4 条且剩余组仍可恢复；keep=0 只清理托管记录，未托管目录/坏 manifest/说明文件保留，备份根不存在报错）；`cargo test --workspace` 当时共 **123** 项通过（core 121 + desktop 2；随后命名会话库新增 3 项，当前总计 126），clippy/fmt 通过。真实窗口与磁盘验证：3 条/2 组→ Keep 1 newest sync set → `Prune 1 old snapshot(s)…` → 确认 → 变为 2 条/1 组，旧 `sync-backup-1797660124637` 目录与 sidecar 消失，最新配对 `sync-backup-1797660683268`/`-3272` 保留且配对恢复复选框仍可用；截图 [restore-points-retention.png](screenshots/restore-points-retention.png) |
| 命名保存的比较会话（Saved sessions） | ✅ | 顶栏 **Sessions…** 打开 **Saved sessions** 对话框，可把当前模式、左右路径、全部引擎选项与 Version 左右值命名保存到 `%APPDATA%\fcompare\sessions.json`；**Save current** 新建、同名（忽略大小写和多余空白）显示 **Update saved** 覆盖并置顶、**Load session** 恢复整套设置并自动重新比较、**Delete saved session…** 需二次确认，只删保存的设置。列表项带模式名与选中详情。核心 `SessionLibrary` / `SavedSession`（`session.rs`）校验非空且 ≤80 字符、拒绝未来版本文件、规范化名称、round-trip JSON；新增 3 项 core 测试。真实窗口验证：Folder 夹具保存 → 改 Text 路径并勾 **Ignore case** 后同名更新 → Folder 下加载成功切回 Text 且 **Ignore case** 仍为 true（比较为 5 equal IDENTICAL）→ 删除先 Cancel 再确认回到空列表；另存 `After restart` 后重启仍从磁盘读出。`cargo test --workspace` 共 **126** 项通过（core 124 + desktop 2），clippy/fmt 通过；截图 [saved-sessions.png](screenshots/saved-sessions.png) |
| 同步目标根安全校验（包含关系 / 链接逃逸预检） | ✅ | `validate_sync_plan_targets(plan, roots)` 在快照与写入前检查：左右比较根必须已存在、是目录、互不重复且互不包含；计划中的每个目标必须严格位于实际写入的根目录内；已存在的符号链接/junction 按真实位置解析后再比较。桌面 `apply_folder_sync` 对实际比较根与实际写入根各校验一次，**关闭安全快照时同样执行**；失败返回 `Sync was not applied: ...` 并显示 “Sync finished with errors.”。新增 2 项 core 测试：嵌套同步根被拒绝且左右指纹不变、无快照/无写入；计划越出声明根被拒绝且无快照/无写入。真实窗口：`guard-smoke` 的 outer 对 outer\inner（4 entries：3 left only、1 right only）→ 预览 `2 copy · 1 create folder · 0 overwrite · 1 delete · 6 B` → 勾选确认 Apply sync（快照开/关各一次）均显示 `sync target folders must not overlap`，备份根条目数 15→15，未创建 `inner\inner`，`old.txt` 仍为 `old`；截图 [sync-overlap-guard.png](screenshots/sync-overlap-guard.png)。`cargo test --workspace` 共 **128** 项通过（core 126 + desktop 2），fmt/clippy 通过 |
| 表格比较列语义与 CLI 表格选项 | ✅ | 修复 `compare_columns` 仅影响 changed_columns 高亮、却不影响相等判定的缺口：表头循环、无键 `join_key` 对齐键、键控 equal 与 changed_columns 均改用验证/去重后的所选列；越界列号返回错误。新增 4 core table 测试，`cargo test -p fcompare-core table::tests` 共 13 项通过。CLI 新增 `--compare-columns 0,1` 与 `--keep-empty-rows`（3 项 CLI 测试）。真实 CLI：默认 exit 1；`--compare-columns 0,1` exit 0（IDENTICAL，Rows 2）；再加 `--keep-empty-rows` exit 1（Rows 3，左侧空记录）；越界列 99 exit 2（`compare column index 99 is out of range for a table with 3 column(s)`）；非法列 `abc` exit 2（`invalid column "abc" for --compare-columns`）。`cargo test --workspace` 共 **135 项通过**（core 130 + CLI 3 + desktop 2），fmt/clippy 通过；真实窗口桌面 Table 设置 Compare columns `1,2` 得到 `IDENTICAL`（2 equal，score 差异被正确忽略） |
| 可选同内容重命名检测与单向重命名同步 | ✅ | 文件夹勾选 **Detect renames (same content)** 或 CLI `--detect-renames`：`FolderOptions.detect_renames` 默认 false；只对两侧各仅一侧存在的普通文件按大小 + 64KB 分块逐字节比较，贪心按顺序配对、右项最多用一次，`relative_path` 变为 `旧 → 新`，kind `Renamed`、marker `↪`，统计和报告中新增 `renamed`。真实窗口：`rename-smoke` 默认 4 entries（2 left only、2 right only）；开启后 3 entries（1 left only、1 right only、1 renamed），蓝色 `↪ old-name.txt → new-name.txt`。 |
| 单向 LTR/RTL 实际重命名同步 | ✅ | 检测开关开启时，单向计划把每个 Renamed 文件对合成为 `SyncActionKind::Rename`（source=新名、target=旧名，字节不变的 rename），计划统计单独显示 rename；真实窗口计划 `1 copy · 0 create folder · 0 overwrite · 1 rename · 1 delete · 10 B to write`，预览列出 `Rename file new-name.txt → old-name.txt`、`Copy file only-left.txt`、`delete file only-right.txt`；勾选确认后 **Apply sync** 成功显示 `1 copied, 0 overwritten, 1 renamed, 0 folders created, 1 files and 0 folders deleted, 10 B written.`，**Refresh comparison** 后为 2 identical（`old-name.txt`、`only-left.txt`），**Undo last sync** 后恢复 3 条差异。双向仍保留 `renamed_differences` 人工审阅；重命名目标冲突时报错且不覆盖，嵌套文件重命名发生在清理空目录前。新增 4 项 core 测试并调整既有测试；`cargo test --workspace` **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过；截图 [rename-detection.png](screenshots/rename-detection.png) 与 [rename-sync.png](screenshots/rename-sync.png) |
| 剪贴板复制（路径 / 差异行 / 报告 / 合并结果） | ◐ | 结果页顶部 **Copy paths** 写入左右两侧路径（版本模式为版本号，各占一行）；报告对话框 **Copy report** 按当前 Text / Markdown / HTML / JSON 选择复制完整预览；文本结果选中差异 hunk 后 **Copy left line** / **Copy right line** 复制该侧行文本（缺侧禁用）；三路合并 **Copy result** 复制当前预览全文（未解决冲突时含标准标记）。均调用 CPUI 原生 `ui.copy_text` 并显示 toast。真实窗口用 PowerShell `Get-Clipboard -Raw` 核对：左侧行 `beta`、右侧行 `BETA`、两行路径、519 字符 Markdown 报告、160 字符含冲突标记的合并结果均一致。尚未对任意表格/归档单元格或非结果区域提供自由划选复制。现已补充：表格结果选中记录后，**Record detail** 右侧有 **Copy left row** / **Copy right row**，复制该侧记录为单行 TSV（按列顺序；字段含制表符、换行、引号时 RFC 4180 风格双引号包裹，内部引号加倍）；详见文末 2026-12-19 表格行复制补记。状态仍为 ◐（归档等其它视图与自由划选仍未做） |
| 错误展示 | ✅ | 比较错误（文件不存在、解析失败等）显示在输入卡片与结果区域的错误条 |
| 键盘焦点/全键盘操作 | ◐ | F5、Ctrl+R 可用；**Ctrl+F** 聚焦当前结果的 **Filter rows…** 筛选框，输入即时过滤，**Esc** 清空非空筛选并释放焦点（空筛选时仅退出输入框），聚焦期间方向键不移动结果行；文本 / 文件夹 / 表格 / 十六进制 / 归档结果中 **F8** 选下一个差异、**Shift+F8** 选上一个差异，复用 Previous / Next 的可见差异映射、过滤与循环逻辑，打开对话框时不触发（文件夹 rename 3 条差异用行背景色验证 0→1→2→0；表格验证 L2↔R2 → L4↔R4 及反向与首条回绕；十六进制验证两个 hunk 的前后跳转并截图）；Tab 可聚焦标准控件；自绘行点选可用；**↑ / ↓** 在当前筛选后的可见行间逐行上 / 下移动（不跳过相同行，到首尾停住不循环；筛选输入框接收方向键时不抢占）；**Home / End** 跳到可见行首 / 尾，**PageUp / PageDown** 每次移动 10 个可见行并在首尾截断（详见文末 Round47 补记）；但其余全键盘操作仍未实现 |
| 高 DPI / 窗口缩放 / 最小宽度 1000 | ◐ | 在 1322×892 桌面截图验证；未系统测试所有缩放与超长路径 |
| 多窗口/多标签对照 | — | 单窗口单工作区 |
| 国际化界面 | ◐ | 主界面菜单、顶栏、模式名称、输入表单与提示、文本结果工具条/差异块与摘要、文件夹/归档列标题、五视图筛选按钮与空状态、表格/图像/十六进制/MP3/版本明细面板与三方合并工作区均已中文化；高级对话框（app.rs）与部分 core 消息仍英文，无语言切换器；README 与研究文档中文 |

### 11. CLI 与报告

| 能力 | 状态 | 备注 |
| --- | --- | --- |
| 8 种模式 + `auto` | ✅ | `--mode auto|text|folder|archive|table|image|hex|mp3|version`；`.zip` 输入可自动识别 |
| 退出码 0 相同或干净合并 / 1 有差异或冲突 / 2 错误或用法错误 | ✅ | `--help` 明确说明；`merge` 退出 0=clean、1=conflict markers、2=error，其他模式失败为 2；具体触发路径经 CLI 参数解析 |
| `--json` 结构化报告 | ✅ | stdout 输出 JSON；表格模式已验证 |
| `--report <path>` + 自动格式推断 | ✅ | 文本/Markdown/HTML/JSON；`--report-format` 可强制 |
| 文本 unified diff 到 stdout | ✅ | 手工 smoke：文本模式 stdout 输出标准 diff 头与 hunks；报告文件中含完整内容 |
| 文本 unified diff 导出到文件 | ✅ | CLI `--patch-out <PATH>`（172 字节输出与 stdout 完全一致；非文本模式退出码 2、不创建文件）；桌面 **Save patch…** 原生保存对话框 → 确认条 + 文件与 CLI 逐字节一致；取消保存无错误 |
| 归档单条目导出 | ✅ | CLI `fcompare extract <ARCHIVE> <ENTRY> <OUTPUT> [--force]`；实测成功写出、已存在拒绝、`--force` 覆盖、目录/缺失/源归档守卫；目标字节与 GUI 提取及归档校验一致 |
| 归档整包导出 | ✅ | CLI `fcompare extract-all <ARCHIVE> <OUTPUT_DIR>`；实测 left.zip 写出 4 files / 1 folder / 57 B，right.zip 写出 5 files / 2 folders / 67 B；非空目录退出码 2；core 路径穿越守卫与新增 2 个测试通过；GUI 经真实文件夹选择器导出到空目录，4 个文件及 `sub` 目录的 SHA-256 与归档内容一致 |
| 各模式专有参数 | ✅ | 见 CLI `--help`；folder quick/no-recursive/include-hidden/include/exclude；table key-columns/delimiter/no-header/compare-columns/keep-empty-rows；image tolerance/ignore-alpha；version scheme |
| 与桌面端共用同名 exe | ⚠ | Cargo 同时构建两个名为 `fcompare.exe` 的 bin 到同一 target；同时运行桌面与编译 CLI 会文件占用（见 README 运行命令说明）。发布目录会分别命名 |
| 符号链接越界 / 包含关系防护（同步预检） | ✅ | 目录同步在快照和写入前拒绝重复/嵌套根、解析到根外的既有符号链接目标与越界计划目标；ZIP 提取防 Zip Slip。CLI 的只读比较与显式 `--apply` / `--in-place` / 提取写入都走同一套核心校验与目标边界守卫；不提供一般性的全局超级用户安全策略 |

## 三、与 Beyond Compare 的主要差距（后续路线）

按对用户价值排序：

1. **文件夹同步进阶**：0.1.0 已完成显式确认的单向镜像（复制/覆盖/删除、方向切换、计划预览、先写后删）、双向智能同步（Left ↔ Right：较新覆盖、缺失补齐、不删除；相等/未知时间留人工审阅并列出）、每次执行的整目录安全快照 + Undo（单向一份、双向左右各一份；刷新后仍可撤销；快照不可用或位于目标内时拒绝写入），以及基于 `.fcompare-backup.json` 元数据的 **Restore points** 历史恢复点（持久列出安全快照，默认选择并恢复单个目标文件夹，双向快照可勾选配对恢复同组两侧）。已加入 Restore points 的显式保留策略选择器、整组安全清理与确认（默认保留 5 组）；同步目标根包含关系与越界计划预检也已完成（见验证表）。同内容重命名检测已扩展为单向 LTR/RTL 的实际重命名动作并受确认、快照/Undo 保护；双向仍保留人工审阅。CLI `fcompare sync` 已接入同一三向计划、预检与安全快照核心（默认 dry-run，`--apply` 显式写入），并新增 `fcompare backups` 与 `fcompare restore` 在命令行查看/恢复托管快照（默认 dry-run，组选择恢复整组含双向两侧）。下一步是自动/定时后台清理、双向重命名同步、三向目录合并与持久规则。
2. **文本编辑与补丁**：逐 hunk 预览/写回（写前自动安全快照 + 同会话 Undo write）、左右全文自由编辑、三路合并逐冲突解决与合并结果手工编辑已完成；统一 diff 严格应用（核心约束校验 + 桌面自动选侧/完整预览/确认写回/原字节安全副本与 Undo，以及 CLI `patch` 的 stdout 预览、`--output`、`--force`、`--in-place` 安全副本，1 个 hunk 左右互换及拒绝场景均已验证）也已完成；CLI 三路合并 `merge` 已补齐（stdout 或 `--output`/`--force`，冲突退出码 1）；差异行单行编辑已完成（写后自动重算）；下一步是字内就地编辑与合并结果编辑后重算。跨重启的文本恢复点已完成（带 sidecar 元数据的文本备份可从 **Text restore points…** 选择性恢复，见验证表）。全文编辑当前限制：按编辑框换行写回整文件（不再保留原混合 EOL）；同一文本会话可多步撤销并可重做当前分支的文本写入，但切换工具、载入保存会话或重启后栈清空，之后可用 **Text restore points…** 恢复带元数据的备份，旧版无元数据的备份仍需手动取回。
3. **规则系统与格式**：本地命名会话库已完成（可命名保存/覆盖并载回一整套比较模式、路径与选项）；下一步是规则模板、按文件类型配置语法高亮/忽略规则与重要性分级。
4. **归档进阶 / 云 / 版本控制 / 注册表 / 剪贴板**：0.1.0 已完成只读 ZIP 归档比较（中央目录、路径、CRC32/大小、隐式目录、桌面/CLI/报告）以及单条目内容只读预览（文本 / Hex dump、64 KiB 上限、CRC 校验）、单条目导出（桌面 Extract + CLI `extract`，CRC 后写出，可强制覆盖但拒绝源归档）与整包安全导出（桌面 **Extract all left…/right…** + CLI `extract-all`，仅新/空目录、先校验条目路径并防 Zip Slip、逐条 CRC32 校验，可处理嵌套目录；失败条目不留半写文件，已写条目不回滚）；下一步是归档写入/同步、7z/RAR 等其他格式，以及云、版本控制、注册表、剪贴板等其他比较来源。
5. **表格高级能力**：自动按表头名称对齐列、手动列名映射、显式忽略列（列掩码）、数字容差、日期时间解析；XLSX 只读读取与单工作簿工作表选择（默认首张，可按名称或 1-based 位置选择）、JSON/JSONL 只读表格映射（列名排序并集、缺失/null 空单元格、嵌套值紧凑 JSON；`target\json-table-smoke` 桌面/CLI 实测）、数值单元格绝对容差并可按比较列选择启用范围（桌面/CLI 实测）已接入；已支持每列独立绝对/相对阈值覆盖、可选 ISO 日期时间按 UTC 比较与 XLSX 日期样式序列识别；仍未做跨工作簿多表同时对照、公式求值、`.xls`、SQL 数据源、JSON 语法树/数组结构差异与输出写回。
6. **图片/MP3 高级能力**：图片缩放定位、基础元数据、EXIF 方向自动校正与亮度直方图已完成；ID3v2 非文本帧 / APIC 封面图（已解析首个 APIC/PIC 的元数据摘要并参与差异/报告，桌面端现已把原始封面字节解码为左右预览，并可通过“导出封面…”或 CLI `extract-cover` 导出原始图像字节；仍只显示/导出首个封面，其余非文本帧尚未解析）。
7. **平台打包**：当前 Windows 验证；跨平台二进制、安装包、图标版本信息与代码签名尚未处理。
8. **自动化 UI 测试**：使用 `cpui-test` 对所有视图增加布局/交互回归；补充高 DPI、大文件性能基准与无障碍完整度测试。

## 四、结论

fcompare 0.1.0 已经是一个架构清晰、可运行的 **Beyond Compare 风格轻量替代品 MVP**：核心引擎独立可测，桌面与 CLI 共用同一个 core，品牌与 fhdc/fadb 系列一致，UI 已用真实 Windows 窗口逐模式验证（含只读 ZIP 归档、归档条目详情、内容预览、单条目导出与整包安全导出，以及 MP3 ID3 标签字段级对照、内嵌封面预览与导出），并具备可确认、可快照撤销并可从 **Restore points** 选择性恢复历史快照的单向与双向智能文件夹同步、逐冲突三路合并解决及合并结果手工编辑（桌面 + CLI）、带写前自动快照、Undo 与 Redo 的文本逐 hunk 写回、全文编辑、差异行单行编辑及跨重启文本恢复点、本地命名会话库，以及桌面/CLI 统一 diff 生成、导出与严格应用，图片预览 50%–200% 缩放、Fit 与平移、EXIF 方向自动校正、亮度直方图及基础文件元数据显示；结果页的路径、报告、差异行、合并结果与表格记录行可复制到系统剪贴板；文本比较另支持自定义整行通配/正则忽略模式；文件夹/同步支持 glob 包含过滤（桌面 Include globs / CLI `--include`）；表格模式可只读读取 `.xlsx` 并按名称或 1-based 位置选择工作表、把 `.json` / `.jsonl` / `.ndjson` 只读映射为表格对照，并支持比较列的数值绝对/相对容差、按比较列选择容差范围及每列独立阈值覆盖；主界面菜单/顶栏中文化并提供 Beyond Compare 风格的全部/差别/相同/上下文/次要视图筛选；CLI 新增 `fcompare sync`（默认 dry-run，`--apply` 写入并创建安全快照，退出码 0/1/2）及 `fcompare backups` / `fcompare restore` 与 `fcompare text-backups` / `fcompare text-restore` / `fcompare text-prune`（命令行查看、恢复托管快照/文本恢复点与保留清理，默认 dry-run），测试共 **219 项通过**（core 181 + CLI 27 + desktop 11）。但“拥有 Beyond Compare 所有功能”仍是长期目标，而非当前事实；本文件最后更新于 2026-12-21。

**2026-12-19 补记 — 自定义忽略行通配已实测**：`target\ignore-pattern-smoke` 夹具在桌面文本输入卡填 `Timestamp:*, *generated*` 得到 `IDENTICAL · 4 lines left · 4 right · 2 equal · 2 left / 2 right lines ignored by patterns`（[ignore-line-patterns.png](screenshots/ignore-line-patterns.png)）；只保留 `*generated*` 时为 `1 changed / 2 equal / 1 left / 1 right ignored`，选中差异行点 **Apply to right →** 被拒绝并显示 `Hunk transfer is unavailable while Ignore line patterns omits lines. Clear those patterns and compare again.`，无文件写入。CLI `--ignore-line-pattern` 重复两次得到 exit 0 / IDENTICAL / 2 equal / 左右各 2 行 ignored；不带规则为 exit 1 / 3 equal / 1 changed。新增 2 项 core 测试，`cargo test --workspace` **143 项通过**（core 134 + CLI 6 + desktop 3），fmt/clippy 通过。仍未实现真正的按类型规则系统、字内就地编辑等后续路线。

**2026-12-19 补记 — 可选同内容重命名检测与单向重命名同步已实测**：`rename-smoke` 默认比较 4 entries（2 left only、2 right only），勾选 **Detect renames (same content)** 后 3 entries（1 left only、1 right only、1 renamed），显示 `↪ old-name.txt → new-name.txt`；单向 Sync preview 进一步生成 `1 copy · 0 create folder · 0 overwrite · 1 rename · 1 delete · 10 B to write`，列出 `Rename file new-name.txt → old-name.txt`；确认 Apply sync 后为 2 identical，Undo 后回到 3 条差异；双向仍保留 `renamed_differences` 人工审阅且不自动改名。新增 4 项 core 测试，`cargo test --workspace` **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。截图 [rename-detection.png](screenshots/rename-detection.png) 与 [rename-sync.png](screenshots/rename-sync.png)。

**2026-12-19 补记 — 键盘差异导航**：文件夹结果（`rename-smoke` 的 3 条差异）中连续按 **F8**，行背景采样确认选中按 0→1→2→0 循环；**Shift+F8** 反向回退到上一条，Previous / Next 按钮现带快捷键 tooltip。这一轮先只在文本 / 文件夹 / 归档结果中生效，并复用原 `navigate` 逻辑；后续已扩展到表格与十六进制（见下方补记）。对话框打开时清除请求。`cargo test --workspace` **149 项通过**，clippy/fmt 通过。

**2026-12-19 补记 — 表格与十六进制的 F8 / Shift+F8**：`handle_shortcuts` 现在也接受 `Results::Table` 与 `Results::Hex`，复用各视图已有的筛选映射与 `navigate` 循环。真实窗口在 `target\smoke\table-left.csv` / `table-right.csv`（2 条 changed）验证：无选中时 F8 选 L2↔R2，下一次 F8 选 L4↔R4，Shift+F8 回退到 L2↔R2，再按从首条回绕到 L4↔R4；Record detail 面板随之切换。`hex-left.bin` / `hex-right.bin`（2 hunks）：F8 选中 offset 8 的 hunk，再到 offset 34 / 52 的 hunk，第三次回绕到 offset 8；Shift+F8 反向回退。截图 [keyboard-hex.png](screenshots/keyboard-hex.png)。无新增自动化测试，仍为 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。

**2026-12-19 补记 — 文本 Redo write 已实测**：`text-transfer` 夹具中把左侧第 2 行改为 `beta redo` 并保存 → **Undo write** 恢复原 32 字节 → 出现 **Redo write** → 按 F5 后确认条仍显示 `The last undone text write can be redone.` 与 Redo 按钮 → 点击后消息为 `Redid the last text write. Re-applied F:\rust\fcompare\target\text-transfer\left.txt.`，文件重新为 `beta redo`，**Undo write** 按钮恢复。另一次 Undo 后修改第 5 行并保存，确认新写入清空 Redo 分支，再 Undo 恢复基线字节。测试仍为 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。截图 [text-redo.png](screenshots/text-redo.png)。该栈同会话内存保存，重启后清空；备份目录仍留盘。

**2026-12-19 补记 — 图片预览缩放已实测**：图片结果页在统计卡片与预览之间增加 **Image zoom** 工具条（− / 百分比 / + / Fit）。`target\smoke\image-left.png` / `image-right.png` 360×220：100% → 125% → 156% → 200%（达到上限），Fit 回到 100% 且 Fit 隐藏；− 依次 80% / 64% / 51% / 50%，到达下限后 − 隐藏；按 F5 重新比较恢复 100%。缩放期间差异统计保持 8972 像素 / 11.328% / MAE 11.036。该轮无新增自动化测试，仍为 **149 项通过**，fmt/clippy 通过；截图 [image-zoom.png](screenshots/image-zoom.png)。后续已补拖动平移、滚轮滚动与方向按钮（见文末补记）；滚轮缩放与逐像素坐标联动仍未做。
**2026-12-19 补记 — 图片放大后的平移已实测**：在 `target\smoke\image-left.png` / `image-right.png` 上缩放到 200% 后，左图视口为 620×378 并出现水平/垂直滚动条；点击 **Pan →** 视图水平滚动（右侧蓝色块进入视口），点击 **Pan ↓** 视图垂直滚动；左、右与差异叠加三图同步。点击 **Fit** 回到 100% 且滚动复位到左上角、Pan 按钮隐藏。滚轮滚动已验证；拖动通过 pointer delta 修改同一滚动偏移，但 CUA 的 window-message 输入不能保持按住状态，所以拖动手势未做端到端自动化验证。截图 [image-pan.png](screenshots/image-pan.png)。该轮无新增自动化测试，仍为 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。未做滚轮缩放、逐像素坐标联动或大图分块解码。

**2026-12-19 补记 — Excel `.xlsx` 首张工作表已接入 Table**：新增轻依赖 `roxmltree` 读取器，将 ZIP 内的 workbook/关系/sharedStrings/首个 worksheet 解析成行×列字符串网格（支持共享字符串、内联字符串、布尔、数值、公式缓存值，缺失单元格补空），再复用 `compare_delimited` 的表头/键列/比较列逻辑；`compare_table_files` 在任一侧为 `.xlsx` 时要求两侧都是 `.xlsx`，CLI `auto` 按扩展名选 Table。`target\xlsx-smoke` 两本工作簿（4 行，第 3 行 score 85→88，第 5 列内联 owner）在桌面验证：默认 `DIFFERENCES · 5 columns · 4 left records · 4 right records · 1 changed · 0 deleted · 0 inserted · 2 equal`，`score: 85 → 88`（[xlsx-compare.png](screenshots/xlsx-compare.png)）；Compare columns `1,2` → `IDENTICAL`。CLI 默认 exit 1 / Rows 3 / Changed rows 1；`--compare-columns 0,1` exit 0 / Identical；xlsx+csv 混用 exit 2（`XLSX comparison requires both inputs to be .xlsx files`）。新增 3 项 core XLSX 测试；`cargo test --workspace` **152 项通过**（core 143 + CLI 6 + desktop 3），fmt/clippy 通过。限制：仅第一张工作表、只读、不解析样式与日期序列格式，未做 `.xls`/JSON/SQL/多表选择/公式求值。

**2026-12-19 补记 — XLSX 工作表选择与错误提示**：`TableCompareOptions.xlsx_sheet` 与桌面 **XLSX worksheet** / CLI `--xlsx-sheet` 已接入；空=第一张、非数字按名称不区分大小写、数字为从 1 开始的位置，未知/越界位置列出可用工作表；xlsx 与 csv 混用或对 csv 传 `--xlsx-sheet` 有明确错误。比较失败时 `workspace()` 现在显示 `FCompareApp.error` 的玫红背景错误条（此前 error 只设置未显示）。`target\xlsx-sheets-smoke`（Summary 相同、Data 的 score 85→88、Notes 相同）：桌面默认 Summary IDENTICAL（2 columns、3 left/right records），选择 `Data` 或 `2` 后 3 columns/3 records/1 changed/1 equal，差异 `score: 85 → 88`；`Missing` 显示可用表 Summary/Data/Notes；截图 [xlsx-sheet-select.png](screenshots/xlsx-sheet-select.png)。CLI 默认 exit 0，`--xlsx-sheet Data`/`data`/`2` exit 1，`Notes` exit 0，`Missing`/`0`/CSV 混用 exit 2。新增 1 项 core sheet selection 测试，共 **153 项通过**（core 144 + CLI 6 + desktop 3），fmt/clippy 通过。限制仍是只读，不做样式/公式求值或写入。


**2026-12-19 补记 — CLI 文件夹同步 `fcompare sync` 已实测**：顶层节点新增 `sync <LEFT_DIR> <RIGHT_DIR> [--direction left-to-right|right-to-left|both-ways] [--apply] [--backup-dir DIR]`；默认 dry-run 只读打印计数、逐条动作与 manual-review 项，`--apply` 才写入。调用链与桌面相同：`folder_options` → `compare_folders` → `plan_sync` → `apply_sync_with_backups`；`--backup-dir` 解析后的目录若在任一目标内则拒绝执行且不创建目录/不写文件。`target\sync-cli-smoke` 结果：dry-run exit 1（`2 copy · 0 create folder · 1 overwrite · 0 rename · 1 delete · 34 B to write`，右目录未变，无快照）；`--apply --backup-dir backups` exit 0（2 copied, 1 overwritten, 0 renamed, 0 folders created, 1 files and 0 folders deleted, 34 B written，右目录被镜像并生成 4 条目快照与 manifest）；再次相同 apply exit 0 无动作且不新增快照。`--exclude` / `--no-recursive` / `--quick` / `--include-hidden` / `--ignore-case` / `--detect-renames` 已设为 clap `global=true`，放在 `sync` 子命令前后均可；成功应用但有需要人工审阅的不确定项时 exit 1。新增 3 项 CLI 测试（参数解析含全局过滤、dry-run→apply→快照→二次执行、目标内备份目录拒绝），`cargo test --workspace` **156 项通过**（core 144 + CLI 9 + desktop 3），fmt/clippy 通过。当时 CLI 没有恢复入口；后续已新增 `fcompare backups` / `fcompare restore`（见文末补记）。仍未做后台/定时快照、事务回滚或三向目录同步。

**2026-12-19 补记 — JSON / JSON Lines 只读表格数据源已实测**：新增 `json_table.rs`，Table 模式把 `.json`（顶层对象数组）或 `.jsonl` / `.ndjson`（每行一个对象）映射为列排序并集 + 记录的只读表格，缺失属性或 `null` 成空单元格，嵌套对象/数组按紧凑 JSON 文本比较，解析后对齐到同一组列再交给现有键列、比较列、忽略大小写/空白与空行选项。桌面 tagline/badge/placeholder 已更新为 CSV · TSV · JSON · XLSX；CLI `auto` 识别 `.json` / `.jsonl` / `.ndjson`。`target\json-table-smoke` 实测：两条 3 对象记录（Grace score 85→88）桌面显示 `6 columns · 4 left records · 4 right records · 1 changed`、差异 `score: 85 → 88`（[json-table-compare.png](screenshots/json-table-compare.png)）；桌面键列 `2`、比较列 `1,2,3,4,6` 后 `IDENTICAL`（3 equal）；CLI 默认 exit 1、`--compare-columns 0,1,2,3,5` exit 0；JSONL 的键顺序/`null` 与缺失差异不影响结果，桌面与 CLI 均 `IDENTICAL`（4 columns、3 records、2 equal）。JSON 与 CSV 混用 exit 2 `JSON comparison requires both inputs to be .json, .jsonl or .ndjson files`；`bad.json`（顶层非数组）及对 JSON 使用 `--xlsx-sheet` 也 exit 2。新增 6 项 core JSON 测试与 1 项 CLI auto 识别测试；`cargo test --workspace` **163 项通过**（core 150 + CLI 10 + desktop 3），fmt/clippy 通过。限制：只读且只做映射后的表格比较，不比较原始 JSON 缩进/键顺序，不做 JSON 语法树级差异、数组结构对比或写回；SQL 仍未做。

**2026-12-19 补记 — 表格记录详情复制 TSV**：新增 core `table_row_tsv(&[String]) -> String`（字段含 `\t`、`\n`、`\r` 或 `"` 时用双引号包裹并把内部 `"` 翻倍，否则原样；列间 `\t`，空切片为空串）与测试 `table_row_tsv_escapes_tabs_newlines_and_quotes`。Table 结果的 Record detail 右侧出现 **Copy left row** / **Copy right row**（缺侧隐藏），复制到 CPUI 剪贴板并 toast `Left/Right record copied as TSV`。`target\json-table-smoke` F8 选中 L3↔R3：左行 PowerShell 读回六字段 `true` / `2` / 带双引号包裹的 `{"team":"compiler"}` / `Grace` / `85` / 带双引号包裹的 `["cobol"]`，右行仅第五字段为 88。截图 [table-row-copy.png](screenshots/table-row-copy.png)。`cargo test --workspace` **164 项通过**（core 151 + CLI 10 + desktop 3），fmt/clippy 通过；此功能不改变编辑/写回能力，归档/其它视图的逐单元格复制仍未做。

**2026-12-19 补记 — 表格数值绝对容差**：`TableCompareOptions.numeric_tolerance: f64`（serde default `0.0`，因浮点不再派生 `Eq`）和 `with_numeric_tolerance(...)` 已接入。比较列两侧的规范化文本都能解析为有限数字且 `abs(left-right) <= tolerance` 时额外视为相等；非数字/空值按原精确规则；键列仍精确；容差为负、NaN、Infinity 时 `compare_delimited` 返回 `numeric tolerance must be a finite non-negative number`。无键行对齐仍用精确文本键，但 `Replace` 中容差比较后 `changed_columns` 为空的配对改判 `RowKind::Equal`；键控相等与差异列也使用同一 helper。桌面 Table 输入卡的 **Numeric tolerance** 字段（hint `0 = exact; e.g. 0.01` / `Absolute difference for non-key numeric cells; 0 = exact.`）与 CLI `--numeric-tolerance <VALUE>` 已接入。`target\numeric-tolerance-smoke`：默认 exit 1 / 3 changed；tolerance 0.01 exit 1 / 2 changed / 1 equal（`amount: 1.000 → 1.004` 的行归 same，`amount: 10.0 → 10.2` 与 `label: gamma → delta` 仍 changed）；`--numeric-tolerance 0.2 --compare-columns 0,1` exit 0 / Identical；`--numeric-tolerance=-0.1` exit 2 且 stderr 为上述错误。桌面窗口将 Numeric tolerance 由 `0` 改为 `0.01` 后同样显示 `2 changed · 1 equal`，见 [numeric-tolerance.png](screenshots/numeric-tolerance.png)。新增 3 项 core 测试（`numeric_tolerance_compares_close_numbers_as_equal`、`numeric_tolerance_works_with_keys_but_keeps_keys_exact`、`numeric_tolerance_must_be_finite_and_non_negative`）与 1 项 CLI 参数测试；`cargo test --workspace` **168 项通过**（core 154 + CLI 11 + desktop 3），fmt/clippy 通过。限制：仅全局绝对容差，不解析千分位/百分比/日期，不支持列级独立或相对容差。

**2026-12-19 补记 — CLI 同步恢复点查看与恢复已实测**：`fcompare backups [--backup-dir <DIR>]` 按最新优先列出带 sidecar 元数据的恢复点（同步组、创建时间、目标、快照目录、条目数与路径）；`fcompare restore <GROUP_OR_SNAPSHOT> [--backup-dir <DIR>] [--apply]` 默认 dry-run，只显示将恢复的快照与目标并提示 `Dry run only: nothing was written.`。选择同步组时通过核心 `restore_sync_backups` 恢复该组全部快照，因此双向同步的两侧一起恢复；也可用快照目录名只恢复一条。`--apply` 成功打印 `Restore complete: restored N entries from M snapshot(s).` 并退出 0；未知选择、找不到快照或恢复失败退出 2。在 `target\restore-cli-smoke` 上实测：sync 创建组 `sync-1797674261181` / 快照 `sync-backup-1797674261181` 后，backups 列出记录；restore 默认 dry-run 不改 `new.txt`，`--apply` 后目标恢复 `old.txt`（`old payload\n`）且 manifest 保留，可按快照名重复恢复，错误选择退出 2。新增 3 项 CLI 测试（参数解析、按组/按快照名预览及恢复、双向同步同组两条快照一起恢复）；`cargo test --workspace` **171 项通过**（core 154 + CLI 14 + desktop 3），fmt/clippy 通过。仍只处理带元数据的托管快照，不提供保留清理或三向同步。

**2026-12-19 补记 — 跨重启文本恢复点已实测**：`TextBackupRecord` / `list_text_backup_records` 扫描文本安全副本的 `.fcompare-text-backup.json` sidecar（缺失/损坏/版本不符/备份缺失的条目忽略），`restore_text_backup` 先验证备份路径与目标绑定，再按 byte-exact 方式写回目标。桌面新增 `TextHistoryState` 与 **Text restore points** 对话框（记录列表、选中后显示 Original file / Safety copy 与字节数、确认复选框、Restore text file / Close）；恢复成功清空当前文本 Undo/Redo 并自动重比较，其他恢复点保留。真实窗口：在 `text-transfer` 做一次单行写入产生 32 字节安全副本后关闭并重启，重新 Compare now 打开 **Text restore points…** 可见 1 条 `Text restore point 01 · 2026-12-19 10:13 UTC · 32 bytes · left.txt`；选中记录→勾选确认→**Restore text file**，`left.txt` 回原始 32 字节、绿色消息确认重比较并清空 Undo/Redo、按钮回到禁用，关闭对话框后无 Undo/Redo 按钮；截图 [text-restore-points.png](screenshots/text-restore-points.png)。core 新增 2 项测试（持久列表/重启后按原字节恢复、无/坏 sidecar 忽略与最新优先排序），`cargo test --workspace` **173 项通过**（core 156 + CLI 14 + desktop 3），fmt/clippy 通过。限制：只处理带元数据的文本备份，未实现自动清理、版本对比预览或批量恢复。

**2026-12-19 补记 — 结果视图方向键逐行导航**：`NavAction` 新增 `RowPrevious` / `RowNext`，`views::navigate` 将两者交给 `step_row(visible_len, selected, forward)`。每次移动一个当前筛选后的可见行（不跳过相同行）；无选中时 ↓ 选第一行、↑ 选最后一行，首尾停住而不循环；F8 / Shift+F8 的差异 landmark 循环不变，五个结果视图共用 `filter_bar` → `navigate`。`handle_shortcuts` 也补上 `sync-history`、`text-history`、`saved-sessions` 对话框的快捷键屏蔽。真实 debug 窗口在 `target\numeric-tolerance-smoke`（Table）验证：↓ 依次 L2↔R2 → L3↔R3 → L4↔R4（末行停住），↑ 回 L3↔R3 → L2↔R2（首行停住）；文本视图 F8 选中第二行 hunk 后 ↓ 到第三行相同行会隐藏 hunk 条，↑ 回到第二行恢复；Tab 聚焦筛选框时 ↓ 不改变选中行。截图 [keyboard-rows.png](screenshots/keyboard-rows.png)。新增桌面单元测试 `arrow_row_navigation_moves_one_visible_row`；`cargo test --workspace` **174 项通过**（core 156 + CLI 14 + desktop 4），fmt/clippy 通过。限制：仅结果级 ↑/↓ 行移动，自绘行不获取键盘焦点，未实现 PageUp/PageDown、Home/End 或全键盘焦点导航。

**2026-12-19 补记 — Home / End / PageUp / PageDown 行导航扩展**：`NavAction` 新增 `RowFirst` / `RowLast` / `RowPagePrevious` / `RowPageNext`，`views::jump_row(visible_len, selected, action)` 实现 Home / End 跳首尾、PageUp / PageDown 每次移动 `ROW_PAGE_STEP = 10` 个可见行并截断到首尾，空列表不选中，边界保持不动；`handle_shortcuts` 在 Up / Down 之后用 `ui.key_pressed(Key::Home|End|PageUp|PageDown)` 映射到这些动作。真实 debug Table（`target\keyboard-pages-smoke`，25 行）：PageDown 依次到 L2↔R2 → L12↔R12 → L22↔R22 → L26↔R26（截断）并停住，Home → L2↔R2，End → L26↔R26，PageUp 依次 L16↔R16 → L6↔R6 → L2↔R2 并停住；F5 清空选中后 PageUp 选最后一行，见 [keyboard-pages.png](screenshots/keyboard-pages.png)。新增桌面单元测试 `home_end_and_page_keys_jump_with_row_clamping`；`cargo test --workspace` **175 项通过**（core 156 + CLI 14 + desktop 5），fmt/clippy 通过。限制：仅结果级行移动，未实现自绘行键盘焦点或全键盘操作。

**2026-12-19 补记 — Ctrl+F 聚焦行筛选框**：`FCompareApp.focus_filter`（一次性请求）由 `handle_shortcuts` 中的 `Shortcut::command('f')` 设置，`views::filter_bar` 在构建 CPUI `text_input` 后调用 `ui.focus(&filter_response)` 并取走请求。输入即时过滤当前结果（过滤变化清空选择并持久化）；筛选框聚焦期间由其消费方向键和字符键，结果行不会移动。**Esc** 用 `ui.take_key(Key::Escape)` 在输入框处理之后仍读取按键：若筛选框当前聚焦或刚刚失焦，非空筛选立即清空、可见行恢复全部；空筛选时仅退出输入框、释放键盘焦点，让方向键重新导航结果行（2026-12-19 首次实现只判断 focused，输入框先消费 Esc 导致筛选未清空，随后用 `focused() || lost_focus()` 修复并实测）。真实 debug Table（`target\keyboard-pages-smoke`）：Ctrl+F 后 UIA 显示 `Edit focused … "Filter rows…"`、绿色边框；键入 `999` 后 `filter rows` 只剩 `value: 12 → 999`、计数 `1 / 25`，此时 ↓ 不选中行；Esc 后恢复 `25 / 25` 并退出焦点，↓ 选中 `L2 ↔ R2`；空筛选 Ctrl+F → Esc 后 ↓ 从当前行到 `L3 ↔ R3`。截图 [keyboard-filter-focus.png](screenshots/keyboard-filter-focus.png)。测试仍 **175 项通过**（core 156 + CLI 14 + desktop 5），fmt/clippy 通过。限制：只处理当前结果区行筛选框；不改变对话框输入框或整个应用的焦点模型。

**2026-12-19 补记 — CLI 文本恢复点查看与恢复已实测**：`fcompare text-backups [--backup-dir <DIR>]` 通过 `list_text_backup_records` 列出带有效 `.fcompare-text-backup.json` sidecar 的文本安全副本，最新优先，1-based 序号，显示 UTC 创建时间、原始字节数、目标与安全副本路径、备份目录名；无/坏元数据的旧备份不列出不删除。`fcompare text-restore <序号或备份目录名> [--backup-dir <DIR>] [--apply]` 默认 dry-run 只预览并提示 `Dry run only: nothing was written.`，`--apply` 才调用 `restore_text_backup` 按原始字节写回目标并保留记录；序号越界、找不到名称或恢复失败退出 2。在 32 字节记录 `text-backup-1797675222767` 上实测：`text-backups` 退出 0 并列出记录；`text-restore 1` dry-run 不改文件；临时改写目标后 `text-restore 1 --apply` 退出 0 并恢复 SHA-256 `63b00c4a…`，再按备份目录名恢复一次成功；序号 `99` 与未知名称均退出 2 且不写盘。新增 2 项 CLI 测试（参数解析；按序号/备份名 dry-run 与恢复、越界和未知选择拒绝）；`cargo test --workspace` **177 项通过**（core 156 + CLI 16 + desktop 5），fmt/clippy 通过。限制与桌面一致：只恢复带元数据的文本安全副本，不提供保留清理、版本差异预览或批量恢复。

**2026-12-19 补记 — 数值容差可按比较列限制**：`TableCompareOptions.numeric_tolerance_columns: Vec<usize>`（serde 默认空，零基比较列索引）与 `with_numeric_tolerance_columns(...)` 已接入。空向量保持原行为，所有比较列使用同一个绝对容差；非空时只有选中的比较列使用 `numeric_tolerance`，其余比较列按精确文本比较。越界索引返回 `numeric tolerance column index N is out of range for a table with W column(s)`，不在比较列集合内返回 `numeric tolerance column N is not in the compared columns`，重复索引归一化去重；无键 `Replace` 重分类与键控 `equal_in_columns` 路径均使用逐列容差 helper。桌面 Table 输入卡新增 **Tolerance columns (1-based)**（留空=所有比较列，输入 `3` 或 `2, 4` 转为零基索引并持久化），CLI 新增 `--numeric-tolerance-columns <COLUMNS>`（零基逗号分隔，long_about 有提示）。`target\tolerance-columns-smoke`（`id,price,amount`，两侧 price/amount 各差 0.004）实测：`--numeric-tolerance 0.05` 不指定列时 exit 0 / IDENTICAL；加 `--numeric-tolerance-columns 2` 后 exit 1 且只有 `price: 10.000 → 10.004` 一行 changed（1 changed / 2 equal）；只选 price 列 `1` 时变为 2 changed / 1 equal；`--numeric-tolerance-columns 9` exit 2 报越界，`--compare-columns 0,2 --numeric-tolerance-columns 1` exit 2 报不在比较列。真实桌面窗口设置 Numeric tolerance `0.05`：Tolerance columns 留空 IDENTICAL；填 `3` 只余 price 一行 changed；填 `2` 两条 amount 行 changed；填 `4` 显示红色越界错误条。截图 [tolerance-columns.png](screenshots/tolerance-columns.png)。新增 2 项 core 测试（按列限制在无键/键控/不同列方向的结果、重复去重与非法列错误）和 1 项 CLI 参数解析测试；`cargo test --workspace` **180 项通过**（core 158 + CLI 17 + desktop 5），fmt/clippy 通过。限制：被选中的列仍共用同一个绝对阈值，不是每列独立阈值；仍不解析千分位/百分比/日期或相对容差。
**2026-12-19 补记 — 相对数值容差**：`TableCompareOptions.relative_numeric_tolerance: f64`（serde 默认 `0.0` = 关闭）与 `with_relative_numeric_tolerance(...)` 已接入。比较列两侧都是有限 `f64` 且 `|left-right| <= relative_numeric_tolerance * max(|left|, |right|)` 时视为相等；绝对容差与相对容差按 OR 组合；`numeric_tolerance_columns` 同样限定哪些比较列使用两类容差；键列仍精确；非有限/非数字不参与；非法值返回 `relative numeric tolerance must be a finite non-negative number`。桌面 Table 输入卡新增 **Relative numeric tolerance** 字段，CLI 已加 `--relative-numeric-tolerance <VALUE>` 并更新 long_about。`target\relative-tolerance-smoke`（`id,value`；左 100/1000/10/100，右 100.5/1005/10.5/102）：精确 exit 1 / 4 changed；relative 0.01 exit 1 / 2 changed / 2 equal；`--numeric-tolerance 0.6 --relative-numeric-tolerance 0.01` exit 1 / 1 changed / 3 equal；`--numeric-tolerance-columns 0` 只把容差给 id 列时 exit 1 / 4 changed；负值 exit 2 且报上述错误。真实 debug 桌面：绝对容差 0、相对容差 0.01 → 2 changed / 2 equal；再加绝对 0.6 → 1 changed / 3 equal；截图 [relative-numeric-tolerance.png](screenshots/relative-numeric-tolerance.png)。新增 2 项 core 测试（相对阈值/组合/按列限制；非有限与负值拒绝）和 1 项 CLI 参数测试；`cargo test --workspace` **183 项通过**（core 160 + CLI 18 + desktop 5），fmt/clippy 通过。限制：不是每列独立阈值；只接受有限数字；不解析千分位、百分比字符串、日期或金融格式；相对阈值 0 与绝对阈值 0 都表示不启用该容差。

**2026-12-19 补记 — 文件夹／同步 Include globs 已实测**：`FolderOptions.include: Vec<String>`（serde 默认空）与 `with_include(...)` 接入 `compare_folders`；对普通文件按相对路径 globset 过滤，空列表包含全部，模式不含 `/` 时同时使用 `**/pattern` 跨目录匹配，含 `/` 时匹配完整相对路径；与 `exclude` 同时命中时 exclude 优先；目录始终保留为容器。桌面 Folder 输入卡新增 **Include globs (files, comma separated)**，CLI 新增可重复的全局 `--include <GLOB>`，作用于 folder/sync；过滤后的结果用于统计、重命名检测和 sync plan。`target\include-glob-smoke` fixture（README.md、notes.txt、docs/guide.md、src/main.rs、src/skip.rs）实测 `--include "*.md" --include "src/**/*.rs"` 为 6 entries / 4 files / 2 dirs / 1 different（只保留 src/skip.rs changed，notes.txt 被滤掉，目录 docs/src 保留），再加 `--exclude src/skip.rs` 后 exit 0 / 5 entries 全 identical；`--include "["` exit 2 并输出 `invalid include pattern "["...`。桌面窗口同样从 6 entries/1 different 变为加 exclude 后 `IDENTICAL · 5 entries`，无效模式显示红色错误条；截图 [include-globs.png](screenshots/include-globs.png)。新增 2 项 core 测试（包含/排除优先级与目录保留；大小写和非法模式），CLI sync 参数测试补断言 `--include`；`cargo test --workspace` **185 项通过**（core 162 + CLI 18 + desktop 5），fmt/clippy 通过。限制：目录仍保留，不实现 negated include pattern 或 Git ignore 语义，不影响归档内部文件。


**2026-12-19 补记 — 数值容差的每列绝对阈值覆盖**：`TableCompareOptions.numeric_tolerance_overrides: Vec<(usize, f64)>`（serde 默认空，零基比较列索引）与 `with_numeric_tolerance_overrides(...)`。`column_tolerance` 优先查显式覆盖，再回退到 `numeric_tolerance` / `numeric_tolerance_columns` 的作用域；覆盖可独立于 `Tolerance columns` 启用某列绝对容差，相对容差仍只由 `numeric_tolerance_columns` 控制。重复列取最后值并排序；越界报 `numeric tolerance override column index N is out of range for a table with W column(s)`，不在比较列报 `numeric tolerance override column N is not in the compared columns`，非法值报 `numeric tolerance override for column N must be a finite non-negative number`。CLI 新增 `--numeric-tolerance-overrides COLUMN=TOLERANCE,...`（零基），桌面 Table 新增 **Per-column absolute tolerances (1-based column=value)** 并持久化。新增 3 项 core 测试与 CLI 参数覆盖；测试共 **192 项通过**（core 166 + CLI 20 + desktop 6）。

**2026-12-19 补记 — 中文主界面与 BC 风格五种视图筛选**：新增 `ViewFilter { All, Differences, Same, Context, Minor }`（serde snake_case，持久化于 Session.view_filter），中文名称/按钮 **全部 / 差别 / 相同 / 上下文 / 次要**；旧 `show_only_differences: bool` 仍可读并在 effective_view_filter 中迁移（true→Differences），保存时双写兼容。`filter_bar` 的 5 个按钮取代 Differences only 复选框，五结果视图经由 `apply_view_filter` 先按查询过滤再按视图筛选；“上下文”保留差异行前后各 `VIEW_CONTEXT_RADIUS = 2` 个可见行并截断边界；“次要”按忽略大小写/空白/标点（保留字母数字与 `_`）的规范化文本判断 Changed 行，表格需所有差异单元格规范化相等，文件夹/归档未启用；切换会清空选择并持久化。主菜单/顶栏/侧栏/模式/主题/结果状态与主要按钮已中文化（详见 README 补记）；高级对话框正文等仍英文。实测：text-transfer 文本 全部 5/5、差别 2/5、相同 3/5、上下文 5/5、次要 2/5；keyboard-pages-smoke 25 行表格 上下文 5/25（L11–L15，约 L13 差异半径 2），次要 0/25 显示中文空状态；重启后上下文仍保持。截图 [view-filters-zh.png](screenshots/view-filters-zh.png)。新增桌面 `view_filters_cover_all_differences_same_context_and_minor` 与 core `view_filter_round_trips_and_legacy_differences_migrates`；测试共 **192 项通过**（core 166 + CLI 20 + desktop 6），fmt/clippy 通过。限制：无语言切换器或英文回退，高级对话框/部分表头与提示仍英文。

**2026-12-20 补记 — 比较工作区表单、工具条与摘要中文化**：`views.rs` 的英雄区标题/说明/能力 chips、输入卡标签/复选框/占位提示/`表格`与图像容差选项、文本结果摘要与编辑/补丁/恢复点/差异块按钮、Undo/Redo 提示、文件夹与归档摘要/列标题/同步与全量解压按钮、空状态文案均已中文化；`mode_label_zh` 也用于英雄标题、最近记录与文件筛选器。实测 Table 输入卡和 Text 结果（含 F8 差异块条）中文无截断；截图 [main-ui-zh.png](screenshots/main-ui-zh.png)、[text-actions-zh.png](screenshots/text-actions-zh.png)。本轮只改字符串，fmt/clippy/测试通过，测试数仍 **192 项**（core 166 + CLI 20 + desktop 6）。限制同 README：app.rs 对话框/明细面板等仍英文。

**2026-12-20 补记 — 明细面板与三方合并中文化**：`detail_views.rs` 的表格（摘要、行状态、记录明细、复制左右记录、省略提示、空记录）、图像（摘要/统计标签/缩放/适合窗口/平移/容差说明/叠加图）、十六进制（摘要/行标签/空侧提示）、MP3（字段名、时长与差异统计）、版本（裁决、方案、规范化、标记与说明）和三方合并（全部表单、冲突选择按钮与状态、计数、按钮、消息、文件选择标题）可见文案均已中文化；view-local mapping 保留 core 的英文 `label()`（`row_kind_label`、`conflict_choice_label`、`version_scheme_label`），不改 CLI/报告文本。实测截图 `detail-table-zh.png`、`merge-zh.png`；`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace` 通过，192 项测试。剩余：app.rs 真正 dialog 的标题/正文及部分核心生成消息仍英文。

**2026-12-20 补记 — app.rs 高级对话框中文化**：`apps/fcompare-desktop/src/app.rs` 的可见对话框文案（关于、导出比较报告、同步预览、同步/文本恢复点、已保存会话、整文件/单行编辑、补丁、合并手动编辑、压缩包预览与相关原生文件对话框）已中文化，内部 dialog id 与 core 报告/CLI 英文文本保持不变。实测关于、导出比较报告与整文件文本编辑对话框显示正常中文；报表行数显示「1 行报告 · Markdown」，文本恢复点显示「1 个已保存的恢复点。」截图 `about-zh.png`、`report-dialog-zh.png`、`text-edit-dialog-zh.png`。`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace` 通过，测试仍 **192 项**（core 166 + CLI 20 + desktop 6）。限制：部分 core 生成的报告正文/错误与状态格式仍英文，无语言切换器或英文回退。

**2026-12-20 补记 — 桌面层动态状态与错误提示中文化**：`app.rs` 中由桌面端生成的同步/快照恢复/清理、文本恢复、会话保存删除、补丁读写、行编辑失败与压缩包解压等 43 处动态字符串已译成中文；core 报告正文、CLI 与测试仍为英文。fmt/clippy/test 全部通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）。

**2026-12-20 补记 — 合并、补丁与同步状态句中文化**：`app.rs` 的合并冲突/结果行数、补丁摘要与应用提示、撤销/重做提示、同步计划统计、同步完成/错误数量、快照路径等 17 处动态状态句已中文化；例如合并提示现为 `N 处冲突 · 结果共 M 行`。fmt/clippy/test 通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）。

**2026-12-20 补记 — 文本结果整文件复制**：文本视图工具栏新增 **复制左侧全文** / **复制右侧全文** 两个按钮，复制所选侧完整文件文本并给出中文 toast；读取失败显示中文错误条，不写盘。真实窗口与 `Get-Clipboard -Raw` 验证左右各 74 字符（源文件 70 字符；Windows 将 4 个 LF 规范为 CRLF），换行归一化后与源文件逐字符一致。截图 `copy-fulltext-zh.png`。fmt/clippy/test 通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）。

**2026-12-20 补记 — 关于对话框加入快捷键速查**：新增 F5 / Ctrl+R / Ctrl+F / F8 / Shift+F8 / ↑↓ / PageUp / PageDown / Home / End / Esc 的中文说明；截图 `about-shortcuts-zh.png`。fmt/clippy/test 通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）。

**2026-12-20 补记 — Ctrl+1…5 视图筛选快捷键**：Ctrl+1 全部、Ctrl+2 差别、Ctrl+3 相同、Ctrl+4 上下文、Ctrl+5 次要；关于对话框说明更新，截图 `about-shortcuts-zh.png`。fmt/clippy/test 通过（192 项）。

**2026-12-20 补记 — 文本编码选择**：文本比较新增 9 种编码选择（Auto/UTF-8/UTF-16 LE/BE/GB18030-GBK/Big5/Shift_JIS/EUC-KR/Windows-1252），CLI `--text-encoding`；实测 GBK 中文差异；写回仍按 BOM 识别 UTF-8/UTF-16。fmt/clippy/test 通过 **194 项**（core 167 + CLI 21 + desktop 6）。

**2026-12-20 补记 — Windows 资源管理器右键整合**：HKCU 静态动词“选择左侧文件用于 fcompare 比较”与“与已选择的左侧文件比较（fcompare）”；支持文件/文件夹，自动识别模式并立即比较；`--explorer-install` / `--explorer-uninstall`；状态存 `%APPDATA%\fcompare\explorer-left.txt`。限制：Windows 11 需“显示更多选项”；非 COM 动态菜单；不接管文件关联。fmt/clippy/test 通过：**196 项**（core 167 + CLI 21 + desktop 8）。
**2026-12-20 补记 — 关于对话框内资源管理器整合开关**：显示已安装/未安装状态，提供“安装右键菜单”/“移除右键菜单”按钮及结果消息；debug 实测开关状态刷新，截图 `explorer-settings-zh.png`。fmt/clippy/test 通过 **196 项**。

**2026-12-20 补记 — 文本忽略行正则**：文本比较新增「忽略行正则」输入框（分号分隔，支持含逗号/量词的正则）与 CLI 可重复 `--ignore-line-regex`。表达式按整行匹配规范化文本并跟随忽略大小写；与通配规则共同生效，沿用 ignored pattern 计数并在摘要显示；非法正则 CLI exit 2、桌面显示红色错误条。`target\regex-ignore-smoke` 验证 `--ignore-case --ignore-line-regex '^generated[ :]\d+$'` 后 3 等、1 改、左右各忽略 1 行；无规则时 2 改。截图 `regex-ignore.png`。fmt/clippy 通过，`cargo test --workspace` **200 项通过**（core 170 + CLI 22 + desktop 8）。


**2026-12-20 补记 — 可调“上下文”行数**：`Session.context_lines`（默认 2，serde 默认兼容旧会话）供五个结果视图的 `apply_view_filter(..., context_radius)` 使用；仅当选中“上下文”时筛选条显示 − / + 步进控件，范围 1–10，改变会清空选中并持久化。实测 10 行夹具在第 4 行一处修改下：半径 2 → 5/10，半径 1 → 3/10，半径 3 → 7/10，半径 4 重启后 → 8/10；− 在 1 处停止。桌面单元测试补充半径 0/1/3/10 断言。fmt/clippy/test 通过 **200 项**（core 170 + CLI 22 + desktop 8），截图 `context-lines.png`。


**2026-12-20 补记 — 结果行正则筛选**：结果筛选条新增 `.*` 按钮，`views::FilterQuery::new(查询, use_regex)` 提供默认不区分大小写的子串匹配和 `regex::RegexBuilder` 正则匹配；文本、文件夹、压缩包、表格、十六进制五个 `visible_*` 视图统一使用，非法正则显示 `正则错误：…` 且 0 命中。`Session.filter_regex`（默认 false）保存开关，查询文本不持久化。桌面新增 `regex_result_filter_is_case_insensitive_and_reports_invalid_patterns`；fmt/clippy/test 通过 **201 项**（core 170 + CLI 22 + desktop 9）。截图 `regex-result-filter.png`。


**2026-12-20 补记 — 按列相对数值容差覆盖**：`TableCompareOptions.relative_numeric_tolerance_overrides: Vec<(usize, f64)>`（零基，serde 默认空），`column_relative_tolerance` 优先显式覆盖，其次全局 `relative_numeric_tolerance`（仍受 `numeric_tolerance_columns` 作用域限制）；绝对与相对阈值按 OR 组合。CLI `--relative-numeric-tolerance-overrides`（零基）、桌面 **按列相对容差（列=数值，从 1 开始）**，越界/未比较列/非法数值有独立错误信息。`target\relative-overrides-smoke` CLI 与真实桌面窗口验证；新增 3 项 core + 2 项 CLI 测试，fmt/clippy 通过；**206 项**（core 173 + CLI 24 + desktop 9）；截图为 `relative-per-column-tolerance.png`。

**2026-12-20 补记 — 数值容差支持千分位与百分比**：容差比较中 `parse_tolerance_number` 现在解析规范分组千位（`1,234.50`、negatives）和末尾 `%`（`12.5% = 0.125`）；精确模式与无容差时仍按原字符串。`target\number-format-smoke` 无选项 exit 1，`--numeric-tolerance 0.02` exit 1 / 1 changed，再加 `--relative-numeric-tolerance 0.002` exit 0。新增 1 项 core 测试，**207 项通过**（core 174 + CLI 24 + desktop 9），fmt/clippy 通过。
**2026-12-20 补记 — 文件夹文本编码选择**：`FolderOptions.text_encoding` 默认 `Auto`；显式编码时在非快速的内容比较路径按编码解码文本并去 BOM 后比较，字节大小可不同；桌面文件夹输入卡新增编码下拉，CLI `--text-encoding` 同样适用于 folder 模式。夹具 `target\folder-encoding-smoke` 实测 UTF-16LE 含/不含 BOM（4 B vs 6 B）：Auto/UTF-8 不同，UTF-16LE IDENTICAL；桌面选 UTF-16 LE 为 1 相同，切回 Auto 为 1 不同。截图 `folder-encoding-zh.png`。新增 core 与 CLI 测试各 1，**209 项**（core 175 + CLI 25 + desktop 9），fmt/clippy 通过。

**2026-12-20 补记 — 显式文本编码用于重命名配对**：`folder::rename_contents_equal` 让 `detect_renames` 在 `Auto` 时保持字节大小 + `files_equal`，选定显式 `TextEncodingChoice` 时先按该编码解码再比较，避免“内容相同但 BOM 导致字节数不同”的改名漏配。新增 core 测试 `rename_detection_uses_explicit_text_encoding`（UTF-16LE 左无 BOM 4B / 右有 BOM 6B；Auto 不配对，选 UTF-16LE 后 1 个重命名、无仅左/仅右）；**210 项通过**（core 176 + CLI 25 + desktop 9），fmt/clippy 通过。

**2026-12-21 补记 — 文本恢复点保留/清理**：文本恢复点对话框新增保留数量选择（最新 1/5/10/20，默认 5）；超出保留数量的较旧带元数据记录显示为待清理项，勾选永久删除确认并点“删除旧恢复点”后删除对应安全副本目录和 sidecar，随后重新加载列表并显示清理结果。无有效 sidecar 的旧目录、坏 manifest 与非托管文件不会被删除。CLI `fcompare text-prune [--keep N] [--backup-dir DIR] [--apply]` 默认 dry-run，`--apply` 才执行；`--keep 0` 退出码 2。核心 `text_backup_prune_candidates` / `prune_text_backups` 与 CLI 测试已加入；真实 debug 对话框与隔离备份目录验证 3 条 → 保留 1 条清理 2 条，截图 [text-prune.png](screenshots/text-prune.png)。**212 项通过**（core 177 + CLI 26 + desktop 9），fmt/clippy 通过。

**2026-12-21 补记 — ID3 APIC/PIC 封面元数据**：`Id3Tags.picture` 现在保存首个 ID3v2.3/v2.4 `APIC` 或 ID3v2.2 `PIC` 的摘要：封面类型（Front cover / Back cover 等）、MIME、图像尺寸、原始字节数、图像数据 CRC32 与可选描述；作为第 10 个 `Id3Tags.fields()` 字段参与 MP3 差异、属性行与 text/Markdown/HTML/JSON 报告。`target\mp3-cover-smoke` 两个 70 KB MP3 夹具（1322×892 PNG 封面；front cover vs back cover）实测：CLI `--mode mp3` exit 1 且显示 `ID3 picture: Front cover · image/png · 1322×892 · 69244 bytes · CRC32 454e740e · description: front cover ≠ ...`；同元数据副本 exit 0；桌面 MP3 比较显示 “差异项目”与 `ID3 picture` 属性行，截图 [mp3-cover-metadata.png](screenshots/mp3-cover-metadata.png)。新增 2 项 core 测试（含 ID3v2.2 UTF-16 描述与 v2.3 APIC 差异），**214 项通过**（core 179 + CLI 26 + desktop 9）。限制：仍只读取元数据摘要，不解码/预览实际封面图，也只保留首个图片帧。

**2026-12-21 补记 — MP3 内嵌封面预览**：`Id3Tags.picture_bytes` 保留首个 APIC/PIC 的原始图像字节（`serde(skip)`，不进入报告/JSON）；桌面 MP3 结果新增“内嵌封面预览”，左右分别用 `image` 解码并显示封面、元数据摘要与无法解码/无封面提示，按窗口等比缩放；CLI/报告格式不变。截图 [mp3-cover-preview.png](screenshots/mp3-cover-preview.png)。新增 1 项桌面测试（覆盖有效 PNG 与无效字节），**215 项通过**（core 179 + CLI 26 + desktop 10）。仍只预览首个内嵌封面，不支持封面导出。

**2026-12-21 补记 — MP3 内嵌封面导出**：桌面封面预览面板新增“导出封面…”按钮，经系统保存对话框写出首个 APIC/PIC 的原始图像字节（不重新编码），拒绝覆盖源 MP3，完成后在结果页显示绿色路径提示；CLI 新增 `fcompare extract-cover <MP3> <OUTPUT> [--force]`，已有输出需 `--force`，同样拒绝源 MP3 目标。桌面/CLI 实测从 1322×892 PNG 封面夹具导出 69,244 字节且 SHA-256 一致；截图 [mp3-cover-preview-export.png](screenshots/mp3-cover-preview-export.png)、[mp3-cover-export-success.png](screenshots/mp3-cover-export-success.png)。新增 1 项 CLI 测试，**216 项通过**（core 179 + CLI 27 + desktop 10）。仍只导出首个封面，不读取其余非文本帧。

**2026-12-21 补记 — 表格 ISO 日期时间解析**：`TableCompareOptions.parse_dates`（默认关闭，`with_parse_dates(true)`）、CLI `--parse-dates`、桌面“识别 ISO 日期时间”开启后，比较单元格会解析 `YYYY-MM-DD`、`YYYY-MM-DD[Tt ]HH:MM[:SS][.fraction]`，时区 `Z` 或 `±HH:MM`/`±HHMM`，按 UTC 瞬间比较（无时区按 UTC）；月份、闰年、日、时分秒及偏移均校验。精确模式按时刻相等；启用数值容差时以秒差比较（`|Δ秒| <= 绝对容差`，或 `<= 相对容差 × max(|epoch 秒|)`），非法/非日期单元格仍按原规则。`target\table-dates-smoke` 实测：默认 5 changed；`--parse-dates` 2 changed（非法 2 月 30 日、相差 1 秒）；再加 `--numeric-tolerance 1` 仅 1 changed。桌面勾选“识别 ISO 日期时间”后同一夹具从 5 条修改降为 2 条修改（3 条相同），截图 [table-parse-dates.png](screenshots/table-parse-dates.png)。核心新增 `parse_dates_compares_equivalent_iso_instants_and_uses_seconds_for_tolerance`（含无键/键控路径），CLI 新增 `parse_dates_table_flag_parses`，**221 项通过**（core 182 + CLI 28 + desktop 11），fmt/clippy 通过。

**2026-12-22 补记 — XLSX 日期样式序列**：开启“识别 ISO 日期时间” / `--parse-dates` 时，`.xlsx` 读取器读取 `xl/styles.xml` 的 `cellXfs` / `numFmt`，识别内置与自定义日期样式并将日期时间序列号（含 1900 闰年兼容与 1904 工作簿）转换为 ISO UTC，再进入既有日期比较；非日期数字样式保持原文，关闭选项时仍显示原始序列号。`target\xlsx-date-style-smoke` 的日期样式序列 `45293.127835648148` 识别为 `2024-01-02T03:04:05Z`，默认 exit 1，`--parse-dates` 后 IDENTICAL。新增 2 项 core 测试，**223 项通过**（core 184 + CLI 28 + desktop 11），fmt/clippy 通过。截图 [xlsx-date-styles.png](screenshots/xlsx-date-styles.png)。

**2026-12-22 补记 — 桌面表格分隔符自动检测**：`TableCompareOptions` 默认分隔符改为 0，`compare_delimited` 用 `guess_pair_delimiter` 从两侧首条非空行自动选择逗号、制表符、分号或竖线；显式 `--delimiter`／桌面下拉仍可覆盖。桌面新会话默认显示“自动检测”；分号 CSV 夹具 `target\delimiter-auto-smoke` 得到 3 列、4 条记录、1 条修改。新增 2 项 core 测试，**225 项通过**（core 186 + CLI 28 + desktop 11）。截图 [table-auto-delimiter.png](screenshots/table-auto-delimiter.png)。

**2026-12-22 补记 — 可离线筛选的 HTML 报告**：`Report::render_html` 现在为明细表输出 `data-status`、`id="report-details"`，并在有明细行时内嵌无外部依赖的 `Filter rows` 搜索框、`Differences only` 开关和 `N / M rows` 计数。搜索跨所有列且忽略大小写；仅差异模式将 `same`/`equal`/`identical`/`unchanged` 状态视为相同。真实 Edge 无头渲染确认脚本执行后显示 `3 / 3 rows`；Node DOM 夹具验证搜索 `part 1` → `1 / 3 rows`、搜索 `4` → `1 / 3 rows`、清空并仅差异 → `1 / 3 rows`、取消仅差异 → `3 / 3 rows`，且对应 `hidden` 状态正确。新增 1 项 core 测试，**226 项通过**（core 187 + CLI 28 + desktop 11），fmt/clippy 通过。截图 [html-report-filter.png](screenshots/html-report-filter.png)。

**2026-12-22 补记 — 表格按表头名称对齐列**：`TableCompareOptions.align_columns_by_name`（serde 默认 false，builder `with_align_columns_by_name`）、CLI `--align-columns-by-name` 与桌面“按表头名称对齐列”已接入。开启后按左侧表头顺序重排右侧列再比较：表头匹配不区分大小写并忽略首尾空白；重名表头按出现顺序一一配对；左侧缺失列为空值参与比较，右侧多余列按原顺序追加；列名大小写/空白本身是否算差异仍由普通忽略选项决定；要求有表头，否则返回 `align columns by name requires a header row`。`target\header-align-smoke` 中左列 `id,name,score`、右列 `score,id,name`：未开启为 2 条修改，开启后 CLI exit 0 / 桌面“完全相同”；把右侧 score 改为 95 后仅该行差异（exit 1）。新增 3 项 core 与 1 项 CLI 测试，**230 项通过**（core 190 + CLI 29 + desktop 11）；fmt/clippy 通过；截图 [table-header-align.png](screenshots/table-header-align.png)。

**2026-12-22 补记 — 表格手动列名映射**：`TableCompareOptions.column_aliases`（serde 默认空串，builder `with_column_aliases`）、CLI `--column-aliases "id=UID, qty=quantity"` 与桌面表格输入卡的“手动列名映射（左表头=右表头，逗号分隔）”已接入。显式映射优先于同名匹配，不区分大小写并忽略首尾空白，可解决 `qty → quantity`、`id → UID` 等异构表头；填写映射会自动按表头名称对齐列并接受显式别名表头（别名覆盖的列不因表头名称不同而单独报差异）。映射两侧表头必须存在且唯一；非法语法、重复占用或缺失表头返回明确错误。`target\column-alias-smoke` 的左表头 `id,name,qty` 与右表头 `quantity, UID ,name`：无映射 exit 1，加 `--column-aliases "id=UID, qty=quantity"` 后 exit 0 / 桌面“完全相同”；`id=Nope` 的桌面错误条显示 `column alias "id=nope": right header "nope" was not found`。新增 3 项 core 与 1 项 CLI 测试，**234 项通过**（core 193 + CLI 30 + desktop 11）；fmt/clippy 通过；截图 [table-column-aliases.png](screenshots/table-column-aliases.png)。

**2026-12-22 补记 — 表格忽略列（列掩码）**：`TableCompareOptions.ignore_columns`（serde 默认空，builder `with_ignore_columns`）、CLI `--ignore-columns 0,1` 与桌面“忽略列（从 1 开始）”已接入。忽略列在 `compare_columns` 的显式选择（或默认全部列）之后移除，被忽略列的表头、记录摘要、差异列与容差列都不再参与比较；键列、对齐和行数不变，且至少保留一个比较列。越界、未在比较列中选择或清空全部比较列都会返回明确错误。`target\column-mask-smoke`（左 `id,name,score,note`，右 `id,name,points,note`）默认 1 条修改；桌面输入 `2, 3, 4`（或无键 CLI `--ignore-columns 1,2,3`）后 IDENTICAL；键控 CLI 加 `--key-columns 0 --ignore-columns 1,2,3` exit 0，`--ignore-columns 1` 仍为差异 exit 1；`--compare-columns 0,1,2 --ignore-columns 1,2` 仅比较 id 也 IDENTICAL。忽略全部列、越界列、忽略未选列分别以 exit 2 返回 `ignoring columns cannot remove every compared column...`、`ignore column index ... is out of range...`、`ignore column ... is not in the compared columns`。新增 3 项 core 与 1 项 CLI 测试，**238 项通过**（core 196 + CLI 31 + desktop 11）；fmt/clippy 通过；截图 [table-ignore-columns.png](screenshots/table-ignore-columns.png)。

**2026-12-22 补记 — 自动检测分隔符支持带引号字段**：自动检测（`guess_delimiter` / `guess_pair_delimiter`）现在按 CSV 引号规则扫描左右首条非空记录：引号内的逗号、制表符、分号和换行不参与计数，`""` 转义引号不结束字段；无引号输入仍按原候选计数（并列时逗号优先）。修复 CSV 首行/表头含带引号的逗号、分号或换行时被误判为另一种分隔符的问题；显式分隔符选择不变。新增 3 项 core 测试（BOM TSV 引号内逗号、分号与显式竖线；`""` 转义和带换行的表头；自动检测后列名、变更列和修改统计保持正确），**241 项通过**（core 199 + CLI 31 + desktop 11），fmt/clippy 通过。

**2026-12-24 补记 — 多版本排序（API/CLI 与桌面批量排名）**：核心新增 `VersionRankEntry` / `VersionRanking` 与 `rank_versions(versions, scheme)`（自动方案对整批输入判定是否全部为 SemVer；空列表/空白项/非法 SemVer 返回明确错误），报告生成 `report_from_version_ranking` 支持 text、Markdown、HTML、JSON 四种格式。CLI 新增 `version-sort` 子命令（`--version-scheme auto|semver|natural` 与 `--json` 既可写在子命令内也可放在全局位置，子命令显式参数优先），成功退出 0、错误退出 2。桌面 Version 模式新增“多版本批量排序（一次对列表中的多个版本排序）”开关（会话字段 `version_sort_mode` / `version_list`）：列表支持按行或单行逗号分隔，提供“填入示例”“清空列表”“开始排序”；结果视图“批量排序”展示名次、原序号、版本、规范化与并列状态，支持切换升降序（并列组保持原输入顺序）、复制 TSV 排名与打开报告。Round86 增加 3 项核心排名测试与 1 项核心报告测试、2 项 CLI 测试（247 项通过）；本轮新增会话持久化测试和桌面解析/升降序测试，当前 **250 项通过**（core 204 + CLI 33 + desktop 13）；fmt/clippy 通过；截图 [version-batch-rank.png](screenshots/version-batch-rank.png)。

**2026-12-24 补记 — 图像手动/自动像素对齐偏移与差异图导出**：`ImageCompareOptions` 新增 `offset_x` / `offset_y`（`-2048..=2048`）与 `auto_align_offset` / `offset_search_radius`（`0..=128`，默认 16），并提供 builder `with_offset` / `with_auto_align_offset`；手动偏移只对右图平移 `(ox, oy)` 后计算画布并集与重叠像素，自动搜索由 `find_best_offset` 最小化重叠区平均通道误差并在同分时偏向 `(0,0)` 及更小偏移。核心 `ImageComparison::aligned(right_side)` 返回对齐后图像，CLI 用 `--image-offset-x PX` / `--image-offset-y PX` / `--image-auto-align` / `--image-offset-search-radius PX` / `--image-diff-out PATH` 调用并导出对齐后的差异叠加 `diff` 位图 PNG（拒绝覆盖左右输入图，否则退出码 2）。桌面图像输入卡与结果页均已接入并对草稿输入做越界提示（保留上次合法值生效）。新增 3 项核心测试（手动正/负偏移对齐与画布扩展、自动偏移搜索与同分优先零偏移、serde 默认/范围夹取/PNG 往返）和 2 项 CLI 测试（参数解析与越界拒绝；端到端偏移比较、差异图写出及源图防覆盖守卫），桌面新增输入校验测试，当前 **256 项通过**（core 207 + CLI 35 + desktop 14）；fmt/clippy 通过。
