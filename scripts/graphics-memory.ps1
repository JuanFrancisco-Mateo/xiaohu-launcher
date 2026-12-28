# The launcher's card "Graphics memory": how much of the card's memory is in use, which programs hold it, and closing the
# ones the player ticked before the game starts. launcher-gui.ps1 loads this file and shows it; here stands what is read,
# what may be closed and how. ASCII only, Windows PowerShell 5.1 and PowerShell 7.
#
# The rules:
# - Nothing is closed that the player has not ticked, and nothing is ticked by itself.
# - Closing is a question to the program's window (WM_CLOSE, as its X does). Who does not go stays open and is named.
# - By force only after the player has said yes to the named programs; never by the choice "each time before Play".
# - A process is known by its id, its file and the moment it started, all three looked at on the opened process itself, so an
#   id that Windows gave to another program in the meantime is never touched.
# - Only processes of the player's own session that this window may end without admin rights, and none of Get-VramClass 'stays'.
# - No name of a program goes into a log, a report or anywhere off this PC. launcher.ini keeps the ticks.

$VramEachIniKey = 'graphics_memory_each_time'
$VramCloseIniKey = 'graphics_memory_close'
# Programs that hold less are not worth closing and are not listed.
$VramLeastMB = 10
# From this much memory on (MB, a little under 12 GB) closing programs hardly matters.
$VramPlentyMB = 11500

# launcher.vram.* of locales\en.json, for a folder where no language file can be read.
$VramEnglish = @{
    about      = 'These programs hold memory of the graphics card. Closing some leaves more for the game: about 0.3 GB on a card with 8 GB. It does not promise more fps.'
    again      = 'Read again'
    close      = 'Close these now'
    closed     = 'Closed: {0}.'
    closing    = 'Asking them to close...'
    each       = 'Do this each time before Play'
    force      = 'End them by force...'
    force_ask  = 'End by force: {0}? What is not saved there is lost.'
    force_no   = 'Leave them open'
    force_yes  = 'End them'
    hide       = 'Hide'
    none       = 'No program that can be closed holds much of it now.'
    plenty     = 'This card has {0} GB: closing programs hardly matters here.'
    reading    = 'Reading...'
    rest       = 'Windows, drivers, game stores and small programs hold {0} MB. They stay open.'
    shared     = 'This graphics chip has no memory of its own, so closing programs frees nothing here.'
    show       = 'Show programs'
    still      = 'Still open: {0}. There may be unsaved work, a question on the screen, or an icon near the clock.'
    title      = 'Graphics memory'
    unread     = 'Cannot be read on this PC.'
    use        = '{0} of {1} GB in use now'
    w_browser  = 'Open windows: {0}. All of them close.'
    w_overlay  = 'The NVIDIA overlay and its recordings stop.'
    w_record   = 'Recording and streaming stop.'
    w_voice    = 'Voice chat ends.'
}
function Get-VramText([string]$Key, [object[]]$With = @(), [string]$Language = '') { return (Get-LauncherText "launcher.vram.$Key" ([string]$VramEnglish[$Key]) $With $Language) }

# ---- Windows ----------------------------------------------------------------------------------------------------

$VramCode = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public sealed class XiaohuVramCard { public string Name = "", Luid = ""; public double MB; }
public sealed class XiaohuVramProcess { public int Id, Parent, Session = -1; public string Name = "", Path = ""; public long Start; public bool MayEnd; }
public sealed class XiaohuVramWindow { public IntPtr Handle; public int Id; }

