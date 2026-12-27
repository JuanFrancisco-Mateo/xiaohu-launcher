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
    $info = @{}
    try { foreach ($l in [IO.File]::ReadAllLines((Join-Path $dir 'suite.txt'))) { if ($l -match '^\s*([a-z_0-9]+)=(.*?)\s*$') { $info[$Matches[1]] = $Matches[2] } } } catch { return $got }
    $got.Version = "$($info['version'])"
    try {
        if ("$($info['api'])" -notmatch '^[0-9a-f]{8}$' -or "$((New-Object IO.FileInfo($dll)).Length)" -ne "$($info['dll_bytes'])") { return $got }
        $ours = Get-HeaderFingerprint ([IO.File]::ReadAllText((Join-Path $Repo 'include\xiaohu_mod_api_v4.h')))
    } catch { return $got }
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
