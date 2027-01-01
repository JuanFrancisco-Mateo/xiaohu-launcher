# Browse mods for Xiaohu Native: catalogue loading and refresh, search/filter/sort, verified downloads from GitHub and from the
# Forgejo/Gitea sites named here, safe zip unpacking, VISE & INI helpers, installed-mod tracking, wrong-place mod migration, and image caching.
# Dot-sourced by launcher-gui.ps1 (after launch-checks.ps1 and launcher-native.ps1); defines functions and constants
# only, nothing runs on load. ASCII only, Windows PowerShell 5.1 and PowerShell 7. Tested by scripts\tests\mods-browse.ps1 and mods-large.ps1.

$BrowseModsCatalogUrl = 'https://raw.githubusercontent.com/larpxiaohu/xiaohu-launcher/main/scripts/mods-catalog.json'
$BrowseModsApprovedOriginPrefix = 'https://raw.githubusercontent.com/larpxiaohu/xiaohu-launcher/'
$BrowseModsReplayFfmpegFiles = @('ffmpeg.exe', 'avcodec-63.dll', 'avdevice-63.dll', 'avfilter-12.dll', 'avformat-63.dll', 'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll')
$BrowseModsCatalogMaxBytes = [int64]2MB
$BrowseModsDownloadMaxBytes = [int64]512MB
$BrowseModsZipMaxFiles = 500
$BrowseModsZipMaxBytes = [int64]512MB
# What a mod may be that we approved ourselves ("approved" in the list from our own address; no other list can say it): KZIOX Real is
# a zip of about 862 MB that unpacks to about 1.1 GB. Every other mod keeps the three limits above.
$BrowseModsApprovedDownloadMaxBytes = [int64]2GB
$BrowseModsApprovedZipMaxFiles = 5000
$BrowseModsApprovedZipMaxBytes = [int64]3GB
# The free room a drive has to keep after a download and what it unpacks to (for a small mod: as much again as the mod needs).
$BrowseModsRoomReserveBytes = [int64]256MB
# A download that broke off is kept from this size on and goes on from there at the next try; a smaller one begins again.
$BrowseModsKeepPartBytes = [int64]32MB
# How long a download may bring no byte at all before its connection counts as broken. While bytes come there is no limit.
$BrowseModsStallMs = 60000
# The pause before a broken download is taken up again.
$BrowseModsRetryPauseMs = 1500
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
# The Forgejo and Gitea sites a mod may be fetched from with one click (source "forge"), in small letters. This list is the only place
# that names them: a host the catalogue says is looked up here and never used for itself, and an entry with another host is shown as the
# link it carries, or left out. A site is asked on its own host alone, by https.
$BrowseModsForgeHosts = @('git.gtahub.st')
# Where a site of that list keeps the files of its releases, when that is not its own host: a download of that site may be sent on to
# these, and to nothing else. (git.gtahub.st answers every release file with a redirect to lucia.st; seen 31 Dec 2026.) No list can
# name such a host: it is no site that is asked, only a place the bytes come from, and size and SHA-256 are checked whoever sent them.
$BrowseModsForgeFileHosts = @{ 'git.gtahub.st' = @('lucia.st') }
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
    downloading_mb   = 'Downloading {0}: {1} of {2} MB'
    btn_cancel       = 'Cancel'
    cancelled        = 'Cancelled. Nothing was installed.'
    no_room          = 'Not enough free space on drive {0}: {1} MB needed, {2} MB free. Nothing was installed.'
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

