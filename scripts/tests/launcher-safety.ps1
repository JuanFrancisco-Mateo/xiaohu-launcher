# Run the relevant functions alone with synthetic inputs. No game, UI, driver or real user files.
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
function Read-ScriptAst([string]$Name) {
    $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts "$Name.ps1"), [ref]$null, [ref]$errors)
    if ($errors) { throw "$errors" }
    return $ast
}
function Get-TestFunctions([string]$Name, [string[]]$Functions) {
    $ast = Read-ScriptAst $Name
    foreach ($fn in $Functions) {
        $node = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -eq $fn }
        if (-not $node) { throw "Missing $fn" }
        $node.Extent.Text
    }
}
. ([scriptblock]::Create((Get-TestFunctions launch-checks @('Get-StableTarget','ConvertFrom-StablePath','Split-RunningGameProcesses','Resolve-RunningGameProcesses','Get-LeftoverGameDecision')) -join "`n"))
& {
    $repo = 'E:\fake'
    function Get-Process { [pscustomobject]@{ MainWindowHandle = [IntPtr]::Zero; StartTime = [datetime]::UtcNow.AddMinutes(-1) } }
    $old = [pscustomobject]@{ ProcessId = 101; CommandLine = ' '; ExecutablePath = "$repo\victory.exe" }
    if ((Resolve-RunningGameProcesses @($old) $repo).StartingUpLocal.Count -ne 1) { throw 'Blank command was trusted' }
}
. ([scriptblock]::Create((Get-TestFunctions launch-checks @('Get-NamedLine','Resolve-NvidiaShaderHeapMB','Get-RecommendedNvidiaShaderHeapMB','Test-NvidiaCard','Test-AmdCard')) -join "`n"))
& {
    $repo = 'E:\fake'
    $card6BelowMB = 7000
    function Read-VictorySettingsMap { @{ XIAOHU_ADAPTER = 'RTX 2060' } }
    function Get-SimulatedVramMB { 0 }
    function Get-SelectedCard([string]$Named) {
        if ($Named -eq 'RTX 2060') { return @{ Name = 'GeForce RTX 2060'; DedicatedMB = 6144 } }
        return @{ Name = 'GeForce RTX 4070'; DedicatedMB = 12288 }
    }
    $choice = (Read-ScriptAst fix-nvidia-shader-heap).EndBlock.Statements | Where-Object { $_.Extent.Text -like 'if (*Resolve-NvidiaShaderHeapMB*' }
    $choose = [scriptblock]::Create("param([int]`$MB = 2048)`n$($choice.Extent.Text)`n`$MB")
    if ((& $choose) -ne 1024 -or (& $choose -MB 2048) -ne 2048) { throw 'Wrong manual shader heap size' }
}
. ([scriptblock]::Create((Get-TestFunctions report @('Get-HeaderSwitches','Get-ModeText','Format-RunModeLine')) -join "`n"))
& {
    $header = '# console=series-x build=release switches: VICTORY_MENU_RES=1080 VICTORY_DLSS_MODE=quality VICTORY_FSR_FRAMEGEN=4 VICTORY_FRAMEGEN_X=2'
    $run = @{ Header = "$header VICTORY_LAUNCHER_MODE=9" }
    if ((Format-RunModeLine $run) -notlike 'Series X 1080*FSR*2x (mode 9)') { throw 'Lost mode 9' }
    $run.InEffectMode = @{ console = 'Series X'; launcher_mode = '9 (launcher)' }
    if ((Format-RunModeLine $run) -ne 'Series X, launcher mode 9 (launcher)') { throw 'Lost in-effect mode' }
    foreach ($suffix in '', ' VICTORY_LAUNCHER_MODE=90') {
        if ((Get-ModeText ($header + $suffix)) -like '*(mode *') { throw 'Guessed an ambiguous mode' }
    }
}
. ([scriptblock]::Create((Get-TestFunctions launch-checks 'Resolve-FrameGenTimes') -join "`n"))
. ([scriptblock]::Create((Get-TestFunctions launcher-gui 'Get-FgSmallCardHint') -join "`n"))
& {
    foreach ($hzPair in @(@(60,144), @(144,60), @(144,144))) {
        $expected = if ($hzPair[0] -eq 60) { 2 } else { 4 }
        if ((Resolve-FrameGenTimes 4 auto $true 8176 $false { $hzPair[0] } $true).Times -ne $expected) { throw 'Wrong multiplier' }
        if ((Resolve-FrameGenTimes 4 mvfg $true 8176 $false { throw 'Unexpected probe' } $true).Times -ne 4) { throw 'Explicit MVFG capped' }
    }
    if ((Get-FgSmallCardHint 4x 8176 -Keep $true) -like '*capped*') { throw 'Unconditional cap hint' }
}
. ([scriptblock]::Create((Get-TestFunctions launcher-gui 'Start-Report') -join "`n"))
& {
    $ui = @{ RepCopy = @{}; RepMake = @{}; RepStatus = @{}; RepText = @{} }
    function Get-ReportShell { 'mock' }
    function Start-Background { & $args[2] $result $null }
    foreach ($result in @(@{ Code = 1; Out = 'partial'; Err = 'private' }, @{ Code = 0; Out = ''; Err = 'private' })) {
        $ui.RepCopy.IsEnabled = $true
        $ui.RepText.Text = 'old'
        Start-Report
        if ($ui.RepCopy.IsEnabled -or $ui.RepText.Text -or $script:ReportDone) { throw 'Failed report can be copied' }
    }
    $result = @{ Code = 0; Out = 'filtered'; Err = 'private' }
    Start-Report
    if (-not $ui.RepCopy.IsEnabled -or $ui.RepText.Text -ne 'filtered') { throw 'Expected filtered report' }
}
. ([scriptblock]::Create((Get-TestFunctions tester 'Test-RunLogName') -join [char]10))
foreach ($n in 'playlist.txt','unrelated.log','xiaohu-v3-note.log','victory-nvidia-20261225-120000-1.log.bak','launcher-leftover.log') {
    if (Test-RunLogName $n) { throw "Included unrelated log $n" }
}
foreach ($n in 'xiaohu-v3-20261225-120000-7.log','victory-nvidia-20261225-120000-111.log') {
    if (-not (Test-RunLogName $n)) { throw "Missed run log $n" }
}
. ([scriptblock]::Create((Get-TestFunctions tester 'New-ResultZip') -join [char]10))
& {
    function Say { }
    function New-Cleaner { throw 'Filter reached' }
    function Invoke-WithRoom { throw 'Packing without privacy filter' }
    $script:privacyOk = $false
    if (New-ResultZip @{}) { throw 'Unfiltered archive' }
    $script:privacyOk = $true
    try { New-ResultZip @{}; throw 'Missing retry' } catch { if ($_.Exception.Message -ne 'Filter reached') { throw } }
}
. ([scriptblock]::Create((Get-TestFunctions tester @('Invoke-Test','Complete-Run')) -join [char]10))
& {
    function Say { }
    function Say-Title { }
    function Write-Host { }
    function Save-State { }
    function Get-RunningGame { }
    function Ask($text) { if ($text -like '*leave this test out*') { 's' } else { 'go' } }
    function Invoke-Start {
        if ($test.skipped) { throw 'Skipped test repeated' }
        return @{ outcome = 'did not start' }
    }
    $test = @{ starts = @(@{}, @{}) }
    if (-not (Invoke-Test @{} $test @{ Both = @{} } @()) -or -not $test.skipped) { throw 'Skip stopped all tests' }
}
foreach ($locale in Get-ChildItem -LiteralPath (Join-Path (Split-Path $scripts -Parent) 'locales') -Filter '*.json') {
    $msg = (ConvertFrom-Json ([IO.File]::ReadAllText($locale.FullName))).messages.'status.fg_waits_vram'
    $line = $msg -f 'DLSS',512,288
    if ($line -notlike '*DLSS*512*288*' -or $line -like '*512 of 288*') { throw "Wrong free or required memory in $locale" }
}
. ([scriptblock]::Create((Get-TestFunctions launcher-gui @('Write-AtomicUtf8File','ConvertTo-SettingEntry','Read-SettingsFile','Write-SettingsFile','Set-SettingEntry','Remove-SettingEntry','Read-SettingsForChange')) -join "`n"))
. ([scriptblock]::Create((Get-TestFunctions camera-suite 'Set-CameraSuiteSwitch') -join "`n"))
& {
    $base = if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { $env:TEMP }
    $root = Join-Path $base ("cs-switch-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
    $oldDir = Join-Path $root 'old'
    $newDir = Join-Path $root 'new'
    [void][IO.Directory]::CreateDirectory($oldDir)
    [void][IO.Directory]::CreateDirectory($newDir)
    try {
        $SelfTest = $false; $Snapshot = $false
        $SettingsName = 'victory-settings.txt'
        $OlderLineMark = '# from the older file, not in effect here: '
        $CameraSuiteSwitch = 'XIAOHU_CAMERA_SUITE'
        $ChoiceRows = @()
        $oldFile = Join-Path $oldDir $SettingsName
        $newFile = Join-Path $newDir $SettingsName
        function Get-OldSettingsFile { return $oldFile }
        function Get-WindowGameIni { return '' }
        $seed = "# prior`r`nXIAOHU_LANGUAGE=pl`r`nXIAOHU_NO_MODS=1`r`nXIAOHU_DATA_DIR=E:\old`r`n"
        [IO.File]::WriteAllText($oldFile, $seed)
        Set-CameraSuiteSwitch $newFile '1'
        $got = [IO.File]::ReadAllText($newFile)
        if ($got -notlike '*XIAOHU_LANGUAGE=pl*' -or $got -notlike '*XIAOHU_NO_MODS=1*' -or $got -notlike "*${OlderLineMark}XIAOHU_DATA_DIR=E:\old*" -or $got -notlike '*XIAOHU_CAMERA_SUITE=1*') {
            throw "Older settings were lost when enabling camera suite: $got"
        }
        if ([IO.File]::ReadAllText($oldFile) -cne $seed) { throw 'Old settings file was modified' }
        Remove-Item -LiteralPath $newFile -Force
        Set-CameraSuiteSwitch $newFile ''
        if (Test-Path -LiteralPath $newFile) { throw 'Removing absent camera suite switch should not create local file' }
        [IO.File]::WriteAllText($oldFile, $seed + "XIAOHU_CAMERA_SUITE=1`r`n")
        Set-CameraSuiteSwitch $newFile ''
        $gotRm = [IO.File]::ReadAllText($newFile)
        if ($gotRm -notlike '*XIAOHU_LANGUAGE=pl*' -or $gotRm -notlike '*XIAOHU_CAMERA_SUITE=0*' -or $gotRm -like '*XIAOHU_CAMERA_SUITE=1*') {
            throw "Removing old camera suite switch failed: $gotRm"
        }
        # Switched on in the F1 menu alone: the game would carry that choice into the file again.
        [IO.File]::WriteAllText($oldFile, $seed)
        Remove-Item -LiteralPath $newFile -Force
        function Get-WindowGameIni { return 'settings.ini' }
        function Read-VictorySettingsMap { return @{} }
        function Read-GameIniRows { return @{ camera_suite = $iniSays } }
        $iniSays = 'off'
        Set-CameraSuiteSwitch $newFile ''
        if (Test-Path -LiteralPath $newFile) { throw 'A camera suite that is off in settings.ini needs no line' }
        $iniSays = 'on'
        Set-CameraSuiteSwitch $newFile ''
        if ([IO.File]::ReadAllText($newFile) -notlike '*XIAOHU_CAMERA_SUITE=0*') { throw 'The F1 menu choice would bring the removed camera suite back' }
    } finally {
        if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
    }
}
. ([scriptblock]::Create((Get-TestFunctions launch-checks @('Test-AmdCard','Test-NvidiaCard','Test-CardWithoutDlss','Test-RtxCard','Test-DlssNotWanted','Test-RtxDlssMissing')) -join "`n"))
& {
    foreach ($yes in 'NVIDIA GeForce RTX 4070', 'NVIDIA GeForce RTX 2060', 'NVIDIA GeForce RTX 5080', 'NVIDIA RTX 4000 Ada Generation', 'NVIDIA RTX PRO 6000 Blackwell', 'Quadro RTX 6000', 'NVIDIA L40S') {
        if (-not (Test-RtxCard $yes)) { throw "Missed RTX card: $yes" }
    }
    foreach ($no in '', 'AMD Radeon RX 9070 XT', 'Intel(R) Arc(TM) B580 Graphics', 'NVIDIA GeForce GTX 1660', 'NVIDIA GeForce GTX 1080 Ti', 'NVIDIA GeForce GT 1030') {
        if (Test-RtxCard $no) { throw "Non-RTX treated as RTX: $no" }
    }
    $savedUp = $env:XIAOHU_UPSCALER; $savedVUp = $env:VICTORY_UPSCALER
    try {
        Remove-Item Env:XIAOHU_UPSCALER, Env:VICTORY_UPSCALER -ErrorAction SilentlyContinue
        if (-not (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{} @{})) { throw 'Missing DLSS on RTX was not flagged' }
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $true @{} @{}) { throw 'Present DLSS on RTX was flagged' }
        if (Test-RtxDlssMissing 'AMD Radeon RX 9070 XT' $false @{} @{}) { throw 'Non-RTX without DLSS was flagged' }
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{ XIAOHU_UPSCALER = 'off' } @{}) { throw 'XIAOHU_UPSCALER=off was not respected' }
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{ VICTORY_UPSCALER = 'off' } @{}) { throw 'VICTORY_UPSCALER=off was not respected' }
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{ VICTORY_UPSCALER = ''; VICTORY_MENU_DLSS = 'off'; VICTORY_PC_FSR = '' } @{}) { throw 'VICTORY_MENU_DLSS=off was not respected' }
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{} @{ upscaler = 'off' }) { throw 'settings.ini upscaler=off was not respected' }
        if (-not (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{ VICTORY_UPSCALER = '' } @{ upscaler = 'off' })) { throw 'Default in victory-settings.txt did not override old settings.ini off' }
        if (-not (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{ VICTORY_MENU_DLSS = 'quality' } @{ upscaler = 'off' })) { throw 'Mode in victory-settings.txt did not override old settings.ini off' }
        if (-not (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{} @{ upscaler = 'dlss' })) { throw 'settings.ini upscaler=dlss was wrongly treated as off' }
        foreach ($m in @{ VICTORY_UPSCALER = 'fsr'; VICTORY_PC_FSR = '1' }, @{ VICTORY_PC_FSR = '1' }, @{ XIAOHU_UPSCALER = 'fsr' }, @{ XIAOHU_UPSCALER = '2' }, @{ VICTORY_UPSCALER = 'xess'; VICTORY_PC_FSR = '' }, @{ XIAOHU_UPSCALER = 'xess' }) {
            if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false $m @{}) { throw "another upscaler was chosen, and the files were called missing: $($m.Keys) $($m.Values)" }
        }
        foreach ($r in 'fsr', '2', 'xess', '0') { if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{} @{ upscaler = $r }) { throw "settings.ini upscaler=$r was called missing" } }
        foreach ($m in @{ XIAOHU_UPSCALER = 'dlss' }, @{ VICTORY_UPSCALER = 'default' }, @{ VICTORY_UPSCALER = 'dlss'; VICTORY_PC_FSR = '' }) { if (-not (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false $m @{ upscaler = 'fsr' })) { throw "DLSS is wanted, and nothing was said: $($m.Keys) $($m.Values)" } }
        $env:XIAOHU_UPSCALER = 'off'
        if (Test-RtxDlssMissing 'NVIDIA GeForce RTX 4070' $false @{} @{}) { throw 'Env XIAOHU_UPSCALER=off was not respected' }
    } finally {
        if ($null -ne $savedUp) { $env:XIAOHU_UPSCALER = $savedUp } else { Remove-Item Env:XIAOHU_UPSCALER -ErrorAction SilentlyContinue }
        if ($null -ne $savedVUp) { $env:VICTORY_UPSCALER = $savedVUp } else { Remove-Item Env:VICTORY_UPSCALER -ErrorAction SilentlyContinue }
    }
}
