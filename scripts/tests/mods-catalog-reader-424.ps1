# The catalogue reader of launcher 4.2.4, word for word (cut out of its scripts\launcher-mods.ps1 by a tool; do not edit).
# For tests only: what a 4.2.4 launcher makes of a list that newer launchers read. It gives up the whole list for a kind of source it
# does not know and for a download above 512 MB, so a newer entry has to reach it as a link. Used by mods-browse.ps1, mods-catalog.ps1
# and mods-large.ps1, each time inside a scope of its own: the names are those of the launcher of today. ASCII only.

$BrowseModsCatalogMaxBytes = [int64]2MB
$BrowseModsDownloadMaxBytes = [int64]512MB
$BrowseModsMaxEntries = 2000
$BrowseModsCategories = @('gameplay', 'graphics', 'menus', 'audio', 'tools', 'fixes')
$BrowseModsAllowedTo = @('mods', 'vise', 'vise/scripts', 'vise/plugins', 'vise/mods', 'vise/packages')

function Test-PrivateOrLoopbackHost([string]$HostName) {
    if (-not $HostName) { return $true }
    $h = $HostName.Trim().ToLowerInvariant()
    if ($h -in 'localhost', 'localhost.localdomain', '::1', '[::1]', '0.0.0.0') { return $true }
    if ($h.EndsWith('.local') -or $h.EndsWith('.internal')) { return $true }
    $ip = $null
    if ([Net.IPAddress]::TryParse($h.Trim('[', ']'), [ref]$ip)) {
        if ([Net.IPAddress]::IsLoopback($ip)) { return $true }
        $b = $ip.GetAddressBytes()
        if ($b.Length -eq 4) {
            if ($b[0] -eq 10 -or $b[0] -eq 127 -or $b[0] -eq 0) { return $true }
            if ($b[0] -eq 172 -and $b[1] -ge 16 -and $b[1] -le 31) { return $true }
            if ($b[0] -eq 192 -and $b[1] -eq 168) { return $true }
            if ($b[0] -eq 169 -and $b[1] -eq 254) { return $true }
        } else {
            if ($ip.IsIPv6LinkLocal -or $ip.IsIPv6SiteLocal -or ($b[0] -band 0xFE) -eq 0xFC) { return $true }
        }
    }
    return $false
}

function Test-SafeHttpsUrl([string]$Url, [string[]]$AllowedHosts = @(), [string[]]$TestHosts = @()) {
    if (-not $Url -or -not "$Url".Trim()) { return $false }
    $uri = $null
    try { $uri = New-Object Uri($Url.Trim()) } catch { return $false }
    if (-not $uri.IsAbsoluteUri -or $uri.UserInfo) { return $false }
    $hostLower = $uri.Host.ToLowerInvariant()
    if ($TestHosts -and $TestHosts.Count -gt 0) {
        foreach ($th in $TestHosts) {
            if ($hostLower -ceq $th.ToLowerInvariant() -and $uri.Scheme -in 'http', 'https') { return $true }
        }
    }
    if ($uri.Scheme -cne 'https' -or -not $uri.IsDefaultPort) { return $false }
    if (Test-PrivateOrLoopbackHost $hostLower) { return $false }
    if ($AllowedHosts -and $AllowedHosts.Count -gt 0) {
        $ok = $false
        foreach ($ah in $AllowedHosts) {
            if ($hostLower -ceq $ah.ToLowerInvariant()) { $ok = $true; break }
        }
        if (-not $ok) { return $false }
    }
    return $true
}

