# The key of the shaders, asked of the real victory.exe as each part of the launcher asks for it, for a card of each kind and
# every mode: the status on This PC, the check at Play and what Prepare Shaders makes must all be the game's own key.
#   pwsh -NoProfile -File scripts\tests\shader-key.ps1 [-Exe <victory.exe>] [-Work <folder>] [-All]      (powershell 5.1 too)
# No game is started and no shader is made: the real start scripts run with a stand-in for victory.exe, as in the self test of
# launcher-gui.ps1 (Test-ShaderNameTable), and the environments they make are then given to `victory.exe shader-key`. Told a
# settings file, it answers as it does the launcher; told none, it goes by its environment alone, as the game does.
# The card is this PC's, posing: an RTX 50 by XIAOHU_HW_RT_FORCE_RTX50, a Radeon of today by "Faster on Radeon" on any Radeon
# (the processor's own will do). Without an Intel card its rows are asked of a Radeon with that row off: a card for which
# victory.exe fills in nothing. A maker without a stand-in here is left out, and said so.
param([string]$Exe = '', [string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Exe) { $Exe = Join-Path $tree 'target\release\victory.exe' }
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { Write-Host "FAIL no program to ask: $Exe (-Exe names another)"; exit 1 }
$Exe = (Resolve-Path -LiteralPath $Exe).ProviderPath
# A settings file beside the program would be read in place of none.
$near = Split-Path $Exe -Parent
foreach ($d in $near, (Split-Path $near -Parent)) {
    if (Test-Path -LiteralPath (Join-Path $d 'victory-settings.txt')) { Write-Host "FAIL $d has a victory-settings.txt: this test needs a program without one"; exit 1 }
}
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() } }
$root = Join-Path $Work ("shader-key-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}

# The parts of launcher-gui.ps1 the table needs, without its window.
. (Join-Path $scripts 'launch-checks.ps1')
$gui = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts 'launcher-gui.ps1'), [ref]$null, [ref]$null).EndBlock.Statements
foreach ($n in '$SettingsName', '$IniName', '$Modes', '$ModeIds', 'Read-LauncherIni', 'Test-SavedModeChoice', 'Get-RecommendedMode', 'Test-ShaderNameTable') {
    $s = $gui | Where-Object {
        ($_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -eq $n) -or
        ($_ -is [Management.Automation.Language.AssignmentStatementAst] -and $_.Left.Extent.Text -eq $n)
    } | Select-Object -First 1
    if (-not $s) { throw "launcher-gui.ps1 has no $n" }
    . ([scriptblock]::Create($s.Extent.Text))
}

$cards = @(
    @{ Card = 'NVIDIA GeForce RTX 4060'; MB = 8188; By = 'NVIDIA' }, @{ Card = 'NVIDIA GeForce RTX 4070'; MB = 12282; By = 'NVIDIA' }, @{ Card = 'NVIDIA GeForce RTX 4080'; MB = 16376; By = 'NVIDIA' }
    @{ Card = 'NVIDIA GeForce RTX 5060'; MB = 8151; By = 'NVIDIA' }, @{ Card = 'NVIDIA GeForce RTX 5070'; MB = 12227; By = 'NVIDIA' }, @{ Card = 'NVIDIA GeForce RTX 5080'; MB = 16303; By = 'NVIDIA' }
    @{ Card = 'AMD Radeon RX 7600'; MB = 8176; By = 'AMD' }, @{ Card = 'AMD Radeon RX 7700 XT'; MB = 12272; By = 'AMD' }, @{ Card = 'AMD Radeon RX 9070 XT'; MB = 16304; By = 'AMD' }
    @{ Card = 'Intel(R) Arc(TM) B580 Graphics'; MB = 12216; By = 'Intel' })
$rows = @(foreach ($c in $cards) {
        foreach ($m in $ModeIds) { @{ Card = $c.Card; MB = $c.MB; By = $c.By; Ram = 32600; What = "mode $m"; Launcher = "mode=$m`r`nmode_chosen=1"; Want = '*' } }
        # What F1 writes down, and a PC with 16 GB that has chosen nothing.
        @{ Card = $c.Card; MB = $c.MB; By = $c.By; Ram = 65077; What = 'mode 6 with choices of F1'; Launcher = "mode=6`r`nmode_chosen=1"; Want = '*'
            File = "VICTORY_UPSCALER=dlss`r`nVICTORY_PC_FSR=`r`nVICTORY_MENU_DLSS=quality`r`nVICTORY_MENU_RES=1440`r`nVICTORY_MENU_FRAMEGEN=2`r`nVICTORY_REFLEX=boost" }
        @{ Card = $c.Card; MB = $c.MB; By = $c.By; Ram = 16282; What = 'nothing chosen, 16 GB of RAM'; Want = '*' }
    })
# A switch that is filled in for the card, turned off by the player: it must stay off for all of them.
$rows += @{ Card = $cards[1].Card; MB = 12282; By = 'NVIDIA'; Ram = 32600; What = 'the dense user data off'; File = 'XIAOHU_USER_DATA_DENSE=0'; Want = '*' }
$rows += @{ Card = $cards[7].Card; MB = 12272; By = 'AMD'; Ram = 32600; What = 'Faster on Radeon off'; File = 'XIAOHU_RADEON_FAST=0'; Want = '*' }

