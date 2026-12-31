# "Get ready": one place and one button for all that can be done before playing with Native: shaders, 30 GB of textures, 25 GB of the world, as far as this PC has the room and an SSD.
# Loaded by launcher-gui.ps1 behind textures-ahead.ps1. Pure ASCII; Windows PowerShell 5.1 and PowerShell 7. Nothing runs when this file is loaded.
#
# It has no way of its own to make anything: the shaders are `xiaohu-native setup`, the very step PLAY takes before a start, and the rest is Start-TexturesAhead, as the card "Prepare textures"
# does it. One behind the other, for both want the whole processor. Both can be broken off at any moment and go on where they were.
#   - Nothing begins by itself, neither when the launcher opens nor behind a game.
#   - PLAY is never shut. It has the shaders' step end (three seconds, then by force) and the textures' step as ever; its own setup goes on with the shaders where this one was.
#   - What the player has chosen on the card "Prepare textures" counts, also that the world's tick was taken away there. Nothing that lies there is deleted: where that would be needed, the card asks as ever.
#   - Textures and world only where Windows says that the drive is an SSD.
# With the switch on, the cards for shaders and textures are folded away behind "Single parts", with Native only.

# One-line release switch: $false = the place is not shown, and the cards are as they were.
$script:GetReadyOffered = $false

$script:GetReadyTexturesGB = 30
$script:GetReadyWorldGB = 25
$script:GetReadyLeastWorldGB = 5
$script:Ready = $null                   # what runs: Phase (look, shaders, data), Steps, and for the shaders Exe, Place, Proc, Reads, Lines, State
$script:ReadyEnd = $null                # how the last one ended: Word (done, paused, failed), Why, Note
$script:ReadyParts = $false             # whether the single parts are unfolded
$script:ReadyLook = $null               # whether the shaders are made: Shaders, First
$script:ReadyLookAt = [DateTime]::MinValue
$script:ReadyTimer = $null
$script:GetReadyEnglish = @{
    cap            = 'GET READY (NATIVE)'
    title          = 'Get ready before you play (optional)'
    about          = 'Your PC does part of the work now instead of later: a start that has shaders to make is shorter, and textures and objects are there sooner. Do not expect more fps. PLAY always works, also while this runs.'
    will           = 'Will be made: {0}.'
    part_shaders   = 'shaders'
    part_textures  = '{0} GB of textures'
    part_world     = '{0} GB of the world (models, map, collision)'
    where          = 'Textures go to {0}; 20 GB stay free there.'
    less           = 'Less than usual, because {0} has little room.'
    out_hdd        = 'Textures and world are left out: {0} is a hard disk, and from there they would come later, not sooner.'
    out_unknown    = 'Textures and world are left out: it is not certain that {0} is an SSD. You can still choose textures yourself under Single parts.'
    out_room       = 'Textures and world are left out: {0} has too little room (20 GB stay free).'
    out_have       = 'The {0} GB prepared before stay as they are.'
    out_first      = 'Shaders are made at your first PLAY, after the question about your saves.'
    save_note      = 'The world is still new: save your game first. If anything looks wrong, untick it under Single parts.'
    btn_start      = 'Get ready'
    btn_done       = 'Ready'
    btn_parts      = 'Single parts'
    btn_parts_hide = 'Hide single parts'
    pill_optional  = 'OPTIONAL'
    now_look       = 'looking at this PC'
    now_shaders    = 'shaders'
    now_data       = 'textures and world'
    prog           = '{0} %  |  {1}'
    left           = '{0} left'
    left_step      = '{0} left for this step'
    done           = 'Ready: {0} GB of textures and world lie prepared. The next start uses them.'
    done_shaders   = 'Ready: the shaders are made.'
    paused         = 'Paused. What is done stays, and Continue goes on from there.'
    paused_game    = 'Paused for the game. What is done stays.'
    shaders_failed = 'The shaders could not be made now. PLAY tries again. ({0})'
    cannot         = 'Native does not start on this PC as it is now, so nothing was made: {0}'
    play_running   = 'Getting ready ... {0} %'
    play_ready     = 'All is prepared'
    play_sub       = 'Optional: shaders, textures and world in one go.'
}
function Get-ReadyText([string]$Key, [object[]]$With = @(), [string]$Language = '') {
    $fallback = [string]$script:GetReadyEnglish[$Key]
    if (Get-Command Get-LauncherText -ErrorAction SilentlyContinue) { return (Get-LauncherText "launcher.ready.$Key" $fallback $With $Language) }
    for ($i = 0; $i -lt $With.Count; $i++) { $fallback = $fallback.Replace("{$i}", [string]$With[$i]) }
    return $fallback
}

