# The new face of the Xiaohu launcher: the page between Play and the game. Loaded by scripts\ui\frame.ps1. ASCII only.
# Rules: scripts\tests\ui\CONTRACT.md. What it must look like: spec.md, 6 (pictures 02 to 05).
#
# Two things to choose before the game: "Get the world ready" (textures, models, map and collision laid out on the
# drive ahead of time: today's Start-TexturesAhead, sized as today's Get-ReadyPlan reckons it for this drive) and
# "Tune for your PC" (Native's own search for settings). Then one big button that does what is ticked and plays, a
# quiet "Just play", and "Remember my choice". What is there already is said and not asked; what cannot help on this
# drive is said in one sentence and not offered. Every GB on the page is this PC's own; where today's functions know
# no number yet (how long it takes), none is said.
#
# The page makes nothing by itself: it sets today's choice (Set-TexturesAheadChoice, Set-TexturesAheadWorld), starts
# today's preparing (Start-TexturesAhead) and today's PLAY (Start-Game). Notes: scripts\tests\ui\notes-play.md.

# (What a new download sees here in place of the two ticks.)
. (Join-Path $PSScriptRoot 'before-first.ps1')

$script:NuBeforeState = @{
    World = $null; Size = 0; Tune = $null; Goal = ''; Remember = $null   # what the player chose on the page ($null, 0, '': not yet)
    Saved = $null                                                        # what launcher.ini remembers, read when the page opens
    Waits = $false                                                       # the big button was pressed: the game starts when the preparing is through
    Ask = $false                                                         # opened to change the choice: asked although it is remembered
    Confirmed = ''; Stamp = ''; View = ''; Applied = 0
    Read = $null; ReadAt = [datetime]::MinValue                          # today's state as it was read last (the drive is looked at every few seconds, not twice a second)
    Facts = $null                                                        # made-up facts for a test or a picture (CONTRACT.md, 10)
}

Add-NuEnglish @{
    'before.title'           = 'Before you play'
    'before.sub.wait'        = 'Looking at this PC ...'
    'before.sub.two'         = 'Two things that can help. Choose, then play.'
    'before.sub.one'         = 'One thing that can help. Choose, then play.'
    'before.sub.none'        = 'Nothing is left to get ready.'
    'before.nogame'          = 'The game was not found on this PC.'
    'before.nogame.btn'      = 'Choose the folder'
    'before.world'           = 'Get the world ready'
    'before.world.get'       = 'Can make driving smoother, above all on processors with 8 cores or fewer.'
    'before.world.rec'       = 'Recommended for your processor'
    'before.world.cost'      = 'Takes {0} GB on drive {1}: {2} GB of textures and {3} GB of models, map and collision. {4} GB are free there now.'
    'before.world.cost.tex'  = 'Takes {0} GB of textures on drive {1}. {2} GB are free there now.'
    'before.world.have'      = '{0} GB of it are there already.'
    'before.world.time'      = 'How long it takes is shown once it runs.'
    'before.world.how'       = 'How much'
    'before.world.size'      = '{0} GB'
    'before.world.all'       = 'Everything, about {0} GB'
    'before.world.mark'      = 'Suggested for this drive: {0} GB.'
    'before.world.fine'      = 'What the game needs most comes first. {0} GB always stay free on the drive. You can pause it or delete it at any time.'
    'before.done'            = 'Ready already: {0} GB of the world lie prepared on drive {1}.'
    'before.out.hdd'         = 'Getting the world ready is left out: drive {0} is a hard disk, and there it would not help.'
    'before.out.room'        = 'Getting the world ready is left out: drive {0} has too little room for it ({1} GB always stay free).'
    'before.out.unknown'     = 'Getting the world ready is left out: it is not certain that drive {0} is an SSD.'
    'before.tune'            = 'Tune for your PC'
    'before.tune.get'        = 'Finds the best-looking settings that reach your goal on this PC.'
    'before.tune.cost'       = 'Takes a few minutes. The game drives a short way by itself; there is nothing to press.'
    'before.tune.aim'        = 'Aim for'
    'before.tune.goal60'     = '60 fps'
    'before.tune.screen'     = 'The rate of my screen, {0} fps'
    'before.tune.picture'    = 'Best picture, 40 fps at least'
    'before.tune.fine'       = 'Afterwards it shows what it changed. One click takes it back.'
    'before.tune.ingame'     = 'It starts in the game, in its menu: Tune my PC.'
    'before.also'            = 'The first start also prepares the game for your graphics card. That takes some minutes, once, and it shows how far it is.'
    'before.go.both'         = 'Get ready and play'
    'before.go.world'        = 'Get the world ready and play'
    'before.go.tune'         = 'Tune and play'
    'before.go.play'         = 'Play'
    'before.go.sub.world'    = '{0} GB are made on drive {1}. Then the game starts by itself.'
    'before.go.sub.both'     = '{0} GB are made on drive {1}. Then the game starts by itself and tunes itself first.'
    'before.go.sub.tune'     = 'The game starts, tunes itself and goes on into your game.'
    'before.just'            = 'Just play'
    'before.sixty'           = '"60 fps" is on. {0}'
    'before.remember'        = 'Remember my choice'
    'before.remember.said'   = 'Play then starts at once. You change it under Settings, in the row Before you play.'
    'before.run.title'       = 'Getting ready'
    'before.run.sub'         = 'Nothing to press. The game starts by itself.'
    'before.run.sub.own'     = 'Nothing to press. It goes on while this window is open.'
    'before.run.step'        = 'Step {0} of {1}'
    'before.run.world'       = 'Getting the world ready'
    'before.run.say'         = '{0} of {1} GB'
    'before.run.looking'     = 'Looking at what is there ...'
    'before.run.left'        = 'About {0} left.'
    'before.run.paused'      = 'Paused. What is done stays, and Continue goes on from there.'
    'before.run.use'         = 'You can keep using the PC. It is quicker if you do not.'
    'before.run.next'        = 'Then: Tune for your PC. After that you are in your game.'
    'before.run.anyway.said' = 'Play anyway uses what is ready so far; the rest goes on next time.'
    'before.run.pause'       = 'Pause'
    'before.run.pausing'     = 'Pausing ...'
    'before.run.continue'    = 'Continue'
    'before.run.anyway'      = 'Play anyway'
    'before.confirm'         = 'More than 100 GB would be made, or something that lies there would be made anew. Go on?'
    'before.confirm.yes'     = 'Yes, go on'
    'before.confirm.no'      = 'No'
    'before.hint.go'         = 'Go on'
    'before.hint.pause'      = 'Pause or play anyway'
}

