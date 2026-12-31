# The list a new player begins with when they tick "Also prepare the world" (models, map, collision). Loaded by textures-ahead.ps1.
# Pure ASCII; Windows PowerShell 5.1 and PowerShell 7. Nothing runs when this file is loaded, and the data file is not read then.
#
# WHAT IT IS: scripts\world-starter.bin holds numbers only: for some archives of the game their plain name and size, and for things in them where they lie, how often they were asked
# for, and how many bytes each of their pieces has stored and unpacked. No bytes of the game, no names of what is in an archive, no keys, no path and no time of anybody's PC.
# HOW IT WAS MADE: we drove through the city with a test save. The program notes what the game asks its archives for; the notes of several drives were joined.
# WHAT IT DOES: xiaohu-native prepares what stands in <cache>\textures-ahead\archives\asked-rpf.bin, the player's own notes. Who has not played yet has none. Then this makes that file out
# of our list. An archive counts only if the player's own file has the same size, and it gets the time of THEIR file, by which the program knows it. The program unpacks the
# player's own files and checks every piece. Who has notes of their own keeps them: nothing is touched then. Any error is as if there were no list.
#
# world-starter.bin: 16 bytes "xiaohu starter" 01 00, u32 length unpacked, u32 CRC-32 of that, then one gzip stream. Unpacked: u32 archives; for each u32 bytes of its block and u32 things;
# then the blocks. A block is as in asked-rpf.bin (native\crates\xiaohu-native-pc\src\system\asked_archives.rs, version 2), its time 0: u16 length of the name, name, u64 bytes, u64 time,
# u32 things, the things.
# BESIDE THE NOTES ($script:WorldStarterBeside, off until a run has shown it): the list goes into a file of its own, <cache>\textures-ahead\archives\given-rpf.bin. The player's notes are then
# neither read nor written here, whether there are some or not, and xiaohu-native joins the two when it prepares: what the player's game asked for first, then our list by its ranks. So a
# better list of a later version reaches everybody, also who has notes, and who had an older list of ours. Then world-starter-50.bin is taken, if it is there: a list with ranks fits every
# size, the best goes in first. It is made again only when our list or one of the archives is another one (given-rpf.txt says of what it was made).
# The numbers the things are known by are made up: a script cannot reckon the program's own. So the program does not find how often each was asked for, takes them all for equal, and lays the
# smallest in first. That is why the list holds no more than 24 GiB: it fits the smallest size there is to choose. Where the drive has less room than that, the largest things stay out.

# One line that says what the release does: $false = the list only for who has no notes, among them, as in 4.2.1. $true = beside the notes, for everybody with the tick.
$script:WorldStarterBeside = $false

# CRC-32 as zlib and gzip have it: it stands in the last eight bytes of a gzip stream, before the length. (So no loop over millions of bytes in a script.)
function Get-WorldStarterSum([byte[]]$Bytes, [int]$From, [int]$Count) {
    $to = New-Object IO.MemoryStream
    $gz = New-Object IO.Compression.GZipStream($to, [IO.Compression.CompressionLevel]::Fastest, $true)
    try { $gz.Write($Bytes, $From, $Count) } finally { $gz.Dispose() }
    $end = $to.ToArray()
    if ($end.Length -lt 18 -or [BitConverter]::ToUInt32($end, $end.Length - 4) -ne $Count) { throw 'no sum' }
    return [BitConverter]::ToUInt32($end, $end.Length - 8)
}

# The list unpacked, or an error if anything of it is not as it should be.
function Read-WorldStarter([string]$Path) {
    $raw = [IO.File]::ReadAllBytes($Path)
    if ($raw.Length -lt 48 -or [Text.Encoding]::ASCII.GetString($raw, 0, 14) -cne 'xiaohu starter' -or $raw[14] -ne 1 -or $raw[15] -ne 0) { throw 'not a list of this version' }
    $size = [BitConverter]::ToUInt32($raw, 16)
    if ($size -lt 4 -or $size -gt 128MB) { throw 'its length is wrong' }
    $body = New-Object byte[] ([int]$size)
    $gz = New-Object IO.Compression.GZipStream((New-Object IO.MemoryStream($raw, 24, ($raw.Length - 24))), [IO.Compression.CompressionMode]::Decompress)
    try {
        $at = 0
        while ($at -lt $body.Length) {
            $n = $gz.Read($body, $at, $body.Length - $at)
            if ($n -le 0) { throw 'it is cut off' }
            $at += $n
        }
        if ($gz.ReadByte() -ne -1) { throw 'something is behind it' }
    } finally { $gz.Dispose() }
    if ((Get-WorldStarterSum $body 0 $body.Length) -ne [BitConverter]::ToUInt32($raw, 20)) { throw 'its sum is wrong' }
    return , $body
}