# What fits this PC. Mode and TexturesGB (0: none), WorldGB (0: none) and WorldReqGB; Less: for want of room less than usual or than chosen; Out: why neither textures nor world:
# 'hdd', 'unknown', 'room', or 'have' (more lies there than this would make, and nothing is to go). $Picked: the player has chosen a size on the card. $Packed: and "Less room";
# $BesideBytes: so much lies there of the other kind, and goes when this one is through.
function Get-ReadyPlan {
    param([int64]$FreeBytes = -1, [int64]$UsedBytes = 0, [string]$Drive = 'unknown', [bool]$Picked = $false, [string]$Mode = 'recommended', [int]$SizeGB = 30, [bool]$WorldOn = $false, [int]$WorldGB = 25, [int64]$BesideBytes = 0, [bool]$Packed = $false, [bool]$WorldNo = $false)
    $o = @{ Mode = 'recommended'; TexturesGB = 0; WorldGB = 0; WorldReqGB = 0; Less = $false; Out = '' }
    $kind = Resolve-TexturesAheadDriveKind $Drive
    if ($kind -eq 'disk') { $o.Out = 'hdd'; return $o }
    if ($kind -ne 'ssd' -or $FreeBytes -lt 0) { $o.Out = 'unknown'; return $o }
    $there = [Math]::Max([int64]0, $UsedBytes) + [Math]::Max([int64]0, $BesideBytes)
    $room = [int][Math]::Floor(([Math]::Max([int64]0, $FreeBytes) + $there) / 1GB) - [int]$script:TexturesAheadKeepFreeGB
    $all = [int](Get-TexturesAheadAllGB $Packed)
    $want = if ($Picked) { if ($Mode -eq 'everything') { $all } else { $SizeGB } } else { [int]$script:GetReadyTexturesGB }
    $tex = $want
    if ($room -lt $want) { $tex = [int]([Math]::Floor([Math]::Min($room, $script:TexturesAheadSliderMaxGB) / 5.0) * 5); $o.Less = $true }
    if ($tex -lt [Math]::Min($want, [int]$script:TexturesAheadSliderMinGB)) { $o.Out = 'room'; $o.Less = $false; return $o }
    if ($Picked -and $Mode -eq 'everything' -and $tex -eq $want) { $o.Mode = 'everything' }
    if ($script:TexturesAheadWorld -and ($WorldOn -or -not $WorldNo)) {
        $o.WorldReqGB = if ($WorldOn) { $WorldGB } else { [int]$script:GetReadyWorldGB }
        $b = Resolve-TexturesAheadWorldBounds -RequestedGB $o.WorldReqGB -TexturesGB $tex -FreeBytes $FreeBytes -UsedBytes $there
        if ($b.EffectiveGB -ge $script:GetReadyLeastWorldGB) { $o.WorldGB = [int]$b.EffectiveGB }
        if ($o.WorldGB -lt $o.WorldReqGB) { $o.Less = $true }
    }
    $o.TexturesGB = $tex
    # (A little more than was planned lies there always.)
    if ($o.Mode -ne 'everything' -and $UsedBytes -gt ([int64]($tex + $o.WorldGB) * 1GB + 1GB)) { $o.Out = 'have'; $o.TexturesGB = 0; $o.WorldGB = 0; $o.Less = $false }
    return $o
}

# How far all of it is, 0 to 100: each step has the same share. $Steps: 'shaders', 'data'.
function Get-ReadyPercent([string[]]$Steps, [string]$Phase, [double]$StepPercent) {
    $n = @($Steps).Count; $at = [Array]::IndexOf([string[]]@($Steps), $Phase)
    if ($n -lt 1 -or $at -lt 0) { return 0 }
    return [int][Math]::Floor((100.0 * $at + [Math]::Max(0.0, [Math]::Min(100.0, $StepPercent))) / $n)
}