public static class XiaohuVram {
    // ---- The cards, in the order DXGI has them
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CardText {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Name;
        public uint Vendor, Device, Sub, Revision;
        public UIntPtr Own, OwnSystem, Shared;
        public uint LuidLow; public int LuidHigh; public uint Flags;
    }
    // Only the last method of each is called; those before it keep its place in the table.
    [ComImport, Guid("29038f61-3839-4626-91fd-086879011a05"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAdapter1 {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumOutputs(); void GetDesc(); void CheckInterfaceSupport();
        [PreserveSig] int GetDesc1(out CardText text);
    }
    [ComImport, Guid("770aae78-f26f-4dba-a829-253c83d1b387"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IFactory1 {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumAdapters(); void MakeWindowAssociation(); void GetWindowAssociation(); void CreateSwapChain(); void CreateSoftwareAdapter();
        [PreserveSig] int EnumAdapters1(uint at, out IAdapter1 card);
    }
    [DllImport("dxgi.dll")] static extern int CreateDXGIFactory1(ref Guid what, [MarshalAs(UnmanagedType.IUnknown)] out object made);

    public static XiaohuVramCard[] Cards() {
        List<XiaohuVramCard> all = new List<XiaohuVramCard>();
        Guid what = typeof(IFactory1).GUID; object made;
        if (CreateDXGIFactory1(ref what, out made) < 0) return all.ToArray();
        IFactory1 factory = (IFactory1)made; IAdapter1 card;
        for (uint i = 0; i < 64 && factory.EnumAdapters1(i, out card) >= 0; i++) {
            CardText t;
            // Flags: 1 a card of another PC, 2 made by software.
            if (card.GetDesc1(out t) >= 0 && (t.Flags & 3) == 0)
                all.Add(new XiaohuVramCard { Name = t.Name.Trim(), Luid = String.Format("0x{0:x8}_0x{1:x8}", t.LuidHigh, t.LuidLow), MB = t.Own.ToUInt64() / 1048576.0 });
            Marshal.ReleaseComObject(card);
        }
        Marshal.ReleaseComObject(factory);
        return all.ToArray();
    }

    // ---- Counters, by their English names in every language of Windows. null: this PC does not have the counter.
    [StructLayout(LayoutKind.Sequential)] struct CounterValue { public uint Status; public long Large; }
    [StructLayout(LayoutKind.Sequential)] struct CounterItem { public IntPtr Name; public CounterValue Value; }
    [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhOpenQueryW(string source, IntPtr user, out IntPtr query);
    [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhAddEnglishCounterW(IntPtr query, string path, IntPtr user, out IntPtr counter);
    [DllImport("pdh.dll")] static extern uint PdhCollectQueryData(IntPtr query);
    [DllImport("pdh.dll")] static extern uint PdhGetFormattedCounterArrayW(IntPtr counter, uint format, ref uint bytes, ref uint count, IntPtr items);
    [DllImport("pdh.dll")] static extern uint PdhCloseQuery(IntPtr query);

    public static KeyValuePair<string, double>[] Counter(string path) {
        const uint AsLarge = 0x400, MoreData = 0x800007D2;
        IntPtr query, counter;
        if (PdhOpenQueryW(null, IntPtr.Zero, out query) != 0) return null;
        try {
            if (PdhAddEnglishCounterW(query, path, IntPtr.Zero, out counter) != 0 || PdhCollectQueryData(query) != 0) return null;
            uint bytes = 0, count = 0;
            uint said = PdhGetFormattedCounterArrayW(counter, AsLarge, ref bytes, ref count, IntPtr.Zero);
            if (said != MoreData) return null;
            IntPtr room = Marshal.AllocHGlobal((int)bytes);
            try {
                if (PdhGetFormattedCounterArrayW(counter, AsLarge, ref bytes, ref count, room) != 0) return null;
                List<KeyValuePair<string, double>> all = new List<KeyValuePair<string, double>>();
                int size = Marshal.SizeOf(typeof(CounterItem));
                for (int i = 0; i < count; i++) {
                    CounterItem it = (CounterItem)Marshal.PtrToStructure(IntPtr.Add(room, i * size), typeof(CounterItem));
                    // 0 and 1 are valid values; any other says that the process ended while it was read.
                    if (it.Value.Status <= 1) all.Add(new KeyValuePair<string, double>(Marshal.PtrToStringUni(it.Name), it.Value.Large / 1048576.0));
                }
                return all.ToArray();
            } finally { Marshal.FreeHGlobal(room); }
        } finally { PdhCloseQuery(query); }
    }

    // ---- Processes
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Entry {
        public uint Size, Usage, Id; public IntPtr Heap; public uint Module, Threads, Parent; public int Priority; public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string File;
    }
    [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint what, uint id);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr list, ref Entry e);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr list, ref Entry e);
    [DllImport("kernel32.dll")] static extern bool ProcessIdToSessionId(uint id, out uint session);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint rights, bool inherit, uint id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr h, out long start, out long end, out long kernel, out long user);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageNameW(IntPtr h, uint flags, StringBuilder path, ref uint length);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr h, uint code);
    const uint MayEndIt = 0x1, MayWait = 0x100000, MayAsk = 0x1000;

    static bool Read(IntPtr h, out long start, out string path) {
        long a, b, c; path = "";
        StringBuilder sb = new StringBuilder(32768); uint n = (uint)sb.Capacity;
        if (!GetProcessTimes(h, out start, out a, out b, out c) || !QueryFullProcessImageNameW(h, 0, sb, ref n)) return false;
        path = sb.ToString();
        return true;
    }

    // Every process, with file and start for those of this session. (A path can be read of an elevated program too; MayEnd
    // is false then.)
    public static XiaohuVramProcess[] Processes(int session) {
        List<XiaohuVramProcess> all = new List<XiaohuVramProcess>();
        IntPtr list = CreateToolhelp32Snapshot(2, 0);
        if (list == new IntPtr(-1)) return all.ToArray();
        try {
            Entry e = new Entry(); e.Size = (uint)Marshal.SizeOf(typeof(Entry));
            for (bool more = Process32FirstW(list, ref e); more; more = Process32NextW(list, ref e)) {
                XiaohuVramProcess p = new XiaohuVramProcess { Id = (int)e.Id, Parent = (int)e.Parent };
                p.Name = e.File.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? e.File.Substring(0, e.File.Length - 4) : e.File;
                uint s; if (e.Id != 0 && ProcessIdToSessionId(e.Id, out s)) p.Session = (int)s;
                if (p.Session == session) {
                    IntPtr h = OpenProcess(MayAsk, false, e.Id);
                    if (h != IntPtr.Zero) { Read(h, out p.Start, out p.Path); CloseHandle(h); }
                    h = OpenProcess(MayAsk | MayWait | MayEndIt, false, e.Id);
                    if (h != IntPtr.Zero) { p.MayEnd = true; CloseHandle(h); }
                }
                all.Add(p);
            }
        } finally { CloseHandle(list); }
        return all.ToArray();
    }

    // Opens the process only if it is still the one that was listed, and still runs. While it is open its id is not given away.
    static IntPtr OpenSame(int id, long start, string path, uint more) {
        if (id <= 4 || start == 0 || String.IsNullOrEmpty(path)) return IntPtr.Zero;
        IntPtr h = OpenProcess(MayAsk | MayWait | more, false, (uint)id);
        if (h == IntPtr.Zero) return h;
        long now; string file;
        if (Read(h, out now, out file) && now == start && String.Equals(file, path, StringComparison.OrdinalIgnoreCase) && WaitForSingleObject(h, 0) != 0) return h;
        CloseHandle(h);
        return IntPtr.Zero;
    }
    public static bool Runs(int id, long start, string path) {
        IntPtr h = OpenSame(id, start, path, 0);
        if (h == IntPtr.Zero) return false;
        CloseHandle(h);
        return true;
    }
    public static bool Finish(int id, long start, string path) {
        IntPtr h = OpenSame(id, start, path, MayEndIt);
        if (h == IntPtr.Zero) return false;
        try { return TerminateProcess(h, 1); } finally { CloseHandle(h); }
    }

    // ---- Windows
    delegate bool EachWindow(IntPtr w, IntPtr user);
    [DllImport("user32.dll")] static extern bool EnumWindows(EachWindow each, IntPtr user);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr w);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr w, StringBuilder text, int room);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr w, uint which);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint id);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr w, uint message, IntPtr a, IntPtr b);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, uint what, out int value, int size);

    // The windows a player sees, dialogs that belong to one left out. hidden (tests only): a title; a window not shown counts too if it has it.
    public static XiaohuVramWindow[] Windows(string hidden) {
        List<XiaohuVramWindow> all = new List<XiaohuVramWindow>();
        EnumWindows(delegate(IntPtr w, IntPtr user) {
            int cloaked = 0;
            // (A window without a button in the taskbar belongs to one that is never shown.)
            IntPtr owner = GetWindow(w, 4);
            if (owner != IntPtr.Zero && IsWindowVisible(owner)) return true;
            if (!IsWindowVisible(w) || (DwmGetWindowAttribute(w, 14, out cloaked, 4) >= 0 && cloaked != 0)) {
                StringBuilder title = new StringBuilder(64);
                if (String.IsNullOrEmpty(hidden) || GetWindowTextW(w, title, 64) == 0 || title.ToString() != hidden) return true;
            }
            uint id; GetWindowThreadProcessId(w, out id);
            all.Add(new XiaohuVramWindow { Handle = w, Id = (int)id });
            return true;
        }, IntPtr.Zero);
        return all.ToArray();
    }
    // Asks a window to close, as its X does. Not one that a question of its own program has switched off.
    public static bool Ask(IntPtr w, int id, long start, string path) {
        IntPtr h = OpenSame(id, start, path, 0);
        if (h == IntPtr.Zero) return false;
        try {
            uint now; GetWindowThreadProcessId(w, out now);
            return now == (uint)id && IsWindowEnabled(w) && PostMessageW(w, 0x10, IntPtr.Zero, IntPtr.Zero);
        } finally { CloseHandle(h); }
    }
}
'@
# False on a PC that lets no code be compiled: then nothing can be read.
function Initialize-Vram {
    if ('XiaohuVram' -as [type]) { return $true }
    try { Add-Type -TypeDefinition $VramCode -ErrorAction Stop } catch { }
    return [bool]('XiaohuVram' -as [type])
}

