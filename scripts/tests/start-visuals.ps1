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
        ,@('RTX 5060 Ti 8GB 1440p', 32768, 'NVIDIA GeForce RTX 5060 Ti', 8151, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        # 10-12 GB entry / Radeon / laptop -> careful Mode 3 Series S 1080p Balanced (RTX 3080 10 GB keeps Mode 9)
        ,@('RTX 3060 12GB 1440p', 32768, 'NVIDIA GeForce RTX 3060', 12288, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 2080 Ti 11GB 1440p', 32768, 'NVIDIA GeForce RTX 2080 Ti', 11048, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 2060 12GB 1080p', 32768, 'NVIDIA GeForce RTX 2060', 12288, $s1080, $false, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 3080 10GB 1440p', 32768, 'NVIDIA GeForce RTX 3080', 10240, $s1440, $false, '9', '', 'balanced', '0.2', $true)
        ,@('RX 6700 XT 12GB 1440p', 32768, 'AMD Radeon RX 6700 XT', 12272, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 6750 XT 12GB 1440p', 32768, 'AMD Radeon RX 6750 XT', 12272, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 4080 Laptop 12GB 1440p', 32768, 'NVIDIA GeForce RTX 4080 Laptop GPU', 12288, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('RTX 5080 Laptop 16GB 1440p', 32768, 'NVIDIA GeForce RTX 5080 Laptop GPU', 16384, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('an unknown card', 32768, 'NVIDIA RTX A4000', 16376, $s1440, $false, '3', '', 'balanced', '0.2', $false)
        ,@('the graphics unit of a processor with much memory', 65536, 'AMD Radeon 780M Graphics', 16384, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 6800M laptop', 32768, 'AMD Radeon RX 6800M', 12272, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 6950 XT 16GB 1440p', 32768, 'AMD Radeon RX 6950 XT', 16368, $s1440, $true, '9', '', 'balanced', '0.2', $true)
        ,@('RX 7800 XT', 32768, 'AMD Radeon RX 7800 XT', 16368, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 7900 XTX', 32768, 'AMD Radeon RX 7900 XTX', 24560, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 9060 XT', 32768, 'AMD Radeon RX 9060 XT', 16304, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        ,@('RX 9070 XT', 32768, 'AMD Radeon RX 9070 XT', 16304, $s1440, $true, '3', '', 'balanced', '0.2', $false)
        # Fast desktop 12 GB (3080 Ti, 4070, 5070)
        ,@('RTX 3080 Ti 1080p', 32768, 'NVIDIA GeForce RTX 3080 Ti', 12288, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 3080 Ti 1440p', 32768, 'NVIDIA GeForce RTX 3080 Ti', 12288, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 4070 1080p', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s1080, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 4070 1440p', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 4070 4K', 32768, 'NVIDIA GeForce RTX 4070', 12282, $s4k, $false, '1', '', 'balanced', '0.2', $true)
        ,@('RTX 5070 3440x1440', 32768, 'NVIDIA GeForce RTX 5070', 11944, $suw, $false, '9', '', 'balanced', '0.2', $true)
        ,@('RTX 5070 1440p', 32768, 'NVIDIA GeForce RTX 5070', 11944, $s1440, $false, '1', '', 'balanced', '0.2', $true)
        # 16 GB mid (4060 Ti / 5060 Ti 16 GB)
        ,@('RTX 4060 Ti 16GB 1440p', 32768, 'NVIDIA GeForce RTX 4060 Ti', 16380, $s1440, $false, '9', '', 'quality', '0.2', $true)
        ,@('RTX 5060 Ti 16GB 1080p', 32768, 'NVIDIA GeForce RTX 5060 Ti', 16311, $s1080, $false, '9', '', 'quality', '0.2', $true)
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

    # 4b. Per-card Native presets across the 9 audited player profiles (card x VRAM x screen Hz x RAM x dual-GPU laptop).
    # (1) RTX 5060 Ti 16 GB at 1080p: Series X 1080p Quality (no 1440p supersampling), rays off, FG on >=85 Hz / off 60 Hz.
    $p5060ti144 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 5060 Ti' 16311 1920 1080 $false 144
    $p5060ti60 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 5060 Ti' 16311 1920 1080 $false 60
    $l5060ti144 = Get-NativePlayLine $p5060ti144.Mode 'medium' 16311 32768 '' '' $p5060ti144.NativeSize $false $p5060ti144.NativeScale $p5060ti144.NativeSharpen -AllowSizeOnMode1 -NoRays:(Test-StartNoRays 16311 $p5060ti144) -NoFg:$p5060ti144.NoFg
    $l5060ti60 = Get-NativePlayLine $p5060ti60.Mode 'medium' 16311 32768 '' '' $p5060ti60.NativeSize $false $p5060ti60.NativeScale $p5060ti60.NativeSharpen -AllowSizeOnMode1 -NoRays:(Test-StartNoRays 16311 $p5060ti60) -NoFg:$p5060ti60.NoFg
    Test-That ($p5060ti144.Mode -eq '9' -and $p5060ti144.NativeSize -ceq '' -and $p5060ti144.NativeScale -ceq 'quality' -and $p5060ti144.NoRays -and (Test-StartNoRays 16311 $p5060ti144) -and (Get-RtDefault 'native' 'NVIDIA GeForce RTX 5060 Ti' 16311 '9' $true) -eq 'off' -and -not $p5060ti144.NoFg -and $p5060ti60.NoFg -and $l5060ti144 -like 'console=series-x;resolution=1920x1080;upscaler_mode=quality;frame_generation=2x;ray_tracing=off;*' -and $l5060ti60 -like '*;frame_generation=off;ray_tracing=off;*') "RTX 5060 Ti 16 GB 1080p preset (144Hz=$l5060ti144 | 60Hz=$l5060ti60)"

    # (2) RTX 3060 12 GB: Series S 1080p Balanced, rays off, FG off, DLSS model E.
    $p3060 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 3060' 12288 2560 1440 $false 144
    $l3060 = Get-NativePlayLine $p3060.Mode 'medium' 12288 32768 '' (Get-NativeDlssModel 'NVIDIA GeForce RTX 3060') '' $false $p3060.NativeScale $p3060.NativeSharpen -NoRays:(Test-StartNoRays 12288 $p3060) -NoFg:$p3060.NoFg
    Test-That ($p3060.Mode -eq '3' -and -not $p3060.CanUpgrade -and $p3060.NoRays -and $p3060.NoFg -and $l3060 -ceq 'console=series-s;resolution=1920x1080;upscaler_mode=balanced;frame_generation=off;ray_tracing=off;dlss_preset=e;upscaler_sharpening=0.2') "RTX 3060 12 GB starts Series S 1080p without rays/FG ($l3060)"

    # (3) 8 GB card at 1440p (RTX 5060 Ti 8 GB & RTX 3070 8 GB): Series S 1080p Balanced, rays off, FG off (never 1440p).
    $p5060_8 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 5060 Ti' 8151 2560 1440 $false 144
    $p3070_8 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 3070' 8192 2560 1440 $false 144
    $l5060_8 = Get-NativePlayLine $p5060_8.Mode 'medium' 8151 32768 '' '' '' $false $p5060_8.NativeScale $p5060_8.NativeSharpen -NoRays:(Test-StartNoRays 8151 $p5060_8) -NoFg:$p5060_8.NoFg
    Test-That ($p5060_8.Mode -eq '3' -and $p5060_8.NoRays -and $p5060_8.NoFg -and -not $p5060_8.CanUpgrade -and $p3070_8.Mode -eq '3' -and $p3070_8.NoRays -and $p3070_8.NoFg -and $l5060_8 -ceq 'console=series-s;resolution=1920x1080;upscaler_mode=balanced;frame_generation=off;ray_tracing=off;upscaler_sharpening=0.2') "8 GB card at 1440p stays Series S 1080p without rays/FG ($l5060_8)"

    # (4) RTX 4070 on 60 Hz (and 59 Hz) vs 144 Hz screen (1440p and 1080p).
    $p4070_1440_60 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 2560 1440 $false 60
    $p4070_1440_59 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 2560 1440 $false 59
    $p4070_1440_144 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 2560 1440 $false 144
    $p4070_1080_60 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 1920 1080 $false 60
    $p4070_1080_144 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 1920 1080 $false 144
    $l4070_60 = Get-NativePlayLine $p4070_1440_60.Mode 'medium' 12282 32768 '' '' '' $false $p4070_1440_60.NativeScale $p4070_1440_60.NativeSharpen -AllowSizeOnMode1 -NoRays:(Test-StartNoRays 12282 $p4070_1440_60) -NoFg:$p4070_1440_60.NoFg
    $l4070_144 = Get-NativePlayLine $p4070_1440_144.Mode 'medium' 12282 32768 '' '' '' $false $p4070_1440_144.NativeScale $p4070_1440_144.NativeSharpen -AllowSizeOnMode1 -NoRays:(Test-StartNoRays 12282 $p4070_1440_144) -NoFg:$p4070_1440_144.NoFg
    Test-That ($p4070_1440_60.Mode -eq '1' -and $p4070_1440_60.NoRays -and $p4070_1440_60.NoFg -and $p4070_1440_59.NoFg -and $p4070_1440_144.Mode -eq '1' -and $p4070_1440_144.NoRays -and -not $p4070_1440_144.NoFg -and $p4070_1080_60.Mode -eq '9' -and $p4070_1080_60.NoFg -and $p4070_1080_144.Mode -eq '9' -and -not $p4070_1080_144.NoFg -and $l4070_60 -ceq 'console=series-x;resolution=2560x1440;upscaler_mode=balanced;frame_generation=off;ray_tracing=off;upscaler_sharpening=0.2' -and $l4070_144 -ceq 'console=series-x;resolution=2560x1440;upscaler_mode=balanced;frame_generation=2x;ray_tracing=off;upscaler_sharpening=0.2') "RTX 4070 60Hz leaves FG off and 144Hz keeps 2x (60Hz=$l4070_60 | 144Hz=$l4070_144)"

    # (5) RX 6700 XT & (6) RX 9070 XT: careful Series S 1080p Balanced, FSR, rays off, FG off.
    $p6700 = Get-NativeCardPreset 32768 'AMD Radeon RX 6700 XT' 12272 2560 1440 $true 144
    $p9070 = Get-NativeCardPreset 32768 'AMD Radeon RX 9070 XT' 16304 2560 1440 $true 144
    $l6700 = Get-NativePlayLine $p6700.Mode 'medium' 12272 32768 '' '' '' $true $p6700.NativeScale $p6700.NativeSharpen -NoRays:(Test-StartNoRays 12272 $p6700) -NoFg:$p6700.NoFg
    $l9070 = Get-NativePlayLine $p9070.Mode 'medium' 16304 32768 '' '' '' $true $p9070.NativeScale $p9070.NativeSharpen -NoRays:(Test-StartNoRays 16304 $p9070) -NoFg:$p9070.NoFg
    Test-That ($p6700.Mode -eq '3' -and $p6700.NoRays -and $p6700.NoFg -and -not $p6700.CanUpgrade -and $p9070.Mode -eq '3' -and $p9070.NoRays -and $p9070.NoFg -and -not $p9070.CanUpgrade -and $l6700 -like '*;upscaler=fsr;*' -and $l6700 -like '*;frame_generation=off;ray_tracing=off;*' -and $l9070 -ceq $l6700) "RX 6700 XT and RX 9070 XT start carefully on Series S FSR without rays/FG ($l9070)"

    # (7) Laptop with two graphics cards (iGPU on display + discrete NVIDIA or Radeon Laptop GPU): dGPU selected, env_adapter named, careful Mode 3 / NoRays / NoFg.
    $lapNvBest = Select-BestCard @(
        [pscustomobject]@{ Name = 'AMD Radeon(TM) 780M Graphics'; DedicatedMB = 4096; DriverVersion = '31.0'; HasMonitor = $true },
        [pscustomobject]@{ Name = 'NVIDIA GeForce RTX 5080 Laptop GPU'; DedicatedMB = 16384; DriverVersion = '32.0'; HasMonitor = $false }
    )
    $lapNvPc = Complete-NativePc @{ Cards = @(@{ Name = 'AMD Radeon(TM) 780M Graphics'; MB = [int64]4096 }, @{ Name = 'NVIDIA GeForce RTX 5080 Laptop GPU'; MB = [int64]16384 }); Named = ''; AnyCard = $false }
    $lapNvCard = Select-NativeCard $lapNvPc
    $lapNvName = Get-NativeCardToName $lapNvPc $lapNvCard
    $pLapNv = Get-NativeCardPreset 32768 $lapNvBest.Name $lapNvBest.DedicatedMB 2560 1440 $false 165
    $lLapNv = Get-NativePlayLine $pLapNv.Mode 'medium' $lapNvCard.MB 32768 $lapNvName '' '' $false $pLapNv.NativeScale $pLapNv.NativeSharpen -NoRays:(Test-StartNoRays $lapNvCard.MB $pLapNv) -NoFg:$pLapNv.NoFg
    $lapAmdBest = Select-BestCard @(
        [pscustomobject]@{ Name = 'Intel(R) UHD Graphics'; DedicatedMB = 128; DriverVersion = '31.0'; HasMonitor = $true },
        [pscustomobject]@{ Name = 'AMD Radeon RX 6800M'; DedicatedMB = 12272; DriverVersion = '32.0'; HasMonitor = $false }
    )
    $lapAmdPc = Complete-NativePc @{ Cards = @(@{ Name = 'Intel(R) UHD Graphics'; MB = [int64]128 }, @{ Name = 'AMD Radeon RX 6800M'; MB = [int64]12272 }); Named = ''; AnyCard = $false }
    $lapAmdCard = Select-NativeCard $lapAmdPc
    $lapAmdName = Get-NativeCardToName $lapAmdPc $lapAmdCard
    $pLapAmd = Get-NativeCardPreset 32768 $lapAmdBest.Name $lapAmdBest.DedicatedMB 2560 1440 ([bool]$lapAmdPc.Radeon) 165
    $lLapAmd = Get-NativePlayLine $pLapAmd.Mode 'medium' $lapAmdCard.MB 32768 $lapAmdName '' '' ([bool]$lapAmdPc.Radeon) $pLapAmd.NativeScale $pLapAmd.NativeSharpen -NoRays:(Test-StartNoRays $lapAmdCard.MB $pLapAmd) -NoFg:$pLapAmd.NoFg
    Test-That ($lapNvBest.Name -eq 'NVIDIA GeForce RTX 5080 Laptop GPU' -and $lapNvBest.ScreenOn -eq 'AMD Radeon(TM) 780M Graphics' -and $lapNvName -eq 'NVIDIA GeForce RTX 5080 Laptop GPU' -and $pLapNv.Mode -eq '3' -and $pLapNv.NoRays -and $pLapNv.NoFg -and $lLapNv -like '*;frame_generation=off;ray_tracing=off;*;env_adapter=NVIDIA GeForce RTX 5080 Laptop GPU' -and $lapAmdBest.Name -eq 'AMD Radeon RX 6800M' -and $lapAmdPc.Radeon -and $lapAmdName -eq 'AMD Radeon RX 6800M' -and $pLapAmd.Mode -eq '3' -and $pLapAmd.NoRays -and $pLapAmd.NoFg -and $lLapAmd -like '*;upscaler=fsr;*;env_adapter=AMD Radeon RX 6800M') "dual-GPU laptops pick dGPU, pass env_adapter, and stay careful Mode 3 without rays/FG"

    # (8) 16 GB system RAM overrides even flagship 4K 144 Hz cards to Mode 16 without rays or FG.
    $pRam16 = Get-NativeCardPreset 16282 'NVIDIA GeForce RTX 5090' 32607 3840 2160 $false 144
    $lRam16 = Get-NativePlayLine $pRam16.Mode 'medium' 32607 16282 '' '' $pRam16.NativeSize $false $pRam16.NativeScale $pRam16.NativeSharpen -NoRays:(Test-StartNoRays 32607 $pRam16) -NoFg:$pRam16.NoFg
    Test-That ($pRam16.Mode -eq '16' -and -not $pRam16.CanUpgrade -and $pRam16.NoRays -and $pRam16.NoFg -and $lRam16 -ceq 'console=series-s;resolution=1920x1080;upscaler_mode=balanced;frame_generation=off;ray_tracing=off;launcher_ram16_profile=1;upscaler_sharpening=0.2') "16 GB RAM overrides to Mode 16 without rays or FG ($lRam16)"

    # Also verify fast16/flagship 60 Hz NoFg vs 144 Hz FG, and RTX 2080 Ti / RTX 3090 NoRays+NoFg.
    $p5080 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 5080' 16303 2560 1440 $false 144
    $p5080_60 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 5080' 16303 2560 1440 $false 60
    $p2080ti = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 2080 Ti' 11048 2560 1440 $false 144
    $p3090 = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 3090' 24576 2560 1440 $false 144
    Test-That (-not $p5080.NoRays -and -not $p5080.NoFg -and $p5080_60.NoFg -and $p2080ti.Mode -eq '3' -and $p2080ti.NoRays -and $p2080ti.NoFg -and $p3090.Mode -eq '1' -and $p3090.NoRays -and $p3090.NoFg) "fast16 60Hz NoFg, RTX 2080 Ti careful Mode 3, RTX 3090 NoRays+NoFg"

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

    # 7. Returning player who chose a mode by hand (and returning player on default Mode 3): nothing switches their mode by itself.
    $retFn = @($gui.FindAll({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -in 'Update-StartVisuals', 'Get-RecommendedMode' }, $true))
    foreach ($fn in $retFn) { . ([scriptblock]::Create($fn.Extent.Text)) }
    $script:ModeIds = @('1','2','3','4','5','6','7','9','16')
    $script:RenderScaleSelected = ''
    function Select-RenderScale([string]$S) { $script:RenderScaleSelected = $S }
    $script:SettingsDir = Join-Path $root 'ret-hand'; [void][IO.Directory]::CreateDirectory($script:SettingsDir)
    Write-LauncherIni $script:SettingsDir @{ mode = '2'; mode_chosen = '1' }
    $retIni = Read-LauncherIni $script:SettingsDir
    $script:Readings = @{ RamMB = [int64]32768; GpuName = 'NVIDIA GeForce RTX 4080'; CardMB = [int64]16384; PhysicalCores = 8 }
    $script:StartVisualPlan = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4080' 16384 2560 1440 $false 144
    $script:IsFreshVisualStart = Test-FreshVisualStart $retIni '' $pUndo @{} @{}
    $script:Mode = '2'; $script:ModeSaved = Test-SavedModeChoice $retIni; $script:ModeFromUser = $false
    $script:RenderScaleChangedInSession = $false; $script:RenderScaleSelected = ''
    $script:Engine = 'native'; Update-StartVisuals
    $recNative = $script:Recommended; $modeAfterNative = $script:Mode; $scaleAfterNative = $script:RenderScaleSelected
    $script:Engine = 'classic'; Update-StartVisuals
    $recClassic = $script:Recommended; $modeAfterClassic = $script:Mode; $scaleAfterClassic = $script:RenderScaleSelected
    Test-That (-not $script:IsFreshVisualStart -and $script:ModeSaved -and $recNative -eq '1' -and $recClassic -eq '3' -and $modeAfterNative -eq '2' -and $modeAfterClassic -eq '2' -and $scaleAfterNative -eq '' -and $scaleAfterClassic -eq '') "returning player with hand-chosen Mode 2 keeps Mode 2 and RenderScale while Recommended updates (nat=$recNative cls=$recClassic mode=$modeAfterNative)"
    # 8. The launcher's own lines of Start-NativeGame, run for players of every kind: nobody who played before starts with anything else than then.
    $startFn = $gui.Find({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -eq 'Start-NativeGame' }, $true)
    $startDo = foreach ($n in '$natHz', '$natPlan', '$useStartVis', '$natSize', '$natScale', '$natSharp') { @($startFn.FindAll({ param($x) $x -is [Management.Automation.Language.AssignmentStatementAst] -and $x.Left.Extent.Text -eq $n }, $true))[0].Extent.Text }
    $startDo += $startFn.Find({ param($x) $x -is [Management.Automation.Language.CommandAst] -and $x.GetCommandName() -eq 'Get-NativePlayLine' }, $true).Extent.Text
    $startDo = [scriptblock]::Create($startDo -join "`n")
    $startHz = 144
    function Get-ScreenHz { $startHz }
    $script:RenderScale = 'medium'; $script:Nat = @{ Radeon = $false }; $script:ModeFromUser = $false
    $lineOf = {
        param([string]$Gpu, [int]$MB, [int]$Hz, [string]$Mode, [hashtable]$Ini, [bool]$Fresh)
        $startHz = $Hz; $natPro = $null; $lIniNat = $Ini
        $script:Mode = $Mode; $script:IsFreshVisualStart = $Fresh; $script:ModeSaved = Test-SavedModeChoice $Ini; $script:Nat.Radeon = [bool](Test-AmdCard $Gpu)
        $r = @{ RamMB = [int64]32768; CardName = $Gpu; CardMB = [int64]$MB; ScreenW = 2560; ScreenH = 1440; Card = ''; Model = ''; Size = '' }
        . $startDo
    }
    $x1440 = 'console=series-x;resolution=2560x1440;upscaler_mode'; $x1080 = 'console=series-x;resolution=1920x1080;upscaler_mode'; $s1080p = 'console=series-s;resolution=1920x1080;upscaler_mode'
    foreach ($c in @(
            # (Began with 4.1.1 to 4.2.1: start_vis alone. The lines are those of 4.2.1.)
            @('NVIDIA GeForce RTX 3060', 12288, 144, '9', @{ start_vis = '1' }, $true, "$x1080=balanced;frame_generation=2x;ray_tracing=off;upscaler_sharpening=0.2"),
            @('AMD Radeon RX 6700 XT', 12272, 60, '9', @{ start_vis = '1' }, $true, "$x1080=balanced;frame_generation=off;ray_tracing=off;upscaler=fsr;upscaler_sharpening=0.2"),
            @('NVIDIA GeForce RTX 4060', 8188, 60, '3', @{ start_vis = '1' }, $true, "$s1080p=balanced;frame_generation=2x;ray_tracing=off"),
            @('NVIDIA GeForce RTX 5080 Laptop GPU', 16303, 144, '3', @{ start_vis = '1' }, $true, "$s1080p=balanced;frame_generation=2x"),
            @('NVIDIA GeForce RTX 4070', 12282, 60, '1', @{ start_vis = '1' }, $true, "$x1440=balanced;frame_generation=2x;ray_tracing=off;upscaler_sharpening=0.2"),
            @('NVIDIA GeForce RTX 5060 Ti', 16311, 144, '9', @{ start_vis = 'offer'; mode = '9'; mode_chosen = '1' }, $false, "$x1080=quality;frame_generation=2x;upscaler_sharpening=0.2"),
            @('NVIDIA GeForce RTX 4080', 16384, 60, '1', @{ start_vis = '1'; mode = '1'; mode_chosen = '1' }, $false, "$x1440=quality;frame_generation=2x;upscaler_sharpening=0.2"),
            # (No mark: a mode by hand, or none.)
            @('NVIDIA GeForce RTX 4070', 12282, 60, '1', @{ mode = '1'; mode_chosen = '1' }, $false, "$x1440=balanced;frame_generation=2x"),
            @('NVIDIA GeForce RTX 3060', 12288, 60, '3', @{ native_told = '1' }, $false, "$s1080p=balanced;frame_generation=2x"),
            # (New, or the preset was clicked.)
            @('NVIDIA GeForce RTX 4070', 12282, 60, '1', @{}, $true, "$x1440=balanced;frame_generation=off;ray_tracing=off;upscaler_sharpening=0.2"),
            @('NVIDIA GeForce RTX 5060 Ti', 16311, 144, '9', @{ start_vis = '1'; start_plan = '2' }, $true, "$x1080=quality;frame_generation=2x;ray_tracing=off;upscaler_sharpening=0.2"),
            @('NVIDIA GeForce RTX 3060', 12288, 144, '3', @{ start_vis = 'offer'; start_plan = '2'; mode = '3'; mode_chosen = '1' }, $false, "$s1080p=balanced;frame_generation=off;ray_tracing=off;upscaler_sharpening=0.2"))) {
        $got = & $lineOf $c[0] $c[1] $c[2] $c[3] $c[4] $c[5]
        Test-That ($got -ceq $c[6]) "$($c[0]) at $($c[2]) Hz, mode $($c[3]), $(@($c[4].Keys | Sort-Object | ForEach-Object { "$_=$($c[4][$_])" }) -join ' '): $got"
    }
    $noMB = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 3080' 0 2560 1440 $false 144
    Test-That ($noMB.Mode -eq '3' -and $noMB.NoRays -and $noMB.NoFg) 'a card whose memory could not be read begins with mode 3, without rays and generated frames'

    # 9. The mode nobody clicked, what "Choose for me" goes by, and the marks.
    foreach ($n in 'Get-UnchosenMode', 'Get-SixtyMode', 'Save-StartVisMark', 'Update-AfterAsk', 'Get-AskPc', 'Invoke-UseRecommended', 'Get-F1RtDefault', 'Get-PlayScalePercent') { . ([scriptblock]::Create($gui.Find({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -eq $n }, $true).Extent.Text)) }
    $autoWas = $env:XIAOHU_AUTO_PROFILE
    try {
        $env:XIAOHU_AUTO_PROFILE = ''
        $modes = foreach ($c in @('native', '1', $false), @('native', '1', $true), @('native', '16', $false), @('classic', '3', $false), @('native', '', $false)) { $script:Engine = $c[0]; $script:Recommended = $c[1]; $script:IsFreshVisualStart = $c[2]; Get-UnchosenMode }
        $env:XIAOHU_AUTO_PROFILE = '1'; $script:Engine = 'native'; $script:Recommended = '9'; $script:IsFreshVisualStart = $false
        Test-That (($modes -join ' ') -ceq '3 1 16 3 3' -and (Get-UnchosenMode) -eq '9') "the mode of a start where nobody clicked one ($($modes -join ' '))"
    } finally { $env:XIAOHU_AUTO_PROFILE = $autoWas }
    Test-That ($guiText.Contains('{ Select-Mode (Get-UnchosenMode) }') -and $guiText.Contains('$script:StartVisualPlan = ConvertTo-BeganPlan $script:StartVisualPlan ([int64]$r.CardMB) $lIniNow') -and $guiText.Contains('([bool]$r.NativeRadeon) $hz') -and $guiText.Contains('$ui.RecUse.Add_Click({ Invoke-UseRecommended })') -and $guiText.Contains('$ui.PlayRecPillBtn.Add_Click({ Invoke-UseRecommended })')) 'Show-Readings and the two buttons go by them'
    # (A player who played before, an RTX 4080, no mode clicked: "Better picture" sets the mode it names, and "Balanced" names the one that starts.)
    $script:Engine = 'native'; $script:IsFreshVisualStart = $false; $script:Recommended = '1'; $script:PlayLimit = $null
    $script:StartVisualPlan = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4080' 16384 2560 1440 $false 60
    $script:Readings = @{ GpuName = 'NVIDIA GeForce RTX 4080'; CardMB = [int64]16384; RamMB = [int64]32600; Cpu = @{ Name = 'AMD Ryzen 7 5700X'; Cores = 8; Threads = 16 }; NoDlss = $false; AmdFsr4 = $false; IsGtx16 = $false; IsIntel = $false; NeedsHags = $true; Hags = 'on' }
    $free = New-WishState @() @{ native_told = '1' }
    $pic = Get-WishPlan 'picture' (Get-AskPc) $free; $bal = Get-WishPlan 'balanced' (Get-AskPc) $free
    $script:IsFreshVisualStart = $true; $new = Get-WishPlan 'balanced' (Get-AskPc) $free
    Test-That ($pic.Set['mode'] -eq '1' -and $bal.Mode -eq '3' -and $new.Mode -eq '1' -and @($bal.Parts | Where-Object { $_.Key -eq 'p_fg' }).Count -eq 1 -and @($new.Parts | Where-Object { $_.Key -eq 'p_fg' }).Count -eq 0) "Choose for me says and sets what starts (picture $($pic.Set['mode']), balanced $($bal.Mode), new $($new.Mode))"
    # (The marks: a new player's and a click are of the presets by card; who began before them stays there until another mode is clicked.)
    $script:ReadOnlyMode = $false; $Snapshot = $false; $script:SettingsDir = Join-Path $root 'marks'; [void][IO.Directory]::CreateDirectory($script:SettingsDir)
    $marks = { $h = Read-LauncherIni $script:SettingsDir; "$($h['start_vis'])/$($h['start_plan'])" }
    function Invoke-ModeClicked([string]$Id) { $script:Mode = $Id }
    function Update-ModeVisuals { }
    $script:F1Model = $null
    $saw = @(); Write-LauncherIni $script:SettingsDir @{}
    Save-StartVisMark '1'; $saw += & $marks; Save-StartVisMark ''; $saw += & $marks
    Invoke-UseRecommended; $saw += & $marks
    Write-LauncherIni $script:SettingsDir @{ start_vis = '1' }; $script:StartVisualPlan = ConvertTo-BeganPlan $script:StartVisualPlan 16384 (Read-LauncherIni $script:SettingsDir)
    Save-StartVisMark '1'; $saw += & $marks; Save-StartVisMark 'offer'; $saw += & $marks
    Test-That (($saw -join ' ') -ceq '1/2 / offer/2 1/ offer/') "the marks in launcher.ini ($($saw -join ' '))"
    # 10. Beside "60 fps" the page takes a start by such a preset for one without generated frames, and only that.
    $noPlace = @{ Title = ''; ClassicIni = '' }
    $script:StartVisualPlan = Get-NativeCardPreset 32768 'NVIDIA GeForce RTX 4070' 12282 2560 1440 $false 60; $script:Mode = '1'
    $saw = foreach ($c in @($true, @{}, @{}), @($false, @{ start_vis = 'offer'; start_plan = '2' }, @{}), @($true, @{}, @{ XIAOHU_FRAME_GENERATION = '2x' }), @($false, @{}, @{}), @($true, @{ fg_on_for = '1:wish' }, @{}), @($false, @{ start_vis = 'offer'; wish = 'pro'; own = 'mode:1' }, @{})) {
        $script:IsFreshVisualStart = $c[0]; Write-LauncherIni $script:SettingsDir $c[1]
        $u = Get-NativeUnderSixty (Get-SixtyMode) 60 12282 $c[2] $noPlace
        "$(Get-SixtyMode)$([int](Test-NativeMakesFrames (Get-SixtyMode) 12282 $c[2] $noPlace))$(if ($u) { $u.Fps } else { '-' })"
    }
    Test-That (($saw -join ' ') -ceq '20- 20- 2130 1130 1130 1130') "60 fps beside a preset without generated frames ($($saw -join ' '))"
    # 11. "60 fps" goes by the card Native draws with, where that is not the one This PC shows; with one card by that one, as ever.
    foreach ($n in 'Get-SixtyGpu', 'Get-SixtyCardMB', 'Get-NativeCardMB', 'Test-SixtyPlays', 'Get-SixtyPercent') { . ([scriptblock]::Create($gui.Find({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -eq $n }, $true).Extent.Text)) }
    function Get-SettingsPath { Join-Path $root 'no-settings.txt' }
    function Get-SixtyOn { $true }
    $readingsWas = $script:Readings; $repo = $root; $script:NativeScriptReady = $true; $script:EngineTry = $null; $script:StartVisualPlan = $null; $script:Mode = '2'
    $of = { param($Shown, $MB, $Other, $Seen = 0) $script:CardMBSeen = [int64]$Seen; $script:Readings = @{ GpuName = $Shown; CardMB = [int64]$MB; NativeRadeon = $false; NativeCard = $Other }; "$([int](Test-SixtyPlays))/$(Get-SixtyCardMB)/$(Get-SixtyPercent 1920 1080)" }
    $rtx4070 = @{ Name = 'NVIDIA GeForce RTX 4070'; MB = [int64]12282 }; $rx7800 = @{ Name = 'AMD Radeon RX 7800 XT'; MB = [int64]16368 }
    $saw = @((& $of 'AMD Radeon RX 5700 XT' 8176 $rtx4070), (& $of 'AMD Radeon RX 7600' 8176 $rtx4070), (& $of 'NVIDIA GeForce GTX 1080' 8192 $rx7800), (& $of 'AMD Radeon RX 5700 XT' 8176 $rtx4070 12010),
        (& $of 'NVIDIA GeForce RTX 4070' 12282 $null), (& $of 'NVIDIA GeForce GTX 1080' 8192 $null), (& $of '' 0 $null))
    Test-That (($saw -join ' ') -ceq '1/12282/67 1/12282/67 1/16368/58 1/12010/67 1/12282/67 0/8192/58 1/0/58') "60 fps goes by the card Native draws with ($($saw -join ' '))"
    # The same for what it says of this PC: the player's files, his own rows beside it, and the size of the picture go into it. (A row that is his is drawn as he has it.)
    foreach ($n in 'Get-SixtySize', 'Get-SixtyPlanHere', 'Get-NativeScaleShown', 'Get-SixtyLabels') { . ([scriptblock]::Create($gui.Find({ param($x) $x -is [Management.Automation.Language.FunctionDefinitionAst] -and $x.Name -eq $n }, $true).Extent.Text)) }
    & {
        function Get-FullPlays { '' }
        function Get-ProStart { $null }
        function Get-PlayScalePercent { 67 }
        function Get-NativePlace { $script:sixtyPlace }
        function Get-NativeKeptScale { '' }
        $script:sixtyPlace = @{ Title = (Join-Path $root 'sixty-here'); Trouble = ''; ClassicIni = '' }; $script:Engine = 'native'; $script:OwnScale = $null; $script:KeptScale = $null; $script:CardMBSeen = [int64]0
        [void][IO.Directory]::CreateDirectory($script:sixtyPlace.Title)
        [IO.File]::WriteAllText((Join-Path $script:sixtyPlace.Title 'settings.ini'), "resolution = 3840x2160`r`nupscaler_mode = quality`r`nray_tracing = hardware`r`nray_reconstruction = on`r`ndlss_preset = e`r`n")
        $script:Readings = @{ GpuName = 'NVIDIA GeForce RTX 3060 Ti'; CardMB = [int64]8024; NativeRadeon = $false; NativeCard = @{ Name = 'NVIDIA GeForce RTX 3060 Ti'; MB = [int64]8024 } }
        $here = foreach ($mine in '', 'rays', 'rays,scale') {
            [IO.File]::WriteAllText((Join-Path $script:sixtyPlace.Title 'menu_style.ini'), "fps60 = 1`r`n$(if ($mine) { "fps60_mine = $mine`r`n" })")
            $h = Get-SixtyPlanHere; $s = Get-NativeScaleShown
            "$($h.Plan.Sets -join '+')/$($h.Plan.Percent)/$($h.Plan.Hope)/$($h.Mine -join '+')/$($h.Model)/$($s.Percent)$(if ($s.Held) { 'held' })"
        }
        Test-That (($here -join ' ') -ceq 'size+far+rays+rr/50/no//e/50held size+far+rr/50/no/rays/e/50held far+rr/67/no/rays+scale/e/67') "60 fps: what it does on this PC goes by the player's files and his own rows ($($here -join ' '))"
    }
    # A row changed in the launcher beside it becomes the player's own, and a click on "60 fps" itself is none of those.
    Test-That ($guiText.Contains('-not $Choices.Contains(''fps60'')') -and $guiText.Contains('(Add-NativeSixtyMine (Get-NativePlace (Read-VictorySettingsMap (Get-SettingsPath)) $repo) @($Choices.Keys)')) '60 fps: a row changed in the window is handed on as the player''s own'
    Test-That ([regex]::Matches($guiText, 'New-F1SettingsModel \$script:F1Schema ').Count -eq [regex]::Matches($guiText, 'New-F1SettingsModel \$script:F1Schema [^\r\n]* -SixtyGpu \(Get-SixtyGpu\)').Count -and $guiText.Contains('$o.NativeCard = Get-NativeOtherCard $natPc $o.GpuName')) 'the row in Settings and what is read of this PC go by it too'
    $script:Readings = $readingsWas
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
