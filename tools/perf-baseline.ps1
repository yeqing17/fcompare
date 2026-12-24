#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Reproducible release-CLI performance baseline for Fcompare.
.DESCRIPTION
  Generates deterministic datasets (unless -SkipGenerate), runs each scenario
  against the release CLI, and records wall time, CPU time and peak working set.
  Outputs machine-readable docs/perf_baseline.json and readable docs/PERF_BASELINE.md.
#>
[CmdletBinding()]
param(
    [string]$Cli = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\fcompare-cli.exe'),
    [string]$DataRoot = (Join-Path (Split-Path $PSScriptRoot -Parent) 'target\perf-baseline'),
    [int]$Runs = 5,
    [int]$Warmups = 1,
    [int]$CancelDelayMs = 100,
    [string]$JsonOut = (Join-Path (Split-Path $PSScriptRoot -Parent) 'docs\perf_baseline.json'),
    [string]$MarkdownOut = (Join-Path (Split-Path $PSScriptRoot -Parent) 'docs\PERF_BASELINE.md'),
    [switch]$SkipGenerate,
    [switch]$NoCancel
)

$ErrorActionPreference = 'Stop'
if ($Runs -lt 1) { throw 'Runs must be at least 1' }
if (-not (Test-Path -LiteralPath $Cli -PathType Leaf)) { throw "CLI not found: $Cli" }
$Cli = (Resolve-Path -LiteralPath $Cli).Path
$repo = Split-Path $PSScriptRoot -Parent

if (-not $SkipGenerate) {
    $generator = Join-Path $PSScriptRoot 'generate_perf_datasets.py'
    & python $generator --out (Join-Path $DataRoot 'datasets')
    if ($LASTEXITCODE -ne 0) { throw "Dataset generation failed with exit code $LASTEXITCODE" }
}

$datasets = Join-Path $DataRoot 'datasets'
$manifest = Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $datasets 'manifest.json') | ConvertFrom-Json
$scenarios = @($manifest.scenarios)
if ($scenarios.Count -eq 0) { throw 'Dataset manifest contains no scenarios' }

function Get-Median {
    param([double[]]$Values)
    $sorted = @($Values | Sort-Object)
    $n = $sorted.Count
    if ($n -eq 0) { return 0.0 }
    if ($n % 2 -eq 1) { return [double]$sorted[($n - 1) / 2] }
    return ([double]$sorted[$n / 2 - 1] + [double]$sorted[$n / 2]) / 2.0
}

function Invoke-MeasuredCli {
    param([string]$Exe, [string[]]$CliArgs)
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $Exe
    foreach ($arg in $CliArgs) { [void]$psi.ArgumentList.Add($arg) }
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $psi.WorkingDirectory = $repo
    $p = [System.Diagnostics.Process]::new()
    $p.StartInfo = $psi
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        if (-not $p.Start()) { throw 'Process.Start returned false' }
        $peak = 0L
        try {
            $p.Refresh()
            $peak = [int64]$p.PeakWorkingSet64
        } catch { }
        # Discard stdout through an async drain so huge diff output neither blocks
        # the child on a full pipe nor accumulates in the parent process.
        $stdoutTask = $p.StandardOutput.BaseStream.CopyToAsync([System.IO.Stream]::Null)
        $stderrTask = $p.StandardError.ReadToEndAsync()
        while (-not $p.WaitForExit(1)) {
            try {
                $p.Refresh()
                $ws = [int64]$p.PeakWorkingSet64
                if ($ws -gt $peak) { $peak = $ws }
            } catch { }
        }
        $p.WaitForExit()
        $sw.Stop()
        $null = $stdoutTask.GetAwaiter().GetResult()
        $stderr = $stderrTask.GetAwaiter().GetResult()
        $cpu = 0.0
        try { $cpu = $p.TotalProcessorTime.TotalMilliseconds } catch { }
        [pscustomobject]@{
            ExitCode = $p.ExitCode
            WallMs = $sw.Elapsed.TotalMilliseconds
            CpuMs = $cpu
            PeakWorkingSetBytes = $peak
            Stderr = $stderr
        }
    } finally {
        $p.Dispose()
    }
}