# ---- What may be closed -----------------------------------------------------------------------------------------

# Never offered. Windows' own parts (most are told by their folder already) and what the launcher and other work run in;
$VramStays = @(
    'system', 'registry', 'idle', 'secure system', 'memory compression', 'dwm', 'explorer', 'csrss', 'winlogon', 'wininit', 'services', 'lsass', 'smss', 'svchost', 'sihost', 'ctfmon', 'fontdrvhost'
    'audiodg', 'taskhostw', 'taskmgr', 'runtimebroker', 'dllhost', 'conhost', 'openconsole', 'windowsterminal', 'applicationframehost', 'cmd', 'powershell', 'powershell_ise', 'pwsh', 'wscript', 'cscript'
    'logonui', 'lockapp', 'startmenuexperiencehost', 'searchhost', 'searchapp', 'shellexperiencehost', 'shellhost', 'textinputhost', 'systemsettings', 'widgets', 'widgetservice', 'msedgewebview2'
    'vmmem', 'vmmemwsl', 'gamebar', 'gamebarftserver', 'gamebarpresencewriter', 'narrator', 'magnify'
    # the game, its programs and what they start;
    'victory', 'xiaohu', 'nxiaohu', 'xiaohu-native', 'game_scarlett_master', 'ffmpeg'
    # the game stores and what belongs to them;
    'steam', 'steamwebhelper', 'steamservice', 'gameoverlayui', 'gameoverlayui64', 'epicgameslauncher', 'epicwebhelper', 'eadesktop', 'ealauncher', 'eabackgroundservice', 'eacefsubprocess', 'origin'
    'upc', 'ubisoftconnect', 'ubisoftgamelauncher', 'uplaywebcore', 'galaxyclient', 'galaxyclient helper', 'gogalaxy', 'battle.net', 'agent', 'riotclientservices', 'riotclientux', 'riotclientuxrender'
    'riotclientcrashhandler', 'riot client', 'xboxpcapp', 'xboxpcappft', 'xboxpctray', 'xboxapp', 'gamingservices', 'gamingservicesnet', 'gameinputsvc', 'winstore.app', 'launcher', 'launcherpatcher'
    'rockstarservice', 'socialclubhelper', 'amazon games', 'amazon games ui', 'playnite.desktopapp', 'playnite.fullscreenapp', 'heroic', 'itch', 'minecraftlauncher'
    # anti-cheat;
    'easyanticheat', 'easyanticheat_eos', 'beservice', 'vgc', 'vgtray', 'faceitclient', 'faceit'
    # drivers and their panels;
    'nvcontainer', 'nvdisplay.container', 'nvidia-smi', 'nvidia web helper', 'amdrsserv', 'amdrssrcext', 'radeonsoftware', 'atieclxx', 'atiesrxx', 'amdow', 'cncmd', 'igcc', 'igfxem', 'igfxtray'
    'intelgraphicssoftware', 'arccontrol', 'rtkauduservice64', 'rtkngui64', 'nahimicservice', 'nahimic3'
    # fans, pump, clock, mouse and pad: a PC runs otherwise without them;
    'fancontrol', 'icue', 'msiafterburner', 'rtss', 'rtsshookshost', 'rtsshooksloader64', 'encoderserver', 'nzxt cam', 'lghub', 'lghub_agent', 'lcore', 'steelseriesgg', 'steelseriesengine', 'ds4windows'
    'rewasd', 'joytokey', 'x360ce', 'signalrgb', 'openrgb', 'lianli', 'l-connect 3', 'throttlestop', 'hwinfo64'
    # and what a player may not be able to read or hear without.
    'nvda', 'nvda_slave', 'jfw', 'fusion', 'zoomtext', 'ztuac', 'voiceattack', 'tobii.service'
)
$VramStaysLike = '^(?:armoury|asus|razer|rz|synapse|corsair|logi|nvda|vmmem|easyanticheat|nahimic|igfx|dragon ?center|msi[ ._]?center|omen)'
$VramGuards = 'avast|avg tech|avira|bitdefender|comodo|crowdstrike|check point|dr\.? ?web|emsisoft|eset|f-secure|withsecure|g ?data|gen digital|huorong|kaspersky|malwarebytes|mcafee|norton|panda security|qihoo|360\.cn|sentinel ?one|sophos|symantec|trend micro|webroot|zonealarm'
$VramGuardNames = 'msmpeng', 'mpdefendercoreservice', 'nissrv', 'securityhealthsystray', 'securityhealthservice', 'smartscreen', 'mbam', 'mbamtray', 'avp', 'avpui', 'egui', 'ekrn', 'bdagent', 'avgui', 'avastui', 'mcshield', 'hipstray', '360tray', 'sophosui'
# Offered with a word of warning.
$VramWarned = [ordered]@{
    overlay = @('nvidia overlay', 'nvidia share', 'nvsphelper64')
    record  = @('obs', 'obs64', 'obs32', 'streamlabs obs', 'streamlabs desktop', 'streamlabs', 'xsplit.core', 'xsplit.xcam', 'xsplitbroadcaster', 'xsplitgamecaster', 'twitchstudio', 'medal', 'medalencoder', 'outplayed', 'action', 'bandicam'
        'fraps', 'sharex', 'camtasia', 'camtasiastudio', 'camtasiarecorder', 'dxtory', 'nvidia broadcast', 'sunshine', 'parsecd', 'moonlight', 'steamlink', 'rustdesk', 'anydesk', 'teamviewer', 'vlc streamer', 'prismlivestudio', 'manycam')
    voice   = @('discord', 'discordptb', 'discordcanary', 'discorddevelopment', 'vesktop', 'teamspeak', 'ts3client_win64', 'ts3client_win32', 'mumble', 'ventrilo', 'guilded', 'skype', 'teams', 'ms-teams', 'zoom', 'webex', 'ciscocollabhost', 'slack', 'voicemod'
        'voicemodv3', 'voicemeeter', 'voicemeeter8', 'voicemeeter8x64', 'voicemeeterpro', 'voicemeeterpro_x64', 'signal', 'whatsapp', 'telegram', 'kook', 'yy', 'line')
    browser = @('chrome', 'msedge', 'firefox', 'brave', 'opera', 'vivaldi', 'arc', 'chromium', 'librewolf', 'waterfox', 'zen', 'floorp', 'thorium', 'browser', 'iexplore', 'comet', 'duckduckgo', 'helium')
}

