# Frequently Asked Questions (Community Q&A)

Answers to the most common questions from Reddit and GitHub Issues.

---

### 1. Why is `xiaohu`'s RAM usage (~10 GB) and FPS so much better than earlier builds? How does it handle UMA?
Console titles expect a 16 GB **Unified Memory Architecture (UMA)** where CPU and GPU share the same physical RAM. Earlier layers spent heavy CPU/PCIe time comparing, guarding, and mirroring memory pages every frame. `xiaohu` avoids that overhead in four ways:
1. **Direct Graphics Heap Feed (`heapfeed.rs`):** Feeds the title's graphics heap (`0x10340000+0xae00000`) into a single GPU buffer over the async copy queue at title announcements — no page guards, no byte-by-byte CPU diffing, and no readbacks.
2. **D3D12 Tiled / Reserved Resources (`sparse.rs`):** Ray-tracing acceleration structures (BVH), triangle position pools, and streamed geometry use hardware tiled resources (`Tier 2+`), mapping physical VRAM tiles only where used.
3. **Pooled Placed Textures (`texheap.rs`):** Cuts textures from 64 MB `D3D12MemAlloc` heaps within your GPU's VRAM budget.
4. **Disk-Backed PSO Release (`pipeline/make.rs`):** Unasked graphics pipelines are compiled once to disk blobs and immediately freed from host RAM — saving **~11.7 GB of system RAM** compared to keeping all ~95,000 PSOs resident!

---

### 2. Is Ray Tracing on by default? What resolution does `series-s` vs `series-x` run at?
- **Ray Tracing:** **On by default on NVIDIA RTX 50 cards; off by default on other cards.** On RTX 20/30/40, AMD Radeon, and Intel Arc GPUs, hardware ray tracing (DXR `Tier 1.1+`) is opt-in via **`F1`** / **`F10`** → **Ray Tracing (HW DXR)**, `ray_tracing = on` in `settings.ini`, or `XIAOHU_HW_RT=1` (restart required). On RTX 50 cards it can be turned off the same way.
- **Resolution:**
  - Mode 3 uses Series S at 1080p. Mode 1 uses Series X at 1440p. When running Series X at default 4K (`3840x2160`), if the HUD or subtitles flicker with frame generation, choose `3840x2160` explicitly under **`F10` → Picture → `Resolution`** (requires restart): the title then draws them on a plane apart from the scene.
  - **Playing Series X below 4K (to reduce VRAM usage):** You can set output resolution to `2560x1440` (`1440p`), `1920x1080` (`1080p`), `1664x936` (`936p`), or `1280x720` (`720p`) via **`F10` → Picture → `Resolution`** (requires restart), `settings.ini` (`resolution = 1440p`), or `$env:XIAOHU_RESOLUTION = '1440p'`. The retail UI pool (`+0x247AD4A`) is patched automatically so HUD/menus stay scaled properly while render-target/G-buffer VRAM drops substantially. Combine with **`--card-budget <MB>`** / **`--stream-budget <MB>`** or **`Texture Detail`** in `F10` if needed.
  - When you press **`Alt + Enter`** for Borderless Fullscreen, the window stretches cleanly to fill your monitor.

---

### 3. How do I go Fullscreen?
- Press **`Alt + Enter`** at any time in-game to toggle Borderless Fullscreen. What you end in is kept for the next start, a window too (**F1 → Window mode**).
- For borderless startup, add `XIAOHU_DISPLAY_MODE=borderless` to `victory-settings.txt`.

---

### 4. Where do I get `victory.exe`?

Download the Xiaohu release ZIP from GitHub Releases and extract it in full. It includes `target\release\victory.exe`. Double-click `Xiaohu-Launcher.cmd` in the extracted folder. If Windows hides extensions, look for **Xiaohu-Launcher**.

---

### 5. Do I need NVIDIA Profile Inspector?

No. Double-click `Fix-NVIDIA-ShaderHeap.cmd` and accept the administrator prompt. To read the setting, open PowerShell in the release folder and run `.\target\release\victory.exe nv-profile`.

---

### 6. Why does my game crash after 5–10 minutes on an 8 GB GPU (e.g., RTX 3070 Laptop / 4060), or have random frame drops while driving?
- **Crashes after 5–10 minutes:**
  1. Verify the NVIDIA shader heap (`0x001ABC0F`) is actually applied to **`victory.exe`** (`.\target\release\victory.exe nv-profile` should say `1024 MiB` or `2048 MiB`, not `512 MiB`).
  2. Select Mode 7 (LOW SPEC) in the launcher to reduce texture memory use.
  3. Press **`F1`** (or **`F10`**) in-game and set **Texture Detail** to **`1 level down`** (or **`2 levels down`**) if VRAM still hits 100%.
  4. On 16 GB RAM PCs, make sure your Windows **Pagefile (Virtual Memory)** is enabled on an SSD (System Managed or 16–32 GB).
