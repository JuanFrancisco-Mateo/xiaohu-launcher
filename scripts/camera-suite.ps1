# The camera suite's part of the launcher: what is in the folder camera-suite, whether it belongs to this program, and
# taking it out again. Dot-sourced by launcher-gui.ps1, whose settings and locale functions it calls; works in Windows PowerShell 5.1 and pwsh 7. ASCII only.
# The program looks at the same things at the start (apps\xiaohu\src\camera_suite.rs) and is the one that decides.

$CameraSuiteSwitch = 'XIAOHU_CAMERA_SUITE'
$CameraSuiteFolder = 'camera-suite'
# What get-ffmpeg.ps1 puts into camera-suite\ReplayEditor\ffmpeg: all of it, or the suite counts as without it.
$CameraSuiteEncoder = 'ffmpeg.exe', 'avcodec-63.dll', 'avdevice-63.dll', 'avfilter-12.dll', 'avformat-63.dll', 'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll'

# FNV-1a (32 bits) of a C header's code, without comments and white space, as eight hex digits: what camera_suite.rs
# `fingerprint` reckons.
function Get-HeaderFingerprint([string]$Text) {
    $code = [regex]::Replace($Text, '(?s)/\*.*?(?:\*/|\z)|//[^\n]*', '')
    [uint64]$h = 2166136261
    foreach ($b in [Text.Encoding]::UTF8.GetBytes($code)) {
        if ($b -gt 32) { $h = (($h -bxor $b) * [uint64]16777619) -band [uint64]4294967295 }
    }
    return $h.ToString('x8')
}

function Get-FolderBytes([string]$Path) {
    [int64]$sum = 0
    if ([IO.Directory]::Exists($Path)) {
        foreach ($f in @(Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue)) { $sum += $f.Length }
    }
    return $sum
}

# The lines name=value of a suite.txt; $null when it cannot be read.
function Read-CameraSuiteInfo([string]$Dir) {
    $info = @{}
    try { foreach ($l in [IO.File]::ReadAllLines((Join-Path $Dir 'suite.txt'))) { if ($l -match '^\s*([a-z_0-9]+)=(.*?)\s*$') { $info[$Matches[1]] = $Matches[2] } } } catch { return $null }
    return $info
}

# The fingerprint of the host API of the program in this folder ('' when its header is not there).
function Get-CameraSuiteApi([string]$Repo) {
    try { return (Get-HeaderFingerprint ([IO.File]::ReadAllText((Join-Path $Repo 'include\xiaohu_mod_api_v4.h')))) } catch { return '' }
}

# State: 'ready'; 'missing' (no folder with the DLL); 'damaged' (not whole); 'other' (made for another version).
function Get-CameraSuiteState([string]$Repo, [string]$LocalAppData = '') {
    $dir = Join-Path $Repo $CameraSuiteFolder
    $dll = Join-Path $dir 'ReplayEditor.dll'
    $got = @{ State = 'missing'; Dir = $dir; Version = ''; Encoder = $false; Bytes = [int64]0; Takes = ''; TakesBytes = [int64]0 }
    if ($LocalAppData) {
        $got.Takes = Join-Path $LocalAppData 'ReplayEditor'
        $got.TakesBytes = Get-FolderBytes $got.Takes
    }
    if (-not [IO.File]::Exists($dll)) { return $got }
    $got.State = 'damaged'
    $got.Bytes = Get-FolderBytes $dir
    $enc = Join-Path $dir 'ReplayEditor\ffmpeg'
    $got.Encoder = @($CameraSuiteEncoder | Where-Object { -not [IO.File]::Exists((Join-Path $enc $_)) }).Count -eq 0
    $info = Read-CameraSuiteInfo $dir
    if ($null -eq $info) { return $got }
    $got.Version = "$($info['version'])"
    try {
        if ("$($info['api'])" -notmatch '^[0-9a-f]{8}$' -or "$((New-Object IO.FileInfo($dll)).Length)" -ne "$($info['dll_bytes'])") { return $got }
    } catch { return $got }
    $ours = Get-CameraSuiteApi $Repo
    if (-not $ours) { return $got }
    $got.State = if ($ours -ceq $info['api']) { 'ready' } else { 'other' }
    return $got
}

