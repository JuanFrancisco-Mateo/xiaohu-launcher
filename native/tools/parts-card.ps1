# parts-card.ps1 (W11, 1 Jan 2027): ONE drive settles a part for the card. Frames differ by 1 to 3 % from run to run, so a small gain drowns in fps; here the
# parts take turns inside a drive (XIAOHU_NATIVE_PC_PARTS) and the card's own time of every pass is added up apart for each turn (XIAOHU_NATIVE_PC_RENDER_TIMES=3
# with XIAOHU_NATIVE_PC_PARTS_CARD=1). parts_card.py beside this reads each log: for every part the difference, its error and a verdict, whole frame and pass by pass.
#
#   pwsh -NoProfile -File parts-card.ps1 -Build <...\target\native> -Parts post_rest,sky_rest,empty_dispatch [-Where day,night,day8,night8] [-Seconds 300] [-DryRun]
#
#   -Parts   words of engine/parts.rs. Up to ten go into one drive (`nothing` comes by itself: what comes out for it is what the drive cannot tell); more make
#            more drives. A `;` begins a new drive: 'gather_rest,mirror_rest;rest_walk' keeps apart what must not go together.
#   -Where   day, night (2560x1440, DLSS Quality, rays, as gpu-now.ps1), day8, night8 (the same held to 8 GB: XIAOHU_NATIVE_CARD_BUDGET_MB=8192, as the
#            opus-sm-eight runs), norays, norays8. Each place first gets a short drive without any part: the ground for memory and for the passes.
#   -Whole   switches for a drive with something on throughout, each held against the ground: 'XIAOHU_NATIVE_X=1' or 'A=1;B=2', several with `,`. For MEMORY:
#            a part that takes turns is in place all the time, so what it frees or takes does not follow a turn.
#   -Set     switches every drive gets (what a part needs beside its own word). -Frames: the length of a turn (60; 300 for what is slow to change).
#   -Warm    a minute with the parts before the first drive of each kind, that does not count: for parts that bring programs of their own.
# One game at a time; it holds the build lane as bench43x.ps1 and gpu-now.ps1 do. Output: <Out>\<Id>.out (what is said here), <Out>\<tag>.md (the tables).
param([Parameter(Mandatory)][string]$Build, [string[]]$Parts = @(), [string[]]$Where = @('day', 'night', 'day8', 'night8'), [int]$Seconds = 300, [int]$Frames = 60,
    [string[]]$Whole = @(), [string]$Set = '', [string]$Id = 'pc', [int]$GroundSeconds = 90, [string]$Out = 'E:\vt\tmp\swarm\w\11\out',
    [string]$Reader = "$PSScriptRoot\parts_card.py", [switch]$NoGround, [switch]$NoSetup, [switch]$Warm, [switch]$DryRun)