- **Stutters / frame drops in new areas:**
  - Ensure the game and `%LOCALAPPDATA%\victory\cache` are on an **NVMe SSD** (not an HDD).
  - Windows builds detect GPU driver updates automatically (`driver-stamp.bin`) and re-verify cached pipeline blobs; only delete `%LOCALAPPDATA%\victory\cache` if stutters or shader crashes persist after a driver update.
  - Opt-in worker wait polling: `XIAOHU_WAIT_SPIN_US=50` (alias `VICTORY_WAIT_SPIN_US`; off by default, capped at 200 µs) polls title-imported non-alertable single-object waits briefly before blocking (no caller-RVA filter; finite timeouts can be extended by the spin window plus one in-flight poll). Start at 50 µs and benchmark the same route because longer spins can hurt frame time.

---

### 7. Copying saves crashed Xiaohu or started a new game from scratch!
- **Started from scratch:** The active profile directory is normally `%LOCALAPPDATA%\victory\data\7952987A\` on Windows. For a custom launcher, check its `XIAOHU_DATA_DIR` (or `VICTORY_DATA_DIR`); `victory.exe config` prints the effective `data_dir` when run in the same environment. If unset, the Windows default is `%LOCALAPPDATA%\victory\data`. Copy **both** `saves\` **and** `storage\` into that profile directory, with no extra nested folder.
- **Crashed on launch after copying:** Do **NOT** copy `settings.ini` or `temp\` from Darner/VIctory — only copy the **`saves`** and **`storage`** folders! Delete `%LOCALAPPDATA%\victory\data\7952987A\settings.ini` if you accidentally copied another port's settings file.
- **F10 playtime:** the menu header shows this session's and the total time with the title running (loading, pause and minimised time included). The total is kept in `playtime.txt` beside the profile's `settings.ini` (normally `%LOCALAPPDATA%\victory\data\7952987A\playtime.txt`), saved once a minute and at exit. With Xiaohu closed, copy that file to back the total up, or delete it to start from zero.

---

### 8. Is FitGirl's repack the same as the raw/CyberLeek files? Does `xiaohu` work with both?
Yes — once unpacked, both contain the same Xbox Series `game_scarlett_master.exe` (`b99f876b...`) and `.rpf` files. Just make sure `<game_dir>\data\ttdb\graphics\ttdb_graphics.ttpf` (`34,411,776` bytes) is present and intact (if you paused/resumed your torrent, run a **Force Recheck** in qBittorrent).

---

### 9. Where did the source code come from, and what if I don't trust prebuilt `.exe` files?
- The original `src.zip` (`commit 1c2a608`, `GPL-3.0-or-later`) was published by CNF in Fluxer announcements.
- Every single line added in our Enhanced Fork (`main`) is public and auditable via GitHub commit diffs. If you never run prebuilt `.exe` binaries from the internet (good security practice!), simply install Rust + Visual Studio C++ Build Tools + Windows SDK and start `Build-From-Source.cmd`, which builds both engines (the plain commands are in the [README](../README.md#building-from-source)).

---

### 10. Why does one key trigger two actions (for example, Space both jumps and confirms)?
On foot, `controls.ini` bindings are independent, not context-sensitive overrides: if the same physical key is assigned to several actions, every matching Xbox button is sent while that key is held. (In a vehicle some keys change role: the handbrake key sends **A**, and Shift and Ctrl lean.) In the reported configuration, `sprint = SPACE` and `confirm = SPACE` both send **A**, while `jump = SPACE` sends **X**, which is melee in this title, not jump; together, Space sends **A + X**. With the **Modern PC** layout (the default), give actions that should stay separate different keys, for example `sprint = SHIFT`, `confirm = ENTER` and `jump = SPACE` (`jump` is Xbox X), as that layout ships. The **Classic PC** layout binds `sprint = SPACE` on purpose, because under the title's Default pad scheme **A** jumps; on Classic, keep `sprint` on Space and move `confirm` and `jump` off it instead. See [Controls & Input](controls-and-input.md) for the default layout and custom binding instructions.

---

### 11. Why does Xiaohu refuse to start when started from another launcher?
`victory.exe` checks for the launcher token set by `Xiaohu-Launcher.cmd`, `PLAY_FRAMEGEN.cmd`, and `PLAY_16GB.cmd` because starting `victory.exe` directly from another launcher skips card/RAM profiles, upscaler and frame-generation routing, and shader preparation. Start the game with `Xiaohu-Launcher.cmd` (or `PLAY_FRAMEGEN.cmd` / `PLAY_16GB.cmd`) inside its folder. Advanced users and scripts that intentionally start `victory.exe` directly can pass `--direct` or set `XIAOHU_ALLOW_DIRECT_START=1`. Under Wine or Proton no launcher is needed: see [Linux and Steam Deck](linux.md).

### Can I use DLSS 5?
Yes, with a file of your own, `nvngx_dlssnr.dll`. It does not come with Xiaohu, and we cannot help you get one. Only NVIDIA's unchanged, signed file works, and that file decides which cards it runs on: RTX 50 so far, with driver 616.64 or newer.

1. In the launcher, open **This PC** and click **DLSS 5: use your own file...**. The file is checked and copied into `nvidia-sdk\DLSS5` in the launcher's folder. You can also put it there yourself. Updates leave it alone.
2. Under **Settings**, turn on **DLSS 5 (your own file)**. DLSS, FSR or XeSS must be the upscaler.
3. Start the game. The same row in the `F1` menu says whether it runs, or why not: no file, not signed by NVIDIA, driver too old, card not supported yet.

It is untested by us, as we have no such card. If it fails, it turns itself off and you see the game's own picture. Please run `REPORT.cmd` after a try and send us the text: its `DLSS 5:` line says what happened.

### How do I change screen effects?

On game build 1.0.2.1, the Picture page and settings.ini offer `vignette`, `screen_gradient`, `film_grain`, and `lens_flares`. Each defaults to on (in older settings.ini files without `screen_gradient`, Screen gradient follows `vignette` until set explicitly). Set an effect to off to remove it. Film grain and lens flares are experimental. The existing `motion_blur` setting uses the title’s own value by default.

### How do I get a sharper picture?

Turn off the screen effects you do not want. In the Native engine they are rows under **F1 → Picture** (the search, `/`, finds each by name) and keys of `settings.ini`: **Depth of field** (`depth_of_field`), **Heat haze** (`heat_haze`), **Lens flare** (`lens_flare`), **Vignette** (`vignette`), **Aim and speed vignette** (`aim_vignette`; experimental, counts after a restart), **Dark screen edges** (`dark_edges`) and **Screen overlay** (`screen_overlay`). After that, **Upscaler sharpening** at 0.5 and **Texture LOD bias** (`mip_bias`) at -0.5 can add a little. The bias counts from the next start, and below 0 far surfaces can shimmer in motion, so try -0.5 before going lower.

The numbers below are not ours. A contributor measured them (pull request 22) on one PC: RTX 4070 12 GB, Xiaohu Native 4.2.1, game build 1.0.2.1, one viewpoint in the city, one run for each line, in the launcher's modes 1 (2560x1440), 3 (1920x1080) and 16 (16 GB RAM). We have not repeated them. "Fine detail" is a number for how much small contrast a fixed strip of buildings has in the picture (the mean deviation of its Laplacian; higher is more).

| Setting | Fine detail (modes 1 / 3 / 16) | Frames a second (modes 1 / 3 / 16) |
|---|---|---|
| as it comes | 69 / 77 / 77 | 42.9 / 43.9 / 44.1 |
| `mip_bias = -0.5` alone | 66 / 72 / 68 | 40.0 / 46.8 / 44.5 |
| `mip_bias = -1` alone | 69 / 75 / 76 | 40.1 / 45.8 / 46.3 |
| the seven effects off | 95 / 106 / 99 | 38.5 / 43.8 / 44.8 |
| the seven off, `mip_bias = -0.5`, `upscaler_sharpening = 0.5` | 99 / 111 / 111 | 39.8 / 45.0 / 46.8 |

What the table says: with the seven effects off, the picture had about a third more fine detail at the same render size. Sharpening at 0.5 (the other lines had 0.3) with the bias at -0.5 added a little more. The bias alone changed nothing that could be seen. The seven effects were tried together, so nobody knows yet how much each one adds. The sharpener in these runs was NVIDIA Image Scaling (`upscaler_sharpener = nis`); RCAS is the one the game takes by itself.

What it does not say: whether this costs frames. Each line is a single run, the traffic differs from run to run, and lines that should be alike are three or four frames a second apart (in mode 1 the two lines with the bias alone, which changed nothing in the picture, are 3 below the first line as well). So read the frame rates as "no large cost was seen", not as a measurement.

### Why do textures stay low-detail/blurry for a while after loading?
The title's streamer upgrades only a limited number of texture detail levels per frame; the title's own default is **5**. The setting is **F10 → Picture → Texture upgrades a frame** (`texture_upgrades_a_frame` in `settings.ini`).

In one matched live test (RTX 3090, 3440×1440, Series X, same street view and camera), the foliage and facades at the default stayed coarse until about **35–45 s** after gameplay began; with **40** the same view was sharp by about **20 s**. So a higher value can shorten the low-detail phase, but how much depends on the scene and how many textures are pending, and moving into a new area starts the newly seen assets coarse again.

Cautions: higher values use more card memory and GPU time. The frame-rate cost was not cleanly measured here (run-to-run scene and order differences), so treat it as "small but real", not free. On a smaller card, try **10** and watch the VRAM row in F9 rather than raising it blind; if the pager is already near its budget, a higher value can push streaming into eviction. This is the title's per-frame cap, not `stream_budget`; if VRAM is full, lower `stream_budget` or **Texture Detail** instead. If detail is low only while pipelines are still compiling at launch, that is the one-time pipeline warm-up, not this setting. If it returns after leaving and re-entering an area, that is a retention issue, not the per-frame cap.

### Can I change the title's recording-thread count?
On supported builds, the layer uses the highest supported recording thread count (up to eight) by default. Set `XIAOHU_SUBRENDER_WORKERS=auto` to use five threads for up to six available fast physical cores, seven for seven and eight otherwise, capped by the build. Unknown topology keeps the build maximum. You can also set a supported count directly (`5` to `8`). Five keeps the original arrays and allows native async compute. Unsupported builds stay at five threads.
