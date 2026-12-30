# The launcher window's own texts in the player's language. Loaded by launcher-gui.ps1.
#
# The window is written in English: its XAML, and what the script puts into it later. Nothing there names a key. This file looks
# the English text up among launcher.ui.* of locales\en.json and shows the text of the same key in the player's language: once
# for every element of the window, and again whenever the script changes a text of an element that has a name. A text without a
# key stays English. In English nothing is walked and nothing is watched.
#
# A new text in the window needs its key in all files of locales\ (scripts\tests\launcher-language.ps1 fails without it).
# {0} in a text stands for what the script fills in ('Mode {0}'); what stands there is looked up as well ('Render scale: {0}').

$UiText = @{ Tag = 'en'; Table = $null; Items = $null; Named = @{}; Busy = $false; Memo = (New-Object 'System.Collections.Generic.Dictionary[string,string]' ([StringComparer]::Ordinal)) }

# English text -> text of the language, from the two catalogs of Read-LocaleCatalog (key -> text).
function New-UiTextTable([hashtable]$English, [hashtable]$Own) {
    $exact = New-Object 'System.Collections.Generic.Dictionary[string,string]' ([StringComparer]::Ordinal)
    $forms = @()
    foreach ($key in @($English.Keys | Where-Object { $_ -like 'launcher.ui.*' -or $_ -in 'launcher.reset.title', 'launcher.reset.about', 'launcher.trophies.title' } | Sort-Object)) {
        $en = [string]$English[$key]
        $to = [string]$Own[$key]
        if (-not $en) { continue }
        if (-not $to) { $to = $en }
        if ($en -notmatch '\{\d\}') { if (-not $exact.ContainsKey($en)) { $exact[$en] = $to }; continue }
        $fixed = ($en -replace '\{\d\}', '').Length
        # ('{0} on', '{0} mods': only a number goes there, or half of what is ever said would fit.)
        $any = if ($fixed -lt 12 -and $en.StartsWith('{0}')) { '[\d.,]+(?: [KMGT]B)?' } else { '.+?' }
        $seen = @{}
        $re = [regex]::Replace([regex]::Escape($en), '\\\{(\d)\}', {
                param($m)
                $n = $m.Groups[1].Value
                if ($seen[$n]) { return "\k<a$n>" }
                $seen[$n] = $true
                return "(?<a$n>$any)"
            })
        $forms += [pscustomobject]@{ Fixed = $fixed; To = $to; Match = (New-Object regex ("\A$re\z", [Text.RegularExpressions.RegexOptions]::Singleline)); Marks = @($seen.Keys) }
    }
    return @{ Exact = $exact; Forms = @($forms | Sort-Object -Property Fixed -Descending) }
}

# A text that is one of the table's as a whole; '' for none.
function Find-UiForm([hashtable]$Table, [string]$Text, [int]$Depth) {
    foreach ($f in $Table.Forms) {
        $m = $f.Match.Match($Text)
        if (-not $m.Success) { continue }
        $out = $f.To
        foreach ($n in $f.Marks) {
            $in = $m.Groups["a$n"].Value
            $said = Find-UiText $Table $in ($Depth + 1)
            if (-not $said) { $said = $in }
            $out = $out.Replace("{$n}", $said)
        }
        return $out
    }
    return ''
}

# Pieces the script joined with $Between; the longest run that has a text goes first. $All: every piece must have one.
function Find-UiPieces([hashtable]$Table, [string[]]$Pieces, [string]$Between, [int]$Depth, [bool]$All) {
    $out = @()
    $hit = $false
    for ($i = 0; $i -lt $Pieces.Count) {
        $said = ''
        for ($j = $Pieces.Count - 1; $j -gt $i; $j--) {
            $run = $Pieces[$i..$j] -join $Between
            if ($Table.Exact.ContainsKey($run)) { $said = $Table.Exact[$run]; break }
        }
        if (-not $said) { $j = $i; $said = Find-UiText $Table $Pieces[$i] ($Depth + 1) }
        if ($said) { $hit = $true; $out += $said } elseif ($All) { return '' } else { $out += $Pieces[$i] }
        $i = $j + 1
    }
    if ($hit) { return ($out -join $Between) }
    return ''
}

