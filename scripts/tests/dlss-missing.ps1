# NVIDIA's DLSS files are missing: why the fetch failed is kept, and a start says it in its log; only where DLSS is wanted.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\dlss-missing.ps1 [-Work <folder>]      (pwsh too)
# Nothing is started and nothing goes over the network: a copy of get-nvidia-sdks.ps1 asks this PC itself, where nobody answers,
# and a copy of play-foxhound.ps1 ends where its settings are whole (as in weak-cpu.ps1).
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
if (-not $Work) { $Work = [IO.Path]::GetTempPath() }
$root = Join-Path $Work ("dlss [missing] player's {0}" -f $PID); $fails = 0; $count = 0
function Check([bool]$ok, [string]$what) { $script:count++; if (-not $ok) { Write-Host "FAIL $what"; $script:fails++ } }
$clear = { Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "Env:$($_.Name)" } }
$kept = @{}; Get-ChildItem Env:XIAOHU_*, Env:VICTORY_*, Env:GTA6_* -ErrorAction SilentlyContinue | ForEach-Object { $kept[$_.Name] = $_.Value }
$was = $env:LOCALAPPDATA, $env:TEMP, $env:TMP; $sh = (Get-Process -Id $PID).Path
try {
    & $clear
    $local = "$root\local"; $sdk = "$root\nvidia-sdk"; $bin = "$sdk\Streamline\bin\x64"
    foreach ($d in "$root\scripts", "$root\temp", $bin, "$local\victory\data\7952987A") { [void][IO.Directory]::CreateDirectory($d) }
    $env:LOCALAPPDATA = $local; $env:TEMP = $env:TMP = "$root\temp"
    . (Join-Path $scripts 'launch-checks.ps1')

    # ---- Why it failed, by the error ----
    $of = { param($Error1) try { throw $Error1 } catch { Get-FetchWhy $_ } }
    $wrap = { param($Inner) New-Object InvalidOperationException('outside', $Inner) }
    $got = @((& $of (New-Object IO.IOException('x', -2147024784))), (& $of (& $wrap (New-Object UnauthorizedAccessException('x')))), (& $of (New-Object ComponentModel.Win32Exception(5))),
        (& $of (& $wrap (New-Object Net.WebException('x', [Net.WebExceptionStatus]::NameResolutionFailure)))), (& $of (New-Object Net.WebException('x', (New-Object IO.IOException('full', -2147024784))))),
        (& $of (New-Object Exception('Not validly signed by NVIDIA, removed: sl.common.dll (NotSigned).'))), (& $of (New-Object FormatException('C:\Users\somebody\x')))) -join '|'
    Check ($got -cmatch '^room\|access\|(?:other Win32Exception \w+|access)\|net NameResolutionFailure\|room\|signed\|other FormatException [0-9A-F]{8}$') "the kind of an error, without its words, which have folders in them ($got)"

    # ---- The note ----
    Set-DlssFetchNote $sdk 'net Timeout'; $a = Get-DlssFetchNote $sdk; Set-DlssFetchNote $sdk 'room'; $b = Get-DlssFetchNote $sdk; Set-DlssFetchNote $sdk ''; $c = Get-DlssFetchNote $sdk
    Check ("$($a.Kind)/$($a.Code) $($b.Kind)/$($b.Code) $($c.Kind)/" -ceq 'net/Timeout room/ /') "kept, replaced, and gone with the first good fetch ($($a.Kind)/$($a.Code) $($b.Kind)/$($b.Code) $($c.Kind)/)"
    [IO.File]::WriteAllText("$root\file", 'x'); Set-DlssFetchNote "$root\file\nvidia-sdk" 'access'; $a = Get-DlssFetchNote "$root\file\nvidia-sdk"
    Check ($a.Kind -ceq 'access' -and [IO.File]::Exists("$root\temp\xiaohu-nvidia-sdk-fetch-failed.txt")) "a folder nobody can write into: it is kept elsewhere ($($a.Kind))"
    Set-DlssFetchNote $sdk ''
    [IO.File]::WriteAllText("$sdk\fetch-failed.txt", 'C:\Users\somebody was here'); Check (-not (Get-DlssFetchNote $sdk).Kind) 'what we did not write is not read out'; [IO.File]::Delete("$sdk\fetch-failed.txt")

    # ---- The fetch itself ----
    $t = [IO.File]::ReadAllText((Join-Path $scripts 'get-nvidia-sdks.ps1')); $from = 'https://github.com/NVIDIA-RTX/Streamline/releases/download/$StreamlineTag/streamline-sdk-$StreamlineTag.zip'
    Check ($t.Contains($from)) 'the address is where this test replaces it'
    $get = "$root\scripts\get-nvidia-sdks.ps1"; [IO.File]::WriteAllText($get, $t.Replace($from, 'https://127.0.0.1:9/nobody.zip'))
    [IO.File]::Copy((Join-Path $scripts 'launch-checks.ps1'), "$root\scripts\launch-checks.ps1")
    $said = ''; try { & $get *> $null } catch { $said = $_.Exception.Message }
    $n = Get-DlssFetchNote $sdk; Check ($said -match 'could not get' -and $n.Kind -ceq 'net' -and $n.Code) "nobody answers: a start that called it gets the error, and the reason is kept ($($n.Kind) $($n.Code); $said)"
    Set-DlssFetchNote $sdk ''
    $psi = New-Object Diagnostics.ProcessStartInfo($sh, "-NoProfile -ExecutionPolicy Bypass -File `"$get`""); $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
    $p = [Diagnostics.Process]::Start($psi); $e = $p.StandardError.ReadToEndAsync(); $o = $p.StandardOutput.ReadToEndAsync(); $over = $p.WaitForExit(120000)
    $n = Get-DlssFetchNote $sdk; Check ($over -and $p.ExitCode -ne 0 -and $n.Kind -ceq 'net' -and "$($o.Result)$($e.Result)" -match 'could not get') "the same from Get-NVIDIA-DLSS.cmd: the player reads it, and the reason is kept ($($p.ExitCode) $($n.Kind) $($n.Code))"
    $names = 'sl.interposer.dll', 'sl.common.dll', 'sl.dlss.dll', 'sl.dlss_g.dll', 'sl.reflex.dll', 'sl.pcl.dll', 'nvngx_dlss.dll', 'nvngx_dlssg.dll', 'nvngx_dlssd.dll'
    $fill = { foreach ($f in $names) { [IO.File]::WriteAllText("$bin\$f", 'made up') } }
    & $fill; try { & $get *> $null } catch { }
    $n = Get-DlssFetchNote $sdk; Check ($n.Kind -ceq 'signed' -and -not (Test-DlssFiles $bin)) "files without NVIDIA's signature: removed, and that is the reason ($($n.Kind))"
    & $fill; & $get -SkipSignatureCheck *> $null; Check (-not (Get-DlssFetchNote $sdk).Kind) 'all there: no reason is left'

    # ---- AMD's fetch, the same ----
    $t = [IO.File]::ReadAllText((Join-Path $scripts 'get-amd-fsr.ps1')); $from = 'https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/$Tag/Kits/FidelityFX'; Check ($t.Contains($from)) 'AMD: the address is where this test replaces it'
    $amd = "$root\scripts\get-amd-fsr.ps1"; [IO.File]::WriteAllText($amd, $t.Replace($from, 'https://127.0.0.1:9/nobody'))
    $said = ''; try { & $amd *> $null } catch { $said = $_.Exception.Message }
    $n = Get-DlssFetchNote "$root\amd-sdk"; $a = Get-DlssFetchWhyText $n 'en' -Amd; $b = Get-DlssFetchWhyText @{ Kind = 'room'; Code = '' } 'en' -Amd
    Check ($said -match 'could not get' -and $n.Kind -ceq 'net' -and $a -like "AMD's place on github.com*($($n.Code))*" -and $b -ceq $DlssEnglish.why_room -and -not (Get-DlssFetchNote $sdk).Kind) "AMD: nobody answers, and the reason is kept beside its own files ($($n.Kind) $($n.Code))"
    Check ((& $of (New-Object Exception('amd_fidelityfx_loader_dx12.dll is not the file this build was tested with (SHA-256 00); not kept'))) -ceq 'signed') 'AMD: another file than the one tried'

    # ---- What the player is told ----
    $ini = @{}; foreach ($f in $names) { [IO.File]::Delete("$bin\$f") }
    $a = Get-DlssNotice @{} $root 'en'; Set-DlssFetchNote $sdk 'net HTTP 403'; $b = Get-DlssNotice @{} $root 'en'; $c = Get-DlssNotice @{ XIAOHU_DLSS_PATH = 'E:\mine' } $root 'en'; Set-DlssFetchNote $sdk ''
    Check ($a.Get -and $a.Text -like '*PLAY gets them first*' -and $b.Get -and $b.Text -like '*could not be fetched*(HTTP 403)*' -and -not $c.Get -and $c.Text -like '*E:\mine*XIAOHU_DLSS_PATH*') "not fetched yet, failed, and an empty folder of the player's own"

    # ---- A start's log ----
    [IO.File]::WriteAllText("$root\scripts\launch-checks.ps1", [IO.File]::ReadAllText((Join-Path $scripts 'launch-checks.ps1')) + @"

function Get-SelectedCard([string]`$Named = '') { return [pscustomobject]@{ Name = 'NVIDIA GeForce RTX 4070'; DedicatedMB = [int64]12010; DriverVersion = ''; IsIntegrated = `$false } }
function Initialize-FsrFiles { }
function Test-StablePathEnabled { return `$false }
function Get-LaunchReadings { throw 'not read here' }
"@)
    $t = [IO.File]::ReadAllText((Join-Path $scripts 'play-foxhound.ps1')).Replace("`r`n", "`n")
    $a = $t.IndexOf("& (Join-Path `$PSScriptRoot 'cpu-check.ps1')"); $b = $t.IndexOf('# Auto-wire Xiaohu (XIAOHU_*) paths'); $c = $t.IndexOf('# Compute Xiaohu CLI budgets')
    if ($a -lt 0 -or $b -lt $a -or $c -lt $b) { throw 'play-foxhound.ps1 no longer has the three places this test cuts it at' }
    $t = $t.Substring(0, $a) + "`$exeParentDir = 'X:\game'`n" + $t.Substring($b, $c - $b) + "`n`$global:DlssOut = @(`$launchReasons)`nreturn`n"
    $play = "$root\scripts\play-foxhound.ps1"; [IO.File]::WriteAllText($play, $t.Replace('(Get-CimInstance Win32_ComputerSystem -OperationTimeoutSec 3 -ErrorAction Stop).TotalPhysicalMemory', '68719476736'))
    function Get-Said([string]$Lines, [string]$Rows, [string]$Note, [bool]$There = $false) {
        & $clear; $env:VICTORY_REPORT_DETAILS = '1'; $env:LOCALAPPDATA = $local; $global:DlssOut = @(); $global:XiaohuOwnFrameGen = $null; $global:XiaohuOwnSize = $null; $global:XiaohuOwnChoices = $null
        Set-DlssFetchNote $sdk $Note
        foreach ($x in @("$root\victory-settings.txt", $Lines), @("$local\victory\data\7952987A\settings.ini", $Rows)) { if ($x[1]) { [IO.File]::WriteAllText($x[0], $x[1] + "`r`n") } elseif ([IO.File]::Exists($x[0])) { [IO.File]::Delete($x[0]) } }
        if ($There) { [IO.File]::WriteAllText("$bin\nvngx_dlss.dll", 'x') } elseif ([IO.File]::Exists("$bin\nvngx_dlss.dll")) { [IO.File]::Delete("$bin\nvngx_dlss.dll") }
        $ErrorActionPreference = 'Continue'; & $play -Exe 'X:\game\game_scarlett_master.exe' -Build release -SeriesS -Res 1080 -Dlss performance -RenderScale 0.58 -FrameGen *> $null
        return (@($global:DlssOut | Where-Object { $_ -like 'Missing NVIDIA*' }) -join ' & ')
    }
    $base = 'Missing NVIDIA files: running without DLSS and frame generation.'
    foreach ($x in @(
            @('nothing chosen', '', '', '', $base), @('the last fetch failed', '', '', 'net NameResolutionFailure', "$base The last fetch failed: net NameResolutionFailure"),
            @('a folder of the player''s', "VICTORY_STREAMLINE_DIR=$root\empty", '', 'net Timeout', "$base The folder named for them has none."),
            @('FSR chosen in the file', "VICTORY_UPSCALER=fsr`r`nVICTORY_PC_FSR=1", '', 'net Timeout', ''), @('FSR chosen in the game', '', 'upscaler = fsr', 'net Timeout', ''), @('XeSS chosen', 'XIAOHU_UPSCALER=xess', '', '', ''))) {
        $got = Get-Said $x[1] $x[2] $x[3]; Check ($got -ceq $x[4]) "a start, $($x[0]): '$got'"
    }
    $got = Get-Said '' '' '' $true; Check (-not $got -and $global:DlssOut.Count -ge 0) "a start with the files: '$got'"
    # ---- The words ----
    & $clear; $holes = { param([string]$Text) (@([regex]::Matches($Text, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join ' ') }
    foreach ($f in [IO.Directory]::GetFiles((Join-Path (Split-Path $scripts -Parent) 'locales'), '*.json')) {
        $words = ([IO.File]::ReadAllText($f, [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
        $bad = @($DlssEnglish.Keys | Where-Object { $w = [string]$words."launcher.dlss.$_"; -not $w -or (& $holes $w) -cne (& $holes $DlssEnglish[$_]) -or ($f -like '*\en.json' -and $w -cne $DlssEnglish[$_]) })
        Check ($bad.Count -eq 0) "$([IO.Path]::GetFileName($f)): every line there ($($bad -join ', '))"
    }
} finally {
    & $clear; foreach ($k in $kept.Keys) { Set-Item "Env:$k" $kept[$k] }
    $env:LOCALAPPDATA, $env:TEMP, $env:TMP = $was
    Remove-Variable DlssOut -Scope Global -ErrorAction SilentlyContinue
    if ([IO.Directory]::Exists($root)) { try { [IO.Directory]::Delete($root, $true) } catch { Write-Host "left behind: $root" } }
}
if ($fails) { Write-Host "$fails of $count FAILED"; exit 1 }
Write-Host "dlss-missing: $count of $count ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