# What the card shows, from what is known. $S: ReadOnly, CanRun (Native's program and the game are there), Plan, Drive, UsedBytes, Run (what runs, or $null), Steps, Phase, StepPercent, StepSeconds
# (-1: not known), Stopping, End, ShadersMade ($null: not known yet), First, DataReady, Update (the line behind an update of the game), Gone (the chosen drive is not there: the words for it).
function Get-ReadyView([hashtable]$S, [string]$Lang = '') {
    $v = @{ Pill = 'pill_optional'; PillKind = 'none'; Will = ''; Note = ''; Warn = ''; Bar = $false; Percent = 0; Say = ''; Button = 'btn_start'; CanStart = $false; Pause = $false; CanPause = $false }
    $p = $S.Plan
    $shaders = -not $S.First -and $S.ShadersMade -ne $true
    $data = $p -and -not $p.Out -and -not $S.Gone
    $parts = @()
    if ($shaders) { $parts += Get-ReadyText 'part_shaders' @() $Lang }
    if ($data) {
        $parts += Get-ReadyText 'part_textures' @($p.TexturesGB) $Lang
        if ($p.WorldGB -gt 0) { $parts += Get-ReadyText 'part_world' @($p.WorldGB) $Lang }
    }
    $lines = @()
    if ($parts.Count) { $lines += Get-ReadyText 'will' @(($parts -join ', ')) $Lang }
    if ($data) { $lines += Get-ReadyText 'where' @($S.Drive) $Lang; if ($p.Less) { $lines += Get-ReadyText 'less' @($S.Drive) $Lang } }
    elseif ($S.Gone) { $lines += $S.Gone }
    elseif ($p.Out -eq 'have') { $lines += Get-ReadyText 'out_have' @((Format-TxGB $S.UsedBytes)) $Lang }
    elseif ($p.Out) { $lines += Get-ReadyText "out_$($p.Out)" @($S.Drive) $Lang }
    if ($S.First) { $lines += Get-ReadyText 'out_first' @() $Lang }
    $v.Will = $lines -join ' '
    if ($data -and $p.WorldGB -gt 0) { $v.Note = Get-ReadyText 'save_note' @() $Lang }
    if ($S.Run) {
        $v.Pill = 'pill_running'; $v.PillKind = 'accent'; $v.Bar = $true; $v.Pause = $true; $v.CanPause = -not $S.Stopping
        $v.Percent = Get-ReadyPercent $S.Steps $S.Phase $S.StepPercent
        $what = Get-ReadyText $(switch ($S.Phase) { 'shaders' { 'now_shaders' } 'data' { 'now_data' } default { 'now_look' } }) @() $Lang
        $v.Say = Get-ReadyText 'prog' @($v.Percent, $what) $Lang
        if (-not $S.Stopping -and $S.StepSeconds -ge 0 -and $S.Phase -ne 'look') {
            $last = @($S.Steps)[-1] -eq $S.Phase
            $v.Say += "  |  $(Get-ReadyText $(if ($last) { 'left' } else { 'left_step' }) @((Format-TxDuration $S.StepSeconds $Lang)) $Lang)"
        }
        return $v
    }
    # (Without shaders to make and with all data there is nothing to press.)
    $done = -not $shaders -and -not $S.Gone -and ($S.DataReady -or ($p.Out -and -not $S.First))
    $v.CanStart = -not $S.ReadOnly -and $S.CanRun -and -not $done -and ($shaders -or $data)
    if ($done) {
        $v.Pill = 'pill_ready'; $v.PillKind = 'ok'; $v.Button = 'btn_done'; $v.Note = ''
        $v.Will = if ($S.First) { Get-ReadyText 'out_first' @() $Lang } elseif ($p.Out -and $p.Out -ne 'have') { Get-ReadyText "out_$($p.Out)" @($S.Drive) $Lang } else { '' }
    }
    $e = $S.End
    if ($e -and $e.Word -eq 'paused' -and -not $done) { $v.Pill = 'pill_paused'; $v.PillKind = 'accent'; $v.Button = 'btn_continue'; $v.Say = $e.Why }
    elseif ($e -and $e.Word -eq 'failed') { $v.Pill = 'pill_error'; $v.PillKind = 'warn'; $v.Warn = $e.Why }
    elseif ($done) { $v.Say = if ($S.DataReady -or $p.Out -eq 'have') { Get-ReadyText 'done' @((Format-TxGB $S.UsedBytes)) $Lang } else { Get-ReadyText 'done_shaders' @() $Lang } }
    elseif ($S.Update) { $v.Say = $S.Update; $v.Button = 'btn_renew'; if (-not $shaders) { $v.Will = '' } }   # (Not all of it, only the rest.)
    if ($e -and $e.Note) { $v.Warn = "$($v.Warn) $($e.Note)".Trim() }
    return $v
}

