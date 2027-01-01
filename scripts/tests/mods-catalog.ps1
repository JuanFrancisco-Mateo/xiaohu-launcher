# Validation test for scripts\mods-catalog.json.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\mods-catalog.ps1 [-Catalog <path>] [-All]
#   pwsh -NoProfile -File scripts\tests\mods-catalog.ps1 [-Catalog <path>] [-All]
# Checks schema, unique ids, https-only URLs, GitHub hashes/sizes, summary/description bounds, ordering, and < 1 MB size.
# ASCII only; works in Windows PowerShell 5.1 and PowerShell 7.
param([string]$Catalog = '', [switch]$All)
$ErrorActionPreference = 'Stop'

$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if (-not $Catalog) { $Catalog = Join-Path $repo 'scripts\mods-catalog.json' }
# The launcher's own reader and its limits (functions and constants only, nothing runs on load).
. (Join-Path $repo 'scripts\launcher-mods.ps1')

$script:fails = 0
$script:count = 0
function Test-That([bool]$Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) {
        Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What"
    }
}

Test-That ([IO.File]::Exists($Catalog)) "catalog exists ($Catalog)"
if (-not [IO.File]::Exists($Catalog)) {
    Write-Host "$($script:fails) of $($script:count) failed"
    exit 1
}

$rawBytes = [IO.File]::ReadAllBytes($Catalog)
Test-That ($rawBytes.Length -gt 0 -and $rawBytes.Length -lt 1048576) "catalog size is under 1 MB ($($rawBytes.Length) bytes)"

$rawText = [Text.Encoding]::UTF8.GetString($rawBytes)
$data = $null
try {
    $data = $rawText | ConvertFrom-Json
    Test-That ($null -ne $data) 'catalog parses as JSON'
} catch {
    Test-That $false "catalog parses as JSON: $($_.Exception.Message)"
    Write-Host "$($script:fails) of $($script:count) failed"
    exit 1
}

Test-That ($data.version -eq 1) "version is 1 (got $($data.version))"
Test-That ([string]$data.updated -cmatch '^\d{4}-\d{2}-\d{2}$') "updated is YYYY-MM-DD (got $($data.updated))"
$mods = @($data.mods)
Test-That ($mods.Count -gt 0) "mods list is non-empty ($($mods.Count) entries)"

$validCats = @('gameplay', 'graphics', 'menus', 'audio', 'tools', 'fixes')
$validWorks = @('should work', 'unsure', 'tested')
$validNative = @('tested', 'reported', 'untested', 'no')
$validTo = '^(?:mods|vise)(?:/[^/\\:*?"<>|]{1,80}){0,4}$'
$badKept = @()
$reqFields = @('id', 'name', 'author', 'summary', 'description', 'category', 'homepage', 'licence', 'source', 'needs', 'install', 'ini', 'popularity', 'works', 'why', 'native', 'notes')

$seenIds = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$badIds = @()
$dupIds = @()
$missingFields = @()
$badCats = @()
$badWorks = @()
$badNative = @()
$badWhy = @()
$badSummary = @()
$badDesc = @()
$badTrunc = @()
$badPorts = @()
$badUrls = @()
$danglingRe = '\b(and|or|with|for|the|a|an|of|to|in|on|by|from|as|at|into|that|which|your|its|their|but|nor|so|via|per|plus|without)\.$'
$otherPortsRe = '\b(larp[a-z0-9_-]*|lmb|vodka|pengvin|darner|tequila|kelvaroq|gimzzy|coroq|cnf|minixs|revive|revictory|vesper|hustler|frontier|schnitzel|skyline|jaxe|xmem|americaslauncher|vicelauncher|victory[- ]?bogdy|victory[- ]?family|victory[- ]?fork|bandaid|nerr|scorpion|projectmandy|coasting-villain)\b'
function Test-Unbalanced([string]$Text) {
    $po = @([regex]::Matches($Text, '\(')).Count; $pc = @([regex]::Matches($Text, '\)')).Count
    $bo = @([regex]::Matches($Text, '\[')).Count; $bc = @([regex]::Matches($Text, '\]')).Count
    $dq = @([regex]::Matches($Text, '"')).Count
    return ($po -ne $pc) -or ($bo -ne $bc) -or (($dq % 2) -ne 0)
}
$badImages = @()
$oneClickLinks = @()
$badSources = @()
$badInstall = @()
$badIni = @()
$badPop = @()
$badOrder = @()

$seenUnpinned = $false
$prevPop = [int64]::MaxValue
$prevId = ''