# One release a mod is fetched from with one click, as the catalogue says it: { type, repo, tag, asset, sha256, size }, with type "github",
# or "forge" and the "host" of a Forgejo or Gitea site. Returns @{ Ok; Error; Skip; Source }. Skip: nothing is wrong with the list, but this
# launcher does not fetch that release - a type it does not know yet, a host that is not in $BrowseModsForgeHosts, or (with $Lenient, for a
# release that stands inside a link) a download above $MaxBytes. Anything else that is wrong is an error, as it always was.
function ConvertFrom-ModsCatalogRelease($Raw, [string]$Id, [int64]$MaxBytes, [bool]$Lenient = $false) {
    $skip = @{ Ok = $true; Error = ''; Skip = $true; Source = $null }
    $bad = { param([string]$Why) return @{ Ok = $false; Error = $Why; Skip = $false; Source = $null } }
    if ($null -eq $Raw -or $Raw -is [string] -or $Raw -is [ValueType] -or $Raw -is [array]) { return $skip }
    $kind = if ($Raw.PSObject.Properties['type']) { "$($Raw.type)".Trim().ToLowerInvariant() } else { '' }
    if ($kind -cnotin 'github', 'forge') { return $skip }
    $site = ''
    if ($kind -ceq 'forge') {
        $site = if ($Raw.PSObject.Properties['host']) { "$($Raw.host)".Trim().ToLowerInvariant() } else { '' }
        if ($site.Length -gt 253 -or $site -cnotmatch '^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$') { return (& $bad "Invalid forge host '$site' for '$Id'.") }
        if ($site -cnotin $BrowseModsForgeHosts) { return $skip }
    }
    $where = if ($kind -ceq 'forge') { 'forge' } else { 'GitHub' }
    $repoSlug = if ($Raw.PSObject.Properties['repo']) { "$($Raw.repo)".Trim() } else { '' }
    $assetRe = if ($Raw.PSObject.Properties['asset']) { "$($Raw.asset)".Trim() } else { '' }
    $tag = if ($Raw.PSObject.Properties['tag']) { "$($Raw.tag)".Trim() } else { '' }
    $sha = if ($Raw.PSObject.Properties['sha256']) { "$($Raw.sha256)".Trim().ToLowerInvariant() } else { '' }
    $sz = [int64]0
    if ($Raw.PSObject.Properties['size']) {
        try { $sz = [int64]$Raw.size } catch { return (& $bad "Invalid size for '$Id'.") }
    }
    if ($repoSlug -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' -or $repoSlug.Contains('..')) { return (& $bad "Invalid $where repo '$repoSlug' for '$Id'.") }
    if ($tag -cnotmatch '^[A-Za-z0-9._+-]{1,80}$' -or $tag.Contains('..')) { return (& $bad "Invalid $where tag '$tag' for '$Id'.") }
    if (-not $assetRe -or $assetRe.Length -gt 200) { return (& $bad "Invalid asset pattern for '$Id'.") }
    try { $null = [regex]::new($assetRe) } catch { return (& $bad "Invalid asset regex for '$Id'.") }
    if ($sha -cnotmatch '^[0-9a-f]{64}$') { return (& $bad "Invalid sha256 for '$Id'.") }
    if ($sz -le 0) { return (& $bad "Invalid size '$sz' for '$Id'.") }
    if ($sz -gt $MaxBytes) {
        if ($Lenient) { return $skip }
        return (& $bad "Invalid size '$sz' for '$Id'.")
    }
    # "unpacked": how many bytes the zip unpacks to, for the look at the free room before the download. A list may leave it out.
    $unpacked = [int64]0
    if ($Raw.PSObject.Properties['unpacked'] -and $null -ne $Raw.unpacked) {
        try { $unpacked = [int64]$Raw.unpacked } catch { return (& $bad "Invalid unpacked size for '$Id'.") }
        if ($unpacked -lt 0) { return (& $bad "Invalid unpacked size '$unpacked' for '$Id'.") }
    }
    $source = @{ Type = $kind; Repo = $repoSlug; Asset = $assetRe; Tag = $tag; Sha256 = $sha; Size = $sz; Unpacked = $unpacked }
    if ($site) { $source.Host = $site }
    return @{ Ok = $true; Error = ''; Skip = $false; Source = $source }
}

# Validates and normalizes a catalogue JSON string against the fixed schema.
# $AllowApproved: only the shipped catalogue or one fetched from our own GitHub URL may set approved=true.
# Returns @{ Ok; Error; Catalog; SkippedNoText; SkippedUnknown }. On any schema violation returns Ok=$false.
#
# The source of an entry is one of:
#   { "type": "builtin", "key": ... }                                 a mod that comes with the launcher
#   { "type": "link", "url": ... }                                    a page to open, nothing is fetched
#   { "type": "github", repo, tag, asset, sha256, size }              a release on GitHub, fetched with one click
#   { "type": "forge", host, repo, tag, asset, sha256, size }         the same on a Forgejo or Gitea site of $BrowseModsForgeHosts
#   { "type": "link", "url": ..., "oneclick": { "type": "forge" or "github", ... } }
# The last form is the one to write for everything launcher 4.2.4 cannot take: 4.2.4 and older give up the WHOLE list for a type they
# do not know (and for a download above 512 MB), but read such an entry as the plain link it also is. Launchers from 4.2.5 on fetch the
# release in "oneclick" when they can, show the link when they cannot (unknown type, unknown host, too large), and leave an entry whose
# own type they do not know out of the list (SkippedUnknown) instead of giving the list up.
# A release may be up to 512 MB; one of an entry with "approved": true in the list from our own address up to 2 GB
# ($BrowseModsApprovedDownloadMaxBytes). "unpacked" beside "size" says how many bytes its zip unpacks to.
function ConvertFrom-ModsCatalog([string]$JsonText, [bool]$AllowApproved = $true) {
    $fail = { param([string]$Why) return @{ Ok = $false; Error = $Why; Catalog = $null; SkippedNoText = 0; SkippedUnknown = 0 } }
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
    $skippedUnknown = 0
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
        # Only what the list from our own address approved may be larger than 512 MB.
        $approved = [bool]($AllowApproved -and $m.PSObject.Properties['approved'] -and $m.approved)
        $maxDownload = if ($approved) { $BrowseModsApprovedDownloadMaxBytes } else { $BrowseModsDownloadMaxBytes }
        if (-not $srcType) { return (& $fail "Missing source type for '$id'.") }
        if ($srcType -eq 'link') {
            $url = if ($srcRaw.PSObject.Properties['url']) { "$($srcRaw.url)".Trim() } else { '' }
            if (-not (Test-SafeHttpsUrl $url)) { return (& $fail "Invalid link URL for '$id'.") }
            $source = @{ Type = 'link'; Url = $url }
            # The release this launcher may fetch in its place. One it cannot fetch leaves the link as it is.
            if ($srcRaw.PSObject.Properties['oneclick'] -and $null -ne $srcRaw.oneclick) {
                $rel = ConvertFrom-ModsCatalogRelease $srcRaw.oneclick $id $maxDownload $true
                if (-not $rel.Ok) { return (& $fail $rel.Error) }
                if (-not $rel.Skip) { $source = $rel.Source; $source.Url = $url }
            }
        } elseif ($srcType -eq 'builtin') {
            $key = if ($srcRaw.PSObject.Properties['key']) { "$($srcRaw.key)".Trim().ToLowerInvariant() } else { '' }
            if ($key -cnotmatch '^[a-z0-9][a-z0-9_-]{0,63}$') { return (& $fail "Invalid builtin key '$key' for '$id'.") }
            $source = @{ Type = 'builtin'; Key = $key }
        } else {
            $rel = ConvertFrom-ModsCatalogRelease $srcRaw $id $maxDownload $false
            if (-not $rel.Ok) { return (& $fail $rel.Error) }
            # A type, or a site, that a newer list knows and this launcher does not: the entry is left out, the rest of the list stays.
            if ($rel.Skip) { $skippedUnknown++; continue }
            $source = $rel.Source
        }
        $oneClickRelease = $source.Type -in 'github', 'forge'
        if ($oneClickRelease) { $tagText = [string]$source.Tag; $sizeVal = [int64]$source.Size }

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
        if ($oneClickRelease -and $install.Count -eq 0) { return (& $fail "$(if ($source.Type -eq 'forge') { 'Forge' } else { 'GitHub' }) mod '$id' has no install rules.") }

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
            OneClick      = ($oneClickRelease -or ($srcType -eq 'builtin' -and $source.Key -eq 'replay-editor'))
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
        SkippedUnknown = $skippedUnknown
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
        [scriptblock]$OnProgress = $null,
        [int64]$ResumeFrom = 0,           # $OutPath holds that many bytes already: ask for the rest (Range) and append it
        [switch]$KeepPartial,             # a download that breaks off leaves what it has in $OutPath
        [scriptblock]$ShouldStop = $null  # asked now and then; $true ends the download (Cancelled)
    )
    # $TimeoutMs is the time without an answer, and then without a single byte. A download that keeps coming has no limit.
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
        if ($ResumeFrom -gt 0) { $req.AddRange([int64]$ResumeFrom) }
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
            # The rest of a file: only when the server says it begins where ours ends. A server without ranges sends the whole file (200),
            # and that is taken from its first byte.
            $from = [int64]0
            if ($code -eq 206) {
                $said = [regex]::Match([string]$resp.Headers['Content-Range'], '^\s*bytes\s+(\d+)-(\d+)/(\d+|\*)\s*$')
                if ($ResumeFrom -le 0 -or -not $OutPath -or -not $said.Success -or [int64]$said.Groups[1].Value -ne $ResumeFrom -or -not [IO.File]::Exists($OutPath) -or (New-Object IO.FileInfo($OutPath)).Length -ne $ResumeFrom) {
                    return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; RangeBad = $true; Error = 'The server sent another part of the file than the one asked for.' }
                }
                $from = $ResumeFrom
            }
            $total = [int64]$resp.ContentLength
            $whole = if ($total -gt 0) { $from + $total } else { [int64]0 }
            if ($whole -gt $MaxBytes) {
                return @{ Ok = $false; StatusCode = $code; Bytes = [int64]0; Text = ''; Offline = $false; TooLarge = $true; Error = "File is larger than the limit ($whole bytes)." }
            }
            $inStream = $resp.GetResponseStream()
            $outStream = $null
            $ms = $null
            try {
                if ($OutPath) {
                    $parent = Split-Path -Parent $OutPath
                    if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
                    $outStream = if ($from -gt 0) { New-Object IO.FileStream($OutPath, [IO.FileMode]::Append, [IO.FileAccess]::Write, [IO.FileShare]::Read) } else { [IO.File]::Create($OutPath) }
                } else {
                    $ms = New-Object IO.MemoryStream
                    $outStream = $ms
                }
                $buf = New-Object byte[] 65536
                $done = [int64]$from
                $lastTick = [Environment]::TickCount
                # What ends a download before its end: the file is closed, and kept only where the caller goes on from it.
                $endEarly = {
                    param([bool]$Keep)
                    # (Abort first: closing an answer that never ends would wait for its end.)
                    try { $req.Abort() } catch { }
                    if ($null -ne $outStream) { try { $outStream.Dispose() } catch { } }
                    if (-not $Keep -and $OutPath -and [IO.File]::Exists($OutPath)) { try { [IO.File]::Delete($OutPath) } catch { } }
                }
                while ($true) {
                    # One read waits $TimeoutMs at the most, whatever the host does; every byte that comes starts the wait anew.
                    $n = -1
                    try {
                        $reading = $inStream.ReadAsync($buf, 0, $buf.Length)
                        if ($reading.Wait($TimeoutMs)) { $n = [int]$reading.Result }
                    } catch { $n = -2 }
                    if ($n -lt 0) {
                        & $endEarly ([bool]$KeepPartial); $outStream = $null
                        $why = if ($n -eq -1) { "The server sent nothing for $([int]($TimeoutMs / 1000)) seconds ($done bytes received)." } else { "The connection broke off ($done bytes received)." }
                        return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $true; Broken = $true; Error = $why }
                    }
                    if ($n -eq 0) { break }
                    $done += $n
                    if ($done -gt $MaxBytes) {
                        & $endEarly $false; $outStream = $null
                        return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $false; TooLarge = $true; Error = "Download exceeded size limit ($MaxBytes bytes)." }
                    }
                    $outStream.Write($buf, 0, $n)
                    $nowTick = [Environment]::TickCount
                    if (($nowTick - $lastTick) -ge 120 -or $nowTick -lt $lastTick -or ($whole -gt 0 -and $done -ge $whole)) {
                        $lastTick = $nowTick
                        if ($null -ne $OnProgress) { try { & $OnProgress $done $whole } catch { } }
                        $stopNow = $false
                        if ($null -ne $ShouldStop) { try { $stopNow = [bool](& $ShouldStop) } catch { } }
                        if ($stopNow) {
                            & $endEarly ([bool]$KeepPartial); $outStream = $null
                            return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $false; Cancelled = $true; Error = 'Cancelled.' }
                        }
                    }
                }
                if ($whole -gt 0 -and $done -ne $whole) {
                    & $endEarly ([bool]$KeepPartial); $outStream = $null
                    return @{ Ok = $false; StatusCode = $code; Bytes = $done; Text = ''; Offline = $true; Broken = $true; Error = "Connection ended early ($done of $whole bytes)." }
                }
                $textOut = ''
                if (-not $OutPath -and $null -ne $ms) {
                    $textOut = [Text.Encoding]::UTF8.GetString($ms.ToArray())
                }
                return @{ Ok = $true; StatusCode = $code; Bytes = $done; Text = $textOut; Offline = $false; Resumed = ($from -gt 0); Error = '' }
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
    # Read as a stream: a file of any size, and never the whole of it in memory. A large one a megabyte at a time; a small one as it
    # always was (measured: a megabyte of buffer for each of the many small files makes them 2.5 to 7 times slower).
    $fs = if ((New-Object IO.FileInfo($Path)).Length -ge 8MB) {
        New-Object IO.FileStream($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read, 1048576, [IO.FileOptions]::SequentialScan)
    } else { [IO.File]::OpenRead($Path) }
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

