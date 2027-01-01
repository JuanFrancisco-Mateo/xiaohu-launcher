# Another SSD for what is prepared of textures and the world. Loaded by textures-ahead.ps1. Pure ASCII; Windows PowerShell 5.1 and PowerShell 7. Nothing runs when this file is loaded.
#
# The player chooses a DRIVE, not a folder: on it all lies in <drive>:\xiaohu-prepared\pc-<number>\textures-ahead, and nothing else there is ever read, written or deleted. So there is no folder
# with other files in it to be careful of, and none that a cloud, the saves, the game or Classic also uses.
#   pc.txt in pc-<number>   whose folder it is: a sum made of this Windows and this user (it says nothing about either), and a number made up for this very place. A drive that is used by two PCs
#                           has pc-1 and pc-2; neither ever touches the other's.
#   launcher.ini            prepared_at = <drive>:\xiaohu-prepared\pc-<number>, prepared_mark = that number.
# With each look the mark is read again. The drive has another letter: the launcher finds the mark on it and goes on there. The drive is gone, or another one has its letter: nothing is written
# anywhere, the card says so, and PLAY goes on with what lies in the usual place, if anything does. Only the SSDs that were found beside the window are looked through for the mark: a look at
# every drive would wake a hard disk that sleeps, and the window, or PLAY, would wait for it. Only SSDs inside the PC are offered (no USB, no network, no hard disk), for a drive that is
# pulled out while somebody plays costs them a freeze.
# Nothing is moved: what lies in the old place stays there until the player deletes it. It can be made again, and moving 50 GB safely is more work than making them.
# xiaohu-native is told the place by XIAOHU_NATIVE_TEXTURES_AHEAD_DIR, and always makes the folder textures-ahead of its own in it.

# One-line release switch: $false = no choice is shown, and a place chosen before is not looked at.
$script:PreparedPlaceOffered = $true

$script:PreparedRoot = 'xiaohu-prepared'
$script:PreparedAtKey = 'prepared_at'
$script:PreparedMarkKey = 'prepared_mark'
$script:PreparedLeastFreeGB = 30        # 10 GB are the least that is prepared, and 20 stay free
$script:PreparedNow = $null             # the last look: At, Mark, Gone, Moved, When
$script:PreparedPlaceEnglish = @{
    label     = 'Drive for the prepared data:'
    usual     = '{0} (usual place)'
    item      = '{0} ({1} GB free)'
    about     = 'It lies in {0}. Nothing else on that drive is touched.'
    old       = '{0} GB are still in {1}. To free that room, choose the usual place again and press Delete.'
    set       = 'Prepared data now belongs in {0}. Nothing was moved: press Prepare to make it there.'
    gone      = 'The drive with the prepared data is not there ({0}). PLAY works without it. Connect it again, or choose another place here.'
    err_kind  = '{0} cannot be used: Windows does not call it an SSD inside this PC.'
    err_write = 'Windows does not let the launcher write to {0}: {1}'
    err_other = '{0} is there already and is not ours. Nothing was changed. Choose another drive.'
    err_room  = '{0} has too little room: at least 30 GB have to be free (10 for the data, 20 stay free).'
    err_busy  = 'Close the game and pause the preparing first.'
}
function Get-PlaceText([string]$Key, [object[]]$With = @(), [string]$Language = '') {
    $fallback = [string]$script:PreparedPlaceEnglish[$Key]
    if (Get-Command Get-LauncherText -ErrorAction SilentlyContinue) { return (Get-LauncherText "launcher.tx.place_$Key" $fallback $With $Language) }
    for ($i = 0; $i -lt $With.Count; $i++) { $fallback = $fallback.Replace("{$i}", [string]$With[$i]) }
    return $fallback
}

# This Windows and this user, as a sum. '' where Windows does not say: then no other drive is offered.
function Get-PreparedPc {
    try {
        $key = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine, [Microsoft.Win32.RegistryView]::Registry64).OpenSubKey('SOFTWARE\Microsoft\Cryptography')
        $of = "$($key.GetValue('MachineGuid'))"; $key.Dispose()
        if (-not $of) { return '' }
        $sha = [Security.Cryptography.SHA256]::Create()
        try { $sum = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes("xiaohu prepared|$of|$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)")) } finally { $sha.Dispose() }
        return ([BitConverter]::ToString($sum, 0, 8) -replace '-', '').ToLowerInvariant()
    } catch { return '' }
}

# Whose folder that is: Pc and Mark, or $null for one that is none of ours.
function Read-PreparedMark([string]$Place) {
    try {
        $file = [IO.Path]::Combine($Place, 'pc.txt')   # (Join-Path complains where the drive is gone)
        if (-not [IO.File]::Exists($file) -or (New-Object IO.FileInfo($file)).Length -gt 200) { return $null }
        $lines = [IO.File]::ReadAllLines($file)
        if ($lines.Count -lt 2 -or $lines[0] -notmatch '^[0-9a-f]{16}$' -or $lines[1] -notmatch '^[0-9a-f]{8}$') { return $null }
        return @{ Pc = $lines[0]; Mark = $lines[1] }
    } catch { return $null }
}

