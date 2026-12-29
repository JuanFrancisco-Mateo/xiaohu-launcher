# Frame generation in the 16 GB RAM profile (XIAOHU_RAM16_FG), through the real start script, for a card of each kind:
#   pwsh -NoProfile -File scripts\tests\ram16-framegen.ps1 [-Work <folder>] [-Before <play-foxhound.ps1 of before>]
# (powershell 5.1 too; about a minute). Nothing is started: a copy of play-foxhound.ps1 ends where its settings are whole, as
# in saved-choices.ps1. Without the switch a fresh start must end without frame generation whatever was saved, and with
# -Before every setting must be the one that script makes.
param([string]$Work = '', [string]$Before = '')
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { $env:TEMP } }
$root = Join-Path $Work ("ram16-framegen-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$fsr = Join-Path $root 'amd-sdk\FidelityFX\bin'; $nv = Join-Path $root 'nvidia-sdk\Streamline\bin\x64'
Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "Env:$($_.Name)" }
foreach ($p in (Join-Path $root 'scripts'), $fsr, $nv, (Join-Path $root 'home')) { [void][IO.Directory]::CreateDirectory($p) }
$env:VICTORY_HOME = Join-Path $root 'home'
foreach ($f in 'amd_fidelityfx_loader_dx12.dll', 'amd_fidelityfx_framegeneration_dx12.dll', 'amd_fidelityfx_upscaler_dx12.dll') { [IO.File]::WriteAllText((Join-Path $fsr $f), 'x') }
$checksText = [IO.File]::ReadAllText((Join-Path $scripts 'launch-checks.ps1'))
$stubs = @"

function Get-SelectedCard([string]`$Named = '') { return [pscustomobject]@{ Name = `$global:Ram16Card.Name; DedicatedMB = [int64]`$global:Ram16Card.MB; DriverVersion = ''; IsIntegrated = `$false } }
function Initialize-FsrFiles { }
function Test-StablePathEnabled { return `$false }
function Get-LaunchReadings { throw 'not read here' }
"@
[IO.File]::WriteAllText((Join-Path $root 'scripts\launch-checks.ps1'), $checksText + $stubs)
function Get-Cut([string]$From, [string]$Name) {
    $t = [IO.File]::ReadAllText($From).Replace("`r`n", "`n")
    $a = $t.IndexOf("& (Join-Path `$PSScriptRoot 'cpu-check.ps1')"); $b = $t.IndexOf('# Auto-wire Xiaohu (XIAOHU_*) paths'); $c = $t.IndexOf('# Compute Xiaohu CLI budgets')
    if ($a -lt 0 -or $b -lt $a -or $c -lt $b) { throw "$From no longer has the three places this test cuts it at" }
    $t = $t.Substring(0, $a) + "`$exeParentDir = 'X:\game'`n" + $t.Substring($b, $c - $b) + "`n`$global:Ram16Out = @{ S = `$settings; Fg = [bool]`$fgOn; SeriesS = (`$console -eq 'series-s') }`nreturn`n"
    $t = $t.Replace('(Get-CimInstance Win32_ComputerSystem -OperationTimeoutSec 3 -ErrorAction Stop).TotalPhysicalMemory', '17042505728')
    $to = Join-Path $root "scripts\$Name"
    [IO.File]::WriteAllText($to, $t)
    return $to
}
$play = Get-Cut (Join-Path $scripts 'play-foxhound.ps1') 'play-foxhound.ps1'
$old = if ($Before) { Get-Cut $Before 'play-before.ps1' } else { '' }
$file = Join-Path $root 'victory-settings.txt'
function Invoke-Start([string]$Script, [string[]]$Lines, [hashtable]$Opts, [bool]$Restart, [hashtable]$Window) {
    [IO.File]::WriteAllText($file, ($Lines -join "`r`n") + "`r`n")
    Get-ChildItem Env:XIAOHU_*, Env:VICTORY_* -ErrorAction SilentlyContinue | Where-Object { $_.Name -ne 'VICTORY_HOME' } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
    $global:XiaohuOwnChoices = $null; $global:XiaohuOwnFrameGen = $null; $global:XiaohuOwnSize = $null
    if ($Restart) { $env:VICTORY_MENU_RESTART = '1' }
    foreach ($k in $Window.Keys) { Set-Item "Env:$k" $Window[$k] }
    $global:Ram16Out = $null
    & $Script -Exe 'X:\game\g.exe' @Opts *> $null
    if (-not $global:Ram16Out) { throw 'the script ended early' }
    return $global:Ram16Out
}
$fails = 0
function Show([bool]$Ok, [string]$What) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What"; if (-not $Ok) { $script:fails++ } }

