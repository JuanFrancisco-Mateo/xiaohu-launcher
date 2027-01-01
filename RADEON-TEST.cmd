<# :
@echo off
rem Xiaohu Native - Radeon Test Kit. One file: this .cmd carries its own PowerShell. ASCII only.
rem Put it into your Xiaohu folder (beside Xiaohu-Launcher.cmd) and double-click it. It needs Xiaohu 4.2.4 or newer.
rem It starts Native again and again on the same drive through the city, as it is and with one speed-up at a time that is
rem normally off, and writes ONE text file to your Desktop, without names or folders in it. Nothing is sent by itself.
rem It changes no setting for good and downloads nothing. RADEON-TEST.cmd -SelfTest tries the kit itself, without the game.
setlocal
set "XRK_SELF=%~f0"
rem What was written behind the file's name goes over in a variable, as it stands: put into the line below, a folder with a space in
rem its name would fall apart. (No quotes around this one: those of the folders keep an ampersand in them together.)
set XRK_ARGS=%*
set "PSH=powershell"
if not defined XRK_OLD_PS where pwsh >nul 2>nul && set "PSH=pwsh"
%PSH% -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create([IO.File]::ReadAllText($env:XRK_SELF)))"
set "RC=%errorlevel%"
echo.
if not defined XRK_NOPAUSE pause
exit /b %RC%
#>
# Xiaohu Native - Radeon Test Kit. Windows PowerShell 5.1 and PowerShell 7; ASCII only. (The lines above are for cmd, and a comment here.)
#
# Looks at the AMD Radeon card, its driver, Resizable BAR and free memory; starts Xiaohu Native again and again on the same drive through the
# city (XIAOHU_TEST_SCENE=city-day), as it is first and last and with ONE switch at a time in between ($Switches below, all of 4.2.4); ends
# each run by itself; writes down a lost card or a crash and never tries that switch again; and writes one text file to the Desktop.
#
# What it touches:
# - Saves and settings are only read: each run gets a copy in the temp folder, and Native writes no save of the game in such a scene.
# - The folder with Native's compiled shaders (cache-native) is the real one, as in play. What Native adds there it can use.
# - It ends only programs that it has started itself. A game that runs already is left alone, and then nothing is tested.
# - It downloads nothing and sends nothing.
# - The report is made of numbers and of chosen lines of the logs. User names, computer names, folders, e-mail addresses, MAC addresses, device
#   numbers and keys are taken out of those, and a line that still has a path or a name in it at the end is left out whole.

param(
    [string]$XiaohuDir = '',
    [string]$GameDir = '',
    [int]$SceneSeconds = 200,
    [int]$SkipSeconds = 85,
    [string]$Only = '',    # (ids of $Switches, with commas: only these, for a second look at one)
    [switch]$AnyCard,      # (for a trial of the kit itself on a PC without such a card)
    [switch]$NonInteractive,
    [switch]$SelfTest,     # (tries the kit's own reading, cleaning and planning, without the game)
    [switch]$SayArguments  # (says how it read what was written behind its name, and ends: for the test of that)
)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture
$utf8 = New-Object Text.UTF8Encoding($false)
$KitVersion = '3 (for Xiaohu 4.2.4)'

# ---- What was written behind the file's name --------------------------------------------------------------------
#
# The .cmd hands it over as one line in XRK_ARGS, as it was typed: `-GameDir "E:\my games\the game" -Only near`. It is taken apart here and not by a
# shell, so a folder may have spaces, brackets, ampersands, apostrophes, dollars and a backslash at its end. A value is what stands between two
# double quotes (or two apostrophes), or runs to the next space.

# The words of such a line.
function Split-KitLine([string]$Line) {
    $words = New-Object System.Collections.Generic.List[string]
    $word = New-Object Text.StringBuilder
    $has = $false
    $quote = [char]0
    foreach ($c in "$Line".ToCharArray()) {
        if ($quote -ne [char]0) {
            if ($c -eq $quote) { $quote = [char]0 } else { [void]$word.Append($c) }
        } elseif ($c -eq [char]34 -or $c -eq [char]39) {
            $quote = $c; $has = $true
        } elseif ([char]::IsWhiteSpace($c)) {
            if ($has -or $word.Length) { $words.Add($word.ToString()); [void]$word.Clear(); $has = $false }
        } else {
            [void]$word.Append($c)
        }
    }
    if ($has -or $word.Length) { $words.Add($word.ToString()) }
    return $words.ToArray()
}

# What the words say: @{ name = value } by this file's parameters, or a text that begins with "?" and says what is wrong.
function Read-KitArguments([string[]]$Words) {
    $kinds = @{ XiaohuDir = 'text'; GameDir = 'text'; Only = 'text'; SceneSeconds = 'number'; SkipSeconds = 'number'; AnyCard = 'switch'; NonInteractive = 'switch'; SelfTest = 'switch'; SayArguments = 'switch' }
    $said = @{}
    for ($i = 0; $i -lt $Words.Count; $i++) {
        $w = $Words[$i]
        $name = @($kinds.Keys | Where-Object { $w -ieq ('-' + $_) }) | Select-Object -First 1
        if (-not $name) { return ('?' + "'$w' is nothing this file knows. It knows: " + ((@($kinds.Keys | Sort-Object | ForEach-Object { '-' + $_ })) -join ' ')) }
        if ($kinds[$name] -eq 'switch') { $said[$name] = $true; continue }
        if ($i + 1 -ge $Words.Count) { return ('?' + "-$name needs something behind it") }
        $i++
        if ($kinds[$name] -eq 'number') {
            $n = 0
            if (-not [int]::TryParse($Words[$i], [ref]$n)) { return ('?' + "-$name needs a number, and '$($Words[$i])' is none") }
            $said[$name] = $n
        } else { $said[$name] = $Words[$i] }
    }
    return $said
}

if ($env:XRK_ARGS) {
    $kitSaid = Read-KitArguments (Split-KitLine $env:XRK_ARGS)
    # (Nothing this file starts is to read it once more.)
    $env:XRK_ARGS = ''
    if ($kitSaid -is [string]) {
        Write-Host $kitSaid.Substring(1) -ForegroundColor Red
        exit 2
    }
    foreach ($kitName in @($kitSaid.Keys)) { Set-Variable -Name $kitName -Value $kitSaid[$kitName] }
}
if ($SayArguments) {
    foreach ($kitName in 'XiaohuDir', 'GameDir', 'Only', 'SceneSeconds', 'SkipSeconds', 'AnyCard', 'NonInteractive', 'SelfTest') {
        Write-Host ('argument ' + $kitName + '=[' + (Get-Variable -Name $kitName -ValueOnly) + ']')
    }
    Write-Host ('argument self=[' + $env:XRK_SELF + ']')
    exit 0
}

$kitDir = if ($env:XRK_SELF) { [IO.Path]::GetDirectoryName($env:XRK_SELF) } elseif ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
$runStamp = (Get-Date).ToString('yyyyMMdd-HHmmss', $inv)
$workRoot = Join-Path ([IO.Path]::GetTempPath()) ("xrk-" + $runStamp)
$desktopDir = [Environment]::GetFolderPath('Desktop')
if (-not $desktopDir) { $desktopDir = Join-Path $env:USERPROFILE 'Desktop' }

$script:reportPrivacyOk = $false
# Since when a run of ours goes on; none: nothing of ours is there to be ended.
$script:runSince = $null

# ---- Console helpers --------------------------------------------------------------------------------------------

function Say([string]$Text = '', [string]$Color = '') {
    if ($Color) { Write-Host $Text -ForegroundColor $Color }
    else { Write-Host $Text }
}

function Say-Banner([string]$Title) {
    Write-Host ''
    Write-Host ('=' * 74)
    Say ("  " + $Title) 'Cyan'
    Write-Host ('=' * 74)
}