# What a list beside the notes was made of, a line each: our file, and every archive that stands in it as the player has it.
function Get-WorldStarterOf([string]$Starter) {
    $b = New-Object byte[] 24
    $f = [IO.File]::OpenRead($Starter)
    try { if ($f.Read($b, 0, 24) -ne 24) { throw 'not a list' }; return "$([BitConverter]::ToString($b, 16, 8)) $($f.Length)" } finally { $f.Dispose() }
}
function Get-WorldStarterFile([string]$GameDir, [string]$Name) {
    $f = New-Object IO.FileInfo([IO.Path]::Combine($GameDir, $Name))
    if ($f.Exists) { return "$Name|$($f.Length)|$($f.LastWriteTimeUtc.ToFileTimeUtc())" }
    return "$Name|none"
}
function Test-WorldStarterSame([string]$To, [string]$Starter, [string]$GameDir) {
    try {
        $note = [IO.Path]::ChangeExtension($To, 'txt')
        if (-not [IO.File]::Exists($To) -or -not [IO.File]::Exists($note)) { return $false }
        $lines = [IO.File]::ReadAllLines($note)
        if ($lines.Count -lt 3 -or $lines[0] -cne (Get-WorldStarterOf $Starter) -or $lines[1] -cne [string](New-Object IO.FileInfo($To)).Length) { return $false }
        # (As long as it was, and damaged all the same: the program takes such a one for none, and nobody would make it anew.)
        $b = [IO.File]::ReadAllBytes($To)
        if ($b.Length -le 24 -or [BitConverter]::ToUInt32($b, 20) -ne (Get-WorldStarterSum $b 24 ($b.Length - 24))) { return $false }
        for ($i = 2; $i -lt $lines.Count; $i++) {
            $name = $lines[$i].Split('|')[0]
            if ($name -cnotmatch '^[a-z0-9_\-]+(\\[a-z0-9_\-]+)*\.rpf$' -or $lines[$i] -cne (Get-WorldStarterFile $GameDir $name)) { return $false }
        }
        return $true
    } catch { return $false }
}