# The text in the language of $Table; '' where the table has none for it.
function Find-UiText([hashtable]$Table, [string]$Text, [int]$Depth = 0) {
    if (-not $Text -or $Depth -gt 4 -or $Text -cnotmatch '[A-Za-z]{2}') { return '' }
    if ($Table.Exact.ContainsKey($Text)) { return $Table.Exact[$Text] }
    if ($Text.Contains('  |  ')) { return (Find-UiPieces $Table ($Text -split '  \|  ') '  |  ' $Depth $false) }
    $said = Find-UiForm $Table $Text $Depth
    if ($said) { return $said }
    if ($Text.Contains('; ')) { $said = Find-UiPieces $Table ($Text -split '; ') '; ' $Depth $false; if ($said) { return $said } }
    if ($Depth -and $Text.Contains(', ')) { return (Find-UiPieces $Table ($Text -split ', ') ', ' $Depth $false) }
    $sentences = $Text -csplit '(?<=[.!?)]) (?=[A-Z])'
    if ($sentences.Count -gt 1) { return (Find-UiPieces $Table $sentences ' ' $Depth $true) }
    return ''
}

# What to show for an English text of the window: itself where there is nothing else.
function Get-UiText([string]$Text) {
    if (-not $UiText.Table -or -not $Text) { return $Text }
    if ($UiText.Memo.ContainsKey($Text)) { return $UiText.Memo[$Text] }
    $said = ''
    try { $said = Find-UiText $UiText.Table $Text } catch { }
    if (-not $said) { $said = $Text }
    if ($UiText.Memo.Count -gt 2000) { $UiText.Memo.Clear() }
    $UiText.Memo[$Text] = $said
    return $said
}

# The properties of an element that hold a text of its own: no binding, no icon, no typed text.
function Get-UiTextProperties($Element) {
    $all = @()
    if ($Element -is [Windows.Controls.TextBlock]) {
        # (A line made of several runs is left alone: setting its text would throw them away.)
        if ($Element.Inlines.Count -le 1 -and -not ($Element.Inlines.FirstInline -and $Element.Inlines.FirstInline -isnot [Windows.Documents.Run])) { $all += , @('Text', [Windows.Controls.TextBlock]::TextProperty) }
    } elseif ($Element -is [Windows.Controls.AccessText]) { $all += , @('Text', [Windows.Controls.AccessText]::TextProperty) }
    elseif ($Element -is [Windows.Controls.ContentControl]) {
        $all += , @('Content', [Windows.Controls.ContentControl]::ContentProperty)
        if ($Element -is [Windows.Controls.HeaderedContentControl]) { $all += , @('Header', [Windows.Controls.HeaderedContentControl]::HeaderProperty) }
    }
    if ($Element -is [Windows.FrameworkElement]) {
        $all += , @('ToolTip', [Windows.FrameworkElement]::ToolTipProperty)
        $all += , @('Name', [Windows.Automation.AutomationProperties]::NameProperty)
    }
    foreach ($p in $all) { if (-not [Windows.Data.BindingOperations]::IsDataBound($Element, $p[1])) { , $p } }
}

# Every element of $Root's logical tree, itself first.
function Get-UiElements($Root) {
    $todo = New-Object 'System.Collections.Generic.Stack[object]'
    $todo.Push($Root)
    while ($todo.Count) {
        $e = $todo.Pop()
        if ($e -isnot [Windows.DependencyObject]) { continue }
        $e
        # (A tooltip of several lines is a small tree of its own.)
        if ($e -is [Windows.FrameworkElement] -and $e.ToolTip -is [Windows.DependencyObject]) { $todo.Push($e.ToolTip) }
        if ($e -is [Windows.Controls.TextBlock]) { continue }
        foreach ($c in [Windows.LogicalTreeHelper]::GetChildren($e)) { if ($c -is [Windows.DependencyObject]) { $todo.Push($c) } }
    }
}

