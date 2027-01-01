# The first steps of somebody who has just downloaded the launcher: who sees them, their states, and what they start. ASCII only, LF.
#   1. Prepare shaders   what PLAY does before the game, without the game behind it (Start-NativeGame -First 'shaders')
#   2. Tune my PC        Native's own (Start-NativeTune): the game opens by itself, measures, and goes on into the game
#   3. Play              today's PLAY
# Shown by the page "Before you play" of the new face (scripts\ui\before-play.ps1), by itself and to a new download alone: nothing of Native made, never
# played here. Whoever updates or has played has that page as it is without them. Today's launcher shows nothing of this.
# launcher.ini keeps `first_run`: nothing (never shown), 'open' (shown, not through yet; with 'skip1' and 'skip2' behind it), 'tune' (played from it, and
# Tune my PC waits for the first saved game: shown once more then), 'done'.

# The switch for step 2. $false: the steps 1 and 3 stay, and step 2 says where Tune my PC is in the game.
$script:FirstRunTuneOffered = $true
$script:FirstRunKey = 'first_run'
$script:FirstRunGoal = 60
# What stays on the drive, in GB: the shader pack 1.2, the pipelines 2.5 to 3.5 (two runs on an RTX 4070). The driver's own files are not in it.
$script:FirstRunKeepsGB = 4
$script:First = $null        # while it is open: ByHand, Run ('', shaders, tune), Skip1, Skip2, Stopped, Error1, Error2, End, Made, Game, Tune, Stamp, When, Return (it came back for step 2), Returns (it will)
$script:FirstAsked = $false  # whether it was looked at in this window already if it comes by itself
$script:FirstTimer = $null
$script:FirstRunEnglish = @{
    title      = 'Three steps to your first game'
    title_one  = 'One step left: Tune my PC'
    title_done = 'All set'
    about      = 'You can skip a step. Play works at any time.'
    close      = 'Not now'
    s_title    = 'Prepare shaders'
    s_about    = 'Makes the shaders for your graphics card, once. That takes several minutes, longer on a slow PC; the time left is shown as soon as it is known. About {0} GB must be free while it works. About {1} GB stay in use, plus the graphics driver''s own files.'
    s_btn      = 'Prepare now'
    s_done     = 'The shaders are ready.'
    s_skip     = 'Skipped. Play makes them before the game starts.'
    s_stop     = 'Stopped. What is done is kept.'
    t_title    = 'Tune my PC'
    t_about    = 'Finds the best-looking settings that reach {0} fps on this PC. The game opens by itself for it and measures for about {1} minutes; there is nothing to press. Then you are in your game and see the result.'
    t_btn      = 'Tune now'
    t_wait     = 'Begins by itself as soon as the shaders are ready.'
    t_begin    = 'The game opens by itself now.'
    t_run      = 'The game is open and measures by itself, for about {0} minutes. Please press nothing until it shows the result.'
    t_later    = 'It needs a saved game to measure in. Play until the game has saved once: this window then offers it once more. You can always start it in the game: F1 > Tune my PC.'
    t_later2   = 'It needs a saved game to measure in. Play until the game has saved once. Then start it here or in the game: F1 > Tune my PC.'
    t_ingame   = 'It cannot be started from here. You find it in the game: F1 > Tune my PC.'
    t_skip     = 'Skipped. You find it in the game at any time: F1 > Tune my PC.'
    t_changed  = 'Settings changed: {0}.'
    t_card     = 'The whole result is in the game: F1 > Tune my PC > Last result.'
    t_fail     = 'Tune my PC did not finish. Your settings are as they were. Try it again here or in the game: F1 > Tune my PC.'
    t_unsure   = 'The launcher cannot tell yet what came of it. If the game is still open, let it go on. The result is in the game: F1 > Tune my PC > Last result.'
    p_title    = 'Play'
    p_about    = 'Starts the game. You can do that now, also without the other steps.'
    p_wait     = 'Possible as soon as the step that runs now is through or stopped.'
    skip       = 'Skip'
    w_todo     = 'TO DO'
    w_work     = 'RUNNING'
    w_done     = 'DONE'
    w_skip     = 'SKIPPED'
    w_later    = 'LATER'
    w_fail     = 'DID NOT WORK'
    w_unsure   = 'NOT KNOWN YET'
    old_name   = '{0}: for the old Classic engine'
    old_note   = 'This does nothing for Native. Its own is in the game: F1 > Tune my PC.'
}
function Get-FirstRunText([string]$Key, [object[]]$With = @(), [string]$Language = '') {
    $fallback = [string]$script:FirstRunEnglish[$Key]
    if (Get-Command Get-LauncherText -ErrorAction SilentlyContinue) { return (Get-LauncherText "launcher.first.$Key" $fallback $With $Language) }
    for ($i = 0; $i -lt $With.Count; $i++) { $fallback = $fallback.Replace("{$i}", [string]$With[$i]) }
    return $fallback
}

