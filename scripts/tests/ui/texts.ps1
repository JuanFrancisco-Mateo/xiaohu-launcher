# The texts of the launcher's new face and the language files. No window; nothing of today's launcher runs. ASCII only.
#
#   scripts\tests\ui\texts.ps1                          says how many texts each language has and lacks
#   scripts\tests\ui\texts.ps1 -English                 puts the English of all pages into locales\en.json (launcher.new.*)
#   scripts\tests\ui\texts.ps1 -Merge de -From de.tsv   puts translations into locales\de.json: one text a line, key, a tab, text
#   scripts\tests\ui\texts.ps1 -Missing list.txt        writes the plain list of the keys each language still lacks
#
# The English is what the pages give with Add-NuEnglish; a text a language lacks is shown in English (Get-NuText), so
# nothing here has to be whole for the launcher to work. A translation is refused where its places ({0}, {1}) are not
# the English ones, and where its key is not a text of the new face. Every key of ours in a language file is written
# anew at each merge, in the order of the keys; the other lines of the file are not touched.
param(
    [switch]$English,
    [string]$Merge = '',
    [string]$From = '',
    [string]$Missing = ''
)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$uiDir = Join-Path $scripts 'ui'
$repo = Split-Path $scripts -Parent
$locales = Join-Path $repo 'locales'
$utf8 = New-Object Text.UTF8Encoding($false)

$script:Xaml = ''
. (Join-Path $uiDir 'frame.ps1')
$texts = @{}
foreach ($k in @($script:NuEnglish.Keys)) { if ($k -notlike 'frame.test.*') { $texts[[string]$k] = [string]$script:NuEnglish[$k] } }
Write-Host "texts of the new face: $($texts.Count)"