function Get-NuBeforeXaml {
    $page = @'
<Grid x:Name="NuBeforeRoot">
  <ScrollViewer x:Name="NuBeforeScroll" Margin="-12,-12,-16,-12" VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled" Focusable="False">
    <StackPanel Style="{StaticResource NuPageBody}">
      <TextBlock x:Name="NuBeforeTitle" Style="{StaticResource NuH1}" Text="@@before.title@@"/>
      <TextBlock x:Name="NuBeforeSub" Style="{StaticResource NuMuted}" Margin="0,2,0,16" Text="@@before.sub.wait@@"/>

      <Border x:Name="NuBeforeNoGame" Style="{StaticResource NuCardWarn}" Margin="0,0,0,14" Visibility="Collapsed">
        <StackPanel>
          <TextBlock Style="{StaticResource NuBody}" FontSize="19" Text="@@before.nogame@@"/>
          <Button x:Name="NuBeforeFolderBtn" Style="{StaticResource NuBtnAccent}" Content="@@before.nogame.btn@@" HorizontalAlignment="Left" Margin="0,14,0,0"/>
        </StackPanel>
      </Border>

@@FIRST@@
      <StackPanel x:Name="NuBeforeAskPanel" Visibility="Collapsed">
        <Border x:Name="NuBeforeDone" Style="{StaticResource NuCard}" Padding="20,13" Margin="0,0,0,14" Visibility="Collapsed">
          <TextBlock x:Name="NuBeforeDoneText" Style="{StaticResource NuBody}" Foreground="{StaticResource NuOk}"/>
        </Border>
        <Border x:Name="NuBeforeOut" BorderBrush="{StaticResource NuLine2}" BorderThickness="1" CornerRadius="14" Padding="20,13" Margin="0,0,0,14" Visibility="Collapsed">
          <TextBlock x:Name="NuBeforeOutText" Style="{StaticResource NuMuted}" FontSize="15.5"/>
        </Border>
        <UniformGrid x:Name="NuBeforeCards" Columns="2">
          <Border x:Name="NuBeforeWorld" Style="{StaticResource NuCard}" Margin="0,0,9,0">
            <StackPanel>
              <CheckBox x:Name="NuBeforeWorldTick" Style="{StaticResource NuCheck}" FontSize="22" FontWeight="Bold" Content="@@before.world@@"/>
              <TextBlock x:Name="NuBeforeWorldRec" Style="{StaticResource NuCaps}" Foreground="{StaticResource NuAccentLight}" Margin="28,2,0,0" Text="@@before.world.rec@@" Visibility="Collapsed"/>
              <TextBlock Style="{StaticResource NuBody}" Margin="0,10,0,4" Text="@@before.world.get@@"/>
              <TextBlock x:Name="NuBeforeWorldCost" Style="{StaticResource NuMuted}"/>
              <TextBlock Style="{StaticResource NuMuted}" Text="@@before.world.time@@"/>
@@WORLDPLACE@@
              <StackPanel x:Name="NuBeforeWorldMore">
              <TextBlock Style="{StaticResource NuCaps}" Margin="0,12,0,6" Text="@@before.world.how@@"/>
              <WrapPanel>
                <RadioButton x:Name="NuBeforeSize10" Style="{StaticResource NuChoice}" GroupName="NuBeforeSize" Margin="0,0,8,8"/>
                <RadioButton x:Name="NuBeforeSize20" Style="{StaticResource NuChoice}" GroupName="NuBeforeSize" Margin="0,0,8,8"/>
                <RadioButton x:Name="NuBeforeSize30" Style="{StaticResource NuChoice}" GroupName="NuBeforeSize" Margin="0,0,8,8"/>
                <RadioButton x:Name="NuBeforeSizeAll" Style="{StaticResource NuChoice}" GroupName="NuBeforeSize" Margin="0,0,8,8"/>
              </WrapPanel>
              <TextBlock x:Name="NuBeforeWorldMark" Style="{StaticResource NuMuted}" FontSize="13.5" Foreground="{StaticResource NuAccentLight}"/>
              <TextBlock x:Name="NuBeforeWorldFine" Style="{StaticResource NuMuted}" FontSize="13.5" Margin="0,6,0,0"/>
              </StackPanel>
            </StackPanel>
          </Border>
          <Border x:Name="NuBeforeTune" Style="{StaticResource NuCard}" Margin="9,0,0,0">
            <StackPanel>
              <CheckBox x:Name="NuBeforeTuneTick" Style="{StaticResource NuCheck}" FontSize="22" FontWeight="Bold" Content="@@before.tune@@"/>
              <TextBlock x:Name="NuBeforeTuneName" Style="{StaticResource NuH2}" FontSize="22" Text="@@before.tune@@" Visibility="Collapsed"/>
              <TextBlock Style="{StaticResource NuBody}" Margin="0,10,0,4" Text="@@before.tune.get@@"/>
              <TextBlock Style="{StaticResource NuMuted}" Text="@@before.tune.cost@@"/>
              <StackPanel x:Name="NuBeforeTuneGoals">
                <TextBlock Style="{StaticResource NuCaps}" Margin="0,12,0,6" Text="@@before.tune.aim@@"/>
                <WrapPanel>
                  <RadioButton x:Name="NuBeforeGoal60" Style="{StaticResource NuChoice}" GroupName="NuBeforeGoal" Margin="0,0,8,8" Content="@@before.tune.goal60@@"/>
                  <RadioButton x:Name="NuBeforeGoalScreen" Style="{StaticResource NuChoice}" GroupName="NuBeforeGoal" Margin="0,0,8,8"/>
                  <RadioButton x:Name="NuBeforeGoalPicture" Style="{StaticResource NuChoice}" GroupName="NuBeforeGoal" Margin="0,0,8,8" Content="@@before.tune.picture@@"/>
                </WrapPanel>
                <TextBlock Style="{StaticResource NuMuted}" FontSize="13.5" Margin="0,6,0,0" Text="@@before.tune.fine@@"/>
              </StackPanel>
              <WrapPanel x:Name="NuBeforeTuneInGame" Margin="0,12,0,0" Visibility="Collapsed">
                <TextBlock x:Name="NuBeforeTuneWhy" Style="{StaticResource NuMuted}" VerticalAlignment="Center" Margin="0,0,8,0" Text="@@before.tune.ingame@@"/>
                <ContentControl x:Name="NuBeforeTuneF1" Style="{StaticResource NuKey}" Content="F1"/>
              </WrapPanel>
              <TextBlock x:Name="NuBeforeTuneSaid" Style="{StaticResource NuMuted}" Margin="0,10,0,0" Visibility="Collapsed"/>
            </StackPanel>
          </Border>
        </UniformGrid>
        <StackPanel x:Name="NuBeforeSixty" Margin="0,14,0,0" Visibility="Collapsed">
          <TextBlock x:Name="NuBeforeSixtyText" Style="{StaticResource NuMuted}"/>
        </StackPanel>
        <TextBlock x:Name="NuBeforeAlso" Style="{StaticResource NuMuted}" Margin="0,14,0,0" Text="@@before.also@@" Visibility="Collapsed"/>
        <TextBlock x:Name="NuBeforeFailed" Style="{StaticResource NuBody}" Foreground="{StaticResource NuWarn}" Margin="0,14,0,0" Visibility="Collapsed"/>
        <WrapPanel x:Name="NuBeforeGoRow" Margin="0,18,0,0">
          <Button x:Name="NuBeforeFocus" Style="{StaticResource NuBtnPlay}" FontSize="30" MinHeight="88" MinWidth="430" Margin="0,0,20,10"/>
          <Button x:Name="NuBeforeJustBtn" Style="{StaticResource NuBtn}" FontSize="17" MinHeight="56" Padding="22,8" VerticalAlignment="Center" Margin="0,0,28,10" Content="@@before.just@@"/>
          <StackPanel MaxWidth="380" VerticalAlignment="Center" Margin="0,0,0,10">
            <CheckBox x:Name="NuBeforeRemember" Style="{StaticResource NuCheck}" FontSize="16" FontWeight="SemiBold" Content="@@before.remember@@"/>
            <TextBlock Style="{StaticResource NuMuted}" FontSize="13.5" Margin="28,3,0,0" Text="@@before.remember.said@@"/>
          </StackPanel>
        </WrapPanel>
        <TextBlock x:Name="NuBeforeGoSub" Style="{StaticResource NuMuted}" Margin="0,2,0,0"/>
      </StackPanel>

      <StackPanel x:Name="NuBeforeRunPanel" Visibility="Collapsed">
        <Border Style="{StaticResource NuCard}" Padding="28,24">
          <StackPanel>
            <TextBlock x:Name="NuBeforeRunStep" Style="{StaticResource NuCaps}" Foreground="{StaticResource NuAccentLight}"/>
            <TextBlock Style="{StaticResource NuH2}" FontSize="23" Margin="0,4,0,0" Text="@@before.run.world@@"/>
            <ProgressBar x:Name="NuBeforeRunBar" Style="{StaticResource NuBar}" Minimum="0" Maximum="100" MinHeight="14" Margin="0,18,0,12" AutomationProperties.Name="@@before.run.world@@"/>
            <TextBlock x:Name="NuBeforeRunSay" Style="{StaticResource NuBody}" FontSize="26" FontWeight="ExtraBold"/>
            <TextBlock x:Name="NuBeforeRunLeft" Style="{StaticResource NuMuted}" FontSize="16" Margin="0,2,0,0"/>
            <TextBlock Style="{StaticResource NuMuted}" Margin="0,10,0,0" Text="@@before.run.use@@"/>
          </StackPanel>
        </Border>
        <Border x:Name="NuBeforeRunNext" Style="{StaticResource NuCard}" Padding="20,13" Margin="0,14,0,0" Visibility="Collapsed">
          <TextBlock Style="{StaticResource NuMuted}" Text="@@before.run.next@@"/>
        </Border>
        <TextBlock Style="{StaticResource NuMuted}" FontSize="13.5" HorizontalAlignment="Right" TextAlignment="Right" Margin="0,22,0,8" Text="@@before.run.anyway.said@@"/>
        <WrapPanel HorizontalAlignment="Right">
          <Button x:Name="NuBeforePauseBtn" Style="{StaticResource NuBtn}" Margin="0,0,12,0" Content="@@before.run.pause@@"/>
          <Button x:Name="NuBeforeAnywayBtn" Style="{StaticResource NuBtn}" Content="@@before.run.anyway@@"/>
        </WrapPanel>
      </StackPanel>
    </StackPanel>
  </ScrollViewer>
</Grid>
'@
    return $page.Replace('@@FIRST@@', (Get-NuBeforeFirstXaml)).Replace('@@WORLDPLACE@@', (Get-NuBeforePlaceXaml 'World'))
}

# ---- What is known ---------------------------------------------------------------------------------------------------

# The facts the page shows, each with the value of "nothing is known yet".
function New-NuBeforeFacts {
    return @{
        Ready = $false; ReadOnly = $false; CanPlay = $true; GameDir = ''
        Out = 'none'                     # why the world is not offered: '' (it is), none, hdd, unknown, room, gone
        GoneSaid = ''; Drive = ''; FreeGB = -1; UsedGB = 0.0; KeepGB = 20
        Sizes = @(); All = $null         # each: GB (of textures; -1 everything), Tex, World, WorldReq, Total, Fits
        Suggest = 0; Picked = 0; WorldOn = $false; Done = $false
        Weak = $null                     # the processor has 8 cores or fewer ($null: not known)
        Shaders = $null                  # the game is prepared for the graphics card ($null: not known)
        TuneWay = $false; Tuned = $false; Hz = 0
        TuneHere = $true; TuneWhy = ''; TuneSaid = ''   # Native is the engine; why it cannot be tuned now; what the last time came to
        Sixty = ''                       # what "60 fps" does on this PC, while it is on
        Running = $false; Percent = 0; Seconds = -1; Left = ''; DoneGB = 0.0; OfGB = 0.0; Stopping = $false
        Failed = ''; Confirm = ''; JustDone = $false
        First = $null                    # the steps of a new download (before-first.ps1)
        Places = $null                   # on which drives the two parts lie (files-place.ps1)
    }
}

