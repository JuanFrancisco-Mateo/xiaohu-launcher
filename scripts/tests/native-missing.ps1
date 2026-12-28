# native-missing.ps1: PLAY starts Classic whatever has become of scripts\launcher-native.ps1: missing (a virus scanner), cut in the
# middle, or breaking off while it loads. The launcher's own functions, taken out of launcher-gui.ps1, with stand-ins for all they
# call; nothing is started.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\native-missing.ps1 [-Scripts <folder>]     (pwsh too)
param([string]$Scripts = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = 'Stop'
$from = $Scripts
$root = Join-Path $(if (Test-Path -LiteralPath 'E:\vt\tmp' -PathType Container) { 'E:\vt\tmp' } else { [IO.Path]::GetTempPath() }) "native-missing-$PID"
$whole = [IO.File]::ReadAllText((Join-Path $from 'launcher-native.ps1'))
$tree = [Management.Automation.Language.Parser]::ParseFile((Join-Path $from 'launcher-gui.ps1'), [ref]$null, [ref]$null)
$defs = @{}
# (Those of the script itself: its self-test has others of the same names further in.)
foreach ($f in $tree.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.FunctionDefinitionAst] }) { if (-not $defs.ContainsKey($f.Name)) { $defs[$f.Name] = $f } }
$taken = 'Start-Game', 'Start-GameNow', 'Confirm-ClearLeftoverGameProcesses', 'Get-ChosenEngine', 'Update-EngineUi', 'Show-LastNativeStart', 'Wait-NativeWork'
$natives = @([regex]::Matches($whole, '(?m)^function ([\w-]+)') | ForEach-Object { $_.Groups[1].Value })
# The lines that load it, as they stand there.
$at = $tree.Extent.Text.IndexOf('$script:NativeScriptReady = $false')
$load = $tree.Extent.Text.Substring($at, $tree.Extent.Text.IndexOf("`n", $tree.Extent.Text.IndexOf("'launcher-native.ps1'", $at)) - $at)
# Everything these functions call is a stand-in that says nothing, but for the parts of the second engine: calling one that is not there must show.
$calls = @(foreach ($n in $taken) { $defs[$n].Body.FindAll({ param($x) $x -is [Management.Automation.Language.CommandAst] }, $true) | ForEach-Object { $_.GetCommandName() } }) | Where-Object { $_ } | Select-Object -Unique
$stand = @($calls | Where-Object { $_ -notin $taken -and $_ -notin $natives -and ($defs.ContainsKey($_) -or -not (Get-Command $_ -ErrorAction SilentlyContinue)) })
$bad = 0; $count = 0
function Try-Play([string]$Name, $Text, [string]$Want, [bool]$Chosen = $false) {
    $repo = Join-Path $root ($Name -replace '\W', '-'); $scripts = Join-Path $repo 'scripts'
    foreach ($d in $scripts, "$repo\target\native\native") { [void][IO.Directory]::CreateDirectory($d) }
    [IO.File]::WriteAllText("$repo\target\native\xiaohu-native.exe", 'x'); [IO.File]::WriteAllText("$repo\PLAY.cmd", 'x')
    if ($null -ne $Text) { [IO.File]::WriteAllText("$scripts\launcher-native.ps1", $Text) }
    $script:Started = ''; $script:Said = @()
    $script:Engine = 'classic'; $script:EngineForced = ''; $script:Readings = $null; $script:PreloadCmd = $null; $script:PbProc = $null; $script:Mode = '3'; $script:LeftoverCheckActive = $false
    $window = [pscustomobject]@{ WindowState = 'Normal' }
    $GameTimer = New-Object PSObject; $GameTimer | Add-Member ScriptMethod Start { }
    foreach ($n in $stand) { Set-Item "function:$n" { } }
    function Test-PlaythroughReady { $true }
    function Get-PlayCommand { @{ Path = "$repo\PLAY.cmd"; File = 'PLAY.cmd'; Arguments = '3' } }
    function Resolve-LauncherPlayLaunch { @{ Command = (Get-PlayCommand); SettingsUpdated = $false; Env = @{} } }
    function Close-VramBeforePlay { @{ Go = $true; Said = '' } }
    function Read-VictorySettingsMap { if ($Chosen) { @{ XIAOHU_ENGINE = 'native' } } else { @{} } }
    function Get-GameProcesses { @() }
    function Read-LauncherIni { @{} }
    function Resolve-PrebuildDecision { @{ Action = 'launch_now'; Choice = '' } }
    function Set-Status([string]$Text) { $script:Said += $Text }
    function Start-CmdWindow { $script:Started = 'classic'; $null }
    function Start-NativeGame { $script:Started = 'native' }
    . ([scriptblock]::Create($load))
    foreach ($n in $taken) { . ([scriptblock]::Create($defs[$n].Extent.Text)) }
    # (As in the window: an error goes on to the next line, but inside a try it is caught.)
    $ErrorActionPreference = 'Continue'
    $Error.Clear()
    # (With the whole file this one draws the box: the window's own test looks at that.)
    if (-not $script:NativeScriptReady) { Update-EngineUi 2>$null }
    Show-LastNativeStart 2>$null
    Start-Game 2>$null
    # (Get-Command and Get-Process for something that is not there leave an entry although they are told to be silent; 'held' is thrown and caught below.)
    $wrong = @($Error | Where-Object { "$($_.FullyQualifiedErrorId)" -notmatch 'GetCommandCommand|RemoveItemCommand|GetProcessCommand' -and "$($_.Exception.Message)" -ne 'held' } | ForEach-Object { "$($_.Exception.Message)" })
    $script:count++
    $ok = $script:Started -eq $Want -and -not $wrong.Count
    if (-not $ok) { $script:bad++ }
    "$(if ($ok) { 'ok  ' } else { 'FAIL' }) $Name`: PLAY starts '$($script:Started)'$(if ($wrong.Count) { "; errors: $($wrong[0..2] -join ' | ')" })$(if (-not $script:Started) { "; said: $($script:Said -join ' | ')" })"
}
# (No try around these: inside one an error ends everything, and in the window it does not.)
$mid = $whole.IndexOf("`n}`n", $whole.IndexOf('function Get-NativeExe')) + 3
$late = $whole.LastIndexOf("`nfunction ")
Try-Play 'the whole file, Classic by itself' $whole 'classic'
foreach ($chosen in $false, $true) {
    $who = if ($chosen) { 'Native chosen' } else { 'nothing chosen' }
    Try-Play "file missing, $who" $null 'classic' $chosen
    Try-Play "file empty, $who" '' 'classic' $chosen
    Try-Play "cut between two functions, $who" $whole.Substring(0, $mid) 'classic' $chosen
    Try-Play "cut in the middle of a function, $who" $whole.Substring(0, [int]($whole.Length / 2)) 'classic' $chosen
    Try-Play "cut before the last function, $who" $whole.Substring(0, $late) 'classic' $chosen
    Try-Play "breaks off while loading, $who" ($whole.Substring(0, $mid) + "throw 'gone'`n" + $whole.Substring($mid)) 'classic' $chosen
}
# What it does itself goes wrong: Classic all the same.
Try-Play 'its own work fails' ($whole + "`nfunction Test-NativeBackground { throw 'held' }`nfunction Get-NativeProcesses { throw 'held' }`n") 'classic'
Try-Play 'waiting for it fails' ($whole + "`nfunction Test-NativeBackground { `$true }`nfunction Wait-NativeBackground { throw 'held' }`n") 'classic'
Try-Play 'it does not end' ($whole + "`nfunction Test-NativeBackground { `$true }`nfunction Wait-NativeBackground { `$false }`n") 'classic'
try { [IO.Directory]::Delete($root, $true) } catch { }
"native-missing: $($count - $bad) of $count ok"
exit $(if ($bad) { 1 } else { 0 })
