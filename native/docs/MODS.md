# Mods in Xiaohu Native

**Off unless you switch them on**, in the game: **F1 > Mods**. While a switch is off, nothing is loaded and no folder is searched for mods. Nothing that
lies in a folder of mods can switch itself on, and settings you import in F1 cannot either. **Lines for `victory-settings.txt` can**: with
`XIAOHU_NATIVE_MODS=1` or `XIAOHU_NATIVE_VISE=1` there nobody asks you, so do not paste them from somebody else unless you want mods. (The file `enabled` that switched VISE on in 4.1.2
only has the start ask you, once: [VISE.md](VISE.md).) The list and what can be done with a mod are by Neo664evr (pull request 16), joined with our own work.

## Before you start

- **A mod is somebody else's program.** It may do whatever you may do on this PC: read, change and delete your files, start programs, use the internet.
  Xiaohu does not check it. Take mods only from people you trust.
- **Offline story mode only.**
- **Copy your saves first** (launcher: Saves, Open Save Folder). Xiaohu never touches them for a mod, but a mod may.

The first switch you turn on asks about this, and `No` is picked at first.

## The two switches

| Switch | What it loads, at every start | Where that lies |
| --- | --- | --- |
| Load mods | every `.dll` file, then every `.asi` file, by name | `mods` beside `nxiaohu.exe` (`target\native\native\mods` in your Xiaohu folder) |
| Load VISE | the script extender with its plugins and scripts | `VISE` beside `nxiaohu.exe`; you install it yourself ([VISE.md](VISE.md)) |

Both come behind everything of Xiaohu's and before the game's first instruction, VISE first. A mod that cannot be loaded is named in the log and left out;
the game starts all the same.

| Setting | What it does |
| --- | --- |
| `XIAOHU_NATIVE_MODS` | `1`: "Load mods" is on; anything else: off. The menu's switch does not count then |
| `XIAOHU_NATIVE_VISE` | the same for "Load VISE" |
| `XIAOHU_NATIVE_MOD_TEXTURES` | `0`: Native does not bring the textures of mods (see "Textures"). On by itself while one of the two switches is |

## The page Mods

- **Add mod...** copies a `.dll` or `.asi` file and the settings file of the same name (`.ini`, `.json`, `.toml`, `.cfg`, `.xml`, `.txt`) into the folder for
  its kind. A plugin for VISE goes to `VISE\plugins`. Nothing that is there is overwritten: your own settings file stays as it was.
- **Load now** puts a plain mod into the running game. Not every mod can take that.
- **Off** and **On** add `.off` to the file's name and take it away again. They count from the next start on: a library that is loaded cannot be taken out
  safely, because what it has hooked would lead nowhere.
- **Remove** moves the files into `removed-<date>` in the same folder. Nothing is deleted.

Files in deeper folders and links to files elsewhere are not loaded. What a mod asks for itself is looked for beside it and in Windows' own folder only.
VISE's own files are refused as plain mods: there is one way for VISE, and that is its switch.

## Textures

Pictures that stand in place of the game's own (`.dgtex` files) need no program and no VISE. Put them into `mods\textures` beside `nxiaohu.exe`, or into any
folder in there, and switch "Load mods" on. A pack that you add in F1 puts them there itself; where only VISE is on, into `VISE\mods\textures`, and there
they count while "Load VISE" is on. New files count from the next start on.

- The page has a row for them, **Textures of mods**: how many of the game's textures are replaced, and how many files do not fit. The log names each of those
  and says why. If the row is not there, no such file was found.
- A file fits if it is for a texture that the game has, and has the size and format of that one or of another one in the same pool of the game's. Files that
  **add** a texture are left out so far.
- Of two files for the same texture the one in `mods` counts, and there the later one by name. A folder whose name begins with a point or ends with `.off`
  is left alone.
- The game's files are not touched, and the pictures are not kept in the PC's memory: each is read from its file when the game wants it. They are not packed,
  so a fast drive is the better place for them.
- Where Native brings textures, VISE's own plugin for them (`vise-textures.asi`) finds nothing to do. `XIAOHU_NATIVE_MOD_TEXTURES=0` leaves them to that.

## What mods cost

While mods are loaded the page has two rows more.

- **Our calls into mods**: how long loading them took, and what our own calls into them take in a frame, on average and at the most in ten seconds. There
  is one such call: whether VISE's menu is open. Plain mods get none. **This is not what a mod costs.** VISE and the mods work from hooks of their own in
  the game's code, and nobody but they see that time.
- **Compare with and without mods** measures all of it, by the frame rate. The game starts four times with a copy of your saves (with, without, without,
  with mods), measures the same place for 20 seconds each time, and comes back to your own game with the difference and how far the starts are apart. It
  takes starts because a hook cannot be taken out safely while the game runs. A mod that costs time elsewhere, or only while its menu is open, does not
  show there; nor does one that only takes the processor's time where the graphics card or VSync is what holds the frames back.

The log has all of it in one line, `mods: cost: ...`, about once a minute while VISE runs, and `REPORT.cmd` shows the last one.

## The launcher's Mods page

That page is for **Classic**: its mods are in other folders, and Native does not load them. Two things count for both engines: **Load mods** switched off
there keeps mods and VISE off in Native too, whatever F1 says; and an update of Xiaohu leaves the folders `mods` and `VISE` of Native alone.
If you unpack a new version into a new folder instead, copy these two folders over yourself; your switches are kept elsewhere and stay on.

## If something goes wrong

- If the game does not end properly while mods are loaded, the next start names them and asks whether to go without them this time. Your switches stay.
- `crashes.log` and `REPORT.cmd` name the mods that were loaded.
- **Try once without mods before you report a fault to us.** If it is gone then, it belongs to the mod.
