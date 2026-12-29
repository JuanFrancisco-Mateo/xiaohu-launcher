# VISE in Xiaohu Native

[VISE](https://github.com/letilav0/VISE) (VI Script Extender, by letilav0, MIT licence) is an open-source mod loader with a menu and Luau scripts for
the offline story mode. Xiaohu neither contains nor downloads it: you install it yourself. **It is off unless you turn it on.** Built by AryanPatelx
(pull request 15) and joined with our own work.

Tried by its author with VISE 0.9.10 on game build 1.0.2.1. VISE 1.x has the same way in, but has not been tried in full: treat all of this as a beta.

## Before you start

- **Offline story mode only.**
- **Copy your saves first** (launcher: Saves, Open Save Folder).
- **Mods are other people's programs.** VISE, its plugins (`.asi`) and its scripts run inside the game with all the rights of your Windows account. Take
  only what you trust. Xiaohu does not check them.

## Turn it on

1. Make a folder `VISE` beside `nxiaohu.exe` (`target\native\native\VISE` in your Xiaohu folder). Put VISE's own files there: `vise_core.dll` and what
   came with it, `vise.ini`, `profiles\`, `plugins\`, `scripts\`.
2. **Leave out `xinput1_4.dll`.** That is VISE's way into Classic; here it would start VISE a second time. If it lies in that folder or beside
   `nxiaohu.exe`, VISE is not loaded and the log says so.
3. Take `plugins\vise-mnk.asi` away or turn it off: Native has keyboard and mouse of its own, and two would fight over them.
4. Make an empty file called `enabled` (no ending) in the `VISE` folder. Or write `XIAOHU_NATIVE_VISE=1` into your settings file.
5. Start the game. `Insert` opens VISE's menu. The log says `mods: VISE loaded` or `mods: VISE did not load` with the reason.

VISE's files alone do nothing: without step 4 none of them is loaded.

| Setting | What it does |
| --- | --- |
| `XIAOHU_NATIVE_VISE` | `1` on, `0` off whatever lies in the folder |
| `XIAOHU_NATIVE_VISE_DIR` | another folder for VISE, as a whole path on a drive of this PC (`E:\mods\VISE`) |
| `XIAOHU_NATIVE_VISE_INPUT` | `0`: the game keeps hearing pad, keys and mouse while VISE's menu is open |

## Turn it off

Delete the file `enabled` (and the line `XIAOHU_NATIVE_VISE=1`, if you wrote one), or switch **Load mods** off in the launcher. To remove it, delete the
`VISE` folder.

## What Xiaohu does

- **A profile.** VISE knows the game's program by its size in memory. Native's is larger by two sections of our own, while the game's code in it is the
  same. So Xiaohu copies the profile that fits the original program to `xiaohu-native-<build>.json` beside it, with the new size and name. Your own
  profiles stay as they are. For another build of the game there is no profile, and VISE is not loaded.
- **The game's folder.** `VISE_GAME_DIR` is set for the game's process if you have not set it, so that VISE finds the game's archives.
- **The start.** `vise_core.dll` is loaded from its full path when everything of Xiaohu is in place and before the game's first instruction. Its own
  folder and Windows' are the only ones searched for what it needs. A file that is not VISE's is not loaded.
- **The input.** While VISE's menu is open, pads, keys and mouse are kept from the game, and what is still held as it closes reaches the game only after
  it was let go. Xiaohu's own menu can still be opened. A VISE menu older than version 1.1 of its table does not say whether it is open; then the
  game hears your input too, and the log says so once.

If anything of this fails, the game starts without VISE.

## If something goes wrong

- A crash in a mod looks like a crash of the game. Reports name VISE when it was loaded. **Try once with Load mods off before you report a fault to us;**
  if it is gone then, it belongs to VISE or the plugin.
- `vise.log` in the `VISE` folder is VISE's own log.
- If VISE's menu does not show with frame generation on, try it once with frame generation off.
- VISE is not told when the game ends: the process goes at once, as always in Native. Classic is not changed by any of this.