# Where the editor saves videos (its movies::exports_directory).
function Get-CameraSuiteFilms { return (Join-Path ([Environment]::GetFolderPath('MyVideos')) 'GTA VI') }

# Whether the settings file has it on: the words the program takes, the newer name before the older one.
function Test-CameraSuiteOn($Map) {
    foreach ($n in $CameraSuiteSwitch, 'VICTORY_CAMERA_SUITE') {
        if ($Map.ContainsKey($n) -and "$($Map[$n])".Trim()) { return "$($Map[$n])".Trim() -notmatch '^(0|off|false|no)$' }
    }
    return $false
}

# Takes the whole folder away (the program, its texts, FFmpeg). Nothing outside it is touched: the recordings stay.
# Moved aside first, which fails as a whole while the game has the DLL open, so no half folder is left.
function Remove-CameraSuiteFolder([string]$Repo) {
    $dir = Join-Path $Repo $CameraSuiteFolder
    $away = "$dir.removed"
    try {
        foreach ($d in $dir, $away) {
            if (-not [IO.Directory]::Exists($d)) { continue }
            if ([IO.File]::GetAttributes($d) -band [IO.FileAttributes]::ReparsePoint) { return @{ Ok = $false; Error = "$d is a link to another folder: take it away yourself." } }
        }
        if ([IO.Directory]::Exists($away)) { [IO.Directory]::Delete($away, $true) }
        if ([IO.Directory]::Exists($dir)) {
            try { [IO.Directory]::Move($dir, $away) }
            catch { return @{ Ok = $false; Error = "The folder $CameraSuiteFolder is in use: close the game (and any window that shows the folder), then try again." } }
            foreach ($f in @(Get-ChildItem -LiteralPath $away -Recurse -File -Force)) { if ($f.IsReadOnly) { $f.IsReadOnly = $false } }
            [IO.Directory]::Delete($away, $true)
        }
        return @{ Ok = $true; Error = '' }
    } catch { return @{ Ok = $false; Error = "Not all of it could be deleted: $($_.Exception.Message) What is left is in $away." } }
}

# What the card on the page Mods says, and in which colour. $ExeKnows: victory.exe has the row in its list.
function Get-CameraSuiteText($State, [bool]$On, [bool]$ModsOn, [bool]$ExeKnows, [hashtable]$Messages = @{}) {
    $tone = 'muted'
    $text = switch ($State.State) {
        'missing' { 'Not in this folder. To have it, copy the folder camera-suite from the release zip beside this launcher.'; break }
        'damaged' { $tone = 'bad'; Resolve-LocaleText $Messages 'camera_suite.damaged' 'The camera suite is not complete and was not started. The game runs without it. Copy the folder camera-suite from the release zip again.'; break }
        'other' { $tone = 'bad'; Resolve-LocaleText $Messages 'camera_suite.other_version' 'The camera suite belongs to another version of the game layer and was not started. The game runs without it. Copy the folder camera-suite from the zip of this version.'; break }
        default {
            $size = "$(Format-ModSize $State.Bytes) on the drive"
            if (-not $ExeKnows) { $tone = 'bad'; 'victory.exe in this folder is older than the camera suite and does not know it. Extract the whole release zip again.' }
            elseif ($On -and -not $ModsOn) { $tone = 'warn'; 'On, but it does not start while Load mods above is off.' }
            elseif (-not $State.Encoder) {
                if ($On) { $tone = 'warn'; 'On, but FFmpeg is not here yet: without it a scene can be recorded and played back, but no video saved. Click Get FFmpeg (105 MB once, 245 MB on the drive).' }
                else { "Off: nothing of it is loaded. Switching it on also fetches FFmpeg from its publisher (105 MB once, 245 MB on the drive). $size now." }
            }
            elseif ($On) { $tone = 'ok'; "On from the next start. $size." }
            else { "Off: nothing of it is loaded. $size." }
        }
    }
    if ($State.TakesBytes -gt 0) { $text += " Your recordings and projects: $(Format-ModSize $State.TakesBytes)." }
    return @{ Text = $text; Tone = $tone }
}