function Test-VramBelow([string]$Path, [string]$Folder) {
    if (-not $Path -or -not $Folder) { return $false }
    return $Path.StartsWith($Folder.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)
}

# What a program is: 'stays' (never offered), one of $VramWarned, or '' (offered without a word). $Place: Windows, Repo and
# Game, the folders of which everything stays.
function Get-VramClass([string]$Name, [string]$Path, [string]$Company, [hashtable]$Place) {
    $n = $Name.ToLowerInvariant()
    if (-not $n -or -not $Path) { return 'stays' }
    foreach ($f in $Place.Windows, $Place.Repo, $Place.Game) { if (Test-VramBelow $Path "$f") { return 'stays' } }
    # Parts of Windows that come as packages (widgets, start menu, search).
    if ($Path -match '\\WindowsApps\\(?:MicrosoftWindows|Microsoft\.Windows|Microsoft\.Xbox|Microsoft\.GamingApp|Microsoft\.GamingServices|Microsoft\.SecHealthUI|Microsoft\.LockApp)') { return 'stays' }
    foreach ($k in $VramWarned.Keys) { if ($n -in $VramWarned[$k]) { return $k } }
    if ($n -in $VramStays -or $n -in $VramGuardNames -or $n -match $VramStaysLike -or $Company -match $VramGuards) { return 'stays' }
    return ''
}

