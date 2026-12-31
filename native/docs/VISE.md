# VISE in Xiaohu Native

[VISE](https://github.com/letilav0/VISE) (VI Script Extender, by letilav0, MIT licence) is an open-source mod loader with a menu and Luau scripts for
the offline story mode. Xiaohu neither contains nor downloads it: you install it yourself. **It is off unless you turn it on.** Built by AryanPatelx
(pull request 15) and joined with our own work. Other mods, and what holds for all of them: [MODS.md](MODS.md).

Tried by its author with VISE 0.9.10 on game build 1.0.2.1. VISE 1.x has the same way in, but has not been tried in full: treat all of this as a beta.

## Before you start

- **Offline story mode only.**
- **Copy your saves first** (launcher: Saves, Open Save Folder).
- **Mods are other people's programs.** VISE, its plugins (`.asi`) and its scripts run inside the game with all the rights of your Windows account. Take
  only what you trust. Xiaohu does not check them.

## Turn it on

The short way: switch **F1 > Mods > Load VISE** on, choose **Add mod...** there and take VISE's own download (`VISE-Runner-Bundle-...-windows-x64.zip`,
1.2.2 or newer). What VISE runs with goes into its folder, `xinput1_4.dll` stays out and `vise-mnk.asi` comes switched off. Then start the game again.
VISE is one entry of that page then, together with its plugins. If a VISE, or a part of one, is there already, the new one is refused ("there is a file of that
name already"): remove the old one first, on the page or by hand, whichever way it came in. By hand:

1. Make a folder `VISE` beside `nxiaohu.exe` (`target\native\native\VISE` in your Xiaohu folder). Put VISE's own files there: `vise_core.dll` and what
   came with it, `vise.ini`, `profiles\`, `plugins\`, `scripts\`.
2. **Leave out `xinput1_4.dll`.** That is VISE's way into Classic; here it would start VISE a second time. If it lies in that folder or beside
   `nxiaohu.exe`, VISE is not loaded and the log says so.
3. Take `plugins\vise-mnk.asi` away or turn it off: Native has keyboard and mouse of its own, and two would fight over them.
4. In the game: **F1 > Mods > Load VISE**. Or write `XIAOHU_NATIVE_VISE=1` into your settings file.
5. Start the game again. `Insert` opens VISE's menu. The log says `mods: VISE loaded` or `mods: VISE did not load` with the reason.

VISE's files alone do nothing: without step 4 none of them is loaded.

**From 4.1.2?** There an empty file `enabled` in the `VISE` folder switched VISE on. A pack of mods could bring such a file along, so it does not switch
anything on by itself any more. If it is there and you have not used the switch in F1 yet, the first start asks once whether VISE may be loaded from now
on. `Yes` turns the switch in F1 on, and VISE loads at once, as before; `No` leaves it off. F1 > Mods > Load VISE and the log say what you answered. You can
delete the file after that. With `XIAOHU_NATIVE_VISE` in your settings file, or "Load mods" off in the launcher, nobody is asked.

The page Mods lists VISE's plugins too. Switching one off or on, or removing it, counts from the next start on.

| Setting | What it does |
| --- | --- |
| `XIAOHU_NATIVE_VISE` | `1` on, `0` off whatever lies in the folder |
| `XIAOHU_NATIVE_VISE_DIR` | another folder for VISE, as a whole path on a drive of this PC (`E:\mods\VISE`) |
| `XIAOHU_NATIVE_VISE_INPUT` | `0`: the game keeps hearing pad, keys and mouse while VISE's menu is open |

## Textures

Textures that take the place of one of the game's need no plugin: Native brings them itself, also from `VISE\mods\textures` ([MODS.md](MODS.md),
"Textures"). What stands here is for those that add one, for packages (`VISE\packages`) without single files beside them, and for
`XIAOHU_NATIVE_MOD_TEXTURES=0`. Never both: where Native has replaced a texture, the plugin finds no way in, and Native brings the packages, too.

VISE's own plugin for textures (`plugins\vise-textures.asi`) finds here what it looks for in the game, so it needs no change: take **VISE 1.2.1 or newer**.
The `.dgtex` files belong in `VISE\mods\textures`. The plugins of VISE 0.9 only take a game exactly as large as the console's and do nothing here: the log
and F1 > Mods say so. F1 > Mods > Load VISE also says when the plugin is connected; `vise.log` says which textures it brings. All of them stay in the PC's
memory while the game runs, and the game waits at its start until they are read. This is new: it was built after VISE's open source and tested with a
stand-in of our own, not yet with the plugin itself.

## Turn it off

Switch **Load VISE** off in F1 > Mods (and delete the line `XIAOHU_NATIVE_VISE=1`, if you wrote one), or switch **Load mods** off in the launcher. To remove
it, delete the `VISE` folder.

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

## If the game runs slower with it

What VISE, its plugins and its scripts do for the game is done inside a frame, and the game waits for it. Stand at one place, change one thing at a time:

1. **What it shows while you play.** Hide VISE's displays. A small note that a newer VISE is out counts as well: update VISE, or write
   `update_reminder = false` into `vise.ini`. With frame generation VISE shows these things in a window of its own over the game, and Windows has to put the
   two together for every picture.
2. **Its plugins and scripts.** Take them out one by one. VISE's menu has a page that says what each one takes (Plugin Performance), and `vise.log` names
   those that took longer than a frame (`perf hitch`).
3. **How often scripts run.** `game_tick = fixed` with `tick_hz = 30` in `vise.ini` runs them 30 times a second and not in every frame.
4. **Plugins that try addresses where nothing is.** Xiaohu's log says how often and in which file (`access violations at`). Tell its author.

## If something goes wrong

- A crash in a mod looks like a crash of the game. Reports name VISE when it was loaded. **Try once with Load mods off before you report a fault to us;**
  if it is gone then, it belongs to VISE or the plugin.
- `vise.log` in the `VISE` folder is VISE's own log.
- If VISE's menu does not show with frame generation on, try it once with frame generation off.
- VISE is not told when the game ends: the process goes at once, as always in Native. Classic is not changed by any of this.
