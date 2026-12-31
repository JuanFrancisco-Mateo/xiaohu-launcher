# Browse mods for Xiaohu Native: catalogue loading and refresh, search/filter/sort, verified GitHub downloads,
# safe zip unpacking, VISE & INI helpers, installed-mod tracking, wrong-place mod migration, and image caching.
# Dot-sourced by launcher-gui.ps1 (after launch-checks.ps1 and launcher-native.ps1); defines functions and constants
# only, nothing runs on load. ASCII only, Windows PowerShell 5.1 and PowerShell 7. Tested by scripts\tests\mods-browse.ps1.

$BrowseModsCatalogUrl = 'https://raw.githubusercontent.com/larpxiaohu/xiaohu-launcher/main/scripts/mods-catalog.json'
$BrowseModsApprovedOriginPrefix = 'https://raw.githubusercontent.com/larpxiaohu/xiaohu-launcher/'
$BrowseModsReplayFfmpegFiles = @('ffmpeg.exe', 'avcodec-63.dll', 'avdevice-63.dll', 'avfilter-12.dll', 'avformat-63.dll', 'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll')
$BrowseModsCatalogMaxBytes = [int64]2MB
$BrowseModsDownloadMaxBytes = [int64]512MB
$BrowseModsZipMaxFiles = 500
$BrowseModsZipMaxBytes = [int64]512MB
$BrowseModsImageMaxBytes = [int64]512KB
$BrowseModsImageCacheMaxBytes = [int64]25MB
$BrowseModsBatchSize = 24
$BrowseModsMaxEntries = 2000
$BrowseModsUserAgent = 'Xiaohu-Launcher'
$BrowseModsAcceptKey = 'native_mods_browse_accepted'
$BrowseModsManifestName = '.launcher-installed.json'

$BrowseModsCatalogHosts = @('raw.githubusercontent.com')
$BrowseModsGithubHosts = @(
    'github.com',
    'api.github.com',
    'objects.githubusercontent.com',
    'release-assets.githubusercontent.com',
    'github-releases.githubusercontent.com',
    'codeload.github.com'
)
$BrowseModsCategories = @('gameplay', 'graphics', 'menus', 'audio', 'tools', 'fixes')
$BrowseModsAllowedTo = @('mods', 'vise', 'vise/scripts', 'vise/plugins', 'vise/mods', 'vise/packages')
$BrowseModsBlockedExt = '(?i)\.(?:exe|msi|cmd|bat|ps1|psm1|psd1|vbs|vbe|js|jse|wsf|wsh|scr|com|pif|lnk|reg|hta|cpl|jar)$'

# The same words as in locales\en.json (launcher.mods.browse_*).
$BrowseModsEnglish = @{
    disclaimer       = 'Install at your own risk. Not affiliated with Xiaohu.'
    tab_installed    = 'Installed'
    tab_browse       = 'Browse mods'
    search_hint      = 'Search by name, author or words...'
    sort_popular     = 'Popular'
    sort_name        = 'Name'
    sort_newest      = 'Newest'
    filter_oneclick  = 'One-click install'
    filter_hide_uns  = 'Hide unsure'
    filter_favs      = 'Favourites'
    fav_add          = 'Add to favourites'
    fav_remove       = 'Remove from favourites'
    state_on         = 'On'
    state_off        = 'Off'
    btn_switch_off   = 'Switch off'
    btn_switch_on    = 'Switch on'
    switched_off     = 'Switched off {0}.'
    switched_on      = 'Switched on {0}.'
    switched_next_start = '{0} The game is running, so this counts from the next start.'
    switch_clash     = 'Could not switch {0}: a file with that name already exists. Nothing was overwritten.'
    switch_failed    = 'Could not switch {0}: {1}'
    waits_vise       = 'Not loaded: VISE is off'
    waits_mods       = 'Not loaded: Load mods is off'
    waits_vise_missing = 'Not loaded: VISE is not installed'
    refresh_list     = 'Refresh list'
    cat_all          = 'All'
    cat_gameplay     = 'Gameplay'
    cat_graphics     = 'Graphics'
    cat_menus        = 'Menus'
    cat_audio        = 'Audio'
    cat_tools        = 'Tools'
    cat_fixes        = 'Fixes'
    mark_tested      = 'Tested'
    mark_should      = 'Should work, not tested by us'
    mark_unsure      = 'Not sure it works'
    approved_badge   = 'Recommended - approved by Xiaohu'
    approved_third_risk = 'Made by {0}, not by Xiaohu. Install at your own risk.'
    pinned_badge     = 'Featured'
    by_author        = 'by {0}'
    btn_install      = 'Install'
    btn_update       = 'Update'
    btn_installed    = 'Installed'
    btn_remove       = 'Remove'
    btn_open_page    = 'Open page'
    btn_coming_soon  = 'Coming soon'
    btn_details      = 'Details'
    btn_back         = 'Back to list'
    btn_creator_page = 'Open creator page'
    btn_show_more    = 'Show more ({0} of {1} shown)'
    count_shown      = 'Showing {0} of {1} mods'
    count_all        = '{0} mods'
    empty_catalog    = 'No mods in the list yet.'
    empty_filter     = 'No mods match your search or filters.'
    offline_note     = 'Offline: showing the list shipped with Xiaohu. Installing new mods needs internet.'
    refresh_failed   = 'Could not refresh the list online. Showing the local list.'
    refresh_ok       = 'Mod list updated ({0} mods).'
    loading_list     = 'Loading mod list...'
    changed_by_you   = 'Changed by you'
    changed_note     = 'You changed one or more files of this mod. They will be kept in replaced-(date) before any change.'
    needs_vise       = 'Needs VISE'
    detail_author    = 'Author'
    detail_licence   = 'Licence'
    detail_version   = 'Version'
    detail_date      = 'Date'
    detail_size      = 'Download size'
    detail_needs     = 'Needs'
    detail_status    = 'Compatibility'
    detail_notes     = 'Notes'
    detail_none      = 'None'
    first_risk       = 'Install at your own risk. Not affiliated with Xiaohu.' + "`n`n" + 'Mods are other people''s programs and run with all the rights of your Windows account on this PC. We have not tested most of the mods in this list. Take only what you trust, and use them in offline story mode only.' + "`n`n" + 'Your saves will be backed up first before installing.'
    first_risk_go    = 'Accept and continue?'
    backup_running   = 'Backing up your saves first...'
    backup_done      = 'Saves backed up before installing.'
    backup_failed    = 'Saves could not be backed up ({0}). Continue installing anyway?'
    ask_vise_install = '{0} needs VISE. Install VISE''s official bundle first?'
    vise_no_entry    = '{0} needs VISE, which is not installed yet. Install VISE first (see native\docs\VISE.md).'
    ask_enable_vise  = 'Turn on "Load VISE" so this mod loads at the next start?'
    ask_enable_mods  = 'Turn on "Load mods" so this mod loads at the next start?'
    downloading      = 'Downloading {0}...'
    verifying        = 'Checking file size and SHA-256...'
    unpacking        = 'Installing {0}...'
    installed_ok     = 'Installed {0} ({1}).'
    updated_ok       = 'Updated {0} to {1}.'
    removed_ok       = 'Removed {0} (moved to removed-{1}).'
    install_failed   = 'Install failed: {0}'
    remove_failed    = 'Remove failed: {0}'
    hash_mismatch    = 'Download check failed: size or SHA-256 did not match the list. Nothing was installed.'
    game_running     = 'Close the game first before installing or removing mods.'
    builtin_soon     = 'Built into Xiaohu. Coming soon for Native.'
    builtin_ready    = 'Built in and ready.'
    replay_keys      = 'In-game keys: F2 opens it, F4 starts and stops recording.'
    replay_missing   = 'The replay-editor folder is missing from this Xiaohu folder. Extract the full release zip again.'
    replay_damaged   = 'ReplayEditor.dll failed verification against editor.txt. Extract the full release zip again.'
    replay_ffmpeg_ask = 'Fetch FFmpeg (about 105 MB) so the Replay Editor can save videos?'
    replay_ffmpeg_need = 'Saving videos needs FFmpeg.'
    replay_ffmpeg_btn = 'Get FFmpeg'
    replay_ffmpeg_retry = 'Retry FFmpeg'
    replay_ffmpeg_running = 'Fetching FFmpeg for the Replay Editor...'
    replay_ffmpeg_ok = 'FFmpeg is ready: the Replay Editor can save videos.'
    replay_ffmpeg_fail = 'FFmpeg could not be fetched ({0}). The Replay Editor stays installed; saving videos needs FFmpeg.'
    replay_removed   = 'Removed Replay Editor (your clips, projects and videos stay untouched).'
    wrong_title      = 'Mods found in the old engine''s folder'
    wrong_text       = 'Found {0} file(s) in the old engine''s folder (target\release) that Native does not load there: {1}. Copy them to Native''s folders?'
    wrong_skipped    = 'Skipped (not made for Native): {0}'
    wrong_copy_btn   = 'Copy to Native'
    wrong_dismiss    = 'Not now'
    wrong_done       = 'Copied {0} file(s) to Native''s folders. Nothing was deleted from target\release.'
}

function Get-BrowseModsText([string]$Key, [object[]]$With = @(), [string]$Language = '') {
    $fallback = if ($BrowseModsEnglish.ContainsKey($Key)) { [string]$BrowseModsEnglish[$Key] } else { $Key }
    if (Get-Command Get-LauncherText -ErrorAction SilentlyContinue) {
        return (Get-LauncherText "launcher.mods.browse_$Key" $fallback $With $Language)
    }
    $t = $fallback
    for ($i = 0; $i -lt $With.Count; $i++) { $t = $t.Replace("{$i}", [string]$With[$i]) }
    return $t
}

# ---- URL & Host Validation --------------------------------------------------------------------------------------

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

# Validates a URL strictly: HTTPS, default port, no userinfo, optional allowed host list.
# $TestHosts is ONLY for automated unit tests talking to a local loopback HttpListener.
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

# ---- Catalogue Parsing & Schema Validation ----------------------------------------------------------------------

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

# Where an install rule may put files: one of $BrowseModsAllowedTo, or a folder of the mod's own below it (vise/packages/<name>, mods/<name>, vise/profiles).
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

# Validates and normalizes a catalogue JSON string against the fixed schema.
# $AllowApproved: only the shipped catalogue or one fetched from our own GitHub URL may set approved=true.
# Returns @{ Ok; Error; Catalog; SkippedNoText }. On any schema violation returns Ok=$false.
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

function Read-ModsCatalogFile([string]$Path, [bool]$AllowApproved = $true) {
    if (-not $Path -or -not [IO.File]::Exists($Path)) {
        return @{ Ok = $false; Error = 'Catalogue file not found.'; Catalog = $null; SkippedNoText = 0 }
    }
    try {
        $fi = New-Object IO.FileInfo($Path)
        if ($fi.Length -gt $BrowseModsCatalogMaxBytes) {
            return @{ Ok = $false; Error = 'Catalogue file is too large.'; Catalog = $null; SkippedNoText = 0 }
        }
        $txt = [IO.File]::ReadAllText($Path, [Text.Encoding]::UTF8)
        return (ConvertFrom-ModsCatalog $txt $AllowApproved)
    } catch {
        return @{ Ok = $false; Error = $_.Exception.Message; Catalog = $null; SkippedNoText = 0 }
    }
}

function Get-EffectiveModsCatalog([string]$Repo, [string]$CachePath = '', [string]$ShippedOverride = '') {
    $shippedPath = if ($ShippedOverride) { $ShippedOverride } else { Join-Path $Repo 'scripts\mods-catalog.json' }
    $shipped = Read-ModsCatalogFile $shippedPath
    $cached = if ($CachePath) { Read-ModsCatalogFile $CachePath } else { @{ Ok = $false } }
    if ($cached.Ok -and (-not $shipped.Ok -or (-not $shipped.Catalog.Updated) -or ($cached.Catalog.Updated -ge $shipped.Catalog.Updated))) {
        return @{ Ok = $true; Catalog = $cached.Catalog; Source = 'cached'; Error = '' }
    }
    if ($shipped.Ok) {
        return @{ Ok = $true; Catalog = $shipped.Catalog; Source = 'shipped'; Error = '' }
    }
    return @{ Ok = $false; Catalog = @{ Version = 1; Updated = ''; Mods = @() }; Source = 'none'; Error = $shipped.Error }
}

