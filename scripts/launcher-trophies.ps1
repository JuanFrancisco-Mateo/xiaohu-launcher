# The launcher's page "Trophies": what is won, how far the others are, and how the notice in the game looks and sounds.
# Dot-sourced by launcher-gui.ps1, whose settings, locale and drawing helpers it calls; works in Windows PowerShell 5.1 and
# pwsh 7. ASCII only. The list is the game's own file achievements.txt beside its settings (crates\xiaohu-hle\src\achievements.rs,
# trophies.rs): it is read here and never written. Names and words come from locales\*.json (trophy.*, launcher.trophies.*).
# Tried by scripts\tests\launcher-trophies.ps1 and, with its window, by launcher-gui.ps1 -SelfTest.

# As ON_BY_DEFAULT in crates\xiaohu-hle\src\trophies.rs.
$TrophiesOnByDefault = $false
$TrophyCount = 54
# As `metal` there.
$TrophyGold = 6, 13
$TrophySilver = 14, 16, 24, 29, 30, 39
# These are not told before they are won: they would give away what the story holds.
$TrophyHidden = 46, 47, 48, 49

# What the player can choose: the setting's name after XIAOHU_ and VICTORY_, its default, and its values with the word for each.
$TrophyChoices = [ordered]@{
    size   = @{ Name = 'TROPHY_SIZE'; Default = 'normal'; Words = [ordered]@{ 'small' = 'size_small'; 'normal' = 'size_normal'; 'large' = 'size_large' } }
    place  = @{ Name = 'TROPHY_PLACE'; Default = 'top'; Words = [ordered]@{ 'top' = 'place_top'; 'top-left' = 'place_top_left'; 'top-right' = 'place_top_right'; 'left' = 'place_left'; 'right' = 'place_right' } }
    volume = @{ Name = 'TROPHY_VOLUME'; Default = '50'; Words = [ordered]@{ '0' = 'volume_off'; '25' = 'volume_soft'; '50' = 'volume_normal'; '85' = 'volume_loud' } }
}

# The words where no locales\*.json can be read: those of locales\en.json.
$TrophiesEnglish = @{
    title = 'Trophies'; about = "The game's 54 trophies, kept on this PC only: no account, nothing is sent. What a save already has is taken over quietly."
    count = '{0} of {1} won'; record = 'Keep trophies'; record_about = 'The game counts its trophies itself; this writes down how far you are. From the next start.'
    notice = 'Show a notice'; notice_about = 'A small notice in the game when you win one. It waits for menus, the map, cutscenes and photo mode. From the next start.'
    size = 'Size of the notice'; size_small = 'Small'; size_normal = 'Normal'; size_large = 'Large'
    place = 'Place of the notice'; place_top = 'Top, middle'; place_top_left = 'Top left'; place_top_right = 'Top right'; place_left = 'Left edge'; place_right = 'Right edge'
    volume = 'Volume'; volume_off = 'Off'; volume_soft = 'Soft'; volume_normal = 'Normal'; volume_loud = 'Loud'
    show_all = 'All'; show_won = 'Won'; show_open = 'Still open'; hidden = 'Hidden trophy'; hidden_about = 'Click to see what it is.'
    won_on = 'Won on {0}'; won_before = 'Your save already had it'
    off_note = 'Trophies are switched off. Switch them on and start the game: what your save has shows up here.'
    none_yet = 'Nothing written down yet. Start the game and load your save: what it has shows up here.'
    unreadable = 'The list of trophies cannot be read: {0}'; empty = 'Nothing here yet.'; not_saved = 'Not saved: {0}'
}

function Get-TrophiesWord([hashtable]$Words, [string]$Key) { return (Resolve-LocaleText $Words "launcher.trophies.$Key" $TrophiesEnglish[$Key]) }

