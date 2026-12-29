# What a new player begins with by card, screen and engine; that nobody who has played before gets it unasked; and the offer of it.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\start-visuals.ps1 [-Work <folder>] [-All]
param([string]$Work = '', [switch]$All)
$ErrorActionPreference = 'Stop'
$scripts = Split-Path $PSScriptRoot -Parent
$tree = Split-Path $scripts -Parent
if (-not $Work) { $Work = [IO.Path]::GetTempPath() }
$root = Join-Path $Work ("start-visuals-{0}-{1}" -f $PID, ([guid]::NewGuid().ToString('N').Substring(0, 6)))
$script:fails = 0; $script:count = 0
function Test-That($Ok, [string]$What) {
    $script:count++
    if (-not $Ok) { $script:fails++ }
    if ($All -or -not $Ok) { Write-Host "$(if ($Ok) { 'ok  ' } else { 'FAIL' }) $What" }
}
$utf8 = New-Object Text.UTF8Encoding($false)
function Put([string]$Path, [string]$Text = 'x') { [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path)); [IO.File]::WriteAllText($Path, $Text, $utf8) }
try {
    [void][IO.Directory]::CreateDirectory($root)
    . (Join-Path $scripts 'launch-checks.ps1')
    . (Join-Path $scripts 'launcher-native.ps1')
    . (Join-Path $scripts 'launcher-wish.ps1')

    # 1. Pure ASCII and PowerShell AST parse check on touched scripts.
    foreach ($rel in 'scripts\launcher-native.ps1', 'scripts\launcher-gui.ps1', 'scripts\tests\start-visuals.ps1') {
        $full = Join-Path $tree $rel
        $raw = [IO.File]::ReadAllText($full)
        Test-That ($raw -notmatch '[^\x00-\x7F]') "$rel is ASCII only"
        $toks = $null; $errs = $null
        [void][Management.Automation.Language.Parser]::ParseFile($full, [ref]$toks, [ref]$errs)
        Test-That ($errs.Count -eq 0) "$rel parses cleanly ($($errs.Count) errors)"
    }

    # 2. BetterPicBar XAML snippet parses as valid XML and is listed in GUI self-test $need.
    $guiRaw = [IO.File]::ReadAllText((Join-Path $tree 'scripts\launcher-gui.ps1'))
    $m = [regex]::Match($guiRaw, '(?s)(<Border x:Name="BetterPicBar".*?</Border>)')
    $xmlOk = $false
    if ($m.Success) {
        try {
            $wrap = "<Grid xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml'>$($m.Groups[1].Value)</Grid>"
            [void]([xml]$wrap)
            $xmlOk = $true
        } catch { $xmlOk = $false }
    }
    Test-That $xmlOk 'BetterPicBar XAML is well-formed XML'
    Test-That ($guiRaw.Contains("'BetterPicBar', 'BetterPicText', 'BetterPicUseBtn', 'BetterPicCloseBtn'")) 'BetterPicBar controls are registered in self-test $need'

    # 3. Start visual plan across all 10 target cards, laptops, 6 GB, 16 GB RAM, and all 4 screens + 32:9 + unknown.
    $s1080 = @(1920, 1080); $s1440 = @(2560, 1440); $s4k = @(3840, 2160); $suw = @(3440, 1440); $s32 = @(5120, 1440); $s0 = @(0, 0)
    $cases = @(
        # 16 GB RAM always stays Mode 16
        ,@('16GB RAM + RTX 4080 4K', 16282, 'NVIDIA GeForce RTX 4080', 16384, $s4k, $false, '16', '', 'balanced', '0.2', $false)
        # 6 GB & 8 GB stay Mode 3
        ,@('RTX 3050 6GB 1080p', 32768, 'NVIDIA GeForce RTX 3050 6GB Laptop GPU', 6144, $s1080, $false, '3', '', 'performance', '0.2', $false)
        ,@('RTX 3070 8GB 1440p', 32768, 'NVIDIA GeForce RTX 3070', 8192, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 4060 8GB 4K', 32768, 'NVIDIA GeForce RTX 4060', 8192, $s4k, $false, '3', '', 'balanced', '0.2', $false)
        # 12 GB entry / Radeon / laptop -> Mode 9 Series X 1080p Balanced
        ,@('RTX 3060 12GB 1440p', 32768, 'NVIDIA GeForce RTX 3060', 12288, $s1440, $false, '9', '', 'balanced', '0.2', $true)
        ,@('RX 6700 XT 12GB 1440p', 32768, 'AMD Radeon RX 6700 XT', 12272, $s1440, $true, '9', '', 'balanced', '0.2', $true)
        ,@('RTX 4080 Laptop 12GB 1440p', 32768, 'NVIDIA GeForce RTX 4080 Laptop GPU', 12288, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('an unknown card', 32768, 'NVIDIA RTX A4000', 16376, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('the graphics unit of a processor with much memory', 65536, 'AMD Radeon 780M Graphics', 16384, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 6800M laptop', 32768, 'AMD Radeon RX 6800M', 12272, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 7800 XT', 32768, 'AMD Radeon RX 7800 XT', 16368, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 9070 XT', 32768, 'AMD Radeon RX 9070 XT', 16304, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        # Fast desktop 12 GB (3080 Ti, 4070, 5070)
        ,@('RTX 3080 Ti 1080p', 32768, 'NVIDIA GeForce RTX 3080 Ti', 12288, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 3080 Ti 1440p', 32768, 'NVIDIA GeForce RTX 3080 Ti', 12288, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 4070 1080p', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 4070 1440p', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 4070 4K', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s4k, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 5070 3440x1440', 32768, 'NVIDIA GeForce RTX 5070', 11944, $suw, $false, '9', '', 'balanced', '0.2', $true)
        ,@('RTX 5070 1440p', 32768, 'NVIDIA GeForce RTX 5070', 11944, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        # 16 GB mid (4060 Ti 16 GB)
        ,@('RTX 4060 Ti 16GB 1440p', 32768, 'NVIDIA GeForce RTX 4060 Ti', 16380, $s1440, $false, '9', '', 'quality', '0.2', $true)
        # 16 GB fast desktop (4080, 5080) & laptop (4090 Laptop 16 GB)
        ,@('RTX 4080 1080p', 32768, 'NVIDIA GeForce RTX 4080', 16384, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 4080 1440p', 32768, 'NVIDIA GeForce RTX 4080', 16384, $s1440, $false, '1', '', 'quality', '0.2', $true)
        ,@('RTX 4080 4K', 32768, 'NVIDIA GeForce RTX 4080', 16384, $s4k, $false, '1', '', 'quality', '0.2', $true)
        ,@('RTX 5080 3440x1440', 32768, 'NVIDIA GeForce RTX 5080', 16303, $suw, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 5080 4K capped 1440p', 32768, 'NVIDIA GeForce RTX 5080', 16303, $s4k, $false, '1', '', 'quality', '0.2', $true)
        ,@('RTX 5080 5120x1440 32:9', 32768, 'NVIDIA GeForce RTX 5080', 16303, $s32, $false, '9', '', 'balanced', '0.2', $true)
        ,@('RTX 4090 Laptop 16GB 1440p', 32768, 'NVIDIA GeForce RTX 4090 Laptop GPU', 16384, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        # Flagship 24 GB+ desktop (4090, 5090)
        ,@('RTX 5090 1080p', 32768, 'NVIDIA GeForce RTX 5090', 32607, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 5090 1440p', 32768, 'NVIDIA GeForce RTX 5090', 32607, $s1440, $false, '1', '', 'quality', '0.2', $true)
        ,@('RTX 5090 3440x1440', 32768, 'NVIDIA GeForce RTX 5090', 32607, $suw, $false, '1', '', 'quality', '0.2', $true)
        ,@('RTX 5090 4K', 32768, 'NVIDIA GeForce RTX 5090', 32607, $s4k, $false, '1', '3840x2160', 'balanced', '0.2', $true)
        ,@('RTX 5090 unknown screen 0x0', 32768, 'NVIDIA GeForce RTX 5090', 32607, $s0, $false, '9', '', 'quality', '0.2', $true)
    )
    foreach ($c in $cases) {
        $p = Get-StartVisualPlan $c[1] $c[2] $c[3] $c[4][0] $c[4][1] $c[5]
        $ok = $p.Mode -eq $c[6] -and $p.NativeSize -ceq $c[7] -and $p.NativeScale -ceq $c[8] -and $p.NativeSharpen -ceq $c[9] -and $p.CanUpgrade -eq $c[10]
        Test-That $ok "$($c[0]): mode=$($p.Mode) size='$($p.NativeSize)' scale=$($p.NativeScale) sharp=$($p.NativeSharpen) up=$($p.CanUpgrade)"
    }

    # 4. Get-NativePlayLine compatibility and new optional params (all keys exist in classic-settings.txt).
    $oldLine = Get-NativePlayLine '3' 'medium' 16384 32768
    Test-That ($oldLine -ceq 'console=series-s;resolution=1920x1080;upscaler_mode=balanced;frame_generation=2x') "existing caller output unchanged ($oldLine)"
    $line5090 = Get-NativePlayLine '1' 'medium' 32607 32768 '' '' '3840x2160' $false 'balanced' '0.2' -AllowSizeOnMode1
    Test-That ($line5090 -ceq 'console=series-x;resolution=3840x2160;upscaler_mode=balanced;frame_generation=2x;upscaler_sharpening=0.2') "5090 4K fresh play line ($line5090)"
    $line4080 = Get-NativePlayLine '1' 'medium' 16384 32768 '' '' '' $false 'quality' '0.2' -AllowSizeOnMode1
    Test-That ($line4080 -ceq 'console=series-x;resolution=2560x1440;upscaler_mode=quality;frame_generation=2x;upscaler_sharpening=0.2') "4080 1440p fresh play line ($line4080)"
    $lineHigh = Get-NativePlayLine '1' 'high' 16384 32768 '' '' '' $false 'quality' '0.2' -AllowSizeOnMode1
    Test-That ($lineHigh -like '*;upscaler_mode=0.75;*') "manual RenderScale High beats StartScale ($lineHigh)"
    $table = Read-NativeTable $tree
    $badKeys = @($line5090 -split ';' | ForEach-Object { ($_ -split '=')[0] } | Where-Object { -not $table.ContainsKey($_) -and -not $table.ContainsKey("env_$_") })
    Test-That ($badKeys.Count -eq 0) "all keys in new Native play line exist in classic-settings.txt ($($badKeys -join ', '))"

    $noRays = Get-NativePlayLine '1' 'medium' 11944 32768 '' '' '' $false 'balanced' '0.2' -AllowSizeOnMode1 -NoRays:(Test-StartNoRays 11944)
    Test-That ($noRays -like '*;ray_tracing=off;*' -and -not (Test-StartNoRays 16303) -and -not (Test-StartNoRays 0)) "no rays by themselves on a card of 12 GB ($noRays)"
    # Classic: more pixels from 12 GB on, on a fast card alone.
    $scale = @(foreach ($c in @('NVIDIA GeForce RTX 4070', 12282), @('NVIDIA GeForce RTX 3080 Ti', 12288), @('NVIDIA GeForce RTX 4080', 16384), @('NVIDIA GeForce RTX 5090', 32607), @('AMD Radeon RX 7900 XTX', 24560), @('NVIDIA GeForce RTX 3060', 12288), @('AMD Radeon RX 6700 XT', 12272), @('NVIDIA GeForce RTX 4060 Ti', 16380), @('NVIDIA GeForce RTX 4070 Laptop GPU', 8188), @('NVIDIA GeForce RTX 3080', 10240)) { (Get-StartClassicScale (Get-StartVisualPlan 32768 $c[0] $c[1] 2560 1440 $false)).Substring(0, 1) }) -join ''
    Test-That ($scale -ceq 'hhhhhmmmmm' -and (Get-StartClassicScale $null) -eq 'medium' -and (Get-StartClassicScale (Get-StartVisualPlan 16282 'NVIDIA GeForce RTX 4080' 16384 2560 1440 $false)) -eq 'medium') "Classic's render scale is High on fast cards of 12 GB and more alone ($scale)"
    # 5. Test-FreshVisualStart: never touches existing players (in-place OR new-folder ZIP extract).
    $gui = [Management.Automation.Language.Parser]::ParseFile((Join-Path $scripts 'launcher-gui.ps1'), [ref]$null, [ref]$null)
    foreach ($n in 'Write-AtomicUtf8File', 'Move-FileOver', 'Read-LauncherIni', 'Write-LauncherIni', 'Read-SettingsFile', 'Write-SettingsFile', 'Get-EntriesKeyMap', 'ConvertFrom-SettingLine') { $fn = @($gui.FindAll({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -eq $n }, $true))[0]; if ($fn) { . ([scriptblock]::Create($fn.Extent.Text)) } }
    $IniName = 'launcher.ini'
    function Test-SavedModeChoice([hashtable]$Ini) { ($Ini['mode'] -in '1','2','3','4','5','6','7','9','16') -and ($Ini['mode'] -ne '3' -or $Ini['mode_chosen'] -eq '1') }
    $mkPlace = {
        param([string]$Tag)
        $h = Join-Path $root $Tag
        @{ Trouble = ''; Data = "$h\data-native"; Home = $h; ClassicData = "$h\data"; ClassicIni = "$h\data\$NativeTitle\settings.ini"; ClassicLines = "$h\victory-settings.txt"; ClassicCache = "$h\cache"; Title = "$h\data-native\$NativeTitle"; Cache = "$h\cache-native" }
    }
    $p0 = & $mkPlace 'fresh0'
    Test-That (Test-FreshVisualStart @{} "$root\fresh0\repo-vs.txt" $p0 @{} @{}) 'brand-new install is fresh'
    Put "$root\fresh0\repo-vs.txt" "XIAOHU_ENGINE=native`r`nXIAOHU_LANGUAGE=de`r`n"
    Test-That (Test-FreshVisualStart @{} "$root\fresh0\repo-vs.txt" $p0 @{} @{}) 'fresh install switching only Engine/Language stays fresh'
    $pRun2 = & $mkPlace 'run2'; Put "$($pRun2.ClassicData)\$NativeTitle\saves\s1" 'save'; Put "$($pRun2.Home)\logs\game.log" 'log'
    Test-That (Test-FreshVisualStart @{ start_vis = '1' } '' $pRun2 @{} @{}) 'new 4.1.1 player on Run 2 (start_vis=1) stays fresh'
    Test-That (-not (Test-FreshVisualStart @{ start_vis = '1'; mode = '3'; mode_chosen = '1' } '' $pRun2 @{} @{})) 'player who clicked Mode 3 manually is no longer fresh'
    Test-That (-not (Test-FreshVisualStart @{ wish = 'skipped' } '' (& $mkPlace 'old1') @{} @{})) 'existing player with wish=skipped is NOT fresh'
    Test-That (-not (Test-FreshVisualStart @{ native_told = '1' } '' (& $mkPlace 'old2') @{} @{})) 'existing Native player (native_told) is NOT fresh'
    Test-That (-not (Test-FreshVisualStart @{ render_scale = 'high' } '' (& $mkPlace 'old3') @{} @{})) 'existing player with render_scale=high is NOT fresh'
    foreach ($k in 'mode_undo_mode', 'weak_cpu_offer', 'native_offer') { Test-That (-not (Test-FreshVisualStart @{ $k = 'x' } '' (& $mkPlace "old-$k") @{} @{})) "a player whose launcher.ini has $k is not a new one" }
    Test-That (-not (Test-FreshVisualStart @{} '' $null @{} @{})) 'folders that cannot be made out: nobody is new'
    $pBad = & $mkPlace 'trouble'; $pBad.Trouble = 'a folder is not there'; Test-That (-not (Test-FreshVisualStart @{} '' $pBad @{} @{})) 'nor with trouble in them'
    foreach ($c in @('playthrough', "data\$NativeTitle\playthroughs\p1\$NativeTitle\saves\u\s\SARC0000\v1\0"), @('early', 'data\00000000\saves\u\s\SARC0000\v1\0'), @('native', "data-native\$NativeTitle\saves\u\s\SARC0000\v1\0"), @('shaders', 'cache\pipelines\created-pipelines.bin')) {
        $pOld = & $mkPlace "played-$($c[0])"; Put (Join-Path $pOld.Home $c[1]) 'x'
        Test-That (-not (Test-FreshVisualStart @{} '' $pOld @{} @{})) "a player of 4.1.0 who never clicked a mode keeps the picture: $($c[0])"
    }
    # The first question: no answer and "Balanced" keep the values, "More fps" does not, and "Better picture" never draws less.
    $pAsk = & $mkPlace 'ask'
    Test-That ((Test-FreshVisualStart @{ start_vis = '1'; wish = 'balanced' } '' $pAsk @{} @{}) -and (Test-FreshVisualStart @{ start_vis = '1'; wish = 'skipped' } '' $pAsk @{} @{}) -and -not (Test-FreshVisualStart @{ start_vis = '1'; wish = 'fps' } '' $pAsk @{} @{})) 'the answers and the values agree'
    $pcOf = { param($gpu, $mb, $rec, $high, $noRays) $x = ConvertTo-WishPc @{ GpuName = $gpu; CardMB = [int64]$mb; RamMB = [int64]32600; Cpu = @{ Name = 'AMD Ryzen 7 5700X'; Cores = 8; Threads = 16 }; NoDlss = $false; AmdFsr4 = $false; IsGtx16 = $false; IsIntel = $false; NeedsHags = $true; Hags = 'on' } $rec; $x.StartHigh = $high; $x.NoRays = $noRays; $x }
    $free = New-WishState @() @{}
    $sets = foreach ($c in @('fps', '1', $false, $true), @('fps', '3', $true, $false), @('balanced', '1', $false, $true), @('balanced', '3', $true, $false), @('picture', '3', $true, $false), @('picture', '3', $false, $false), @('picture', '1', $false, $true)) {
        $w = Get-WishPlan $c[0] (& $pcOf 'NVIDIA GeForce RTX 5070' 11944 $c[1] $c[2] $c[3]) $free; "$($w.Mode):" + (@($w.Set.Keys | ForEach-Object { "$_=$($w.Set[$_])" }) -join ',')
    }
    Test-That (($sets -join ' ') -ceq '3:mode=3,scale=performance,rt=0,cap=60 3:scale=performance,rt=0,cap=60 1: 3: 3: 3:scale=quality 1:rt=1') "what an answer sets for a new player with an RTX 5070 ($($sets -join ' '))"
    $own = Get-WishRowState 'scale' (New-WishState @() @{ render_scale = 'high'; start_vis = '1' }); $hand = Get-WishRowState 'scale' (New-WishState @() @{ render_scale = 'high'; start_vis = '1'; render_scale_chosen = '1' }); $old = Get-WishRowState 'scale' (New-WishState @() @{ render_scale = 'high' })
    Test-That ("$($own.Who)/$($hand.Who)/$($old.Who)" -ceq 'none/hand/hand' -and (Test-FirstWishDue (New-WishState @() @{ render_scale = 'high'; start_vis = '1' }))) 'the scale the launcher began with is no choice of the player'
    # "Better picture" and back: launcher.ini and the settings are as they were.
    $bpDir = Join-Path $root 'better'; [void][IO.Directory]::CreateDirectory($bpDir); $bpSet = Join-Path $bpDir 'victory-settings.txt'; Put $bpSet "# mine`r`nVICTORY_REFLEX=boost`r`n"
    foreach ($was in @(@{}, @{ mode = '3'; mode_chosen = '1'; own = '' }, @{ mode = '7'; mode_chosen = '1' })) {
        Write-LauncherIni $bpDir $was; $a = Read-LauncherIni $bpDir; $b0 = [IO.File]::ReadAllText($bpSet)
        Save-WishChanges $bpSet $bpDir ([ordered]@{ mode = '1' }) '' 'how'; $mid = Read-LauncherIni $bpDir; $left = Undo-WishChanges $bpSet $bpDir; $z = Read-LauncherIni $bpDir
        $f = { param($h) @($h.Keys | Where-Object { "$($h[$_])" } | Sort-Object | ForEach-Object { "$_=$($h[$_])" }) -join ',' }
        Test-That ($mid['mode'] -eq '1' -and -not @($left).Count -and (& $f $a) -ceq (& $f $z) -and [IO.File]::ReadAllText($bpSet) -ceq $b0) "Better picture and Undo: as before ($(& $f $a) / $(& $f $z))"
    }
    $pZip = & $mkPlace 'zip-upgrade'; Put "$($pZip.ClassicData)\$NativeTitle\saves\s1" 'save'
    Test-That (-not (Test-FreshVisualStart @{} '' $pZip @{} @{})) 'existing player extracted to new folder (Classic saves exist) is NOT fresh'
    $pZipNat = & $mkPlace 'zip-nat'; Put "$($pZipNat.Title)\settings.ini" "resolution = 1920x1080`r`n"
    Test-That (-not (Test-FreshVisualStart @{} '' $pZipNat @{} @{})) 'existing player extracted to new folder (Native settings.ini exists) is NOT fresh'
    $pZipLog = & $mkPlace 'zip-log'; Put "$($pZipLog.Home)\logs\victory.log" 'log'
    Test-That (-not (Test-FreshVisualStart @{} '' $pZipLog @{} @{})) 'existing player extracted to new folder (logs exist) is NOT fresh'
    $pSet = & $mkPlace 'old-vs'; Put "$root\old-vs\vs.txt" "XIAOHU_HW_RT=1`r`n"
    Test-That (-not (Test-FreshVisualStart @{} "$root\old-vs\vs.txt" $pSet @{} @{})) 'player with picture setting in victory-settings.txt is NOT fresh'
    Test-That (-not (Test-FreshVisualStart @{} '' (& $mkPlace 'env') @{} @{ XIAOHU_RESOLUTION = '1920x1080' })) 'player with env visual override is NOT fresh'

    # 6. Get-BetterPictureOffer for existing players & all 11 locales.
    $plan4080 = Get-StartVisualPlan 32768 'NVIDIA GeForce RTX 4080' 16384 3840 2160 $false
    $plan5090 = Get-StartVisualPlan 32768 'NVIDIA GeForce RTX 5090' 32607 3840 2160 $false
    $plan4070_1080 = Get-StartVisualPlan 32768 'NVIDIA GeForce RTX 4070' 12282 1920 1080 $false
    $plan4060 = Get-StartVisualPlan 32768 'NVIDIA GeForce RTX 4060' 8192 2560 1440 $false
    $pClean = & $mkPlace 'offer-clean'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'classic' $false @{} @{} $pClean 'NVIDIA GeForce RTX 4080' 'en')) 'no offer with Classic, where the processor would pay'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'native' $false @{} @{} $pClean 'NVIDIA GeForce RTX 4080' 'en' 'cpu')) 'no offer behind a session the processor held back'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'native' $false @{ wish = 'fps' } @{} $pClean 'NVIDIA GeForce RTX 4080' 'en')) 'no offer to a player who asked for more fps'
    $o1 = Get-BetterPictureOffer '3' $plan4080 'native' $false @{} @{} $pClean 'NVIDIA GeForce RTX 4080' 'en'
    Test-That ($null -ne $o1 -and $o1.TargetMode -eq '1' -and $o1.Text -match 'mode 1' -and $o1.Button -eq 'Better picture') "existing RTX 4080 on Mode 3 gets Mode 1 offer ($($o1.Text))"
    $o5090 = Get-BetterPictureOffer '1' $plan5090 'native' $false @{} @{} $pClean 'NVIDIA GeForce RTX 5090' 'en'
    Test-That ($null -ne $o5090 -and $o5090.NativeSize -eq '3840x2160' -and $o5090.Text -match '2160p') "existing RTX 5090 on Mode 1 Native 4K gets 2160p offer ($($o5090.Text))"
    $o4070 = Get-BetterPictureOffer '3' $plan4070_1080 'native' $false @{} @{} $pClean 'NVIDIA GeForce RTX 4070' 'en'
    Test-That ($null -ne $o4070 -and $o4070.TargetMode -eq '9' -and $o4070.Text -match 'RTX 4070') "existing RTX 4070 on Mode 3 1080p gets Mode 9 offer ($($o4070.Text))"
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4060 'native' $false @{} @{} $pClean 'NVIDIA GeForce RTX 4060' 'en')) '8 GB card gets no Better picture offer'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'native' $true @{} @{} $pClean 'NVIDIA GeForce RTX 4080' 'en')) 'fresh player gets no Better picture offer'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'native' $false @{ better_pic_dismissed = '1' } @{} $pClean 'NVIDIA GeForce RTX 4080' 'en')) 'dismissed offer stays hidden'
    Test-That ($null -eq (Get-BetterPictureOffer '3' $plan4080 'native' $false @{} @{ XIAOHU_RESOLUTION = '1920x1080' } $pClean 'NVIDIA GeForce RTX 4080' 'en')) 'custom F1/file resolution hides offer'

    # Taken, played and undone: the mark of the offer outlives PLAY, so that "Undo" finds it, and nobody with saves becomes a new player.
    $pUndo = & $mkPlace 'offer-undone'; [void][IO.Directory]::CreateDirectory($pUndo.ClassicData); [IO.File]::WriteAllText((Join-Path $pUndo.ClassicData 'a'), 'x')
    $guiText = [IO.File]::ReadAllText((Join-Path $tree 'scripts\launcher-gui.ps1'))
    Test-That (-not (Test-FreshVisualStart @{ start_vis = 'offer'; wish = 'skipped' } '' $pUndo @{} @{}) -and $guiText.Contains('if ($useStartVis -and -not $tookOffer) { Save-StartVisMark ''1'' }') -and -not $guiText.Contains('if ($useStartVis) { Save-StartVisMark')) 'PLAY leaves the mark of an offer that was taken as it is'

    # Verify all 11 locale files have every reused key non-empty.
    $reusedKeys = @('launcher.wish.picture', 'launcher.wish.o_mode_1', 'launcher.wish.w_picture', 'launcher.native.size_larger', 'launcher.native.close')
    foreach ($lf in (Get-ChildItem -LiteralPath (Join-Path $tree 'locales') -Filter '*.json')) {
        $j = (Get-Content -LiteralPath $lf.FullName -Raw -Encoding UTF8 | ConvertFrom-Json).messages
        $miss = @($reusedKeys | Where-Object { -not $j.PSObject.Properties[$_] -or -not "$($j.$_)".Trim() })
        Test-That ($miss.Count -eq 0) "locale $($lf.Name) has all reused keys"
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}
Write-Host "start-visuals: $($script:count - $script:fails) of $($script:count) ok"
exit $(if ($script:fails) { 1 } else { 0 })
