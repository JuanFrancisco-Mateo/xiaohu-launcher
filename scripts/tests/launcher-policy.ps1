# Test of Xiaohu-Launcher.cmd startup, failure handling, self-replacement while open, and real update-helper swap,
# in a folder with spaces, brackets, parentheses and &.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\launcher-policy.ps1 [-Work <folder on an NTFS drive>]
# (pwsh too). Reads and changes no rule of this PC and opens no window: copies of the .cmd run stub shell scripts.
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
if (-not $Work) { $Work = $env:TEMP }
$root = Join-Path $Work ("policy [test] (1) & {0}" -f $PID)
$fails = 0
try {
    [void][IO.Directory]::CreateDirectory("$root\scripts")
    $gui = "$root\scripts\launcher-gui.ps1"
    $cmdPath = Join-Path $PSScriptRoot '..\..\Xiaohu-Launcher.cmd'
    $rawBytes = [IO.File]::ReadAllBytes($cmdPath)
    $nonAscii = @($rawBytes | Where-Object { $_ -gt 127 }).Count
    if ($nonAscii -eq 0) { Write-Host 'ok   Xiaohu-Launcher.cmd is ASCII only' } else { Write-Host "FAIL Xiaohu-Launcher.cmd has $nonAscii non-ASCII bytes"; $fails++ }
    $cmd = [Text.Encoding]::ASCII.GetString($rawBytes)
    $find = 'where pwsh >nul 2>nul && set "PSH=pwsh"'
    foreach ($s in $find, '%PSH% -NoProfile -ExecutionPolicy Bypass -STA -File "%PS1%" && exit /b 0') {
        if (-not $cmd.Contains($s)) { Write-Host "FAIL Xiaohu-Launcher.cmd no longer has: $s"; exit 1 }
    }
    foreach ($bad in 'reg query', 'Zone.Identifier', '-WindowStyle Hidden', 'start "Xiaohu Launcher" /min') {
        if ($cmd.Contains($bad)) { Write-Host "FAIL Xiaohu-Launcher.cmd should not contain: $bad"; $fails++ }
    }
    $anew = 'start "Xiaohu Launcher" /D "%~dp0." "%ComSpec%" /d /c .\Xiaohu-Launcher.cmd'
    if (-not $cmd.Contains($anew)) { Write-Host "FAIL Xiaohu-Launcher.cmd no longer has: $anew"; exit 1 }
    $patched = $cmd.Replace($find, 'rem stubbed').Replace('%PSH%', 'call "%~dp0stub-psh.cmd"').Replace($anew, 'echo A_WINDOW_OF_ITS_OWN "%~dp0."')
    [IO.File]::WriteAllText("$root\launcher.cmd", $patched, [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$root\stub-psh.cmd", "@echo off`r`necho STUB_ARGS %*`r`nif defined STUB_MSG echo %STUB_MSG%`r`nif defined STUB_OVERWRITE copy /Y `"%STUB_OVERWRITE%`" `"%~dp0launcher.cmd`" >nul`r`nexit /b %STUB_RC%`r`n", [Text.Encoding]::ASCII)

    function Invoke-Launcher([string]$Arg, [bool]$HasGui, [int]$StubRc, [string]$StubMsg, [string]$OverwriteWith = '') {
        [IO.File]::WriteAllText("$root\launcher.cmd", $patched, [Text.Encoding]::ASCII)
        if ($HasGui) { [IO.File]::WriteAllText($gui, '', [Text.Encoding]::ASCII) }
        elseif ([IO.File]::Exists($gui)) { [IO.File]::Delete($gui) }
        $cmdline = if ($Arg) { "/d /c `"`"$root\launcher.cmd`" $Arg`"" } else { "/d /c `"`"$root\launcher.cmd`"`"" }
        $psi = New-Object Diagnostics.ProcessStartInfo("$env:SystemRoot\System32\cmd.exe", $cmdline)
        $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
        $psi.EnvironmentVariables['XIAOHU_NO_PAUSE'] = '1'
        $psi.EnvironmentVariables['STUB_RC'] = "$StubRc"
        $psi.EnvironmentVariables['STUB_MSG'] = $StubMsg
        if ($OverwriteWith) { $psi.EnvironmentVariables['STUB_OVERWRITE'] = $OverwriteWith }
        $p = [Diagnostics.Process]::Start($psi)
        $p.StandardInput.Close()
        $err = $p.StandardError.ReadToEndAsync(); $out = $p.StandardOutput.ReadToEnd(); $p.WaitForExit()
        return [pscustomobject]@{ Code = $p.ExitCode; Out = $out; Err = $err.Result.Trim() }
    }

    $rMissing = Invoke-Launcher '' $false 0 ''
    if ($rMissing.Code -eq 1 -and $rMissing.Out -match 'extract the WHOLE zip') { Write-Host 'ok   missing script tells user to extract the whole zip (exit 1)' }
    else { Write-Host "FAIL missing script: code=$($rMissing.Code) out=$($rMissing.Out)"; $fails++ }

    $rOk = Invoke-Launcher '' $true 0 ''
    if ($rOk.Code -eq 0 -and $rOk.Out -match 'STUB_ARGS -NoProfile -ExecutionPolicy Bypass -STA -File' -and $rOk.Out -notmatch 'exited with an error' -and -not $rOk.Err) {
        Write-Host 'ok   normal launch runs PowerShell directly and exits 0'
    } else { Write-Host "FAIL normal launch: code=$($rOk.Code) out=$($rOk.Out) err=$($rOk.Err)"; $fails++ }

    $rBlocked = Invoke-Launcher '' $true 1 'running scripts is disabled on this system'
    if ($rBlocked.Code -eq 1 -and $rBlocked.Out -match 'running scripts is disabled' -and $rBlocked.Out -match 'exited with an error' -and $rBlocked.Out -match 'tick Unblock' -and $rBlocked.Out -match 'ExecutionPolicy' -and $rBlocked.Out -match 'Smart App Control') {
        Write-Host 'ok   non-zero exit keeps PowerShell error visible and prints unblock/policy/SAC help (exit 1)'
    } else { Write-Host "FAIL blocked launch: code=$($rBlocked.Code) out=$($rBlocked.Out) err=$($rBlocked.Err)"; $fails++ }

    $rSelf = Invoke-Launcher 'selftest' $true 0 ''
    if ($rSelf.Code -eq 0 -and $rSelf.Out -match 'STUB_ARGS .*-SelfTest') { Write-Host 'ok   selftest passes -SelfTest and returns exit 0' }
    else { Write-Host "FAIL selftest: code=$($rSelf.Code) out=$($rSelf.Out) err=$($rSelf.Err)"; $fails++ }

    $rSelfFail = Invoke-Launcher 'selftest' $true 2 ''
    if ($rSelfFail.Code -eq 2) { Write-Host 'ok   selftest propagates non-zero exit code (2)' }
    else { Write-Host "FAIL selftest exit code: code=$($rSelfFail.Code) out=$($rSelfFail.Out)"; $fails++ }

    # Replace Xiaohu-Launcher.cmd on disk while PowerShell is running (both shorter and much longer replacement, exit 0 and 1).
    $poisonLong = ((1..60 | ForEach-Object { 'echo CORRUPTED_READ_FROM_DISK' }) -join "`r`n") + "`r`nexit /b 99`r`n"
    [IO.File]::WriteAllText("$root\poison-long.cmd", $poisonLong, [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$root\poison-short.cmd", "@echo CORRUPTED_READ_FROM_DISK`r`nexit /b 99`r`n", [Text.Encoding]::ASCII)

    foreach ($case in @(
        @('replace-while-open (longer, exit 0)', 0, "$root\poison-long.cmd"),
        @('replace-while-open (shorter, exit 0)', 0, "$root\poison-short.cmd"),
        @('replace-while-open (longer, exit 1)', 1, "$root\poison-long.cmd"))) {
        $rRep = Invoke-Launcher '' $true $case[1] '' $case[2]
        $badOut = ($rRep.Out -match 'CORRUPTED_READ_FROM_DISK') -or ($rRep.Err -ne '')
        $wantHelp = ($case[1] -eq 0) -or ($rRep.Out -match 'exited with an error')
        if ($rRep.Code -eq $case[1] -and -not $badOut -and $wantHelp) {
            Write-Host "ok   $($case[0]) stayed in memory and exited $($rRep.Code)"
        } else {
            Write-Host "FAIL $($case[0]): code=$($rRep.Code) out=$($rRep.Out) err=$($rRep.Err)"; $fails++
        }
    }

    # Started by the update's helper, whose window is hidden: it goes on in a window of its own, and the hidden one ends.
    $hiddenDir = "$root\.xiaohu-update\stage0"
    [void][IO.Directory]::CreateDirectory($hiddenDir)
    [IO.File]::WriteAllText("$root\launcher.cmd", $patched, [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText($gui, '', [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$hiddenDir\apply-update.cmd", "@echo off`r`nsetlocal`r`nset `"INSTALL=%~dp0..\..`"`r`nendlocal & `"%INSTALL%\launcher.cmd`"`r`necho WENT_ON`r`n", [Text.Encoding]::ASCII)
    $psiHid = New-Object Diagnostics.ProcessStartInfo("$env:SystemRoot\System32\cmd.exe", "/d /c `"`"$hiddenDir\apply-update.cmd`"`"")
    $psiHid.UseShellExecute = $false; $psiHid.CreateNoWindow = $true
    $psiHid.RedirectStandardInput = $true; $psiHid.RedirectStandardOutput = $true; $psiHid.RedirectStandardError = $true
    $psiHid.EnvironmentVariables['XIAOHU_NO_PAUSE'] = '1'; $psiHid.EnvironmentVariables['STUB_RC'] = '0'
    $pHid = [Diagnostics.Process]::Start($psiHid)
    $pHid.StandardInput.Close()
    $hidErr = $pHid.StandardError.ReadToEndAsync(); $hidOut = $pHid.StandardOutput.ReadToEnd(); $pHid.WaitForExit()
    if ($pHid.ExitCode -eq 0 -and $hidOut -match 'A_WINDOW_OF_ITS_OWN' -and $hidOut -notmatch 'STUB_ARGS|WENT_ON' -and -not $hidErr.Result.Trim()) {
        Write-Host 'ok   started by the hidden update helper it goes on in a window of its own'
    } else { Write-Host "FAIL hidden update helper: code=$($pHid.ExitCode) out=$hidOut err=$($hidErr.Result)"; $fails++ }

    # PLAY-FASTER.cmd waits for the launcher too, and an update may replace it meanwhile: nothing of it may be read behind that call.
    $faster = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\..\PLAY-FASTER.cmd')).TrimEnd()
    if ($faster.EndsWith('call "%~dp0Xiaohu-Launcher.cmd" & exit /b')) { Write-Host 'ok   PLAY-FASTER.cmd ends in the line that opens the launcher' }
    else { Write-Host 'FAIL PLAY-FASTER.cmd has something behind the line that opens the launcher'; $fails++ }

    # End-to-end swap test using the real New-UpdateSwapHelperCmd from scripts\launcher-gui.ps1.
    $guiSrcPath = Join-Path $PSScriptRoot '..\launcher-gui.ps1'
    $parseErrs = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile($guiSrcPath, [ref]$null, [ref]$parseErrs)
    if ($parseErrs) { throw "launcher-gui.ps1 parse error: $parseErrs" }
    $fnNode = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -eq 'New-UpdateSwapHelperCmd' } | Select-Object -First 1
    if (-not $fnNode) { throw 'New-UpdateSwapHelperCmd not found in launcher-gui.ps1' }
    . ([scriptblock]::Create($fnNode.Extent.Text))

    $inst = Join-Path $root 'inst'
    $stage = Join-Path $inst '.xiaohu-update\stage1'
    $pkg = Join-Path $stage 'pkg'
    [void][IO.Directory]::CreateDirectory("$inst\scripts")
    [void][IO.Directory]::CreateDirectory($pkg)
    [IO.File]::WriteAllText("$inst\scripts\launcher-gui.ps1", '', [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$inst\VERSION", "4.1.1`n", [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$pkg\VERSION", "4.2.0`n", [Text.Encoding]::ASCII)
    [IO.File]::WriteAllText("$pkg\Xiaohu-Launcher.cmd", "@echo off`r`nrem replaced launcher with different byte length`r`necho NEW_LAUNCHER_STARTED>`"%~dp0restarted.txt`"`r`nexit /b 0`r`n", [Text.Encoding]::ASCII)

    # Real Xiaohu-Launcher.cmd in $inst, with %PSH% pointed at a small helper that signals ready, waits for swap.cmd to start, then exits 0.
    $instCmd = $cmd.Replace($find, 'rem stubbed').Replace('%PSH%', 'powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0stub-launcher.ps1"')
    [IO.File]::WriteAllText("$inst\Xiaohu-Launcher.cmd", $instCmd, [Text.Encoding]::ASCII)
    $stubPs1 = @'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
[IO.File]::WriteAllText((Join-Path $dir 'launcher.pid'), "$PID")
$deadline = [DateTime]::UtcNow.AddSeconds(15)
while (-not [IO.File]::Exists((Join-Path $dir 'go-exit.txt')) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 50 }
exit 0
'@
    [IO.File]::WriteAllText("$inst\stub-launcher.ps1", $stubPs1, [Text.Encoding]::ASCII)

    $psiOld = New-Object Diagnostics.ProcessStartInfo("$env:SystemRoot\System32\cmd.exe", "/d /c `"`"$inst\Xiaohu-Launcher.cmd`"`"")
    $psiOld.UseShellExecute = $false; $psiOld.CreateNoWindow = $true
    $psiOld.RedirectStandardInput = $true; $psiOld.RedirectStandardOutput = $true; $psiOld.RedirectStandardError = $true
    $psiOld.EnvironmentVariables['XIAOHU_NO_PAUSE'] = '1'
    $pOld = [Diagnostics.Process]::Start($psiOld)
    $pOld.StandardInput.Close()
    $oldOutTask = $pOld.StandardOutput.ReadToEndAsync()
    $oldErrTask = $pOld.StandardError.ReadToEndAsync()

    $pidFile = Join-Path $inst 'launcher.pid'
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    while (-not [IO.File]::Exists($pidFile) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 50 }
    if (-not [IO.File]::Exists($pidFile)) { throw 'stub launcher did not write PID' }
    $waitPid = [int]([IO.File]::ReadAllText($pidFile).Trim())

    $helperCmd = New-UpdateSwapHelperCmd -HelperPath "$stage\swap.cmd" -WaitPid $waitPid -InstallDir $inst -ExtractedRoot $pkg -DeferredRelPaths @('Xiaohu-Launcher.cmd', 'VERSION') -StagingDir $stage
    $psiSwap = New-Object Diagnostics.ProcessStartInfo("$env:SystemRoot\System32\cmd.exe", "/d /c `"`"$helperCmd`"`"")
    $psiSwap.WorkingDirectory = $inst
    $psiSwap.UseShellExecute = $false; $psiSwap.CreateNoWindow = $true
    $psiSwap.RedirectStandardInput = $true; $psiSwap.RedirectStandardOutput = $true; $psiSwap.RedirectStandardError = $true
    $pSwap = [Diagnostics.Process]::Start($psiSwap)
    $pSwap.StandardInput.Close()
    $swapOutTask = $pSwap.StandardOutput.ReadToEndAsync()
    $swapErrTask = $pSwap.StandardError.ReadToEndAsync()

    # Let the old launcher exit now that swap.cmd is watching its PID.
    [IO.File]::WriteAllText((Join-Path $inst 'go-exit.txt'), '1', [Text.Encoding]::ASCII)

    if (-not $pOld.WaitForExit(15000)) { try { $pOld.Kill() } catch { }; throw 'old Xiaohu-Launcher.cmd hung' }
    if (-not $pSwap.WaitForExit(20000)) { try { $pSwap.Kill() } catch { }; throw 'swap.cmd hung' }

    $newVer = ([IO.File]::ReadAllText("$inst\VERSION")).Trim()
    $restarted = if ([IO.File]::Exists("$inst\restarted.txt")) { ([IO.File]::ReadAllText("$inst\restarted.txt")).Trim() } else { '' }
    $oldErr = $oldErrTask.Result.Trim()
    $swapErr = $swapErrTask.Result.Trim()
    if ($pOld.ExitCode -eq 0 -and -not $oldErr -and $pSwap.ExitCode -eq 0 -and -not $swapErr -and $newVer -eq '4.2.0' -and $restarted -eq 'NEW_LAUNCHER_STARTED') {
        Write-Host 'ok   real New-UpdateSwapHelperCmd replaced Xiaohu-Launcher.cmd, old cmd exited 0, new cmd started cleanly'
    } else {
        Write-Host "FAIL real swap: old=$($pOld.ExitCode) oldErr='$oldErr' swap=$($pSwap.ExitCode) swapErr='$swapErr' ver='$newVer' restarted='$restarted'"
        $fails++
    }
}
finally { if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) } }
if ($fails) { Write-Host "$fails FAILED"; exit 1 }
Write-Host "launcher startup, policy error handling and update swap: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
