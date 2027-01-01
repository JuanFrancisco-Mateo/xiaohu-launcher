# Notes of the page Mods (builder 2)

State: checked by `check.ps1 -Page Mods -Build` under pwsh 7 and Windows PowerShell 5.1, and its own `Test-NuMods`
run against the face built without a window and without today's launcher (stand-ins for today's functions).
Not run yet: `launcher-gui.ps1 -New -SelfTest -NewPage Mods`, a snapshot, a window. So no call into today's real
functions has run from this page yet.

## 1. Wishes to the lead (newest first)

1. The questions of today's mods code are boxes of the window, asked inside today's functions and answered there
   (`Confirm-NativeMods`, 14163: the risk before the first install, "needs the mod helper: install it first?",
   "turn the switch on?", a save backup that failed, the risk before all mods go on). A page cannot ask them with
   `Show-NuAsk` without copying those functions, because they wait for the answer. They come up as today and are
   correct. To give them the new look, the frame could define `Confirm-NativeMods` again, as it does with
   `Invoke-PadAction`: show the small question and wait for it in a frame of the dispatcher.
2. A button style whose content wraps and stands left, for tiles (`NuBtn` centres one line: its template holds the
   content in a row). With it the whole tile could take the focus, as the spec wants ("A on a tile installs").
   Until then a tile is a card with its buttons in it: the main one first, then Details and the star.
3. X and Y of the pad (contract 15.4): "X opens details" has no key yet. Details is a button on every tile.
4. Today's picture cache draws every picture 160 pixels wide (`Set-BrowseImageFromFile`), which is soft on a tile
   of 270. A wider picture needs a change there, not here.
5. A neutral line for the state of all mods. `ModsNatState` speaks of "Classic" and "VISE" in some of its cases.

## 2. Today's functions the page calls

| Function | What was found out |
| --- | --- |
| `Test-ModsOfNative` (14101) | False with Classic chosen or Native not set up: the page then says so and shows no list. |
| `Get-NativeModsNow` (14137) | Reads the settings file and Native's folders: `Place`, `State` (`Loads`, `Off`, `Plain`, `ViseOn`, `ViseThere`). Called every two seconds while the page is open, not every tick. |
| `Select-BrowseMods` (launcher-mods 578) | Pure: search, group, order, favourites. Used for every list the page shows. |
| `Read-InstalledBrowseMods`, `Get-BrowseManifestPath`, `Read-ModFavourites`, `Get-NativeMods` | Read only. |
| `Get-BrowseModInstallStatus`, `Get-BuiltinReplayEditorStatus`, `Get-BrowseModWaitKey`, `Test-BuiltinModAvailable` | What a mod is on this PC. The first compares the files of an installed mod (SHA-256), so its answer is kept until something was done here, the record of installed mods changed, or the page was left. |
| `Start-BrowseModInstall` (15354) | The whole install: risk question once, save backup before the first, the mod helper first where needed, download with progress in `$script:BrowseSyncProgress`, then `Complete-BrowseModInstall`. With a visible window it works in the background. |
| `Start-BuiltinReplayEditorInstall`, `Start-BuiltinReplayEditorFfmpeg`, `Invoke-BuiltinReplayEditorRemove` | The Replay Editor of Native, a mod of the list (source `builtin`, key `replay-editor`). |
| `Invoke-BrowseModToggle`, `Invoke-BrowseModRemove` | Switch and remove; remove is asked first by `Show-NuAsk`. |
| `Invoke-ToggleModFavourite`, `Get-InstalledEntryFavKey` | The star. |
| `Invoke-SetNativeMods` (14172) | "Use mods", all of them on or off; `-Plain` for the folder where only the mod helper is on. Asks by a box. |
| `Switch-NativeMod`, `Move-NativeModAway` | A file Native finds in its folders (group Installed): on, off, moved aside. |
| `Invoke-CopyWrongPlaceMods` | Mods that lie in the old engine's folder: moved over. What was found is today's `$script:BrowseWrongFound`. |
| `Request-BrowseCardImage` (14658) | Takes any `Image` and its box: the page hands it its own, so the cache and the two fetches at a time are today's. |
| `Get-BrowseProgressText`, `Get-BrowseWorksPillInfo`, `Get-BrowseModsText`, `Format-ModSize`, `Open-BrowseSafeUrl` | Words and the link of a mod that is only a page. |

Today's state it reads: `$script:BrowseCatalog`, `BrowseCatalogLoaded`, `BrowseBusy`, `BrowseInstalling`,
`BrowseSyncProgress`, `BrowseWrongFound`, `BrowseWrongDismissed`, `ReadOnlyMode`. It writes none of them.

## 3. Today's controls it presses or reads

`ModsTabBrowse` (pressed once: today's launcher reads the list of mods when its own Browse view opens, and looks
online once), `ModsNatAddBtn` (pressed: game running? file picker, add), `ModsBrowseCancelBtn` (pressed: cancel),
`ModsWrongPlaceNo` (pressed: not now), `ModsNatState`, `ModsNatSaid`, `ModsBrowseStatusText`, `ModsWrongPlaceText`
(read: today's words, which are in every language), `ModsBrowseProgress` (read: the bar while what saves videos
is fetched).

## 4. Parts of today's window shown through Move-OldPart

None.

## 5. What of today's Mods page has no place here yet

| Today | Where it should go |
| --- | --- |
| Classic's mods view, its own Load mods switch, its list, add and refresh (`ModsShowClassic`, `ModsLoadToggle`, `ModsAddBtn`, ...) | Settings > All, group Classic |
| Copy mods from Classic to Native (`ModsNatFromBtn`, `ModsNatOffer`) | Settings > All, group Classic |
| The camera suite box (`CameraSuite*`) | Settings > All, group Classic. Settled: it is Classic's recorder (`camera-suite\`, `XIAOHU_CAMERA_SUITE`). Native's Replay Editor is the mod `replay-editor` of the list and has its tile here, with "Get what saves videos" on its own page. launcher-mods.ps1, 2160: "Separate from Classic camera-suite". |
| Open the mods folder, the folder's path (`ModsNatOpenBtn`, `ModsNatPath`) | Settings > All |
| "One-click install" and "Hide unsure" filters, "Refresh list" | Decided by the program: the list is looked up online once when the page opens. The filters have no place; say if they are missed. |
| "Mods that run in Native" (`ModsNatKnownBox`) | Gone: it doubles the list. |
| How many textures of mods lie in the folder (`ModsNatTextures`), the line about the mod helper (`ModsNatVise`) | Settings > All, or a line here if wanted |

Differs from the spec: "Popular" is the order (most liked first, as today), not a group; its place among the
groups is taken by Favourites, and Tools and Fixes are groups too, because today's list has them.