# ---- Filtering & Sorting (Fast for 500+ mods) -------------------------------------------------------------------

function Select-BrowseMods {
    param(
        $Mods,
        [string]$Query = '',
        [string]$Category = 'all',
        [string]$Sort = 'popular',
        [bool]$OneClickOnly = $false,
        [bool]$HideUnsure = $false,
        [bool]$FavouritesOnly = $false,
        [hashtable]$Favourites = $null
    )
    if ($null -eq $Mods) { return @() }
    $cat = "$Category".Trim().ToLowerInvariant()
    $tokens = @()
    $q = "$Query".Trim().ToLowerInvariant()
    if ($q) { $tokens = @($q -split '\s+' | Where-Object { $_ }) }

    $hits = New-Object System.Collections.Generic.List[object]
    foreach ($m in $Mods) {
        if ($cat -and $cat -ne 'all' -and $m.Category -cne $cat) { continue }
        if ($OneClickOnly -and -not $m.OneClick) { continue }
        if ($HideUnsure -and $m.Works -ceq 'unsure') { continue }
        if ($FavouritesOnly -and (-not $Favourites -or -not $Favourites.ContainsKey($m.Id.ToLowerInvariant()))) { continue }
        if ($tokens.Count -gt 0) {
            $ok = $true
            $hay = [string]$m.SearchText
            foreach ($tok in $tokens) {
                if ($hay.IndexOf($tok, [StringComparison]::Ordinal) -lt 0) { $ok = $false; break }
            }
            if (-not $ok) { continue }
        }
        $hits.Add($m)
    }
    if ($hits.Count -le 1) { return $hits.ToArray() }

    $arr = $hits.ToArray()
    switch ("$Sort".Trim().ToLowerInvariant()) {
        'name'   { return @($arr | Sort-Object -Property NameLower) }
        'newest' { return @($arr | Sort-Object -Property NewestSortKey) }
        default  { return @($arr | Sort-Object -Property PopSortKey) }
    }
}

# ---- Strict HTTPS Streaming HTTP Client (Manual Redirect Check) -------------------------------------------------

function Invoke-BrowseHttpFetch {
    param(
        [Parameter(Mandatory)][string]$Url,
        [string]$OutPath = '',
        [string[]]$AllowedHosts = @(),
        [string[]]$TestHosts = @(),
        [int64]$MaxBytes = 2MB,
        [int]$TimeoutMs = 15000,
        [string]$Accept = '*/*',
        [scriptblock]$OnProgress = $null
    )
    $curUrl = $Url
    $maxHops = 5
    try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch { }
    for ($hop = 0; $hop -le $maxHops; $hop++) {
        if (-not (Test-SafeHttpsUrl $curUrl $AllowedHosts $TestHosts)) {
            return @{ Ok = $false; StatusCode = 0; Bytes = [int64]0; Text = ''; Offline = $false; RefusedHost = $true; Error = "Blocked URL (host or protocol not allowed): $curUrl" }
        }
        $req = [System.Net.HttpWebRequest]::Create($curUrl)
        $req.Method = 'GET'
        $req.UserAgent = $BrowseModsUserAgent
        $req.Accept = $Accept
        $req.Timeout = $TimeoutMs
        $req.ReadWriteTimeout = $TimeoutMs
        $req.AllowAutoRedirect = $false
        try { if ($req.Proxy) { $req.Proxy.Credentials = [Net.CredentialCache]::DefaultNetworkCredentials } } catch { }

        $resp = $null
        try {
            $resp = $req.GetResponse()
        } catch [System.Net.WebException] {
            $we = $_.Exception
            if ($we.Response -is [System.Net.HttpWebResponse]) {
                $r = $we.Response
                $code = [int]$r.StatusCode
                if ($code -in 301, 302, 303, 307, 308) {
                    $loc = [string]$r.Headers['Location']
                    $r.Dispose()
                    if (-not $loc) { return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = 'Empty redirect location.' } }
                    try { $curUrl = (New-Object Uri((New-Object Uri($curUrl)), $loc)).AbsoluteUri } catch { return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = 'Invalid redirect URL.' } }
                    continue
                }
                $r.Dispose()
                return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = "Server returned HTTP $code." }
            }
            return @{ Ok = $false; StatusCode = 0; Bytes = [int64]0; Text = ''; Offline = $true; Error = "Offline or unable to reach server: $($we.Message)" }
        } catch {
            return @{ Ok = $false; StatusCode = 0; Bytes = [int64]0; Text = ''; Offline = $true; Error = $_.Exception.Message }
        }

        try {
            $code = [int]$resp.StatusCode
            if ($code -in 301, 302, 303, 307, 308) {
                $loc = [string]$resp.Headers['Location']
                if (-not $loc) { return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = 'Empty redirect location.' } }
                try { $curUrl = (New-Object Uri((New-Object Uri($curUrl)), $loc)).AbsoluteUri } catch { return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = 'Invalid redirect URL.' } }
                continue
            }
            if ($code -lt 200 -or $code -ge 300) {
                return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; Error = "Server returned HTTP $code." }
            }
            $total = [int64]$resp.ContentLength
            if ($total -gt 0 -and $total -gt $MaxBytes) {
                return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; TooLarge = $true; Error = "File is larger than the limit ($total bytes)." }
            }
            $inStream = $resp.GetResponseStream()
            $outStream = $null
            $ms = $null
            try {
                if ($OutPath) {
                    $parent = Split-Path -Parent $OutPath
                    if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
                    $outStream = [IO.File]::Create($OutPath)
                } else {
                    $ms = New-Object IO.MemoryStream
                    $outStream = $ms
                }
                $buf = New-Object byte[] 65536
                $done = [int64]0
                $lastTick = [Environment]::TickCount
                while ($true) {
                    $n = $inStream.Read($buf, 0, $buf.Length)
                    if ($n -le 0) { break }
                    $done += $n
                    if ($done -gt $MaxBytes) {
                        $outStream.Dispose(); $outStream = $null
                        if ($OutPath -and [IO.File]::Exists($OutPath)) { try { [IO.File]::Delete($OutPath) } catch { } }
                        return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $false; TooLarge = $true; Error = "Download exceeded size limit ($MaxBytes bytes)." }
                    }
                    $outStream.Write($buf, 0, $n)
                    if ($null -ne $OnProgress) {
                        $nowTick = [Environment]::TickCount
                        if (($nowTick - $lastTick) -ge 120 -or ($total -gt 0 -and $done -ge $total)) {
                            $lastTick = $nowTick
                            try { & $OnProgress $done $total } catch { }
                        }
                    }
                }
                if ($total -gt 0 -and $done -ne $total) {
                    $outStream.Dispose(); $outStream = $null
                    if ($OutPath -and [IO.File]::Exists($OutPath)) { try { [IO.File]::Delete($OutPath) } catch { } }
                    return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $true; Error = "Connection ended early ($done of $total bytes)." }
                }
                $textOut = ''
                if (-not $OutPath -and $null -ne $ms) {
                    $textOut = [Text.Encoding]::UTF8.GetString($ms.ToArray())
                }
                return @{ Ok = $true; StatusCode = $code; Bytes = $done; Text = $textOut; Offline = $false; Error = '' }
            } finally {
                if ($null -ne $outStream) { $outStream.Dispose() }
                if ($null -ne $inStream) { $inStream.Dispose() }
            }
        } finally {
            if ($null -ne $resp) { $resp.Dispose() }
        }
    }
    return @{ Ok = $false; StatusCode = 0; Bytes = [int64]0; Text = ''; Offline = $false; Error = 'Too many redirects.' }
}

function Invoke-RefreshModsCatalog {
    param(
        [string]$Url = $BrowseModsCatalogUrl,
        [string]$CachePath = '',
        [string]$ShippedUpdated = '',
        [string[]]$TestHosts = @(),
        [bool]$TrustApproved = $false,
        [int]$TimeoutMs = 10000
    )
    $res = Invoke-BrowseHttpFetch -Url $Url -AllowedHosts $BrowseModsCatalogHosts -TestHosts $TestHosts -MaxBytes $BrowseModsCatalogMaxBytes -TimeoutMs $TimeoutMs -Accept 'application/json'
    if (-not $res.Ok) {
        return @{ Ok = $false; Offline = [bool]$res.Offline; Error = $res.Error; Catalog = $null }
    }
    # Only our own GitHub catalogue URL (or explicit test flag) may set approved=true.
    $allowApproved = $Url.StartsWith($BrowseModsApprovedOriginPrefix, [StringComparison]::OrdinalIgnoreCase) -or ($TrustApproved -and $TestHosts.Count -gt 0)
    $parsed = ConvertFrom-ModsCatalog $res.Text $allowApproved
    if (-not $parsed.Ok) {
        return @{ Ok = $false; Offline = $false; Error = "Remote catalogue rejected: $($parsed.Error)"; Catalog = $null }
    }
    if ($ShippedUpdated -and $parsed.Catalog.Updated -and $parsed.Catalog.Updated -lt $ShippedUpdated) {
        return @{ Ok = $false; Offline = $false; Error = 'Remote catalogue is older than shipped catalogue.'; Catalog = $null }
    }
    if ($CachePath) {
        try {
            $dir = Split-Path -Parent $CachePath
            if ($dir) { [void][IO.Directory]::CreateDirectory($dir) }
            $utf8 = New-Object Text.UTF8Encoding($false)
            $tmp = "$CachePath.$PID.tmp"
            [IO.File]::WriteAllText($tmp, $res.Text, $utf8)
            if ([IO.File]::Exists($CachePath)) { [IO.File]::Replace($tmp, $CachePath, [NullString]::Value) } else { [IO.File]::Move($tmp, $CachePath) }
        } catch { }
    }
    return @{ Ok = $true; Offline = $false; Error = ''; Catalog = $parsed.Catalog }
}

# ---- Thumbnail Image Cache (Background, Size-Capped) ------------------------------------------------------------

function Get-StringSha256Hex([string]$Text) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text))
        return ([BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant())
    } finally { $sha.Dispose() }
}

function Get-FileSha256Hex([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $fs = [IO.File]::OpenRead($Path)
    try {
        $bytes = $sha.ComputeHash($fs)
        return ([BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant())
    } finally {
        $fs.Dispose()
        $sha.Dispose()
    }
}

function Test-ImageHeaderBytes([byte[]]$Bytes) {
    if ($null -eq $Bytes -or $Bytes.Length -lt 12) { return $false }
    # PNG
    if ($Bytes[0] -eq 0x89 -and $Bytes[1] -eq 0x50 -and $Bytes[2] -eq 0x4E -and $Bytes[3] -eq 0x47) { return $true }
    # JPEG
    if ($Bytes[0] -eq 0xFF -and $Bytes[1] -eq 0xD8 -and $Bytes[2] -eq 0xFF) { return $true }
    # GIF
    if ($Bytes[0] -eq 0x47 -and $Bytes[1] -eq 0x49 -and $Bytes[2] -eq 0x46 -and $Bytes[3] -eq 0x38) { return $true }
    # BMP
    if ($Bytes[0] -eq 0x42 -and $Bytes[1] -eq 0x4D) { return $true }
    # WEBP (RIFF....WEBP)
    if ($Bytes[0] -eq 0x52 -and $Bytes[1] -eq 0x49 -and $Bytes[2] -eq 0x46 -and $Bytes[3] -eq 0x46 -and $Bytes[8] -eq 0x57 -and $Bytes[9] -eq 0x45 -and $Bytes[10] -eq 0x42 -and $Bytes[11] -eq 0x50) { return $true }
    return $false
}

function Get-CachedModImagePath([string]$CacheDir, [string]$Url) {
    if (-not $CacheDir -or -not $Url) { return '' }
    return (Join-Path $CacheDir ("$(Get-StringSha256Hex $Url).img"))
}

function Invoke-TrimModImageCache([string]$CacheDir, [int64]$MaxTotalBytes = $BrowseModsImageCacheMaxBytes) {
    if (-not $CacheDir -or -not [IO.Directory]::Exists($CacheDir)) { return }
    try {
        $files = @(Get-ChildItem -LiteralPath $CacheDir -Filter '*.img' -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc)
        [int64]$total = 0
        foreach ($f in $files) { $total += $f.Length }
        foreach ($f in $files) {
            if ($total -le $MaxTotalBytes) { break }
            try { $len = $f.Length; [IO.File]::Delete($f.FullName); $total -= $len } catch { }
        }
    } catch { }
}

function Invoke-FetchModImage {
    param(
        [Parameter(Mandatory)][string]$Url,
        [Parameter(Mandatory)][string]$CacheDir,
        [string[]]$TestHosts = @(),
        [int]$TimeoutMs = 8000
    )
    if (-not (Test-SafeHttpsUrl $Url @() $TestHosts)) { return @{ Ok = $false; Path = ''; Error = 'Image URL not allowed.' } }
    $dest = Get-CachedModImagePath $CacheDir $Url
    if ([IO.File]::Exists($dest)) { return @{ Ok = $true; Path = $dest; Cached = $true; Error = '' } }
    [void][IO.Directory]::CreateDirectory($CacheDir)
    $tmp = "$dest.$PID.$([guid]::NewGuid().ToString('N').Substring(0, 6)).tmp"
    $res = Invoke-BrowseHttpFetch -Url $Url -OutPath $tmp -AllowedHosts @() -TestHosts $TestHosts -MaxBytes $BrowseModsImageMaxBytes -TimeoutMs $TimeoutMs -Accept 'image/*'
    if (-not $res.Ok -or -not [IO.File]::Exists($tmp)) {
        try { if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) } } catch { }
        return @{ Ok = $false; Path = ''; Error = $res.Error }
    }
    try {
        $hdr = New-Object byte[] 12
        $fs = [IO.File]::OpenRead($tmp)
        try { $read = $fs.Read($hdr, 0, 12) } finally { $fs.Dispose() }
        if ($read -lt 12 -or -not (Test-ImageHeaderBytes $hdr)) {
            [IO.File]::Delete($tmp)
            return @{ Ok = $false; Path = ''; Error = 'Not a supported image file.' }
        }
        if ([IO.File]::Exists($dest)) { [IO.File]::Delete($tmp) } else { [IO.File]::Move($tmp, $dest) }
        Invoke-TrimModImageCache $CacheDir
        return @{ Ok = $true; Path = $dest; Cached = $false; Error = '' }
    } catch {
        try { if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) } } catch { }
        return @{ Ok = $false; Path = ''; Error = $_.Exception.Message }
    }
}