function Test-CatalogRelPath([string]$Path, [switch]$AllowWildcard) {
    if (-not $Path -or -not "$Path".Trim()) { return $false }
    $p = $Path.Trim()
    if ($p.Length -gt 220 -or $p.IndexOf([char]0) -ge 0) { return $false }
    if ($p.StartsWith('/') -or $p.StartsWith('\') -or $p.IndexOf(':') -ge 0) { return $false }
    if (-not $AllowWildcard -and ($p.IndexOf('*') -ge 0 -or $p.IndexOf('?') -ge 0)) { return $false }
    foreach ($seg in ($p -split '[/\\]')) {
        if ($seg -eq '..') { return $false }
    }
    return $true
}

function Test-BrowseInstallTo([string]$To) {
    if ($To -in $BrowseModsAllowedTo) { return $true }
    if ($To -notmatch '^(?:mods|vise)(?:/[^/\\:*?"<>|\x00-\x1F]{1,80}){1,4}$') { return $false }
    foreach ($seg in $To.Split('/')) { if ($seg -match '^[. ]|[. ]$' -or $seg -match '(?i)^(?:replaced|removed)-') { return $false } }
    return $true
}

function Resolve-ModWorksKind([string]$WorksRaw, [string]$NativeRaw) {
    $w = "$WorksRaw".Trim().ToLowerInvariant()
    if ($w) {
        if ($w -in 'tested', 'should work', 'unsure') { return $w }
        return ''
    }
    $n = "$NativeRaw".Trim().ToLowerInvariant()
    if ($n) {
        switch ($n) {
            'tested'   { return 'tested' }
            'reported' { return 'should work' }
            'untested' { return 'unsure' }
            'no'       { return 'unsure' }
            default    { return '' }
        }
    }
    return 'unsure'
}

function ConvertFrom-ModsCatalog([string]$JsonText, [bool]$AllowApproved = $true) {
    $fail = { param([string]$Why) return @{ Ok = $false; Error = $Why; Catalog = $null; SkippedNoText = 0 } }
    if (-not $JsonText -or -not $JsonText.Trim()) { return (& $fail 'Empty catalogue.') }
    if ([Text.Encoding]::UTF8.GetByteCount($JsonText) -gt $BrowseModsCatalogMaxBytes) { return (& $fail 'Catalogue exceeds maximum allowed size.') }
    $raw = $null
    try { $raw = $JsonText | ConvertFrom-Json -ErrorAction Stop }
    catch { return (& $fail "Invalid JSON: $($_.Exception.Message)") }
    if ($null -eq $raw) { return (& $fail 'Empty JSON object.') }
    $verProp = $raw.PSObject.Properties['version']
    if ($null -eq $verProp -or "$($verProp.Value)" -cne '1') { return (& $fail 'Unsupported catalogue version (expected 1).') }
    $updated = if ($raw.PSObject.Properties['updated']) { "$($raw.updated)".Trim() } else { '' }
    if ($updated -and $updated -notmatch '^\d{4}-\d{2}-\d{2}$') { return (& $fail "Invalid catalogue updated date '$updated'.") }
    $modsProp = $raw.PSObject.Properties['mods']
    if ($null -eq $modsProp -or $null -eq $modsProp.Value) { return (& $fail 'Catalogue missing mods list.') }
    $rawMods = @($modsProp.Value)
    if ($rawMods.Count -gt $BrowseModsMaxEntries) { return (& $fail "Catalogue has too many entries ($($rawMods.Count)).") }

    $seenIds = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    $list = New-Object System.Collections.Generic.List[object]
    $skippedNoText = 0
    $idx = 0

    foreach ($m in $rawMods) {
        $idx++
        if ($null -eq $m) { return (& $fail "Null entry at index $idx.") }
        $id = if ($m.PSObject.Properties['id']) { "$($m.id)".Trim() } else { '' }
        if ($id -cnotmatch '^[a-z0-9][a-z0-9._-]{0,63}$') { return (& $fail "Invalid mod id '$id'.") }
        if (-not $seenIds.Add($id)) { return (& $fail "Duplicate mod id '$id'.") }

        $name = if ($m.PSObject.Properties['name']) { "$($m.name)".Trim() } else { '' }
        $author = if ($m.PSObject.Properties['author']) { "$($m.author)".Trim() } else { '' }
        if (-not $name -or $name.Length -gt 120) { return (& $fail "Invalid name for '$id'.") }
        if (-not $author -or $author.Length -gt 80) { return (& $fail "Invalid author for '$id'.") }

        $summary = if ($m.PSObject.Properties['summary'] -and $null -ne $m.summary) { "$($m.summary)".Trim() } else { '' }
        $description = if ($m.PSObject.Properties['description'] -and $null -ne $m.description) { "$($m.description)".Trim() } else { '' }
        # Owner rule: an entry without a description shows the summary; one with neither is not shown.
        if (-not $summary -and -not $description) {
            $skippedNoText++
            continue
        }
        if (-not $description) { $description = $summary }
        if (-not $summary) { $summary = $description }
        if ($summary.Length -gt 400) { $summary = $summary.Substring(0, 400) }
        if ($description.Length -gt 2000) { $description = $description.Substring(0, 2000) }

        $cat = if ($m.PSObject.Properties['category']) { "$($m.category)".Trim().ToLowerInvariant() } else { '' }
        if ($cat -notin $BrowseModsCategories) { return (& $fail "Invalid category '$cat' for '$id'.") }

        $homepage = if ($m.PSObject.Properties['homepage'] -and $null -ne $m.homepage) { "$($m.homepage)".Trim() } else { '' }
        if ($homepage -and -not (Test-SafeHttpsUrl $homepage)) { return (& $fail "Invalid homepage URL for '$id'.") }

        $licence = 'none stated'
        if ($m.PSObject.Properties['licence'] -and "$($m.licence)".Trim()) { $licence = "$($m.licence)".Trim() }
        elseif ($m.PSObject.Properties['license'] -and "$($m.license)".Trim()) { $licence = "$($m.license)".Trim() }

        $srcRaw = if ($m.PSObject.Properties['source']) { $m.source } else { $null }
        if ($null -eq $srcRaw) { return (& $fail "Missing source for '$id'.") }
        $srcType = if ($srcRaw.PSObject.Properties['type']) { "$($srcRaw.type)".Trim().ToLowerInvariant() } else { '' }
        $source = $null
        $tagText = ''
        $sizeVal = [int64]0
        if ($srcType -eq 'github') {
            $repoSlug = if ($srcRaw.PSObject.Properties['repo']) { "$($srcRaw.repo)".Trim() } else { '' }
            $assetRe = if ($srcRaw.PSObject.Properties['asset']) { "$($srcRaw.asset)".Trim() } else { '' }
            $tag = if ($srcRaw.PSObject.Properties['tag']) { "$($srcRaw.tag)".Trim() } else { '' }
            $sha = if ($srcRaw.PSObject.Properties['sha256']) { "$($srcRaw.sha256)".Trim().ToLowerInvariant() } else { '' }
            $sz = [int64]0
            if ($srcRaw.PSObject.Properties['size']) {
                try { $sz = [int64]$srcRaw.size } catch { return (& $fail "Invalid size for '$id'.") }
            }
            if ($repoSlug -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' -or $repoSlug.Contains('..')) { return (& $fail "Invalid GitHub repo '$repoSlug' for '$id'.") }
            if ($tag -cnotmatch '^[A-Za-z0-9._+-]{1,80}$' -or $tag.Contains('..')) { return (& $fail "Invalid GitHub tag '$tag' for '$id'.") }
            if (-not $assetRe -or $assetRe.Length -gt 200) { return (& $fail "Invalid asset pattern for '$id'.") }
            try { $null = [regex]::new($assetRe) } catch { return (& $fail "Invalid asset regex for '$id'.") }
            if ($sha -cnotmatch '^[0-9a-f]{64}$') { return (& $fail "Invalid sha256 for '$id'.") }
            if ($sz -le 0 -or $sz -gt $BrowseModsDownloadMaxBytes) { return (& $fail "Invalid size '$sz' for '$id'.") }
            $source = @{ Type = 'github'; Repo = $repoSlug; Asset = $assetRe; Tag = $tag; Sha256 = $sha; Size = $sz }
            $tagText = $tag
            $sizeVal = $sz
        } elseif ($srcType -eq 'link') {
            $url = if ($srcRaw.PSObject.Properties['url']) { "$($srcRaw.url)".Trim() } else { '' }
            if (-not (Test-SafeHttpsUrl $url)) { return (& $fail "Invalid link URL for '$id'.") }
            $source = @{ Type = 'link'; Url = $url }
        } elseif ($srcType -eq 'builtin') {
            $key = if ($srcRaw.PSObject.Properties['key']) { "$($srcRaw.key)".Trim().ToLowerInvariant() } else { '' }
            if ($key -cnotmatch '^[a-z0-9][a-z0-9_-]{0,63}$') { return (& $fail "Invalid builtin key '$key' for '$id'.") }
            $source = @{ Type = 'builtin'; Key = $key }
        } else {
            return (& $fail "Unsupported source type '$srcType' for '$id'.")
        }

        $needs = @()
        if ($m.PSObject.Properties['needs'] -and $null -ne $m.needs -and -not ($m.needs -is [string] -and -not $m.needs)) {
            foreach ($n in @($m.needs)) {
                $nv = "$n".Trim().ToLowerInvariant()
                if (-not $nv) { continue }
                if ($nv -cnotmatch '^[a-z0-9][a-z0-9._-]{0,63}$') { return (& $fail "Invalid needs entry '$nv' for '$id'.") }
                $needs += $nv
            }
        }

        $install = @()
        if ($m.PSObject.Properties['install'] -and $null -ne $m.install -and -not ($m.install -is [string] -and -not $m.install)) {
            foreach ($rule in @($m.install)) {
                if ($null -eq $rule -or ($rule -is [string] -and -not $rule)) { continue }
                $from = if ($rule.PSObject.Properties['from']) { "$($rule.from)".Trim() } else { '' }
                $to = if ($rule.PSObject.Properties['to']) { "$($rule.to)".Trim().Replace('\', '/') } else { '' }
                if ($to -in $BrowseModsAllowedTo) { $to = $to.ToLowerInvariant() }
                if (-not (Test-CatalogRelPath $from -AllowWildcard)) { return (& $fail "Unsafe install.from '$from' for '$id'.") }
                if (-not (Test-BrowseInstallTo $to)) { return (& $fail "Invalid install.to '$to' for '$id'.") }
                $install += @{ From = $from; To = $to }
            }
        }
        if ($srcType -eq 'github' -and $install.Count -eq 0) { return (& $fail "GitHub mod '$id' has no install rules.") }

        $ini = @()
        if ($m.PSObject.Properties['ini'] -and $null -ne $m.ini -and -not ($m.ini -is [string] -and -not $m.ini)) {
            foreach ($ir in @($m.ini)) {
                if ($null -eq $ir -or ($ir -is [string] -and -not $ir)) { continue }
                $iFile = if ($ir.PSObject.Properties['file']) { "$($ir.file)".Trim().Replace('\', '/') } else { '' }
                $iSec = if ($ir.PSObject.Properties['section'] -and $null -ne $ir.section) { "$($ir.section)".Trim() } else { '' }
                $iKey = if ($ir.PSObject.Properties['key']) { "$($ir.key)".Trim() } else { '' }
                $iVal = if ($ir.PSObject.Properties['value'] -and $null -ne $ir.value) { "$($ir.value)" } else { '' }
                $iAtLeast = [bool]($ir.PSObject.Properties['atLeast'] -and $ir.atLeast)
                if (-not (Test-CatalogRelPath $iFile) -or $iFile -notmatch '(?i)^(?:mods|vise)/.+\.ini$') { return (& $fail "Invalid ini.file '$iFile' for '$id'.") }
                if ($iSec -match '[\r\n\[\]]') { return (& $fail "Invalid ini.section for '$id'.") }
                if ($iKey -cnotmatch '^[A-Za-z0-9_.-]{1,80}$') { return (& $fail "Invalid ini.key '$iKey' for '$id'.") }
                if ($iVal -match '[\r\n]') { return (& $fail "Invalid ini.value for '$id'.") }
                $ini += @{ File = $iFile; Section = $iSec; Key = $iKey; Value = $iVal; AtLeast = $iAtLeast }
            }
        }

        $worksRaw = if ($m.PSObject.Properties['works'] -and $null -ne $m.works) { "$($m.works)" } else { '' }
        $nativeRaw = if ($m.PSObject.Properties['native'] -and $null -ne $m.native) { "$($m.native)" } else { '' }
        $works = Resolve-ModWorksKind $worksRaw $nativeRaw
        if (-not $works) { return (& $fail "Invalid works/native status for '$id'.") }

        $why = if ($m.PSObject.Properties['why'] -and $null -ne $m.why) { "$($m.why)".Trim() } else { '' }
        if ($why.Length -gt 200) { $why = $why.Substring(0, 200) }
        $notes = if ($m.PSObject.Properties['notes'] -and $null -ne $m.notes) { "$($m.notes)".Trim() } else { '' }
        if ($notes.Length -gt 600) { $notes = $notes.Substring(0, 600) }

        $pop = [double]0
        if ($m.PSObject.Properties['popularity'] -and $null -ne $m.popularity) {
            try { $pop = [double]$m.popularity } catch { return (& $fail "Invalid popularity for '$id'.") }
        }
        $pinned = [bool]($m.PSObject.Properties['pinned'] -and $m.pinned)
        $approved = [bool]($AllowApproved -and $m.PSObject.Properties['approved'] -and $m.approved)

        $img = if ($m.PSObject.Properties['image'] -and $null -ne $m.image) { "$($m.image)".Trim() } else { '' }
        if ($img -and -not (Test-SafeHttpsUrl $img)) { $img = '' }

        $modDate = ''
        foreach ($dk in 'updated', 'added', 'date') {
            if ($m.PSObject.Properties[$dk] -and "$($m.$dk)".Trim() -match '^\d{4}-\d{2}-\d{2}$') { $modDate = "$($m.$dk)".Trim(); break }
        }

        $nameLower = $name.ToLowerInvariant()
        $appKey = if ($approved -and $srcType -eq 'builtin') { '0' } elseif ($approved) { '1' } else { '2' }  # our own mod first
        $pinKey = if ($pinned) { '0' } else { '1' }
        $popInt = [int64][Math]::Max(0, [Math]::Min(9999999999, [Math]::Round($pop)))
        $popSortKey = "$appKey|$pinKey|$((9999999999 - $popInt).ToString('D10'))|$nameLower"
        $dateBase = if ($modDate) { $modDate } else { '0000-00-00' }
        $dChars = $dateBase.ToCharArray()
        for ($ci = 0; $ci -lt $dChars.Length; $ci++) {
            $cv = [int]$dChars[$ci]
            if ($cv -ge 48 -and $cv -le 57) { $dChars[$ci] = [char](105 - $cv) }
        }
        $invDate = New-Object string (,$dChars)
        $newestSortKey = "$invDate|$((999999 - $idx).ToString('D6'))|$nameLower"

        $searchHay = "$name $author $summary $description $why $notes $cat $id".ToLowerInvariant()
        $list.Add([pscustomobject]@{
            Id            = $id
            Name          = $name
            NameLower     = $nameLower
            Author        = $author
            Summary       = $summary
            Description   = $description
            Category      = $cat
            Homepage      = $homepage
            Licence       = $licence
            Source        = $source
            Tag           = $tagText
            Size          = $sizeVal
            Needs         = $needs
            Install       = $install
            Ini           = $ini
            Works         = $works
            Why           = $why
            Notes         = $notes
            Popularity    = $pop
            Pinned        = $pinned
            Approved      = $approved
            Image         = $img
            Date          = $modDate
            OneClick      = ($srcType -eq 'github' -or ($srcType -eq 'builtin' -and $source.Key -eq 'replay-editor'))
            OrderIndex    = $idx
            PopSortKey    = $popSortKey
            NewestSortKey = $newestSortKey
            SearchText    = $searchHay
        })
    }

    return @{
        Ok            = $true
        Error         = ''
        SkippedNoText = $skippedNoText
        Catalog       = @{
            Version = 1
            Updated = $updated
            Mods    = $list.ToArray()
        }
    }
}
