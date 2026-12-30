# Run log filtering and Native seeded-from reporting in scripts\report.ps1 and scripts\launcher-native.ps1.
#   pwsh -NoProfile -File scripts\tests\report.ps1 [-Work <folder>] [-All]      (powershell 5.1 too)
# All files are made up in a temporary folder of this test's own; nothing outside it is touched.
param([string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() } }
$root = Join-Path $Work ("report-own-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}
$clear = { Get-ChildItem Env:XIAOHU_*, Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "Env:$($_.Name)" } }
$kept = @{}; Get-ChildItem Env:XIAOHU_*, Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object { $kept[$_.Name] = $_.Value }
$keptLocal = $env:LOCALAPPDATA
$ownUtf8 = New-Object Text.UTF8Encoding($false)
function Put([string]$Path, [string]$Text = '') {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path))
    [IO.File]::WriteAllText($Path, $Text, $ownUtf8)
}
try {
    & $clear
    $env:LOCALAPPDATA = Join-Path $root 'local'
    . (Join-Path $scripts 'report.ps1')
    $ErrorActionPreference = 'Stop'

    # ---- Own log file names ----
    foreach ($good in 'victory-nvidia-20261228-120000-1.log', 'xiaohu-v3-20261228-120000.log', 'xiaohu-fallback.log', 'victory.log', 'xiaohu.log', 'play.log') {
        Test-That (Test-OwnRunLogName $good) "own log name accepted: $good"
    }
    foreach ($bad in 'otherapp-20261228-120000.log', 'otherapp.log', 'shader-build-20261228-120000.log', 'launcher-leftover.log', 'xiaohu-play-20261228-120000-1-native.log', 'victory2.log', '') {
        Test-That (-not (Test-OwnRunLogName $bad)) "non-own log name rejected: $bad"
    }

    # ---- Own log content (crate targets) ----
    $cDir = Join-Path $root 'content'
    $ownClassic = Join-Path $cDir 'xiaohu-v3-20261228-120000.log'
    Put $ownClassic ("# xiaohu=v3.0 exe=victory.exe console=series-s`r`n" +
        "2026-12-28T12:00:00.000000Z  INFO xiaohu_gpu::host: host device: D3D12 device made`r`n")
    $ownAnsi = Join-Path $cDir 'victory-nvidia-20261228-120000-1.log'
    Put $ownAnsi ("$([char]27)[2m2026-12-28T12:00:00.000000Z$([char]27)[0m  INFO victory::in_effect: in effect: mode: console=Series S`r`n")
    $foreignStamped = Join-Path $cDir 'victory-20261228-120000.log'
    Put $foreignStamped ("# console=series-s build=release`r`n" +
        "2026-12-28T12:00:00.000000Z  INFO other_gpu::device: created`r`n" +
        "2026-12-28T12:00:01.000000Z  INFO other_hle::main: running`r`n")
    $foreignNoStamp = Join-Path $cDir 'xiaohu-20261228-120000.log'
    Put $foreignNoStamp "INFO other_loader::pe: mapped`r`n"
    $nativeCrates = Join-Path $cDir 'xiaohu-20261228-120500.log'
    Put $nativeCrates "2026-12-28T12:05:00.000000Z  INFO xiaohu_native_pc::render: card ready`r`n"
    $playOwn = Join-Path $cDir 'play.log'
    Put $playOwn "2026-12-28T12:00:00.000000Z  INFO xiaohu_hle::settings: loaded`r`n"
    $playForeign = Join-Path $cDir 'play-foreign.log'
    Put $playForeign "# other=1.0`r`nstarted`r`n"
    $stubOwn = Join-Path $cDir 'xiaohu-fallback.log'
    Put $stubOwn 'fallback'

    Test-That (Test-OwnRunLogFile $ownClassic $false) 'Classic log with xiaohu_gpu:: accepted'
    Test-That (Test-OwnRunLogFile $ownAnsi $false) 'Classic log with ANSI prefix and victory:: accepted'
    Test-That (-not (Test-OwnRunLogFile $foreignStamped $false)) 'foreign crate targets rejected even with victory- filename and # console= header'
    Test-That (-not (Test-OwnRunLogFile $foreignNoStamp $false)) 'foreign unstamped crate targets rejected'
    Test-That (-not (Test-OwnRunLogFile $nativeCrates $false)) 'Native crate targets (xiaohu_native_pc::) rejected for Classic'
    Test-That (Test-OwnRunLogFile $playOwn $true) 'play.log with our Classic crate accepted'
    Test-That (-not (Test-OwnRunLogFile $playForeign $true)) 'generic play.log without our header or crates rejected'
    Test-That (Test-OwnRunLogFile $stubOwn $false) 'short stub with our own prefix kept (early crash / self-test fixture)'

    # ---- Find-RunLog and Get-NextRunStart ignore another project's logs ----
    $baseTime = (Get-Date).AddMinutes(-20)
    $vLogs = Join-Path $env:LOCALAPPDATA 'victory\logs'
    $xLogs = Join-Path $env:LOCALAPPDATA 'xiaohu\logs'
    $onlyForeign1 = Join-Path $vLogs 'otherapp-20261228-121000.log'
    $onlyForeign2 = Join-Path $vLogs 'victory-20261228-121100.log'
    Put $onlyForeign1 "2026-12-28T12:10:00.000000Z  INFO other_gpu::host: frame`r`n"
    Put $onlyForeign2 "2026-12-28T12:11:00.000000Z  INFO other_hle::run: frame`r`n"
    [IO.File]::SetLastWriteTime($onlyForeign1, $baseTime.AddMinutes(5))
    [IO.File]::SetLastWriteTime($onlyForeign2, $baseTime.AddMinutes(6))
    Test-That ((Find-RunLog $env:LOCALAPPDATA) -eq '') 'folder with only foreign logs returns no Classic run log'

    $ours = Join-Path $vLogs 'xiaohu-v3-20261228-120000.log'
    Put $ours ("# xiaohu=v3.0 exe=victory.exe console=series-s`r`n" +
        "2026-12-28T12:00:00.000000Z  INFO xiaohu_gpu::host: 60.0 fps`r`n")
    [IO.File]::SetLastWriteTime($ours, $baseTime.AddMinutes(1))
    Test-That ((Find-RunLog $env:LOCALAPPDATA) -eq $ours) 'Find-RunLog skips newer foreign logs and finds older Classic log'

    $env:VICTORY_LOG_FILE = $onlyForeign2
    Test-That ((Find-RunLog $env:LOCALAPPDATA) -eq $ours) 'Find-RunLog skips VICTORY_LOG_FILE pointing at foreign crates'
    $env:VICTORY_LOG_FILE = ''

    $to = [datetime]::Parse('2026-12-28T12:02:00Z', [Globalization.CultureInfo]::InvariantCulture, [Globalization.DateTimeStyles]'AdjustToUniversal,AssumeUniversal').ToLocalTime()
    [IO.File]::SetLastWriteTime($onlyForeign1, $to.AddMinutes(2))
    [IO.File]::SetLastWriteTime($onlyForeign2, $to.AddMinutes(3))
    Test-That ($null -eq (Get-NextRunStart $ours $to)) 'Get-NextRunStart ignores newer foreign logs in the same folder'

    # Fallback directory (xiaohu\logs) still works when victory\logs has only foreign logs.
    [IO.File]::Delete($ours)
    $fallback = Join-Path $xLogs 'xiaohu-v3-20261228-115000.log'
    Put $fallback "2026-12-28T11:50:00.000000Z  INFO xiaohu::run: started`r`n"
    Test-That ((Find-RunLog $env:LOCALAPPDATA) -eq $fallback) 'Find-RunLog falls back to xiaohu\logs when victory\logs has only foreign logs'
    [IO.File]::Delete($fallback)

    # ---- End-to-end report.ps1 with Native + foreign Classic logs + seeded-from.txt ----
    $repo = Join-Path $root 'app'
    foreach ($sub in 'scripts', 'locales', 'target\native') { [void][IO.Directory]::CreateDirectory("$repo\$sub") }
    foreach ($f in 'launch-checks.ps1', 'launcher-native.ps1', 'report.ps1') { [IO.File]::Copy("$scripts\$f", "$repo\scripts\$f", $true) }
    [IO.File]::Copy("$tree\locales\en.json", "$repo\locales\en.json", $true)
    Put "$repo\target\native\xiaohu-native.exe" 'x'
    Put "$repo\victory-settings.txt" "XIAOHU_ENGINE=native`r`n"

    $natTitle = Join-Path $env:LOCALAPPDATA 'victory\data-native\7952987A'
    $natLog = Join-Path $env:LOCALAPPDATA 'victory\data-native\logs\xiaohu-play-20261228-121500-1-native.log'
    Put $natLog "2026-12-28T12:15:00.000000Z  INFO xiaohu_native_pc::render: card ready`r`n"

    $seed = Join-Path $natTitle 'seeded-from.txt'
    $shell = [Diagnostics.Process]::GetCurrentProcess().MainModule.FileName

    # Case 1: empty / headerless seeded-from.txt -> no "saves copied" line; foreign Classic logs ignored.
    Put $seed "# nothing here`r`n"
    $ErrorActionPreference = 'Continue'
    $outEmpty = @(& $shell -NoProfile -ExecutionPolicy Bypass -File "$repo\scripts\report.ps1" -NoSave -Utf8 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $ErrorActionPreference = 'Stop'
    Test-That ($outEmpty -match 'Classic, its last run:' -and $outEmpty -match 'Run log:\s+none found') 'report shows no Classic log when only foreign logs exist'
    Test-That ($outEmpty -notmatch 'otherapp|other_gpu|other_hle') 'foreign project log lines do not appear in report'
    Test-That ($outEmpty -notmatch 'saves copied') 'missing date and count omits the saves-copied line'

    # Case 2: large seeded-from.txt (> 8 KB) -> header at top is read and formatted cleanly.
    $say = '2026-12-28T12:15:{0}.000000Z  INFO xiaohu_native_loader::mod_cost: mods: cost: VISE, speedo.asi; loading took 812 ms; {1}; not compared with and without them'
    Put $natLog ((@('2026-12-28T12:15:00.000000Z  INFO xiaohu_native_pc::render: card ready', ($say -f '01', 'no calls of ours into them counted yet'), ($say -f '40', 'our calls into them 0.004 ms a frame, the longest 0.210 ms in ten seconds')) -join "`r`n") + "`r`n")
    $many = (1..120 | ForEach-Object { ('a' * 64) + "  saves\0009000000000001\slot_$_\v1\blob" }) -join "`r`n"
    Put $seed ("# copied`r`ncopied=2026-12-28T12:00:00Z`r`nfrom=classic`r`nsaves=4`r`nleft_out=0`r`n" + $many + "`r`n")
    $ErrorActionPreference = 'Continue'
    $outFull = @(& $shell -NoProfile -ExecutionPolicy Bypass -File "$repo\scripts\report.ps1" -NoSave -Utf8 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $ErrorActionPreference = 'Stop'
    Test-That ($outFull -match 'Native:\s+4 saves copied at 2026-12-28T12:00:00Z, 0 left out') 'report reads header from a > 8 KB seeded-from.txt'
    $costs = @($outFull -split "`n" | Where-Object { $_ -match '^Native:\s+mods cost: ' })
    Test-That ($costs.Count -eq 1 -and $costs[0] -match 'VISE, speedo\.asi; loading took 812 ms; our calls into them 0\.004 ms a frame') 'report has one line of what mods cost, the last one said'
    Test-That ($outEmpty -notmatch 'mods cost') 'without mods the report has no such line'
    if ($All) { Write-Host $outFull }

    # ---- Missing NVIDIA files finding (Finding #1, right advice, no "turn frame generation on") ----
    $noDlssLog = Join-Path $cDir 'victory-nvidia-20260101-120000-1000.log'
    Put $noDlssLog (@(
        '# xiaohu=v4.1.0 exe=victory.exe console=series-x build=release card_mb=12282'
        '# launcher: 12 GB profile: on (12282 MB VRAM, Series X; -NoCard12GB turns it off)'
        '# launcher: Missing NVIDIA files: running without DLSS and frame generation.'
        '# check: ram_mb=32668 commit_mb=65436 card_mb=12282'
        '2026-01-01T12:00:01.000000Z  INFO xiaohu_gpu::device: Xiaohu host device: created on high-performance adapter adapter=NVIDIA GeForce RTX 4070 vendor=0x10de device=0x2786 own_memory_mb=12282'
        '2026-01-01T12:00:02.000000Z  INFO victory::in_effect: in effect: mode: console=Series X (launcher); output=2560x1440 (environment / launcher); render=native; upscaler=off (environment / launcher); fg=off (frame generation needs an upscaler); fps_cap=uncapped (environment / launcher)'
        '2026-01-01T12:01:00.000000Z  INFO xiaohu_gpu::host: 23.0 fps, 43.5 ms/frame (12.0 ms preparing: copies 0.1 ms 0.1 MB; 5.0 ms on the GPU; 0.0 ms copying back 0.0 MB), 6000 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions; the card about 56% busy'
        '2026-01-01T12:04:00.000000Z  INFO xiaohu_gpu::host: 23.5 fps, 42.5 ms/frame (12.0 ms preparing: copies 0.1 ms 0.1 MB; 5.0 ms on the GPU; 0.0 ms copying back 0.0 MB), 6000 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions; the card about 58% busy'
        '2026-01-01T12:07:00.000000Z  INFO xiaohu_gpu::host: 24.0 fps, 41.7 ms/frame (12.0 ms preparing: copies 0.1 ms 0.1 MB; 5.0 ms on the GPU; 0.0 ms copying back 0.0 MB), 6000 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions; the card about 60% busy'
    ) -join "`r`n") + "`r`n"
    $details = $false
    $noDlssRun = Read-RunLog $noDlssLog
    $noDlssLines = @(Format-PlayerFindings (Get-PlayerFindings $noDlssRun 12282))
    Test-That ($noDlssRun.NvidiaFilesMissing) 'Read-RunLog detects Missing NVIDIA files even with details off'
    Test-That ($noDlssLines.Count -ge 2 -and $noDlssLines[1] -like "1. NVIDIA's DLSS files were missing*Get NVIDIA DLSS*Get-NVIDIA-DLSS.cmd*") "Missing NVIDIA files is finding #1 with the right advice ($($noDlssLines -join ' | '))"
    Test-That ((@($noDlssLines) -join ' ') -notlike '*Turn frame generation*') 'Missing NVIDIA files suppresses "Turn frame generation on" advice'
    $noDlssPlain = @(Get-PlainCauses $noDlssRun 12282)
    Test-That ($noDlssPlain.Count -ge 2 -and $noDlssPlain[1] -like "- NVIDIA's DLSS files were missing*Get-NVIDIA-DLSS.cmd*") 'Get-PlainCauses puts Missing NVIDIA files first too'
} catch {
    Test-That $false "test failed: $($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber)"
} finally {
    & $clear
    foreach ($k in $kept.Keys) { [Environment]::SetEnvironmentVariable($k, $kept[$k]) }
    $env:LOCALAPPDATA = $keptLocal
    try { [IO.Directory]::Delete($root, $true) } catch { Write-Host "left behind: $root" }
}
Write-Host "report: $($script:count - $script:fails) of $($script:count) ok"
exit $(if ($script:fails) { 1 } else { 0 })
