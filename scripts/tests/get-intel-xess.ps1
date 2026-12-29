# Offline test of scripts\get-intel-xess.ps1: archive hash check, Intel Authenticode signature check
# for bin/libxess_fg.dll (whose file hash is intentionally unpinned), extraction of all three DLLs
# plus notices, and idempotent re-run when all files are already valid. Downloads nothing.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\get-intel-xess.ps1 [-Work <folder>]
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
if (-not $Work) { $Work = $env:TEMP }
$root = Join-Path $Work ("xess-get-test-{0}" -f $PID)
try {
    [void][IO.Directory]::CreateDirectory("$root\scripts")
    [void][IO.Directory]::CreateDirectory("$root\in\bin")
    $src = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\get-intel-xess.ps1')).Replace("`r`n", "`n")
    # Ensure the real script keeps libxess_fg.dll's SHA-256 unpinned until verified, and parses cleanly as ASCII.
    if ($src -match '[^\x00-\x7F]') { throw 'get-intel-xess.ps1 contains non-ASCII characters' }
    if ($src -notmatch "'libxess_fg\.dll'\s*=\s*@\{\s*Entry\s*=\s*'bin/libxess_fg\.dll';\s*Sha256\s*=\s*'';") {
        throw 'get-intel-xess.ps1 must keep libxess_fg.dll Sha256 empty until verified'
    }

    [IO.File]::WriteAllText("$root\in\bin\libxess.dll", 'fake-xess-sr')
    [IO.File]::WriteAllText("$root\in\bin\libxell.dll", 'fake-xell')
    [IO.File]::WriteAllText("$root\in\bin\libxess_fg.dll", 'fake-xess-fg')
    [IO.File]::WriteAllText("$root\in\LICENSE.txt", 'Intel Simplified Software License')
    [IO.File]::WriteAllText("$root\in\third-party-programs.txt", 'third party')
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = "$root\XeSS_SDK_3.0.2.zip"
    # (Entry by entry: CreateFromDirectory names them with a backslash in Windows PowerShell 5.1, and Intel's archive does not.)
    Add-Type -AssemblyName System.IO.Compression
    $za = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($rel in 'bin/libxess.dll', 'bin/libxell.dll', 'bin/libxess_fg.dll', 'LICENSE.txt', 'third-party-programs.txt') {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($za, (Join-Path "$root\in" $rel), $rel)
        }
    } finally { $za.Dispose() }
    $zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    $srHash = (Get-FileHash -LiteralPath "$root\in\bin\libxess.dll" -Algorithm SHA256).Hash
    $llHash = (Get-FileHash -LiteralPath "$root\in\bin\libxell.dll" -Algorithm SHA256).Hash

    $t = $src
    $t = $t.Replace('88B8A373F30E33F3558A77A93E634F11B8132FC3047EA1A8EDEEAD32B8471990', $zipHash)
    $t = $t.Replace('251659DD84A3E84DE67C886A4186E01F3ECA49B00641906FE38BB6B807E5D5B7', $srHash)
    $t = $t.Replace('D2030DCD694FDA8F2EC7E044B13E6DB8F0B56D4BA9113A5EFAD334E3F3DED8C7', $llHash)
    $stub = @'
