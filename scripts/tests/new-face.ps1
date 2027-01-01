# Which face the launcher opens with, and what the release has to hold for the new one. No window. ASCII only.
#   pwsh -NoProfile -File scripts\tests\new-face.ps1      (and under powershell)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$script:Bad = 0
function Check([bool]$Ok, [string]$What) { if ($Ok) { Write-Host "ok: $What" } else { $script:Bad++; Write-Host "FAIL: $What" } }

# The launcher's own functions and names, taken out of its file: nothing of it runs.
$gui = Join-Path $scripts 'launcher-gui.ps1'
$ast = [Management.Automation.Language.Parser]::ParseFile($gui, [ref]$null, [ref]$null)
foreach ($n in 'Read-LauncherIni', 'Write-LauncherIni', 'Write-AtomicUtf8File', 'Test-NewFace', 'Set-NewFaceKey') {
    $f = $ast.Find({ param($a) $a -is [Management.Automation.Language.FunctionDefinitionAst] -and $a.Name -eq $n }.GetNewClosure(), $true)
    if ($f) { . ([scriptblock]::Create($f.Extent.Text)) }
}
$text = [IO.File]::ReadAllText($gui)
foreach ($n in 'NewFaceIniKey', 'NewFaceOpenKey', 'NewFaceByDefault', 'IniName') { if ($text -match "(?m)^\`$$n = (.+)$") { Set-Variable -Name $n -Value (& ([scriptblock]::Create($Matches[1]))) } }

$see = { param($Said, $Ini, $Default = $true) $w = Test-NewFace $Said $Ini $Default; "$($w.On) $($w.Why)" }
Check ((& $see '' @{}) -ceq 'True default') 'nobody chose: the new face'
Check ((& $see '' @{} $false) -ceq 'False default') 'nobody chose, and the old one is in front: the old one'
Check ((& $see '' @{ new_face = '1' } $false) -ceq 'True kept') 'the new one was chosen while the old one is in front: the new one'
Check ((& $see '' @{ new_face = '0' }) -ceq 'False kept') 'the old face was chosen: it stays'
Check ((& $see '1' @{ new_face = '0'; new_face_open = '1' }) -ceq 'True said' -and (& $see ' 0 ' @{ new_face = '1' }) -ceq 'False said') 'XIAOHU_LAUNCHER_NEW goes before what is kept, both ways'
Check ((& $see 'yes' @{}) -ceq 'True default') 'another word in the variable says nothing'
Check ((& $see '' @{ new_face_open = '1' }) -ceq 'False stuck') 'a new face that never came to be drawn: the old one'
Check ((& $see '' $null) -ceq 'True default') 'no launcher.ini: the new face'

$dir = Join-Path ([IO.Path]::GetTempPath()) "xiaohu-new-face-test-$PID"
[void][IO.Directory]::CreateDirectory($dir)
try {
    [IO.File]::WriteAllText((Join-Path $dir $IniName), "mode=3`r`naccent=cyan`r`nsomething_of_later=x`r`n")
    Set-NewFaceKey $dir $NewFaceOpenKey '1'; $a = (Read-LauncherIni $dir)[$NewFaceOpenKey]
    Set-NewFaceKey $dir $NewFaceIniKey '0'; Set-NewFaceKey $dir $NewFaceOpenKey ''
    $h = Read-LauncherIni $dir
    Check ($a -eq '1' -and $h['mode'] -eq '3' -and $h['accent'] -eq 'cyan' -and $h['something_of_later'] -eq 'x' -and $h['new_face'] -eq '0' -and -not $h.ContainsKey('new_face_open') -and $h.Count -eq 4) 'the two keys come and go, every other choice stays as it was'
    $was = [IO.File]::GetLastWriteTimeUtc((Join-Path $dir $IniName)); Start-Sleep -Milliseconds 30
    Set-NewFaceKey $dir $NewFaceIniKey '0'; Set-NewFaceKey $dir $NewFaceOpenKey ''
    Check ([IO.File]::GetLastWriteTimeUtc((Join-Path $dir $IniName)) -eq $was) 'nothing is written where nothing changes'
} finally { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue }

# Every file the frame loads is there, and nothing but what players need lies beside them: all of scripts\ but its tests goes into the release.
$ui = Join-Path $scripts 'ui'
$has = @(Get-ChildItem -LiteralPath $ui -File | ForEach-Object { $_.Name } | Sort-Object)
$named = @('frame.ps1') + @(foreach ($f in 'frame.ps1', 'before-play.ps1') { [regex]::Matches([IO.File]::ReadAllText((Join-Path $ui $f)), "'([a-z-]+\.ps1)'") | ForEach-Object { $_.Groups[1].Value } })
$named = @($named | Where-Object { $_ -ne 'launcher-gui.ps1' } | Sort-Object -Unique)
Check (($has -join ' ') -ceq ($named -join ' ')) "scripts\ui holds what the new face loads and nothing else ($($has -join ' ') | $($named -join ' '))"
$said = @($has | Where-Object { [IO.File]::ReadAllText((Join-Path $ui $_)) -match '(?i)[a-z]:\\vt\\|swarm|\\Users\\' })
Check (-not $said.Count) "no path of a developer's PC in them ($($said -join ' '))"
# The two texts the old face shows are the new face's own, word for word.
$frame = [IO.File]::ReadAllText((Join-Path $ui 'frame.ps1'))
$far = @('frame.new', 'frame.old_opened' | Where-Object { -not ($frame -match "'$([regex]::Escape($_))'\s*=\s*'([^']+)'") -or -not $text.Contains("'launcher.new.$_' '$($Matches[1])'") })
Check (-not $far.Count) "the old face says the new face's words ($($far -join ' '))"
if ($script:Bad) { Write-Host "new-face: $($script:Bad) FAILED"; exit 1 }
Write-Host 'new-face: ok'
exit 0