# ---- Reading ----------------------------------------------------------------------------------------------------

# The card with this name (Get-SelectedCard's) among DXGI's; the only one where the names do not meet. $null: not known, and
# then nothing is guessed. A virtual screen is a card to DXGI too, by the name and memory of the real one, but has no counters
# ($Counted: the LUIDs that have). Two cards of one name: the first, as the game takes it.
function Select-VramCard($Cards, [string]$Name, [string[]]$Counted) {
    $all = @($Cards | Where-Object { $_ -and $_.Luid -and $_.Luid -in $Counted })
    $plain = { param([string]$s) ($s -replace '\((?:R|TM|C)\)', '' -replace '\s+', ' ').Trim() }
    $want = & $plain $Name
    if ($want) { foreach ($c in $all) { if ((& $plain $c.Name) -eq $want) { return $c } } }
    if ($all.Count -eq 1) { return $all[0] }
    return $null
}

# Process id -> MB on this card, out of the lines of the counter (pid_1234_luid_0x00000000_0x0000d3f5_phys_0).
function ConvertFrom-VramCounter($Lines, [string]$Luid) {
    $h = @{}
    foreach ($l in @($Lines)) {
        if ("$($l.Key)" -match '^pid_(\d+)_luid_(0x[0-9a-f]+_0x[0-9a-f]+)' -and $Matches[2] -eq $Luid) { $id = [int]$Matches[1]; $h[$id] = [double]$h[$id] + [double]$l.Value }
    }
    return $h
}