# ---- Who sees it, and what it shows (no window) -----------------------------------------------------------------

# A new download: nothing of Native was ever made or played here, and nothing of Classic. Whatever cannot be read counts as played.
function Test-FirstRunNew([hashtable]$Ini, $Menu, $Place, [string]$Exe) {
    if (-not $Exe -or -not $Place -or $Place.Trouble -or -not $Place.Title -or -not $Place.Cache) { return $false }
    try {
        if ((Get-EngineNoted $Menu) -or ((Get-Command Test-SavedModeChoice -ErrorAction SilentlyContinue) -and (Test-SavedModeChoice $Ini))) { return $false }
        if ((Test-FileInside $Place.Title) -or (Test-FileInside (Join-Path $Place.Cache 'pipelines\pc'))) { return $false }
        $made = Join-Path (Split-Path $Exe -Parent) 'native'
        foreach ($f in 'prepared.txt', 'prepared.seen', 'render.pack.from') { if ([IO.File]::Exists((ConvertTo-LongPath (Join-Path $made $f)))) { return $false } }
        return -not (Test-HasPriorClassicState $Place)
    } catch { return $false }
}

# Whether it opens by itself. $Mark: first_run of launcher.ini. $New: Test-FirstRunNew. $Tune: Get-NativeTuneState.
function Test-FirstRunShow([string]$Mark, [string]$Engine, [bool]$New, $Tune) {
    if ($Engine -ne 'native') { return $false }
    $words = @("$Mark".Trim() -split '\s+')
    switch ($words[0]) {
        '' { return $New }
        'open' { return -not ($words -contains 'skip1' -and $words -contains 'skip2') }
        # (Once more, for the step that could not be done before the first save; not where it was done in the game meanwhile.)
        'tune' { return [bool]($script:FirstRunTuneOffered -and $Tune -and $Tune.CanRun -and $Tune.Result -in '', 'no-save') }
    }
    return $false
}

# What the run asked for with $Stamp came to: '' (nothing yet), 'ok' or 'bad'. $Before: `when` of the file as it was asked for.
function Get-FirstRunTuneEnd([hashtable]$State, [string]$Stamp, [string]$Before = '') {
    if (-not $Stamp -or "$($State['asked'])" -cne $Stamp -or -not "$($State['result'])" -or "$($State['when'])" -ceq $Before) { return '' }
    if ("$($State['result'])" -in 'reached', 'already', 'offered', 'nearest', 'nothing', 'processor', 'held', 'back') { return 'ok' }
    if ("$($State['result'])" -in 'cut', 'failed', 'no-save') { return 'bad' }
    return 'unsure'
}
# The same once the launcher takes the game to be over. Without a result of this asking nobody may say that the settings are as they were: only where the game
# never took the asking up, and nothing of it runs any more. $Held: the file is there and could not be read.
function Resolve-FirstRunTuneEnd([hashtable]$State, [string]$Stamp, [string]$Before = '', [bool]$Left = $false, [bool]$Held = $false) {
    $end = Get-FirstRunTuneEnd $State $Stamp $Before
    if ($end) { return $end }
    if ("$($State['asked'])" -cne $Stamp -and -not $Left -and -not $Held) { return 'bad' }
    return 'unsure'
}
# Whether the run goes on although the game has had no window for longer than a start of its own takes: it begins anew into the measuring and back, and a slow drive
# takes its time. Only while it has taken the asking up, has no result, and its program still works ($Quiet: seconds since its log grew or it used the processor).
function Test-FirstRunGoesOn([hashtable]$State, [string]$Stamp, [string]$Before, [string]$Reason, [bool]$Left, [double]$Quiet, [double]$Idle) {
    return [bool]($Left -and -not $Reason -and $Stamp -and "$($State['asked'])" -ceq $Stamp -and -not (Get-FirstRunTuneEnd $State $Stamp $Before) -and $Quiet -lt 120 -and $Idle -lt 1200)
}
# That in words: what it came to, how many settings it changed, and where the rest stands.
function Get-FirstRunTuneSaid([hashtable]$State, [string]$Lang = '') {
    $say = @(Get-NativeTuneSaid $State $Lang)
    $count = 0
    if ("$($State['result'])" -in 'reached', 'nearest' -and [int]::TryParse("$($State['changed'])", [ref]$count) -and $count -gt 0) { $say += Get-FirstRunText 't_changed' @($count) $Lang }
    return (($say + (Get-FirstRunText 't_card' @() $Lang)) -join ' ')
}

