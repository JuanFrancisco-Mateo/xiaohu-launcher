# Test of scripts\prepared-place.ps1: another SSD for what is prepared. Made-up drives are folders; no drive of this PC is asked or written to.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\prepared-place.ps1
#   pwsh -NoProfile -File scripts\tests\prepared-place.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$scripts = Join-Path $repo 'scripts'
$bad = 0
function Say($Good, [string]$What) { if ($Good) { Write-Host "ok: $What" } else { Write-Host "FAIL: $What"; $script:bad++ } }

$file = Join-Path $scripts 'prepared-place.ps1'
$errs = $null
[void][Management.Automation.Language.Parser]::ParseFile($file, [ref]$null, [ref]$errs)
Say (-not $errs.Count -and -not ([IO.File]::ReadAllBytes($file) | Where-Object { $_ -gt 127 -or $_ -eq 13 } | Select-Object -First 1)) 'scripts\prepared-place.ps1 parses, is ASCII only and has LF line ends'
. (Join-Path $scripts 'textures-ahead.ps1')
Say ($null -ne (Get-Command New-PreparedPlace -ErrorAction SilentlyContinue)) 'textures-ahead.ps1 loads it'
Say ($script:PreparedPlaceOffered -is [bool]) "the release's line is a yes or a no ($script:PreparedPlaceOffered)"