$ErrorActionPreference = 'Continue'
. 'D:\vt-read\release431\lib431.ps1'
$rn = 'E:\vt\post\native\run-native-413.ps1'; $py = 'C:\Windows\py.exe'; $code = 0; $lock = $null
$null = New-Item -ItemType Directory -Force $Out; $said = "$Out\$Id.out"
function Say([string]$t) { $l = "$(Get-Date -Format HH:mm:ss) $t"; Write-Output $l; if (-not $DryRun) { Add-Content -LiteralPath $said -Value $l } }
# As gpu-now.ps1 has it, so that its tables and these can be held against each other; and the card's clock pass by pass, apart for each turn.
$plain = 'XIAOHU_NATIVE_BENCH_PART=;XIAOHU_NATIVE_DLSS_PRESET=;XIAOHU_NATIVE_UPSCALER_SCALE=;XIAOHU_NATIVE_SHARPENING=;XIAOHU_NATIVE_RR=;XIAOHU_NATIVE_PC_RENDER_TIMES=3;XIAOHU_NATIVE_PC_RENDER_TIMES_NAMED=200;XIAOHU_NATIVE_PC_PARTS_CARD=1'
$places = [ordered]@{
    day     = @{ Scene = 'city-day,seat=foot'; Rays = '1'; Set = '' }
    night   = @{ Scene = 'city-night,seat=foot'; Rays = '1'; Set = '' }
    day8    = @{ Scene = 'city-day,seat=foot'; Rays = '1'; Set = 'XIAOHU_NATIVE_CARD_BUDGET_MB=8192' }
    night8  = @{ Scene = 'city-night,seat=foot'; Rays = '1'; Set = 'XIAOHU_NATIVE_CARD_BUDGET_MB=8192' }
    norays  = @{ Scene = 'city-day,seat=foot'; Rays = '0'; Set = '' }
    norays8 = @{ Scene = 'city-day,seat=foot'; Rays = '0'; Set = 'XIAOHU_NATIVE_CARD_BUDGET_MB=8192' }
}
$Where = @(($Where -join ',') -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($w in $Where) { if (-not $places.Contains($w)) { "no such place: $w (one of $($places.Keys -join ', '))"; exit 2 } }
# The drives with turns: ten parts at the most and `nothing`.
$groups = [System.Collections.Generic.List[string[]]]::new()
foreach ($g in (($Parts -join ',') -split ';')) {
    $w = @($g -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ -and $_ -ne 'nothing' } | Select-Object -Unique)
    foreach ($word in $w) { if ($word -notmatch '^[a-z0-9_]+$') { "no word of a part: '$word'"; exit 2 } }
    for ($i = 0; $i -lt $w.Count; $i += 10) { $groups.Add([string[]](@($w[$i..([Math]::Min($i + 9, $w.Count - 1))]) + 'nothing')) }
}
$wholes = @(($Whole -join ',') -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($s in $wholes) { if ($s -notmatch '^(XIAOHU_NATIVE_[A-Z0-9_]+=[^;=]*;?)+$') { "-Whole wants switches, XIAOHU_NATIVE_X=1: '$s'"; exit 2 } }
if (-not $groups.Count -and -not $wholes.Count) { 'nothing to measure: -Parts or -Whole'; exit 2 }
if ($Frames -lt 24 -or $Frames -gt 6000) { '-Frames: 24 to 6000'; exit 2 }
# The queue.
$queue = [System.Collections.Generic.List[hashtable]]::new()
foreach ($w in $Where) {
    $p = $places[$w]; $base = @($plain, $p.Set, $Set) | Where-Object { $_ }
    $ground = "opus-$Id-$w-ground"
    if (-not $NoGround) { $queue.Add(@{ Tag = $ground; Kind = 'ground'; Where = $w; Seconds = $GroundSeconds; Set = $base -join ';'; What = 'no part' }) }
    $n = 0
    foreach ($g in $groups) {
        $n++; $turns = "XIAOHU_NATIVE_PC_PARTS=$($g -join ','):$Frames"
        if ($Warm -and $w -eq $Where[0]) { $queue.Add(@{ Tag = "opus-$Id-warm$n"; Kind = 'warm'; Where = $w; Seconds = 60; Set = (@($base) + $turns) -join ';'; What = 'does not count' }) }
        $queue.Add(@{ Tag = "opus-$Id-$w-t$n"; Kind = 'turns'; Where = $w; Seconds = $Seconds; Set = (@($base) + $turns) -join ';'; What = $g -join ', '; Ground = $ground })
    }
    $n = 0
    foreach ($s in $wholes) { $n++; $queue.Add(@{ Tag = "opus-$Id-$w-w$n"; Kind = 'whole'; Where = $w; Seconds = $GroundSeconds; Set = (@($base) + $s.TrimEnd(';')) -join ';'; What = $s; Ground = $ground }) }
}
$minutes = [Math]::Round((($queue | ForEach-Object { $_.Seconds + 110 }) | Measure-Object -Sum).Sum / 60)
Say "$($queue.Count) drives, about $minutes minutes (each: its seconds and some 110 to load and end); build $Build"
foreach ($q in $queue) { Say ('   {0,-28} {1,-6} {2,4} s  {3}' -f $q.Tag, $q.Kind, $q.Seconds, $q.What) }
if ($DryRun) { foreach ($q in $queue) { "   $($q.Tag): $($places[$q.Where].Scene),for=$($q.Seconds) 2560x1440 x0.667 rays $($places[$q.Where].Rays) -Set $($q.Set)" }; exit 0 }
if (-not (Test-Path "$Build\native\xiaohu_native.dll")) { "no build in $Build"; exit 2 }
if (-not (Test-Path -LiteralPath $Reader)) { "no reader: $Reader"; exit 2 }
& $py -I $Reader selftest *> "$Out\$Id-selftest.txt"; if ($LASTEXITCODE) { "the reader's own test fails: $Out\$Id-selftest.txt"; exit 2 }

function Get-Log([string]$Tag) { Get-ChildItem "E:\vt\post\runs\$Tag\logs" -Filter *.log -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName }
function Run($q) {
    $p = $places[$q.Where]
    for ($again = 0; $again -lt 40; $again++) {
        pwsh -NoProfile -File $rn -Tag $q.Tag -Console series-x -Resolution 2560x1440 -Part 0.667 -Preset m -HwRt $p.Rays -Reflex on -Shipped -Test "$($p.Scene),for=$($q.Seconds)" -PlaySec $q.Seconds -Shots 1 -ShotGapSec 1 -TimeoutSec ($q.Seconds + 330) -LockWaitMin 30 -Set $q.Set *> "$Out\$($q.Tag).txt"; $rc = $LASTEXITCODE
        if ($rc -ne 3) { break }; Start-Sleep 15; Wait-Quiet   # (the owner plays, or another of our runs was quicker)
    }
    $log = Get-Log $q.Tag
    if ($rc -or -not $log) { Say "$($q.Tag): the runner ended with $rc, see $Out\$($q.Tag).txt"; return $null }
    Say "$($q.Tag): $(Format-Frames (Get-Frames $log ([Math]::Max(20, $q.Seconds - 15)))); $log"
    return $log
}
function Read-Out($q, [string]$Log) {
    $md = "$Out\$($q.Tag).md"; $ground = if ($q.Ground) { Get-Log $q.Ground }
    switch ($q.Kind) {
        'ground' { & $py -I $Reader passes $Log --md $md | Out-Null }
        'whole' {
            if ($ground) { & $py -I $Reader passes $Log --against $ground --md $md | Out-Null; & $py -I $Reader turns $Log --ground $ground --md "$Out\$($q.Tag)-memory.md" | Out-Null } else { & $py -I $Reader passes $Log --md $md | Out-Null }
            if (Test-Path "$Out\$($q.Tag)-memory.md") { Select-String -LiteralPath "$Out\$($q.Tag)-memory.md" -Pattern '^- (this drive|against)' | ForEach-Object { Say "   $($_.Line)" } }
        }
        'turns' {
            if (-not (Select-String -LiteralPath $Log -Pattern "the card's time in turn" -List)) { Say "   NO TURNS OF THE CARD in this log: the build has no XIAOHU_NATIVE_PC_PARTS_CARD (branch post/w-11), or the world never came"; return $false }
            if ($ground) { & $py -I $Reader turns $Log --ground $ground --md $md | Out-Null } else { & $py -I $Reader turns $Log --md $md | Out-Null }
            Select-String -LiteralPath $md -Pattern '^- parts:|NOT in place|^\| \*\*|TOO FEW|^- against' | ForEach-Object { Say "   $($_.Line)" }
        }
    }
    if (Test-Path $md) { Select-String -LiteralPath $md -Pattern "the card's whole time|^- memory:" | Select-Object -First 4 | ForEach-Object { Say "   $($_.Line)" }; Say "   tables: $md" }
    return $true
}
Remove-Item "$said.done" -Force -ErrorAction SilentlyContinue
try {
    $lock = Open-Lock 'E:\vt\post\build.lockfile'; Say "has the lane"
    if (-not $NoSetup) {
        Set-Pack430 $Build { param($t) Say $t }
        pwsh -NoProfile -File $rn -Setup $Build -Tag "opus-$Id-setup" -LockWaitMin 30 *> "$Out\$Id-setup.txt"; if ($LASTEXITCODE) { throw "setup: $LASTEXITCODE, see $Out\$Id-setup.txt" }
        Say 'set up'
    }
    foreach ($q in $queue) {
        Wait-Quiet
        $log = @(Run $q | ForEach-Object { if ($_ -is [string] -and $_ -match '^\d\d:\d\d:\d\d ') { Write-Host $_ } else { $_ } })[-1]
        if (-not $log) { $code = 5; continue }
        if ($q.Kind -eq 'warm') { continue }
        $fine = @(Read-Out $q $log | ForEach-Object { if ($_ -is [string]) { Write-Host $_ } else { $_ } })[-1]
        if ($fine -eq $false) { $code = 8; break }
    }
} catch { Say "ERROR $_"; $code = 1 } finally { if ($lock) { $lock.Dispose() }; Set-Content "$said.done" $code; Say "done $code; all of it: $said" }
exit $code
