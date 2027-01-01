# Test of the Radeon test kit (RADEON-TEST.cmd): its own checks (-SelfTest), what cmd.exe hands it of a line with awkward folders in it, and its
# whole sequence with a made-up PC and a made-up Native, in a Xiaohu folder whose name has spaces, brackets and an ampersand.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\radeon-test.ps1 [-Kit <file>]
# No game is started and no card is asked: what starts Native, what asks Windows for the card and what waits is put aside for stand-ins, and
# everything else is the kit's own. Makes its folders under the TEMP folder and removes what it made. Opens no window. ASCII only.
param(
    [string]$Kit = '',
    [string]$Inner = '',
    [string]$Only = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Kit) { $Kit = Join-Path $PSScriptRoot '..\..\RADEON-TEST.cmd' }
$Kit = [IO.Path]::GetFullPath($Kit)

# ---- Inside: the kit with stand-ins, in a process of its own (the kit ends its process) ---------------------------
if ($Inner) {
    $all = [IO.File]::ReadAllText($Kit)
    $i = $all.IndexOf('# ---- Main ---')
    $fakes = @'
function Get-SystemInfo {
    $g = [pscustomobject]@{ Name = 'AMD Radeon RX 0000 XT'; Family = $env:FLOW_FAMILY; IsAmd = $true; DeviceId = 'VEN_1002&DEV_73A5'; VramMB = 16384; DriverVersion = '32.0.1.2'; DriverDate = '12-1-2026'; AdrenalinVersion = '26.12.1'; BarMB = 16384; ReBAR = 'ON'; Width = 2560; Height = 1440; RefreshHz = 144 }
    return [pscustomobject]@{ PrimaryGpu = $g; AllGpus = @($g); CpuName = 'AMD Ryzen 7 5800X'; CpuCores = 8; CpuThreads = 16; OsName = 'Microsoft Windows 11 Pro'; OsBuild = '26100'; RamTotalMB = [int64]$env:FLOW_RAM; RamFreeMB = 12000; CommitFreeMB = 30000; TempFreeGB = 100.0; DeskFreeGB = 100.0 }
}
function Find-FsrDir { return 'X:\nowhere' }
function Get-NativeProcs { return @() }
function Test-ClassicRuns { return $false }
function Start-Sleep { }
function Wait-DriverBack { return $true }
function Initialize-ReportPrivacy { }
$script:flowRuns = 0
function Invoke-NativeGroupRun {
    param([string]$GroupId, [string]$GroupTitle, [hashtable]$GroupEnv, [string]$NativeExe, [string]$NativeBinDir, [string]$GameExe, [string]$GameRoot, [string]$HomeDir, [string]$CacheDir, [string]$FsrDir, [string]$Lists, [string]$ClassicLines, [string]$PlayLine, [string]$CardName, [bool]$NamesCard, [string]$SeedDataDir, [string]$InputScriptPath, [string]$RunDir, [int]$ForSeconds, [int]$Skip, [string]$Says = '', [string[]]$Names = @(), [hashtable]$OffWords = @{}, [bool]$Long = $false, [int]$LoadSeconds = 480)
    $script:flowRuns++
    $data = Join-Path $RunDir 'data'
    Ensure-Dir (Join-Path $data 'logs')
    if (-not [IO.Directory]::Exists($SeedDataDir) -or -not [IO.File]::Exists($NativeExe) -or -not [IO.File]::Exists($GameExe)) { throw 'a folder is not where the kit says' }
    $lost = @("$env:FLOW_LOSE" -split ',') -contains $GroupId
    # (A run with a switch is a little faster, and one that counts by long frames has none, so that the table has something to say.)
    $us = if ($GroupEnv.Count) { 19000 } else { 20000 }
    $longs = if ($Long) { @() } else { @(40000, 60000, 120000) }
    $t0 = [datetime]::SpecifyKind((Get-Date '2027-01-01T10:00:00'), [DateTimeKind]::Utc)
    $stamp = { param($s) $t0.AddSeconds($s).ToString('yyyy-MM-ddTHH:mm:ss', $inv) + '.000000Z' }
    $said = switch -Regex ($Says) {
        '^the engine: (\w+): on' { "the engine: $($Matches[1]): on (XIAOHU_NATIVE_X)" }
        'DIRECT_QUEUE_COMMON' { 'PC renderer: targets and depth rest in DIRECT_QUEUE_COMMON (XIAOHU_NATIVE_PC_RENDER_NEAR=1)' }
        'what shaders write' { 'PC renderer: targets, depth and what shaders write have the direct queue''s own layouts (XIAOHU_NATIVE_PC_RENDER_NEAR_WRITTEN=1)' }
        'other form' { 'PC renderer: a draw takes the other form of its pipeline while its own is not there (XIAOHU_NATIVE_PC_RENDER_RELATIVES=1)' }
        'pipeline room' { 'PC renderer: a start fills the pipeline room (keeping 288 for mirrors) and fetches usual neighbours on a miss (XIAOHU_NATIVE_PC_RENDER_AHEAD_COMPLETE=1)' }
        default { 'nothing to say' }
    }
    $log = @(
        ((& $stamp 0) + '  INFO xiaohu_native_pc::start: this version: 4.2.4'),
        ((& $stamp 1) + '  INFO xiaohu_native_pc::start: the game''s files: ' + $GameRoot + '; the player''s: ' + $data),
        ((& $stamp 2) + '  INFO xiaohu_native_pc::engine::parts: the engine: post_rest: off (XIAOHU_NATIVE_PC_POST_REST)'),
        ((& $stamp 2) + '  INFO xiaohu_native_pc::engine::parts: the engine: sky_rest: off (XIAOHU_NATIVE_PC_SKY_REST)'),
        ((& $stamp 2) + '  INFO xiaohu_native_pc::engine::parts: the engine: discards: off (XIAOHU_NATIVE_PC_DISCARDS)'),
        ((& $stamp 3) + '  INFO xiaohu_native_pc::render::fsr: FSR: made for at most [1280, 720] to [1920, 1080], marks 0x29: ' + $(if ($GroupEnv['XIAOHU_NATIVE_RADEON_FSR31_DEFAULT'] -eq '1') { '3.1.6' } else { '4.0.2' })),
        ((& $stamp 4) + '  INFO xiaohu_native_pc::x: ' + $said),
        ((& $stamp 10) + '  WARN xiaohu_native_pc::test_drive: test scene: READY city-day: clock 12:00 stopped, weather sunny, rain 0.00'),
        ((& $stamp 15) + '  INFO xiaohu_native::host: title present intervals: frame_us=[' + (((1..400 | ForEach-Object { $us }) + $longs) -join ', ') + ']'),
        ((& $stamp 16) + '  INFO xiaohu_native_pc::render::hooks: PC renderer: 300 frames, 8 s; 1 contexts, 0 panics; 0 of 300 frames did not count'),
        ((& $stamp 20) + '  INFO xiaohu_native::host: title present intervals: frame_us=[' + ((1..400 | ForEach-Object { $us }) -join ', ') + ']'),
        ((& $stamp 20) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: the card's time per frame over 400 frames (0 lists had no clock): the graphics queue worked 17.00 ms of 18.00 in 43.0 lists, 9.30 ms of it in 1600 kinds more than these: | 0.600 ms (43.0x, 43 cmds) back to the layouts between lists | 0.500 ms (23.0x, 23 cmds) clears; the compute queue worked 0.00 ms of 0.00 in 0 lists, 0.00 ms of it in 0 kinds more than these:;")
    )
    if ($lost) { $log += ((& $stamp 21) + ' ERROR xiaohu_native_pc::render::crash: host GPU device removed 0x887A0006') }
    else {
        $log += ((& $stamp 26) + '  WARN xiaohu_native_pc::test_drive: test drive: END, its time is over: moved along the road, 2100 m in 200 s (12 m/s), 3 targets, put back 0 times, waited for the ground 0 times')
        # (As in a real run, one drive gets a point further than another.)
        $log += ((& $stamp 26) + '  WARN xiaohu_native_pc::test_drive: test drive: ROUTE -778.9/-192.2/2.0+-800.0/-192.0/2.0' + $(if ($script:flowRuns % 2) { '' } else { '+-810.0/-192.0/2.0' }))
    }
    $path = Join-Path $data 'logs\native-1-1-game.log'
    Write-Utf8 $path ($log -join "`n")
    Write-Utf8 (Join-Path $data 'logs\record-radeon-20270101-100000.txt') "card: AMD Radeon`nmarks: around every draw and dispatch`nlost: at cs=0926a680fc26dcba"
    $m = Parse-RunMetrics $path 0.1 $null $Names $Says $OffWords
    $status = if ($lost) { 'LOST_CARD' } else { 'OK' }
    Write-Utf8 (Join-Path $env:FLOW_OUT ("env-$($script:flowRuns)-$GroupId.txt")) ((@($GroupEnv.Keys | Sort-Object | ForEach-Object { "$_=$($GroupEnv[$_])" }) -join "`n") + "`nfor=$ForSeconds skip=$Skip long=$Long load=$LoadSeconds off=$($OffWords.Count)")
    return [pscustomobject]@{ GroupId = $GroupId; Title = $GroupTitle; Switches = $GroupEnv; Status = $status; Note = $(if ($lost) { 'The graphics card was lost (device removed or hung).' } else { 'Went to its end.' }); AfterLoss = $false; DurationS = 1.0; ReadyAfterS = 95; Long = $Long; OffAsked = @($OffWords.Keys); RunDir = $RunDir; LogFile = $path; DataDir = $data; TdrCount = 0; Says = $Says; Section = @(); Metrics = $m }
}
$desktopDir = $env:FLOW_OUT

'@
    $text = $all.Substring(0, $i) + $fakes + $all.Substring($i)
    $env:XRK_SELF = $Kit
    # (As the .cmd hands it over: one line, as somebody would type it.)
    $env:XRK_ARGS = '-XiaohuDir "' + (Join-Path $Inner 'xiaohu') + '" -GameDir "' + (Join-Path $Inner 'the game') + '" -NonInteractive' + $(if ($Only) { " -Only $Only" } else { '' })
    & ([scriptblock]::Create($text))
    exit 9
}

# ---- Outside ------------------------------------------------------------------------------------------------------
$ps = (Get-Process -Id $PID).Path
$fails = 0
function Check([bool]$ok, [string]$what) { if ($ok) { Write-Host "ok   $what" } else { Write-Host "FAIL $what"; $script:fails++ } }

# The kit started as a player starts it: by cmd.exe, with a line behind its name. $Old: with Windows PowerShell. @{ Code; Out }.
function Invoke-KitByCmd([string]$File, [string]$Line, [bool]$Old) {
    $psi = New-Object Diagnostics.ProcessStartInfo((Join-Path $env:SystemRoot 'System32\cmd.exe'), ('/d /s /c ""' + $File + '" ' + $Line + '"'))
    $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
    $psi.EnvironmentVariables['XRK_NOPAUSE'] = '1'
    $psi.EnvironmentVariables.Remove('XRK_ARGS')
    if ($Old) { $psi.EnvironmentVariables['XRK_OLD_PS'] = '1' } else { $psi.EnvironmentVariables.Remove('XRK_OLD_PS') }
    $p = [Diagnostics.Process]::Start($psi)
    $err = $p.StandardError.ReadToEndAsync()
    $out = $p.StandardOutput.ReadToEnd()
    $p.WaitForExit()
    return @{ Code = $p.ExitCode; Out = ($out + "`n" + $err.Result) }
}

# One whole sequence: @{ Root; Said; Code; Text (the report); Runs (the runs that were started, in order); Left }.
function Invoke-Case([string]$Fam, [string]$LoseIds, [string]$OnlyIds, [int]$RamMB = 32000) {
    # (A Xiaohu folder as players have them: spaces, brackets, an ampersand, an apostrophe.)
    $root = Join-Path ([IO.Path]::GetTempPath()) ("xrkflow [a] (b) & c's " + [guid]::NewGuid().ToString('N').Substring(0, 8))
    foreach ($d in 'xiaohu\target\native', 'the game', 'home\data-native\7952987A\saves', 'home\cache-native\pipelines', 'out') { [void][IO.Directory]::CreateDirectory((Join-Path $root $d)) }
    [IO.File]::WriteAllText((Join-Path $root 'xiaohu\target\native\xiaohu-native.exe'), '')
    [IO.File]::WriteAllText((Join-Path $root 'xiaohu\VERSION'), "4.2.4`n")
    [IO.File]::WriteAllText((Join-Path $root 'xiaohu\victory-settings.txt'), "XIAOHU_HOME=$(Join-Path $root 'home')`n")
    [IO.File]::WriteAllText((Join-Path $root 'the game\game_scarlett_master.exe'), '')
    [IO.File]::WriteAllText((Join-Path $root 'home\data-native\7952987A\saves\SGTA60000'), 'save')
    $env:FLOW_FAMILY = $Fam; $env:FLOW_LOSE = $LoseIds; $env:FLOW_RAM = "$RamMB"; $env:FLOW_OUT = (Join-Path $root 'out')
    # (Windows PowerShell drops an empty argument on the way to a program.)
    $more = @(); if ($OnlyIds) { $more = @('-Only', $OnlyIds) }
    $said = & $ps -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Kit $Kit -Inner $root @more 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $rep = @([IO.Directory]::GetFiles((Join-Path $root 'out'), 'xiaohu-radeon-report-*.txt'))
    $text = if ($rep.Count) { [IO.File]::ReadAllText($rep[0]) } else { '' }
    $envs = @([IO.Directory]::GetFiles((Join-Path $root 'out'), 'env-*.txt') | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_) } | Sort-Object { [int]($_ -split '-')[1] })
    $left = @([IO.Directory]::GetDirectories([IO.Path]::GetTempPath(), 'xrk-2*')).Count
    return @{ Root = $root; Said = $said; Code = $code; Text = $text; Runs = (@($envs | ForEach-Object { ($_ -split '-', 3)[2] }) -join ','); Left = $left }
}
function Get-RunEnv($Case, [string]$Id) {
    $file = @([IO.Directory]::GetFiles((Join-Path $Case.Root 'out'), "env-*-$Id.txt")) | Select-Object -First 1
    if ($file) { return [IO.File]::ReadAllText($file) }
    return ''
}