# What changes from one look to the next: cheap, read at every refresh.
function Add-NuBeforeLive($f) {
    $job = $script:TxJob
    $f.Running = [bool]($null -ne $job -and -not $job.Exited)
    $f.Percent = 0; $f.Seconds = -1; $f.Left = ''; $f.DoneGB = 0.0; $f.OfGB = 0.0; $f.Stopping = $false
    if ($f.Running) {
        $f.Stopping = [bool]$job.StopRequested
        $step = $job.LastStep
        if ($step) {
            $f.Percent = [int]$step.Percent
            $f.DoneGB = [Math]::Round(([double]$step.Bytes / 1GB), 1)
            $f.OfGB = [Math]::Round(([double]$step.Planned / 1GB), 0)
            if ([int64]$step.Bytes -gt 0 -and [int64]$step.Seconds -gt 0) {
                $f.Seconds = [int64]$step.Seconds
                try { $f.Left = [string](Format-TxDuration ([int64]$step.Seconds) $script:NuLang) } catch { $f.Left = '' }
            }
        }
    }
    $f.Failed = "$($script:TxLastFailed)"
    $f.Confirm = ''
    if ("$($script:TxConfirmKind)") { $f.Confirm = Get-OldText 'TxConfirmText'; if (-not $f.Confirm) { $f.Confirm = Get-NuText 'before.confirm' } }
    $f.JustDone = [bool]($script:TxLastDone -and -not $f.Failed)
    $f.CanPlay = Test-OldEnabled 'PlayBtn'
    $f.ReadOnly = [bool]$script:ReadOnlyMode
    $f.First = Get-NuBeforeFirst
    $f.Places = Get-NuBeforePlaces
}

# Today's state, read anew: this PC, the drive the prepared data lies on, and what today's plan makes of it.
function Read-NuBeforeNow {
    $f = New-NuBeforeFacts
    $f.Ready = [bool]$script:Readings
    $cores = 0
    if ($script:Readings) {
        if ($script:Readings.GameDir) { $f.GameDir = [string]$script:Readings.GameDir }
        if ($script:Readings.Cpu -and $script:Readings.Cpu.Cores) { $cores = [int]$script:Readings.Cpu.Cores }
        elseif ($script:Readings.PhysicalCores) { $cores = [int]$script:Readings.PhysicalCores }
    }
    if ($cores -gt 0) { $f.Weak = ($cores -le 8) }
    try { $f.Hz = [int](Get-ScreenHz) } catch { $f.Hz = 0 }
    # Native's own tune (launcher-native.ps1): it needs a saved game to measure in, and a Native that knows of it.
    $f.TuneHere = ("$($script:Engine)" -eq 'native')
    if ($f.TuneHere -and $f.GameDir -and (Get-Command Get-NativeTuneState -ErrorAction SilentlyContinue)) {
        try {
            $t = Get-NativeTuneState $repo (Get-NativePlace (Read-VictorySettingsMap (Get-SettingsPath)) $repo) $f.Hz $script:NuLang
            $f.TuneWay = [bool]$t.CanRun; $f.TuneWhy = [string]$t.Why
            if ("$($t.Result)" -and "$($t.Result)" -ne 'no-save') { $f.TuneSaid = [string]$t.Said }
        } catch { $f.TuneWay = $false }
    }
    try { $f.Tuned = ("$((Read-LauncherIni $script:SettingsDir)['before_play_tuned'])" -eq '1') } catch { }
    # (A player had ray tracing off by "60 fps" and was never told: said here, in the words of the row in Settings.)
    if (Get-Command Get-NuSettingsSixty -ErrorAction SilentlyContinue) {
        try { $script:NuSettingsState.SixtyRead = $false; $x = Get-NuSettingsSixty; if ($x -and $x.On) { $f.Sixty = [string]$x.Line } } catch { }
    }
    if ($script:ReadyLook) { $f.Shaders = [bool]$script:ReadyLook.Shaders }
    elseif (Get-Command Request-ReadyLook -ErrorAction SilentlyContinue) { try { Request-ReadyLook } catch { } }
    if ("$($script:Engine)" -ne 'native' -or -not $script:TexturesAheadOffered -or -not $f.GameDir) { return $f }
    if (-not (Get-Command Get-ReadyNow -ErrorAction SilentlyContinue) -or -not (Get-Command Get-ReadyPlan -ErrorAction SilentlyContinue)) { return $f }
    $now = Get-ReadyNow
    if (-not $now -or -not $now.Ctx -or -not $now.Ctx.Exe) { return $f }
    $local = Get-TexturesAheadLocalInfo -Folder $now.Ctx.Folder -CacheSsd (Get-TxCacheSsd $now.Ctx.Folder) -Packed:$script:TxPacked
    $st = $now.State
    $free = if ($st -and $st.Free -ge 0) { [int64]$st.Free } else { [int64]$local.Free }
    $kind = if ($st -and $st.Drive -and $st.Drive -ne 'unknown') { [string]$st.Drive } else { [string]$local.Drive }
    $beside = if ($st) { [int64]$st.Beside } else { [int64]$local.Beside }
    $used = [int64]$now.Used
    $f.Drive = [string]$now.Drive
    $f.FreeGB = if ($free -ge 0) { [int][Math]::Floor($free / 1GB) } else { -1 }
    $f.UsedGB = [Math]::Round(([double]$used / 1GB), 1)
    $f.KeepGB = [int]$script:TexturesAheadKeepFreeGB
    $f.WorldOn = [bool]$script:TxWorldOn
    # Today's plan for a size: what Get-ReadyNow asks, with the size as the one thing that differs.
    $plan = {
        param([bool]$Picked, [string]$Mode, [int]$GB)
        Get-ReadyPlan -FreeBytes $free -UsedBytes $used -Drive $kind -Picked $Picked -Mode $Mode -SizeGB $GB -WorldOn ([bool]$script:TxWorldOn) -WorldGB ([int]$script:TxWorldReqGB) -BesideBytes $beside -Packed ([bool]$script:TxPacked) -WorldNo ([bool]$script:TxWorldNo)
    }
    $base = & $plan $false 'recommended' 30
    $out = [string]$base.Out
    if ($now.Gone) { $out = 'gone'; $f.GoneSaid = [string]$now.Gone }
    $f.Done = [bool]($st -and "$($st.State)" -eq 'ready' -and [int64]$st.Needs -le 0)
    # (More lies there than the plan would make, and nothing is to go: that is done, not left out.)
    if ($out -eq 'have') { $out = ''; $f.Done = $true }
    $f.Out = $out
    if ($out) { return $f }
    $f.Sizes = @(foreach ($n in 10, 20, 30) {
            $p = & $plan $true 'recommended' $n
            @{ GB = $n; Tex = [int]$p.TexturesGB; World = [int]$p.WorldGB; WorldReq = [int]$p.WorldReqGB; Total = ([int]$p.TexturesGB + [int]$p.WorldGB); Fits = [bool](-not $p.Out -and [int]$p.TexturesGB -eq $n) }
        })
    $pa = & $plan $true 'everything' 30
    $allGB = [int](Get-TexturesAheadAllGB ([bool]$script:TxPacked))
    $f.All = @{ GB = -1; Tex = $allGB; World = [int]$pa.WorldGB; WorldReq = [int]$pa.WorldReqGB; Total = ($allGB + [int]$pa.WorldGB); Fits = [bool]("$($pa.Mode)" -eq 'everything' -and -not $pa.Out) }
    # The suggestion is today's: the largest of the three that is no more than the plan without a choice makes.
    foreach ($o in $f.Sizes) { if ($o.Fits -and $o.GB -le [int]$base.TexturesGB) { $f.Suggest = $o.GB } }
    if (-not $f.Suggest) { foreach ($o in $f.Sizes) { if ($o.Fits -and -not $f.Suggest) { $f.Suggest = $o.GB } } }
    if ($script:TxUserPicked) {
        if ("$($script:TxMode)" -eq 'everything') { $f.Picked = -1 } elseif ([int]$script:TxSizeGB -in 10, 20, 30) { $f.Picked = [int]$script:TxSizeGB }
    }
    if (-not $f.Suggest -and -not $f.All.Fits) { if ($f.UsedGB -ge 1) { $f.Done = $true } else { $f.Out = 'room' } }
    return $f
}

# What these facts go by, for next to nothing (Get-NuLookStamp), and today's states of what gets the world ready.
function Get-NuBeforeLook {
    $base = Get-NuLookStamp
    if (-not $base) { return '' }
    # (By what it says: the chosen drive is looked at every three seconds, and each look is a new table, also where nothing is different.)
    $p = $script:PreparedNow
    $place = if ($p) { "$($p.At)/$($p.Gone)/$($p.Moved)/$($p.Named)" } else { '' }
    return "$base|$([bool]$script:TexturesAheadOffered)|$([bool]$script:TxWorldOn)|$([bool]$script:TxPacked)|$($script:TxMode)|$($script:TxSizeGB)|$([bool]$script:TxUserPicked)|$($script:TxWorldReqGB)|$([bool]$script:TxWorldNo)|$(Get-NuRef $script:TxStateLine)|$(Get-NuRef $script:ReadyLook)|$place|$([bool]($null -ne $script:TxJob -and -not $script:TxJob.Exited))|$(Get-NuRef $script:TxLastDone)"
}

# Whether this Native can tune is found out by reading its whole library, the better part of a second, once for each library
# (Test-NativeTuneBuilt). Done here ahead, beside the window, by the same function into the same table, before anybody asks.
function Start-NuBeforeAhead {
    if (-not (Test-NuLive) -or "$($script:Engine)" -ne 'native' -or -not ($script:NativeTuneBuilt -is [hashtable]) -or -not (Test-NuFn 'Test-NativeTuneBuilt')) { return }
    Start-Background {
        param([string]$Repo)
        return @{ Done = [bool](Test-NativeTuneBuilt $Repo) }
    } @($repo) { } @('Test-NativeTuneBuilt', 'Get-NativeExe') @{ NativeTuneBuilt = $script:NativeTuneBuilt; NativeTuneVar = $NativeTuneVar; NativeProgram = $NativeProgram }
}

