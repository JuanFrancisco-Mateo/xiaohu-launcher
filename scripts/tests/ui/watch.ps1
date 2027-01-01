# The watcher of the window's thread, for developers: which work keeps the new face from answering, and for how long. ASCII only.
# Loaded by frame.ps1 (Update-NuFrame, its first beat) when XIAOHU_UI_WATCH names a log file; players do not have this file.
#   XIAOHU_UI_WATCH=<file>   every time the thread does not answer for 50 ms or more: how long, on which page, in which functions
#   XIAOHU_UI_TOUR=1         drives a fixed tour through all pages, writes a table at its end and closes the window.
#                            (Another word than 1: only the steps whose names it matches.)
#                            The tour types, scrolls, and changes three settings: only in a copy with a data folder of its own.
# How it looks: a second thread puts an empty call at the highest priority into the window's queue and waits for it. While
# that takes longer than 15 ms, it notes every 5 ms which functions of PowerShell are open. '(drawing)': none, WPF itself.
# Windows PowerShell 5.1 and PowerShell 7. (Its functions are written into the script's scope: a function loads this file.)

if (-not ('NuUiWatch' -as [type])) {
    $nuWatchRefs = @([Windows.Threading.Dispatcher].Assembly.Location, [psobject].Assembly.Location)
    if ($PSVersionTable.PSEdition -eq 'Core') { $nuWatchRefs += 'System.Collections', 'System.Linq', 'System.Threading', 'System.Threading.Thread', 'System.Runtime', 'System.Diagnostics.StackTrace' } else { $nuWatchRefs += 'System.Core' }
    Add-Type -ReferencedAssemblies $nuWatchRefs -IgnoreWarnings -WarningAction SilentlyContinue -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Management.Automation;
using System.Management.Automation.Runspaces;
using System.Threading;
using System.Windows.Threading;
public class NuUiBlock { public double At; public double Ms; public string Step; public string In; }
public static class NuUiWatch {
    public static volatile string Step = "";
    public static readonly Stopwatch Clock = Stopwatch.StartNew();
    static readonly List<NuUiBlock> all = new List<NuUiBlock>();
    static volatile bool stop;
    static Runspace space;
    public static readonly Dictionary<string, Dictionary<string, int>> Deep = new Dictionary<string, Dictionary<string, int>>();
    public static void Start(Dispatcher d, Runspace r) {
        space = r; stop = false;
        var t = new Thread(() => {
            while (!stop && !d.HasShutdownStarted) {
                var open = new Dictionary<string, int>();
                double from = Clock.Elapsed.TotalMilliseconds;
                string step = Step;
                try {
                    var op = d.BeginInvoke(DispatcherPriority.Send, new Action(() => { }));
                    while (op.Status != DispatcherOperationStatus.Completed && op.Status != DispatcherOperationStatus.Aborted && !stop) {
                        Thread.Sleep(Clock.Elapsed.TotalMilliseconds - from > 15 ? 5 : 1);
                        if (Clock.Elapsed.TotalMilliseconds - from > 15) { var w = Look(); int n; open.TryGetValue(w, out n); open[w] = n + 1; }
                    }
                } catch { return; }
                double ms = Clock.Elapsed.TotalMilliseconds - from;
                if (ms >= 25) {
                    int sum = Math.Max(1, open.Values.Sum());
                    var say = string.Join("; ", open.OrderByDescending(x => x.Value).Take(4).Select(x => (100 * x.Value / sum) + "% " + x.Key));
                    lock (all) all.Add(new NuUiBlock { At = from, Ms = ms, Step = string.IsNullOrEmpty(Step) ? step : Step, In = say });
                }
                Thread.Sleep(3);
            }
        });
        t.IsBackground = true; t.Priority = ThreadPriority.AboveNormal; t.Name = "NuUiWatch"; t.Start();
    }
    public static void Stop() { stop = true; }
    public static NuUiBlock[] Take() { lock (all) { var a = all.ToArray(); all.Clear(); return a; } }
    // The open functions, the innermost first. Read while they run: now and then it does not work out, and says so.
    static string Look() {
        try {
            var names = new List<string>();
            var every = space.Debugger.GetCallStack().ToList();
            lock (Deep) {
                Dictionary<string, int> of;
                if (!Deep.TryGetValue(Step, out of)) Deep[Step] = of = new Dictionary<string, int>();
                foreach (var f in every.Select(x => x.FunctionName == "<ScriptBlock>" ? "line " + x.ScriptLineNumber : x.FunctionName).Distinct()) { int n; of.TryGetValue(f ?? "?", out n); of[f ?? "?"] = n + 1; }
                int a; of.TryGetValue("(all)", out a); of["(all)"] = a + 1;
            }
            foreach (CallStackFrame f in every) {
                string n = f.FunctionName;
                if (string.IsNullOrEmpty(n) || n == "<ScriptBlock>") n = "line " + f.ScriptLineNumber;
                if (names.Count == 0 && !n.StartsWith("line ")) n += ":" + f.ScriptLineNumber;
                names.Add(n);
                if (names.Count >= 4) break;
            }
            return names.Count == 0 ? "(drawing)" : string.Join(" < ", names);
        } catch { return "(?)"; }
    }
}
'@
}