# 1. The rule itself.
. ([scriptblock]::Create($checksText))
$words = @(@('', ''), @('0', ''), @('off', ''), @('no', ''), @('nonsense', ''), @(' "On" ', 'auto'), @('1', 'auto'), @('AUTO', 'auto'), @('saved', 'saved'), @('Keep', 'saved')) |
    Where-Object { (Get-Ram16FrameGen $_[0]) -cne $_[1] } | ForEach-Object { "'$($_[0])' gave '$(Get-Ram16FrameGen $_[0])'" }
Show (@($words).Count -eq 0) "XIAOHU_RAM16_FG is off unless asked for $(@($words) -join '; ')"
$byCard = @(
    @('NVIDIA GeForce RTX 4060', 8188, 'auto', 'on', $true), @('NVIDIA GeForce RTX 4060', 8188, 'auto', 'default', $true), @('NVIDIA GeForce RTX 4060', 8188, 'auto', 'off', $false),
    @('NVIDIA GeForce RTX 4060', 8188, 'fsr', 'off', $true), @('NVIDIA GeForce RTX 5060 Laptop GPU', 8151, 'auto', 'on', $true), @('NVIDIA GeForce RTX 3070', 8192, 'auto', 'off', $true),
    @('NVIDIA GeForce RTX 3050 6GB Laptop GPU', 6144, 'auto', 'on', $false), @('NVIDIA GeForce GTX 1660 Ti', 6144, 'auto', 'on', $false), @('NVIDIA GeForce GTX 1080 Ti', 11264, 'auto', 'on', $false),
    @('AMD Radeon RX 7600', 8176, 'auto', 'off', $true), @('AMD Radeon RX 5700 XT', 8176, 'auto', 'on', $false), @('Intel(R) Arc(TM) B580 Graphics', 12288, 'auto', 'default', $true),
    @('', 8192, 'auto', 'on', $false), @('NVIDIA GeForce RTX 4060', 0, 'auto', 'on', $false)
) | Where-Object { (Test-Ram16FrameGenCard $_[0] $_[1] $_[2] $_[3]) -ne $_[4] } | ForEach-Object { "$($_[0]) $($_[1]) MB, $($_[2]), scheduling $($_[3])" }
Show (@($byCard).Count -eq 0) "it comes on by itself on cards of 8 GB and more that can make frames $(@($byCard) -join '; ')"

# 2. Through the start script. As the launcher's mode 16 gives the options; -FrameGen where Test-Ram16FrameGenCard says so.
$plain = @{ SeriesS = $true; Res = '1080'; Dlss = 'balanced'; RenderScale = '0.58'; Ram16 = $true; More = @{ VICTORY_LAUNCHER_MODE = '16gb' } }
$given = $plain.Clone(); $given.FrameGen = $true; $given.FrameGenX = 2
$three = @{ SeriesS = $true; Res = '1080'; Dlss = 'balanced'; RenderScale = '0.58'; FrameGen = $true; More = @{ VICTORY_LAUNCHER_MODE = '3' } }
$cards = @(
    @{ Name = 'NVIDIA GeForce RTX 4060'; MB = 8188; Dlss = $true }, @{ Name = 'NVIDIA GeForce RTX 5070'; MB = 12227; Dlss = $true },
    @{ Name = 'NVIDIA GeForce RTX 3070'; MB = 8192; Dlss = $true }, @{ Name = 'AMD Radeon RX 7600'; MB = 8176 }, @{ Name = 'Intel(R) Arc(TM) B580 Graphics'; MB = 12288 })
# The switch, what F1 saved, the options, whether F1 restarts it, the window's own environment, and whether frames are made.
$cases = @(
    @('', '', $plain, $false, @{}, $false), @('', '2', $plain, $false, @{}, $false), @('0', '2', $plain, $false, @{}, $false), @('', '2', $plain, $true, @{}, $true), @('', '0', $plain, $true, @{}, $false),
    @('1', '', $given, $false, @{}, $true), @('1', '', $plain, $false, @{}, $false), @('1', '2', $plain, $false, @{}, $true), @('1', '0', $given, $false, @{}, $false), @('1', '0', $given, $true, @{}, $false),
    @('1', '', $given, $true, @{}, $true), @('saved', '', $given, $false, @{}, $false), @('saved', '2', $plain, $false, @{}, $true), @('saved', '0', $plain, $false, @{}, $false),
    @('', '2', $plain, $false, @{ XIAOHU_RAM16_FG = '1' }, $true), @('0', '2', $plain, $false, @{ XIAOHU_RAM16_FG = '1' }, $false), @('1', '2', $plain, $false, @{ XIAOHU_FRAME_GENERATION = 'off' }, $false))