# The facts as the page shows them: made-up ones first (a test, a picture), else today's, read every few seconds where
# something they go by has changed.
function Get-NuBeforeFacts([switch]$Fresh) {
    $s = $script:NuBeforeState
    if ($s.Facts) {
        $f = New-NuBeforeFacts
        foreach ($k in @($s.Facts.Keys)) { $f[$k] = $s.Facts[$k] }
        return $f
    }
    $old = -not $Fresh -and $s.Read -and ((Get-Date) - $s.ReadAt).TotalSeconds -ge 5
    if ($old) { $look = Get-NuBeforeLook; if ($look -and $look -ceq [string]$s.ReadLook) { $old = $false; $s.ReadAt = Get-Date } }
    if ($Fresh -or -not $s.Read -or $old) {
        try { $s.Read = Read-NuBeforeNow } catch { $s.Read = New-NuBeforeFacts; $s.Read.Ready = [bool]$script:Readings; Write-Host "new face: Before could not read today's state: $($_.Exception.Message)" }
        $s.ReadAt = Get-Date; $s.ReadLook = Get-NuBeforeLook
    }
    try { Add-NuBeforeLive $s.Read } catch { }
    return $s.Read
}

# What launcher.ini remembers of the page. New keys, only added: before_play_remember, _world, _tune, _goal, _size.
function Get-NuBeforeSaved([switch]$Fresh) {
    $s = $script:NuBeforeState
    if ($s.Saved -and -not $Fresh) { return $s.Saved }
    $saved = @{ Remember = $false; World = $null; Tune = $null; Goal = ''; Size = 0 }
    try {
        $ini = Read-LauncherIni $script:SettingsDir
        $saved.Remember = ("$($ini['before_play_remember'])" -eq '1')
        if ("$($ini['before_play_world'])" -in '0', '1') { $saved.World = ("$($ini['before_play_world'])" -eq '1') }
        if ("$($ini['before_play_tune'])" -in '0', '1') { $saved.Tune = ("$($ini['before_play_tune'])" -eq '1') }
        if ("$($ini['before_play_goal'])" -in '60', 'screen', 'picture') { $saved.Goal = "$($ini['before_play_goal'])" }
        if ("$($ini['before_play_size'])" -in '10', '20', '30', '-1') { $saved.Size = [int]"$($ini['before_play_size'])" }
    } catch { }
    $s.Saved = $saved
    return $saved
}

# What is chosen now: the player's word on the page, else what is remembered, else what fits this PC.
function Get-NuBeforeChoice($f) {
    $s = $script:NuBeforeState
    $saved = Get-NuBeforeSaved
    $c = @{ WorldOffer = $false; World = $false; Size = 0; Option = $null; TuneOffer = $false; Tune = $false; Goal = '60'; Fps = 60; Screen = $false; Remember = $false }
    $fits = @(@($f.Sizes) | Where-Object { $_ -and $_.Fits })
    if ($f.All -and $f.All.Fits) { $fits += $f.All }
    $c.WorldOffer = [bool]($f.GameDir -and -not $f.Out -and -not $f.Done -and $fits.Count)
    if ($c.WorldOffer) {
        # (Never ticked by itself: nobody is to find 55 GB on the drive because of one big button. With 8 cores or fewer it is recommended, in words.)
        if ($null -ne $s.World) { $c.World = [bool]$s.World } elseif ($null -ne $saved.World) { $c.World = [bool]$saved.World } else { $c.World = $false }
        foreach ($want in [int]$s.Size, [int]$saved.Size, [int]$f.Picked, [int]$f.Suggest) {
            if ($c.Option -or -not $want) { continue }
            $c.Option = @($fits | Where-Object { [int]$_.GB -eq $want })[0]
        }
        if (-not $c.Option) { $c.Option = $fits[0] }
        $c.Size = [int]$c.Option.GB
    }
    $c.TuneOffer = [bool]($f.GameDir -and $f.TuneWay)
    $c.Screen = [bool]($f.Hz -ge 61 -and $f.Hz -le 500)
    $goal = if ($s.Goal) { [string]$s.Goal } elseif ($saved.Goal) { [string]$saved.Goal } else { '60' }
    if ($goal -eq 'screen' -and -not $c.Screen) { $goal = '60' }
    $c.Goal = $goal
    $c.Fps = switch ($goal) { 'screen' { [int]$f.Hz } 'picture' { 40 } default { 60 } }
    if ($c.TuneOffer) {
        if ($null -ne $s.Tune) { $c.Tune = [bool]$s.Tune } elseif ($null -ne $saved.Tune) { $c.Tune = [bool]$saved.Tune } else { $c.Tune = $false }   # (never ticked by itself: it changes the player's settings)
    }
    $c.Remember = if ($null -ne $s.Remember) { [bool]$s.Remember } else { [bool]$saved.Remember }
    return $c
}

# Whether Play is to open this page first: something can still be chosen here and the choice is not remembered, or the
# preparing runs, or the game was not found.
function Test-NuBeforeDue {
    $s = $script:NuBeforeState
    $f = Get-NuBeforeFacts -Fresh
    if (-not $f.Ready) { return $false }
    if (-not $f.GameDir) { return $true }
    if ($f.Running -or $f.First) { return $true }
    $c = Get-NuBeforeChoice $f
    if (-not $c.WorldOffer -and -not $c.TuneOffer) { return $false }
    return (-not (Get-NuBeforeSaved -Fresh).Remember)
}

# ---- What the buttons do ---------------------------------------------------------------------------------------------

# The choice into launcher.ini, when it is to be remembered; else the mark is taken away. Never in read-only mode.
function Save-NuBeforeChoice($c, [switch]$Nothing) {
    if ($script:ReadOnlyMode) { return }
    try {
        $ini = Read-LauncherIni $script:SettingsDir
        $was = "$($ini['before_play_remember'])|$($ini['before_play_world'])|$($ini['before_play_tune'])|$($ini['before_play_goal'])|$($ini['before_play_size'])"
        if ($c.Remember) {
            $ini['before_play_remember'] = '1'
            $ini['before_play_world'] = $(if ($c.World -and -not $Nothing) { '1' } else { '0' })
            $ini['before_play_tune'] = $(if ($c.Tune -and -not $Nothing) { '1' } else { '0' })
            $ini['before_play_goal'] = [string]$c.Goal
            if ($c.Size) { $ini['before_play_size'] = [string]$c.Size }
        } else { $ini.Remove('before_play_remember') }
        $is = "$($ini['before_play_remember'])|$($ini['before_play_world'])|$($ini['before_play_tune'])|$($ini['before_play_goal'])|$($ini['before_play_size'])"
        if ($is -cne $was) { Write-LauncherIni $script:SettingsDir $ini }
    } catch { Write-Host "new face: the choice before Play was not saved: $($_.Exception.Message)" }
    $script:NuBeforeState.Saved = $null
}

# For the row "Before you play" of Settings (CONTRACT.md, 16): whether Play starts at once without asking, and
# "Ask me again", which takes the mark away and leaves the rest of the choice as it was.
function Get-NuBeforeRemembered { return [bool](Get-NuBeforeSaved).Remember }
function Clear-NuBeforeRemembered {
    if ($script:ReadOnlyMode) { return }
    try {
        $ini = Read-LauncherIni $script:SettingsDir
        if ($ini.ContainsKey('before_play_remember')) { $ini.Remove('before_play_remember'); Write-LauncherIni $script:SettingsDir $ini }
    } catch { Write-Host "new face: the choice before Play was not forgotten: $($_.Exception.Message)" }
    $script:NuBeforeState.Saved = $null
}

# The game, as today's PLAY starts it; with the tune first where that is ticked and the launcher has the way in.
function Start-NuBeforeGame([switch]$Plain) {
    $s = $script:NuBeforeState
    $s.Waits = $false
    $f = Get-NuBeforeFacts
    $c = Get-NuBeforeChoice $f
    Show-NuPage 'Play'
    if (-not $Plain -and $c.Tune -and (Get-Command Start-NativeTune -ErrorAction SilentlyContinue)) {
        if (-not $script:ReadOnlyMode) { try { $ini = Read-LauncherIni $script:SettingsDir; $ini['before_play_tuned'] = '1'; Write-LauncherIni $script:SettingsDir $ini } catch { } }
        [void](Start-NativeTune ([int]$c.Fps) $false)
    } elseif (Get-Command Stop-NativeTune -ErrorAction SilentlyContinue) { Stop-NativeTune }
    # (The world was offered here: today's own question for it would ask the same a second time.)
    if (-not $script:ReadOnlyMode -and $c.WorldOffer -and (Get-Command Save-TxPlayAsked -ErrorAction SilentlyContinue)) { try { Save-TxPlayAsked } catch { } }
    Start-Game
}

# Today's question before it deletes or makes more than 100 GB, asked in the new face: its Yes and No press today's.
function Show-NuBeforeConfirm($f) {
    $yes = Get-OldText 'TxConfirmYesBtn'; if (-not $yes) { $yes = Get-NuText 'before.confirm.yes' }
    $no = Get-OldText 'TxConfirmNoBtn'; if (-not $no) { $no = Get-NuText 'before.confirm.no' }
    Show-NuAsk -Title (Get-NuText 'before.world') -Text ([string]$f.Confirm) -Buttons @(
        @{ Text = $yes; Accent = $true; Do = { [void](Invoke-OldClick 'TxConfirmYesBtn'); $script:NuBeforeState.Confirmed = ''; $script:NuBeforeState.Read = $null; Request-NuRefresh 'Before' } },
        @{ Text = $no; Do = { [void](Invoke-OldClick 'TxConfirmNoBtn'); $script:NuBeforeState.Waits = $false; $script:NuBeforeState.Confirmed = ''; $script:NuBeforeState.Read = $null; Request-NuRefresh 'Before' } }
    )
}

