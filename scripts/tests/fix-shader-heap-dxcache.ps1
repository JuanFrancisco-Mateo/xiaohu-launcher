# Test of XIAOHU_NV_DXCACHE_DIR=auto in scripts\fix-nvidia-shader-heap.ps1: the Administrator step, which can run as another
# Windows user, names the folder of the user who plays.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\fix-shader-heap-dxcache.ps1 [-Work <folder>]
# (pwsh too). Asks for no rights and changes no driver profile: Start-Process and victory.exe are stand-ins that write down
# what they were given.
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
if (-not $Work) { $Work = $env:TEMP }
$root = Join-Path $Work ("heap [fix] player's test {0}" -f $PID)
$fails = 0
function Check([bool]$ok, [string]$what) { if ($ok) { Write-Host "ok   $what" } else { Write-Host "FAIL $what"; $script:fails++ } }
$names = 'XIAOHU_HOME', 'VICTORY_HOME', 'XIAOHU_CACHE_DIR', 'VICTORY_CACHE_DIR', 'XIAOHU_CACHE_ON_GAME_VOLUME', 'VICTORY_CACHE_ON_GAME_VOLUME', 'VICTORY_CONFIG', 'LOCALAPPDATA'
$before = @{}; foreach ($n in $names) { $before[$n] = [Environment]::GetEnvironmentVariable($n) }
try {
    foreach ($n in $names) { [Environment]::SetEnvironmentVariable($n, $null) }
    [void][IO.Directory]::CreateDirectory("$root\scripts")
    [IO.File]::Copy("$scripts\fix-nvidia-shader-heap.ps1", "$root\scripts\fix-nvidia-shader-heap.ps1")
    [IO.File]::WriteAllText("$root\fake.ps1", '[IO.File]::AppendAllText((Join-Path $PSScriptRoot "calls"), ($args -join "|") + "`n"); $global:LASTEXITCODE = 0')
    [IO.File]::WriteAllText("$root\scripts\launch-checks.ps1", [IO.File]::ReadAllText("$scripts\launch-checks.ps1") + @'

function Test-IsAdministrator { $global:HeapTestAdmin }
function Read-Host { param($Prompt) $global:HeapTestQuestions++; "$global:HeapTestAnswer" }
function Start-Process { param($FilePath, $Verb, [switch]$Wait, [switch]$PassThru, $ArgumentList) $global:HeapTestAsked = @($ArgumentList); @{ ExitCode = 0 } }
'@)
    $fix = "$root\scripts\fix-nvidia-shader-heap.ps1"
    # What nv-profile is told in the Administrator step, asked for by one user and run by another.
    function Get-Told([string[]]$Lines) {
        [IO.File]::WriteAllText("$root\victory-settings.txt", ($Lines -join "`r`n") + "`r`n")
        if ([IO.File]::Exists("$root\calls")) { [IO.File]::Delete("$root\calls") }
        $env:LOCALAPPDATA = "$root\player"; $global:HeapTestAdmin = $false; $global:HeapTestAsked = @()
        & $fix -MB 2048 -Exe "$root\fake.ps1" -NoPause 6> $null
        $given = @{ MB = 2048; Exe = "$root\fake.ps1"; NoPause = $true }
        $i = [array]::IndexOf($global:HeapTestAsked, '-DxCacheDir')
        if ($i -ge 0) { $given.DxCacheDir = $global:HeapTestAsked[$i + 1].Trim('"') }
        $env:LOCALAPPDATA = "$root\admin"; $global:HeapTestAdmin = $true
        & $fix @given 6> $null
        return @([IO.File]::ReadAllLines("$root\calls") | Where-Object { $_ -match '--mb' })[0]
    }
    $told = Get-Told @('XIAOHU_NV_DXCACHE_DIR=auto', 'XIAOHU_NV_DXCACHE_MB=16384')
    Check ($told -ieq "nv-profile|--mb|2048|--dxcache-dir|$root\player\victory\cache\nv-dxcache|--dxcache-mb|16384") "auto: the player's folder ($told)"
    Check (-not [IO.Directory]::Exists("$root\admin")) 'nothing is made in the Administrator''s folder'
    $told = Get-Told @('XIAOHU_NV_DXCACHE_DIR=auto', "XIAOHU_CACHE_DIR=$root\my cache")
    Check ($told -ieq "nv-profile|--mb|2048|--dxcache-dir|$root\my cache\nv-dxcache") "auto with a cache folder of the player's own ($told)"
    $told = Get-Told @('XIAOHU_NV_DXCACHE_DIR=D:\NvCache')
    Check ($told -ieq 'nv-profile|--mb|2048|--dxcache-dir|D:\NvCache') 'a folder by name: as before'
    $told = Get-Told @('')
    Check ($told -ieq 'nv-profile|--mb|2048') 'no line: as before'
    # The second engine: a double-click, which names nothing, sets its program too wherever it is in the folder.
    [IO.File]::Copy("$scripts\launcher-native.ps1", "$root\scripts\launcher-native.ps1")
    [IO.File]::WriteAllText("$root\fake.ps1", @'
$at = $PSScriptRoot; [IO.File]::AppendAllText("$at\calls", ($args -join "|") + "`n"); $global:LASTEXITCODE = 0
$state = @([IO.File]::ReadAllText("$at\state").Trim() -split ' ')
if ($state[0] -eq 'none') { $global:LASTEXITCODE = 1; return }
if ($args -contains '--mb') { if ($args -contains 'nxiaohu.exe') { if ($state[1] -eq 'deaf') { $global:LASTEXITCODE = 1 } else { [IO.File]::WriteAllText("$at\state", "2048 $($state[1])") } }; return }
'victory.exe: profile "Xiaohu (shader heap)", matched application "victory.exe" (lookup "victory.exe"), shader heap 2048 MiB (0x80000000), dxcache dir not set (driver default), dxcache cap not set'
if ($args -contains 'nxiaohu.exe') {
    if ($state[1] -eq 'foreign') { 'nxiaohu.exe: profile "Some Game", matched application "nxiaohu.exe" (lookup "nxiaohu.exe"), shader heap not set (the driver''s 512 MiB), dxcache dir not set' }
    elseif ($state[0] -eq '2048') { 'nxiaohu.exe: profile "Xiaohu (shader heap)", matched application "nxiaohu.exe" (lookup "nxiaohu.exe"), shader heap 2048 MiB (0x80000000), dxcache dir not set' }
    else { 'nxiaohu.exe: in no profile, shader heap not set (the driver''s 512 MiB), dxcache dir not set (driver default); lookup "nxiaohu.exe"' }
}
'@)
    function Get-Set([string]$State, [bool]$There, [hashtable]$More = @{}) {
        [IO.File]::WriteAllText("$root\state", $State); [IO.File]::Delete("$root\calls"); $exe = "$root\target\native\xiaohu-native.exe"
        if ($There) { [void][IO.Directory]::CreateDirectory((Split-Path $exe)); [IO.File]::WriteAllText($exe, 'x') } elseif ([IO.File]::Exists($exe)) { [IO.File]::Delete($exe) }
        $global:HeapTestAdmin = $true
        & $fix -MB 2048 -Exe "$root\fake.ps1" -NoPause @More 6> $null
        "$LASTEXITCODE $([IO.File]::ReadAllText("$root\state").Trim()) $(@([IO.File]::ReadAllLines("$root\calls") | Where-Object { $_ -match '--mb.*nxiaohu' }).Count) $(@([IO.File]::ReadAllLines("$root\calls") | Where-Object { $_ -match 'allow' }).Count)"
    }
    $said = Get-Set '512 none' $true; Check ($said -ceq '0 2048 none 1 0') "a double-click sets both engines ($said)"
    $said = Get-Set '2048 none' $true; Check ($said -ceq '0 2048 none 0 0') "what has its room is left alone ($said)"
    $said = Get-Set 'none none' $true; Check ($said -ceq '1 none none 0 0') "without an NVIDIA driver it ends as before, and nothing is asked for Native ($said)"
    $said = Get-Set '512 none' $false; Check ($said -ceq '0 512 none 0 0') "without Native in the folder nothing is said or set for it ($said)"
    $said = Get-Set '512 foreign' $true; Check ($said -ceq '0 512 foreign 0 0') "another program's entry is not touched, and Classic's part counts as done ($said)"
    $said = Get-Set '512 foreign' $true @{ Native = $true }; Check ($said -ceq '4 512 foreign 0 0') "before a start of Native that is told ($said)"
    $said = Get-Set '512 deaf' $true @{ Native = $true }; Check ($said -ceq '4 512 deaf 1 0') "a driver that does not take it: told, not called done ($said)"

    # As the real driver and the real program are (nvprofile.rs, install_with): one call writes for victory.exe, xiaohu.exe and what --exe
    # names, or for none of them; NVIDIA itself has victory.exe under "The Culling". state: "name|entry|the name it has it by", then "entry=MB".
    [IO.File]::WriteAllText("$root\fake.ps1", @'
$at = $PSScriptRoot; [IO.File]::AppendAllText("$at\calls", ($args -join "|") + "`n"); $global:LASTEXITCODE = 0
$apps = @{}; $has = @{}
foreach ($l in [IO.File]::ReadAllLines("$at\state")) { if ($l -match '^([^|]+)\|([^|]+)\|(.+)$') { $apps[$Matches[1]] = @($Matches[2], $Matches[3]) } elseif ($l -match '^(.+)=(\d+)$') { $has[$Matches[1]] = $Matches[2] } }
$extra = @(); for ($i = 0; $i -lt $args.Count; $i++) { if ($args[$i] -eq '--exe') { $extra += $args[$i + 1] } }
$mine = 'Xiaohu (shader heap)'
if ($args -contains '--mb') {
    $mb = $args[[array]::IndexOf($args, '--mb') + 1]; $names = @('xiaohu.exe', 'victory.exe') + @($extra | Where-Object { $_ -notin 'xiaohu.exe', 'victory.exe' })
    foreach ($n in $names) { if ($apps[$n] -and $apps[$n][0] -ne $mine -and $args -notcontains '--allow-existing-profile') { "Error: $n already belongs to existing NVIDIA profile `"$($apps[$n][0])`"; refusing to modify a non-Xiaohu profile because changes can affect other applications sharing it and ``victory nv-profile --remove`` will not undo them. Pass ``--allow-existing-profile`` to opt in, or reassign the executable in NVIDIA Profile Inspector."; $global:LASTEXITCODE = 3; return } }
    if ($has['refuses']) { 'Error: NvAPI_DRS_SaveSettings failed: NVAPI_INVALID_USER_PRIVILEGE (-137). Run this from an Administrator prompt.'; $global:LASTEXITCODE = 1; return }
    $deaf = $has['deaf']; if (-not $deaf) { $has[$mine] = $mb }
    foreach ($n in $names) {
        if (-not $apps[$n]) { $apps[$n] = @($mine, $n); "${n}: added to `"$mine`"" }
        elseif ($apps[$n][0] -eq $mine) { "${n}: already in `"$mine`"" }
        else { if (-not $deaf) { $has[$apps[$n][0]] = $mb }; "warning: ${n}: applied settings to existing non-Xiaohu profile `"$($apps[$n][0])`" because ``--allow-existing-profile`` was set (``victory nv-profile --remove`` will not undo changes to `"$($apps[$n][0])`")" }
    }
    [IO.File]::WriteAllLines("$at\state", [string[]](@($apps.Keys | Sort-Object | ForEach-Object { "$_|$($apps[$_][0])|$($apps[$_][1])" }) + @($has.Keys | Sort-Object | ForEach-Object { "$_=$($has[$_])" })))
    "shader heap $mb MiB set. Start the game again for changes to apply; ``xiaohu nv-profile --remove`` takes `"$mine`" away."; return
}
'global NVIDIA shader disk cache: cap not set (driver default)'
$first = $true
foreach ($n in @('victory.exe') + $extra) {
    $as = if ($first) { "$at\target\release\victory.exe" } else { $n }; $first = $false
    if ($apps[$n]) { $heap = if ($has[$apps[$n][0]]) { "$($has[$apps[$n][0]]) MiB (0x80000000)" } else { "not set (the driver's 512 MiB)" }; "${n}: profile `"$($apps[$n][0])`", matched application `"$($apps[$n][1])`" (lookup `"$as`"), shader heap $heap, dxcache dir not set (driver default), dxcache cap not set (inherits global/driver default)" }
    else { "${n}: in no profile, shader heap not set (the driver's 512 MiB), dxcache dir not set (driver default); lookup `"$as`"" }
}
'@)
    # What the tool ends with, the room of each of the three programs, the questions put, and what the window says.
    function Get-Real([string[]]$State, [hashtable]$More = @{ NoPause = $true }, [string]$Answer = '', [bool]$There = $true, [string]$Settings = '', [int]$Size = 2048) {
        [IO.File]::WriteAllLines("$root\state", $State); [IO.File]::Delete("$root\calls"); [IO.File]::WriteAllText("$root\victory-settings.txt", "$Settings`r`n")
        $exe = "$root\target\native\xiaohu-native.exe"; if ($There) { [IO.File]::WriteAllText($exe, 'x') } elseif ([IO.File]::Exists($exe)) { [IO.File]::Delete($exe) }
        $global:HeapTestAdmin = $true; $global:HeapTestAnswer = $Answer; $global:HeapTestQuestions = $(if ($More.NoPause) { 0 } else { -1 })   # (the last one is only the key that closes the window)
        $text = @(& $fix -MB $Size -Exe "$root\fake.ps1" @More 6>&1 | ForEach-Object { "$_" }) -join "`n"; $rc = $LASTEXITCODE
        $apps = @{}; $has = @{}; foreach ($l in [IO.File]::ReadAllLines("$root\state")) { if ($l -match '^([^|]+)\|([^|]+)\|') { $apps[$Matches[1]] = $Matches[2] } elseif ($l -match '^(.+)=(\d+)$') { $has[$Matches[1]] = $Matches[2] } }
        $mb = @(foreach ($n in 'victory.exe', 'xiaohu.exe', 'nxiaohu.exe') { if ($apps[$n] -and $has[$apps[$n]]) { $has[$apps[$n]] } else { '512' } }) -join '/'
        @{ Said = "$rc $mb $($global:HeapTestQuestions)"; Text = $text; Calls = @([IO.File]::ReadAllLines("$root\calls") | Where-Object { $_ -match '--mb' }) }
    }
    $dead = 'victory.exe|The Culling|victory.exe'
    foreach ($m in @{ NoPause = $true }, @{ NoPause = $true; Native = $true }, @{ }) {
        $r = Get-Real @($dead) $m
        Check ($r.Said -ceq '0 2048/2048/2048 0' -and $r.Calls.Count -eq 1 -and $r.Calls[0] -ceq 'nv-profile|--mb|2048|--exe|nxiaohu.exe|--allow-existing-profile') "NVIDIA's own entry for victory.exe: both engines have their room, with one call and no question ($($r.Said) $($r.Calls -join ' '))"
        Check ($r.Text -cnotmatch 'REFUSED|refusing|NOT changed|WARNING|FAILED' -and $r.Text -match 'an old game, "The Culling": that entry gets the same 2048 MiB' -and $r.Text -match '(?m)^Native: confirmed at 2048 MiB\.$' -and $r.Text -match '(?m)^SUCCESS: NVIDIA shader heap is confirmed at 2048 MiB\.$') 'and the window says so, without a refusal'
    }
    $r = Get-Real @($dead, 'nxiaohu.exe|Xiaohu (shader heap)|nxiaohu.exe'); Check ($r.Said -ceq '0 2048/2048/2048 0') "Native's name in our entry already ($($r.Said))"
    $r = Get-Real @($dead, 'The Culling=2048'); Check ($r.Said -ceq '0 2048/2048/2048 0') "The Culling has its room, Native has none, as on a PC that has played Classic for long ($($r.Said))"
    $r = Get-Real @($dead) @{ NoPause = $true } '' $false; Check ($r.Said -ceq '0 2048/2048/512 0' -and $r.Calls[0] -ceq 'nv-profile|--mb|2048|--allow-existing-profile') "without Native in the folder its name is not written ($($r.Said))"
    $r = Get-Real @(); Check ($r.Said -ceq '0 2048/2048/2048 0' -and "$($r.Calls)" -notmatch 'allow') "nobody else's entry: nothing is allowed that need not be ($($r.Said))"
    $r = Get-Real @($dead) @{ NoPause = $true } '' $true 'XIAOHU_NV_DXCACHE_MB=16384'; Check ($r.Said -ceq '0 2048/2048/2048 0' -and "$($r.Calls)" -notmatch 'dxcache' -and $r.Text -match 'were NOT set there') 'the cache''s size is not put into that entry unasked, and that is said'
    # Any other entry: only with the switch or a Yes.
    foreach ($s in @('victory.exe|Some Game|victory.exe'), @('victory.exe|The Culling|vic*.exe'), @($dead, 'xiaohu.exe|Some Game|xiaohu.exe')) {
        $r = Get-Real $s; Check ($r.Said -ceq '3 512/512/512 0' -and $r.Text -match 'REFUSED.*(?:Some Game|The Culling)' -and $r.Text -match 'AllowExistingProfile') "another program's entry is left alone, named, and it is said what to do ($($s -join ' ') $($r.Said))"
        $r = Get-Real $s @{ } 'n'; Check ($r.Said -ceq '3 512/512/512 1') "a No to the question ($($r.Said))"
        $r = Get-Real $s @{ } 'y'; Check ($r.Said -ceq '0 2048/2048/2048 1' -and $r.Text -notmatch 'REFUSED') "a Yes to the question ($($r.Said))"
        $r = Get-Real $s @{ NoPause = $true; AllowExistingProfile = $true }; Check ($r.Said -ceq '0 2048/2048/2048 0' -and $r.Text -notmatch 'REFUSED') "-AllowExistingProfile sets Native too ($($r.Said))"
    }
    $s = @($dead, 'nxiaohu.exe|Some Game|*xiaohu.exe')
    $r = Get-Real $s @{ NoPause = $true; Native = $true }; Check ($r.Said -ceq '4 2048/2048/512 0' -and $r.Text -match 'Native: NOT changed, NVIDIA has it under "Some Game"') "Native's name in another's entry: Classic is set, Native is not, and that is told ($($r.Said))"
    $r = Get-Real $s @{ } 'y'; Check ($r.Said -ceq '0 2048/2048/2048 1') "and after a Yes it is ($($r.Said))"
    $r = Get-Real $s @{ NoPause = $true; AllowExistingProfile = $true }; Check ($r.Said -ceq '0 2048/2048/2048 0') "or with -AllowExistingProfile ($($r.Said))"
    # A card of 6 GB, and a driver that takes nothing: refused outright, or taken and not kept.
    foreach ($s in @($dead), @()) { $r = Get-Real $s @{ NoPause = $true; Native = $true } '' $true '' 1024; Check ($r.Said -ceq '0 1024/1024/1024 0' -and $r.Text -match 'Native: confirmed at 1024 MiB' -and $r.Text -match 'SUCCESS.* 1024 MiB') "1024 on a card of 6 GB ($($r.Said))" }
    foreach ($s in @($dead, 'refuses=1'), @('refuses=1')) { $r = Get-Real $s @{ NoPause = $true; Native = $true }; Check ($r.Said -ceq '1 512/512/512 0' -and $r.Text -match '(?m)^FAILED: ' -and $r.Text -notmatch 'confirmed|SUCCESS') "the driver refuses: told ($($r.Said))" }
    foreach ($s in @($dead, 'deaf=1'), @('deaf=1')) { $r = Get-Real $s @{ NoPause = $true; Native = $true }; Check ($r.Said -ceq '1 512/512/512 0' -and $r.Text -match 'Native: NOT changed' -and $r.Text -match 'did not confirm 2048 MiB' -and $r.Text -notmatch 'SUCCESS|refusing') "the driver keeps nothing: told ($($r.Said))" }
}
finally {
    foreach ($n in $names) { [Environment]::SetEnvironmentVariable($n, $before[$n]) }
    if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
}
if ($fails) { Write-Host "$fails FAILED"; exit 1 }
Write-Host "shader heap fix, DXCache folder: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