# ---- In the launcher (its $ui, $repo, $scripts and functions) -------------------------------------------------------

function Test-ReadyOn { return [bool]($script:GetReadyOffered -and $script:Engine -eq 'native' -and $ui -and $ui.ReadyCard) }

# Whether the shaders are made: asked beside the window (it adds up the files of a folder), every five minutes at the most, and behind each step. Never beside a game or its start.
function Request-ReadyLook([switch]$Again) {
    if ($script:ReadOnlyMode -or $Snapshot -or $SelfTest) { return }
    if (-not $Again -and ([DateTime]::UtcNow - $script:ReadyLookAt).TotalSeconds -lt 300) { return }
    $script:ReadyLookAt = [DateTime]::UtcNow
    if (Test-TxGameRunning) { return }
    $ctx = Get-TxNativeContext
    if (-not $ctx.Exe -or -not $ctx.Place -or $ctx.Place.Trouble) { return }
    Start-Background {
        param([string]$Scripts, [string]$Exe, $Place, $Menu, [string]$GameDir)
        . (Join-Path $Scripts 'launch-checks.ps1')
        . (Join-Path $Scripts 'launcher-native.ps1')
        $s = Get-NativeSetup $Exe $Place
        # (Who is asked about their saves at the first PLAY is asked that before anything of Native is made.)
        return @{ Shaders = [bool]($s.Pack -and $s.Pipelines); First = [bool](Get-NativeFirstMeeting $Menu $Place $GameDir) }
    } @($scripts, $ctx.Exe, $ctx.Place, $ctx.Menu, $ctx.GameDir) {
        param($r, $err)
        if ($r) { $script:ReadyLook = $r; Show-TexturesAhead }
    }
}

# $Fresh: the room is asked of Windows again, and not taken from what the program said last.
function Get-ReadyNow([switch]$Fresh) {
    $ctx = Get-TxNativeContext
    $local = Get-TexturesAheadLocalInfo -Folder $ctx.Folder -CacheSsd (Get-TxCacheSsd $ctx.Folder) -Packed:$script:TxPacked
    $st = $script:TxStateLine
    $used = if (-not $Fresh -and $st -and $st.Bytes -ge 0) { [int64]$st.Bytes } else { [int64]$local.Bytes }
    $free = if (-not $Fresh -and $st -and $st.Free -ge 0) { [int64]$st.Free } else { [int64]$local.Free }
    $beside = if (-not $Fresh -and $st) { [int64]$st.Beside } else { [int64]$local.Beside }
    $drive = if ($st -and $st.Drive -and $st.Drive -ne 'unknown') { [string]$st.Drive } else { [string]$local.Drive }
    $plan = Get-ReadyPlan -FreeBytes $free -UsedBytes $used -Drive $drive -Picked $script:TxUserPicked -Mode $script:TxMode -SizeGB $script:TxSizeGB -WorldOn $script:TxWorldOn -WorldGB $script:TxWorldReqGB -BesideBytes $beside -Packed ([bool]$script:TxPacked) -WorldNo ([bool]$script:TxWorldNo)
    # (The drive that was chosen for it is not there: prepared-place.ps1. Then nothing goes to another one in its stead.)
    $gone = ''
    if ($script:PreparedPlaceOffered -and $script:PreparedNow -and $script:PreparedNow.Gone) { $plan.Out = 'gone'; $gone = Get-PlaceText 'gone' @($script:PreparedNow.Named) (Get-AskLanguage) }
    return @{ Gone = $gone; Ctx = $ctx; Plan = $plan; Used = $used; Drive = $(if ($local.DriveRoot) { $local.DriveRoot } else { '?' }); State = $st }
}

