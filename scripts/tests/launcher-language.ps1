# Do all languages have what the launcher's window says? Fails for a text of the window without a key, for a key or a {0} that is
# missing in a language, and for a page whose access key got lost. It reads the files alone: no window is made.
#
#   pwsh -NoProfile -File scripts\tests\launcher-language.ps1 [-List]      (powershell 5.1 too)
#
# -List: for each language, which texts of launcher.ui.* are still the English ones.
param([switch]$List)
$ErrorActionPreference = 'Stop'
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$scripts = Join-Path $repo 'scripts'
$bad = 0
function Say($Good, [string]$What) { if ($Good) { Write-Host "ok: $What" } else { Write-Host "FAIL: $What"; $script:bad++ } }
Add-Type -AssemblyName PresentationFramework, WindowsBase, PresentationCore

# The window's XAML as launcher-gui.ps1 makes it, out of its own statements.
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts 'launcher-gui.ps1'), [ref]$null, [ref]$errors)
Say (-not $errors.Count) 'launcher-gui.ps1 parses'
$script:XiaohuVersion = '9.8.7'; $script:XiaohuBrand = 'Xiaohu v9.8.7'; $script:LauncherTitle = 'Xiaohu v9.8.7 Launcher'
$functions = 'ConvertTo-XmlText', 'New-ModeCardXaml', 'New-SysRowXaml', 'Resolve-LocaleTag', 'Read-LocaleCatalog'
$values = '$SupportedLocales', '$ResetEnglish', '$Modes', '$SysRows', '$Presets', '$presetXaml', '$Xaml', '$LauncherTips'
foreach ($s in $ast.EndBlock.Statements) {
    if (($s -is [Management.Automation.Language.FunctionDefinitionAst] -and $s.Name -in $functions) -or ($s -is [Management.Automation.Language.AssignmentStatementAst] -and $s.Left.Extent.Text -in $values)) { . ([scriptblock]::Create($s.Extent.Text)) }
}
. (Join-Path $scripts 'launcher-language.ps1')
$ascii = [IO.File]::ReadAllText((Join-Path $scripts 'launcher-language.ps1')) -notmatch '[^\x00-\x7F]'
Say $ascii 'launcher-language.ps1 is ASCII only'

$own = @{}
foreach ($tag in $SupportedLocales) {
    $own[$tag] = @{}
    foreach ($p in ([IO.File]::ReadAllText((Join-Path $repo "locales\$tag.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages.PSObject.Properties) { $own[$tag][$p.Name] = [string]$p.Value }
}
$en = $own['en']
$files = @(Get-ChildItem (Join-Path $repo 'locales') -Filter '*.json').Count
Say ($files -eq $SupportedLocales.Count) "the launcher knows every file of locales\ ($files)"

# Every text of the window has a key.
$table = New-UiTextTable $en $en
$plain = '^(?:Xiaohu v9\.8\.7|Ctrl\+(?:\d|Enter)|D3D12 AGILITY SDK|%LOCALAPPDATA%\\victory\\logs|HOW-TO-RUN\.md|docs\\controls-and-input\.md|buymeacoffee\.com/larpxiaohu)$'
[xml]$x = $Xaml
$texts = @($x.SelectNodes('//@Text|//@Content|//@Header|//@ToolTip|//@AutomationProperties.Name') | ForEach-Object { $_.Value } | Where-Object { $_ -cmatch '[A-Za-z]{2}' -and $_ -notmatch '^\{' } | Sort-Object -Unique -CaseSensitive)
$none = @($texts | Where-Object { $_ -cnotmatch $plain -and -not (Find-UiText $table $_) })
Say ($texts.Count -gt 280 -and -not $none.Count) "every text of the window has a key in locales\en.json ($($texts.Count) texts)$(if ($none.Count) { ": none for '$($none -join "', '")'" })"
# (The tips of "Did you know?" are put into the window by the script.)
$off = @($LauncherTips | Where-Object { $en["launcher.ui.tip_$($_.Id)_title"] -cne $_.Title -or $en["launcher.ui.tip_$($_.Id)_text"] -cne $_.Text } | ForEach-Object { $_.Id })
Say (@($LauncherTips).Count -eq 10 -and -not $off.Count) "the ten tips say the same in launcher-gui.ps1 and in locales\en.json$(if ($off.Count) { ": not $($off -join ', ')" })"
$twice = @($en.Keys | Where-Object { $_ -like 'launcher.ui.*' } | Group-Object { $en[$_] } -CaseSensitive | Where-Object { $_.Count -gt 1 } | ForEach-Object { $_.Group -join ' = ' })
Say (-not $twice.Count) "no English text of the window has two keys$(if ($twice.Count) { ": $($twice -join ', ')" })"

# The same keys and the same marks everywhere.
$marks = { param([string]$Text) (@([regex]::Matches($Text, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object -Unique)) -join '' }
foreach ($tag in $SupportedLocales) {
    $mine = $own[$tag]
    $off = @($en.Keys | Where-Object { -not $mine.ContainsKey($_) -or -not $mine[$_] } | ForEach-Object { "no $_" }) + @($mine.Keys | Where-Object { -not $en.ContainsKey($_) } | ForEach-Object { "$_ is not in en" })
    $off += @($en.Keys | Where-Object { $mine[$_] -and (& $marks $en[$_]) -cne (& $marks $mine[$_]) } | ForEach-Object { "marks of $_" })
    # (The Help page names these letters, and the window finds a page by them.)
    $off += @($en.Keys | Where-Object { $_ -match '^launcher\.ui\.nav_(?!pc_tip)' } | Where-Object { [regex]::Match($en[$_], '_(\w)').Groups[1].Value -ine [regex]::Match("$($mine[$_])", '_(\w)').Groups[1].Value } | ForEach-Object { "access key of $_" })
    $same = @($en.Keys | Where-Object { $_ -like 'launcher.ui.*' -and $mine[$_] -ceq $en[$_] } | Sort-Object)
    Say (-not $off.Count) "${tag}: $($mine.Count) keys, the same as in English, with the same marks$(if ($tag -ne 'en') { "; $($same.Count) texts of the window are the English ones" })$(if ($off.Count) { ": $(@($off | Select-Object -First 12) -join ', ')" })"
    if ($List -and $tag -ne 'en') { foreach ($k in $same) { Write-Host "    $k = $($en[$k])" } }
}
if ($bad) { Write-Host "$bad failed"; exit 1 }
Write-Host 'launcher-language: ok'
exit 0