$here = @{}
foreach ($v in @(Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name)" })) {
    $by = if ($v -match 'NVIDIA') { 'NVIDIA' } elseif (Test-AmdCard $v) { 'AMD' } elseif (Test-IntelCard $v) { 'Intel' } else { '' }
    if ($by -and -not $here[$by]) { $here[$by] = $v }
}
# What makes this PC's card stand for the row's. $null: there is none that can.
function Get-Pose($Row) {
    if ($Row.By -eq 'NVIDIA' -and $here.NVIDIA) {
        $p = @{ XIAOHU_ADAPTER = $here.NVIDIA }
        if (Test-RtOnByItself $Row.Card) { $p.XIAOHU_HW_RT_FORCE_RTX50 = '1' }
        return $p
    }
    if ($Row.By -eq 'Intel' -and $here.Intel) { return @{ XIAOHU_ADAPTER = $here.Intel } }
    if ($Row.By -ne 'NVIDIA' -and $here.AMD) {
        $p = @{ XIAOHU_ADAPTER = $here.AMD }
        if ("$($Row.File)" -notmatch 'RADEON_FAST') { $p.XIAOHU_RADEON_FAST = $(if ($Row.By -eq 'AMD' -and (Test-RadeonFastByItself $Row.Card)) { '1' } else { '0' }) }
        return $p
    }
    return $null
}

# Starts `victory.exe shader-key` with the switches of $From and of nothing else.
function Start-Asking([hashtable]$From, [hashtable]$Pose, [string]$File) {
    $psi = [Diagnostics.ProcessStartInfo]::new($Exe, $(if ($File) { "shader-key --settings `"$File`"" } else { 'shader-key' }))
    $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
    $psi.WorkingDirectory = Join-Path $root 'empty'
    $ev = $psi.EnvironmentVariables
    foreach ($k in @($ev.Keys)) { if ($k -match '^(?:XIAOHU|VICTORY)_') { [void]$ev.Remove($k) } }
    foreach ($k in $From.Keys) { if ($k -match '^(?:XIAOHU|VICTORY)_') { $ev[$k] = "$($From[$k])" } }
    # The file that is meant is the one of this row, or none.
    foreach ($k in 'VICTORY_MENU_FILE', 'VICTORY_SETTINGS_FILE', 'XIAOHU_SETTINGS_FILE') { [void]$ev.Remove($k) }
    foreach ($k in 'LOCALAPPDATA', 'TEMP', 'TMP') { $ev[$k] = Join-Path $root 'local' }
    foreach ($k in $Pose.Keys) { $ev[$k] = $Pose[$k] }
    $p = [Diagnostics.Process]::Start($psi)
    return @{ P = $p; Out = $p.StandardOutput.ReadToEndAsync(); Err = $p.StandardError.ReadToEndAsync() }
}
function Receive-Key($Asked) {
    if (-not $Asked.P.WaitForExit(60000)) { try { $Asked.P.Kill() } catch { }; return '' }
    return "$(@($Asked.Out.Result -split '\r?\n' | Where-Object { $_ -cmatch '^[0-9a-f]{64}$' })[0])"
}

try {
    foreach ($d in 'empty', 'local') { [void][IO.Directory]::CreateDirectory((Join-Path $root $d)) }
    $rows = @($rows | Where-Object { $r = $_; $r.Pose = Get-Pose $r; $null -ne $r.Pose })
    foreach ($by in 'NVIDIA', 'AMD', 'Intel') { if (-not @($rows | Where-Object { $_.By -eq $by }).Count) { Write-Host "left out: no card here can stand for one of $by" } }
    Test-That ($rows.Count -gt 0) 'this PC has a card to ask about'
    $table = New-Object System.Collections.ArrayList
    foreach ($w in @(Test-ShaderNameTable $root $table $rows)) { Test-That $false $w }
    $seen = @{}
    for ($i = 0; $i -lt $rows.Count; $i++) {
        $r = $rows[$i]
        $of = @{}; foreach ($t in $table) { if ([object]::ReferenceEquals($t.Row, $r)) { $of[$t.Way] = $t.Env } }
        $file = Join-Path $root "settings-$i.txt"
        [IO.File]::WriteAllText($file, "$($r.File)`r`n")
        if (-not $of['game'] -or -not $of['window']) { continue }   # said above
        $asked = [ordered]@{
            'Play' = Start-Asking $of['game'] $r.Pose ''
            'the status on This PC' = Start-Asking $of['window'] $r.Pose $file
            'the check at Play' = Start-Asking $of['game'] $r.Pose $file
            'Prepare Shaders in the window' = Start-Asking $of['window'] $r.Pose ''
        }
        foreach ($way in 'PREPARE-SHADERS.cmd', 'PLAY_FRAMEGEN.cmd preload') { if ($of[$way]) { $asked[$way] = Start-Asking $of[$way] $r.Pose '' } }
        $key = @{}; foreach ($way in $asked.Keys) { $key[$way] = Receive-Key $asked[$way] }
        $play = $key['Play']
        if ($play) { $seen[$play] = $true }
        foreach ($way in $asked.Keys) {
            if ($way -eq 'Play') { Test-That $play "$($r.Card), $($r.What): Play has a key"; continue }
            Test-That ($key[$way] -and $key[$way] -ceq $play) "$($r.Card), $($r.What): $way '$("$($key[$way])".PadRight(8).Substring(0, 8))', Play '$("$play".PadRight(8).Substring(0, 8))'"
        }
    }
    Test-That ($seen.Count -ge 2) "the rows have keys of their own ($($seen.Count) different ones)"
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "$($script:count - $script:fails) of $($script:count) right ($($rows.Count) starts of each kind; PowerShell $($PSVersionTable.PSVersion))"
if ($script:fails) { exit 1 }
exit 0
