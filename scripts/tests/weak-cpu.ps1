# The preset "Weaker processor" (XIAOHU_WEAK_CPU) and the line on what held the last session back.
#   pwsh -NoProfile -File scripts\tests\weak-cpu.ps1 [-Work <folder>] [-All]      (powershell 5.1 too)
# Nothing is started: a copy of play-foxhound.ps1 ends where its settings are whole, as in chosen-rows.ps1.
# 1. Who is offered it. 2. What a log says of a session: made-up logs of each kind. 3. What a start gives the game with the
# preset: its two things, each only where nobody has chosen, and nothing else. 4. The words, in every language.
param([string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() } }
$root = Join-Path $Work ("weak-cpu-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}
$clear = { Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "Env:$($_.Name)" } }
$kept = @{}; Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { $kept[$_.Name] = $_.Value }
$keptLocal = $env:LOCALAPPDATA
try {
    & $clear
    . (Join-Path $scripts 'launch-checks.ps1')

    # ---- 1. Who is offered it ----
    foreach ($c in @(
            @('AMD Ryzen 5 5500', 12, $true), @('AMD Ryzen 5 5600X 6-Core Processor', 12, $true), @('AMD Ryzen 5 3600 6-Core Processor', 12, $true)
            @('12th Gen Intel(R) Core(TM) i5-12400F', 12, $true), @('12th Gen Intel(R) Core(TM) i5-12450HX', 12, $true), @('Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz', 8, $true)
            @('Intel(R) Core(TM) i7-7700K CPU @ 4.20GHz', 8, $true), @('AMD Ryzen 5 7535HS with Radeon Graphics', 12, $true), @('AMD Ryzen 5 7640HS w/ Radeon 760M Graphics', 12, $true)
            @('AMD Ryzen 5 8600G w/ Radeon 760M Graphics', 12, $true), @('', 12, $true)
            @('AMD Ryzen 5 9600X 6-Core Processor', 12, $false), @('AMD Ryzen 5 7600 6-Core Processor', 12, $false), @('AMD Ryzen 5 7500F 6-Core Processor', 12, $false), @('AMD Ryzen 5 7600X3D 6-Core Processor', 12, $false)
            @('AMD Ryzen 7 9800X3D 8-Core Processor', 16, $false), @('AMD Ryzen 7 5700X 8-Core Processor', 16, $false), @('Intel(R) Core(TM) Ultra 5 245K', 14, $false), @('AMD Ryzen 5 5500', 0, $false))) {
        Test-That ((Test-WeakProcessor $c[0] $c[1]) -eq $c[2]) "$($c[0]), $($c[1]) threads: $(if ($c[2]) { 'offered' } else { 'not offered' })"
    }
    Test-That ((Format-ProcessorName 'AMD Ryzen 5 5600X 6-Core Processor             ') -ceq 'AMD Ryzen 5 5600X' -and (Format-ProcessorName 'Intel(R) Core(TM) i5-9400F CPU @ 2.90GHz') -ceq 'Intel Core i5-9400F') 'a processor is named without its sales words'
    $few = 'AMD Ryzen 5 5500', 12; $many = 'AMD Ryzen 7 9800X3D', 16
    foreach ($c in @(
            @($few, '', $false, $false, 'few'), @($few, 'both', $false, $false, 'few'), @($few, 'cpu', $false, $false, 'held'), @($many, 'cpu', $false, $false, 'held')
            @($few, 'card', $false, $false, ''), @($few, 'cap', $false, $false, ''), @($many, '', $false, $false, ''), @($many, 'both', $false, $false, '')
            @($few, 'cpu', $true, $false, ''), @($few, 'cpu', $false, $true, ''))) {
        $got = Get-WeakCpuOffer $c[0][0] $c[0][1] @{ Kind = $c[1] } $c[2] $c[3]
        Test-That ($got -ceq $c[4]) "$($c[0][1]) threads, the log says '$($c[1])', on $($c[2]), turned down $($c[3]): '$($c[4])' (got '$got')"
    }
    Test-That ((Get-WeakCpuOffer $few[0] $few[1] $null $false $false) -ceq 'few') 'without a log the threads alone count'

    # ---- 2. What a log says ----
    $lookLine = { param([double]$Ms, [int]$Busy, [int]$Draws = 5000)
        "2026-12-27T01:00:00.0Z  INFO xiaohu_gpu::host: $((1000 / $Ms).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)) fps, $($Ms.ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)) ms/frame (9.9 ms preparing: copies 0.4 ms 0.4 MB; 0.0 ms on the GPU; 0.0 ms copying back 0.0 MB), $Draws draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions; the card about $Busy% busy" }
    $sleepLine = { param([double]$Ms) "2026-12-27T01:00:00.1Z  INFO xiaohu_gpu::reflex:   Reflex: 237 sleeps before a game tick since the last line, $($Ms.ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)) ms on average, the longest 7.2 ms" }
    $modeLine = { param([string]$Fg, [string]$Cap) "2026-12-27T00:59:00.0Z  INFO victory::in_effect: in effect: mode: console=Series S (launcher / CLI); output=1920x1080 (environment / launcher); fg=$Fg (environment / launcher); fps_cap=$Cap (environment / launcher); sync_interval=title default (default)" }
    $title = "2026-12-27T00:59:00.0Z  INFO victory::in_effect: in effect: title_defaults: fps_cap=30; sync_interval=2; output=1920x1080"
    # (Frame times go up and down by a twelfth, as in play: a rate that stands still is a case of its own, below.)
    $log = { param([string]$Fg, [string]$Cap, [double]$Ms, [int]$Busy, $Sleep, [int]$Looks = 20, [double]$Sway = 0.04)
        & $modeLine $Fg $Cap; $title
        for ($i = 0; $i -lt $Looks; $i++) { & $lookLine ($Ms * (1 + $Sway * ($i % 5 - 2))) $Busy; if ($null -ne $Sleep) { & $sleepLine $Sleep } } }
    foreach ($c in @(
            @('processor, no frame generation', 'cpu', 'off', 'uncapped', 19.6, 88, 0.3), @('processor, the card nearly full', 'cpu', 'off', 'uncapped', 17.0, 93, 0.2)
            @('card, no frame generation', 'card', 'off', 'uncapped', 21.0, 97, 8.2), @('card at 92 % that is waited for', 'card', 'off', 'uncapped', 21.0, 92, 8.2)
            @('both, the card full and nobody waits', 'both', 'off', 'uncapped', 22.6, 95, 0.4), @('processor, frame generation', 'cpu', 'DLSS 2x', '60 fps', 41.0, 79, 0.0)
            @('card, frame generation', 'card', 'DLSS 2x', 'uncapped', 22.5, 100, 0.0), @('neither clearly, frame generation', 'both', 'DLSS 2x', '60 fps', 42.0, 92, 0.0)
            @('processor, a Radeon', 'cpu', 'off', '60 fps', 41.0, 70, $null), @('card, a Radeon', 'card', 'FSR 2x', '60 fps', 36.0, 100, $null)
            @('the game''s own limit', 'cap', 'off', 'title default', 33.4, 60, 0.0), @('a limit of 60', 'cap', 'DLSS 2x', '60 fps', 16.7, 55, 0.0))) {
        $got = Get-PlayLimit (& $log $c[2] $c[3] $c[4] $c[5] $c[6])
        Test-That ($got.Kind -ceq $c[1] -and $got.Looks -eq 20 -and [math]::Abs($got.Fps - 1000 / $c[4]) -lt 0.6) "$($c[0]): '$($c[1])' (got '$($got.Kind)', $($got.Fps) fps, $($got.Looks) looks)"
    }
    foreach ($c in @(@('with room on the card says nothing: a limit outside the game', '', 'off', 'uncapped', 22.2, 62, 0.1, 0.002), @('the same with frame generation', '', 'DLSS 2x', '120 fps', 22.2, 62, 0.0, 0.002)
            @('the same where the driver waits for the limit', '', 'off', 'uncapped', 16.9, 55, 7.5, 0.002), @('with the card full is the card', 'card', 'DLSS 2x', 'uncapped', 22.2, 99, 0.0, 0.002)
            @('at the game''s own limit is that limit', 'cap', 'off', 'title default', 33.3, 56, 0.0, 0.002), @('that moves by 2 % and more is none', 'cpu', 'DLSS 2x', '60 fps', 41.0, 79, 0.0, 0.02))) {
        $got = Get-PlayLimit (& $log $c[2] $c[3] $c[4] $c[5] $c[6] 20 $c[7])
        Test-That ($got.Kind -ceq $c[1]) "a rate that stands still $($c[0]): '$($c[1])' (got '$($got.Kind)')"
    }
    Test-That ((Get-PlayLimit (& $log 'off' 'uncapped' 19.6 88 0.3 11)).Kind -ceq '') 'under a minute in the world says nothing'
    Test-That ((Get-PlayLimit @()).Kind -ceq '' -and (Get-PlayLimit $null).Kind -ceq '' -and (Get-PlayLimit @('', 'no such line')).Looks -eq 0) 'an empty log says nothing'
    $menuOnly = @(& $modeLine 'off' 'uncapped') + @(1..30 | ForEach-Object { & $lookLine 10.0 40 200 })
    Test-That ((Get-PlayLimit $menuOnly).Looks -eq 0) 'menus and loading (under 1,000 things drawn) do not count'
    $away = @(& $log 'off' 'uncapped' 21.0 97 8.2 14) + '2026-12-27T01:00:00Z  INFO xiaohu_gpu::minimised: window: minimized, the game goes on slower and generates no frames until it is back (XIAOHU_MINIMISED_FPS=0: at full speed) every_ms=33' +
        @(1..60 | ForEach-Object { & $lookLine 33.3 20 }) + '2026-12-27T01:00:00Z  INFO xiaohu_gpu::minimised: window: the game goes on at full speed again after_s=300 minimized=false' + @(& $lookLine 21.0 97) + @(& $sleepLine 8.2)
    $got = Get-PlayLimit $away
    Test-That ($got.Kind -ceq 'card' -and $got.Looks -eq 15) "a minimized window does not count (got '$($got.Kind)', $($got.Looks) looks)"
    [void][IO.Directory]::CreateDirectory($root)
    $big = Join-Path $root 'big.log'
    $esc = [char]27
    $lines = @(& $modeLine 'DLSS 2x' '60 fps') + $title + @(1..6000 | ForEach-Object { "2026-12-27T01:00:00Z  INFO filler: nothing of interest stands in this line, and there are many of them $_" }) + @(1..40 | ForEach-Object { (& $lookLine (41.0 + $_ % 5) 79).Replace(' INFO ', " $esc[32mINFO$esc[0m ").Replace('xiaohu_gpu::host', "$esc[2mxiaohu_gpu::host$esc[0m") })
    [IO.File]::WriteAllLines($big, [string[]]$lines)
    $got = Get-PlayLimit (Read-PlayLimitLines $big 4096 65536)
    Test-That ($got.Kind -ceq 'cpu' -and $got.Looks -eq 40 -and $got.Cap -eq 60) "a long log is read at both ends, colours and all (got '$($got.Kind)', $($got.Looks) looks, cap $($got.Cap))"
    Test-That (@(Read-PlayLimitLines (Join-Path $root 'none.log')).Count -eq 0 -and @(Read-PlayLimitLines '').Count -eq 0) 'a log that is not there is no fault'

    # ---- 3. What a start gives the game ----
    $local = Join-Path $root 'local'; $nv = Join-Path $root 'nvidia-sdk\Streamline\bin\x64'; $fsr = Join-Path $root 'amd-sdk\FidelityFX\bin'
    foreach ($p in (Join-Path $root 'scripts'), $nv, $fsr, (Join-Path $local 'victory\data\7952987A')) { [void][IO.Directory]::CreateDirectory($p) }
    foreach ($f in 'amd_fidelityfx_loader_dx12.dll', 'amd_fidelityfx_framegeneration_dx12.dll', 'amd_fidelityfx_upscaler_dx12.dll') { [IO.File]::WriteAllText((Join-Path $fsr $f), 'x') }
    $file = Join-Path $root 'victory-settings.txt'; $ini = Join-Path $local 'victory\data\7952987A\settings.ini'
    [IO.File]::WriteAllText((Join-Path $root 'scripts\launch-checks.ps1'), [IO.File]::ReadAllText((Join-Path $scripts 'launch-checks.ps1')) + @"

function Get-SelectedCard([string]`$Named = '') { return [pscustomobject]@{ Name = `$global:WeakCard.Name; DedicatedMB = [int64]`$global:WeakCard.MB; DriverVersion = ''; IsIntegrated = `$false } }
function Initialize-FsrFiles { }
function Test-StablePathEnabled { return `$false }
function Get-LaunchReadings { throw 'not read here' }
"@)
    $t = [IO.File]::ReadAllText((Join-Path $scripts 'play-foxhound.ps1')).Replace("`r`n", "`n")
    $a = $t.IndexOf("& (Join-Path `$PSScriptRoot 'cpu-check.ps1')"); $b = $t.IndexOf('# Auto-wire Xiaohu (XIAOHU_*) paths'); $c = $t.IndexOf('# Compute Xiaohu CLI budgets')
    if ($a -lt 0 -or $b -lt $a -or $c -lt $b) { Write-Host 'FAIL play-foxhound.ps1 no longer has the three places this test cuts it at'; exit 1 }
    $t = $t.Substring(0, $a) + "`$exeParentDir = 'X:\game'`n" + $t.Substring($b, $c - $b) + "`n`$global:WeakOut = @{ S = `$settings; Fg = [bool]`$fgOn; Said = `$weakLine }`nreturn`n"
    $t = $t.Replace('(Get-CimInstance Win32_ComputerSystem -OperationTimeoutSec 3 -ErrorAction Stop).TotalPhysicalMemory', '68719476736')
    $play = Join-Path $root 'scripts\play-foxhound.ps1'
    [IO.File]::WriteAllText($play, $t)
    $cards = @{
        r4070 = @{ Name = 'NVIDIA GeForce RTX 4070'; MB = 12010; Dlss = $true }; r5060 = @{ Name = 'NVIDIA GeForce RTX 5060'; MB = 8151; Dlss = $true }
        r3050 = @{ Name = 'NVIDIA GeForce RTX 3050 6GB Laptop GPU'; MB = 6144; Dlss = $true }; amd = @{ Name = 'AMD Radeon RX 6600'; MB = 8176 }
        old = @{ Name = 'AMD Radeon RX 5700 XT'; MB = 8176 }; gtx = @{ Name = 'NVIDIA GeForce GTX 1660'; MB = 8192 }
    }
    $modes = @{
        '1' = @{ Dlss = 'performance'; RenderScale = '0.58'; FrameGen = $true }; '2' = @{ Dlss = 'performance'; RenderScale = '0.58' }
        '3' = @{ SeriesS = $true; Res = '1080'; Dlss = 'performance'; RenderScale = '0.58'; FrameGen = $true }
        '16' = @{ SeriesS = $true; Res = '1080'; Dlss = 'performance'; RenderScale = '0.58'; Ram16 = $true }
    }
    function Invoke-Start([string]$Card, [string]$Mode, [string]$Lines = '', [string]$Rows = '', [hashtable]$Window = @{}) {
        & $clear
        $global:XiaohuOwnFrameGen = $null; $global:XiaohuOwnSize = $null; $global:XiaohuOwnChoices = $null
        $env:LOCALAPPDATA = $local
        foreach ($k in $Window.Keys) { Set-Item "Env:$k" $Window[$k] }
        $global:WeakCard = $cards[$Card]
        foreach ($f in 'nvngx_dlss.dll', 'nvngx_dlssg.dll', 'sl.interposer.dll') { $p = Join-Path $nv $f; if ($cards[$Card].Dlss) { [IO.File]::WriteAllText($p, 'x') } elseif ([IO.File]::Exists($p)) { [IO.File]::Delete($p) } }
        if ($Lines) { [IO.File]::WriteAllText($file, ($Lines -replace "`n", "`r`n") + "`r`n") } elseif ([IO.File]::Exists($file)) { [IO.File]::Delete($file) }
        if ($Rows) { [IO.File]::WriteAllText($ini, "[picture]`r`n$($Rows -replace "`n", "`r`n")`r`n") } elseif ([IO.File]::Exists($ini)) { [IO.File]::Delete($ini) }
        $opts = $modes[$Mode].Clone(); $opts.More = @{ VICTORY_LAUNCHER_MODE = $Mode }
        $global:WeakOut = $null
        try { & $play -Exe 'X:\game\g.exe' @opts *> $null } catch { return @{ S = @{}; Fg = $null; Why = "$_"; Window = '' } }
        if (-not $global:WeakOut) { return @{ S = @{}; Fg = $null; Why = 'the script ended early'; Window = '' } }
        $global:WeakOut.Why = ''; $global:WeakOut.Window = "$env:XIAOHU_PERFORMANCE_PRESET"
        return $global:WeakOut
    }
    $flat = { param($S, [string[]]$Without = @()) (@($S.Keys | Where-Object { $_ -notin (@('VICTORY_MENU_PLAY') + $Without) } | Sort-Object | ForEach-Object { "$_=$($S[$_])" })) -join "`n" }
    $on = 'XIAOHU_WEAK_CPU=1'
    # Off: nothing of it. On: the same start but for its own names.
    foreach ($card in 'r4070', 'r5060', 'amd') {
        foreach ($m in '1', '2', '3') {
            $plain = Invoke-Start $card $m; $with = Invoke-Start $card $m $on
            Test-That (-not $plain.Why -and -not $with.Why -and -not $plain.S.ContainsKey('XIAOHU_PERFORMANCE_PRESET') -and -not $plain.Said -and $with.S.XIAOHU_PERFORMANCE_PRESET -ceq '1' -and $with.Fg -eq $plain.Fg -and
                (& $flat $plain.S) -ceq (& $flat $with.S 'XIAOHU_WEAK_CPU', 'XIAOHU_PERFORMANCE_PRESET')) "$card, mode ${m}: the Performance preset, and else the very same start ($($with.Why))"
        }
        $zero = Invoke-Start $card '3' 'XIAOHU_WEAK_CPU=0'
        Test-That (-not $zero.S.ContainsKey('XIAOHU_PERFORMANCE_PRESET')) "${card}: 0 is off"
    }
    # The 16 GB profile: frame generation 2x where the card has the room and can make it.
    foreach ($c in @(@('r4070', $true, $null), @('r5060', $true, '0'), @('amd', $true, '0'), @('r3050', $false, '0'), @('old', $false, $null), @('gtx', $false, $null))) {
        $plain = Invoke-Start $c[0] '16'; $with = Invoke-Start $c[0] '16' $on
        Test-That (-not $plain.Fg -and -not $plain.Why -and -not $with.Why -and $with.Fg -eq $c[1]) "$($c[0]), 16 GB profile: frame generation $(if ($c[1]) { 'on' } else { 'stays off' }) (got $($with.Fg) $($with.Why))"
        if ($c[1]) {
            $times = if ($with.S.VICTORY_FRAMEGEN_X) { $with.S.VICTORY_FRAMEGEN_X } else { '2' }
            Test-That ($times -eq '2' -and "$($with.S.VICTORY_WINDOWS_BAR_MB)" -ceq "$($c[2])" -and $with.Said -like '*frame generation 2x*') "$($c[0]): 2x, and the windows over the memory $(if ($c[2]) { 'in the PC''s memory' } else { 'on the card as in every other start' }) ($times, '$($with.S.VICTORY_WINDOWS_BAR_MB)')"
        }
    }
    # What the player has chosen stays.
    foreach ($c in @(@('off in F1', "$on`nVICTORY_MENU_FRAMEGEN=0", '', @{}, $false), @('off in settings.ini', $on, 'frame_generation = off', @{}, $false), @('off in this window', $on, '', @{ XIAOHU_FRAME_GENERATION = 'off' }, $false)
            @('on in F1', "$on`nVICTORY_MENU_FRAMEGEN=2", '', @{}, $true), @('"Default" in F1', "$on`nVICTORY_MENU_FRAMEGEN=", '', @{}, $true))) {
        $got = Invoke-Start 'r5060' '16' $c[1] $c[2] $c[3]
        Test-That ($got.Fg -eq $c[4] -and -not $got.Why) "frame generation chosen $($c[0]): $(if ($c[4]) { 'on' } else { 'stays off' }) (got $($got.Fg) $($got.Why))"
    }
    foreach ($c in @(@('off in F1', "$on`nXIAOHU_PERFORMANCE_PRESET=0", '', '0'), @('"Default" in F1', "$on`nXIAOHU_PERFORMANCE_PRESET=", '', ''), @('off in settings.ini', $on, "[xiaohu]`nperformance_preset = off", ''), @('on in settings.ini', $on, "[xiaohu]`nperformance_preset = on", ''))) {
        $got = Invoke-Start 'r5060' '3' $c[1] $c[2]
        Test-That ("$($got.S.XIAOHU_PERFORMANCE_PRESET)" -ceq $c[3] -and -not $got.Why) "the Performance preset chosen $($c[0]) stays (got '$($got.S.XIAOHU_PERFORMANCE_PRESET)' $($got.Why))"
    }
    foreach ($c in @(@('More in F1', "$on`nXIAOHU_REFL_RAYS_HIGH=1", '', @{}, ''), @('More under the older name', "$on`nVICTORY_REFL_RAYS_HIGH=on", '', @{}, ''), @('More in settings.ini', $on, "[xiaohu]`nreflection_rays = more", @{}, ''), @('More in this window', $on, '', @{ XIAOHU_REFL_RAYS_HIGH = '1' }, '')
            @('Normal in F1', "$on`nXIAOHU_REFL_RAYS_HIGH=0", '', @{}, '1'), @('Normal in F1 over an older More', "$on`nXIAOHU_REFL_RAYS_HIGH=0", "[xiaohu]`nreflection_rays = more", @{}, '1'), @('Normal in settings.ini', $on, "[xiaohu]`nreflection_rays = normal", @{}, '1'))) {
        $got = Invoke-Start 'r5060' '3' $c[1] $c[2] $c[3]
        Test-That ("$($got.S.XIAOHU_PERFORMANCE_PRESET)" -ceq $c[4] -and -not $got.Why) "Reflection rays at $($c[0]): the Performance preset, which would take More back, $(if ($c[4]) { 'is set' } else { 'is left out' }) (got '$($got.S.XIAOHU_PERFORMANCE_PRESET)' $($got.Why))"
    }
    $got = Invoke-Start 'r5060' '16' "$on`nXIAOHU_REFL_RAYS_HIGH=1"
    Test-That ($got.Fg -and -not $got.S.ContainsKey('XIAOHU_PERFORMANCE_PRESET') -and $got.Said -like '*: frame generation 2x. What you chose*') "and frame generation comes all the same ($($got.Said))"
    $got = Invoke-Start 'r5060' '3' $on '' @{ XIAOHU_PERFORMANCE_PRESET = '0' }
    Test-That (-not $got.S.ContainsKey('XIAOHU_PERFORMANCE_PRESET') -and $got.Window -ceq '0') 'named in this window it stays, too'
    $got = Invoke-Start 'r5060' '3' '' '' @{ XIAOHU_PERFORMANCE_PRESET = '1'; XIAOHU_START_FILLED = 'XIAOHU_COMMON_PIPELINES XIAOHU_PERFORMANCE_PRESET' }
    Test-That (-not $got.S.ContainsKey('XIAOHU_PERFORMANCE_PRESET') -and $got.Window -ceq '' -and $env:XIAOHU_START_FILLED -ceq 'XIAOHU_COMMON_PIPELINES') 'switched off, what an earlier start left in the window goes'
    $got = Invoke-Start 'r5060' '3' $on '' @{ XIAOHU_PERFORMANCE_PRESET = '1'; XIAOHU_START_FILLED = 'XIAOHU_PERFORMANCE_PRESET' }
    Test-That ($got.S.XIAOHU_PERFORMANCE_PRESET -ceq '1') 'and left on, it is set anew'

    # ---- 4. The words ----
    & $clear
    $holes = { param([string]$Text) (@([regex]::Matches($Text, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join ' ') }
    foreach ($tag in 'en', 'de', 'fr', 'pl', 'tr', 'zh-CN', 'zh-TW', 'es', 'pt-BR', 'ru', 'it', 'cs') {
        $words = ([IO.File]::ReadAllText((Join-Path $tree "locales\$tag.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
        $bad = @(foreach ($k in $CpuEnglish.Keys) {
                $w = [string]$words."launcher.cpu.$k"
                if (-not $w -or (& $holes $w) -cne (& $holes $CpuEnglish[$k]) -or (Get-CpuText $k @() $tag) -cne $w -or ($tag -eq 'en' -and $w -cne $CpuEnglish[$k])) { $k }
            })
        Test-That ($bad.Count -eq 0) "${tag}: every line there$(if ($bad.Count) { ", but: $($bad -join ', ')" })"
    }
    $said = Get-PlayLimitText @{ Kind = 'cpu'; Fps = 23.6; Busy = 81; Cap = 0 } 16257 'en'
    Test-That ($said -like 'The processor held the last session back*24 drawn frames*only 81 % busy*24 GB of RAM*' -and $said -notmatch '\{\d\}') "the line of a processor, with 16 GB of RAM: $said"
    # Native in Classic's place: only where this PC can run it, on an RTX card, behind a session the processor held back, and not after a no.
    $rtx = 'NVIDIA GeForce RTX 4070'; $cpu = @{ Kind = 'cpu' }; $shut = @{ Key = 'pc_small_card' }
    $got = @(foreach ($c in @('classic', $rtx, $true, $null, $cpu, $false), @('', $rtx, $true, $null, $cpu, $false), @('native', $rtx, $true, $null, $cpu, $false), @('classic', $rtx, $false, $null, $cpu, $false), @('classic', $rtx, $true, $shut, $cpu, $false),
            @('classic', $rtx, $true, $null, @{ Kind = 'card' }, $false), @('classic', $rtx, $true, $null, @{ Kind = 'cap' }, $false), @('classic', $rtx, $true, $null, $null, $false), @('classic', $rtx, $true, $null, $cpu, $true),
            @('classic', 'NVIDIA GeForce GTX 1660 Ti', $true, $null, $cpu, $false), @('classic', 'AMD Radeon RX 7800 XT', $true, $null, $cpu, $false), @('classic', '', $true, $null, $cpu, $false)) { [int]((Get-NativeAdvice $c[0] $c[1] $c[2] $c[3] $c[4] $c[5]) -ceq 'offer_native') }) -join ''
    Test-That ($got -ceq '110000000000') "Native is offered where it can run and may help, and nowhere else ($got)"
    $rx = 'AMD Radeon RX 6700 XT'
    $got = @((Get-NativeAdvice 'classic' $rx $true $null $null $false $true $true), (Get-NativeAdvice 'classic' $rx $true $null $cpu $false $true $false), (Get-NativeAdvice 'classic' $rx $true $null $null $true $true $true), (Get-NativeAdvice 'native' $rx $true $null $null $false $true $true), (Get-NativeAdvice 'classic' $rx $true $shut $null $false $true $true), (Get-NativeAdvice 'classic' $rtx $true $null $null $false $false $true), (Get-NativeAdvice 'classic' 'AMD Radeon RX 7800 XT' $true $null $null $false $true $true), (Get-NativeAdvice 'classic' 'AMD Radeon PRO W6800' $true $null $null $false $true $true)) -join '/'
    Test-That ($got -ceq 'offer_native_lost6//////offer_native_lost/offer_native_lost6') "on a Radeon it is offered where Classic lost the card, and not after a no ($got)"
    Test-That ((Get-PlayLimitText @{ Kind = 'cpu'; Fps = 23.6; Busy = 81; Cap = 0 } 32600 'en') -notlike '*24 GB*' -and (Get-PlayLimitText @{ Kind = 'cap'; Fps = 30; Busy = 50; Cap = 30 } 0 'en') -like '*limit of 30 *' -and (Get-PlayLimitText @{ Kind = '' }) -ceq '' -and (Get-PlayLimitText $null) -ceq '') 'the other lines, and none where nothing is known'
} finally {
    & $clear
    foreach ($k in $kept.Keys) { Set-Item "Env:$k" $kept[$k] }
    $env:LOCALAPPDATA = $keptLocal
    foreach ($g in 'WeakCard', 'WeakOut', 'XiaohuOwnFrameGen', 'XiaohuOwnSize', 'XiaohuOwnChoices') { Remove-Variable $g -Scope Global -ErrorAction SilentlyContinue }
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}
Write-Host "weak-cpu: $($script:count - $script:fails) of $($script:count) ok"
exit $(if ($script:fails) { 1 } else { 0 })