# The three steps from what is known. $S: Game (the folder is known), Run ('', shaders, tune), Phase (look, setup, run), Made (the shaders are there), Skip1, Skip2,
# Stopped, Error1, Error2, End ('', ok, bad, unsure), EndSaid, CanTune, HasSave, Built, NeedGB, Minutes, Progress (What, How, Percent), Stopping.
# Returns (it comes once more by itself after the first save). Each step: Word (todo, work, done, skip, later, fail, unsure), Text, How, Bar (-1: none), Do and Btn (the main button; '' none), Do2 and Btn2 (the quiet one), On.
function Get-FirstRunView([hashtable]$S, [string]$Lang = '') {
    $t = { param($k, $w = @()) Get-FirstRunText $k $w $Lang }
    $n = { param($k) Get-NativeText $k @() $Lang }
    $busy = [bool]$S.Run
    $free = $S.Game -and -not $busy
    $step = { param($title) @{ Title = (& $t $title); Word = 'todo'; Text = ''; How = ''; Bar = -1; Do = ''; Btn = ''; Do2 = ''; Btn2 = ''; On = [bool]$free; On2 = (-not $busy); Main = $false } }
    $stop = { param($x) $x.Do2 = 'stop'; $x.Btn2 = & $n $(if ($S.Stopping) { 'stopping' } else { 'cancel' }); $x.On2 = -not $S.Stopping }

    $a = & $step 's_title'
    $a.Do = 'shaders'; $a.Btn = & $t 's_btn'
    if ($S.Made) { $a.Word = 'done'; $a.Text = & $t 's_done'; $a.Do = '' }
    elseif ($busy -and $S.Phase -ne 'run') {
        $a.Word = 'work'; $a.Do = ''
        $a.Text = "$($S.Progress.What)"; $a.How = "$($S.Progress.How)"; $a.Bar = [double]$S.Progress.Percent
        & $stop $a
    }
    elseif ($S.Error1) { $a.Word = 'fail'; $a.Text = $S.Error1; $a.Btn = & $n 'again'; $a.Do2 = 'skip1' }
    elseif ($S.Skip1) { $a.Word = 'skip'; $a.Text = & $t 's_skip' }
    else {
        $a.Text = & $t 's_about' @($S.NeedGB, $script:FirstRunKeepsGB); $a.Do2 = 'skip1'
        if ($S.Stopped) { $a.Text = & $t 's_stop'; $a.Btn = Get-LauncherText 'launcher.tx.btn_continue' 'Continue' @() $Lang }
    }

    $b = & $step 't_title'
    $b.Do = 'tune'; $b.Btn = & $t 't_btn'
    $can = $script:FirstRunTuneOffered -and $S.CanTune
    if ($S.Run -eq 'tune') {
        $b.Word = 'work'; $b.Do = ''
        $b.Text = if ($S.Phase -eq 'run') { & $t 't_run' @($S.Minutes) } elseif ($S.Made) { & $t 't_begin' } else { & $t 't_wait' }
        if ($S.Phase -ne 'run' -and $S.Made) { & $stop $b }
    }
    elseif ($S.End -eq 'ok') { $b.Word = 'done'; $b.Text = $S.EndSaid; $b.Do = '' }
    elseif ($S.End -eq 'unsure') {
        $b.Word = 'unsure'; $b.Text = (@($S.Error2, (& $t 't_unsure')) | Where-Object { $_ }) -join "`n"; $b.Do2 = 'skip2'
        if ($can) { $b.Btn = & $n 'again' } else { $b.Do = '' }
    }
    elseif ($S.End -eq 'bad' -or $S.Error2) {
        $b.Word = 'fail'; $b.Text = (@($S.Error2, (& $t 't_fail')) | Where-Object { $_ }) -join "`n"; $b.Do2 = 'skip2'
        if ($can) { $b.Btn = & $n 'again' } else { $b.Do = '' }
    }
    elseif ($S.Skip2) { $b.Word = 'skip'; $b.Text = & $t 't_skip'; if (-not $can) { $b.Do = '' } }
    elseif ($can) { $b.Text = & $t 't_about' @($script:FirstRunGoal, $S.Minutes); $b.Do2 = 'skip2' }
    # (No saved game to measure in: that is how every new player begins.)
    elseif ($script:FirstRunTuneOffered -and $S.Built -and -not $S.HasSave) { $b.Word = 'later'; $b.Text = & $t $(if ($S.Returns) { 't_later' } else { 't_later2' }); $b.Do = ''; $b.Do2 = 'skip2' }
    else { $b.Word = 'later'; $b.Text = & $t 't_ingame'; $b.Do = '' }

    $c = & $step 'p_title'
    $c.Do = 'play'; $c.Btn = & $t 'p_title'; $c.Text = & $t $(if ($busy) { 'p_wait' } else { 'p_about' })

    foreach ($x in $a, $b) { if ($x.Do2 -like 'skip?') { $x.Btn2 = & $t 'skip' } }
    # The one to press next.
    foreach ($x in $a, $b, $c) { if ($free -and $x.Do -and ($x.Word -in 'todo', 'fail')) { $x.Main = $true; break } }
    return @($a, $b, $c)
}