for ($i = 0; $i -lt $mods.Count; $i++) {
    $m = $mods[$i]
    $id = [string]$m.id
    if (-not $id -or $id -cnotmatch '^[a-z0-9][a-z0-9._-]{0,79}$') { $badIds += "${i}:${id}" }
    if (-not $seenIds.Add($id)) { $dupIds += $id }

    $props = @($m.PSObject.Properties | ForEach-Object { $_.Name })
    foreach ($f in $reqFields) {
        if ($f -notin $props) { $missingFields += "${id}:${f}" }
    }

    if ([string]$m.category -cnotin $validCats) { $badCats += "${id}:$($m.category)" }
    if ([string]$m.works -cnotin $validWorks) { $badWorks += "${id}:$($m.works)" }
    if ([string]$m.native -cnotin $validNative) { $badNative += "${id}:$($m.native)" }
    $why = [string]$m.why
    if (-not $why -or $why.Length -gt 120) { $badWhy += "${id}(len=$($why.Length))" }

    # Summary: one plain sentence, up to 120 chars, no links
    $sum = [string]$m.summary
    if (-not $sum -or $sum.Length -gt 120 -or $sum -match 'https?://|www\.|\[[^\]]+\]\([^\)]+\)') {
        $badSummary += "${id}(len=$($sum.Length))"
    }

    # Description: 80..600 chars, 2..5 sentences, no links
    $desc = [string]$m.description
    $sentCount = @([regex]::Matches($desc, '[.!?](?:\s|$)')).Count
    if (-not $desc -or $desc.Length -lt 80 -or $desc.Length -gt 600 -or $sentCount -lt 2 -or $sentCount -gt 6 -or $desc -match 'https?://|www\.|\[[^\]]+\]\([^\)]+\)') {
        $badDesc += "${id}(len=$($desc.Length),sent=$sentCount)"
    }

    # Whole sentences: no dangling stop word before '.', no ellipsis, balanced brackets/quotes
    $truncHit = $false
    if ($sum -imatch $danglingRe -or $sum -match '\.\.\.' -or $sum.Contains([char]0x2026) -or (Test-Unbalanced $sum)) { $truncHit = $true }
    if ($desc -match '\.\.\.' -or $desc.Contains([char]0x2026) -or (Test-Unbalanced $desc)) { $truncHit = $true }
    foreach ($part in ($desc -split '(?<=[.!?])\s+')) {
        if ($part -imatch $danglingRe) { $truncHit = $true }
    }
    if ($truncHit) { $badTrunc += $id }

    # No other ports or launchers named in summary, description, notes, or why
    $notesText = [string]$m.notes
    foreach ($fieldPair in @(@('summary', $sum), @('description', $desc), @('notes', $notesText), @('why', $why))) {
        $pm = [regex]::Match($fieldPair[1], $otherPortsRe, [Text.RegularExpressions.RegexOptions]::IgnoreCase)
        if ($pm.Success) { $badPorts += "${id}:$($fieldPair[0])=$($pm.Value)" }
    }

    # Homepage must be https
    $hp = [string]$m.homepage
    if (-not $hp -or $hp -cnotmatch '^https://[^\s]+$') { $badUrls += "${id}:homepage=$hp" }

    # Image (optional) must be https on creator's own GitHub
    if ('image' -in $props -and $null -ne $m.image -and [string]$m.image -ne '') {
        $img = [string]$m.image
        if ($img -cnotmatch '^https://(raw\.githubusercontent\.com|github\.com)/[^/\s]+/[^/\s]+/.+$') {
            $badImages += "${id}:$img"
        } elseif ($m.source -and $m.source.type -eq 'github' -and $m.source.repo) {
            $repoLow = ([string]$m.source.repo).ToLowerInvariant()
            $imgLow = $img.ToLowerInvariant()
            if (-not ($imgLow.StartsWith("https://raw.githubusercontent.com/$repoLow/") -or $imgLow.StartsWith("https://github.com/$repoLow/"))) {
                $badImages += "${id}:wrong-repo=$img"
            }
        }
    }

    # Popularity must be non-negative integer
    $popOk = $false
    [int64]$pop = 0
    if ($null -ne $m.popularity -and [int64]::TryParse([string]$m.popularity, [ref]$pop) -and $pop -ge 0) {
        $popOk = $true
    }
    if (-not $popOk) { $badPop += "${id}:$($m.popularity)" }

    # Pinned ordering & popularity sort
    $isPinned = ('pinned' -in $props) -and ([bool]$m.pinned)
    if ($isPinned) {
        if ($seenUnpinned) { $badOrder += "${id}:pinned-after-unpinned" }
    } else {
        $seenUnpinned = $true
        if ($pop -gt $prevPop) {
            $badOrder += "${id}:pop=$pop>prev=$prevPop($prevId)"
        }
        $prevPop = $pop
        $prevId = $id
    }

    # Source validation
    $src = $m.source
    $inst = @($m.install)
    if ($null -eq $src) {
        $badSources += "${id}:null"
    } else {
        switch ([string]$src.type) {
            'github' {
                $repoStr = [string]$src.repo
                $tagStr = [string]$src.tag
                $assetStr = [string]$src.asset
                $shaStr = [string]$src.sha256
                [int64]$sz = 0
                $szOk = [int64]::TryParse([string]$src.size, [ref]$sz) -and $sz -gt 0 -and $sz -le 314572800
                $rxOk = $false
                if ($assetStr) {
                    try { [void][regex]::new($assetStr); $rxOk = $true } catch { $rxOk = $false }
                }
                if ($repoStr -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' -or -not $tagStr -or -not $rxOk -or $shaStr -cnotmatch '^[0-9a-f]{64}$' -or -not $szOk) {
                    $badSources += "${id}:github-fields"
                }
                if ($inst.Count -lt 1) {
                    $badInstall += "${id}:github-empty-install"
                }
            }
            'link' {
                $u = [string]$src.url
                if (-not $u -or $u -cnotmatch '^https://[^\s]+$') {
                    $badSources += "${id}:link-url=$u"
                }
                # A link may carry the release that launchers from 4.2.5 on fetch with one click (GitHub, or a forge site of the launcher's list).
                $one = if ('oneclick' -in @($src.PSObject.Properties | ForEach-Object { $_.Name })) { $src.oneclick } else { $null }
                if ($null -eq $one) {
                    if ($inst.Count -gt 0) { $badInstall += "${id}:link-has-install" }
                } else {
                    $oneClickLinks += $id
                    [int64]$sz = 0
                    # (Above 512 MB only what we approved ourselves; and then the list has to say what the zip unpacks to, for the look at the free room.)
                    $own = ('approved' -in $props) -and [bool]$m.approved
                    $szOk = [int64]::TryParse([string]$one.size, [ref]$sz) -and $sz -gt 0 -and $sz -le $(if ($own) { $BrowseModsApprovedDownloadMaxBytes } else { $BrowseModsDownloadMaxBytes })
                    [int64]$un = 0
                    $hasUn = 'unpacked' -in @($one.PSObject.Properties | ForEach-Object { $_.Name })
                    if ($hasUn -and -not ([int64]::TryParse([string]$one.unpacked, [ref]$un) -and $un -gt 0 -and $un -le $(if ($own) { $BrowseModsApprovedZipMaxBytes } else { $BrowseModsZipMaxBytes }))) { $szOk = $false }
                    if ($sz -gt $BrowseModsDownloadMaxBytes -and -not $hasUn) { $szOk = $false }
                    $rxOk = $false
                    if ([string]$one.asset) { try { [void][regex]::new([string]$one.asset); $rxOk = $true } catch { $rxOk = $false } }
                    $kindOk = ([string]$one.type -ceq 'github') -or ([string]$one.type -ceq 'forge' -and [string]$one.host -cin $BrowseModsForgeHosts)
                    if (-not $kindOk -or [string]$one.repo -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' -or [string]$one.tag -cnotmatch '^[A-Za-z0-9._+-]{1,80}$' -or -not $rxOk -or [string]$one.sha256 -cnotmatch '^[0-9a-f]{64}$' -or -not $szOk) {
                        $badSources += "${id}:oneclick-fields"
                    }
                    if ($inst.Count -lt 1) { $badInstall += "${id}:oneclick-empty-install" }
                }
            }
            'builtin' {
                $k = [string]$src.key
                if (-not $k -or $k -cnotmatch '^[a-z0-9-]+$') {
                    $badSources += "${id}:builtin-key=$k"
                }
            }
            default {
                # "forge" too: launcher 4.2.4 gives up the whole list for a type it does not know. Such a release stands inside a link ("oneclick").
                $badSources += "${id}:unknown-type=$($src.type)"
            }
        }
    }

    # Install entries
    foreach ($it in $inst) {
        $fr = [string]$it.from
        $to = [string]$it.to
        if (-not $fr -or $fr.StartsWith('/') -or $fr.StartsWith('\') -or $fr -match '(^|[\\/])\.\.([\\/]|$)' -or $to -cnotmatch $validTo) {
            $badInstall += "${id}:${fr}->${to}"
        }
        # The launcher leaves out what stands before the first wildcard. A folder has to keep its name, but for those the engine has itself.
        if ($fr -match '(?:^|/)([^/*?]+)/\*\*?$') {
            $folder = $Matches[1]
            if ($folder -notin 'scripts', 'plugins', 'mods' -and ($to -split '/')[-1] -ine $folder) { $badKept += "${id}:${fr}->${to}" }
        }
        if ($to -ceq 'vise/packages') { $badKept += "${id}:${fr}->${to} (a package needs a folder of its own)" }
        if ($id -eq 'vise' -and $fr -like '*/profiles/*' -and $to -cne 'vise/profiles') { $badKept += "${id}:${fr}->${to}" }
    }

    # INI entries
    foreach ($in in @($m.ini)) {
        if (-not [string]$in.file -or -not [string]$in.section -or -not [string]$in.key -or $null -eq $in.value) {
            $badIni += "${id}:incomplete-ini"
        }
    }
}

Test-That ($badIds.Count -eq 0) "all ids are valid ($($badIds.Count) bad: $($badIds | Select-Object -First 5))"
Test-That ($dupIds.Count -eq 0) "no duplicate ids ($($dupIds.Count) dup: $($dupIds | Select-Object -First 5))"
Test-That ($missingFields.Count -eq 0) "all required fields present ($($missingFields.Count) missing: $($missingFields | Select-Object -First 5))"
Test-That ($badCats.Count -eq 0) "all categories valid ($($badCats.Count) bad: $($badCats | Select-Object -First 5))"
Test-That ($badWorks.Count -eq 0) "all works values valid ($($badWorks.Count) bad: $($badWorks | Select-Object -First 5))"
Test-That ($badNative.Count -eq 0) "all native values valid ($($badNative.Count) bad: $($badNative | Select-Object -First 5))"
Test-That ($badWhy.Count -eq 0) "all why fields valid ($($badWhy.Count) bad: $($badWhy | Select-Object -First 5))"
Test-That ($badSummary.Count -eq 0) "all summaries <= 120 chars with no links ($($badSummary.Count) bad: $($badSummary | Select-Object -First 5))"
Test-That ($badDesc.Count -eq 0) "all descriptions 80-600 chars, 2-6 sentences, no links ($($badDesc.Count) bad: $($badDesc | Select-Object -First 5))"
Test-That ($badTrunc.Count -eq 0) "no truncated sentences, ellipses, or unbalanced brackets/quotes ($($badTrunc.Count) bad: $($badTrunc | Select-Object -First 10))"
Test-That ($badPorts.Count -eq 0) "no other ports or launchers named in summary/description/notes/why ($($badPorts.Count) bad: $($badPorts | Select-Object -First 10))"
Test-That ($badUrls.Count -eq 0) "all homepage URLs are https ($($badUrls.Count) bad: $($badUrls | Select-Object -First 5))"
Test-That ($badImages.Count -eq 0) "all image URLs are https on creator GitHub ($($badImages.Count) bad: $($badImages | Select-Object -First 5))"
Test-That ($badSources.Count -eq 0) "all sources valid with hashes/sizes ($($badSources.Count) bad: $($badSources | Select-Object -First 5))"
Test-That ($badInstall.Count -eq 0) "all install mappings valid ($($badInstall.Count) bad: $($badInstall | Select-Object -First 5))"
Test-That ($badKept.Count -eq 0) "folders keep their names ($($badKept.Count) bad: $($badKept | Select-Object -First 5))"
Test-That (@($mods | Where-Object { $_.id -eq 'vise' } | ForEach-Object { $_.install } | Where-Object { $_.to -ceq 'vise/profiles' }).Count -eq 1) 'VISE brings its profiles to where the engine looks for them'
Test-That ($badIni.Count -eq 0) "all ini entries valid ($($badIni.Count) bad: $($badIni | Select-Object -First 5))"
Test-That ($badPop.Count -eq 0) "all popularity values are non-negative integers ($($badPop.Count) bad: $($badPop | Select-Object -First 5))"
Test-That ($badOrder.Count -eq 0) "pinned first and sorted by popularity descending ($($badOrder.Count) bad: $($badOrder | Select-Object -First 5))"

# Fixed required entries, pins, and curated-only approved flag
$mustHave = @('replay-editor', 'kziox-real', 'vise', 'gta-6-custom-radio-station', 'leonida-zombie')
$missingFixed = @($mustHave | Where-Object { -not $seenIds.Contains($_) })
Test-That ($missingFixed.Count -eq 0) "five fixed entries present ($($missingFixed -join ', '))"

$topOrderOk = ($mods.Count -ge 3 -and
    $mods[0].id -eq 'replay-editor' -and [bool]$mods[0].pinned -and [bool]$mods[0].approved -and
    $mods[1].id -eq 'kziox-real' -and [bool]$mods[1].pinned -and [bool]$mods[1].approved -and
    $mods[2].id -eq 'vise' -and [bool]$mods[2].pinned -and -not ('approved' -in @($mods[2].PSObject.Properties | ForEach-Object { $_.Name }) -and [bool]$mods[2].approved))
Test-That $topOrderOk "pinned order is replay-editor (approved), kziox-real (approved), vise"

$approvedIds = @($mods | Where-Object { 'approved' -in @($_.PSObject.Properties | ForEach-Object { $_.Name }) -and [bool]$_.approved } | ForEach-Object { $_.id })
Test-That (($approvedIds -join ',') -ceq 'replay-editor,kziox-real') "only replay-editor and kziox-real carry approved=true (got: $($approvedIds -join ','))"

$reMod = $mods | Where-Object { $_.id -eq 'replay-editor' } | Select-Object -First 1
$reOk = ($null -ne $reMod -and $reMod.source.type -eq 'builtin' -and $reMod.source.key -eq 'replay-editor' -and $reMod.licence -eq 'GPL-3.0-only' -and
    ($reMod.summary + ' ' + $reMod.description + ' ' + $reMod.notes) -notmatch 'camera-suite|XIAOHU_CAMERA_SUITE')
Test-That $reOk "replay-editor is builtin GPL-3.0-only Native mod with no camera-suite mention"

# The list as the launchers read it: this one whole, with nothing left out; and 4.2.4 (its reader, word for word) whole too, with every
# entry that carries a one-click release for newer launchers as a plain link.
$mine = ConvertFrom-ModsCatalog $rawText
Test-That ($mine.Ok -and $mine.SkippedUnknown -eq 0 -and ($mine.Catalog.Mods.Count + $mine.SkippedNoText) -eq $mods.Count) "this launcher reads the whole list ($($mine.Error); $(@($mine.Catalog.Mods).Count) of $($mods.Count), $($mine.SkippedUnknown) of an unknown kind)"
$mineNot = @($oneClickLinks | Where-Object { $want = $_; -not @($mine.Catalog.Mods | Where-Object { $_.Id -ceq $want -and $_.OneClick }).Count })
Test-That (-not $mineNot.Count) "every link that carries a one-click release is one-click here ($($mineNot -join ', '))"
$oldReader = Join-Path $PSScriptRoot 'mods-catalog-reader-424.ps1'
$old = & { param([string]$Json) . $oldReader; ConvertFrom-ModsCatalog $Json } $rawText
$oldNot = @($oneClickLinks | Where-Object { $want = $_; -not @($old.Catalog.Mods | Where-Object { $_.Id -ceq $want -and $_.Source.Type -ceq 'link' -and -not $_.OneClick }).Count })
Test-That ($old.Ok -and @($old.Catalog.Mods).Count -eq @($mine.Catalog.Mods).Count -and -not $oldNot.Count) "launcher 4.2.4 reads the whole list, and what is new to it as links ($($old.Error); $(@($old.Catalog.Mods).Count) entries; not links: $($oldNot -join ', '))"

$genPath = Join-Path $repo 'tools\mods\make-catalog.py'
if ([IO.File]::Exists($genPath)) {
    $genText = [IO.File]::ReadAllText($genPath, [Text.Encoding]::UTF8)
    Test-That ($genText -match 'if "approved" in mod:') "make-catalog.py refuses external approved field"
}

# Script itself is ASCII only
$selfBytes = [IO.File]::ReadAllBytes($PSCommandPath)
Test-That (@($selfBytes | Where-Object { $_ -gt 127 }).Count -eq 0) 'mods-catalog.ps1 is ASCII only'

if ($script:fails) {
    Write-Host "$($script:fails) of $($script:count) failed"
    exit 1
}
Write-Host "mods-catalog: ok ($($script:count) checks, $($mods.Count) mods, $($rawBytes.Length) bytes)"
exit 0
