# Test of the launcher's card "Graphics memory" (scripts\graphics-memory.ps1): what is read, what may be closed, and that
# nothing else ever is. No window is shown. The only programs asked to close or ended are small ones this test makes and
# starts itself, hidden; they end by themselves after a minute too.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\graphics-memory.ps1 [-Work <folder>]      (pwsh too)
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Work) { $Work = $env:TEMP }
$root = Join-Path $Work ("graphics-memory-test-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$fails = 0; $count = 0
function Check([bool]$ok, [string]$what) { $script:count++; if ($ok) { Write-Host "ok   $what" } else { Write-Host "FAIL $what"; $script:fails++ } }
$started = New-Object System.Collections.ArrayList
. (Join-Path $scripts 'launch-checks.ps1')
. (Join-Path $scripts 'graphics-memory.ps1')

try {
    $null = [IO.Directory]::CreateDirectory($root)
    $text = [IO.File]::ReadAllText((Join-Path $scripts 'graphics-memory.ps1'))
    $errors = $null; $null = [Management.Automation.Language.Parser]::ParseInput($text, [ref]$null, [ref]$errors)
    Check ($errors.Count -eq 0 -and $text -notmatch '[^\x00-\x7F]') 'the script parses and is ASCII only'
    Check ($text -notmatch 'WriteAll|AppendAll|Add-Content|Set-Content|Out-File|Write-Host|WebRequest|WebClient|HttpClient|HKCU|HKLM|Set-ItemProperty|Stop-Process|taskkill') 'it writes no file, sends nothing and ends nothing by name'
    Check (Initialize-Vram) 'the part that asks Windows compiles'

    # ---- Reading, with made-up counters ----
    $me = [Diagnostics.Process]::GetCurrentProcess()
    $own = '0x00000000_0x0000aaaa'; $chip = '0x00000000_0x0000bbbb'; $screen = '0x00000000_0x0000cccc'
    $line = { param([string]$Key, [double]$MB) [pscustomobject]@{ Key = $Key; Value = $MB } }
    $proc = { param([int]$Id, [string]$Name, [string]$Path = "C:\Apps\$Name\$Name.exe", [hashtable]$More = @{})
        $p = @{ Id = $Id; Parent = 1; Session = $me.SessionId; Name = $Name; Path = $Path; Start = [long](1000 + $Id); MayEnd = $true }
        foreach ($k in $More.Keys) { $p[$k] = $More[$k] }
        [pscustomobject]$p }
    $cards = { , @([pscustomobject]@{ Name = 'Integrated Graphics'; Luid = $chip; MB = 512.0 }, [pscustomobject]@{ Name = 'Test Card 8 GB'; Luid = $screen; MB = 8151.0 }, [pscustomobject]@{ Name = 'Test Card 8 GB'; Luid = $own; MB = 8151.0 }) }
    $script:lines = @{
        '\GPU Adapter Memory(*)\Dedicated Usage' = @((& $line "luid_$($own.ToUpper().Replace('0X','0x'))_phys_0" 2000), (& $line "luid_${chip}_phys_0" 300))
        '\GPU Process Memory(*)\Dedicated Usage' = @(
            (& $line "pid_11_luid_${own}_phys_0" 300), (& $line "pid_12_luid_${own}_phys_0" 100), (& $line "pid_12_luid_${chip}_phys_0" 250), (& $line "pid_13_luid_${own}_phys_0" 70000)
            (& $line "pid_14_luid_${own}_phys_0" 9), (& $line "pid_15_luid_${chip}_phys_0" 200), (& $line "pid_99_luid_${own}_phys_0" 500), (& $line "pid_16_luid_${own}_phys_0" 700), (& $line 'nonsense' 5))
        '\GPU Process Memory(*)\Total Committed' = @((& $line "pid_11_luid_${own}_phys_0" 310), (& $line "pid_12_luid_${own}_phys_0" 120), (& $line "pid_13_luid_${own}_phys_0" 60), (& $line "pid_16_luid_${own}_phys_0" 900))
    }
    $counter = { param($p) , $script:lines[$p] }
    $some = @((& $proc 11 'paint'), (& $proc 12 'chrome'), (& $proc 21 'chrome'), (& $proc 13 'player'), (& $proc 14 'tiny'), (& $proc 15 'elsewhere'), (& $proc 16 'dwm' 'C:\Windows\System32\dwm.exe'))
    $processes = { param($s) , $some }
    $windows = { , @([pscustomobject]@{ Id = 21; Handle = [IntPtr]1 }, [pscustomobject]@{ Id = 21; Handle = [IntPtr]2 }, [pscustomobject]@{ Id = 11; Handle = [IntPtr]3 }) }
    $facts = Get-Command Get-VramFileFacts
    function Get-VramFileFacts([string]$Path) { @{ Title = "The $([IO.Path]::GetFileNameWithoutExtension($Path))"; Company = 'Maker' } }
    $place = @{ Card = 'Test Card 8 GB'; Windows = 'C:\Windows'; Repo = 'C:\Launcher'; Game = 'D:\Game' }
    $r = Read-Vram $place $counter $cards $processes $windows
    $got = ($r.Rows | ForEach-Object { "$($_.Key) $([int]$_.MB) $($_.Class) $($_.Windows) $($_.Processes.Count)" }) -join '; '
    Check ($r.State -eq 'ok' -and $r.UsedMB -eq 2000 -and $r.TotalMB -eq 8151) "two cards: only the game's is counted ($([int]$r.UsedMB) of $([int]$r.TotalMB) MB)"
    Check ($got -eq 'paint/Maker 300  1 1; chrome/Maker 100 browser 2 2; player/Maker 60  0 1') "largest first, a program is all its processes, one that has ended is no row, shared pictures are not counted twice ($got)"
    Check ([int]$r.RestMB -eq 1540) "the rest is what is in use less the rows ($([int]$r.RestMB) MB)"
    $empty = Read-Vram $place $counter $cards { param($s) , @() } $windows
    Check ($empty.State -eq 'ok' -and $empty.Rows.Count -eq 0) 'every process has ended in the meantime: no rows, no error'
    $states = foreach ($c in @(
            @('no counters at all', { param($p) $null }, $cards, $place), @('no counter per process', { param($p) if ($p -like '*Adapter*') { , $script:lines[$p] } }, $cards, $place)
            @('a counter with nothing in it', { param($p) , @() }, $cards, $place), @('no card', $counter, { , @() }, $place), @('a card of another name', $counter, $cards, @{ Card = 'Other'; Windows = 'C:\Windows' })
            @('Windows says no', { param($p) throw 'no' }, $cards, $place), @('graphics in the processor', $counter, $cards, @{ Card = 'Integrated  Graphics'; Windows = 'C:\Windows' }))) { (Read-Vram $c[3] $c[1] $c[2] $processes $windows).State }
    Check (($states -join ' ') -eq 'unread unread unread unread unread unread shared') "what cannot be read is said, never an error ($($states -join ' '))"
    $noMost = { param($p) if ($p -notlike '*Committed') { , $script:lines[$p] } }
    Check (([int](Read-Vram $place $noMost $cards $processes $windows).Rows[0].MB) -eq 2000) 'and no program holds more than is in use'
    Check ($null -eq [XiaohuVram]::Counter('\No Such Object(*)\Nothing')) 'a counter this Windows does not have is told apart from an empty one'

    # ---- What is never offered ----
    $never = @(
        @('dwm', 'C:\Windows\System32\dwm.exe'), @('explorer', 'C:\Windows\explorer.exe'), @('SystemSettings', 'C:\Windows\ImmersiveControlPanel\SystemSettings.exe'), @('anything', 'c:\windows\sub\anything.exe'), @('hidden', '')
        @('Widgets', 'C:\Program Files\WindowsApps\MicrosoftWindows.Client.WebExperience_1\Dashboard\Widgets.exe'), @('XboxPcApp', 'C:\Program Files\WindowsApps\Microsoft.GamingApp_1\XboxPcApp.exe'), @('WindowsTerminal', 'C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1\WindowsTerminal.exe')
        @('MsMpEng', 'C:\ProgramData\Microsoft\Windows Defender\MsMpEng.exe'), @('guard', 'C:\Program Files\G\guard.exe', 'Kaspersky Lab'), @('AvastUI', 'C:\Program Files\A\AvastUI.exe', 'Gen Digital Inc.')
        @('nvcontainer', 'C:\Program Files\NVIDIA Corporation\nvcontainer.exe'), @('RadeonSoftware', 'C:\Program Files\AMD\RadeonSoftware.exe'), @('Steam', 'D:\Steam\Steam.exe'), @('steamwebhelper', 'D:\Steam\steamwebhelper.exe'), @('EpicGamesLauncher', 'C:\E\EpicGamesLauncher.exe')
        @('powershell', 'C:\P\powershell.exe'), @('pwsh', 'C:\P\pwsh.exe'), @('victory', 'E:\other copy\victory.exe'), @('helper', 'C:\Launcher\tools\helper.exe'), @('extra', 'D:\Game\extra.exe'), @('vgtray', 'C:\Program Files\R\vgtray.exe')
        @('nvda', 'C:\Program Files\NVDA\nvda.exe'), @('FanControl', 'C:\F\FanControl.exe'), @('RazerAppEngine', 'C:\R\RazerAppEngine.exe'), @('msedgewebview2', 'C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe'))
    $wrong = @($never | Where-Object { (Get-VramClass $_[0] $_[1] "$($_[2])" $place) -ne 'stays' } | ForEach-Object { $_[0] })
    Check ($wrong.Count -eq 0) "$($never.Count) programs that are never offered$(if ($wrong) { ": wrong $($wrong -join ', ')" })"
    $offered = @(@('obs64', 'record'), @('Discord', 'voice'), @('NVIDIA Overlay', 'overlay'), @('chrome', 'browser'), @('msedge', 'browser'), @('Spotify', ''), @('notes', ''))
    $wrong = @($offered | Where-Object { (Get-VramClass $_[0] "C:\Program Files\X\$($_[0]).exe" 'Maker' $place) -cne $_[1] } | ForEach-Object { $_[0] })
    Check ($wrong.Count -eq 0) "recording, voice chat, overlay and browser come with their word of warning$(if ($wrong) { ": wrong $($wrong -join ', ')" })"
    Check ((Get-VramClass 'gamer' 'D:\Game 2\gamer.exe' '' $place) -eq '' -and (Get-VramClass 'w' 'C:\Windows Tools\w.exe' '' $place) -eq '') 'a folder that only begins like one of those is another folder'
    $use = @{}; foreach ($i in 31..37) { $use[$i] = 50.0 }
    $line2 = @((& $proc 31 'parent'), (& $proc 32 'child' 'C:\Apps\c.exe' @{ Parent = 31 }), (& $proc 33 'elevated' 'C:\Apps\e.exe' @{ MayEnd = $false }), (& $proc 34 'theirs' 'C:\Apps\t.exe' @{ Session = 77 })
        (& $proc 35 'late' 'C:\Apps\l.exe' @{ Start = 9999 }), (& $proc 36 'mixed'), (& $proc 37 'mixed' 'C:\Apps\mixed\mixed.exe' @{ MayEnd = $false }), (& $proc 38 'free'))
    $use[38] = 50.0
    $rows = @(Group-VramPrograms $use $line2 @() $place 32 $me.SessionId)
    Check (($rows.Key -join ',') -eq 'free/Maker,late/Maker') "the launcher, what started it, elevated programs and other sessions stay ($($rows.Key -join ','))"
    $line2[0].Parent = 35
    Check ((@(Group-VramPrograms $use $line2 @() $place 32 $me.SessionId).Key -join ',') -eq 'free/Maker,late/Maker') 'a parent that is younger than its child is another program under a used id'
    Set-Item function:Get-VramFileFacts $facts.ScriptBlock

    # ---- What the player ticked ----
    $ini = @{ mode = '3' }
    Check (@(Get-VramTicks $ini).Count -eq 0 -and -not (Get-VramEach $ini)) 'nothing is ticked and nothing happens each time, until the player says so'
    Set-VramTick $ini 'chrome/Google LLC' $true; Set-VramTick $ini 'notes/' $true; Set-VramTick $ini 'chrome/Google LLC' $true
    Check ($ini[$VramCloseIniKey] -eq 'notes/|chrome/Google LLC') "two ticks are remembered once each ($($ini[$VramCloseIniKey]))"
    # Through launcher.ini, with the launcher's own way of reading and writing it.
    $gui = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts 'launcher-gui.ps1'), [ref]$null, [ref]$null)
    foreach ($f in 'Read-LauncherIni', 'Write-LauncherIni', 'Write-AtomicUtf8File') { . ([scriptblock]::Create($gui.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $f }, $true).Extent.Text)) }
    $IniName = 'launcher.ini'; $script:ReadOnlyMode = $false
    Set-VramTick $ini "caf$([char]0xE9) d=/M" $true
    Write-LauncherIni $root $ini; $back = Read-LauncherIni $root
    Check ((@(Get-VramTicks $back) -join '|') -ceq (@(Get-VramTicks $ini) -join '|') -and $back['mode'] -eq '3') 'and come back out of launcher.ini, beside the other choices'
    Set-VramTick $ini 'notes/' $false; Set-VramTick $ini "caf$([char]0xE9) d=/M" $false; Set-VramTick $ini 'chrome/Google LLC' $false
    Check (-not $ini.ContainsKey($VramCloseIniKey) -and $ini['mode'] -eq '3') 'a tick taken out is forgotten'

    # ---- Before Play ----
    $script:looked = 0; $script:closed = @()
    $read = { param($p) $script:looked++; @{ Rows = @(@{ Key = 'a/'; Title = 'A' }, @{ Key = 'b/'; Title = 'B' }) } }
    $close = { param($r) $script:closed += @($r | ForEach-Object { $_.Key }); @{ Closed = @($r); Open = @() } }
    foreach ($i in @{}, @{ graphics_memory_each_time = '1' }, @{ graphics_memory_close = 'a/' }, @{ graphics_memory_close = 'a/'; graphics_memory_each_time = '0' }, @{ graphics_memory_close = ' | '; graphics_memory_each_time = '1' }) { $null = Invoke-VramBeforePlay $i $place $read $close }
    Check ($script:looked -eq 0 -and $script:closed.Count -eq 0) 'nothing ticked, or not chosen for each time: before Play nothing is read and nothing closed'
    $null = Invoke-VramBeforePlay @{ graphics_memory_close = 'c/'; graphics_memory_each_time = '1' } $place $read $close
    $done = Invoke-VramBeforePlay @{ graphics_memory_close = 'b/|c/'; graphics_memory_each_time = '1' } $place $read $close
    Check ($script:looked -eq 2 -and ($script:closed -join ',') -eq 'b/' -and $done.Closed[0].Title -eq 'B') "chosen: only the ticked program that runs ($($script:closed -join ','))"
    Check ((Get-Command Invoke-VramBeforePlay).ScriptBlock.ToString() -notmatch 'Stop-Vram|::Finish\(' -and (Get-Command Close-VramPrograms).ScriptBlock.ToString() -notmatch 'Stop-Vram|::Finish\(') 'and never by force'

    # ---- Closing, with programs of our own ----
    $code = @'
