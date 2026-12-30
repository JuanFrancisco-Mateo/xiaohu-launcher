# Test of post-4.2 update resilience (redirect fallback without API, second download try, honest AV removal message).
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\update-fallback.ps1 [-Work <folder>]
#   pwsh -NoProfile -File scripts\tests\update-fallback.ps1 [-Work <folder>]
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$guiPath = Join-Path $repo 'scripts\launcher-gui.ps1'
$bad = 0
function Say($Good, [string]$What) {
    if ($Good) { Write-Host "ok: $What" }
    else { Write-Host "FAIL: $What"; $script:bad++ }
}

$errs = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($guiPath, [ref]$null, [ref]$errs)
Say (-not $errs.Count) 'scripts\launcher-gui.ps1 parses cleanly'
$asciiOk = ([IO.File]::ReadAllText($guiPath)) -notmatch '[^\x00-\x7F]'
Say $asciiOk 'scripts\launcher-gui.ps1 is ASCII only'

# Extract only the update functions from launcher-gui.ps1 (no WPF window opened).
$UpdateLatestApiUrl = 'https://api.github.com/repos/larpxiaohu/xiaohu-launcher/releases/latest'
$UpdateReleasesPageUrl = 'https://github.com/larpxiaohu/xiaohu-launcher/releases'
$UpdateLatestPageUrl = 'https://github.com/larpxiaohu/xiaohu-launcher/releases/latest'
$UpdateUserAgent = 'Xiaohu-Launcher'
$wantFns = @(
    'ConvertTo-UpdateSemVer', 'Compare-UpdateVersion', 'Select-ReleaseUpdateAssets',
    'Get-UpdateMsg', 'Invoke-UpdateHttpGetText', 'Resolve-LatestReleaseByRedirect',
    'Get-UpdateDiskErrorText', 'Invoke-UpdateFallbackDownload', 'Invoke-UpdateHttpDownloadFile',
    'Invoke-CheckReleaseUpdate', 'Get-SshKeygenPath', 'Test-Ed25519FileSignature',
    'Get-UpdateStagingDir', 'Open-UpdateLock', 'Test-UpdateUnfinished', 'Restore-UnfinishedUpdate',
    'Invoke-PrepareAndApplyUpdate'
)
foreach ($stmt in $ast.EndBlock.Statements) {
    if ($stmt -is [Management.Automation.Language.FunctionDefinitionAst] -and $stmt.Name -in $wantFns) {
        . ([scriptblock]::Create($stmt.Extent.Text))
    }
}

# 1. GitHub API HTTP 403 rate limit -> automatic /releases/latest redirect fallback
$mockApi403 = { param($u, $h, $t) @{ Ok = $false; StatusCode = 403; Body = ''; Offline = $false; Error = 'GitHub rate limit reached.' } }
$mockRedirNew = { param($u, $ua, $t) 'https://github.com/larpxiaohu/xiaohu-launcher/releases/tag/v4.2.1' }
$chk1 = Invoke-CheckReleaseUpdate -LocalVersion '4.2.0' -HttpGet $mockApi403 -HttpRedirect $mockRedirNew
Say ($chk1.Ok -and $chk1.HasUpdate -and $chk1.ViaRedirect -and $chk1.RemoteVersion -eq '4.2.1' -and $chk1.HasAssets -and $chk1.ZipUrl -eq 'https://github.com/larpxiaohu/xiaohu-launcher/releases/download/v4.2.1/Xiaohu-Victory-Nvidia-v4.2.1.zip' -and $chk1.SigUrl -eq 'https://github.com/larpxiaohu/xiaohu-launcher/releases/download/v4.2.1/Xiaohu-Victory-Nvidia-v4.2.1.zip.sig') 'API 403 falls back to /releases/latest redirect and resolves zip + sig URLs'

$mockRedirSame = { param($u, $ua, $t) 'https://github.com/larpxiaohu/xiaohu-launcher/releases/tag/v4.2.0' }
$chk2 = Invoke-CheckReleaseUpdate -LocalVersion '4.2.0' -HttpGet $mockApi403 -HttpRedirect $mockRedirSame
Say ($chk2.Ok -and $chk2.UpToDate -and -not $chk2.HasUpdate -and $chk2.ViaRedirect) 'API 403 + same redirect tag reports up to date'