function ConvertTo-JsonText([string]$s) {
    $b = New-Object Text.StringBuilder
    foreach ($c in $s.ToCharArray()) {
        if ($c -eq '\') { [void]$b.Append('\\') } elseif ($c -eq '"') { [void]$b.Append('\"') }
        elseif ($c -eq "`n") { [void]$b.Append('\n') } elseif ($c -eq "`r") { } elseif ($c -eq "`t") { [void]$b.Append('\t') }
        else { [void]$b.Append($c) }
    }
    return $b.ToString()
}

# The keys of ours a language file has, with their texts.
function Read-OurTexts([string]$Tag) {
    $have = @{}
    $path = Join-Path $locales "$Tag.json"
    if (-not (Test-Path -LiteralPath $path)) { return $have }
    $json = [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8) | ConvertFrom-Json
    foreach ($p in $json.messages.PSObject.Properties) { if ($p.Name -like 'launcher.new.*') { $have[$p.Name.Substring(13)] = [string]$p.Value } }
    return $have
}

# Writes the given texts into a language file as its launcher.new.* lines, all of them anew. The rest of the file stays
# byte for byte: its lines, its line ends, its order.
function Write-OurTexts([string]$Tag, [hashtable]$Given) {
    $path = Join-Path $locales "$Tag.json"
    $all = [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8)
    $nl = if ($all.Contains("`r`n")) { "`r`n" } else { "`n" }
    $before = @(($all | ConvertFrom-Json).messages.PSObject.Properties | Where-Object { $_.Name -notlike 'launcher.new.*' }).Count
    $all = [regex]::Replace($all, '(?m)^[ \t]*"launcher\.new\.[^"]+":[ \t]*"(?:[^"\\]|\\.)*",?[ \t]*\r?\n', '')
    $rootEnd = $all.LastIndexOf('}')
    $messagesEnd = $all.LastIndexOf('}', $rootEnd - 1)
    if ($messagesEnd -lt 0) { throw "$Tag.json: the end of its messages was not found" }
    $head = $all.Substring(0, $messagesEnd).TrimEnd().TrimEnd(',')
    $lines = @($Given.Keys | Sort-Object | ForEach-Object { "    `"launcher.new.$_`": `"$(ConvertTo-JsonText ([string]$Given[$_]))`"" })
    $new = $head + $(if ($lines.Count) { ',' + $nl + ($lines -join (',' + $nl)) } else { '' }) + $nl + '  }' + $nl + '}' + $nl
    $check = $new | ConvertFrom-Json   # (throws where the file would no longer be JSON: then nothing is written)
    $others = @($check.messages.PSObject.Properties | Where-Object { $_.Name -notlike 'launcher.new.*' }).Count
    $ours = @($check.messages.PSObject.Properties | Where-Object { $_.Name -like 'launcher.new.*' }).Count
    if ($others -ne $before -or $ours -ne $Given.Count) { throw "$Tag.json: $before other texts before and $others after, $ours of ours for $($Given.Count) given: not written" }
    [IO.File]::WriteAllText($path, $new, $utf8)
    Write-Host "$Tag.json: $ours texts of the new face written, $others others as they were"
}

function Get-Places([string]$s) { return (@([regex]::Matches($s, '\{\d+\}') | ForEach-Object { $_.Value } | Sort-Object -Unique) -join '') }

if ($English) { Write-OurTexts 'en' $texts }

if ($Merge) {
    if (-not (Test-Path -LiteralPath (Join-Path $locales "$Merge.json"))) { throw "locales\$Merge.json is not there" }
    if (-not $From -or -not (Test-Path -LiteralPath $From)) { throw '-From: the file of translations is not there' }
    $given = Read-OurTexts $Merge
    foreach ($k in @($given.Keys)) { if (-not $texts.ContainsKey($k)) { $given.Remove($k) } }   # (a text that is no longer one goes)
    $refused = New-Object System.Collections.Generic.List[string]
    $took = 0
    foreach ($line in [IO.File]::ReadAllLines($From, [Text.Encoding]::UTF8)) {
        if (-not $line.Trim() -or $line.StartsWith('#')) { continue }
        $at = $line.IndexOf("`t")
        if ($at -lt 1) { $refused.Add("no tab: $line"); continue }
        $k = $line.Substring(0, $at).Trim(); $v = $line.Substring($at + 1).Trim()
        if (-not $texts.ContainsKey($k)) { $refused.Add("no text of the new face: $k"); continue }
        if (-not $v) { $refused.Add("empty: $k"); continue }
        if ((Get-Places $v) -cne (Get-Places $texts[$k])) { $refused.Add("other places than the English ($(Get-Places $texts[$k])): $k"); continue }
        $given[$k] = $v; $took++
    }
    foreach ($r in $refused) { Write-Host "  refused, $r" }
    Write-OurTexts $Merge $given
    Write-Host "${Merge}: $took taken from $([IO.Path]::GetFileName($From)), $($refused.Count) refused, $(@($texts.Keys | Where-Object { -not $given.ContainsKey($_) }).Count) still in English"
    if ($refused.Count) { exit 1 }
}

$tags = @(Get-ChildItem -LiteralPath $locales -Filter *.json | ForEach-Object { $_.BaseName } | Sort-Object)
$report = New-Object System.Collections.Generic.List[string]
foreach ($tag in $tags) {
    $have = Read-OurTexts $tag
    $lack = @($texts.Keys | Where-Object { -not $have.ContainsKey($_) -or -not $have[$_] } | Sort-Object)
    $stale = @($have.Keys | Where-Object { -not $texts.ContainsKey($_) } | Sort-Object)
    $same = if ($tag -ne 'en') { @($texts.Keys | Where-Object { $have.ContainsKey($_) -and $have[$_] -ceq $texts[$_] -and $texts[$_] -match '[a-z]{4}' }).Count } else { 0 }
    Write-Host ("{0,-6} has {1,3}, lacks {2,3}{3}{4}" -f $tag, ($texts.Count - $lack.Count), $lack.Count, $(if ($stale.Count) { ", $($stale.Count) no longer used" } else { '' }), $(if ($same) { ", $same the same as the English" } else { '' }))
    $report.Add("[$tag] lacks $($lack.Count) of $($texts.Count)")
    foreach ($k in $lack) { $report.Add("$tag`t$k`t$($texts[$k])") }
}
if ($Missing) { [IO.File]::WriteAllLines($Missing, $report, $utf8); Write-Host "the list of what is missing: $Missing" }
exit 0
