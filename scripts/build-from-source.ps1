# Builds both engines of Xiaohu from the sources in this folder and puts them where Xiaohu-Launcher.cmd looks for them.
# Build-From-Source.cmd in the folder above runs this. Windows PowerShell 5.1 and PowerShell 7. ASCII only.
#
#   Classic   cargo build --release --locked -p victory                               -> target\release\victory.exe
#   Native    the same in native\ (a workspace of its own): -p xiaohu-native -p xiaohu-native-maker
#                                                                                     -> target\native\... (copied)
#   D3D12Core.dll from Microsoft, by scripts\get-d3d12.ps1, where it is not there yet
#
# It looks first whether all that is needed is there, and stops at the first error with cargo's own words. It installs nothing itself
# (rustup fetches the version of Rust that rust-toolchain.toml names) and writes only into target\ and native\target\.
#   -Force   also in a finished package, whose programs are ready: they are replaced, and its RELEASE\verify.ps1 no longer passes then
param([switch]$Force)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false   # (cargo talks on the error stream too; its exit code counts.)
$repo = Split-Path $PSScriptRoot -Parent
$native = Join-Path $repo 'native'
$ready = @()

function Stop-Build([string[]]$Lines) {
    Write-Host ''
    foreach ($l in $Lines) { Write-Host $l }
    if ($script:ready.Count) { Write-Host ''; Write-Host "Ready so far: $($script:ready -join ', ')." }
    exit 1
}

# cargo, also where rustup has just put it and this window does not know of it yet.
function Find-Cargo {
    $c = Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($c) { return $c.Source }
    foreach ($d in $env:CARGO_HOME, $(if ($env:USERPROFILE) { Join-Path $env:USERPROFILE '.cargo' })) {
        if ($d -and [IO.File]::Exists((Join-Path $d 'bin\cargo.exe'))) { return (Join-Path $d 'bin\cargo.exe') }
    }
    return ''
}

# Microsoft's C++ tools: asked of Visual Studio's own installer, or this is one of their windows.
function Test-CppTools {
    if ($env:VCINSTALLDIR -or (Get-Command cl.exe -CommandType Application -ErrorAction SilentlyContinue)) { return $true }
    $ask = Join-Path "${env:ProgramFiles(x86)}" 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not [IO.File]::Exists($ask)) { return $false }
    $at = & $ask -products * -latest -prerelease -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    return [bool]"$at".Trim()
}

# dxc.exe of the Windows SDK compiles our shaders. Looked for where the builds look: DXC, the SDK's folder, PATH.
function Test-ShaderCompiler {
    if ($env:DXC) { return [bool](Get-Command $env:DXC -CommandType Application -ErrorAction SilentlyContinue) }
    $kits = Join-Path "${env:ProgramFiles(x86)}" 'Windows Kits\10\bin'
    if ([IO.Directory]::Exists($kits)) { foreach ($d in [IO.Directory]::GetDirectories($kits)) { if ([IO.File]::Exists("$d\x64\dxc.exe")) { return $true } } }
    return [bool](Get-Command dxc.exe -CommandType Application -ErrorAction SilentlyContinue)
}

# One build. --target-dir: always this folder's own, also where CARGO_TARGET_DIR or a config of cargo's names another.
function Invoke-Cargo([string]$Name, [string]$In, [string[]]$Packages, [string]$Into) {
    $say = @('build', '--release', '--locked') + @($Packages | ForEach-Object { '-p', $_ })
    Write-Host ''
    Write-Host "== $Name, in ${In}: cargo $($say -join ' ')"
    Push-Location -LiteralPath $In
    try { & $script:cargo @say --target-dir $Into | Out-Host; $code = $LASTEXITCODE } finally { Pop-Location }
    if ($code) { Stop-Build "$Name was not built: cargo ended with $code. What it says above is the reason; the first line with 'error' counts." }
}

foreach ($f in 'Cargo.toml', 'apps\xiaohu\Cargo.toml', 'native\Cargo.toml', 'rust-toolchain.toml') {
    if (-not [IO.File]::Exists((Join-Path $repo $f))) { Stop-Build "$f is not in this folder: these are not the whole sources. Take them from our GitHub page again (Code, Download ZIP, or git clone)." }
}
if (-not $Force -and [IO.File]::Exists((Join-Path $repo 'RELEASE\MANIFEST.txt'))) {
    Stop-Build 'This is the finished package: both engines are in it, and there is nothing to build. Start Xiaohu-Launcher.cmd.',
        'To build all the same, take the sources from our GitHub page into a folder of their own.'
}

# ---- What is needed ---------------------------------------------------------------------------------------------

$cargo = Find-Cargo
$missing = @()
if (-not $cargo) { $missing += 'Rust (cargo): https://rustup.rs, or: winget install Rustlang.Rustup' }
if (-not (Test-CppTools)) { $missing += 'Microsoft''s C++ build tools: https://visualstudio.microsoft.com/visual-cpp-build-tools/, there "Desktop development with C++" (the Windows SDK is part of it)' }
if (-not (Test-ShaderCompiler)) { $missing += 'The Windows 10 or 11 SDK (dxc.exe, which compiles the shaders): https://developer.microsoft.com/windows/downloads/windows-sdk/' }
if ($missing.Count) { Stop-Build (@('To build Xiaohu this is still missing:') + @($missing | ForEach-Object { "  - $_" }) + @('Install it, open a new window, and start Build-From-Source.cmd again.')) }

