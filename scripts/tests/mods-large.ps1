# Tests for large mods with one click (an entry approved in our own list): who gets the larger limits, the look at the free room before a
# download, a download that goes on after a broken connection (Range) or begins again, Cancel, progress in MB, streams in place of memory,
# and what launcher 4.2.4 makes of such an entry. The large zip is made up on the fly and served by a local server.
#   pwsh -NoProfile -File scripts\tests\mods-large.ps1 [-Work <folder>] [-All] [-Real] [-RealMB 600]   (powershell 5.1 too)
# Without -Real the launcher's limits are made small for the run, and the "large" zip has a few MB: the same code, in seconds.
# With -Real the limits are the launcher's own and the zip has -RealMB megabytes (more than 512): that takes about four times as much
# room in -Work and a minute or two. Never starts the game or any program, and stays inside its own folder.
param([string]$Work = '', [switch]$All, [switch]$Real, [int]$RealMB = 600)
$ErrorActionPreference = 'Stop'

# Guard: no program may ever be started (a mod's "Link textures.cmd" least of all).
$script:started = @()
function Start-Process { param([string]$FilePath, $ArgumentList) $script:started += $FilePath }
if ((Get-Command Start-Process).CommandType -ne 'Function') { Write-Host 'FAIL Start-Process guard missing'; exit 1 }

$scripts = Split-Path $PSScriptRoot -Parent
if (-not $Work) { $Work = [IO.Path]::GetTempPath() }
$root = Join-Path $Work ("mods-large-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}
$utf8 = New-Object Text.UTF8Encoding($false)
$listener = $null; $srvPs = $null; $srvRs = $null

# A zip written as a stream: each file is $Bytes of one block of chance (stored, so the zip is as large as what it holds) or of zeros
# (packed, so a small zip unpacks to much). Nothing larger than the block is ever in memory.
function New-StreamedZip([string]$ZipPath, [object[]]$Files, [byte[]]$Block) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($ZipPath))
    $fs = [IO.File]::Create($ZipPath)
    try {
        $za = New-Object IO.Compression.ZipArchive($fs, [IO.Compression.ZipArchiveMode]::Create, $false)
        try {
            $zeros = New-Object byte[] $Block.Length
            $nth = 0
            foreach ($f in $Files) {
                $nth++
                $level = if ($f.Zeros) { [IO.Compression.CompressionLevel]::Fastest } else { [IO.Compression.CompressionLevel]::NoCompression }
                $es = $za.CreateEntry([string]$f.Name, $level).Open()
                try {
                    # (Not "$from = if ...": an if hands an array on piece by piece, a megabyte of single bytes.)
                    $from = $Block
                    if ($f.Zeros) { $from = $zeros }
                    # (Each file begins with its own number: no two are the same.)
                    $head = [BitConverter]::GetBytes([int]$nth)
                    [int64]$left = [int64]$f.Bytes
                    if (-not $f.Zeros -and $left -ge 4) { $es.Write($head, 0, 4); $left -= 4 }
                    while ($left -gt 0) {
                        $n = [int][Math]::Min([int64]$from.Length, $left)
                        $es.Write($from, 0, $n)
                        $left -= $n
                    }
                } finally { $es.Dispose() }
            }
        } finally { $za.Dispose() }
    } finally { $fs.Dispose() }
}