# The card, and the block below PLAY. $true: that block is ours. Called at the end of each Show-TexturesAhead, which has just made its own card visible.
function Show-Ready {
    if (-not $ui -or -not $ui.ReadyCard) { return $false }
    if (-not (Test-ReadyOn)) { $ui.ReadyCard.Visibility = 'Collapsed'; if ($script:GetReadyOffered) { $ui.ShaderCard.Visibility = 'Visible' }; return $false }
    $lang = Get-AskLanguage
    Request-ReadyLook
    $now = Get-ReadyNow
    if ($now.Gone) { $script:ReadyParts = $true }   # (Another place is chosen there.)
    $run = $script:Ready
    $alone = -not $run -and $null -ne $script:TxJob -and -not $script:TxJob.Exited   # (begun on the card of the textures)
    $s = @{ ReadOnly = $script:ReadOnlyMode; CanRun = [bool]($now.Ctx.Exe -and $now.Ctx.GameDir); Plan = $now.Plan; Drive = $now.Drive; UsedBytes = $now.Used; Run = ($run -or $alone); Steps = @('data'); Phase = 'data'
        StepPercent = 0.0; StepSeconds = -1; Stopping = $false; End = $script:ReadyEnd; ShadersMade = $(if ($script:ReadyLook) { $script:ReadyLook.Shaders } else { $null }); First = [bool]($script:ReadyLook -and $script:ReadyLook.First)
        DataReady = [bool]($now.State -and $now.State.State -eq 'ready' -and $now.State.Needs -le 0 -and ($now.Plan.WorldGB -eq 0 -or $script:TxWorldOn)); Update = ''; Gone = $now.Gone }
    if ($now.State -and (Get-Command Get-TexturesAheadUpdate -ErrorAction SilentlyContinue)) { $u = Get-TexturesAheadUpdate $now.State $lang; if ($u) { $s.Update = $u.Text } }
    if ($run) { $s.Steps = $run.Steps; $s.Phase = $run.Phase; $s.Stopping = [bool]$run.Stop }
    if ($s.Phase -eq 'shaders' -and $run.State) {
        $n = $run.State
        $s.StepPercent = if ($n.Of -gt 0) { (100.0 * ($n.Step - 1) + $n.Percent) / $n.Of } else { 0.0 }
        if ($n.Minutes -gt 0 -and -not $n.Stalled -and $n.Step -eq $n.Of) { $s.StepSeconds = 60 * $n.Minutes }
    } elseif ($s.Phase -eq 'data' -and $script:TxJob) {
        $s.Stopping = $s.Stopping -or [bool]$script:TxJob.StopRequested
        if ($script:TxJob.LastStep) { $s.StepPercent = $script:TxJob.LastStep.Percent; if ($script:TxJob.LastStep.Bytes -gt 0) { $s.StepSeconds = [int64]$script:TxJob.LastStep.Seconds } }
    }
    $v = Get-ReadyView $s $lang
    $word = { param($k) if ($script:GetReadyEnglish.ContainsKey($k)) { Get-ReadyText $k @() $lang } else { Get-TxText $k @() $lang } }
    $set = { param($name, $text) $ui[$name].Text = $text; $ui[$name].Visibility = if ($text) { 'Visible' } else { 'Collapsed' } }

    $ui.ReadyCard.Visibility = 'Visible'
    $ui.ReadyCap.Text = Get-ReadyText 'cap' @() $lang
    $ui.ReadyTitle.Text = Get-ReadyText 'title' @() $lang
    $ui.ReadyAbout.Text = Get-ReadyText 'about' @() $lang
    $ui.ReadyDot.Fill = $Brush.($v.PillKind)
    $ui.ReadyPill.Style = $ui.RootBorder.FindResource($(switch ($v.PillKind) { 'ok' { 'PillOk' } 'warn' { 'PillWarn' } 'accent' { 'PillAccent' } default { 'Pill' } }))
    $ui.ReadyPillText.Text = & $word $v.Pill
    & $set 'ReadyWill' $v.Will
    & $set 'ReadyNote' $v.Note
    & $set 'ReadySay' $v.Say
    $ui.ReadyWarnText.Text = $v.Warn
    $ui.ReadyWarnBox.Visibility = if ($v.Warn) { 'Visible' } else { 'Collapsed' }
    $ui.ReadyBar.Visibility = if ($v.Bar) { 'Visible' } else { 'Collapsed' }
    $ui.ReadyBar.Value = $v.Percent
    $ui.ReadyStartBtn.Content = & $word $v.Button
    $ui.ReadyStartBtn.IsEnabled = $v.CanStart
    $ui.ReadyStartBtn.Visibility = if ($v.Pause) { 'Collapsed' } else { 'Visible' }
    $ui.ReadyPauseBtn.Content = & $word $(if ($v.CanPause) { 'btn_stop' } else { 'btn_stopping' })
    $ui.ReadyPauseBtn.IsEnabled = $v.CanPause
    $ui.ReadyPauseBtn.Visibility = if ($v.Pause) { 'Visible' } else { 'Collapsed' }
    $ui.ReadyPartsBtn.Content = Get-ReadyText $(if ($script:ReadyParts) { 'btn_parts_hide' } else { 'btn_parts' }) @() $lang
    $ui.ShaderCard.Visibility = if ($script:ReadyParts) { 'Visible' } else { 'Collapsed' }
    if (-not $script:ReadyParts) { $ui.TexturesCard.Visibility = 'Collapsed' }
    if ($run) { $ui.TxStartBtn.IsEnabled = $false }   # (One at a time.)

    # The block below PLAY: the same in a word, and the way to this card.
    if (-not $ui.PlayTxBox) { return $true }
    $ui.PlayTxBox.Visibility = 'Visible'
    $ui.PlayTxRunRow.Visibility = if ($v.Pause) { 'Visible' } else { 'Collapsed' }
    $offer = -not $v.Pause -and $v.Button -ne 'btn_done'
    $ui.PlayTxBtn.Visibility = if ($offer) { 'Visible' } else { 'Collapsed' }
    $ui.PlayTxSub.Visibility = if ($offer -and -not ($window -and $window.ActualHeight -gt 0 -and $window.ActualHeight -lt 560)) { 'Visible' } else { 'Collapsed' }
    $ui.PlayTxReady.Visibility = if (-not $v.Pause -and -not $offer) { 'Visible' } else { 'Collapsed' }
    $ui.PlayTxRunText.Text = Get-ReadyText 'play_running' @($v.Percent) $lang
    $ui.PlayTxPauseBtn.Content = $ui.ReadyPauseBtn.Content; $ui.PlayTxPauseBtn.IsEnabled = $v.CanPause
    $ui.PlayTxBtn.Content = $ui.ReadyStartBtn.Content; $ui.PlayTxBtn.IsEnabled = -not $script:ReadOnlyMode
    $ui.PlayTxSub.Text = Get-ReadyText 'play_sub' @() $lang
    $ui.PlayTxReady.Text = Get-ReadyText 'play_ready' @() $lang
    [Windows.Automation.AutomationProperties]::SetName($ui.PlayTxBtn, [string]$ui.PlayTxBtn.Content)
    return $true
}