# ---- In the launcher (its $ui, $repo and functions) -------------------------------------------------------------

# The page that shows them, asked for a refresh. (Without the new face there is none.)
function Show-FirstRun { if (Get-Command Request-NuRefresh -ErrorAction SilentlyContinue) { Request-NuRefresh 'Before' } }

# Only what the first steps wrote down about themselves, and nothing where they were opened by hand.
function Set-FirstRunMark([string]$Word) {
    if ($script:ReadOnlyMode -or ($script:First -and $script:First.ByHand)) { return }
    try {
        $h = Read-LauncherIni $script:SettingsDir
        $was = @("$($h[$script:FirstRunKey])".Trim() -split '\s+')
        # (What is done or skipped stays so, whatever comes after it.)
        if ($was[0] -eq 'done') { return }
        $now = @($Word -split '\s+')
        if ($now[0] -eq 'open') { $Word = (@('open') + @('skip1', 'skip2' | Where-Object { $now -contains $_ -or $was -contains $_ })) -join ' ' }
        elseif ($now[0] -eq 'tune' -and $was -contains 'skip2') { $Word = 'done' }
        if (($was -join ' ') -ceq $Word) { return }
        $h[$script:FirstRunKey] = $Word
        Write-LauncherIni $script:SettingsDir $h
    } catch { }
}

# What is there now: read as they open, when a step is over and when this PC was read again. Not at each refresh.
function Update-FirstRunFacts {
    $f = $script:First
    if (-not $f) { return }
    $f.Game = Test-GameDir (Get-NativeGameDir)
    $f.Made = $false; $f.Tune = $null; $f.NeedGB = '?'
    $exe = Get-NativeExe $repo
    $place = Get-NativePlace (Read-VictorySettingsMap (Get-SettingsPath)) $repo
    if (-not $exe -or $place.Trouble) { return }
    $setup = Get-NativeSetup $exe $place
    $f.Made = [bool]($setup.Pack -and ($setup.Pipelines -or $setup.Look))
    $f.NeedGB = Format-NativeGB ($setup.NeedMB + $setup.DriverMB)
    $f.Place = $place
    $f.Tune = Get-NativeTuneState $repo $place 0 (Get-AskLanguage)
}

function Open-FirstRun([switch]$ByHand, [string]$Mark = '') {
    if ($script:EngineBusy) { return }
    $words = @("$Mark".Trim() -split '\s+')
    $script:First = @{ ByHand = [bool]$ByHand; Run = ''; Skip1 = ($words -contains 'skip1'); Skip2 = ($words -contains 'skip2'); Stopped = $false; Error1 = ''; Error2 = ''; End = ''; EndSaid = ''
        Made = $false; Game = $false; Tune = $null; Place = $null; NeedGB = '?'; Stamp = ''; When = ''
        Return = ($words[0] -eq 'tune'); Returns = (-not $ByHand -and $words[0] -ne 'tune') }
    Update-FirstRunFacts
}