foreach ($card in $cards) {
    $global:Ram16Card = $card
    foreach ($f in 'nvngx_dlss.dll', 'nvngx_dlssg.dll', 'sl.interposer.dll') { $p = Join-Path $nv $f; if ($card.Dlss) { [IO.File]::WriteAllText($p, 'x') } elseif ([IO.File]::Exists($p)) { [IO.File]::Delete($p) } }
    $bad = New-Object System.Collections.ArrayList
    foreach ($c in $cases) {
        $lines = @(); if ($c[0]) { $lines += "XIAOHU_RAM16_FG=$($c[0])" }; if ($c[1]) { $lines += "VICTORY_MENU_FRAMEGEN=$($c[1])" }
        $case = "$(if ($c[2].FrameGen) { 'given ' })$(if ($c[3]) { 'restart ' })$($lines -join ' ')$(foreach ($k in $c[4].Keys) { " window $k=$($c[4][$k])" })"
        try { $o = Invoke-Start $play $lines $c[2] $c[3] $c[4] } catch { [void]$bad.Add("$case -> $_"); continue }
        if ($o.Fg -ne $c[5]) { [void]$bad.Add("$case -> frame generation $($o.Fg)") }
        if (-not $o.SeriesS) { [void]$bad.Add("$case -> not Series S") }
        # Ray tracing stays off where nobody chose it, at every fresh start with this profile.
        if (-not $c[3] -and "$($o.S.XIAOHU_HW_RT_DEFAULT)" -ne '0') { [void]$bad.Add("$case -> XIAOHU_HW_RT_DEFAULT '$($o.S.XIAOHU_HW_RT_DEFAULT)'") }
    }
    # After an update to a new folder: what was chosen in F1 stands in the game's settings.ini alone.
    $ini = Join-Path $root 'settings.ini'
    foreach ($c in @('', '2x', $plain, $false), @('1', '2x', $plain, $true), @('saved', '2x', $plain, $true), @('1', 'off', $given, $false), @('saved', 'off', $plain, $false)) {
        [IO.File]::WriteAllText($ini, "frame_generation = $($c[1])`n")
        $o = Invoke-Start $play @("XIAOHU_RAM16_FG=$($c[0])") $c[2] $false @{ XIAOHU_SETTINGS_INI = $ini }
        if ($o.Fg -ne $c[3]) { [void]$bad.Add("settings.ini $($c[1]), switch '$($c[0])' -> frame generation $($o.Fg)") }
    }
    # The profile by its line, in mode 3: off as until now, and with the switch what the mode has.
    foreach ($c in @('', $false), @('1', $true), @('saved', $false)) {
        $o = Invoke-Start $play @('VICTORY_RAM16_PROFILE=1', "XIAOHU_RAM16_FG=$($c[0])") $three $false @{}
        if ($o.Fg -ne $c[1]) { [void]$bad.Add("mode 3 with the profile's line, switch '$($c[0])' -> frame generation $($o.Fg)") }
    }
    # What was saved beside the profile. The older line, which the launcher's preset writes, leaves frame generation and the
    # console as they were saved. The row "16 GB RAM profile" (it writes the other name and empties this one) is like PLAY_16GB.
    # And the row "Console" goes over the mode, over the older line of the console and over the profile. (Intel cards always
    # play as Series S.)
    $x = 'VICTORY_MENU_CONSOLE=series-x'; $fg2 = 'VICTORY_MENU_FRAMEGEN=2'; $old16 = 'VICTORY_RAM16_PROFILE=1'; $row16 = 'VICTORY_RAM16_PROFILE=', 'XIAOHU_RAM16_PROFILE=1'
    $noFg = $three.Clone(); $noFg.Remove('FrameGen')
    $beside = @(
        @(@($old16, $fg2), $noFg, $true, $true), @(@($old16, $x), $noFg, $false, $false), @(@($old16, $fg2, $x), $noFg, $true, $false),
        @(($row16 + $fg2), $noFg, $false, $true), @(($row16 + $x), $noFg, $false, $true), @(($row16 + $fg2 + $x), $noFg, $false, $true), @($row16, $three, $false, $true),
        @(@('XIAOHU_RAM16_PROFILE=', 'VICTORY_RAM16_PROFILE='), $three, $true, $true), @(@('XIAOHU_RAM16_PROFILE=0', $old16), $three, $true, $true),
        @(@('XIAOHU_CONSOLE=series-x'), $noFg, $false, $false), @(@('XIAOHU_CONSOLE=', 'VICTORY_MENU_CONSOLE='), $noFg, $false, $true),
        @(@('XIAOHU_CONSOLE=series-s', $x), $noFg, $false, $true), @(($row16 + 'XIAOHU_CONSOLE=series-x'), $noFg, $false, $false))
    foreach ($c in $beside) {
        try { $o = Invoke-Start $play $c[0] $c[1] $false @{} } catch { [void]$bad.Add("$($c[0] -join ' ') -> $_"); continue }
        if ($o.Fg -ne $c[2] -or $o.SeriesS -ne ($c[3] -or $card.Name -match 'Intel')) { [void]$bad.Add("$($c[0] -join ' ') -> frame generation $($o.Fg), Series S $($o.SeriesS)") }
    }
    # The old line's 1 is still in the window when F1 starts the game again. Back to the default, both lines are empty: the profile is
    # off then, at that restart as at a fresh start. Without a line in the file the window's word counts, as ever.
    $left = @{ VICTORY_RAM16_PROFILE = '1' }; $empty = 'XIAOHU_RAM16_PROFILE=', 'VICTORY_RAM16_PROFILE='
    $window = @(@($empty, $true, $true), @($empty, $false, $true), @(@('XIAOHU_RAM16_PROFILE=0', 'VICTORY_RAM16_PROFILE='), $true, $true), @(@('VICTORY_RAM16_PROFILE='), $true, $true), @(@(), $false, $false))
    foreach ($c in $window) {
        $o = Invoke-Start $play $c[0] $three $c[1] $left
        if ($o.Fg -ne $c[2]) { [void]$bad.Add("$(if ($c[0].Count) { $c[0] -join ' ' } else { 'no line' }), restart $($c[1]), window VICTORY_RAM16_PROFILE=1 -> frame generation $($o.Fg)") }
    }
    Show ($bad.Count -eq 0) "$($card.Name): $($cases.Count + 8 + $beside.Count + $window.Count) starts$(if ($bad.Count) { ': ' + ($bad -join '; ') })"
    if ($old) {
        $not = New-Object System.Collections.ArrayList; $n = 0
        foreach ($opts in $plain, $given, $three) { foreach ($line in 'VICTORY_MENU_FRAMEGEN=', 'VICTORY_MENU_FRAMEGEN=0', 'VICTORY_MENU_FRAMEGEN=2', 'VICTORY_MENU_FRAMEGEN=4', 'XIAOHU_FRAME_GENERATION=2x', 'VICTORY_RAM16_PROFILE=1', 'XIAOHU_CARD6_PROFILE=1',
                'VICTORY_MENU_CONSOLE=series-x', 'VICTORY_MENU_CONSOLE=series-s', "VICTORY_RAM16_PROFILE=1`r`nVICTORY_MENU_FRAMEGEN=2", "VICTORY_RAM16_PROFILE=1`r`nVICTORY_MENU_CONSOLE=series-x",
                "VICTORY_RAM16_PROFILE=1`r`nVICTORY_MENU_FRAMEGEN=2`r`nVICTORY_MENU_CONSOLE=series-x") { foreach ($restart in $false, $true) {
            $was = Invoke-Start $old @($line) $opts $restart @{}; $is = Invoke-Start $play @($line) $opts $restart @{}; $n++
            # (VICTORY_MENU_PLAY is the script's own path.)
            $other = @(@($was.S.Keys) + @($is.S.Keys) | Sort-Object -Unique | Where-Object { $_ -ne 'VICTORY_MENU_PLAY' -and "$($was.S[$_])" -cne "$($is.S[$_])" })
            if ($other.Count -or $was.Fg -ne $is.Fg -or $was.SeriesS -ne $is.SeriesS) { [void]$not.Add("$line, restart ${restart}: $($other -join ' ')") }
        } } }
        Show ($not.Count -eq 0) "$($card.Name): without the switch all settings of $n starts are those of before$(if ($not.Count) { ', but ' + ($not -join '; ') })"
    }
}
Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
if ($fails) { Write-Host "$fails FAILED"; exit 1 }
Write-Host 'frame generation in the 16 GB profile: all ok'
exit 0
