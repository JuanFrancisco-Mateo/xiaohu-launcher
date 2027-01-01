# The new face of the Xiaohu launcher: on which drive the shaders and the prepared world are kept, and how to change it. Loaded by
# scripts\ui\frame.ps1 before the pages. ASCII only. Rules: scripts\tests\ui\CONTRACT.md.
#
# Used by the page before the game and by the row "Where files are kept" of Settings, so that both say the same. Nothing here is new to the
# files: the shaders' folder is today's Set-ShaderFolder, the world's drive today's Set-PreparedDrive (prepared-place.ps1, which takes SSDs
# inside this PC alone, and only while $script:PreparedPlaceOffered is on). Neither moves or deletes anything.
#   Get-NuPlaces                   Shaders and World, each: Root, Drive ("D"), FreeGB, Line, Button, CanChange, Why
#   Show-NuPlaceAsk 'shaders'      asks for the drive ('world': for the prepared world; '': which of the two first)

$script:NuPlacesState = @{
    Now = $null; At = [datetime]::MinValue
    Drives = $null; DrivesAt = [datetime]::MinValue; Looking = ''     # the SSDs of this PC, looked up beside the window
    Facts = $null                                                     # made-up places for a test or a picture
}

Add-NuEnglish @{
    'places.line'         = 'Saved on drive {0} ({1} GB free).'
    'places.line.plain'   = 'Saved on drive {0}.'
    'places.btn'          = 'Change drive'
    'places.shaders'      = 'Shaders'
    'places.world'        = 'Prepared world'
    'places.which'        = 'Which files should move to another drive?'
    'places.ask.shaders'  = 'Where should the shaders be kept?'
    'places.ask.world'    = 'Where should the prepared world be kept?'
    'places.say.shaders'  = 'They are made again on the new drive before the next start, which takes some minutes. The old ones stay on drive {0} until you delete them.'
    'places.say.world'    = 'It is made again on the new drive the next time you get the world ready. What is on drive {0} now stays there.'
    'places.drive'        = 'Drive {0} ({1} GB free)'
    'places.usual'        = 'The usual place, drive {0}'
    'places.folder'       = 'Another folder ...'
    'places.cancel'       = 'Leave it as it is'
    'places.looking'      = 'Looking at the drives of this PC ...'
    'places.none'         = 'No other SSD was found in this PC.'
    'places.busy'         = 'This cannot be changed while the game runs or is being prepared.'
}

function Get-NuPlaceRoot([string]$Folder) {
    try { return [string][IO.Path]::GetPathRoot([IO.Path]::GetFullPath($Folder)) } catch { return '' }
}