function Get-VramFileFacts([string]$Path) {
    $f = @{ Title = ''; Company = '' }
    try {
        $v = [Diagnostics.FileVersionInfo]::GetVersionInfo($Path)
        $f.Title = ("$($v.FileDescription)" -replace '\s+', ' ').Trim(); $f.Company = ("$($v.CompanyName)" -replace '[\s|=]+', ' ').Trim()
    } catch { }
    if ($f.Title.Length -gt 60) { $f.Title = $f.Title.Substring(0, 57) + '...' }
    return $f
}

# The programs to show: all processes of one name and maker are one. $Usage: id -> MB; $Processes: every process that runs;
# $OwnId: the launcher (it and the programs it was started from stay). Largest first.
function Group-VramPrograms([hashtable]$Usage, $Processes, $Windows, [hashtable]$Place, [int]$OwnId, [int]$Session, [scriptblock]$Facts = { param($p) Get-VramFileFacts $p }) {
    $byId = @{}; foreach ($p in $Processes) { $byId[[int]$p.Id] = $p }
    # The launcher's line of parents. One that started after its child only has the id of the real one.
    $line = @{}
    for ($at = $byId[$OwnId]; $at -and -not $line.ContainsKey([int]$at.Id); $at = $up) {
        $line[[int]$at.Id] = $true
        $up = $byId[[int]$at.Parent]
        if ($up -and $up.Start -and $at.Start -and $up.Start -gt $at.Start) { $up = $null }
    }
    $names = @{}
    foreach ($id in @($Usage.Keys)) {
        $p = $byId[[int]$id]
        # (Without a process: it has ended.)
        if ($p -and $p.Session -eq $Session) { $names["$($p.Name)".ToLowerInvariant()] = $true }
    }
    $known = @{}; $groups = @{}
    foreach ($p in $Processes) {
        $n = "$($p.Name)".ToLowerInvariant()
        if ($p.Session -ne $Session -or -not $names.ContainsKey($n)) { continue }
        $f = @{ Title = ''; Company = '' }
        if ($p.Path) { if (-not $known.ContainsKey($p.Path)) { $known[$p.Path] = & $Facts $p.Path }; $f = $known[$p.Path] }
        $key = "$n/$($f.Company)"
        if (-not $groups.ContainsKey($key)) { $groups[$key] = @{ Key = $key; Title = $(if ($f.Title) { $f.Title } else { $p.Name }); Path = $p.Path; MB = [double]0; Windows = 0; Class = ''; Processes = New-Object System.Collections.ArrayList } }
        $g = $groups[$key]
        $class = if (-not $p.MayEnd -or -not $p.Start -or $line.ContainsKey([int]$p.Id)) { 'stays' } else { Get-VramClass $p.Name $p.Path $f.Company $Place }
        # One of them that stays keeps the whole program.
        if ($class -eq 'stays' -or -not $g.Class) { $g.Class = $class }
        $g.MB += [double]$Usage[[int]$p.Id]
        $g.Windows += @($Windows | Where-Object { $_.Id -eq $p.Id }).Count
        [void]$g.Processes.Add(@{ Id = [int]$p.Id; Start = [long]$p.Start; Path = [string]$p.Path })
    }
    return @($groups.Values | Where-Object { $_.Class -ne 'stays' -and $_.MB -ge $VramLeastMB } | Sort-Object @{ Expression = { $_.MB }; Descending = $true }, @{ Expression = { $_.Key } })

}