try {
    [void][IO.Directory]::CreateDirectory($root)
    foreach ($f in 'launcher-mods.ps1', 'tests\mods-large.ps1') {
        $errors = $null
        $null = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts $f), [ref]$null, [ref]$errors)
        Test-That (-not $errors.Count -and [IO.File]::ReadAllText((Join-Path $scripts $f)) -notmatch '[^\x00-\x7F]') "$f parses cleanly and is ASCII only"
    }
    . (Join-Path $scripts 'launcher-mods.ps1')
    $ownLimits = "$BrowseModsDownloadMaxBytes/$BrowseModsZipMaxBytes/$BrowseModsZipMaxFiles and $BrowseModsApprovedDownloadMaxBytes/$BrowseModsApprovedZipMaxBytes/$BrowseModsApprovedZipMaxFiles"
    Test-That ($BrowseModsDownloadMaxBytes -eq 512MB -and $BrowseModsZipMaxBytes -eq 512MB -and $BrowseModsZipMaxFiles -eq 500 -and $BrowseModsApprovedDownloadMaxBytes -eq 2GB -and $BrowseModsApprovedZipMaxBytes -eq 3GB -and $BrowseModsApprovedZipMaxFiles -eq 5000) "the launcher's limits: 512 MB, 512 MB and 500 files; for what we approved 2 GB, 3 GB and 5000 files ($ownLimits)"

    # Launcher 4.2.4, word for word, on an entry of the real size (862 MB, 1.1 GB unpacked): the list is read by the launcher's own limits.
    $kzRel = { param([int64]$Size, [int64]$Unpacked) @{ type = 'github'; repo = 'kziox/real'; tag = 'v3.3.2'; asset = '^kziox-real\.zip$'; sha256 = ('5a' * 32); size = $Size; unpacked = $Unpacked } }
    $kzRules = @(@{ from = 'scripts/**'; to = 'vise/scripts' }, @{ from = 'mods/**'; to = 'vise/mods' }, @{ from = 'plugins/**'; to = 'vise/plugins' })
    $kzEntry = { param($Source, [bool]$Approved) $e = @{ id = 'kziox-real'; name = 'KZIOX Real'; author = 'Kziox'; summary = 'Lighting, reworked.'; category = 'graphics'; source = $Source; needs = @('vise'); install = $kzRules; works = 'tested' }; if ($Approved) { $e.approved = $true }; $e }
    $kzLink = { param($One) @{ type = 'link'; url = 'https://example.org/kziox-real'; oneclick = $One } }
    $kzList = { param($Entry) @{ version = 1; updated = '2026-12-31'; mods = @($Entry, @{ id = 'other'; name = 'Other'; author = 'a'; summary = 'Another mod.'; category = 'tools'; source = @{ type = 'link'; url = 'https://example.org/other' }; works = 'unsure' }) } | ConvertTo-Json -Depth 8 }
    $kzOf = { param($Read) @($Read.Catalog.Mods | Where-Object { $_.Id -ceq 'kziox-real' })[0] }
    $old = { param([string]$Json) . (Join-Path $scripts 'tests\mods-catalog-reader-424.ps1'); ConvertFrom-ModsCatalog $Json }
    $realJson = & $kzList (& $kzEntry (& $kzLink (& $kzRel 862MB 1100MB)) $true)
    $realBare = & $kzList (& $kzEntry (& $kzRel 862MB 1100MB) $true)
    $r1 = ConvertFrom-ModsCatalog $realJson $true; $m1 = & $kzOf $r1
    Test-That ($r1.Ok -and $m1.OneClick -and $m1.Approved -and $m1.Source.Type -ceq 'github' -and $m1.Size -eq 862MB -and $m1.Source.Unpacked -eq 1100MB -and $m1.Source.Url -ceq 'https://example.org/kziox-real') "862 MB, approved in our own list: one click ($($r1.Error))"
    $r2 = ConvertFrom-ModsCatalog $realJson $false; $m2 = & $kzOf $r2
    Test-That ($r2.Ok -and $r2.Catalog.Mods.Count -eq 2 -and -not $m2.OneClick -and -not $m2.Approved -and $m2.Source.Type -ceq 'link') "the same entry in a list that did not come from our address: a link, and the list stays ($($r2.Error))"
    $r3 = ConvertFrom-ModsCatalog (& $kzList (& $kzEntry (& $kzLink (& $kzRel 862MB 1100MB)) $false)) $true; $m3 = & $kzOf $r3
    Test-That ($r3.Ok -and -not $m3.OneClick -and $m3.Source.Type -ceq 'link') '862 MB without "approved": a link, today''s limit holds'
    $r4 = ConvertFrom-ModsCatalog (& $kzList (& $kzEntry (& $kzLink (& $kzRel (2GB + 1) 1100MB)) $true)) $true; $m4 = & $kzOf $r4
    Test-That ($r4.Ok -and -not $m4.OneClick -and $m4.Source.Type -ceq 'link') 'above 2 GB even what we approved stays a link'
    $r5 = ConvertFrom-ModsCatalog $realBare $true
    $r6 = ConvertFrom-ModsCatalog $realBare $false
    $r7 = ConvertFrom-ModsCatalog (& $kzList (& $kzEntry (& $kzRel 862MB 1100MB) $false)) $true
    Test-That ($r5.Ok -and (& $kzOf $r5).OneClick -and -not $r6.Ok -and -not $r7.Ok) "said without the link: fine when approved in our own list, and as wrong as ever in any other ($($r6.Error))"
    $o1 = & $old $realJson; $o2 = & $old $realBare
    Test-That ($o1.Ok -and $o1.Catalog.Mods.Count -eq 2 -and (& $kzOf $o1).Source.Type -ceq 'link' -and -not (& $kzOf $o1).OneClick) "launcher 4.2.4 reads the list with that entry whole, and shows it as a link ($($o1.Error))"
    Test-That (-not $o2.Ok -and $o2.Error -like '*Invalid size*') "launcher 4.2.4 gives up the whole list for 862 MB said without the link, which is why it is said inside one ($($o2.Error))"

    # The room on the drives.
    # (A block run inside a function sees that function's variables first, so these have names of their own.)
    $driveRoom = @{ 'C:\' = [int64]3GB; 'D:\' = [int64]100GB }
    $freeOf = { param($asked) if ($driveRoom.ContainsKey($asked)) { $driveRoom[$asked] } else { throw 'no such drive' } }
    $rm1 = Test-BrowseModRoom -Stage 'D:\data\staging' -Targets @('D:\game\VISE', 'D:\game\mods') -DownloadBytes 862MB -UnpackedBytes 1100MB -FreeOf $freeOf
    $rm2 = Test-BrowseModRoom -Stage 'C:\data\staging' -Targets @('D:\game\VISE') -DownloadBytes 862MB -UnpackedBytes 1100MB -FreeOf $freeOf
    $driveRoom['C:\'] = [int64](862MB + 1100MB + 255MB)
    $rm3 = Test-BrowseModRoom -Stage 'C:\data\staging' -Targets @('D:\game\VISE') -DownloadBytes 862MB -UnpackedBytes 1100MB -FreeOf $freeOf
    $driveRoom['C:\'] = [int64]3GB; $driveRoom['D:\'] = [int64](1100MB + 255MB)
    $rm4 = Test-BrowseModRoom -Stage 'C:\data\staging' -Targets @('D:\game\VISE') -DownloadBytes 862MB -UnpackedBytes 1100MB -FreeOf $freeOf
    $rm5 = Test-BrowseModRoom -Stage 'Q:\data\staging' -Targets @('\\server\share\VISE') -DownloadBytes 862MB -UnpackedBytes 1100MB -FreeOf $freeOf
    $driveRoom['C:\'] = [int64]30MB
    $rm6 = Test-BrowseModRoom -Stage 'C:\data\staging' -Targets @('C:\game\mods') -DownloadBytes 13MB -UnpackedBytes 0 -FreeOf $freeOf
    $rm7 = Test-BrowseModRoom -Stage 'C:\data\staging' -Targets @('C:\game\mods') -DownloadBytes 16MB -UnpackedBytes 0 -FreeOf $freeOf
    Test-That ($rm1.Ok -and $rm2.Ok -and -not $rm3.Ok -and $rm3.Drive -ceq 'C:' -and $rm3.Need -eq (862MB + 1100MB + 256MB) -and -not $rm4.Ok -and $rm4.Drive -ceq 'D:' -and $rm4.Need -eq (1100MB + 256MB)) "room: download + unpacked + 256 MB where the staging folder is, unpacked + 256 MB on another drive of the mod folders ($($rm3.Drive) $($rm3.Need); $($rm4.Drive) $($rm4.Need))"
    Test-That ($rm5.Ok -and $rm6.Ok -and -not $rm7.Ok) 'room: a drive that cannot be asked counts as roomy, and a small mod needs no 256 MB beside it'

    # ---- From here on the launcher's limits are made small for the run, unless -Real ----
    if (-not $Real) {
        $BrowseModsDownloadMaxBytes = [int64]1MB; $BrowseModsZipMaxBytes = [int64]2MB; $BrowseModsZipMaxFiles = 20
        $BrowseModsApprovedDownloadMaxBytes = [int64]32MB; $BrowseModsApprovedZipMaxBytes = [int64]48MB; $BrowseModsApprovedZipMaxFiles = 400
        $BrowseModsKeepPartBytes = [int64]256KB; $BrowseModsRoomReserveBytes = [int64]1MB
    }
    $BrowseModsRetryPauseMs = 40

    $game = Join-Path $root 'game'
    $state = @{ Folder = (Join-Path $game 'mods'); Vise = (Join-Path $game 'VISE') }
    $stage = Join-Path $root 'data\mods-staging'
    $srvDir = Join-Path $root 'server'
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    $block = New-Object byte[] 1MB; $rng.GetBytes($block)

    # The made-up large mod: three folders for VISE's folder, and the extra step nobody may run.
    $files = New-Object Collections.Generic.List[object]
    $texBytes = if ($Real) { [int64]15MB } else { [int64]150KB }
    $texCount = if ($Real) { [int][Math]::Ceiling(($RealMB - 32) / 15.0) } else { 30 }
    $files.Add(@{ Name = 'Link textures.cmd'; Bytes = 64 }); $files.Add(@{ Name = 'install.bat'; Bytes = 64 }); $files.Add(@{ Name = 'readme.txt'; Bytes = 2000 })
    $files.Add(@{ Name = 'scripts/kziox.luau'; Bytes = 50KB })
    foreach ($i in 1..20) { $files.Add(@{ Name = ('scripts/lib/part-{0:D2}.luau' -f $i); Bytes = 50KB }) }
    foreach ($i in 1..$texCount) { $files.Add(@{ Name = ('mods/textures/ground/tex-{0:D3}.dgtex' -f $i); Bytes = $texBytes }) }
    $files.Add(@{ Name = 'plugins/kz-filter.asi'; Bytes = $(if ($Real) { 30MB } else { 300KB }) }); $files.Add(@{ Name = 'plugins/kz-filter.ini'; Bytes = 1000 })
    $wanted = @($files | Where-Object { $_.Name -match '^(scripts|mods|plugins)/' })
    $zip = Join-Path $srvDir 'kziox-real.zip'
    $sw = [Diagnostics.Stopwatch]::StartNew()
    New-StreamedZip $zip $files.ToArray() $block
    $zipSize = (New-Object IO.FileInfo($zip)).Length
    $zipSha = Get-FileSha256Hex $zip
    $unpacked = [int64]0; foreach ($f in $files) { $unpacked += [int64]$f.Bytes }
    Write-Host ("the made-up zip: {0:N1} MB, {1} files, {2:N1} MB unpacked, written and hashed in {3:N1} s (PS {4})" -f ($zipSize / 1MB), $files.Count, ($unpacked / 1MB), $sw.Elapsed.TotalSeconds, $PSVersionTable.PSVersion)
    Test-That ($zipSize -gt $BrowseModsDownloadMaxBytes -and $unpacked -gt $BrowseModsZipMaxBytes -and $zipSize -le $BrowseModsApprovedDownloadMaxBytes -and $unpacked -le $BrowseModsApprovedZipMaxBytes -and ($Real -or $files.Count -gt $BrowseModsZipMaxFiles)) "the zip is above every limit of an ordinary mod and inside those of an approved one ($zipSize bytes, $unpacked unpacked, $($files.Count) files)"

    # A small zip that unpacks to more than an ordinary mod may, one with too many files, and a small ordinary mod.
    $bomb = Join-Path $srvDir 'bomb.zip'
    New-StreamedZip $bomb @(@{ Name = 'scripts/zeros.luau'; Bytes = ([int64]$BrowseModsZipMaxBytes + 64KB); Zeros = $true }) $block
    $many = Join-Path $srvDir 'many.zip'
    New-StreamedZip $many @(1..($BrowseModsZipMaxFiles + 1) | ForEach-Object { @{ Name = "scripts/f$_.luau"; Bytes = 8 } }) $block
    $small = Join-Path $srvDir 'small.zip'
    New-StreamedZip $small @(@{ Name = 'scripts/small.luau'; Bytes = 100KB }) $block

    # The local server: files as streams, ranges, and connections that break (Drops: at that byte of the file, one request each) or
    # fall silent (Stalls), or break at that byte every time (BreakAt). What was asked stands in the log as "path range".
    $tcp = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, 0)
    $tcp.Start(); $port = $tcp.LocalEndpoint.Port; $tcp.Stop()
    $baseUrl = "http://127.0.0.1:$port"
    $routes = [hashtable]::Synchronized(@{})
    $log = [Collections.ArrayList]::Synchronized((New-Object Collections.ArrayList)); $routes['#log'] = $log
    $serve = {
        param([string]$Repo, [string]$Name, [string]$File)
        $routes["/repos/$Repo/releases/tags/v1"] = @{ Bytes = $utf8.GetBytes((@{ assets = @(@{ name = $Name; browser_download_url = "$baseUrl/dl/$Name" }) } | ConvertTo-Json -Depth 4)) }
        $routes["/dl/$Name"] = [hashtable]::Synchronized(@{ File = $File; Drops = [Collections.ArrayList]::Synchronized((New-Object Collections.ArrayList)); Stalls = [Collections.ArrayList]::Synchronized((New-Object Collections.ArrayList)); NoRange = $false; SlowMs = 0; BreakAt = [int64]-1 })
        return $routes["/dl/$Name"]
    }
    $kz = & $serve 'kziox/real' 'kziox-real.zip' $zip
    $null = & $serve 't/bomb' 'bomb.zip' $bomb; $null = & $serve 't/many' 'many.zip' $many; $sm = & $serve 't/small' 'small.zip' $small
    $listener = New-Object Net.HttpListener
    $listener.Prefixes.Add("$baseUrl/")
    $listener.Start()
    $srvRs = [Management.Automation.Runspaces.RunspaceFactory]::CreateRunspace(); $srvRs.Open()
    $srvPs = [PowerShell]::Create(); $srvPs.Runspace = $srvRs
    [void]$srvPs.AddScript({
        param($lis, $map)
        while ($lis.IsListening) {
            try { $ctx = $lis.GetContext() } catch { break }
            try {
                $p = $ctx.Request.Url.AbsolutePath
                $r = $ctx.Response
                $range = [string]$ctx.Request.Headers['Range']
                [void]$map['#log'].Add(("$p $range").Trim())
                $it = $map[$p]
                if ($null -eq $it) { $r.StatusCode = 404; $r.Close(); continue }
                if ($it.Bytes) { $r.StatusCode = 200; $r.ContentType = 'application/json'; $r.ContentLength64 = $it.Bytes.Length; $r.OutputStream.Write($it.Bytes, 0, $it.Bytes.Length); $r.OutputStream.Close(); continue }
                $len = (New-Object IO.FileInfo($it.File)).Length
                $from = [int64]0
                if ($range -match '^bytes=(\d+)-$' -and -not $it.NoRange) {
                    $from = [int64]$Matches[1]
                    if ($from -ge $len) { $r.StatusCode = 416; $r.Close(); continue }
                    $r.StatusCode = 206
                    $r.AddHeader('Content-Range', "bytes $from-$($len - 1)/$len")
                } else { $r.StatusCode = 200 }
                $r.ContentType = 'application/octet-stream'
                $r.ContentLength64 = $len - $from
                $dropAt = [int64]-1; $stallAt = [int64]-1
                if ($it.Drops.Count) { $dropAt = [int64]$it.Drops[0]; $it.Drops.RemoveAt(0) } elseif ($it.BreakAt -ge 0) { $dropAt = [int64]$it.BreakAt }
                if ($it.Stalls.Count) { $stallAt = [int64]$it.Stalls[0]; $it.Stalls.RemoveAt(0) }
                $fs = [IO.File]::OpenRead($it.File)
                $broke = $false
                try {
                    $fs.Position = $from
                    $buf = New-Object byte[] 65536
                    $sent = $from
                    while ($true) {
                        $n = $fs.Read($buf, 0, $buf.Length)
                        if ($n -le 0) { break }
                        if ($dropAt -ge 0 -and $sent + $n -gt $dropAt) {
                            $n = [int][Math]::Max([int64]0, $dropAt - $sent)
                            if ($n -gt 0) { $r.OutputStream.Write($buf, 0, $n); $r.OutputStream.Flush(); Start-Sleep -Milliseconds 150 }
                            $r.Abort(); $broke = $true
                            break
                        }
                        if ($stallAt -ge 0 -and $sent + $n -gt $stallAt) { $r.OutputStream.Flush(); Start-Sleep -Milliseconds 900; $stallAt = [int64]-1 }
                        $r.OutputStream.Write($buf, 0, $n)
                        $sent += $n
                        if ($it.SlowMs) { $r.OutputStream.Flush(); Start-Sleep -Milliseconds $it.SlowMs }
                    }
                } finally { $fs.Dispose() }
                if (-not $broke) { $r.OutputStream.Close() }
            } catch { try { $ctx.Response.Abort() } catch { } }
        }
    }).AddArgument($listener).AddArgument($routes)
    $null = $srvPs.BeginInvoke()

    $mk = {
        param([string]$Id, [string]$Repo, [string]$Name, [string]$Sha, [int64]$Sz, [bool]$Approved, $Install = @(@{ From = 'scripts/**'; To = 'vise/scripts' }, @{ From = 'mods/**'; To = 'vise/mods' }, @{ From = 'plugins/**'; To = 'vise/plugins' }), [int64]$Unpacked = 0)
        return [pscustomobject]@{
            Id = $Id; Name = $Id; Author = 'tester'; Summary = 'Test mod.'; Description = 'Test mod description.'; Category = 'graphics'; Homepage = ''; Licence = 'none stated'
            Source = @{ Type = 'github'; Repo = $Repo; Asset = "^$([regex]::Escape($Name))`$"; Tag = 'v1'; Sha256 = $Sha; Size = $Sz; Unpacked = $Unpacked }
            Tag = 'v1'; Size = $Sz; Needs = @('vise'); Install = $Install; Ini = @(); Works = 'tested'; Why = ''; Notes = ''; Popularity = 1; Pinned = $true; Approved = $Approved; Image = ''; Date = '2026-12-31'; OneClick = $true
        }
    }
    $says = New-Object Collections.Generic.List[string]
    $script:phase = ''; $script:ticks = 0
    $note = { param($s, $p, $t) $script:phase = [string]$s; $says.Add("$s|$p|$t") }
    $install = { param($Mod, [scriptblock]$Stop = $null, [scriptblock]$Room = $null) $says.Clear(); $script:phase = ''; $script:ticks = 0; Install-BrowseMod -Mod $Mod -State $state -StagingBaseDir $stage -ApiBaseUrl $baseUrl -WebBaseUrl $baseUrl -TestHosts @('127.0.0.1') -OnProgress $note -ShouldStop $Stop -FreeRoom $Room }
    $dls = { @($log | Where-Object { $_ -like '/dl/*' }) }
    $left = { @(if ([IO.Directory]::Exists($stage)) { [IO.Directory]::GetFileSystemEntries($stage) }) }
    $there = { @(@(if ([IO.Directory]::Exists($game)) { [IO.Directory]::GetFiles($game, '*', 'AllDirectories') }) | Where-Object { $_ -notlike '*\.launcher-installed.json' }) }
    $gone = { param([string]$Id) if ((Read-InstalledBrowseMods $state).Installed.ContainsKey($Id)) { $null = Remove-BrowseMod -ModId $Id -State $state }; foreach ($d in @(if ([IO.Directory]::Exists($game)) { [IO.Directory]::GetDirectories($game, 'removed-*', 'AllDirectories') })) { [IO.Directory]::Delete($d, $true) } }
    $kzMod = & $mk 'kziox-real' 'kziox/real' 'kziox-real.zip' $zipSha $zipSize $true @(@{ From = 'scripts/**'; To = 'vise/scripts' }, @{ From = 'mods/**'; To = 'vise/mods' }, @{ From = 'plugins/**'; To = 'vise/plugins' }) $unpacked
    $mem0 = [Diagnostics.Process]::GetCurrentProcess().PeakWorkingSet64

    # ---- Who gets the larger limits ----
    $log.Clear()
    $rNot = & $install (& $mk 'not-approved' 'kziox/real' 'kziox-real.zip' $zipSha $zipSize $false)
    Test-That (-not $rNot.Ok -and $rNot.Error -like '*larger than the launcher allows*' -and -not (& $dls).Count -and -not (& $there).Count) "the same zip as a mod that is not approved: refused before a byte of it is fetched ($($rNot.Error))"
    $rBomb = & $install (& $mk 'bomb' 't/bomb' 'bomb.zip' (Get-FileSha256Hex $bomb) (New-Object IO.FileInfo($bomb)).Length $false)
    $rMany = & $install (& $mk 'many' 't/many' 'many.zip' (Get-FileSha256Hex $many) (New-Object IO.FileInfo($many)).Length $false)
    Test-That (-not $rBomb.Ok -and $rBomb.Error -like '*maximum unpacked size*' -and -not $rMany.Ok -and $rMany.Error -like '*maximum file count*' -and -not (& $there).Count -and -not (& $left).Count) "an ordinary mod keeps today's limits for what it unpacks to and for its files ($($rBomb.Error) / $($rMany.Error))"
    $rManyOk = & $install (& $mk 'many' 't/many' 'many.zip' (Get-FileSha256Hex $many) (New-Object IO.FileInfo($many)).Length $true)
    Test-That ($rManyOk.Ok -and @(& $there).Count -eq ($BrowseModsZipMaxFiles + 1)) "the same zip of $($BrowseModsZipMaxFiles + 1) files as an approved mod is installed ($($rManyOk.Error))"
    & $gone 'many'

    # ---- No room: said before the download begins ----
    $log.Clear()
    $tight = { param($asked) [int64]($zipSize + $unpacked) }
    $rRoom = & $install $kzMod $null $tight
    $drive = ([IO.Path]::GetPathRoot($stage)).TrimEnd('\').ToUpperInvariant()
    $needMb = [int64][Math]::Ceiling(($zipSize + $unpacked + [Math]::Min([int64]$BrowseModsRoomReserveBytes, $zipSize + $unpacked)) / 1MB)
    Test-That (-not $rRoom.Ok -and $rRoom.NoRoom -and $rRoom.Error -ceq (Get-BrowseModsText 'no_room' @($drive, $needMb, [int64][Math]::Floor(($zipSize + $unpacked) / 1MB))) -and -not (& $dls).Count -and -not (& $there).Count) "too little room for download, unpacked files and reserve: said in MB before the download begins ($($rRoom.Error))"

    # ---- A connection that breaks once: the download goes on from where it was ----
    $log.Clear(); [void]$kz.Drops.Add([int64]($zipSize / 3))
    $sw.Restart()
    $rOk = & $install $kzMod
    $took = $sw.Elapsed.TotalSeconds
    $asked = @(& $dls)
    $rangeAt = if ($asked.Count -ge 2 -and $asked[1] -match 'bytes=(\d+)-$') { [int64]$Matches[1] } else { [int64]-1 }
    Test-That ($rOk.Ok -and $asked.Count -eq 2 -and $asked[0] -ceq '/dl/kziox-real.zip' -and $rangeAt -gt 0 -and $rangeAt -le [int64]($zipSize / 3)) "a broken connection: the rest is asked for with Range and the mod is installed ($($rOk.Error); asked: $($asked -join ', '); $([int]$took) s)"
    $on = @(& $there)
    $rel = @($on | ForEach-Object { $_.Substring($game.Length + 1).Replace('\', '/') } | Sort-Object)
    $want = @($wanted | ForEach-Object { 'VISE/' + $_.Name } | Sort-Object)
    Test-That (($rel -join '|') -ceq ($want -join '|')) "scripts, mods and plugins are in VISE's folder, all $($want.Count) files and nothing else ($($rel.Count) there)"
    Test-That (-not @($on | Where-Object { $_ -match '(?i)\.(cmd|bat)$' }).Count -and -not $script:started.Count) 'its "Link textures.cmd" is neither copied nor run'
    $man = Read-InstalledBrowseMods $state
    $recs = @($man.Installed['kziox-real'].files)
    $one = @($recs | Where-Object { $_.rel -eq 'plugins\kz-filter.asi' })[0]
    Test-That ($recs.Count -eq $want.Count -and -not @($recs | Where-Object { -not $_.mtime -or $null -eq $_.size -or $_.sha256 -notmatch '^[0-9a-f]{64}$' }).Count -and $one.sha256 -ceq (Get-FileSha256Hex (Join-Path $state.Vise 'plugins\kz-filter.asi'))) 'the list of what was installed has the SHA-256, the size and the time of every file'
    Test-That (-not (& $left).Count) "nothing is left in the staging folder ($((& $left) -join ', '))"
    $mbSays = @($says | Where-Object { $_ -match '^download\|\d+\|Downloading kziox-real: \d+ of \d+ MB$' })
    $pcts = @($says | ForEach-Object { [int]($_ -split '\|')[1] })
    $sorted = @($pcts | Sort-Object)
    Test-That ($mbSays.Count -ge 1 -and ($pcts -join ',') -ceq ($sorted -join ',') -and ($says -join "`n") -match '(?m)^place\|95\|' -and $says[$says.Count - 1] -like 'done|100|*') "the progress says megabytes while the file comes, and never goes back ($($mbSays.Count) times; last: $($mbSays | Select-Object -Last 1))"

    # The page shows an installed mod without reading it again - until a file is another one.
    $script:hashed = 0
    $realHash = ${function:Get-FileSha256Hex}
    function Get-FileSha256Hex([string]$Path) { $script:hashed++; & $realHash $Path }
    $st1 = Get-BrowseModInstallStatus 'kziox-real' 'v1' $man $state
    $h1 = $script:hashed
    [IO.File]::AppendAllText((Join-Path $state.Vise 'scripts\kziox.luau'), '-- mine')
    $st2 = Get-BrowseModInstallStatus 'kziox-real' 'v1' $man $state
    $h2 = $script:hashed - $h1
    $oldMan = Read-InstalledBrowseMods $state
    foreach ($f in @($oldMan.Installed['kziox-real'].files)) { $f.Remove('size'); $f.Remove('mtime') }
    $script:hashed = 0
    $st3 = Get-BrowseModInstallStatus 'kziox-real' 'v1' $oldMan $state
    $h3 = $script:hashed
    ${function:Get-FileSha256Hex} = $realHash
    Test-That ($st1.Installed -and $st1.Enabled -and -not $st1.ChangedByYou -and $h1 -eq 0) "the state of the installed mod is known without reading one of its files ($h1 read)"
    Test-That ($st2.ChangedByYou -and ($st2.ChangedFiles -join ',') -ceq 'scripts\kziox.luau' -and $h2 -eq 1) "a file the player changed is found, and only that one is read ($h2 read: $($st2.ChangedFiles -join ','))"
    Test-That ($st3.ChangedByYou -and $h3 -eq $want.Count) "a list written by an older launcher (no sizes) is read the old way, file by file ($h3 read)"

    # Off and on again, and removed: the same files.
    $off = Set-BrowseModEnabled 'kziox-real' $false $state
    $offSt = Get-BrowseModInstallStatus 'kziox-real' 'v1' (Read-InstalledBrowseMods $state) $state
    $onAgain = Set-BrowseModEnabled 'kziox-real' $true $state
    $onSt = Get-BrowseModInstallStatus 'kziox-real' 'v1' (Read-InstalledBrowseMods $state) $state
    Test-That ($off.Ok -and -not $offSt.Enabled -and $onAgain.Ok -and $onSt.Enabled -and (@(& $there | ForEach-Object { $_.Substring($game.Length + 1).Replace('\', '/') } | Sort-Object) -join '|') -ceq ($want -join '|')) 'the large mod is switched off and on again with all its files'
    & $gone 'kziox-real'
    Test-That (-not (& $there).Count) "and removed with all of them ($(@(& $there).Count) left)"
    if ($Real) {
        $grew = ([Diagnostics.Process]::GetCurrentProcess().PeakWorkingSet64 - $mem0) / 1MB
        Test-That ($grew -lt 300) ("a zip of {0:N0} MB was fetched, checked, unpacked and hashed with {1:N0} MB more memory at the most (this process serves it, too)" -f ($zipSize / 1MB), $grew)
    }

    # ---- A server that gives no ranges: once more from the first byte ----
    $log.Clear(); $kz.NoRange = $true; [void]$kz.Drops.Add([int64]($zipSize / 2))
    $rNo = & $install $kzMod
    $asked = @(& $dls)
    Test-That ($rNo.Ok -and $asked.Count -eq 2 -and $asked[1] -match 'bytes=\d+-$' -and (Get-FileSha256Hex (Join-Path $state.Vise 'plugins\kz-filter.asi')) -ceq $one.sha256) "a server without ranges sends the whole file again, and that is what is installed ($($rNo.Error); asked: $($asked -join ', '))"
    $kz.NoRange = $false; & $gone 'kziox-real'

    # ---- A connection that stays broken: the piece is kept, and the next try goes on from it ----
    $log.Clear(); $kz.BreakAt = [int64]($zipSize / 2)
    $rBroken = & $install $kzMod
    $part = @(& $left | Where-Object { $_ -like '*\part-kziox-real-*.bin' })
    $partLen = if ($part.Count -eq 1) { (New-Object IO.FileInfo($part[0])).Length } else { [int64]-1 }
    Test-That (-not $rBroken.Ok -and $rBroken.Offline -and -not $rBroken.Cancelled -and $part.Count -eq 1 -and $partLen -ge $BrowseModsKeepPartBytes -and $partLen -le [int64]($zipSize / 2) -and @(& $left).Count -eq 1 -and -not (& $there).Count -and @(& $dls).Count -ge 5) "a connection that stays broken: after four tries in a row without a new byte it gives up, says so, and keeps the piece ($($rBroken.Error); $partLen bytes kept; $(@(& $dls).Count) requests)"
    $log.Clear(); $kz.BreakAt = [int64]-1
    $rGoOn = & $install $kzMod
    $asked = @(& $dls)
    $first = @($says | Where-Object { $_ -like 'download|*' })[0]
    Test-That ($rGoOn.Ok -and $asked.Count -eq 1 -and $asked[0] -ceq "/dl/kziox-real.zip bytes=$partLen-" -and -not (& $left).Count -and (Get-FileSha256Hex (Join-Path $state.Vise 'plugins\kz-filter.asi')) -ceq $one.sha256) "the next try asks only for what is missing and installs the mod ($($rGoOn.Error); asked: $($asked -join ', '); first said: $first)"
    & $gone 'kziox-real'

    # ---- A kept piece that is not a piece of this file: found by the SHA-256, and fetched once more from nothing ----
    $log.Clear(); $kz.BreakAt = [int64]($zipSize / 2)
    $null = & $install $kzMod
    $part = @(& $left | Where-Object { $_ -like '*\part-kziox-real-*.bin' })
    $fs = [IO.File]::Open($part[0], [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite)
    try { $fs.Position = 4096; $fs.Write((New-Object byte[] 512), 0, 512) } finally { $fs.Dispose() }
    $log.Clear(); $kz.BreakAt = [int64]-1
    $rMend = & $install $kzMod
    $asked = @(& $dls)
    Test-That ($rMend.Ok -and $asked.Count -eq 2 -and $asked[0] -match 'bytes=\d+-$' -and $asked[1] -ceq '/dl/kziox-real.zip' -and -not (& $left).Count) "a kept piece with wrong bytes in it: the check finds it, and the file is fetched once more from its first byte ($($rMend.Error); asked: $($asked -join ', '))"
    & $gone 'kziox-real'

    # ---- A wrong file is a wrong file, however it came ----
    $log.Clear()
    $rWrong = & $install (& $mk 'kziox-real' 'kziox/real' 'kziox-real.zip' ('0' * 64) $zipSize $true)
    Test-That (-not $rWrong.Ok -and $rWrong.HashMismatch -and @(& $dls).Count -eq 1 -and -not (& $left).Count -and -not (& $there).Count) "a wrong SHA-256 installs nothing, keeps nothing and does not fetch twice ($($rWrong.Error))"

    # ---- A small download that breaks is not kept ----
    $log.Clear(); $sm.BreakAt = [int64]40KB
    $smMod = & $mk 'small' 't/small' 'small.zip' (Get-FileSha256Hex $small) (New-Object IO.FileInfo($small)).Length $false
    $rSmall = & $install $smMod
    $sm.BreakAt = [int64]-1
    Test-That (-not $rSmall.Ok -and $rSmall.Offline -and -not (& $left).Count) "a small download that breaks off begins again next time: nothing is kept ($($rSmall.Error))"

    # ---- No limit in time while bytes come; a server that falls silent is a broken connection ----
    $BrowseModsStallMs = 300
    $log.Clear(); $sm.SlowMs = 400 * 0 + 120
    $sw.Restart(); $rSlow = & $install $smMod; $slowTook = $sw.ElapsedMilliseconds
    $sm.SlowMs = 0; & $gone 'small'
    Test-That ($rSlow.Ok -and $slowTook -gt 300 -and @(& $dls).Count -eq 1) "a download that takes longer than the time allowed without a byte is not cut off while bytes come ($slowTook ms with 300 ms allowed; $($rSlow.Error))"
    $log.Clear(); [void]$sm.Stalls.Add([int64]70KB)
    $rStall = & $install $smMod
    $asked = @(& $dls)
    Test-That ($rStall.Ok -and $asked.Count -ge 2 -and $asked[-1] -match 'bytes=\d+-$') "a server that falls silent is left after 300 ms, and the rest is asked for again ($($rStall.Error); asked: $($asked -join ', '))"
    & $gone 'small'
    $BrowseModsStallMs = 60000

    # ---- Cancel: while the file comes, and while it is unpacked ----
    $log.Clear(); $kz.SlowMs = if ($Real) { 1 } else { 25 }
    $sw.Restart()
    $rStop = & $install $kzMod { $script:ticks++; $script:ticks -ge 3 }
    $stopTook = $sw.ElapsedMilliseconds
    $kz.SlowMs = 0
    $mbSays = @($says | Where-Object { $_ -match '^download\|\d+\|Downloading kziox-real: \d+ of \d+ MB$' })
    Test-That (-not $rStop.Ok -and $rStop.Cancelled -and $rStop.Error -ceq (Get-BrowseModsText 'cancelled') -and -not (& $left).Count -and -not (& $there).Count -and -not @($says | Where-Object { $_ -like 'verify|*' }).Count) "Cancel while the file comes: it stops, and nothing is kept or installed ($($rStop.Error) after $stopTook ms and $($script:ticks) looks)"
    Test-That ($mbSays.Count -ge 2 -and ($mbSays[0] -cne $mbSays[-1])) "and until then the megabytes were said as they came ($($mbSays.Count) times: $($mbSays[0]) ... $($mbSays[-1]))"
    $log.Clear()
    $rStop2 = & $install $kzMod { $script:phase -ceq 'unpack' }
    Test-That (-not $rStop2.Ok -and $rStop2.Cancelled -and -not (& $left).Count -and -not (& $there).Count -and -not @($says | Where-Object { $_ -like 'place|*' }).Count) "Cancel while it is unpacked: nothing reaches the mod's folders ($($rStop2.Error))"

    # ---- One file that goes to two places, and a second install over the first ----
    $twice = @(@{ From = 'plugins/kz-filter.ini'; To = 'vise/plugins' }, @{ From = 'plugins/kz-filter.ini'; To = 'mods/kz' }, @{ From = 'scripts/**'; To = 'vise/scripts' })
    $twMod = & $mk 'kziox-real' 'kziox/real' 'kziox-real.zip' $zipSha $zipSize $true $twice
    $rTw1 = & $install $twMod
    $rTw2 = & $install $twMod
    $twMan = (Read-InstalledBrowseMods $state).Installed['kziox-real']
    Test-That ($rTw1.Ok -and $rTw2.Ok -and [IO.File]::Exists((Join-Path $state.Vise 'plugins\kz-filter.ini')) -and [IO.File]::Exists((Join-Path $state.Folder 'kz\kz-filter.ini')) -and @($twMan.files).Count -eq 23 -and -not (Get-BrowseModInstallStatus 'kziox-real' 'v1' (Read-InstalledBrowseMods $state) $state).ChangedByYou) "a file that two rules name is in both places, and installing the mod a second time leaves one whole mod ($($rTw1.Error) $($rTw2.Error); $(@($twMan.files).Count) files)"
    & $gone 'kziox-real'

    Test-That (-not $script:started.Count) "no program was ever started ($($script:started -join ','))"
} catch {
    Test-That $false "unhandled error: $($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber): $($_.InvocationInfo.Line)"
} finally {
    if ($listener) { try { $listener.Stop(); $listener.Close() } catch { } }
    if ($srvPs) { try { $srvPs.Stop(); $srvPs.Dispose() } catch { } }
    if ($srvRs) { try { $srvRs.Dispose() } catch { } }
    if ([IO.Directory]::Exists($root)) { try { [IO.Directory]::Delete($root, $true) } catch { } }
}
if ($script:fails) { Write-Host "$($script:fails) of $($script:count) failed"; exit 1 }
Write-Host "mods-large: ok ($($script:count))$(if ($Real) { ' with the launcher''s own limits' })"
exit 0