$script:NuWatchLog = [string]$env:XIAOHU_UI_WATCH
function script:Write-NuWatch([string[]]$Lines) { try { [IO.File]::AppendAllText($script:NuWatchLog, (($Lines -join "`r`n") + "`r`n")) } catch { } }
function script:Format-NuWatchBlock($b) { '{0,8:0.0} s {1,6:0} ms  [{2}] {3}' -f ($b.At / 1000), $b.Ms, $b.Step, $b.In }

# ---- The tour -------------------------------------------------------------------------------------------------------

# Each step: Name; Do (what a player does); Rest (ms to the next step); Until (true when it can go on, at most Most ms).
function script:Get-NuWatchTour {
    $click = { param($el) if ($el -and $el.IsEnabled) { $el.RaiseEvent((New-Object Windows.RoutedEventArgs -ArgumentList ([Windows.Controls.Primitives.ButtonBase]::ClickEvent))) } }
    $wheel = {
        param($el, [int]$Delta)
        if (-not $el) { return }
        $e = New-Object Windows.Input.MouseWheelEventArgs([Windows.Input.Mouse]::PrimaryDevice, [Environment]::TickCount, $Delta)
        $e.RoutedEvent = [Windows.UIElement]::PreviewMouseWheelEvent; $el.RaiseEvent($e)
        if ($e.Handled) { return }
        $e = New-Object Windows.Input.MouseWheelEventArgs([Windows.Input.Mouse]::PrimaryDevice, [Environment]::TickCount, $Delta)
        $e.RoutedEvent = [Windows.UIElement]::MouseWheelEvent; $el.RaiseEvent($e)
    }
    $script:NuWatchClick = $click; $script:NuWatchWheel = $wheel
    $t = New-Object System.Collections.ArrayList
    $add = { param($Name, $Do, [int]$Rest = 900, $Until = $null, [int]$Most = 20000) [void]$t.Add(@{ Name = $Name; Do = $Do; Rest = $Rest; Until = $Until; Most = $Most }) }
    & $add 'start: this PC is read' { } 3000 { $script:Readings -and $script:F1Model -and -not @($script:Jobs).Count } 60000
    & $add 'Mods: first opening' { Show-NuPage 'Mods' } 1500 { $nu.NuModsGrid.Children.Count -gt 0 } 25000
    & $add 'Settings: first opening' { Show-NuPage 'Settings' } 1500
    & $add 'Help: first opening' { Show-NuPage 'Help' } 1500
    & $add 'Before: first opening' { Show-NuPage 'Before' } 1500
    & $add 'Play: opening again' { Show-NuPage 'Play' } 1200
    & $add 'Mods: opening again' { Show-NuPage 'Mods' } 1200
    & $add 'Settings: opening again' { Show-NuPage 'Settings' } 1200
    & $add 'Help: opening again' { Show-NuPage 'Help' } 1200
    & $add 'Before: opening again' { Show-NuPage 'Before' } 1200
    & $add 'Before: at rest' { } 11000
    & $add 'Play: opening again' { Show-NuPage 'Play' } 1200
    & $add 'Play: at rest' { } 6000
    & $add 'Play: a look chosen' { & $script:NuWatchClick $nu.NuPlayLookFps } 1500
    & $add 'Play: a look chosen' { & $script:NuWatchClick $nu.NuPlayLookBalanced } 1500
    & $add 'Mods: opening again' { Show-NuPage 'Mods' } 1200
    & $add 'Mods: at rest' { } 6000
    foreach ($w in 'c', 'ca', 'cam', 'came') { & $add 'Mods: typing' ([scriptblock]::Create("`$nu.NuModsSearch.Text = '$w'")) 140 }
    & $add 'Mods: typing' { } 1000
    & $add 'Mods: search emptied' { $nu.NuModsSearch.Text = '' } 1200
    & $add 'Mods: a group' { & $script:NuWatchClick $nu.NuModsChips.Children[2] } 1200
    & $add 'Mods: a group' { & $script:NuWatchClick $nu.NuModsChips.Children[0] } 1200
    & $add 'Mods: more' { & $script:NuWatchClick $nu.NuModsMoreBtn } 1500
    foreach ($i in 1..12) { & $add 'Mods: scrolling' { & $script:NuWatchWheel $nu.NuModsScroll -120 } 90 }
    & $add 'Mods: a star' { Invoke-NuModsAct 'fav' (Get-NuModsFacts).Mods[3] } 1500
    & $add 'Mods: a mod''s own page' { Invoke-NuModsAct 'details' (Get-NuModsFacts).Mods[3] } 1200
    & $add 'Mods: back to the list' { [void](Invoke-NuModsBack) } 1200
    & $add 'Settings: opening again' { Show-NuPage 'Settings' } 1200
    & $add 'Settings: at rest' { } 8000
    & $add 'Settings: a switch' { Invoke-NuSettingsSwitch 'frame_generation' $true } 1500
    & $add 'Settings: a switch' { Invoke-NuSettingsSwitch 'frame_generation' $false } 1500
    & $add 'Settings: Advanced' { & $script:NuWatchClick $nu.NuSettingsAllBtn } 1500
    foreach ($w in 's', 'sc', 'sca', 'scal', 'scale') { & $add 'Settings: typing' ([scriptblock]::Create("`$nu.NuSettingsSearch.Text = '$w'")) 140 }
    & $add 'Settings: typing' { } 1000
    & $add 'Settings: search emptied' { $nu.NuSettingsSearch.Text = '' } 1200
    & $add 'Settings: a group' { $nu.NuSettingsGroups.Children[3].IsChecked = $true } 1200
    & $add 'Settings: a group' { $nu.NuSettingsGroups.Children[0].IsChecked = $true } 1200
    & $add 'Settings: more' { & $script:NuWatchClick $nu.NuSettingsMore } 1500
    foreach ($i in 1..12) { & $add 'Settings: scrolling' { & $script:NuWatchWheel $nu.NuSettingsScroll -120 } 90 }
    & $add 'Settings: a switch in Advanced' {
        $row = @($script:NuSettingsState.Rows | Where-Object { $_.Kind -eq 'toggle' -and $_.Control.IsEnabled })[0]
        if ($row) { $row.Control.IsChecked = -not $row.Control.IsChecked; & $script:NuWatchClick $row.Control }
    } 1800
    & $add 'Settings: back' { & $script:NuWatchClick $nu.NuSettingsBack } 1200
    & $add 'Help: opening again' { Show-NuPage 'Help' } 1200
    & $add 'Help: at rest' { } 4000
    foreach ($v in 'Pc', 'Saves', 'Keys', 'About') { & $add 'Help: a view' ([scriptblock]::Create("Show-NuHelpView '$v'")) 1000; & $add 'Help: back' { Show-NuHelpView '' } 700 }
    & $add 'Play: opening again' { Show-NuPage 'Play' } 1200
    return $t.ToArray()
}

