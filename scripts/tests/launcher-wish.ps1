# What the launcher's answers (scripts\launcher-wish.ps1) give the game: the lines written for "What matters more to you?" and
# "How did it run?" taken through a whole start.
#   pwsh -NoProfile -File scripts	ests\launcher-wish.ps1 [-Work <folder>] [-All]      (powershell 5.1 too)
# Nothing is started: a copy of play-foxhound.ps1 ends where its settings are whole, as in weak-cpu.ps1. Which PC and answer
# gives which lines, whose a value is and Undo are tried by launcher-gui.ps1 -SelfTest.
param([string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() } }
$root = Join-Path $Work ("launcher-wish-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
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
    . (Join-Path $scripts 'launcher-wish.ps1')
    function Test-SavedModeChoice { return $false }
    [void][IO.Directory]::CreateDirectory($root)

    # ---- A start that ends where its settings are whole (weak-cpu.ps1) ----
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
    $diff = {
        param($A, $B)
        $names = 'XIAOHU_UPSCALER_SCALE', 'VICTORY_DLSS_MODE', 'XIAOHU_FRAME_RATE', 'XIAOHU_HW_RT', 'XIAOHU_PERFORMANCE_PRESET', 'XIAOHU_CARD6_PROFILE', 'XIAOHU_TEXTURE_DETAIL', 'VICTORY_FRAMEGEN_X'
        @($names | Where-Object { "$($A[$_])" -cne "$($B[$_])" } | ForEach-Object { "$_ $($A[$_])>$($B[$_])" }) -join '; '
    }
    $pcOf = { param([string]$Card, [int64]$RamMB, [string]$Cpu, [int]$Threads)
        $n = $cards[$Card].Name
        ConvertTo-WishPc @{ GpuName = $n; CardMB = $cards[$Card].MB; RamMB = $RamMB; Cpu = @{ Name = $Cpu; Cores = 0; Threads = $Threads }; NoDlss = Test-CardWithoutDlss $n; AmdFsr4 = Test-AmdFsr4Card $n; IsGtx16 = Test-Gtx16Card $n; IsIntel = Test-IntelCard $n; NeedsHags = $true; Hags = 'on' } $(if ($RamMB -lt 20480) { '16' } else { '3' }) }
    $many = 'AMD Ryzen 7 9800X3D', 16; $few = 'AMD Ryzen 5 5500', 12
    foreach ($c in @(
            @('r4070', 32500, $many, 'fps', $true, 'XIAOHU_UPSCALER_SCALE 0.58>; XIAOHU_FRAME_RATE >60'), @('r4070', 32500, $many, 'balanced', $true, '')
            @('r4070', 32500, $many, 'picture', $true, 'XIAOHU_UPSCALER_SCALE 0.58>; VICTORY_DLSS_MODE performance>quality; XIAOHU_HW_RT >1'), @('r5060', 24400, $few, 'fps', $true, 'XIAOHU_UPSCALER_SCALE 0.58>; XIAOHU_FRAME_RATE >60; XIAOHU_HW_RT >0; XIAOHU_PERFORMANCE_PRESET >1')
            @('r5060', 16257, $few, 'fps', $true, 'XIAOHU_UPSCALER_SCALE 0.58>; XIAOHU_FRAME_RATE >60; XIAOHU_PERFORMANCE_PRESET >1; VICTORY_FRAMEGEN_X >2'), @('r5060', 16257, $many, 'balanced', $false, '')
            @('r3050', 16257, $few, 'fps', $false, 'XIAOHU_UPSCALER_SCALE 0.58>0.5; XIAOHU_PERFORMANCE_PRESET >1; XIAOHU_CARD6_PROFILE >1'), @('r3050', 32500, $many, 'balanced', $false, 'XIAOHU_UPSCALER_SCALE 0.58>0.5; XIAOHU_CARD6_PROFILE >1; VICTORY_FRAMEGEN_X 2>')
            @('r3050', 32500, $many, 'picture', $false, 'VICTORY_FRAMEGEN_X 2>'), @('amd', 32500, $many, 'fps', $true, 'XIAOHU_UPSCALER_SCALE 0.58>; XIAOHU_FRAME_RATE >60'))) {
        & $clear
        $plan = Get-WishPlan $c[3] (& $pcOf $c[0] $c[1] $c[2][0] $c[2][1]) (New-WishState @() @{})
        $lines = @($plan.Set.Keys | Where-Object { $_ -ne 'mode' } | ForEach-Object { "$($WishRows[$_].Key)=$($plan.Set[$_])" }) -join "`n"
        $plain = Invoke-Start $c[0] $plan.Mode; $with = Invoke-Start $c[0] $plan.Mode $lines
        $got = & $diff $plain.S $with.S
        Test-That (-not $plain.Why -and -not $with.Why -and $with.Fg -eq $c[4] -and $got -ceq $c[5]) "$($c[0]), $([int]($c[1] / 1024)) GB, $($c[2][1]) threads, $($c[3]): mode $($plan.Mode), frame generation $($with.Fg): '$got' for '$($c[5])' ($($with.Why))"
        # And said as it is: frame generation is named exactly where it runs.
        $said = (Get-WishSaid $plan 'en')[0]
        Test-That (($said -like '*pictures by frame generation*') -eq [bool]$with.Fg) "$($c[0]), $($c[3]): what is said of frame generation is so ($said)"
    }
    # The single changes after playing.
    foreach ($c in @(@('mode', '16', 'VICTORY_FRAMEGEN_X 2>'), @('scale', 'balanced', 'VICTORY_DLSS_MODE performance>balanced'), @('scale', 'ultraquality', 'VICTORY_DLSS_MODE performance>ultraquality'), @('texture', '1', 'XIAOHU_TEXTURE_DETAIL >1'), @('preset', '1', 'XIAOHU_PERFORMANCE_PRESET >1'), @('cap', '120', 'XIAOHU_FRAME_RATE >120'), @('rt', '0', 'XIAOHU_HW_RT >0'))) {
        $plain = Invoke-Start 'r4070' '3'
        $with = if ($c[0] -eq 'mode') { Invoke-Start 'r4070' $c[1] } else { Invoke-Start 'r4070' '3' "$($WishRows[$c[0]].Key)=$($c[1])" }
        $got = (& $diff $plain.S $with.S) -replace 'XIAOHU_UPSCALER_SCALE 0\.58>; ', ''
        Test-That (-not $with.Why -and $got -ceq $c[2]) "$($c[0]) to $($c[1]): '$got' for '$($c[2])' ($($with.Why))"
    }
    # ---- Get-WishStayOn: Ray Reconstruction and frame generation left on after choosing a preset ----
    $proIni = @{ wish = 'pro'; undo_about = 'wish'; mode = '2' }
    $eBoth = @(@{ Kind = 'setting'; Name = 'XIAOHU_REFL_RAYS_HIGH'; Value = '3' }, @{ Kind = 'setting'; Name = 'VICTORY_MENU_FRAMEGEN'; Value = '2' })
    $stBoth = Get-WishStayOn $proIni (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{}
    $lineBoth = Get-WishStayLine $stBoth 'en'
    Test-That ($stBoth -and $stBoth.Action -ceq 'both' -and $stBoth.FromClassic -and $lineBoth -like '*Ray Reconstruction*' -and $lineBoth -like '*frame generation*' -and $lineBoth -like '*Classic*') "pro preset flags Classic RR and FG staying on ($lineBoth)"
    $eSh = @(@{ Kind = 'setting'; Name = 'XIAOHU_DLSS_RR_SHADOWS'; Value = '1' })
    $stSh = Get-WishStayOn $proIni (New-WishState $eSh @{}) 'native' '2' 12010 $false @{}
    Test-That ($stSh -and $stSh.Action -ceq 'rr' -and $stSh.FromClassic) 'Classic dlss_rr_shadows=1 also flags RR in Native'
    $stModeFg = Get-WishStayOn @{ wish = 'pro'; undo_about = 'wish'; mode = '1' } (New-WishState @() @{}) 'native' '1' 16303 $false @{}
    Test-That ($stModeFg -and $stModeFg.Action -ceq 'fg' -and -not $stModeFg.FromClassic) 'Mode 1 on 16 GB flags mode FG without blaming Classic'
    $iniBal = @{ wish = 'balanced'; undo_about = 'wish'; mode = '3' }
    $stBal = Get-WishStayOn $iniBal (New-WishState @() @{}) 'native' '3' 12010 $false @{}
    $stBalOwn = Get-WishStayOn $iniBal (New-WishState @() @{}) 'native' '3' 12010 $false @{ frame_generation = '2x' }
    Test-That ($null -eq $stBal -and $stBalOwn -and $stBalOwn.Action -ceq 'fg') 'What the mode of another answer brings is not called left on, what the player chose is'
    $stOff = Get-WishStayOn $proIni (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{ ray_reconstruction = 'off'; frame_generation = 'off' }
    $stRad = Get-WishStayOn $proIni (New-WishState $eBoth @{}) 'native' '2' 16304 $true @{}
    $stNotWish = Get-WishStayOn @{ wish = 'pro'; undo_about = 'how'; mode = '2' } (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{}
    Test-That ($null -eq $stOff -and $null -eq $stRad -and $null -eq $stNotWish) 'Native off overrides, Radeon, and non-wish actions stay quiet'
    $stFirstClassic = Get-WishStayOn $proIni (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{} $true
    $stFirstChosenFg = Get-WishStayOn @{ wish = 'pro'; undo_about = 'wish'; mode = '2'; native_chose_fg = '1' } (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{} $true
    $stFirstChosenRr = Get-WishStayOn @{ wish = 'pro'; undo_about = 'wish'; mode = '2'; native_chose_rr = '1' } (New-WishState $eBoth @{}) 'native' '2' 12010 $false @{} $true
    $stFirstMode = Get-WishStayOn @{ wish = 'pro'; undo_about = 'wish'; mode = '1' } (New-WishState @() @{}) 'native' '1' 16303 $false @{} $true
    Test-That ($null -eq $stFirstClassic -and $stFirstChosenFg -and $stFirstChosenFg.Action -ceq 'fg' -and $stFirstChosenRr -and $stFirstChosenRr.Action -ceq 'rr' -and $stFirstMode -and $stFirstMode.Action -ceq 'fg' -and -not $stFirstMode.FromClassic) 'Native first start skips old Classic RR/FG, keeps launcher-chosen RR/FG for Native, and still reports Mode 1 FG'
} finally {
    & $clear
    foreach ($k in $kept.Keys) { Set-Item "Env:$k" $kept[$k] }
    $env:LOCALAPPDATA = $keptLocal
    foreach ($g in 'WeakCard', 'WeakOut', 'XiaohuOwnFrameGen', 'XiaohuOwnSize', 'XiaohuOwnChoices') { Remove-Variable $g -Scope Global -ErrorAction SilentlyContinue }
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}
Write-Host "launcher-wish: $($script:count - $script:fails) of $($script:count) ok"
exit $(if ($script:fails) { 1 } else { 0 })
