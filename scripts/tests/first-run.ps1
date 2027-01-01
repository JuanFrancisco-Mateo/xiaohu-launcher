# Test of scripts\first-run.ps1, the first steps of a new download: who sees them, the states of the three, skip, close, never again, and step 2 where it
# cannot run. No window, no game, no program of ours: the folders are made up, and the start of Native is a function of this file.
#   pwsh -NoProfile -File scripts\tests\first-run.ps1 [-Work <folder>]      (powershell 5.1 too)
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$repoOf = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$scripts = Join-Path $repoOf 'scripts'
if (-not $Work) { $Work = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() } }
$root = Join-Path $Work "first-run-$PID"
$bad = 0
function Say($Good, [string]$What) { if ($Good) { Write-Host "ok: $What" } else { Write-Host "FAIL: $What"; $script:bad++ } }
function Put([string]$Path, [string]$Text = 'x') { [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path)); [IO.File]::WriteAllText($Path, $Text) }

$file = Join-Path $scripts 'first-run.ps1'
$errs = $null
[void][Management.Automation.Language.Parser]::ParseFile($file, [ref]$null, [ref]$errs)
Say (-not $errs.Count -and -not ([IO.File]::ReadAllBytes($file) | Where-Object { $_ -gt 127 -or $_ -eq 13 } | Select-Object -First 1)) 'scripts\first-run.ps1 parses, is ASCII only and has LF line ends'
$guiFile = Join-Path $scripts 'launcher-gui.ps1'
$gui = [Management.Automation.Language.Parser]::ParseFile($guiFile, [ref]$null, [ref]$errs)
Say (-not $errs.Count) 'launcher-gui.ps1 parses'