# ---- GitHub Release Asset Resolution & Download Verification ----------------------------------------------------

function Resolve-ModGithubAssetUrl {
    param(
        [Parameter(Mandatory)][hashtable]$Source,
        [string]$ApiBaseUrl = 'https://api.github.com',
        [string]$WebBaseUrl = 'https://github.com',
        [string[]]$TestHosts = @(),
        [int]$TimeoutMs = 15000
    )
    $repo = [string]$Source.Repo
    $tag = [string]$Source.Tag
    $assetRe = [string]$Source.Asset
    $apiUrl = "$($ApiBaseUrl.TrimEnd('/'))/repos/$repo/releases/tags/$tag"
    $res = Invoke-BrowseHttpFetch -Url $apiUrl -AllowedHosts $BrowseModsGithubHosts -TestHosts $TestHosts -MaxBytes 1MB -TimeoutMs $TimeoutMs -Accept 'application/vnd.github+json'
    if ($res.Ok) {
        try {
            $rel = $res.Text | ConvertFrom-Json -ErrorAction Stop
            $assets = if ($rel -and $rel.PSObject.Properties['assets']) { @($rel.assets) } else { @() }
            $rx = [regex]::new($assetRe, [Text.RegularExpressions.RegexOptions]::IgnoreCase)
            foreach ($a in $assets) {
                $aname = if ($a -and $a.PSObject.Properties['name']) { "$($a.name)" } else { '' }
                $aurl = if ($a -and $a.PSObject.Properties['browser_download_url']) { "$($a.browser_download_url)" } else { '' }
                if ($aname -and $rx.IsMatch($aname) -and (Test-SafeHttpsUrl $aurl $BrowseModsGithubHosts $TestHosts)) {
                    return @{ Ok = $true; Url = $aurl; FileName = $aname; Error = '' }
                }
            }
            return @{ Ok = $false; Url = ''; FileName = ''; Error = "Release $tag of $repo has no file matching '$assetRe'." }
        } catch {
            return @{ Ok = $false; Url = ''; FileName = ''; Error = "Could not read GitHub release metadata: $($_.Exception.Message)" }
        }
    }
    # If API is rate-limited (403) and asset is a plain literal filename, construct the exact tag download URL directly.
    if ($res.StatusCode -eq 403 -and $assetRe -cmatch '^[A-Za-z0-9._-]+$') {
        $direct = "$($WebBaseUrl.TrimEnd('/'))/$repo/releases/download/$tag/$assetRe"
        if (Test-SafeHttpsUrl $direct $BrowseModsGithubHosts $TestHosts) {
            return @{ Ok = $true; Url = $direct; FileName = $assetRe; Error = '' }
        }
    }
    return @{ Ok = $false; Url = ''; FileName = ''; Offline = [bool]$res.Offline; Error = $res.Error }
}

function Test-ModArchiveDigest([string]$FilePath, [int64]$ExpectedSize, [string]$ExpectedSha256) {
    if (-not $FilePath -or -not [IO.File]::Exists($FilePath)) {
        return @{ Ok = $false; Error = 'Downloaded file is missing.' }
    }
    $fi = New-Object IO.FileInfo($FilePath)
    if ($fi.Length -ne $ExpectedSize) {
        return @{ Ok = $false; Error = "File size mismatch (got $($fi.Length) bytes, expected $ExpectedSize)." }
    }
    $gotHash = Get-FileSha256Hex $FilePath
    if ($gotHash -cne $ExpectedSha256.Trim().ToLowerInvariant()) {
        return @{ Ok = $false; Error = 'SHA-256 checksum mismatch.' }
    }
    return @{ Ok = $true; Error = '' }
}

# ---- Safe Zip Unpacking -----------------------------------------------------------------------------------------