function Test-PreparedLink([string]$Path) {
    try { return [bool]([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) } catch { return $false }
}

# The roots of the drives in this PC that are there now. (Not those of a network or in a USB port: asking one that sleeps may take long.)
function Get-PreparedRoots {
    return @([IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq [IO.DriveType]::Fixed } | ForEach-Object { $_.RootDirectory.FullName })
}

# Where the chosen place is now. At: its folder, '' for the usual place; Gone: it was chosen and is not there; Moved: it has another letter. $Roots: tests.
function Find-PreparedPlace([string]$At, [string]$Mark, [string]$Pc, [string[]]$Roots = $null) {
    $o = @{ At = ''; Mark = $Mark; Gone = $false; Moved = $false }
    if (-not $At) { return $o }
    $is = { param($p) $m = Read-PreparedMark $p; $m -and $Pc -and $m.Pc -ceq $Pc -and $m.Mark -ceq $Mark }
    if (& $is $At) { $o.At = $At; return $o }
    $of = $null
    if ($At -match '[\\/](pc-\d{1,2})[\\/]?$') { $of = $Matches[1] }
    if ($of) {
        foreach ($root in $(if ($null -ne $Roots) { $Roots } else { Get-PreparedRoots })) {
            $p = Join-Path (Join-Path $root $script:PreparedRoot) $of
            if (& $is $p) { $o.At = $p; $o.Moved = $true; return $o }
        }
    }
    $o.Gone = $true
    return $o
}

# Writes the place into $Place.Prepared ('' for the usual one), from launcher.ini. $true: it is another one than at the last look. It is asked several times a second, so it looks every three
# seconds, and through the other SSDs every thirty. (Where it was found last it is looked for first: launcher.ini still has the letter from before.)
function Set-PreparedPlace($Place, [string]$SettingsDir, [switch]$Again) {
    if (-not $script:PreparedPlaceOffered -or -not $Place -or -not $SettingsDir) { return $false }
    $was = $script:PreparedNow
    $pause = if ($was -and $was.Gone) { 30 } else { 3 }
    if ($Again -or -not $was -or ([DateTime]::UtcNow - $was.When).TotalSeconds -ge $pause) {
        $ini = @{}
        try { $ini = Read-LauncherIni $SettingsDir } catch { }
        $at = "$($ini[$script:PreparedAtKey])".Trim()
        if ($at -and $was -and $was.At) { $at = $was.At }
        $now = Find-PreparedPlace $at "$($ini[$script:PreparedMarkKey])".Trim() $(if ($at) { Get-PreparedPc } else { '' }) @($script:PreparedDrives | Where-Object { $_ } | ForEach-Object { $_.Root })
        $now.Named = "$($ini[$script:PreparedAtKey])".Trim()
        $now.When = [DateTime]::UtcNow
        $script:PreparedNow = $now
    }
    $Place.Prepared = $script:PreparedNow.At
    return [bool]($was -and ($was.At -cne $script:PreparedNow.At -or $was.Gone -ne $script:PreparedNow.Gone))
}

# The drives to choose from: SSDs inside this PC but the one of the usual place. Root, FreeGB. Asks Windows about each drive, so beside the window. $Probe: tests.
function Get-PreparedDrives([string]$UsualFolder, [scriptblock]$Probe = { param($r) Get-CacheDriveSsdStatus $r }, [string[]]$Roots = $null) {
    $usual = ''; try { $usual = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($UsualFolder)) } catch { }
    return @(foreach ($root in $(if ($null -ne $Roots) { $Roots } else { Get-PreparedRoots })) {
            if ($root -ieq $usual) { continue }
            try {
                $s = & $Probe $root
                if (-not $s -or -not $s.IsSsd) { continue }
                $d = New-Object IO.DriveInfo($root)
                @{ Root = $root; FreeGB = [int][Math]::Floor($d.AvailableFreeSpace / 1GB) }
            } catch { }
        })
}

