# The launcher's page Trophies without its window (scripts\launcher-trophies.ps1): how the game's file is read, what is shown of
# it, which line a choice writes, and that the page, the game's code and the language files say the same.
#   pwsh -NoProfile -File scripts\tests\launcher-trophies.ps1 [-Work <folder>] [-All]      (powershell 5.1 too)
# Nothing is started. The page in its window is tried by launcher-gui.ps1 -SelfTest -Preview <file>.
param([string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$repo = Split-Path $scripts -Parent
if (-not $Work) { $Work = [IO.Path]::GetTempPath() }
$root = Join-Path $Work ("launcher-trophies-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}
$tokens = $null; $errors = $null
$gui = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts 'launcher-gui.ps1'), [ref]$tokens, [ref]$errors)
Test-That ($errors.Count -eq 0) "launcher-gui.ps1 parses ($($errors.Count) errors)"
$take = 'Write-AtomicUtf8File', 'ConvertTo-SettingEntry', 'Read-SettingsFile', 'Write-SettingsFile', 'Set-SettingEntry', 'Remove-SettingEntry', 'Get-EntriesKeyMap', 'Resolve-LocaleTag', 'Read-LocaleCatalog', 'Expand-VersionTokens', 'Resolve-LocaleText', 'ConvertTo-XmlText'
foreach ($f in $gui.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -in $take }, $true)) { . ([scriptblock]::Create($f.Extent.Text)) }
$SupportedLocales = @('en', 'de', 'fr', 'pl', 'tr', 'zh-CN', 'zh-TW', 'es', 'pt-BR', 'ru', 'it', 'cs')
$script:XiaohuVersion = ''
$SettingsName = 'victory-settings.txt'
$page = Join-Path $scripts 'launcher-trophies.ps1'
$text = [IO.File]::ReadAllText($page)
[void][Management.Automation.Language.Parser]::ParseFile($page, [ref]$tokens, [ref]$errors)
Test-That ($errors.Count -eq 0 -and $text -notmatch '[^\x00-\x7F]') 'launcher-trophies.ps1 parses and is ASCII only'
. $page
try {
    [void][IO.Directory]::CreateDirectory($root)

    # ---- The same in the game's code ----
    $rust = [IO.File]::ReadAllText((Join-Path $repo 'crates\xiaohu-hle\src\trophies.rs'))
    Test-That ($rust -match "const ON_BY_DEFAULT: bool = $("$TrophiesOnByDefault".ToLowerInvariant());" -and $rust -match "const COUNT: u32 = $TrophyCount;") 'on by default, and how many: as in trophies.rs'
    $metals = [regex]::Match($rust, '(?s)match number \{\s*([\d| ]+) => Metal::Gold,\s*([\d| ]+) => Metal::Silver,')
    Test-That (($TrophyGold -join ' | ') -eq $metals.Groups[1].Value -and ($TrophySilver -join ' | ') -eq $metals.Groups[2].Value) 'gold and silver: as in trophies.rs'
    foreach ($c in $TrophyChoices.Values) {
        $known = [regex]::Match($rust, "(?s)word_in\(\s*`"XIAOHU_$($c.Name)`",.*?&\[(.*?)\]").Groups[1].Value
        $gives = @([regex]::Matches($known, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
        if ($c.Name -eq 'TROPHY_VOLUME') { Test-That ($rust -match 'unwrap_or\(50\)\s*\.min\(100\)' -and @($c.Words.Keys | Where-Object { [int]$_ -gt 100 }).Count -eq 0) 'the volumes are ones the game takes' }
        else { Test-That ($gives.Count -and -not (Compare-Object $gives @($c.Words.Keys)) -and $gives -contains $c.Default) "XIAOHU_$($c.Name): the words the game knows ($($gives -join ', '))" }
    }
    $docs = [IO.File]::ReadAllText((Join-Path $repo 'docs\environment-variables.md'))
    foreach ($n in 'TROPHIES', 'TROPHY_NOTICE', 'TROPHY_PLACE', 'TROPHY_SAMPLE', 'TROPHY_SIZE', 'TROPHY_VOLUME') { Test-That ($docs -match "(?m)^\| ``XIAOHU_$n`` \|.*VICTORY_$n``") "XIAOHU_$n is in the list of variables" }
    Test-That ($docs -match "(?m)^\| ``XIAOHU_TROPHIES`` \|[^|]*\| ``$([int]$TrophiesOnByDefault)``") 'the list of variables has the same default'

    # ---- The words, in every language ----
    $english = Read-LocaleCatalog $repo 'en'
    foreach ($tag in $SupportedLocales) {
        $own = ([IO.File]::ReadAllText((Join-Path $repo "locales\$tag.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
        $lost = @(foreach ($k in @($TrophiesEnglish.Keys | ForEach-Object { "launcher.trophies.$_" }) + @(1..$TrophyCount | ForEach-Object { 'trophy.{0:00}.name' -f $_; 'trophy.{0:00}.text' -f $_ }) + 'trophy.heading') { if (-not $own.$k) { $k } })
        $holes = @(foreach ($k in $TrophiesEnglish.Keys) { if ((@([regex]::Matches($own."launcher.trophies.$k", '\{\d\}').Value | Sort-Object) -join '') -ne (@([regex]::Matches($TrophiesEnglish[$k], '\{\d\}').Value | Sort-Object) -join '')) { $k } })
        Test-That ($lost.Count -eq 0 -and $holes.Count -eq 0) "$tag has every word$(if ($lost.Count) { ", not $($lost[0..3] -join ', ')" })$(if ($holes.Count) { ", places wrong in $($holes -join ', ')" })"
    }
    $other = @($TrophiesEnglish.Keys | Where-Object { $english.Messages["launcher.trophies.$_"] -cne $TrophiesEnglish[$_] })
    Test-That ($other.Count -eq 0) "the English words here are those of locales\en.json$(if ($other.Count) { ": $($other -join ', ')" })"

    # ---- The file ----
    $file = Join-Path $root 'achievements.txt'
    $read = { param([string]$Text, $Encoding = (New-Object Text.UTF8Encoding($false))) [IO.File]::WriteAllText($file, $Text, $Encoding); Read-Trophies $file }
    Test-That ((Read-Trophies $file).State -eq 'none' -and (Read-Trophies '').State -eq 'none') 'no file: nothing yet, and no error'
    $r = & $read "# xiaohu achievement progress`n# taken over`n# won 19 1798310619`n# won 19 1798310700`n1`t100`n18`t45`n18`t30`n19`t100`n"
    Test-That ($r.State -eq 'ok' -and $r.Percent[1] -eq 100 -and $r.Percent[18] -eq 45 -and $r.Won[19] -eq 1798310619 -and $r.Won.Count -eq 1) 'progress and days are read; the higher and the first count'
    $r = & $read "# x`r`n3 50`r`n`r`njunk`r`n5  300`r`n6`t-1`r`n7 1 2`r`n" ([Text.Encoding]::Unicode)
    Test-That ($r.State -eq 'ok' -and $r.Percent.Count -eq 2 -and $r.Percent[3] -eq 50 -and $r.Percent[5] -eq 100) 'a file changed by hand, in UTF-16: what can be read is'
    Test-That ((& $read "junk`nmore junk`n").State -eq 'unreadable') 'a broken file is told of and is not "no trophies"'
    Test-That ((& $read "# only a note`n").State -eq 'ok') 'a file without a count is whole'
    $held = [IO.File]::Open($file, 'Open', 'ReadWrite', 'None')
    try { Test-That ((Read-Trophies $file).State -eq 'unreadable') 'a file somebody holds alone: told of, no error' } finally { $held.Dispose() }

    # ---- What is shown ----
    $r = & $read "# won 19 1798310619`n# won 20 1798397019`n2`t100`n18`t45`n19`t100`n20`t100`n34`t80`n47`t12`n48`t100`n"
    $list = Get-TrophyList $english.Messages $r
    Test-That ($list.Count -eq 54 -and (@($list[0..6] | ForEach-Object Number) -join ',') -eq '20,19,2,48,34,18,47') "won first, the last one on top, then the nearest ($(@($list[0..6] | ForEach-Object Number) -join ','))"
    Test-That ($list[1].Name -eq 'Hooked' -and $list[1].Foot -like 'Won on *2026*' -and $list[2].Foot -eq 'Your save already had it' -and -not $list[4].Foot) "names and days ($($list[1].Foot))"
    $hidden = @($list | Where-Object Hidden)
    Test-That ((@($hidden | ForEach-Object Number | Sort-Object) -join ',') -eq '46,47,49' -and @($hidden | Where-Object { $_.Name -ne 'Hidden trophy' -or $_.About }).Count -eq 0) 'three of the story stay hidden, the one that is won does not'
    $card = Get-TrophyCardXaml $hidden[0] 'Click'
    Test-That ($card -notmatch [regex]::Escape($english.Messages['trophy.47.name']) -and $card -match "Reveal47") 'a hidden card has no word of what it hides'
    Test-That (@(Get-TrophyList $english.Messages $r @(47) | Where-Object Hidden).Count -eq 2) 'a click shows that one'
    Test-That (@(Get-TrophyList $english.Messages $r @() 'won').Count -eq 4 -and @(Get-TrophyList $english.Messages $r @() 'open').Count -eq 50) 'won and open ones alone'
    foreach ($tag in $SupportedLocales) {
        $l = Get-TrophyList (Read-LocaleCatalog $repo $tag).Messages $r @() 'all' $tag
        try { foreach ($t in $l) { [void]([xml]("<a xmlns:x=`"x`">$(Get-TrophyCardXaml $t 'x')</a>")) }; $bad = '' } catch { $bad = $_.Exception.Message }
        Test-That (-not $bad -and $l[1].Foot -match '2026') "$tag`: every card can be drawn, with its day ($($l[1].Foot)) $bad"
    }
    $bare = Get-TrophyList @{} $r
    Test-That ($bare[1].Name -eq 'Trophy 19' -and $bare[2].Foot -eq 'Your save already had it') 'without a language file there are still words'

    # ---- What is chosen ----
    $map = { param([string]$Lines) $p = Join-Path $root 'victory-settings.txt'; [IO.File]::WriteAllText($p, $Lines); Get-EntriesKeyMap (Read-SettingsFile $p) }
    $w = Get-TrophyWish (& $map '')
    Test-That ($w.Record -eq $TrophiesOnByDefault -and $w.Notice -and $w.size -eq 'normal' -and $w.place -eq 'top' -and $w.volume -eq '50') 'nothing said: the defaults'
    $w = Get-TrophyWish (& $map "VICTORY_TROPHIES=on`nXIAOHU_TROPHY_NOTICE=0`nVICTORY_TROPHY_SIZE=small`nXIAOHU_TROPHY_SIZE=LARGE`nXIAOHU_TROPHY_PLACE=moon`nXIAOHU_TROPHY_VOLUME=80`n")
    Test-That ($w.Record -and -not $w.Notice -and $w.size -eq 'large' -and $w.place -eq 'top' -and $w.volume -eq '85') 'old names, any case, an unknown word and a volume in between'
    $p = Join-Path $root 'victory-settings.txt'
    $before = "# mine`r`nVICTORY_VSYNC=1`r`nVICTORY_TROPHY_PLACE=left`r`nXIAOHU_TROPHY_VOLUME=33`r`n"
    [IO.File]::WriteAllText($p, $before)
    $e = Read-SettingsFile $p
    Set-TrophySetting $e 'TROPHY_PLACE' 'right'
    Write-SettingsFile $p $e
    $now = [IO.File]::ReadAllText($p)
    Test-That ($now -match '(?m)^# mine\r?$' -and $now -match '(?m)^VICTORY_VSYNC=1\r?$' -and $now -match '(?m)^XIAOHU_TROPHY_PLACE=right\r?$' -and $now -match '(?m)^XIAOHU_TROPHY_VOLUME=33\r?$' -and $now -notmatch 'VICTORY_TROPHY_PLACE') 'one choice changes one line, and the same one under its old name goes'
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "launcher-trophies: $($script:count - $script:fails) of $($script:count) ok"
if ($script:fails) { exit 1 }
exit 0