# The file of a release on a Forgejo or Gitea site. The site is only asked for the names of the release's files; the address of the download is
# made here, from the site ($BaseUrl, which the caller makes from $BrowseModsForgeHosts), the project, the tag and the name - an address
# in the site's answer is never used. $AllowedHosts: the one host of that site, for the question and for whatever it is sent on to.
function Resolve-ModForgeAssetUrl {
    param(
        [Parameter(Mandatory)][hashtable]$Source,
        [Parameter(Mandatory)][string]$BaseUrl,
        [Parameter(Mandatory)][string[]]$AllowedHosts,
        [string[]]$TestHosts = @(),
        [int]$TimeoutMs = 15000
    )
    $repo = [string]$Source.Repo
    $tag = [string]$Source.Tag
    $assetRe = [string]$Source.Asset
    $base = $BaseUrl.TrimEnd('/')
    $none = @{ Ok = $false; Url = ''; FileName = ''; Offline = $false; Error = '' }
    # (Checked again here, as in the catalogue: both stand in the address.)
    if ($repo -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' -or $repo.Contains('..') -or $tag -cnotmatch '^[A-Za-z0-9._+-]{1,80}$' -or $tag.Contains('..')) {
        $none.Error = 'The project or the tag of this release is not a name.'
        return $none
    }
    $plainName = '^[A-Za-z0-9][A-Za-z0-9._+ ()-]{0,119}$'
    $res = Invoke-BrowseHttpFetch -Url "$base/api/v1/repos/$repo/releases/tags/$tag" -AllowedHosts $AllowedHosts -TestHosts $TestHosts -MaxBytes 1MB -TimeoutMs $TimeoutMs -Accept 'application/json'
    $name = ''
    $why = [string]$res.Error
    if ($res.Ok) {
        $listed = $false
        try {
            $rel = $res.Text | ConvertFrom-Json -ErrorAction Stop
            if ($null -ne $rel -and $rel -isnot [array] -and $rel.PSObject.Properties['assets']) {
                $listed = $true
                $rx = [regex]::new($assetRe, [Text.RegularExpressions.RegexOptions]::IgnoreCase)
                foreach ($a in @($rel.assets)) {
                    $aname = if ($a -and $a.PSObject.Properties['name']) { "$($a.name)" } else { '' }
                    if ($aname -cmatch $plainName -and -not $aname.Contains('..') -and -not $aname.EndsWith('.') -and $rx.IsMatch($aname)) { $name = $aname; break }
                }
            }
        } catch { $listed = $false }
        if ($listed -and -not $name) { $none.Error = "Release $tag of $repo has no file matching '$assetRe'."; return $none }
        if (-not $listed) { $why = 'Could not read the release data of the site.' }
    } elseif ($res.Offline -or $res.RefusedHost) {
        $none.Offline = [bool]$res.Offline; $none.Error = $why
        return $none
    }
    if (-not $name) {
        # The site does not answer that question (it wants a sign-in for it, or shows a page in its place): a pattern that is one plain file
        # name needs no answer.
        if ($assetRe -cmatch '^\^?((?:[A-Za-z0-9_-]|\\?\.)+)\$?$') { $name = $Matches[1].Replace('\.', '.') }
        if (-not $name -or $name -cnotmatch $plainName -or $name.Contains('..') -or $name.EndsWith('.')) { $none.Error = $why; return $none }
    }
    $url = "$base/$repo/releases/download/$tag/$([Uri]::EscapeDataString($name))"
    if (-not (Test-SafeHttpsUrl $url $AllowedHosts $TestHosts)) { $none.Error = "Blocked URL (host or protocol not allowed): $url"; return $none }
    return @{ Ok = $true; Url = $url; FileName = $name; Offline = $false; Error = '' }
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

# ---- Limits, Free Room & A Download That Goes On ---------------------------------------------------------------

# The limits of one mod: @{ Download; ZipFiles; ZipBytes }. The larger ones only for a mod the list from our own address approved.
function Get-BrowseModLimits($Mod) {
    if ($Mod -and $Mod.PSObject.Properties['Approved'] -and $Mod.Approved -eq $true) {
        return @{ Download = [int64]$BrowseModsApprovedDownloadMaxBytes; ZipFiles = [int]$BrowseModsApprovedZipMaxFiles; ZipBytes = [int64]$BrowseModsApprovedZipMaxBytes }
    }
    return @{ Download = [int64]$BrowseModsDownloadMaxBytes; ZipFiles = [int]$BrowseModsZipMaxFiles; ZipBytes = [int64]$BrowseModsZipMaxBytes }
}

# Whether the drives have room for a download and for what it unpacks to. $Stage: the folder both lie in until they are checked.
# $Targets: the folders the files are moved to after that - on the drive of $Stage that costs nothing more, on another one the unpacked
# bytes once more. Returns @{ Ok; Drive; Need; Free } with the first drive that is too full. A drive whose free room cannot be read
# (a network path) counts as roomy. $FreeOf: tests only, the free bytes of a drive's root.
function Test-BrowseModRoom {
    param([string]$Stage, [string[]]$Targets = @(), [int64]$DownloadBytes = 0, [int64]$UnpackedBytes = 0, [int64]$Reserve = $BrowseModsRoomReserveBytes, [scriptblock]$FreeOf = $null)
    $rootOf = { param([string]$Path) try { ([IO.Path]::GetPathRoot([IO.Path]::GetFullPath($Path))).ToUpperInvariant() } catch { '' } }
    $need = @{}
    $stageRoot = & $rootOf $Stage
    if ($stageRoot) { $need[$stageRoot] = [Math]::Max([int64]0, $DownloadBytes) + [Math]::Max([int64]0, $UnpackedBytes) }
    foreach ($t in @($Targets | Where-Object { $_ })) {
        $r = & $rootOf $t
        if ($r -and -not $need.ContainsKey($r)) { $need[$r] = [Math]::Max([int64]0, $UnpackedBytes) }
    }
    foreach ($r in @($need.Keys | Sort-Object)) {
        $free = [int64]-1
        try { $free = if ($null -ne $FreeOf) { [int64](& $FreeOf $r) } else { [int64](New-Object IO.DriveInfo($r)).AvailableFreeSpace } } catch { $free = [int64]-1 }
        if ($free -lt 0) { continue }
        # (The reserve is never more than the mod itself needs there: a small mod is not turned away from a drive with little room.)
        $want = [int64]$need[$r] + [Math]::Min([int64]$Reserve, [int64]$need[$r])
        if ($free -lt $want) { return @{ Ok = $false; Drive = $r.TrimEnd('\'); Need = $want; Free = $free } }
    }
    return @{ Ok = $true; Drive = ''; Need = [int64]0; Free = [int64]0 }
}

# Fetches a mod's file to $PartPath, and goes on where an earlier try stopped: what lies there already is continued with a Range request,
# and begun again from nothing where the server gives no ranges or the piece does not fit. A connection that breaks while the file comes
# is taken up again by itself - $Tries times in a row without one new byte, then it gives up and leaves the piece for the next try.
# Nothing of the file is held in memory but one buffer of 64 KB. Returns what Invoke-BrowseHttpFetch returns, with Resumed (the file
# was pieced together) and Cancelled.
function Invoke-BrowseModDownload {
    param(
        [Parameter(Mandatory)][string]$Url,
        [Parameter(Mandatory)][string]$PartPath,
        [Parameter(Mandatory)][int64]$Size,
        [string[]]$AllowedHosts = @(),
        [string[]]$TestHosts = @(),
        [int]$StallMs = $BrowseModsStallMs,
        [scriptblock]$OnProgress = $null,
        [scriptblock]$ShouldStop = $null,
        [int]$Tries = 4,
        [int]$PauseMs = $BrowseModsRetryPauseMs
    )
    $pieced = $false
    $moved = $false
    $idle = 0
    while ($true) {
        $have = [int64]0
        if ([IO.File]::Exists($PartPath)) { $have = (New-Object IO.FileInfo($PartPath)).Length }
        if ($have -gt $Size) { [IO.File]::Delete($PartPath); $have = [int64]0 }
        if ($have -gt 0) { $pieced = $true }
        if ($have -eq $Size) { return @{ Ok = $true; StatusCode = 0; Bytes = $have; Text = ''; Offline = $false; Resumed = $pieced; Cancelled = $false; Error = '' } }
        $r = Invoke-BrowseHttpFetch -Url $Url -OutPath $PartPath -ResumeFrom $have -KeepPartial -AllowedHosts $AllowedHosts -TestHosts $TestHosts -MaxBytes $Size -TimeoutMs $StallMs -Accept 'application/octet-stream' -OnProgress $OnProgress -ShouldStop $ShouldStop
        $r.Resumed = $pieced
        if ($r.Ok -or $r.Cancelled -or $r.TooLarge -or $r.RefusedHost) { return $r }
        if ($have -gt 0 -and ($r.StatusCode -eq 416 -or $r.RangeBad)) {
            # The piece that lies here is not a piece of what the server has now: once more, from the first byte.
            try { [IO.File]::Delete($PartPath) } catch { }
            continue
        }
        $now = [int64]0
        if ([IO.File]::Exists($PartPath)) { $now = (New-Object IO.FileInfo($PartPath)).Length }
        if ($now -gt $have) { $idle = 0; $moved = $true } else { $idle++ }
        # The server said no (404, 403, ...), or was never reached at all: that is said at once. Only a file that was coming is waited for.
        if (-not $r.Broken -and -not ($r.Offline -and $moved)) { return $r }
        if ($idle -ge $Tries) { return $r }
        for ($w = 0; $w -lt $PauseMs; $w += 100) {
            $stopNow = $false
            if ($null -ne $ShouldStop) { try { $stopNow = [bool](& $ShouldStop) } catch { } }
            if ($stopNow) { $r.Cancelled = $true; $r.Error = 'Cancelled.'; return $r }
            Start-Sleep -Milliseconds 100
        }
    }
}

# How many files a zip holds and how many bytes they unpack to, as its directory says. Nothing is unpacked.
function Get-ModArchiveTotals([string]$ZipPath) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $za = $null
    try {
        $za = [IO.Compression.ZipFile]::OpenRead($ZipPath)
        [int64]$bytes = 0
        $files = 0
        foreach ($entry in $za.Entries) {
            if ($entry.Name -eq '') { continue }
            $files++
            $bytes += [int64]$entry.Length
        }
        return @{ Ok = $true; Files = $files; Bytes = $bytes; Error = '' }
    } catch {
        return @{ Ok = $false; Files = 0; Bytes = [int64]0; Error = $_.Exception.Message }
    } finally {
        if ($null -ne $za) { $za.Dispose() }
    }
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
# Every file goes from the zip to the drive as a stream, 64 KB at a time, and its SHA-256 is reckoned on the way (Hashes: path -> hex),
# so that nobody has to read a large mod a second time. $OnProgress: bytes written, bytes in all. $ShouldStop: $true ends it (Cancelled).
function Expand-ModArchiveSafely {
    param(
        [Parameter(Mandatory)][string]$ZipPath,
        [Parameter(Mandatory)][string]$UnpackDir,
        [int]$MaxFiles = $BrowseModsZipMaxFiles,
        [int64]$MaxBytes = $BrowseModsZipMaxBytes,
        [scriptblock]$OnProgress = $null,
        [scriptblock]$ShouldStop = $null
    )
    if (-not [IO.File]::Exists($ZipPath)) { return @{ Ok = $false; Files = @(); Error = 'Archive file not found.' } }
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $stopped = $false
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
        $hashes = @{}
        $sha = [Security.Cryptography.SHA256]::Create()
        $lastTick = [Environment]::TickCount
        $stopped = $false
        try {
            foreach ($item in $entries) {
                $parent = [IO.Path]::GetDirectoryName($item.Dest)
                if ($parent) { [void][IO.Directory]::CreateDirectory($parent) }
                $sha.Initialize()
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
                            [void]$sha.TransformBlock($buf, 0, $n, $null, 0)
                            $nowTick = [Environment]::TickCount
                            if (($nowTick - $lastTick) -ge 150 -or $nowTick -lt $lastTick) {
                                $lastTick = $nowTick
                                if ($null -ne $OnProgress) { try { & $OnProgress $actualTotal $declaredTotal } catch { } }
                                if ($null -ne $ShouldStop) { try { $stopped = [bool](& $ShouldStop) } catch { } }
                                if ($stopped) { throw 'Cancelled.' }
                            }
                        }
                    } finally { $outS.Dispose() }
                } finally { $inS.Dispose() }
                [void]$sha.TransformFinalBlock($buf, 0, 0)
                $hashes[$item.RelSlash] = [BitConverter]::ToString($sha.Hash).Replace('-', '').ToLowerInvariant()
                $outFiles.Add($item.RelSlash)
            }
        } finally { $sha.Dispose() }
        if ($null -ne $OnProgress) { try { & $OnProgress $actualTotal $declaredTotal } catch { } }
        return @{ Ok = $true; Files = $outFiles.ToArray(); Hashes = $hashes; Cancelled = $false; Error = '' }
    } catch {
        return @{ Ok = $false; Files = @(); Hashes = @{}; Cancelled = [bool]$stopped; Error = $_.Exception.Message }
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
                            $one = @{
                                root   = [string]$f.root
                                rel    = [string]$f.rel
                                sha256 = [string]$f.sha256
                            }
                            # (From 4.2.5 on: the size and the time of writing the file had when it was installed. An older launcher drops them.)
                            if ($f.PSObject.Properties['size'] -and $f.PSObject.Properties['mtime'] -and "$($f.size)" -match '^\d{1,18}$' -and "$($f.mtime)" -match '^\d{1,19}$') {
                                $one.size = [int64]"$($f.size)"
                                $one.mtime = "$($f.mtime)"
                            }
                            $files += $one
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
            # A file that still has the size and the time of writing it was installed with is the file that was installed: it is not read.
            # (Else the page would read every byte of a mod of a gigabyte each time it is shown.) Anything else is read and compared.
            $asInstalled = $false
            if ($f.mtime -and $null -ne $f.size) {
                $seen = New-Object IO.FileInfo($onDisk)
                $asInstalled = ($seen.Length -eq [int64]$f.size -and "$($seen.LastWriteTimeUtc.Ticks)" -ceq "$($f.mtime)")
            }
            if (-not $asInstalled) {
                $curHash = Get-FileSha256Hex $onDisk
                if ($f.sha256 -and ($curHash -cne ([string]$f.sha256).ToLowerInvariant()) -and $curHash -notin @($others | ForEach-Object { $_.Sha256 })) {
                    $changed.Add([string]$f.rel)
                }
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
        [scriptblock]$OnProgress = $null,
        [string]$ForgeBaseUrl = '',  # tests only: the local server that stands in for the forge site (it has to be one of $TestHosts)
        [scriptblock]$ShouldStop = $null,  # asked while the file comes and while it is unpacked; $true ends the install with nothing installed
        [scriptblock]$FreeRoom = $null     # tests only: the free bytes of a drive's root
    )
    $fail = { param([string]$Why, [switch]$HashBad, [switch]$Offline, [switch]$Cancelled, [switch]$NoRoom) return @{ Ok = $false; Error = $Why; HashMismatch = [bool]$HashBad; Offline = [bool]$Offline; Cancelled = [bool]$Cancelled; NoRoom = [bool]$NoRoom; InstalledFiles = @(); ReplacedFiles = @(); IniChanged = @() } }
    if ($Mod.Source.Type -notin 'github', 'forge') { return (& $fail 'This mod cannot be installed automatically.') }
    # How large this mod may be: the list was read with these limits, and they hold here again.
    $limits = Get-BrowseModLimits $Mod
    $size = [int64]$Mod.Source.Size
    if ($size -le 0 -or $size -gt $limits.Download) { return (& $fail "This download is larger than the launcher allows for this mod ($size bytes).") }
    # (Blocks handed to the functions below run inside them and see THEIR variables first - an $OnProgress in there is their own. So what
    # such a block needs from here has names nothing else has.)
    $installMod = $Mod; $installSay = $OnProgress; $installSize = $size
    $installSizeMb = [int][Math]::Ceiling($size / 1MB)
    # What goes along with every word of progress as a fourth value: the mod's name and the megabytes, as numbers. The words themselves are
    # English where this runs in the background (no translations there); the page makes its own from these.
    $installNum = @{ Name = [string]$Mod.Name; GotMb = [int64]0; OfMb = $installSizeMb }
    $installStopped = { $say = $false; if ($null -ne $ShouldStop) { try { $say = [bool](& $ShouldStop) } catch { } }; return $say }
    $installNoRoom = { param($Room) Get-BrowseModsText 'no_room' @($Room.Drive, [int64][Math]::Ceiling($Room.Need / 1MB), [int64][Math]::Floor($Room.Free / 1MB)) }
    # Where the download may come from, and be sent on to: GitHub's hosts, or the forge site of this entry - which has to stand in our own
    # list - and where that site keeps its files.
    $fromHosts = $BrowseModsGithubHosts
    if ($Mod.Source.Type -eq 'forge') {
        $forgeSite = "$($Mod.Source.Host)".Trim().ToLowerInvariant()
        if (-not $forgeSite -or $forgeSite -cnotin $BrowseModsForgeHosts) { return (& $fail "This mod comes from a site that is not in the launcher's list: $forgeSite") }
        $fromHosts = @($forgeSite) + @($BrowseModsForgeFileHosts[$forgeSite] | Where-Object { $_ })
    }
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
    # The download itself lies beside the staging folders, under a name of this mod and this very file (the beginning of its SHA-256): a
    # try that broke off leaves it there, and the next one goes on from it.
    $partPath = Join-Path $StagingBaseDir ("part-{0}-{1}.bin" -f $Mod.Id, ("$($Mod.Source.Sha256)".ToLowerInvariant() -replace '[^0-9a-f]', '0').PadRight(16, '0').Substring(0, 16))
    try {
        [void][IO.Directory]::CreateDirectory($stageDir)
        # Pieces nobody goes on from: of another file of this mod, or two weeks old.
        $mine = '^part-' + [regex]::Escape([string]$Mod.Id) + '-[0-9a-f]{16}\.bin$'
        foreach ($old in @([IO.Directory]::GetFiles($StagingBaseDir, 'part-*.bin'))) {
            if ($old -ieq $partPath) { continue }
            if ([IO.Path]::GetFileName($old) -match $mine -or ([DateTime]::UtcNow - [IO.File]::GetLastWriteTimeUtc($old)).TotalDays -gt 14) { try { [IO.File]::Delete($old) } catch { } }
        }
        if ($null -ne $OnProgress) { try { & $OnProgress 'resolve' 5 (Get-BrowseModsText 'downloading' @($Mod.Name)) $installNum } catch { } }
        $asset = if ($Mod.Source.Type -eq 'forge') {
            Resolve-ModForgeAssetUrl -Source $Mod.Source -BaseUrl $(if ($ForgeBaseUrl) { $ForgeBaseUrl } else { "https://$forgeSite" }) -AllowedHosts @($forgeSite) -TestHosts $TestHosts
        } else {
            Resolve-ModGithubAssetUrl -Source $Mod.Source -ApiBaseUrl $ApiBaseUrl -WebBaseUrl $WebBaseUrl -TestHosts $TestHosts
        }
        if (-not $asset.Ok) { return (& $fail $asset.Error -Offline:([bool]$asset.Offline)) }
        if (& $installStopped) { return (& $fail (Get-BrowseModsText 'cancelled') -Cancelled) }
        # (Such a release is the mod itself, not a zip.)
        $oneFile = [string]$asset.FileName -match '(?i)^[^\\/:*?"<>|]+\.(?:asi|dll|luau|dgtex)$'

        # Room, before a byte is fetched: for the rest of the download and for what it unpacks to (as the list says it; else twice the
        # download, or the limit), on the drive of the staging folder; and for the unpacked files on the drive of the mod folders, if that is
        # another one. With a reserve on each.
        $have = [int64]0
        if ([IO.File]::Exists($partPath)) { $have = [Math]::Min($size, (New-Object IO.FileInfo($partPath)).Length) }
        $listed = [int64]0
        if ($Mod.Source.Unpacked) { $listed = [int64]$Mod.Source.Unpacked }
        $unpackGuess = if ($oneFile) { [int64]0 } elseif ($listed -gt 0) { $listed } else { [Math]::Min([int64]$limits.ZipBytes, 2 * $size) }
        $targets = @(@($Mod.Install) | ForEach-Object { if ("$($_.To)" -like 'vise*') { $State.Vise } else { $State.Folder } } | Where-Object { $_ } | Select-Object -Unique)
        $room = Test-BrowseModRoom -Stage $StagingBaseDir -Targets $targets -DownloadBytes ($size - $have) -UnpackedBytes $(if ($oneFile) { $size } else { $unpackGuess }) -FreeOf $FreeRoom
        if (-not $room.Ok) { return (& $fail (& $installNoRoom $room) -NoRoom) }

        $again = $false
        while ($true) {
            $dl = Invoke-BrowseModDownload -Url $asset.Url -PartPath $partPath -Size $size -AllowedHosts $fromHosts -TestHosts $TestHosts -ShouldStop $ShouldStop -OnProgress {
                param($got, $of)
                if ($null -ne $installSay) {
                    $pct = [int][Math]::Min(70, 10 + (60.0 * $got / $installSize))
                    $installNum.GotMb = [int64][Math]::Floor($got / 1MB)
                    try { & $installSay 'download' $pct (Get-BrowseModsText 'downloading_mb' @($installMod.Name, $installNum.GotMb, $installSizeMb)) $installNum } catch { }
                }
            }
            if (-not $dl.Ok) {
                $kept = [IO.File]::Exists($partPath) -and -not $dl.Cancelled -and -not $dl.TooLarge -and (New-Object IO.FileInfo($partPath)).Length -ge $BrowseModsKeepPartBytes
                if (-not $kept -and [IO.File]::Exists($partPath)) { try { [IO.File]::Delete($partPath) } catch { } }
                if ($dl.Cancelled) { return (& $fail (Get-BrowseModsText 'cancelled') -Cancelled) }
                if ($dl.TooLarge) { return (& $fail (Get-BrowseModsText 'hash_mismatch') -HashBad) }
                return (& $fail $dl.Error -Offline:([bool]$dl.Offline))
            }
            if ($null -ne $OnProgress) { try { & $OnProgress 'verify' 75 (Get-BrowseModsText 'verifying') $installNum } catch { } }
            $chk = Test-ModArchiveDigest $partPath $size ([string]$Mod.Source.Sha256)
            if ($chk.Ok) { break }
            try { [IO.File]::Delete($partPath) } catch { }
            # A file pieced together over several tries that is not the file of the list: fetched once more, from its first byte.
            if ($dl.Resumed -and -not $again) { $again = $true; continue }
            return (& $fail (Get-BrowseModsText 'hash_mismatch') -HashBad)
        }
        if (& $installStopped) { try { [IO.File]::Delete($partPath) } catch { }; return (& $fail (Get-BrowseModsText 'cancelled') -Cancelled) }
        [IO.File]::Move($partPath, $zipPath)

        if ($null -ne $OnProgress) { try { & $OnProgress 'unpack' 82 (Get-BrowseModsText 'unpacking' @($Mod.Name)) $installNum } catch { } }
        if ($oneFile) {
            [void][IO.Directory]::CreateDirectory($unpackDir)
            [IO.File]::Move($zipPath, (Join-Path $unpackDir $asset.FileName))
            $ext = @{ Ok = $true; Files = @([string]$asset.FileName); Hashes = @{ ([string]$asset.FileName) = ([string]$Mod.Source.Sha256).ToLowerInvariant() }; Error = '' }
        } else {
            # Room once more, now with what the zip itself says it unpacks to. (A zip above this mod's limits is refused by the unpacking.)
            $totals = Get-ModArchiveTotals $zipPath
            if ($totals.Ok -and $totals.Bytes -le $limits.ZipBytes -and $totals.Files -le $limits.ZipFiles) {
                $room = Test-BrowseModRoom -Stage $StagingBaseDir -Targets $targets -DownloadBytes 0 -UnpackedBytes $totals.Bytes -FreeOf $FreeRoom
                if (-not $room.Ok) { return (& $fail (& $installNoRoom $room) -NoRoom) }
            }
            $ext = Expand-ModArchiveSafely -ZipPath $zipPath -UnpackDir $unpackDir -MaxFiles $limits.ZipFiles -MaxBytes $limits.ZipBytes -ShouldStop $ShouldStop -OnProgress {
                param($got, $of)
                if ($null -ne $installSay) {
                    $pct = 82 + [int](12.0 * $got / [Math]::Max(1, $of))
                    try { & $installSay 'unpack' $pct (Get-BrowseModsText 'unpacking' @($installMod.Name)) $installNum } catch { }
                }
            }
            if ($ext.Cancelled) { return (& $fail (Get-BrowseModsText 'cancelled') -Cancelled) }
            # (The zip has done its part: its room is free for what follows.)
            if ($ext.Ok) { try { [IO.File]::Delete($zipPath) } catch { } }
        }
        if (-not $ext.Ok) { return (& $fail $ext.Error) }
        if (& $installStopped) { return (& $fail (Get-BrowseModsText 'cancelled') -Cancelled) }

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

        # From here on the mod's folders change, and nothing stops it half-way.
        if ($null -ne $OnProgress) { try { & $OnProgress 'place' 95 (Get-BrowseModsText 'unpacking' @($Mod.Name)) $installNum } catch { } }
        # Each unpacked file is moved to its place - on the same drive that is a new name, and no second copy of a gigabyte. Only one that
        # goes to two places is copied to the first. Its SHA-256 is the one reckoned while it was unpacked.
        $uses = @{}
        foreach ($item in $plan.Items) { $uses[[string]$item.SrcFull] = 1 + [int]$uses[[string]$item.SrcFull] }
        $hashOf = @{}
        if ($ext.Hashes) { foreach ($rel in @($ext.Hashes.Keys)) { $hashOf[(Join-Path $unpackDir ([string]$rel).Replace('/', '\'))] = [string]$ext.Hashes[$rel] } }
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
                if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
                $uses[[string]$item.SrcFull] = [int]$uses[[string]$item.SrcFull] - 1
                if ([int]$uses[[string]$item.SrcFull] -le 0) { [IO.File]::Move($item.SrcFull, $tmp) } else { [IO.File]::Copy($item.SrcFull, $tmp, $true) }
                [IO.File]::Move($tmp, $writePath)
            } finally {
                if ([IO.File]::Exists($tmp)) { try { [IO.File]::Delete($tmp) } catch { } }
            }
            $fHash = if ($hashOf.ContainsKey([string]$item.SrcFull)) { $hashOf[[string]$item.SrcFull] } else { Get-FileSha256Hex $writePath }
            $now = New-Object IO.FileInfo($writePath)
            $tracked.Add(@{ root = $item.RootKind; rel = $item.RelPath; sha256 = $fHash; size = [int64]$now.Length; mtime = "$($now.LastWriteTimeUtc.Ticks)" })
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
            Cancelled      = $false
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

# $Suffix: the last part of the copy's folder name; a copy asked for by hand says so (the new face's "Back up now").
function Invoke-BrowseModsSaveBackup([string]$ScriptsDir, $Place, [string]$Suffix = 'before-mod') {
    if ($Suffix -notmatch '^[A-Za-z0-9-]{1,24}$') { $Suffix = 'before-mod' }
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
            param([string]$ScriptPath, [string]$DataDir, [string]$RootDir, [string]$Named)
            . $ScriptPath
            if (-not (Test-AnyToBackUp $DataDir)) {
                return @{ Ok = $true; NoSaves = $true; Folder = ''; Error = '' }
            }
            [void][IO.Directory]::CreateDirectory($RootDir)
            $r = New-StartBackup -DataDir $DataDir -Root $RootDir -Suffix $Named
            if ($r.Skipped) {
                return @{ Ok = $false; NoSaves = $false; Folder = ''; Error = [string]$r.Skipped }
            }
            return @{ Ok = $true; NoSaves = $false; Folder = [string]$r.Folder; Files = [int]$r.Files; Error = '' }
        } $fgScript $Place.Data $backupRoot $Suffix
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