# State: 'ok'; 'shared' (a chip without memory of its own); 'unread' (no such counters, or the card is not known). $Place: Card
# (its name), Windows, Repo, Game. $Counter, $Cards, $Processes, $Windows: made-up ones in the tests.
function Read-Vram([hashtable]$Place, [scriptblock]$Counter = { param($p) , [XiaohuVram]::Counter($p) }, [scriptblock]$Cards = { [XiaohuVram]::Cards() },
    [scriptblock]$Processes = { param($s) [XiaohuVram]::Processes($s) }, [scriptblock]$Windows = { [XiaohuVram]::Windows('') }) {
    $o = @{ State = 'unread'; UsedMB = [double]0; TotalMB = [double]0; Rows = @(); RestMB = [double]0 }
    try {
        if (-not (Initialize-Vram)) { return $o }
        $whole = & $Counter '\GPU Adapter Memory(*)\Dedicated Usage'
        $used = @{}
        foreach ($l in @($whole)) { if ("$($l.Key)" -match '^luid_(0x[0-9a-f]+_0x[0-9a-f]+)') { $used[$Matches[1]] = [double]$used[$Matches[1]] + [double]$l.Value } }
        $card = Select-VramCard (& $Cards) ([string]$Place.Card) @($used.Keys)
        if (-not $card) { return $o }
        $o.TotalMB = [double]$card.MB
        if ($o.TotalMB -lt 1024) { $o.State = 'shared'; return $o }
        $each = & $Counter '\GPU Process Memory(*)\Dedicated Usage'
        if ($null -eq $each) { return $o }
        $o.UsedMB = $used[$card.Luid]
        # Windows counts pictures that programs share for each of them: 70 GB were seen for an overlay on a card of 12. A program
        # frees no more than it asked for itself, and none more than is in use.
        $usage = ConvertFrom-VramCounter $each $card.Luid
        $own = & $Counter '\GPU Process Memory(*)\Total Committed'
        $most = if ($null -ne $own) { ConvertFrom-VramCounter $own $card.Luid } else { @{} }
        foreach ($id in @($usage.Keys)) {
            if ($most.ContainsKey($id)) { $usage[$id] = [Math]::Min($usage[$id], $most[$id]) }
            $usage[$id] = [Math]::Min($usage[$id], $o.UsedMB)
        }
        $me = [Diagnostics.Process]::GetCurrentProcess()
        $o.Rows = @(Group-VramPrograms $usage (& $Processes $me.SessionId) (& $Windows) $Place $me.Id $me.SessionId)
        $o.RestMB = $o.UsedMB
        foreach ($r in $o.Rows) { $o.RestMB -= $r.MB }
        $o.RestMB = [Math]::Max(0, $o.RestMB)
        $o.State = 'ok'
    } catch { $o.State = 'unread'; $o.Rows = @() }
    return $o
}