# At the end of each reading of this PC: by itself, once in a window, and only where the new face is the one on screen.
function Show-FirstRunByItself {
    if ($script:First) { if (-not $script:First.Run) { Update-FirstRunFacts; Update-FirstRunResult; Show-FirstRun }; return }
    if (-not $script:NuOn -or $script:FirstAsked -or $script:ReadOnlyMode -or $SelfTest -or $Snapshot -or $CloseAfter -gt 0 -or $script:EngineTry -or $script:EngineBusy -or -not $script:NativeScriptReady) { return }
    $script:FirstAsked = $true
    $ini = Read-LauncherIni $script:SettingsDir
    # (Another program held launcher.ini: then nobody knows whether they were through already.)
    if ($ini.ContainsKey('?unread')) { return }
    $mark = "$($ini[$script:FirstRunKey])"
    if ($script:Engine -ne 'native' -or $mark -eq 'done') { return }
    $menu = Read-VictorySettingsMap (Get-SettingsPath)
    $place = Get-NativePlace $menu $repo
    $tune = if ($mark -eq 'tune') { Get-NativeTuneState $repo $place 0 (Get-AskLanguage) } else { $null }
    if (-not (Test-FirstRunShow $mark $script:Engine (Test-FirstRunNew $ini $menu $place (Get-NativeExe $repo)) $tune)) { return }
    Open-FirstRun -Mark $mark
    # (The second time is the last one, whatever is pressed.)
    Set-FirstRunMark $(if ($mark -eq 'tune') { 'done' } elseif ($mark) { $mark } else { 'open' })
    # (Not away from a page the player has gone to meanwhile: PLAY leads there.)
    if ((Get-NuPage) -in 'Play', 'Before') { Show-NuPage 'Before' }
}

function Get-FirstRunNow {
    $f = $script:First; $n = $script:Nat; $lang = Get-AskLanguage
    $p = @{ What = ''; How = ''; Percent = 0.0 }
    if ($n -and $f.Run) {
        $x = Get-NativeProgressText $n.State $lang
        $p = @{ What = $x.What; How = (@($x.How, $(if ($n.State.Note -or $n.State.Stalled) { $x.About })) | Where-Object { $_ }) -join ' '; Percent = $n.State.Percent }
        # (A fetch of files before the setup says so in the line of today's panel.)
        if ($n.Phase -eq 'look' -and $ui.NatStep.Text) { $p.What = [string]$ui.NatStep.Text }
    }
    return @{ Game = $f.Game; Run = $f.Run; Phase = $(if ($n) { [string]$n.Phase } else { 'look' }); Made = $f.Made; Skip1 = $f.Skip1; Skip2 = $f.Skip2; Stopped = $f.Stopped; Error1 = $f.Error1; Error2 = $f.Error2
        End = $f.End; EndSaid = $f.EndSaid; CanTune = [bool]($script:Engine -eq 'native' -and $f.Tune -and $f.Tune.CanRun); HasSave = [bool]($f.Tune -and $f.Tune.HasSave); Built = [bool]($script:Engine -eq 'native' -and $f.Tune -and $f.Tune.Built)
        NeedGB = $f.NeedGB; Minutes = $NativeTuneMinutes; Progress = $p; Stopping = [bool]($n -and $n.Stop); Return = $f.Return; Returns = $f.Returns }
}

# For the page: its title, the line below it, and the steps with their words. $Now: made-up facts.
function Get-FirstRunPage([hashtable]$Now = $null) {
    $s = if ($Now) { $Now } else { Get-FirstRunNow }
    $lang = Get-AskLanguage
    $steps = @(foreach ($v in @(Get-FirstRunView $s $lang)) { $v.State = if ($v.Do -eq 'play') { '' } else { Get-FirstRunText "w_$($v.Word)" @() $lang }; $v })
    return @{ Title = (Get-FirstRunText $(if (-not $s.Return) { 'title' } elseif ($s.End -eq 'ok' -or $s.Skip2) { 'title_done' } else { 'title_one' }) @() $lang); About = $(if ($s.Run -or -not $s.Game) { '' } else { Get-FirstRunText 'about' @() $lang }); Close = (Get-FirstRunText 'close' @() $lang); Steps = $steps }
}