# Writes the one switch, '1' or '0'. '': the suite was taken out. Then it is off where a line here or the F1 menu's choice in
# the game's settings.ini asks for it, and nothing is written elsewhere. Off and not no line: the game would write the line
# anew out of settings.ini, and say at every start that the suite is not there.
function Set-CameraSuiteSwitch([string]$SettingsPath, [string]$Value) {
    if ($script:ReadOnlyMode) { throw 'refusing to write settings in read-only snapshot mode' }
    $entries = Read-SettingsForChange $SettingsPath
    if (-not $Value) {
        $asked = @($entries | Where-Object { $_.Kind -eq 'setting' -and $_.Name -in $CameraSuiteSwitch, 'VICTORY_CAMERA_SUITE' }).Count -gt 0
        if (-not $asked -and (Get-WindowGameIni)) { $asked = (Read-GameIniRows (Read-VictorySettingsMap $SettingsPath) $repo)['camera_suite'] -eq 'on' }
        if (-not $asked) { return }
        $Value = '0'
    }
    while (Remove-SettingEntry $entries '' 'VICTORY_CAMERA_SUITE') { }
    [void](Set-SettingEntry $entries $CameraSuiteSwitch $Value)
    Write-SettingsFile $SettingsPath $entries
}

# ---- A newer camera suite from its own releases ------------------------------------------------------------------
# The suite has releases of its own, between those of the program. A package is called
# Xiaohu-Camera-Suite-v<version>-api<fingerprint>.zip: the name tells which programs can load it before anything is fetched.
# It is signed with the release key like the program's own, and holds RELEASE\MANIFEST.txt (signed too) and camera-suite\.

# $Releases: what GitHub lists. Offer: the newest package this program can load. HasUpdate: it is newer than the one here,
# or the one here cannot start. NeedsProgram: a version newer than both that wants another program.
function Select-CameraSuiteRelease($Releases, [string]$Api, [string]$State, [string]$Version) {
    $offer = $null; $newest = ''
    foreach ($rel in @($Releases | ForEach-Object { $_ })) {
        if ($null -eq $rel -or $rel.draft) { continue }
        $sv = ConvertTo-UpdateSemVer "$($rel.tag_name)"
        if ($null -eq $sv) { continue }
        foreach ($a in @($rel.assets | ForEach-Object { $_ })) {
            if ("$($a.name)" -cnotmatch '^Xiaohu-Camera-Suite-v(\d+\.\d+\.\d+)-api([0-9a-f]{8})\.zip$' -or $Matches[1] -cne $sv.Text) { continue }
            $itsApi = $Matches[2]
            $sig = @($rel.assets | Where-Object { "$($_.name)" -ceq "$($a.name).sig" })[0]
            if ($null -eq $sig -or "$($a.browser_download_url)" -notmatch '^https://' -or "$($sig.browser_download_url)" -notmatch '^https://') { continue }
            if (-not $newest -or (Compare-UpdateVersion $newest $sv.Text) -gt 0) { $newest = $sv.Text }
            if (-not $Api -or $itsApi -cne $Api) { continue }
            if ($null -ne $offer -and (Compare-UpdateVersion $offer.Version $sv.Text) -le 0) { continue }
            $offer = @{
                Version = $sv.Text; Api = $itsApi; ZipName = "$($a.name)"; ZipUrl = "$($a.browser_download_url)"; ZipSize = [int64]$a.size
                SigName = "$($sig.name)"; SigUrl = "$($sig.browser_download_url)"
                NotesUrl = $(if ("$($rel.html_url)" -match '^https://github\.com/') { "$($rel.html_url)" } else { $CameraSuiteReleasesPageUrl })
            }
        }
    }
    $has = $null -ne $offer -and ($State -ne 'ready' -or (Compare-UpdateVersion $Version $offer.Version) -gt 0)
    $best = if ($null -ne $offer) { $offer.Version } elseif ($State -eq 'ready') { $Version } else { '' }
    if ($State -eq 'ready' -and $best -and (Compare-UpdateVersion $best $Version) -gt 0) { $best = $Version }
    $needs = if ($newest -and (-not $best -or (Compare-UpdateVersion $best $newest) -gt 0)) { $newest } else { '' }
    return @{ Ok = $true; Offline = $false; Error = ''; Offer = $offer; HasUpdate = [bool]$has; NeedsProgram = $needs }
}