# One text of one element: what stands there now is the English one, unless this file has put it there.
function Update-UiItem($Item) {
    if ($UiText.Busy) { return }
    $now = $Item.Element.GetValue($Item.Property)
    if ($now -isnot [string]) { return }
    if ($now -cne $Item.Shown) { $Item.English = $now }
    $said = Get-UiText $Item.English
    $Item.Shown = $said
    if ($said -ceq $now) { return }
    $UiText.Busy = $true
    try { $Item.Element.SetValue($Item.Property, $said) } finally { $UiText.Busy = $false }
}

# Rows the script has just made (the list of mods), once.
function Convert-UiRows($Root) {
    if (-not $UiText.Table -or -not $Root) { return }
    foreach ($e in @(Get-UiElements $Root)) {
        foreach ($p in @(Get-UiTextProperties $e)) { $now = $e.GetValue($p[1]); if ($now -is [string]) { $said = Get-UiText $now; if ($said -cne $now) { $e.SetValue($p[1], $said) } } }
    }
}

# The window in the language $Tag (one of $SupportedLocales). Every read of victory-settings.txt comes by here.
function Set-UiLanguage($Window, [string]$Repo, [string]$Tag) {
    if ($Tag -ceq $UiText.Tag) { return }
    $UiText.Tag = $Tag
    $UiText.Memo.Clear()
    $UiText.Table = if ($Tag -eq 'en') { $null } else { New-UiTextTable (Read-LocaleCatalog $Repo 'en').Messages (Read-LocaleCatalog $Repo $Tag).Messages }
    if (-not $UiText.Items) {
        $UiText.Items = New-Object 'System.Collections.Generic.List[object]'
        # One handler for each property. The element it is told of is found again by its name.
        $onChange = @{
            Text    = [EventHandler] { param($s, $e) try { Update-UiItem $UiText.Named["$($s.Name)|Text"] } catch { } }
            Content = [EventHandler] { param($s, $e) try { Update-UiItem $UiText.Named["$($s.Name)|Content"] } catch { } }
            Header  = [EventHandler] { param($s, $e) try { Update-UiItem $UiText.Named["$($s.Name)|Header"] } catch { } }
            ToolTip = [EventHandler] { param($s, $e) try { Update-UiItem $UiText.Named["$($s.Name)|ToolTip"] } catch { } }
            Name    = [EventHandler] { param($s, $e) try { Update-UiItem $UiText.Named["$($s.Name)|Name"] } catch { } }
        }
        foreach ($e in @(Get-UiElements $Window.Content)) {
            $name = if ($e -is [Windows.FrameworkElement]) { $e.Name } else { '' }
            foreach ($p in @(Get-UiTextProperties $e)) {
                $holds = $e.GetValue($p[1])
                if ($null -ne $holds -and $holds -isnot [string]) { continue }
                if (-not $name -and "$holds" -cnotmatch '[A-Za-z]{2}') { continue }
                # (What a name says to a screen reader is watched only where there is one.)
                if ($p[0] -eq 'Name' -and -not $holds) { continue }
                $item = @{ Element = $e; Property = $p[1]; English = [string]$holds; Shown = [string]$holds }
                $UiText.Items.Add($item)
                if (-not $name) { continue }
                $UiText.Named["$name|$($p[0])"] = $item
                [ComponentModel.DependencyPropertyDescriptor]::FromProperty($p[1], $e.GetType()).AddValueChanged($e, $onChange[$p[0]])
            }
        }
    }
    foreach ($item in $UiText.Items) { Update-UiItem $item }
}

