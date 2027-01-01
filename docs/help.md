# Help & Quick Fixes

Read this page first when something goes wrong. Every tip below matches how Xiaohu works today.

Press **F1** (or **F10**, or **View + Menu** on a controller) in-game to open the settings menu. Press **F9** to see frame rate, frame generation, and memory use. If you are not sure what is wrong, run **`REPORT.cmd`** first and read its top **What we found** lines.

**Since 4.3.1 the launcher looks different.** Where this page names one of its old pages (**Play** with the modes, **This PC**, **Settings**), you find that page under **Settings > Advanced**; the search there knows the old names too. Your saves and the game folder are under **Settings** as well. The launcher as it was opens under **Settings > Advanced > The old launcher**.

---

## It stutters

- **PC short of memory:** Close browsers, editors, and other heavy apps before playing. On 16 GB RAM PCs, start with **`PLAY_16GB.cmd`** (or Mode 8 in `PLAY_FRAMEGEN.cmd` / the 16 GB RAM option in `Xiaohu-Launcher.cmd`). Keep a Windows page file (System managed, or 16-32 GB) on an SSD with free space.
- **Other programs using the graphics card:** Browsers, recording tools, overlays, and other 3D apps take part of your card's memory budget. Going past Windows' card budget causes heavy hitches and drops frame rate (in one logged session, from about 29 fps down to about 21 fps). Close those apps first. On 8 GB cards, use **Mode 7 (LOW SPEC)** or lower **Texture Detail** in **F1**.
- **Shaders still being built:** Compiling new shaders during play causes hitches on a first start, after a driver update, or after a Xiaohu update that changes shaders. Run **`PREPARE-SHADERS.cmd`** (or click **Prepare shaders** in `Xiaohu-Launcher.cmd`) once to build common shaders ahead of time, or play for a few minutes until new areas stop compiling. Keep both the game and `%LOCALAPPDATA%\victory\cache` on an SSD, not a hard drive.
- **Game window not in front:** With frame generation on, another window on top stops generated frames. Click back into the game window.

---

## First steps

With a new download the launcher opens the page **Before you play** with three steps: **Prepare shaders**, **Tune my PC** and **Play**. You can skip a step, or press **Not now**; they do not come again by themselves then.