# ---- Closing ----------------------------------------------------------------------------------------------------

# Waits until the programs are gone, $WaitMs at most. Closed and Open: the rows, sorted into those two.
function Wait-VramPrograms($Rows, [int]$WaitMs) {
    $until = [DateTime]::UtcNow.AddMilliseconds($WaitMs)
    while ($true) {
        $open = @($Rows | Where-Object { @($_.Processes | Where-Object { [XiaohuVram]::Runs($_.Id, $_.Start, $_.Path) }).Count })
        if (-not $open.Count -or [DateTime]::UtcNow -ge $until) { break }
        Start-Sleep -Milliseconds 100
    }
    $still = @($open | ForEach-Object { $_.Key })
    return @{ Closed = @($Rows | Where-Object { $_.Key -notin $still }); Open = $open }
}

# Asks the windows of these programs to close and waits a few seconds. Never ends one. $Hidden: tests only.
function Close-VramPrograms($Rows, [int]$WaitMs = 5000, [string]$Hidden = '') {
    $Rows = @($Rows | Where-Object { $_ })
    if (-not $Rows.Count -or -not (Initialize-Vram)) { return @{ Closed = @(); Open = $Rows } }
    $all = [XiaohuVram]::Windows($Hidden)
    $asked = 0
    foreach ($r in $Rows) { foreach ($p in $r.Processes) { foreach ($w in $all) { if ($w.Id -eq $p.Id -and [XiaohuVram]::Ask($w.Handle, $p.Id, $p.Start, $p.Path)) { $asked++ } } } }
    return (Wait-VramPrograms $Rows $(if ($asked) { $WaitMs } else { 0 }))
}

# Ends them by force: only for the player's "yes" to these very programs.
function Stop-VramPrograms($Rows, [int]$WaitMs = 3000) {
    $Rows = @($Rows | Where-Object { $_ })
    if (-not $Rows.Count -or -not (Initialize-Vram)) { return @{ Closed = @(); Open = $Rows } }
    foreach ($r in $Rows) { foreach ($p in $r.Processes) { $null = [XiaohuVram]::Finish([int]$p.Id, [long]$p.Start, [string]$p.Path) } }
    return (Wait-VramPrograms $Rows $WaitMs)
}

# ---- What the player chose --------------------------------------------------------------------------------------

function Get-VramTicks([hashtable]$Ini) { return @("$($Ini[$VramCloseIniKey])" -split '\|' | ForEach-Object { $_.Trim() } | Where-Object { $_ }) }
# The ticks with this program's added or taken out; those of programs that do not run now stay.
function Set-VramTick([hashtable]$Ini, [string]$Key, [bool]$On) {
    $was = @(Get-VramTicks $Ini | Where-Object { $_ -ne $Key })
    if ($On) { $was += $Key }
    if ($was.Count) { $Ini[$VramCloseIniKey] = $was -join '|' } else { $Ini.Remove($VramCloseIniKey) }
}
function Get-VramEach([hashtable]$Ini) { return ("$($Ini[$VramEachIniKey])".Trim() -eq '1') }
function Test-VramBeforePlay([hashtable]$Ini) { return ((Get-VramEach $Ini) -and @(Get-VramTicks $Ini).Count -gt 0) }

# Before Play: $null and nothing looked at unless both are chosen, the switch and a program. Never by force.
function Invoke-VramBeforePlay([hashtable]$Ini, [hashtable]$Place, [scriptblock]$Read = { param($p) Read-Vram $p }, [scriptblock]$Close = { param($r) Close-VramPrograms $r }) {
    if (-not (Test-VramBeforePlay $Ini)) { return $null }
    $ticks = @(Get-VramTicks $Ini)
    $rows = @((& $Read $Place).Rows | Where-Object { $_ -and $_.Key -in $ticks })
    if (-not $rows.Count) { return $null }
    return (& $Close $rows)
}
