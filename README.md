<div align="center">

<img src="apps/fcompare-desktop/assets/icon-128.png" width="104" alt="fcompare icon">

# fcompare

**featherweight compare toolbox** — 一个轻量、本地优先的对照与合并工作台

Rust 1.90+ · [CPUI](https://cpui.io/) 0.4 · Windows 10+ · MIT OR Apache-2.0

</div>

---

fcompare 把日常最常用的对照工具收进一个纯 Rust 的原生窗口：**文本、文件夹、ZIP 归档、CSV/TSV/JSON/JSONL/XLSX 表格（可选工作表）、图片、十六进制、MP3（含 ID3 标签字段）、版本号**八种比较，加一个三路文本合并工具（可逐冲突选择或手工编辑结果）、带写前自动快照/Undo 的逐 hunk 写回、全文编辑与差异行单行编辑、统一 diff 生成与严格应用，以及桌面与 CLI 均可使用的、带确认与安全快照/Undo 的单向与双向文件夹同步（可列出历史快照并选择性恢复，单向模式可执行可选的同内容重命名），支持把 ZIP 归档中的单个已校验条目导出到指定文件，以及把归档内的全部已校验文件批量提取到新的或空文件夹；常用比较设置也可以命名保存到本地会话库并随时载回。界面用 CPU 渲染，空闲时不画帧，所有比较与报告都在本机完成。名字里的 **f** 是 **featherweight**：像同系列的 [fadb](https://github.com/yeqing17/fadb) 和 [fhdc](https://github.com/yeqing17/fhdc) 一样，用尽量轻的依赖，把常用的事做顺手。

![fcompare 文本比较](docs/screenshots/text-light.png)

> 功能范围说明：fcompare 0.1.0 是一个可运行的 Beyond Compare 风格 **MVP**，尚未覆盖 BC 的全部高级功能（例如通用的文件版本库与自动/定时保留策略、完整规则系统、归档写入）。除你明确确认执行的**单向与双向文件夹同步**、**逐 hunk 写回**、**全文编辑保存**、**归档单条目与整包导出**，以及**主动保存报告 / 合并结果 / 统一 diff** 外，比较过程只读。详见 [能力对照与路线图](docs/FEATURE_MATRIX.md)。

## ✨ 功能

### 📝 文本比较
- 左右逐行对齐 + 词级差异高亮：新增、删除、变更各有独立配色与 `← / → / ≠` 行标记，行号与换行风格（CRLF/LF/CR）单独显示。
- 五个忽略开关（大小写、全部空白、尾随空白、空行、换行风格）+ 自定义忽略行通配/正则；选项立即保存在会话中。
- **自定义忽略行通配模式**：文本输入卡新增 **Ignore line patterns**（逗号分隔），`*` 匹配任意字符序列（可为空）、`?` 匹配恰好一个字符，模式匹配整行。命中文本会先按当前忽略大小写/全部空白选项做同样的规范化，再在左右两侧进入差异算法前被移除；摘要显示 `N left / M right lines ignored by patterns`，行号仍是原始文件行号。开启任意命中规则后拒绝 hunk 写回，避免省略行导致目标错位：`Hunk transfer is unavailable while Ignore line patterns omits lines. Clear those patterns and compare again.` CLI 使用可重复参数 `--ignore-line-pattern '<GLOB>'`；规则保存在会话中，报告统计也会列出被两侧模式忽略的行数。
- **自定义忽略行正则（整行 regex）**：文本输入卡新增「忽略行正则」（分号分隔；可含 `,`、`{m,n}` 等正则量词）。每个表达式用 `regex` 编译，按整行（隐式锚定首尾）匹配经过当前忽略大小写/空白规则规范化后的文本；启用忽略大小写时正则同样按大小写不敏感匹配。命中的左右行在差异算法前移除，行号和统计沿用 ignored-pattern 计数，摘要显示 `行模式忽略了左侧 N 行 / 右侧 M 行`，与通配模式可同时使用。非法正则在 CLI 返回退出码 2（`invalid ignore line regex "…": …`），桌面端在输入卡下方显示红色错误条且不运行比较。CLI 使用可重复参数 `--ignore-line-regex '<REGEX>'`；规则保存在会话中并在重启后恢复。开启忽略行后仍会拒绝 hunk 写回（错误文字沿用 Ignore line patterns 提示）。
- 结果区可按文本筛选，并提供 Beyond Compare 风格五种视图筛选：**全部 / 差别 / 相同 / 上下文 / 次要**；**Ctrl+F** 把键盘焦点移到当前结果的筛选框，输入即过滤可见行（例如 `999`）；**Esc** 清空筛选并退出输入框、把方向键导航交还给结果表；**Previous / Next** 在当前可见差异间跳转并自动滚动到该行，文本 / 文件夹 / 表格 / 十六进制 / 归档视图也可用 **F8**（下一个）与 **Shift+F8**（上一个）循环导航；**↑ / ↓** 在当前筛选后的可见行间逐行上移 / 下移，不跳过相同的行，到首尾停住而不循环；**Home / End** 跳到当前可见行首 / 尾，**PageUp / PageDown** 每次移动 10 个可见行并在首尾截断（不循环）。
- **结果行正则筛选**：结果筛选条新增 **.**（正则）切换按钮；开启后筛选框里的查询按**不区分大小写**的正则表达式匹配，适用于文本、文件夹、压缩包、表格、十六进制五个结果视图。普通子串模式保持不变；无效表达式不会崩溃，而是匹配 0 行并在筛选条显示 `正则错误：…`。开关状态保存到 `Session.filter_regex`，旧会话缺失该字段时默认关闭。正则筛选与五种视图筛选可叠加，先做查询过滤，再计算上下文/差异等视图过滤。实测在 10 行文本（第 4 行一处修改）中：子串模式输入 `^line (1|2)$` 得 `0 / 10`，开启 .* 后得 `2 / 10`（第 1、2 行）；输入 `(` 得 `0 / 10` 并显示 `正则错误：regex parse error: … unclosed group`。截图 [regex-result-filter.png](docs/screenshots/regex-result-filter.png)。
- **逐 hunk 写回与 Undo write**：点选差异区中的任一行后，结果区显示 **`Hunk n of N`** 操作条；**Apply to right →** / **← Apply to left** 先生成完整结果预览（逐行编号），确认 **Write hunk** 才写入目标文件。只替换该差异区，其余文本与行尾保持；保持目标文件原编码（UTF-8 / UTF-8 BOM / UTF-16 LE / UTF-16 BE），对非法或有损解码文本拒绝写回。开启 **Ignore blank lines** 导致行视图有省略时会拒绝 hunk 传输，关闭后再比较即可。写入前自动把目标文件的原始字节备份到配置目录的 `backups/text-backup-<timestamp>/<filename>`；写后自动重新比较并显示绿色确认条、**Safety copy** 路径和 **Undo write** 按钮，按 F5/重新比较后仍可撤销；取消预览不会写盘。点击 **Undo write** 按原字节恢复最近一次写入的目标并重新比较。同一文本会话内，hunk、全文、单行和补丁写入共用一个有序 **Undo 栈**：多次写入后按钮显示 `Undo write (N)`，每点一次撤销最新一步并提示还剩几步，栈空后按钮消失。撤销后确认条会出现 **Redo write**（多次为 `Redo write (N)`），每点一次重做最新撤销并恢复对应的 Undo 能力；F5 后撤销/重做栈仍保留，任何新写入会清空 Redo 分支。切换工具、载入保存会话、交换输入或重启后撤销/重做栈清空，但所有备份仍留在磁盘且不自动清理。
- **全文自由编辑与 Undo write**：文本结果页的 **Edit full text:** 一行提供 **Edit left…** / **Edit right…**。对话框里用等宽多行文本框直接编辑整个文件，实时显示编码、行数/字符数与 modified 状态；未改动时 **Save text** 禁用，**Cancel** 丢弃草稿且不写盘。保存会用编辑框中的完整文本替换该文件（保持原编码/BOM；编辑框中的换行样式成为新内容的换行，因此不再保证原文件逐行 EOL 混合方式不变），并先自动把原字节备份到配置目录的 `backups/text-backup-<timestamp>/<filename>`。保存后自动重新比较，绿色确认条显示 **Safety copy** 路径与 **Undo write**；F5 后仍可撤销，点击即按原字节恢复并重新比较。有损解码的文本会被拒绝保存；全文写入与 hunk、单行和补丁写入共享同一多步 Undo 栈（见上），切换工具、载入保存会话或重启后栈清空，但备份仍在磁盘且不会自动清理。
- **差异行单行编辑与 Undo write**：文本结果选中差异 hunk 的行后，Hunk 操作条新增 **Edit left line…** / **Edit right line…**（该侧无原始行时禁用）。对话框标题和说明显示侧别和真实 1-based 行号，单行等宽输入框只改该行文本，状态行显示字符数与 modified；未改时 **Save line** 禁用、**Cancel** 不写盘。保存只替换该原始行，其余行、原混合 EOL 与文件编码保持，输入 CR/LF 会被核心拒绝；写前同样自动备份到 `backups/text-backup-*`，写后自动重比较并显示绿色 **Safety copy** / **Undo write**，Undo 按原字节恢复；单行写入也会压入同一文本会话的多步 Undo 栈。
- **撤销后重做（Redo write）**：文本写回（hunk、全文、单行、补丁）的 Undo 之后，绿色确认条会出现 **Redo write**（连续撤销 N 步后为 `Redo write (N)`）；每点一次重做最新撤销的字节并恢复对应的 Undo 能力。F5 / Re-compare 不清空 Redo 分支，任意新写入会丢弃 Redo 分支；备份目录继续留盘，不自动清理。
- **跨重启的文本恢复点（Text restore points…）**：安全副本保存到配置目录 `backups/text-backup-<timestamp>/<filename>`，并在旁边写 `*.fcompare-text-backup.json` 元数据（目标绝对路径、备份绝对路径、原始字节数，version 1）。文本结果页点击 **Text restore points…** 会列出带元数据的旧安全副本（最新优先，显示 UTC 时间、原始字节数、文件名）；没有元数据的旧备份不会显示，也不会被删除。选择一条后显示 `Original file` / `Safety copy` 绝对路径与恢复字节数，勾选确认后才能点 **Restore text file**。恢复会把该条安全副本的原始字节写回它记录的目标文件，自动重新比较并清空当前文本会话的 Undo/Redo 栈；恢复点保留，其他恢复点和文件不变，因此重启后仍可选择性恢复。同一份恢复点记录也由 CLI `fcompare text-backups [--backup-dir <DIR>]` 列出，`fcompare text-restore <序号或备份目录名> [--backup-dir <DIR>] [--apply]` 默认 dry-run 预览、加 `--apply` 才按原始字节恢复。限制：只处理带文本 sidecar 元数据的备份，不提供保留期限/自动清理、版本差异预览或批量恢复。
- **Unified diff 导出**：文本结果页 **Save patch…** 按当前左右文件和 3 行上下文生成标准 unified diff（与 CLI 文本模式的 diff 输出一致），经系统保存对话框写入 `.patch` / `.diff`；确认后才落盘，取消不写文件。生成基于当前磁盘文本与路径，不包含尚未保存的全文件编辑草稿。
- **严格应用 unified diff**：文本结果页 **Apply patch…** 通过系统打开对话框选择 `.patch` / `.diff`。核心要求每个 hunk 的上下文与行数精确匹配（不做 fuzz、不忽略空白）；支持多处 hunk、CRLF/LF 以及 `\ No newline at end of file`。左右两侧会自动尝试：只有一侧匹配就用该侧，两侧都匹配时优先左并提示可 Swap；两侧都不匹配时显示错误且不修改任何文件。预览显示目标文件、增/删/上下文行统计与完整结果，**Write patched file** 才写入；写前同样自动备份原字节到 `backups/text-backup-*`，写后自动重比较并显示 **Safety copy** / **Undo write**；取消不写盘。同一核心能力也通过 CLI `fcompare patch <TARGET> <PATCH>` 提供：默认把严格校验后的结果打印到 stdout，`--output <PATH>` 写新文件（已存在需 `--force`），`--in-place` 保留原编码写回并先生成原字节安全副本。
- 点击 **Report** 打开报告对话框：选择文本 / Markdown / HTML / JSON，实时预览后导出。
- CLI 支持标准 **unified diff** 输出、`--context N` 与 `--patch-out <PATH>`（仅文本模式；统一 diff 写入指定文件，stdout 仍照常输出 diff，非文本模式返回退出码 2）；`fcompare patch <TARGET> <PATCH>` 可严格应用 unified diff（预览 / `--output` / `--in-place`）。
- **CLI 文本恢复点**：`fcompare text-backups [--backup-dir <DIR>]` 按最新优先列出带 `.fcompare-text-backup.json` sidecar 的文本安全副本（1-based 序号、备份目录名、创建时间、原始字节数、目标与安全副本路径）；`fcompare text-restore <序号或备份目录名> [--backup-dir <DIR>] [--apply]` 默认 dry-run 只打印选中记录并提示未写入，`--apply` 才调用核心 `restore_text_backup` 按原始字节恢复该目标文件；成功退出 0，序号越界、找不到名称或恢复失败退出 2。默认备份根为配置目录下的 `backups/`；恢复不会删除记录，可供再次恢复。

### 📁 文件夹比较
- 递归比较目录树，自动匹配左右条目并归类为 **identical / different / left only / right only / type mismatch / renamed**。
- **可选重命名检测（Detect renames (same content)）**：只把一侧独有、另一侧独有且字节完全相同的普通文件配对为 **Renamed**（按路径顺序贪心配对，每个文件最多一次，目录不配对），显示 `旧相对路径 → 新相对路径` 并计入差异；默认关闭以保持逐项 only 分类。CLI 使用 `--detect-renames`。单向镜像写入时会在 **Sync preview** 中生成 **Rename** 动作（显示 `新相对路径 → 旧相对路径`），勾选确认并执行后才在目标端重命名；双向同步仍把它们列为留待人工审阅，不会自动改名。
- 默认按 64 KB 分块逐字节比较内容；可切换 **Quick test（大小 + 修改时间）** 并调整 0–60 秒时间容差。
- 递归、隐藏文件、比较内容、忽略路径大小写、跟随符号链接、glob 排除规则（如 `target, *.log, node_modules`）与同内容重命名检测（Detect renames）都可按需开关。
- **Include globs（包含过滤）**：Folder 输入卡的 **Include globs (files, comma separated)** 只保留匹配相对路径的普通文件；`*.md` 可跨目录匹配 Markdown 文件，带斜杠的 `src/**/*.rs` 按子路径匹配，CLI 对 folder/sync 新增可重复的全局 `--include <GLOB>`。空列表仍表示包含全部文件；**Exclude globs 优先**，命中的文件先被排除；目录仍保留为容器（即使其中没有匹配文件），非法 glob 会返回 `invalid include pattern ...`。该过滤在比较前生效，因此目录统计、重命名检测与 `fcompare sync` 计划都只包含筛选后的文件。
- 结果展示相对路径、左右大小、左右修改时间（UTC）；支持路径/状态筛选和仅显示差异。
- **单向文件夹同步**：结果页 **Sync preview…** 根据当前目录对照生成完整计划（create folder / copy / overwrite / rename / delete），逐条预览，可切换 Left → Right 或 Left ← Right。必须勾选风险确认后 **Apply sync** 才会写入；执行时先创建/复制/覆盖/重命名，后删除，任一复制或覆盖失败则跳过全部删除；类型不匹配的条目及其子项不会处理。
- **命令行同步 `fcompare sync`**：`fcompare sync <LEFT_DIR> <RIGHT_DIR> [--direction left-to-right|right-to-left|both-ways] [--apply] [--backup-dir <DIR>]`。默认 **dry-run** 只读打印完整计划（含 manual review 项），有差异退出 1、无差异 0、参数/IO 错误 2；只有 `--apply` 才写入。执行前复用同一套根目录/目标包含关系预检，并自动为要写入的目标根创建安全快照到 `--backup-dir`（必须位于目标之外）或默认 `backups/`，逐项报告结果与快照路径；可用 `fcompare backups` 查看托管恢复点，再用 `fcompare restore <组或快照名> [--apply]`（默认 dry-run）恢复整组快照，或仍在桌面 **Restore points…** 中查看与恢复。`--apply` 后仍有 manual-review 项、写入失败或 skips 时退出 1。目录过滤及 `--ignore-case --quick --no-recursive --include-hidden --include --exclude --detect-renames` 现在是 **全局参数**，可放在 `sync` 前或后。
- **双向智能同步（Left ↔ Right）**：第三方向 `Left ↔ Right (newer wins, fill missing)` —— 只有一侧存在的文件和目录会复制到另一侧补齐；两侧内容不同时，修改时间较新的一方覆盖较旧的一方，不删除任何文件；时间相同或未知的差异保持不动，并在预览中用琥珀色列出文件名供人工检查；类型不匹配条目仍跳过；同内容 Renamed 对仍只列入待人工审阅，不自动改名。
- **同步目标根安全校验**：点击 **Apply sync** 时，在任何快照创建或文件写入之前，先把左右比较根解析为真实位置（已存在的符号链接/junction 按真实路径处理，尚未存在的末尾组件按词法规范化）。左右根必须已存在、是文件夹、互不重复且互不包含；计划中的每一个目标还必须严格位于该方向实际会写入的根目录内。预检失败时不会创建快照，也不会创建目录、复制、覆盖或删除任何文件，对话框标红 `Sync was not applied: sync target folders must not overlap: ...` 并显示 “Sync finished with errors.”；即使关闭安全快照，此检查仍然生效。
- **安全快照与 Undo**：同步确认区默认勾选 **Create a safety snapshot before applying (enables Undo)**。确认执行时，先把本次会写入的每个根文件夹完整快照写入 fcompare 配置目录下的 `backups/sync-backup-<timestamp>`（双向时左右各一份），全部快照成功后才开始写入；对话框会显示快照汇总条目数与备份根目录，并提供 **Undo last sync**。撤销会恢复本次写入的全部根目录（双向时两侧同时恢复），成功后点 **Refresh comparison** 会回到同步前的差异；**Refresh comparison** 不会丢弃撤销机会，可重新打开 Sync preview 再 Undo。撤销仅在本次预览状态内提供（切换工具或重启后不再显示）。每次建立快照时会在快照目录旁写入 `.fcompare-backup.json` 元数据；文件夹结果页的 **Restore points…** 会列出所有带元数据的已保存快照（最新在前），选中后显示目标文件夹与快照路径，勾选确认后 **Restore snapshot** 可将该目标目录恢复到选中快照并自动重新比较。如果所选快照来自双向同步，对话框还会提供 **Also restore the other folder from this sync (paired snapshot).** 复选框（默认不勾选）：保持不勾选时只恢复当前目标，勾选后会把同一同步产生的配对快照一并恢复，警告文案与确认项同步切换为 both target folders；恢复后快照仍留在列表中；默认不自动清理旧快照。对话框的 **Retention** 区域可选择保留 1/5/10/20 个最新同步集合，只对超出数量的整组旧安全快照显示清理数量；须再次勾选确认并点 **Delete old snapshots** 才会永久删除，较新的恢复点保留。升级前没有元数据的旧快照不会出现在列表中，仍可手动取回。

### 🗜️ ZIP 归档比较
- 只读解析两个 `.zip` 的中央目录，按条目路径配对并比较 CRC32 与未压缩大小；支持 Stored 与 Deflate 条目，不依赖 `zip` crate。比较阶段不写入磁盘，只有显式预览、Extract 或 Extract all 时才读取条目内容。
- 自动补齐隐式目录（例如只有 `sub/inner.txt` 时也列出 `sub/`），逐项显示左右未压缩大小、压缩后大小、CRC32 与状态；支持路径/状态过滤、仅显示差异、上一处/下一处。
- **单条目内容预览**：点击任一条目后，结果下方显示 **Entry detail** — 左右归档各自的大小、压缩大小、CRC32 与压缩方法；有内容的条目可点 **Preview left** / **Preview right**，在只读对话框中查看内容。文本条目按原样显示，二进制条目显示为逐字节 Hex + ASCII dump；单次预览最多 64 KiB 并明确提示截断。预览前仍会完整解压并校验该条目的 CRC32，但不会落盘或修改归档。
- **单条目导出（Extract）**：选中文件条目后，**Entry detail** 中 **Extract left…** / **Extract right…** 会打开系统保存对话框，默认建议该条目的文件名；确认后先在内存中完整解压并校验 CRC32，再把该条目的原始字节写到选定路径。取消不写盘；已有目标文件的覆盖由系统对话框确认；目标指向源归档本身时拒绝。归档本身仍只读，不修改、不参与文件夹同步，也不提供导出 Undo。CLI 提供 `fcompare extract <ARCHIVE> <ENTRY> <OUTPUT> [--force]`，已存在的输出需 `--force`，目录、加密/未知方法及未找到的条目均返回退出码 2。
- **整包导出（Extract all）**：归档结果页顶部提供 **Extract all left…** / **Extract all right…**，通过系统文件夹选择器选定**新的或空文件夹**后，才把该归档中的全部文件条目完整解压并逐条校验 CRC32，再写入对应相对路径；隐式目录与显式目录会按需创建。全部条目路径先经过安全校验（拒绝绝对路径、盘符/冒号、`.`/`..`、空组件与尾随点/空格），阻止 Zip Slip 越界写入；目标目录已存在且非空时拒绝执行。中途失败的条目不会留下半写文件，但此前已完成写入的条目不会回滚。CLI 提供 `fcompare extract-all <ARCHIVE> <OUTPUT_DIR>`（同样只接受新目录或空目录，错误返回退出码 2）。
- 加密条目、未知压缩方法或目录条目不提供内容预览（前两者仍会列出并标记）；损坏的归档或越界结构显示错误。归档本身始终不修改、不写入，也不会自动解压到磁盘；整包导出只写入你明确选定的新/空文件夹。

### 📊 表格比较
- 自动识别逗号、制表符、分号、竖线分隔的 CSV/TSV；也可手动选择分隔符。
- 桌面 Table 模式也能直接读取 **Excel `.xlsx`** 工作簿（只读）：默认读第一张工作表，也可以在桌面 **XLSX worksheet** 输入工作表名（不区分大小写）或从 1 开始的位置，CLI 用 `--xlsx-sheet`。解析 workbook、关系、sharedStrings 与 worksheet，支持共享字符串、内联字符串、布尔、数值与公式缓存值；桌面与 CLI 的 Table 模式及 CLI `auto` 都支持 `.xlsx`。不解析单元格样式/日期格式，不写回；`.xls` 仍不支持。
- **JSON / JSON Lines 作为只读表格数据源**：`.json` 需要是对象数组，`.jsonl` / `.ndjson` 每行一个 JSON 对象；桌面 Table 模式与 CLI `--mode table`、`auto`（按扩展名）都支持。列名取所有记录键名的排序并集，缺失属性或 `null` 显示为空单元格，嵌套对象/数组按紧凑 JSON 文本比较；支持通用表格的键列、比较列、忽略大小写/空白、空行忽略等选项。比较的是映射后的表格，不比较原始 JSON 缩进、键顺序或标点风格；混用 JSON 与非 JSON 表格输入会被明确拒绝。
- 首行可作表头；支持**键列对齐**（如 `1, 3`，用于对齐不同顺序的记录）和**比较列选择**。比较列会真正参与表头与行的相等判定（未选列的差异被忽略）；CLI 用 0-based `--compare-columns 0,1`，`--keep-empty-rows` 可保留全空记录（默认跳过）。
- **数值容差**：桌面 **Numeric tolerance** 或 CLI `--numeric-tolerance <VALUE>`（默认 0 = 精确）为比较列中的有限数字设置绝对容差；仅当两侧规范化后的值都能解析为有限 `f64` 且差值 `<= tolerance` 时视为相等，文本/非数字仍按原规则比较。另有 **Relative numeric tolerance** / CLI `--relative-numeric-tolerance <VALUE>`：当 `|左-右| <= relative × max(|左|, |右|)` 时视为相等（例如 `0.01` 表示约 1%）；绝对或相对任一条件满足即可。可用桌面 **Tolerance columns (1-based)** 或 CLI `--numeric-tolerance-columns <COLUMNS>` 把两类容差限制在指定比较列；留空时所有比较列共用同一组容差，其他比较列按精确匹配。键列保持精确匹配；负数、NaN 与 Infinity 被拒绝。行对齐键仍按精确文本计算，但落在 `Replace` 中的行若比较列在容差内完全相等，会归为 Equal（不误报 changed）。
- 忽略大小写/空白/空行；结果行摘要显示哪些列发生变化、哪些记录新增/删除/修改。
- 点击结果行打开 **Record detail**，逐列对照 Left/Right，差异单元格高亮。

### 🖼️ 图片比较
- 逐像素、逐通道比较 PNG / JPEG / GIF / WebP / BMP，支持尺寸不同自动对齐统计。
- 通道容差滑杆 0–255 + Ignore alpha；统计左右尺寸、差异像素数、占比、最大通道差、平均绝对误差。
- 并排显示 Left / Right 原图与**差异叠加图**（容差内像素淡化，变化区域高亮），本地解码后缓存为 CPUI `Bitmap`。
- 预览上方提供图片缩放条（− / 百分比 / + / Fit）：在 50%–200% 间按 1.25 倍步长缩放并夹取，Fit 回到 100% 并重置平移到左上角，重新比较后也恢复默认 100%；放大超过视口时进入固定大小的双向可滚动视口，可用 **Pan ← / → / ↑ / ↓** 按钮、滚轮或按住左键拖动平移，三个预览同步滚动；只改变预览显示，不改变文件、统计或差异叠加计算。

### 🧬 十六进制比较
- Hex + ASCII 双栏，按字节偏移对齐，每 16 字节一行；变更字节、插入/删除范围有独立配色与标记。
- 结果摘要给出两侧大小、替换（L→R）/插入/删除字节数及 hunk 数；支持行筛选、仅差异、上一处/下一处。
- 大文件只渲染可见行（CPUI list 虚拟化 + canvas 自绘）。

### 🎵 MP3 比较
- 解析 MPEG-1/2/2.5 帧头，逐帧统计：版本、Layer、采样率、声道、首帧/平均码率、帧数、采样数、时长。
- 识别 CBR/ABR 与 VBR，报告 Xing/Info/VBRI 头与声明帧数、ID3v2 长度、ID3v1 是否存在、文件大小。
- **ID3 标签字段级比较**：解析 ID3v2.2 / v2.3 / v2.4 文本帧（UTF-8、UTF-16 BOM/LE/BE、ISO-8859-1），无 v2 字段时回退 ID3v1；逐项显示 Title、Artist、Album、Album artist、Track、Disc、Year、Genre、Composer，不同字段高亮并进入 “What differs” 摘要；Text / Markdown / HTML / JSON 报告也会列出相同的 ID3 字段行。
- 左右元数据与 ID3 标签逐项对照；不同项高亮，并给出“差异摘要”（如时长差、帧数差、标题差异）。**音频不解码、内容不上传**。

### 🏷️ 版本号比较
- **SemVer 2.0.0**：支持 `v` 前缀、缺省 patch、预发布标识与构建元数据；构建元数据不影响优先级。
- **Natural** 自然排序（`file9 < file10`）；**Auto** 自动判断形似 SemVer 的输入。
- 结果页显示归一化版本、逐 token 列表、组件差异（major/minor/patch/prerelease/build）、先后结论与同主版本兼容性提示。

### 🔀 三路文本合并
- Base（共同祖先）、Left（ours）、Right（theirs）三栏，可粘贴文本或用原生文件对话框加载 `.txt` 等文本文件。
- 使用 `similar` 的 diff3 式合并：非重叠修改自动合并，重叠部分写成标准冲突标记：`<<<<<<< LEFT` / `||||||| BASE` / `=======` / `>>>>>>> RIGHT`。
- 给出冲突数、结果行数，冲突行高亮；**Save result…** 将合并结果写到你选择的文件。
- **逐冲突解决**：每个冲突区展示 Left / Base / Right 三栏摘要，可选 **Use left**、**Use right**、**Use both (left then right)** 或 **Keep base**；顶部显示 `n / m decided`，支持 **Clear choice** 与 **Reset choices**。全部决定后自动切换为无标记的解析预览并以绿色 **All conflicts resolved** 标示，**Save resolved…** 写出最终文本（未全部决定时仍可保存带标记的原始结果）。核心提供 `parse_conflicts` / `resolve_conflicts`，可独立测试与复用。
- **手工编辑合并结果**：点 **Edit result…** 打开完整结果编辑对话框，可直接改写任意行，包括尚未解决的冲突区。状态行实时显示行数、字符数、冲突标记数量和是否 modified；仍有冲突标记时给出琥珀色提醒，但允许明确保存为字面文本。点 **Apply edits** 后预览切换为绿色 **Edited result**，底部操作变为 **Discard edits** / **Save edited…**，原生保存对话框会写出修订后的内容。选择任一冲突选项、重置选择、修改输入或重新 Merge 都会清除手工覆盖，以新生成结果为准。
- **命令行三路合并**：`fcompare merge <BASE> <LEFT> <RIGHT> [--output <PATH>] [--force]` 使用同一套 core 和 diff3 冲突标记。默认把合并后的文本写到 stdout；`--output` 写入文件（已有文件须 `--force`，自动创建父目录）。干净合并在 stdout 输出结果并退出 `0`，仍有冲突标记时写出带标记结果并退出 `1`，读取或写入错误退出 `2`。CLI 输出为 UTF-8 文本。

### 🗂️ 命名保存的比较会话
- 顶栏 **Sessions…** 打开 **Saved sessions** 对话框。给当前设置起一个名字后点 **Save current**，就会把这套比较的**模式、左右路径、所有引擎选项（文本忽略规则、目录递归/排除、表格键列、图片容差、版本 scheme 等）与 Version 模式的左右版本值**保存到本地会话库；不保存任何文件内容、比较结果或撤销历史。
- 会话列表显示名称与模式，选中后下方显示保存的路径/版本输入，并自动执行一次比较：加载会替换当前输入与选项、清空旧结果，然后恢复到保存时的模式与设置。
- 同名（忽略大小写和多余空白）再次保存会覆盖并置顶已有的会话，按钮文案变为 **Update saved**，不产生重复项；新名字点 **Save current** 创建新条目。**Load session** 载回，**Delete saved session…** 需要再点一次确认才删除（只删除保存的设置，不会碰被比较文件）。所有状态直接写入 `%APPDATA%\fcompare\sessions.json`，重启后仍在；保存前会校验非空名称且最长 80 字符。
- 命名会话与自动保存的“上次会话”是两套数据：底部自动保存仍会随编辑更新，命名会话只在点保存/更新时改变。纯本地功能，CLI 不提供会话库操作。

### 📄 报告与 CLI
- 桌面端 Report 对话框支持 **Plain text / Markdown / HTML / JSON** 四种格式，带预览和原生保存对话框。
- 随附命令行 `fcompare`：8 种模式 + `auto`，与桌面端共用 `fcompare-core`。
- CLI 支持 `--json` 输出、`--report <path>`（按扩展名推断格式或 `--report-format` 指定）、文本模式 unified diff；`--patch-out <PATH>` 可把它同时写入文件（非文本模式会以退出码 2 拒绝）。
- CLI 的 **`fcompare patch <TARGET> <PATCH>`** 子命令严格应用 unified diff：默认校验后把结果文本打印到 stdout；**`--output <PATH>`** 写入新文件（已存在默认拒绝，需 `--force`）；**`--in-place`** 写回 TARGET 并在配置目录 `backups/` 保留原字节安全副本（可用 `FCOMPARE_CONFIG_DIR` 指定根目录）。上下文/行数不匹配或 header-only 补丁返回退出码 2 且不修改文件。
- 桌面端文本结果页有 **Save patch…**，经系统保存对话框导出统一 diff；核心 `unified_diff` 是两端共用的同一条生成路径。旁边的 **Apply patch…** 用系统打开对话框选择补丁，严格校验后预览，确认才写回并保留原字节安全副本与 **Undo write**。
- **`fcompare sync`** 与桌面端共用 `compare_folders` / `plan_sync` / `apply_sync_with_backups`：默认 dry-run 只读打印计划；`--apply` 才写入并自动建立安全快照（`--backup-dir <DIR>` 可指定备份根，必须位于目标之外）。`--direction` 支持 `left-to-right`（默认）、`right-to-left`、`both-ways`；dry-run 有改动退出 1，成功应用且无待人工审阅项退出 0，有 manual-review 项、写入错误或跳过删除时仍退出 1，参数/IO 错误退出 2。`fcompare backups [--backup-dir <DIR>]` 按最新优先列出带 `.fcompare-backup.json` 的恢复点（同步组、目标、快照目录与条目数）；`fcompare restore <GROUP_OR_SNAPSHOT> [--backup-dir <DIR>] [--apply]` 默认只打印将恢复的快照与目标，`--apply` 才用 `restore_sync_backups` 恢复：选择组会恢复同组全部快照（双向同步两侧一起恢复），也可用快照目录名只恢复一条；成功退出 0，找不到选择项或恢复失败退出 2。dry-run 不改磁盘，列表与恢复的默认根仍是配置目录下的 `backups/`。
- 退出码：`0` = 相同、同步完成且无 manual-review 项、`patch`/提取成功或干净的三路合并；`1` = 有差异或不一致、`sync` 计划有待处理动作或有 manual-review 项、或 `merge` 结果仍有冲突标记；`2` = 错误或用法错误（含补丁不匹配、同步预检失败）。

```bash
# 文本：标准 diff（stdout）并导出 Markdown 报告
cargo run -q -p fcompare-cli -- --mode text old.txt new.txt --report diff.md --report-format markdown

# 文本：把统一 diff 另存为 .patch（stdout 仍打印 diff）
cargo run -q -p fcompare-cli -- --mode text --patch-out changes.patch old.txt new.txt

# 严格应用补丁：默认把校验后的完整结果打印到 stdout，不修改原文件
cargo run -q -p fcompare-cli -- patch old.txt changes.patch

# 把应用后的完整文本写到新文件（已存在会被拒绝，除非再加 --force）
cargo run -q -p fcompare-cli -- patch old.txt changes.patch --output new.txt

# 原地写回（保留原编码，先保存原字节安全副本；FCOMPARE_CONFIG_DIR 可指定备份根目录）
cargo run -q -p fcompare-cli -- patch old.txt changes.patch --in-place

# 三路合并：默认打印到 stdout；有冲突标记时退出码为 1，写文件可加 --output
cargo run -q -p fcompare-cli -- merge base.txt left.txt right.txt --output merged.txt

# 自动判断表格并输出 JSON
cargo run -q -p fcompare-cli -- --json --mode table left.csv right.csv

# XLSX：两本工作簿比较第一张工作表（也可让 auto 按 .xlsx 扩展名选择 Table）
cargo run -q -p fcompare-cli -- left.xlsx right.xlsx

# XLSX：按名称（不区分大小写）或从 1 开始的位置选择工作表
cargo run -q -p fcompare-cli -- --xlsx-sheet Data left.xlsx right.xlsx

# JSON / JSON Lines：auto 按扩展名选 Table，也可显式写 --mode table
cargo run -q -p fcompare-cli -- --json left.json right.json
cargo run -q -p fcompare-cli -- --mode table left.jsonl right.jsonl

# 表格：只比较 id/name 两列（0-based），并保留全空行
cargo run -q -p fcompare-cli -- --mode table --compare-columns 0,1 --keep-empty-rows left.csv right.csv

# 文件夹：只比较顶层、排除 target、只看有差异的条目（默认只读）
cargo run -q -p fcompare-cli -- --mode folder --no-recursive --exclude target left_dir right_dir

# 文件夹：把字节完全相同的左右单侧文件报告为 renamed（可选，默认关闭）
cargo run -q -p fcompare-cli -- --mode folder --detect-renames left_dir right_dir

# 文件夹同步：默认 dry-run，只读打印完整计划（不改磁盘、不创建快照）
cargo run -q -p fcompare-cli -- sync left_dir right_dir

# 确认执行 Left → Right 镜像；先安全快照到指定备份根，再执行与桌面相同的计划
cargo run -q -p fcompare-cli -- sync left_dir right_dir --apply --backup-dir backups

# 双向 newer-wins / fill-missing；方向也可为 right-to-left
cargo run -q -p fcompare-cli -- sync left_dir right_dir --direction both-ways --apply

# 查看已保存的同步恢复点（列出同步组、目标与快照名）
cargo run -q -p fcompare-cli -- backups --backup-dir backups

# 默认只预览恢复；传入同步组（或快照目录名）并加 --apply 才会恢复整组快照
cargo run -q -p fcompare-cli -- restore sync-1797674261181 --backup-dir backups
cargo run -q -p fcompare-cli -- restore sync-1797674261181 --backup-dir backups --apply

# 列出跨重启的文本恢复点；默认只预览，按序号（1=最新）或备份目录名加 --apply 才恢复原始字节
cargo run -q -p fcompare-cli -- text-backups --backup-dir backups
cargo run -q -p fcompare-cli -- text-restore 1 --backup-dir backups
cargo run -q -p fcompare-cli -- text-restore text-backup-1797675222767 --backup-dir backups --apply

# 图片：每通道容差 12，忽略 alpha
cargo run -q -p fcompare-cli -- --mode image --tolerance 12 --ignore-alpha a.png b.png

# 版本、十六进制、MP3
cargo run -q -p fcompare-cli -- --mode version 1.4.0-rc.1 1.4.0
cargo run -q -p fcompare-cli -- --mode hex left.bin right.bin
cargo run -q -p fcompare-cli -- --mode mp3 left.mp3 right.mp3

# ZIP 归档：读取中央目录逐条对照（只读，不修改归档）
cargo run -q -p fcompare-cli -- --mode archive left.zip right.zip

# 从归档提取单个条目：CRC32 校验通过后才写出到指定文件
cargo run -q -p fcompare-cli -- extract left.zip changed.txt out/changed.txt

# 把整个归档安全提取到新的或空文件夹：先校验条目路径，再逐条解压校验 CRC32
cargo run -q -p fcompare-cli -- extract-all left.zip out/expanded
```

> 说明：工作区里的 `fcompare-cli` 包和桌面包最终都名为 `fcompare.exe`，在同一个 `target/debug` 目录会互相覆盖。请按下面的 `cargo run -p ...` 命令运行；需要同时保留时，先复制一份已经构建的可执行文件。

### 🎨 桌面体验
- 上手指引页使用左侧导航：COMPARE（八种模式）+ TOOLS（Three-way merge）；底部是“featherweight”标语卡。
- **Beyond Compare 式双栏结果工作区**：比较成功后自动收起导航，把窗口宽度让给左右两栏。顶部并排显示 **LEFT / RIGHT 路径条**（版本模式显示两侧版本号）、紧凑的差异摘要与操作条，下方是铺满宽度的对齐差异行；`Tools` 按钮可随时展开/收起导航，切到三路合并时也会自动收起，给三栏留出更多空间。
- 顶栏提供 **Sessions…**（命名会话库）、**Edit inputs / Report**（仅在有结果时）、主题切换 **System → Light → Dark** 与 **About**。明暗两套完整配色均通过窗口截图验证。
- 原生文件选择/保存对话框；也可在输入框直接输入或粘贴路径。
- **剪贴板复制**：结果页顶栏 **Copy paths** 一次复制左右两侧路径（版本模式复制左右版本号）；报告对话框 **Copy report** 复制当前所选格式的完整预览；文本结果选中差异 hunk 后可用 **Copy left line** / **Copy right line** 复制该行（不存在的一侧禁用）；三路合并结果提供 **Copy result** 复制当前预览全文（含尚未解决的冲突标记）；表格结果选中记录后，**Record detail** 右侧提供 **Copy left row** / **Copy right row**，把该侧记录按列顺序复制为一行 TSV（单元格含制表符、换行或引号时用 RFC 4180 风格双引号包裹，内部引号加倍）。写入 CPUI 原生剪贴板后右下角会出现对应 toast。
- 拖放文件到窗口：拖入 **两个** 文件自动填入左右并比较；拖入 **一个** 文件填入左侧。
- 会话自动保存：上次模式、左右路径、各引擎选项、过滤开关、最近文件、主题，下次启动恢复。`最近` 入口点击即可载回并重新比较；结果不会持久化，启动时回到欢迎页。需要长期保存多套常用设置时用 **Sessions…** 命名会话库。
- 状态与错误就地显示；文件不存在、版本格式错误、MP3 解析失败等不会静默。
- 快捷键：**F5** 比较 / 合并；**Ctrl+R** 在比较模式重新比较；**Ctrl+F** 聚焦当前结果的 **Filter rows…** 筛选框（输入即实时过滤；**Esc** 第一次清空非空筛选并退出输入框，筛选为空时仅退出输入框）；文本 / 文件夹 / 表格 / 十六进制 / 归档结果中 **F8** 选下一个差异、**Shift+F8** 选上一个差异（跳过非差异行，到达末尾/开头后循环；对话框打开时不触发）。**↑ / ↓** 在当前筛选后的可见行间上 / 下移动一行（不跳过相同行，到首尾停住；筛选输入框聚焦时由输入框接收方向键，不移动选中行）；**Home / End** 跳到可见行首 / 尾，**PageUp / PageDown** 每次移动 10 个可见行并在首尾截断，不循环。
- 中文主界面：侧栏菜单、顶栏操作、模式名称、输入表单（标签、复选框、占位提示与说明）、文本结果工具条与差异块操作、摘要/列标题和视图筛选，以及表格/图像/十六进制/MP3 明细面板和三方合并工作区均已中文化（2026-12-20 扩展）。README、调研与路线图中文。可访问性：标准 CPUI 控件在 Windows UIA 树中可读可操作；自绘结果行带 `aria_label`（逐行读出），可通过 UIA Invoke 直接驱动按钮。

### 🔒 本地优先
- 没有遥测、网络请求或账号；文本、图片、MP3 等只在本机读取并比较。
- 比较引擎本身只读；只有你主动保存报告/合并结果、在归档结果中显式 Extract / Extract all，或在目录结果中打开 **Sync preview**、勾选确认并点 **Apply sync** 时，才会写入目标目录。同步确认区默认先为整个目标目录保留安全快照，可在同一对话框 **Undo last sync** 立即恢复，或稍后从结果页 **Restore points…** 选择一条已保存的同步快照恢复到其目标文件夹（可选同时恢复双向同步的同组配对快照）；不会进回收站，默认也不会自动清理；可在 **Restore points…** 对话框的 **Retention** 区域主动选择保留数量并确认清理旧的整组同步快照。配置写入 `%APPDATA%\fcompare`（可用 `FCOMPARE_CONFIG_DIR` 改到别处）。
- 默认目录：`%APPDATA%\fcompare\{session.json,recent.json,prefs.json,sessions.json}`（`sessions.json` 是 **Sessions…** 的命名会话库），以及同步快照 `backups\sync-backup-<timestamp>` 与相邻的 `.fcompare-backup.json` 元数据（用于 **Restore points…** 列表；手工删除某个快照或占用文件后会从列表消失）；最近的对照对最多保留 12 条，界面只展示前 3 条。快照默认不会自动清理；可在 **Restore points…** 的 **Retention** 选择保留 1/5/10/20 个最新同步集合并确认清理，也可手动删除旧的 `backups` 子目录。

## 🚀 使用

需要 **Rust 1.90+**（`rust-toolchain.toml` 使用 stable）。

```bash
# 在工作区根目录构建并运行桌面端
cargo run --release -p fcompare

# 或直接运行构建好的 release 版
target\release\fcompare.exe
```

CLI 请用 `-p fcompare-cli`，例如 `cargo run -q -p fcompare-cli -- --help`。独立分发时可直接运行 `dist\fcompare-cli.exe --help`；桌面版是 `dist\fcompare.exe` 或直接 `cargo run --release -p fcompare`。完整参数见 `--help`。

**首次使用建议：** 选一个模式 → 左右输入路径（或 Browse / 拖放）→ 按 **F5** 或 **Compare now** → 在全宽双栏工作区查看结果和差异摘要 → 需要时打开 **Report**。文件夹结果可先看 **Sync preview…**（确认前不会写入）；目录与表格结果行可点击；`Previous / Next` 定位当前过滤条件下的差异。输入卡片在结果页可用 **Edit inputs** 展开；点顶栏 **Tools** 可重新打开模式导航。

### 持续集成与发布

- `push` 到 `main` 和 `pull_request`：[ci.yml](.github/workflows/ci.yml) 在 `windows-latest` 上执行格式化检查、零警告 Clippy、全部测试，并分别构建桌面端和 CLI（CLI 使用独立 target 目录，避免两者同名 `fcompare.exe` 互相覆盖）。
- 推送 `v*` 标签：[release.yml](.github/workflows/release.yml) 校验标签版本与 `Cargo.toml` 一致，在 Windows 上测试并构建桌面端与 CLI，发布带 README/许可证的 ZIP、独立桌面/CLI exe 和 `SHA256SUMS` 到 GitHub Release。示例：`git tag v0.1.0` 后 `git push origin v0.1.0`。

### 配置与可移植性

- `FCOMPARE_CONFIG_DIR=<目录>` 可把自动会话、命名会话库、最近文件、主题偏好全部放到指定目录（例如放在 U 盘里做便携使用）。
- 报告文件扩展名：`.txt`、`.md`、`.html`、`.json`；桌面对话框里直接选格式。
- 无安装包；单个可执行文件配带资源图标由 `build.rs` 嵌入 Windows 资源。

## 🏗 架构

```
crates/
  fcompare-core        纯 Rust 比较引擎库，无 UI 依赖；同时被桌面端和 CLI 使用
    text.rs            similar 行级对齐 + 词级片段、忽略规则、hunk、unified diff
    folder.rs          walkdir + globset；64 KB 分块内容比较、快速判定、状态分类
    archive.rs         只读 ZIP 中央目录解析、CRC32/大小比较、隐式目录、条目内容只读预览、单条目校验导出与整包安全导出（仅新/空目录、防路径穿越）
    sync.rs            目录单向/双向同步：只读计划、方向切换、确认执行、失败跳过删除、安全快照、恢复点元数据、选择性/配对组恢复、显式保留数量与旧快照清理
    table.rs           csv 解析、分隔符探测、键列/比较列、行与单元格差异
    json_table.rs      JSON / JSON Lines 只读表格投影（键名并集、缺失/null 空单元格、嵌套值紧凑 JSON）与文件比较入口
    xlsx.rs            ZIP/XML 读取 Excel .xlsx 工作簿与工作表选择，转换成交给表格引擎的列/记录
    image_compare.rs   image 解码、RGBA 像素比较、容差、差异叠加 RGBA
    hex.rs             字节对齐、16 字节行、替换/插入/删除/hunk 统计
    mp3.rs             MPEG 帧头扫描、位率/采样率表、Xing/VBRI/ID3、时长统计
    version.rs         SemVer 2.0.0、自然数字排序、token 化与组件差异
    merge.rs           similar diff3 文本合并（冲突标记）
    report.rs          Report 数据模型 + text/Markdown/HTML/JSON 渲染与写出
    session.rs         Session / RecentFiles / SavedSession / SessionLibrary（serde JSON；命名会话校验、覆盖、持久化）
  fcompare-cli         clap CLI：全部模式、unified diff、JSON/报告输出、退出码
apps/
  fcompare-desktop     CPUI 0.4 桌面端（纯 CPU 渲染）
    main.rs            窗口 Options（1320×860、最小 1000×680、字体、图标、app_id）
    app.rs             FCompareApp：状态、工具栏/导航、比较调度、报告/同步/命名会话/About 对话框、快捷键、持久化
    views.rs           输入卡片/欢迎页/结果 chrome + 文本视图 + 目录视图 + 归档视图与条目详情
    detail_views.rs    表格、图片、十六进制、MP3、版本的结果视图 + 报告/关于对话框 + 合并视图
    theme.rs           品牌色、亮/暗 Palette、Theme 构建、差异语义色、格式化工具
    config.rs          配置目录、主题偏好与命名会话库读写
    build.rs           Windows 图标/版本资源（winresource）
    assets/            icon-{16..1024}.png、fcompare.ico、logo.svg
tools/generate_assets.py   品牌图标/资产生成脚本（Python + Pillow）
docs/                      CPUI 调研、能力矩阵、截图
```

**数据流**：UI 事件 → `FCompareApp::run_compare` / `run_merge` 调用 `fcompare-core` → 结果枚举 `Results::{Text,Folder,Archive,Table,Image,Hex,Mp3,Version}` 保存在 `app.results` → `views` / `detail_views` 只读渲染。`run_compare` 自动选择入口前会把结果从 `app.results` 临时取出，再把旧结果放回或保存新结果，避免借用冲突。引擎计时用 `Instant`，UI 帧不做比较/解码重活。

**品牌**：沿用 fhdc 系列的结构与气质：左侧 Logo（两张文档叠加一支金色羽毛，青绿渐变圆角底）、`fcompare` / `featherweight compare` 字标；“One featherweight workbench. Eight compare engines and a three-way merge. Local, native and fast.” 为左下角品牌句。主色 light `#0f766e` / dark `#2dd4bf`，与 fhdc 的鸿蒙蓝区分。

## 🧪 质量

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p fcompare
```

已执行的验证（2026-12-19，Windows）：

- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
- `cargo test --workspace` 通过：**207 项测试全部通过，0 失败**（`fcompare-core` 174 项 + CLI 24 项 + 桌面端 9 项）。
- `cargo run -q -p fcompare-cli -- --help` 正常；文本模式统一 diff + Markdown 报告、表格 JSON 输出手工 smoke 通过。
- **真实窗口冒烟**：CUA 启动桌面端并通过 Windows UIA 填值/Invoke，依次验证：文本差异结果与行内高亮 → 报告对话框预览 → 三路合并样例与冲突输出 → 版本比较 → 文件夹结果 → 表格结果与行明细 → 图片结果与差异叠加预览 → 十六进制 → MP3（随后以带 ID3v2.3 标签的夹具 F5 回归：标题 / 专辑 / 曲目 / 作曲 4 项字段差异同时显示在摘要和属性行）→ 主题切换（System/Light/Dark）→ About → 重启后会话/路径/主题恢复；重设计后验证了 Beyond Compare 式全宽双栏、路径条、侧栏自动收起与 **Tools** 展开/收起；文件夹同步在临时目录对验证 **Sync preview**（未勾选时 Apply 禁用）→ 勾选 → **Apply sync** 成功摘要 → 磁盘左右文件哈希一致 → **Refresh comparison** 显示 IDENTICAL。安全快照路径又验证了一整轮可逆同步：默认勾选快照 → **Apply sync** → 显示快照条目数与路径 → **Refresh comparison** → 重新打开 Sync preview 仍保留 **Undo last sync** → Undo → `Sync undone` 摘要 → 磁盘目标目录文件 SHA-256 指纹与同步前一致 → **Refresh comparison** 回到 9 条差异。三路合并逐冲突解析在真实窗口中验证 **Use left / Use right / Use both / Keep base**、**Clear choice / Reset choices** 与无标记预览切换，并用原生 **Save merged result** 对话框实际保存到磁盘后核对内容一致。文本 hunk 写回在真实窗口验证：点选差异行 → Hunk 操作条 → 预览对话框（先 Cancel 确认未写盘）→ Write hunk 右向写回 → 自动重比较剩 1 个差异 → 选另一 hunk 向左写回 → 两侧 IDENTICAL；磁盘内容核对通过。随后又验证了 hunk 写前自动安全副本与 **Undo write**：Write hunk 生成 `text-backup-*` 目录与原始 32 字节 right.txt，绿色条显示 **Safety copy** 与 Undo write → F5 后仍保留 → Undo write 恢复原字节（目标 SHA-256 与备份一致）并重新比较。修复了目录时间戳（毫秒被当秒）、hunk 预览 CRLF 行尾显示 `\r`、警告与若干测试断言。全文编辑也在真实窗口验证：**Edit left…** 打开全文对话框 → 用 UIA 改成 `epsilon EDITED` → 状态显示 modified 且 **Save text** 启用 → 保存生成 `text-backup-*/left.txt` 并自动重比较 → **Undo write** 恢复原始 32 字节（与备份 SHA-256 一致）→ 再次打开编辑后 **Cancel** 丢弃改动、磁盘哈希不变。补丁导出也已验证：CLI `--patch-out` 写出的 172 字节 patch 与 stdout 完全一致，非文本模式返回退出码 2 且不创建文件；桌面 **Save patch…** 在真实系统保存对话框写入 `ui-export.patch`，与 CLI 输出逐字节一致（SHA-256 相同），取消保存对话框无错误。严格补丁应用也已验证：**Apply patch…** 经真实系统打开对话框选择该 patch → 预览 `1 hunk · +2 added · -2 removed · 3 context lines · left text` → Cancel 不写盘 → **Write patched file** 后左侧更新、两侧 IDENTICAL，绿色条显示 Safety copy 与 Undo write → Undo 恢复原字节；Swap 后同一 patch 自动改为目标 right text，同样可应用并撤销。CLI `patch` 子命令也已 smoke：审阅输出与右文件 SHA-256 相同，`--output` / `--force` 守卫、`--in-place` 生成原字节安全副本、对已打补丁文件返回退出码 2 且哈希不变；原有文本比较和 `--context` 回归正常。双向同步也已用新夹具验证：8 entries（3 different、2 left only、3 right only）→ 选择 Left ↔ Right → 预览 3 copy · 2 create folder · 2 overwrite · 0 delete · 57 B → 勾选确认并 Apply → 右侧获得左侧较新的 left-newer，左侧获得右侧较新的 right-newer，互填 only-left/only-right、left-empty、right-dir/inner，tie.txt 保持不变（预览提示 1 个时间相同/未知的差异）；执行后 Refresh 显示仅 tie.txt 不同；Undo last sync 后两个目录的完整指纹（含文件和目录）与 before.txt 完全一致。修复了双向执行后同步对话框底部溢出的布局问题（已应用后隐藏执行前警告、快照路径汇总为备份根目录），再次应用/撤销并在真实窗口确认按钮与摘要完全可见。
- ZIP 归档比较已通过 CLI JSON 与真实窗口验证：`--mode archive` 与 `.zip` 自动识别均可比较；`archive-smoke` 夹具显示 5 个左条目对 7 个右条目（3 identical、1 different、1 left only、3 right only）；窗口显示 Entry / Left size / Right size / Left CRC32 / Right CRC32，差异高亮、过滤、Next 选择与 Report 预览（`ZIP archive comparison`）均可用。归档比较与预览不写入磁盘。归档条目详情、内容预览与单条目导出也已通过真实窗口验证：选中 `changed.txt` 后出现 **Entry detail** 与左右 **Preview left** / **Preview right** 按钮；两侧分别只读预览 `left version here` / `right version here!`，关闭后返回条目详情。core 新增 3 个预览测试（文本截断、二进制 Hex dump、Deflate 条目解压校验后预览）。归档单条目导出也已在真实窗口验证：**Extract left…** 经系统保存对话框写到 target/extract-smoke/changed-left.txt（19 字节，SHA-256 62BF14DF…）；**Extract right…** 写到 changed-right.txt（21 字节，SHA-256 E10F58CB…）；取消保存对话框不写文件、无错误。CLI `extract` 已实机验证：成功写出与 GUI 相同哈希、已存在且未带 `--force` 返回 2、`--force` 覆盖、目录条目/条目不存在/源归档作为输出均返回 2 且不写文件或源归档哈希不变。新增 core 提取测试后总计 115 项测试；整包导出又新增 2 个 core 测试（空目标目录导出并核对全部文件字节及目录、非空目的地拒绝、5 类越界路径均不创建任何目标），总计 **117 项测试**。CLI 实测 `extract-all`：left.zip 写出 4 个文件 + 1 个目录 + 57 B，right.zip 写出 5 个文件 + 2 个目录 + 67 B；重复输出到非空目录返回退出码 2；真实窗口的 **Extract all left…** 经系统文件夹选择器选定空目录后显示成功条（4 files · 57 B），磁盘上得到 4 个文件与 `sub` 目录，`changed.txt` 的 SHA-256 与单条目 Extract 的结果一致；嵌套 `sub/inner.txt` 也正常恢复。同步恢复点新增 3 个 core 测试（持久列表与重启后恢复、双向快照同组与最新优先排序、损坏/缺失快照元数据被忽略），总计 **120 项测试**（core 118 + 桌面端 2）。真实窗口中先在 `twoway-smoke` 用带安全快照的同步生成 `sync-backup-1797660124637` 及 `.fcompare-backup.json`；关闭并重启后从 **Restore points…** 仍能看到该快照，选中后显示目标 `F:\rust\fcompare\target\twoway-smoke\right` 与快照路径，未勾选确认时 **Restore snapshot** 禁用；勾选并执行后绿色提示 “Restored 6 entries to …”，自动重比较后由 5 identical 回到 8 entries（3 different、2 left only、3 right only），目标目录恢复为同步前状态且恢复点仍留在列表中。配对组恢复又新增 1 项 core 测试（用 `restore_sync_backup_group` 对同组两侧快照一起恢复，核对两侧文件树指纹回到同步前、快照仍保留、恢复可重复、空组拒绝），总计 **121 项测试**（core 119 + 桌面端 2）。真实窗口验证：再次双向同步生成同组的两条 `sync-backup-1797660683268`/`-1` 快照；选中 `Restore point 01`（左侧 5 entries）后出现配对恢复复选框，勾选后提示与确认文案切换为 both target folders，执行后提示 “Restored 11 entries across 2 snapshots from this sync.”，比较结果回到 8 entries（3 different、2 left only、3 right only），左右目录指纹均与同步前基线一致；随后另选 `Restore point 02` 且不勾选配对项，仍按旧行为只恢复右侧并提示 “Restored 6 entries to …right”，单侧路径回归通过。
- 恢复点保留策略已在真实窗口与磁盘上验证：`Restore points…` 对话框出现 **Retention** 选择器，默认 `Keep 5 newest sync sets` 时 3 条历史记录显示 “No snapshots are older than this limit.”；改为 `Keep 1 newest sync set` 后出现 `Prune 1 old snapshot(s)…`，点击后显示将删除 1 个快照 / 1 个旧同步集合，未勾选永久删除确认时 **Delete old snapshots** 禁用；勾选并确认后提示 `Pruned 1 old snapshot(s) from 1 sync set(s). Kept 2 snapshot(s) in 1 sync set(s).`，列表重载为最新的两条配对记录，磁盘上旧单条 `sync-backup-1797660124637` 目录与 sidecar 消失，最新配对 `sync-backup-1797660683268` / `-3272` 与元数据、2 条记录及双侧配对恢复选项保留；无 sidecar 的升级前/未托管旧目录未被触碰。核心新增 2 项测试（多组同步只清理达到保留阈值之外的整组快照；keep=0 可清理全部托管快照但保留未托管目录、坏 sidecar 与说明文件，备份根不存在时报错），当时测试总计 **123 项**。
- 命名会话库已在真实窗口验证：在 Folder 夹具上输入 `Release comparison` 并 **Save current**，`%APPDATA%\fcompare\sessions.json` 出现 version 1 的完整条目（模式 Folder、路径、全部引擎选项）；切到 Text、改路径并勾 **Ignore case** 后以同名 **Update saved**，条目不重复且变为 Text；切到 Folder 再 **Load session**，自动回到 Text 路径、**Ignore case** 保持勾选并得到 5 equal 的 IDENTICAL（BETA/EPSILON 在忽略大小写后相等）；**Delete saved session…** 后先 Cancel 确认条目保留，再确认删除后列表回到空且 `entries: []`。另存 `After restart` 后关闭并重启应用，**Sessions…** 仍从磁盘读出 `1 saved session(s).` 及该条目。核心新增 3 项测试（名称规范化/覆盖顺序/往返持久化、非法名称、拒绝未来版本），`cargo test --workspace` 共 **126 项通过**（core 124 + desktop 2），fmt/clippy 通过。
- **同步目标根安全边界已在真实窗口验证**：将 `target\guard-smoke\outer` 与 `target\guard-smoke\outer\inner` 作为左右根，得到 4 entries（3 left only、1 right only）；预览计划为 `2 copy · 1 create folder · 0 overwrite · 1 delete · 6 B`。勾选确认并执行 **Apply sync**（默认开启安全快照）被拒绝，显示 `Sync finished with 1 error(s)` 与 `Sync was not applied: sync target folders must not overlap: ...`；关闭安全快照后重试同样被拒绝。备份根条目数保持 15，未创建 `inner\inner`，`old.txt` 内容仍为 `old`，截图见 [sync-overlap-guard.png](docs/screenshots/sync-overlap-guard.png)。核心新增 2 项测试（嵌套根被拒绝且无快照/无写入；计划超出声明根被拒绝且无快照/无写入），`cargo test --workspace` 当时共 **128 项通过**（core 126 + desktop 2），fmt/clippy 通过。
- **表格比较列语义与 CLI 选项已实测**：桌面/核心里 `compare_columns` 现在真正忽略未选列——表头仅比较所选列、无键模式按所选列构造对齐键、键控模式按所选列判定 equal（同时仍按 key_columns 对齐）。CLI 新增 0-based `--compare-columns 0,1` 与 `--keep-empty-rows`：在 `target\table-cli-smoke` 夹具上默认退出码 1（两行中第 1 行 score 不同）；`--compare-columns 0,1` 退出码 0 且行数 2/IDENTICAL；再加 `--keep-empty-rows` 后左侧空行形成差异、退出码 1 且 Rows 3；`--compare-columns 99` 退出码 2 并提示 `fcompare: compare column index 99 is out of range for a table with 3 column(s)`；`--compare-columns abc` 退出码 2 并提示 `fcompare: invalid column "abc" for --compare-columns`。新增 4 项 core table 测试（忽略未选单元格/表头差异、键控行使用 compare columns、越界列号拒绝）与 3 项 CLI 参数测试；当时 `cargo test --workspace` 共 **135 项通过**，fmt/clippy 通过。桌面 Table 用 Compare columns `1,2` 比较同一夹具显示 `IDENTICAL`（2 equal；score 被忽略，左侧 score=90/右侧 92 不阻止判定）。
- **CLI 三路合并已实测**：`fcompare merge <BASE> <LEFT> <RIGHT> [--output <PATH>] [--force]` 复用 `fcompare_core::merge::merge_three_way`。`target\merge-cli-smoke` 夹具：干净合并退出 0，结果 `theme = dark\nfont = Inter\nshortcuts = true\n`，stdout 输出与 `--output` 一致；目标文件已存在且未带 `--force` 退出 2，带 `--force` 退出 0；冲突合并退出 1，结果含 `<<<<<<< LEFT` / `||||||| BASE` / `=======` / `>>>>>>> RIGHT`，stderr 提示 `1 conflict remains`；缺失输入退出 2。新增 3 项 CLI 测试（参数解析、缺参拒绝、clean/conflict/覆盖保护），`cargo test --workspace` 共 **138 项通过**（core 130 + CLI 6 + desktop 2），fmt/clippy 通过。
- **手工编辑合并结果已实测**：样例合并后点击 **Edit result…**，对话框初始显示 `11 lines · 149 characters · 1 conflict marker remains · unchanged` 和琥珀提醒，**Apply edits** 禁用；用 UIA 改成手工整理后的 5 行无标记文本后状态变为 `5 lines · 71 characters · no conflict markers · modified`，Apply 启用。应用后出现绿色 **Edited result**、`edited result · 5 lines · 0 conflict markers remaining` 与 **Discard edits** / **Save edited…**；经原生 **Save merged result** 保存到 `target\merge-edit-ui.txt`，磁盘字节与编辑框一致（`toolbar = false`、`shortcuts = true`、`grid = true`）。随后点 **Use left** 会丢弃手工覆盖并回到 **All conflicts resolved** 的生成结果；再次手工修改并点 **Discard edits** 也回到生成结果。新增桌面单元测试 `merge_manual_result_wins_until_choices_or_inputs_change`；`cargo test --workspace` 共 **139 项通过**（core 130 + CLI 6 + desktop 3），fmt/clippy 通过。截图见 [merge-edit-dialog.png](docs/screenshots/merge-edit-dialog.png) 与 [merge-result-edited.png](docs/screenshots/merge-result-edited.png)。
- **剪贴板复制已实测**：在文本结果选中差异行后分别点 **Copy left line** / **Copy right line**，用 PowerShell `Get-Clipboard -Raw` 读回 `beta` 与 `BETA`；点 **Copy paths** 读回以 CRLF 分隔的左右两行绝对路径；报告对话框点 **Copy report** 读回 519 字符的完整 Markdown 预览（首行 `# fcompare · Text comparison`，含 Summary/Details）；三路合并样例 Merge now 后点 **Copy result** 读回 160 字符、带 `<<<<<<< LEFT` / `||||||| BASE` / `=======` / `>>>>>>> RIGHT` 的当前生成结果。每个动作右下角出现对应 toast；截图见 [clipboard-hunk.png](docs/screenshots/clipboard-hunk.png)、[clipboard-report.png](docs/screenshots/clipboard-report.png) 与 [clipboard-merge.png](docs/screenshots/clipboard-merge.png)。
- **同会话多步 Undo write 已实测**：在 `text-transfer` 夹具先 **Edit left line 2** 保存为 `beta edited ✓`，再选第 5 行 **Edit right line 5** 保存为 `EPSILON fixed`；结果条按钮变为 **Undo write (2)**，截图见 [text-undo-stack.png](docs/screenshots/text-undo-stack.png)。第一次点击后只恢复右侧为 `EPSILON`（左侧仍是 `beta edited ✓`），消息为 `Undid the last text write. Restored …\right.txt. 1 earlier write can still be undone.` 且按钮回到 **Undo write**；第二次点击恢复左侧 `beta`，按钮消失，左右 SHA-256 分别回到基线 `63b00c4a…` / `786d8d24…`。`cargo test --workspace` **141** 项通过（core 132 + CLI 6 + desktop 3），fmt/clippy 通过；本次为真实窗口验证，未新增自动化测试计数。
- 截图见 [docs/screenshots](docs/screenshots/)：文本、报告、三路合并、图片、十六进制、暗色目录、版本、MP3、文件夹同步的 **Sync preview** 确认对话框（[sync-preview.png](docs/screenshots/sync-preview.png)）、带安全快照与 Undo 按钮的已执行同步对话框（[sync-undo.png](docs/screenshots/sync-undo.png)）、逐冲突解决的 [merge-resolve.png](docs/screenshots/merge-resolve.png)、手工编辑合并结果的 [merge-edit-dialog.png](docs/screenshots/merge-edit-dialog.png) 和修订后的 [merge-result-edited.png](docs/screenshots/merge-result-edited.png)、文本 hunk 结果预览的 [text-hunk-transfer.png](docs/screenshots/text-hunk-transfer.png)，带安全副本路径与 Undo write 的 [text-hunk-undo.png](docs/screenshots/text-hunk-undo.png)，全文编辑对话框 [text-edit-dialog.png](docs/screenshots/text-edit-dialog.png)，成功导出补丁后的确认条 [patch-export.png](docs/screenshots/patch-export.png)，以及严格补丁应用的确认预览 [patch-apply.png](docs/screenshots/patch-apply.png)；双向同步的方案预览 [two-way-sync-preview.png](docs/screenshots/two-way-sync-preview.png) 与执行后带双侧安全快照/Undo 的 [two-way-sync-undo.png](docs/screenshots/two-way-sync-undo.png)，以及 MP3 ID3 标签字段对照的 [mp3-tags.png](docs/screenshots/mp3-tags.png)，ZIP 归档比较的 [archive-compare.png](docs/screenshots/archive-compare.png)，归档条目详情与只读内容预览的 [archive-preview.png](docs/screenshots/archive-preview.png)，归档单条目提取成功后的 [archive-extract.png](docs/screenshots/archive-extract.png)，以及整包提取成功后的 [archive-extract-all.png](docs/screenshots/archive-extract-all.png)，历史同步快照选择性恢复的 [restore-points.png](docs/screenshots/restore-points.png)，可选配对恢复的 [restore-points-paired.png](docs/screenshots/restore-points-paired.png)，恢复点保留与永久删除确认的 [restore-points-retention.png](docs/screenshots/restore-points-retention.png)，以及命名会话库的 [saved-sessions.png](docs/screenshots/saved-sessions.png)，以及同步目标根重叠被拦截的 [sync-overlap-guard.png](docs/screenshots/sync-overlap-guard.png)，以及可选同内容重命名检测的 [rename-detection.png](docs/screenshots/rename-detection.png)，图片预览缩放的 [image-zoom.png](docs/screenshots/image-zoom.png)，以及跨重启文本恢复点的 [text-restore-points.png](docs/screenshots/text-restore-points.png)。
- **差异行单行编辑已实测**：在 `text-transfer` 夹具选中第 2 行打开 **Edit left line…**，对话框预填 `beta`、状态 `Line 2 · 4 characters · unchanged`、Save line 禁用；用 UIA 改为 `beta edited ✓` 后显示 `13 characters · modified` 并启用。**Save line** 后提示 `Saved edited left line 2. Re-compared the text files.`，磁盘从 32 字节 `63b00c4a…` 变为 43 字节 `e077101c…`，内容为 `alpha\nbeta edited ✓\ngamma\ndelta\nepsilon\r\n`（其余行与混合 EOL 不变），备份哈希与原文件一致；点 **Undo write** 后恢复原 32 字节。再选第 5 行打开 **Edit right line…**，把 `EPSILON` 改成 `EPSILON fixed` 并保存，仅右侧第 5 行变化且其余 EOL 保持；Undo write 后恢复。core 新增 2 个测试（单行替换保留混合 EOL、拒绝 CR/LF 与非法行号）；最终 `cargo test --workspace` **141 项通过**（core 132 + CLI 6 + desktop 3），fmt/clippy 通过；截图见 [line-edit-dialog.png](docs/screenshots/line-edit-dialog.png) 与 [line-edit-saved.png](docs/screenshots/line-edit-saved.png)。
- **自定义忽略行通配已实测**：`target\ignore-pattern-smoke` 夹具在 UI 填 `Timestamp:*, *generated*` 后得到 `IDENTICAL · 4 lines left · 4 right · 2 equal · 2 left / 2 right lines ignored by patterns`；只保留 `*generated*` 后得到 `1 changed / 2 equal / 1 left / 1 right ignored`，选中差异行点 **Apply to right →** 被拒绝并显示 `Hunk transfer is unavailable while Ignore line patterns omits lines. Clear those patterns and compare again.`（未写盘）。CLI 对照：不带规则的 `--mode text --json` 退出 1（3 equal、1 changed），带 `--ignore-line-pattern 'Timestamp:*' --ignore-line-pattern '*generated*'` 退出 0（IDENTICAL、2 equal、0 changed、左右各 2 行 ignored）。新增 2 项 core 测试覆盖整行通配、`?`、大小写/空白规范化及 hunk 守卫；`cargo test --workspace` **143 项通过**（core 134 + CLI 6 + desktop 3），fmt/clippy 通过；截图见 [ignore-line-patterns.png](docs/screenshots/ignore-line-patterns.png)。
- **可选同内容重命名检测与单向重命名同步已实测（2026-12-19）**：`target\rename-smoke` 有左右各一个同内容的 `old-name.txt` / `new-name.txt`（12 字节，SHA-256 相同）及两个普通单侧文件。默认与关闭 `--detect-renames` 时为 4 entries（2 left only、2 right only）；桌面勾选 **Detect renames (same content)** 或 CLI `--detect-renames` 后为 3 entries（1 left only、1 right only、1 renamed），蓝色 `↪ old-name.txt → new-name.txt` 行显示左右路径、两侧大小与时间。单向 **Sync preview** 显示 `1 copy · 0 create folder · 0 overwrite · 1 rename · 1 delete · 10 B to write`，计划列出 `Rename file new-name.txt → old-name.txt`、`Copy file only-left.txt`、`delete file only-right.txt`；确认后 **Apply sync** 报告 `1 copied, 0 overwritten, 1 renamed, 0 folders created, 1 files and 0 folders deleted, 10 B written.`，**Refresh comparison** 后为 2 identical（`old-name.txt`、`only-left.txt`），**Undo last sync** 后回到 3 条差异。双向 Left ↔ Right 仍把 Renamed 对列入 `renamed_differences` 交由人工审阅，不自动改名；重命名目标冲突时报错且不覆盖。新增 4 项 core 测试（双向保留人工审阅、LTR/RTL 实际移动并保留字节与时间、嵌套改名不阻塞后续空目录清理、目标冲突不覆盖且可 Undo）并调整既有测试；`cargo test --workspace` **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。截图见 [rename-detection.png](docs/screenshots/rename-detection.png) 与 [rename-sync.png](docs/screenshots/rename-sync.png)。
- **CLI 文件夹同步已实测（2026-12-19）**：`fcompare sync <LEFT> <RIGHT>` 默认 dry-run。`target\sync-cli-smoke` 中左 `same.txt`/`new.txt`/`nested\copy.txt`/`changed.txt`（内容 `left version`）对右 `same.txt`/`obsolete.txt`/`changed.txt`（`right version`）：dry-run 退出 1，计划 `2 copy · 0 create folder · 1 overwrite · 0 rename · 1 delete · 34 B to write`，右侧内容保持不变且未创建 backups。加 `--apply --backup-dir backups` 后退出 0，输出 `Sync outcome: 2 copied, 1 overwritten, 0 renamed, 0 folders created, 1 files and 0 folders deleted, 34 B written.`，右目录与左镜像一致（含 `nested\copy.txt`、`new.txt`），并生成 4 条目安全快照 `backups\sync-backup-*` 与一条 `.fcompare-backup.json` 元数据。再次运行相同 apply 无动作退出 0，且不新增快照。`--backup-dir` 位于目标目录内时退出 2，不写文件也不创建备份目录。全局过滤器可放在 `sync` 后面（`sync <LEFT> <RIGHT> --exclude '*.log' --no-recursive --detect-renames` 已实测解析）。新增 3 项 CLI 测试覆盖参数解析、dry-run/apply/快照/二次执行及备份根在目标内的拒绝；`cargo test --workspace` **156 项通过**（core 144 + CLI 9 + desktop 3），fmt/clippy 通过。当时 CLI 没有 undo 命令；现已新增 `fcompare backups` 与 `fcompare restore <组或快照名> [--apply]`，按同组快照整体恢复（双向同步会同时恢复两侧），不再需要切到桌面 **Restore points…**，详见后续补记。
- **跨重启的文本恢复点已实测（2026-12-19）**：在 `text-transfer` 夹具通过 **Edit left line…** 把左侧第 2 行 `beta` 改为 `beta persistent` 并保存，产生带 `text-backup-*.fcompare-text-backup.json` sidecar 的 32 字节原字节安全副本（含 target_path、backup_path、original_bytes）。关闭并重启桌面端，重新 Compare now 后点击 **Text restore points…**：列出 `1 saved restore point(s).` 与 `Text restore point 01 · 2026-12-19 10:13 UTC · 32 bytes · left.txt`；选择后显示目标绝对路径与备份绝对路径，未勾选确认时按钮禁用；勾选 **I understand this replaces the current contents of the selected file.** 后点击 **Restore text file**，磁盘 `left.txt` 回到原始 32 字节（`alpha\nbeta\ngamma\ndelta\nepsilon\r\n`），绿色消息显示 `Restored 32 original byte(s) ... the in-session Undo and Redo history was cleared.`，自动重比较回 2 changed；恢复点仍留在列表，关闭对话框后不再有 Undo/Redo 按钮。截图见 [text-restore-points.png](docs/screenshots/text-restore-points.png)。core 新增 2 项测试（持久列表与按原始字节恢复、无/坏 sidecar 忽略与列表排序）；`cargo test --workspace` **173 项通过**（core 156 + CLI 14 + desktop 3），fmt/clippy 通过。限制：仅恢复带文本 sidecar 元数据的备份；没有保留清理/版本差异预览；旧版无 sidecar 的备份仍不显示。
- 尚未验证：其他平台；高 DPI 多显示器矩阵；超大文件性能；报告导出原生保存对话框的端到端自动化（核心写出函数和 CLI 报告已验证；合并 resolved 文件的原生保存对话框已实际走过）；`cargo audit` 等供应链扫描。
- `docs/CPUI_RESEARCH.md` 记录 CPUI 的结论与官方基准数据来源；`docs/FEATURE_MATRIX.md` 诚实列出与 Beyond Compare 的差距和路线。

## ❓ 常见问题

**为什么用 CPUI，而不用 egui / iced？**
fcompare 的定位是 featherweight：CPUI 纯 CPU 绘制、不占 GPU、空闲零重绘、内存低，而且即时模式 API 让“输入事件 → 立即比较 → 结果页”非常直接。0.4.0 还是年轻框架，所以核心引擎完全独立在 `fcompare-core`；界面若将来更换，不影响引擎。详见 [CPUI 调研报告](docs/CPUI_RESEARCH.md)。

**这是完整的 Beyond Compare 复刻吗？**
不是——目前是 **Beyond Compare 风格**的轻量替代 MVP。覆盖了八种常见对照（含 ZIP 归档只读比较、单条目内容预览、单条目导出与整包安全导出；其中 MP3 含 ID3 标签字段比较）、三路文本合并（含逐冲突手动解决与合并结果手工编辑）、带写前自动安全副本/Undo 的文本逐 hunk 写回与全文编辑、可命名保存与载回的本地比较会话库，以及带确认、安全快照/Undo 的单向与双向文件夹同步（双向仅填缺、按较新覆盖、不删除；相同/未知时间留人工审阅），同步快照有可选择性恢复的恢复点（双向同步可勾选配对恢复另一侧），并可在 Restore points 中按保留 1/5/10/20 个最新同步集合主动确认清理旧快照（默认不自动清理），但缺通用的文件版本库、后台自动/定时保留策略、规则系统、7z/RAR 等其他归档格式与归档写入等。请阅读 [能力对照与路线图](docs/FEATURE_MATRIX.md) 后再判断是否满足你的场景。

**为什么 `cargo run` 有时报 `failed to remove file ... fcompare.exe` / 拒绝访问？**
桌面包与 CLI 包生成的二进制同名，且桌面 app 正在运行时 Windows 不允许覆盖 exe。先关闭桌面窗口再构建 CLI；切换过包之后如发现窗口启动成了 CLI，先 `cargo clean -p fcompare` 再 `cargo build -p fcompare`（或直接使用对应包的 `cargo run`），避免 `target\debug\fcompare.exe` 仍是另一个包的产物。

**会不会改坏我的文件？**
比较本身不会改动源文件。会改动被比较文件的主要动作：① 在文本结果里点选 hunk 后 **Apply to right →** / **← Apply to left** → 预览 → **Write hunk**：只写目标文件的一个差异区；写前会自动把目标文件原始字节复制到配置目录下的 `backups/text-backup-<timestamp>/<filename>`，写后绿色确认条显示 **Safety copy** 路径与 **Undo write** 按钮，**F5 / 重新比较后仍可撤销**，点击后按原字节恢复并重新比较。同一文本会话内，每次文本写入（hunk / 全文 / 单行 / 补丁）都压入同一个有序撤销栈，可通过 **Undo write (N)** 连续回退本次会话更早的文本状态并每次自动重新比较；撤销后可点 **Redo write** / **Redo write (N)** 重放当前分支，新写入会清空 Redo 分支，F5 后仍保留；切换工具、载入保存会话、交换输入或重启后撤销/重做栈清空，但所有备份仍留在配置目录且不会自动清理；可在文本结果页 **Text restore points…** 中选择带 sidecar 元数据的旧安全副本，跨重启按原始字节恢复到其目标文件（恢复会清空当前 Undo/Redo 栈；不处理无元数据的旧备份）。② 点击文本结果页的 **Edit left…** / **Edit right…**，在全文编辑对话框里改完整文本后 **Save text**：按编辑框内容重写整个文件并保持原编码/BOM，写前同样自动备份、写后自动重比较并显示 **Undo write**；编辑框中的换行样式成为新内容的换行（不再保证原文件逐行 EOL 混合方式）；**Cancel** 不写盘；有损解码的文件拒绝保存。③ 在文件夹结果里打开 **Sync preview**、勾选确认并点 **Apply sync**：可选左右两个单向镜像，或 **Left ↔ Right (newer wins, fill missing)** 双向更新——后者只填补缺失项、按修改时间让较新文件覆盖较旧文件，不删除文件，时间相等/未知的差异留待人工审阅。默认勾选的安全快照会先完整保存会被写入的每个根目录（双向各一份），可在同一对话框 **Undo last sync** 一起恢复（内容完整，但恢复文件/目录的修改时间等元数据不保证与同步前完全相同）。之后可在文件夹结果页点 **Restore points…**：列表来自 `backups\*.fcompare-backup.json`，选中某条历史安全快照并勾选确认后 **Restore snapshot** 会把该快照对应的单个目标文件夹恢复到快照状态（双向同步左右各一条；默认只恢复所选侧，可勾选 **Also restore the other folder from this sync (paired snapshot).** 一并恢复同组两侧）并自动重比较；恢复后快照仍保留；默认不自动清理旧快照，可在 Restore points 的 Retention 区域选择保留 1/5/10/20 个最新同步集合并确认清理旧快照（按整组，配对快照不拆开）；没有元数据的升级前旧快照不显示，也不会被 Retention 清理。④ 在文本结果页点 **Apply patch…**，用系统打开对话框选择 unified diff；核心严格校验上下文与行数（支持多处 hunk、有无末尾换行标记、CRLF/LF；不支持 fuzz）。预览显示目标文件、增删统计与完整结果，**Write patched file** 后才写入并自动生成安全副本与 **Undo write**；两文件都匹配时优先选左并提示可 Swap；都不匹配时显示错误且不改文件。⑤ 在 ZIP 归档结果中点击 **Extract left…** / **Extract right…**，通过系统保存对话框选定输出文件并确认后，先把单个条目完整解压并校验 CRC32，再把该条目的原始字节写到该路径；这是普通文件写入，不经回收站，也拒绝覆盖源归档。⑥ 在 ZIP 归档结果顶部点击 **Extract all left…** / **Extract all right…**，用系统文件夹选择器选择**新的或空文件夹**并确认后，才把归档内全部文件条目完整解压、逐条校验 CRC32，再写入该目录下的相对路径；已有内容的目录会被拒绝，条目路径含绝对路径、盘符/冒号、`..`、空组件或尾随点/空格时在写入任何字节之前即整体拒绝；中途失败的条目不留半写文件，但之前已完成的文件不会回滚，归档源文件不变。它们都不会进回收站，也不提供多版本历史。主动保存的报告/合并结果/统一 diff 才会写其他文件；配置保存在 `%APPDATA%\fcompare`（或 `FCOMPARE_CONFIG_DIR`），不联网、不收集遥测。

**怎么重置界面偏好和最近记录？**
关闭桌面端，删除 `%APPDATA%\fcompare` 目录里对应的 `prefs.json` / `session.json` / `recent.json` / `sessions.json` 即可（删 `sessions.json` 只会清除命名会话库）；或设置一个全新的 `FCOMPARE_CONFIG_DIR`。

**为什么报告的预览看起来是 Markdown 源码/HTML 源？**
Report 对话框选择的是**导出格式**并预览该格式的文本源（便于确认内容），不会在窗口里渲染富文本；导出后用浏览器打开 `.html`、用 Markdown 阅读器打开 `.md` 即可。

**文件编码支持哪些？**
文本比较默认自动识别 UTF-8（含 BOM）、UTF-16 LE/BE（带 BOM），非法 UTF-8 字节按 UTF-8 有损解码；也可在文本输入卡手动选择 UTF-8、UTF-16 LE/BE、GB18030/GBK、Big5、Shift_JIS、EUC-KR、Windows-1252，CLI 用 `--text-encoding` 指定，该选择只影响读取/显示。**文本 hunk 写回与全文编辑保存**都要求目标文件是有效、可无损解码的上述 BOM 编码，并保持原 BOM/编码；hunk 写回保留未改行的 EOL，全文编辑则按编辑框中文本的换行写回整文件。有损解码的文件会拒绝写回。二进制数据请用 Hex 模式看原始字节。

**安全与隐私？**
没有网络层、账户或上传逻辑。图片与 MP3 解码都在本机完成。唯一的可选路径是 Windows 原生文件对话框和你在界面里选择的输出位置。

## 📄 许可

MIT OR Apache-2.0。UI 框架 [CPUI](https://cpui.io/) 0.4.0 使用 Apache-2.0；其版权与许可归 [DEEIX-AI/cpui](https://github.com/DEEIX-AI/cpui) 所有。图标与品牌资源为本项目生成。

---

<div align="center">

**fcompare** · *featherweight compare toolbox* · built with Rust + CPUI

</div>


### 2026-12-19 补记：文本 Redo write

文本写回的确认条现在支持 **Undo write** 后的 **Redo write**。在 `text-transfer` 夹具上把左文件第 2 行 `beta` 改为 `beta redo` 并保存 → 点 **Undo write** 恢复原字节并显示 **Redo write** → 按 F5 后确认条仍保留 `Redo write` → 点它重做并恢复 Undo 能力（文件重新为 `beta redo`，消息为 `Redid the last text write. Re-applied ...`）。另外验证了 Undo 后再写第 5 行会清空 Redo 分支（新写入后无 Redo write 按钮），Undo 该新写入后左侧恢复原始字节。该功能仅维护同会话内存栈，重启后清空；备份仍留盘。

### 2026-12-19 补记：图片预览缩放

图片结果页的统计卡片下方新增 **Image zoom** 工具条，包含 **−**、百分比、**+** 与 **Fit**。在 `target\smoke\image-left.png` / `image-right.png`（360×220）上用真实窗口验证：100% → 125% → 156% → 200%（到达上限），点击 **Fit** 回到 100% 且 Fit 隐藏；连续点击 **−** 为 80%、64%、51%、50%，到达下限后 − 隐藏；按 **F5** 重新比较后缩放到 100%。缩放后的图片仍保持像素边缘，统计值保持 8972 差异像素 / 11.328% / MAE 11.036 不变。截图见 [image-zoom.png](docs/screenshots/image-zoom.png)。该轮没有新增自动化测试，测试总数保持 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。

### 2026-12-19 补记：F8 / Shift+F8 扩展至表格与十六进制

表格与十六进制结果页的 **Previous / Next** 本来已按可见差异导航；现在 **F8 / Shift+F8** 也会驱动同一套逻辑，复用当前搜索过滤、仅显示差异、`visible_*` 映射与 `navigate` 的循环和自动滚动。真实窗口验证：

- **表格**（`target\smoke\table-left.csv` / `table-right.csv`，清空 Compare columns 后 2 条 changed）：F8 先选中 `L2 ↔ R2`（底部 Record detail 显示 `score 90 → 92`），再按 F8 到 `L4 ↔ R4`（`id: 3 → 4 · name: Carol → Dave · score: 78 → 70`）；Shift+F8 回到 `L2 ↔ R2`，再按一次从首条循环到 `L4 ↔ R4`。
- **十六进制**（`target\smoke\hex-left.bin` / `hex-right.bin`，2 个 hunk）：F8 从无选中落到第一处（offset 8）并显示选中底色，随后到第二处（offset 34 / 52），再循环回第一处；Shift+F8 反向回退。截图见 [keyboard-hex.png](docs/screenshots/keyboard-hex.png)。

该轮只扩展 `handle_shortcuts` 的结果类型匹配；未新增自动化测试，仍为 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt / clippy 通过。
### 2026-12-19 补记：放大后的图片平移

图片缩放至 200% 时，预览进入固定 620×378 的 `both_axes` 滚动视口（左右及差异叠加三个预览都带滚动条），只显示原图左上区域；点击 **Pan →** 后水平滚动、点击 **Pan ↓** 后垂直滚动，三个预览同步移动；**Fit** / **F5** 回到 100% 并把滚动偏移重置到左上角，同时隐藏 Pan 按钮。工具条仍保持 − / 百分比 / + 加清晰像素采样。截图见 [image-pan.png](docs/screenshots/image-pan.png)。滚轮滚动也已验证；拖动手势按滚动区的按住响应计算指针位移，但 CUA 后台窗口消息无法持续保持鼠标按下状态，因此该手势未得到端到端自动化验证（按钮与滚轮已验证）。仍未做滚轮缩放或逐像素坐标联动。该轮未新增自动化测试，仍为 **149 项通过**（core 140 + CLI 6 + desktop 3），fmt/clippy 通过。

### 2026-12-19 补记：Excel `.xlsx` 作为 Table 数据源

桌面 **Table** 模式与 CLI（`--mode table` 或 `auto` 识别 `.xlsx`）现在可直接比较 Excel 工作簿的**第一张工作表**。只读解析 ZIP 内的 `xl/workbook.xml`、关系文件、`sharedStrings.xml` 与首个 worksheet，支持共享字符串、内联字符串、布尔值、数值与公式缓存值，缺失单元格以空字符串补齐，然后交给原有表格引擎按所选表头/键列/比较列做 CSV/TSV 同样的行、列对照。相对路径/工作表关系会先规范化，XLSX 读取继续复用归档读取的 CRC 校验。

在 `target\xlsx-smoke\left.xlsx` 与 `right.xlsx` 上实测（双列 `id,name` 相同，仅第三行 `Grace` 的 `score` 为 85 / 88，另有内联字符串第五列 `owner`）：
- 默认全部列：桌面显示 `DIFFERENCES · 5 columns · 4 left records · 4 right records · 1 changed · 0 deleted · 0 inserted · 2 equal`，第 3 行 `score: 85 → 88`；截图 [xlsx-compare.png](docs/screenshots/xlsx-compare.png)。
- 桌面把 Compare columns 设为 `1,2` 后重比 → `IDENTICAL`（3 equal），说明 XLSX 完全接入原有比较列语义。
- CLI 不写 `--mode` 时按 `.xlsx` 自动选 Table：默认差异 exit 1、Rows 3、Changed rows 1；`--compare-columns 0,1` exit 0、Identical。`--mode table` 混用 `.xlsx` 与 `.csv` 时 exit 2，提示 `XLSX comparison requires both inputs to be .xlsx files`。

新增 3 项 core XLSX 解析测试（共享/内联字符串、布尔、公式缓存值、首个工作表及关系目标规范化、按列比较）；`cargo test --workspace` **152 项通过**（core 143 + CLI 6 + desktop 3），fmt/clippy 通过。限制：只读首个工作表，不解析样式、日期序列格式与第二张及以后的工作表，不写回；`.xls` 仍不支持。可选 `roxmltree` 作为轻量 XML 读取依赖。

### 2026-12-19 补记：XLSX 工作表选择与错误提示

Table 的 XLSX 支持已扩展到显式选择工作表：桌面输入卡新增 **XLSX worksheet** 字段，CLI 新增 `--xlsx-sheet <SHEET>`；空白代表第一张表，非数字按工作表名不区分大小写匹配，数字按从 1 开始的位置匹配（`0`、越界位置和未知名称报错并列出可用工作表）。只有两侧都是 `.xlsx` 时才能使用该选项，CSV 混用返回明确错误。另外补上了比较错误横幅：输入无效或读取失败时不再只是重置结果，而是显示具体原因与可用工作表名。

`target\xlsx-sheets-smoke` 的两本工作簿（Summary 相同、Data 的 Grace score 85→88、Notes 相同）实测：
- 默认/`Summary`/`Notes` → `IDENTICAL`（3 left records、3 right records、2 equal、0 changed，2 columns）。桌面默认表格截图见 [xlsx-sheet-select.png](docs/screenshots/xlsx-sheet-select.png)。
- 桌面选择 `Data` 或 `2` → `3 columns · 3 left records · 3 right records · 1 changed · 1 equal`，差异行 `score: 85 → 88`。
- 选择 `Missing` → 红色错误条列出 `available sheets: Summary, Data, Notes`；CLI 退出码 2，其他无效选择（`0`、越界位置）也 exit 2；CSV + `--xlsx-sheet` 提示仅 XLSX 可用。CLI 名称大小写不敏感。
- 新增 1 项 core sheet-selection 测试；`cargo test --workspace` **153 项通过**（core 144 + CLI 6 + desktop 3），fmt/clippy 通过。历史说明：上面“仅第一张工作表”的早期补记保留为当时状态，以本节为准。

### 2026-12-19 补记：JSON / JSON Lines 只读表格数据源

Table 模式新增只读 JSON 数据源：`.json`（顶层对象数组）与 `.jsonl` / `.ndjson`（每行一个对象）。列取全部记录键名的排序并集；缺失属性或 `null` 成为空单元格，布尔、数字和字符串按表格文本处理，嵌套对象/数组使用紧凑 JSON 文本（例如 `{"team":"core"}`）。解析后对齐到同一组列，再复用 `compare_delimited` 的键列、比较列、忽略大小写/空白和空行规则；不比较原始缩进或键顺序，也不写回 JSON。CLI 的 auto 模式会按扩展名选择 Table，`--mode table` 也可用。

`target\json-table-smoke` 实测：
- `left.json` / `right.json` 为 3 条带嵌套字段的对象记录（键顺序不同，Grace 的 score 85→88）。桌面默认结果为 `6 columns · 4 left records · 4 right records · 1 changed ...`，差异行 `score: 85 → 88`，见 [json-table-compare.png](docs/screenshots/json-table-compare.png)。
- 桌面把键列设为 `2`、比较列设为 `1, 2, 3, 4, 6`（跳过 score）后为 `IDENTICAL`（3 equal）。CLI 默认 exit 1；`--compare-columns 0,1,2,3,5` exit 0。
- `left.jsonl` / `right.jsonl` 覆盖键顺序不同、`null` 与缺失/空值等价，桌面与 CLI 均为 `IDENTICAL`（4 columns、3 records、2 equal）。
- JSON 与 CSV 混用 exit 2（`JSON comparison requires both inputs to be .json, .jsonl or .ndjson files`）；顶层不是对象数组、或混用 `--xlsx-sheet` 也返回清晰的退出码 2 / UI 错误。
- 新增 6 项 core JSON 测试与 1 项 CLI auto 识别测试；`cargo test --workspace` **163 项通过**（core 150 + CLI 10 + desktop 3），fmt/clippy 通过。`docs/FEATURE_MATRIX.md` 的旧计数为历史记录，以本节为准。

### 2026-12-19 补记：表格选中记录复制为 TSV

在 Table 结果中选择记录后，**Record detail** 面板右侧新增 **Copy left row** / **Copy right row**（不存在的一侧不显示对应按钮）。点击后按列顺序把该侧记录复制为一行 TSV，使用 CPUI 原生剪贴板并显示 `Left record copied as TSV` / `Right record copied as TSV` toast；空字段保留为相邻制表符。字段含制表符、换行或双引号时，按 RFC 4180 风格双引号包裹并将内部引号加倍；这是供电子表格粘贴使用的 TSV 行，不添加表头或尾随换行。

真实窗口用 `target\json-table-smoke`（F8 选中 L3↔R3，`score: 85 → 88`）验证：**Copy left row** 的 PowerShell `Get-Clipboard -Raw` 读回六个制表符分隔字段，依次为 `true`、`2`、带双引号包裹的 `{"team":"compiler"}`、`Grace`、`85`、带双引号包裹的 `["cobol"]`；**Copy right row** 读回相同六字段，仅第五字段从 85 变为 88。截图 [table-row-copy.png](docs/screenshots/table-row-copy.png)。新增 1 项 core 测试 `table_row_tsv_escapes_tabs_newlines_and_quotes`；`cargo test --workspace` **164 项通过**（core 151 + CLI 10 + desktop 3），fmt/clippy 通过。

### 2026-12-19 补记：表格数值绝对容差

Table 引擎新增 `TableCompareOptions.numeric_tolerance: f64`（serde 默认 `0.0`，0 保持原精确行为；因包含浮点数不再派生 `Eq`），并新增 `with_numeric_tolerance(...)` 构建器。比较列中的单元格仅当两侧规范化文本都能解析为有限数字且绝对差 `<= tolerance` 时额外视为相等；非数字、空值或无穷/NaN 永不因此相等；键列仍按精确字符串匹配。无键按行序路径仍用精确文本键做 `similar` 对齐，但 `DiffOp::Replace` 中若 `changed_columns` 为空（即比较列在容差内全部相等）则将该行归为 `RowKind::Equal`；键控路径的 `equal_in_columns` 与两条路径共用的 `make_changed_columns` 都采用同一个容差比较 helper。非有限或负的容差返回 `numeric tolerance must be a finite non-negative number`。

桌面 Table 输入卡在 **XLSX worksheet** 右侧新增 **Numeric tolerance** 文本字段与说明 `Absolute difference for non-key numeric cells; 0 = exact.`；CLI 新增 `--numeric-tolerance <VALUE>`（默认 0.0，long_about 也有提示）。使用 `target\numeric-tolerance-smoke` 手工验证：默认退出码 1 且 3 changed；`--numeric-tolerance 0.01` 后第 1 行 `1.000` vs `1.004` 归为 equal，结果 2 changed / 1 equal 仍退出 1；`--numeric-tolerance 0.2 --compare-columns 0,1` 退出 0 且 Identical；`--numeric-tolerance=-0.1` 退出 2 并输出上述错误。真实桌面端把 Numeric tolerance 从 `0` 改为 `0.01` 后同样得到 `2 changed · 1 equal`（首行 `id=1 · amount=1.000 · label=alpha` 变 same），截图见 [numeric-tolerance.png](docs/screenshots/numeric-tolerance.png)。新增 3 项 core 测试（无键有容差/无键超容差/非数字仍严格、键控容差且键保持精确、非法容差值）和 1 项 CLI 参数测试；`cargo test --workspace` **168 项通过**（core 154 + CLI 11 + desktop 3），fmt/clippy 通过。限制：仅绝对容差、仅有限数字；不解析千分位/百分比/日期等格式，不支持相对容差或列级独立容差。

### 2026-12-19 补记：方向键逐行导航

结果视图的导航动作新增 `NavAction::RowPrevious` / `NavAction::RowNext`。`views::navigate` 将两者交给新的 `step_row(visible_len, selected, forward)`：每次只移动一个**当前筛选后的可见行**，不跳过相同行；无选中时 **↓** 落到第一行、**↑** 落到最后一行，在首尾边界停住而不像 F8 那样循环。文本 / 文件夹 / 归档 / 表格 / 十六进制五个结果视图沿用同一个 `filter_bar` → `navigate` 路径，因此自动滚动、过滤和选中映射保持一致；**F8 / Shift+F8** 的差异循环导航保持不变。

`handle_shortcuts` 还补齐了此前遗漏的对话框快捷键保护：打开 `sync-history`（Restore points）、`text-history`（Text restore points）或 `saved-sessions`（Saved sessions）时不再触发 F5/Ctrl+R/F8/方向键。真实 debug 窗口验证：`target\numeric-tolerance-smoke` 在 Table 中清空选中后 **↓** 依次选中 `L2 ↔ R2` → `L3 ↔ R3` → `L4 ↔ R4`，在末行继续按保持 `L4`；**↑** 回到 `L3` → `L2`，在首行保持 `L2`。文本视图在 F8 选中第 2 行 hunk 后，**↓** 到第 3 行（相同行）会隐藏 hunk 操作条，**↑** 回到第 2 行恢复；Tab 聚焦筛选框时按 ↓ 不改变已选行。截图见 [keyboard-rows.png](docs/screenshots/keyboard-rows.png)。新增桌面单元测试 `arrow_row_navigation_moves_one_visible_row`（覆盖无选中、上下移动、边界、无效选中与差异 landmark 导航不受影响）；`cargo test --workspace` **174 项通过**（core 156 + CLI 14 + desktop 4），fmt/clippy 通过。限制：自绘行没有获得键盘焦点，方向键只由结果级快捷键移动选择；不提供全键盘焦点导航。

### 2026-12-19 补记：Home / End / PageUp / PageDown 行导航

在 ↑ / ↓ 的单行移动之外，`NavAction` 又增加了 `RowFirst`、`RowLast`、`RowPagePrevious`、`RowPageNext`，由 `views::jump_row` 处理：**Home / End** 跳到当前筛选后的第一个 / 最后一个可见行；**PageUp / PageDown** 每次移动 `ROW_PAGE_STEP = 10` 个可见行，并分别截断到首 / 尾（不循环）。无选中时 PageDown 从第一行开始，PageUp 从最后一行开始；已到达边界时选择保持不动。五个结果视图继续共用 `filter_bar` → `navigate`，所以滚动与过滤行为一致；F8 / Shift+F8 的差异 landmark 导航不变。

真实 debug 窗口用 `target\keyboard-pages-smoke`（25 个数据行）验证：Table 清空选中后 PageDown 依次到 `L2 ↔ R2`、`L12 ↔ R12`、`L22 ↔ R22`、`L26 ↔ R26`（第四次截断），继续按保持末行；Home → `L2 ↔ R2`，End → `L26 ↔ R26`；PageUp 从末行依次到 `L16 ↔ R16`、`L6 ↔ R6`、`L2 ↔ R2` 后停住；F5 清空选中后按 PageUp 落在最后一行 `L26 ↔ R26`，见 [keyboard-pages.png](docs/screenshots/keyboard-pages.png)。新增桌面单元测试 `home_end_and_page_keys_jump_with_row_clamping`，`cargo test --workspace` **175 项通过**（core 156 + CLI 14 + desktop 5），fmt/clippy 通过。限制：仅结果级行移动，自绘行不获得键盘焦点，未实现完整焦点环、空格/Enter 激活等全键盘操作。

### 2026-12-19 补记：Ctrl+F 聚焦行筛选框

结果视图的通用 `filter_bar` 现在也提供键盘入口：**Ctrl+F**（`Shortcut::command('f')`）只设置一次性的 `FCompareApp.focus_filter`，下一次绘制时由 `filter_bar` 取走并对刚构建的 CPUI 文本框调用 `ui.focus(&filter_response)`；输入文字立即过滤当前结果，过滤变化会清除当前选择并持久化。**Esc** 通过 `ui.take_key(Key::Escape)` 读取：当筛选框聚焦或刚刚失焦时，非空筛选会被清空并把结果恢复为全部可见行（25 / 25），随后方向键重新由结果行导航接管；空筛选的 Esc 仅退出输入框。聚焦期间，输入框自己消费方向键、空格和字符键，不移动行选择。

真实 debug 窗口在 `target\keyboard-pages-smoke` 的 Table 验证：Compare now 后 Ctrl+F 使 UIA 出现 `Edit focused … "Filter rows…"` 与绿色焦点环；输入 `999` 后只剩 `value: 12 → 999`、计数 `1 / 25`，此时按 ↓ 不产生 Record detail；按 Esc 后筛选清空、计数回到 `25 / 25`、焦点释放，再按 ↓ 选中 `L2 ↔ R2`。空筛选时 Ctrl+F → Esc 退出焦点后，下一次 ↓ 从当前行移动到 `L3 ↔ R3`。截图见 [keyboard-filter-focus.png](docs/screenshots/keyboard-filter-focus.png)。该轮未改核心/CLI，测试数仍为 **175**（core 156 + CLI 14 + desktop 5），fmt/clippy 通过。限制：仅作用于当前结果区的文本筛选框；不替换对话框内输入框的 Esc/Ctrl+F 行为，也不自动选中过滤后的第一行。

### 2026-12-19 补记：CLI 同步恢复点查看与恢复

CLI 现在提供 `fcompare backups [--backup-dir <DIR>]` 与 `fcompare restore <GROUP_OR_SNAPSHOT> [--backup-dir <DIR>] [--apply]`，直接复用核心的 `list_sync_backup_records` / `restore_sync_backups`，不需要桌面窗口。`backups` 默认读取配置目录 `backups/`，按最新优先列出每个恢复点的同步组、创建时间、目标目录、快照目录与条目数；没有记录时提示 `No saved sync restore points.` 并以 0 退出。

`restore` 默认是 **dry-run**：打印选中快照与目标，提醒 `Dry run only: nothing was written.`，不修改任何目录。加 `--apply` 后用组或快照目录名选择并调用核心恢复；选择同步组会恢复该组全部快照，因此 `sync --direction both-ways` 的两侧会一起恢复，选择单个快照目录名则只恢复那一条。应用成功打印 `Restore complete: restored N entries from M snapshot(s).` 并退出 0；找不到匹配项、备份清单损坏或恢复失败退出 2，不改动剩余文件。恢复不会删除快照记录，可重复使用；恢复点仍受核心的暂存目录替换与失败回滚保护。

验证夹具 `target\restore-cli-smoke`：`sync left right --apply --backup-dir backups` 建立组 `sync-1797674261181`（1 条快照 `sync-backup-1797674261181`，1 entry，右目录由 `old.txt` 变为 `new.txt`）；`backups --backup-dir backups` 列出该记录；`restore sync-1797674261181 --backup-dir backups` 为 dry-run，目标仍只有 `new.txt`；加 `--apply` 后右目录恢复为 `old.txt`（`old payload\n`）且提示 `Restore complete: restored 1 entries from 1 snapshot(s).`；按快照目录名再恢复一次也成功，manifest 仍为 1。未知选择返回退出码 2 并提示先运行 `fcompare backups`。新增 3 项 CLI 测试（参数解析、按组/按快照名预览与恢复、双向同步同组两条快照一起恢复），`cargo test --workspace` **171 项通过**（core 154 + CLI 14 + desktop 3），fmt/clippy 通过。限制：仅恢复带 sidecar 元数据的托管快照；不提供保留策略清理、同步预览或任意时间点回滚，这些仍由桌面 **Restore points…** / 核心 API 提供。

### 2026-12-19 补记：CLI 文本恢复点查看与恢复

`cargo run -q -p fcompare-cli -- text-backups [--backup-dir <DIR>]` 与 `text-restore <序号或备份目录名> [--backup-dir <DIR>] [--apply]` 现在把桌面端 **Text restore points…** 的能力带到命令行。`text-backups` 只列出带有效 `.fcompare-text-backup.json` sidecar 的记录（最新优先，序号从 1 开始），显示备份目录名、创建时间、原始字节数、目标文件和安全副本路径；无元数据的旧备份不会列出也不会被删除。`text-restore` 默认 dry-run 只预览并提示 `Dry run only: nothing was written.`，`--apply` 才用与桌面相同的 `restore_text_backup` 按原始字节恢复并保留记录。

实测（沿用 `%APPDATA%\fcompare\backups\text-backup-1797675222767` 的 32 字节记录）：`text-backups --backup-dir <...>` 退出 0，列出 `Saved text restore points: 1 (newest first)` 及 `Backup: text-backup-1797675222767 (32 bytes)`；`text-restore 1 --backup-dir <...>` dry-run 退出 0 且不改目标；把 `target\text-transfer\left.txt` 临时改写后执行 `text-restore 1 ... --apply` 退出 0，提示 `Restore complete: restored 32 original byte(s) ...`，恢复后的 SHA-256 `63b00c4a…` 与安全副本及恢复前一致，记录仍为 1 条。按备份目录名 `text-backup-1797675222767` 以 `--apply` 再次恢复同样退出 0；序号 `99` 退出 2（`text restore point index 99 is out of range (1..=1)`），不存在名称 `no-such-backup` 退出 2（`no saved text restore point matches ...`），均不写盘。

新增 2 项 CLI 测试（参数解析；按序号/备份名 dry-run 与恢复、越界和未知选择拒绝）；`cargo test --workspace` **177 项通过**（core 156 + CLI 16 + desktop 5），fmt/clippy 通过。限制与桌面一致：只恢复带元数据的文本安全副本，不提供保留清理、版本差异预览或批量恢复。

### 2026-12-19 补记：数值容差可按比较列限制

`TableCompareOptions.numeric_tolerance_columns: Vec<usize>`（serde 默认空，存储零基比较列索引）与 `with_numeric_tolerance_columns(...)` 已接入。空向量保持原行为：同一个绝对容差应用于所有比较列；非空时仅这些列使用 `numeric_tolerance`，其他比较列按精确文本比较。越界索引返回 `numeric tolerance column index N is out of range for a table with W column(s)`，不在 `compare_columns` 内的索引返回 `numeric tolerance column N is not in the compared columns`，重复索引会归一化去重。桌面 Table 输入卡新增 **Tolerance columns (1-based)** 文本字段（空 = 所有比较列，输入如 `3` 或 `2, 4` 会转为零基索引）；CLI 新增 `--numeric-tolerance-columns <COLUMNS>`（零基、逗号分隔，long_about 有说明）。已有键列、比较列、JSON/JSONL 与 XLSX 表格路径共用该过滤。

验证夹具 `target\tolerance-columns-smoke`（`id,price,amount` 三列三记录，price/amount 的差异均为 0.004）：`--numeric-tolerance 0.05` 且不指定列时退出 0、3 equal 的 Identical；`--numeric-tolerance 0.05 --numeric-tolerance-columns 2`（只让 amount 列使用容差）退出 1，只有 price 的 `10.000 → 10.004` 一行 changed，统计 1 changed / 2 equal；`--numeric-tolerance-columns 1`（只 price）退出 1，两行 amount 差异显示 changed，统计 2 changed / 1 equal。`--numeric-tolerance-columns 9` 退出 2 并报告上述越界错误；`--compare-columns 0,2 --numeric-tolerance-columns 1` 退出 2 并报告不在比较列。真实桌面窗口把 **Numeric tolerance** 设为 `0.05`，**Tolerance columns (1-based)** 留空时得到 IDENTICAL；填 `3` 后只余 `price: 10.000 → 10.004` 一行 changed，填 `2` 后改为两条 amount 行 changed，填 `4` 则显示红色越界错误条；截图见 [tolerance-columns.png](docs/screenshots/tolerance-columns.png)（展示 `3` 输入及只报 price 的结果）。新增 2 项 core 测试（按列限制与键控/无键路径、重复与非法列）与 1 项 CLI 参数测试；`cargo test --workspace` **180 项通过**（core 158 + CLI 17 + desktop 5），fmt/clippy 通过。限制：所有被选列仍共用同一个绝对数值容差，不是每列独立阈值；仍不解析千分位/百分比/日期或使用相对容差。

### 2026-12-19 补记：相对数值容差

Table 引擎新增 `TableCompareOptions.relative_numeric_tolerance: f64`（serde 默认 `0.0`，0 = 关闭）及 `with_relative_numeric_tolerance(...)`。比较列中的两侧文本若都能解析为有限 `f64`，在 `|left-right| <= relative_numeric_tolerance × max(|left|, |right|)` 时视为相等；绝对容差与相对容差以 OR 组合（绝对或相对任一条满足即相等）。`numeric_tolerance_columns` 仍用于选择哪些比较列可使用这两类容差；非有限或负的相对容差返回 `relative numeric tolerance must be a finite non-negative number`。键列仍按精确文本匹配；无键 `Replace` 行在比较列均视为相等时仍重分类为 Equal。桌面 Table 输入卡新增 **Relative numeric tolerance** 字段（`0 = off; e.g. 0.01 for 1%`），CLI 新增 `--relative-numeric-tolerance <VALUE>`（默认 0.0，long_about 已更新）。

验证夹具 `target\relative-tolerance-smoke`（`id,value` 四数据行：左 `100/1000/10/100`，右 `100.5/1005/10.5/102`）。CLI 实测：精确模式 exit 1 / 4 changed；`--relative-numeric-tolerance 0.01` exit 1 / 2 changed / 2 equal（`100.5`、`1005` 在 1% 内归为 equal，`10 → 10.5` 与 `100 → 102` 超阈值仍 changed）；`--numeric-tolerance 0.6 --relative-numeric-tolerance 0.01` exit 1 / 1 changed / 3 equal（`10→10.5` 由绝对容差覆盖，仅 `100→102` changed）；`--relative-numeric-tolerance 0.01 --numeric-tolerance-columns 0` exit 1 / 4 changed（容差只开在 `id` 列，数值列仍精确）；`--relative-numeric-tolerance=-0.1` exit 2 并输出上述错误。桌面 debug 窗口将绝对容差设为 0、相对容差设为 `0.01` 得到 `2 changed · 2 equal`，再设绝对容差 `0.6` 得到 `1 changed · 3 equal`；截图 [relative-numeric-tolerance.png](docs/screenshots/relative-numeric-tolerance.png) 展示字段与 2 changed 的结果。新增 2 项 core 测试（相对阈值/组合阈值/列限制；非有限与负值拒绝）和 1 项 CLI 参数测试；`cargo test --workspace` **183 项通过**（core 160 + CLI 18 + desktop 5），fmt/clippy 通过。限制：不是每列独立阈值；不解析千分位、百分比字符串、日期或金融格式；相对阈值 0 与绝对阈值 0 都关闭；非有限数字不会被隐式转成有限值。

### 2026-12-19 补记：文件夹／同步 Include globs（包含过滤）

`FolderOptions.include: Vec<String>`（serde 默认空）及 `with_include(...)` 已接入 `compare_folders`；同样支持 case-insensitive 匹配。模式以相对路径（始终用 `/`）匹配普通文件：不含斜杠的 `*.md` 同时尝试 `**/*.md`，含斜杠的 `src/**/*.rs` 只按完整相对路径匹配。包含列表为空时包含所有文件；include 与 exclude 同时命中时 exclude 优先；隐藏/递归等现有规则仍在之前生效。目录始终保留在条目中作为容器，即使目录内没有匹配的文件；类型不匹配/符号链接等仍按原有遍历规则处理。过滤后的比较结果自然驱动摘要、重命名检测与同步计划；CLI `--include <GLOB>` 可重复且是 folder/sync 全局参数，桌面 Folder 输入卡在 Exclude globs 与时间容差之间新增 **Include globs (files, comma separated)**。

实测夹具 `target\include-glob-smoke`（`README.md`、`notes.txt`、`docs/guide.md`、`src/main.rs`、`src/skip.rs`）：无过滤时 exit 1 且包含 `notes.txt` 的差异；`--include "*.md" --include "src/**/*.rs"` 时 JSON 摘要为 6 entries / 4 files / 2 dirs / 1 different（只保留 `src/skip.rs` changed，`notes.txt` 不在结果中；目录 `src/`、`docs/` 仍保留）；再加 `--exclude src/skip.rs` 后 exit 0 且筛选结果 5 entries 全 identical；`--include "["` exit 2 并报告 `invalid include pattern "["...`。桌面窗口同样从 6 entries/1 different 变为加 Exclude 后 `IDENTICAL · 5 entries · 5 identical`；设置 `include=[` 时展示红色错误条，改回有效规则后恢复。截图 [include-globs.png](docs/screenshots/include-globs.png)。新增 2 项 core 测试（通配包含 + 目录保留 + exclude 优先；大小写与非法模式），CLI 既有 sync 全局参数解析测试扩展到断言 `--include`；`cargo test --workspace` **185 项通过**（core 162 + CLI 18 + desktop 5），fmt/clippy 通过。限制：目录只是容器不会被 include 隐藏（可能出现仅含目录的条目），不提供 include 的 negated pattern，不改变归档内部或 Git ignore 风格语义。


### 2026-12-19 补记：数值容差的每列绝对阈值覆盖

`TableCompareOptions.numeric_tolerance_overrides: Vec<(usize, f64)>`（serde 默认空，零基比较列索引）与 `with_numeric_tolerance_overrides(...)` 现在允许给不同列分别设置绝对容差。`column_tolerance` 先查显式覆盖，再回退到全局 `numeric_tolerance` / `numeric_tolerance_columns` 的作用域，因此即使某列不在 `Tolerance columns` 里，只要显式写了 `列=阈值` 也会启用该列的绝对容差。相对容差仍由 `numeric_tolerance_columns` 控制，不提供按列相对覆盖。重复列以后一个值为准并排序；越界返回 `numeric tolerance override column index N is out of range for a table with W column(s)`，不在比较列返回 `numeric tolerance override column N is not in the compared columns`，负数/NaN/Infinity 返回 `numeric tolerance override for column N must be a finite non-negative number`。

CLI 新增 `--numeric-tolerance-overrides <COLUMN=TOLERANCE,...>`（零基列索引）；桌面 Table 输入卡在 Tolerance columns 右侧新增 **Per-column absolute tolerances (1-based column=value)**（占位示例 `e.g. 2=0.01, 4=0.5`），解析为 `(列-1, 阈值)` 并随会话持久化。core 新增 3 项测试（distinct per-column thresholds and duplicate override keeps last, overrides independent of tolerance columns, validation errors）；`cargo test --workspace` 现在 **192 项通过**（core 166 + CLI 20 + desktop 6），fmt/clippy 通过。

### 2026-12-19 补记：中文界面与 BC 风格的五种视图筛选

`fcompare-core::session::ViewFilter`（`All` / `Differences` / `Same` / `Context` / `Minor`，serde snake_case）持久化在会话中，中文名称依次为 **全部 / 差别 / 相同 / 上下文 / 次要**。旧的 `show_only_differences: bool` 继续可读：仅当它为 true 且新字段缺失/为 All 时迁移成 Differences；保存时写规范化后的 enum 与兼容 bool。`Session::effective_view_filter()` 统一迁移/生效逻辑。`views::filter_bar` 用 5 个切换按钮取代原来的 Differences only 复选框，按钮带中文提示并在当前结果中即时应用；旧的「仅差异」可通过「差别」得到。文本 / 文件夹 / 归档 / 表格 / 十六进制五个结果视图共用 `apply_view_filter`：先应用文本查询，再按视图筛选；“上下文”保留每个差异（按筛选后的列表计算）及前后各 `Session.context_lines` 个可见行并截断边界（默认 2；选中“上下文”时筛选条出现「上下文行数 − N + 行」步进按钮，范围 1–10，按会话持久化）；“相同”只留相同行；“次要”按显示文本规范化（忽略大小写、空白及标点，仅保留字母数字与 `_`）后的相等判断，只保留有实际差异但规范化后相等的 Changed 行（表格仅当所有差异单元格规范化相等）；文件夹/归档不启用次要判定。筛选切换清空选中并持久化。

主界面主菜单/顶栏/侧栏/模式按钮/主题切换/结果状态或输入按钮中文化：侧栏分组「比较模式 / 工具」，模式「文本比较 / 文件夹比较 / 压缩包比较 / 表格比较 / 图像比较 / 十六进制比较 / MP3 比较 / 版本比较」，顶栏「菜单 / 会话… / 隐藏输入|编辑输入 / 报告 / 跟随系统|浅色|深色 / 关于」，筛选区「全部 / 差别 / 相同 / 上下文 / 次要」、结果状态「完全相同 / 存在差异」、左右「左侧 / 右侧」、按钮「交换左右 / 复制路径 / 报告 / 开始比较 / 重新比较」等。高级对话框正文和部分说明仍为英文。

真实 debug 窗口在 `target\text-transfer` 文本（beta/BETA、epsilon/EPSILON 两处差异）验证：全部 5 / 5，差别 2 / 5，相同 3 / 5，上下文 5 / 5，次要 2 / 5；`target\keyboard-pages-smoke` Table（1 个 changed）在上下文下只显示 L11↔R11 到 L15↔R15 的 5 行（`5 / 25`），次要下 `0 / 25` 并显示中文空状态；关闭重启后上下文筛选仍保持。截图 [view-filters-zh.png](docs/screenshots/view-filters-zh.png)。新增 `view_filters_cover_all_differences_same_context_and_minor`（桌面）与 `view_filter_round_trips_and_legacy_differences_migrates`（core）测试；`cargo test --workspace` 现为 **192 项通过**（core 166 + CLI 20 + desktop 6），fmt/clippy 通过。限制：目前只本地化主界面框架和菜单，不提供语言切换器/英文回退；高级对话框与帮助文本、部分表头/提示仍英文。

### 2026-12-20 补记：比较工作区表单、工具条与摘要中文化

继续把主工作区的中文覆盖补齐：8 种模式的英雄区标题/说明/能力 chips、输入卡（左侧/右侧、浏览、最近、全部模式复选框与占位提示）、表格数值容差（绝对/相对/容差列/按列覆盖）、图像通道容差、版本方案、本地优先提示均已中文化。文本结果区：摘要 `左侧 N 行 · 右侧 N 行 · N 行修改 · N 行删除 · N 行插入 · N 行相同` 与忽略行模式后缀；编辑完整文本、编辑左侧/右侧、保存/应用补丁、文本恢复点；撤销/重做写入及安全副本提示；差异块条 `第 x / y 个差异块 · …`、复制/编辑左右行、应用到右侧/左侧与复制 toast。文件夹/归档结果区：摘要、相对路径与大小/CRC32 列标题、同步预览…/恢复点…、全部解压左侧/右侧…等。

验证：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过，仍为 **192 项通过**（core 166 + CLI 20 + desktop 6）；本轮未改比较逻辑或测试数。debug 窗口在 Table 输入卡与 Text 结果（按 F8 后差异块条）实测中文标签无截断，见 [main-ui-zh.png](docs/screenshots/main-ui-zh.png)、[text-actions-zh.png](docs/screenshots/text-actions-zh.png)。限制：dialog 正文与标题（app.rs）、部分高级提示仍英文（表格/图像/音频/十六进制/版本/合并明细面板已在下一条补记中文化）；无语言切换器，不提供英文回退。

### 2026-12-20 补记：明细面板与三方合并中文化

`apps/fcompare-desktop/src/detail_views.rs` 的可见界面也已中文化：

- 表格：摘要改为 `N 列 · 左侧 N 条记录 · 右侧 N 条记录 · N 条修改 · N 条删除 · N 条插入 · N 条相同`，行状态为「相同 / 已修改 / 仅左侧 / 仅右侧」，`记录明细`、`复制左侧记录` / `复制右侧记录`（toast `左侧/右侧记录已复制为 TSV`）、左右单元格标签、省略列提示和空记录提示一并本地化。
- 图像：摘要、左/右侧尺寸、不同像素、像素差异率、最大通道差、平均绝对误差、图像缩放、适合窗口、四向平移按钮、跨次元警告、容差/alpha 提示、左侧/右侧/差异叠加图面板及本地处理说明。
- 十六进制：字节摘要、变更字节计数、行 ARIA 标签、此侧无字节提示；MP3：属性表头和 13 个字段标签、时长/差异统计、无差异提示、差异项目标题、说明；版本：比较方案/裁决文案、规范化标签、分块标签、组成差异与说明。
- 三方合并：标题、Base/Left/Right 卡片、占位提示、载入/交换/示例按钮、使用说明、冲突解决面板、采用左侧/采用右侧/两侧都采用（先左后右）/保留基准及已选标签、清除选择、已手动编辑/无冲突合并/所有冲突已解决/冲突待处理状态和计数、复制/编辑/保存/丢弃结果按钮、消息与原生文件对话框标题。

UIA 实测：debug 下用 `target\table-detail-zh` 验证摘要 `4 列 · 左侧 4 条记录 · … · 1 条修改 …`，F8 选中后出现 `记录明细`、`复制左侧记录`、`复制右侧记录`、`左侧 Gamma` / `右侧 Gamma` 等（截图 [detail-table-zh.png](docs/screenshots/detail-table-zh.png)）；三方合并载入示例后，冲突区显示 `解决冲突`、`冲突 1`、`左侧 · 我方`、`采用左侧` 等，按 F5 后显示 `所有冲突已解决 · 1 处冲突已解决 · 结果共 4 行`（截图 [merge-zh.png](docs/screenshots/merge-zh.png)）。

验证：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --quiet` 全部通过；测试仍为 **192 项**（core 166 + CLI 20 + desktop 6，本轮仅改显示字符串，未改比较逻辑）。未改动 core 的 `RowKind::label` / `ConflictChoice::label` 等英文 API 文本（CLI/report/tests 仍用英文）；合并消息和部分 core 生成的差异说明仍是英文。高级对话框（app.rs）与无语言切换器的限制仍在。

### 2026-12-20 补记：app.rs 高级对话框中文化

本轮继续中文化 `apps/fcompare-desktop/src/app.rs` 里直接绘制的对话框与状态文字，覆盖关于、导出比较报告、同步预览、同步/文本恢复点、已保存会话、整文件文本编辑、单行编辑、补丁应用、三方合并手动编辑、压缩包预览以及对应文件对话框标题与按钮。内部对话框 ID 保持不变；core 生成的报告正文、CLI 输出与测试夹具仍为英文。

实测 debug 窗口：关于对话框显示「关于 fcompare」中文说明与「关闭」；导出比较报告显示「导出比较报告」「选择格式，查看预览，然后导出一份可分享的报告。」「1 行报告 · Markdown」「复制报告」「导出…」「关闭」；文本编辑对话框显示「编辑左侧文本」「保存文本」「取消」。文本恢复点对话框显示「1 个已保存的恢复点。」；记录列表标签与「原始文件 / 安全副本」提示已中文化。截图见 [about-zh.png](docs/screenshots/about-zh.png)、[report-dialog-zh.png](docs/screenshots/report-dialog-zh.png)、[text-edit-dialog-zh.png](docs/screenshots/text-edit-dialog-zh.png)。

验证：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --quiet` 通过，测试仍为 **192 项**（core 166 + CLI 20 + desktop 6）；仅改字符串，未改比较逻辑。限制：部分由 core 返回的英文错误/状态消息、报告正文与没有语言切换器的情况仍在 README 其他补记中说明。

### 2026-12-20 补记：应用状态、错误与恢复流程提示中文化

继续本地化 `app.rs` 中由桌面层生成的动态状态/错误/保存提示：同步未应用与恢复失败、快照恢复/清理与保留数量、文本恢复字节数、会话保存/更新/删除、文本补丁保存与读写、行编辑错误、统一补丁生成错误、压缩包解压错误等共 43 处字符串。占位符语义保持与调用一致；`core` 的英文报告正文、CLI 输出及测试文本不变。验证：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --quiet` 通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）。本轮仅改显示文本，无新增截图或新逻辑。

### 2026-12-20 补记：合并、补丁与同步状态句中文化

继续翻译 `app.rs` 中剩余的可见复数/状态消息：合并冲突与结果行数、补丁摘要/应用提示、撤销/重做文本写入与剩余可撤销数量、同步计划统计、未解决差异/改名提醒、同步完成/错误/已报告错误数量、快照路径等 17 处。合并结果提示现为 `N 处冲突 · 结果共 M 行`；补丁预览、撤销写入与同步预览统计均有中文文案。验证 fmt/clippy/test 通过，测试仍 **192 项**（core 166 + CLI 20 + desktop 6）；本轮仅改显示字符串。

### 2026-12-20 补记：文本结果整文件复制

文本结果工具栏新增 **复制左侧全文** / **复制右侧全文** 按钮（位于“编辑左侧/编辑右侧”之后）。点击后通过桌面剪贴板写入该侧完整文件文本并显示“左侧/右侧全文已复制到剪贴板”toast；读取失败会显示中文错误条，不写文件。剪贴板是系统文本剪贴板，Windows 会把换行统一为 CRLF；按换行归一化后与源文件逐字符一致。

实测 debug 窗口对 `target\table-detail-zh\left.csv` / `right.csv` 点击两个按钮：`Get-Clipboard -Raw` 分别为 74 / 74 字符（文件各 70 字符，Windows 将 4 个 LF 变为 CRLF），归一化后与源文件完全一致；截图 [copy-fulltext-zh.png](docs/screenshots/copy-fulltext-zh.png)。`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --quiet` 通过，仍 **192 项**（core 166 + CLI 20 + desktop 6）；本轮只改 `views.rs` 和文案。

### 2026-12-20 补记：关于对话框加入快捷键速查

关于对话框新增中英文快捷键参考：F5 比较/重新合并、Ctrl+R 重新比较、Ctrl+F 聚焦当前结果筛选、F8 / Shift+F8 差异跳转、↑ / ↓ 逐行、PageUp / PageDown 每次 10 个可见行、Home / End 首尾行，以及 Esc 清空筛选/离开筛选框、对话框打开时结果快捷键不生效的说明。截图 [about-shortcuts-zh.png](docs/screenshots/about-shortcuts-zh.png)。验证：fmt/clippy/test 通过，仍为 **192 项**（core 166 + CLI 20 + desktop 6）；仅改关于对话框文字。

### 2026-12-20 补记：Ctrl+1…5 快速切换视图筛选

结果视图新增键盘快捷键：`Ctrl+1` 全部、`Ctrl+2` 差别、`Ctrl+3` 相同、`Ctrl+4` 上下文、`Ctrl+5` 次要。适用于文本/文件夹/压缩包/表格/十六进制结果；切换筛选会清除旧行选中和滚动请求并持久化选择。关于对话框与 [about-shortcuts-zh.png](docs/screenshots/about-shortcuts-zh.png) 已同步。debug 实测在 4 行文本结果为 `全部 4/4 → 差别 1/4 → 相同 3/4 → 上下文 3/4 → 次要 0/4 → 全部 4/4`。fmt/clippy/test 通过（**192 项**：core 166 + CLI 20 + desktop 6）。


### 2026-12-20 补记：文本编码选择（GBK / Big5 / Shift_JIS 等）

文本比较输入卡新增“文本编码（两侧相同；仅影响读取，写回仍按 BOM 识别）”下拉：自动（BOM / UTF-8）、UTF-8、UTF-16 LE、UTF-16 BE、GB18030 / GBK、Big5、Shift_JIS、EUC-KR、Windows-1252；CLI 新增 `--text-encoding <ENCODING>`（支持 `gbk`、`big5`、`shift_jis` 等别名，非文本模式传入会报错）。编码保存在会话中，通过 `encoding_rs` 解码后再做逐行/逐词比较。实测 GBK 中文夹具：自动模式把两边都解码成同样的替代字符而判定相同；选 GB18030 / GBK 后正确显示并发现 `张三,北京` → `张三,深圳` 一行差异。截图 [text-encoding-zh.png](docs/screenshots/text-encoding-zh.png)。写入功能仍按原 BOM 识别 UTF-8/UTF-16，非 UTF-8 编码显式读取后的编辑写回会被拒绝，不会损坏原文件。fmt/clippy/test 通过：**194 项**（core 167 + CLI 21 + desktop 6）。


### 2026-12-20 补记：Windows 资源管理器右键整合

- 以当前用户（HKCU，无需管理员）注册两个静态右键菜单动词：文件/文件夹上右键 → **“选择左侧文件用于 fcompare 比较”**，会记住所选文件的绝对路径；再在另一个文件/文件夹上右键 → **“与已选择的左侧文件比较（fcompare）”**，自动按类型（文本 / 文件夹 / ZIP / 图片 / 表格 / MP3 / Hex）打开对应模式并立即比较。Windows 11 的经典右键动词位于“显示更多选项”（Shift+F10）中。
- 安装：`dist\fcompare.exe --explorer-install`；移除：`dist\fcompare.exe --explorer-uninstall`。选择状态保存在 `%APPDATA%\fcompare\explorer-left.txt`。若尚未选择左侧文件就点“与已选择的左侧文件比较”，会打开中文引导错误。此版本是注册表静态动词（非 IExplorerCommand DLL），不接管文件关联，也不请求提权。
- 已实测：debug 安装后 `reg query HKCU\Software\Classes\*\shell\fcompare.pick-left` 与 `Directory\shell\fcompare.compare-left\command` 均指向当前 exe；`--explorer-pick-left` 写入状态；`--explorer-compare-left` 分别以文本和 CSV 夹具自动进入文本/表格模式并比较。截图 [explorer-compare-zh.png](docs/screenshots/explorer-compare-zh.png)。fmt/clippy/test 通过：**196 项**（core 167 + CLI 21 + desktop 8）。
### 2026-12-20 补记：关于对话框内安装/移除资源管理器右键菜单

“关于 fcompare”对话框现在显示当前用户的资源管理器整合状态（已安装 / 未安装），并提供 **安装右键菜单** / **移除右键菜单** 按钮；操作结果显示在对话框内并即时刷新状态。无需命令行即可启用或停用，仍只写 HKCU、不请求管理员权限。截图 [explorer-settings-zh.png](docs/screenshots/explorer-settings-zh.png)。debug 窗口实测：移除后注册表动词消失并显示“未安装”；点击安装后恢复并显示“已安装（当前用户）”。fmt/clippy/test 通过：**196 项**（core 167 + CLI 21 + desktop 8）。
### 2026-12-20 补记：文本忽略行正则

文本比较新增「忽略行正则」输入框（分号分隔）及 CLI 可重复 `--ignore-line-regex`；正则匹配规范化后的整行，与忽略大小写/空白和整行通配共同生效，命中行使用原有 ignored 行数统计。实测 `target\regex-ignore-smoke`：左右分别为 `Generated 12` / `GENERATED:99` 与 `changed old` / `changed new`，启用忽略大小写并填 `^generated[ :]\d+$` 后，结果只剩一处修改（3 等、1 改），摘要显示左右各忽略 1 行；删除/输入非法正则后桌面显示红色错误条，CLI 退出码 2。fmt/clippy 通过，`cargo test --workspace` **200 项通过**（core 170 + CLI 22 + desktop 8）。截图 [regex-ignore.png](docs/screenshots/regex-ignore.png)。
### 2026-12-20 补记：可调“上下文”行数

结果筛选条的“上下文”现在支持可调半径：选中上下文后出现「上下文行数 − 2 + 行」控件，可用 − / + 在 1–10 之间调整，默认 2，改动会清空当前选中并持久化到 `Session.context_lines`（旧会话缺少字段时仍默认 2）。实测 `target\context-lines-smoke`（10 行、第 4 行一处修改）：半径 2 → 5/10 行（第 2–6 行），− 至 1 → 3/10 行（第 3–5 行，再加 − 仍保持 1/3 行），+ 回 2 → 5/10，再 + 至 3 → 7/10；调至 4 后重启再比较仍为 8/10 行。单元测试补充半径 0/1/3/10 的结果断言（桌面 8 项测试总数不变）。fmt/clippy 通过，`cargo test --workspace` **200 项通过**（core 170 + CLI 22 + desktop 8）。截图 [context-lines.png](docs/screenshots/context-lines.png)。
### 2026-12-20 补记：结果行正则筛选

结果筛选条新增 **.** 正则开关，开启后筛选查询按不区分大小写的正则表达式匹配（substring 模式保持原样）。`FilterQuery` 在 `views.rs` 统一编译/匹配，文本、文件夹、归档、表格、十六进制五个结果视图共用；无效表达式显示 `正则错误：…` 并隐藏所有行，关闭开关或改正后恢复。`Session.filter_regex` 持久化开关（旧会话默认 false，当前过滤文本不跨重启保存）。实测 `target\context-lines-smoke` 10 行文本：子串模式 `^line (1|2)$` 为 0/10，切正则模式为 2/10，非法 `(` 为 0/10 并显示错误。新增桌面测试 `regex_result_filter_is_case_insensitive_and_reports_invalid_patterns`；fmt/clippy 通过，`cargo test --workspace` **201 项通过**（core 170 + CLI 22 + desktop 9）。截图 [regex-filter-zh.png](docs/screenshots/regex-result-filter.png)。

### 2026-12-20 补记：按列相对数值容差覆盖

`TableCompareOptions.relative_numeric_tolerance_overrides: Vec<(usize, f64)>`（serde 默认空，零基比较列） 与 `with_relative_numeric_tolerance_overrides(...)` 现在允许为各列独立设置相对误差阈值。`column_relative_tolerance` 先查显式覆盖，再回退到全局 `relative_numeric_tolerance` / `numeric_tolerance_columns`；覆盖独立于“容差列”生效，绝对容差与相对容差仍按 OR 判定。越界：`relative numeric tolerance override column index N is out of range for a table with W column(s)`；不在比较列：`relative numeric tolerance override column N is not in the compared columns`；负值/NaN/Infinity：`relative numeric tolerance override for column N must be a finite non-negative number`。CLI 新增 `--relative-numeric-tolerance-overrides <COLUMN=TOLERANCE,...>`（零基列）；桌面 Table 输入区新增 **按列相对容差（列=数值，从 1 开始）**，占位 `例如 2=0.01, 4=0.005`，随会话持久化。新增夹具 `target\relative-overrides-smoke`（`id,a,b`，两行；a 差 2%，b 分别差约 0.3% / 0.2%）：`--relative-numeric-tolerance-overrides '1=0.03,2=0.005'` exit 0 IDENTICAL；改用 `1=0.01,2=0.005` exit 1 / 2 changed（a: 100→102）；越界列 `3=0.01` exit 2。真实桌面窗口设置 `2=0.03, 3=0.005` → IDENTICAL；界面 1-based `2=0.01, 3=0.005` → 2 changed；`4=0.01` 显示红色越界错误条。截图 [relative-per-column-tolerance.png](docs/screenshots/relative-per-column-tolerance.png)。新增 3 项 core 测试（各列不同阈值/重复列后值生效、覆盖独立于容差列、越界/未比较列/非法数值）与 2 项 CLI 参数测试。`cargo test --workspace` **206 项通过**（core 173 + CLI 24 + desktop 9）；fmt/clippy 通过。

### 2026-12-20 补记：数值容差支持千分位与百分比

启用任一数值容差后，表格数值单元格还会识别带千分位逗号的合法数字（如 `1,234.50`、`-1,234.50`）与末尾百分比（如 `12.5% = 0.125`、`50% = 0.5`）；分组必须为规范的 3 位逗号分组。精确比较（绝对和相对容差都为 0）与未启用容差时仍按原字符串比较，不做格式化。`table::parse_tolerance_number` 只在容差比较路径使用；支持绝对、相对、按列与按列覆盖阈值。夹具 `target\number-format-smoke`：无选项退出码 1；`--numeric-tolerance 0.02` 退出码 1 且仅 1 行变更；再加 `--relative-numeric-tolerance 0.002` 退出码 0。新增 core 测试 `numeric_tolerance_accepts_grouped_thousands_and_percentages`，现在 **207 项通过**（core 174 + CLI 24 + desktop 9），fmt/clippy 通过。
### 2026-12-20 补记：文件夹比较支持文本编码选择

`FolderOptions.text_encoding: TextEncodingChoice`（serde 默认 `Auto`）及 `with_text_encoding(...)` 已接入。Auto 保持按字节精确比较；当勾选“比较文件内容”且未选择快速比较时，显式选择 UTF-8、UTF-16 LE/BE、GB18030/GBK、Big5、Shift_JIS、EUC-KR 或 Windows-1252 会先把两侧文件按同一编码解码（`encoding_rs`，去除解码后的 BOM），再比较解码文本，因此字节大小可以不同。快速比较（大小 + 修改时间）、`compare_contents=false` 仍按原有逻辑。显式选择文本编码时，重命名检测也会先按同一编码解码两侧文本再配对（Auto 仍按字节完全相同）。桌面文件夹输入卡新增“文本编码（仅比较文件内容且非快速比较；两侧相同，按解码后的文本判定相同）”下拉；CLI `--text-encoding` 现在也支持文件夹模式（`--mode folder` 或目录自动识别），其他模式仍报 `--text-encoding is only valid for text and folder comparisons`。验证夹具 `target\folder-encoding-smoke`（左右 UTF-16LE 文本 AB，右侧多一个 BOM，4 B vs 6 B）：默认/UTF-8 比较为不同（exit 1），`--text-encoding utf-16le` 为 IDENTICAL（exit 0）；真实桌面窗口选择 UTF-16 LE 后同样得到 1 条目/1 相同，切回 Auto 后恢复为 1 不同。截图见 [folder-encoding-zh.png](docs/screenshots/folder-encoding-zh.png)。新增 core 测试 `explicit_text_encoding_compares_decoded_text_across_byte_encodings`、`rename_detection_uses_explicit_text_encoding` 与 CLI 测试 `folder_text_encoding_option_is_forwarded_to_folder_options`；`cargo test --workspace` **210 项通过**（core 176 + CLI 25 + desktop 9），fmt/clippy 通过。

### 2026-12-20 补记：显式文本编码也用于重命名配对

开启「检测重命名（内容相同）」时，Auto 仍按字节完全相同配对；若选定了显式文本编码，则会先像普通内容比较一样按该编码解码并去除解码后的 BOM，再配对左右独有文件。因此同一段 UTF-16LE 文本即使一侧带 BOM、字节大小不同，也能识别为 `old.txt → new.txt` 的重命名。配对仍保持确定性、贪心且每个文件最多使用一次；目录与类型不匹配项永不配对。新增 core 测试 `rename_detection_uses_explicit_text_encoding`（Auto → 1 仅左 + 1 仅右；UTF-16 LE → 1 个重命名、无仅左/仅右）；`cargo test --workspace` **210 项通过**（core 176 + CLI 25 + desktop 9）。
