# Fcompare 性能基线（CLI）

> 由 `tools/perf-baseline.ps1` 生成；原始样本见 [perf_baseline.json](perf_baseline.json)。

- 采集时间：2026-12-25T02:22:48.8306241+08:00
- Git 提交：`4dd3972`；被测程序：`fcompare 0.1.1`（`e6f95970cff473c0fb6723a61bb77e3fefc04e01608397b6c4da0028a601b64f`）
- 环境：12th Gen Intel(R) Core(TM) i3-12100F; 8 逻辑处理器 / 4 物理核; 内存 15.8 GiB; Microsoft Windows 11 专业工作站版 10.0.26300; PowerShell 7.6.11; Python 3.12.7
- 方法：每个场景先预热 1 次，再计时 5 次并取中位数；stdout 异步丢弃到 Stream.Null；比较都在有差异的固定数据集上执行，所有测量的退出码均为 1。

## 基准结果

| 场景 | 模式 | 输入规模 / 说明 | 中位耗时 (ms) | 范围 min–max (ms) | 峰值内存中位 (MiB) | CPU 中位 (ms) | CPU/墙钟 (核) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `text_small` | text | text: 0.06 MiB each side, 472 lines, 9 changed lines | 40.4 | 34.5–45.3 | 7.32 | 15.6 | 0.39 |
| `text_large` | text | text: 8.00 MiB each side, 60350 lines, 60 changed lines | 293.4 | 280.2–306.1 | 146.87 | 234.4 | 0.80 |
| `text_huge` | text | text: 64.00 MiB each side, 482798 lines, 96 changed lines | 2155.2 | 2086.1–2304.7 | 1120.47 | 1937.5 | 0.90 |
| `binary_16m` | hex | hex: 16 MiB binary each side, 16 modified 1 MiB blocks | 3592.7 | 3498.8–3733.1 | 655.02 | 3062.5 | 0.85 |
| `folder_many` | folder | folder: 1996 left files / 2005 right files in 20 dirs (+1 right-only dir); 117 content changes, 4 left-only files, 5 right-only files | 249.7 | 235.5–280.5 | 9.25 | 187.5 | 0.75 |
| `folder_deep` | folder | folder: 60 files per side nested 20 directory levels deep (+1 right-only at leaf); 4 content changes | 45.5 | 41.9–49.6 | 7.27 | 15.6 | 0.34 |
| `archive_large` | archive | archive: 2048 files (~48.0 MiB uncompressed) each side; 4 modified entries + 1 right-only entry | 90.4 | 83.9–93.5 | 55.32 | 46.9 | 0.52 |

口径：耗时覆盖 CLI 启动、读取、比较和输出渲染（stdout 被异步丢弃）；峰值内存是运行期间轮询到的 `PeakWorkingSet64` 最大值的中位数；CPU 是进程退出时的 `TotalProcessorTime`；CPU/墙钟大于 1 表示使用了多线程/多核。

### 本轮关键观察

- 最慢场景是 `binary_16m`：中位 **3592.7 ms**，占 7 个场景中位耗时总和的 55.6%；峰值内存最高是 `text_huge`（中位 **1120.47 MiB**）。
- 文本巨大型 `text_huge` 中位 2155.2 ms / 1120.47 MiB；两侧输入合计 128.0 MiB，峰值工作集约为输入量的 8.75 倍，是内存占用的首要观察对象。
- 所有场景 CPU/墙钟最大仅 0.90 核，当前比较路径基本是单线程；CPU 时间与墙钟接近，耗时主要消耗在进程内计算/分配而不是等待 I/O。
- `archive_large` 不能当作解压吞吐：核心 `compare_archives` 只读取 ZIP 条目名、CRC32、解压大小和加密标记，不解压条目内容；该场景测量的是大量条目下的中央目录解析与报告渲染（2049 行）。若以后改为比较解压内容，应重跑并更新本基线。
- 下一步优先：对最慢的 `binary_16m` 做剖析后小步优化，同时以 `text_huge` 为峰值内存对照；每轮保持全量正确性测试与退出码/差异内容不变，再用本脚本重跑对比。

## 取消 / 强制终止响应

- 在 `text_huge` 启动后等待 100 ms，再调用 `Process.Kill(true)` 强制结束整个进程树；从调用到确认退出耗时 **23.872 ms**（10 秒内退出：True）。
- 限制：CLI 当前没有协作式取消信号/优雅取消接口；该数值仅为操作系统强制终止的响应上限，不能当作“可取消并清理现场”的功能证明。若进程在计时点前已自然结束，会被标记为未触发。

## 复现

```powershell
python tools/generate_perf_datasets.py
cargo build --release --locked -p fcompare-cli
Copy-Item target/release/fcompare.exe dist/fcompare-cli.exe -Force
pwsh -NoProfile -File tools/perf-baseline.ps1 -SkipGenerate
```

数据集由 `tools/generate_perf_datasets.py` 用固定公式确定性生成（默认写入已忽略的 `target/perf-baseline/datasets`），可先运行 `-SkipGenerate` 复用同一批数据。修改算法后应在同一环境重跑对照，并同时比较 JSON 中的原始样本与硬件信息。

## 基线用途与边界

- 本基线是后续优化的验收参照，不是“最快”宣传数字；没有做 JIT、磁盘缓存冷热或后台负载隔离。这是共享桌面环境，首次/后续运行可能受系统负载、频率和杀毒扫描影响，表中同时保留 min–max 与 JSON 原始样本；比较优化效果时应在同一时段连续重跑并看多次结果。
- 覆盖小型/大型/巨大型文本、二进制十六进制、多小文件目录、深层目录和大型 ZIP，不覆盖交互式桌面 UI 的渲染手感或 GPU。
- 任何优化必须同时报告同一数据集上的耗时/内存/CPU 变化，并保持退出码、差异内容与正确性测试不变。
- 本轮仅建立测量工具与基线，不修改比较算法；后续优先针对基线中占比最大的场景，先补对应正确性测试再做小步优化。