function Set-ReadyParts([bool]$Open) { $script:ReadyParts = $Open; Show-TexturesAhead }

function Open-ReadyCard {
    $ui.NavSystem.IsChecked = $true
    Show-Page 'System'
    try { $ui.ReadyCard.BringIntoView() } catch { }
}

function Complete-Ready([string]$Word, [string]$Why = '') {
    $note = if ($script:Ready) { "$($script:Ready.Note)" } else { '' }
    $script:Ready = $null
    $script:ReadyEnd = @{ Word = $Word; Why = $Why; Note = $note }
    if ($script:ReadyTimer) { $script:ReadyTimer.Stop() }
    if ($Why) { Set-Status $Why }
    Request-ReadyLook -Again
    Show-TexturesAhead
}

# The one button.
function Start-Ready {
    if (-not (Test-ReadyOn) -or $script:ReadOnlyMode -or $script:Ready -or ($null -ne $script:TxJob -and -not $script:TxJob.Exited)) { return }
    $lang = Get-AskLanguage
    if (Test-TxGameRunning) { Set-Status (Get-TxText 'err_game_run' @() $lang); return }
    $now = Get-ReadyNow
    if (-not $now.Ctx.Exe -or -not $now.Ctx.GameDir) { Set-Status (Get-TxText $(if ($now.Ctx.Exe) { 'err_no_game' } else { 'err_no_prog' }) @() $lang); return }
    if (-not $now.Ctx.Place -or $now.Ctx.Place.Trouble) { Set-Status "$($now.Ctx.Place.Trouble)"; return }
    $script:ReadyEnd = $null
    $steps = @()
    if (-not ($script:ReadyLook -and $script:ReadyLook.First)) { $steps += 'shaders' }
    if (-not $now.Plan.Out) { $steps += 'data' }
    if (-not $steps.Count) { Show-TexturesAhead; return }
    $script:Ready = @{ Phase = 'look'; Steps = $steps; Exe = $now.Ctx.Exe; Place = $now.Ctx.Place; Game = $now.Ctx.GameDir; Menu = $now.Ctx.Menu; Proc = $null; Reads = $null; State = $null; Stop = $false; StopAt = $null; Note = ''
        Lines = (New-Object 'System.Collections.Concurrent.ConcurrentQueue[string]') }
    if ($null -eq $script:ReadyTimer) {
        $script:ReadyTimer = New-Object Windows.Threading.DispatcherTimer
        $script:ReadyTimer.Interval = [TimeSpan]::FromMilliseconds(400)
        $script:ReadyTimer.Add_Tick({ try { Step-Ready } catch { Complete-Ready 'failed' $_.Exception.GetBaseException().Message } })
    }
    if ($steps[0] -ne 'shaders') { Start-ReadyData; return }
    Show-TexturesAhead
    # (What PLAY looks at first, beside the window: whether this PC can run Native at all, and with which card.)
    Start-Background $LookAtPc @($scripts, $repo, (Get-SettingsPath), $script:Ready.Exe, $script:Ready.Game, (Resolve-VictoryBinary), $lang) {
        param($r, $err)
        if (-not $script:Ready -or $script:Ready.Phase -ne 'look') { return }
        $lang = Get-AskLanguage
        if ($err -or -not $r.Ok) { Complete-Ready 'failed' "$(if ($err) { $err } else { $r.Why })"; return }
        # (Then nobody can play, and 55 GB for it would be a waste.)
        if ($r.Stop) { Complete-Ready 'failed' (Get-ReadyText 'cannot' @($r.Stop) $lang); return }
        Start-ReadyShaders $r
    }
}