function Invoke-CheckCameraSuite([string]$Url, [string]$Api, [string]$State, [string]$Version, [scriptblock]$HttpGet = $null) {
    $http = Invoke-UpdateHttpGetText -Url $Url -HttpGet $HttpGet
    if (-not $http.Ok) { return @{ Ok = $false; Offline = [bool]$http.Offline; Error = "$($http.Error)"; Offer = $null; HasUpdate = $false; NeedsProgram = '' } }
    try { $list = ConvertFrom-Json -InputObject "$($http.Body)" -ErrorAction Stop }
    catch { return @{ Ok = $false; Offline = $false; Error = 'The list of camera suite releases could not be read.'; Offer = $null; HasUpdate = $false; NeedsProgram = '' } }
    return Select-CameraSuiteRelease $list $Api $State $Version
}

# Fetches the offered package, checks it and puts it in place: every file or none. FFmpeg, the suite's settings and the
# recordings stay. Nothing outside camera-suite is written, so the launcher needs no restart.
function Install-CameraSuiteUpdate {
    param(
        [Parameter(Mandatory)][string]$InstallDir,
        [Parameter(Mandatory)][hashtable]$Offer,
        [string]$KeygenPath = '',
        [scriptblock]$OnProgress = $null,
        [scriptblock]$HttpDownload = $null
    )
    # (Under a name of its own: called from inside the download, $OnProgress would be the download's.)
    $tellSuite = $OnProgress
    $report = { param([int]$Pct, [string]$Text) if ($null -ne $tellSuite) { try { & $tellSuite 'suite' $Pct $Text } catch { } } }
    $no = { param([string]$Why, [switch]$Refused, [switch]$Offline, [switch]$NoTool) @{ Ok = $false; Error = $Why; Refused = [bool]$Refused; Offline = [bool]$Offline; NoTool = [bool]$NoTool } }
    $pubKey = Join-Path $InstallDir 'RELEASE\release-key.pub'
    if (-not [IO.File]::Exists($pubKey)) { return (& $no 'The key to check the package with (RELEASE\release-key.pub) is not in this folder.' -Refused) }
    $suiteDir = Join-Path $InstallDir $CameraSuiteFolder
    if ([IO.Directory]::Exists($suiteDir) -and ([IO.File]::GetAttributes($suiteDir) -band [IO.FileAttributes]::ReparsePoint)) { return (& $no "$suiteDir is a link to another folder: update it there yourself.") }
    $lock = $null; $stage = Get-UpdateStagingDir $InstallDir; $isBack = $true
    try {
        $lock = Open-UpdateLock $InstallDir
        if ($null -eq $lock) { return (& $no 'Another launcher window is updating this folder already. Let it finish.') }
        if (-not (Restore-UnfinishedUpdate $InstallDir)) { return (& $no 'The last update did not finish and some of its files are in use. Close the game and other launcher windows, then try again.') }
        [void][IO.Directory]::CreateDirectory($stage)
        $zip = Join-Path $stage 'suite.zip'; $sig = "$zip.sig"
        & $report 5 "Downloading camera suite $($Offer.Version)..."
        $dl = Invoke-UpdateHttpDownloadFile -Url $Offer.ZipUrl -OutPath $zip -HttpDownload $HttpDownload -OnProgress {
            param($done, $total)
            if ($total -gt 0) { & $report ([int][Math]::Min(65, 5 + [Math]::Floor($done * 60.0 / $total))) "Downloading camera suite $($Offer.Version) ($([int]($done * 100.0 / $total)) %)..." }
        }
        if ($dl.Ok) { $dl = Invoke-UpdateHttpDownloadFile -Url $Offer.SigUrl -OutPath $sig -HttpDownload $HttpDownload }
        if (-not $dl.Ok) { return (& $no $dl.Error -Offline:([bool]$dl.Offline)) }
        & $report 72 'Checking the signature...'
        $v = Test-Ed25519FileSignature -FilePath $zip -SigPath $sig -PubKeyPath $pubKey -TempDir $stage -KeygenPath $KeygenPath
        if (-not $v.Ok) { return (& $no $v.Error -Refused:(-not $v.Slow) -NoTool:([bool]$v.NoTool)) }
        & $report 82 'Unpacking...'
        $x = Expand-UpdateZipSafely -ZipPath $zip -DestDir (Join-Path $stage 'x')
        if (-not $x.Ok) { return (& $no $x.Error -Refused:(-not $x.Disk)) }
        $manPath = Join-Path $x.ExtractedRoot 'RELEASE\MANIFEST.txt'
        $v = Test-Ed25519FileSignature -FilePath $manPath -SigPath "$manPath.sig" -PubKeyPath $pubKey -TempDir $stage -KeygenPath $KeygenPath
        if (-not $v.Ok) { return (& $no $v.Error -Refused:(-not $v.Slow) -NoTool:([bool]$v.NoTool)) }
        $man = Read-ReleaseManifestEntries $manPath
        if (-not $man.Ok) { return (& $no $man.Error -Refused) }
        $files = @($man.Entries | ForEach-Object { $_.Path })
        # Signed or not: this way writes into camera-suite only, and never over FFmpeg.
        $odd = @($files | Where-Object { $_ -notlike "$CameraSuiteFolder\*" -or $_ -like "$CameraSuiteFolder\ReplayEditor\ffmpeg\*" })
        if ($odd.Count) { return (& $no "The package holds files that do not belong to the camera suite ($($odd[0])). Nothing was changed." -Refused) }
        $sum = Test-ExtractedManifestHashes -ExtractedRoot $x.ExtractedRoot -Entries $man.Entries
        if (-not $sum.Ok) { return (& $no $sum.Error -Refused) }
        # The signature says who made it, not which one it is: version and program must be those that were offered.
        $new = Join-Path $x.ExtractedRoot $CameraSuiteFolder
        $info = Read-CameraSuiteInfo $new
        $dllBytes = try { "$((New-Object IO.FileInfo((Join-Path $new 'ReplayEditor.dll'))).Length)" } catch { '' }
        $ours = Get-CameraSuiteApi $InstallDir
        if ($null -eq $info -or "$($info['version'])" -cne $Offer.Version -or -not $dllBytes -or "$($info['dll_bytes'])" -cne $dllBytes) { return (& $no "The package offered as version $($Offer.Version) is another one inside. Nothing was changed." -Refused) }
        if (-not $ours -or "$($info['api'])" -cne $ours) { return (& $no 'This camera suite belongs to another version of Xiaohu. Nothing was changed.' -Refused) }
        & $report 92 'Putting it in place...'
        # The source zip is named after its version: the one of before goes.
        $gone = @(Get-StrayCameraSuiteSource $InstallDir $files)
        $undo = Join-Path $stage 'u'
        [void][IO.Directory]::CreateDirectory($undo)
        # What Restore-UnfinishedUpdate needs after a power cut: VERSION tells it that this is still the same program.
        if ([IO.File]::Exists((Join-Path $InstallDir 'VERSION'))) { [IO.File]::Copy((Join-Path $InstallDir 'VERSION'), (Join-Path $undo 'VERSION'), $true) }
        [IO.File]::WriteAllLines((Join-Path $stage 'added.txt'), [string[]]@($files | Where-Object { -not [IO.File]::Exists((Join-Path $InstallDir $_)) }))
        foreach ($f in @([IO.Directory]::GetFiles($x.ExtractedRoot, '*', [IO.SearchOption]::AllDirectories)) + @([IO.Directory]::GetFiles($undo)) + (Join-Path $stage 'added.txt')) {
            [IO.File]::SetAttributes($f, [IO.FileAttributes]::Normal)
            $fs = [IO.File]::Open($f, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite)
            try { $fs.Flush($true) } finally { $fs.Dispose() }
        }
        $isBack = $false
        [IO.File]::WriteAllText((Join-Path $InstallDir '.xiaohu-update\unfinished.txt'), "camera-suite $($Offer.Version)`r`n")
        $put = Install-UpdateFiles -InstallDir $InstallDir -ExtractedRoot $x.ExtractedRoot -RelPaths $files -UndoDir $undo -Remove $gone
        if ($put.Ok -or -not $put.Broken) { Clear-UpdateUnfinished $InstallDir; $isBack = $true }
        if (-not $put.Ok) { return (& $no $put.Error) }
        & $report 100 "Camera suite $($Offer.Version) is in place."
        return @{ Ok = $true; Error = ''; Version = $Offer.Version }
    } catch {
        $why = Get-UpdateDiskErrorText $_.Exception
        if (-not $isBack) { try { if (Restore-UnfinishedUpdate $InstallDir) { Clear-UpdateUnfinished $InstallDir; $isBack = $true } } catch { } }
        return (& $no $(if ($why) { $why } else { "The camera suite could not be updated: $($_.Exception.Message)" }))
    } finally {
        # The old files lie in the staging folder: it goes only when they are home.
        if ($isBack) { try { if ([IO.Directory]::Exists($stage)) { Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue } } catch { } }
        if ($null -ne $lock) { $lock.Dispose() }
    }
}

