# Fetches FFmpeg 9.1 (the "full, shared" Windows build, about 105 MB) from its publisher's releases on GitHub into
# camera-suite\ReplayEditor\ffmpeg here: the camera suite records and saves video with it. About 245 MB on the drive.
# FFmpeg is its authors' work under the GNU GPL version 3 (its licence is saved beside it); this repository does not
# carry it, so each person gets it from the publisher, who offers its source too.
# Get-FFmpeg.cmd in the repository folder, and the camera suite's switch in the launcher, run this.
param(
    # Another folder than camera-suite\ReplayEditor\ffmpeg here.
    [string]$To = '',
    # A zip fetched before, taken in place of the download. It is checked the same way.
    [string]$Zip = ''
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$url = 'https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-full_build-shared.zip'
$sha = 'D010A19B78D5EAE62DCA8D4C7F195ACD56DAE8ED6FB85F72821EDD9437DA2898'
$bytes = 104990867
$files = 'ffmpeg.exe', 'avcodec-63.dll', 'avdevice-63.dll', 'avfilter-12.dll', 'avformat-63.dll', 'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll'
$suite = Join-Path (Split-Path $PSScriptRoot -Parent) 'camera-suite'
$paths = $ExecutionContext.SessionState.Path
$dest = if ($To) { $paths.GetUnresolvedProviderPathFromPSPath($To) } else { Join-Path $suite 'ReplayEditor\ffmpeg' }

function Get-Length([string]$Path) {
    if ([IO.File]::Exists($Path)) { return (New-Object IO.FileInfo($Path)).Length }
    return [int64]0
}

# Fetches the zip into $File and goes on where an earlier try, also one of a closed window, stopped. A connection that
# gives nothing for 45 seconds counts as broken; it is made anew as long as each one brings some more.
function Get-Zip([string]$File) {
    $why = ''
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        for ($idle = 0; $idle -lt 3 -and (Get-Length $File) -lt $bytes; ) {
            $had = Get-Length $File
            & curl.exe --location --fail --connect-timeout 20 --speed-limit 1000 --speed-time 45 --continue-at - --progress-bar --output $File $url
            $rc = $LASTEXITCODE
            if ($rc -eq 0) { return }
            $why = "curl ended with code $rc"
            # 33: this connection cannot go on in the middle of a file.
            if ($rc -eq 33) { Remove-Item -LiteralPath $File -Force -ErrorAction SilentlyContinue; $idle++; continue }
            $now = Get-Length $File
            if (-not $now) { break }
            if ($now -gt $had) { $idle = 0 } else { $idle++ }
            if ($idle -lt 3) {
                Write-Host ('The connection broke off at {0:N0} of {1:N0} MB. Going on from there...' -f ($now / 1MB), ($bytes / 1MB))
                Start-Sleep -Seconds 3
            }
        }
        if ((Get-Length $File) -ge $bytes) { return }
    }
    # curl does not know the proxy set in Windows, and some networks stop it: Windows' own way, where curl got nothing.
    if (-not (Get-Length $File)) {
        Write-Host 'Trying it another way. This one shows no progress and can take some minutes...'
        $web = New-Object Net.WebClient
        $web.Headers['User-Agent'] = 'Xiaohu-Launcher'
        if ($web.Proxy) { $web.Proxy.Credentials = [Net.CredentialCache]::DefaultNetworkCredentials }
        try { $web.DownloadFile($url, $File); return }
        catch {
            $e = $_.Exception
            while ($e.InnerException) { $e = $e.InnerException }
            $why = $e.Message.TrimEnd('.')
            Remove-Item -LiteralPath $File -Force -ErrorAction SilentlyContinue
        } finally { $web.Dispose() }
    }
    $kept = Get-Length $File
    $kept = if ($kept) { ' The {0:N0} MB that came are kept.' -f ($kept / 1MB) } else { '' }
    throw "FFmpeg could not be fetched ($why).$kept Look whether this PC is online, then click Get FFmpeg on the launcher's page Mods, or start Get-FFmpeg.cmd, to try again. The game runs without it."
}