# As PLAY tells it: only what Native's program has to know of the card.
function Get-ReadyCardWords($Look) {
    $more = @{}
    if ($Look.RadeonBeta) {
        $more['XIAOHU_NATIVE_ANY_CARD'] = '1'
        $more['XIAOHU_NATIVE_RECORD'] = 'radeon'
        if ($Look.CardCount -gt 1 -and $Look.CardName) { $more['XIAOHU_NATIVE_ADAPTER'] = $Look.CardName }
    }
    return $more
}

function Start-ReadyShaders($Look) {
    $n = $script:Ready
    $more = Get-ReadyCardWords $Look
    # (Behind a setup that took the PC down this one goes gently, as PLAY's would.)
    $mark = ''; try { $mark = "$((Read-LauncherIni $script:SettingsDir)[$NativeBuildKey])" } catch { }
    $n.Gentle = Get-NativeGentleThreads $mark $n.Menu $n.Place
    if ($n.Gentle) { $more['XIAOHU_NATIVE_PRELOAD_JOBS'] = "$($n.Gentle)" }
    $n.Phase = 'shaders'
    $n.State = New-NativeProgress
    try {
        $psi = New-NativeStart $n.Exe (Get-NativeArguments 'setup' (Get-TexturesAheadGameExe $n.Game)) $n.Place $n.Game $more $repo $n.Menu
        Set-NativeBuildMark $(if ($n.Gentle) { 'gentle' } else { 'running' })
        $n.Proc = [Diagnostics.Process]::Start($psi)
        $n.Reads = Start-ProcessLineReads $n.Proc
    } catch { Set-NativeBuildMark ''; Complete-ReadyShaders 'failed' $_.Exception.GetBaseException().Message; return }
    $script:ReadyTimer.Start()
    Show-TexturesAhead
}

# The shaders' step is over: on to the rest. That they failed keeps nobody from the rest, nor from PLAY, which tries them again.
function Complete-ReadyShaders([string]$How, [string]$Why = '') {
    $n = $script:Ready; $lang = Get-AskLanguage
    if ($n.Proc) { try { $n.Proc.Dispose() } catch { }; $n.Proc = $null }
    if ($How -eq 'stopped') { Complete-Ready 'paused' (Get-ReadyText 'paused' @() $lang); return }
    if ($How -eq 'made') { $script:ReadyLook = @{ Shaders = $true; First = $false } }
    if ($How -eq 'failed') { $n.Note = Get-ReadyText 'shaders_failed' @($Why) $lang }
    if ($n.Steps -contains 'data') { Start-ReadyData; return }
    if ($How -eq 'failed') { Complete-Ready 'failed' } else { Complete-Ready 'done' }
}