Write-Host ("The Radeon test kit, with PowerShell " + $PSVersionTable.PSVersion)
$made = @()
$odd = Join-Path ([IO.Path]::GetTempPath()) ("xrk args (1) & [2] it's " + [guid]::NewGuid().ToString('N').Substring(0, 8))
try {
    # The kit's own checks: what it reads of a log, what it takes out of a line, what runs on which card, the report.
    $env:XRK_SELF = $Kit
    $env:XRK_ARGS = ''
    $own = & $ps -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create([IO.File]::ReadAllText(`$env:XRK_SELF))) -SelfTest" 2>&1 | ForEach-Object { "$_" }
    Check ($LASTEXITCODE -eq 0 -and @($own | Where-Object { $_ -cmatch '^\s+ok\s' }).Count -ge 40) "the kit's own checks come out right ($(@($own | Where-Object { $_ -cmatch 'WRONG' }) -join '; '))"

    # What cmd.exe hands over, in both PowerShells: the kit lies in a folder with spaces, brackets, an ampersand and an apostrophe, and the
    # line behind its name has folders with the same in them, one with a backslash at its end.
    [void][IO.Directory]::CreateDirectory($odd)
    $copy = Join-Path $odd 'RADEON-TEST.cmd'
    [IO.File]::Copy($Kit, $copy, $true)
    $line = '-SayArguments -GameDir "E:\Downloads\gta 6 dump\gta 6 dump" -XiaohuDir "C:\Games (x86)\Xiaohu [4.2.4] & it''s more\" -SceneSeconds 150 -Only near,near-written -AnyCard'
    foreach ($old in $false, $true) {
        $which = if ($old) { 'Windows PowerShell' } else { 'PowerShell 7' }
        $r = Invoke-KitByCmd $copy $line $old
        Check ($r.Code -eq 0 -and $r.Out -match '(?m)^argument GameDir=\[E:\\Downloads\\gta 6 dump\\gta 6 dump\]\r?$' -and $r.Out -match "(?m)^argument XiaohuDir=\[C:\\Games \(x86\)\\Xiaohu \[4\.2\.4\] & it's more\\\]\r?$") "by cmd.exe and ${which}: folders with spaces, brackets, an ampersand and an apostrophe come over whole"
        Check ($r.Out -match '(?m)^argument SceneSeconds=\[150\]\r?$' -and $r.Out -match '(?m)^argument Only=\[near,near-written\]\r?$' -and $r.Out -match '(?m)^argument AnyCard=\[True\]\r?$' -and $r.Out -match '(?m)^argument NonInteractive=\[False\]\r?$') "by cmd.exe and ${which}: a number, a list and a switch come over"
        Check ($r.Out -match [regex]::Escape('argument self=[' + $copy + ']')) "by cmd.exe and ${which}: the kit knows its own folder"
        $r = Invoke-KitByCmd $copy '-SayArguments' $old
        Check ($r.Code -eq 0 -and $r.Out -match '(?m)^argument GameDir=\[\]\r?$' -and $r.Out -match '(?m)^argument SceneSeconds=\[200\]\r?$') "by cmd.exe and ${which}: with nothing behind the name everything is as it is by itself"
        $r = Invoke-KitByCmd $copy '-GameDir' $old
        Check ($r.Code -eq 2 -and $r.Out -match '-GameDir needs something behind it') "by cmd.exe and ${which}: a folder that is missing is said, and nothing is started"
        $r = Invoke-KitByCmd $copy '-SceneSeconds "dump\gta"' $old
        Check ($r.Code -eq 2 -and $r.Out -match 'needs a number') "by cmd.exe and ${which}: what is no number is said"
    }

    $first = 'warm-up,base-first,relatives,more-shaders'
    $a = Invoke-Case 'RX 6000 (RDNA2)' '' ''; $made += $a
    Check ($a.Code -eq 0) "an RX 6000, nothing lost: the kit ends with 0 ($($a.Code))"
    Check ($a.Runs -eq "$first,fsr31,post-rest,sky-rest,discards,submit-batch,near,near-written,base-last") "twelve runs in order, the two about long frames first ($($a.Runs))"
    Check ($a.Text -match '(?m)^near\s+OK\s+yes\s+52\.6\s+19\.00' -and $a.Text -match '\+5\.3 % fps') 'a switch has its numbers, and how it stands against the base runs'
    Check ($a.Text -match '(?m)^base-first\s+OK\s+50\.0\s+20\.00\s+50\.0\s+20\.00\s+3\s+2\s+1\s+120\.0' -and $a.Text -match '(?m)^base-first,OK,,400,[\d.,]+,803,[\d.]+,3,2,1,120,') 'every run has its long frames over 33, 50 and 100 ms, of the whole drive'
    Check ($a.Text -match '(?m)^relatives\s+OK\s+yes.*long frames 0/0/0, the base runs 3/2/1 and 3/2/1' -and $a.Text -match '(?m)^more-shaders\s+OK\s+yes.*long frames 0/0/0') 'the two about long frames are held against the base runs'' long frames, not their fps'
    Check ((Get-RunEnv $a 'relatives') -match 'XIAOHU_NATIVE_PC_RENDER_RELATIVES=1\s+for=200 skip=85 long=True load=480' -and (Get-RunEnv $a 'more-shaders') -match 'XIAOHU_NATIVE_PC_RENDER_AHEAD_COMPLETE=1\s+for=200 skip=85 long=True load=1200') 'each of the two sets its one switch, and more shaders get more time to start'
    Check ($a.Text -match '(?m)^fsr31\s+OK\s+yes' -and $a.Text -match 'FSR: made for at most .*: 3\.1\.6' -and $a.Text -match '(?ms)^--- base-first.*?FSR: made for at most [^\r\n]*: 4\.0\.2') 'the run with FSR 3.1 says which FSR answered, and so does the base run'
    Check ($a.Text -match 'off, as the log says: discards, post-rest, sky-rest; the log does NOT name: submit-batch' -and (Get-RunEnv $a 'base-first') -match 'off=4') 'the base run says which switches the log names as off'
    Check ($a.Text -match 'they differ by 0 %') 'the two base runs are held against each other'
    Check ($a.Text -cnotmatch '\sOTHER\s' -and $a.Text -match '(?m)^near,OK,1,.*,1,\w{8},2100,0\r?$') 'a drive that got a point further counts as the same way'
    Check ($a.Text -notmatch [regex]::Escape($a.Root) -and $a.Text -notmatch '(?i)xrkflow|the game|[A-Z]:\\(?!<)' -and $a.Text -match 'Lines left out at the last look: 0\.') 'no folder of this PC is in the report'
    Check ($a.Text -notmatch 'Ended early' -and $a.Text -notmatch '(?m)^\s+crash:') 'a whole test does not say that it ended early, and a status line is no crash'
    Check ($a.Left -eq 0) 'the copies of the saves are gone'
    $e = Get-RunEnv $a 'near-written'
    Check ($e -match 'XIAOHU_NATIVE_PC_RENDER_NEAR=1' -and $e -match 'XIAOHU_NATIVE_PC_RENDER_NEAR_WRITTEN=1' -and $e -match 'for=200 skip=85 long=False') 'near-written sets both, for 200 seconds'
    Check ((Get-RunEnv $a 'warm-up') -match '^\s*for=60 skip=0') 'the warm-up sets nothing, for 60 seconds'
    Check ($a.Text -notmatch '(?m)^(second-queue|compute-waits|exact-waits)\b') 'what the notes warn of is no run any more'

    $b = Invoke-Case 'RX 9000 (RDNA4)' 'discards' ''; $made += $b
    Check ($b.Runs -eq "$first,post-rest,sky-rest,discards,submit-batch,base-last") "an RX 9000 that loses the card in discards: no fsr31, no near, the rest goes on ($($b.Runs))"
    Check ($b.Text -match '(?m)^fsr31\s+LEFT_OUT' -and $b.Text -match 'left out: it does nothing on this card' -and $b.Text -match '(?m)^near\s+LEFT_OUT' -and $b.Text -match 'left out: it has next to nothing to gain on this card') 'fsr31 and near are in the report as left out, each with its reason'
    Check ($b.Text -match '(?m)^discards\s+LOST_CARD' -and $b.Text -match 'end of log: .*0x887A0006' -and $b.Text -match 'record: lost: at cs=0926a680fc26dcba') 'the lost run has the end of its log and Native''s record'
    Check ($b.Text -match '(?m)^submit-batch,OK,1,.*,2100,1\r?$' -and $b.Text -match '(?m)^sky-rest,OK,1,.*,2100,0\r?$') 'runs behind a lost card are marked so, those before it are not'
    Check (($b.Said -join ' ') -match 'restart the PC') 'the player is told to restart the PC'

    $c = Invoke-Case 'RX 7000 (RDNA3)' 'discards,near' ''; $made += $c
    Check ($c.Runs -eq "$first,fsr31,post-rest,sky-rest,discards,submit-batch,near") "after a second lost card nothing more is started ($($c.Runs))"
    Check ($c.Text -match 'Ended early:\s+the card was lost twice' -and $c.Text -match '(?m)^near-written\s+LEFT_OUT' -and $c.Text -notmatch '(?m)^base-last') 'the report says why it ended, and has the rest as left out'

    $g = Invoke-Case 'RX 6000 (RDNA2)' 'near' ''; $made += $g
    Check ($g.Runs -eq "$first,fsr31,post-rest,sky-rest,discards,submit-batch,near,base-last") "where near loses the card, near-written is not tried ($($g.Runs))"
    Check ($g.Text -match '(?m)^near-written\s+LEFT_OUT' -and $g.Text -match "it has the switch of 'near' in it") 'near-written says why it was left out'

    $d = Invoke-Case 'RX 6000 (RDNA2)' 'base-first' ''; $made += $d
    Check ($d.Runs -eq 'warm-up,base-first') "where Native as it is does not come through, no switch is tried ($($d.Runs))"
    Check ($d.Text -match 'No base run came through' -and $d.Text -match 'Ended early') 'the report says so'

    $f = Invoke-Case 'RX 6000 (RDNA2)' '' 'near-written'; $made += $f
    Check ($f.Runs -eq 'warm-up,base-first,near,near-written,base-last') "-Only near-written runs near before it ($($f.Runs))"

    $h = Invoke-Case 'RX 6000 (RDNA2)' '' '' 16300; $made += $h
    Check ($h.Runs -eq 'warm-up,base-first,relatives,fsr31,post-rest,sky-rest,discards,submit-batch,near,near-written,base-last') "with 16 GB of memory no more shaders are loaded at the start ($($h.Runs))"
    Check ($h.Text -match '(?m)^more-shaders\s+LEFT_OUT' -and $h.Text -match 'left out: it is for a PC with more than 16 GB of memory') 'the report says why'
} finally {
    foreach ($x in $made) { try { Remove-Item -LiteralPath $x.Root -Recurse -Force -ErrorAction SilentlyContinue } catch { } }
    try { Remove-Item -LiteralPath $odd -Recurse -Force -ErrorAction SilentlyContinue } catch { }
}
if ($fails) { Write-Host "$fails FAILED"; exit 1 }
Write-Host 'all ok'
exit 0