function Install-FFmpeg {
    # Unpacked into a folder like Program Files: said in plain words before anything is fetched.
    $refused = try { & { . (Join-Path $PSScriptRoot 'launch-checks.ps1'); Get-FolderRefusedText $args[0] } $dest } catch { '' }
    if ($refused) { throw $refused }
    if (-not @($files | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dest $_) -PathType Leaf) }).Count) {
        Write-Host "FFmpeg is there already: $dest"
        return
    }
    if (-not $To -and -not (Test-Path -LiteralPath (Join-Path $suite 'ReplayEditor.dll') -PathType Leaf)) {
        throw 'The camera suite is not in this folder (camera-suite\ReplayEditor.dll), and only it needs FFmpeg. Copy the folder camera-suite from the release zip first.'
    }
    # Beside its place, and renamed into it when whole: a closed window or a full drive leaves no half FFmpeg that counts.
    $part = "$dest.part"
    $file = if ($Zip) { $paths.GetUnresolvedProviderPathFromPSPath($Zip) } else { "$dest.download" }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
    try { $lock = New-Object IO.FileStream("$dest.lock", [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::Write, [IO.FileShare]::None, 16, [IO.FileOptions]::DeleteOnClose) }
    catch { throw 'FFmpeg is being fetched in another window already. Let that one finish.' }
    try {
        # The zip and what is unpacked from it lie side by side for a moment.
        $free = try { (New-Object IO.DriveInfo([IO.Path]::GetPathRoot($dest))).AvailableFreeSpace } catch { -1 }
        $need = 280MB + $(if ($Zip) { 0 } else { [Math]::Max(0, $bytes - (Get-Length $file)) })
        if ($free -ge 0 -and $free -lt $need) {
            throw ('FFmpeg needs {0:N0} MB on the drive of this folder while it is put in place, and {1:N0} MB are free. Free some space, then try again.' -f ($need / 1MB), ($free / 1MB))
        }

        if (-not $Zip -and (Get-Length $file) -ne $bytes) {
            Write-Host 'FFmpeg 9.1 for the camera suite, from its publisher (about 105 MB, once):'
            Write-Host "  $url"
            Write-Host 'If this window is closed, the next try goes on from there.'
            Get-Zip $file
        }
        # (Not Get-FileHash: Windows PowerShell started from a pwsh window looks for it in pwsh's modules and has none.)
        $sum = [Security.Cryptography.SHA256]::Create()
        $stream = [IO.File]::OpenRead($file)
        try { $hash = [BitConverter]::ToString($sum.ComputeHash($stream)).Replace('-', '') } finally { $stream.Dispose(); $sum.Dispose() }
        if ($hash -ne $sha) {
            $size = Get-Length $file
            if (-not $Zip) { Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue }
            if ($size -lt 1MB) { throw 'Something else than FFmpeg came back. Some networks (hotel, school, work) answer with a page of their own: sign in there with a browser, or use another connection, then try again. Nothing was put in place.' }
            throw "What came is not the FFmpeg we know (SHA-256 $hash, expected $sha). Nothing was put in place. Try again later."
        }

        if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Recurse -Force }
        [void][IO.Directory]::CreateDirectory((Join-Path $part 'licenses'))
        $za = [IO.Compression.ZipFile]::OpenRead($file)
        try {
            foreach ($entry in $za.Entries) {
                $out = ''
                if ($entry.FullName -match '^[^/]+/bin/([^/]+)$' -and $files -ccontains $Matches[1]) { $out = Join-Path $part $Matches[1] }
                elseif ($entry.FullName -match '^[^/]+/(LICENSE|README\.txt)$') { $out = Join-Path $part "licenses\FFmpeg-$($Matches[1] -replace '\.txt$', '').txt" }
                if ($out) { [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $out, $true) }
            }
        } finally { $za.Dispose() }
        $short = @($files | Where-Object { -not (Test-Path -LiteralPath (Join-Path $part $_) -PathType Leaf) })
        if ($short.Count) { throw "The zip has no $($short -join ', ')." }
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        [IO.Directory]::Move($part, $dest)
        if (-not $Zip) { Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue }
        Write-Host "Ready in $dest"
    } finally {
        if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Recurse -Force -ErrorAction SilentlyContinue }
        $lock.Dispose()
    }
}

$called = [bool]$MyInvocation.ScriptName
try { Install-FFmpeg }
catch {
    # A script that called this one says it in its own words.
    if ($called) { throw }
    Write-Host ''
    Write-Host $_.Exception.Message
    exit 1
}