# Makes this PC's place on a drive, or finds the one it has there. At, Mark; Why: words for the player where it may not. Of what is there nothing is changed. $FreeBytes, $Probe, $Pc: tests.
function New-PreparedPlace([string]$Root, [string]$Language = '', [scriptblock]$Probe = { param($r) Get-CacheDriveSsdStatus $r }, [int64]$FreeBytes = -1, [string]$Pc = '') {
    $o = @{ At = ''; Mark = ''; Why = ''; Had = $false }
    if (-not $Pc) { $Pc = Get-PreparedPc }
    try {
        $s = & $Probe $Root
        if (-not $Pc -or -not $s -or -not $s.IsSsd) { $o.Why = Get-PlaceText 'err_kind' @($Root) $Language; return $o }
        $base = Join-Path $Root $script:PreparedRoot
        if ([IO.File]::Exists($base) -or ([IO.Directory]::Exists($base) -and (Test-PreparedLink $base))) { $o.Why = Get-PlaceText 'err_other' @($base) $Language; return $o }
        $free = ''
        foreach ($n in 1..20) {
            $p = Join-Path $base "pc-$n"
            if ([IO.File]::Exists($p)) { continue }
            if (-not [IO.Directory]::Exists($p)) { if (-not $free) { $free = $p }; continue }
            if (Test-PreparedLink $p) { continue }
            $m = Read-PreparedMark $p
            if ($m -and $m.Pc -ceq $Pc) { $o.At = $p; $o.Mark = $m.Mark; $o.Had = $true; return $o }
        }
        if (-not $free) { $o.Why = Get-PlaceText 'err_other' @($base) $Language; return $o }
        if ($FreeBytes -lt 0) { $FreeBytes = (New-Object IO.DriveInfo($Root)).AvailableFreeSpace }
        if ($FreeBytes -lt [int64]$script:PreparedLeastFreeGB * 1GB) { $o.Why = Get-PlaceText 'err_room' @($Root) $Language; return $o }
        $mark = [guid]::NewGuid().ToString('N').Substring(0, 8)
        [void][IO.Directory]::CreateDirectory($free)
        try { [IO.File]::WriteAllText((Join-Path $free 'pc.txt'), "$Pc`r`n$mark`r`n") }
        catch { $why = $_; try { [IO.Directory]::Delete($free); [IO.Directory]::Delete($base) } catch { }; throw $why }   # (Only empty ones go.)
        $o.At = $free; $o.Mark = $mark
    } catch { $o.At = ''; $o.Why = Get-PlaceText 'err_write' @($Root, $_.Exception.GetBaseException().Message) $Language }
    return $o
}

# What the player's game asked for goes along, as a copy: a few MB that no preparing brings back. What the new place has of its own stays.
function Copy-PreparedNotes([string]$From, [string]$To) {
    foreach ($f in 'asked.bin', 'archives\asked.bin', 'archives\asked-rpf.bin') {
        try {
            $a = Join-Path $From $f; $b = Join-Path $To $f
            if (-not [IO.File]::Exists($a) -or [IO.File]::Exists($b)) { continue }
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($b))
            [IO.File]::Copy($a, "$b.new", $true); [IO.File]::Move("$b.new", $b)
        } catch { }
    }
}

# ---- The row on the card (launcher-gui.ps1) -------------------------------------------------------------------------

$script:PreparedDrives = $null
$script:PreparedDrivesAsked = [DateTime]::MinValue
$script:PreparedSyncing = $false
$script:PreparedOld = @{ When = [DateTime]::MinValue; Bytes = [int64]0 }

function Request-PreparedDrives([string]$UsualFolder) {
    if ($script:ReadOnlyMode -or $Snapshot -or $SelfTest -or ([DateTime]::UtcNow - $script:PreparedDrivesAsked).TotalSeconds -lt 60) { return }
    $script:PreparedDrivesAsked = [DateTime]::UtcNow
    Start-Background {
        param([string]$Scripts, [string]$Usual)
        . (Join-Path $Scripts 'launch-checks.ps1')
        . (Join-Path $Scripts 'prepared-place.ps1')
        return @{ Drives = @(Get-PreparedDrives $Usual) }
    } @($scripts, $UsualFolder) {
        param($r, $err)
        if (-not $r) { return }
        $script:PreparedDrives = @($r.Drives)
        if ($script:PreparedNow -and $script:PreparedNow.Gone) { $script:PreparedNow.When = [DateTime]::MinValue }   # (Now there is something to look through.)
        Show-TexturesAhead
    }
}