function Format-Mib {
    param([double]$Bytes)
    return [math]::Round($Bytes / 1MB, 2)
}

$results = [System.Collections.Generic.List[object]]::new()
foreach ($scenario in $scenarios) {
    $left = Join-Path $datasets ([string]$scenario.left)
    $right = Join-Path $datasets ([string]$scenario.right)
    $cliArgs = [string[]]@('--mode', [string]$scenario.mode, $left, $right)
    for ($w = 0; $w -lt $Warmups; $w++) {
        $warm = Invoke-MeasuredCli -Exe $Cli -CliArgs $cliArgs
        if ($warm.ExitCode -ne 1) { throw "Warmup for $($scenario.id) exited $($warm.ExitCode), expected 1 (differences). stderr: $($warm.Stderr)" }
    }
    $samples = @()
    for ($r = 0; $r -lt $Runs; $r++) {
        $run = Invoke-MeasuredCli -Exe $Cli -CliArgs $cliArgs
        if ($run.ExitCode -ne 1) { throw "Run $r for $($scenario.id) exited $($run.ExitCode), expected 1. stderr: $($run.Stderr)" }
        $samples += [pscustomobject]@{
            wall_ms = [math]::Round($run.WallMs, 3)
            cpu_ms = [math]::Round($run.CpuMs, 3)
            peak_working_set_mib = Format-Mib $run.PeakWorkingSetBytes
            exit_code = $run.ExitCode
            stderr_bytes = [System.Text.Encoding]::UTF8.GetByteCount($run.Stderr)
        }
    }
    $walls = [double[]]@($samples | ForEach-Object { $_.wall_ms })
    $cpus = [double[]]@($samples | ForEach-Object { $_.cpu_ms })
    $peaks = [double[]]@($samples | ForEach-Object { $_.peak_working_set_mib })
    $wallMedian = Get-Median $walls
    $cpuMedian = Get-Median $cpus
    $peakMedian = Get-Median $peaks
    $ratio = if ($wallMedian -gt 0) { [math]::Round($cpuMedian / $wallMedian, 3) } else { 0 }
    $summary = [pscustomobject][ordered]@{
        id = [string]$scenario.id
        description = [string]$scenario.description
        mode = [string]$scenario.mode
        input_bytes = [int64]$scenario.input_bytes
        workload = $scenario.workload
        runs = $Runs
        wall_ms_median = [math]::Round($wallMedian, 3)
        wall_ms_min = [math]::Round(($walls | Measure-Object -Minimum).Minimum, 3)
        wall_ms_max = [math]::Round(($walls | Measure-Object -Maximum).Maximum, 3)
        cpu_ms_median = [math]::Round($cpuMedian, 3)
        peak_working_set_mib_median = [math]::Round($peakMedian, 3)
        cpu_over_wall_median = $ratio
        samples = $samples
    }
    $results.Add($summary)
    Write-Host ("{0,-15} median {1,9:F1} ms  peak {2,7:F2} MiB  cpu {3,9:F1} ms  (min {4:F1} / max {5:F1})" -f $scenario.id, $wallMedian, $peakMedian, $cpuMedian, $summary.wall_ms_min, $summary.wall_ms_max)
}