function Test-BrowseZipEntrySafe([string]$EntryFullName) {
    if ([string]::IsNullOrWhiteSpace($EntryFullName)) { return $false }
    if ($EntryFullName.IndexOf([char]0) -ge 0) { return $false }
    if ($EntryFullName.StartsWith('/') -or $EntryFullName.StartsWith('\')) { return $false }
    if ($EntryFullName.IndexOf(':') -ge 0) { return $false }
    foreach ($seg in ($EntryFullName -split '[/\\]')) {
        if ($seg -eq '..') { return $false }
    }
    return $true
}

# Safely unpacks a zip archive into a fresh directory. Refuses traversal, absolute paths, symlinks,
# too many files, and excessive uncompressed bytes (including zip bombs checked while streaming).
function Expand-ModArchiveSafely {
    param(
        [Parameter(Mandatory)][string]$ZipPath,
        [Parameter(Mandatory)][string]$UnpackDir,
        [int]$MaxFiles = $BrowseModsZipMaxFiles,
        [int64]$MaxBytes = $BrowseModsZipMaxBytes
    )
    if (-not [IO.File]::Exists($ZipPath)) { return @{ Ok = $false; Files = @(); Error = 'Archive file not found.' } }
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [void][IO.Directory]::CreateDirectory($UnpackDir)
    $rootFull = [IO.Path]::GetFullPath($UnpackDir).TrimEnd('\') + '\'
    $za = $null
    try {
        $za = [IO.Compression.ZipFile]::OpenRead($ZipPath)
        $entries = New-Object System.Collections.Generic.List[object]
        [int64]$declaredTotal = 0
        foreach ($entry in $za.Entries) {
            $raw = [string]$entry.FullName
            if (-not (Test-BrowseZipEntrySafe $raw)) {
                return @{ Ok = $false; Files = @(); Error = "Refused archive: unsafe entry path '$raw'." }
            }
            # Reject Unix symlink entries (mode 0120000 in upper 16 bits of ExternalAttributes).
            $extAttr = [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]$entry.ExternalAttributes), 0)
            $unixMode = ($extAttr -shr 16) -band 0xF000
            if ($unixMode -eq 0xA000) {
                return @{ Ok = $false; Files = @(); Error = "Refused archive: symbolic link entry '$raw'." }
            }
            $isDir = $raw.EndsWith('/') -or $raw.EndsWith('\') -or ($entry.Name -eq '' -and $entry.Length -eq 0)
            if ($isDir) { continue }
            $segs = @($raw -split '[/\\]' | Where-Object { $_ -and $_ -ne '.' })
            if ($segs.Count -eq 0) { continue }
            $relSlash = $segs -join '/'
            $relBack = $segs -join '\'
            $dest = [IO.Path]::GetFullPath((Join-Path $UnpackDir $relBack))
            if (-not $dest.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)) {
                return @{ Ok = $false; Files = @(); Error = "Refused archive: entry escapes folder '$raw'." }
            }
            $declaredTotal += [int64]$entry.Length
            if ($declaredTotal -gt $MaxBytes) {
                return @{ Ok = $false; Files = @(); Error = "Refused archive: exceeds maximum unpacked size ($MaxBytes bytes)." }
            }
            $entries.Add([pscustomobject]@{ Entry = $entry; RelSlash = $relSlash; RelBack = $relBack; Dest = $dest })
            if ($entries.Count -gt $MaxFiles) {
                return @{ Ok = $false; Files = @(); Error = "Refused archive: exceeds maximum file count ($MaxFiles)." }
            }
        }

        [int64]$actualTotal = 0
        $buf = New-Object byte[] 65536
        $outFiles = New-Object System.Collections.Generic.List[string]
        foreach ($item in $entries) {
            $parent = [IO.Path]::GetDirectoryName($item.Dest)
            if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
            $inS = $item.Entry.Open()
            try {
                $outS = [IO.File]::Open($item.Dest, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
                try {
                    while ($true) {
                        $n = $inS.Read($buf, 0, $buf.Length)
                        if ($n -le 0) { break }
                        $actualTotal += $n
                        if ($actualTotal -gt $MaxBytes) {
                            throw "Refused archive: unpacked stream exceeded maximum size ($MaxBytes bytes)."
                        }
                        $outS.Write($buf, 0, $n)
                    }
                } finally { $outS.Dispose() }
            } finally { $inS.Dispose() }
            $outFiles.Add($item.RelSlash)
        }
        return @{ Ok = $true; Files = $outFiles.ToArray(); Error = '' }
    } catch {
        return @{ Ok = $false; Files = @(); Error = $_.Exception.Message }
    } finally {
        if ($null -ne $za) { $za.Dispose() }
    }
}

# ---- Install Rule Matching & File Placement ---------------------------------------------------------------------

function ConvertTo-GlobRegex([string]$Pattern) {
    $norm = $Pattern.Trim().Replace('\', '/').TrimStart('/')
    $sb = New-Object Text.StringBuilder
    [void]$sb.Append('^')
    for ($i = 0; $i -lt $norm.Length; $i++) {
        $ch = $norm[$i]
        if ($ch -eq '*') {
            if ($i + 1 -lt $norm.Length -and $norm[$i + 1] -eq '*') {
                [void]$sb.Append('.*')
                $i++
            } else {
                [void]$sb.Append('[^/]*')
            }
        } elseif ($ch -eq '?') {
            [void]$sb.Append('[^/]')
        } else {
            [void]$sb.Append([regex]::Escape([string]$ch))
        }
    }
    [void]$sb.Append('$')
    return [regex]::new($sb.ToString(), [Text.RegularExpressions.RegexOptions]::IgnoreCase)
}

function Get-GlobStaticPrefix([string]$Pattern) {
    $norm = $Pattern.Trim().Replace('\', '/').TrimStart('/')
    $segs = @($norm -split '/')
    $keep = @()
    foreach ($s in $segs) {
        if ($s.Contains('*') -or $s.Contains('?')) { break }
        $keep += $s
    }
    if ($keep.Count -eq 0) { return '' }
    # If the pattern had no wildcards at all, its directory prefix is all but the last segment.
    if ($keep.Count -eq $segs.Count) {
        if ($keep.Count -le 1) { return '' }
        return (($keep[0..($keep.Count - 2)] -join '/') + '/')
    }
    return (($keep -join '/') + '/')
}

# Maps a catalogue "to" target into @{ RootKind; BaseDir; SubPrefix }.
function Resolve-BrowseInstallTarget([string]$To, $State) {
    if (-not (Test-BrowseInstallTo $To)) { return $null }
    $kind, $sub = $To.Split([char[]]'/', 2)
    $kind = $kind.ToLowerInvariant()
    return @{ RootKind = $kind; RootDir = $(if ($kind -eq 'vise') { $State.Vise } else { $State.Folder }); SubPrefix = "$sub".Replace('/', '\') }
}

# Resolves which unpacked files get copied where according to the mod's install rules.
# Never copies blocked executable/script files or xinput1_4.dll; disables vise-mnk.asi when installing VISE.
function Get-BrowseInstallPlan([string]$UnpackDir, [string[]]$ExtractedFiles, $InstallRules, $State, [bool]$IsViseBundle = $false) {
    $plan = New-Object System.Collections.Generic.List[object]
    $seenDest = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

    # Detect single top-level wrapper folder (e.g. "ModName-v1.0/...") as fallback when direct match finds nothing.
    $topSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    $allHaveSlash = $ExtractedFiles.Count -gt 0
    foreach ($ef in $ExtractedFiles) {
        $slash = $ef.IndexOf('/')
        if ($slash -le 0) { $allHaveSlash = $false; break }
        [void]$topSet.Add($ef.Substring(0, $slash))
    }
    $wrapper = if ($allHaveSlash -and $topSet.Count -eq 1) { @($topSet)[0] + '/' } else { '' }

    foreach ($rule in @($InstallRules)) {
        $target = Resolve-BrowseInstallTarget ([string]$rule.To) $State
        if ($null -eq $target -or -not $target.RootDir) {
            return @{ Ok = $false; Items = @(); Error = "Target folder for '$($rule.To)' is not available." }
        }
        $fromNorm = ([string]$rule.From).Trim().Replace('\', '/').TrimStart('/')
        $rx = ConvertTo-GlobRegex $fromNorm
        $prefix = Get-GlobStaticPrefix $fromNorm

        $matches = New-Object System.Collections.Generic.List[object]
        foreach ($ef in $ExtractedFiles) {
            if ($rx.IsMatch($ef)) {
                $matches.Add(@{ SrcRel = $ef; MatchRel = $ef })
            }
        }
        if ($matches.Count -eq 0 -and $wrapper) {
            foreach ($ef in $ExtractedFiles) {
                if ($ef.StartsWith($wrapper, [StringComparison]::OrdinalIgnoreCase)) {
                    $sub = $ef.Substring($wrapper.Length)
                    if ($rx.IsMatch($sub)) {
                        $matches.Add(@{ SrcRel = $ef; MatchRel = $sub })
                    }
                }
            }
        }

        foreach ($hit in $matches) {
            $leaf = [IO.Path]::GetFileName($hit.MatchRel)
            if ($leaf -match $BrowseModsBlockedExt) { continue }
            if ($leaf -ieq 'xinput1_4.dll') { continue }
            if (-not $IsViseBundle -and $leaf -ieq 'vise_core.dll') { continue }

            $relInside = $hit.MatchRel
            if ($prefix -and $relInside.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
                $relInside = $relInside.Substring($prefix.Length)
            } elseif (-not $fromNorm.Contains('*') -and -not $fromNorm.Contains('?')) {
                $relInside = $leaf
            }
            $relInside = $relInside.TrimStart('/').Replace('/', '\')
            if (-not $relInside) { $relInside = $leaf }

            $destRel = if ($target.SubPrefix) { "$($target.SubPrefix)\$relInside" } else { $relInside }
            # VISE.md: vise-mnk.asi comes switched off in Native because Native has its own keyboard/mouse.
            if ($IsViseBundle -and $destRel -ieq 'plugins\vise-mnk.asi') {
                $destRel = 'plugins\vise-mnk.asi.off'
            }

            $rootFull = [IO.Path]::GetFullPath($target.RootDir).TrimEnd('\') + '\'
            $destFull = [IO.Path]::GetFullPath((Join-Path $target.RootDir $destRel))
            if (-not $destFull.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)) {
                return @{ Ok = $false; Items = @(); Error = "Refused install path outside target folder: $destRel" }
            }
            if ($seenDest.Add($destFull)) {
                $plan.Add([pscustomobject]@{
                    SrcFull  = (Join-Path $UnpackDir ($hit.SrcRel.Replace('/', '\')))
                    RootKind = $target.RootKind
                    RootDir  = $target.RootDir
                    RelPath  = $destRel
                    DestFull = $destFull
                })
            }
        }
    }

    if ($plan.Count -eq 0) {
        return @{ Ok = $false; Items = @(); Error = 'No installable files matched the mod''s install list.' }
    }
    return @{ Ok = $true; Items = $plan.ToArray(); Error = '' }
}

function Move-BrowseExistingToReplaced([string]$ExistingFile, [string]$RootDir, [string]$RelPath, [string]$DateStamp) {
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    $repRoot = Join-Path $RootDir "replaced-$DateStamp"
    $dest = Join-Path $repRoot $RelPath
    if ([IO.File]::Exists($dest)) {
        $dir = [IO.Path]::GetDirectoryName($dest)
        $stem = [IO.Path]::GetFileNameWithoutExtension($dest)
        $ext = [IO.Path]::GetExtension($dest)
        for ($i = 2; $i -lt 10000; $i++) {
            $cand = Join-Path $dir "$stem ($i)$ext"
            if (-not [IO.File]::Exists($cand)) { $dest = $cand; break }
        }
    }
    $parent = [IO.Path]::GetDirectoryName($dest)
    if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
    [IO.File]::Move($ExistingFile, $dest)
    return $dest
}

# ---- INI Edits With Backup --------------------------------------------------------------------------------------

function Set-ModIniEntries {
    param(
        $IniRules,
        $State,
        [string]$DateStamp = ''
    )
    if (-not $IniRules -or @($IniRules).Count -eq 0) { return @{ Ok = $true; Changed = @(); Backups = @(); Error = '' } }
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    $changed = New-Object System.Collections.Generic.List[string]
    $backups = New-Object System.Collections.Generic.List[string]
    $backedUp = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

    foreach ($rule in @($IniRules)) {
        $relNorm = ([string]$rule.File).Trim().Replace('\', '/')
        $rootDir = ''; $subRel = ''
        if ($relNorm -match '(?i)^vise/(.+)$') {
            $rootDir = $State.Vise; $subRel = $Matches[1].Replace('/', '\')
        } elseif ($relNorm -match '(?i)^mods/(.+)$') {
            $rootDir = $State.Folder; $subRel = $Matches[1].Replace('/', '\')
        } else {
            return @{ Ok = $false; Changed = @(); Backups = @(); Error = "INI path not allowed: $relNorm" }
        }
        if (-not $rootDir) { return @{ Ok = $false; Changed = @(); Backups = @(); Error = "Target folder missing for $relNorm." } }
        if ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $rootDir)) {
            return @{ Ok = $false; Changed = @(); Backups = @(); Error = "Target folder is a link: $rootDir" }
        }
        $rootFull = [IO.Path]::GetFullPath($rootDir).TrimEnd('\') + '\'
        $iniPath = [IO.Path]::GetFullPath((Join-Path $rootDir $subRel))
        if (-not $iniPath.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)) {
            return @{ Ok = $false; Changed = @(); Backups = @(); Error = "INI path escapes target folder: $relNorm" }
        }
        $section = [string]$rule.Section
        $key = [string]$rule.Key
        $wantVal = [string]$rule.Value
        $atLeast = [bool]$rule.AtLeast

        $utf8 = New-Object Text.UTF8Encoding($false)
        $lines = New-Object System.Collections.Generic.List[string]
        $eol = "`r`n"
        $exists = [IO.File]::Exists($iniPath)
        if ($exists) {
            $rawText = [IO.File]::ReadAllText($iniPath, $utf8)
            if ($rawText.IndexOf("`r`n") -lt 0 -and $rawText.IndexOf("`n") -ge 0) { $eol = "`n" }
            foreach ($l in ($rawText -split "`r?`n")) { $lines.Add($l) }
            if ($lines.Count -gt 0 -and $lines[$lines.Count - 1] -eq '' -and $rawText.EndsWith("`n")) {
                $lines.RemoveAt($lines.Count - 1)
            }
        }

        $curSec = ''
        $secStart = -1
        $secEnd = -1
        $keyIdx = -1
        $curVal = ''
        for ($i = 0; $i -lt $lines.Count; $i++) {
            $t = $lines[$i].Trim()
            if ($t -match '^\[([^\]]+)\]$') {
                if ($secStart -ge 0 -and $secEnd -lt 0) { $secEnd = $i }
                $curSec = $Matches[1].Trim()
                if ($section -and $curSec -ieq $section -and $secStart -lt 0) { $secStart = $i }
                continue
            }
            $inRightSec = (-not $section -and -not $curSec) -or ($section -and $curSec -ieq $section)
            if ($inRightSec -and $t -notmatch '^[;#]' -and $t -match '^([A-Za-z0-9_.-]+)\s*=\s*(.*)$') {
                if ($Matches[1] -ieq $key) {
                    $keyIdx = $i
                    $curVal = $Matches[2].Trim()
                    break
                }
            }
        }
        if ($secStart -ge 0 -and $secEnd -lt 0) { $secEnd = $lines.Count }

        $skipUpdate = $false
        if ($keyIdx -ge 0 -and $atLeast) {
            $curNum = [double]0; $wantNum = [double]0
            $inv = [Globalization.CultureInfo]::InvariantCulture
            if ([double]::TryParse($curVal, [Globalization.NumberStyles]::Float, $inv, [ref]$curNum) -and
                [double]::TryParse($wantVal, [Globalization.NumberStyles]::Float, $inv, [ref]$wantNum) -and
                $curNum -ge $wantNum) {
                $skipUpdate = $true
            }
        } elseif ($keyIdx -ge 0 -and $curVal -ceq $wantVal) {
            $skipUpdate = $true
        }
        if ($skipUpdate) { continue }

        if ($exists -and $backedUp.Add($iniPath)) {
            $bak = "$iniPath.backup-$DateStamp"
            if ([IO.File]::Exists($bak)) {
                for ($n = 2; $n -lt 1000; $n++) {
                    $cand = "$iniPath.backup-$DateStamp-$n"
                    if (-not [IO.File]::Exists($cand)) { $bak = $cand; break }
                }
            }
            [IO.File]::Copy($iniPath, $bak, $false)
            $backups.Add($bak)
        }

        if ($keyIdx -ge 0) {
            $lines[$keyIdx] = "$key = $wantVal"
        } elseif ($secStart -ge 0) {
            $lines.Insert($secEnd, "$key = $wantVal")
        } else {
            if ($lines.Count -gt 0 -and $lines[$lines.Count - 1].Trim() -ne '') { $lines.Add('') }
            if ($section) { $lines.Add("[$section]") }
            $lines.Add("$key = $wantVal")
        }

        $parent = [IO.Path]::GetDirectoryName($iniPath)
        if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
        $newContent = ($lines.ToArray() -join $eol) + $eol
        $tmp = "$iniPath.$PID.tmp"
        try {
            [IO.File]::WriteAllText($tmp, $newContent, $utf8)
            if ([IO.File]::Exists($iniPath)) { [IO.File]::Replace($tmp, $iniPath, [NullString]::Value) } else { [IO.File]::Move($tmp, $iniPath) }
        } finally {
            if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
        }
        $changed.Add($iniPath)
    }
    return @{ Ok = $true; Changed = $changed.ToArray(); Backups = $backups.ToArray(); Error = '' }
}

# ---- Installed Manifest (id, tag, files, hashes) ----------------------------------------------------------------

function Get-BrowseManifestPath($State) {
    if (-not $State -or -not $State.Folder) { return '' }
    return (Join-Path $State.Folder $BrowseModsManifestName)
}

function Read-InstalledBrowseMods($State) {
    $out = @{ Version = 1; Installed = @{} }
    $path = Get-BrowseManifestPath $State
    if (-not $path -or -not [IO.File]::Exists($path)) { return $out }
    try {
        $obj = [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8) | ConvertFrom-Json -ErrorAction Stop
        if ($obj -and $obj.PSObject.Properties['installed'] -and $null -ne $obj.installed) {
            foreach ($p in $obj.installed.PSObject.Properties) {
                $rec = $p.Value
                if (-not $rec) { continue }
                $files = @()
                if ($rec.PSObject.Properties['files'] -and $null -ne $rec.files) {
                    foreach ($f in @($rec.files)) {
                        if ($f) {
                            $files += @{
                                root   = [string]$f.root
                                rel    = [string]$f.rel
                                sha256 = [string]$f.sha256
                            }
                        }
                    }
                }
                $out.Installed[[string]$p.Name] = @{
                    id          = [string]$p.Name
                    tag         = if ($rec.PSObject.Properties['tag']) { [string]$rec.tag } else { '' }
                    installedAt = if ($rec.PSObject.Properties['installedAt']) { [string]$rec.installedAt } else { '' }
                    files       = $files
                }
            }
        }
    } catch { }
    return $out
}

function Write-InstalledBrowseMods($State, [hashtable]$Manifest) {
    $path = Get-BrowseManifestPath $State
    if (-not $path) { throw 'Mods folder is not set.' }
    $dir = [IO.Path]::GetDirectoryName($path)
    if ($dir) { [void][IO.Directory]::CreateDirectory($dir) }
    $payload = [ordered]@{ version = 1; installed = $Manifest.Installed }
    $json = $payload | ConvertTo-Json -Depth 6
    $utf8 = New-Object Text.UTF8Encoding($false)
    $tmp = "$path.$PID.tmp"
    try {
        [IO.File]::WriteAllText($tmp, $json, $utf8)
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($tmp, $path, [NullString]::Value) } else { [IO.File]::Move($tmp, $path) }
    } finally {
        if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
    }
}

function Resolve-ManifestFilePath($FileRec, $State) {
    $root = if ($FileRec.root -eq 'vise') { $State.Vise } else { $State.Folder }
    if (-not $root) { return '' }
    $rel = ([string]$FileRec.rel).Replace('/', '\').TrimStart('\')
    if (-not (Test-CatalogRelPath $rel)) { return '' }
    $rootFull = [IO.Path]::GetFullPath($root).TrimEnd('\') + '\'
    $full = [IO.Path]::GetFullPath((Join-Path $root $rel))
    if (-not $full.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)) { return '' }
    return $full
}

# ---- Favourites (persisted across restarts, refreshes, updates and removal; never modifies mod files) -----------

function Get-ModFavouritesPath($Place) {
    if ($Place -and -not $Place.Trouble -and $Place.Data) {
        return (Join-Path $Place.Data 'mods-favourites.json')
    }
    return ''
}

function Read-ModFavourites($Place) {
    $set = @{}
    $path = Get-ModFavouritesPath $Place
    if (-not $path -or -not [IO.File]::Exists($path)) { return $set }
    try {
        $obj = [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8) | ConvertFrom-Json -ErrorAction Stop
        if ($obj -and $obj.PSObject.Properties['ids'] -and $null -ne $obj.ids) {
            foreach ($id in @($obj.ids)) {
                $k = "$id".Trim().ToLowerInvariant()
                if ($k) { $set[$k] = $true }
            }
        }
    } catch { }
    return $set
}

function Write-ModFavourites($Place, [hashtable]$Favs) {
    $path = Get-ModFavouritesPath $Place
    if (-not $path) { return }
    $dir = [IO.Path]::GetDirectoryName($path)
    if ($dir) { [void][IO.Directory]::CreateDirectory($dir) }
    $ids = @($Favs.Keys | Sort-Object)
    $payload = [ordered]@{ version = 1; ids = $ids }
    $json = $payload | ConvertTo-Json -Depth 3
    $utf8 = New-Object Text.UTF8Encoding($false)
    $tmp = "$path.$PID.tmp"
    try {
        [IO.File]::WriteAllText($tmp, $json, $utf8)
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($tmp, $path, [NullString]::Value) } else { [IO.File]::Move($tmp, $path) }
    } finally {
        if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
    }
}

function Toggle-ModFavourite($Place, [string]$Key) {
    $k = "$Key".Trim().ToLowerInvariant()
    if (-not $k) { return $false }
    $favs = Read-ModFavourites $Place
    $nowFav = $false
    if ($favs.ContainsKey($k)) { $favs.Remove($k); $nowFav = $false }
    else { $favs[$k] = $true; $nowFav = $true }
    Write-ModFavourites $Place $favs
    return $nowFav
}

# ---- Enable / Disable Mechanism (matches Native F1 > Mods: .off in place + .packs\<id>.off stash) ---------------

function Test-ModFileUsesOffSuffix([hashtable]$FileRec) {
    $rel = ([string]$FileRec.rel).Replace('/', '\').TrimStart('\')
    if ($FileRec.root -eq 'mods') {
        return ($rel -match '(?i)^[^\\]+\.(?:dll|asi)$')
    }
    if ($FileRec.root -eq 'vise') {
        return ($rel -match '(?i)^(?:plugins\\[^\\]+\.asi|scripts\\[^\\]+\.luau)$')
    }
    return $false
}

function Get-ModOffFilePath([string]$ModId, [hashtable]$FileRec, $State) {
    $live = Resolve-ManifestFilePath $FileRec $State
    if (-not $live) { return '' }
    if (Test-ModFileUsesOffSuffix $FileRec) {
        return "$live.off"
    }
    $root = if ($FileRec.root -eq 'vise') { $State.Vise } else { $State.Folder }
    if (-not $root) { return '' }
    $rel = ([string]$FileRec.rel).Replace('/', '\').TrimStart('\')
    return (Join-Path (Join-Path $root ".packs\$ModId.off") $rel)
}

function Remove-EmptyParentDirs([string]$FilePath, [string]$StopAtRoot) {
    try {
        $stop = [IO.Path]::GetFullPath($StopAtRoot).TrimEnd('\')
        $cur = [IO.Path]::GetDirectoryName($FilePath)
        while ($cur -and $cur.Length -gt $stop.Length -and $cur.StartsWith($stop, [StringComparison]::OrdinalIgnoreCase)) {
            if (@([IO.Directory]::GetFileSystemEntries($cur)).Count -gt 0) { break }
            [IO.Directory]::Delete($cur)
            $cur = [IO.Path]::GetDirectoryName($cur)
        }
    } catch { }
}

function Get-BrowseFileKey($FileRec) { return "$($FileRec.root)|$(([string]$FileRec.rel).Replace('/', '\').TrimStart('\'))".ToLowerInvariant() }

# The files other installed mods have in common with this one: key -> @(@{ Id; Sha256 }), with what each of them brought there.
function Get-BrowseSharedFiles([string]$ModId, [hashtable]$Manifest) {
    $shared = @{}
    if (-not $Manifest -or -not $Manifest.Installed.ContainsKey($ModId)) { return $shared }
    $mine = @{}
    foreach ($f in @($Manifest.Installed[$ModId].files)) { $mine[(Get-BrowseFileKey $f)] = $true }
    foreach ($id in @($Manifest.Installed.Keys)) {
        if ($id -ieq $ModId) { continue }
        foreach ($f in @($Manifest.Installed[$id].files)) {
            $k = Get-BrowseFileKey $f
            if ($mine.ContainsKey($k)) { $shared[$k] = @(@($shared[$k]) + @{ Id = $id; Sha256 = ([string]$f.sha256).ToLowerInvariant() } | Where-Object { $_ }) }
        }
    }
    return $shared
}

function Test-BrowseFileLoads($FileRec) {
    return [bool]((Test-ModFileUsesOffSuffix $FileRec) -or ([string]$FileRec.rel -match '(?i)^(?:packages|mods)\\'))
}

# Whether a mod has a file that loads and is its own. (Where not, what it shares is the mod itself.)
function Test-BrowseHasOwnLoader($Rec, [hashtable]$Shared) {
    foreach ($f in @($Rec.files)) { if ((Test-BrowseFileLoads $f) -and -not $Shared.ContainsKey((Get-BrowseFileKey $f))) { return $true } }
    return $false
}

# What one of these mods had there before another put its own in that place (replaced-<date>), or ''.
function Find-BrowseReplacedCopy([string]$RootDir, [string]$RelPath, [string[]]$Hashes) {
    try {
        foreach ($d in @([IO.Directory]::GetDirectories($RootDir, 'replaced-*'))) {
            $dir = [IO.Path]::GetDirectoryName((Join-Path $d $RelPath))
            if (-not [IO.Directory]::Exists($dir)) { continue }
            $stem = [IO.Path]::GetFileNameWithoutExtension($RelPath); $end = [IO.Path]::GetExtension($RelPath)
            foreach ($c in @([IO.Directory]::GetFiles($dir))) {
                $leaf = [IO.Path]::GetFileName($c)
                if ($leaf.StartsWith($stem, [StringComparison]::OrdinalIgnoreCase) -and $leaf.EndsWith($end, [StringComparison]::OrdinalIgnoreCase) -and (Get-FileSha256Hex $c) -in $Hashes) { return $c }
            }
        }
    } catch { }
    return ''
}

function Get-BrowseModInstallStatus([string]$ModId, [string]$CatalogTag, [hashtable]$Manifest, $State) {
    $res = @{ Installed = $false; Enabled = $false; Tag = ''; HasUpdate = $false; ChangedByYou = $false; ChangedFiles = @(); MissingFiles = @() }
    if (-not $Manifest -or -not $Manifest.Installed -or -not $Manifest.Installed.ContainsKey($ModId)) { return $res }
    $rec = $Manifest.Installed[$ModId]
    $res.Installed = $true
    $res.Tag = [string]$rec.tag
    $res.HasUpdate = [bool]($CatalogTag -and $rec.tag -and ($CatalogTag -cne $rec.tag))
    $changed = New-Object System.Collections.Generic.List[string]
    $missing = New-Object System.Collections.Generic.List[string]
    $liveLoadable = 0; $offLoadable = 0
    $liveAny = 0; $offAny = 0
    $shared = Get-BrowseSharedFiles $ModId $Manifest
    $ownLoader = Test-BrowseHasOwnLoader $rec $shared
    foreach ($f in @($rec.files)) {
        $full = Resolve-ManifestFilePath $f $State
        if (-not $full) { continue }
        $others = @($shared[(Get-BrowseFileKey $f)] | Where-Object { $_ })
        $isLoadable = (Test-BrowseFileLoads $f) -and -not ($ownLoader -and $others.Count)
        $offPath = Get-ModOffFilePath $ModId $f $State
        $hasLive = [IO.File]::Exists($full)
        $hasOff = ($offPath -and [IO.File]::Exists($offPath))
        if ($hasLive) { $liveAny++; if ($isLoadable) { $liveLoadable++ } }
        elseif ($hasOff) { $offAny++; if ($isLoadable) { $offLoadable++ } }
        $onDisk = if ($hasLive) { $full } elseif ($hasOff) { $offPath } else { '' }
        if (-not $onDisk) {
            $missing.Add([string]$f.rel)
            continue
        }
        try {
            $curHash = Get-FileSha256Hex $onDisk
            if ($f.sha256 -and ($curHash -cne ([string]$f.sha256).ToLowerInvariant()) -and $curHash -notin @($others | ForEach-Object { $_.Sha256 })) {
                $changed.Add([string]$f.rel)
            }
        } catch {
            $changed.Add([string]$f.rel)
        }
    }
    # Disk truth: loadable files (.dll/.asi/.luau/packages/textures) decide state so F1 > Mods and launcher always match.
    $res.Enabled = if ($liveLoadable -gt 0 -or $offLoadable -gt 0) { $liveLoadable -gt 0 } elseif ($liveAny -gt 0 -or $offAny -gt 0) { $liveAny -gt 0 } else { $true }
    $res.ChangedFiles = $changed.ToArray()
    $res.MissingFiles = $missing.ToArray()
    $res.ChangedByYou = ($changed.Count -gt 0)
    return $res
}

# Switches a Browse-installed mod (or Replay Editor) on or off using Native's exact mechanisms:
# - .dll/.asi/.luau in mods\, VISE\plugins\, VISE\scripts\: rename <file> <-> <file>.off in place.
# - VISE packages / VISE mods / other files: move to/from <root>\.packs\<id>.off\<rel>.
# Never overwrites a clashing file; rolls back on partial failure.
function Set-BrowseModEnabled([string]$ModId, [bool]$Enable, $State) {
    $manifest = Read-InstalledBrowseMods $State
    if (-not $manifest.Installed.ContainsKey($ModId)) {
        return @{ Ok = $false; Clash = $false; Error = "Mod '$ModId' is not installed." }
    }
    $rec = $manifest.Installed[$ModId]
    $hasLoadable = @($rec.files | Where-Object { (Test-ModFileUsesOffSuffix $_) -or ([string]$_.rel -match '(?i)^(?:packages|mods)\\') }).Count -gt 0
    $moves = New-Object System.Collections.Generic.List[hashtable]
    $shared = Get-BrowseSharedFiles $ModId $manifest
    $ownLoader = Test-BrowseHasOwnLoader $rec $shared
    $others = @($shared.Values | ForEach-Object { $_ } | ForEach-Object { $_.Id } | Select-Object -Unique)
    $othersOn = @($others | Where-Object { (Get-BrowseModInstallStatus $_ '' $manifest $State).Enabled })
    foreach ($f in @($rec.files)) {
        # For mods with a loadable binary (e.g. ReplayEditor.dll + lang/*.lang), switching the binary with .off
        # matches F1 > Mods directly and leaves companion lang/data files untouched in place.
        if ($hasLoadable -and -not (Test-ModFileUsesOffSuffix $f) -and ([string]$f.rel -notmatch '(?i)^(?:packages|mods)\\')) { continue }
        $live = Resolve-ManifestFilePath $f $State
        $off = Get-ModOffFilePath $ModId $f $State
        if (-not $live -or -not $off) { continue }
        # (What another mod needs, too, stays while that one is on, and is there already when this one comes back.)
        $sharers = @($shared[(Get-BrowseFileKey $f)] | Where-Object { $_ } | ForEach-Object { $_.Id })
        if ($ownLoader -and $sharers.Count) {
            if ($Enable -and [IO.File]::Exists($live)) { continue }
            if (-not $Enable -and @($sharers | Where-Object { $_ -in $othersOn }).Count) { continue }
        }
        $rootDir = if ($f.root -eq 'vise') { $State.Vise } else { $State.Folder }
        if ($Enable) {
            if ([IO.File]::Exists($off)) {
                if ([IO.File]::Exists($live)) {
                    return @{ Ok = $false; Clash = $true; ClashFile = [string]$f.rel; Error = "A file named '$($f.rel)' already exists." }
                }
                $moves.Add(@{ From = $off; To = $live; PruneRoot = (Join-Path $rootDir '.packs') })
            }
        } else {
            if ([IO.File]::Exists($live)) {
                if ([IO.File]::Exists($off)) {
                    return @{ Ok = $false; Clash = $true; ClashFile = [string]$f.rel; Error = "An off copy of '$($f.rel)' already exists." }
                }
                $moves.Add(@{ From = $live; To = $off; PruneRoot = $rootDir })
            }
        }
    }
    $done = New-Object System.Collections.Generic.List[hashtable]
    try {
        foreach ($mv in $moves) {
            $parent = [IO.Path]::GetDirectoryName($mv.To)
            if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
            [IO.File]::Move($mv.From, $mv.To)
            $done.Add($mv)
            Remove-EmptyParentDirs $mv.From $mv.PruneRoot
        }
        return @{ Ok = $true; Clash = $false; Enabled = $Enable; Moved = $done.Count; Error = '' }
    } catch {
        $errMsg = $_.Exception.Message
        for ($i = $done.Count - 1; $i -ge 0; $i--) {
            try {
                $p = [IO.Path]::GetDirectoryName($done[$i].From)
                if ($p) { [void][IO.Directory]::CreateDirectory($p) }
                [IO.File]::Move($done[$i].To, $done[$i].From)
            } catch { }
        }
        return @{ Ok = $false; Clash = $false; Error = $errMsg }
    }
}

# Returns the waiting-on-switch reason key for an installed mod if its engine switch is off, or '' if active.
function Get-BrowseModWaitKey($Mod, $State) {
    if (-not $State) { return '' }
    $needsVise = ($Mod.Needs -contains 'vise') -or (@($Mod.Install | Where-Object { $_.To -like 'vise*' }).Count -gt 0)
    $needsPlain = ($Mod.Source.Type -eq 'builtin' -and $Mod.Source.Key -eq 'replay-editor') -or (@($Mod.Install | Where-Object { $_.To -eq 'mods' }).Count -gt 0)
    if ($State.Off) { return 'waits_mods' }
    if ($needsVise) {
        if (-not $State.ViseThere) { return 'waits_vise_missing' }
        if (-not $State.ViseOn) { return 'waits_vise' }
    }
    if ($needsPlain -and -not $State.Plain) { return 'waits_mods' }
    return ''
}

# ---- Install, Update & Remove Orchestration ---------------------------------------------------------------------

function Install-BrowseMod {
    param(
        [Parameter(Mandatory)]$Mod,
        [Parameter(Mandatory)]$State,
        [Parameter(Mandatory)][string]$StagingBaseDir,
        [string]$ApiBaseUrl = 'https://api.github.com',
        [string]$WebBaseUrl = 'https://github.com',
        [string[]]$TestHosts = @(),
        [string]$DateStamp = '',
        [scriptblock]$OnProgress = $null
    )
    $fail = { param([string]$Why, [switch]$HashBad, [switch]$Offline) return @{ Ok = $false; Error = $Why; HashMismatch = [bool]$HashBad; Offline = [bool]$Offline; InstalledFiles = @(); ReplacedFiles = @(); IniChanged = @() } }
    if ($Mod.Source.Type -ne 'github') { return (& $fail 'This mod cannot be installed automatically.') }
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    $isVise = ($Mod.Id -ieq 'vise')

    foreach ($r in $State.Folder, $State.Vise) {
        if ($r -and (Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $r)) {
            return (& $fail "Target folder is a link and cannot be used: $r")
        }
    }

    $stageDir = Join-Path $StagingBaseDir ("mod-$($Mod.Id)-$PID-$([guid]::NewGuid().ToString('N').Substring(0, 6))")
    $zipPath = Join-Path $stageDir 'download.zip'
    $unpackDir = Join-Path $stageDir 'unpacked'
    try {
        [void][IO.Directory]::CreateDirectory($stageDir)
        if ($null -ne $OnProgress) { try { & $OnProgress 'resolve' 5 (Get-BrowseModsText 'downloading' @($Mod.Name)) } catch { } }
        $asset = Resolve-ModGithubAssetUrl -Source $Mod.Source -ApiBaseUrl $ApiBaseUrl -WebBaseUrl $WebBaseUrl -TestHosts $TestHosts
        if (-not $asset.Ok) { return (& $fail $asset.Error -Offline:([bool]$asset.Offline)) }

        $dl = Invoke-BrowseHttpFetch -Url $asset.Url -OutPath $zipPath -AllowedHosts $BrowseModsGithubHosts -TestHosts $TestHosts -MaxBytes $Mod.Source.Size -TimeoutMs 60000 -Accept 'application/octet-stream' -OnProgress {
            param($done, $tot)
            if ($null -ne $OnProgress) {
                $pct = if ($tot -gt 0) { [int][Math]::Min(70, 10 + (60.0 * $done / $tot)) } else { 35 }
                try { & $OnProgress 'download' $pct (Get-BrowseModsText 'downloading' @($Mod.Name)) } catch { }
            }
        }
        if (-not $dl.Ok) {
            if ($dl.TooLarge) { return (& $fail (Get-BrowseModsText 'hash_mismatch') -HashBad) }
            return (& $fail $dl.Error -Offline:([bool]$dl.Offline))
        }

        if ($null -ne $OnProgress) { try { & $OnProgress 'verify' 75 (Get-BrowseModsText 'verifying') } catch { } }
        $chk = Test-ModArchiveDigest $zipPath ([int64]$Mod.Source.Size) ([string]$Mod.Source.Sha256)
        if (-not $chk.Ok) { return (& $fail (Get-BrowseModsText 'hash_mismatch') -HashBad) }

        if ($null -ne $OnProgress) { try { & $OnProgress 'unpack' 82 (Get-BrowseModsText 'unpacking' @($Mod.Name)) } catch { } }
        $ext = if ([string]$asset.FileName -match '(?i)^[^\\/:*?"<>|]+\.(?:asi|dll|luau|dgtex)$') {
            # (Such a release is the mod itself, not a zip.)
            [void][IO.Directory]::CreateDirectory($unpackDir)
            [IO.File]::Copy($zipPath, (Join-Path $unpackDir $asset.FileName))
            @{ Ok = $true; Files = @([string]$asset.FileName); Error = '' }
        } else { Expand-ModArchiveSafely -ZipPath $zipPath -UnpackDir $unpackDir }
        if (-not $ext.Ok) { return (& $fail $ext.Error) }

        $plan = Get-BrowseInstallPlan -UnpackDir $unpackDir -ExtractedFiles $ext.Files -InstallRules $Mod.Install -State $State -IsViseBundle:$isVise
        if (-not $plan.Ok) { return (& $fail $plan.Error) }

        # If updating an existing install of this mod, remember whether it was switched off, and move away
        # old files (live, .off, or stashed) that are no longer in the new plan (preserving edits in replaced-<date>).
        $manifest = Read-InstalledBrowseMods $State
        $wasOff = $false
        $replaced = New-Object System.Collections.Generic.List[string]
        if ($manifest.Installed.ContainsKey($Mod.Id)) {
            $prevSt = Get-BrowseModInstallStatus $Mod.Id '' $manifest $State
            $wasOff = ($prevSt.Installed -and -not $prevSt.Enabled)
            $oldRec = $manifest.Installed[$Mod.Id]
            $newDestSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
            foreach ($p in $plan.Items) { [void]$newDestSet.Add($p.DestFull) }
            $sharedOld = Get-BrowseSharedFiles $Mod.Id $manifest
            foreach ($of in @($oldRec.files)) {
                if ($sharedOld.ContainsKey((Get-BrowseFileKey $of))) { continue }
                $oldFull = Resolve-ManifestFilePath $of $State
                $oldOff = Get-ModOffFilePath $Mod.Id $of $State
                $oldRoot = if ($of.root -eq 'vise') { $State.Vise } else { $State.Folder }
                if ($oldFull -and [IO.File]::Exists($oldFull) -and -not $newDestSet.Contains($oldFull)) {
                    $replaced.Add((Move-BrowseExistingToReplaced $oldFull $oldRoot ([string]$of.rel) $DateStamp))
                }
                if ($oldOff -and [IO.File]::Exists($oldOff) -and (-not $wasOff -or -not $newDestSet.Contains($oldFull))) {
                    $replaced.Add((Move-BrowseExistingToReplaced $oldOff $oldRoot ([string]$of.rel) $DateStamp))
                    Remove-EmptyParentDirs $oldOff (Join-Path $oldRoot '.packs')
                }
            }
        }

        $tracked = New-Object System.Collections.Generic.List[hashtable]
        $installedPaths = New-Object System.Collections.Generic.List[string]
        foreach ($item in $plan.Items) {
            $fileRec = @{ root = $item.RootKind; rel = $item.RelPath }
            $writePath = if ($wasOff) { Get-ModOffFilePath $Mod.Id $fileRec $State } else { $item.DestFull }
            $parent = [IO.Path]::GetDirectoryName($writePath)
            if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
            if ([IO.File]::Exists($writePath)) {
                $replaced.Add((Move-BrowseExistingToReplaced $writePath $item.RootDir $item.RelPath $DateStamp))
            }
            $tmp = "$writePath.$PID.new"
            try {
                [IO.File]::Copy($item.SrcFull, $tmp, $true)
                [IO.File]::Move($tmp, $writePath)
            } finally {
                if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
            }
            $fHash = Get-FileSha256Hex $writePath
            $tracked.Add(@{ root = $item.RootKind; rel = $item.RelPath; sha256 = $fHash })
            $installedPaths.Add($writePath)
        }

        $iniRes = Set-ModIniEntries -IniRules $Mod.Ini -State $State -DateStamp $DateStamp
        if (-not $iniRes.Ok) { return (& $fail $iniRes.Error) }

        $manifest.Installed[$Mod.Id] = @{
            id          = [string]$Mod.Id
            tag         = [string]$Mod.Source.Tag
            installedAt = ([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ', [Globalization.CultureInfo]::InvariantCulture))
            files       = $tracked.ToArray()
        }
        Write-InstalledBrowseMods $State $manifest
        if ($null -ne $OnProgress) { try { & $OnProgress 'done' 100 (Get-BrowseModsText 'installed_ok' @($Mod.Name, $Mod.Source.Tag)) } catch { } }
        return @{
            Ok             = $true
            Error          = ''
            HashMismatch   = $false
            Offline        = $false
            InstalledFiles = $installedPaths.ToArray()
            ReplacedFiles  = $replaced.ToArray()
            IniChanged     = $iniRes.Changed
            IniBackups     = $iniRes.Backups
        }
    } catch {
        return (& $fail $_.Exception.Message)
    } finally {
        if ([IO.Directory]::Exists($stageDir)) { try { [IO.Directory]::Delete($stageDir, $true) } catch { } }
    }
}

# Removes ONLY the files tracked for $ModId (moves them safely to removed-<date>), leaving all other files untouched.
function Remove-BrowseMod {
    param(
        [Parameter(Mandatory)][string]$ModId,
        [Parameter(Mandatory)]$State,
        [string]$DateStamp = ''
    )
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    $manifest = Read-InstalledBrowseMods $State
    if (-not $manifest.Installed.ContainsKey($ModId)) {
        return @{ Ok = $false; Moved = @(); Date = $DateStamp; Error = "Mod '$ModId' is not tracked as installed." }
    }
    $rec = $manifest.Installed[$ModId]
    $moved = New-Object System.Collections.Generic.List[string]
    $shared = Get-BrowseSharedFiles $ModId $manifest
    foreach ($f in @($rec.files)) {
        $full = Resolve-ManifestFilePath $f $State
        if (-not $full) { continue }
        $offPath = Get-ModOffFilePath $ModId $f $State
        $rootDir = if ($f.root -eq 'vise') { $State.Vise } else { $State.Folder }
        $cands = @($full)
        if ($offPath -and $offPath -ine $full) { $cands += $offPath }
        foreach ($cand in $cands) {
            if (-not [IO.File]::Exists($cand)) { continue }
            # Another installed mod needs this file, too: it stays, or that mod's own version comes back in its place.
            $back = ''
            $theirs = @($shared[(Get-BrowseFileKey $f)] | Where-Object { $_ } | ForEach-Object { $_.Sha256 })
            if ($theirs.Count) {
                if ((Get-FileSha256Hex $cand) -in $theirs) { continue }
                $back = Find-BrowseReplacedCopy $rootDir ([string]$f.rel) $theirs
                if (-not $back) { continue }
            }
            $remRoot = Join-Path $rootDir "removed-$DateStamp"
            $rel = if ($cand.EndsWith('.off') -and -not ([string]$f.rel).EndsWith('.off')) { "$($f.rel).off" } else { [string]$f.rel }
            $dest = Join-Path $remRoot $rel
            if ([IO.File]::Exists($dest)) {
                $d = [IO.Path]::GetDirectoryName($dest)
                $s = [IO.Path]::GetFileNameWithoutExtension($dest)
                $e = [IO.Path]::GetExtension($dest)
                for ($i = 2; $i -lt 10000; $i++) {
                    $c2 = Join-Path $d "$s ($i)$e"
                    if (-not [IO.File]::Exists($c2)) { $dest = $c2; break }
                }
            }
            $parent = [IO.Path]::GetDirectoryName($dest)
            if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
            [IO.File]::Move($cand, $dest)
            $moved.Add($dest)
            if ($back) { [IO.File]::Move($back, $cand) } else { Remove-EmptyParentDirs $cand $rootDir }
        }
    }
    $manifest.Installed.Remove($ModId)
    Write-InstalledBrowseMods $State $manifest
    return @{ Ok = $true; Moved = $moved.ToArray(); Date = $DateStamp; Error = '' }
}

# ---- Built-in Entry Check (replay-editor) -----------------------------------------------------------------------

# ---- Built-in Native Replay Editor (replay-editor\ beside launcher -> Native mods\) -----------------------------
# Plain Native mod: mods\ReplayEditor.dll + mods\ReplayEditor\lang\*.lang (+ optional mods\ReplayEditor\ffmpeg).
# Separate from Classic camera-suite\; never touches XIAOHU_CAMERA_SUITE or %LOCALAPPDATA%\ReplayEditor.

function Get-BuiltinReplayEditorPackage([string]$Repo) {
    $dir = if ($Repo) { Join-Path $Repo 'replay-editor' } else { '' }
    $out = @{ State = 'missing'; Dir = $dir; DllPath = ''; LangDir = ''; Version = ''; DllBytes = [int64]0; DllSha256 = ''; LangFiles = @(); Error = '' }
    if (-not $dir -or -not [IO.Directory]::Exists($dir)) {
        # A release without the folder: the editor is not out yet, nothing is broken.
        $out.State = 'soon'
        $out.Error = Get-BrowseModsText 'btn_coming_soon'
        return $out
    }
    $dll = Join-Path $dir 'ReplayEditor.dll'
    $infoPath = Join-Path $dir 'editor.txt'
    if (-not [IO.File]::Exists($dll) -or -not [IO.File]::Exists($infoPath)) {
        $out.Error = Get-BrowseModsText 'replay_missing'
        return $out
    }
    $out.DllPath = $dll
    $out.State = 'damaged'
    $info = @{}
    try {
        foreach ($line in [IO.File]::ReadAllLines($infoPath, [Text.Encoding]::UTF8)) {
            if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.*?)\s*$') { $info[$Matches[1]] = $Matches[2] }
        }
    } catch {
        $out.Error = Get-BrowseModsText 'replay_damaged'
        return $out
    }
    $ver = "$($info['version'])".Trim()
    $wantBytesRaw = "$($info['dll_bytes'])".Trim()
    $wantSha = "$($info['dll_sha256'])".Trim().ToLowerInvariant()
    [int64]$wantBytes = 0
    if (-not $ver -or -not [int64]::TryParse($wantBytesRaw, [ref]$wantBytes) -or $wantBytes -le 0 -or $wantSha -cnotmatch '^[0-9a-f]{64}$') {
        $out.Error = Get-BrowseModsText 'replay_damaged'
        return $out
    }
    try {
        $fi = New-Object IO.FileInfo($dll)
        if ($fi.Length -ne $wantBytes) {
            $out.Error = Get-BrowseModsText 'replay_damaged'
            return $out
        }
        $gotSha = Get-FileSha256Hex $dll
        if ($gotSha -cne $wantSha) {
            $out.Error = Get-BrowseModsText 'replay_damaged'
            return $out
        }
    } catch {
        $out.Error = Get-BrowseModsText 'replay_damaged'
        return $out
    }
    $langDir = Join-Path $dir 'ReplayEditor\lang'
    $langs = @()
    if ([IO.Directory]::Exists($langDir)) {
        $langs = @([IO.Directory]::GetFiles($langDir, '*.lang') | Sort-Object)
    }
    $out.State = 'ready'
    $out.LangDir = $langDir
    $out.Version = $ver
    $out.DllBytes = $wantBytes
    $out.DllSha256 = $wantSha
    $out.LangFiles = $langs
    return $out
}

function Test-BuiltinReplayEditorFfmpeg($State) {
    if (-not $State -or -not $State.Folder) { return $false }
    $ffDir = Join-Path $State.Folder 'ReplayEditor\ffmpeg'
    if (-not [IO.Directory]::Exists($ffDir)) { return $false }
    foreach ($f in $BrowseModsReplayFfmpegFiles) {
        if (-not [IO.File]::Exists((Join-Path $ffDir $f))) { return $false }
    }
    return $true
}

function Get-BuiltinReplayEditorStatus([string]$Repo, $State, [hashtable]$Manifest) {
    $pkg = Get-BuiltinReplayEditorPackage $Repo
    $st = Get-BrowseModInstallStatus 'replay-editor' $pkg.Version $Manifest $State
    $dllLive = [bool]($State -and $State.Folder -and [IO.File]::Exists((Join-Path $State.Folder 'ReplayEditor.dll')))
    $dllOff = [bool]($State -and $State.Folder -and [IO.File]::Exists((Join-Path $State.Folder 'ReplayEditor.dll.off')))
    $installed = $st.Installed -or $dllLive -or $dllOff
    $enabled = if ($dllLive) { $true } elseif ($dllOff) { $false } else { $st.Enabled }
    $hasUpdate = [bool]($installed -and $pkg.State -eq 'ready' -and $pkg.Version -and ($st.Tag -cne $pkg.Version))
    return @{
        Package          = $pkg
        Installed        = $installed
        Enabled          = $enabled
        InstalledVersion = $st.Tag
        ShippedVersion   = $pkg.Version
        HasUpdate        = $hasUpdate
        HasFfmpeg        = (Test-BuiltinReplayEditorFfmpeg $State)
        ChangedByYou     = $st.ChangedByYou
        ChangedFiles     = $st.ChangedFiles
    }
}

function Install-BuiltinReplayEditor {
    param(
        [Parameter(Mandatory)][string]$Repo,
        [Parameter(Mandatory)]$State,
        [string]$DateStamp = ''
    )
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    $pkg = Get-BuiltinReplayEditorPackage $Repo
    if ($pkg.State -ne 'ready') {
        return @{ Ok = $false; State = $pkg.State; Version = ''; ReplacedFiles = @(); Error = $pkg.Error }
    }
    if (-not $State -or -not $State.Folder) {
        return @{ Ok = $false; State = 'error'; Version = ''; ReplacedFiles = @(); Error = 'Native mods folder is not set.' }
    }
    if ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $State.Folder)) {
        return @{ Ok = $false; State = 'error'; Version = ''; ReplacedFiles = @(); Error = "Target folder is a link: $($State.Folder)" }
    }

    $manifest = Read-InstalledBrowseMods $State
    $wasOff = ([IO.File]::Exists((Join-Path $State.Folder 'ReplayEditor.dll.off')) -and -not [IO.File]::Exists((Join-Path $State.Folder 'ReplayEditor.dll')))
    $replaced = New-Object System.Collections.Generic.List[string]
    $tracked = New-Object System.Collections.Generic.List[hashtable]

    # Build destination plan: mods\ReplayEditor.dll + mods\ReplayEditor\lang\*.lang
    $jobs = New-Object System.Collections.Generic.List[hashtable]
    $jobs.Add(@{ Src = $pkg.DllPath; Rel = 'ReplayEditor.dll'; Dest = (Join-Path $State.Folder 'ReplayEditor.dll'); IsDll = $true })
    foreach ($lf in @($pkg.LangFiles)) {
        $leaf = [IO.Path]::GetFileName($lf)
        $rel = "ReplayEditor\lang\$leaf"
        $jobs.Add(@{ Src = $lf; Rel = $rel; Dest = (Join-Path $State.Folder $rel); IsDll = $false })
    }

    # On update, move away obsolete previously-tracked lang files that no longer ship.
    if ($manifest.Installed.ContainsKey('replay-editor')) {
        $newDestSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
        foreach ($j in $jobs) { [void]$newDestSet.Add([IO.Path]::GetFullPath($j.Dest)) }
        foreach ($of in @($manifest.Installed['replay-editor'].files)) {
            $oldFull = Resolve-ManifestFilePath $of $State
            if ($oldFull -and [IO.File]::Exists($oldFull) -and -not $newDestSet.Contains([IO.Path]::GetFullPath($oldFull))) {
                $replaced.Add((Move-BrowseExistingToReplaced $oldFull $State.Folder ([string]$of.rel) $DateStamp))
            }
        }
    }

    foreach ($j in $jobs) {
        $writePath = if ($wasOff -and $j.IsDll) { "$($j.Dest).off" } else { $j.Dest }
        $parent = [IO.Path]::GetDirectoryName($writePath)
        if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
        if ([IO.File]::Exists($writePath)) {
            $replaced.Add((Move-BrowseExistingToReplaced $writePath $State.Folder $j.Rel $DateStamp))
        }
        $tmp = "$writePath.$PID.new"
        try {
            [IO.File]::Copy($j.Src, $tmp, $true)
            [IO.File]::Move($tmp, $writePath)
        } finally {
            if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
        }
        $tracked.Add(@{ root = 'mods'; rel = $j.Rel; sha256 = (Get-FileSha256Hex $writePath) })
    }

    $manifest.Installed['replay-editor'] = @{
        id          = 'replay-editor'
        tag         = $pkg.Version
        installedAt = ([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ', [Globalization.CultureInfo]::InvariantCulture))
        files       = $tracked.ToArray()
    }
    Write-InstalledBrowseMods $State $manifest
    return @{ Ok = $true; State = 'ready'; Version = $pkg.Version; Enabled = (-not $wasOff); ReplacedFiles = $replaced.ToArray(); Error = '' }
}

# Removes ReplayEditor.dll, ReplayEditor\lang, and ReplayEditor\ffmpeg from Native's mods folder.
# NEVER touches clips, projects, videos (%LOCALAPPDATA%\ReplayEditor), or Classic camera-suite\.
function Remove-BuiltinReplayEditor {
    param(
        [Parameter(Mandatory)]$State,
        [string]$DateStamp = ''
    )
    if (-not $DateStamp) { $DateStamp = (Get-Date).ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
    if (-not $State -or -not $State.Folder) { return @{ Ok = $false; Error = 'Native mods folder is not set.' } }

    $manifest = Read-InstalledBrowseMods $State
    $moved = New-Object System.Collections.Generic.List[string]
    $moveOne = {
        param([string]$Rel)
        foreach ($candRel in $Rel, "$Rel.off") {
            $full = Join-Path $State.Folder $candRel
            if (-not [IO.File]::Exists($full)) { continue }
            $remRoot = Join-Path $State.Folder "removed-$DateStamp"
            $dest = Join-Path $remRoot $candRel
            if ([IO.File]::Exists($dest)) {
                $d = [IO.Path]::GetDirectoryName($dest); $s = [IO.Path]::GetFileNameWithoutExtension($dest); $e = [IO.Path]::GetExtension($dest)
                for ($i = 2; $i -lt 10000; $i++) { $c = Join-Path $d "$s ($i)$e"; if (-not [IO.File]::Exists($c)) { $dest = $c; break } }
            }
            $p = [IO.Path]::GetDirectoryName($dest); if ($p) { [void][IO.Directory]::CreateDirectory($p) }
            [IO.File]::Move($full, $dest)
            $moved.Add($dest)
        }
    }

    & $moveOne 'ReplayEditor.dll'
    if ($manifest.Installed.ContainsKey('replay-editor')) {
        foreach ($f in @($manifest.Installed['replay-editor'].files)) {
            if ([string]$f.rel -ine 'ReplayEditor.dll') { & $moveOne ([string]$f.rel) }
        }
        $manifest.Installed.Remove('replay-editor')
        Write-InstalledBrowseMods $State $manifest
    }
    $langDir = Join-Path $State.Folder 'ReplayEditor\lang'
    if ([IO.Directory]::Exists($langDir)) {
        foreach ($lf in @([IO.Directory]::GetFiles($langDir, '*.lang'))) {
            & $moveOne ("ReplayEditor\lang\" + [IO.Path]::GetFileName($lf))
        }
        try { if (@([IO.Directory]::GetFileSystemEntries($langDir)).Count -eq 0) { [IO.Directory]::Delete($langDir) } } catch { }
    }
    $ffDir = Join-Path $State.Folder 'ReplayEditor\ffmpeg'
    if ([IO.Directory]::Exists($ffDir)) {
        if ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $ffDir)) {
            return @{ Ok = $false; Error = "FFmpeg folder is a link: $ffDir" }
        }
        try { [IO.Directory]::Delete($ffDir, $true) } catch { return @{ Ok = $false; Error = "Could not remove FFmpeg folder: $($_.Exception.Message)" } }
    }
    $reDir = Join-Path $State.Folder 'ReplayEditor'
    if ([IO.Directory]::Exists($reDir)) {
        try { if (@([IO.Directory]::GetFileSystemEntries($reDir)).Count -eq 0) { [IO.Directory]::Delete($reDir) } } catch { }
    }
    return @{ Ok = $true; Moved = $moved.ToArray(); Error = '' }
}

function Invoke-BuiltinReplayEditorFfmpeg {
    param(
        [Parameter(Mandatory)][string]$ScriptsDir,
        [Parameter(Mandatory)]$State,
        [scriptblock]$Runner = $null
    )
    $dest = Join-Path $State.Folder 'ReplayEditor\ffmpeg'
    if ($null -ne $Runner) {
        try {
            $r = & $Runner $dest
            if ($r -is [hashtable]) { return $r }
            return @{ Ok = [bool]$r; Dest = $dest; Error = $(if ($r) { '' } else { 'FFmpeg fetch failed.' }) }
        } catch {
            return @{ Ok = $false; Dest = $dest; Error = $_.Exception.Message }
        }
    }
    $ffScript = Join-Path $ScriptsDir 'get-ffmpeg.ps1'
    if (-not [IO.File]::Exists($ffScript)) {
        return @{ Ok = $false; Dest = $dest; Error = 'scripts\get-ffmpeg.ps1 not found.' }
    }
    try {
        & $ffScript -To $dest
        $ok = Test-BuiltinReplayEditorFfmpeg $State
        return @{ Ok = $ok; Dest = $dest; Error = $(if ($ok) { '' } else { 'FFmpeg files are incomplete.' }) }
    } catch {
        return @{ Ok = $false; Dest = $dest; Error = $_.Exception.Message }
    }
}

function Test-BuiltinModAvailable([string]$Key, [string]$Repo) {
    if ($Key -ceq 'replay-editor') {
        $pkg = Get-BuiltinReplayEditorPackage $Repo
        return ($pkg.State -eq 'ready')
    }
    return $false
}

# ---- Save Backup Before First Install (Uses Existing Backup-GameSaves / New-StartBackup) ------------------------

function Invoke-BrowseModsSaveBackup([string]$ScriptsDir, $Place) {
    if (-not $Place -or $Place.Trouble -or -not $Place.Data) {
        return @{ Ok = $false; Skipped = $true; Folder = ''; Error = 'Native data folder is not ready.' }
    }
    $fgScript = Join-Path $ScriptsDir 'play-gta6-framegen.ps1'
    if (-not [IO.File]::Exists($fgScript)) {
        return @{ Ok = $false; Skipped = $true; Folder = ''; Error = 'Backup script not found.' }
    }
    $backupRoot = Join-Path $Place.Home 'save-backups-native'
    try {
        $res = & {
            param([string]$ScriptPath, [string]$DataDir, [string]$RootDir)
            . $ScriptPath
            if (-not (Test-AnyToBackUp $DataDir)) {
                return @{ Ok = $true; NoSaves = $true; Folder = ''; Error = '' }
            }
            [void][IO.Directory]::CreateDirectory($RootDir)
            $r = New-StartBackup -DataDir $DataDir -Root $RootDir -Suffix 'before-mod'
            if ($r.Skipped) {
                return @{ Ok = $false; NoSaves = $false; Folder = ''; Error = [string]$r.Skipped }
            }
            return @{ Ok = $true; NoSaves = $false; Folder = [string]$r.Folder; Files = [int]$r.Files; Error = '' }
        } $fgScript $Place.Data $backupRoot
        return $res
    } catch {
        return @{ Ok = $false; NoSaves = $false; Folder = ''; Error = $_.Exception.Message }
    }
}

# ---- Wrong-Place Mods Detection (beside target\release\victory.exe) ---------------------------------------------

function Find-WrongPlaceMods([string]$Repo, $State) {
    $out = @{ Items = @(); Skipped = @() }
    if (-not $Repo -or -not $State) { return $out }
    $relDir = Join-Path $Repo 'target\release'
    if (-not [IO.Directory]::Exists($relDir)) { return $out }
    if ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $relDir)) { return $out }

    $items = New-Object System.Collections.Generic.List[object]
    $skipped = New-Object System.Collections.Generic.List[object]
    $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

    $addCandidate = {
        param([string]$Src, [string]$Dest, [string]$Label)
        if (-not [IO.File]::Exists($Src)) { return }
        if ([IO.File]::Exists($Dest) -or [IO.File]::Exists("$Dest.off")) { return }
        if ($seen.Add($Dest)) {
            $items.Add([pscustomobject]@{ Src = $Src; Dest = $Dest; Label = $Label })
        }
    }

    # 1. target\release\mods\*.dll, *.asi (and textures\*.dgtex)
    $relMods = Join-Path $relDir 'mods'
    if ([IO.Directory]::Exists($relMods) -and -not ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $relMods))) {
        foreach ($f in @([IO.Directory]::GetFiles($relMods))) {
            $leaf = [IO.Path]::GetFileName($f)
            if ($leaf -notmatch '(?i)\.(?:dll|asi)$') { continue }
            $kind = if (Get-Command Get-NativeModKind -ErrorAction SilentlyContinue) { Get-NativeModKind $f } else { @{ Kind = 'plain'; Why = '' } }
            if ($kind.Why) {
                $skipped.Add(@{ Name = $leaf; Why = $kind.Why })
                continue
            }
            if ($kind.Kind -eq 'plugin' -and $State.Vise) {
                $asiName = $leaf -replace '(?i)\.dll$', '.asi'
                & $addCandidate $f (Join-Path $State.Vise "plugins\$asiName") $leaf
            } else {
                & $addCandidate $f (Join-Path $State.Folder $leaf) $leaf
            }
        }
        $relTex = Join-Path $relMods 'textures'
        if ([IO.Directory]::Exists($relTex)) {
            foreach ($tf in @([IO.Directory]::GetFiles($relTex, '*.dgtex', [IO.SearchOption]::AllDirectories))) {
                $sub = $tf.Substring($relTex.Length).TrimStart('\')
                & $addCandidate $tf (Join-Path $State.Folder "textures\$sub") "textures\$sub"
            }
        }
    }

    # 2. Top-level .asi directly beside target\release\victory.exe
    foreach ($f in @([IO.Directory]::GetFiles($relDir, '*.asi'))) {
        $leaf = [IO.Path]::GetFileName($f)
        $kind = if (Get-Command Get-NativeModKind -ErrorAction SilentlyContinue) { Get-NativeModKind $f } else { @{ Kind = 'plain'; Why = '' } }
        if ($kind.Why) {
            $skipped.Add(@{ Name = $leaf; Why = $kind.Why })
            continue
        }
        if ($kind.Kind -eq 'plugin' -and $State.Vise) {
            & $addCandidate $f (Join-Path $State.Vise "plugins\$leaf") $leaf
        } else {
            & $addCandidate $f (Join-Path $State.Folder $leaf) $leaf
        }
    }

    # 3. target\release\VISE\... (excluding xinput1_4.dll, renaming vise-mnk.asi -> .off)
    $relVise = Join-Path $relDir 'VISE'
    if ($State.Vise -and [IO.Directory]::Exists($relVise) -and -not ((Get-Command Test-NativeModLink -ErrorAction SilentlyContinue) -and (Test-NativeModLink $relVise))) {
        foreach ($vf in @([IO.Directory]::GetFiles($relVise, '*', [IO.SearchOption]::AllDirectories))) {
            $leaf = [IO.Path]::GetFileName($vf)
            if ($leaf -ieq 'xinput1_4.dll' -or $leaf -match $BrowseModsBlockedExt) { continue }
            $sub = $vf.Substring($relVise.Length).TrimStart('\')
            if ($sub -ieq 'plugins\vise-mnk.asi') { $sub = 'plugins\vise-mnk.asi.off' }
            & $addCandidate $vf (Join-Path $State.Vise $sub) "VISE\$sub"
        }
    }

    $out.Items = $items.ToArray()
    $out.Skipped = $skipped.ToArray()
    return $out
}

function Copy-WrongPlaceModsToNative($Found, $State) {
    $copied = New-Object System.Collections.Generic.List[string]
    $failed = New-Object System.Collections.Generic.List[string]
    foreach ($it in @($Found.Items)) {
        try {
            if ([IO.File]::Exists($it.Dest)) { continue }
            $parent = [IO.Path]::GetDirectoryName($it.Dest)
            if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
            $tmp = "$($it.Dest).$PID.new"
            try {
                [IO.File]::Copy($it.Src, $tmp, $true)
                [IO.File]::Move($tmp, $it.Dest)
            } finally {
                if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
            }
            # Copy companion settings file for .dll/.asi if beside source and not already in destination
            $leaf = [IO.Path]::GetFileName($it.Src)
            if ($leaf -match '(?i)\.(?:dll|asi)$') {
                $srcDir = [IO.Path]::GetDirectoryName($it.Src)
                $stem = [IO.Path]::GetFileNameWithoutExtension($leaf)
                foreach ($ext in 'ini', 'json', 'toml', 'cfg', 'xml', 'txt') {
                    $sf = Join-Path $srcDir "$stem.$ext"
                    $df = Join-Path $parent "$stem.$ext"
                    if ([IO.File]::Exists($sf) -and -not [IO.File]::Exists($df)) {
                        try { [IO.File]::Copy($sf, $df, $false) } catch { }
                    }
                }
            }
            $copied.Add($it.Label)
        } catch {
            $failed.Add("$($it.Label): $($_.Exception.Message)")
        }
    }
    return @{ Ok = ($failed.Count -eq 0); Copied = $copied.ToArray(); Failed = $failed.ToArray() }
}