$keptEnv = @{}; Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { $keptEnv[$_.Name] = $_.Value; Remove-Item "Env:$($_.Name)" }
$keptLocal = $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = Join-Path $root 'local'
    . (Join-Path $scripts 'launch-checks.ps1')
    . (Join-Path $scripts 'launcher-native.ps1')
    . $file
    # The launcher's own functions this one leans on, as they are there.
    $IniName = 'launcher.ini'; $ModeIds = '1', '2', '3', '4', '5', '6', '7', '9', '16'
    $want = 'Read-LauncherIni', 'Write-LauncherIni', 'Write-AtomicUtf8File', 'Test-SavedModeChoice', 'Test-GameDir', 'Get-NativeGameDir'
    foreach ($d in $gui.FindAll({ param($a) $a -is [Management.Automation.Language.FunctionDefinitionAst] -and $a.Name -in $want -and $a.Parent.Parent.Parent -eq $null }, $false)) { . ([scriptblock]::Create($d.Extent.Text)) }
    Say (-not @($want | Where-Object { -not (Get-Command $_ -CommandType Function -ErrorAction SilentlyContinue) }).Count) 'the launcher''s functions it needs are there'

    # ---- The words ----
    $wrong = @(foreach ($t in 'en', 'cs', 'de', 'es', 'fr', 'it', 'pl', 'pt-BR', 'ru', 'tr', 'zh-CN', 'zh-TW') {
            $m = ([IO.File]::ReadAllText((Join-Path $repoOf "locales\$t.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
            foreach ($k in $script:FirstRunEnglish.Keys) {
                $x = "$($m."launcher.first.$k")"
                $of = { param($s) @([regex]::Matches($s, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join '' }
                if (-not $x -or (& $of $x) -cne (& $of $script:FirstRunEnglish[$k]) -or ($t -eq 'en' -and $x -cne $script:FirstRunEnglish[$k])) { "$t/$k" }
            }
        })
    Say (-not $wrong.Count) "its words are in all 11 languages$(if ($wrong.Count) { ": $($wrong -join ', ')" })"

    # ---- Who sees it ----
    $exeOf = { param($r) Join-Path $r 'target\native\xiaohu-native.exe' }
    $n = 0
    # A PC of its own for each case: $Make puts there what somebody has who is not new.
    $new = {
        param([scriptblock]$Make = {}, [hashtable]$Ini = @{}, [hashtable]$Menu = @{})
        $script:n++
        $at = Join-Path $root "who$($script:n)"
        $r = Join-Path $at 'app'; $exe = & $exeOf $r; Put $exe
        $p = @{ Trouble = ''; Home = "$at\home"; Data = "$at\home\native\data"; Title = "$at\home\native\data\$NativeTitle"; Cache = "$at\home\native\cache"; ClassicData = "$at\home\data"; ClassicIni = "$at\home\data\settings.ini" }
        & $Make
        return (Test-FirstRunNew $Ini $Menu $p $exe)
    }
    Say (& $new) 'a new download sees it'
    Say (& $new { [void][IO.Directory]::CreateDirectory("$($p.Title)\saves\u") }) 'empty folders make nobody an old player'
    $old = [ordered]@{
        'a save of Native' = { Put "$($p.Title)\saves\u\s\manifest" }
        'settings of Native' = { Put "$($p.Title)\settings.ini" }
        'pipelines, whole or begun' = { Put "$($p.Cache)\pipelines\pc\pipelines.bin" }
        'the note that all were made' = { Put "$(Split-Path $exe -Parent)\native\prepared.txt" }
        'a shader pack made here' = { Put "$(Split-Path $exe -Parent)\native\render.pack.from" }
        'a save of Classic' = { Put "$($p.ClassicData)\$NativeTitle\saves\x" }
        'settings of Classic' = { Put $p.ClassicIni }
        'a log of a run' = { Put "$($p.Home)\logs\victory-1.log" }
        'folders that are not clear' = { $p.Trouble = 'x' }
        'no Native in the folder' = { $exe = ''; Set-Variable exe '' -Scope 1 }
    }
    $seen = @(foreach ($k in $old.Keys) { if (& $new $old[$k]) { $k } })
    Say (-not $seen.Count) "whoever updates or has played does not ($($old.Count) cases)$(if ($seen.Count) { ": seen with $($seen -join ', ')" })"
    Say (-not (& $new {} @{ mode = '1'; mode_chosen = '1' }) -and -not (& $new {} @{} @{ $NativeEngineKey = 'native' })) 'nor whoever has chosen a mode, or has pressed PLAY for Native before'

    $can = @{ CanRun = $true; Result = '' }
    $rows = @(
        @('', 'native', $true, $null, $true), @('', 'native', $false, $can, $false), @('', 'classic', $true, $null, $false),
        @('open', 'native', $false, $null, $true), @('open skip1', 'native', $false, $null, $true), @('open skip2', 'native', $false, $null, $true), @('open skip1 skip2', 'native', $true, $null, $false),
        @('done', 'native', $true, $can, $false), @('open', 'classic', $true, $null, $false), @('a word of tomorrow', 'native', $true, $can, $false),
        @('tune', 'native', $true, $can, $true), @('tune', 'native', $false, @{ CanRun = $false; Result = '' }, $false), @('tune', 'native', $false, @{ CanRun = $true; Result = 'reached' }, $false), @('tune', 'native', $false, $null, $false)
    )
    $wrong = @(foreach ($c in $rows) { if ((Test-FirstRunShow $c[0] $c[1] $c[2] $c[3]) -ne $c[4]) { "'$($c[0])' $($c[1])" } })
    Say (-not $wrong.Count) "what launcher.ini keeps decides whether it comes ($($rows.Count) cases)$(if ($wrong.Count) { ": $($wrong -join ', ')" })"

    # ---- The states of the steps ----
    $base = @{ Game = $true; Run = ''; Phase = 'look'; Made = $false; Skip1 = $false; Skip2 = $false; Stopped = $false; Error1 = ''; Error2 = ''; End = ''; EndSaid = ''; CanTune = $false; HasSave = $false; Built = $true
        NeedGB = '15'; Minutes = 5; Progress = @{ What = 'w'; How = 'h'; Percent = 41.0 }; Stopping = $false; Return = $false; Returns = $true }
    $view = { param([hashtable]$More) $s = $base.Clone(); foreach ($k in $More.Keys) { $s[$k] = $More[$k] }; , @(Get-FirstRunView $s 'en') }
    $short = { param($v) (@($v | ForEach-Object { "$($_.Word):$($_.Do)/$($_.Do2)$(if ($_.Main) { '*' })$(if (-not $_.On) { '-' })" }) -join ' ') }
    $tune = @{ CanTune = $true; HasSave = $true }
    $cases = @(
        @(@{}, 'todo:shaders/skip1* later:/skip2 todo:play/', 'a new player without a save'),
        @(@{ Game = $false }, 'todo:shaders/skip1- later:/skip2- todo:play/-', 'no game chosen: nothing begins before it'),
        @(@{ Run = 'shaders'; Phase = 'setup' }, 'work:/stop- later:/skip2- todo:play/-', 'step 1 at work'),
        @(@{ Stopped = $true }, 'todo:shaders/skip1* later:/skip2 todo:play/', 'step 1 stopped'),
        @(@{ Error1 = 'why' }, 'fail:shaders/skip1* later:/skip2 todo:play/', 'step 1 went wrong'),
        @(@{ Skip1 = $true }, 'skip:shaders/ later:/skip2 todo:play/*', 'step 1 skipped: Play is next'),
        @(@{ Made = $true }, 'done:/ later:/skip2 todo:play/*', 'step 1 done'),
        @(($tune + @{ Made = $true }), 'done:/ todo:tune/skip2* todo:play/', 'step 2 to do'),
        @(($tune + @{ Run = 'tune'; Phase = 'setup' }), 'work:/stop- work:/- todo:play/-', 'step 2 waits for the shaders'),
        @(($tune + @{ Made = $true; Run = 'tune'; Phase = 'setup' }), 'done:/- work:/stop- todo:play/-', 'step 2 begins'),
        @(($tune + @{ Made = $true; Run = 'tune'; Phase = 'run' }), 'done:/- work:/- todo:play/-', 'step 2 at work in the game'),
        @(($tune + @{ Made = $true; End = 'ok'; EndSaid = 'said' }), 'done:/ done:/ todo:play/*', 'step 2 done'),
        @(($tune + @{ Made = $true; End = 'bad' }), 'done:/ fail:tune/skip2* todo:play/', 'step 2 went wrong'),
        @(($tune + @{ Made = $true; End = 'unsure' }), 'done:/ unsure:tune/skip2 todo:play/*', 'step 2: nobody can tell yet'),
        @(($tune + @{ Made = $true; Error2 = 'why' }), 'done:/ fail:tune/skip2* todo:play/', 'the game for step 2 did not start'),
        @(($tune + @{ Made = $true; Skip2 = $true }), 'done:/ skip:tune/ todo:play/*', 'step 2 skipped'),
        @(@{ Made = $true; Built = $false }, 'done:/ later:/ todo:play/*', 'a Native that does not know of it')
    )
    foreach ($c in $cases) { $is = & $short (& $view $c[0]); Say ($is -ceq $c[1]) "$($c[2]) ($is)" }
    $v = & $view @{ Run = 'shaders'; Phase = 'setup' }
    Say ($v[0].Bar -eq 41.0 -and $v[0].Text -ceq 'w' -and $v[0].How -ceq 'h' -and $v[1].Bar -lt 0) 'the bar is the setup''s own, and step 2 has none that would be made up'
    Say ((& $view @{ Error1 = 'why' })[0].Text -ceq 'why' -and (& $view ($tune + @{ Made = $true; Error2 = 'why' }))[1].Text -like "why`n*F1 > Tune my PC*" -and (& $view @{})[1].Text -like '*F1 > Tune my PC*' -and (& $view @{ Built = $false })[1].Text -like '*F1 > Tune my PC*') 'what went wrong is said with what to do, and where Tune my PC is in the game'
    Say ((& $view ($tune + @{ Made = $true }))[1].Text -like '*60 fps*opens by itself*5 minutes*' -and (& $view @{})[0].Text -like '*minutes*15 GB must be free*4 GB stay in use*') 'the goal, that the game opens by itself, and how long it takes'
    $script:FirstRunTuneOffered = $false
    $is = & $short (& $view ($tune + @{ Made = $true })); $script:FirstRunTuneOffered = $true
    Say ($is -ceq 'done:/ later:/ todo:play/*') 'with step 2 switched off the steps 1 and 3 stay'
    $holes = @(foreach ($c in $cases) { foreach ($x in (& $view $c[0])) { if ("$($x.Text)$($x.Btn)$($x.Btn2)" -match '\{\d\}|launcher\.' -or ($x.Do -and -not $x.Btn) -or ($x.Do2 -and -not $x.Btn2)) { $c[2] } } })
    Say (-not $holes.Count) 'no button without a word, and no text with a hole'

    # ---- What Tune my PC came to ----
    $st = @{ asked = 'a1'; when = '2027-01-01 14-05-00'; result = 'reached'; goal = '60'; before = '47 39'; after = '62 53'; changed = '3' }
    $ends = @((Get-FirstRunTuneEnd $st 'a1' ''), (Get-FirstRunTuneEnd $st 'a2' ''), (Get-FirstRunTuneEnd $st 'a1' $st.when), (Get-FirstRunTuneEnd @{ asked = 'a1' } 'a1'), (Get-FirstRunTuneEnd @{ asked = 'a1'; result = 'cut'; when = 'x' } 'a1'), (Get-FirstRunTuneEnd $st '' '')) -join '/'
    Say ($ends -ceq 'ok////bad/') "only the run that was asked for counts, not one from before ($ends)"
    # Is it known that nothing was changed? Asked and begun without a result: no. Never taken up, and nothing runs any more: yes.
    $ends = @((Resolve-FirstRunTuneEnd @{ asked = 'a1' } 'a1'), (Resolve-FirstRunTuneEnd @{ asked = 'a0'; result = 'reached'; when = 'w' } 'a1' 'w'), (Resolve-FirstRunTuneEnd @{} 'a1' '' $true), (Resolve-FirstRunTuneEnd @{} 'a1' '' $false $true),
        (Resolve-FirstRunTuneEnd @{ asked = 'a1'; result = 'failed'; when = 'x' } 'a1'), (Resolve-FirstRunTuneEnd @{ asked = 'a1'; result = 'a word of tomorrow'; when = 'x' } 'a1'), (Resolve-FirstRunTuneEnd $st 'a1')) -join '/'
    Say ($ends -ceq 'unsure/bad/unsure/unsure/bad/unsure/ok') "that the settings are as they were is only said where it is known ($ends)"
    $v = & $view ($tune + @{ Made = $true; End = 'unsure' })
    Say ($v[1].Text -notlike '*as they were*' -and $v[1].Text -like '*cannot tell*F1 > Tune my PC > Last result*') 'else it says that it cannot tell, and where the result is'
    # Longer than a start of its own takes: waited for while its program works, and only then.
    $on = @{ asked = 'a1' }
    $waits = @((Test-FirstRunGoesOn $on 'a1' '' '' $true 5 90), (Test-FirstRunGoesOn $on 'a1' '' '' $true 5 1100), (Test-FirstRunGoesOn $on 'a1' '' '' $false 5 90), (Test-FirstRunGoesOn $on 'a1' '' '' $true 300 90), (Test-FirstRunGoesOn $on 'a1' '' '' $true 5 1300),
        (Test-FirstRunGoesOn $on 'a1' '' 'the card was lost' $true 5 90), (Test-FirstRunGoesOn $st 'a1' '' '' $true 5 90), (Test-FirstRunGoesOn @{} 'a1' '' '' $true 5 90)) -join ' '
    Say ($waits -ceq 'True True False False False False False False') "the game beginning anew for the tuning is waited for while its program works ($waits)"
    $said = Get-FirstRunTuneSaid $st 'en'
    Say ($said -like '*47 fps before, 62 after*Settings changed: 3.*Last result.' -and (Get-FirstRunTuneSaid @{ result = 'already'; goal = '60'; before = '70 60'; after = '70 60'; changed = '0' } 'en') -notlike '*Settings changed*') "it says what was changed ($said)"

    # ---- In the launcher, with a made-up start of Native ----
    $ui = @{ EngineFailCard = @{ Visibility = 'Collapsed' }; EngineFailText = @{ Text = '' }; NatStep = @{ Text = '' } }
    $script:page = 'Play'; $script:NuOn = $true
    function Show-NuPage([string]$p) { $script:page = $p }
    function Get-NuPage { $script:page }
    function Request-NuRefresh { }
    function Get-AskLanguage { 'en' }
    function Set-Status($t) { $script:status = $t }
    function Test-PlaythroughReady { $true }
    function Confirm-ClearLeftoverGameProcesses { $true }
    function Stop-TexturesAheadForGame { }
    function Show-NativePanel { $script:did += 'panel' }
    function Stop-NativePreparing { $script:did += 'stop'; $script:Nat.Stop = $true }
    function Start-NativeGame([string]$First) {
        $script:did += "start $First $(@("$env:XIAOHU_NATIVE_TUNE_AT_START" -split ' ')[0])".Trim()
        if ($script:refuse) { $ui.EngineFailCard.Visibility = 'Visible'; $ui.EngineFailText.Text = $script:refuse; return }
        $script:EngineBusy = $true
        $script:Nat = @{ First = $First; Phase = 'setup'; State = (New-NativeProgress); Stop = $false; Place = $script:First.Place }
    }
    # As Stop-NativeStart ends it.
    $ends = { param([string]$Title = '', [string]$Why = '', [bool]$Prepared = $false) $was = $script:Nat; $script:Nat = $null; $script:EngineBusy = $false; Complete-FirstRunPart $was $Title $Why -Prepared:$Prepared }
    $step = { param([int]$i) (Get-FirstRunPage).Steps[$i - 1] }
    $word = { (Get-FirstRunView (Get-FirstRunNow) 'en' | ForEach-Object { $_.Word }) -join ' ' }
    $fresh = {
        $script:k++
        $script:at = Join-Path $root "pc$($script:k)"; $script:repo = Join-Path $script:at 'app'
        $env:LOCALAPPDATA = Join-Path $script:at 'local'; $env:VICTORY_HOME = ''
        Put (& $exeOf $script:repo); Put "$($script:repo)\target\native\native\xiaohu_native.dll" 'XIAOHU_NATIVE_TUNE_AT_START'
        Put "$($script:at)\game\game_scarlett_master.exe"; Put "$($script:at)\game\shaders.rpf"; Put "$($script:repo)\game_dir.txt" "$($script:at)\game"
        $script:SettingsDir = $script:repo
        & $window
    }
    # The launcher opened anew.
    $window = { $script:First = $null; $script:FirstAsked = $false; $script:Nat = $null; $script:EngineBusy = $false; $script:did = @(); $script:refuse = ''; $script:page = 'Play'; $ui.EngineFailCard.Visibility = 'Collapsed'; Stop-NativeTune }
    $mark = { "$((Read-LauncherIni $script:SettingsDir)['first_run'])" }
    $place = { Get-NativePlace (Read-VictorySettingsMap (Get-SettingsPath)) $repo }
    $make = { $p = & $place; $m = "$repo\target\native\native"; Put "$m\prepared.txt"; Put "$m\render.pack"; Put "$m\render.pack.from"; foreach ($f in 'bin', 'list') { Put "$($p.Cache)\pipelines\pc\pipelines.$f" ('x' * 100) } }
    function Get-SettingsPath { Join-Path $script:SettingsDir 'victory-settings.txt' }
    $script:k = 0; $script:ReadOnlyMode = $false; $script:Readings = $null; $script:EngineTry = $null; $script:NativeScriptReady = $true; $script:Engine = 'native'
    $SelfTest = $false; $Snapshot = ''; $CloseAfter = 0

    & $fresh
    Show-FirstRunByItself
    Say ($First -and $page -eq 'Before' -and (& $mark) -ceq 'open' -and (& $word) -ceq 'todo later todo' -and (& $step 1).Btn -ceq 'Prepare now' -and (& $step 1).On) 'a new download: the page opens by itself with its three steps'
    Put "$repo\launcher.ini" "accent=cyan`r`nmode=3`r`nfirst_run=open`r`nsomething_of_tomorrow=7`r`n"
    Close-FirstRun
    $ini = Read-LauncherIni $repo
    Say (-not $First -and $ini['first_run'] -ceq 'done' -and $ini['accent'] -ceq 'cyan' -and $ini['mode'] -ceq '3' -and $ini['something_of_tomorrow'] -ceq '7') 'closed: kept, and no other line of launcher.ini is lost'
    & $window; Show-FirstRunByItself
    Say (-not $First) 'and it never comes again by itself'
    Open-FirstRun -ByHand
    Say ([bool]$First) 'by hand it opens'
    Invoke-FirstRun 'skip1'; Close-FirstRun 'tune'
    Say ((& $mark) -ceq 'done') 'and what is done there by hand brings nothing back'
    & $window; $script:First = @{ ByHand = $false }
    foreach ($w in 'open', 'open skip1', 'open skip2', 'tune') { Set-FirstRunMark $w }
    Say ((& $mark) -ceq 'done') 'once done, no other word takes its place'

    & $fresh; Show-FirstRunByItself
    Invoke-FirstRun 'skip1'
    Say ((& $mark) -ceq 'open skip1' -and (& $word) -ceq 'skip later todo' -and -not (& $step 1).Do2) 'step 1 skipped'
    & $window; Show-FirstRunByItself
    Say ([bool]$First -and (& $word) -ceq 'skip later todo') 'the launcher closed meanwhile: a skipped step stays skipped'
    $script:First.Skip1 = $false; Set-FirstRunMark 'open'
    Say ((& $mark) -ceq 'open skip1') 'and nothing that comes after takes that back'
    Invoke-FirstRun 'skip2'
    Say ((& $mark) -ceq 'open skip1 skip2' -and (& $word) -ceq 'todo skip todo') 'step 2 skipped'
    & $window; Show-FirstRunByItself
    Say (-not $First) 'both skipped: it does not come again'

    & $fresh; Show-FirstRunByItself
    Invoke-FirstRun 'shaders'
    Say (($did -join ',') -ceq 'start shaders' -and (& $word) -ceq 'work later todo' -and -not (& $step 3).On -and (& $step 1).Btn2 -ceq $NativeEnglish.cancel) 'step 1 starts the setup alone, and no game'
    Add-NativeLine $script:Nat.State 'step 1 2 programs 340 1000'
    Say ((& $step 1).Bar -eq 34 -and (& $step 1).How -ceq '34 % of step 1 of 2') 'its progress is the setup''s'
    Invoke-FirstRun 'stop'; & $ends 'stopped'
    Say ((& $word) -ceq 'todo later todo' -and (& $step 1).Text -ceq $script:FirstRunEnglish.s_stop -and (& $step 1).Btn -ceq 'Continue') 'stopped: it goes on where it was'
    Invoke-FirstRun 'shaders'; & $ends 'fail_prepare' 'the drive is full'
    Say ((& $word) -ceq 'fail later todo' -and (& $step 1).Text -ceq 'the drive is full' -and (& $step 1).Btn -ceq 'Try again' -and (& $step 3).On) 'went wrong: why, try again, and Play still works'
    $refuse = 'folders'; Invoke-FirstRun 'shaders'; $refuse = ''
    Say ((& $word) -ceq 'fail later todo' -and (& $step 1).Text -ceq 'folders' -and -not $First.Run) 'a start that did not even begin says so too'
    Invoke-FirstRun 'shaders'; & $make; & $ends '' '' $true
    Say ((& $word) -ceq 'done later todo' -and (& $step 2).Text -ceq $script:FirstRunEnglish.t_later) 'done: and without a saved game step 2 says what to do'
    $did = @(); Invoke-FirstRun 'play'
    Say (-not $First -and (& $mark) -ceq 'tune') 'Play closes them, and step 2 waits for the first save'
    & $window; Show-FirstRunByItself
    Say (-not $First -and (& $mark) -ceq 'tune') 'no save yet: it does not come'
    Put "$((& $place).Title)\saves\u\s\v1\manifest"
    & $window; Show-FirstRunByItself
    Say ([bool]$First -and (& $word) -ceq 'done todo todo' -and (& $mark) -ceq 'done') 'with the first save it comes once more, for step 2, and that is the last time'

    Say ((Get-FirstRunPage).Title -ceq 'One step left: Tune my PC') 'and its title says that one step is left'
    Invoke-FirstRun 'skip2'
    Say ((& $mark) -ceq 'done' -and (Get-FirstRunPage).Title -ceq 'All set') 'Skip there does not take "done" back'
    & $window; Show-FirstRunByItself
    Say (-not $First) 'the launcher closed by its X after that: it does not come again'
    Open-FirstRun -Mark 'tune'; $did = @()
    Invoke-FirstRun 'tune'
    Say (($did -join ',') -ceq 'start tune 60' -and (& $word) -ceq 'done work todo') 'step 2 starts Native with Tune my PC for 60 fps'
    $script:Nat.Phase = 'run'; Show-FirstRun
    Say ((& $step 2).Text -like 'The game is open*' -and -not (& $step 2).Do -and -not (& $step 2).Do2) 'while the game measures there is nothing to press'
    $state = "$((& $place).Title)\tune-state.txt"
    Put $state "asked = $($First.Stamp)`nwhen = 2027-01-01 14-05-00`nresult = reached`ngoal = 60`nbefore = 47 39`nafter = 62 53`nchanged = 3`n"
    & $ends ''
    Say ((& $word) -ceq 'done done todo' -and (& $step 2).Text -like '*47 fps before, 62 after*Settings changed: 3.*' -and -not $env:XIAOHU_NATIVE_TUNE_AT_START) 'done: what was changed, and no later PLAY tunes again'
    Invoke-FirstRun 'play'
    & $window; Show-FirstRunByItself
    Say (-not $First -and (& $mark) -ceq 'done') 'after that it never comes again'
    Open-FirstRun -ByHand; Invoke-FirstRun 'tune'; $script:Nat.Phase = 'run'; & $ends 'fail_ended' 'the card was lost'
    Say ((& $word) -ceq 'done fail todo' -and (& $step 2).Text -like "the card was lost`n*as they were*" -and -not $env:XIAOHU_NATIVE_TUNE_AT_START) 'the game ended without a result: the one from before does not count as this one''s'
    Invoke-FirstRun 'tune'; $script:Nat.Phase = 'run'; Put $state "asked = $($First.Stamp)`nwhen = 2027-01-01 14-05-00`nresult = reached`n"
    & $ends ''
    Say ((& $word) -ceq 'done unsure todo' -and (& $step 2).Text -ceq $script:FirstRunEnglish.t_unsure) 'the game took it up and the launcher finds no result: it says that it cannot tell'
    Put $state "asked = $($First.Stamp)`nwhen = 2027-01-01 14-25-00`nresult = reached`ngoal = 60`nbefore = 47 39`nafter = 62 53`nchanged = 2`n"
    Update-FirstRunResult; Show-FirstRun
    Say ((& $word) -ceq 'done done todo' -and (& $step 2).Text -like '*Settings changed: 2.*') 'and shows it once it is there'
    Invoke-FirstRun 'tune'; $script:Nat.Phase = 'run'; Put $state "asked = $($First.Stamp)`nwhen = 2027-01-01 14-35-00`nresult = cut`n"; & $ends ''
    Say ((& $word) -ceq 'done fail todo' -and (& $step 2).Text -like '*as they were*') 'where the game itself says that it was cut off, that is known'
    Invoke-FirstRun 'tune'; $did = @(); Close-FirstRun
    Say (($did -join ',') -ceq 'panel,stop') 'closed while something is made: it is stopped, in the panel PLAY has'
    & $ends ''
    Say (-not $env:XIAOHU_NATIVE_TUNE_AT_START -and -not $First) 'and no later PLAY tunes'

    & $fresh; $script:NuOn = $false; Show-FirstRunByItself; $script:NuOn = $true
    Say (-not $First -and -not (& $mark)) 'today''s launcher shows nothing of them, and notes nothing'
    & $fresh; $page = 'Mods'; Show-FirstRunByItself
    Say ($First -and $page -eq 'Mods') 'who has gone to another page meanwhile is not taken away from it'
    Invoke-FirstRun 'shaders'; $did = @(); Show-FirstRunBehind
    Say (($did -join ',') -ceq 'panel' -and $First.Run -ceq 'shaders') 'what a step makes is shown as PLAY shows it while the page is left'
    & $fresh; $script:Engine = 'classic'; Show-FirstRunByItself
    Say (-not $First -and -not (& $mark)) 'where Classic is the engine it does not come'
    $script:Engine = 'native'
    & $fresh; Remove-Item "$repo\game_dir.txt"; Show-FirstRunByItself
    Say ($First -and -not (& $step 1).On) 'no game chosen: that comes first'
    Invoke-FirstRun 'shaders'
    Put "$repo\game_dir.txt" "$at\game"; Show-FirstRunByItself
    Say (-not $did.Count -and (& $step 1).On) 'chosen and read again: step 1 is open'

    & $fresh; Show-FirstRunByItself; & $window
    Rename-Item (Join-Path $repo 'launcher.ini') 'x.ini'; function Read-LauncherIni { @{ '?unread' = '1' } }; Show-FirstRunByItself
    Say (-not $First) 'launcher.ini held by another program: nobody knows, so it does not come'

    # ---- The places in the launcher it hangs on ----
    $text = [IO.File]::ReadAllText($guiFile)
    $hangs = @('$n.First -eq ''shaders''', 'Complete-FirstRunPart $firstOf', 'Show-FirstRunByItself', '-and $First -ne ''tune''', 'Rec.NameText.Text', 'Test-FirstRunGoesOn $tuneNow')
    Say (-not @($hangs | Where-Object { -not $text.Contains($_) }).Count) 'the launcher calls it where it has to'
} finally {
    $env:LOCALAPPDATA = $keptLocal
    Get-ChildItem Env:XIAOHU_*, Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "Env:$($_.Name)" }
    foreach ($k in $keptEnv.Keys) { [Environment]::SetEnvironmentVariable($k, $keptEnv[$k]) }
    if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
}
Write-Host $(if ($bad) { "$bad FAILED" } else { 'all ok' })
exit $(if ($bad) { 1 } else { 0 })