# Texts of the window that do not fit where they stand: one line, wider than its place. Needs a layout. Tests only.
function Get-UiCutTexts($Root) {
    foreach ($t in @(Get-UiVisuals $Root)) {
        if ($t -isnot [Windows.Controls.TextBlock]) { continue }
        if (-not $t.Text -or $t.TextWrapping -ne 'NoWrap' -or -not $t.ActualWidth) { continue }
        $wide = New-Object Windows.Controls.TextBlock
        $wide.Text = $t.Text; $wide.FontFamily = $t.FontFamily; $wide.FontSize = $t.FontSize; $wide.FontWeight = $t.FontWeight; $wide.FontStyle = $t.FontStyle
        $wide.Measure((New-Object Windows.Size ([double]::PositiveInfinity), ([double]::PositiveInfinity)))
        $slot = [Windows.Controls.Primitives.LayoutInformation]::GetLayoutSlot($t)
        $room = [Math]::Min($t.ActualWidth, [Math]::Max(0, $slot.Width - $t.Margin.Left - $t.Margin.Right))
        if ($wide.DesiredSize.Width -gt $room + 1) { "$(if ($t.Name) { "$($t.Name): " })$($t.Text) ($([int]$wide.DesiredSize.Width) in $([int]$room))" }
    }
}
function Get-UiVisuals($Root) {
    $todo = New-Object 'System.Collections.Generic.Stack[object]'
    $todo.Push($Root)
    while ($todo.Count) {
        $v = $todo.Pop()
        if ($v -is [Windows.UIElement] -and $v.Visibility -ne 'Visible') { continue }
        $v
        for ($i = [Windows.Media.VisualTreeHelper]::GetChildrenCount($v) - 1; $i -ge 0; $i--) { $todo.Push([Windows.Media.VisualTreeHelper]::GetChild($v, $i)) }
    }
}

# Part of launcher-gui.ps1 -SelfTest, with the window it has built. It leaves the window in English.
function Test-UiLanguageParts([scriptblock]$check, $Window, [hashtable]$Ui, [string]$Repo) {
    $play = $Ui.NavPlay.Content; $status = $Ui.StatusText.Text; $sum = $Ui.PlaySummary.Text; $shown = $Ui.GlanceGpuSub.Text
    $zh = (Read-LocaleCatalog $Repo 'zh-CN').Messages
    $de = (Read-LocaleCatalog $Repo 'de').Messages
    try {
        $took = [Diagnostics.Stopwatch]::StartNew()
        Set-UiLanguage $Window $Repo 'zh-CN'
        $took.Stop()
        $left = @($UiText.Items | Where-Object { $_.English -cmatch '[A-Za-z]{2}' -and $_.English -ceq $_.Shown } | ForEach-Object { $_.English })
        & $check ($Ui.NavPlay.Content -ceq $zh['launcher.ui.nav_play'] -and $Ui.NavPlay.Content.Contains('_P') -and $play -ceq '_Play') "the sidebar is in the player's language and keeps its access keys ($([int]$took.ElapsedMilliseconds) ms, $($UiText.Items.Count) texts, $($left.Count) as in English)"
        $Ui.StatusText.Text = 'Ready.'
        $one = $Ui.StatusText.Text
        $Ui.PlaySummary.Text = 'Mode 3: Series S 1080p + frame gen  |  Render scale: Medium (0.58)'
        $two = $Ui.PlaySummary.Text
        $Ui.StatusText.Text = 'A text of nobody'
        $icon = $Ui.UpdateBannerIcon.Text
        & $check ($one -ceq $zh['launcher.ui.ready_status'] -and $two -notmatch 'Mode|frame gen|Render|Medium' -and $two -match '1080p.*0\.58' -and $Ui.StatusText.Text -ceq 'A text of nobody' -and [int][char]$icon -eq 0xE896) "a text the script sets later is shown in it too, one without a key stays, an icon stays an icon"
        $Ui.StatusText.Text = 'Ready.'
        Set-UiLanguage $Window $Repo 'de'
        & $check ($Ui.StatusText.Text -ceq $de['launcher.ui.ready_status'] -and $Ui.NavPlay.Content -ceq $de['launcher.ui.nav_play']) 'another language chosen while it is open reaches every text'
    } finally {
        Set-UiLanguage $Window $Repo 'en'
        $Ui.StatusText.Text = $status; $Ui.PlaySummary.Text = $sum
    }
    & $check ($Ui.NavPlay.Content -ceq '_Play' -and $Ui.GlanceGpuSub.Text -ceq $shown) 'back in English every text is the one it was'
}