# One of the two as the pages show it.
function New-NuPlace([string]$Folder, [bool]$CanChange, [string]$Why = '') {
    $root = Get-NuPlaceRoot $Folder
    $free = -1
    if ($root) { try { $free = [int][Math]::Floor((New-Object IO.DriveInfo($root)).AvailableFreeSpace / 1GB) } catch { $free = -1 } }
    $drive = $root.TrimEnd('\', ':')
    $line = if (-not $drive) { '' } elseif ($free -ge 0) { Get-NuText 'places.line' @($drive, $free) } else { Get-NuText 'places.line.plain' @($drive) }
    return @{ Folder = $Folder; Root = $root; Drive = $drive; FreeGB = $free; Line = $line; Button = (Get-NuText 'places.btn'); CanChange = [bool]($CanChange -and $drive); Why = $Why }
}

# Both places. Kept for five seconds: the pages ask twice a second. Never throws; a place that is not known has no Line.
function Get-NuPlaces([switch]$Fresh) {
    $s = $script:NuPlacesState
    if ($s.Facts) { return $s.Facts }
    if (-not $Fresh -and $s.Now -and $s.Lang -eq $script:NuLang -and ((Get-Date) - $s.At).TotalSeconds -lt 5) { return $s.Now }
    $none = @{ Folder = ''; Root = ''; Drive = ''; FreeGB = -1; Line = ''; Button = (Get-NuText 'places.btn'); CanChange = $false; Why = '' }
    $o = @{ Shaders = $none; World = $none }
    # (A reading of this PC comes first: until then the engine, and so the folder, can still be another.)
    if ($script:Readings -and -not $SelfTest) {
        $busy = [bool]($script:ReadOnlyMode -or $script:EngineBusy -or -not $script:LaunchEnabled)
        $why = if ($busy -and -not $script:ReadOnlyMode) { Get-NuText 'places.busy' } else { '' }
        try { $o.Shaders = New-NuPlace ([string](Get-ShaderFolderNow)) (-not $busy) $why } catch { }
        try {
            if ("$($script:Engine)" -eq 'native' -and $script:TexturesAheadOffered) {
                $works = [bool]($null -ne $script:TxJob -and -not $script:TxJob.Exited)
                $o.World = New-NuPlace ([string](Get-TxNativeContext).Folder) ([bool]$script:PreparedPlaceOffered -and -not $busy -and -not $works) $(if ($works) { Get-NuText 'places.busy' } else { $why })
            }
        } catch { }
    }
    $s.Now = $o; $s.At = Get-Date; $s.Lang = $script:NuLang
    return $o
}

# The SSDs of this PC, asked of Windows beside the window; then the question $Which comes up. Kept for two minutes.
function Request-NuPlaceDrives([string]$Which) {
    $s = $script:NuPlacesState
    if ($s.Drives -and ((Get-Date) - $s.DrivesAt).TotalSeconds -lt 120) { return $true }
    $was = [string]$s.Looking
    $s.Looking = $Which
    if ($was) { return $false }
    Set-Status (Get-NuText 'places.looking')
    Start-Background {
        param([string]$Scripts)
        . (Join-Path $Scripts 'launch-checks.ps1')
        . (Join-Path $Scripts 'prepared-place.ps1')
        return @{ Drives = @(Get-PreparedDrives '') }
    } @($scripts) {
        param($r, $err)
        $x = $script:NuPlacesState
        $ask = [string]$x.Looking; $x.Looking = ''
        $x.Drives = @(if ($r) { $r.Drives | Where-Object { $_ } }); $x.DrivesAt = Get-Date
        if ($ask) { Show-NuPlaceAsk $ask }
    }
    return $false
}

function Show-NuPlaceAsk([string]$Which = '') {
    $places = Get-NuPlaces -Fresh
    if ($Which -notin 'shaders', 'world') {
        if ($places.Shaders.CanChange -and $places.World.CanChange) {
            Show-NuAsk -Title (Get-NuText 'places.which') -Text '' -Buttons @(
                @{ Text = (Get-NuText 'places.shaders'); Accent = $true; Do = { Show-NuPlaceAsk 'shaders' } },
                @{ Text = (Get-NuText 'places.world'); Accent = $true; Do = { Show-NuPlaceAsk 'world' } },
                @{ Text = (Get-NuText 'places.cancel') })
            return
        }
        $Which = if ($places.World.CanChange) { 'world' } else { 'shaders' }
    }
    $at = if ($Which -eq 'world') { $places.World } else { $places.Shaders }
    if (-not $at.CanChange) { Set-Status $(if ($at.Why) { [string]$at.Why } else { Get-NuText 'places.busy' }); return }
    if (-not (Request-NuPlaceDrives $Which)) { return }
    $usual = Get-NuPlaceUsual $Which
    $buttons = @(foreach ($d in @($script:NuPlacesState.Drives | Select-Object -First 5)) {
            if (-not $d -or [string]$d.Root -ieq [string]$at.Root -or [string]$d.Root -ieq $usual) { continue }
            # (Too little room for the least of the prepared world: today's setter would refuse it.)
            if ($Which -eq 'world' -and [int]$d.FreeGB -lt [int]$script:PreparedLeastFreeGB) { continue }
            @{ Text = (Get-NuText 'places.drive' @(([string]$d.Root).TrimEnd('\', ':'), [int]$d.FreeGB)); Accent = $true; Do = [scriptblock]::Create("Set-NuPlace '$Which' '$(([string]$d.Root).Replace("'", "''"))'") }
        })
    $found = $buttons.Count
    if ($usual) { $buttons += @{ Text = (Get-NuText 'places.usual' @($usual.TrimEnd('\', ':'))); Accent = $true; Do = [scriptblock]::Create("Set-NuPlace '$Which' ''") } }
    # (The shaders may lie in any folder, as today's button has it; the prepared world only in a place of its own on an SSD.)
    if ($Which -eq 'shaders') { $buttons += @{ Text = (Get-NuText 'places.folder'); Do = { [void](Invoke-OldClick 'ShaderFolderBtn'); Complete-NuPlace } } }
    $buttons += @{ Text = (Get-NuText 'places.cancel') }
    $say = Get-NuText "places.say.$Which" @([string]$at.Drive)
    if (-not $found) { $say = "$(Get-NuText 'places.none') $say" }
    Show-NuAsk -Title (Get-NuText "places.ask.$Which") -Text $say -Buttons $buttons
}

# The drive of the usual place where another one was chosen before; '' where the usual one is in use.
function Get-NuPlaceUsual([string]$Which) {
    try {
        if ($Which -eq 'world') {
            if ($script:PreparedNow -and "$($script:PreparedNow.Named)") { return (Get-NuPlaceRoot ([string](Get-TxNativeContext).Place.Cache)) }
            return ''
        }
        $said = Read-VictorySettingsMap (Get-SettingsPath)
        $names = if ("$($script:Engine)" -eq 'native') { @('XIAOHU_NATIVE_CACHE_DIR') } else { @('XIAOHU_CACHE_DIR', 'VICTORY_CACHE_DIR') }
        if (-not @($names | Where-Object { "$($said[$_])".Trim() }).Count) { return '' }
        return (Get-NuPlaceRoot ([string]$env:LOCALAPPDATA))
    } catch { return '' }
}

# A drive was chosen ('': the usual place): today's setters, which say themselves why where it may not be.
function Set-NuPlace([string]$Which, [string]$Root) {
    if ($script:ReadOnlyMode) { return }
    if ($Which -eq 'world') { Set-PreparedDrive $Root } else { Set-ShaderFolder $Root; $said = Get-OldText 'SetStatus'; if ($said) { Set-Status $said } }
    Complete-NuPlace
}
function Complete-NuPlace {
    $script:NuPlacesState.Now = $null
    foreach ($p in 'Before', 'Settings') {
        $state = Get-Variable -Scope Script -Name "Nu${p}State" -ErrorAction SilentlyContinue
        if ($state -and $state.Value -is [hashtable]) { if ($p -eq 'Before') { $state.Value['Read'] = $null } else { $state.Value['Dirty'] = $true } }
        Request-NuRefresh $p
    }
}

# For a picture or a test.
function New-NuPlacesSample([bool]$World = $true) {
    $one = { param([string]$d, [int]$gb, [bool]$can) @{ Folder = "${d}:\x"; Root = "${d}:\"; Drive = $d; FreeGB = $gb; Line = (Get-NuText 'places.line' @($d, $gb)); Button = (Get-NuText 'places.btn'); CanChange = $can; Why = '' } }
    return @{ Shaders = (& $one 'D' 212 $true); World = (& $one 'D' 212 $World) }
}