Tune my PC measures in a saved game. If you have none yet, play until the game has saved once: the launcher then offers it one more time. In the game it is always under **F1 > Tune my PC**. (The row "Tune for this PC" in the launcher's settings belongs to the old Classic engine.)

---

## Let the launcher choose

You need not know the settings. The launcher (`Xiaohu-Launcher.cmd`, page **Play**) asks two short questions:

- **What matters more to you?** (More fps, Balanced, Better picture.) It comes at the first start, while nothing has been chosen yet. From your answer and your PC (graphics card and its memory, processor, RAM) it picks the mode and the settings, and says in two lines what and why. You can skip it. **Choose for me** at the top of the page asks it again.
- **How did it run?** (Good, It stuttered, Too slow, Picture not nice enough.) It comes after you have played for five minutes or more, once a day at most. The launcher looks at what the log of that session says and offers **one** change with one button, or says plainly that no setting cures it: shaders still being prepared after an update, memory full, other programs busy.

**What you have set yourself always stays,** wherever you set it: in the F1 menu, in the launcher, or in `victory-settings.txt`. The launcher marks its own values (in `launcher.ini`) and changes only those later; under **Settings**, Advanced, they read "set by the launcher for you". **Undo** puts back exactly what was there.

---

## Free graphics memory before you play

On the page **Play** of the launcher, **Graphics memory** shows how much of your card's memory is in use, and **Show programs** which programs hold it. Tick the ones you can do without and click **Close these now**. **Do this each time before Play** closes the ticked ones at every start from the launcher. Nothing is ticked by itself, and your ticks are remembered.

- On a card with 8 GB this leaves about **0.3 GB** more for the game. It does not promise more fps, and with 12 GB or more it hardly matters.
- A program is asked to close, as if you had clicked its X. If it has unsaved work or a question for you, it stays open and the launcher says so. Only then can you end it by force, after a second question, and never by the choice "each time".
- Windows' own parts, drivers, security programs, game stores and the game are never offered. The names of your programs are not written into any log or report.

---

## Low FPS

Press **F9** (or run **`REPORT.cmd`**). If your graphics card is near 100%, turn settings down in this order (open **F1** in-game, or pick a lighter preset in `Xiaohu-Launcher.cmd`):

1. **Lower Upscaler Mode (internal render scale).** This is the biggest speed lever when the card is at 100%. In 1080p tests on an RTX 4070 with ray tracing on, moving from **Native / DLAA (1.0)** to **Performance (0.5)** raised frame rate from **26.5 to 41.5 fps** (**13.6 ms/frame** saved; **Quality (0.67)** ran at **35.3 fps**, 15% slower than Performance). With ray tracing off, **Native** vs **Performance** measured **31.0 vs 48.5 fps**.
2. **Lower Resolution or use Series S (Mode 3).** Stepping down from `2560x1440` (Mode 1) to `1920x1080` (Mode 3 or Mode 9) cuts pixel work and saves **200-600 MB** of card memory. Mode 3 (Series S 1080p) is the recommended default on most PCs.
3. **Turn Ray Tracing (HW DXR) off (restart).** Ray tracing is on by default on NVIDIA RTX 50 cards and off by default on other cards. Turning it off gained **~5-7% fps** in uncapped tests (`44.5 -> 46.7 fps` and `60.9 -> 65.3 fps`) and saved **~400-470 MB** of card memory.
4. **Turn on Performance preset (restart).** In **F1**, **Performance preset** lowers sun shadows, local shadows, object detail distance, and water simulation. On Series S, which already has some of these low, expect only about **2% more fps** (an estimate). On Series X an earlier version of the preset measured **+5.4% fps** with ray tracing off and **+8.4% fps** with ray tracing on (the second figure has only one valid run behind it).
5. **Lower Texture Detail when card memory is full.** In **F1**, set **Texture Detail** to **1 level down** or **2 levels down** (or use **Mode 7 LOW SPEC** on 8 GB cards). This helps when the card is past its memory budget; it does not speed up a card that already has free memory.
6. **Use Frame Generation (2x) if you have memory headroom.** Mode 3 turns on 2x frame generation (DLSS on RTX 40/50, FSR on AMD/Intel/RTX 20-30; up to 4x on 12 GB+ RTX 50; 8 GB cards cap at 2x). It takes a few hundred MB of card memory (350 to 700 MB in our 1080p tests) and needs Windows **Hardware-Accelerated GPU Scheduling (HAGS)** on for DLSS frame generation. Turn it off if card memory is full or you have 16 GB RAM (`PLAY_16GB.cmd`).
7. **Intel Arc cards:** Use Series S 1080p with **XeSS** (`Get-Intel-XeSS.cmd`) or **FSR**, keep ray tracing off, set Windows power plan to **High performance**, and leave raw draw/texture distance sliders at defaults (setting them very low such as `0.25` was reported to hurt pacing on Arc B580).

### A weaker processor (four to six cores, 12 threads or fewer)

The game was made for seven processor cores of its own. With fewer, the processor often sets the pace and the graphics card waits. After you play, the launcher (and the console window) says which of the two held the session back: **processor**, **graphics card**, or the frame-rate limit.

**The preset "Weaker processor".** The launcher offers it on the **Play** page where the processor has 12 threads or fewer, or where the last session was held back by the processor. **This PC** has a button for it at any time (`XIAOHU_WEAK_CPU=1`). It counts from the next start, and what you have chosen yourself always stays. It sets two things:

- **Performance preset on.** Buildings and things get simpler at three quarters of the usual distance, and water ripples are simpler. That is fewer things to draw, and drawing is what costs the processor: on a player's Ryzen 5 5500 every 1,000 things drawn took 3.2 ms of each frame, on our Ryzen 7 9800X3D 1.3 ms. In our test the shorter distance took 500 of 5,100 things away and made the longest freeze 30 instead of 55 ms (Series X, RTX 4070). On a weaker processor itself it has not been measured yet; we expect 2 to 4% more fps. (If you have set Reflection rays to More, this part stays off: it would take your choice back.)
- **Frame generation 2x with 16 GB of RAM,** on cards with 8 GB and more. The 16 GB profile leaves it off; that player turned it on by hand and saw 42 pictures a second, 21 of them drawn. It took nothing from the drawn frames (compared after they went to 24 GB of RAM). The controls answer a little later.

**What else helps such a PC, by what it gave:**

- **Close other programs,** first the browser and anything that records. Twelve busy programs beside it halved the frame rate in our test (48 to 23 fps). Since version 3.5.0 the game holds its own against them, but what they take it cannot have.
- **24 GB of RAM instead of 16:** a frame took a sixth less time.
- **Series S (Mode 3) instead of Series X:** about 1,000 things less to draw.
- **Upscaler Mode Performance instead of Quality:** 5 to 10% less time for a frame on that PC, though its card was not the limit most of the time.
- **Ray tracing off gave it nothing,** but it frees 400 to 700 MB of card memory.

### Quicker controls and the neural network

With frame generation on, every start has both on, on NVIDIA and AMD cards. (On Intel cards they are off by default: nobody has tried them there yet.)

- **Quicker controls:** the game reads your controls later, closer to the picture they appear in. Turning the camera on an RTX 4070 with 2x, 57 ms went by between the game's step and its picture instead of 79, at the same frame rate.
- **Neural forecast (experimental):** a small neural network forecasts when your graphics card will be done with a frame, and Quicker controls go by it. It learns while you play and is used only while it is nearer than our simple rule. It saves and sends nothing. The network is young: most of the gain comes from Quicker controls themselves, the network adds a little.
- **With a frame-rate limit that is reached** (and 2x), Quicker controls go by the clock of the limit: the game waits before it reads your controls, not with the finished picture. The network has nothing to forecast then and rests.
- **When they rest:** without frame generation, in cutscenes, menus and photo mode, in the camera suite's films and frozen shots, while V-Sync sets the pace, and beside Radeon Anti-Lag 2, which does the same job its own way.
- **To turn them off:** **F1** or `Xiaohu-Launcher.cmd` -> **Settings**, under **FRAME GEN / PERFORMANCE** (`XIAOHU_BRAIN=0`, `XIAOHU_BRAIN_NEURAL=0`). What you have set stays through updates.

### `PLAY-FASTER.cmd` (experimental)

Opens the launcher with switches for faster and more even frames with frame generation 2x. Click **PLAY** as always.

- **Measured on one RTX 4070 only.** On another NVIDIA card please try it, and tell us how it went.
- **The controls answer about 3 ms later** than with our earlier set of fast switches.
- **It saves nothing.** What you have set yourself stays, also a frame generator you chose by name: the gain was measured with **MVFG**. To go back, start `Xiaohu-Launcher.cmd`.
- **AMD and Intel cards:** it adds nothing there: the four small switches it could set are on in every start.

### Trophies

`Xiaohu-Launcher.cmd` -> **Trophies** shows the game's 54 trophies: what you have won, how far you are with the others. **Keep trophies** (`XIAOHU_TROPHIES=1`, off by default) switches it on from the next start.

- **It stays on your PC.** No account, nothing is sent, and it has no link to Xbox. The game counts its trophies itself, and only that is read: nothing in the game or in your saves is changed.
- **What your save already has** is taken over quietly in the first 90 seconds you play. The best of all your saves counts, also after you load an older one.
- **A notice in the game** with a soft sound when you win one. It waits for menus, the map, cutscenes, photo mode and films of the camera suite. Its size, place and volume are on the same page, and so is its switch.
- **Four trophies stay hidden** until you win them or click on them, as they would give away the story.
- **Where:** `achievements.txt` beside the game's `settings.ini`. Copy it along if you move to another PC.
- **Game version 1.0.2.1 only.** With another one nothing is written down, and the log says so.

### Fresh autosave before missions (experimental)

In **F1** (under **FRAME GEN / PERFORMANCE**) or `Xiaohu-Launcher.cmd` -> **Settings**, **Fresh autosave before missions (experimental)** (`XIAOHU_FRESH_AUTOSAVE=1`, off by default) has the game make its own autosave now and then while you play freely, so that one from shortly before is there when a mission or an encounter begins. **F3** asks for one at once.

- **It is the game's save,** in the game's autosave slot. Your own saves are never touched, and the game still refuses in a mission. Loading it puts you where the game always puts you after an autosave.
- **When:** the last save is 10 minutes old, or 4 minutes as you get out of a vehicle. Not in menus, cutscenes or missions.
- **There is one autosave slot.** The game uses it for whatever you have loaded, also when that is an older save of yours.
- **The way back:** before each of these autosaves, the one it replaces is copied to `save-backups` as `before-autosave-...` (the newest 10 stay); `Import Save` in the launcher takes such a folder and leaves your other saves alone.

### Tune for this PC (experimental)

In **F1** (under **FRAME GEN / PERFORMANCE**) or `Xiaohu-Launcher.cmd` -> **Settings**, **Tune for this PC (experimental)** (`XIAOHU_TUNE=1`, off by default) tests Xiaohu's exact speed switches on your own hardware while you play:

- **Same picture:** It only tries internal switches that leave the picture identical and can turn on and off live.
- **Keeps only clear gains:** Each switch is tested on and off in short bursts during normal play and kept only when it is clearly faster on your PC.
- **Pauses automatically:** Trials pause in menus, cutscenes, loading screens, and while a frame-rate cap or V-Sync holds frame times flat.
- **Remembers and stays safe:** Results are saved per graphics card, driver, Xiaohu version and the settings you play with (ray tracing, upscaler, frame generation, output size). If the game crashes while a switch is on trial, that switch is blamed and never tried again. Turning the row off stops trials and switches back at once.
- **Takes its time:** it needs some hours of play, over several sessions if need be, and finds no gain under about 1 %. The results are in `tuned-for-this-pc.txt` in the data folder; delete it to begin again.

What to expect: 40 to 60 rendered frames a second is what our test PC makes (RTX 4070, Ryzen 7 9800X3D). In logs players sent us, an RTX 3070, RTX 3090 or RTX 5060 made about 22 to 33 in the city, without any fault. If yours is far below that, look here:

- **The card's memory is over its budget.** In three logs a frame then took 7 to 22% longer. On an 8 GB card use Series S at 1080p, and take `XIAOHU_STREAM_BUDGET` out of `victory-settings.txt` if you raised it above 2500.
- **16 GB of RAM.** One player's PC (Ryzen 5 5500, RTX 5060) took a sixth less time for a frame with 24 GB than with 16 GB.
- **Laptops, or a card that seems held back:** plug it in, choose the maker's performance mode, and turn off WhisperMode, Battery Boost and any maximum frame rate in the NVIDIA app. To see how fast an NVIDIA card really runs, add the line `XIAOHU_CARD_CLOCKS=1` to `victory-settings.txt`, play ten minutes and run `REPORT.cmd`.
- **Exactly 30:** that is the game's own frame-rate cap, which stays on a screen of less than 60 Hz. From 60 Hz on it is 60, or with frame generation as many as fill the screen, but at least 30. Choose another one in **F1**.

---

## The first start takes long

Your graphics driver has to compile thousands of shaders for your card once and save them to disk.

- On an empty cache, this takes several minutes (about **7 minutes** in full empty-cache runs on an 8-core CPU and RTX 4070). Later starts reuse the cache and load much faster.
- On NVIDIA cards, Xiaohu skips unused compute shaders on a cold start by default and shows progress and an estimated time left at the top of the screen.
- On Intel Arc cards, pipelines compile one at a time on purpose for driver stability, so the first build takes longer.
- To do this wait ahead of time without opening the game, run **`PREPARE-SHADERS.cmd`** (or click **Prepare shaders** in `Xiaohu-Launcher.cmd`). You can cancel anytime with **Ctrl+C** or **Cancel (keep progress)**; shaders already built stay saved on disk. They are built for the start the launcher makes (the mode chosen there, else by this PC's memory), and the window says which; for another one add its number, such as **`PLAY_FRAMEGEN.cmd prepare 8`** (or `16`) for the 16 GB RAM profile.
- Do not delete `%LOCALAPPDATA%\victory\cache` during a cold start. If the game closes before finishing, start it again and it picks up where it left off.

---

## The card was reset

This shows up as exit code **`-2005270523`** (`0x887A0005` / `0x887A0006`, "Device Removed") or Windows System event **Display 4101**.

- **NVIDIA cards:** Double-click **`Fix-NVIDIA-ShaderHeap.cmd`** once and accept the administrator prompt. It raises NVIDIA's 512 MiB shader heap cap to 2048 MiB, to 1024 MiB on cards of 6 GB and less (on 8 GB cards you can pass `-MB 1024`). Check anytime with `.\target\release\victory.exe nv-profile`.
- **Update Xiaohu and your GPU driver:** One cause of card resets was fixed in **3.4.5**. On Intel Arc B580, avoid driver `32.0.101.9175` (use `32.0.101.8974` or a driver newer than `9175`).
- **Remove card overclocks or undervolts**, and test with **Ray Tracing** off and **Mode 3 (Series S)**.
- **Slower cards hitting Windows' 2-second timeout:** Run **`Raise-GPU-Timeout.cmd`** to check and optionally raise Windows' `TdrDelay` to 10 seconds, then restart Windows (undo with `Raise-GPU-Timeout.cmd -Reset`).
- After a card reset, Xiaohu automatically enables extra GPU crash data (DRED) once on your next start. If it resets again, run **`REPORT.cmd`** right away.

---

## It does not start

- **Extract the whole ZIP first:** Do not run `.cmd` files from inside the ZIP preview. Right-click the ZIP, choose **Extract All**, and put it in a plain folder (avoid Program Files, OneDrive, Desktop, or network folders).
- **Start from the launcher:** Double-click **`Xiaohu-Launcher.cmd`** (or `PLAY_FRAMEGEN.cmd` / `PLAY_16GB.cmd`). Starting `victory.exe` directly is blocked by default so profiles and checks are not skipped.
- **Check your game folder:** In `Xiaohu-Launcher.cmd` -> **This PC -> Game Folder -> Browse**, select `game_scarlett_master.exe`. Keep `appdata0.rpf`, `shaders.rpf`, and the `data` folder (including `data\ttdb\graphics\ttdb_graphics.ttpf`) beside it.
- **Check PC requirements:**
  - Needs a 64-bit CPU with **AVX2** (Intel Haswell 2013+ or AMD Ryzen).
  - Needs a GPU and driver with **D3D12 Enhanced Barriers** (exit code **`78`** means no usable D3D12 device: update your driver and make sure `D3D12\D3D12Core.dll` is beside `victory.exe`; run **`Get-D3D12.cmd`** if it is missing).
  - On laptops or CPUs with integrated graphics, open **Windows Settings -> System -> Display -> Graphics**, add `target\release\victory.exe`, and choose **High performance**.
- **Switch mods off:** Open `Xiaohu-Launcher.cmd` -> **Mods**, switch **Load mods** off, and try again.
- **Antivirus:** Windows Defender can quarantine the unsigned `victory.exe`. Check Windows Security Protection History if `target\release\victory.exe` vanished.
- **Window closes immediately:** Open Command Prompt in the Xiaohu folder and run `PLAY_FRAMEGEN.cmd check` to read the error. For exact exit codes and crash offsets (like `-2147483645` or `-1073741819`), see [Troubleshooting, Exit Codes & Crash Offsets](troubleshooting-and-crashes.md).

---

## Black or wrong picture

- **White screen after `Alt+Enter` in Series X on a 1440p monitor:** Play in the normal window or pick a Series S mode.
- **Flickering HUD, subtitles, or icons with frame generation:** Test with **Frame Generation** off in **F1**. On Series X at 4K, pick `3840x2160` explicitly under **F1 -> Resolution** and restart so the HUD draws on its own plane.
- **Green/red fringes along water or colored blocks on 12 GB or smaller cards:** Add `XIAOHU_ALIAS_SHARE=0` to `victory-settings.txt` (uses more card memory).
- **Textures stay blurry:** Wait for startup shader compilation to finish and keep the game on an SSD. If you have spare card memory, you can raise **Texture upgrades a frame** carefully in **F1 -> Picture** (default 5).
- **HDR looks wrong or says unavailable:** Turn on HDR in Windows Display Settings first, then enable **HDR** in **F1 -> Display**.
- **Glitches right after a driver or Xiaohu update:** Close the game and delete `%LOCALAPPDATA%\victory\cache` (this never touches your saves). Only do this if problems persist, as the next start will rebuild shaders.
- **Black screen on a laptop or dual-GPU PC:** Set `target\release\victory.exe` to **High performance** in **Windows Settings -> System -> Display -> Graphics**.

---

## No sound

The game uses Windows spatial audio on your default playback device. Virtual audio routers and headset mixer software can block it. Xiaohu automatically tries stereo and falls back to another working physical output (headphones or speakers), and keeps running without crashing if none works.

1. Open **Windows Settings -> System -> Sound** and set your real headphones or speakers as the default playback device, then restart the game.
2. If it is still silent, open that device's properties, set **Spatial sound** to **Windows Sonic for Headphones** once (you can switch it back to **Off** afterward), and restart the game.

---

## Controller not seen

- **Wait a moment at startup:** Input can be held briefly while startup shaders are queued.
- **Close Steam and DS4Windows:** Both can hijack pads or create conflicting virtual controllers. PlayStation DualSense, DualSense Edge, and DualShock 4 work natively over USB and Bluetooth without them.
- **Check the control mode:** In `Xiaohu-Launcher.cmd` -> **Settings** (or **F1**), leave **Mouse & Keyboard** on **On**: a controller works beside it. **Off** is for controller only.
- **Other USB/Bluetooth pads (DirectInput, Switch Pro, 8BitDo in HID mode):** Add `XIAOHU_GENERIC_PADS=1` to `victory-settings.txt`.

For mouse capture, keybinds, PlayStation icons, and DualSense triggers, see [Controls, Mouse & Keyboard, DualSense & Mods](controls-and-input.md).

---

## ReShade and the DLSS5 NR add-on (experimental, not tried by us)

By reading our program ReShade should load with the Native engine, in the folder of `nxiaohu.exe`. Nobody here has tried it. What to switch off first, the steps and how to take
it out again: [ReShade and the DLSS5 NR add-on](reshade.md). If the game stopped starting after you put it in, rename `dxgi.dll` in `target\native\native`.

## Camera suite (experimental, Classic engine)

Films what you play as a real scene: play it back, fly a free camera through it, set camera moves, place actors, and save it as a video. Story mode only, game version 1.0.2.1. Currently runs only in the old **Classic** engine: turn on **Show the old Classic engine** under **Settings** and choose Classic on the **Play** page. It is off until you switch it on, and nothing of it is loaded while it is off.

- **Switch it on:** `Xiaohu-Launcher.cmd` -> **Mods** -> **Camera suite**. The first time this also fetches FFmpeg from its publisher (105 MB once, 245 MB on the drive). It takes effect at the next start. The same switch is in **F1**, but only the launcher fetches FFmpeg.
- **In the game:** **F4** starts and stops a recording, **F2** opens the suite, **Ctrl+F2** stops the world and frees the camera. On a controller: **View + X** and **View + Y**. **F1** inside the suite shows all keys.
- **Slow motion in a Frozen Shot:** stop the world with **Ctrl+F2**, set two or more camera points, open the window (**F2**) and choose **World speed** (4, 6, 12 or 25 %). Only while the video is made does the world go on that slowly; at 0 % it stands. What has begun goes on, a car in the air or an explosion, and so does what you were holding while you pressed **Ctrl+F2**: aim, fire, walk, sprint, gas, brake, steering. Stay in the game's window until the video is made: another window ends the Frozen Shot.
- **Where things are:** recordings and projects in `%LOCALAPPDATA%\ReplayEditor`, videos in `Videos\GTA VI`. Recordings can grow large: the launcher shows their size.
- **Saving the game:** while a scene is shown, the game writes no save. Close the scene first, then save.
- **FFmpeg did not come:** click **Get FFmpeg** on the same page, or start **`Get-FFmpeg.cmd`**. A download that broke off goes on where it stopped. Without FFmpeg you can record and play back, but no video is saved.
- **Updates of its own:** the suite has releases between those of Xiaohu. The page **Mods** shows your version and which one is out. While the suite is on, the launcher also asks at its start, once a day at most. **Update** fetches the signed package, checks it and puts it in place; FFmpeg, your settings and recordings stay. Only packages made for your Xiaohu are offered.
- **"Belongs to another version" or "not complete":** the folder `camera-suite` and `victory.exe` are from two releases, or files are missing. Click **Get version** on the page **Mods** if it is there, or copy the folder from the zip of your version. The game runs without it meanwhile.
- **It does not start and nothing is said:** look whether **Load mods** on the same page is on.
- **Switch it off:** the same switch. **Remove** deletes the folder with FFmpeg and the settings made inside the suite; your recordings and videos stay.
- **Something is wrong in the game:** switch it off first and try again. Then send a report and say what you did in the suite.

---

## Saves

- **Where they are:** `%LOCALAPPDATA%\victory\data\7952987A\` (both **`saves\`** and **`storage\`** belong together). Open `Xiaohu-Launcher.cmd` -> **Saves** to see your active folder if you changed it.
- **How automatic backups work:**
  - **Launcher verified backups:** Before each start from `Xiaohu-Launcher.cmd`, `PLAY_FRAMEGEN.cmd`, or `PLAY_16GB.cmd`, the launcher copies the folder the game saves to (without `temp\` and the older copies in `save-backups\`) to `%LOCALAPPDATA%\victory\save-backups\7952987A-<date>-<time>-before-nvidia\` (or an existing older `D:\victory-save-backups` / `%USERPROFILE%\victory-save-backups`) and checks every file by SHA-256. These backups are never auto-deleted (only old crash dumps in `temp\` are cleaned). Import zips from `save-backups\` are kept once, in `7952987A-imports\` beside them.
  - **Engine quick backups:** `victory.exe` also copies `saves\` and `storage\` into `%LOCALAPPDATA%\victory\data\7952987A\save-backups\saves-<date>-<time>\` before starting, keeping the newest **5** automatic folders (skipped if over 2 GiB or disk space is low). Manual `.zip` exports and pre-import backups in `save-backups\` are never auto-deleted.
- **How to get a save back:**
  1. Close the game completely.
  2. Open **`Xiaohu-Launcher.cmd`** -> **Saves**.
  3. Click **Open Backups Folder** to check the backup timestamps (or open `%LOCALAPPDATA%\victory\save-backups\` for launcher backups).
  4. Click **Import Save Folder** (for a backup folder) or **Import Save Zip** (for a `.zip` export) and pick the backup. Your current saves are backed up first and your settings are kept. A backup with your whole set takes the place of all saves; a file with single saves only adds them or replaces the same ones, and the answer names what was kept and replaced.
  - *"Xiaohu did not start the game, to keep your saves safe":* an import was cut off (power, a full drive) and the saves of before it could not be put back at once. Start again after a minute; if the message comes again, move the folder it names as it says. Nothing was deleted.
  - *"The import you staged in the F1 menu was not applied":* it failed, or you have played since you staged it. It is not tried again by itself: later it would replace what you play from now on. Your saves are as they were, and the imported files are in the folder the message names (`import-not-applied-<date>_<time>`). To use them, import again.
  - *Manual copy:* Copy **both** `saves\` and `storage\` from a backup folder into `%LOCALAPPDATA%\victory\data\7952987A\`. Never nest a second `7952987A\` folder inside it.

---

## Updates

- **Recommended:** Open **`Xiaohu-Launcher.cmd`**. It checks for new releases automatically once every 24 hours, or click **Check for updates** and then **Update now**. It verifies the release's Ed25519 signature and file SHA-256 checksums before replacing files in place.
- **Your files stay untouched:** In-place updates keep your saves, `save-backups`, `victory-settings.txt`, `launcher.ini`, `controls.ini`, `game_dir.txt`, `mods`, downloaded SDK folders, the camera suite's FFmpeg, and shader caches.
- **Manual ZIP update:** Extract the new ZIP **over your existing Xiaohu folder**. Windows stores its DirectX shader cache per `.exe` path, so extracting into a brand-new folder makes the driver rebuild shaders in the background for about 15 minutes.
- **First start after updating:** If the update changed shaders, let the one-time rebuild finish without deleting `%LOCALAPPDATA%\victory\cache`.

---

## How to send a useful report (`REPORT.cmd`)

1. Right after the problem happens, double-click **`REPORT.cmd`** in your Xiaohu folder (or open **Report** in `Xiaohu-Launcher.cmd`, or press **R** in `PLAY_FRAMEGEN.cmd`).
2. It reads your newest run log, PC specs, and recent Windows display/crash events, saves the summary to **`victory-report.txt`**, and copies it to your clipboard.
3. **Privacy:** It strips your Windows username, computer name, email addresses, and local paths. Glance over the text before posting.
4. **Read the top first:** If **What we found** at the top lists something, try its first point before posting. The lines under **Numbers for us** are for whoever helps you.
5. **When posting your report, include:**
   - The full text of `victory-report.txt`.
   - What you were doing (starting up, loading, driving, changing a setting) and whether mods were off.
   - A screenshot if the picture looks wrong.
   - If someone asks for full logs, run `.\target\release\victory.exe zip-logs` in PowerShell and attach `xiaohu-v3-logs-*.zip` from `%LOCALAPPDATA%\victory\logs\` (the launchers also make this zip automatically when the game exits with an error).
