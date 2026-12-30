# Verifies the launcher Monitor selector row, its 11-locale translations, and Native env pass-through.
# Runs purely against repository files and an isolated TEMP home; never touches real user folders.
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent

. (Join-Path $root 'scripts\launch-checks.ps1')
. (Join-Path $root 'scripts\launcher-native.ps1')
# The row stands beside the photos of the phone, once, and is added to no page that lacks them.
$page = '{"managed_keys":["A"],"pages":[1],"settings":[{"id":"x"},{"id":"phone_photos","page":"p","section":"display","section_label_key":"k","section_label_fallback":"f"}]}'
$with = Add-NativeOnlyRows (Add-NativeOnlyRows ($page | ConvertFrom-Json))
$ids = @($with.settings | ForEach-Object { $_.id }) -join ' '
if ($ids -cne 'x display_monitor phone_photos') { throw "the rows are: $ids" }
$row = @($with.settings | Where-Object { $_.id -eq 'display_monitor' })[0]
if ($row.section -ne 'display' -or $row.default -ne 'auto' -or (@($with.managed_keys) -join ' ') -cne 'A XIAOHU_NATIVE_DISPLAY') { throw 'the monitor row is not as it should be' }
$writes = @($row.values | ForEach-Object { "$($_.id):$($_.writes[0].key)=$($_.writes[0].value)" }) -join ' '
if ($writes -cne 'auto:XIAOHU_NATIVE_DISPLAY= 1:XIAOHU_NATIVE_DISPLAY=1 2:XIAOHU_NATIVE_DISPLAY=2 3:XIAOHU_NATIVE_DISPLAY=3 4:XIAOHU_NATIVE_DISPLAY=4') { throw "the monitor row writes: $writes" }
if (@((Add-NativeOnlyRows ('{"pages":[1],"settings":[{"id":"x"}]}' | ConvertFrom-Json)).settings).Count -ne 1) { throw 'a row was added where the photos are not' }
$english = ([IO.File]::ReadAllText((Join-Path $root 'locales\en.json'), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
if ($english.'setting.display_monitor.label' -cne $NativeMonitorLabel -or $english.'setting.display_monitor.about' -cne $NativeMonitorAbout) { throw 'the monitor row says something else without the language files' }

$nativeText = [IO.File]::ReadAllText((Join-Path $root 'scripts\launcher-native.ps1'), [Text.Encoding]::UTF8)
if ($nativeText -notmatch 'displayPick') { throw 'launcher-native.ps1 does not hand the monitor over' }
$requiredKeys = @(
    'menu.choice.display_1',
    'menu.choice.display_2',
    'menu.choice.display_3',
    'menu.choice.display_4',
    'setting.display_monitor.label',
    'setting.display_monitor.about'
)
$localeFiles = Get-ChildItem (Join-Path $root 'locales') -Filter '*.json' | Sort-Object Name
if ($localeFiles.Count -lt 11) { throw "expected at least 11 launcher locale files, found $($localeFiles.Count)" }
foreach ($lf in $localeFiles) {
    $json = [IO.File]::ReadAllText($lf.FullName, [Text.Encoding]::UTF8) | ConvertFrom-Json
    foreach ($k in $requiredKeys) {
        $val = $json.messages.$k
        if (-not $val -or -not "$val".Trim()) {
            throw "$($lf.Name): missing or empty locale key '$k'"
        }
    }
}

Write-Host "display-monitor test passed ($($localeFiles.Count) locales verified)"