function Start-ReadyData {
    $n = $script:Ready
    # (Looked at again: the shaders have taken their room.)
    $plan = (Get-ReadyNow -Fresh).Plan
    $script:TxStateLine = $null
    if ($plan.Out) { Complete-Ready 'done'; return }
    $n.Phase = 'data'
    $script:TxMode = $plan.Mode
    if ($plan.Mode -ne 'everything') { $script:TxSizeGB = $plan.TexturesGB }
    $script:TxUserPicked = $true
    if ($plan.WorldGB -gt 0) { $script:TxWorldOn = $true; $script:TxWorldReqGB = $plan.WorldReqGB }
    $script:TxLastDone = $null; $script:TxLastStopped = $null; $script:TxLastFailed = ''
    Start-TexturesAhead
    if ($null -ne $script:TxJob) { $script:ReadyTimer.Start(); Show-TexturesAhead; return }
    # (It asks before something is deleted or more than 100 GB are made. The question stands on its own card, and its Yes goes on from there.)
    if ($script:TxConfirmKind) { $script:ReadyParts = $true; Complete-Ready 'paused' "$($ui.TxConfirmText.Text)"; try { $ui.TexturesCard.BringIntoView() } catch { }; return }
    Complete-Ready 'failed' $script:TxLastFailed
}

function Step-Ready {
    $n = $script:Ready
    if (-not $n) { if ($script:ReadyTimer) { $script:ReadyTimer.Stop() }; return }
    if ($n.Phase -eq 'shaders') {
        $over = $n.Proc.HasExited
        [void](Read-ProcessLines $n.Proc $n.Reads $n.Lines -ToEnd:$over)
        $line = ''; while ($n.Lines.TryDequeue([ref]$line)) { Add-NativeLine $n.State $line }
        Update-NativeProgressClock $n.State
        if (-not $over) {
            # (Asked to end by itself first, by force after 15 seconds: as PLAY's Stop.)
            if ($n.Stop) {
                if (-not $n.StopAt) { $n.StopAt = [DateTime]::UtcNow; if (-not (Request-NativeSetupStop $n.Exe $n.State)) { Stop-NativeTree $n.Proc } }
                elseif (([DateTime]::UtcNow - $n.StopAt).TotalSeconds -ge 15) { Stop-NativeTree $n.Proc }
            }
            Show-TexturesAhead; return
        }
        $end = Resolve-NativeSetupEnd $n.Proc.ExitCode $n.State ([bool]$n.Stop)
        Set-NativeBuildMark $(if ($n.Gentle -and $end.Action -ne 'go') { 'gentle' } else { '' })
        Complete-ReadyShaders $(switch ($end.Action) { 'go' { 'made' } 'stopped' { 'stopped' } default { 'failed' } }) $end.Why
        return
    }
    if ($n.Phase -ne 'data' -or $null -ne $script:TxJob) { return }
    $lang = Get-AskLanguage
    if ($script:TxLastDone) { Complete-Ready 'done' }
    elseif ($script:TxLastStopped) { Complete-Ready 'paused' (Format-TexturesAheadStopReason $script:TxLastStopped.Why $lang) }
    else { Complete-Ready 'failed' $script:TxLastFailed }
}

function Stop-Ready {
    $n = $script:Ready
    if (-not $n) { Stop-TexturesAhead; return }
    $n.Stop = $true
    if ($n.Phase -eq 'look') { Complete-Ready 'paused' (Get-ReadyText 'paused' @() (Get-AskLanguage)); return }
    if ($n.Phase -eq 'data') { Stop-TexturesAhead }
    Show-TexturesAhead
}

# PLAY, an update of the launcher, and its closing: at the head of Stop-TexturesAheadForGame, which then sees to the textures. The shaders' step has three seconds to clear away what the driver
# has laid down meanwhile; then it is ended by force. Its lock is free behind this, or PLAY's own setup would find it held. Never throws.
function Stop-ReadyForGame([double]$Seconds = 3) {
    $n = $script:Ready
    if (-not $n) { return }
    try {
        if ($n.Phase -eq 'shaders' -and $n.Proc) {
            if (-not $n.Proc.HasExited) { Stop-NativeSetup $n $Seconds; [void]$n.Proc.WaitForExit(2000) }
            Set-NativeBuildMark $(if ($n.Gentle) { 'gentle' } else { '' })
            $n.Proc.Dispose()
        }
    } catch { }
    try {
        $script:Ready = $null
        $script:ReadyEnd = @{ Word = 'paused'; Why = (Get-ReadyText 'paused_game' @() (Get-AskLanguage)); Note = '' }
        $script:ReadyLookAt = [DateTime]::UtcNow   # (Nobody looks beside the game's start.)
        if ($script:ReadyTimer) { $script:ReadyTimer.Stop() }
    } catch { }
}