$cancel = $null
if (-not $NoCancel) {
    $target = $scenarios | Where-Object { $_.id -eq 'text_huge' } | Select-Object -First 1
    if ($null -ne $target) {
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $Cli
        foreach ($arg in @('--mode', [string]$target.mode, (Join-Path $datasets ([string]$target.left)), (Join-Path $datasets ([string]$target.right)))) {
            [void]$psi.ArgumentList.Add([string]$arg)
        }
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.CreateNoWindow = $true
        $psi.WorkingDirectory = $repo
        $p = [System.Diagnostics.Process]::new()
        $p.StartInfo = $psi
        try {
            [void]$p.Start()
            $outTask = $p.StandardOutput.BaseStream.CopyToAsync([System.IO.Stream]::Null)
            $errTask = $p.StandardError.ReadToEndAsync()
            Start-Sleep -Milliseconds $CancelDelayMs
            $p.Refresh()
            if ($p.HasExited) {
                $cancel = [ordered]@{
                    scenario = 'text_huge'
                    delay_ms = $CancelDelayMs
                    triggered = $false
                    note = 'process exited before forced termination could be sent'
                    exit_code = $p.ExitCode
                }
            } else {
                $killSw = [System.Diagnostics.Stopwatch]::StartNew()
                $p.Kill($true)
                $exited = $p.WaitForExit(10000)
                $killSw.Stop()
                $cancel = [ordered]@{
                    scenario = 'text_huge'
                    delay_ms = $CancelDelayMs
                    triggered = $true
                    kill_to_exit_ms = [math]::Round($killSw.Elapsed.TotalMilliseconds, 3)
                    exited_within_10s = [bool]$exited
                    note = 'forced termination via Process.Kill(true); CLI has no cooperative cancel signal yet'
                }
            }
            $null = $outTask.GetAwaiter().GetResult()
            $null = $errTask.GetAwaiter().GetResult()
            Write-Host ("forced-kill latency: {0}" -f ($(if ($cancel.triggered) { "$($cancel.kill_to_exit_ms) ms" } else { 'not triggered (already exited)' })))
        } finally {
            $p.Dispose()
        }
    }
}

$cpuInfo = Get-CimInstance Win32_Processor | Select-Object -First 1
$memory = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
$os = Get-CimInstance Win32_OperatingSystem
$logicalProcessors = [Environment]::ProcessorCount
$cliVersion = (& $Cli --version | Out-String).Trim()
$cliHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Cli).Hash.ToLowerInvariant()
$gitCommit = (& git -C $repo rev-parse --short HEAD 2>$null | Out-String).Trim()
$pythonVersion = (& python --version 2>&1 | Out-String).Trim()

$report = [ordered]@{
    format = 1
    generated_at = (Get-Date).ToString('o')
    generated_by = 'tools/perf-baseline.ps1'
    git_commit = $gitCommit
    cli = [ordered]@{
        path = 'dist/fcompare-cli.exe'
        version = $cliVersion
        sha256 = $cliHash
    }
    environment = [ordered]@{
        cpu = ([string]$cpuInfo.Name).Trim()
        physical_cores = [int]$cpuInfo.NumberOfCores
        logical_processors = $logicalProcessors
        memory_bytes = [int64]$memory
        os = "$($os.Caption) $($os.Version)"
        powershell = $PSVersionTable.PSVersion.ToString()
        python = $pythonVersion
    }
    methodology = [ordered]@{
        warmups_per_scenario = $Warmups
        measured_runs_per_scenario = $Runs
        wall_time = 'Stopwatch around Process.Start through full exit (includes CLI startup, file IO and report rendering)'
        peak_memory = 'maximum sampled Process.PeakWorkingSet64 while the child is alive; stdout drained to Stream.Null'
        cpu_time = 'Process.TotalProcessorTime at exit (CPU milliseconds consumed, all threads)'
        datasets = 'target/perf-baseline/datasets (deterministic, regenerated by tools/generate_perf_datasets.py)'
        expected_exit_code = 1
    }
    results = $results
    cancellation = $cancel
}
$jsonFull = if ([System.IO.Path]::IsPathRooted($JsonOut)) { $JsonOut } else { Join-Path $repo $JsonOut }
$mdFull = if ([System.IO.Path]::IsPathRooted($MarkdownOut)) { $MarkdownOut } else { Join-Path $repo $MarkdownOut }
$report | ConvertTo-Json -Depth 12 | Set-Content -Encoding utf8 -LiteralPath $jsonFull

