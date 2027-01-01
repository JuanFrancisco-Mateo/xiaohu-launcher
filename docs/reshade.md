# ReShade and the DLSS5 NR add-on in Native (experimental)

**This is a guide, not a promise. We have not tried it.** We read our own program and the add-on's own text files (DLSS5 NR v16.6.7). By that ReShade should load with Xiaohu Native.
Whether the picture is right, and whether the add-on then works, nobody here has seen. Its makers do not name Xiaohu as a game they have tried. **If you try it, please tell us how it went, also if it did not work.**

ReShade and the add-on are other people's work. Xiaohu does not contain, download or check them.

## Before you start

- **Copy your saves first.**
- You need an NVIDIA RTX card for the add-on, and the **Native** engine. This page is not for Classic.
- Start Xiaohu once without all this, so that the game's program is there and you know that it runs.
- Get every file **from its own maker only**: ReShade from its makers' site, the add-on from its makers, NVIDIA's files from NVIDIA. Leave altered NVIDIA files alone; we do not link to any.
  By the add-on's own notes, NVIDIA's own file for the neural picture (`nvngx_dlssnr.dll`) is made for RTX 50 cards only. So on an older card it may well end here.

## Where it goes

Into the folder in which **`nxiaohu.exe`** lies:

```
<your Xiaohu folder>\target\native\native\
```

**Not** beside `xiaohu-native.exe`, one folder up. That one only starts the game and passes over a `dxgi.dll` beside it on purpose.

## Step by step

1. **Close the game and the launcher.**
2. **Switch these off in Xiaohu first** (start the game, press `F1`, then close the game again):
   - **Frame generation**
   - **DLSS 5 (Neural Rendering)**: ours and the add-on's would both change the picture
   - **Frame Warp**
   - **HDR**, for the first try

   Leave **Load mods** as it is. ReShade does not need it.
3. **Install ReShade 6.8 or newer "with full add-on support".** In its setup choose the program `nxiaohu.exe` in the folder above, and **Direct3D 10/11/12**. Afterwards a `dxgi.dll` lies beside `nxiaohu.exe`.
4. **Try ReShade alone first, without the add-on.** Start the game from the launcher as always and play a few minutes. By itself the key `Home` opens ReShade's menu.
   If the game does not start or the picture is wrong, stop here and take it out again (below).
5. **Then the add-on.** Close the game. Follow its own install text: its files go into the same folder, beside ReShade's. Leave its own frame generation and its warp options off for the first try.
   With the add-on, `Home` opens its panel and `Shift+Home` opens ReShade's menu, by its notes.
6. Play somewhere you know for some minutes. Change only one thing at a time after that.

## What can go wrong

- **The graphics card can stop responding.** The add-on's makers write that this can happen in rare cases while playing. The screen goes black or the game closes. Take it out if that happens, and restart the PC.
- **They also name** games that close, and frame generation that stutters beside it. Leave all frame generation off.
- **The game ends or the picture is black, flickers or has wrong colours.** Xiaohu draws in newer ways of Direct3D 12 than many games do. ReShade or the add-on may not get along with that.
- **It costs speed and graphics memory.** How much, we do not know. With 8 to 12 GB expect it to be tight.
- **A safe start of ours, or "Load mods" off, does not keep ReShade out.** Only taking its file away does.
- **Online:** do not use it there. This is for the story alone.

## Take it out again

1. Close the game and the launcher.
2. In `target\native\native` **rename `dxgi.dll` to `dxgi.dll.off`**. That is enough: neither ReShade nor the add-on loads any more. To bring it back, give it its old name.
3. To remove it for good: run ReShade's setup again and choose to uninstall it for `nxiaohu.exe`, then delete the add-on's own files there (`dlss5-nr.addon64`, `dlss5-nr.addon32` and the folder `dlss5-nr-host`).
4. **Do not delete** `nxiaohu.exe`, `xiaohu_native.dll`, `render.pack`, `render.pipelines` or the folders `D3D12`, `mods` and `VISE`. Those belong to Xiaohu or to your mods.

If Xiaohu says at a start that it found libraries that are "not ours" and asks you to move them out, it means these files.

## After an update of Xiaohu

The updater in the launcher leaves files alone that are not its own, so ReShade stays. If the game does not start after an update, take ReShade out first and try again.
If you unpack a new version into a new folder, ReShade is not in it: put it in again there.

## Telling us

Say which card, driver and Xiaohu version you have, which versions of ReShade and the add-on, and how far you got: did it start, was the picture right, did the neural picture come on, for how long did it run.
Add the file from `REPORT.cmd` and `ReShade.log` from the folder above, and look through both for personal things first. **If the game crashes with ReShade in it, try once without it** before you report it as a fault of Xiaohu.