if (-not $Work) { $Work = [IO.Path]::GetTempPath() }
$root = Join-Path $Work ("upd-fb-test-" + $PID + "-" + [guid]::NewGuid().ToString('N').Substring(0, 6))
[void][IO.Directory]::CreateDirectory($root)
try {
    # 2. Primary download fails -> second try succeeds
    $outFile = Join-Path $root 'dl\pkg.zip'
    $failFirst = { param($u, $o, $h, $p) @{ Ok = $false; Bytes = 0; Offline = $true; Error = 'connection dropped' } }
    $okSecond = { param($u, $o, $h) [IO.File]::WriteAllText($o, 'SECOND_TRY_OK'); @{ Ok = $true; Bytes = 13; Error = '' } }
    $dl = Invoke-UpdateHttpDownloadFile -Url 'https://example.invalid/pkg.zip' -OutPath $outFile -HttpDownload $failFirst -FallbackDownload $okSecond
    Say ($dl.Ok -and $dl.UsedFallback -and [IO.File]::Exists($outFile) -and ([IO.File]::ReadAllText($outFile) -ceq 'SECOND_TRY_OK')) 'dropped primary download succeeds via second try'

    # 3. Disk-full error does NOT invoke fallback
    $fbCalled = $false
    $diskFull = { param($u, $o, $h, $p) throw (New-Object IO.IOException('disk full', ([int]0x80070070))) }
    $fbSpy = { param($u, $o, $h) $script:fbCalled = $true; @{ Ok = $true; Bytes = 1; Error = '' } }
    $dlDisk = Invoke-UpdateHttpDownloadFile -Url 'https://example.invalid/pkg.zip' -OutPath (Join-Path $root 'dl\full.zip') -HttpDownload $diskFull -FallbackDownload $fbSpy
    Say (-not $dlDisk.Ok -and -not $dlDisk.Offline -and -not $fbCalled -and $dlDisk.Error -match 'drive is full') 'disk-full error skips fallback and reports full drive'

    # 4. Virus scanner deletes downloaded zip right after download -> honest ScannerRemoved message, NOT Refused/tampered
    $instDir = Join-Path $root 'inst'
    [void][IO.Directory]::CreateDirectory((Join-Path $instDir 'RELEASE'))
    [IO.File]::WriteAllText((Join-Path $instDir 'RELEASE\release-key.pub'), "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKeyOnlyForUnitTest000000000000000000000 test`n", [Text.Encoding]::ASCII)
    $updInfo = @{
        HasAssets = $true
        ZipName   = 'Xiaohu-Victory-Nvidia-v4.2.1.zip'
        ZipUrl    = 'https://github.com/larpxiaohu/xiaohu-launcher/releases/download/v4.2.1/Xiaohu-Victory-Nvidia-v4.2.1.zip'
        ZipSize   = [int64]1024
        SigName   = 'Xiaohu-Victory-Nvidia-v4.2.1.zip.sig'
        SigUrl    = 'https://github.com/larpxiaohu/xiaohu-launcher/releases/download/v4.2.1/Xiaohu-Victory-Nvidia-v4.2.1.zip.sig'
    }
    $avDeletesZip = {
        param($u, $o, $h, $p)
        if ($u -like '*.sig') { [IO.File]::WriteAllText($o, 'sig'); return @{ Ok = $true; Bytes = 3; Offline = $false; Error = '' } }
        # Simulate AV quarantining the zip right after download completes: file is gone!
        return @{ Ok = $true; Bytes = 1024; Offline = $false; Error = '' }
    }
    $resAv = Invoke-PrepareAndApplyUpdate -InstallDir $instDir -UpdateInfo $updInfo -HttpDownload $avDeletesZip -NoRestart
    Say (-not $resAv.Ok -and $resAv.ScannerRemoved -and (-not $resAv.Refused) -and $resAv.Error -match 'virus scanner|Windows Security') 'AV-removed zip reports ScannerRemoved honestly instead of Refused/tampering'
} finally {
    if ([IO.Directory]::Exists($root)) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}

# 5. All 11 launcher locales carry every launcher.update.* key with matching placeholders
$locDir = Join-Path $repo 'locales'
if ([IO.Directory]::Exists($locDir)) {
    $wantKeys = @('launcher.update.open_page', 'launcher.update.title_scanner', 'launcher.update.scanner_took', 'launcher.update.fallback_fail', 'launcher.update.via_redirect')
    $marks = { param([string]$s) (@([regex]::Matches($s, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object -Unique)) -join '' }
    $enObj = ([IO.File]::ReadAllText((Join-Path $locDir 'en.json'), [Text.Encoding]::UTF8)) | ConvertFrom-Json
    $enMap = @{}
    foreach ($p in $enObj.messages.PSObject.Properties) { $enMap[$p.Name] = [string]$p.Value }
    $badLocs = @()
    foreach ($f in @(Get-ChildItem -LiteralPath $locDir -Filter '*.json' | Sort-Object Name)) {
        $obj = ([IO.File]::ReadAllText($f.FullName, [Text.Encoding]::UTF8)) | ConvertFrom-Json
        $mine = @{}
        foreach ($p in $obj.messages.PSObject.Properties) { $mine[$p.Name] = [string]$p.Value }
        foreach ($k in $wantKeys) {
            if (-not $mine.ContainsKey($k) -or -not $mine[$k]) { $badLocs += "$($f.Name):missing:$k" }
            elseif ((& $marks $mine[$k]) -cne (& $marks $enMap[$k])) { $badLocs += "$($f.Name):marks:$k" }
        }
    }
    Say ($badLocs.Count -eq 0) "all 11 locales carry all $($wantKeys.Count) launcher.update.* keys with matching placeholders$(if ($badLocs.Count) { ": $($badLocs -join ', ')" })"
}

if ($bad -gt 0) { Write-Host "$bad FAILED"; exit 1 }
Write-Host "update-fallback: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