# The words: all of them, with the same marks, in all 11 languages.
$wrong = @(foreach ($t in 'en', 'cs', 'de', 'es', 'fr', 'it', 'pl', 'pt-BR', 'ru', 'tr', 'zh-CN', 'zh-TW') {
        $m = ([IO.File]::ReadAllText((Join-Path $repo "locales\$t.json"), [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
        foreach ($k in $script:PreparedPlaceEnglish.Keys) {
            $x = "$($m."launcher.tx.place_$k")"
            $of = { param($s) @([regex]::Matches($s, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join '' }
            if (-not $x -or (& $of $x) -cne (& $of $script:PreparedPlaceEnglish[$k]) -or ($t -eq 'en' -and $x -cne $script:PreparedPlaceEnglish[$k])) { "$t/$k" }
        }
    })
Say (-not $wrong.Count) "its words are in all 11 languages$(if ($wrong.Count) { ": $($wrong -join ', ')" })"

function Read-LauncherIni([string]$Dir) {
    $h = @{}; $f = Join-Path $Dir 'launcher.ini'
    if ([IO.File]::Exists($f)) { foreach ($l in [IO.File]::ReadAllLines($f)) { $k, $v = $l -split '=', 2; $h[$k] = $v } }
    return $h
}
function Write-LauncherIni([string]$Dir, [hashtable]$H) { [IO.File]::WriteAllLines((Join-Path $Dir 'launcher.ini'), [string[]]@($H.Keys | ForEach-Object { "$_=$($H[$_])" })) }
$ssd = { param($r) @{ IsSsd = $true; Reason = 'SSD' } }
$me = '0123456789abcdef'; $other = 'fedcba9876543210'
$box = Join-Path ([IO.Path]::GetTempPath()) ('xiaohu-place-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
try {
    $e = Join-Path $box 'E'; $f = Join-Path $box 'F'; $ini = Join-Path $box 'ini'
    foreach ($d in $e, $f, $ini) { [void][IO.Directory]::CreateDirectory($d) }
    $tree = { param($d) @([IO.Directory]::GetFiles($d, '*', [IO.SearchOption]::AllDirectories) | ForEach-Object { "$($_.Substring($d.Length))=$([IO.File]::ReadAllText($_))" } | Sort-Object) -join "`n" }

    # Drives that are refused, and nothing is made on them.
    $no = @(foreach ($why in 'hard disk (seek penalty)', 'USB drive', 'removable drive', 'network path', 'unknown') { (New-PreparedPlace $e 'en' { param($r) @{ IsSsd = $false; Reason = $why } } 500GB $me).At })
    Say (-not ($no | Where-Object { $_ }) -and -not [IO.Directory]::GetFileSystemEntries($e).Length) 'no hard disk, no USB, no network drive, and nothing is made there'
    Say ((New-PreparedPlace $e 'en' $ssd 29GB $me).Why -like '*too little room*' -and -not [IO.Directory]::GetFileSystemEntries($e).Length) 'nor one with under 30 GB free'
    Say ((New-PreparedPlace $e 'en' { throw 'the drive does not answer' } 500GB $me).Why -like '*does not answer*') 'a drive that does not answer is said, and nothing falls over'

    # Files of somebody else's under our name stay as they are.
    [IO.File]::WriteAllText((Join-Path $e 'xiaohu-prepared'), 'mine')
    Say ((New-PreparedPlace $e 'en' $ssd 500GB $me).Why -like '*not ours*' -and [IO.File]::ReadAllText((Join-Path $e 'xiaohu-prepared')) -ceq 'mine') 'a file with the name of our folder stays, and the drive is refused'
    [IO.File]::Delete((Join-Path $e 'xiaohu-prepared'))
    $strange = Join-Path $e 'xiaohu-prepared\pc-1'
    [void][IO.Directory]::CreateDirectory($strange); [IO.File]::WriteAllText((Join-Path $strange 'plan.docx'), 'a plan'); [IO.File]::WriteAllText((Join-Path $strange 'pc.txt'), 'hello')
    # Another PC's place beside it.
    $theirs = Join-Path $e 'xiaohu-prepared\pc-2\textures-ahead'
    [void][IO.Directory]::CreateDirectory($theirs); [IO.File]::WriteAllText((Join-Path $theirs 'part-000.bin'), 'theirs'); [IO.File]::WriteAllText((Join-Path $e 'xiaohu-prepared\pc-2\pc.txt'), "$other`r`n00000001`r`n")
    $was = & $tree $e
    $mine = New-PreparedPlace $e 'en' $ssd 500GB $me
    Say ($mine.At -ceq (Join-Path $e 'xiaohu-prepared\pc-3') -and -not $mine.Why -and -not $mine.Had) "a folder with other files and another PC's are passed over ($($mine.At))"
    [IO.File]::Delete((Join-Path $mine.At 'pc.txt'))
    Say ((& $tree $e) -ceq $was) 'and nothing in them has changed'
    [IO.Directory]::Delete($mine.At)
    $mine = New-PreparedPlace $e 'en' $ssd 500GB $me
    $again = New-PreparedPlace $e 'en' $ssd 1GB $me
    Say ($again.Had -and $again.At -ceq $mine.At -and $again.Mark -ceq $mine.Mark) 'chosen a second time it is the same place, also where the drive is full by now'

    # The look at it.
    $at = { param($r) "$($r.At)|$($r.Gone)|$($r.Moved)" }
    Say ((& $at (Find-PreparedPlace '' '' $me @())) -ceq '|False|False') 'nothing chosen: the usual place'
    Say ((& $at (Find-PreparedPlace $mine.At $mine.Mark $me @($e, $f))) -ceq "$($mine.At)|False|False") 'it is there'
    Say ((& $at (Find-PreparedPlace $mine.At $mine.Mark $other @($e, $f))) -ceq '|True|False') "another PC's is not taken for ours"
    $moved = Join-Path $f 'xiaohu-prepared\pc-3'
    [void][IO.Directory]::CreateDirectory((Split-Path $moved -Parent)); [IO.Directory]::Move($mine.At, $moved)
    Say ((& $at (Find-PreparedPlace $mine.At $mine.Mark $me @($e, $f))) -ceq "$moved|False|True") 'the drive has another letter: it is found there'
    Say ((& $at (Find-PreparedPlace $mine.At '00000009' $me @($e, $f))) -ceq '|True|False') 'an older place of ours on another drive is not taken for the chosen one'
    [IO.Directory]::Delete((Join-Path $f 'xiaohu-prepared'), $true)
    Say ((& $at (Find-PreparedPlace $mine.At $mine.Mark $me @($e, $f))) -ceq '|True|False' -and -not [IO.Directory]::Exists($mine.At)) 'the drive is gone: said, and nothing is made'

    # Off is off; on, it goes into the place and into the start of the program.
    $offered = $script:PreparedPlaceOffered
    try {
        $mine = New-PreparedPlace $f 'en' $ssd 500GB (Get-PreparedPc)
        Write-LauncherIni $ini @{ prepared_at = $mine.At; prepared_mark = $mine.Mark }
        $script:PreparedPlaceOffered = $false; $script:PreparedNow = $null
        $place = @{ Cache = (Join-Path $box 'cache-native') }
        Say (-not (Set-PreparedPlace $place $ini) -and -not $place.Prepared -and (Get-TexturesAheadFolder '' $place) -ceq (Join-Path $box 'cache-native\textures-ahead')) 'switched off: the usual place, whatever was chosen'
        $script:PreparedPlaceOffered = $true
        [void](Set-PreparedPlace $place $ini)
        $psi = New-TexturesAheadStartInfo -ExePath (Join-Path $box 'x.exe') -Arguments 'textures-ahead' -Place $place
        Say ($place.Prepared -ceq $mine.At -and (Get-TexturesAheadFolder '' $place) -ceq (Join-Path $mine.At 'textures-ahead') -and $psi.EnvironmentVariables['XIAOHU_NATIVE_TEXTURES_AHEAD_DIR'] -ceq $mine.At) 'switched on: the card, the list and the program all have the chosen place'
        # Another letter: found on the SSDs that are known, and from then on there first. No other drive is asked.
        $e2 = Join-Path $e 'xiaohu-prepared'; if ([IO.Directory]::Exists($e2)) { [IO.Directory]::Delete($e2, $true) }
        [IO.Directory]::Move((Join-Path $f 'xiaohu-prepared'), $e2)
        $script:PreparedDrives = $null; [void](Set-PreparedPlace $place $ini -Again); $unknown = $script:PreparedNow.Gone
        $script:PreparedDrives = @(@{ Root = $e }); [void](Set-PreparedPlace $place $ini -Again); $found = $place.Prepared
        $script:PreparedDrives = $null; [void](Set-PreparedPlace $place $ini -Again)
        Say ($unknown -and $found -ceq (Join-Path $e2 (Split-Path $mine.At -Leaf)) -and $place.Prepared -ceq $found) 'another letter: found on an SSD that is known, and no other drive is woken for it'
        [IO.Directory]::Move($e2, (Join-Path $f 'xiaohu-prepared')); $script:PreparedNow = $null; [void](Set-PreparedPlace $place $ini)
        [IO.Directory]::Delete((Join-Path $f 'xiaohu-prepared'), $true)
        $another = Set-PreparedPlace $place $ini -Again
        $psi = New-TexturesAheadStartInfo -ExePath (Join-Path $box 'x.exe') -Arguments 'textures-ahead' -Place $place
        Say ($another -and $script:PreparedNow.Gone -and $script:PreparedNow.Named -ceq $mine.At -and -not $place.Prepared -and -not $psi.EnvironmentVariables['XIAOHU_NATIVE_TEXTURES_AHEAD_DIR']) 'pulled out meanwhile: seen at the next look, and nobody is sent there'
    } finally { $script:PreparedPlaceOffered = $offered; $script:PreparedNow = $null }

    # The player's own notes go along as a copy, and never over others.
    $a = Join-Path $box 'a'; $b = Join-Path $box 'b'
    foreach ($d in "$a\archives", "$b\archives") { [void][IO.Directory]::CreateDirectory($d) }
    foreach ($x in 'asked.bin', 'archives\asked-rpf.bin', 'part-000.bin') { [IO.File]::WriteAllText("$a\$x", "old $x") }
    [IO.File]::WriteAllText("$b\asked.bin", 'its own')
    Copy-PreparedNotes $a $b
    Say ([IO.File]::ReadAllText("$b\asked.bin") -ceq 'its own' -and [IO.File]::ReadAllText("$b\archives\asked-rpf.bin") -ceq 'old archives\asked-rpf.bin' -and -not [IO.File]::Exists("$b\part-000.bin") -and [IO.File]::Exists("$a\asked.bin")) 'what the game asked for goes along, the 50 GB do not, and the old place keeps all'
    Say ((Get-PreparedPc) -match '^[0-9a-f]{16}$' -and (Get-PreparedPc) -ceq (Get-PreparedPc)) 'this PC and user have one sum'
    $drives = @(Get-PreparedDrives (Join-Path $e 'cache\textures-ahead') { param($r) @{ IsSsd = $true } } @([IO.Path]::GetPathRoot($e)))
    Say ($drives.Count -eq 0) 'the drive of the usual place is not offered twice'
} finally { try { [IO.Directory]::Delete($box, $true) } catch { } }

# The launcher: nothing is prepared anywhere else while the chosen drive is not there.
$gui = [IO.File]::ReadAllText((Join-Path $scripts 'launcher-gui.ps1'), [Text.Encoding]::UTF8)
Say ($gui -match '(?s)function Start-TexturesAhead\(.{0,900}?PreparedNow\.Gone.{0,300}?return' -and $gui -match "TxStartBtn\.IsEnabled = \([^\n]*placeThere\)" -and $gui -match "Play\['XIAOHU_NATIVE_TEXTURES_AHEAD_DIR'\]") 'the launcher asks for the place before it prepares and before it plays'

if ($bad -gt 0) { Write-Host "$bad FAILED"; exit 1 }
Write-Host "prepared-place: all ok (PowerShell $($PSVersionTable.PSVersion))"
exit 0