# (PowerShell's own stops where a drive is not there just now, and a folder that somebody once chose may be on one.)
function Join-Path([string]$Path, [string]$ChildPath) { return [IO.Path]::Combine($Path, $ChildPath.TrimStart('\')) }

function Ensure-Dir([string]$Path) {
    if ($Path) { [void][IO.Directory]::CreateDirectory($Path) }
}

function Write-Utf8([string]$Path, [string]$Text) {
    Ensure-Dir ([IO.Path]::GetDirectoryName($Path))
    [IO.File]::WriteAllText($Path, $Text, $utf8)
}

# ---- The switches -----------------------------------------------------------------------------------------------
#
# All of them are in the released 4.2.4 (3a7f0f214), off by themselves on a Radeon, need no new shader pack, and count with a card of AMD's.
# (Looked up in the code of that commit.) First the two that are about frames that stand for a pipeline, which count by their long frames and not
# by the mean; then the others, from what can only change the picture to what no Radeon has run. After a second lost card nothing more is tried.
#
# Not among them:
# - PC_WAITS_BUT_TARGETS and PC_NOREBAR_WINDOW count with an NVIDIA card alone, and PC_ROWS_ASKED is on by itself by now.
# - SECOND_QUEUE: on a Radeon the two programs that gather light would go to a queue of their own, out of reach of the wait that is there because
#   Radeons are reported to stop at them, and they run without ray tracing too (the notes of A07, A15 and A02: "High").
# - PC_COMPUTE_WAITS and PC_EXACT_WAITS: smaller waits than one for everything, where other makers' drivers are known to let things through
#   (render/waits.rs; the notes of A02, A03 and A24: "a wrong picture or a lost card for under 1 %").
# These three are held off in every run all the same ($HeldOff), whatever the player's own settings say.
#
# Id: the run's name. Env: what is set, without XIAOHU_NATIVE_. Only: the families it is for, and Why it is left out on the others. MinRamMB: the
# PC's memory it needs. After: a run that must have come through first. Says: what the log writes when it is in force. Off: what it writes when it
# is not (where it writes anything). Long: it counts by long frames. LoadSeconds: how long its start may take. Look: which of the card's work
# should get shorter. Watch: what the player should look at.
$Switches = @(
    @{ Id = 'relatives'; Title = 'shorter shader waits: a draw takes the other form of its pipeline meanwhile'; Env = @{ PC_RENDER_RELATIVES = '1' }; Long = $true
       Says = 'a draw takes the other form of its pipeline'; Look = 'long frames'; Watch = 'things that should fade in and are there at once' },
    @{ Id = 'more-shaders'; Title = 'more shaders loaded at the start'; Env = @{ PC_RENDER_AHEAD_COMPLETE = '1' }; Long = $true; MinRamMB = 17000; LoadSeconds = 1200
       Says = 'a start fills the pipeline room'; Look = 'long frames, and how long the start takes'; Watch = 'how long it takes until the street is there' },
    @{ Id = 'fsr31'; Title = 'FSR 3.1 in the place of FSR 4 (RX 6000 and 7000)'; Env = @{ RADEON_FSR31_DEFAULT = '1' }; Only = '^RX (6000|7000)'; Why = 'does nothing on this card'
       Says = 'FSR: made for at most [^\r\n]*: 3\.1[\d.]*\s*$'; Look = 'upscaler'; Watch = 'thin lines and fences far away may shimmer a little more' },
    @{ Id = 'post-rest'; Title = 'glow and brightness worked out every other pair of frames'; Env = @{ PC_POST_REST = '1' }
       Says = 'the engine: post_rest: on'; Off = 'the engine: post_rest: off'; Look = 'after the picture'; Watch = 'the glow around lamps, and whether the brightness pumps' },
    @{ Id = 'sky-rest'; Title = 'sky and clouds worked out every other pair of frames'; Env = @{ PC_SKY_REST = '1' }
       Says = 'the engine: sky_rest: on'; Off = 'the engine: sky_rest: off'; Look = 'air and sky'; Watch = 'whether clouds and the sky move evenly' },
    @{ Id = 'discards'; Title = 'depth that is not needed any more is not copied'; Env = @{ PC_DISCARDS = '1' }
       Says = 'the engine: discards: on'; Off = 'the engine: discards: off'; Look = 'copies, back to the layouts'; Watch = 'holes, or things that show through others' },
    @{ Id = 'submit-batch'; Title = 'lists handed to the card several at a time'; Env = @{ PC_SUBMIT_BATCH = '1' }
       Says = 'the engine: submit_batch: on'; Off = 'the engine: submit_batch: off'; Look = 'lists a frame, whole frame'; Watch = 'stutter' },
    @{ Id = 'near'; Title = 'targets and depth rest in the direct queue''s own layout'; Env = @{ PC_RENDER_NEAR = '1' }; Only = '^RX (6000|7000)'; Why = 'has next to nothing to gain on this card'
       Says = 'targets and depth rest in DIRECT_QUEUE_COMMON'; Look = 'back to the layouts, clears'; Watch = 'flicker, black or coloured squares' },
    @{ Id = 'near-written'; Title = 'the same, and for what shaders write'; Env = @{ PC_RENDER_NEAR = '1'; PC_RENDER_NEAR_WRITTEN = '1' }; After = 'near'; Only = '^RX (6000|7000)'; Why = 'has next to nothing to gain on this card'
       Says = 'what shaders write have the direct queue''s own layouts'; Look = 'back to the layouts, clears'; Watch = 'flicker, wrong light, black or coloured squares' }
)
# What is held off beside the switches' own variables, without XIAOHU_NATIVE_.
$HeldOff = @('SECOND_QUEUE', 'PC_COMPUTE_WAITS', 'PC_EXACT_WAITS')

# What runs on this PC, in order: @{ Id; Title; Env; ... } of $Switches, each with Skip = '' or why it is left out from the start.
function Get-KitPlan([string]$Family, [string]$OnlyIds, [bool]$Any, [int64]$RamMB = 0) {
    $wanted = @("$OnlyIds" -split '[,; ]+' | Where-Object { $_ })
    $plan = @()
    foreach ($s in $Switches) {
        $skip = ''
        if ($wanted.Count -and $wanted -notcontains $s.Id -and -not ($wanted | Where-Object { $d = $_; @($Switches | Where-Object { $_.Id -eq $d -and $_.After -eq $s.Id }).Count })) { $skip = 'was not asked for' }
        elseif ($s.Only -and -not $Any -and $Family -notmatch $s.Only) { $skip = "$($s.Why)" }
        elseif ($s.MinRamMB -and $RamMB -gt 0 -and $RamMB -lt $s.MinRamMB) { $skip = 'is for a PC with more than 16 GB of memory' }
        $one = @{}; foreach ($k in $s.Keys) { $one[$k] = $s[$k] }
        $one['Skip'] = $skip
        $plan += $one
    }
    return $plan
}

# The variables of all switches and of $HeldOff, each held off: so a run is as it is whatever the player's own lines say, and differs from the
# next by one switch.
function Get-KitOffEnv {
    $off = @{}
    foreach ($s in $Switches) { foreach ($k in $s.Env.Keys) { $off['XIAOHU_NATIVE_' + $k] = '0' } }
    foreach ($k in $HeldOff) { $off['XIAOHU_NATIVE_' + $k] = '0' }
    return $off
}

# What the log writes for each switch that is off and says so: @{ id = words }.
function Get-KitOffWords {
    $words = @{}
    foreach ($s in $Switches) { if ($s.Off) { $words[$s.Id] = $s.Off } }
    return $words
}

function Get-KitEnv($Switch) {
    $on = @{}
    foreach ($k in $Switch.Env.Keys) { $on['XIAOHU_NATIVE_' + $k] = "$($Switch.Env[$k])" }
    return $on
}

# ---- Privacy scrubber (uses scripts\report.ps1 AST if available + built-in key/path/name guard) ----------------

function Initialize-ReportPrivacy([string]$RepoDir) {
    $script:reportPrivacyOk = $false
    if (-not $RepoDir) { return }
    $rep = Join-Path $RepoDir 'scripts\report.ps1'
    if (-not [IO.File]::Exists($rep)) { return }
    try {
        $tokens = $null; $errors = $null
        $ast = [Management.Automation.Language.Parser]::ParseFile($rep, [ref]$tokens, [ref]$errors)
        $wanted = @($ast.FindAll({
            param($n)
            $n -is [Management.Automation.Language.FunctionDefinitionAst] -and
            $n.Name -in 'New-PrivacyContext', 'Protect-Text'
        }, $true))
        if (-not $errors -and $wanted.Count -eq 2) {
            foreach ($fn in $wanted) { . ([scriptblock]::Create(($fn.Extent.Text -replace '^function\s+', 'function script:'))) }
            if ((Get-Command New-PrivacyContext -ErrorAction SilentlyContinue) -and (Get-Command Protect-Text -ErrorAction SilentlyContinue)) {
                $script:reportPrivacyOk = $true
            }
        }
    } catch {
        $script:reportPrivacyOk = $false
    }
}

function New-KitPrivacyContext([string[]]$KnownDirs) {
    $names = New-Object System.Collections.Generic.List[string]
    $addName = {
        param($n)
        $s = "$n".Trim()
        if ($s.Length -ge 2 -and -not $names.Contains($s)) { $names.Add($s) }
    }
    foreach ($n in @($env:USERNAME, $env:COMPUTERNAME, $env:USERDOMAIN, ($env:LOGONSERVER -replace '^\\+', ''))) { & $addName $n }
    try { & $addName ([Environment]::UserName); & $addName ([Environment]::MachineName) } catch { }
    try { if ($env:USERPROFILE) { & $addName (Split-Path $env:USERPROFILE -Leaf) } } catch { }
    try { & $addName ([Net.Dns]::GetHostName()) } catch { }
    try {
        $cv = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -ErrorAction Stop
        foreach ($n in @($cv.RegisteredOwner, $cv.RegisteredOrganization)) {
            if ("$n" -and "$n" -notmatch '^(user|owner|windows user|microsoft)$') { & $addName $n }
        }
    } catch { }
    try {
        $u = "$env:USERNAME" -replace "'", "''"
        $acct = Get-CimInstance Win32_UserAccount -Filter "Name='$u' AND LocalAccount=True" -OperationTimeoutSec 3 -ErrorAction Stop | Select-Object -First 1
        if ($acct -and "$($acct.FullName)".Trim()) {
            & $addName $acct.FullName
            foreach ($w in ("$($acct.FullName)" -split '\s+')) { if ($w.Length -ge 3) { & $addName $w } }
        }
    } catch { }
    try {
        $lo = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI' -ErrorAction Stop
        foreach ($n in @($lo.LastLoggedOnDisplayName, (("$($lo.LastLoggedOnUser)" -split '\\')[-1] -split '@')[0])) {
            & $addName $n
            foreach ($w in ("$n" -split '\s+')) { if ($w.Length -ge 3) { & $addName $w } }
        }
    } catch { }
    foreach ($n in @($names)) {
        if ($n -match ' ') { & $addName ($n -replace ' ', '%20') }
        $short = $n -replace '[^A-Za-z0-9]', ''
        if ($short.Length -ge 6 -and ($n.Length -gt 8 -or $n -match ' ')) {
            foreach ($i in 1..4) { & $addName ($short.Substring(0, 6) + "~$i") }
        }
    }

    $folders = New-Object System.Collections.Generic.List[object]
    $addDir = {
        param($p, $as)
        $s = "$p".Trim().Trim('"').TrimEnd('\')
        if ($s.Length -ge 3) { $folders.Add([pscustomobject]@{ Path = $s; As = $as }) }
    }
    foreach ($d in $KnownDirs) {
        try {
            if ("$d".Trim()) {
                $full = [IO.Path]::GetFullPath("$d".Trim().Trim('"'))
                & $addDir $full '<folder>'
            }
        } catch { }
    }
    & $addDir $workRoot '<kit work>'
    & $addDir $kitDir '<kit folder>'
    & $addDir $desktopDir '<desktop>'
    & $addDir $env:LOCALAPPDATA '%LOCALAPPDATA%'
    & $addDir $env:APPDATA '%APPDATA%'
    & $addDir $env:TEMP '%TEMP%'
    & $addDir $env:USERPROFILE '%USERPROFILE%'

    $commonWords = 'admin administrator all alt amd an and any app are as at auto base be bill bin bit box buffer build by cache call can card chance chase child cl cold compute copy cpu dan data date day debug default desktop dev device dir disk display do dx end err error fast file fps frame free from game gamer gb gen gpu grant guest guard hash heap home host id in info input intel is it kb key la lane laptop last lee light line list load local lock log long low main make mark mask max may mb me mean media memory menu min mode ms my name new no none not nvidia of off old on one or out own owner page pass pat path pc pipeline play player pool power present public queue radeon ram ray read ready render rest rich rob root run save scale set shader short size slow start steam step stream system table temp test texture the thread tick time title to total trace true uma unit up update upload use user users value version view wait warm warn wave wide will win window windows with work worker world write xbox xiaohu victory yes' -split ' '

    $repCtx = $null
    if ($script:reportPrivacyOk) {
        try {
            # (It takes the launcher's folder out of a variable of this name.)
            $repo = "$repoDir"
            $repCtx = New-PrivacyContext $KnownDirs
            $repCtx['Native'] = $true
        } catch { $repCtx = $null; $script:reportPrivacyOk = $false }
    }

    # What a line must hold for anything in it to be private. All others are copied as they are: with this many patterns a line takes milliseconds,
    # and a log has thousands of them.
    $look = '[\\/@\x1b]|key|secret|token|passw|serial|xuid|gamertag|[0-9a-f]{8}-[0-9a-f]{4}-|(?:[A-Z0-9]{5}-){3}|(?:[0-9a-f]{2}[:-]){5}|(?:desktop|laptop|win)-'
    if ($repCtx -and $repCtx['Look']) { $look += '|' + $repCtx['Look'] }
    foreach ($n in $names) { $look += '|' + [regex]::Escape($n) }

    return @{
        ReportCtx = $repCtx
        Look      = (New-Object regex($look, [Text.RegularExpressions.RegexOptions]'IgnoreCase, CultureInvariant'))
        Names     = @($names | Sort-Object Length -Descending)
        Folders   = @($folders | Sort-Object { $_.Path.Length } -Descending)
        Words     = $commonWords
    }
}

function Protect-KitLine([string]$Line, $Ctx) {
    try {
        $t = "$Line"
        if (-not $Ctx.Look.IsMatch($t)) { return $t }
        if ($t.IndexOf([char]27) -ge 0) { $t = $t -replace '\x1b\[[0-9;]*[^0-9;]?', '' }

        if ($Ctx.ReportCtx -and $script:reportPrivacyOk) {
            $res = Protect-Text $t $Ctx.ReportCtx
            if ($null -eq $res) { return '<redacted>' }
            $t = $res
        }

        # Scrub keys, tokens, secrets, passwords, serials, truekeys lines.
        $t = [regex]::Replace($t, '(?i)(\b(?:api[_-]?key|access[_-]?key|secret|token|password|passwd|license[_-]?key|cd[_-]?key|product[_-]?key|truekeys?|serial(?:_?number)?|xuid|gamertag)\s*[=:]\s*)(\S+)', '$1<redacted>')
        $t = [regex]::Replace($t, '(?i)\b(?:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\b', '<guid>')
        $t = [regex]::Replace($t, '(?i)\b(?:[A-Z0-9]{5}-){3,4}[A-Z0-9]{5}\b', '<key>')

        # Known folders, longest first.
        foreach ($f in $Ctx.Folders) {
            $pat = [regex]::Escape($f.Path) -replace '\\\\', '(?:\\{1,2}|/)'
            $t = [regex]::Replace($t, $pat + '(?=$|[\\/''"),;:\s])', $f.As.Replace('$', '$$'), 'IgnoreCase')
        }

        # Remaining drive / UNC / POSIX user paths.
        $t = [regex]::Replace($t, '(?i)([A-Za-z]:|%[A-Za-z_]+%)[\\/](?!<)(?:[^\r\n"'',;]+?)(?=: |["'',;]|$)', '$1\<path>')
        $t = [regex]::Replace($t, '(?i)(?<![\w:\\/])\\\\(?!<)[^\s"'',;]+', '\\<path>')
        $t = [regex]::Replace($t, '(?i)([\\/]+(?:Users|home)[\\/]+)(?!<)[^\\/\s"'',;]+(?:[\\/][^\s"'',;]+)?', '$1<user>/<path>')

        # Emails, MACs, default Windows computer names.
        $t = [regex]::Replace($t, '[\w.+%-]+@[\w-]+(?:\.[\w-]+)+', '<e-mail>')
        $t = [regex]::Replace($t, '(?<![\p{L}\p{N}])[0-9A-Fa-f]{2}([:-])(?:[0-9A-Fa-f]{2}\1){4}[0-9A-Fa-f]{2}(?![\p{L}\p{N}]|\1)', '<mac>')
        $t = [regex]::Replace($t, '(?<![\p{L}\p{N}])(?:DESKTOP|LAPTOP|WIN)-[A-Z0-9]{7,11}(?![A-Z0-9])', '<computer>', 'IgnoreCase')

        # User/computer/account names.
        foreach ($n in $Ctx.Names) {
            if (-not $n) { continue }
            $as = if ($n -ieq $env:COMPUTERNAME -or $n -ieq [Environment]::MachineName) { '<computer>' } else { '<user>' }
            $pat = '(?<![\p{L}\p{N}])' + [regex]::Escape($n) + '(?![\p{L}\p{N}])'
            if ($Ctx.Words -contains $n.ToLowerInvariant()) {
                if ($n -cmatch '[A-Z]' -and $n -cmatch '[a-z]') {
                    $t = [regex]::Replace($t, $pat, $as)
                }
            } else {
                $t = [regex]::Replace($t, $pat, $as, 'IgnoreCase')
            }
        }
        return $t
    } catch {
        return '<redacted>'
    }
}

# ---- Hardware / Driver / ReBAR / Free Memory checks -------------------------------------------------------------

function Get-DeviceRangeHex([string]$DeviceId) {
    try {
        $said = @(& "$env:SystemRoot\System32\reg.exe" query "HKLM\SYSTEM\CurrentControlSet\Enum\$DeviceId\Control" /v AllocConfig 2>$null | ForEach-Object { "$_" }) -join ' '
        return [regex]::Match($said, 'REG_RESOURCE_LIST\s+([0-9A-Fa-f]+)').Groups[1].Value
    } catch { return '' }
}

function Get-LargestRangeMB([string]$Hex) {
    $most = [double]0
    try {
        if (-not $Hex -or $Hex.Length -lt 40 -or ($Hex.Length % 2) -ne 0) { return [int64]0 }
        $b = New-Object byte[] ($Hex.Length / 2)
        for ($i = 0; $i -lt $b.Length; $i++) { $b[$i] = [Convert]::ToByte($Hex.Substring(2 * $i, 2), 16) }
        $at = 4
        for ($l = [BitConverter]::ToUInt32($b, 0); $l -gt 0 -and $at + 16 -le $b.Length; $l--) {
            $n = [BitConverter]::ToUInt32($b, $at + 12)
            $at += 16
            for (; $n -gt 0 -and $at + 20 -le $b.Length; $n--) {
                if ($b[$at] -eq 5) { return [int64][Math]::Floor($most / 1MB) }
                if ($b[$at] -in 3, 7) {
                    $size = [double][BitConverter]::ToUInt32($b, $at + 12)
                    $flags = [BitConverter]::ToUInt16($b, $at + 2)
                    if ($b[$at] -eq 7) {
                        if ($flags -band 0x200) { $size *= 256.0 }
                        elseif ($flags -band 0x400) { $size *= 65536.0 }
                        elseif ($flags -band 0x800) { $size *= 4294967296.0 }
                    }
                    if ($size -gt $most) { $most = $size }
                }
                $at += 20
            }
        }
    } catch { return [int64]0 }
    return [int64][Math]::Floor($most / 1MB)
}

function Get-RadeonFamily([string]$Name, [string]$PnpId) {
    $devHex = ''
    if ($PnpId -match 'DEV_([0-9A-Fa-f]{4})') { $devHex = $Matches[1].ToUpperInvariant() }
    if ($Name -match 'RX\s*9\d{3}' -or $devHex -match '^75[0-9A-F]{2}$') { return 'RX 9000 (RDNA4)' }
    if ($Name -match 'RX\s*7\d{3}' -or $devHex -match '^74[0-9A-F]{2}$') { return 'RX 7000 (RDNA3)' }
    if ($Name -match 'RX\s*6\d{3}' -or $devHex -match '^73[0-9A-F]{2}$') { return 'RX 6000 (RDNA2)' }
    if ($PnpId -match 'VEN_1002' -or $Name -match 'Radeon|AMD') { return 'Other AMD' }
    return 'Non-AMD'
}

function Get-DisplayClassInfo([string]$PnpId, [string]$Name) {
    $info = @{ VramMB = [int64]0; AdrenalinVersion = ''; DriverVersion = ''; DriverDate = '' }
    try {
        $base = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
        # (One key below it, Properties, is closed to whoever is no administrator: that must not cost the others.)
        $subs = @(Get-ChildItem -Path $base -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^\d{4}$' })
        foreach ($sub in $subs) {
            try {
                $p = Get-ItemProperty -Path $sub.PSPath -ErrorAction Stop
                $desc = "$($p.DriverDesc)"
                $matchId = "$($p.MatchingDeviceId)"
                $hit = $false
                if ($PnpId -and $matchId -and ($PnpId -like "*$($matchId.Replace('pci\',''))*")) { $hit = $true }
                elseif ($desc -and $Name -and ($desc -ieq $Name)) { $hit = $true }
                if (-not $hit) { continue }
                if ($p.'HardwareInformation.qwMemorySize') {
                    $raw = $p.'HardwareInformation.qwMemorySize'
                    if ($raw -is [byte[]] -and $raw.Length -ge 8) { $info.VramMB = [int64][Math]::Round([BitConverter]::ToUInt64($raw, 0) / 1MB) }
                    else { $info.VramMB = [int64][Math]::Round([double]$raw / 1MB) }
                } elseif ($p.'HardwareInformation.MemorySize') {
                    $raw = $p.'HardwareInformation.MemorySize'
                    if ($raw -is [byte[]] -and $raw.Length -ge 4) { $info.VramMB = [int64][Math]::Round([BitConverter]::ToUInt32($raw, 0) / 1MB) }
                    else { $info.VramMB = [int64][Math]::Round([double]$raw / 1MB) }
                }
                if ($p.RadeonSoftwareVersion) { $info.AdrenalinVersion = "$($p.RadeonSoftwareVersion)".Trim() }
                if ($p.DriverVersion) { $info.DriverVersion = "$($p.DriverVersion)".Trim() }
                if ($p.DriverDate) { $info.DriverDate = "$($p.DriverDate)".Trim() }
                break
            } catch { }
        }
    } catch { }
    return $info
}

function Get-SystemInfo {
    $gpus = @()
    try {
        $rawGpus = @(Get-CimInstance Win32_VideoController -OperationTimeoutSec 5 -ErrorAction Stop)
        foreach ($g in $rawGpus) {
            $name = "$($g.Name)".Trim()
            $pnp = "$($g.PNPDeviceID)".Trim()
            $cls = Get-DisplayClassInfo $pnp $name
            $vramMB = $cls.VramMB
            if ($vramMB -le 0 -and $g.AdapterRAM) { $vramMB = [int64][Math]::Round([double]$g.AdapterRAM / 1MB) }
            $barMB = [int64]0
            if ($pnp -like 'PCI\*') { $barMB = Get-LargestRangeMB (Get-DeviceRangeHex $pnp) }
            $rebar = if ($barMB -gt 256) { 'ON' } elseif ($barMB -gt 0) { 'OFF' } else { 'UNKNOWN' }
            $devId = if ($pnp -match '(VEN_[0-9A-Fa-f]{4}&DEV_[0-9A-Fa-f]{4})') { $Matches[1].ToUpperInvariant() } else { '' }
            $gpus += [pscustomobject]@{
                Name             = $name
                Family           = (Get-RadeonFamily $name $pnp)
                IsAmd            = ($pnp -match 'VEN_1002' -or $name -match 'Radeon')
                DeviceId         = $devId
                VramMB           = $vramMB
                DriverVersion    = if ($cls.DriverVersion) { $cls.DriverVersion } else { "$($g.DriverVersion)".Trim() }
                DriverDate       = $cls.DriverDate
                AdrenalinVersion = $cls.AdrenalinVersion
                BarMB            = $barMB
                ReBAR            = $rebar
                Width            = [int]$g.CurrentHorizontalResolution
                Height           = [int]$g.CurrentVerticalResolution
                RefreshHz        = [int]$g.CurrentRefreshRate
            }
        }
    } catch { }

    # Prefer discrete Radeon RX 6000/7000/9000 over iGPU when picking primary AMD card.
    $primary = $gpus | Where-Object { $_.Family -match '^RX (6000|7000|9000)' } | Sort-Object VramMB -Descending | Select-Object -First 1
    if (-not $primary) { $primary = $gpus | Where-Object { $_.IsAmd } | Sort-Object VramMB -Descending | Select-Object -First 1 }
    if (-not $primary) { $primary = $gpus | Sort-Object VramMB -Descending | Select-Object -First 1 }

    $cpuName = 'Unknown'; $cpuCores = 0; $cpuThreads = 0
    try {
        $cpu = Get-CimInstance Win32_Processor -OperationTimeoutSec 5 -ErrorAction Stop | Select-Object -First 1
        if ($cpu) {
            $cpuName = "$($cpu.Name)".Trim()
            $cpuCores = [int]$cpu.NumberOfCores
            $cpuThreads = [int]$cpu.NumberOfLogicalProcessors
        }
    } catch { }

    $osName = 'Windows'; $osBuild = ''; $ramTotalMB = 0; $ramFreeMB = 0; $commitFreeMB = 0
    try {
        $os = Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 5 -ErrorAction Stop
        if ($os) {
            $osName = "$($os.Caption)".Trim()
            $osBuild = "$($os.BuildNumber)".Trim()
            $ramTotalMB = [int64][Math]::Round([double]$os.TotalVisibleMemorySize / 1024.0)
            $ramFreeMB = [int64][Math]::Round([double]$os.FreePhysicalMemory / 1024.0)
            $commitFreeMB = [int64][Math]::Round([double]$os.FreeVirtualMemory / 1024.0)
        }
    } catch { }

    $tempFreeGB = 0.0; $deskFreeGB = 0.0
    try {
        $td = New-Object IO.DriveInfo([IO.Path]::GetPathRoot([IO.Path]::GetTempPath()))
        $tempFreeGB = [Math]::Round($td.AvailableFreeSpace / 1GB, 1)
    } catch { }
    try {
        $dd = New-Object IO.DriveInfo([IO.Path]::GetPathRoot($desktopDir))
        $deskFreeGB = [Math]::Round($dd.AvailableFreeSpace / 1GB, 1)
    } catch { }

    return [pscustomobject]@{
        PrimaryGpu   = $primary
        AllGpus      = $gpus
        CpuName      = $cpuName
        CpuCores     = $cpuCores
        CpuThreads   = $cpuThreads
        OsName       = $osName
        OsBuild      = $osBuild
        RamTotalMB   = $ramTotalMB
        RamFreeMB    = $ramFreeMB
        CommitFreeMB = $commitFreeMB
        TempFreeGB   = $tempFreeGB
        DeskFreeGB   = $deskFreeGB
    }
}

# ---- Locate Xiaohu folder, Native exe, Game folder, FSR folder, Saves -------------------------------------------

function Find-XiaohuDir([string]$Asked) {
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($Asked) { $candidates.Add($Asked) }
    $candidates.Add($kitDir)
    $parent = Split-Path $kitDir -Parent
    if ($parent) { $candidates.Add($parent) }
    $grand = if ($parent) { Split-Path $parent -Parent } else { '' }
    if ($grand) { $candidates.Add($grand) }
    foreach ($c in $candidates) {
        if (-not $c) { continue }
        $exe = Join-Path $c 'target\native\xiaohu-native.exe'
        if ([IO.File]::Exists($exe)) { return (Resolve-Path -LiteralPath $c).Path }
    }
    return ''
}

function Read-SimpleKeyValue([string]$Path) {
    $map = @{}
    if (-not [IO.File]::Exists($Path)) { return $map }
    try {
        foreach ($line in [IO.File]::ReadAllLines($Path)) {
            $t = $line.Trim()
            if (-not $t -or $t.StartsWith('#') -or $t.StartsWith(';') -or $t.StartsWith('[')) { continue }
            $idx = $t.IndexOf('=')
            if ($idx -gt 0) {
                $k = $t.Substring(0, $idx).Trim()
                $v = $t.Substring($idx + 1).Trim().Trim('"')
                if ($k -and -not $map.ContainsKey($k)) { $map[$k] = $v }
            }
        }
    } catch { }
    return $map
}

function Find-GameDir([string]$Asked, [string]$RepoDir, [string]$NativeDataDir) {
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($Asked) { $candidates.Add($Asked) }
    # (The launcher keeps it here.)
    try {
        $kept = Join-Path $RepoDir 'game_dir.txt'
        if ([IO.File]::Exists($kept)) { $candidates.Add(([IO.File]::ReadAllText($kept)).Trim().Trim('"')) }
    } catch { }
    foreach ($f in @(
        (Join-Path $RepoDir 'victory-settings.txt'),
        (Join-Path $RepoDir 'launcher.ini'),
        (Join-Path $NativeDataDir 'settings.ini'),
        (Join-Path $env:LOCALAPPDATA 'victory\launcher.ini')
    )) {
        $kv = Read-SimpleKeyValue $f
        foreach ($k in @('XIAOHU_NATIVE_GAME_DIR', 'XIAOHU_GAME_DIR', 'VICTORY_GAME_DIR', 'game_dir', 'GameDir')) {
            if ($kv.ContainsKey($k) -and $kv[$k]) { $candidates.Add($kv[$k]) }
        }
    }
    foreach ($c in $candidates) {
        if (-not $c) { continue }
        try {
            $exe = Join-Path $c 'game_scarlett_master.exe'
            if ([IO.File]::Exists($exe)) { return (Resolve-Path -LiteralPath $c).Path }
        } catch { }
    }
    return ''
}

# AMD's files where the launcher has them, in its order (Get-NativeFsrDir), then where Native looks by itself.
function Find-FsrDir([string]$RepoDir, [string]$HomeDir) {
    $dirs = @(
        (Join-Path $RepoDir 'amd-sdk\FidelityFX\bin'),
        (Join-Path $RepoDir 'bin\fsr'),
        (Join-Path $HomeDir 'amd-fidelityfx'),
        (Join-Path $env:LOCALAPPDATA 'victory\amd-fidelityfx'),
        (Join-Path $RepoDir 'target\native\native\fsr'),
        (Join-Path $RepoDir 'target\native\fsr')
    )
    foreach ($d in $dirs) {
        if ([IO.File]::Exists((Join-Path $d 'amd_fidelityfx_loader_dx12.dll')) -and
            [IO.File]::Exists((Join-Path $d 'amd_fidelityfx_upscaler_dx12.dll'))) {
            return $d
        }
    }
    return ''
}

function Get-XiaohuVersionText([string]$RepoDir) {
    $vf = Join-Path $RepoDir 'VERSION'
    if ([IO.File]::Exists($vf)) {
        try { return ([IO.File]::ReadAllText($vf)).Trim() } catch { }
    }
    return 'unknown'
}

# Whether a version's text is 4.2.4 or newer.
function Test-KitVersion([string]$Text) {
    $v = [regex]::Match("$Text", '(\d+)\.(\d+)(?:\.(\d+))?')
    if (-not $v.Success) { return $false }
    $n = @([int]$v.Groups[1].Value, [int]$v.Groups[2].Value, $(if ($v.Groups[3].Success) { [int]$v.Groups[3].Value } else { 0 }))
    $least = @(4, 2, 4)
    for ($i = 0; $i -lt 3; $i++) { if ($n[$i] -ne $least[$i]) { return $n[$i] -gt $least[$i] } }
    return $true
}

function Copy-FolderFiltered([string]$Src, [string]$Dst, [string[]]$SkipNames) {
    Ensure-Dir $Dst
    foreach ($f in [IO.Directory]::GetFiles($Src)) {
        $name = [IO.Path]::GetFileName($f)
        if ($SkipNames -contains $name) { continue }
        [IO.File]::Copy($f, (Join-Path $Dst $name), $true)
    }
    foreach ($d in [IO.Directory]::GetDirectories($Src)) {
        $name = [IO.Path]::GetFileName($d)
        if ($SkipNames -contains $name) { continue }
        Copy-FolderFiltered $d (Join-Path $Dst $name) $SkipNames
    }
}

# The folders with lists of pipelines, as the launcher names them (Get-NativeLists): with other ones Native would compile again before a run.
function Get-ListFolders([string]$RepoDir, [string]$HomeDir) {
    $all = @()
    $classic = Join-Path $HomeDir 'cache\pipelines'
    if ([IO.Directory]::Exists($classic)) { $all += $classic }
    $ours = Join-Path $RepoDir 'native\lists'
    if ([IO.File]::Exists((Join-Path $ours 'created-pipelines.bin'))) { $all += $ours }
    if ($all.Count -lt 2) { return "$all" }
    return (@($all | ForEach-Object { if ($_.Contains(';')) { "`"$_`"" } else { $_ } }) -join ';')
}

# A file name in the saves folder of Native, but for what only holds settings.
function Test-HasSave([string]$TitleDir) {
    foreach ($of in @($TitleDir) + @(if ([IO.Directory]::Exists((Join-Path $TitleDir 'profiles'))) { [IO.Directory]::GetDirectories((Join-Path $TitleDir 'profiles')) })) {
        $saves = Join-Path $of 'saves'
        if (-not [IO.Directory]::Exists($saves)) { continue }
        foreach ($file in [IO.Directory]::GetFiles($saves, '*', [IO.SearchOption]::AllDirectories)) {
            if ($file -notlike '*\SettingsProfileSettings*') { return $true }
        }
    }
    return $false
}

# A copy of the player's Native folder for the runs: saves and settings, without logs, notes of lost cards and what is only temporary. (Classic's
# saves are not taken: they have another form, which only the launcher turns into Native's.)
function Prepare-SeedData([string]$SeedDir, [string]$PlayerNativeData) {
    $skip = @('logs', 'temp', 'save-backups', 'crashes.log', 'watch-the-card.txt', 'lost-with.txt', 'lost-beside.txt', 'runs-beside.txt', 'last-start.txt', 'benchmark', 'scenes', 'screenshots', 'videos')
    Ensure-Dir (Join-Path $SeedDir '7952987A')
    $from = Join-Path $PlayerNativeData '7952987A'
    if ([IO.Directory]::Exists($from)) { Copy-FolderFiltered $from (Join-Path $SeedDir '7952987A') $skip }
    # (What lies beside it: keys and the like.)
    foreach ($file in [IO.Directory]::GetFiles($PlayerNativeData)) {
        $name = [IO.Path]::GetFileName($file)
        if ($skip -notcontains $name) { [IO.File]::Copy($file, (Join-Path $SeedDir $name), $true) }
    }
    return 'a copy of your Native saves'
}
# ---- Process management & TDR / Crash checks --------------------------------------------------------------------

# Programs of Native: Id, Name, Since. $BinDir: only those that lie in it.
function Get-NativeProcs([string]$BinDir = '') {
    $found = @()
    foreach ($p in @(Get-Process -Name 'nxiaohu', 'xiaohu-native', 'xiaohu-native-maker' -ErrorAction SilentlyContinue)) {
        $path = ''; $since = [datetime]::MinValue; $window = $false
        try { $path = "$($p.Path)" } catch { }
        try { $since = $p.StartTime } catch { }
        try { $window = $p.MainWindowHandle -ne [IntPtr]::Zero } catch { }
        if (-not $BinDir -or ($path -and $path.StartsWith($BinDir.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase))) {
            $found += [pscustomobject]@{ Id = $p.Id; Name = $p.ProcessName; Since = $since; Window = $window }
        }
    }
    return $found
}

# The same of Classic, which plays the same game. Only looked at, never ended.
function Test-ClassicRuns([string]$RepoDir) {
    foreach ($p in @(Get-Process -Name 'victory', 'xiaohu' -ErrorAction SilentlyContinue)) {
        $path = ''; try { $path = "$($p.Path)" } catch { }
        if ($path -and $path.StartsWith($RepoDir.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) { return $true }
    }
    return $false
}

function Stop-ProcessTreeById([int]$PidToKill, [bool]$Asks) {
    try {
        $p = Get-Process -Id $PidToKill -ErrorAction SilentlyContinue
        if (-not $p -or $p.HasExited) { return }
        if ($Asks) {
            try { [void]$p.CloseMainWindow() } catch { }
            [void]$p.WaitForExit(10000)
        }
        if (-not $p.HasExited) {
            $psi = New-Object Diagnostics.ProcessStartInfo((Join-Path $env:SystemRoot 'System32\taskkill.exe'), "/PID $PidToKill /T /F")
            $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
            $k = [Diagnostics.Process]::Start($psi)
            if ($k) { [void]$k.WaitForExit(8000) }
            [void]$p.WaitForExit(5000)
        }
    } catch { }
}

# Ends what the run that goes on has started, and nothing else: programs of this Native folder that began after it did. (No game of the player's can be
# among them: Native starts none while another one runs.)
function Stop-KitRun([string]$BinDir) {
    if ($null -eq $script:runSince -or -not $BinDir) { return }
    foreach ($again in 1, 2) {
        foreach ($p in @(Get-NativeProcs $BinDir | Where-Object { $_.Since -ge $script:runSince } | Sort-Object Window -Descending)) {
            Stop-ProcessTreeById $p.Id ([bool]$p.Window)
        }
    }
    $script:runSince = $null
}

# Restarts of the graphics driver that Windows has written down: event 4101, whoever wrote it, and reports of a kernel that found the card hung.
# (Of the second kind only the number is told: its text has paths in it.)
function Get-DisplayTdrEvents([datetime]$Since, [datetime]$Until) {
    $hits = @()
    try {
        foreach ($e in @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 4101; StartTime = $Since; EndTime = $Until } -ErrorAction Stop)) {
            if ("$($e.ProviderName)" -match '^(?:Display|amd|ati)') { $hits += ('Event 4101 of ' + $e.ProviderName + ' at ' + $e.TimeCreated.ToString('HH:mm:ss', $inv)) }
        }
    } catch { }
    try {
        foreach ($e in @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Windows Error Reporting'; Id = 1001; StartTime = $Since; EndTime = $Until } -ErrorAction Stop)) {
            $text = "$($e.Message)"
            if ($text -match 'LiveKernelEvent' -and $text -match '(?m):\s*(117|141|1a8|1b8)\s*$') { $hits += ('LiveKernelEvent ' + $Matches[1] + ' at ' + $e.TimeCreated.ToString('HH:mm:ss', $inv)) }
        }
    } catch { }
    return $hits
}

# After a lost card: a minute and a half at the least, and until Windows says that the card works and no more restarts have come for half a minute.
# Whether it came back.
function Wait-DriverBack([string]$CardName) {
    $began = Get-Date
    Say '    The graphics driver has restarted. The screen may go dark for a moment. Waiting until it has settled (90 seconds or more)...' 'Yellow'
    Say '    If AMD shows a window about a driver timeout, close it: nothing has to be sent.' 'Yellow'
    while ($true) {
        Start-Sleep -Seconds 5
        $now = Get-Date
        $gone = ($now - $began).TotalSeconds
        if ($gone -lt 90) { continue }
        $works = $false
        try {
            $card = @(Get-CimInstance Win32_VideoController -OperationTimeoutSec 5 -ErrorAction Stop | Where-Object { "$($_.Name)".Trim() -eq $CardName }) | Select-Object -First 1
            $works = [bool]($card -and [int]$card.ConfigManagerErrorCode -eq 0)
        } catch { }
        if ($works -and @(Get-DisplayTdrEvents $now.AddSeconds(-30) $now).Count -eq 0) { return $true }
        if ($gone -ge 300) { return $false }
    }
}
# ---- Log & Metrics Parser (avg, 1% low, >33 ms, >50 ms, GPU pass times) -----------------------------------------

function Read-LogTextShared([string]$Path) {
    if (-not [IO.File]::Exists($Path)) { return '' }
    $fs = New-Object IO.FileStream($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]'ReadWrite, Delete')
    try {
        $rd = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8)
        return $rd.ReadToEnd()
    } finally { $fs.Dispose() }
}

# What is new in a log since the last look. $At: @{ Pos; Rest }. (The whole file every two seconds would cost the run something.)
function Read-LogNews([string]$Path, [hashtable]$At) {
    if (-not $Path -or -not [IO.File]::Exists($Path)) { return '' }
    try {
        $fs = New-Object IO.FileStream($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]'ReadWrite, Delete')
        try {
            if ($fs.Length -le $At.Pos) { return '' }
            [void]$fs.Seek($At.Pos, [IO.SeekOrigin]::Begin)
            $bytes = New-Object byte[] ([int][Math]::Min(16MB, $fs.Length - $At.Pos))
            $n = $fs.Read($bytes, 0, $bytes.Length)
            $At.Pos += $n
        } finally { $fs.Dispose() }
        # (A word may be cut in two between two looks.)
        $text = $At.Rest + [Text.Encoding]::UTF8.GetString($bytes, 0, $n)
        $At.Rest = $text.Substring([Math]::Max(0, $text.Length - 200))
        return $text
    } catch { return '' }
}

# The log of the game's program: Native names it itself, in the folder logs of the data folder it was given.
function Find-GameLog([string]$DataDir) {
    $dir = Join-Path $DataDir 'logs'
    if (-not [IO.Directory]::Exists($dir)) { return '' }
    $all = @([IO.Directory]::GetFiles($dir, 'native-*-game*.log') | Sort-Object { [IO.File]::GetLastWriteTimeUtc($_) } -Descending)
    if ($all.Count) { return $all[0] }
    return ''
}

# By these words in the log the card was lost. (The first is what Native writes for the launcher, `session.rs`.)
$LostWords = 'host GPU device removed|0x887[Aa]000[567]|DXGI_ERROR_DEVICE_(?:REMOVED|HUNG|RESET)'

# The time a line of the log was written (UTC), or $null. (`2026-12-28T23:31:56.623916Z  INFO ...`)
function Get-LogLineTime([string]$Line) {
    if ($Line.Length -lt 20 -or $Line[4] -ne '-' -or $Line[10] -ne 'T') { return $null }
    $t = [datetime]::MinValue
    $styles = [Globalization.DateTimeStyles]'AssumeUniversal, AdjustToUniversal'
    if ([datetime]::TryParseExact($Line.Substring(0, 19), 'yyyy-MM-ddTHH:mm:ss', $inv, $styles, [ref]$t)) { return $t }
    return $null
}

# What a line says, without its time and the name of the part of the program that wrote it.
function Get-LogLineText([string]$Line) {
    $m = [regex]::Match($Line, '^\S+Z\s+(?:TRACE|DEBUG|INFO|WARN|ERROR)\s+[\w:]+:\s(.*)$')
    if ($m.Success) { return $m.Groups[1].Value.Trim() }
    return $Line.Trim()
}

# What of a run's log is counted, and what it says.
#
# Two spans. The whole drive, from READY to END: its long frames (over 33, 50 and 100 ms) and the pipelines a draw stood for. And the counted
# part, for the mean and the card's time: not before Native has gone over from many marks to few (with XIAOHU_NATIVE_RECORD it marks every draw
# for the first two minutes of the world, which costs a Radeon 5 to 14 %): from $CountFromUtc on, the moment this kit saw that in the record; where
# it saw none, from $Skip seconds behind READY. $Names: names of switches whose lines are kept for the report. $Says: what the log writes when
# the run's switch is in force. $OffWords: @{ id = words } the log writes for a switch that is off; which of them it wrote comes back in OffSeen.
function Parse-RunMetrics([string]$LogPath, [double]$Skip = 0, $CountFromUtc = $null, [string[]]$Names = @(), [string]$Says = '', [hashtable]$OffWords = @{}) {
    $res = [ordered]@{
        ReadySeen       = $false
        EndSeen         = $false
        VoidReason      = ''
        FsrActive       = $false
        InForce         = $false
        OffSeen         = @()
        LostCard        = $false
        LostCardLine    = ''
        CrashLine       = ''
        CountedFrom     = ''
        CountedS        = 0.0
        Frames          = 0
        AvgMs           = 0.0
        AvgFps          = 0.0
        P99Ms           = 0.0
        Low1PctFps      = 0.0
        Low1MeanFps     = 0.0
        MaxMs           = 0.0
        Over33Count     = 0
        Over50Count     = 0
        Over100Count    = 0
        DriveFrames     = 0
        DriveS          = 0.0
        DriveOver33     = 0
        DriveOver50     = 0
        DriveOver100    = 0
        DriveMaxMs      = 0.0
        WaitedCount     = 0
        WaitedMs        = 0.0
        WaitedLongestMs = 0.0
        WaitedFromDisk  = 0
        WaitedCompiled  = 0
        PipelinesLine   = ''
        GfxBusyMs       = 0.0
        CmpBusyMs       = 0.0
        ListsPerFrame   = 0.0
        WayMetres       = 0
        WaySeconds      = 0
        WayPoints       = 0
        WayMark         = ''
        Way             = ''
        PassBreakdown   = [ordered]@{}
        Kinds           = [ordered]@{}
        Said            = @()
        Tail            = @()
    }
    if (-not $LogPath -or -not [IO.File]::Exists($LogPath)) { return [pscustomobject]$res }

    $text = Read-LogTextShared $LogPath
    $lines = $text -split "`r?`n"

    $postReadyUs = New-Object System.Collections.Generic.List[double]
    $driveUs = New-Object System.Collections.Generic.List[double]
    $gfxSamples = New-Object System.Collections.Generic.List[double]
    $cmpSamples = New-Object System.Collections.Generic.List[double]
    $listSamples = New-Object System.Collections.Generic.List[double]
    $said = New-Object System.Collections.Generic.List[string]
    $offSeen = New-Object System.Collections.Generic.List[string]
    $purposeSums = @{}
    $kindSums = @{}
    $timeLines = 0
    $purposeLines = 0
    $ready = $false
    $readyTime = $null
    $drives = $false
    $measures = $false
    $over = $false
    $goneUs = 0.0
    $fromTime = if ($CountFromUtc) { ([datetime]$CountFromUtc).AddSeconds(5) } else { $null }
    $res.CountedFrom = if ($fromTime) { 'few marks' } else { "$Skip s behind READY" }

    # Lines kept whatever the run: the version, which FSR answers, what the second queue and the layouts say.
    $keep = 'this version: |FSR: (?:ready|made for|not to be had|.* was asked for)|async compute(?: kept on|: )|the title''s compute on a queue of its own|PC renderer: targets|XIAOHU_NATIVE_PC_RENDER_NEAR'
    foreach ($n in $Names) { if ($n) { $keep += '|' + [regex]::Escape($n) + '\b' } }
    $keepRx = New-Object regex($keep)
    # A pipeline that a draw stood for, or was left out for: how long, and where it came from.
    $waitRx = New-Object regex(': (?:a draw waited|a draw wanted it, which took|draws were left out for it, which took) ([\d.]+) ms(?: for it \((from disk|compiled|refused)\))?')

    foreach ($l in $lines) {
        if ($l.Length -eq 0) { continue }
        if ($l -match 'test scene:\s*READY') { $ready = $true; $res.ReadySeen = $true; $readyTime = Get-LogLineTime $l }
        if ($l -match 'test drive:\s*END') {
            # (What comes behind the drive's end is the player standing at its last point.)
            $res.EndSeen = $true; $over = $true; $measures = $false; $drives = $false
            if ($l -match '([\d.]+) m in ([\d.]+) s') { $res.WayMetres = [int][double]::Parse($Matches[1], $inv); $res.WaySeconds = [int][double]::Parse($Matches[2], $inv) }
        }
        if ($l -match 'test drive:\s*ROUTE\s+(\S+)') {
            # (The points are those the drive came past: a run that got a few metres further has one more. The way itself is the game's map and
            # is not for the report: how many points it has and a short sum of them stand there.)
            $res.Way = $Matches[1]
            $res.WayPoints = @($res.Way -split '\+').Count
            $sha = [Security.Cryptography.SHA256]::Create()
            try { $res.WayMark = ([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::ASCII.GetBytes($res.Way)), 0, 4) -replace '-', '').ToLowerInvariant() } finally { $sha.Dispose() }
        }
        if (-not $res.VoidReason -and $l -match 'test scene:\s*VOID\s+(.+)$') { $res.VoidReason = $Matches[1].Trim() }
        if ($l -match '\bFSR: ready \(') { $res.FsrActive = $true }
        if ($Says -and -not $res.InForce -and $l -match $Says) { $res.InForce = $true }
        foreach ($id in $OffWords.Keys) { if (-not $offSeen.Contains($id) -and $l -match $OffWords[$id]) { $offSeen.Add($id) } }
        if (-not $res.LostCard -and $l -match $LostWords) {
            $res.LostCard = $true
            $res.LostCardLine = (Get-LogLineText $l)
        }
        # (By the letter: every status line of the renderer has "0 panics" in it.)
        if (-not $res.CrashLine -and $l -cmatch 'unhandled exception|host abort|host GPU failure|\bPANIC\b|panicked at') {
            $res.CrashLine = (Get-LogLineText $l)
        }
        if ($l.IndexOf('pipelines: ') -ge 0 -and -not $over -and $l -match 'pipelines: \d+ objects of the engine''s') {
            $t = Get-LogLineText $l
            if ($t.Length -gt 900) { $t = $t.Substring(0, 900) + ' ...' }
            $res.PipelinesLine = $t
        }
        if ($ready -and -not $over -and $l.IndexOf(' ms') -ge 0) {
            $w = $waitRx.Match($l)
            if ($w.Success) {
                $took = [double]::Parse($w.Groups[1].Value, $inv)
                $res.WaitedCount++
                $res.WaitedMs += $took
                if ($took -gt $res.WaitedLongestMs) { $res.WaitedLongestMs = $took }
                if ($w.Groups[2].Value -eq 'from disk') { $res.WaitedFromDisk++ } elseif ($w.Groups[2].Value -eq 'compiled') { $res.WaitedCompiled++ }
            }
        }
        if ($said.Count -lt 24 -and $l.IndexOf('frame_us=[') -lt 0 -and $keepRx.IsMatch($l)) {
            $t = Get-LogLineText $l
            # (Where AMD's files lie is nobody's business: the versions behind it are.)
            $t = [regex]::Replace($t, '^FSR: ready \([^;]*;\s*', 'FSR: ready (')
            if ($t.Length -gt 420) { $t = $t.Substring(0, 420) + ' ...' }
            if (-not $said.Contains($t)) { $said.Add($t) }
        }

        if ($l -match 'title present intervals:\s*frame_us=\[([^\]]+)\]') {
            $nums = $Matches[1] -split ','
            $at = Get-LogLineTime $l
            # (A list has the frames of the five seconds before it. The drive has those of a list written five seconds behind READY or later; where
            # the log's clock cannot be read, of the next one behind READY.)
            if ($ready -and -not $over -and -not $drives -and (-not $at -or -not $readyTime -or $at -ge $readyTime.AddSeconds(5))) { $drives = $true }
            # (By the clock a list counts itself once it was written five seconds behind the change of marks; by seconds the next one is the first.)
            if ($fromTime -and $ready -and -not $over -and -not $measures -and $at -and $at -ge $fromTime) { $measures = $true }
            foreach ($n in $nums) {
                $v = 0.0
                if ([double]::TryParse($n.Trim(), [Globalization.NumberStyles]::Float, $inv, [ref]$v) -and $v -gt 0.0) {
                    if ($measures) { $postReadyUs.Add($v) }
                    if ($drives) { $driveUs.Add($v) }
                    if ($ready) { $goneUs += $v }
                }
            }
            if (-not $fromTime -and $ready -and -not $over -and -not $measures -and $goneUs -ge $Skip * 1000000.0) { $measures = $true }
            continue
        }

        if ($measures -and $l -match "the card's time per frame over \d+ frames") {
            $timeLines++
            if ($l -match 'the graphics queue worked ([\d.]+) ms of [\d.]+ in ([\d.]+) lists') {
                $gfxSamples.Add([double]::Parse($Matches[1], $inv))
                $listSamples.Add([double]::Parse($Matches[2], $inv))
            }
            if ($l -match 'the compute queue worked ([\d.]+) ms') {
                $cmpSamples.Add([double]::Parse($Matches[1], $inv))
            }
            # The kinds of work that have a name in words: clears, copies, back to the layouts between lists and the like. (Draws and programs
            # are told by what they are for, in the next line.)
            foreach ($k in [regex]::Matches($l, '\|\s*([\d.]+) ms \([^)]*\)\s+([a-z][a-z'' ]{2,60}?)\s*(?=\||;|$)')) {
                $name = $k.Groups[2].Value.Trim()
                if ($name -match '^draws\b') { continue }
                if (-not $kindSums.ContainsKey($name)) { $kindSums[$name] = 0.0 }
                $kindSums[$name] += [double]::Parse($k.Groups[1].Value, $inv)
            }
        }

        if ($measures -and $l -match "what the card's time per frame went to:(.+)$") {
            $purposeLines++
            foreach ($seg in ($Matches[1] -split '\s*\|\s*')) {
                if ($seg -match '^([A-Za-z][A-Za-z0-9 _/''-]{1,40}?)\s+([\d.]+)\s+ms\b') {
                    $cat = $Matches[1].Trim()
                    if (-not $purposeSums.ContainsKey($cat)) { $purposeSums[$cat] = 0.0 }
                    # (A kind of work can be on both queues: both count.)
                    $purposeSums[$cat] += [double]::Parse($Matches[2], $inv)
                }
            }
        }
    }

    # The whole drive: how many frames, and how many of them were long.
    if ($driveUs.Count -gt 0) {
        $sum = 0.0
        foreach ($us in $driveUs) {
            $ms = $us / 1000.0
            $sum += $ms
            if ($ms -gt 33.333) { $res.DriveOver33++ }
            if ($ms -gt 50.0) { $res.DriveOver50++ }
            if ($ms -gt 100.0) { $res.DriveOver100++ }
            if ($ms -gt $res.DriveMaxMs) { $res.DriveMaxMs = $ms }
        }
        $res.DriveFrames = $driveUs.Count
        $res.DriveS = [Math]::Round($sum / 1000.0, 1)
        $res.DriveMaxMs = [Math]::Round($res.DriveMaxMs, 1)
    }
    $res.WaitedMs = [Math]::Round($res.WaitedMs, 0)
    $res.WaitedLongestMs = [Math]::Round($res.WaitedLongestMs, 0)

    # The counted part. (Never the frames of the menu or of the load in their place.)
    $useUs = $postReadyUs
    if ($useUs.Count -gt 0) {
        $msArr = New-Object double[] $useUs.Count
        $sumMs = 0.0
        for ($i = 0; $i -lt $useUs.Count; $i++) {
            $ms = $useUs[$i] / 1000.0
            $msArr[$i] = $ms
            $sumMs += $ms
            if ($ms -gt 33.333) { $res.Over33Count++ }
            if ($ms -gt 50.0) { $res.Over50Count++ }
            if ($ms -gt 100.0) { $res.Over100Count++ }
        }
        [Array]::Sort($msArr)
        $n = $msArr.Length
        $avgMs = $sumMs / $n
        $p99Idx = [Math]::Min($n - 1, [int][Math]::Floor(0.99 * ($n - 1)))
        $p99Ms = $msArr[$p99Idx]
        $tailCount = [Math]::Max(1, [int][Math]::Ceiling($n * 0.01))
        $tailSum = 0.0
        for ($i = $n - $tailCount; $i -lt $n; $i++) { $tailSum += $msArr[$i] }
        $tailMeanMs = $tailSum / $tailCount

        $res.Frames = $n
        $res.CountedS = [Math]::Round($sumMs / 1000.0, 1)
        $res.AvgMs = [Math]::Round($avgMs, 2)
        $res.AvgFps = [Math]::Round((1000.0 / $avgMs), 1)
        $res.P99Ms = [Math]::Round($p99Ms, 2)
        $res.Low1PctFps = [Math]::Round((1000.0 / $p99Ms), 1)
        $res.Low1MeanFps = [Math]::Round((1000.0 / $tailMeanMs), 1)
        $res.MaxMs = [Math]::Round($msArr[$n - 1], 1)
    }

    $mean = { param($all) if ($all.Count -eq 0) { return 0.0 }; $s = 0.0; foreach ($x in $all) { $s += $x }; return $s / $all.Count }
    $res.GfxBusyMs = [Math]::Round((& $mean $gfxSamples), 2)
    $res.CmpBusyMs = [Math]::Round((& $mean $cmpSamples), 2)
    $res.ListsPerFrame = [Math]::Round((& $mean $listSamples), 1)

    # Each over all the lines that were counted: a kind that one line does not name had next to nothing in it.
    foreach ($c in @($purposeSums.Keys | Sort-Object { $purposeSums[$_] } -Descending)) { $res.PassBreakdown[$c] = [Math]::Round($purposeSums[$c] / [Math]::Max(1, $purposeLines), 3) }
    foreach ($c in @($kindSums.Keys | Sort-Object { $kindSums[$_] } -Descending)) { $res.Kinds[$c] = [Math]::Round($kindSums[$c] / [Math]::Max(1, $timeLines), 3) }
    $res.Said = $said.ToArray()
    $res.OffSeen = $offSeen.ToArray()

    # The end of the log, for a run that did not come through: what was written last, without the lists of frames.
    $last = New-Object System.Collections.Generic.List[string]
    for ($i = $lines.Length - 1; $i -ge 0 -and $last.Count -lt 120; $i--) {
        $l = $lines[$i]
        if ($l.Length -eq 0 -or $l.IndexOf('frame_us=[') -ge 0 -or $l.IndexOf("card's time per frame") -ge 0) { continue }
        if ($l.Length -gt 600) { $l = $l.Substring(0, 600) + ' ...' }
        $last.Add($l)
    }
    $last.Reverse()
    $res.Tail = $last.ToArray()

    return [pscustomobject]$res
}

# Whether two runs went the same way: the points one came past are the beginning of the other's (one that got a little further has a few more).
function Test-KitSameWay([string]$A, [string]$B) {
    if (-not $A -or -not $B) { return $false }
    $short = $A; $long = $B
    if ($A.Length -gt $B.Length) { $short = $B; $long = $A }
    return ($long -eq $short) -or $long.StartsWith($short + '+', [StringComparison]::Ordinal)
}

# ---- Single group runner ----------------------------------------------------------------------------------------

function Invoke-NativeGroupRun {
    param(
        [string]$GroupId,
        [string]$GroupTitle,
        [hashtable]$GroupEnv,
        [string]$NativeExe,
        [string]$NativeBinDir,
        [string]$GameExe,
        [string]$GameRoot,
        [string]$HomeDir,
        [string]$CacheDir,
        [string]$FsrDir,
        [string]$Lists,
        [string]$ClassicLines,
        [string]$PlayLine,
        [string]$CardName,
        [bool]$NamesCard,
        [string]$SeedDataDir,
        [string]$InputScriptPath,
        [string]$RunDir,
        [int]$ForSeconds,
        [int]$Skip,
        [string]$Says = '',
        [string[]]$Names = @(),
        [hashtable]$OffWords = @{},
        [bool]$Long = $false,
        [int]$LoadSeconds = 480
    )

    Ensure-Dir $RunDir
    $runDataDir = Join-Path $RunDir 'data'
    Copy-FolderFiltered $SeedDataDir $runDataDir @()
    $logFile = ''

    $psi = New-Object Diagnostics.ProcessStartInfo($NativeExe, ("run `"" + $GameExe + "`" --execute"))
    $psi.WorkingDirectory = Split-Path $NativeExe -Parent
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = $utf8
    $psi.StandardErrorEncoding = $utf8

    $envMap = $psi.EnvironmentVariables
    # No switch that stands in this PC's environment, so that every run begins alike.
    foreach ($k in @($envMap.Keys)) {
        if ($k -match '^(?:XIAOHU|VICTORY|GTA6)_') { $envMap.Remove($k) }
    }

    # As the launcher starts it (New-NativeStart), but with the copy of the saves, without mods, limits, rays and generated frames, and with FSR,
    # whatever the player plays with: that is what a Radeon has, and one of the switches is about it.
    $baseEnv = @{
        XIAOHU_NATIVE_UPSCALER              = 'fsr'
        XIAOHU_HOME                         = $HomeDir
        XIAOHU_NATIVE_DATA_DIR              = $runDataDir
        XIAOHU_NATIVE_HOME                  = $runDataDir
        XIAOHU_NATIVE_CACHE_DIR             = $CacheDir
        XIAOHU_NATIVE_GAME_DIR              = $GameRoot
        XIAOHU_NATIVE_CLASSIC_PLAY          = $PlayLine
        XIAOHU_NATIVE_ANY_CARD              = '1'
        XIAOHU_NATIVE_RECORD                = 'radeon'
        XIAOHU_NATIVE_NO_MODS               = '1'
        XIAOHU_NATIVE_SKIP_INTRO            = '1'
        XIAOHU_NATIVE_SKIP_START            = '1'
        XIAOHU_NATIVE_FRAME_GENERATION      = 'off'
        XIAOHU_NATIVE_RAY_TRACING           = 'off'
        XIAOHU_NATIVE_FRAME_RATE            = 'unlimited'
        XIAOHU_NATIVE_BACKGROUND_FPS        = 'off'
        XIAOHU_NATIVE_NO_TEARING            = '0'
        XIAOHU_NATIVE_LOG_FRAME_TIMES       = '1'
        XIAOHU_NATIVE_PC_RENDER_TIMES       = '3'
        XIAOHU_NATIVE_PC_RENDER_TIMES_PARTS = '1'
        XIAOHU_NATIVE_INPUT_SCRIPT          = $InputScriptPath
        XIAOHU_TEST_SCENE                   = ('city-day,seat=foot,for=' + $ForSeconds)
    }
    if ($FsrDir) { $baseEnv['XIAOHU_NATIVE_FSR_PATH'] = $FsrDir }
    if ($Lists) { $baseEnv['XIAOHU_NATIVE_LISTS'] = $Lists }
    if ($ClassicLines) { $baseEnv['XIAOHU_NATIVE_CLASSIC_LINES'] = $ClassicLines }
    if ($NamesCard) { $baseEnv['XIAOHU_NATIVE_ADAPTER'] = $CardName }

    foreach ($k in $baseEnv.Keys) { $envMap[$k] = "$($baseEnv[$k])" }
    # Every switch is held off, then this run's own is turned on.
    $held = Get-KitOffEnv
    foreach ($k in $held.Keys) { $envMap[$k] = "$($held[$k])" }
    foreach ($k in $GroupEnv.Keys) { $envMap[$k] = "$($GroupEnv[$k])" }

    $startedAt = Get-Date
    $script:runSince = $startedAt.AddSeconds(-1)
    Say ("  Starting " + $GroupId + " (" + $GroupTitle + ")...") 'White'
    $starter = [Diagnostics.Process]::Start($psi)
    $stdoutTask = $starter.StandardOutput.ReadToEndAsync()
    $stderrTask = $starter.StandardError.ReadToEndAsync()

    # Until the game begins Native may have something to make ready (after a new driver: many minutes). From the game's log on it has to go forward.
    $prepareSec = 2700
    $loadSec = [Math]::Max(480, $LoadSeconds)
    $readyAfter = 0
    $walkSec = $ForSeconds + 120
    $gameAt = $null
    $readyAt = $null
    $saidPrepare = $false
    $news = @{ Pos = [int64]0; Rest = '' }
    # Native's record of the run, and when it said that it marks only a few things from here on (two minutes after the world is there).
    $record = ''
    $recordNews = @{ Pos = [int64]0; Rest = '' }
    $fewMarksAt = $null
    $status = 'OK'
    $note = ''

    try {
        while ($true) {
            Start-Sleep -Seconds 2
            $now = Get-Date
            $elapsed = ($now - $startedAt).TotalSeconds
            $alive = @(Get-NativeProcs $NativeBinDir | Where-Object { $_.Since -ge $script:runSince }).Count

            $newest = Find-GameLog $runDataDir
            if ($newest -and $newest -ne $logFile) {
                # (There is another one where the game has started itself again.)
                $logFile = $newest
                $news = @{ Pos = [int64]0; Rest = '' }
                $record = ''; $recordNews = @{ Pos = [int64]0; Rest = '' }; $fewMarksAt = $null
                if (-not $gameAt) { $gameAt = $now }
            }
            $txt = Read-LogNews $logFile $news
            if (-not $fewMarksAt -and $logFile) {
                if (-not $record) {
                    try { $record = @([IO.Directory]::GetFiles((Join-Path $runDataDir 'logs'), 'record-*.txt') | Where-Object { [IO.Path]::GetFileName($_) -notlike 'record-setup-*' } | Sort-Object { [IO.File]::GetLastWriteTimeUtc($_) } -Descending | Select-Object -First 1) -join '' } catch { $record = '' }
                }
                if ($record -and (Read-LogNews $record $recordNews) -match 'from here on at each change of targets') { $fewMarksAt = [datetime]::UtcNow }
            }

            # The file is what a lost card leaves for the next start (`settings::watch_next_start`).
            if ($txt -match $LostWords -or [IO.File]::Exists((Join-Path $runDataDir '7952987A\watch-the-card.txt'))) {
                $status = 'LOST_CARD'
                $note = 'The graphics card was lost (device removed or hung).'
                # (Native writes down what the card was at, and ends by itself.)
                $until = (Get-Date).AddSeconds(40)
                while ((Get-Date) -lt $until -and @(Get-NativeProcs $NativeBinDir | Where-Object { $_.Since -ge $script:runSince }).Count) { Start-Sleep -Seconds 1 }
                break
            }
            if (-not $readyAt -and $txt -match 'test scene:\s*READY') {
                $readyAt = $now
                $readyAfter = [int]$elapsed
                Say ("    In the street after " + [int]$elapsed + " s; about " + $ForSeconds + " s to go. Please do not click or press anything.") 'Gray'
            }
            if ($txt -match 'test scene:\s*VOID\s+([^\r\n]+)') {
                $status = 'SCENE_VOID'
                $note = 'The scene did not come about: ' + $Matches[1].Trim()
                break
            }
            if ($txt -match 'test drive:\s*(?:REFUSED|NONE:)[^\r\n]*') {
                $status = 'SCENE_REFUSED'
                $note = $Matches[0].Trim()
                break
            }
            if ($txt -match 'test drive:\s*END') {
                # (The last five seconds of frames are written then.)
                Start-Sleep -Seconds 6
                $note = 'Went to its end.'
                break
            }

            if ($starter.HasExited -and $alive -eq 0) {
                if (-not $gameAt) {
                    $status = 'START_FAILED'
                    $note = "Native did not start the game (code $($starter.ExitCode)); see starter-output.txt."
                } else {
                    $status = 'CRASH'
                    $note = 'The game ended by itself before the scene was over.'
                }
                break
            }
            if (-not $gameAt) {
                if ($elapsed -ge 60 -and -not $saidPrepare) {
                    $saidPrepare = $true
                    Say '    Native makes something ready first (after a new driver this can take many minutes)...' 'Gray'
                }
                if ($elapsed -ge $prepareSec) {
                    $status = 'START_TIMEOUT'
                    $note = "The game had not begun after $prepareSec s."
                    break
                }
                continue
            }
            if (-not $readyAt -and ($now - $gameAt).TotalSeconds -ge $loadSec) {
                $status = 'LOAD_TIMEOUT'
                $note = "Not in the street $loadSec s after the game began."
                break
            }
            if ($readyAt -and ($now - $readyAt).TotalSeconds -ge $walkSec) {
                $status = 'TIMEOUT'
                $note = "Not at the end $walkSec s after it began: the picture may have stood still."
                break
            }
        }
    } finally {
        Stop-KitRun $NativeBinDir
        try {
            $outText = if ($stdoutTask.Wait(3000)) { $stdoutTask.Result } else { '' }
            $errText = if ($stderrTask.Wait(3000)) { $stderrTask.Result } else { '' }
            if ($outText -or $errText) {
                Write-Utf8 (Join-Path $RunDir 'starter-output.txt') ($outText + "`r`n" + $errText)
            }
        } catch { }
    }

    # (Windows writes these a few seconds later.)
    if ($status -ne 'OK') { Start-Sleep -Seconds 8 }
    $endedAt = Get-Date
    $tdrEvents = @(Get-DisplayTdrEvents $startedAt $endedAt)
    if ($tdrEvents.Count -gt 0) {
        Write-Utf8 (Join-Path $RunDir 'events.txt') ($tdrEvents -join "`r`n")
        # (A report can be of an older restart that Windows only sends now: that alone is no loss.)
        if ($status -ne 'LOST_CARD' -and @($tdrEvents -like 'Event 4101*').Count) {
            $status = 'LOST_CARD'
            $note = 'Windows restarted the graphics driver during this run.'
        }
    }

    $newest = Find-GameLog $runDataDir
    if ($newest) { $logFile = $newest }
    # (The run that is not counted is read from READY on, whatever is marked: it only has to have come through.)
    if ($Skip -le 0) { $fewMarksAt = $null }
    $metrics = Parse-RunMetrics $logFile $Skip $fewMarksAt $Names $Says $OffWords
    if ($metrics.LostCard -and $status -ne 'LOST_CARD') {
        $status = 'LOST_CARD'
        $note = 'The log tells of a lost graphics card.'
    }
    if ($status -eq 'OK' -and $metrics.Frames -lt 300) {
        $status = 'NO_FRAMES'
        $note = 'It went to its end, but too few frames were counted.'
    }

    return [pscustomobject]@{
        GroupId    = $GroupId
        Title      = $GroupTitle
        Switches   = $GroupEnv
        Status     = $status
        Note       = $note
        AfterLoss  = $false
        DurationS  = [Math]::Round(($endedAt - $startedAt).TotalSeconds, 1)
        RunDir     = $RunDir
        LogFile    = $logFile
        DataDir    = $runDataDir
        TdrCount   = $tdrEvents.Count
        Says       = $Says
        Long       = $Long
        OffAsked   = @($OffWords.Keys)
        ReadyAfterS = $readyAfter
        Section    = @()
        Metrics    = $metrics
    }
}
# ---- The one report ---------------------------------------------------------------------------------------------

# Whether a finished line may stand in the report: no drive or network path, no folder of a user, no e-mail address, none of this PC's names.
# (Everything went through Protect-KitLine before. This is the last look: what still has such a thing in it is left out whole.)
function Test-KitLineClean([string]$Line, $Ctx) {
    # (What Protect-KitLine puts in a path's place begins with "<": `C:\<path>`.)
    if ($Line -match '(?<![A-Za-z0-9])[A-Za-z]:[\\/](?!<)') { return $false }
    if ($Line -match '\\\\[^\s<\\]') { return $false }
    if ($Line -match '(?i)[\\/](?:Users|home|Documents and Settings)[\\/](?!<)') { return $false }
    if ($Line -match '[\w.+%-]+@[\w-]+\.[\w-]+') { return $false }
    foreach ($n in $Ctx.Names) {
        if (-not $n) { continue }
        $pat = '(?<![\p{L}\p{N}])' + [regex]::Escape($n) + '(?![\p{L}\p{N}])'
        if ($Ctx.Words -contains $n.ToLowerInvariant()) {
            if ($n -cmatch '[A-Z]' -and $n -cmatch '[a-z]' -and $Line -cmatch $pat) { return $false }
        } elseif ($Line -match $pat) { return $false }
    }
    return $true
}

# The last $Count lines of a text file, cleaned. Nothing where there is no such file.
function Get-CleanTail([string]$Path, [int]$Count, $Ctx) {
    if (-not $Path -or -not [IO.File]::Exists($Path)) { return @() }
    try {
        $all = @((Read-LogTextShared $Path) -split "`r?`n" | Where-Object { $_.Trim() })
        $from = [Math]::Max(0, $all.Count - $Count)
        $out = @()
        for ($i = $from; $i -lt $all.Count; $i++) {
            $l = $all[$i]
            if ($l.Length -gt 600) { $l = $l.Substring(0, 600) + ' ...' }
            $out += (Protect-KitLine $l $Ctx)
        }
        return $out
    } catch { return @() }
}

# What the report says of one run beside its numbers, cleaned: made as soon as the run is over, so that its folder can go.
function New-RunSection($Run, $Ctx) {
    $m = $Run.Metrics
    $out = New-Object System.Collections.Generic.List[string]
    $set = @($Run.Switches.Keys | Sort-Object | ForEach-Object { "$_=$($Run.Switches[$_])" }) -join ' '
    $out.Add("--- $($Run.GroupId): $($Run.Title)")
    $out.Add("  set:      " + $(if ($set) { $set } else { 'nothing (all switches held off)' }))
    $out.Add("  result:   $($Run.Status). $($Run.Note)")
    if ($Run.Says) { $out.Add("  in force: " + $(if ($m.InForce) { 'yes, the log says so' } else { 'NOT SHOWN by the log (its numbers then say nothing about the switch)' })) }
    if ($Run.AfterLoss) { $out.Add('  (after a lost card: the driver had been restarted before this run)') }
    if ($Run.ReadyAfterS -gt 0) { $out.Add("  start:    $($Run.ReadyAfterS) s until the drive began") }
    if ($m.DriveFrames -gt 0) {
        $out.Add("  long frames, the whole drive ($($m.DriveFrames) frames in $($m.DriveS) s): $($m.DriveOver33) over 33 ms, $($m.DriveOver50) over 50 ms, $($m.DriveOver100) over 100 ms; the longest $($m.DriveMaxMs) ms")
        $out.Add("  pipelines a draw stood for on the drive: $($m.WaitedCount)" + $(if ($m.WaitedCount) { " ($($m.WaitedFromDisk) from disk, $($m.WaitedCompiled) compiled), $($m.WaitedMs) ms in all, the longest $($m.WaitedLongestMs) ms" } else { '' }))
    }
    if ($m.Frames -gt 0) {
        $out.Add("  counted:  $($m.Frames) frames in $($m.CountedS) s, from $($m.CountedFrom) to the drive's end; of them $($m.Over33Count) over 33 ms, $($m.Over50Count) over 50 ms, $($m.Over100Count) over 100 ms, the longest $($m.MaxMs) ms")
        $out.Add("  drive:    $($m.WayMetres) m in $($m.WaySeconds) s, $($m.WayPoints) points, mark $($m.WayMark)")
    }
    if ($m.PassBreakdown -and $m.PassBreakdown.Count -gt 0) {
        $parts = @(); $n = 0
        foreach ($k in $m.PassBreakdown.Keys) { if ($n -ge 16) { break }; $parts += ("$k " + $m.PassBreakdown[$k].ToString('0.00', $inv)); $n++ }
        $out.Add('  the card''s ms a frame went to: ' + ($parts -join ' | '))
    }
    if ($m.Kinds -and $m.Kinds.Count -gt 0) {
        $parts = @(); $n = 0
        foreach ($k in $m.Kinds.Keys) { if ($n -ge 10) { break }; $parts += ("$k " + $m.Kinds[$k].ToString('0.000', $inv)); $n++ }
        $out.Add('  of that by kind:               ' + ($parts -join ' | '))
    }
    # A run of Native as it is also shows that the log's words for a switch are what this kit looks for.
    if (@($Run.OffAsked).Count -gt 0 -and $m.ReadySeen) {
        $not = @($Run.OffAsked | Where-Object { $m.OffSeen -notcontains $_ })
        $out.Add('  off, as the log says: ' + $(if (@($m.OffSeen).Count) { (@($m.OffSeen | Sort-Object) -join ', ') } else { 'none' }) + $(if ($not.Count) { '; the log does NOT name: ' + (($not | Sort-Object) -join ', ') } else { '' }))
    }
    foreach ($l in $m.Said) { $out.Add('  log: ' + (Protect-KitLine $l $Ctx)) }
    if ($m.PipelinesLine) { $out.Add('  log: ' + (Protect-KitLine $m.PipelinesLine $Ctx)) }
    if ($m.LostCardLine) { $out.Add('  lost card: ' + (Protect-KitLine $m.LostCardLine $Ctx)) }
    if ($m.CrashLine) { $out.Add('  crash: ' + (Protect-KitLine $m.CrashLine $Ctx)) }

    # A run that did not come through: what Windows wrote, the end of the log, Native's own record of what the card was at, and what the starter said.
    if ($Run.Status -ne 'OK' -and $Run.RunDir) {
        foreach ($l in (Get-CleanTail (Join-Path $Run.RunDir 'events.txt') 20 $Ctx)) { $out.Add('  windows: ' + $l) }
        foreach ($l in $m.Tail) { $out.Add('  end of log: ' + (Protect-KitLine $l $Ctx)) }
        if ($Run.DataDir) {
            foreach ($l in (Get-CleanTail (Join-Path $Run.DataDir '7952987A\crashes.log') 30 $Ctx)) { $out.Add('  crashes.log: ' + $l) }
            $logs = Join-Path $Run.DataDir 'logs'
            if ([IO.Directory]::Exists($logs)) {
                foreach ($rf in [IO.Directory]::GetFiles($logs, 'record-*.txt')) {
                    foreach ($l in (Get-CleanTail $rf 150 $Ctx)) { $out.Add('  record: ' + $l) }
                }
            }
        }
        foreach ($l in (Get-CleanTail (Join-Path $Run.RunDir 'starter-output.txt') 25 $Ctx)) { $out.Add('  starter: ' + $l) }
    }
    return $out.ToArray()
}

# The base runs that came through: @{ Ms; Fps; LowMs (means); Drift (percent between the two, or -1); Way; Long (their long frames, as words) }.
function Get-KitBase([object[]]$Results) {
    $ok = @($Results | Where-Object { $_.GroupId -like 'base-*' -and $_.Status -eq 'OK' -and $_.Metrics.AvgMs -gt 0 })
    if ($ok.Count -eq 0) { return $null }
    $ms = 0.0; $low = 0.0
    foreach ($r in $ok) { $ms += $r.Metrics.AvgMs; $low += $r.Metrics.P99Ms }
    $ms /= $ok.Count; $low /= $ok.Count
    $drift = -1.0
    if ($ok.Count -ge 2) { $drift = [Math]::Round(100.0 * [Math]::Abs($ok[-1].Metrics.AvgMs - $ok[0].Metrics.AvgMs) / $ok[0].Metrics.AvgMs, 1) }
    $long = @($ok | ForEach-Object { "$($_.Metrics.DriveOver33)/$($_.Metrics.DriveOver50)/$($_.Metrics.DriveOver100)" }) -join ' and '
    return @{ Ms = $ms; Fps = 1000.0 / $ms; LowMs = $low; Drift = $drift; Way = $ok[0].Metrics.Way; Long = $long }
}

# The whole report as lines, before the last look.
function Get-KitReportLines($SysInfo, [string]$XiaohuVersion, [object[]]$Results, [string]$Ended) {
    $gpu = $SysInfo.PrimaryGpu
    $o = New-Object System.Collections.Generic.List[string]
    $o.Add('Xiaohu Native - Radeon test report')
    $o.Add('==================================')
    $o.Add('Kit:            ' + $KitVersion)
    $o.Add('Date (UTC):     ' + (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd HH:mm', $inv))
    $o.Add('Xiaohu:         ' + $XiaohuVersion)
    $o.Add('Card:           ' + $(if ($gpu) { "$($gpu.Name) [$($gpu.Family)], $($gpu.DeviceId), $($gpu.VramMB) MB" } else { 'unknown' }))
    $o.Add('Driver:         ' + $(if ($gpu) { "$($gpu.DriverVersion)" + $(if ($gpu.AdrenalinVersion) { " (Adrenalin $($gpu.AdrenalinVersion))" } else { '' }) + $(if ($gpu.DriverDate) { ", $($gpu.DriverDate)" } else { '' }) } else { 'unknown' }))
    $o.Add('Resizable BAR:  ' + $(if ($gpu) { "$($gpu.ReBAR) (largest window $($gpu.BarMB) MB)" } else { 'unknown' }))
    $o.Add('Screen:         ' + $(if ($gpu) { "$($gpu.Width)x$($gpu.Height) at $($gpu.RefreshHz) Hz" } else { 'unknown' }))
    # (Only real cards by name: what else a PC has for a display is its owner's business.)
    $beside = @($SysInfo.AllGpus | Where-Object { -not $gpu -or $_.Name -ne $gpu.Name })
    $cards = @($beside | Where-Object { $_.Name -match '(?i)\b(?:AMD|Radeon|NVIDIA|GeForce|Quadro|Intel|Arc|Iris|UHD)\b' } | ForEach-Object { $_.Name })
    $o.Add('Other cards:    ' + $(if ($cards.Count) { $cards -join '; ' } else { 'none' }) + $(if ($beside.Count -gt $cards.Count) { " (and $($beside.Count - $cards.Count) that is no card by its name)" } else { '' }))
    $o.Add('Processor:      ' + "$($SysInfo.CpuName) ($($SysInfo.CpuCores) cores, $($SysInfo.CpuThreads) threads)")
    $o.Add('Windows:        ' + "$($SysInfo.OsName) (build $($SysInfo.OsBuild))")
    $o.Add('Memory:         ' + "$($SysInfo.RamTotalMB) MB, $($SysInfo.RamFreeMB) MB free at the start")
    $o.Add('The runs:       the same drive through the city at noon, on foot, ray tracing off, no generated frames, no limit of frames, no mods, FSR;')
    $o.Add('                size and quality are the player''s own. All switches are held off but the one a run names.')
    if ($Ended) { $o.Add('Ended early:    ' + $Ended) }
    $o.Add('')

    $base = Get-KitBase $Results
    $form = '{0,-13} {1,-13} {2,-5} {3,6} {4,6} {5,6} {6,6} {7,5} {8,5} {9,5} {10,7} {11,6} {12,6} {13,5} {14,5} {15,-5} {16}'
    $o.Add(($form -f 'run', 'result', 'force', 'fps', 'ms', '1%fps', '99%ms', '>33', '>50', '>100', 'longest', 'card', '2nd', 'lists', 'start', 'way', 'against the base runs'))
    $o.Add(('-' * 150))
    foreach ($r in $Results) {
        $m = $r.Metrics
        if ($m.Frames -eq 0 -and $m.DriveFrames -eq 0) { $o.Add(('{0,-13} {1,-13}' -f $r.GroupId, $r.Status)); continue }
        $force = if (-not $r.Says) { '' } elseif ($m.InForce) { 'yes' } else { 'NO' }
        $way = if (-not $m.Way) { '' } elseif (-not $base -or (Test-KitSameWay $m.Way $base.Way)) { 'same' } else { 'OTHER' }
        $against = ''
        if ($base -and $r.Status -eq 'OK' -and $m.AvgMs -gt 0 -and $r.GroupId -notlike 'base-*' -and $r.GroupId -ne 'warm-up') {
            if ($r.Long) {
                $against = "long frames $($m.DriveOver33)/$($m.DriveOver50)/$($m.DriveOver100), the base runs $($base.Long)"
            } else {
                $fps = 100.0 * ($base.Ms / $m.AvgMs - 1.0)
                $low = 100.0 * ($base.LowMs / $m.P99Ms - 1.0)
                $against = [string]::Format($inv, '{0:+0.0;-0.0} % fps, {1:+0.0;-0.0} % 1% fps', $fps, $low)
                if ($base.Drift -ge 0 -and [Math]::Abs($fps) -le [Math]::Max($base.Drift, 1.5)) { $against += ' (no more than the base runs differ)' }
            }
        }
        $o.Add(([string]::Format($inv, '{0,-13} {1,-13} {2,-5} {3,6:F1} {4,6:F2} {5,6:F1} {6,6:F2} {7,5} {8,5} {9,5} {10,7:F1} {11,6:F2} {12,6:F2} {13,5:F1} {14,5} {15,-5} {16}', `
            $r.GroupId, $r.Status, $force, $m.AvgFps, $m.AvgMs, $m.Low1PctFps, $m.P99Ms, $m.DriveOver33, $m.DriveOver50, $m.DriveOver100, $m.DriveMaxMs, $m.GfxBusyMs, $m.CmpBusyMs, $m.ListsPerFrame, $r.ReadyAfterS, $way, $against)))
    }
    $o.Add('')
    if ($base) {
        $o.Add(([string]::Format($inv, 'The base runs: {0:F1} fps ({1:F2} ms) in the mean; they differ by {2}.', $base.Fps, $base.Ms, $(if ($base.Drift -ge 0) { "$($base.Drift) %: a switch that changes less than that has shown nothing" } else { 'an unknown amount: only one of them came through' }))))
        $o.Add("Their long frames over 33/50/100 ms: $($base.Long). A switch that counts by long frames has shown something only where it is well outside those.")
    } else {
        $o.Add('No base run came through: there is nothing to hold the switches against.')
    }
    $o.Add('fps, ms, 1%fps (what the slowest hundredth of the frames comes to), 99%ms: of the counted part, from few marks to the drive''s end.')
    $o.Add('>33, >50, >100: how many frames of the whole drive took longer than so many ms; longest: its longest frame. card: the ms the card worked for a')
    $o.Add('frame on the graphics queue; 2nd: on the compute queue. lists: lists of commands a frame. start: seconds from the start of the program until the')
    $o.Add('drive began. way: whether the drive went the same points as in the first base run. The warm-up is not counted for anything.')
    $o.Add('')
    foreach ($r in $Results) { foreach ($l in @($r.Section)) { $o.Add($l) }; $o.Add('') }

    $o.Add('--- the same as a table for a program')
    $o.Add('run,result,in_force,frames,counted_s,fps,ms,low1_fps,low1_mean_fps,p99_ms,max_ms,over33,over50,over100,drive_frames,drive_s,drive_over33,drive_over50,drive_over100,drive_max_ms,stood_n,stood_ms,stood_longest_ms,card_ms,second_ms,lists,start_s,way_same,way_mark,way_m,after_loss')
    foreach ($r in $Results) {
        $m = $r.Metrics
        $same = if (-not $m.Way -or -not $base) { '' } else { [int](Test-KitSameWay $m.Way $base.Way) }
        $o.Add(([string]::Format($inv, '{0},{1},{2},{3},{4},{5},{6},{7},{8},{9},{10},{11},{12},{13},{14},{15},{16},{17},{18},{19},{20},{21},{22},{23},{24},{25},{26},{27},{28},{29},{30}', `
            $r.GroupId, $r.Status, $(if ($r.Says) { [int][bool]$m.InForce } else { '' }), $m.Frames, $m.CountedS, $m.AvgFps, $m.AvgMs, $m.Low1PctFps, $m.Low1MeanFps, $m.P99Ms, $m.MaxMs, `
            $m.Over33Count, $m.Over50Count, $m.Over100Count, $m.DriveFrames, $m.DriveS, $m.DriveOver33, $m.DriveOver50, $m.DriveOver100, $m.DriveMaxMs, $m.WaitedCount, $m.WaitedMs, $m.WaitedLongestMs, `
            $m.GfxBusyMs, $m.CmpBusyMs, $m.ListsPerFrame, $r.ReadyAfterS, $same, $m.WayMark, $m.WayMetres, [int][bool]$r.AfterLoss)))
    }
    return $o.ToArray()
}

# Writes the report to the Desktop: @{ Path; LeftOut }.
function Write-KitReport($SysInfo, [string]$XiaohuVersion, [object[]]$Results, [string]$Ended, $Ctx, [string]$Folder) {
    $lines = Get-KitReportLines $SysInfo $XiaohuVersion $Results $Ended
    $clean = New-Object System.Collections.Generic.List[string]
    $left = 0
    foreach ($l in $lines) {
        $c = Protect-KitLine $l $Ctx
        if (Test-KitLineClean $c $Ctx) { $clean.Add($c) }
        else { $left++; $clean.Add('  (a line is left out here: it still had a name or a folder in it)') }
    }
    $clean.Add('')
    $clean.Add("Lines left out at the last look: $left.")
    Ensure-Dir $Folder
    $path = Join-Path $Folder ('xiaohu-radeon-report-' + $runStamp + '.txt')
    Write-Utf8 $path (($clean.ToArray() -join "`r`n") + "`r`n")
    return @{ Path = $path; LeftOut = $left }
}

# A run that was never started, for the report: every switch stands in it, whatever became of it.
function New-LeftOutRun([string]$Id, [string]$Title, [hashtable]$EnvTable, [string]$Why) {
    return [pscustomobject]@{
        GroupId = $Id; Title = $Title; Switches = $EnvTable; Status = 'LEFT_OUT'; Note = $Why; AfterLoss = $false; DurationS = 0.0; ReadyAfterS = 0; Long = $false; OffAsked = @()
        RunDir = ''; LogFile = ''; DataDir = ''; TdrCount = 0; Says = ''; Section = @(); Metrics = (Parse-RunMetrics '')
    }
}

# ---- The kit tried on itself, without the game (RADEON-TEST.cmd -SelfTest) --------------------------------------

function Invoke-KitSelfTest {
    $script:bad = 0
    $is = { param([bool]$Ok, [string]$What) if ($Ok) { Say ("  ok    " + $What) } else { $script:bad++; Say ("  WRONG " + $What) 'Red' } }
    Say-Banner ('The kit tried on itself (PowerShell ' + $PSVersionTable.PSVersion + ')')
    $dir = Join-Path ([IO.Path]::GetTempPath()) ('xrk-selftest-' + $runStamp)
    Ensure-Dir $dir
    try {
        # 0. What is written behind the file's name.
        $words = @(Split-KitLine '-GameDir "E:\Downloads\gta 6 dump\gta 6 dump" -XiaohuDir "C:\Games (x86)\Xiaohu [4.2.4] & more\" -Only ''near, sky-rest''  -SceneSeconds 150 -anycard')
        & $is ($words.Count -eq 9 -and $words[1] -eq 'E:\Downloads\gta 6 dump\gta 6 dump' -and $words[3] -eq 'C:\Games (x86)\Xiaohu [4.2.4] & more\' -and $words[5] -eq 'near, sky-rest') 'a line is taken apart at spaces, but not inside quotes; brackets, an ampersand and a backslash at the end stay'
        $read = Read-KitArguments $words
        & $is ($read -is [hashtable] -and $read.GameDir -eq 'E:\Downloads\gta 6 dump\gta 6 dump' -and $read.SceneSeconds -eq 150 -and $read.AnyCard -eq $true -and $read.Count -eq 5) 'the words become this file''s parameters'
        & $is ((Read-KitArguments @('-GameDir')) -like '?*needs something*' -and (Read-KitArguments @('-Nonsense')) -like '?*nothing this file knows*' -and (Read-KitArguments @('-SceneSeconds', 'dump\gta')) -like '?*needs a number*') 'what is wrong with them is said, not guessed'
        & $is (@(Split-KitLine '').Count -eq 0 -and @(Split-KitLine '-Only ""').Count -eq 2) 'nothing is nothing, and two quotes are an empty word'

        # 1. The switches, and what runs on which PC.
        $count = $Switches.Count
        & $is ($count -eq 9 -and @($Switches | ForEach-Object { $_.Id } | Select-Object -Unique).Count -eq $count) "there are nine switches, each with a name of its own ($count)"
        $off = Get-KitOffEnv
        & $is ($off.Count -eq 12 -and @($off.Values | Where-Object { $_ -ne '0' }).Count -eq 0) "twelve variables are held off in every run ($($off.Count))"
        $sets = @($Switches | ForEach-Object { $_.Env.Keys }) -join ' '
        & $is ($sets -notmatch 'SECOND_QUEUE|COMPUTE_WAITS|EXACT_WAITS|WAITS_BUT_TARGETS|NOREBAR' -and $off.ContainsKey('XIAOHU_NATIVE_SECOND_QUEUE') -and $off.ContainsKey('XIAOHU_NATIVE_PC_EXACT_WAITS') -and $off.ContainsKey('XIAOHU_NATIVE_PC_COMPUTE_WAITS')) 'no run turns on what the notes warn of, and all of that is held off'
        $alone = $true
        foreach ($s in $Switches) {
            $on = Get-KitEnv $s
            foreach ($k in $on.Keys) { if (-not $off.ContainsKey($k) -or $k -notmatch '^XIAOHU_NATIVE_[A-Z0-9_]+$') { $alone = $false } }
            if ($s.After) { foreach ($k in (Get-KitEnv ($Switches | Where-Object { $_.Id -eq $s.After })).Keys) { if (-not $on.ContainsKey($k)) { $alone = $false } } }
            elseif ($on.Count -ne 1) { $alone = $false }
        }
        & $is $alone 'a run sets one switch, or one and the one it needs'
        $runs = { param($fam, $only, $ram = 32000) @(Get-KitPlan $fam $only $false $ram | Where-Object { -not $_.Skip } | ForEach-Object { $_.Id }) -join ',' }
        & $is ((& $runs 'RX 6000 (RDNA2)' '') -eq 'relatives,more-shaders,fsr31,post-rest,sky-rest,discards,submit-batch,near,near-written') 'an RX 6000 with 32 GB runs all nine, the two about long frames first'
        & $is ((& $runs 'RX 6000 (RDNA2)' '' 16300) -eq 'relatives,fsr31,post-rest,sky-rest,discards,submit-batch,near,near-written') 'with 16 GB of memory no more shaders are loaded at the start'
        & $is ((& $runs 'RX 9000 (RDNA4)' '') -eq 'relatives,more-shaders,post-rest,sky-rest,discards,submit-batch') 'an RX 9000 runs six: FSR 3.1 and the near layouts are not for it'
        & $is ((& $runs 'RX 7000 (RDNA3)' 'near-written') -eq 'near,near-written') 'asked for alone, a switch brings the one it needs'
        & $is ((& $runs 'RX 7000 (RDNA3)' 'sky-rest, relatives') -eq 'relatives,sky-rest') 'two asked for run in the kit''s order'
        & $is (@(Get-KitPlan 'Non-AMD' 'near' $true 32000 | Where-Object { -not $_.Skip }).Count -eq 1) 'with -AnyCard a switch runs on any card'

        # 2. Reading a log. 40 frames of 10 ms while Native marks every draw, then 299 of 20 ms and 4 long ones (150, 40, 60, 60 ms), then 2 behind
        # the drive's end. A draw stands for a pipeline once before the drive and twice in it.
        $t0 = [datetime]::SpecifyKind((Get-Date '2027-01-01T10:00:00'), [DateTimeKind]::Utc)
        $stamp = { param($s) $t0.AddSeconds($s).ToString('yyyy-MM-ddTHH:mm:ss', $inv) + '.000000Z' }
        $frames = { param($n, $us) 'title present intervals: frame_us=[' + ((1..$n | ForEach-Object { $us }) -join ', ') + ']' }
        $who = 'Mallory Q. Tester'
        $log = @(
            ((& $stamp 0) + '  INFO xiaohu_native_pc::start: this version: 4.2.4'),
            ((& $stamp 1) + '  INFO xiaohu_native_pc::start: the game''s files: D:\Games\' + $who + '\game; the player''s: C:\Users\mallory\AppData\Local\victory\data-native'),
            ((& $stamp 2) + '  INFO xiaohu_native_pc::render::fsr: FSR: ready (C:\Users\mallory\xiaohu\amd-sdk\amd_fidelityfx_loader_dx12.dll; versions: 4.0.2, 3.1.5; of frame generation: 3.1.5)'),
            ((& $stamp 3) + '  INFO xiaohu_native_pc::render::fsr: FSR: made for at most [1280, 720] to [1920, 1080], marks 0x3: FSR 3.1.5'),
            ((& $stamp 4) + '  INFO xiaohu_native_pc::engine::parts: the engine: post_rest: on (XIAOHU_NATIVE_PC_POST_REST)'),
            ((& $stamp 4) + '  INFO xiaohu_native_pc::engine::parts: the engine: sky_rest: off (XIAOHU_NATIVE_PC_SKY_REST)'),
            ((& $stamp 8) + '  INFO xiaohu_native_pc::render::pipelines: PC renderer: ms=1111111111111111 ps=2222222222222222: a draw waited 900 ms for it (compiled); its thread was at work for 90 % of that'),
            ((& $stamp 5) + '  INFO xiaohu_native::host: ' + (& $frames 50 5000)),
            ((& $stamp 10) + '  WARN xiaohu_native_pc::test_drive: test scene: READY city-day: clock 12:00 stopped, weather sunny, rain 0.00'),
            ((& $stamp 15) + '  INFO xiaohu_native::host: ' + (& $frames 40 10000)),
            ((& $stamp 15) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: the card's time per frame over 40 frames (0 lists had no clock): the graphics queue worked 9.00 ms of 9.50 in 50 lists, 1.00 ms of it in 9 kinds more than these: | 9.000 ms (1.0x, 3 cmds) clears;"),
            ((& $stamp 20) + '  INFO xiaohu_native_pc::render::pipelines: PC renderer: ms=1111111111111111 ps=3333333333333333: a draw waited 120 ms for it (from disk); its thread was at work for 10 % of that'),
            ((& $stamp 30) + '  INFO xiaohu_native_pc::render::hooks: PC renderer: 300 frames, 8 s; 1 contexts, 0 panics; 0 of 300 frames did not count, as the card was not through with older lists'),
            ((& $stamp 30) + '  INFO xiaohu_native_pc::render::hooks: PC renderer: pipelines: 90210 objects of the engine''s (0 not understood), 4100 made in 5000 ms of threads (longest 120 ms), 4000 of them from disk in 900 ms, 0 gone again; 2 times a draw stood before one that was not there yet'),
            ((& $stamp 40) + '  INFO xiaohu_native::host: title present intervals: frame_us=[' + (((1..149 | ForEach-Object { 20000 }) + 150000) -join ', ') + ']'),
            ((& $stamp 41) + '  INFO xiaohu_native_pc::render::pipelines: PC renderer: ms=1111111111111111 ps=4444444444444444: a draw wanted it, which took 35 ms for it (compiled); its thread was at work for 80 % of that'),
            ((& $stamp 40) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: the card's time per frame over 150 frames (0 lists had no clock): the graphics queue worked 17.00 ms of 18.00 in 43.0 lists, 9.30 ms of it in 1600 kinds more than these: | 0.820 ms (1.0x, 4 cmds) cs=34fb51b8a0312e82 | 0.600 ms (43.0x, 43 cmds) back to the layouts between lists | 0.500 ms (23.0x, 23 cmds) clears | 0.300 ms (2.0x, 9 cmds) draws  to [tex4:Target tex7:Depth]; the compute queue worked 0.00 ms of 0.00 in 0 lists, 0.00 ms of it in 0 kinds more than these:;"),
            ((& $stamp 40) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: what the card's time per frame went to: on the graphics queue | light around 4.00 ms (CS_FinalGather_0 3.00, 2 more) | upscaler 0.80 ms (FSR 0.80);"),
            ((& $stamp 45) + '  INFO xiaohu_native::host: title present intervals: frame_us=[' + (((1..150 | ForEach-Object { 20000 }) + 40000, 60000, 60000) -join ', ') + ']'),
            ((& $stamp 45) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: the card's time per frame over 153 frames (0 lists had no clock): the graphics queue worked 19.00 ms of 20.00 in 45.0 lists, 9.30 ms of it in 1600 kinds more than these: | 0.400 ms (43.0x, 43 cmds) back to the layouts between lists | 0.700 ms (23.0x, 23 cmds) clears; the compute queue worked 2.00 ms of 3.00 in 4 lists, 0.00 ms of it in 0 kinds more than these:;"),
            ((& $stamp 45) + "  INFO xiaohu_native_pc::render::hooks: PC renderer: what the card's time per frame went to: on the graphics queue | light around 6.00 ms (CS_FinalGather_0 5.00) | upscaler 0.80 ms (FSR 0.80); on the compute queue | light around 2.00 ms (x 2.00);"),
            ((& $stamp 46) + '  WARN xiaohu_native_pc::test_drive: test drive: END, its time is over: moved along the road, 2100 m in 200 s (12 m/s), 3 targets, put back 0 times, waited for the ground 0 times'),
            ((& $stamp 46) + '  WARN xiaohu_native_pc::test_drive: test drive: ROUTE -778.9/-192.2/2.0+-800.0/-192.0/2.0+-900.5/-190.1/2.1'),
            ((& $stamp 50) + '  INFO xiaohu_native::host: ' + (& $frames 2 500000))
        )
        $path = Join-Path $dir 'native-1-2-game.log'
        Write-Utf8 $path ($log -join "`n")
        # (Few marks were seen at second 36: the list written at second 40 still has frames from before, the one at second 45 has none.)
        $m = Parse-RunMetrics $path 85 $t0.AddSeconds(36) @('PC_POST_REST') 'the engine: post_rest: on'
        & $is ($m.ReadySeen -and $m.EndSeen) 'the drive''s beginning and end are seen'
        & $is ($m.Frames -eq 153) "frames before few marks and behind the drive's end are not counted (153: $($m.Frames))"
        & $is ([Math]::Abs($m.AvgMs - 20.65) -lt 0.011 -and $m.AvgFps -eq 48.4) "the mean is that of the counted frames (20.65 ms: $($m.AvgMs))"
        & $is ($m.Over33Count -eq 3 -and $m.Over50Count -eq 2 -and $m.Over100Count -eq 0 -and $m.MaxMs -eq 60.0) 'long frames of the counted part are counted'
        & $is ($m.DriveFrames -eq 343 -and $m.DriveOver33 -eq 4 -and $m.DriveOver50 -eq 3 -and $m.DriveOver100 -eq 1 -and $m.DriveMaxMs -eq 150.0) "long frames of the whole drive, from READY to END, are counted over 33, 50 and 100 ms ($($m.DriveFrames): $($m.DriveOver33)/$($m.DriveOver50)/$($m.DriveOver100))"
        & $is ($m.WaitedCount -eq 2 -and $m.WaitedMs -eq 155 -and $m.WaitedLongestMs -eq 120 -and $m.WaitedFromDisk -eq 1 -and $m.WaitedCompiled -eq 1) "pipelines a draw stood for are counted on the drive alone ($($m.WaitedCount), $($m.WaitedMs) ms)"
        & $is ($m.PipelinesLine -like 'PC renderer: pipelines: 90210 objects*') 'the log''s last line about pipelines is kept'
        & $is (-not $m.CrashLine) "a line with '0 panics' in it is no crash ($($m.CrashLine))"
        & $is ($m.P99Ms -eq 40.0 -and $m.Low1PctFps -eq 25.0) "the slowest hundredth begins at 40 ms ($($m.P99Ms))"
        & $is ($m.GfxBusyMs -eq 19.0 -and $m.CmpBusyMs -eq 2.0 -and $m.ListsPerFrame -eq 45.0) 'the card''s time is that of the counted lines'
        & $is ($m.Kinds['clears'] -eq 0.7 -and $m.Kinds['back to the layouts between lists'] -eq 0.4 -and $m.Kinds.Count -eq 2) 'clears and layouts are read by kind, draws and programs are not'
        & $is ($m.PassBreakdown['light around'] -eq 8.0 -and $m.PassBreakdown['upscaler'] -eq 0.8) 'what the time went to is read, both queues together'
        & $is ($m.WayMetres -eq 2100 -and $m.WayPoints -eq 3 -and $m.WayMark.Length -eq 8) 'the way is known by its length and a mark'
        & $is ($m.InForce) 'the log''s word that the switch is in force is found'
        & $is (@($m.Said | Where-Object { $_ -match 'amd-sdk|Users' }).Count -eq 0 -and @($m.Said | Where-Object { $_ -eq 'FSR: ready (versions: 4.0.2, 3.1.5; of frame generation: 3.1.5)' }).Count -eq 1) 'FSR''s line is kept without its folder'
        & $is (@($m.Said | Where-Object { $_ -match 'game''s files' }).Count -eq 0) 'lines nobody asked for are not kept'
        $m2 = Parse-RunMetrics $path 0.3 $null @() 'the engine: sky_rest: on' @{ 'sky-rest' = 'the engine: sky_rest: off'; 'discards' = 'the engine: discards: off' }
        & $is ($m2.Frames -eq 303 -and -not $m2.InForce) "without the record's word, frames count from so many seconds behind READY (303: $($m2.Frames))"
        & $is (@($m2.OffSeen).Count -eq 1 -and $m2.OffSeen[0] -eq 'sky-rest') 'a run of Native as it is says which switches the log names as off'
        $other = Join-Path $dir 'native-3-4-game.log'
        Write-Utf8 $other (($log -join "`n") -replace '-900\.5/', '-901.5/')
        $m3 = Parse-RunMetrics $other 20
        & $is ($m3.WayMark -ne $m.WayMark -and -not (Test-KitSameWay $m3.Way $m.Way)) 'another way has another mark, and is not the same'
        & $is ((Test-KitSameWay '1/2/3+4/5/6+7/8/9' '1/2/3+4/5/6') -and (Test-KitSameWay '1/2/3' '1/2/3') -and -not (Test-KitSameWay '1/2/3+4/5/6' '1/2/3+4/5/66') -and -not (Test-KitSameWay '' '')) 'a drive that got a point further went the same way'

        # 3. Cleaning. (The names are made up, and put among this PC's own for the test.)
        $ctx = New-KitPrivacyContext @('D:\Games\' + $who)
        $ctx.Names = @($ctx.Names) + @($who, 'Mallory', 'MALLORY-PC')
        $ctx.Look = New-Object regex(($ctx.Look.ToString() + '|Mallory'), [Text.RegularExpressions.RegexOptions]'IgnoreCase, CultureInvariant')
        $dirty = @(
            'the player''s: C:\Users\mallory\AppData\Local\victory\data-native\7952987A',
            'the game''s files: D:\Games\Mallory Q. Tester\game; what can be made again: E:\cache',
            'a share: \\MALLORY-PC\games\x and a mail: mallory.tester@example.org',
            'adapter 00:1A:2B:3C:4D:5E of DESKTOP-AB12CD3, key ABCDE-12345-FGHIJ-67890-KLMNO',
            'saved by Mallory at /home/mallory/xiaohu'
        )
        $cleaned = @($dirty | ForEach-Object { Protect-KitLine $_ $ctx })
        & $is (@($cleaned | Where-Object { $_ -match '(?i)mallory|[A-Z]:\\(?!<)|example\.org|1A:2B|AB12CD3|ABCDE-' }).Count -eq 0) 'names, folders, a mail address, a MAC address and a key are taken out of lines'
        & $is (@($cleaned | Where-Object { -not (Test-KitLineClean $_ $ctx) }).Count -eq 0) 'what is cleaned passes the last look'
        & $is (-not (Test-KitLineClean 'left in C:\Somewhere\else' $ctx) -and -not (Test-KitLineClean 'seen by mallory today' $ctx) -and -not (Test-KitLineClean 'x \\server\share' $ctx) -and -not (Test-KitLineClean 'a@b.cd' $ctx)) 'the last look finds a path, a name, a share and a mail address'
        & $is ((Test-KitLineClean 'near           OK            yes         48.4   20.65 | 0.600 ms (43.0x) back to the layouts between lists; tex4:Target cs=34fb51b8a0312e82' $ctx)) 'the last look leaves numbers and the log''s own words'

        # 4. The report, from one base run, one switch and one that was left out; with a line that must not come through.
        $sys = [pscustomobject]@{
            PrimaryGpu = [pscustomobject]@{ Name = 'AMD Radeon RX 6950 XT'; Family = 'RX 6000 (RDNA2)'; DeviceId = 'VEN_1002&DEV_73A5'; VramMB = 16384; DriverVersion = '32.0.21045.35002'; AdrenalinVersion = '26.12.1'; DriverDate = '12-1-2026'; BarMB = 16384; ReBAR = 'ON'; Width = 1920; Height = 1080; RefreshHz = 144 }
            AllGpus = @([pscustomobject]@{ Name = 'Meta Virtual Monitor' }, [pscustomobject]@{ Name = 'AMD Radeon(TM) Graphics' }); CpuName = 'AMD Ryzen 7 5800X'; CpuCores = 8; CpuThreads = 16; OsName = 'Microsoft Windows 11 Pro'; OsBuild = '26100'; RamTotalMB = 32768; RamFreeMB = 20000
        }
        $made = {
            param($id, $status, $says, $metrics, $long = $false, $offAsked = @())
            $r = [pscustomobject]@{ GroupId = $id; Title = 'a test'; Switches = @{}; Status = $status; Note = 'Went to its end.'; AfterLoss = $false; DurationS = 1.0; ReadyAfterS = 95; Long = $long; OffAsked = $offAsked; RunDir = $dir; LogFile = $path; DataDir = ''; TdrCount = 0; Says = $says; Section = @(); Metrics = $metrics }
            $r.Section = New-RunSection $r $ctx
            $r
        }
        $lost = Parse-RunMetrics $path 20
        $lost.Tail = @('2027-01-01T10:00:50Z ERROR x: host GPU device removed 0x887A0006 while C:\Users\mallory\AppData was open', 'the last pass: cs=0926a680fc26dcba')
        $all = @((& $made 'base-first' 'OK' '' $m2 $false @('sky-rest', 'discards')), (& $made 'post-rest' 'OK' 'x' $m), (& $made 'near' 'LOST_CARD' 'y' $lost), (New-LeftOutRun 'near-written' 'a test' @{} 'left out: near did not come through'), (& $made 'relatives' 'OK' 'z' $m $true))
        $all[3].Section = New-RunSection $all[3] $ctx
        # (One that the cleaning puts right, and one in a form it does not know: that one the last look must find.)
        $all[1].Section = @($all[1].Section) + @('  log: something that slipped through, in D:\Games\secret\place', '  log: copied to backup\\MALLORYNAS\secret')
        $rep = Write-KitReport $sys '4.2.4' $all '' $ctx $dir
        $text = [IO.File]::ReadAllText($rep.Path)
        & $is ($rep.LeftOut -eq 1 -and $text -match 'Lines left out at the last look: 1\.') 'a line with a folder in it is left out of the report, and counted'
        & $is ($text -notmatch '(?i)mallory|[A-Z]:\\(?!<)|secret') 'the report has no name and no folder in it'
        & $is ($text -match '(?m)^post-rest\s+OK\s+yes\s+48\.4\s+20\.65\s+25\.0\s+40\.00\s+4\s+3\s+1\s+150\.0\s+19\.00\s+2\.00\s+45\.0\s+95\s+same' -and $text -match '(?m)^near\s+LOST_CARD') 'the table has each run with its numbers, its long frames over 33, 50 and 100 ms and how long its start took'
        & $is ($text -match '(?m)^relatives\s+OK\s+yes.*long frames 4/3/1, the base runs 4/3/1' -and $text -match 'Their long frames over 33/50/100 ms: 4/3/1\.') 'a switch that counts by long frames is held against the base runs'' long frames'
        & $is ($text -match 'long frames, the whole drive \(343 frames in [\d.]+ s\): 4 over 33 ms, 3 over 50 ms, 1 over 100 ms; the longest 150 ms' -and $text -match 'pipelines a draw stood for on the drive: 2 \(1 from disk, 1 compiled\), 155 ms in all, the longest 120 ms' -and $text -match 'log: PC renderer: pipelines: 90210 objects') 'each run says its long frames and the pipelines a draw stood for'
        & $is ($text -match 'off, as the log says: sky-rest; the log does NOT name: discards') 'the base run says which switches the log names as off'
        & $is ($text -match '(?m)^Other cards:\s+AMD Radeon\(TM\) Graphics \(and 1 that is no card by its name\)' -and $text -notmatch 'Meta') 'of other adapters only real cards are named'
        & $is ($text -notmatch '(?m)^\s+crash:') 'no run has a crash line that is none'
        & $is ($text -match 'end of log: .*0x887A0006' -and $text -match 'cs=0926a680fc26dcba') 'a run that lost the card has the end of its log'
        & $is ($text -match '(?m)^near-written\s+LEFT_OUT' -and $text -match 'near did not come through') 'a run that was left out says why'
        & $is ($text -match '(?m)^post-rest,OK,1,153,3\.2,48\.4,20\.65,25,16\.7,40,60,3,2,0,343,[\d.]+,4,3,1,150,2,155,120,19,2,45,95,1,\w{8},2100,0\r?$') 'the table for a program is there, with all of it'
        & $is ($text -notmatch '[^\x00-\x7F]') 'the report is plain ASCII'
    } catch {
        $script:bad++
        Say ("  WRONG the test itself stopped: " + $_.Exception.Message + ' ' + $_.ScriptStackTrace) 'Red'
    } finally {
        try { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue } catch { }
    }
    Say ''
    if ($script:bad) { Say ("$($script:bad) of the kit's own checks went wrong.") 'Red'; return 1 }
    Say 'All of the kit''s own checks came out right.' 'Green'
    return 0
}

# ---- Main -------------------------------------------------------------------------------------------------------

if ($SelfTest) { exit (Invoke-KitSelfTest) }

$results = New-Object System.Collections.Generic.List[object]
$failedGroups = New-Object System.Collections.Generic.HashSet[string]
$script:losses = 0
$script:stopAll = $false
$script:ended = ''
$script:allDone = $false
$repoDir = ''
$gameRoot = ''
$nativeBinDir = ''
$victoryHome = ''
$playerNativeData = ''
$sys = $null
$ctx = $null
$xiaohuVer = 'unknown'

try {
    Say-Banner 'Xiaohu Native - Radeon Test Kit'
    Say 'Starts Native again and again on the same drive through the city, as it is and with one speed-up at a'
    Say 'time that is normally off, and writes one text file to your Desktop. About an hour.'
    Say ''
    Say 'PLEASE READ:' 'Yellow'
    Say '  - No Radeon has run some of these speed-ups yet. One of them may stop the graphics driver: the screen' 'Yellow'
    Say '    goes black for a moment and the driver restarts. Save your work in all other programs first.' 'Yellow'
    Say '  - After such a restart AMD Software can put your own tuning (overclock, undervolt, fan curve) back to' 'Yellow'
    Say '    its defaults. If you have one: export the profile in AMD Software > Performance > Tuning first.' 'Yellow'
    Say '  - Your saves and settings are only copied, never changed. Nothing is downloaded or sent.'

    # 1. The PC
    Say-Banner 'Step 1: Looking at the card, driver, Resizable BAR and free memory'
    $sys = Get-SystemInfo
    $gpu = $sys.PrimaryGpu
    if ($AnyCard) { $gpu = $sys.AllGpus | Sort-Object VramMB -Descending | Select-Object -First 1; $sys.PrimaryGpu = $gpu }
    if (-not $gpu) {
        Say 'Could not read any graphics card from Windows.' 'Red'
        exit 1
    }
    Say ("  Card:           " + $gpu.Name + " [" + $gpu.Family + "] (" + $gpu.VramMB + " MB VRAM)") 'White'
    Say ("  Driver:         " + $gpu.DriverVersion + $(if ($gpu.AdrenalinVersion) { " (Adrenalin " + $gpu.AdrenalinVersion + ")" } else { "" }))
    Say ("  Resizable BAR:  " + $gpu.ReBAR + " (largest BAR = " + $gpu.BarMB + " MB)") $(if ($gpu.ReBAR -eq 'ON') { 'Green' } else { 'Yellow' })
    Say ("  Free Memory:    " + $sys.RamFreeMB + " MB free RAM / " + $sys.RamTotalMB + " MB total (" + $sys.CommitFreeMB + " MB free commit)")
    Say ("  Disk Space:     " + $sys.TempFreeGB + " GB free on temp drive; " + $sys.DeskFreeGB + " GB free on Desktop drive")

    if (-not $AnyCard -and $gpu.Family -notmatch '^RX (6000|7000|9000)') {
        Say 'This kit is for a Radeon RX 6000, 7000 or 9000. There is none in this PC, so nothing is tested.' 'Red'
        exit 1
    }
    if ($sys.RamFreeMB -gt 0 -and $sys.RamFreeMB -lt 6144) {
        Say 'WARNING: Less than 6 GB of free RAM right now. Please close browsers and other programs before you go on.' 'Yellow'
    }
    if ($sys.TempFreeGB -lt 3.0 -or $sys.DeskFreeGB -lt 0.1) {
        Say 'Not enough free disk space (3 GB on the temp drive are needed, and a little on the Desktop drive).' 'Red'
        exit 1
    }

    # 2. Xiaohu, the game, the player's folders
    $repoDir = Find-XiaohuDir $XiaohuDir
    if (-not $repoDir -and -not $NonInteractive) {
        Write-Host ''
        $askedRepo = Read-Host 'Your Xiaohu folder (the one with Xiaohu-Launcher.cmd in it)'
        $repoDir = Find-XiaohuDir "$askedRepo".Trim().Trim('"')
    }
    if (-not $repoDir) {
        Say 'Could not find target\native\xiaohu-native.exe. Put RADEON-TEST.cmd into your Xiaohu folder (beside Xiaohu-Launcher.cmd) and try again.' 'Red'
        exit 1
    }
    $nativeExe = Join-Path $repoDir 'target\native\xiaohu-native.exe'
    $nativeBinDir = Join-Path $repoDir 'target\native'
    $xiaohuVer = Get-XiaohuVersionText $repoDir
    if (-not (Test-KitVersion $xiaohuVer)) {
        Say ("This kit needs Xiaohu 4.2.4 or newer: older ones do not have all of its switches. This folder has " + $xiaohuVer + ".") 'Red'
        exit 1
    }
    Initialize-ReportPrivacy $repoDir

    # The folders by the names the launcher goes by: its lines first, then this PC's environment.
    $classicLines = Join-Path $repoDir 'victory-settings.txt'
    $menu = Read-SimpleKeyValue $classicLines
    $named = {
        param([string[]]$Names)
        foreach ($n in $Names) { foreach ($s in "$($menu[$n])", "$([Environment]::GetEnvironmentVariable($n))") { $s = $s.Trim().Trim('"').Trim(); if ($s -and [IO.Path]::IsPathRooted($s)) { return $s } } }
        return ''
    }
    $usualHome = Join-Path $env:LOCALAPPDATA 'victory'
    foreach ($h in (& $named @('XIAOHU_HOME')), (& $named @('VICTORY_HOME')), $usualHome) {
        if ($h -and [IO.Directory]::Exists((Join-Path $h 'data-native'))) { $victoryHome = $h; break }
    }
    if (-not $victoryHome) { $victoryHome = $usualHome }
    $playerNativeData = & $named @('XIAOHU_NATIVE_DATA_DIR'); if (-not $playerNativeData) { $playerNativeData = Join-Path $victoryHome 'data-native' }
    $playerNativeCache = & $named @('XIAOHU_NATIVE_CACHE_DIR'); if (-not $playerNativeCache) { $playerNativeCache = Join-Path $victoryHome 'cache-native' }
    if (-not [IO.File]::Exists($classicLines)) {
        $classicLines = Join-Path $victoryHome 'victory-settings.txt'
        if (-not [IO.File]::Exists($classicLines)) { $classicLines = '' }
    }

    $gameRoot = Find-GameDir $GameDir $repoDir $playerNativeData
    if (-not $gameRoot -and -not $NonInteractive) {
        $askedGame = Read-Host 'Your game folder (the one with game_scarlett_master.exe in it)'
        $gameRoot = Find-GameDir "$askedGame".Trim().Trim('"') $repoDir $playerNativeData
    }
    if (-not $gameRoot) {
        Say 'Could not find game_scarlett_master.exe. Start Xiaohu-Launcher.cmd once to set the game folder.' 'Red'
        exit 1
    }
    $gameExe = Join-Path $gameRoot 'game_scarlett_master.exe'
    $fsrDir = Find-FsrDir $repoDir $victoryHome

    if (@(Get-NativeProcs).Count -gt 0 -or (Test-ClassicRuns $repoDir)) {
        Say 'The game is running, or Native still prepares something behind a closed game. Please close the game, wait a minute, and start RADEON-TEST.cmd again.' 'Yellow'
        Say 'Nothing was touched.'
        exit 1
    }
    if (-not [IO.Directory]::Exists((Join-Path $playerNativeCache 'pipelines'))) {
        Say 'Native has not been played on this PC yet. Please play it once from Xiaohu-Launcher.cmd, then start this kit again.' 'Yellow'
        exit 1
    }
    if (-not (Test-HasSave (Join-Path $playerNativeData '7952987A'))) {
        Say 'There is no save of the game in Native yet. Please play Native once until you can walk about freely in the city, save, and start this kit again.' 'Yellow'
        exit 1
    }
    if (-not $fsrDir) {
        Say 'AMD''s FSR files are not in your Xiaohu folder. Please start Native once from Xiaohu-Launcher.cmd (it fetches them), or run Get-AMD-FSR.cmd, then start this kit again.' 'Yellow'
        exit 1
    }

    Say ("  Xiaohu Version: " + $xiaohuVer)
    $ctx = New-KitPrivacyContext @($repoDir, $gameRoot, $victoryHome, $playerNativeData, $playerNativeCache)

    # 3. What will run, and the question before
    $plan = @(Get-KitPlan $gpu.Family $Only ([bool]$AnyCard) ([int64]$sys.RamTotalMB))
    $toRun = @($plan | Where-Object { -not $_.Skip })
    if ($toRun.Count -eq 0) {
        Say ('Nothing is left to run. The names are: ' + (@($Switches | ForEach-Object { $_.Id }) -join ', ')) 'Red'
        exit 1
    }
    $minutes = [int][Math]::Ceiling(((3 + $toRun.Count) * ($SceneSeconds + 100) - 140) / 60.0 / 5.0) * 5
    Say-Banner 'What will run'
    Say ("  One short run that is not counted, Native as it is, then one run each for these " + $toRun.Count + ", and Native as it is once more:")
    foreach ($s in $toRun) { Say ('    {0,-14} {1}' -f $s.Id, $s.Title) }
    foreach ($s in @($plan | Where-Object { $_.Skip -and $_.Skip -ne 'was not asked for' })) { Say ('    {0,-14} left out: it {1}' -f $s.Id, $s.Skip) 'Gray' }
    Say ("  Ray tracing is off in all of them. It takes about " + $minutes + " minutes, and you cannot use the PC meanwhile.")
    Say '  After a new graphics driver the first run can take much longer: Native prepares its shaders again.'
    if (-not $NonInteractive) {
        Write-Host ''
        Say 'Ready. Press Ctrl+C in this window at any time to stop (please do not close the window instead).' 'Green'
        $ans = Read-Host 'Press Enter to start, or type Q and Enter to cancel'
        if ("$ans".Trim() -match '^(?i:q|quit|n|no)$') {
            Say 'Cancelled. Nothing was changed.'
            exit 0
        }
    }

    # 4. The copy of saves and settings
    # (What an earlier kit left whose window was closed: folders of this very name with a date, and only now that no Native runs.)
    foreach ($old in [IO.Directory]::GetDirectories([IO.Path]::GetTempPath(), 'xrk-*')) {
        if ([IO.Path]::GetFileName($old) -match '^xrk-\d{8}-\d{6}$') { try { Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue } catch { } }
    }
    Ensure-Dir $workRoot
    $seedDir = Join-Path $workRoot 'data-seed'
    [void](Prepare-SeedData $seedDir $playerNativeData)
    $inputScript = Join-Path $workRoot 'menu-enter.txt'
    # (The scene asks for a script. The start screen itself is passed by SKIP_START; these only help, and are dropped once the world is drawn.)
    Write-Utf8 $inputScript ((@('# From the start screen into the game') + @(20, 40, 60, 90, 120 | ForEach-Object { "$($_)s press A menu" })) -join "`r`n")

    # What the Play page would say where the player has chosen nothing (Get-NativePlayLine): it lies under the player's own settings.
    $small = $gpu.VramMB -gt 0 -and $gpu.VramMB -lt 9700
    $size = if (-not $small -and $gpu.Height -ge 1440) { '2560x1440' } else { '1920x1080' }
    $playLine = "console=$(if ($small) { 'series-s' } else { 'series-x' });resolution=$size;upscaler_mode=balanced;upscaler=fsr;frame_generation=off;ray_tracing=off"

    $commonArgs = @{
        NativeExe       = $nativeExe
        NativeBinDir    = $nativeBinDir
        GameExe         = $gameExe
        GameRoot        = $gameRoot
        HomeDir         = $victoryHome
        CacheDir        = $playerNativeCache
        FsrDir          = $fsrDir
        Lists           = (Get-ListFolders $repoDir $victoryHome)
        ClassicLines    = $classicLines
        PlayLine        = $playLine
        CardName        = $gpu.Name
        NamesCard       = (@($sys.AllGpus).Count -gt 1)
        SeedDataDir     = $seedDir
        InputScriptPath = $inputScript
    }

    # One run. A switch that failed is not tried again; after a second lost card nothing is.
    $runOne = {
        param([string]$Id, [string]$Title, [hashtable]$EnvTable, [string]$Says = '', [int]$For = $SceneSeconds, [int]$SkipFirst = $SkipSeconds, [bool]$Long = $false, [int]$LoadSeconds = 480, [hashtable]$OffWords = @{})
        if ($script:stopAll -or $failedGroups.Contains($Id)) { return $null }
        # (Native goes on compiling behind a closed game now and then: it gets a moment. What the player has started is not ended.)
        $until = (Get-Date).AddSeconds(20)
        while (@(Get-NativeProcs).Count -gt 0 -and (Get-Date) -lt $until) { Start-Sleep -Seconds 1 }
        if (@(Get-NativeProcs).Count -gt 0 -or (Test-ClassicRuns $repoDir)) {
            Say 'The game was started by somebody else. The test ends here and leaves it alone.' 'Yellow'
            $script:stopAll = $true
            $script:ended = 'the game was started by somebody else'
            return $null
        }
        $hadLoss = $script:losses -gt 0
        $names = @($EnvTable.Keys | ForEach-Object { $_ -replace '^XIAOHU_NATIVE_', '' })
        $r = Invoke-NativeGroupRun @commonArgs -GroupId $Id -GroupTitle $Title -GroupEnv $EnvTable -RunDir (Join-Path $workRoot ("runs\" + ($results.Count + 1))) -ForSeconds $For -Skip $SkipFirst -Says $Says -Names $names -OffWords $OffWords -Long $Long -LoadSeconds $LoadSeconds
        $r.AfterLoss = $hadLoss
        # (What the report has of this run is taken now, so that its copy of the saves can go.)
        try { $r.Section = New-RunSection $r $ctx } catch { $r.Section = @("--- $Id", '  (what this run said could not be read: ' + (Protect-KitLine $_.Exception.Message $ctx) + ')') }
        try { Remove-Item -LiteralPath $r.RunDir -Recurse -Force -ErrorAction SilentlyContinue } catch { }
        $results.Add($r)
        if ($r.Status -eq 'OK') {
            Say ("    [OK] " + $Id + ": avg " + $r.Metrics.AvgFps + " fps (" + $r.Metrics.AvgMs + " ms), 1% low " + $r.Metrics.Low1PctFps + " fps, card " + $r.Metrics.GfxBusyMs + " ms; long frames of the drive over 33/50/100 ms: " + $r.Metrics.DriveOver33 + "/" + $r.Metrics.DriveOver50 + "/" + $r.Metrics.DriveOver100) 'Green'
            if ($Says -and -not $r.Metrics.InForce) { Say '         (The log does not say that the switch was in force: the report says so too.)' 'Yellow' }
            return $r
        }
        [void]$failedGroups.Add($Id)
        Say ("    [" + $r.Status + "] " + $Id + ": " + $r.Note + " It is written down and not tried again.") 'Yellow'
        if ($r.Status -eq 'LOST_CARD') {
            $script:losses++
            if (-not (Wait-DriverBack $gpu.Name)) {
                Say '    Windows does not say that the card works again. The test ends here. Please restart the PC before you play.' 'Red'
                $script:stopAll = $true
                $script:ended = 'after a lost card Windows did not say that the card works again'
            } elseif ($script:losses -ge 2) {
                Say '    The card was lost twice. The test ends here: that is enough for us to know. Please restart the PC before you play.' 'Yellow'
                $script:stopAll = $true
                $script:ended = 'the card was lost twice'
            }
        } else {
            Start-Sleep -Seconds 10
        }
        return $r
    }

    # 5. The runs: as it is, then one switch at a time, then as it is once more.
    Say-Banner 'Step 2: The runs'
    Say '  First one short run that is not counted, so that everything is loaded once.' 'Gray'
    $first = & $runOne 'warm-up' 'not counted' @{} '' 60 0
    $baseFirst = $null
    if ($first -and $first.Status -eq 'OK') { $baseFirst = & $runOne 'base-first' 'Native as it is' @{} '' $SceneSeconds $SkipSeconds $false 480 (Get-KitOffWords) }
    if (-not $baseFirst -or $baseFirst.Status -ne 'OK') {
        Say 'Native as it is did not come through. No speed-up is tried; what the log says is in the report.' 'Yellow'
        if (-not $script:ended) { $script:ended = 'Native as it is did not come through, so no switch was tried' }
    } else {
        $n = 0
        foreach ($s in $plan) {
            $envTable = Get-KitEnv $s
            if ($s.Skip) { $results.Add((New-LeftOutRun $s.Id $s.Title $envTable ('left out: it ' + $s.Skip))); continue }
            $before = if ($s.After) { @($results | Where-Object { $_.GroupId -eq $s.After }) | Select-Object -Last 1 } else { $null }
            if ($s.After -and (-not $before -or $before.Status -ne 'OK')) {
                $results.Add((New-LeftOutRun $s.Id $s.Title $envTable ("left out: it has the switch of '" + $s.After + "' in it, and that did not come through")))
                continue
            }
            if ($script:stopAll) { $results.Add((New-LeftOutRun $s.Id $s.Title $envTable 'left out: the test had ended before')); continue }
            $n++
            Say ("  " + $n + " of " + $toRun.Count + ". If the picture looks wrong in this run, write down its name. Look at: " + $s.Watch + ".") 'Gray'
            $null = & $runOne $s.Id $s.Title $envTable $s.Says $SceneSeconds $SkipSeconds ([bool]$s.Long) $(if ($s.LoadSeconds) { [int]$s.LoadSeconds } else { 480 })
        }
        # How much the PC itself has changed meanwhile (heat, other programs).
        $null = & $runOne 'base-last' 'Native as it is, once more' @{} '' $SceneSeconds $SkipSeconds $false 480 (Get-KitOffWords)
        $script:allDone = -not $script:stopAll
    }
} catch {
    Say ("Something went wrong in the kit itself: " + $_.Exception.Message) 'Red'
    if (-not $script:ended) { $script:ended = 'the kit itself went wrong' }
} finally {
    # (Ends a run of ours that still goes on, and nothing else.)
    Stop-KitRun $nativeBinDir
    if ($results.Count -gt 0 -and $sys -and $ctx) {
        try {
            Say-Banner 'Step 3: Writing the report'
            foreach ($r in $results) { if (@($r.Section).Count -eq 0) { $r.Section = New-RunSection $r $ctx } }
            if (-not $script:allDone -and -not $script:ended) { $script:ended = 'the kit was stopped before all runs were through' }
            $rep = Write-KitReport $sys $xiaohuVer $results.ToArray() $script:ended $ctx $desktopDir
            $kb = [Math]::Round((New-Object IO.FileInfo($rep.Path)).Length / 1KB)
            Say ''
            Say 'All done. Thank you for testing Xiaohu Native on a Radeon!' 'Green'
            Say ("  The report: " + $rep.Path + " (" + $kb + " KB)") 'White'
            Say 'Your settings and saves were not changed. The report is one text file of numbers and lines of the logs, without'
            Say 'names and folders. Please open it and look through it, then send it where you got this kit, with a line about'
            Say 'what you saw: in which run the picture looked wrong, if it did in any.'
            if ($script:losses -gt 0) {
                Say 'The graphics driver was restarted during the test: please restart the PC, and look whether AMD Software still has your tuning.' 'Yellow'
            }
        } catch {
            Say ("Could not write the report to your Desktop: " + $_.Exception.Message) 'Yellow'
        }
    }
    if ([IO.Directory]::Exists($workRoot)) {
        # (The copies of the saves go in any case.)
        try { Remove-Item -LiteralPath $workRoot -Recurse -Force -ErrorAction SilentlyContinue } catch { }
    }
}
exit 0
