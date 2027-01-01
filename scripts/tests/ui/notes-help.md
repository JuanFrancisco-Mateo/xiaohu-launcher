# Notes of the page Help (builder 4)

State: checked by `check.ps1 -Page Help -Build` under pwsh 7 and Windows PowerShell 5.1, and its own `Test-NuHelp`
run against the face built without a window and without today's launcher (stand-ins for today's functions).
Not run yet: `launcher-gui.ps1 -New -SelfTest -NewPage Help`, a snapshot, a window. So no call into today's real
functions has run from this page yet.

## 1. Wishes to the lead (newest first)

1. "Something is wrong" does not send anything. The spec says "sends a report to the makers in one click"; today's
   launcher has no sending, only `Start-Report`, which makes the report, saves it beside the launcher and puts it
   on the clipboard. The tile says what really happens ("It is copied, ready to paste where you ask for help").
   Sending needs a place to send to, and the owner's yes.
2. "Back up now" uses the only function of today's that copies the saves on demand, `Invoke-BrowseModsSaveBackup`
   (launcher-mods.ps1, 2425). Two warts, both in that file and not mine to change: the copy's folder ends in
   `before-mod`, and it lies in `save-backups-native` beside the data, while today's "Open Backups Folder" opens the
   copies the game makes at each start (`save-backups` in the game's own data). So the page has two doors: "Show
   this copy" after a copy, and "Open the copies made at each start". Wished: a suffix of its own for a copy asked
   for here, and one folder for both.
3. "Take over the saves of the old version again" and the two imports ask by boxes of the window
   (`Start-NativeSavesAgain` 22222, `Read-ImportTarget`, `Show-ImportDone`; contract 14 names this page for
   them). They wait for the answer inside today's functions, so a page cannot ask them by `Show-NuAsk` without
   copying those functions. They come up as today and are correct.
4. A button style whose content wraps and stands left (see notes-mods.md, 2). With it each of the six tiles could
   be one button, as the picture has it. Until then a tile is a card with one button in it.
5. "First steps" opens today's guide file (`Open-Guide`). The spec's "two-minute tour of Play, Mods and Settings"
   does not exist yet.
6. The rows of This PC keep today's values, which are English and partly technical. Their names are new and plain
   (`help.pc.*`).

## 2. Today's functions the page calls

| Function | What was found out |
| --- | --- |
| `Start-Report` (19576) | Makes the report in the background into today's `RepText`, sets `$script:ReportDone`, disables `RepMake` meanwhile. `-NoSave` leaves the file out: used where nothing can be written. |
| `Start-Readings` (17558) | Looks at this PC again; the rows are today's `$SysRows`, their values `$ui["Val<Id>"]` (read only). |
| `Start-UpdateCheck -Manual` (16401) | Says what it found in today's status line, which the frame shows, and in today's update card, which is Play's. Nothing in read-only mode, in a self-test or for a picture. |
| `Open-Guide`, `Open-Kbm`, `Open-Logs`, `Open-Path` (13622 to 13650) | Open a file or a folder of the launcher. |
| `Open-WebAddress` (14368) with `$UpdateReleasesPageUrl` | "All changes". Opens nothing in a test or for a picture. |
| `Add-LauncherShortcut` (13653) | Desktop or Start menu. Nothing in read-only mode. |
| `Get-ActiveSavePaths`, `Get-EngineSaveSummary`, `Get-NativeModsNow` | Read only: how many saves and copies, and where the copies lie. Read when the page opens and after a copy, never at a tick. |
| `Invoke-BrowseModsSaveBackup` (launcher-mods 2425) | The copy of the saves. Run through `Start-Background`; it loads play-gta6-framegen.ps1 itself, and all it needs is in that file (RECKONED from the source, not run). |
| `Test-ModsGameRunning` (14133) | No copy while a game runs. |
| `Start-NativeSavesAgain` (22222) | Offered only where today's page Saves offers it (`SavesToNativeBtn` shown). |
| `Update-SavesUi`, `Update-TrophiesUi` | Bring today's page Saves and today's trophies up to date when their view opens. |

Today's state it reads: `$script:XiaohuVersion`, `$script:ReportDone`, `$script:ReadOnlyMode`,
`$script:NativeScriptReady`, `$SysRows`, `$UpdateReleasesPageUrl`. It writes none of them.

`Invoke-NuHelpReport` is there for other pages too: Play's "Send report and play again" after a crash (spec 10)
can call it.

## 3. Today's controls it presses or reads

Pressed: `RepCopy`, `ReadyStartBtn` (get what is missing), `PreloadBtn` (prepare for the graphics card; its
question comes up in the frame), `CheckBtn` (the full check, in a text window), `SavesOpenBtn`, `BackupsOpenBtn`,
`SavesImportFolderBtn`, `SavesImportZipBtn`, `TileFolder`.
Read: `RepText`, `RepStatus`, `RepMake`, `ReadyCard`, `SavesToNativeBtn`, `SavesStatus`.

## 4. Parts of today's window shown through Move-OldPart

`TrophiesHost` in the view Trophies: today's list as it is, filled by `Update-TrophiesUi`. Missing to replace it:
a list of our own from `Read-Trophies` and `Get-TrophyList` (launcher-trophies.ps1), with the `Nu` styles.
KNOWN limit of the contract applies: today's content is never laid out; whether the list draws right inside the
new window only a window can show.

## 5. What of today's launcher has no place here yet

| Today | Where it should go |
| --- | --- |
| The page Controller (`Show-PadPage`) | The Settings row "Keys and controller" (builder 3). The view Keys here says where keys are changed in the game. |
| Playthroughs (`PlaythroughBox` on Play) | Settings > All, or a row in the view Saves |
| The buttons inside the rows of This PC: Resizable BAR, the 6 GB profile, the NVIDIA shader heap, the DLSS and FSR files, DLSS 5, the AMD file (`RebarActions`, `Card6Actions`, `NvHeapActions`, `SdkActions`, ...) | Play's PC line where one of them is the worst problem; else Settings > All |
| Textures ahead (`TexturesCard`) | Before you play |
| Saves: the path boxes (`SavesPathText`, `BackupsPathText`) | Settings > All |
| The last run's numbers (`GlanceFpsBtn`, the report page's own text) | Play, after the first session |
| "My videos" of Native's Replay Editor | Nothing opens them today (`CameraSuiteTakes` and `CameraSuiteFilms` are Classic's recorder). Wished: one button here or on Play. |

Differs from the spec: under the six tiles stand three quiet buttons, This PC, Trophies and About, because the
task names this PC and the trophies and the six tiles have no room for them.