# (In this folder: rustup goes by rust-toolchain.toml and fetches that version now if it is not there.)
$want = [regex]::Match([IO.File]::ReadAllText((Join-Path $repo 'rust-toolchain.toml')), '(?m)^\s*channel\s*=\s*"([^"]+)"').Groups[1].Value
Write-Host "Rust $want (rust-toolchain.toml) ..."
Push-Location -LiteralPath $repo
try { $about = @(& $cargo -vV); $code = $LASTEXITCODE } finally { Pop-Location }
if ($code) { Stop-Build "cargo did not start (it ended with $code); its reason stands above." }
Write-Host "  $($about[0])"
$onHost = "$(@($about -match '^host:')[0])" -replace '^host:\s*', ''
if ($onHost -and $onHost -ne 'x86_64-pc-windows-msvc') { Stop-Build "This Rust builds for $onHost. Xiaohu needs x86_64-pc-windows-msvc: rustup set default-host x86_64-pc-windows-msvc" }
if ("$($about[0])" -notlike "cargo $want *") { Write-Host "  (This is not $want. With Rust from rustup.rs it would be chosen by itself; if the build fails, that is the first thing to mend.)" }
if ($env:CARGO_TARGET_DIR) { Write-Host '  (CARGO_TARGET_DIR is not used here: the launcher looks in this folder.)' }

# ---- The builds -------------------------------------------------------------------------------------------------

# (With a target named there cargo would put the programs one folder further in. Taken back at the end.)
$wasTarget = $env:CARGO_BUILD_TARGET
$env:CARGO_BUILD_TARGET = $null
try {
    Invoke-Cargo 'Classic' $repo @('victory') (Join-Path $repo 'target')
    if (-not [IO.File]::Exists((Join-Path $repo 'target\release\victory.exe'))) { Stop-Build 'cargo ended well, but target\release\victory.exe is not there. (Does a config of cargo name another target?)' }
    $ready += 'Classic'

    Invoke-Cargo 'Native' $native @('xiaohu-native', 'xiaohu-native-maker') (Join-Path $native 'target')
    $from = Join-Path $native 'target\release'; $to = Join-Path $repo 'target\native'
    # As in the package: the starter, and beside it a folder with the two parts it makes the game's program from. (The starter last: with
    # it the launcher offers Native.)
    $files = @(@("$from\xiaohu_native.dll", "$to\native"), @("$from\xiaohu-native-maker.exe", "$to\native"), @("$native\LICENSE", $to), @("$native\PROGRAM-LICENSE.txt", $to), @("$from\xiaohu-native.exe", $to))
    foreach ($f in $files) { if (-not [IO.File]::Exists($f[0])) { Stop-Build "cargo ended well, but $($f[0]) is not there. (Does a config of cargo name another target?)" } }
    [void][IO.Directory]::CreateDirectory("$to\native")
    foreach ($f in $files) {
        try { Copy-Item -LiteralPath $f[0] -Destination $f[1] -Force }
        catch { Stop-Build "$([IO.Path]::GetFileName($f[0])) could not be put into $($f[1]): $($_.Exception.Message)", 'If the game is running, close it and start this again: what is built is kept.' }
    }
    $ready += 'Native'
} finally { $env:CARGO_BUILD_TARGET = $wasTarget }

# ---- Microsoft's Direct3D 12 runtime ----------------------------------------------------------------------------

$core = Join-Path $repo 'target\release\D3D12\D3D12Core.dll'
if (-not [IO.File]::Exists($core)) {
    Write-Host ''
    Write-Host '== D3D12Core.dll, which both engines need (what Get-D3D12.cmd does)'
    # (Without the .cmd's last line, which waits for a key. And as there: started from PowerShell 7, Windows PowerShell would look for its
    # own commands in the wrong place.)
    $wasPath = $env:PSModulePath
    $env:PSModulePath = $null
    try { & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'get-d3d12.ps1') | Out-Host } finally { $env:PSModulePath = $wasPath }
    if (-not [IO.File]::Exists($core)) { Stop-Build 'D3D12Core.dll did not come; the reason stands above. Run Get-D3D12.cmd again later: nothing has to be built anew for it.' }
}

Write-Host ''
Write-Host 'All is ready:'
Write-Host '  Classic  target\release\victory.exe'
Write-Host '  Native   target\native\xiaohu-native.exe'
Write-Host 'Start Xiaohu-Launcher.cmd and choose the engine on the page Play.'
if (-not [IO.File]::Exists((Join-Path $native 'lists\created-pipelines.bin'))) {
    Write-Host ''
    Write-Host 'One thing is only in the release zip: native\lists (62 MB), the list of what Native prepares before you play. Without it the game'
    Write-Host 'compiles more while you play, and stutters more at first. Copy that folder from the zip into native\ here.'
}
exit 0