# Makes <Folder>\archives\asked-rpf.bin out of the list, if there are no notes there yet. $GameDir: the game's folder (or its program in it). $Folder: <cache>\textures-ahead.
# Says what came of it: Written, Why, Archives, Things, LeftOut (names). Never throws.
function Add-WorldStarter {
    param(
        [string]$GameDir,
        [string]$Folder,
        [string]$Starter = (Join-Path $PSScriptRoot 'world-starter.bin'),
        [bool]$GameRunning = $false
    )
    $res = @{ Written = $false; Why = ''; Archives = 0; Things = 0; LeftOut = @() }
    $new = ''
    try {
        if ($GameRunning) { $res.Why = 'game'; return $res }
        if (-not $GameDir -or -not $Folder) { $res.Why = 'no_folder'; return $res }
        $to = Join-Path (Join-Path $Folder 'archives') 'asked-rpf.bin'
        $given = [IO.Path]::Combine($Folder, 'archives', 'given-rpf.bin')
        $beside = [bool]$script:WorldStarterBeside
        if ($beside) {
            $to = $given
            if (-not $PSBoundParameters.ContainsKey('Starter')) { $one = Join-Path $PSScriptRoot 'world-starter-50.bin'; if ([IO.File]::Exists($one)) { $Starter = $one } }
        } elseif ([IO.File]::Exists($given)) { try { [IO.File]::Delete($given); [IO.File]::Delete([IO.Path]::ChangeExtension($given, 'txt')) } catch { } }   # (Of a version that had it on: off is off.)
        # (24 bytes are a head without anything behind it.)
        $own = New-Object IO.FileInfo($to)
        if (-not $beside -and $own.Exists -and $own.Length -gt 24) { $res.Why = 'own'; return $res }
        if (-not [IO.File]::Exists($Starter)) { $res.Why = 'no_list'; return $res }
        if ($GameDir.EndsWith('.exe', [StringComparison]::OrdinalIgnoreCase)) { $GameDir = [IO.Path]::GetDirectoryName($GameDir) }
        if (-not [IO.Directory]::Exists($GameDir)) { $res.Why = 'no_game'; return $res }
        if ($beside -and (Test-WorldStarterSame $to $Starter $GameDir)) { $res.Why = 'same'; return $res }
        $of = New-Object System.Collections.Generic.List[string]

        $body = Read-WorldStarter $Starter
        $count = [BitConverter]::ToUInt32($body, 0)
        $at = [int64]4 + 8 * [int64]$count
        if ($at -gt $body.Length) { throw 'its heads are cut off' }
        $out = New-Object IO.MemoryStream
        $left = New-Object System.Collections.Generic.List[string]
        for ($i = 0; $i -lt $count; $i++) {
            $long = [int64][BitConverter]::ToUInt32($body, 4 + 8 * $i)
            $things = [int64][BitConverter]::ToUInt32($body, 8 + 8 * $i)
            if ($long -lt 22 -or $at + $long -gt $body.Length) { throw 'a block is cut off' }
            $n = [int][BitConverter]::ToUInt16($body, [int]$at)
            if (22 + $n -gt $long) { throw 'a name is cut off' }
            $name = [Text.Encoding]::ASCII.GetString($body, [int]$at + 2, $n)
            # (A name leads to an archive in the game's folder and to nothing else.)
            if ($name -cnotmatch '^[a-z0-9_\-]+(\\[a-z0-9_\-]+)*\.rpf$') { throw 'a name is none' }
            $where = [int]$at + 2 + $n
            $bytes = [BitConverter]::ToUInt64($body, $where)
            if ([BitConverter]::ToUInt32($body, $where + 16) -ne $things) { throw 'a block does not fit its head' }
            if ($beside) { $of.Add((Get-WorldStarterFile $GameDir $name)) }
            $file = New-Object IO.FileInfo([IO.Path]::Combine($GameDir, $name))
            if ($file.Exists -and [uint64]$file.Length -eq $bytes) {
                # The time as the program reads it (files.rs, ftLastWriteTime): steps of 100 nanoseconds since 1601, UTC.
                [Array]::Copy([BitConverter]::GetBytes([int64]$file.LastWriteTimeUtc.ToFileTimeUtc()), 0, $body, $where + 8, 8)
                $out.Write($body, [int]$at, [int]$long)
                $res.Archives++
                $res.Things += $things
            } else {
                $left.Add($name)
            }
            $at += $long
        }
        if ($at -ne $body.Length) { throw 'something is behind the last block' }
        $res.LeftOut = @($left)
        # (The program takes no more than so many.)
        if ($res.Things -gt 400000) { throw 'there are too many things in it' }
        if ($res.Archives -eq 0) { $res.Why = 'none_fits' }
        # (Also when PLAY was pressed meanwhile: one short write, long before the game reads its notes. Left out here, the game would begin notes of its own, and who has some gets no list.)
        else {
            $all = $out.ToArray()
            $head = [Text.Encoding]::ASCII.GetBytes('xiaohu rpfask') + [byte[]](2, 0, 0) + [BitConverter]::GetBytes([uint32]$res.Archives) + [BitConverter]::GetBytes([uint32](Get-WorldStarterSum $all 0 $all.Length))
            $new = [IO.Path]::ChangeExtension($to, 'new')
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
            $file = [IO.File]::Open($new, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None)
            try { $file.Write([byte[]]$head, 0, $head.Length); $file.Write($all, 0, $all.Length) } finally { $file.Dispose() }
            $own.Refresh()
            if ($own.Exists) { if (-not $beside -and $own.Length -gt 24) { throw 'there are notes now' }; $own.Delete() }
            [IO.File]::Move($new, $to)
            $new = ''
            if ($beside) { [IO.File]::WriteAllLines([IO.Path]::ChangeExtension($to, 'txt'), [string[]](@((Get-WorldStarterOf $Starter), [string](New-Object IO.FileInfo($to)).Length) + @($of))) }
            $res.Written = $true
        }
    } catch {
        $res.Why = "error: $($_.Exception.Message)"
        try { if ($new -and [IO.File]::Exists($new)) { [IO.File]::Delete($new) } } catch { }
    }
    # One line for whoever looks for it. (No folder of the player's in it.)
    try {
        $line = "world starter: $(if ($res.Written) { "$($res.Things) things of $($res.Archives) archives" } else { "nothing written ($($res.Why))" })$(if ($res.LeftOut.Count) { "; not there or of another size: $($res.LeftOut -join ', ')" })"
        $notes = Join-Path $Folder 'archives'
        if ([IO.Directory]::Exists($notes)) { [IO.File]::WriteAllText((Join-Path $notes 'starter.log'), "$line`r`n", (New-Object Text.UTF8Encoding($false))) }
    } catch { }
    return $res
}
