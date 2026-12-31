# Test: a package of ours goes in only as what it is. A test build (4.3.0-amd1), rightly signed, offered as 4.3.0 is refused.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\update-inside.ps1 [-Work <folder>]
#   pwsh -NoProfile -File scripts\tests\update-inside.ps1 [-Work <folder>]
param([string]$Work = [IO.Path]::GetTempPath())
$ErrorActionPreference = 'Stop'
$gui = Join-Path (Split-Path $PSScriptRoot -Parent) 'launcher-gui.ps1'
$want = 'ConvertTo-UpdateSemVer', 'Get-UpdateMsg', 'Get-UpdateDiskErrorText', 'Open-UpdateLock', 'Test-UpdateUnfinished', 'Clear-UpdateUnfinished', 'Restore-UnfinishedUpdate',
'Install-UpdateFiles', 'Get-DroppedShaderFiles', 'Get-StrayCameraSuiteSource', 'Invoke-UpdateHttpDownloadFile', 'Get-SshKeygenPath', 'Test-Ed25519FileSignature', 'Read-ReleaseManifestEntries',
'Test-ExtractedManifestHashes', 'Test-IsProtectedUserDataPath', 'Test-IsDeferredUpdatePath', 'Get-UpdateApplyPlan', 'Expand-UpdateZipSafely', 'Get-UpdateStagingDir', 'New-UpdateSwapHelperCmd', 'Invoke-PrepareAndApplyUpdate'
foreach ($s in [Management.Automation.Language.Parser]::ParseFile($gui, [ref]$null, [ref]$null).EndBlock.Statements) {
    if ($s -is [Management.Automation.Language.FunctionDefinitionAst] -and $s.Name -in $want) { . ([scriptblock]::Create($s.Extent.Text)) }
}
$UpdateUserAgent = 'Xiaohu-Launcher'; $CameraSuiteFolder = 'camera-suite'
$kg = Get-SshKeygenPath
if (-not $kg) { Write-Host 'skipped: this Windows has no ssh-keygen'; exit 0 }
$bad = 0
$box = Join-Path $Work ('upd-inside-' + [guid]::NewGuid().ToString('N').Substring(0, 6)); [void][IO.Directory]::CreateDirectory($box)
try {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $sign = { param($a) $psi = New-Object Diagnostics.ProcessStartInfo($kg, $a); $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.RedirectStandardError = $true; $psi.RedirectStandardOutput = $true; $p = [Diagnostics.Process]::Start($psi); [void]$p.StandardError.ReadToEnd(); $p.WaitForExit() }
    # (A key made here and thrown away with the folder.)
    & $sign "-q -t ed25519 -N `"`" -C test -f `"$box\key`""
    foreach ($c in @('4.3.0', '4.3.0', $true), @('4.3.0-amd1', '4.3.0', $false), @('4.3.0-rc1', '4.3.0', $false), @('4.3.0-rc1', '4.3.0-rc2', $false), @('4.3.0-rc1', '4.3.0-rc1', $true), @('4.2.9', '4.3.0', $false)) {
        $at = "$box\$($c[0])-as-$($c[1])"; $d = "$at\src\X"; [void][IO.Directory]::CreateDirectory("$d\RELEASE"); [void][IO.Directory]::CreateDirectory("$at\inst\RELEASE")
        [IO.File]::WriteAllText("$d\VERSION", "$($c[0])`n")
        [IO.File]::WriteAllText("$d\RELEASE\MANIFEST.txt", "$((Get-FileHash -LiteralPath "$d\VERSION" -Algorithm SHA256).Hash)  VERSION`n")
        & $sign "-Y sign -f `"$box\key`" -n file `"$d\RELEASE\MANIFEST.txt`""
        [IO.Compression.ZipFile]::CreateFromDirectory("$at\src", "$at\p.zip"); & $sign "-Y sign -f `"$box\key`" -n file `"$at\p.zip`""
        [IO.File]::Copy("$box\key.pub", "$at\inst\RELEASE\release-key.pub"); [IO.File]::WriteAllText("$at\inst\VERSION", "4.2.0`n")
        $r = Invoke-PrepareAndApplyUpdate -InstallDir "$at\inst" -UpdateInfo @{ HasAssets = $true; RemoteVersion = $c[1]; ZipName = 'p.zip'; ZipUrl = 'https://example.invalid/p.zip'; ZipSize = [int64]1000; SigName = 'p.zip.sig'; SigUrl = 'https://example.invalid/p.zip.sig' } -KeygenPath $kg -NoRestart -HttpDownload {
            param($url, $out, $headers, $onProg)
            [IO.File]::Copy("$at\p.zip$(if ($url -like '*.sig') { '.sig' })", $out, $true); @{ Ok = $true; Bytes = 1; Offline = $false; Error = '' }
        }
        try { $r.Lock.Dispose() } catch { }
        $good = [bool]$r.Ok -eq $c[2] -and ($r.Ok -or $r.Stage -ceq 'verify-version')
        if (-not $good) { $bad++ }
        Write-Host "$(if ($good) { 'ok' } else { 'FAIL' }): $($c[0]) offered as $($c[1]) is $(if ($c[2]) { 'taken' } else { 'refused' }) ($($r.Stage))"
    }
    # Rightly signed as a whole, wrong inside: the list signed by another key, a file changed after the list was made, a path that leads out.
    & $sign "-q -t ed25519 -N `"`" -C test -f `"$box\other`""
    foreach ($c in @('list', 'verify-manifest'), @('file', 'verify-hashes'), @('path', 'extract')) {
        $at = "$box\$($c[0])"; $d = "$at\src\X"; [void][IO.Directory]::CreateDirectory("$d\RELEASE"); [void][IO.Directory]::CreateDirectory("$at\inst\RELEASE")
        [IO.File]::WriteAllText("$d\VERSION", "4.3.0`n"); [IO.File]::WriteAllText("$d\what.txt", 'new')
        [IO.File]::WriteAllText("$d\RELEASE\MANIFEST.txt", "$((Get-FileHash -LiteralPath "$d\VERSION" -Algorithm SHA256).Hash)  VERSION`n$((Get-FileHash -LiteralPath "$d\what.txt" -Algorithm SHA256).Hash)  what.txt`n")
        & $sign "-Y sign -f `"$box\$(if ($c[0] -eq 'list') { 'other' } else { 'key' })`" -n file `"$d\RELEASE\MANIFEST.txt`""
        if ($c[0] -eq 'file') { [IO.File]::WriteAllText("$d\what.txt", 'changed') }
        [IO.Compression.ZipFile]::CreateFromDirectory("$at\src", "$at\p.zip")
        if ($c[0] -eq 'path') { $z = [IO.Compression.ZipFile]::Open("$at\p.zip", 'Update'); $w = New-Object IO.StreamWriter($z.CreateEntry('X/../../../evil.txt').Open()); $w.Write('evil'); $w.Dispose(); $z.Dispose() }
        & $sign "-Y sign -f `"$box\key`" -n file `"$at\p.zip`""
        [IO.File]::Copy("$box\key.pub", "$at\inst\RELEASE\release-key.pub"); [IO.File]::WriteAllText("$at\inst\VERSION", "4.2.0`n")
        $r = Invoke-PrepareAndApplyUpdate -InstallDir "$at\inst" -UpdateInfo @{ HasAssets = $true; RemoteVersion = '4.3.0'; ZipName = 'p.zip'; ZipUrl = 'https://example.invalid/p.zip'; ZipSize = [int64]1000; SigName = 'p.zip.sig'; SigUrl = 'https://example.invalid/p.zip.sig' } -KeygenPath $kg -NoRestart -HttpDownload {
            param($url, $out, $headers, $onProg)
            [IO.File]::Copy("$at\p.zip$(if ($url -like '*.sig') { '.sig' })", $out, $true); @{ Ok = $true; Bytes = 1; Offline = $false; Error = '' }
        }
        try { $r.Lock.Dispose() } catch { }
        $good = -not $r.Ok -and $r.Refused -and $r.Stage -ceq $c[1] -and -not [IO.File]::Exists("$at\inst\what.txt") -and -not @([IO.Directory]::GetFiles($box, 'evil.txt', [IO.SearchOption]::AllDirectories)).Count
        if (-not $good) { $bad++ }
        Write-Host "$(if ($good) { 'ok' } else { 'FAIL' }): a wrong $($c[0]) inside a signed package is refused ($($r.Stage))"
    }
} finally { Remove-Item -LiteralPath $box -Recurse -Force -ErrorAction SilentlyContinue }
if ($bad) { Write-Host "$bad FAILED"; exit 1 }
Write-Host "update-inside: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