# Step 1 or 2. What PLAY looks at before it starts Native comes first here too.
function Start-FirstRunPart([string]$What) {
    $f = $script:First
    if (-not $f -or $f.Run -or $script:EngineBusy -or $script:ReadOnlyMode -or -not $f.Game) { return }
    if (-not (Test-PlaythroughReady) -or -not (Confirm-ClearLeftoverGameProcesses)) { return }
    Stop-TexturesAheadForGame -WaitMs 3000 -KillOnTimeout
    $f.Stopped = $false; $f.Error1 = ''; $f.Error2 = ''; $f.End = ''
    if ($What -eq 'tune') {
        $f.Skip2 = $false
        $f.When = "$((Read-NativeTuneFile (Join-Path $f.Place.Title 'tune-state.txt'))['when'])"
        $f.Stamp = @("$(Start-NativeTune $script:FirstRunGoal)" -split ' ')[-1]
        if (-not $f.Stamp) { return }
    } else { $f.Skip1 = $false; Stop-NativeTune }
    $f.Run = $What
    Start-NativeGame -First $What
    if (-not $script:EngineBusy -and $script:First -and $script:First.Run) {
        # (It did not even begin: no game, folders that are not clear, or a No.)
        Stop-NativeTune
        $f.Run = ''
        if ($ui.EngineFailCard.Visibility -eq 'Visible') { if ($What -eq 'tune') { $f.Error2 = [string]$ui.EngineFailText.Text } else { $f.Error1 = [string]$ui.EngineFailText.Text } }
        Update-FirstRunFacts
    }
    Show-FirstRun
}

# A run nobody could tell the end of: looked at again at each reading and as the page opens.
function Update-FirstRunResult {
    $f = $script:First
    if (-not $f -or $f.Run -or $f.End -ne 'unsure' -or -not $f.Place) { return }
    $state = Read-NativeTuneFile (Join-Path $f.Place.Title 'tune-state.txt')
    $end = Get-FirstRunTuneEnd $state $f.Stamp $f.When
    if ($end -notin 'ok', 'bad') { return }
    $f.End = $end; $f.Error2 = ''
    if ($end -eq 'ok') { $f.EndSaid = Get-FirstRunTuneSaid $state (Get-AskLanguage) }
}

# A start of Native that belonged to a step is over (Stop-NativeStart). $Start: that start; $Title and $Why as there; $Prepared: the shaders are made and no game was wanted.
function Complete-FirstRunPart($Start, [string]$Title = '', [string]$Why = '', [switch]$Prepared) {
    # (Whatever came of it, no later PLAY of this window tunes.)
    if ($Start.First -eq 'tune') { Stop-NativeTune }
    $f = $script:First
    if (-not $f) { return }
    $f.Run = ''
    try { Update-FirstRunFacts } catch { }
    $bad = if ($Title -and $Title -ne 'stopped') { if ($Why) { $Why } else { Get-NativeText 'fail_unknown' @() (Get-AskLanguage) } } else { '' }
    if ($Start.First -eq 'tune' -and $Start.Phase -eq 'run') {
        $file = Join-Path $Start.Place.Title 'tune-state.txt'
        $state = Read-NativeTuneFile $file
        $left = [bool]@(Get-NativeProcesses "$($Start.Exe)" | Where-Object { -not $_.Starter }).Count
        $f.End = Resolve-FirstRunTuneEnd $state $f.Stamp $f.When $left ([IO.File]::Exists($file) -and -not $state.Count)
        if ($f.End -eq 'ok') { $f.EndSaid = Get-FirstRunTuneSaid $state (Get-AskLanguage) } else { $f.Error2 = $bad }
    }
    # (Its own program says that all is made: no second opinion.)
    elseif ($Prepared) { $f.Made = $true }
    elseif ($bad) { if ($f.Made) { $f.Error2 = $bad } else { $f.Error1 = $bad } }
    else { $f.Stopped = $true }
    Show-FirstRun
}