using System; using System.Windows.Forms;
class P : Form {
  string how; P(string h) { how = h; Text = "xiaohu-vramtest"; }
  protected override void SetVisibleCore(bool on) { if (!IsHandleCreated) CreateHandle(); base.SetVisibleCore(false); }
  protected override void OnFormClosing(FormClosingEventArgs e) { if (how == "stays") e.Cancel = true; base.OnFormClosing(e); }
  protected override void OnFormClosed(FormClosedEventArgs e) { base.OnFormClosed(e); Application.ExitThread(); }
  static void Main(string[] a) {
    Timer t = new Timer(); t.Interval = 60000; t.Tick += delegate { Environment.Exit(0); }; t.Start();
    if (a[0] == "none") { Application.Run(); return; }
    P p = new P(a[0]); IntPtr h = p.Handle; System.IO.File.WriteAllText(a[1], "x"); Application.Run();
  }
}
'@
    $src = Join-Path $root 'p.cs'; [IO.File]::WriteAllText($src, $code)
    $csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (-not (Test-Path -LiteralPath $csc)) { Write-Host 'skipped: closing (no compiler for the test program)' }
    else {
        function New-Own([string]$Name, [string]$How) {
            $exe = Join-Path $root "$Name.exe"
            if (-not (Test-Path -LiteralPath $exe)) { $null = & $csc /nologo /target:winexe "/out:$exe" /reference:System.Windows.Forms.dll $src; if ($LASTEXITCODE) { throw 'the test program was not made' } }
            $ready = Join-Path $root "ready-$([guid]::NewGuid().ToString('N'))"
            $psi = New-Object Diagnostics.ProcessStartInfo($exe, "$How `"$ready`""); $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
            $p = [Diagnostics.Process]::Start($psi); [void]$started.Add($p)
            if ($How -ne 'none') { for ($i = 0; $i -lt 100 -and -not (Test-Path -LiteralPath $ready); $i++) { Start-Sleep -Milliseconds 50 } }
            $seen = [XiaohuVram]::Processes($me.SessionId) | Where-Object { $_.Id -eq $p.Id }
            return @{ P = $p; Row = @{ Key = "$Name/"; Title = $Name; Processes = @(@{ Id = $seen.Id; Start = $seen.Start; Path = $seen.Path }) }; Seen = $seen }
        }
        $goes = New-Own 'vramtest-goes' 'goes'; $stays = New-Own 'vramtest-stays' 'stays'; $none = New-Own 'vramtest-none' 'none'; $by = New-Own 'vramtest-bystander' 'goes'
        Check ($goes.Seen.MayEnd -and $goes.Seen.Path -eq (Join-Path $root 'vramtest-goes.exe') -and [Math]::Abs([DateTime]::FromFileTime($goes.Seen.Start).Subtract($goes.P.StartTime).TotalMilliseconds) -lt 5) 'a process is listed with its file and the moment it started'
        Check (@([XiaohuVram]::Windows('') | Where-Object { $_.Id -in $goes.P.Id, $stays.P.Id }).Count -eq 0) 'the test programs show no window'

        # An id that another program has now: its start or its file is another one.
        $old = @{ Id = $by.Row.Processes[0].Id; Start = $by.Row.Processes[0].Start - 1; Path = $by.Row.Processes[0].Path }
        $other = @{ Id = $old.Id; Start = $by.Row.Processes[0].Start; Path = $goes.Row.Processes[0].Path }
        $r1 = Close-VramPrograms @(@{ Key = 'x'; Title = 'x'; Processes = @($old, $other) }) 500 -Hidden 'xiaohu-vramtest'
        $r2 = Stop-VramPrograms @(@{ Key = 'x'; Title = 'x'; Processes = @($old, $other) }) 500
        Start-Sleep -Milliseconds 200
        Check (-not $by.P.HasExited -and $r1.Closed.Count -eq 1 -and $r2.Closed.Count -eq 1) 'a used id: the program that has it now is neither asked nor ended, the old one counts as gone'
        Check (-not [XiaohuVram]::Finish(0, 1, 'x') -and -not [XiaohuVram]::Finish(4, 1, 'System') -and -not [XiaohuVram]::Finish($by.P.Id, 0, '')) 'nor is anything ended without its start and file'

        $w = [Diagnostics.Stopwatch]::StartNew()
        $r = Close-VramPrograms @($goes.Row, $stays.Row, $none.Row) 1500 -Hidden 'xiaohu-vramtest'
        Check (($r.Closed.Title -join ',') -eq 'vramtest-goes' -and $goes.P.HasExited) "one that is asked and goes is closed ($($r.Closed.Title -join ','))"
        Check (($r.Open.Title -join ',') -eq 'vramtest-stays,vramtest-none' -and -not $stays.P.HasExited -and -not $none.P.HasExited -and $w.ElapsedMilliseconds -lt 6000) "one that refuses and one without a window stay open and are named ($($r.Open.Title -join ','), after $($w.ElapsedMilliseconds) ms)"
        Check (-not $by.P.HasExited) 'a program that was not ticked is left alone'
        $w.Restart(); $r = Close-VramPrograms @($none.Row) 5000
        Check ($r.Open.Count -eq 1 -and $w.ElapsedMilliseconds -lt 2500) 'nobody could be asked: no waiting'
        $r = Stop-VramPrograms @($stays.Row)
        Check (($r.Closed.Title -join ',') -eq 'vramtest-stays' -and $stays.P.WaitForExit(2000) -and -not $none.P.HasExited -and -not $by.P.HasExited) 'by force only the ones handed over'
        $r = Close-VramPrograms @() 5000
        Check ($r.Closed.Count -eq 0 -and $r.Open.Count -eq 0) 'nothing handed over, nothing done'
    }

    # ---- This PC, only looked at ----
    $real = Read-Vram @{ Card = "$((Get-SelectedCard).Name)"; Windows = $env:SystemRoot; Repo = $tree; Game = '' }
    Check ($real.State -in 'ok', 'shared', 'unread' -and ($real.State -ne 'ok' -or ($real.UsedMB -gt 0 -and $real.UsedMB -le $real.TotalMB * 1.05))) "this PC: $($real.State), $([int]$real.UsedMB) of $([int]$real.TotalMB) MB, $($real.Rows.Count) programs"
    $bad = @($real.Rows | Where-Object { $_.Class -eq 'stays' -or @($_.Processes | Where-Object { $_.Id -eq $PID }).Count -or -not $_.Processes.Count })
    Check ($bad.Count -eq 0) 'and nothing that stays is among them'

    # ---- Texts ----
    $holes = { param($s) (@([regex]::Matches($s, '\{\d\}') | ForEach-Object { $_.Value } | Sort-Object) -join '') }
    $off = @(foreach ($f in Get-ChildItem -LiteralPath (Join-Path $tree 'locales') -Filter '*.json') {
            $m = ([IO.File]::ReadAllText($f.FullName, [Text.Encoding]::UTF8) | ConvertFrom-Json).messages
            foreach ($k in $VramEnglish.Keys) {
                $t = [string]$m."launcher.vram.$k"
                if (-not $t -or (& $holes $t) -ne (& $holes $VramEnglish[$k]) -or ($f.BaseName -eq 'en' -and $t -cne $VramEnglish[$k]) -or ($f.BaseName -ne 'en' -and $t -ceq $VramEnglish[$k])) { "$($f.BaseName):$k" }
            }
        })
    Check ($off.Count -eq 0) "told in every language of the launcher$(if ($off) { ": wrong $($off -join ', ')" })"
} catch { Check $false "the test ran to its end: $($_.Exception.Message) ($($_.InvocationInfo.ScriptLineNumber))" }
finally {
    foreach ($p in $started) { try { if (-not $p.HasExited) { $p.Kill(); [void]$p.WaitForExit(3000) } } catch { } }
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}
Write-Host "graphics-memory: $($count - $fails) of $count ok"
exit $(if ($fails) { 1 } else { 0 })