# The big button: what is ticked, then the game.
function Start-NuBeforeWork {
    $s = $script:NuBeforeState
    $f = Get-NuBeforeFacts -Fresh
    $c = Get-NuBeforeChoice $f
    Save-NuBeforeChoice $c
    if (-not $c.World -or $f.ReadOnly) { Start-NuBeforeGame; return }
    # Today's choice, through today's own setters; the world goes with it as today's plan has it.
    if ($c.Size -eq -1) { Set-TexturesAheadChoice 'everything' } else { Set-TexturesAheadChoice 'recommended' ([int]$c.Size) }
    if ([int]$c.Option.World -gt 0 -and -not $f.WorldOn) { Set-TexturesAheadWorld $true ([int]$c.Option.WorldReq) }
    Start-TexturesAhead
    $f = Get-NuBeforeFacts -Fresh
    $s.Confirmed = ''
    $s.Waits = [bool]($f.Running -or $f.Confirm)
    Update-NuBefore
}

# What Play's big button calls: this page first where it is due; where the choice is remembered, what was ticked is
# done without a question; else the game.
function Invoke-NuBeforeFromPlay {
    $s = $script:NuBeforeState
    $s.Saved = $null
    if (Test-NuBeforeDue) { Show-NuPage 'Before'; return }
    $f = Get-NuBeforeFacts
    if ($f.Ready -and $f.GameDir -and (Get-NuBeforeSaved).Remember) {
        $c = Get-NuBeforeChoice $f
        # (A remembered tune is not run at every start: once it has run, Play plays.)
        if ($c.Tune -and ($f.TuneSaid -or $f.Tuned)) { $script:NuBeforeState.Tune = $false; $c.Tune = $false }
        if (($c.World -and -not $f.ReadOnly) -or $c.Tune) { Show-NuPage 'Before'; Start-NuBeforeWork; return }
    }
    if (Get-Command Stop-NativeTune -ErrorAction SilentlyContinue) { Stop-NativeTune }
    Start-Game
}

function Connect-NuBefore {
    $s = $script:NuBeforeState
    $s.Stamp = ''; $s.View = ''
    Connect-NuBeforeFirst
    Connect-NuBeforePlaces
    foreach ($n in 10, 20, 30) {
        $b = $nu["NuBeforeSize$n"]
        if ($b) { $b.Tag = $n; $b.Add_Click({ param($x, $e) $script:NuBeforeState.Size = [int]$x.Tag; Update-NuBefore }) }
    }
    $nu.NuBeforeSizeAll.Add_Click({ $script:NuBeforeState.Size = -1; Update-NuBefore })
    $nu.NuBeforeWorldTick.Add_Click({ param($x, $e) $script:NuBeforeState.World = [bool]$x.IsChecked; Update-NuBefore })
    $nu.NuBeforeTuneTick.Add_Click({ param($x, $e) $script:NuBeforeState.Tune = [bool]$x.IsChecked; Update-NuBefore })
    $nu.NuBeforeGoal60.Add_Click({ $script:NuBeforeState.Goal = '60'; Update-NuBefore })
    $nu.NuBeforeGoalScreen.Add_Click({ $script:NuBeforeState.Goal = 'screen'; Update-NuBefore })
    $nu.NuBeforeGoalPicture.Add_Click({ $script:NuBeforeState.Goal = 'picture'; Update-NuBefore })
    $nu.NuBeforeRemember.Add_Click({ param($x, $e) $script:NuBeforeState.Remember = [bool]$x.IsChecked; Update-NuBefore })
    $nu.NuBeforeFocus.Add_Click({ if (Test-NuReadable) { Start-NuBeforeWork } })
    $nu.NuBeforeJustBtn.Add_Click({
            if (-not (Test-NuReadable)) { return }
            $c = Get-NuBeforeChoice (Get-NuBeforeFacts)
            Save-NuBeforeChoice $c -Nothing
            Start-NuBeforeGame -Plain
        })
    $nu.NuBeforePauseBtn.Add_Click({
            $f = Get-NuBeforeFacts
            if ($f.Running) { Stop-TexturesAhead } else { Start-TexturesAhead; $script:NuBeforeState.Waits = $true }
            $script:NuBeforeState.Read = $null
            Update-NuBefore
        })
    # (Today's PLAY pauses the preparing by itself, and what is done stays.)
    $nu.NuBeforeAnywayBtn.Add_Click({ Start-NuBeforeGame -Plain })
    # (The folder is chosen where today's launcher chooses it, until Settings has its row: notes-play.md.)
    # (The folder is chosen by Settings' own way in, today's Browse; without that page: its row.)
    $nu.NuBeforeFolderBtn.Add_Click({ if (Get-Command Invoke-NuSettingsFolder -ErrorAction SilentlyContinue) { Invoke-NuSettingsFolder; Request-NuRefresh 'Before' } else { Show-NuPage 'Settings' } })
}

function Close-NuBefore {
    $s = $script:NuBeforeState
    if ($script:First -and (Get-Command Show-FirstRunBehind -ErrorAction SilentlyContinue)) { Show-FirstRunBehind }
    $s.Waits = $false; $s.Ask = $false; $s.Saved = $null; $s.Read = $null; $s.View = ''
    $s.World = $null; $s.Size = 0; $s.Tune = $null; $s.Goal = ''; $s.Remember = $null
}

# ---- What is shown ---------------------------------------------------------------------------------------------------

function Set-NuBeforeSeen([string]$Name, [bool]$On) {
    $el = $nu[$Name]
    if (-not $el) { return }
    $v = if ($On) { 'Visible' } else { 'Collapsed' }
    if ("$($el.Visibility)" -ne $v) { $el.Visibility = $v }
}