# The game's file. State: 'none' (it is not there), 'ok', 'unreadable'. Percent and Won (seconds since 1970) by number.
# The same rules as `parse_file` and `parse_notes` in achievements.rs.
function Read-Trophies([string]$Path) {
    $got = @{ State = 'none'; Percent = @{}; Won = @{}; Error = '' }
    if (-not $Path -or -not [IO.File]::Exists($Path)) { return $got }
    try {
        # The game puts a new file in its place at any time: it is not held here.
        $s = New-Object IO.FileStream($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, ([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
        try { $text = (New-Object IO.StreamReader($s, [Text.Encoding]::UTF8, $true)).ReadToEnd() } finally { $s.Dispose() }
    } catch { $got.State = 'unreadable'; $got.Error = $_.Exception.GetBaseException().Message; return $got }
    $lines = 0
    [int64]$n = 0; [int64]$v = 0
    foreach ($line in $text.TrimStart([char]0xFEFF) -split "`n") {
        $line = $line.Trim()
        if ($line -cmatch '^# won\s+(\d{1,9})\s+(\d{1,15})$') {
            $n = [int64]$Matches[1]; $v = [int64]$Matches[2]
            if (-not $got.Won.ContainsKey([int]$n) -or $v -lt $got.Won[[int]$n]) { $got.Won[[int]$n] = $v }
            continue
        }
        if (-not $line -or $line[0] -eq '#') { continue }
        $lines++
        if ($line -match '^(\d{1,9})\s+(\d{1,9})$') {
            $n = [int64]$Matches[1]; $v = [Math]::Min([int64]100, [int64]$Matches[2])
            if (-not $got.Percent.ContainsKey([int]$n) -or $v -gt $got.Percent[[int]$n]) { $got.Percent[[int]$n] = [int]$v }
        }
    }
    if ($lines -and -not $got.Percent.Count) { $got.State = 'unreadable'; $got.Error = [IO.Path]::GetFileName($Path); return $got }
    $got.State = 'ok'
    return $got
}

function Get-TrophyMetal([int]$Number) { if ($Number -in $TrophyGold) { 'gold' } elseif ($Number -in $TrophySilver) { 'silver' } else { 'bronze' } }

# A setting as the game reads it: XIAOHU_ first, then VICTORY_; '' when neither says anything.
function Get-TrophySetting($Map, [string]$Name) {
    foreach ($k in "XIAOHU_$Name", "VICTORY_$Name") {
        if ($Map.ContainsKey($k)) { $v = "$($Map[$k])".Trim().Trim('"').Trim(); if ($v) { return $v } }
    }
    return ''
}

function Test-TrophySwitch($Map, [string]$Name, [bool]$Default) {
    switch ((Get-TrophySetting $Map $Name).ToLowerInvariant()) {
        { $_ -in '1', 'on', 'true', 'yes' } { return $true }
        { $_ -in '0', 'off', 'false', 'no' } { return $false }
    }
    return $Default
}

# What is chosen now. A volume between the four words counts as the nearest one here; it is not changed by that.
function Get-TrophyWish($Map) {
    $wish = @{ Record = (Test-TrophySwitch $Map 'TROPHIES' $TrophiesOnByDefault); Notice = (Test-TrophySwitch $Map 'TROPHY_NOTICE' $true) }
    foreach ($id in @($TrophyChoices.Keys)) {
        $c = $TrophyChoices[$id]
        $said = (Get-TrophySetting $Map $c.Name).ToLowerInvariant()
        $wish[$id] = $c.Default
        if ($id -eq 'volume' -and $said -match '^\d{1,3}$') { $wish[$id] = [string]@($c.Words.Keys | Sort-Object { [Math]::Abs([int]$_ - [int]$said) })[0] }
        elseif ($said -in @($c.Words.Keys)) { $wish[$id] = $said }
    }
    return $wish
}

# Changes one setting in the lines of victory-settings.txt: the one the player touched and no other. The same setting under its
# old name goes, or it would say something else.
function Set-TrophySetting($Entries, [string]$Name, [string]$Value) {
    [void](Set-SettingEntry $Entries "XIAOHU_$Name" $Value)
    while (@($Entries | Where-Object { $_.Kind -eq 'setting' -and $_.Name -ieq "VICTORY_$Name" }).Count) { [void](Remove-SettingEntry $Entries '' "VICTORY_$Name") }
}

# The trophies as the page shows them: those won first, the last one on top, then those that are nearest. $Shown: the hidden
# ones the player has clicked on.
function Get-TrophyList([hashtable]$Words, $Read, [int[]]$Shown = @(), [string]$Filter = 'all', [string]$Tag = 'en') {
    try { $culture = [Globalization.CultureInfo]::GetCultureInfo($Tag) } catch { $culture = [Globalization.CultureInfo]::InvariantCulture }
    $all = foreach ($n in 1..$TrophyCount) {
        $percent = if ($Read.Percent.ContainsKey($n)) { [int]$Read.Percent[$n] } else { 0 }
        $won = $percent -ge 100
        $hidden = -not $won -and $n -in $TrophyHidden -and $n -notin $Shown
        $at = if ($won -and $Read.Won.ContainsKey($n)) { [int64]$Read.Won[$n] } else { [int64]0 }
        $key = 'trophy.{0:00}' -f $n
        $foot = ''
        if ($won) {
            $foot = Get-TrophiesWord $Words 'won_before'
            if ($at -gt 0) { try { $foot = (Get-TrophiesWord $Words 'won_on') -f ([DateTimeOffset]::FromUnixTimeSeconds($at).LocalDateTime.ToString('d', $culture)) } catch { } }
        }
        [pscustomobject]@{
            Number = $n; Metal = Get-TrophyMetal $n; Percent = $percent; Won = $won; At = $at; Hidden = $hidden; Foot = $foot
            Name = if ($hidden) { Get-TrophiesWord $Words 'hidden' } else { Resolve-LocaleText $Words "$key.name" "Trophy $n" }
            About = if ($hidden) { '' } else { Resolve-LocaleText $Words "$key.text" '' }
        }
    }
    $some = @($all | Where-Object { $Filter -eq 'all' -or ($Filter -eq 'won') -eq $_.Won })
    return @($some | Sort-Object @{ Expression = 'Percent'; Descending = $true }, @{ Expression = 'At'; Descending = $true }, Number)
}

# ---- Drawing ----------------------------------------------------------------------------------------------------

# The cup, by the outline crates\xiaohu-gpu\src\overlay\trophy.rs draws: from -1 to 1 each way, here from 0 to 2. (Its two sides are 21 points
# each, d from 0 to 1: 1 +- max(0.09, 0.56 * sqrt(1 - d^3)) across and 0.22 + 1.02 * d down. Worked out once: at each start it took 0.07 s.)
$TrophyCupBody = 'F1 M0.36,0.08 H1.64 V0.23 H0.36 Z M1.56,0.22 L1.56,0.271 L1.56,0.322 L1.559,0.373 L1.558,0.424 L1.556,0.475 L1.552,0.526 L1.548,0.577 L1.542,0.628 L1.534,0.679 L1.524,0.73 L1.511,0.781 L1.496,0.832 L1.477,0.883 L1.454,0.934 L1.426,0.985 L1.391,1.036 L1.348,1.087 L1.292,1.138 L1.211,1.189 L1.09,1.24 L0.91,1.24 L0.789,1.189 L0.708,1.138 L0.652,1.087 L0.609,1.036 L0.574,0.985 L0.546,0.934 L0.523,0.883 L0.504,0.832 L0.489,0.781 L0.476,0.73 L0.466,0.679 L0.458,0.628 L0.452,0.577 L0.448,0.526 L0.444,0.475 L0.442,0.424 L0.441,0.373 L0.44,0.322 L0.44,0.271 L0.44,0.22 Z M0.91,1.1 H1.09 V1.6 H0.91 Z M0.7,1.52 H1.3 V1.7 H0.7 Z M0.52,1.68 H1.48 V1.9 H0.52 Z'
$TrophyCupHandles = 'M0.155,0.62 a0.265,0.265 0 1 1 0.53,0 a0.265,0.265 0 1 1 -0.53,0 M1.315,0.62 a0.265,0.265 0 1 1 0.53,0 a0.265,0.265 0 1 1 -0.53,0'
$TrophyColours = @{ bronze = '#E8A268', '#96562C', '#FFD6B0'; silver = '#E8EEF7', '#8895AD', '#FFFFFF'; gold = '#FFD65C', '#DE8E12', '#FFF4C4'; open = '#4A4B50', '#2F3034', '#4A4B50' }

function Get-TrophyCupXaml([string]$Metal, [double]$Size, [string]$More = '') {
    $c = $TrophyColours[$Metal]
    $fill = "<LinearGradientBrush StartPoint=`"0.05,0`" EndPoint=`"0.95,0`"><GradientStop Color=`"$($c[0])`" Offset=`"0`"/><GradientStop Color=`"$($c[0])`" Offset=`"0.2`"/><GradientStop Color=`"$($c[2])`" Offset=`"0.31`"/><GradientStop Color=`"$($c[0])`" Offset=`"0.42`"/><GradientStop Color=`"$($c[1])`" Offset=`"1`"/></LinearGradientBrush>"
    return "<Viewbox Width=`"$Size`" Height=`"$Size`" $More><Canvas Width=`"2`" Height=`"2`"><Path Data=`"$TrophyCupHandles`" Stroke=`"$($c[1])`" StrokeThickness=`"0.13`"/><Path Data=`"$TrophyCupBody`"><Path.Fill>$fill</Path.Fill></Path></Canvas></Viewbox>"
}

function Get-TrophyCardXaml($T, [string]$ClickWord) {
    $x = { param($s) ConvertTo-XmlText "$s" }
    $won = $T.Won
    $foot = ''
    if ($T.Hidden) { $foot = "<Button x:Name=`"Reveal$($T.Number)`" Content=`"$(& $x $ClickWord)`" HorizontalAlignment=`"Left`" Padding=`"8,3`" Margin=`"-8,3,0,0`" FontSize=`"12.5`"/>" }
    if ($won) { $foot = "<TextBlock Text=`"$(& $x $T.Foot)`" Foreground=`"#6EE7B7`" FontSize=`"12`" Margin=`"0,6,0,0`" TextWrapping=`"Wrap`"/>" }
    elseif ($T.Percent -gt 0) {
        $foot += "<Grid Margin=`"0,8,0,0`"><Grid.ColumnDefinitions><ColumnDefinition Width=`"*`"/><ColumnDefinition Width=`"46`"/></Grid.ColumnDefinitions>" +
            "<Border Height=`"6`" CornerRadius=`"3`" Background=`"#333437`" VerticalAlignment=`"Center`"><Grid><Grid.ColumnDefinitions><ColumnDefinition Width=`"$($T.Percent)*`"/><ColumnDefinition Width=`"$(100 - $T.Percent)*`"/></Grid.ColumnDefinitions><Border CornerRadius=`"3`" Background=`"#F59E0B`"/></Grid></Border>" +
            "<TextBlock Grid.Column=`"1`" Text=`"$($T.Percent) %`" Foreground=`"#C8D2E3`" FontSize=`"12`" HorizontalAlignment=`"Right`"/></Grid>"
    }
    $about = if ($T.About) { "<TextBlock Text=`"$(& $x $T.About)`" Foreground=`"#B6B7BE`" FontSize=`"12.5`" Margin=`"0,2,0,0`" TextWrapping=`"Wrap`"/>" } else { '' }
    return "<Border Background=`"$(if ($won) { '#1D1D1F' } else { '#151517' })`" BorderBrush=`"$(if ($won) { '#3A3120' } else { '#2B2B2E' })`" BorderThickness=`"1`" CornerRadius=`"14`" Padding=`"14,12`" Margin=`"0,0,12,12`">" +
        "<Grid><Grid.ColumnDefinitions><ColumnDefinition Width=`"56`"/><ColumnDefinition Width=`"*`"/></Grid.ColumnDefinitions>" +
        (Get-TrophyCupXaml $(if ($won) { $T.Metal } else { 'open' }) 40 'HorizontalAlignment="Left" VerticalAlignment="Top" Margin="0,2,0,0"') +
        "<StackPanel Grid.Column=`"1`"><TextBlock Text=`"$(& $x $T.Name)`" Foreground=`"$(if ($won) { '#F8FAFC' } else { '#B9C4D8' })`" FontSize=`"14.5`" FontWeight=`"SemiBold`" TextWrapping=`"Wrap`"/>$about$foot</StackPanel></Grid></Border>"
}

function ConvertFrom-TrophyXaml([string]$Inner, [string]$Type, [string]$Attributes = '') {
    return [Windows.Markup.XamlReader]::Parse("<$Type xmlns=`"http://schemas.microsoft.com/winfx/2006/xaml/presentation`" xmlns:x=`"http://schemas.microsoft.com/winfx/2006/xaml`" $Attributes>$Inner</$Type>")
}

# ---- The page ---------------------------------------------------------------------------------------------------

$script:TrophyFilter = 'all'
$script:TrophiesShown = @()
$script:TrophiesStamp = ''
$script:TrophiesSyncing = $false

function Get-TrophiesFile {
    if ($Snapshot) {
        if (-not $SnapshotModsRoot) { return '' }
        return (Join-Path $SnapshotModsRoot 'localappdata\victory\data\7952987A\achievements.txt')
    }
    # One list for all playthroughs: beside the first one's settings.
    try { $data = Get-GameDataDir (Read-VictorySettingsMap (Get-SettingsPath)) $repo } catch { $data = '' }
    if ($data) { return (ConvertTo-LongPath (Join-Path $data '7952987A\achievements.txt')) }
    return ''
}

# Keeps what the player has just chosen on the page.
function Save-TrophySetting([string]$TrophySettingName, [string]$TrophySettingValue) {
    if ($script:TrophiesSyncing) { return }
    Invoke-SettingsChange { param($entries) Set-TrophySetting $entries $TrophySettingName $TrophySettingValue; "XIAOHU_$TrophySettingName = $TrophySettingValue." } @("XIAOHU_$TrophySettingName")
    $script:TrophiesProblem = if ($script:SettingsSaved) { '' } else { [string]$ui.SetStatus.Text }
    Update-TrophiesUi
}
$script:TrophiesProblem = ''

function New-TrophyRow([string]$Label, [string]$About, $Control) {
    $more = if ($About) { "<TextBlock Text=`"$(ConvertTo-XmlText $About)`" Foreground=`"#B6B7BE`" FontSize=`"12`" Margin=`"0,2,0,0`" TextWrapping=`"Wrap`"/>" } else { '' }
    $row = ConvertFrom-TrophyXaml "<Grid.ColumnDefinitions><ColumnDefinition Width=`"*`"/><ColumnDefinition Width=`"Auto`"/></Grid.ColumnDefinitions><StackPanel Margin=`"0,0,16,0`" VerticalAlignment=`"Center`"><TextBlock Text=`"$(ConvertTo-XmlText $Label)`" Foreground=`"#EEF2F8`" FontWeight=`"SemiBold`" FontSize=`"14`" TextWrapping=`"Wrap`"/>$more</StackPanel>" 'Grid' 'Margin="0,6,0,6"'
    [Windows.Controls.Grid]::SetColumn($Control, 1)
    $Control.VerticalAlignment = 'Center'
    [Windows.Automation.AutomationProperties]::SetName($Control, $Label)
    [void]$row.Children.Add($Control)
    return $row
}

function New-TrophyToggle([string]$Name, [bool]$On, [hashtable]$Words) {
    $t = New-Object Windows.Controls.Primitives.ToggleButton
    $t.Style = $ui.RootBorder.FindResource('F1Toggle')
    $t.IsChecked = $On
    $t.Content = Format-TitleCaseChoice (Resolve-LocaleText $Words $(if ($On) { 'menu.choice.on' } else { 'menu.choice.off' }) $(if ($On) { 'On' } else { 'Off' }))
    $t.ToolTip = "XIAOHU_$Name"
    $t.Tag = $Name
    $t.Add_Click({ param($s, $e) Save-TrophySetting ([string]$s.Tag) $(if ($s.IsChecked) { '1' } else { '0' }) })
    return $t
}

function New-TrophyCombo([string]$Id, [string]$Now, [hashtable]$Words) {
    $c = $TrophyChoices[$Id]
    $box = New-Object Windows.Controls.ComboBox
    $box.Style = $ui.RootBorder.FindResource('F1Combo')
    $box.ToolTip = "XIAOHU_$($c.Name)"
    $box.Tag = $c.Name
    foreach ($v in @($c.Words.Keys)) {
        $item = New-Object Windows.Controls.ComboBoxItem
        $item.Content = Get-TrophiesWord $Words $c.Words[[string]$v]
        $item.Tag = $v
        [void]$box.Items.Add($item)
        if ($v -eq $Now) { $box.SelectedItem = $item }
    }
    $box.Add_SelectionChanged({ param($s, $e) if ($s.SelectedItem) { Save-TrophySetting ([string]$s.Tag) ([string]$s.SelectedItem.Tag) } })
    return $box
}

# Two cards beside each other where there is room.
function Set-TrophyColumns([double]$Width) {
    if ($script:TrophyGrid -and $Width -gt 0) { $n = if ($Width -ge 640) { 2 } else { 1 }; if ($script:TrophyGrid.Columns -ne $n) { $script:TrophyGrid.Columns = $n } }
}

function Update-TrophiesUi {
    if (-not $ui.TrophiesHost) { return }
    $file = Get-TrophiesFile
    $entries = Read-SettingsFile (Get-SettingsPath)
    $tag = Resolve-LocaleTag (Get-DesiredLocaleTag $entries)
    $wish = Get-TrophyWish (Get-EntriesKeyMap $entries)
    $stamp = @($file, (Get-FileStamp $file), $tag, $script:TrophyFilter, ($script:TrophiesShown -join ','), $script:TrophiesProblem) + @($wish.Keys | Sort-Object | ForEach-Object { "$_=$($wish[$_])" }) -join '|'
    if ($stamp -eq $script:TrophiesStamp) { return }
    $words = (Read-LocaleCatalog $repo $tag).Messages
    $w = { param($k) Get-TrophiesWord $words $k }
    $read = Read-Trophies $file
    $all = Get-TrophyList $words $read $script:TrophiesShown 'all' $tag
    $won = @($all | Where-Object { $_.Won }).Count
    $script:TrophiesSyncing = $true
    try {
        $page = $ui.TrophiesHost
        $page.Children.Clear()
        [void]$page.Children.Add((ConvertFrom-TrophyXaml '' 'TextBlock' "Text=`"$(ConvertTo-XmlText (& $w 'title'))`" FontFamily=`"Segoe UI Variable Display, Segoe UI`" FontSize=`"46`" FontWeight=`"Bold`" Foreground=`"#FAFAFA`" Margin=`"-1,0,0,0`""))
        [void]$page.Children.Add((ConvertFrom-TrophyXaml '' 'TextBlock' "Text=`"$(ConvertTo-XmlText (& $w 'about'))`" Foreground=`"#B6B7BE`" FontSize=`"14`" LineHeight=`"21`" TextWrapping=`"Wrap`" Margin=`"0,4,0,20`""))

        # How far: the cup, the number, the bar.
        $parts = '<ColumnDefinition/>' * $TrophyCount
        $bar = if ($won) { "<Border Grid.ColumnSpan=`"$won`" CornerRadius=`"4`" Background=`"#F59E0B`"/>" } else { '' }
        $head = ConvertFrom-TrophyXaml ("<Grid><Grid.ColumnDefinitions><ColumnDefinition Width=`"78`"/><ColumnDefinition Width=`"*`"/></Grid.ColumnDefinitions>" + (Get-TrophyCupXaml $(if ($won) { 'gold' } else { 'open' }) 56 'HorizontalAlignment="Left"') +
            "<StackPanel Grid.Column=`"1`" VerticalAlignment=`"Center`"><TextBlock Text=`"$(ConvertTo-XmlText ((& $w 'count') -f $won, $TrophyCount))`" Foreground=`"#F8FAFC`" FontSize=`"20`" FontWeight=`"SemiBold`"/>" +
            "<Border Height=`"8`" CornerRadius=`"4`" Background=`"#333437`" Margin=`"0,9,0,0`"><Grid><Grid.ColumnDefinitions>$parts</Grid.ColumnDefinitions>$bar</Grid></Border></StackPanel></Grid>") 'Border' 'Margin="0,0,0,14"'
        $head.Style = $ui.RootBorder.FindResource('Card')
        [void]$page.Children.Add($head)

        $note = if ($script:TrophiesProblem) { $script:TrophiesProblem }
        elseif ($read.State -eq 'unreadable') { (& $w 'unreadable') -f $read.Error }
        elseif (-not $wish.Record -and $won -eq 0) { & $w 'off_note' }
        elseif ($read.State -eq 'none' -or -not $read.Percent.Count) { & $w 'none_yet' }
        else { '' }
        if ($note) {
            $box = ConvertFrom-TrophyXaml "<TextBlock Text=`"$(ConvertTo-XmlText $note)`" TextWrapping=`"Wrap`" Foreground=`"#F1DDB8`" FontSize=`"13`"/>" 'Border' 'Margin="0,0,0,14"'
            $box.Style = $ui.RootBorder.FindResource('WarnCard')
            [void]$page.Children.Add($box)
        }

        # What can be chosen.
        $set = New-Object Windows.Controls.Border
        $set.Style = $ui.RootBorder.FindResource('Card')
        $set.Margin = New-Object Windows.Thickness(0, 0, 0, 16)
        $rows = New-Object Windows.Controls.StackPanel
        $set.Child = $rows
        [void]$rows.Children.Add((New-TrophyRow (& $w 'record') (& $w 'record_about') (New-TrophyToggle 'TROPHIES' $wish.Record $words)))
        $notice = New-TrophyRow (& $w 'notice') (& $w 'notice_about') (New-TrophyToggle 'TROPHY_NOTICE' $wish.Notice $words)
        $notice.IsEnabled = $wish.Record
        [void]$rows.Children.Add($notice)
        foreach ($id in @($TrophyChoices.Keys)) {
            $row = New-TrophyRow (& $w $id) '' (New-TrophyCombo $id $wish[$id] $words)
            $row.IsEnabled = $wish.Record -and $wish.Notice
            [void]$rows.Children.Add($row)
        }
        [void]$page.Children.Add($set)

        # Which ones are shown.
        $tabs = New-Object Windows.Controls.WrapPanel
        $tabs.Margin = New-Object Windows.Thickness(0, 0, 0, 12)
        foreach ($f in @(, @('all', 'show_all', $TrophyCount)) + @(, @('won', 'show_won', $won)) + @(, @('open', 'show_open', ($TrophyCount - $won)))) {
            $tab = New-Object Windows.Controls.RadioButton
            $tab.Style = $ui.RootBorder.FindResource('SubTab')
            $tab.GroupName = 'TrophyFilter'
            $tab.Content = "$(& $w $f[1])  $($f[2])"
            $tab.Tag = $f[0]
            $tab.IsChecked = $f[0] -eq $script:TrophyFilter
            $tab.Add_Checked({ param($s, $e) if (-not $script:TrophiesSyncing) { $script:TrophyFilter = [string]$s.Tag; Update-TrophiesUi } })
            [void]$tabs.Children.Add($tab)
        }
        [void]$page.Children.Add($tabs)

        $list = @(if ($script:TrophyFilter -eq 'all') { $all } else { Get-TrophyList $words $read $script:TrophiesShown $script:TrophyFilter $tag })
        $script:TrophyGrid = $null
        if ($list.Count) {
            $click = & $w 'hidden_about'
            $grid = ConvertFrom-TrophyXaml (@($list | ForEach-Object { Get-TrophyCardXaml $_ $click }) -join '') 'UniformGrid' 'Columns="2" Margin="0,0,-12,0"'
            foreach ($t in @($list | Where-Object { $_.Hidden })) {
                $b = $grid.FindName("Reveal$($t.Number)")
                $b.Style = $ui.RootBorder.FindResource('GhostBtn')
                $b.Tag = $t.Number
                $b.Add_Click({ param($s, $e) $script:TrophiesShown = @($script:TrophiesShown) + [int]$s.Tag; Update-TrophiesUi })
            }
            $script:TrophyGrid = $grid
            [void]$page.Children.Add($grid)
            Set-TrophyColumns $page.ActualWidth
        } else {
            [void]$page.Children.Add((ConvertFrom-TrophyXaml '' 'TextBlock' "Text=`"$(ConvertTo-XmlText (& $w 'empty'))`" Foreground=`"#B6B7BE`" Margin=`"2,4,0,0`""))
        }
        $script:TrophiesStamp = $stamp
    } finally { $script:TrophiesSyncing = $false }
}

# Called once the window is built.
function Initialize-TrophiesPage {
    $ui.NavTrophies.Add_Checked({ Show-Page 'Trophies' })
    $ui.TrophiesHost.Add_SizeChanged({ param($s, $e) Set-TrophyColumns $e.NewSize.Width })
}

# With the window, off screen (launcher-gui.ps1 -SelfTest): the page of a made-up player.
function Test-TrophiesPage([scriptblock]$Check, [string]$Dir) {
    $wasFile = ${function:Get-TrophiesFile}; $wasSettings = $script:SettingsFileOverride; $wasDir = $script:SettingsDir
    try {
        [void][IO.Directory]::CreateDirectory($Dir)
        $script:SettingsDir = $Dir
        $script:SettingsFileOverride = Join-Path $Dir 'victory-settings.txt'
        $script:TrophyTestFile = Join-Path $Dir 'achievements.txt'
        ${function:script:Get-TrophiesFile} = { $script:TrophyTestFile }
        [IO.File]::WriteAllText($script:SettingsFileOverride, "# mine`r`nVICTORY_VSYNC=1`r`nVICTORY_TROPHY_SIZE=large`r`nXIAOHU_LANGUAGE=en`r`n")
        $script:TrophiesStamp = ''; $script:TrophiesShown = @(); $script:TrophyFilter = 'all'
        $texts = { param($o) if ($o -is [Windows.Controls.TextBlock]) { $o.Text } elseif ($o -is [Windows.Controls.ContentControl] -and $o.Content -is [string]) { $o.Content }; if ($o -is [Windows.DependencyObject]) { foreach ($c in [Windows.LogicalTreeHelper]::GetChildren($o)) { if ($c -is [Windows.DependencyObject]) { & $texts $c } } } }
        $all = { @(& $texts $ui.TrophiesHost) }
        Show-Page 'Trophies'
        $t = & $all
        & $Check ($ui.PageTrophies.Visibility -eq 'Visible' -and $t -contains '0 of 54 won' -and $t -contains $TrophiesEnglish.off_note -and $script:TrophyGrid.Children.Count -eq 54) 'trophies: without a file and switched off the page says so and shows all 54'
        & $Check (@($t | Where-Object { $_ -eq 'Hidden trophy' }).Count -eq 4 -and $t -notcontains 'The truth is out there') 'trophies: the four of the story are not given away'
        [IO.File]::WriteAllText($script:TrophyTestFile, "# x`n# taken over`n# won 19 1798310619`n19`t100`n2`t100`n18`t45`n49`t100`n")
        Update-TrophiesUi
        $t = & $all
        & $Check ($t -contains '3 of 54 won' -and $t -contains '45 %' -and $t -contains 'The truth is out there' -and $t -contains 'Your save already had it' -and @($t | Where-Object { $_ -like 'Won on *' }).Count -eq 1) 'trophies: what the game wrote down shows, with its day; one of the story that is won has its name'
        $script:TrophyGrid.FindName('Reveal46').RaiseEvent((New-Object Windows.RoutedEventArgs([Windows.Controls.Primitives.ButtonBase]::ClickEvent)))
        $t = & $all
        & $Check ($t -contains 'Personal best' -and @($t | Where-Object { $_ -eq 'Hidden trophy' }).Count -eq 2) 'trophies: a click tells one hidden trophy and no other'
        $script:TrophyFilter = 'won'; Update-TrophiesUi
        & $Check ($script:TrophyGrid.Children.Count -eq 3) 'trophies: the won ones alone'
        $toggle = @($ui.TrophiesHost.Children | Where-Object { $_ -is [Windows.Controls.Border] -and $_.Child -is [Windows.Controls.StackPanel] })[0].Child.Children[0].Children[1]
        $toggle.IsChecked = $true
        $toggle.RaiseEvent((New-Object Windows.RoutedEventArgs([Windows.Controls.Primitives.ButtonBase]::ClickEvent)))
        $said = [IO.File]::ReadAllText($script:SettingsFileOverride)
        & $Check ($said -match '(?m)^XIAOHU_TROPHIES=1\r?$' -and $said -match '(?m)^VICTORY_VSYNC=1\r?$' -and $said -match '(?m)^VICTORY_TROPHY_SIZE=large\r?$' -and $said -notmatch 'TROPHY_PLACE|TROPHY_VOLUME|TROPHY_NOTICE') 'trophies: switched on, that one line is written and the others stay as they were'
        Save-TrophySetting 'TROPHY_SIZE' 'small'
        $said = [IO.File]::ReadAllText($script:SettingsFileOverride)
        & $Check ($said -match '(?m)^XIAOHU_TROPHY_SIZE=small\r?$' -and $said -notmatch 'VICTORY_TROPHY_SIZE') 'trophies: a new choice takes the place of the same one under its old name'
    } catch { & $Check $false "trophies: the page ($($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber))" }
    finally {
        ${function:script:Get-TrophiesFile} = $wasFile; $script:SettingsFileOverride = $wasSettings; $script:SettingsDir = $wasDir
        $script:TrophiesStamp = ''; $script:TrophiesShown = @(); $script:TrophyFilter = 'all'; $script:TrophiesProblem = ''
        Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