function Get-AuthenticodeSignature([string]$LiteralPath) {
    switch ($env:XESS_TEST_SIG) {
        'intel'    { return [pscustomobject]@{ Status = 'Valid'; SignerCertificate = [pscustomobject]@{ Subject = 'CN=Intel(R) Corporation, O=Intel Corporation, L=Santa Clara, S=California, C=US' } } }
        'other'    { return [pscustomobject]@{ Status = 'Valid'; SignerCertificate = [pscustomobject]@{ Subject = 'CN=Other Vendor, O=Other Corp, C=US' } } }
        'unsigned' { return [pscustomobject]@{ Status = 'NotSigned'; SignerCertificate = $null } }
        default    { return [pscustomobject]@{ Status = 'HashMismatch'; SignerCertificate = [pscustomobject]@{ Subject = 'CN=Intel Corporation, O=Intel Corporation' } } }
    }
}
function Get-File([string]$Url, [string]$OutPath) {
    New-Item -ItemType Directory -Force (Split-Path $OutPath) | Out-Null
    $part = "$OutPath.part"
    [IO.File]::Copy($env:XESS_TEST_ZIP, $part, $true)
    if ($env:XESS_TEST_CALLS) { [IO.File]::AppendAllText($env:XESS_TEST_CALLS, "fetch`n") }
    $part
}
'@
    $anchor = "function Get-File([string]`$Url, [string]`$OutPath) {"
    $idx = $t.IndexOf($anchor)
    if ($idx -lt 0) { throw 'anchor Get-File not found' }
    $endAnchor = "`n# Checks that a DLL carries a valid Authenticode signature"
    $endIdx = $t.IndexOf($endAnchor)
    if ($endIdx -le $idx) { throw 'anchor Test-IntelSigned not found' }
    $t = $t.Substring(0, $idx) + $stub + $t.Substring($endIdx)
    [IO.File]::WriteAllText("$root\scripts\get-intel-xess.ps1", $t)
    [IO.File]::Copy((Join-Path $PSScriptRoot '..\launch-checks.ps1'), "$root\scripts\launch-checks.ps1")

    $dest = "$root\out"
    $env:XESS_TEST_ZIP = $zip

    # 1. Wrong archive hash is rejected before extraction.
    $badZip = "$root\bad.zip"
    [IO.File]::WriteAllText($badZip, 'corrupt-archive')
    $env:XESS_TEST_ZIP = $badZip
    $env:XESS_TEST_SIG = 'intel'
    $threw = $false
    try { & "$root\scripts\get-intel-xess.ps1" -To $dest 6> $null } catch { $threw = $_.Exception.Message -like '*not the archive*' }
    if (-not $threw -or [IO.File]::Exists("$dest\libxess_fg.dll")) { throw 'bad archive hash must fail and keep no DLLs' }
    Write-Host 'ok   bad archive SHA-256 rejected'

    # 2. Unsigned, non-Intel, and invalid-status signatures are rejected and libxess_fg.dll is not kept.
    $env:XESS_TEST_ZIP = $zip
    foreach ($mode in 'unsigned', 'other', 'mismatch') {
        if ([IO.Directory]::Exists($dest)) { [IO.Directory]::Delete($dest, $true) }
        $env:XESS_TEST_SIG = $mode
        $threw = $false
        try { & "$root\scripts\get-intel-xess.ps1" -To $dest 6> $null } catch { $threw = $_.Exception.Message -like '*not validly signed by Intel*' }
        if (-not $threw -or [IO.File]::Exists("$dest\libxess_fg.dll") -or [IO.File]::Exists("$dest\libxess_fg.dll.part")) {
            throw "signature mode '$mode' must fail and remove libxess_fg.dll"
        }
    }
    Write-Host 'ok   unsigned, non-Intel, and invalid-signature libxess_fg.dll rejected'

    # 3. Valid archive SHA-256 + valid Intel signature unpacks all three DLLs and notices.
    if ([IO.Directory]::Exists($dest)) { [IO.Directory]::Delete($dest, $true) }
    $calls = "$root\calls.txt"
    $env:XESS_TEST_CALLS = $calls
    $env:XESS_TEST_SIG = 'intel'
    & "$root\scripts\get-intel-xess.ps1" -To $dest 6> $null
    foreach ($f in 'libxess.dll', 'libxell.dll', 'libxess_fg.dll', 'LICENSE.txt', 'third-party-programs.txt') {
        if (-not [IO.File]::Exists("$dest\$f")) { throw "missing extracted file $f" }
    }
    Write-Host 'ok   valid archive hash and Intel signature unpack all three DLLs and notices'

    # 4. Re-running when all files are already valid does not re-fetch.
    [IO.File]::WriteAllText($calls, '')
    & "$root\scripts\get-intel-xess.ps1" -To $dest 6> $null
    if ([IO.File]::ReadAllText($calls).Trim() -ne '') { throw 're-run with valid files should not re-fetch' }
    Write-Host 'ok   second run skips download when all three DLLs pass checks'

    # 5. If libxess_fg.dll on disk loses a valid Intel signature, re-run does not trust it and fetches again.
    $env:XESS_TEST_SIG = 'unsigned'
    $threw = $false
    try { & "$root\scripts\get-intel-xess.ps1" -To $dest 6> $null } catch { $threw = $_.Exception.Message -like '*not validly signed by Intel*' }
    if (-not $threw) { throw 'invalid signature on disk must trigger re-fetch and fail verification' }
    Write-Host 'ok   tampered libxess_fg.dll on disk is not trusted'

    Write-Host "get-intel-xess: all ok (PowerShell $($PSVersionTable.PSVersion))"
    exit 0
}
catch { Write-Host "FAIL $($_.Exception.Message)"; exit 1 }
finally {
    foreach ($v in 'XESS_TEST_ZIP', 'XESS_TEST_SIG', 'XESS_TEST_CALLS') { [Environment]::SetEnvironmentVariable($v, $null) }
    if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
}