$envLine = "$($report.environment.cpu); $logicalProcessors 逻辑处理器 / $($cpuInfo.NumberOfCores) 物理核; 内存 $([math]::Round($memory / 1GB, 1)) GiB; $($report.environment.os); PowerShell $($report.environment.powershell); $($report.environment.python)"
$lines = [System.Collections.Generic.List[string]]::new()
$lines.Add('# Fcompare 性能基线（CLI）')
$lines.Add('')
$lines.Add("> 由 ``tools/perf-baseline.ps1`` 生成；原始样本见 [perf_baseline.json](perf_baseline.json)。")
$lines.Add('')
$lines.Add("- 采集时间：$($report.generated_at)")
$lines.Add("- Git 提交：``$gitCommit``；被测程序：``$cliVersion``（``$cliHash``）")
$lines.Add("- 环境：$envLine")
$lines.Add("- 方法：每个场景先预热 $Warmups 次，再计时 $Runs 次并取中位数；stdout 异步丢弃到 Stream.Null；比较都在有差异的固定数据集上执行，所有测量的退出码均为 1。")
$lines.Add('')
$lines.Add('## 基准结果')
$lines.Add('')
$lines.Add('| 场景 | 模式 | 输入规模 / 说明 | 中位耗时 (ms) | 范围 min–max (ms) | 峰值内存中位 (MiB) | CPU 中位 (ms) | CPU/墙钟 (核) |')
$lines.Add('| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |')
foreach ($r in $results) {
    $desc = ([string]$r.description).Replace('|', '\|')
    $lines.Add("| ``$($r.id)`` | $($r.mode) | $desc | $('{0:F1}' -f $r.wall_ms_median) | $('{0:F1}' -f $r.wall_ms_min)–$('{0:F1}' -f $r.wall_ms_max) | $('{0:F2}' -f $r.peak_working_set_mib_median) | $('{0:F1}' -f $r.cpu_ms_median) | $('{0:F2}' -f $r.cpu_over_wall_median) |")
}
$lines.Add('')
$lines.Add('口径：耗时覆盖 CLI 启动、读取、比较和输出渲染（stdout 被异步丢弃）；峰值内存是运行期间轮询到的 `PeakWorkingSet64` 最大值的中位数；CPU 是进程退出时的 `TotalProcessorTime`；CPU/墙钟大于 1 表示使用了多线程/多核。')
$lines.Add('')
$totalWall = ($results | Measure-Object -Property wall_ms_median -Sum).Sum
$slowest = $results | Sort-Object wall_ms_median -Descending | Select-Object -First 1
$heaviest = $results | Sort-Object peak_working_set_mib_median -Descending | Select-Object -First 1
$maxCpuRatio = ($results | Sort-Object cpu_over_wall_median -Descending | Select-Object -First 1).cpu_over_wall_median
$slowestShare = if ($totalWall -gt 0) { 100.0 * $slowest.wall_ms_median / $totalWall } else { 0 }
$huge = $results | Where-Object { $_.id -eq 'text_huge' } | Select-Object -First 1
$lines.Add('### 本轮关键观察')
$lines.Add('')
$lines.Add("- 最慢场景是 ``$($slowest.id)``：中位 **$('{0:F1}' -f $slowest.wall_ms_median) ms**，占 7 个场景中位耗时总和的 $('{0:F1}' -f $slowestShare)%；峰值内存最高是 ``$($heaviest.id)``（中位 **$('{0:F2}' -f $heaviest.peak_working_set_mib_median) MiB**）。")
if ($null -ne $huge) {
    $hugeInputMiB = $huge.input_bytes / 1MB
    $hugeRatio = if ($hugeInputMiB -gt 0) { $huge.peak_working_set_mib_median / $hugeInputMiB } else { 0 }
    $lines.Add("- 文本巨大型 ``text_huge`` 中位 $('{0:F1}' -f $huge.wall_ms_median) ms / $('{0:F2}' -f $huge.peak_working_set_mib_median) MiB；两侧输入合计 $('{0:F1}' -f $hugeInputMiB) MiB，峰值工作集约为输入量的 $('{0:F2}' -f $hugeRatio) 倍，是内存占用的首要观察对象。")
}
$lines.Add("- 所有场景 CPU/墙钟最大仅 $('{0:F2}' -f $maxCpuRatio) 核，当前比较路径基本是单线程；CPU 时间与墙钟接近，耗时主要消耗在进程内计算/分配而不是等待 I/O。")
$lines.Add('- `archive_large` 不能当作解压吞吐：核心 `compare_archives` 只读取 ZIP 条目名、CRC32、解压大小和加密标记，不解压条目内容；该场景测量的是大量条目下的中央目录解析与报告渲染（2049 行）。若以后改为比较解压内容，应重跑并更新本基线。')
$lines.Add("- 下一步优先：对最慢的 ``$($slowest.id)`` 做剖析后小步优化，同时以 ``text_huge`` 为峰值内存对照；每轮保持全量正确性测试与退出码/差异内容不变，再用本脚本重跑对比。")
$lines.Add('')
$lines.Add('## 取消 / 强制终止响应')
$lines.Add('')
if ($null -eq $cancel) {
    $lines.Add('- 本次未测量（使用 `-NoCancel`）。')
} elseif ($cancel.triggered) {
    $lines.Add("- 在 ``text_huge`` 启动后等待 $CancelDelayMs ms，再调用 ``Process.Kill(true)`` 强制结束整个进程树；从调用到确认退出耗时 **$($cancel.kill_to_exit_ms) ms**（10 秒内退出：$($cancel.exited_within_10s)）。")
    $lines.Add('- 限制：CLI 当前没有协作式取消信号/优雅取消接口；该数值仅为操作系统强制终止的响应上限，不能当作“可取消并清理现场”的功能证明。若进程在计时点前已自然结束，会被标记为未触发。')
} else {
    $lines.Add("- 计划在启动后 $CancelDelayMs ms 强制结束，但进程提前自然退出，未触发（退出码 $($cancel.exit_code)）。")
}
$lines.Add('')
$lines.Add('## 复现')
$lines.Add('')
$lines.Add('```powershell')
$lines.Add('python tools/generate_perf_datasets.py')
$lines.Add('cargo build --release --locked -p fcompare-cli')
$lines.Add('Copy-Item target/release/fcompare.exe dist/fcompare-cli.exe -Force')
$lines.Add('pwsh -NoProfile -File tools/perf-baseline.ps1 -SkipGenerate')
$lines.Add('```')
$lines.Add('')
$lines.Add('数据集由 `tools/generate_perf_datasets.py` 用固定公式确定性生成（默认写入已忽略的 `target/perf-baseline/datasets`），可先运行 `-SkipGenerate` 复用同一批数据。修改算法后应在同一环境重跑对照，并同时比较 JSON 中的原始样本与硬件信息。')
$lines.Add('')
$lines.Add('## 基线用途与边界')
$lines.Add('')
$lines.Add('- 本基线是后续优化的验收参照，不是“最快”宣传数字；没有做 JIT、磁盘缓存冷热或后台负载隔离。这是共享桌面环境，首次/后续运行可能受系统负载、频率和杀毒扫描影响，表中同时保留 min–max 与 JSON 原始样本；比较优化效果时应在同一时段连续重跑并看多次结果。')
$lines.Add('- 覆盖小型/大型/巨大型文本、二进制十六进制、多小文件目录、深层目录和大型 ZIP，不覆盖交互式桌面 UI 的渲染手感或 GPU。')
$lines.Add('- 任何优化必须同时报告同一数据集上的耗时/内存/CPU 变化，并保持退出码、差异内容与正确性测试不变。')
$lines.Add('- 本轮仅建立测量工具与基线，不修改比较算法；后续优先针对基线中占比最大的场景，先补对应正确性测试再做小步优化。')
$lines.Add('')
$lines -join "`n" | Set-Content -Encoding utf8 -LiteralPath $mdFull
Write-Host "Wrote $jsonFull and $mdFull"