$script:NuWatchTour = @{ Steps = @(); At = -1; Rows = New-Object System.Collections.ArrayList; Since = $null; Next = $null }

function script:Step-NuWatchTour {
    $w = $script:NuWatchTour
    if ($w.At -ge 0) {
        $s = $w.Steps[$w.At]
        $ms = $w.Since.ElapsedMilliseconds
        if ($ms -lt $s.Rest) { return }
        if ($s.Until -and $ms -lt $s.Most) { $ok = $false; try { $ok = [bool](& $s.Until) } catch { }; if (-not $ok) { return } }
    }
    $w.At++
    if ($w.At -ge $w.Steps.Count) { Complete-NuWatchTour; return }
    $s = $w.Steps[$w.At]
    [NuUiWatch]::Step = $s.Name
    $w.Since = [Diagnostics.Stopwatch]::StartNew()
    $row = @{ Name = $s.Name; Ms = -1.0; Watch = [Diagnostics.Stopwatch]::StartNew() }
    [void]$w.Rows.Add($row)
    try { & $s.Do } catch { Write-NuWatch "step '$($s.Name)' failed: $($_.Exception.Message)" }
    # (How long until what was asked for stands there and the window has nothing left to do for it.)
    [void]$script:NuWindow.Dispatcher.BeginInvoke([Windows.Threading.DispatcherPriority]::ApplicationIdle, [Action]({ if ($row.Ms -lt 0) { $row.Ms = $row.Watch.Elapsed.TotalMilliseconds } }.GetNewClosure()))
}