# The row: which drive, and what is to be known of it. Says whether Prepare may be pressed ($false: the chosen drive is not there).
function Show-PreparedPlace($Ctx, [bool]$Running, [string]$Lang) {
    if (-not $ui.TxPlaceBox) { return $true }
    if (-not $script:PreparedPlaceOffered -or -not $script:PreparedNow -or -not $Ctx.Place) { $ui.TxPlaceBox.Visibility = 'Collapsed'; return $true }
    $now = $script:PreparedNow
    $usual = Join-Path ([string]$Ctx.Place.Cache) 'textures-ahead'
    Request-PreparedDrives $usual
    # (With one SSD in the PC there is nothing to choose.)
    $drives = @($script:PreparedDrives | Where-Object { $_ })
    if (-not $drives.Count -and -not $now.Named) { $ui.TxPlaceBox.Visibility = 'Collapsed'; return $true }
    $ui.TxPlaceBox.Visibility = 'Visible'
    $ui.TxPlaceLabel.Text = Get-PlaceText 'label' @() $Lang
    $script:PreparedSyncing = $true
    try {
        $rows = @(@{ Root = ''; Text = (Get-PlaceText 'usual' @([IO.Path]::GetPathRoot($usual)) $Lang) })
        foreach ($d in $drives) { $rows += @{ Root = $d.Root; Text = (Get-PlaceText 'item' @($d.Root, $d.FreeGB) $Lang) } }
        $want = @($rows | ForEach-Object { "$($_.Root)|$($_.Text)" }) -join "`n"
        if ([string]$ui.TxPlaceCombo.Tag -cne $want) {
            $ui.TxPlaceCombo.Items.Clear()
            foreach ($r in $rows) { $i = New-Object Windows.Controls.ComboBoxItem; $i.Tag = $r.Root; $i.Content = $r.Text; [void]$ui.TxPlaceCombo.Items.Add($i) }
            $ui.TxPlaceCombo.Tag = $want
        }
        $root = if ($now.At) { [IO.Path]::GetPathRoot($now.At) } elseif ($now.Gone) { '?' } else { '' }
        $at = -1
        for ($i = 0; $i -lt $rows.Count; $i++) { if ($rows[$i].Root -ieq $root) { $at = $i } }
        if ($ui.TxPlaceCombo.SelectedIndex -ne $at) { $ui.TxPlaceCombo.SelectedIndex = $at }
        $ui.TxPlaceCombo.IsEnabled = -not $Running -and -not $script:ReadOnlyMode
        [Windows.Automation.AutomationProperties]::SetName($ui.TxPlaceCombo, $ui.TxPlaceLabel.Text)
    } finally { $script:PreparedSyncing = $false }
    $say = if ($now.Gone) { Get-PlaceText 'gone' @($now.Named) $Lang } elseif ($now.At) { Get-PlaceText 'about' @($now.At) $Lang } else { '' }
    if ($now.At) {
        if (([DateTime]::UtcNow - $script:PreparedOld.When).TotalSeconds -ge 20) { $lies = Get-TexturesAheadLocalInfo -Folder $usual; $script:PreparedOld = @{ When = [DateTime]::UtcNow; Bytes = [int64]$lies.Bytes + [int64]$lies.Beside } }   # (as it is, and packed)
        if ($script:PreparedOld.Bytes -ge 1GB) { $say = "$say $(Get-PlaceText 'old' @((Format-TxGB $script:PreparedOld.Bytes), $usual) $Lang)" }
    }
    $ui.TxPlaceSay.Text = $say
    $ui.TxPlaceSay.Visibility = if ($say) { 'Visible' } else { 'Collapsed' }
    return (-not $now.Gone)
}

# The player has chosen a drive ('' = the usual place). Nothing is prepared, moved or deleted by it.
function Set-PreparedDrive([string]$Root) {
    if ($script:ReadOnlyMode -or -not $script:PreparedPlaceOffered) { return }
    $lang = Get-AskLanguage
    if (($null -ne $script:TxJob -and -not $script:TxJob.Exited) -or (Test-TxGameRunning)) { Set-Status (Get-PlaceText 'err_busy' @() $lang); Show-TexturesAhead; return }
    $from = (Get-TxNativeContext).Folder
    $new = @{ At = ''; Mark = '' }
    if ($Root) {
        $new = New-PreparedPlace $Root $lang
        if (-not $new.At) { Set-Status $new.Why; Show-TexturesAhead; return }
        Copy-PreparedNotes $from (Join-Path $new.At 'textures-ahead')
    }
    try {
        $ini = Read-LauncherIni $script:SettingsDir
        if ($new.At) { $ini[$script:PreparedAtKey] = $new.At; $ini[$script:PreparedMarkKey] = $new.Mark } else { $ini.Remove($script:PreparedAtKey); $ini.Remove($script:PreparedMarkKey) }
        Write-LauncherIni $script:SettingsDir $ini
    } catch { Set-Status (Get-PlaceText 'err_write' @($script:SettingsDir, $_.Exception.GetBaseException().Message) $lang); Show-TexturesAhead; return }
    $script:PreparedNow = $null; $script:PreparedOld = @{ When = [DateTime]::MinValue; Bytes = [int64]0 }
    $script:TxStateLine = $null; $script:TxStateMute = $false; $script:TxLastDone = $null; $script:TxLastStopped = $null
    $script:TxLastHelps = $null; $script:TxLastFailed = ''; $script:TxConfirmKind = ''
    Set-Status (Get-PlaceText 'set' @((Get-TxNativeContext).Folder) $lang)
    Show-TexturesAhead
}