function Update-NuBefore {
    $s = $script:NuBeforeState
    $f = Get-NuBeforeFacts
    # What goes on by itself behind the big button, each once.
    if ($s.Waits -and -not $f.Running) {
        if ($f.Confirm) { if ($s.Confirmed -cne [string]$f.Confirm) { $s.Confirmed = [string]$f.Confirm; Show-NuBeforeConfirm $f } }
        elseif ($f.Failed) { $s.Waits = $false }
        elseif ($f.JustDone) { Start-NuBeforeGame; return }
    }
    $c = Get-NuBeforeChoice $f
    $view = if (-not $f.Ready) { 'wait' } elseif (-not $f.GameDir) { 'nogame' } elseif ($f.Running -or ($s.Waits -and -not $f.Confirm)) { 'run' } elseif ($f.First) { 'first' } else { 'ask' }
    $sizes = (@($f.Sizes) | ForEach-Object { "$($_.GB)/$($_.Total)/$($_.Fits)" }) -join ','
    $all = if ($f.All) { "$($f.All.Total)/$($f.All.Fits)" } else { '' }
    $stamp = @($script:NuLang, $script:NuSmall, $view, $f.Out, $f.GoneSaid, $f.Drive, $f.FreeGB, $f.UsedGB, $f.KeepGB, $f.Done, $f.Suggest, $sizes, $all, $c.WorldOffer, $c.World, $c.Size, $c.TuneOffer, $c.Tune, $c.Goal, $c.Screen, $f.Hz, $c.Remember,
        $f.Weak, $f.Sixty, $f.TuneHere, $f.TuneWhy, $f.TuneSaid, $f.Shaders, $f.Running, $f.Percent, $f.Left, $f.DoneGB, $f.OfGB, $f.Stopping, $f.Failed, $f.CanPlay, $f.ReadOnly, $s.Waits, (Get-NuBeforeFirstStamp $f.First), (Get-NuBeforePlaceStamp $f.Places)) -join '|'
    # (The frame clears the hints whenever a page opens: said again at every refresh; it leaves them alone while they are the same.)
    if ($view -eq 'ask') { Set-NuHints @(@{ Pad = 'A'; Text = 'before.hint.go' }, @{ Pad = 'Y'; Text = 'before.just'; Press = 'NuBeforeJustBtn' }) }
    elseif ($view -eq 'run') { Set-NuHints @(@{ Pad = 'A'; Text = 'before.hint.pause' }) }
    elseif ($view -eq 'first') { Set-NuHints @(@{ Pad = 'A'; Text = 'before.hint.go' }) }
    else { Set-NuHints @() }
    if ($stamp -ceq $s.Stamp) { return }
    $s.Stamp = $stamp
    $s.Applied = [int]$s.Applied + 1

    Set-NuBeforeSeen 'NuBeforeNoGame' ($view -eq 'nogame')
    Set-NuBeforeSeen 'NuBeforeAskPanel' ($view -in 'ask', 'first')
    Set-NuBeforeSeen 'NuBeforeRunPanel' ($view -eq 'run')
    $nu.NuBeforeTitle.Text = Get-NuText $(if ($view -eq 'run') { 'before.run.title' } else { 'before.title' })
    $offers = [int]$c.WorldOffer + [int]$c.TuneOffer
    $nu.NuBeforeSub.Text = switch ($view) {
        'wait' { Get-NuText 'before.sub.wait' }
        'nogame' { '' }
        'run' { Get-NuText $(if ($s.Waits) { 'before.run.sub' } else { 'before.run.sub.own' }) }
        default { if (-not $c.WorldOffer -and -not $c.TuneOffer) { Get-NuText 'before.sub.none' } elseif ($offers -ge 2) { Get-NuText 'before.sub.two' } else { Get-NuText 'before.sub.one' } }
    }
    Set-NuBeforeSeen 'NuBeforeSub' ([bool]$nu.NuBeforeSub.Text)

    if ($view -in 'ask', 'first') {
        # The world: offered, done, or left out with its one sentence.
        Set-NuBeforeSeen 'NuBeforeWorld' $c.WorldOffer
        Set-NuBeforeSeen 'NuBeforeDone' ([bool]$f.Done)
        $drive = ([string]$f.Drive).TrimEnd('\', ':')   # ("drive D", as people say it)
    if ($f.Done) { $nu.NuBeforeDoneText.Text = Get-NuText 'before.done' @($f.UsedGB, $drive) }
        $outSaid = switch ([string]$f.Out) {
            'hdd' { Get-NuText 'before.out.hdd' @($drive) }
            'room' { Get-NuText 'before.out.room' @($drive, $f.KeepGB) }
            'unknown' { Get-NuText 'before.out.unknown' @($drive) }
            'gone' { [string]$f.GoneSaid }
            default { '' }
        }
        if ($f.Done) { $outSaid = '' }
        Set-NuBeforeSeen 'NuBeforeOut' ([bool]$outSaid)
        $nu.NuBeforeOutText.Text = $outSaid
        $nu.NuBeforeCards.Columns = $(if ($c.WorldOffer -and -not $script:NuSmall) { 2 } else { 1 })
        $nu.NuBeforeWorld.Margin = New-Object Windows.Thickness(0, 0, $(if ($script:NuSmall) { 0 } else { 9 }), $(if ($script:NuSmall) { 12 } else { 0 }))
        $nu.NuBeforeTune.Margin = New-Object Windows.Thickness($(if ($c.WorldOffer -and -not $script:NuSmall) { 9 } else { 0 }), 0, 0, 0)
        if ($c.WorldOffer) {
            $o = $c.Option
            $nu.NuBeforeWorldTick.IsChecked = [bool]$c.World
            Set-NuBeforeSeen 'NuBeforeWorldRec' ($f.Weak -eq $true)
            $cost = if ([int]$o.World -gt 0) { Get-NuText 'before.world.cost' @($o.Total, $drive, $o.Tex, $o.World, $f.FreeGB) } else { Get-NuText 'before.world.cost.tex' @($o.Total, $drive, $f.FreeGB) }
            if ($f.UsedGB -ge 1) { $cost = "$cost $(Get-NuText 'before.world.have' @($f.UsedGB))" }
            $nu.NuBeforeWorldCost.Text = $cost
            foreach ($opt in @($f.Sizes)) {
                $b = $nu["NuBeforeSize$($opt.GB)"]
                if (-not $b) { continue }
                $b.Content = Get-NuText 'before.world.size' @($opt.Total)
                $b.IsEnabled = [bool]$opt.Fits
                $b.Visibility = if ($opt.Fits) { 'Visible' } else { 'Collapsed' }
                $b.IsChecked = ([int]$opt.GB -eq [int]$c.Size)
            }
            $hasAll = [bool]($f.All -and $f.All.Fits)
            Set-NuBeforeSeen 'NuBeforeSizeAll' $hasAll
            if ($hasAll) { $nu.NuBeforeSizeAll.Content = Get-NuText 'before.world.all' @($f.All.Total); $nu.NuBeforeSizeAll.IsChecked = ([int]$c.Size -eq -1) }
            $sug = @(@($f.Sizes) | Where-Object { [int]$_.GB -eq [int]$f.Suggest })[0]
            Set-NuBeforeSeen 'NuBeforeWorldMark' ([bool]$sug)
            if ($sug) { $nu.NuBeforeWorldMark.Text = Get-NuText 'before.world.mark' @($sug.Total) }
            $nu.NuBeforeWorldFine.Text = Get-NuText 'before.world.fine' @($f.KeepGB)
        }
        # The tune: a tick and its goals where the launcher can start it; else where it starts today.
        Set-NuBeforeSeen 'NuBeforeTuneTick' $c.TuneOffer
        Set-NuBeforeSeen 'NuBeforeTuneName' (-not $c.TuneOffer)
        Set-NuBeforeSeen 'NuBeforeTuneGoals' $c.TuneOffer
        Set-NuBeforeSeen 'NuBeforeTuneInGame' (-not $c.TuneOffer)
        $nu.NuBeforeTuneWhy.Text = if ($f.TuneWhy) { [string]$f.TuneWhy } else { Get-NuText 'before.tune.ingame' }
        Set-NuBeforeSeen 'NuBeforeTuneF1' (-not $f.TuneWhy)
        $nu.NuBeforeTuneSaid.Text = [string]$f.TuneSaid
        Set-NuBeforeSeen 'NuBeforeTuneSaid' ([bool]$f.TuneSaid)
        if ($c.TuneOffer) {
            $nu.NuBeforeTuneTick.IsChecked = [bool]$c.Tune
            Set-NuBeforeSeen 'NuBeforeGoalScreen' $c.Screen
            if ($c.Screen) { $nu.NuBeforeGoalScreen.Content = Get-NuText 'before.tune.screen' @($f.Hz) }
            $nu.NuBeforeGoal60.IsChecked = ($c.Goal -eq '60')
            $nu.NuBeforeGoalScreen.IsChecked = ($c.Goal -eq 'screen')
            $nu.NuBeforeGoalPicture.IsChecked = ($c.Goal -eq 'picture')
        }
        # (Only where it is known that they are not made yet; today's PLAY makes them and shows how far it is.)
        Set-NuBeforeSeen 'NuBeforeSixty' ([bool]$f.Sixty)
        $nu.NuBeforeSixtyText.Text = if ($f.Sixty) { Get-NuText 'before.sixty' @([string]$f.Sixty) } else { '' }
        Set-NuBeforeSeen 'NuBeforeAlso' ($f.Shaders -eq $false)
        Set-NuBeforeSeen 'NuBeforeFailed' ([bool]$f.Failed)
        $nu.NuBeforeFailed.Text = [string]$f.Failed
        # The big button says what it will do.
        $doWorld = [bool]($c.World -and -not $f.ReadOnly)
        $key = if ($doWorld -and $c.Tune) { 'both' } elseif ($doWorld) { 'world' } elseif ($c.Tune) { 'tune' } else { 'play' }
        $nu.NuBeforeFocus.Content = Get-NuText "before.go.$key"
        $nu.NuBeforeFocus.IsEnabled = [bool]$f.CanPlay
        $nu.NuBeforeFocus.MinHeight = $(if ($script:NuSmall) { 66 } else { 88 })
        $nu.NuBeforeFocus.MinWidth = $(if ($script:NuSmall) { 300 } else { 430 })
        $nu.NuBeforeFocus.FontSize = $(if ($script:NuSmall) { 24 } else { 30 })
        $nu.NuBeforeJustBtn.IsEnabled = [bool]$f.CanPlay
        Set-NuBeforeSeen 'NuBeforeJustBtn' ($key -ne 'play')
        $nu.NuBeforeGoSub.Text = switch ($key) {
            'both' { Get-NuText 'before.go.sub.both' @($c.Option.Total, $drive) }
            'world' { Get-NuText 'before.go.sub.world' @($c.Option.Total, $drive) }
            'tune' { Get-NuText 'before.go.sub.tune' }
            default { '' }
        }
        Set-NuBeforeSeen 'NuBeforeGoSub' ([bool]$nu.NuBeforeGoSub.Text)
        $nu.NuBeforeRemember.IsChecked = [bool]$c.Remember
        $nu.NuBeforeRemember.IsEnabled = -not $f.ReadOnly
    } elseif ($view -eq 'run') {
        $steps = 1 + [int]($s.Waits -and $c.Tune)
        $nu.NuBeforeRunStep.Text = Get-NuText 'before.run.step' @(1, $steps)
        Set-NuBeforeSeen 'NuBeforeRunStep' ($steps -gt 1)
        $nu.NuBeforeRunBar.Value = [double]$f.Percent
        $nu.NuBeforeRunSay.Text = if ($f.OfGB -gt 0) { Get-NuText 'before.run.say' @($f.DoneGB, $f.OfGB) } elseif ($f.Running) { Get-NuText 'before.run.looking' } else { '' }
        Set-NuBeforeSeen 'NuBeforeRunSay' ([bool]$nu.NuBeforeRunSay.Text)
        $nu.NuBeforeRunLeft.Text = if (-not $f.Running) { Get-NuText 'before.run.paused' } elseif ($f.Left) { Get-NuText 'before.run.left' @($f.Left) } else { '' }
        Set-NuBeforeSeen 'NuBeforeRunLeft' ([bool]$nu.NuBeforeRunLeft.Text)
        Set-NuBeforeSeen 'NuBeforeRunNext' ($steps -gt 1)
        $nu.NuBeforePauseBtn.Content = Get-NuText $(if (-not $f.Running) { 'before.run.continue' } elseif ($f.Stopping) { 'before.run.pausing' } else { 'before.run.pause' })
        $nu.NuBeforePauseBtn.IsEnabled = -not ($f.Running -and $f.Stopping) -and -not $f.ReadOnly
        $nu.NuBeforeAnywayBtn.IsEnabled = [bool]$f.CanPlay
    }

    # The steps of a new download stand in the place of the ticks; of the rest only the world is left, as an extra.
    $steps = [bool]($f.First -and $view -in 'first', 'nogame')
    Set-NuBeforeSeen 'NuBeforeGoRow' ($view -ne 'first')
    Set-NuBeforeSeen 'NuBeforeTune' ($view -ne 'first' -and $f.TuneHere)
    Set-NuBeforeSeen 'NuBeforeWorldMore' ($view -ne 'first' -or $c.World)
    if ($view -eq 'first') {
        foreach ($n in 'NuBeforeDone', 'NuBeforeOut', 'NuBeforeSixty', 'NuBeforeAlso', 'NuBeforeGoSub') { Set-NuBeforeSeen $n $false }
        $nu.NuBeforeCards.Columns = 1
        $nu.NuBeforeWorld.Margin = New-Object Windows.Thickness(0)
    }
    $nu.NuBeforeNoGame.Margin = New-Object Windows.Thickness(0, 0, 0, $(if ($steps) { 14 } else { 0 }))
    foreach ($n in 'Shaders', 'World') { Update-NuBeforePlace $n $f.Places }
    Update-NuBeforeFirst $f.First $steps ($view -eq 'first' -and $c.WorldOffer)
    # (Without the line under it the title needs the air itself.)
    $nu.NuBeforeTitle.Margin = New-Object Windows.Thickness(0, 0, 0, $(if ("$($nu.NuBeforeSub.Visibility)" -eq 'Visible') { 0 } else { 14 }))

    # Where the focus rests when the view changes. While it gets ready nothing is to be pressed, so nothing that can be
    # pressed has it: it rests on the tab, and down from there are Pause and Play anyway.
    if ($view -ne $s.View) {
        $s.View = $view
        if ((Get-NuPage) -eq 'Before') {
            try {
                if ($view -eq 'run') { if ($nu.NuTabPlay) { [void]$nu.NuTabPlay.Focus() } }
                elseif ($view -eq 'ask') { $nu.NuBeforeAskPanel.UpdateLayout(); [void]$nu.NuBeforeFocus.Focus() }
                elseif ($view -eq 'first') { $nu.NuBeforeFirst.UpdateLayout(); [void](Get-NuBeforeFocus).Focus() }
                elseif ($view -eq 'nogame') { $nu.NuBeforeNoGame.UpdateLayout(); [void]$nu.NuBeforeFolderBtn.Focus() }
            } catch { }
        }
    }
}

# ---- Pictures and the self-test --------------------------------------------------------------------------------------

# Made-up facts for a picture or a test: a PC with an SSD, room, and the three sizes with 25 GB of the world.
function New-NuBeforeSample([hashtable]$With = @{}) {
    $f = @{
        Ready = $true; GameDir = 'D:\Games\Game'; Out = ''; Drive = 'D:\'; FreeGB = 212; UsedGB = 0.0; KeepGB = 20; Suggest = 30; Weak = $true; Hz = 144; CanPlay = $true; Shaders = $true
        Sizes = @(@{ GB = 10; Tex = 10; World = 25; WorldReq = 25; Total = 35; Fits = $true }, @{ GB = 20; Tex = 20; World = 25; WorldReq = 25; Total = 45; Fits = $true }, @{ GB = 30; Tex = 30; World = 25; WorldReq = 25; Total = 55; Fits = $true })
        All = @{ GB = -1; Tex = 139; World = 25; WorldReq = 25; Total = 164; Fits = $true }
    }
    foreach ($k in @($With.Keys)) { $f[$k] = $With[$k] }
    return $f
}

function Get-NuBeforeShots {
    return @(
        Get-NuBeforeFirstShots
        @{ Name = 'first-start'; Set = { Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Shaders = $false; TuneWay = $true; Places = $(if (Get-Command New-NuPlacesSample -ErrorAction SilentlyContinue) { New-NuPlacesSample }) } } },
        @{ Name = 'many-cores'; Set = { Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Weak = $false } } },
        @{ Name = 'world-ready'; Set = { Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Done = $true; UsedGB = 55.2; TuneWay = $true } } },
        @{ Name = 'preparing'; Set = { Close-NuBefore; $script:NuBeforeState.Waits = $true; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Running = $true; Percent = 40; DoneGB = 22.1; OfGB = 55; Left = '9m 12s' } } },
        @{ Name = 'hard-disk'; Set = { Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Out = 'hdd'; Sizes = @(); All = $null; Suggest = 0 } } },
        @{ Name = 'no-game'; Set = { Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ GameDir = '' } } }
    )
}