function script:Complete-NuWatchTour {
    $script:NuWatchTourTimer.Stop()
    Start-Sleep -Milliseconds 30
    $blocks = @([NuUiWatch]::Take())
    [NuUiWatch]::Stop()
    Write-NuWatch @('', 'every time of 50 ms or more:'); Write-NuWatch @($blocks | Where-Object { $_.Ms -ge 50 } | ForEach-Object { Format-NuWatchBlock $_ })
    Write-NuWatch @('', ('{0,-34} {1,8} {2,8} {3,8} {4,10}' -f 'step', 'longest', '50+ n', '50+ sum', 'until calm'))
    $seen = New-Object System.Collections.ArrayList
    foreach ($r in $script:NuWatchTour.Rows) { if (-not $seen.Contains($r.Name)) { [void]$seen.Add($r.Name) } }
    foreach ($n in $seen) {
        $mine = @($blocks | Where-Object { $_.Step -ceq $n })
        $long = @($mine | Where-Object { $_.Ms -ge 50 })
        $max = 0.0; foreach ($b in $mine) { if ($b.Ms -gt $max) { $max = $b.Ms } }
        $sum = 0.0; foreach ($b in $long) { $sum += $b.Ms }
        $calm = 0.0; foreach ($r in $script:NuWatchTour.Rows) { if ($r.Name -ceq $n -and $r.Ms -gt $calm) { $calm = $r.Ms } }
        Write-NuWatch ('{0,-34} {1,8} {2,8} {3,8:0} {4,10:0}' -f $n, $(if ($max) { '{0:0}' -f $max } else { '<25' }), $long.Count, $sum, $calm)
    }
    Write-NuWatch @('', 'where the time of the long ones goes, each function with all it calls (% of the looks at that step):')
    foreach ($n in $seen) {
        $of = [NuUiWatch]::Deep[$n]
        if (-not $of -or $of['(all)'] -lt 12) { continue }
        $all = [double]$of['(all)']
        Write-NuWatch "$n ($([int]$all) looks): $((@($of.Keys | Where-Object { $_ -ne '(all)' -and $_ -notlike '*Watch*' } | Sort-Object { -$of[$_] } | Select-Object -First 44 | ForEach-Object { "$([int](100 * $of[$_] / $all)) $_" })) -join ', ')"
    }
    Write-NuWatch 'END'
    $script:NuWindow.Close()
}

function script:Start-NuWatch {
    Write-NuWatch "watching the window's thread, $(if ($PSVersionTable.PSEdition -eq 'Core') { 'pwsh' } else { 'Windows PowerShell' }) $($PSVersionTable.PSVersion); animations $([Windows.SystemParameters]::ClientAreaAnimation); drawn by the card: $([Windows.Media.RenderCapability]::Tier -shr 16)"
    [NuUiWatch]::Step = 'start'
    [NuUiWatch]::Start($script:NuWindow.Dispatcher, [Management.Automation.Runspaces.Runspace]::DefaultRunspace)
    if ("$env:XIAOHU_UI_TOUR") {
        $script:NuWatchTour.Steps = @(Get-NuWatchTour | Where-Object { $env:XIAOHU_UI_TOUR -eq '1' -or $_.Name -like 'start:*' -or $_.Name -match $env:XIAOHU_UI_TOUR })
        $script:NuWatchTourTimer = New-Object Windows.Threading.DispatcherTimer([Windows.Threading.DispatcherPriority]::Normal)
        $script:NuWatchTourTimer.Interval = [TimeSpan]::FromMilliseconds(30)
        $script:NuWatchTourTimer.Add_Tick({ try { Step-NuWatchTour } catch { Write-NuWatch "the tour: $($_.Exception.Message)" } })
        $script:NuWatchTourTimer.Start()
    } else {
        $script:NuWatchTourTimer = New-Object Windows.Threading.DispatcherTimer
        $script:NuWatchTourTimer.Interval = [TimeSpan]::FromSeconds(2)
        $script:NuWatchTourTimer.Add_Tick({ [NuUiWatch]::Step = Get-NuPage; Write-NuWatch @(@([NuUiWatch]::Take()) | Where-Object { $_.Ms -ge 50 } | ForEach-Object { Format-NuWatchBlock $_ }) })
        $script:NuWatchTourTimer.Start()
    }
}