# Source zips of other versions of the suite that lie here, when the files of $New bring one along.
function Get-StrayCameraSuiteSource([string]$InstallDir, [string[]]$New) {
    if (-not @($New | Where-Object { $_ -like "$CameraSuiteFolder\source\*" }).Count) { return @() }
    $dir = Join-Path $InstallDir "$CameraSuiteFolder\source"
    if (-not [IO.Directory]::Exists($dir)) { return @() }
    return @(foreach ($f in [IO.Directory]::GetFiles($dir, 'ReplayEditor-*.zip')) {
            $rel = "$CameraSuiteFolder\source\$([IO.Path]::GetFileName($f))"
            if ($rel -match '\\ReplayEditor-[0-9a-f]{12}\.zip$' -and $New -notcontains $rel) { $rel }
        })
}

# The line about versions on the card. $News: the last check ($null: none yet).
function Get-CameraSuiteNewsText($State, $News) {
    $have = if ($State.State -eq 'ready' -and $State.Version) { "Version $($State.Version)." } else { '' }
    if ($null -eq $News) { return $have }
    if (-not $News.Ok) { return "$have Could not look for a newer one: $($News.Error)".Trim() }
    if ($News.HasUpdate) {
        $mb = if ($News.Offer.ZipSize -gt 0) { " ($(($News.Offer.ZipSize / 1MB).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)) MB)" } else { '' }
        $more = if ($News.NeedsProgram) { " Version $($News.NeedsProgram) is out too, for a newer Xiaohu." } else { '' }
        if ($State.State -eq 'ready') { return "Version $($News.Offer.Version) is out$mb, you have $($State.Version).$more" }
        return "Version $($News.Offer.Version) can be fetched for this Xiaohu$mb.$more"
    }
    if ($News.NeedsProgram) { return "$have Version $($News.NeedsProgram) is out, but it needs a newer Xiaohu: update Xiaohu first.".Trim() }
    if ($have) { return "$have Up to date." }
    return ''
}