function Test-NuBefore([scriptblock]$check) {
    $s = $script:NuBeforeState
    $was = @{}; foreach ($k in @($s.Keys)) { $was[$k] = $s[$k] }
    $wasReadings = $script:Readings
    $click = { param($el) $el.RaiseEvent((New-Object Windows.RoutedEventArgs -ArgumentList ([Windows.Controls.Primitives.ButtonBase]::ClickEvent))) }
    $seen = { param([string]$n) [bool]($nu[$n] -and "$($nu[$n].Visibility)" -eq 'Visible') }
    try {
        $wired = 'NuBeforeRoot', 'NuBeforeTitle', 'NuBeforeFocus', 'NuBeforeJustBtn', 'NuBeforeRemember', 'NuBeforeWorldTick', 'NuBeforeTuneTick', 'NuBeforeSize10', 'NuBeforeSize20', 'NuBeforeSize30', 'NuBeforeSizeAll',
            'NuBeforeGoal60', 'NuBeforeGoalScreen', 'NuBeforeGoalPicture', 'NuBeforePauseBtn', 'NuBeforeAnywayBtn', 'NuBeforeFolderBtn', 'NuBeforeRunBar'
        $lack = @($wired | Where-Object { -not $nu[$_] })
        & $check (-not $lack.Count -and $nu.NuBeforeTitle.Text -ceq (Get-NuText 'before.title')) "page Before: built, with every control it wires ($($lack -join ', '))"

        # Nothing read yet: a calm line, nothing offered, nothing thrown.
        Close-NuBefore; $s.Facts = $null; $s.Stamp = ''; $script:Readings = $null
        $threw = ''
        try { Update-NuBefore } catch { $threw = $_.Exception.Message }
        & $check (-not $threw -and $nu.NuBeforeSub.Text -ceq (Get-NuText 'before.sub.wait') -and -not (& $seen 'NuBeforeAskPanel') -and -not (& $seen 'NuBeforeRunPanel')) "page Before: with nothing read yet it waits calmly ($threw)"
        & $check (-not (Test-NuBeforeDue)) 'page Before: Play does not wait for it while this PC is not read'

        # 8 cores or fewer, an SSD with room: recommended in words and not ticked, the suggested size chosen, every number this drive's.
        Close-NuBefore; $s.Facts = New-NuBeforeSample; Update-NuBefore
        & $check ((& $seen 'NuBeforeAskPanel') -and (& $seen 'NuBeforeWorld') -and -not $nu.NuBeforeWorldTick.IsChecked -and (& $seen 'NuBeforeWorldRec') -and $nu.NuBeforeFocus.Content -ceq (Get-NuText 'before.go.play') -and $nu.NuBeforeSize30.IsChecked -and $nu.NuBeforeWorldCost.Text -match '55 GB' -and $nu.NuBeforeWorldCost.Text -match '212') "page Before: on 8 cores or fewer with an SSD the world is recommended and not ticked, the button is Play, 30 GB chosen, its room said ($($nu.NuBeforeWorldCost.Text))"
        $s.World = $true; Update-NuBefore
        & $check ($nu.NuBeforeFocus.Content -ceq (Get-NuText 'before.go.world') -and (& $seen 'NuBeforeTuneInGame') -and -not (& $seen 'NuBeforeTuneTick')) "page Before: without a way to start the tune it is said where it starts today, and the button names the world alone ($($nu.NuBeforeFocus.Content))"
        & $check ($nu.NuBeforeWorldCost.Text -notmatch 'minute' -and $nu.NuBeforeGoSub.Text -notmatch 'minute') 'page Before: no minutes are said before it runs'
        $n = $s.Applied; Update-NuBefore; Update-NuBefore
        & $check ($s.Applied -eq $n) "page Before: a refresh with nothing new leaves the controls alone ($n, $($s.Applied))"

        # More than 8 cores: shown, not ticked; the button plays.
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ Weak = $false }; Update-NuBefore
        & $check ((& $seen 'NuBeforeWorld') -and -not (& $seen 'NuBeforeWorldRec') -and -not $nu.NuBeforeWorldTick.IsChecked -and $nu.NuBeforeFocus.Content -ceq (Get-NuText 'before.go.play')) "page Before: with more than 8 cores the world is shown unticked and the button is Play ($($nu.NuBeforeFocus.Content))"
        & $click $nu.NuBeforeSize10
        & $check ($nu.NuBeforeSize10.IsChecked -and $nu.NuBeforeWorldCost.Text -match '35 GB') "page Before: another size changes what it costs ($($nu.NuBeforeWorldCost.Text))"

        # With a way to start the tune: its tick, its goals, and 40 for the best picture.
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ TuneWay = $true }; Update-NuBefore
        $unticked = -not $nu.NuBeforeTuneTick.IsChecked
        $s.Tune = $true; $s.World = $true
        & $click $nu.NuBeforeGoalPicture
        $c = Get-NuBeforeChoice (Get-NuBeforeFacts)
        & $check ($unticked -and (& $seen 'NuBeforeTuneTick') -and $nu.NuBeforeTuneTick.IsChecked -and (& $seen 'NuBeforeGoalScreen') -and $c.Fps -eq 40 -and $nu.NuBeforeFocus.Content -ceq (Get-NuText 'before.go.both')) "page Before: the tune has its tick, never set by itself, and its goals where it can be started; best picture aims at 40 ($($c.Fps))"
        # Without a saved game it says why in one sentence; with the old engine there is no such card. Ticked, it is asked for and then the game starts; "Just play" takes it back.
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ TuneWhy = 'No saved game yet.' }; Update-NuBefore
        $tw = "$(& $seen 'NuBeforeTuneTick')/$($nu.NuBeforeTuneWhy.Text)/$(& $seen 'NuBeforeTuneF1')"
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ TuneHere = $false }; Update-NuBefore
        $tw += "/$(& $seen 'NuBeforeTune')"
        $tuneTold = @{ Order = @() }
        & {
            function Start-NativeTune([int]$Fps, [bool]$Hand = $false) { $tuneTold.Order += "tune $Fps $Hand"; 'x' }
            function Stop-NativeTune { $tuneTold.Order += 'no tune' }
            function Start-Game { $tuneTold.Order += 'game' }
            function Save-TxPlayAsked { }
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Weak = $false; TuneWay = $true }; Show-NuPage 'Before'
            $script:NuBeforeState.Tune = $true; Update-NuBefore
            & $click $nu.NuBeforeFocus
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ TuneWay = $true }; Show-NuPage 'Before'
            & $click $nu.NuBeforeJustBtn
        }
        & $check ($tw -ceq 'False/No saved game yet./False/False') "page Before: the tune says why it cannot run, and is not there without Native ($tw)"
        & $check (($tuneTold.Order -join ', ') -ceq 'tune 60 False, game, no tune, game') "page Before: Tune and play asks for the tune and then starts the game, Just play takes the asking back ($($tuneTold.Order -join ', '))"

        # "60 fps" says what it does on this PC, and nothing where it is off.
    Close-NuBefore; $s.Facts = New-NuBeforeSample @{ Sixty = 'On this PC: ray tracing off.' }; Update-NuBefore
    $sxOn = (& $seen 'NuBeforeSixty') -and $nu.NuBeforeSixtyText.Text -ceq (Get-NuText 'before.sixty' @('On this PC: ray tracing off.'))
    Close-NuBefore; $s.Facts = New-NuBeforeSample; Update-NuBefore
    & $check ($sxOn -and -not (& $seen 'NuBeforeSixty')) 'page Before: what "60 fps" does on this PC is said while it is on'
    # Not offered: a hard disk. Done: said, not asked.
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ Out = 'hdd'; Sizes = @(); All = $null; Suggest = 0 }; Update-NuBefore
        & $check (-not (& $seen 'NuBeforeWorld') -and (& $seen 'NuBeforeOut') -and $nu.NuBeforeOutText.Text -ceq (Get-NuText 'before.out.hdd' @('D')) -and -not (Test-NuBeforeDue)) 'page Before: on a hard disk the world is not offered, one sentence says so, and Play does not stop here'
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ Done = $true; UsedGB = 55.2 }; Update-NuBefore
        & $check (-not (& $seen 'NuBeforeWorld') -and (& $seen 'NuBeforeDone') -and -not (& $seen 'NuBeforeOut') -and -not (Test-NuBeforeDue)) 'page Before: what is ready is said and not asked again'
        Close-NuBefore; $s.Facts = New-NuBeforeSample @{ GameDir = '' }; Update-NuBefore
        & $check ((& $seen 'NuBeforeNoGame') -and -not (& $seen 'NuBeforeAskPanel')) 'page Before: without the game it says so and offers the folder'

        # The buttons call what they say.
        $told = @{ Choice = ''; Started = 0; Game = 0; Stopped = 0; Tune = '' }
        & {
            function Set-TexturesAheadChoice([string]$Mode, [int]$SizeGB = 0) { $told.Choice = "$Mode $SizeGB" }
            function Set-TexturesAheadWorld([bool]$On, [int]$RequestedGB = 0) { $told.Choice += " world $On $RequestedGB" }
            function Start-TexturesAhead { $told.Started++; $script:NuBeforeState.Facts.Running = $true }
            function Stop-TexturesAhead { $told.Stopped++ }
            function Start-Game { $told.Game++ }
            function Save-TxPlayAsked { }
            function Stop-NativeTune { }
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample; Show-NuPage 'Before'
            & $click $nu.NuBeforeFocus; $told.Plain = "$($told.Started)|$($told.Game)"; $told.Game = 0   # (nobody ticked anything: the game, and nothing is made)
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample; Show-NuPage 'Before'; $script:NuBeforeState.World = $true; Update-NuBefore
            & $click $nu.NuBeforeFocus
            $told.AfterGo = "$($told.Choice)|$($told.Started)|$($told.Game)|$(& $seen 'NuBeforeRunPanel')|$(& $seen 'NuBeforeAskPanel')|$($script:NuBeforeState.Waits)"
            & $click $nu.NuBeforePauseBtn
            $told.AfterPause = "$($told.Stopped)"
            # It is through: the game starts, once.
            $script:NuBeforeState.Facts.Running = $false; $script:NuBeforeState.Facts.JustDone = $true
            Update-NuBefore; Update-NuBefore
            $told.AfterDone = "$($told.Game)|$(Get-NuPage)"
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample; Show-NuPage 'Before'
            $told.Started = 0; $told.Game = 0
            & $click $nu.NuBeforeJustBtn
            $told.AfterJust = "$($told.Started)|$($told.Game)|$(Get-NuPage)"
            Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ Running = $true; Percent = 40; DoneGB = 22.1; OfGB = 55; Left = '9m 12s' }; Show-NuPage 'Before'
            $told.Run = "$(& $seen 'NuBeforeRunPanel')|$($nu.NuBeforeRunBar.Value)|$($nu.NuBeforeRunSay.Text)|$($nu.NuBeforeRunLeft.Text)"
            $told.Game = 0
            & $click $nu.NuBeforeAnywayBtn
            $told.AfterAnyway = "$($told.Game)|$(Get-NuPage)"
        }
        & $check ($told.Plain -ceq '0|1') "page Before: on 8 cores too the big button makes nothing that was not ticked ($($told.Plain))"
        & $check ($told.AfterGo -ceq 'recommended 30 world True 25|1|0|True|False|True') "page Before: the big button sets today's size, starts today's preparing and waits for it ($($told.AfterGo))"
        & $check ($told.AfterPause -ceq '1') "page Before: Pause pauses today's preparing ($($told.AfterPause))"
        & $check ($told.AfterDone -ceq '1|Play') "page Before: when it is through the game starts by itself, once ($($told.AfterDone))"
        & $check ($told.AfterJust -ceq '0|1|Play') "page Before: Just play starts the game and prepares nothing ($($told.AfterJust))"
        & $check ($told.Run -ceq "True|40|$(Get-NuText 'before.run.say' @(22.1, 55))|$(Get-NuText 'before.run.left' @('9m 12s'))") "page Before: while it gets ready it shows how far it is and how long it takes ($($told.Run))"
        & $check ($told.AfterAnyway -ceq '1|Play') "page Before: Play anyway starts the game ($($told.AfterAnyway))"

        Test-NuBeforeFirst $check $click $seen

        # A second Enter on Play, while the page comes up: nothing is answered. Half a second later the same press counts.
        $quick = @{ Game = 0 }
        & {
            function Test-NuLive { $true }
            function Start-NuSoon { $false }
            function Start-Game { $quick.Game++ }
            function Save-TxPlayAsked { }
            function Stop-NativeTune { }
            Show-NuPage 'Play'; Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample; Show-NuPage 'Before'
            & $click $nu.NuBeforeFocus; & $click $nu.NuBeforeJustBtn; $quick.Early = "$($quick.Game) $(Get-NuPage)"
            $script:NuState.Opening = 'Before'; $script:NuState.ShownAt = (Get-Date).AddSeconds(-5); & $click $nu.NuBeforeFocus; $quick.Opening = $quick.Game; $script:NuState.Opening = ''
            & $click $nu.NuBeforeFocus; $quick.Late = $quick.Game
        }
        & $check ($quick.Early -ceq '0 Before' -and $quick.Opening -eq 0 -and $quick.Late -eq 1) "page Before: a press while it comes up answers nothing, one after half a second does ($($quick.Early), $($quick.Opening), $($quick.Late))"

        # At rest nothing is read anew: a fresh look at the chosen drive that says the same is no change, another drive is one.
        $wasPlace = $script:PreparedNow
        $looks = try {
            & {
                function Get-NuLookStamp { 'the same' }
                $script:PreparedNow = @{ At = 'X:\one'; Gone = $false; Moved = $false; Named = 'X:\one'; When = [DateTime]::UtcNow }; $a = Get-NuBeforeLook
                $script:PreparedNow = @{ At = 'X:\one'; Gone = $false; Moved = $false; Named = 'X:\one'; When = [DateTime]::UtcNow.AddSeconds(4) }; $b = Get-NuBeforeLook
                $script:PreparedNow = @{ At = 'X:\one'; Gone = $true; Moved = $false; Named = 'X:\one'; When = [DateTime]::UtcNow }; $c = Get-NuBeforeLook
                "$([bool]$a) $($a -ceq $b) $($a -ceq $c)"
            }
        } finally { $script:PreparedNow = $wasPlace }
        & $check ($looks -ceq 'True True False') "page Before: a fresh look at the chosen drive that says the same is no reason to read all anew, one that is gone is ($looks)"

        # Remember my choice: kept in launcher.ini (a copy while the test runs), and Play then goes on; never in read-only mode.
        $wasRo = $script:ReadOnlyMode
        $iniWas = Read-LauncherIni $script:SettingsDir
        try {
            & {
                function Start-Game { }
                function Save-TxPlayAsked { }
                $script:ReadOnlyMode = $true
                Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample @{ ReadOnly = $true }; Show-NuPage 'Before'
                $script:NuBeforeState.Remember = $true
                & $click $nu.NuBeforeJustBtn
                $told.ReadOnly = "$((Read-LauncherIni $script:SettingsDir)['before_play_remember'])"
                $script:ReadOnlyMode = $false
                Close-NuBefore; $script:NuBeforeState.Facts = New-NuBeforeSample; Show-NuPage 'Before'
                $nu.NuBeforeRemember.IsChecked = $true   # (a raised click does not tick it, as a press does)
                & $click $nu.NuBeforeRemember
                & $click $nu.NuBeforeJustBtn
                $ini = Read-LauncherIni $script:SettingsDir
                $script:NuBeforeState.Facts = New-NuBeforeSample
                $told.Remembered = "$($ini['before_play_remember'])|$($ini['before_play_world'])|$(Test-NuBeforeDue)"
            }
        } finally { $script:ReadOnlyMode = $wasRo; try { Write-LauncherIni $script:SettingsDir $iniWas } catch { } }
        & $check ($told.ReadOnly -ceq '') "page Before: read-only mode writes nothing ($($told.ReadOnly))"
        & $check ($told.Remembered -ceq '1|0|False') "page Before: Remember my choice is kept, and Play then does not stop here ($($told.Remembered))"
    } finally {
        foreach ($k in @($was.Keys)) { $s[$k] = $was[$k] }
        $s.Stamp = ''; $s.View = ''
        $script:Readings = $wasReadings
        Show-NuPage 'Before'
    }
}
