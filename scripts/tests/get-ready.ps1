# Test of scripts\get-ready.ps1: "Get ready", one button for shaders, textures and world. No window, no game, no program of ours: all of them are made up here.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\get-ready.ps1
#   pwsh -NoProfile -File scripts\tests\get-ready.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$scripts = Join-Path $repo 'scripts'
$bad = 0
function Say($Good, [string]$What) { if ($Good) { Write-Host "ok: $What" } else { Write-Host "FAIL: $What"; $script:bad++ } }

$file = Join-Path $scripts 'get-ready.ps1'
$errs = $null
[void][Management.Automation.Language.Parser]::ParseFile($file, [ref]$null, [ref]$errs)
Say (-not $errs.Count -and -not ([IO.File]::ReadAllBytes($file) | Where-Object { $_ -gt 127 -or $_ -eq 13 } | Select-Object -First 1)) 'scripts\get-ready.ps1 parses, is ASCII only and has LF line ends'
. (Join-Path $scripts 'textures-ahead.ps1')
. $file
Say ($script:GetReadyOffered -is [bool] -and $null -eq $script:Ready -and $null -eq $script:ReadyTimer) "loading it begins nothing (offered: $script:GetReadyOffered)"

# The words.
$wrong = @(foreach ($t in 'en', 'cs', 'de', 'es', 'fr', 'it', 'pl', 'pt-BR', 'ru', 'tr', 'zh-CN', 'zh-TW') {
        $m = ([IO.File]::ReadAllText((Join-Path $repo "locales\$t.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
        foreach ($k in $script:GetReadyEnglish.Keys) {
            $x = "$($m."launcher.ready.$k")"
            $of = { param($s) @([regex]::Matches($s, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join '' }
            if (-not $x -or (& $of $x) -cne (& $of $script:GetReadyEnglish[$k]) -or ($t -eq 'en' -and $x -cne $script:GetReadyEnglish[$k])) { "$t/$k" }
        }
    })
Say (-not $wrong.Count) "its words are in all 11 languages$(if ($wrong.Count) { ": $($wrong -join ', ')" })"
$all = $script:GetReadyEnglish.Values -join ' '
Say ($all -notmatch '(?i)faster|boost|smoother|recommended|performance' -and $script:GetReadyEnglish['about'] -match 'Do not expect more fps' -and $script:GetReadyEnglish['about'] -match 'PLAY always works') 'it promises no fps, and says that PLAY works all the same'

# What fits: free, used (GB), drive, picked, mode, size, world ticked, its size -> mode/textures/world/less/out
$world = $script:TexturesAheadWorld
$script:TexturesAheadWorld = $true
$plans = @(
    @(500, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/30/25/False/'),
    @(75, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/30/25/False/'),     # to the byte
    @(74, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/30/24/True/'),
    @(54, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/30/0/True/'),       # under 5 GB of the world: none
    @(42, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/20/0/True/'),
    @(30, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/10/0/True/'),
    @(29, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/room'),
    @(2, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/room'),
    @(20, 55, 'ssd', $true, 'recommended', 30, $true, 25, 'recommended/30/25/False/'),      # all is there, and the drive is full because of it
    @(900, 0, 'disk', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/hdd'),
    @(900, 0, 'hdd', $true, 'everything', 30, $true, 50, 'recommended/0/0/False/hdd'),      # never on a hard disk, whatever was chosen
    @(900, 0, 'unknown', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/unknown'),
    @(-1, 0, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/unknown'),
    @(500, 60, 'ssd', $true, 'recommended', 60, $false, 25, 'recommended/60/25/False/'),    # the player's own size stays
    @(500, 10, 'ssd', $true, 'recommended', 10, $true, 50, 'recommended/10/50/False/'),
    @(500, 139, 'ssd', $true, 'everything', 30, $false, 25, 'everything/139/25/False/'),
    @(100, 0, 'ssd', $true, 'everything', 30, $false, 25, 'recommended/80/0/True/'),
    @(500, 90, 'ssd', $false, 'recommended', 30, $false, 25, 'recommended/0/0/False/have')  # more lies there than this would make: nothing goes
)
$wrong = @(foreach ($c in $plans) {
        $free = if ($c[0] -lt 0) { [int64]-1 } else { [int64]$c[0] * 1GB }
        $p = Get-ReadyPlan -FreeBytes $free -UsedBytes ([int64]$c[1] * 1GB) -Drive $c[2] -Picked $c[3] -Mode $c[4] -SizeGB $c[5] -WorldOn $c[6] -WorldGB $c[7]
        $is = "$($p.Mode)/$($p.TexturesGB)/$($p.WorldGB)/$($p.Less)/$($p.Out)"
        if ($is -cne $c[8]) { "$($c[0..7] -join ',') gave $is" }
        if (-not $p.Out -and $c[0] + $c[1] - $p.TexturesGB - $p.WorldGB -lt 20) { "$($c[0..7] -join ',') leaves under 20 GB" }
    })
$no = Get-ReadyPlan -FreeBytes 500GB -Drive 'ssd' -WorldNo $true
$yes = Get-ReadyPlan -FreeBytes 500GB -Drive 'ssd' -WorldNo $true -WorldOn $true
Say ($no.TexturesGB -eq 30 -and $no.WorldGB -eq 0 -and -not $no.Less -and $yes.WorldGB -eq 25) 'whoever took the tick of the world away does not get it back with this button'
$other = Get-ReadyPlan -FreeBytes 25GB -Drive 'ssd' -BesideBytes 50GB
Say ($other.TexturesGB -eq 30 -and $other.WorldGB -eq 25 -and -not $other.Out) 'what lies there the other way makes room, and is not taken for enough'
Say (-not $wrong.Count) "what is made fits this PC ($($plans.Count) cases)$(if ($wrong.Count) { ": $($wrong -join '; ')" })"

# One bar.
$two = @('shaders', 'data')
$bar = @((Get-ReadyPercent $two 'look' 50), (Get-ReadyPercent $two 'shaders' 0), (Get-ReadyPercent $two 'shaders' 50), (Get-ReadyPercent $two 'shaders' 100), (Get-ReadyPercent $two 'data' 0), (Get-ReadyPercent $two 'data' 50), (Get-ReadyPercent $two 'data' 120), (Get-ReadyPercent @('data') 'data' 40), (Get-ReadyPercent @() 'data' 40)) -join ' '
Say ($bar -ceq '0 0 25 50 50 75 100 40 0') "one bar for all of it, and it never goes back ($bar)"

# What the card says.
$plan = @{ Mode = 'recommended'; TexturesGB = 30; WorldGB = 25; WorldReqGB = 25; Less = $false; Out = '' }
$hdd = @{ Mode = 'recommended'; TexturesGB = 0; WorldGB = 0; WorldReqGB = 0; Less = $false; Out = 'hdd' }
$have = @{ Mode = 'recommended'; TexturesGB = 0; WorldGB = 0; WorldReqGB = 0; Less = $false; Out = 'have' }
function View([hashtable]$With) {
    $s = @{ ReadOnly = $false; CanRun = $true; Plan = $plan; Drive = 'C:\'; UsedBytes = [int64]0; Run = $null; Steps = @(); Phase = ''; StepPercent = 0.0; StepSeconds = -1; Stopping = $false; End = $null; ShadersMade = $false; First = $false; DataReady = $false; Update = ''; Gone = '' }
    foreach ($k in $With.Keys) { $s[$k] = $With[$k] }
    return (Get-ReadyView $s 'en')
}
$v = View @{}
Say ($v.CanStart -and -not $v.Pause -and -not $v.Bar -and $v.Button -eq 'btn_start' -and $v.Will -ceq 'Will be made: shaders, 30 GB of textures, 25 GB of the world (models, map, collision). Textures go to C:\; 20 GB stay free there.' -and $v.Note -like '*save your game first*') "before: what it makes, where, and that one saves first ($($v.Will))"
$v = View @{ Plan = $hdd }
Say ($v.CanStart -and $v.Will -like 'Will be made: shaders. Textures and world are left out: C:\ is a hard disk*' -and -not $v.Note) 'on a hard disk: shaders alone, and why'
$v = View @{ ShadersMade = $true; DataReady = $true; UsedBytes = [int64]55GB }
Say (-not $v.CanStart -and $v.Button -eq 'btn_done' -and $v.Pill -eq 'pill_ready' -and $v.Say -like 'Ready: 55.0 GB*') 'all is there: nothing to press'
$v = View @{ ShadersMade = $true; Plan = $hdd }
Say (-not $v.CanStart -and $v.Say -ceq 'Ready: the shaders are made.' -and $v.Will -like '*hard disk*') 'on a hard disk with its shaders: ready, and what is left out'
$v = View @{ ShadersMade = $true; Plan = $have; UsedBytes = [int64]90GB }
Say (-not $v.CanStart -and $v.Say -like 'Ready: 90.0 GB*') 'more than usual is there: ready, and nothing goes'
$v = View @{ ShadersMade = $true; Gone = 'The drive is not there.'; Plan = @{ Mode = 'recommended'; TexturesGB = 30; WorldGB = 25; Less = $false; Out = 'gone' }; DataReady = $true }
Say (-not $v.CanStart -and $v.Pill -eq 'pill_optional' -and $v.Will -ceq 'The drive is not there.') 'the chosen drive is gone: said, not called ready, and nothing goes to another one'
$v = View @{ First = $true }
Say ($v.CanStart -and $v.Will -notlike '*made: shaders*' -and $v.Will -like '*Shaders are made at your first PLAY*') 'who is still to be asked about their saves: no shaders before that'
$v = View @{ First = $true; Plan = $hdd }
Say (-not $v.CanStart -and $v.Pill -eq 'pill_optional') 'and with a hard disk there is nothing to do yet, and it does not say Ready'
$v = View @{ Run = $true; Steps = $two; Phase = 'shaders'; StepPercent = 50; StepSeconds = 240 }
Say ($v.Pause -and $v.CanPause -and $v.Percent -eq 25 -and $v.Say -ceq '25 %  |  shaders  |  4m 0s left for this step') "while it runs: one bar, one time ($($v.Say))"
$v = View @{ Run = $true; Steps = $two; Phase = 'data'; StepPercent = 50; StepSeconds = 65 }
Say ($v.Say -ceq '75 %  |  textures and world  |  1m 5s left') "in the last step the time is that of all ($($v.Say))"
$v = View @{ Run = $true; Steps = $two; Phase = 'shaders'; StepSeconds = -1 }
Say ($v.Say -ceq '0 %  |  shaders') 'no time is made up where none is known'
$v = View @{ Run = $true; Steps = $two; Phase = 'data'; Stopping = $true; StepSeconds = 9 }
Say (-not $v.CanPause -and $v.Say -notlike '*left*') 'Pause is pressed once'
$v = View @{ End = @{ Word = 'paused'; Why = 'Paused.'; Note = '' } }
Say ($v.CanStart -and $v.Button -eq 'btn_continue' -and $v.Say -ceq 'Paused.') 'paused: Continue'
$v = View @{ End = @{ Word = 'done'; Why = ''; Note = 'The shaders could not be made now.' }; DataReady = $true; UsedBytes = [int64]55GB }
Say ($v.CanStart -and $v.Warn -like 'The shaders could not*') 'shaders that failed are said, and can be tried again'
$v = View @{ ShadersMade = $true; UsedBytes = [int64]55GB; Update = 'After an update of the game 50.0 of 55.0 GB are still good.' }
Say ($v.CanStart -and $v.Say -like 'After an update*' -and $v.Button -eq 'btn_renew' -and -not $v.Will) 'after an update of the game its line stands here too'
$v = View @{ ReadOnly = $true }
Say (-not $v.CanStart) 'where nothing may be written nothing starts'
Say (-not (View @{ CanRun = $false }).CanStart) 'nor without Native or the game'

# The whole way, with a launcher that is made up. A clock that this test turns stands for the window's.
$told = New-Object System.Collections.ArrayList
$X = Join-Path ([IO.Path]::GetPathRoot([IO.Path]::GetTempPath())) 'xiaohu-none'   # (a folder nobody has; nothing is written)
$ui = @{ ReadyCard = @{ Visibility = 'Visible' }; TxConfirmText = @{ Text = 'Shrink?' }; TexturesCard = @{} }
$script:Engine = 'native'; $script:ReadOnlyMode = $false; $script:SettingsDir = $X; $NativeBuildKey = 'native_build'; $LookAtPc = { }
$script:look = @{ Ok = $true; Stop = ''; RadeonBeta = $false; CardCount = 1; CardName = 'card' }
$script:drive = 'ssd'; $script:data = 'done'; $script:code = 0; $script:runs = $false
function Get-AskLanguage { 'en' }
function Get-SettingsPath { "$X\settings.txt" }
function Resolve-VictoryBinary { '' }
function Read-LauncherIni { @{} }
function Show-TexturesAhead { }
function Set-Status([string]$Text) { [void]$told.Add("says:$Text") }
function Test-TxGameRunning { $script:runs }
function Request-ReadyLook([switch]$Again) { }
function Get-TxNativeContext { @{ Menu = @{}; Place = @{ Cache = "$X\cache-native" }; Folder = "$X\cache-native\textures-ahead"; Exe = "$X\xiaohu-native.exe"; GameDir = "$X\game" } }
function Get-TxCacheSsd { $null }
function Get-TexturesAheadLocalInfo { @{ Bytes = [int64]0; Free = [int64]500GB; Drive = $script:drive; DriveRoot = 'X:\' } }
function Start-Background($Work, $With, $Done) { [void]$told.Add('look'); & $Done $script:look $null }
function Get-NativeGentleThreads { 0 }
function New-NativeProgress { @{ Step = 1; Of = 1; Percent = 0.0; Minutes = -1; Stalled = $false; Label = 'build' } }
function Get-NativeArguments($What, $Exe) { "$What $Exe" }
function New-NativeStart($Exe, $Arguments, $Place, $GameDir, $More) { [void]$told.Add("$Arguments$(if ($More.Count) { " $(@($More.Keys | Sort-Object) -join ',')" })"); $psi = New-Object Diagnostics.ProcessStartInfo((Get-Process -Id $PID).Path, '-NoProfile -Command "exit 0"'); $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; return $psi }
function Set-NativeBuildMark([string]$Word) { [void]$told.Add("mark:$Word") }
function Start-ProcessLineReads { $null }
function Read-ProcessLines { $false }
function Update-NativeProgressClock { }
function Resolve-NativeSetupEnd($Code, $State, $Stopped) { if ($Stopped) { @{ Action = 'stopped'; Why = '' } } elseif ($script:code) { @{ Action = 'failed'; Why = 'a reason' } } else { @{ Action = 'go'; Why = '' } } }
function Request-NativeSetupStop { [void]$told.Add('asked to end'); $true }
function Stop-NativeTree { [void]$told.Add('ended by force') }
function Stop-NativeSetup($Nat, [double]$Seconds) { [void]$told.Add("ends within $Seconds s"); try { $Nat.Proc.Kill() } catch { } }
function Start-TexturesAhead {
    [void]$told.Add("textures:$($script:TxMode)/$($script:TxSizeGB)/$($script:TxWorldOn)/$($script:TxWorldReqGB)")
    if ($script:data -eq 'asks') { $script:TxConfirmKind = 'shrink' } elseif ($script:data -eq 'cannot') { $script:TxLastFailed = 'no room' } else { $script:TxJob = @{ Exited = $false; StopRequested = $false } }
}
function Stop-TexturesAhead { [void]$told.Add('textures stop'); $script:data = 'paused' }
function Go([switch]$Press) {
    # (The window's clock.)
    $script:ReadyTimer = @{ } | Add-Member -PassThru ScriptMethod Start { } | Add-Member -PassThru ScriptMethod Stop { }
    if ($Press) {
        $told.Clear(); $script:Ready = $null; $script:TxJob = $null; $script:TxStateLine = $null; $script:TxConfirmKind = ''; $script:TxLastDone = $null; $script:TxLastStopped = $null; $script:TxLastFailed = ''
        $script:TxUserPicked = $false; $script:TxMode = 'recommended'; $script:TxSizeGB = 20; $script:TxWorldOn = $false; $script:TxWorldReqGB = 25; $script:ReadyParts = $false
        Start-Ready
    }
}
function Through {
    for ($i = 0; $i -lt 400 -and $script:Ready; $i++) {
        if ($script:Ready.Phase -eq 'data' -and $script:TxJob) { $script:TxJob = $null; if ($script:data -eq 'done') { $script:TxLastDone = @{ Bytes = 1 } } elseif ($script:data -eq 'paused') { $script:TxLastStopped = @{ Why = 'asked' } } else { $script:TxLastFailed = $script:data } }
        Step-Ready; Start-Sleep -Milliseconds 25
    }
    return "$(@($told | Where-Object { $_ -notlike 'says:*' }) -join ' > ') = $($script:ReadyEnd.Word)$(if ($script:ReadyEnd.Note) { '+note' })"
}
$offered = $script:GetReadyOffered
try {
    $script:GetReadyOffered = $false; Go -Press
    Say ($told.Count -eq 0 -and $null -eq $script:Ready) 'switched off, a press begins nothing'
    $script:GetReadyOffered = $true
    $script:Engine = 'classic'; Go -Press; Say ($told.Count -eq 0) 'nor does it with Classic'; $script:Engine = 'native'
    $script:runs = $true; Go -Press; Say ($null -eq $script:Ready -and "$told" -like '*Close the game*') 'nor beside a game'; $script:runs = $false
    $setup = "setup $X\game\game_scarlett_master.exe"
    Go -Press; $got = Through
    Say ($got -ceq "look > $setup > mark:running > mark: > textures:recommended/30/True/25 = done") "one press: shaders, then 30 GB and 25 GB ($got)"
    $script:drive = 'disk'; Go -Press; $got = Through; $script:drive = 'ssd'
    Say ($got -ceq "look > $setup > mark:running > mark: = done") "a hard disk: shaders alone ($got)"
    $script:code = 1; Go -Press; $got = Through; $script:code = 0
    Say ($got -like '*textures:recommended/30/True/25 = done+note') "shaders that fail do not keep the textures back, and are said ($got)"
    $script:look.Stop = 'an old driver'; Go -Press; $got = Through; $script:look.Stop = ''
    Say ($got -ceq 'look = failed' -and $script:ReadyEnd.Why -like '*an old driver') "a PC that cannot run Native gets no 55 GB ($got)"
    $script:look.RadeonBeta = $true; $script:look.CardCount = 2; Go -Press; $got = Through; $script:look.RadeonBeta = $false
    Say ($got -like '*XIAOHU_NATIVE_ADAPTER,XIAOHU_NATIVE_ANY_CARD,XIAOHU_NATIVE_RECORD*') 'on a Radeon the setup is told what PLAY tells it'
    $script:data = 'asks'; Go -Press; $got = Through; $script:data = 'done'
    Say ($got -like '* = paused' -and $script:ReadyParts -and $script:ReadyEnd.Why -ceq 'Shrink?') 'where something would be deleted the card of the textures asks'
    $script:data = 'cannot'; Go -Press; $got = Through; $script:data = 'done'
    Say ($got -like '* = failed' -and $script:ReadyEnd.Why -ceq 'no room') 'what the textures say is passed on'
    Go -Press; Stop-Ready; $got = Through
    Say ($got -like '* = paused' -and $got -notlike '*textures:*') "Pause in the shaders: nothing behind it begins ($got)"
    $script:ReadyLook = @{ Shaders = $false; First = $true }; Go -Press; Stop-Ready; $got = Through; $script:ReadyLook = $null; $script:data = 'done'
    Say ($got -ceq 'textures:recommended/30/True/25 > textures stop = paused') "who was not asked about their saves yet: no shaders; and Pause in the textures ($got)"
    # PLAY.
    Go -Press; $clock = [Diagnostics.Stopwatch]::StartNew(); Stop-ReadyForGame
    Say ($null -eq $script:Ready -and $clock.Elapsed.TotalSeconds -lt 6 -and $told[$told.Count - 1] -ceq 'mark:' -and @($told | Where-Object { $_ -like 'textures*' }).Count -eq 0 -and $script:ReadyEnd.Word -eq 'paused') 'PLAY: the shaders end, and nothing goes on by itself'
    $n = $told.Count; Step-Ready; Stop-ReadyForGame
    Say ($told.Count -eq $n) 'and once more does nothing'
} finally { $script:GetReadyOffered = $offered; $script:TexturesAheadWorld = $world }

# In the launcher: PLAY ends it first, and no button of PLAY is shut by it.
$gui = [IO.File]::ReadAllText((Join-Path $scripts 'launcher-gui.ps1'), [Text.Encoding]::UTF8)
Say ($gui -match 'function Stop-TexturesAheadForGame\([^\n]*\n\s+if \(Get-Command Stop-ReadyForGame') 'whatever ends the textures for a game ends this first'
$own = [IO.File]::ReadAllText($file)
Say ($own -notmatch 'EngineBusy\s*=|Set-LaunchButtonsEnabled|PlayBtn' -and $gui -notmatch '(?m)^\s*Start-Ready\s*$' -and @([regex]::Matches($gui, '\bStart-Ready\b')).Count -eq 1) 'it never shuts PLAY, and only its own button starts it'
Say (@([regex]::Matches($own, '\$ui\.(Ready\w+)') | ForEach-Object { $_.Groups[1].Value } | Select-Object -Unique | Where-Object { $gui -notmatch "x:Name=`"$_`"" }).Count -eq 0) 'each of its fields is in the window'

if ($bad -gt 0) { Write-Host "$bad FAILED"; exit 1 }
Write-Host "get-ready: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