function Set-FirstRunSkip([string]$Which) {
    $f = $script:First
    if (-not $f -or $f.Run) { return }
    $f[$Which] = $true
    if ($Which -eq 'Skip1') { $f.Error1 = '' } else { $f.Error2 = ''; $f.End = '' }
    Set-FirstRunMark ((@('open') + @($(if ($f.Skip1) { 'skip1' }), $(if ($f.Skip2) { 'skip2' }) | Where-Object { $_ })) -join ' ')
    Show-FirstRun
}

# What a step makes goes on while the player looks at another page: then it is shown as PLAY shows it, over the page, with its Stop.
function Show-FirstRunBehind {
    $f = $script:First
    if (-not $f -or -not $f.Run -or -not $script:Nat -or $script:Nat.Phase -eq 'run') { return }
    $was = $f.Run; $f.Run = ''
    try { Show-NativePanel (Get-AskLanguage) } finally { $f.Run = $was }
}

# Through for good. What is being prepared is stopped and kept; a game that runs is let alone.
function Close-FirstRun([string]$Mark = 'done') {
    $f = $script:First
    if (-not $f) { return }
    Set-FirstRunMark $Mark
    $script:First = $null
    if ($f.Run -and $script:Nat -and $script:Nat.Phase -ne 'run') { Show-NativePanel (Get-AskLanguage); Stop-NativePreparing }
}

# The mark PLAY leaves: without a saved game step 2 could not be done yet, and it is offered once more, unless it was skipped.
function Get-FirstRunPlayMark {
    $f = $script:First
    $waits = $script:FirstRunTuneOffered -and -not $f.Skip2 -and -not $f.End -and $f.Tune -and $f.Tune.Built -and -not $f.Tune.HasSave
    return $(if ($waits) { 'tune' } else { 'done' })
}

# A button of a step. 'play' only closes them: the page starts the game, for it knows what else is ticked there.
function Invoke-FirstRun([string]$Do) {
    $f = $script:First
    if (-not $f) { return }
    switch ($Do) {
        'shaders' { Start-FirstRunPart 'shaders' }
        'tune' { Start-FirstRunPart 'tune' }
        'skip1' { Set-FirstRunSkip 'Skip1' }
        'skip2' { Set-FirstRunSkip 'Skip2' }
        'stop' { Stop-NativePreparing; Show-FirstRun }
        'play' { if (-not $f.Run) { Close-FirstRun (Get-FirstRunPlayMark) } }
    }
}

# Made-up facts for a picture or a test of each state (the page's shots).
function Get-FirstRunSample([string]$Name) {
    $s = @{ Game = $true; Run = ''; Phase = 'look'; Made = $false; Skip1 = $false; Skip2 = $false; Stopped = $false; Error1 = ''; Error2 = ''; End = ''; EndSaid = ''; CanTune = $false; HasSave = $false; Built = $true
        NeedGB = '15'; Minutes = $NativeTuneMinutes; Progress = @{ What = ''; How = ''; Percent = 0.0 }; Stopping = $false; Return = $false; Returns = $true }
    $lang = Get-AskLanguage
    if ($Name -like 'tune-*') { $s.Made = $true; $s.CanTune = $true; $s.HasSave = $true; $s.Return = $true }
    switch ($Name) {
        'shaders-work' {
            $p = New-NativeProgress; $p.Step = 2; $p.Of = 2; $p.Label = 'build-pipelines'; $p.Percent = 41.0; $p.Minutes = 6
            $x = Get-NativeProgressText $p $lang
            $s.Run = 'shaders'; $s.Phase = 'setup'; $s.Progress = @{ What = $x.What; How = $x.How; Percent = 41.0 }
        }
        'shaders-stopped' { $s.Stopped = $true }
        'shaders-failed' { $s.Error1 = Get-NativeText 'no_room' @('C', '15', '6') $lang }
        'shaders-skipped' { $s.Skip1 = $true }
        'shaders-done' { $s.Made = $true }
        'tune-work' { $s.Run = 'tune'; $s.Phase = 'run' }
        'tune-done' { $s.End = 'ok'; $s.EndSaid = Get-FirstRunTuneSaid @{ result = 'reached'; goal = '60'; before = '47 39'; after = '62 53'; changed = '3'; when = '2027-01-01 14-05-00' } $lang }
        'tune-failed' { $s.End = 'bad' }
        'tune-unsure' { $s.End = 'unsure' }
        'tune-skipped' { $s.Skip2 = $true }
    }
    return $s
}
